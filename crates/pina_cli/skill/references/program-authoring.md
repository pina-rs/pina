# Program Authoring

## Canonical program skeleton

Start every new program or instruction from this compiling pattern (`#![no_std]`, `declare_id!`, `#[discriminator(entrypoint)]`, `dispatch_entrypoint!`, `#[account]`, `#[pda]`, and capability handles). Note that `#[pina(validate(...))]` requires the `"validation"` feature on `pina` in `Cargo.toml` — add `"validation"` alongside `pina init`'s defaults (`features = ["account-resize", "logs", "derive", "validation"]`):

```rust
#![no_std]

use pina::*;

declare_id!("11111111111111111111111111111112");

const VAULT_SEED: &[u8] = b"vault";

#[discriminator(entrypoint)]
#[derive(Debug)]
pub enum VaultInstruction {
	Initialize = 0,
	Deposit = 1,
	Close = 2,
}

#[discriminator]
#[derive(Debug)]
pub enum VaultAccount {
	Vault = 1,
	AuditLog = 2,
}

#[error]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VaultError {
	InvalidAuthority = 0,
	AmountOverflow = 1,
}

#[account(discriminator = VaultAccount::Vault)]
#[pda(seeds = [VAULT_SEED, authority: Address], bump = bump)]
pub struct Vault {
	pub authority: Address,
	pub total: u64,
	pub bump: u8,
}

#[account(discriminator = VaultAccount::AuditLog, non_closable)]
pub struct AuditLog {
	pub seq: u64,
}

// Required when accounts span multiple modules or discriminator enums:
assert_unique_account_discriminators!(Vault, AuditLog);

#[instruction(discriminator = VaultInstruction::Initialize)]
pub struct InitializeInstruction {}

#[instruction(discriminator = VaultInstruction::Deposit)]
pub struct DepositInstruction {
	#[pina(validate(value >= 1))]
	pub amount: u64,
}

#[instruction(discriminator = VaultInstruction::Close)]
pub struct CloseInstruction {}

#[derive(Accounts)]
pub struct InitializeAccounts<'a> {
	pub authority: WritableSignerAccount<'a>,
	pub vault: WritableAccount<'a>,
	#[pina(validate(program = system::ID))]
	pub system_program: ReadonlyAccount<'a>,
}

#[derive(Accounts)]
pub struct DepositAccounts<'a> {
	pub authority: SignerAccount<'a>,
	pub vault: WritableAccount<'a>,
}

#[derive(Accounts)]
pub struct CloseAccounts<'a> {
	pub authority: WritableSignerAccount<'a>,
	pub vault: WritableAccount<'a>,
}

impl<'a> ProcessAccountInfos<'a> for InitializeAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = InitializeInstruction::try_from_bytes(data)?;
		let authority_key = *self.authority.address();
		let seeds = Vault::seeds(&authority_key);

		CreateProgramAccount {
			account: self.vault.into_unchecked_account_view_mut(),
			payer: self.authority.as_unchecked_account_view(),
			owner: &ID,
			seeds: &seeds.as_slices(),
		}
		.invoke_with_bump::<Vault>(|vault, bump| {
			vault.authority = authority_key;
			vault.total.set(0);
			vault.bump = bump;
			Ok(())
		})?;

		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for DepositAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = DepositInstruction::try_from_bytes(data)?;
		let authority_key = *self.authority.address();

		let mut vault = Vault::load_checked_pda_mut(
			self.vault.into_unchecked_account_view_mut(),
			&authority_key,
			&ID,
		)?;
		if vault.authority != authority_key {
			return Err(VaultError::InvalidAuthority.into());
		}

		let next = vault
			.total
			.get()
			.checked_add(args.amount.get())
			.ok_or(VaultError::AmountOverflow)?;
		vault.total.set(next);

		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for CloseAccounts<'a> {
	fn process(mut self, data: &[u8]) -> ProgramResult {
		let _ = CloseInstruction::try_from_bytes(data)?;
		let authority_key = *self.authority.address();

		{
			let vault = Vault::load_checked_pda(
				self.vault.as_unchecked_account_view(),
				&authority_key,
				&ID,
			)?;
			if vault.authority != authority_key {
				return Err(VaultError::InvalidAuthority.into());
			}
		}

		self.vault
			.close_account_typed::<Vault>(&ID, &mut self.authority)
	}
}

#[cfg(feature = "bpf-entrypoint")]
pub mod entrypoint {
	use super::*;

	dispatch_entrypoint!(VaultInstruction);
}
```

## Capability handles and interop rules

Prefer Pina's zero-cost, `#[repr(transparent)]`, `!Copy` capability handles in `#[derive(Accounts)]` instead of raw `&'a AccountView` / `&'a mut AccountView`:

| Handle type                 | Enforced at parse time                          | Optional / remaining form                              |
| --------------------------- | ----------------------------------------------- | ------------------------------------------------------ |
| `ReadonlyAccount<'a>`       | Read-only access (no mutating methods)          | `Option<ReadonlyAccount<'a>>`                          |
| `WritableAccount<'a>`       | `is_writable()` + alias-distinct                | `Option<WritableAccount<'a>>`                          |
| `SignerAccount<'a>`         | `is_signer()` (derefs to `ReadonlyAccount`)     | `Option<SignerAccount<'a>>`                            |
| `WritableSignerAccount<'a>` | `is_writable()` + `is_signer()` + distinct      | `Option<WritableSignerAccount<'a>>`                    |
| `ReadonlyAccounts<'a>`      | Read-only trailing slice (duplicates permitted) | `#[pina(remaining)] pub extra: ReadonlyAccounts<'a>`   |
| `WritableAccounts<'a>`      | All writable + distinct by default              | `#[pina(remaining)] pub targets: WritableAccounts<'a>` |

### Capability handle interop rule

- **Works directly on capability handles** (no unwrapping needed):
  - `AccountInfoValidation` methods (`assert_owner`, `assert_program`, `assert_address`, `assert_sysvar`, `assert_empty`, `assert_not_empty`, `assert_data_len`, etc.) — auto-ref borrows without moving the handle.
  - Typed account loaders: `as_account::<T>(&ID)`, `as_account_mut::<T>(&ID)`, `with_compact_account::<T, _>(&ID, ...)`, `update_compact_account::<T>(&ID, &patch)`.
  - Lamports & safe closing (on `WritableAccount` and `WritableSignerAccount`): `send_owned(&ID, amount, &mut recipient)`, `close_with_recipient(&ID, &mut recipient)`, `close_account_typed::<T>(&ID, &mut recipient)` (where `recipient` is a `WritableAccount` or `WritableSignerAccount`).
  - Token loaders (`AsTokenAccount` on `ReadonlyAccount`/`WritableAccount` and via `Deref` on signer handles), `TokenProgramHandle::verify_readonly(&self.token_program, &[...])`, and `InstructionsView::try_from_readonly(&self.instructions_sysvar)`.
  - CPI handle constructors: `as_cpi_readonly()`, `as_cpi_readonly_signer()`, `as_cpi_writable()`, `as_cpi_writable_signer()`, `try_as_program::<P>()`.
