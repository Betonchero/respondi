//! Shared application state.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use respondi_core::{ReasoningFormat, Upstream as UpstreamTrait};
use respondi_store::{RedbRequestLog, RedbStore, RequestLog, Store};
use respondi_upstream_openai_chat::{Config as AdapterConfig, OpenAiChat};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tracing::warn;

use crate::catalog::CatalogState;
use crate::config::{Config, ConfigError, Upstream};
use crate::error::ApiError;
use crate::media::MediaLimits;
use crate::metrics::Metrics;
use crate::routing::{Resolved, split_model};
use crate::ui::UiState;

/// State shared by every request handler.
#[derive(Clone)]
pub struct AppState {
    upstreams: Arc<BTreeMap<String, Arc<dyn UpstreamTrait>>>,
    default_upstream: Option<String>,
    default_model: Option<(String, String)>,
    catalog: Arc<CatalogState>,
    client_api_key: Option<String>,
    max_body_bytes: usize,
    websocket_connection_limit: Duration,
    media_limits: MediaLimits,
    concurrency: Arc<Semaphore>,
    metrics: Arc<Metrics>,
    store: Option<Arc<dyn Store>>,
    request_log: Option<Arc<dyn RequestLog>>,
    log_request_body: bool,
    log_response_body: bool,
    ui: Arc<UiState>,
}

impl AppState {
    /// Build state from configuration.
    pub fn from_config(config: &Config) -> Result<Self, ConfigError> {
        config.validate()?;

        let mut upstreams = BTreeMap::new();
        for (name, settings) in &config.upstreams {
            upstreams.insert(name.clone(), build_upstream(name, settings, config)?);
        }

        let default_model = (!config.server.default_model.is_empty())
            .then(|| {
                split_model(
                    &config.server.default_model,
                    config.upstreams.keys().map(String::as_str),
                )
                .map(|qualified| (qualified.name, qualified.model.to_owned()))
            })
            .flatten();
        let default_upstream = default_model
            .as_ref()
            .map(|(name, _)| name.clone())
            .or_else(|| {
                (upstreams.len() == 1)
                    .then(|| upstreams.keys().next().cloned())
                    .flatten()
            });

        Ok(Self {
            upstreams: Arc::new(upstreams),
            default_upstream,
            default_model,
            catalog: CatalogState::from_config(config)?,
            client_api_key: config.server.api_key.clone(),
            max_body_bytes: config.server.max_body_bytes,
            websocket_connection_limit: Duration::from_secs(
                config.server.websocket_connection_limit_secs,
            ),
            media_limits: MediaLimits {
                max_parts: config.server.max_media_parts,
                store_max_inline_bytes: config.server.store_max_inline_media_bytes,
            },
            concurrency: Arc::new(Semaphore::new(config.server.max_concurrent_requests.max(1))),
            metrics: Arc::new(Metrics::default()),
            store: build_store(config)?,
            request_log: build_request_log(config)?,
            log_request_body: config.request_log.enabled && config.request_log.request_body,
            log_response_body: config.request_log.enabled && config.request_log.response_body,
            ui: UiState::from_config(config),
        })
    }

    /// Build state around an already-constructed upstream, for tests.
    pub fn new(upstream: Arc<dyn UpstreamTrait>, client_api_key: Option<String>) -> Self {
        let name = "default".to_owned();
        let model = upstream.default_model().to_owned();
        let default_model = (!model.is_empty()).then(|| (name.clone(), model));
        let upstreams = BTreeMap::from([(name, upstream)]);
        Self::with_upstreams(upstreams, default_model, client_api_key)
    }

    /// Build state around a map of upstreams, for tests.
    pub fn with_upstreams(
        upstreams: BTreeMap<String, Arc<dyn UpstreamTrait>>,
        default_model: Option<(String, String)>,
        client_api_key: Option<String>,
    ) -> Self {
        let default_upstream = default_model
            .as_ref()
            .map(|(name, _)| name.clone())
            .or_else(|| {
                (upstreams.len() == 1)
                    .then(|| upstreams.keys().next().cloned())
                    .flatten()
            });
        let ui = UiState::for_tests(&upstreams, default_model.clone(), client_api_key.is_some());

        Self {
            upstreams: Arc::new(upstreams),
            default_upstream,
            default_model,
            catalog: CatalogState::disabled(),
            client_api_key,
            max_body_bytes: 16 * 1024 * 1024,
            websocket_connection_limit: Duration::from_secs(3600),
            media_limits: MediaLimits {
                max_parts: 16,
                store_max_inline_bytes: 4096,
            },
            concurrency: Arc::new(Semaphore::new(64)),
            metrics: Arc::new(Metrics::default()),
            store: None,
            request_log: None,
            log_request_body: false,
            log_response_body: false,
            ui,
        }
    }

