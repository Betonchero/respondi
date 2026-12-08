# respondi

> Esperanto for *"to answer"*.

`respondi` is a small, local, OpenResponses-compatible gateway written in Rust.
It exposes one client contract, OpenResponses, and translates requests to one
or more upstream LLM providers. OpenAI Chat Completions, the OpenAI Responses
API, Anthropic Messages, and Gemini Interactions stay behind the adapter layer,
so clients never speak a provider dialect directly. A client selects an upstream
by prefixing the model id, as in `openrouter/anthropic/claude-sonnet`.

The project is intentionally narrow: one protocol in, many providers out.

## Why

- One stable contract for clients, independent of the model vendor.
- Swap providers or models without changing client code.
- Small and auditable: one local process, no vendor SDKs, no hosted control
  plane.
- Spec-first: built against the OpenResponses schema and its compliance suite,
  not against one provider's quirks.

## Working today

- `POST /v1/responses` with JSON, Server-Sent Events, and an optional WebSocket
  upgrade on the same route.
- Text, images, files, video, multi-turn history, system/developer messages,
  and reasoning effort/summary passthrough where the upstream supports them.
- Function tools, `tool_choice`, `parallel_tool_calls`, and tool-result
  continuations.
- Upstream adapters for OpenAI Chat Completions, the OpenAI Responses API,
  Anthropic Messages, and Gemini Interactions.
- Gateway-owned `previous_response_id` backed by an optional `redb` store;
  persistence is opt-in per request with `store: true`.
- TOML configuration with environment overrides, per-upstream and per-model jq
  request transforms and extra HTTP headers, and an optional `GET /v1/models`
  catalog extension.
- Opt-in request/response body logging in a separate `redb` file, with a
  dashboard inspector that replays stored transforms.
- A read-only operator dashboard at `/ui/`, health checks, structured logs,
  in-process metrics, and request IDs.
- A static musl Docker image on distroless: non-root, read-only root filesystem,
  no capabilities, with an optional writable `/data` volume for the store.

Compaction and `POST /v1/responses/compact` are the only deferred protocol
features.

## Container image

Multi-arch images are published to GitHub Container Registry on `v*` tags:

```sh
docker pull ghcr.io/betonchero/respondi:latest
docker pull ghcr.io/betonchero/respondi:v0.4.0
```

Docker selects `linux/amd64` or `linux/arm64` from the manifest.

Package page: [respondi on GHCR](https://github.com/Betonchero/respondi/pkgs/container/respondi)

## Build

Requires a stable Rust toolchain (edition 2024, MSRV 1.90).

```sh
cargo build
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

`make build` also builds the embedded dashboard first.

## Run

The gateway needs at least one `[upstreams.<name>]`. Start from the example:

```sh
cp respondi.example.toml respondi.toml
cargo run -p respondi-server
```

A minimal configuration:

```toml
[server]
bind = "127.0.0.1:8080"
default_model = "openai/gpt-4o-mini"

[upstreams.openai]
kind = "openai-chat"
base_url = "https://api.openai.com/v1"
api_key = "env:OPENAI_API_KEY"

[logging]
level = "info"
format = "text"
```

Health endpoint:

```sh
curl http://127.0.0.1:8080/healthz
# {"status":"ok"}
```

Send an OpenResponses request:

```sh
curl http://127.0.0.1:8080/v1/responses \
  -H 'content-type: application/json' \
  -d '{"model":"gpt-4o-mini","input":"Say hello in exactly three words."}'
```

Stream the same request:

```sh
curl -N http://127.0.0.1:8080/v1/responses \
  -H 'content-type: application/json' \
  -d '{"model":"gpt-4o-mini","input":"Hello","stream":true}'
```

### WebSocket

The same events are available over a persistent WebSocket at `/v1/responses`.
Send one `response.create` message per turn and read one JSON event per text
frame. Turns on one connection run sequentially.

```sh
websocat ws://127.0.0.1:8080/v1/responses
{"type":"response.create","model":"gpt-4o-mini","store":false,"input":"Say hello."}
```

### Dashboard

The binary serves a read-only operator dashboard at `http://127.0.0.1:8080/ui/`.
It shows live traffic, routing, the catalog, store state, and redacted
configuration. Build the frontend with `make ui`.

## Endpoints

| Endpoint | Purpose |
|---|---|
| `POST /v1/responses` | Create a response (JSON or SSE). |
| `GET /v1/responses` | WebSocket upgrade for the same protocol. |
| `POST /v1/responses/compact` | Deferred; returns `not_implemented`. |
| `GET /v1/models` | Optional model catalog extension. |
| `GET /healthz` | Liveness check. |
| `GET /ui/` | Embedded operator dashboard. |

## Documentation

| Document | Contents |
|---|---|
| [docs/architecture.md](docs/architecture.md) | Crates, boundaries, data flows, translation policy, adding a provider. |
| [docs/api.md](docs/api.md) | HTTP, SSE, and WebSocket contract; errors, limits, extensions. |
| [docs/configuration.md](docs/configuration.md) | Full TOML and environment configuration reference. |
| [docs/upstreams.md](docs/upstreams.md) | Adapter behavior and provider mapping tables. |
| [docs/transforms.md](docs/transforms.md) | How jq request transforms run, order, and precedence. |
| [docs/request-headers.md](docs/request-headers.md) | Per-upstream and per-model extra HTTP headers. |
| [docs/request-logging.md](docs/request-logging.md) | Opt-in request/response body logging and the dashboard inspector. |
| [docs/reasoning.md](docs/reasoning.md) | Reasoning fields, provenance, replay, and prompt caching. |
| [docs/media.md](docs/media.md) | Image, file, and video inputs; limits and store safety. |
| [docs/persistence.md](docs/persistence.md) | `previous_response_id` and the optional `redb` store. |
| [docs/catalog.md](docs/catalog.md) | The `GET /v1/models` catalog extension. |
| [docs/deployment.md](docs/deployment.md) | Docker, Compose, rootless, and Kubernetes. |
| [docs/operations.md](docs/operations.md) | Dashboard, health, logs, metrics, and request IDs. |
| [docs/testing.md](docs/testing.md) | Unit, integration, mock, and compliance tests. |

## License

MIT.
