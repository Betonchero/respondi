#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! Upstream traits, response assembly, and error mapping.
//!
//! The server depends on this crate, never on a concrete provider. Adding a
//! provider means adding a crate that implements the upstream trait and a
//! config entry.

pub mod assemble;
pub mod catalog;
pub mod convert;
pub mod error;
pub mod exchange;
pub mod headers;
pub mod ids;
pub mod reasoning;
pub mod transforms;
pub mod upstream;

pub use assemble::{Assembler, assemble};
pub use catalog::{
    Capabilities, Catalog, EffortLevel, EnrichMode, Model, ModelsDevData, ModelsDevSource, Pricing,
    Reasoning, StaticModel, enrich_from_models_dev, filter_models, merge_static,
    normalize_upstream, usage_cost_usd,
};
pub use error::{ConvertError, UpstreamError};
pub use exchange::{ExchangeTrace, TraceTransform};
pub use headers::{HeaderError, HeaderInfo, HeaderSet};
pub use reasoning::ReasoningFormat;
pub use transforms::{
    ModelTransforms, RawTransforms, ResolvedTransform, Transform, TransformConfig, TransformError,
    Transforms,
};
pub use upstream::{EventStream, Upstream};

/// The core format revision, bumped when the trait surface changes.
pub const CORE_VERSION: u32 = 3;
