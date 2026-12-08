//! jq-based request transforms applied just before an upstream call.
//!
//! Transforms are named so a model-level transform can replace a provider-level
//! transform with the same id. Remaining provider transforms keep their order,
//! and model-only transforms are appended.
//!
//! Scripts may be written inline or loaded from `scripts_dir`. Every program is
//! validated at startup; a failing transform returns a server error that names
//! the transform.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use jaq_core::load::{Arena, File, Loader};
use jaq_core::{Compiler, Ctx, Vars, data, unwrap_valr};
use jaq_json::Val;
use serde::Deserialize;
use serde_json::Value;

use crate::error::UpstreamError;

/// A single named jq transform.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Transform {
    /// The identifier used to override a provider transform at the model level.
    pub id: String,
    /// An inline jq program.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// A jq file, absolute or relative to `scripts_dir`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// Provider-level request transforms and headers plus per-model overrides.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct TransformConfig {
    /// Extra HTTP headers applied to every model.
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// Transforms applied to every model.
    #[serde(default)]
    pub request_transforms: Vec<Transform>,
    /// Model-specific transforms and headers, keyed by model name.
    #[serde(default)]
    pub models: BTreeMap<String, ModelTransforms>,
}

/// Transforms and headers for a single model.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ModelTransforms {
    /// Extra HTTP headers that override or extend the provider-level headers.
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// Transforms that override or extend the provider-level transforms.
    #[serde(default)]
    pub request_transforms: Vec<Transform>,
}

/// A failure while loading, validating, or running a transform.
#[derive(Debug, Clone, thiserror::Error)]
pub enum TransformError {
    /// The transform could not be loaded or compiled.
    #[error("transform {name:?}: {message}")]
    Invalid {
        /// The transform id.
        name: String,
        /// A human-readable explanation.
        message: String,
    },
    /// The transform failed while running.
    #[error("transform {name:?} failed: {message}")]
    Runtime {
        /// The transform id.
        name: String,
        /// A human-readable explanation.
        message: String,
    },
}

impl TransformError {
    /// The transform id.
    pub fn name(&self) -> &str {
        match self {
            Self::Invalid { name, .. } | Self::Runtime { name, .. } => name,
        }
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        match self {
            Self::Invalid { message, .. } | Self::Runtime { message, .. } => message,
        }
    }
}

/// A transform after loading its script from an inline value or a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedTransform {
    /// The identifier used to override a provider transform at the model level.
    pub id: String,
    /// Where the script came from, such as `inline` or `file:path`.
    pub source: String,
    /// The jq program.
    pub script: String,
}

/// A validated set of provider and model transforms.
#[derive(Debug, Clone, Default)]
pub struct Transforms {
    provider: Vec<ResolvedTransform>,
    models: BTreeMap<String, Vec<ResolvedTransform>>,
}

impl Transforms {
    /// Load and validate every configured transform.
    pub fn compile(config: &TransformConfig, scripts_dir: &Path) -> Result<Self, TransformError> {
        let provider = resolve_all(&config.request_transforms, scripts_dir)?;

        let mut models = BTreeMap::new();
        for (model, model_config) in &config.models {
            let resolved = resolve_all(&model_config.request_transforms, scripts_dir)?;
            models.insert(model.clone(), resolved);
        }

        Ok(Self { provider, models })
    }

    /// Apply the effective transforms for `model` to an encoded request body.
    pub fn apply(&self, model: &str, value: Value) -> Result<Value, TransformError> {
        let mut value = value;
        for transform in self.effective_refs(model) {
            value = run_object(transform, value)?;
        }
        Ok(value)
    }

    /// The transforms that run for `model`, in apply order.
    pub fn effective(&self, model: &str) -> Vec<ResolvedTransform> {
        self.effective_refs(model).into_iter().cloned().collect()
    }

    fn effective_refs(&self, model: &str) -> Vec<&ResolvedTransform> {
        let mut merged: Vec<&ResolvedTransform> = self.provider.iter().collect();
        if let Some(overrides) = self.models.get(model) {
            for transform in overrides {
                match merged
                    .iter_mut()
                    .find(|existing| existing.id == transform.id)
                {
                    Some(existing) => *existing = transform,
                    None => merged.push(transform),
                }
            }
        }
        merged
    }
}

