# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.4.0] - 2026-12-08

### Added

- Opt-in persistent request/response body logging in a separate `redb` file,
  configured with `[request_log]`. The Requests page merges persisted records
  with the live ring, and an inspector shows the OpenResponses request, the
  native upstream body, the applied transforms, and the terminal response.
  Transforms can be toggled to replay the stored jq scripts through
  `POST /ui/api/requests/{id}/preview`. Auth headers are never stored and
  `env:` values stay redacted. Every `[request_log]` key has a
  `RESPONDI_REQUEST_LOG_*` environment override.
- Per-upstream and per-model extra HTTP headers, configured as
  `upstreams.<name>.headers` and
  `upstreams.<name>.models.<model>.headers`. Headers reach every adapter on
  buffered and streaming calls, provider headers also apply to catalog
  discovery, `env:NAME` values are resolved secretly, and the dashboard lists
  the effective headers while redacting secrets.

### Changed

- Gemini Interactions maps `instructions` directly to `system_instruction` and
  keeps system/developer items positional as `system_input` steps instead of
  hoisting leading messages; Anthropic Messages keeps every system/developer
  message positional as well. A new
  `examples/transforms/gemini-system-input-to-user.jq` rewrites `system_input`
  for models that predate mid-conversation instructions.
- Gemini Interactions drops `temperature` and `top_p`, which the Interactions
  `generation_config` schema does not define.
- Gemini Interactions forwards label-compatible `metadata` entries as top-level
  `labels` and omits entries that violate the label grammar.
- The release workflow builds `linux/amd64` and `linux/arm64` on native GitHub
  runners and merges the per-architecture digests, removing the QEMU arm64
  emulation.
- The README and deployment docs link to the published multi-arch GHCR image.

### Fixed

- Gemini Interactions sends `response_format` at the top level instead of
  nesting it under `generation_config`, where it is not a valid field.

## [0.3.1] - 2026-12-06

### Added

- The Models tab shows each catalog model's resolved request-script count, lists
  the effective scripts in its detail drawer, and opens any script in a copyable
  modal.
- Settings lists the effective catalog `include` and `exclude` globs for each
  upstream.
- A GHCR release workflow publishes `linux/amd64` and `linux/arm64` images on
  `v*` tags or manual dispatch.

### Changed

- The README is now a quick start and index. Configuration, the API, adapters,
  request transforms, reasoning, media, persistence, the catalog, deployment,
  operations, and testing have dedicated pages under `docs/`.
- `AGENTS.md` is a concise working contract that links to the detailed docs.
- The OpenResponses compliance suite is pinned as a git submodule at
  `compliance/openresponses`; `make compliance-mock` and CI use it directly.

### Fixed

- Multi-arch image builds now use the target platform's `TARGETARCH` instead of
  defaulting the builder to `amd64`, so `linux/arm64` produces an aarch64
  binary.

## [0.3.0] - 2026-12-04

### Added

- `upstreams.<name>.reasoning-format` selects how the OpenAI Responses adapter
  labels and replays encrypted reasoning: unset (the default) keeps raw traces
  only, `infer` keeps the OpenRouter-style per-item detection, and any other
  value is a fixed dialect stamped and matched verbatim. Anthropic Messages and
  Gemini Interactions accept it as an override of their built-in dialect.
- `upstreams.<name>.reasoning-model-check` (default `true`) requires the minting
  model to match before encrypted Responses reasoning is replayed.
- The model detail drawer has a copy-id action for the qualified model id the
  gateway serves.
- Dashboard dark mode. It follows the system preference until the operator uses
  the spine's theme key, remembers an explicit light/dark choice, and applies it
  before first paint with a same-origin bootstrap script.

### Changed

- **Behavior change:** the OpenAI Responses adapter no longer replays encrypted
  reasoning by default. It now drops `encrypted_content` and any provider
  `format`, keeps raw `reasoning_text`, and requires
  `reasoning-format = "infer"` to restore the previous OpenRouter-style
  detection and replay. A fixed `reasoning-format` replays matching blobs
  without inferring from the payload.

### Fixed

- The dashboard closes an open detail drawer when the operator changes tabs, so
  a model or request detail no longer leaks onto another page. An in-flight
  request fetch that outlives its tab no longer opens a stale detail.
- Catalog prices in the dashboard use three decimals, so a cache-read price
  below one cent is no longer rounded to `$0.00`.

