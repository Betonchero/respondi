# Configuration

`respondi` reads TOML, by default from `respondi.toml` in the working
directory. Pass another file with `--config <path>` (`-c`). If the default file
does not exist, built-in defaults are used.

Configuration is layered:

1. Built-in defaults.
2. The TOML file.
3. Selected environment variables.

Environment overrides win over the file. Secrets may be written as
`env:NAME`, in which case the variable is read at startup and never needs to
appear in the file.

The annotated reference is [`respondi.example.toml`](../respondi.example.toml).
The sections below explain each setting and why it exists.

## Routing model

Model ids are routed as `<upstream>/<model>`:

- `openrouter/liquid/lfm-3-1.7b` routes to the upstream named `openrouter` with
  the native model id `liquid/lfm-3-1.7b`.
- The longest configured upstream prefix wins, matched only at a `/` boundary.
- An unprefixed model uses `server.default_model`; if it is empty and exactly
  one upstream is configured, that upstream is the default.
- When more than one upstream is configured, responses report the qualified
  model id, such as `openai/gpt-4o-mini`.
- A `previous_response_id` continuation keeps the parent turn's upstream and
  native model unless the new request names an explicit prefix.

Upstream names may not be empty, contain `/` or whitespace, or be `.` or `..`.

## `[server]`

| Key | Default | Meaning |
|---|---|---|
| `bind` | `127.0.0.1:8080` | Listen address. |
| `api_key` | unset | When set, clients must send `Authorization: Bearer <key>`. Required when `bind` is not loopback. |
| `default_model` | empty | Fully qualified model used when a request omits one, as `<upstream>/<model>`. |
| `max_body_bytes` | `16777216` (16 MiB) | Largest accepted request body. Also caps one WebSocket message. |
| `max_concurrent_requests` | `64` | Responses handled at once; excess requests receive `too_many_requests`. |
| `websocket_connection_limit_secs` | `3600` | WebSocket lifetime in seconds. `0` disables the limit. |
| `max_media_parts` | `16` | Media parts per request. `0` disables the check. |
| `store_max_inline_media_bytes` | `4096` | Largest decoded inline media payload allowed with `store: true`. |

A non-loopback bind without `api_key` is a startup error.

## `[upstreams.<name>]`

Each table is one provider. The table name is the routing prefix.

| Key | Default | Meaning |
|---|---|---|
| `kind` | `openai-chat` | `openai-chat`, `openai-responses`, `anthropic-messages`, or `gemini-interactions`. |
| `base_url` | `https://api.openai.com/v1` | Provider API base URL. |
| `api_key` | unset | Provider key, or `env:NAME`. |
| `reasoning-format` | unset | Encrypted-reasoning dialect policy. See [reasoning](reasoning.md). |
| `reasoning-model-check` | `true` | Require the minting model to match before replaying encrypted Responses reasoning. |
| `timeout_secs` | `120` | Total request timeout. |
| `connect_timeout_secs` | `10` | Connection-establishment timeout. |
| `retry_attempts` | `2` | Retries for transient failures: timeouts, connection errors, 408, 429, and 5xx. |
| `retry_backoff_ms` | `250` | Base delay between retries; backoff is linear. |
| `scripts_dir` | empty | Directory for relative transform `path` values. |
| `headers` | empty | Extra HTTP headers for every model on this upstream. See [request headers](request-headers.md). |
| `anthropic_version` | `2023-06-01` | Anthropic only: the `anthropic-version` header. |
| `anthropic_cache_control` | `auto` | Anthropic only: `auto` sends a top-level `cache_control` marker; `off` sends none. |

`reasoning-format` may not be empty, may contain at most 64 characters, and may
not be `unknown`, which is reserved for raw-only replay.

Per-model headers live beside per-model transforms:

```toml
[upstreams.openrouter.headers]
"HTTP-Referer" = "https://example.com"
"X-Title" = "respondi"

[upstreams.openrouter.models."deepseek-flash".headers]
"X-Model-Variant" = "flash"
```

Model headers override provider headers with the same case-insensitive name.
`env:NAME` values are resolved at startup and redacted in the dashboard.
Adapter-managed headers such as `Authorization`, `Content-Type`, and `Accept`
may not be set here. The full rules are in [request headers](request-headers.md).

Provider-specific behavior and mapping tables are in [upstreams](upstreams.md).
Request transforms are in [transforms](transforms.md).

## `[catalog]`

The optional `GET /v1/models` extension. See [catalog](catalog.md) for the
response shape and aggregation pipeline.

| Key | Default | Meaning |
|---|---|---|
| `enabled` | `true` | Expose `/v1/models`. |
| `refresh_secs` | `3600` | Rebuild interval. `0` disables periodic refresh. |
| `fetch_timeout_secs` | `10` | Upstream model-list timeout. |
| `upstream_path` | `/models` | Path appended to each upstream base URL. Empty disables discovery. |
| `include` | empty | Glob includes on provider-native ids. Empty includes all. |
| `exclude` | empty | Glob excludes on provider-native ids. Applied after `include`. |
| `cache_dir` | empty | Persist raw source payloads for offline restarts. Empty disables the disk cache. |
| `scripts_dir` | empty | Directory for catalog jq scripts. Falls back to each upstream's `scripts_dir`. |
| `owned_by` | `respondi` | Fallback `owned_by` when the upstream does not provide one. |
| `static_models` | empty | Manual models merged into every enabled upstream. Provider blocks scope them. |
| `transforms` | empty | jq transforms applied to the raw upstream response. |
| `models_dev` | disabled | Optional models.dev enrichment. |
| `providers.<name>` | empty | Per-upstream overrides. |

