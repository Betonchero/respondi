.messages |= map(
  if .role == "system" then
    .role = "user"
  else
    .
  end
)
