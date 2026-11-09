#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! Upstream traits, response assembly, and error mapping.
//!
//! The server depends on this crate, never on a concrete provider. Adding a
//! provider means adding a crate that implements the upstream trait and a
//! config entry.

/// The core format revision, bumped when the trait surface changes.
pub const CORE_VERSION: u32 = 1;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_version_is_set() {
        assert_eq!(CORE_VERSION, 1);
    }
}
