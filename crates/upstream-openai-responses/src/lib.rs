#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! OpenAI Responses API adapter.
//!
//! Encodes neutral requests into Responses payloads, decodes response resources
//! and SSE streams into neutral responses and events, and maps OpenAI errors
//! into OpenResponses errors.
//!
//! The adapter is stateless: every request sends the full conversation history
//! and sets `store: false`. The gateway resolves `previous_response_id` before
//! an adapter sees the request.

pub mod client;
pub mod config;
pub mod request;
pub mod response;
pub mod stream;

pub use client::OpenAiResponses;
pub use config::Config;

/// The upstream format name used in configuration.
pub const FORMAT: &str = "openai-responses";

/// The default OpenAI API base URL.
pub const DEFAULT_BASE_URL: &str = "https://api.openai.com/v1";

/// The default model used when configuration omits one.
pub const DEFAULT_MODEL: &str = "gpt-4o-mini";

/// The reasoning dialect inferred when a provider omits `format` but returns
/// an encrypted blob.
///
/// It matches the `format` value OpenRouter uses for OpenAI Responses
/// reasoning. A provider that names its own dialect (for example
/// `bedrock-openai-responses-v1`) keeps that name instead.
pub const REASONING_FORMAT: &str = "openai-responses-v1";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_name_is_stable() {
        assert_eq!(FORMAT, "openai-responses");
    }
}
