//! Configuration: TOML file plus environment overrides.

use std::path::Path;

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
}

impl Default for Server {
    fn default() -> Self {
        Self {
            bind: default_bind(),
        }
    }
}

fn default_bind() -> String {
    "127.0.0.1:8080".to_owned()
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
}

/// Load configuration from `path`, or defaults when it is `None`.
///
/// `RESPONDI_BIND` overrides `server.bind`; `RUST_LOG` overrides
/// `logging.level`.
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
    if let Ok(level) = std::env::var("RUST_LOG")
        && !level.is_empty()
    {
        config.logging.level = level;
    }

    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_loopback() {
        let config = Config::default();
        assert_eq!(config.server.bind, "127.0.0.1:8080");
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
}