    /// Attach a response store, for tests.
    pub fn with_store(mut self, store: Arc<dyn Store>) -> Self {
        self.store = Some(store);
        self
    }

    /// Attach a request log, for tests.
    pub fn with_request_log(
        mut self,
        log: Arc<dyn RequestLog>,
        request_body: bool,
        response_body: bool,
    ) -> Self {
        self.request_log = Some(log);
        self.log_request_body = request_body;
        self.log_response_body = response_body;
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

    /// Resolve a requested model and an optional parent route.
    ///
    /// A prefixed model always wins. Without a prefix, a continuation stays on
    /// the parent's upstream; otherwise the configured default upstream is
    /// used.
    pub(crate) fn resolve(
        &self,
        requested: Option<&str>,
        parent: Option<(&str, &str)>,
    ) -> Result<Resolved, ApiError> {
        if let Some(model) = requested {
            if let Some(qualified) = split_model(model, self.upstreams.keys().map(String::as_str)) {
                return self.resolved(&qualified.name, qualified.model);
            }
            if let Some((name, _)) = parent
                && self.upstreams.contains_key(name)
            {
                return self.resolved(name, model);
            }
            let Some(name) = self.default_upstream.as_deref() else {
                return Err(ApiError::invalid(
                    Some("model"),
                    "model must name a configured upstream when the gateway has no default upstream",
                ));
            };
            return self.resolved(name, model);
        }

        if let Some((name, model)) = parent {
            if self.upstreams.contains_key(name) {
                return self.resolved(name, model);
            }
            if let Some(default) = self.default_upstream.as_deref() {
                return self.resolved(default, model);
            }
        }

        if let Some((name, model)) = &self.default_model {
            return self.resolved(name, model);
        }

        if let Some(name) = self.default_upstream.as_deref() {
            let model = self
                .upstreams
                .get(name)
                .map(|upstream| upstream.default_model())
                .unwrap_or_default();
            if !model.is_empty() {
                return self.resolved(name, model);
            }
        }

        Err(ApiError::invalid(
            Some("model"),
            "model is required when no server.default_model is configured",
        ))
    }

    fn resolved(&self, name: &str, model: &str) -> Result<Resolved, ApiError> {
        let Some(upstream) = self.upstreams.get(name) else {
            return Err(ApiError::invalid(
                Some("model"),
                format!("there is no configured upstream named {name:?}"),
            ));
        };
        Ok(Resolved {
            name: name.to_owned(),
            model: model.to_owned(),
            qualified_model: format!("{name}/{model}"),
            upstream: Arc::clone(upstream),
            upstream_count: self.upstreams.len(),
        })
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

    /// The media constraints applied to each request.
    pub(crate) fn media_limits(&self) -> MediaLimits {
        self.media_limits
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

    /// The configured request log, when body logging is enabled.
    pub fn request_log(&self) -> Option<&Arc<dyn RequestLog>> {
        self.request_log.as_ref()
    }

    /// Whether the request log stores client and provider-native request bodies.
    pub fn logs_request_body(&self) -> bool {
        self.log_request_body
    }

    /// Whether the request log stores terminal response bodies.
    pub fn logs_response_body(&self) -> bool {
        self.log_response_body
    }

    /// Spawn the periodic request-log cleanup task.
    ///
    /// A zero interval disables the task; startup pruning already happened when
    /// the log was opened.
    pub fn start_request_log_cleanup(&self, interval: Duration) {
        let Some(log) = self.request_log.clone() else {
            return;
        };
        if interval.is_zero() {
            return;
        }
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            ticker.tick().await;
            loop {
                ticker.tick().await;
                if let Err(error) = log.prune().await {
                    warn!(error = %error, "failed to prune the request log");
                }
            }
        });
    }

    /// The embedded dashboard state.
    pub fn ui(&self) -> &Arc<UiState> {
        &self.ui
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

fn build_request_log(config: &Config) -> Result<Option<Arc<dyn RequestLog>>, ConfigError> {
    if !config.request_log.enabled() {
        return Ok(None);
    }
    let log = RedbRequestLog::open(
        &config.request_log.path,
        config.request_log.retention,
        config.request_log.max_bytes,
        config.request_log.max_body_bytes,
    )
    .map_err(|error| ConfigError::Invalid {
        field: "request_log".to_owned(),
        message: error.to_string(),
    })?;
    Ok(Some(Arc::new(log)))
}

fn fixed_reasoning_format(configured: Option<&str>, default: &str) -> String {
    match configured {
        // A fixed-dialect adapter has no detection to infer: its own dialect
        // is the default. A real override replaces it verbatim.
        None | Some("infer") => default.to_owned(),
        Some(value) => value.to_owned(),
    }
}

fn build_upstream(
    name: &str,
    settings: &Upstream,
    config: &Config,
) -> Result<Arc<dyn UpstreamTrait>, ConfigError> {
    let default_model = split_model(
        &config.server.default_model,
        config.upstreams.keys().map(String::as_str),
    )
    .filter(|qualified| qualified.name == name)
    .map(|qualified| qualified.model.to_owned())
    .unwrap_or_default();
    let field = format!("upstreams.{name}");
    let kind = settings.kind.as_str();

    if kind == respondi_upstream_anthropic_messages::FORMAT {
        let client = respondi_upstream_anthropic_messages::AnthropicMessages::new(
            respondi_upstream_anthropic_messages::Config {
                base_url: settings.base_url.clone(),
                api_key: settings.api_key.clone(),
                default_model,
                reasoning_format: fixed_reasoning_format(
                    settings.reasoning_format.as_deref(),
                    respondi_upstream_anthropic_messages::REASONING_FORMAT,
                ),
                version: settings.anthropic_version.clone(),
                cache_control: settings.anthropic_cache_control,
                timeout: settings.timeout(),
                connect_timeout: settings.connect_timeout(),
                retry_attempts: settings.retry_attempts,
                retry_backoff: settings.retry_backoff(),
                scripts_dir: settings.scripts_dir.clone().into(),
                request_transforms: settings.request_transforms.clone(),
            },
        )
        .map_err(|error| ConfigError::Invalid {
            field,
            message: error.to_string(),
        })?;
        return Ok(Arc::new(client));
    }

    if kind == respondi_upstream_openai_responses::FORMAT {
        let client = respondi_upstream_openai_responses::OpenAiResponses::new(
            respondi_upstream_openai_responses::Config {
                base_url: settings.base_url.clone(),
                api_key: settings.api_key.clone(),
                default_model,
                reasoning_format: ReasoningFormat::from_config(
                    settings.reasoning_format.as_deref(),
                ),
                reasoning_model_check: settings.reasoning_model_check,
                timeout: settings.timeout(),
                connect_timeout: settings.connect_timeout(),
                retry_attempts: settings.retry_attempts,
                retry_backoff: settings.retry_backoff(),
                scripts_dir: settings.scripts_dir.clone().into(),
                request_transforms: settings.request_transforms.clone(),
            },
        )
        .map_err(|error| ConfigError::Invalid {
            field,
            message: error.to_string(),
        })?;
        return Ok(Arc::new(client));
    }

    if kind == respondi_upstream_gemini_interactions::FORMAT {
        let client = respondi_upstream_gemini_interactions::GeminiInteractions::new(
            respondi_upstream_gemini_interactions::Config {
                base_url: settings.base_url.clone(),
                api_key: settings.api_key.clone(),
                default_model,
                reasoning_format: fixed_reasoning_format(
                    settings.reasoning_format.as_deref(),
                    respondi_upstream_gemini_interactions::REASONING_FORMAT,
                ),
                timeout: settings.timeout(),
                connect_timeout: settings.connect_timeout(),
                retry_attempts: settings.retry_attempts,
                retry_backoff: settings.retry_backoff(),
                scripts_dir: settings.scripts_dir.clone().into(),
                request_transforms: settings.request_transforms.clone(),
            },
        )
        .map_err(|error| ConfigError::Invalid {
            field,
            message: error.to_string(),
        })?;
        return Ok(Arc::new(client));
    }

    if kind != respondi_upstream_openai_chat::FORMAT {
        return Err(ConfigError::Invalid {
            field: format!("{field}.kind"),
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
        base_url: settings.base_url.clone(),
        api_key: settings.api_key.clone(),
        default_model,
        timeout: settings.timeout(),
        connect_timeout: settings.connect_timeout(),
        retry_attempts: settings.retry_attempts,
        retry_backoff: settings.retry_backoff(),
        scripts_dir: settings.scripts_dir.clone().into(),
        request_transforms: settings.request_transforms.clone(),
    })
    .map_err(|error| ConfigError::Invalid {
        field,
        message: error.to_string(),
    })?;
    Ok(Arc::new(client))
}
