# TASKS

Implementation plan for `respondi`, broken into phases. Each task is a
checkbox; each phase ends with an **Acceptance** line. Phases 0–5 are v0;
6–10 are post-v0.

Conventions:

- TDD: write the failing test first where practical.
- Every phase must leave `cargo fmt --check`, `cargo clippy -- -D warnings`,
  and `cargo test` green.
- No phase is "done" without its acceptance check.

---

## Phase 0 — Bootstrap

**Goal:** an empty but real workspace that builds, tests, lints, and ships a
container.

- [x] Create workspace `Cargo.toml` with members:
      `crates/protocol`, `crates/ir`, `crates/core`,
      `crates/upstream-openai-chat`, `crates/server`.
- [x] Add `rust-toolchain.toml` (stable, edition 2024, MSRV documented).
- [x] Add `rustfmt.toml`, `.gitignore`, `.dockerignore`, `deny.toml`.
- [x] Create crate skeletons with `lib.rs` / `main.rs` and a smoke test each.
- [x] Add `respondi-server` binary that starts, logs, and serves `/healthz`.
- [x] Add `respondi.example.toml` with the final config shape.
- [x] Add `README.md` with build/run/test quickstart.
- [x] Add `LICENSE` (MIT).
- [x] CI: fmt, clippy, test, deny.
- [x] CI: build the Docker image (smoke).
- [x] Add `docker/Dockerfile` (multi-stage musl + distroless).
- [x] Add `docker/compose.yaml` (rootless-friendly, read-only).

**Acceptance:** `cargo test` passes; `docker build` produces an image that
serves `/healthz`. **Done:** image is ~5.7 MB, runs as `nonroot:nonroot`,
serves `/healthz` with a read-only rootfs and dropped capabilities.

---

## Phase 1 — Protocol types and response builder

**Goal:** the OpenResponses wire model is fully represented and always
serializes to a schema-valid response.

### Request

- [ ] `CreateResponseBody` with all fields from `schema/responses.tsp`.
- [ ] `#[serde(flatten)] extra` for forward compatibility.
- [ ] `ItemParam` union: `item_reference`, `reasoning`, `compaction`,
      `message` (user/system/developer/assistant), `function_call`,
      `function_call_output`.
- [ ] `ContentPart` input/output/refusal/summary/reasoning variants.
- [ ] Assistant `phase` (`commentary` / `final_answer`).
- [ ] Tools: `FunctionToolParam`; `tool_choice` variants including
      `allowed_tools`.
- [ ] `ReasoningParam`, `TextParam`, `TextFormatParam`, `MetadataParam`.
- [ ] Validation errors as structured `invalid_request`.

### Response

- [ ] `ResponseResource` with **every required field**.
- [ ] `ItemField`: `message`, `function_call`, `function_call_output`,
      `reasoning`, `compaction`.
- [ ] `Usage` and token detail structs.
- [ ] `ResponseBuilder` with documented defaults for every required field.
- [ ] Status/finish mapping: `completed`, `incomplete`, `failed`.
- [ ] `incomplete_details.reason` mapping (`max_output_tokens`,
      `content_filter`, native).
- [ ] `Error` object and error payload types.

### Events

- [ ] `StreamingEvent` enum covering all 24 event types.
- [ ] Per-response monotonic `sequence_number`.
- [ ] SSE writer: `event: <type>\ndata: <json>\n\n`.
- [ ] Optional `[DONE]` handling.
- [ ] Terminal-event guarantee helper.

### Tests

- [ ] Serde round-trip fixtures for request, response, and every event.
- [ ] Required-field completeness test (builder output validates against the
      official Zod/JSON schema or a Rust mirror of it).
- [ ] Golden SSE framing tests.
- [ ] Empty/minimal request → valid response.

**Acceptance:** all protocol fixtures validate against the OpenResponses
schema; a fixed response built by `ResponseBuilder` passes the response
schema.

