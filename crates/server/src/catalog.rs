//! Model catalog discovery, caching, and background refresh.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use glob::Pattern;
use reqwest::StatusCode;
use respondi_core::{
    Catalog, EnrichMode, ModelsDevData, ModelsDevSource, Pricing, RawTransforms, StaticModel,
    enrich_from_models_dev, filter_models, merge_static, normalize_upstream,
};
use serde_json::Value;
use tracing::{info, warn};

use crate::config::{Config, ConfigError, ModelsDevConfig};

/// The live catalog shared by the HTTP handler and the refresh task.
pub struct CatalogState {
    enabled: bool,
    refresh_secs: u64,
    owned_by: String,
    upstream: Option<UpstreamSource>,
    models_dev: Option<ModelsDevSourceConfig>,
    transforms: RawTransforms,
    static_models: Vec<StaticModel>,
    include: Vec<Pattern>,
    exclude: Vec<Pattern>,
    cache_dir: Option<PathBuf>,
    client: reqwest::Client,
    current: RwLock<Arc<Catalog>>,
    payloads: Mutex<Payloads>,
    refresh_lock: tokio::sync::Mutex<()>,
    initialized: AtomicBool,
}

struct UpstreamSource {
    url: String,
    api_key: Option<String>,
    auth: UpstreamAuth,
}

#[derive(Clone, Copy)]
enum UpstreamAuth {
    Bearer,
    GoogleApiKey,
}

struct ModelsDevSourceConfig {
    source: ModelsDevSource,
    provider: Option<String>,
    url: String,
    path: Option<PathBuf>,
    refresh_secs: u64,
    mode: EnrichMode,
    aliases: std::collections::BTreeMap<String, String>,
}

#[derive(Default)]
struct Payloads {
    upstream: Option<Value>,
    upstream_at: Option<Instant>,
    models_dev: Option<Value>,
    models_dev_at: Option<Instant>,
}

enum FetchError {
    Unavailable(String),
    Failed(String),
}

impl CatalogState {
    /// Build catalog state from configuration, loading any disk cache.
    pub fn from_config(config: &Config) -> Result<Arc<Self>, ConfigError> {
        let settings = &config.catalog;
        let scripts_dir = if settings.scripts_dir.is_empty() {
            PathBuf::from(&config.upstream.scripts_dir)
        } else {
            PathBuf::from(&settings.scripts_dir)
        };

        let transforms =
            RawTransforms::compile(&settings.transforms, &scripts_dir).map_err(|error| {
                ConfigError::Invalid {
                    field: "catalog.transforms".to_owned(),
                    message: error.to_string(),
                }
            })?;
        let include = compile_patterns("catalog.include", &settings.include)?;
        let exclude = compile_patterns("catalog.exclude", &settings.exclude)?;

        let upstream =
            (settings.enabled && !settings.upstream_path.is_empty()).then(|| UpstreamSource {
                url: join_url(&config.upstream.base_url, &settings.upstream_path),
                api_key: config.upstream.api_key.clone(),
                auth: if config.upstream.kind == respondi_upstream_gemini_interactions::FORMAT {
                    UpstreamAuth::GoogleApiKey
                } else {
                    UpstreamAuth::Bearer
                },
            });
        let models_dev = if settings.enabled && settings.models_dev.enabled {
            Some(ModelsDevSourceConfig::from_config(&settings.models_dev)?)
        } else {
            None
        };

        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(settings.fetch_timeout_secs.max(1)))
            .build()
            .map_err(|error| ConfigError::Invalid {
                field: "catalog.fetch_timeout_secs".to_owned(),
                message: error.to_string(),
            })?;

        let cache_dir =
            (!settings.cache_dir.is_empty()).then(|| PathBuf::from(&settings.cache_dir));
        let mut payloads = Payloads::default();
        if let Some(dir) = &cache_dir {
            payloads.upstream = load_cache(dir, "upstream-models.json");
            payloads.models_dev = load_cache(dir, "models-dev.json");
        }

        let state = Self {
            enabled: settings.enabled,
            refresh_secs: settings.refresh_secs,
            owned_by: settings.owned_by.clone(),
            upstream,
            models_dev,
            transforms,
            static_models: settings.static_models.clone(),
            include,
            exclude,
            cache_dir,
            client,
            current: RwLock::new(Arc::new(Catalog::new(Vec::new()))),
            payloads: Mutex::new(payloads),
            refresh_lock: tokio::sync::Mutex::new(()),
            initialized: AtomicBool::new(false),
        };

        {
            let payloads = state.payloads.lock().expect("catalog payloads");
            if let Ok(catalog) = state.build(&payloads) {
                *state.current.write().expect("catalog") = Arc::new(catalog);
            }
        }

