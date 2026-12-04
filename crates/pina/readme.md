# `pina`

<p align="center">
	<img
		src="https://raw.githubusercontent.com/pina-rs/pina/main/.github/assets/logo.png"
		alt="Pina: a pineapple made from interlocking ribbons"
		width="140"
	>
</p>

<br>

Core runtime crate for building Solana programs on top of [`pinocchio`](https://github.com/anza-xyz/pinocchio).

It provides zero-copy account loaders, discriminator-aware account/instruction/event modeling, account validation traits, and `no_std` entrypoint helpers.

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

<br>

```bash
cargo add pina
```

Enable optional token helpers:

```bash
cargo add pina --features token
```

## What This Crate Includes

<br>

- `nostd_entrypoint!` for `no_std` Solana entrypoint wiring.
- `#[account]`, `#[instruction]`, `#[event]`, `#[error]`, `#[discriminator]`, and `#[derive(Accounts)]` integration via the default `derive` feature.
- Validation chains on `AccountView` (`assert_signer`, `assert_writable`, `assert_owner`, PDA checks, sysvar checks, and more).
- Zero-copy POD wrappers (`PodU*`, `PodI*`, `PodBool`) for stable on-chain layouts.
- Bounded `String`, `Vec`, and `Option` fields in fixed or compact schemas.
- CPI helpers for system/token operations.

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

Fixed accounts declared with `#[pda(bump = ...)]` also generate `load_pda` and `load_pda_mut`. Prefer these when a handler needs a typed guard: they check the account boundary and stored-bump PDA address in one pass. For other fixed accounts, prefer `as_account` or `as_account_mut`. Reserve `assert_type` for validation-only paths that do not need typed fields, and do not call it before a typed loader.

## Compact accounts

<br>

<!-- {=compactAccountQuickstart} -->

Compact mode stores a fixed header followed by one or more bounded tails. Enable `compact` for the schema and checked loaders. Enable `account-resize` to apply a patch and adjust rent in one operation:

```toml
[dependencies]
pina = { version = "...", features = ["compact", "account-resize"] }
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
- `Vec<T, N>` where `T` has a fixed PinaPod representation
- `Option<T>` where `T` has a fixed PinaPod representation
- `Option<String<N>>`
- `Option<Vec<T, N>>` where `T` has a fixed PinaPod representation
- `Vec<String<M>, N>`

`Option<T>` for fixed `T` stays in the header. The other forms use tail storage. A compact schema can contain several tails, but it cannot place a fixed field after the first tail. The macro rejects unsupported nesting and prints the accepted forms in its error.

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

The generated patch owns the update plan, so callers do not coordinate `set_*`, `commit`, and `ReallocCompactAccount`. Use `Journal::with_stored_bump_pda` to read a stored-bump compact PDA without a separate `assert_compact_type` or `assert_seeds` pass. End the closure before invoking `UpdateResizableAccount`.

<!-- {/compactAccountResizeOrdering} -->

See `examples/compact_accounts_program` for a complete lifecycle with unit and Surfpool coverage.

`CreateCompactProgramAccount::invoke` accepts a generated patch such as `JournalPatch::new()`. Use `invoke_with_bump` to construct the patch from the derived canonical bump. `CreateCompactProgramAccountWithBump` retains a `patch` field and rejects a supplied bump that is not canonical.

## Token account loaders

Enable the `token` feature to load SPL Token and Token-2022 state. The loader name selects the canonical owner that Pina requires:

```rust
let legacy_mint = mint.as_token_mint()?;
let legacy_account = account.as_token_account()?;
let token_2022_mint = mint_2022.as_token_2022_mint()?;
let token_2022_account = account_2022.as_token_2022_account()?;
```

Use `as_token_mint_for_program()` and `as_token_account_for_program()` when the instruction accepts either canonical token program at runtime. These methods reject every other program ID and require the account owner to match the selected program.

Load an existing ATA with `as_associated_token_account()`. This method verifies the runtime owner, derived ATA address, stored wallet, and stored mint before returning a guard-backed token view. Use `assert_associated_token_address()` only when a validation-only path does not need token data.

## Feature Flags

<br>

<!-- {=pinaFeatureFlags} -->

| Feature                        | Default | Description                                                                         |
| ------------------------------ | ------- | ----------------------------------------------------------------------------------- |
| `derive`                       | Yes     | Enables proc macros (`#[account]`, `#[instruction]`, etc.)                          |
| `logs`                         | Yes     | Enables static on-chain logging via `solana-program-log`                            |
| `verbose-logs`                 | No      | Adds formatted diagnostics and caller locations                                     |
| `compact`                      | No      | Enables compact schemas, checked loaders, and typed APIs                            |
| `floats`                       | No      | Enables `f32`/`f64` schema fields                                                   |
| `fixed`                        | No      | Enables fixed-point `FixedI*`/`FixedU*` schema fields                               |
| `validation`                   | No      | Enables declarative, allocation-free application validation                         |
| `token`                        | No      | Enables SPL token / token-2022 helpers and ATA utilities                            |
| `memo`                         | No      | Enables memo program helpers via `pina::memo`                                       |
| `account-resize`               | No      | Enables raw account reallocation and safe Pinocchio resizing                        |
| `create-account-allow-prefund` | No      | Uses a smaller creation sequence requiring SIMD-0312                                |
| `sha512`                       | No      | Enables native SHA-512 hashing via `pina::sha512` (SIMD-0512)                       |
| `ed25519`                      | No      | Enables strict in-program Ed25519 verification via `pina::ed25519`                  |
| `quantum`                      | No      | Enables `pina::quantum` post-quantum identity, staging, and Keccak-p1600 primitives |
| `quantum-winternitz`           | No      | Enables `WinternitzVerifier` (DKKW25 one-time signatures, implies `quantum`)        |
| `quantum-xmss`                 | No      | Enables `XmssVerifier` (256-leaf stateful XMSS signatures, implies `quantum`)       |
| `quantum-falcon`               | No      | Enables `Falcon512Verifier` and `Falcon512PreparedVerifier` (implies `quantum`)     |
| `quantum-mldsa`                | No      | Enables `MlDsa44Verifier` and `MlDsa44PreparedVerifier` (implies `quantum`)         |

<!-- {/pinaFeatureFlags} -->

## Feature selection tips

<br>

<!-- {=pinaFeatureSelectionTips} -->

- `derive` is the normal choice for program crates; disable it only when you want the low-level runtime traits without the proc macros.
- `compact` enables `#[account(compact)]`, `#[instruction(..., compact)]`, `PinaCompactAccount`, `PinaCompactInstruction`, generated patch types, checked compact loaders, and `pina::String` and `pina::Vec`. It also enables `derive`.
- `floats` enables IEEE-754 `f32` and `f64` schema fields, stored as their bit pattern through the `pina::PodF32` and `pina::PodF64` pods from `pinapod`. It also enables `derive`.
- `fixed` enables fixed-point `FixedI*<Frac>` and `FixedU*<Frac>` schema fields from the pinned `fixed` crate, which Pina re-exports as `pina::fixed`. It also enables `derive`.
- `validation` enables `PinaValidate` and `#[pina(validate(...))]` rules on accounts, instructions, events, and derived account lists. It also enables `derive`.
- `logs` is useful during **initial development and debugging**, testing, and audits. It logs a fixed message on each failure path without linking `core::fmt`. Disable it when you want the smallest possible binary or completely silent runtime failures.
- `verbose-logs` adds formatted diagnostics and `file:line:column` caller locations to failure paths. Formatting pulls `core::fmt` into the deployed binary — roughly 2 KB on a hello world and 12 KB on a counter — so treat it as a debugging feature and leave it off for production deploys. See [Program size](./program-size.md).
- `token` enables `pina::token`, `pina::token_2022`, `pina::associated_token_account`, and the `TokenAccount` compatibility aliases over the upstream renamed account types.
- `memo` is separate from `token`, so memo CPI support can be enabled without pulling in the token helper surface.
- `account-resize` enables `ReallocAccount` and `ReallocAccountZeroed`. Enable it together with `compact` for `UpdateResizableAccount`, `ReallocCompactAccount`, and the compact creation builders. Close helpers still do not implicitly resize or zero account data.
- `create-account-allow-prefund` enables one-CPI PDA creation for empty and pre-funded targets. Enable it only on clusters with SIMD-0312 activated. It reduces deployed size at a small initialization CU cost; default builds retain the legacy creation sequence. Explicit `invoke_fresh_with` methods always use `CreateAccount` and reject pre-funded targets.
- `sha512` enables `pina::sha512` (`hash`, `hashv`), backed by Solana's native `sol_sha512` syscall (SIMD-0512) on SBF with zero extra SBF dependencies and `sha2` on host targets.
- `ed25519` enables `pina::ed25519` (`verify`, `verify_slices`, `is_valid`, `is_valid_slices`) for strict, allocation-free in-program Ed25519 verification via `sol_sha512` + `sol_curve_multiscalar_mul` (~3.8–4.6k CU per signature) without relying on the Ed25519 precompile or `Instructions` sysvar introspection. It implies `sha512`.
- `quantum` is strictly opt-in so non-quantum programs pay zero binary size or compute cost. Enable only the verifier sub-features (`quantum-winternitz`, `quantum-xmss`, `quantum-falcon`, `quantum-mldsa`) your program verifies on-chain; pair with `account-resize` when staging `> 10 KiB` prepared verifying keys via `CreateStagedProgramAccount` and `GrowStagedProgramAccount`.

<!-- {/pinaFeatureSelectionTips} -->

## Minimal Program Skeleton

<br>

```rust
#![no_std]

use pina::*;

declare_id!("YourProgramId11111111111111111111111111111111");

#[discriminator]
pub enum Instruction {
	Initialize = 0,
}

#[instruction(discriminator = Instruction, variant = Initialize)]
pub struct InitializeInstruction {}

nostd_entrypoint!(process_instruction);

fn process_instruction(
	program_id: &Address,
	accounts: &mut [AccountView],
	data: &[u8],
) -> ProgramResult {
	let ix: Instruction = parse_instruction(program_id, &ID, data)?;
	match ix {
		Instruction::Initialize => {
			let _ = InitializeInstruction::try_from_bytes(data)?;
			let _ = accounts;
			Ok(())
		}
	}
}
```

## PDAs, accounts, and validation in practice

`examples/counter_program` wires the full loop: discriminator-first instructions, a PDA-seeded account, and a validation chain that ends in a checked zero-copy mutation.

```rust
#[account(discriminator = CounterAccountType)]
#[pda(seeds = [SEED_COUNTER, authority: Address], bump = bump)]
pub struct CounterState {
	pub bump: u8,
	pub count: u64,
}

#[derive(Accounts, Debug)]
pub struct IncrementAccounts<'a> {
	pub authority: &'a AccountView,
	pub counter: &'a mut AccountView,
}

impl<'a> ProcessAccountInfos<'a> for IncrementAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = IncrementInstruction::try_from_bytes(data)?;

		self.authority.assert_signer()?;
		let mut counter = CounterState::load_pda_mut(self.counter, self.authority.address(), &ID)?;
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

For the complete program — `CreateProgramAccountWithBump`, `log!`, and the isolated Surfpool tests — see [`examples/counter_program`](https://github.com/pina-rs/pina/tree/main/examples/counter_program).

## Instruction authoring tips

<br>

<!-- {=pinaInstructionAuthoringTips} -->

- Entry points should accept `&mut [AccountView]` and dispatch with `Accounts::try_from((program_id, accounts))?.process(data)`.
- Use `&AccountView` for read-only accounts and `&mut AccountView` only when you need mutable loaders, direct lamport mutation, `close_*` helpers, or writable IDL inference.
- `&mut AccountView` declares and enforces a writable slot. Use `assert_writable()` or `#[pina(validate(writable))]` only when a shared `&AccountView` must arrive writable.
- `as_account()` / `as_account_mut()` return `Ref<T>` / `RefMut<T>` borrow guards. Copy out the fields you need and `drop(...)` the guard before CPIs or later mutable borrows.
- Prefer generated `load_pda*` methods for stored-bump fixed PDAs, then `as_account*` for other fixed accounts. Use `assert_type` only when no typed fields are needed; do not call it before a typed loader.
- Keep validation chains direct inside `process(self, ...)` when possible. That makes audits easier and gives `pina idl` the clearest signal for signer, writable, PDA, and default-account inference.

<!-- {/pinaInstructionAuthoringTips} -->

## Related Crates

<br>

- [`pina_macros`](https://docs.rs/pina_macros): proc-macro implementations for the attributes and derives used here.
- [`pina_cli`](https://docs.rs/pina_cli): CLI/library used to generate Codama IDLs from Pina programs.
- [`pina_sdk_ids`](https://docs.rs/pina_sdk_ids): shared Solana program/sysvar IDs.

## Codama IDLs

<br>

`pina` models are designed to be extracted into Codama IDLs through `pina_cli`.

```bash
pina idl --path ./my_program --output ./idls/my_program.json
```

From there you can generate JS clients with Codama renderers, or Pina-style Rust clients using this repository's `pina_codama_renderer` tool.
