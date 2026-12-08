# Sample request transforms

These jq scripts are referenced from `respondi.toml` with `path` and resolved
against `upstreams.<name>.scripts_dir`. Set
`scripts_dir = "examples/transforms"` to use them as-is, or copy the ones you
need into your own directory. See [`docs/transforms.md`](../../docs/transforms.md)
for ordering and scope.

```toml
[upstreams.openrouter]
scripts_dir = "examples/transforms"

[[upstreams.openrouter.request_transforms]]
id = "max-tokens"
path = "max-tokens.jq"
```

| Script | Purpose |
|---|---|
| `max-tokens.jq` | Rename `max_completion_tokens` to the legacy `max_tokens` field. |
| `deepseek-reasoning-effort.jq` | Map OpenResponses `xhigh` to DeepSeek's `max` effort. |
| `enable-thinking.jq` | Convert `reasoning_effort` into `chat_template_kwargs.enable_thinking` (vLLM/NIM style). |
| `strip-reasoning-content.jq` | Drop replayed `reasoning_content` for servers that reject the field (TensorRT-LLM). |
| `system-to-user.jq` | Rewrite the `system` role to `user` for providers that reject system messages. |
| `gemini-system-input-to-user.jq` | Rewrite Gemini `system_input` steps to `user_input` for models that predate mid-conversation instructions. |

Each transform receives the encoded provider body as `.` and must return a
single JSON object.
