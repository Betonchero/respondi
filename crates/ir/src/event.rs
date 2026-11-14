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
    /// A reasoning item started.
    ///
    /// The optional id is the provider's item id, when it has one. An adapter
    /// that must replay the exact item id sends it here before any reasoning
    /// delta; otherwise the assembler mints a gateway id.
    ReasoningStart {
        /// The provider item id, when the upstream supplies one.
        id: Option<String>,
    },
    /// The dialect that produced the current reasoning item, once known.
    ///
    /// Streams often reveal it only on `output_item.done`, after the item
    /// started, so it is reported separately from
    /// [`Event::ReasoningStart`].
    ReasoningFormat(String),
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
