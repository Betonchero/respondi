# Request transforms

Request transforms are small jq programs that rewrite an encoded upstream
request body immediately before it leaves the gateway. They exist to absorb
vendor quirks without adding client-facing fields or a provider-specific config
option.

## Where transforms run

The order for one upstream call is:

1. `respondi-protocol` accepts and validates the OpenResponses request.
2. `respondi-core` converts it to the neutral IR.
3. The selected adapter encodes the provider request body.
4. Request transforms run on that encoded body.
5. The adapter sends the body to the provider.

Transforms therefore see the target API body, not the OpenResponses request
and not the IR:

- `openai-chat` scripts receive a Chat Completions body.
- `openai-responses` scripts receive a Responses API body.
- `anthropic-messages` scripts receive a Messages API body.
- `gemini-interactions` scripts receive an Interactions API body.

A script that renames a field must use the spelling and shape of that target
API. The same script is not portable between adapters.

Transforms apply to both non-streaming and streaming calls, because both go
through the same encoder. They do not run on provider responses, on the
front-door response, or on the model catalog. Catalog reshaping uses the
separate `catalog.transforms` mechanism described in [catalog](catalog.md).

Transforms cannot change the upstream URL, HTTP method, or headers. Those
belong to the adapter. Extra headers are a separate mechanism: see
[request headers](request-headers.md).

## Defining a transform

Every transform has a unique `id` and exactly one source: an inline `script` or
a `path` to a file.

```toml
[[upstreams.openrouter.request_transforms]]
id = "max-tokens"
script = 'if has("max_completion_tokens") then .max_tokens = .max_completion_tokens | del(.max_completion_tokens) else . end'
```

```toml
[[upstreams.openrouter.request_transforms]]
id = "effort"
path = "deepseek-reasoning-effort.jq"
```

A relative `path` is resolved against `upstreams.<name>.scripts_dir`. An
absolute path is used as-is. `scripts_dir` itself may be overridden globally
with `RESPONDI_SCRIPTS_DIR`.

The two forms are mutually exclusive:

```toml
# Invalid: both script and path
[[upstreams.openai.request_transforms]]
id = "bad"
script = "."
path = "other.jq"
```

`id` must not be empty, and two transforms in the same scope may not share an
id. Every script is loaded and compiled at startup. A broken script prevents the
server from starting.

## Scope and precedence

There are two scopes:

- Provider level: applies to every model on that upstream.
- Model level: applies to one provider-native model id.

```toml
# Provider level
[[upstreams.openrouter.request_transforms]]
id = "effort"
script = '.reasoning_effort = "high"'

[[upstreams.openrouter.request_transforms]]
id = "keep"
script = ".additions.keep = true"

# Model level: native id "deepseek-flash", not "openrouter/deepseek-flash"
[[upstreams.openrouter.models."deepseek-flash".request_transforms]]
id = "effort"
script = '.reasoning_effort = "max"'

[[upstreams.openrouter.models."deepseek-flash".request_transforms]]
id = "add"
script = ".additions.add = true"
```

Use the provider-native model id as the table key. The client-facing
`<upstream>/` prefix has already been removed before the adapter applies
transforms.

The effective transform list is built like this:

1. Start with the provider-level transforms in declaration order.
2. Walk the model-level transforms in declaration order.
3. If a model transform has an id already present, replace that provider
   transform in place.
4. Otherwise, append the model transform.

For the example above, `deepseek-flash` runs:

```text
effort (model version) -> keep -> add
```

The replaced transform keeps the provider slot, so `effort` still runs before
`keep`. The model-only `add` runs last. Every other model runs the provider list
unchanged: `effort (provider version) -> keep`.

This means the most specific definition wins by `id`, while the provider's
relative order is preserved.

## Script contract

A request transform is a jq filter that receives the encoded body as `.` and
must produce exactly one JSON object.

```jq
# Valid: returns an object
.data = [10, 20, 30] | .max_tokens = (.data | max)
```

```jq
# Invalid at runtime: returns an array, not an object
[.]
```

The program must produce one output. A runtime error, no output, or a non-object
output fails the request with `server_error`; the error message names the
transform. A failure does not silently send the original body.

The engine is `jaq`, with the standard definitions and JSON definitions
available. Common jq constructs work; provider-specific plugins do not. Scripts
are compiled once at startup, then executed per request.

## Examples

The repository ships ready-to-use scripts in
[`examples/transforms/`](../examples/transforms):

| Script | Purpose |
|---|---|
| `max-tokens.jq` | Rename `max_completion_tokens` to the legacy `max_tokens` field. |
| `deepseek-reasoning-effort.jq` | Map OpenResponses `xhigh` to DeepSeek's `max` effort. |
| `enable-thinking.jq` | Convert `reasoning_effort` into `chat_template_kwargs.enable_thinking` (vLLM/NIM style). |
| `strip-reasoning-content.jq` | Drop replayed `reasoning_content` for servers that reject the field (TensorRT-LLM). |
| `system-to-user.jq` | Rewrite the `system` role to `user` for providers that reject system messages. |
| `gemini-system-input-to-user.jq` | Rewrite Gemini `system_input` steps to `user_input` for models that predate mid-conversation instructions. |

Example configuration:

```toml
[upstreams.openrouter]
scripts_dir = "examples/transforms"

[[upstreams.openrouter.request_transforms]]
id = "max-tokens"
path = "max-tokens.jq"

[[upstreams.openrouter.request_transforms]]
id = "effort"
path = "deepseek-reasoning-effort.jq"

[[upstreams.openrouter.request_transforms]]
id = "thinking"
path = "enable-thinking.jq"
```

Because transforms run last, they can also remove fields the gateway always
emits, add vendor-only wrappers, rename enums, or rewrite roles. If a provider
needs a different spelling on every request, prefer an inline transform over a
new gateway field.

## Catalog transforms are different

`catalog.transforms` are a separate mechanism:

- They run on the raw JSON returned by an upstream's model-list endpoint.
- The output may be any JSON value, including an array.
- They are keyed and ordered by declaration only; there is no per-model scope.
- They run before catalog normalization, not before an LLM request.

Use `request_transforms` for provider request bodies and `catalog.transforms`
for model-list shaping.
