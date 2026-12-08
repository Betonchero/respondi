.input |= map(
  if .type == "system_input" then
    .type = "user_input"
  else
    .
  end
)
