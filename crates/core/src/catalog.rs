//! Canonical model catalog and upstream model-list normalization.
//!
//! The catalog is a gateway extension, not part of OpenResponses. It uses the
//! extended OpenAI model object popularized by Charm Hyper, so OpenAI SDKs can
//! still parse it while clients get limits, capabilities, reasoning levels, and
//! pricing.

use std::collections::BTreeMap;

use glob::Pattern;
use respondi_ir::Usage;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The `GET /v1/models` response envelope.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Catalog {
    /// Always `list`.
    pub object: String,
    /// The models in the catalog.
    pub data: Vec<Model>,
}

impl Catalog {
    /// Build a catalog envelope around `data`.
    pub fn new(data: Vec<Model>) -> Self {
        Self {
            object: "list".to_owned(),
            data,
        }
    }

    /// Find a model by the id used in requests.
    pub fn model(&self, id: &str) -> Option<&Model> {
        self.data.iter().find(|model| model.id == id)
    }

    /// The per-million-token prices for a model, when known.
    pub fn pricing(&self, id: &str) -> Option<&Pricing> {
        self.model(id).and_then(|model| model.pricing.as_ref())
    }

    /// The prices for an upstream's model, preferring the qualified id.
    ///
    /// A raw id is only accepted when exactly one entry carries it, because a
    /// shared native id across several upstreams has no unambiguous price.
    pub fn pricing_for(&self, upstream: &str, model: &str) -> Option<&Pricing> {
        let qualified = format!("{upstream}/{model}");
        if let Some(pricing) = self.pricing(&qualified) {
            return Some(pricing);
        }

        let mut matches = self.data.iter().filter(|entry| entry.id == model);
        let first = matches.next()?;
        matches.next().is_none().then_some(first.pricing.as_ref())?
    }
}

/// Estimate a response's cost in USD from per-million-token prices.
///
/// Requires both input and output prices; cached input falls back to the input
/// price. Returns `None` when the price is incomplete.
pub fn usage_cost_usd(usage: &Usage, pricing: &Pricing) -> Option<f64> {
    let input = pricing.input?;
    let output = pricing.output?;
    let cached = usage.cached_tokens.clamp(0, usage.input_tokens.max(0));
    let uncached = usage.input_tokens.max(0) - cached;
    let cache_hit = pricing.cache_hit.unwrap_or(input);

    // Adapters do not report cache-write tokens yet, so cache_create is not billed.
    let cost = uncached as f64 * input
        + cached as f64 * cache_hit
        + usage.output_tokens.max(0) as f64 * output;
    Some(cost / 1_000_000.0)
}

/// One model in the catalog.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Model {
    /// The id used in requests.
    pub id: String,
    /// Always `model`.
    pub object: String,
    /// Creation timestamp, or `0` when unknown.
    pub created: u64,
    /// The organization serving the model.
    pub owned_by: String,
    /// A human-readable name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// The model vendor, which may differ from `owned_by`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub producer: Option<String>,
    /// The maximum context window, in tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    /// The maximum output, in tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u64>,
    /// The input modalities the model accepts, such as `text` and `image`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub input_modalities: Vec<String>,
    /// The output modalities the model produces.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub output_modalities: Vec<String>,
    /// Whether the model accepts file attachments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachment: Option<bool>,
    /// Differentiating capabilities.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<Capabilities>,
    /// Reasoning controls, when the model supports reasoning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<Reasoning>,
    /// USD per million tokens, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pricing: Option<Pricing>,
}

impl Model {
    /// Build a model entry with the required defaults.
    pub fn new(id: impl Into<String>, owned_by: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            object: "model".to_owned(),
            created: 0,
            owned_by: owned_by.into(),
            ..Self::default()
        }
    }
}

/// Capabilities that differ between models.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Capabilities {
    /// Accepts image input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vision: Option<bool>,
    /// Supports tool calling.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<bool>,
    /// Supports structured output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structured_output: Option<bool>,
}

impl Capabilities {
    /// Whether no capability is known.
    pub fn is_empty(&self) -> bool {
        self.vision.is_none() && self.tools.is_none() && self.structured_output.is_none()
    }
}

/// Reasoning controls exposed by a model.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Reasoning {
    /// The accepted effort levels.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effort_levels: Vec<EffortLevel>,
    /// The effort level used when a request omits one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_effort_level: Option<String>,
}

/// One accepted reasoning effort level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffortLevel {
    /// The wire value, such as `high`.
    pub value: String,
    /// A human-readable label.
    pub display: String,
}

/// Per-million-token prices in USD.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Pricing {
    /// Input tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<f64>,
    /// Output tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<f64>,
    /// Cache writes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_create: Option<f64>,
    /// Cache reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_hit: Option<f64>,
}

impl Pricing {
    /// Whether no price is known.
    pub fn is_empty(&self) -> bool {
        self.input.is_none()
            && self.output.is_none()
            && self.cache_create.is_none()
            && self.cache_hit.is_none()
    }
}

/// A manually configured model. Non-`None` fields override discovered values.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StaticModel {
    /// The model id used in requests.
    pub id: String,
    /// A human-readable name.
    #[serde(default)]
    pub display_name: Option<String>,
    /// The model vendor.
    #[serde(default)]
    pub producer: Option<String>,
    /// The organization serving the model.
    #[serde(default)]
    pub owned_by: Option<String>,
    /// The maximum context window, in tokens.
    #[serde(default)]
    pub context_window: Option<u64>,
    /// The maximum output, in tokens.
    #[serde(default)]
    pub max_output_tokens: Option<u64>,
    /// The input modalities the model accepts.
    #[serde(default)]
    pub input_modalities: Vec<String>,
    /// The output modalities the model produces.
    #[serde(default)]
    pub output_modalities: Vec<String>,
    /// Whether the model accepts file attachments.
    #[serde(default)]
    pub attachment: Option<bool>,
    /// Differentiating capabilities.
    #[serde(default)]
    pub capabilities: Option<Capabilities>,
    /// Accepted reasoning effort values.
    #[serde(default)]
    pub reasoning_effort_levels: Vec<String>,
    /// The default reasoning effort value.
    #[serde(default)]
    pub default_reasoning_effort: Option<String>,
    /// Per-million-token prices in USD.
    #[serde(default)]
    pub pricing: Option<Pricing>,
}

