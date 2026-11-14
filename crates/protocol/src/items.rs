//! Input items and response output items.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::content::{AssistantContent, ContentPart, InputContent, ReasoningSummaryContentParam};
use crate::enums::{
    FunctionCallOutputStatus, FunctionCallStatus, MessageRole, MessageStatus, Phase,
};
use crate::error::ProtocolError;

macro_rules! marker_type {
    (
        $(#[$meta:meta])*
        $name:ident => $value:literal
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        pub enum $name {
            #[serde(rename = $value)]
            Value,
        }

        impl Default for $name {
            fn default() -> Self {
                Self::Value
            }
        }
    };
}

marker_type! {
    /// The fixed type of an item reference.
    ItemReferenceType => "item_reference"
}

marker_type! {
    /// The fixed type of a reasoning item.
    ReasoningItemType => "reasoning"
}

marker_type! {
    /// The fixed type of a compaction item.
    CompactionItemType => "compaction"
}

marker_type! {
    /// The fixed type of a message item.
    MessageItemType => "message"
}

marker_type! {
    /// The fixed type of a function call item.
    FunctionCallItemType => "function_call"
}

marker_type! {
    /// The fixed type of a function call output item.
    FunctionCallOutputItemType => "function_call_output"
}

/// A reference to an item that already exists in stored context.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemReferenceParam {
    /// Always `item_reference`.
    #[serde(rename = "type", default)]
    pub type_: ItemReferenceType,
    /// The ID of the item to reference.
    pub id: String,
}

/// A reasoning item supplied by a client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReasoningItemParam {
    /// The item ID, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Always `reasoning`.
    #[serde(rename = "type", default)]
    pub type_: ReasoningItemType,
    /// The reasoning summary parts.
    pub summary: Vec<ReasoningSummaryContentParam>,
    /// Reserved; always null.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<Value>,
    /// An encrypted representation of the reasoning content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encrypted_content: Option<String>,
    /// The upstream dialect that produced the encrypted content.
    ///
    /// A gateway extension matching OpenRouter's Responses shape. An adapter
    /// replays `encrypted_content` only when this names a known dialect and
    /// `model` names the model that minted it, so a blob can never reach the
    /// provider or model that did not mint it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// The model that produced the reasoning.
    ///
    /// A gateway extension alongside `format`. Encrypted content is replayed
    /// only to the exact model that minted it; raw traces are replayed
    /// regardless.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// An alias for `encrypted_content` used by OpenRouter's Responses API.
    ///
    /// Accepted on input so a captured trajectory replays unchanged. The
    /// gateway emits `encrypted_content` instead and never writes this field.
    #[serde(default, skip_serializing)]
    pub signature: Option<String>,
}

/// A compaction item supplied by a client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompactionSummaryItemParam {
    /// The item ID, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Always `compaction`.
    #[serde(rename = "type", default)]
    pub type_: CompactionItemType,
    /// The encrypted content produced by compaction.
    pub encrypted_content: String,
}

/// A user message supplied by a client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UserMessageItemParam {
    /// The message ID, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Always `message`.
    #[serde(rename = "type", default)]
    pub type_: MessageItemType,
    /// Always `user`.
    #[serde(default = "user_role")]
    pub role: MessageRole,
    /// The message content.
    pub content: InputContent,
    /// The item status, when returned by the API.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

/// A system message supplied by a client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemMessageItemParam {
    /// The message ID, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Always `message`.
    #[serde(rename = "type", default)]
    pub type_: MessageItemType,
    /// Always `system`.
    #[serde(default = "system_role")]
    pub role: MessageRole,
    /// The message content.
    pub content: InputContent,
    /// The item status, when returned by the API.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

/// A developer message supplied by a client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeveloperMessageItemParam {
    /// The message ID, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Always `message`.
    #[serde(rename = "type", default)]
    pub type_: MessageItemType,
    /// Always `developer`.
    #[serde(default = "developer_role")]
    pub role: MessageRole,
    /// The message content.
    pub content: InputContent,
    /// The item status, when returned by the API.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

