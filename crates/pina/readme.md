# `pina`

<p align="center">
	<img
		src="https://raw.githubusercontent.com/pina-rs/pina/main/.github/assets/logo.png"
		alt="Pina: a pineapple made from interlocking ribbons"
		width="140"
	>
</p>

<!-- {=cratePinaOverview} -->

`pina` is a `no_std`, allocation-free Solana smart contract framework built on `pinocchio` and `pinapod`. It provides discriminator-first zero-copy account, instruction, and event layouts, `!Copy` capability handles (`ReadonlyAccount`, `WritableAccount`, `SignerAccount`, `WritableSignerAccount`, `ReadonlyAccounts`, `WritableAccounts`), composable validation chains, borrow-guarded typed account loaders, default-zeroing `close_with_recipient` / `close_account_typed` helpers, typed CPI builders, framework-managed ABI migrations, top-level-by-default `InstructionsView` introspection, and opt-in typestate token (`TokenProgramHandle` + Token-2022 extension policies), validation, Ed25519, SHA-512, and post-quantum verification modules.

<!-- {/cratePinaOverview} -->

<!-- {=crateReadmeBadgeRow:"pina"} -->

<p align="center">
	<a href="https://crates.io/crates/pina"><img alt="Crates.io" src="https://img.shields.io/badge/crates.io-pina-orange?logo=rust&style=flat-square"></a>
	<a href="https://docs.rs/pina/"><img alt="Docs.rs" src="https://img.shields.io/badge/docs.rs-pina-1f425f?logo=docs.rs&style=flat-square"></a>
	<a href="https://github.com/pina-rs/pina/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/pina-rs/pina/ci.yml?label=CI&logo=githubactions&style=flat-square"></a>
	<a href="https://codecov.io/gh/pina-rs/pina"><img alt="Coverage" src="https://img.shields.io/codecov/c/github/pina-rs/pina?label=coverage&logo=codecov&style=flat-square"></a>
	<a href="https://opensource.org/license/apache-2.0"><img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-blue?logo=apache&style=flat-square"></a>
</p>

<!-- {/crateReadmeBadgeRow} -->

## Installation

```bash
cargo add pina
```

Enable optional features as needed:

```bash
cargo add pina --features token,compact,account-resize
```

## What this crate includes

- Entrypoint macros (`dispatch_entrypoint!`, `nostd_entrypoint!`, `nostd_entrypoint_alloc!`, plus `*_legacy!` pre-SIMD-0449 fallbacks) for `no_std` Solana program dispatch.
- `#[account]`, `#[instruction]`, `#[event]`, `#[error]`, `#[discriminator]`, `#[pda]`, and `#[derive(Accounts)]` via the default `derive` feature.
- Zero-cost `!Copy` capability handles (`ReadonlyAccount`, `WritableAccount`, `SignerAccount`, `WritableSignerAccount`, `ReadonlyAccounts`, `WritableAccounts`) and chainable `AccountView` validation (`assert_signer`, `assert_writable`, `assert_owner`, PDA checks, sysvar checks, and more).
- Zero-copy POD wrappers (`PodU*`, `PodI*`, `PodBool`) and bounded `String<N>`, `Vec<T, N>`, and `Option<T>` schemas via `pinapod`.
- Typed account creation, reallocation, default-zeroing closure (`close_with_recipient`, `close_account_typed` with `#[account(..., non_closable)]`), and SPL Token / Token-2022 (`TokenProgramHandle` + typestate extension policies) / ATA / Memo CPI builders.
- Opt-in declarative validation (`validation`), native `sha512` / `ed25519`, top-level-by-default transaction `introspection` (`InstructionsView`), and post-quantum verifiers (`quantum*`).

## Fixed accounts

An ordinary `#[account]` reserves every field's full capacity:

```rust
#[account(discriminator = AccountType)]
pub struct Profile {
	pub authority: Address,
	pub name: String<32>,
	pub scores: Vec<u64, 8>,
	pub delegate: Option<Address>,
	pub note: Option<String<64>>,
}
```

PinaPod initializes the complete fixed representation and validates active nested values before a loader returns `ProfileZc`. Use `PodString<N, PFX>` or `PodVec<T, N, PFX>` when a layout needs an explicit `1`, `2`, `4`, or `8` byte prefix.

