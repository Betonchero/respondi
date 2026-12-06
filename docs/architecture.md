# Architecture

`respondi` is one local process with a narrow job: accept OpenResponses, translate
to a provider dialect, translate the reply back, and emit a valid OpenResponses
response or event stream.

## Crate boundaries

```text
protocol  <- core <- server
ir        <- core <- upstream-*
ir        <- store <- server
```

| Crate | Responsibility |
|---|---|
| `respondi-protocol` | OpenResponses wire types, validation, `ResponseBuilder`, SSE and WebSocket framing. No provider knowledge, no I/O. |
| `respondi-ir` | Provider-neutral request, response, item, part, tool, and event model. No provider wire types, no HTTP. |
| `respondi-core` | `Upstream` trait, assembly state machine, error mapping, routing support, catalog, request transforms. No concrete provider. |
| `respondi-store` | Optional `previous_response_id` persistence behind the `Store` trait. `redb` is the only backend. |
| `respondi-upstream-openai-chat` | OpenAI Chat Completions encoder/decoder. |
| `respondi-upstream-openai-responses` | OpenAI Responses encoder/decoder. |
| `respondi-upstream-anthropic-messages` | Anthropic Messages encoder/decoder. |
| `respondi-upstream-gemini-interactions` | Gemini Interactions encoder/decoder. |
| `respondi-server` | axum routes, config, auth, tracing, metrics, dashboard, startup, WebSocket connection state. The only crate that wires providers and the store together. |
| `respondi-mock-upstream` | Deterministic upstream for tests and CI. |

Adapters may depend on `respondi-ir` and `respondi-core`. They must not depend on
`respondi-server` or `respondi-protocol`. Adding a provider is a new
`upstream-*` crate plus a config entry; it should not change the front door or
the server's knowledge of vendors.

## Repository layout

```text
respondi/
  Cargo.toml                 # workspace
  respondi.example.toml
  README.md
  AGENTS.md
  docs/
  crates/
    protocol/
    ir/
    core/
    store/
    upstream-openai-chat/
    upstream-openai-responses/
    upstream-anthropic-messages/
    upstream-gemini-interactions/
    mock-upstream/
    server/                  # binary: respondi
  examples/
    transforms/              # request-transform samples
    catalog/                 # catalog-transform samples
  compliance/
    openresponses/           # git submodule: official compliance suite
  docker/
  scripts/
  ui/                        # embedded dashboard frontend
  .github/workflows/ci.yml
```

## Data flow: non-streaming

1. axum parses and validates `CreateResponseBody`.
2. `respondi-protocol` converts it to `respondi-ir::Request`.
3. The server resolves the upstream and native model.
4. `respondi-core` calls `Upstream::complete`.
5. The adapter encodes the provider request, calls the provider, and decodes the
   reply into `respondi-ir::Response`.
6. `ResponseBuilder` fills every required `ResponseResource` field.
7. The server returns JSON.

## Data flow: streaming

1. The request path is the same through the upstream selection.
2. `Upstream::stream` yields neutral events: `Start`, `TextDelta`,
   `ToolCallStart`/`Delta`/`End`, `ReasoningDelta`, `Usage`, `Finish`, `Error`.
3. `respondi-core` runs the assembly state machine, opening and closing items
   and content parts in order.
4. `respondi-protocol` emits SSE events with a strictly increasing
   `sequence_number`, ending with a terminal response event.
5. The body is streamed with `Body::from_stream`; only assembly state is kept
   for the terminal snapshot.

## Data flow: WebSocket

1. `GET /v1/responses` upgrades when the handshake carries
   `Upgrade: websocket`.
2. Each client frame is `{"type":"response.create", <CreateResponseBody>}`.
   `stream`, `stream_options`, and `background` are rejected by presence.
3. `previous_response_id` resolves from the connection-local cache first, then
   from the configured store for `store: true` turns.
4. The resolved history is prepended and the request follows the same
   `Upstream::stream` path as SSE.
5. The same assembler emits the same events, one JSON object per text frame. A
   failed turn is one error envelope; a terminal event can store the turn for
   the next continuation.

Upstreams stay on HTTP + SSE for every adapter. The Gemini Interactions API has
no WebSocket mode; Gemini's Live API is a different, stateful real-time product
and is not bridged into the front door.

## Translation policy

- Lenient in, strict out: accept provider quirks; always emit a valid
  OpenResponses `ResponseResource` and valid event schemas.
- Lossy by design, but explicit: an unsupported request feature returns a
  structured `400 invalid_request` instead of being silently dropped, unless
  the field is purely informational.
- Forward compatible: unknown request fields survive through
  `#[serde(flatten)] extra` maps where the type already supports them.
- One adapter per provider: vendor details stay inside the adapter crate.
- The protocol is the contract: required response fields are always emitted
  with documented defaults; stream events always end with exactly one terminal
  event.

Request transforms are a final, per-upstream escape hatch: they run on the
encoded provider body just before it is sent. Their scope, precedence, and
target-API rules are in [transforms](transforms.md).

## Routing

The server resolves a model to `(upstream, native model)` using the longest
configured upstream prefix at a `/` boundary. An unprefixed model uses
`server.default_model`, or the only upstream when there is one. Continuations
keep the parent's route unless the new request names an explicit prefix.

The resolved route feeds:

- the adapter and native model for the upstream call;
- `metadata.respondi` model provenance;
- catalog scoping for cost and reasoning metadata;
- per-model request transforms.

## Extending the gateway

To add a provider:

1. Add a `crates/upstream-<name>` crate implementing the `Upstream` trait.
2. Encode the provider request from `respondi-ir` and decode its responses and
   streams back to neutral events.
3. Add the adapter kind to the server's config and state wiring.
4. Add the provider to `respondi.example.toml` and the docs.
5. Add unit tests for mapping, golden tests for encoded bodies where useful, and
   integration coverage with the mock upstream.
6. Run the test and compliance checks in [testing](testing.md).

The front door must not change to accommodate a vendor.
