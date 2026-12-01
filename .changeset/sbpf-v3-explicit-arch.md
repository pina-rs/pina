---
pina: none
pina_cli: fix
pina_profile: none
pina_skill: docs
---

# Emit SBPF v3 programs explicitly

`pina build`, the example aliases, and the CI build scripts pass `--arch v3` to `cargo-build-sbf`. Drivers older than 4.4 otherwise default to SBPF v0, which SIMD-0500 rejects for new deploys and upgrades. `pina doctor` requires cargo-build-sbf 4.4 or newer, warns when an older driver still accepts `--arch v3`, and fails when it does not. Profiling looks for the unstripped linker output under `sbpfv3-solana-solana`, which is the target directory `--arch v3` uses.

`pina build --verify` and `pina verify` pin `solana-verify` 0.5.2 and pass `--cargo-build-sbf-args=--arch v3`. 0.5.2 is the first release whose Docker image map includes Solana 4.3.0. The workspace pin is `[workspace.metadata.cli] solana = "4.3.0"` on the Git root Solana Verify mounts. New scaffolds record the same version under `[package.metadata.cli]` and do not add a `[workspace]` table; that package table does not select the image.