Typed fixed-account creation uses `invoke::<T>()` when the discriminator plus otherwise zeroed fields is valid. Use `invoke_with::<T>(initialize)` to configure `&mut T::Zc` before final validation. The signed equivalents are `invoke_signed` and `invoke_signed_with`.

Fixed accounts declared with `#[pda(bump = ...)]` also generate `load_pda` / `load_pda_mut` (stored-bump derivation) and `load_checked_pda` / `load_checked_pda_mut` (canonical-bump search). Prefer these when a handler needs a typed guard: they check the account boundary and PDA address in one pass. For other fixed accounts, prefer `as_account` or `as_account_mut`. Reserve `assert_type` for validation-only paths that do not need typed fields, and do not call it before a typed loader. Accounts implement `ClosableAccount` by default for `close_account_typed::<T>` (which zeroes bytes before closing); mark permanent accounts `#[account(..., non_closable)]` to reject typed closing at compile time.

## Compact accounts

<!-- {=compactAccountQuickstart} -->

Compact mode stores a fixed header followed by one or more bounded tails. Enable `compact` for the schema and checked loaders. Enable `account-resize` to apply a patch and adjust rent in one operation:

```toml
[dependencies]
pina = { version = "0.27.0", features = ["compact", "account-resize"] }
```

The `compact` feature also enables `derive`. Declare fixed fields first, then the compact tails. `String<N>` uses a one-byte length prefix, and `Vec<T, N>` uses a two-byte length prefix. Use `PodString<N, PFX>` or `PodVec<T, N, PFX>` when the schema needs an explicit prefix width. `PFX` is a byte count and must be `1`, `2`, `4`, or `8`.

```rust
#[account(discriminator = AccountType, compact)]
pub struct Journal {
	pub bump: u8,
	pub authority: Address,
	pub revision: u32,
	pub featured_entry: Option<u64>,
	pub title: String<24>,
	pub entries: Vec<u64, 8>,
	pub markers: PodVec<u8, 8, 8>,
	pub note: Option<String<64>>,
}
```

The compact grammar accepts these tail forms:

- `String<N>`
- `Vec<T, N>` where `T` has a fixed PinaPod representation (including `#[pod]` structs and unit enums)
- `Option<T>` where `T` has a fixed PinaPod representation (including `#[pod]` structs and unit enums)
- `Option<String<N>>`
- `Option<Vec<T, N>>` where `T` has a fixed PinaPod representation (including `#[pod]` structs and unit enums)
- `Vec<String<M>, N>`

`Option<T>` for fixed `T` stays in the header (as do direct `#[pod]` structs, unit enums, and `[T; N]` arrays). The other forms use tail storage. On a generated `*Patch`, inline header setters accept native `#[pod]` values while compact `replace_<tail>` setters for `Vec<T, N>` take slices of `T`'s PinaPod storage representation (for example `&[PodU64]` for `Vec<u64, N>`, `&[u8]` for `Vec<u8, N>`, or `&[FeeTierZc::from(tier)]` for `#[pod]` types). A compact schema can contain several tails, but it cannot place a fixed field after the first tail. The macro rejects unsupported nesting and prints the accepted forms in its error.

`N` and `M` accept an integer literal or a `const` item, so a bound declared once is reused everywhere it appears. Fixed `[T; N]` fields and instruction arguments accept the same forms. A constant may be written in terms of other constants and may live in any module of the crate. Pina resolves it during expansion and records the number, so the generated constants, the ABI manifest, and the Codama IDL are identical to the literal spelling:

```rust
const MAX_MEMBERS: usize = 24;

#[account(discriminator = AccountType, compact)]
pub struct Roster {
	pub bump: u8,
	pub slots: [u8; MAX_MEMBERS],
	pub members: Vec<Address, MAX_MEMBERS>,
}
```

A capacity Pina cannot evaluate fails the build with a diagnostic naming the expression, rather than reaching the ABI layer as a name it cannot size. An associated constant such as `Bounds::MAX_MEMBERS` is not resolved: declare the bound as a `const` item at the crate root or in a module.

The macro generates `JournalHeader`, `JournalRef`, and `JournalPatch`. It also generates `HEADER_SIZE`, `MIN_SIZE`, `MAX_SIZE`, checked reads, initialization, projected-size calculation, and atomic updates. `MIN_SIZE` equals `HEADER_SIZE`. Tail prefixes live in the header except for a present `Option<String<N>>` or `Option<Vec<T, N>>`, whose payload retains its own prefix. Each active element of `Vec<String<M>, N>` occupies the fixed `String<M>` footprint, although each string keeps its own logical length.

