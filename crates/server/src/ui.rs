//! Embedded operator dashboard and its admin API.
//!
//! The dashboard is read-only. It never stores request or response bodies,
//! headers, or secrets; the activity ring carries routing and usage metadata
//! only. Static assets are public, admin endpoints are protected by the same
//! `server.api_key` as the front door.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderName, HeaderValue, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use bytes::Bytes;
use futures_util::{StreamExt, stream};
use respondi_core::{
    HeaderInfo, HeaderSet, ResolvedTransform, Transform, TransformConfig, Transforms,
    Upstream as UpstreamTrait,
};
use respondi_store::RequestLogRecord;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::config::{Config, Upstream};
use crate::error::{ApiError, ApiErrorInfo};
use crate::routing::split_model;
use crate::state::AppState;

const LOG_CAPACITY: usize = 500;
const EVENT_BUFFER: usize = 256;
const DEFAULT_LIMIT: usize = 100;
const MAX_LIMIT: usize = 500;

const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; \
    img-src 'self' data:; font-src 'self'; connect-src 'self'; base-uri 'none'; \
    form-action 'none'; frame-ancestors 'none'";

include!(concat!(env!("OUT_DIR"), "/ui_assets.rs"));

/// A request's identifier, inserted by the request-context middleware.
#[derive(Clone, Debug)]
pub struct RequestId(pub String);

/// One request observed by the dashboard.
#[derive(Clone, Debug, Serialize)]
pub struct Activity {
    /// The gateway request id.
    pub id: String,
    /// When the request started, in Unix milliseconds.
    pub time: i64,
    /// The HTTP method, or `WS` for a WebSocket turn.
    pub method: String,
    /// The request path.
    pub path: String,
    /// The requested or served model.
    pub model: Option<String>,
    /// The upstream that served the request.
    pub upstream: Option<String>,
    /// The HTTP status, or `0` while the request is in flight.
    pub status: u16,
    /// Total duration in milliseconds, or time to first byte for a stream.
    pub duration_ms: u64,
    /// Time to first byte for a streamed response.
    pub ttfb_ms: Option<u64>,
    /// Whether the response was streamed.
    pub stream: bool,
    /// Whether the request reached a terminal state.
    pub finished: bool,
    /// Input tokens, when reported.
    pub input_tokens: Option<i64>,
    /// Output tokens, when reported.
    pub output_tokens: Option<i64>,
    /// Cached input tokens, when reported.
    pub cached_tokens: Option<i64>,
    /// Estimated cost in USD, when the catalog knew the price.
    pub cost_usd: Option<f64>,
    /// The error message, when the request failed.
    pub error: Option<String>,
    /// The OpenResponses response id, when one was minted.
    pub response_id: Option<String>,
}

impl Activity {
    /// Rebuild the list row for a persisted request.
    pub fn from_record(record: &RequestLogRecord) -> Self {
        Self {
            id: record.id.clone(),
            time: record.created_at,
            method: record.method.clone(),
            path: record.path.clone(),
            model: record.model.clone(),
            upstream: record.upstream.clone(),
            status: record.status,
            duration_ms: record.duration_ms,
            ttfb_ms: record.ttfb_ms,
            stream: record.stream,
            finished: true,
            input_tokens: record.input_tokens,
            output_tokens: record.output_tokens,
            cached_tokens: record.cached_tokens,
            cost_usd: record.cost_usd,
            error: record.error.clone(),
            response_id: record.response_id.clone(),
        }
    }
}

/// A partial update to an in-flight activity.
#[derive(Debug, Default)]
pub struct ActivityUpdate {
    /// The model that served the request.
    pub model: Option<String>,
    /// The upstream that served the request.
    pub upstream: Option<String>,
    /// Whether the response is streamed.
    pub stream: Option<bool>,
    /// The OpenResponses response id.
    pub response_id: Option<String>,
    /// Input tokens.
    pub input_tokens: Option<i64>,
    /// Output tokens.
    pub output_tokens: Option<i64>,
    /// Cached input tokens.
    pub cached_tokens: Option<i64>,
    /// Estimated cost in USD.
    pub cost_usd: Option<f64>,
    /// The failure message.
    pub error: Option<String>,
}

/// Counters accumulated since process start.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Totals {
    /// Completed requests.
    pub requests: u64,
    /// Requests that asked for a stream.
    pub streams: u64,
    /// Requests that failed.
    pub errors: u64,
    /// Input tokens across completed requests.
    pub input_tokens: i64,
    /// Output tokens across completed requests.
    pub output_tokens: i64,
    /// Cached input tokens across completed requests.
    pub cached_tokens: i64,
    /// Estimated cost across completed requests.
    pub cost_usd: f64,
    /// Sum of request durations.
    pub latency_ms_total: u64,
    /// Mean request duration in milliseconds.
    pub average_latency_ms: u64,
}

impl Totals {
    fn recompute(&mut self) {
        self.average_latency_ms = self
            .latency_ms_total
            .checked_div(self.requests)
            .unwrap_or(0);
    }
}

/// An event pushed to connected dashboards.
#[derive(Clone, Debug)]
pub enum UiEvent {
    /// One activity was created or updated.
    Activity(Activity),
    /// The totals changed.
    Totals(Totals),
}

impl UiEvent {
    fn name(&self) -> &'static str {
        match self {
            Self::Activity(_) => "activity",
            Self::Totals(_) => "totals",
        }
    }

    fn data(&self) -> String {
        match self {
            Self::Activity(activity) => serde_json::to_string(activity),
            Self::Totals(totals) => serde_json::to_string(totals),
        }
        .unwrap_or_else(|_| "{}".to_owned())
    }
}

