//! Semantic streaming events.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::content::{Annotation, ContentPart, LogProb};
use crate::error::ProtocolError;
use crate::items::ItemField;
use crate::response::ResponseResource;

/// An error payload emitted in a streaming error event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorPayload {
    /// The error type.
    #[serde(rename = "type")]
    pub type_: String,
    /// The machine-readable error code, if any.
    pub code: Option<String>,
    /// The human-readable message.
    pub message: String,
    /// The parameter associated with the error, if any.
    pub param: Option<String>,
    /// Response headers associated with the error, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headers: Option<BTreeMap<String, String>>,
}

impl ErrorPayload {
    /// Build an error payload with the common fields set.
    pub fn new(
        type_: impl Into<String>,
        code: Option<String>,
        message: impl Into<String>,
        param: Option<String>,
    ) -> Self {
        Self {
            type_: type_.into(),
            code,
            message: message.into(),
            param,
            headers: None,
        }
    }
}

/// Every event that may appear in a streaming response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum StreamingEvent {
    /// The response was created.
    #[serde(rename = "response.created")]
    ResponseCreated {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The response snapshot.
        response: Box<ResponseResource>,
    },
    /// The response was queued.
    #[serde(rename = "response.queued")]
    ResponseQueued {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The response snapshot.
        response: Box<ResponseResource>,
    },
    /// The response started generating.
    #[serde(rename = "response.in_progress")]
    ResponseInProgress {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The response snapshot.
        response: Box<ResponseResource>,
    },
    /// The response completed.
    #[serde(rename = "response.completed")]
    ResponseCompleted {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The response snapshot.
        response: Box<ResponseResource>,
    },
    /// The response failed.
    #[serde(rename = "response.failed")]
    ResponseFailed {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The response snapshot.
        response: Box<ResponseResource>,
    },
    /// The response was incomplete.
    #[serde(rename = "response.incomplete")]
    ResponseIncomplete {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The response snapshot.
        response: Box<ResponseResource>,
    },
    /// An output item was added.
    #[serde(rename = "response.output_item.added")]
    OutputItemAdded {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The index of the output item.
        output_index: u32,
        /// The item.
        item: Option<Box<ItemField>>,
    },
    /// An output item was completed.
    #[serde(rename = "response.output_item.done")]
    OutputItemDone {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The index of the output item.
        output_index: u32,
        /// The item.
        item: Option<Box<ItemField>>,
    },
    /// A reasoning summary part was added.
    #[serde(rename = "response.reasoning_summary_part.added")]
    ReasoningSummaryPartAdded {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The ID of the item.
        item_id: String,
        /// The index of the output item.
        output_index: u32,
        /// The index of the summary part.
        summary_index: u32,
        /// The summary part.
        part: ContentPart,
    },
    /// A reasoning summary part was completed.
    #[serde(rename = "response.reasoning_summary_part.done")]
    ReasoningSummaryPartDone {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The ID of the item.
        item_id: String,
        /// The index of the output item.
        output_index: u32,
        /// The index of the summary part.
        summary_index: u32,
        /// The summary part.
        part: ContentPart,
    },
    /// A content part was added.
    #[serde(rename = "response.content_part.added")]
    ContentPartAdded {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The ID of the item.
        item_id: String,
        /// The index of the output item.
        output_index: u32,
        /// The index of the content part.
        content_index: u32,
        /// The content part.
        part: ContentPart,
    },
    /// A content part was completed.
    #[serde(rename = "response.content_part.done")]
    ContentPartDone {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The ID of the item.
        item_id: String,
        /// The index of the output item.
        output_index: u32,
        /// The index of the content part.
        content_index: u32,
        /// The content part.
        part: ContentPart,
    },
    /// Output text was incrementally added.
    #[serde(rename = "response.output_text.delta")]
    OutputTextDelta {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The ID of the item.
        item_id: String,
        /// The index of the output item.
        output_index: u32,
        /// The index of the content part.
        content_index: u32,
        /// The text delta.
        delta: String,
        /// Token log probabilities, when requested.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        logprobs: Option<Vec<LogProb>>,
        /// An obfuscation string.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        obfuscation: Option<String>,
    },
    /// Output text was completed.
    #[serde(rename = "response.output_text.done")]
    OutputTextDone {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The ID of the item.
        item_id: String,
        /// The index of the output item.
        output_index: u32,
        /// The index of the content part.
        content_index: u32,
        /// The final text.
        text: String,
        /// Token log probabilities, when requested.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        logprobs: Option<Vec<LogProb>>,
    },
    /// Refusal text was incrementally added.
    #[serde(rename = "response.refusal.delta")]
    RefusalDelta {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The ID of the item.
        item_id: String,
        /// The index of the output item.
        output_index: u32,
        /// The index of the content part.
        content_index: u32,
        /// The refusal delta.
        delta: String,
    },
    /// Refusal text was completed.
    #[serde(rename = "response.refusal.done")]
    RefusalDone {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The ID of the item.
        item_id: String,
        /// The index of the output item.
        output_index: u32,
        /// The index of the content part.
        content_index: u32,
        /// The final refusal text.
        refusal: String,
    },
    /// Reasoning text was incrementally added.
    #[serde(rename = "response.reasoning.delta")]
    ReasoningDelta {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The ID of the item.
        item_id: String,
        /// The index of the output item.
        output_index: u32,
        /// The index of the reasoning content.
        content_index: u32,
        /// The reasoning delta.
        delta: String,
        /// An obfuscation string.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        obfuscation: Option<String>,
    },
    /// Reasoning text was completed.
    #[serde(rename = "response.reasoning.done")]
    ReasoningDone {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The ID of the item.
        item_id: String,
        /// The index of the output item.
        output_index: u32,
        /// The index of the reasoning content.
        content_index: u32,
        /// The final reasoning text.
        text: String,
    },
    /// A reasoning summary was incrementally added.
    #[serde(rename = "response.reasoning_summary_text.delta")]
    ReasoningSummaryDelta {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The ID of the item.
        item_id: String,
        /// The index of the output item.
        output_index: u32,
        /// The index of the summary content.
        summary_index: u32,
        /// The summary delta.
        delta: String,
        /// An obfuscation string.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        obfuscation: Option<String>,
    },
    /// A reasoning summary was completed.
    #[serde(rename = "response.reasoning_summary_text.done")]
    ReasoningSummaryDone {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The ID of the item.
        item_id: String,
        /// The index of the output item.
        output_index: u32,
        /// The index of the summary content.
        summary_index: u32,
        /// The final summary text.
        text: String,
    },
    /// An annotation was added to output text.
    #[serde(rename = "response.output_text.annotation.added")]
    OutputTextAnnotationAdded {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The ID of the item.
        item_id: String,
        /// The index of the output item.
        output_index: u32,
        /// The index of the content part.
        content_index: u32,
        /// The index of the annotation.
        annotation_index: u32,
        /// The annotation.
        annotation: Option<Annotation>,
    },
    /// Function call arguments were incrementally added.
    #[serde(rename = "response.function_call_arguments.delta")]
    FunctionCallArgumentsDelta {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The ID of the item.
        item_id: String,
        /// The index of the output item.
        output_index: u32,
        /// The arguments delta.
        delta: String,
        /// An obfuscation string.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        obfuscation: Option<String>,
    },
    /// Function call arguments were completed.
    #[serde(rename = "response.function_call_arguments.done")]
    FunctionCallArgumentsDone {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The ID of the item.
        item_id: String,
        /// The index of the output item.
        output_index: u32,
        /// The final arguments string.
        arguments: String,
    },
    /// An error was emitted.
    #[serde(rename = "error")]
    Error {
        /// The monotonic sequence number.
        sequence_number: u64,
        /// The error payload.
        error: ErrorPayload,
    },
}

