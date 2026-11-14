//! Conversions between the OpenResponses wire model and the neutral IR.

use std::collections::BTreeMap;

use respondi_ir::{
    Compaction, Finish, Item, Message, Part, Phase as IrPhase, Reasoning, ReasoningEffort, Request,
    Response, Role, TextFormat, Tool, ToolCall, ToolChoice, ToolMode, ToolOutput, Usage,
};
use respondi_protocol::{
    AssistantContent, AssistantContentPart, ContentPart, CreateResponseBody, ImageDetail, Include,
    InputContent, InputContentPart, InputParam, ItemField, ItemParam, MessageRole, MessageStatus,
    Phase as ProtocolPhase, ReasoningEffort as ProtocolReasoningEffort, ResponseBuilder,
    ResponseResource, TextFormatParam, ToolChoiceParam, ToolChoiceValue,
};
use serde_json::Value;

use crate::catalog::{Pricing, usage_cost_usd};

/// Convert a validated request body into the neutral IR.
pub fn request_from_protocol(request: &CreateResponseBody) -> Request {
    Request {
        model: request.model.clone(),
        previous_response_id: request.previous_response_id.clone(),
        instructions: request.instructions.clone(),
        input: input_to_items(request.input.as_ref()),
        include: request
            .include
            .as_ref()
            .map(|include| include.iter().map(include_name).collect())
            .unwrap_or_default(),
        tools: request
            .tools
            .as_ref()
            .map(|tools| {
                tools
                    .iter()
                    .map(|tool| Tool {
                        name: tool.name.clone(),
                        description: tool.description.clone(),
                        parameters: tool.parameters.clone().map(Value::Object),
                        strict: tool.strict,
                    })
                    .collect()
            })
            .unwrap_or_default(),
        tool_choice: request.tool_choice.as_ref().map(tool_choice_to_ir),
        parallel_tool_calls: request.parallel_tool_calls.unwrap_or(true),
        temperature: request.temperature,
        top_p: request.top_p,
        presence_penalty: request.presence_penalty,
        frequency_penalty: request.frequency_penalty,
        max_output_tokens: request.max_output_tokens,
        max_tool_calls: request.max_tool_calls,
        top_logprobs: request.top_logprobs,
        text_format: text_format_to_ir(request),
        reasoning_effort: request
            .reasoning
            .as_ref()
            .and_then(|reasoning| reasoning.effort)
            .map(reasoning_effort_to_ir),
        stream: request.stream.unwrap_or(false),
        background: request.background.unwrap_or(false),
        store: request.store.unwrap_or(false),
        metadata: request.metadata.clone().unwrap_or_default(),
        safety_identifier: request.safety_identifier.clone(),
        prompt_cache_key: request.prompt_cache_key.clone(),
    }
}

/// Convert a neutral response into a schema-complete response resource.
pub fn response_to_protocol(
    response: &Response,
    request: &CreateResponseBody,
    id: String,
    created_at: i64,
    pricing: Option<&Pricing>,
) -> ResponseResource {
    let output = response
        .items
        .iter()
        .map(|item| {
            let mut field = item_to_field(item);
            if let ItemField::Reasoning { model, .. } = &mut field
                && model.is_none()
            {
                *model = Some(response.model.clone());
            }
            field
        })
        .collect();
    let mut built = ResponseBuilder::from_request(id, response.model.clone(), request)
        .output(output)
        .build();

    built.created_at = created_at;
    built.completed_at = Some(respondi_protocol::now_unix());
    match &response.finish {
        Finish::Stop | Finish::ToolCalls => {
            built.status = respondi_protocol::ResponseStatus::Completed;
            built.incomplete_details = None;
        }
        Finish::Length => {
            built.status = respondi_protocol::ResponseStatus::Incomplete;
            built.incomplete_details =
                Some(respondi_protocol::IncompleteDetails::max_output_tokens());
        }
        Finish::ContentFilter => {
            built.status = respondi_protocol::ResponseStatus::Incomplete;
            built.incomplete_details = Some(respondi_protocol::IncompleteDetails::content_filter());
        }
        Finish::Other(reason) => {
            built.status = respondi_protocol::ResponseStatus::Incomplete;
            built.incomplete_details =
                Some(respondi_protocol::IncompleteDetails::native(reason.clone()));
        }
    }
    built.usage = response
        .usage
        .as_ref()
        .map(|usage| usage_to_protocol(usage, pricing));

    built
}

