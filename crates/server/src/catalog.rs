//! Model catalog discovery, caching, and background refresh.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use glob::Pattern;
use reqwest::StatusCode;
use respondi_core::{
    Catalog, EnrichMode, HeaderSet, ModelsDevData, ModelsDevSource, Pricing, RawTransforms,
    StaticModel, enrich_from_models_dev, filter_models, merge_static, normalize_upstream,
};
use serde_json::Value;
use tracing::{info, warn};

use crate::config::{CatalogProviderConfig, Config, ConfigError, ModelsDevConfig, Upstream};

/// The live catalog shared by the HTTP handler and the refresh task.
pub struct CatalogState {
    enabled: bool,
    refresh_secs: u64,
    owned_by: String,
    providers: Vec<ProviderSource>,
    models_dev: Option<ModelsDevSourceConfig>,
    cache_dir: Option<PathBuf>,
    client: reqwest::Client,
    current: RwLock<Arc<Catalog>>,
    payloads: Mutex<Payloads>,
    refresh_lock: tokio::sync::Mutex<()>,
    initialized: AtomicBool,
}

struct ProviderSource {
    name: String,
    upstream: Option<UpstreamSource>,
    transforms: RawTransforms,
    static_models: Vec<StaticModel>,
    include: Vec<Pattern>,
    exclude: Vec<Pattern>,
    models_dev: Option<ProviderModelsDev>,
}

struct ProviderModelsDev {
    provider: Option<String>,
    mode: EnrichMode,
}

struct UpstreamSource {
    url: String,
    api_key: Option<String>,
    auth: UpstreamAuth,
    headers: HeaderSet,
}

#[derive(Clone, Copy)]
enum UpstreamAuth {
    Bearer,
    GoogleApiKey,
}

struct ModelsDevSourceConfig {
    source: ModelsDevSource,
    url: String,
    path: Option<PathBuf>,
    refresh_secs: u64,
    aliases: BTreeMap<String, String>,
}

#[derive(Default)]
struct Payloads {
    providers: BTreeMap<String, ProviderPayload>,
    models_dev: Option<Value>,
    models_dev_at: Option<Instant>,
}

#[derive(Default)]
struct ProviderPayload {
    value: Option<Value>,
    at: Option<Instant>,
}

enum FetchError {
    Unavailable(String),
    Failed(String),
}

impl CatalogState {
    /// Build catalog state from configuration, loading any disk cache.
    pub fn from_config(config: &Config) -> Result<Arc<Self>, ConfigError> {
        let settings = &config.catalog;
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(settings.fetch_timeout_secs.max(1)))
            .build()
            .map_err(|error| ConfigError::Invalid {
                field: "catalog.fetch_timeout_secs".to_owned(),
                message: error.to_string(),
            })?;

        let cache_dir =
            (!settings.cache_dir.is_empty()).then(|| PathBuf::from(&settings.cache_dir));
        let mut providers = Vec::new();
        let mut payloads = Payloads::default();

