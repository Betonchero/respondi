# Testing and compliance

## Test layers

| Layer | Location | What it covers |
|---|---|---|
| Unit tests | `#[cfg(test)]` modules beside the code | Protocol round-trips, response builder, config, routing, transforms, catalog normalization, adapter mapping. |
| Integration tests | `crates/*/tests/` | HTTP and SSE behavior against a mock upstream, WebSocket against a real listener, catalog behavior, per-adapter upstream calls. |
| Golden data | Test modules and fixtures | Exact encoded requests, decoded responses, and SSE event sequences where the wire shape matters. |
| Mock compliance | `scripts/compliance-mock.sh` | The official OpenResponses HTTP and WebSocket cases against the deterministic mock upstream. |
| Live compliance | `make compliance` / `make compliance-ws` | The same suite against real providers. |
| CI | `.github/workflows/ci.yml` | UI build, format, clippy, tests, cargo-deny, Docker build, mock compliance. |

The WebSocket transport is tested against a real listener with a
`tokio-tungstenite` client, because an upgrade cannot go through `oneshot`.
Adapter tests use `wiremock`.

## Required checks

Before finishing a change:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
```

Build the Docker image when the image or runtime surface changes:

```sh
docker build -f docker/Dockerfile -t respondi:local .
```

## Mock compliance

The mock upstream is deterministic and needs no provider key:

```sh
make compliance-mock
```

The OpenResponses suite is pinned as the `compliance/openresponses` git
submodule. Initialize it once with:

```sh
git submodule update --init --recursive
```

The script builds `respondi-server` and `respondi-mock-upstream`, starts both,
waits for health, then runs the suite from that directory. By default it runs
the supported HTTP and WebSocket cases; the compaction cases are excluded
because the endpoint is deferred. Override `COMPLIANCE_DIR` to use another
checkout, or `FILTER` to run a different set.

## Live compliance

Run the suite against a local gateway:

```sh
make compliance \
  BASE_URL=http://127.0.0.1:8080/v1 \
  API_KEY=test \
  MODEL=nvidia/nemotron-3.5-super-vl:free
```

Set `FILTER=streaming-response` to run one test. Use `make compliance-ws` for
the WebSocket cases:

```sh
make compliance-ws \
  BASE_URL=http://127.0.0.1:8080/v1 \
  API_KEY=test \
  MODEL=nvidia/nemotron-3.5-super-vl:free
```

## HTTP compliance matrix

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
(`nvidia/nemotron-3.5-super-vl-120b-a12b`); the Anthropic column through
OpenRouter's Messages endpoint with `nvidia/nemotron-3.5-super-vl:free`. The
Gemini column was verified with `gemini-3.5-flash-lite`, but `system-prompt`
now requires a Gemini 4 model: a leading system message is encoded as a
`system_input` step. On older models, apply
`examples/transforms/gemini-system-input-to-user.jq`.

## WebSocket compliance matrix

| Test | Mock | OpenAI-compatible | Gemini Interactions |
|---|---|---|---|
| `websocket-response` | pass | pass | pass |
| `websocket-sequential-responses` | pass | pass | pass |
| `websocket-continuation` | pass | pass | pass |
| `websocket-reconnect-store-false-recovery` | pass | pass | pass |
| `websocket-previous-response-not-found` | pass | pass | pass |
| `websocket-failed-continuation-evicts-cache` | pass | pass | pass |
| `websocket-compact-new-chain` | needs `/responses/compact` | not run | not run |

The real-upstream WebSocket columns were verified with NVIDIA NIM
(`nvidia/nemotron-3.5-bolt-e4b`) and `gemini-3.5-flash-lite`: 6/6 each. Use a
fast, non-thinking model for the suite; slower reasoning models can exceed the
suite's 30-second per-request timeout even when the gateway is fine.

`websocket-compact-new-chain` depends on `/responses/compact`, which remains
`not_implemented` until compaction is implemented.

## OpenAI Responses smoke test

The OpenAI Responses adapter has an opt-in smoke test that talks to OpenRouter
and exercises JSON, streaming, and reasoning replay:

```sh
OPENROUTER_API_KEY=... \
  cargo test -p respondi-upstream-openai-responses --test upstream \
  -- --ignored openrouter_smoke
```

Set `OPENROUTER_MODEL` to use another model.

## Store continuation

HTTP and WebSocket store continuation are also tested live against NVIDIA NIM
and Gemini, including reconnect hydration and a `store: false` miss.

## CI

CI runs on every push and pull request:

- `make ui`
- `cargo fmt --all -- --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace`
- `cargo deny check`
- the mock HTTP and WebSocket compliance suites
- `docker build`