/// Which models.dev endpoint a payload came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelsDevSource {
    /// Provider-agnostic `models.json`.
    Models,
    /// `catalog.json`, with providers and models.
    Catalog,
    /// `api.json`, keyed by provider.
    Api,
}

impl ModelsDevSource {
    /// Parse a configured source name.
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "models" => Ok(Self::Models),
            "catalog" => Ok(Self::Catalog),
            "api" => Ok(Self::Api),
            other => Err(format!(
                "unknown models.dev source {other:?}; expected models, catalog, or api"
            )),
        }
    }
}

/// How models.dev data combines with values discovered elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnrichMode {
    /// Only fill fields that are still unknown.
    Fill,
    /// Replace known fields with models.dev values.
    Override,
}

impl EnrichMode {
    /// Parse a configured mode name.
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "fill" => Ok(Self::Fill),
            "override" => Ok(Self::Override),
            other => Err(format!(
                "unknown models.dev mode {other:?}; expected fill or override"
            )),
        }
    }
}

/// A models.dev payload indexed for lookups.
#[derive(Debug, Clone, Default)]
pub struct ModelsDevData {
    provider: BTreeMap<String, Value>,
    global: BTreeMap<String, Value>,
    aliases: BTreeMap<String, String>,
    producer: Option<String>,
    vendors: BTreeMap<String, String>,
}

impl ModelsDevData {
    /// Index a raw models.dev payload.
    pub fn from_payload(
        payload: &Value,
        source: ModelsDevSource,
        provider: Option<&str>,
        aliases: BTreeMap<String, String>,
    ) -> Self {
        let mut data = Self {
            aliases,
            ..Self::default()
        };

        match source {
            ModelsDevSource::Models => {
                if let Some(models) = payload.as_object() {
                    data.global = models.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                }
            }
            ModelsDevSource::Catalog => {
                if let Some(models) = payload.get("models").and_then(Value::as_object) {
                    data.global = models.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                }
                if let Some(providers) = payload.get("providers").and_then(Value::as_object) {
                    data.vendors = vendor_names(providers);
                }
                if let Some(entry) = provider.and_then(|name| payload.get("providers")?.get(name)) {
                    data.producer = entry.get("name").and_then(Value::as_str).map(str::to_owned);
                    if let Some(models) = entry.get("models").and_then(Value::as_object) {
                        data.provider =
                            models.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                    }
                }
            }
            ModelsDevSource::Api => {
                if let Some(providers) = payload.as_object() {
                    data.vendors = vendor_names(providers);
                }
                if let Some(entry) = provider.and_then(|name| payload.get(name)) {
                    data.producer = entry.get("name").and_then(Value::as_str).map(str::to_owned);
                    if let Some(models) = entry.get("models").and_then(Value::as_object) {
                        data.provider =
                            models.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                    }
                }
                if let Some(providers) = payload.as_object() {
                    for entry in providers.values() {
                        if let Some(models) = entry.get("models").and_then(Value::as_object) {
                            for (id, model) in models {
                                data.global
                                    .entry(id.clone())
                                    .or_insert_with(|| model.clone());
                            }
                        }
                    }
                }
            }
        }

        data
    }

    /// Look up a model by its respondi id, applying aliases first.
    pub fn lookup(&self, id: &str) -> Option<&Value> {
        let key = self.aliases.get(id).map(String::as_str).unwrap_or(id);
        self.provider
            .get(key)
            .or_else(|| self.global.get(key))
            .or_else(|| self.provider.get(id))
            .or_else(|| self.global.get(id))
    }
}

/// Normalize an upstream `/models` response into canonical entries.
///
/// The envelope may be `data[]`, `models[]`, or a bare array. Unknown entries
/// are skipped rather than failing the whole list.
pub fn normalize_upstream(value: &Value, owned_by: &str) -> Vec<Model> {
    model_entries(value)
        .into_iter()
        .filter_map(|entry| normalize_model(entry, owned_by))
        .collect()
}

