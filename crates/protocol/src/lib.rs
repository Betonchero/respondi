#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! OpenResponses wire types, validation, and SSE framing.
//!
//! This crate owns the client-facing contract: request bodies, response
//! resources, items, streaming events, and the response builder that always
//! emits every required field.

/// The OpenResponses specification version this crate targets.
pub const PROTOCOL_VERSION: &str = "2026-04-24";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_version_is_set() {
        assert!(!PROTOCOL_VERSION.is_empty());
    }
}
