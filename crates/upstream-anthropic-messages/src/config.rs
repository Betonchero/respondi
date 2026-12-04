//! Anthropic Messages adapter configuration.

use std::path::PathBuf;
use std::time::Duration;

use respondi_core::TransformConfig;
use serde::{Deserialize, Serialize};

use crate::{ANTHROPIC_VERSION, DEFAULT_BASE_URL, DEFAULT_MODEL};

/// Whether the adapter asks for automatic prompt caching.
///
/// Anthropic does not cache on its own: a request either names a breakpoint on
/// a content block or carries one top-level marker, which the service advances
/// over the conversation prefix as it grows. Automatic caching is the shape
/// that pays off in a multi-turn loop, where every later turn reads the earlier
/// prefix at the cache-read rate.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CacheControl {
    /// Send a top-level `cache_control` marker.
    #[default]
    Auto,
    /// Send no cache marker, leaving prompt caching to the client's own blocks
    /// or to none at all.
    Off,
}

/// Configuration for one Anthropic Messages upstream.
#[derive(Debug, Clone)]
pub struct Config {
    /// The API base URL, such as `https://api.anthropic.com/v1`.
    pub base_url: String,
    /// The Anthropic API key, or an OpenRouter key when pointed at OpenRouter.
    pub api_key: Option<String>,
    /// The model used when a request omits one.
    pub default_model: String,
    /// The reasoning dialect stamped on and accepted from thinking blocks.
    ///
    /// Defaults to the Anthropic dialect; an operator can override it when a
    /// compatible gateway uses a different name.
    pub reasoning_format: String,
    /// The `anthropic-version` value sent with every request.
    ///
    /// The version pins the API contract, not the features: within a version
    /// Anthropic only adds optional inputs. A version that removes the
    /// sampling parameters (`2026-10-21` and later) makes the adapter stop
    /// sending `temperature` and `top_p`.
    pub version: String,
    /// Whether to request automatic prompt caching.
    pub cache_control: CacheControl,
    /// The total request timeout.
    pub timeout: Duration,
    /// The connection-establishment timeout.
    pub connect_timeout: Duration,
    /// How many times to retry a transient failure.
    pub retry_attempts: u32,
    /// The base delay between retries.
    pub retry_backoff: Duration,
    /// Directory used to resolve relative transform paths.
    pub scripts_dir: PathBuf,
    /// jq transforms applied to the encoded request body.
    pub request_transforms: TransformConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            base_url: DEFAULT_BASE_URL.to_owned(),
            api_key: None,
            default_model: DEFAULT_MODEL.to_owned(),
            reasoning_format: crate::REASONING_FORMAT.to_owned(),
            version: ANTHROPIC_VERSION.to_owned(),
            cache_control: CacheControl::default(),
            timeout: Duration::from_secs(120),
            connect_timeout: Duration::from_secs(10),
            retry_attempts: 2,
            retry_backoff: Duration::from_millis(250),
            scripts_dir: PathBuf::new(),
            request_transforms: TransformConfig::default(),
        }
    }
}