---

## Phase 2 — Neutral IR and non-streaming OpenAI Chat

**Goal:** `POST /v1/responses` works end-to-end, non-streaming, against an
OpenAI Chat Completions upstream.

### IR

- [ ] `ir::Request`, `ir::Response`, `ir::Message`, `ir::Part`,
      `ir::Tool`, `ir::ToolCall`, `ir::Finish`, `ir::Usage`.
- [ ] Conversion from `protocol::CreateResponseBody` to `ir::Request`.
- [ ] Conversion from `ir::Response` to `protocol::ResponseResource`.

### Core

- [ ] `Upstream` trait (`complete`, `stream`).
- [ ] `UpstreamError` and mapping to OpenResponses errors.
- [ ] Provider selection / routing (v0: single upstream).
- [ ] Request IDs (`resp_`, `msg_`, `fc_`, `rs_` with ULID/UUID).

### OpenAI Chat adapter

- [ ] Request encoder: messages, tool calls/results, tools, tool choice,
      sampling params, `response_format`, `reasoning_effort`, stream options.
- [ ] Response decoder: text, tool calls, usage, finish reasons.
- [ ] `max_tokens` vs `max_completion_tokens` config switch.
- [ ] `input_file` and `allowed_tools` return `400 invalid_request` in v0.
- [ ] `previous_response_id` non-null returns `400` until Phase 9.

### Server

- [ ] axum app: `POST /v1/responses`, `GET /healthz`.
- [ ] Config loader (TOML + env overrides).
- [ ] Optional client auth (`Authorization: Bearer`).
- [ ] Upstream auth from config/env.
- [ ] Request body size limit and JSON error responses.
- [ ] `tracing` with request IDs.

### Tests

- [ ] Golden request-encoding tests.
- [ ] Golden response-decoding tests (text, tool calls, usage, finish).
- [ ] `wiremock` upstream: happy path, 4xx, 5xx, timeout.
- [ ] Integration: HTTP 200 + schema-valid JSON.

**Acceptance:** official compliance tests `basic-response`, `system-prompt`,
`multi-turn`, `tool-calling`, `image-input`, `assistant-phase`, and
`response-output-phase-schema` pass.

---

## Phase 3 — Streaming SSE

**Goal:** `stream: true` translates upstream SSE into the OpenResponses event
sequence.

- [ ] Upstream SSE decoder (`eventsource-stream` or hand-rolled).
- [ ] Neutral event stream from the adapter:
      `Start`, `TextDelta`, `ToolCallStart/Delta/End`, `ReasoningDelta`,
      `Usage`, `Finish`, `Error`.
- [ ] Assembly state machine keyed by upstream item/tool index.
- [ ] Event order:
      `response.created` → `response.in_progress` → item/part/delta events →
      terminal event.
- [ ] Text lifecycle:
      `output_item.added`, `content_part.added`, `output_text.delta`,
      `output_text.done`, `content_part.done`, `output_item.done`.
- [ ] Tool-call lifecycle:
      `output_item.added`, `function_call_arguments.delta`,
      `function_call_arguments.done`, `output_item.done`.
- [ ] Reasoning summary lifecycle (when the upstream provides it).
- [ ] Interleaved text/tool calls handled in open order.
- [ ] Usage captured from the final chunk (`stream_options.include_usage`).
- [ ] Terminal snapshot assembled with full `ResponseResource`.
- [ ] Client disconnect cancels the upstream request.
- [ ] Mid-stream upstream error → `error` event then `response.failed`.
- [ ] `[DONE]` optional and tolerated.

### Tests

- [ ] Golden event sequences: text only, tool calls, text + tool calls,
      reasoning, incomplete, failed.
- [ ] Sequence numbers strictly increasing.
- [ ] Terminal event always present.
- [ ] Integration streaming test through the mock upstream.

