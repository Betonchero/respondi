# respondi

> Esperanto for *"to answer"*.

`respondi` is a small, local, single-purpose Rust proxy that exposes an
**OpenResponses-compatible** API and translates requests to upstream LLM
providers. The front door speaks only OpenResponses: `POST /v1/responses`
(JSON and SSE). Chat Completions, Anthropic Messages, and Gemini
`generateContent` are **upstream dialects**, never client-facing endpoints.

The project is intentionally narrow: one protocol in, many providers out.

---

## Why

- **One stable contract** for clients, independent of the model vendor.
- **Swap providers/models** without changing client code.
- **Small and auditable**: a single local process, no vendor SDKs, no UI.
- **Spec-first**: built against the OpenResponses schema and compliance suite,
  not against one provider's quirks.

---

## Scope

### v0 (the first shippable cut)

- `POST /v1/responses` with `application/json` and `text/event-stream`.
- Input: text, images, multi-turn history, system/developer messages.
- Function tools, `tool_choice`, `parallel_tool_calls`.
- Reasoning effort/summary passthrough where the upstream supports it.
- **One upstream adapter: OpenAI Chat Completions.**
- TOML configuration with environment overrides.
- Docker image: static musl build on distroless, non-root.
- Health endpoint and structured logs.

### Later

- Anthropic Messages and Gemini `generateContent` adapters.
- OpenAI Responses upstream passthrough.
- WebSocket transport (`response.create`, sequential turns, connection-local
  `store: false`).
- `previous_response_id`, `/v1/responses/compact`, and a pluggable store
  (in-memory first, PocketBase later).

### Non-goals

- Serving Chat Completions, Anthropic Messages, or Gemini `generateContent`
  on the front.
- Hosted tools (web search, file search, computer use, MCP) in v0.
- Multi-tenant auth, billing, dashboards, or a web UI.
- Being a general-purpose API gateway.

---

## Protocol in one page

OpenResponses 2026-04-24 is derived from the OpenAI Responses API. The parts
that matter for `respondi`:

- **Two HTTP operations**: `POST /v1/responses` and
  `POST /v1/responses/compact` (plus an optional WebSocket upgrade on
  `/v1/responses`).
- **Items** are the unit of context: `message`, `function_call`,
  `function_call_output`, `reasoning`, `compaction`, `item_reference`.
- **Content** is asymmetric: user content can be text/image/file/video;
  model content is text/refusal/reasoning.
- **Streaming** is semantic events with a monotonic `sequence_number`, not raw
  text. A stream must end with `response.completed`, `response.failed`, or
  `response.incomplete`.
- **`instructions` is per-request**, not a conversation-level setting. It is
  not carried over when `previous_response_id` is used, which allows swapping
  the system/developer prompt mid-conversation.
- **The response object has many required fields.** Omitting "unused" fields
  fails the official compliance schema, so the response builder always emits
  every required field with a documented default.

See the cloned spec at `../openresponses/schema/*.tsp` and the compliance
runner at `../openresponses/src/lib/compliance-tests.ts`.

---

## Architecture

```
                        client (OpenAI SDK, curl, app)
                                    │
                    POST /v1/responses  (JSON | SSE)
                                    │
┌───────────────────────────────────▼───────────────────────────────────┐
│                              respondi                                  │
│                                                                       │
│  respondi-server        axum router, auth, config, tracing, healthz    │
│        │                                                              │
│        ▼                                                              │
│  respondi-protocol      OpenResponses wire types, validation,          │
│        │                ResponseBuilder, SSE event writer              │
│        ▼                                                              │
│  respondi-ir            neutral Request / Message / Part / Tool /      │
│        │                ToolCall / Finish / Event                      │
│        ▼                                                              │
│  respondi-core          Upstream trait, assembly state machine,        │
│        │                error mapping, retries                         │
│        ▼                                                              │
│  respondi-upstream-*    OpenAI Chat (v0), Anthropic, Gemini (later)    │
└───────────────────────────────────┬───────────────────────────────────┘
                                    │
                    provider HTTP API (JSON | SSE)
```

### Crate layout

```
respondi/
  Cargo.toml                 # workspace
  rust-toolchain.toml
  rustfmt.toml
  deny.toml
  respondi.example.toml
  PROJECT.md
  TASKS.md
  README.md
  crates/
    protocol/                # respondi-protocol
    ir/                      # respondi-ir
    core/                    # respondi-core
    upstream-openai-chat/    # respondi-upstream-openai-chat
    server/                  # respondi-server (binary: respondi)
  tests/                     # integration tests + golden fixtures
  docker/
    Dockerfile
    compose.yaml
  .github/workflows/ci.yml
```

### Data flow (non-streaming)

1. axum parses `CreateResponseBody`.
2. `respondi-protocol` validates and converts it to `respondi-ir::Request`.
3. `respondi-core` picks an upstream and calls `Upstream::complete`.
4. The adapter encodes the provider request, calls it, and decodes the reply
   into `respondi-ir::Response`.
5. `ResponseBuilder` fills every required `ResponseResource` field and the
   server returns JSON.

### Data flow (streaming)

1. Same request path, but `Upstream::stream` yields neutral events:
   `Start`, `TextDelta`, `ToolCallStart/Delta/End`, `ReasoningDelta`, `Usage`,
   `Finish`, `Error`.
2. `respondi-core` runs an assembly state machine, opening/closing items and
   content parts in order.
3. `respondi-protocol` emits SSE events with `sequence_number`, ending with a
   terminal response event.