/// Redacted configuration shown by the dashboard.
#[derive(Clone, Debug, Serialize)]
pub struct UiConfig {
    /// The gateway version.
    pub version: String,
    /// The bind address.
    pub bind: String,
    /// The default model, when configured.
    pub default_model: Option<String>,
    /// The largest accepted request body.
    pub max_body_bytes: usize,
    /// The concurrency limit.
    pub max_concurrent_requests: usize,
    /// The WebSocket connection lifetime in seconds.
    pub websocket_connection_limit_secs: u64,
    /// Whether a client API key is configured.
    pub api_key_configured: bool,
    /// Logging settings.
    pub logging: LoggingInfo,
    /// Catalog settings.
    pub catalog: CatalogInfo,
    /// Store settings.
    pub store: StoreInfo,
    /// Request log settings.
    pub request_log: RequestLogInfo,
    /// Configured upstreams.
    pub upstreams: Vec<UpstreamInfo>,
}

/// Logging settings.
#[derive(Clone, Debug, Serialize)]
pub struct LoggingInfo {
    /// The filter directive.
    pub level: String,
    /// `text` or `json`.
    pub format: String,
}

/// Catalog settings.
#[derive(Clone, Debug, Serialize)]
pub struct CatalogInfo {
    /// Whether `/v1/models` is enabled.
    pub enabled: bool,
    /// Refresh interval in seconds.
    pub refresh_secs: u64,
    /// The discovery path.
    pub upstream_path: String,
    /// Whether models.dev enrichment is on.
    pub models_dev_enabled: bool,
    /// The models.dev source.
    pub models_dev_source: String,
    /// The models.dev merge mode.
    pub models_dev_mode: String,
}

/// Store settings.
#[derive(Clone, Debug, Serialize)]
pub struct StoreInfo {
    /// Whether persistence is on.
    pub enabled: bool,
    /// The backend name.
    pub backend: String,
    /// The database path.
    pub path: String,
    /// Retention in seconds; zero means no expiry.
    pub retention_secs: u64,
    /// The on-disk budget.
    pub max_bytes: u64,
}

/// Request log settings.
#[derive(Clone, Debug, Serialize)]
pub struct RequestLogInfo {
    /// Whether request logging is on.
    pub enabled: bool,
    /// Whether request bodies are stored.
    pub request_body: bool,
    /// Whether response bodies are stored.
    pub response_body: bool,
    /// The database path.
    pub path: String,
    /// Retention in seconds; zero means no expiry.
    pub retention_secs: u64,
    /// The cleanup interval in seconds; zero disables the task.
    pub cleanup_interval_secs: u64,
    /// The on-disk budget.
    pub max_bytes: u64,
    /// The per-body cap; zero means no cap.
    pub max_body_bytes: u64,
}

/// One configured upstream.
#[derive(Clone, Debug, Serialize)]
pub struct UpstreamInfo {
    /// The routing prefix.
    pub name: String,
    /// The adapter kind.
    pub kind: String,
    /// The provider base URL.
    pub base_url: String,
    /// The provider-native default model.
    pub default_model: String,
    /// Whether a key is configured.
    pub api_key_configured: bool,
    /// The request timeout.
    pub timeout_secs: u64,
    /// The connection timeout.
    pub connect_timeout_secs: u64,
    /// The retry count.
    pub retry_attempts: u32,
    /// The retry backoff.
    pub retry_backoff_ms: u64,
    /// The Anthropic API version.
    pub anthropic_version: String,
    /// The Anthropic cache-control mode.
    pub anthropic_cache_control: String,
    /// The transform script directory.
    pub scripts_dir: String,
    /// Catalog include globs applied to this upstream.
    pub include: Vec<String>,
    /// Catalog exclude globs applied to this upstream.
    pub exclude: Vec<String>,
    /// Provider-level extra headers, with secret values redacted.
    pub headers: Vec<HeaderInfo>,
    /// Compiled request transforms, used to resolve per-model scripts.
    #[serde(skip)]
    transforms: Transforms,
    /// Compiled extra headers, used to resolve per-model headers.
    #[serde(skip)]
    header_set: HeaderSet,
}

/// One resolved request script attached to a catalog model.
#[derive(Clone, Debug, Serialize)]
pub struct ScriptInfo {
    /// The transform id.
    pub id: String,
    /// Where the script came from, such as `inline` or `file:path`.
    pub source: String,
    /// The jq program.
    pub script: String,
}

impl From<ResolvedTransform> for ScriptInfo {
    fn from(transform: ResolvedTransform) -> Self {
        Self {
            id: transform.id,
            source: transform.source,
            script: transform.script,
        }
    }
}

impl UiConfig {
    fn from_config(config: &Config) -> Self {
        let names: Vec<&str> = config.upstreams.keys().map(String::as_str).collect();
        let upstreams = config
            .upstreams
            .iter()
            .map(|(name, upstream)| {
                let default_model =
                    split_model(&config.server.default_model, names.iter().copied())
                        .filter(|qualified| qualified.name == *name)
                        .map(|qualified| qualified.model.to_owned())
                        .unwrap_or_default();
                let overrides = config.catalog.providers.get(name);
                let include = overrides
                    .and_then(|entry| entry.include.clone())
                    .unwrap_or_else(|| config.catalog.include.clone());
                let exclude = overrides
                    .and_then(|entry| entry.exclude.clone())
                    .unwrap_or_else(|| config.catalog.exclude.clone());
                let transforms = Transforms::compile(
                    &upstream.request_transforms,
                    std::path::Path::new(&upstream.scripts_dir),
                )
                .unwrap_or_default();
                let header_set =
                    HeaderSet::compile(&upstream.request_transforms).unwrap_or_default();
                upstream_info(
                    name,
                    upstream,
                    default_model,
                    include,
                    exclude,
                    transforms,
                    header_set,
                )
            })
            .collect();

        Self {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            bind: config.server.bind.clone(),
            default_model: (!config.server.default_model.is_empty())
                .then(|| config.server.default_model.clone()),
            max_body_bytes: config.server.max_body_bytes,
            max_concurrent_requests: config.server.max_concurrent_requests,
            websocket_connection_limit_secs: config.server.websocket_connection_limit_secs,
            api_key_configured: config.server.api_key.is_some(),
            logging: LoggingInfo {
                level: config.logging.level.clone(),
                format: config.logging.format.clone(),
            },
            catalog: CatalogInfo {
                enabled: config.catalog.enabled,
                refresh_secs: config.catalog.refresh_secs,
                upstream_path: config.catalog.upstream_path.clone(),
                models_dev_enabled: config.catalog.models_dev.enabled,
                models_dev_source: config.catalog.models_dev.source.clone(),
                models_dev_mode: config.catalog.models_dev.mode.clone(),
            },
            store: StoreInfo {
                enabled: config.store.enabled(),
                backend: config.store.backend.clone(),
                path: config.store.path.clone(),
                retention_secs: config.store.retention.as_secs(),
                max_bytes: config.store.max_bytes,
            },
            request_log: RequestLogInfo {
                enabled: config.request_log.enabled(),
                request_body: config.request_log.request_body,
                response_body: config.request_log.response_body,
                path: config.request_log.path.clone(),
                retention_secs: config.request_log.retention.as_secs(),
                cleanup_interval_secs: config.request_log.cleanup_interval.as_secs(),
                max_bytes: config.request_log.max_bytes,
                max_body_bytes: config.request_log.max_body_bytes,
            },
            upstreams,
        }
    }