/// Fill missing catalog fields from a models.dev payload.
pub fn enrich_from_models_dev(models: &mut [Model], data: &ModelsDevData, mode: EnrichMode) {
    for model in models {
        let Some(entry) = data.lookup(&model.id) else {
            continue;
        };

        if let Some(name) = entry.get("name").and_then(Value::as_str) {
            set(&mut model.display_name, name.to_owned(), mode);
        }
        if let Some(value) = nested(entry, &["limit", "context"]).and_then(as_u64) {
            set(&mut model.context_window, value, mode);
        }
        if let Some(value) = nested(entry, &["limit", "output"]).and_then(as_u64) {
            set(&mut model.max_output_tokens, value, mode);
        }
        let input_modalities =
            string_list(entry, &[&["modalities", "input"], &["input_modalities"]]);
        if !input_modalities.is_empty()
            && (mode == EnrichMode::Override || model.input_modalities.is_empty())
        {
            model.input_modalities = input_modalities;
        }
        let output_modalities =
            string_list(entry, &[&["modalities", "output"], &["output_modalities"]]);
        if !output_modalities.is_empty()
            && (mode == EnrichMode::Override || model.output_modalities.is_empty())
        {
            model.output_modalities = output_modalities;
        }
        if let Some(value) = entry.get("attachment").and_then(Value::as_bool) {
            set(&mut model.attachment, value, mode);
        }

        let mut capabilities = model.capabilities.clone().unwrap_or_default();
        if let Some(value) = entry.get("tool_call").and_then(Value::as_bool) {
            set(&mut capabilities.tools, value, mode);
        }
        if let Some(value) = entry.get("structured_output").and_then(Value::as_bool) {
            set(&mut capabilities.structured_output, value, mode);
        }
        if let Some(value) = modality(entry, &[&["modalities", "input"]], "image") {
            set(&mut capabilities.vision, value, mode);
        }
        if !capabilities.is_empty() {
            model.capabilities = Some(capabilities);
        }

        if entry.get("reasoning").and_then(Value::as_bool) == Some(true) {
            let levels = effort_levels(entry);
            let mut reasoning = model.reasoning.clone().unwrap_or_default();
            if !levels.is_empty()
                && (mode == EnrichMode::Override || reasoning.effort_levels.is_empty())
            {
                reasoning.effort_levels = levels;
            }
            if !reasoning.effort_levels.is_empty() || reasoning.default_effort_level.is_some() {
                model.reasoning = Some(reasoning);
            }
        }

        if let Some(pricing) = pricing_from_cost(entry) {
            merge_pricing(&mut model.pricing, pricing, mode);
        }

        if let Some(producer) = producer_for(data, entry, &model.id) {
            set(&mut model.producer, producer, mode);
        }
    }
}

/// Overlay configured models on discovered entries.
pub fn merge_static(models: &mut Vec<Model>, statics: &[StaticModel], owned_by: &str) {
    for entry in statics {
        let model = match models.iter_mut().find(|model| model.id == entry.id) {
            Some(model) => model,
            None => {
                models.push(Model::new(
                    entry.id.clone(),
                    entry.owned_by.as_deref().unwrap_or(owned_by),
                ));
                models.last_mut().expect("just pushed")
            }
        };

        if let Some(value) = &entry.owned_by {
            model.owned_by = value.clone();
        }
        if let Some(value) = &entry.display_name {
            model.display_name = Some(value.clone());
        }
        if let Some(value) = &entry.producer {
            model.producer = Some(value.clone());
        }
        if let Some(value) = entry.context_window {
            model.context_window = Some(value);
        }
        if let Some(value) = entry.max_output_tokens {
            model.max_output_tokens = Some(value);
        }
        if !entry.input_modalities.is_empty() {
            model.input_modalities = entry.input_modalities.clone();
        }
        if !entry.output_modalities.is_empty() {
            model.output_modalities = entry.output_modalities.clone();
        }
        if let Some(value) = entry.attachment {
            model.attachment = Some(value);
        }
        if let Some(capabilities) = &entry.capabilities {
            let target = model.capabilities.get_or_insert_with(Default::default);
            if let Some(value) = capabilities.vision {
                target.vision = Some(value);
            }
            if let Some(value) = capabilities.tools {
                target.tools = Some(value);
            }
            if let Some(value) = capabilities.structured_output {
                target.structured_output = Some(value);
            }
        }
        if !entry.reasoning_effort_levels.is_empty() {
            let target = model.reasoning.get_or_insert_with(Default::default);
            target.effort_levels = entry
                .reasoning_effort_levels
                .iter()
                .map(|value| EffortLevel {
                    value: value.clone(),
                    display: display_for(value),
                })
                .collect();
        }
        if let Some(value) = &entry.default_reasoning_effort {
            model
                .reasoning
                .get_or_insert_with(Default::default)
                .default_effort_level = Some(value.clone());
        }
        if let Some(pricing) = &entry.pricing {
            merge_pricing(&mut model.pricing, pricing.clone(), EnrichMode::Override);
        }
    }
}

/// Keep models matching `include` (when non-empty) and not matching `exclude`.
pub fn filter_models(models: Vec<Model>, include: &[Pattern], exclude: &[Pattern]) -> Vec<Model> {
    models
        .into_iter()
        .filter(|model| {
            (include.is_empty() || include.iter().any(|pattern| pattern.matches(&model.id)))
                && !exclude.iter().any(|pattern| pattern.matches(&model.id))
        })
        .collect()
}

fn model_entries(value: &Value) -> Vec<&Value> {
    if let Some(data) = value.get("data").and_then(Value::as_array) {
        return data.iter().collect();
    }
    if let Some(models) = value.get("models").and_then(Value::as_array) {
        return models.iter().collect();
    }
    if let Some(array) = value.as_array() {
        return array.iter().collect();
    }
    Vec::new()
}