impl StreamingEvent {
    /// The wire name of the event.
    pub fn event_type(&self) -> &'static str {
        match self {
            Self::ResponseCreated { .. } => "response.created",
            Self::ResponseQueued { .. } => "response.queued",
            Self::ResponseInProgress { .. } => "response.in_progress",
            Self::ResponseCompleted { .. } => "response.completed",
            Self::ResponseFailed { .. } => "response.failed",
            Self::ResponseIncomplete { .. } => "response.incomplete",
            Self::OutputItemAdded { .. } => "response.output_item.added",
            Self::OutputItemDone { .. } => "response.output_item.done",
            Self::ReasoningSummaryPartAdded { .. } => "response.reasoning_summary_part.added",
            Self::ReasoningSummaryPartDone { .. } => "response.reasoning_summary_part.done",
            Self::ContentPartAdded { .. } => "response.content_part.added",
            Self::ContentPartDone { .. } => "response.content_part.done",
            Self::OutputTextDelta { .. } => "response.output_text.delta",
            Self::OutputTextDone { .. } => "response.output_text.done",
            Self::RefusalDelta { .. } => "response.refusal.delta",
            Self::RefusalDone { .. } => "response.refusal.done",
            Self::ReasoningDelta { .. } => "response.reasoning.delta",
            Self::ReasoningDone { .. } => "response.reasoning.done",
            Self::ReasoningSummaryDelta { .. } => "response.reasoning_summary_text.delta",
            Self::ReasoningSummaryDone { .. } => "response.reasoning_summary_text.done",
            Self::OutputTextAnnotationAdded { .. } => "response.output_text.annotation.added",
            Self::FunctionCallArgumentsDelta { .. } => "response.function_call_arguments.delta",
            Self::FunctionCallArgumentsDone { .. } => "response.function_call_arguments.done",
            Self::Error { .. } => "error",
        }
    }

    /// The event's sequence number.
    pub fn sequence_number(&self) -> u64 {
        match self {
            Self::ResponseCreated {
                sequence_number, ..
            }
            | Self::ResponseQueued {
                sequence_number, ..
            }
            | Self::ResponseInProgress {
                sequence_number, ..
            }
            | Self::ResponseCompleted {
                sequence_number, ..
            }
            | Self::ResponseFailed {
                sequence_number, ..
            }
            | Self::ResponseIncomplete {
                sequence_number, ..
            }
            | Self::OutputItemAdded {
                sequence_number, ..
            }
            | Self::OutputItemDone {
                sequence_number, ..
            }
            | Self::ReasoningSummaryPartAdded {
                sequence_number, ..
            }
            | Self::ReasoningSummaryPartDone {
                sequence_number, ..
            }
            | Self::ContentPartAdded {
                sequence_number, ..
            }
            | Self::ContentPartDone {
                sequence_number, ..
            }
            | Self::OutputTextDelta {
                sequence_number, ..
            }
            | Self::OutputTextDone {
                sequence_number, ..
            }
            | Self::RefusalDelta {
                sequence_number, ..
            }
            | Self::RefusalDone {
                sequence_number, ..
            }
            | Self::ReasoningDelta {
                sequence_number, ..
            }
            | Self::ReasoningDone {
                sequence_number, ..
            }
            | Self::ReasoningSummaryDelta {
                sequence_number, ..
            }
            | Self::ReasoningSummaryDone {
                sequence_number, ..
            }
            | Self::OutputTextAnnotationAdded {
                sequence_number, ..
            }
            | Self::FunctionCallArgumentsDelta {
                sequence_number, ..
            }
            | Self::FunctionCallArgumentsDone {
                sequence_number, ..
            }
            | Self::Error {
                sequence_number, ..
            } => *sequence_number,
        }
    }

    /// Replace the event's sequence number.
    pub fn set_sequence_number(&mut self, value: u64) {
        match self {
            Self::ResponseCreated {
                sequence_number, ..
            }
            | Self::ResponseQueued {
                sequence_number, ..
            }
            | Self::ResponseInProgress {
                sequence_number, ..
            }
            | Self::ResponseCompleted {
                sequence_number, ..
            }
            | Self::ResponseFailed {
                sequence_number, ..
            }
            | Self::ResponseIncomplete {
                sequence_number, ..
            }
            | Self::OutputItemAdded {
                sequence_number, ..
            }
            | Self::OutputItemDone {
                sequence_number, ..
            }
            | Self::ReasoningSummaryPartAdded {
                sequence_number, ..
            }
            | Self::ReasoningSummaryPartDone {
                sequence_number, ..
            }
            | Self::ContentPartAdded {
                sequence_number, ..
            }
            | Self::ContentPartDone {
                sequence_number, ..
            }
            | Self::OutputTextDelta {
                sequence_number, ..
            }
            | Self::OutputTextDone {
                sequence_number, ..
            }
            | Self::RefusalDelta {
                sequence_number, ..
            }
            | Self::RefusalDone {
                sequence_number, ..
            }
            | Self::ReasoningDelta {
                sequence_number, ..
            }
            | Self::ReasoningDone {
                sequence_number, ..
            }
            | Self::ReasoningSummaryDelta {
                sequence_number, ..
            }
            | Self::ReasoningSummaryDone {
                sequence_number, ..
            }
            | Self::OutputTextAnnotationAdded {
                sequence_number, ..
            }
            | Self::FunctionCallArgumentsDelta {
                sequence_number, ..
            }
            | Self::FunctionCallArgumentsDone {
                sequence_number, ..
            }
            | Self::Error {
                sequence_number, ..
            } => *sequence_number = value,
        }
    }

    /// Whether this event terminates the stream.
    pub fn is_terminal(&self) -> bool {
        is_terminal(self)
    }
}

