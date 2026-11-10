# Sample request transforms

These jq scripts are referenced from `respondi.toml` with `path` and resolved
against `upstream.scripts_dir`. Set `scripts_dir = "examples/transforms"` to use
them as-is, or copy the ones you need into your own directory.

```toml
[upstream]
scripts_dir = "examples/transforms"

[[upstream.request_transforms]]
id = "max-tokens"
path = "max-tokens.jq"
```

| Script | Purpose |
|---|---|
| `max-tokens.jq` | Rename `max_completion_tokens` to the legacy `max_tokens` field. |
| `deepseek-reasoning-effort.jq` | Map OpenResponses `xhigh` to DeepSeek's `max` effort. |
| `enable-thinking.jq` | Convert `reasoning_effort` into `chat_template_kwargs.enable_thinking` (vLLM/NIM style). |
| `system-to-user.jq` | Rewrite the `system` role to `user` for providers that reject system messages. |

Each transform receives the encoded Chat Completions body as `.` and must
return a single JSON object.
