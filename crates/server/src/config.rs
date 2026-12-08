//! Configuration: TOML file plus environment overrides.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use respondi_core::{HeaderSet, StaticModel, Transform, TransformConfig};
use respondi_upstream_anthropic_messages::{ANTHROPIC_VERSION, CacheControl};
use serde::Deserialize;

/// The full gateway configuration.
///
/// Unknown fields are ignored so newer configuration can be read by older
/// binaries, and vice versa.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Config {
    /// HTTP server settings.
    #[serde(default)]
    pub server: Server,
    /// Named upstream providers, keyed by the prefix clients use in model ids.
    #[serde(default)]
    pub upstreams: BTreeMap<String, Upstream>,
    /// Logging settings.
    #[serde(default)]
    pub logging: Logging,
    /// Optional model catalog exposed at `GET /v1/models`.
    #[serde(default)]
    pub catalog: CatalogConfig,
    /// Optional persistence for `previous_response_id` continuation.
    #[serde(default)]
    pub store: StoreConfig,
    /// Opt-in persistence for request and response bodies.
    #[serde(default)]
    pub request_log: RequestLogConfig,
}

/// HTTP server settings.
#[derive(Debug, Clone, Deserialize)]
pub struct Server {
    /// Address to bind, such as `127.0.0.1:8080`.
    #[serde(default = "default_bind")]
    pub bind: String,
    /// Optional client key. When set, clients must send it as a bearer token.
    #[serde(default)]
    pub api_key: Option<String>,
    /// The model used when a request omits one, as `<upstream>/<model>`.
    #[serde(default)]
    pub default_model: String,
    /// The largest accepted request body, in bytes.
    #[serde(default = "default_max_body_bytes")]
    pub max_body_bytes: usize,
    /// The largest number of responses handled at once.
    #[serde(default = "default_max_concurrent_requests")]
    pub max_concurrent_requests: usize,
    /// The WebSocket connection lifetime, in seconds. `0` disables the limit.
    #[serde(default = "default_websocket_connection_limit_secs")]
    pub websocket_connection_limit_secs: u64,
    /// The most inline or linked media parts one request may carry. `0`
    /// disables the limit.
    #[serde(default = "default_max_media_parts")]
    pub max_media_parts: usize,
    /// The largest decoded inline media payload `store: true` may persist, in
    /// bytes. Larger inline payloads need a URL or `store: false`.
    #[serde(default = "default_store_max_inline_media_bytes")]
    pub store_max_inline_media_bytes: u64,
}

impl Default for Server {
    fn default() -> Self {
        Self {
            bind: default_bind(),
            api_key: None,
            default_model: String::new(),
            max_body_bytes: default_max_body_bytes(),
            max_concurrent_requests: default_max_concurrent_requests(),
            websocket_connection_limit_secs: default_websocket_connection_limit_secs(),
            max_media_parts: default_max_media_parts(),
            store_max_inline_media_bytes: default_store_max_inline_media_bytes(),
        }
    }
}

fn default_bind() -> String {
    "127.0.0.1:8080".to_owned()
}

fn default_max_body_bytes() -> usize {
    16 * 1024 * 1024
}

fn default_max_concurrent_requests() -> usize {
    64
}

fn default_websocket_connection_limit_secs() -> u64 {
    3600
}

fn default_max_media_parts() -> usize {
    16
}

fn default_store_max_inline_media_bytes() -> u64 {
    4096
}

fn is_loopback_bind(bind: &str) -> bool {
    if let Ok(address) = bind.parse::<std::net::SocketAddr>() {
        return address.ip().is_loopback();
    }
    let host = bind.rsplit_once(':').map(|(host, _)| host).unwrap_or(bind);
    matches!(host, "localhost" | "[::1]")
}

/// Upstream provider settings.
#[derive(Debug, Clone, Deserialize)]
pub struct Upstream {
    /// The adapter to use: `openai-chat`, `openai-responses`,
    /// `gemini-interactions`, or `anthropic-messages`.
    #[serde(default = "default_kind")]
    pub kind: String,
    /// The provider's API base URL.
    #[serde(default = "default_base_url")]
    pub base_url: String,
    /// The provider API key, or `env:NAME`.
    #[serde(default)]
    pub api_key: Option<String>,
    /// How this upstream labels and replays encrypted reasoning.
    ///
    /// Unset replays raw reasoning only for the Responses adapter. `infer`
    /// keeps the OpenRouter-style per-item dialect; any other value is a fixed
    /// dialect. Anthropic and Gemini default to their built-in dialect and
    /// treat `infer` as that default.
    #[serde(default, rename = "reasoning-format", alias = "reasoning_format")]
    pub reasoning_format: Option<String>,
    /// Whether Responses encrypted replay also requires the minting model.
    ///
    /// Defaults to `true`, because OpenAI binds a blob to the model that
    /// produced it. An operator whose provider accepts a signature across
    /// models can opt out.
    #[serde(
        default = "default_reasoning_model_check",
        rename = "reasoning-model-check",
        alias = "reasoning_model_check"
    )]
    pub reasoning_model_check: bool,
    /// The total upstream request timeout, in seconds.
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    /// The connection-establishment timeout, in seconds.
    #[serde(default = "default_connect_timeout_secs")]
    pub connect_timeout_secs: u64,
    /// How many times to retry a transient upstream failure.
    #[serde(default = "default_retry_attempts")]
    pub retry_attempts: u32,
    /// The base delay between retries, in milliseconds.
    #[serde(default = "default_retry_backoff_ms")]
    pub retry_backoff_ms: u64,
    /// Directory used to resolve relative transform paths.
    #[serde(default)]
    pub scripts_dir: String,
    /// The `anthropic-version` header for the Anthropic Messages adapter.
    ///
    /// The version pins the API contract, not the features. `2026-10-21` and
    /// later removed the sampling parameters, so the adapter stops sending
    /// `temperature` and `top_p` when one of those is configured.
    #[serde(default = "default_anthropic_version")]
    pub anthropic_version: String,
    /// Automatic prompt caching for the Anthropic Messages adapter.
    ///
    /// Anthropic caches only when asked. `auto` sends one top-level
    /// `cache_control` marker, which pays off across the turns of a
    /// conversation; `off` sends none.
    #[serde(default)]
    pub anthropic_cache_control: CacheControl,
    /// Request transforms and extra headers, including per-model overrides.
    #[serde(flatten, default)]
    pub request_transforms: TransformConfig,
}

