//! Decoding Chat Completions payloads into neutral responses.

use respondi_core::UpstreamError;
use respondi_ir::{Finish, Item, Message, Part, Reasoning, Response, Role, ToolCall, Usage};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct ChatResponse {
    id: Option<String>,
    model: Option<String>,
    #[serde(default)]
    choices: Vec<ChatChoice>,
    usage: Option<ChatUsage>,
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    message: ChatResponseMessage,
    finish_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ChatResponseMessage {
    content: Option<String>,
    refusal: Option<String>,
    reasoning_content: Option<String>,
    reasoning: Option<String>,
    reasoning_details: Option<Vec<ChatReasoningDetail>>,
    tool_calls: Option<Vec<ChatResponseToolCall>>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ChatReasoningDetail {
    #[serde(rename = "type")]
    pub(crate) type_: Option<String>,
    pub(crate) text: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ChatResponseToolCall {
    id: String,
    function: ChatResponseFunction,
}

#[derive(Debug, Deserialize)]
struct ChatResponseFunction {
    name: String,
    #[serde(default)]
    arguments: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ChatUsage {
    pub(crate) prompt_tokens: Option<i64>,
    pub(crate) completion_tokens: Option<i64>,
    pub(crate) total_tokens: Option<i64>,
    pub(crate) prompt_tokens_details: Option<PromptTokensDetails>,
    pub(crate) completion_tokens_details: Option<CompletionTokensDetails>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct PromptTokensDetails {
    pub(crate) cached_tokens: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct CompletionTokensDetails {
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

/// Decode a successful Chat Completions response.
pub fn decode(bytes: &[u8], fallback_model: &str) -> Result<Response, UpstreamError> {
    let payload: ChatResponse = serde_json::from_slice(bytes).map_err(|error| {
        UpstreamError::Protocol(format!("invalid chat completion response: {error}"))
    })?;

    let choice = payload
        .choices
        .into_iter()
        .next()
        .ok_or_else(|| UpstreamError::Protocol("upstream returned no choices".to_owned()))?;

    let mut items = Vec::new();
    if let Some(reasoning) = reasoning_item(&choice.message) {
        items.push(Item::Reasoning(reasoning));
    }

    let mut parts = Vec::new();
    if let Some(content) = choice.message.content
        && !content.is_empty()
    {
        parts.push(Part::Text(content));
    }
    if let Some(refusal) = choice.message.refusal
        && !refusal.is_empty()
    {
        parts.push(Part::Refusal(refusal));
    }
    if !parts.is_empty() {
        items.push(Item::Message(Message {
            role: Role::Assistant,
            parts,
            phase: None,
        }));
    }
    if let Some(tool_calls) = choice.message.tool_calls {
        for call in tool_calls {
            items.push(Item::ToolCall(ToolCall {
                id: None,
                call_id: call.id,
                name: call.function.name,
                arguments: call.function.arguments,
            }));
        }
    }

    let finish = finish_from_reason(choice.finish_reason.as_deref());
    let usage = payload.usage.map(usage_from_chat);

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

    let (message, code, param) = match parsed {
        Some(error) => (
            error
                .message
                .unwrap_or_else(|| format!("upstream returned status {status}")),
            error.code,
            error.param,
        ),
        None => (format!("upstream returned status {status}"), None, None),
    };

    UpstreamError::Status {
        status,
        code,
        message: truncate(message, 1024),
        param,
    }
}

fn reasoning_item(message: &ChatResponseMessage) -> Option<Reasoning> {
    // `reasoning_content` is the de facto Chat Completions field; OpenRouter
    // instead backports the Responses-style `reasoning` fields.
    if let Some(text) = message
        .reasoning_content
        .as_deref()
        .filter(|text| !text.trim().is_empty())
    {
        return Some(Reasoning {
            id: None,
            content: vec![text.to_owned()],
            summary: Vec::new(),
            encrypted_content: None,
        });
    }
    if let Some(text) = message
        .reasoning
        .as_deref()
        .filter(|text| !text.trim().is_empty())
    {
        return Some(Reasoning {
            id: None,
            content: vec![text.to_owned()],
            summary: Vec::new(),
            encrypted_content: None,
        });
    }

    let details = message.reasoning_details.as_ref()?;
    let content = join_detail_text(details, false);
    let summary = join_detail_text(details, true);
    if content.is_empty() && summary.is_empty() {
        return None;
    }

    Some(Reasoning {
        id: None,
        content: if content.is_empty() {
            Vec::new()
        } else {
            vec![content]
        },
        summary: if summary.is_empty() {
            Vec::new()
        } else {
            vec![summary]
        },
        encrypted_content: None,
    })
}

fn join_detail_text(details: &[ChatReasoningDetail], summary: bool) -> String {
    details
        .iter()
        .filter(|detail| (detail.type_.as_deref() == Some("reasoning.summary")) == summary)
        .filter_map(|detail| detail.text.as_deref())
        .filter(|text| !text.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub(crate) fn usage_from_chat(usage: ChatUsage) -> Usage {
    Usage {
        input_tokens: usage.prompt_tokens.unwrap_or_default(),
        output_tokens: usage.completion_tokens.unwrap_or_default(),
        total_tokens: usage.total_tokens.unwrap_or_default(),
        cached_tokens: usage
            .prompt_tokens_details
            .and_then(|details| details.cached_tokens)
            .unwrap_or_default(),
        reasoning_tokens: usage
            .completion_tokens_details
            .and_then(|details| details.reasoning_tokens)
            .unwrap_or_default(),
    }
}

pub(crate) fn finish_from_reason(reason: Option<&str>) -> Finish {
    match reason {
        Some("stop") | None => Finish::Stop,
        Some("length") => Finish::Length,
        Some("content_filter") => Finish::ContentFilter,
        Some("tool_calls") | Some("function_call") => Finish::ToolCalls,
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
