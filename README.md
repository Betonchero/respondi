# respondi

> Esperanto for *"to answer"*.

`respondi` is a small, local, OpenResponses-compatible gateway written in
Rust. It exposes a single client contract — OpenResponses
(`POST /v1/responses`, JSON and SSE, plus an optional WebSocket upgrade on the
same route) — and translates requests to one or more upstream providers such as
OpenAI Chat Completions, the OpenAI Responses API, the Gemini Interactions API,
or the Anthropic Messages API. Provider-specific dialects stay behind the
adapter layer, so clients never speak Chat Completions, Responses, Anthropic
Messages, or Gemini interactions directly. A client selects an upstream by
prefixing the model id, as in `openrouter/anthropic/claude-sonnet`.

## Build

Requires a stable Rust toolchain (edition 2024, MSRV 1.90).

```sh
cargo build
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

## Run

The gateway needs at least one `[upstreams.<name>]`. Start from the example:

```sh
cp respondi.example.toml respondi.toml
cargo run -p respondi-server
```

Or override the bind address:

```sh
RESPONDI_BIND=127.0.0.1:18080 cargo run -p respondi-server
```

The server exposes a health endpoint:

```sh
curl http://127.0.0.1:18080/healthz
# {"status":"ok"}
```

Send an OpenResponses request:

```sh
curl http://127.0.0.1:18080/v1/responses \
  -H 'content-type: application/json' \
  -d '{"model":"nvidia/nemotron-3.5-super-vl:free","input":"Say hello in exactly three words."}'
