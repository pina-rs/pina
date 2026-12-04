# syntax=docker/dockerfile:1
# Pina deterministic hermetic SBF builder (cargo-build-sbf + SHA-256-verified platform-tools)
#
# Build any pinned platform-tools / cargo-build-sbf pair locally without waiting for a release:
#   docker build \
#     --platform=linux/amd64 \
#     --build-arg PLATFORM_TOOLS_VERSION=v1.58 \
#     --build-arg PLATFORM_TOOLS_SHA256=7b82eb420b5aebd1e5590db0ae25c523eca06724d4238ae02139690535636c37 \
#     --build-arg DRIVER_VERSION=4.6.0 \
#     -f docker/sbf-builder/Dockerfile \
#     -t pina-sbf-builder:v1.58-cbf4.6.0 .

ARG BUILDER_RUST_IMAGE=rust:1.100-slim-bookworm
ARG RUNTIME_BASE_IMAGE=debian:bookworm-slim
ARG DRIVER_VERSION=4.6.0
ARG PLATFORM_TOOLS_VERSION=v1.58
ARG PLATFORM_TOOLS_SHA256=7b82eb420b5aebd1e5590db0ae25c523eca06724d4238ae02139690535636c37
ARG PLATFORM_TOOLS_URL=https://github.com/anza-xyz/platform-tools/releases/download/${PLATFORM_TOOLS_VERSION}/platform-tools-linux-x86_64.tar.bz2

FROM ${BUILDER_RUST_IMAGE} AS driver-builder
ARG DRIVER_VERSION
RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates pkg-config libssl-dev \
    && rm -rf /var/lib/apt/lists/* \
    && cargo install --locked cargo-build-sbf --version "${DRIVER_VERSION}" --root /out

FROM ${RUNTIME_BASE_IMAGE} AS tools-fetcher
ARG PLATFORM_TOOLS_VERSION
ARG PLATFORM_TOOLS_SHA256
ARG PLATFORM_TOOLS_URL
RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates curl bzip2 \
    && rm -rf /var/lib/apt/lists/* \
    && mkdir -p "/opt/solana/platform-tools/${PLATFORM_TOOLS_VERSION}/platform-tools" \
    && curl -fsSL "${PLATFORM_TOOLS_URL}" -o /tmp/platform-tools.tar.bz2 \
    && echo "${PLATFORM_TOOLS_SHA256}  /tmp/platform-tools.tar.bz2" | sha256sum -c - \
    && tar -xjf /tmp/platform-tools.tar.bz2 -C "/opt/solana/platform-tools/${PLATFORM_TOOLS_VERSION}/platform-tools" \
    && rm -f /tmp/platform-tools.tar.bz2 \
    && chmod -R a+rX /opt/solana

FROM ${RUNTIME_BASE_IMAGE}
ARG PLATFORM_TOOLS_VERSION
ARG DRIVER_VERSION
LABEL org.opencontainers.image.source="https://github.com/pina-rs/pina" \
      org.opencontainers.image.description="Pina deterministic hermetic Solana SBF builder (${PLATFORM_TOOLS_VERSION}, cargo-build-sbf ${DRIVER_VERSION})" \
      org.opencontainers.image.licenses="Apache-2.0"

RUN apt-get update && apt-get install -y --no-install-recommends \
        gcc libc6-dev libssl3 \
    && rm -rf /var/lib/apt/lists/* \
    && useradd -m -u 1000 -s /bin/sh builder

COPY --from=driver-builder /out/bin/cargo-build-sbf /usr/local/bin/cargo-build-sbf
COPY --from=tools-fetcher /opt/solana /opt/solana

ENV SOLANA_PLATFORM_TOOLS_DIR="/opt/solana/platform-tools" \
    PATH="/opt/solana/platform-tools/${PLATFORM_TOOLS_VERSION}/platform-tools/rust/bin:/opt/solana/platform-tools/${PLATFORM_TOOLS_VERSION}/platform-tools/llvm/bin:/usr/local/bin:/usr/bin:/bin" \
    RUSTC="/opt/solana/platform-tools/${PLATFORM_TOOLS_VERSION}/platform-tools/rust/bin/rustc" \
    CARGO="/opt/solana/platform-tools/${PLATFORM_TOOLS_VERSION}/platform-tools/rust/bin/cargo" \
    SOURCE_DATE_EPOCH="0" \
    CARGO_INCREMENTAL="0" \
    TZ="UTC" \
    LC_ALL="C"

USER builder
WORKDIR /work