    fn for_tests(
        upstreams: &std::collections::BTreeMap<String, Arc<dyn UpstreamTrait>>,
        default_model: Option<(String, String)>,
        api_key_configured: bool,
    ) -> Self {
        let infos = upstreams
            .iter()
            .map(|(name, upstream)| UpstreamInfo {
                name: name.clone(),
                kind: "test".to_owned(),
                base_url: String::new(),
                default_model: upstream.default_model().to_owned(),
                api_key_configured: false,
                timeout_secs: 120,
                connect_timeout_secs: 10,
                retry_attempts: 2,
                retry_backoff_ms: 250,
                anthropic_version: String::new(),
                anthropic_cache_control: "auto".to_owned(),
                scripts_dir: String::new(),
                include: Vec::new(),
                exclude: Vec::new(),
                headers: Vec::new(),
                transforms: Transforms::default(),
                header_set: HeaderSet::default(),
            })
            .collect();
        Self {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            bind: "127.0.0.1:0".to_owned(),
            default_model: default_model.map(|(upstream, model)| format!("{upstream}/{model}")),
            max_body_bytes: 16 * 1024 * 1024,
            max_concurrent_requests: 64,
            websocket_connection_limit_secs: 3600,
            api_key_configured,
            logging: LoggingInfo {
                level: "info".to_owned(),
                format: "text".to_owned(),
            },
            catalog: CatalogInfo {
                enabled: false,
                refresh_secs: 0,
                upstream_path: String::new(),
                models_dev_enabled: false,
                models_dev_source: String::new(),
                models_dev_mode: String::new(),
            },
            store: StoreInfo {
                enabled: false,
                backend: "off".to_owned(),
                path: String::new(),
                retention_secs: 0,
                max_bytes: 0,
            },
            request_log: RequestLogInfo {
                enabled: false,
                request_body: false,
                response_body: false,
                path: String::new(),
                retention_secs: 0,
                cleanup_interval_secs: 0,
                max_bytes: 0,
                max_body_bytes: 0,
            },
            upstreams: infos,
        }
    }
}

fn upstream_info(
    name: &str,
    upstream: &Upstream,
    default_model: String,
    include: Vec<String>,
    exclude: Vec<String>,
    transforms: Transforms,
    header_set: HeaderSet,
) -> UpstreamInfo {
    let headers = header_set.provider_info();
    UpstreamInfo {
        name: name.to_owned(),
        kind: upstream.kind.clone(),
        base_url: upstream.base_url.clone(),
        default_model,
        api_key_configured: upstream.api_key.is_some(),
        timeout_secs: upstream.timeout_secs,
        connect_timeout_secs: upstream.connect_timeout_secs,
        retry_attempts: upstream.retry_attempts,
        retry_backoff_ms: upstream.retry_backoff_ms,
        anthropic_version: upstream.anthropic_version.clone(),
        anthropic_cache_control: format!("{:?}", upstream.anthropic_cache_control).to_lowercase(),
        scripts_dir: upstream.scripts_dir.clone(),
        include,
        exclude,
        headers,
        transforms,
        header_set,
    }
}

/// The dashboard state shared by every handler.
pub struct UiState {
    started: Instant,
    started_unix: i64,
    config: UiConfig,
    log: Mutex<VecDeque<Activity>>,
    totals: Mutex<Totals>,
    events: broadcast::Sender<UiEvent>,
    next_id: AtomicU64,
}

impl UiState {
    /// Build dashboard state from configuration.
    pub fn from_config(config: &Config) -> Arc<Self> {
        Arc::new(Self::new(UiConfig::from_config(config)))
    }

    /// Build dashboard state for a test upstream map.
    pub fn for_tests(
        upstreams: &std::collections::BTreeMap<String, Arc<dyn UpstreamTrait>>,
        default_model: Option<(String, String)>,
        api_key_configured: bool,
    ) -> Arc<Self> {
        Arc::new(Self::new(UiConfig::for_tests(
            upstreams,
            default_model,
            api_key_configured,
        )))
    }

    fn new(config: UiConfig) -> Self {
        let (events, _) = broadcast::channel(EVENT_BUFFER);
        Self {
            started: Instant::now(),
            started_unix: now_unix(),
            config,
            log: Mutex::new(VecDeque::with_capacity(LOG_CAPACITY)),
            totals: Mutex::new(Totals::default()),
            events,
            next_id: AtomicU64::new(1),
        }
    }

    /// The redacted configuration.
    pub fn config(&self) -> &UiConfig {
        &self.config
    }