- **Handle ownership & `mut self` rule**:
  - Handlers calling `&mut self` handle methods (`as_account_mut`, `update_compact_account`, `send_owned`, `close_with_recipient`, `close_account_typed`, `resize`, `set_lamports`, `try_borrow_mut`) must take `mut self` in `fn process(mut self, data: &[u8]) -> ProgramResult`.
  - Do **not** consume `self.vault` with `into_unchecked_account_view_mut()` if you later call `self.vault.send_owned(...)` or `self.vault.close_account_typed(...)` (`E0382`). Validate with `Vault::assert_seeds(self.vault.as_unchecked_account_view(), ...)` (or `Vault::load_checked_pda(self.vault.as_unchecked_account_view(), ...)` in a block) and mutate via `self.vault.as_account_mut::<Vault>(&ID)?` in a scoped block instead:
    ```rust
    fn process(mut self, data: &[u8]) -> ProgramResult {
    	let args = WithdrawInstruction::try_from_bytes(data)?;
    	let authority_key = *self.authority.address();

    	Vault::assert_seeds(self.vault.as_unchecked_account_view(), &authority_key, &ID)?;
    	{
    		let mut vault = self.vault.as_account_mut::<Vault>(&ID)?;
    		if vault.authority != authority_key {
    			return Err(VaultError::InvalidAuthority.into());
    		}
    		let remaining = vault
    			.total
    			.get()
    			.checked_sub(args.amount.get())
    			.ok_or(VaultError::AmountOverflow)?;
    		vault.total.set(remaining);
    	}

    	self.vault
    		.send_owned(&ID, args.amount.get(), &mut self.authority)?;
    	self.vault
    		.close_account_typed::<Vault>(&ID, &mut self.authority)
    }
    ```
- **Bridging to `&AccountView` / `&mut AccountView` APIs** (`CreateProgramAccount*`, `CreateCompactProgramAccount*`, `UpdateResizableAccount`, `ReallocAccount*`, `ReallocCompactAccount`, `MigrateAccount`, `#[pda]` `load_pda*`/`load_checked_pda*`/`with_stored_bump_pda`/`with_checked_pda`, `TokenProgramHandle::load_*`/`transfer*`/`mint_to`/`burn`/`close_account`, `Account::with_versioned_account`, and Pinocchio CPI builders):
  - For `&AccountView`: call `.as_unchecked_account_view()` (borrows; does not consume).
  - For `&mut AccountView`: call `.into_unchecked_account_view_mut()` (**consumes** the handle). When an instruction needs more than one raw-view operation on the same writable account (for example, `MigrateAccount` followed by `as_account_mut` or `UpdateResizableAccount`), bind the view once:
    ```rust
    let account_view = self.state.into_unchecked_account_view_mut();
    MigrateAccount { account: account_view, payer, program_id: &ID, max_lamports: Some(cap) }.invoke::<State>()?;
    let mut state = account_view.as_account_mut::<State>(&ID)?;
    ```
  - `WritableSignerAccount` deliberately does not implement `DerefMut` to `WritableAccount` (so callers cannot overwrite a signer handle with a non-signer); its mutating methods are forwarded directly, or call `.into_writable()` to downgrade explicitly.

## Common compile-time traps

Avoid these errors before running `cargo check`:

1. **Redundant `signer` / `writable` attributes on handles**: NEVER put `#[pina(validate(signer))]` on `SignerAccount` / `WritableSignerAccount`, and NEVER put `#[pina(validate(writable))]` on `WritableAccount` / `WritableSignerAccount` / `&mut AccountView`. The type already enforces the privilege, so repeating the attribute is a compile-time error.
2. **Redundant `program` / `sysvar` attributes**: NEVER combine `program = ...` with `executable`, `address`, or `addresses`, and NEVER combine `sysvar = ...` with `address`, `owner`, or `program`.
3. **Dynamic `#[pda]` seeds require type annotations**: write `#[pda(seeds = [VAULT_SEED, authority: Address, id: u64], bump = bump)]`. Bare identifiers without `: Type` are treated as byte-slice constants, not dynamic seed parameters.
4. **`#[pina(remaining, distinct = false)]` is mutable-only and requires a 5-word doc comment**: `ReadonlyAccounts<'a>` (and `&'a [AccountView]`) already permit duplicate addresses, so `distinct` / `distinct = false` fails to compile on read-only remaining slices. Use `#[pina(remaining, distinct = false)]` only on mutable remaining slices (`WritableAccounts<'a>` / `&'a mut [AccountView]`), with a `/// ...` doc comment of at least 5 words explaining the safety invariant.
5. **`PodU*` / `PodI*` have no `+`, `-`, `*`, `/` operators**: decode with `.get()` (or generated getter), use `checked_add`/`checked_sub`/`checked_mul`/`checked_div`, and write back with `.set(...)`.
6. **`#[account(..., compact)]` field ordering**: place all fixed header fields before all dynamic tail fields (`String<N>`, `Vec<T, N>`, `Option<String<N>>`, `Option<Vec<T, N>>`, `Vec<String<M>, N>`).
7. **`#[account(..., non_closable)]` cannot be passed to `close_account_typed`**: `non_closable` emits `NonClosableAccount` instead of `ClosableAccount`, making accidental typed closure a compile-time error.
8. **`CreateProgramAccount::invoke*` returns `Result<(Address, u8), ProgramError>`**: use `?` and return `Ok(())` at the end of `process`, rather than returning the builder call directly as `ProgramResult`.
9. **Handle ownership (`mut self` and `into_unchecked_account_view_mut`)**: handlers calling `as_account_mut` / `send_owned` / `close_account_typed` must take `mut self` in `fn process(mut self, data: &[u8])`. Do not move `self.vault` with `into_unchecked_account_view_mut()` if you later call `self.vault.send_owned(...)` or `self.vault.close_account_typed(...)` (`E0382`); validate via `Vault::assert_seeds(self.vault.as_unchecked_account_view(), ...)` and load via `self.vault.as_account_mut::<Vault>(&ID)?` instead (or bind `let view = self.acc.into_unchecked_account_view_mut();` when chaining raw-view builders).
10. **Token-2022 / multi-program loaders return unreadable `UncheckedToken*Ref` typestates**: always call `.assert_no_extensions()?`, `.assert_ata_default_extensions()?`, `.assert_extensions_allowed(&[...])?`, or `.allow_any_extensions()` before reading fields.
11. **Drop borrow guards before CPI or close**: wrap `as_account*` / `load_pda*` / `load_account` borrows in a block or call `drop(guard)` before invoking any CPI or close touching the same account.
12. **`#[discriminator]` does not auto-derive `Debug`**: `#[discriminator]` derives `Clone, Copy, PartialEq, Eq` only; add `#[derive(Debug)]` on discriminator enums whenever unit tests use `assert_eq!` or `{:?}`.
13. **Host debug `clippy::large_stack_frames`**: `pina init` enables `large_stack_frames = "deny"` with `stack-size-threshold = 768` in `clippy.toml`. Pina's proc macros already scope `#[cfg_attr(not(target_arch = "bpf"), allow(clippy::large_stack_frames))]` on generated sibling `impl`s while keeping SBF builds and user handlers checked. If a CPI-heavy user handler (or a multi-field/compact `pinapod` schema prior to `pinapod 0.4.13`) exceeds `768 B` in unoptimized host debug MIR, factor helper functions first or attach `#[cfg_attr(not(target_arch = "bpf"), allow(clippy::large_stack_frames))]` narrowly on that item rather than weakening `large_stack_arrays = "deny"` or SBF checks.

## Schema, discriminator, PDA, and error macros

Use Pina's macros for their exact wire and validation contracts:

- `#[discriminator]` — defines explicit discriminator values (`primitive = u8` default; `u16`, `u32`, `u64` supported). Add `entrypoint` to generate `process_instruction`, `MAX_INSTRUCTION_ACCOUNTS`, and automatic reserved `Migrate` routing (`migrations_max_lamports`, `program_id`, `skip_program_id_check`, `maximum_accounts`, `inline`, plus per-variant `#[dispatch(accounts = ...)]`); each variant `Foo` dispatches to `FooAccounts` implementing `ProcessAccountInfos` unless `#[dispatch(accounts = ...)]` overrides the target struct.
- `#[pod]` — defines reusable fixed alignment-1 structs (named-field, non-empty, non-generic) and unit-only enums (default `#[repr(u8)]`; `u8|u16|u32|u64` supported) within Pina's closed zero-copy grammar. Generates `*Zc` companions, `Clone`/`Copy`/`Debug`/`PartialEq`/`PinaPod` derives, and `From<T> for TZc` for structs with zero `unsafe`.
- `#[account(discriminator = Enum::Variant)]` — defines discriminator-first, PinaPod-validated zero-copy storage (`*Zc` view). Supports `compact` (with `compact` feature), `non_closable` (emits `NonClosableAccount` instead of `ClosableAccount`), `migrations` / `migrations = false`, and `validate(with = fn)` (with `validation` feature). Same-module duplicate account discriminators fail at compile time; call `assert_unique_account_discriminators!(AccountA, AccountB);` at program root to enforce prefix-free uniqueness across modules and discriminator enums.
- `#[instruction(discriminator = Enum::Variant)]` — defines typed instruction payloads (`*Zc` view). Supports `compact` (`#[instruction(..., compact)]`), `migrations`, and `validate(with = fn)`.
- `#[event(discriminator = Enum)]` — defines typed event records and generates `emit(|event| ...)` writing `[discriminator][optional version][payload]` to the `Program data:` transaction log (requires `logs` feature). Supports `migrations` and `validate(with = fn)`.
- `#[error]` — maps explicit error discriminants `< 0xFFFF_0000` (`pina::RESERVED_ERROR_CODE_START`) to `ProgramError::Custom(code)`. Pina reserves `0xFFFF_0000..=0xFFFF_FFFF` for `PinaProgramError` and enforces this at compile time.
- `#[pda(seeds = [CONST_SEED, key: Address], bump = field)]` — generates `<Type>Seeds`, `<Type>SeedsWithBump`, `seeds(...)`, `find_pda` / `try_find_pda` (and `find_pda_const` / `try_find_pda_const` for all-constant seeds), `assert_seeds`, `assert_stored_bump`, fixed loaders (`load_pda`, `load_pda_mut`, `load_checked_pda`, `load_checked_pda_mut`), and compact loaders (`with_stored_bump_pda`, `with_checked_pda`).
- `#[derive(Accounts)]` — converts `(program_id, accounts)` via `AccountsCursor` into capability handles (`ReadonlyAccount<'a>`, `WritableAccount<'a>`, `SignerAccount<'a>`, `WritableSignerAccount<'a>`, `Option<...>`, `ReadonlyAccounts<'a>`, `WritableAccounts<'a>`), raw `&'a AccountView` / `&'a mut AccountView` references, nested `Accounts` structs, or trailing `#[pina(remaining)]` slices (enforcing symmetric order-independent aliasing across writable slots, `#[pina(unique)]` for full pairwise distinctness, and a `>= 5`-word doc comment whenever mutable `distinct = false` is specified).

Always assign explicit discriminator values so reordering enum variants never alters wire bytes.

## Pod numeric, float, fixed-point, and collection types

Fixed schemas accept native integers (`u8`–`u128`, `i8`–`i128`), `bool`, `Address`, reusable `#[pod]` structs and unit enums, `[T; N]` arrays (literal or `const` item lengths), `String<N>` (`PodString<N, 1>`), `Vec<T, N>` (`PodVec<T, N, 2>`), `PodString<N, PFX>` / `PodVec<T, N, PFX>` (`PFX` in `1`, `2`, `4`, `8`), and `Option<T>` for fixed `T`. PinaPod maps multi-byte primitives to alignment-one little-endian wrappers (`PodU16`–`PodU128`, `PodI16`–`PodI128`, `PodBool`).

<!-- {=podArithmeticDescription} -->

Pod integer types deliberately omit Rust's `+`, `-`, `*`, and `/` operators so every on-chain arithmetic operation states its overflow contract explicitly and never panics unexpectedly. Decode and encode values with `.get()` and `.set()` (or `.get_volatile()` and `.set_volatile()` across CPI boundaries), and pick overflow behavior per call:

- `checked_add`, `checked_sub`, `checked_mul`, `checked_div` (and `checked_neg` on signed pods) — return `Option<Self>`, returning `None` on overflow, underflow, or division by zero.
- `wrapping_add`, `wrapping_sub`, `wrapping_mul` (and `wrapping_neg` on signed pods) — modular two's-complement arithmetic.
- `saturating_add`, `saturating_sub`, `saturating_mul` — clamp at `MIN` / `MAX`.

Each Pod integer type provides `ZERO`, `MIN`, and `MAX` constants and `From` conversions with its native integer type.

<!-- {/podArithmeticDescription} -->

### Reusable `#[pod]` structs and unit enums

Use `#[pod]` to share fixed-layout helper structs and unit enums across `#[account]`, `#[instruction]`, `#[event]`, and other `#[pod]` structs (including inside `[T; N]`, `Option<T>`, `Vec<T, N>`, and compact headers/tails):

```rust
#[pod]
pub enum FeeTier {
	Standard = 0,
	Discount = 1,
}

#[pod]
pub struct FeeConfig {
	pub bps: u16,
	pub tier: FeeTier,
	pub active: bool,
}

#[account(discriminator = AccountType)]
pub struct Vault {
	pub bump: u8,
	pub fee: FeeConfig,
	pub tiers: [FeeConfig; 2],
	pub fallback: Option<FeeConfig>,
	pub list: Vec<FeeConfig, 4>,
}
```

- **Imports & reprs**: import `use pina::*;` so `#[pod]`, `#[account]`, `IntoDiscriminator`, `PodOption`, `Address`, `String`, and `Vec` are all in scope. Never add `#[repr(u8)]` on `#[discriminator]` (it sets its own repr); explicit `#[repr(u8|u16|u32|u64)]` is only for `#[pod]` unit enums.
- **Do not repeat derives**: `#[pod]` already adds `Clone`, `Copy`, `Debug`, `PartialEq`, and `PinaPod`, emits `*Zc` (e.g. `FeeConfigZc`, `FeeTierZc`), and implements `From<T> for TZc` for structs.
- **Enum rules**: unit variants only; every variant needs an explicit non-negative integer literal discriminant; default width is `#[repr(u8)]` (optional `#[repr(u8|u16|u32|u64)]`). For `pina idl`, `pina generate`, and `pina migrations` (Codama JS compatibility), discriminants must be **contiguous starting at `0`** (`0, 1, 2, ...`).
- **Fixed view reads & writes**:
  - Write inside `initialize` / `as_account_mut` (on `&mut VaultZc`): assign whole structs/enums via `.into()` (`vault.fee = cfg.into();`, `vault.fee.tier = FeeTier::Discount.into();`, `vault.tiers = [cfg.into(), cfg.into()];`, `vault.list.try_push(cfg)?;`), set `Option<T>` fields explicitly with `PodOption::some(cfg.into())` / `PodOption::none()` (never `Option::into()` directly on a `PodOption` field), or mutate individual pod fields (`vault.fee.bps.set(25);`, `vault.fee.active.set(true);`).
  - Read on `&VaultZc`: method getters already decode primitive scalars (`vault.fee().bps()` returns `u16`, `vault.fee().active()` returns `bool` — do **not** call `.get()` on method getters). Enum getters return `&EnumZc` (compare with `*vault.fee().tier() == FeeTier::Discount`, `.is(FeeTier::Discount)`, or convert to native enum with `.try_to_enum()?`). Struct views also provide `.to_native()?` returning the native struct, and `Option` getters return `Option<&TZc>`.
