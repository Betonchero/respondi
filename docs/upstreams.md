# Upstreams

Each `[upstreams.<name>]` block selects one adapter kind. The name is the
routing prefix clients use in model ids. The adapter receives the full
OpenResponses-derived IR request and produces that provider's wire format.

| Kind | Provider dialect | Transport |
|---|---|---|
| `openai-chat` | OpenAI Chat Completions and compatible endpoints | JSON or SSE |
| `openai-responses` | OpenAI Responses API and compatible endpoints | JSON or SSE |
| `anthropic-messages` | Anthropic Messages API and compatible endpoints | JSON or SSE |
| `gemini-interactions` | Gemini Interactions API | JSON or SSE |

Upstream transport is always HTTP. The WebSocket front door does not change how
an adapter talks to a provider.

## Routing

- `openrouter/liquid/lfm-3-1.7b` routes to `openrouter` with native model
  `liquid/lfm-3-1.7b`.
- The longest configured prefix wins, matched at a `/` boundary.
- An unprefixed model uses `server.default_model`, or the single configured
  upstream.
- `previous_response_id` continuation keeps the parent route unless the new
  request names an explicit prefix.
- The per-model transform key is the native model id, without the upstream
  prefix.

## Capability matrix

| Capability | `openai-chat` | `openai-responses` | `anthropic-messages` | `gemini-interactions` |
|---|---|---|---|---|
| Text | yes | yes | yes | yes |
| Images | yes | yes | yes | yes |
| Files | rejected | `file_data` only | yes (documents/PDF) | yes (documents/PDF) |
| Video | rejected | rejected | rejected | yes |
| Function tools | yes | yes | yes | yes |
| `allowed_tools` | rejected | rejected | rejected | encoded as an allowed tool choice |
| `background` | rejected | rejected | rejected | rejected |
| Item references | rejected | rejected | rejected | rejected |
| Compaction input | rejected | passed through | rejected | rejected |
| Raw reasoning replay | `reasoning_content` | `reasoning_text` | `thinking` | thought signature |
| Encrypted reasoning replay | no | per `reasoning-format` | own signature | own signature |
| `prompt_cache_key` | forwarded | forwarded | dropped | dropped |

### Request parameters

How each adapter forwards the neutral request fields that are not already in
the capability matrix. "Ignored" means the field is accepted but not sent
upstream; the request still succeeds.

| Parameter | `openai-chat` | `openai-responses` | `anthropic-messages` | `gemini-interactions` |
|---|---|---|---|---|
| `temperature` | forwarded | forwarded | forwarded before `2026-10-21` | ignored (not in the Interactions schema) |
| `top_p` | forwarded | forwarded | forwarded before `2026-10-21` | ignored (not in the Interactions schema) |
| `presence_penalty` | forwarded | forwarded | ignored | ignored |
| `frequency_penalty` | forwarded | forwarded | ignored | ignored |
| `max_output_tokens` | `max_completion_tokens` | forwarded | `max_tokens` | `generation_config.max_output_tokens` |
| `max_tool_calls` | ignored | forwarded | ignored | ignored |
| `top_logprobs` | ignored | `0` accepted (not forwarded); non-zero is `400` | ignored | ignored |
| `parallel_tool_calls` | forwarded | forwarded | `disable_parallel_tool_use` | ignored |
| `metadata` | ignored | forwarded | `metadata.user_id` only | label-compatible entries as `labels` |
| `safety_identifier` | ignored | forwarded | `metadata.user_id` | ignored |
| `include` | ignored | `reasoning.encrypted_content` only | ignored | ignored |

Unsupported features fail before the upstream call with `400 invalid_request`;
parameters marked ignored are accepted and not forwarded. Adapter-specific media
rules are in [media](media.md). Reasoning replay is in
[reasoning](reasoning.md).

## OpenAI Chat Completions (`kind = "openai-chat"`)

Targets Chat Completions, including OpenAI, OpenRouter, DeepSeek, vLLM, NVIDIA
NIM, SGLang, and other compatible endpoints.

```toml
[upstreams.openrouter]
kind = "openai-chat"
base_url = "https://openrouter.ai/api/v1"
api_key = "env:OPENROUTER_API_KEY"
timeout_secs = 120
connect_timeout_secs = 10
retry_attempts = 2
retry_backoff_ms = 250
```