    /// The resolved request scripts for one upstream model, sorted by id.
    pub fn scripts_for(&self, upstream: &str, model: &str) -> Vec<ScriptInfo> {
        let Some(entry) = self
            .config
            .upstreams
            .iter()
            .find(|entry| entry.name == upstream)
        else {
            return Vec::new();
        };
        let mut scripts: Vec<ScriptInfo> = entry
            .transforms
            .effective(model)
            .into_iter()
            .map(ScriptInfo::from)
            .collect();
        scripts.sort_by(|left, right| left.id.cmp(&right.id));
        scripts
    }

    /// The effective extra headers for one upstream model, sorted by name.
    pub fn headers_for(&self, upstream: &str, model: &str) -> Vec<HeaderInfo> {
        self.config
            .upstreams
            .iter()
            .find(|entry| entry.name == upstream)
            .map(|entry| entry.header_set.info_for(model))
            .unwrap_or_default()
    }

    /// The process start time as Unix seconds.
    pub fn started_unix(&self) -> i64 {
        self.started_unix
    }

    /// The process uptime in seconds.
    pub fn uptime_secs(&self) -> u64 {
        self.started.elapsed().as_secs()
    }

    /// A new request id for a WebSocket turn.
    pub fn next_id(&self) -> String {
        let sequence = self.next_id.fetch_add(1, Ordering::Relaxed);
        format!("ui_{sequence:016x}")
    }

    /// Subscribe to live dashboard events.
    pub fn subscribe(&self) -> broadcast::Receiver<UiEvent> {
        self.events.subscribe()
    }

    /// Record the start of a request.
    pub fn begin(&self, id: &str, method: &str, path: &str) {
        let activity = Activity {
            id: id.to_owned(),
            time: now_millis(),
            method: method.to_owned(),
            path: path.to_owned(),
            model: None,
            upstream: None,
            status: 0,
            duration_ms: 0,
            ttfb_ms: None,
            stream: false,
            finished: false,
            input_tokens: None,
            output_tokens: None,
            cached_tokens: None,
            cost_usd: None,
            error: None,
            response_id: None,
        };
        let mut log = self.log.lock().expect("activity log");
        log.push_front(activity.clone());
        log.truncate(LOG_CAPACITY);
        drop(log);
        let _ = self.events.send(UiEvent::Activity(activity));
    }

    /// Attach routing, usage, or error metadata to a request.
    pub fn annotate(&self, id: &str, update: ActivityUpdate) {
        let mut log = self.log.lock().expect("activity log");
        let Some(activity) = log.iter_mut().find(|activity| activity.id == id) else {
            return;
        };
        if let Some(model) = update.model {
            activity.model = Some(model);
        }
        if let Some(upstream) = update.upstream {
            activity.upstream = Some(upstream);
        }
        if let Some(stream) = update.stream {
            activity.stream = stream;
        }
        if let Some(response_id) = update.response_id {
            activity.response_id = Some(response_id);
        }
        if let Some(tokens) = update.input_tokens {
            activity.input_tokens = Some(tokens);
        }
        if let Some(tokens) = update.output_tokens {
            activity.output_tokens = Some(tokens);
        }
        if let Some(tokens) = update.cached_tokens {
            activity.cached_tokens = Some(tokens);
        }
        if let Some(cost) = update.cost_usd {
            activity.cost_usd = Some(cost);
        }
        if let Some(error) = update.error {
            activity.error = Some(error);
        }
        let snapshot = activity.clone();
        drop(log);
        let _ = self.events.send(UiEvent::Activity(snapshot));
    }

    /// Mark a request complete and fold it into the totals.
    pub fn finish(&self, id: &str, status: u16, elapsed: Duration) {
        let mut totals_guard = self.totals.lock().expect("totals");
        let mut log = self.log.lock().expect("activity log");
        let Some(activity) = log.iter_mut().find(|activity| activity.id == id) else {
            return;
        };
        if activity.finished {
            return;
        }

        activity.status = status;
        activity.duration_ms = elapsed.as_millis() as u64;
        if activity.stream {
            activity.ttfb_ms = Some(activity.duration_ms);
        }
        activity.finished = true;
        if status >= 400 && activity.error.is_none() {
            activity.error = Some(status_label(status));
        }

        totals_guard.requests += 1;
        totals_guard.latency_ms_total += activity.duration_ms;
        if activity.stream {
            totals_guard.streams += 1;
        }
        if activity.status >= 400 || activity.error.is_some() {
            totals_guard.errors += 1;
        }
        totals_guard.input_tokens += activity.input_tokens.unwrap_or(0);
        totals_guard.output_tokens += activity.output_tokens.unwrap_or(0);
        totals_guard.cached_tokens += activity.cached_tokens.unwrap_or(0);
        totals_guard.cost_usd += activity.cost_usd.unwrap_or(0.0);
        totals_guard.recompute();

        let activity = activity.clone();
        let totals = totals_guard.clone();
        drop(log);
        drop(totals_guard);
        let _ = self.events.send(UiEvent::Activity(activity));
        let _ = self.events.send(UiEvent::Totals(totals));
    }