/// An assistant message supplied by a client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssistantMessageItemParam {
    /// The message ID, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Always `message`.
    #[serde(rename = "type", default)]
    pub type_: MessageItemType,
    /// Always `assistant`.
    #[serde(default = "assistant_role")]
    pub role: MessageRole,
    /// The message content.
    pub content: AssistantContent,
    /// Whether this was commentary or the final answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<Phase>,
    /// The item status, when returned by the API.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

fn user_role() -> MessageRole {
    MessageRole::User
}

fn system_role() -> MessageRole {
    MessageRole::System
}

fn developer_role() -> MessageRole {
    MessageRole::Developer
}

fn assistant_role() -> MessageRole {
    MessageRole::Assistant
}

/// A function call supplied by a client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunctionCallItemParam {
    /// The item ID, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The call ID generated by the model.
    pub call_id: String,
    /// Always `function_call`.
    #[serde(rename = "type", default)]
    pub type_: FunctionCallItemType,
    /// The function name.
    pub name: String,
    /// The JSON-encoded arguments.
    pub arguments: String,
    /// The call status, when returned by the API.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<FunctionCallStatus>,
}

/// A function call output supplied by a client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunctionCallOutputItemParam {
    /// The item ID, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The call ID generated by the model.
    pub call_id: String,
    /// Always `function_call_output`.
    #[serde(rename = "type", default)]
    pub type_: FunctionCallOutputItemType,
    /// The tool output.
    pub output: InputContent,
    /// The item status, when returned by the API.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<FunctionCallOutputStatus>,
}

/// An item in a request's input array.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum ItemParam {
    /// A reference to a stored item.
    ItemReference(ItemReferenceParam),
    /// A reasoning item.
    Reasoning(ReasoningItemParam),
    /// A compaction item.
    Compaction(CompactionSummaryItemParam),
    /// A user message.
    UserMessage(UserMessageItemParam),
    /// A system message.
    SystemMessage(SystemMessageItemParam),
    /// A developer message.
    DeveloperMessage(DeveloperMessageItemParam),
    /// An assistant message.
    AssistantMessage(AssistantMessageItemParam),
    /// A function call.
    FunctionCall(FunctionCallItemParam),
    /// A function call output.
    FunctionCallOutput(FunctionCallOutputItemParam),
}

impl<'de> Deserialize<'de> for ItemParam {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        use serde::de::Error;

        let value = Value::deserialize(deserializer)?;
        let item_type = value.get("type").and_then(Value::as_str);

        match item_type {
            Some("item_reference") => parse_item(value).map(Self::ItemReference),
            Some("reasoning") => parse_item(value).map(Self::Reasoning),
            Some("compaction") => parse_item(value).map(Self::Compaction),
            Some("message") => parse_message(value),
            Some("function_call") => parse_item(value).map(Self::FunctionCall),
            Some("function_call_output") => parse_item(value).map(Self::FunctionCallOutput),
            Some(other) => Err(D::Error::custom(format!("unknown item type: {other}"))),
            None => infer_item(value),
        }
    }
}

fn parse_item<T, E>(value: Value) -> Result<T, E>
where
    T: DeserializeOwned,
    E: serde::de::Error,
{
    serde_json::from_value(value).map_err(E::custom)
}

use serde::de::DeserializeOwned;

fn parse_message<E>(value: Value) -> Result<ItemParam, E>
where
    E: serde::de::Error,
{
    match value.get("role").and_then(Value::as_str) {
        Some("user") => parse_item(value).map(ItemParam::UserMessage),
        Some("system") => parse_item(value).map(ItemParam::SystemMessage),
        Some("developer") => parse_item(value).map(ItemParam::DeveloperMessage),
        Some("assistant") => parse_item(value).map(ItemParam::AssistantMessage),
        Some(other) => Err(E::custom(format!("unknown message role: {other}"))),
        None => Err(E::custom("message item requires a role")),
    }
}