impl Default for Upstream {
    fn default() -> Self {
        Self {
            kind: default_kind(),
            base_url: default_base_url(),
            api_key: None,
            reasoning_format: None,
            reasoning_model_check: default_reasoning_model_check(),
            timeout_secs: default_timeout_secs(),
            connect_timeout_secs: default_connect_timeout_secs(),
            retry_attempts: default_retry_attempts(),
            retry_backoff_ms: default_retry_backoff_ms(),
            scripts_dir: String::new(),
            anthropic_version: default_anthropic_version(),
            anthropic_cache_control: CacheControl::default(),
            request_transforms: TransformConfig::default(),
        }
    }
}

impl Upstream {
    /// The configured timeout.
    pub fn timeout(&self) -> Duration {
        Duration::from_secs(self.timeout_secs)
    }

    /// The configured connection timeout.
    pub fn connect_timeout(&self) -> Duration {
        Duration::from_secs(self.connect_timeout_secs)
    }

    /// The configured retry backoff.
    pub fn retry_backoff(&self) -> Duration {
        Duration::from_millis(self.retry_backoff_ms)
    }
}

fn default_kind() -> String {
    "openai-chat".to_owned()
}

fn default_anthropic_version() -> String {
    ANTHROPIC_VERSION.to_owned()
}

fn default_base_url() -> String {
    "https://api.openai.com/v1".to_owned()
}

fn default_timeout_secs() -> u64 {
    120
}

fn default_connect_timeout_secs() -> u64 {
    10
}

fn default_retry_attempts() -> u32 {
    2
}

fn default_retry_backoff_ms() -> u64 {
    250
}

fn default_reasoning_model_check() -> bool {
    true
}

/// Model catalog settings for the optional `GET /v1/models` extension.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct CatalogConfig {
    /// Whether to expose the catalog endpoint.
    pub enabled: bool,
    /// How often to rebuild the catalog, in seconds. `0` disables refresh.
    pub refresh_secs: u64,
    /// The upstream model-list timeout, in seconds.
    pub fetch_timeout_secs: u64,
    /// Path appended to each `upstreams.*.base_url` for discovery. Empty
    /// disables it.
    pub upstream_path: String,
    /// Model ids to include, as glob patterns. Empty includes all.
    pub include: Vec<String>,
    /// Model ids to exclude, as glob patterns.
    pub exclude: Vec<String>,
    /// Directory for cached source payloads. Empty disables the disk cache.
    pub cache_dir: String,
    /// Directory for catalog jq scripts. Falls back to each upstream's
    /// `scripts_dir`.
    pub scripts_dir: String,
    /// The fallback `owned_by` when the upstream does not provide one.
    pub owned_by: String,
    /// Manually configured models, which override discovered values.
    pub static_models: Vec<StaticModel>,
    /// jq transforms applied to the raw upstream response before normalization.
    pub transforms: Vec<Transform>,
    /// Optional models.dev enrichment.
    pub models_dev: ModelsDevConfig,
    /// Per-upstream overrides, keyed by the configured upstream name.
    pub providers: BTreeMap<String, CatalogProviderConfig>,
}

impl Default for CatalogConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            refresh_secs: 3600,
            fetch_timeout_secs: 10,
            upstream_path: "/models".to_owned(),
            include: Vec::new(),
            exclude: Vec::new(),
            cache_dir: String::new(),
            scripts_dir: String::new(),
            owned_by: "respondi".to_owned(),
            static_models: Vec::new(),
            transforms: Vec::new(),
            models_dev: ModelsDevConfig::default(),
            providers: BTreeMap::new(),
        }
    }
}

/// Per-upstream catalog overrides.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct CatalogProviderConfig {
    /// Whether this upstream contributes models to the catalog.
    pub enabled: Option<bool>,
    /// Model ids to include, overriding `catalog.include` when set.
    pub include: Option<Vec<String>>,
    /// Model ids to exclude, overriding `catalog.exclude` when set.
    pub exclude: Option<Vec<String>>,
    /// Manually configured models, replacing `catalog.static_models` when set.
    pub static_models: Option<Vec<StaticModel>>,
    /// jq transforms, replacing `catalog.transforms` when set.
    pub transforms: Option<Vec<Transform>>,
    /// models.dev overrides for this upstream.
    pub models_dev: CatalogProviderModelsDev,
}

/// Per-upstream models.dev overrides.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct CatalogProviderModelsDev {
    /// Whether models.dev enrichment applies to this upstream.
    pub enabled: Option<bool>,
    /// The models.dev provider block used for this upstream.
    pub provider: Option<String>,
    /// `fill` or `override`, overriding `catalog.models_dev.mode` when set.
    pub mode: Option<String>,
}

