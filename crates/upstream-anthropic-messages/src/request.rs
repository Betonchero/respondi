//! Encoding neutral requests as Anthropic Messages payloads.

use respondi_core::UpstreamError;
use respondi_ir::{
    Item, Part, Reasoning, Request, Role, TextFormat, Tool, ToolCall, ToolChoice, ToolMode,
    ToolOutput,
};
use serde_json::{Map, Value, json};

use crate::{CacheControl, DEFAULT_MAX_TOKENS};

const REDACTED_THINKING: &str = "redacted_thinking";

/// The first API version that removed the sampling parameters.
///
/// `temperature`, `top_p` and `top_k` are a 400 from this version on, so a
/// request pinned to it or later must not send them.
const SAMPLING_REMOVED_IN: &str = "2026-10-21";

/// Request-shaping knobs that come from the adapter's configuration.
#[derive(Debug, Clone, Copy)]
pub struct Options<'a> {
    /// The `anthropic-version` the client sends with this request.
    pub version: &'a str,
    /// Whether to ask for automatic prompt caching.
    pub cache_control: CacheControl,
    /// The reasoning dialect to accept when replaying a thinking block.
    pub reasoning_format: &'a str,
}

impl Options<'_> {
    /// Whether the pinned API version still accepts the sampling parameters.
    fn sampling_allowed(&self) -> bool {
        // ISO dates compare lexicographically, and the header is dated.
        self.version < SAMPLING_REMOVED_IN
    }
}

impl Default for Options<'_> {
    fn default() -> Self {
        Self {
            version: crate::ANTHROPIC_VERSION,
            cache_control: CacheControl::default(),
            reasoning_format: crate::REASONING_FORMAT,
        }
    }
}

/// Encode a neutral request as a Messages JSON body with default options.
pub fn encode(request: &Request, model: &str) -> Result<Value, UpstreamError> {
    encode_with(request, model, &Options::default())
}

/// Encode a neutral request as a Messages JSON body.
pub fn encode_with(
    request: &Request,
    model: &str,
    options: &Options<'_>,
) -> Result<Value, UpstreamError> {
    reject_unsupported(request)?;

    let prefix_len = leading_instruction_len(request);

    let mut body = Map::new();
    body.insert("model".to_owned(), Value::String(model.to_owned()));
    body.insert(
        "max_tokens".to_owned(),
        json!(request.max_output_tokens.unwrap_or(DEFAULT_MAX_TOKENS)),
    );
    body.insert("stream".to_owned(), Value::Bool(request.stream));

    if let Some(system) = system_prompt(request, prefix_len)? {
        body.insert("system".to_owned(), Value::String(system));
    }

    let messages = encode_messages(request, prefix_len, options.reasoning_format)?;
    if messages.is_empty() {
        return Err(UpstreamError::invalid(
            Some("input"),
            "Anthropic Messages requires at least one message",
        ));
    }
    body.insert("messages".to_owned(), Value::Array(messages));

    if !request.tools.is_empty() {
        body.insert(
            "tools".to_owned(),
            Value::Array(request.tools.iter().map(encode_tool).collect()),
        );
    }

    match &request.tool_choice {
        Some(choice) => {
            body.insert(
                "tool_choice".to_owned(),
                encode_tool_choice(choice, request.parallel_tool_calls)?,
            );
        }
        None if !request.tools.is_empty() && !request.parallel_tool_calls => {
            body.insert(
                "tool_choice".to_owned(),
                json!({"type": "auto", "disable_parallel_tool_use": true}),
            );
        }
        None => {}
    }

    if options.sampling_allowed() {
        if let Some(temperature) = request.temperature {
            body.insert("temperature".to_owned(), json!(temperature));
        }
        if let Some(top_p) = request.top_p {
            body.insert("top_p".to_owned(), json!(top_p));
        }
    }

    let mut output_config = Map::new();
    if let Some(effort) = request.reasoning_effort {
        match effort {
            respondi_ir::ReasoningEffort::None => {
                body.insert("thinking".to_owned(), json!({"type": "disabled"}));
            }
            _ => {
                body.insert(
                    "thinking".to_owned(),
                    json!({"type": "adaptive", "display": "summarized"}),
                );
                output_config.insert(
                    "effort".to_owned(),
                    Value::String(effort.as_str().to_owned()),
                );
            }
        }
    }
    if let Some(format) = &request.text_format
        && let Some(value) = encode_output_format(format)
    {
        output_config.insert("format".to_owned(), value);
    }
    if !output_config.is_empty() {
        body.insert("output_config".to_owned(), Value::Object(output_config));
    }

    if let Some(user_id) = request
        .safety_identifier
        .clone()
        .or_else(|| request.metadata.get("user_id").cloned())
    {
        body.insert("metadata".to_owned(), json!({"user_id": user_id}));
    }

    // One top-level marker lets the service advance the cache breakpoint over
    // the conversation prefix, so each turn reads the last one from cache.
    if options.cache_control == CacheControl::Auto {
        body.insert("cache_control".to_owned(), json!({"type": "ephemeral"}));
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
            "allowed_tools is not supported by the Anthropic Messages adapter",
        ));
    }
    Ok(())
}

