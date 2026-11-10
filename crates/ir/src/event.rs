//! Neutral streaming events.

use crate::model::{Finish, Usage};

/// An event emitted by an upstream while generating a response.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Generation started.
    Start,
    /// A chunk of output text.
    TextDelta(String),
    /// A tool call started.
    ToolCallStart {
        /// The upstream index of the tool call.
        index: usize,
        /// The provider call ID.
        id: String,
        /// The function name.
        name: String,
    },
    /// A chunk of tool-call arguments.
    ToolCallDelta {
        /// The upstream index of the tool call.
        index: usize,
        /// The arguments delta.
        arguments: String,
    },
    /// A tool call completed.
    ToolCallEnd {
        /// The upstream index of the tool call.
        index: usize,
        /// The provider call ID.
        call_id: String,
        /// The function name.
        name: String,
        /// The complete arguments string.
        arguments: String,
    },
    /// A chunk of reasoning text.
    ReasoningDelta(String),
    /// A chunk of reasoning summary text.
    ReasoningSummaryDelta(String),
    /// An opaque signature that preserves provider reasoning state.
    ReasoningSignature(String),
    /// The current reasoning item is complete.
    ReasoningEnd,
    /// Token usage became available.
    Usage(Usage),
    /// Generation finished.
    Finish(Finish),
    /// The upstream reported an error mid-stream.
    Error {
        /// A machine-readable code, when available.
        code: Option<String>,
        /// A human-readable message.
        message: String,
    },
}
