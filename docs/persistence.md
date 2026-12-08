# Persistence and continuation

`previous_response_id` is gateway-owned state. The gateway can run completely
stateless, or persist stored turns in a local `redb` database.

## Opt-in per request

Persistence is explicit:

- `store: true` writes the turn.
- Omitted or `store: false` never writes.
- `store: true` without a configured backend returns `400 invalid_request`.
- `response.store` reports whether the write succeeded.

A turn is the resolved input plus output items. It never stores `instructions`,
tools, sampling parameters, metadata, or `prompt_cache_key`. Those remain
per-request and are not replayed by `previous_response_id`.

A stored turn is plaintext local storage. Treat access to the database file as
access to conversation history.

## Continuation

On a continuation the gateway resolves `previous_response_id`, loads the turn,
and prepends its input and output items to the new request input. The new request
then supplies its own `instructions` and other per-request fields.

The parent route is also kept: the continuation uses the parent's upstream and
native model unless the new request names an explicit prefix. This keeps a
conversation on the provider that holds its reasoning state.

A missing, expired, or never-stored id returns `previous_response_not_found`.

## Backend

Set `store.backend = "redb"`:

```toml
[store]
backend = "redb"
path = "respondi.db"
retention = "7d"
max_bytes = 268435456
```

| Key | Default | Meaning |
|---|---|---|
| `backend` | `off` | `off` or `redb`. |
| `path` | `respondi.db` | One local database file. |
| `retention` | `7d` | Duration string such as `24h`, `1h 30m`, or `0s` for no expiry. |
| `max_bytes` | `268435456` (256 MiB) | Total on-disk budget. |

`retention` has one-second resolution; a positive value below one second is
rejected. Expired turns are treated as misses. When `max_bytes` is exceeded, the
oldest turns are evicted first.

The backend is `redb` 4.5, a pure-Rust embedded key-value database. If the
backend is enabled but its path is not writable, the server fails at startup
instead of accepting turns it cannot persist.

## WebSocket continuation

The WebSocket transport keeps its most recent turns in a bounded
connection-local cache, so `store: false` chains continue on the same socket
without any database.

Resolution order for `previous_response_id`:

1. The connection-local cache.
2. The configured `redb` store for `store: true` turns.

After a reconnect, a `store: false` chain is gone unless the turn was stored.
It returns `previous_response_not_found`. A `store: true` turn can be hydrated
from the store.

A failed continuation evicts the referenced response id, including failures
detected before the upstream call. This prevents a broken chain from being
retried silently.

## Container storage

The Docker image keeps a read-only root filesystem. Mount a writable `/data`
volume owned by `65532:65532` when persistence is enabled:

```sh
docker run --rm -p 127.0.0.1:8080:8080 \
  --read-only --cap-drop=ALL --security-opt no-new-privileges \
  -e RESPONDI_STORE_BACKEND=redb \
  -e RESPONDI_STORE_PATH=/data/respondi.db \
  -v "$PWD/respondi-data:/data" \
  respondi:local
```

Back up the store by copying the single database file while the gateway is
stopped, or by snapshotting the volume. Deleting the file removes all stored
turns.

## Request log is separate

`[request_log]` is not a second store backend. It writes inspectable bodies to
its own file, never feeds `previous_response_id`, and is off by default. See
[request logging](request-logging.md).

## Compaction

`POST /v1/responses/compact` remains `501 not_implemented`. Item expansion, key
management, compact-window semantics, and `websocket-compact-new-chain` are the
deferred part. The rest of `previous_response_id` works without compaction.