### `[catalog.models_dev]`

| Key | Default | Meaning |
|---|---|---|
| `enabled` | `false` | Enable models.dev enrichment. |
| `source` | `catalog` | `catalog` includes cost and reasoning options; `models` is smaller; `api` is also accepted. |
| `provider` | unset | models.dev provider id for lookups. Defaults to the upstream name when it matches. |
| `url` | unset | Override the models.dev URL. |
| `path` | unset | Read a pinned local payload instead of fetching. |
| `refresh_secs` | `86400` | models.dev refresh interval. |
| `mode` | `fill` | `fill` keeps discovered values; `override` prefers models.dev. |
| `aliases` | empty | respondi model id to models.dev id mappings. |

### `[catalog.providers.<name>]`

Provider blocks replace global values when present. They may set `enabled`,
`include`, `exclude`, `static_models`, `transforms`, and `models_dev`.

## `[store]`

Persistence for `previous_response_id`. See [persistence](persistence.md).

| Key | Default | Meaning |
|---|---|---|
| `backend` | `off` | `off` or `redb`. |
| `path` | `respondi.db` | Database file. In a container, use a writable volume such as `/data/respondi.db`. |
| `retention` | `7d` | Duration string such as `24h`, `1h 30m`, or `0s` for no expiry. Sub-second values are rejected. |
| `max_bytes` | `268435456` (256 MiB) | On-disk budget. Oldest turns are evicted first. |

`backend = "redb"` requires a non-empty path and a non-zero budget. If the
backend is enabled but the file is not writable, the server fails at startup
rather than accepting turns it cannot persist.

## `[request_log]`

Opt-in request and response body logging. See
[request logging](request-logging.md).

| Key | Default | Meaning |
|---|---|---|
| `enabled` | `false` | Master switch. Off means nothing is persisted. |
| `request_body` | `false` | Store the client request and the provider-native body. |
| `response_body` | `false` | Store the terminal response body. |
| `path` | `respondi-requests.db` | Separate database file. |
| `retention` | `7d` | Duration string; `0s` means no expiry. |
| `cleanup_interval` | `10m` | Background prune interval; `0s` disables the task. |
| `max_bytes` | `268435456` (256 MiB) | On-disk budget. Oldest records are evicted first. |
| `max_body_bytes` | `1048576` (1 MiB) | Per-body cap; larger bodies become a truncation marker. `0` disables the cap. |

The request log is independent of `[store]`. It opens its own file, prunes at
startup, and writes asynchronously. Auth headers are never stored and `env:`
header values stay redacted.

## `[logging]`

| Key | Default | Meaning |
|---|---|---|
| `level` | `info` | Filter directive, as `RUST_LOG` accepts. |
| `format` | `text` | `text` or `json`. |

## Environment variables

| Variable | Overrides |
|---|---|
| `RESPONDI_BIND` | `server.bind` |
| `RESPONDI_API_KEY` | `server.api_key` |
| `RESPONDI_DEFAULT_MODEL` | `server.default_model` |
| `RESPONDI_SCRIPTS_DIR` | every `upstreams.*.scripts_dir` |
| `RESPONDI_CATALOG_CACHE_DIR` | `catalog.cache_dir` |
| `RESPONDI_STORE_BACKEND` | `store.backend` |
| `RESPONDI_STORE_PATH` | `store.path` |
| `RESPONDI_STORE_RETENTION` | `store.retention` |
| `RESPONDI_STORE_MAX_BYTES` | `store.max_bytes` |
| `RESPONDI_REQUEST_LOG_ENABLED` | `request_log.enabled` |
| `RESPONDI_REQUEST_LOG_REQUEST_BODY` | `request_log.request_body` |
| `RESPONDI_REQUEST_LOG_RESPONSE_BODY` | `request_log.response_body` |
| `RESPONDI_REQUEST_LOG_PATH` | `request_log.path` |
| `RESPONDI_REQUEST_LOG_RETENTION` | `request_log.retention` |
| `RESPONDI_REQUEST_LOG_CLEANUP_INTERVAL` | `request_log.cleanup_interval` |
| `RESPONDI_REQUEST_LOG_MAX_BYTES` | `request_log.max_bytes` |
| `RESPONDI_REQUEST_LOG_MAX_BODY_BYTES` | `request_log.max_body_bytes` |
| `RUST_LOG` | `logging.level` |
| `RESPONDI_HEALTHCHECK_URL` | The `healthcheck` command target, default `http://127.0.0.1:8080/healthz` |

Empty environment values are ignored.

## Secrets

Write secrets as `env:NAME`:

```toml
[server]
api_key = "env:RESPONDI_API_KEY"

[upstreams.openai]
api_key = "env:OPENAI_API_KEY"
```

A referenced variable that is not set is a startup error. Secrets are never
logged and the dashboard only reports whether a key is configured.

## Validation and startup failures

The server refuses to start when:

- there are no upstreams;
- an upstream name is invalid;
- `server.default_model` does not start with a configured upstream name and
  `/`;
- a `catalog.providers.<name>` block names an unknown upstream;
- a non-loopback bind has no API key;
- `store.backend` is not `off` or `redb`;
- the store is enabled with an empty path or a zero `max_bytes`;
- retention is positive but below one second;
- a referenced secret environment variable is missing;
- a jq transform cannot be loaded or compiled;
- the store backend is enabled but its path is not writable.

Unknown TOML keys are ignored so a newer configuration can be read by an older
binary, and vice versa.