**Acceptance:** official compliance test `streaming-response` passes; every
emitted event validates against the event schemas.

---

## Phase 4 — Errors, limits, and hardening

**Goal:** predictable behavior under bad input and bad upstreams.

- [ ] HTTP error mapping: `invalid_request` 400, `not_found` 404,
      `too_many_requests` 429, `server_error`/`model_error` 500.
- [ ] Streaming error mapping (same codes, `error` + `response.failed`).
- [ ] Upstream error body translation (never leak stack traces).
- [ ] Timeouts (connect, total) and configurable retry policy.
- [ ] Concurrency limit and graceful shutdown.
- [ ] Body size limits; reject non-JSON content types.
- [ ] Validation: model required for upstream calls, numeric ranges,
      unknown enum values.
- [ ] Explicit responses for deferred features:
      `previous_response_id`, `store`, `/responses/compact`.
- [ ] Structured logs, request IDs, basic metrics (counts/latency).
- [ ] Panic-free parsing: fuzz or property tests for request/SSE decoders.
- [ ] `cargo deny` clean.

**Acceptance:** malformed input always yields a structured error; no panics
in fuzz/property tests; deferred features return documented errors.

---

## Phase 5 — Compliance, Docker, and v0 release

**Goal:** ship v0 with a reproducible image and recorded compliance results.

### Compliance

- [ ] Run the official suite against a real OpenAI-compatible upstream.
- [ ] Run the same suite against the mock upstream in CI.
- [ ] Record results in `README.md` (passing/skipped/failing with reasons).
- [ ] Add a `just`/`make` target for the compliance run.

### Docker (distroless, non-root)

- [ ] Multi-stage `docker/Dockerfile`:
      `rust:*-slim` builder → `gcr.io/distroless/static-debian12:nonroot`.
- [ ] Static musl build (`x86_64-unknown-linux-musl`,
      `aarch64-unknown-linux-musl`).
- [ ] rustls only; no OpenSSL in the dependency tree.
- [ ] `respondi healthcheck` subcommand (distroless has no shell).
- [ ] Final image runs as `nonroot` (65532), read-only root filesystem.
- [ ] `docker/compose.yaml`: `read_only`, `cap_drop: [ALL]`,
      `no-new-privileges`, `tmpfs: [/tmp]`, port bound to `127.0.0.1`.
- [ ] Document rootless Docker, Podman, and Kubernetes `securityContext`.
- [ ] Multi-arch build via `docker buildx`.
- [ ] Image size target: under ~30 MB compressed.

### Docs

- [ ] `README.md`: install, config, run, Docker, compliance.
- [ ] `respondi.example.toml` matches the implemented config exactly.
- [ ] Document the v0 lossiness (files, allowed tools, store, compact, WS).
- [ ] `CHANGELOG.md` with `0.1.0`.

**Acceptance:** `docker run` as non-root with a read-only rootfs serves
`/healthz` and `POST /v1/responses`; compliance results are recorded.

---

## Phase 6 — Anthropic Messages adapter

**Goal:** the same OpenResponses front end works with Anthropic upstreams.

- [ ] `respondi-upstream-anthropic-messages` crate.
- [ ] IR extensions: system prompt, `tool_use`/`tool_result`, thinking.
- [ ] Request encoding: messages, tools, `tool_choice`, `max_tokens`,
      thinking/effort.
- [ ] Response decoding: text, tool calls, usage, stop reasons.
- [ ] Streaming decoding: content block deltas → neutral events.
- [ ] Reasoning/thinking mapping (summary vs. raw, signatures).
- [ ] Error mapping and model routing.
- [ ] Golden and integration tests.
- [ ] Run the v0 compliance tests against an Anthropic upstream.

**Acceptance:** the v0 HTTP compliance tests pass with an Anthropic upstream;
no changes to the server or protocol crates.

---

## Phase 7 — Gemini `generateContent` adapter

**Goal:** the same front end works with Gemini upstreams.

