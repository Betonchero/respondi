//! Shared application state.

use std::sync::Arc;

use respondi_core::Upstream as UpstreamTrait;
use respondi_upstream_openai_chat::{Config as AdapterConfig, MaxTokensField, OpenAiChat};

use crate::config::{Config, ConfigError};

/// State shared by every request handler.
#[derive(Clone)]
pub struct AppState {
    upstream: Arc<dyn UpstreamTrait>,
    client_api_key: Option<String>,
    max_body_bytes: usize,
}

impl AppState {
    /// Build state from configuration.
    pub fn from_config(config: &Config) -> Result<Self, ConfigError> {
        Ok(Self {
            upstream: Arc::new(build_upstream(config)?),
            client_api_key: config.server.api_key.clone(),
            max_body_bytes: config.server.max_body_bytes,
        })
    }

    /// Build state around an already-constructed upstream, for tests.
    pub fn new(upstream: Arc<dyn UpstreamTrait>, client_api_key: Option<String>) -> Self {
        Self {
            upstream,
            client_api_key,
            max_body_bytes: 16 * 1024 * 1024,
        }
    }

    /// The configured upstream.
    pub fn upstream(&self) -> &Arc<dyn UpstreamTrait> {
        &self.upstream
    }

    /// The optional client key that requests must present.
    pub fn client_api_key(&self) -> Option<&str> {
        self.client_api_key.as_deref()
    }

    /// The largest accepted request body.
    pub fn max_body_bytes(&self) -> usize {
        self.max_body_bytes
    }
}

fn build_upstream(config: &Config) -> Result<OpenAiChat, ConfigError> {
    if config.upstream.kind != respondi_upstream_openai_chat::FORMAT {
        return Err(ConfigError::Invalid {
            field: "upstream.kind".to_owned(),
            message: format!(
                "unsupported upstream kind {:?}; v0 supports only {:?}",
                config.upstream.kind,
                respondi_upstream_openai_chat::FORMAT
            ),
        });
    }

    let max_tokens_field =
        MaxTokensField::parse(&config.upstream.max_tokens_field).map_err(|message| {
            ConfigError::Invalid {
                field: "upstream.max_tokens_field".to_owned(),
                message,
            }
        })?;

    OpenAiChat::new(AdapterConfig {
        base_url: config.upstream.base_url.clone(),
        api_key: config.upstream.api_key.clone(),
        default_model: config.upstream.default_model.clone(),
        max_tokens_field,
        timeout: config.upstream.timeout(),
    })
    .map_err(|error| ConfigError::Invalid {
        field: "upstream".to_owned(),
        message: error.to_string(),
    })
}
