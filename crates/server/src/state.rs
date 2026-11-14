//! Shared application state.

use std::sync::Arc;
use std::time::Duration;

use respondi_core::Upstream as UpstreamTrait;
use respondi_store::{RedbStore, Store};
use respondi_upstream_openai_chat::{Config as AdapterConfig, OpenAiChat};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::catalog::CatalogState;
use crate::config::{Config, ConfigError};
use crate::metrics::Metrics;

/// State shared by every request handler.
#[derive(Clone)]
pub struct AppState {
    upstream: Arc<dyn UpstreamTrait>,
    catalog: Arc<CatalogState>,
    client_api_key: Option<String>,
    max_body_bytes: usize,
    websocket_connection_limit: Duration,
    concurrency: Arc<Semaphore>,
    metrics: Arc<Metrics>,
    store: Option<Arc<dyn Store>>,
}

impl AppState {
    /// Build state from configuration.
    pub fn from_config(config: &Config) -> Result<Self, ConfigError> {
        Ok(Self {
            upstream: build_upstream(config)?,
            catalog: CatalogState::from_config(config)?,
            client_api_key: config.server.api_key.clone(),
            max_body_bytes: config.server.max_body_bytes,
            websocket_connection_limit: Duration::from_secs(
                config.server.websocket_connection_limit_secs,
            ),
            concurrency: Arc::new(Semaphore::new(config.server.max_concurrent_requests.max(1))),
            metrics: Arc::new(Metrics::default()),
            store: build_store(config)?,
        })
    }

    /// Build state around an already-constructed upstream, for tests.
    pub fn new(upstream: Arc<dyn UpstreamTrait>, client_api_key: Option<String>) -> Self {
        Self {
            upstream,
            catalog: CatalogState::disabled(),
            client_api_key,
            max_body_bytes: 16 * 1024 * 1024,
            websocket_connection_limit: Duration::from_secs(3600),
            concurrency: Arc::new(Semaphore::new(64)),
            metrics: Arc::new(Metrics::default()),
            store: None,
        }
    }

    /// Attach a response store, for tests.
    pub fn with_store(mut self, store: Arc<dyn Store>) -> Self {
        self.store = Some(store);
        self
    }

    /// Replace the concurrency limit, for tests.
    pub fn with_max_concurrent_requests(mut self, limit: usize) -> Self {
        self.concurrency = Arc::new(Semaphore::new(limit.max(1)));
        self
    }

    /// Replace the WebSocket connection lifetime, for tests. Zero disables it.
    pub fn with_websocket_connection_limit(mut self, limit: Duration) -> Self {
        self.websocket_connection_limit = limit;
        self
    }

    /// The configured upstream.
    pub fn upstream(&self) -> &Arc<dyn UpstreamTrait> {
        &self.upstream
    }

    /// The model catalog.
    pub fn catalog(&self) -> &Arc<CatalogState> {
        &self.catalog
    }

    /// The optional client key that requests must present.
    pub fn client_api_key(&self) -> Option<&str> {
        self.client_api_key.as_deref()
    }

    /// The largest accepted request body.
    pub fn max_body_bytes(&self) -> usize {
        self.max_body_bytes
    }

    /// The WebSocket connection lifetime. Zero means unlimited.
    pub fn websocket_connection_limit(&self) -> Duration {
        self.websocket_connection_limit
    }

    /// Reserve one concurrency slot, or `None` when the gateway is saturated.
    pub fn try_acquire(&self) -> Option<OwnedSemaphorePermit> {
        self.concurrency.clone().try_acquire_owned().ok()
    }

    /// The in-process metrics.
    pub fn metrics(&self) -> &Arc<Metrics> {
        &self.metrics
    }

    /// The configured response store, when persistence is enabled.
    pub fn store(&self) -> Option<&Arc<dyn Store>> {
        self.store.as_ref()
    }
}

