# Strip replayed reasoning from an assistant turn.
#
# The gateway replays raw reasoning traces as `reasoning_content` on the
# assistant message, which DeepSeek, vLLM, NVIDIA NIM and OpenRouter read.
# Some OpenAI-compatible servers reject the field as unknown instead (for
# example TensorRT-LLM), so drop it for those deployments. Reasoning is still
# returned to the client; only the upstream request loses it.
.messages |= map(if type == "object" then del(.reasoning_content) else . end)
