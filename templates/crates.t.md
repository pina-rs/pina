<!-- {@cratePinaOverview} -->

`pina` is a `no_std`, allocation-free Solana smart contract framework built on `pinocchio` and `pinapod`. It provides discriminator-first zero-copy account, instruction, and event layouts, composable `AccountView` validation chains, borrow-guarded typed account loaders, typed CPI builders, framework-managed ABI migrations, and opt-in token, validation, introspection, Ed25519, SHA-512, and post-quantum verification modules.

<!-- {/cratePinaOverview} -->

<!-- {@cratePinaAbiOverview} -->

`pina_abi` owns the versioned ABI document contract for Pina migrations: the checked-in `migrations/manifest.json`, the append-only `migrations/publications.json` ledger, wire-type schema comparison, transition planning, and deterministic Draft 2020-12 JSON Schema generation.

<!-- {/cratePinaAbiOverview} -->

<!-- {@cratePinaCliOverview} -->

`pina_cli` is the developer CLI (`pina`) and embeddable library for Pina Solana programs. It discovers projects from `pina.toml` or Cargo metadata and drives scaffolding, security linting, write-lock analysis, interactive lock maps, formal Spec Card generation, SBPF v3 and air-gapped verifiable builds, ABI migration workflows, Codama IDL extraction and on-chain publication, multi-language client and CLI generation, static and trace-driven CU profiling, live-traffic upgrade rehearsal, deployment planning, and bundled offline agent skills and terminal docs.

<!-- {/cratePinaCliOverview} -->

<!-- {@cratePinaCliRendererOverview} -->

`pina_cli_renderer` renders standalone clap-based Rust CLI applications from Codama JSON IDLs. Each generated binary exposes typed subcommands for every instruction (including automatic PDA derivation and computed CU budgets), `fetch` commands for every account type, Transaction v1 submission by default, and structured byte-input loaders (`@file`, `base64:`, `hex:` / `0x`, base58).

<!-- {/cratePinaCliRendererOverview} -->

<!-- {@cratePinaCodamaRendererOverview} -->

`pina_codama_renderer` renders off-chain Rust client crates from Codama JSON IDLs using Pina's discriminator-first, PinaPod-validated layouts for both fixed and compact accounts, versioned migration envelopes, PDA seed helpers, and recorded compute-unit limits.

<!-- {/cratePinaCodamaRendererOverview} -->

<!-- {@cratePinaCpiRendererOverview} -->

`pina_cpi_renderer` renders standalone, `no_std`, allocation-free Pina CPI client crates from Codama JSON IDLs. Each generated crate exposes typed account structs, instruction builders with `.invoke()` and `.invoke_signed()`, and checked account decoders so on-chain programs can compose without pulling in each other's full dependency graphs.

<!-- {/cratePinaCpiRendererOverview} -->

<!-- {@cratePinaFuzzOverview} -->

`pina_fuzz` is the standalone `cargo-fuzz` harness workspace covering untrusted input decoding across Pina account deserialization (`account_deserialize`), instruction discriminator parsing (`parse_instruction`), and ABI migration decoding (`migration_decode`).

<!-- {/cratePinaFuzzOverview} -->

<!-- {@cratePinaLintsOverview} -->

`pina_lints` implements Pina's 7 MIR-backed compiler security lints and the `pina_lint_driver` binary executed by `pina lint`. The driver links the catalog directly into one rustc wrapper to prove CFG- and dataflow-level invariants — borrow-guard leaks across CPIs, dynamic CPI target authentication, post-CPI balance reloads, bounded remaining accounts, canonical PDA bumps, and raw sysvar checks — complementing Pina's stable-Rust capability types and Clippy defaults.

<!-- {/cratePinaLintsOverview} -->

<!-- {@cratePinaMacrosOverview} -->

`pina_macros` provides the procedural macros re-exported by `pina`: `#[discriminator]` (including `entrypoint` routing and reserved `Migrate` dispatch), `#[account]` (fixed and compact schemas, `migrations`), `#[instruction]` (fixed and compact payloads, `migrations`), `#[event]` (`emit` helpers and versioned logs), `#[pda]` (seed builders and checked PDA loaders), `#[error]` (compile-time reserved-range enforcement), and `#[derive(Accounts)]` (alias-checked positional, optional, nested, and `remaining` account parsers with optional `#[pina(validate(...))]` rules).

<!-- {/cratePinaMacrosOverview} -->

<!-- {@cratePinaProfileOverview} -->

`pina_profile` provides static and trace-driven compute-unit profiling for compiled Solana SBF `.so` binaries: per-function static CU estimation from decoded SBF opcodes and syscalls, saved-baseline regression comparison (`pina profile compare`), DWARF line-table attribution from Mollusk register traces (`pina profile trace`), folded flamegraph stacks, and logical-PC exports for external sBPF bytecode verifiers.

<!-- {/cratePinaProfileOverview} -->

<!-- {@cratePinaSdkIdsOverview} -->

`pina_sdk_ids` is a `no_std` crate exporting well-known Solana program and sysvar addresses as typed `Address` constants so programs never hardcode base58 literals in validation chains or CPI calls.

<!-- {/cratePinaSdkIdsOverview} -->

<!-- {@cratePinaTestOverview} -->

`pina_test` is a Surfpool-backed integration test harness for Pina Solana programs. It manages isolated offline `OfflineSurfnet` instances on dynamic loopback ports, exposes `ProgramTest` with SIMD-0385 Transaction v1 defaults (plus `TransactionFormat::Legacy`), enables SIMD-0449 and SIMD-0512 features, records per-instruction compute units, and supports time travel and historical ABI migration fixture testing.

<!-- {/cratePinaTestOverview} -->
