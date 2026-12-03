---
pina_cli: minor
---

#### Add native hermetic SBF verified builder

`pina build --verify` now uses Pina's native two-phase air-gapped container builder by default (with `--network=none`, `--read-only`, `--cap-drop=ALL`, `--security-opt=no-new-privileges`, content-addressed host `cargo vendor --locked` caching, and SHA-256-pinned `anza-xyz/platform-tools` releases up to `v1.58` / Rust `1.95.0` / Agave `4.4.2`), emitting in-toto v1 / v2 verified build records with Pina-free reproduction steps (`requiresPina: false`). Legacy `solana-verify 0.5.2` remains available via `--solana-verify`.

Added `pina verify toolchains` to inspect the built-in or Day-0 `--catalog` SBF toolchain catalog, and `[verify]` configuration support in `pina.toml`.
