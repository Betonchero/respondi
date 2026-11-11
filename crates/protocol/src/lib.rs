#![forbid(unsafe_code)]
//! OpenResponses wire types, validation, and SSE framing.
//!
//! This crate owns the client-facing contract: request bodies, response
//! resources, items, streaming events, and the response builder that always
//! emits every required field.

pub mod builder;
pub mod content;
pub mod enums;
pub mod error;
pub mod events;
pub mod items;
pub mod params;
pub mod request;
pub mod response;
pub mod sse;
pub mod tools;
pub mod ws;

pub use builder::ResponseBuilder;
pub use content::{
    Annotation, AssistantContent, AssistantContentPart, ContentPart, InputContent,
    InputContentPart, LogProb, TopLogProb, UrlCitationParam,
};
pub use enums::{
    FunctionCallOutputStatus, FunctionCallStatus, ImageDetail, Include, MessageRole, MessageStatus,
    Phase, ReasoningEffort, ReasoningSummary, ResponseObject, ResponseStatus, ServiceTier,
    ToolChoiceValue, Truncation, Verbosity,
};
pub use error::ProtocolError;
pub use events::{ErrorPayload, EventSequencer, StreamingEvent, TerminalGuard, is_terminal};
pub use items::{
    AssistantMessageItemParam, CompactionSummaryItemParam, DeveloperMessageItemParam,
    FunctionCallItemParam, FunctionCallOutputItemParam, ItemField, ItemParam, ItemReferenceParam,
    ReasoningItemParam, SystemMessageItemParam, UserMessageItemParam,
};
pub use params::{
    JsonSchemaResponseFormatParam, MetadataParam, Reasoning, ReasoningParam, StreamOptionsParam,
    TextField, TextFormat, TextFormatParam, TextParam, TextResponseFormat,
};
pub use request::{CreateResponseBody, InputParam};
pub use response::{
    Error, IncompleteDetails, InputTokensDetails, OutputTokensDetails, ResponseResource, Usage,
};
pub use sse::{DONE_FRAME, encode_event, encode_frame, is_done};
pub use tools::{
    AllowedToolChoice, AllowedToolsParam, FunctionTool, FunctionToolChoice, FunctionToolParam,
    ResponsesToolParam, SpecificFunctionParam, Tool, ToolChoice, ToolChoiceParam,
};
pub use ws::{WebSocketError, WebSocketErrorEvent};

/// The OpenResponses specification version this crate targets.
pub const PROTOCOL_VERSION: &str = "2026-04-24";

/// The current Unix time in seconds.
pub fn now_unix() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};

    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_version_is_set() {
        assert_eq!(PROTOCOL_VERSION, "2026-04-24");
    }
}
