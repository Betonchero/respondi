# Reasoning and prompt caching

OpenResponses has three reasoning fields, and `respondi` gives each a distinct
role. Conflating them is how a model receives a blob minted by another provider
and fails.

| Field | Meaning | Replay |
|---|---|---|
| `content` | Raw reasoning trace in the clear. | To any upstream that accepts reasoning, whatever the format. |
| `encrypted_content` | Opaque provider blob: a signature or redacted data. | Only to the dialect and model that minted it. |
| `summary` | Display summary of an encrypted trace. | Never as a raw trace. |

A blob is bound to its provider and model. Anthropic validates its signature,
Gemini validates its thought signature, and an aggregator such as OpenRouter can
serve several vendors behind one wire format. Sending a blob to the wrong model
is at best ignored and at worst rejected.

## Provenance extensions

The gateway records two optional gateway extensions on a reasoning item:

- `format` names the upstream dialect that produced `encrypted_content`, for
  example `anthropic-claude-v1`, `google-gemini-v1`, or
  `bedrock-openai-responses-v1`. It is not the adapter's own name.
- `model` names the model that minted the blob.

`signature` is accepted on input as an alias for `encrypted_content`, so a
trajectory captured from OpenRouter's Responses API replays unchanged. The
gateway emits `encrypted_content` only.

These extensions are optional and ignorable. They are not part of
OpenResponses compliance.

## OpenAI Responses policy

`upstreams.<name>.reasoning-format` controls encrypted reasoning for the
`openai-responses` adapter:

| Value | Decode | Replay |
|---|---|---|
| unset (default) | Drop the blob and the provider `format`; keep raw `content` and `summary`. | Raw `content` only. |
| `infer` | Keep the provider dialect. Infer one only when the blob is the sole representation. Drop `format: "unknown"` and a placeholder blob next to a raw trace. | A blob when `format` is a known dialect. |
| any other string | Stamp that fixed dialect, ignoring the provider's own `format`. | A blob only when `format` equals the configured string. |

Encrypted replay also requires the item's `model` to equal the target model
unless `reasoning-model-check = false` (default `true`). The blob is
model-bound for OpenAI, so the default prevents a blob from reaching a sibling
model behind an aggregator. Set the switch to `false` only for a provider that
accepts a signature across models.

The adapter is stateless: it sends `store: false` and the full input every turn.
With `store: false`, OpenAI returns `encrypted_content` by default;
`include: ["reasoning.encrypted_content"]` remains a compatibility alias. The
adapter does not synthesize that include value; it leaves the client's
`include` untouched.

`infer` is the escape hatch for a deployment that relied on the v0.2.0
OpenRouter-style implicit detection. A fixed value is the operator's assertion
that the provider mints that dialect; the adapter trusts it and matches it
verbatim.

Under `infer`, a blob-only item (as GPT returns, with `content: null` and no
summary) still replays. DeepSeek's placeholder blob, commonly
`<response_id>-0` next to a raw trace, is dropped.

## Anthropic and Gemini

Anthropic and Gemini default to their own dialect and accept
`reasoning-format` as an override. The configured value becomes the literal
format they stamp and match. They keep format-only replay because their
signature is bound to the provider rather than to a model;
`reasoning-model-check` is a Responses concern.

- `anthropic-messages` replays the `thinking` text with its `signature`, or the
  redacted-thinking envelope.
- `gemini-interactions` replays the thought `signature`; its summary is optional
  and may be absent.
- `openai-chat` replays raw traces only and never encrypted state.

A provider's signature is only valid for its own format. A mismatch drops the
blob; the request still succeeds if the item has anything else to replay. An
item with nothing left is dropped. A trajectory moved between providers, or
between models behind an aggregator, loses reasoning continuity but still
works.

## What the adapter table looks like

| Upstream kind | Blob dialect it replays | Behaviour |
|---|---|---|
| `openai-chat` | none | Replays raw `content` as `assistant.reasoning_content`; drops encrypted state. |
| `anthropic-messages` | `anthropic-claude-v1`, or the configured override | Replays `thinking` + `signature`, or the redacted-thinking envelope. |
| `gemini-interactions` | `google-gemini-v1`, or the configured override | Replays the thought `signature`. |
| `openai-responses` | per `reasoning-format` | Unset is raw-only; `infer` detects the dialect; a fixed string is stamped and matched. |

## Summary handling

The two native dialects disagree on the summary.

Anthropic pairs the signature with the thinking text and asks for the block to
be passed back unchanged, so the adapter resends the summary as `thinking`. The
text is not what Anthropic verifies, since the signature carries the reasoning,
but Bedrock-backed routes reject whitespace-only thinking, so replaying the
received text is the portable shape.

Gemini requires only the signature. Its `summary` is optional and a thought step
may carry the signature alone, so the adapter resends a summary when it has one
but never depends on it.

Neither adapter requires the summary, and neither uses it to reconstruct a raw
trace. The OpenAI Responses adapter never replays `summary` as a raw trace.

## Raw traces through `openai-chat`

`openai-chat` replays `reasoning.content` as `assistant.reasoning_content`. That
is the field every OpenAI-compatible reasoning provider reads and streams:
DeepSeek, vLLM, NVIDIA NIM, and SGLang; OpenRouter also accepts it as an alias
for its own `reasoning`.

Do not write or read OpenRouter's `reasoning_details` array. It is
OpenRouter-only and other providers ignore it. A vendor that needs another
spelling can rewrite the encoded body with a jq `request_transforms` script;
`examples/transforms/strip-reasoning-content.jq` removes the field for backends
such as TensorRT-LLM that reject it. See [transforms](transforms.md).

## Replay is the client's obligation

A reasoning item is part of the OpenResponses contract, and an agentic tool loop
needs it back. A client that replays a tool call must send the reasoning item it
was given.

The gateway deliberately keeps no side cache keyed by tool-call id to repair
histories that dropped the item. That shim belongs to Chat Completions clients,
whose schema has no reasoning field, and it fails intermittently when the cache
misses or expires. OpenResponses clients have a place for the item, so a dropped
item is a client bug, not a gateway outage.

## Prompt caching

`prompt_cache_key` is the only cache control on the front door. In OpenAI's
Responses and Chat Completions APIs it is a best-effort routing hint for
implicit prefix caching. It raises the chance that requests sharing a stable
prefix land on the same cache shard, but it does not create, read, scope, or
guarantee a cache entry and never changes the generated answer.

The gateway:

- forwards `prompt_cache_key` unchanged to upstreams that accept it (OpenAI Chat
  Completions, OpenAI Responses, and compatible endpoints). Send the same opaque
  value on every turn and on retries; it is a conversation-scoped routing hint,
  not a content hash;
- does not translate it into another provider's primitive. `cache_salt` (vLLM)
  is cache isolation, `cache_control` (Anthropic, Bedrock) marks explicit cache
  breakpoints, `cachedContents` (Gemini Interactions) creates a cache object,
  and provider session headers drive sticky routing. Those are adapter
  concerns, never OpenResponses fields;
- drops it for providers that cache automatically and expose no key (DeepSeek,
  Gemini Interactions). Dropping a routing hint is safe because it cannot change
  the response;
- leaves body-field renames or removal to per-upstream jq `request_transforms`.
  Where a vendor exposes a body-field equivalent (for example a session id), the
  transform can rename it; header-only controls stay out of scope.

Anthropic gets its own cache behavior from
`upstreams.<name>.anthropic_cache_control`, not from `prompt_cache_key`. See
[upstreams](upstreams.md#anthropic-messages-kind--anthropic-messages).

Explicit cache primitives are never exposed on the OpenResponses front door.
