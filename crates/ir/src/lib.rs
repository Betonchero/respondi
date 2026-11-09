#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! Neutral conversation model shared by every upstream adapter.
//!
//! The IR is deliberately provider-agnostic: requests, messages, parts,
//! tools, tool calls, usage, finish reasons, and neutral streaming events.

pub mod event;
pub mod model;

pub use event::Event;
pub use model::{
    Compaction, Finish, Item, Message, Part, Phase, Reasoning, ReasoningEffort, Request, Response,
    Role, TextFormat, Tool, ToolCall, ToolChoice, ToolMode, ToolOutput, Usage,
};

/// The IR format revision, bumped when the neutral model changes.
pub const IR_VERSION: u32 = 1;
