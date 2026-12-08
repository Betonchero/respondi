# API

`respondi` exposes one client-facing protocol: OpenResponses 2026-04-24. The
front door never serves Chat Completions, Anthropic Messages, Gemini
Interactions, or provider-specific JSON.

| Endpoint | Transport | Notes |
|---|---|---|
| `POST /v1/responses` | JSON or `text/event-stream` | Create a response. |
| `GET /v1/responses` | WebSocket upgrade | Same protocol, one JSON event per frame. |
| `POST /v1/responses/compact` | JSON | Deferred; returns `501 not_implemented`. |
| `GET /v1/models` | JSON | Optional catalog extension. |
| `GET /healthz` | JSON | Liveness probe. |
| `GET /ui/` | HTML | Embedded operator dashboard. |

All `/v1/*` routes sit behind the same bearer-token check when
`server.api_key` is configured. `/healthz` and the dashboard's static assets are
public; `/ui/api/*` requires the same key as `/v1/*`.

## Creating a response

A request must use `application/json` or a `+json` media type. The body is
limited by `server.max_body_bytes` and concurrent requests by
`server.max_concurrent_requests`.

A minimal request:

```json
{
  "model": "openai/gpt-4o-mini",
  "input": "Say hello in exactly three words."
}
```

If `model` is omitted, `server.default_model` is used. A model id may be
qualified as `<upstream>/<model>`; see [configuration](configuration.md#routing-model).

The request surface includes:

- string input or an item list: messages, function calls, function-call outputs,
  reasoning items, compaction items, and item references;
- system, developer, user, and assistant roles;
- `input_text`, `input_image`, `input_file`, and `input_video` content (there is
  no audio part);
- `instructions`, applied per request and never inherited through
  `previous_response_id`;
- function tools, `tool_choice`, `parallel_tool_calls`, and `max_tool_calls`;
- sampling fields such as `temperature`, `top_p`, penalties, and
  `max_output_tokens`;
- `text.format` structured output, `reasoning.effort`, `reasoning.summary`, and
  reasoning items;
- `stream`, `store`, `previous_response_id`, `prompt_cache_key`, `metadata`,
  `safety_identifier`, and `include`;
- unknown fields, preserved for forward compatibility where the type supports
  it.

Field constraints are validated before an upstream call. For example,
`temperature` must be in `0..=2`, `top_p` in `0..=1`, penalties in `-2..=2`,
`max_output_tokens` is at least 16, and `top_logprobs` is in `0..=20`.

Not every adapter can represent every feature. An adapter that cannot represent
a content part or a structural feature (such as `background`, `allowed_tools`,
item references, or compaction input) fails the request with
`400 invalid_request` before calling the provider. Optional sampling, metadata,
and inclusion fields that the target has no equivalent for are ignored instead;
the parameter table in [upstreams](upstreams.md#request-parameters) lists what
each adapter forwards. Media limits are in [media](media.md).

## JSON response

A non-streaming call returns one `ResponseResource` with every required field
present. The response builder fills documented defaults instead of omitting
unused fields, because a missing required field fails compliance.

The response carries the output items, status, usage, model, and metadata. A
gateway extension may add `metadata.respondi` with the requested model, served
model, and upstream name; see [extensions](#response-extensions).

## Streaming over SSE

Set `"stream": true` to receive `text/event-stream`. Each SSE `data:` payload is
one semantic event, not raw text. Events carry a strictly increasing
`sequence_number`.

The stream opens with response lifecycle events and then emits item and content
events as the provider produces them:

- `response.created`, `response.queued`, `response.in_progress`;
- `response.output_item.added` / `response.output_item.done`;
- `response.content_part.added` / `response.content_part.done`;
- `response.output_text.delta` / `response.output_text.done`;
- `response.refusal.delta` / `response.refusal.done`;
- `response.reasoning.delta` / `response.reasoning.done`;
- `response.reasoning_summary_text.delta` / `...done`;
- `response.reasoning_summary_part.added` / `...done`;
- `response.output_text.annotation.added`;
- `response.function_call_arguments.delta` / `...done`.

A stream always ends with exactly one terminal event:
`response.completed`, `response.failed`, or `response.incomplete`. An `error`
event may precede a failure. The body is streamed; the gateway does not buffer a
full response, only the assembly state needed for the terminal snapshot.

## WebSocket

`GET /v1/responses` upgrades when the handshake carries
`Upgrade: websocket`. The handshake uses the same auth middleware as HTTP.

Each client text frame is one create event:

```json
{"type":"response.create","model":"gpt-4o-mini","store":false,"input":"Hello"}
```

`stream`, `stream_options`, and `background` are rejected by presence: the
WebSocket transport is always streaming. Binary frames are rejected. Server
frames are one JSON streaming event each, with no SSE `data:` prefix and no
`[DONE]` sentinel.

Turns run sequentially; at most one response is in flight per connection. The
connection keeps its most recent turns in a bounded local cache so `store: false`
chains can continue on the same socket. A `previous_response_id` resolves first
from that cache, then from the configured store for `store: true` turns. After a
reconnect, a `store: false` chain that is no longer cached returns
`previous_response_not_found`; a stored turn can be hydrated.

A failed turn is exactly one error envelope:

```json
{
  "type": "error",
  "status": 400,
  "error": {
    "type": "invalid_request_error",
    "code": "invalid_request",
    "message": "...",
    "param": "..."
  }
}
```

Do not expect the SSE pair of an `error` event followed by `response.failed`.
The connection remains usable after a normal failed turn. A failed continuation
evicts the referenced response id so a broken chain is not retried silently.

The connection has a lifetime limit, `server.websocket_connection_limit_secs`
(default 3600 seconds; `0` disables it). At the limit the server sends
`websocket_connection_limit_reached` and closes normally. `max_body_bytes` also
caps one WebSocket message.

## Continuation

`previous_response_id` is gateway state, not an upstream feature. The gateway
prepends the resolved prior input and output items to the new input. Per-request
fields such as `instructions`, tools, sampling parameters, metadata, and
`prompt_cache_key` are not inherited.

Persistence is opt-in: only `store: true` writes a turn. Omitted or
`store: false` does not. `store: true` without a configured backend is
`invalid_request`. A missing, expired, or never-stored id returns
`previous_response_not_found`.

See [persistence](persistence.md) for the store format, retention, and eviction
rules.

## Errors

Errors use the OpenResponses envelope:

```json
{
  "error": {
    "type": "invalid_request_error",
    "code": "invalid_request",
    "message": "request content type must be application/json",
    "param": null
  }
}
```

| Status | Code | When |
|---|---|---|
| `400` | `invalid_request` | Malformed JSON, failed validation, or an unrepresentable feature. |
| `400` | `previous_response_not_found` | The referenced turn is absent, expired, or was never stored. |
| `401` | `invalid_request` | Missing or invalid bearer token. |
| `413` | `invalid_request` | The body exceeds `max_body_bytes`. |
| `415` | `invalid_request` | The content type is not JSON or `+json`. |
| `429` | `too_many_requests` | The concurrency limit is reached. |
| `500` | `server_error` | Internal failure, transform failure, or unexpected upstream condition. |
| `501` | `not_implemented` | `/v1/responses/compact` was called. |

`401`, `403`, `404`, and `504` can also be returned when an upstream call
fails; the gateway maps the upstream status to the OpenResponses error type and
preserves the upstream error code where possible.

Transient upstream failures are retried with linear backoff: timeouts,
connection errors, `408`, `429`, and `5xx`, up to
`upstreams.<name>.retry_attempts`. Non-transient failures are returned
immediately.

Every request receives an `x-request-id` response header. Completion logs carry
the status and latency. The dashboard's in-process metrics are not exposed as a
public `/metrics` endpoint.

## Response extensions

These are gateway extensions, not OpenResponses compliance.

### `usage.cost_usd`

An optional number. It is computed from catalog per-million-token prices when
both input and output prices are known:

- cached input uses `cache_hit`, falling back to `input`;
- uncached input uses `input`;
- output uses `output`.

It is omitted when the model has no known price.

### `metadata.respondi`

A JSON object encoded as a string because OpenResponses `metadata` is
`Record<string>`. It carries:

- `requested_model`: the model as the client wrote it;
- `served_model`: the provider-native model id;
- `upstream`: the configured upstream name.

The gateway adds it only when the client did not set `metadata.respondi`, and
never replaces other metadata keys.

### Reasoning provenance

A reasoning item may carry `format` and `model` gateway extensions describing the
dialect and model that produced its `encrypted_content`. Those values are
informational to clients that do not replay through this gateway. See
[reasoning](reasoning.md).

## Compaction

`POST /v1/responses/compact` is the only unimplemented protocol operation. It
returns `501 not_implemented`. Compaction items and `previous_response_id` work
without it; only the dedicated compact endpoint and the associated WebSocket
chain are deferred.

## Dashboard

The dashboard is documented in [operations](operations.md). It does not change
any `/v1/*` or `/healthz` behavior.
