# Crates and Features

<!-- {=pinaWorkspacePackages} -->

| Package                        | Path                           | Description                                                                              |
| ------------------------------ | ------------------------------ | ---------------------------------------------------------------------------------------- |
| `pina`                         | `crates/pina`                  | Core `no_std` framework: traits, account loaders, CPI builders, Pod types, crypto.       |
| `pina_macros`                  | `crates/pina_macros`           | Proc macros: `#[account]`, `#[instruction]`, `#[event]`, `#[pda]`, `#[error]`, etc.      |
| `pina_abi`                     | `crates/pina_abi`              | Versioned ABI manifest, publication ledger, transition planner, and JSON Schemas.        |
| `pina_cli`                     | `crates/pina_cli`              | CLI for scaffolding, linting, building, testing, profiling, rehearsing, and deploying.   |
| `pina_codama_renderer`         | `crates/pina_codama_renderer`  | Codama Rust client renderer matching Pina's discriminator-first PinaPod layouts.         |
| `pina_cpi_renderer`            | `crates/pina_cpi_renderer`     | Standalone Codama renderer generating `no_std` Pina CPI client crates.                   |
| `pina_cli_renderer`            | `crates/pina_cli_renderer`     | Codama renderer generating clap-based Rust CLI applications from program IDLs.           |
| `pina_lints`                   | `crates/pina_lints`            | 7 MIR Solana security lints and the rustc driver behind `pina lint`.                     |
| `pina_test`                    | `crates/pina_test`             | Surfpool-backed program test harness with Transaction v1 and historical fixture helpers. |
| `pina_profile`                 | `crates/pina_profile`          | Static `.so` CU estimator, baseline differ, and DWARF/Mollusk trace-driven CU profiler.  |
| `pina_sdk_ids`                 | `crates/pina_sdk_ids`          | `no_std` typed constants for well-known Solana program and sysvar IDs.                   |
| `pina_fuzz`                    | `crates/pina_fuzz`             | Standalone `cargo-fuzz` harness over account, instruction, and migration decoders.       |
| `@pina-rs/cli`                 | `packages/pina__cli`           | npm launcher for the prebuilt platform-specific `pina` CLI binaries.                     |
| `@pina-rs/skill`               | `packages/pina__skill`         | Agent guidance package and non-destructive local skill installer.                        |
| `@pina-rs/codama-nodes`        | `packages/nodes-from-pina`     | Pina IDL normalization into Codama `RootNode`s.                                          |
| `@pina-rs/codama-renderer-cli` | `packages/codama-renderer-cli` | Codama visitors generating TypeScript (commander) and Dart (`args`) CLI applications.    |
| `@pina-rs/codama-renderer-cpi` | `packages/codama-renderer-cpi` | Codama visitor generating standalone `no_std` Pina CPI crates in JS/TS pipelines.        |

<!-- {/pinaWorkspacePackages} -->

## `crates/pina`

<!-- {=cratePinaOverview} -->

`pina` is a `no_std`, allocation-free Solana smart contract framework built on `pinocchio` and `pinapod`. It provides discriminator-first zero-copy account, instruction, and event layouts, composable `AccountView` validation chains, borrow-guarded typed account loaders, typed CPI builders, framework-managed ABI migrations, and opt-in token, validation, introspection, Ed25519, SHA-512, and post-quantum verification modules.

<!-- {/cratePinaOverview} -->

Includes:

