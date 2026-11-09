//! Request and item identifiers.

use uuid::Uuid;

fn id(prefix: &str) -> String {
    format!("{prefix}_{}", Uuid::new_v4().simple())
}

/// A response identifier (`resp_...`).
pub fn response_id() -> String {
    id("resp")
}

/// A message item identifier (`msg_...`).
pub fn message_id() -> String {
    id("msg")
}

/// A function call item identifier (`fc_...`).
pub fn function_call_id() -> String {
    id("fc")
}

/// A function call output identifier (`fco_...`).
pub fn function_call_output_id() -> String {
    id("fco")
}

/// A reasoning item identifier (`rs_...`).
pub fn reasoning_id() -> String {
    id("rs")
}

/// A compaction item identifier (`cmp_...`).
pub fn compaction_id() -> String {
    id("cmp")
}

/// An HTTP request identifier (`req_...`).
pub fn request_id() -> String {
    id("req")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_have_prefixes_and_are_unique() {
        let first = response_id();
        let second = response_id();
        assert!(first.starts_with("resp_"));
        assert_ne!(first, second);
        assert!(message_id().starts_with("msg_"));
        assert!(function_call_id().starts_with("fc_"));
        assert!(reasoning_id().starts_with("rs_"));
        assert!(request_id().starts_with("req_"));
    }
}
