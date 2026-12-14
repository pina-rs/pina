---
pina_abi: fix
pina_cli: fix
pina_cpi_renderer: fix
pina_macros: fix
pina_profile: fix
---

# Shrink CLI binaries, trim deps, and track CLI size

- Add a dedicated `[profile.dist]` release profile (`lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, `panic = "abort"`) for distributed `pina` CLI binaries in `build-release.yml` and `performance.yml`.
- Track deterministic `pina` CLI binary size alongside command timings in `scripts/benchmark-cli.ts`, and build `pina_cli` with `--release` in `scripts/profile-tracked-examples.ts`.
- Narrow `pina_profile`'s `object` dependency to `read_core` + `elf` using `ElfFile64`, removing five unused binary format parsers from `pina_profile` and `pina_cli`.
- Replace `cap-tempfile` in `pina_cpi_renderer` with capability-relative atomic temporary file replacement on `cap_std::fs::Dir`, removing `cap-tempfile`, `uuid`, and `rustix-linux-procfs` from the CLI closure.
- Route `js_client` and `dart_client` IDL loading through `parse_codama_root` to avoid duplicate `RootNode` serde monomorphizations.
- Gate `pina_abi`'s `schemars` dependency behind a default-enabled `schema` feature so `pina_macros` no longer pulls `schemars_derive` into downstream Solana program builds.
- Fix the inverted `[profile.release.build-override]` template in `pina init` so build scripts and proc macros compile at `opt-level = 0` instead of `opt-level = 3` with `codegen-units = 1`.
