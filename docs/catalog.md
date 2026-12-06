# Model catalog

`GET /v1/models` is an optional extension. OpenResponses standardizes only
`POST /v1/responses` and `POST /v1/responses/compact`, so this endpoint is not
part of compliance. Set `catalog.enabled = false` to remove the route.

If `server.api_key` is set, `/v1/models` requires the same bearer token as the
other `/v1/*` routes.

## Response shape

The endpoint returns an OpenAI-shaped list using the extended model object
popularized by Charm Hyper. It keeps the fields clients use:

```json
{
  "object": "list",
  "data": [
    {
      "id": "openrouter/deepseek-flash",
      "object": "model",
      "created": 0,
      "owned_by": "respondi",
      "display_name": "DeepSeek Flash",
      "producer": "DeepSeek",
      "context_window": 1000000,
      "max_output_tokens": 384000,
      "input_modalities": ["text", "image"],
      "output_modalities": ["text"],
      "attachment": true,
      "capabilities": {
        "vision": false,
        "tools": true,
        "structured_output": true
      },
      "reasoning": {
        "effort_levels": [
          {"value": "low", "display": "Low"},
          {"value": "high", "display": "High"}
        ],
        "default_effort_level": "high"
      },
      "pricing": {
        "input": 0.33,
        "output": 1.31,
        "cache_hit": 0.03,
        "cache_create": 0.0
      }
    }
  ]
}
```

Every model id is prefixed with its upstream name, so identical native ids on
two providers stay distinct. The catalog is scoped by upstream: cost and
reasoning metadata use the resolved upstream's native model, not another
provider's identically named model.

## Aggregation pipeline

The catalog is built at startup and refreshed in the background:

1. `GET {upstream.base_url}{catalog.upstream_path}` for each enabled upstream
   that has a model-list endpoint.
2. Optional `catalog.transforms` (or a provider override) reshape the raw
   response.
3. The normalizer maps common fields: `context_length`, `max_model_len`,
   `inputTokenLimit`, `top_provider.max_completion_tokens`, `architecture`,
   `input_modalities`, `output_modalities`, `attachment`,
   `supported_parameters`, `reasoning`, `pricing`, and more.
4. Optional models.dev enrichment fills gaps, independently per upstream.
5. `catalog.static_models` (or a provider override) takes precedence and is
   served even when the upstream has no `/models`.
6. Per-provider filters run on the native id before it is prefixed.

`catalog.transforms` are compiled at startup and run on the raw upstream JSON.
A failure keeps the previous catalog. `scripts_dir` defaults to each upstream's
`scripts_dir`; [`examples/catalog/`](../examples/catalog) has an OpenRouter
example.

## Configuration

```toml
[catalog]
enabled = true
refresh_secs = 3600
fetch_timeout_secs = 10
upstream_path = "/models"
cache_dir = "/var/cache/respondi/catalog"
owned_by = "respondi"

[[catalog.transforms]]
id = "openrouter"
path = "openrouter-models.jq"

[[catalog.static_models]]
id = "deepseek-flash"
display_name = "DeepSeek Flash"
context_window = 1000000
max_output_tokens = 384000
reasoning_effort_levels = ["none", "low", "high", "max"]
default_reasoning_effort = "high"

[catalog.models_dev]
enabled = true
source = "catalog"
provider = "deepseek"
refresh_secs = 86400
mode = "fill"

[catalog.providers.openrouter]
# enabled = false leaves this upstream out of the catalog entirely.
# These replace the global include/exclude, static_models, and transforms.
include = ["anthropic/*", "openai/*"]
exclude = ["*-embedding"]
models_dev = { provider = "openrouter", mode = "override" }
```

Provider settings replace the global values when present, so a provider
`include` does not merge with `catalog.include`. A provider can disable
models.dev independently with `models_dev = { enabled = false }`.

## Static models

`static_models` entries always override discovered values and are served even
when the upstream has no model-list endpoint. A static entry can set the id,
display name, producer, context window, output limit, input/output modalities,
attachment support, reasoning effort levels and default, capabilities, and
pricing.

A global `[[catalog.static_models]]` entry is not assigned to one upstream. It
is merged into every enabled upstream before ids are prefixed. With upstreams
`openai` and `openrouter`, the example above advertises
`openai/deepseek-flash` and `openrouter/deepseek-flash`. The entry only affects
the catalog; routing still uses `server.default_model` or an explicit
`<upstream>/<model>` prefix.

To attach a static entry to one upstream, put it under
`[catalog.providers.<name>.static_models]`. Use the provider-native id without
the upstream prefix:

```toml
[[catalog.providers.openrouter.static_models]]
id = "deepseek-flash"
display_name = "DeepSeek Flash"
context_window = 1000000
max_output_tokens = 384000
reasoning_effort_levels = ["none", "low", "high", "max"]
default_reasoning_effort = "high"
```

That entry appears as `openrouter/deepseek-flash` and does not appear under any
other upstream. `catalog.providers.<name>.static_models` replaces the global
list for that upstream.

## models.dev enrichment

models.dev is opt-in and MIT-licensed.

- `source = "catalog"` fetches about 675 KB gzipped and includes `cost` and
  `reasoning_options`.
- `source = "models"` is about 59 KB but has no pricing or effort levels.
- `source = "api"` is also accepted.

Set `provider` to the models.dev provider id so lookups match upstream model
ids exactly. When it is unset and the upstream name matches a models.dev
provider id, that provider is used automatically. Set it explicitly (or per
upstream) when the local name differs.

Use `path` to read a pinned local snapshot instead of fetching, and `aliases`
when the upstream renames a model. The payload is fetched once and shared, but
enrichment uses each upstream's provider and mode.

`mode = "fill"` keeps discovered values and fills gaps. `mode = "override"`
prefers models.dev. When `cache_dir` is set, raw payloads are cached so restarts
and offline runs keep the last good catalog.

## Filters and per-provider overrides

`include` and `exclude` are glob patterns on the provider-native model id.
`include` is applied first; an empty include includes everything. Excludes are
applied after includes.

A `[catalog.providers.<name>]` block must name a configured upstream. It may set:

- `enabled = false` to leave that upstream out;
- `include` / `exclude` to replace the global filters;
- `static_models` to replace the global static entries;
- `transforms` to replace the global catalog transforms;
- `models_dev` with `enabled`, `provider`, and `mode`.

## Cache directory

When `catalog.cache_dir` is set, raw payloads are cached to disk. Restarts and
offline runs keep the last good catalog instead of starting empty. The
environment variable `RESPONDI_CATALOG_CACHE_DIR` overrides the directory.

## Cost reporting

The catalog price feeds the optional `usage.cost_usd` response extension. Cached
input uses `cache_hit` with a fallback to `input`, uncached input uses `input`,
and output uses `output`. A raw id shared by several upstreams has no
unambiguous price; the catalog is scoped by the resolved upstream.
