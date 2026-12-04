//! Encoding neutral requests as OpenAI Responses payloads.

use respondi_core::{ReasoningFormat, UpstreamError};
use respondi_ir::{
    Compaction, Item, Message, Part, Reasoning, Request, Role, TextFormat, Tool, ToolCall,
    ToolChoice, ToolMode, ToolOutput,
};
use serde_json::{Map, Value, json};

/// Encode a neutral request as an OpenAI Responses JSON body.
///
/// Encrypted reasoning is dropped; only raw traces replay. Use
/// [`encode_with`] to select a different reasoning policy.
pub fn encode(request: &Request, model: &str) -> Result<Value, UpstreamError> {
    encode_with(request, model, &ReasoningFormat::default(), true)
}

/// Encode a neutral request with an explicit reasoning policy.
pub fn encode_with(
    request: &Request,
    model: &str,
    reasoning_format: &ReasoningFormat,
    reasoning_model_check: bool,
) -> Result<Value, UpstreamError> {
    reject_unsupported(request)?;

    let mut body = Map::new();
    body.insert("model".to_owned(), Value::String(model.to_owned()));
    body.insert(
        "input".to_owned(),
        Value::Array(encode_input(
            &request.input,
            model,
            reasoning_format,
            reasoning_model_check,
        )?),
    );
    body.insert("stream".to_owned(), Value::Bool(request.stream));
    body.insert("store".to_owned(), Value::Bool(false));

    if let Some(instructions) = &request.instructions
        && !instructions.trim().is_empty()
    {
        body.insert(
            "instructions".to_owned(),
            Value::String(instructions.clone()),
        );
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
        body.insert("max_output_tokens".to_owned(), json!(tokens));
    }
    if let Some(calls) = request.max_tool_calls {
        body.insert("max_tool_calls".to_owned(), json!(calls));
    }
    if let Some(format) = &request.text_format
        && let Some(value) = encode_text_format(format)
    {
        body.insert("text".to_owned(), json!({"format": value}));
    }
    if let Some(effort) = request.reasoning_effort {
        body.insert("reasoning".to_owned(), json!({"effort": effort.as_str()}));
    }
    if !request.metadata.is_empty() {
        body.insert(
            "metadata".to_owned(),
            Value::Object(
                request
                    .metadata
                    .iter()
                    .map(|(key, value)| (key.clone(), Value::String(value.clone())))
                    .collect(),
            ),
        );
    }
    if let Some(identifier) = &request.safety_identifier {
        body.insert(
            "safety_identifier".to_owned(),
            Value::String(identifier.clone()),
        );
    }
    if let Some(key) = &request.prompt_cache_key {
        body.insert("prompt_cache_key".to_owned(), Value::String(key.clone()));
    }

    let include = encode_include(&request.include)?;
    if !include.is_empty() {
        body.insert("include".to_owned(), Value::Array(include));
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
            "allowed_tools is not supported by the OpenAI Responses adapter",
        ));
    }
    if request.top_logprobs.is_some_and(|value| value != 0) {
        return Err(UpstreamError::invalid(
            Some("top_logprobs"),
            "top_logprobs are not supported by the OpenAI Responses adapter",
        ));
    }
    Ok(())
}

fn encode_include(include: &[String]) -> Result<Vec<Value>, UpstreamError> {
    let mut encoded = Vec::new();
    for value in include {
        match value.as_str() {
            "reasoning.encrypted_content" => {
                encoded.push(Value::String(value.clone()));
            }
            "message.output_text.logprobs" => {
                return Err(UpstreamError::invalid(
                    Some("include"),
                    "message.output_text.logprobs is not supported by the OpenAI Responses adapter",
                ));
            }
            other => {
                return Err(UpstreamError::invalid(
                    Some("include"),
                    format!("{other:?} is not supported by the OpenAI Responses adapter"),
                ));
            }
        }
    }
    Ok(encoded)
}

fn encode_input(
    items: &[Item],
    model: &str,
    reasoning_format: &ReasoningFormat,
    reasoning_model_check: bool,
) -> Result<Vec<Value>, UpstreamError> {
    let mut encoded = Vec::new();
    for item in items {
        match item {
            Item::Message(message) => encoded.push(encode_message(message)?),
            Item::Reasoning(reasoning) => {
                if let Some(value) =
                    encode_reasoning(reasoning, model, reasoning_format, reasoning_model_check)
                {
                    encoded.push(value);
                }
            }
            Item::ToolCall(call) => encoded.push(encode_tool_call(call)),
            Item::ToolOutput(output) => encoded.push(encode_tool_output(output)?),
            Item::Compaction(compaction) => encoded.push(encode_compaction(compaction)),
            Item::ItemReference(_) => {
                return Err(UpstreamError::unsupported(
                    "item references require a response store",
                ));
            }
        }
    }
    Ok(encoded)
}