/// Optional models.dev enrichment for the model catalog.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ModelsDevConfig {
    /// Whether to use models.dev at all.
    pub enabled: bool,
    /// `models`, `catalog`, or `api`.
    pub source: String,
    /// The models.dev provider block used for scoped lookups.
    pub provider: Option<String>,
    /// An override for the models.dev URL.
    pub url: Option<String>,
    /// A local payload to read instead of fetching.
    pub path: Option<String>,
    /// How often to refresh models.dev, in seconds.
    pub refresh_secs: u64,
    /// `fill` to keep discovered values, or `override` to prefer models.dev.
    pub mode: String,
    /// respondi model id to models.dev id mappings.
    pub aliases: BTreeMap<String, String>,
}

impl Default for ModelsDevConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            source: "catalog".to_owned(),
            provider: None,
            url: None,
            path: None,
            refresh_secs: 86_400,
            mode: "fill".to_owned(),
            aliases: BTreeMap::new(),
        }
    }
}

/// Persistence for turns referenced by `previous_response_id`.
#[derive(Debug, Clone, Deserialize)]
pub struct StoreConfig {
    /// `off` or `redb`.
    #[serde(default = "default_store_backend")]
    pub backend: String,
    /// The database file.
    #[serde(default = "default_store_path")]
    pub path: String,
    /// How long a turn stays resolvable. `0s` means no expiry.
    #[serde(default = "default_store_retention", with = "humantime_serde")]
    pub retention: Duration,
    /// The total on-disk budget for stored turns.
    #[serde(default = "default_store_max_bytes")]
    pub max_bytes: u64,
}

impl Default for StoreConfig {
    fn default() -> Self {
        Self {
            backend: default_store_backend(),
            path: default_store_path(),
            retention: default_store_retention(),
            max_bytes: default_store_max_bytes(),
        }
    }
}

impl StoreConfig {
    /// Whether a store backend is configured.
    pub fn enabled(&self) -> bool {
        self.backend == "redb"
    }

    fn validate(&self) -> Result<(), ConfigError> {
        if self.backend != "off" && self.backend != "redb" {
            return Err(ConfigError::Invalid {
                field: "store.backend".to_owned(),
                message: format!(
                    "unsupported backend {:?}; expected \"off\" or \"redb\"",
                    self.backend
                ),
            });
        }
        if self.enabled() && self.path.trim().is_empty() {
            return Err(ConfigError::Invalid {
                field: "store.path".to_owned(),
                message: "a path is required when the store backend is redb".to_owned(),
            });
        }
        if !self.retention.is_zero() && self.retention.as_secs() == 0 {
            return Err(ConfigError::Invalid {
                field: "store.retention".to_owned(),
                message: "retention must be zero or at least one second".to_owned(),
            });
        }
        if self.enabled() && self.max_bytes == 0 {
            return Err(ConfigError::Invalid {
                field: "store.max_bytes".to_owned(),
                message: "max_bytes must be greater than zero".to_owned(),
            });
        }
        Ok(())
    }
}

fn default_store_backend() -> String {
    "off".to_owned()
}

fn default_store_path() -> String {
    "respondi.db".to_owned()
}

fn default_store_retention() -> Duration {
    Duration::from_secs(7 * 24 * 60 * 60)
}

fn default_store_max_bytes() -> u64 {
    256 * 1024 * 1024
}

/// Opt-in persistence for inspectable request and response bodies.
#[derive(Debug, Clone, Deserialize)]
pub struct RequestLogConfig {
    /// Whether to persist exchanges at all. Off by default.
    #[serde(default)]
    pub enabled: bool,
    /// Whether to persist the client request and the provider-native body.
    #[serde(default)]
    pub request_body: bool,
    /// Whether to persist the terminal response body.
    #[serde(default)]
    pub response_body: bool,
    /// The database file.
    #[serde(default = "default_request_log_path")]
    pub path: String,
    /// How long a record stays inspectable. `0s` means no expiry.
    #[serde(default = "default_request_log_retention", with = "humantime_serde")]
    pub retention: Duration,
    /// How often expired records are pruned. `0s` disables the background task.
    #[serde(
        default = "default_request_log_cleanup_interval",
        with = "humantime_serde"
    )]
    pub cleanup_interval: Duration,
    /// The total on-disk budget for the request log.
    #[serde(default = "default_request_log_max_bytes")]
    pub max_bytes: u64,
    /// The largest captured body, in bytes. `0` disables the cap.
    #[serde(default = "default_request_log_max_body_bytes")]
    pub max_body_bytes: u64,
}

impl Default for RequestLogConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            request_body: false,
            response_body: false,
            path: default_request_log_path(),
            retention: default_request_log_retention(),
            cleanup_interval: default_request_log_cleanup_interval(),
            max_bytes: default_request_log_max_bytes(),
            max_body_bytes: default_request_log_max_body_bytes(),
        }
    }
}

