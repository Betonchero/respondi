# respondi

> Esperanto for *"to answer"*.

`respondi` is a small, local, OpenResponses-compatible gateway written in
Rust. Clients speak only OpenResponses (`POST /v1/responses`, JSON and SSE);
`respondi` translates to upstream providers such as OpenAI Chat Completions.

- Project and design: [`PROJECT.md`](PROJECT.md)
- Implementation plan: [`TASKS.md`](TASKS.md)

**Status:** Phase 0 (bootstrap). The server currently exposes `/healthz`;
the OpenResponses endpoint lands in Phase 2.

## Build and test

```sh
cargo build
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

## Run

```sh
cp respondi.example.toml respondi.toml
cargo run -p respondi-server
```

Or with a one-off bind override:

```sh
RESPONDI_BIND=127.0.0.1:18080 cargo run -p respondi-server
curl http://127.0.0.1:18080/healthz
# {"status":"ok"}
```

Configuration is TOML with environment overrides:

| Variable | Overrides |
|---|---|
| `RESPONDI_BIND` | `server.bind` |
| `RUST_LOG` | `logging.level` |

Secrets use `env:NAME` values, for example `api_key = "env:OPENAI_API_KEY"`.

## Docker

The image is a static musl build on distroless, running as `nonroot`:

```sh
docker build -f docker/Dockerfile -t respondi:local .
docker run --rm -p 127.0.0.1:8080:8080 \
  --read-only --cap-drop=ALL --security-opt no-new-privileges \
  respondi:local
```

Compose (rootless-friendly, read-only rootfs, port bound to loopback):

```sh
cp respondi.example.toml respondi.toml
OPENAI_API_KEY=... docker compose -f docker/compose.yaml up --build
```

## Compliance

Once `POST /v1/responses` exists, run the official suite from the cloned
spec:

```sh
cd ../openresponses
bun run test:compliance \
  --base-url http://127.0.0.1:8080/v1 \
  --api-key test \
  --filter basic-response,streaming-response
```

## License

MIT.