- **Validation placement**: `#[pod]` rejects `#[pina(...)]` attributes. Place `#[pina(validate(...))]` and `validate(with = ...)` on the enclosing `#[account]`, `#[instruction]`, or `#[event]`.
- **Non-zero enum discriminants**: if a Rust-only `#[pod]` enum omits `0`, an all-zero buffer is invalid — initialize via `invoke_with` / `initialize` instead of `invoke`, and expect manual migration transitions when adding fields of that type.
- **No compact tagged-union enums**: compact enums with variant payloads are intentionally excluded from Pina's grammar. Model top-level sum types as separate `#[discriminator]` variants, or model in-account states using a `#[pod]` unit enum tag plus `#[pod]` structs / `Option<PodStruct>` fields.

```rust
let mut buf = [0u8; Vault::SIZE];
Vault::initialize(&mut buf, |vault| {
	vault.bump = 255;
	vault.fee = cfg.into();
	vault.fee.bps.set(25);
	vault.tiers = [cfg.into(), cfg.into()];
	vault.fallback = PodOption::some(cfg.into());
	Ok(())
})?;
let view = Vault::try_from_bytes(&buf)?;
assert_eq!(view.fee().bps(), 25);
assert_eq!(*view.fee().tier(), FeeTier::Standard);
let tier: FeeTier = view.fee().tier().try_to_enum()?;
let native: FeeConfig = view.fee().to_native()?;
```

See `examples/pod_types_program` for a complete end-to-end program combining `#[pod]` unit enums and nested structs across fixed PDAs (`Option<T>`, `[T; N]`), compact PDAs (`String<N>` + `Vec<T, N>` tails via `UpdateResizableAccount`), fixed and compact instructions, events, ABI migrations, and all generated client/CLI families.

### Floats and fixed-point fields

- **`floats` feature**: enables `f32` and `f64` fields backed by `PodF32`/`PodF64` (stored as little-endian IEEE-754 bit patterns; bitwise `PartialEq`/`Eq`/`Hash`, no `Ord` or arithmetic operators). Best for opaque sensor readings or interoperability; avoid consensus-sensitive on-chain float math because SBF has no FPU.
- **`fixed` feature**: enables `FixedI8/16/32/64/128<Frac>` and `FixedU8/16/32/64/128<Frac>` re-exported from `pina::fixed` (`from_bits`/`to_bits`, `from_num`, `checked_*`). Preferred for deterministic fractional math, pricing, and accounting.

## Compact accounts and compact instructions

Enable `compact` (plus `account-resize` for resizing/patching) when variable-length fields should occupy only their active bytes on-chain:

- **Compact accounts (`#[account(discriminator = Enum::Variant, compact)]`)**: place fixed header fields first (including `#[pod]` structs, `#[pod]` unit enums, `Option<T>`, and `[T; N]`) and one or more dynamic tails last (`String<N>`, `Vec<T, N>`, `Option<String<N>>`, `Option<Vec<T, N>>`, `Vec<String<M>, N>`, where `T` may be any fixed scalar, `Address`, or `#[pod]` type). Capacities accept integer literals or module-scoped `const` items.
- **Compact views, patches, and unit tests with `#[pod]` types**: on a generated `*Patch`, inline header setters take native values (`.fee(cfg)`, `.tier(FeeTier::Discount)`, `.fallback(Some(cfg))`, `.fixed_tiers([a, b])`), while dynamic `Vec<T, N>` tail setters take `&[TZc]` slices (`let slice = [FeeConfigZc::from(a), FeeConfigZc::from(b)]; patch.replace_tiers(&slice)`). On a compact `*Ref` view, inline header fields are accessed directly (`view.fee.bps()`, `view.fee.to_native()?`, `view.tier == FeeTier::Discount`, `view.fallback.get_ref()`) and dynamic tails via methods (`view.label()` returns `&str` directly — do not call `.as_str()`, and `view.tiers()` returns `&[FeeConfigZc]`). In unit tests, prefer `Account::initialize(&mut buf, &patch)` (writes discriminator + patch into a `MAX_SIZE` buffer and returns `written`), decode with `Account::try_from_bytes(&buf[..written])`, and compute/apply updates in place on the existing buffer with `let next_len = Account::updated_len(&buf[..written], &patch)?; Account::update(&mut buf[..written.max(next_len)], &patch)?;` (resizing the slice to `next_len` after shrinking).
- Apply compact mutations atomically through the generated `*Patch` and `UpdateResizableAccount`; never manually coordinate views, `commit`, and raw reallocation at the call site:

```rust
UpdateResizableAccount {
	account: self.journal.into_unchecked_account_view_mut(),
	rent_account: self.authority.into_unchecked_account_view_mut(),
	program_id: &ID,
	patch: JournalPatch::new()
		.revision(next_revision)
		.replace_entries(&entries)
		.note(Some("Updated")),
}
.invoke::<Journal>()?;
```

- **Compact instructions (`#[instruction(discriminator = Enum::Variant, compact)]`)**: uses the same fixed-header + dynamic-tail wire format for instruction payloads so variable-length memos, `Vec<PodStruct, N>` batches, or post-quantum signatures transmit only active bytes with exact wire-length validation (`try_from_bytes`) and zero trailing padding.
- **Byte buffers**: `Vec<u8, N>` and `PodVec<u8, N, PFX>` lower to native byte buffers (`Uint8Array` in TypeScript, `Uint8List` in Dart, `Vec<u8>` in Rust) and accept `@<file>`, `base64:`, `hex:`/`0x`, and base58 in generated CLIs.
- **Patch setter naming & compact create / load / unit-test recipe**: on the generated `*Patch`, fixed header fields and `String<N>` / `Option<String<N>>` tails use `.<field>(...)`, whereas `Vec<T, N>` / `PodVec<T, N, PFX>` tails use `.replace_<field>(&[PodT])`. `CreateCompactProgramAccount` requires `space` (use `Profile::MIN_SIZE` / `Profile::HEADER_SIZE` for empty tails, or the encoded length for non-empty tails):

```rust
#[account(discriminator = VaultAccount::Profile, compact)]
#[pda(seeds = [b"profile", authority: Address], bump = bump)]
pub struct Profile {
	pub bump: u8,
	pub authority: Address,
	pub name: String<32>,
	pub roles: Vec<u32, 8>,
}

// Create compact PDA (requires `compact` + `account-resize`):
let authority_key = *self.authority.address();
let seeds = Profile::seeds(&authority_key);
let empty_roles: &[PodU32] = &[];
CreateCompactProgramAccount {
	account: self.profile.into_unchecked_account_view_mut(),
	payer: self.payer.as_unchecked_account_view(),
	owner: &ID,
	seeds: &seeds.as_slices(),
	space: Profile::MIN_SIZE,
}
.invoke_with_bump::<Profile, _>(|bump| {
	ProfilePatch::new()
		.bump(bump)
		.authority(authority_key)
		.name("")
		.replace_roles(empty_roles)
})?;

// Load / update in-place directly on capability handles (non-PDA or already-verified):
let name_len = self
	.profile
	.with_compact_account::<Profile, _>(&ID, |p| Ok(p.name().len()))?;
self.profile
	.update_compact_account::<Profile>(&ID, &ProfilePatch::new().name("alice"))?;
// (For stored-bump PDAs, prefer `Profile::with_checked_pda` / `with_stored_bump_pda`;
// for patches that grow or shrink the allocation, use `UpdateResizableAccount`.)

// Unit test compact codec without runtime accounts:
let roles = [PodU32::from(1), PodU32::from(2)];
let mut buf = [0u8; Profile::MAX_SIZE];
let len = Profile::initialize(
	&mut buf,
	&ProfilePatch::new()
		.bump(255)
		.authority(Address::new_from_array([7; 32]))
		.name("alice")
		.replace_roles(&roles),
)?;
let view = Profile::try_from_bytes(&buf[..len])?;
assert_eq!(view.name(), "alice");
assert_eq!(view.roles(), &roles);
```