    /// Settle a streamed request once its terminal event arrives.
    pub fn settle_stream(&self, id: &str, update: ActivityUpdate) {
        let mut totals_guard = self.totals.lock().expect("totals");
        let mut log = self.log.lock().expect("activity log");
        let Some(activity) = log.iter_mut().find(|activity| activity.id == id) else {
            return;
        };

        let mut added_input = 0;
        let mut added_output = 0;
        let mut added_cached = 0;
        let mut added_cost = 0.0;
        let mut added_error = false;

        if let Some(tokens) = update.input_tokens {
            added_input = tokens - activity.input_tokens.unwrap_or(0);
            activity.input_tokens = Some(tokens);
        }
        if let Some(tokens) = update.output_tokens {
            added_output = tokens - activity.output_tokens.unwrap_or(0);
            activity.output_tokens = Some(tokens);
        }
        if let Some(tokens) = update.cached_tokens {
            added_cached = tokens - activity.cached_tokens.unwrap_or(0);
            activity.cached_tokens = Some(tokens);
        }
        if let Some(cost) = update.cost_usd {
            added_cost = cost - activity.cost_usd.unwrap_or(0.0);
            activity.cost_usd = Some(cost);
        }
        if let Some(response_id) = update.response_id {
            activity.response_id = Some(response_id);
        }
        if let Some(error) = update.error {
            if activity.error.is_none() {
                added_error = true;
            }
            activity.error = Some(error);
        }

        totals_guard.input_tokens += added_input;
        totals_guard.output_tokens += added_output;
        totals_guard.cached_tokens += added_cached;
        totals_guard.cost_usd += added_cost;
        if added_error {
            totals_guard.errors += 1;
        }

        let activity = activity.clone();
        let totals = totals_guard.clone();
        drop(log);
        drop(totals_guard);
        let _ = self.events.send(UiEvent::Activity(activity));
        let _ = self.events.send(UiEvent::Totals(totals));
    }

    /// The current totals.
    pub fn totals(&self) -> Totals {
        self.totals.lock().expect("totals").clone()
    }

    /// The most recent activities.
    pub fn recent(&self, limit: usize) -> Vec<Activity> {
        self.log
            .lock()
            .expect("activity log")
            .iter()
            .take(limit)
            .cloned()
            .collect()
    }

    /// Find one activity by request id.
    pub fn activity(&self, id: &str) -> Option<Activity> {
        self.log
            .lock()
            .expect("activity log")
            .iter()
            .find(|activity| activity.id == id)
            .cloned()
    }

    /// Filter the activity log.
    pub fn list(&self, query: &RequestQuery) -> Vec<Activity> {
        let activities: Vec<Activity> = self
            .log
            .lock()
            .expect("activity log")
            .iter()
            .cloned()
            .collect();
        filter_activities(activities, query)
    }

    /// Merge persisted records into the live ring and filter the result.
    ///
    /// A live ring entry wins over a persisted copy of the same id, so an
    /// in-flight request keeps its current status.
    pub fn merged(&self, query: &RequestQuery, mut persisted: Vec<Activity>) -> Vec<Activity> {
        let log = self.log.lock().expect("activity log");
        for activity in log.iter().cloned() {
            match persisted.iter_mut().find(|entry| entry.id == activity.id) {
                Some(entry) => *entry = activity,
                None => persisted.push(activity),
            }
        }
        drop(log);
        filter_activities(persisted, query)
    }

    fn provider_views(&self, catalog: &crate::catalog::CatalogState) -> Vec<Value> {
        let snapshot = catalog.snapshot();
        let log = self.log.lock().expect("activity log");
        self.config
            .upstreams
            .iter()
            .map(|upstream| {
                let prefix = format!("{}/", upstream.name);
                let models = snapshot
                    .data
                    .iter()
                    .filter(|model| model.id.starts_with(&prefix))
                    .count();
                let last = log
                    .iter()
                    .find(|activity| activity.upstream.as_deref() == Some(upstream.name.as_str()))
                    .map(|activity| {
                        json!({
                            "time": activity.time,
                            "status": activity.status,
                            "error": activity.error.is_some(),
                        })
                    });
                json!({
                    "name": upstream.name,
                    "kind": upstream.kind,
                    "base_url": upstream.base_url,
                    "default_model": upstream.default_model,
                    "api_key_configured": upstream.api_key_configured,
                    "models": models,
                    "catalog_enabled": catalog.enabled(),
                    "last_call": last,
                })
            })
            .collect()
    }

    fn store_view(&self) -> Value {
        let store = &self.config.store;
        let bytes = store
            .enabled
            .then(|| std::fs::metadata(&store.path).ok().map(|meta| meta.len()))
            .flatten();
        json!({
            "enabled": store.enabled,
            "backend": store.backend,
            "path": store.path,
            "retention_secs": store.retention_secs,
            "max_bytes": store.max_bytes,
            "bytes": bytes,
        })
    }

    fn overview(&self, catalog: &crate::catalog::CatalogState) -> Value {
        json!({
            "version": self.config.version,
            "started_at": self.started_unix,
            "uptime_secs": self.uptime_secs(),
            "bind": self.config.bind,
            "default_model": self.config.default_model,
            "api_key_configured": self.config.api_key_configured,
            "catalog_enabled": catalog.enabled(),
            "store": self.store_view(),
            "upstreams": self.provider_views(catalog),
            "totals": self.totals(),
            "recent": self.recent(20),
        })
    }
}

fn filter_activities(mut activities: Vec<Activity>, query: &RequestQuery) -> Vec<Activity> {
    let limit = query.limit.unwrap_or(DEFAULT_LIMIT).min(MAX_LIMIT);
    let needle = query.q.as_deref().map(str::to_lowercase);
    let status = query.status.as_deref();

    activities.sort_by_key(|activity| std::cmp::Reverse(activity.time));
    activities
        .into_iter()
        .filter(|activity| {
            if let Some(upstream) = &query.upstream
                && activity.upstream.as_deref() != Some(upstream.as_str())
            {
                return false;
            }
            if let Some(stream) = query.stream
                && activity.stream != stream
            {
                return false;
            }
            match status {
                Some("error") => {
                    if activity.status < 400 && activity.error.is_none() {
                        return false;
                    }
                }
                Some("ok") => {
                    if !activity.finished || activity.status >= 400 || activity.error.is_some() {
                        return false;
                    }
                }
                Some("pending") if activity.finished => {
                    return false;
                }
                _ => {}
            }
            if let Some(needle) = &needle {
                let haystack = [
                    activity.id.as_str(),
                    activity.path.as_str(),
                    activity.model.as_deref().unwrap_or_default(),
                    activity.upstream.as_deref().unwrap_or_default(),
                    activity.response_id.as_deref().unwrap_or_default(),
                    activity.error.as_deref().unwrap_or_default(),
                ]
                .join(" ")
                .to_lowercase();
                if !haystack.contains(needle) {
                    return false;
                }
            }
            true
        })
        .take(limit)
        .collect()
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn status_label(status: u16) -> String {
    StatusCode::from_u16(status)
        .ok()
        .and_then(|status| status.canonical_reason())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("HTTP {status}"))
}

