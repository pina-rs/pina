---
pina: breaking
pina_abi: breaking
pina_cli: breaking
pina_macros: breaking
pina_skill: patch
---

# ABI 0.22: unified types and synthesized auto transitions

- Advance `pina_abi::ABI_VERSION` to `0.22` (dropping legacy 0.20/0.21 converters and `--pin-legacy`) and introduce the unified `WireType` AST, `DefinedTypeSchema` (`manifest.definedTypes`), and deterministic automatic transition planner (`AutomaticMovePlan`, `plan_automatic_transition`, `collapse_automatic_chain`).
- Canonicalize wire-equivalent surface spellings (`u64` / `PodU64`, `Address` / `Pubkey`, `Option<T>` / `PodOption<T>`) in schema hashes while keeping `Address` distinct from `[u8; 32]`, and hash only wire-semantic fields in `ProcessContract::wire_sha256`.
- Deduplicate `PublicationLedger` into a top-level `frozen` pin table with `processSha256` pins and per-receipt `freezes` flags so devnet/localnet deploys do not permanently freeze versions.
- Synthesize automatic fixed-layout transitions (including cycle-decomposed swaps, self-copy elimination, zero-fill coalescing, and collapsed multi-hop automatic jumps via `plan_migration_bounded`) directly inside `pina_macros` with zero checked-in automatic `.rs` transition files.
- Replace generated per-program `build.rs` scripts and `tests/abi_layout.rs` files with direct `include_bytes!` manifest tracking in `pina_macros`, `ABI_VERSION` / `SCHEMA_SHA256` constants on migrated structs, and `pina abi layout`.