fn infer_item<E>(value: Value) -> Result<ItemParam, E>
where
    E: serde::de::Error,
{
    if value.get("role").is_some() {
        return parse_message(value);
    }
    if value.get("call_id").is_some() {
        if value.get("output").is_some() {
            return parse_item(value).map(ItemParam::FunctionCallOutput);
        }
        return parse_item(value).map(ItemParam::FunctionCall);
    }
    if value.get("summary").is_some() {
        return parse_item(value).map(ItemParam::Reasoning);
    }
    if value.get("encrypted_content").is_some() {
        return parse_item(value).map(ItemParam::Compaction);
    }
    if value.get("id").is_some() {
        return parse_item(value).map(ItemParam::ItemReference);
    }
    Err(E::custom("could not determine item type"))
}

impl ItemParam {
    /// Validate the item's field constraints.
    pub fn validate(&self) -> Result<(), ProtocolError> {
        match self {
            Self::ItemReference(item) => {
                if item.id.is_empty() {
                    return Err(ProtocolError::invalid(Some("input.id"), "item ID is empty"));
                }
            }
            Self::FunctionCall(item) => validate_function_name(&item.name)?,
            Self::FunctionCallOutput(item) => {
                if item.call_id.is_empty() {
                    return Err(ProtocolError::invalid(
                        Some("input.call_id"),
                        "call ID is empty",
                    ));
                }
            }
            Self::Reasoning(item) => {
                validate_reasoning_format(item.format.as_deref())?;
                validate_reasoning_model(item.model.as_deref())?;
            }
            Self::UserMessage(_)
            | Self::SystemMessage(_)
            | Self::DeveloperMessage(_)
            | Self::AssistantMessage(_)
            | Self::Compaction(_) => {}
        }
        Ok(())
    }
}

fn validate_reasoning_format(format: Option<&str>) -> Result<(), ProtocolError> {
    let Some(format) = format else {
        return Ok(());
    };
    if format.is_empty() || format.len() > 64 {
        return Err(ProtocolError::invalid(
            Some("input.format"),
            "reasoning format must be between 1 and 64 characters",
        ));
    }
    Ok(())
}

fn validate_reasoning_model(model: Option<&str>) -> Result<(), ProtocolError> {
    let Some(model) = model else {
        return Ok(());
    };
    if model.is_empty() || model.len() > 256 {
        return Err(ProtocolError::invalid(
            Some("input.model"),
            "reasoning model must be between 1 and 256 characters",
        ));
    }
    Ok(())
}

fn validate_function_name(name: &str) -> Result<(), ProtocolError> {
    if name.is_empty() || name.len() > 64 {
        return Err(ProtocolError::invalid(
            Some("input.name"),
            "function name must be between 1 and 64 characters",
        ));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(ProtocolError::invalid(
            Some("input.name"),
            "function name may only contain letters, digits, underscores, and dashes",
        ));
    }
    Ok(())
}

/// An item in a response's output array.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ItemField {
    /// A message.
    Message {
        /// The message ID.
        id: String,
        /// The item status.
        status: MessageStatus,
        /// The message role.
        role: MessageRole,
        /// The message content.
        content: Vec<ContentPart>,
        /// Whether this was commentary or the final answer.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        phase: Option<Phase>,
    },
    /// A function call.
    FunctionCall {
        /// The item ID.
        id: String,
        /// The call ID.
        call_id: String,
        /// The function name.
        name: String,
        /// The JSON-encoded arguments.
        arguments: String,
        /// The item status.
        status: FunctionCallStatus,
    },
    /// A function call output.
    FunctionCallOutput {
        /// The item ID.
        id: String,
        /// The call ID.
        call_id: String,
        /// The tool output.
        output: InputContent,
        /// The item status.
        status: FunctionCallOutputStatus,
    },
    /// A reasoning item.
    Reasoning {
        /// The item ID.
        id: String,
        /// The reasoning content.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        content: Option<Vec<ContentPart>>,
        /// The reasoning summary parts.
        summary: Vec<ContentPart>,
        /// An encrypted representation of the reasoning.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        encrypted_content: Option<String>,
        /// The upstream dialect that produced the encrypted content.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        format: Option<String>,
        /// The model that produced the reasoning.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
    },
    /// A compaction item.
    Compaction {
        /// The item ID.
        id: String,
        /// The encrypted compaction content.
        encrypted_content: String,
        /// The actor that created the item.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        created_by: Option<String>,
    },
}