/// Convert an OpenResponses request plus earlier turns into an IR request.
///
/// `previous_response_id` is transport state, not an upstream field: the
/// resolved turns arrive as `history`, so the id is cleared before an adapter
/// sees the request. Only the new request's `instructions` survive; they are
/// per-request and are never carried over with `previous_response_id`.
pub fn continuation_request(request: &CreateResponseBody, history: Vec<Item>) -> Request {
    let mut ir = request_from_protocol(request);
    ir.previous_response_id = None;
    if !history.is_empty() {
        let mut input = history;
        input.append(&mut ir.input);
        ir.input = input;
    }
    ir
}

/// Convert response output items back into neutral items.
///
/// A continuation needs the prior turn in the same shape the adapters consume,
/// including the reasoning item's `format`, so it is stored as IR instead of
/// being reparsed from the wire model later.
pub fn items_from_protocol(items: &[ItemField]) -> Vec<Item> {
    items.iter().map(item_field_to_ir).collect()
}

fn item_field_to_ir(item: &ItemField) -> Item {
    match item {
        ItemField::Message {
            role,
            content,
            phase,
            ..
        } => Item::Message(Message {
            role: role_to_ir(*role),
            parts: content.iter().map(content_part_to_ir).collect(),
            phase: phase.map(phase_to_ir),
        }),
        ItemField::FunctionCall {
            id,
            call_id,
            name,
            arguments,
            ..
        } => Item::ToolCall(ToolCall {
            id: Some(id.clone()),
            call_id: call_id.clone(),
            name: name.clone(),
            arguments: arguments.clone(),
        }),
        ItemField::FunctionCallOutput {
            call_id, output, ..
        } => Item::ToolOutput(ToolOutput {
            call_id: call_id.clone(),
            parts: input_content_to_parts(output),
        }),
        ItemField::Reasoning {
            id,
            content,
            summary,
            encrypted_content,
            format,
            model,
        } => Item::Reasoning(Reasoning {
            id: Some(id.clone()),
            content: content
                .as_ref()
                .map(|parts| reasoning_texts(parts))
                .unwrap_or_default(),
            summary: reasoning_texts(summary),
            encrypted_content: encrypted_content.clone(),
            format: format.clone(),
            model: model.clone(),
        }),
        ItemField::Compaction {
            id,
            encrypted_content,
            ..
        } => Item::Compaction(Compaction {
            id: Some(id.clone()),
            encrypted_content: encrypted_content.clone(),
        }),
    }
}

fn content_part_to_ir(part: &ContentPart) -> Part {
    match part {
        ContentPart::InputText { text }
        | ContentPart::OutputText { text, .. }
        | ContentPart::Text { text } => Part::Text(text.clone()),
        ContentPart::SummaryText { text } => Part::SummaryText(text.clone()),
        ContentPart::ReasoningText { text } => Part::ReasoningText(text.clone()),
        ContentPart::Refusal { refusal } => Part::Refusal(refusal.clone()),
        ContentPart::InputImage { image_url, detail } => Part::Image {
            url: image_url.clone().unwrap_or_default(),
            detail: Some(image_detail_name(*detail)),
        },
        ContentPart::InputFile {
            filename, file_url, ..
        } => Part::File {
            filename: filename.clone(),
            file_data: None,
            file_url: file_url.clone(),
        },
        ContentPart::InputVideo { video_url } => Part::Video {
            url: video_url.clone(),
        },
    }
}

fn reasoning_texts(parts: &[ContentPart]) -> Vec<String> {
    parts
        .iter()
        .filter_map(|part| match part {
            ContentPart::ReasoningText { text } | ContentPart::SummaryText { text } => {
                Some(text.clone())
            }
            _ => None,
        })
        .collect()
}

fn role_to_ir(role: MessageRole) -> Role {
    match role {
        MessageRole::User => Role::User,
        MessageRole::Assistant => Role::Assistant,
        MessageRole::System => Role::System,
        MessageRole::Developer => Role::Developer,
    }
}

fn input_to_items(input: Option<&InputParam>) -> Vec<Item> {
    match input {
        Some(InputParam::Text(text)) => vec![Item::Message(Message {
            role: Role::User,
            parts: vec![Part::Text(text.clone())],
            phase: None,
        })],
        Some(InputParam::Items(items)) => items.iter().map(item_param_to_ir).collect(),
        None => Vec::new(),
    }
}

