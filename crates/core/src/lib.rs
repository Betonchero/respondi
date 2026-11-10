#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! Upstream traits, response assembly, and error mapping.
//!
//! The server depends on this crate, never on a concrete provider. Adding a
//! provider means adding a crate that implements the upstream trait and a
//! config entry.

pub mod assemble;
pub mod convert;
pub mod error;
pub mod ids;
pub mod transforms;
pub mod upstream;

pub use assemble::{Assembler, assemble};
pub use error::{ConvertError, UpstreamError};
pub use transforms::{ModelTransforms, Transform, TransformConfig, TransformError, Transforms};
pub use upstream::{EventStream, Upstream};

/// The core format revision, bumped when the trait surface changes.
pub const CORE_VERSION: u32 = 1;