impl RequestLogConfig {
    /// Whether the request log is enabled.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    fn validate(&self) -> Result<(), ConfigError> {
        if self.enabled && self.path.trim().is_empty() {
            return Err(ConfigError::Invalid {
                field: "request_log.path".to_owned(),
                message: "a path is required when the request log is enabled".to_owned(),
            });
        }
        if !self.retention.is_zero() && self.retention.as_secs() == 0 {
            return Err(ConfigError::Invalid {
                field: "request_log.retention".to_owned(),
                message: "retention must be zero or at least one second".to_owned(),
            });
        }
        if !self.cleanup_interval.is_zero() && self.cleanup_interval.as_secs() == 0 {
            return Err(ConfigError::Invalid {
                field: "request_log.cleanup_interval".to_owned(),
                message: "cleanup_interval must be zero or at least one second".to_owned(),
            });
        }
        if self.enabled && self.max_bytes == 0 {
            return Err(ConfigError::Invalid {
                field: "request_log.max_bytes".to_owned(),
                message: "max_bytes must be greater than zero".to_owned(),
            });
        }
        Ok(())
    }
}

fn default_request_log_path() -> String {
    "respondi-requests.db".to_owned()
}

fn default_request_log_retention() -> Duration {
    Duration::from_secs(7 * 24 * 60 * 60)
}

fn default_request_log_cleanup_interval() -> Duration {
    Duration::from_secs(10 * 60)
}

fn default_request_log_max_bytes() -> u64 {
    256 * 1024 * 1024
}

fn default_request_log_max_body_bytes() -> u64 {
    1024 * 1024
}

/// Logging settings.
#[derive(Debug, Clone, Deserialize)]
pub struct Logging {
    /// Filter directive, as `RUST_LOG` takes it.
    #[serde(default = "default_level")]
    pub level: String,
    /// `text` or `json`.
    #[serde(default = "default_format")]
    pub format: String,
}

impl Default for Logging {
    fn default() -> Self {
        Self {
            level: default_level(),
            format: default_format(),
        }
    }
}

fn default_level() -> String {
    "info".to_owned()
}

fn default_format() -> String {
    "text".to_owned()
}

/// Why a configuration could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// The file could not be read.
    #[error("could not read config file {path}: {source}")]
    Read {
        /// The path that failed.
        path: String,
        /// The underlying I/O error.
        source: std::io::Error,
    },
    /// The file was not valid TOML for this schema.
    #[error("could not parse config file {path}: {source}")]
    Parse {
        /// The path that failed.
        path: String,
        /// The underlying TOML error.
        source: toml::de::Error,
    },
    /// A secret referenced an environment variable that is not set.
    #[error("environment variable {name} referenced by a secret is not set")]
    Secret {
        /// The variable name.
        name: String,
    },
    /// A configured value is not valid.
    #[error("invalid configuration for {field}: {message}")]
    Invalid {
        /// The offending field.
        field: String,
        /// A human-readable explanation.
        message: String,
    },
}

/// Load configuration from `path`, or defaults when it is `None`.
///
/// `RESPONDI_BIND` overrides `server.bind`; `RESPONDI_API_KEY` overrides
/// `server.api_key`; `RESPONDI_DEFAULT_MODEL` overrides `server.default_model`;
/// `RESPONDI_SCRIPTS_DIR` overrides every upstream's `scripts_dir`;
/// `RESPONDI_CATALOG_CACHE_DIR` overrides `catalog.cache_dir`;
/// `RESPONDI_STORE_BACKEND`, `RESPONDI_STORE_PATH`, `RESPONDI_STORE_RETENTION`,
/// and `RESPONDI_STORE_MAX_BYTES` override the `[store]` block;
/// `RESPONDI_REQUEST_LOG_ENABLED`, `RESPONDI_REQUEST_LOG_REQUEST_BODY`,
/// `RESPONDI_REQUEST_LOG_RESPONSE_BODY`, `RESPONDI_REQUEST_LOG_PATH`,
/// `RESPONDI_REQUEST_LOG_RETENTION`, `RESPONDI_REQUEST_LOG_CLEANUP_INTERVAL`,
/// `RESPONDI_REQUEST_LOG_MAX_BYTES`, and `RESPONDI_REQUEST_LOG_MAX_BODY_BYTES`
/// override the `[request_log]` block; `RUST_LOG` overrides `logging.level`.
/// Secrets written as `env:NAME` are read from the environment.
pub fn load(path: Option<&Path>) -> Result<Config, ConfigError> {
    let mut config = match path {
        Some(path) => {
            let text = std::fs::read_to_string(path).map_err(|source| ConfigError::Read {
                path: path.display().to_string(),
                source,
            })?;
            toml::from_str(&text).map_err(|source| ConfigError::Parse {
                path: path.display().to_string(),
                source,
            })?
        }
        None => Config::default(),
    };

    if let Ok(bind) = std::env::var("RESPONDI_BIND")
        && !bind.is_empty()
    {
        config.server.bind = bind;
    }
    if let Ok(api_key) = std::env::var("RESPONDI_API_KEY")
        && !api_key.is_empty()
    {
        config.server.api_key = Some(api_key);
    }
    if let Ok(default_model) = std::env::var("RESPONDI_DEFAULT_MODEL")
        && !default_model.is_empty()
    {
        config.server.default_model = default_model;
    }
    if let Ok(dir) = std::env::var("RESPONDI_SCRIPTS_DIR")
        && !dir.is_empty()
    {
        for upstream in config.upstreams.values_mut() {
            upstream.scripts_dir = dir.clone();
        }
    }
    if let Ok(dir) = std::env::var("RESPONDI_CATALOG_CACHE_DIR")
        && !dir.is_empty()
    {
        config.catalog.cache_dir = dir;
    }
    if let Ok(level) = std::env::var("RUST_LOG")
        && !level.is_empty()
    {
        config.logging.level = level;
    }
    if let Ok(backend) = std::env::var("RESPONDI_STORE_BACKEND")
        && !backend.is_empty()
    {
        config.store.backend = backend;
    }
    if let Ok(path) = std::env::var("RESPONDI_STORE_PATH")
        && !path.is_empty()
    {
        config.store.path = path;
    }
    if let Ok(retention) = std::env::var("RESPONDI_STORE_RETENTION")
        && !retention.is_empty()
    {
        config.store.retention =
            humantime::parse_duration(&retention).map_err(|error| ConfigError::Invalid {
                field: "store.retention".to_owned(),
                message: error.to_string(),
            })?;
    }
    if let Ok(max_bytes) = std::env::var("RESPONDI_STORE_MAX_BYTES")
        && !max_bytes.is_empty()
    {
        config.store.max_bytes =
            max_bytes
                .parse::<u64>()
                .map_err(|error| ConfigError::Invalid {
                    field: "store.max_bytes".to_owned(),
                    message: error.to_string(),
                })?;
    }
    if let Some(value) = env_nonempty("RESPONDI_REQUEST_LOG_ENABLED") {
        config.request_log.enabled = parse_bool("request_log.enabled", &value)?;
    }
    if let Some(value) = env_nonempty("RESPONDI_REQUEST_LOG_REQUEST_BODY") {
        config.request_log.request_body = parse_bool("request_log.request_body", &value)?;
    }
    if let Some(value) = env_nonempty("RESPONDI_REQUEST_LOG_RESPONSE_BODY") {
        config.request_log.response_body = parse_bool("request_log.response_body", &value)?;
    }
    if let Some(value) = env_nonempty("RESPONDI_REQUEST_LOG_PATH") {
        config.request_log.path = value;
    }
    if let Some(value) = env_nonempty("RESPONDI_REQUEST_LOG_RETENTION") {
        config.request_log.retention = parse_duration("request_log.retention", &value)?;
    }
    if let Some(value) = env_nonempty("RESPONDI_REQUEST_LOG_CLEANUP_INTERVAL") {
        config.request_log.cleanup_interval =
            parse_duration("request_log.cleanup_interval", &value)?;
    }
    if let Some(value) = env_nonempty("RESPONDI_REQUEST_LOG_MAX_BYTES") {
        config.request_log.max_bytes = parse_u64("request_log.max_bytes", &value)?;
    }
    if let Some(value) = env_nonempty("RESPONDI_REQUEST_LOG_MAX_BODY_BYTES") {
        config.request_log.max_body_bytes = parse_u64("request_log.max_body_bytes", &value)?;
    }

    config.validate()?;
    config.resolve_secrets()?;

    Ok(config)
}