| OpenResponses | Chat Completions |
|---|---|
| `instructions` | leading `system` message |
| user/system/developer message | same role message |
| assistant `function_call` item | `assistant.tool_calls[]` |
| `function_call_output` | `tool` message |
| `input_text` / `input_image` | text / `image_url` part |
| `input_file` | `400 invalid_request` |
| `input_video` | `400 invalid_request` |
| function `tools` / `tool_choice` | same |
| `allowed_tools` | `400 invalid_request` |
| `max_output_tokens` | `max_completion_tokens` |
| `temperature`, `top_p`, `presence_penalty`, `frequency_penalty`, `parallel_tool_calls` | same |
| `text.format` | `response_format` |
| `reasoning.effort` | `reasoning_effort` |
| reasoning `content` | `assistant.reasoning_content` |
| `prompt_cache_key` | `prompt_cache_key` |
| `stream` | `stream: true` with usage |
| `previous_response_id` | resolved by the gateway; never forwarded |

Response mapping covers text, tool calls, usage, finish reasons
(`stop`/`length`/`content_filter`/`tool_calls`), and raw reasoning traces where
the provider exposes them. `reasoning_content` is the field read by DeepSeek,
vLLM, NVIDIA NIM, and SGLang; OpenRouter accepts it as an alias for its own
`reasoning`. OpenRouter's `reasoning_details` array is ignored.

The adapter replays only raw `reasoning.content`. It drops reasoning items that
carry encrypted state, because it cannot know which provider minted the blob.
For a backend that rejects `reasoning_content`, use a jq transform such as
`strip-reasoning-content.jq`. To rename `max_completion_tokens` to the legacy
`max_tokens` field, use `max-tokens.jq`. See [transforms](transforms.md).

## OpenAI Responses (`kind = "openai-responses"`)

Calls `POST {base_url}/responses` with a bearer token. The adapter is stateless:
it sends the full input with `store: false` and never relies on OpenAI-stored
responses.

```toml
[upstreams.openai-responses]
kind = "openai-responses"
base_url = "https://api.openai.com/v1"
api_key = "env:OPENAI_API_KEY"
# reasoning-format = "infer"
# reasoning-model-check = true
```

The same configuration works with OpenRouter's Responses endpoint at
`https://openrouter.ai/api/v1`.

| OpenResponses | Responses |
|---|---|
| `instructions` | top-level `instructions` |
| user/assistant/developer message | flat `message` item (`input_text` / `output_text`) |
| reasoning item | `reasoning` item (`content`, `encrypted_content`) |
| assistant `function_call` item | `function_call` item |
| `function_call_output` | `function_call_output` item |
| function `tools` / `tool_choice` | same |
| `max_output_tokens`, `temperature`, `top_p`, `presence_penalty`, `frequency_penalty` | same |
| `max_tool_calls`, `parallel_tool_calls` | same |
| `text.format` | `text.format` |
| `reasoning.effort` | `reasoning.effort` |
| `metadata`, `safety_identifier`, `prompt_cache_key` | same |
| `include` | same (`reasoning.encrypted_content` only) |
| `stream` | Responses SSE events |
| `previous_response_id` | resolved by the gateway; never forwarded |

It rejects non-zero `top_logprobs` and
`include: ["message.output_text.logprobs"]` with `invalid_request`. It does not
support `background`, `allowed_tools`, item references, video, or file URLs; an
`input_file` with `file_data` is passed through. `text.verbosity`,
`reasoning.summary`, `service_tier`, and `truncation` are accepted at the front
door but are not forwarded.

Reasoning items are labelled according to
`upstreams.<name>.reasoning-format`:

- unset: keep only raw traces and drop encrypted state;
- `infer`: keep the upstream dialect, infer one only when the blob is the sole
  representation, and drop `unknown` or a placeholder next to a raw trace;
- any other string: stamp that fixed dialect and replay only matching blobs.

Encrypted replay also requires the minting `model` to equal the target model
unless `reasoning-model-check = false`. See [reasoning](reasoning.md).

## Anthropic Messages (`kind = "anthropic-messages"`)

Targets the latest Messages API, including inline system turns and
mid-conversation system messages.

```toml
[upstreams.anthropic]
kind = "anthropic-messages"
base_url = "https://api.anthropic.com/v1"
api_key = "env:ANTHROPIC_API_KEY"
# anthropic_version = "2023-06-01"
# anthropic_cache_control = "auto"
```

The adapter sends `x-api-key`, `Authorization: Bearer`, and
`anthropic-version`. The same configuration works with OpenRouter's Messages
endpoint at `https://openrouter.ai/api/v1`.

| OpenResponses | Anthropic Messages |
|---|---|
| `instructions` | top-level `system` |
| system/developer message | positional `role: "system"` message |
| user message | `role: "user"` with text/image/document blocks |
| assistant message | `role: "assistant"` with text blocks |
| reasoning item | `thinking` block (`thinking`, `signature`) |
| redacted reasoning | `redacted_thinking` block (opaque envelope) |
| assistant `function_call` item | `tool_use` block |
| `function_call_output` | `tool_result` block in the next user turn |
| function `tools` / `tool_choice` | `tools` / `tool_choice` |
| `parallel_tool_calls` | `disable_parallel_tool_use` |
| `max_output_tokens` | `max_tokens` (default when omitted) |
| `temperature`, `top_p` | same (dropped from `2026-10-21` on) |
| `safety_identifier`, `metadata.user_id` | `metadata.user_id` |
| `reasoning.effort` | adaptive `thinking` + `output_config.effort` |
| `text.format` | `output_config.format` |
| `prompt_cache_key` | dropped |
| `stream` | Anthropic SSE events |

