//! The OpenResponses request body.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::enums::{Include, ServiceTier, Truncation};
use crate::error::ProtocolError;
use crate::items::ItemParam;
use crate::params::{MetadataParam, ReasoningParam, StreamOptionsParam, TextParam};
use crate::tools::{FunctionToolParam, ToolChoiceParam};

/// The `input` field, which may be a bare string or a list of items.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum InputParam {
    /// A bare string, interpreted as a user message.
    Text(String),
    /// A list of input items.
    Items(Vec<ItemParam>),
}

/// The body of `POST /v1/responses`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct CreateResponseBody {
    /// The model to use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The conversation input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<InputParam>,
    /// The ID of the response to use as the prior turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_response_id: Option<String>,
    /// Extra fields to include in the response.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include: Option<Vec<Include>>,
    /// Tools the model may call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<FunctionToolParam>>,
    /// Controls which tool the model should use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_choice: Option<ToolChoiceParam>,
    /// Developer-defined metadata.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<MetadataParam>,
    /// Text output configuration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<TextParam>,
    /// Sampling temperature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    /// Nucleus sampling probability.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_p: Option<f64>,
    /// Presence penalty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presence_penalty: Option<f64>,
    /// Frequency penalty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frequency_penalty: Option<f64>,
    /// Whether the model may call tools in parallel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parallel_tool_calls: Option<bool>,
    /// Whether to stream the response as server-sent events.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<bool>,
    /// Streaming behavior options.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_options: Option<StreamOptionsParam>,
    /// Whether to run the request in the background.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<bool>,
    /// The maximum number of tokens to generate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<i64>,
    /// The maximum number of tool calls to make.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tool_calls: Option<i64>,
    /// Reasoning behavior.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<ReasoningParam>,
    /// A stable identifier for safety monitoring.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub safety_identifier: Option<String>,
    /// A key for the prompt cache.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_cache_key: Option<String>,
    /// How to truncate over-long input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub truncation: Option<Truncation>,
    /// Additional instructions for this request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    /// Whether to store the response.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store: Option<bool>,
    /// The service tier to use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_tier: Option<ServiceTier>,
    /// The number of most likely tokens to return at each position.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_logprobs: Option<i64>,
    /// Fields this version does not know about, preserved for forward compatibility.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl CreateResponseBody {
    /// Validate the documented field constraints.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        if let Some(model) = &self.model
            && model.trim().is_empty()
        {
            return Err(ProtocolError::invalid(
                Some("model"),
                "model must not be empty",
            ));
        }
        if let Some(temperature) = self.temperature
            && !(0.0..=2.0).contains(&temperature)
        {
            return Err(ProtocolError::invalid(
                Some("temperature"),
                "temperature must be between 0 and 2",
            ));
        }
        if let Some(top_p) = self.top_p
            && !(0.0..=1.0).contains(&top_p)
        {
            return Err(ProtocolError::invalid(
                Some("top_p"),
                "top_p must be between 0 and 1",
            ));
        }
        if let Some(penalty) = self.presence_penalty
            && !(-2.0..=2.0).contains(&penalty)
        {
            return Err(ProtocolError::invalid(
                Some("presence_penalty"),
                "presence_penalty must be between -2 and 2",
            ));
        }
        if let Some(penalty) = self.frequency_penalty
            && !(-2.0..=2.0).contains(&penalty)
        {
            return Err(ProtocolError::invalid(
                Some("frequency_penalty"),
                "frequency_penalty must be between -2 and 2",
            ));
        }
        if let Some(tokens) = self.max_output_tokens
            && tokens < 16
        {
            return Err(ProtocolError::invalid(
                Some("max_output_tokens"),
                "max_output_tokens must be at least 16",
            ));
        }
        if let Some(calls) = self.max_tool_calls
            && calls < 1
        {
            return Err(ProtocolError::invalid(
                Some("max_tool_calls"),
                "max_tool_calls must be at least 1",
            ));
        }
        if let Some(logprobs) = self.top_logprobs
            && !(0..=20).contains(&logprobs)
        {
            return Err(ProtocolError::invalid(
                Some("top_logprobs"),
                "top_logprobs must be between 0 and 20",
            ));
        }
        if let Some(metadata) = &self.metadata {
            if metadata.len() > 16 {
                return Err(ProtocolError::invalid(
                    Some("metadata"),
                    "metadata may contain at most 16 entries",
                ));
            }
            for (key, value) in metadata {
                if key.len() > 64 {
                    return Err(ProtocolError::invalid(
                        Some("metadata"),
                        "metadata keys may be at most 64 characters",
                    ));
                }
                if value.len() > 512 {
                    return Err(ProtocolError::invalid(
                        Some("metadata"),
                        "metadata values may be at most 512 characters",
                    ));
                }
            }
        }
        if let Some(InputParam::Items(items)) = &self.input {
            for item in items {
                item.validate()?;
            }
        }
        if let Some(tools) = &self.tools {
            for tool in tools {
                tool.validate()?;
            }
        }
        if let Some(choice) = &self.tool_choice {
            choice.validate()?;
        }
        Ok(())
    }
}
