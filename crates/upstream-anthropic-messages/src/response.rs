//! Decoding Anthropic Messages payloads into neutral responses.

use respondi_core::UpstreamError;
use respondi_ir::{Finish, Item, Message, Part, Reasoning, Response, Role, ToolCall, Usage};
use serde::Deserialize;
use serde_json::Value;

use crate::request::redacted_content;

#[derive(Debug, Deserialize)]
pub(crate) struct MessageEnvelope {
    pub(crate) id: Option<String>,
    pub(crate) model: Option<String>,
    #[serde(default)]
    pub(crate) content: Vec<ContentBlock>,
    pub(crate) stop_reason: Option<String>,
    pub(crate) usage: Option<AnthropicUsage>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ContentBlock {
    #[serde(rename = "type")]
    pub(crate) type_: String,
    pub(crate) text: Option<String>,
    pub(crate) thinking: Option<String>,
    pub(crate) signature: Option<String>,
    pub(crate) data: Option<String>,
    pub(crate) id: Option<String>,
    pub(crate) name: Option<String>,
    pub(crate) input: Option<Value>,
}

#[derive(Debug, Default, Clone, Deserialize)]
pub(crate) struct AnthropicUsage {
    pub(crate) input_tokens: Option<i64>,
    pub(crate) output_tokens: Option<i64>,
    pub(crate) cache_creation_input_tokens: Option<i64>,
    pub(crate) cache_read_input_tokens: Option<i64>,
    pub(crate) output_tokens_details: Option<OutputTokensDetails>,
}

#[derive(Debug, Default, Clone, Deserialize)]
pub(crate) struct OutputTokensDetails {
    pub(crate) thinking_tokens: Option<i64>,
}

impl AnthropicUsage {
    pub(crate) fn merge(&mut self, other: Self) {
        if other.input_tokens.is_some() {
            self.input_tokens = other.input_tokens;
        }
        if other.output_tokens.is_some() {
            self.output_tokens = other.output_tokens;
        }
        if other.cache_creation_input_tokens.is_some() {
            self.cache_creation_input_tokens = other.cache_creation_input_tokens;
        }
        if other.cache_read_input_tokens.is_some() {
            self.cache_read_input_tokens = other.cache_read_input_tokens;
        }
        if let Some(details) = other.output_tokens_details {
            let current = self
                .output_tokens_details
                .get_or_insert_with(Default::default);
            if details.thinking_tokens.is_some() {
                current.thinking_tokens = details.thinking_tokens;
            }
        }
    }