fn normalize_model(value: &Value, owned_by: &str) -> Option<Model> {
    let raw_id = first_string(value, &[&["id"], &["baseModelId"], &["model"], &["name"]])?;
    let id = raw_id.strip_prefix("models/").unwrap_or(&raw_id).to_owned();
    if id.is_empty() {
        return None;
    }

    let mut model = Model::new(id.clone(), owned_by);
    if let Some(value) = first_string(value, &[&["owned_by"], &["ownedBy"]]) {
        model.owned_by = value;
    }
    model.created = first_u64(value, &[&["created"], &["created_at_unix"]]).unwrap_or(0);
    model.display_name = first_string(value, &[&["display_name"], &["displayName"]])
        .or_else(|| first_string(value, &[&["name"]]).filter(|name| name != &id));
    model.context_window = first_u64(
        value,
        &[
            &["context_window"],
            &["context_length"],
            &["max_model_len"],
            &["max_input_tokens"],
            &["inputTokenLimit"],
            &["limit", "context"],
            &["top_provider", "context_length"],
        ],
    );
    model.max_output_tokens = first_u64(
        value,
        &[
            &["max_output_tokens"],
            &["max_completion_tokens"],
            &["max_tokens"],
            &["outputTokenLimit"],
            &["limit", "output"],
            &["top_provider", "max_completion_tokens"],
        ],
    );
    model.input_modalities = string_list(
        value,
        &[
            &["architecture", "input_modalities"],
            &["modalities", "input"],
            &["input_modalities"],
            &["capabilities", "input_modalities"],
        ],
    );
    model.output_modalities = string_list(
        value,
        &[
            &["architecture", "output_modalities"],
            &["modalities", "output"],
            &["output_modalities"],
            &["capabilities", "output_modalities"],
        ],
    );
    model.attachment = first_bool(
        value,
        &[
            &["attachment"],
            &["capabilities", "attachment"],
            &["supports_attachments"],
        ],
    );

    let capabilities = Capabilities {
        vision: first_bool(
            value,
            &[
                &["capabilities", "vision"],
                &["vision"],
                &["capabilities", "vision", "supported"],
            ],
        )
        .or_else(|| {
            modality(
                value,
                &[
                    &["architecture", "input_modalities"],
                    &["modalities", "input"],
                    &["input_modalities"],
                    &["capabilities", "input_modalities"],
                ],
                "image",
            )
        }),
        tools: first_bool(
            value,
            &[
                &["capabilities", "tools"],
                &["capabilities", "tool_calling"],
                &["capabilities", "tool_calling", "supported"],
                &["tool_call"],
                &["supports_tools"],
            ],
        )
        .or_else(|| array_contains(value, &["supported_parameters"], &["tools", "tool_choice"])),
        structured_output: first_bool(
            value,
            &[
                &["capabilities", "structured_output"],
                &["capabilities", "structured_outputs"],
                &["structured_output"],
            ],
        )
        .or_else(|| {
            array_contains(
                value,
                &["supported_parameters"],
                &["structured_outputs", "response_format"],
            )
        }),
    };
    if !capabilities.is_empty() {
        model.capabilities = Some(capabilities);
    }

    let reasoning_supported = matches!(value.get("reasoning"), Some(Value::Bool(true)))
        || matches!(value.get("reasoning"), Some(Value::Object(_)))
        || value.get("effort").is_some()
        || first_bool(
            value,
            &[
                &["capabilities", "reasoning"],
                &["capabilities", "reasoning", "supported"],
            ],
        ) == Some(true)
        || value.get("thinking").is_some()
        || array_contains(
            value,
            &["supported_parameters"],
            &["reasoning", "reasoning_effort"],
        ) == Some(true);
    if reasoning_supported {
        let levels = effort_levels(value);
        let default = first_string(
            value,
            &[
                &["reasoning", "default_effort_level"],
                &["reasoning", "default_effort"],
                &["effort", "default_level"],
            ],
        );
        if !levels.is_empty() || default.is_some() {
            model.reasoning = Some(Reasoning {
                effort_levels: levels,
                default_effort_level: default,
            });
        }
    }

    model.pricing = pricing_from_pricing(value);
    Some(model)
}

fn effort_levels(value: &Value) -> Vec<EffortLevel> {
    if let Some(levels) = nested(value, &["reasoning", "effort_levels"]).and_then(Value::as_array) {
        let parsed = levels
            .iter()
            .filter_map(|level| {
                let value = level.get("value").and_then(Value::as_str)?.to_owned();
                let display = level
                    .get("display")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| display_for(&value));
                Some(EffortLevel { value, display })
            })
            .collect::<Vec<_>>();
        if !parsed.is_empty() {
            return parsed;
        }
    }

    for path in [
        &["reasoning", "supported_efforts"][..],
        &["reasoning", "effort"][..],
        &["capabilities", "reasoning", "effort"][..],
        &["effort", "supported_levels"][..],
    ] {
        if let Some(levels) = nested(value, path).and_then(Value::as_array) {
            let parsed = levels
                .iter()
                .filter_map(Value::as_str)
                .map(|value| EffortLevel {
                    value: value.to_owned(),
                    display: display_for(value),
                })
                .collect::<Vec<_>>();
            if !parsed.is_empty() {
                return parsed;
            }
        }
    }

    if let Some(options) = value.get("reasoning_options").and_then(Value::as_array) {
        for option in options {
            if option.get("type").and_then(Value::as_str) != Some("effort") {
                continue;
            }
            if let Some(values) = option.get("values").and_then(Value::as_array) {
                let parsed = values
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|value| EffortLevel {
                        value: value.to_owned(),
                        display: display_for(value),
                    })
                    .collect::<Vec<_>>();
                if !parsed.is_empty() {
                    return parsed;
                }
            }
        }
    }

    Vec::new()
}

fn pricing_from_pricing(value: &Value) -> Option<Pricing> {
    let pricing = value.get("pricing").and_then(Value::as_object)?;
    let mut result = Pricing::default();

    for (key, slot) in [
        ("input", &mut result.input),
        ("output", &mut result.output),
        ("cache_create", &mut result.cache_create),
        ("cache_hit", &mut result.cache_hit),
    ] {
        if let Some(value) = pricing.get(key).and_then(as_f64) {
            *slot = Some(value);
        }
    }

    if result.input.is_none()
        && let Some(value) = pricing.get("prompt").and_then(as_f64)
    {
        result.input = Some(value * 1_000_000.0);
    }
    if result.output.is_none()
        && let Some(value) = pricing.get("completion").and_then(as_f64)
    {
        result.output = Some(value * 1_000_000.0);
    }
    if result.cache_hit.is_none()
        && let Some(value) = pricing.get("input_cache_read").and_then(as_f64)
    {
        result.cache_hit = Some(value * 1_000_000.0);
    }
    if result.cache_create.is_none()
        && let Some(value) = pricing.get("input_cache_write").and_then(as_f64)
    {
        result.cache_create = Some(value * 1_000_000.0);
    }
    if result.cache_hit.is_none()
        && let Some(value) = pricing.get("cache_read").and_then(as_f64)
    {
        result.cache_hit = Some(value);
    }
    if result.cache_create.is_none()
        && let Some(value) = pricing.get("cache_write").and_then(as_f64)
    {
        result.cache_create = Some(value);
    }

    (!result.is_empty()).then_some(result)
}

