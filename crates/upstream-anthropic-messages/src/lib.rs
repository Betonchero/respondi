#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! Anthropic Messages API adapter.
//!
//! Encodes neutral requests into Messages payloads, decodes message responses
//! and SSE streams into neutral responses and events, and maps Anthropic
//! errors into OpenResponses errors.
//!
//! The adapter targets the latest Messages surface: leading instructions are
//! sent in the top-level `system` field, while later system/developer messages
//! stay positional as `role: "system"` turns.

pub mod client;
pub mod config;
pub mod request;
pub mod response;
pub mod stream;

pub use client::AnthropicMessages;
pub use config::{CacheControl, Config};

/// The upstream format name used in configuration.
pub const FORMAT: &str = "anthropic-messages";

/// The default Anthropic API base URL.
pub const DEFAULT_BASE_URL: &str = "https://api.anthropic.com/v1";

/// The default model used when configuration omits one.
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";

/// The `max_tokens` value used when a request omits `max_output_tokens`.
pub const DEFAULT_MAX_TOKENS: i64 = 8192;

/// The Anthropic API version header value.
pub const ANTHROPIC_VERSION: &str = "2023-06-01";

/// The reasoning dialect this adapter stamps on encrypted reasoning items.
///
/// It matches the `format` value OpenRouter uses for Claude thinking blocks, so
/// a trajectory replayed through OpenRouter's Messages endpoint keeps working.
pub const REASONING_FORMAT: &str = "anthropic-claude-v1";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_name_is_stable() {
        assert_eq!(FORMAT, "anthropic-messages");
    }
}
