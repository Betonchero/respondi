//! Encoding neutral requests as Gemini Interactions payloads.

use std::collections::BTreeMap;

use respondi_core::UpstreamError;
use respondi_ir::{Item, Part, Request, Role, TextFormat, Tool, ToolChoice, ToolMode};
use serde_json::{Map, Value, json};

/// Encode a neutral request as an `interactions.create` JSON body.
pub fn encode(request: &Request, model: &str) -> Result<Value, UpstreamError> {
    encode_with(request, model, crate::REASONING_FORMAT)
}

/// Encode a neutral request with a reasoning dialect.
pub fn encode_with(
    request: &Request,
    model: &str,
    reasoning_format: &str,
) -> Result<Value, UpstreamError> {
    reject_unsupported(request)?;

    let mut body = Map::new();
    body.insert("model".to_owned(), Value::String(model.to_owned()));
    body.insert(
        "input".to_owned(),
        Value::Array(encode_input(request, reasoning_format)?),
    );
    body.insert("stream".to_owned(), Value::Bool(request.stream));
    body.insert("store".to_owned(), Value::Bool(false));

    if let Some(instructions) = &request.instructions
        && !instructions.trim().is_empty()
    {
        body.insert(
            "system_instruction".to_owned(),
            Value::String(instructions.clone()),
        );
    }

    if !request.metadata.is_empty() {
        // Interactions `labels` accept a narrower grammar than OpenResponses
        // `metadata`, so only the entries the API would accept are forwarded.
        let labels: Map<String, Value> = request
            .metadata
            .iter()
            .filter(|(key, value)| label_key(key) && label_value(value))
            .map(|(key, value)| (key.clone(), Value::String(value.clone())))
            .collect();
        if !labels.is_empty() {
            body.insert("labels".to_owned(), Value::Object(labels));
        }
    }

    if !request.tools.is_empty() {
        body.insert(
            "tools".to_owned(),
            Value::Array(request.tools.iter().map(encode_tool).collect()),
        );
    }

    let mut generation_config = Map::new();
    if let Some(tokens) = request.max_output_tokens {
        generation_config.insert("max_output_tokens".to_owned(), json!(tokens));
    }
    if let Some(effort) = request.reasoning_effort {
        generation_config.insert(
            "thinking_level".to_owned(),
            Value::String(thinking_level(effort).to_owned()),
        );
        generation_config.insert(
            "thinking_summaries".to_owned(),
            Value::String("auto".to_owned()),
        );
    }
    if let Some(choice) = &request.tool_choice {
        generation_config.insert("tool_choice".to_owned(), encode_tool_choice(choice));
    }
    if !generation_config.is_empty() {
        body.insert(
            "generation_config".to_owned(),
            Value::Object(generation_config),
        );
    }

    // `response_format` is a top-level Interaction field, not a
    // `generation_config` member.
    if let Some(format) = &request.text_format
        && let Some(value) = encode_response_format(format)
    {
        body.insert("response_format".to_owned(), value);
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
    Ok(())
}

fn encode_input(request: &Request, reasoning_format: &str) -> Result<Vec<Value>, UpstreamError> {
    let mut steps = Vec::new();
    let mut call_names = BTreeMap::new();
    let mut thought_available = false;

    for item in &request.input {
        match item {
            Item::Message(message) => match message.role {
                Role::System | Role::Developer => {
                    // `system_input` is the step with the same authority as the
                    // top-level system instruction, so keep it positional
                    // instead of hoisting it into `system_instruction`.
                    let content = system_content(&message.parts)?;
                    if content.is_empty() {
                        continue;
                    }
                    thought_available = false;
                    steps.push(json!({
                        "type": "system_input",
                        "content": content,
                    }));
                }
                Role::User => {
                    thought_available = false;
                    steps.push(json!({
                        "type": "user_input",
                        "content": content_parts(&message.parts, true)?,
                    }));
                }
                Role::Assistant => {
                    thought_available = false;
                    steps.push(json!({
                        "type": "model_output",
                        "content": content_parts(&message.parts, true)?,
                    }));
                }
                Role::Tool => {
                    return Err(UpstreamError::unsupported(
                        "tool messages need a call_id; send a function call output item",
                    ));
                }
            },
            Item::Reasoning(reasoning) => {
                // A thought step's `signature` is required and its `summary`
                // is optional (ai.google.dev/gemini-api/docs/thinking), unlike
                // Anthropic, which pairs the signature with the thinking text.
                // Gemini also binds the signature to its own dialect, so only
                // an exact `format` match authorizes it and a step without one
                // could not be valid input anyway.
                if reasoning.format.as_deref() != Some(reasoning_format) {
                    continue;
                }
                let Some(signature) = reasoning
                    .encrypted_content
                    .as_deref()
                    .filter(|signature| !signature.is_empty())
                else {
                    continue;
                };

                let mut thought = Map::new();
                thought.insert("type".to_owned(), Value::String("thought".to_owned()));
                thought.insert("signature".to_owned(), Value::String(signature.to_owned()));
                if !reasoning.summary.is_empty() {
                    thought.insert(
                        "summary".to_owned(),
                        Value::Array(
                            reasoning
                                .summary
                                .iter()
                                .map(|text| text_content_value(text))
                                .collect(),
                        ),
                    );
                }
                steps.push(Value::Object(thought));
                thought_available = true;
            }
            Item::ToolCall(call) => {
                call_names.insert(call.call_id.clone(), call.name.clone());
                if thought_available {
                    steps.push(json!({
                        "type": "function_call",
                        "id": call.call_id,
                        "name": call.name,
                        "arguments": encoded_arguments(&call.arguments)?,
                    }));
                }
            }
            Item::ToolOutput(output) => {
                thought_available = false;
                let name = call_names
                    .get(&output.call_id)
                    .map(String::as_str)
                    .unwrap_or("");
                steps.push(function_result(Some(&output.call_id), name, &output.parts)?);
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

    Ok(steps)
}

fn function_result(
    call_id: Option<&str>,
    name: &str,
    parts: &[Part],
) -> Result<Value, UpstreamError> {
    let mut result = Map::new();
    result.insert(
        "type".to_owned(),
        Value::String("function_result".to_owned()),
    );
    if let Some(call_id) = call_id {
        result.insert("call_id".to_owned(), Value::String(call_id.to_owned()));
    }
    if !name.is_empty() {
        result.insert("name".to_owned(), Value::String(name.to_owned()));
    }
    result.insert("result".to_owned(), Value::Array(tool_result_parts(parts)?));
    Ok(Value::Object(result))
}

fn content_parts(parts: &[Part], allow_media: bool) -> Result<Vec<Value>, UpstreamError> {
    let mut encoded = Vec::new();
    for part in parts {
        match part {
            Part::Text(text) | Part::ReasoningText(text) | Part::SummaryText(text) => {
                encoded.push(text_content_value(text));
            }
            Part::Refusal(refusal) => encoded.push(text_content_value(refusal)),
            Part::Image { url, .. } => encoded.push(media_content("image", url)?),
            Part::Video { url } => {
                if !allow_media {
                    return Err(UpstreamError::unsupported(
                        "video input is not supported in this position",
                    ));
                }
                encoded.push(media_content("video", url)?);
            }
            Part::File {
                file_data,
                file_url,
                ..
            } => {
                if !allow_media {
                    return Err(UpstreamError::unsupported(
                        "file input is not supported in this position",
                    ));
                }
                encoded.push(file_content(file_data.as_deref(), file_url.as_deref())?);
            }
        }
    }
    Ok(encoded)
}

fn tool_result_parts(parts: &[Part]) -> Result<Vec<Value>, UpstreamError> {
    let mut encoded = Vec::new();
    for part in parts {
        match part {
            Part::Text(text) | Part::ReasoningText(text) | Part::SummaryText(text) => {
                encoded.push(text_content_value(text));
            }
            Part::Refusal(refusal) => encoded.push(text_content_value(refusal)),
            Part::Image { url, .. } => encoded.push(media_content("image", url)?),
            Part::Video { .. } | Part::File { .. } => {
                return Err(UpstreamError::unsupported(
                    "function results support text and images only",
                ));
            }
        }
    }
    Ok(encoded)
}

fn system_content(parts: &[Part]) -> Result<Vec<Value>, UpstreamError> {
    let mut content = Vec::new();
    for part in parts {
        match part {
            Part::Text(text) | Part::ReasoningText(text) | Part::SummaryText(text) => {
                content.push(text_content_value(text));
            }
            Part::Refusal(refusal) => content.push(text_content_value(refusal)),
            Part::Image { .. } | Part::Video { .. } | Part::File { .. } => {
                return Err(UpstreamError::unsupported(
                    "system instructions support text only",
                ));
            }
        }
    }
    Ok(content)
}

fn text_content_value(text: &str) -> Value {
    json!({"type": "text", "text": text})
}

fn media_content(kind: &str, url: &str) -> Result<Value, UpstreamError> {
    let mut content = Map::new();
    content.insert("type".to_owned(), Value::String(kind.to_owned()));

    if let Some((mime_type, data)) = parse_data_url(url) {
        content.insert("data".to_owned(), Value::String(data));
        content.insert("mime_type".to_owned(), Value::String(mime_type));
    } else if url.starts_with("https://") || url.starts_with("gs://") {
        content.insert("uri".to_owned(), Value::String(url.to_owned()));
    } else {
        return Err(UpstreamError::invalid(
            Some("input"),
            format!("unsupported {kind} URL; expected a data URL, HTTPS URL, or gs:// URI"),
        ));
    }

    Ok(Value::Object(content))
}

fn file_content(data: Option<&str>, url: Option<&str>) -> Result<Value, UpstreamError> {
    if let Some(url) = url {
        return media_content("document", url);
    }
    let Some(data) = data else {
        return Err(UpstreamError::invalid(
            Some("input"),
            "file input needs file_data or file_url",
        ));
    };

    let mut content = Map::new();
    content.insert("type".to_owned(), Value::String("document".to_owned()));
    if let Some((mime_type, data)) = parse_data_url(data) {
        content.insert("data".to_owned(), Value::String(data));
        content.insert("mime_type".to_owned(), Value::String(mime_type));
    } else {
        content.insert("data".to_owned(), Value::String(data.to_owned()));
    }
    Ok(Value::Object(content))
}

fn parse_data_url(value: &str) -> Option<(String, String)> {
    let rest = value.strip_prefix("data:")?;
    let (metadata, data) = rest.split_once(',')?;
    let mime_type = metadata.split(';').next().unwrap_or_default();
    if mime_type.is_empty() {
        return None;
    }
    Some((mime_type.to_owned(), data.to_owned()))
}

fn encoded_arguments(arguments: &str) -> Result<Value, UpstreamError> {
    if arguments.trim().is_empty() {
        return Ok(json!({}));
    }
    let value: Value = serde_json::from_str(arguments).map_err(|error| {
        UpstreamError::invalid(
            Some("input"),
            format!("function call arguments are not valid JSON: {error}"),
        )
    })?;
    if !value.is_object() {
        return Err(UpstreamError::invalid(
            Some("input"),
            "function call arguments must be a JSON object",
        ));
    }
    Ok(value)
}

fn encode_tool(tool: &Tool) -> Value {
    let mut function = Map::new();
    function.insert("type".to_owned(), Value::String("function".to_owned()));
    function.insert("name".to_owned(), Value::String(tool.name.clone()));
    if let Some(description) = &tool.description {
        function.insert("description".to_owned(), Value::String(description.clone()));
    }
    if let Some(parameters) = &tool.parameters {
        function.insert("parameters".to_owned(), parameters.clone());
    }
    Value::Object(function)
}

fn encode_tool_choice(choice: &ToolChoice) -> Value {
    match choice {
        ToolChoice::Mode(mode) => Value::String(tool_mode_name(*mode).to_owned()),
        ToolChoice::Function(name) => json!({
            "allowed_tools": {
                "mode": "any",
                "tools": [name],
            },
        }),
        ToolChoice::Allowed { tools, mode } => json!({
            "allowed_tools": {
                "mode": tool_mode_name(*mode),
                "tools": tools,
            },
        }),
    }
}

fn tool_mode_name(mode: ToolMode) -> &'static str {
    match mode {
        ToolMode::None => "none",
        ToolMode::Auto => "auto",
        ToolMode::Required => "any",
    }
}

fn encode_response_format(format: &TextFormat) -> Option<Value> {
    match format {
        TextFormat::Text => None,
        TextFormat::JsonObject => Some(json!({
            "type": "text",
            "mime_type": "application/json",
        })),
        TextFormat::JsonSchema { schema, .. } => {
            let mut value = Map::new();
            value.insert("type".to_owned(), Value::String("text".to_owned()));
            value.insert(
                "mime_type".to_owned(),
                Value::String("application/json".to_owned()),
            );
            if let Some(schema) = schema {
                value.insert("schema".to_owned(), schema.clone());
            }
            Some(Value::Object(value))
        }
    }
}

fn thinking_level(effort: respondi_ir::ReasoningEffort) -> &'static str {
    match effort {
        respondi_ir::ReasoningEffort::None => "minimal",
        respondi_ir::ReasoningEffort::Low => "low",
        respondi_ir::ReasoningEffort::Medium => "medium",
        respondi_ir::ReasoningEffort::High | respondi_ir::ReasoningEffort::XHigh => "high",
    }
}

fn label_key(key: &str) -> bool {
    let mut chars = key.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    key.chars().count() <= 63 && first.is_alphabetic() && label_char(first) && chars.all(label_char)
}

fn label_value(value: &str) -> bool {
    value.chars().count() <= 63 && value.chars().all(label_char)
}

fn label_char(value: char) -> bool {
    !value.is_uppercase() && (value.is_alphanumeric() || value == '_' || value == '-')
}
