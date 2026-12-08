# Agent guide

`respondi` is a local Rust gateway with one client-facing protocol:
OpenResponses (`POST /v1/responses`, JSON or SSE, plus an optional WebSocket
upgrade on the same route). Provider dialects are upstream-only. This file is
the working contract for changes in this repository; details live in `docs/`.

## Start here

- [Architecture](docs/architecture.md) for crate boundaries and data flow.
- [API](docs/api.md) for the front-door contract and errors.
- [Configuration](docs/configuration.md) for every config field and env override.
- [Upstreams](docs/upstreams.md) for adapter mappings and provider behavior.
- [Transforms](docs/transforms.md) before writing or changing jq scripts.
- [Request headers](docs/request-headers.md) for per-upstream and per-model
  extra headers.
- [Request logging](docs/request-logging.md) for opt-in body capture and the
  dashboard inspector.
- [Reasoning](docs/reasoning.md) for provenance and replay rules.
- [Media](docs/media.md), [persistence](docs/persistence.md), and
  [catalog](docs/catalog.md) for those subsystems.
- [Testing](docs/testing.md) for commands and compliance targets.

## Crate boundaries

```text
protocol  <- core <- server
ir        <- core <- upstream-*
ir        <- store <- server
```

- `crates/protocol`: OpenResponses wire types, validation, `ResponseBuilder`,
  SSE and WebSocket framing. No provider knowledge, no I/O.
- `crates/ir`: provider-neutral request, response, item, part, tool, and event
  model. No provider wire types, no HTTP.
- `crates/core`: `Upstream` trait, assembly state machine, error mapping,
  catalog, request transforms. No concrete provider.
- `crates/store`: optional `previous_response_id` persistence behind the
  `Store` trait. `redb` is the only backend.
- `crates/upstream-*`: one provider dialect each. They may depend on
  `respondi-ir` and `respondi-core`, never on `respondi-server` or
  `respondi-protocol`.
- `crates/server`: axum routes, config, auth, tracing, metrics, dashboard,
  startup, WebSocket connection state. The only crate that wires providers and
  the store together.
- `crates/mock-upstream`: test and CI upstream.

Adding a provider means a new `upstream-*` crate plus a config entry. Do not
widen the front door or teach the server about a vendor.

## Non-negotiables

- The front door is OpenResponses only. Never expose Chat Completions,
  Anthropic Messages, Gemini Interactions, or provider-specific fields as
  client endpoints.
- Lenient in, strict out: accept provider quirks; always emit a complete,
  schema-valid `ResponseResource` and valid event schemas.
- Every required response field is emitted with a documented default.
- Streaming events carry a strictly increasing `sequence_number` and end with
  exactly one of `response.completed`, `response.failed`, or
  `response.incomplete`.
- Unsupported request features fail with a structured error. Do not silently
  drop a field unless it is purely informational.
- Preserve unknown request fields through `#[serde(flatten)] extra` where the
  type already does so.
- Deferred features keep explicit errors: `/v1/responses/compact` returns
  `not_implemented`.
- Response persistence is opt-in. Only `store: true` writes a turn; a stored
  turn is the resolved input and output items only. `store: true` without a
  backend is `invalid_request`; `response.store` reports the write result.
- `previous_response_id` resolves from the connection-local WebSocket cache
  first, then the configured store. A missing, expired, or never-stored id is
  `previous_response_not_found`.
- The WebSocket transport is the same protocol, not a second API. It stays
  sequential, uses one JSON event per frame, and sends exactly one error
  envelope for a failed turn. See [API](docs/api.md#websocket).
- `prompt_cache_key` is a routing hint only. Never translate it into
  `cache_salt`, `cache_control`, `cachedContents`, or session headers.
- Reasoning `content` is raw trace, `summary` is display-only, and
  `encrypted_content` is bound to the dialect and model that minted it. Never
  replay a summary as a trace, and never replay encrypted reasoning through
  `openai-chat`. See [Reasoning](docs/reasoning.md).
- Request transforms run on the encoded provider body at the very end of the
  chain. Write them for the target API, not for OpenResponses. See
  [Transforms](docs/transforms.md).

## Configuration

TOML plus environment overrides. Environment wins. Secrets come from the
environment as `env:NAME`; never log or commit them. `respondi.example.toml`
must match the implemented config surface.

## Tests and commands

- Unit tests live beside the code in `#[cfg(test)]` modules.
- Integration tests live in `crates/*/tests/` and use the mock upstream.
- Required checks before finishing:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
```

- Run `make compliance-mock` locally; run live HTTP and WebSocket compliance
  when changing the wire surface. Details are in [Testing](docs/testing.md).
- Run `make ui` when the dashboard changes, and `docker build` when the image or
  runtime surface changes.

## Style

- Keep comments for reasons, constraints, boundaries, and external references.
  Do not restate the code or leave commented-out code.
- Public items in library crates need doc comments (`#![warn(missing_docs)]`).
- Match edition 2024, the existing formatting, and the existing error style.