fn env_nonempty(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn parse_bool(field: &str, value: &str) -> Result<bool, ConfigError> {
    value.parse::<bool>().map_err(|error| ConfigError::Invalid {
        field: field.to_owned(),
        message: error.to_string(),
    })
}

fn parse_u64(field: &str, value: &str) -> Result<u64, ConfigError> {
    value.parse::<u64>().map_err(|error| ConfigError::Invalid {
        field: field.to_owned(),
        message: error.to_string(),
    })
}

fn parse_duration(field: &str, value: &str) -> Result<Duration, ConfigError> {
    humantime::parse_duration(value).map_err(|error| ConfigError::Invalid {
        field: field.to_owned(),
        message: error.to_string(),
    })
}

impl Config {
    /// Validate names, the default model reference, and the store settings.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.upstreams.is_empty() {
            return Err(ConfigError::Invalid {
                field: "upstreams".to_owned(),
                message: "at least one upstream is required".to_owned(),
            });
        }
        for name in self.upstreams.keys() {
            if name.is_empty() {
                return Err(ConfigError::Invalid {
                    field: "upstreams".to_owned(),
                    message: "upstream names may not be empty".to_owned(),
                });
            }
            if name.contains('/') || name.chars().any(char::is_whitespace) {
                return Err(ConfigError::Invalid {
                    field: format!("upstreams.{name}"),
                    message: "upstream names may not contain '/' or whitespace".to_owned(),
                });
            }
            if name == "." || name == ".." {
                return Err(ConfigError::Invalid {
                    field: format!("upstreams.{name}"),
                    message: "upstream names may not be '.' or '..'".to_owned(),
                });
            }
            if let Some(format) = &self.upstreams[name].reasoning_format {
                let field = format!("upstreams.{name}.reasoning-format");
                if format.trim().is_empty() {
                    return Err(ConfigError::Invalid {
                        field,
                        message: "reasoning-format may not be empty".to_owned(),
                    });
                }
                if format.chars().count() > 64 {
                    return Err(ConfigError::Invalid {
                        field,
                        message: "reasoning-format may be at most 64 characters".to_owned(),
                    });
                }
                if format == "unknown" {
                    return Err(ConfigError::Invalid {
                        field,
                        message: "reasoning-format \"unknown\" is reserved for raw-only replay"
                            .to_owned(),
                    });
                }
            }
            HeaderSet::compile(&self.upstreams[name].request_transforms).map_err(|error| {
                ConfigError::Invalid {
                    field: format!("upstreams.{name}.headers"),
                    message: error.to_string(),
                }
            })?;
        }
        if !self.server.default_model.is_empty() {
            match crate::routing::split_model(
                &self.server.default_model,
                self.upstreams.keys().map(String::as_str),
            ) {
                Some(qualified) if !qualified.model.is_empty() => {}
                _ => {
                    return Err(ConfigError::Invalid {
                        field: "server.default_model".to_owned(),
                        message: format!(
                            "{:?} must start with a configured upstream name and a '/'",
                            self.server.default_model
                        ),
                    });
                }
            }
        }
        for name in self.catalog.providers.keys() {
            if !self.upstreams.contains_key(name) {
                return Err(ConfigError::Invalid {
                    field: format!("catalog.providers.{name}"),
                    message: "there is no upstream with this name".to_owned(),
                });
            }
        }
        if self.server.api_key.is_none() && !is_loopback_bind(&self.server.bind) {
            return Err(ConfigError::Invalid {
                field: "server.api_key".to_owned(),
                message: "an API key is required when the gateway binds to a non-loopback address"
                    .to_owned(),
            });
        }
        self.store.validate()?;
        self.request_log.validate()
    }

    fn resolve_secrets(&mut self) -> Result<(), ConfigError> {
        self.server.api_key = resolve_optional_secret(self.server.api_key.take())?;
        for upstream in self.upstreams.values_mut() {
            upstream.api_key = resolve_optional_secret(upstream.api_key.take())?;
        }
        Ok(())
    }
}

