#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! Gemini Interactions API adapter.
//!
//! Encodes neutral requests into `interactions.create` payloads, decodes
//! interaction timelines and SSE streams into neutral responses and events,
//! and maps Gemini errors into OpenResponses errors.
//!
//! The adapter is stateless: every request sets `store: false` and sends the
//! full conversation history in `input`.

pub mod client;
pub mod config;
pub mod request;
pub mod response;
pub mod stream;

pub use client::GeminiInteractions;
pub use config::Config;

/// The upstream format name used in configuration.
pub const FORMAT: &str = "gemini-interactions";

/// The default Gemini API base URL.
pub const DEFAULT_BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta";

/// The default model used when configuration omits one.
pub const DEFAULT_MODEL: &str = "gemini-3.5-flash-lite";

/// The reasoning dialect this adapter stamps on encrypted reasoning items.
///
/// It matches the `format` value OpenRouter uses for Gemini thought signatures.
pub const REASONING_FORMAT: &str = "google-gemini-v1";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_name_is_stable() {
        assert_eq!(FORMAT, "gemini-interactions");
    }
}
