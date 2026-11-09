//! Request and response configuration types.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::enums::{ReasoningEffort, ReasoningSummary, Verbosity};

/// Developer-defined string metadata.
pub type MetadataParam = BTreeMap<String, String>;

/// Text output configuration for a request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct TextParam {
    /// The output format.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<TextFormatParam>,
    /// The verbosity level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verbosity: Option<Verbosity>,
}

/// A request's text output format.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TextFormatParam {
    /// Plain text.
    Text(TextResponseFormat),
    /// A JSON schema constraint.
    JsonSchema(JsonSchemaResponseFormatParam),
}

/// A request for plain text output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct TextResponseFormat {
    /// Always `text`.
    #[serde(rename = "type", default)]
    pub type_: TextResponseFormatType,
}

/// The fixed type of a plain text response format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TextResponseFormatType {
    /// Always `text`.
    #[serde(rename = "text")]
    #[default]
    Text,
}

/// A request for JSON-schema-constrained output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct JsonSchemaResponseFormatParam {
    /// Always `json_schema`.
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub type_: Option<JsonSchemaResponseFormatType>,
    /// What the format is for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The format name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The JSON schema.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<Map<String, Value>>,
    /// Whether to enforce strict adherence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strict: Option<bool>,
}

/// The fixed type of a JSON schema response format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JsonSchemaResponseFormatType {
    /// Always `json_schema`.
    #[serde(rename = "json_schema")]
    JsonSchema,
}

/// Streaming behavior options.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct StreamOptionsParam {
    /// Whether to obfuscate sensitive streamed output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_obfuscation: Option<bool>,
}

/// Reasoning behavior requested for a model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ReasoningParam {
    /// The reasoning effort.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<ReasoningEffort>,
    /// The summary style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<ReasoningSummary>,
}

/// Text output configuration recorded in a response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextField {
    /// The output format that was used.
    pub format: TextFormat,
    /// The verbosity level that was used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verbosity: Option<Verbosity>,
}

/// A response's text output format.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TextFormat {
    /// Plain text.
    #[default]
    Text,
    /// A JSON object.
    JsonObject,
    /// A JSON schema.
    JsonSchema {
        /// The format name.
        name: String,
        /// What the format is for.
        description: Option<String>,
        /// The JSON schema.
        schema: Option<Value>,
        /// Whether strict adherence was requested.
        strict: bool,
    },
}

/// Reasoning configuration recorded in a response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Reasoning {
    /// The effort that was requested.
    pub effort: Option<ReasoningEffort>,
    /// The summary style that was requested.
    pub summary: Option<ReasoningSummary>,
}