/// The dashboard router, mounted at `/ui`.
pub fn router(state: AppState) -> Router<AppState> {
    let api = Router::new()
        .route("/ui/api/overview", get(overview))
        .route("/ui/api/providers", get(providers))
        .route("/ui/api/requests", get(list_requests))
        .route("/ui/api/requests/{id}", get(request_detail))
        .route("/ui/api/requests/{id}/preview", post(preview_request))
        .route("/ui/api/models", get(list_models))
        .route("/ui/api/config", get(config))
        .route("/ui/api/events", get(events))
        .fallback(api_not_found)
        .method_not_allowed_fallback(api_not_found)
        .layer(middleware::from_fn_with_state(state, require_admin));

    Router::new()
        .route("/ui", get(index))
        .route("/ui/", get(index))
        .route("/ui/assets/{*path}", get(asset))
        .merge(api)
        .route("/ui/{*path}", get(ui_fallback))
}

async fn require_admin(
    State(state): State<AppState>,
    request: axum::http::Request<Body>,
    next: Next,
) -> Result<Response, ApiError> {
    if let Some(expected) = state.client_api_key() {
        let provided = request
            .headers()
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok());
        let expected = format!("Bearer {expected}");
        if provided != Some(expected.as_str()) {
            return Err(ApiError::unauthorized());
        }
    }
    Ok(next.run(request).await)
}

async fn index() -> Response {
    serve("index.html", Cache::NoCache)
}

async fn asset(Path(path): Path<String>) -> Response {
    serve(&format!("assets/{path}"), Cache::Immutable)
}

async fn ui_fallback(uri: Uri) -> Response {
    let path = uri
        .path()
        .strip_prefix("/ui")
        .unwrap_or(uri.path())
        .trim_start_matches('/');
    if path.starts_with("api/") || path == "api" {
        return api_not_found().await;
    }
    if path.contains('.') {
        return not_found();
    }
    index().await
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cache {
    NoCache,
    Immutable,
}

impl Cache {
    fn value(self) -> &'static str {
        match self {
            Self::NoCache => "no-cache",
            Self::Immutable => "public, max-age=31536000, immutable",
        }
    }
}

fn serve(path: &str, cache: Cache) -> Response {
    let Some(asset) = ASSETS.iter().find(|asset| asset.path == path) else {
        return not_found();
    };
    let mut response = Response::new(Body::from(Bytes::from_static(asset.bytes)));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(asset.content_type),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache.value()),
    );
    headers.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    if cache == Cache::NoCache {
        headers.insert(
            HeaderName::from_static("content-security-policy"),
            HeaderValue::from_static(CSP),
        );
        headers.insert(
            HeaderName::from_static("referrer-policy"),
            HeaderValue::from_static("no-referrer"),
        );
        headers.insert(
            HeaderName::from_static("x-frame-options"),
            HeaderValue::from_static("DENY"),
        );
    }
    response
}

fn not_found() -> Response {
    (StatusCode::NOT_FOUND, "not found").into_response()
}

async fn api_not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(json!({
            "error": {
                "code": "not_found",
                "message": "no such dashboard endpoint",
            }
        })),
    )
        .into_response()
}

async fn overview(State(state): State<AppState>) -> Json<Value> {
    Json(state.ui().overview(state.catalog()))
}

async fn providers(State(state): State<AppState>) -> Json<Value> {
    Json(json!({ "providers": state.ui().provider_views(state.catalog()) }))
}

/// Query parameters for the activity list.
#[derive(Debug, Default, Deserialize)]
pub struct RequestQuery {
    /// Maximum rows to return.
    pub limit: Option<usize>,
    /// Filter by upstream name.
    pub upstream: Option<String>,
    /// Filter by `ok`, `error`, or `pending`.
    pub status: Option<String>,
    /// Filter by streamed responses.
    pub stream: Option<bool>,
    /// Case-insensitive search over ids, models, upstreams, and errors.
    pub q: Option<String>,
}

async fn list_requests(
    State(state): State<AppState>,
    Query(query): Query<RequestQuery>,
) -> Json<Value> {
    let persisted = match state.request_log() {
        Some(log) => log
            .list(MAX_LIMIT)
            .await
            .map(|records| records.iter().map(Activity::from_record).collect())
            .unwrap_or_default(),
        None => Vec::new(),
    };
    Json(json!({ "requests": state.ui().merged(&query, persisted) }))
}

async fn request_detail(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    let activity = state.ui().activity(&id);
    let record = match state.request_log() {
        Some(log) => log.get(&id).await.ok().flatten(),
        None => None,
    };

    let activity = match (activity, &record) {
        (Some(activity), _) => activity,
        (None, Some(record)) => Activity::from_record(record),
        (None, None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({
                    "error": {
                        "code": "not_found",
                        "message": "no such request",
                    }
                })),
            )
                .into_response();
        }
    };

    let log = record.as_ref().map(request_log_payload);
    Json(json!({ "request": activity, "log": log })).into_response()
}

fn request_log_payload(record: &RequestLogRecord) -> Value {
    json!({
        "request_body": record.request_body,
        "response_body": record.response_body,
        "upstream_request": record.upstream_request,
        "upstream_request_before": record.upstream_request_before,
        "headers": record.headers,
        "transforms": record.transforms,
    })
}