fn encode_message(message: &Message) -> Result<Value, UpstreamError> {
    if message.role == Role::Tool {
        return Err(UpstreamError::unsupported(
            "tool messages need a call_id; send a function call output item",
        ));
    }

    let mut encoded = Map::new();
    encoded.insert("type".to_owned(), Value::String("message".to_owned()));
    encoded.insert(
        "role".to_owned(),
        Value::String(role_name(message.role).to_owned()),
    );
    encoded.insert(
        "content".to_owned(),
        Value::Array(encode_message_content(
            &message.parts,
            message.role == Role::Assistant,
        )?),
    );
    Ok(Value::Object(encoded))
}

fn encode_message_content(parts: &[Part], assistant: bool) -> Result<Vec<Value>, UpstreamError> {
    let mut encoded = Vec::new();
    for part in parts {
        match part {
            Part::Text(text) | Part::ReasoningText(text) | Part::SummaryText(text) => {
                encoded.push(text_content(text, assistant));
            }
            Part::Refusal(refusal) => {
                if assistant {
                    encoded.push(json!({"type": "refusal", "refusal": refusal}));
                } else {
                    encoded.push(text_content(refusal, false));
                }
            }
            Part::Image { url, detail } => {
                if assistant {
                    return Err(UpstreamError::unsupported(
                        "assistant messages support text only",
                    ));
                }
                let mut image = Map::new();
                image.insert("type".to_owned(), Value::String("input_image".to_owned()));
                image.insert("image_url".to_owned(), Value::String(url.clone()));
                if let Some(detail) = detail {
                    image.insert("detail".to_owned(), Value::String(detail.clone()));
                }
                encoded.push(Value::Object(image));
            }
            Part::File {
                filename,
                file_data,
                file_url,
            } => {
                if assistant {
                    return Err(UpstreamError::unsupported(
                        "assistant messages support text only",
                    ));
                }
                encoded.push(encode_file(
                    filename.as_deref(),
                    file_data.as_deref(),
                    file_url.as_deref(),
                )?);
            }
            Part::Video { .. } => {
                return Err(UpstreamError::unsupported(
                    "video input is not supported by the OpenAI Responses adapter",
                ));
            }
        }
    }
    Ok(encoded)
}

fn text_content(text: &str, assistant: bool) -> Value {
    let type_ = if assistant {
        "output_text"
    } else {
        "input_text"
    };
    json!({"type": type_, "text": text})
}

fn encode_file(
    filename: Option<&str>,
    file_data: Option<&str>,
    file_url: Option<&str>,
) -> Result<Value, UpstreamError> {
    let mut file = Map::new();
    file.insert("type".to_owned(), Value::String("input_file".to_owned()));
    if let Some(data) = file_data {
        file.insert("file_data".to_owned(), Value::String(data.to_owned()));
    } else if file_url.is_some() {
        return Err(UpstreamError::unsupported(
            "input_file URLs are not supported by the OpenAI Responses adapter; send file_data",
        ));
    } else {
        return Err(UpstreamError::invalid(
            Some("input"),
            "file input needs file_data",
        ));
    }
    if let Some(filename) = filename {
        file.insert("filename".to_owned(), Value::String(filename.to_owned()));
    }
    Ok(Value::Object(file))
}

fn encode_reasoning(
    reasoning: &Reasoning,
    model: &str,
    reasoning_format: &ReasoningFormat,
    reasoning_model_check: bool,
) -> Option<Value> {
    // A raw trace is safe for any model, so it is replayed broadly. The
    // summary is a display view, never a trace: it is never sent back.
    let content: Vec<&String> = reasoning
        .content
        .iter()
        .filter(|text| !text.is_empty())
        .collect();

    // A blob is only meaningful to the dialect that minted it, and by default
    // only to the exact model. An absent or mismatched dialect drops it.
    let replayable = reasoning_format.accepts(reasoning.format.as_deref())
        && (!reasoning_model_check || reasoning.model.as_deref() == Some(model));
    let blob = reasoning
        .encrypted_content
        .as_deref()
        .filter(|value| !value.is_empty())
        .filter(|_| replayable);

    if content.is_empty() && blob.is_none() {
        return None;
    }

    let mut item = Map::new();
    item.insert("type".to_owned(), Value::String("reasoning".to_owned()));
    if let Some(id) = &reasoning.id {
        item.insert("id".to_owned(), Value::String(id.clone()));
    }
    if !content.is_empty() {
        item.insert(
            "content".to_owned(),
            Value::Array(
                content
                    .into_iter()
                    .map(|text| json!({"type": "reasoning_text", "text": text}))
                    .collect(),
            ),
        );
    }
    if let Some(blob) = blob {
        item.insert(
            "encrypted_content".to_owned(),
            Value::String(blob.to_owned()),
        );
    }
    Some(Value::Object(item))
}

