//! Decoding Interactions payloads into neutral responses.

use respondi_core::UpstreamError;
use respondi_ir::{Finish, Item, Message, Part, Reasoning, Response, Role, ToolCall, Usage};
use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Deserialize)]
pub(crate) struct Interaction {
    pub(crate) id: Option<String>,
    pub(crate) model: Option<String>,
    pub(crate) status: Option<String>,
    #[serde(default)]
    pub(crate) steps: Vec<Step>,
    pub(crate) usage: Option<InteractionUsage>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Step {
    #[serde(rename = "type")]
    pub(crate) type_: String,
    pub(crate) id: Option<String>,
    pub(crate) signature: Option<String>,
    pub(crate) summary: Option<Vec<Content>>,
    pub(crate) content: Option<Vec<Content>>,
    pub(crate) name: Option<String>,
    pub(crate) arguments: Option<Value>,
    pub(crate) call_id: Option<String>,
    pub(crate) result: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Content {
    #[serde(rename = "type")]
    pub(crate) type_: Option<String>,
    pub(crate) text: Option<String>,
    pub(crate) data: Option<String>,
    pub(crate) uri: Option<String>,
    pub(crate) mime_type: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct InteractionUsage {
    pub(crate) total_input_tokens: Option<i64>,
    pub(crate) total_output_tokens: Option<i64>,
    pub(crate) total_tokens: Option<i64>,
    pub(crate) total_cached_tokens: Option<i64>,
    pub(crate) total_thought_tokens: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct ErrorEnvelope {
    error: Option<ErrorBody>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ErrorBody {
    pub(crate) message: Option<String>,
    pub(crate) code: Option<String>,
}

/// Decode a successful Interactions response.
pub fn decode(bytes: &[u8], fallback_model: &str) -> Result<Response, UpstreamError> {
    decode_with(bytes, fallback_model, crate::REASONING_FORMAT)
}

/// Decode an Interactions response with a reasoning dialect.
pub fn decode_with(
    bytes: &[u8],
    fallback_model: &str,
    reasoning_format: &str,
) -> Result<Response, UpstreamError> {
    let interaction: Interaction = serde_json::from_slice(bytes).map_err(|error| {
        UpstreamError::Protocol(format!("invalid interaction response: {error}"))
    })?;
    decode_interaction(interaction, fallback_model, reasoning_format)
}

pub(crate) fn decode_interaction(
    interaction: Interaction,
    fallback_model: &str,
    reasoning_format: &str,
) -> Result<Response, UpstreamError> {
    let mut items = Vec::new();
    let mut saw_tool_call = false;

    for step in interaction.steps {
        match step.type_.as_str() {
            "thought" => {
                let summary = step
                    .summary
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(content_text)
                    .collect::<Vec<_>>();
                if summary.is_empty() && step.signature.is_none() {
                    continue;
                }
                items.push(Item::Reasoning(Reasoning {
                    id: step.id,
                    content: Vec::new(),
                    summary,
                    encrypted_content: step.signature,
                    format: Some(reasoning_format.to_owned()),
                    model: None,
                }));
            }
            "model_output" => {
                let parts = step
                    .content
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(content_part)
                    .collect::<Vec<_>>();
                if !parts.is_empty() {
                    items.push(Item::Message(Message {
                        role: Role::Assistant,
                        parts,
                        phase: None,
                    }));
                }
            }
            "function_call" => {
                let Some(id) = step.id else {
                    continue;
                };
                let name = step.name.unwrap_or_default();
                let arguments = match step.arguments.unwrap_or(Value::Object(Default::default())) {
                    Value::String(text) => text,
                    value => value.to_string(),
                };
                saw_tool_call = true;
                items.push(Item::ToolCall(ToolCall {
                    id: None,
                    call_id: id,
                    name,
                    arguments,
                }));
            }
            "function_result" => {
                let Some(call_id) = step.call_id else {
                    continue;
                };
                let parts = result_parts(step.result);
                if !parts.is_empty() {
                    items.push(Item::ToolOutput(respondi_ir::ToolOutput { call_id, parts }));
                }
            }
            _ => {}
        }
    }

    let finish = finish_from_status(interaction.status.as_deref(), saw_tool_call);
    let usage = interaction.usage.map(usage_from_interaction);

    Ok(Response {
        id: interaction.id,
        model: interaction
            .model
            .unwrap_or_else(|| fallback_model.to_owned()),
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

    let (message, code) = match parsed {
        Some(error) => (
            error
                .message
                .unwrap_or_else(|| format!("upstream returned status {status}")),
            error.code,
        ),
        None => (format!("upstream returned status {status}"), None),
    };

    UpstreamError::Status {
        status,
        code,
        message: truncate(message, 1024),
        param: None,
    }
}

pub(crate) fn usage_from_interaction(usage: InteractionUsage) -> Usage {
    Usage {
        input_tokens: usage.total_input_tokens.unwrap_or_default(),
        output_tokens: usage.total_output_tokens.unwrap_or_default(),
        total_tokens: usage.total_tokens.unwrap_or_default(),
        cached_tokens: usage.total_cached_tokens.unwrap_or_default(),
        reasoning_tokens: usage.total_thought_tokens.unwrap_or_default(),
    }
}

pub(crate) fn finish_from_status(status: Option<&str>, saw_tool_call: bool) -> Finish {
    match status {
        Some("requires_action") => Finish::ToolCalls,
        Some("incomplete") => Finish::Length,
        Some("failed") | Some("cancelled") => Finish::Other(status.unwrap_or("failed").to_owned()),
        Some("requires_continuation") => Finish::Other("requires_continuation".to_owned()),
        Some("completed") | Some("in_progress") | None => {
            if saw_tool_call {
                Finish::ToolCalls
            } else {
                Finish::Stop
            }
        }
        Some(other) => Finish::Other(other.to_owned()),
    }
}

pub(crate) fn content_text(content: Content) -> Option<String> {
    match content.type_.as_deref() {
        Some("text") | None => content.text.filter(|text| !text.is_empty()),
        _ => None,
    }
}

fn content_part(content: Content) -> Option<Part> {
    match content.type_.as_deref() {
        Some("text") | None => content.text.filter(|text| !text.is_empty()).map(Part::Text),
        Some("image") => {
            let mime_type = content.mime_type.unwrap_or_else(|| "image/png".to_owned());
            let url = content
                .data
                .map(|data| format!("data:{mime_type};base64,{data}"))
                .or(content.uri)?;
            Some(Part::Image { url, detail: None })
        }
        _ => None,
    }
}

fn result_parts(result: Option<Value>) -> Vec<Part> {
    match result {
        Some(Value::String(text)) => vec![Part::Text(text)],
        Some(Value::Array(items)) => items
            .into_iter()
            .filter_map(|item| match item {
                Value::String(text) => Some(Part::Text(text)),
                value => serde_json::from_value::<Content>(value)
                    .ok()
                    .and_then(content_part),
            })
            .collect(),
        Some(Value::Object(map)) => vec![Part::Text(Value::Object(map).to_string())],
        _ => Vec::new(),
    }
}

fn truncate(mut message: String, limit: usize) -> String {
    if message.len() > limit {
        message.truncate(limit);
        message.push('…');
    }
    message
}
