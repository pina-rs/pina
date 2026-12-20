<!-- {@pinaFeatureFlags} -->

| Feature                        | Default | Description                                                                          |
| ------------------------------ | ------- | ------------------------------------------------------------------------------------ |
| `derive`                       | Yes     | Enables proc macros (`#[pod]`, `#[account]`, `#[instruction]`, `#[event]`, `#[pda]`, etc.) |
| `logs`                         | Yes     | Enables static, allocation-free on-chain logging via `solana-program-log`            |
| `verbose-logs`                 | No      | Adds formatted diagnostics and `file:line:column` caller locations (implies `logs`)  |
| `alloc`                        | No      | Enables the heap allocator and `nostd_entrypoint_alloc!`                             |
| `compact`                      | No      | Enables compact schemas, checked loaders, and typed patch APIs (implies `derive`)    |
| `floats`                       | No      | Enables IEEE-754 `f32`/`f64` schema fields via `PodF32`/`PodF64` (implies `derive`)  |
| `fixed`                        | No      | Enables fixed-point `FixedI*`/`FixedU*` schema fields via `pina::fixed` (`derive`)   |
| `validation`                   | No      | Enables declarative, allocation-free `#[pina(validate(...))]` rules (`derive`)       |
| `token`                        | No      | Enables SPL Token, Token-2022, and Associated Token Account helpers                  |
| `memo`                         | No      | Enables SPL Memo program CPI helpers via `pina::memo`                                |
| `account-resize`               | No      | Enables account reallocation, compact resize builders, and the `Migrate` route       |
| `create-account-allow-prefund` | No      | Uses a single-CPI PDA creation sequence requiring SIMD-0312                          |
| `const-rent`                   | No      | Exposes `default_rent()` and `minimum_balance_const()` using fixed compile-time rent constants |
| `sha512`                       | No      | Enables native SHA-512 hashing via `pina::sha512` (`sol_sha512`, SIMD-0512)                    |
| `ed25519`                      | No      | Enables strict in-program Ed25519 verification via `pina::ed25519` (implies `sha512`)           |
| `quantum`                      | No      | Enables `pina::quantum` post-quantum identity, staging, and `Keccak-f[1600]`                   |
| `quantum-winternitz`           | No      | Enables `WinternitzVerifier` (DKKW25 one-time signatures, implies `quantum`)                   |
| `quantum-xmss`                 | No      | Enables `XmssVerifier` (256-leaf stateful XMSS signatures, implies `quantum`)                  |
| `quantum-falcon`               | No      | Enables `Falcon512Verifier` and `Falcon512PreparedVerifier` (implies `quantum`)                |
| `quantum-mldsa`                | No      | Enables `MlDsa44Verifier` and `MlDsa44PreparedVerifier` (implies `quantum`)                    |

<!-- {/pinaFeatureFlags} -->

<!-- {@pinaFeatureSelectionTips} -->

