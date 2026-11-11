//! Encoding neutral requests as Chat Completions payloads.

use respondi_core::UpstreamError;
use respondi_ir::{
    Item, Message, Part, Reasoning, Request, Role, TextFormat, Tool, ToolCall, ToolChoice, ToolMode,
};
use serde_json::{Map, Value, json};

/// Encode a neutral request as a Chat Completions JSON body.
pub fn encode(request: &Request, model: &str) -> Result<Value, UpstreamError> {
    reject_unsupported(request)?;

    let mut body = Map::new();
    body.insert("model".to_owned(), Value::String(model.to_owned()));
    body.insert(
        "messages".to_owned(),
        Value::Array(encode_messages(request)?),
    );
    body.insert("stream".to_owned(), Value::Bool(request.stream));
    if request.stream {
        body.insert("stream_options".to_owned(), json!({"include_usage": true}));
    }

    if !request.tools.is_empty() {
        body.insert(
            "tools".to_owned(),
            Value::Array(request.tools.iter().map(encode_tool).collect()),
        );
        body.insert(
            "parallel_tool_calls".to_owned(),
            Value::Bool(request.parallel_tool_calls),
        );
    }
    if let Some(choice) = &request.tool_choice {
        body.insert("tool_choice".to_owned(), encode_tool_choice(choice)?);
    }
    if let Some(temperature) = request.temperature {
        body.insert("temperature".to_owned(), json!(temperature));
    }
    if let Some(top_p) = request.top_p {
        body.insert("top_p".to_owned(), json!(top_p));
    }
    if let Some(penalty) = request.presence_penalty {
        body.insert("presence_penalty".to_owned(), json!(penalty));
    }
    if let Some(penalty) = request.frequency_penalty {
        body.insert("frequency_penalty".to_owned(), json!(penalty));
    }
    if let Some(tokens) = request.max_output_tokens {
        body.insert("max_completion_tokens".to_owned(), json!(tokens));
    }
    if let Some(format) = &request.text_format
        && let Some(value) = encode_response_format(format)
    {
        body.insert("response_format".to_owned(), value);
    }
    if let Some(effort) = request.reasoning_effort {
        body.insert(
            "reasoning_effort".to_owned(),
            Value::String(effort.as_str().to_owned()),
        );
    }
    if let Some(key) = &request.prompt_cache_key {
        body.insert("prompt_cache_key".to_owned(), Value::String(key.clone()));
    }

    Ok(Value::Object(body))
}

fn reject_unsupported(request: &Request) -> Result<(), UpstreamError> {
    if request.background {
        return Err(UpstreamError::unsupported(
            "background responses are not supported",
        ));
    }
    if request.previous_response_id.is_some() {
        return Err(UpstreamError::unsupported(
            "previous_response_id requires a response store",
        ));
    }
    if matches!(request.tool_choice, Some(ToolChoice::Allowed { .. })) {
        return Err(UpstreamError::unsupported(
            "allowed_tools is not supported by the OpenAI Chat adapter",
        ));
    }
    Ok(())
}

fn encode_messages(request: &Request) -> Result<Vec<Value>, UpstreamError> {
    let mut messages = Vec::new();
    let mut pending_reasoning = Vec::new();

    if let Some(instructions) = &request.instructions {
        messages.push(json!({
            "role": "system",
            "content": instructions,
        }));
    }

    for item in &request.input {
        match item {
            Item::Message(message) => {
                if message.role == Role::Assistant {
                    messages.push(encode_message(
                        message,
                        std::mem::take(&mut pending_reasoning),
                    )?);
                } else {
                    flush_reasoning(&mut messages, &mut pending_reasoning);
                    messages.push(encode_message(message, Vec::new())?);
                }
            }
            Item::ToolCall(call) => {
                attach_tool_call(&mut messages, call, std::mem::take(&mut pending_reasoning));
            }
            Item::ToolOutput(output) => {
                flush_reasoning(&mut messages, &mut pending_reasoning);
                messages.push(json!({
                    "role": "tool",
                    "tool_call_id": output.call_id,
                    "content": encode_text_parts(&output.parts)?,
                }));
            }
            Item::Reasoning(reasoning) => {
                if let Some(text) = encode_reasoning(reasoning) {
                    pending_reasoning.push(text);
                }
            }
            Item::Compaction(_) => {
                return Err(UpstreamError::unsupported(
                    "compaction input is not supported",
                ));
            }
            Item::ItemReference(_) => {
                return Err(UpstreamError::unsupported(
                    "item references require a response store",
                ));
            }
        }
    }

    flush_reasoning(&mut messages, &mut pending_reasoning);
    Ok(messages)
}