fn resolve_optional_secret(value: Option<String>) -> Result<Option<String>, ConfigError> {
    value
        .map(|value| match value.strip_prefix("env:") {
            Some(name) => std::env::var(name).map_err(|_| ConfigError::Secret {
                name: name.to_owned(),
            }),
            None => Ok(value),
        })
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_loopback() {
        let config = Config::default();
        assert_eq!(config.server.bind, "127.0.0.1:8080");
        assert_eq!(config.server.default_model, "");
        assert!(config.upstreams.is_empty());
        assert_eq!(config.server.max_concurrent_requests, 64);
        assert_eq!(config.server.websocket_connection_limit_secs, 3600);
        assert_eq!(config.logging.level, "info");
        assert_eq!(config.logging.format, "text");
        assert_eq!(config.store.backend, "off");
        assert_eq!(
            config.store.retention,
            Duration::from_secs(7 * 24 * 60 * 60)
        );
        assert_eq!(config.store.max_bytes, 256 * 1024 * 1024);
    }

    #[test]
    fn upstream_defaults_are_used_per_provider() {
        let config: Config = toml::from_str(
            r#"
            [server]
            default_model = "openai/gpt-4o-mini"

            [upstreams.openai]
            "#,
        )
        .expect("config");
        config.validate().expect("valid");
        let upstream = &config.upstreams["openai"];
        assert_eq!(upstream.kind, "openai-chat");
        assert_eq!(upstream.connect_timeout_secs, 10);
        assert_eq!(upstream.retry_attempts, 2);
        assert_eq!(upstream.retry_backoff_ms, 250);
        assert_eq!(upstream.anthropic_version, "2023-06-01");
        assert_eq!(upstream.anthropic_cache_control, CacheControl::Auto);
    }

    #[test]
    fn validates_upstream_names_and_the_default_model_prefix() {
        let config: Config = toml::from_str(
            r#"
            [server]
            default_model = "missing/gpt"

            [upstreams."bad/name"]
            "#,
        )
        .expect("config");
        assert!(matches!(
            config.validate(),
            Err(ConfigError::Invalid { field, .. }) if field.starts_with("upstreams.")
        ));

        let config: Config = toml::from_str(
            r#"
            [server]
            default_model = "missing/gpt"

            [upstreams.openai]
            "#,
        )
        .expect("config");
        assert!(matches!(
            config.validate(),
            Err(ConfigError::Invalid { field, .. }) if field == "server.default_model"
        ));

        let config: Config = toml::from_str(
            r#"
            [upstreams.openai]

            [catalog.providers.missing]
            "#,
        )
        .expect("config");
        assert!(matches!(
            config.validate(),
            Err(ConfigError::Invalid { field, .. }) if field == "catalog.providers.missing"
        ));
    }

    #[test]
    fn store_retention_uses_duration_strings() {
        let config: Config = toml::from_str(
            r#"
            [store]
            backend = "redb"
            path = "/data/respondi.db"
            retention = "1h 30m"
            max_bytes = 1048576
            "#,
        )
        .expect("config");
        assert_eq!(config.store.backend, "redb");
        assert_eq!(config.store.retention, Duration::from_secs(5400));
        assert_eq!(config.store.max_bytes, 1_048_576);
    }

    #[test]
    fn store_rejects_sub_second_retention() {
        let config: Config = toml::from_str(
            r#"
            [store]
            backend = "redb"
            retention = "500ms"
            "#,
        )
        .expect("config");
        assert!(matches!(
            config.store.validate(),
            Err(ConfigError::Invalid { field, .. }) if field == "store.retention"
        ));
    }

    #[test]
    fn store_rejects_unknown_backends() {
        let config: Config = toml::from_str(
            r#"
            [store]
            backend = "sqlite"
            "#,
        )
        .expect("config");
        assert!(matches!(
            config.store.validate(),
            Err(ConfigError::Invalid { field, .. }) if field == "store.backend"
        ));
    }

    #[test]
    fn request_log_defaults_are_off() {
        let config = Config::default();
        assert!(!config.request_log.enabled);
        assert!(!config.request_log.request_body);
        assert!(!config.request_log.response_body);
        assert_eq!(config.request_log.max_bytes, 256 * 1024 * 1024);
    }

    #[test]
    fn request_log_parses_bodies_and_durations() {
        let config: Config = toml::from_str(
            r#"
            [request_log]
            enabled = true
            request_body = true
            response_body = true
            path = "/data/requests.db"
            retention = "2h"
            cleanup_interval = "30s"
            max_bytes = 1048576
            max_body_bytes = 4096
            "#,
        )
        .expect("config");
        config.request_log.validate().expect("valid");
        assert!(config.request_log.enabled());
        assert!(config.request_log.request_body);
        assert!(config.request_log.response_body);
        assert_eq!(config.request_log.retention, Duration::from_secs(7200));
        assert_eq!(config.request_log.cleanup_interval, Duration::from_secs(30));
        assert_eq!(config.request_log.max_body_bytes, 4096);
    }

    #[test]
    fn request_log_rejects_invalid_limits() {
        let config: Config = toml::from_str(
            r#"
            [request_log]
            enabled = true
            max_bytes = 0
            "#,
        )
        .expect("config");
        assert!(matches!(
            config.request_log.validate(),
            Err(ConfigError::Invalid { field, .. }) if field == "request_log.max_bytes"
        ));

        let config: Config = toml::from_str(
            r#"
            [request_log]
            cleanup_interval = "500ms"
            "#,
        )
        .expect("config");
        assert!(matches!(
            config.request_log.validate(),
            Err(ConfigError::Invalid { field, .. }) if field == "request_log.cleanup_interval"
        ));
    }

    #[test]
    fn request_log_env_values_parse() {
        assert!(parse_bool("request_log.enabled", "true").expect("bool"));
        assert_eq!(
            parse_u64("request_log.max_bytes", "4096").expect("u64"),
            4096
        );
        assert_eq!(
            parse_duration("request_log.retention", "2h 30m").expect("duration"),
            Duration::from_secs(9000)
        );
        assert!(matches!(
            parse_bool("request_log.enabled", "yes"),
            Err(ConfigError::Invalid { field, .. }) if field == "request_log.enabled"
        ));
        assert!(matches!(
            parse_u64("request_log.max_bytes", "lots"),
            Err(ConfigError::Invalid { field, .. }) if field == "request_log.max_bytes"
        ));
        assert!(matches!(
            parse_duration("request_log.retention", "soon"),
            Err(ConfigError::Invalid { field, .. }) if field == "request_log.retention"
        ));
    }

    #[test]
    fn anthropic_version_and_cache_control_are_configurable() {
        let config: Config = toml::from_str(
            r#"
            [upstreams.claude]
            kind = "anthropic-messages"
            anthropic_version = "2026-10-21"
            anthropic_cache_control = "off"
            "#,
        )
        .expect("config");
        assert_eq!(config.upstreams["claude"].anthropic_version, "2026-10-21");
        assert_eq!(
            config.upstreams["claude"].anthropic_cache_control,
            CacheControl::Off
        );
    }

    #[test]
    fn reasoning_format_and_model_check_are_configurable() {
        let config: Config = toml::from_str(
            r#"
            [upstreams.openai]
            kind = "openai-responses"
            reasoning-format = "bedrock-openai-responses-v1"
            reasoning-model-check = false
            "#,
        )
        .expect("config");
        let upstream = &config.upstreams["openai"];
        assert_eq!(
            upstream.reasoning_format.as_deref(),
            Some("bedrock-openai-responses-v1")
        );
        assert!(!upstream.reasoning_model_check);

        let config: Config = toml::from_str("[upstreams.openai]\n").expect("config");
        let upstream = &config.upstreams["openai"];
        assert!(upstream.reasoning_format.is_none());
        assert!(upstream.reasoning_model_check);
    }

    #[test]
    fn rejects_invalid_reasoning_formats() {
        for value in ["", "unknown", &"x".repeat(65)] {
            let config: Config = toml::from_str(&format!(
                "[upstreams.openai]\nreasoning-format = {value:?}\n"
            ))
            .expect("config");
            assert!(
                matches!(
                    config.validate(),
                    Err(ConfigError::Invalid { field, .. })
                        if field == "upstreams.openai.reasoning-format"
                ),
                "{value:?} must be rejected"
            );
        }
    }

    #[test]
    fn websocket_connection_limit_is_configurable() {
        let config: Config = toml::from_str(
            r#"
            [server]
            websocket_connection_limit_secs = 0
            "#,
        )
        .expect("config");
        assert_eq!(config.server.websocket_connection_limit_secs, 0);
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let config: Config = toml::from_str(
            r#"
            [server]
            bind = "0.0.0.0:9000"
            future = true

            [upstreams.openai]
            kind = "openai-chat"
            "#,
        )
        .expect("config");
        assert_eq!(config.server.bind, "0.0.0.0:9000");
    }

    #[test]
    fn secrets_are_resolved_from_the_environment() {
        let expected = std::env::var("PATH").expect("PATH is set in the test environment");
        let mut config = Config::default();
        config
            .upstreams
            .insert("openai".to_owned(), Upstream::default());
        config
            .upstreams
            .get_mut("openai")
            .expect("upstream")
            .api_key = Some("env:PATH".to_owned());
        config.resolve_secrets().expect("resolve");
        assert_eq!(
            config.upstreams["openai"].api_key.as_deref(),
            Some(expected.as_str())
        );
    }

    #[test]
    fn missing_secrets_are_reported() {
        let mut config = Config::default();
        config.server.api_key = Some("env:RESPONDI_TEST_UNSET_SECRET".to_owned());
        assert!(matches!(
            config.resolve_secrets(),
            Err(ConfigError::Secret { .. })
        ));
    }

    #[test]
    fn parses_provider_and_model_request_transforms() {
        let config: Config = toml::from_str(
            r#"
            [upstreams.openai]
            kind = "openai-chat"
            scripts_dir = "scripts"

            [[upstreams.openai.request_transforms]]
            id = "effort"
            script = '.reasoning_effort = "max"'

            [[upstreams.openai.request_transforms]]
            id = "thinking"
            path = "thinking.jq"

            [[upstreams.openai.models."deepseek-flash".request_transforms]]
            id = "effort"
            script = '.reasoning_effort = "high"'
            "#,
        )
        .expect("config");

        let upstream = &config.upstreams["openai"];
        assert_eq!(upstream.scripts_dir, "scripts");
        let provider = &upstream.request_transforms.request_transforms;
        assert_eq!(provider.len(), 2);
        assert_eq!(provider[0].id, "effort");
        assert_eq!(
            provider[0].script.as_deref(),
            Some(".reasoning_effort = \"max\"")
        );
        assert_eq!(provider[1].id, "thinking");
        assert_eq!(provider[1].path.as_deref(), Some("thinking.jq"));

        let model = config.upstreams["openai"]
            .request_transforms
            .models
            .get("deepseek-flash")
            .expect("model transforms");
        assert_eq!(model.request_transforms.len(), 1);
        assert_eq!(model.request_transforms[0].id, "effort");
    }

    #[test]
    fn parses_provider_and_model_headers() {
        let config: Config = toml::from_str(
            r#"
            [upstreams.openrouter]
            kind = "openai-chat"

            [upstreams.openrouter.headers]
            "HTTP-Referer" = "https://example.com"
            "X-Title" = "respondi"

            [upstreams.openrouter.models."deepseek-flash".headers]
            "X-Model-Variant" = "flash"
            "#,
        )
        .expect("config");
        config.validate().expect("valid");

        let upstream = &config.upstreams["openrouter"];
        assert_eq!(
            upstream
                .request_transforms
                .headers
                .get("HTTP-Referer")
                .map(String::as_str),
            Some("https://example.com")
        );
        assert_eq!(
            upstream.request_transforms.models["deepseek-flash"]
                .headers
                .get("X-Model-Variant")
                .map(String::as_str),
            Some("flash")
        );
    }

    #[test]
    fn rejects_reserved_header_names() {
        let config: Config = toml::from_str(
            r#"
            [upstreams.openai.headers]
            Authorization = "secret"
            "#,
        )
        .expect("config");
        assert!(matches!(
            config.validate(),
            Err(ConfigError::Invalid { field, .. }) if field == "upstreams.openai.headers"
        ));
    }

    #[test]
    fn example_config_parses() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../respondi.example.toml");
        let text = std::fs::read_to_string(&path).expect("example config");
        let config: Config = toml::from_str(&text).expect("example parses");
        assert!(config.catalog.enabled);
        assert_eq!(config.catalog.models_dev.source, "catalog");
    }

    #[test]
    fn parses_catalog_and_models_dev_settings() {
        let config: Config = toml::from_str(
            r#"
            [catalog]
            enabled = true
            refresh_secs = 60
            upstream_path = "/v1/models"
            include = ["deepseek-*"]
            exclude = ["*-embedding"]
            cache_dir = "/tmp/respondi-cache"

            [[catalog.static_models]]
            id = "deepseek-flash"
            display_name = "DeepSeek Flash"
            context_window = 1000000
            reasoning_effort_levels = ["none", "low", "high", "max"]
            default_reasoning_effort = "high"

            [[catalog.transforms]]
            id = "openrouter"
            script = "."

            [catalog.models_dev]
            enabled = true
            source = "catalog"
            provider = "deepseek"
            mode = "override"
            aliases = { "deepseek-flash" = "deepseek/deepseek-v4.1-flash" }
            "#,
        )
        .expect("config");

        assert!(config.catalog.enabled);
        assert_eq!(config.catalog.refresh_secs, 60);
        assert_eq!(config.catalog.upstream_path, "/v1/models");
        assert_eq!(config.catalog.include, ["deepseek-*"]);
        assert_eq!(config.catalog.static_models.len(), 1);
        assert_eq!(config.catalog.static_models[0].id, "deepseek-flash");
        assert_eq!(
            config.catalog.static_models[0].reasoning_effort_levels,
            ["none", "low", "high", "max"]
        );
        assert_eq!(config.catalog.transforms.len(), 1);
        assert!(config.catalog.models_dev.enabled);
        assert_eq!(
            config.catalog.models_dev.provider.as_deref(),
            Some("deepseek")
        );
        assert_eq!(config.catalog.models_dev.mode, "override");
        assert_eq!(
            config
                .catalog
                .models_dev
                .aliases
                .get("deepseek-flash")
                .map(String::as_str),
            Some("deepseek/deepseek-v4.1-flash")
        );
    }

    #[test]
    fn duplicate_transform_ids_are_rejected_at_startup() {
        let config: Config = toml::from_str(
            r#"
            [upstreams.openai]
            kind = "openai-chat"

            [[upstreams.openai.request_transforms]]
            id = "same"
            script = "."

            [[upstreams.openai.request_transforms]]
            id = "same"
            script = "."
            "#,
        )
        .expect("config");

        let error = respondi_core::Transforms::compile(
            &config.upstreams["openai"].request_transforms,
            std::path::Path::new(""),
        )
        .expect_err("duplicate ids");
        assert_eq!(error.name(), "same");
    }
}
