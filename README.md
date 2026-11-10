# respondi

> Esperanto for *"to answer"*.

`respondi` is a small, local, OpenResponses-compatible gateway written in
Rust. It is designed to expose a single client contract — OpenResponses
(`POST /v1/responses`, JSON and SSE) — and translate requests to upstream
providers such as OpenAI Chat Completions. Provider-specific dialects stay
behind the adapter layer, so clients never speak Chat Completions, Anthropic
Messages, or Gemini `generateContent` directly.

## Build

Requires a stable Rust toolchain (edition 2024, MSRV 1.85).

```sh
cargo build
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

## Run

```sh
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
  -d '{"model":"gpt-4o-mini","input":"Say hello in exactly three words."}'
```

v0 forwards requests to an OpenAI Chat Completions upstream and supports both
JSON responses and streaming SSE (`"stream": true`).

Response storage is not implemented yet, so `previous_response_id` returns
`previous_response_not_found`, and `POST /v1/responses/compact` returns
`not_implemented`. `store` is accepted for schema compatibility but responses
are not persisted. WebSocket transport and `/responses/compact` are deferred.

## Configuration

Configuration is TOML, read from `respondi.toml` in the working directory by
default. Environment variables override the file:

| Variable | Overrides |
|---|---|
| `RESPONDI_BIND` | `server.bind` |
| `RESPONDI_SCRIPTS_DIR` | `upstream.scripts_dir` |
| `RUST_LOG` | `logging.level` |

Secrets use `env:NAME` values so they stay out of the file:

```toml
[server]
bind = "127.0.0.1:8080"
# api_key = "env:RESPONDI_API_KEY"
max_body_bytes = 16777216
max_concurrent_requests = 64

[upstream]
kind = "openai-chat"
base_url = "https://api.openai.com/v1"
api_key = "env:OPENAI_API_KEY"
default_model = "gpt-4o-mini"
timeout_secs = 120
connect_timeout_secs = 10
retry_attempts = 2
retry_backoff_ms = 250

[logging]
level = "info"
format = "text" # or "json"
```

Requests must use `application/json` (or a `+json` media type). Transient
upstream failures (timeouts, connection errors, 408, 429, and 5xx) are retried
with linear backoff. Requests beyond `max_concurrent_requests` receive a
`too_many_requests` error. Each request gets an `x-request-id` response header,
and completion logs include the status and latency.

### Request transforms

Providers differ in small ways: a field name, an enum value, a wrapper object.
jq transforms rewrite the encoded request body at the last step before it is
sent upstream. Each transform has a unique `id` and exactly one of `script`
(inline) or `path` (a file, absolute or relative to `scripts_dir`).

The encoder always writes `max_completion_tokens`; providers that still require
`max_tokens` use the sample script. Ready-to-use scripts live in
[`examples/transforms/`](examples/transforms):

```toml
[upstream]
scripts_dir = "examples/transforms"

[[upstream.request_transforms]]
id = "max-tokens"
path = "max-tokens.jq"

[[upstream.request_transforms]]
id = "effort"
path = "deepseek-reasoning-effort.jq"
```

Model-level transforms override provider transforms with the same `id` and
append any new ones, so the most specific definition wins while provider order
is preserved:

```toml
[[upstream.models."deepseek-flash".request_transforms]]
id = "effort"
script = '.reasoning_effort = "max"'
```

Every script is compiled at startup, and a failing script returns a
`server_error` naming the transform. DeepSeek, for example, accepts
`reasoning_effort = "max"`, which the OpenResponses schema cannot express
directly; `deepseek-reasoning-effort.jq` maps the protocol's `xhigh` to it.

## Compliance

The official [OpenResponses compliance suite](../openresponses) passes against
a real OpenAI-compatible upstream (NVIDIA NIM,
`nvidia/nemotron-3.5-super-vl-120b-a12b`):

| Test | Result |
|---|---|
| `basic-response` | pass |
| `system-prompt` | pass |
| `multi-turn` | pass |
| `tool-calling` | pass |
| `image-input` | pass |
| `assistant-phase` | pass |
| `response-output-phase-schema` | pass |
| `streaming-response` | pass |

Run the suite against a local gateway with:

```sh
make compliance \
  BASE_URL=http://127.0.0.1:8080/v1 \
  API_KEY=test \
  MODEL=gpt-4o-mini
```

Set `FILTER=streaming-response` to run one test. Override `COMPLIANCE_DIR` when
the suite is checked out somewhere other than `../openresponses`.

The same eight HTTP tests run against a deterministic mock upstream, with no
provider key, via:

```sh
make compliance-mock
```

CI runs that target on every push. The remaining suite cases cover WebSocket
transport and `/responses/compact`, which v0 defers; they fail by design with
`not_implemented` or a refused WebSocket connection.

## Docker

The image is a static musl build on distroless, running as `nonroot` (65532),
with a read-only root filesystem and no capabilities:

```sh
docker build -f docker/Dockerfile -t respondi:local .
docker run --rm -p 127.0.0.1:8080:8080 \
  --read-only --cap-drop=ALL --security-opt no-new-privileges \
  respondi:local
```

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
OPENAI_API_KEY=... docker compose -f docker/compose.yaml up --build
```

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