fn pricing_from_cost(value: &Value) -> Option<Pricing> {
    let cost = value.get("cost").and_then(Value::as_object)?;
    let mut result = Pricing::default();

    for (key, slot) in [
        ("input", &mut result.input),
        ("output", &mut result.output),
        ("cache_read", &mut result.cache_hit),
        ("cache_write", &mut result.cache_create),
    ] {
        if let Some(value) = cost.get(key).and_then(as_f64) {
            *slot = Some(value);
        }
    }

    (!result.is_empty()).then_some(result)
}

fn merge_pricing(target: &mut Option<Pricing>, source: Pricing, mode: EnrichMode) {
    let pricing = target.get_or_insert_with(Default::default);
    for (slot, value) in [
        (&mut pricing.input, source.input),
        (&mut pricing.output, source.output),
        (&mut pricing.cache_create, source.cache_create),
        (&mut pricing.cache_hit, source.cache_hit),
    ] {
        if let Some(value) = value
            && (mode == EnrichMode::Override || slot.is_none())
        {
            *slot = Some(value);
        }
    }
}

fn vendor_names(providers: &serde_json::Map<String, Value>) -> BTreeMap<String, String> {
    providers
        .iter()
        .filter_map(|(id, provider)| {
            let name = provider.get("name").and_then(Value::as_str)?;
            Some((id.clone(), name.to_owned()))
        })
        .collect()
}

fn producer_for(data: &ModelsDevData, entry: &Value, model_id: &str) -> Option<String> {
    let canonical = entry.get("canonical_model_id").and_then(Value::as_str);
    let namespaced = canonical.or_else(|| model_id.contains('/').then_some(model_id));
    if let Some(id) = namespaced
        && let Some(prefix) = id.split('/').next()
        && !prefix.is_empty()
    {
        return Some(
            data.vendors
                .get(prefix)
                .cloned()
                .unwrap_or_else(|| prefix.to_owned()),
        );
    }
    data.producer.clone()
}

fn set<T>(slot: &mut Option<T>, value: T, mode: EnrichMode) {
    if mode == EnrichMode::Override || slot.is_none() {
        *slot = Some(value);
    }
}

fn nested<'a>(value: &'a Value, path: &[&str]) -> Option<&'a Value> {
    let mut current = value;
    for key in path {
        current = current.get(*key)?;
    }
    Some(current)
}

fn first_string(value: &Value, paths: &[&[&str]]) -> Option<String> {
    paths.iter().find_map(|path| {
        nested(value, path)
            .and_then(Value::as_str)
            .map(str::to_owned)
    })
}

fn first_u64(value: &Value, paths: &[&[&str]]) -> Option<u64> {
    paths
        .iter()
        .find_map(|path| nested(value, path).and_then(as_u64))
}

fn first_bool(value: &Value, paths: &[&[&str]]) -> Option<bool> {
    paths
        .iter()
        .find_map(|path| nested(value, path).and_then(Value::as_bool))
}

fn string_list(value: &Value, paths: &[&[&str]]) -> Vec<String> {
    for path in paths {
        let Some(items) = nested(value, path).and_then(Value::as_array) else {
            continue;
        };
        let list = items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if !list.is_empty() {
            return list;
        }
    }
    Vec::new()
}

fn as_u64(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_i64().and_then(|value| u64::try_from(value).ok()))
        .or_else(|| {
            value
                .as_f64()
                .filter(|value| value.is_finite() && *value >= 0.0)
                .map(|value| value as u64)
        })
        .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
}

fn as_f64(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
}

fn modality(value: &Value, paths: &[&[&str]], wanted: &str) -> Option<bool> {
    paths.iter().find_map(|path| {
        nested(value, path).and_then(Value::as_array).map(|items| {
            items.iter().filter_map(Value::as_str).any(|item| {
                item == wanted
                    || item
                        .strip_prefix(wanted)
                        .is_some_and(|rest| rest.starts_with('/'))
            })
        })
    })
}

fn array_contains(value: &Value, path: &[&str], wanted: &[&str]) -> Option<bool> {
    let items = nested(value, path)?.as_array()?;
    Some(
        items
            .iter()
            .filter_map(Value::as_str)
            .any(|item| wanted.contains(&item)),
    )
}

