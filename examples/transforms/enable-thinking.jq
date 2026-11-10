if has("reasoning_effort") then
  .chat_template_kwargs.enable_thinking = (.reasoning_effort != "none")
  | del(.reasoning_effort)
else
  .
end
