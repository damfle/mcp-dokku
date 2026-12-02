# syntax=docker/dockerfile:1
# Multi-stage build for mcp-dokku. Build: podman build -t mcp-dokku .
# Run (mount your ssh key + config, run as non-root):
#   podman run --rm -i \
#     -v "$HOME/.ssh:/home/mcp/.ssh:ro" \
#     -v "$PWD/config.toml:/etc/mcp-dokku/config.toml:ro" \
#     -e DOKKU_MCP_CONFIG=/etc/mcp-dokku/config.toml \
#     mcp-dokku

FROM docker.io/library/rust:1.99 AS build
WORKDIR /build
# Copy the toolchain pin first so `rustup target add` installs into the
# pinned toolchain (1.99.0), not the image default.
COPY Cargo.toml rust-toolchain.toml ./
# Static musl binary so the final alpine stage needs no glibc loader.
# TARGETARCH is provided automatically by buildkit/podman (amd64, arm64).
ARG TARGETARCH
RUN case "$TARGETARCH" in \
      x86_64|amd64)  T=x86_64-unknown-linux-musl ;; \
      arm64|aarch64) T=aarch64-unknown-linux-musl ;; \
      *) echo "unsupported TARGETARCH: $TARGETARCH" >&2; exit 1 ;; \
    esac \
    && rustup target add "$T" \
    && printf '%s' "$T" > /rust-target
COPY src ./src
# No committed Cargo.lock (project policy): resolve fresh at build time.
RUN cargo build --release --target "$(cat /rust-target)"

FROM docker.io/library/alpine:3.22
# The server shells out to ssh, so the runtime needs an ssh client.
RUN apk add --no-cache ca-certificates openssh-client dumb-init \
    && adduser -D -u 10001 mcp \
    && mkdir -p /home/mcp/.ssh /etc/mcp-dokku \
    && chown -R mcp:mcp /home/mcp
COPY --from=build /build/target/*/release/mcp-dokku /usr/local/bin/mcp-dokku
USER mcp
ENV HOME=/home/mcp
ENTRYPOINT ["/usr/bin/dumb-init", "--", "/usr/local/bin/mcp-dokku"]