fn build_store(config: &Config) -> Result<Option<Arc<dyn Store>>, ConfigError> {
    if !config.store.enabled() {
        return Ok(None);
    }
    let store = RedbStore::open(
        &config.store.path,
        config.store.retention,
        config.store.max_bytes,
    )
    .map_err(|error| ConfigError::Invalid {
        field: "store".to_owned(),
        message: error.to_string(),
    })?;
    Ok(Some(Arc::new(store)))
}

fn build_upstream(config: &Config) -> Result<Arc<dyn UpstreamTrait>, ConfigError> {
    let kind = config.upstream.kind.as_str();
    if kind == respondi_upstream_anthropic_messages::FORMAT {
        let client = respondi_upstream_anthropic_messages::AnthropicMessages::new(
            respondi_upstream_anthropic_messages::Config {
                base_url: config.upstream.base_url.clone(),
                api_key: config.upstream.api_key.clone(),
                default_model: config.upstream.default_model.clone(),
                version: config.upstream.anthropic_version.clone(),
                cache_control: config.upstream.anthropic_cache_control,
                timeout: config.upstream.timeout(),
                connect_timeout: config.upstream.connect_timeout(),
                retry_attempts: config.upstream.retry_attempts,
                retry_backoff: config.upstream.retry_backoff(),
                scripts_dir: config.upstream.scripts_dir.clone().into(),
                request_transforms: config.upstream.request_transforms.clone(),
            },
        )
        .map_err(|error| ConfigError::Invalid {
            field: "upstream".to_owned(),
            message: error.to_string(),
        })?;
        return Ok(Arc::new(client));
    }

    if kind == respondi_upstream_openai_responses::FORMAT {
        let client = respondi_upstream_openai_responses::OpenAiResponses::new(
            respondi_upstream_openai_responses::Config {
                base_url: config.upstream.base_url.clone(),
                api_key: config.upstream.api_key.clone(),
                default_model: config.upstream.default_model.clone(),
                timeout: config.upstream.timeout(),
                connect_timeout: config.upstream.connect_timeout(),
                retry_attempts: config.upstream.retry_attempts,
                retry_backoff: config.upstream.retry_backoff(),
                scripts_dir: config.upstream.scripts_dir.clone().into(),
                request_transforms: config.upstream.request_transforms.clone(),
            },
        )
        .map_err(|error| ConfigError::Invalid {
            field: "upstream".to_owned(),
            message: error.to_string(),
        })?;
        return Ok(Arc::new(client));
    }

    if kind == respondi_upstream_gemini_interactions::FORMAT {
        let client = respondi_upstream_gemini_interactions::GeminiInteractions::new(
            respondi_upstream_gemini_interactions::Config {
                base_url: config.upstream.base_url.clone(),
                api_key: config.upstream.api_key.clone(),
                default_model: config.upstream.default_model.clone(),
                timeout: config.upstream.timeout(),
                connect_timeout: config.upstream.connect_timeout(),
                retry_attempts: config.upstream.retry_attempts,
                retry_backoff: config.upstream.retry_backoff(),
                scripts_dir: config.upstream.scripts_dir.clone().into(),
                request_transforms: config.upstream.request_transforms.clone(),
            },
        )
        .map_err(|error| ConfigError::Invalid {
            field: "upstream".to_owned(),
            message: error.to_string(),
        })?;
        return Ok(Arc::new(client));
    }

    if kind != respondi_upstream_openai_chat::FORMAT {
        return Err(ConfigError::Invalid {
            field: "upstream.kind".to_owned(),
            message: format!(
                "unsupported upstream kind {kind:?}; expected {:?}, {:?}, {:?}, or {:?}",
                respondi_upstream_openai_chat::FORMAT,
                respondi_upstream_openai_responses::FORMAT,
                respondi_upstream_gemini_interactions::FORMAT,
                respondi_upstream_anthropic_messages::FORMAT
            ),
        });
    }

    let client = OpenAiChat::new(AdapterConfig {
        base_url: config.upstream.base_url.clone(),
        api_key: config.upstream.api_key.clone(),
        default_model: config.upstream.default_model.clone(),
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
    })?;
    Ok(Arc::new(client))
}