        Ok(Arc::new(state))
    }

    /// State for callers that never configured a catalog.
    pub fn disabled() -> Arc<Self> {
        Arc::new(Self {
            enabled: false,
            refresh_secs: 0,
            owned_by: "respondi".to_owned(),
            upstream: None,
            models_dev: None,
            transforms: RawTransforms::default(),
            static_models: Vec::new(),
            include: Vec::new(),
            exclude: Vec::new(),
            cache_dir: None,
            client: reqwest::Client::new(),
            current: RwLock::new(Arc::new(Catalog::new(Vec::new()))),
            payloads: Mutex::new(Payloads::default()),
            refresh_lock: tokio::sync::Mutex::new(()),
            initialized: AtomicBool::new(true),
        })
    }

    /// Whether the catalog endpoint is enabled.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// The current catalog snapshot.
    pub fn snapshot(&self) -> Arc<Catalog> {
        self.current.read().expect("catalog").clone()
    }

    /// The pricing for a model id in the current snapshot.
    pub fn pricing(&self, model: &str) -> Option<Pricing> {
        self.snapshot().pricing(model).cloned()
    }

    /// Fetch sources once, then spawn the periodic refresh task.
    pub async fn initialize(self: &Arc<Self>) {
        if !self.enabled || self.initialized.swap(true, Ordering::SeqCst) {
            return;
        }

        self.refresh().await;

        let intervals: Vec<u64> = [
            self.refresh_secs,
            self.models_dev
                .as_ref()
                .map_or(0, |source| source.refresh_secs),
        ]
        .into_iter()
        .filter(|seconds| *seconds > 0)
        .collect();
        let Some(period) = intervals.into_iter().min() else {
            return;
        };

        let state = Arc::clone(self);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(period));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            interval.tick().await;
            loop {
                interval.tick().await;
                state.refresh().await;
            }
        });
    }

    async fn refresh(&self) {
        let _guard = self.refresh_lock.lock().await;

        let (upstream_due, models_dev_due) = {
            let payloads = self.payloads.lock().expect("catalog payloads");
            (
                self.upstream.is_some()
                    && is_due(
                        payloads.upstream_at,
                        self.refresh_secs,
                        payloads.upstream.is_some(),
                    ),
                self.models_dev.as_ref().is_some_and(|source| {
                    is_due(
                        payloads.models_dev_at,
                        source.refresh_secs,
                        payloads.models_dev.is_some(),
                    )
                }),
            )
        };

        if upstream_due && let Some(source) = &self.upstream {
            self.refresh_upstream(source).await;
        }
        if models_dev_due && let Some(source) = &self.models_dev {
            self.refresh_models_dev(source).await;
        }

        let payloads = self.payloads.lock().expect("catalog payloads");
        match self.build(&payloads) {
            Ok(catalog) => {
                *self.current.write().expect("catalog") = Arc::new(catalog);
            }
            Err(error) => {
                warn!(
                    error,
                    "catalog rebuild failed; keeping the previous catalog"
                );
            }
        }
    }

    async fn refresh_upstream(&self, source: &UpstreamSource) {
        match self.fetch_upstream(source).await {
            Ok(value) => {
                self.write_cache("upstream-models.json", &value).await;
                let mut payloads = self.payloads.lock().expect("catalog payloads");
                payloads.upstream = Some(value);
                payloads.upstream_at = Some(Instant::now());
            }
            Err(FetchError::Unavailable(message)) => {
                info!(error = message, "upstream has no model-list endpoint");
                let mut payloads = self.payloads.lock().expect("catalog payloads");
                payloads.upstream = None;
                payloads.upstream_at = Some(Instant::now());
            }
            Err(FetchError::Failed(message)) => {
                warn!(error = message, "upstream model-list fetch failed");
            }
        }
    }

    async fn refresh_models_dev(&self, source: &ModelsDevSourceConfig) {
        match self.fetch_models_dev(source).await {
            Ok(value) => {
                self.write_cache("models-dev.json", &value).await;
                let mut payloads = self.payloads.lock().expect("catalog payloads");
                payloads.models_dev = Some(value);
                payloads.models_dev_at = Some(Instant::now());
            }
            Err(FetchError::Unavailable(message) | FetchError::Failed(message)) => {
                warn!(error = message, "models.dev refresh failed");
            }
        }
    }

    async fn fetch_upstream(&self, source: &UpstreamSource) -> Result<Value, FetchError> {
        let mut request = self.client.get(&source.url);
        if let Some(api_key) = &source.api_key {
            request = match source.auth {
                UpstreamAuth::Bearer => request.bearer_auth(api_key),
                UpstreamAuth::GoogleApiKey => request.header("x-goog-api-key", api_key),
            };
        }
        let response = request
            .send()
            .await
            .map_err(|error| FetchError::Failed(error.to_string()))?;
        let status = response.status();
        if status == StatusCode::NOT_FOUND || status == StatusCode::METHOD_NOT_ALLOWED {
            return Err(FetchError::Unavailable(format!("HTTP {status}")));
        }
        if !status.is_success() {
            return Err(FetchError::Failed(format!("HTTP {status}")));
        }
        response
            .json()
            .await
            .map_err(|error| FetchError::Failed(error.to_string()))
    }

    async fn fetch_models_dev(&self, source: &ModelsDevSourceConfig) -> Result<Value, FetchError> {
        if let Some(path) = &source.path {
            let text = tokio::fs::read_to_string(path).await.map_err(|error| {
                FetchError::Failed(format!("could not read {}: {error}", path.display()))
            })?;
            return serde_json::from_str(&text)
                .map_err(|error| FetchError::Failed(error.to_string()));
        }

        let response = self
            .client
            .get(&source.url)
            .send()
            .await
            .map_err(|error| FetchError::Failed(error.to_string()))?;
        if !response.status().is_success() {
            return Err(FetchError::Failed(format!("HTTP {}", response.status())));
        }
        response
            .json()
            .await
            .map_err(|error| FetchError::Failed(error.to_string()))
    }

    fn build(&self, payloads: &Payloads) -> Result<Catalog, String> {
        let mut models = match &payloads.upstream {
            Some(value) => {
                let value = self
                    .transforms
                    .apply(value.clone())
                    .map_err(|error| error.to_string())?;
                normalize_upstream(&value, &self.owned_by)
            }
            None => Vec::new(),
        };

        if let (Some(value), Some(source)) = (&payloads.models_dev, &self.models_dev) {
            let data = ModelsDevData::from_payload(
                value,
                source.source,
                source.provider.as_deref(),
                source.aliases.clone(),
            );
            enrich_from_models_dev(&mut models, &data, source.mode);
        }

        merge_static(&mut models, &self.static_models, &self.owned_by);
        Ok(Catalog::new(filter_models(
            models,
            &self.include,
            &self.exclude,
        )))
    }

    async fn write_cache(&self, name: &str, value: &Value) {
        let Some(dir) = &self.cache_dir else {
            return;
        };
        if let Err(error) = tokio::fs::create_dir_all(dir).await {
            warn!(path = %dir.display(), error = %error, "could not create catalog cache");
            return;
        }
        let path = dir.join(name);
        match serde_json::to_vec(value) {
            Ok(bytes) => {
                if let Err(error) = tokio::fs::write(&path, bytes).await {
                    warn!(path = %path.display(), error = %error, "could not write catalog cache");
                }
            }
            Err(error) => {
                warn!(path = %path.display(), error = %error, "could not serialize catalog cache");
            }
        }
    }
}