Pina uses PinaPod for validated alignment-one storage. PinaPod initializes inactive collection capacity and validates each active nested value before Pina returns safe access.

When a compact account also declares `#[pda(..., bump = bump)]`, the macro generates two closure-scoped loaders that differ in how they treat the canonical bump. `Type::with_stored_bump_pda` derives one address from the stored bump, so it checks owner, compact data, and the stored-bump PDA address while one runtime borrow remains active. `Type::with_checked_pda` searches the seeds for the canonical bump instead, which additionally rejects an account at any other address and a stored bump that is not canonical. That search makes it the only compact loader that rejects a shadow account created at a noncanonical bump, and it costs more compute than the single derivation `with_stored_bump_pda` performs.

<!-- {/compactAccountQuickstart} -->

<!-- {=compactAccountResizeOrdering} -->

Apply all compact changes through one patch:

```rust
UpdateResizableAccount {
	account: self.journal,
	rent_account: self.authority,
	program_id: &ID,
	patch: JournalPatch::new()
		.revision(next_revision)
		.replace_entries(&entries)
		.note(Some("Updated")),
}
.invoke::<Journal>()?;
```

`UpdateResizableAccount` preflights the patch's structural representation and calculates the final encoded length before it changes the account. It grows the allocation before applying a longer representation. For a shorter representation, it applies the patch before shrinking the allocation. If the allocation stays the same size, the builder skips the resize. It adjusts the rent balance through `rent_account` and clears bytes removed by the patch. A structural or size preflight failure leaves account data and lamports unchanged.

With the `validation` feature, Pina checks application rules on the completed compact representation after applying the patch. Always propagate an update error with `?`; Solana transaction rollback is what restores the previous bytes and any rent moved earlier in the instruction.

Use `invoke_signed::<Journal>(signers)` when `rent_account` is a PDA that must sign the system transfer used for growth. The patch and resize ordering stay the same.

The `rent_account` field has the same meaning across `UpdateResizableAccount`, `ReallocAccount`, `ReallocAccountZeroed`, and `ReallocCompactAccount`: it funds growth and receives a shrink refund. The lower-level builders take an explicit `target_size`; the high-level builder derives it from the patch.

The generated patch owns the update plan, so callers do not coordinate `set_*`, `commit`, and `ReallocCompactAccount`. Use `Journal::with_stored_bump_pda` to read a stored-bump compact PDA without a separate `assert_compact_type` or `assert_seeds` pass, and end the closure before invoking `UpdateResizableAccount`. `ReadonlyAccount` and `WritableAccount` expose `with_compact_account` and `update_compact_account` directly; when passing capability handles to `UpdateResizableAccount`, `ReallocCompactAccount`, or `Type::with_*_pda`, bridge explicitly with `.into_unchecked_account_view_mut()` or `.as_unchecked_account_view()`.

<!-- {/compactAccountResizeOrdering} -->

