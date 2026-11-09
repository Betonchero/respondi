//! Tools and tool choice.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::enums::ToolChoiceValue;
use crate::error::ProtocolError;

/// A function tool offered to the model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunctionToolParam {
    /// Always `function`.
    #[serde(rename = "type", default)]
    pub type_: FunctionToolType,
    /// The function name.
    pub name: String,
    /// A description of the function.
    #[serde(default)]
    pub description: Option<String>,
    /// The JSON schema for the function parameters.
    #[serde(default)]
    pub parameters: Option<Map<String, Value>>,
    /// Whether to enforce strict parameter validation.
    #[serde(default)]
    pub strict: Option<bool>,
}

/// A tool offered to the model.
pub type ResponsesToolParam = FunctionToolParam;

/// The fixed type of a function tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum FunctionToolType {
    /// Always `function`.
    #[serde(rename = "function")]
    #[default]
    Function,
}

impl FunctionToolParam {
    /// Validate the tool's field constraints.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        validate_name(&self.name, "tools.name")
    }
}

fn validate_name(name: &str, param: &str) -> Result<(), ProtocolError> {
    if name.is_empty() || name.len() > 64 {
        return Err(ProtocolError::invalid(
            Some(param),
            "function name must be between 1 and 64 characters",
        ));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(ProtocolError::invalid(
            Some(param),
            "function name may only contain letters, digits, underscores, and dashes",
        ));
    }
    Ok(())
}

/// A specific function selected by name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpecificFunctionParam {
    /// Always `function`.
    #[serde(rename = "type", default)]
    pub type_: FunctionToolType,
    /// The function name.
    pub name: String,
}

/// A set of tools from which the model may choose.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AllowedToolsParam {
    /// Always `allowed_tools`.
    #[serde(rename = "type", default)]
    pub type_: AllowedToolsType,
    /// The permitted tools.
    pub tools: Vec<SpecificFunctionParam>,
    /// How the model should choose from the set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ToolChoiceValue>,
}

/// The fixed type of an allowed-tools choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AllowedToolsType {
    /// Always `allowed_tools`.
    #[serde(rename = "allowed_tools")]
    #[default]
    AllowedTools,
}

/// Controls which tool the model should use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ToolChoiceParam {
    /// A specific function.
    Specific(SpecificFunctionParam),
    /// One of the named modes.
    Value(ToolChoiceValue),
    /// A restricted set of tools.
    Allowed(AllowedToolsParam),
}

impl ToolChoiceParam {
    /// Validate the choice's field constraints.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        match self {
            Self::Specific(function) => validate_name(&function.name, "tool_choice.name"),
            Self::Value(_) => Ok(()),
            Self::Allowed(allowed) => {
                if allowed.tools.is_empty() || allowed.tools.len() > 128 {
                    return Err(ProtocolError::invalid(
                        Some("tool_choice.tools"),
                        "allowed_tools must contain between 1 and 128 tools",
                    ));
                }
                for tool in &allowed.tools {
                    validate_name(&tool.name, "tool_choice.tools.name")?;
                }
                Ok(())
            }
        }
    }
}

/// A function tool recorded in a response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunctionTool {
    /// Always `function`.
    #[serde(rename = "type", default)]
    pub type_: FunctionToolType,
    /// The function name.
    pub name: String,
    /// A description of the function.
    pub description: Option<String>,
    /// The JSON schema for the function parameters.
    pub parameters: Option<Map<String, Value>>,
    /// Whether strict parameter validation was requested.
    pub strict: Option<bool>,
}

/// A tool recorded in a response.
pub type Tool = FunctionTool;

/// A function recorded in a response's tool choice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunctionToolChoice {
    /// Always `function`.
    #[serde(rename = "type", default)]
    pub type_: FunctionToolType,
    /// The function name, when one was selected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// A restricted tool choice recorded in a response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AllowedToolChoice {
    /// Always `allowed_tools`.
    #[serde(rename = "type", default)]
    pub type_: AllowedToolsType,
    /// The permitted tools.
    pub tools: Vec<FunctionToolChoice>,
    /// How the model should choose from the set.
    pub mode: ToolChoiceValue,
}

/// The tool choice recorded in a response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ToolChoice {
    /// A specific function.
    Function(FunctionToolChoice),
    /// One of the named modes.
    Value(ToolChoiceValue),
    /// A restricted set of tools.
    Allowed(AllowedToolChoice),
}

impl Default for ToolChoice {
    fn default() -> Self {
        Self::Value(ToolChoiceValue::Auto)
    }
}