impl ModelsDevSourceConfig {
    fn from_config(settings: &ModelsDevConfig) -> Result<Self, ConfigError> {
        let source =
            ModelsDevSource::parse(&settings.source).map_err(|message| ConfigError::Invalid {
                field: "catalog.models_dev.source".to_owned(),
                message,
            })?;
        let mode = EnrichMode::parse(&settings.mode).map_err(|message| ConfigError::Invalid {
            field: "catalog.models_dev.mode".to_owned(),
            message,
        })?;
        Ok(Self {
            source,
            provider: settings.provider.clone(),
            url: settings
                .url
                .clone()
                .unwrap_or_else(|| default_models_dev_url(source)),
            path: settings.path.as_ref().map(PathBuf::from),
            refresh_secs: settings.refresh_secs,
            mode,
            aliases: settings.aliases.clone(),
        })
    }
}

fn is_due(last: Option<Instant>, ttl_secs: u64, has_payload: bool) -> bool {
    if ttl_secs == 0 {
        return !has_payload;
    }
    last.is_none_or(|instant| instant.elapsed() >= Duration::from_secs(ttl_secs))
}

fn compile_patterns(field: &str, patterns: &[String]) -> Result<Vec<Pattern>, ConfigError> {
    patterns
        .iter()
        .map(|pattern| {
            Pattern::new(pattern).map_err(|error| ConfigError::Invalid {
                field: field.to_owned(),
                message: format!("{pattern:?}: {error}"),
            })
        })
        .collect()
}

fn join_url(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

fn default_models_dev_url(source: ModelsDevSource) -> String {
    match source {
        ModelsDevSource::Models => "https://models.dev/models.json?type=all",
        ModelsDevSource::Catalog => "https://models.dev/catalog.json?type=all",
        ModelsDevSource::Api => "https://models.dev/api.json?type=all",
    }
    .to_owned()
}

fn load_cache(dir: &Path, name: &str) -> Option<Value> {
    let path = dir.join(name);
    let text = std::fs::read_to_string(&path).ok()?;
    serde_json::from_str(&text).ok()
}