fn display_for(value: &str) -> String {
    match value {
        "none" => "None".to_owned(),
        "minimal" => "Minimal".to_owned(),
        "low" => "Low".to_owned(),
        "medium" => "Medium".to_owned(),
        "high" => "High".to_owned(),
        "xhigh" => "XHigh".to_owned(),
        "max" => "Max".to_owned(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect(),
                None => String::new(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn normalizes_openai_models() {
        let payload = json!({
            "object": "list",
            "data": [{
                "id": "gpt-4o",
                "object": "model",
                "created": 1715367049,
                "owned_by": "openai"
            }]
        });

        let models = normalize_upstream(&payload, "respondi");
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "gpt-4o");
        assert_eq!(models[0].object, "model");
        assert_eq!(models[0].created, 1715367049);
        assert_eq!(models[0].owned_by, "openai");
        assert!(models[0].display_name.is_none());
        assert!(models[0].context_window.is_none());
    }

    #[test]
    fn normalizes_openrouter_models() {
        let payload = json!({
            "data": [{
                "id": "thinkingmachines/inkling-2-small:free",
                "name": "Thinking Machines: Inkling 2 Small (free)",
                "created": 1794261847,
                "context_length": 1048576,
                "architecture": {
                    "input_modalities": ["text", "image"],
                    "output_modalities": ["text"]
                },
                "attachment": true,
                "pricing": {
                    "prompt": "0.000003",
                    "completion": "0.000015",
                    "input_cache_read": "0.0000003"
                },
                "top_provider": {
                    "context_length": 1048576,
                    "max_completion_tokens": 131072
                },
                "supported_parameters": ["tools", "reasoning_effort"],
                "reasoning": {
                    "supported_efforts": ["max", "high", "medium", "low", "minimal"],
                    "default_effort": "high"
                }
            }]
        });

        let models = normalize_upstream(&payload, "respondi");
        let model = &models[0];
        assert_eq!(
            model.display_name.as_deref(),
            Some("Thinking Machines: Inkling 2 Small (free)")
        );
        assert_eq!(model.context_window, Some(1048576));
        assert_eq!(model.max_output_tokens, Some(131072));
        assert_eq!(
            model.capabilities.as_ref().and_then(|c| c.vision),
            Some(true)
        );
        assert_eq!(
            model.capabilities.as_ref().and_then(|c| c.tools),
            Some(true)
        );
        assert_eq!(model.input_modalities, ["text", "image"]);
        assert_eq!(model.output_modalities, ["text"]);
        assert_eq!(model.attachment, Some(true));

        let reasoning = model.reasoning.as_ref().expect("reasoning");
        assert_eq!(reasoning.default_effort_level.as_deref(), Some("high"));
        assert_eq!(
            reasoning
                .effort_levels
                .iter()
                .map(|l| l.value.as_str())
                .collect::<Vec<_>>(),
            ["max", "high", "medium", "low", "minimal"]
        );

        let pricing = model.pricing.as_ref().expect("pricing");
        assert_eq!(pricing.input, Some(3.0));
        assert_eq!(pricing.output, Some(15.0));
        assert_eq!(pricing.cache_hit, Some(0.3));
    }

    #[test]
    fn normalizes_gemini_models() {
        let payload = json!({
            "models": [{
                "name": "models/gemini-2.5-pro",
                "baseModelId": "gemini-2.5-pro",
                "displayName": "Gemini 2.5 Pro",
                "inputTokenLimit": 1048576,
                "outputTokenLimit": 65536,
                "supportedGenerationMethods": ["generateContent"]
            }]
        });

        let models = normalize_upstream(&payload, "respondi");
        assert_eq!(models[0].id, "gemini-2.5-pro");
        assert_eq!(models[0].display_name.as_deref(), Some("Gemini 2.5 Pro"));
        assert_eq!(models[0].context_window, Some(1048576));
        assert_eq!(models[0].max_output_tokens, Some(65536));
    }

    #[test]
    fn normalizes_anthropic_models() {
        let payload = json!({
            "data": [{
                "type": "model",
                "id": "claude-sonnet-4-5",
                "display_name": "Claude Sonnet 4.5",
                "created_at": "2025-09-29T00:00:00Z",
                "max_input_tokens": 200000,
                "max_tokens": 64000,
                "capabilities": {
                    "vision": {"supported": true},
                    "tool_calling": {"supported": true}
                }
            }]
        });

        let models = normalize_upstream(&payload, "respondi");
        let model = &models[0];
        assert_eq!(model.display_name.as_deref(), Some("Claude Sonnet 4.5"));
        assert_eq!(model.context_window, Some(200000));
        assert_eq!(model.max_output_tokens, Some(64000));
        assert_eq!(
            model.capabilities.as_ref().and_then(|c| c.vision),
            Some(true)
        );
        assert_eq!(
            model.capabilities.as_ref().and_then(|c| c.tools),
            Some(true)
        );
    }

    #[test]
    fn normalizes_vllm_models() {
        let payload = json!({
            "data": [{
                "id": "meta-llama/Llama-3.1-8B",
                "max_model_len": 131072
            }]
        });

        let models = normalize_upstream(&payload, "respondi");
        assert_eq!(models[0].context_window, Some(131072));
    }

    #[test]
    fn models_dev_fills_missing_fields() {
        let payload = json!({
            "providers": {
                "deepseek": {
                    "name": "DeepSeek",
                    "models": {
                        "deepseek-flash": {
                            "id": "deepseek-flash",
                            "name": "DeepSeek Flash",
                            "limit": {"context": 1000000, "output": 384000},
                            "modalities": {"input": ["text"], "output": ["text"]},
                            "attachment": true,
                            "tool_call": true,
                            "structured_output": true,
                            "reasoning": true,
                            "reasoning_options": [{"type": "effort", "values": ["none", "low", "high", "max"]}],
                            "cost": {"input": 0.33, "output": 1.31, "cache_read": 0.03, "cache_write": 0.0},
                            "canonical_model_id": "deepseek/deepseek-v4.1-flash"
                        }
                    }
                }
            },
            "models": {}
        });
        let data = ModelsDevData::from_payload(
            &payload,
            ModelsDevSource::Catalog,
            Some("deepseek"),
            BTreeMap::new(),
        );
        let mut models = vec![Model::new("deepseek-flash", "respondi")];

        enrich_from_models_dev(&mut models, &data, EnrichMode::Fill);

        let model = &models[0];
        assert_eq!(model.display_name.as_deref(), Some("DeepSeek Flash"));
        assert_eq!(model.producer.as_deref(), Some("DeepSeek"));
        assert_eq!(model.context_window, Some(1000000));
        assert_eq!(model.max_output_tokens, Some(384000));
        assert_eq!(
            model.capabilities.as_ref().and_then(|c| c.vision),
            Some(false)
        );
        assert_eq!(
            model.capabilities.as_ref().and_then(|c| c.tools),
            Some(true)
        );
        assert_eq!(model.input_modalities, ["text"]);
        assert_eq!(model.output_modalities, ["text"]);
        assert_eq!(model.attachment, Some(true));
        assert_eq!(
            model.reasoning.as_ref().map(|r| r.effort_levels.len()),
            Some(4)
        );
        assert_eq!(model.pricing.as_ref().and_then(|p| p.input), Some(0.33));
        assert_eq!(model.pricing.as_ref().and_then(|p| p.cache_hit), Some(0.03));
    }

    #[test]
    fn models_dev_aliases_are_used() {
        let payload = json!({
            "deepseek/deepseek-v4.1-flash": {"name": "DeepSeek V4.1 Flash"}
        });
        let aliases = BTreeMap::from([(
            "deepseek-flash".to_owned(),
            "deepseek/deepseek-v4.1-flash".to_owned(),
        )]);
        let data = ModelsDevData::from_payload(&payload, ModelsDevSource::Models, None, aliases);
        let mut models = vec![Model::new("deepseek-flash", "respondi")];

        enrich_from_models_dev(&mut models, &data, EnrichMode::Fill);
        assert_eq!(
            models[0].display_name.as_deref(),
            Some("DeepSeek V4.1 Flash")
        );
    }

    #[test]
    fn models_dev_producer_uses_canonical_vendor_not_aggregator() {
        let payload = json!({
            "providers": {
                "anthropic": {"name": "Anthropic", "models": {}},
                "openrouter": {
                    "name": "OpenRouter",
                    "models": {
                        "anthropic/claude-fable-5.2": {
                            "id": "anthropic/claude-fable-5.2",
                            "name": "Claude Fable 5.2",
                            "canonical_model_id": "anthropic/claude-fable-5-2"
                        }
                    }
                }
            },
            "models": {}
        });
        let data = ModelsDevData::from_payload(
            &payload,
            ModelsDevSource::Catalog,
            Some("openrouter"),
            BTreeMap::new(),
        );
        let mut models = vec![Model::new("anthropic/claude-fable-5.2", "respondi")];

        enrich_from_models_dev(&mut models, &data, EnrichMode::Fill);
        assert_eq!(models[0].producer.as_deref(), Some("Anthropic"));
    }

    #[test]
    fn static_models_override_and_add() {
        let mut models = vec![Model::new("existing", "upstream")];
        let statics = vec![
            StaticModel {
                id: "existing".to_owned(),
                display_name: Some("Existing".to_owned()),
                context_window: Some(4096),
                input_modalities: vec!["text".to_owned(), "image".to_owned()],
                output_modalities: vec!["text".to_owned()],
                attachment: Some(true),
                reasoning_effort_levels: vec!["low".to_owned(), "high".to_owned()],
                ..StaticModel::default()
            },
            StaticModel {
                id: "added".to_owned(),
                owned_by: Some("me".to_owned()),
                ..StaticModel::default()
            },
        ];

        merge_static(&mut models, &statics, "respondi");

        assert_eq!(models.len(), 2);
        assert_eq!(models[0].display_name.as_deref(), Some("Existing"));
        assert_eq!(models[0].context_window, Some(4096));
        assert_eq!(models[0].input_modalities, ["text", "image"]);
        assert_eq!(models[0].output_modalities, ["text"]);
        assert_eq!(models[0].attachment, Some(true));
        assert_eq!(
            models[0].reasoning.as_ref().map(|r| r
                .effort_levels
                .iter()
                .map(|l| l.value.as_str())
                .collect::<Vec<_>>()),
            Some(vec!["low", "high"])
        );
        assert_eq!(models[1].id, "added");
        assert_eq!(models[1].owned_by, "me");
    }

    #[test]
    fn normalizes_deepseek_models() {
        let payload = json!({
            "object": "list",
            "data": [{
                "id": "deepseek-flash",
                "object": "model",
                "owned_by": "deepseek",
                "name": "DeepSeek-V4.1-Flash",
                "context_window": 1048576,
                "max_output_tokens": 393216,
                "input_modalities": ["text", "image"],
                "output_modalities": ["text"],
                "effort": {
                    "supported_levels": ["low", "high", "max"],
                    "default_level": "high"
                }
            }]
        });

        let models = normalize_upstream(&payload, "respondi");
        let model = &models[0];
        assert_eq!(model.display_name.as_deref(), Some("DeepSeek-V4.1-Flash"));
        assert_eq!(model.context_window, Some(1048576));
        assert_eq!(model.max_output_tokens, Some(393216));
        assert_eq!(
            model.capabilities.as_ref().and_then(|c| c.vision),
            Some(true)
        );

        let reasoning = model.reasoning.as_ref().expect("reasoning");
        assert_eq!(reasoning.default_effort_level.as_deref(), Some("high"));
        assert_eq!(
            reasoning
                .effort_levels
                .iter()
                .map(|level| level.value.as_str())
                .collect::<Vec<_>>(),
            ["low", "high", "max"]
        );
    }

    #[test]
    fn example_catalog_transform_compiles_and_normalizes() {
        use std::path::Path;

        use crate::transforms::{RawTransforms, Transform};

        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/catalog/openrouter-models.jq");
        let script = std::fs::read_to_string(&path).expect("script");
        let transforms = RawTransforms::compile(
            &[Transform {
                id: "openrouter".to_owned(),
                script: Some(script),
                path: None,
            }],
            Path::new(""),
        )
        .expect("compile");

        let payload = json!({
            "data": [{
                "id": "acme/model",
                "name": "Acme Model",
                "context_length": 128000,
                "top_provider": {"max_completion_tokens": 4096},
                "architecture": {"input_modalities": ["text", "image"]},
                "supported_parameters": ["tools"],
                "reasoning": {"supported_efforts": ["low", "high"], "default_effort": "high"},
                "pricing": {"prompt": "0.000001", "completion": "0.000002"}
            }]
        });

        let shaped = transforms.apply(payload).expect("apply");
        let models = normalize_upstream(&shaped, "respondi");
        let model = &models[0];
        assert_eq!(model.display_name.as_deref(), Some("Acme Model"));
        assert_eq!(model.context_window, Some(128000));
        assert_eq!(model.max_output_tokens, Some(4096));
        assert_eq!(
            model.capabilities.as_ref().and_then(|c| c.vision),
            Some(true)
        );
        assert_eq!(
            model.capabilities.as_ref().and_then(|c| c.tools),
            Some(true)
        );
        assert_eq!(model.pricing.as_ref().and_then(|p| p.input), Some(1.0));
        assert_eq!(
            model.reasoning.as_ref().map(|r| r.effort_levels.len()),
            Some(2)
        );
    }

    #[test]
    fn filters_include_then_exclude() {
        let models = vec![
            Model::new("gpt-4o", "x"),
            Model::new("text-embedding-3-large", "x"),
            Model::new("gpt-4o-mini", "x"),
        ];
        let include = vec![Pattern::new("gpt-*").expect("pattern")];
        let exclude = vec![Pattern::new("*-embedding-*").expect("pattern")];

        let filtered = filter_models(models, &include, &exclude);
        assert_eq!(
            filtered.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["gpt-4o", "gpt-4o-mini"]
        );
    }

    #[test]
    fn prices_cached_and_uncached_input() {
        let pricing = Pricing {
            input: Some(1.0),
            output: Some(2.0),
            cache_create: None,
            cache_hit: Some(0.25),
        };
        let usage = Usage {
            input_tokens: 1_000_000,
            output_tokens: 500_000,
            total_tokens: 1_500_000,
            cached_tokens: 400_000,
            reasoning_tokens: 100_000,
        };

        let cost = usage_cost_usd(&usage, &pricing).expect("cost");
        assert!((cost - 1.7).abs() < 1e-12);
    }

    #[test]
    fn cached_input_falls_back_to_the_input_price() {
        let pricing = Pricing {
            input: Some(1.0),
            output: Some(2.0),
            cache_create: None,
            cache_hit: None,
        };
        let usage = Usage {
            input_tokens: 1_000_000,
            output_tokens: 0,
            total_tokens: 1_000_000,
            cached_tokens: 250_000,
            reasoning_tokens: 0,
        };

        let cost = usage_cost_usd(&usage, &pricing).expect("cost");
        assert!((cost - 1.0).abs() < 1e-12);
    }

    #[test]
    fn omits_cost_when_input_or_output_price_is_missing() {
        let usage = Usage::default();
        assert_eq!(
            usage_cost_usd(
                &usage,
                &Pricing {
                    input: Some(1.0),
                    ..Pricing::default()
                }
            ),
            None
        );
        assert_eq!(
            usage_cost_usd(
                &usage,
                &Pricing {
                    output: Some(1.0),
                    ..Pricing::default()
                }
            ),
            None
        );
    }

    #[test]
    fn minimal_usage_costs_zero_when_priced() {
        let pricing = Pricing {
            input: Some(1.0),
            output: Some(2.0),
            ..Pricing::default()
        };
        assert_eq!(usage_cost_usd(&Usage::default(), &pricing), Some(0.0));
    }

    #[test]
    fn catalog_pricing_looks_up_known_models_only() {
        let mut model = Model::new("priced", "respondi");
        model.pricing = Some(Pricing {
            input: Some(1.0),
            output: Some(2.0),
            ..Pricing::default()
        });
        let catalog = Catalog::new(vec![model]);

        assert!(catalog.pricing("priced").is_some());
        assert!(catalog.pricing("missing").is_none());
    }

    fn priced(id: &str, input: f64) -> Model {
        let mut model = Model::new(id, "respondi");
        model.pricing = Some(Pricing {
            input: Some(input),
            output: Some(input * 2.0),
            ..Pricing::default()
        });
        model
    }

    #[test]
    fn pricing_for_prefers_the_qualified_model_id() {
        let catalog = Catalog::new(vec![
            priced("alpha/shared", 1.0),
            priced("beta/shared", 2.0),
        ]);

        assert_eq!(
            catalog
                .pricing_for("alpha", "shared")
                .and_then(|pricing| pricing.input),
            Some(1.0)
        );
        assert_eq!(
            catalog
                .pricing_for("beta", "shared")
                .and_then(|pricing| pricing.input),
            Some(2.0)
        );
    }

    #[test]
    fn pricing_for_falls_back_to_an_unambiguous_raw_id() {
        let catalog = Catalog::new(vec![priced("shared", 1.0)]);

        assert_eq!(
            catalog
                .pricing_for("alpha", "shared")
                .and_then(|pricing| pricing.input),
            Some(1.0)
        );
    }

    #[test]
    fn pricing_for_rejects_an_ambiguous_raw_id() {
        let catalog = Catalog::new(vec![priced("shared", 1.0), priced("shared", 2.0)]);

        assert!(catalog.pricing_for("alpha", "shared").is_none());
    }

    #[test]
    fn pricing_for_returns_none_for_unknown_models() {
        let catalog = Catalog::new(vec![priced("alpha/known", 1.0)]);

        assert!(catalog.pricing_for("alpha", "missing").is_none());
    }
}