fn leading_instruction_len(request: &Request) -> usize {
    request
        .input
        .iter()
        .take_while(|item| {
            matches!(
                item,
                Item::Message(message)
                    if matches!(message.role, Role::System | Role::Developer)
            )
        })
        .count()
}

fn system_prompt(request: &Request, prefix_len: usize) -> Result<Option<String>, UpstreamError> {
    let mut parts = Vec::new();
    if let Some(instructions) = &request.instructions
        && !instructions.trim().is_empty()
    {
        parts.push(instructions.clone());
    }
    for item in request.input.iter().take(prefix_len) {
        if let Item::Message(message) = item {
            parts.push(text_parts(&message.parts)?);
        }
    }

    let joined = parts
        .into_iter()
        .filter(|part| !part.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    Ok((!joined.is_empty()).then_some(joined))
}

struct OutgoingMessage {
    role: &'static str,
    blocks: Vec<Value>,
}

impl OutgoingMessage {
    fn into_value(self) -> Value {
        if self.role == "system" {
            let text = self
                .blocks
                .iter()
                .filter_map(|block| block.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n\n");
            json!({"role": "system", "content": text})
        } else {
            json!({"role": self.role, "content": self.blocks})
        }
    }
}

fn encode_messages(
    request: &Request,
    prefix_len: usize,
    reasoning_format: &str,
) -> Result<Vec<Value>, UpstreamError> {
    let mut messages: Vec<OutgoingMessage> = Vec::new();

    for (index, item) in request.input.iter().enumerate() {
        match item {
            Item::Message(message) => match message.role {
                Role::System | Role::Developer => {
                    // Leading instructions are hoisted into the request-level
                    // system prompt. Later ones stay positional so that adding
                    // an instruction mid-conversation does not mutate the
                    // cached prompt prefix.
                    if index < prefix_len {
                        continue;
                    }
                    let text = text_parts(&message.parts)?;
                    if text.trim().is_empty() {
                        continue;
                    }
                    messages.push(OutgoingMessage {
                        role: "system",
                        blocks: vec![text_block(&text)],
                    });
                }
                Role::User => {
                    let blocks = message_blocks(&message.parts, false)?;
                    if !blocks.is_empty() {
                        push_blocks(&mut messages, "user", blocks);
                    }
                }
                Role::Assistant => {
                    let blocks = message_blocks(&message.parts, true)?;
                    if !blocks.is_empty() {
                        push_blocks(&mut messages, "assistant", blocks);
                    }
                }
                Role::Tool => {
                    return Err(UpstreamError::unsupported(
                        "tool messages need a call_id; send a function call output item",
                    ));
                }
            },
            Item::Reasoning(reasoning) => {
                if let Some(block) = reasoning_block(reasoning, reasoning_format) {
                    push_assistant_block(&mut messages, block);
                }
            }
            Item::ToolCall(call) => {
                push_assistant_block(&mut messages, tool_use_block(call)?);
            }
            Item::ToolOutput(output) => {
                push_tool_result(&mut messages, tool_result_block(output)?);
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

    Ok(messages
        .into_iter()
        .map(OutgoingMessage::into_value)
        .collect())
}

fn push_blocks(messages: &mut Vec<OutgoingMessage>, role: &'static str, blocks: Vec<Value>) {
    if let Some(last) = messages.last_mut()
        && last.role == role
    {
        last.blocks.extend(blocks);
    } else {
        messages.push(OutgoingMessage { role, blocks });
    }
}

fn push_assistant_block(messages: &mut Vec<OutgoingMessage>, block: Value) {
    if let Some(last) = messages.last_mut()
        && last.role == "assistant"
    {
        last.blocks.push(block);
    } else {
        messages.push(OutgoingMessage {
            role: "assistant",
            blocks: vec![block],
        });
    }
}

fn push_tool_result(messages: &mut Vec<OutgoingMessage>, block: Value) {
    if let Some(last) = messages.last_mut()
        && last.role == "user"
    {
        // Anthropic requires tool_result blocks to precede any text in the
        // user turn that answers a tool_use batch.
        let position = last
            .blocks
            .iter()
            .take_while(|block| block.get("type").and_then(Value::as_str) == Some("tool_result"))
            .count();
        last.blocks.insert(position, block);
    } else {
        messages.push(OutgoingMessage {
            role: "user",
            blocks: vec![block],
        });
    }
}

fn message_blocks(parts: &[Part], assistant: bool) -> Result<Vec<Value>, UpstreamError> {
    let mut blocks = Vec::new();
    for part in parts {
        match part {
            Part::Text(text) | Part::ReasoningText(text) | Part::SummaryText(text) => {
                blocks.push(text_block(text));
            }
            Part::Refusal(refusal) => blocks.push(text_block(refusal)),
            Part::Image { url, .. } => {
                if assistant {
                    return Err(UpstreamError::unsupported(
                        "assistant messages support text only",
                    ));
                }
                blocks.push(image_block(url)?);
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
                blocks.push(document_block(
                    filename.as_deref(),
                    file_data.as_deref(),
                    file_url.as_deref(),
                )?);
            }
            Part::Video { .. } => {
                return Err(UpstreamError::unsupported(
                    "video input is not supported by the Anthropic Messages adapter",
                ));
            }
        }
    }
    Ok(blocks)
}

fn text_parts(parts: &[Part]) -> Result<String, UpstreamError> {
    let mut text = String::new();
    for part in parts {
        match part {
            Part::Text(value) | Part::ReasoningText(value) | Part::SummaryText(value) => {
                text.push_str(value);
            }
            Part::Refusal(value) => text.push_str(value),
            Part::Image { .. } | Part::Video { .. } | Part::File { .. } => {
                return Err(UpstreamError::unsupported(
                    "system instructions support text only",
                ));
            }
        }
    }
    Ok(text)
}

fn text_block(text: &str) -> Value {
    json!({"type": "text", "text": text})
}

/// Build a thinking block, but only for a blob this adapter minted.
///
/// A signature is bound to the provider that produced it: sending a Gemini or
/// OpenAI blob to Anthropic is rejected. Only an exact `format` match
/// authorizes replay, so an absent format (unknown provenance) is dropped too.
fn reasoning_block(reasoning: &Reasoning, reasoning_format: &str) -> Option<Value> {
    if reasoning.format.as_deref() != Some(reasoning_format) {
        return None;
    }
    let encrypted = reasoning.encrypted_content.as_deref()?;
    if encrypted.is_empty() {
        return None;
    }
    if let Some(data) = redacted_data(encrypted) {
        return Some(json!({"type": REDACTED_THINKING, "data": data}));
    }

    let text = joined_text(&reasoning.content).or_else(|| joined_text(&reasoning.summary));
    Some(json!({
        "type": "thinking",
        "thinking": text.unwrap_or_default(),
        "signature": encrypted,
    }))
}

fn joined_text(values: &[String]) -> Option<String> {
    let text = values
        .iter()
        .filter(|value| !value.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join("\n\n");
    (!text.is_empty()).then_some(text)
}

fn tool_use_block(call: &ToolCall) -> Result<Value, UpstreamError> {
    Ok(json!({
        "type": "tool_use",
        "id": call.call_id,
        "name": call.name,
        "input": encoded_arguments(&call.arguments)?,
    }))
}

fn tool_result_block(output: &ToolOutput) -> Result<Value, UpstreamError> {
    Ok(json!({
        "type": "tool_result",
        "tool_use_id": output.call_id,
        "content": tool_result_content(&output.parts)?,
    }))
}

fn tool_result_content(parts: &[Part]) -> Result<Value, UpstreamError> {
    let mut blocks = Vec::new();
    for part in parts {
        match part {
            Part::Text(text) | Part::ReasoningText(text) | Part::SummaryText(text) => {
                blocks.push(text_block(text));
            }
            Part::Refusal(refusal) => blocks.push(text_block(refusal)),
            Part::Image { url, .. } => blocks.push(image_block(url)?),
            Part::File {
                filename,
                file_data,
                file_url,
            } => blocks.push(document_block(
                filename.as_deref(),
                file_data.as_deref(),
                file_url.as_deref(),
            )?),
            Part::Video { .. } => {
                return Err(UpstreamError::unsupported(
                    "tool results support text, images, and documents only",
                ));
            }
        }
    }

    if blocks.is_empty() {
        return Ok(Value::String(String::new()));
    }
    if blocks
        .iter()
        .all(|block| block.get("type").and_then(Value::as_str) == Some("text"))
    {
        let text = blocks
            .iter()
            .filter_map(|block| block.get("text").and_then(Value::as_str))
            .collect::<String>();
        return Ok(Value::String(text));
    }
    Ok(Value::Array(blocks))
}

fn image_block(url: &str) -> Result<Value, UpstreamError> {
    let source = if let Some((media_type, data)) = parse_data_url(url) {
        json!({"type": "base64", "media_type": media_type, "data": data})
    } else if url.starts_with("https://") || url.starts_with("http://") {
        json!({"type": "url", "url": url})
    } else {
        return Err(UpstreamError::invalid(
            Some("input"),
            "unsupported image URL; expected a data URL or an HTTP(S) URL",
        ));
    };
    Ok(json!({"type": "image", "source": source}))
}

fn document_block(
    filename: Option<&str>,
    file_data: Option<&str>,
    file_url: Option<&str>,
) -> Result<Value, UpstreamError> {
    let source = if let Some(url) = file_url {
        json!({"type": "url", "url": url})
    } else if let Some(data) = file_data {
        if let Some((media_type, data)) = parse_data_url(data) {
            json!({"type": "base64", "media_type": media_type, "data": data})
        } else {
            let media_type = filename
                .and_then(media_type_from_filename)
                .unwrap_or("application/pdf");
            json!({"type": "base64", "media_type": media_type, "data": data})
        }
    } else {
        return Err(UpstreamError::invalid(
            Some("input"),
            "file input needs file_data or file_url",
        ));
    };

    let mut block = Map::new();
    block.insert("type".to_owned(), Value::String("document".to_owned()));
    block.insert("source".to_owned(), source);
    if let Some(filename) = filename {
        block.insert("title".to_owned(), Value::String(filename.to_owned()));
    }
    Ok(Value::Object(block))
}

fn media_type_from_filename(filename: &str) -> Option<&'static str> {
    let extension = filename.rsplit_once('.')?.1.to_ascii_lowercase();
    match extension.as_str() {
        "pdf" => Some("application/pdf"),
        "txt" => Some("text/plain"),
        "md" => Some("text/plain"),
        "html" | "htm" => Some("text/html"),
        "csv" => Some("text/csv"),
        "json" => Some("application/json"),
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

fn parse_data_url(value: &str) -> Option<(String, String)> {
    let rest = value.strip_prefix("data:")?;
    let (metadata, data) = rest.split_once(',')?;
    let media_type = metadata.split(';').next().unwrap_or_default();
    if media_type.is_empty() {
        return None;
    }
    Some((media_type.to_owned(), data.to_owned()))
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
    function.insert("name".to_owned(), Value::String(tool.name.clone()));
    if let Some(description) = &tool.description {
        function.insert("description".to_owned(), Value::String(description.clone()));
    }
    function.insert(
        "input_schema".to_owned(),
        tool.parameters
            .clone()
            .unwrap_or_else(|| json!({"type": "object", "properties": {}})),
    );
    if let Some(strict) = tool.strict {
        function.insert("strict".to_owned(), Value::Bool(strict));
    }
    Value::Object(function)
}

fn encode_tool_choice(
    choice: &ToolChoice,
    parallel_tool_calls: bool,
) -> Result<Value, UpstreamError> {
    let mut encoded = Map::new();
    match choice {
        ToolChoice::Mode(mode) => {
            encoded.insert(
                "type".to_owned(),
                Value::String(mode_name(*mode).to_owned()),
            );
        }
        ToolChoice::Function(name) => {
            encoded.insert("type".to_owned(), Value::String("tool".to_owned()));
            encoded.insert("name".to_owned(), Value::String(name.clone()));
        }
        ToolChoice::Allowed { .. } => {
            return Err(UpstreamError::unsupported(
                "allowed_tools is not supported by the Anthropic Messages adapter",
            ));
        }
    }
    if !parallel_tool_calls {
        encoded.insert("disable_parallel_tool_use".to_owned(), Value::Bool(true));
    }
    Ok(Value::Object(encoded))
}

fn mode_name(mode: ToolMode) -> &'static str {
    match mode {
        ToolMode::None => "none",
        ToolMode::Auto => "auto",
        ToolMode::Required => "any",
    }
}

fn encode_output_format(format: &TextFormat) -> Option<Value> {
    match format {
        TextFormat::Text => None,
        TextFormat::JsonObject => Some(json!({
            "type": "json_schema",
            "schema": {"type": "object"},
        })),
        TextFormat::JsonSchema { schema, .. } => Some(json!({
            "type": "json_schema",
            "schema": schema.clone().unwrap_or_else(|| json!({"type": "object"})),
        })),
    }
}

/// Wrap redacted thinking data in an opaque envelope for the neutral IR.
pub(crate) fn redacted_content(data: &str) -> String {
    json!({"type": REDACTED_THINKING, "data": data}).to_string()
}

fn redacted_data(value: &str) -> Option<String> {
    let parsed: Value = serde_json::from_str(value).ok()?;
    if parsed.get("type").and_then(Value::as_str) != Some(REDACTED_THINKING) {
        return None;
    }
    parsed
        .get("data")
        .and_then(Value::as_str)
        .map(str::to_owned)
}
