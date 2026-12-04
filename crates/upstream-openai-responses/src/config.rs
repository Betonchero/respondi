//! OpenAI Responses adapter configuration.

use std::path::PathBuf;
use std::time::Duration;

use respondi_core::{ReasoningFormat, TransformConfig};

use crate::{DEFAULT_BASE_URL, DEFAULT_MODEL};

/// Configuration for one OpenAI Responses upstream.
#[derive(Debug, Clone)]
pub struct Config {
    /// The API base URL, such as `https://api.openai.com/v1`.
    pub base_url: String,
    /// The bearer token, when the upstream requires one.
    pub api_key: Option<String>,
    /// The model used when a request omits one.
    pub default_model: String,
    /// How to label and replay encrypted reasoning.
    ///
    /// Disabled by default: raw reasoning text replays, encrypted content is
    /// dropped. `Infer` restores the OpenRouter-style per-item detection.
    pub reasoning_format: ReasoningFormat,
    /// Whether encrypted replay also requires the minting model to match.
    ///
    /// OpenAI binds `encrypted_content` to the model, so this defaults to
    /// `true`. An operator whose provider accepts a signature across models
    /// can opt out.
    pub reasoning_model_check: bool,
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
            reasoning_format: ReasoningFormat::default(),
            reasoning_model_check: true,
            timeout: Duration::from_secs(120),
            connect_timeout: Duration::from_secs(10),
            retry_attempts: 2,
            retry_backoff: Duration::from_millis(250),
            scripts_dir: PathBuf::new(),
            request_transforms: TransformConfig::default(),
        }
    }
}
