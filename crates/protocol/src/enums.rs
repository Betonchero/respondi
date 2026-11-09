//! Enumerations shared by requests, responses, and events.

use serde::{Deserialize, Serialize};

macro_rules! string_enum {
    (
        $(#[$meta:meta])*
        $name:ident {
            $($variant:ident => $value:literal),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name {
            $(
                #[serde(rename = $value)]
                $variant,
            )+
        }
    };
}

string_enum! {
    /// A label on an assistant message.
    Phase {
        Commentary => "commentary",
        FinalAnswer => "final_answer",
    }
}

string_enum! {
    /// The role of a message.
    MessageRole {
        User => "user",
        Assistant => "assistant",
        System => "system",
        Developer => "developer",
    }
}

string_enum! {
    /// The lifecycle status of a message item.
    MessageStatus {
        InProgress => "in_progress",
        Completed => "completed",
        Incomplete => "incomplete",
    }
}

string_enum! {
    /// The lifecycle status of a function call item.
    FunctionCallStatus {
        InProgress => "in_progress",
        Completed => "completed",
        Incomplete => "incomplete",
    }
}

string_enum! {
    /// The lifecycle status of a function call output item.
    FunctionCallOutputStatus {
        InProgress => "in_progress",
        Completed => "completed",
        Incomplete => "incomplete",
    }
}

string_enum! {
    /// The detail level requested for an image.
    ImageDetail {
        Low => "low",
        High => "high",
        Auto => "auto",
    }
}

string_enum! {
    /// Extra fields that may be included in a response.
    Include {
        ReasoningEncryptedContent => "reasoning.encrypted_content",
        MessageOutputTextLogprobs => "message.output_text.logprobs",
    }
}

string_enum! {
    /// The verbosity requested for text output.
    Verbosity {
        Low => "low",
        Medium => "medium",
        High => "high",
    }
}

string_enum! {
    /// The reasoning effort requested for a model.
    ReasoningEffort {
        None => "none",
        Low => "low",
        Medium => "medium",
        High => "high",
        XHigh => "xhigh",
    }
}

string_enum! {
    /// The reasoning summary style requested for a model.
    ReasoningSummary {
        Concise => "concise",
        Detailed => "detailed",
        Auto => "auto",
    }
}

string_enum! {
    /// How the service truncates over-long input.
    Truncation {
        Auto => "auto",
        Disabled => "disabled",
    }
}

string_enum! {
    /// The service tier requested for a response.
    ServiceTier {
        Auto => "auto",
        Default => "default",
        Flex => "flex",
        Priority => "priority",
    }
}

string_enum! {
    /// The value form of a tool choice.
    ToolChoiceValue {
        None => "none",
        Auto => "auto",
        Required => "required",
    }
}

string_enum! {
    /// The lifecycle status of a response.
    ResponseStatus {
        Queued => "queued",
        InProgress => "in_progress",
        Completed => "completed",
        Incomplete => "incomplete",
        Failed => "failed",
    }
}

string_enum! {
    /// The fixed object type of a response resource.
    ResponseObject {
        Response => "response",
    }
}

#[allow(clippy::derivable_impls)]
impl Default for Truncation {
    fn default() -> Self {
        Self::Disabled
    }
}

#[allow(clippy::derivable_impls)]
impl Default for ServiceTier {
    fn default() -> Self {
        Self::Default
    }
}

#[allow(clippy::derivable_impls)]
impl Default for ResponseStatus {
    fn default() -> Self {
        Self::InProgress
    }
}

#[allow(clippy::derivable_impls)]
impl Default for ResponseObject {
    fn default() -> Self {
        Self::Response
    }
}

impl ServiceTier {
    /// The wire representation of the service tier.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Default => "default",
            Self::Flex => "flex",
            Self::Priority => "priority",
        }
    }
}
