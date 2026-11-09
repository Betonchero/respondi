# syntax=docker/dockerfile:1.7

# Build a static musl binary so the final image needs no libc.
FROM rust:1-slim-bookworm AS builder

RUN apt-get update \
    && apt-get install -y --no-install-recommends musl-tools pkg-config \
    && rm -rf /var/lib/apt/lists/* \
    && rustup target add x86_64-unknown-linux-musl

WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN cargo build --release --locked --target x86_64-unknown-linux-musl -p respondi-server

# Distroless: no shell, no package manager, non-root by default.
FROM gcr.io/distroless/static-debian12:nonroot

COPY --from=builder /src/target/x86_64-unknown-linux-musl/release/respondi /usr/local/bin/respondi

# Inside a container the process must listen on all interfaces to be reachable.
ENV RESPONDI_BIND=0.0.0.0:8080
ENV RUST_LOG=info

USER nonroot:nonroot
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/respondi"]