fn encode_tool_call(call: &ToolCall) -> Value {
    let mut item = Map::new();
    item.insert("type".to_owned(), Value::String("function_call".to_owned()));
    if let Some(id) = &call.id {
        item.insert("id".to_owned(), Value::String(id.clone()));
    }
    item.insert("call_id".to_owned(), Value::String(call.call_id.clone()));
    item.insert("name".to_owned(), Value::String(call.name.clone()));
    item.insert(
        "arguments".to_owned(),
        Value::String(call.arguments.clone()),
    );
    Value::Object(item)
}

fn encode_tool_output(output: &ToolOutput) -> Result<Value, UpstreamError> {
    let mut item = Map::new();
    item.insert(
        "type".to_owned(),
        Value::String("function_call_output".to_owned()),
    );
    item.insert("call_id".to_owned(), Value::String(output.call_id.clone()));
    item.insert(
        "output".to_owned(),
        encode_tool_output_content(&output.parts)?,
    );
    Ok(Value::Object(item))
}

fn encode_tool_output_content(parts: &[Part]) -> Result<Value, UpstreamError> {
    if parts.iter().all(|part| {
        matches!(
            part,
            Part::Text(_) | Part::ReasoningText(_) | Part::SummaryText(_) | Part::Refusal(_)
        )
    }) {
        let mut text = String::new();
        for part in parts {
            match part {
                Part::Text(value) | Part::ReasoningText(value) | Part::SummaryText(value) => {
                    text.push_str(value);
                }
                Part::Refusal(value) => text.push_str(value),
                _ => unreachable!("checked above"),
            }
        }
        return Ok(Value::String(text));
    }

    let mut encoded = Vec::new();
    for part in parts {
        match part {
            Part::Text(text) | Part::ReasoningText(text) | Part::SummaryText(text) => {
                encoded.push(text_content(text, false));
            }
            Part::Refusal(refusal) => encoded.push(text_content(refusal, false)),
            Part::Image { url, detail } => {
                let mut image = Map::new();
                image.insert("type".to_owned(), Value::String("input_image".to_owned()));
                image.insert("image_url".to_owned(), Value::String(url.clone()));
                if let Some(detail) = detail {
                    image.insert("detail".to_owned(), Value::String(detail.clone()));
                }
                encoded.push(Value::Object(image));
            }
            Part::File {
                filename,
                file_data,
                file_url,
            } => encoded.push(encode_file(
                filename.as_deref(),
                file_data.as_deref(),
                file_url.as_deref(),
            )?),
            Part::Video { .. } => {
                return Err(UpstreamError::unsupported(
                    "tool results support text, images, and files only",
                ));
            }
        }
    }
    Ok(Value::Array(encoded))
}

fn encode_compaction(compaction: &Compaction) -> Value {
    let mut item = Map::new();
    item.insert("type".to_owned(), Value::String("compaction".to_owned()));
    if let Some(id) = &compaction.id {
        item.insert("id".to_owned(), Value::String(id.clone()));
    }
    item.insert(
        "encrypted_content".to_owned(),
        Value::String(compaction.encrypted_content.clone()),
    );
    Value::Object(item)
}

fn encode_tool(tool: &Tool) -> Value {
    let mut encoded = Map::new();
    encoded.insert("type".to_owned(), Value::String("function".to_owned()));
    encoded.insert("name".to_owned(), Value::String(tool.name.clone()));
    if let Some(description) = &tool.description {
        encoded.insert("description".to_owned(), Value::String(description.clone()));
    }
    if let Some(parameters) = &tool.parameters {
        encoded.insert("parameters".to_owned(), parameters.clone());
    }
    if let Some(strict) = tool.strict {
        encoded.insert("strict".to_owned(), Value::Bool(strict));
    }
    Value::Object(encoded)
}

fn encode_tool_choice(choice: &ToolChoice) -> Result<Value, UpstreamError> {
    match choice {
        ToolChoice::Mode(mode) => Ok(Value::String(mode_name(*mode).to_owned())),
        ToolChoice::Function(name) => Ok(json!({"type": "function", "name": name})),
        ToolChoice::Allowed { .. } => Err(UpstreamError::unsupported(
            "allowed_tools is not supported by the OpenAI Responses adapter",
        )),
    }
}

fn encode_text_format(format: &TextFormat) -> Option<Value> {
    match format {
        TextFormat::Text => None,
        TextFormat::JsonObject => Some(json!({"type": "json_object"})),
        TextFormat::JsonSchema {
            name,
            description,
            schema,
            strict,
        } => {
            let mut encoded = Map::new();
            encoded.insert("type".to_owned(), Value::String("json_schema".to_owned()));
            encoded.insert("name".to_owned(), Value::String(name.clone()));
            if let Some(description) = description {
                encoded.insert("description".to_owned(), Value::String(description.clone()));
            }
            if let Some(schema) = schema {
                encoded.insert("schema".to_owned(), schema.clone());
            }
            encoded.insert("strict".to_owned(), Value::Bool(*strict));
            Some(Value::Object(encoded))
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
