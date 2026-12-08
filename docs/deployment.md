# Deployment

The container is a static musl build on distroless, running as `nonroot`
(65532), with a read-only root filesystem and no capabilities.

## Image

- Multi-stage build: `rust:*-slim` builder to
  `gcr.io/distroless/static-debian12:nonroot`.
- Static `x86_64-unknown-linux-musl` (or `aarch64`) binary, rustls only, no
  OpenSSL, no shell in the final image.
- Runs as UID/GID `65532`, no writable root filesystem, no capabilities.
- Multi-arch via `docker buildx` (`linux/amd64`, `linux/arm64`).
- Healthcheck runs the binary itself (`respondi healthcheck`) because distroless
  has no shell or `curl`.

Build:

```sh
docker build -f docker/Dockerfile -t respondi:local .
```

Build both supported architectures:

```sh
docker buildx build \
  --platform linux/amd64,linux/arm64 \
  -f docker/Dockerfile -t respondi:local .
```

On a `v*` tag, the release workflow publishes a multi-arch manifest to GHCR:

```sh
docker pull ghcr.io/betonchero/respondi:v0.4.0
docker pull ghcr.io/betonchero/respondi:latest
```

Docker selects `linux/amd64` or `linux/arm64` from the manifest.

Package page: [respondi on GHCR](https://github.com/Betonchero/respondi/pkgs/container/respondi)

## Run

The container binds `0.0.0.0`, so it refuses to start without
`RESPONDI_API_KEY` or `server.api_key` in the mounted configuration.

```sh
RESPONDI_API_KEY=... docker run --rm -p 127.0.0.1:8080:8080 \
  --read-only --cap-drop=ALL --security-opt no-new-privileges \
  -e RESPONDI_API_KEY \
  respondi:local
```

The image includes a `HEALTHCHECK` that runs `respondi healthcheck`. Override
the probe target with `RESPONDI_HEALTHCHECK_URL` if the server listens somewhere
other than `127.0.0.1:8080`.

## Store volume

The root filesystem stays read-only. To enable `store: true`, mount a writable
volume at `/data` and point the store at it:

```sh
mkdir -p ./respondi-data
sudo chown 65532:65532 ./respondi-data

docker run --rm -p 127.0.0.1:8080:8080 \
  --read-only --cap-drop=ALL --security-opt no-new-privileges \
  -e RESPONDI_API_KEY \
  -e RESPONDI_STORE_BACKEND=redb \
  -e RESPONDI_STORE_PATH=/data/respondi.db \
  -v "$PWD/respondi-data:/data" \
  respondi:local
```

`/data` is owned by `65532:65532` in the image. If the backend is enabled but
its path is not writable, the server fails at startup instead of accepting turns
it cannot persist.

Back up the store by copying the single database file while the gateway is
stopped, or by snapshotting the volume. Deleting that file removes all stored
turns.

## Compose

Compose runs the same image with the hardened defaults:

```sh
OPENAI_API_KEY=... RESPONDI_API_KEY=... \
  docker compose -f docker/compose.yaml up --build
```

The compose file enables the response store and mounts the `respondi-data`
named volume at `/data`, so `store: true` turns survive container restarts while
the root filesystem stays read-only.

## Rootless and Podman

The same flags work with Docker rootless mode and Podman:

```sh
docker run --user 65532:65532 --read-only --cap-drop=ALL \
  --security-opt no-new-privileges ...
```

The compose file also sets `read_only: true`, `tmpfs: [/tmp]`, drops
capabilities, and binds the port to `127.0.0.1`.

## Kubernetes

Use a `securityContext` that keeps the container non-root and read-only:

```yaml
securityContext:
  runAsNonRoot: true
  runAsUser: 65532
  runAsGroup: 65532
  readOnlyRootFilesystem: true
  allowPrivilegeEscalation: false
  capabilities:
    drop: ["ALL"]
```

For the store, use an `emptyDir` for disposable storage or a PVC for durable
storage, and set `fsGroup: 65532` so the non-root process can write it.

## Verified behavior

Verified with `--read-only --cap-drop=ALL --security-opt no-new-privileges`: the
container runs as `nonroot` (65532), reports healthy, and serves both JSON and
SSE `POST /v1/responses`.
