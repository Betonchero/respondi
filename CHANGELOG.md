# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2026-11-09

### Added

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
- Explicit errors for deferred features (`previous_response_id`,
  `/responses/compact`).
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

- The adapter always emits `max_completion_tokens`. The `max_tokens_field`
  config option was removed; providers that require `max_tokens` use the
  `max-tokens.jq` sample transform instead.

### Known limitations

- Responses are not persisted; `store` is accepted for schema compatibility.
- WebSocket transport and `/responses/compact` are not implemented.
- File and video input are rejected by the OpenAI Chat adapter.
- `allowed_tools` tool choice is rejected by the OpenAI Chat adapter.
- The Gemini adapter is stateless and rejects `previous_response_id`,
  background execution, item references, and compaction. It accepts text and
  image content and replays tool results without requiring thought signatures.
