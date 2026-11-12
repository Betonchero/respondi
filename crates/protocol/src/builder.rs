//! Builds schema-complete response resources.

use serde_json::{Map, Value};

use crate::enums::{ResponseObject, ResponseStatus, ServiceTier, ToolChoiceValue, Truncation};
use crate::error::ProtocolError;
use crate::items::ItemField;
use crate::params::{
    MetadataParam, Reasoning, ReasoningParam, TextField, TextFormat, TextFormatParam, TextParam,
};
use crate::request::CreateResponseBody;
use crate::response::{Error, IncompleteDetails, ResponseResource, Usage};
use crate::tools::{
    AllowedToolChoice, FunctionTool, FunctionToolChoice, FunctionToolParam, Tool, ToolChoice,
    ToolChoiceParam,
};

/// A fluent builder that always produces every required response field.
#[derive(Debug, Clone)]
pub struct ResponseBuilder {
    response: ResponseResource,
}

impl ResponseBuilder {
    /// Start a response with the documented defaults.
    pub fn new(id: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            response: ResponseResource {
                id: id.into(),
                object: ResponseObject::Response,
                created_at: crate::now_unix(),
                completed_at: None,
                status: ResponseStatus::InProgress,
                incomplete_details: None,
                model: model.into(),
                previous_response_id: None,
                instructions: None,
                output: Vec::new(),
                error: None,
                tools: Vec::new(),
                tool_choice: ToolChoice::default(),
                truncation: Truncation::default(),
                parallel_tool_calls: true,
                text: TextField {
                    format: TextFormat::default(),
                    verbosity: None,
                },
                top_p: 1.0,
                presence_penalty: 0.0,
                frequency_penalty: 0.0,
                top_logprobs: 0,
                temperature: 1.0,
                reasoning: Some(Reasoning::default()),
                usage: None,
                max_output_tokens: None,
                max_tool_calls: None,
                store: false,
                background: false,
                service_tier: ServiceTier::default().as_str().to_owned(),
                metadata: Value::Object(Map::new()),
                safety_identifier: None,
                prompt_cache_key: None,
            },
        }
    }

    /// Start a response whose recorded settings mirror the request.
    pub fn from_request(
        id: impl Into<String>,
        model: impl Into<String>,
        request: &CreateResponseBody,
    ) -> Self {
        let mut builder = Self::new(id, model);

        builder.response.previous_response_id = request.previous_response_id.clone();
        builder.response.instructions = request.instructions.clone();
        builder.response.tools = request
            .tools
            .clone()
            .unwrap_or_default()
            .into_iter()
            .map(Tool::from)
            .collect();
        if let Some(choice) = request.tool_choice.clone() {
            builder.response.tool_choice = convert_tool_choice(choice);
        }
        builder.response.truncation = request.truncation.unwrap_or_default();
        builder.response.parallel_tool_calls = request.parallel_tool_calls.unwrap_or(true);
        builder.response.text = convert_text(request.text.clone());
        builder.response.top_p = request.top_p.unwrap_or(1.0);
        builder.response.presence_penalty = request.presence_penalty.unwrap_or(0.0);
        builder.response.frequency_penalty = request.frequency_penalty.unwrap_or(0.0);
        builder.response.top_logprobs = request.top_logprobs.unwrap_or(0);
        builder.response.temperature = request.temperature.unwrap_or(1.0);
        builder.response.reasoning = Some(convert_reasoning(request.reasoning.clone()));
        builder.response.max_output_tokens = request.max_output_tokens;
        builder.response.max_tool_calls = request.max_tool_calls;
        builder.response.store = request.store.unwrap_or(false);
        builder.response.background = request.background.unwrap_or(false);
        builder.response.service_tier =
            request.service_tier.unwrap_or_default().as_str().to_owned();
        builder.response.metadata = convert_metadata(request.metadata.clone());
        builder.response.safety_identifier = request.safety_identifier.clone();
        builder.response.prompt_cache_key = request.prompt_cache_key.clone();

        builder
    }

    /// Set when the response was created.
    pub fn created_at(mut self, at: i64) -> Self {
        self.response.created_at = at;
        self
    }

    /// Finish the builder.
    pub fn build(self) -> ResponseResource {
        self.response
    }

    /// Borrow the response under construction.
    pub fn response(&self) -> &ResponseResource {
        &self.response
    }

    /// Set the response status.
    pub fn status(mut self, status: ResponseStatus) -> Self {
        self.response.status = status;
        self
    }

    /// Mark the response completed now.
    pub fn completed(mut self) -> Self {
        self.response.status = ResponseStatus::Completed;
        self.response.completed_at = Some(crate::now_unix());
        self.response.incomplete_details = None;
        self.response.error = None;
        self
    }

    /// Mark the response completed at a specific time.
    pub fn completed_at(mut self, at: i64) -> Self {
        self.response.status = ResponseStatus::Completed;
        self.response.completed_at = Some(at);
        self.response.incomplete_details = None;
        self.response.error = None;
        self
    }

    /// Mark the response incomplete now.
    pub fn incomplete(mut self, details: IncompleteDetails) -> Self {
        self.response.status = ResponseStatus::Incomplete;
        self.response.completed_at = Some(crate::now_unix());
        self.response.incomplete_details = Some(details);
        self.response.error = None;
        self
    }

    /// Mark the response failed now.
    pub fn failed(mut self, error: Error) -> Self {
        self.response.status = ResponseStatus::Failed;
        self.response.completed_at = Some(crate::now_unix());
        self.response.incomplete_details = None;
        self.response.error = Some(error);
        self
    }

    /// Set the output items.
    pub fn output(mut self, output: Vec<ItemField>) -> Self {
        self.response.output = output;
        self
    }

    /// Append an output item.
    pub fn add_output(mut self, item: ItemField) -> Self {
        self.response.output.push(item);
        self
    }

    /// Set the instructions that were used.
    pub fn instructions(mut self, instructions: impl Into<String>) -> Self {
        self.response.instructions = Some(instructions.into());
        self
    }

    /// Set token usage.
    pub fn usage(mut self, usage: Usage) -> Self {
        self.response.usage = Some(usage);
        self
    }

    /// Set the tools that were available.
    pub fn tools(mut self, tools: Vec<Tool>) -> Self {
        self.response.tools = tools;
        self
    }

    /// Set the tool choice that was used.
    pub fn tool_choice(mut self, tool_choice: ToolChoice) -> Self {
        self.response.tool_choice = tool_choice;
        self
    }

    /// Set the truncation behavior that was used.
    pub fn truncation(mut self, truncation: Truncation) -> Self {
        self.response.truncation = truncation;
        self
    }

    /// Set whether parallel tool calls were allowed.
    pub fn parallel_tool_calls(mut self, allowed: bool) -> Self {
        self.response.parallel_tool_calls = allowed;
        self
    }

    /// Set the text output configuration that was used.
    pub fn text(mut self, text: TextField) -> Self {
        self.response.text = text;
        self
    }

    /// Set the nucleus sampling probability that was used.
    pub fn top_p(mut self, top_p: f64) -> Self {
        self.response.top_p = top_p;
        self
    }

    /// Set the presence penalty that was used.
    pub fn presence_penalty(mut self, penalty: f64) -> Self {
        self.response.presence_penalty = penalty;
        self
    }

    /// Set the frequency penalty that was used.
    pub fn frequency_penalty(mut self, penalty: f64) -> Self {
        self.response.frequency_penalty = penalty;
        self
    }

    /// Set the number of most likely tokens returned at each position.
    pub fn top_logprobs(mut self, top_logprobs: i64) -> Self {
        self.response.top_logprobs = top_logprobs;
        self
    }

    /// Set the sampling temperature that was used.
    pub fn temperature(mut self, temperature: f64) -> Self {
        self.response.temperature = temperature;
        self
    }

    /// Set the reasoning configuration that was used.
    pub fn reasoning(mut self, reasoning: Reasoning) -> Self {
        self.response.reasoning = Some(reasoning);
        self
    }

    /// Set the maximum output tokens that were allowed.
    pub fn max_output_tokens(mut self, tokens: i64) -> Self {
        self.response.max_output_tokens = Some(tokens);
        self
    }

    /// Set the maximum tool calls that were allowed.
    pub fn max_tool_calls(mut self, calls: i64) -> Self {
        self.response.max_tool_calls = Some(calls);
        self
    }

    /// Set whether the response was stored.
    pub fn store(mut self, store: bool) -> Self {
        self.response.store = store;
        self
    }

    /// Set whether the request ran in the background.
    pub fn background(mut self, background: bool) -> Self {
        self.response.background = background;
        self
    }

    /// Set the service tier that was used.
    pub fn service_tier(mut self, service_tier: ServiceTier) -> Self {
        self.response.service_tier = service_tier.as_str().to_owned();
        self
    }

    /// Set developer-defined metadata.
    pub fn metadata(mut self, metadata: Value) -> Self {
        self.response.metadata = metadata;
        self
    }

    /// Set the safety identifier that was used.
    pub fn safety_identifier(mut self, identifier: impl Into<String>) -> Self {
        self.response.safety_identifier = Some(identifier.into());
        self
    }

    /// Set the prompt cache key that was used.
    pub fn prompt_cache_key(mut self, key: impl Into<String>) -> Self {
        self.response.prompt_cache_key = Some(key.into());
        self
    }

    /// Set the previous response ID.
    pub fn previous_response_id(mut self, id: impl Into<String>) -> Self {
        self.response.previous_response_id = Some(id.into());
        self
    }
}

