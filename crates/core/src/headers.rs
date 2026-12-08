//! Per-upstream and per-model extra request headers.
//!
//! Headers are configured next to request transforms. Provider headers apply
//! to every model; model headers override a provider header with the same
//! case-insensitive name. Values written as `env:NAME` are resolved at startup
//! and never exposed by the dashboard.

use std::collections::BTreeMap;

use http::header::{HeaderMap, HeaderName, HeaderValue};
use serde::{Deserialize, Serialize};

use crate::error::UpstreamError;
use crate::transforms::TransformConfig;

const RESERVED: &[&str] = &[
    "authorization",
    "x-api-key",
    "x-goog-api-key",
    "anthropic-version",
    "content-type",
    "accept",
    "content-length",
    "host",
    "connection",
    "transfer-encoding",
];

/// A redacted header view for the dashboard and request log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeaderInfo {
    /// The configured header name, in its original spelling.
    pub name: String,
    /// The literal value, or `None` when the value came from `env:NAME`.
    pub value: Option<String>,
    /// Where the value came from: `inline` or `env:NAME`.
    pub source: String,
    /// Whether the value is a secret and therefore never displayed.
    pub secret: bool,
    /// The effective scope: `provider` or `model`.
    pub scope: String,
}

/// A header could not be loaded or validated.
#[derive(Debug, Clone, thiserror::Error)]
pub enum HeaderError {
    /// The header is invalid or reserved.
    #[error("header {name:?}: {message}")]
    Invalid {
        /// The configured header name.
        name: String,
        /// A human-readable explanation.
        message: String,
    },
}

impl HeaderError {
    /// The configured header name.
    pub fn name(&self) -> &str {
        match self {
            Self::Invalid { name, .. } => name,
        }
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        match self {
            Self::Invalid { message, .. } => message,
        }
    }
}

impl From<HeaderError> for UpstreamError {
    fn from(error: HeaderError) -> Self {
        Self::Headers {
            name: error.name().to_owned(),
            message: error.message().to_owned(),
        }
    }
}

#[derive(Debug, Clone)]
struct HeaderSpec {
    name: HeaderName,
    display_name: String,
    raw: String,
    source: String,
    secret: bool,
    resolved: HeaderValue,
    scope: &'static str,
}

impl From<&HeaderSpec> for HeaderInfo {
    fn from(spec: &HeaderSpec) -> Self {
        Self {
            name: spec.display_name.clone(),
            value: (!spec.secret).then(|| spec.raw.clone()),
            source: spec.source.clone(),
            secret: spec.secret,
            scope: spec.scope.to_owned(),
        }
    }
}

/// A validated set of provider and per-model extra headers.
#[derive(Debug, Clone, Default)]
pub struct HeaderSet {
    provider: BTreeMap<String, HeaderSpec>,
    models: BTreeMap<String, BTreeMap<String, HeaderSpec>>,
}

impl HeaderSet {
    /// Load and validate every configured header.
    pub fn compile(config: &TransformConfig) -> Result<Self, HeaderError> {
        let provider = compile_map(&config.headers, "provider")?;
        let mut models = BTreeMap::new();
        for (model, model_config) in &config.models {
            models.insert(model.clone(), compile_map(&model_config.headers, "model")?);
        }
        Ok(Self { provider, models })
    }

    /// Whether no headers are configured at any scope.
    pub fn is_empty(&self) -> bool {
        self.provider.is_empty() && self.models.values().all(BTreeMap::is_empty)
    }

    /// The effective headers for `model`, ready to attach to a request.
    pub fn for_model(&self, model: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for spec in self.effective(model).values() {
            headers.insert(spec.name.clone(), spec.resolved.clone());
        }
        headers
    }

    /// The redacted effective headers for `model`, sorted by name.
    pub fn info_for(&self, model: &str) -> Vec<HeaderInfo> {
        self.effective(model)
            .values()
            .map(HeaderInfo::from)
            .collect()
    }

    /// The redacted provider-level headers, sorted by name.
    pub fn provider_info(&self) -> Vec<HeaderInfo> {
        self.provider.values().map(HeaderInfo::from).collect()
    }

    /// The provider-level headers ready to attach to a catalog request.
    pub fn provider_headers(&self) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for spec in self.provider.values() {
            headers.insert(spec.name.clone(), spec.resolved.clone());
        }
        headers
    }

    fn effective(&self, model: &str) -> BTreeMap<String, HeaderSpec> {
        let mut merged = self.provider.clone();
        if let Some(overrides) = self.models.get(model) {
            for (key, spec) in overrides {
                merged.insert(key.clone(), spec.clone());
            }
        }
        merged
    }
}

