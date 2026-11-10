//! OpenAI Chat Completions adapter configuration.

use std::path::PathBuf;
use std::time::Duration;

use respondi_core::TransformConfig;

/// The request field used to cap output tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaxTokensField {
    /// The legacy `max_tokens` field.
    MaxTokens,
    /// The newer `max_completion_tokens` field.
    MaxCompletionTokens,
}

impl MaxTokensField {
    /// Parse a configured field name.
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "max_tokens" => Ok(Self::MaxTokens),
            "max_completion_tokens" => Ok(Self::MaxCompletionTokens),
            other => Err(format!(
                "unknown max_tokens_field {other:?}; expected max_tokens or max_completion_tokens"
            )),
        }
    }

    /// The wire field name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MaxTokens => "max_tokens",
            Self::MaxCompletionTokens => "max_completion_tokens",
        }
    }
}

/// Configuration for one OpenAI-compatible Chat Completions upstream.
#[derive(Debug, Clone)]
pub struct Config {
    /// The API base URL, such as `https://api.openai.com/v1`.
    pub base_url: String,
    /// The bearer token, when the upstream requires one.
    pub api_key: Option<String>,
    /// The model used when a request omits one.
    pub default_model: String,
    /// Which request field caps output tokens.
    pub max_tokens_field: MaxTokensField,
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
            base_url: "https://api.openai.com/v1".to_owned(),
            api_key: None,
            default_model: "gpt-4o-mini".to_owned(),
            max_tokens_field: MaxTokensField::MaxCompletionTokens,
            timeout: Duration::from_secs(120),
            connect_timeout: Duration::from_secs(10),
            retry_attempts: 2,
            retry_backoff: Duration::from_millis(250),
            scripts_dir: PathBuf::new(),
            request_transforms: TransformConfig::default(),
        }
    }
}
