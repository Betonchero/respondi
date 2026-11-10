# Reshape OpenRouter's /models response into the canonical catalog fields.
#
# The built-in normalizer already understands most OpenRouter fields. This
# script is an example of taking full control when an upstream's shape drifts
# or when you want to keep only a subset of its metadata.

.data |= map({
  id,
  object: "model",
  created: (.created // 0),
  owned_by: "openrouter",
  display_name: .name,
  context_window: (.context_length // .top_provider.context_length),
  max_output_tokens: .top_provider.max_completion_tokens,
  capabilities: {
    vision: ((.architecture.input_modalities // []) | index("image") != null),
    tools: ((.supported_parameters // []) | index("tools") != null),
    structured_output: ((.supported_parameters // []) | index("structured_outputs") != null)
  },
  reasoning: (
    if .reasoning then
      {
        effort_levels: (
          (.reasoning.supported_efforts // [])
          | map({value: ., display: (. | ascii_upcase)})
        ),
        default_effort_level: .reasoning.default_effort
      }
    else
      null
    end
  ),
  pricing: (
    if .pricing then
      {
        input: ((.pricing.prompt // "0") | tonumber * 1000000),
        output: ((.pricing.completion // "0") | tonumber * 1000000),
        cache_hit: ((.pricing.input_cache_read // "0") | tonumber * 1000000),
        cache_create: ((.pricing.input_cache_write // "0") | tonumber * 1000000)
      }
    else
      null
    end
  )
})
