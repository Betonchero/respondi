# Agent guide

`respondi` is a local Rust proxy with one client-facing protocol:
OpenResponses (`POST /v1/responses`, JSON or SSE, plus an optional WebSocket
upgrade on the same route). Provider dialects are upstream-only. This file is
the working contract for changes in this repository.

## Crate boundaries

```
protocol  <- core <- server
ir        <- core <- upstream-*
ir        <- store <- server
```

- `crates/protocol` — OpenResponses wire types, validation, `ResponseBuilder`,
  SSE framing. No provider knowledge, no I/O.
- `crates/ir` — provider-neutral request/response/event model. No serde wire
  types from a provider, no HTTP.
- `crates/core` — `Upstream` trait, assembly state machine, error mapping,
  catalog, request transforms. No concrete provider.
- `crates/store` — optional `previous_response_id` persistence behind the
  `Store` trait. The `redb` backend is the only implementation; no SQL, no
  provider knowledge.
- `crates/upstream-openai-chat` and `crates/upstream-gemini-interactions` —
  encode/decode one provider dialect. They may depend on `respondi-ir` and
  `respondi-core`, never on `respondi-server` or `respondi-protocol`.
- `crates/server` — axum routes, config, auth, metrics, startup. The only crate
  that wires providers and the store together.
- `crates/mock-upstream` — test/CI upstream.

Adding a provider means a new `upstream-*` crate plus a config entry. Do not
widen the front door or teach the server about a vendor.

## Protocol and compliance rules

- The front door is OpenResponses only. Never expose Chat Completions,
  Anthropic Messages, Gemini `generateContent`, or provider-specific fields as
  client endpoints.
- **Lenient in, strict out.** Accept provider quirks; always emit a complete,
  schema-valid `ResponseResource` and valid event schemas.
- Every required response field is emitted with a documented default. Missing
  required fields fail compliance even when the value is unused.
- Streaming events carry a strictly increasing `sequence_number` and must end
  with `response.completed`, `response.failed`, or `response.incomplete`.
- Unsupported request features fail with a structured error. Do not silently
  drop a field unless it is purely informational (a routing hint or metadata).
- Preserve unknown request fields through `#[serde(flatten)] extra` where the
  type already does so.
- Deferred features keep explicit, documented errors:
  - `/v1/responses/compact` → `not_implemented`
  - `input_file`, `allowed_tools`, `background` → `invalid_request`
- Response persistence is opt-in. Only an explicit `store: true` writes a turn;
  omitted or `store: false` never does. `store: true` without a configured
  `store.backend` is `invalid_request`. A stored turn is the resolved input and
  output items only: never instructions, tools, sampling parameters, metadata,
  or `prompt_cache_key`. `response.store` reflects whether the write succeeded.
- `previous_response_id` resolves from the connection-local WebSocket cache
  first, then the configured store. A missing, expired, or never-stored id is
  `previous_response_not_found`.

## WebSocket transport

- The upgrade is a transport for the same protocol, not a second API. The
  handler and connection loop live in `crates/server/src/ws.rs`; the wire types
  (`WebSocketErrorEvent`, the `response.create` parser, message encoding) live
  in `crates/protocol/src/ws.rs`. Adapters and the IR are unchanged.
- Upstreams stay HTTP + SSE for every adapter. The Gemini Interactions API has
  no WebSocket mode (streaming is SSE), and Gemini's Live API is a different,
  stateful real-time product. Do not bridge a vendor WebSocket into the front
  door.
- Client frames are `{"type":"response.create", ...}`. `stream`,
  `stream_options`, and `background` must be rejected by presence. Server frames
  are one JSON streaming event each; never add an SSE `data:` prefix or
  `[DONE]`.
- Turns are sequential: at most one in-flight response per connection. A
  connection keeps its most recent turns locally so `store: false` chains can
  continue; the configured store hydrates `store: true` turns after a
  disconnect. A missing id is `previous_response_not_found`.
- A failed turn is exactly one `error` envelope with `status` and
  `error.code`. Do not send the SSE pair (`error` event plus `response.failed`):
  the compliance client ends the turn at the first failure message and would
  misattribute the second one to the next turn.