- [ ] `respondi-upstream-gemini-generate` crate.
- [ ] Request encoding: `contents`, `systemInstruction`, parts, function
      declarations, `generationConfig`, `toolConfig`.
- [ ] Response decoding: candidates, parts, function calls, usage, finish
      reasons.
- [ ] Streaming decoding: `:streamGenerateContent?alt=sse` → neutral events.
- [ ] Model in path, API key in `x-goog-api-key`.
- [ ] Error mapping (`{"error": {"code","message","status"}}`).
- [ ] Golden and integration tests.
- [ ] Run the v0 compliance tests against a Gemini upstream.

**Acceptance:** the v0 HTTP compliance tests pass with a Gemini upstream; no
changes to the server or protocol crates.

---

## Phase 8 — WebSocket transport

**Goal:** implement OpenResponses 2026-04-24 WebSocket semantics.

- [ ] Upgrade at `/v1/responses` (`GET`, `Upgrade: websocket`).
- [ ] `response.create` client messages (reject `stream`, `stream_options`,
      `background`).
- [ ] Same semantic streaming events as HTTP SSE.
- [ ] One in-flight response per connection; sequential turns.
- [ ] Connection-local state for `store: false`.
- [ ] `previous_response_id` continuation on the same socket.
- [ ] Evict a failed continuation's `previous_response_id`.
- [ ] `previous_response_not_found` error envelope.
- [ ] 60-minute connection limit (`websocket_connection_limit_reached`).
- [ ] `WebSocketErrorEvent` envelope (`status`, `error.code`, ...).
- [ ] Graceful close and disconnect recovery guidance.
- [ ] Integration tests and official `websocket-*` compliance tests.

**Acceptance:** official `websocket-*` compliance tests pass.

---

## Phase 9 — Store, `previous_response_id`, compact, PocketBase

**Goal:** conversation state and compaction.

- [ ] `Store` trait: `put(key, turn)`, `get(key)`.
- [ ] In-memory store (LRU + TTL, configurable budget).
- [ ] HTTP `previous_response_id` resolution:
      `previous.input + previous.output + input`.
- [ ] `instructions` are **not** carried over with `previous_response_id`.
- [ ] `store: false` respected; `store: true` persists.
- [ ] `POST /v1/responses/compact` with `CompactResource`.
- [ ] Compaction item (`compaction` / `encrypted_content`) round-trip.
- [ ] PocketBase adapter behind the `Store` trait.
- [ ] Config for store backend, TTL, budget.
- [ ] Tests: continuation, expiry, missing ID, compaction, WS continuation
      and compact recovery.
- [ ] Official `compact-response`, `compact-missing-model`, and the
      remaining WebSocket continuation tests pass.

**Acceptance:** `previous_response_id` works across providers; `/responses/compact`
returns a schema-valid `CompactResource`; PocketBase is optional and pluggable.

---

## Phase 10 — Release engineering

**Goal:** trustworthy, repeatable releases.

- [ ] SemVer + `CHANGELOG.md` discipline.
- [ ] Publish multi-arch images to GHCR.
- [ ] Generate SBOM (syft) and sign images (cosign).
- [ ] Reproducible builds where practical.
- [ ] `cargo audit` / `cargo deny` in CI.
- [ ] Document upgrade and config compatibility.
- [ ] Tag `v1.0.0` when the HTTP + WS + store surface is stable.

**Acceptance:** signed multi-arch images with SBOMs are published from CI.

---

## Cross-cutting checklist (every phase)

- [ ] Tests cover the new behavior and the failure modes.
- [ ] No new required response field is ever omitted.
- [ ] No secret is logged or baked into an image.
- [ ] `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`,
      `cargo deny check` pass.
- [ ] Documentation updated (`README.md`, `PROJECT.md`, `respondi.example.toml`).
- [ ] Deferred features still return explicit, documented errors.