    pub(crate) fn to_usage(&self) -> Option<Usage> {
        let present = self.input_tokens.is_some()
            || self.output_tokens.is_some()
            || self.cache_creation_input_tokens.is_some()
            || self.cache_read_input_tokens.is_some()
            || self
                .output_tokens_details
                .as_ref()
                .is_some_and(|details| details.thinking_tokens.is_some());
        if !present {
            return None;
        }

        // Anthropic reports non-cached input separately from cache reads and
        // writes. OpenResponses `input_tokens` is the full prompt size, with
        // `cached_tokens` as the subset served from cache.
        let uncached = self.input_tokens.unwrap_or_default();
        let cache_read = self.cache_read_input_tokens.unwrap_or_default();
        let cache_create = self.cache_creation_input_tokens.unwrap_or_default();
        let input_tokens = uncached + cache_read + cache_create;
        let output_tokens = self.output_tokens.unwrap_or_default();

        Some(Usage {
            input_tokens,
            output_tokens,
            total_tokens: input_tokens + output_tokens,
            cached_tokens: cache_read,
            reasoning_tokens: self
                .output_tokens_details
                .as_ref()
                .and_then(|details| details.thinking_tokens)
                .unwrap_or_default(),
        })
    }
}

#[derive(Debug, Deserialize)]
struct ErrorEnvelope {
    error: Option<ErrorBody>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ErrorBody {
    #[serde(rename = "type")]
    pub(crate) type_: Option<String>,
    pub(crate) code: Option<String>,
    pub(crate) message: Option<String>,
}

/// Decode a successful Messages response.
pub fn decode(bytes: &[u8], fallback_model: &str) -> Result<Response, UpstreamError> {
    decode_with(bytes, fallback_model, crate::REASONING_FORMAT)
}

/// Decode a Messages response with a reasoning dialect.
pub fn decode_with(
    bytes: &[u8],
    fallback_model: &str,
    reasoning_format: &str,
) -> Result<Response, UpstreamError> {
    let message: MessageEnvelope = serde_json::from_slice(bytes).map_err(|error| {
        UpstreamError::Protocol(format!("invalid Anthropic message response: {error}"))
    })?;
    decode_message(message, fallback_model, reasoning_format)
}

pub(crate) fn decode_message(
    message: MessageEnvelope,
    fallback_model: &str,
    reasoning_format: &str,
) -> Result<Response, UpstreamError> {
    let mut items = Vec::new();
    let mut saw_tool_call = false;

    for block in message.content {
        match block.type_.as_str() {
            "text" => {
                if let Some(text) = block.text.filter(|text| !text.is_empty()) {
                    push_text(&mut items, text);
                }
            }
            "tool_use" => {
                let Some(call_id) = block.id.filter(|id| !id.is_empty()) else {
                    continue;
                };
                let arguments = match block
                    .input
                    .unwrap_or_else(|| Value::Object(Default::default()))
                {
                    Value::Null => "{}".to_owned(),
                    value => value.to_string(),
                };
                saw_tool_call = true;
                items.push(Item::ToolCall(ToolCall {
                    id: None,
                    call_id,
                    name: block.name.unwrap_or_default(),
                    arguments,
                }));
            }
            "thinking" => {
                let text = block.thinking.unwrap_or_default();
                let signature = block.signature.filter(|signature| !signature.is_empty());
                if text.is_empty() && signature.is_none() {
                    continue;
                }
                items.push(Item::Reasoning(Reasoning {
                    id: None,
                    // Anthropic's `thinking` text is a summary produced for
                    // display, not the raw trace. Raw reasoning lives only in
                    // `signature`, which maps to `encrypted_content`.
                    content: Vec::new(),
                    summary: if text.is_empty() {
                        Vec::new()
                    } else {
                        vec![text]
                    },
                    encrypted_content: signature,
                    format: Some(reasoning_format.to_owned()),
                    model: None,
                }));
            }
            "redacted_thinking" => {
                if let Some(data) = block.data.filter(|data| !data.is_empty()) {
                    items.push(Item::Reasoning(Reasoning {
                        id: None,
                        content: Vec::new(),
                        summary: Vec::new(),
                        encrypted_content: Some(redacted_content(&data)),
                        format: Some(reasoning_format.to_owned()),
                        model: None,
                    }));
                }
            }
            _ => {}
        }
    }

    let finish = finish_from_stop_reason(message.stop_reason.as_deref(), saw_tool_call);
    let usage = message.usage.as_ref().and_then(AnthropicUsage::to_usage);

    Ok(Response {
        id: message.id,
        model: message.model.unwrap_or_else(|| fallback_model.to_owned()),
        items,
        finish,
        usage,
    })
}

fn push_text(items: &mut Vec<Item>, text: String) {
    if let Some(Item::Message(message)) = items.last_mut()
        && message.role == Role::Assistant
    {
        message.parts.push(Part::Text(text));
        return;
    }
    items.push(Item::Message(Message {
        role: Role::Assistant,
        parts: vec![Part::Text(text)],
        phase: None,
    }));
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
            error.type_.or(error.code),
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

pub(crate) fn finish_from_stop_reason(reason: Option<&str>, saw_tool_call: bool) -> Finish {
    match reason {
        Some("end_turn") | Some("stop_sequence") | None => {
            if saw_tool_call {
                Finish::ToolCalls
            } else {
                Finish::Stop
            }
        }
        Some("max_tokens") => Finish::Length,
        Some("tool_use") => Finish::ToolCalls,
        Some("refusal") => Finish::Other("refusal".to_owned()),
        Some("pause_turn") => Finish::Other("pause_turn".to_owned()),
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