fn item_param_to_ir(item: &ItemParam) -> Item {
    match item {
        ItemParam::ItemReference(reference) => Item::ItemReference(reference.id.clone()),
        ItemParam::Reasoning(reasoning) => Item::Reasoning(Reasoning {
            id: reasoning.id.clone(),
            content: reasoning_content(&reasoning.content),
            summary: reasoning
                .summary
                .iter()
                .map(|summary| summary.text.clone())
                .collect(),
            // `signature` is OpenRouter's name for the same opaque blob; the
            // gateway keeps `encrypted_content` as the single stored token.
            encrypted_content: reasoning
                .encrypted_content
                .clone()
                .or_else(|| reasoning.signature.clone()),
            format: reasoning.format.clone(),
            model: reasoning.model.clone(),
        }),
        ItemParam::Compaction(compaction) => Item::Compaction(Compaction {
            id: compaction.id.clone(),
            encrypted_content: compaction.encrypted_content.clone(),
        }),
        ItemParam::UserMessage(message) => Item::Message(Message {
            role: Role::User,
            parts: input_content_to_parts(&message.content),
            phase: None,
        }),
        ItemParam::SystemMessage(message) => Item::Message(Message {
            role: Role::System,
            parts: input_content_to_parts(&message.content),
            phase: None,
        }),
        ItemParam::DeveloperMessage(message) => Item::Message(Message {
            role: Role::Developer,
            parts: input_content_to_parts(&message.content),
            phase: None,
        }),
        ItemParam::AssistantMessage(message) => Item::Message(Message {
            role: Role::Assistant,
            parts: assistant_content_to_parts(&message.content),
            phase: message.phase.map(phase_to_ir),
        }),
        ItemParam::FunctionCall(call) => Item::ToolCall(ToolCall {
            id: call.id.clone(),
            call_id: call.call_id.clone(),
            name: call.name.clone(),
            arguments: call.arguments.clone(),
        }),
        ItemParam::FunctionCallOutput(output) => Item::ToolOutput(ToolOutput {
            call_id: output.call_id.clone(),
            parts: input_content_to_parts(&output.output),
        }),
    }
}

fn reasoning_content(content: &Option<Value>) -> Vec<String> {
    match content {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| match item {
                Value::String(text) => Some(text.clone()),
                Value::Object(object) => object
                    .get("text")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                _ => None,
            })
            .collect(),
        Some(Value::String(text)) => vec![text.clone()],
        _ => Vec::new(),
    }
}

fn input_content_to_parts(content: &InputContent) -> Vec<Part> {
    match content {
        InputContent::Text(text) => vec![Part::Text(text.clone())],
        InputContent::Parts(parts) => parts.iter().map(input_part_to_ir).collect(),
    }
}

fn input_part_to_ir(part: &InputContentPart) -> Part {
    match part {
        InputContentPart::InputText { text } => Part::Text(text.clone()),
        InputContentPart::InputImage { image_url, detail } => Part::Image {
            url: image_url.clone().unwrap_or_default(),
            detail: detail.map(image_detail_name),
        },
        InputContentPart::InputFile {
            filename,
            file_data,
            file_url,
        } => Part::File {
            filename: filename.clone(),
            file_data: file_data.clone(),
            file_url: file_url.clone(),
        },
        InputContentPart::InputVideo { video_url } => Part::Video {
            url: video_url.clone(),
        },
    }
}

fn assistant_content_to_parts(content: &AssistantContent) -> Vec<Part> {
    match content {
        AssistantContent::Text(text) => vec![Part::Text(text.clone())],
        AssistantContent::Parts(parts) => parts.iter().map(assistant_part_to_ir).collect(),
    }
}

fn assistant_part_to_ir(part: &AssistantContentPart) -> Part {
    match part {
        AssistantContentPart::OutputText { text, .. } => Part::Text(text.clone()),
        AssistantContentPart::Refusal { refusal } => Part::Refusal(refusal.clone()),
    }
}

fn tool_choice_to_ir(choice: &ToolChoiceParam) -> ToolChoice {
    match choice {
        ToolChoiceParam::Specific(function) => ToolChoice::Function(function.name.clone()),
        ToolChoiceParam::Value(value) => ToolChoice::Mode(tool_mode_to_ir(*value)),
        ToolChoiceParam::Allowed(allowed) => ToolChoice::Allowed {
            tools: allowed.tools.iter().map(|tool| tool.name.clone()).collect(),
            mode: allowed.mode.map(tool_mode_to_ir).unwrap_or(ToolMode::Auto),
        },
    }
}

