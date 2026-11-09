#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! OpenAI Chat Completions adapter.
//!
//! Encodes neutral requests into Chat Completions requests, decodes replies
//! and streams into neutral responses and events, and maps upstream errors
//! into OpenResponses errors.

pub mod client;
pub mod config;
pub mod request;
pub mod response;
pub mod stream;

pub use client::OpenAiChat;
pub use config::{Config, MaxTokensField};

/// The upstream format name used in configuration.
pub const FORMAT: &str = "openai-chat";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_name_is_stable() {
        assert_eq!(FORMAT, "openai-chat");
    }
}