impl From<FunctionToolParam> for FunctionTool {
    fn from(tool: FunctionToolParam) -> Self {
        Self {
            type_: tool.type_,
            name: tool.name,
            description: tool.description,
            parameters: tool.parameters,
            strict: tool.strict,
        }
    }
}

fn convert_tool_choice(choice: ToolChoiceParam) -> ToolChoice {
    match choice {
        ToolChoiceParam::Specific(function) => ToolChoice::Function(FunctionToolChoice {
            type_: function.type_,
            name: Some(function.name),
        }),
        ToolChoiceParam::Value(value) => ToolChoice::Value(value),
        ToolChoiceParam::Allowed(allowed) => ToolChoice::Allowed(AllowedToolChoice {
            type_: allowed.type_,
            tools: allowed
                .tools
                .into_iter()
                .map(|tool| FunctionToolChoice {
                    type_: tool.type_,
                    name: Some(tool.name),
                })
                .collect(),
            mode: allowed.mode.unwrap_or(ToolChoiceValue::Auto),
        }),
    }
}

fn convert_text(text: Option<TextParam>) -> TextField {
    let text = text.unwrap_or_default();
    let format = match text.format {
        None => TextFormat::Text,
        Some(TextFormatParam::Text(_)) => TextFormat::Text,
        Some(TextFormatParam::JsonSchema(schema)) => TextFormat::JsonSchema {
            name: schema.name.unwrap_or_else(|| "response".to_owned()),
            description: schema.description,
            schema: schema.schema.map(Value::Object),
            strict: schema.strict.unwrap_or(false),
        },
    };

    TextField {
        format,
        verbosity: text.verbosity,
    }
}

fn convert_reasoning(reasoning: Option<ReasoningParam>) -> Reasoning {
    let reasoning = reasoning.unwrap_or_default();
    Reasoning {
        effort: reasoning.effort,
        summary: reasoning.summary,
    }
}

fn convert_metadata(metadata: Option<MetadataParam>) -> Value {
    match metadata {
        Some(metadata) => Value::Object(
            metadata
                .into_iter()
                .map(|(key, value)| (key, Value::String(value)))
                .collect(),
        ),
        None => Value::Object(Map::new()),
    }
}

impl ResponseBuilder {
    /// Validate the response against the protocol's field constraints.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        if self.response.id.is_empty() {
            return Err(ProtocolError::invalid(Some("id"), "response ID is empty"));
        }
        if self.response.model.is_empty() {
            return Err(ProtocolError::invalid(
                Some("model"),
                "response model is empty",
            ));
        }
        Ok(())
    }
}