/// The transforms a preview should run.
#[derive(Debug, Default, Deserialize)]
struct PreviewRequest {
    /// Transform ids to apply, in stored order. Absent means every transform.
    #[serde(default)]
    transforms: Option<Vec<String>>,
}

async fn preview_request(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(preview): Json<PreviewRequest>,
) -> Response {
    let Some(log) = state.request_log() else {
        return api_not_found().await;
    };
    let Some(record) = log.get(&id).await.ok().flatten() else {
        return api_not_found().await;
    };
    let Some(before) = record.upstream_request_before else {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({
                "error": {
                    "code": "not_captured",
                    "message": "the native request body was not captured",
                }
            })),
        )
            .into_response();
    };

    let selected = preview.transforms;
    let transforms: Vec<Transform> = record
        .transforms
        .iter()
        .filter(|transform| {
            selected
                .as_ref()
                .is_none_or(|ids| ids.iter().any(|id| id == &transform.id))
        })
        .map(|transform| Transform {
            id: transform.id.clone(),
            script: Some(transform.script.clone()),
            path: None,
        })
        .collect();

    let config = TransformConfig {
        request_transforms: transforms,
        ..TransformConfig::default()
    };
    let compiled = match Transforms::compile(&config, std::path::Path::new("")) {
        Ok(compiled) => compiled,
        Err(error) => {
            return Json(json!({ "body": before, "error": error.to_string() })).into_response();
        }
    };

    match compiled.apply(record.model.as_deref().unwrap_or_default(), before.clone()) {
        Ok(body) => Json(json!({ "body": body })).into_response(),
        Err(error) => Json(json!({ "body": before, "error": error.to_string() })).into_response(),
    }
}

async fn list_models(State(state): State<AppState>) -> Json<Value> {
    let snapshot = state.catalog().snapshot();
    let ui = state.ui();
    let names: Vec<&str> = ui
        .config()
        .upstreams
        .iter()
        .map(|upstream| upstream.name.as_str())
        .collect();
    let mut catalog = serde_json::to_value(snapshot.as_ref()).unwrap_or(Value::Null);
    if let Some(data) = catalog.get_mut("data").and_then(Value::as_array_mut) {
        for entry in data {
            let id = entry
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let Some(qualified) = split_model(&id, names.iter().copied()) else {
                continue;
            };
            entry["scripts"] =
                serde_json::to_value(ui.scripts_for(&qualified.name, qualified.model))
                    .unwrap_or_else(|_| Value::Array(Vec::new()));
            entry["headers"] =
                serde_json::to_value(ui.headers_for(&qualified.name, qualified.model))
                    .unwrap_or_else(|_| Value::Array(Vec::new()));
        }
    }
    Json(json!({
        "catalog": catalog,
    }))
}

async fn config(State(state): State<AppState>) -> Json<UiConfig> {
    Json(state.ui().config().clone())
}

