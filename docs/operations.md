# Operations

Operators use the embedded dashboard, the health endpoint, logs, metrics, and
request IDs to run the gateway.

## Dashboard

The binary serves a read-only operator dashboard at `/ui/`. It shows live
traffic, routing, the model catalog, store state, and redacted configuration.
The live ring never retains request or response bodies, headers, or secrets.
When `[request_log]` is enabled, captured bodies live in a separate database
and appear in the inspector; auth headers are never stored.

- Static assets are public.
- `/ui/api/*` requires `server.api_key` when one is configured. The dashboard
  asks for it once and keeps it in `localStorage`.
- A non-loopback `server.bind` without `server.api_key` is refused at startup.
- `make ui` builds the frontend with Node and esbuild. `make build` and the
  Docker image do it automatically; a cargo-only build embeds a fallback page
  until `ui/dist` exists.
- The dashboard follows the system light/dark preference until the operator
  picks one with the spine's theme key; the choice is remembered.
- `/v1/*` and `/healthz` are unchanged by the dashboard.

Open `http://127.0.0.1:8080/ui/`.

### Dashboard API

The dashboard uses these read-only endpoints:

| Endpoint | Contents |
|---|---|
| `/ui/api/overview` | Live activity, totals, and health summary. |
| `/ui/api/providers` | Configured upstreams, routes, and last activity. |
| `/ui/api/requests` | Recent request metadata, merged with persisted records. |
| `/ui/api/requests/{id}` | One request's routing, usage, timing, error, and captured bodies. |
| `/ui/api/requests/{id}/preview` | Replay stored transforms against a captured native body. |
| `/ui/api/models` | The catalog snapshot, including model scripts and filters. |
| `/ui/api/config` | Redacted configuration. |
| `/ui/api/events` | Server-Sent Events for live activity and totals. |

The in-memory request log is a bounded ring buffer. It carries id, time,
method, path, model, upstream, status, duration, TTFB, stream flag, token usage,
cost, and error. It never carries request or response bodies, headers, or
secrets.

When `[request_log]` is enabled, persisted records add the captured bodies,
provider-native request, effective transforms, and redacted headers. They merge
into the same Requests page and stay available across restarts until retention
or the byte budget removes them.

The dashboard is read-only: it does not create responses or edit configuration.
The inspector replays stored jq transforms locally to explain a record; it does
not resend the request to an upstream.

### Product and design notes

The dashboard's product context is in [`../PRODUCT.md`](../PRODUCT.md), and its
visual system is in [`../DESIGN.md`](../DESIGN.md).

## Health

`GET /healthz` returns:

```json
{"status":"ok"}
```

The Docker image probes it with `respondi healthcheck`. Override the target with
`RESPONDI_HEALTHCHECK_URL` if the server listens somewhere other than
`http://127.0.0.1:8080/healthz`.

## Logging

Logging is configured under `[logging]`:

```toml
[logging]
level = "info"
format = "text" # or "json"
```

`RUST_LOG` overrides `logging.level`. Completion logs include the status and
latency for a request. Secrets are never logged.

## Metrics

Metrics are in-process counters for request totals, failures, streams, upstream
errors, and average latency. They are intended for diagnostics and tests; the
dashboard derives its own totals from the activity ring. There is deliberately
no public `/metrics` endpoint: the public surface stays `/v1/responses`,
`/healthz`, the optional catalog, and the dashboard.

## Request IDs

Every request receives an `x-request-id` response header. The dashboard uses the
same id to correlate a live request with its log entry. WebSocket turns use the
dashboard's request-id concept without an HTTP response header.

## Limits

| Setting | Effect |
|---|---|
| `server.max_body_bytes` | Request body limit and per-message WebSocket limit. |
| `server.max_concurrent_requests` | Requests beyond it receive `too_many_requests`. |
| `server.websocket_connection_limit_secs` | WebSocket lifetime; `0` disables. |
| `server.max_media_parts` | Media parts per request; `0` disables. |
| `server.store_max_inline_media_bytes` | Inline media allowed with `store: true`. |
| `upstreams.<name>.retry_attempts` | Retries for transient upstream failures. |

The gateway maps transient upstream failures to a retry with linear backoff:
timeouts, connection errors, `408`, `429`, and `5xx`.

## Authentication

When `server.api_key` is set, clients must send:

```text
Authorization: Bearer <key>
```

The same middleware protects `/v1/*`, the optional `/v1/models`, and
`/ui/api/*`. `/healthz` and static dashboard assets stay public. A non-loopback
bind without a key is a configuration error.