/// Encode a replayable raw trace as Chat Completions `reasoning_content`.
///
/// This adapter serves endpoints that expose their reasoning in the clear, so
/// it replays `content` only. `summary` is a display view and is never sent
/// upstream, and `encrypted_content` belongs to another dialect: replaying an
/// opaque blob to a provider that did not mint it is an upstream error.
///
/// `reasoning_content` is the field every OpenAI-compatible reasoning provider
/// reads (DeepSeek, vLLM, NVIDIA NIM, SGLang), and OpenRouter accepts it as an
/// alias for its own `reasoning`, so one field covers them all.
fn encode_reasoning(reasoning: &Reasoning) -> Option<String> {
    if reasoning.format.is_some() || reasoning.encrypted_content.is_some() {
        return None;
    }
    joined_reasoning(&reasoning.content)
}

fn joined_reasoning(blocks: &[String]) -> Option<String> {
    let text = blocks
        .iter()
        .filter(|text| !text.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join("\n\n");
    (!text.is_empty()).then_some(text)
}

fn take_reasoning(blocks: &mut Vec<String>) -> Option<String> {
    joined_reasoning(&std::mem::take(blocks))
}

/// Attach replayed reasoning to a message, keeping any blocks already there.
fn attach_reasoning(message: &mut Value, blocks: &mut Vec<String>) {
    let Some(text) = take_reasoning(blocks) else {
        return;
    };
    let merged = match message.get("reasoning_content").and_then(Value::as_str) {
        Some(existing) => format!("{existing}\n\n{text}"),
        None => text,
    };
    message["reasoning_content"] = Value::String(merged);
}

fn flush_reasoning(messages: &mut Vec<Value>, pending: &mut Vec<String>) {
    let Some(text) = take_reasoning(pending) else {
        return;
    };
    messages.push(json!({
        "role": "assistant",
        "content": Value::Null,
        "reasoning_content": text,
    }));
}

fn encode_message(message: &Message, mut reasoning: Vec<String>) -> Result<Value, UpstreamError> {
    let mut encoded = json!({
        "role": role_name(message.role),
        "content": encode_content(&message.parts)?,
    });
    attach_reasoning(&mut encoded, &mut reasoning);
    Ok(encoded)
}

fn attach_tool_call(messages: &mut Vec<Value>, call: &ToolCall, mut reasoning: Vec<String>) {
    if let Some(last) = messages.last_mut() {
        let is_assistant = last.get("role").and_then(Value::as_str) == Some("assistant");
        if is_assistant {
            attach_reasoning(last, &mut reasoning);
            match last.get_mut("tool_calls").and_then(Value::as_array_mut) {
                Some(calls) => {
                    calls.push(encode_tool_call(call));
                    return;
                }
                None => {
                    last["tool_calls"] = json!([encode_tool_call(call)]);
                    return;
                }
            }
        }
    }

    let mut encoded = json!({
        "role": "assistant",
        "content": Value::Null,
        "tool_calls": [encode_tool_call(call)],
    });
    attach_reasoning(&mut encoded, &mut reasoning);
    messages.push(encoded);
}

fn encode_tool_call(call: &ToolCall) -> Value {
    json!({
        "id": call.call_id,
        "type": "function",
        "function": {
            "name": call.name,
            "arguments": call.arguments,
        },
    })
}

fn encode_content(parts: &[Part]) -> Result<Value, UpstreamError> {
    if parts.iter().any(|part| matches!(part, Part::Image { .. })) {
        let mut encoded = Vec::new();
        for part in parts {
            match part {
                Part::Text(text) | Part::ReasoningText(text) | Part::SummaryText(text) => {
                    encoded.push(json!({"type": "text", "text": text}));
                }
                Part::Refusal(refusal) => {
                    encoded.push(json!({"type": "text", "text": refusal}));
                }
                Part::Image { url, detail } => {
                    let mut image_url = Map::new();
                    image_url.insert("url".to_owned(), Value::String(url.clone()));
                    if let Some(detail) = detail {
                        image_url.insert("detail".to_owned(), Value::String(detail.clone()));
                    }
                    encoded.push(json!({
                        "type": "image_url",
                        "image_url": Value::Object(image_url),
                    }));
                }
                Part::File { .. } => {
                    return Err(UpstreamError::unsupported(
                        "input_file is not supported by the OpenAI Chat adapter",
                    ));
                }
                Part::Video { .. } => {
                    return Err(UpstreamError::unsupported(
                        "input_video is not supported by the OpenAI Chat adapter",
                    ));
                }
            }
        }
        return Ok(Value::Array(encoded));
    }

    Ok(Value::String(encode_text_parts(parts)?))
}

fn encode_text_parts(parts: &[Part]) -> Result<String, UpstreamError> {
    let mut text = String::new();
    for part in parts {
        match part {
            Part::Text(value) | Part::ReasoningText(value) | Part::SummaryText(value) => {
                text.push_str(value);
            }
            Part::Refusal(value) => text.push_str(value),
            Part::File { .. } => {
                return Err(UpstreamError::unsupported(
                    "input_file is not supported by the OpenAI Chat adapter",
                ));
            }
            Part::Video { .. } => {
                return Err(UpstreamError::unsupported(
                    "input_video is not supported by the OpenAI Chat adapter",
                ));
            }
            Part::Image { .. } => {
                return Err(UpstreamError::unsupported(
                    "images are not supported in this message position",
                ));
            }
        }
    }
    Ok(text)
}

fn encode_tool(tool: &Tool) -> Value {
    let mut function = Map::new();
    function.insert("name".to_owned(), Value::String(tool.name.clone()));
    if let Some(description) = &tool.description {
        function.insert("description".to_owned(), Value::String(description.clone()));
    }
    if let Some(parameters) = &tool.parameters {
        function.insert("parameters".to_owned(), parameters.clone());
    }
    if let Some(strict) = tool.strict {
        function.insert("strict".to_owned(), Value::Bool(strict));
    }

    json!({
        "type": "function",
        "function": Value::Object(function),
    })
}

fn encode_tool_choice(choice: &ToolChoice) -> Result<Value, UpstreamError> {
    match choice {
        ToolChoice::Mode(mode) => Ok(Value::String(mode_name(*mode).to_owned())),
        ToolChoice::Function(name) => Ok(json!({
            "type": "function",
            "function": {"name": name},
        })),
        ToolChoice::Allowed { .. } => Err(UpstreamError::unsupported(
            "allowed_tools is not supported by the OpenAI Chat adapter",
        )),
    }
}

fn encode_response_format(format: &TextFormat) -> Option<Value> {
    match format {
        TextFormat::Text => None,
        TextFormat::JsonObject => Some(json!({"type": "json_object"})),
        TextFormat::JsonSchema {
            name,
            description,
            schema,
            strict,
        } => {
            let mut json_schema = Map::new();
            json_schema.insert("name".to_owned(), Value::String(name.clone()));
            if let Some(description) = description {
                json_schema.insert("description".to_owned(), Value::String(description.clone()));
            }
            if let Some(schema) = schema {
                json_schema.insert("schema".to_owned(), schema.clone());
            }
            json_schema.insert("strict".to_owned(), Value::Bool(*strict));
            Some(json!({
                "type": "json_schema",
                "json_schema": Value::Object(json_schema),
            }))
        }
    }
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::User => "user",
        Role::Assistant => "assistant",
        Role::System => "system",
        Role::Developer => "developer",
        Role::Tool => "tool",
    }
}

fn mode_name(mode: ToolMode) -> &'static str {
    match mode {
        ToolMode::None => "none",
        ToolMode::Auto => "auto",
        ToolMode::Required => "required",
    }
}