/// Whether an event terminates the stream.
pub fn is_terminal(event: &StreamingEvent) -> bool {
    matches!(
        event,
        StreamingEvent::ResponseCompleted { .. }
            | StreamingEvent::ResponseFailed { .. }
            | StreamingEvent::ResponseIncomplete { .. }
    )
}

/// Assigns strictly increasing sequence numbers to events.
#[derive(Debug, Default)]
pub struct EventSequencer {
    next: u64,
}

impl EventSequencer {
    /// Start at sequence number zero.
    pub fn new() -> Self {
        Self::default()
    }

    /// Return the next sequence number.
    pub fn next_sequence(&mut self) -> u64 {
        let current = self.next;
        self.next = self.next.saturating_add(1);
        current
    }

    /// Assign the next sequence number to an event.
    pub fn assign(&mut self, mut event: StreamingEvent) -> StreamingEvent {
        let next = self.next_sequence();
        event.set_sequence_number(next);
        event
    }
}

/// Tracks whether a stream has emitted a terminal event.
#[derive(Debug, Default)]
pub struct TerminalGuard {
    seen: bool,
}

impl TerminalGuard {
    /// Record an emitted event.
    pub fn observe(&mut self, event: &StreamingEvent) {
        if event.is_terminal() {
            self.seen = true;
        }
    }

    /// Whether a terminal event has been seen.
    pub fn is_satisfied(&self) -> bool {
        self.seen
    }

    /// Fail if the stream ended without a terminal event.
    pub fn finish(&self) -> Result<(), ProtocolError> {
        if self.seen {
            Ok(())
        } else {
            Err(ProtocolError::invalid(
                None,
                "stream ended without a terminal response event",
            ))
        }
    }
}
