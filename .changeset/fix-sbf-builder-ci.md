---
pina_cli: patch
---

#### Fix SBF builder Rust base image and cache symlink

Bump the SBF builder stage-1 Rust image to `rust:1.100-slim-bookworm` so `cargo-build-sbf v4.5.0` compiles cleanly, symlink `/opt/solana/platform-tools` into `$HOME/.cache/solana` for `cargo-build-sbf <= 4.4.0` offline compatibility, and add `Cargo.lock` plus host UID mapping to the `sbf-builder` determinism workflow.