fn tool_mode_to_ir(value: ToolChoiceValue) -> ToolMode {
    match value {
        ToolChoiceValue::None => ToolMode::None,
        ToolChoiceValue::Auto => ToolMode::Auto,
        ToolChoiceValue::Required => ToolMode::Required,
    }
}

fn text_format_to_ir(request: &CreateResponseBody) -> Option<TextFormat> {
    let format = request.text.as_ref()?.format.as_ref()?;
    Some(match format {
        TextFormatParam::Text(_) => TextFormat::Text,
        TextFormatParam::JsonSchema(schema) => TextFormat::JsonSchema {
            name: schema.name.clone().unwrap_or_else(|| "response".to_owned()),
            description: schema.description.clone(),
            schema: schema.schema.clone().map(Value::Object),
            strict: schema.strict.unwrap_or(false),
        },
    })
}

fn reasoning_effort_to_ir(effort: ProtocolReasoningEffort) -> ReasoningEffort {
    match effort {
        ProtocolReasoningEffort::None => ReasoningEffort::None,
        ProtocolReasoningEffort::Low => ReasoningEffort::Low,
        ProtocolReasoningEffort::Medium => ReasoningEffort::Medium,
        ProtocolReasoningEffort::High => ReasoningEffort::High,
        ProtocolReasoningEffort::XHigh => ReasoningEffort::XHigh,
    }
}

fn include_name(include: &Include) -> String {
    match include {
        Include::ReasoningEncryptedContent => "reasoning.encrypted_content".to_owned(),
        Include::MessageOutputTextLogprobs => "message.output_text.logprobs".to_owned(),
    }
}

fn image_detail_name(detail: ImageDetail) -> String {
    match detail {
        ImageDetail::Low => "low",
        ImageDetail::High => "high",
        ImageDetail::Auto => "auto",
    }
    .to_owned()
}

fn phase_to_ir(phase: ProtocolPhase) -> IrPhase {
    match phase {
        ProtocolPhase::Commentary => IrPhase::Commentary,
        ProtocolPhase::FinalAnswer => IrPhase::FinalAnswer,
    }
}

fn phase_to_protocol(phase: IrPhase) -> ProtocolPhase {
    match phase {
        IrPhase::Commentary => ProtocolPhase::Commentary,
        IrPhase::FinalAnswer => ProtocolPhase::FinalAnswer,
    }
}

fn role_to_protocol(role: Role) -> MessageRole {
    match role {
        Role::User => MessageRole::User,
        Role::Assistant => MessageRole::Assistant,
        Role::System => MessageRole::System,
        Role::Developer => MessageRole::Developer,
        Role::Tool => MessageRole::Developer,
    }
}

fn item_to_field(item: &Item) -> ItemField {
    match item {
        Item::Message(message) => ItemField::Message {
            id: crate::ids::message_id(),
            status: MessageStatus::Completed,
            role: role_to_protocol(message.role),
            content: message.parts.iter().map(part_to_content).collect(),
            phase: message.phase.map(phase_to_protocol),
        },
        Item::ToolCall(call) => ItemField::FunctionCall {
            id: call.id.clone().unwrap_or_else(crate::ids::function_call_id),
            call_id: call.call_id.clone(),
            name: call.name.clone(),
            arguments: call.arguments.clone(),
            status: respondi_protocol::FunctionCallStatus::Completed,
        },
        Item::ToolOutput(output) => ItemField::FunctionCallOutput {
            id: crate::ids::function_call_output_id(),
            call_id: output.call_id.clone(),
            output: InputContent::Parts(
                output
                    .parts
                    .iter()
                    .filter_map(part_to_input_content)
                    .collect(),
            ),
            status: respondi_protocol::FunctionCallOutputStatus::Completed,
        },
        Item::Reasoning(reasoning) => ItemField::Reasoning {
            id: reasoning
                .id
                .clone()
                .unwrap_or_else(crate::ids::reasoning_id),
            content: (!reasoning.content.is_empty()).then(|| {
                reasoning
                    .content
                    .iter()
                    .map(|text| ContentPart::ReasoningText { text: text.clone() })
                    .collect()
            }),
            summary: reasoning
                .summary
                .iter()
                .map(|text| ContentPart::SummaryText { text: text.clone() })
                .collect(),
            encrypted_content: reasoning.encrypted_content.clone(),
            format: reasoning.format.clone(),
            model: reasoning.model.clone(),
        },
        Item::Compaction(compaction) => ItemField::Compaction {
            id: compaction
                .id
                .clone()
                .unwrap_or_else(crate::ids::compaction_id),
            encrypted_content: compaction.encrypted_content.clone(),
            created_by: None,
        },
        Item::ItemReference(_) => ItemField::Message {
            id: crate::ids::message_id(),
            status: MessageStatus::Completed,
            role: MessageRole::Assistant,
            content: Vec::new(),
            phase: None,
        },
    }
}