        if settings.enabled {
            let any_provider_models_dev = settings
                .providers
                .values()
                .any(|provider| provider.models_dev.enabled == Some(true));
            let models_dev_enabled = settings.models_dev.enabled || any_provider_models_dev;
            let models_dev = if models_dev_enabled {
                Some(ModelsDevSourceConfig::from_config(&settings.models_dev)?)
            } else {
                None
            };

            for (name, upstream) in &config.upstreams {
                let overrides = settings.providers.get(name);
                if !provider_enabled(overrides) {
                    continue;
                }

                let scripts_dir = upstream_scripts_dir(settings, upstream);
                let transforms = match overrides.and_then(|entry| entry.transforms.as_ref()) {
                    Some(transforms) => transforms,
                    None => &settings.transforms,
                };
                let transforms =
                    RawTransforms::compile(transforms, &scripts_dir).map_err(|error| {
                        ConfigError::Invalid {
                            field: format!("catalog.providers.{name}.transforms"),
                            message: error.to_string(),
                        }
                    })?;

                let include = match overrides.and_then(|entry| entry.include.as_ref()) {
                    Some(include) => include,
                    None => &settings.include,
                };
                let exclude = match overrides.and_then(|entry| entry.exclude.as_ref()) {
                    Some(exclude) => exclude,
                    None => &settings.exclude,
                };
                let include =
                    compile_patterns(&format!("catalog.providers.{name}.include"), include)?;
                let exclude =
                    compile_patterns(&format!("catalog.providers.{name}.exclude"), exclude)?;

                let static_models = overrides
                    .and_then(|entry| entry.static_models.as_ref())
                    .unwrap_or(&settings.static_models)
                    .clone();

                let models_dev = provider_models_dev(config, name, overrides)?;
                let headers =
                    HeaderSet::compile(&upstream.request_transforms).map_err(|error| {
                        ConfigError::Invalid {
                            field: format!("upstreams.{name}.headers"),
                            message: error.to_string(),
                        }
                    })?;

                let source = (!settings.upstream_path.is_empty()).then(|| UpstreamSource {
                    url: join_url(&upstream.base_url, &settings.upstream_path),
                    api_key: upstream.api_key.clone(),
                    auth: if upstream.kind == respondi_upstream_gemini_interactions::FORMAT {
                        UpstreamAuth::GoogleApiKey
                    } else {
                        UpstreamAuth::Bearer
                    },
                    headers,
                });

                let mut payload = ProviderPayload::default();
                if let Some(dir) = &cache_dir {
                    payload.value = load_cache(dir, &provider_cache_name(name));
                }
                payloads.providers.insert(name.clone(), payload);

                providers.push(ProviderSource {
                    name: name.clone(),
                    upstream: source,
                    transforms,
                    static_models,
                    include,
                    exclude,
                    models_dev,
                });
            }

            if let Some(dir) = &cache_dir
                && models_dev.is_some()
            {
                payloads.models_dev = load_cache(dir, "models-dev.json");
            }

            let state = Self {
                enabled: true,
                refresh_secs: settings.refresh_secs,
                owned_by: settings.owned_by.clone(),
                providers,
                models_dev,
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

            return Ok(Arc::new(state));
        }

        Ok(Self::empty(
            false,
            settings.refresh_secs,
            settings.owned_by.clone(),
            client,
            cache_dir,
        ))
    }

    /// State for callers that never configured a catalog.
    pub fn disabled() -> Arc<Self> {
        Self::empty(
            false,
            0,
            "respondi".to_owned(),
            reqwest::Client::new(),
            None,
        )
    }