## [0.2.0] - 2026-12-03

### Added

- Multiple upstreams in one gateway. Configure them as
  `[upstreams.<name>]` and select one with a model prefix, as in
  `openrouter/anthropic/claude-sonnet`. The longest configured prefix wins at a
  `/` boundary, namespaced model ids stay intact, and an unprefixed model uses
  `server.default_model` (a fully qualified id) or the only upstream.
- Response provenance under `metadata.respondi`: `requested_model`,
  `served_model`, and `upstream`. Client metadata is preserved.
- Per-upstream catalog aggregation. Model ids are prefixed with the upstream
  name, and `[catalog.providers.<name>]` can override `enabled`, `include`,
  `exclude`, `static_models`, `transforms`, and models.dev settings. Pricing and
  reasoning metadata are looked up for the resolved upstream and model.
- Stored turns record the upstream and native model, so
  `previous_response_id` continuations stay on the parent upstream unless an
  explicit prefix overrides it.
- OpenAI Responses API adapter (`kind = "openai-responses"`). It calls
  `POST {base_url}/responses`, maps the neutral request to flat Responses
  fields (input items, instructions, function tools, tool choice, sampling,
  `text.format`, reasoning, metadata, and `include`), and decodes both JSON
  responses and SSE events into the IR. The adapter is stateless: it always
  sends `store: false` and relies on the gateway to resolve
  `previous_response_id` locally. Reasoning items preserve the upstream
  dialect in `format` and the minting model in the gateway `model` extension;
  raw traces replay to any model, while `encrypted_content` replays only to the
  same dialect and model. A blob-only item (GPT returns no content or summary)
  replays as-is, and OpenRouter's `signature` is accepted as an alias.
- `POST /v1/responses` on the deterministic mock upstream, covering JSON and
  streaming Responses events.
- Opt-in OpenRouter smoke test for the Responses adapter: set
  `OPENROUTER_API_KEY` and run
  `cargo test -p respondi-upstream-openai-responses --test upstream -- --ignored openrouter_smoke`.
- Embedded operator dashboard at `/ui/`: Overview, Requests, Models, and
  Settings/Health pages built with vanilla ES modules and esbuild, then embedded
  in the binary by `build.rs`. It serves live traffic from an in-memory ring
  (routing and usage metadata only, never bodies, headers, or secrets), a
  filterable request log with detail, the model catalog, and the redacted
  configuration, with live updates over an SSE `/ui/api/events` stream and a
  polling fallback.
- `GET /ui/api/overview`, `/providers`, `/requests`, `/requests/{id}`,
  `/models`, and `/config`. Assets are public and cached `immutable`; the HTML
  is `no-cache` and carries CSP, `nosniff`, and frame-denial headers.
- `make ui` and `make ui-dev` build the dashboard; the Docker image gains a
  Node build stage, and CI builds the UI before the Rust checks.
- `RESPONDI_API_KEY` environment override for `server.api_key`.
- Catalog entries report `input_modalities`, `output_modalities`, and
  `attachment`, normalized from upstream fields and models.dev. The dashboard
  shows them in the Models table and detail drawer.
- Front-door media limits: `server.max_media_parts` caps media per request,
  `data:` MIME types are checked against magic bytes, and media URLs must be
  `http`, `https`, `data`, or `gs://` and may not target localhost or a private
  address.
- Inline-media store guard: with `store: true`, a decoded inline payload over
  `server.store_max_inline_media_bytes` (default 4 KiB) is rejected with
  `400 invalid_request` before the upstream call. HTTPS URLs, provider URIs,
  and small inline payloads still store; `store: false` is unchanged.

### Changed

- models.dev enrichment infers the provider from the upstream name when
  `catalog.models_dev.provider` is unset and models.dev has a provider with that
  id. With `source = "catalog"`, native ids such as `deepseek-flash` now match
  their provider-scoped entry, so cost and reasoning data apply without
  configuring `provider` explicitly.
- Admin endpoints require `server.api_key` when one is configured; the
  dashboard asks for it once and keeps it in `localStorage`. A non-loopback
  `server.bind` without a key is now a configuration error, so container
  deployments must set `RESPONDI_API_KEY` or `server.api_key`.
- `url` is updated to 2.5.9 (RUSTSEC-2026-0592), and `cargo deny` ignores the
  unmaintained `humantime` advisory that has no safe upgrade.