fn part_to_content(part: &Part) -> ContentPart {
    match part {
        Part::Text(text) => ContentPart::OutputText {
            text: text.clone(),
            annotations: Vec::new(),
            logprobs: None,
        },
        Part::Image { url, detail } => ContentPart::InputImage {
            image_url: Some(url.clone()),
            detail: parse_image_detail(detail.as_deref()),
        },
        Part::File {
            filename, file_url, ..
        } => ContentPart::InputFile {
            filename: filename.clone(),
            file_url: file_url.clone(),
        },
        Part::Video { url } => ContentPart::InputVideo {
            video_url: url.clone(),
        },
        Part::Refusal(refusal) => ContentPart::Refusal {
            refusal: refusal.clone(),
        },
        Part::ReasoningText(text) => ContentPart::ReasoningText { text: text.clone() },
        Part::SummaryText(text) => ContentPart::SummaryText { text: text.clone() },
    }
}

fn part_to_input_content(part: &Part) -> Option<InputContentPart> {
    match part {
        Part::Text(text) => Some(InputContentPart::InputText { text: text.clone() }),
        Part::Image { url, detail } => Some(InputContentPart::InputImage {
            image_url: Some(url.clone()),
            detail: Some(parse_image_detail(detail.as_deref())),
        }),
        Part::File {
            filename,
            file_data,
            file_url,
        } => Some(InputContentPart::InputFile {
            filename: filename.clone(),
            file_data: file_data.clone(),
            file_url: file_url.clone(),
        }),
        Part::Video { url } => Some(InputContentPart::InputVideo {
            video_url: url.clone(),
        }),
        Part::Refusal(_) | Part::ReasoningText(_) | Part::SummaryText(_) => None,
    }
}

fn parse_image_detail(detail: Option<&str>) -> ImageDetail {
    match detail {
        Some("low") => ImageDetail::Low,
        Some("high") => ImageDetail::High,
        _ => ImageDetail::Auto,
    }
}

fn usage_to_protocol(usage: &Usage, pricing: Option<&Pricing>) -> respondi_protocol::Usage {
    respondi_protocol::Usage {
        input_tokens: usage.input_tokens,
        output_tokens: usage.output_tokens,
        total_tokens: usage.total_tokens,
        input_tokens_details: respondi_protocol::InputTokensDetails {
            cached_tokens: usage.cached_tokens,
        },
        output_tokens_details: respondi_protocol::OutputTokensDetails {
            reasoning_tokens: usage.reasoning_tokens,
        },
        cost_usd: pricing.and_then(|pricing| usage_cost_usd(usage, pricing)),
    }
}