/// An ordered set of transforms applied to a raw JSON document.
///
/// Unlike request transforms, the output may be an array or any other JSON
/// value, which is useful for reshaping an upstream `/models` response.
#[derive(Debug, Clone, Default)]
pub struct RawTransforms {
    transforms: Vec<ResolvedTransform>,
}

impl RawTransforms {
    /// Load and validate every configured transform.
    pub fn compile(transforms: &[Transform], scripts_dir: &Path) -> Result<Self, TransformError> {
        Ok(Self {
            transforms: resolve_all(transforms, scripts_dir)?,
        })
    }

    /// Apply the transforms in order.
    pub fn apply(&self, value: Value) -> Result<Value, TransformError> {
        let mut value = value;
        for transform in &self.transforms {
            value = run(transform, value)?;
        }
        Ok(value)
    }
}

impl From<TransformError> for UpstreamError {
    fn from(error: TransformError) -> Self {
        Self::Transform {
            name: error.name().to_owned(),
            message: error.message().to_owned(),
        }
    }
}

fn resolve_all(
    transforms: &[Transform],
    scripts_dir: &Path,
) -> Result<Vec<ResolvedTransform>, TransformError> {
    let mut seen = HashSet::new();
    let mut resolved = Vec::with_capacity(transforms.len());

    for transform in transforms {
        if transform.id.trim().is_empty() {
            return Err(TransformError::Invalid {
                name: transform.id.clone(),
                message: "id must not be empty".to_owned(),
            });
        }
        if !seen.insert(transform.id.clone()) {
            return Err(TransformError::Invalid {
                name: transform.id.clone(),
                message: "duplicate id in the same scope".to_owned(),
            });
        }

        let transform = resolve(transform, scripts_dir)?;
        validate(&transform)?;
        resolved.push(transform);
    }

    Ok(resolved)
}

fn resolve(transform: &Transform, scripts_dir: &Path) -> Result<ResolvedTransform, TransformError> {
    let (script, source) = match (&transform.script, &transform.path) {
        (Some(script), None) => (script.clone(), "inline".to_owned()),
        (None, Some(path)) => {
            let full_path = if Path::new(path).is_absolute() {
                PathBuf::from(path)
            } else {
                scripts_dir.join(path)
            };
            let script =
                std::fs::read_to_string(&full_path).map_err(|error| TransformError::Invalid {
                    name: transform.id.clone(),
                    message: format!("could not read {}: {error}", full_path.display()),
                })?;
            (script, format!("file:{path}"))
        }
        _ => {
            return Err(TransformError::Invalid {
                name: transform.id.clone(),
                message: "set exactly one of `script` or `path`".to_owned(),
            });
        }
    };

    Ok(ResolvedTransform {
        id: transform.id.clone(),
        source,
        script,
    })
}

fn validate(transform: &ResolvedTransform) -> Result<(), TransformError> {
    with_filter(&transform.script, |_| ()).map_err(|message| TransformError::Invalid {
        name: transform.id.clone(),
        message: format!("{} ({})", message, transform.source),
    })
}

fn run_object(transform: &ResolvedTransform, value: Value) -> Result<Value, TransformError> {
    let value = run(transform, value)?;
    if !value.is_object() {
        return Err(runtime(transform, "expected object output"));
    }
    Ok(value)
}

fn run(transform: &ResolvedTransform, value: Value) -> Result<Value, TransformError> {
    let input: Val = serde_json::from_value(value).map_err(|error| TransformError::Runtime {
        name: transform.id.clone(),
        message: error.to_string(),
    })?;

    let output = with_filter(&transform.script, |filter| {
        let ctx = Ctx::<data::JustLut<Val>>::new(&filter.lut, Vars::new([]));
        let mut out = filter.id.run((ctx, input)).map(unwrap_valr);
        out.next()
    })
    .map_err(|message| TransformError::Runtime {
        name: transform.id.clone(),
        message,
    })?;

    match output {
        Some(Ok(value)) => to_json(transform, value),
        Some(Err(error)) => Err(runtime(transform, format!("{error:?}"))),
        None => Err(runtime(transform, "produced no output")),
    }
}