async fn events(State(state): State<AppState>) -> impl IntoResponse {
    let initial = UiEvent::Totals(state.ui().totals());
    let first = stream::once(async move { Ok::<_, Infallible>(sse_event(&initial)) });
    let receiver = state.ui().subscribe();
    let live = stream::unfold(receiver, |mut receiver| async move {
        loop {
            match receiver.recv().await {
                Ok(event) => return Some((Ok::<_, Infallible>(sse_event(&event)), receiver)),
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    });

    Sse::new(first.chain(live)).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("keepalive"),
    )
}

fn sse_event(event: &UiEvent) -> Event {
    Event::default().event(event.name()).data(event.data())
}

/// Report an activity error through the middleware without reading the body.
pub fn error_message(info: Option<&ApiErrorInfo>) -> Option<String> {
    info.map(|info| {
        if info.code.is_empty() {
            info.message.clone()
        } else {
            format!("{}: {}", info.code, info.message)
        }
    })
}

/// Record the result of a non-streaming request.
pub fn record_response(ui: &UiState, id: &str, response: &respondi_protocol::ResponseResource) {
    let usage = response.usage.as_ref();
    ui.annotate(
        id,
        ActivityUpdate {
            response_id: Some(response.id.clone()),
            input_tokens: usage.map(|usage| usage.input_tokens),
            output_tokens: usage.map(|usage| usage.output_tokens),
            cached_tokens: usage.map(|usage| usage.input_tokens_details.cached_tokens),
            cost_usd: usage.and_then(|usage| usage.cost_usd),
            error: response
                .error
                .as_ref()
                .map(|error| format!("{}: {}", error.code, error.message)),
            ..ActivityUpdate::default()
        },
    );
}

/// Record the terminal event of a streamed response.
pub fn record_terminal(ui: &UiState, id: &str, event: &respondi_protocol::StreamingEvent) {
    let response = match event {
        respondi_protocol::StreamingEvent::ResponseCompleted { response, .. }
        | respondi_protocol::StreamingEvent::ResponseIncomplete { response, .. }
        | respondi_protocol::StreamingEvent::ResponseFailed { response, .. } => response,
        _ => return,
    };
    let usage = response.usage.as_ref();
    ui.settle_stream(
        id,
        ActivityUpdate {
            response_id: Some(response.id.clone()),
            input_tokens: usage.map(|usage| usage.input_tokens),
            output_tokens: usage.map(|usage| usage.output_tokens),
            cached_tokens: usage.map(|usage| usage.input_tokens_details.cached_tokens),
            cost_usd: usage.and_then(|usage| usage.cost_usd),
            error: response
                .error
                .as_ref()
                .map(|error| format!("{}: {}", error.code, error.message)),
            ..ActivityUpdate::default()
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> Arc<UiState> {
        Arc::new(UiState::new(UiConfig::for_tests(
            &std::collections::BTreeMap::new(),
            None,
            false,
        )))
    }

    #[test]
    fn activity_moves_from_pending_to_finished() {
        let state = state();
        state.begin("req_1", "POST", "/v1/responses");
        state.annotate(
            "req_1",
            ActivityUpdate {
                model: Some("openai/gpt-test".to_owned()),
                upstream: Some("openai".to_owned()),
                stream: Some(true),
                ..ActivityUpdate::default()
            },
        );
        state.finish("req_1", 200, Duration::from_millis(120));

        let activity = state.activity("req_1").expect("activity");
        assert!(activity.finished);
        assert_eq!(activity.status, 200);
        assert_eq!(activity.model.as_deref(), Some("openai/gpt-test"));
        assert_eq!(activity.ttfb_ms, Some(120));
        let totals = state.totals();
        assert_eq!(totals.requests, 1);
        assert_eq!(totals.streams, 1);
    }

    #[test]
    fn stream_settlement_adds_usage_once() {
        let state = state();
        state.begin("req_2", "POST", "/v1/responses");
        state.annotate(
            "req_2",
            ActivityUpdate {
                stream: Some(true),
                ..ActivityUpdate::default()
            },
        );
        state.finish("req_2", 200, Duration::from_millis(30));
        state.settle_stream(
            "req_2",
            ActivityUpdate {
                input_tokens: Some(10),
                output_tokens: Some(20),
                cost_usd: Some(0.5),
                ..ActivityUpdate::default()
            },
        );
        state.settle_stream(
            "req_2",
            ActivityUpdate {
                input_tokens: Some(10),
                output_tokens: Some(20),
                cost_usd: Some(0.5),
                ..ActivityUpdate::default()
            },
        );

        let totals = state.totals();
        assert_eq!(totals.input_tokens, 10);
        assert_eq!(totals.output_tokens, 20);
        assert_eq!(totals.cost_usd, 0.5);
    }

    #[test]
    fn filters_apply_to_the_log() {
        let state = state();
        state.begin("a", "POST", "/v1/responses");
        state.annotate(
            "a",
            ActivityUpdate {
                upstream: Some("openai".to_owned()),
                model: Some("openai/gpt".to_owned()),
                ..ActivityUpdate::default()
            },
        );
        state.finish("a", 200, Duration::from_millis(10));
        state.begin("b", "POST", "/v1/responses");
        state.annotate(
            "b",
            ActivityUpdate {
                upstream: Some("claude".to_owned()),
                model: Some("claude/sonnet".to_owned()),
                ..ActivityUpdate::default()
            },
        );
        state.finish("b", 500, Duration::from_millis(10));

        let openai = state.list(&RequestQuery {
            upstream: Some("openai".to_owned()),
            ..RequestQuery::default()
        });
        assert_eq!(openai.len(), 1);
        assert_eq!(openai[0].id, "a");

        let errors = state.list(&RequestQuery {
            status: Some("error".to_owned()),
            ..RequestQuery::default()
        });
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].id, "b");

        let search = state.list(&RequestQuery {
            q: Some("sonnet".to_owned()),
            ..RequestQuery::default()
        });
        assert_eq!(search.len(), 1);
    }

    #[test]
    fn non_loopback_bind_is_not_checked_here() {
        // The bind rule lives in Config::validate; this test keeps the UI state
        // constructor independent of it.
        let state = state();
        assert_eq!(state.config().store.backend, "off");
    }

    #[test]
    fn models_expose_effective_scripts_and_catalog_filters() {
        use std::collections::BTreeMap;

        use respondi_core::{ModelTransforms, Transform, TransformConfig};

        fn inline(id: &str, script: &str) -> Transform {
            Transform {
                id: id.to_owned(),
                script: Some(script.to_owned()),
                path: None,
            }
        }

        let mut config = Config::default();
        let upstream = Upstream {
            request_transforms: TransformConfig {
                headers: BTreeMap::from([("X-Provider".to_owned(), "provider".to_owned())]),
                request_transforms: vec![inline("z", "."), inline("a", ".")],
                models: BTreeMap::from([(
                    "deepseek-flash".to_owned(),
                    ModelTransforms {
                        headers: BTreeMap::from([
                            ("x-provider".to_owned(), "model".to_owned()),
                            ("X-Model".to_owned(), "m".to_owned()),
                        ]),
                        request_transforms: vec![inline("a", ".x = 1"), inline("m", ".")],
                    },
                )]),
            },
            ..Upstream::default()
        };
        config.upstreams.insert("openai".to_owned(), upstream);
        config.catalog.include = vec!["gpt-*".to_owned()];
        config.catalog.exclude = vec!["*-embedding".to_owned()];
        config.catalog.providers.insert(
            "openai".to_owned(),
            crate::config::CatalogProviderConfig {
                include: Some(vec!["o*".to_owned()]),
                ..crate::config::CatalogProviderConfig::default()
            },
        );

        let state = UiState::from_config(&config);
        let info = &state.config().upstreams[0];
        assert_eq!(info.include, ["o*"]);
        assert_eq!(info.exclude, ["*-embedding"]);

        let scripts = state.scripts_for("openai", "deepseek-flash");
        let ids: Vec<&str> = scripts.iter().map(|script| script.id.as_str()).collect();
        assert_eq!(ids, ["a", "m", "z"]);
        assert_eq!(scripts[0].script, ".x = 1");
        assert_eq!(state.scripts_for("openai", "other").len(), 2);
        assert!(state.scripts_for("missing", "other").is_empty());

        let headers = state.headers_for("openai", "deepseek-flash");
        assert_eq!(headers.len(), 2);
        assert_eq!(headers[0].name, "X-Model");
        assert_eq!(headers[1].name, "x-provider");
        assert_eq!(headers[1].value.as_deref(), Some("model"));
        assert_eq!(headers[1].scope, "model");
        let other = state.headers_for("openai", "other");
        assert_eq!(other.len(), 1);
        assert_eq!(other[0].value.as_deref(), Some("provider"));
        assert!(state.headers_for("missing", "other").is_empty());
    }
}
