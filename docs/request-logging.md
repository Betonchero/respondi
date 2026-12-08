# Request logging

`respondi` can keep the bodies of finished exchanges so the dashboard can show
exactly what the client sent, what the adapter sent upstream, and what came
back. It is off by default, stored in its own `redb` file, and independent of
the `previous_response_id` store.

## Configuration

```toml
[request_log]
enabled = true
request_body = true
response_body = true
path = "respondi-requests.db"
retention = "7d"
cleanup_interval = "10m"
max_bytes = 268435456
max_body_bytes = 1048576
```

| Key | Default | Meaning |
|---|---|---|
| `enabled` | `false` | Master switch. Off means nothing is persisted. |
| `request_body` | `false` | Store the OpenResponses request and the provider-native body. |
| `response_body` | `false` | Store the terminal `ResponseResource` body. |
| `path` | `respondi-requests.db` | The separate database file. |
| `retention` | `7d` | How long a record stays inspectable; `0s` means no expiry. |
| `cleanup_interval` | `10m` | How often expired records are pruned; `0s` disables the task. |
| `max_bytes` | `256 MiB` | Total on-disk budget. Oldest records are evicted first. |
| `max_body_bytes` | `1 MiB` | Largest captured body; a larger body becomes a truncation marker. `0` disables the cap. |

The log opens at startup, prunes expired records, and then a background task
prunes on `cleanup_interval`. Writes happen asynchronously, so a slow disk never
adds latency to a provider call.

Every key also has an environment override:

| Variable | Overrides |
|---|---|
| `RESPONDI_REQUEST_LOG_ENABLED` | `enabled` |
| `RESPONDI_REQUEST_LOG_REQUEST_BODY` | `request_body` |
| `RESPONDI_REQUEST_LOG_RESPONSE_BODY` | `response_body` |
| `RESPONDI_REQUEST_LOG_PATH` | `path` |
| `RESPONDI_REQUEST_LOG_RETENTION` | `retention` |
| `RESPONDI_REQUEST_LOG_CLEANUP_INTERVAL` | `cleanup_interval` |
| `RESPONDI_REQUEST_LOG_MAX_BYTES` | `max_bytes` |
| `RESPONDI_REQUEST_LOG_MAX_BODY_BYTES` | `max_body_bytes` |

Booleans accept `true` or `false`; durations accept the same strings as the TOML
file, such as `24h` or `1h 30m`. Empty environment values are ignored.

## What is stored

A record carries the same routing, status, latency, token, and cost fields as
the live Requests page, plus:

- the client-facing OpenResponses request body;
- the provider-native body before request transforms ran;
- the provider-native body exactly as sent, after transforms;
- the effective transforms and custom headers;
- the terminal `ResponseResource` JSON for buffered and streaming responses.

The native body is the adapter's encoded request for its own API, not another
OpenResponses document. That is what makes the inspector useful: it shows the
translation and the transforms side by side.

Streaming responses are stored when the terminal event arrives. A stream that
never reaches `response.completed`, `response.incomplete`, or `response.failed`
has no recorded response body. WebSocket turns are logged with `WS` as the
method.

## Privacy

- Auth headers are never stored. The adapter owns `Authorization`, `X-Api-Key`,
  `X-Goog-Api-Key`, and `Anthropic-Version`.
- A header value written as `env:NAME` is redacted. The record keeps the
  variable reference, never the resolved secret.
- The default posture is unchanged: with `enabled = false` nothing is written
  and no file is created.
- A body larger than `max_body_bytes` is replaced by
  `{"truncated": true, "bytes": N}` rather than partially stored.

## Inspector

The Requests page merges live ring entries with persisted records, so a call
stays visible after the ring rolls over or the process restarts. Open a call
and choose **Inspect** when a body was captured.

The inspector shows:

- the OpenResponses request on the left;
- the native request on the right, with its headers and transform switches;
- the terminal response below.

Toggling a transform calls `POST /ui/api/requests/{id}/preview`, which replays
the stored jq scripts against the retained pre-transform body. This lets an
operator see which transform changed which field without sending another
request. The replay uses the stored script text, not the current file, so a
record remains reproducible after the configuration changes.

## Store boundary

The request log is not the response store. `store: true` still controls
`previous_response_id` persistence and still writes only the resolved input and
output items. The request log never feeds continuation history and never
changes a response.
