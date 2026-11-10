if has("max_completion_tokens") then
  .max_tokens = .max_completion_tokens | del(.max_completion_tokens)
else
  .
end