## Declarative and manual validation

<!-- {=pinaValidationOverview} -->

Pina's opt-in `validation` feature adds allocation-free application validation to `#[account]`, `#[instruction]`, `#[event]`, and `#[derive(Accounts)]`. Add it to the program dependency:

```toml
[dependencies]
pina = { version = "0.26.1", features = ["validation"] }
```

Each annotated macro generates a `PinaValidate` implementation with `fn validate(&self) -> ProgramResult`. Validation fails fast with the first Solana `ProgramError`; it does not allocate, collect an error tree, deserialize into a second value, or use dynamic dispatch.

Pina runs generated validation automatically after structural decoding in `try_from_bytes`, after fixed or compact initialization, after compact updates, and after `#[derive(Accounts)]` parses the received account slice. Failed initialization leaves the destination zeroed. Call `.validate()` directly when validating an already-borrowed value.

Mutating a fixed view can invalidate a previously checked rule, so validate again before emitting an event or committing application state when the mutation itself must be checked. Compact updates return an error when the completed representation violates an application rule. Always propagate that error with `?`; Solana transaction rollback is what restores the pre-update bytes and any earlier rent movement.

<!-- {/pinaValidationOverview} -->

<!-- {=pinaValueValidationRules} -->

Use `#[pina(validate(...))]` on fields of `#[account]`, `#[instruction]`, and `#[event]` structs. Each rule is a comparison over the field's `value` or its `len`, so the annotation reads as the check it generates:

| Rule            | Accepted fields                                     | Meaning                                     |
| --------------- | --------------------------------------------------- | ------------------------------------------- |
| `value == EXPR` | Fixed-width integers and Pina `Pod*` integer fields | Numeric equality                            |
| `value != EXPR` | Fixed-width integers and Pina `Pod*` integer fields | Numeric inequality (for example, non-zero)  |
| `value < EXPR`  | Fixed-width integers and Pina `Pod*` integer fields | Exclusive numeric upper bound               |
| `value <= EXPR` | Fixed-width integers and Pina `Pod*` integer fields | Inclusive numeric upper bound               |
| `value > EXPR`  | Fixed-width integers and Pina `Pod*` integer fields | Exclusive numeric lower bound               |
| `value >= EXPR` | Fixed-width integers and Pina `Pod*` integer fields | Inclusive numeric lower bound               |
| `len == EXPR`   | `String`, `PodString`, `Vec`, `PodVec`, and arrays  | Exact byte or element count                 |
| `len != EXPR`   | `String`, `PodString`, `Vec`, `PodVec`, and arrays  | Any other byte or element count             |
| `len < EXPR`    | `String`, `PodString`, `Vec`, `PodVec`, and arrays  | Exclusive maximum byte or element count     |
| `len <= EXPR`   | `String`, `PodString`, `Vec`, `PodVec`, and arrays  | Inclusive maximum byte or element count     |
| `len > EXPR`    | `String`, `PodString`, `Vec`, `PodVec`, and arrays  | Exclusive minimum byte or element count     |
| `len >= EXPR`   | `String`, `PodString`, `Vec`, `PodVec`, and arrays  | Inclusive minimum byte or element count     |
| `error = ERROR` | One validation group                                | Replaces the macro's default `ProgramError` |

String lengths are UTF-8 byte lengths. Vector and array lengths are element counts. Chain bounds on the same receiver with `&&` (`value >= 1 && value <= 10`, `len == 4`) and separate rules with `,`. A range can also be written as one rule — `100 < value <= u64::MAX` — which generates the same two checks joined by `&&`. A rule that must fail in different ways takes `error = ERROR` in the same group.

Use `validate(with = function)` in the outer macro for cross-field or domain validation. The hook is a named parameter, not a comparison: it keeps `=`. Fixed schemas pass their generated `*Zc` view; compact accounts pass their generated `*Ref<'_>` view. The function must return `ProgramResult`.

```rust
#[instruction(
	discriminator = Instruction::Transfer,
	validate(with = validate_transfer)
)]
pub struct TransferInstruction {
	#[pina(validate(value >= 1 && value <= 1_000_000, error = TransferError::InvalidAmount))]
	pub amount: u64,

	#[pina(validate(len <= 64))]
	pub memo: String<64>,
}

fn validate_transfer(value: &TransferInstructionZc) -> ProgramResult {
	if value.amount() == value.memo().len() as u64 {
		return Err(TransferError::AmbiguousTransfer.into());
	}

	Ok(())
}
```

For accounts, the default error is `ProgramError::InvalidAccountData`. Instructions and events default to `ProgramError::InvalidInstructionData`. Put `error = ...` in a validation group when callers need a domain-specific error.

<!-- {/pinaValueValidationRules} -->

<!-- {=pinaAccountValidationRules} -->

Fields in `#[derive(Accounts)]` accept these rules:

| Rule                    | Generated check                                                                                           |
| ----------------------- | --------------------------------------------------------------------------------------------------------- |
| `signer`                | Requires the transaction signer flag on a non-signer field                                                |
| `writable`              | Requires the writable flag on a non-writable (`&AccountView` / `ReadonlyAccount` / `SignerAccount`) field |
| `executable`            | Requires an executable account                                                                            |
| `address = EXPR`        | Requires one exact address                                                                                |
| `addresses = EXPR`      | Accepts any address in a slice or array                                                                   |
| `owner = EXPR`          | Requires one exact owner                                                                                  |
| `owners = EXPR`         | Accepts any owner in a slice or array                                                                     |
| `program = EXPR`        | Requires both the program address and executable flag                                                     |
| `sysvar = EXPR`         | Requires both the canonical sysvar address and sysvar owner                                               |
| `empty`                 | Requires empty account data                                                                               |
| `not_empty`             | Requires non-empty account data                                                                           |
| `data_len = EXPR`       | Requires an exact account-data length                                                                     |
| `distinct_from = FIELD` | Requires two present account fields to have different addresses                                           |
| `error = ERROR`         | Replaces the standard error for every check in that validation group                                      |

Prefer Pina's capability handles (`ReadonlyAccount`, `WritableAccount`, `SignerAccount`, `WritableSignerAccount`, and their `Option<...>` forms) to encode signer and writable privileges in the type system. Parsing already enforces writability for `WritableAccount`, `WritableSignerAccount`, and `&mut AccountView` (plus their `Option<...>` forms), and enforces signatures for `SignerAccount` and `WritableSignerAccount` (plus their `Option<...>` forms). Adding `#[pina(validate(writable))]` on a writable field or `#[pina(validate(signer))]` on a signer handle is a compile-time redundant-rule error with a suggested fix. Use `signer` or `writable` only when a non-signer or read-only field type (such as `&'a AccountView`) must still arrive with that flag set.

```rust
#[derive(Accounts)]
#[pina(validate(with = validate_transfer_accounts))]
pub struct TransferAccounts<'a> {
	pub authority: SignerAccount<'a>,

	#[pina(validate(owner = ID, not_empty))]
	pub source: WritableAccount<'a>,

	#[pina(validate(owner = ID, not_empty, distinct_from = source))]
	pub destination: WritableAccount<'a>,

	#[pina(validate(program = token::ID))]
	pub token_program: ReadonlyAccount<'a>,
}