- `AccountView` validation chains and guard-backed typed account loaders (`as_account*`, `load_pda*`, `load_checked_pda*`, `with_stored_bump_pda`, `with_checked_pda`).
- Discriminator-first fixed and compact layouts via `pinapod` with explicit `checked_*`, `wrapping_*`, and `saturating_*` Pod integer arithmetic.
- Typed account creation, reallocation, closing, and SPL Token / Token-2022 / ATA / Memo CPI builders.
- Entrypoint macros (`dispatch_entrypoint!`, `nostd_entrypoint!`, `nostd_entrypoint_with_max_accounts!`, `nostd_entrypoint_with_args!`, `entrypoint!`, `lazy_entrypoint!`) and instruction parsing helpers.
- Instruction introspection (`pina::introspection`) with stack-height guards, zero-copy `InstructionsView`, and single-syscall exclusion hashing.
- Opt-in native `sha512`, strict in-program `ed25519`, declarative `validation`, and post-quantum verifiers (`quantum*`).

Feature flags:

<!-- {=pinaFeatureFlags} -->

| Feature                        | Default | Description                                                                           |
| ------------------------------ | ------- | ------------------------------------------------------------------------------------- |
| `derive`                       | Yes     | Enables proc macros (`#[account]`, `#[instruction]`, `#[event]`, `#[pda]`, etc.)      |
| `logs`                         | Yes     | Enables static, allocation-free on-chain logging via `solana-program-log`             |
| `verbose-logs`                 | No      | Adds formatted diagnostics and `file:line:column` caller locations (implies `logs`)   |
| `alloc`                        | No      | Enables the heap allocator and `nostd_entrypoint_alloc!`                              |
| `compact`                      | No      | Enables compact schemas, checked loaders, and typed patch APIs (implies `derive`)     |
| `floats`                       | No      | Enables IEEE-754 `f32`/`f64` schema fields via `PodF32`/`PodF64` (implies `derive`)   |
| `fixed`                        | No      | Enables fixed-point `FixedI*`/`FixedU*` schema fields via `pina::fixed` (`derive`)    |
| `validation`                   | No      | Enables declarative, allocation-free `#[pina(validate(...))]` rules (`derive`)        |
| `token`                        | No      | Enables SPL Token, Token-2022, and Associated Token Account helpers                   |
| `memo`                         | No      | Enables SPL Memo program CPI helpers via `pina::memo`                                 |
| `account-resize`               | No      | Enables account reallocation, compact resize builders, and the `Migrate` route        |
| `create-account-allow-prefund` | No      | Uses a single-CPI PDA creation sequence requiring SIMD-0312                           |
| `const-rent`                   | No      | Exposes `default_rent()` and `minimum_balance_const()` using legacy rent constants    |
| `sha512`                       | No      | Enables native SHA-512 hashing via `pina::sha512` (`sol_sha512`, SIMD-0512)           |
| `ed25519`                      | No      | Enables strict in-program Ed25519 verification via `pina::ed25519` (implies `sha512`) |
| `quantum`                      | No      | Enables `pina::quantum` post-quantum identity, staging, and `Keccak-f[1600]`          |
| `quantum-winternitz`           | No      | Enables `WinternitzVerifier` (DKKW25 one-time signatures, implies `quantum`)          |
| `quantum-xmss`                 | No      | Enables `XmssVerifier` (256-leaf stateful XMSS signatures, implies `quantum`)         |
| `quantum-falcon`               | No      | Enables `Falcon512Verifier` and `Falcon512PreparedVerifier` (implies `quantum`)       |
| `quantum-mldsa`                | No      | Enables `MlDsa44Verifier` and `MlDsa44PreparedVerifier` (implies `quantum`)           |

<!-- {/pinaFeatureFlags} -->

## Feature selection tips

<!-- {=pinaFeatureSelectionTips} -->