4. The body is streamed with `Body::from_stream`; nothing is fully buffered
   except the assembly state needed for the terminal snapshot.

---

## Translation policy

- **Lenient in, strict out.** Accept provider quirks; always emit a valid
  OpenResponses `ResponseResource` and valid event schemas.
- **Lossy by design, but explicit.** Unsupported request features return a
  structured `400 invalid_request` rather than being silently dropped, unless
  the field is purely informational.
- **Forward compatible.** Keep `#[serde(flatten)] extra` maps so unknown
  fields survive round-trips where possible.
- **One adapter crate per provider.** Adding a provider should not touch the
  server or the protocol crate.

### v0 OpenAI Chat mapping (summary)

| OpenResponses | Chat Completions |
|---|---|
| `instructions` | leading `system` message |
| user/system/developer message | same role message |
| assistant `function_call` item | `assistant.tool_calls[]` |
| `function_call_output` | `tool` message |
| `input_text` / `input_image` | text / `image_url` part |
| `input_file` | `400 invalid_request` in v0 |
| function `tools` / `tool_choice` | same |
| `allowed_tools` | `400 invalid_request` in v0 |
| `max_output_tokens` | `max_completion_tokens` (configurable fallback) |
| `temperature`, `top_p`, `parallel_tool_calls` | same |
| `text.format` | `response_format` |
| `reasoning.effort` | `reasoning_effort` |
| `stream` | `stream: true` + `stream_options.include_usage` |
| `previous_response_id` | `400` until the store lands |

Response mapping covers text, tool calls, usage, finish reasons
(`stop`/`length`/`content_filter`/`tool_calls`), and reasoning summaries where
the provider exposes them.

---

## Configuration

TOML, with secrets read from the environment. Example:

```toml
[server]
bind = "127.0.0.1:8080"
# Optional. If set, clients must send `Authorization: Bearer <key>`.
api_key = "env:RESPONDI_API_KEY"

[upstream]
kind = "openai-chat"
base_url = "https://api.openai.com/v1"
api_key = "env:OPENAI_API_KEY"
default_model = "gpt-4o-mini"
# Some local servers still require `max_tokens`.
max_tokens_field = "max_completion_tokens"
timeout_secs = 120

[logging]
level = "info"
format = "json"
```

Environment variables always win over the file (`RESPONDI__SERVER__BIND`,
`OPENAI_API_KEY`, etc.). The config file is mounted read-only in containers.

---

## Deployment

### Image

- Multi-stage build: `rust:*-slim` builder → `gcr.io/distroless/static-debian12:nonroot`.
- Static `x86_64-unknown-linux-musl` (or `aarch64`) binary, rustls only, no
  OpenSSL, no shell in the final image.
- Runs as UID/GID `65532` (`nonroot`), no writable filesystem, no capabilities.
- Multi-arch via `docker buildx` (`linux/amd64`, `linux/arm64`).
- Healthcheck uses the binary itself (`respondi healthcheck`) because
  distroless has no shell.

### Rootless

- `docker run --user 65532:65532 --read-only --cap-drop=ALL \
  --security-opt no-new-privileges ...`
- Compose file with `read_only: true`, `tmpfs: [/tmp]`, capabilities dropped,
  port bound to `127.0.0.1`.
- Works with Docker rootless mode, Podman, and a Kubernetes
  `securityContext` (`runAsNonRoot`, `readOnlyRootFilesystem`,
  `allowPrivilegeEscalation: false`, `capabilities.drop: ["ALL"]`).

The exact Dockerfile and compose file are part of Phase 5 in `TASKS.md`.

---

## Testing strategy

1. **Unit tests** for protocol round-trips, the response builder, and each
   adapter's request/response mapping.
2. **Golden tests** (`insta`) for serialized JSON and exact SSE event
   sequences.
3. **Integration tests** with a mock upstream (`wiremock` or a tiny axum
   server) covering non-streaming, streaming, errors, and cancellation.
4. **Official compliance suite**:
   `bun run test:compliance --base-url http://127.0.0.1:8080/v1 --api-key ...`
   filtered to the HTTP tests in v0.
5. **CI**: `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`,
   `cargo deny check`, `docker build`.

v0 targets these compliance tests: `basic-response`, `system-prompt`,
`multi-turn`, `tool-calling`, `image-input`, `assistant-phase`,
`response-output-phase-schema`, and `streaming-response`.

---

## Roadmap

| Phase | Outcome |
|---|---|
| 0 | Workspace, CI, crate skeletons |
| 1 | Protocol types + `ResponseBuilder` + SSE writer |
| 2 | Non-streaming OpenAI Chat adapter + HTTP server |
| 3 | Streaming SSE translation |
| 4 | Errors, limits, observability, hardening |
| 5 | Compliance run, Docker, docs (v0 release) |
| 6 | Anthropic Messages adapter |
| 7 | Gemini `generateContent` adapter |
| 8 | WebSocket transport |
| 9 | Store, `previous_response_id`, `/responses/compact`, PocketBase |
| 10 | Signed releases, SBOM, multi-arch publishing |

Detailed, checkable tasks live in [`TASKS.md`](TASKS.md).

---

## Success criteria

- The v0 compliance tests above pass against a real OpenAI-compatible
  upstream and against the mock.
- Every response and stream event validates against the OpenResponses schema.
- Malformed input produces a structured error, never a panic.
- The container runs non-root, read-only, with no capabilities, and exposes
  only `/v1/responses` (plus `/healthz`).
- Adding a new provider is one new crate plus a config entry.
