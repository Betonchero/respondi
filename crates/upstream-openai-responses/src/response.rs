//! Decoding OpenAI Responses payloads into neutral responses.

use respondi_core::{ReasoningFormat, UpstreamError};
use respondi_ir::{Finish, Item, Message, Part, Reasoning, Response, Role, ToolCall, Usage};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub(crate) struct ResponseEnvelope {
    pub(crate) id: Option<String>,
    pub(crate) model: Option<String>,
    pub(crate) status: Option<String>,
    pub(crate) error: Option<ErrorBody>,
    pub(crate) incomplete_details: Option<IncompleteDetails>,
    #[serde(default)]
    pub(crate) output: Vec<OutputItem>,
    pub(crate) usage: Option<ResponsesUsage>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct IncompleteDetails {
    pub(crate) reason: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum OutputItem {
    Reasoning {
        id: Option<String>,
        #[serde(default)]
        summary: Option<Vec<Content>>,
        #[serde(default)]
        content: Option<Vec<Content>>,
        encrypted_content: Option<String>,
        /// OpenRouter's name for `encrypted_content`.
        signature: Option<String>,
        /// The dialect that minted the reasoning; absent on some providers.
        format: Option<String>,
    },
    Message {
        #[serde(default)]
        content: Option<Vec<Content>>,
    },
    FunctionCall {
        id: Option<String>,
        call_id: Option<String>,
        name: Option<String>,
        arguments: Option<String>,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Content {
    OutputText {
        text: Option<String>,
    },
    Refusal {
        refusal: Option<String>,
    },
    SummaryText {
        text: Option<String>,
    },
    ReasoningText {
        text: Option<String>,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, Default, Clone, Deserialize)]
pub(crate) struct ResponsesUsage {
    pub(crate) input_tokens: Option<i64>,
    pub(crate) output_tokens: Option<i64>,
    pub(crate) total_tokens: Option<i64>,
    pub(crate) input_tokens_details: Option<InputTokensDetails>,
    pub(crate) output_tokens_details: Option<OutputTokensDetails>,
}

#[derive(Debug, Default, Clone, Deserialize)]
pub(crate) struct InputTokensDetails {
    pub(crate) cached_tokens: Option<i64>,
}

#[derive(Debug, Default, Clone, Deserialize)]
pub(crate) struct OutputTokensDetails {
    pub(crate) reasoning_tokens: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct ErrorEnvelope {
    error: Option<ErrorBody>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ErrorBody {
    pub(crate) message: Option<String>,
    pub(crate) code: Option<String>,
    pub(crate) param: Option<String>,
}

/// Decode a successful OpenAI Responses response.
///
/// Encrypted reasoning is dropped; only raw traces are decoded. Use
/// [`decode_with`] to select a different reasoning policy.
pub fn decode(bytes: &[u8], fallback_model: &str) -> Result<Response, UpstreamError> {
    decode_with(bytes, fallback_model, &ReasoningFormat::default())
}

/// Decode a successful OpenAI Responses response with a reasoning policy.
pub fn decode_with(
    bytes: &[u8],
    fallback_model: &str,
    reasoning_format: &ReasoningFormat,
) -> Result<Response, UpstreamError> {
    let payload: ResponseEnvelope = serde_json::from_slice(bytes).map_err(|error| {
        UpstreamError::Protocol(format!("invalid OpenAI Responses response: {error}"))
    })?;

    if let Some(error) = payload.error {
        return Err(status_error(error));
    }
    if payload.status.as_deref() == Some("failed") {
        return Err(UpstreamError::Protocol(
            "upstream returned a failed response without an error".to_owned(),
        ));
    }

    let mut items = Vec::new();
    let mut saw_tool_call = false;
    for item in payload.output {
        match item {
            OutputItem::Reasoning {
                id,
                summary,
                content,
                encrypted_content,
                signature,
                format,
            } => {
                let summary = content_texts(summary.as_deref().unwrap_or_default());
                let content = content_texts(content.as_deref().unwrap_or_default());
                let encrypted = encrypted_content
                    .or(signature)
                    .filter(|value| !value.is_empty());
                let (format, encrypted) = match reasoning_format {
                    ReasoningFormat::Disabled => (None, None),
                    ReasoningFormat::Infer => {
                        // Infer a dialect only when the blob is the sole
                        // representation. A raw trace is a complete
                        // substitute, and without a claimed dialect the blob
                        // may be a placeholder (DeepSeek sends
                        // `<response_id>-0` alongside its raw trace).
                        let format = format.filter(|value| !value.is_empty()).or_else(|| {
                            (encrypted.is_some() && content.is_empty())
                                .then(|| crate::REASONING_FORMAT.to_owned())
                        });
                        // Drop a blob the item cannot carry: no named dialect,
                        // or an explicit `unknown`. The raw trace (if any)
                        // still replays.
                        let known = format.as_deref().is_some_and(|format| format != "unknown");
                        (format, encrypted.filter(|_| known))
                    }
                    ReasoningFormat::Fixed(value) => (Some(value.clone()), encrypted),
                };
                if summary.is_empty() && content.is_empty() && encrypted.is_none() {
                    continue;
                }
                items.push(Item::Reasoning(Reasoning {
                    id,
                    content,
                    summary,
                    encrypted_content: encrypted,
                    format,
                    model: Some(fallback_model.to_owned()),
                }));
            }
            OutputItem::Message { content } => {
                let mut parts = Vec::new();
                for part in content.unwrap_or_default() {
                    match part {
                        Content::OutputText { text } => {
                            if let Some(text) = text.filter(|text| !text.is_empty()) {
                                parts.push(Part::Text(text));
                            }
                        }
                        Content::Refusal { refusal } => {
                            if let Some(refusal) = refusal.filter(|refusal| !refusal.is_empty()) {
                                parts.push(Part::Refusal(refusal));
                            }
                        }
                        Content::SummaryText { .. }
                        | Content::ReasoningText { .. }
                        | Content::Other => {}
                    }
                }
                if !parts.is_empty() {
                    items.push(Item::Message(Message {
                        role: Role::Assistant,
                        parts,
                        phase: None,
                    }));
                }
            }
            OutputItem::FunctionCall {
                id,
                call_id,
                name,
                arguments,
            } => {
                saw_tool_call = true;
                items.push(Item::ToolCall(ToolCall {
                    id,
                    call_id: call_id.unwrap_or_default(),
                    name: name.unwrap_or_default(),
                    arguments: arguments.unwrap_or_default(),
                }));
            }
            OutputItem::Other => {}
        }
    }

    let finish = finish_from_status(
        payload.status.as_deref(),
        payload
            .incomplete_details
            .as_ref()
            .and_then(|details| details.reason.as_deref()),
        saw_tool_call,
    );
    let usage = payload.usage.map(usage_from_responses);

    Ok(Response {
        id: payload.id,
        model: payload.model.unwrap_or_else(|| fallback_model.to_owned()),
        items,
        finish,
        usage,
    })
}

/// Decode a non-success upstream response into a structured error.
pub fn decode_error(status: u16, bytes: &[u8]) -> UpstreamError {
    let parsed = serde_json::from_slice::<ErrorEnvelope>(bytes)
        .ok()
        .and_then(|envelope| envelope.error);

    match parsed {
        Some(error) => status_error_with(status, error),
        None => UpstreamError::Status {
            status,
            code: None,
            message: truncate(format!("upstream returned status {status}"), 1024),
            param: None,
        },
    }
}

pub(crate) fn status_error(error: ErrorBody) -> UpstreamError {
    status_error_with(502, error)
}

fn status_error_with(status: u16, error: ErrorBody) -> UpstreamError {
    UpstreamError::Status {
        status,
        code: error.code,
        message: truncate(
            error
                .message
                .unwrap_or_else(|| "upstream reported an error".to_owned()),
            1024,
        ),
        param: error.param,
    }
}

pub(crate) fn content_texts(parts: &[Content]) -> Vec<String> {
    parts
        .iter()
        .filter_map(|part| match part {
            Content::SummaryText { text } | Content::ReasoningText { text } => {
                text.clone().filter(|text| !text.is_empty())
            }
            _ => None,
        })
        .collect()
}

pub(crate) fn usage_from_responses(usage: ResponsesUsage) -> Usage {
    Usage {
        input_tokens: usage.input_tokens.unwrap_or_default(),
        output_tokens: usage.output_tokens.unwrap_or_default(),
        total_tokens: usage.total_tokens.unwrap_or_default(),
        cached_tokens: usage
            .input_tokens_details
            .and_then(|details| details.cached_tokens)
            .unwrap_or_default(),
        reasoning_tokens: usage
            .output_tokens_details
            .and_then(|details| details.reasoning_tokens)
            .unwrap_or_default(),
    }
}

pub(crate) fn finish_from_status(
    status: Option<&str>,
    incomplete_reason: Option<&str>,
    saw_tool_call: bool,
) -> Finish {
    match status {
        Some("incomplete") => match incomplete_reason {
            Some("max_output_tokens") => Finish::Length,
            Some("content_filter") => Finish::ContentFilter,
            Some(other) => Finish::Other(other.to_owned()),
            None => Finish::Other("incomplete".to_owned()),
        },
        Some("failed") => Finish::Other("failed".to_owned()),
        Some("completed") | None => {
            if saw_tool_call {
                Finish::ToolCalls
            } else {
                Finish::Stop
            }
        }
        Some(other) => Finish::Other(other.to_owned()),
    }
}

fn truncate(mut message: String, limit: usize) -> String {
    if message.len() > limit {
        message.truncate(limit);
        message.push('…');
    }
    message
}