- A failed continuation (4xx/5xx) must evict the referenced
  `previous_response_id`, including failures detected before the upstream call.
  Resolve orphan `function_call_output` items against the history rather than
  relying on provider behavior.
- The connection limit returns `websocket_connection_limit_reached` and then a
  normal close. Non-limit errors leave the connection usable for a recovery
  turn.

## Prompt caching

`prompt_cache_key` is a best-effort implicit-cache routing hint, not a cache
read/write primitive. Forward it unchanged to upstreams that accept it. Do not
translate it into `cache_salt`, `cache_control`, `cachedContents`, or session
headers; those belong inside an adapter. Providers with automatic caching and
no key may ignore it. Use per-upstream jq `request_transforms` for vendor body
renames or removal. Never add a new client-facing cache API.

## Configuration

- TOML plus environment overrides (`RESPONDI__...` for the gateway,
  `OPENAI_API_KEY`, etc.). Environment wins.
- Secrets come from the environment; never log or commit them.
- `respondi.example.toml` must match the implemented config surface.

## Tests and commands

- Unit tests live beside the code in `#[cfg(test)]` modules.
- Integration tests live in `crates/*/tests/`. Use the mock upstream for HTTP
  and SSE behavior; use golden JSON for encoded requests and decoded responses.
- Compliance targets are the HTTP and WebSocket tests listed in `README.md`;
  run them with `make compliance-mock` locally and against a real upstream when
  changing the wire surface.
- Required checks before finishing:
  - `cargo fmt --check`
  - `cargo clippy -- -D warnings`
  - `cargo test`
  - `cargo deny check`
  - `docker build` when the image or runtime surface changes.

## Response extensions

- `usage.cost_usd` is optional. Compute it from catalog per-million prices;
  omit it when the model price is unknown. Cached input uses `cache_hit` with a
  fallback to `input`; output uses `output`. Do not bill reasoning separately
  when it is already inside `output_tokens`.
- Model provenance is a gateway extension under `metadata.respondi` (a JSON
  object encoded as a string). Add it only when the client did not set the key;
  never replace other metadata. It is not part of compliance.
- Reasoning fields have fixed roles: `content` is the raw trace, `summary` is a
  display-only summary of an encrypted trace, and `encrypted_content` is an
  opaque blob bound to the provider that minted it. A reasoning item carries an
  optional `format` naming that provider (`anthropic-claude-v1`,
  `google-gemini-v1`); an adapter replays a blob only on an exact match and
  drops it otherwise. For the OpenAI Responses adapter,
  `upstreams.<name>.reasoning-format` selects the policy: unset drops encrypted
  state, `infer` keeps per-item detection, and any other value is a fixed
  dialect stamped and matched verbatim. `reasoning-model-check` (default `true`)
  additionally requires the minting `model` to match before replay. Never replay
  a summary as a raw trace, and never replay encrypted reasoning through
  `openai-chat`, which is text-only. An adapter
  that replays its own signature may resend the summary that came with it:
  Anthropic pairs it with the signature as `thinking` text, while Gemini's
  `summary` is optional and needs no pairing. Resend Anthropic's thinking text
  rather than blanking it: the signature is what is verified, but
  Bedrock-backed routes reject whitespace-only thinking. Accept `signature` as
  an input alias for `encrypted_content`; emit only `encrypted_content`.
- Replaying a reasoning item is the client's obligation: OpenResponses has a
  place for it and an agentic tool loop needs it back. Do not add a side cache
  keyed by tool-call id to repair histories that dropped it; that shim belongs
  to Chat Completions clients, whose schema has no reasoning field, and it
  fails intermittently when the cache misses.
- Raw traces go to `openai-chat` as `assistant.reasoning_content`: the field
  every OpenAI-compatible reasoning provider reads and streams (DeepSeek, vLLM,
  NVIDIA NIM, SGLang), which OpenRouter also accepts as an alias for its own
  `reasoning`. Do not write or read OpenRouter's `reasoning_details` array; it
  is OpenRouter-only and others ignore it. A vendor needing another spelling
  belongs in a jq `request_transforms` script.

## Style

- Keep comments for reasons, constraints, boundaries, and external references.
  Do not restate the code or leave commented-out code.
- Public items in library crates need doc comments (`#![warn(missing_docs)]`).
- Match the existing edition (2024), formatting, and error style.
