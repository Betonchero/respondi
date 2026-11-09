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
max_tokens_field = "max_completion_tokens"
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

## Docker

The image is a static musl build on distroless, running as `nonroot`:

```sh
docker build -f docker/Dockerfile -t respondi:local .
docker run --rm -p 127.0.0.1:8080:8080 \
  --read-only --cap-drop=ALL --security-opt no-new-privileges \
  respondi:local
```

Compose runs the same image with a read-only root filesystem, dropped
capabilities, and the port bound to loopback:

```sh
OPENAI_API_KEY=... docker compose -f docker/compose.yaml up --build
```

## License

MIT.
