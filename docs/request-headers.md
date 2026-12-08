# Extra request headers

`respondi` can attach extra HTTP headers to an upstream request. Provider-level
headers apply to every model on that upstream; per-model headers add to or
override them. They are configured next to request transforms, not on the
OpenResponses front door.

## Configuration

```toml
[upstreams.openrouter]
kind = "openai-chat"
base_url = "https://openrouter.ai/api/v1"
api_key = "env:OPENROUTER_API_KEY"

[upstreams.openrouter.headers]
"HTTP-Referer" = "https://example.com"
"X-Title" = "respondi"
"X-Custom-Key" = "env:MY_CUSTOM_HEADER"

[upstreams.openrouter.models."deepseek-flash".headers]
"X-Model-Variant" = "flash"
```

- Provider headers apply to every request to that upstream, including the
  catalog `/models` discovery request.
- Model headers apply only to that provider-native model id. The client-facing
  `<upstream>/` prefix is not part of the model key.
- A model header overrides a provider header with the same case-insensitive
  name. Other provider headers remain.
- Header names and values are validated at startup. A bad configuration
  prevents the server from starting.

## Secrets

A value written as `env:NAME` is read from the environment at startup and is
treated as a secret:

```toml
[upstreams.example.headers]
"X-Custom-Key" = "env:EXAMPLE_CUSTOM_KEY"
```

The dashboard shows `env:NAME` (and marks the value redacted); it never sends
the resolved value to the browser. Use `env:` for any header value that is a
credential. A literal value is shown as written.

## Reserved headers

The adapter owns the transport and authentication headers. These names may not
be set through `headers`:

- `authorization`
- `x-api-key`
- `x-goog-api-key`
- `anthropic-version`
- `content-type`
- `accept`
- `content-length`
- `host`
- `connection`
- `transfer-encoding`

Use `api_key`, `anthropic_version`, or the adapter's own settings for those.
This keeps a custom header from breaking buffered or streaming transport.

## What they are not

Headers are not request transforms. A jq request transform operates on the
encoded JSON body and cannot change the URL, HTTP method, or headers. Extra
headers apply to both buffered and streaming calls, after the body has been
encoded and transformed.

## Dashboard

The Models page shows the effective header count for each model and lists the
effective headers in the model drawer, alongside the request scripts. The
Settings page lists the provider-level headers. `env:` values are always shown
as their environment-variable reference, never as the resolved secret.