See [`examples/compact_accounts_program`](https://github.com/pina-rs/pina/tree/main/examples/compact_accounts_program) for a complete lifecycle with unit and Surfpool coverage.

`CreateCompactProgramAccount::invoke` accepts a generated patch such as `JournalPatch::new()`. Use `invoke_with_bump` to construct the patch from the derived canonical bump. `CreateCompactProgramAccountWithBump` retains a `patch` field and rejects a supplied bump that is not canonical.

## Token account loaders

Enable the `token` feature to load SPL Token and Token-2022 state. Prefer `TokenProgramHandle` when an instruction both loads token accounts and invokes token CPIs — it verifies once that the token program account is executable and matches an allowed canonical program ID, then scopes loads and CPIs (`transfer`, `transfer_checked`, `mint_to`, `burn`, `close_account`) to that program:

```rust
use pina::token::TokenProgramHandle;

let token_program = TokenProgramHandle::verify_readonly(
	&self.token_program,
	&[token::ID, token_2022::ID],
)?;
let mint = token_program
	.load_mint(self.mint.as_unchecked_account_view())?
	.assert_no_extensions()?;
let vault = token_program
	.load_associated_token_account(
		self.vault.as_unchecked_account_view(),
		self.authority.address(),
		self.mint.address(),
	)?
	.assert_ata_default_extensions()?;
```

Direct `AsTokenAccount` loaders are also implemented on `AccountView`, `ReadonlyAccount`, and `WritableAccount`. Original SPL Token loaders (`as_token_mint`, `as_token_account`) return a direct `Ref` guard. Token-2022 and multi-program loaders (`as_token_2022_mint`, `as_token_2022_account`, `as_token_mint_for_program`, `as_token_account_for_program`, `as_associated_token_account`, and `TokenProgramHandle::load_*`) return `#[must_use]` typestate guards (`UncheckedToken2022*Ref` / `UncheckedToken*Ref`) whose fields cannot be read until you declare an explicit extension policy:

```rust
use pina::token_2022::state::ExtensionType;

let spl_mint = mint.as_token_mint()?;
let spl_account = account.as_token_account()?;
let token_2022_mint = mint_2022
	.as_token_2022_mint()?
	.assert_extensions_allowed(&[ExtensionType::MintCloseAuthority])?;
let token_2022_account = account_2022
	.as_token_2022_account()?
	.assert_ata_default_extensions()?;
```

Available extension-policy transitions are `.assert_no_extensions()?`, `.assert_ata_default_extensions()?` (for token accounts/ATAs, permitting `ImmutableOwner`), `.assert_extensions_allowed(&[...])?`, and `.allow_any_extensions()`. Both `load_associated_token_account` and `as_associated_token_account` verify the runtime owner, derived ATA address, stored wallet, and stored mint before returning the guard; use `assert_associated_token_address()` only on validation-only paths that do not need token data.

## Introspection and safe account closure

Open the Instructions sysvar through `InstructionsView::try_from_readonly` (or `try_from_account`) so top-level execution (`stack_height == 1`) is enforced by default and CPI callers cannot spoof companion instructions. Close program accounts with `close_with_recipient` (which zeroes account bytes by default) or `close_account_typed::<T>`, which rejects `#[account(..., non_closable)]` schemas at compile time:

```rust
let instructions =
	pina::introspection::InstructionsView::try_from_readonly(&self.instructions)?;
instructions.assert_preceding_program_id(&expected_verifier_id)?;

escrow.close_account_typed::<EscrowState>(&ID, &mut recipient)?;
```

## Feature flags

<!-- {=pinaFeatureFlags} -->

| Feature                        | Default | Description                                                                                    |
| ------------------------------ | ------- | ---------------------------------------------------------------------------------------------- |
| `derive`                       | Yes     | Enables proc macros (`#[pod]`, `#[account]`, `#[instruction]`, `#[event]`, `#[pda]`, etc.)     |
| `logs`                         | Yes     | Enables static, allocation-free on-chain logging via `solana-program-log`                      |
| `verbose-logs`                 | No      | Adds formatted diagnostics and `file:line:column` caller locations (implies `logs`)            |
| `alloc`                        | No      | Enables the heap allocator and `nostd_entrypoint_alloc!`                                       |
| `compact`                      | No      | Enables compact schemas, checked loaders, and typed patch APIs (implies `derive`)              |
| `floats`                       | No      | Enables IEEE-754 `f32`/`f64` schema fields via `PodF32`/`PodF64` (implies `derive`)            |
| `fixed`                        | No      | Enables fixed-point `FixedI*`/`FixedU*` schema fields via `pina::fixed` (`derive`)             |
| `validation`                   | No      | Enables declarative, allocation-free `#[pina(validate(...))]` rules (`derive`)                 |
| `token`                        | No      | Enables SPL Token, Token-2022, and Associated Token Account helpers                            |
| `memo`                         | No      | Enables SPL Memo program CPI helpers via `pina::memo`                                          |
| `account-resize`               | No      | Enables account reallocation, compact resize builders, and the `Migrate` route                 |
| `create-account-allow-prefund` | No      | Uses a single-CPI PDA creation sequence requiring SIMD-0312                                    |
| `const-rent`                   | No      | Exposes `default_rent()` and `minimum_balance_const()` using fixed compile-time rent constants |
| `sha512`                       | No      | Enables native SHA-512 hashing via `pina::sha512` (`sol_sha512`, SIMD-0512)                    |
| `ed25519`                      | No      | Enables strict in-program Ed25519 verification via `pina::ed25519` (implies `sha512`)          |
| `quantum`                      | No      | Enables `pina::quantum` post-quantum identity, staging, and `Keccak-f[1600]`                   |
| `quantum-winternitz`           | No      | Enables `WinternitzVerifier` (DKKW25 one-time signatures, implies `quantum`)                   |
| `quantum-xmss`                 | No      | Enables `XmssVerifier` (256-leaf stateful XMSS signatures, implies `quantum`)                  |
| `quantum-falcon`               | No      | Enables `Falcon512Verifier` and `Falcon512PreparedVerifier` (implies `quantum`)                |
| `quantum-mldsa`                | No      | Enables `MlDsa44Verifier` and `MlDsa44PreparedVerifier` (implies `quantum`)                    |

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
- `token` enables `pina::token`, `pina::token_2022`, `pina::associated_token_account`, `TokenProgramHandle`, typestate `UncheckedTokenMintRef` / `UncheckedTokenAccountRef` / `UncheckedToken2022MintRef` / `UncheckedToken2022AccountRef` loaders that require an explicit Token-2022 extension policy before reading `TokenMintRef` / `TokenAccountRef` fields, and `reconcile_debit` / `reconcile_credit_at_most`.
- `memo` is separate from `token`, so memo CPI support can be enabled without pulling in the token helper surface.
- `account-resize` enables `ReallocAccount`, `ReallocAccountZeroed`, `MigrateAccount`, `MigrateContext`, and the reserved `Migrate` route. Pair it with `compact` for `UpdateResizableAccount`, `ReallocCompactAccount`, and the compact creation builders. Close helpers (`close_with_recipient`, `CloseAccount`, `close_account_zeroed`, `close_account_typed`) zero account data in-place by default without implicitly resizing; only raw `AccountView::close_without_zeroing` and `AccountView::close()` skip zeroing.
- `create-account-allow-prefund` enables single-CPI PDA creation for empty and pre-funded targets on clusters with SIMD-0312 activated. It reduces deployed size at a small initialization CU cost; explicit `invoke_fresh_with` methods always use `CreateAccount` and reject pre-funded targets.
- `const-rent` is purely additive: it exposes `default_rent()` and `minimum_balance_const()` using Pinocchio's compile-time `(128 + space) * 6_960` formula to skip the `sol_get_sysvar` call (~100 CU). It never alters default `invoke*` paths; call `Rent::get()?` once per instruction and pass `&rent` to `*_with_rent` when live cluster rent is required.
- `sha512` enables `pina::sha512` (`hash`, `hashv`), backed by Solana's native `sol_sha512` syscall (SIMD-0512) on SBF with zero extra SBF dependencies and `sha2` on host targets.
- `ed25519` enables `pina::ed25519` (`verify`, `verify_slices`, `is_valid`, `is_valid_slices`) for strict, allocation-free RFC 8032 in-program Ed25519 verification via `sol_sha512` + `sol_curve_multiscalar_mul` (~3.8–4.6k CU per signature) without relying on the Ed25519 precompile or `Instructions` sysvar introspection. It implies `sha512`.
- `quantum` is strictly opt-in so non-quantum programs pay zero binary size or compute cost. Enable only the verifier sub-features (`quantum-winternitz`, `quantum-xmss`, `quantum-falcon`, `quantum-mldsa`) your program verifies on-chain; pair with `account-resize` when staging `> 10 KiB` prepared verifying keys via `CreateStagedProgramAccount` and `GrowStagedProgramAccount`.

<!-- {/pinaFeatureSelectionTips} -->

## Minimal program skeleton

```rust
#![no_std]

use pina::*;

declare_id!("YourProgramId11111111111111111111111111111111");

#[discriminator(entrypoint)]
pub enum Instruction {
	Initialize = 0,
}

#[instruction(discriminator = Instruction, variant = Initialize)]
pub struct InitializeInstruction {}

#[derive(Accounts)]
pub struct InitializeAccounts<'a> {
	pub authority: SignerAccount<'a>,
}

impl<'a> ProcessAccountInfos<'a> for InitializeAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = InitializeInstruction::try_from_bytes(data)?;
		Ok(())
	}
}

dispatch_entrypoint!(Instruction);
```

## PDAs, accounts, and validation in practice

`examples/counter_program` wires the full loop: discriminator-first instructions, a PDA-seeded account, and checked zero-copy mutation. Using capability handles enforces signer and writability privileges at parse time:

```rust
#[account(discriminator = CounterAccountType)]
#[pda(seeds = [SEED_COUNTER, authority: Address], bump = bump)]
pub struct CounterState {
	pub bump: u8,
	pub count: u64,
}

#[derive(Accounts, Debug)]
pub struct IncrementAccounts<'a> {
	pub authority: SignerAccount<'a>,
	pub counter: WritableAccount<'a>,
}

impl<'a> ProcessAccountInfos<'a> for IncrementAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = IncrementInstruction::try_from_bytes(data)?;

		let mut counter = CounterState::load_pda_mut(
			self.counter.into_unchecked_account_view_mut(),
			self.authority.address(),
			&ID,
		)?;
		let next = counter
			.count
			.get()
			.checked_add(1)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		counter.count.set(next);

		Ok(())
	}
}
```

For the complete program — `CreateProgramAccountWithUncheckedBump`, `dispatch_entrypoint!`, `log!`, and isolated Surfpool tests — see [`examples/counter_program`](https://github.com/pina-rs/pina/tree/main/examples/counter_program).

## Instruction authoring tips

<!-- {=pinaInstructionAuthoringTips} -->

- Use `#[discriminator(entrypoint)]` + `dispatch_entrypoint!(Instruction)` for the leanest dispatch-first entrypoint; when writing a manual entrypoint, accept `&mut [AccountView]` and dispatch with `Accounts::try_from((program_id, accounts))?.process(data)`.
- Prefer Pina's `!Copy` capability handles in `#[derive(Accounts)]`: `ReadonlyAccount<'a>`, `WritableAccount<'a>`, `SignerAccount<'a>`, `WritableSignerAccount<'a>` (plus `Option<...>` forms), and `ReadonlyAccounts<'a>` / `WritableAccounts<'a>` for `#[pina(remaining)]`. They enforce read-only, writable, and signer privileges at construction with zero CU overhead and feed `pina idl` directly.
- Capability handles expose `as_account*`, `with_compact_account`, `update_compact_account`, `send_owned`, `close_with_recipient`, `close_account_typed`, `AsTokenAccount`, and `AccountInfoValidation` directly. When calling APIs that take `&AccountView` or `&mut AccountView` — such as `#[pda]` loaders (`load_pda*`, `load_checked_pda*`, `with_*_pda`), `Create*ProgramAccount*`, `UpdateResizableAccount`, `Realloc*`, or `TokenProgramHandle::transfer*` — bridge explicitly with `.as_unchecked_account_view()` or `.into_unchecked_account_view_mut()`. Raw `&'a AccountView` / `&'a mut AccountView` fields remain supported (`&mut AccountView` enforces writability; use `assert_writable()` or `#[pina(validate(writable))]` only when a shared `&AccountView` must arrive writable).
- `as_account()` / `as_account_mut()` return `Ref<T>` / `RefMut<T>` borrow guards (`LoadedAccount` / `LoadedAccountMut`). Copy out the fields you need and `drop(...)` the guard before CPIs or later mutable borrows.
- Prefer generated `load_pda*` (or `load_checked_pda*` for untrusted account selection) for stored-bump fixed PDAs, then `as_account*` for other fixed accounts. Reserve `assert_type` for validation-only paths; never call it before a typed loader.
- Keep validation chains direct inside `process(self, ...)` or declarative via `#[pina(validate(...))]` (note that `#[pina(validate(signer))]` on `SignerAccount` / `WritableSignerAccount` and `#[pina(validate(writable))]` on `WritableAccount` / `WritableSignerAccount` are compile-time redundant-rule errors). That makes audits easier and gives `pina idl` the clearest signal for signer, writable, PDA, and default-account inference.

<!-- {/pinaInstructionAuthoringTips} -->

## Related crates

- [`pina_macros`](https://docs.rs/pina_macros): proc-macro implementations for the attributes and derives re-exported by `pina`.
- [`pina_cli`](https://docs.rs/pina_cli): CLI and library for building, linting, profiling, migrating, testing, and generating Codama IDLs and clients.
- [`pina_sdk_ids`](https://docs.rs/pina_sdk_ids): `no_std` Solana program and sysvar ID constants.
- [`pina_test`](https://docs.rs/pina_test): isolated Surfpool integration test harness.

## Documentation

Read the complete framework guide at [pina.rs](https://pina.rs/), or run `pina docs` / `pina skill` from the CLI for offline reference and agent guidance.