- `derive` is the normal choice for program crates; disable it only when you want the low-level runtime traits without the proc macros.
- `alloc` forwards `pinocchio/alloc` and unlocks `nostd_entrypoint_alloc!` for programs that genuinely need `Box`, `Vec`, or slice-based CPI helpers. Leave it off by default so `nostd_entrypoint!` and `dispatch_entrypoint!` stay completely allocation-free.
- `compact` enables `#[account(compact)]`, `#[instruction(..., compact)]`, `PinaCompactAccount`, `PinaCompactInstruction`, generated patch types, checked compact loaders, and `pina::String` / `pina::Vec`. It implies `derive`.
- `floats` enables IEEE-754 `f32` and `f64` schema fields, stored as their bit pattern through `pina::PodF32` and `pina::PodF64`. It implies `derive`.
- `fixed` enables fixed-point `FixedI*<Frac>` and `FixedU*<Frac>` schema fields from the `fixed` crate re-exported as `pina::fixed`. It implies `derive`.
- `validation` enables `PinaValidate` and `#[pina(validate(...))]` rules on accounts, instructions, events, and derived account lists. It implies `derive`.
- `logs` logs a fixed message on each failure path without linking `core::fmt`, and enables `#[event]` emission via `emit`. Disable it when you want silent runtime failures and the smallest possible binary.
- `verbose-logs` adds formatted diagnostics and `file:line:column` caller locations to failure paths. Formatting pulls `core::fmt` into the deployed binary — roughly 2 KB on a hello world and 12 KB on a counter — so treat it as a debugging feature and leave it off for production deploys. See [Program size](https://pina.rs/program-size.html).
- `token` enables `pina::token`, `pina::token_2022`, `pina::associated_token_account`, `TokenProgramHandle`, typestate `UncheckedTokenMintRef` / `UncheckedTokenAccountRef` / `UncheckedToken2022MintRef` / `UncheckedToken2022AccountRef` loaders that require an explicit Token-2022 extension policy before reading `TokenMintRef` / `TokenAccountRef` fields, and `reconcile_debit` / `reconcile_credit_at_most`.
- `memo` is separate from `token`, so memo CPI support can be enabled without pulling in the token helper surface.
- `account-resize` enables `ReallocAccount`, `ReallocAccountZeroed`, `MigrateAccount`, `MigrateContext`, and the reserved `Migrate` route. Pair it with `compact` for `UpdateResizableAccount`, `ReallocCompactAccount`, and the compact creation builders. Close helpers (`close_with_recipient`, `CloseAccount`, `close_account_zeroed`, `close_account_typed`) zero account data in-place by default without implicitly resizing; only raw `AccountView::close_without_zeroing` and `AccountView::close()` skip zeroing.
- `create-account-allow-prefund` enables single-CPI PDA creation for empty and pre-funded targets on clusters with SIMD-0312 activated. It reduces deployed size at a small initialization CU cost; explicit `invoke_fresh_with` methods always use `CreateAccount` and reject pre-funded targets.
- `const-rent` is purely additive: it exposes `default_rent()` and `minimum_balance_const()` using Pinocchio's compile-time `(128 + space) * 6_960` formula to skip the `sol_get_sysvar` call (~100 CU). It never alters default `invoke*` paths; call `Rent::get()?` once per instruction and pass `&rent` to `*_with_rent` when live cluster rent is required.
- `sha512` enables `pina::sha512` (`hash`, `hashv`), backed by Solana's native `sol_sha512` syscall (SIMD-0512) on SBF with zero extra SBF dependencies and `sha2` on host targets.
- `ed25519` enables `pina::ed25519` (`verify`, `verify_slices`, `is_valid`, `is_valid_slices`) for strict, allocation-free RFC 8032 in-program Ed25519 verification via `sol_sha512` + `sol_curve_multiscalar_mul` (~3.8–4.6k CU per signature) without relying on the Ed25519 precompile or `Instructions` sysvar introspection. It implies `sha512`.
- `quantum` is strictly opt-in so non-quantum programs pay zero binary size or compute cost. Enable only the verifier sub-features (`quantum-winternitz`, `quantum-xmss`, `quantum-falcon`, `quantum-mldsa`) your program verifies on-chain; pair with `account-resize` when staging `> 10 KiB` prepared verifying keys via `CreateStagedProgramAccount` and `GrowStagedProgramAccount`.

<!-- {/pinaFeatureSelectionTips} -->

<!-- {@pinaProjectDescription} -->

A `no_std`, allocation-free Solana program framework built on [pinocchio](https://github.com/anza-xyz/pinocchio): smallest deployed binaries of any Solana framework, hand-written compute costs, validated zero-copy accounts, type-enforced capability handles, 7 compiler security lints, and framework-managed ABI migrations.

<!-- {/pinaProjectDescription} -->

<!-- {@pinaInstallation} -->

```sh
cargo add pina
```

To enable SPL Token / Token-2022 support:

```sh
cargo add pina --features token
```

<!-- {/pinaInstallation} -->

<!-- {@podTypesTable} -->

| Type      | Wraps  | Size     |
| --------- | ------ | -------- |
| `PodBool` | `bool` | 1 byte   |
| `PodU16`  | `u16`  | 2 bytes  |
| `PodI16`  | `i16`  | 2 bytes  |
| `PodU32`  | `u32`  | 4 bytes  |
| `PodI32`  | `i32`  | 4 bytes  |
| `PodU64`  | `u64`  | 8 bytes  |
| `PodI64`  | `i64`  | 8 bytes  |
| `PodU128` | `u128` | 16 bytes |
| `PodI128` | `i128` | 16 bytes |

All types are alignment-one little-endian byte-backed values implementing PinaPod's `ZcElem` and `ZcValidate` contracts (`u8` and `i8` already have alignment one and are stored directly). The `floats` feature adds `PodF32` and `PodF64`, which store IEEE-754 bit patterns in four and eight bytes; they validate any bit pattern and decode all-zero bytes as `+0.0`.

<!-- {/podTypesTable} -->

<!-- {@podCollectionTypesTable} -->

| Type        | Purpose                | Layout                                    |
| ----------- | ---------------------- | ----------------------------------------- |
| `PodOption` | Fixed-size `Option<T>` | 1-byte discriminant + `T`                 |
| `PodString` | Fixed-capacity string  | `PFX`-byte length prefix + `N` data bytes |
| `PodVec`    | Fixed-capacity vec     | `PFX`-byte length prefix + `N` elements   |

The full generic forms are `PodOption<T: ZcElem, PFX = 1>`, `PodString<N, PFX = 1>`, and `PodVec<T, N, PFX = 2>`. `PFX` is the prefix width in bytes and must be `1`, `2`, `4`, or `8`. Strings default to one byte and vectors default to two bytes. `ZcValidate` checks tags, prefixes, active elements, and UTF-8 before safe access.

<!-- {/podCollectionTypesTable} -->

<!-- {@podCollectionDescription} -->

Fixed account, instruction, and event schemas can use `String<N>`, `Vec<T, N>`, and `Option<T>` when every nested `T` has a fixed PinaPod representation. These values occupy their full capacity in the wire layout. PinaPod initializes inactive capacity, clears removed values, and validates active nested values before safe access.

Use `PodString<N, PFX>` and `PodVec<T, N, PFX>` when the default prefix width does not fit the declared capacity or the wire protocol specifies another width. The const generic is explicit: write `PodVec<u64, 1024, 2>`, not a macro attribute that selects `u16`.

Compact accounts store supported top-level strings, vectors, and dynamic options in tails, so unused capacity does not consume rent. See the compact-account guide for the accepted nesting forms and atomic patch API.

<!-- {/podCollectionDescription} -->

<!-- {@podArithmeticDescription} -->

Pod integer types deliberately omit Rust's `+`, `-`, `*`, and `/` operators so every on-chain arithmetic operation states its overflow contract explicitly and never panics unexpectedly. Decode and encode values with `.get()` and `.set()` (or `.get_volatile()` and `.set_volatile()` across CPI boundaries), and pick overflow behavior per call:

- `checked_add`, `checked_sub`, `checked_mul`, `checked_div` (and `checked_neg` on signed pods) — return `Option<Self>`, returning `None` on overflow, underflow, or division by zero.
- `wrapping_add`, `wrapping_sub`, `wrapping_mul` (and `wrapping_neg` on signed pods) — modular two's-complement arithmetic.
- `saturating_add`, `saturating_sub`, `saturating_mul` — clamp at `MIN` / `MAX`.

Each Pod integer type provides `ZERO`, `MIN`, and `MAX` constants and `From` conversions with its native integer type.

<!-- {/podArithmeticDescription} -->

<!-- {@pinaWorkspacePackages} -->

| Package                        | Path                          | Description                                                                             |
| ------------------------------ | ----------------------------- | --------------------------------------------------------------------------------------- |
| `pina`                         | `crates/pina`                 | Core `no_std` framework: traits, account loaders, CPI builders, Pod types, crypto.      |
| `pina_macros`                  | `crates/pina_macros`          | Proc macros: `#[account]`, `#[instruction]`, `#[event]`, `#[pda]`, `#[error]`, etc.     |
| `pina_abi`                     | `crates/pina_abi`             | Versioned ABI manifest, publication ledger, transition planner, and JSON Schemas.       |
| `pina_cli`                     | `crates/pina_cli`             | CLI for scaffolding, linting, building, testing, profiling, rehearsing, and deploying.  |
| `pina_codama_renderer`         | `crates/pina_codama_renderer` | Codama Rust client renderer matching Pina's discriminator-first PinaPod layouts.        |
| `pina_cpi_renderer`            | `crates/pina_cpi_renderer`    | Standalone Codama renderer generating `no_std` Pina CPI client crates.                  |
| `pina_cli_renderer`            | `crates/pina_cli_renderer`    | Codama renderer generating clap-based Rust CLI applications from program IDLs.          |
| `pina_lints`                   | `crates/pina_lints`           | 7 MIR/HIR Solana security lints and the rustc driver behind `pina lint`.                |
| `pina_test`                    | `crates/pina_test`            | Surfpool-backed program test harness with Transaction v1 and historical fixture helpers. |
| `pina_profile`                 | `crates/pina_profile`         | Static `.so` CU estimator, baseline differ, and DWARF/Mollusk trace-driven CU profiler. |
| `pina_sdk_ids`                 | `crates/pina_sdk_ids`         | `no_std` typed constants for well-known Solana program and sysvar IDs.                  |
| `pina_fuzz`                    | `crates/pina_fuzz`            | Standalone `cargo-fuzz` harness over account, instruction, and migration decoders.      |
| `@pina-rs/cli`                 | `packages/pina__cli`          | npm launcher for the prebuilt platform-specific `pina` CLI binaries.                    |
| `@pina-rs/skill`               | `packages/pina__skill`        | Agent guidance package and non-destructive local skill installer.                       |
| `@pina-rs/codama-nodes`        | `packages/nodes-from-pina`    | Pina IDL normalization into Codama `RootNode`s.                                         |
| `@pina-rs/codama-renderer-cli` | `packages/codama-renderer-cli` | Codama visitors generating TypeScript (commander) and Dart (`args`) CLI applications.  |
| `@pina-rs/codama-renderer-cpi` | `packages/codama-renderer-cpi` | Codama visitor generating standalone `no_std` Pina CPI crates in JS/TS pipelines.      |

<!-- {/pinaWorkspacePackages} -->

<!-- {@pinaFeatureHighlights} -->

- **Smallest binaries, hand-written compute**: built directly on `pinocchio` with dispatch-first SIMD-0449 entrypoints (`dispatch_entrypoint!`), producing smaller `.so` binaries than hand-written Pinocchio while retaining full safety checks.
- **`no_std` and allocation-free**: every on-chain crate compiles for Solana SBF targets with zero heap allocations and no allocator (with opt-in `alloc` only when explicitly requested).
- **Type-enforced capability handles & safe defaults**: `!Copy` capability handles (`ReadonlyAccount`, `WritableAccount`, `SignerAccount`, `WritableSignerAccount`, `ReadonlyAccounts`, `WritableAccounts`) enforce privilege invariants at compile time with zero CU cost, paired with default-zeroing `close_with_recipient`/`close_account_typed`, typestate `TokenProgramHandle` + `UncheckedToken*Ref` Token-2022 extension policies, and top-level-by-default `InstructionsView`.
- **Framework-managed ABI migrations**: version envelopes, synthesized transitions, cost previews, and a publication ledger evolve account, instruction, and event schemas without breaking deployed programs or clients.
- **Validated zero-copy accounts**: PinaPod validates every discriminator, boolean, UTF-8 string, prefix, and nested field before Pina exposes a borrow-guarded in-place view — for both fixed and variable-length compact schemas.
- **One-byte discriminators & declarative validation**: explicit `u8`–`u64` discriminators, composable validation chains, and opt-in allocation-free `#[pina(validate(...))]` rules.
- **Full-lifecycle CLI & 7 compiler security lints**: scaffold (`clippy.toml` + `overflow-checks = true`), lint (`pina lint` — 6 MIR + 1 HIR lints), detect write-lock hotspots (`pina locks` / `pina map`), generate formal specs (`pina spec`), profile per-line CU (`pina profile trace`), rehearse upgrades against live traffic (`pina rehearse`), verify deployments (`pina verify`), and ship 4-stage releases (`pina release`) from one binary.
- **Multi-language clients & post-quantum crypto**: generate Rust, Solana Kit (`rust-kit`), TypeScript, Dart, CPI crates, and full CLIs from source; opt into in-program Ed25519 (`pina::ed25519`), native SHA-512 (`pina::sha512`), and post-quantum verifiers (`pina::quantum`).

<!-- {/pinaFeatureHighlights} -->

<!-- {@pinaInstructionAuthoringTips} -->

- Use `#[discriminator(entrypoint)]` + `dispatch_entrypoint!(Instruction)` for the leanest dispatch-first entrypoint; when writing a manual entrypoint, accept `&mut [AccountView]` and dispatch with `Accounts::try_from((program_id, accounts))?.process(data)`.
- Prefer Pina's `!Copy` capability handles in `#[derive(Accounts)]`: `ReadonlyAccount<'a>`, `WritableAccount<'a>`, `SignerAccount<'a>`, `WritableSignerAccount<'a>` (plus `Option<...>` forms), and `ReadonlyAccounts<'a>` / `WritableAccounts<'a>` for `#[pina(remaining)]`. They enforce read-only, writable, and signer privileges at construction with zero CU overhead and feed `pina idl` directly.
- Capability handles expose `as_account*`, `with_compact_account`, `update_compact_account`, `send_owned`, `close_with_recipient`, `close_account_typed`, `AsTokenAccount`, and `AccountInfoValidation` directly. When calling APIs that take `&AccountView` or `&mut AccountView` — such as `#[pda]` loaders (`load_pda*`, `load_checked_pda*`, `with_*_pda`), `Create*ProgramAccount*`, `UpdateResizableAccount`, `Realloc*`, or `TokenProgramHandle::transfer*` — bridge explicitly with `.as_unchecked_account_view()` or `.into_unchecked_account_view_mut()`. Raw `&'a AccountView` / `&'a mut AccountView` fields remain supported (`&mut AccountView` enforces writability; use `assert_writable()` or `#[pina(validate(writable))]` only when a shared `&AccountView` must arrive writable).
- `as_account()` / `as_account_mut()` return `Ref<T>` / `RefMut<T>` borrow guards (`LoadedAccount` / `LoadedAccountMut`). Copy out the fields you need and `drop(...)` the guard before CPIs or later mutable borrows.
- Prefer generated `load_pda*` (or `load_checked_pda*` for untrusted account selection) for stored-bump fixed PDAs, then `as_account*` for other fixed accounts. Reserve `assert_type` for validation-only paths; never call it before a typed loader.
- Keep validation chains direct inside `process(self, ...)` or declarative via `#[pina(validate(...))]` (note that `#[pina(validate(signer))]` on `SignerAccount` / `WritableSignerAccount` and `#[pina(validate(writable))]` on `WritableAccount` / `WritableSignerAccount` are compile-time redundant-rule errors). That makes audits easier and gives `pina idl` the clearest signal for signer, writable, PDA, and default-account inference.

<!-- {/pinaInstructionAuthoringTips} -->

<!-- {@sbfBuildInstructions} -->

Use the project-aware CLI command to compile an SBF v3 binary and refresh the program's Codama IDL in one step (requires Agave `cargo-build-sbf` 4.4+):

```sh
pina build
```

Without the IDL step, invoke Agave directly:

```sh
cargo build-sbf --arch v3 --sbf-out-dir target/deploy -F bpf-entrypoint
```

For the experimental upstream nightly Rust + `sbpf-linker` (0.2.3+) path targeting `bpfel-unknown-none` with static syscalls, opt in with `pina init <name> --sbpf-linker` (or `sbpf-linker = true` in `pina.toml`). See the [sbpf-linker evaluation](https://github.com/pina-rs/pina/blob/main/docs/sbpf-linker-evaluation.md) for measured trade-offs and caveats.

<!-- {/sbfBuildInstructions} -->

<!-- {@pinaTestingInstructions} -->

Pina supports two complementary test loops:

```sh
pina test --unit   # fast native Rust and Mollusk SVM tests (no SBF build)
pina test          # builds SBF and runs the isolated tests/surfpool suite
```

In a multi-crate workspace (including this repository), run all workspace tests with:

```sh
cargo test --workspace --all-features
```

<!-- {/pinaTestingInstructions} -->

<!-- {@pinaCliCommands} -->

- `pina init <name>`: scaffold a `no_std` Pina program with tests, `pina.toml`, toolchain pin, `clippy.toml`, `[lints.clippy]` security defaults, and `overflow-checks = true`
- `pina lint [--fix|--explain <LINT>]`: run Pina's 7 compiler security lints (6 MIR + 1 HIR) on program source
- `pina locks [--json|--deny-hotspots]`: detect write-lock hotspots and instruction conflicts
- `pina map [--output <FILE>|--json]`: render an interactive HTML (or JSON) lock and conflict map
- `pina spec [--format markdown|kani|qedoverlay|cvlr|json]`: generate Spec Cards and formal verifier skeletons
- `pina build [--verify]`: build an SBPF v3 `.so` (or air-gapped verifiable build) and refresh the Codama IDL
- `pina migrations [sync|create|check|status|inspect|reconcile]`: manage ABI version envelopes, transitions, and ledgers
- `pina abi [schema --document manifest|publications | layout [--json]]`: print JSON Schemas for Pina ABI documents or inspect computed byte layouts, field offsets, sizes, and hashes
- `pina generate [--client ...]`: generate CPI, Rust, Solana Kit (`rust-kit`), TypeScript, Dart, and CLI clients
- `pina cpi --idl <FILE> --output <DIR>`: generate a standalone `no_std` Pina CPI crate from a Codama or Anchor IDL
- `pina import <name> --program-id <PUBKEY>`: import a foreign program's IDL as a provenance-stamped CPI crate
- `pina idl [generate | fetch|diff|publish --cluster <CLUSTER>|--env <NAME>]`: extract local Codama IDLs or fetch/diff/publish canonical on-chain IDLs natively in Rust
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
- `pina rehearse --network <CLUSTER>|--env <NAME>`: replay live cluster traffic against a candidate upgrade on a local Surfpool fork
- `pina verify [check|record|submit|status [--env <NAME>] | program|audit-build|toolchains|schema]`: verify deployed bytecode, audit build surfaces, and emit SLSA VSAs
- `pina deploy --cluster <CLUSTER>|--env <NAME>`: plan, rehearse (`--rehearse`), build verifiably (`--build --verify`), stage (`--buffer-only`), or execute an explicit deployment
- `pina release [prepare|rehearse|ship|finalize] [--env <NAME>]`: orchestrate 4-stage content-addressed releases with `[environments]` profiles

<!-- {/pinaCliCommands} -->

<!-- {@pinaIntrospectionDescription} -->

The `pina::introspection` module provides allocation-free helpers for reading the Solana `Instructions` sysvar and call-stack depth at runtime:

- **Top-level-by-default `InstructionsView`**: `InstructionsView::try_from_account(&account)` and `InstructionsView::try_from_readonly(&readonly_handle)` enforce `assert_top_level_instruction()` automatically on construction before exposing `num_instructions()`, `current_index()`, `load_instruction_at()`, `load_current_instruction()`, `load_preceding_instruction()`, `assert_current_program_id()`, and `assert_preceding_program_id()`. Use `try_from_account_allowing_cpi` / `try_from_readonly_allowing_cpi` only for non-authorization telemetry inside CPIs.
- **Top-level stack-height guards**: `get_stack_height()`, `is_top_level_instruction()`, and `assert_top_level_instruction()` verify execution is at transaction depth (`TRANSACTION_LEVEL_STACK_HEIGHT == 1`). Always pair sysvar authorization checks with `InstructionsView` or `assert_top_level_instruction()` so nested CPIs (including self-CPI) cannot spoof top-level companion instructions.
- **Program and sandwich checks**: verify current or preceding instruction program IDs (`assert_current_instruction_program_id`, `assert_preceding_instruction_program_id`, `get_instruction_program_id`, `get_preceding_instruction_program_id`), count/index instructions (`get_instruction_count`, `get_current_instruction_index`), and detect sandwiching (`has_instruction_before`, `has_instruction_after`).
- **Zero-copy instruction borrowing**: `with_instruction_at` and `with_preceding_instruction` borrow introspected instructions inside a closure without heap allocation.
- **Exclusion SHA-256 hashing**: `hash_bytes_excluding`, `hash_instructions_sysvar_excluding`, `hash_instructions_sysvar_excluding_ix_data`, and `hash_instructions_sysvar_excluding_current_ix_data` compute a single-syscall SHA-256 digest over the `Instructions` sysvar while excluding a signature slice.

<!-- {/pinaIntrospectionDescription} -->

<!-- {@pinaProfileDescription} -->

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

<!-- {@pinaSecurityBestPractices} -->

- **Use Pina's `!Copy` capability handles (`ReadonlyAccount`, `WritableAccount`, `SignerAccount`, `WritableSignerAccount`, `ReadonlyAccounts`, `WritableAccounts`)** in `#[derive(Accounts)]` so read-only, writable, and signer privileges are enforced at compile time with zero CU overhead
- **Always call `assert_signer()`** (or use `SignerAccount` / `WritableSignerAccount`) before trusting authority accounts
- **Use `TokenProgramHandle` and Pina's typestate token loaders** (`UncheckedTokenMintRef`, `UncheckedTokenAccountRef`, `UncheckedToken2022MintRef`, `UncheckedToken2022AccountRef`) so every Token-2022 load declares an explicit extension policy (`assert_no_extensions()`, `assert_ata_default_extensions()`, `assert_extensions_allowed(&[...])`, or `allow_any_extensions()`) before inspecting fields
- **Use `as_associated_token_account()`** (or `TokenProgramHandle::load_associated_token_account`) when reading a canonical ATA because it validates the runtime owner, derived address, stored current authority, and stored mint together; enforce state, delegate, close-authority, and extension policy on the returned unchecked view
- **Skip `assert_associated_token_address()` when the same account feeds an `associated_token_account::instructions::Create` or `CreateIdempotent` CPI**, because that program derives the identical seeds and returns `InvalidSeeds` on a mismatch; reserve the assertion for validation-only paths that never reach an ATA instruction
- **Create accounts through the typed creation builders**, which reject targets whose storage is not zeroed with `AccountAlreadyInitialized`
- **Use `invoke_with` or `invoke_signed_with`** when fixed-account creation must establish nonzero values before final PinaPod validation
- **Use `invoke_with_bump` or `invoke_signed_with_bump` when the account stores its own bump**, and store the bump they pass to the initializer; a stored bump that does not derive the account's address makes every later `load_pda` fail with `InvalidSeeds`
- **Use generated `load_pda` or `load_pda_mut`** when a fixed stored-bump PDA handler needs a typed guard, so recursive content and the PDA address are validated once
- **Use generated `with_stored_bump_pda`** when a compact stored-bump PDA handler needs a compact view and the address is already established, so the layout and stored-bump PDA address are validated during the same borrow
- **Use generated `load_checked_pda` / `load_checked_pda_mut` instead of `load_pda*`, or `with_checked_pda` instead of `with_stored_bump_pda`,** when an untrusted caller chooses which account the handler loads; they search for the canonical bump and reject any shadow account created at a noncanonical bump
- **Validate dynamic program accounts** with Pina's `assert_program()` before explicitly unverified CPI invocations; static and self-verifying CPI APIs need no redundant assertion
- **Use `as_account::<T>()` or `as_account_mut::<T>()`** when a handler needs fixed-account fields; these guard-backed loaders check the owner, discriminator, exact size, and nested values
- **Reserve `assert_type::<T>()` for validation-only paths** that do not need typed fields, and never treat it as proof for a later raw cast
- **Use `send_owned(&ID, amount, recipient)`** for direct lamport debits; it verifies that the program owns the sender before mutation
- **Close accounts with `close_with_recipient(&ID, recipient)` or `close_account_typed::<T>(&ID, recipient)`** — both zero account data bytes before transferring lamports and closing, and `close_account_typed` statically rejects `#[account(..., non_closable)]` schemas at compile time
- **Use `pina::introspection::InstructionsView::try_from_account` / `try_from_readonly`** for `Instructions`-sysvar authorization checks — it enforces `assert_top_level_instruction()` automatically so nested CPIs cannot spoof companion instructions
- **Use `CreateProgramAccount` or `CreateCompactProgramAccount` for canonical PDA creation**; their explicit-bump variants also reject noncanonical bumps without separate seed assertions
- **Reserve `CreateProgramAccountWithUncheckedBump` for seed namespaces that already bind uniqueness**; it checks the supplied bump derives the account's address but does not prove it canonical
- **Keep `assert_seeds()` / `assert_canonical_bump()` for validation-only paths** that are not immediately followed by a checked creation builder
- **Give each account type its own seed namespace** so PDAs cannot collide across account types
- **Mark stateful post-quantum accounts (Winternitz/XMSS) with `#[account(..., non_closable)]`**: enforce monotonicity with `assert_monotonic_leaf`, omit `ClosableAccount` at compile time, and guard against replay with `assert_stateful_account_non_closable`

<!-- {/pinaSecurityBestPractices} -->

<!-- {@pinaCloseAccountGuidance} -->

Closing accounts safely:

- `close_with_recipient(&ID, recipient)` (and `CloseAccount` / `CloseAccountZeroed` / `close_account_zeroed`) verifies that `ID` owns the account, zeroes the account data bytes in-place, transfers all remaining lamports to `recipient`, and closes the account handle.
- Prefer `close_account_typed::<T>(&ID, recipient)` when closing a known Pina schema: it additionally checks the discriminator on-chain and enforces `T: ClosableAccount` at compile time, rejecting `#[account(..., non_closable)]` schemas before compilation succeeds.
- Raw `AccountView::close_without_zeroing(&ID, recipient)` and the inherent `AccountView::close()` skip data zeroing. Neither is exposed on `WritableAccount` / `WritableSignerAccount`. `close_with_recipient` and `close_account_zeroed` zero the data first. The `account-resize` feature only affects realloc helpers; it does not change close semantics.

<!-- {/pinaCloseAccountGuidance} -->

<!-- {@pinaVerificationLadder} -->

| Tier | Tool / mechanism                                              | What it establishes                                                                                                                                                                  | Runs in CI?                                                      |
| ---- | ------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------- |
| 1    | `PinaPod`, `#[account]`, & Tier-1 types                       | Valid layouts/UTF-8/tags/discriminators, `!Copy` capability handles, typestate Token-2022 policies, `ClosableAccount`/`non_closable`, `InstructionsView`, & discriminator uniqueness | Every PR (`cargo test`)                                          |
| 2    | `#[pina(validate(...))]`, Clippy defaults, & `pina lint`      | Decode-time preconditions, `clippy.toml` + `overflow-checks = true`, and 7 compiler lints (6 MIR + 1 HIR: CPI borrows, dynamic CPI targets, post-CPI reloads, remaining bounds, bumps, sysvars) | Every PR (`lint` & `security`)                                   |
| 3    | Spec Cards (`pina spec`)                                      | Explicit invariant IDs, exact byte offsets, TCB boundaries, and error rules                                                                                                          | Generated via `pina spec`                                        |
| 4    | `proptest` & `pina_fuzz`                                      | Stateful transition sequences, conservation laws, parser crash resistance                                                                                                            | Every PR (`coverage`)                                            |
| 5    | `Miri`                                                        | Absence of UB and aliasing violations on host-tested `unsafe` paths                                                                                                                  | Post-merge / `ci-full`                                           |
| 6    | `Kani`                                                        | Bit-precise exhaustive proofs of guards, checked math, and compact sizing                                                                                                            | `kani-quick` on core PRs; `kani-compact` post-merge / `ci-full` |
| 7    | `Surfpool` & `mollusk-svm`                                    | End-to-end runtime, rent, CPI, and transaction rollback on real sBPF v3                                                                                                              | Every PR (`surfpool`)                                            |
| 8    | `qedsvm` (Lean 4) / Certora CVLR                              | Machine-checked theorems over the compiled sBPF v3 `.so` bytecode                                                                                                                    | Out-of-tree runner                                               |

<!-- {/pinaVerificationLadder} -->
