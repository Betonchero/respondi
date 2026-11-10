//! Shared application state.

use std::sync::Arc;

use respondi_core::Upstream as UpstreamTrait;
use respondi_upstream_openai_chat::{Config as AdapterConfig, MaxTokensField, OpenAiChat};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::config::{Config, ConfigError};
use crate::metrics::Metrics;

/// State shared by every request handler.
#[derive(Clone)]
pub struct AppState {
    upstream: Arc<dyn UpstreamTrait>,
    client_api_key: Option<String>,
    max_body_bytes: usize,
    concurrency: Arc<Semaphore>,
    metrics: Arc<Metrics>,
}

impl AppState {
    /// Build state from configuration.
    pub fn from_config(config: &Config) -> Result<Self, ConfigError> {
        Ok(Self {
            upstream: Arc::new(build_upstream(config)?),
            client_api_key: config.server.api_key.clone(),
            max_body_bytes: config.server.max_body_bytes,
            concurrency: Arc::new(Semaphore::new(config.server.max_concurrent_requests.max(1))),
            metrics: Arc::new(Metrics::default()),
        })
    }

    /// Build state around an already-constructed upstream, for tests.
    pub fn new(upstream: Arc<dyn UpstreamTrait>, client_api_key: Option<String>) -> Self {
        Self {
            upstream,
            client_api_key,
            max_body_bytes: 16 * 1024 * 1024,
            concurrency: Arc::new(Semaphore::new(64)),
            metrics: Arc::new(Metrics::default()),
        }
    }

    /// Replace the concurrency limit, for tests.
    pub fn with_max_concurrent_requests(mut self, limit: usize) -> Self {
        self.concurrency = Arc::new(Semaphore::new(limit.max(1)));
        self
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

    /// Reserve one concurrency slot, or `None` when the gateway is saturated.
    pub fn try_acquire(&self) -> Option<OwnedSemaphorePermit> {
        self.concurrency.clone().try_acquire_owned().ok()
    }

    /// The in-process metrics.
    pub fn metrics(&self) -> &Arc<Metrics> {
        &self.metrics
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
        connect_timeout: config.upstream.connect_timeout(),
        retry_attempts: config.upstream.retry_attempts,
        retry_backoff: config.upstream.retry_backoff(),
        scripts_dir: config.upstream.scripts_dir.clone().into(),
        request_transforms: config.upstream.request_transforms.clone(),
    })
    .map_err(|error| ConfigError::Invalid {
        field: "upstream".to_owned(),
        message: error.to_string(),
    })
}