fn runtime(transform: &ResolvedTransform, message: impl Into<String>) -> TransformError {
    TransformError::Runtime {
        name: transform.id.clone(),
        message: message.into(),
    }
}

fn with_filter<R>(
    program: &str,
    f: impl FnOnce(&jaq_core::Filter<data::JustLut<Val>>) -> R,
) -> Result<R, String> {
    let defs = jaq_core::defs()
        .chain(jaq_std::defs())
        .chain(jaq_json::defs());
    let funs = jaq_core::funs()
        .chain(jaq_std::funs())
        .chain(jaq_json::funs());
    let loader = Loader::new(defs);
    let arena = Arena::default();
    let file = File {
        code: program,
        path: (),
    };
    let modules = loader
        .load(&arena, file)
        .map_err(|errors| format!("{errors:?}"))?;
    let filter = Compiler::default()
        .with_funs(funs)
        .compile(modules)
        .map_err(|errors| format!("{errors:?}"))?;
    Ok(f(&filter))
}

fn to_json(transform: &ResolvedTransform, value: Val) -> Result<Value, TransformError> {
    let mut bytes = Vec::new();
    jaq_json::write::write(&mut bytes, &jaq_json::write::Pp::default(), 0, &value)
        .map_err(|error| runtime(transform, error.to_string()))?;
    serde_json::from_slice(&bytes).map_err(|error| runtime(transform, error.to_string()))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::json;

    use super::*;

    fn inline(id: &str, script: &str) -> Transform {
        Transform {
            id: id.to_owned(),
            script: Some(script.to_owned()),
            path: None,
        }
    }

    fn config(
        transforms: Vec<Transform>,
        models: BTreeMap<String, ModelTransforms>,
    ) -> TransformConfig {
        TransformConfig {
            headers: BTreeMap::new(),
            request_transforms: transforms,
            models,
        }
    }

    #[test]
    fn applies_provider_transforms_in_order() {
        let transforms = Transforms::compile(
            &config(
                vec![
                    inline("add", r#".extra = "one""#),
                    inline("remove", "del(.model)"),
                ],
                BTreeMap::new(),
            ),
            Path::new(""),
        )
        .expect("transforms");

        let output = transforms
            .apply("m", json!({"model": "m", "stream": false}))
            .expect("apply");
        assert_eq!(output, json!({"stream": false, "extra": "one"}));
    }

    #[test]
    fn model_transforms_override_by_id_and_append() {
        let transforms = Transforms::compile(
            &config(
                vec![
                    inline("effort", r#".reasoning_effort = "high""#),
                    inline("keep", r#".kept = true"#),
                ],
                BTreeMap::from([(
                    "deepseek-flash".to_owned(),
                    ModelTransforms {
                        headers: BTreeMap::new(),
                        request_transforms: vec![
                            inline("effort", r#".reasoning_effort = "max""#),
                            inline("add", r#".added = true"#),
                        ],
                    },
                )]),
            ),
            Path::new(""),
        )
        .expect("transforms");

        let output = transforms
            .apply("deepseek-flash", json!({"model": "deepseek-flash"}))
            .expect("apply");
        assert_eq!(
            output,
            json!({
                "model": "deepseek-flash",
                "reasoning_effort": "max",
                "kept": true,
                "added": true,
            })
        );

        let output = transforms
            .apply("other", json!({"model": "other"}))
            .expect("apply");
        assert_eq!(
            output,
            json!({"model": "other", "reasoning_effort": "high", "kept": true})
        );

        let effective = transforms.effective("deepseek-flash");
        let ids: Vec<&str> = effective
            .iter()
            .map(|transform| transform.id.as_str())
            .collect();
        assert_eq!(ids, ["effort", "keep", "add"]);
        assert_eq!(effective[0].script, r#".reasoning_effort = "max""#);
        assert_eq!(transforms.effective("other").len(), 2);
    }

    #[test]
    fn rejects_invalid_programs_at_compile_time() {
        let error = Transforms::compile(
            &config(vec![inline("broken", "this is not jq")], BTreeMap::new()),
            Path::new(""),
        )
        .expect_err("error");
        assert!(matches!(error, TransformError::Invalid { name, .. } if name == "broken"));
    }

    #[test]
    fn rejects_duplicate_ids_in_the_same_scope() {
        let error = Transforms::compile(
            &config(
                vec![inline("same", "."), inline("same", ".")],
                BTreeMap::new(),
            ),
            Path::new(""),
        )
        .expect_err("error");
        assert!(matches!(error, TransformError::Invalid { name, .. } if name == "same"));
    }

    #[test]
    fn requires_exactly_one_source() {
        let error = Transforms::compile(
            &config(
                vec![Transform {
                    id: "missing".to_owned(),
                    script: None,
                    path: None,
                }],
                BTreeMap::new(),
            ),
            Path::new(""),
        )
        .expect_err("error");
        assert!(matches!(error, TransformError::Invalid { name, .. } if name == "missing"));
    }

    #[test]
    fn rejects_non_object_output() {
        let transforms = Transforms::compile(
            &config(vec![inline("list", "[.]")], BTreeMap::new()),
            Path::new(""),
        )
        .expect("transforms");
        assert!(matches!(
            transforms.apply("m", json!({})),
            Err(TransformError::Runtime { .. })
        ));
    }

    #[test]
    fn loads_scripts_relative_to_scripts_dir() {
        let dir = std::env::temp_dir().join(format!("respondi-transforms-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("effort.jq");
        std::fs::write(&path, r#".reasoning_effort = "max""#).expect("write");

        let transforms = Transforms::compile(
            &config(
                vec![Transform {
                    id: "effort".to_owned(),
                    script: None,
                    path: Some("effort.jq".to_owned()),
                }],
                BTreeMap::new(),
            ),
            &dir,
        )
        .expect("transforms");

        let output = transforms.apply("m", json!({"model": "m"})).expect("apply");
        assert_eq!(output, json!({"model": "m", "reasoning_effort": "max"}));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn raw_transforms_allow_non_object_output() {
        let transforms = RawTransforms::compile(
            &[inline("entries", ".data | map({id: .id})")],
            Path::new(""),
        )
        .expect("raw transforms");

        let output = transforms
            .apply(json!({"data": [{"id": "a"}, {"id": "b"}]}))
            .expect("apply");
        assert_eq!(output, json!([{"id": "a"}, {"id": "b"}]));
    }

    #[test]
    fn example_transforms_compile_and_work() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/transforms");
        let mut examples = Vec::new();
        for entry in std::fs::read_dir(&dir).expect("examples dir") {
            let path = entry.expect("entry").path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("jq") {
                continue;
            }
            examples.push(Transform {
                id: path
                    .file_stem()
                    .expect("stem")
                    .to_string_lossy()
                    .into_owned(),
                script: None,
                path: Some(path.display().to_string()),
            });
        }
        assert!(!examples.is_empty());
        Transforms::compile(&config(examples, BTreeMap::new()), Path::new(""))
            .expect("examples compile");

        let max_tokens = Transforms::compile(
            &config(
                vec![Transform {
                    id: "max-tokens".to_owned(),
                    script: None,
                    path: Some(dir.join("max-tokens.jq").display().to_string()),
                }],
                BTreeMap::new(),
            ),
            Path::new(""),
        )
        .expect("max-tokens");
        let output = max_tokens
            .apply("m", json!({"max_completion_tokens": 32}))
            .expect("apply");
        assert_eq!(output, json!({"max_tokens": 32}));

        let effort = Transforms::compile(
            &config(
                vec![Transform {
                    id: "deepseek-reasoning-effort".to_owned(),
                    script: None,
                    path: Some(
                        dir.join("deepseek-reasoning-effort.jq")
                            .display()
                            .to_string(),
                    ),
                }],
                BTreeMap::new(),
            ),
            Path::new(""),
        )
        .expect("effort");
        let output = effort
            .apply("m", json!({"reasoning_effort": "xhigh"}))
            .expect("apply");
        assert_eq!(output, json!({"reasoning_effort": "max"}));
    }
}
