#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! Neutral conversation model shared by every upstream adapter.
//!
//! The IR is deliberately provider-agnostic: requests, messages, parts,
//! tools, tool calls, usage, finish reasons, and neutral streaming events.

/// The IR format revision, bumped when the neutral model changes.
pub const IR_VERSION: u32 = 1;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ir_version_is_set() {
        assert_eq!(IR_VERSION, 1);
    }
}
