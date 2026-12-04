# syntax=docker/dockerfile:1
# Pina deterministic hermetic sbpf-linker builder (upstream Rust nightly + sbpf-linker)
#
# Build locally:
#   docker build \
#     --platform=linux/amd64 \
#     --build-arg RUST_NIGHTLY=nightly-2026-09-15 \
#     --build-arg SBPF_LINKER_VERSION=0.1.18 \
#     -f docker/sbf-builder/sbpf-linker.Dockerfile \
#     -t pina-sbf-builder:sbpf-linker-nightly .

ARG BUILDER_RUST_IMAGE=rust:1.100-slim-bookworm
ARG RUNTIME_BASE_IMAGE=debian:bookworm-slim
ARG RUST_NIGHTLY=nightly-2026-09-15
ARG SBPF_LINKER_VERSION=0.1.18

FROM ${BUILDER_RUST_IMAGE} AS linker-builder
ARG SBPF_LINKER_VERSION
RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates pkg-config libssl-dev llvm-dev libclang-dev clang cmake \
    && rm -rf /var/lib/apt/lists/* \
    && cargo install --locked sbpf-linker --version "${SBPF_LINKER_VERSION}" --root /out

FROM ${RUNTIME_BASE_IMAGE}
ARG RUST_NIGHTLY
ARG SBPF_LINKER_VERSION
LABEL org.opencontainers.image.source="https://github.com/pina-rs/pina" \
      org.opencontainers.image.description="Pina deterministic hermetic sbpf-linker builder (${RUST_NIGHTLY}, sbpf-linker ${SBPF_LINKER_VERSION})" \
      org.opencontainers.image.licenses="Apache-2.0"

RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates curl gcc libc6-dev libssl3 \
    && rm -rf /var/lib/apt/lists/* \
    && curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain "${RUST_NIGHTLY}" --component rust-src \
    && useradd -m -u 1000 -s /bin/sh builder \
    && chmod -R a+rX /root/.rustup /root/.cargo

COPY --from=linker-builder /out/bin/sbpf-linker /usr/local/bin/sbpf-linker

ENV RUSTUP_HOME="/root/.rustup" \
    CARGO_HOME="/tmp/cargo" \
    PATH="/root/.cargo/bin:/usr/local/bin:/usr/bin:/bin" \
    SOURCE_DATE_EPOCH="0" \
    CARGO_INCREMENTAL="0" \
    TZ="UTC" \
    LC_ALL="C"

USER builder
WORKDIR /work