    fn empty(
        enabled: bool,
        refresh_secs: u64,
        owned_by: String,
        client: reqwest::Client,
        cache_dir: Option<PathBuf>,
    ) -> Arc<Self> {
        Arc::new(Self {
            enabled,
            refresh_secs,
            owned_by,
            providers: Vec::new(),
            models_dev: None,
            cache_dir,
            client,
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

    /// The pricing for an upstream's native model id.
    pub fn pricing_for(&self, upstream: &str, model: &str) -> Option<Pricing> {
        self.snapshot().pricing_for(upstream, model).cloned()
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

        let (provider_due, models_dev_due) = {
            let payloads = self.payloads.lock().expect("catalog payloads");
            let provider_due = self
                .providers
                .iter()
                .filter(|provider| {
                    provider.upstream.is_some()
                        && payloads
                            .providers
                            .get(&provider.name)
                            .is_none_or(|payload| {
                                is_due(payload.at, self.refresh_secs, payload.value.is_some())
                            })
                })
                .map(|provider| provider.name.clone())
                .collect::<Vec<_>>();
            let models_dev_due = self.models_dev.as_ref().is_some_and(|source| {
                is_due(
                    payloads.models_dev_at,
                    source.refresh_secs,
                    payloads.models_dev.is_some(),
                )
            });
            (provider_due, models_dev_due)
        };

        for name in provider_due {
            if let Some(provider) = self.providers.iter().find(|provider| provider.name == name) {
                self.refresh_provider(provider).await;
            }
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

    async fn refresh_provider(&self, provider: &ProviderSource) {
        let Some(source) = &provider.upstream else {
            return;
        };
        match self.fetch_upstream(source).await {
            Ok(value) => {
                self.write_cache(&provider_cache_name(&provider.name), &value)
                    .await;
                let mut payloads = self.payloads.lock().expect("catalog payloads");
                let payload = payloads.providers.entry(provider.name.clone()).or_default();
                payload.value = Some(value);
                payload.at = Some(Instant::now());
            }
            Err(FetchError::Unavailable(message)) => {
                info!(
                    error = message,
                    upstream = %provider.name,
                    "upstream has no model-list endpoint"
                );
                let mut payloads = self.payloads.lock().expect("catalog payloads");
                let payload = payloads.providers.entry(provider.name.clone()).or_default();
                payload.value = None;
                payload.at = Some(Instant::now());
            }
            Err(FetchError::Failed(message)) => {
                warn!(
                    error = message,
                    upstream = %provider.name,
                    "upstream model-list fetch failed"
                );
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
            .headers(source.headers.provider_headers())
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
        let mut models = Vec::new();

        for provider in &self.providers {
            let mut provider_models = match payloads
                .providers
                .get(&provider.name)
                .and_then(|payload| payload.value.as_ref())
            {
                Some(value) => {
                    let value = provider
                        .transforms
                        .apply(value.clone())
                        .map_err(|error| error.to_string())?;
                    normalize_upstream(&value, &self.owned_by)
                }
                None => Vec::new(),
            };

            if let (Some(settings), Some(source), Some(value)) =
                (&provider.models_dev, &self.models_dev, &payloads.models_dev)
            {
                let scoped = models_dev_provider(
                    value,
                    source.source,
                    settings.provider.as_deref(),
                    &provider.name,
                );
                let data = ModelsDevData::from_payload(
                    value,
                    source.source,
                    scoped,
                    source.aliases.clone(),
                );
                enrich_from_models_dev(&mut provider_models, &data, settings.mode);
            }

            merge_static(
                &mut provider_models,
                &provider.static_models,
                &self.owned_by,
            );
            let mut provider_models =
                filter_models(provider_models, &provider.include, &provider.exclude);
            for model in &mut provider_models {
                model.id = format!("{}/{}", provider.name, model.id);
            }
            models.extend(provider_models);
        }

        Ok(Catalog::new(models))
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
        Ok(Self {
            source,
            url: settings
                .url
                .clone()
                .unwrap_or_else(|| default_models_dev_url(source)),
            path: settings.path.as_ref().map(PathBuf::from),
            refresh_secs: settings.refresh_secs,
            aliases: settings.aliases.clone(),
        })
    }
}

fn provider_enabled(overrides: Option<&CatalogProviderConfig>) -> bool {
    overrides.and_then(|entry| entry.enabled).unwrap_or(true)
}

/// The models.dev provider id to scope an upstream's lookups to.
///
/// An explicit `models_dev.provider` always wins. Otherwise use the upstream
/// name when the payload has a provider by that name, so a native model id such
/// as `deepseek-flash` matches its provider-scoped entry instead of only the
/// canonical `deepseek/...` id.
fn models_dev_provider<'a>(
    value: &'a Value,
    source: ModelsDevSource,
    configured: Option<&'a str>,
    upstream: &'a str,
) -> Option<&'a str> {
    if configured.is_some() {
        return configured;
    }
    let known = match source {
        ModelsDevSource::Catalog => value
            .get("providers")
            .and_then(Value::as_object)
            .is_some_and(|providers| providers.contains_key(upstream)),
        ModelsDevSource::Api => value
            .as_object()
            .is_some_and(|providers| providers.contains_key(upstream)),
        ModelsDevSource::Models => false,
    };
    known.then_some(upstream)
}

fn provider_models_dev(
    config: &Config,
    name: &str,
    overrides: Option<&CatalogProviderConfig>,
) -> Result<Option<ProviderModelsDev>, ConfigError> {
    let settings = &config.catalog;
    let enabled = overrides
        .and_then(|entry| entry.models_dev.enabled)
        .unwrap_or(settings.models_dev.enabled);
    if !enabled {
        return Ok(None);
    }
    let mode = overrides
        .and_then(|entry| entry.models_dev.mode.as_deref())
        .unwrap_or(&settings.models_dev.mode);
    let mode = EnrichMode::parse(mode).map_err(|message| ConfigError::Invalid {
        field: format!("catalog.providers.{name}.models_dev.mode"),
        message,
    })?;
    Ok(Some(ProviderModelsDev {
        provider: overrides
            .and_then(|entry| entry.models_dev.provider.clone())
            .or_else(|| settings.models_dev.provider.clone()),
        mode,
    }))
}

fn upstream_scripts_dir(settings: &crate::config::CatalogConfig, upstream: &Upstream) -> PathBuf {
    if !settings.scripts_dir.is_empty() {
        PathBuf::from(&settings.scripts_dir)
    } else if !upstream.scripts_dir.is_empty() {
        PathBuf::from(&upstream.scripts_dir)
    } else {
        PathBuf::new()
    }
}

fn provider_cache_name(name: &str) -> String {
    let escaped: String = name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.') {
                character
            } else {
                '_'
            }
        })
        .collect();
    format!("upstream-models-{escaped}.json")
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
