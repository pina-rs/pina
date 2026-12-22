---
pina: fix
pina_cli: docs
pina_skill: docs
---

# Upgrade pinapod to 0.4.14

Bump the workspace `pinapod` dependency from `0.4.11` to `0.4.14` and refresh the root, `pina_fuzz`, `pina_fuzz/fuzz`, and framework-comparison lock files.

- **0.4.12** adds const-`MAX`-specialized SWAR ASCII UTF-8 validation, fuses compact `Patch::try_update_or_len` into a single pass, adds inline short-copy fast paths, and replaces checked prefix/offset chains with exact width-bounded arithmetic for `PFX <= 2`.
- **0.4.13** adds the opt-in `compact-descriptor` codec engine and compact RFC 3629 UTF-8 validator, and emits `#[cfg_attr(not(target_arch = "bpf"), allow(clippy::large_stack_frames))]` on `#[derive(PinaPod)]` generated items so host `cargo clippy` under `stack-size-threshold = 768` stays clean without crate-wide overrides.
- **0.4.14** tightens SBF UTF-8 validation (`validate_utf8_rfc3629` zero-`.rodata` 8-byte SWAR + 12-bit nibble-mask state machine), delegates `copy_nonoverlapping_fast` directly to `sol_memcpy_` on Solana SBF/BPF targets, and trims redundant checked additions and register spills in compact patch codegen.
- Update the CLI docs and agent skill references to reflect that both Pina's proc macros and `pinapod`'s `#[derive(PinaPod)]` scope host-only `clippy::large_stack_frames` allows automatically.
