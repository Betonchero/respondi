# syntax=docker/dockerfile:1.7

# Build the dashboard first. The Rust build embeds ui/dist into the binary.
# The dashboard output is architecture-independent, so build it once on the
# build platform and copy it into each target-architecture builder.
FROM --platform=$BUILDPLATFORM node:22-slim AS ui

WORKDIR /src
COPY ui/package.json ui/package-lock.json ./
RUN npm ci
COPY ui ./
RUN npm run build

# Build a static musl binary so the final image needs no libc.
FROM rust:1-slim-bookworm AS builder

ARG TARGETARCH

RUN apt-get update \
    && apt-get install -y --no-install-recommends musl-tools pkg-config \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY --from=ui /src/dist ./ui/dist

RUN mkdir -p /data

RUN ARCH="${TARGETARCH:-amd64}" \
    && case "$ARCH" in \
        amd64) RUST_TARGET=x86_64-unknown-linux-musl ;; \
        arm64) RUST_TARGET=aarch64-unknown-linux-musl ;; \
        *) echo "unsupported TARGETARCH: $ARCH" >&2; exit 1 ;; \
    esac \
    && rustup target add "$RUST_TARGET" \
    && cargo build --release --locked --target "$RUST_TARGET" -p respondi-server \
    && cp "target/$RUST_TARGET/release/respondi" /usr/local/bin/respondi

# Distroless: no shell, no package manager, non-root by default.
FROM gcr.io/distroless/static-debian12:nonroot

COPY --from=builder /usr/local/bin/respondi /usr/local/bin/respondi
# The optional store writes here. The directory is owned by the nonroot user
# so a named or bind-mounted volume can be used with a read-only rootfs.
COPY --from=builder --chown=65532:65532 /data /data

# Inside a container the process must listen on all interfaces to be reachable.
ENV RESPONDI_BIND=0.0.0.0:8080
ENV RUST_LOG=info

USER nonroot:nonroot
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 \
    CMD ["/usr/local/bin/respondi", "healthcheck"]
ENTRYPOINT ["/usr/local/bin/respondi"]