fn validate_transfer_accounts(accounts: &TransferAccounts<'_>) -> ProgramResult {
	if accounts.authority.address() == accounts.destination.address() {
		return Err(TransferError::InvalidAuthority.into());
	}

	Ok(())
}
```

Generated account validation has a stable order: account-slice parsing and implicit writable/duplicate checks; signer, writable, and executable checks; address and owner checks; data checks; cross-field relationships; nested `Accounts` validation; then the struct-level hook. This puts cheap header checks before account-data borrows and gives custom hooks a fully validated input.

Trailing `#[pina(remaining)]` slices follow the same aliasing boundary. Read-only remaining slices (`ReadonlyAccounts<'a>` / `&'a [AccountView]`) already permit duplicate addresses, so `distinct` and `distinct = false` are rejected on `ReadonlyAccounts<'a>` (and `&'a [AccountView]`) at compile time. Mutable remaining slices (`WritableAccounts<'a>` / `&'a mut [AccountView]`) enforce distinct addresses by default; `#[pina(remaining, distinct = false)]` applies **only** to mutable remaining slices and requires a field doc comment of at least 5 words explaining why duplicate writable addresses are safe. Validate remaining slices inside the struct-level `validate(with = function)` hook rather than with field-level `#[pina(validate(...))]`.

Constraints that perform lifecycle work—account creation, PDA discovery, realloc, and close—remain explicit builders or validation calls. They are not hidden in `.validate()`.

<!-- {/pinaAccountValidationRules} -->

<!-- {=pinaValidationAlternativesAndCodegen} -->

The annotations are syntax sugar, not a separate validation engine. Every account rule delegates to the existing `AccountInfoValidation` method with the same name or meaning. You can keep direct validation chains without enabling `validation` or using declarative annotations:

```rust
self.authority.assert_signer()?;
self.state
	.assert_owner(&ID)?
	.assert_not_empty()?
	.assert_writable()?;
self.system_program.assert_program(&system::ID)?;
```

You can also write an ordinary function returning `ProgramResult`, call it at the boundary, or manually implement `PinaValidate` when the `validation` feature is enabled. Prefer the form that keeps the security contract easiest to audit.

Codama generation supports capability handles, declarative rules, and manual validation chains. `pina idl` infers signer and writable flags directly from capability handles (`SignerAccount`, `WritableAccount`, `WritableSignerAccount`, `WritableAccounts`, and their `Option<...>` forms) and `&'a mut AccountView`, reads declarative `signer` and `writable` rules plus known `address`, `program`, and `sysvar` constants from `#[derive(Accounts)]`, and also analyses direct `assert_signer`, `assert_writable`, `assert_address`, and PDA validation chains inside `process` (including module-level helper functions and typed loads of `#[pda]` account types such as `as_account::<T>()`). Runtime-only value bounds, owners, data lengths, relationships, and custom hooks do not have Codama account-meta equivalents; they stay on-chain constraints and do not prevent IDL or client generation.

<!-- {/pinaValidationAlternativesAndCodegen} -->

## Typed account loaders and PDA discipline

Follow this precedence order so data and PDA addresses are validated exactly once under a single borrow guard:

1. **Fixed stored-bump PDA**: `Type::load_pda` / `Type::load_pda_mut` (fast single SHA-256 derivation when the account was created canonically and its namespace prevents shadow accounts), or `Type::load_checked_pda` / `Type::load_checked_pda_mut` (full canonical bump search whenever an untrusted caller selects the account). Bridge from capability handles with `.as_unchecked_account_view()` / `.into_unchecked_account_view_mut()`.
2. **Compact stored-bump PDA**: `Type::with_stored_bump_pda` or `Type::with_checked_pda` (closure-scoped borrow; pass `.as_unchecked_account_view()` from capability handles).
3. **Non-PDA fixed account**: `account.as_account::<T>(&ID)?` (`Ref<'_, T::Zc>`) or `account.as_account_mut::<T>(&ID)?` (`RefMut<'_, T::Zc>`) — works directly on `ReadonlyAccount`, `SignerAccount`, `WritableAccount`, and `WritableSignerAccount`.
4. **Non-PDA compact account**: `account.with_compact_account::<T, _>(&ID, |view| ...)` — works directly on capability handles.
5. **Validation-only (no field reads)**: `assert_type::<T>(&ID)` or `assert_compact_type::<T>(&ID)`. Never call `assert_type` before a typed loader.

Always `drop(guard)` before invoking a CPI or close that touches the same account (`deny_account_borrows_across_cpi` enforces this at compile time). Use distinct byte-string seed prefixes per account type; changing seeds alters PDA addresses and breaks existing accounts.

### `#[pda]` generated method signatures and PDA-signer CPI

For `#[pda(seeds = [VAULT_SEED, authority: Address], bump = bump)]` (dynamic seeds in declaration order; `Address` seeds take `&Address`, integers and `[u8; N]` pass by value):

```rust
// Derive canonical PDA + bump (or `try_find_pda` -> `Option<(Address, u8)>`):
let (pda, bump) = Vault::find_pda(&authority_key, &ID);

// Validate address against stored bump, or assert both stored bump == supplied `bump` and address:
Vault::assert_seeds(self.vault.as_unchecked_account_view(), &authority_key, &ID)?;
Vault::assert_stored_bump(self.vault.as_unchecked_account_view(), bump, &authority_key, &ID)?;

// Single-pass load + PDA check (`load_pda*` uses stored bump; `load_checked_pda*` re-verifies canonical bump):
let vault = Vault::load_pda(self.vault.as_unchecked_account_view(), &authority_key, &ID)?;
let vault = Vault::load_checked_pda(self.vault.as_unchecked_account_view(), &authority_key, &ID)?;
// Mutable counterparts take `&mut AccountView` (`load_pda_mut` / `load_checked_pda_mut`).

// PDA-signer CPI: bind `.with_bump(bump)` to a local before `.to_signer()` so the
// 1-byte bump buffer stays alive while `PdaSigner` borrows it.
let seeds = Treasury::seeds(&authority_key, &mint_key).with_bump(bump);
let signer = seeds.to_signer();
let signers = [signer.as_signer()];
// Pass `&signers` (or `&[signer.as_signer()]`) to `invoke_signed*` / `transfer_checked(..., &signers)`.
```

## Emitting events

`#[event]` generates an `emit` helper (requiring the default `logs` feature):

```rust
TransferEvent::emit(|event| {
	event.amount.set(amount);
	event.authority = *authority;
	Ok(())
})?;
```

`emit` initializes and validates `[discriminator][optional version][payload]` through the same checked path as `try_from_bytes` and writes it to the `Program data:` log. Always propagate its error with `?`. Keep event records small and avoid emitting inside loops scaled by untrusted input.

## Account-management and CPI builders

Construct account-lifecycle operations and generated CPIs as documented instruction structs, then call `.invoke()` or `.invoke_signed(signers)` (or `*_with_rent` when passing a cached `&Rent`):

| Operation                                                | Builder                                                   | Feature gate                 |
| -------------------------------------------------------- | --------------------------------------------------------- | ---------------------------- |
| Create a regular account                                 | `CreateAccount`                                           | —                            |
| Derive canonical bump and create typed fixed PDA         | `CreateProgramAccount`                                    | —                            |
| Validate canonical supplied bump and create fixed PDA    | `CreateProgramAccountWithBump`                            | —                            |
| Validate supplied bump derivation (non-canonical ok)     | `CreateProgramAccountWithUncheckedBump`                   | —                            |
| Derive canonical bump and create compact PDA from patch  | `CreateCompactProgramAccount`                             | `compact` + `account-resize` |
| Validate canonical bump and create compact PDA           | `CreateCompactProgramAccountWithBump`                     | `compact` + `account-resize` |
| Derive canonical bump and allocate untyped PDA           | `AllocateAccount`                                         | —                            |
| Allocate untyped PDA with any valid bump                 | `AllocateAccountWithNonCanonicalBump`                     | —                            |
| Reallocate non-compact bytes and adjust rent             | `ReallocAccount` / `ReallocAccountZeroed`                 | `account-resize`             |
| Apply compact patch, resize, and adjust rent atomically  | `UpdateResizableAccount`                                  | `compact` + `account-resize` |
| Resize compact allocation without applying a patch       | `ReallocCompactAccount`                                   | `compact` + `account-resize` |
| Zero account bytes, close, and return lamports           | `CloseAccount` (`CloseAccountZeroed` alias)               | —                            |
| Migrate stale enveloped account inline                   | `MigrateAccount` / `MigrateContext`                       | `account-resize`             |
| Create / grow staged `> 10 KiB` post-quantum key account | `CreateStagedProgramAccount` / `GrowStagedProgramAccount` | `quantum` + `account-resize` |