fn compile_map(
    headers: &BTreeMap<String, String>,
    scope: &'static str,
) -> Result<BTreeMap<String, HeaderSpec>, HeaderError> {
    let mut compiled = BTreeMap::new();

    for (name, raw) in headers {
        let key = name.to_ascii_lowercase();
        if RESERVED.contains(&key.as_str()) {
            return Err(HeaderError::Invalid {
                name: name.clone(),
                message: "is managed by the adapter; use the adapter's own setting".to_owned(),
            });
        }

        let header_name =
            HeaderName::from_bytes(name.as_bytes()).map_err(|_| HeaderError::Invalid {
                name: name.clone(),
                message: "is not a valid HTTP header name".to_owned(),
            })?;

        let (value, source, secret) = match raw.strip_prefix("env:") {
            Some(variable) => {
                if variable.is_empty() {
                    return Err(HeaderError::Invalid {
                        name: name.clone(),
                        message: "an env: value must name an environment variable".to_owned(),
                    });
                }
                let value = std::env::var(variable).map_err(|_| HeaderError::Invalid {
                    name: name.clone(),
                    message: format!("environment variable {variable:?} is not set"),
                })?;
                (value, format!("env:{variable}"), true)
            }
            None => (raw.clone(), "inline".to_owned(), false),
        };

        let resolved = HeaderValue::from_str(&value).map_err(|_| HeaderError::Invalid {
            name: name.clone(),
            message: "is not a valid HTTP header value".to_owned(),
        })?;

        compiled.insert(
            key,
            HeaderSpec {
                name: header_name,
                display_name: name.clone(),
                raw: raw.clone(),
                source,
                secret,
                resolved,
                scope,
            },
        );
    }

    Ok(compiled)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;
    use crate::transforms::ModelTransforms;

    static NEXT_ENV: AtomicU64 = AtomicU64::new(1);

    fn env_name() -> String {
        format!(
            "RESPONDI_HEADER_TEST_{}_{}",
            std::process::id(),
            NEXT_ENV.fetch_add(1, Ordering::Relaxed)
        )
    }

    fn config(
        provider: BTreeMap<String, String>,
        model: Option<(&str, BTreeMap<String, String>)>,
    ) -> TransformConfig {
        let models = model
            .map(|(name, headers)| {
                BTreeMap::from([(
                    name.to_owned(),
                    ModelTransforms {
                        headers,
                        request_transforms: Vec::new(),
                    },
                )])
            })
            .unwrap_or_default();
        TransformConfig {
            headers: provider,
            request_transforms: Vec::new(),
            models,
        }
    }

    #[test]
    fn provider_headers_apply_to_every_model() {
        let headers = HeaderSet::compile(&config(
            BTreeMap::from([("X-Test".to_owned(), "one".to_owned())]),
            None,
        ))
        .expect("headers");

        assert_eq!(
            headers
                .for_model("a")
                .get("x-test")
                .unwrap()
                .to_str()
                .unwrap(),
            "one"
        );
        assert_eq!(
            headers
                .for_model("b")
                .get("x-test")
                .unwrap()
                .to_str()
                .unwrap(),
            "one"
        );
        assert_eq!(
            headers
                .provider_headers()
                .get("x-test")
                .unwrap()
                .to_str()
                .unwrap(),
            "one"
        );
    }

    #[test]
    fn model_headers_override_provider_headers_case_insensitively() {
        let headers = HeaderSet::compile(&config(
            BTreeMap::from([("X-Test".to_owned(), "provider".to_owned())]),
            Some((
                "m",
                BTreeMap::from([("x-test".to_owned(), "model".to_owned())]),
            )),
        ))
        .expect("headers");

        assert_eq!(
            headers
                .for_model("m")
                .get("x-test")
                .unwrap()
                .to_str()
                .unwrap(),
            "model"
        );
        let info = headers.info_for("m");
        assert_eq!(info.len(), 1);
        assert_eq!(info[0].name, "x-test");
        assert_eq!(info[0].value.as_deref(), Some("model"));
        assert_eq!(info[0].scope, "model");
        assert_eq!(
            headers
                .for_model("other")
                .get("x-test")
                .unwrap()
                .to_str()
                .unwrap(),
            "provider"
        );
    }

    #[test]
    fn env_values_are_secret_and_redacted() {
        let expected = std::env::var("PATH").expect("PATH is set in the test environment");
        let name = "PATH".to_owned();

        let headers = HeaderSet::compile(&config(
            BTreeMap::from([("X-Test".to_owned(), format!("env:{name}"))]),
            None,
        ))
        .expect("headers");

        assert_eq!(
            headers
                .for_model("m")
                .get("x-test")
                .unwrap()
                .to_str()
                .unwrap(),
            expected.as_str()
        );
        let info = headers.info_for("m");
        assert_eq!(info[0].value, None);
        assert_eq!(info[0].source, format!("env:{name}"));
        assert!(info[0].secret);
    }

    #[test]
    fn rejects_reserved_invalid_and_missing_values() {
        for (name, value) in [
            ("Authorization", "secret"),
            ("content-type", "text/plain"),
            ("bad header", "value"),
            ("X-Test", "bad\nvalue"),
        ] {
            let error = HeaderSet::compile(&config(
                BTreeMap::from([(name.to_owned(), value.to_owned())]),
                None,
            ))
            .expect_err(name);
            assert_eq!(error.name(), name);
        }

        let name = env_name();
        let error = HeaderSet::compile(&config(
            BTreeMap::from([("X-Test".to_owned(), format!("env:{name}"))]),
            None,
        ))
        .expect_err("missing env");
        assert!(error.message().contains(&name));
    }
}
