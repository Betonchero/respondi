#!/usr/bin/env bash
# Run the OpenResponses compliance suite against the deterministic mock upstream.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SUITE="${COMPLIANCE_DIR:-$ROOT/../openresponses}"
MOCK_PORT="${MOCK_PORT:-9099}"
GATEWAY_PORT="${GATEWAY_PORT:-8080}"
FILTER="${FILTER:-}"

if [[ ! -f "$SUITE/bin/compliance-test.ts" ]]; then
  echo "compliance suite not found at $SUITE; set COMPLIANCE_DIR" >&2
  exit 1
fi

cargo build --manifest-path "$ROOT/Cargo.toml" \
  -p respondi-server -p respondi-mock-upstream

CONFIG="$(mktemp)"
cleanup() {
  rm -f "$CONFIG"
  [[ -n "${GATEWAY_PID:-}" ]] && kill "$GATEWAY_PID" 2>/dev/null || true
  [[ -n "${MOCK_PID:-}" ]] && kill "$MOCK_PID" 2>/dev/null || true
}
trap cleanup EXIT

cat >"$CONFIG" <<EOF
[server]
bind = "127.0.0.1:$GATEWAY_PORT"
max_concurrent_requests = 16

[upstream]
kind = "openai-chat"
base_url = "http://127.0.0.1:$MOCK_PORT/v1"
api_key = "test-key"
default_model = "mock-model"
max_tokens_field = "max_tokens"
timeout_secs = 30
connect_timeout_secs = 5
retry_attempts = 0

[logging]
level = "warn"
EOF

MOCK_UPSTREAM_BIND="127.0.0.1:$MOCK_PORT" \
  "$ROOT/target/debug/respondi-mock-upstream" &
MOCK_PID=$!

"$ROOT/target/debug/respondi" --config "$CONFIG" &
GATEWAY_PID=$!

ready=0
for _ in $(seq 1 50); do
  if "$ROOT/target/debug/respondi" healthcheck \
    --url "http://127.0.0.1:$GATEWAY_PORT/healthz" >/dev/null 2>&1; then
    ready=1
    break
  fi
  sleep 0.1
done
if [[ "$ready" -ne 1 ]]; then
  echo "gateway did not become healthy on port $GATEWAY_PORT" >&2
  exit 1
fi

cd "$SUITE"
if [[ ! -d node_modules ]]; then
  bun install --frozen-lockfile
fi

ARGS=(--base-url "http://127.0.0.1:$GATEWAY_PORT/v1" --api-key test --model mock-model)
if [[ -n "$FILTER" ]]; then
  ARGS+=(--filter "$FILTER")
fi
bun run bin/compliance-test.ts "${ARGS[@]}"