- **Breaking configuration change:** the single `[upstream]` table is now
  `[upstreams.<name>]`, and `upstream.default_model` moved to
  `server.default_model` as a fully qualified `<upstream>/<model>` id. Existing
  single-provider files need both edits. `RESPONDI_DEFAULT_MODEL` now overrides
  `server.default_model`, and `RESPONDI_SCRIPTS_DIR` applies to every upstream.
- Responses are qualified with the upstream name when more than one upstream is
  configured; with one upstream the model id is reported unchanged.
- `GET /v1/models` ids are always prefixed with the upstream name and no longer
  use `upstream.default_model` as a catalog fallback.
- Reasoning provenance is `format` plus a gateway `model` extension, and the
  `format` names the upstream dialect rather than the adapter. Raw
  `reasoning_text` replays to any model; `encrypted_content` replays only when
  `format` is a known dialect and `model` is the target model. `format:
  "unknown"` is raw-only. This lets a blob survive behind an aggregator without
  leaking to a sibling model. The OpenAI Responses adapter no longer stamps
  `openai-responses-v1`; it preserves what the provider reports and infers a
  dialect only when a blob is the sole representation. A placeholder blob next
  to a raw trace (DeepSeek's `<response_id>-0`) is dropped. Streaming reports
  the dialect on a new `Event::ReasoningFormat` because it often arrives only on
  `output_item.done`.
- The neutral request carries `top_logprobs` so an adapter can reject a
  parameter it cannot represent. The OpenAI Responses adapter returns
  `400 invalid_request` for a non-zero value and for
  `include: ["message.output_text.logprobs"]`. Other adapters continue to
  ignore it.
- `text.verbosity` and the `reasoning.summary` request style are accepted but
  not forwarded by the Responses adapter. `service_tier` and `truncation` are
  documented losses because the IR does not carry them.

### Known limitations

- The OpenAI Responses adapter rejects `background`, `allowed_tools`, item
  references, video input, and file URLs. It accepts file data instead.
- Full logprobs support is not implemented.

## [0.1.0] - 2026-11-12

### Added

- Optional response store for `previous_response_id`: an explicitly
  `store: true` request persists the resolved input and output items in a local
  `redb` database, and a later request can continue from that turn over HTTP or
  WebSocket. Instructions, tools, sampling parameters, metadata, and
  `prompt_cache_key` are never carried. Configure with `[store]` (`backend =
  "redb"`, `path`, duration-string `retention`, and `max_bytes`); `response.store`
  reports whether persistence actually succeeded.
- Docker deployment path for persistence: a writable `/data` directory owned by
  the non-root user, a named volume in compose, and `make docker-run-store`.
- WebSocket transport for `/v1/responses`: `response.create` turns over one
  connection, the same streaming events as SSE (one JSON object per text
  frame, no `data:` prefix), sequential turns, connection-local
  `previous_response_id` continuation for `store: false`, the
  `WebSocketErrorEvent` envelope, a 60-minute connection limit
  (`server.websocket_connection_limit_secs`), and eviction of a failed
  continuation's response id. Upstream adapters stay on HTTP + SSE; the Gemini
  Interactions API has no WebSocket mode, and Gemini's Live API is a different
  product.
- Anthropic Messages upstream adapter (`upstream.kind = "anthropic-messages"`)
  targeting the latest Messages API: positional mid-conversation system
  messages, tools and tool results, adaptive thinking with
  `output_config.effort`, structured output formats, thinking signatures, and
  redacted-thinking round-trips.
- Optional `usage.cost_usd` computed from catalog prices, with cached and
  uncached input priced separately and omitted when the model price is unknown.
- `prompt_cache_key` passthrough to OpenAI-compatible upstreams as a
  best-effort implicit-cache routing hint.
- `AGENTS.md` with the repository's crate, protocol, testing, and extension
  rules.
- Optional `format` on a reasoning item, naming the dialect that produced its
  `encrypted_content` (`anthropic-claude-v1`, `google-gemini-v1`). An adapter
  replays a provider blob only on an exact match, so a stored conversation can
  move between providers without an upstream error. `signature` is accepted on
  input as an alias for `encrypted_content`, matching OpenRouter's Responses
  shape.
- `upstream.anthropic_version` selects the `anthropic-version` header
  (default `2023-06-01`). A version pins the API contract, not the features, so
  newer capabilities work under an older one; a version that removed the
  sampling parameters (`2026-10-21` and later) makes the adapter stop sending
  `temperature` and `top_p`.
- `upstream.anthropic_cache_control` selects automatic prompt caching for the
  Anthropic Messages adapter: `auto` (default) sends one top-level
  `cache_control` marker that the service advances over the conversation
  prefix, `off` sends none.
- OpenResponses `POST /v1/responses` with JSON and SSE responses.
- OpenAI Chat Completions upstream adapter for text, images, tools, and
  reasoning.
- Gemini Interactions API upstream adapter (`upstream.kind =
  "gemini-interactions"`) for text, images, tools, reasoning signatures, and
  streaming. It runs statelessly with `store: false` and replays full history.
- Reasoning signatures carried through `reasoning.encrypted_content`, so
  provider thought state can be replayed on later turns.
- Gemini instruction placement that keeps the implicit-cache prefix stable:
  leading system/developer messages join `system_instruction`, while later
  instructions stay positional as `user_input` steps.
- Streaming assembly with monotonic sequence numbers and the full
  OpenResponses event lifecycle.
- Connect/total timeouts, configurable retries with backoff, concurrency
  limits, request body limits, and JSON content-type enforcement.
- Structured request logs, `x-request-id`, and in-process metrics.
- Explicit `not_implemented` for `/responses/compact`.
- Distroless, non-root Docker image with a built-in `respondi healthcheck`
  subcommand.
- Deterministic mock upstream (`respondi-mock-upstream`) and
  `make compliance-mock` for running the HTTP compliance suite without a
  provider key.
- User-configurable jq request transforms, inline or from `scripts_dir`, at
  the provider and model level with id-based overrides. Ready-to-use scripts
  are in `examples/transforms/`.
- Optional `GET /v1/models` catalog extension with upstream discovery,
  background refresh, static overrides, raw-response jq transforms, disk
  caching, and opt-in models.dev enrichment.

### Changed

- Response persistence is opt-in: only an explicit `store: true` writes a turn.
  Omitted or `store: false` never persists, and `response.store` is `false`
  unless the write succeeded. `store: true` without a configured backend is
  `400 invalid_request`.
- The workspace MSRV is now Rust 1.90, required by `redb` 4.5.
- Anthropic Messages requests now ask for automatic prompt caching by default,
  so a multi-turn conversation reads its earlier turns at the cache-read rate.
  This adds a cache-write charge when a prompt is cacheable and never read
  again; set `anthropic_cache_control = "off"` for one-shot workloads, or for a
  legacy Bedrock integration, which rejects the top-level field.
- The adapter always emits `max_completion_tokens`. The `max_tokens_field`
  config option was removed; providers that require `max_tokens` use the
  `max-tokens.jq` sample transform instead.

### Fixed

- SSE decoding now buffers raw bytes, so a UTF-8 character split across network
  chunks is decoded intact instead of becoming replacement characters.
- The OpenAI Chat adapter replays raw reasoning traces as
  `assistant.reasoning_content`, the field every OpenAI-compatible reasoning
  provider reads and streams (DeepSeek, vLLM, NVIDIA NIM, SGLang) and which
  OpenRouter accepts as an alias for its own `reasoning`. It previously wrote
  `reasoning_details`, which only OpenRouter understands and which the others
  silently ignore. `reasoning_details` is no longer read either: OpenRouter
  sends the same text as `reasoning`, and a vendor needing another spelling can
  rewrite it with a jq `request_transforms` script.
- The adapter no longer replays `reasoning.summary` upstream: a summary is a
  display view, not a reasoning trace.
- An encrypted reasoning blob is no longer replayed when its provenance is
  absent or foreign; the item is dropped instead of being sent to a provider
  that would reject it.

### Known limitations

- `/responses/compact` is not implemented.
- File and video input are rejected by the OpenAI Chat adapter.
- `allowed_tools` tool choice is rejected by the OpenAI Chat adapter.
- The Gemini adapter is stateless and rejects background execution, item
  references, and compaction. It accepts text and image content and replays
  tool results without requiring thought signatures.
- The Anthropic Messages adapter rejects `background`, `allowed_tools`, video
  input, compaction, and item references. It sends a default `max_tokens` when
  the request omits `max_output_tokens`.