- `derive` is the normal choice for program crates; disable it only when you want the low-level runtime traits without the proc macros.
- `alloc` forwards `pinocchio/alloc` and unlocks `nostd_entrypoint_alloc!` for programs that genuinely need `Box`, `Vec`, or slice-based CPI helpers. Leave it off by default so `nostd_entrypoint!` and `dispatch_entrypoint!` stay completely allocation-free.
- `compact` enables `#[account(compact)]`, `#[instruction(..., compact)]`, `PinaCompactAccount`, `PinaCompactInstruction`, generated patch types, checked compact loaders, and `pina::String` / `pina::Vec`. It implies `derive`.
- `floats` enables IEEE-754 `f32` and `f64` schema fields, stored as their bit pattern through `pina::PodF32` and `pina::PodF64`. It implies `derive`.
- `fixed` enables fixed-point `FixedI*<Frac>` and `FixedU*<Frac>` schema fields from the `fixed` crate re-exported as `pina::fixed`. It implies `derive`.
- `validation` enables `PinaValidate` and `#[pina(validate(...))]` rules on accounts, instructions, events, and derived account lists. It implies `derive`.
- `logs` logs a fixed message on each failure path without linking `core::fmt`, and enables `#[event]` emission via `emit`. Disable it when you want silent runtime failures and the smallest possible binary.
- `verbose-logs` adds formatted diagnostics and `file:line:column` caller locations to failure paths. Formatting pulls `core::fmt` into the deployed binary — roughly 2 KB on a hello world and 12 KB on a counter — so treat it as a debugging feature and leave it off for production deploys. See [Program size](https://pina.rs/program-size.html).
- `token` enables `pina::token`, `pina::token_2022`, `pina::associated_token_account`, checked `TokenMintRef`/`TokenAccountRef` loaders, and `reconcile_debit`/`reconcile_credit_at_most`.
- `memo` is separate from `token`, so memo CPI support can be enabled without pulling in the token helper surface.
- `account-resize` enables `ReallocAccount`, `ReallocAccountZeroed`, `MigrateAccount`, `MigrateContext`, and the reserved `Migrate` route. Pair it with `compact` for `UpdateResizableAccount`, `ReallocCompactAccount`, and the compact creation builders. Close helpers never implicitly resize or zero account data.
- `create-account-allow-prefund` enables single-CPI PDA creation for empty and pre-funded targets on clusters with SIMD-0312 activated. It reduces deployed size at a small initialization CU cost; explicit `invoke_fresh_with` methods always use `CreateAccount` and reject pre-funded targets.
- `const-rent` is purely additive: it exposes `default_rent()` and `minimum_balance_const()` using Pinocchio's compile-time `(128 + space) * 6_960` formula to skip the `sol_get_sysvar` call (~100 CU). It never alters default `invoke*` paths; call `Rent::get()?` once per instruction and pass `&rent` to `*_with_rent` when live cluster rent is required.
- `sha512` enables `pina::sha512` (`hash`, `hashv`), backed by Solana's native `sol_sha512` syscall (SIMD-0512) on SBF with zero extra SBF dependencies and `sha2` on host targets.
- `ed25519` enables `pina::ed25519` (`verify`, `verify_slices`, `is_valid`, `is_valid_slices`) for strict, allocation-free RFC 8032 in-program Ed25519 verification via `sol_sha512` + `sol_curve_multiscalar_mul` (~3.8–4.6k CU per signature) without relying on the Ed25519 precompile or `Instructions` sysvar introspection. It implies `sha512`.
- `quantum` is strictly opt-in so non-quantum programs pay zero binary size or compute cost. Enable only the verifier sub-features (`quantum-winternitz`, `quantum-xmss`, `quantum-falcon`, `quantum-mldsa`) your program verifies on-chain; pair with `account-resize` when staging `> 10 KiB` prepared verifying keys via `CreateStagedProgramAccount` and `GrowStagedProgramAccount`.

<!-- {/pinaFeatureSelectionTips} -->

See [ADR 0004](./adrs/0004-no-std-and-no-allocator-boundary.md) and [ADR 0005](./adrs/0005-token-feature-boundaries.md) for the architectural rationale behind these feature and runtime boundaries. For concrete token CPI patterns, see [Token CPI Recipes](./tutorials/token-cpi-recipes.md).

## `crates/pina_macros`

<!-- {=cratePinaMacrosOverview} -->

`pina_macros` provides the procedural macros re-exported by `pina`: `#[discriminator]` (including `entrypoint` routing and reserved `Migrate` dispatch), `#[account]` (fixed and compact schemas, `migrations`), `#[instruction]` (fixed and compact payloads, `migrations`), `#[event]` (`emit` helpers and versioned logs), `#[pda]` (seed builders and checked PDA loaders), `#[error]` (compile-time reserved-range enforcement), and `#[derive(Accounts)]` (alias-checked positional, optional, nested, and `remaining` account parsers with optional `#[pina(validate(...))]` rules).

<!-- {/cratePinaMacrosOverview} -->

Provides:

- `#[discriminator]` (including `entrypoint` routing and reserved `Migrate` dispatch)
- `#[account]` (fixed, compact, `migrations`, `validate`)
- `#[instruction]` (fixed, compact, `migrations`, `validate`)
- `#[event]` (versioned log emission, `validate`)
- `#[pda]` (seed builders, validators, and checked PDA loaders)
- `#[error]` (compile-time reserved-range enforcement)
- `#[derive(Accounts)]` (shared, mutable, optional, nested, `unique`, `remaining`, `validate`)

## `crates/pina_abi`

<!-- {=cratePinaAbiOverview} -->

`pina_abi` owns the versioned ABI document contract for Pina migrations: the checked-in `migrations/manifest.json`, the append-only `migrations/publications.json` ledger, wire-type schema comparison, transition planning, and deterministic Draft 2020-12 JSON Schema generation.

<!-- {/cratePinaAbiOverview} -->

## `crates/pina_cli`

<!-- {=cratePinaCliOverview} -->

`pina_cli` is the developer CLI (`pina`) and embeddable library for Pina Solana programs. It discovers projects from `pina.toml` or Cargo metadata and drives scaffolding, security linting, write-lock analysis, interactive lock maps, formal Spec Card generation, SBPF v3 and air-gapped verifiable builds, ABI migration workflows, Codama IDL extraction and on-chain publication, multi-language client and CLI generation, static and trace-driven CU profiling, live-traffic upgrade rehearsal, deployment planning, and bundled offline agent skills and terminal docs.

<!-- {/cratePinaCliOverview} -->

Commands:

<!-- {=pinaCliCommands} -->

- `pina init <name>`: scaffold a `no_std` Pina program with tests, `pina.toml`, and toolchain pin
- `pina lint [--fix|--explain <LINT>]`: run Pina's 7 MIR compiler security lints on program source
- `pina locks [--json|--deny-hotspots]`: detect write-lock hotspots and instruction conflicts
- `pina map [--output <FILE>|--json]`: render an interactive HTML (or JSON) lock and conflict map
- `pina spec [--format markdown|kani|qedoverlay|cvlr|json]`: generate Spec Cards and formal verifier skeletons
- `pina build [--verify]`: build an SBPF v3 `.so` (or air-gapped verifiable build) and refresh the Codama IDL
- `pina migrations [sync|create|check|status|inspect|reconcile]`: manage ABI version envelopes, transitions, and ledgers
- `pina abi schema [--document manifest|publications]`: print the JSON Schema for Pina ABI documents
- `pina generate [--client ...]`: generate CPI, Rust, Solana Kit (`rust-kit`), TypeScript, Dart, and CLI clients
- `pina cpi --idl <FILE> --output <DIR>`: generate a standalone `no_std` Pina CPI crate from a Codama or Anchor IDL
- `pina import <name> --program-id <PUBKEY>`: import a foreign program's IDL as a provenance-stamped CPI crate
- `pina idl [generate|fetch|diff|publish]`: extract local Codama IDLs or fetch/diff/publish canonical on-chain IDLs
- `pina docs [topic]`: list or render bundled terminal reference documentation
- `pina skill [read|install]`: read raw Markdown agent-skill topics or install the bundled skill locally
- `pina snapshot [--view full|light|index] [--save]`: capture a normalized JSON snapshot of the CLI surface
- `pina keys [show|sync|new]`: inspect, synchronize, or generate program keypair identity
- `pina doctor [--json]`: diagnose project configuration and toolchain prerequisites
- `pina tools [install|status|path]`: install and inspect Pina-managed external binaries (such as Surfpool)
- `pina explain <SIGNATURE> | --transaction-file <PATH>`: diagnose which account check failed in a transaction
- `pina completions <shell>`: generate shell completion scripts for bash, zsh, fish, PowerShell, or Elvish
- `pina test [--unit|--compatibility|--record-compute-units]`: run native/Mollusk or SBF/Surfpool tests and record CU budgets
- `pina dev [--yes] [--network ...]`: run a persistent offline-by-default Surfpool watch/redeploy loop
- `pina profile [path.so | compare <BASELINE> | trace]`: statically estimate CU, diff baselines, or trace per-line CU
- `pina rehearse --network <CLUSTER>`: replay live cluster traffic against a candidate upgrade on a local Surfpool fork
- `pina verify [check|record|submit|status|program|audit-build|toolchains|schema]`: verify deployed bytecode, audit build surfaces, and emit SLSA VSAs
- `pina deploy --cluster <CLUSTER>`: plan, rehearse (`--rehearse`), stage (`--buffer-only`), or execute an explicit deployment
- `pina release [prepare|rehearse|ship|finalize]`: orchestrate 4-stage content-addressed releases with `[environments]` profiles

<!-- {/pinaCliCommands} -->

The IDL parser supports multi-file programs — it follows `mod` declarations from `src/lib.rs` to discover accounts, instructions, and discriminators across all source files.

Library surface:

- `pina_cli::generate_idl(program_path, name_override)`
- `pina_cli::init_project(path, package_name, force)`

Generated program feature flags:

| Feature          | Default | Description                                                 |
| ---------------- | ------- | ----------------------------------------------------------- |
| `bpf-entrypoint` | No      | Compiles the on-chain entrypoint for SBF deployment builds. |

CPI clients are standalone generated crates rather than a feature of the deployed program crate. Add `cpi` to `clients.languages` in `pina.toml`, then run `pina generate`:

```toml
[clients]
output = "clients"
languages = ["cpi", "rust", "typescript"]
mode = "auto"
scaffold = true
```

The consuming program depends on the generated crate directly. This avoids coupling a program's deployable feature graph to downstream CPI consumers. `auto` updates preserve customized manifests and entrypoints; set `scaffold = false` for generated sources only, or pass `--mode overwrite` on the CLI for an explicit one-off clean sweep (`overwrite` is rejected in `pina.toml` so checked-in config cannot wipe hand-edited files).

## Pod types

The `pina::pod` module re-exports PinaPod's alignment-safe POD primitive wrappers (`PodBool`, `PodU*`, `PodI*`), the IEEE-754 `PodF32` and `PodF64` (with the `floats` feature), and fixed-capacity collection types (`PodOption`, `PodString`, `PodVec`), shared by `pina` and generated clients.

<!-- {=podArithmeticDescription} -->

Pod integer types deliberately omit Rust's `+`, `-`, `*`, and `/` operators so every on-chain arithmetic operation states its overflow contract explicitly and never panics unexpectedly. Decode and encode values with `.get()` and `.set()` (or `.get_volatile()` and `.set_volatile()` across CPI boundaries), and pick overflow behavior per call:

- `checked_add`, `checked_sub`, `checked_mul`, `checked_div` (and `checked_neg` on signed pods) — return `Option<Self>`, returning `None` on overflow, underflow, or division by zero.
- `wrapping_add`, `wrapping_sub`, `wrapping_mul` (and `wrapping_neg` on signed pods) — modular two's-complement arithmetic.
- `saturating_add`, `saturating_sub`, `saturating_mul` — clamp at `MIN` / `MAX`.

Each Pod integer type provides `ZERO`, `MIN`, and `MAX` constants and `From` conversions with its native integer type.

<!-- {/podArithmeticDescription} -->

<!-- {=podCollectionTypesTable} -->

| Type        | Purpose                | Layout                                    |
| ----------- | ---------------------- | ----------------------------------------- |
| `PodOption` | Fixed-size `Option<T>` | 1-byte discriminant + `T`                 |
| `PodString` | Fixed-capacity string  | `PFX`-byte length prefix + `N` data bytes |
| `PodVec`    | Fixed-capacity vec     | `PFX`-byte length prefix + `N` elements   |

The full generic forms are `PodOption<T: ZcElem, PFX = 1>`, `PodString<N, PFX = 1>`, and `PodVec<T, N, PFX = 2>`. `PFX` is the prefix width in bytes and must be `1`, `2`, `4`, or `8`. Strings default to one byte and vectors default to two bytes. `ZcValidate` checks tags, prefixes, active elements, and UTF-8 before safe access.

<!-- {/podCollectionTypesTable} -->

<!-- {=podCollectionDescription} -->

Fixed account, instruction, and event schemas can use `String<N>`, `Vec<T, N>`, and `Option<T>` when every nested `T` has a fixed PinaPod representation. These values occupy their full capacity in the wire layout. PinaPod initializes inactive capacity, clears removed values, and validates active nested values before safe access.

Use `PodString<N, PFX>` and `PodVec<T, N, PFX>` when the default prefix width does not fit the declared capacity or the wire protocol specifies another width. The const generic is explicit: write `PodVec<u64, 1024, 2>`, not a macro attribute that selects `u16`.

Compact accounts store supported top-level strings, vectors, and dynamic options in tails, so unused capacity does not consume rent. See the compact-account guide for the accepted nesting forms and atomic patch API.

<!-- {/podCollectionDescription} -->

## `crates/pina_profile`

<!-- {=cratePinaProfileOverview} -->

`pina_profile` provides static and trace-driven compute-unit profiling for compiled Solana SBF `.so` binaries: per-function static CU estimation from decoded SBF opcodes and syscalls, saved-baseline regression comparison (`pina profile compare`), DWARF line-table attribution from Mollusk register traces (`pina profile trace`), folded flamegraph stacks, and logical-PC exports for external sBPF bytecode verifiers.

<!-- {/cratePinaProfileOverview} -->

<!-- {=pinaProfileDescription} -->

The `pina profile` command analyzes compiled SBF `.so` binaries to estimate per-function compute unit costs without requiring a running validator.

```sh
pina profile target/deploy/my_program.so          # text summary
pina profile target/deploy/my_program.so --json    # JSON for CI
pina profile target/deploy/my_program.so -o r.json # write to file
pina profile compare r.json                        # diff against a saved baseline
```

The profiler decodes each SBF instruction opcode and assigns costs: regular instructions cost 1 CU, syscalls cost 100 CU (including `sol_keccak_p1600` alongside standard Solana syscalls). `pina profile compare` diffs the current artifact against a saved report and exits 2 when the total CU regression reaches both `--fail-cu` (default 500) and `--fail-percent` (default 10), mirroring the CI compute-unit gate.

`pina profile trace` measures instead of estimating. It builds the program with DWARF line tables, runs its Mollusk tests with register tracing, and attributes every executed instruction to a source line and call stack:

```sh
pina profile trace                          # summary plus an HTML report
pina profile trace --instruction increment  # one instruction
pina profile trace --folded > stacks.folded # flame graph input
pina profile trace --export-pcs ./target/pcs # logical PC traces for bytecode provers
```

<!-- {/pinaProfileDescription} -->

## `crates/pina_codama_renderer`

<!-- {=cratePinaCodamaRendererOverview} -->

`pina_codama_renderer` renders off-chain Rust client crates from Codama JSON IDLs using Pina's discriminator-first, PinaPod-validated layouts for both fixed and compact accounts, versioned migration envelopes, PDA seed helpers, and recorded compute-unit limits.

<!-- {/cratePinaCodamaRendererOverview} -->

The renderer is organized into focused modules under `src/render/`:

- `accounts.rs` — account pages, migration envelopes, and PDA helpers
- `capacity.rs` — capacity and prefix sizing
- `discriminator.rs` — discriminator rendering
- `errors.rs` — error enum rendering
- `events.rs` — versioned event decoders
- `helpers.rs` — shared identifier and formatting helpers
- `instructions.rs` — instruction builders, account metas, and CU limits
- `mods.rs` — module tree assembly
- `scaffold.rs` — crate manifest and `lib.rs` scaffolding
- `seeds.rs` — PDA seed parameter and constant rendering
- `types.rs` — Pod type and defined-type rendering

## `crates/pina_cpi_renderer`

<!-- {=cratePinaCpiRendererOverview} -->

`pina_cpi_renderer` renders standalone, `no_std`, allocation-free Pina CPI client crates from Codama JSON IDLs. Each generated crate exposes typed account structs, instruction builders with `.invoke()` and `.invoke_signed()`, and checked account decoders so on-chain programs can compose without pulling in each other's full dependency graphs.

<!-- {/cratePinaCpiRendererOverview} -->

## `crates/pina_cli_renderer`

<!-- {=cratePinaCliRendererOverview} -->

`pina_cli_renderer` renders standalone clap-based Rust CLI applications from Codama JSON IDLs. Each generated binary exposes typed subcommands for every instruction (including automatic PDA derivation and computed CU budgets), `fetch` commands for every account type, Transaction v1 submission by default, and structured byte-input loaders (`@file`, `base64:`, `hex:` / `0x`, base58).

<!-- {/cratePinaCliRendererOverview} -->

## `crates/pina_lints`

<!-- {=cratePinaLintsOverview} -->

`pina_lints` implements Pina's 7 MIR-backed compiler security lints and the `pina_lint_driver` binary executed by `pina lint`. The driver links the catalog directly into one rustc wrapper to prove CFG- and dataflow-level invariants — borrow-guard leaks across CPIs, dynamic CPI target authentication, post-CPI balance reloads, bounded remaining accounts, canonical PDA bumps, and raw sysvar checks — complementing Pina's stable-Rust capability types and Clippy defaults.

<!-- {/cratePinaLintsOverview} -->

See [Security Lints](./security-lints.md) and [Lint Reference](./lint-reference.md) for the complete 7-rule MIR catalog and 4-tier security architecture.

## `crates/pina_test`

<!-- {=cratePinaTestOverview} -->

`pina_test` is a Surfpool-backed integration test harness for Pina Solana programs. It manages isolated offline `OfflineSurfnet` instances on dynamic loopback ports, exposes `ProgramTest` with SIMD-0385 Transaction v1 defaults (plus `TransactionFormat::Legacy`), enables SIMD-0449 and SIMD-0512 features, records per-instruction compute units, and supports time travel and historical ABI migration fixture testing.

<!-- {/cratePinaTestOverview} -->

## `crates/pina_sdk_ids`

<!-- {=cratePinaSdkIdsOverview} -->

`pina_sdk_ids` is a `no_std` crate exporting well-known Solana program and sysvar addresses as typed `Address` constants so programs never hardcode base58 literals in validation chains or CPI calls.

<!-- {/cratePinaSdkIdsOverview} -->

## `crates/pina_fuzz`

<!-- {=cratePinaFuzzOverview} -->

`pina_fuzz` is the standalone `cargo-fuzz` harness workspace covering untrusted input decoding across Pina account deserialization (`account_deserialize`), instruction discriminator parsing (`parse_instruction`), and ABI migration decoding (`migration_decode`).

<!-- {/cratePinaFuzzOverview} -->
