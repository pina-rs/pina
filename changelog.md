# Changelog

All notable changes to this project will be documented in this file.

## Unreleased

## [0.27.0](https://github.com/pina-rs/pina/releases/tag/v0.27.0) (2026-12-22)

Grouped release for `core`.

### Breaking Changes

#### ABI 0.22: unified types and synthesized auto transitions

_Packages:_ 🔴 _pina_, 🔴 _pina_cli_, 🔴 _pina_macros_, 🟢 _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #814](https://github.com/pina-rs/pina/pull/814)

- Advance `pina_abi::ABI_VERSION` to `0.22` (dropping legacy 0.20/0.21 converters and `--pin-legacy`) and introduce the unified `WireType` AST, `DefinedTypeSchema` (`manifest.definedTypes`), and deterministic automatic transition planner (`AutomaticMovePlan`, `plan_automatic_transition`, `collapse_automatic_chain`).
- Canonicalize wire-equivalent surface spellings (`u64` / `PodU64`, `Address` / `Pubkey`, `Option<T>` / `PodOption<T>`) in schema hashes while keeping `Address` distinct from `[u8; 32]`, and hash only wire-semantic fields in `ProcessContract::wire_sha256`.
- Deduplicate `PublicationLedger` into a top-level `frozen` pin table with `processSha256` pins and per-receipt `freezes` flags so devnet/localnet deploys do not permanently freeze versions.
- Synthesize automatic fixed-layout transitions (including cycle-decomposed swaps, self-copy elimination, zero-fill coalescing, and collapsed multi-hop automatic jumps via `plan_migration_bounded`) directly inside `pina_macros` with zero checked-in automatic `.rs` transition files.
- Replace generated per-program `build.rs` scripts and `tests/abi_layout.rs` files with direct `include_bytes!` manifest tracking in `pina_macros`, `ABI_VERSION` / `SCHEMA_SHA256` constants on migrated structs, and `pina abi layout`.

#### Capability handles, typestate token policies, and safety

_Packages:_ 🔴 _pina_, 🔴 _pina_macros_, 🟠 _pina_cli_, 🟢 _pina_lints_, 🟢 _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #815](https://github.com/pina-rs/pina/pull/815)

- Add zero-cost, `#[repr(transparent)]`, `!Copy` capability handles (`ReadonlyAccount`, `WritableAccount`, `SignerAccount`, `WritableSignerAccount`, `ReadonlyAccounts`, `WritableAccounts`) with full `#[derive(Accounts)]`, `AccountsCursor`, `AccountInfoValidation`, `AsTokenAccount`, and Codama IDL signer/writable inference support.
- Make `CloseAccountWithRecipient::close_with_recipient` (and `CloseAccount`) zero account data bytes before closing by default, keeping an explicit raw `AccountView::close_without_zeroing` escape hatch, and add `ClosableAccount` / `NonClosableAccount` (`#[account(..., non_closable)]`) with compile-time-checked `close_account_typed<T: ClosableAccount>`.
- Add `TokenProgramHandle` and typestate `UncheckedTokenMintRef`, `UncheckedTokenAccountRef`, `UncheckedToken2022MintRef`, and `UncheckedToken2022AccountRef` (with `ATA_DEFAULT_EXTENSIONS`), requiring every Token-2022 load to declare an explicit extension policy (`assert_no_extensions`, `assert_ata_default_extensions`, `assert_extensions_allowed`, or `allow_any_extensions`) before reading fields.
- Seal `AccountsCursor::remaining_mut()` behind macro-only `__remaining_mut_unchecked()` / `__remaining_writable_unchecked()` and enforce the 5-word doc-comment rationale on `#[pina(remaining, distinct = false)]` directly inside `#[derive(Accounts)]`.
- Enforce account discriminator uniqueness on stable Rust via coherence (`__UniqueAccountSlot<__DiscSlot<WIDTH, VALUE>>`) emitted by `#[account]`.
- Add top-level-by-default `pina::introspection::InstructionsView` (`try_from_account` / `try_from_readonly` automatically enforce `assert_top_level_instruction()`, with explicit `*_allowing_cpi` opt-ins).

#### Self-describing chunkable Migrate and typed transitions

_Packages:_ 🔴 _pina_, 🔴 _pina_cli_, 🔴 _pina_macros_, 🔴 _pina_codama_renderer_, 🟢 _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #813](https://github.com/pina-rs/pina/pull/813)

- Replace fixed positional `Migrate` slots with a self-describing, chunkable `Migrate` instruction (`[payer, systemProgram, ...accounts]` in any order with arbitrary repeated account instances and an optional trailing `max_steps: u8` byte `1..=255`).
- Add `MigrateAccount::invoke_chunked` / `invoke_signed_chunked`, `AccountMigrationOutcome::PartiallyMigrated`, `parse_migrate_max_steps`, `MigrateContext::with_max_steps` / `for_each_account`, and `MigrateSlot::with_data` / `migrate`, removing `MigrateContext::run_optional`.
- Route the reserved `Migrate` instruction from the cold fallback/error arm of generated entrypoints and move the stale migration ladder into a single cold out-of-line helper so normal business instructions pay zero `Migrate` check overhead.
- Upgrade manual migration transitions (`<= MAX_MIGRATION_WORKSPACE` = 1,024 bytes) to typed `From` / `To` / `ToPatch<'_>` / `CompactMigrationWriter` (`Writer<'_>`) handles with automatic discriminator preservation, while keeping a raw `data: &mut [u8]` fallback for accounts above 1,024 bytes.
- Update generated TypeScript (`getMigrateInstruction`), Dart (`getMigrateInstruction`), and Rust (`Migrate`) clients to accept `accounts` and optional `maxSteps` / `max_steps`.

#### Support `#[pod]` structs and enums in CLI and renderers

_Packages:_ 🔴 _pina_cli_, 🟠 _pina_codama_renderer_, 🟢 _pina_cpi_renderer_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #830](https://github.com/pina-rs/pina/pull/830)

- Extract `#[pod]` structs (`ProgramIr::pinapod_structs`) and `#[pod]` unit enums (defaulting `#[repr(u8)]` when omitted) across top-level and inline non-`#[cfg(test)]` modules, validating uniqueness, enum/struct name disjointness, and acyclic defined-type graphs.
- Lower `#[pod]` structs to Codama `definedTypeNode` structs (`StructTypeNode`), fix compact inline header offset computation for `#[pod]` structs and unit enums via `pina_abi::fixed_type_size_with_defined`, and wrap `TypeNode::Link` items inside fixed arrays `[T; N]` with `FixedSizeTypeNode` so container sizing works across all renderers.
- Derive `Clone, Copy, Debug, PartialEq, pina::PinaPod` on rendered defined structs in `pina_codama_renderer`, and fix `pina_cpi_renderer` `plan_fixed_size` to preserve `definedTypeLinkNode` Rust type names when a struct or enum link is wrapped in `FixedSizeTypeNode`.
- Propagate `#[pod]` structs through `pina spec` layout offsets, `pina rehearse` account catalogs, and `pina migrations` transitive defined-type retention and fail-closed frozen defined-type mutation checks (guiding authors to introduce a new `#[pod]` type such as `<Name>V2` rather than mutating published types in place).
- Extend Dart client hardening (`PinaPodStructLayout`, `PinaPodArrayLayout`, and `types/*.dart` hardening) and Dart event decoder generation (`../types/*.dart` imports and sizes) for `#[pod]` structs and enums while keeping existing generated clients without composite layouts unchanged.

#### Native Rust PMP IDL client and environment CLI flags

_Packages:_ 🔴 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #819](https://github.com/pina-rs/pina/pull/819)

- Replace the Node.js/`npx` `@solana-program/program-metadata` subprocess dependency in `pina idl fetch/diff/publish` (removing `--npx`) with Pina's native Rust Program Metadata Program client over JSON-RPC, supporting chunked staging-PDA writes, `--allow-mainnet`, and authenticated HTTPS RPC URLs.
- Wire `--env <NAME>` across `pina deploy`, `pina rehearse`, `pina verify`, and `pina idl`, add `pina deploy --build --verify`, track `PendingPublication` on `pina deploy --buffer-only`, and normalize `--allow-mainnet`, `--authority`, `--project`, and `--cluster` flag aliases.
- Switch client manifest TOML loading to direct `toml::Value` lookup and box large `Commands` variants to reduce CLI binary size.

#### Shared MIR lint engine and stable Clippy security defaults

_Packages:_ 🟠 _pina_cli_, 🔴 _pina_lints_, 🟢 _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #816](https://github.com/pina-rs/pina/pull/816)

- Rebuild `pina_lints` on one shared `rustc_middle::mir` forward-dataflow engine (`lints::mir_analysis`) powering all 6 CFG/dataflow security lints (`deny_account_borrows_across_cpi`, `require_bounded_remaining_accounts`, `require_canonical_bump_before_pda_write`, `require_post_cpi_balance_reload`, `require_program_check_before_cpi`, and `require_sysvar_assert_before_sysvar_use`), alongside the HIR autofix lint `deny_unused_account_borrow_guards`.
- Fix systemic lint engine blind spots and bugs: remove function-name filtering (`process`/`instruction`) so helper functions are linted everywhere, narrow `should_skip_def_path` strictly to exact `tests` module segments (never skipping `snapshots`, `fuzz`, or `benchmarks`), cover `invoke_*_with_unverified_program` and free-function `pinocchio::cpi::invoke*` under live `RefMut` guards, eliminate `if`/`else` dual-drop false positives, enforce canonical-bump dominance across branches and reassignments, and delete dead Dylint `#[unsafe(no_mangle)]` FFI exports.
- Retire the 20 nightly lints now superseded by Pina's stable-Rust capability handles and macros, standard Clippy + `clippy.toml` defaults, and `pina_cli` structural IDL checks, cutting `pina_lints` from 27 lints to 7 focused compiler-grade rules.
- Scaffold `clippy.toml` (`stack-size-threshold = 768` and `disallowed-methods` for raw `bytemuck::*`, `is_on_curve`, and unchecked sysvar constructors), `[lints.clippy]` (`arithmetic_side_effects`, `large_stack_arrays`, `large_stack_frames`, `disallowed_methods` = `"deny"`), and `overflow-checks = true` in `pina init`.

### Features

#### Add hybrid table-driven instruction dispatch

_Packages:_ 🟠 _pina_, 🟠 _pina_macros_, 🟢 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #823](https://github.com/pina-rs/pina/pull/823)

- Add `dispatch = "auto" | "inline" | "table"` to `#[discriminator(entrypoint, ...)]` (default `"auto"`, switching from inline match arms to `.rodata` table-driven dispatch above 20 routes while keeping `<= 20`-route programs byte-identical), and accept `dispatch` in `pina_cli`'s discriminator parser for IDL generation and `pina build`.
- Add per-variant `#[pina(hot)]` (up to 4 hot variants in table mode) to emit direct inline fast-path arms ahead of table lookup, with compile-time validation on duplicates, unknown options, non-entrypoint enums, and `> 4` hot variants.
- Extend `__AliasLayout` with `signer_mask` for `SignerAccount` / `WritableSignerAccount` capability handles (including nested `#[derive(Accounts)]` shifting, excluding `#[pina(validate(signer))]` to preserve custom errors) and add `AccountsCursor::from_table_prechecked` to eliminate redundant writability and signer checks inside table thunks.
- Share one 32-byte `.rodata` `DirectRouteDesc` table (contiguous/dense `O(1)`, sparse sorted `O(log N)`, and sparse unsorted `O(N)` across `u8`/`u16`/`u32`/`u64`) and sealed `TableDispatchContext` thunks across `dispatch_entrypoint!`, `dispatch_entrypoint_legacy!`, and `nostd_entrypoint!`.

#### Add opt-in outlined-spines feature for SBF size

_Packages:_ 🟠 _pina_, 🟢 _pina_macros_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #824](https://github.com/pina-rs/pina/pull/824)

- Add the opt-in `outlined-spines` Cargo feature on `pina` (disabled by default, with zero binary or CU impact when off) and add `build:pina:outlined-spines-only` to the `devenv.nix` feature matrix.
- Erase const seed-capacity and generic `<P, T, F>` parameters in `cpi.rs` (`allocate_account_outlined`, `allocate_and_initialize_outlined`, `CompactInitOps`, `CompactUpdateOps`, `realloc_compact_account_outlined`, `invoke_cpi_handles_outlined`, and outlined system/realloc helpers).
- Add non-generic `#[inline(never)]` account-loader, lamport-transfer, and account-closure spines in `impls.rs` (`borrow_account_bytes_outlined`, `borrow_account_bytes_mut_outlined`, `borrow_owned_bytes_outlined`, `update_compact_bytes_outlined`, `close_with_recipient_outlined`, `close_account_typed_outlined`, `send_owned_outlined`, and `invalid_fixed_account_size_outlined`).
- Route SBF `is_derived_address` through one shared `is_derived_address_outlined` kernel and outline `sbf_derive_ata_raw` when `outlined-spines` is enabled.
- Delegate `#[pda]`'s `load_checked_pda`, `load_checked_pda_mut`, `with_stored_bump_pda`, and `with_checked_pda` to `#[doc(hidden)]` helpers in `pina` without emitting consumer `#[cfg]` tokens.

#### Add `#[pod]` for reusable nested structs and unit enums

_Packages:_ 🟠 _pina_, 🟠 _pina_macros_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #828](https://github.com/pina-rs/pina/pull/828)

- Add the `#[pod]` attribute macro in `pina_macros` (re-exported by `pina`) for defining reusable alignment-1 fixed structs and explicit-discriminant unit enums (`#[repr(u8 | u16 | u32 | u64)]`, defaulting to `u8`) that embed directly inside `#[account]`, `#[instruction]`, `#[event]`, and other `#[pod]` structs.
- Generate `From<T> for TZc` on `#[pod]` structs so native struct values compose ergonomics-first with `.into()`, `PodVec::try_push`, and compact `*Patch` builders (`Option<T>` and `[T; N]` included) under `#![forbid(unsafe_code)]`.
- Enforce compile-time auditing via `#[doc(hidden)] pina::__PinaPodType` so raw `#[derive(PinaPod)]` items, manual `ZcField` implementations (including inside `Vec<T, N>`), and nested `#[account]` structs remain rejected with an actionable diagnostic pointing to `#[pod]`.

#### Polymorphize migrations and lift v0-only out of resize

_Packages:_ 🟠 _pina_, 🟠 _pina_macros_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #822](https://github.com/pina-rs/pina/pull/822)

- Replace per-account generic migration executor instantiations with a zero-`unsafe`, callback-inverted `MigrateVtable` shared across both the reserved `Migrate` instruction (`process_migrate`) and inline `MigrateAccount::invoke*` calls.
- Emit a zero-resize v0-only migration verifier (`__validate_migrate_request_v0`) when every migratable account is at version `0`, preserving the `Migrate` wire and client contract while dead-code-eliminating `Rent::get`, `SystemTransfer`, `AccountView::resize`, and the multi-step executor, and lifting v0-only programs out of the `account-resize` feature requirement.
- Deduplicate the SBF ATA derivation kernel (`sbf_derive_ata_raw`) and extract a non-generic Token-2022 extension allowlist check (`extensions_in_allowlist`).

#### Add 4 KiB stack-overflow guard and compact build profile

_Packages:_ 🟠 _pina_cli_, 🟠 _pina_profile_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #825](https://github.com/pina-rs/pina/pull/825)

- Add a CFG-safe `SBPFv3`/`SBPFv0` static stack-frame analyzer to `pina_profile`, exposing `ElfInfo::sbpf_version`, `FunctionProfile::stack_bytes`, `ProgramProfile::max_stack_bytes`, `ProgramProfile::stack_overflow_functions`, `DEFAULT_SBF_STACK_LIMIT` (4096), `DEFAULT_SBF_STACK_WARN_THRESHOLD` (3072), and `check_stack_frames`, plus stack-column and threshold warnings in `pina profile` text output (with full backward compatibility for saved JSON baselines).
- Add belt-and-suspenders 4 KiB stack-frame protection across `pina build`, `pina build --verify`, and `pina release prepare`: live LLVM `stderr` interception for silent exit-0 frame overflows plus post-build static ELF inspection (warning at >= 75%, failing hard above the limit unless `--allow-stack-overflow` or `--stack-limit <BYTES>` is passed).
- Add `SizeProfile::Compact` (`pina build --profile compact` and `[build] profile = "compact"` in `pina.toml`) pairing `opt-level = 3`, fat LTO, `codegen-units = 1`, `panic = "abort"`, and SBF-proven LLVM outlining/ICF flags (`mergefunc`, `iroutliner`, `--inline-threshold=50`, `--inlinehint-threshold=50`, `--unroll-threshold=0`, `--icf=all`), plus `--outlined-spines` (`[build] outlined-spines = true`) and deterministic container forwarding under `--verify`.
- Warn explicitly when `[profile.release]` declares `opt-level = "s"` or `"z"` (which regress SBF binary size on LLVM's SBF backend) and add `--stack-limit <BYTES>` and `--deny-stack-overflow` (exit code `2`) to `pina profile`.

#### Add release verification primitives and slim CLI serde

_Packages:_ 🟠 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #821](https://github.com/pina-rs/pina/pull/821)

- Add `pina_cli::migrations::finalize_pending_publication_for_target` so callers can promote a pending publication only when its cluster, RPC label, and environment match the target being finalized, and allow attaching a real `buffer_address` onto a matching `buffer_address = None` pending reservation.
- Add `pina_cli::deploy::buffer_authority_handoff_command` and an atomic finalized-commitment program loader helper for release verification.
- Add `to_json_pretty` helpers on `BuildTimeAuditReport`, `RehearsalReport`, `TrustVerdict`, `DeploymentPlan`, and `RehearsedDeploymentPlan`, and eliminate duplicate `FlatMapSerializer`, `CompactFormatter`, and `SliceRead` monomorphizations across `pina_cli`.

#### Add native Rust chunked PMP engine and paid-RPC support

_Packages:_ 🟠 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #817](https://github.com/pina-rs/pina/pull/817)

- Add arbitrary-seed Program Metadata Program (PMP) PDA derivation, bounded zlib/raw metadata decoding, and chunked staging-PDA write planning (`Allocate`, chunked `Write`, `Extend`, `Close`) in `pina_cli::verify_anchor`.
- Add internal unsigned verification transaction planning for multisig upgrade flows across PMP and OtterVerify backends.
- Add `Cluster::from_rpc_target` supporting authenticated `https://` RPC endpoints with credential-redacting URL display.

#### Add project environments and buffer publication tracking

_Packages:_ 🟠 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #818](https://github.com/pina-rs/pina/pull/818)

- Add `[environments.<name>]` (`cluster`, `rpc_url_env`, `program_id`, `upgrade_authority`, `payer`, `deploy_mode`, `freeze_migrations`, `verifiable`, `publish_idl`, `anchor_verify`) and `[release]` sections to `pina.toml`.
- Add optional `environment` and `bufferAddress` fields to `pina_abi::PublicationReceipt` and `PendingPublication`, along with updated Draft 2020-12 JSON Schema fixtures.
- Extend `pina_cli::migrations` publication ledgers to support non-freezing environment publications and staged buffer finalization.
- Switch `pina.toml` and fast `Cargo.toml` manifest parsing to direct `toml::Value` traversal for smaller CLI binary size.

#### Add content-addressed 4-stage pina release CLI workflow

_Packages:_ 🟠 _pina_cli_, 🟢 _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #820](https://github.com/pina-rs/pina/pull/820)

- Add the 4-stage content-addressed `pina release` lifecycle (`prepare`, `rehearse`, `ship`, `finalize`) pinning `<library>-<elf-sha256>.so`, `<library>-<elf-sha256>.json`, `idl.json`, `manifest.snapshot.json`, and `compute-units.json` by SHA-256, with fail-closed tamper detection, `squads-bundle.json` multisig export, and on-chain `ProgramData` hash verification before committing frozen receipts.
- Deduplicate `syn::visit::Visit` AST traversal (`SharedAstVisitor`) and JSON value parsers for verified build records, build-time audits, and explained transactions to keep CLI binary size down.
- Document `[environments.<name>]`, `[release]`, `pina release`, and updated `pina deploy` options across the mdBook guide, CLI help snapshots, and bundled Pina agent skills.

#### Support `DefinedTypeSchema::Struct` in ABI manifests

_Packages:_ 🟠 _pina_macros_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #829](https://github.com/pina-rs/pina/pull/829)

- Add `DefinedTypeSchema::Struct` to `pina_abi` so reusable `#[pod]` structs are recorded in `manifest.definedTypes`, validated with cycle detection, nesting depth bounds, and memoized fixed-size calculation, and folded transitively into `DataSchema::sha256_with_defined` with canonical `wire_type` field normalization.
- Guard automatic zero-fill migration planning (`plan_automatic_transition` and `collapse_automatic_chain`) with `WireType::allows_zero_bytes` so adding a non-zero-based `#[pod]` enum directly, inside a `#[pod]` struct, or inside a non-empty array fails closed to a manual transition instead of zero-filling invalid account bytes.
- Regenerate Draft 2020-12 `manifest.schema.json` artifacts for `abiVersion` `"0.22"` and add migration macro expansion coverage for nested `#[pod]` structs and enums.

- **Support defined types in generated CLIs.** Support `definedTypeLinkNode` (`#[pod]` unit enums and fixed structs), `Option<T>`, and typed fixed/prefixed arrays across Rust, TypeScript, and Dart generated CLIs, and implement `From<Struct> for StructZc` on generated Rust client defined structs. _Packages:_ 🟠 _pina_cli_renderer_, 🟠 _pina_codama_renderer_, 🟠 _pina_codama_renderer_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #837](https://github.com/pina-rs/pina/pull/837)

### Fixes

#### Revamp docs, skills, CLI help, and pina init scaffold

_Packages:_ 🟢 _pina_, 🟢 _pina_cli_, 🟢 _pina_lints_, 🟢 _pina_macros_, 🟢 _pina_cli_npm_, 🟢 _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #826](https://github.com/pina-rs/pina/pull/826)

- Upgrade `pina init` to scaffold `#[discriminator(entrypoint)]`, `dispatch_entrypoint!`, `SignerAccount<'a>`, `solana = "4.4.2"`, and updated `clippy.toml` sysvar guidance.
- Refresh all mdBook guides, tutorials, CLI docs, CLI help snapshots, `mdt` templates, landing page, READMEs, crate rustdocs, and bundled agent skills (`packages/pina__skill` / `crates/pina_cli/skill`) to teach capability handles, typestate Token-2022 extension policies, default-zeroing typed account close, top-level-by-default `InstructionsView`, 7 MIR/HIR compiler security lints + `clippy.toml` defaults, ABI `0.22` synthesized transitions, native Rust PMP `pina idl`, and the 4-stage `pina release` workflow as a clean v1 baseline.
- Refresh `evals/pina-skill/` fixtures and scenarios for ABI `0.22` and current CLI behavior.

#### Fix P0 ABI, migration, CLI, and lint bugs

_Packages:_ 🟢 _pina_, 🟢 _pina_cli_, 🟢 _pina_lints_, 🟢 _pina_macros_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #811](https://github.com/pina-rs/pina/pull/811)

- Zero-fill newly grown bytes in `apply_first_effect` when pre-funded accounts resize on step 1, eliminating potential realloc residue.
- Move the stale instruction migration workspace array into a `#[cold] #[inline(never)]` helper so current-version instructions allocate zero stack workspace on the hot path.
- Eliminate redundant destination validation passes per migration step by committing the version byte before running a single validation pass.
- Report `PinaProgramError::MigrationRequired` (instead of `InvalidAccountSize` or `InvalidAccountData`) when loading stale resized fixed or compact migrated accounts, with zero overhead for non-migrated accounts.
- Gate `InstructionEnvelopeGate` strictly on `#[discriminator(entrypoint)]` enums, reject trailing garbage bytes on current zero-field instructions, and eliminate $O(R \times E)$ `process_versioned` monomorphization in `#[discriminator(entrypoint)]`.
- Share CRLF-normalized transition source hashing (`pina_abi::sha256_normalized_source`) between `pina_cli` and `pina_macros`, preserve module-qualified user types in historical ABI rendering, and remove redundant `manifest.validate()` calls.
- Make `SchemaConsts` track file-based module paths, ignore `#[cfg(test)]` items/modules, keep qualified lookups resolvable on bare-name collisions, and replace the immortal `OnceLock` proc-macro cache with an mtime-checked `Mutex` cache.
- Detect mixed-width byte-prefix discriminator collisions in both `pina_cli` and `pina_lints`.
- Compare canonical wire types on `--rename`, include presence bytes in optional compact tail offset comments, accept legacy `pina migrations make` automatic headers, verify on-chain account `owner` in `pina migrations inspect`, resolve instruction account slots via `ProgramIr` in `pina migrations status` cost previews, align `build_reproduce_instructions` to `VerifyDriver`, fix `pina lint` `--features bpf-entrypoint` / `--locked` handling and concurrent staging filenames, and match exact path segments in `pina_lints::shared::should_skip_def_path`.

#### Upgrade pinapod to 0.4.14

_Packages:_ 🟢 _pina_, ⚪ _pina_cli_, ⚪ _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #839](https://github.com/pina-rs/pina/pull/839)

Bump the workspace `pinapod` dependency from `0.4.11` to `0.4.14` and refresh the root, `pina_fuzz`, `pina_fuzz/fuzz`, and framework-comparison lock files.

- **0.4.12** adds const-`MAX`-specialized SWAR ASCII UTF-8 validation, fuses compact `Patch::try_update_or_len` into a single pass, adds inline short-copy fast paths, and replaces checked prefix/offset chains with exact width-bounded arithmetic for `PFX <= 2`.
- **0.4.13** adds the opt-in `compact-descriptor` codec engine and compact RFC 3629 UTF-8 validator, and emits `#[cfg_attr(not(target_arch = "bpf"), allow(clippy::large_stack_frames))]` on `#[derive(PinaPod)]` generated items so host `cargo clippy` under `stack-size-threshold = 768` stays clean without crate-wide overrides.
- **0.4.14** tightens SBF UTF-8 validation (`validate_utf8_rfc3629` zero-`.rodata` 8-byte SWAR + 12-bit nibble-mask state machine), delegates `copy_nonoverlapping_fast` directly to `sol_memcpy_` on Solana SBF/BPF targets, and trims redundant checked additions and register spills in compact patch codegen.
- Update the CLI docs and agent skill references to reflect that both Pina's proc macros and `pinapod`'s `#[derive(PinaPod)]` scope host-only `clippy::large_stack_frames` allows automatically.

#### Add `pod_types_program` example and renderer Clippy fixes

_Packages:_ ⚪ _pina_cli_, ⚪ _pina_skill_, 🟢 _pina_cli_renderer_, 🟢 _pina_codama_renderer_, 🟢 _pina_cpi_renderer_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #838](https://github.com/pina-rs/pina/pull/838)

- Add the `examples/pod_types_program` workspace example demonstrating reusable `#[pod]` structs and unit enums across fixed PDAs (`Option<T>`, `[T; N]`, nested `#[pod]` structs), compact PDAs (`String<N>` and `Vec<T, N>` tails resized via `UpdateResizableAccount`), fixed and compact instructions, events, ABI migrations, deterministic Surfpool tests, and all 7 generated client/CLI families.
- Fix `pina_codama_renderer` to emit `.map(::core::convert::Into::into)` instead of a redundant closure on direct fixed-array `From<T> for TZc` conversions.
- Fix `pina_cpi_renderer` to gate `use pina::Address;` on actual usage in generated `types/` modules and rebind planned `self_value` placeholders cleanly without redundant parenthesized borrows, dereferences, or slicing.
- Fix `pina_cli_renderer` to drop the duplicate `#![allow(dead_code)]` in `types.rs`, pass `crate::types::defined_*_json` function items directly to `.map(...)`, and bind `&str` flag labels cleanly without `&format!(...)` inside `format!`.
- Reference `examples/pod_types_program` and clarify `#[pod]` / migration testing ergonomics in the framework docs and bundled Pina agent skill.

#### Allow host `large_stack_frames` on macro impls

_Packages:_ 🟢 _pina_macros_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #827](https://github.com/pina-rs/pina/pull/827)

Emit `#[cfg_attr(not(target_arch = "bpf"), allow(clippy::large_stack_frames))]` on sibling `impl` blocks generated by `pina_macros` (`#[discriminator(entrypoint)]`, `#[account]`, `#[instruction]`, `#[event]`, `#[pda]`, `#[derive(Accounts)]`, validation, and migration impls). Programs using `pina init`'s `clippy.toml` (`stack-size-threshold = 768`) and `large_stack_frames = "deny"` no longer fail Clippy on macro-generated routers, account parsers, or migration helpers, while user-written instruction handlers remain strictly checked and BPF builds are unaffected.

### Documentation

#### Document `#[pod]` structs, unit enums, and migration rules

_Packages:_ ⚪ _pina_, ⚪ _pina_cli_, ⚪ _pina_macros_, ⚪ _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #831](https://github.com/pina-rs/pina/pull/831)

- Document reusable `#[pod]` fixed structs and unit enums across the framework book (`core-concepts.md`, `pinapod-safety-boundary.md`, `security-model.md`, `migrations/flow.md`, `migrations/abi-versioning.md`, `cli/migrations.md`), `mdt` templates, crate readmes, and the bundled `pina` agent skill.
- Cover fixed/compact view and `*Patch` usage (`&[TypeZc]` slices for compact `Vec<T, N>` tails), contiguous 0-based enum discriminants for Codama clients, generated CLI enum/JSON flags, published `#[pod]` immutability (`<Name>V2` evolution), and why compact tagged-union enums are intentionally omitted.

## [0.26.1](https://github.com/pina-rs/pina/releases/tag/v0.26.1) (2026-12-15)

Grouped release for `core`.

### Features

#### Add batch Ed25519 verification and optimize examples

_Packages:_ 🟠 _pina_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #805](https://github.com/pina-rs/pina/pull/805)

- Add allocation-free same-message batch Ed25519 verification (`verify_batch_same_message`, `verify_batch_same_message_slices`, `is_valid_batch_same_message`, `is_valid_batch_same_message_slices`) to `pina::ed25519`, folding up to 16 signatures into a single `sol_curve_multiscalar_mul` syscall using deterministic 128-bit Fiat-Shamir weights.
- Wire batch Ed25519 verification and single-pass `Multisig` loading into `multisig_program::ProposalApproveSigned`, and replace remaining canonical `assert_seeds` searches with stored-bump `is_derived_address` checks.
- Replace canonical `assert_seeds` searches and duplicate account loads with stored-bump checks across `falcon_vault_program`, `quantum_vault_program`, and `privacy_pool_program`.
- Batch 2-output Merkle tree updates (`insert_two_leaves`) and remove redundant zero-fills, unused `alloc` feature, and SBF software `sha2` in `privacy_pool_program`.
- Vectorize `heap_alloc_program::fill_and_sum` with 8-byte SWAR lane accumulation.
- Add a host benchmark for 16-signature batch Ed25519 verification in `crates/pina/tests/benchmarks.rs`.

#### Optimize pina and pina_macros SBF codegen

_Packages:_ 🟠 _pina_, 🟢 _pina_macros_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #806](https://github.com/pina-rs/pina/pull/806)

- Add shared `#[doc(hidden)]` runtime helpers (`__account_header_error`, `__is_same_account`, and `__with_current_instruction_data`) in `pina` and route generated macro code through them to deduplicate cold error stubs, use single-register pointer equality for `distinct_from` on SBF, and keep current-version instruction migration free of stack workspace zero-fills.
- Remove `core::fmt::Debug` formatting from SBF `abort_after_mutation` panics in `pina::migration` to avoid pulling `ProgramError` formatting machinery into SBF binaries.
- Route `#[pda]` `assert_seeds` and `assert_stored_bump` through `pina::is_derived_address` so stored-bump validation skips the redundant ed25519 curve check.
- Skip no-op `PinaValidate::validate` calls and redundant compact post-write re-parses when a schema declares no application validation rules, and mark declarative comparison and `distinct_from` error paths cold with `pinocchio::hint::cold_path()`.
- Add focused host benchmarks for validation-free compact instruction initialization and current-version migration dispatch in `crates/pina/tests/benchmarks.rs`.

#### Shrink client bundles, CPI buffers, and CLI decoders

_Packages:_ 🟢 _pina_cli_, 🟢 _pina_cpi_renderer_, 🟢 _pina_codama_renderer_cli_, 🟠 _pina_codama_renderer_cpi_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #807](https://github.com/pina-rs/pina/pull/807)

- Tree-shake generated TypeScript `pinaPodCodecs.ts` helpers to emit only functions referenced by each client (-65% total helper size across all 31 generated clients), optimize UTF-8 validation and integer fast paths, hoist `fetchAllMaybe*` decoders out of `Array.map`, and emit ESM `"type": "module"` + `"sideEffects": false` manifests.
- Optimize generated Dart `pina_pod_codecs.dart` helpers with zero-copy `Uint8List.sublistView`, native `int` fast paths for widths `<= 4`, and allocation-free UTF-8 length validation.
- Bound variable-width CPI instruction `MAX_DATA_LEN` buffers using Pina's compact instruction capacity markers in `pina_cpi_renderer`, dropping all 9 variable CPI instructions from up to 65,587 B to <= 2,431 B (safely within Solana's 4 KiB SBF stack limit).
- Replace O(n^2) `BigInt` + `unshift`/`insert(0)` Base58 decoders in TypeScript and Dart CLI renderers with 3-digit 32-bit-limb lookup decoders (~14x faster on 2,420-byte ML-DSA-44 signatures), plus nibble hex decoding and zero-copy canonical Base64 validation.
- Resolve native `@pina-rs/cli` binaries in-process inside `@pina-rs/codama-renderer-cpi` to skip spawning an intermediate Node.js launcher process.
- Parallelize per-program isolated client generation in `scripts/generate-pina-clients.sh` while keeping shared Dart manifests deterministic, and add `scripts/benchmark-js.ts` + `scripts/tests/benchmark-js.test.ts` regression gates.

### Fixes

#### Optimize SBF PDA loaders, token loaders, and Keccak

_Packages:_ 🟢 _pina_, 🟢 _pina_macros_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #799](https://github.com/pina-rs/pina/pull/799)

- Fuse stored-bump PDA verification and account loading via `__load_pda_inlined` / `__load_pda_mut_inlined`, preserving verified owner, size, and writability assumptions across `is_derived_address`.
- Optimize Token-2022 mint/account loaders and outline cold ATA mismatch logging.
- Unroll `keccak_p1600` to reduce SBF compute units and binary size across post-quantum programs.

#### Shrink CLI binaries, trim deps, and track CLI size

_Packages:_ 🟢 _pina_cli_, 🟢 _pina_macros_, 🟢 _pina_cpi_renderer_, 🟢 _pina_profile_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #804](https://github.com/pina-rs/pina/pull/804)

- Add a dedicated `[profile.dist]` release profile (`lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, `panic = "abort"`) for distributed `pina` CLI binaries in `build-release.yml` and `performance.yml`.
- Track deterministic `pina` CLI binary size alongside command timings in `scripts/benchmark-cli.ts`, and build `pina_cli` with `--release` in `scripts/profile-tracked-examples.ts`.
- Narrow `pina_profile`'s `object` dependency to `read_core` + `elf` using `ElfFile64`, removing five unused binary format parsers from `pina_profile` and `pina_cli`.
- Replace `cap-tempfile` in `pina_cpi_renderer` with capability-relative atomic temporary file replacement on `cap_std::fs::Dir`, removing `cap-tempfile`, `uuid`, and `rustix-linux-procfs` from the CLI closure.
- Route `js_client` and `dart_client` IDL loading through `parse_codama_root` to avoid duplicate `RootNode` serde monomorphizations.
- Gate `pina_abi`'s `schemars` dependency behind a default-enabled `schema` feature so `pina_macros` no longer pulls `schemars_derive` into downstream Solana program builds.
- Fix the inverted `[profile.release.build-override]` template in `pina init` so build scripts and proc macros compile at `opt-level = 0` instead of `opt-level = 3` with `codegen-units = 1`.

#### Clear inherited git state before the hermetic rebuild

_Packages:_ 🟢 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #792](https://github.com/pina-rs/pina/pull/792)

`pina verify --rebuild` clones and inspects a foreign repository, but it inherited whatever `GIT_DIR`, `GIT_WORK_TREE`, `GIT_INDEX_FILE`, and the other variables `git rev-parse --local-env-vars` lists. Git exports those to hooks and child processes so a hook can find the repository it was invoked for, so a rebuild started from a git hook — or any shell that already exports them — pointed its `git init`/`add`/`fetch`/`checkout` at the invoking repository instead of the temporary clone, and failed with `fatal: this operation must be run in a work tree`.

`run_git` now clears the local git environment through the same `sanitize_git_environment` helper the verifiable-build path already uses, so the clone is hermetic regardless of the caller. The `verify_program` unit test that creates its own fixture repository clears the same variables, matching what `git help hooks` prescribes for hooks that operate on a foreign repository.

#### Speed up profiling, ABI consts, CLI commands, and lints

_Packages:_ 🟢 _pina_cli_, 🟢 _pina_lints_, 🟢 _pina_profile_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #808](https://github.com/pina-rs/pina/pull/808)

- Replace linear syscall lookup, redundant ELF/DWARF reparses, and quadratic call-chain expansion in `pina_profile` with compile-time sorted lookup tables, single-pass ELF loading, binary-searched DWARF scopes/units, cached line tables, and borrowed trace aggregation.
- Lower `pina_abi` schema constant expressions into owned AST nodes once instead of stringifying and reparsing with `syn` on every fixpoint iteration.
- Avoid double project discovery and double Rust AST parsing in `pina idl` and `pina spec`, avoid re-reading transition files during migration verification, bypass Clap for `pina verify schema` and `pina verify toolchains`, and recognize all fresh-bump and rent-prefetched PDA creation builder methods.
- Cache per-body `FunctionFacts` and per-`DefId` path strings across late lint passes in `pina_lints`.

### Documentation

#### Revamp documentation, MDT templates, skill, and website

_Packages:_ ⚪ _pina_, ⚪ _pina_cli_, ⚪ _pina_lints_, ⚪ _pina_macros_, ⚪ _pina_cli_renderer_, ⚪ _pina_codama_renderer_, ⚪ _pina_cpi_renderer_, ⚪ _pina_profile_, ⚪ _pina_sdk_ids_, ⚪ _pina_test_, ⚪ _pina_codama_renderer_cpi_, ⚪ _pina_codama_renderer_cli_, ⚪ _pina_cli_npm_, ⚪ _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #791](https://github.com/pina-rs/pina/pull/791)

- Consolidate crate READMEs, module docs, CLI bundled docs, lint reference, and book chapters onto single-source MDT templates (`templates/crates.t.md`, `templates/lints.t.md`, `templates/pina-overview.t.md`).
- Refresh `@pina-rs/skill` and `pina skill` topics (`SKILL.md` and all five references) plus `pina --help` so coding agents have complete coverage with or without the standalone skill package.
- Remove version-to-version upgrade prose and historical scratch docs; align tutorials, examples, security guide, root `readme.md`, and `pina.rs` landing/book pages with the current codebase.
- Refresh yanked and advisory-flagged lockfile entries (`serde` 1.0.230, `ark-crypto-primitives` 0.5.1, `rustix` 1.1.6).

## [0.26.0](https://github.com/pina-rs/pina/releases/tag/v0.26.0) (2026-12-04)

Grouped release for `core`.

### Breaking Changes

#### Decouple `pina_test` and upgrade Pinocchio to 0.12

_Packages:_ 🔴 _pina_, 🔴 _pina_test_, 🟠 _pina_cli_, ⚪ _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #739](https://github.com/pina-rs/pina/pull/739)

Decouple `pina_test` from in-process `surfpool-sdk` / `litesvm` by driving the `surfpool` CLI as a subprocess over JSON-RPC, add explicit managed Surfpool installation via `pina tools`, and upgrade the Pinocchio crate suite to `0.12.0` (`pinocchio 0.12.0`, `pinocchio-system 0.7.1`, `pinocchio-token 0.8.0`, `pinocchio-token-2022 0.5.1`, `pinocchio-associated-token-account 0.5.0`, `pinocchio-memo 0.5.0`, unified `solana-address 2.9.1`).

##### User impact

- **`pina_test`** no longer pulls `surfpool-sdk`, `surfpool-core`, or `litesvm` into Rust dependency graphs, unblocking `solana-address >= 2.9` and removing 10 transitive RUSTSEC advisories from `deny.toml`. Surfpool is resolved in order: `PINA_SURFPOOL`, Pina's managed per-user cache, then `PATH` (with a warning), and fails with CLI install instructions when absent everywhere.
- **`pina_cli`** adds `pina tools install [surfpool|--all]`, `pina tools status [--json]`, and `pina tools path surfpool` to explicitly download, SHA-256-verify, and install Surfpool `v1.7.0` into Pina's managed per-user cache (off `PATH`), and shares the 3-step Surfpool lookup across `pina dev`, `pina rehearse`, and `pina doctor`.
- **`pina`** re-exports `pinocchio 0.12.0` (`solana-account-view 3.0.0`, where `AccountView::owner()` returns `Address` by value; prefer `AccountView::owned_by(&owner)`). Token account and mint loaders backed by `pinocchio-token 0.8.0` and `pinocchio-token-2022 0.5.1` now consistently return `ProgramError::IncorrectProgramId` on wrong program owner.
- **Docs and skill references** document `pina tools install surfpool` and the Surfpool resolution order.

#### Identify the cluster behind a loopback deploy target

_Packages:_ 🔴 _pina_cli_, ⚪ _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #732](https://github.com/pina-rs/pina/pull/732) · _Related issues:_ [#504](https://github.com/pina-rs/pina/issues/504)

`pina deploy` used to treat every loopback target, `localnet` included, as local. A local target skips confirmation, `--allow-mainnet`, and the publication receipt. A loopback port can be an SSH tunnel or a proxy to a live cluster, so a deploy through a forwarded `127.0.0.1:8899` reached that cluster with none of those safeguards (SEC-13).

Before planning, Pina now asks a loopback endpoint for its genesis hash and version. A devnet, testnet, or mainnet-beta genesis hash gets that cluster's safeguards. Surfpool reports the genesis hash of the cluster it forks, but its `getVersion` answer names Surfpool and every transaction it accepts stays local, so it remains local. Any other genesis hash is a local validator. When the initial probe obtains an identity, the plan pins it: Pina asks again just before the deploy starts and stops if the genesis hash or Surfpool answer changed (an unidentified endpoint already requires confirmation and `--allow-mainnet`, without a stored identity to recheck), and publication verification requires the same genesis hash and Surfpool answer after the deploy.

##### User impact

Deploys to `solana-test-validator` or Surfpool work as before. Start the validator before you plan a deploy to it: an endpoint that does not answer is now treated as an unknown cluster, so the plan reports `requires_mainnet_acknowledgement: true` with a warning, and execution needs `--allow-mainnet`. A loopback port that forwards to devnet or testnet now asks for confirmation, and one that forwards to mainnet-beta also needs `--allow-mainnet`.

Add `DeployError::TargetChanged` for a loopback endpoint that answers differently at launch than at planning, and `DeploymentPlan::verify_target_unchanged` to check it. Rust callers that exhaustively match `DeployError` must handle the new variant.

The agent skill's CLI reference describes the new loopback rule.

### Features

#### Support compact instruction data end-to-end

_Packages:_ 🟠 _pina_, 🟠 _pina_cli_, 🟠 _pina_macros_, 🟠 _pina_cli_renderer_, 🟠 _pina_codama_renderer_, 🟠 _pina_codama_renderer_cli_, 🟢 _pina_cpi_renderer_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #773](https://github.com/pina-rs/pina/pull/773)

Add `#[instruction(..., compact)]` across the macro, runtime trait, ABI snapshot, IDL generator, and client/CLI renderers so variable-length instruction payloads (`String<N>`, `Vec<T, N>`) transmit only active bytes with strict exact-length wire validation:

- **`pina` & `pina_macros`**: Add `PinaCompactInstruction` and `#[instruction(..., compact)]` codegen (`HEADER_SIZE`, `MIN_SIZE`, `MAX_SIZE`, `TAIL_ALIGNMENT`, `<FIELD>_CAPACITY`, `projected_bytes`, `try_from_bytes`, `initialize`, `__initialize_zeroed`, `PinaValidate`), rejecting trailing unreferenced wire bytes.
- **`pina_abi`**: Permit `LayoutKind::Compact` on non-enveloped snapshot instruction contracts (`envelope: false`) while continuing to require fixed layouts on enveloped instruction migrations.
- **`pina_cli`**: Parse `#[instruction(..., compact)]`, lower single-tail and multi-tail compact layouts into Codama IDL nodes with capacity markers, record compact layout in migration scans, and harden JS/Dart generated codecs.
- **`pina_codama_renderer`, `pina_cli_renderer`, `@pina-rs/codama-renderer-cli`**: Generate compact `{Ix}InstructionWire`, `{Ix}InstructionPatch`, `{Ix}InstructionRef`, exact-length `from_bytes`, and patch-builder CLI commands.
- **Examples**: Add `examples/compact_instructions_program` with live Surfpool tests over Transaction v1.

- **Add zero-copy Instructions-sysvar inspection helpers (`with_instruction_at`, `with_preceding_instruction`, `get_instruction_program_id`, `get_preceding_instruction_program_id`) and single-syscall SHA-256 exclusion-hashing helpers (`hash_bytes_excluding`, `hash_instructions_sysvar_excluding`, `hash_instructions_sysvar_excluding_ix_data`, `hash_instructions_sysvar_excluding_current_ix_data`) to `pina::introspection` for companion precompile checks and transaction-wide post-quantum digest binding.** _Packages:_ 🟠 _pina_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #779](https://github.com/pina-rs/pina/pull/779)

#### Add stack-height guards, PDA deploy, and PQ lints

_Packages:_ 🟠 _pina_, 🟠 _pina_cli_, 🟠 _pina_lints_, 🟠 _pina_profile_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #768](https://github.com/pina-rs/pina/pull/768)

Prepare Pina's runtime introspection, profiler, deployment workflow, and static analysis for post-quantum smart accounts and larger cryptographic primitives:

- **`pina`**: Add `TRANSACTION_LEVEL_STACK_HEIGHT`, `get_stack_height()`, `is_top_level_instruction()`, `assert_top_level_instruction()`, and `assert_preceding_instruction_program_id()` to guard Instructions-sysvar authorization against CPI spoofing.
- **`pina_profile`**: Register `sol_keccak_p1600` (SIMD-0579) in `KNOWN_SYSCALLS` and add `known_syscall_base_cu()` modeling hash and Keccak-p1600 syscall base CU costs.
- **`pina_cli`**: Support bare base58 public key upgrade authorities (such as off-curve PDA multisigs) with `--buffer-only` staging (`solana program write-buffer` + `set-buffer-authority` handoff) and warn on mainnet/unknown targets when the upgrade authority is an on-curve Ed25519 key.
- **`pina_lints` & `pina_cli` catalog**: Add `require_stack_height_for_sysvar_auth`, `warn_large_zc_stack_copy`, and `warn_on_curve_signer_assumption` with UI tests and synchronized lint catalog/reference entries.

#### Add opt-in quantum primitives and PQ vault example

_Packages:_ 🟠 _pina_, 🟠 _pina_skill_, 🟢 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #771](https://github.com/pina-rs/pina/pull/771)

Add strictly opt-in post-quantum primitives behind feature flags with zero overhead for non-quantum builds, plus flagship examples and updated documentation:

- **`pina`**: Add opt-in `pina::quantum` module behind the `quantum` feature and verifier sub-features (`quantum-winternitz`, `quantum-xmss`, `quantum-falcon`, `quantum-mldsa`) covering domain-separated identity commitments (`SignatureScheme`, `hash_identity`, `assert_identity_commitment`, `domain_digest`), `> 10 KiB` staged account allocation/growth (`CreateStagedProgramAccount`, `GrowStagedProgramAccount`, `aligned_subslice`/`aligned_subslice_mut`, `assert_staged_ready`), stateful OTS/XMSS monotonic leaf & non-closable guards, and `keccak_p1600`/`keccak_f1600`.
- **`examples/quantum_vault_program`**: Showcase Winternitz OTS, stateful 256-leaf XMSS, and stateless FIPS 204 ML-DSA-44 with staged `> 20 KiB` prepared verifying keys over Transaction v1, with generated clients and live Surfpool tests.
- **`examples/privacy_pool_program`**: Add host-only (`prover` feature) hybrid X25519 + NIST FIPS 203 ML-KEM-768 note encryption with zero SBF binary impact.
- **`pina_skill` & `pina_cli` docs**: Document Transaction v1 defaults, compact instructions, opt-in `quantum` features, and PDA upgrade authority / `--buffer-only` deployment workflows.

#### Adopt SIMD-0449 direct pointers and Surfpool v1.8.0

_Packages:_ 🟠 _pina_, 🟠 _pina_cli_, 🟠 _pina_macros_, 🟠 _pina_test_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #759](https://github.com/pina-rs/pina/pull/759)

Switch Pina's default entrypoint macros (`nostd_entrypoint!`, `nostd_entrypoint_alloc!`, and `dispatch_entrypoint!`) to consume the SIMD-0321 `r2` instruction-data pointer and the SIMD-0449 trailing account-pointer table (`ptr9umikaeAS7ZBBp2fsfRhie16F1V2jCKA2y6gXNAK`), eliminating serialized account-record walking and stack account arrays across all examples and newly initialized projects, while providing legacy fallbacks (`nostd_entrypoint_legacy!`, `nostd_entrypoint_alloc_legacy!`, and `dispatch_entrypoint_legacy!`) for pre-SIMD-0449 runtimes.

- `nostd_entrypoint!` and `nostd_entrypoint_alloc!` slice `&mut [AccountView]` directly from the aligned pointer table after `program_id` (peeling the common 1–2 account `RuntimeAccount::padding` initialization when `account-resize` is enabled, and keeping the 2-argument `(process, max)` form accepted for source compatibility), freeing up to 2,040 bytes of SBF stack space compared with the legacy 255-slot array.
- `#[discriminator(entrypoint)]` generates `__dispatch_direct` backing `dispatch_entrypoint!`, with specialized `SLOTS == 0` / `SLOTS == 1` fast paths, hoisted `ResolvedDirectInput` for multi-route routers, fused inline resize + writability/monotonicity validation for `SLOTS <= 4` (or `!account-resize`), and `scan_direct_dup_flags` separating read-only duplicates from writable duplicates so omitted optional-account sentinels stay on the linear fast path while preserving exact writability-before-duplicate and account-count error precedence.
- Add `nostd_entrypoint_legacy!`, `nostd_entrypoint_alloc_legacy!`, and `dispatch_entrypoint_legacy!` preserving the pre-SIMD-0449 record-walking entrypoints for programs targeting runtimes where SIMD-0449 is inactive.
- Update Surfpool to `v1.8.0` across `devenv.lock`, `pina_test`, `pina_cli`, CI tool installation, and Surfpool test harnesses, automatically enabling `--feature ptr9umikaeAS7ZBBp2fsfRhie16F1V2jCKA2y6gXNAK` across Surfpool runs (`pina_test`, `pina dev`, `pina rehearse`, and JS/TS Surfpool suites) and configuring ephemeral `--tpu-quic-port 0` on Surfpool 1.8+ forks.
- Add unit, property, 3-way adversarial aliasing parity, Miri Tree Borrows, Kani bit-precise equivalence proofs, and Mollusk SBPF v3 integration tests covering all six default and legacy entrypoint macros.

#### Add SIMD-0512 SHA-512, Ed25519, and CLI V1 Support

_Packages:_ 🟠 _pina_, 🟠 _pina_cli_, 🟠 _pina_test_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #765](https://github.com/pina-rs/pina/pull/765)

- Add opt-in `sha512` (SIMD-0512 `sol_sha512`) and strict `ed25519` (`sol_sha512` + `sol_curve_multiscalar_mul`) modules to `pina` with zero extra SBF dependencies and zero heap allocation.
- Activate SIMD-0512 (`s512oDwgx8hjMnaQjXfqqrZroVj4HvC6TkN3iSSWXCh`) by default in `pina_test`, `pina dev`, and `pina rehearse`, and add Transaction V1 (SIMD-0385) decoding and RPC support to `pina rehearse` and `pina explain`.
- Add off-chain Ed25519 batch approval instructions (`ProposalApproveSigned` in `multisig_program` and `ApproveDisclosureSigned` in `privacy_pool_program`) exercised over Transaction V1 against Surfpool 1.8.0.

- **Add `pina spec` for Spec Cards and verifier skeletons.** Add `pina spec` (`markdown`, `kani`, `qedoverlay`, `cvlr`, `json`) to generate reviewable Spec Cards and verifier skeletons with exact PinaPod field offsets, PDA seeds, constraints, and write-lock hotspots while leaving economic invariants as explicit `TODO(human)` markers. _Packages:_ 🟠 _pina_cli_, ⚪ _pina_skill_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #756](https://github.com/pina-rs/pina/pull/756)
- **Add governance `BPFLoaderUpgradeable::Upgrade` proposal payload output (`upgrade_proposal`) to `pina deploy --buffer-only`, add `pina deploy --immutable` (`--final` authority revocation with publication verification), surface on-curve Ed25519 upgrade-authority and Ed25519-PoKoS seedless/MPC custody advisories in `pina verify` and `pina deploy`, and add post-build and `pina doctor` ELF inspection warning on unresolved dynamic `sol_*` syscall relocations under SBPF v3 (SIMD-0178).** _Packages:_ 🟠 _pina_cli_, 🟠 _pina_profile_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #781](https://github.com/pina-rs/pina/pull/781)
- **Lower `PodVec<u8, N, PFX>` / `Vec<u8, N>` fields to `sizePrefixTypeNode(bytesTypeNode)` so generated TypeScript and Dart clients emit native `ReadonlyUint8Array` / `Uint8List` codecs instead of per-element `Array<number>` / `List<int>` codecs, and support `@<path>`, `base64:`, `hex:`/`0x`, and base58 byte argument inputs across generated Rust, TypeScript, and Dart CLIs.** _Packages:_ 🟠 _pina_cli_, 🟠 _pina_cli_renderer_, 🟠 _pina_codama_renderer_, 🟠 _pina_cpi_renderer_, 🟠 _pina_codama_renderer_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #778](https://github.com/pina-rs/pina/pull/778)
- **Default generated Dart CLIs and clients to Transaction v1.** Upgrade generated Dart clients and CLIs to require `solana_kit_* >=0.11.2 <1.0.0`, default generated Dart CLI commands to SIMD-0385 Transaction v1 (4,096-byte wire envelope with inline `V1TransactionConfig` resource limits and explicit `base64` submission), add `--tx-version v1|v0|legacy` fallback, and emit `get<Program>V1TransactionConfig` helpers in Dart `compute_units.dart` modules. _Packages:_ 🟠 _pina_cli_, 🟠 _pina_codama_renderer_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #777](https://github.com/pina-rs/pina/pull/777)

#### Export logical PC traces for sBPF bytecode verifiers

_Packages:_ 🟠 _pina_cli_, 🟠 _pina_profile_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #755](https://github.com/pina-rs/pina/pull/755)

- Add `LogicalPcMap`, `logical_pcs`, and `format_pcs` to `pina_profile::trace` to convert raw Mollusk 8-byte slot PCs into logical instruction indices (collapsing two-slot `lddw` instructions) and emit `.pcs` trace files.
- Add `--export-pcs <DIR>` to `pina profile trace`, writing `<program>_<path>.pcs` files and a versioned `manifest.json` compatible with external sBPF v3 bytecode verifiers such as `qedsvm`.
- Add `scripts/verify-bytecode-proofs.ts`, Mollusk register-tracing tests for `transfer_sol_program`, and Spec Card documentation for verified Lean 4 sBPF v3 bytecode proofs on `transfer_sol_program::DirectTransfer` and `prop_amm_program::{Update, RotateAuthority}`.

#### Add native RPC verify check and shrink CLI binary

_Packages:_ 🟠 _pina_cli_, 🟢 _pina_codama_renderer_, 🟢 _pina_cpi_renderer_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #761](https://github.com/pina-rs/pina/pull/761)

- Route `pina verify check` natively over JSON-RPC without requiring an external `solana-verify` binary, supporting BPF Loader v2, Upgradeable BPF Loader v3 (`Program`/`ProgramData` and pre-deploy `--buffer` accounts), Loader v4, SBPF ELF64 inspection, and structured `--json` output (keeping `--solana-verify` as an explicit legacy escape hatch).
- Adopt Solana's canonical `mainnet` cluster name and `https://api.mainnet.solana.com` endpoint across `pina_cli` while continuing to accept `mainnet-beta` as a backwards-compatible alias.
- Shrink the `pina` CLI release binary by over 1.5 MiB (-7.2% unstripped / -6.3% stripped) by replacing heavy `comfy-table`, `termimad`, `http`, and `solana-pubkey` dependencies in the CLI/renderers with lightweight helpers and eliminating duplicate Codama `RootNode` serde monomorphizations.

- **Add `deny_closing_stateful_pq_account` and `warn_unversioned_ec_signature_verify` post-quantum security lints, extend `require_stack_height_for_sysvar_auth` to cover the new `pina::introspection` inspection and exclusion-hashing helpers, and add Security Lesson 13 (`security/13-quantum-key-exposure/`) covering stateful PQ leaf replay and off-curve authority readiness.** _Packages:_ 🟠 _pina_cli_, 🟠 _pina_lints_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #780](https://github.com/pina-rs/pina/pull/780)

#### Default clients, CLIs, and pina_test to Transaction v1

_Packages:_ 🟠 _pina_cli_, 🟠 _pina_cli_renderer_, 🟠 _pina_codama_renderer_, 🟠 _pina_test_, 🟠 _pina_codama_renderer_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #766](https://github.com/pina-rs/pina/pull/766)

Adopt SIMD-0385 Transaction v1 (4,096-byte packet envelope with inline transaction config headers) as the default across the client, CLI, and test ecosystem:

- **`pina_test`**: Default `ProgramTest` to `TransactionFormat::V1` (`V1TransactionBudget::default()`), adding `with_transaction_format`, `send_instructions_v1`, and `simulate_instructions` while keeping legacy fallback available.
- **`pina_cli`**: Validate SIMD-0385 Transaction v1 wire headers (`0x81`, 4,096 B cap, config mask, packed instruction headers) in `verification.rs` and emit `get<Program>V1TransactionConfig` plus Transaction v1 budget constants in generated TypeScript `computeUnits.ts`.
- **`pina_codama_renderer`**: Emit `DEFAULT_V1_COMPUTE_UNIT_LIMIT`, `DEFAULT_V1_LOADED_ACCOUNTS_DATA_SIZE_LIMIT`, `V1TransactionBudget`, and `v1_transaction_budget` in generated Rust client root modules.
- **`pina_cli_renderer`**: Default generated Rust CLIs to Transaction v1 (`--tx-version v1|legacy`) with a zero-extra-dependency v1 wire encoder and inline compute budget configuration.
- **`@pina-rs/codama-renderer-cli`**: Default generated TypeScript CLIs to Transaction v1 (`version: 1`, `setTransactionMessageConfig`, `--tx-version v1|v0`, `@solana/kit ^8.6.0`).

#### Add native hermetic SBF verified builder

_Packages:_ 🟠 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #763](https://github.com/pina-rs/pina/pull/763)

`pina build --verify` now uses Pina's native two-phase air-gapped container builder by default (with `--network=none`, `--read-only`, `--cap-drop=ALL`, `--security-opt=no-new-privileges`, content-addressed host `cargo vendor --locked` caching, and SHA-256-pinned `anza-xyz/platform-tools` releases up to `v1.58` / Rust `1.95.0` / Agave `4.4.2`), emitting in-toto v1 / v2 verified build records with Pina-free reproduction steps (`requiresPina: false`). Legacy `solana-verify 0.5.2` remains available via `--solana-verify`.

Added `pina verify toolchains` to inspect the built-in or Day-0 `--catalog` SBF toolchain catalog, and `[verify]` configuration support in `pina.toml`.

- **Add native on-chain verification anchoring and HTTP client.** Make native Rust on-chain verification anchoring and direct HTTP remote verification the default for `pina verify record` (writing compact zlib-compressed `pina-verify` witnesses to Solana's Program Metadata Program with separate `--payer`, `--priority-fee`, `--non-canonical`, Squads `--export`, and `--compat otter-verify` support), `pina verify submit`, and `pina verify status`. Operators can still opt into the legacy external `solana-verify` 0.5.2 workflow with `--solana-verify <COMMAND>`. _Packages:_ 🟠 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #764](https://github.com/pina-rs/pina/pull/764)
- **Add multidimensional `pina verify program` engine.** Add `pina verify program` to independently evaluate bytecode, upgrade authority, on-chain and external provenance, decoupled toolchain pins, static build-time attack surface, and hermetic reproducibility. Emits strict `SemVer` `verdict.v1` JSON with Pina-free reproduction steps and optional Ed25519 DSSE-signed SLSA v1.0 Verification Summary Attestations (`--emit-vsa` / `--sign-vsa`). _Packages:_ 🟠 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #772](https://github.com/pina-rs/pina/pull/772)
- **Add versioned verification schemas and build-time audit.** Add `pina verify schema` with embedded Draft 2020-12 JSON Schemas and strict `SemVer` fail-closed major compatibility for `verdict` (`1.0.0`), `build-record` (`2.0.0`), `toolchain-catalog` (`1.0.0`), and `build-audit` (`1.0.0`). Add `pina verify audit-build` to statically inventory `build.rs` scripts (with SHA-256 digests), `proc-macro` crates, non-registry dependencies, and workspace `[patch]` overrides without executing any build code. _Packages:_ 🟠 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #762](https://github.com/pina-rs/pina/pull/762)

### Fixes

- **Silence `unused_variables` in `pina::quantum::verify_by_scheme` when `--no-default-features --features quantum` is built without verifier sub-features, add `examples/falcon_vault_program` showcasing single-allocation Falcon-512 prepared keys, `hash_instructions_sysvar_excluding_current_ix_data`, and proof-scheme agility over Transaction v1, add off-curve PDA-signer and `ProtectedAccount` self-CPI coverage in `examples/multisig_program`'s Surfpool suite, and refresh `packages/pina__skill` and `crates/pina_cli/skill` for all post-quantum CLI, codegen, introspection, and lint features.** _Packages:_ 🟢 _pina_, 🟢 _pina_cli_, 🟢 _pina_skill_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #782](https://github.com/pina-rs/pina/pull/782)
- **Escape Keccak-p[1600] and Keccak-f[1600] brackets in rustdoc.** Wrap `Keccak-p[1600]` and `Keccak-f[1600]` notation in backticks in `pina::quantum` doc comments so `cargo doc` with `-D warnings` succeeds without unresolved intra-doc link errors. _Packages:_ 🟢 _pina_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #776](https://github.com/pina-rs/pina/pull/776)

#### Optimize SBF codegen and refresh framework benchmarks

_Packages:_ 🟢 _pina_, 🟢 _pina_macros_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #750](https://github.com/pina-rs/pina/pull/750)

- Optimize `pina` and `pina_macros` SBF codegen across all program sizes without weakening default security checks:
  - Return `u64` SVM status codes directly from `#[discriminator(entrypoint)]` routers (`DispatchReturn`, `__result_to_u64`, `__error_to_u64`, `program_error_to_u64_outlined`, and `parse_exact_accounts_shared`) with inline constant-folded error codes for `<= 4`-route programs and a single cold shared converter for larger routers.
  - Peel slot 0 in `walk_accounts`, eliminate redundant register copies in `deserialize_input`, coalesce `[Immutable+, Mutable]` cursor length checks via `AccountsCursor::__require_len`, and add inlined PDA account loaders (`__load_account_inlined`, `__load_account_mut_inlined`) so LLVM folds redundant checks after prechecked dispatch routes without regressing large non-PDA handlers.
  - Skip the redundant pre-CPI `sol_sha256` syscall during `create_program_account` when the SVM runtime enforces off-curve PDA derivation (`!account.is_signer()` and no extra signers) while falling back to pre-CPI `is_derived_address` whenever `account.is_signer()` is true so attacker-signed keypairs are rejected with `ProgramError::InvalidSeeds` and pre-signed test fixtures remain compatible.
  - Tighten `invoke_system_cpi` to a register-only 5-argument ABI, share SIMD-0312 (`CreateAccountAllowPrefund`) CPI setup across multi-PDA creation sites, inline builtin `ProgramError` encoding, and specialize compact SBF PDA prefix verification (`pda_sbf`) for 2- and 3-seed PDA shapes.
- Expand the framework comparison benchmark suite to 4 program sizes (`hello`, `counter`, `vault`, `treasury`) across 5 frameworks (Pina, Pinocchio `0.12.0`, Quasar `5d6adbb`, Anchor v2 `2.0.0-rc.4`, Anchor v1 `1.2.2`) and refresh the published comparison tables and size documentation.

#### Upgrade pinapod to 0.4.11

_Packages:_ 🟢 _pina_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #742](https://github.com/pina-rs/pina/pull/742)

Bump the workspace `pinapod` dependency from 0.4.10 to 0.4.11 and refresh the root, `pina_fuzz`, `pina_fuzz/fuzz`, and framework-comparison lock files.

`validate_storage_len` now derives the compact tail length with wrapping arithmetic and rejects a layout whose `MAX_SIZE` is below its `MIN_SIZE` instead of subtracting past zero, so an adversarial or buggy layout reports `InvalidLength` rather than wrapping. The derive emits a single-pass `validate_with_len` (and a matching `preflight_lens` for patches) that returns the encoded length it validated, replacing the second header decode that `current_encoded_len` performed. The generated internal helper traits are named `__PinaPodRefInternal` and `__PinaPodPatchInternal`, so a schema field called `preflight_lens` or `validate_with_len` can no longer collide with them, and the unchecked writer constructor became `new_unchecked_with_len` so a writer cannot re-derive a length it was already given.

The hot validation, commit, and accessor methods are now `#[inline]`/`#[inline(always)]`, and commit copies staged edits with `copy_nonoverlapping` and zeroes only the retired tail. No wire format, feature set, or public Pina API changes: the only source-visible difference is the refreshed `tests/expand/pda.expanded.rs`, which shows the new generated shape. Generated validation does one pass instead of two, so CI's compute-unit benchmarks measure the actual cost of the release rather than reporting a stale baseline.

#### Emit SBPF v3 programs explicitly

_Packages:_ ⚪ _pina_, ⚪ _pina_profile_, 🟢 _pina_cli_, ⚪ _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #751](https://github.com/pina-rs/pina/pull/751)

`pina build`, the example aliases, and the CI build scripts pass `--arch v3` to `cargo-build-sbf`. Drivers older than 4.4 otherwise default to SBPF v0, which SIMD-0500 rejects for new deploys and upgrades. `pina doctor` requires cargo-build-sbf 4.4 or newer, warns when an older driver still accepts `--arch v3`, and fails when it does not. Profiling looks for the unstripped linker output under `sbpfv3-solana-solana`, which is the target directory `--arch v3` uses.

`pina build --verify` and `pina verify` pin `solana-verify` 0.5.2 and pass `--cargo-build-sbf-args=--arch v3`. 0.5.2 is the first release whose Docker image map includes Solana 4.3.0. The workspace pin is `[workspace.metadata.cli] solana = "4.3.0"` on the Git root Solana Verify mounts. New scaffolds record the same version under `[package.metadata.cli]` and do not add a `[workspace]` table; that package table does not select the image.

#### Unify transfer math with Kani proofs and add Spec Cards

_Packages:_ 🟢 _pina_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #753](https://github.com/pina-rs/pina/pull/753)

Route `LamportTransfer::send_owned` (`send_lamports_after_owner_check`) directly through `checked_send_balances` so the Kani-proved balance arithmetic is the exact code compiled on-chain instead of a test/kani-only duplicate.

Add structured Spec Cards under `docs/src/specs/` for core framework invariants and the `counter_program`, `transfer_sol_program`, and `escrow_program` examples, update ADR 0006 to codify Kani, fuzzing, mutation testing, Spec Cards, and bytecode verification layers, and expand `test:kani:quick` (with `token` and `validation` features enabled) to prove if-and-only-if predicates for every `AccountInfoValidation` guard, full `send_owned` / `close_with_recipient` / `close_account_zeroed` conservation and zeroing, `token::verified` reconciliation, PDA seed limits, and declarative `#[pina(validate(...))]` rules.

- **Preserve event discriminator guard boundaries.** Rewrite each generated event discriminator guard independently so that an incomplete guard cannot consume the next guard. Preserve guard offsets and already encoded discriminators. _Packages:_ 🟢 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #748](https://github.com/pina-rs/pina/pull/748)
- **Fix SBF builder Rust base image and cache symlink.** Bump the SBF builder stage-1 Rust image to `rust:1.100-slim-bookworm` so `cargo-build-sbf v4.5.0` compiles cleanly, symlink `/opt/solana/platform-tools` into `$HOME/.cache/solana` for `cargo-build-sbf <= 4.4.0` offline compatibility, and add `Cargo.lock` plus host UID mapping to the `sbf-builder` determinism workflow. _Packages:_ 🟢 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #774](https://github.com/pina-rs/pina/pull/774)
- **Fix JS program plugin brace offset and mutant coverage.** Fix an off-by-one slice offset in `patch_js_program_plugin` that swallowed the character immediately following `instructions: {`, and add focused unit tests covering single- and double-quoted generated imports, retained instructions, empty instruction maps, and repeat-call idempotency. _Packages:_ 🟢 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #735](https://github.com/pina-rs/pina/pull/735)

#### Harden CLI containment, verification, and mutation coverage

_Packages:_ 🟢 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #733](https://github.com/pina-rs/pina/pull/733)

Fix containment escapes in `pina_cli` where repository-controlled Cargo configurations in enclosing Git superprojects/submodules, enclosing Cargo workspaces (including under `git init ~`), unpacked non-Git archives, in-tree `include` directives on the fast discovery path, and symlinked or aliased in-tree `CARGO_HOME` directories could redirect build outputs outside the repository. Match Cargo's `config`-before-`config.toml` precedence for out-of-tree operator configs, fix a wire-offset bug in `validate_transaction_wire` that skipped advancing past instruction `program_id_index`, share regular-file/reparse-point validation across CLI modules via `path_security::is_plain_file`, replace `verification::read_bounded`'s manual read loop with `Read::take` + `io::copy`, add focused behavioral tests covering all remaining nightly mutation survivors across `migrations`, `path_security`, `profile_trace`, `project`, `verification`, and `workflow`, and make `mutants-pr` fail when PR diffs introduce surviving mutants or timeouts.

- **Refine `pina spec` sizing, PDA checks, and Unix stdout paths.** Preserve raw non-UTF-8 Unix `--output` path bytes on stdout in `pina spec`, resolve `PinaPod` enum sizes recursively inside fixed-size containers such as `[Status; 4]`, treat compact account dynamic tails as variable-size rather than full capacity, and require `is_pda` before asserting enforced PDA seed checks. _Packages:_ 🟢 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #757](https://github.com/pina-rs/pina/pull/757)
- **Keep the Surfnet supervisor out of Surfpool's log.** Send the supervisor's own output to `/dev/null` once Surfpool owns the log and reap the lifeline watcher, so a shell `Killed:` job notice can no longer be appended to an early-exit diagnostic. _Packages:_ 🟢 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #744](https://github.com/pina-rs/pina/pull/744)
- **Update verified-build docs, agent skill, and CI tooling.** Update the bundled CLI templates, `pina_skill` agent reference, mdBook CLI guides, and open `pina-verify/v1` specification for Pina's native air-gapped verified builds, Program Metadata Program anchoring, multidimensional trust verdicts, and canonical `mainnet` naming, alongside the GHCR SBF builder workflow and reusable `verify-program` GitHub Action. _Packages:_ 🟢 _pina_cli_, 🟢 _pina_skill_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #770](https://github.com/pina-rs/pina/pull/770)
- **Clamp SBF instruction ranges.** The profiler clamps each byte range to the available `.text` section before counting complete SBF instructions, even when the requested end offset overflows. _Packages:_ 🟢 _pina_profile_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #737](https://github.com/pina-rs/pina/pull/737) · _Related issues:_ [#641](https://github.com/pina-rs/pina/issues/641)

### Notes

#### Add entrypoint Kani proofs and stateful property tests

_Packages:_ ⚪ _pina_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #754](https://github.com/pina-rs/pina/pull/754)

Add LEMMA-style `entrypoint_checks` Kani harnesses in `crates/pina/src/verification/entrypoint.rs` proving end-to-end instruction dispatch, account validation, checked state updates, lamport conservation, and zeroed close across symbolic inputs.

Add stateful property-based tests in `crates/pina/tests/prop_stateful.rs` covering multi-step lamport transfer/close sequences, `token::verified` reconciliation, and declarative validation lifecycles. Verification-only; no runtime behavior or version bump.

- **Pin the 64-slot clamp in opt-mut aliasing tests.** Add adversarial regression tests and host benchmark coverage pinning the 64-slot clamp in `validate_opt_mut_aliasing_64` against `wrapping_shl` wrap-around on slices with 65 or more accounts. Test-only; no version bump. _Packages:_ ⚪ _pina_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #731](https://github.com/pina-rs/pina/pull/731)

#### Exercise generated TypeScript migration checks

_Packages:_ ⚪ _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #748](https://github.com/pina-rs/pina/pull/748)

Run the generated account migration predicates against supported discriminator and version widths, including sliced byte arrays, truncated headers, and versions with high bytes set.

- **Cover generated JavaScript event decoder selection.** Verify that generated event decoders use the encoder width from their matching IDL event and that the pass skips other files. _Packages:_ ⚪ _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #748](https://github.com/pina-rs/pina/pull/748)

#### Exercise generated TypeScript client contracts

_Packages:_ ⚪ _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #736](https://github.com/pina-rs/pina/pull/736) · _Related issues:_ [#641](https://github.com/pina-rs/pina/issues/641)

Check the reserved migration instruction's account types, roles, and optional slots, and verify event parsing at the boundary between a multibyte discriminator and the version field.

- **Verify Dart fixed-layout sizing.** Cover fixed collection strides, enum links, and the cases where a Dart client must omit a fixed validation layout. _Packages:_ ⚪ _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #738](https://github.com/pina-rs/pina/pull/738)
- **Cover capacity marker cleanup in TypeScript clients.** Verify that the generated client removes capacity marker modules and re-exports, preserves public exports and unrelated files, and keeps an empty barrel importable. _Packages:_ ⚪ _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #741](https://github.com/pina-rs/pina/pull/741) · _Related issues:_ [#641](https://github.com/pina-rs/pina/issues/641)
- **Cover generated JavaScript codec source selection.** Test source selection for generated account, instruction, type, and event modules, including directory and TypeScript extension boundaries. _Packages:_ ⚪ _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #736](https://github.com/pina-rs/pina/pull/736) · _Related issues:_ [#641](https://github.com/pina-rs/pina/issues/641)
- **Keep comparison and caller-chain traversal finite.** The comparison parser consumes tokens from its input iterator, and the profiler records each new caller link’s index before insertion. Mutation tests can exercise both paths without stalling on a token or following a link back to itself. _Packages:_ ⚪ _pina_macros_, ⚪ _pina_profile_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #749](https://github.com/pina-rs/pina/pull/749)

## [0.25.1](https://github.com/pina-rs/pina/releases/tag/v0.25.1) (2026-11-27)

Grouped release for `core`.

### Fixes

#### Inline route parsing, validation, and opt-mut aliasing

_Packages:_ 🟢 _pina_, 🟢 _pina_macros_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #730](https://github.com/pina-rs/pina/pull/730)

Fixes binary-size and compute-unit regressions introduced in `0.25.0` for programs that share `#[derive(Accounts)]` structs across multiple `dispatch_entrypoint!` variants, use `Option<&mut AccountView>` fields, validate program accounts with `#[pina(validate(program = ...))]`, or use `dispatch_entrypoint!` with shared account walks:

- Always inline derived account parsing along `dispatch_entrypoint!` routes (`__parse_accounts_inlined`) so `AccountsCursor::from_verified` (`check_duplicates = false`) and exact route lengths constant-fold even when one `#[derive(Accounts)]` struct is shared by multiple variants, while leaving `TryFromAccountInfos::try_from_account_infos` (`nostd_entrypoint!`) codegen unchanged.
- Always inline generated `PinaValidate::validate` implementations for `#[derive(Accounts)]` structs and factor program-account checks through `program_matches` behind `validate_program` so repeated program checks can be outlined cleanly without pushing `validate` out of line.
- Add `validate_opt_mut_aliasing_64` for mutable-only layouts (indices `< 64`, no `#[pina(unique)]`, no trailing mutable `#[pina(remaining)]`) with `Option<&mut AccountView>` slots, skip inline 3/4-way and compact unique-<=4 alias unrolling inside already-cold `dispatch_entrypoint!` duplicate branches (`COLD_ROUTE`), and use `wrapping_add(1)` for slice-bounded loop indices across aliasing validators to eliminate `overflow-checks = true` panic metadata.
- Parameterize `entry::walk_accounts` over its return encoding so `walk_accounts_shared` returns a bare `u8` status register without packing/unpacking `Result<u8, ProgramError>` while inlined (`SHARED = false`) walks still return `Result` directly.

##### User impact

Deployed SBF binaries are smaller and instructions consume fewer compute units across `dispatch_entrypoint!`, optional-mutable, and validated-accounts programs. All account, signer, owner, writable, PDA, program-ID, and duplicate-account checks — including writability-before-duplicate error precedence and `program_id` optional-sentinel semantics — are unchanged.

#### Optimize SBF/host, CLI discovery, and docs delivery

_Packages:_ 🟢 _pina_, 🟢 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #725](https://github.com/pina-rs/pina/pull/725)

- Add a dedicated `sbf_derive_ata` kernel in `pina` that coalesces `[bump || ATA_PROGRAM_ID]` into a single 33-byte stack slice for Agave's `sol_sha256` metering (`-108 CU` on legacy ATA, `-75 CU` on Token-2022 ATA), keep `bump` as `u64` in `sbf_derive_pda` (`-16 B` / `-2 CU`), inline legacy `AsTokenAccount` loaders (`-8` to `-10 CU`), avoid stack buffers on empty Token-2022 extension allow-lists, and precompute upgradeable loader `PROGRAM_DATA` PDAs at compile time in `multisig_program` and `privacy_pool_program` (`-4,880 B` total across 8 of 28 SBF ELFs, 0 regressions).
- Accelerate host PDA derivation with `Fe51::square`, branchless tiered `jacobi_is_non_negative_mod_p`, and zero-allocation SHA-256 prefix state cloning (`2.76x–3.07x` faster across all 11 host PDA benchmarks), and add compile-time inline pair checks in `run_static_alias_check` for compact `<= 4`-account layouts with `#[pina(unique)]` (`6.5x–9.1x` faster).
- Speed up `pina_cli` by eliminating the `cargo metadata` subprocess via direct manifest/workspace discovery, removing `rayon` thread-pool startup, keeping `RootNode` in memory across IDL/client rendering, avoiding unchanged atomic IDL rewrites, fast-pathing `--version`/`-V`/`docs`, and parsing workspace dependency keys with `IgnoredAny` (`17.9x` faster `pina generate`, `3.73x` faster `pina docs`, `-5 MB` release binary).
- Optimize `pina.rs` landing page and mdBook documentation builds with subsetted WOFF2 fonts, SVG logo replacement, build-time syntax highlighting, single hashed CSS/JS bundles, static SSR chrome, and compact on-demand search (`-69.5%` to `-77.5%` wire bytes).

- **Accept operator-configured external Cargo target directories.** Pina now accepts an external `build.target-dir` configured in an operator Cargo config outside the repository (such as a parent worktree `.cargo/config.toml` or `$CARGO_HOME/config.toml`) and normalizes any `..` segments Cargo leaves in `target_directory`, while repository-local Cargo configuration inside the worktree or workspace still cannot redirect builds outside the tree. _Packages:_ 🟢 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #728](https://github.com/pina-rs/pina/pull/728)

## [0.25.0](https://github.com/pina-rs/pina/releases/tag/v0.25.0) (2026-11-24)

Grouped release for `core`.

### Breaking Changes

#### Add additive rust-kit Solana Kit client generation

_Packages:_ 🔴 _pina_cli_, ⚪ _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #704](https://github.com/pina-rs/pina/pull/704)

Opt-in `--client rust-kit` / `[clients.rust_kit]` generates off-chain Rust clients via `codama-renderers-rust-solana-kit@0.2.1` under `src/generated/`, scaffolding `solana_kit_core` 0.2.1 from crates.io. Defaults stay rust + typescript; rust and cli-rust are unchanged; no cli-rust-kit.

Adding `ClientLanguage::RustKit` is a public enum extension (exhaustiveness), so this is a major bump for `pina_cli` even though the CLI surface is additive.

##### User impact

You can add `rust-kit` to `clients.languages` or pass `--client rust-kit` to generate a Solana Kit Rust client beside the existing PinaPod `rust` client. `pina init` defaults are unchanged. Fresh scaffolds pin `solana_kit_core = "0.2.1"` from crates.io and put generated modules under `src/generated/`. The scaffold writes `Cargo.toml` and `src/lib.rs` only when each is missing, so regenerating in the default modes keeps a crate root you have edited; `--mode overwrite` still replaces every tracked file, including a scaffolded `src/lib.rs`. Generation stages under the resolved temporary directory, so it also works where `TMPDIR` passes through a symbolic link, as it does by default on macOS.

The agent skill's CLI and project-setup references document rust-kit as opt-in Solana Kit Rust client generation.

### Features

#### symmetric aliasing, const PDAs, and readonly lint

_Packages:_ 🟠 _pina_, 🟠 _pina_cli_, 🟠 _pina_lints_, 🟠 _pina_macros_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #719](https://github.com/pina-rs/pina/pull/719) · _Related issues:_ [#722](https://github.com/pina-rs/pina/issues/722)

- Enforce symmetric mutable account aliasing checks (`PinaProgramError::DuplicateMutableAccount`) across all mutable account slots, allow `readonly + mut` combinations under Pinocchio runtime borrow guards, support opt-in `#[pina(unique)]` to forbid aliasing against any other present account slot (readonly, mutable, or remaining), and preserve Anchor v2 sentinel immunity for omitted optional accounts (`address == program_id`).
- Add inline pairwise aliasing fast paths (2/3/4-mut) and compact zero-`.rodata` bitmask validation in `#[derive(Accounts)]`, eliminating unnecessary runtime overhead and binary bloat.
- Add `#[pina(unique)]` to `Multisig::vault_transaction_execute` in `examples/multisig_program` to reject proposal-account reuse.
- Add compile-time PDA derivation (`try_find_program_address_const`, `find_program_address_const`, and generated `try_find_pda_const` / `find_pda_const` for constant-seed PDAs) and optimize SBF PDA verification via direct `MaybeUninit` syscalls (`-74%` CU on legacy ATA verification, `-64.5%` total CU on `staking_rewards_program`, `-41.6%` on `vesting_program`).
- Add `invoke_signed_with_rent*` builders, opt-in `const-rent` helpers (`default_rent`, `minimum_balance_const`), zero-double-zeroing creation via `pinapod`'s `initialize_zeroed`, and single-pass directional `UpdateResizableAccount` realloc with post-grow divergence guards (`-28.8%` to `-68.4%` CU and `-1,304 B` on `account_realloc_program`, `-1,896 B` on `compact_accounts_program`).
- Track writable vs readonly loader duplicates with 2-bit flags in `entry::walk_accounts`, factor cold failure logging and branch hints in account validators, and shrink ELF sizes across 23 of 28 example programs (up to `-6,496 B` on `multisig_program`) with zero instruction-CU or size regressions.
- Add the `Deny`-level `deny_readonly_account_copy_escalation` compile-time security lint in `pina_lints` and register it in `pina_cli` and the lint reference docs to block mutable borrow escalation on `AccountView` values copied from shared references.

### Fixes

- **Accept a Cargo target directory that is a symbolic link.** Cargo's own `target_directory` is commonly a symbolic link, as mr boxington, CI caches, and tmpfs layouts arrange. Pina now accepts the path Cargo reports, including links along it, while paths `pina.toml` configures still may not traverse symbolic links. _Packages:_ 🟢 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #705](https://github.com/pina-rs/pina/pull/705)

## [0.24.0](https://github.com/pina-rs/pina/releases/tag/v0.24.0) (2026-11-05)

Grouped release for `core`.

### Breaking Changes

#### Remove the deprecated pre-release compatibility surface

_Packages:_ 🔴 _pina_, 🔴 _pina_cli_, 🔴 _pina_macros_, ⚪ _pina_lints_, ⚪ _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #645](https://github.com/pina-rs/pina/pull/645)

- **`pina`** drops `find_program_address` (use `try_find_program_address`), `introspection::assert_no_cpi` (use `assert_current_instruction_program_id`), and the `AllocateAccountWithBump` alias (use `AllocateAccountWithNonCanonicalBump`).
- **`pina_macros`** no longer generates the deprecated `with_pda` alias for the compact stored-bump PDA loader (use `with_stored_bump_pda`) and no longer parses the `min`/`max`/`min_len`/`max_len`/`exact_len` validation spellings or warns about them. Write every bound as a comparison, as in `value >= 1` or `len == 4`.
- **`pina_cli`** no longer discovers the uppercase `Pina.toml` spelling, accepts the squashed client spellings (`clirust`, `clits`, `clidart`), the kebab override tables (`[clients.cli-rust]`; write `[clients.cli_rust]`), or the `assume-removed` alias in `[migrations.answers]`. The `[migrations].version_type` and `[migrations].auto` keys are unknown fields like any other misspelling; record those settings with `pina migrations create --version-type` and `--auto`.
- The book drops the release-upgrade migration guides and every deprecated-spelling mention; the on-chain migration feature docs (`migrations/flow.md`, `migrations/abi-versioning.md`, `cli/migrations.md`) stay.

#### Validate Stored Bumps at Runtime

_Packages:_ 🔴 _pina_, 🔴 _pina_macros_, 🟢 _pina_cli_, 🟢 _pina_lints_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #683](https://github.com/pina-rs/pina/pull/683)

The generated `assert_stored_bump` helper now validates the account owner and type and compares its supplied bump with the declared stored field before checking the PDA address. Transformed or fallback instruction bumps can no longer bypass that comparison through the lint's expression identities. The lint no longer claims to prove bump provenance.

Release mutable account-data borrows before calling `assert_stored_bump`: it now returns `ProgramError::AccountBorrowFailed` while such a borrow is held. The helper still accepts a matching stored noncanonical bump; use canonical creation or a checked PDA loader when namespace uniqueness is required.

Generated bump validation also preserves seed arguments named `bump` instead of shadowing them with the stored field.

#### Move the host test stack to Surfpool 1.7 and Agave 4.3

_Packages:_ 🔴 _pina_, 🔴 _pina_test_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #688](https://github.com/pina-rs/pina/pull/688) · _Closed issues:_ [#621](https://github.com/pina-rs/pina/issues/621) · _Related issues:_ [#619](https://github.com/pina-rs/pina/issues/619), [#654](https://github.com/pina-rs/pina/issues/654), [#669](https://github.com/pina-rs/pina/issues/669)

`pina_test` anchors every host-side Solana dependency, so the Surfpool train decides the Agave train the whole workspace resolves against. Surfpool 1.7 ships `litesvm` 0.18 on Agave 4.3, and the workspace moves with it:

- `surfpool-sdk` `~1.6` → `~1.7`
- `solana-client`, `solana-rpc-client`, and `solana-runtime` `~4.2` → `~4.3`
- `mollusk-svm` 0.15.1 → 0.16.4, the Mollusk release built on Agave 4.3
- every other tilde anchor moves to the minor the train resolves: `solana-account` `~4.7`, `solana-address` `~2.7`, `solana-clock` `~3.2`, `solana-epoch-rewards` `~3.2`, `solana-epoch-schedule` `~3.3`, `solana-fee-calculator` `~3.3`, `solana-hash` `~4.6`, `solana-instruction` `~3.5`, `solana-last-restart-slot` `~3.2`, `solana-message` `~4.6`, `solana-pubkey` `~4.3`, `solana-rent` `~4.4`, `solana-reward-info` `~7.0`, `solana-short-vec` `~3.3`, `solana-signature` `~3.5`, `solana-slot-history` `~3.2`, `solana-stake-history` `~1.1`, `solana-transaction` `~4.3`, and `solana-transaction-error` `~3.4`

The resolver proves out a single Agave 4.3.2 island. The multi-version crates that remain are the program-side ones `pinocchio` and the examples depend on, which were already split.

Surfpool 1.7 cannot resolve beside `pinapod` 0.4.7. `surfpool-core` 1.7 pulls `phoenix-rise-math`, which pins `fixed =1.29.0`, while `pinapod` pinned `=1.30.0`, and Agave 4.3 requires `solana-address` 2.7 or newer while `pinapod` capped it at `<2.7`. Neither bound reflected a real incompatibility. `pinapod` 0.4.8 widens them to `^1.29.0` and `>=2.2, <3.0`, and `pinapod` 0.4.9 implements `FromZc` for `PodBool`, which the 0.4.8 companion surface requires of a schema that declares the pod directly. This change moves the workspace pin to 0.4.9, so downstream projects resolve through published releases rather than a repository patch.

`pinapod` 0.4.9's derive also adds the companion value surface that shipped with it: every generated `*Zc` view now implements `PartialEq`, `Eq`, `Hash`, and `Debug` over active content, and `to_native()` / `FromZc` materialize a fully owned value from it. `pina_root`'s expansion snapshots record the added impls, and the two shadowing UI fixtures now pin the new `FromZc` rejection alongside the existing type mismatch. A schema field using a hand-written `ZcField` mapping must now implement the value vocabulary too — `PartialEq`, `Eq`, `Hash`, and `Debug` for the companion traits, and `FromZc` for materialization — and a directly declared `PodBool` needs the `FromZc` impl that 0.4.9 adds. Built-in and derived mappings already qualify. The wire format, validation order, and instruction paths are unchanged.

The devenv `ifiokjr-nixpkgs` pin moves to the revision that packages the Surfpool 1.7.0 CLI, so the installed `surfpool` and the SDK agree; the same revision keeps `agave` at 4.2, which the SBF build toolchain uses independently. `@solana/surfpool` moves to `^1.7.0` for the Codama end-to-end suite.

The upgrade removes thirteen advisory exceptions from `deny.toml`. Surfpool 1.7 resolves `reqwest` 0.12 and `rustls` 0.23, so the `reqwest` 0.11 → `rustls` 0.21 → `rustls-webpki` 0.101 chain, its `webpki-roots` 0.25 roots, `rustls-pemfile`, the `hyper` 0.14 `h2` advisory, `atty`, `instant`, `memmap2` 0.5, `proc-macro-error2`, and the mismatched `rand` advisory all disappear from the graph (#621). `unused-ignored-advisory = "deny"` now fails the gate when an exception stops matching, so the list cannot drift again. The remaining exceptions are the ones the train still carries: `unsafe-libyaml` through Surfpool's deprecated `serde_yaml` (#619), the `crypto-bigint` timing advisory (#654), and the guarded `zstd` advisories (#669).

`OfflineSurfnet::start` drops its `BlockProductionMode::Clock` override. Surfpool 1.6.0 never confirmed transactions on the SDK's default transaction-triggered block production; 1.7.0 restores it ([surfpool#814](https://github.com/solana-foundation/surfpool/issues/814)), so embedded tests run on the default again and see only the slots their own transactions produce instead of a block every clock tick.

Surfpool 1.7 also applies mainnet rent rates, which charge 5,080 lamports per grown byte against the 6,960 that `Rent::default()` computes. A `HistoricalAccount` funded at the host default therefore held a surplus the runtime never charged, which silently hid the migration budget check: both accounts migrated for free and the shared-budget test passed a transaction it expected to reject. `HistoricalAccount::new` still records the default-rate estimate, but installation now resolves the rent-exempt minimum through the running instance unless `with_lamports` supplied an explicit balance. The migrations example's cap moves from 24,000 to 18,000 lamports: the mainnet-rate `ManualState` ladder needs 15,240, and one step across two `State` slots costs 20,320, so the example keeps both the funded ladder and the shared-budget rejection that the surfpool suite asserts. A runtime on Agave's older rent schedule needs a larger cap, and the example documents that.

#### Carry program docs into generated CLI help

_Packages:_ 🔴 _pina_cli_, 🟠 _pina_cli_renderer_, 🟠 _pina_cpi_renderer_, 🟠 _pina_codama_renderer_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #612](https://github.com/pina-rs/pina/pull/612)

The IDL's program node now carries documentation from the program crate itself: the crate root's module docs (`//!`) come first, followed by the doc comment on the entrypoint surface — the hand-written `process_instruction` function when it has one, else the `#[discriminator(entrypoint)]` enum that generates it. A hand-written dispatch is authoritative, so its docs win over the enum's when both surfaces are annotated.

Every generated CLI renders those lines as its main description. The Rust clap CLI emits them as the `Cli` doc comment, so the first paragraph shows as `about` and the full text as the long help behind `--help`; the TypeScript CLI passes them to commander's `.description()` and keeps the first line in `package.json`; the Dart CLI passes them to the `CommandRunner` description. A program without either doc source keeps the previous `Command-line interface for <program>` fallback.

Per-instruction subcommands, argument flags, and account flags were already doc-derived from the IDL; this closes the one gap at the program level. The committed IDL and client fixtures are regenerated with the new program `docs`, and `pina_bpf_program` (which documents neither surface) regenerates unchanged. The generated CPI crates also pick the docs up on their program-ID constants, which that renderer already supported; those constants now carry an `#[allow(rustdoc::broken_intra_doc_links)]`, because the copied docs' intra-doc links resolve in the program crate but not in the generated one.

**Breaking:** `ProgramIr` and `DiscriminatorEnum` gain a public `docs` field, so exhaustive struct literals in downstream code need the new field. Everything else assembles those types through the parse and construction helpers, which fill the field in.

#### Upgrade a deployed program without its program keypair

_Packages:_ 🔴 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #636](https://github.com/pina-rs/pina/pull/636)

`pina deploy --upgrade-only` upgrades the program already deployed at the source's declared program ID without reading a program keypair. Pina passes the bare address to `solana program deploy --program-id`, which can upgrade with it but not create a program, so a first deployment still needs the program keypair. A continuous-deployment job can now upgrade devnet with a dedicated upgrade authority and never hold the key that controls the program's address on mainnet.

The plan's `program_keypair` is `null` for such an upgrade, the human plan shows `Program keypair: none (upgrade by declared program ID)`, and a `--remote-command` receives no `PINA_DEPLOY_PROGRAM_KEYPAIR`. Every other safeguard is unchanged: target policy, confirmation, snapshot fingerprints, and publication receipts.

`solana program deploy` now also receives the fee payer as `--keypair`. The Solana CLI loads that default signer even when every role is explicit, so a deployment on a machine without Solana CLI configuration, such as a CI runner, failed with `No default signer found`; it no longer reads that configuration at all.

**Breaking:** `DeploymentRequest::program_keypair` is replaced by `program_address: ProgramAddress` (`ConventionalKeypair`, `Keypair(path)`, or `DeclaredId`), and `DeploymentPlan::program_keypair()` now returns `Option<&str>`. The `--dry-run --json` plan's `program_keypair` key is nullable.

#### Verify deployment publication on chain

_Packages:_ 🔴 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #673](https://github.com/pina-rs/pina/pull/673)

Require finalized RPC readback of the approved program bytes, loader accounts, upgrade authority, and cluster before finalizing a migration publication receipt. Keep unverifiable deployments pending even when the deployment command exits successfully.

Add `DeployError::PublicationUnverified` for failed publication verification. Rust callers that exhaustively match `DeployError` must handle the new variant.

### Features

#### Remove published authority keys from deployable examples

_Packages:_ 🟢 _pina_, 🟠 _pina_test_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #655](https://github.com/pina-rs/pina/pull/655)

Bind privacy-pool initialization to the deployment's upgrade authority through its canonical loader-owned ProgramData account. Initializers must pass that read-only account after the system program and initialize before revoking the program's upgrade authority. Restrict prop-AMM price updates to the stored oracle authority so rotation removes every previous publisher's privilege.

Add an isolated Surfnet helper for configuring deployment authority in tests.

Existing pool accounts retain their stored authority after a code upgrade. Pools initialized with a disclosed fixture key need separate recovery or redeployment.

#### Add compact creation and a program ID check opt-out

_Packages:_ 🟠 _pina_, 🟠 _pina_macros_, 🟢 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #693](https://github.com/pina-rs/pina/pull/693)

The typed creation builders gain `invoke_fresh_with` and `invoke_signed_fresh_with`; the canonical builder also gains versions that pass the derived bump to the initializer. These opt-in methods require a zero-lamport target and use `CreateAccount`. A third party funding a deterministic PDA first can block this path, so the permissive methods remain the default.

The optional `create-account-allow-prefund` Cargo feature uses SIMD-0312's `CreateAccountAllowPrefund` for both fresh and pre-funded targets. **The runtime must have SIMD-0312 activated when enabling this feature.** It transfers only the rent deficit, allocates, and assigns in one CPI, trading a small initialization CU increase for a smaller deployment. Default builds keep the original allocation sequence and cost. The benchmark verifier checks partially funded, fully funded, and overfunded accounts in both modes against a real SBF runtime, including exact balances and initialized state.

`#[discriminator(entrypoint, skip_program_id_check)]` explicitly disables the declared program ID comparison in the instruction routers. Instruction and account validation remain enabled, and the reserved migration handler keeps its independent ID check. The CLI scanner accepts the new option. Programs should keep the default check unless execution under another program ID is intentional.

#### Add the experimental upstream sbpf-linker toolchain

_Packages:_ 🟠 _pina_cli_, 🟠 _pina_profile_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #617](https://github.com/pina-rs/pina/pull/617)

`sbpf-linker` 0.2.3 is pinned in `[workspace.metadata.bin]`, and the `[target.bpfel-unknown-none]` rustflags in `.cargo/config.toml` now carry the static-syscall configuration the linker requires: without the two `--cfg` flags the pinocchio syscall externs fall back to relocation-based resolution that sbpf-linker mishandles, producing programs that load but silently corrupt data.

A `sbpf-linker = true` key under `[project]` in pina.toml routes every `pina build` through the upstream recipe (nightly `bpfel-unknown-none` with `-Z build-std`, static syscalls, LTO forced off) and retries with `--export=<symbol>` flags when the linker reports missing libcall symbols such as u128 division's `__udivti3`; removing the key reverts to the `cargo-build-sbf` driver. `pina init --sbpf-linker` records the key and scaffolds the matching `.cargo/config.toml`; `PINA_SBPF_LINKER` points the build at a specific sbpf-linker binary, for example the repository pin.

`examples/upstream_bpf_program` showcases the toolchain with a Surfpool suite that functionally gates both build paths, and `docs/sbpf-linker-evaluation.md` records the measured caveats and the comparison matrix against `cargo build-sbf`: binaries 6-31% smaller, runtime compute units at parity, fat LTO a measured regression (17-77%), u128 division needing export flags, and large entrypoint frames (the multisig example) not building upstream at all.

`pina profile` now also reads section-less program-header-only ELFs, the artifact layout sbpf-linker emits for static-syscall programs, so static compute-unit profiling works for both toolchains.

### Fixes

#### Require an explicit budget for migration funding

_Packages:_ 🟢 _pina_, 🟢 _pina_macros_, ⚪ _pina_cli_, ⚪ _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #677](https://github.com/pina-rs/pina/pull/677)

An omitted migration lamport budget now permits zero payer transfers. Rent-free migrations still run, while funded growth requires an explicit cap shared across the reserved instruction's account slots. This prevents a small allocation increase from silently charging the payer for an existing account's entire rent deficit.

- **Authenticate Multisig Config Initialization.** Require the deployment's current upgrade authority to initialize the multisig example's global configuration, authenticated through its canonical loader-owned ProgramData account. Reject unrelated signers, stale authorities, immutable deployments, and forged or malformed metadata before creating accounts or moving rent. Generated clients now require the extra read-only account after the system program. Existing configuration accounts retain their stored authority. _Packages:_ 🟢 _pina_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #671](https://github.com/pina-rs/pina/pull/671)

#### Upgrade pinapod to 0.4.7

_Packages:_ 🟢 _pina_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #616](https://github.com/pina-rs/pina/pull/616)

Bump the workspace `pinapod` dependency from 0.4.5 to 0.4.7 and refresh the root, `pina_fuzz`, and `pina_fuzz/fuzz` lock files (0.4.6 in between was a formatting-only release). No pina source changes are required — pina re-exports and type-mentions the pinapod API, and 0.4.7 adds no public API and changes no wire format, validation order, or error variants.

The release hardens the contracts around the generated code. The generated compact modules bind the prelude names they spell to `core` explicitly, so a schema module that defines an `Ok`-, `Some`-, or `None`-shaped item, or a primitive-named type, can no longer rebind generated code — previously a matching `Ok` function compiled into every generated validation return and panicked at runtime inside the commit path. Zero-variant enums are rejected with a focused derive diagnostic instead of opaque errors from the generated module, and `PodString`'s accessors now document the UTF-8 precondition they trust rather than implying the length clamp is the whole contract.

The wincode writers additionally validate stored content at the boundary before writing, so invalid values fail serialization instead of producing bytes their own reader refuses; pina does not enable the `wincode` feature, so that path does not compile into pina at all.

The one source-visible change in this repository is `tests/expand/pda.expanded.rs`: the generated module gains the three prelude-binding `use` lines and nothing else. The generated module bodies are unchanged, so the compiled instruction paths are identical by construction and no compute-unit movement is expected.

The same release also pins the fuzz dependency set behind a `cargo metadata --locked` check, adds advisories to cargo-deny and gitleaks to CI, and moves the coverage upload's `id-token: write` into a job that runs no repository code — verification-boundary changes on the pinapod side, recorded here for completeness.

- **Drop the unused `pastey` dependency.** `pina` declared `pastey` as a direct dependency but never referenced it; it was left behind by an early manifest restructure. Removing it shrinks the published dependency graph and clears the `unused dependency` build warning. _Packages:_ 🟢 _pina_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #622](https://github.com/pina-rs/pina/pull/622) · _Related issues:_ [#619](https://github.com/pina-rs/pina/issues/619), [#621](https://github.com/pina-rs/pina/issues/621)

#### Preserve unmanaged client output

_Packages:_ 🟢 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #659](https://github.com/pina-rs/pina/pull/659)

Refuse to replace nonempty generated output directories when their tracking manifest is missing or invalid. Auto and update generation no longer delete unmanaged TypeScript CLI output, and the shared publisher applies the same protection to TypeScript and Dart client sources. Dart CLI generation also checks ownership of its entrypoints and shared helper files before publishing.

The registry audit also records an approved, documented test stack exception for RUSTSEC-2026-0387 in the existing Solana/Surfpool dependency chain. Upstream replacement and removal of the exception are tracked in <https://github.com/pina-rs/pina/issues/654>.

- **Scrub the Anchor converter's `PATH`.** `pina cpi` runs the pinned `@codama/nodes-from-anchor` converter through `npx -p <package> node`, and `npx` resolves the `node` interpreter through the inherited `PATH`. The converter child now runs with workspace-local `PATH` entries removed and `NODE_PATH` dropped — the same isolation the client renderers already apply — so a committed `node_modules/.bin/node` can no longer shadow the interpreter during Anchor IDL conversion. The npx cache the converter script resolves its package from lives outside the workspace and is unaffected. Passing a Node executable with `--npx <node>` keeps resolving from the project on purpose. _Packages:_ 🟢 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #622](https://github.com/pina-rs/pina/pull/622) · _Related issues:_ [#619](https://github.com/pina-rs/pina/issues/619), [#621](https://github.com/pina-rs/pina/issues/621)

#### Build SBF programs on Darwin 27

_Packages:_ 🟢 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #637](https://github.com/pina-rs/pina/pull/637)

`pina build` failed on macOS 27 for every program that depends on a proc macro, the scaffolded program included: rustc reported `can't find crate for <macro crate>` as soon as a dependency used a derive. A release build strips the build scripts and proc macros it compiles for the host, and on macOS rustc strips them with the llvm-objcopy bundled in its toolchain. Before LLVM 23 that tool leaves `__LINKEDIT` entries misaligned, and Darwin 27's dyld now refuses to load such a library ("mis-aligned LINKEDIT string pool"). Agave's platform-tools v1.54 ship LLVM 20, so every `cargo build-sbf` run was affected.

Both the `cargo-build-sbf` and the sbpf-linker builds now set `CARGO_PROFILE_RELEASE_BUILD_OVERRIDE_STRIP=false`, which keeps host units unstripped. Host units never reach the deployed program, so the published `.so` is unchanged; the only cost is a slightly larger target directory and a one-time rebuild of host dependencies.

- **Clear an inherited program-keypair variable before applying the deployment command environment, so upgrade-only commands cannot receive a stale keypair path.** _Packages:_ 🟢 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #687](https://github.com/pina-rs/pina/pull/687)
- **Discover workspace boundaries without executing Git.** Use filesystem repository and worktree markers to discover workspace roots, so Anchor conversion cannot execute a project-local Git binary before isolating its package runner. _Packages:_ 🟢 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #670](https://github.com/pina-rs/pina/pull/670)
- **Update constant-time dependency to patched ctutils.** Refresh the host CLI Cargo lockfile to ctutils 0.4.4, fixing RUSTSEC-2026-0385 in constant-time mask generation and u128 comparisons. On-chain program dependencies are unchanged. _Packages:_ 🟢 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #648](https://github.com/pina-rs/pina/pull/648)
- **Contain configured IDL and build outputs.** Reject configured IDL and Cargo target directories that escape the repository or traverse symbolic links before creating outputs. Workspace-contained sibling paths remain supported. Set `CARGO_TARGET_DIR` or `CARGO_BUILD_TARGET_DIR` in the invoking environment to select an external build directory; `generate --output` continues to relocate clients only. Equivalent Windows drive and UNC path prefixes share the same containment boundary. _Packages:_ 🟢 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #650](https://github.com/pina-rs/pina/pull/650)
- **Validate IDL redirects before connecting.** Follow at most five same-origin redirects when importing an IDL URL. Reject redirects that change the scheme, host, or port or contain credentials before contacting the destination, and preserve the total 30-second fetch timeout. _Packages:_ 🟢 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #662](https://github.com/pina-rs/pina/pull/662)
- **Keep IDL Import Provenance Writes Inside the Generated Crate.** Reject linked import destinations before rendering and write provenance through the renderer's pinned directory using no-follow reads and atomic replacement. External symlink and hard-link targets remain untouched. _Packages:_ 🟢 _pina_cli_, 🟢 _pina_cpi_renderer_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #675](https://github.com/pina-rs/pina/pull/675)
- **Contain project initialization writes.** Reject symbolic links, reparse points, and non-regular scaffold destinations, including dangling links, before initializing a project. Pin directory handles and exclusively create scaffold files to prevent redirected writes. With `--force`, replace existing regular entries without modifying other hard links to the original files. _Packages:_ 🟢 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #685](https://github.com/pina-rs/pina/pull/685)
- **Prevent Cargo environment from bypassing security lints.** Pin the complete lint catalog and validated project lint levels through Cargo command-line configuration so forced or relative project environment entries cannot silently skip security linting. Apply the same policy to the repository's security lint gate. _Packages:_ 🟢 _pina_cli_, ⚪ _pina_lints_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #679](https://github.com/pina-rs/pina/pull/679)
- **Protect program map output from filesystem links.** Reject symbolic links and reparse points in default and explicit map output paths. Open parent directories without following links and publish the complete HTML atomically through the pinned directory, preserving files reached through planted links or concurrent directory replacements. _Packages:_ 🟢 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #682](https://github.com/pina-rs/pina/pull/682)
- **Require the patched Tokio release.** Require Tokio 1.53.3 or later to address RUSTSEC-2026-0386. Bound the deployment stdin regression test at the fake child's read so parallel Cargo discovery does not consume its timeout, while keeping the parent's stdin pipe open and draining command output. _Packages:_ 🟢 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #662](https://github.com/pina-rs/pina/pull/662)

#### Preserve concurrent publication updates

_Packages:_ 🟢 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #653](https://github.com/pina-rs/pina/pull/653)

Acquire the migration lock before reading the manifest and publication ledger so reconciliation cannot overwrite a receipt or pending deployment committed by another command.

- **Escape terminal controls and bidirectional formatting characters in human-readable rehearsal reports while preserving the original evidence in JSON output.** _Packages:_ 🟢 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #681](https://github.com/pina-rs/pina/pull/681)
- **Keep Skill Installation Inside Its Destination.** Reject linked skill destinations and documents, pin destination directories against replacement races, and create fresh document files so installation cannot truncate external symlink or hard-link targets. Require `--force` before replacing a partially installed document. _Packages:_ 🟢 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #668](https://github.com/pina-rs/pina/pull/668)
- **Update the locked Tokio dependency to 1.53.3 to address RUSTSEC-2026-0386.** _Packages:_ 🟢 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #651](https://github.com/pina-rs/pina/pull/651)
- **Address the sbpf-linker PR review findings.** Corrects the example documentation (`Clock::from_account_view`, not the unimplemented `sol_get_sysvar` syscall), uses `std::env::join_paths` for the linker PATH prefix so the separator matches the platform, prints the captured compiler diagnostics before returning `BuildError::CargoFailed` so upstream-build failures are diagnosable, and removes the process-wide env-var-mutating routing test in favor of the existing child-process integration test that covers the same path safely. _Packages:_ 🟢 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #620](https://github.com/pina-rs/pina/pull/620)
- **Validate declared program addresses.** Reject invalid `declare_id!` values during IDL extraction so upgrade-only deployment cannot interpret a declared keypair path as a program address. _Packages:_ 🟢 _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #680](https://github.com/pina-rs/pina/pull/680)

#### Build verifiable source snapshots from the recorded Git revision using a private index and worktree, so concurrent repository changes cannot substitute different build inputs.

_Packages:_ 🟢 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #651](https://github.com/pina-rs/pina/pull/651)

Clear inherited Git repository overrides before inspecting or staging the requested project.

Reject exported files whose bytes differ from the recorded Git blobs, including changes from checkout filters, line-ending conversion, identifier expansion, or working-tree encoding.

#### Patch the webpki emSign advisories

_Packages:_ 🟢 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #640](https://github.com/pina-rs/pina/pull/640) · _Related issues:_ [#621](https://github.com/pina-rs/pina/issues/621)

The advisory database published RUSTSEC-2026-0381, -0382, and -0383 on 2026-10-21, failing the `cargo-deny` and `security` gates for every pull request. Each lets TLS certificate validation trust the distrusted emSign intermediates. `pina_cli` ships `rustls-webpki` and `webpki-roots` in its `ureq` client, so the lockfile now carries the patched `rustls-webpki` 0.103.16, `webpki-roots` 1.0.10, and `webpki-root-certs` 1.0.10.

The then-remaining hits were `rustls-webpki` 0.101.7 and `webpki-roots` 0.25.4, reached only through `pina_test → surfpool → txtx-addon-kit → reqwest 0.11`. Surfpool 1.7 resolves `reqwest` 0.12 and `rustls-webpki` 0.103, so those lines and their `deny.toml` suppressions are gone (resolves #621). The `vite` override moves to 7.3.7 for the three `launch-editor` advisories in the vitest dev stack, which the `security` job reaches once the Rust audit passes.

- **Preserve account locks during automatic lint fixes.** Require manual review for all unused account borrow guard rewrites. A named guard can intentionally block incompatible account borrows until scope exit, so `pina lint --fix` must preserve its lifetime. _Packages:_ 🟢 _pina_lints_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #667](https://github.com/pina-rs/pina/pull/667)
- **Generate `with_versioned_account` to validate runtime ownership before reading historical or current account layouts, and document the provenance requirements of raw versioned byte decoding.** _Packages:_ 🟢 _pina_macros_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #678](https://github.com/pina-rs/pina/pull/678)
- **Keep IDL-derived output directories inside the output root.** Reject IDL file stems that name parent directories, use non-UTF-8 names, or contain platform-specific path syntax before generating CLI and multi-IDL CPI crates. Single-IDL CPI rendering continues to use the explicitly selected output directory. _Packages:_ 🟢 _pina_cli_renderer_, 🟢 _pina_cpi_renderer_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #660](https://github.com/pina-rs/pina/pull/660)
- **Reject CPI layouts that would drop or move constant fields.** Reject omitted arguments unless their bytes are already covered by the discriminator prefix in wire order. Preserve constant and field discriminator representations, and validate byte discriminator widths so generated CPI data cannot shift caller arguments into constant fields. _Packages:_ 🟢 _pina_cpi_renderer_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #676](https://github.com/pina-rs/pina/pull/676)
- **Remove vulnerable build cleanup dependency.** Use Node directory removal to clean build output without pulling in vulnerable glob dependencies. _Packages:_ 🟢 _pina_codama_nodes_, 🟢 _pina_codama_renderer_cpi_, 🟢 _pina_codama_renderer_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #671](https://github.com/pina-rs/pina/pull/671)
- **Validate CLI IDL identifiers and output paths.** Reject unsafe or reserved identifiers before deleting or writing generated TypeScript and Dart CLIs. Refuse escaped output paths and existing symbolic links, and keep program-address replacement patterns inside string literals. _Packages:_ 🟢 _pina_codama_renderer_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #658](https://github.com/pina-rs/pina/pull/658)

### Documentation

- **Use the original Weave logo.** Replace the S-Weave mark with the original interlocking Weave pineapple across the READMEs, documentation, favicons, and static and animated assets. _Packages:_ ⚪ _pina_, ⚪ _pina_cli_, ⚪ _pina_lints_, ⚪ _pina_macros_, ⚪ _pina_codama_renderer_, ⚪ _pina_profile_, ⚪ _pina_sdk_ids_, ⚪ _pina_test_, ⚪ _pina_codama_nodes_, ⚪ _pina_cli_npm_, ⚪ _pina_skill_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #609](https://github.com/pina-rs/pina/pull/609)
- **Lead the readme with the framework comparison.** Rewrite the readme to open with what Pina is for: a centered landing header, a capability matrix against Anchor v1 (1.2.1), Anchor v2 (2.0.0-rc.1), and Quasar (rev `b0de7db`), and generated on-chain cost tables for the hello-world and counter fixtures. Detailed guides move behind links to the book. Add Anchor v1 fixtures to the framework-comparison benchmark and a version column to every published table, and interpolate the current Pina release version into the readme through mdt so every monochange release refreshes it. _Packages:_ ⚪ _pina_, ⚪ _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #611](https://github.com/pina-rs/pina/pull/611) · _Related issues:_ [#619](https://github.com/pina-rs/pina/issues/619)
- **Update the Pina logo.** Replace the origami pineapple with S-Weave across the READMEs, documentation, and favicon. Add vector, monochrome, avatar, GIF, and Rive files for the new identity. _Packages:_ ⚪ _pina_, ⚪ _pina_cli_, ⚪ _pina_lints_, ⚪ _pina_macros_, ⚪ _pina_codama_renderer_, ⚪ _pina_profile_, ⚪ _pina_sdk_ids_, ⚪ _pina_test_, ⚪ _pina_codama_nodes_, ⚪ _pina_cli_npm_, ⚪ _pina_skill_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #607](https://github.com/pina-rs/pina/pull/607)
- **Point the CLI readmes at the pina.rs documentation.** The crate and npm package readmes now link the CLI reference at `https://pina.rs/cli/`, where the redesigned documentation site is published. Old `pina-rs.github.io/pina` links redirect to the same pages. _Packages:_ ⚪ _pina_cli_, ⚪ _pina_cli_npm_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #646](https://github.com/pina-rs/pina/pull/646)

### Testing

- **Test the public PDA and token-account helpers directly.** `find_program_address`, `try_find_program_address`, and `try_get_associated_token_address` are now checked against addresses and bumps derived independently with `@solana/kit`, including a canonical bump of 250 and the Token-2022 associated address, and against seeds too long or too many to derive. `TokenAccountRef`'s state, native-reserve, and field readers are checked for both token programs on accounts whose fields all hold distinct values, covering initialized, frozen, and uninitialized accounts and native and non-native reserves. _Packages:_ ⚪ _pina_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #632](https://github.com/pina-rs/pina/pull/632) · _Closed issues:_ [#583](https://github.com/pina-rs/pina/issues/583)
- **Close mutation-testing gaps in verified-build validation.** Nightly mutation testing showed that several verified-build record checks could be weakened without any test failing. Some existing cases were rejected by an earlier check (an out-of-order feature list, a record filename that no longer matched its manifest) before reaching the check they were written for. The record cases now name each file for its own manifest and assert the exact rejection reason, and new cases cover the inclusive feature-byte and record-size limits, the file-type checks on record paths, IPv6 port suffixes, public `2001::/16` addresses, the 253-byte host and 63-byte label limits, and a zero run that spans a read boundary in the executable hash. _Packages:_ ⚪ _pina_cli_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #633](https://github.com/pina-rs/pina/pull/633) · _Related issues:_ [#580](https://github.com/pina-rs/pina/issues/580)

### Notes

- **Recover legacy Token-2022 escrow deposits.** Keep maker cancellation available for escrow deposits accepted before the example rejected Token-2022 mint extensions, including the original account layout without a version envelope. New offers and settlement retain their strict extension policy; cancellation delegates transfer and close validation to the canonical token program. _Packages:_ ⚪ _pina_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #684](https://github.com/pina-rs/pina/pull/684)

#### Stop rejoined multisig members reusing old grants

_Packages:_ ⚪ _pina_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #624](https://github.com/pina-rs/pina/pull/624) · _Closed issues:_ [#581](https://github.com/pina-rs/pina/issues/581)

`multisig_program` now tracks membership generations. The multisig bumps `member_generation` on every `AddMember` and records the generation each member joined at in a new `member_generations` tail, and each spending limit records the generation it was granted at. `SpendingLimitUse` refuses a drawer who joined after the grant.

Previously, removing a member pruned only the spending limits passed to that execution, so an omitted limit kept the member on its roster, and re-adding the same address let the old grant authorize draws again. A returning member now needs a new grant, while members who never left keep theirs. The `Multisig` and `SpendingLimit` layouts gain the new fields in the unpublished v0 contract, and the IDL and generated clients are regenerated to match.

#### Constrain privacy-pool Merkle path directions

_Packages:_ ⚪ _pina_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #663](https://github.com/pina-rs/pina/pull/663)

Require Boolean direction witnesses in both privacy-pool spend circuits and use conditional selection for child placement. Newly initialized pools require new withdraw and transfer proving/verifying keys; fixed key slots prevent replacing keys in existing funded pools, which need a separately audited migration. Resolve test-harness lint failures and cover the account-data validation contract.

#### Bind privacy-pool transfer disclosure metadata

_Packages:_ ⚪ _pina_, ⚪ _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #661](https://github.com/pina-rs/pina/pull/661)

The privacy-pool example now authenticates the successor view key, stored envelope length and content, and encrypted custodian shares in the transfer proof. This revision supports newly initialized pools under a new program address with regenerated transfer proving and verifying keys. Do not upgrade existing funded pools: installed transfer keys cannot be replaced, and an audited migration is not included. Account and instruction layouts remain unchanged.

Run the compiled-program metadata-substitution regression in the existing runtime CI task so proof binding remains continuously checked.

Remove unnecessary tail returns in the core account validation paths so feature-specific Clippy checks pass without changing their behavior.

Prevent the deployment stdin-isolation test from blocking on unused stdout before the Solana child starts, preserving its EOF and process-success assertions.

#### Bind privacy-pool withdrawals to their payout recipient

_Packages:_ ⚪ _pina_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #672](https://github.com/pina-rs/pina/pull/672)

Include a Poseidon hash of the complete recipient address in the withdrawal proof's public inputs, preventing copied proofs from redirecting payouts. Update the circuit, key installation checks, and proof fixtures; test recipient substitution against real proofs and the SBF program. Preserve transfer disclosure binding and Boolean Merkle path constraints. Withdrawal proving and verifying keys must be regenerated for a new deployment; existing funded pools require a separately audited migration. Instruction bytes and account layouts stay unchanged.

- **Authenticate staking pool initialization.** Require the reward mint authority to sign as the administrator when initializing the staking rewards example's canonical pool. Reject unrelated signers and revoked authorities before creating state or vaults, and enable the front-running regression in the regular Surfpool suite. Existing pool addresses, account layouts, and instruction bytes are unchanged. _Packages:_ ⚪ _pina_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #666](https://github.com/pina-rs/pina/pull/666)
- **Patch the rustls stack and suppress the 0.21 advisories.** The advisory database published four rustls vulnerabilities (RUSTSEC-2026-0346, -0347, -0348, -0349) on 2026-10-14, failing the `cargo-deny` gate for every pull request. The 0.23 line is patched at 0.23.46: the lockfile now carries it for `pina_cli`'s `ureq` graph and the `reqwest 0.12` stack, alongside `ruzstd` 0.9.1 for RUSTSEC-2026-0344. The end-of-life `rustls 0.21.12` hits were reached only through `pina_test → surfpool → txtx-addon-kit → reqwest 0.11`. Surfpool 1.7 resolves `reqwest` 0.12 and `rustls` 0.23, so that chain and its `deny.toml` suppressions are gone (resolves #621). _Packages:_ ⚪ _pina_test_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #622](https://github.com/pina-rs/pina/pull/622) · _Related issues:_ [#619](https://github.com/pina-rs/pina/issues/619), [#621](https://github.com/pina-rs/pina/issues/621)
- **Suppress the unmaintained unsafe-libyaml advisory.** [RUSTSEC-2024-0449](https://rustsec.org/advisories/RUSTSEC-2024-0449) flags `unsafe-libyaml` as unmaintained, reached through `pina_test → surfpool-sdk → surfpool-core → serde_yaml`. The advisory database picked the entry up on 2026-10-12, which failed the `cargo-deny` CI gate for every open pull request. Host/test stack only; the suppression is tracked in #619 and is removable once surfpool drops the deprecated `serde_yaml`. _Packages:_ ⚪ _pina_test_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #611](https://github.com/pina-rs/pina/pull/611) · _Related issues:_ [#619](https://github.com/pina-rs/pina/issues/619)

## [0.23.0](https://github.com/pina-rs/pina/releases/tag/v0.23.0) (2026-10-05)

Grouped release for `core`.

### Breaking Changes

#### Snapshot instructions and decode events per version

_Packages:_ 🔴 _pina_, 🔴 _pina_cli_, 🔴 _pina_macros_, 🔴 _pina_codama_renderer_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #568](https://github.com/pina-rs/pina/pull/568) · _Related issues:_ [#569](https://github.com/pina-rs/pina/issues/569), [#571](https://github.com/pina-rs/pina/issues/571)

- **Instructions carry no version envelope by default.** Under an `auto` policy that covers instructions, a plain `#[instruction]` is recorded as a snapshot (`"envelope": false`) with no version byte on the wire, so every instruction payload is one byte shorter. The build fails when the struct drifts from its snapshot. `pina migrations create` replaces an unpublished snapshot; after publication it refuses a payload change (`PublishedPayloadChanged`: declare a new discriminator) but still appends optional accounts in place.
- **Full instruction migrations are an explicit opt-in.** `#[instruction(..., migrations)]` keeps the envelope and adjacent transitions. The `#[discriminator(entrypoint)]` dispatcher converts a historical payload before calling the new `ProcessAccountInfos::process_from_version(data, source_version)`, which defaults to `process`, so handlers no longer normalize data themselves. An added instruction argument always needs a manual transition, because a zero-filled argument is indistinguishable from a client's zero. `normalize_instruction_data` returns a `NormalizedInstruction` that also reports the source version.
- **Programs published under ABI 0.20** keep enveloped instructions: add `migrations` to each published `#[instruction]`. The build error names the contract, and `pina migrations create` refuses to add or remove an envelope once an instruction is published (`EnvelopeAddition`, `EnvelopeRemoval`).
- **Events are versioned, not migrated.** The program emits only the current version, and changing an event appends a version with no transition. `normalize_event_data`, `MigratableEvent`, and `CurrentEventData` are removed. Codama IDLs describe every earlier version as its own event (`<Event>V<n>`), so the TypeScript, Dart, and Rust clients decode each log with the schema that emitted it. The program log parsers fail closed on a version no generated event describes, instead of projecting old logs into the current shape. Decoded events no longer carry `sourceVersion`/`wasMigrated`, and client generation no longer reads the migration manifest.
- **TypeScript event decoders are named for what they do.** The generated per-event decoder `normalize<Event>Event` is renamed `decode<Event>Event` (for example `decodeValueChangedEventEvent` and `decodeValueChangedEventV0Event`), matching the Dart clients' existing `decode<Event>Event`. It decodes one version and converts nothing. Rename calls to the old name.

#### Isolate renderer packages and bound client cleanup

_Packages:_ 🔴 _pina_cli_, 🟠 _pina_cli_renderer_, 🟠 _pina_codama_renderer_, 🟠 _pina_cpi_renderer_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #588](https://github.com/pina-rs/pina/pull/588)

`pina generate` and `pina idl` run their `npx`/`pnpm`/Node children from an isolated temporary directory with project-local `PATH` entries removed, so a committed `node_modules` can no longer shadow the pinned renderer packages and execute during generation. Passing a Node executable with `--npx node` remains the documented project-package mode and keeps resolving from the project on purpose.

`pina.toml` can no longer direct generation outside the project's Git worktree or select `overwrite`. Configured client outputs must resolve inside the worktree (`{{root}}`-anchored paths reach anywhere within it); publishing elsewhere takes the `--output` flag, and destructive regeneration takes `--mode overwrite`. `pina generate` now prints each client's resolved destination and mode.

Generated-client cleanup is bounded by a tracked-files record: every render writes `.pina-generated.json` at the client root listing the files Pina owns, and later runs remove only those paths, so files added to a generated tree survive regeneration. `overwrite` refuses a nonempty destination that predates tracked manifests instead of removing it; remove it by hand once, or generate without `overwrite` once to record its files.

#### Record implicit `#[error]` codes in IDLs

_Packages:_ 🔴 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #591](https://github.com/pina-rs/pina/pull/591)

`pina_cli::parse::error_enum::extract_error_enums` now returns `Result<Vec<ErrorIr>, syn::Error>` instead of `Vec<ErrorIr>`, like the other source extractors, and it rejects a discriminant it cannot evaluate. Library callers must handle the `Result`, for example with `?` or by mapping the `syn::Error` into their own error type. Programs whose `#[error]` enums use an expression such as `BASE + 1` as a discriminant must switch to an integer literal before `pina idl` or `pina generate` will extract them.

IDL extraction recorded every `#[error]` variant without an integer-literal discriminant as code `0`. For `enum E { A = 6000, B }` the IDL listed `B` as `0`, although the program returns `6001` for it, so generated clients decoded the error as the wrong variant or not at all.

Extraction now follows Rust's rule: a variant without a discriminant takes the previous variant's code plus one, starting at zero. A discriminant pina cannot evaluate now fails extraction with an error that names the variant instead of being recorded as a guess.

#### Stop migration drafts and published history drifting

_Packages:_ 🔴 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #555](https://github.com/pina-rs/pina/pull/555) · _Related issues:_ [#569](https://github.com/pina-rs/pina/issues/569), [#571](https://github.com/pina-rs/pina/issues/571)

- A finished manual transition body survived later changes to its draft's layout and kept compiling, silently misplacing bytes. When a draft's destination schema changes, `pina migrations create` now moves the finished body to `vN_to_vM.rs.stale`, writes a fresh stub for the new offsets, and says so; the stub's marker blocks the build until the body is ported.
- `--manual <field>` was ignored for a draft already recorded as automatic. It now converts the draft to a manual stub.
- A publication receipt whose `history` was empty skipped the published-schema immutability check, so blanking it let a published schema be rewritten. An unpinned receipt is now refused when the ledger is decoded: a 0.21 entry with no pins fails with "pins no versions", and a 0.20 ledger that names versions without pinning them fails with an error naming the new `pina migrations reconcile --pin-legacy`, which pins those entries from the manifest once the operator has verified it and writes the ledger in the current shape.
- An unpublished history now rebinds to a changed `declare_id!` on the next `create` (the normal path after `pina keys new`), and `pina keys new`/`sync` point at that step. A published history still refuses a different program ID.
- The generated `tests/abi_layout.rs` reports a compact contract's `MAX_SIZE` including the envelope header, like its `MIN_SIZE`.
- Library API: `CreateMigrationsOutput`, `KeySync`, and `KeyGeneration` gain public fields, and `KeysError::MissingKeypair`, `CodamaError::ClientManifest`, and `DeployError::CommandInterrupted` are new variants, so exhaustive struct literals and matches over them must be updated.

#### Record the migration policy only in the manifest

_Packages:_ 🔴 _pina_cli_, 🟠 _pina_macros_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #568](https://github.com/pina-rs/pina/pull/568) · _Related issues:_ [#569](https://github.com/pina-rs/pina/issues/569), [#571](https://github.com/pina-rs/pina/issues/571)

- **`pina.toml` no longer configures migrations.** `[migrations].version_type` (and its `version-type` alias) and `[migrations].auto` are removed: `migrations/manifest.json` already recorded both, and macros read only the manifest. A `pina.toml` that still sets either fails every command that reads it with an error naming the replacement, for example "`[migrations].auto` no longer belongs in pina.toml: migrations/manifest.json records it, and macros read only the manifest. Remove the key and run `pina migrations create --auto true` to record it." `[migrations.answers]` stays in `pina.toml`.
- **`pina migrations create` sets the policy.** `--auto <POLICY>` takes `true` (or `all`), `false` (or `none`), or a comma-separated list of `accounts`, `events`, and `instructions`, such as `--auto accounts,events`. `--version-type <u8|u16|u32>` sets the version envelope width. Omitting a flag keeps what the manifest records; without a manifest the defaults are no auto policy and `u8`.
- **The width can change until the first publication.** While there is no receipt and no pending record, `--version-type` rewrites the width in place, because every history is still a single draft, and `create` prints the change. After that it fails with "Migration version encoding is frozen as u8 because a deployment published it, so it cannot become u16". This replaces deleting `migrations/` and re-baselining to widen the envelope before launch.
- **One copy needs no agreement checks.** `MigrationError::VersionTypeChanged` and `AutoPolicyChanged` are removed, and so is the `pina idl` and `pina generate` refusal for a `pina.toml` policy without a manifest: without a manifest there is no policy anywhere, so the program and its IDL agree that nothing carries an envelope.
- **`pina init` writes no `[migrations]` table.** Its next steps run `pina migrations create --auto true  # track every contract; record version 0`, and suggest adding `--version-type u16` (or `u32`) to that first run only if one contract may need more than 255 versions, because the width freezes at the first deployment.
- **A hand edit cannot strip an envelope.** A declaration without a `migrations` token that the recorded auto policy does not cover, but that the manifest records with a version envelope, now fails the build instead of expanding without the envelope, the same as an explicit `migrations = false`.
- **A respelling is not drift.** Drift detection in `pina migrations create` and `check`, the automatic transition planner, rename pairing, and the macros' snapshot check compare types with `pina_abi::wire_type`, so respelling `PodU64` as `u64`, or `Address` as `[u8; 32]`, consumes no version and fails no build, and a real change next to a respelling still gets an automatic byte copy. Published spellings and pinned hashes are never rewritten. Types that only share a width, such as `u64` and `i64`, still need a manual transition.
- **The ledger follows ABI 0.21.** `pina deploy` writes receipts without `sequence`, `programId`, `manifestSha256`, or a hash chain, and `pina migrations reconcile --pin-legacy` repairs only an ABI 0.20 ledger; on a 0.21 ledger it reports nothing to pin.
- Library API: `Project::migration_version_type` and `Project::migration_auto`, `ProjectError::InvalidMigrationAuto` and `UnknownMigrationKind`, and `MigrationError::VersionTypeChanged`, `AutoPolicyChanged`, and `PublicationSequenceExhausted` are removed. `ProjectError::RetiredMigrationSetting` and `MigrationError::VersionTypeFrozen` are new variants, `CreateMigrationsOutput` gains `version_type` and `previous_version_type`, and `MigrationAnswers::set_policy` carries the two flags.

#### Detect PDAs behind stored bumps, typed loads, and helpers

_Packages:_ 🔴 _pina_cli_, ⚪ _pina_macros_, ⚪ _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #598](https://github.com/pina-rs/pina/pull/598) · _Related issues:_ [#597](https://github.com/pina-rs/pina/issues/597)

`pina idl` and `pina generate` missed PDA accounts whose processor never called one of the few validators the extractor knew, so generated clients made callers pass addresses Pina could have derived. Three gaps are closed:

- **Every generated PDA validator counts.** `State::assert_stored_bump(..)`, `State::load_checked_pda(..)`, and `State::load_checked_pda_mut(..)` now mark their account as a PDA, like `assert_seeds` and `load_pda` already did. The type in the call names the PDA, so a field called `vault` validated by `PoolVault::assert_seeds` links to `pool_vault` instead of failing on its field name.
- **Typed loads name the PDA.** `self.state.as_account::<State>(..)`, `as_account_mut`, `with_compact_account`, `update_compact_account`, `assert_type`, and `assert_compact_type` link the slot to the PDA `State` declares with `#[pda]`. A PDA whose seeds are all constants has one address, so clients now fill in singletons such as a pool config or Merkle tree. A variable-seed PDA loaded only by type records which PDA the slot belongs to but gets no client default: the processor never ties the address to seeds, so a seed that shares a name with another account is no proof that account supplies it. A typed load of an account without `#[pda]` changes nothing.
- **Helpers are followed.** When `process` passes an account field to a module-level helper function, the helper's assertions count for that field, up to four calls deep. Signers asserted inside helpers are now marked as signers too, so a client no longer builds a transaction the program rejects with `MissingRequiredSignature`. `pina explain` reports a check found in a helper at the helper's own file and line.

`InstructionAccountIr::pda_name` can now be set while `is_pda` is false, for the variable-seed typed load above; `is_pda` keeps meaning that the processor pins the address.

The validation guide shared by the `pina_macros` readme and the agent skill's program-authoring reference (`pina_skill`) now says that inference also reads module-level helpers and typed loads of `#[pda]` account types.

##### Migrating

Regenerate your clients after upgrading. Generated Rust instruction builders no longer take accounts Pina now derives: for example, the privacy pool example's `Deposit::new(depositor, pool_config, merkle_tree, note_commitment)` becomes `Deposit::new(depositor, note_commitment)`, deriving `pool_config` and `merkle_tree` from their constant seeds. Remove the derived arguments from your calls, or set the field on the returned builder to use a different account. In the TypeScript and Dart clients those accounts become optional inputs, so existing calls keep compiling.

An account newly detected as a signer is a wire change. Generated clients now require that signer. A migration-aware instruction that records the slot is re-recorded by `pina migrations create` while it is unpublished. Against a published version, `pina migrations check` reports the drift: the program always required that signature, so the recorded snapshot was wrong, and the remedy is the one for any process change, a new instruction discriminator. A slot that only gains a PDA or known-address hint needs nothing, because hints are not part of process compatibility.

#### Name functions in stripped SBF artifacts

_Packages:_ 🟢 _pina_cli_, 🔴 _pina_profile_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #596](https://github.com/pina-rs/pina/pull/596)

`pina profile` reported a deployed artifact such as `target/deploy/<program>.so` as a single `<entire .text>` function, because the profiler read only `.symtab` and `cargo build-sbf` strips the published copy down to `.dynsym`. The CI function diffs and the per-step estimates in `pina migrations status` inherited the same collapse.

The profiler now falls back to the exported `.dynsym` symbols, and recovers the full symbol table from the unstripped linker output under `<target>/sbpf-solana-solana/release/` when its `.text` is byte-identical to the profiled file. Function names are demangled without the legacy `::h<hash>` suffix so they stay stable across rebuilds, and `pina profile compare` merges functions that share a demangled name instead of keeping only the last one.

Migrating `pina_profile` library code:

- `elf::ElfInfo` gains `symbol_table: elf::SymbolTable`, which records whether `symbols` came from `.symtab` (`Full`) or `.dynsym` (`Dynamic`). Code that builds an `ElfInfo` literal must set it.
- `ProfileError` is now `#[non_exhaustive]`, so later variants are not breaking. Add a wildcard arm to any exhaustive `match` on it.
- `elf::Symbol::name`, `FunctionProfile::name`, and the names in comparison reports are demangled without the `::h<hash>` suffix. A baseline saved before this release reports its functions as removed and the current ones as added; capture a new baseline to compare function by function.

### Features

#### Add a dispatch-first entrypoint

_Packages:_ 🟠 _pina_, 🟠 _pina_macros_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #578](https://github.com/pina-rs/pina/pull/578)

`dispatch_entrypoint!(Instruction)` declares the entrypoint for a program routed by `#[discriminator(entrypoint)]`. It reads the instruction data through the pointer the loader passes since SIMD-0321, validates the program ID and discriminator, then walks only the accounts the routed accounts struct reads, instead of deserializing every account first. On the comparison fixtures, the counter measured 8,424 → 7,592 bytes, `initialize` 1,713 → 1,694 compute units, and `increment` 378 → 360; the hello world measured 1,984 → 1,616 bytes and 146 → 136 compute units.

`#[derive(Accounts)]` now declares `ParseAccounts::ACCOUNT_LIMIT`, the most accounts a struct reads, and `ACCOUNT_MINIMUM`, the fewest it accepts, which the router uses to pick each route's walk. Every check the struct and handler make still runs. Account counts now take precedence over per-account checks: an instruction with more accounts than its struct reads fails with `TooManyAccountKeys`, and one with fewer than a fixed-length struct reads fails with `NotEnoughAccountKeys`.

`AccountsCursor::next` and `next_mut` are now always inlined, which the new entrypoint depends on and which also makes most programs on `nostd_entrypoint!` smaller.

#### Generate a safe entrypoint account capacity

_Packages:_ 🟠 _pina_, 🟠 _pina_macros_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #557](https://github.com/pina-rs/pina/pull/557)

`#[discriminator(entrypoint)]` now generates `ENTRYPOINT_ACCOUNT_CAPACITY`, an account-array size for the second argument of `nostd_entrypoint!`:

```rust,ignore
nostd_entrypoint!(
	CounterInstruction::process_instruction,
	CounterInstruction::ENTRYPOINT_ACCOUNT_CAPACITY
);
```

The program-size guide and ADR 0010 recommended bounding the entrypoint's account array at the widest instruction, and the lean comparison fixtures measured that bound. It is unsafe: the loader skips accounts past the array instead of rejecting them, so an extra trailing account never reached `finish_exact` and an over-supplied instruction ran instead of failing with `TooManyAccountKeys`. The generated capacity keeps one spare slot past the widest routed accounts struct and the reserved `Migrate` route's slots, and falls back to 255 when any route accepts unbounded trailing accounts, so every exact-count instruction still rejects extra accounts. The one observable difference from the full array is precedence: a writable account whose duplicate sits past the spare slot fails with `TooManyAccountKeys` rather than `DuplicateMutableAccount`. The generated capacity test asserts the spare slot for every route.

A bounded array only shrinks a program when it has five slots or fewer, because pinocchio walks accounts five at a time; a larger bound keeps that loop and adds one that skips the extra accounts. Measured on top of the seed-capacity change: the hello fixture fell from 4,680 to 2,944 bytes, the counter fixture from 10,456 to 9,416, and `counter_program` from 16,096 to 14,896, at +1 compute unit on the fixtures' `hello` and `initialize` and +4 on `increment`. The migrations, escrow, and staking examples, whose capacities exceed five, grew by 184 to 464 bytes with a bound and keep the default.

`nostd_entrypoint!` and `nostd_entrypoint_alloc!` now brace their second argument, so a path such as `Enum::ENTRYPOINT_ACCOUNT_CAPACITY` is accepted as the const generic. The published Pina comparison fixtures now use the generated router with the capacity, replacing the removed `pina_lean` fixtures, and `counter_program` adopts it with a Surfpool test proving that extra trailing accounts inside and past the array are rejected. The program-size guide and ADR 0010 document the spare-slot rule and the five-slot threshold.

#### Verify stored-bump PDAs with sha256

_Packages:_ 🟠 _pina_, 🟢 _pina_macros_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #572](https://github.com/pina-rs/pina/pull/572)

The generated stored-bump loaders, `load_pda`, `load_pda_mut`, and `with_stored_bump_pda`, now re-derive the account's address from its stored bump with `sha256` instead of the `sol_create_program_address` syscall. That removes about 1,350 compute units from every load: the counter comparison fixture's `increment` fell from 1,738 to 378.

The syscall adds one check the hash does not: that the address lies off the ed25519 curve. It is redundant for these loaders. Each one first requires the program to own the account and its data to pass the type's checks, and the program can only have created an account at a seed-derived address through `invoke_signed`, which the runtime signs only for an off-curve address. The security model guide spells out the argument. Loaders and checks that validate a caller-supplied or canonical bump keep the full derivation.

The new `pina::is_derived_address` exposes the same check for hand-written loaders, with its contract documented. Like `create_program_address`, it rejects a seed longer than `MAX_SEED_LEN`: the hash concatenates the seeds, so a 33-byte seed would otherwise match the address of its first 32 bytes followed by the last one. Anchor v2 and Quasar verify stored-bump PDAs the same way.

#### Generate clients that request recorded compute unit limits

_Packages:_ 🟠 _pina_cli_, 🟠 _pina_cli_renderer_, 🟠 _pina_codama_renderer_, 🟠 _pina_test_, 🟠 _pina_codama_renderer_cli_, ⚪ _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #595](https://github.com/pina-rs/pina/pull/595)

Most transactions request the runtime's default compute unit limit, and priority fees are charged per requested unit, so they pay for units they never use. Pina now measures what each instruction costs in the program's Surfpool suite and gives every generated client a tight, evidence-based limit.

- **`pina test --record-compute-units`** runs the complete Surfpool suite and writes `compute-units.json` beside the program's `Cargo.toml`: the most compute units each instruction consumed in a successful simulation, keyed by IDL name, with the sample count and the SHA-256 of the measured SBF build. The file is deterministic. Instructions no successful test sent are left out and named in a warning. The flag conflicts with `--unit` and `--filter`, and a failing suite writes nothing. `pina test` now also clears `PINA_CU_MANIFEST`, `PINA_CU_PROGRAM`, and `PINA_CU_RECORD_FILE` from the suite's environment, so a stray benchmark manifest can no longer deploy a different artifact.
- **IDL plugin.** `pina idl`, `pina build`, and `pina generate` attach each measurement as a `pinaComputeUnits` plugin node, `{ "measured": n, "limit": m }`, with `limit = round_up_to_100(measured × (100 + margin_percent) / 100) + 300`. `[compute_units] margin_percent` in `pina.toml` defaults to `20`, and the 300 units cover the `SetComputeUnitLimit` and `SetComputeUnitPrice` instructions, which each consume 150 compute units — measured by a new `pina_test` test, not assumed. Limits cap at the 1,400,000 unit transaction maximum. A measurement for an instruction the program no longer declares fails `pina generate`, whose error leads with the fix: re-record, or remove the stale entry. `pina build`, `pina idl`, and `pina test` warn about it and ignore it, and the recording build never reads the file it replaces, so a stale entry cannot block its own fix. `pina generate` also warns when `target/deploy` holds a different build than the one measured.
- **Rust clients** (`pina_codama_renderer`) export `<NAME>_MEASURED_COMPUTE_UNITS` and `<NAME>_COMPUTE_UNIT_LIMIT` beside each discriminator and a crate-level `set_compute_unit_limit_instruction(units)`, with no new dependency. `pina_codama_renderer::compute_units` owns the plugin contract.
- **TypeScript and Dart clients** gain the same constants and a `get<Program>ComputeUnitLimit(instructions)` helper that sums the limits of the program's instructions in a transaction and returns no limit when one of them is unmeasured.
- **Generated CLIs** (`cli-rust`, `cli-ts`, `cli-dart`) add one `SetComputeUnitLimit` with the instruction's recorded limit to every command, accept `--compute-unit-limit <UNITS>` to override it, and report `--simulate` consumption against the limit requested. The TypeScript CLI's `--simulate --json` output no longer throws on the RPC's bigint consumption figure. In `@pina-rs/codama-renderer-cli`, `extractCliModel` sets the new optional `InstructionModel.computeUnitLimitName` for measured instructions; a model built without it renders commands that request no limit, as before.
- **`pina_test`** records `discriminatorBytes` (the leading eight bytes of instruction data, so discriminators of any width are attributed correctly) and whether each simulated transaction succeeded, alongside the existing `discriminator` byte. The v1 `send_transaction` path records a failed simulation instead of returning early, so a test sees the same execution error with or without recording. New `ProgramTest::send_instructions` and `ProgramTest::simulate_compute_units` send several instructions in one legacy transaction and measure one.

Every example now commits its `compute-units.json`, and `codama/idls` plus every generated client carry the resulting limits. `counter_program` gains a Surfpool test, run by `test:surfpool`, that sends `increment` through the generated client under its generated limit and shows one compute unit below the measurement fails.

#### Gate upgrades on a rehearsal with `pina deploy --rehearse`

_Packages:_ 🟠 _pina_cli_, ⚪ _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #605](https://github.com/pina-rs/pina/pull/605)

`pina deploy --rehearse` replays the target cluster's recent transactions against the upgrade before the confirmation prompt, using the same engine as `pina rehearse`, and stops the deployment before anything is sent when the upgrade changes behaviour. The rehearsal runs after the plan is printed. It reads the planned artifact once, checks it against the SHA-256 the plan pinned, and rehearses those exact bytes; with `--build` that is the artifact just built. The deployment later checks its private snapshot against the same digest, so an artifact replaced during or after the rehearsal is never deployed.

The rehearsal targets the cluster the deployment writes to: the named cluster's endpoint (`localnet` is `http://127.0.0.1:8899`), or the custom URL after `pina rehearse --rpc-url`'s URL checks, named in the report by its origin only. A behaviour change stops the deployment with exit code `2` unless `--allow-rehearsal-changes` accepts it. A rehearsal that compares nothing stops it with exit code `3`, and so does a first deployment, because there is no deployed program to rehearse against; deploy a first version without `--rehearse`. A rehearsal that cannot run exits `1`. `--rehearse-limit <N>` replays the N most recent transactions (default 25, up to 1000). With `--dry-run` the rehearsal reports what a deployment would do and exits with the same codes, and with `--dry-run --json` the plan gains a `rehearsal` key holding the complete `pina rehearse --json` report. Progress goes to stderr.

The agent skill's CLI reference describes the gated deployment workflow.

#### Harden generated clients against spoofing and injection

_Packages:_ 🟢 _pina_cli_, 🟢 _pina_codama_renderer_, 🟠 _pina_codama_renderer_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #555](https://github.com/pina-rs/pina/pull/555)

- **Event attribution.** The TypeScript and Dart `parse<Program>EventsFromLogs` helpers decoded every `Program data:` line in a transaction, so any program — including one the caller invokes through CPI — could forge an event with the right discriminator, and one foreign future-version line made the whole parse throw. The parsers now follow the runtime's `Program <address> invoke [n]` / `success` / `failed` frames and decode a line only while the program (or an explicit `programAddress`) is the innermost invocation.
- **`Migrate` system program.** The TypeScript, Dart, and Rust `Migrate` composers filled an omitted `systemProgram` with the program-address placeholder, which the on-chain `MigrateContext` rejects, so the documented `getMigrateInstruction({ state, payer })` call always failed. Slot 1 now defaults to the system program, and the payer and system program slots are always sent.
- **Payer writability.** The IDL marked a payer passed to Pina's account-creation builders (and the `from`/`to` of `CreateAccount`/`Transfer`) read-only when its Rust field was a shared reference, so every client sent it read-only and the transaction failed with a privilege escalation whenever the payer was not also the fee payer. The extractor now marks those accounts writable; `counter_program`, `todo_program`, and `float_accounts_program` IDLs and clients are regenerated accordingly.
- **Doc-comment injection.** A doc comment containing `*/` closed the TypeScript JSDoc block, and a multi-line `#[doc = "..."]` value ended a `///` comment, turning the rest into live generated code. Docs are now split into lines and defused before rendering, and the Dart CLI renderer escapes `$` so IDL text can no longer become an interpolated Dart expression.
- **Packaging.** `@pina-rs/codama-renderer-cli` 0.22.0 was published without `dist/`, so `cli-ts` and `cli-dart` generation failed outside this repository. The publish job now builds the package and verifies the tarball, and its declaration build no longer inherits `noEmit`.

#### Explain failed transactions with `pina explain`

_Packages:_ 🟠 _pina_cli_, 🟠 _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #592](https://github.com/pina-rs/pina/pull/592) · _Related issues:_ [#0](https://github.com/pina-rs/pina/issues/0), [#2](https://github.com/pina-rs/pina/issues/2)

A failed Pina check returns a bare error code, and several checks share one: `writable`, `address`, `executable`, `data_len`, and `distinct_from` all return `InvalidAccountData`. A distinct code per check would cost every program size and compute units, so `pina explain` reconstructs the failure off-chain instead:

```sh
pina explain <SIGNATURE>
pina explain <SIGNATURE> --network devnet --json
pina explain --transaction-file ./failed.json
```

The command reads the transaction's account flags, error, and logs and matches them against the program's `#[derive(Accounts)]` structs and processors. It names the failing instruction, decodes the error (built-in, `PinaProgramError`, or the program's `#[error]` variant with its documentation), and ranks the checks that could have returned it, each with its field, rule, `path:line`, and a confidence class: `confirmed` from the transaction alone (signer and writable flags, account counts, duplicate mutable keys, `distinct_from`, known addresses), `checked_against_current_state` for owner, executable, and data checks read from current account state, or `possible` for checks that need runtime values. A check that runs after one the transaction proves failing is left out, and a candidate whose Pina log message appears is ranked first. The report also lists where the program constructs the error, the account table, and the failing instruction's logs, and it attributes a failure inside a CPI to the callee.

`--transaction-file` accepts a saved `getTransaction` result or JSON-RPC response and works offline. The default network is localnet; mainnet is queried only when named. `--rpc-url` rejects credentials, queries, and fragments, accepts plaintext HTTP only for loopback hosts, and redirects are never followed. Each run makes at most one `getTransaction` and one `getMultipleAccounts` request and retries neither. `--json` emits a versioned document with `schemaVersion: 1`.

#### Report write-lock contention between instructions

_Packages:_ 🟠 _pina_cli_, ⚪ _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #599](https://github.com/pina-rs/pina/pull/599)

The new `pina locks` command shows which instructions can never run in parallel, read straight from the program source.

Solana's scheduler runs two transactions in parallel only when neither write-locks an account the other locks. A writable PDA whose seeds are all constants has the same address in every transaction, so every instruction that writes it serializes all of its traffic across the cluster. `pina locks` sorts every instruction account into a `fixed` address (a constant-seed PDA, with its derived address, or a known program or sysvar), a `keyed` PDA (with its seed names and types), or a `caller`-chosen account, then reports:

- **Hotspots**: each fixed account some instruction writes, with its seeds, address, writers, readers, and a one-line cost such as "Every `deposit` and `transfer` in the cluster runs one at a time".
- **Conflicts**: an instruction-by-instruction matrix marking pairs that `always` contend (a shared fixed account) or `may` contend (a shared keyed PDA, which collides only for the same seeds). Caller-chosen accounts are never compared, and the legend says so. Programs too wide for a matrix get a list.

```bash
pina locks
pina locks --json
pina locks --deny-hotspots
```

`--json` prints a schema-version-1 document of nodes, per-instruction reads and writes, conflicts, and hotspots. `--deny-hotspots` exits with status 1 when a hotspot is not accepted by the new `[locks] allow` list in `pina.toml`, for intentional singletons such as an admin configuration. Every allowed name must be a current hotspot, so the list cannot go stale silently.

The analysis is also a library API, `pina_cli::locks::analyze` and `analyze_project`, and `Project::locks_config` reads the `[locks]` table.

The agent skill's CLI reference (`pina_skill`) documents `pina locks`, how to fix a hotspot, and `[locks] allow`.

#### Render an interactive program map

_Packages:_ 🟠 _pina_cli_, ⚪ _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #600](https://github.com/pina-rs/pina/pull/600)

The new `pina map` command writes one self-contained HTML page that charts a program's instructions against the accounts they lock, from the same analysis as `pina locks`.

```bash
open "$(pina map)"
pina map --output ./docs/program-map.html
pina map --json
```

The page is drawn as a signal box's interlocking chart. Rows are instructions and columns are shared accounts, with writes, reads, signers, and optional accounts marked, and hotspot columns in red. Hovering or focusing a row lights up every instruction it can never run alongside (red) or may collide with for the same seeds (amber), outlines the accounts responsible, and fades the rest. Hotspot plates state each one's cost, and a detail panel shows an instruction's conflicts, accounts, constraints, and arguments, or an account's docs, fields, PDA derivation with its derived address, writers, and readers. The chart is keyboard accessible, follows the light or dark system preference, honors reduced motion, and scrolls inside its frame on narrow screens.

The page inlines its styles, script, and data and makes no network requests. The data is embedded as JSON escaped for a `<script>` block and rendered as text, so doc comments cannot inject markup. It is written to `<target>/pina/map.html` unless `--output` names another path, and stdout carries only the written path. `--json` prints the data instead: the `pina locks --json` document plus `instructionDetails` and `accountTypes`.

The map is also a library API: `pina_cli::map::map_project`, `build_map`, `render_html`, and `write_html`.

The agent skill's CLI reference (`pina_skill`) documents `pina map` and points agents at `pina map --json` rather than the HTML.

#### Rehearse upgrades against real traffic with `pina rehearse`

_Packages:_ 🟠 _pina_cli_, ⚪ _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #594](https://github.com/pina-rs/pina/pull/594)

`pina rehearse` replays a deployed program's recent transactions against the build you are about to ship, before you ship it. It fetches the program's latest transactions (`--limit`, default 25, up to 1000) or the ones named with `--signature`, read-only, then starts a private Surfpool forked from the same RPC endpoint and profiles every signed transaction twice on one frozen snapshot: against the deployed program, and after the candidate is installed in the program's own program data. Select the cluster with `--network mainnet|devnet|testnet` or a credential-free `--rpc-url`; the candidate is the project's `target/deploy` artifact, `--program`, or a fresh `--build`.

Each transaction is reported as `unchanged`, `cu_changed`, `state_changed`, `outcome_changed`, or `skipped`. A transaction that fails identically in both runs is skipped as `failed_in_both`, because its state has moved on and it says nothing about the upgrade; different errors in both runs count as an outcome change. Changed account state is decoded field by field from the project's IR, with byte ranges for anything a fixed layout does not cover, and a per-instruction compute-unit table compares the two binaries. `--json` prints a stable camelCase document with `schemaVersion: 1`. The command exits `2` when behaviour changed (unless `--allow-changes`), `3` when no transaction could be compared so nothing was verified, `0` otherwise, and `1` for operational errors; compute-unit changes alone never fail.

The fork skips blockhash validation, because real traffic carries expired blockhashes and Surfpool's profiler rejects them, and freezes its clock so both runs see the same time. Surfpool silently keeps a previously cached program when it cannot load an ELF, so every program swap is confirmed with a sentinel write the runtime only stores after loading; a candidate the runtime rejects fails the rehearsal rather than rehearsing as unchanged. Requests are never retried and any failed request stops the rehearsal, including a JSON-RPC error such as a rate limit; only a transaction the RPC cannot encode in a supported version (`-32015`) is skipped. A transaction Surfpool refuses is skipped only when both runs refuse it identically. Redirects are not followed, and reports show only a custom URL's origin. A program that does not exist on the cluster fails before Surfpool starts. The command requires Surfpool 1.6 or newer.

The agent skill's CLI reference describes the rehearsal workflow and how to read its exit status.

#### Trace compute units per line with `pina profile trace`

_Packages:_ 🟠 _pina_cli_, 🟠 _pina_profile_, ⚪ _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #596](https://github.com/pina-rs/pina/pull/596)

`pina profile trace` answers where an instruction's compute units actually go. It builds the program with the production size profile plus DWARF line tables, runs the project's Mollusk tests with `SBF_TRACE_DIR` set, and attributes every executed SBF instruction (1 CU each) to a source line, a function, and a call stack, including code LTO inlined into `entrypoint`.

```sh
pina profile trace
pina profile trace --filter increment --instruction increment
pina profile trace --json -o trace.json
pina profile trace --folded > stacks.folded
pina profile trace --trace-dir ./target/pina/trace/traces
```

- The terminal summary lists each instruction's hottest lines with share bars, its top functions by self and inclusive cost, and its syscalls with their call sites. Recordings that followed the same path are reported once, and each profile is named after the instruction whose discriminator it loaded.
- A self-contained HTML report at `<target>/pina/trace/<program>.html` adds an instruction picker, a zoomable icicle chart, and the sampled source files annotated with per-line cost. It loads nothing from the network and works in light and dark mode.
- `--json` emits a versioned camelCase document (`schemaVersion: 1`), and `--folded` emits folded stacks for speedscope, inferno, or `flamegraph.pl`.
- The traced build is compared with the release build, and a warning reports how many instruction slots debug information changed.
- The program's `mollusk-svm` dev-dependency must enable `register-tracing`. When no trace is recorded, the error prints the exact dependency line for the program's manifest.

Syscall charges are made separately by the runtime and are not part of a trace, so syscalls are listed by name and invocation count but their charges are not included.

`pina_profile` gains the `trace`, `dwarf`, `syscalls`, `trace_report`, and `trace_output` modules that implement the analysis, and `ProfileError::DebugBuildMismatch` for an unstripped build whose `.text` differs from the executable it should describe. The counter example enables `register-tracing` so `pina profile trace --project examples/counter_program` works in the repository.

### Fixes

#### Shrink PDA-creation seed and signer arrays

_Packages:_ 🟢 _pina_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #556](https://github.com/pina-rs/pina/pull/556)

The PDA-creation CPI spine built three fixed-capacity stack arrays for every account it created: 16 derivation seeds, 16 signer seeds, and 16 signers. Only the first `seeds.len() + 1` seeds and `signers.len() + 1` signers are ever read, but safe Rust must initialize every slot, and because each array escapes to a syscall LLVM cannot remove the stores to the unread slots. `combine_seeds_with_bump` also returned its 16-seed array by value, adding a 256-byte copy.

The spine now picks the smallest seed capacity — 4, 8, or 16 — that holds the seeds plus the bump. Every `#[pda]`-generated seed array has a compile-time length, so only one capacity survives inlining. When the builder receives no extra signers, the target's signer is passed on its own and the 16-signer array is never built. `CompactCreationTarget::allocate_zeroed`, which is deliberately outlined and shared by compact accounts with different seed counts, keeps one full-capacity copy rather than three.

Validation, error values, and error order are unchanged: the signer-count and seed-count checks run first on every entry, the derived address is compared before any CPI, and the same system-program instructions are issued with the same signer seeds. `combine_seeds_with_bump` keeps its public signature.

Measured with the framework-comparison profile and verifier, the counter fixture fell from 11,400 to 10,456 bytes and its `initialize` from 3,203 to 3,079 compute units. Among the examples, `multisig_program` fell by 1,608 bytes, `staking_rewards_program` by 976, `counter_program` by 864, `vesting_program` by 808, and `escrow_program` by 776.

#### Size the entrypoint account array by each route's limit

_Packages:_ 🟢 _pina_, 🟢 _pina_macros_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #575](https://github.com/pina-rs/pina/pull/575)

`ENTRYPOINT_ACCOUNT_CAPACITY` is new in this release. As first merged, it was derived from each route's `ACCOUNT_BOUND`, which counts a `#[pina(remaining)]` slice as one slot. A route with one positional account and a trailing slice got a capacity of three, so an instruction sent five accounts ran with only two in the slice, and a writable account duplicated past the third slot was never compared against. No published version generated the constant, so this corrects the capacity before it ships.

`ParseAccounts::ACCOUNT_LIMIT` now declares the most accounts a parser can accept: `#[derive(Accounts)]` counts positional and optional fields plus nested limits, and declares `UNBOUNDED` for a struct with a trailing slice, directly or through a nested group. Hand-written parsers default to `UNBOUNDED`. The capacity is one more than the largest limit, or the transaction maximum when any route is unbounded. `ACCOUNT_BOUND` and `MAX_INSTRUCTION_ACCOUNTS` keep counting declared slots.

The reserved `Migrate` route now reads only its declared slots and fails with `TooManyAccountKeys` when an account follows the last one, so its slot count is a limit too. Before, `MigrateContext` validated accounts past the slots only when the entrypoint array happened to hold them. Omitted trailing slots still migrate only the accounts that are present.

#### Keep address-check errors visible to the entrypoint

_Packages:_ 🟢 _pina_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #566](https://github.com/pina-rs/pina/pull/566)

`assert_address` reached the entrypoint through `validate_address`, which LLVM kept out of line because the program and sysvar checks share it. An out-of-line function returns its `ProgramResult` through memory, so neither the caller nor the entrypoint's inline error conversion could see which error it carried. The address comparison and its failure log now live in one out-of-line helper that returns `bool`, and `validate_address` and `assert_address` are always inlined, so every call site returns `InvalidAccountData` as a constant while sharing one copy of the comparison.

Measured across the examples: 14 programs smaller (−8 to −664 bytes, `role_registry_program` −664, `vesting_program` −528, `multisig_program` −448), 12 unchanged, and `privacy_pool_program` +184. The counter comparison fixture fell from 8,712 to 8,632 bytes, 64 under Anchor v2. Behavior is unchanged: the same checks run in the same order, fail with the same error, and log the same message.

#### Convert entrypoint errors inline

_Packages:_ 🟢 _pina_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #558](https://github.com/pina-rs/pina/pull/558)

`nostd_entrypoint!` and `nostd_entrypoint_alloc!` now declare pina's own `entrypoint` instead of expanding `pinocchio::program_entrypoint!`. Accounts are still deserialized by `pinocchio::entrypoint::deserialize`, with the same account array and the same safety contract; the only difference is how the result becomes the runtime's `u64` status. Pinocchio converts the `ProgramError` in an `#[inline(never)]` function, an 864-byte comparison tree that every program carries even when each error it returns is a constant. Pina converts it inline, so an error returned by value folds to its status code where it is returned, and the tree is only emitted for errors the compiler cannot see through, such as those from outlined helpers and CPIs.

Status codes are unchanged: a new test runs the entrypoint over loader-format input for every `ProgramError` variant and compares each status with `u64::from`, and further tests cover skipped accounts past the array and duplicate slots. Those tests also run under Miri in `test:miri`.

Measured with the framework-comparison profile on top of the entrypoint account capacity: the hello fixture fell from 2,944 to 2,088 bytes and the counter fixture from 9,416 to 9,304, with no compute-unit increase. Among the examples, `escrow_program` fell by 1,048 bytes, `staking_rewards_program` by 432, `counter_program` by 368, and `multisig_program` by 48.

#### Upgrade pinapod to 0.4.5

_Packages:_ 🟢 _pina_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #553](https://github.com/pina-rs/pina/pull/553)

Bump the workspace `pinapod` dependency from 0.4.4 to 0.4.5 and refresh the root, `pina_fuzz`, and `pina_fuzz/fuzz` lock files. No pina source changes are required — pina re-exports and type-mentions the pinapod API, and 0.4.5 adds no public API and changes no wire format.

The release closes a declaration-versus-layout divergence. A compact field declared as an array of explicit-prefix containers, such as `[PodString<8, 3>; 4]`, previously skipped the prefix-width check: validation descended through generic arguments but never through array elements, so the element-wise mapping silently re-encoded the field with the default one-byte prefix and the account compiled with a different wire layout than the schema declared. The runtime still validated whatever bytes the rewritten type produced, so this was never memory-unsound, but a client generated from the declared schema would disagree with the on-chain bytes. The declaration is now a compile error, and the descent covers `Option<[PodVec<u8, 8, 0>; 2]>` and parenthesized spellings while explicit widths inside an array remain accepted.

The same release trims compact-enum validation and documents the generated surface. The commit-entry check no longer interprets a variant's fixed payload, because relocation consumes only the payload's compile-time range; the semantic half stays in `validate` and every value-exposing boundary. The dead tag-size guard after the storage-length check is gone, compact-enum support helpers carry `#[inline(always)]` like their compact-struct counterparts, the compact `Ref` accessors and `Mut` setters carry `#[inline]`, staged vector setters route through `ZcValidate::validate_slice`, and the generated compact `Ref`/`Mut`/`Patch` surface now emits rustdoc — the one visible change in `tests/expand/pda.expanded.rs`, alongside the setter's `validate_slice` call.

Measured through this repository's instruction compute-unit harness against the 0.4.4 pina pins today, all 100 example instruction cases are compute-unit identical and 23 of 28 SBF artifacts are byte-identical; the five that differ in content measure the same. Wire format, validation order, error variants, and error precedence are unchanged.

#### Stop logging failure messages that restate the error

_Packages:_ 🟢 _pina_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #559](https://github.com/pina-rs/pina/pull/559)

Five of pina's account validations logged a fixed message that only restated the error they return: a missing signature (`MissingRequiredSignature`), a wrong owner (`InvalidAccountOwner`), an account that is not empty (`AccountAlreadyInitialized`) or is empty (`UninitializedAccount`), and a fixed account of the wrong size (`InvalidAccountSize`). The runtime already reports each of those codes, and pina returns each of them for that one reason, so the message told a client nothing new. It still cost deployed size at every inlined validation site, because a logging branch cannot be merged with the other failures that return the same code.

Default builds no longer log these messages. With `verbose-logs`, they are logged as before, together with the address detail and caller location. Messages that tell apart the causes of a shared code are unchanged and still logged by default: the several reasons for `InvalidAccountData`, the causes of `InvalidSeeds`, and `account has an invalid discriminator`, which distinguishes an account discriminator from an instruction discriminator returning the same `InvalidDiscriminator`. Error values and error order are unchanged.

Measured with the framework-comparison profile on top of the inline entrypoint error conversion: the hello fixture fell from 2,088 to 1,984 bytes and the counter fixture from 9,304 to 8,712. Among the examples, `multisig_program` fell by 2,968 bytes, `staking_rewards_program` by 1,632, `escrow_program` by 1,000, `counter_program` by 680, and `hello_solana_program` by 104.

#### Check PDA creation targets with sha256

_Packages:_ 🟢 _pina_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #573](https://github.com/pina-rs/pina/pull/573)

The PDA creation builders checked the target account's address with the `sol_create_program_address` syscall before the create-account CPI, about 1,500 compute units per creation. They now hash the seeds, bump, owner, and PDA marker with `sha256` and compare, which took the counter comparison fixture's `initialize` from 3,073 to 1,713 compute units.

The hash skips only the ed25519 curve check, and the runtime repeats it: the allocation signs for the target through `invoke_signed` with the same seeds and bump, and the runtime refuses to sign for an on-curve address. `counter_program`'s Surfpool suite now proves it with a bump whose derived address is on the curve, which fails with "Could not create program address with signer seeds" and creates nothing. A mismatched address, or a seed longer than `MAX_SEED_LEN`, still fails the builder's own check with `InvalidSeeds`.

`pina` now depends on `solana-sha256-hasher` directly for the variable-length hash, with the same target-specific features `solana-address` already enables.

#### Sync the bundled `pina docs` topics with their templates

_Packages:_ 🟢 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #589](https://github.com/pina-rs/pina/pull/589)

`pina docs pina-idl` and `pina docs pina-overview` printed hand-maintained copies of the repository templates, and the copies had fallen behind. Both topics are now mdt consumers of `templates/*.t.md`, as `pina-validation` already was, so `docs:check` fails when a bundled topic and its template disagree and `fix:format` rewrites it.

`pina docs pina-idl` now:

- lists generated dispatch from an `#[discriminator(entrypoint)]` enum and no longer advertises the `Accounts::try_from(accounts)` arm, which `#[derive(Accounts)]` stopped generating
- documents `#[pina(validate(...))]` as a source of signer, writable, and default-account metadata, alongside the direct `assert_*()` chains
- names an `#[discriminator(entrypoint)]` enum in the ambiguous-input rule
- describes the current `test:idl` contract, including the CPI, Rust CLI, and Dart clients
- includes the on-chain IDL lifecycle (`pina idl fetch`, `diff`, and `publish`)
- states that the migration version envelope never accepts `u64`

`pina docs pina-overview` now:

- lists the `verbose-logs` and `validation` features, and describes `logs` as static logging
- describes `PodF32` and `PodF64`
- replaces the guidance to keep `assert_writable()` on `&mut AccountView`, to call `assert_empty()` before initialization, and to use `assert_type::<T>()` against type cosplay with the current writable-slot, typed creation builder, and typed loader guidance
- adds the stored-bump and checked PDA loader guidance and the `CreateProgramAccountWithUncheckedBump` caveat
- names `load_checked_pda` and `load_checked_pda_mut` for fixed PDAs an untrusted caller selects, and `invoke_with_bump` and `invoke_signed_with_bump` for accounts that store their own bump (the repository readme and the mdBook security chapter gain the same two points)

Both topics gain a title and section headings.

The `pina profile compare` summary existed only in the bundled copy. It moves into the shared `pinaProfileDescription` template, so the repository readme and the mdBook `crates-and-features` chapter now carry it too.

#### Make fresh `pina init` projects and `pina deploy` work

_Packages:_ 🟢 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #555](https://github.com/pina-rs/pina/pull/555)

- `pina init` scaffolded a nightly no Pina release ships lint drivers for, so `pina lint` could never succeed on a new project. The scaffold now pins the workspace toolchain (with `clippy`), and a test keeps the two in step.
- TypeScript and Dart generation failed in any project without a local `codama` install, because the stdin render script could not resolve `npx -p` packages. It now loads the pinned packages from the `npx`/`pnpm dlx` install.
- Freshly scaffolded Rust, CPI, and `cli-rust` clients inherited dependencies from a workspace a `pina init` project does not have, so they failed to parse. Outside a workspace that declares `pina`, their manifests now name concrete, tested versions and their own `[workspace]`. The program scaffold itself no longer declares a `[workspace]` table, so it can live inside an existing workspace.
- `pina init` rejects names Cargo or Rust cannot use (a leading digit or `-`, Rust keywords, more than 64 characters), prints `pina keys new` in its next steps, and warns about the git-ignored program keypair. `pina doctor` and `pina migrations create` warn while `declare_id!` is still the shared placeholder. The scaffold's Surfpool test no longer has doubled braces.
- `pina deploy` discards the pending publication it just wrote when the deploy program never started (a program whose exit could not be observed keeps it), so a missing `solana` no longer forces `--abandon` to freeze draft versions. The input snapshot directory is owner-only, a mistyped cluster name lists the accepted names, and the plan warns when the program keypair is also the upgrade authority or the artifact is not an ELF file.
- `pina keys sync` names `pina keys new` when no keypair exists, the `--build-driver` failure no longer prints an invalid `rustup --toolchain` argument, and `pina verify submit`/`status --help` and several migration error messages no longer carry stray tabs and backslashes.
- The repository's rustfmt configuration no longer sets `format_strings`. It split long string literals in the middle of escape sequences, which corrupted several help texts and error messages and made one test's source rewrite a silent no-op. Existing code is unaffected; generated Rust clients now keep long string literals on one line.

#### Accept macOS system path aliases in link checks

_Packages:_ 🟢 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #563](https://github.com/pina-rs/pina/pull/563)

`pina keys new`, `pina profile --output`, migration storage, and generated-client output checks no longer refuse paths that pass through a root-owned system alias directly below the filesystem root, such as macOS's `/tmp` and `/var` links into `/private`. Keypair generation for a project under `/tmp`, or in any macOS temporary directory, previously failed with `refusing non-regular, symbolic-link, or reparse-point destination`.

Every other symbolic link or reparse point in a destination path is still refused, whoever owns it. Generated-client output checks, and keypair checks since #564, trusted any root-owned link at any depth, so a command running as root trusted a project's own committed links; they now apply the same stricter rule.

#### Judge instruction process compatibility on wire facts only

_Packages:_ 🟢 _pina_cli_, ⚪ _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #597](https://github.com/pina-rs/pina/pull/597) · _Related issues:_ [#592](https://github.com/pina-rs/pina/issues/592)

Each recorded instruction account slot holds four wire facts, `name`, `writable`, `signer`, and `optional`, and two client hints, `defaultValue` (the known address generated clients fill in) and `pda`. Compatibility compared all six, so a change that only affected what generated clients fill in looked like a broken account list. A published instruction refuses any change to an existing slot, so improving the IDL extractor's PDA or known-address detection could leave a program unable to pass `pina migrations check` or generate its IDL, with neither the program nor any request changed.

Compatibility now compares wire facts only:

- `pina_abi` adds `ProcessAccount::same_wire` and `ProcessContract::same_wire`. `classify_process_transition` uses them, so a hint-only difference is `Unchanged` and appending optional slots still counts as `AppendOptional` when the existing slots differ only in hints. Every name, signer, writable, or optional change, reorder, removal, or new required slot still fails.
- `pina migrations create`, `check`, `status`, and IDL generation compare a recorded snapshot with source the same way. A hint-only change is not drift, consumes no version, and does not rewrite the manifest: the recorded hints are carried forward until a wire change rewrites the draft or appends a version.

Nothing in the document format changes, and no stored hash moves. Publication receipts pin only `schemaSha256` and `transitionSha256`, and neither covers a process hint. See ADR 0012 for the reasoning and the alternatives considered.

The agent skill's migrations reference (`pina_skill`) states the same rule: `defaultValue` and `pda` are client hints that never block a published instruction.

#### Read accounts from hand-written versioned dispatch

_Packages:_ 🟢 _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #585](https://github.com/pina-rs/pina/pull/585)

`pina idl`, `pina generate`, and `pina migrations create` described an instruction as taking no accounts when a hand-written dispatcher routed it through the generated `process_versioned`, the form the migration guide gives for an instruction that keeps its envelope:

```rust,ignore
WalkInstruction::Update => UpdateInstruction::process_versioned(
	UpdateAccounts::try_from((program_id, accounts))?,
	data,
),
```

The extractor read the accounts struct only from the receiver of `.process(data)`. Every generated client then sent the instruction with no accounts, which the program rejects with `NotEnoughAccountKeys`, and `pina migrations create` recorded the empty account list as the instruction's process, which a published history refuses to correct.

The extractor now reads the `Accounts::try_from((program_id, accounts))` conversion wherever an arm performs it, including when the parsed accounts are bound to a local first. An arm that converts into two different structs has no single account layout and is still emitted without accounts. Programs routed by `#[discriminator(entrypoint)]` were not affected.

A program that already recorded an instruction this way should run `pina migrations create` after upgrading: an unpublished history is re-recorded with its accounts.

#### Distrust root-owned project symlinks in renderers

_Packages:_ 🟢 _pina_cli_renderer_, 🟢 _pina_codama_renderer_, 🟢 _pina_cpi_renderer_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #565](https://github.com/pina-rs/pina/pull/565)

The CLI, CPI, and Codama renderers trusted any root-owned symbolic link while validating output path components. When a renderer runs as root (Docker containers, many CI images) every file a checkout creates is root-owned, so a symlink committed to the project, such as `clients -> /elsewhere`, passed the check and redirected generated output.

Every link or reparse point is now untrusted except a root-owned link directly below the filesystem root, such as macOS's `/var` and `/tmp` or a merged-`/usr` system's `/bin` and `/lib`. Only root can create an entry at that depth, and no project tree lives there. This matches the rule `pina_cli` applies to the paths it publishes.

#### Update the skill with the round-four evaluation findings

_Packages:_ 🟢 _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #555](https://github.com/pina-rs/pina/pull/555) · _Related issues:_ [#569](https://github.com/pina-rs/pina/issues/569), [#571](https://github.com/pina-rs/pina/issues/571)

The setup sequence now runs `pina keys new` and `pina migrations create` before building, and its example dispatch uses the `try_from((program_id, accounts))` form the accounts derive implements. The migrations reference documents stale manual bodies, `--manual` conversion, the refusal of unpinned receipts and the `--pin-legacy` repair for ABI 0.20 ledgers, program-ID rebinding, the envelope-free build a missing manifest allows, and the `--auto` and `--version-type` flags that record the migration policy in the manifest now that `pina.toml` holds none, and it corrects two claims: `create` never writes `[migrations.answers]`, and reordering or widening fields is manual. The CLI reference gains a "Using generated clients safely" section on owner checks, event attribution, trailing bytes, and writable flags, plus deploy caveats for loopback tunnels and snapshot paths. The testing reference drops the unconfigured `bpfel-unknown-none` build and the Mollusk claim.

### Documentation

- **Document recovery from invalid PDA creation bumps.** Explain that noncanonical and unchecked PDA creation aborts execution when the runtime rejects an on-curve signer address. Callers that need to catch an invalid bump and continue can preflight the seeds, including the bump, with `create_program_address`. The fast default creation path and its compute-unit savings remain unchanged. _Packages:_ ⚪ _pina_ _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #579](https://github.com/pina-rs/pina/pull/579)

#### Describe ABI 0.21 in the docs and client tests

_Packages:_ ⚪ _pina_cpi_renderer_, ⚪ _pina_codama_nodes_, ⚪ _pina_test_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #568](https://github.com/pina-rs/pina/pull/568) · _Related issues:_ [#569](https://github.com/pina-rs/pina/issues/569), [#571](https://github.com/pina-rs/pina/issues/571)

- `pina_test::HistoricalEvent` and its readme say to decode a golden event with the generated client event for the version that emitted it (`<Event>V<n>` for an earlier version), because events are versioned rather than migrated.
- The CPI renderer's vesting snapshots and the `nodes-from-pina` generated-client tests expect instruction data without a version byte, matching the regenerated example clients.

### Testing

#### Isolate CLI test fixture commits from global git config

_Packages:_ ⚪ _pina_, ⚪ _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #570](https://github.com/pina-rs/pina/pull/570)

The verified-build tests in `crates/pina_cli/tests/project_commands.rs` commit a throwaway fixture repository. Those commits read the developer's global git config, so with `commit.gpgsign = true` every fixture commit was signed through the developer's gpg-agent. Under the parallel load of the pre-push gate the agent failed with `gpg: signing failed: Cannot allocate memory`, and the gate blocked the push while the same test passed on its own.

The fixture commands now run with `GIT_CONFIG_GLOBAL=/dev/null` and `GIT_CONFIG_NOSYSTEM=1`, so no global or system setting reaches them and a `--global` write fails instead of editing the developer's `~/.gitconfig`. The fixture keeps its own repository-local identity. `git_environment_isolation_preserves_external_config` now also injects a global and system config that signs through a failing program, and asserts the verified-build cases pass and leave that config unchanged. Removing either override makes it fail.

#### Write test executables without a Text file busy race

_Packages:_ ⚪ _pina_cli_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #601](https://github.com/pina-rs/pina/pull/601) · _Related issues:_ [#595](https://github.com/pina-rs/pina/issues/595)

`codama::tests::client_runner_reports_spawn_and_renderer_failures` failed intermittently on Linux CI: spawning its fake renderer returned `ETXTBSY` ("Text file busy"), so the error no longer contained the renderer's output. Linux refuses to `exec` a file that any process holds open for writing. The test wrote the script itself, and a concurrent `fork` on another test thread inherited the write descriptor until that child called `exec`, so the script could still have a writer when it ran. Every test that wrote a fake `node`, `npx`, `cargo`, `solana`, or verifier and then ran it shared the race, including the lint fixture that wrote to a staging file and renamed it, because the kernel checks the file rather than its name.

`crates/pina_cli/tests/support/mod.rs` now provides `write_executable`, which writes the script through a short-lived `/bin/sh`, so the test binary never holds a descriptor for the file. The unit tests include the same module, every fake executable in `pina_cli`'s tests goes through it, and the symlinked `tests/fixtures/shell-driver.sh` workaround it replaces is removed. The lint driver tests are unchanged: driver selection already retries a busy executable.

### Notes

#### Reformat with the dprint plugin migration

_Packages:_ ⚪ _pina_lints_, ⚪ _pina_macros_, ⚪ _pina_profile_, ⚪ _pina_sdk_ids_, ⚪ _pina_test_, ⚪ _pina_codama_nodes_, ⚪ _pina_codama_renderer_cpi_, ⚪ _pina_codama_renderer_cli_, ⚪ _pina_cli_npm_, ⚪ _pina_cli_darwin_arm64_, ⚪ _pina_cli_darwin_x64_, ⚪ _pina_cli_freebsd_x64_, ⚪ _pina_cli_linux_arm64_gnu_, ⚪ _pina_cli_linux_arm64_musl_, ⚪ _pina_cli_linux_x64_gnu_, ⚪ _pina_cli_linux_x64_musl_, ⚪ _pina_cli_win32_arm64_msvc_, ⚪ _pina_cli_win32_x64_msvc_, ⚪ _pina_skill_

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #569](https://github.com/pina-rs/pina/pull/569)

- The dprint plugin migration (npm references, newer plugin versions) reformats readmes, manifests, and generated package metadata across these packages. The changes are formatting only — no published behavior, API, or content changes — so they are recorded without a bump.

## [0.22.0](https://github.com/pina-rs/pina/releases/tag/v0.22.0) (2026-09-29)

Grouped release for `core`.

### Breaking Changes

#### Pin client generation to the Kit 8 toolchain

_Packages:_ 🔴 _pina_cli_, 🟢 _pina_codama_nodes_, 🟢 _pina_codama_renderer_cpi_, 🟢 _pina_codama_renderer_cli_

`CodamaError` gains the `StaleKitScaffold` variant (now carrying an `ecosystem` label and a string `minimum`), which is a breaking change for downstream exhaustive matches over the error enum.

The Dart scaffolds move the Solana Kit Dart packages to `">=0.10.0 <1.0.0"` — a range rather than a caret pin, so pre-1.0 minor releases flow in without regeneration — and raise their SDK floor to Dart 3.13, which the Kit 0.10 line requires. The fail-closed scaffold guard covers both ecosystems: it rejects a `@solana/kit` range or a `solana_kit_*` pubspec range (inline or nested `version:`) that provably cannot resolve what the generated sources compile against, judging ranges by what they can resolve so bounded and union ranges that reach the floor still pass.

The `npx` and `pnpm dlx` fallbacks installed `codama@1.10.1` with `@codama/renderers-js@2.3.1` and `codama-renderers-dart@0.5.5`, so every freshly scaffolded TypeScript client pinned `@solana/kit` to the Kit 7 line even though the workspace itself targets Kit 8. The pinned install specs move to `codama@1.11.0`, `@codama/renderers-js@2.5.0`, and `codama-renderers-dart@0.5.6`, the workspace's local renderer floors match, and all committed clients are regenerated from the Kit 8 renderer with their scaffolded manifests consciously aligned to the current ranges.

Because scaffolded manifests are never rewritten by later runs, a manifest created by an older renderer keeps its stale Kit pin forever while the regenerated sources around it move forward. Generation now fails closed when an existing scaffold pins a Kit version older than the generated sources require — `@solana/kit` for TypeScript, the `solana_kit_*` packages for Dart — naming the manifest and the range to update instead of leaving a client that cannot compile. `overwrite` mode remains the explicit way to start a scaffold over on the current ranges.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #533](https://github.com/pina-rs/pina/pull/533)

### Features

#### Spell value validation rules as comparisons

_Packages:_ 🟠 _pina_, 🟠 _pina_cli_, 🟠 _pina_macros_, ⚪ _pina_skill_

A value rule is now a comparison over the field's `value` or its `len`, so the annotation reads as the check it generates:

```rust
#[account(discriminator = Kind::State)]
struct Counter {
	#[pina(validate(value >= 1 && value <= 10, len <= 64, value != 0))]
	pub amount: u64,
}
```

This replaces the `min`/`max`/`min_len`/`max_len`/`exact_len` parameter spellings, which made the annotation read like an assignment to a name nothing ever assigns and left inclusive-versus-exclusive to a naming convention. Comparisons carry the direction in the operator, chain bounds into one rule (`100 < value <= u64::MAX`), and can express what the named bounds could not — `value != 0` for a declarative non-zero check.

##### The named bounds are deprecated, not removed

`min`, `max`, `min_len`, `max_len`, and `exact_len` still parse and generate the identical checks, so nothing breaks. Each one warns at the parameter the author wrote and names its replacement:

```text
warning: use of deprecated constant `_::PINA_DEPRECATED_VALIDATION_BOUND`: `min` is deprecated;
write the bound as a comparison, as in `value >= 1`
 --> src/lib.rs:8:22
  |
8 |     #[pina(validate(min = 1, max = 10))]
  |                      ^^^
```

`error = ERROR` keeps its spelling: it names the failure to raise, not a comparison. The warning is the ordinary `deprecated` lint, so `#[allow(deprecated)]` silences it and `-D warnings` fails on it. The check compiles to an empty const block and costs no compute units.

##### No compatibility effect

The IDL and migration manifests do not record value rules, and the checks the deprecated spellings generate are the same ones comparisons generate, so migrating an annotation changes nothing on the wire.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #537](https://github.com/pina-rs/pina/pull/537)

#### Serve the agent skill from the CLI, fix migration docs

_Packages:_ 🟠 _pina_cli_, 🟢 _pina_skill_

##### `pina skill`

The agent skill now ships inside the `pina` binary, so an agent holding only the toolkit can reach the same guidance a skill installation would give it:

```sh
pina skill                            # list the bundled topics
pina skill read pina                  # the entrypoint, raw Markdown on stdout
pina skill read migrations            # any reference, byte for byte
pina skill install --dir ~/.claude/skills/pina
```

`read` prints the document itself with no terminal rendering so agents can parse it; `install` writes the whole tree and refuses to replace an existing skill unless `--force` is passed. `pina --help` and `pina docs` advertise the command. The embedded documents are a committed copy of `packages/pina__skill` kept in step by `scripts/docs/sync-skill.mjs`; `verify:docs` fails when the copy drifts.

##### Skill corrections

The manual-transition ABI is now written down instead of left to be inferred: a transition's `data` includes the discriminator and version envelope while the offsets printed in a generated stub's comment block are payload relative, so a `u64` shown at `32..40` is `data[34..42]`. Compact contracts get their own `target_size`/`working_size` shape, `--envelope-ack` is covered, growth budgets are sized against a whole stale ladder, and `tests/abi_layout.rs` is documented as a generated drift gate that `pina migrations check` enforces.

`references/project-setup.md` no longer recommends `#![cfg_attr(not(test), no_std)]` — every program in this repository except the fuzzing-gated `migrations_program` writes plain `#![no_std]` and gates only a host `cdylib`'s `extern crate std` — and the retired integer manifest formats are replaced with the `abiVersion` string both documents carry.

An evaluation harness for the skill lives in `evals/pina-skill`; seventeen scenarios grade real changes to throwaway programs against the real CLI, and its `FINDINGS.md` records the measured result and its limits.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #538](https://github.com/pina-rs/pina/pull/538)

### Fixes

#### Slice PDA-creation seeds and signers with exclusive bounds

_Packages:_ 🟢 _pina_

The PDA-creation CPI spine assembled its derivation seeds, combined-seed signer, and signer list with inclusive ranges (`[a..=len]`). Every inclusive slice over a seed or signer array monomorphizes its own 216-byte `RangeInclusive<usize>::index` copy plus panic plumbing — three copies, roughly 1.3 KB of deployed text, in every program that creates a PDA through the checked or compact builders.

The spine now slices with exclusive bounds (`[a..len + 1]`, each guarded by the `len < MAX` check that already ran in the same function), which inline to a few instructions. Measured on the framework-comparison counter fixture with the exact comparison profile and proven by its verifier: the ELF shrinks 12,720 → 11,400 bytes (−10.4%) and `initialize` drops 3,295 → 3,203 compute units (−92) with byte-identical behavior; `increment` is unchanged. Behavior is identical because `[a..=len]` and `[a..len + 1]` denote the same half-open prefix; only the code shape changes.

The program-size guide documents the exclusive-bound shape for generated and user code, and the `pina_lean` comparison fixture — the measurement bed for ADR 0010's lean-entrypoint strategy — now combines this fix with a bounded entrypoint budget (`nostd_entrypoint!(process_instruction, 3)`) to measure the counter at 9,976 bytes (−21.6% from stock), 1,280 bytes from Anchor v2's 8,696 with the same account model and stricter validation.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #547](https://github.com/pina-rs/pina/pull/547) · _Related issues:_ [#544](https://github.com/pina-rs/pina/issues/544)

#### Emit instruction argument doc comments in the generated IDL

_Packages:_ 🟢 _pina_cli_, 🟢 _pina_cli_renderer_

`pina idl` parsed the `///` doc comments on `#[instruction(...)]` struct fields but dropped them when lowering each field into a Codama `instructionArgumentNode`, so every instruction argument was published with no docs. The generator now copies those comments onto the argument node, matching how account and event fields already carry their docs.

Generated clients pick the docs up on the next `pina generate`: the Rust, CPI, and TypeScript instruction data types gain doc comments on their argument fields, and the generated Rust, TypeScript, and Dart CLIs show the doc text as each argument's `--help` description instead of the bare argument name. Regenerate your IDL and clients after upgrading to pick them up.

Because those docs are copied verbatim from the program source, an intra-doc link such as ``[`KIND_VAULT`]`` resolves in the program crate but not in the generated Rust CLI. The CLI renderer now allows `rustdoc::broken_intra_doc_links` in its generated files, as the CPI renderer already does, so documenting the CLI with `-D warnings` keeps passing.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #536](https://github.com/pina-rs/pina/pull/536)

### Testing

#### Widen the headroom in the bounded-capture timing assertion

_Packages:_ ⚪ _pina_, ⚪ _pina_cli_

`doctor::tests::command_capture_bounds_pipes_held_by_descendants` asserts that a capture returns before it would have waited out the descendant holding the inherited pipes. It proved the bound with a 100 ms deadline, a descendant sleeping 500 ms, and a ceiling of 400 ms on the whole call, which leaves 300 ms for the process spawn the capture also pays for. A Windows runner took longer than that to start the test binary, so the job failed on `main` while the identical tree passed the same job on the pull request.

The descendant now sleeps 2 s and the ceiling is 1 s, so the assertion still separates a bounded capture from one that waited the holder out — the 900 ms gap between them is what the check depends on — while leaving the spawn several hundred milliseconds of room. The deadline itself is unchanged at 100 ms, so nothing about the behavior under test is relaxed: mutating the capture to ignore its deadline still fails the assertion, which was verified by trying it.

The assertion message now reports the measured time, the ceiling, and the holder's sleep, so a future failure says which of the three moved.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #550](https://github.com/pina-rs/pina/pull/550) · _Related issues:_ [#300](https://github.com/pina-rs/pina/issues/300), [#548](https://github.com/pina-rs/pina/issues/548)

### Notes

#### Build every example program with fat link-time optimization

_Packages:_ ⚪ _pina_, ⚪ _pina_macros_, ⚪ _pina_test_

Every example program was built for SBF without link-time optimization, even those whose `crate-type = ["cdylib"]` allows it: the `cargo build-<program>` aliases and `scripts/build-runtime-compute-units.ts` never passed `--lto`, so the PR size benchmark recorded ELFs 12-37% larger than what `pina build` (which applies its `Production` profile) produces for the same program.

All 27 example programs now ship `crate-type = ["cdylib"]` only. Their `tests/surfpool` crates include the real source with `#[path = "../../../src/lib.rs"]` instead of depending on an rlib, mirroring each program's `pina` features in the harness manifest so the included source compiles identically; the twelve `tests/*.rs` integration tests that imported the program crate use the same include (re-exporting the program module at the test crate root where the program's submodules use `crate::` paths). Every build alias and every CU-measurement build passes `--lto`, and the example inventory derives the flag from each manifest (`ltoEligible`), so the benchmark always measures the artifact users actually deploy.

Measured on the same commit, same toolchain, three deterministic Surfpool runs each:

| Program         | Without LTO | With LTO | Δ size | Static CU Δ |
| --------------- | ----------- | -------- | ------ | ----------- |
| escrow          | 73,976      | 46,680   | −37%   | −34%        |
| staking-rewards | 87,264      | 59,120   | −32%   | −29%        |
| vesting         | 57,632      | 46,824   | −19%   | −14%        |
| multisig        | 195,752     | 166,792  | −15%   | −10%        |
| hello-solana    | 5,656       | 4,712    | −17%   | −18%        |

Runtime compute units do not regress: fat LTO's single codegen unit lets inlining collapse cross-crate glue that the unoptimized link kept as call sequences, so escrow's Make drops 29,535 → 29,105 CU and Take 32,230 → 31,658 CU. Every entrypoint frame stays within the 4 KB stack limit (deepest: vesting at 3,992; multisig sits exactly at 4,096 with no offset beyond it — its manifest documents the re-check rule for any future instruction growth, and its 17 Surfpool plus 38 e2e tests pass against the LTO ELF).

##### Share one allocation spine across creation builders

The compact and fixed-layout PDA creation builders duplicated their entire allocation sequence once per generic instantiation: seed marshalling, signer assembly, rent computation, and the system-program CPI — ~5 KB per copy, three copies in the multisig example alone. `CompactCreationTarget::allocate_zeroed` and `PdaCreationTarget::allocate` now carry that runtime-only spine as shared functions, leaving the generic half (patch commit, discriminator init) thin. Multisig's three `CreateCompactProgramAccountWithBump` instantiations dropped from 15,736 to 7,280 outlined bytes plus one 3,000-byte shared copy — 5,252 bytes gone. Each spine keeps the shape its users measured best with. The compact-creation spine (`allocate_zeroed`) stays a real outlined call — with no `inline` attribute, LLVM keeps it outside the generic instantiations, so multisig's three copies collapse into the single shared 3,000-byte function. The PDA-creation spine (`PdaCreationTarget::allocate`) carries `#[inline(always)]` instead, because a single-instantiation program has no duplicate to collapse and pays only the call boundary: outlining it measured +80 CU and +768 bytes on the counter fixture's `initialize`. After the split, the fixture measures exactly its previous 12,720 bytes and 3,295 CU, and the escrow Surfpool suite still passes 10/10 against the rebuilt artifact.

##### `#[path]` harnesses can expand migration-aware discriminators again

`verify_migration_contracts` resolved `migrations/manifest.json` from raw `CARGO_MANIFEST_DIR`, so a Surfpool harness that source-includes a cdylib-only program expanded the program's `#[discriminator]` with the harness's manifest directory and reported the program's declared migration ladder as missing — blocking the documented `#[path]` test pattern for every migration-aware program. It now uses `discover_program_dir()`, the same upward walk `#[account]` and the account ladder already use, so the manifest is found through the include just as it is through an rlib. The two unit tests and one trybuild fixture that asserted the old raw-path error now assert the unlocatable-manifest error the walk produces when no manifest exists anywhere above the expanding crate.

##### Privacy pool prover module compiles in source-including harnesses

The host-only `prover` module is gated on the `prover` cargo feature, which a source-including harness cannot enable _on the program_ (features belong to a dependency, and a cdylib-only program is not a dependency). The Surfpool harness now declares `prover` as one of its **own** features — a `#[path]` include resolves `cfg(feature = ...)` against the including crate, so the harness's feature opens the module — while carrying the `ark-*` crates the module imports as plain dependencies. The program's gate itself is unchanged (`all(feature = "prover", not(target_os = "solana"))`): admitting every `cfg(test)` build would break the program's own lib-test target, which compiles under default features where the optional `ark-*` dependencies are absent. The SBF artifact is unaffected (`not(target_os = "solana")` still excludes the module from every on-chain build), and the `[[test]] required-features` on the program's own e2e suite is unchanged.

##### Program self-tests moved beside the programs they pin

Converting the programs to cdylib-only left the workspace compute-unit harness (`tests/compute_units.rs`) linking against programs that no longer produce rlibs, so it now source-includes them with `#[path]` like the Surfpool harnesses. That exposed a rule the embedded `#[cfg(test)]` modules had been silently exempt from: their assertions pin enveloped codegen (envelope geometry, version bytes), and migration-aware codegen only expands when `migrations/manifest.json` is discoverable by walking up from the expanding crate — true for any crate inside the program's tree, false for a workspace-root harness. The programs' self-tests moved to `tests/` beside each program (migration-aware assertions to `tests/generated_views.rs` / `tests/self_checks.rs`, where the walk still finds the manifest); the account-realloc program's private-helper tests stayed in-crate because only the crate itself can reach those functions. The migrations program's exact runtime-CU snapshot moved to its own `tests/compute_units.rs` for the same reason, and the workspace harness now measures the four non-migration-aware programs. Every suite count is preserved: 18 migration-view tests, 13 counter, 22 profile, 11 realloc all run in their own packages.

Source-including the `pina_bpf_program` also pulled its artifact-inspection tests (`sbf_build_produces_artifact`, `sbf_build_artifact_is_elf`) into the Surfpool harness, where the performance workflow sweeps them with `--ignored` and places ELFs through the compute-unit manifest instead of `target/deploy`. `pina_test::benchmark_artifact` now resolves a program's recorded artifact from `PINA_CU_MANIFEST` — the same manifest `ProgramTest::start` already reads — and the tests consult it before the `pina test` pin and the conventional `target/deploy` walk.

The fuzz targets had the same dependency shape: `crates/pina_fuzz` depended on `counter_program`, `role_registry_program`, and `migrations_program` as rlibs, which cdylib-only programs no longer produce. Each program now carries a `fuzz/` re-export crate inside its own tree — the source include expands the migration-aware macros with the manifest found by the walk, and the rlib the wrapper produces carries the already-expanded codegen — and the fuzz targets depend on those (`migrations_program_fuzz` re-exports the program's `fuzzing` feature through its own, since an include resolves features against the including crate). The corpus and target set are unchanged; the smoke tier replays and fuzzes all three targets green.

##### Measured the entrypoint account budget and recorded the lean-entrypoint strategy

The framework-comparison fixtures never passed `nostd_entrypoint!` its second argument, so they carried pinocchio's unrolled 255-account deserializer for programs whose widest instruction uses three accounts. New `pina_lean` fixtures measure the bounded budget with the exact comparison profile and verifier: hello 4,680 → 2,736 bytes (−41.5%) at +6 CU, counter 12,720 → 11,680 (−8.2%) at +1/+4 CU. ADR 0010 (`docs/src/adrs/0010-lean-entrypoint-strategy.md`) records the full exploration — where the remaining bytes live (derive dispatch, the `RangeInclusive` envelope triplication, error conversion), what Quasar and Anchor v2 do differently (lazy per-arm account walking, 32-byte entrypoint stubs), and the phased decision: adopt the budget now, build the opt-in `lean_entrypoint!` dispatcher behind equivalence measurements, and keep pinocchio as a library. The program-size guide documents the budget lever with the measured table.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #544](https://github.com/pina-rs/pina/pull/544)

#### Bind privacy pool initialization to a bootstrap authority

_Packages:_ ⚪ _pina_

The pool's accounts are all singleton PDAs over fixed seeds, so `Initialize` was a one-time, winner-takes-all instruction: the first funded signer to call it became the permanent `PoolConfig.authority`, with no transfer or renounce path. That key installs the Groth16 verifying keys, rotates the disclosure committee, and registers compelled-disclosure requesters, so a front-running attacker could prove spends against keys they generated (or brick the pool for honest users) and turn the "governed, logged disclosure" guarantee into attacker-controlled surveillance over every honest deposit.

`Initialize` now requires the signer to be the committed `BOOTSTRAP_AUTHORITY`. The check is one 32-byte comparison against a constant before any CPI. A new adversarial Surfpool case proves it: against the unpatched program an unapproved first initializer succeeds and captures the config, and with the check it is refused with no state created. The example readme records the production guidance — generate the bootstrap authority off-circuit, commit only its public key, and initialize in the deployment ceremony.

The measured cost is ratcheted into `scripts/compute-unit-policy.json`: privacy pool `initialize` 49,265 (+20) and `requestDisclosure` 11,605 (+7). Every other instruction is byte-identical, including `deposit`, `withdraw`, and `transfer`.

#### Check the tier-1 disclosure deadline arithmetic

`RequestDisclosure` computed `now + window` unchecked. A wrapped deadline lands in the past and silently collapses the challenge window tier 1 exists to provide. The addition now goes through a checked `challenge_deadline` helper with boundary unit tests covering the exact limit and the refusal one second past it.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #534](https://github.com/pina-rs/pina/pull/534) · _Related issues:_ [#506](https://github.com/pina-rs/pina/issues/506), [#530](https://github.com/pina-rs/pina/issues/530)

#### Update the pinned toolchain and the classification gate

_Packages:_ ⚪ _pina_, ⚪ _pina_cli_, ⚪ _pina_macros_, ⚪ _pina_test_

The devenv inputs moved to a newer `ifiokjr-nixpkgs` revision, which advances the pinned `monochange` to 0.14.0, `mdt` to 0.9.5, and the rest of the nix-provided toolchain. `monochange/actions` moves back to v0.9.4 in the same change, because the CLI and the action read the same report and must move together.

`monochange 0.14.0` emits its change-classification report as `schema_version` `"0.2"` — a string — with `compatibility_impact`, the renamed `unmodeled` impact, `decision.release_impact`, and label-driven skipping. The v0.9.2 action pinned here earlier parses the integer `schemaVersion` that 0.13 emitted and rejects the new shape with "monochange did not return a supported change-classification report"; v0.9.4 is the first release that parses it. The two pins are a pair: bumping either alone breaks the `changeset-policy` job on the next pull request whose classification actually runs, which is why the earlier action-only bump was reverted in #546. `monochange check` passes against the existing `monochange.toml` unchanged; 0.14.0's new `[changesets.classification].skip_labels` default of `["release"]` means the release pull request is no longer classified, matching the existing `[changesets.affected].skip_labels` entry.

#### Repair the Kani toolchain link

`devenv.nix` linked Kani against `nightly-2025-11-21`, but the nixpkgs revision now ships Kani 0.68.0, whose release bundle was built against `nightly-2026-08-21` and resolves `librustc_driver` out of `$out/toolchain` at runtime. Every harness aborted before verification with `Library not loaded: librustc_driver-...dylib`. The link now uses 0.68.0's own toolchain, and the `kani (quick)` and `kani (compact layouts)` jobs pin 0.68.0 to match; `test:kani:quick` verifies 23 of 23 harnesses again.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #548](https://github.com/pina-rs/pina/pull/548) · _Related issues:_ [#543](https://github.com/pina-rs/pina/issues/543), [#546](https://github.com/pina-rs/pina/issues/546), [#547](https://github.com/pina-rs/pina/issues/547)

## [0.21.0](https://github.com/pina-rs/pina/releases/tag/v0.21.0) (2026-09-25)

Grouped release for `core`.

### Breaking Changes

#### Reject compact creation patches that store a different bump

_Packages:_ _pina_

`CreateCompactProgramAccountWithBump` validated its `bump` argument canonically but never checked the patch's own stored bump field, an independent value the patch writes into account state. A caller could pass the canonical bump while the patch stored a different one; the account was created, held rent, and could then only be loaded through the bump it actually stores — the stranded-rent failure mode the canonical loaders exist to prevent (#418).

The builder now reads the account's declared bump field back out of the committed data and returns `PinaProgramError::StoredBumpMismatch` (0xFFFF_FFF0) when it disagrees, clearing the account data like any other failed initialization. The read is a single byte load at a compile-time offset, not a validation pass: `#[pda(bump = ...)]` emits the new `PinaCompactStoredBump` trait as a const prefix sum of the preceding header fields' pod sizes — the same mapping the compact derive stores inline, and sound because the compact grammar already forbids inline fields after dynamic ones — so the check adds only the load and compare to the creation path. Measured against the base branch, the three multisig creation instructions each consume 5 fewer compute units (the folded check removed a redundant re-borrow), `account_realloc_program/initialize` consumes 5 more, and `compact_accounts_program/initialize` consumes 4 more; those two approved totals are ratcheted in `scripts/compute-unit-policy.json` for the stored-bump invariant.

`CreateCompactProgramAccountWithBump::invoke*` now requires `T: PinaCompactStoredBump`. A compact account without a declared bump field must add the declaration or move to `CreateCompactProgramAccount`, whose `invoke_with_bump` threads the derived bump into the patch by construction and is unaffected.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #496](https://github.com/pina-rs/pina/pull/496) · _Closed issues:_ [#418](https://github.com/pina-rs/pina/issues/418) · _Related issues:_ [#421](https://github.com/pina-rs/pina/issues/421)

#### Require post-CPI reloads for every token CPI destination

_Packages:_ _pina_lints_

`require_post_cpi_balance_reload` (deny by default) now checks destinations it used to ignore. It previously inspected only destinations whose name contained `vault`, `custody`, `reserve`, or `pool`. It now also rejects a balance snapshot of any `Transfer`, `TransferChecked`, `MintTo`, or `MintToChecked` destination — `user_stake_ata`, `treasury`, `fee_receiver`, whatever it is called — that is taken before the CPI and trusted after it. Programs that passed before can therefore fail to build. The diagnostic points at the stale use.

After the CPI, a _snapshot-derived_ value is a pre-CPI read of the destination, or any local, conversion (`as`, and integer `From`/`Into`/`TryFrom`/`TryInto`), or arithmetic result computed from one. It may appear only as:

1. one side of a comparison whose other side is a post-CPI reload (or a value derived from one) or a constant (`if after != before + 10`, `if prior == 0`);
2. the subtrahend of a subtraction-like operation (`-`, `checked_sub`, `saturating_sub`, `wrapping_sub`, `overflowing_sub`, in method or `u64::checked_sub(a, b)` form) whose minuend is a reload, or either side of `abs_diff`, which yields a delta; or
3. an operand of an addition-like operation whose other operand is such a delta (`before + (after - before)`, or `before.checked_add(delta)`).

The reload must follow the CPI and run on every path to the use. Every other appearance is a stale use:

- a call argument, a return value, a store, a tuple, a struct field, or an array element;
- an addition with a bare reload; and
- arithmetic that cancels the reload out (`before + after * 0`).

Uses the CPI cannot reach are accepted: the CPI is in a diverging block or a sibling branch.

Accounts are keyed by binding (never by name) plus full field path. Only these steps are looked through:

- `let` aliases, `&`, `*`, and `?`;
- Pina's token-view methods, and the token crates' `from_account_view`-style loaders;
- the `.base` field of a loaded Token-2022 view; and
- `Option`/`Result` pass-through adaptors, and Pina's `assert_*` checks.

Cursor methods (`Iterator::{next, nth}`, `DoubleEndedIterator::{next_back, nth_back}`, Pina's `AccountsCursor::next*`) get a key unique to their call site. Every other method with constant arguments, `&mut self` accessors included, is keyed by receiver, resolved method, and arguments. A `let` binding initialized from a non-cursor `&mut self` method call, such as a hand-written cursor's `take()`, is keyed by that call and its binding name, and the custody tier defers to the name-based verdict when such a binding is involved. So wrapper-typed fields, shadowed or pattern-bound locals, and successive iterator or cursor items never collapse together, while `ctx.vault_mut()` names one account on every call. Reads inside closures count for neither tier. Snapshots are followed through tuple destructuring, copies, and assignments.

Builders are recognised by their constructor's resolved return type and signature:

- The type name ends in the token instruction name (`SplTransfer` counts), and `Result<Builder, _>` is unwrapped.
- The constructor leads with reference parameters followed by an integer amount, and the decimals argument may be absent. A builder from a token crate needs three leading account parameters. One defined elsewhere needs four for a transfer (`from, mint, to, authority`), so a lamport transfer, which never names a mint, is not treated as a token transfer. Non-token types such as `AuthorityTransfer::new(config, new_authority, signer)` are ignored.
- The destination is located from the number of leading account parameters. This also brings the four-argument token-crate `Transfer::new` into the custody check.

The system program's builders are excluded by their defining crate. `invoke_with_unverified_program()` invocations are now associated with their builder. When the typed identity cannot name a custody destination or one of its reads, the custody tier falls back to the name-based check, so code it accepted is not newly rejected for that reason.

The static-`invoke()` exemption is wider in one respect. It previously matched only the non-generic spelling of the legacy builders, so the real generic `pinocchio_token` 0.7 builders invoked with `invoke()`/`invoke_signed()` into a custody account were flagged in practice. They are now exempt when the call's receiver has the full type of the constructed builder with the `pinocchio_token::TokenProgram` program parameter, because such a call can only target the legacy SPL Token program, which cannot charge a transfer fee. A wrapper's `invoke()`, an expression yielding a Token-2022 builder, and Pina's `token_2022` builder aliases stay covered.

`pina lint --explain require_post_cpi_balance_reload` and the lint reference describe the new contract.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #520](https://github.com/pina-rs/pina/pull/520) · _Closed issues:_ [#516](https://github.com/pina-rs/pina/issues/516) · _Related issues:_ [#515](https://github.com/pina-rs/pina/issues/515), [#517](https://github.com/pina-rs/pina/issues/517)

#### Fix zeroed-before-close help text and aliasing

_Packages:_ _pina_lints_

The lint told users to call `account.zeroed()?` before closing, but no `zeroed()` method exists in Pina or upstream, so following the lint's own advice produced a compile error. Its only accepted proof was a call to that nonexistent method on a receiver with the same text, so zeroing through an alias (`let a = &mut state; a.zeroed()?; state.close()?`) was flagged even though it names the same account, while unrelated receivers that collapse to the same text were accepted (#515).

The help text now points at the zeroing APIs Pina actually ships: `close_account_zeroed(&ID, recipient)` or the `CloseAccountZeroed` builder, which zero and close in one step and are never flagged, or — when the close must stay separate — `account.try_borrow_mut()?.fill(0);` before `close_with_recipient()` or `close()`. That separate step is accepted only as a `core` slice `fill(0)` over the whole buffer returned by `try_borrow_mut()?`, chained or through a `let` binding; partial fills, non-zero fills, and same-named methods are not proofs. No runtime API was added and no compute units change.

"Same account" is now decided by resolving both receivers to a local binding plus field path instead of comparing text. A `let` alias is followed only when its initializer is a plain place (`x`, `&mut x`, `&mut *x`, `*x`, `x.field`); a binding initialized by a call is its own account. Receivers reached through indexing or a method or function call, and bindings that are assigned, lent as a slot, or captured by a closure, have no identity. Mutably lending the account's place or anything it is reached through before the close voids the proof: a `&mut` borrow, a `ref mut` or default-binding pattern, a `&mut` argument, a `&mut self` method outside the account crates, or a closure capturing it mutably. Lending a sibling field does not. A lend or data borrow the lint cannot place is assumed to reach every account. The zeroing must also run on every path to the close, including past any `break` out of a loop or labeled block and outside a `let ... else` block, and stay the last write before it. Fully qualified closes (`AccountView::close(state)`) are checked like method calls. Every close the lint accepts is therefore preceded by a recognized zero fill of the same place, and every close `main` accepted after a `zeroed()` call is now flagged. Writes after the fill through trusted `pina`/`pinocchio`/`solana_account_view` methods (such as `as_account_mut()`), through a CPI, or through a separately obtained handle to the same account are documented limits.

This is a breaking change for a deny-by-default lint. Code that passed by calling a user-defined `zeroed()` before `close()` or `close_with_recipient()` now fails. So do the other closes the tightened rules no longer prove, such as a zeroing in one branch, a lend of the account between the zeroing and the close, or a close through an indexed receiver. Close with `close_account_zeroed()`, or clear the whole buffer with `account.try_borrow_mut()?.fill(0);` immediately before the close.

A user function that only shares a close name (`fn close(..)`) is still checked as a close, but it is not trusted: a `&mut` it receives is a lend to every other close.

The `CloseAccountWithRecipient` docs, the token-escrow tutorial, the close guidance, the `pina docs` overview, and `pina lint --explain require_zeroed_before_close` no longer mention `zeroed()`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #524](https://github.com/pina-rs/pina/pull/524) · _Closed issues:_ [#515](https://github.com/pina-rs/pina/issues/515)

#### Reject reserved-range `#[error]` discriminants

_Packages:_ _pina_macros_

Pina reserves the custom error codes `0xFFFF_0000..=0xFFFF_FFFF` for `PinaProgramError`, but nothing enforced it: a user `#[error]` enum could declare `SomethingFailed = 0xFFFF_FFF5` and compile, and clients then decoded that error as the framework's `MigrationBudgetExceeded`. The `#[error]` macro now emits a compile-time assertion for every variant, so a variant whose explicit, constant-expression, or implicit auto-incremented discriminant falls in the reserved range fails to build with an error that points at the variant:

```text
error[E0080]: evaluation panicked: error discriminant for `MyError::Boundary` is in the range 0xFFFF_0000..=0xFFFF_FFFF reserved for Pina's framework errors; use a value below 0xFFFF_0000
```

The boundary is exported as `pina::RESERVED_ERROR_CODE_START`, which the assertion reads. The check is a `const _` item, so it emits no code: compute units and program size are unchanged. An enum that already used a reserved code no longer compiles; move those variants below `0xFFFF_0000`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #525](https://github.com/pina-rs/pina/pull/525) · _Closed issues:_ [#514](https://github.com/pina-rs/pina/issues/514)

### Features

#### Add assert_stored_bump for one-parse PDA validation

_Packages:_ _pina_, _pina_lints_, _pina_macros_

`#[pda]` accounts gain an `assert_stored_bump` method: the identical single-derivation address check `assert_seeds` performs, but taking a bump value the handler already parsed from the account instead of re-parsing the account to read it again. A handler that captures its state's fields in one `as_account`/`with_compact_account` pass — the shape every value-moving handler uses, since the seeds it validates against come from the same parse — can now validate the PDA without paying for the account a second time.

The provenance is the contract, and it is enforced rather than assumed: `require_canonical_bump_before_pda_write` blesses `assert_stored_bump` only when the bump argument resolves, through alias chains, to a parse of the same account. A bump taken from instruction data, a literal, or a different account fails the lint, so the method name cannot be used to launder an attacker-chosen bump. Tuple destructures and field reads now keep their alias provenance through the lint's fact collector, so the common capture shape (`let (maker, seed, bump) = { let state = account.as_account()?; ... }`) is recognized.

Adopted in the four handlers whose seeds and bump come from one parse: vesting `Claim` and `Cancel`, escrow `Take` and `Cancel`, saving ~100 compute units per instruction (claim 20,642 to 20,544, cancel 27,722 to 27,624, take 32,354 to 32,254, escrow cancel 13,972 to 13,872) with the identical runtime check — proven by the foreign-vault and noncanonical-account adversarial suites, which still reject every substitution.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #505](https://github.com/pina-rs/pina/pull/505) · _Related issues:_ [#497](https://github.com/pina-rs/pina/issues/497), [#498](https://github.com/pina-rs/pina/issues/498)

#### Reject reserved-range `#[error]` discriminants

_Packages:_ _pina_

Pina reserves the custom error codes `0xFFFF_0000..=0xFFFF_FFFF` for `PinaProgramError`, but nothing enforced it: a user `#[error]` enum could declare `SomethingFailed = 0xFFFF_FFF5` and compile, and clients then decoded that error as the framework's `MigrationBudgetExceeded`. The `#[error]` macro now emits a compile-time assertion for every variant, so a variant whose explicit, constant-expression, or implicit auto-incremented discriminant falls in the reserved range fails to build with an error that points at the variant:

```text
error[E0080]: evaluation panicked: error discriminant for `MyError::Boundary` is in the range 0xFFFF_0000..=0xFFFF_FFFF reserved for Pina's framework errors; use a value below 0xFFFF_0000
```

The boundary is exported as `pina::RESERVED_ERROR_CODE_START`, which the assertion reads. The check is a `const _` item, so it emits no code: compute units and program size are unchanged. An enum that already used a reserved code no longer compiles; move those variants below `0xFFFF_0000`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #525](https://github.com/pina-rs/pina/pull/525) · _Closed issues:_ [#514](https://github.com/pina-rs/pina/issues/514)

#### Reject compact creation patches that store a different bump

_Packages:_ _pina_macros_

`CreateCompactProgramAccountWithBump` validated its `bump` argument canonically but never checked the patch's own stored bump field, an independent value the patch writes into account state. A caller could pass the canonical bump while the patch stored a different one; the account was created, held rent, and could then only be loaded through the bump it actually stores — the stranded-rent failure mode the canonical loaders exist to prevent (#418).

The builder now reads the account's declared bump field back out of the committed data and returns `PinaProgramError::StoredBumpMismatch` (0xFFFF_FFF0) when it disagrees, clearing the account data like any other failed initialization. The read is a single byte load at a compile-time offset, not a validation pass: `#[pda(bump = ...)]` emits the new `PinaCompactStoredBump` trait as a const prefix sum of the preceding header fields' pod sizes — the same mapping the compact derive stores inline, and sound because the compact grammar already forbids inline fields after dynamic ones — so the check adds only the load and compare to the creation path. Measured against the base branch, the three multisig creation instructions each consume 5 fewer compute units (the folded check removed a redundant re-borrow), `account_realloc_program/initialize` consumes 5 more, and `compact_accounts_program/initialize` consumes 4 more; those two approved totals are ratcheted in `scripts/compute-unit-policy.json` for the stored-bump invariant.

`CreateCompactProgramAccountWithBump::invoke*` now requires `T: PinaCompactStoredBump`. A compact account without a declared bump field must add the declaration or move to `CreateCompactProgramAccount`, whose `invoke_with_bump` threads the derived bump into the patch by construction and is unaffected.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #496](https://github.com/pina-rs/pina/pull/496) · _Closed issues:_ [#418](https://github.com/pina-rs/pina/issues/418) · _Related issues:_ [#421](https://github.com/pina-rs/pina/issues/421)

### Fixes

#### Compare cursor aliases by account identity

_Packages:_ _pina_

`AccountsCursor` alias checks now compare `AccountView`s instead of addresses. The entrypoint deserializer makes every duplicate slot a copy of the original view, so a single pointer comparison replaces the writable-flag load and 32-byte address comparison that `next_mut`, `next_mut_opt`, and `remaining_mut_distinct` performed for each slot they scanned. Across the example suite, 59 of 100 measured instructions got cheaper and none got more expensive, saving 969 compute units in total. Examples: privacy pool `initialize` went from 49,373 to 49,245, staking `deposit` from 24,927 to 24,874, and escrow `make` from 37,073 to 37,035.

The cursor documentation now states the alias rules, and tests pin them. Checks look forward: a mutable account must not reappear in a later slot. A readonly slot followed by a mutable slot for the same account is accepted, because an authority that signs readonly and also pays is one account that the runtime marks writable in both slots. When two fields must be distinct accounts, compare their addresses explicitly.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #526](https://github.com/pina-rs/pina/pull/526) · _Related issues:_ [#513](https://github.com/pina-rs/pina/issues/513)

#### take `fixed` from pinapod's re-export

_Packages:_ _pina_

The `fixed` feature carried a second exact pin of the `fixed` crate — `=1.30.0`, duplicated from `pinapod`'s workspace table and held in lockstep by hand, because the root manifest's comment warned that mixed `fixed` versions can never be allowed to coexist. Pinapod 0.4.4 made that duplication unnecessary: its `fixed` feature re-exports the pinned crate, and Pina's own `fixed` feature already forwarded to `pinapod/fixed`.

`pina::fixed` now forwards `pinapod::fixed`, and the `fixed`, workspace, and optional-dependency declarations are gone. The resolved crate is identical — the same 1.30.0 instance, so `pina::fixed` names the same types and every existing schema compiles unchanged — but the pin exists in exactly one place instead of two, and a future `fixed` bump is pinapod's change to make rather than a coordinated edit across both repositories.

The pinapod minimum moves to 0.4.4, the first release carrying the re-export.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #529](https://github.com/pina-rs/pina/pull/529)

#### Enforce the migration envelope in resizable updates

_Packages:_ _pina_

`UpdateResizableAccount` applied patches through a raw writer when the `validation` feature was off — the default feature set — so the preflight still checked the discriminator but never `require_current_migration_version` before bytes were written. A compact account holding a stale envelope (version `n`, layout `L_n`) could be patched as if its bytes were the current layout, silently corrupting state and leaving the stale version byte in place for the next read to replay.

Both the preflight and the write now route through the generated `T::updated_len`/`T::update`, which enforce the storage length, the discriminator, and the migration envelope before any byte changes, and write the current version afterwards. Only the application-level re-validation those methods append is feature-gated, so the check is now identical in every build. Behavior for current-envelope accounts is unchanged; 45 `cpi_helpers` tests pass with and without `validation`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #498](https://github.com/pina-rs/pina/pull/498)

#### Close live 2026-09-22 audit findings: runtime and CLI

_Packages:_ _pina_, _pina_cli_, _pina_codama_nodes_

`UpdateResizableAccount` now routes every feature combination through the generated account-level update contract, so a compact update on a stale migration envelope is refused — and the envelope advanced — even without the `validation` feature. The preflight-versus-commit length agreement is a release-mode error instead of a compiled-out `debug_assert`. `pinapod` moves to 0.4.4, the first release whose generated layouts fail closed on preflight-versus-commit length disagreement and which re-exports `fixed` itself.

`pina::pinapod` and `pina::fixed` (behind the `fixed` feature) re-export pinapod and its `fixed` carry-through, so consumers derive fixed-point schemas without adding either dependency. `security/regressions/sec33-downstream-reexport` proves the contract by building against `pina` alone.

The generated Codama node package's client contract test follows the retired example ABIs, so its assertions move with the instruction account lists.

`pina import` redacts URL query credentials and fragments from the echoed source, the persisted provenance README, and the import outcome. The exported verification transaction is no longer accepted by encoding and length alone: the payload must deserialize as a structurally valid Solana transaction (legacy or versioned) with in-range account indices and a non-empty instruction list before a byte is written.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #506](https://github.com/pina-rs/pina/pull/506) · _Related issues:_ [#501](https://github.com/pina-rs/pina/issues/501), [#502](https://github.com/pina-rs/pina/issues/502), [#503](https://github.com/pina-rs/pina/issues/503), [#504](https://github.com/pina-rs/pina/issues/504)

#### Close live 2026-09-22 audit example findings

_Packages:_ _pina_, _pina_cli_

The examples below ship with the workspace; their IDLs and generated clients are regenerated in the same change, so the release line records the ABI movement alongside the framework fixes.

Multisig: creation and config changes reject a nonzero proposal TTL at or below the timelock (it expires every proposal before its execution window can open); expired and stale proposals are permissionlessly closable with their rent refunded to the configured collector; spending-limit closures during config execution refund the configured rent collector instead of the executor-supplied rent payer; and member-tail shrinkage refunds the collector too — `commit_multisig` selects the resize rent account by direction, growth still charging the executing rent payer, so an executor cannot pocket a governed refund by roster reduction. The authority path (`ConfigAuthorityExecute`) gains the same validated `rent_collector` account the governed path has.

Staking: the pool tracks an `outstanding_rewards` liability counter — advanced by the index increment on `SetRewardIndex`, reduced by each payout on `Claim`, and holding banked pending rewards through withdrawals — and refuses an index update whose outstanding liability exceeds `u64` capacity or the canonical reward vault's balance. The vault now backs what is actually owed, so paid-out rewards stop reserving capacity and banked rewards keep reserving it; equal entitlements no longer depend on claim order. `InitializePool` rejects extended Token-2022 mints so no pool can be born without working exits.

Vesting: `Initialize` moves the full allocation from the admin's ATA into the vault in the same instruction (a schedule cannot exist unfunded) and rejects extended Token-2022 mints; `Cancel` settles nothing before the cliff (the beneficiary's pre-cliff entitlement is zero) and after it returns the vested-but-unclaimed entitlement to the beneficiary's ATA before any remainder returns to the administrator, bound to the stored owner and mint.

The measured cost of the fixes is ratcheted into `scripts/compute-unit-policy.json`: staking `claim` 18,956 (+71), `deposit` 25,224 (+297), `initializePool` 38,188 (+148), and a first `setRewardIndex` entry at 2,432 (the reserve gate's vault binding, derivation, and balance read); vesting `initialize` 27,946 (the funding CPI) and the static `vesting_program` total 6,788 (+693, +11.4%, mostly the atomic funding transfer and the Token-2022 admission checks). Every approved value is the deterministic Surfpool measurement of the final binary, reproduced locally and in CI. The multisig rows rise with the same review round: `configAuthorityExecute` 3,768 (+113, the collector account and its validation on the authority path), `configExecute` 13,772 (+72, shrink-direction selection and the governed refund binding), and `proposalClose` 4,060 (+57, collector address validation).

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #506](https://github.com/pina-rs/pina/pull/506) · _Related issues:_ [#501](https://github.com/pina-rs/pina/issues/501), [#502](https://github.com/pina-rs/pina/issues/502), [#503](https://github.com/pina-rs/pina/issues/503), [#504](https://github.com/pina-rs/pina/issues/504), [#506](https://github.com/pina-rs/pina/issues/506)

#### Report the resolved lint driver's own toolchain

_Packages:_ _pina_cli_

`pina doctor --json` reported `lintDriver.expectedToolchain` as the pinned nightly the shipped lints are developed against, even when a driver had resolved for a different negotiated toolchain. A cached, downloaded, or source-built driver exists for the active compiler revision by construction, so an otherwise healthy diagnostic looked mismatched and sent consumers toward unnecessary toolchain changes (#458).

The report now emits `lintDriver.resolvedToolchain`, naming the toolchain the resolved driver was actually built for: the active toolchain for a cached, downloaded, or source-built driver, the shipped nightly for a bundled one — which is honest even when it differs from the active compiler, because the load probe already proved the bundle compatible — and nothing for a `PINA_LINT_DRIVER_PATH` override or when no driver resolved. The `expectedToolchain` key keeps its name, value, and meaning.

Human output renames the `expected toolchain:` line to `shipped-lint toolchain:` so it states what the constant actually means rather than reading like a requirement on the project, and prints `resolved toolchain:` under the resolved driver.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #497](https://github.com/pina-rs/pina/pull/497) · _Closed issues:_ [#458](https://github.com/pina-rs/pina/issues/458)

#### Require post-CPI reloads for every token CPI destination

_Packages:_ _pina_cli_

`require_post_cpi_balance_reload` (deny by default) now checks destinations it used to ignore. It previously inspected only destinations whose name contained `vault`, `custody`, `reserve`, or `pool`. It now also rejects a balance snapshot of any `Transfer`, `TransferChecked`, `MintTo`, or `MintToChecked` destination — `user_stake_ata`, `treasury`, `fee_receiver`, whatever it is called — that is taken before the CPI and trusted after it. Programs that passed before can therefore fail to build. The diagnostic points at the stale use.

After the CPI, a _snapshot-derived_ value is a pre-CPI read of the destination, or any local, conversion (`as`, and integer `From`/`Into`/`TryFrom`/`TryInto`), or arithmetic result computed from one. It may appear only as:

1. one side of a comparison whose other side is a post-CPI reload (or a value derived from one) or a constant (`if after != before + 10`, `if prior == 0`);
2. the subtrahend of a subtraction-like operation (`-`, `checked_sub`, `saturating_sub`, `wrapping_sub`, `overflowing_sub`, in method or `u64::checked_sub(a, b)` form) whose minuend is a reload, or either side of `abs_diff`, which yields a delta; or
3. an operand of an addition-like operation whose other operand is such a delta (`before + (after - before)`, or `before.checked_add(delta)`).

The reload must follow the CPI and run on every path to the use. Every other appearance is a stale use:

- a call argument, a return value, a store, a tuple, a struct field, or an array element;
- an addition with a bare reload; and
- arithmetic that cancels the reload out (`before + after * 0`).

Uses the CPI cannot reach are accepted: the CPI is in a diverging block or a sibling branch.

Accounts are keyed by binding (never by name) plus full field path. Only these steps are looked through:

- `let` aliases, `&`, `*`, and `?`;
- Pina's token-view methods, and the token crates' `from_account_view`-style loaders;
- the `.base` field of a loaded Token-2022 view; and
- `Option`/`Result` pass-through adaptors, and Pina's `assert_*` checks.

Cursor methods (`Iterator::{next, nth}`, `DoubleEndedIterator::{next_back, nth_back}`, Pina's `AccountsCursor::next*`) get a key unique to their call site. Every other method with constant arguments, `&mut self` accessors included, is keyed by receiver, resolved method, and arguments. A `let` binding initialized from a non-cursor `&mut self` method call, such as a hand-written cursor's `take()`, is keyed by that call and its binding name, and the custody tier defers to the name-based verdict when such a binding is involved. So wrapper-typed fields, shadowed or pattern-bound locals, and successive iterator or cursor items never collapse together, while `ctx.vault_mut()` names one account on every call. Reads inside closures count for neither tier. Snapshots are followed through tuple destructuring, copies, and assignments.

Builders are recognised by their constructor's resolved return type and signature:

- The type name ends in the token instruction name (`SplTransfer` counts), and `Result<Builder, _>` is unwrapped.
- The constructor leads with reference parameters followed by an integer amount, and the decimals argument may be absent. A builder from a token crate needs three leading account parameters. One defined elsewhere needs four for a transfer (`from, mint, to, authority`), so a lamport transfer, which never names a mint, is not treated as a token transfer. Non-token types such as `AuthorityTransfer::new(config, new_authority, signer)` are ignored.
- The destination is located from the number of leading account parameters. This also brings the four-argument token-crate `Transfer::new` into the custody check.

The system program's builders are excluded by their defining crate. `invoke_with_unverified_program()` invocations are now associated with their builder. When the typed identity cannot name a custody destination or one of its reads, the custody tier falls back to the name-based check, so code it accepted is not newly rejected for that reason.

The static-`invoke()` exemption is wider in one respect. It previously matched only the non-generic spelling of the legacy builders, so the real generic `pinocchio_token` 0.7 builders invoked with `invoke()`/`invoke_signed()` into a custody account were flagged in practice. They are now exempt when the call's receiver has the full type of the constructed builder with the `pinocchio_token::TokenProgram` program parameter, because such a call can only target the legacy SPL Token program, which cannot charge a transfer fee. A wrapper's `invoke()`, an expression yielding a Token-2022 builder, and Pina's `token_2022` builder aliases stay covered.

`pina lint --explain require_post_cpi_balance_reload` and the lint reference describe the new contract.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #520](https://github.com/pina-rs/pina/pull/520) · _Closed issues:_ [#516](https://github.com/pina-rs/pina/issues/516) · _Related issues:_ [#515](https://github.com/pina-rs/pina/issues/515), [#517](https://github.com/pina-rs/pina/issues/517)

#### Require full-balance drain guards to behave like guards

_Packages:_ _pina_lints_

`require_guarded_full_balance_drain` no longer accepts a drain just because a guard-named call appears before it. A call now counts as the guard only when all of these hold:

- Its failure stops the handler. A `Result`/`Option` guard must be propagated with `?`, extracted with `unwrap()`/`expect()`, returned, or tested by a `match`, `if let`, or `let ... else`. Every arm that can receive the failure must return `Err`/`None`, return the scrutinee's own binding, or panic. Arms are read in order, so `_` after an unguarded `Err(_)` arm only sees success. Failure-preserving adapters are followed: `map_err`, `inspect_err`, `map`, `and_then`, `and`, `ok`, `ok_or`, `or(Err(..))`, a failing `or_else`, `clone()`, and `into()`/`From::from` into a `Result`. A conversion into `Option<Result<..>>` hides the failure and does not count. `guard() == Ok(..)` and `!=` are read with their polarity, and a guard-named unit method that panics on failure (an `assert!`-style guard) counts. Failing branches are recognized by their shape, so a tail `return Err(..)`, a `panic!`, `assert!`, or `return reject()` (a local helper that can only fail) counts.
- Polarity is checked. `if guard().is_ok() { return Ok(()) }`, `match guard() { Ok(()) => return Ok(()), Err(_) => {} }`, `let Err(()) = guard() else { return Ok(()) }`, and `assert_eq!(guard().is_err(), true)` no longer satisfy the lint. A branch that returns `Ok` is never a failure, including `if state.is_paused() { return Ok(()) }` in a handler.
- Its receiver or an argument is derived from a handler parameter. Zero-argument calls, literal-only calls, and literals routed through a local are rejected.
- Its name contains a pause or cap term, or it delegates to a named guard. A differently named local wrapper returning `Result`/`Option` counts when its body enforces a named guard in its outermost scope before any early success `return` or labeled `break`, up to three wrappers deep. Closures, fn pointers, generic callables, and `bool` wrappers never count. A generic wrapper is judged by the concrete impl its caller instantiates it with. Inside a wrapper, an unresolvable trait call or a `return` of a value the lint cannot see into is treated as unknown, never as a guard or a failure.
- It is not a constant success. A local callee that can only return a literal `Ok(..)`/`Some(..)` or `bool` literal, even through a `let` binding or behind an `if false` error branch, is not a guard.

Trait calls are judged by the implementation that runs, never by a default body the implementation overrides. The right operand of `&&`/`||` is now treated as conditional, so `bypass || { guard()?; true }` no longer gates a later drain. Plain-function guards such as `assert_within_cap(remaining)?` are recognized alongside method-call guards.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #522](https://github.com/pina-rs/pina/pull/522) · _Closed issues:_ [#517](https://github.com/pina-rs/pina/issues/517) · _Related issues:_ [#515](https://github.com/pina-rs/pina/issues/515), [#516](https://github.com/pina-rs/pina/issues/516)

#### Retry an aborted Surfpool start once with fresh ports

_Packages:_ _pina_test_

Surfpool's SDK picks each RPC port by binding `127.0.0.1:0` and releasing the listener before its runloop rebinds it, so an `OfflineSurfnet::start` (and therefore `ProgramTest::start`) could lose that port to another socket and abort with `Failed to start WebSocket RPC server: AddrInUse`. That failed the test that happened to start the instance, even though nothing about the program under test was wrong.

`OfflineSurfnet::start` now retries exactly once when the SDK reports an aborted runloop or a port-allocation failure. Both leave no running instance behind, and the next attempt draws fresh ports. The first failure is printed to stderr so flaky starts stay visible. Every other startup error, a second failure, and everything after startup (program deployment, transactions, assertions) are returned unchanged.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #521](https://github.com/pina-rs/pina/pull/521)

### Documentation

#### Fix zeroed-before-close help text and aliasing

_Packages:_ _pina_, _pina_cli_

The lint told users to call `account.zeroed()?` before closing, but no `zeroed()` method exists in Pina or upstream, so following the lint's own advice produced a compile error. Its only accepted proof was a call to that nonexistent method on a receiver with the same text, so zeroing through an alias (`let a = &mut state; a.zeroed()?; state.close()?`) was flagged even though it names the same account, while unrelated receivers that collapse to the same text were accepted (#515).

The help text now points at the zeroing APIs Pina actually ships: `close_account_zeroed(&ID, recipient)` or the `CloseAccountZeroed` builder, which zero and close in one step and are never flagged, or — when the close must stay separate — `account.try_borrow_mut()?.fill(0);` before `close_with_recipient()` or `close()`. That separate step is accepted only as a `core` slice `fill(0)` over the whole buffer returned by `try_borrow_mut()?`, chained or through a `let` binding; partial fills, non-zero fills, and same-named methods are not proofs. No runtime API was added and no compute units change.

"Same account" is now decided by resolving both receivers to a local binding plus field path instead of comparing text. A `let` alias is followed only when its initializer is a plain place (`x`, `&mut x`, `&mut *x`, `*x`, `x.field`); a binding initialized by a call is its own account. Receivers reached through indexing or a method or function call, and bindings that are assigned, lent as a slot, or captured by a closure, have no identity. Mutably lending the account's place or anything it is reached through before the close voids the proof: a `&mut` borrow, a `ref mut` or default-binding pattern, a `&mut` argument, a `&mut self` method outside the account crates, or a closure capturing it mutably. Lending a sibling field does not. A lend or data borrow the lint cannot place is assumed to reach every account. The zeroing must also run on every path to the close, including past any `break` out of a loop or labeled block and outside a `let ... else` block, and stay the last write before it. Fully qualified closes (`AccountView::close(state)`) are checked like method calls. Every close the lint accepts is therefore preceded by a recognized zero fill of the same place, and every close `main` accepted after a `zeroed()` call is now flagged. Writes after the fill through trusted `pina`/`pinocchio`/`solana_account_view` methods (such as `as_account_mut()`), through a CPI, or through a separately obtained handle to the same account are documented limits.

This is a breaking change for a deny-by-default lint. Code that passed by calling a user-defined `zeroed()` before `close()` or `close_with_recipient()` now fails. So do the other closes the tightened rules no longer prove, such as a zeroing in one branch, a lend of the account between the zeroing and the close, or a close through an indexed receiver. Close with `close_account_zeroed()`, or clear the whole buffer with `account.try_borrow_mut()?.fill(0);` immediately before the close.

A user function that only shares a close name (`fn close(..)`) is still checked as a close, but it is not trusted: a `&mut` it receives is a lend to every other close.

The `CloseAccountWithRecipient` docs, the token-escrow tutorial, the close guidance, the `pina docs` overview, and `pina lint --explain require_zeroed_before_close` no longer mention `zeroed()`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #524](https://github.com/pina-rs/pina/pull/524) · _Closed issues:_ [#515](https://github.com/pina-rs/pina/issues/515)

#### Require full-balance drain guards to behave like guards

_Packages:_ _pina_cli_

`require_guarded_full_balance_drain` no longer accepts a drain just because a guard-named call appears before it. A call now counts as the guard only when all of these hold:

- Its failure stops the handler. A `Result`/`Option` guard must be propagated with `?`, extracted with `unwrap()`/`expect()`, returned, or tested by a `match`, `if let`, or `let ... else`. Every arm that can receive the failure must return `Err`/`None`, return the scrutinee's own binding, or panic. Arms are read in order, so `_` after an unguarded `Err(_)` arm only sees success. Failure-preserving adapters are followed: `map_err`, `inspect_err`, `map`, `and_then`, `and`, `ok`, `ok_or`, `or(Err(..))`, a failing `or_else`, `clone()`, and `into()`/`From::from` into a `Result`. A conversion into `Option<Result<..>>` hides the failure and does not count. `guard() == Ok(..)` and `!=` are read with their polarity, and a guard-named unit method that panics on failure (an `assert!`-style guard) counts. Failing branches are recognized by their shape, so a tail `return Err(..)`, a `panic!`, `assert!`, or `return reject()` (a local helper that can only fail) counts.
- Polarity is checked. `if guard().is_ok() { return Ok(()) }`, `match guard() { Ok(()) => return Ok(()), Err(_) => {} }`, `let Err(()) = guard() else { return Ok(()) }`, and `assert_eq!(guard().is_err(), true)` no longer satisfy the lint. A branch that returns `Ok` is never a failure, including `if state.is_paused() { return Ok(()) }` in a handler.
- Its receiver or an argument is derived from a handler parameter. Zero-argument calls, literal-only calls, and literals routed through a local are rejected.
- Its name contains a pause or cap term, or it delegates to a named guard. A differently named local wrapper returning `Result`/`Option` counts when its body enforces a named guard in its outermost scope before any early success `return` or labeled `break`, up to three wrappers deep. Closures, fn pointers, generic callables, and `bool` wrappers never count. A generic wrapper is judged by the concrete impl its caller instantiates it with. Inside a wrapper, an unresolvable trait call or a `return` of a value the lint cannot see into is treated as unknown, never as a guard or a failure.
- It is not a constant success. A local callee that can only return a literal `Ok(..)`/`Some(..)` or `bool` literal, even through a `let` binding or behind an `if false` error branch, is not a guard.

Trait calls are judged by the implementation that runs, never by a default body the implementation overrides. The right operand of `&&`/`||` is now treated as conditional, so `bypass || { guard()?; true }` no longer gates a later drain. Plain-function guards such as `assert_within_cap(remaining)?` are recognized alongside method-call guards.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #522](https://github.com/pina-rs/pina/pull/522) · _Closed issues:_ [#517](https://github.com/pina-rs/pina/issues/517) · _Related issues:_ [#515](https://github.com/pina-rs/pina/issues/515), [#516](https://github.com/pina-rs/pina/issues/516)

### Notes

#### Build privacy pool host tests without the prover feature

_Packages:_ _pina_

`cargo test -p privacy_pool_program` failed to compile: the SBF end-to-end suite in `tests/e2e.rs` imports the host-only `prover` module and names `ark_groth16` types, and both exist only when the `prover` feature is enabled. The workspace test sweep never saw it, because the privacy pool's Surfpool crate depends on the program with `prover` and feature unification switched it on for every workspace build.

The `e2e` test target now declares `required-features = ["prover"]`, so a plain host run skips the suite and the documented `--features prover --test e2e -- --include-ignored` invocation still builds and runs it. The program's dependencies, SBF artifact, and compute units are unchanged.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #523](https://github.com/pina-rs/pina/pull/523) · _Closed issues:_ [#518](https://github.com/pina-rs/pina/issues/518)

#### Pin the privacy pool vault

_Packages:_ _pina_

`privacy_pool_program` transferred deposits to, and paid withdrawals from, whatever account the caller passed as `pool_vault` without verifying it. The vault is data-less by design, so no handler parsed it and no check existed: a depositor could name an account they control, keep their lamports, and still have a spendable commitment recorded in the merkle tree — minting notes backed by nothing and draining the honest pool as those notes were withdrawn.

Both `Deposit` and `Withdraw` now assert the vault is the pool's derived PDA before any value moves. An adversarial Surfpool case proves it: a substituted vault fails against the unpatched program (the deposit succeeds and the note exists) and is rejected with the check. The recorded ABI and the generated clients follow: the vault account now carries a `pda` binding in the manifest and IDL, and the generated `Deposit`/`Withdraw` constructors derive it instead of accepting it, so the client API cannot express the substitution.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #498](https://github.com/pina-rs/pina/pull/498)

#### Add assert_stored_bump for one-parse PDA validation

_Packages:_ _pina_cli_

`#[pda]` accounts gain an `assert_stored_bump` method: the identical single-derivation address check `assert_seeds` performs, but taking a bump value the handler already parsed from the account instead of re-parsing the account to read it again. A handler that captures its state's fields in one `as_account`/`with_compact_account` pass — the shape every value-moving handler uses, since the seeds it validates against come from the same parse — can now validate the PDA without paying for the account a second time.

The provenance is the contract, and it is enforced rather than assumed: `require_canonical_bump_before_pda_write` blesses `assert_stored_bump` only when the bump argument resolves, through alias chains, to a parse of the same account. A bump taken from instruction data, a literal, or a different account fails the lint, so the method name cannot be used to launder an attacker-chosen bump. Tuple destructures and field reads now keep their alias provenance through the lint's fact collector, so the common capture shape (`let (maker, seed, bump) = { let state = account.as_account()?; ... }`) is recognized.

Adopted in the four handlers whose seeds and bump come from one parse: vesting `Claim` and `Cancel`, escrow `Take` and `Cancel`, saving ~100 compute units per instruction (claim 20,642 to 20,544, cancel 27,722 to 27,624, take 32,354 to 32,254, escrow cancel 13,972 to 13,872) with the identical runtime check — proven by the foreign-vault and noncanonical-account adversarial suites, which still reject every substitution.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #505](https://github.com/pina-rs/pina/pull/505) · _Related issues:_ [#497](https://github.com/pina-rs/pina/issues/497), [#498](https://github.com/pina-rs/pina/issues/498)

## [0.20.0](https://github.com/pina-rs/pina/releases/tag/v0.20.0) (2026-09-23)

Grouped release for `core`.

### Breaking Changes

#### Name the stored-bump compact PDA loader for what it verifies

_Packages:_ _pina_, _pina_macros_

The release that split the compact PDA loader into `with_pda` and `with_checked_pda` gave the two methods names that do not state their difference: `with_pda` kept its name while its verification was weakened from a canonical bump search to a single derivation from the account's stored bump. A program upgrading across that release lost canonical-bump rejection at every existing `with_pda` call site with no compiler signal.

The weak loader is now `with_stored_bump_pda`, which says what it checks. The old `with_pda` name remains as a deprecated forwarding alias for one release, so existing calls compile but emit a `deprecated` warning naming the difference and pointing at `with_checked_pda` for the trustless case. `with_checked_pda` is unchanged.

`pina_cli`'s IDL parser recognizes `with_stored_bump_pda` as a PDA loader alongside the other names, so account properties are unchanged.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #457](https://github.com/pina-rs/pina/pull/457) · _Related issues:_ [#442](https://github.com/pina-rs/pina/issues/442), [#448](https://github.com/pina-rs/pina/issues/448), [#456](https://github.com/pina-rs/pina/issues/456), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Generate every repository client with `pina generate`

_Packages:_ _pina_cli_

`pina generate` supersedes `pina codama generate`, which is removed. It discovers a project through its `pina.toml`, refreshes the IDL, and renders only the configured client ecosystems, so a repository generates its clients by running the command once per project instead of through a second command with its own path flags. The bundled skill reference documents the loop.

Dogfooding this path in the repository surfaced a bug in shared Dart CLI packages: `pina generate` published the whole staged `bin/` directory for each program, so generating one project deleted the entrypoints of every other project sharing the package. Only the single entrypoint owned by the invocation is published now.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #474](https://github.com/pina-rs/pina/pull/474) · _Related issues:_ [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Rename `pina migrations make` to `pina migrations create`

_Packages:_ _pina_cli_

`pina migrations make` is now `pina migrations create`. The old spelling is not kept as an alias: the subcommand parses as an unknown command, so a script still calling `make` fails loudly instead of appearing to work.

The rename reaches every surface that named the command. Compiler diagnostics from `pina_macros` and the `pina_abi` document readers, the `pina migrations` help text, `pina init`'s scaffolded next steps, and the growth warnings `pina migrations check` and `status` print all say `create` now. Docs, the bundled `pina_skill` reference, and the migration walkthrough script follow.

The internal API moved with it: `pina_cli::migrations::make_migrations` is `create_migrations`, `make_migrations_with_answers` is `create_migrations_with_answers`, and the `MakeMigrationsOutput` result struct is `CreateMigrationsOutput`. `MigrationCommands::Make` is `MigrationCommands::Create`.

Two things deliberately did not change. Checked-in transition files keep their recorded `@generated by pina migrations make` header, because their bytes are pinned by SHA-256 in `migrations/manifest.json` and rewriting a published transition is exactly the history rewrite the pin exists to prevent; the generator only writes that header for new transitions. Released changelog and publication records keep the historical command name as written.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #475](https://github.com/pina-rs/pina/pull/475) · _Related issues:_ [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Close the confirmed 2026-09-19 sweep findings

_Packages:_ _pina_macros_

`#[derive(Accounts)]` now rejects optional account fields followed by positional fields at compile time: an absent optional consumes its program-address filler slot, so dropping the filler shifted every later binding by one and each validation ran against the wrong account. Move optional fields to the end; a trailing `remaining` slice remains allowed.

The generated PDA seed slices now emit in declaration order instead of constants-first, so derived addresses match the order the IDL publishes and clients derive the same address the program verifies.

Enveloped instructions now pin the migration version byte at dispatch through an `IntoDiscriminator` gate derived from the checked-in manifest: a missing or unknown version byte fails closed before any handler runs, closing the zero-field fail-open. Programs whose manifests declare no instruction contracts expand to identical code.

The gate covers exactly the zero-field instructions where the fail-open existed — 38 across the workspace, at a cost of 3-9 CU each, recorded as reviewed `runtimeApprovedTotals` in `scripts/compute-unit-policy.json` (payload instructions already validate their version in the generated parse, so their dispatch is bit-identical to before).

A migration manifest whose `rustName` is not a plain Rust identifier now fails validation with a typed error instead of panicking inside the macro expansion, and duplicate field names within one schema version are rejected per version.

The account migration executor zero-fills the grown region before each transition applies, matching the instruction and event workspaces, so a hand-written transition that skips an added field commits zeros rather than the account's own realloc residue.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #472](https://github.com/pina-rs/pina/pull/472) · _Related issues:_ [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

### Features

#### Add a checked discriminator write

_Packages:_ _pina_

`IntoDiscriminator::write_discriminator` returns `()` and drops the write when the destination slice is shorter than the discriminator: a `debug_assert!` fires in debug builds, but a release build silently leaves the buffer untouched. Generated code always sizes its buffers from `Self::BYTES`, so this only bit hand-written implementations, where a missing discriminator produces an account that looks initialized but decodes as an unknown type.

The new `IntoDiscriminator::try_write_discriminator` reports the undersized buffer with `PinaProgramError::DataTooShort` (0xFFFF_FFFA, "Account or instruction data is shorter than the expected minimum") instead. That is the variant `HasMigrationVersion::write_le` and the migration decoders already return for a destination that cannot hold the value, so a caller sees one error for every short-buffer case.

The method has a default implementation that length-checks and then delegates to `write_discriminator`, so a manual implementer inherits the checked path without writing anything; the primitive implementations (`u8`, `u16`, `u32`, `u64`) and `into_discriminator!` override it to write through `get_mut` in one step. `write_discriminator` is unchanged, and its doc comment now points new manual implementers at the checked form.

Tests cover short buffers of every length up to `BYTES` (including a short inner slice of a long array), exact and oversized buffers, and that the checked write produces the same bytes as the unchecked one.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #457](https://github.com/pina-rs/pina/pull/457) · _Related issues:_ [#442](https://github.com/pina-rs/pina/issues/442), [#448](https://github.com/pina-rs/pina/issues/448), [#456](https://github.com/pina-rs/pina/issues/456), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Accept const capacities in schemas

_Packages:_ _pina_, _pina_cli_, _pina_macros_

Compact account and instruction schemas now accept a `const` item wherever they previously required an integer literal:

```rust
const MAX_MEMBERS: usize = 24;

#[account(discriminator = MultisigAccountType, compact)]
pub struct Multisig {
	pub bump: u8,
	pub member_keys: Vec<Address, MAX_MEMBERS>,
}
```

`Vec<T, N>`, `PodVec<T, N, PFX>`, `String<N>`, `PodString<N, PFX>`, an `Option<...>` around them, and fixed `[T; N]` arrays and instruction arguments all resolve a capacity through a constant. Constants may be arithmetic over other constants and may be declared in any module of the crate, so one bound is declared once and reused in the account, the instruction that writes it, and the helper that sizes it.

Pina resolves each capacity during expansion and records the number it evaluates to. The ABI layer still receives concrete values, so replacing a literal with a constant of the same value leaves `migrations/manifest.json`, the generated `tests/abi_layout.rs` assertions, `MAX_SIZE`/`MIN_SIZE`/`HEADER_SIZE`, and `projected_bytes(...)` byte-identical, and `pina migrations check` and the Codama IDL unchanged.

A capacity that cannot be evaluated at expansion time now fails the build with a diagnostic naming the expression and pointing at the workaround, instead of the previous `unsupported compact field` or `arrays require an integer literal length` message. An associated constant such as `Bounds::MAX_MEMBERS` is not resolved; declare the bound as a `const` item.

`pina_abi` gains `SchemaConsts`, the shared evaluator both the macros and the CLI use so the two layers agree on what a constant means. `pina_cli` resolves capacities while it parses a program, so migration and IDL tooling reads the same numbers the compiler does.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #463](https://github.com/pina-rs/pina/pull/463) · _Closed issues:_ [#460](https://github.com/pina-rs/pina/issues/460) · _Related issues:_ [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Reject event schemas that cannot fit the SBF stack

_Packages:_ _pina_, _pina_macros_

The generated `emit` function materializes a whole event record in one stack frame (`let mut record = [0u8; Self::SIZE];`) before calling into the runtime, so a large `#[event]` schema compiled cleanly and then exhausted the 4 KiB SBF stack at runtime — a self-inflicted denial of service with no compile-time signal.

`pina` gains `MAX_EVENT_RECORD_BYTES`, set to `4096 - 512`. The 512-byte reserve is headroom for the callee frame and the caller's own frame, the same reasoning `MAX_MIGRATION_WORKSPACE` already applies to the historical-normalization workspace. Because the constant is public, the bound a caller can read is the bound the macro enforces.

`pina_macros` emits a compile-time assertion in every `#[event]` expansion, so an oversized schema now fails the build with a message naming the struct and the remedy. A record exactly at the bound still compiles; the assertion is inclusive.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #457](https://github.com/pina-rs/pina/pull/457) · _Related issues:_ [#442](https://github.com/pina-rs/pina/issues/442), [#448](https://github.com/pina-rs/pina/issues/448), [#456](https://github.com/pina-rs/pina/issues/456), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Match the Migrate trigger to the discriminator width

_Packages:_ _pina_, _pina_macros_

`#[discriminator]` reserves the all-ones value of the enum's own primitive, so a `u16` program reserves `0xffff` and a `u32` program reserves `0xffff_ffff`. The generated entrypoint guarded the reserved path with `is_migrate_instruction`, which only tests one byte, so for any program whose instruction enum used `primitive = u16`, `u32`, or `u64` the reserved discriminator never matched and `process_migrate` was unreachable.

`pina` adds width-specific helpers alongside the existing one: `is_migrate_instruction_u16`, `is_migrate_instruction_u32`, and `is_migrate_instruction_u64`. Each matches only its own width, so a one-byte `0xff` is not a two-byte `0xffff` and neither prefix-matches the other. They compare the decoded little-endian value rather than a slice equality, keeping the inline comparison the one-byte helper already had instead of the `memcmp` call `data == CONSTANT.to_le_bytes()` would emit on SBF.

`pina_macros` selects the helper from the enum's `primitive`, so `#[discriminator(entrypoint, migrations(...))]` on a wider discriminator now reaches the reserved path. The generated guard for a default `u8` program is byte-identical to before, so the common case takes no compute regression. The documentation on the reserved-discriminator constants and in `docs/src/migrations/flow.md` now names the width pairing.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #457](https://github.com/pina-rs/pina/pull/457) · _Related issues:_ [#442](https://github.com/pina-rs/pina/issues/442), [#448](https://github.com/pina-rs/pina/issues/448), [#456](https://github.com/pina-rs/pina/issues/456), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Add an opt-in heap allocation entrypoint

_Packages:_ _pina_

`nostd_entrypoint!` installs `pinocchio::no_allocator!`, so a Pina program cannot use the heap at all: any dynamic allocation aborts at runtime. That stays the default, but programs that want allocation no longer have to hand-roll the entrypoint through Pina's `pinocchio` re-export.

The heap is off by default and opt-in twice over. Pina now depends on pinocchio with `default-features = false` and enables only `copy` and `sha2`, so pinocchio's `alloc` feature — and the `slice-cpi` code it gates — is no longer compiled into every Pina program. A new `alloc` feature forwards to it: enabling `pina/alloc` turns the heap on, and `nostd_entrypoint_alloc!` only exists when it is enabled. Calling the macro without the feature fails with a symbol named `ALLOC_FEATURE_REQUIRED_FOR_HEAP_ENTRYPOINT`, which spells out the remedy.

`nostd_entrypoint_alloc!` is the same macro with one substitution — `pinocchio::default_allocator!` instead of `no_allocator!` — so a program that declares `extern crate alloc` can use `Box`, `Vec`, and the rest of `alloc` while keeping Pina's entrypoint wiring. `nostd_entrypoint!` and its expansion are unchanged; the heap path is purely opt-in and per program.

The macro's rustdoc documents the costs that `no_allocator!` currently makes impossible, because each is a failure mode an opted-in program can hit: the runtime grants a 32 KiB heap frame at 0 CU and anything larger needs a caller-sent `request_heap_frame` (multiple of 1024, at most 256 KiB, 8 CU per extra 32 KiB page); the bump allocator's `dealloc` is a no-op, so a transaction's peak heap use is the sum of every allocation it makes; an allocation the frame cannot satisfy aborts instead of returning a `ProgramError`; and the allocator stores its position in the first word of the region, so the usable bytes are the granted frame minus one word.

`heap_alloc_program` exercises the new macro end to end. Its mollusk suite holds the heap frame at a fixed size and shows a fill inside the frame completing, a fill past it aborting, and the same fill succeeding once the frame is raised. Its Surfpool suite runs the same artifact on a real runtime, where `Box` round-trips through the bump allocator. Three doc sites that described allocator-freeness as an unconditional Pina property now say "by default".

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #465](https://github.com/pina-rs/pina/pull/465) · _Closed issues:_ [#462](https://github.com/pina-rs/pina/issues/462) · _Related issues:_ [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Version the ABI document on `pina_abi`'s own release line

_Packages:_ _pina_cli_

`pina_abi` leaves the `core` release group and owns its release line, so a CLI fix or renderer tweak can no longer move the ABI document version. The document records one `abiVersion` string — the `major.minor` committed in `crates/pina_abi/ABI_VERSION` — in place of the independent manifest and publication integer counters, and a release that changes the document shape advances it through a `breaking` changeset on this crate alone.

`pina_cli` and `pina_macros` follow the new model: schema versions are addressed by their position in a contract history, a transition's adjacency is implied by the version it sits on, the physical descriptor is derived on load, and publication pins compute their schema hashes from the decoded content. `pina abi schema` prints a document's JSON Schema from the same types that read and write it.

The document also stops storing its own derivations. The physical layout descriptor, the per-version `version`/`schemaSha256`/`processSha256` fields, the transition's adjacency numbers and neighbour hashes, the frozen process proof, the instruction process constraints, and the receipt cluster label are all recomputed on load from the facts a reader cannot derive. `examples/*/migrations/manifest.json` and `publications.json` are regenerated by `pina migrations create`.

Readers normalize any supported document through an ordered table of adjacent converters; the integer format 1–3 readers, their downgrade ladders, and the private compatibility shims are deleted. A document stamped above the reader, or below the oldest supported version, fails closed and names the supported version. Document types derive `JsonSchema`, so each document's schema is generated rather than hand-written and is published at a permanent versioned URL.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #468](https://github.com/pina-rs/pina/pull/468) · _Related issues:_ [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Name the stored-bump compact PDA loader for what it verifies

_Packages:_ _pina_cli_

The release that split the compact PDA loader into `with_pda` and `with_checked_pda` gave the two methods names that do not state their difference: `with_pda` kept its name while its verification was weakened from a canonical bump search to a single derivation from the account's stored bump. A program upgrading across that release lost canonical-bump rejection at every existing `with_pda` call site with no compiler signal.

The weak loader is now `with_stored_bump_pda`, which says what it checks. The old `with_pda` name remains as a deprecated forwarding alias for one release, so existing calls compile but emit a `deprecated` warning naming the difference and pointing at `with_checked_pda` for the trustless case. `with_checked_pda` is unchanged.

`pina_cli`'s IDL parser recognizes `with_stored_bump_pda` as a PDA loader alongside the other names, so account properties are unchanged.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #457](https://github.com/pina-rs/pina/pull/457) · _Related issues:_ [#442](https://github.com/pina-rs/pina/issues/442), [#448](https://github.com/pina-rs/pina/issues/448), [#456](https://github.com/pina-rs/pina/issues/456), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Close the shadow-PDA and discriminator-collision gaps

_Packages:_ _pina_lints_, _pina_macros_

Fixed-account `#[pda]` schemas now generate `load_checked_pda` and `load_checked_pda_mut` alongside the stored-bump `load_pda` pair. The checked loaders search the seeds for the canonical bump and reject both an account at any other address and a stored bump that is not canonical — the fixed-account counterpart of the compact family's `with_checked_pda`, and previously the one PDA family with no canonical option at all. The audit proved the gap executable: a shadow account created at a noncanonical bump whose stored bump field matches passes `load_pda` byte for byte, so a program whose seeds do not bind a required signer accepts the shadow and the canonical account as the same logical entity (`crates/pina/tests/audit_adversarial.rs`). The stored-bump loaders keep their single-derivation cost and their documentation of when they are safe.

A new deny lint `deny_colliding_account_discriminators` closes the other proven framework finding. Discriminators are author-chosen integers and rustc only rejects duplicates within one enum, so two account enums that agree on a value and a serialized width pass every typed loader check — owner, discriminator, exact size — and either account deserializes as the other (the sealevel-attacks type-cosplay class; proven executable in the same test file). The lint collects every generated `impl HasDiscriminator` for types that also implement pina's account traits, evaluates the `VALUE` const and the repr width, and denies any value claimed by two different account types. Events share the trait shape but live in the log namespace, so they are excluded by construction. A UI fixture pair pins the collision and the clean case, and the lint ships in the catalog with the CLI's `lints.json`, `--explain` reference, and the docs page updated to match.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #483](https://github.com/pina-rs/pina/pull/483) · _Related issues:_ [#472](https://github.com/pina-rs/pina/issues/472), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Move the host stack to Surfpool 1.6 / Agave 4.2

_Packages:_ _pina_test_

`pina_test` anchored every host-side Solana dependency on the Agave 4.1 train because Surfpool 1.5 capped `litesvm` at `^0.14.0`, and that release does not compile against Agave 4.2. Surfpool 1.6 ships `litesvm` 0.16 on Agave 4.2, so the cap is gone and the workspace moves up with it:

- `surfpool-sdk` `~1.5` → `~1.6`
- `solana-client`, `solana-rpc-client`, and `solana-runtime` `~4.1` → `~4.2`
- `mollusk-svm` 0.14.0 → 0.15.1, which is the Mollusk release built on Agave 4.2

Every other tilde range in the crate already accommodated the newer train, so nothing else moved by hand. The resolver now proves out a single `solana-runtime` 4.2.2 island; the remaining multi-version crates (`solana-message`, `solana-transaction`, `solana-fee-calculator`) are the program-side crates that `pinocchio` and the examples depend on and were already split before this change. The devenv `ifiokjr-nixpkgs` pin moves to the revision that packages `surfpool` 1.6.0 so the CLI and the SDK agree; that revision keeps agave at 4.2.2.

`OfflineSurfnet::start` now selects `BlockProductionMode::Clock`. Surfpool 1.6.0's SDK defaults to `BlockProductionMode::Transaction`, and on an embedded offline instance that mode never confirms a submitted transaction: the client's confirmation loop polls `getSignatureStatuses` indefinitely and the test hangs with no error. The same suite passes in about five seconds in clock mode. This is a Surfpool regression rather than a Pina defect and is reported upstream as [surfpool#814](https://github.com/solana-foundation/surfpool/issues/814); the override comes out once that is fixed.

The upgrade also removes a documented limitation. Surfpool 1.5 could not derive CPI signers for PDAs with four or more seed arguments, so any program seeding a PDA that way could not run its Surfpool suite end to end. On 1.6.0 the vesting example's `[b"vesting", admin, beneficiary, mint]` plus bump PDA completes `Initialize` → `Claim` → `Cancel`, which the previous train could not reach. `crates/pina_test/readme.md` now records the fix instead of the caveat.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #482](https://github.com/pina-rs/pina/pull/482) · _Related issues:_ [#289](https://github.com/pina-rs/pina/issues/289), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494), [#802](https://github.com/pina-rs/pina/issues/802)

### Fixes

#### Adopt the Pinapod 0.4.3 compact-writer hardening

_Packages:_ _pina_

Move from the temporary `pinapod` 0.4.1 hold to 0.4.3, which brings the 0.4.2 commit-entry hardening at its intended compute-unit cost. 0.4.2 validates every generated compact buffer at `commit` before tails are relocated: a writer whose layout is corrupt fails closed before any offset or pointer work, and a preflight and commit length disagreement returns `InvalidLength` in release builds instead of relying on a debug assertion. By default, semantic defects such as non-UTF-8 tail bytes or out-of-range tags are caught at the next interpreting boundary rather than by `commit` itself; the `compact-commit-full-validation` feature restores the full walk at commit entry for consumers who prefer it. 0.4.3 keeps all of this and restores the compute-unit profile.

The intermediate 0.4.2 release was held back on a diagnosis that turned out to be wrong: Pina reported that 0.4.2 moved `commit` ahead of the inline writes and turned a length check into an unconditional panic. Neither was true — the panic-shaped block was 0.4.1's own `debug_assert_eq!` expansion, and `update` never changed order. [pinapod#36](https://github.com/pina-rs/pinapod/issues/36) recorded the correction and [pinapod#38](https://github.com/pina-rs/pinapod/issues/38) specified how to keep the safety without the cost, which is what 0.4.3 implements.

`commit` entry now proves layout rather than semantics through `PinaPodCompact::validate_layout`: the storage length, each stored length prefix, its capacity, and the chained bounds. Relocation's pointer arithmetic consumes exactly those, so this is the complete precondition and not a weakening of it. The element walks that checked UTF-8, enum ranges, and tags move to the boundaries that interpret those bytes, which already had them — the `Ref` and `Mut` constructors, `updated_len`, and `try_initialize`'s post-commit check. Trivially valid element types such as `u64` and `u8` skip their walks entirely rather than relying on the compiler to delete a dead loop, which SBF at `-C opt-level=3` does not reliably do.

An account that is layout-valid but semantically invalid, such as non-UTF-8 bytes in an untouched tail, now commits and is rejected at the next read instead of by `commit` itself. The update path keeps its existing guarantee by construction, because `updated_len` runs the full validation over the same bytes the staged edits will produce. A `compact-commit-full-validation` feature restores the full walk at commit entry for consumers who prefer it.

The observable effect on Pina is the regenerated `pda.expanded.rs` snapshot, and the compute units that 0.4.2 added are gone: the `compact_accounts_program` instructions that regressed by 46 to 308 units under 0.4.2 measure at or below their 0.4.1 cost again.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #485](https://github.com/pina-rs/pina/pull/485) · _Related issues:_ [#38](https://github.com/pina-rs/pina/issues/38), [#39](https://github.com/pina-rs/pina/issues/39), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Stop enabling `bytemuck` on `solana-address`/`solana-pubkey`

_Packages:_ _pina_

The workspace requested `solana-address/bytemuck` and `solana-pubkey/bytemuck`. Pina used `bytemuck` for its own pod primitives until the migration to `pinapod`, so nothing in the workspace reads the `Pod` or `Zeroable` derives those features add, and no first-party code calls a `bytemuck` API.

Both entries now request what Pina actually depends on. `solana-address` asks for `copy`, which derives `Copy` on `Address` — the bound `pinapod`'s `ZcElem` requires and the only part of `bytemuck`'s feature set that was load-bearing. Requesting it directly removes the dependence on `bytemuck`'s implication, and on `pinocchio` and `pinapod` enabling `copy` transitively. `solana-pubkey` no longer requests `bytemuck` at all.

Deployable programs are unchanged: `bytemuck` contributed no symbols to any built program, so all 24 `bpf-entrypoint` examples produce byte-identical sizes and an identical instruction mix with and without it. This is a dependency-graph cleanup, not a size or compute-unit change.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #464](https://github.com/pina-rs/pina/pull/464) · _Related issues:_ [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Close the shadow-PDA and discriminator-collision gaps

_Packages:_ _pina_

Fixed-account `#[pda]` schemas now generate `load_checked_pda` and `load_checked_pda_mut` alongside the stored-bump `load_pda` pair. The checked loaders search the seeds for the canonical bump and reject both an account at any other address and a stored bump that is not canonical — the fixed-account counterpart of the compact family's `with_checked_pda`, and previously the one PDA family with no canonical option at all. The audit proved the gap executable: a shadow account created at a noncanonical bump whose stored bump field matches passes `load_pda` byte for byte, so a program whose seeds do not bind a required signer accepts the shadow and the canonical account as the same logical entity (`crates/pina/tests/audit_adversarial.rs`). The stored-bump loaders keep their single-derivation cost and their documentation of when they are safe.

A new deny lint `deny_colliding_account_discriminators` closes the other proven framework finding. Discriminators are author-chosen integers and rustc only rejects duplicates within one enum, so two account enums that agree on a value and a serialized width pass every typed loader check — owner, discriminator, exact size — and either account deserializes as the other (the sealevel-attacks type-cosplay class; proven executable in the same test file). The lint collects every generated `impl HasDiscriminator` for types that also implement pina's account traits, evaluates the `VALUE` const and the repr width, and denies any value claimed by two different account types. Events share the trait shape but live in the log namespace, so they are excluded by construction. A UI fixture pair pins the collision and the clean case, and the lint ships in the catalog with the CLI's `lints.json`, `--explain` reference, and the docs page updated to match.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #483](https://github.com/pina-rs/pina/pull/483) · _Related issues:_ [#472](https://github.com/pina-rs/pina/issues/472), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Close the confirmed 2026-09-19 sweep findings

_Packages:_ _pina_, _pina_codama_nodes_

`#[derive(Accounts)]` now rejects optional account fields followed by positional fields at compile time: an absent optional consumes its program-address filler slot, so dropping the filler shifted every later binding by one and each validation ran against the wrong account. Move optional fields to the end; a trailing `remaining` slice remains allowed.

The generated PDA seed slices now emit in declaration order instead of constants-first, so derived addresses match the order the IDL publishes and clients derive the same address the program verifies.

Enveloped instructions now pin the migration version byte at dispatch through an `IntoDiscriminator` gate derived from the checked-in manifest: a missing or unknown version byte fails closed before any handler runs, closing the zero-field fail-open. Programs whose manifests declare no instruction contracts expand to identical code.

The gate covers exactly the zero-field instructions where the fail-open existed — 38 across the workspace, at a cost of 3-9 CU each, recorded as reviewed `runtimeApprovedTotals` in `scripts/compute-unit-policy.json` (payload instructions already validate their version in the generated parse, so their dispatch is bit-identical to before).

A migration manifest whose `rustName` is not a plain Rust identifier now fails validation with a typed error instead of panicking inside the macro expansion, and duplicate field names within one schema version are rejected per version.

The account migration executor zero-fills the grown region before each transition applies, matching the instruction and event workspaces, so a hand-written transition that skips an added field commits zeros rather than the account's own realloc residue.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #472](https://github.com/pina-rs/pina/pull/472) · _Related issues:_ [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Fix the CPI scaffold's pina dependency for workspace crates

_Packages:_ _pina_cli_, _pina_cpi_renderer_

`pina generate` scaffolds a CPI crate for every example, but the scaffold hardcoded `pina = { version = "0.17", default-features = false }` — a registry pin that stopped matching this workspace's own `pina` releases. Every previously committed CPI crate had already been pinned to `pina = { workspace = true }` by hand, so the defect only surfaced on the next newly generated example: it added a second `pina` to the dependency graph, which makes `cargo kani -p pina` fail with "multiple `pina` packages in your project" and breaks both Kani proof tiers.

The scaffold now takes the dependency source from the caller. `pina generate`, whose output is always a workspace member, inherits the workspace dependency; `pina cpi` and `pina import`, whose output lives in the caller's own project with no workspace entry to inherit, pin the renderer's own release line instead of a stale literal. A regression test covers both modes.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #489](https://github.com/pina-rs/pina/pull/489) · _Related issues:_ [#486](https://github.com/pina-rs/pina/issues/486), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Retry the lint driver probe while the kernel reports it busy

_Packages:_ _pina_cli_

`pina lint` starts the driver it just installed to check that it loads. The kernel refuses an `exec` while a write descriptor for the same file is still open — including one a concurrent fork inherited — and the install-then-probe sequence can overlap with that window, so the probe failed with a busy error on a driver that was perfectly runnable. The spawn now retries briefly for that one error and fails immediately for anything else, which also stops the driver tests from flaking under a parallel test run.

`pina` carries no behavior change in this release line; the entry records the added test coverage for the public `into_discriminator!` macro.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #461](https://github.com/pina-rs/pina/pull/461) · _Related issues:_ [#457](https://github.com/pina-rs/pina/issues/457), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Emit valid TypeScript for reserved Migrate type arguments

_Packages:_ _pina_cli_

The reserved `Migrate` composer closed its `MigrateInput<...>` type argument list with a trailing comma. That is a `TS1009` syntax error — trailing commas are legal in type parameter _declarations_ but not in type argument _uses_ — so raw `pina generate` output could not be parsed by `tsc`, `esbuild`, or any tool stricter than dprint's formatter. Repository pipelines only survived because `verify-codama-idls.sh` runs `dprint fmt` over the generated tree, silently deleting the comma before anything parsed the file. A consumer running `pina generate` without that reformatting step got uncompilable clients.

The generator now emits the comma-free shape dprint normalizes to, so committed clients are unchanged and raw output is valid TypeScript. Caught by the migrations walkthrough, which loads the freshly generated client through esbuild without a formatting pass.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #481](https://github.com/pina-rs/pina/pull/481) · _Related issues:_ [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Verify the lint driver download before installing it

_Packages:_ _pina_cli_

`pina lint` fetches a prebuilt driver binary, marks it executable, and runs it as its version probe. The download trusted the transport alone: no checksum was verified, the response body was read without a size bound, and the origin could be redirected through `PINA_LINT_DRIVER_*` environment variables.

The download path now fetches the `sha256` published beside the asset, compares it against the bytes received, and refuses to install on mismatch, a malformed checksum, or a checksum file that is not valid UTF-8. A new `VerifiedDriver` type wraps the bytes so only a checksum-verified download can reach the installer — a future edit cannot silently reintroduce an unverified path, because the compiler rejects it. The body read is capped at 256 MiB, and the release workflow now uploads the standalone driver's `.sha256` beside the binary, which it previously did not (only the archives carried published checksums).

A locally built driver (`pina lint --build-driver`) keeps its existing trust root — a cargo build against the pinned `pina_lints` release — and installs through a separate function, since no published checksum exists for an artifact built on the local machine.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #457](https://github.com/pina-rs/pina/pull/457) · _Related issues:_ [#442](https://github.com/pina-rs/pina/issues/442), [#448](https://github.com/pina-rs/pina/issues/448), [#456](https://github.com/pina-rs/pina/issues/456), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Fix the IDL size message and sanitize doc topics

_Packages:_ _pina_cli_

`pina idl fetch` rejected raw client output above 8 MiB but reported the limit as "4 MiB". The check and the message now share one constant, `MAX_RAW_HEX_BYTES`, so the two cannot drift again, and the message states the true 8 MiB limit.

`pina docs <topic>` joined the caller-supplied topic directly into `<PINA_TEMPLATES_DIR>/<topic>.t.md`, so a topic such as `../../etc/passwd` escaped the template directory. Only the file-name component of the topic is now used, and a topic with no file-name component fails with a clear error.

The unused `tar` dependency is gone from `pina_cli` and the workspace dependency table; nothing in the crate referenced it, and the only other lockfile consumer is `agave-snapshots`, which declares it directly.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #457](https://github.com/pina-rs/pina/pull/457) · _Related issues:_ [#442](https://github.com/pina-rs/pina/issues/442), [#448](https://github.com/pina-rs/pina/issues/448), [#456](https://github.com/pina-rs/pina/issues/456), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Read transition offsets from the stored schema

_Packages:_ _pina_cli_

A generated automatic transition derived its byte offsets from a source schema with dropped and renamed fields already resolved. The bytes it edits are the stored layout, where a dropped field still occupies its space, so any field after a removal was read from the wrong offset and a field after a rename could be read from the wrong one too. The destination validation accepted the result whenever the shifted bytes still formed a valid layout, which made the corruption silent: `{ a, b, c } -> { a, c }` copied `a` to `a` and left `c` reading the old `b`. `SOURCE_SIZE` was wrong in the same way, understating the stored payload.

The planner now proves a transition from the stored schema against the developer's resolved intent and emits its proof: surviving fields copy from their stored offsets, dropped fields keep occupying their bytes, and every stored field must be either copied or explicitly discarded. A change that no single copy order can express — one field moving right while another moves left, a same-name type change, two destination fields reading one stored field — falls back to a manual transition instead of emitting bytes its own proof does not justify.

Fixed-layout accounts gain a manual escape hatch. `--manual <field>` names an added field whose conversion the developer writes. The recorded transition mode and renames carry that intent, so repeated `make` runs keep the authored body instead of regenerating an automatic transition over it. Pairing it with `--rename` allows a rename whose type changed, which a verbatim byte copy cannot express; the previously impossible "combine `first_name` and `last_name` into `name`" migration is now a generated manual draft with the correct stored sizes. Contradictory answers fail closed in both directions, including across the persisted `[migrations.answers]` table.

A generated manual draft now carries an offset table in its header: one row per field with its payload-relative range in the stored layout and in the destination, `removed` for acknowledged discards, and prefix notes for compact tails. The developer implementing the body can see at a glance which bytes can move and which stay put.

A recorded manual transition now scopes itself to the hop it was written for. Previously the recorded mode seeded the _next_ adjacent change too, so any hop after a hand-written transition was branded manual forever, even one the byte-level proof fully justifies — removing a field two versions after a narrowing conversion wrongly demanded another manual body. Repeated `make` runs over the manual hop's own draft still replay its recorded mode, so authored bodies remain stable.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #481](https://github.com/pina-rs/pina/pull/481) · _Related issues:_ [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Add the multisig example and fix generators

_Packages:_ _pina_cli_, _pina_codama_renderer_cli_

`examples/multisig_program` is a production-shaped multisig built on pina: bitmask voting over a sorted compact roster, unified proposal accounts carrying compiled vault messages or config action streams, timelocked execution with per-proposal ephemeral signers, vote revocation, proposal expiry, spending limits, rent collection, a generic Anchor-layout legacy import, and the full migration envelope. Building it surfaced two generator defects that this changeset also ships.

Freshly scaffolded Rust CLI clients hard-coded `../../rust/<example>` as the dependency path, but the crate lives three directories deeper, so the manifest never resolved; existing examples only survived because update mode preserves their committed manifests, meaning no new example could scaffold a working CLI. The path is now derived from the configured rust and CLI output roots. The Dart CLI renderer emitted boolean instruction arguments as mandatory string options cast to `as String`, which failed `dart analyze` with a String-to-bool error; booleans are now declared as flags and read as `bool`, defaulting to false. The `pina docs` snapshot scratch space also moved under the workspace `target/` directory so recorded argument paths keep the same relative form on every machine and CI runner instead of leaking environment-specific absolute temp paths.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #466](https://github.com/pina-rs/pina/pull/466) · _Related issues:_ [#462](https://github.com/pina-rs/pina/issues/462), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

- **pina_cli**: **Document the lint-driver origin overrides as operator-only.** `PINA_LINT_DRIVER_RELEASE`, `_REPO`, and `_BASE_URL` redirect the driver download and its checksum together, so they are a trusted-origin control rather than a convenience knob: whatever serves the override chooses which binary the CLI runs. The constants now say so, which is the documentation half of the 2026-09-21 audit's supply-chain finding; the version-pinned `npx` renderer fetches stay registry-trust-by-design. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #483](https://github.com/pina-rs/pina/pull/483) · _Related issues:_ [#472](https://github.com/pina-rs/pina/issues/472), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Reject Cargo library names that cannot be path components

_Packages:_ _pina_cli_

Cargo accepts any string as a `[lib] name` and reports it verbatim through `cargo metadata`, so a checked-in manifest controls the value. Pina joined that name into file and directory paths (`target/deploy`, generated IDL files, client crate directories) without validating it, so `[lib] name = "../../escaped"` made `pina generate` write outside the project root — reproduced with an artifact landing next to the project directory while the command reported success.

`Project::discover` now validates the library name once, where it enters the project model, and rejects anything outside `[A-Za-z0-9_-]` with the new `ProjectError::InvalidLibraryName`. Cargo already refuses the empty name before metadata reaches pina. Validating at the ingestion point keeps every current and future path join safe instead of patching individual sinks, and no legitimate library name is affected because Cargo's own naming rules are a subset of the accepted set.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #457](https://github.com/pina-rs/pina/pull/457) · _Related issues:_ [#442](https://github.com/pina-rs/pina/issues/442), [#448](https://github.com/pina-rs/pina/issues/448), [#456](https://github.com/pina-rs/pina/issues/456), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Version the ABI document on `pina_abi`'s own release line

_Packages:_ _pina_macros_

`pina_abi` leaves the `core` release group and owns its release line, so a CLI fix or renderer tweak can no longer move the ABI document version. The document records one `abiVersion` string — the `major.minor` committed in `crates/pina_abi/ABI_VERSION` — in place of the independent manifest and publication integer counters, and a release that changes the document shape advances it through a `breaking` changeset on this crate alone.

`pina_cli` and `pina_macros` follow the new model: schema versions are addressed by their position in a contract history, a transition's adjacency is implied by the version it sits on, the physical descriptor is derived on load, and publication pins compute their schema hashes from the decoded content. `pina abi schema` prints a document's JSON Schema from the same types that read and write it.

The document also stops storing its own derivations. The physical layout descriptor, the per-version `version`/`schemaSha256`/`processSha256` fields, the transition's adjacency numbers and neighbour hashes, the frozen process proof, the instruction process constraints, and the receipt cluster label are all recomputed on load from the facts a reader cannot derive. `examples/*/migrations/manifest.json` and `publications.json` are regenerated by `pina migrations create`.

Readers normalize any supported document through an ordered table of adjacent converters; the integer format 1–3 readers, their downgrade ladders, and the private compatibility shims are deleted. A document stamped above the reader, or below the oldest supported version, fails closed and names the supported version. Document types derive `JsonSchema`, so each document's schema is generated rather than hand-written and is published at a permanent versioned URL.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #468](https://github.com/pina-rs/pina/pull/468) · _Related issues:_ [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Qualify every `Address` in generated PDA code

_Packages:_ _pina_macros_

`#[pda]` emitted its generated `Address` types unqualified: the `program_id` parameter of `try_find_pda`, `find_pda`, and `assert_seeds`, and the seed parameter and stored field types of the generated seeds struct. Those spellings resolve against the user's own scope, so a program with its own type named `Address` could silently change which address type a generated signature takes. Every generated `Address` is now the crate-qualified form, matching what the surrounding generated code and the `#[account]` schema path already emitted.

The expansion also emits the same identity proof the schema path uses — `const _: fn(Address) -> pina::Address = |value| value;` — but only when a declaration actually has an `Address` seed, so a numeric-only `#[pda]` never requires `Address` in scope. The proof binds the caller's bare `Address` spelling to the crate's type, so a future unqualified spelling is a compile error in the user's crate rather than a silent shadow.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #457](https://github.com/pina-rs/pina/pull/457) · _Related issues:_ [#442](https://github.com/pina-rs/pina/issues/442), [#448](https://github.com/pina-rs/pina/issues/448), [#456](https://github.com/pina-rs/pina/issues/456), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Reject PDA declarations that cannot derive

_Packages:_ _pina_macros_

Every generated `#[pda]` derivation appends a bump seed: `try_find_pda` and `find_pda` search for the canonical one, `with_bump` supplies the stored or explicit one, and the generated loaders derive from the stored field. The runtime caps a derivation at 16 seeds total, so a declaration of 16 seeds produced 17 and no instruction could ever load the account.

The macro now caps the declared list at 15 seeds and names both numbers in the error. The cap applies whether or not the declaration has a `bump =` field, because the bump-free variant derives through `try_find_pda` and appends a bump there. A declaration that previously compiled with 16 seeds was already unreachable at runtime; it now fails the build instead of shipping a PDA that always returns `InvalidSeeds`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #457](https://github.com/pina-rs/pina/pull/457) · _Related issues:_ [#442](https://github.com/pina-rs/pina/issues/442), [#448](https://github.com/pina-rs/pina/issues/448), [#456](https://github.com/pina-rs/pina/issues/456), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Fix generated CLI payer and PDA handling

_Packages:_ _pina_cli_renderer_, _pina_codama_renderer_cli_

The generated TypeScript, Dart, and Rust CLIs had related defects rooted in the renderers. Fixed-seed PDA accounts could not be fetched from the TypeScript or Dart CLIs: `--address` was mandatory even though the help text promised PDA derivation, while accounts without any PDA node kept requiring it. The Dart `fetch` command also registered no subcommands, so `fetch <account>` could never dispatch.

Payer-resolution accounts (accounts defaulted to the transaction payer) accepted an override option in every CLI, but the override was either silently ignored (TypeScript) or produced a transaction whose signer meta pointed at an address no loaded keypair signs for (Dart and Rust). Since these CLIs sign with exactly one keypair, all three renderers now resolve payer-resolution accounts to the loaded payer and stop emitting the unusable override options.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #486](https://github.com/pina-rs/pina/pull/486) · _Related issues:_ [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Keep untrusted IDL names inside generated doc comments

_Packages:_ _pina_cpi_renderer_

`CamelCaseString` derives `Deserialize` on its inner `String`, so the normalization its constructor applies never runs for JSON input: a name read from an IDL reaches the renderer verbatim, newlines included. Two sites interpolated such a name straight into a single-line `///` comment — the CPI account line in `render_account` and the argument line in `render_argument` — so everything after an embedded newline was emitted as uncommented Rust. A crafted IDL handed to `pina cpi --idl` produced a generated crate containing attacker-chosen items, which then compile (and execute under `#[cfg(test)]`) in the victim's workspace.

Both sites now route through `render_doc`, which splits on newlines and prefixes every line as a comment, so an embedded newline becomes another comment line instead of code. `pina_cpi_renderer` gains a regression test that deserializes a malicious IDL through the same `read_root_node` path `pina cpi` uses, asserts the newline survives parsing (so the test keeps exercising the real path), and fails if any payload line escapes its comment.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #457](https://github.com/pina-rs/pina/pull/457) · _Related issues:_ [#442](https://github.com/pina-rs/pina/issues/442), [#448](https://github.com/pina-rs/pina/issues/448), [#456](https://github.com/pina-rs/pina/issues/456), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Fix CLI Explorer links and keypair validation

_Packages:_ _pina_codama_renderer_cli_

The Dart CLI renderer printed an Explorer URL without a cluster selector, so a signature from a devnet or testnet run linked to the mainnet Explorer page. It now derives the selector from the resolved endpoint and appends `?cluster=devnet` or `?cluster=testnet`. Mainnet Beta and arbitrary custom endpoints stay bare, because the Explorer only understands the named clusters and a guessed selector for an unknown host would point at the wrong chain. The match is on the parsed hostname rather than a substring, so a custom endpoint that merely contains a cluster's host as a path or subdomain is not mislabeled.

Both renderers also accepted a keypair array of 64 values without checking the values themselves. `Uint8Array` and `Uint8List` wrap out-of-range bytes rather than rejecting them, so a malformed keypair file produced a different signer instead of an error — one that would simply fail every transaction with no explanation. Each byte must now be an integer from 0 to 255, and anything else fails with the existing keypair-loading error.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #465](https://github.com/pina-rs/pina/pull/465) · _Closed issues:_ [#462](https://github.com/pina-rs/pina/issues/462) · _Related issues:_ [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

### Notes

#### Document the cost of the ATA address checks

_Packages:_ _pina_

`assert_associated_token_address` and `as_associated_token_account` each perform a canonical associated-token-address search, which costs on the order of a thousand compute units and grows with how far the address's canonical bump sits below 255. Both doc comments now state that cost and warn against calling the assert and the loader with the same wallet, mint, and token program in one handler, because the second call repeats a search the first already paid.

The guidance consolidates what two example handlers (`vesting_program`'s `Claim` and `Cancel`) had drifted into — each paid the search twice per instruction until the companion example change removed the redundant calls and recorded the measured savings. The same audit confirmed `escrow_program`'s `Take` derives its `taker_ata_b` exactly once, so its search is not redundant and stays. Docs-only change; no behavior, wire, or measurement impact.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #488](https://github.com/pina-rs/pina/pull/488) · _Related issues:_ [#487](https://github.com/pina-rs/pina/issues/487), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Drop duplicated ATA derivations from hot paths

_Packages:_ _pina_

The canonical associated-token-address search costs roughly 1,500 CU per call on Solana because every attempt re-hashes the seeds and re-runs the point-decompression check, and the total scales with how far the address's canonical bump sits below 255. Two handlers paid that search twice for the same account in one instruction:

- `vesting_program`'s `Claim` asserted the vault was the schedule's associated token account in the validation chain and then derived the identical `(wallet, mint, token program)` tuple again when it read the vault balance. The chain assert is gone; the balance load (`as_associated_token_account`) calls the exact same address validation and still rejects a caller-supplied account, which is the property that stops the schedule's signature from draining a foreign vault. The check runs before any state mutation or CPI.
- `vesting_program`'s `Cancel` had the same assert-then-load pair for the refund vault. The chain assert is gone and the refund-balance load is the vault's only derivation, again ahead of the `cancelled` write and every CPI.

Measured on the Surfpool simulation maximum (the same statistic the performance policy enforces): `vesting_program/claim` 22,202 to 20,642 (-1,560, -7.0%) and `vesting_program/cancel` 29,281 to 27,722 (-1,559, -5.3%). Failure attribution is preserved: the surviving load calls the identical `assert_associated_token_address` the removed chain step called, so a substituted vault still fails with `InvalidSeeds`.

`escrow_program`'s `Take` was audited for the same shape and deliberately left alone: its `taker_ata_b` derivation is the account's only canonical pin (the handler's `CreateIdempotent` CPI derives the maker's ATA, and the transfer CPI only proves signer authority), so removing it would let a taker pay from any mint-B account they control. Two adversarial Surfpool cases added here prove both sides: a foreign vault is rejected by both vesting handlers with no state change, and `Take` rejects both a foreign and a funded non-canonical taker-controlled token-B account.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #487](https://github.com/pina-rs/pina/pull/487) · _Related issues:_ [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Retry the lint driver probe while the kernel reports it busy

_Packages:_ _pina_

`pina lint` starts the driver it just installed to check that it loads. The kernel refuses an `exec` while a write descriptor for the same file is still open — including one a concurrent fork inherited — and the install-then-probe sequence can overlap with that window, so the probe failed with a busy error on a driver that was perfectly runnable. The spawn now retries briefly for that one error and fails immediately for anything else, which also stops the driver tests from flaking under a parallel test run.

`pina` carries no behavior change in this release line; the entry records the added test coverage for the public `into_discriminator!` macro.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #461](https://github.com/pina-rs/pina/pull/461) · _Related issues:_ [#457](https://github.com/pina-rs/pina/issues/457), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Reject empty escrow offers and prove the maker is writable

_Packages:_ _pina_

`escrow_program`'s `Make` handler now rejects an offer whose `amount_a` or `amount_b` is zero with a new `EscrowError::EmptyOffer` (code 2), before any account is created or any token moves. A zero `amount_b` let a maker escrow token A for nothing, and a zero `amount_a` let a taker receive the vault for nothing; both are fat-finger shapes rather than real offers. The variant is new rather than a reuse of `OfferKeyMismatch` or `TokenAccountMismatch`, because wire values are part of the program ABI and remapping an existing code would change what deployed clients decode. The doc comment on the variant becomes the message in the regenerated Codama IDL and the Rust, JavaScript, and Dart clients.

`Take` now asserts the maker is writable next to the existing address check, so a read-only maker fails with Pina's own `InvalidAccountData` diagnostic instead of a generic runtime failure from the vault or escrow close CPIs. The `&mut AccountView` field already enforced this at parse time, so the assert is defense in depth: the test passes with it removed. It costs 16 CU on `Take` (32,241 to 32,257), which is the price of keeping the requirement visible in the handler, and the maker is credited twice there (vault rent and escrow rent).

Two Surfpool cases cover the behavior: one asserts `EmptyOffer` and that no balance moves and no account is created, and one presents a read-only maker through a non-payer keypair and asserts the failure plus unchanged escrow, vault, and taker balances.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #457](https://github.com/pina-rs/pina/pull/457) · _Related issues:_ [#442](https://github.com/pina-rs/pina/issues/442), [#448](https://github.com/pina-rs/pina/issues/448), [#456](https://github.com/pina-rs/pina/issues/456), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Rename `pina migrations make` to `pina migrations create`

_Packages:_ _pina_, _pina_macros_, _pina_skill_

`pina migrations make` is now `pina migrations create`. The old spelling is not kept as an alias: the subcommand parses as an unknown command, so a script still calling `make` fails loudly instead of appearing to work.

The rename reaches every surface that named the command. Compiler diagnostics from `pina_macros` and the `pina_abi` document readers, the `pina migrations` help text, `pina init`'s scaffolded next steps, and the growth warnings `pina migrations check` and `status` print all say `create` now. Docs, the bundled `pina_skill` reference, and the migration walkthrough script follow.

The internal API moved with it: `pina_cli::migrations::make_migrations` is `create_migrations`, `make_migrations_with_answers` is `create_migrations_with_answers`, and the `MakeMigrationsOutput` result struct is `CreateMigrationsOutput`. `MigrationCommands::Make` is `MigrationCommands::Create`.

Two things deliberately did not change. Checked-in transition files keep their recorded `@generated by pina migrations make` header, because their bytes are pinned by SHA-256 in `migrations/manifest.json` and rewriting a published transition is exactly the history rewrite the pin exists to prevent; the generator only writes that header for new transitions. Released changelog and publication records keep the historical command name as written.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #475](https://github.com/pina-rs/pina/pull/475) · _Related issues:_ [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Close the remaining audit findings in the example programs

_Packages:_ _pina_

`multisig_program` closes three findings. `MultisigImport` binds its provenance: the legacy account must sit at the PDA its parsed `create_key` derives under the caller-named legacy program, and the holder of that `create_key` must sign the import, so a fabricated account carrying a borrowed roster of keys that never consented no longer imports (the instruction gains the `legacy_create_key` signer account). `ConfigAuthorityExecute` rejects `AddSpendingLimit` actions with a new `SpendingLimitRequiresProposal` error — creating an allowance moves vault funds, which stays behind threshold and timelock even in controlled mode, so the config authority manages configuration rather than custody. `VaultExecute` additionally protects every program-owned writable non-signer account, not just the multisig and the executing proposal, so a vault message can no longer write another proposal or a spending limit through a nested CPI.

`escrow_program` gains a maker `Cancel` (discriminator 3) that refunds the full vault balance and closes both accounts, so a maker is no longer stranded until a taker appears. `prop_amm_program`'s `Update` now accepts the oracle's stored authority in addition to the benchmark's static key, making `RotateAuthority` mean what it says — previously the rotated key could never publish a price. The multisig readme documents the permissionless `ConfigInitialize` race (initialize the config in the deployment transaction or a sniper owns the fee treasury) and the spending-limit rules, and the staking readme documents the same first-initializer shape for pool creation.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #483](https://github.com/pina-rs/pina/pull/483) · _Related issues:_ [#472](https://github.com/pina-rs/pina/issues/472), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Align the advisory gates on deny.toml

_Packages:_ _pina_cli_

`security:deny` ran `cargo-deny check bans licenses sources`, so the `[advisories]` section of `deny.toml` — and the four suppressions it documented — never executed. The task now runs the advisories check with `--workspace`, because cargo-deny's default graph roots at the workspace members' normal dependencies and therefore omits the dev/test stack (surfpool, litesvm, mollusk, solana-runtime) where every suppressed advisory actually lives. Without `--workspace` the check cannot see them at all.

`security:audit` carried a second, different seven-id ignore list. `deny.toml` is now the single source of advisory policy: the task reads the `[advisories] ignore` array out of `deny.toml` and passes each id to `cargo-audit`, so the two gates cannot drift. Every suppression in that array carries a reachability justification and a review date, and each needs a tracking issue filed on the repository — the entries are all dev/test-only today, verified with `cargo tree -i <spec> -p pina -p pina_abi -p pina_macros -p pina_cli` and the `--workspace` cargo-deny run, but a file cannot open issues on its own.

The `[advisories]` section also needed the `RUSTSEC-2021-0139`, `RUSTSEC-2024-0375`, `RUSTSEC-2024-0384`, `RUSTSEC-2020-0016`, `RUSTSEC-2025-0134`, and `RUSTSEC-2026-0173` entries that only the old cargo-audit list had, so moving advisories into the deny gate does not weaken it.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #457](https://github.com/pina-rs/pina/pull/457) · _Related issues:_ [#442](https://github.com/pina-rs/pina/issues/442), [#448](https://github.com/pina-rs/pina/issues/448), [#456](https://github.com/pina-rs/pina/issues/456), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

- **pina_cli**: **Stop the deploy stdin test racing a startup deadline.** The test that proves `solana` inherits a closed stdin polled the child against a three-second deadline, which Pina's `cargo metadata` project discovery exceeded on a loaded runner. It now waits for the marker the fake `solana` writes after reading EOF and keeps a thirty-second deadline purely as a hang bound. Test-only; no release note. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #469](https://github.com/pina-rs/pina/pull/469) · _Related issues:_ [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Close the shadow-PDA and discriminator-collision gaps

_Packages:_ _pina_cli_renderer_, _pina_codama_renderer_, _pina_cpi_renderer_, _pina_profile_, _pina_sdk_ids_, _pina_test_, _pina_codama_nodes_, _pina_codama_renderer_cpi_, _pina_codama_renderer_cli_, _pina_skill_

Fixed-account `#[pda]` schemas now generate `load_checked_pda` and `load_checked_pda_mut` alongside the stored-bump `load_pda` pair. The checked loaders search the seeds for the canonical bump and reject both an account at any other address and a stored bump that is not canonical — the fixed-account counterpart of the compact family's `with_checked_pda`, and previously the one PDA family with no canonical option at all. The audit proved the gap executable: a shadow account created at a noncanonical bump whose stored bump field matches passes `load_pda` byte for byte, so a program whose seeds do not bind a required signer accepts the shadow and the canonical account as the same logical entity (`crates/pina/tests/audit_adversarial.rs`). The stored-bump loaders keep their single-derivation cost and their documentation of when they are safe.

A new deny lint `deny_colliding_account_discriminators` closes the other proven framework finding. Discriminators are author-chosen integers and rustc only rejects duplicates within one enum, so two account enums that agree on a value and a serialized width pass every typed loader check — owner, discriminator, exact size — and either account deserializes as the other (the sealevel-attacks type-cosplay class; proven executable in the same test file). The lint collects every generated `impl HasDiscriminator` for types that also implement pina's account traits, evaluates the `VALUE` const and the repr width, and denies any value claimed by two different account types. Events share the trait shape but live in the log namespace, so they are excluded by construction. A UI fixture pair pins the collision and the clean case, and the lint ships in the catalog with the CLI's `lints.json`, `--explain` reference, and the docs page updated to match.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #483](https://github.com/pina-rs/pina/pull/483) · _Related issues:_ [#472](https://github.com/pina-rs/pina/issues/472), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

- **pina_cpi_renderer**: **Derive the scaffold release-line test from the crate version.** `scaffold_declares_pina_from_the_configured_source` computes the expected `pina` pin from `CARGO_PKG_VERSION` the same way `ScaffoldDependency::Published` renders it, so the assertion follows the crate's release line instead of holding a hard-coded `0.19` that the next version bump would leave behind. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #490](https://github.com/pina-rs/pina/pull/490) · _Related issues:_ [#459](https://github.com/pina-rs/pina/issues/459), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)
- **pina_codama_nodes**: **Pin the client contract test to the released surfaces.** The vesting and staking clients gained accounts in this release (the claim clock sysvar and refund path, the staking reward vault), so the package's contract test pins the new slot counts and roles. Test-only; no release note. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #457](https://github.com/pina-rs/pina/pull/457) · _Related issues:_ [#442](https://github.com/pina-rs/pina/issues/442), [#448](https://github.com/pina-rs/pina/issues/448), [#456](https://github.com/pina-rs/pina/issues/456), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)
- _Packages:_ _pina_cli_npm_, _pina_cli_darwin_arm64_, _pina_cli_darwin_x64_, _pina_cli_freebsd_x64_, _pina_cli_linux_arm64_gnu_, _pina_cli_linux_arm64_musl_, _pina_cli_linux_x64_gnu_, _pina_cli_linux_x64_musl_, _pina_cli_win32_arm64_msvc_, _pina_cli_win32_x64_msvc_ **Document the lint-driver origin overrides as operator-only.** `PINA_LINT_DRIVER_RELEASE`, `_REPO`, and `_BASE_URL` redirect the driver download and its checksum together, so they are a trusted-origin control rather than a convenience knob: whatever serves the override chooses which binary the CLI runs. The constants now say so, which is the documentation half of the 2026-09-21 audit's supply-chain finding; the version-pinned `npx` renderer fetches stay registry-trust-by-design. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #483](https://github.com/pina-rs/pina/pull/483) · _Related issues:_ [#472](https://github.com/pina-rs/pina/issues/472), [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Read transition offsets from the stored schema

_Packages:_ _pina_skill_

A generated automatic transition derived its byte offsets from a source schema with dropped and renamed fields already resolved. The bytes it edits are the stored layout, where a dropped field still occupies its space, so any field after a removal was read from the wrong offset and a field after a rename could be read from the wrong one too. The destination validation accepted the result whenever the shifted bytes still formed a valid layout, which made the corruption silent: `{ a, b, c } -> { a, c }` copied `a` to `a` and left `c` reading the old `b`. `SOURCE_SIZE` was wrong in the same way, understating the stored payload.

The planner now proves a transition from the stored schema against the developer's resolved intent and emits its proof: surviving fields copy from their stored offsets, dropped fields keep occupying their bytes, and every stored field must be either copied or explicitly discarded. A change that no single copy order can express — one field moving right while another moves left, a same-name type change, two destination fields reading one stored field — falls back to a manual transition instead of emitting bytes its own proof does not justify.

Fixed-layout accounts gain a manual escape hatch. `--manual <field>` names an added field whose conversion the developer writes. The recorded transition mode and renames carry that intent, so repeated `make` runs keep the authored body instead of regenerating an automatic transition over it. Pairing it with `--rename` allows a rename whose type changed, which a verbatim byte copy cannot express; the previously impossible "combine `first_name` and `last_name` into `name`" migration is now a generated manual draft with the correct stored sizes. Contradictory answers fail closed in both directions, including across the persisted `[migrations.answers]` table.

A generated manual draft now carries an offset table in its header: one row per field with its payload-relative range in the stored layout and in the destination, `removed` for acknowledged discards, and prefix notes for compact tails. The developer implementing the body can see at a glance which bytes can move and which stay put.

A recorded manual transition now scopes itself to the hop it was written for. Previously the recorded mode seeded the _next_ adjacent change too, so any hop after a hand-written transition was branded manual forever, even one the byte-level proof fully justifies — removing a field two versions after a narrowing conversion wrongly demanded another manual body. Repeated `make` runs over the manual hop's own draft still replay its recorded mode, so authored bodies remain stable.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #481](https://github.com/pina-rs/pina/pull/481) · _Related issues:_ [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

#### Generate every repository client with `pina generate`

_Packages:_ _pina_skill_

`pina generate` supersedes `pina codama generate`, which is removed. It discovers a project through its `pina.toml`, refreshes the IDL, and renders only the configured client ecosystems, so a repository generates its clients by running the command once per project instead of through a second command with its own path flags. The bundled skill reference documents the loop.

Dogfooding this path in the repository surfaced a bug in shared Dart CLI packages: `pina generate` published the whole staged `bin/` directory for each program, so generating one project deleted the entrypoints of every other project sharing the package. Only the single entrypoint owned by the invocation is published now.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #474](https://github.com/pina-rs/pina/pull/474) · _Related issues:_ [#491](https://github.com/pina-rs/pina/issues/491), [#492](https://github.com/pina-rs/pina/issues/492), [#494](https://github.com/pina-rs/pina/issues/494)

## [0.19.0](https://github.com/pina-rs/pina/releases/tag/v0.19.0) (2026-09-18)

Grouped release for `core`.

### Breaking Changes

#### Split the compact PDA loader by bump verification

_Packages:_ _pina_, _pina_macros_

A compact account with `#[pda(..., bump = bump)]` now generates two closure-scoped loaders instead of one, because the single loader could not serve both a fast read and a trustless one.

`Type::with_pda` keeps its name and derives the address once from the account's own stored bump, so it performs a single `create_program_address` instead of searching bump values from 255 down. The search was the most expensive part of loading a compact PDA, and the common case already had the bump on hand: every compact PDA this program creates went through `CreateCompactProgramAccount` or `CreateCompactProgramAccountWithBump`, and both reject a noncanonical bump, so the stored field is canonical for accounts the program itself wrote.

The new `Type::with_checked_pda` keeps the previous behavior exactly — it searches the seeds for the canonical bump and rejects both an account at any other address and a stored bump that is not that canonical bump. It is the only compact loader that rejects a shadow account.

The distinction matters because a stored-bump check cannot prove namespace uniqueness on its own. A creation instruction that accepts a bump proves only that the supplied bump derives the account's address; an attacker who calls it again with a different valid bump derives a second, still-empty address, so the emptiness check passes and two accounts exist for one logical seed namespace. Canonical derivation finds one of them, and the other is invisible to it. Only a canonical search on read rejects the second one.

Choose between them by who picks the account. Use `with_pda` when the address is already established — a per-signer namespace whose handlers require that signer — and `with_checked_pda` when an untrusted caller chooses which account the handler loads, or when the program must be certain exactly one address exists for the seeds. A caller that relied on `with_pda` rejecting noncanonical bumps should switch to `with_checked_pda`; the change is a rename for that case, not a rewrite.

The CLI's validation parser recognizes `with_checked_pda` as a PDA loader alongside `with_pda`, so IDL account properties are unchanged either way.

Three examples are fixed alongside the loader change, because each created a PDA that a noncanonical bump could duplicate:

`staking_rewards_program` takes a bump for its pool and its positions, and its pool seeds are `[pool, stake_mint, reward_mint]` — no signer. `InitializePool` requires the caller to sign, but that signature authorizes the creator and not the namespace, so anyone could pass a noncanonical bump and create a shadow pool for an existing mint pair with themselves as admin, at an address canonical derivation never returns. Every read validates stored fields rather than the seeds, so the shadow pool was fully functional; its vaults are ATAs of its own address, so the attacker controlled them outright. Position seeds are `[position, pool, owner]`, and a duplicate position doubled the reward accrual because the math is flat per position with no pro-rata term. Both now use `CreateProgramAccountWithBump`.

`pina_bpf_program`'s `CreatePda` creates from the global `[SEED_STATE_PREFIX]` with no signer at all, so a noncanonical bump minted unlimited shadow "State" singletons. It now uses `CreateProgramAccountWithBump`.

The remaining examples that pass a bump to `CreateProgramAccountWithUncheckedBump` are creator-gated: their seeds bind the signer the handler requires, so a duplicate is confined to the namespace of the party who could already create it, and no third party can be substituted into a later read. Each site now carries a comment recording that argument.

Two adversarial tests are added for the staking program and one for `pina_bpf_program`, and each was confirmed to fail against the previous code before the fix landed. The existing `pina_bpf` test paired the canonical address with a wrong bump, which even a single-derivation check rejects; it never covered a _valid_ noncanonical bump's own address, which is the actual shadow.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #442](https://github.com/pina-rs/pina/pull/442)

#### Name account decode failures and guard migration wire format

_Packages:_ _pina_, _pina_cli_

A fixed-account decode failure reported `InvalidAccountData` for both a length mismatch and a discriminator mismatch, so a stale or un-migrated representation was indistinguishable from bytes of a different type — the failure mode that makes a migration-envelope change undiagnosable from a client. The reader generated for `#[account]` now reports `InvalidAccountSize` (`0xFFFF_FFFB`) for a length mismatch and `InvalidDiscriminator` (`0xFFFF_FFFF`) for a discriminator mismatch, as does `as_account`'s own size check. A stale or future envelope already reported `MigrationRequired` and `InvalidMigrationVersion`; those codes now stay distinguishable from a structural failure too.

##### Breaking change

The account reader's error codes change on the wire: `try_from_bytes` for a `#[account]` type now returns `InvalidAccountSize` (`0xFFFF_FFFB`) for a length mismatch and `InvalidDiscriminator` (`0xFFFF_FFFF`) for a discriminator mismatch, where both previously returned `InvalidAccountData`. A client branching on the old code must handle both new ones. Nothing is deployed on mainnet yet, which is why this lands as a major rather than needing a migration window.

The two failures are deliberately _not_ split on the generic trait defaults (`try_from_bytes_mut`, `validate_account_data`) or on the instruction and event readers. Splitting the generic defaults measured compute-unit regressions of 1-11 CU across example suites that load accounts, and `as_account` already validates size before it reaches them, so those callers keep a precise error either way. Instructions and events keep `InvalidInstructionData` for a length mismatch because they describe payload bytes rather than an account size. Accepted paths are unchanged from before; only the rejected arm differs, and both error constructions live in `#[cold] #[inline(never)]` functions.

Generated Dart clients now fail closed when an account the IDL marks as envelope-aware has no migration-version read to harden. The hardener previously treated "statement not found" the same as "already hardened" and shipped the generic constant decoder unchanged, so decoding could silently skip the version check. This mirrors the JavaScript hardener's generation-time assert.

`pina migrations make` writes a machine-checked `tests/abi_layout.rs` from the manifest, recording each contract's envelope geometry (`DISCRIMINATOR_BYTES`, `VERSION_OFFSET`, `VERSION_BYTES`, `MIGRATION_HEADER_SIZE`), payload size with `SIZE` derived from it, and every fixed field's absolute offset. A generated `layout_guard` module asserts those sizes against the values the macros computed for the current source and checks the manifest program id against `declare_id!`. `pina migrations check` fails with `AbiLayoutTestStale` or `AbiLayoutTestMissing` when the file no longer matches, so a layout change that forgets to regenerate goes red in the same pull request. The shared check used by `pina build` and `pina migrations status` is unchanged, so neither blocks on a guard file that predates it.

On a program that already has published deployments, `pina migrations make` refuses to record a first-time envelope for contracts that did not carry one, listing them and requiring `--envelope-ack`. Widening `[migrations].auto` — say from accounts to accounts and events — shifts bytes for every affected contract, so the command asks before recording it. A program with nothing published still envelops freely.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #429](https://github.com/pina-rs/pina/pull/429)

### Features

#### Add admin-key and oracle security lessons and a drain lint

_Packages:_ _pina_, _pina_cli_, _pina_lints_

The security guide grows two lessons grounded in exploits from recent years: `11-admin-key-compromise` (Raydium 2022, DEXX 2024, Drift 2026) shows a vault where one leaked key sweeps every lamport and redirects the program in a single signature, and rebuilds it with the containment real protocols shipped — a guardian-gated pause that cannot move funds, a per-window withdrawal cap on the Mango v4 `net_borrow_limit` shape, dual-control unpause, and two-phase authority rotation; `12-oracle-integrity` (Loopscale 2025, Makina 2026) shows a market whose price feed passes ownership checks yet still prices loans, because the configured oracle address is ignored and staleness is unchecked, and secures it with feed pinning plus a Clock-driven staleness bound. The research mapping every cited incident to its vulnerability class and mitigation lives in `security/incidents-2023-2026.md`.

The lint catalog gains `require_guarded_full_balance_drain` (warn), which flags instruction handlers that can sweep an account's entire balance to a recipient with no pause, circuit-breaker, or close intent in sight — the exact shape the cited drains used — and `require_checked_asset_arithmetic` now also denies `<<`/`>>` and `<<=`/`>>=` on asset-named values with `checked_shl`/`checked_shr` suggestions, closing the shift-overflow family that broke Cetus. The new lint runs clean across every example and secure lesson, and fires on the new admin-key insecure fixture.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #416](https://github.com/pina-rs/pina/pull/416) · _Related issues:_ [#424](https://github.com/pina-rs/pina/issues/424)

#### Emit event records to the transaction log

_Packages:_ _pina_, _pina_macros_, _pina_test_

`#[event]` structs now generate an `emit` helper that writes a validated `[discriminator][schema version][payload]` record to the `Program data:` transaction log:

```rust
MyEvent::emit(|event| {
	event.data = 5;
	event.label = *b"hello\0\0\0";
	Ok(())
})?;
```

Generated Rust, TypeScript, and Dart clients already shipped decoders for those log lines, but nothing on chain produced them. Programs had to build the record bytes themselves and had no supported way to publish them, so an event type could be declared, validated, and generated into three clients while never reaching an indexer. `emit` closes that gap: it builds the record through the same generated `initialize` path that `try_from_bytes` validates, so an emitted record always decodes against the current schema, and it publishes the whole envelope as one `sol_log_data` slice so the base64 payload is decodable.

`emit` requires Pina's `logs` feature. A build without it returns `ProgramError::UnsupportedSysvar` rather than dropping the record, so a misconfigured program fails loudly instead of appearing to emit.

`events_program` now emits through this helper, and its Surfpool suite asserts that each instruction produces exactly one decodable `Program data:` record and that the generated client reconstructs the configured field values. The example enables the `logs` feature, which it previously lacked.

`pina_test::ProgramTest` gains `simulate_logs`, which simulates one instruction and returns the program log lines it produced. Assertions can now read `Program data:` records without a separate RPC dance, which is how the new example tests observe emission.

The Pina skill documents the `emit` helper, its `logs` feature requirement, and the log-size constraint on emitted records.

##### Compute units

Emitting costs compute that the broken behavior never spent: the three `events_program` instructions move from 60/61/61 CU to 298/298/297 CU, which is `sol_log_data` for a 17-byte record. `scripts/compute-unit-policy.json` records those as approved runtime totals. This needs sign-off: the increase is the feature working, not framework overhead, and no other example is affected.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #423](https://github.com/pina-rs/pina/pull/423)

- _Packages:_ _pina_, _pina_cli_ **Carry error messages into IDLs and generated clients.** Every example program's `#[error]` variants now carry doc comments, so the Codama IDL for each carries a real message instead of an empty string. 32 of the 42 error nodes across the checked-in IDLs had `"message": ""`, which generated clients render as a bare code — an explorer or logging stack could say "custom program error 0x1770" but not "offer key mismatch". A new `codama_idls` test fails when an `#[error]` variant has no doc comment, listing every undocumented variant by program and name. `custom_errors_program`'s `HelloNoMsg` stays deliberately undocumented because it is the Anchor-parity fixture for exactly this case, and the test exempts it by name. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #431](https://github.com/pina-rs/pina/pull/431)

#### Generate the entrypoint from the discriminator enum

_Packages:_ _pina_, _pina_cli_, _pina_macros_

`#[discriminator(entrypoint)]` turns the instruction enum into the program entrypoint, so a program stops hand-writing the discriminator → accounts → `process` match, the account-count constant that goes with it, and the reserved `Migrate` ladder. Variant `Foo` routes to `FooAccounts` unless a `#[dispatch(accounts = BarAccounts)]` override says otherwise.

Everything is generated as associated items on the enum, so nothing is added to the surrounding module and no free function can collide with the program's own items:

```rust
#[discriminator(entrypoint)]
pub enum CounterInstruction {
	Initialize = 0,
	Increment = 1,
}

nostd_entrypoint!(CounterInstruction::process_instruction);
```

`CounterInstruction::MAX_INSTRUCTION_ACCOUNTS` is derived rather than set by hand: it is the largest `ACCOUNT_BOUND` across the routed accounts structs, saturated at `pinocchio::MAX_TX_ACCOUNTS`. A `#[cfg(test)]` assertion block makes the constant verify itself, replacing the contract test each consumer used to write. Keep the entrypoint's default account array — sizing it to the constant would make the loader skip extra accounts instead of letting `finish_exact` reject them. The generated entrypoint is `#[inline(always)]` like the dispatchers it replaces; pass `inline = "hint"` for the plain `#[inline]` spelling when that is what the program was measured with, because the two are not equivalent at the codegen level.

At most one enum per program may opt in; a module-level marker turns a second one into a compile error. Custom entrypoint behavior stays available: a program that needs its own wiring can call `CounterInstruction::process_instruction` from wherever it prefers, or skip the flag entirely.

`#[derive(Accounts)]` now reports `ParseAccounts::ACCOUNT_BOUND`: one slot per positional field, one for a `#[pina(remaining)]` slice, and the nested struct's bound folded in. Hand-written parsers keep the `UNBOUNDED` sentinel so they can never understate what a program reads.

`migrations(Account, ...)` plus `migrations_max_lamports = EXPR` emits `Self::process_migrate`, which routes the reserved all-ones `Migrate` instruction over the declared slot order. The order becomes a typed declaration instead of a comment beside a run of `run_optional` calls, and a contract named in it must appear in the checked-in manifest — a program with no manifest fails with the same `pina migrations make` remedy as a schema that opts into migrations. The reserved path validates the configured program id before migrating anything, so a mismatched id still returns `IncorrectProgramId`.

`pina idl` reads the annotation directly, because the generated match is invisible to a source parser. For the four converted examples the generated IDL is byte-identical to the checked-in fixtures, and all 24 tracked example programs build to byte-identical SBF binaries.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #440](https://github.com/pina-rs/pina/pull/440) · _Closed issues:_ [#434](https://github.com/pina-rs/pina/issues/434) · _Related issues:_ [#440](https://github.com/pina-rs/pina/issues/440)

#### Make the migration lamport budget optional

_Packages:_ _pina_, _pina_cli_, _pina_macros_

`migrations_max_lamports` no longer has to be declared to wire the reserved `Migrate` route. A program opts in with the entrypoint alone:

```rust
#[discriminator(entrypoint)]
pub enum ProgramInstruction {
	// …
}
```

The budget becomes a deliberate tightening rather than a required incantation. `MigrateAccount` and `MigrateContext` take `Option<u64>`; `None` declares no ceiling and the executor enforces none, which is safe because a transfer is never more than the rent deficit of a growth the runtime already caps at `MAX_PERMITTED_DATA_INCREASE`. Declaring a budget now means "refuse a migration costlier than this", not "permit rent at all".

The reserved route calls the `account-resize` executor, so a program that serves migrations needs that feature. `pina init` now scaffolds `pina = { …, features = ["account-resize", "logs", "derive"] }`, and the generated code references a constant named `ACCOUNT_RESIZE_FEATURE_REQUIRED_FOR_MIGRATE_ROUTE`, so enabling the route without the feature reports the feature to enable instead of an unresolved `MigrateContext`.

The `migrations(A, B)` list remains an optional override, still the only way to batch several accounts of one contract in a sweep.

`MigrateAccount::max_lamports` and `MigrateContext::new` change from `u64` to `Option<u64>`, so downstream callers wrap the value they pass.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #448](https://github.com/pina-rs/pina/pull/448)

#### Accept typed fixed arrays `[T; N]` in zero-copy schemas

_Packages:_ _pina_, _pina_abi_, _pina_cli_, _pina_macros_

Schema fields can now declare typed fixed arrays instead of byte blobs with hand-rolled endian packing:

```rust
#[account(discriminator = LootboxKind)]
pub struct Rewards {
	pub outcome_weights: [u64; 8],
	pub mints: [Address; 4],
	pub flags: [bool; 2],
	pub nested: [[u8; 4]; 2],
	pub maybe: Option<[u64; 2]>,
}
```

Storage is `[PodT; N]` little-endian with no length prefix — `[u64; 8]` stores `[PodU64; 8]` exactly as the compiler lays it out, so existing byte-for-byte wire expectations hold and clients read plain little-endian integers. Validation recurses per element, so restricted-domain elements such as `PodBool` are checked individually, and nested arrays compose. `[u8; N]` keeps its identity mapping and its bytes node in generated IDLs.

The grammar change is recursive: the element is classified by the same closed rules as any other fixed field, which means typed arrays accept audited scalars, `Address`, `PodU*`/`PodI*`/`PodBool`, fixed-point types, and nested arrays, while still rejecting `char`, `NonZero*`, custom `ZcField` mappings, and non-literal lengths with a pointed diagnostic (`[T; N]` array elements must be fixed Pina schema types). Compact accounts accept typed arrays as inline header fields, and generated patch builders take native or pod spellings (`.weights([5, 6])` and `.weights([PodU64::from(5), PodU64::from(6)])` both compile) through a new `IntoPodArray` conversion that mirrors the existing `IntoPodOption`.

`pina_cli` maps typed arrays to fixed-count Codama `ArrayTypeNode`s and computes their sizes element-wise, and `pina_abi`'s migration manifest physical layout now sizes `[T; N]` by composing the element size with the literal length (previously only `[u8; N]` was sized, and nested arrays were mis-split at the first `;`). This release requires `pinapod` 0.4.0, which is where the generalized `ZcElem`, `ZcValidate`, and `ZcField` array impls live.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #432](https://github.com/pina-rs/pina/pull/432)

#### Split the compact PDA loader by bump verification

_Packages:_ _pina_cli_

A compact account with `#[pda(..., bump = bump)]` now generates two closure-scoped loaders instead of one, because the single loader could not serve both a fast read and a trustless one.

`Type::with_pda` keeps its name and derives the address once from the account's own stored bump, so it performs a single `create_program_address` instead of searching bump values from 255 down. The search was the most expensive part of loading a compact PDA, and the common case already had the bump on hand: every compact PDA this program creates went through `CreateCompactProgramAccount` or `CreateCompactProgramAccountWithBump`, and both reject a noncanonical bump, so the stored field is canonical for accounts the program itself wrote.

The new `Type::with_checked_pda` keeps the previous behavior exactly — it searches the seeds for the canonical bump and rejects both an account at any other address and a stored bump that is not that canonical bump. It is the only compact loader that rejects a shadow account.

The distinction matters because a stored-bump check cannot prove namespace uniqueness on its own. A creation instruction that accepts a bump proves only that the supplied bump derives the account's address; an attacker who calls it again with a different valid bump derives a second, still-empty address, so the emptiness check passes and two accounts exist for one logical seed namespace. Canonical derivation finds one of them, and the other is invisible to it. Only a canonical search on read rejects the second one.

Choose between them by who picks the account. Use `with_pda` when the address is already established — a per-signer namespace whose handlers require that signer — and `with_checked_pda` when an untrusted caller chooses which account the handler loads, or when the program must be certain exactly one address exists for the seeds. A caller that relied on `with_pda` rejecting noncanonical bumps should switch to `with_checked_pda`; the change is a rename for that case, not a rewrite.

The CLI's validation parser recognizes `with_checked_pda` as a PDA loader alongside `with_pda`, so IDL account properties are unchanged either way.

Three examples are fixed alongside the loader change, because each created a PDA that a noncanonical bump could duplicate:

`staking_rewards_program` takes a bump for its pool and its positions, and its pool seeds are `[pool, stake_mint, reward_mint]` — no signer. `InitializePool` requires the caller to sign, but that signature authorizes the creator and not the namespace, so anyone could pass a noncanonical bump and create a shadow pool for an existing mint pair with themselves as admin, at an address canonical derivation never returns. Every read validates stored fields rather than the seeds, so the shadow pool was fully functional; its vaults are ATAs of its own address, so the attacker controlled them outright. Position seeds are `[position, pool, owner]`, and a duplicate position doubled the reward accrual because the math is flat per position with no pro-rata term. Both now use `CreateProgramAccountWithBump`.

`pina_bpf_program`'s `CreatePda` creates from the global `[SEED_STATE_PREFIX]` with no signer at all, so a noncanonical bump minted unlimited shadow "State" singletons. It now uses `CreateProgramAccountWithBump`.

The remaining examples that pass a bump to `CreateProgramAccountWithUncheckedBump` are creator-gated: their seeds bind the signer the handler requires, so a duplicate is confined to the namespace of the party who could already create it, and no third party can be substituted into a later read. Each site now carries a comment recording that argument.

Two adversarial tests are added for the staking program and one for `pina_bpf_program`, and each was confirmed to fail against the previous code before the fix landed. The existing `pina_bpf` test paired the canonical address with a wrong bump, which even a single-derivation check rejects; it never covered a _valid_ noncanonical bump's own address, which is the actual shadow.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #442](https://github.com/pina-rs/pina/pull/442)

- **pina_cli**: **Deploy from verified input snapshots.** Copy deployment artifacts and signer keypairs into a private snapshot, verify the copied bytes against the approved plan, and keep that snapshot alive while the deployment command runs. Concurrent replacement of the original files can no longer change what the child process receives after pre-execution validation. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #454](https://github.com/pina-rs/pina/pull/454)

#### Derive the reserved `Migrate` ladder from the manifest

_Packages:_ _pina_cli_, _pina_macros_

The reserved `Migrate` instruction's account ladder is now derived instead of declared. A program opts into the route with `migrations_max_lamports` alone:

```rust
#[discriminator(entrypoint, migrations_max_lamports = MAX_INLINE_MIGRATION_LAMPORTS)]
pub enum ProgramInstruction {
	// …
}
```

Slots come from `migrations/manifest.json` — one per enveloped account contract, in the manifest's identity-sorted order, which is exactly the order generated clients compose. The endpoint and its callers therefore cannot disagree about slot assignment, and adding an account no longer requires editing the entrypoint.

An explicit `migrations(A, B)` list stays supported as an override. It is the only way to expose several accounts of the _same_ contract in one sweep, because the manifest records contracts rather than account instances; `examples/migrations_program` keeps its list for that batching demo. Listing contracts without a budget is still a configuration error, because the budget is program policy and a default would silently misprice rent transfers.

`pina build`, `pina idl`, and `pina doctor` now fail closed when more than one discriminator enum declares `entrypoint`, naming every offending enum. The proc macro cannot detect this on its own — separate macro invocations share no state — so the earlier symptom was a duplicate-symbol link error during the SBF build.

The bundled skill and `docs/src/migrations/flow.md` document the derived default, the batching override, and the single-entrypoint rule.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #448](https://github.com/pina-rs/pina/pull/448)

- **pina_cli**: **Reject symlinked generator destinations.** Reject generation output paths when an existing path component is a symbolic link or Windows reparse point. Overwrite mode can no longer resolve a linked ancestor and remove a directory outside the requested output tree. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #453](https://github.com/pina-rs/pina/pull/453)

#### Render real-world foreign IDLs into CPI crates

_Packages:_ _pina_cli_, _pina_cpi_renderer_

`pina cpi` could already turn a Codama or Anchor IDL into a standalone CPI crate, but it only survived IDLs that Pina itself generated. Pointed at a real third-party program it failed immediately: Anchor routes most non-primitive arguments through `definedTypes`, and those tables nest structs, enums, options, length-prefixed collections, and maps.

The renderer now resolves `definedTypeLinkNode` references, and declares the structs and enums it needs as Rust types with their own `encode_into`, so nesting stays recursive instead of unrolling into the instruction body. Options, length-prefixed strings and byte slices, maps, tuples, and enums whose variants carry differently sized payloads are all encoded. Anchor's `omitted` optional-account strategy is accepted when every optional account is trailing, which is the only layout a fixed-size CPI account array can express; a mid-list optional account still fails with the instruction named.

An instruction whose arguments are all fixed-width keeps returning `[u8; LEN]` and its generated output is byte-identical to before, so existing clients do not change. Only when an argument's length depends on caller-supplied data does the instruction gain `MAX_DATA_LEN` and an `encode_into`/`invoke_signed` pair that takes a caller-owned buffer. The crate stays `no_std` and allocator-free either way.

Two formats are deliberately rejected rather than guessed at, with the reason in the error message. `shortU16` is a variable-length 1-3 byte prefix that Anchor reserves for on-chain account lengths, so a fixed-width little-endian write would disagree with Anchor's reader. Floating-point arguments are rejected because a `no_std` crate has no float ABI conversion; the generated writer would have to reinterpret raw bits and silently disagree with a reader expecting a float.

`pina import <name> --program-id <pubkey>` is the supported entry point. It reads the IDL from `--idl <file>`, `--url <url>`, or the cluster's canonical on-chain program metadata, renders the crate into `clients/cpi/<name>`, and stamps the generated README with the IDL's SHA-256, the source it came from, and the generator version. Re-importing an unchanged IDL reports "already up to date" instead of rewriting the crate, and `--idl` plus `--url` together is rejected rather than silently preferring one.

The provenance digest is the point: a CPI crate is a copy of another program's interface, so without a recorded digest a reviewed crate can be regenerated from a different IDL with nothing in the diff to show it.

Each account in the IDL also becomes a read-only parser: a struct with the account's fields, its discriminator as a public constant, an encoded-size constant, a `matches` guard, and — when every field has a fixed offset — a `parse` that reads the fields out and returns `None` on a short buffer or a foreign discriminator. The Switchboard randomness account parses to `LEN = 408`, matching the hand-written `pina-rs/lootbox` parser byte for byte, so that crate can be regenerated instead of maintained. An account whose layout has a variable-width field still gets its struct and discriminator, but no parser: a partial one would read the wrong offsets, so the generated crate records the reason in a `PARSER_UNSUPPORTED` constant instead.

The generated crate also carries the trusted-program discipline the issue asks for: the target address is a compiled-in `Address` constant, `is_expected_program` compares an address against it for callers passing one in, and a generated unit test binds the constant to the address spelled in the IDL, so a swapped dependency cannot retarget every CPI in the crate without the source changing.

A new [docs page](../docs/src/cli/import.md) covers the workflow end to end: sources, generated API, provenance, supported and rejected argument shapes, and the optional-account rules.

`crates/pina_cpi_renderer/fixtures/` now holds four real IDLs — Switchboard On-Demand randomness, Metaplex Token Metadata, Meteora DLMM, and Squads v4 multisig — and `verify-codama-idls.sh` renders each one and compiles the result for `bpfel-unknown-none`. The Switchboard fixture is the capability benchmark from the hardening issue: its instruction discriminators, account counts, and encoded instruction lengths are asserted against the hand-written `pina-rs/lootbox` reference crate, and they match exactly.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #439](https://github.com/pina-rs/pina/pull/439) · _Closed issues:_ [#436](https://github.com/pina-rs/pina/issues/436)

#### Scaffold migrations for new projects

_Packages:_ _pina_cli_

`pina init` now enables ABI migrations by default. The generated `pina.toml` carries a `[migrations]` section with `version_type = "u8"` and `auto = true`, and the scaffold includes the `build.rs` that emits `cargo:rerun-if-changed=migrations/manifest.json`, so a policy flip re-expands the macros without a source edit.

The manifest is deliberately _not_ scaffolded. A recorded history is bound to the program address declared in the source, and a new project still carries the placeholder `declare_id!`, so pre-recording it would pin the history to an address the user is about to replace. `pina migrations make` remains the bootstrap step; the scaffolded next-steps output now lists it first and says to set the program address before running it. Nothing else changes: a project with an `auto` policy and no manifest already fails `pina build` and `pina migrations check` with the `pina migrations make` remedy, so it cannot be built unenveloped by accident.

`pina migrations status` reports the remaining version budget per contract — `account State v0 (draft, 255 version(s) remaining)` — and the same value reaches `status --json` and `check --json` as `versionsRemaining`. `VersionExhausted` now explains the remedy instead of stating the condition: versions are counted per contract, the width cannot be widened after the first publication, and the path forward is a successor contract with a new discriminator plus a bridge instruction.

New documentation in `docs/src/migrations/flow.md` covers version exhaustion end to end: why `u8` is the default, the pre-launch re-baseline that is the only widening path, and the successor-contract remedy that replaces history pruning — which a program cannot do, because it cannot enumerate its own accounts.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #446](https://github.com/pina-rs/pina/pull/446) · _Closed issues:_ [#444](https://github.com/pina-rs/pina/issues/444), [#445](https://github.com/pina-rs/pina/issues/445)

#### Make the lint driver work on any toolchain

_Packages:_ _pina_cli_

`pina lint` is no longer coupled to one exact nightly. A lint driver links the compiler's unstable `rustc_private` crates, so a driver only loads against the exact compiler revision it was built with: two dated nightlies that share a release line expose incompatible compiler libraries. Pina shipped one driver built for one pinned nightly, so a project on any other nightly could not lint at all, and a CLI installed with `cargo install pina_cli` got no driver because the prebuilt binary only travelled with the release archives.

`pina lint` now reads `rustc -vV` to identify the active compiler and resolves a driver for it, in order: `PINA_LINT_DRIVER_PATH`, a driver already cached for that commit hash, the driver bundled next to the CLI when it loads, and a download from the Pina release matching the CLI version. Asking a candidate driver to start _is_ the version check — a driver built for another compiler cannot load `librustc_driver` — so a driver that starts is by construction the right one, and one built for another nightly is skipped instead of failing deep inside cargo with a loader exit.

The cache is keyed by host triple and full compiler commit hash, so two nightlies coexist and a cached driver is never reused for a compiler it was not built with. Release drivers are published as standalone assets named `pina-lint-driver-<host>-<commit-hash>`, which makes the asset name the negotiation: a project on any other nightly asks for a name the release does not publish and gets a clear miss rather than a binary it cannot load. bitflip and kickjump can drop their toolchain and nixpkgs pins.

Two commands close the remaining gaps. `pina lint --build-driver` compiles the driver from the `pina_lints` release matching the CLI using the project's own toolchain, which covers a nightly Pina publishes no artifact for; it needs the `rustc-dev` and `rust-src` components and installs into the cache so later runs skip cargo entirely. `pina doctor` reports the active toolchain, the expected release, the resolved driver and how it was obtained, both search paths, and the one-line remedy when nothing matched — without downloading, because a diagnostic that populates a cache cannot be run to find out what is wrong. Every successful `pina lint` line names the driver that ran.

Blessing a deliberate exception now has a documented path. `pina lint --explain <LINT>` prints one lint's contract, why violating it is a vulnerability, and the sanctioned way to bless the pattern, and the same entries ship as a generated docs page whose sync with the CLI table is checked in `verify:docs`. Only lints with a documented exception suggest an `#[allow]`; the rest name the API or restructure that satisfies the contract.

The orphan `crates/pina_lints/src/lints/require_empty_before_init.rs` is deleted. The typed creation builders have enforced emptiness since the retirement of that lint, which removed it from the catalog and left only the unreferenced source file behind. The readme's lint catalog table, which had drifted a lint behind the registered set, is complete again and a test now keeps it that way.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #437](https://github.com/pina-rs/pina/pull/437) · _Closed issues:_ [#435](https://github.com/pina-rs/pina/issues/435)

#### Anchor pina.toml paths at the repository root

_Packages:_ _pina_cli_

Configured paths may now traverse upward with `..`, and a `{{root}}` anchor expands to the git working-tree top level, so a `pina.toml` nested in `programs/<name>/` can generate clients into a repository-level directory. `[project.paths]` declares named anchors (for example `crates = "{{root}}/crates"`) usable in `project.program`, `project.idl_dir`, `clients.output`, and every per-client `output`. Anchor values may only reference `{{root}}`; anchor names must match `[A-Za-z_][A-Za-z0-9_-]*` with `root` reserved, and unknown or unterminated anchors fail closed. The repository root is discovered with `git rev-parse --show-toplevel`, so linked worktrees resolve to the worktree itself, with a nearest-ancestor `.git` fallback when git is unavailable; it is consulted only when an anchor is actually used. Literal absolute paths stay rejected, symlinked components inside the trusted base stay rejected, and every generation-time guard (filesystem roots, symlink targets, git working-tree roots for `overwrite`) is unchanged. The project configuration reference now documents the path rules, per-target scaffolding ownership, the `[migrations]` table, and worked examples for each layout.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #449](https://github.com/pina-rs/pina/pull/449)

#### Report and scaffold the deployed-size settings

_Packages:_ _pina_cli_

`pina doctor` gains a `project.size-profile` check that names the two ways a program silently pays for bytes it does not ship. A second crate type — `["cdylib", "lib"]` — makes rustc refuse LTO, which measured 28.5% on one real program and +40% on another when lost; the check reports the crate types, the measured cost, and the remedy of moving shared logic into a separate crate. A `[profile.release]` without `lto` reports the single largest size reduction it is leaving on the table. A cdylib-only target with LTO passes.

`pina init` now scaffolds `panic = "abort"`, `strip = true`, and a `[profile.release.build-override]` block alongside the existing `lto` and `codegen-units` settings, so a new program starts from the profile that real programs arrived at by measurement. Build scripts and proc macros no longer run at the deployed program's opt-level. The crate-type stays `cdylib`-only, which the scaffold already documented as the default that keeps LTO working.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #430](https://github.com/pina-rs/pina/pull/430)

#### Name account decode failures and guard migration wire format

_Packages:_ _pina_macros_

A fixed-account decode failure reported `InvalidAccountData` for both a length mismatch and a discriminator mismatch, so a stale or un-migrated representation was indistinguishable from bytes of a different type — the failure mode that makes a migration-envelope change undiagnosable from a client. The reader generated for `#[account]` now reports `InvalidAccountSize` (`0xFFFF_FFFB`) for a length mismatch and `InvalidDiscriminator` (`0xFFFF_FFFF`) for a discriminator mismatch, as does `as_account`'s own size check. A stale or future envelope already reported `MigrationRequired` and `InvalidMigrationVersion`; those codes now stay distinguishable from a structural failure too.

##### Breaking change

The account reader's error codes change on the wire: `try_from_bytes` for a `#[account]` type now returns `InvalidAccountSize` (`0xFFFF_FFFB`) for a length mismatch and `InvalidDiscriminator` (`0xFFFF_FFFF`) for a discriminator mismatch, where both previously returned `InvalidAccountData`. A client branching on the old code must handle both new ones. Nothing is deployed on mainnet yet, which is why this lands as a major rather than needing a migration window.

The two failures are deliberately _not_ split on the generic trait defaults (`try_from_bytes_mut`, `validate_account_data`) or on the instruction and event readers. Splitting the generic defaults measured compute-unit regressions of 1-11 CU across example suites that load accounts, and `as_account` already validates size before it reaches them, so those callers keep a precise error either way. Instructions and events keep `InvalidInstructionData` for a length mismatch because they describe payload bytes rather than an account size. Accepted paths are unchanged from before; only the rejected arm differs, and both error constructions live in `#[cold] #[inline(never)]` functions.

Generated Dart clients now fail closed when an account the IDL marks as envelope-aware has no migration-version read to harden. The hardener previously treated "statement not found" the same as "already hardened" and shipped the generic constant decoder unchanged, so decoding could silently skip the version check. This mirrors the JavaScript hardener's generation-time assert.

`pina migrations make` writes a machine-checked `tests/abi_layout.rs` from the manifest, recording each contract's envelope geometry (`DISCRIMINATOR_BYTES`, `VERSION_OFFSET`, `VERSION_BYTES`, `MIGRATION_HEADER_SIZE`), payload size with `SIZE` derived from it, and every fixed field's absolute offset. A generated `layout_guard` module asserts those sizes against the values the macros computed for the current source and checks the manifest program id against `declare_id!`. `pina migrations check` fails with `AbiLayoutTestStale` or `AbiLayoutTestMissing` when the file no longer matches, so a layout change that forgets to regenerate goes red in the same pull request. The shared check used by `pina build` and `pina migrations status` is unchanged, so neither blocks on a guard file that predates it.

On a program that already has published deployments, `pina migrations make` refuses to record a first-time envelope for contracts that did not carry one, listing them and requiring `--envelope-ack`. Widening `[migrations].auto` — say from accounts to accounts and events — shifts bytes for every affected contract, so the command asks before recording it. A program with nothing published still envelops freely.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #429](https://github.com/pina-rs/pina/pull/429)

#### Assert the error a program returned

_Packages:_ _pina_test_

`pina_test::assert_custom_error` asserts that a program rejected an instruction with a specific custom code. It reads the structured `TransactionError` the harness already retains, so a test no longer matches rendered runtime text — the pattern one real consumer wrote by hand because the framework had no equivalent — and it cannot confuse the expected error with a different one that happens to share digits. The failure message names both the expected and the actual code, or reports the non-custom error that was returned instead. The expected code accepts anything convertible to `u32`, so a generated `#[error]` enum works directly.

The earlier assertion style — `assert!(!error.message().is_empty())` — proved only that _something_ failed, which passes even when the program fails for the wrong reason.

`pina_test::with_account_bytes` decodes a fetched account with the program's own generated reader instead of byte slicing. Tests otherwise assert `account.data[0]` for a discriminator and `account.data[2..]` for a field, which keeps passing against the wrong layout and cannot separate a decode failure from a value assertion. The helper is generic over the decoder's error type, so it adds no dependency from the test harness onto the framework, and the program's own error stays available to assert on.

`ProgramTest::time_travel_to_slot` and `time_travel_to_timestamp_millis` advance the Surfnet clock directly, so a time-dependent program branch is reachable without waiting for real slots or fabricating the `Clock` sysvar account. The timestamp helper names its unit deliberately: surfpool accepts milliseconds, and a caller passing seconds would silently travel back to 1970.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #433](https://github.com/pina-rs/pina/pull/433)

#### Build and execute v1 transactions in Surfpool tests

_Packages:_ _pina_test_

`pina_test` can now construct, sign, simulate, and submit v1 transactions — the format SIMD-0385 introduced to raise the per-transaction limit from 1,232 to 4,096 bytes:

```rust
use pina_test::{ProgramTest, TransactionFormat, default_budget};

let logs = program
	.simulate_transaction_logs(&[instruction as u8], accounts, &TransactionFormat::V1(default_budget()))
	.expect("simulate program instruction");

program
	.send_transaction(&[instruction as u8], accounts, &TransactionFormat::V1(default_budget()))
	.expect("v1 instruction confirms");
```

`default_budget` states the compute unit limit and loaded accounts data size limit that legacy transactions receive from their compute-budget instructions. V1 moves those limits into the message, so a v1 transaction that wants a legacy-equivalent budget has to declare them. `TransactionFormat::Legacy` keeps the original path.

The transport needed its own path. V1 messages have no serde representation, and `solana_rpc_client` serializes transactions through `Serialize`, so a v1 transaction submitted through `simulate_transaction` or `send_and_confirm_transaction` reaches the node as bytes it cannot parse. The harness instead encodes the message plus its trailing signature array in the runtime's own format and submits it base64-encoded through a generic JSON-RPC request, then waits for confirmation. An instruction that confirms as a legacy transaction confirms as a v1 transaction too.

One finding is recorded rather than worked around: the Surfpool runtime that CI exercises rejects the v1 config mask this client train encodes (`invalid transaction config mask`), while the local runtime accepts it. The construction, signing, and wire-encoding path is covered hermetically in `pina_test` — including that a v1 transaction carries instruction data past the 1,232-byte legacy limit while staying inside the 4,096-byte v1 limit — so the portability gap is pinned by a test instead of a passing doc example.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #425](https://github.com/pina-rs/pina/pull/425)

### Fixes

#### Build assertion messages without the formatting logger

_Packages:_ _pina_

`pina::assert` logged its message through the always-formatting `log_verbose!` arm, which assembles the message with a stack `Logger` buffer before writing it. When `verbose-logs` is off the failure path now hands the caller's `&str` straight to the log syscall, so the message reaches the log without an intermediate buffer. With `verbose-logs` on nothing changes: the formatted message and caller location are still written, and the built binary is byte-identical to before.

The saving is small — a few hundred bytes in a program that actually reaches the path — because the logger never linked `core::fmt` in the first place. With `logs` enabled the message is still logged in every configuration; with `logs` off entirely nothing is logged, exactly as before. Only how the message is assembled changed.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #420](https://github.com/pina-rs/pina/pull/420) · _Related issues:_ [#414](https://github.com/pina-rs/pina/issues/414), [#418](https://github.com/pina-rs/pina/issues/418), [#421](https://github.com/pina-rs/pina/issues/421)

#### Enforce migration versions in `assert_type`

_Packages:_ _pina_

Make `assert_type` apply the account type's migration-envelope validation after checking its discriminator. Stale migration-backed accounts now fail with `MigrationRequired`, matching the behavior of the typed account loaders.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #452](https://github.com/pina-rs/pina/pull/452)

#### Link host binaries with Apple's toolchain on Darwin

_Packages:_ _pina_

Inside `devenv shell`, Rust linked host test binaries through the nix `cc`-wrapper chain, which ends at `cctools-binutils-darwin`'s `ld64` rather than Apple's linker. Binaries it produced could not initialise their unwinder, so every `panic!` aborted the whole test binary with `fatal runtime error: failed to initiate panic, error 5` — a failed assertion was indistinguishable from a crash, `abort_after_mutation` subprocess tests could not report, and the `lint:push` pre-push hook, which re-enters devenv, could never pass on macOS.

`devenv.nix` now sets `CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER` and `CARGO_TARGET_X86_64_APPLE_DARWIN_LINKER` to `/usr/bin/cc` alongside the existing `HOST_CC`/`HOST_CXX` overrides. The variables are target-scoped, so the `bpfel-unknown-none` SBF builds keep their `sbpf-linker` and the Kani profile is unaffected. With the fix, `cargo test --workspace` completes inside devenv, the pre-push hook passes, and `coverage:all` runs to completion locally.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #451](https://github.com/pina-rs/pina/pull/451)

#### Build against nightly-2026-09-15

_Packages:_ _pina_abi_, _pina_cli_, _pina_lints_, _pina_macros_, _pina_cli_renderer_, _pina_cpi_renderer_

The `nightly-2026-09-15` toolchain bump moved the compiler APIs `pina_lints` links against, and this release follows them. `rustc_session::declare_lint!`, `declare_lint_pass!`, and `impl_lint_pass!` moved to `rustc_lint`; `LintStore::register_late_pass` and `register_pre_expansion_pass` became `register_late_lint_pass` and `register_pre_expansion_lint_pass` and now take boxed pass factories; `LangItem` moved to `rustc_hir::attrs::lang_items`; `TyCtxt::lint_level_at_node` became `lint_level_spec_at_node`; `type_of(..).instantiate_identity()` returns an `Unnormalized` wrapper that `skip_norm_wip` unwraps; `env_depinfo` moved from `ParseSess` to `Session`; and rustc deleted the unstable `--env-set` flag the lint driver used, which never wrote dep-info entries anyway — the driver's own `Session::env_depinfo` writes are what record `PINA_LINT_*` variables, and the emitted dep-info still carries them. Emission went through the compiler's `DiagDecorator` behind one `pina_lints::diagnostics::emit` helper, and every UI snapshot is byte-for-byte identical, so no diagnostic text changed.

`#[pda(seeds = [...])]` no longer expands an `Address` or fixed-bytes seed into a repeated field name (`authority: authority`), which the new clippy flags in every downstream crate that declares one; the generated initializer uses the field shorthand, and converted seeds (`to_le_bytes`, fixed arrays) are unchanged. The expansion snapshots were re-blessed for the same change plus the toolchain's new `Eq` derive and `assert_eq!` expansion shapes.

New clippy lints the bump also surfaced are fixed in place: `chunks_exact(2)` with a constant width becomes `as_chunks::<2>()` in `pina_abi`, `pina_cli`, and `pina_cpi_renderer`; the six `is_link_like`-style path helpers in `pina_cli` drop their cfg-blind `if` in favor of per-platform expressions so the Windows reparse-point check is explicit instead of deleted by clippy's suggestion; one codegen lookup uses `?`; and redundant `use pina::*;` lines were removed from example entrypoint modules that already glob-imported the crate root. The `redundant_field_names` warnings in `pina_macros` come from darling 0.24's own generated literal and are allowed at module scope, because no field- or struct-level attribute reaches that expansion.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #447](https://github.com/pina-rs/pina/pull/447)

#### Respect manifest overflow checks in the size profile

_Packages:_ _pina_cli_

The default `SizeProfile::Production` sets `overflow-checks = false` as Cargo environment overrides, and environment overrides beat `[profile.release]` in a manifest. A program that deliberately set `overflow-checks = true` therefore had the setting silently replaced with wrapping arithmetic on its next `pina build`, turning a loud failure into a wrong result.

`pina build` now reads `[profile.release].overflow-checks` from the workspace manifest that owns the build. An explicit `true` outranks the size profile: the checks stay enabled and the command warns that it gave up part of the profile. A silent manifest, or one that agrees with disabling the checks, behaves exactly as before. `--overflow-checks` still forces them on.

`pina build --verify` no longer applies profile overrides at all. A verified artifact must stay reproducible from its recorded Git revision, and an override that exists only on the command line cannot be reproduced from that revision. Declare the profile under `[profile.release]` — the layout `pina init` writes — so the ordinary and verified backends compile the same artifact. Pina warns when a requested profile would make the two artifacts differ, naming the missing setting.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #420](https://github.com/pina-rs/pina/pull/420) · _Related issues:_ [#414](https://github.com/pina-rs/pina/issues/414), [#418](https://github.com/pina-rs/pina/issues/418), [#421](https://github.com/pina-rs/pina/issues/421)

#### Anchor transition symbols and report zero-cost migrations

_Packages:_ _pina_cli_

`pina migrations status` estimates a ladder's compute units by summing the transition functions recorded in an SBF profile. The symbol match accepted a transition name appearing anywhere in a mangled symbol, so an unrelated function whose name merely contained it was counted too, doubling the estimate. A transition that genuinely cost zero units was also reported as missing, replacing a real measurement with an "unavailable" reason.

Matches now anchor to whole path components in both mangled and demangled spellings, and a present transition is tracked separately from its cost, so a zero-unit transition reports `0` instead of a missing-symbol error.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #420](https://github.com/pina-rs/pina/pull/420) · _Related issues:_ [#414](https://github.com/pina-rs/pina/issues/414), [#418](https://github.com/pina-rs/pina/issues/418), [#421](https://github.com/pina-rs/pina/issues/421)

#### Fetch full account data in `pina migrations inspect`

_Packages:_ _pina_cli_

`pina migrations inspect` requested account data with a zero-length JSON-RPC `dataSlice`. A spec-compliant RPC honors that slice and returns no bytes, so every existing account decoded as `UnknownContract` and the command exited `0` — a silent all-clear from the one check that is supposed to report stale or future account versions before a deployment.

The command now requests the full account body, so the discriminator and version envelope decode as intended and the exit code reflects account state. The test server honors the requested slice instead of returning a canned body, and a regression test pins the zero-length response a slice-ignoring request would have received.

The inspect request also gained a 30-second timeout so a stalled RPC endpoint fails with a message instead of blocking the command indefinitely.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #420](https://github.com/pina-rs/pina/pull/420) · _Related issues:_ [#414](https://github.com/pina-rs/pina/issues/414), [#418](https://github.com/pina-rs/pina/issues/418), [#421](https://github.com/pina-rs/pina/issues/421)

#### Standardize `pina.toml` keys on snake_case

_Packages:_ _pina_cli_

`[migrations]` was the only table in `pina.toml` that parsed kebab-case keys, and two of its documented spellings did not parse at all. Snake case is now canonical everywhere in the file, matching `[project].idl_dir` and the rest of the TOML surface:

- `[migrations].version_type` replaces `version-type`. The kebab spelling keeps parsing as an alias, so existing checkouts and the checked-in `examples/migrations_program/pina.toml` keep building.
- `[migrations.answers].assume_removed` replaces `assume-removed`, which the docs showed but the parser rejected. The kebab spelling keeps parsing as an alias.
- `[clients].languages` now accepts `cli-rust`, `cli-ts`, and `cli-dart`. The previous spelling was the squashed `clirust`/`clits`/`clidart`, so the documented and CLI-flag spelling `["cli-rust"]` previously failed to parse. Both spellings parse; the squashed form is a deprecated alias.
- `[clients.cli_rust]`, `[clients.cli_ts]`, and `[clients.cli_dart]` replace the kebab table names, which were documented and rejected. The kebab tables keep parsing as aliases.

Documentation, CLI help, the bundled skill, and the migrations walkthrough script all use the canonical spellings. Unknown keys still fail closed, so a typo cannot silently change a build.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #446](https://github.com/pina-rs/pina/pull/446) · _Closed issues:_ [#444](https://github.com/pina-rs/pina/issues/444), [#445](https://github.com/pina-rs/pina/issues/445)

#### Make the lint driver work on any toolchain

_Packages:_ _pina_lints_

`pina lint` is no longer coupled to one exact nightly. A lint driver links the compiler's unstable `rustc_private` crates, so a driver only loads against the exact compiler revision it was built with: two dated nightlies that share a release line expose incompatible compiler libraries. Pina shipped one driver built for one pinned nightly, so a project on any other nightly could not lint at all, and a CLI installed with `cargo install pina_cli` got no driver because the prebuilt binary only travelled with the release archives.

`pina lint` now reads `rustc -vV` to identify the active compiler and resolves a driver for it, in order: `PINA_LINT_DRIVER_PATH`, a driver already cached for that commit hash, the driver bundled next to the CLI when it loads, and a download from the Pina release matching the CLI version. Asking a candidate driver to start _is_ the version check — a driver built for another compiler cannot load `librustc_driver` — so a driver that starts is by construction the right one, and one built for another nightly is skipped instead of failing deep inside cargo with a loader exit.

The cache is keyed by host triple and full compiler commit hash, so two nightlies coexist and a cached driver is never reused for a compiler it was not built with. Release drivers are published as standalone assets named `pina-lint-driver-<host>-<commit-hash>`, which makes the asset name the negotiation: a project on any other nightly asks for a name the release does not publish and gets a clear miss rather than a binary it cannot load. bitflip and kickjump can drop their toolchain and nixpkgs pins.

Two commands close the remaining gaps. `pina lint --build-driver` compiles the driver from the `pina_lints` release matching the CLI using the project's own toolchain, which covers a nightly Pina publishes no artifact for; it needs the `rustc-dev` and `rust-src` components and installs into the cache so later runs skip cargo entirely. `pina doctor` reports the active toolchain, the expected release, the resolved driver and how it was obtained, both search paths, and the one-line remedy when nothing matched — without downloading, because a diagnostic that populates a cache cannot be run to find out what is wrong. Every successful `pina lint` line names the driver that ran.

Blessing a deliberate exception now has a documented path. `pina lint --explain <LINT>` prints one lint's contract, why violating it is a vulnerability, and the sanctioned way to bless the pattern, and the same entries ship as a generated docs page whose sync with the CLI table is checked in `verify:docs`. Only lints with a documented exception suggest an `#[allow]`; the rest name the API or restructure that satisfies the contract.

The orphan `crates/pina_lints/src/lints/require_empty_before_init.rs` is deleted. The typed creation builders have enforced emptiness since the retirement of that lint, which removed it from the catalog and left only the unreferenced source file behind. The readme's lint catalog table, which had drifted a lint behind the registered set, is complete again and a test now keeps it that way.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #437](https://github.com/pina-rs/pina/pull/437) · _Closed issues:_ [#435](https://github.com/pina-rs/pina/issues/435)

#### Adopt migrations across every example program

_Packages:_ _pina_macros_

All 23 remaining examples now enable ABI migrations: each `pina.toml` carries `[migrations]` with `version_type = "u8"` and `auto = true`, and each program has the recorded version-0 manifest, publication ledger, generated `tests/abi_layout.rs` guard, and `build.rs` rerun directive. `examples/migrations_program` keeps its existing `u8` history unchanged.

Every example therefore ships the `[discriminator][schema version][payload]` envelope, and the regenerated IDLs and Rust/CPI/JavaScript/Dart clients carry the `migrationVersion` field that matches it. The examples double as the reference for what a default configuration produces.

Hand-written layout assertions in the affected examples were updated to the enveloped geometry: sizes grow by the version byte, and raw-byte tests gained the envelope byte or moved to the offsets `tests/abi_layout.rs` records. Where an assertion changed meaning rather than just a number, the comment now names the envelope so the shift is explained instead of restated.

Two defects in the tooling surfaced while converting the examples and are fixed here:

- **`pina migrations make` and `fix:format` fought over `tests/abi_layout.rs`.** The generator emits long `SCHEMA_SHA256` constants on one line and expands every `FIELDS` array, while `rustfmt` re-wraps the former and collapses the latter. Since `fix:format` runs on every checkout, a formatted guard file was reported as stale by `pina migrations check`, for any migration-aware project — including on `main`. The generated guard is now excluded from formatting, alongside the other generated artifacts (`**/snapshots`, `tests/expand/*.expanded.rs`) that the repository already excludes, and `check` accepts either spelling.
- **The scaffolded `build.rs` failed `-D warnings`.** Neither `pina init` nor `pina migrations make` emitted crate-level documentation, so any workspace that lints with `-D warnings` failed to compile the build script. Both scaffolds now write a `//!` doc comment.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #446](https://github.com/pina-rs/pina/pull/446) · _Closed issues:_ [#444](https://github.com/pina-rs/pina/issues/444), [#445](https://github.com/pina-rs/pina/issues/445)

- _Packages:_ _pina_cli_renderer_, _pina_codama_renderer_, _pina_cpi_renderer_ **Reject symlinked generator destinations.** Reject generation output paths when an existing path component is a symbolic link or Windows reparse point. Overwrite mode can no longer resolve a linked ancestor and remove a directory outside the requested output tree. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #453](https://github.com/pina-rs/pina/pull/453)

### Documentation

#### Enforce docstring coverage with the missing_docs lint

_Packages:_ _pina_, _pina_abi_, _pina_cli_, _pina_cli_renderer_, _pina_codama_renderer_, _pina_cpi_renderer_, _pina_profile_

The root `[workspace.lints.rust]` table now sets `missing_docs = "warn"`, which CI escalates through `-D warnings`: every public item reachable from a crate root that inherits the workspace lints must carry a doc comment, and the crate itself must have a crate-level doc comment. Three undocumented items in `pina` (the `AccountMigrationOutcome::AlreadyCurrent.version` field and the `token`/`token_2022` `state` modules) are documented to satisfy the gate.

Exclusions follow the surfaces the docstring effort should not reach. Generated Codama clients never inherit the workspace lints, so `codama/**` is excluded by default with no generated file touched. The security lessons, the example programs, and the six crates whose public surface is still being documented (`pina_cli`, `pina_abi`, and the renderers plus `pina_profile`) carry a crate-level `#![allow(missing_docs)]` so the gate lands green today while those surfaces are documented in follow-ups; the allow is visible in each crate root rather than hidden in configuration.

A new `pina_root` integration test pins the gate's contract by compiling fixtures with the pinned toolchain under `-D missing_docs`: an undocumented public item is rejected, the same surface with crate and item docs compiles, and the crate-level allow opt-out the excluded crates rely on suppresses the check.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #427](https://github.com/pina-rs/pina/pull/427)

#### Warn about the entrypoint stack limit for cdylib-only

_Packages:_ _pina_cli_

`pina build` advises moving to `crate-type = ["cdylib"]` for the 20-30% that LTO is worth, and the program size guide presents it as an unconditional win. It is not: LTO inlines every instruction handler into the entrypoint, the SBF runtime allows 4 KB of stack per frame, and `cargo-build-sbf` exits 0 while writing the `.so` even when it reports the frame overflowed. A build that looks successful can produce a program that faults at runtime.

Both the warning and the size guide now say to check the entrypoint's stack frame after switching, and note the two ways out: keep the `lib` crate type, or raise the limit with `--sbf-stack-size`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #438](https://github.com/pina-rs/pina/pull/438)

#### Adopt migrations across every example program

_Packages:_ _pina_codama_renderer_, _pina_cpi_renderer_, _pina_codama_nodes_

All 23 remaining examples now enable ABI migrations: each `pina.toml` carries `[migrations]` with `version_type = "u8"` and `auto = true`, and each program has the recorded version-0 manifest, publication ledger, generated `tests/abi_layout.rs` guard, and `build.rs` rerun directive. `examples/migrations_program` keeps its existing `u8` history unchanged.

Every example therefore ships the `[discriminator][schema version][payload]` envelope, and the regenerated IDLs and Rust/CPI/JavaScript/Dart clients carry the `migrationVersion` field that matches it. The examples double as the reference for what a default configuration produces.

Hand-written layout assertions in the affected examples were updated to the enveloped geometry: sizes grow by the version byte, and raw-byte tests gained the envelope byte or moved to the offsets `tests/abi_layout.rs` records. Where an assertion changed meaning rather than just a number, the comment now names the envelope so the shift is explained instead of restated.

Two defects in the tooling surfaced while converting the examples and are fixed here:

- **`pina migrations make` and `fix:format` fought over `tests/abi_layout.rs`.** The generator emits long `SCHEMA_SHA256` constants on one line and expands every `FIELDS` array, while `rustfmt` re-wraps the former and collapses the latter. Since `fix:format` runs on every checkout, a formatted guard file was reported as stale by `pina migrations check`, for any migration-aware project — including on `main`. The generated guard is now excluded from formatting, alongside the other generated artifacts (`**/snapshots`, `tests/expand/*.expanded.rs`) that the repository already excludes, and `check` accepts either spelling.
- **The scaffolded `build.rs` failed `-D warnings`.** Neither `pina init` nor `pina migrations make` emitted crate-level documentation, so any workspace that lints with `-D warnings` failed to compile the build script. Both scaffolds now write a `//!` doc comment.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #446](https://github.com/pina-rs/pina/pull/446) · _Closed issues:_ [#444](https://github.com/pina-rs/pina/issues/444), [#445](https://github.com/pina-rs/pina/issues/445)

#### Derive the reserved `Migrate` ladder from the manifest

_Packages:_ _pina_skill_

The reserved `Migrate` instruction's account ladder is now derived instead of declared. A program opts into the route with `migrations_max_lamports` alone:

```rust
#[discriminator(entrypoint, migrations_max_lamports = MAX_INLINE_MIGRATION_LAMPORTS)]
pub enum ProgramInstruction {
	// …
}
```

Slots come from `migrations/manifest.json` — one per enveloped account contract, in the manifest's identity-sorted order, which is exactly the order generated clients compose. The endpoint and its callers therefore cannot disagree about slot assignment, and adding an account no longer requires editing the entrypoint.

An explicit `migrations(A, B)` list stays supported as an override. It is the only way to expose several accounts of the _same_ contract in one sweep, because the manifest records contracts rather than account instances; `examples/migrations_program` keeps its list for that batching demo. Listing contracts without a budget is still a configuration error, because the budget is program policy and a default would silently misprice rent transfers.

`pina build`, `pina idl`, and `pina doctor` now fail closed when more than one discriminator enum declares `entrypoint`, naming every offending enum. The proc macro cannot detect this on its own — separate macro invocations share no state — so the earlier symptom was a duplicate-symbol link error during the SBF build.

The bundled skill and `docs/src/migrations/flow.md` document the derived default, the batching override, and the single-entrypoint rule.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #448](https://github.com/pina-rs/pina/pull/448)

#### Emit event records to the transaction log

_Packages:_ _pina_skill_

`#[event]` structs now generate an `emit` helper that writes a validated `[discriminator][schema version][payload]` record to the `Program data:` transaction log:

```rust
MyEvent::emit(|event| {
	event.data = 5;
	event.label = *b"hello\0\0\0";
	Ok(())
})?;
```

Generated Rust, TypeScript, and Dart clients already shipped decoders for those log lines, but nothing on chain produced them. Programs had to build the record bytes themselves and had no supported way to publish them, so an event type could be declared, validated, and generated into three clients while never reaching an indexer. `emit` closes that gap: it builds the record through the same generated `initialize` path that `try_from_bytes` validates, so an emitted record always decodes against the current schema, and it publishes the whole envelope as one `sol_log_data` slice so the base64 payload is decodable.

`emit` requires Pina's `logs` feature. A build without it returns `ProgramError::UnsupportedSysvar` rather than dropping the record, so a misconfigured program fails loudly instead of appearing to emit.

`events_program` now emits through this helper, and its Surfpool suite asserts that each instruction produces exactly one decodable `Program data:` record and that the generated client reconstructs the configured field values. The example enables the `logs` feature, which it previously lacked.

`pina_test::ProgramTest` gains `simulate_logs`, which simulates one instruction and returns the program log lines it produced. Assertions can now read `Program data:` records without a separate RPC dance, which is how the new example tests observe emission.

The Pina skill documents the `emit` helper, its `logs` feature requirement, and the log-size constraint on emitted records.

##### Compute units

Emitting costs compute that the broken behavior never spent: the three `events_program` instructions move from 60/61/61 CU to 298/298/297 CU, which is `sol_log_data` for a 17-byte record. `scripts/compute-unit-policy.json` records those as approved runtime totals. This needs sign-off: the increase is the feature working, not framework overhead, and no other example is affected.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #423](https://github.com/pina-rs/pina/pull/423)

#### Scaffold migrations for new projects

_Packages:_ _pina_skill_

`pina init` now enables ABI migrations by default. The generated `pina.toml` carries a `[migrations]` section with `version_type = "u8"` and `auto = true`, and the scaffold includes the `build.rs` that emits `cargo:rerun-if-changed=migrations/manifest.json`, so a policy flip re-expands the macros without a source edit.

The manifest is deliberately _not_ scaffolded. A recorded history is bound to the program address declared in the source, and a new project still carries the placeholder `declare_id!`, so pre-recording it would pin the history to an address the user is about to replace. `pina migrations make` remains the bootstrap step; the scaffolded next-steps output now lists it first and says to set the program address before running it. Nothing else changes: a project with an `auto` policy and no manifest already fails `pina build` and `pina migrations check` with the `pina migrations make` remedy, so it cannot be built unenveloped by accident.

`pina migrations status` reports the remaining version budget per contract — `account State v0 (draft, 255 version(s) remaining)` — and the same value reaches `status --json` and `check --json` as `versionsRemaining`. `VersionExhausted` now explains the remedy instead of stating the condition: versions are counted per contract, the width cannot be widened after the first publication, and the path forward is a successor contract with a new discriminator plus a bridge instruction.

New documentation in `docs/src/migrations/flow.md` covers version exhaustion end to end: why `u8` is the default, the pre-launch re-baseline that is the only widening path, and the successor-contract remedy that replaces history pruning — which a program cannot do, because it cannot enumerate its own accounts.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #446](https://github.com/pina-rs/pina/pull/446) · _Closed issues:_ [#444](https://github.com/pina-rs/pina/issues/444), [#445](https://github.com/pina-rs/pina/issues/445)

#### Make the migration lamport budget optional

_Packages:_ _pina_skill_

`migrations_max_lamports` no longer has to be declared to wire the reserved `Migrate` route. A program opts in with the entrypoint alone:

```rust
#[discriminator(entrypoint)]
pub enum ProgramInstruction {
	// …
}
```

The budget becomes a deliberate tightening rather than a required incantation. `MigrateAccount` and `MigrateContext` take `Option<u64>`; `None` declares no ceiling and the executor enforces none, which is safe because a transfer is never more than the rent deficit of a growth the runtime already caps at `MAX_PERMITTED_DATA_INCREASE`. Declaring a budget now means "refuse a migration costlier than this", not "permit rent at all".

The reserved route calls the `account-resize` executor, so a program that serves migrations needs that feature. `pina init` now scaffolds `pina = { …, features = ["account-resize", "logs", "derive"] }`, and the generated code references a constant named `ACCOUNT_RESIZE_FEATURE_REQUIRED_FOR_MIGRATE_ROUTE`, so enabling the route without the feature reports the feature to enable instead of an unresolved `MigrateContext`.

The `migrations(A, B)` list remains an optional override, still the only way to batch several accounts of one contract in a sweep.

`MigrateAccount::max_lamports` and `MigrateContext::new` change from `u64` to `Option<u64>`, so downstream callers wrap the value they pass.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #448](https://github.com/pina-rs/pina/pull/448)

### Notes

#### Unroll the repeated grow-then-shrink compact proof

_Packages:_ _pina_

The `compact_repeated_grow_and_shrink_operations_preserve_logical_values` Kani harness drove its two updates through a runtime `for` loop. Under the harness unwind bound, CBMC unrolled that loop over the full update-and-validate condition, and the per-element array validation that pinapod 0.4.0 introduced for `ZcValidate for [T; N]` multiplied the condition size until the harness stopped finishing: the compact job hit its 50-minute ceiling on `main` and every run since `430a2e95`.

The two updates are now unrolled by hand. Every operation and every assertion is preserved — the same initialize, the same two `update` calls with the same replacement lengths, and the same `bytes`/`words`/`triples` assertions after each — and the harness verifies in seconds again.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #443](https://github.com/pina-rs/pina/pull/443)

#### Bound the symbolic compact proofs to their reachable loops

_Packages:_ _pina_

Three compact-layout Kani harnesses kept an unwind bound of 32 even though their two-element tails only reach loops that complete within eight unwindings. Pinapod 0.4.0 changed array validation from a trivial `[u8; N]` check to a generic element-wise loop, so CBMC replicated the new validation path across the larger bound. One symbolic update proof then exceeded the entire 50-minute CI budget.

The three symbolic state proofs now use an unwind bound of eight. Kani's unwinding assertions still prove that every reachable loop completes, all 16 compact harnesses pass, and the full compact suite finishes within the CI budget.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #450](https://github.com/pina-rs/pina/pull/450)

#### Adopt migrations across every example program

_Packages:_ _pina_cli_

All 23 remaining examples now enable ABI migrations: each `pina.toml` carries `[migrations]` with `version_type = "u8"` and `auto = true`, and each program has the recorded version-0 manifest, publication ledger, generated `tests/abi_layout.rs` guard, and `build.rs` rerun directive. `examples/migrations_program` keeps its existing `u8` history unchanged.

Every example therefore ships the `[discriminator][schema version][payload]` envelope, and the regenerated IDLs and Rust/CPI/JavaScript/Dart clients carry the `migrationVersion` field that matches it. The examples double as the reference for what a default configuration produces.

Hand-written layout assertions in the affected examples were updated to the enveloped geometry: sizes grow by the version byte, and raw-byte tests gained the envelope byte or moved to the offsets `tests/abi_layout.rs` records. Where an assertion changed meaning rather than just a number, the comment now names the envelope so the shift is explained instead of restated.

Two defects in the tooling surfaced while converting the examples and are fixed here:

- **`pina migrations make` and `fix:format` fought over `tests/abi_layout.rs`.** The generator emits long `SCHEMA_SHA256` constants on one line and expands every `FIELDS` array, while `rustfmt` re-wraps the former and collapses the latter. Since `fix:format` runs on every checkout, a formatted guard file was reported as stale by `pina migrations check`, for any migration-aware project — including on `main`. The generated guard is now excluded from formatting, alongside the other generated artifacts (`**/snapshots`, `tests/expand/*.expanded.rs`) that the repository already excludes, and `check` accepts either spelling.
- **The scaffolded `build.rs` failed `-D warnings`.** Neither `pina init` nor `pina migrations make` emitted crate-level documentation, so any workspace that lints with `-D warnings` failed to compile the build script. Both scaffolds now write a `//!` doc comment.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #446](https://github.com/pina-rs/pina/pull/446) · _Closed issues:_ [#444](https://github.com/pina-rs/pina/issues/444), [#445](https://github.com/pina-rs/pina/issues/445)

#### Accept typed fixed arrays `[T; N]` in zero-copy schemas

_Packages:_ _pina_codama_renderer_

Schema fields can now declare typed fixed arrays instead of byte blobs with hand-rolled endian packing:

```rust
#[account(discriminator = LootboxKind)]
pub struct Rewards {
	pub outcome_weights: [u64; 8],
	pub mints: [Address; 4],
	pub flags: [bool; 2],
	pub nested: [[u8; 4]; 2],
	pub maybe: Option<[u64; 2]>,
}
```

Storage is `[PodT; N]` little-endian with no length prefix — `[u64; 8]` stores `[PodU64; 8]` exactly as the compiler lays it out, so existing byte-for-byte wire expectations hold and clients read plain little-endian integers. Validation recurses per element, so restricted-domain elements such as `PodBool` are checked individually, and nested arrays compose. `[u8; N]` keeps its identity mapping and its bytes node in generated IDLs.

The grammar change is recursive: the element is classified by the same closed rules as any other fixed field, which means typed arrays accept audited scalars, `Address`, `PodU*`/`PodI*`/`PodBool`, fixed-point types, and nested arrays, while still rejecting `char`, `NonZero*`, custom `ZcField` mappings, and non-literal lengths with a pointed diagnostic (`[T; N]` array elements must be fixed Pina schema types). Compact accounts accept typed arrays as inline header fields, and generated patch builders take native or pod spellings (`.weights([5, 6])` and `.weights([PodU64::from(5), PodU64::from(6)])` both compile) through a new `IntoPodArray` conversion that mirrors the existing `IntoPodOption`.

`pina_cli` maps typed arrays to fixed-count Codama `ArrayTypeNode`s and computes their sizes element-wise, and `pina_abi`'s migration manifest physical layout now sizes `[T; N]` by composing the element size with the literal length (previously only `[u8; N]` was sized, and nested arrays were mis-split at the first `;`). This release requires `pinapod` 0.4.0, which is where the generalized `ZcElem`, `ZcValidate`, and `ZcField` array impls live.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #432](https://github.com/pina-rs/pina/pull/432)

## [0.18.0](https://github.com/pina-rs/pina/releases/tag/v0.18.0) (2026-09-15)

Grouped release for `core`.

### Breaking Changes

#### split `floats` and `fixed`, and source pods from pinapod

_Packages:_ _pina_

The fractional-field support is now two independent features. `floats` enables IEEE-754 `f32` and `f64` schema fields, and `fixed` enables fixed-point `FixedI*<Frac>` and `FixedU*<Frac>` fields from the pinned `fixed` crate. Previously one feature covered both, which forced every float program to compile `fixed` and `typenum` for types it never used.

`PodF32` and `PodF64` now come from `pinapod` 0.3.3 rather than a Pina-local definition, and `pinapod` implements the schema-field mapping for the `f32` and `f64` primitives directly. Pina re-exports both pods, so `pina::PodF32`, `pina::PodF64`, and `pina::pod::PodF32` keep working unchanged.

That upstream mapping removes two workarounds this crate no longer needs. The macros previously rewrote float field types to their pod spellings before the `PinaPod` derive expanded, and skipped the identity proof for float vectors, because the generated `Vec<T, N>` alias normalizes through a trait implementation that did not exist for the float primitives. Fields now keep their declared spelling all the way to the derive. The same mapping also fixes optional float values in generated compact patches: `patch.maybe_bias(Some(0.5))` and `patch.maybe_bias(None)` both work without importing a pod, where the pod spelling was previously required.

The feature split is a breaking change for programs that enabled `floats` for fixed-point fields only, or the reverse. Add the feature that matches the stored field type. `PodF32` and `PodF64` are additionally distinct types from the Pina-local definitions they replace, so code naming `pina::PodF32` in a type position now binds to pinapod's struct. Wire formats, validation order, and error variants are unchanged, and both families still store the complete bit pattern of their backing little-endian integer.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #409](https://github.com/pina-rs/pina/pull/409)

#### `pina_cli` build types gain fields for the size profile

_Packages:_ _pina_cli_

`BuildOptions` replaces its `no_lto`, `no_size_profile`, and `overflow_checks` booleans with a single `size_profile: SizeProfile`. The new enum has `Production` (fat LTO, one codegen unit, overflow checks off), `ProductionWithoutLto` (the same profile with LTO turned off), `ProductionWithOverflowChecks`, and `None`. `Project` gains `library_crate_types`, which reports the crate types declared by the program's library target so callers can tell whether a program can be linked with LTO.

Both structs are exhaustively constructible through the public API, so existing struct literals must set the new fields. The CLI flags keep their names and meanings: `--overflow-checks` selects `ProductionWithOverflowChecks`, `--no-lto` selects `ProductionWithoutLto`, and `--no-size-profile` selects `None` and leaves the program's own release profile alone.

`ProductionWithoutLto` exists because `--no-lto` has to disable LTO _as an override_. Leaving the setting untouched would let a program whose manifest declares `lto = "fat"` — which `pina init` generates — keep LTO enabled while the flag claimed to turn it off.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #407](https://github.com/pina-rs/pina/pull/407)

### Features

#### Add the `floats` feature for float schema fields

_Packages:_ _pina_, _pina_abi_, _pina_cli_, _pina_macros_

Fractional-field support arrives as two independent features. `floats` lets `#[account]`, `#[instruction]`, and `#[event]` schemas accept `f32` and `f64` fields, and the separate `fixed` feature accepts fixed-point `FixedI*<Frac>`/`FixedU*<Frac>` fields. Enable the feature that matches the stored field type: a schema using fixed-point types needs `fixed`, and `floats` alone will not compile it. Float fields convert to and from their bit pattern through `pina::PodF32`/`pina::PodF64`, which now come from `pinapod` rather than a Pina-local definition, so generated accessors take and return native floats exactly like `u32` fields do through `PodU32`. Fixed-point fields map to their backing little-endian integer pods through pinapod's `fixed` support; Pina re-exports the exact pinned `fixed =1.30.0` instance as `pina::fixed`, so schemas never face a version-mismatch failure mode and users need no separate dependency.

Every fractional field is stored as the complete bit pattern of its backing little-endian integer, so all bit patterns are valid stored values, validation stays total, and zeroed payload reads as value zero with the typed discriminator still guarding account identity. Generated Codama clients describe float and fixed-point fields as their backing integers, keeping every Rust, TypeScript, and Dart client working without float codec support, and `pina_abi` sizes the new types for migration layout planning. `pinapod` implements the schema-field mapping for the `f32` and `f64` primitives directly, which retires two macro workarounds: fields keep their declared spelling all the way to the `PinaPod` derive instead of being rewritten to pods first. The measured build cost is bounded by the feature a program enables — `fixed` alone pulls in `fixed` and `typenum`, and a program using neither compiles a `pina` rlib byte-identical to one built before the split.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #401](https://github.com/pina-rs/pina/pull/401) · _Related issues:_ [#270](https://github.com/pina-rs/pina/issues/270)

#### Reduce deployed program size by up to 67%

_Packages:_ _pina_, _pina_cli_

Programs built with `pina build` are now substantially smaller. On the reference fixtures a hello world drops from 8,680 to 4,800 bytes (−45%) and a PDA counter from 37,472 to 12,392 bytes (−67%).

Three changes produce that result.

The `logs` feature now writes a fixed message on every failure path instead of a formatted one. Formatting pulled `core::fmt` into every deployed binary, which cost far more than the message strings themselves. Formatted detail and `file:line:column` caller locations moved to the new opt-in `verbose-logs` feature, and the `log!` format arm collapses to a static pointer message when it is off. A new `log_failure!` macro handles the message-plus-detail shape used by the account validators, and `log_verbose!` covers call sites that want formatting in every build.

`pina build` now applies the production release profile automatically: `lto = "fat"`, `codegen-units = 1`, `opt-level = 3`, and `overflow-checks = false`. These are passed as Cargo profile overrides so they apply regardless of how the program crate declares its types. `--no-size-profile` skips them, and `--overflow-checks` restores the panic-on-overflow behavior, which stays off by default because disabling it turns arithmetic overflow into a wrap.

`lto` could not previously take effect on any program in this repository. A crate declaring `crate-type = ["cdylib", "lib"]` makes rustc reject `-C lto` for the whole build, and the toolchain dropped the profile setting silently. Program crates generated by `pina init` are now `cdylib` only, and the CLI warns when a dual crate-type program gives up LTO.

Tests keep full reach into the real program source. Behavioural tests live in `src/lib.rs` under `#[cfg(test)] mod tests`, which still compiles and still measures coverage on a cdylib-only crate. The generated Surfpool harness includes the program source with `#[path = "../../../src/lib.rs"] mod program;` so it can use the real instruction encoders and program ID. Verified on a freshly generated project: all tests pass and coverage reports against the real source rather than a second copy.

The framework's own floor is now within 6% of a hand-written Pinocchio program: 3,352 bytes against 3,160 with the same profile, once derivation and logging are removed. Remaining work in this area is not framework overhead.

Documentation gained a `Program size` chapter covering the framework comparison (Pina, Quasar, Pinocchio, Anchor v1, Anchor v2), what determines size, how to measure it, and the test patterns that keep coverage while programs stay cdylib-only. `docs/sbpf-linker-evaluation.md` records the `sbpf-linker` build-path evaluation, including a pre-existing defect in the repository's `bpfel-unknown-none` `build-bpf` alias, which produces artifacts that load and report success while logging empty strings.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #407](https://github.com/pina-rs/pina/pull/407)

#### Add a cheap PDA builder that skips the bump search

_Packages:_ _pina_

`CreateProgramAccountWithUncheckedBump` creates a PDA-backed account by checking one derivation: that the supplied bump derives exactly the account's address. `CreateProgramAccountWithBump` instead proves the bump is canonical by searching for the highest valid bump, which costs roughly 9,200 additional compute units per creation — the measured counter `initialize` falls from 10,719 to 3,263 CU on the new builder.

The trade-off is deliberate and visible in the name. A non-canonical bump derives a second valid address for the same seed namespace, so canonical derivation elsewhere will not find the account. That is harmless for a per-authority counter and wrong for a vault another program derives by seed alone, which is why the canonical builder keeps its contract and the security examples keep using it. The `require_canonical_bump_before_pda_write` lint documents which builder proves what, and the examples now use the unchecked builder.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #411](https://github.com/pina-rs/pina/pull/411)

#### split `floats` and `fixed`, and source pods from pinapod

_Packages:_ _pina_macros_

The fractional-field support is now two independent features. `floats` enables IEEE-754 `f32` and `f64` schema fields, and `fixed` enables fixed-point `FixedI*<Frac>` and `FixedU*<Frac>` fields from the pinned `fixed` crate. Previously one feature covered both, which forced every float program to compile `fixed` and `typenum` for types it never used.

`PodF32` and `PodF64` now come from `pinapod` 0.3.3 rather than a Pina-local definition, and `pinapod` implements the schema-field mapping for the `f32` and `f64` primitives directly. Pina re-exports both pods, so `pina::PodF32`, `pina::PodF64`, and `pina::pod::PodF32` keep working unchanged.

That upstream mapping removes two workarounds this crate no longer needs. The macros previously rewrote float field types to their pod spellings before the `PinaPod` derive expanded, and skipped the identity proof for float vectors, because the generated `Vec<T, N>` alias normalizes through a trait implementation that did not exist for the float primitives. Fields now keep their declared spelling all the way to the derive. The same mapping also fixes optional float values in generated compact patches: `patch.maybe_bias(Some(0.5))` and `patch.maybe_bias(None)` both work without importing a pod, where the pod spelling was previously required.

The feature split is a breaking change for programs that enabled `floats` for fixed-point fields only, or the reverse. Add the feature that matches the stored field type. `PodF32` and `PodF64` are additionally distinct types from the Pina-local definitions they replace, so code naming `pina::PodF32` in a type position now binds to pinapod's struct. Wire formats, validation order, and error variants are unchanged, and both families still store the complete bit pattern of their backing little-endian integer.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #409](https://github.com/pina-rs/pina/pull/409)

### Fixes

#### Repair cli-rust paths, TS event dirs, and the CPI pin

_Packages:_ _pina_cli_

The `cli-rust` scaffold referenced the generated rust client three directory levels up instead of two, so the rendered CLI crate could not resolve its client dependency. The TypeScript event log module now creates the `events` directory before writing `logs.ts` and treats a missing barrel file as empty instead of failing, which lets programs without events generate cleanly. The CPI crate scaffold pins `pina = "0.17"` instead of the stale `0.12` floor.

A new `pina snapshot` command emits the normalized CLI-surface snapshot that release automation diffs against the committed baseline at `.monochange/cli-snapshots/pina.json`, and `pina_cli` is now registered as a CLI package so changes to a flag or value set are classified as compatibility findings instead of unknown package changes. Run `pina snapshot --save` after an intentional surface change.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #406](https://github.com/pina-rs/pina/pull/406)

#### Preserve JS event barrels and maximal-version tests

_Packages:_ _pina_cli_, _pina_codama_renderer_

The JavaScript event hardening read `events/index.ts` with `unwrap_or_default`, so an unwritable or invalid-UTF-8 barrel was treated as absent and the following write replaced it with the lone `./logs` export, silently dropping the other event exports. Only a missing barrel now counts as fresh generation; every other read failure surfaces as `CodamaError::HardenJavaScript` before anything is overwritten.

The generated Rust projection tests built their future-version fixture with a saturating `version + 1`, which at a type's maximum version emitted the current version (or an overflowing literal for `u8`/`u16`/`u32` widths), so the generated crate failed to compile or its `future_versions_fail_closed` test failed. Events at the maximum representable version now emit `maximal_version_decodes_as_current` instead, matching `try_from_bytes`' classification of the true maximum as current.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #406](https://github.com/pina-rs/pina/pull/406)

- **pina_cli**: **Keep the unchecked PDA builder in the IDL account analysis.** The typed creation-builder allowlist that classifies instruction accounts as PDAs did not include `CreateProgramAccountWithUncheckedBump`, so handlers using it lost their PDA classification: the generated IDL dropped the account's `pdaValueNode` default and the JavaScript client stopped emitting its `…InstructionAsync` builder. The builder is now recognized, and the affected IDLs and clients are regenerated. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #414](https://github.com/pina-rs/pina/pull/414) · _Related issues:_ [#411](https://github.com/pina-rs/pina/issues/411)

#### Emit lint-clean migration checks for version-zero clients

_Packages:_ _pina_codama_renderer_

Generated Rust clients compared the stored `migrationVersion` against the current-version constant even when that constant was `0`, so the stale check `stored < 0` (and the equivalent comparison inside `{account}_needs_migration`) was always false and tripped the deny-by-default `clippy::absurd_extreme_comparisons` in any generated crate. The renderer now omits the impossible stale arm and emits the constant-false `needs_migration` body for version 0, and symmetrically omits the future arm when the current version equals its type maximum. Emitted semantics are unchanged — stale, future, and current envelopes are distinguished exactly as before — and the embedded contract tests now assert only the reachable cases, with version 0 pinning current versus future.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #406](https://github.com/pina-rs/pina/pull/406)

- **pina_cpi_renderer**: **Interpolate the field name in boolean CPI argument writes.** The `TypeNode::Boolean` branch of `render_argument` built its write statement with a plain string, so the `{field}` placeholder reached the generated CPI source literally as `data[offset] = u8::from(self.{field});` and `pina cpi` aborted for every program with a boolean instruction argument because the emitted source failed to parse. The branch now formats the statement like every other scalar argument, escaping the `{offset}` placeholders so `render_argument_write` still substitutes the concrete offsets. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #406](https://github.com/pina-rs/pina/pull/406)

### Documentation

#### Add a cheap PDA builder that skips the bump search

_Packages:_ _pina_lints_

`CreateProgramAccountWithUncheckedBump` creates a PDA-backed account by checking one derivation: that the supplied bump derives exactly the account's address. `CreateProgramAccountWithBump` instead proves the bump is canonical by searching for the highest valid bump, which costs roughly 9,200 additional compute units per creation — the measured counter `initialize` falls from 10,719 to 3,263 CU on the new builder.

The trade-off is deliberate and visible in the name. A non-canonical bump derives a second valid address for the same seed namespace, so canonical derivation elsewhere will not find the account. That is harmless for a per-authority counter and wrong for a vault another program derives by seed alone, which is why the canonical builder keeps its contract and the security examples keep using it. The `require_canonical_bump_before_pda_write` lint documents which builder proves what, and the examples now use the unchecked builder.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #411](https://github.com/pina-rs/pina/pull/411)

### Notes

#### split `floats` and `fixed`, and source pods from pinapod

_Packages:_ _pina_abi_, _pina_cli_

The fractional-field support is now two independent features. `floats` enables IEEE-754 `f32` and `f64` schema fields, and `fixed` enables fixed-point `FixedI*<Frac>` and `FixedU*<Frac>` fields from the pinned `fixed` crate. Previously one feature covered both, which forced every float program to compile `fixed` and `typenum` for types it never used.

`PodF32` and `PodF64` now come from `pinapod` 0.3.3 rather than a Pina-local definition, and `pinapod` implements the schema-field mapping for the `f32` and `f64` primitives directly. Pina re-exports both pods, so `pina::PodF32`, `pina::PodF64`, and `pina::pod::PodF32` keep working unchanged.

That upstream mapping removes two workarounds this crate no longer needs. The macros previously rewrote float field types to their pod spellings before the `PinaPod` derive expanded, and skipped the identity proof for float vectors, because the generated `Vec<T, N>` alias normalizes through a trait implementation that did not exist for the float primitives. Fields now keep their declared spelling all the way to the derive. The same mapping also fixes optional float values in generated compact patches: `patch.maybe_bias(Some(0.5))` and `patch.maybe_bias(None)` both work without importing a pod, where the pod spelling was previously required.

The feature split is a breaking change for programs that enabled `floats` for fixed-point fields only, or the reverse. Add the feature that matches the stored field type. `PodF32` and `PodF64` are additionally distinct types from the Pina-local definitions they replace, so code naming `pina::PodF32` in a type position now binds to pinapod's struct. Wire formats, validation order, and error variants are unchanged, and both families still store the complete bit pattern of their backing little-endian integer.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #409](https://github.com/pina-rs/pina/pull/409)

- **pina_codama_renderer_cli**: **Keep the unchecked PDA builder in the IDL account analysis.** The typed creation-builder allowlist that classifies instruction accounts as PDAs did not include `CreateProgramAccountWithUncheckedBump`, so handlers using it lost their PDA classification: the generated IDL dropped the account's `pdaValueNode` default and the JavaScript client stopped emitting its `…InstructionAsync` builder. The builder is now recognized, and the affected IDLs and clients are regenerated. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #414](https://github.com/pina-rs/pina/pull/414) · _Related issues:_ [#411](https://github.com/pina-rs/pina/issues/411)

#### Add a cheap PDA builder that skips the bump search

_Packages:_ _pina_codama_renderer_cli_

`CreateProgramAccountWithUncheckedBump` creates a PDA-backed account by checking one derivation: that the supplied bump derives exactly the account's address. `CreateProgramAccountWithBump` instead proves the bump is canonical by searching for the highest valid bump, which costs roughly 9,200 additional compute units per creation — the measured counter `initialize` falls from 10,719 to 3,263 CU on the new builder.

The trade-off is deliberate and visible in the name. A non-canonical bump derives a second valid address for the same seed namespace, so canonical derivation elsewhere will not find the account. That is harmless for a per-authority counter and wrong for a vault another program derives by seed alone, which is why the canonical builder keeps its contract and the security examples keep using it. The `require_canonical_bump_before_pda_write` lint documents which builder proves what, and the examples now use the unchecked builder.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #411](https://github.com/pina-rs/pina/pull/411)

## [0.17.0](https://github.com/pina-rs/pina/releases/tag/v0.17.0) (2026-09-13)

Grouped release for `core`.

### Breaking Changes

#### Add an auto opt-in to the migrations config

_Packages:_ _pina_abi_, _pina_cli_

`[migrations].auto` in `pina.toml` accepts `true`, `false`, or a list of `accounts`, `events`, and `instructions`. `pina migrations make` records the resolved policy as `auto` in `migrations/manifest.json` — manifest format 4 — and snapshots every contract of the listed kinds.

The recorded policy and its status reach the public API of two crates: `pina_abi`'s manifest type gains the `auto` field, and `pina_cli` gains new public fields (`Project::migration_auto`, `MakeMigrationsOutput::{auto, build_script}`, the `migrations` field on the account, instruction, and event IR), new error variants (`ProjectError::{InvalidMigrationAuto, UnknownMigrationKind}` and `MigrationError::{AutoPolicyChanged, EnvelopeRemoval, BuildScriptRerunMissing}`), renames the IR's `migratable` field to `migrations`, and changes the arity of `extract_migratable_events`.

Macros now resolve opt-in as an explicit `migrations` token or the manifest's recorded policy, so a program with `auto = true` envelopes every contract without per-item annotations, while a contract that is not yet snapshotted still fails the build with the `pina migrations make` remedy. `migrations = false` overrides the policy for one contract and removing an envelope the manifest already records fails closed as a wire-format change. When a policy is recorded, `make` scaffolds an idempotent `build.rs` emitting `cargo:rerun-if-changed=migrations/manifest.json`, reports the exact line instead of rewriting a hand-written build script, and `check` verifies the directive.

The `examples/migrations_program` example now uses `auto = true` and marks its relay payload `migrations = false`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #394](https://github.com/pina-rs/pina/pull/394) · _Closed issues:_ [#363](https://github.com/pina-rs/pina/issues/363)

#### Generated Event Log Decoders

_Packages:_ _pina_cli_, _pina_codama_renderer_

Generated TypeScript, Dart, and Rust clients now carry the event read path. The Codama IDL renders each event's `[discriminator][migrationVersion][payload]` envelope, so generated decoders align with `Program data:` log records and enforce the current schema version with direction-aware errors.

- TypeScript emits a per-program `events/logs.ts` entry point that decodes `Program data:` lines, projects historical bytes into the current shape when the checked-in migration manifest proves the transition is automatic, and reports `sourceVersion` plus `wasMigrated`.
- Dart emits `events/` modules with the same decode, projection, and log parsing API; the upstream Dart renderer does not render event nodes.
- The Rust client renders `events/` modules with strict decoding, a `try_from_bytes` that distinguishes stale from future versions, and a `project_from_bytes` that returns current bytes with their source version.
- Manual transitions remain the documented limit: generated clients cannot represent them, so those log versions fail closed with a message naming the transition.

##### Breaking changes

- `pina_cli`: the parsed event declaration gained the public `migratable` field, so `EventDeclaration` struct literals must set it, and `CodamaError` gained the `EventHistories` variant, so exhaustive matches must handle it.
- `pina_codama_renderer`: `RenderConfig` gained the public `event_histories` field, so struct literals built without `..RenderConfig::default()` must set it.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #386](https://github.com/pina-rs/pina/pull/386) · _Closed issues:_ [#355](https://github.com/pina-rs/pina/issues/355)

### Features

#### Add the `floats` feature for float and fixed-point fields

_Packages:_ _pina_, _pina_abi_, _pina_cli_, _pina_macros_

The new `floats` feature on `pina` lets `#[account]`, `#[instruction]`, and `#[event]` schemas accept `f32` and `f64` fields and fixed-point `FixedI*<Frac>`/`FixedU*<Frac>` fields. Float fields convert to and from their bit pattern under the hood through the new `pina::PodF32`/`pina::PodF64` alignment-one pods, so generated accessors take and return native floats exactly like `u32` fields do through `PodU32`. Fixed-point fields map to their backing little-endian integer pods, mirroring pinapod's `fixed` feature that Pina now forwards; Pina re-exports the exact pinned `fixed =1.30.0` instance as `pina::fixed`, so schemas never face a version-mismatch failure mode and users need no separate dependency.

Every fractional field is stored as the complete bit pattern of its backing little-endian integer, so all bit patterns are valid stored values, validation stays total, and zeroed payload reads as value zero with the typed discriminator still guarding account identity. Generated Codama clients describe float and fixed-point fields as their backing integers, keeping every Rust, TypeScript, and Dart client working without float codec support; `pina_abi` sizes the new types for migration layout planning, and the macros rewrite float primitives to their pods before the `PinaPod` derive expands, since `ZcField` cannot be implemented for the foreign float primitives. The measured build cost is two extra `no_std` crates (`fixed`, `typenum`) compiled once, with the `pina` rlib byte-identical for programs that do not use the feature.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #401](https://github.com/pina-rs/pina/pull/401) · _Related issues:_ [#270](https://github.com/pina-rs/pina/issues/270)

#### Add an auto opt-in to the migrations config

_Packages:_ _pina_, _pina_macros_

`[migrations].auto` in `pina.toml` accepts `true`, `false`, or a list of `accounts`, `events`, and `instructions`. `pina migrations make` records the resolved policy as `auto` in `migrations/manifest.json` — manifest format 4 — and snapshots every contract of the listed kinds.

The recorded policy and its status reach the public API of two crates: `pina_abi`'s manifest type gains the `auto` field, and `pina_cli` gains new public fields (`Project::migration_auto`, `MakeMigrationsOutput::{auto, build_script}`, the `migrations` field on the account, instruction, and event IR), new error variants (`ProjectError::{InvalidMigrationAuto, UnknownMigrationKind}` and `MigrationError::{AutoPolicyChanged, EnvelopeRemoval, BuildScriptRerunMissing}`), renames the IR's `migratable` field to `migrations`, and changes the arity of `extract_migratable_events`.

Macros now resolve opt-in as an explicit `migrations` token or the manifest's recorded policy, so a program with `auto = true` envelopes every contract without per-item annotations, while a contract that is not yet snapshotted still fails the build with the `pina migrations make` remedy. `migrations = false` overrides the policy for one contract and removing an envelope the manifest already records fails closed as a wire-format change. When a policy is recorded, `make` scaffolds an idempotent `build.rs` emitting `cargo:rerun-if-changed=migrations/manifest.json`, reports the exact line instead of rewriting a hand-written build script, and `check` verifies the directive.

The `examples/migrations_program` example now uses `auto = true` and marks its relay payload `migrations = false`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #394](https://github.com/pina-rs/pina/pull/394) · _Closed issues:_ [#363](https://github.com/pina-rs/pina/issues/363)

#### Add a read-only versioned account view

_Packages:_ _pina_, _pina_macros_

Generated migratable accounts now expose `<Account>::try_from_bytes_versioned(bytes)`, which validates the exact stored representation named by the version envelope and borrows it immutably through the generated `<Account>Versioned` enum (one variant per historical version plus `Current`). The accessor never rewrites, resizes, clears, or requires a writable borrow, and it fails closed for foreign discriminators, unknown or future versions, malformed representations, and bytes that end inside the version envelope (`DataTooShort`). Historical account representations and their payload fields inherit the account's own visibility, so a private or `pub(crate)` account does not widen its API through the generated view; instruction and event histories stay private. This is the read path for read-heavy accounts whose one-time writable touch is genuinely hard to schedule; callers must handle every stored representation explicitly, so migration remains the recommended fix whenever a writable touch is schedulable.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #385](https://github.com/pina-rs/pina/pull/385) · _Closed issues:_ [#364](https://github.com/pina-rs/pina/issues/364) · _Related issues:_ [#338](https://github.com/pina-rs/pina/issues/338)

#### Preview Migration Costs in `pina migrations status`

_Packages:_ _pina_cli_

`pina migrations status` now prints a pre-deploy cost preview derived from the checked-in history and `pina profile`'s static SBF estimates. Per account contract it reports the current size, the bytes a version-0 (day-one) account grows, and the approximate rent deficit at the shared 6,960-lamports-per-grown-byte convention. Per instruction process it names the worst-case adjacent-step ladder a stale account can trigger, with the step count and a static CU estimate; the ladder model and CU model are printed so the numbers stay interpretable, and anything that cannot be estimated reports an explicit reason instead of a zero. The program-wide summary sizes both budgets deliberately and independently: it names the touching transaction funding the most rent (for `max_lamports`) and the one running the longest worst-case ladder (for `MAX_INLINE_STEPS`), because they need not be the same instruction, and quotes the same `max_lamports` remedy text as the `make` growth warning. A `writable`, non-signer process slot that names no checked-in account contract produces an explicit note instead of silently costing nothing.

`pina migrations status --json` gained a `costPreview` object and now emits `{ "statuses": [...], "costPreview": {...} }`; each `MigrationStatus` field keeps its previous name and shape. `pina migrations check --json` still emits the status array unchanged.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #399](https://github.com/pina-rs/pina/pull/399) · _Closed issues:_ [#341](https://github.com/pina-rs/pina/issues/341)

#### Document the migration cost preview in the bundled skill

_Packages:_ _pina_skill_

`references/migrations.md` now covers the `pina migrations status` cost preview: per-contract current size, day-one growth, and rent deficit at the shared 6,960-lamports-per-byte convention; per-instruction worst-case ladders bounded by `MAX_INLINE_STEPS` (8); and the program-wide summary that names the transaction funding the most rent and, independently, the one carrying the longest ladder. It records that the static CU figure sums `pina profile` estimates, excludes executor and runtime effects, prints `CU unavailable: <reason>` instead of a zero, and that only writable non-signer instruction slots join against account contracts, with unlinked slots producing an explicit note.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #402](https://github.com/pina-rs/pina/pull/402) · _Related issues:_ [#399](https://github.com/pina-rs/pina/issues/399)

#### Add migration workflow guidance to the bundled skill

_Packages:_ _pina_skill_

The skill now ships `references/migrations.md`, an end-to-end operational checklist for the opt-in versioned ABI: the `[discriminator][schema version][payload]` envelope, per-contract and `[migrations].auto` opt-in, the `pina migrations make`/`check`/`status` loop, the checked-in manifest as macro policy source, automatic versus manual transitions, runtime migration and event provenance, read-only account handling, budget failures, and the legacy-adoption limit.

`SKILL.md` routes migration work to the new reference and adds the invariants that keep it safe: run `make` after a schema change, never strip a recorded envelope, keep the manifest and generated clients in sync, and preserve published wire formats. The CLI reference documents the `cli-rust`, `cli-ts`, and `cli-dart` client ecosystems and the migration-aware generated code, and the project-setup reference documents the `[migrations]`, `[clients]`, and `build.rs` requirements.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #397](https://github.com/pina-rs/pina/pull/397)

### Fixes

- **pina**: **Upgrade pinapod to 0.3.2.** Bump the workspace `pinapod` dependency from 0.3.1 to 0.3.2 and refresh the pina_fuzz lock files. No pina source changes are required: pina re-exports and type-mentions the pinapod API, and 0.3.2 changes no public API. The release cuts generated compact validation to bounded plain arithmetic — vector element validation strides the payload once through the audited `from_raw_parts` slice pattern instead of re-deriving every element offset, one- and two-byte prefix tail ends and byte lengths use plain adds/multiplies licensed by a compile-time division-form capacity assertion, and one- and two-byte optional tail prefixes are read with a single bounds compare plus a constant-width decode. Four- and eight-byte prefixes keep the checked arithmetic, so lengths that saturate or exceed `usize` on 32-bit targets can never wrap a plain sum before the bounds check. Fixed-layout `validate_exact` takes a single length compare on the happy path. Measured on-chain: compact `validate` with dense non-trivial elements drops 5 compute units and every other measured instruction is unchanged; wire format, validation order, error variants, and error precedence are unchanged. One compile-time edge: schemas declaring a one- or two-byte-prefix vector whose `max * size_of::<T>()` exceeds `isize::MAX` now fail to compile instead of always failing validation at runtime. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #400](https://github.com/pina-rs/pina/pull/400)

#### Name migration budget failures by their remedy

_Packages:_ _pina_, _pina_cli_

On-chain migration budget failures are now separately diagnosable. `MigrationWorkspaceExceeded` (`0xFFFF_FFF4`), `MigrationAccountGrowthExceeded` (`0xFFFF_FFF3`), and `MigrationLamportBudgetExceeded` (`0xFFFF_FFF2`) replace the single `MigrationBudgetExceeded` for the executor's workspace, realloc-growth, and rent-budget checks, and each variant's rustdoc names the constant that fixes the failure. `MigrationUnavailable` documents that its remedy is rebalancing a ladder that exceeds the account's generated `MAX_INLINE_STEPS`, and the legacy aggregate code stays at `0xFFFF_FFF5` so program binaries compiled before the split remain decodable. `pina migrations make` now quotes the shared `max_lamports` remedy in its growth warning, names the on-chain error it prevents, and warns separately when the cumulative worst-case growth a supported stale account walks across its inline ladder — not only one adjacent transition — exceeds the runtime's 10,240-byte per-instruction realloc cap.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #390](https://github.com/pina-rs/pina/pull/390) · _Closed issues:_ [#367](https://github.com/pina-rs/pina/issues/367) · _Related issues:_ [#341](https://github.com/pina-rs/pina/issues/341)

#### Render signed integer instruction arguments

_Packages:_ _pina_cpi_renderer_

The CPI renderer rejected `i8`, `i16`, `i32`, `i64`, and `i128` instruction arguments with `unsupported argument format`, so a program whose instruction carried a signed value (a timestamp, delta, or offset) could not generate a CPI client at all, even though Pina maps those fields to `PodI8`-`PodI128` and the Dart renderer already rendered them.

Signed formats now render as their native Rust types and share the two's-complement little-endian write used by the unsigned formats, so a negative value encodes to the bytes the program decodes. Floating point and `shortU16` arguments remain unsupported, and that rejection now names the supported formats. The Anchor fixture used by the CLI compile test carries an `i64` argument so the converter, renderer, and generated crate stay covered end to end.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #393](https://github.com/pina-rs/pina/pull/393)

### Notes

#### Clarify the supported migration version widths

_Packages:_ _pina_cli_

The migration version envelope accepts `u8`, `u16`, and `u32` only. Documentation now separates that setting from discriminator width, which does support `u64`, and a configuration test pins the rejection of `version-type = "u64"` with an error naming the supported widths.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #389](https://github.com/pina-rs/pina/pull/389) · _Closed issues:_ [#353](https://github.com/pina-rs/pina/issues/353)

## [0.16.0](https://github.com/pina-rs/pina/releases/tag/v0.16.0) (2026-09-12)

Grouped release for `core`.

### Breaking Changes

- Upgrade the workspace to the Pinocchio 0.11 crate family (`pinocchio` 0.11, `pinocchio-system` 0.6, `pinocchio-token` 0.6, `pinocchio-token-2022` 0.3, `pinocchio-memo` 0.4, and `pinocchio-associated-token-account` 0.4).
- Raise the workspace `rust-version` baseline to `1.89.0` to match upstream requirements.
- Change the entrypoint and account parsing model from `&[AccountView]` to `&mut [AccountView]`.
- Change `ProcessAccountInfos::process` to consume `self` instead of borrowing `&self`.
- Change `AsAccount::as_account` / `as_account_mut` to return guard-backed `Ref<T>` / `RefMut<T>` values.
- Extend `#[derive(Accounts)]` to support `&'a mut AccountView` and `&'a mut [AccountView]`, and use mutable fields to infer writable accounts in generated IDLs.
- Split close and realloc behavior: `close_with_recipient()` no longer zeroes account data implicitly, and realloc helpers are gated behind the new `account-resize` feature.
- Upgrade to PinaPod v0.2 and replace `ZeroPod*` names with `PinaPod`, `PinaPodFixed`, `PinaPodCompact`, and `PinaPodError`.
- Make manual `PinaPodFixed` implementations unsafe and replace ambiguous fixed reads with exact and prefix methods.
- Separate native PinaPod schemas from their generated zero-copy storage views. Account loaders return `TypeZc`, and storage fields use PinaPod's accessor methods.
- Remove Pina's whole-object `to_bytes()`, `PinaSerialize`, generic `InstructionBuilder`, custom `PodEnum`, and generic pointer-cast helpers. Inactive string and vector capacity is no longer observable through Pina.
- Replace staged compact setters, `commit`, and caller-ordered reallocation with generated patches and `UpdateResizableAccount`. The new builder uses `rent_account` for growth funding and shrink refunds.
- Token loaders no longer project Token-2022 bytes into legacy SPL Token state. Multi-program callers receive a guard-backed enum that preserves the concrete upstream type and extension layout.

#### Consolidate canonical PDA creation

_Packages:_ _pina_

Make typed explicit-bump creation builders enforce canonical bumps and reuse a single derivation for validation and signing. Add bump-aware fixed initializers and compact patch factories, preserve generated-client PDA resolution, and rename the low-level noncanonical allocator so its relaxed guarantee is visible at the call site.

The canonical-bump lint now directs creation code to the checked builders while retaining its validation-only protection for `assert_seeds_with_bump`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #317](https://github.com/pina-rs/pina/pull/317)

#### prefer guard-backed fixed-account loading

_Packages:_ _pina_, _pina_lints_

Fixed-account size mismatches now return `InvalidAccountSize` from `assert_type`, `as_account`, `as_account_mut`, and generated fixed-PDA loaders. Examples and documentation avoid redundant `assert_type` calls before `as_account*` or generated `load_pda*` methods. The deny-by-default raw zero-copy cast lint now rejects direct `bytemuck` account casts at the `ProcessAccountInfos::process` or `process_instruction` boundary because a prior validation-only assertion cannot bind a later cast to the validated borrow.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #315](https://github.com/pina-rs/pina/pull/315)

#### Bind lamport ownership checks to mutation

_Packages:_ _pina_, _pina_cli_, _pina_lints_

Replace `LamportTransfer::send` with `send_owned`, require a program ID in account-close methods and builders, and reject wrong-owner accounts before any balance or data mutation. Remove the lexical owner-before-send lint because the safe operation now performs the check.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #319](https://github.com/pina-rs/pina/pull/319)

#### Upgrade pinapod to 0.3

_Packages:_ _pina_

Bump the workspace `pinapod` dependency from 0.2 to 0.3.1 and refresh the pina_fuzz lock files. Pina only re-exports and type-mentions the pinapod API, so no pina source changes were required, but the upgrade is breaking for downstream code that matches on `pina::PinaPodError` exhaustively: the error is now `#[non_exhaustive]` and requires a wildcard arm. `PodOption::raw_tag` returns `u64` so eight-byte tags cannot truncate, `PodOption` accepts eight-byte prefixes, and generated compact readers cache tail offsets for constant-time accessors. The wire format is unchanged.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #371](https://github.com/pina-rs/pina/pull/371)

#### Consolidate checked token loaders

_Packages:_ _pina_, _pina_cli_, _pina_lints_

Make canonical SPL Token or Token-2022 ownership an explicit contract of every public token loader. The implementation delegates ownership and layout validation to the pinned upstream checked account-view parsers without repeating their owner comparison. The ATA loader additionally validates the derived address and the current authority and mint stored in account data.

Remove the redundant `*_checked` loader aliases. Also retire `require_owner_before_token_cast` and `require_associated_token_address_before_ata_cast`, because runtime loaders now enforce both conditions without lexical lint checks.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #316](https://github.com/pina-rs/pina/pull/316)

#### ship the lint driver prebuilt with pina

_Packages:_ _pina_cli_, _pina_lints_

Stop building and installing the security-lint driver per user. The lints are statically linked into `pina_lint_driver`, which now ships prebuilt next to the `pina` CLI on every release target whose runner can host the pinned nightly, with npm platform packages carrying it the same way; `pina lint` resolves the driver beside its own executable and runs it directly. Targets without a matching runner ship CLI-only archives and `pina lint` fails there with guidance toward the prebuilt channels or `PINA_LINT_DRIVER_PATH`. The release pipeline builds the driver with the pinned nightly from `rust-toolchain.toml` on runners whose architecture matches the release target, because `rustc-dev` ships compiler libraries only for a toolchain's own host, so targets without a matching runner ship CLI-only archives.

Remove the `cargo install pina_lints` machinery, the Cargo-home driver cache keyed by the `rustc -vV` fingerprint, and the Dylint-compatible cdylib crate type and protocol symbols: nothing loads lint libraries dynamically anymore. The CLI still prepends the active toolchain's sysroot library directory to the dynamic-library search path and starts the bundled driver once before the lint run, so a project whose toolchain differs from the pinned nightly fails fast with an error naming the required release instead of a loader exit deep inside cargo. Treat empty `CARGO` environment values like unset variables. `PINA_LINT_DRIVER_PATH` continues to point local lint development at a workspace-built driver; the `security:pina-lint` task exports the same library path for its direct `cargo check` invocation.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #336](https://github.com/pina-rs/pina/pull/336) · _Closed issues:_ [#334](https://github.com/pina-rs/pina/issues/334)

#### make lint contracts executable and expand coverage

_Packages:_ _pina_cli_, _pina_lints_

Add a typed lint for unchecked mutable remaining-account access, including UFCS, function-item, and macro-expanded call shapes. Enforce explicit pass/fail outcomes in UI fixtures, and fix missed runtime bounds, stale or aliased remaining-account proofs, bounded iterator-adapter false positives, primitive-integer and nested asset arithmetic classification, mutable-borrow closure and alias gaps, canonical instruction dispatch, missing root program IDs, syntax-based or destructured borrow-guard misclassification, the no-op `let _ = guard` false negative, closure invocation ordering around CPI, and loop-carried invalidation of remaining-account bounds.

Key the installed lint driver by the complete `rustc -vV` report, including its commit when available, so distinct reported compiler identities cannot reuse the same cached binary and source-built compilers without commit metadata remain supported. Use a SHA-256 content identity so Cargo notices an in-place driver rebuild.

See the hardened security-lint migration guide for the duplicate-account and bound-check rewrites required by the new deny-level behavior.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #324](https://github.com/pina-rs/pina/pull/324)

#### Add CLI client generation for Codama IDLs in three languages: `pina generate --client cli-rust`, `--client cli-ts`, and `--client cli-dart`.

_Packages:_ _pina_cli_

- `pina_cli_renderer` (new crate): renders complete clap-based CLI crates — one subcommand per instruction with typed, validated flags, automatic PDA derivation from IDL seed definitions, a `fetch` command per state account (compact-aware), decoded program-error names, and shared RPC/keypair/send/simulate plumbing with https-only endpoint enforcement and account-owner checks.
- `@pina-rs/codama-renderer-cli` (new package): renders commander-based TypeScript CLI apps on generated `@solana/kit` clients and `args`-based Dart CLI commands on generated solana_kit clients, with the same command surface and safety rules.
- `pina_cli`: `pina codama generate` gains opt-in `--cli-rust-out`, `--cli-ts-out`, and `--cli-dart-out`; CLI generation runs only when one of them is provided.
- `pina_codama_renderer`: emit `Vec::with_capacity(remaining_accounts.len())` instead of `0 + len` for instructions without accounts.

Generated CLIs for every example program are committed under `codama/clients/cli/{rust,ts,dart}`; the Rust crates are workspace members, the TypeScript apps are covered by `check:js`, and the Dart package is analyzer-clean.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #335](https://github.com/pina-rs/pina/pull/335) · _Closed issues:_ [#65](https://github.com/pina-rs/pina/issues/65)

#### Correct CPI and sysvar validation guidance

_Packages:_ _pina_lints_

Require validation of the exact program account passed to explicitly unverified CPI calls. Static builders and Pinocchio Token's verified `invoke_with_program` variants do not require a preceding account assertion. Accept Pinocchio's checked typed sysvar loaders without a redundant `assert_sysvar()` call.

Migration: remove assertions added only before `invoke`, `invoke_signed`, `invoke_with_program`, or `invoke_signed_with_program`. Those APIs already fix or verify their target. Keep exact-target validation before direct `invoke_with_unverified_program` and `invoke_signed_with_unverified_program` calls.

The proof must be a resolved Pina assertion against a const, immutable static, or unmodified alias of one whose failure is enforced with `?`, `unwrap()`, or `expect()` on every continuing path. Instruction inputs no longer count as trusted expected IDs. Failure-side `map_err()` and `inspect_err()` adapters are accepted before extraction, and the returned account value can be bound or chained. Discarded results, failure inspection, same-named methods, and one-branch checks no longer count. Success-side `map()`, `and_then()`, and `inspect()` adapters also do not establish proof because their callbacks can replace the validated binding before execution continues. Assignments, mutable borrows, `&mut self` method calls, and closures that may mutate a captured binding invalidate the earlier proof. Unverified CPI methods can no longer be stored as function values. Replace aliases, casts, containers, or closures with a direct method or UFCS call so the lint can see the exact target argument. A narrow lint allowance remains available for a reviewed abstraction that authenticates its target by another mechanism.

Checked `Clock`, `Rent`, `Instructions`, and `SlotHashes` account-view constructors remain accepted through ordinary Rust extraction, adapters, tuples, patterns, and control flow. Constructors that do not validate sysvar identity are now denied at their source. The affected APIs are the `Clock` and `Rent` byte constructors, `Instructions::new_unchecked`, and `SlotHashes::new` or `new_unchecked`. These constructors also cannot be stored as function values. Prefer a checked loader.

Before deliberate raw parsing, successfully call Pina's `assert_sysvar()` with the matching canonical `pina_sdk_ids::sysvar::<name>::ID` on every continuing path. A recognized canonical ID can now establish proof for a generically named binding such as `epoch_sysvar`; known names still require the matching ID. The returned account value can be bound or chained, and failure-side adapters are accepted before extraction. Place a narrow, reviewed lint allowance directly on the unchecked constructor. Discarded results, failure inspection, same-named methods or ID constants, one-branch checks, success-side callbacks, assignments, mutable borrows, `&mut self` method calls, and closures that may replace the asserted binding no longer establish proof.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #321](https://github.com/pina-rs/pina/pull/321)

#### Enforce emptiness in typed creation builders

_Packages:_ _pina_lints_

The four typed creation builders now reject targets whose storage holds any nonzero byte with `AccountAlreadyInitialized` before allocating. The deny-by-default `require_empty_before_init` lint is retired: remove it from `pina.toml` `[lints]` sections and drop manual pre-creation `assert_empty()` calls. Keep `assert_empty()` calls that guard raw `CreateAccount` allocations or token-account creation.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #332](https://github.com/pina-rs/pina/pull/332)

### Features

- Add a standalone `memo` feature that re-exports `pinocchio_memo` as `pina::memo`.
- Preserve `TokenAccount` compatibility aliases through `pina::token` and `pina::token_2022` wrapper modules.
- Infer writable Codama/IDL accounts from mutable `#[derive(Accounts)]` fields in `pina_cli`.

#### Accept PinaPod collections and nested options

Pina re-exports PinaPod's fixed-capacity `PodOption`, `PodString`, and `PodVec` types. Fixed account, instruction, and event schemas now accept `String<N>`, `Vec<T, N>`, and recursively fixed `Option<T>` fields. PinaPod initializes full fixed capacity, clears removed payloads, and recursively validates tags, prefixes, active elements, booleans, enums, and UTF-8.

Compact schemas now accept multiple tails using `String<N>`, `Vec<T, N>` for fixed `T`, `Option<String<N>>`, `Option<Vec<T, N>>` for fixed `T`, and `Vec<String<M>, N>`. Fixed `Option<T>` values stay in the header. Use `PodString<N, PFX>` or `PodVec<T, N, PFX>` for an explicit `1`, `2`, `4`, or `8` byte prefix.

New mdt providers:

- `podCollectionTypesTable` — collection types reference table
- `podCollectionDescription` — collection type semantics

Account, instruction, and event schemas derive `PinaPod`. Their `initialize` helpers zero caller-owned storage, write the discriminator, configure the view, and validate the finished value. Generated client instruction builders own their initialized buffers and do not expose schema object representations.

`CreateProgramAccount` and `CreateProgramAccountWithBump` now provide `invoke_with` and `invoke_signed_with`. These methods configure the generated fixed-account view before final validation, so accounts with required nonzero initial values can be created in one operation. Plain `invoke` and `invoke_signed` remain the all-zero-field convenience paths. Compact creation builders now require a generated initialization patch.

Generated TypeScript and Dart codecs reject over-capacity values rather than truncating them. Decoders validate capacities before allocation and apply the same discriminator, boolean, option, and UTF-8 rules as the on-chain PinaPod views.

#### Add first-class automatic ABI migrations

_Packages:_ _pina_, _pina_abi_, _pina_cli_, _pina_macros_, _pina_codama_renderer_, _pina_cpi_renderer_, _pina_test_

Opt migration-aware accounts, instruction payloads, and events into checked-in ABI history with recoverable pending deployments, immutable publication receipts that pin every published schema hash, and generated adjacent transitions. Programs can migrate fixed or compact account data on demand, old instruction payloads normalize into the current representation, compatible account lists may append optional slots, and pina_test can replay historical fixtures and verify rollback behavior. The IDL dispatch lint ignores generated runtime entrypoint helpers while continuing to check source handlers, including unsafe entrypoints.

**Behavior change for every Pina program:** the generated `Accounts` parser now treats a missing trailing optional account as `None` instead of failing with `NotEnoughAccountKeys`. Recompiled programs accept shortened account lists, so handlers must treat trailing optional accounts as untrusted and possibly absent in any request; keep program-address fillers in place when omitting optional accounts in the middle of a list.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #329](https://github.com/pina-rs/pina/pull/329)

#### Load stored-bump compact PDAs in one borrow

_Packages:_ _pina_, _pina_macros_

Generate `Type::with_pda` for compact accounts with a stored bump. The helper validates the owner, compact representation, canonical bump, and derived PDA address before it runs the caller's closure.

Avoid repeated account-property validation inside compact resize and update operations. The IDL parser now recognizes `with_pda` as PDA validation.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #318](https://github.com/pina-rs/pina/pull/318)

- **pina**: **Enforce emptiness in typed creation builders.** The four typed creation builders now reject targets whose storage holds any nonzero byte with `AccountAlreadyInitialized` before allocating. The deny-by-default `require_empty_before_init` lint is retired: remove it from `pina.toml` `[lints]` sections and drop manual pre-creation `assert_empty()` calls. Keep `assert_empty()` calls that guard raw `CreateAccount` allocations or token-account creation. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #332](https://github.com/pina-rs/pina/pull/332)

#### Add Declarative Validation

_Packages:_ _pina_, _pina_cli_, _pina_macros_

Add feature-gated, allocation-free validation annotations for accounts, instructions, events, and instruction account lists. Teach Codama extraction about client-visible account constraints while preserving manual validation-chain inference, and publish the complete API through the crate, book, terminal docs, and Pina skill.

##### Before and After

Programs can keep using direct checks:

```rust
let args = TransferInstruction::try_from_bytes(data)?;
if args.amount() == 0 || args.amount() > 1_000_000 {
	return Err(TransferError::InvalidAmount.into());
}

self.authority.assert_signer()?;
self.source.assert_owner(&ID)?.assert_not_empty()?;
```

With the `validation` feature, the equivalent reusable contract can live beside the affected fields:

```rust
#[instruction(discriminator = Instruction::Transfer)]
pub struct TransferInstruction {
	#[pina(validate(
		min = 1,
		max = 1_000_000,
		error = TransferError::InvalidAmount
	))]
	pub amount: u64,
}

#[derive(Accounts)]
pub struct TransferAccounts<'a> {
	#[pina(validate(signer))]
	pub authority: &'a AccountView,

	#[pina(validate(owner = ID, not_empty))]
	pub source: &'a mut AccountView,
}
```

The generated implementation uses the same validation primitives as the direct form, so the annotations remain optional syntax sugar. Codama continues to generate clients from either style.

##### Examples

The new `examples/validation_program` project exercises numeric and length rules, custom errors, and cross-field hooks on instructions, account state, events, and `#[derive(Accounts)]` account lists. It also shows an explicit rule that combines decoded instruction data with loaded state. The existing `events_program` now provides a smaller retrofit example with numeric, exact-length, and custom event checks.

The reusable before-and-after guide and full example summary are maintained in `templates/validation.t.md` with MDT and consumed by the validation guide and the new example readme.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #320](https://github.com/pina-rs/pina/pull/320)

#### Reserve the framework Migrate instruction

_Packages:_ _pina_, _pina_abi_, _pina_cli_, _pina_macros_, _pina_codama_renderer_

Pina now reserves the all-ones discriminator of every instruction width for a framework migration instruction, and `#[discriminator]` rejects user variants that claim the reserved value at compile time. Programs with migratable accounts route the reserved instruction through the new `MigrateContext` runtime helper, which validates the `[payer, systemProgram, …accounts]` layout, rejects duplicated slots and foreign-owned accounts, draws every rent transfer from one instruction-wide lamport cap, and runs the same on-demand migration executor as the inline path. Machines whose instruction space is one byte wide can identify the instruction with `is_migrate_instruction`, and the migrations example exercises the whole route through its Surfpool suite, including the shared budget. The CLI migrations module is also split by concern, and `pina migrations make` now settles draft refreshes with the answers already recorded on the draft, never proposes one added field as the rename target of two removals, and fails closed when a `--rename` targets a field the change did not add. Generated TypeScript, Dart, and Rust clients now emit per-account `needsMigration` envelope checks and a `Migrate` instruction composer with placeholder fill and trailing-slot truncation, so catch, migrate, and retry is a routine flow. Codama IDLs now carry every `#[event]` struct as an `eventNode` with its constant discriminator and field schema, and the JavaScript hardening pass repairs the generated event decoders' discriminator guards so they typecheck. A new `pina migrations inspect <ADDRESS>` command fetches an account over RPC, decodes its discriminator and version envelope against the manifest, reports stored versus current version with per-hop byte sizes and rent estimates, exits non-zero for stale or future accounts, and supports `--json`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #369](https://github.com/pina-rs/pina/pull/369) · _Closed issues:_ [#338](https://github.com/pina-rs/pina/issues/338), [#339](https://github.com/pina-rs/pina/issues/339), [#340](https://github.com/pina-rs/pina/issues/340), [#348](https://github.com/pina-rs/pina/issues/348), [#356](https://github.com/pina-rs/pina/issues/356), [#357](https://github.com/pina-rs/pina/issues/357), [#358](https://github.com/pina-rs/pina/issues/358), [#359](https://github.com/pina-rs/pina/issues/359), [#360](https://github.com/pina-rs/pina/issues/360), [#361](https://github.com/pina-rs/pina/issues/361) · _Related issues:_ [#329](https://github.com/pina-rs/pina/issues/329), [#337](https://github.com/pina-rs/pina/issues/337), [#341](https://github.com/pina-rs/pina/issues/341), [#353](https://github.com/pina-rs/pina/issues/353), [#355](https://github.com/pina-rs/pina/issues/355), [#362](https://github.com/pina-rs/pina/issues/362)

- _Packages:_ _pina_cli_, _pina_lints_ **add the deny_unused_account_borrow_guards lint.** New warn-level lint flags account borrow guards bound to locals that are never read, with a machine-applicable multipart fix that discards the guard immediately (as a `?` statement, with the orphaned `drop(local);` removed in the same edit). Fix mode now attaches the lint driver through `RUSTC_WORKSPACE_WRAPPER` because the `cargo fix` proxy bypasses `RUSTC_WRAPPER` for primary units. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #314](https://github.com/pina-rs/pina/pull/314)

#### Generated CPI crates follow the source naming convention

_Packages:_ _pina_cli_, _pina_cpi_renderer_

The CPI scaffold previously forced a kebab-cased crate name (`counter-program-cpi`) even when the source program used underscores. The scaffold now preserves the source name's own convention: snake-cased names produce `<name>_cpi` and hyphenated names produce `<name>-cpi`.

`RenderConfig` gained an optional `package_name` field so callers can pass the exact package name; when it is unset, the renderer falls back to the snake-cased IDL program name plus `_cpi`. The CLI threads the example or project package name through generation, and the checked-in CPI clients were regenerated under the new convention.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #313](https://github.com/pina-rs/pina/pull/313)

#### Add local profiler baseline comparison

_Packages:_ _pina_cli_, _pina_profile_

`pina profile compare <BASELINE>` profiles the current SBF artifact, diffs it against a saved report, and prints a delta-oriented summary that answers "what changed between these two builds?".

The baseline may be any report written by `pina profile --json --output`, or a new versioned baseline document carrying an explicit `schema_version` marker; unknown versions and non-profile documents fail with clear errors instead of being silently misread. Functions are matched by symbol name, and added, removed, changed, and unchanged functions are reported separately.

The text output prints total deltas followed by per-function deltas sorted by absolute CU change, colored red for increases and green for decreases. `--json` emits a stable, ordered comparison document with a `schema_version`, total snapshots and deltas, the applied threshold, an overall status, and the sorted function array, so identical inputs always produce identical bytes.

`--fail-cu` (default 500) and `--fail-percent` (default 10) mirror the CI compute-unit failure policy: the exit status is 2 only when the total CU regression reaches both limits, 0 otherwise, and 1 for operational errors. Local runs therefore reproduce the CI gate by default.

The performance workflow now uses this to diff every tracked example at function level. A new `scripts/profile-example-diffs.ts` step in the `program-profiles` job pairs the base and head static profiles the job already produces, runs `pina profile compare` per program, and publishes a diagnostic "Program function-level profile diffs" section in the consolidated performance report: per-program tables of added, removed, and changed functions sorted by absolute CU delta (increases flagged), plus new baselines, skipped programs, and unchanged programs on a single line. New baselines, skipped programs, and individual comparison failures are reported without failing the run; the instruction compute-unit policy gate remains the sole enforcement point.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #345](https://github.com/pina-rs/pina/pull/345) · _Closed issues:_ [#129](https://github.com/pina-rs/pina/issues/129) · _Related issues:_ [#125](https://github.com/pina-rs/pina/issues/125)

#### Add CLI client generation for Codama IDLs in three languages: `pina generate --client cli-rust`, `--client cli-ts`, and `--client cli-dart`.

_Packages:_ _pina_cli_renderer_, _pina_codama_renderer_cli_

- `pina_cli_renderer` (new crate): renders complete clap-based CLI crates — one subcommand per instruction with typed, validated flags, automatic PDA derivation from IDL seed definitions, a `fetch` command per state account (compact-aware), decoded program-error names, and shared RPC/keypair/send/simulate plumbing with https-only endpoint enforcement and account-owner checks.
- `@pina-rs/codama-renderer-cli` (new package): renders commander-based TypeScript CLI apps on generated `@solana/kit` clients and `args`-based Dart CLI commands on generated solana_kit clients, with the same command surface and safety rules.
- `pina_cli`: `pina codama generate` gains opt-in `--cli-rust-out`, `--cli-ts-out`, and `--cli-dart-out`; CLI generation runs only when one of them is provided.
- `pina_codama_renderer`: emit `Vec::with_capacity(remaining_accounts.len())` instead of `0 + len` for instructions without accounts.

Generated CLIs for every example program are committed under `codama/clients/cli/{rust,ts,dart}`; the Rust crates are workspace members, the TypeScript apps are covered by `check:js`, and the Dart package is analyzer-clean.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #335](https://github.com/pina-rs/pina/pull/335) · _Closed issues:_ [#65](https://github.com/pina-rs/pina/issues/65)

- **pina_test**: **Add Benchmark-Aware Program Tests.** Allow Surfpool program tests to resolve artifacts from a benchmark manifest and record simulated instruction compute units. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #322](https://github.com/pina-rs/pina/pull/322)

### Fixes

- _Packages:_ _pina_, _pina_macros_ **Preserve Declarative Validation at Mutation Boundaries.** Zero fixed, instruction, event, and compact-creation storage when initialization or application validation fails. Compact builders now accept the account's generated patch type, including wrappers that implement `PinaCompactPatch`, so structural and application validation cannot be bypassed by an unrelated safe `PinaPodPatch` implementation. Callers must propagate post-patch errors so Solana rolls back rejected bytes and any associated rent movement. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #328](https://github.com/pina-rs/pina/pull/328)
- _Packages:_ _pina_abi_, _pina_cli_, _pina_lints_, _pina_macros_, _pina_codama_renderer_, _pina_cpi_renderer_, _pina_test_ **Upgrade pinapod to 0.3.** Bump the workspace `pinapod` dependency from 0.2 to 0.3.1 and refresh the pina_fuzz lock files. Pina only re-exports and type-mentions the pinapod API, so no pina source changes were required, but the upgrade is breaking for downstream code that matches on `pina::PinaPodError` exhaustively: the error is now `#[non_exhaustive]` and requires a wildcard arm. `PodOption::raw_tag` returns `u64` so eight-byte tags cannot truncate, `PodOption` accepts eight-byte prefixes, and generated compact readers cache tail offsets for constant-time accessors. The wire format is unchanged. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #371](https://github.com/pina-rs/pina/pull/371)

#### Load stored-bump compact PDAs in one borrow

_Packages:_ _pina_cli_

Generate `Type::with_pda` for compact accounts with a stored bump. The helper validates the owner, compact representation, canonical bump, and derived PDA address before it runs the caller's closure.

Avoid repeated account-property validation inside compact resize and update operations. The IDL parser now recognizes `with_pda` as PDA validation.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #318](https://github.com/pina-rs/pina/pull/318)

#### Consolidate canonical PDA creation

_Packages:_ _pina_cli_, _pina_lints_, _pina_skill_

Make typed explicit-bump creation builders enforce canonical bumps and reuse a single derivation for validation and signing. Add bump-aware fixed initializers and compact patch factories, preserve generated-client PDA resolution, and rename the low-level noncanonical allocator so its relaxed guarantee is visible at the call site.

The canonical-bump lint now directs creation code to the checked builders while retaining its validation-only protection for `assert_seeds_with_bump`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #317](https://github.com/pina-rs/pina/pull/317)

- **pina_cli**: **Enforce emptiness in typed creation builders.** The four typed creation builders now reject targets whose storage holds any nonzero byte with `AccountAlreadyInitialized` before allocating. The deny-by-default `require_empty_before_init` lint is retired: remove it from `pina.toml` `[lints]` sections and drop manual pre-creation `assert_empty()` calls. Keep `assert_empty()` calls that guard raw `CreateAccount` allocations or token-account creation. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #332](https://github.com/pina-rs/pina/pull/332)

#### Harden the generated CLIs and the renderer:

_Packages:_ _pina_cli_, _pina_cli_renderer_, _pina_codama_renderer_cli_

- the https-only endpoint check now parses the URL authority and compares the exact loopback host, so `http://localhost.evil.com` or `http://127.0.0.1@evil.com` are rejected instead of trusted
- generated TypeScript fetch commands verify account ownership before decoding, and `--program-id` is validated instead of cast
- generated TypeScript apps declare `commander` and a kit version matching the emitted code, so `npm install` yields a runnable app
- regeneration in update mode refuses destinations missing the `.pina-generated` marker instead of clobbering hand-written CLIs
- IDL names that would emit invalid Rust identifiers are rejected with a clear renderer error
- global flags work after the subcommand in generated Rust CLIs

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #373](https://github.com/pina-rs/pina/pull/373) · _Related issues:_ [#335](https://github.com/pina-rs/pina/issues/335)

#### Add first-class automatic ABI migrations

_Packages:_ _pina_lints_

Opt migration-aware accounts, instruction payloads, and events into checked-in ABI history with recoverable pending deployments, immutable publication receipts that pin every published schema hash, and generated adjacent transitions. Programs can migrate fixed or compact account data on demand, old instruction payloads normalize into the current representation, compatible account lists may append optional slots, and pina_test can replay historical fixtures and verify rollback behavior. The IDL dispatch lint ignores generated runtime entrypoint helpers while continuing to check source handlers, including unsafe entrypoints.

**Behavior change for every Pina program:** the generated `Accounts` parser now treats a missing trailing optional account as `None` instead of failing with `NotEnoughAccountKeys`. Recompiled programs accept shortened account lists, so handlers must treat trailing optional accounts as untrusted and possibly absent in any request; keep program-address fillers in place when omitting optional accounts in the middle of a list.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #329](https://github.com/pina-rs/pina/pull/329)

- **pina_lints**: **reject interior-mutable statics as trusted provenance.** The `require_program_check_before_cpi` lint no longer treats a const or immutable static whose type contains interior mutability as a compile-time-trusted expected ID. The declared type must be `Freeze` — no `UnsafeCell` anywhere in the type — so `static TARGET: Mutex<Pubkey>`, a raw `UnsafeCell` wrapper, a struct with an interior-mutable field, or a const of reference type aliasing an interior-mutable static falls through to the narrow allowance path instead of authenticating a dynamic CPI target. Consts, assoc consts, and immutable `Freeze` statics (for example plain `Address` or `[u8; 32]` values) remain accepted provenance. Code that deliberately passes a runtime-replaceable expected ID must use a narrowly scoped lint allowance with documented authentication. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #347](https://github.com/pina-rs/pina/pull/347) · _Closed issues:_ [#330](https://github.com/pina-rs/pina/issues/330) · _Related issues:_ [#321](https://github.com/pina-rs/pina/issues/321)

#### Add CLI client generation for Codama IDLs in three languages: `pina generate --client cli-rust`, `--client cli-ts`, and `--client cli-dart`.

_Packages:_ _pina_codama_renderer_

- `pina_cli_renderer` (new crate): renders complete clap-based CLI crates — one subcommand per instruction with typed, validated flags, automatic PDA derivation from IDL seed definitions, a `fetch` command per state account (compact-aware), decoded program-error names, and shared RPC/keypair/send/simulate plumbing with https-only endpoint enforcement and account-owner checks.
- `@pina-rs/codama-renderer-cli` (new package): renders commander-based TypeScript CLI apps on generated `@solana/kit` clients and `args`-based Dart CLI commands on generated solana_kit clients, with the same command surface and safety rules.
- `pina_cli`: `pina codama generate` gains opt-in `--cli-rust-out`, `--cli-ts-out`, and `--cli-dart-out`; CLI generation runs only when one of them is provided.
- `pina_codama_renderer`: emit `Vec::with_capacity(remaining_accounts.len())` instead of `0 + len` for instructions without accounts.

Generated CLIs for every example program are committed under `codama/clients/cli/{rust,ts,dart}`; the Rust crates are workspace members, the TypeScript apps are covered by `check:js`, and the Dart package is analyzer-clean.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #335](https://github.com/pina-rs/pina/pull/335) · _Closed issues:_ [#65](https://github.com/pina-rs/pina/issues/65)

#### Add Declarative Validation

_Packages:_ _pina_cpi_renderer_

Add feature-gated, allocation-free validation annotations for accounts, instructions, events, and instruction account lists. Teach Codama extraction about client-visible account constraints while preserving manual validation-chain inference, and publish the complete API through the crate, book, terminal docs, and Pina skill.

##### Before and After

Programs can keep using direct checks:

```rust
let args = TransferInstruction::try_from_bytes(data)?;
if args.amount() == 0 || args.amount() > 1_000_000 {
	return Err(TransferError::InvalidAmount.into());
}

self.authority.assert_signer()?;
self.source.assert_owner(&ID)?.assert_not_empty()?;
```

With the `validation` feature, the equivalent reusable contract can live beside the affected fields:

```rust
#[instruction(discriminator = Instruction::Transfer)]
pub struct TransferInstruction {
	#[pina(validate(
		min = 1,
		max = 1_000_000,
		error = TransferError::InvalidAmount
	))]
	pub amount: u64,
}

#[derive(Accounts)]
pub struct TransferAccounts<'a> {
	#[pina(validate(signer))]
	pub authority: &'a AccountView,

	#[pina(validate(owner = ID, not_empty))]
	pub source: &'a mut AccountView,
}
```

The generated implementation uses the same validation primitives as the direct form, so the annotations remain optional syntax sugar. Codama continues to generate clients from either style.

##### Examples

The new `examples/validation_program` project exercises numeric and length rules, custom errors, and cross-field hooks on instructions, account state, events, and `#[derive(Accounts)]` account lists. It also shows an explicit rule that combines decoded instruction data with loaded state. The existing `events_program` now provides a smaller retrofit example with numeric, exact-length, and custom event checks.

The reusable before-and-after guide and full example summary are maintained in `templates/validation.t.md` with MDT and consumed by the validation guide and the new example readme.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #320](https://github.com/pina-rs/pina/pull/320)

#### Retry Surfpool shutdown before failing a test

_Packages:_ _pina_test_

`OfflineSurfnet::stop` no longer fails when Surfpool needs longer than the five seconds `Surfnet::stop` allows for both RPC servers to acknowledge a terminate command. The benchmark workflow exceeded that window on shared runners while several Surfpool instances drained at once, which failed otherwise healthy `stop()` calls with `surfnet shutdown not confirmed within 5s` and aborted the whole instruction compute-unit job.

Stopping now retries within a 30 second budget and treats both listener ports refusing connections as confirmation that the servers are gone. The happy path is unchanged: a normal shutdown still returns after the first acknowledgement.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #368](https://github.com/pina-rs/pina/pull/368)

### Documentation

- Refresh tutorials, READMEs, API docs, and security guidance for the mutable-account parsing model.
- Document the explicit `zeroed()` then `close_with_recipient()` close flow.
- Regenerate Codama IDLs and committed Rust/JS clients for the updated writable-account inference.
- Add a PinaPod v0.2 migration guide and update the Pina mdBook, crate READMEs, examples, templates, and bundled agent skill.

#### Document the real 10 KiB realloc growth limit

_Packages:_ _pina_

Investigating #277 showed the per-instruction account growth cap has always been Solana's `MAX_PERMITTED_DATA_INCREASE` (`1_024 * 10` = 10,240 bytes); there has never been a 1 KiB cap. `AccountView::data_len()` reads the runtime-serialized length correctly, and the runtime itself rejects growth beyond 10 KiB with `InvalidRealloc`.

`MAX_PERMITTED_DATA_INCREASE`'s rustdoc now states the numeric value and its runtime enforcement, and the realloc example documents that its parity guard mirrors the runtime cap and is bounded further by the compact codec. New unit tests pin the constant to 10,240 bytes so any future change fails loudly instead of silently drifting.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #346](https://github.com/pina-rs/pina/pull/346) · _Related issues:_ [#277](https://github.com/pina-rs/pina/issues/277)

- _Packages:_ _pina_cli_, _pina_skill_ **Preserve Declarative Validation at Mutation Boundaries.** Zero fixed, instruction, event, and compact-creation storage when initialization or application validation fails. Compact builders now accept the account's generated patch type, including wrappers that implement `PinaCompactPatch`, so structural and application validation cannot be bypassed by an unrelated safe `PinaPodPatch` implementation. Callers must propagate post-patch errors so Solana rolls back rejected bytes and any associated rent movement. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #328](https://github.com/pina-rs/pina/pull/328)

#### Correct CPI and sysvar validation guidance

_Packages:_ _pina_sdk_ids_

Require validation of the exact program account passed to explicitly unverified CPI calls. Static builders and Pinocchio Token's verified `invoke_with_program` variants do not require a preceding account assertion. Accept Pinocchio's checked typed sysvar loaders without a redundant `assert_sysvar()` call.

Migration: remove assertions added only before `invoke`, `invoke_signed`, `invoke_with_program`, or `invoke_signed_with_program`. Those APIs already fix or verify their target. Keep exact-target validation before direct `invoke_with_unverified_program` and `invoke_signed_with_unverified_program` calls.

The proof must be a resolved Pina assertion against a const, immutable static, or unmodified alias of one whose failure is enforced with `?`, `unwrap()`, or `expect()` on every continuing path. Instruction inputs no longer count as trusted expected IDs. Failure-side `map_err()` and `inspect_err()` adapters are accepted before extraction, and the returned account value can be bound or chained. Discarded results, failure inspection, same-named methods, and one-branch checks no longer count. Success-side `map()`, `and_then()`, and `inspect()` adapters also do not establish proof because their callbacks can replace the validated binding before execution continues. Assignments, mutable borrows, `&mut self` method calls, and closures that may mutate a captured binding invalidate the earlier proof. Unverified CPI methods can no longer be stored as function values. Replace aliases, casts, containers, or closures with a direct method or UFCS call so the lint can see the exact target argument. A narrow lint allowance remains available for a reviewed abstraction that authenticates its target by another mechanism.

Checked `Clock`, `Rent`, `Instructions`, and `SlotHashes` account-view constructors remain accepted through ordinary Rust extraction, adapters, tuples, patterns, and control flow. Constructors that do not validate sysvar identity are now denied at their source. The affected APIs are the `Clock` and `Rent` byte constructors, `Instructions::new_unchecked`, and `SlotHashes::new` or `new_unchecked`. These constructors also cannot be stored as function values. Prefer a checked loader.

Before deliberate raw parsing, successfully call Pina's `assert_sysvar()` with the matching canonical `pina_sdk_ids::sysvar::<name>::ID` on every continuing path. A recognized canonical ID can now establish proof for a generically named binding such as `epoch_sysvar`; known names still require the matching ID. The returned account value can be bound or chained, and failure-side adapters are accepted before extraction. Place a narrow, reviewed lint allowance directly on the unchecked constructor. Discarded results, failure inspection, same-named methods or ID constants, one-branch checks, success-side callbacks, assignments, mutable borrows, `&mut self` method calls, and closures that may replace the asserted binding no longer establish proof.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #321](https://github.com/pina-rs/pina/pull/321)

- **pina_skill**: **Enforce emptiness in typed creation builders.** The four typed creation builders now reject targets whose storage holds any nonzero byte with `AccountAlreadyInitialized` before allocating. The deny-by-default `require_empty_before_init` lint is retired: remove it from `pina.toml` `[lints]` sections and drop manual pre-creation `assert_empty()` calls. Keep `assert_empty()` calls that guard raw `CreateAccount` allocations or token-account creation. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #332](https://github.com/pina-rs/pina/pull/332)

#### Add Declarative Validation

_Packages:_ _pina_skill_

Add feature-gated, allocation-free validation annotations for accounts, instructions, events, and instruction account lists. Teach Codama extraction about client-visible account constraints while preserving manual validation-chain inference, and publish the complete API through the crate, book, terminal docs, and Pina skill.

##### Before and After

Programs can keep using direct checks:

```rust
let args = TransferInstruction::try_from_bytes(data)?;
if args.amount() == 0 || args.amount() > 1_000_000 {
	return Err(TransferError::InvalidAmount.into());
}

self.authority.assert_signer()?;
self.source.assert_owner(&ID)?.assert_not_empty()?;
```

With the `validation` feature, the equivalent reusable contract can live beside the affected fields:

```rust
#[instruction(discriminator = Instruction::Transfer)]
pub struct TransferInstruction {
	#[pina(validate(
		min = 1,
		max = 1_000_000,
		error = TransferError::InvalidAmount
	))]
	pub amount: u64,
}

#[derive(Accounts)]
pub struct TransferAccounts<'a> {
	#[pina(validate(signer))]
	pub authority: &'a AccountView,

	#[pina(validate(owner = ID, not_empty))]
	pub source: &'a mut AccountView,
}
```

The generated implementation uses the same validation primitives as the direct form, so the annotations remain optional syntax sugar. Codama continues to generate clients from either style.

##### Examples

The new `examples/validation_program` project exercises numeric and length rules, custom errors, and cross-field hooks on instructions, account state, events, and `#[derive(Accounts)]` account lists. It also shows an explicit rule that combines decoded instruction data with loaded state. The existing `events_program` now provides a smaller retrofit example with numeric, exact-length, and custom event checks.

The reusable before-and-after guide and full example summary are maintained in `templates/validation.t.md` with MDT and consumed by the validation guide and the new example readme.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #320](https://github.com/pina-rs/pina/pull/320)

### Notes

#### Add local profiler baseline comparison

_Packages:_ _pina_

`pina profile compare <BASELINE>` profiles the current SBF artifact, diffs it against a saved report, and prints a delta-oriented summary that answers "what changed between these two builds?".

The baseline may be any report written by `pina profile --json --output`, or a new versioned baseline document carrying an explicit `schema_version` marker; unknown versions and non-profile documents fail with clear errors instead of being silently misread. Functions are matched by symbol name, and added, removed, changed, and unchanged functions are reported separately.

The text output prints total deltas followed by per-function deltas sorted by absolute CU change, colored red for increases and green for decreases. `--json` emits a stable, ordered comparison document with a `schema_version`, total snapshots and deltas, the applied threshold, an overall status, and the sorted function array, so identical inputs always produce identical bytes.

`--fail-cu` (default 500) and `--fail-percent` (default 10) mirror the CI compute-unit failure policy: the exit status is 2 only when the total CU regression reaches both limits, 0 otherwise, and 1 for operational errors. Local runs therefore reproduce the CI gate by default.

The performance workflow now uses this to diff every tracked example at function level. A new `scripts/profile-example-diffs.ts` step in the `program-profiles` job pairs the base and head static profiles the job already produces, runs `pina profile compare` per program, and publishes a diagnostic "Program function-level profile diffs" section in the consolidated performance report: per-program tables of added, removed, and changed functions sorted by absolute CU delta (increases flagged), plus new baselines, skipped programs, and unchanged programs on a single line. New baselines, skipped programs, and individual comparison failures are reported without failing the run; the instruction compute-unit policy gate remains the sole enforcement point.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #345](https://github.com/pina-rs/pina/pull/345) · _Closed issues:_ [#129](https://github.com/pina-rs/pina/issues/129) · _Related issues:_ [#125](https://github.com/pina-rs/pina/issues/125)

#### Generated CPI crates follow the source naming convention

_Packages:_ _pina_lints_, _pina_codama_renderer_

The CPI scaffold previously forced a kebab-cased crate name (`counter-program-cpi`) even when the source program used underscores. The scaffold now preserves the source name's own convention: snake-cased names produce `<name>_cpi` and hyphenated names produce `<name>-cpi`.

`RenderConfig` gained an optional `package_name` field so callers can pass the exact package name; when it is unset, the renderer falls back to the snake-cased IDL program name plus `_cpi`. The CLI threads the example or project package name through generation, and the checked-in CPI clients were regenerated under the new convention.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #313](https://github.com/pina-rs/pina/pull/313)

## [0.15.0](https://github.com/pina-rs/pina/releases/tag/v0.15.0) (2026-09-07)

Grouped release for `core`.

### Breaking Changes

#### migrate Pina to the safe PinaPod 0.2 account API

_Packages:_ _pina_, _pina_cli_, _pina_macros_, _pina_codama_renderer_, _pina_cpi_renderer_, _pina_codama_nodes_, _pina_codama_renderer_cpi_

Replace the ZeroPod-era account surface with PinaPod fixed and compact accounts while preserving existing on-chain bytes. Fixed accounts now support bounded strings, vectors, and options. Compact accounts support multiple tails, optional bounded values, and bounded vectors of fixed-footprint strings through checked patches and automatic resizing.

Account creation uses one-pass `invoke_with` initialization, stored-bump fixed PDAs gain `load_pda` and `load_pda_mut`, and resizable builders consistently use `rent_account` and `target_size`. Generated Rust, CPI, JavaScript, and Dart clients expose semantic string, vector, and option values at their boundaries.

The migration also strengthens validation around account borrows and trusted CPI builders, adds exact Mollusk instruction compute-unit comparisons alongside static SBF profiles, and documents the reviewed performance exceptions and complete downstream migration.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #311](https://github.com/pina-rs/pina/pull/311)

### Features

#### migrate Pina to the safe PinaPod 0.2 account API

_Packages:_ _pina_lints_

Replace the ZeroPod-era account surface with PinaPod fixed and compact accounts while preserving existing on-chain bytes. Fixed accounts now support bounded strings, vectors, and options. Compact accounts support multiple tails, optional bounded values, and bounded vectors of fixed-footprint strings through checked patches and automatic resizing.

Account creation uses one-pass `invoke_with` initialization, stored-bump fixed PDAs gain `load_pda` and `load_pda_mut`, and resizable builders consistently use `rent_account` and `target_size`. Generated Rust, CPI, JavaScript, and Dart clients expose semantic string, vector, and option values at their boundaries.

The migration also strengthens validation around account borrows and trusted CPI builders, adds exact Mollusk instruction compute-unit comparisons alongside static SBF profiles, and documents the reviewed performance exceptions and complete downstream migration.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #311](https://github.com/pina-rs/pina/pull/311)

### Documentation

#### migrate Pina to the safe PinaPod 0.2 account API

_Packages:_ _pina_skill_

Replace the ZeroPod-era account surface with PinaPod fixed and compact accounts while preserving existing on-chain bytes. Fixed accounts now support bounded strings, vectors, and options. Compact accounts support multiple tails, optional bounded values, and bounded vectors of fixed-footprint strings through checked patches and automatic resizing.

Account creation uses one-pass `invoke_with` initialization, stored-bump fixed PDAs gain `load_pda` and `load_pda_mut`, and resizable builders consistently use `rent_account` and `target_size`. Generated Rust, CPI, JavaScript, and Dart clients expose semantic string, vector, and option values at their boundaries.

The migration also strengthens validation around account borrows and trusted CPI builders, adds exact Mollusk instruction compute-unit comparisons alongside static SBF profiles, and documents the reviewed performance exceptions and complete downstream migration.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #311](https://github.com/pina-rs/pina/pull/311)

### Notes

#### migrate Pina to the safe PinaPod 0.2 account API

_Packages:_ _pina_profile_, _pina_sdk_ids_, _pina_test_, _pina_cli_npm_, _pina_cli_darwin_arm64_, _pina_cli_darwin_x64_, _pina_cli_freebsd_x64_, _pina_cli_linux_arm64_gnu_, _pina_cli_linux_arm64_musl_, _pina_cli_linux_x64_gnu_, _pina_cli_linux_x64_musl_, _pina_cli_win32_arm64_msvc_, _pina_cli_win32_x64_msvc_

Replace the ZeroPod-era account surface with PinaPod fixed and compact accounts while preserving existing on-chain bytes. Fixed accounts now support bounded strings, vectors, and options. Compact accounts support multiple tails, optional bounded values, and bounded vectors of fixed-footprint strings through checked patches and automatic resizing.

Account creation uses one-pass `invoke_with` initialization, stored-bump fixed PDAs gain `load_pda` and `load_pda_mut`, and resizable builders consistently use `rent_account` and `target_size`. Generated Rust, CPI, JavaScript, and Dart clients expose semantic string, vector, and option values at their boundaries.

The migration also strengthens validation around account borrows and trusted CPI builders, adds exact Mollusk instruction compute-unit comparisons alongside static SBF profiles, and documents the reviewed performance exceptions and complete downstream migration.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #311](https://github.com/pina-rs/pina/pull/311)

## [0.14.0](https://github.com/pina-rs/pina/releases/tag/v0.14.0) (2026-09-07)

Grouped release for `core`.

### Breaking Changes

#### Make compact resizing automatic and clarify rent semantics

_Packages:_ _pina_, _pina_macros_

Reallocation builders now use `target_size` and `rent_account` instead of `new_size` and `payer`:

```rust
ReallocAccount {
	account,
	rent_account,
	target_size,
	program_id,
}
.invoke()?;
```

Use `ResizeCompactAccount::invoke` for exact compact updates. Its callback commits the generated mutable view. Pina grows before the callback, verifies the committed size, and shrinks afterward:

```rust
let target_size = Journal::projected_bytes(entries.len(), markers.len())?;

ResizeCompactAccount {
	account,
	rent_account,
	target_size,
	program_id,
}
.invoke::<Journal, _>(|data| {
	let mut journal = Journal::try_from_bytes_mut(data)?;
	journal
		.set_entries(entries)
		.map_err(|_| ProgramError::InvalidAccountData)?;
	journal
		.set_markers(markers)
		.map_err(|_| ProgramError::InvalidAccountData)?;
	journal.commit().map_err(|_| ProgramError::InvalidAccountData)?;

	Ok(())
})?;
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #309](https://github.com/pina-rs/pina/pull/309)

### Features

#### Generate checked compact-account size helpers

_Packages:_ _pina_, _pina_macros_

Compact accounts now expose MIN_SIZE, per-tail capacity constants, count-aware projected_bytes calculations, and encoded_size on immutable and mutable views. Use account.data_len() for allocated bytes, encoded_size() for committed logical bytes, and projected_size() for staged mutable edits.

The compact account examples use these helpers for initialization, growth, shrinking, and committed-versus-staged size checks.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #304](https://github.com/pina-rs/pina/pull/304)

#### Support compact strings alongside multiple dynamic fields

_Packages:_ _pina_, _pina_cli_, _pina_macros_, _pina_codama_renderer_

Compact accounts now accept bounded `String` and `PodString` fields in the dynamic suffix. String tails may be combined with any number of `Vec` or `PodVec` tails, and each field keeps an independent active length:

```rust
#[account(discriminator = AccountType, compact)]
pub struct Journal {
	pub featured_entry: Option<u64>,
	pub title: PodString<24>,
	pub entries: Vec<u64, 8>,
	pub markers: PodVec<u8, 8, 8>,
}

let target_size = Journal::projected_bytes(
	title.len(),
	entries.len(),
	markers.len(),
)?;
```

The generated fixed header stores `Option<u64>` as `PodOption<PodU64>`, while only the active UTF-8 title bytes and active vector elements contribute to the account allocation.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #310](https://github.com/pina-rs/pina/pull/310)

### Documentation

#### Overhaul the book, readmes, and rustdoc

_Packages:_ _pina_, _pina_cli_, _pina_codama_renderer_

The published book, root readme, crate readmes, security policy, agent guidance, and rustdoc all get a verified accuracy pass: the empty Security Lints page includes the real lint catalog again, badges stop rendering mangled `pina**cli` labels, stale claims (zeropod naming, flash-loan guards, closed audit findings, closed issue backlogs, vesting token behavior, node toolchain provenance, changeset front matter) are corrected against the code, the workspace and examples inventories gain the crates and examples that shipped since they were written, the tutorials no longer show snippets that cannot compile, and internal working notes move out of the user-facing book with their statuses refreshed. The pina_codama_renderer entry API, the pina token aliases, and the pina_cli Codama generation options gain rustdoc, and generated clients no longer emit broken intra-doc links.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #307](https://github.com/pina-rs/pina/pull/307)

#### Make compact resizing automatic and clarify rent semantics

_Packages:_ _pina_skill_

Reallocation builders now use `target_size` and `rent_account` instead of `new_size` and `payer`:

```rust
ReallocAccount {
	account,
	rent_account,
	target_size,
	program_id,
}
.invoke()?;
```

Use `ResizeCompactAccount::invoke` for exact compact updates. Its callback commits the generated mutable view. Pina grows before the callback, verifies the committed size, and shrinks afterward:

```rust
let target_size = Journal::projected_bytes(entries.len(), markers.len())?;

ResizeCompactAccount {
	account,
	rent_account,
	target_size,
	program_id,
}
.invoke::<Journal, _>(|data| {
	let mut journal = Journal::try_from_bytes_mut(data)?;
	journal
		.set_entries(entries)
		.map_err(|_| ProgramError::InvalidAccountData)?;
	journal
		.set_markers(markers)
		.map_err(|_| ProgramError::InvalidAccountData)?;
	journal.commit().map_err(|_| ProgramError::InvalidAccountData)?;

	Ok(())
})?;
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #309](https://github.com/pina-rs/pina/pull/309)

### Notes

#### Overhaul the book, readmes, and rustdoc

_Packages:_ _pina_lints_, _pina_macros_, _pina_profile_, _pina_sdk_ids_, _pina_test_, _pina_skill_

The published book, root readme, crate readmes, security policy, agent guidance, and rustdoc all get a verified accuracy pass: the empty Security Lints page includes the real lint catalog again, badges stop rendering mangled `pina**cli` labels, stale claims (zeropod naming, flash-loan guards, closed audit findings, closed issue backlogs, vesting token behavior, node toolchain provenance, changeset front matter) are corrected against the code, the workspace and examples inventories gain the crates and examples that shipped since they were written, the tutorials no longer show snippets that cannot compile, and internal working notes move out of the user-facing book with their statuses refreshed. The pina_codama_renderer entry API, the pina token aliases, and the pina_cli Codama generation options gain rustdoc, and generated clients no longer emit broken intra-doc links.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #307](https://github.com/pina-rs/pina/pull/307)

## [0.13.0](https://github.com/pina-rs/pina/releases/tag/v0.13.0) (2026-09-06)

Grouped release for `core`.

### Breaking Changes

#### Add First-Class Compact Accounts

_Packages:_ _pina_

Adds checked dynamic account loaders and typed rent-adjusting builders, updates the realloc example, and covers the lifecycle in unit, SBF, generated-client, and Surfpool tests. This is a major release for `pina` so downstream programs can adopt the expanded account-layout contract explicitly.

Compact mode is disabled by default. Enable `compact` for compact schemas and loaders, and combine it with `account-resize` for the typed creation and rent-adjusting reallocation builders:

```toml
[dependencies]
pina = { version = "0.13", features = ["compact", "account-resize"] }
```

Compact mode uses a fixed header and a suffix of bounded vectors. Each vector length lives in the header and only active elements occupy account bytes:

```rust
#[account(discriminator = AccountType, compact)]
pub struct Journal {
	pub bump: u8,
	pub authority: Address,
	pub revision: u32,
	pub entries: Vec<u64, 8>,
	pub markers: Vec<u8, 16>,
}

let account_bytes = Journal::HEADER_SIZE
	+ active_entry_count * core::mem::size_of::<PodU64>()
	+ active_marker_count * core::mem::size_of::<u8>();
Journal::validate_size(account_bytes)?;
```

`PinaCompactAccount::TAIL_ELEMENT_SIZE` is replaced by `TAIL_ALIGNMENT`, the greatest common byte alignment across all dynamic element types.

Pina now uses Pinapod 0.1.0, its maintained and wire-compatible ZeroPod fork, so immutable and mutable accessors both use each compact vector's own active length.

When resizing, allocate before writing a longer tail and commit a shorter tail before refunding its excess rent:

```rust
if target_size > account.data_len() {
	ReallocCompactAccount {
		account,
		payer,
		new_size: target_size,
		program_id: &ID,
	}
	.invoke::<Journal>()?;
}

let encoded_size = {
	let mut data = account.try_borrow_mut()?;
	let mut journal = Journal::try_from_bytes_mut(&mut data)?;
	journal.set_entries(entries).map_err(|_| ProgramError::InvalidAccountData)?;
	journal.set_markers(markers).map_err(|_| ProgramError::InvalidAccountData)?;
	journal.commit().map_err(|_| ProgramError::InvalidAccountData)?
};

if encoded_size < account.data_len() {
	ReallocCompactAccount {
		account,
		payer,
		new_size: encoded_size,
		program_id: &ID,
	}
	.invoke::<Journal>()?;
}
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #298](https://github.com/pina-rs/pina/pull/298)

#### Make generated clients safe to customize and regenerate

_Packages:_ _core_

Adds explicit `auto`, `create`, `update`, and `overwrite` destination modes plus scaffold controls to project-aware CPI, Rust, TypeScript, and Dart/Flutter generation. Global `[clients]` defaults can be overridden for each target, including its output directory, while CLI flags support one-off lifecycle and source-only generation.

Update mode replaces only renderer-owned generated sources and preserves user-edited manifests and entrypoints. Overwrite mode is an explicit clean sweep with working-tree and symbolic-link safety checks. The native Rust and CPI renderers and the Codama CPI visitor expose the same controls.

This is a breaking `core` API change because the public Rust renderer and CLI option structs gain required generation-policy fields.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #300](https://github.com/pina-rs/pina/pull/300)

#### Add IDL-driven Pina CPI generation

_Packages:_ _core_

Adds a Codama Rust renderer and `@pina-rs/codama-renderer-cpi` visitor that generate standalone, `no_std` Pina CPI crates. Point the Codama pipeline or `pina cpi` at a Pina or Anchor IDL, select `cpi` in `pina.toml`, or run `pina generate --client cpi` in a Pina program. Every instruction becomes a direct call struct with typed account fields, a separately encoded instruction-data struct, and `.invoke()` and `.invoke_signed()` methods backed by Pina's validated `ProgramAccount`, `CpiHandle`, `ToCpiAccounts`, and `CpiContext` APIs.

Generated fields preserve IDL documentation and identify account privileges or instruction-argument roles. Program-ID fallback optional accounts and runtime signer choices retain their Codama semantics; omitted optional-account layouts, optional arguments, big-endian numbers, and unsupported argument or discriminator types are rejected with errors naming the exact node instead of generating instruction data that would never dispatch. Accounts the IDL derives from PDA seeds stay ordinary call fields, because the runtime resolves CPI accounts against the executing program's own account list.

New `pina init` projects select the standalone CPI client in `pina.toml` instead of creating a program-local `cpi` feature and handwritten `src/cpi.rs`. The `pina_bpf` CPI regression consumes the generated Prop AMM crate for both `.invoke()` and PDA-backed `.invoke_signed()`. A committed raw Anchor fixture is passed through the pinned converter and its generated crate is compile-checked end to end.

This is a breaking `core` API change: `Program::new` has been removed. Callers must migrate to `Program::try_new` and handle its `Result<Self, ProgramError>`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #296](https://github.com/pina-rs/pina/pull/296)

### Features

#### Add Bit-Precise Kani Verification

_Packages:_ _pina_

Adds a pure account-reallocation plan API and proves discriminator parsing, zero-copy validation, lamport conservation, rent adjustment, CPI metadata, compact schema sizing, aligned initialization, shrink-prefix validation, and bounded multi-tail layout invariants with Kani. Fast and compact proof suites run independently in CI and through dedicated devenv tasks.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #301](https://github.com/pina-rs/pina/pull/301) · _Related issues:_ [#298](https://github.com/pina-rs/pina/issues/298)

#### Add First-Class Compact Accounts

_Packages:_ _pina_cli_, _pina_macros_, _pina_codama_renderer_

Adds checked dynamic account loaders and typed rent-adjusting builders, updates the realloc example, and covers the lifecycle in unit, SBF, generated-client, and Surfpool tests. This is a major release for `pina` so downstream programs can adopt the expanded account-layout contract explicitly.

Compact mode is disabled by default. Enable `compact` for compact schemas and loaders, and combine it with `account-resize` for the typed creation and rent-adjusting reallocation builders:

```toml
[dependencies]
pina = { version = "0.13", features = ["compact", "account-resize"] }
```

Compact mode uses a fixed header and a suffix of bounded vectors. Each vector length lives in the header and only active elements occupy account bytes:

```rust
#[account(discriminator = AccountType, compact)]
pub struct Journal {
	pub bump: u8,
	pub authority: Address,
	pub revision: u32,
	pub entries: Vec<u64, 8>,
	pub markers: Vec<u8, 16>,
}

let account_bytes = Journal::HEADER_SIZE
	+ active_entry_count * core::mem::size_of::<PodU64>()
	+ active_marker_count * core::mem::size_of::<u8>();
Journal::validate_size(account_bytes)?;
```

`PinaCompactAccount::TAIL_ELEMENT_SIZE` is replaced by `TAIL_ALIGNMENT`, the greatest common byte alignment across all dynamic element types.

Pina now uses Pinapod 0.1.0, its maintained and wire-compatible ZeroPod fork, so immutable and mutable accessors both use each compact vector's own active length.

When resizing, allocate before writing a longer tail and commit a shorter tail before refunding its excess rent:

```rust
if target_size > account.data_len() {
	ReallocCompactAccount {
		account,
		payer,
		new_size: target_size,
		program_id: &ID,
	}
	.invoke::<Journal>()?;
}

let encoded_size = {
	let mut data = account.try_borrow_mut()?;
	let mut journal = Journal::try_from_bytes_mut(&mut data)?;
	journal.set_entries(entries).map_err(|_| ProgramError::InvalidAccountData)?;
	journal.set_markers(markers).map_err(|_| ProgramError::InvalidAccountData)?;
	journal.commit().map_err(|_| ProgramError::InvalidAccountData)?
};

if encoded_size < account.data_len() {
	ReallocCompactAccount {
		account,
		payer,
		new_size: encoded_size,
		program_id: &ID,
	}
	.invoke::<Journal>()?;
}
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #298](https://github.com/pina-rs/pina/pull/298)

### Fixes

#### Use released Dart offset codecs

_Packages:_ _pina_cli_

Upgrade the pinned Dart renderer to 0.5.5, which contains the upstream pre/post-offset collection-length fix. Remove the local renderer patch and renderer-specific dependency overrides so generated clients use the published package directly.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #302](https://github.com/pina-rs/pina/pull/302)

#### Prefix seed constants with SEED_

_Packages:_ _pina_lints_

Every example seed constant now leads with SEED_: PROFILE_SEED becomes SEED_PROFILE, STATE_SEED_PREFIX becomes SEED_STATE_PREFIX, and the same rule covers all remaining program, security-example, and surfpool-test seed constants. The illustrative COUNTER_SEED, CONFIG_SEED, STATE_SEED, MY_SEED, and VAULT_SEED constants used across crates documentation, doc comments, templates, test fixtures, and the pina_root macro contract tests rename to the SEED_ prefix form for consistency. The require_explicit_discriminators_and_seed_namespaces lint now also recognizes SEED_-prefixed seed constants so assertions using the preferred naming stay clean; names only reorder and seed bytes, PDA addresses, and program behavior are unchanged.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #295](https://github.com/pina-rs/pina/pull/295)

### Notes

#### Prefix seed constants with SEED_

_Packages:_ _pina_, _pina_cli_, _pina_macros_

Every example seed constant now leads with SEED_: PROFILE_SEED becomes SEED_PROFILE, STATE_SEED_PREFIX becomes SEED_STATE_PREFIX, and the same rule covers all remaining program, security-example, and surfpool-test seed constants. The illustrative COUNTER_SEED, CONFIG_SEED, STATE_SEED, MY_SEED, and VAULT_SEED constants used across crates documentation, doc comments, templates, test fixtures, and the pina_root macro contract tests rename to the SEED_ prefix form for consistency. The require_explicit_discriminators_and_seed_namespaces lint now also recognizes SEED_-prefixed seed constants so assertions using the preferred naming stay clean; names only reorder and seed bytes, PDA addresses, and program behavior are unchanged.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #295](https://github.com/pina-rs/pina/pull/295)

#### Rename every example manifest to pina.toml

_Packages:_ _pina_, _pina_cli_

The lowercase `pina.toml` name is the canonical project configuration file, and the examples were the last remaining place still carrying the legacy uppercase `Pina.toml` spelling. Every example manifest is renamed with git so history follows the file, and the pina_cli example-discovery test message says pina.toml. Project discovery already prefers `pina.toml`, so nothing else changes; the legacy `Pina.toml` spelling remains discovered with a deprecation warning for existing projects.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #299](https://github.com/pina-rs/pina/pull/299)

## [0.12.2](https://github.com/pina-rs/pina/releases/tag/v0.12.2) (2026-09-01)

Grouped release for `core`.

### Fixes

#### Drop pina_macros' dead dev-dependencies

_Packages:_ _pina_macros_

The pina_root migration moved every pina_macros test out of the crate but left four dev-dependencies behind: `insta`, `pina`, `prettyplease`, and `trybuild`. The remaining `pina` requirement deadlocked crates.io publication: monochange publishes `pina_macros` before `pina`, while `cargo publish --locked` must resolve the rewritten dev-dependency `pina ^0.12.1`, which does not exist until `pina` publishes later in the same run. The one remaining unit test only references `pina::AccountView` inside `syn::parse_quote!` token streams and never links against the crate, so the whole section goes away.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #292](https://github.com/pina-rs/pina/pull/292) · _Related issues:_ [#284](https://github.com/pina-rs/pina/issues/284), [#288](https://github.com/pina-rs/pina/issues/288), [#290](https://github.com/pina-rs/pina/issues/290), [#291](https://github.com/pina-rs/pina/issues/291)

## [0.12.1](https://github.com/pina-rs/pina/releases/tag/v0.12.1) (2026-09-01)

Grouped release for `core`.

### Features

#### Rejoin pina_test with train-anchored ranges

_Packages:_ _pina_test_

Drop every exact (`=`) version requirement declared by this repository. `pina_test` rejoins the main workspace together with the 21 `examples/*/tests/surfpool` packages, and its dependency set becomes tilde train-anchors on the Agave 4.1 stack that Surfpool 1.5 ships on. Tildes are required because `pina init` generates downstream Surfpool test packages without a lockfile, and Agave keeps republishing interface crates onto newer serialization stacks mid-train — an unanchored resolve mixes `wincode` 0.5 and 0.6 into a graph that cannot compile. The workspace aligns its host test stack by moving `mollusk-svm` from 0.15 (Agave 4.2) to 0.14 (Agave 4.1), and `pina_test` now re-exports `Rent` so generated tests do not declare `solana-rent` themselves.

Also: the standalone pina_test publish step is gone from `publish.yml` (monochange publishes it like every other crate, with a longer publish dry-run timeout), cargo-deny gains the Surfpool stack's licenses, `program_under_test` path dependencies gain explicit versions, the Surfpool advisory exceptions move into the workspace audit, and `semver-checks` skips `pina_test` until its rebalanced release becomes the published baseline.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #289](https://github.com/pina-rs/pina/pull/289)

### Notes

#### Establish pina_root internal test crate

_Packages:_ _pina_, _pina_cli_, _pina_lints_, _pina_macros_, _pina_codama_renderer_, _pina_profile_, _pina_sdk_ids_, _pina_test_, _pina_codama_nodes_, _pina_cli_npm_, _pina_cli_darwin_arm64_, _pina_cli_darwin_x64_, _pina_cli_freebsd_x64_, _pina_cli_linux_arm64_gnu_, _pina_cli_linux_arm64_musl_, _pina_cli_linux_x64_gnu_, _pina_cli_linux_x64_musl_, _pina_cli_win32_arm64_msvc_, _pina_cli_win32_x64_msvc_, _pina_skill_

The workspace root becomes an internal, never-published `pina_root` crate hosting cross-crate tests through the public macro API. All 47 `pina_macros` tests migrate from internal `expand()` calls to behavioral tests through public macro invocations. The `pina_macros` dev-dependency on `pina` is removed, dissolving the publish-order cycle. The workspace range hack is deleted.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #288](https://github.com/pina-rs/pina/pull/288)

## [0.12.0](https://github.com/pina-rs/pina/releases/tag/v0.12.0) (2026-08-31)

Grouped release for `core`.

### Breaking Changes

#### Ship the pina_lints crate and drop the Dylint pipeline

_Packages:_ _pina_cli_

Introduce the `pina_lints` crate: every Pina security, performance, and IDL lint now lives in one self-contained, importable crate that mirrors the Dylint authoring API (`declare_late_lint!`, `declare_pre_expansion_lint!`) and registers through a single `register_all_lints` entry point. The crate builds as a library and a Dylint-compatible cdylib, and it ships the `pina_lint_driver` binary that statically links the whole catalog.

`pina lint` now runs `cargo check` (or `cargo fix` with `--fix`) with the bundled driver as `RUSTC_WRAPPER`. This is a breaking change for `pina_cli` library consumers: `LintError::Bundle` is gone (the download pipeline it represented is removed), `Project` exposes a new `lint_levels` field, and the lint catalog file `lints.json` moved to a simplified schema. The driver is installed below Cargo home from the `pina_lints` release matching the CLI version on first use; no precompiled Dylint tools or lint bundles are downloaded. Lint levels are configurable through the new `[lints]` table of `pina.toml` (lint name = `allow`, `warn`, or `deny`), and unknown names are rejected with the full catalog list.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #270](https://github.com/pina-rs/pina/pull/270)

### Features

#### Exercise every example on real runtimes

_Packages:_ _pina_cli_, _pina_test_

Replace the deploy-only filler suites with behavior tests that run each compiled SBF artifact through an isolated Surfpool instance: on-chain state transitions, runtime error codes, signature and ownership guards, PDA math, SPL token provisioning, and an escrow Make/Take round trip. The support surface moves into the `pina_test` crate, and generated test manifests inherit the pinned Surfpool compatibility graph from it instead of pinning Mollusk in every program manifest.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #269](https://github.com/pina-rs/pina/pull/269)

#### Prefer the lowercase `pina.toml` config file

_Packages:_ _pina_cli_

The canonical project configuration file name is now `pina.toml`. `pina init` writes `pina.toml`, and project discovery prefers it. The legacy uppercase `Pina.toml` spelling is still discovered, but selecting it prints a deprecation warning asking for the rename, and `pina.toml` always wins within the same directory.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #270](https://github.com/pina-rs/pina/pull/270)

#### Ship the pina_lints crate and drop the Dylint pipeline

_Packages:_ _pina_lints_

Introduce the `pina_lints` crate: every Pina security, performance, and IDL lint now lives in one self-contained, importable crate that mirrors the Dylint authoring API (`declare_late_lint!`, `declare_pre_expansion_lint!`) and registers through a single `register_all_lints` entry point. The crate builds as a library and a Dylint-compatible cdylib, and it ships the `pina_lint_driver` binary that statically links the whole catalog.

`pina lint` now runs `cargo check` (or `cargo fix` with `--fix`) with the bundled driver as `RUSTC_WRAPPER`. This is a breaking change for `pina_cli` library consumers: `LintError::Bundle` is gone (the download pipeline it represented is removed), `Project` exposes a new `lint_levels` field, and the lint catalog file `lints.json` moved to a simplified schema. The driver is installed below Cargo home from the `pina_lints` release matching the CLI version on first use; no precompiled Dylint tools or lint bundles are downloaded. Lint levels are configurable through the new `[lints]` table of `pina.toml` (lint name = `allow`, `warn`, or `deny`), and unknown names are rejected with the full catalog list.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #270](https://github.com/pina-rs/pina/pull/270)

### Documentation

#### Improve readme quality with managed badge rows

_Packages:_ _pina_, _pina_cli_, _pina_lints_, _pina_macros_, _pina_codama_renderer_, _pina_profile_, _pina_sdk_ids_, _pina_test_, _pina_codama_nodes_, _pina_cli_npm_, _pina_skill_

Replace the per-crate inline reference-link badges with an mdt-managed `crateReadmeBadgeRow` template and a new `npmReadmeBadgeRow` for the npm packages, so badges stay synchronized from `templates/readme-badges.t.md`. Each readme now carries concrete usage examples: a full counter program flow for `pina`, typed ID checks for `pina_sdk_ids`, a complete `ProgramTest` fixture for `pina_test`, CLI loops for `@pina-rs/cli`, and fresh usage claims in `pina_codama_renderer` (now published).

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #283](https://github.com/pina-rs/pina/pull/283)

#### Configure codecov from the repository root

_Packages:_ _pina_skill_

The new root-level `codecov.yml` scopes coverage accounting to the unit-testable crates. It is a repository configuration file, so every package is affected without requiring a version bump. The agent-skill testing and project-setup references gain the Surfpool runtime limitations and the delegated SBF build toolchain.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #269](https://github.com/pina-rs/pina/pull/269)

#### Document the bundled lint driver in the agent skill

_Packages:_ _pina_skill_

Update the skill references to describe the `pina_lint_driver` flow (`pina lint` installs the driver under Cargo home on first use) instead of pinned Dylint tooling, and use the lowercase `pina.toml` spelling.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #270](https://github.com/pina-rs/pina/pull/270)

#### Refresh the lint skill reference for the driver

_Packages:_ _pina_skill_

Update the agent-skill CLI reference to describe the bundled `pina_lint_driver` flow (the driver statically links the whole lint catalog; additional project-defined lint libraries are never loaded), replacing the stale guidance about project Dylint metadata and direct `cargo dylint` usage.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #273](https://github.com/pina-rs/pina/pull/273) · _Related issues:_ [#270](https://github.com/pina-rs/pina/issues/270)

### Notes

#### Configure codecov from the repository root

_Packages:_ _pina_, _pina_lints_, _pina_macros_, _pina_codama_renderer_, _pina_profile_, _pina_sdk_ids_, _pina_codama_nodes_, _pina_cli_npm_, _pina_cli_darwin_arm64_, _pina_cli_darwin_x64_, _pina_cli_freebsd_x64_, _pina_cli_linux_arm64_gnu_, _pina_cli_linux_arm64_musl_, _pina_cli_linux_x64_gnu_, _pina_cli_linux_x64_musl_, _pina_cli_win32_arm64_msvc_, _pina_cli_win32_x64_msvc_

The new root-level `codecov.yml` scopes coverage accounting to the unit-testable crates. It is a repository configuration file, so every package is affected without requiring a version bump. The agent-skill testing and project-setup references gain the Surfpool runtime limitations and the delegated SBF build toolchain.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #269](https://github.com/pina-rs/pina/pull/269)

#### Gate zizmor workflow auditing into the security check

_Packages:_ _pina_, _pina_lints_, _pina_macros_, _pina_codama_renderer_, _pina_profile_, _pina_sdk_ids_, _pina_codama_nodes_, _pina_cli_npm_, _pina_cli_darwin_arm64_, _pina_cli_darwin_x64_, _pina_cli_freebsd_x64_, _pina_cli_linux_arm64_gnu_, _pina_cli_linux_arm64_musl_, _pina_cli_linux_x64_gnu_, _pina_cli_linux_x64_musl_, _pina_cli_win32_arm64_msvc_, _pina_cli_win32_x64_msvc_, _pina_skill_

Zizmor now audits every workflow and composite action as part of `verify:security`, with a zero-findings policy recorded in `.github/zizmor.yml`. Checkouts persist credentials only where authentication is required, the compute-unit report status is passed through `env:` instead of template expansion, and Dependabot updates gain a seven-day cooldown. The `taiki-e/install-action` pin is refreshed to its latest release hash.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #280](https://github.com/pina-rs/pina/pull/280)

## [0.11.1](https://github.com/pina-rs/pina/releases/tag/v0.11.1) (2026-08-29)

Grouped release for `core`.

### Fixes

#### Recover Native Lint Bundle Publication

_Packages:_ _pina_cli_

Select lint libraries by the active Rust compiler host, omit impossible musl `cdylib` builds, and keep Windows archive paths local so automated releases can publish every supported lint bundle.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #262](https://github.com/pina-rs/pina/pull/262)

## [0.11.0](https://github.com/pina-rs/pina/releases/tag/v0.11.0) (2026-08-29)

Grouped release for `core`.

### Breaking Changes

#### Adopt struct-based CPI instruction builders

_Packages:_ _pina_, _pina_cli_, _pina_skill_

Replace Pina's account-management free functions with documented instruction builders. This is a breaking API change: callers now construct the operation, then choose `.invoke()` or `.invoke_signed(signers)` at the call site.

The new API mirrors Pinocchio's CPI builders, keeps every input visible, and allows programs to forward additional PDA signers without needing a second set of helper functions. Account builders that derive a target PDA automatically append that PDA's signer to any additional signers supplied by the caller.

##### Migration map

| Before                                       | After                                                |
| -------------------------------------------- | ---------------------------------------------------- |
| `create_account(...)`                        | `CreateAccount { ... }.invoke()`                     |
| `create_program_account::<T>(...)`           | `CreateProgramAccount { ... }.invoke::<T>()`         |
| `create_program_account_with_bump::<T>(...)` | `CreateProgramAccountWithBump { ... }.invoke::<T>()` |
| `allocate_account(...)`                      | `AllocateAccount { ... }.invoke()`                   |
| `allocate_account_with_bump(...)`            | `AllocateAccountWithBump { ... }.invoke()`           |
| `realloc_account(...)`                       | `ReallocAccount { ... }.invoke()`                    |
| `realloc_account_zero(...)`                  | `ReallocAccountZeroed { ... }.invoke()`              |
| `close_account(...)`                         | `CloseAccount { ... }.invoke()`                      |
| `close_account_zeroed(...)`                  | `CloseAccountZeroed { ... }.invoke()`                |

The raw `space` field on create and allocate builders is now `u64`, matching the System Program ABI. `new_size` on reallocation builders remains `usize`, matching `AccountView::resize`.

##### Create a regular account

Before:

```rust
create_account(payer, new_account, 128, &program_id)?;
```

After:

```rust
CreateAccount {
	from: payer,
	to: new_account,
	space: 128,
	owner: &program_id,
}
.invoke()?;
```

Use `.invoke_signed(signers)` instead when another CPI account, such as the funding account, must sign through program-derived seeds. Minimum rent is still read and calculated internally.

##### Create a typed canonical PDA

The account type parameter moves from the free function to the invocation method. Canonical derivation still validates the target account and returns its address and bump.

Before:

```rust
let seeds: &[&[u8]] = &[b"escrow", authority.address().as_ref()];
let (address, bump) = create_program_account::<EscrowState>(
	escrow_account,
	payer,
	&program_id,
	seeds,
)?;
```

After:

```rust
let seeds: &[&[u8]] = &[b"escrow", authority.address().as_ref()];
let (address, bump) = CreateProgramAccount {
	account: escrow_account,
	payer,
	owner: &program_id,
	seeds,
}
.invoke::<EscrowState>()?;
```

For a caller-provided bump, migrate to `CreateProgramAccountWithBump`:

```rust
CreateProgramAccountWithBump {
	account: escrow_account,
	payer,
	owner: &program_id,
	seeds,
	bump,
}
.invoke::<EscrowState>()?;
```

Both typed builders allocate exactly `T::SIZE` bytes and initialize `T`'s discriminator after successful allocation. The explicit-bump variant verifies that the supplied seeds and bump derive the target account before moving lamports.

##### Allocate an untyped PDA

Before:

```rust
let (address, bump) = allocate_account(vault, payer, 64, &program_id, seeds)?;
```

After:

```rust
let (address, bump) = AllocateAccount {
	account: vault,
	payer,
	space: 64,
	owner: &program_id,
	seeds,
}
.invoke()?;
```

Use `AllocateAccountWithBump { ..., bump }` when the bump is already available and must be checked. Allocation preserves the existing behavior for prefunded addresses: it tops up rent when needed, allocates the requested bytes, and assigns the owner. Callers remain responsible for initializing untyped data.

##### Reallocate an account

Before:

```rust
realloc_account(account, new_size, payer, &program_id)?;
realloc_account_zero(account, new_size, payer, &program_id)?;
```

After:

```rust
ReallocAccount {
	account,
	payer,
	new_size,
	program_id: &program_id,
}
.invoke()?;

ReallocAccountZeroed {
	account,
	payer,
	new_size,
	program_id: &program_id,
}
.invoke()?;
```

Both variants continue to validate writability and ownership, balance rent when growing or shrinking, enforce the runtime's single-instruction growth limit, and rely on the runtime to zero newly allocated bytes. Use `.invoke_signed(signers)` when a growth transfer requires PDA signer seeds.

##### Close an account

Before:

```rust
close_account(account, recipient)?;
close_account_zeroed(account, recipient)?;
```

After:

```rust
CloseAccount { account, recipient }.invoke()?;
CloseAccountZeroed { account, recipient }.invoke()?;
```

Close builders expose only `.invoke()`: closing is a direct, checked mutation of the supplied program account rather than a CPI, so signer seeds would have no effect. Prefer `CloseAccountZeroed` when stale account bytes are relevant to the program's threat model.

##### Generated CPI modules

Generated instruction account structs now expose documented public fields and are invoked directly. Free convenience constructors are no longer generated.

Before:

```rust
update(accounts, new_price).invoke_signed(&program, signers)?;
```

After:

```rust
instructions::Update {
	accounts,
	new_price,
}
.invoke_signed(&program, signers)?;
```

This applies to newly generated projects as well as the examples shipped in the workspace.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #244](https://github.com/pina-rs/pina/pull/244)

#### Align CPI invocation methods and checks

_Packages:_ _pina_, _pina_cli_

Split CpiContext execution into invoke(data) and invoke_signed(data, signers), update generated CPI templates, and extend the arbitrary-CPI lint to cover invoke_with_program and invoke_signed_with_program without accepting unrelated program validation.

This is a breaking change for code that uses `CpiContext` directly:

```rust
// Before: every invocation accepted a signer slice.
context.invoke(data, signers)?;

// After: transaction-level signatures need no signer argument.
context.invoke(data)?;

// PDA-authorized calls use the explicitly signed method.
context.invoke_signed(data, signers)?;
```

Generated CPI modules created by `pina init` now use the signed method internally. The security lint also recognizes the dual-program token helpers, requiring the exact program argument passed to `invoke_with_program` or `invoke_signed_with_program` to have a preceding address validation rather than accepting a check on an unrelated program account. Validation is tracked by HIR identity across every control-flow path and invalidated by reassignment, so shadowed bindings and non-dominating checks cannot authorize a CPI.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #247](https://github.com/pina-rs/pina/pull/247) · _Related issues:_ [#244](https://github.com/pina-rs/pina/issues/244)

#### Reject duplicate mutable remaining accounts by default

_Packages:_ _pina_, _pina_macros_

Make mutable `#[pina(remaining)]` fields reject duplicate account addresses without requiring an additional attribute. Programs that intentionally accept aliases can restore the previous behavior with `#[pina(remaining, distinct = false)]` and a field doc comment explaining the invariant that makes duplicate writable accounts safe.

The new `require_reason_for_duplicate_remaining_accounts` Dylint rule enforces that documentation requirement.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #248](https://github.com/pina-rs/pina/pull/248)

### Features

#### Add the security lint suite

_Packages:_ _pina_

Add seven program-security lints covering canonical PDA bumps, account-data borrows across CPIs, token-program consistency, explicit Token-2022 extension policies, post-CPI custody balance reloads, checked asset arithmetic, and bounded remaining-account iteration.

Token mint and account views now also expose no-allocation helpers for rejecting all Token-2022 extensions or allowing an explicit extension set. Every security lint is documented with its threat model, compliant usage, scope, and known limitations, and the workspace examples pass the complete lint suite.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #251](https://github.com/pina-rs/pina/pull/251)

#### Download precompiled security lints

_Packages:_ _pina_cli_

`pina lint` now downloads verified, precompiled `cargo-dylint`, `dylint-link`, and native Pina lint libraries instead of installing those components from source. Automated releases reuse a version-keyed Dylint tool release or build, attest, and publish its complete host matrix without a follow-up commit pin.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #258](https://github.com/pina-rs/pina/pull/258)

#### Add a project-aware security lint workflow

_Packages:_ _pina_cli_

Add `pina lint` and `pina lint --fix` for running Pina's official security lints against the discovered program. The command prepares pinned, project-local Dylint tools and selects lint libraries from the Pina release matching the installed CLI.

The repository's Dylint runner, linker, lint authoring API, and lint test harness are upgraded together to Dylint 6.0.4.

The seed-namespace lint now distinguishes generated associated `seeds` builders from unrelated local bindings, closing a false-negative path while preserving the ergonomic generated-builder exemption.

New `pina init` projects now register the same immutable-revision lint set and Dylint binary versions in Cargo workspace metadata. Generated next steps, project documentation, and the Pina agent skill include the security lint workflow.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #250](https://github.com/pina-rs/pina/pull/250)

### Fixes

#### Reduce false positives in security lints

_Packages:_ _pina_

Make the security lint suite recognize semantically equivalent safe patterns: resolved account-borrow and CPI methods, dominating constant bounds, identifier-based asset arithmetic, immutable token-program aliases, direct token CPI builders, and canonical legacy Token Program exemptions. Opaque wrappers remain conservative, while the expanded UI fixtures document each accepted and rejected pattern.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #253](https://github.com/pina-rs/pina/pull/253)

#### Update crypto dependencies.

_Packages:_ _pina_cli_

- `base64` 0.22 → 0.23 (SIMD engine additions; measured binary-size-neutral, the CLI uses the scalar engine so SIMD paths are dead-stripped).
- `ed25519-dalek` 2.2 → 3.0 (curve25519-dalek 5, MSRV 1.85; required no code changes).
- `sha2` 0.10 → 0.11 (digest 0.11, `std` feature replaced by `alloc`); digest arrays no longer implement `LowerHex`, so the eleven hash-formatting sites in `pina_cli` (library and tests) now map bytes explicitly with identical output.

CLI release binary measured −592 B (−0.007%, noise); SBF program artifact byte-identical — `sha2 0.10.9` stays pinned in the program graph by `solana-address 2.6.1` and is unaffected by this change.

This repeats the revert of #255 with the test-target compilation fixed, so all CLI portability checks pass.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #255](https://github.com/pina-rs/pina/pull/255) · _Related issues:_ [#167](https://github.com/pina-rs/pina/issues/167)

#### Fix Windows Dylint Tool Archives

_Packages:_ _pina_cli_

Treat absolute Windows output paths as local files when packaging precompiled Dylint tools.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #260](https://github.com/pina-rs/pina/pull/260)

#### Pin security lints to a durable main revision

_Packages:_ _pina_cli_

Use the immutable squash commit containing the reviewed Dylint 6 lint suite so generated projects and `pina lint` fetch a revision that remains reachable from `main`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #254](https://github.com/pina-rs/pina/pull/254) · _Related issues:_ [#250](https://github.com/pina-rs/pina/issues/250)

#### Add a project-aware security lint workflow

_Packages:_ _pina_skill_

Add `pina lint` and `pina lint --fix` for running Pina's official security lints against the discovered program. The command prepares pinned, project-local Dylint tools and selects lint libraries from the Pina release matching the installed CLI.

The repository's Dylint runner, linker, lint authoring API, and lint test harness are upgraded together to Dylint 6.0.4.

The seed-namespace lint now distinguishes generated associated `seeds` builders from unrelated local bindings, closing a false-negative path while preserving the ergonomic generated-builder exemption.

New `pina init` projects now register the same immutable-revision lint set and Dylint binary versions in Cargo workspace metadata. Generated next steps, project documentation, and the Pina agent skill include the security lint workflow.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #250](https://github.com/pina-rs/pina/pull/250)

### Notes

#### Move `pina_cli` dependency declarations to workspace level.

_Packages:_ _pina_cli_

- Move `comfy-table`, `owo-colors`, `rayon`, and `termimad` from direct `pina_cli` dependencies into `[workspace.dependencies]`.
- Normalize the `base64`, `bs58`, and `url` workspace entries to `default-features = false` with caret version requirements.
- `pina_cli` now opts into `default-features = true` explicitly per dependency, so resolved features are unchanged.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #252](https://github.com/pina-rs/pina/pull/252) · _Related issues:_ [#167](https://github.com/pina-rs/pina/issues/167)

#### Restart the Unpublished v0.11.0 Release

_Packages:_ _pina_test_, _pina_codama_nodes_, _pina_cli_npm_, _pina_cli_darwin_arm64_, _pina_cli_darwin_x64_, _pina_cli_freebsd_x64_, _pina_cli_linux_arm64_gnu_, _pina_cli_linux_arm64_musl_, _pina_cli_linux_x64_gnu_, _pina_cli_linux_x64_musl_, _pina_cli_win32_arm64_msvc_, _pina_cli_win32_x64_msvc_

Restore the pending release state after the first v0.11.0 publish attempt stopped before any registry package was published.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #260](https://github.com/pina-rs/pina/pull/260)

## [0.10.0](https://github.com/pina-rs/pina/releases/tag/v0.10.0) (2026-08-28)

Grouped release for `core`.

### Breaking Changes

#### Enforce CPI signer and PDA target invariants

_Packages:_ _pina_

Make CPI signer metadata describe the called instruction instead of inheriting outer-instruction privileges. Generated-style builders can now request signer accounts explicitly, so both transaction signatures and `invoke_signed` PDA seeds satisfy the same typed CPI API without forwarding unrelated signatures.

Require `CpiContext` to receive a validated `Program<T>` and reject PDA account creation when the supplied account address does not match the requested seeds, bump, and owner. This prevents independently signing accounts from bypassing PDA derivation checks on both zero-balance and pre-funded allocation paths.

When migrating, replace the raw program address passed to `CpiContext::new` with `Program::<YourProgram>::new(program_account)?`, and add the target program marker as the context's program type parameter. This deliberately breaks the previous constructor so program-ID validation cannot be bypassed accidentally.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #219](https://github.com/pina-rs/pina/pull/219)

#### Add optional accounts with a fixed program-address filler

_Packages:_ _pina_, _pina_cli_, _pina_macros_

`#[derive(Accounts)]` now supports `Option<&'a AccountView>` and `Option<&'a mut AccountView>` fields. Account counts stay fixed: generated Codama clients fill an omitted optional slot with a readonly meta pointing at the executing program's address, and on-chain parsing maps any slot holding the program address back to `None`.

Breaking: `TryFromAccountInfos::try_from_account_infos` and the derived `TryFrom<(&Address, &mut [AccountView])>` now take the executing program id so optional slots can detect the filler sentinel. Entrypoint dispatch changes from `Accounts::try_from(accounts)?` to `Accounts::try_from((program_id, accounts))?`. The IDL pipeline emits `isOptional: true` plus the `programId` optional-account strategy for optional slots, and validation-chain analysis now attributes assertions written against `if let Some(alias)` bindings back to their originating fields.

Optional account parsing rejects non-`AccountView` references, keeps validation aliases within their Rust lexical scopes, and never assigns a default that would turn omission into presence. Generated JavaScript parsers compare filler slots against the instruction's effective program address, including custom deployment overrides. The example validates authority-bound PDAs and runs its Mollusk, LiteSVM, and Surfpool coverage against a required SBF artifact.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #226](https://github.com/pina-rs/pina/pull/226)

### Features

#### Improve PDA signer and CPI builder ergonomics

_Packages:_ _pina_, _pina_cli_, _pina_macros_

Adds a stack-backed `PdaSigner` helper, generated `#[pda]` seed conversions for Pinocchio CPI signing, and a validated `Program<T>` wrapper for generated CPI builders. The Prop AMM generated-style CPI prototype now exposes Pinocchio-style builders with `.invoke()` and `.invoke_signed()` methods behind an opt-in `cpi` feature.

Generated `pina init` programs now declare `default = []`, `bpf-entrypoint = []`, and `cpi = []`, and include a starter `src/cpi.rs` module that is only compiled when consumers explicitly enable `features = ["cpi"]`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #216](https://github.com/pina-rs/pina/pull/216)

#### Add strict mutable trailing accounts

_Packages:_ _pina_, _pina_macros_

Add opt-in `#[pina(remaining, distinct)]` parsing for programs whose mutable trailing accounts must have unique addresses. Existing `#[pina(remaining)]` pass-through behavior remains unchanged for instructions that intentionally accept aliases.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #220](https://github.com/pina-rs/pina/pull/220)

#### Add deterministic builds to `pina build`

_Packages:_ _pina_cli_, _pina_skill_

Add `pina build --verify` as an explicit Solana Verify 0.5.1 backend. The workflow stages only clean, Git-tracked inputs, preserves the canonical deployment output, and records a content-addressed artifact with Pina-computed build inputs and executable hash. Document installation, Docker and workspace prerequisites, security boundaries, automation output, and on-chain verification limits.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #233](https://github.com/pina-rs/pina/pull/233)

#### Publish canonical program IDLs

_Packages:_ _pina_cli_, _pina_skill_

Extend `pina idl` with explicit generation, canonical Program Metadata fetch, semantic diff, direct publication, and an option to export all planner transactions for multisig or DAO signing. The official transaction planner is version-pinned, network targets are explicit, IDLs and keypairs are validated before use, and the mdBook documents authority, rent, buffers, RPC safety, automation, and failure recovery.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #234](https://github.com/pina-rs/pina/pull/234)

#### Add safe, inspectable program deployment

_Packages:_ _pina_cli_, _pina_skill_

`pina deploy` now resolves conventional Cargo deployment artifacts, verifies the declared program address against its keypair, and delegates deployment to the Agave Solana CLI only after showing the exact operation. Every invocation requires an explicit cluster or RPC URL, every remote write requires interactive confirmation or `--yes`, and named mainnet or an identity-unknown custom remote requires a second explicit acknowledgement.

Agents and CI can use `--dry-run --json` to inspect the canonical artifact, program ID, program keypair, upgrade authority, fee payer, operator-supplied endpoint, acknowledgement policy, and structured command plan without building, contacting a cluster, or invoking the Solana CLI. Custom URL user information, queries, and fragments fail closed. Accepted hosts and paths remain visible in plans and process listings, so operators must never place secrets anywhere in a custom URL and should prefer named clusters. Bounded, owner-private keypair reads and streamed artifact fingerprints let Pina reject unsafe files and changes detected during final pre-execution validation. The fully parameterized Solana child receives closed standard input because Pina owns operator confirmation.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #236](https://github.com/pina-rs/pina/pull/236)

#### Add project-aware CLI diagnostics and identity tooling

_Packages:_ _pina_cli_, _pina_skill_

Pina can now inspect, generate, and safely synchronize program identities with `pina keys`; diagnose project paths and Rust, Solana, Surfpool, and client tools through human or versioned JSON reports with `pina doctor`; and generate completion scripts for five shells with `pina completions`.

`pina profile` keeps accepting an explicit SBF binary while also discovering the current program's canonical Cargo deploy artifact when the path is omitted. Atomic output rejects lexical aliases, hardlinks, symlinks, and reparse-point paths that could overwrite the input program. Keypair inputs are bounded regular files and validate the full Ed25519 secret/public relationship without printing secret bytes. Generated keypair and source destinations reject linked path ancestors, preserve concurrent editor/keypair replacements, roll back failed multi-file updates only when the generated identity still owns the path, and require `keys new --force` before replacing an existing identity. Platforms that cannot atomically guarantee private keypair permissions fail before creating secret material. Doctor probes close stdin, bound output, escape diagnostics, and time out with child cleanup for deterministic agent use.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #237](https://github.com/pina-rs/pina/pull/237)

#### Add a project-aware daily CLI workflow

_Packages:_ _pina_cli_, _pina_skill_

Add `Pina.toml` discovery plus focused `pina build` and `pina generate` commands. New projects record their program and selected client ecosystems locally, while existing Cargo packages remain discoverable without configuration.

`pina build` streams a structured SBF build with explicit feature forwarding, respects Cargo's target directory, stages both outputs, serializes concurrent publication, and atomically replaces each `<target>/deploy/<library>.so` and `<target>/idl/<library>.json` destination. Project-local paths fail closed on traversal and symbolic-link escapes. `pina generate` refreshes the same IDL and renders only the requested Rust, TypeScript, or Dart clients; Rust-only generation does not require Node.js. The existing `pina codama generate` surface remains compatible for repository-wide workflows.

Renderer processes retain bounded, control-escaped failure diagnostics even when they exit before consuming the complete driver input, and build publication locks release explicitly across supported operating systems.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #232](https://github.com/pina-rs/pina/pull/232)

#### Make Pina Tooling Self-Describing

_Packages:_ _pina_cli_, _pina_codama_nodes_, _pina_cli_npm_, _pina_cli_darwin_arm64_, _pina_cli_darwin_x64_, _pina_cli_freebsd_x64_, _pina_cli_linux_arm64_gnu_, _pina_cli_linux_arm64_musl_, _pina_cli_linux_x64_gnu_, _pina_cli_linux_x64_musl_, _pina_cli_win32_arm64_msvc_, _pina_cli_win32_x64_msvc_, _pina_skill_

Add comprehensive CLI help, stable machine-readable IDL output, bundled documentation discovery, and a complete mdBook CLI reference. Publish prebuilt CLI packages for every release target, rename the Codama helpers to `@pina-rs/codama-nodes`, and add the installable `@pina-rs/skill` agent guide. Split macro expansion code into focused modules without changing generated output.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #215](https://github.com/pina-rs/pina/pull/215)

#### Add layered Surfpool testing and development workflows

_Packages:_ _pina_cli_, _pina_test_, _pina_skill_

Add `pina test` with two explicit testing layers: `--unit` preserves the fast native Rust and Mollusk loop, while the default builds the real SBF artifact and runs a generated integration test against an isolated, offline Surfpool SDK instance. Missing test targets and SBF artifacts fail instead of being skipped.

Add `pina dev` as a thin foreground delegation to Surfpool's artifact watcher and redeployment workflow. Development runs offline unless a cluster or RPC URL is selected explicitly. New projects use the focused `pina_test` support crate in a dedicated host-only test package, include a real SBF test that deploys at a non-system address and executes the starter instruction with panic-safe teardown, and document the separate roles of native, Mollusk, and Surfpool testing. `pina_test` owns the pinned Surfpool 1.5 compatibility graph, while the test package's workspace boundary keeps it separate from the program's Mollusk and SBF dependency graphs.

Keep the isolated host dependency accountable with locked check, test, Clippy, documentation, coverage, license, and RustSec gates. The repository's Surfpool workflow continuously creates a fresh project and proves its generated starter instruction against a real SBF artifact. Surfpool prereleases do not satisfy the CLI version floor, and version diagnostics retain at most 4 KiB while escaping terminal controls. `pina dev` requires explicit `--yes` consent before Surfpool creates its first `txtx.yml` deployment runbook.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #235](https://github.com/pina-rs/pina/pull/235)

#### Verify deployed programs and record reproducible source

_Packages:_ _pina_cli_, _pina_skill_

Add read-only deployed executable comparisons, content-addressed build-record publication, multisig transaction export, and mainnet remote-verifier submission and status workflows through the pinned official `solana-verify` 0.5.1 interface. The CLI validates provenance, executable hashes, keypairs, clusters, confirmations, upstream mismatch output, and exported transaction encoding before reporting success.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #238](https://github.com/pina-rs/pina/pull/238) · _Related issues:_ [#233](https://github.com/pina-rs/pina/issues/233)

### Fixes

#### Remove Clippy warnings without changing public ergonomics

_Packages:_ _pina_, _pina_cli_, _pina_macros_

Clean up macro and code-generation helpers, remove dead test scaffolding, and pass Pina's pointer-sized `AccountView` handle by value inside private validators. Public account-validation and cursor APIs remain unchanged, and no account data is copied.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #213](https://github.com/pina-rs/pina/pull/213)

#### Make IDL extraction fail closed

_Packages:_ _pina_, _pina_cli_, _pina_macros_

Reject incomplete or ambiguous program source graphs instead of silently emitting partial Codama metadata. IDL generation now resolves explicit module paths, distinguishes missing conditional modules from missing required files, validates package names and entrypoint ownership, and requires PDA attributes and inferred PDA account links to resolve exactly.

Keep account and PDA naming on one canonical path, including structs named exactly `State`. Constant-only `#[pda]` declarations now generate valid typed seed helpers, allowing data-free signer PDAs to use the same `seeds().with_bump(...)` API and generated client defaults as state-bearing PDAs.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #221](https://github.com/pina-rs/pina/pull/221)

#### Enforce CPI signer and PDA target invariants

_Packages:_ _pina_cli_

Make CPI signer metadata describe the called instruction instead of inheriting outer-instruction privileges. Generated-style builders can now request signer accounts explicitly, so both transaction signatures and `invoke_signed` PDA seeds satisfy the same typed CPI API without forwarding unrelated signatures.

Require `CpiContext` to receive a validated `Program<T>` and reject PDA account creation when the supplied account address does not match the requested seeds, bump, and owner. This prevents independently signing accounts from bypassing PDA derivation checks on both zero-balance and pre-funded allocation paths.

When migrating, replace the raw program address passed to `CpiContext::new` with `Program::<YourProgram>::new(program_account)?`, and add the target program marker as the context's program type parameter. This deliberately breaks the previous constructor so program-ID validation cannot be bypassed accidentally.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #219](https://github.com/pina-rs/pina/pull/219)

#### Make Pina Tooling Self-Describing

_Packages:_ _pina_macros_

Add comprehensive CLI help, stable machine-readable IDL output, bundled documentation discovery, and a complete mdBook CLI reference. Publish prebuilt CLI packages for every release target, rename the Codama helpers to `@pina-rs/codama-nodes`, and add the installable `@pina-rs/skill` agent guide. Split macro expansion code into focused modules without changing generated output.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #215](https://github.com/pina-rs/pina/pull/215)

#### Synchronize npm platform dependency ranges during releases

_Packages:_ _pina_cli_npm_

Update `@pina-rs/cli` platform dependency ranges after Monochange prepares a release, then refresh the pnpm lockfile before committing the release pull request. This keeps every optional native package aligned with the launcher version and prevents release validation from accepting stale dependency ranges.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #239](https://github.com/pina-rs/pina/pull/239) · _Related issues:_ [#225](https://github.com/pina-rs/pina/issues/225)

### Documentation

#### Add the Pina logo

_Packages:_ _pina_, _pina_cli_, _pina_macros_, _pina_codama_renderer_, _pina_profile_, _pina_sdk_ids_, _pina_codama_nodes_, _pina_cli_npm_, _pina_skill_

Introduce the low-poly origami pineapple mark across the project: README and crate/npm readme headers, the mdBook intro page, and the book favicon. Canonical asset lives at `.github/assets/logo.png`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #223](https://github.com/pina-rs/pina/pull/223)

#### Unslop and cross-check documentation

_Packages:_ _pina_, _pina_cli_, _pina_macros_, _pina_codama_renderer_, _pina_sdk_ids_

Polish and verify the documentation corpus:

- Correct the license badge to Apache-2.0 (the workspace license) across the root, crate, and CLI readmes, and fix the broken `license` link in the root readme.
- Re-sync the compiled-in `pina docs` templates with the mdt providers so the CLI serves current content (Dart clients, npm packages, feature-selection and instruction-authoring tips).
- Fix stale references: the nonexistent `test_utils_solana` module, a duplicate `crates/pina` entry and incomplete Pod type list in the workspace architecture guide, and a duplicate `crates/pina` heading in the crates-and-features book page.
- Tighten example readmes: cut filler ("built with Pina", "reference example"), correct inaccurate claims (escrow Token-2022 validation, staking ATA idempotency, prop-amm CPI builder naming, float bit-pattern storage, `#[event(discriminator)]`), add missing e2e-test notes, and align heading and code-fence style.
- Note the authoritative `security:dylint` task in the lints readme and drop duplicated renderer description text.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #218](https://github.com/pina-rs/pina/pull/218)

#### Document example production boundaries

_Packages:_ _pina_

Mark the staking and vesting programs as account and bookkeeping scaffolds, state their intentionally missing economic behavior, and add a production-readiness gate for teams adapting Pina examples to asset-bearing programs.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #222](https://github.com/pina-rs/pina/pull/222)

### Notes

#### Stabilize generated shell fixtures on Linux CI

_Packages:_ _pina_cli_

Execute dynamic test bodies through a stable checked-in shell driver instead of asking the kernel to execute files immediately after writing them. This removes overlay-filesystem `ETXTBSY` races from coverage runs without changing production behavior.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #240](https://github.com/pina-rs/pina/pull/240)

#### Add layered Surfpool testing and development workflows

_Packages:_ _pina_cli_npm_

Add `pina test` with two explicit testing layers: `--unit` preserves the fast native Rust and Mollusk loop, while the default builds the real SBF artifact and runs a generated integration test against an isolated, offline Surfpool SDK instance. Missing test targets and SBF artifacts fail instead of being skipped.

Add `pina dev` as a thin foreground delegation to Surfpool's artifact watcher and redeployment workflow. Development runs offline unless a cluster or RPC URL is selected explicitly. New projects use the focused `pina_test` support crate in a dedicated host-only test package, include a real SBF test that deploys at a non-system address and executes the starter instruction with panic-safe teardown, and document the separate roles of native, Mollusk, and Surfpool testing. `pina_test` owns the pinned Surfpool 1.5 compatibility graph, while the test package's workspace boundary keeps it separate from the program's Mollusk and SBF dependency graphs.

Keep the isolated host dependency accountable with locked check, test, Clippy, documentation, coverage, license, and RustSec gates. The repository's Surfpool workflow continuously creates a fresh project and proves its generated starter instruction against a real SBF artifact. Surfpool prereleases do not satisfy the CLI version floor, and version diagnostics retain at most 4 KiB while escaping terminal controls. `pina dev` requires explicit `--yes` consent before Surfpool creates its first `txtx.yml` deployment runbook.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #235](https://github.com/pina-rs/pina/pull/235)

## [0.9.0](https://github.com/pina-rs/pina/releases/tag/v0.9.0) (2026-08-19)

Grouped release for `core`.

### Breaking Changes

#### Enforce writability at account parse time: `AccountsCursor::next_mut` now validates that the account is marked writable in the instruction before returning a `&mut AccountView`, and `remaining_mut` validates every trailing account. A `&mut AccountView` (or `&mut [AccountView]`) field is now the single source of truth for writable accounts — the separate `assert_writable()` call is no longer required for mutable fields.

_Packages:_ _pina_

##### Migration guide

- **Remove redundant `assert_writable()` calls.** Any `assert_writable()` invoked on a field declared as `&'a mut AccountView` (or inside a `&'a mut [AccountView]` remaining slice) is now redundant and can be deleted. The check happens once, during `try_from`/`try_from_account_infos`, before any instruction processing.
- **Keep `assert_writable()` on immutable fields.** Accounts declared as `&'a AccountView` that must be writable (for example, CPI targets the program never mutates directly) still require an explicit `assert_writable()` call.
- **`remaining_mut` now returns `Result`.** `AccountsCursor::remaining_mut` changed from `&'a mut [AccountView]` to `Result<&'a mut [AccountView], ProgramError>` and rejects the call when any remaining account is not writable. The `#[derive(Accounts)]` expansion was updated accordingly; manual cursor users must add `?`.
- **Behavior change.** Programs that previously declared `&mut` fields without asserting writability will now fail with `ProgramError::InvalidAccountData` when a non-writable account is passed. This is the intended fix: a mutable view of a non-writable account is never legitimate.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #172](https://github.com/pina-rs/pina/pull/172)

#### Bind Anchor Realloc Samples to Their Authority

_Packages:_ _core_

`examples/anchor_realloc` is now a secure, intentionally non-ABI-compatible adaptation of Anchor's test fixture. It adds `Initialize` (discriminator `2`) and creates a per-authority sample PDA at `[b"sample", authority]`. `Realloc` still uses discriminator `0`, but its authority must now be writable and a signer, its sample must be initialized at the canonical PDA, and its `len` includes the 34-byte authenticated `Sample` header.

`Realloc2` (discriminator `1`) no longer resizes two arbitrary accounts. It validates both authenticated targets and returns `AccountDuplicateReallocs` before mutation, matching Anchor's duplicate-reallocation regression intent.

This removes the previous capability for an unrelated signer to resize an arbitrary writable account owned by the program. Regenerate Codama clients and initialize the sample before calling `Realloc`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #203](https://github.com/pina-rs/pina/pull/203) · _Related issues:_ [#205](https://github.com/pina-rs/pina/issues/205)

#### Refresh workspace dependencies

_Packages:_ _pina_, _pina_cli_

Refresh workspace dependencies to their latest compatible versions.

- Bump `pinocchio-token` to `0.7` and `pinocchio-token-2022` to `0.4` (drops the `token_program` field from `TransferChecked`/`CloseAccount`; examples now use the `new()` constructors).
- Bump `codama-nodes` to `0.11` (spec `1.8.0`), `mollusk-svm` to `0.15`, `solana-account` to `4`, `solana-system-interface` to `3`, `insta-cmd` to `0.7`, and `object` to `0.40`.
- Bump the JS Codama toolchain (`codama` to `1.10`, `@codama/renderers-js` to `2.3`) and regenerate all IDLs and Rust/JS clients.
- Upgrade the workspace to `syn` 3, including the public `pina_cli` parsing API, and release the temporary derive-crate pins used during the migration.
- Resolves `RUSTSEC-2026-0097` (unsound `rand` 0.7.3) and `RUSTSEC-2026-0173` (unmaintained `proc-macro-error2`), dropping them from the dependency tree, and updates `jiff`, `defmt`, `env_logger`, `solana-logger`, and `crossbeam-epoch` to patched versions.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #167](https://github.com/pina-rs/pina/pull/167) · _Related issues:_ [#165](https://github.com/pina-rs/pina/issues/165), [#166](https://github.com/pina-rs/pina/issues/166), [#167](https://github.com/pina-rs/pina/issues/167), [#168](https://github.com/pina-rs/pina/issues/168), [#169](https://github.com/pina-rs/pina/issues/169), [#170](https://github.com/pina-rs/pina/issues/170), [#171](https://github.com/pina-rs/pina/issues/171), [#172](https://github.com/pina-rs/pina/issues/172), [#173](https://github.com/pina-rs/pina/issues/173), [#174](https://github.com/pina-rs/pina/issues/174), [#175](https://github.com/pina-rs/pina/issues/175), [#176](https://github.com/pina-rs/pina/issues/176), [#177](https://github.com/pina-rs/pina/issues/177), [#179](https://github.com/pina-rs/pina/issues/179), [#180](https://github.com/pina-rs/pina/issues/180), [#181](https://github.com/pina-rs/pina/issues/181), [#185](https://github.com/pina-rs/pina/issues/185), [#186](https://github.com/pina-rs/pina/issues/186), [#187](https://github.com/pina-rs/pina/issues/187), [#189](https://github.com/pina-rs/pina/issues/189), [#195](https://github.com/pina-rs/pina/issues/195)

#### Upgrade workspace to Pinocchio 0.11

_Packages:_ _core_

Upgrade the workspace to Pinocchio 0.11 and migrate Pina's core account APIs to the new mutable `AccountView` model.

Breaking changes include:

- entrypoints, `TryFromAccountInfos`, and downstream account parsing now use `&mut [AccountView]`
- `ProcessAccountInfos::process` now consumes `self`
- `AsAccount::as_account` and `as_account_mut` now return guard-backed `Ref` / `RefMut` values instead of bare references
- `#[derive(Accounts)]` now supports mutable account refs and slices, and writable IDL inference now follows mutable fields
- close helpers no longer implicitly zero or resize account data; callers can keep the explicit `zeroed()` flow or use the new `close_account_zeroed()` helper when stale bytes must be cleared before close

This release also upgrades the Pinocchio companion crates, adds the standalone `memo` and `account-resize` features, preserves token account compatibility aliases, refreshes docs/examples/security guidance for the new borrow model, and regenerates the affected Codama IDLs and generated clients.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #149](https://github.com/pina-rs/pina/pull/149)

#### Port to zeropod

_Packages:_ _pina_, _pina_cli_, _pina_macros_, _pina_codama_renderer_

Replace pina's own pod primitives (`pina_pod_primitives`, based on `bytemuck`) with [zeropod](https://crates.io/crates/zeropod) as the primitives library. This is a major change to the account model:

- **`pina_pod_primitives` is deleted.** Its types (`PodU64`, `PodBool`, `PodString`, `PodVec`, `PodOption`) are re-exported from `zeropod` with the same names.
- **`bytemuck::Pod` and `Zeroable` are removed from Pina's public account model.** `pina::Pod` / `pina::Zeroable` re-exports are gone; transitive Solana dependencies may still use bytemuck internally.
- **`AccountDeserialize` is replaced by `PinaAccount`.** Account schemas derive `zeropod::ZeroPod`; loaders return the generated `AccountZc` companion rather than reinterpreting the native schema as account memory.
- **Content validation at the deserialization boundary.** Non-canonical `PodBool` bytes, invalid UTF-8 in `PodString`, and overlength `PodVec` prefixes are now rejected by `try_from_bytes` / `as_account` instead of silently accepted.
- **`PodString::as_str()` is now safe** (validated at the boundary); `as_str_unchecked` / `try_as_str` are gone.
- **`PodU64::from_primitive` is replaced by `From<u64>`** (zeropod's API). `from_primitive` callers should use `PodU64::from(n)` or `n.into()`.
- **`PodBool::from_bool` is replaced by `From<bool>`**.
- **`PodVec::as_mut_slice` is renamed to `as_slice_mut`** (zeropod's API).
- The `#[account]`, `#[instruction]`, and `#[event]` macros derive `zeropod::ZeroPod` and expose checked `try_from_bytes` / `initialize` helpers. Pina no longer generates `to_bytes()` or any whole-object serialization API.
- Macro-generated schemas use a closed field grammar: native integers and booleans, Pina's Pod scalar wrappers, the exact Pina `Address`, literal-length byte arrays, and native scalar options. Generics, custom/nested mappings, enums, `NonZero*`, `char`, raw `PodOption`, and string/vector collections are rejected at macro expansion.
- Runtime loaders return the generated zero-copy representation, whose audited scalar fields are read and changed with zeropod's `get` / `set` accessors. Bounded text and list examples use fully initialized byte arrays with checked semantic helpers.
- Direct zeropod derives and manual `PinaAccount` / `ZeroPodFixed` implementations remain advanced escape hatches outside Pina's audited macro-generated contract; their authors own all zeropod safety invariants.
- `PinaSerialize`, Pina's generic `InstructionBuilder`, the custom `PodEnum` derive, and Pina's generic raw-cast helpers are removed. Zeropod owns the byte-to-view boundary.
- The `#[discriminator]` macro no longer emits `unsafe impl Pod` / `unsafe impl Zeroable` for enums.
- Codama-generated clients validate zeropod fields before zero-copy access. Instruction construction owns a fully initialized buffer and never exposes a schema or storage view as raw bytes.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #195](https://github.com/pina-rs/pina/pull/195) · _Closed issues:_ [#193](https://github.com/pina-rs/pina/issues/193) · _Related issues:_ [#194](https://github.com/pina-rs/pina/issues/194), [#205](https://github.com/pina-rs/pina/issues/205)

#### Use zeropod's native enum schema support

_Packages:_ _pina_macros_

Remove Pina's custom `PodEnum` derive in favor of zeropod's standalone native enum schema support. Pina's audited `#[account]`, `#[instruction]`, and `#[event]` schemas reject enum and custom `ZcField` fields because the macro cannot establish their full mapping and validation-order invariants. Standalone enums can still derive `zeropod::ZeroPod` for advanced direct zeropod integrations outside that closed contract.

```rust
use pina::ZeroPod;

#[derive(ZeroPod)]
#[repr(u8)]
enum Color {
	Red = 0,
	Green = 1,
	Blue = 2,
}

let color = Color::from_bytes(&[1]);
```

For macro-generated Pina schemas, store an audited scalar discriminant and convert it to a domain enum only after explicit semantic validation.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #195](https://github.com/pina-rs/pina/pull/195) · _Closed issues:_ [#193](https://github.com/pina-rs/pina/issues/193) · _Related issues:_ [#194](https://github.com/pina-rs/pina/issues/194), [#205](https://github.com/pina-rs/pina/issues/205)

### Features

#### Add fuzz harness infrastructure for pina-rs targeting `PinaAccount::try_from_bytes` and `parse_instruction`.

_Packages:_ _pina_

- New `crates/pina_fuzz/` crate with `libfuzzer-sys` integration
- Fuzz targets for account deserialization of `CounterState`, `RegistryConfig`, and `RoleEntry`
- Fuzz targets for instruction parsing of `CounterInstruction` and `RegistryInstruction`
- Uses real workspace example programs (counter_program, role_registry_program) for authentic account/instruction types
- Compiles both standalone fuzz binaries during the normal CI test task so broken dependencies and entry points cannot silently merge

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #172](https://github.com/pina-rs/pina/pull/172) · _Related issues:_ [#165](https://github.com/pina-rs/pina/issues/165), [#166](https://github.com/pina-rs/pina/issues/166), [#167](https://github.com/pina-rs/pina/issues/167), [#168](https://github.com/pina-rs/pina/issues/168), [#169](https://github.com/pina-rs/pina/issues/169), [#170](https://github.com/pina-rs/pina/issues/170), [#171](https://github.com/pina-rs/pina/issues/171), [#172](https://github.com/pina-rs/pina/issues/172), [#173](https://github.com/pina-rs/pina/issues/173), [#174](https://github.com/pina-rs/pina/issues/174), [#175](https://github.com/pina-rs/pina/issues/175), [#176](https://github.com/pina-rs/pina/issues/176), [#177](https://github.com/pina-rs/pina/issues/177), [#179](https://github.com/pina-rs/pina/issues/179), [#180](https://github.com/pina-rs/pina/issues/180), [#181](https://github.com/pina-rs/pina/issues/181), [#185](https://github.com/pina-rs/pina/issues/185), [#186](https://github.com/pina-rs/pina/issues/186), [#187](https://github.com/pina-rs/pina/issues/187), [#189](https://github.com/pina-rs/pina/issues/189), [#195](https://github.com/pina-rs/pina/issues/195)

#### Re-export zeropod fixed-capacity collection types

_Packages:_ _pina_

Replace Pina's local collection implementation with re-exports of zeropod's allocation-free `PodOption`, `PodString`, and `PodVec` storage types for advanced direct zeropod integrations. Pina's macro-generated account, instruction, and event schemas deliberately reject string/vector collection fields because not every upstream construction path initializes inactive capacity. Macro schemas support semantic `Option<scalar>` fields through an exact audited `PodOption` mapping; use fully initialized fixed byte arrays plus checked helpers for bounded text and lists.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #147](https://github.com/pina-rs/pina/pull/147) · _Related issues:_ [#205](https://github.com/pina-rs/pina/issues/205)

#### feat: add typed `#[pda]` attribute for PDA seed declarations

_Packages:_ _pina_, _pina_cli_, _pina_macros_, _pina_codama_renderer_

Adds a `#[pda(seeds = [...], bump = <field>)]` attribute macro for `#[account]` structs, inspired by Quasar's typed seed declarations. The macro generates owned seed structs (`XxxSeeds` / `XxxSeedsWithBump`), `seeds()` / `as_slices()` / `with_bump()` helpers, `try_find_pda()` / `find_pda()` derivation helpers, and `assert_seeds()` stored-bump verification when a bump field is declared.

Supported seed types: `Address`, `u8`, `u16`, `u32`, `u64`, `[u8; N]`, and `const &[u8]` references. The CLI parses the attribute for IDL generation with accurate seed types (fixing the escrow `u64` seed being mis-typed as an address in generated clients), and the renderer emits `find_pda` / `create_pda` helpers for linked accounts. All examples now use the attribute instead of manual seed macros.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #194](https://github.com/pina-rs/pina/pull/194)

#### Resolve PDA-derived account defaults in clients

_Packages:_ _pina_cli_, _pina_codama_renderer_

Resolve explicit PDA-derived account defaults in generated clients. Codama lowering now preserves deterministic PDA default metadata from account seeds, and the Rust renderer emits builders that derive those defaults while keeping signer and writable expectations explicit.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #158](https://github.com/pina-rs/pina/pull/158) · _Closed issues:_ [#144](https://github.com/pina-rs/pina/issues/144)

- **pina_cli**: Generate deterministic Dart clients for every example IDL alongside the Rust and JavaScript clients. Add package-root exports, strict semantic IDL validation, pinned dependency resolution, and byte-level tests covering Pina's zeropod account and instruction wire contracts.

#### Add UX improvements and parallel file I/O to the pina CLI

_Packages:_ _pina_cli_

Add UX improvements and parallel file I/O to the `pina` CLI.

- **Parallel file reading**: `resolve_crate` reads sibling module files in parallel via `rayon` while preserving deterministic parsing and error reporting.
- **Colored output**: Error messages and success indicators now use `owo-colors` for semantic terminal styling.
- **Summary table**: `pina idl` prints a `comfy-table` summary showing instruction, account, PDA, and error counts after generation.
- **`docs` subcommand**: `pina docs <topic>` renders bundled `.t.md` documentation in-terminal using `termimad`, with `PINA_TEMPLATES_DIR` support for custom topics.
- **New dependencies**: `rayon`, `owo-colors`, `comfy-table` (8.0), and `termimad` (0.35.1).

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #156](https://github.com/pina-rs/pina/pull/156)

#### Add semantic zeropod `String<N, PFX>`, `Vec<T, N, PFX>`, and fixed `Option<T>` parsing to the IDL toolchain for legacy IDLs and advanced direct zeropod integrations. Pina's audited account, instruction, and event macros accept only scalar `Option<T>` and reject string/vector, explicit `PodOption`, enum, custom, and nested layouts. Generated clients for supported Pina schemas therefore use scalar options and fully initialized fixed byte arrays; layouts Codama cannot represent faithfully fail generation instead of falling back to public keys.

_Packages:_ _pina_cli_

Encode account and instruction discriminators in generated clients, map signed Pod numeric elements at their real sizes, preserve generic capacity parameters during IDL extraction, reject noncanonical `PodString` length prefixes, initialize discriminators in typed account-creation helpers, and run the profile program's real SBF lifecycle in CI.

Generated JavaScript codecs validate discriminators, canonical booleans, and scalar-option tags. Advanced collection codecs reject values that exceed fixed capacity, decode UTF-8 strictly, and preserve embedded NUL characters, but those collection layouts are outside Pina's macro-generated schema contract.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #171](https://github.com/pina-rs/pina/pull/171) · _Related issues:_ [#205](https://github.com/pina-rs/pina/issues/205)

#### Support `discriminator = Enum::Variant` in the `#[instruction]`, `#[account]`, and `#[event]` attribute macros, replacing the separate `variant = Variant` argument.

_Packages:_ _pina_macros_

```rust
// Before
#[instruction(discriminator = VestingInstruction, variant = Initialize)]
pub struct InitializeInstruction {
	// ...
}

// After
#[instruction(discriminator = VestingInstruction::Initialize)]
pub struct InitializeInstruction {
	// ...
}
```

The shorthand form is unchanged: when the struct name matches the variant, `discriminator = Enum` alone still works.

```rust
#[instruction(discriminator = VestingInstruction)]
pub struct Initialize {
	// ...
}
```

##### Migration guide

- Replace `#[instruction(discriminator = Enum, variant = Variant)]` with `#[instruction(discriminator = Enum::Variant)]`. The same applies to `#[account(...)]` and `#[event(...)]`.
- The old `variant = Variant` argument remains supported for backwards compatibility. When it is present, the complete `discriminator` value is treated as the enum path, which preserves qualified forms such as `crate::types::Enum, variant = Variant`.
- `pina_cli` IDL extraction understands all three forms: `Enum::Variant`, `Enum` + `variant = Variant`, and bare `Enum` (variant defaults to the struct name). The `pina init` template now emits the new syntax.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #172](https://github.com/pina-rs/pina/pull/172) · _Related issues:_ [#165](https://github.com/pina-rs/pina/issues/165), [#166](https://github.com/pina-rs/pina/issues/166), [#167](https://github.com/pina-rs/pina/issues/167), [#168](https://github.com/pina-rs/pina/issues/168), [#169](https://github.com/pina-rs/pina/issues/169), [#170](https://github.com/pina-rs/pina/issues/170), [#171](https://github.com/pina-rs/pina/issues/171), [#172](https://github.com/pina-rs/pina/issues/172), [#173](https://github.com/pina-rs/pina/issues/173), [#174](https://github.com/pina-rs/pina/issues/174), [#175](https://github.com/pina-rs/pina/issues/175), [#176](https://github.com/pina-rs/pina/issues/176), [#177](https://github.com/pina-rs/pina/issues/177), [#179](https://github.com/pina-rs/pina/issues/179), [#180](https://github.com/pina-rs/pina/issues/180), [#181](https://github.com/pina-rs/pina/issues/181), [#185](https://github.com/pina-rs/pina/issues/185), [#186](https://github.com/pina-rs/pina/issues/186), [#187](https://github.com/pina-rs/pina/issues/187), [#189](https://github.com/pina-rs/pina/issues/189), [#195](https://github.com/pina-rs/pina/issues/195)

### Fixes

#### Improve Codama IDL extraction coverage

_Packages:_ _core_

Improve Codama IDL extraction coverage so grouped match arms, accountless instructions, and instruction-only programs generate complete IDL and client surfaces. Document the supported extractor shapes and validation guarantees across the README, CLI docs, and mdBook.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #132](https://github.com/pina-rs/pina/pull/132)

#### Correct the CPI introspection guarantee

_Packages:_ _pina_

Expose `assert_current_instruction_program_id` for the guarantee the Instructions sysvar can actually provide. Deprecate the misleading `assert_no_cpi` name because transaction-level instruction metadata cannot detect self-CPI.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #204](https://github.com/pina-rs/pina/pull/204)

#### Add semantic zeropod `String<N, PFX>`, `Vec<T, N, PFX>`, and fixed `Option<T>` parsing to the IDL toolchain for legacy IDLs and advanced direct zeropod integrations. Pina's audited account, instruction, and event macros accept only scalar `Option<T>` and reject string/vector, explicit `PodOption`, enum, custom, and nested layouts. Generated clients for supported Pina schemas therefore use scalar options and fully initialized fixed byte arrays; layouts Codama cannot represent faithfully fail generation instead of falling back to public keys.

_Packages:_ _pina_, _pina_codama_renderer_

Encode account and instruction discriminators in generated clients, map signed Pod numeric elements at their real sizes, preserve generic capacity parameters during IDL extraction, reject noncanonical `PodString` length prefixes, initialize discriminators in typed account-creation helpers, and run the profile program's real SBF lifecycle in CI.

Generated JavaScript codecs validate discriminators, canonical booleans, and scalar-option tags. Advanced collection codecs reject values that exceed fixed capacity, decode UTF-8 strictly, and preserve embedded NUL characters, but those collection layouts are outside Pina's macro-generated schema contract.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #171](https://github.com/pina-rs/pina/pull/171) · _Related issues:_ [#205](https://github.com/pina-rs/pina/issues/205)

#### Preflight fallible account mutations

_Packages:_ _pina_

Check active borrows and the per-instruction growth limit before moving rent or closing account balances, so expected validation failures do not leave helper callers with partially mutated in-memory state.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #201](https://github.com/pina-rs/pina/pull/201)

- **pina**: Harden the token account loaders without local casts. SPL Token accounts retain Pinocchio's legacy state type, while Token-2022 accounts retain its complete `StateWithExtensions` type and validation. The new `TokenMintRef` and `TokenAccountRef` enums provide common field access for code that supports either program, while still exposing the concrete Token-2022 state when extensions are needed. Associated-token loaders validate against the explicitly selected program, so valid extensions are accepted without accepting overlong legacy accounts, malformed extensions, or mixed-program account sets.

#### Support `discriminator = Enum::Variant` in the `#[instruction]`, `#[account]`, and `#[event]` attribute macros, replacing the separate `variant = Variant` argument.

_Packages:_ _pina_cli_

```rust
// Before
#[instruction(discriminator = VestingInstruction, variant = Initialize)]
pub struct InitializeInstruction {
	// ...
}

// After
#[instruction(discriminator = VestingInstruction::Initialize)]
pub struct InitializeInstruction {
	// ...
}
```

The shorthand form is unchanged: when the struct name matches the variant, `discriminator = Enum` alone still works.

```rust
#[instruction(discriminator = VestingInstruction)]
pub struct Initialize {
	// ...
}
```

##### Migration guide

- Replace `#[instruction(discriminator = Enum, variant = Variant)]` with `#[instruction(discriminator = Enum::Variant)]`. The same applies to `#[account(...)]` and `#[event(...)]`.
- The old `variant = Variant` argument remains supported for backwards compatibility. When it is present, the complete `discriminator` value is treated as the enum path, which preserves qualified forms such as `crate::types::Enum, variant = Variant`.
- `pina_cli` IDL extraction understands all three forms: `Enum::Variant`, `Enum` + `variant = Variant`, and bare `Enum` (variant defaults to the struct name). The `pina init` template now emits the new syntax.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #172](https://github.com/pina-rs/pina/pull/172) · _Related issues:_ [#165](https://github.com/pina-rs/pina/issues/165), [#166](https://github.com/pina-rs/pina/issues/166), [#167](https://github.com/pina-rs/pina/issues/167), [#168](https://github.com/pina-rs/pina/issues/168), [#169](https://github.com/pina-rs/pina/issues/169), [#170](https://github.com/pina-rs/pina/issues/170), [#171](https://github.com/pina-rs/pina/issues/171), [#172](https://github.com/pina-rs/pina/issues/172), [#173](https://github.com/pina-rs/pina/issues/173), [#174](https://github.com/pina-rs/pina/issues/174), [#175](https://github.com/pina-rs/pina/issues/175), [#176](https://github.com/pina-rs/pina/issues/176), [#177](https://github.com/pina-rs/pina/issues/177), [#179](https://github.com/pina-rs/pina/issues/179), [#180](https://github.com/pina-rs/pina/issues/180), [#181](https://github.com/pina-rs/pina/issues/181), [#185](https://github.com/pina-rs/pina/issues/185), [#186](https://github.com/pina-rs/pina/issues/186), [#187](https://github.com/pina-rs/pina/issues/187), [#189](https://github.com/pina-rs/pina/issues/189), [#195](https://github.com/pina-rs/pina/issues/195)

- **pina_cli**: Use the published `codama-renderers-dart@0.5.1` renderer and Solana Kit Dart `^0.8.0` runtime packages for generated clients, removing the temporary renderer patch and Git dependency overrides.

#### Preserve wide discriminator encodings

_Packages:_ _pina_cli_

Parse the complete discriminator attribute grammar when generating Codama IDLs and preserve `u16`, `u32`, and `u64` discriminator widths instead of silently lowering them to `u8`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #200](https://github.com/pina-rs/pina/pull/200)

#### Refresh workspace dependencies

_Packages:_ _pina_macros_, _pina_codama_renderer_, _pina_profile_, _pina_sdk_ids_

Refresh workspace dependencies to their latest compatible versions.

- Bump `pinocchio-token` to `0.7` and `pinocchio-token-2022` to `0.4` (drops the `token_program` field from `TransferChecked`/`CloseAccount`; examples now use the `new()` constructors).
- Bump `codama-nodes` to `0.11` (spec `1.8.0`), `mollusk-svm` to `0.15`, `solana-account` to `4`, `solana-system-interface` to `3`, `insta-cmd` to `0.7`, and `object` to `0.40`.
- Bump the JS Codama toolchain (`codama` to `1.10`, `@codama/renderers-js` to `2.3`) and regenerate all IDLs and Rust/JS clients.
- Upgrade the workspace to `syn` 3, including the public `pina_cli` parsing API, and release the temporary derive-crate pins used during the migration.
- Resolves `RUSTSEC-2026-0097` (unsound `rand` 0.7.3) and `RUSTSEC-2026-0173` (unmaintained `proc-macro-error2`), dropping them from the dependency tree, and updates `jiff`, `defmt`, `env_logger`, `solana-logger`, and `crossbeam-epoch` to patched versions.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #167](https://github.com/pina-rs/pina/pull/167) · _Related issues:_ [#165](https://github.com/pina-rs/pina/issues/165), [#166](https://github.com/pina-rs/pina/issues/166), [#167](https://github.com/pina-rs/pina/issues/167), [#168](https://github.com/pina-rs/pina/issues/168), [#169](https://github.com/pina-rs/pina/issues/169), [#170](https://github.com/pina-rs/pina/issues/170), [#171](https://github.com/pina-rs/pina/issues/171), [#172](https://github.com/pina-rs/pina/issues/172), [#173](https://github.com/pina-rs/pina/issues/173), [#174](https://github.com/pina-rs/pina/issues/174), [#175](https://github.com/pina-rs/pina/issues/175), [#176](https://github.com/pina-rs/pina/issues/176), [#177](https://github.com/pina-rs/pina/issues/177), [#179](https://github.com/pina-rs/pina/issues/179), [#180](https://github.com/pina-rs/pina/issues/180), [#181](https://github.com/pina-rs/pina/issues/181), [#185](https://github.com/pina-rs/pina/issues/185), [#186](https://github.com/pina-rs/pina/issues/186), [#187](https://github.com/pina-rs/pina/issues/187), [#189](https://github.com/pina-rs/pina/issues/189), [#195](https://github.com/pina-rs/pina/issues/195)

- **pina_macros**: Improve the `#[discriminator]` size-assertion error message: it now reports the primitive's byte width (e.g. `u128` (16 bytes)) and lists the supported primitives (`u8`, `u16`, `u32`, `u64`), instead of only naming the symbolic `MAX_DISCRIMINATOR_SPACE` constant.
- **pina_macros**: Replace latent panic paths in the proc macros with spanned compile errors and explicit internal-error panics. `#[derive(Accounts)]` now reports a clear error instead of panicking if the input shape is ever accepted by `darling` without named fields, and the remaining `unwrap()` calls on provably-safe values carry explanatory messages. Add trybuild negative tests for `#[derive(Accounts)]` on enums and tuple structs.

#### Harden generated output boundaries

_Packages:_ _pina_codama_renderer_

Reject unsafe names and literals before rendering, validate generated Rust before replacing existing output, and constrain cleanup to managed files within the requested destination.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #198](https://github.com/pina-rs/pina/pull/198)

- **core**: Repair regressions discovered while auditing the recently merged pull requests. Ensure the npm package is built and verified before publication, publish its real CommonJS, ESM, and declaration entry points, build CPI-heavy examples with Solana's supported SBF toolchain, include the associated-token program in escrow instructions, and harden the release, development-shell, fuzz, mutation, and end-to-end workflows that guard the workspace. Pull-request mutation tests remain advisory, but surviving mutants now appear as a failed step and explicit summary instead of a false-green result.
- **codama-nodes-from-pina**: Update the Codama dependency to 1.10.1 and refresh the JavaScript development and test toolchain.

### Documentation

#### Improve documentation for guard-backed account access, cursor safety, inline_always allowance, and the log macro.

_Packages:_ _pina_

- **A1**: Add a "Guard lifetime" section to `AsAccount` explaining that `Ref`/`RefMut` guards block incompatible borrows while alive and should be dropped before later mutable access or CPIs.
- **A2**: Document that `AccountsCursor::next_mut` rejects aliases for individually parsed mutable fields, while `peek` performs no validation and `remaining_mut` deliberately preserves trailing-account aliases.
- **H2**: Annotate `#![allow(clippy::inline_always)]` with a rationale comment explaining CU optimization for on-chain programs.
- **H3**: Move the `log!` format-arg limitation into a dedicated `# Limitations` doc section.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #177](https://github.com/pina-rs/pina/pull/177) · _Related issues:_ [#165](https://github.com/pina-rs/pina/issues/165), [#166](https://github.com/pina-rs/pina/issues/166), [#167](https://github.com/pina-rs/pina/issues/167), [#168](https://github.com/pina-rs/pina/issues/168), [#169](https://github.com/pina-rs/pina/issues/169), [#170](https://github.com/pina-rs/pina/issues/170), [#171](https://github.com/pina-rs/pina/issues/171), [#172](https://github.com/pina-rs/pina/issues/172), [#173](https://github.com/pina-rs/pina/issues/173), [#174](https://github.com/pina-rs/pina/issues/174), [#175](https://github.com/pina-rs/pina/issues/175), [#176](https://github.com/pina-rs/pina/issues/176), [#177](https://github.com/pina-rs/pina/issues/177), [#179](https://github.com/pina-rs/pina/issues/179), [#180](https://github.com/pina-rs/pina/issues/180), [#181](https://github.com/pina-rs/pina/issues/181), [#185](https://github.com/pina-rs/pina/issues/185), [#186](https://github.com/pina-rs/pina/issues/186), [#187](https://github.com/pina-rs/pina/issues/187), [#189](https://github.com/pina-rs/pina/issues/189), [#195](https://github.com/pina-rs/pina/issues/195)

#### Refresh shared documentation after Pinocchio 0.11 migration

_Packages:_ _core_

Refresh the shared documentation after the Pinocchio 0.11 migration. This expands feature-selection guidance, adds explicit instruction-authoring tips for the new mutable `AccountView` and guard-backed loader model, clarifies close-account safety with `close_account_zeroed()`, and updates the security and design notes to match the current APIs.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #151](https://github.com/pina-rs/pina/pull/151)

#### Correct the CPI introspection guarantee

_Packages:_ _pina_cli_

Expose `assert_current_instruction_program_id` for the guarantee the Instructions sysvar can actually provide. Deprecate the misleading `assert_no_cpi` name because transaction-level instruction metadata cannot detect self-CPI.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #204](https://github.com/pina-rs/pina/pull/204)

### Notes

#### Keep prebuilt sbpf-linker available in devenv

_Packages:_ _core_

Keep the prebuilt `custom.sbpf-linker` package available in `devenv` so BPF and binary-size jobs can find `sbpf-linker` on `PATH`, while disabling the package's Nix `installCheckPhase`. The upstream binary now requires linker inputs and `--output`, so invoking it with no arguments during the install check fails on Linux; on Darwin the same check also exposed a stale Homebrew LLVM load path. Skipping the install check unblocks `devenv shell` without removing the linker used by CI.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #161](https://github.com/pina-rs/pina/pull/161)

#### Refresh devenv.lock

_Packages:_ _core_

Refresh `devenv.lock` to pick up the latest `ifiokjr/nixpkgs` fixes for `pnpm-standalone` activation in CI.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #107](https://github.com/pina-rs/pina/pull/107)

- **core**: Repair regressions discovered while auditing the recently merged pull requests. Ensure the npm package is built and verified before publication, publish its real CommonJS, ESM, and declaration entry points, build CPI-heavy examples with Solana's supported SBF toolchain, include the associated-token program in escrow instructions, and harden the release, development-shell, fuzz, mutation, and end-to-end workflows that guard the workspace. Pull-request mutation tests remain advisory, but surviving mutants now appear as a failed step and explicit summary instead of a false-green result.
- **pina_profile**: Replace `.expect()`/`.unwrap()` calls in pina_profile tests with `unwrap_or_else` and explicit, descriptive panic messages per repo conventions.
- **codama-nodes-from-pina**: Generate deterministic Dart clients for every example IDL alongside the Rust and JavaScript clients. Add package-root exports, strict semantic IDL validation, pinned dependency resolution, and byte-level tests covering Pina's zeropod account and instruction wire contracts.

## 0.8.0 (2026-03-30)

### Breaking Changes

#### Codebase quality improvements:

- Fix cu_benchmarks test crash by checking for SBF binary before loading mollusk
- Mark `typed_builder` re-export as `#[doc(hidden)]` non-stable API
- Add 11 tests for `pina_cli` error type Display impls
- Add `cargo doc` API docs check to `verify:docs` CI
- Rename `loaders.rs` → `impls.rs` for clarity
- Improve SAFETY documentation for all unsafe blocks in impls.rs

### Features

#### Add multi-file module resolution to the IDL parser.

`parse_program()` now follows `mod` declarations from `src/lib.rs` to discover and parse additional source files. This enables IDL generation for programs that split code across multiple modules (e.g. `src/state.rs`, `src/instructions/mod.rs`).

New module: `crates/pina_cli/src/parse/module_resolver.rs` with 5 unit tests covering single-file crates, child modules, `mod.rs` style, missing modules, and inline modules.

The existing `assemble_program_ir()` function is preserved for backward compatibility and now delegates to the new `assemble_program_ir_multi()`.

#### Implement opcode-aware CU cost model for the static profiler.

The profiler now decodes each 8-byte SBF instruction's opcode and assigns costs based on the instruction class:

- Regular instructions (ALU, memory, branch): 1 CU each
- Syscall instructions (`call imm` with `src_reg=0`): 100 CU each

Per-function profiles now include `syscall_count` and the text output shows a Syscall column. The JSON output includes `total_syscalls` and per-function `syscall_count`.

This replaces the previous flat 1-CU-per-instruction model which could underestimate programs with heavy syscall usage by 10-100x.

### Fixes

#### Comprehensive documentation update across workspace.

New mdt providers (template.t.md):

- `pinaCliCommands` — CLI command reference table
- `pinaIntrospectionDescription` — introspection module overview
- `pinaProfileDescription` — static CU profiler overview

Updated documentation:

- `docs/src/crates-and-features.md` — added `pina_profile`, CLI commands table, multi-file parser note, pod arithmetic, codama renderer module structure
- `docs/src/core-concepts.md` — added Pod types table, arithmetic description, introspection section; fixed stale `loaders.rs` → `impls.rs` reference
- `readme.md` — added Pod arithmetic examples, static CU profiler section, replaced outdated 3-crate table with full workspace packages table
- `crates/pina_cli/readme.md` — added `pina profile` command, multi-file note
- Fixed missing `CU_PER_INSTRUCTION` import in profiler tests

mdt provider/consumer counts: 23/46 → 26/56.

#### Add 12 integration tests for `pina::introspection` module (previously 0% coverage).

Tests construct fake Instructions sysvar account data following the exact binary layout that pinocchio's `Instructions` parser expects, then exercise each introspection function end-to-end:

- `get_instruction_count`: single and multiple instructions
- `get_current_instruction_index`: correct index returned
- `assert_no_cpi`: passes for top-level, fails for CPI, checks correct index
- `has_instruction_before`: finds earlier programs, returns false when first
- `has_instruction_after`: finds later programs, returns false when last
- Instructions with account metas and data
- Wrong sysvar address rejection

#### Refactor `pina_codama_renderer`: split monolithic `lib.rs` into focused render modules.

- `render/helpers.rs` — string utilities, docs rendering, numeric casts
- `render/discriminator.rs` — discriminator type/value resolution
- `render/types.rs` — POD type rendering and defined-type pages
- `render/accounts.rs` — account struct, PDA helpers, accounts mod
- `render/instructions.rs` — instruction struct, account metas, data struct
- `render/seeds.rs` — variable and constant PDA seed expression rendering
- `render/errors.rs` — error enum pages and errors mod
- `render/scaffold.rs` — crate scaffold creation and file writing
- `render/mods.rs` — root mod and programs mod rendering

`lib.rs` retains only the public API (`RenderConfig`, `read_root_node`, `render_idl_file`, `render_root_node`, `render_program`) and the orchestrator `render_program_to_files`.

All 13 existing tests continue to pass.

## 0.7.0 (2026-03-29)

### Breaking Changes

#### Pod Arithmetic (pina_pod_primitives)

Add full Quasar-style arithmetic, bitwise, ordering, and display traits to all Pod integer types (`PodU16`, `PodU32`, `PodU64`, `PodU128`, `PodI16`, `PodI32`, `PodI64`, `PodI128`).

**Arithmetic operators** (`Add`, `Sub`, `Mul`, `Div`, `Rem`) work between Pod types and between Pod + native types. Assign variants (`AddAssign`, `SubAssign`, etc.) allow ergonomic in-place mutation like `my_account.count += 1u64;`.

**Arithmetic semantics**: debug builds panic on overflow (checked), release builds use wrapping for CU efficiency on Solana.

**Bitwise operators**: `BitAnd`, `BitOr`, `BitXor`, `Shl`, `Shr`, `Not` with assign variants.

**Signed types** get `Neg` for unary negation.

**Checked arithmetic**: `checked_add`, `checked_sub`, `checked_mul`, `checked_div` return `Option` for explicit overflow detection.

**Saturating arithmetic**: `saturating_add`, `saturating_sub`, `saturating_mul` clamp at bounds.

**Constants**: `ZERO`, `MIN`, `MAX` for all types.

**Helpers**: `get()` method, `is_zero()`, improved `Debug` (e.g. `PodU64(42)`), `Display`, `Ord`, `PartialOrd`, `PartialEq<native>`, `PartialOrd<native>`.

**PodBool**: `Not` operator and `Display` added.

**Backward compatible**: all existing APIs preserved, no breaking changes.

#### IDL Parser Hardening (pina_cli)

Add static validation to the IDL parser that runs after IR assembly:

- **Discriminator collision detection**: checks within accounts and within instructions for duplicate discriminator values. Three-way collisions produce all pairwise diagnostics.
- **Duplicate input field detection**: checks within each instruction for name collisions between account names and argument names.
- **Human-readable error formatting** for both collision types.

Validation is automatically run during `assemble_program_ir()`.

#### Static CU Profiler (pina profile)

Add a new `pina profile` CLI command for static compute unit profiling of compiled SBF programs.

- `pina profile <path-to-so>` — text summary with per-function CU estimates
- `pina profile <path-to-so> --json` — JSON output for CI integration
- `pina profile <path-to-so> --output report.json` — write to file

The profiler parses ELF binaries to extract `.text` sections and symbol tables, counts SBF instructions per function, and estimates CU costs without requiring a running validator. Works best with unstripped binaries.

v1 scope: text/JSON output, per-function breakdown, best-effort symbol resolution. Flamegraph/browser UI planned for v2.

### Features

- Add `realloc_account` and `realloc_account_zero` CPI helpers for safe account reallocation with automatic rent recalculation.
- Add instruction introspection helpers for reading the sysvar instructions account: `assert_no_cpi`, `get_instruction_count`, `get_current_instruction_index`, `has_instruction_before`, and `has_instruction_after`.
- Add `pina init <name>` scaffolding command that generates a new Pina program project with a minimal program structure, tests, and build configuration.
- Add `InstructionBuilder` and account metadata helper functions (`writable_signer`, `writable`, `readonly_signer`, `readonly`) for typed client-side instruction construction.

### Fixes

- Expand snapshot test coverage for proc macros including edge cases for `#[account]`, `#[instruction]`, `#[event]`, `#[error]`, `#[discriminator]`, and `#[derive(Accounts)]`.
- Add property-based fuzz tests using `proptest` for Pod type deserialization, round-trip correctness, and discriminator parsing safety.
- Enforce the workspace's custom security dylints in CI, align `devenv` with the Node.js version selected by `pnpm-workspace.yaml` without a separate install step, and replace the `paste` dependency in `pina` with `pastey`.

#### Reduce warning noise and restore local Codama client verification ergonomics.

- Annotate the generated Rust root `mod.rs` re-export of `programs::*` with `#[allow(unused_imports)]`.
- Add regression coverage for the generated root module allowance.
- Update the repository Codama JS test harness to type-check generated clients against the current `@solana/kit` dependency layout using a local compatibility shim.

This keeps crate-internal program ID constants available at `crate::<PROGRAM>_ID` for generated instruction modules, while avoiding warnings for IDLs that only generate a `programs` module and keeping `pnpm run check:js` green.

#### Fix broken doc comments produced by `mdt` template expansion. The line-prefix mode was emitting `-->//` instead of `-->` followed by `///`, and blank lines inside reusable doc blocks were missing the `///` prefix. This caused rustdoc warnings and broken documentation rendering.

Also simplifies a raw string literal in `pina_cli` init templates and shortens a fully-qualified `std::result::Result::ok` path to `Result::ok`.

#### Add comprehensive end-to-end integration tests for the pina crate. The test suite covers:

- Full account lifecycle (create, write state, read/validate, update, close with rent return)
- Multi-instruction flows (Initialize then Update, verify state after each step)
- Error handling (invalid signer, wrong owner, discriminator mismatch, data length mismatch, invalid instruction discriminator, empty instruction data, wrong program ID, insufficient accounts, non-writable account, empty account rejection)
- Lamport transfer operations (send, insufficient funds, same-account rejection, close with recipient)
- PDA seed verification (derive and verify roundtrip, canonical bump assertion, assert_seeds_with_bump on AccountView)
- AccountView validation chains (chained assertions, short-circuit behavior)
- Discriminator dispatch across all instruction variants
- TryFromAccountInfos derive mapping and rejection of excess accounts
- Address assertion (single address and multi-address matching)

Tests use raw SVM input buffer construction to create AccountView instances without requiring compiled BPF programs, following the same memory layout as the pinocchio entrypoint deserializer.

#### Expand mdt documentation reuse across the workspace.

Added 10 new mdt provider blocks in `template.t.md`:

- `pinaProjectDescription` — single-source project tagline
- `pinaInstallation` — cargo add instructions
- `podTypesTable` — Pod types reference table
- `podArithmeticDescription` — Pod arithmetic semantics
- `pinaWorkspacePackages` — workspace crate table
- `pinaFeatureHighlights` — feature bullet list
- `sbfBuildInstructions` — SBF build commands
- `pinaTestingInstructions` — testing commands
- `pinaBadgeLinks` — shared badge link references
- `pinaSecurityBestPractices` — security checklist

Wired 15 new consumers across:

- `readme.md` (root) — 10 consumer blocks
- `crates/pina/readme.md` — feature flags table + badge links
- `crates/pina_pod_primitives/readme.md` — pod types table + arithmetic description
- `docs/src/security-model.md` — security best practices

Provider/consumer counts: 13/31 → 23/46.

#### Improve diagnostics and validation ergonomics in `pina`.

- `parse_instruction` still remaps `ProgramError::Custom(_)` discriminator errors to `InvalidInstructionData` for compatibility, but now logs the original custom error code when the `logs` feature is enabled.
- The escrow example now adds stronger account checks in both `Make` and `Take` flows, including explicit system program ID validation, vault owner validation, and associated-token-address validation for `taker_ata_b` and `maker_ata_b` before CPIs.
- Regenerated escrow Codama IDL and generated clients to reflect account metadata changes (default `systemProgram` and writable ATA fields where required).
- Clean up internal test assertions in `traits.rs` to avoid unnecessary qualification warnings.
- Make `PinaProgramError` independent from proc-macro expansion so `pina` now compiles with `--no-default-features` (without requiring the `derive` feature), and add regression coverage to keep the enum wire-size aligned to `u32`.
- Add a dedicated CI/devenv build gate (`build:pina:no-default`) to continuously verify `pina` no-default feature compatibility across key feature subsets.

#### Update the committed `escrow_program` CLI example snapshot to match the regenerated Codama IDL.

This keeps the `pina_cli` example snapshot tests aligned with the generated escrow metadata after account validation changes introduced writable ATA requirements and default `systemProgram` addresses.

### Notes

- Add compute unit benchmark tests measuring CU consumption for key Pina operations including account validation, PDA derivation, and CPI helpers.
- Document the workspace tooling refresh that updates the Codama JavaScript dependencies, adds `useNodeVersion` to `pnpm-workspace.yaml`, and makes `devenv` honor that pnpm workspace Node version via shell-local `node`/`npm`/`npx`/`corepack` shims while keeping the standalone `pnpm` binary active.

#### Harden CI setup reliability by adding retries to the shared `./.github/actions/devenv` action for transient Nix/devenv failures.

Also increase workflow timeouts for `release-preview`, `semver`, and `binary-size` so slow cold-cache environment provisioning does not cancel jobs before they execute their main steps.

#### Re-enable the anchor parity BPF artifact checks in CI by building `sbpf-linker` with the Blueshift `upstream-gallery-21` LLVM toolchain.

This adds a cached `install:sbpf-gallery` devenv script and restores `cargo build-bpf` plus the ignored `pina_bpf` `bpf_build_` tests in `test:anchor-parity`.

## 0.6.0 (2026-02-26)

### Breaking Changes

#### Unify all crate and package versions under a single `[workspace.package] version` field. All publishable crates (`pina`, `pina_macros`, `pina_pod_primitives`, `pina_sdk_ids`, `pina_cli`, `pina_codama_renderer`) and the `codama-nodes-from-pina` JS package now share the same version, managed by a single `[package]` entry in `monochange.toml`. This replaces the previous per-crate `[packages.*]` configuration and ensures all crates are released together with a single version bump.

Simplify the assets workflow to match the new unified release tag format and remove the per-crate version validation step. Update tooling versions for `cargo-llvm-cov`, `cargo-nextest`, `cargo-semver-checks`, and `mdt_cli`. Switch publishing from `cargo-workspaces` to `cargo publish --workspace`.

### Notes

- Add a `binary-size` CI workflow that builds SBF programs and reports their binary sizes in the GitHub Actions job summary for pull requests.
- Remove `mdt` from `cargo-run-bin` management (`[workspace.metadata.bin]`) and the devenv script wrapper. `mdt` is now provided directly as a nix package from `ifiokjr-nixpkgs`.
- Use `pnpm-standalone` from `ifiokjr/nixpkgs` on all platforms after the upstream Linux fix (ifiokjr/nixpkgs#4), removing the macOS-only conditional.
- Add a `release-preview` CI workflow that runs `knope release --dry-run` on pull requests and outputs a summary of pending version bumps and changelog entries.
- Remove `knope` from `cargo-run-bin` management (`[workspace.metadata.bin]`) and the devenv script wrapper. `knope` is now provided directly as a nix package from `ifiokjr-nixpkgs`.
- Harden the rustup nix override to fix intermittent CI failures caused by rustup 1.28+ requiring a `version` field in `settings.toml` during shell completion generation in the install phase.
- Add a CI workflow that runs `cargo semver-checks` on pull requests to detect accidental semver violations before merge.

### Documentation

- Add comprehensive doc comments with examples to public API items in the `pina` crate.
- Add a parity tracking document for `pina_codama_renderer` listing supported and unsupported Codama node types.
- Add tutorial chapters to the mdBook: "Your First Program", "Token Escrow Tutorial", and "Migrating from Anchor".
- Add `<br>` tags after h1-h3 headings in all sub-crate, example, security, and lint readme files for improved visual spacing.

## 0.3.1 (2026-02-25)

### Features

#### Extract POD primitive wrappers into `pina_pod_primitives` crate

Extract POD primitive wrappers into a new publishable `pina_pod_primitives` crate and re-export them from `pina` to preserve API compatibility.

Move `pina_codama_renderer` into `crates/`, update generated Rust clients to depend on `pina_pod_primitives`, reuse instruction docs in rendered output, and remove embedded shared primitive modules.

Add `pina codama generate` for end-to-end Codama IDL/Rust/JS generation with example filtering and configurable JS renderer command.

Expand Codama verification to all examples, move the pnpm workspace to repository root, add CLI snapshot tests with `insta-cmd`, and enforce deterministic regeneration checks for IDLs and generated clients.

#### `PodBool::is_canonical()` validation

Added `PodBool::is_canonical()` method to detect non-canonical boolean values (2-255) that pass `bytemuck` deserialization but fail `PartialEq` comparison against canonical `PodBool(0)` or `PodBool(1)`. Programs should call `is_canonical()` at deserialization boundaries to validate account data integrity.

#### Codama SDK integration tests for `pina_cli`

Generate both Rust and JavaScript clients from pina-generated IDLs using the codama SDK renderers, and verify that the generated code compiles correctly. The test pipeline covers all four example programs (counter_program, escrow_program, hello_solana, transfer_sol) and validates:

- IDL parsing by the codama SDK
- Rust client code generation and compilation (`cargo check`)
- JavaScript client code generation and TypeScript type-checking (`tsc --noEmit`)

#### `pina init` scaffold command

Added a new `pina init` command to scaffold a starter Pina program project:

- Creates a new project directory (default `./<name>`) with `Cargo.toml`, `src/lib.rs`, `README.md`, and `.gitignore`.
- Provides a `--path` option to control destination.
- Provides a `--force` option to overwrite scaffold files when they already exist.

The generated project includes a minimal no-std Pina program skeleton with entrypoint wiring and an `Initialize` instruction.

### Fixes

#### Release and publishing pipeline hardening

- Added a `docs-pages` GitHub Actions workflow that builds mdBook docs and deploys them to GitHub Pages on each published release.
- Tightened CI defaults by reducing workflow permissions to read-only where write access is not required.
- Updated CI test coverage to run `cargo test --all-features --locked` for closer release parity.
- Updated the pinned `knope` tool version to `0.22.3` so `knope` commands validate and run reliably in this toolchain.

#### No-logs build hardening

- Gate `core::panic::Location` behind the `logs` feature and explicitly mark assertion messages as used in non-logs builds so `pina` compiles cleanly in no-logs paths (including Surfpool smoke builds).
- Move `ignore_conventional_commits` from `PrepareRelease` to the `[changes]` section in `monochange.toml` to match current `monochange` configuration expectations.

#### Documentation and release-quality updates

- Standardized crate README badges to explicitly show crates.io and docs.rs links with current versions.
- Added a dedicated `pina_sdk_ids` crate README with crates.io/docs.rs badges and switched the crate manifest to use it.
- Added workspace coverage tooling with `coverage:all` and a CI `coverage` workflow that produces an LCOV artifact and uploads to Codecov.

#### Security hardening with additional example/test coverage

- Added `cargo-deny` and `cargo-audit` tooling plus `security:deny`, `security:audit`, and `verify:security` commands.
- Added a CI security job and a dependency policy (`deny.toml`) for license/source/dependency-ban enforcement.
- Hardened release workflows by validating `pina_cli` release tags against `crates/pina_cli/Cargo.toml` and scoping binary builds to the `pina_cli` package.
- Expanded docs publishing triggers to include docs changes on `main` and added docs verification in the Pages workflow.
- Added a new `todo_program` example, generated Codama IDL output, and Rust snapshot tests to keep generated IDLs aligned with committed `codama/idls/*.json` artifacts.

### Notes

#### Surfpool-based IDL smoke coverage

- Add dedicated `readme.md` files for each `examples/anchor_*` crate documenting intent and key differences from Anchor.
- Update each Anchor example crate manifest to point its `readme` field at the local example README.
- Strengthen IDL verification checks to assert discriminator metadata is present for generated anchor instructions/accounts.
- Add a Surfpool smoke test script that patches a test program ID, generates IDL, deploys the compiled program to Surfpool, and invokes it using generated IDL discriminator metadata.
- Add a dedicated `surfpool` GitHub Actions workflow for these longer-running deployment/invocation checks.

#### Migrate `examples/pinocchio_bpf_starter` to `examples/pina_bpf`

- Replace the starter implementation with `declare_id!`, `#[discriminator]`, `#[instruction]`, `parse_instruction`, and `nostd_entrypoint!`.
- Add a dedicated README for the example with explicit nightly build instructions using `-Z build-std=core,alloc`.
- Update workspace wiring (`Cargo.toml`, cargo aliases, docs, and CI scripts) to use `pina_bpf`.
- Add additional host tests and ignored BPF artifact verification tests, and run those artifact checks in `test:anchor-parity`.

### Documentation

- Add dedicated `readme.md` files to all example program directories with focused coverage notes and local run commands.
- Fix markdown JS snippet import ordering so `dprint` formatting checks pass in CI.
- Refresh all crate READMEs with up-to-date runtime features, feature flags, installation guidance, and usage examples.
- Added 50+ new tests across `pina` and `pina_pod_primitives` covering parse_instruction, error codes, PDA functions, Pod types, PodBool canonical validation, AccountDeserialize, discriminator roundtrips, and lamport helper edge cases.
- Updated book chapters to use mdt shared blocks for codama workflow commands, release workflow commands, and feature flags table.
- Use `linePrefix:"/// ":true` in all mdt consumer blocks for blank-line doc comment continuity.
- Improved API and developer documentation coverage for `pina` and `pina_sdk_ids` crates with reusable `mdt` template snippets.

## 0.3.0 (2026-02-20)

### Breaking Changes

#### Migrate to pinocchio 0.10.x

- **`AccountInfo` -> `AccountView`** -- all trait signatures, implementations, and generated code now use `AccountView` from pinocchio 0.10.x.
- **`Pubkey` -> `Address`** -- the 32-byte public key type is now `Address` from `solana-address` (with `bytemuck` feature for `Pod`/`Zeroable`/`Copy` derives).
- **`pinocchio-pubkey` -> `solana-address`** -- replaced the `pinocchio-pubkey` dependency with `solana-address ^2.0` for `declare_id!`, `address!`, and address constants.
- **`pinocchio-log` -> `solana-program-log`** -- replaced `pinocchio-log` with `solana-program-log ^1.1` for on-chain logging.
- **Method renames** -- `key()` -> `address()`, `try_borrow_data()` -> `try_borrow()`, `try_borrow_mut_data()` -> `try_borrow_mut()`, `realloc()` -> `resize()`, `data_is_empty()` -> `is_data_empty()`, `minimum_balance()` -> `try_minimum_balance()`.
- **Module renames** -- `pinocchio::pubkey` -> `pinocchio::address`, `pinocchio::account_info` -> `pinocchio::account`, `pinocchio::program_error` -> `pinocchio::error`.
- **`owner()` is now unsafe** -- `AccountView::owner()` requires an `unsafe` block.
- **PDA functions cfg-gated** -- `try_find_program_address`, `find_program_address`, and `create_program_address` are now behind `#[cfg(target_os = "solana")]`.
- **`assert_writable()` error change** -- now returns `ProgramError::InvalidAccountData` instead of `ProgramError::MissingRequiredSignature`.
- **`combine_seeds_with_bump` returns Result** -- now returns `Result<[Seed; MAX_SEEDS], ProgramError>` instead of panicking.
- **Removed `Loggable` trait** -- no implementations existed; trait was dead code.

#### `pina_macros` updates for pinocchio 0.10.x

- `#[derive(Accounts)]` generates `&'a AccountView` references and `TryFromAccountInfos` using `AccountView`.
- Doc examples updated to reference `Address` instead of `Pubkey`.

#### `pina_sdk_ids` migrated to `solana-address`

- `pinocchio_pubkey::declare_id!` -> `solana_address::declare_id!` for all 27 program and sysvar ID declarations.

#### Removed `pina_token_2022_extensions` crate

The upstream `pinocchio-token-2022` crate is adding native extension parsing support, making this crate redundant.

### Features

#### Custom dylint lint rules

Add three custom dylint lint rules to catch common Solana security mistakes at compile time:

- `require_owner_before_token_cast`: Warns when token cast methods are called without a preceding `assert_owner()`.
- `require_empty_before_init`: Warns when `create_program_account()` is called without a preceding `assert_empty()`.
- `require_program_check_before_cpi`: Warns when `.invoke()` or `.invoke_signed()` is called without program address verification.

#### Security and robustness improvements

**Critical fixes:**

- `discriminator_from_bytes` returns `Err` instead of panicking when input is shorter than discriminator size.
- `matches_discriminator` returns `false` instead of panicking on short input.
- `as_account` and `as_account_mut` check `data_len()` before creating raw-parts slices.
- `parse_instruction` validates data length before calling `discriminator_from_bytes`.

**Security improvements:**

- `close_account` now zeroes account data via `resize(0)` before closing.
- Added checked token cast methods: `as_checked_token_mint()`, `as_checked_token_account()`, `as_checked_token_2022_mint()`, `as_checked_token_2022_account()`.
- Deprecated `find_program_address` in favor of `try_find_program_address` which returns `Option` instead of panicking.

**New error variants:** `DataTooShort`, `InvalidAccountSize`, `InvalidTokenOwner`, `SeedsTooMany`.

**New Pod types:** `PodI32`, `PodI128`.

### Fixes

- `close_with_recipient()` uses `checked_add` for lamport arithmetic instead of unchecked addition.
- Fixed `write_discriminator` to correctly slice the destination buffer to `Self::BYTES` before copying.
- Replaced duplicate `AccountValidation` trait implementations for SPL token types with a single `impl_account_validation!` macro.
- Fixed inverted logic in `assert_mut()` method generated by the `#[account]` macro.
- Fixed `assert_seeds()` inverted logic -- previously returned `Ok` when the account key did _not_ match the derived PDA.
- Fixed `send()` never writing back lamports -- results were computed but discarded.
- Fixed typo "recipent" to "recipient" in `send()` error log.
- Enabled `solana-address` `curve25519` feature for PDA helpers in host builds.
- Added missing `AccountValidation` implementations for token mint/account types.
- Hardened `IntoDiscriminator` primitive implementations for short input slices.
- Lamport send/close helpers now reject same-account recipients and enforce writable preconditions.

### Notes

#### Example programs

Add three example programs ported from `solana-developers/program-examples`:

- **`hello_solana`** -- Minimal program showing basic pina structure.
- **`counter_program`** -- PDA-based account state management.
- **`transfer_sol`** -- Two SOL transfer methods: CPI and direct lamport manipulation.

#### Anchor parity examples

Added sequential Anchor parity examples: `anchor_declare_id`, `anchor_declare_program`, `anchor_duplicate_mutable_accounts`, `anchor_errors`, `anchor_events`, `anchor_floats`, `anchor_system_accounts`, `anchor_sysvars`, `anchor_realloc`. Extended `examples/escrow_program` with parity-focused tests.

Added Codama IDL fixtures for all `anchor_*` example programs and IDL verification tests.

### Documentation

- Add comprehensive security guide with 11 sealevel-attacks categories.
- Added comprehensive documentation to core traits and modules.
- Added crate-level doc comments to `pina`, `pina_sdk_ids`, and escrow example.
- Documented all public traits and their methods.
- Added `SAFETY`, `SECURITY`, and `TODO` comments throughout codebase.
- Rewritten `readme.md` with comprehensive documentation for pinocchio 0.10.x API.

#### `pina_cli` initial release

Add the `pina_cli` crate for automatic Codama IDL generation from Pina program source code. Provides both a library API (`generate_idl()`) and a CLI binary (`pina`) with subcommands for IDL generation. Add automated release workflow for pina CLI binary distribution across 9 target platforms.

## 0.2.0 (2025-12-13)

### Breaking Changes

- Increase Rust MSRV to `1.86.0` and `edition` to `2024`.

### Fixes

- Ensure `pinocchio_log::logger::Logger` export is behind `logs` feature flag.

## 0.1.1 (2025-11-08)

### Fixes

- Tidy unused code and uncaptured errors.
- Add crate descriptions for publishing.

## 0.1.0 (2025-11-08)

### Breaking Changes

#### Initial release

The initial release of the `pina` libraries: `pina`, `pina_macros`, `pina_sdk_ids`.