```

Forwards requests to an OpenAI Chat Completions, OpenAI Responses, Gemini
Interactions, or Anthropic Messages upstream and supports both JSON responses
and streaming SSE (`"stream": true`).

### WebSocket transport

The same events are also available over a persistent WebSocket at
`/v1/responses`. Send one `response.create` message per turn and read one JSON
streaming event per text frame (no `data:` prefix, no `[DONE]`). Turns on one
connection run sequentially.

```sh
websocat ws://127.0.0.1:8080/v1/responses
{"type":"response.create","model":"gpt-4o-mini","store":false,"input":"Say hello."}
```

- `stream`, `stream_options`, and `background` are rejected; the transport is
  always streaming.
- `previous_response_id` resolves against connection-local state first, then the
  configured store. A `store: false` chain can continue on the same socket
  without persistence; after a reconnect it returns
  `previous_response_not_found` unless the turn was stored.
- A failed turn is one `{"type":"error","status":...,"error":{...}}` envelope;
  the connection stays usable. A continuation failure evicts the referenced
  response id.
- Connections are capped at 60 minutes
  (`server.websocket_connection_limit_secs`); the server sends
  `websocket_connection_limit_reached` and closes. Reconnect and, when the old
  chain is gone, start a new response with the full input context.
- Setting `server.api_key` protects the upgrade handshake like any other
  request.

Upstream transport does not change: adapters always call the provider over
HTTP and stream over SSE. In particular, the Gemini Interactions API has no
WebSocket mode — its streaming is SSE — and Gemini's Live API is a different,
stateful real-time product that this gateway does not use.

### Adapter specific details

Gemini uses the Interactions API in stateless mode (`store: false`), so full
conversation history is resent on every turn. Gemini thought signatures are
carried through OpenResponses `reasoning.encrypted_content`; when the client
returns them, the adapter replays the corresponding `thought` and
`function_call` steps. If a client drops reasoning items, tool continuations
still work by sending the `function_result` alone.

Gemini's Interactions API only offers implicit caching, which matches a stable
prompt prefix. Leading system/developer messages and `instructions` are
therefore hoisted into the request-level `system_instruction`, while
system/developer messages that appear after the conversation starts are sent
positionally as `user_input` steps. This keeps `system_instruction` unchanged
when an instruction is added mid-conversation, so the cached prefix survives.

The Gemini adapter also rejects `background: true`, item references,
compaction input, and video/file input; it supports text and image content.

Anthropic Messages targets the latest API surface (Claude 5.x: Fable, Opus,
Sonnet, and Haiku). Leading `instructions` and system/developer messages are
hoisted into the top-level `system` field; later system/developer messages stay
positional as `role: "system"` turns, so adding an instruction mid-conversation
does not rewrite the cached prompt prefix. Mid-conversation system messages are
available on the Claude 5 family and Claude Opus 4.8. If an upstream rejects them,
rewrite those roles with a jq `request_transforms`
script. Anthropic's `thinking` text is a display summary, maps to `reasoning.summary`;
the opaque `signature` maps to `reasoning.encrypted_content`, and `reasoning.content` stays empty.
Redacted thinking is preserved as an opaque envelope. `reasoning.effort` maps directly to
`output_config.effort` (`low`/`medium`/`high`/`xhigh`) with adaptive thinking
and `display: "summarized"`; `text.format` maps to `output_config.format`, and
`max_tokens` is sent with a default when the request omits
`max_output_tokens`.

The OpenAI Responses adapter (`kind = "openai-responses"`) is stateless: it
sends the full input with `store: false` and never relies on OpenAI's stored
responses. `instructions`, flat function tools, `tool_choice`, sampling,
`text.format`, `reasoning.effort`, metadata, `safety_identifier`, and
`prompt_cache_key` map to the Responses fields.

Reasoning items are labelled by `upstreams.<name>.reasoning-format`. Unset, the
default, replays only raw traces and drops encrypted state. `infer` keeps the
OpenRouter-style behavior: preserve the upstream dialect verbatim in `format`
(`bedrock-openai-responses-v1`), infer one only when the blob is the sole
representation, and drop both `format: "unknown"` and a placeholder blob next
to a raw trace (DeepSeek sends `<response_id>-0`). Any other value is a fixed
dialect: the adapter stamps it on decode, ignores the provider's own `format`,
and replays a blob only when it matches. Every mode carries the minting model in
the `model` gateway extension, and encrypted replay requires it to equal the
target unless `reasoning-model-check = false` (default `true`), so a blob never
reaches a sibling model behind an aggregator. Raw traces replay to any model;
the summary is a display view and is never replayed. Under `infer`, a blob-only
item (as GPT returns, with `content: null` and no summary) still replays. With
`store: false` OpenAI returns `encrypted_content` by default; `include:
["reasoning.encrypted_content"]` remains a compatibility alias. OpenRouter's
`signature` is accepted as an alias. The adapter rejects non-zero `top_logprobs` and
`include: ["message.output_text.logprobs"]` with `invalid_request`, and it
rejects `background`, `allowed_tools`, item references, video, and file URLs.
`text.verbosity`, `reasoning.summary`, `service_tier`, and `truncation` are
accepted by the front door but are not represented in the IR, so they are not
forwarded.

## Dashboard

The binary serves an embedded operator dashboard at `/ui/`. It shows live
traffic, routing, the model catalog, store state, and redacted configuration.
It is read-only and never retains request or response bodies, headers, or
secrets.

- Static assets are public. `/ui/api/*` requires `server.api_key` when one is
  configured; the dashboard asks for it once and keeps it in `localStorage`.
- A non-loopback `server.bind` without `server.api_key` is refused at startup.
- `make ui` builds the frontend with Node and esbuild. `make build` and the
  Docker image do it automatically; a cargo-only build embeds a fallback page
  until `ui/dist` exists.
- The dashboard follows the system light/dark preference until the operator
  picks one with the spine's theme key; the choice is remembered.
- `/v1/*` and `/healthz` are unchanged.

Open `http://127.0.0.1:8080/ui/`.

## Configuration

Configuration is TOML, read from `respondi.toml` in the working directory by
default. Environment variables override the file:

| Variable | Overrides |
|---|---|
| `RESPONDI_BIND` | `server.bind` |
| `RESPONDI_API_KEY` | `server.api_key` |
| `RESPONDI_DEFAULT_MODEL` | `server.default_model` |
| `RESPONDI_SCRIPTS_DIR` | every `upstreams.*.scripts_dir` |
| `RESPONDI_CATALOG_CACHE_DIR` | `catalog.cache_dir` |
| `RESPONDI_STORE_BACKEND` | `store.backend` |
| `RESPONDI_STORE_PATH` | `store.path` |
| `RESPONDI_STORE_RETENTION` | `store.retention` |
| `RESPONDI_STORE_MAX_BYTES` | `store.max_bytes` |
| `RUST_LOG` | `logging.level` |

Secrets use `env:NAME` values so they stay out of the file:

```toml
[server]
bind = "127.0.0.1:8080"
# api_key = "env:RESPONDI_API_KEY"
# Fully qualified: clients may omit a model, but the default names its upstream.
default_model = "openrouter/liquid/lfm-3-1.7b"
max_body_bytes = 16777216
max_concurrent_requests = 64
websocket_connection_limit_secs = 3600

[upstreams.openrouter]
kind = "openai-chat"
base_url = "https://openrouter.ai/api/v1"
api_key = "env:OPENROUTER_API_KEY"
timeout_secs = 120
connect_timeout_secs = 10
retry_attempts = 2
retry_backoff_ms = 250

[upstreams.openai]
kind = "openai-chat"
base_url = "https://api.openai.com/v1"
api_key = "env:OPENAI_API_KEY"

[store]
backend = "off" # or "redb"
path = "respondi.db" # in a container, use a writable volume such as /data
retention = "7d" # "24h", "1h 30m", or "0s" for no expiry
max_bytes = 268435456

[logging]
level = "info"
format = "text" # or "json"
```

Each `[upstreams.<name>]` table is one provider. Names may not contain `/` or
whitespace, and they are the routing prefixes clients use:

- `openrouter/liquid/lfm-3-1.7b` routes to `openrouter` with the native model
  `liquid/lfm-3-1.7b`. The longest configured prefix wins, matched only at a
  `/` boundary.
- An unprefixed model such as `gpt-4o-mini` uses the default upstream. With one
  upstream, that is the only upstream; with several, set
  `server.default_model`.
- When more than one upstream is configured, responses are qualified with the
  upstream name. A response served by `openai` for `gpt-4o-mini` reports
  `"model": "openai/gpt-4o-mini"`.
- `previous_response_id` continuations keep the parent turn's upstream and native
  model unless the new request names an explicit prefix.

For Gemini, add an upstream and point the default at it:

```toml
[server]
default_model = "gemini/gemini-3.5-flash-lite"

[upstreams.gemini]
kind = "gemini-interactions"
base_url = "https://generativelanguage.googleapis.com/v1beta"
api_key = "env:GEMINI_API_KEY"
```

The Gemini adapter sends the key as `x-goog-api-key` and maps
`reasoning.effort` to `generation_config.thinking_level`, requesting thinking
summaries with `thinking_summaries = "auto"`.

For Anthropic, add an upstream and point the default at it:

```toml
[server]
default_model = "anthropic/claude-opus-5-5"

[upstreams.anthropic]
kind = "anthropic-messages"
base_url = "https://api.anthropic.com/v1"
api_key = "env:ANTHROPIC_API_KEY"
```

The adapter sends `x-api-key`, `Authorization: Bearer`, and
`anthropic-version`, so the same configuration also works with OpenRouter's
Messages endpoint (`https://openrouter.ai/api/v1`).

Two settings are specific to this adapter:

- `anthropic_version` (default `2023-06-01`) is the header value. It pins the
  API contract, not the features — a version only adds optional inputs, so new
  capabilities work under an older one. `2026-10-21` and later removed the
  sampling parameters, so the adapter stops sending `temperature` and `top_p`
  when one of those is configured.
- `anthropic_cache_control` (default `auto`) asks for automatic prompt caching:
  one top-level `cache_control` marker that the service advances over the
  conversation prefix, so each turn reads the previous one from cache. Set it
  to `off` for one-shot prompts that would only pay the cache-write premium, or
  for a legacy Bedrock integration, which rejects the top-level field.

For OpenAI's Responses API, add an upstream with that adapter:

```toml
[server]
default_model = "openai-responses/gpt-4o-mini"

[upstreams.openai-responses]
kind = "openai-responses"
base_url = "https://api.openai.com/v1"
api_key = "env:OPENAI_API_KEY"
```

The adapter calls `POST {base_url}/responses` with a bearer token. The same
configuration also works with OpenRouter's Responses endpoint
(`https://openrouter.ai/api/v1`).

### Response store

`previous_response_id` is gateway state. Set `store.backend = "redb"` to persist
turns in a single local database file; the default `off` keeps the gateway
stateless and works with a read-only filesystem.

Persistence is explicit per request: only `store: true` writes a turn. Omitted
or `store: false` never persists, and `store: true` without a configured
backend returns `400 invalid_request`. `response.store` reports whether the turn
was actually written. A `previous_response_id` that is absent, expired, or was
never stored returns `previous_response_not_found`; `/v1/responses/compact`
remains `not_implemented`.

A stored turn contains the resolved input and output items only. `instructions`,
tools, sampling parameters, metadata, and `prompt_cache_key` stay per request and
are never replayed by `previous_response_id`. On a continuation the gateway
prepends the prior input and output, then sends the new request's input and its
own instructions.

`retention` accepts duration strings and defaults to `7d`; `0s` disables expiry.
Sub-second values are rejected because expiry has one-second resolution.
`max_bytes` caps the database; the oldest turns are evicted first. The file is
plaintext local storage, so mount it on a trusted volume and treat access to it
as access to conversation history.

Requests must use `application/json` (or a `+json` media type). Transient
upstream failures (timeouts, connection errors, 408, 429, and 5xx) are retried
with linear backoff. Requests beyond `max_concurrent_requests` receive a
`too_many_requests` error. Each request gets an `x-request-id` response header,
and completion logs include the status and latency.

`websocket_connection_limit_secs` (default `3600`) is the lifetime of one
WebSocket connection; set it to `0` to disable the limit. The spec's 60-minute
cap is the default. `max_body_bytes` also caps one WebSocket message; a larger
frame is rejected at the transport layer.

### Media inputs

Images, files, and video are accepted as the OpenResponses `input_image`,
`input_file`, and `input_video` parts. The schema has no audio part, so audio is
rejected. The gateway forwards the URL or inline payload to the adapter; it
never fetches a URL itself.

`max_media_parts` (default `16`, `0` disables) caps how many media parts one
request may carry. Media URLs must be `http`, `https`, `data`, or a provider
`gs://` URI, and may not point at localhost or a private network address.
Declared `data:` MIME types are checked against the payload's magic bytes when
both are known. File parts are still limited by the adapter: `openai-chat`
rejects `input_file` and `input_video`, while Anthropic and Gemini accept
documents (and Gemini video).

With `store: true`, an inline payload larger than
`store_max_inline_media_bytes` (default `4096`) is rejected with
`400 invalid_request` before the upstream call. HTTPS URLs, provider URIs, and
small inline payloads are stored; inline media continues to work with
`store: false`. This keeps a large base64 blob out of `redb` until a
content-addressed blob store exists.

### Request transforms

Providers differ in small ways: a field name, an enum value, a wrapper object.
jq transforms rewrite the encoded request body at the last step before it is
sent upstream. Each transform has a unique `id` and exactly one of `script`
(inline) or `path` (a file, absolute or relative to `scripts_dir`).

The encoder always writes `max_completion_tokens`; providers that still require
`max_tokens` use the sample script. Ready-to-use scripts live in
[`examples/transforms/`](examples/transforms):

```toml
[upstreams.openrouter]
scripts_dir = "examples/transforms"

[[upstreams.openrouter.request_transforms]]
id = "max-tokens"
path = "max-tokens.jq"

[[upstreams.openrouter.request_transforms]]
id = "effort"
path = "deepseek-reasoning-effort.jq"
```

Model-level transforms override provider transforms with the same `id` and
append any new ones, so the most specific definition wins while provider order
is preserved:

```toml
[[upstreams.openrouter.models."deepseek-flash".request_transforms]]
id = "effort"
script = '.reasoning_effort = "max"'
```

Every script is compiled at startup, and a failing script returns a
`server_error` naming the transform. DeepSeek, for example, accepts
`reasoning_effort = "max"`, which the OpenResponses schema cannot express
directly; `deepseek-reasoning-effort.jq` maps the protocol's `xhigh` to it.

### Model catalog (`GET /v1/models`)

`GET /v1/models` is an optional extension. OpenResponses standardizes only
`POST /v1/responses` and `POST /v1/responses/compact`, so this endpoint is not
part of compliance. It uses the extended OpenAI model object popularized by
Charm Hyper, which keeps the fields clients actually use:

```json
{
  "object": "list",
  "data": [{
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
    "capabilities": {"vision": false, "tools": true, "structured_output": true},
    "reasoning": {
      "effort_levels": [{"value": "low", "display": "Low"}, {"value": "high", "display": "High"}],
      "default_effort_level": "high"
    },
    "pricing": {"input": 0.33, "output": 1.31, "cache_hit": 0.03, "cache_create": 0.0}
  }]
}
```

The catalog is aggregated from every upstream into one snapshot. Each
upstream is fetched and enriched independently, then its model ids are prefixed
with the upstream name (`openai/gpt-4o-mini`), so identical native ids on two
providers stay distinct. The catalog is built at startup and refreshed in the
background:

1. `GET {upstream.base_url}{catalog.upstream_path}` for each enabled upstream,
   if it has one.
2. Optional `catalog.transforms` (or a provider override) reshape that raw
   response.
3. The normalizer maps common fields (`context_length`, `max_model_len`,
   `inputTokenLimit`, `top_provider.max_completion_tokens`, `architecture`,
   `input_modalities`, `output_modalities`, `attachment`,
   `supported_parameters`, `reasoning`, `pricing`, and more).
4. Optional models.dev enrichment fills gaps, independently per upstream.
5. `catalog.static_models` (or a provider override) takes precedence and is
   served even when the upstream has no `/models`.
6. Per-provider filters run on the native id before it is prefixed.

```toml
[catalog]
enabled = true
refresh_secs = 3600
upstream_path = "/models"
cache_dir = "/var/cache/respondi/catalog"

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

`catalog.transforms` are compiled at startup and run on the raw upstream JSON;
a failure keeps the previous catalog. `scripts_dir` defaults to each upstream's
`scripts_dir`; [`examples/catalog/`](examples/catalog) has an OpenRouter
example. Provider settings replace the global values when present, so a
provider `include` does not merge with `catalog.include`. A provider can also
disable models.dev independently with `models_dev = { enabled = false }`.

models.dev is opt-in and MIT-licensed. `source = "catalog"` fetches about 675 KB
gzipped and includes `cost` and `reasoning_options`; `source = "models"` is
about 59 KB but has no pricing or effort levels. Set `provider` to the
models.dev provider id so lookups match upstream model ids exactly. When it is
unset and the upstream name matches a models.dev provider id, that provider is
used automatically; set it explicitly (or per upstream) when the local name
differs. Use `path` to read a pinned local snapshot instead of fetching, and
`aliases` when the upstream renames a model. The payload is fetched once and
shared, but enrichment uses each upstream's provider and mode. When `cache_dir`
is set, raw payloads are cached so restarts and offline runs keep the last good
catalog.

If `server.api_key` is set, `/v1/models` requires the same bearer token as the
other routes. Set `catalog.enabled = false` to remove the route entirely.

## Response extensions

These are gateway extensions, not part of OpenResponses compliance.

- `usage.cost_usd` is an optional number. It is computed from the catalog's
  per-million-token prices when both input and output prices are known: cached
  input uses `cache_hit` (falling back to `input`), uncached input uses `input`,
  and output uses `output`. It is omitted when the model has no known price.
- `prompt_cache_key` is forwarded unchanged to OpenAI-compatible upstreams that
  accept it. It is a best-effort implicit-cache routing hint, not a cache
  primitive. Providers that manage caching automatically may ignore it
  (Gemini Interactions and Anthropic Messages drop it). Use a request transform
  if a vendor needs the field renamed or removed; the gateway never exposes
  provider cache controls on the front door.
- Model provenance is reserved for `metadata.respondi` (a JSON object encoded as
  a string). It records `requested_model` (as the client wrote it),
  `served_model` (the provider-native id), and `upstream` (the configured name).
  The gateway only adds it when the client did not set the key.
- The catalog is scoped by upstream: `usage.cost_usd` and reasoning metadata use
  the resolved upstream's native model, not another provider's identically named
  model. A raw id shared by several upstreams has no unambiguous price.
- A reasoning item may carry `format`, naming the dialect that produced its
  `encrypted_content`, and `model`, naming the model that minted it. Both are
  gateway extensions. Raw traces (`content`) are replayed to any model.
  `upstreams.<name>.reasoning-format` controls encrypted state for the OpenAI
  Responses adapter: unset (the default) drops it, `infer` keeps a known
  per-item dialect and drops `format: "unknown"`, and any other value is a fixed
  dialect that the adapter stamps and matches. `reasoning-model-check` defaults
  to `true`, so the minting `model` must also equal the target; because the
  blob is tied to its model, it never reaches a sibling model behind an
  aggregator, and the raw trace still survives when the blob is dropped.
  Anthropic and Gemini (or a compatible gateway) accept `reasoning-format` as
  an override but keep their existing format-only replay. `signature` is accepted
  on input as an alias for `encrypted_content`. The OpenAI Chat adapter is
  text-only and never replays encrypted reasoning; it replays raw traces as
  `assistant.reasoning_content`, the field every OpenAI-compatible reasoning
  provider reads (DeepSeek, vLLM, NVIDIA NIM, SGLang) and OpenRouter's alias
  too. The Anthropic adapter resends the thinking text with its signature, the
  Gemini adapter needs only the thought signature (its summary is optional), and
  the OpenAI Responses adapter resends raw `reasoning_text` broadly and
  `encrypted_content` only under the configured policy. A vendor needing another
  spelling can rewrite the body with a jq `request_transforms` script.

## Compliance

The official [OpenResponses compliance suite](../openresponses) passes against
real upstreams:

| Test | OpenAI-compatible | Gemini Interactions | Anthropic Messages |
|---|---|---|---|
| `basic-response` | pass | pass | pass |
| `system-prompt` | pass | pass | pass |
| `multi-turn` | pass | pass | pass |
| `tool-calling` | pass | pass | pass |
| `image-input` | pass | pass | pass |
| `assistant-phase` | pass | pass | pass |
| `response-output-phase-schema` | pass | pass | pass |
| `streaming-response` | pass | pass | pass |

The OpenAI-compatible column was verified with NVIDIA NIM
(`nvidia/nemotron-3.5-super-vl-120b-a12b`); the Gemini column with
`gemini-3.5-flash-lite`; the Anthropic column through OpenRouter's Messages
endpoint (`https://openrouter.ai/api/v1`) with `nvidia/nemotron-3.5-super-vl:free`.

Run the suite against a local gateway with:

```sh
make compliance \
  BASE_URL=http://127.0.0.1:8080/v1 \
  API_KEY=test \
  MODEL=nvidia/nemotron-3.5-super-vl:free
```

Set `FILTER=streaming-response` to run one test. Override `COMPLIANCE_DIR` when
the suite is checked out somewhere other than `../openresponses`.

The HTTP and WebSocket suites also run against a deterministic mock upstream,
with no provider key, via:

```sh
make compliance-mock
```

The OpenAI Responses adapter has an opt-in smoke test that talks to OpenRouter
directly and exercises JSON, streaming, and reasoning replay:

```sh
OPENROUTER_API_KEY=... \
  cargo test -p respondi-upstream-openai-responses --test upstream \
  -- --ignored openrouter_smoke
```

Set `OPENROUTER_MODEL` to use another model.

The WebSocket transport has its own compliance cases. They need a server-side
runtime with header support on the handshake, which the suite provides when run
from Bun. Run them with a local gateway and a real upstream configured:

```sh
make compliance-ws \
  BASE_URL=http://127.0.0.1:8080/v1 \
  API_KEY=test \
  MODEL=nvidia/nemotron-3.5-super-vl:free
```

| Test | Mock | OpenAI-compatible | Gemini Interactions |
|---|---|---|---|
| `websocket-response` | pass | pass | pass |
| `websocket-sequential-responses` | pass | pass | pass |
| `websocket-continuation` | pass | pass | pass |
| `websocket-reconnect-store-false-recovery` | pass | pass | pass |
| `websocket-previous-response-not-found` | pass | pass | pass |
| `websocket-failed-continuation-evicts-cache` | pass | pass | pass |
| `websocket-compact-new-chain` | needs `/responses/compact` (compaction phase) | — | — |

The real-upstream WebSocket columns were verified with NVIDIA NIM
(`nvidia/nemotron-3.5-bolt-e4b`) and `gemini-3.5-flash-lite`: 6/6 each. Use a
fast, non-thinking model for the suite; slower reasoning models can exceed the
suite's 30-second per-request timeout even when the gateway is fine.

CI runs the mock HTTP and WebSocket cases on every push. The remaining suite
case, `websocket-compact-new-chain`, depends on `/responses/compact`, which is
still `not_implemented` until compaction is implemented.

## Docker

The image is a static musl build on distroless, running as `nonroot` (65532),
with a read-only root filesystem and no capabilities:

```sh
docker build -f docker/Dockerfile -t respondi:local .
RESPONDI_API_KEY=... docker run --rm -p 127.0.0.1:8080:8080 \
  --read-only --cap-drop=ALL --security-opt no-new-privileges \
  -e RESPONDI_API_KEY \
  respondi:local
```

The container binds `0.0.0.0`, so it refuses to start without
`RESPONDI_API_KEY` (or `server.api_key` in the mounted config).

The image includes a `HEALTHCHECK` that runs `respondi healthcheck`, so no
shell or `curl` is needed inside the container. Override the probe target with
`RESPONDI_HEALTHCHECK_URL` if the server listens somewhere other than
`127.0.0.1:8080`.

Verified with `--read-only --cap-drop=ALL --security-opt no-new-privileges`:
the container runs as `nonroot` (65532), reports healthy, and serves both JSON
and SSE `POST /v1/responses`.

Build both supported architectures with Buildx:

```sh
docker buildx build \
  --platform linux/amd64,linux/arm64 \
  -f docker/Dockerfile -t respondi:local .
```

Compose runs the same image with the hardened defaults:

```sh
OPENAI_API_KEY=... RESPONDI_API_KEY=... docker compose -f docker/compose.yaml up --build
```

The compose file enables the response store and mounts the `respondi-data`
named volume at `/data`, so `store: true` turns survive container restarts while
the root filesystem stays read-only. `/data` is owned by `65532:65532` in the
image. If the backend is enabled but its path is not writable, the server fails
at startup instead of accepting turns it cannot persist.

For a bind mount, create the directory with matching ownership:

```sh
mkdir -p ./respondi-data
sudo chown 65532:65532 ./respondi-data
docker run --rm -p 127.0.0.1:8080:8080 \
  --read-only --cap-drop=ALL --security-opt no-new-privileges \
  -e RESPONDI_STORE_BACKEND=redb \
  -e RESPONDI_STORE_PATH=/data/respondi.db \
  -v "$PWD/respondi-data:/data" \
  respondi:local
```

Back up the store by copying the single database file while the gateway is
stopped, or by snapshotting the volume. Deleting that file removes all stored
turns. On Kubernetes, use an `emptyDir` for disposable storage or a PVC for
durable storage, and set `fsGroup: 65532` so the non-root process can write it.

Podman and rootless Docker work with the same flags. For Kubernetes, use a
`securityContext` like:

```yaml
securityContext:
  runAsNonRoot: true
  runAsUser: 65532
  runAsGroup: 65532
  readOnlyRootFilesystem: true
  allowPrivilegeEscalation: false
  capabilities:
    drop: ["ALL"]
```

## License

MIT.
