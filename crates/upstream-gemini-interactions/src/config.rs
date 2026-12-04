//! Gemini Interactions adapter configuration.

use std::path::PathBuf;
use std::time::Duration;

use respondi_core::TransformConfig;

use crate::{DEFAULT_BASE_URL, DEFAULT_MODEL};

/// Configuration for one Gemini Interactions upstream.
#[derive(Debug, Clone)]
pub struct Config {
    /// The API base URL, such as `https://generativelanguage.googleapis.com/v1beta`.
    pub base_url: String,
    /// The Gemini API key.
    pub api_key: Option<String>,
    /// The model used when a request omits one.
    pub default_model: String,
    /// The reasoning dialect stamped on and accepted from thought signatures.
    ///
    /// Defaults to the Gemini dialect; an operator can override it when a
    /// compatible gateway uses a different name.
    pub reasoning_format: String,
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
            timeout: Duration::from_secs(120),
            connect_timeout: Duration::from_secs(10),
            retry_attempts: 2,
            retry_backoff: Duration::from_millis(250),
            scripts_dir: PathBuf::new(),
            request_transforms: TransformConfig::default(),
        }
    }
}