/// Convert metadata maps without losing the string-only contract.
pub fn metadata_from_protocol(
    metadata: Option<&respondi_protocol::MetadataParam>,
) -> BTreeMap<String, String> {
    metadata.cloned().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use respondi_ir::Finish;

    fn request_with(items: Vec<ItemParam>) -> CreateResponseBody {
        CreateResponseBody {
            input: Some(InputParam::Items(items)),
            ..Default::default()
        }
    }

    #[test]
    fn maps_reasoning_format_and_the_signature_alias() {
        let item: ItemParam = serde_json::from_value(serde_json::json!({
            "type": "reasoning",
            "summary": [{"type": "summary_text", "text": "thinking"}],
            "signature": "sig_1",
            "format": "anthropic-claude-v1",
            "model": "claude-test",
        }))
        .expect("reasoning item");
        let request = request_with(vec![item]);

        let ir = request_from_protocol(&request);
        let Item::Reasoning(reasoning) = &ir.input[0] else {
            panic!("expected a reasoning item")
        };
        // OpenRouter's `signature` fills `encrypted_content`; it is one token.
        assert_eq!(reasoning.encrypted_content.as_deref(), Some("sig_1"));
        assert_eq!(reasoning.format.as_deref(), Some("anthropic-claude-v1"));
        assert_eq!(reasoning.model.as_deref(), Some("claude-test"));
        assert_eq!(reasoning.summary, vec!["thinking"]);
        assert!(reasoning.content.is_empty());
    }

    #[test]
    fn emits_reasoning_format_and_never_a_signature() {
        let response = Response {
            id: None,
            model: "model".to_owned(),
            items: vec![Item::Reasoning(Reasoning {
                summary: vec!["thinking".to_owned()],
                encrypted_content: Some("sig_1".to_owned()),
                format: Some("anthropic-claude-v1".to_owned()),
                model: Some("claude-test".to_owned()),
                ..Default::default()
            })],
            finish: Finish::Stop,
            usage: None,
        };
        let request = request_with(Vec::new());

        let resource = response_to_protocol(&response, &request, "resp_1".to_owned(), 0, None);
        let value = serde_json::to_value(&resource).expect("serialize");
        let item = &value["output"][0];
        assert_eq!(item["type"], "reasoning");
        assert_eq!(item["format"], "anthropic-claude-v1");
        assert_eq!(item["model"], "claude-test");
        assert_eq!(item["encrypted_content"], "sig_1");
        assert!(item.get("signature").is_none());
    }

    #[test]
    fn response_items_round_trip_to_ir() {
        let items: Vec<ItemField> = serde_json::from_value(serde_json::json!([
            {
                "type": "reasoning",
                "id": "rs_1",
                "summary": [{"type": "summary_text", "text": "thinking"}],
                "encrypted_content": "sig_1",
                "format": "google-gemini-v1",
                "model": "gemini-test",
            },
            {
                "type": "function_call",
                "id": "fc_1",
                "call_id": "call_1",
                "name": "get_weather",
                "arguments": "{\"city\":\"Paris\"}",
                "status": "completed",
            },
            {
                "type": "function_call_output",
                "id": "fco_1",
                "call_id": "call_1",
                "output": "sunny",
                "status": "completed",
            },
            {
                "type": "message",
                "id": "msg_1",
                "status": "completed",
                "role": "assistant",
                "content": [{"type": "output_text", "text": "done", "annotations": []}],
            },
        ]))
        .expect("items");

        let items = items_from_protocol(&items);

        let Item::Reasoning(reasoning) = &items[0] else {
            panic!("expected reasoning")
        };
        assert_eq!(reasoning.encrypted_content.as_deref(), Some("sig_1"));
        assert_eq!(reasoning.format.as_deref(), Some("google-gemini-v1"));
        assert_eq!(reasoning.model.as_deref(), Some("gemini-test"));
        assert_eq!(reasoning.summary, vec!["thinking"]);

        let Item::ToolCall(call) = &items[1] else {
            panic!("expected a tool call")
        };
        assert_eq!(call.call_id, "call_1");
        assert_eq!(call.name, "get_weather");

        let Item::ToolOutput(output) = &items[2] else {
            panic!("expected a tool output")
        };
        assert_eq!(output.call_id, "call_1");
        assert_eq!(output.parts, vec![Part::Text("sunny".to_owned())]);

        let Item::Message(message) = &items[3] else {
            panic!("expected a message")
        };
        assert_eq!(message.role, Role::Assistant);
        assert_eq!(message.parts, vec![Part::Text("done".to_owned())]);
    }

    #[test]
    fn continuation_prepends_history_and_drops_the_previous_id() {
        let request: CreateResponseBody = serde_json::from_value(serde_json::json!({
            "model": "test",
            "previous_response_id": "resp_prev",
            "input": "next",
        }))
        .expect("request");

        let history = vec![
            Item::Message(Message {
                role: Role::User,
                parts: vec![Part::Text("first".to_owned())],
                phase: None,
            }),
            Item::Message(Message {
                role: Role::Assistant,
                parts: vec![Part::Text("reply".to_owned())],
                phase: None,
            }),
        ];

        let ir = continuation_request(&request, history);

        assert_eq!(ir.previous_response_id, None);
        assert_eq!(ir.input.len(), 3);
        assert_eq!(
            ir.input[0],
            Item::Message(Message {
                role: Role::User,
                parts: vec![Part::Text("first".to_owned())],
                phase: None,
            })
        );
        assert_eq!(
            ir.input[2],
            Item::Message(Message {
                role: Role::User,
                parts: vec![Part::Text("next".to_owned())],
                phase: None,
            })
        );
    }

    #[test]
    fn continuation_uses_only_the_new_instructions() {
        let request: CreateResponseBody = serde_json::from_value(serde_json::json!({
            "previous_response_id": "resp_prev",
            "input": "next",
        }))
        .expect("request");

        let ir = continuation_request(&request, Vec::new());
        assert_eq!(ir.instructions, None);
        assert_eq!(ir.input.len(), 1);
    }
}