`anthropic_version` pins the API contract, not the features. Within a version
Anthropic only adds optional inputs, so newer capabilities such as
mid-conversation system messages work under an older header. `2026-10-21` and
later removed the sampling parameters, so the adapter stops sending
`temperature` and `top_p` when one of those is configured.

Anthropic caches only when asked. `anthropic_cache_control = "auto"` (the
default) sends one top-level `cache_control` marker, which the service advances
over the conversation prefix so each turn reads the previous one at the
cache-read rate. `off` sends none; that is the right choice for one-shot prompts
that would only pay the cache-write premium, and for a legacy Bedrock
integration that rejects the top-level field.

Anthropic's `thinking` text is a display summary, so it maps to
`reasoning.summary`; the opaque `signature` maps to
`reasoning.encrypted_content`, and `reasoning.content` stays empty because the
raw trace is not exposed. Redacted thinking is preserved as an opaque JSON
envelope. The adapter resends the summary paired with the signature when
replaying; Bedrock-backed routes reject whitespace-only thinking.

If an upstream rejects mid-conversation system messages, a jq request transform
can rewrite those roles without changing the gateway.

## Gemini Interactions (`kind = "gemini-interactions"`)

Targets the Interactions API in stateless mode (`store: false`), so full
conversation history is resent every turn.

```toml
[upstreams.gemini]
kind = "gemini-interactions"
base_url = "https://generativelanguage.googleapis.com/v1beta"
api_key = "env:GEMINI_API_KEY"
```

The adapter sends the key as `x-goog-api-key`.

| OpenResponses | Gemini Interactions |
|---|---|
| `instructions` | request-level `system_instruction` |
| system/developer message | positional `system_input` step |
| user message | `user_input` step |
| assistant message | `model_output` step |
| reasoning item | `thought` step with `signature` |
| assistant `function_call` item | `function_call` step |
| `function_call_output` | `function_result` step |
| function `tools` / `tool_choice` | `tools` / `generation_config.tool_choice` |
| `allowed_tools` | encoded as an allowed tool choice |
| `max_output_tokens` | `generation_config.max_output_tokens` |
| `temperature`, `top_p` | dropped (not in the Interactions schema) |
| `reasoning.effort` | `generation_config.thinking_level` |
| `text.format` | top-level `response_format` |
| `metadata` | label-compatible entries become top-level `labels` |
| `prompt_cache_key` | dropped |
| `stream` | Interactions SSE |

`reasoning.effort` also requests thinking summaries with
`thinking_summaries = "auto"`. `instructions` maps directly to the request-level
`system_instruction`; system/developer items stay positional as `system_input`
steps, which carry the same authority as the top-level instruction. Because
`system_input` is a Gemini 4 capability, a jq request transform can rewrite
those steps to `user_input` for deprecated models
(`examples/transforms/gemini-system-input-to-user.jq`). `temperature` and `top_p`
are not part of the Interactions `generation_config` schema, so the adapter drops
them instead of sending values Google ignores or will later reject.

Gemini `labels` are narrower than OpenResponses `metadata`: keys must start
with a letter, keys and values are limited to 63 characters, and the allowed
characters are lowercase letters, digits, underscores, and dashes. The adapter
forwards only entries that satisfy that grammar and omits the rest, because
`metadata` is informational, so an entry that does not fit is omitted rather
than failing the request.

Gemini accepts images, documents (`input_file`), and video. The adapter rejects
`background`, item references, and compaction input. Thought signatures are
carried through `reasoning.encrypted_content`; when the client returns them, the
adapter replays the corresponding `thought` and `function_call` steps. If a
client drops reasoning items, tool continuations still work by sending the
`function_result` alone. Gemini needs only the signature for replay; its summary
is optional.

## Prompt caching

`prompt_cache_key` is a best-effort implicit-cache routing hint, not a cache
primitive. It is forwarded unchanged to OpenAI Chat Completions and OpenAI
Responses, and dropped by Anthropic Messages and Gemini Interactions. It is
never translated into `cache_salt`, `cache_control`, `cachedContents`, or
session headers. See [reasoning](reasoning.md#prompt-caching).

## Adding a provider

Use the recipe in [architecture](architecture.md#extending-the-gateway). A new
provider is a new `upstream-*` crate plus a config entry; the front door stays
OpenResponses-only.