Fixed PDA invocation forms:

- `invoke::<T>()` / `invoke_signed::<T>(signers)` — writes discriminator and leaves payload bytes zero (use only when all-zero payload is valid).
- `invoke_with::<T>(|state| ...)` / `invoke_signed_with::<T>(signers, |state| ...)` — populates `&mut T::Zc` before final PinaPod validation.
- `invoke_with_bump::<T>(|state, bump| ...)` / `invoke_signed_with_bump::<T>(signers, |state, bump| ...)` — passes the derived canonical bump directly to the initializer.
- `invoke_fresh_with*` — forces strict `CreateAccount` and rejects pre-funded targets even when `create-account-allow-prefund` (SIMD-0312) is enabled.

Canonical PDA creation builders derive/verify the address once, automatically append the PDA signer, and reject initialized targets with `AccountAlreadyInitialized` — do not precede them with redundant `assert_canonical_bump` or `assert_empty` checks.

<!-- {=accountReallocationContract} -->

`UpdateResizableAccount` derives the target allocation from its patch. Lower-level reallocation builders take an explicit `target_size`. Every reallocation builder uses `rent_account` for the account that funds growth or receives a shrink refund. When a compact account grows, `rent_account` funds the missing rent before Pina applies the patch. When it shrinks, Pina applies the shorter representation before returning excess rent to `rent_account`. The Solana runtime zero-initializes new bytes.

The Solana runtime limits account growth to `MAX_PERMITTED_DATA_INCREASE` bytes per top-level instruction. Pina rejects a single larger increase before it moves rent. Pinocchio does not expose the original serialized length, so cumulative growth from several reallocations in one instruction can still fail during `AccountView::resize`.

Propagate reallocation errors. If a later resize or update fails after rent moves, Solana restores the account only when the instruction returns that error.

<!-- {/accountReallocationContract} -->

<!-- {=accountReallocationLowLevelExample} -->

Use `ReallocAccount` when the bytes do not use a compact Pina schema:

```ignore
ReallocAccount {
	account,
	rent_account,
	target_size,
	program_id,
}
.invoke()?;
```

Use `invoke_signed` when `rent_account` is a PDA that must sign the system transfer used for growth:

```ignore
ReallocAccount {
	account,
	rent_account,
	target_size,
	program_id,
}
.invoke_signed(rent_account_signers)?;
```

`ReallocAccountZeroed` has the same field names. Its name records the caller's intent that newly allocated bytes start at zero. The Solana runtime zero-initializes new bytes for both builders.

<!-- {/accountReallocationLowLevelExample} -->

<!-- {=updateResizableAccountExample} -->

Use `UpdateResizableAccount` for a compact update. Its generated patch distinguishes unchanged fields from replacements:

```ignore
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

The builder preflights the patch's structural representation and calculates the target size before changing bytes or lamports. It grows before applying a longer representation and applies a shorter representation before shrinking. It skips the resize when the allocation does not change. With the `validation` feature, Pina checks application rules on the completed compact representation after writing the patch. Propagate every error with `?` so Solana rolls back the patch and any earlier rent movement. Use `invoke_signed::<Journal>(signers)` when `rent_account` is a PDA that funds growth.

<!-- {/updateResizableAccountExample} -->

<!-- {=reallocCompactAccountExample} -->

`ReallocCompactAccount` is the lower-level compact builder. It changes the physical allocation and does not apply a patch:

```ignore
ReallocCompactAccount {
	account,
	rent_account,
	target_size,
	program_id,
}
.invoke::<Journal>()?;
```

For growth, call `invoke` before writing the longer representation. For shrinkage, write a valid shorter representation, drop its mutable data borrow, and then call `invoke`. Use `invoke_signed` when a PDA rent account funds growth. Prefer `UpdateResizableAccount` unless the caller needs explicit allocation control.

<!-- {/reallocCompactAccountExample} -->

### Closing accounts and direct lamport transfers

- `CloseAccount`, `CloseAccountZeroed` (alias for `CloseAccount`), `CloseAccountWithRecipient::close_with_recipient`, `WritableAccount::close_with_recipient`, and `close_account_typed::<T>(&ID, &mut recipient)` **all zero account data in-place by default** before transferring lamports and closing, so stale bytes never remain observable within the transaction. Close builders expose only `.invoke()` (checked direct mutation, no CPI).
- **Prefer typed closing with `close_account_typed::<T>(&ID, &mut recipient)`** (on `WritableAccount`, `WritableSignerAccount`, or `AccountView`):
  - Every standard `#[account]` implements `ClosableAccount`, verifying ownership, discriminator, and layout before zeroing and closing.
  - Accounts declared with `#[account(..., non_closable)]` implement `NonClosableAccount` instead of `ClosableAccount` and fail to compile when passed to `close_account_typed::<T>`.
- Only `AccountView::close_without_zeroing(&ID, recipient)` skips zeroing (explicit escape hatch; avoid unless non-zeroing is deliberately required and audited).
- Use `send_owned(&ID, amount, &mut recipient)` for direct lamport transfers from a program-owned account so program ownership is always verified before debiting.
- For SOL transfers from a system-owned account (such as a payer funding a vault), invoke the System Program `Transfer` CPI (pass `.invoke_signed(&[signer.as_signer()])?` instead of `.invoke()?` when `from` is a system-owned PDA):

```rust
pina::system::instructions::Transfer {
	from: self.payer.as_unchecked_account_view(),
	to: self.vault.as_unchecked_account_view(),
	lamports: amount,
}
.invoke()?;
```

Generated CPI crates follow the same struct-builder contract:

```rust
instructions::Update {
	accounts,
	new_price,
}
.invoke_signed(&program, signers)?;
```

## Token, Token-2022, ATA, and Memo CPIs

Enable `token` for `pina::token`, `pina::token_2022`, and `pina::associated_token_account` (and `memo` for `pina::memo`):

- **Verify the executable token program once with `TokenProgramHandle`**:
  - `TokenProgramHandle::verify(account, &[token::ID, token_2022::ID])?` (or `verify_any`, `verify_legacy`, `verify_token_2022`, and `verify_readonly(&self.token_program, &[...])?` for `ReadonlyAccount` handles).
  - Scoping loads and CPIs to a `TokenProgramHandle` enforces `executable` + canonical program ID once and prevents mixing SPL Token and Token-2022 across accounts and CPIs (multi-mint instructions can hold two handles side by side).
- **Declare an explicit Token-2022 extension policy on every loaded mint or token account**:
  - `token_prog.load_mint(...)`, `token_prog.load_account(...)`, `token_prog.load_associated_token_account(...)` — as well as `AsTokenAccount` methods `as_token_mint_for_program`, `as_token_account_for_program`, `as_associated_token_account`, `as_token_2022_mint`, and `as_token_2022_account` — return `#[must_use]` **unchecked typestate guards** (`UncheckedTokenMintRef`, `UncheckedTokenAccountRef`, `UncheckedToken2022MintRef`, `UncheckedToken2022AccountRef`) whose state fields are intentionally unreadable until you transition via one of:
    - `.assert_no_extensions()?` — rejects every Token-2022 extension (SPL Token accounts always pass).
    - `.assert_ata_default_extensions()?` — on token accounts: accepts `token::ATA_DEFAULT_EXTENSIONS` (`ImmutableOwner`, which the ATA program initializes on Token-2022 ATAs).
    - `.assert_extensions_allowed(&[...])?` — accepts only listed `token_2022::state::ExtensionType` values.
    - `.allow_any_extensions()` — explicit opt-in regardless of extensions.
