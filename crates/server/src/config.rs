//! Configuration: TOML file plus environment overrides.

use std::path::Path;
use std::time::Duration;

use respondi_core::TransformConfig;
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
    /// Upstream provider settings.
    #[serde(default)]
    pub upstream: Upstream,
    /// Logging settings.
    #[serde(default)]
    pub logging: Logging,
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
    /// The largest accepted request body, in bytes.
    #[serde(default = "default_max_body_bytes")]
    pub max_body_bytes: usize,
    /// The largest number of responses handled at once.
    #[serde(default = "default_max_concurrent_requests")]
    pub max_concurrent_requests: usize,
}

impl Default for Server {
    fn default() -> Self {
        Self {
            bind: default_bind(),
            api_key: None,
            max_body_bytes: default_max_body_bytes(),
            max_concurrent_requests: default_max_concurrent_requests(),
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

/// Upstream provider settings.
#[derive(Debug, Clone, Deserialize)]
pub struct Upstream {
    /// The adapter to use. v0 supports only `openai-chat`.
    #[serde(default = "default_kind")]
    pub kind: String,
    /// The provider's API base URL.
    #[serde(default = "default_base_url")]
    pub base_url: String,
    /// The provider API key, or `env:NAME`.
    #[serde(default)]
    pub api_key: Option<String>,
    /// The model used when a request omits one.
    #[serde(default = "default_model")]
    pub default_model: String,
    /// Which request field caps output tokens.
    #[serde(default = "default_max_tokens_field")]
    pub max_tokens_field: String,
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
    /// jq transforms applied to the encoded request body.
    #[serde(flatten, default)]
    pub request_transforms: TransformConfig,
}

impl Default for Upstream {
    fn default() -> Self {
        Self {
            kind: default_kind(),
            base_url: default_base_url(),
            api_key: None,
            default_model: default_model(),
            max_tokens_field: default_max_tokens_field(),
            timeout_secs: default_timeout_secs(),
            connect_timeout_secs: default_connect_timeout_secs(),
            retry_attempts: default_retry_attempts(),
            retry_backoff_ms: default_retry_backoff_ms(),
            scripts_dir: String::new(),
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

fn default_base_url() -> String {
    "https://api.openai.com/v1".to_owned()
}

fn default_model() -> String {
    "gpt-4o-mini".to_owned()
}

fn default_max_tokens_field() -> String {
    "max_completion_tokens".to_owned()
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
/// `RESPONDI_BIND` overrides `server.bind`; `RESPONDI_SCRIPTS_DIR` overrides
/// `upstream.scripts_dir`; `RUST_LOG` overrides `logging.level`. Secrets
/// written as `env:NAME` are read from the environment.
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
    if let Ok(dir) = std::env::var("RESPONDI_SCRIPTS_DIR")
        && !dir.is_empty()
    {
        config.upstream.scripts_dir = dir;
    }
    if let Ok(level) = std::env::var("RUST_LOG")
        && !level.is_empty()
    {
        config.logging.level = level;
    }

    config.resolve_secrets()?;

    Ok(config)
}

impl Config {
    fn resolve_secrets(&mut self) -> Result<(), ConfigError> {
        self.server.api_key = resolve_optional_secret(self.server.api_key.take())?;
        self.upstream.api_key = resolve_optional_secret(self.upstream.api_key.take())?;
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
        assert_eq!(config.server.max_concurrent_requests, 64);
        assert_eq!(config.upstream.kind, "openai-chat");
        assert_eq!(config.upstream.default_model, "gpt-4o-mini");
        assert_eq!(config.upstream.connect_timeout_secs, 10);
        assert_eq!(config.upstream.retry_attempts, 2);
        assert_eq!(config.upstream.retry_backoff_ms, 250);
        assert_eq!(config.logging.level, "info");
        assert_eq!(config.logging.format, "text");
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let config: Config = toml::from_str(
            r#"
            [server]
            bind = "0.0.0.0:9000"
            future = true

            [upstream]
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
        config.upstream.api_key = Some("env:PATH".to_owned());
        config.resolve_secrets().expect("resolve");
        assert_eq!(config.upstream.api_key.as_deref(), Some(expected.as_str()));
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
            [upstream]
            kind = "openai-chat"
            scripts_dir = "scripts"

            [[upstream.request_transforms]]
            id = "effort"
            script = '.reasoning_effort = "max"'

            [[upstream.request_transforms]]
            id = "thinking"
            path = "thinking.jq"

            [[upstream.models."deepseek-flash".request_transforms]]
            id = "effort"
            script = '.reasoning_effort = "high"'
            "#,
        )
        .expect("config");

        assert_eq!(config.upstream.scripts_dir, "scripts");
        let provider = &config.upstream.request_transforms.request_transforms;
        assert_eq!(provider.len(), 2);
        assert_eq!(provider[0].id, "effort");
        assert_eq!(
            provider[0].script.as_deref(),
            Some(".reasoning_effort = \"max\"")
        );
        assert_eq!(provider[1].id, "thinking");
        assert_eq!(provider[1].path.as_deref(), Some("thinking.jq"));

        let model = config
            .upstream
            .request_transforms
            .models
            .get("deepseek-flash")
            .expect("model transforms");
        assert_eq!(model.request_transforms.len(), 1);
        assert_eq!(model.request_transforms[0].id, "effort");
    }

    #[test]
    fn duplicate_transform_ids_are_rejected_at_startup() {
        let config: Config = toml::from_str(
            r#"
            [upstream]
            kind = "openai-chat"

            [[upstream.request_transforms]]
            id = "same"
            script = "."

            [[upstream.request_transforms]]
            id = "same"
            script = "."
            "#,
        )
        .expect("config");

        let error = respondi_core::Transforms::compile(
            &config.upstream.request_transforms,
            std::path::Path::new(""),
        )
        .expect_err("duplicate ids");
        assert_eq!(error.name(), "same");
    }
}