- **Drop all borrow guards before CPI and reconcile observed balance deltas afterwards**:
  - Invoke scoped CPIs via `token_prog.transfer_checked(...)`, `transfer(...)`, `mint_to(...)`, `burn(...)`, or `close_account(...)`.
  - Measure vault balance before and after the CPI with `token::verified::reconcile_debit` / `reconcile_credit_at_most` rather than crediting a requested instruction amount, and reload token accounts after CPI (`require_post_cpi_balance_reload`):

```rust
let token_prog = token::TokenProgramHandle::verify_readonly(
	&self.token_program,
	&[token::ID, token_2022::ID],
)?;

let decimals = {
	let mint = token_prog
		.load_mint(self.mint.as_unchecked_account_view())?
		.assert_no_extensions()?;
	mint.decimals()
};

let vault_before = {
	let vault = token_prog
		.load_account(self.vault.as_unchecked_account_view())?
		.assert_ata_default_extensions()?;
	vault.amount()
};

token_prog.transfer_checked(
	self.source.as_unchecked_account_view(),
	self.mint.as_unchecked_account_view(),
	self.vault.as_unchecked_account_view(),
	self.authority.as_unchecked_account_view(),
	amount,
	decimals,
	&[],
)?;

let vault_after = token_prog
	.load_account(self.vault.as_unchecked_account_view())?
	.assert_ata_default_extensions()?
	.amount();
token::verified::reconcile_credit_at_most(vault_before, vault_after, amount)?;
let credited = vault_after
	.checked_sub(vault_before)
	.ok_or(ProgramError::ArithmeticOverflow)?;
```

## Sysvars, introspection, Ed25519, SHA-512, and post-quantum crypto

### Sysvars and instruction introspection (`pina::introspection`)

- `use pina::*;` brings the `sysvars` module into scope, **not** `Sysvar`, `Clock`, `Rent`, or `SlotHashes` directly — import them explicitly from `pina::sysvars`:

```rust
use pina::introspection::{INSTRUCTIONS_ID, InstructionsView};
use pina::sysvars::{
	Sysvar,
	clock::{CLOCK_ID, Clock},
	rent::{RENT_ID, Rent},
};

let clock = Clock::from_account_view(self.clock.as_unchecked_account_view())?;
let rent = Rent::from_account_view(self.rent.as_unchecked_account_view())?;
let instructions = InstructionsView::try_from_readonly(&self.instructions_sysvar)?;
```

- Prefer checked Pinocchio sysvar loaders (`Clock::from_account_view`, `Rent::from_account_view`, `SlotHashes::from_account_view`) over raw byte constructors. For deliberate raw `assert_sysvar(...)` checks using `pina` alone, pass `pina::introspection::INSTRUCTIONS_ID` for the Instructions sysvar, `pina::sysvars::clock::CLOCK_ID` (or `address!("SysvarC1ock11111111111111111111111111111111")`), `pina::sysvars::rent::RENT_ID`, or `pina::sysvars::slot_hashes::SLOTHASHES_ID` (note: `pina_sdk_ids` is a separate optional crate, not re-exported by `pina`).
- **Open the `Instructions` sysvar through `InstructionsView`** — it enforces **top-level transaction execution (`stack_height == 1`) by default** so nested or self-CPI callers cannot spoof companion instructions:
  - `InstructionsView::try_from_account(account)?` / `InstructionsView::try_from_readonly(&self.instructions_sysvar)?` — use for every authorization check (`num_instructions`, `current_index`, `load_instruction_at`, `load_current_instruction`, `load_preceding_instruction`, `assert_current_program_id`, `assert_preceding_program_id`, `has_instruction_before`).
  - `InstructionsView::try_from_account_allowing_cpi` / `try_from_readonly_allowing_cpi` — explicit opt-in only for non-authorization telemetry inside CPI.
- When using standalone `pina::introspection` helpers (`hash_instructions_sysvar_excluding_current_ix_data`, `with_instruction_at`, `with_preceding_instruction`, etc.), always call `pina::introspection::assert_top_level_instruction()?` first. `hash_instructions_sysvar_excluding_current_ix_data` performs single-syscall SHA-256 transaction-digest signing over the `Instructions` sysvar while excluding the current instruction's signature slice.

### Native SHA-512 (`sha512`) and in-program Ed25519 (`ed25519`)

- `pina::sha512::{hash, hashv}` invokes Solana's native `sol_sha512` syscall (SIMD-0512) on SBF (up to `MAX_HASH_SLICES = 16`).
- **Single-signature verification**: `pina::ed25519::{verify, verify_slices, is_valid, is_valid_slices}` performs strict RFC 8032 in-program Ed25519 verification (`sol_sha512` + `sol_curve_multiscalar_mul`, ~3.5–4.6k CU per signature), rejecting non-canonical scalars/coordinates and all 8 small-order torsion points without requiring the Ed25519 precompile or `Instructions` sysvar introspection.
- **Batch verification (same message)**: `pina::ed25519::{verify_batch_same_message, verify_batch_same_message_slices, is_valid_batch_same_message, is_valid_batch_same_message_slices}` verifies multiple `(pubkey, signature)` pairs over the same message under the cofactored RFC 8032 §5.1.7 / ZIP-215 equation, folding windows of `4..=MAX_BATCH_MSM_SIZE` (`16`) signatures into a single Curve25519 Edwards multiscalar multiplication with deterministic Fiat-Shamir mixing weights while enforcing canonical encodings and rejecting all 8 small-order torsion points.

### Post-quantum primitives (`quantum` + verifier sub-features)

- Never assume `is_signer` implies an on-curve Ed25519 key (`is_on_curve`): PDA authorities and post-quantum account-abstraction wallets sign off-curve.
- Enable `quantum` plus only the verifier sub-features needed (`quantum-winternitz`, `quantum-xmss`, `quantum-falcon`, `quantum-mldsa`) for:
  - Domain-separated identity commitments (`SignatureScheme`, `hash_identity`, `assert_identity_commitment`, `domain_digest`, `verify_by_scheme`, `PqVerifier`).
  - Staged `> 10 KiB` prepared verifying-key accounts (`CreateStagedProgramAccount`, `GrowStagedProgramAccount`, `write_staged_chunk`, `aligned_offset`, `aligned_subslice` / `aligned_subslice_mut`, `assert_staged_ready`, `StagedAccountStatus`).
  - Stateful one-time/XMSS replay protection (`assert_monotonic_leaf`, `assert_stateful_account_non_closable`, and `#[account(..., non_closable)]`). Never close stateful Winternitz or XMSS accounts.
  - Native permutation helpers (`keccak_p1600`, `keccak_f1600`).
- Post-quantum and sysvar safety is enforced directly on stable Rust via `InstructionsView::try_from_account` / `try_from_readonly` (top-level stack height by default), `#[account(..., non_closable)]`, and `pina init`'s `clippy.toml` defaults (`large_stack_arrays`/`large_stack_frames` at 768 B and `disallowed_methods` for `is_on_curve` and unchecked sysvar constructors); see `security/13-quantum-key-exposure/`, `examples/quantum_vault_program/`, and `examples/falcon_vault_program/`.

## Compatibility review

Regenerate and inspect the IDL (`pina generate`) after changing any public account, instruction, event, error, PDA declaration, discriminator value, field layout/capacity, or account ordering/constraint. State every wire-breaking change explicitly and get user approval before proceeding.
