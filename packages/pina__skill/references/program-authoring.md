# Program Authoring

## Schema, discriminator, PDA, and error macros

Use Pina's macros for their exact wire and validation contracts:

- `#[discriminator]` — defines explicit discriminator values (`primitive = u8` default; `u16`, `u32`, `u64` supported). Add `entrypoint` to generate `process_instruction`, `MAX_INSTRUCTION_ACCOUNTS`, and automatic reserved `Migrate` routing (`migrations(...)`, `migrations_max_lamports`, `program_id`, `skip_program_id_check`, `maximum_accounts`, `inline`, plus per-variant `#[dispatch(accounts = ...)]`).
- `#[account(discriminator = Enum)]` — defines discriminator-first, PinaPod-validated zero-copy storage (`*Zc` view). Supports `compact` (with `compact` feature), `migrations` / `migrations = false`, and `validate(with = fn)` (with `validation` feature).
- `#[instruction(discriminator = Enum::Variant)]` — defines typed instruction payloads (`*Zc` view). Supports `compact` (`#[instruction(..., compact)]`), `migrations`, and `validate(with = fn)`.
- `#[event(discriminator = Enum)]` — defines typed event records and generates `emit(|event| ...)` writing `[discriminator][optional version][payload]` to the `Program data:` transaction log (requires `logs` feature). Supports `migrations` and `validate(with = fn)`.
- `#[error]` — maps explicit error discriminants `< 0xFFFF_0000` (`pina::RESERVED_ERROR_CODE_START`) to `ProgramError::Custom(code)`. Pina reserves `0xFFFF_0000..=0xFFFF_FFFF` for `PinaProgramError` and enforces this at compile time.
- `#[pda(seeds = [...], bump = field)]` — generates `<Type>Seeds`, `<Type>SeedsWithBump`, `seeds(...)`, `find_pda` / `try_find_pda` (and `find_pda_const` / `try_find_pda_const` for all-constant seeds), `assert_seeds`, `assert_stored_bump`, fixed loaders (`load_pda`, `load_pda_mut`, `load_checked_pda`, `load_checked_pda_mut`), and compact loaders (`with_stored_bump_pda`, `with_checked_pda`).
- `#[derive(Accounts)]` — converts `(program_id, accounts)` via `AccountsCursor` into named `&'a AccountView`, `&'a mut AccountView`, `Option<&'a AccountView>`, `Option<&'a mut AccountView>`, nested `Accounts` structs, or trailing `#[pina(remaining)]` slices (with `distinct = false` only when a doc comment explains aliasing safety, and `#[pina(unique)]` for full pairwise distinctness).

Always assign explicit discriminator values so reordering enum variants never alters wire bytes.

## Pod numeric, float, fixed-point, and collection types

Fixed schemas accept native integers (`u8`–`u128`, `i8`–`i128`), `bool`, `Address`, `[T; N]` arrays (literal or `const` item lengths), `String<N>` (`PodString<N, 1>`), `Vec<T, N>` (`PodVec<T, N, 2>`), `PodString<N, PFX>` / `PodVec<T, N, PFX>` (`PFX` in `1`, `2`, `4`, `8`), and `Option<T>` for fixed `T`. PinaPod maps multi-byte primitives to alignment-one little-endian wrappers (`PodU16`–`PodU128`, `PodI16`–`PodI128`, `PodBool`).

<!-- {=podArithmeticDescription} -->

Pod integer types deliberately omit Rust's `+`, `-`, `*`, and `/` operators so every on-chain arithmetic operation states its overflow contract explicitly and never panics unexpectedly. Decode and encode values with `.get()` and `.set()` (or `.get_volatile()` and `.set_volatile()` across CPI boundaries), and pick overflow behavior per call:

- `checked_add`, `checked_sub`, `checked_mul`, `checked_div` (and `checked_neg` on signed pods) — return `Option<Self>`, returning `None` on overflow, underflow, or division by zero.
- `wrapping_add`, `wrapping_sub`, `wrapping_mul` (and `wrapping_neg` on signed pods) — modular two's-complement arithmetic.
- `saturating_add`, `saturating_sub`, `saturating_mul` — clamp at `MIN` / `MAX`.

Each Pod integer type provides `ZERO`, `MIN`, and `MAX` constants and `From` conversions with its native integer type.

<!-- {/podArithmeticDescription} -->

### Floats and fixed-point fields

- **`floats` feature**: enables `f32` and `f64` fields backed by `PodF32`/`PodF64` (stored as little-endian IEEE-754 bit patterns; bitwise `PartialEq`/`Eq`/`Hash`, no `Ord` or arithmetic operators). Best for opaque sensor readings or interoperability; avoid consensus-sensitive on-chain float math because SBF has no FPU.
- **`fixed` feature**: enables `FixedI8/16/32/64/128<Frac>` and `FixedU8/16/32/64/128<Frac>` re-exported from `pina::fixed` (`from_bits`/`to_bits`, `from_num`, `checked_*`). Preferred for deterministic fractional math, pricing, and accounting.

## Compact accounts and compact instructions

Enable `compact` (plus `account-resize` for resizing/patching) when variable-length fields should occupy only their active bytes on-chain:

- **Compact accounts (`#[account(discriminator = Enum, compact)]`)**: place fixed header fields first and one or more dynamic tails last (`String<N>`, `Vec<T, N>`, `Option<String<N>>`, `Option<Vec<T, N>>`, `Vec<String<M>, N>`; fixed `Option<T>` stays in the header). Capacities accept integer literals or module-scoped `const` items.
- Apply compact mutations atomically through the generated `*Patch` and `UpdateResizableAccount`; never manually coordinate views, `commit`, and raw reallocation at the call site:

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

- **Compact instructions (`#[instruction(discriminator = Enum::Variant, compact)]`)**: uses the same fixed-header + dynamic-tail wire format for instruction payloads so variable-length memos or post-quantum signatures transmit only active bytes with exact wire-length validation (`try_from_bytes`) and zero trailing padding.
- **Byte buffers**: `Vec<u8, N>` and `PodVec<u8, N, PFX>` lower to native byte buffers (`Uint8Array` in TypeScript, `Uint8List` in Dart, `Vec<u8>` in Rust) and accept `@<file>`, `base64:`, `hex:`/`0x`, and base58 in generated CLIs.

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

| Rule                    | Generated check                                                      |
| ----------------------- | -------------------------------------------------------------------- |
| `signer`                | Requires the transaction signer flag                                 |
| `writable`              | Requires the writable flag on a shared `&AccountView` field          |
| `executable`            | Requires an executable account                                       |
| `address = EXPR`        | Requires one exact address                                           |
| `addresses = EXPR`      | Accepts any address in a slice or array                              |
| `owner = EXPR`          | Requires one exact owner                                             |
| `owners = EXPR`         | Accepts any owner in a slice or array                                |
| `program = EXPR`        | Requires both the program address and executable flag                |
| `sysvar = EXPR`         | Requires both the canonical sysvar address and sysvar owner          |
| `empty`                 | Requires empty account data                                          |
| `not_empty`             | Requires non-empty account data                                      |
| `data_len = EXPR`       | Requires an exact account-data length                                |
| `distinct_from = FIELD` | Requires two present account fields to have different addresses      |
| `error = ERROR`         | Replaces the standard error for every check in that validation group |

Use `&mut AccountView` or `Option<&mut AccountView>` to declare a writable slot. Parsing already enforces writability for those types, so adding `writable` is a compile-time error with a suggested fix. Use the annotation only when a shared reference must still arrive writable.

```rust
#[derive(Accounts)]
#[pina(validate(with = validate_transfer_accounts))]
pub struct TransferAccounts<'a> {
	#[pina(validate(signer))]
	pub authority: &'a AccountView,

	#[pina(validate(owner = ID, not_empty))]
	pub source: &'a mut AccountView,

	#[pina(validate(owner = ID, not_empty, distinct_from = source))]
	pub destination: &'a mut AccountView,

	#[pina(validate(program = token::ID))]
	pub token_program: &'a AccountView,
}

fn validate_transfer_accounts(accounts: &TransferAccounts<'_>) -> ProgramResult {
	if accounts.authority.address() == accounts.destination.address() {
		return Err(TransferError::InvalidAuthority.into());
	}

	Ok(())
}
```

Generated account validation has a stable order: account-slice parsing and implicit writable/duplicate checks; signer, writable, and executable checks; address and owner checks; data checks; cross-field relationships; nested `Accounts` validation; then the struct-level hook. This puts cheap header checks before account-data borrows and gives custom hooks a fully validated input.

Constraints that perform lifecycle work—account creation, PDA discovery, realloc, and close—remain explicit builders or validation calls. They are not hidden in `.validate()`.

<!-- {/pinaAccountValidationRules} -->

<!-- {=pinaValidationAlternativesAndCodegen} -->

The annotations are syntax sugar, not a separate validation engine. Every account rule delegates to the existing `AccountInfoValidation` method with the same name or meaning. You can keep direct validation chains without enabling `validation` or using the new annotations:

```rust
self.authority.assert_signer()?;
self.state
	.assert_owner(&ID)?
	.assert_not_empty()?
	.assert_writable()?;
self.system_program.assert_program(&system::ID)?;
```

You can also write an ordinary function returning `ProgramResult`, call it at the boundary, or manually implement `PinaValidate` when the `validation` feature is enabled. Prefer the form that keeps the security contract easiest to audit.

Codama generation supports both styles. `pina idl` reads declarative `signer` and `writable` rules plus known `address`, `program`, and `sysvar` constants from `#[derive(Accounts)]`. Direct `assert_signer`, `assert_writable`, `assert_address`, and PDA validation-chain inference remains supported, including validation inside module-level helper functions the processor passes an account to, and typed loads of `#[pda]` account types such as `as_account::<T>()`. Runtime-only value bounds, owners, data lengths, relationships, and custom hooks do not have Codama account-meta equivalents; they stay on-chain constraints and do not prevent IDL or client generation.

<!-- {/pinaValidationAlternativesAndCodegen} -->

## Typed account loaders and PDA discipline

Follow this precedence order so data and PDA addresses are validated exactly once under a single borrow guard:

1. **Fixed stored-bump PDA**: `Type::load_pda` / `Type::load_pda_mut` (fast single SHA-256 derivation when the account was created canonically and its namespace prevents shadow accounts), or `Type::load_checked_pda` / `Type::load_checked_pda_mut` (full canonical bump search whenever an untrusted caller selects the account).
2. **Compact stored-bump PDA**: `Type::with_stored_bump_pda` or `Type::with_checked_pda` (closure-scoped borrow).
3. **Non-PDA fixed account**: `account.as_account::<T>(&ID)?` (`LoadedAccount<'a, T>`) or `account.as_account_mut::<T>(&ID)?` (`LoadedAccountMut<'a, T>`).
4. **Non-PDA compact account**: `account.with_compact_account::<T, _>(&ID, |view| ...)`.
5. **Validation-only (no field reads)**: `assert_type::<T>(&ID)` or `assert_compact_type::<T>(&ID)`. Never call `assert_type` before a typed loader.

Always `drop(guard)` before invoking a CPI that touches the same account (`deny_account_borrows_across_cpi` enforces this at compile time). Use distinct byte-string seed prefixes per account type; changing seeds alters PDA addresses and breaks existing accounts.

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
| Close account and return lamports                        | `CloseAccount`                                            | —                            |
| Zero account bytes, close, and return lamports           | `CloseAccountZeroed`                                      | —                            |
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

`ReallocAccountZeroed` has the same field names. Its name records the caller's intent that newly allocated bytes start at zero. The current Solana runtime zero-initializes new bytes for both builders.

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

Close builders expose only `.invoke()` (checked direct mutation, no CPI). Both `CloseAccountZeroed` (`close_account_zeroed`) and `close_with_recipient` zero account data before closing so stale bytes cannot remain observable within the transaction (use `close_without_zeroing` only when deliberately skipping zeroing). Use `send_owned(&ID, amount, recipient)` for direct lamport transfers so program ownership is always verified before debiting.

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

- Validate the token program (`self.token_program.assert_addresses(&[token::ID, token_2022::ID])?`), then load mints and token accounts with `as_token_mint_for_program`, `as_token_account_for_program`, or `as_associated_token_account`.
- Enforce Token-2022 extension policy explicitly via `.assert_no_extensions()?` or `.assert_extensions_allowed(&[...])?` so transfer fees, permanent delegates, or transfer hooks cannot surprise protocol accounting.
- Measure observed vault balance deltas before and after transfer CPIs (and use `token::verified::reconcile_debit` / `reconcile_credit_at_most`) rather than crediting a requested instruction amount. Always reload token accounts after CPI (`require_post_cpi_balance_reload`).
- Invoke token transfers with `token::instructions::TransferChecked::new(...).invoke_with_program(&token_program)?` (or `invoke_signed_with_program`). Drop all account borrow guards before invoking CPIs.

## Sysvars, introspection, Ed25519, SHA-512, and post-quantum crypto

### Sysvars and instruction introspection (`pina::introspection`)

- Prefer checked Pinocchio sysvar loaders (`Clock::from_account_view`, `Rent::from_account_view`, `Instructions::try_from`) over raw byte constructors; reserve `assert_sysvar(&pina_sdk_ids::sysvar::<name>::ID)` for deliberate raw reads.
- Always pair `Instructions`-sysvar authorization helpers (`assert_current_instruction_program_id`, `assert_preceding_instruction_program_id`, `with_instruction_at`, `with_preceding_instruction`, `get_instruction_program_id`, `get_preceding_instruction_program_id`, `hash_instructions_sysvar_excluding*`) with `pina::introspection::assert_top_level_instruction()` so nested CPIs (including self-CPI) cannot spoof top-level companion instructions.
- Use `hash_instructions_sysvar_excluding_current_ix_data` for single-syscall SHA-256 transaction-digest signing over the `Instructions` sysvar while excluding the current instruction's signature slice.

### Native SHA-512 (`sha512`) and strict in-program Ed25519 (`ed25519`)

- `pina::sha512::{hash, hashv}` invokes Solana's native `sol_sha512` syscall (SIMD-0512) on SBF (up to `MAX_HASH_SLICES = 16`).
- `pina::ed25519::{verify, verify_slices, is_valid, is_valid_slices}` performs strict RFC 8032 in-program Ed25519 verification (`sol_sha512` + `sol_curve_multiscalar_mul`, ~3.8–4.6k CU per signature), rejecting non-canonical scalars/coordinates and all 8 small-order torsion points without requiring the Ed25519 precompile or `Instructions` sysvar introspection.

### Post-quantum primitives (`quantum` + verifier sub-features)

- Never assume `is_signer` implies an on-curve Ed25519 key (`is_on_curve`): PDA authorities and post-quantum account-abstraction wallets sign off-curve.
- Enable `quantum` plus only the verifier sub-features needed (`quantum-winternitz`, `quantum-xmss`, `quantum-falcon`, `quantum-mldsa`) for:
  - Domain-separated identity commitments (`SignatureScheme`, `hash_identity`, `assert_identity_commitment`, `domain_digest`, `verify_by_scheme`, `PqVerifier`).
  - Staged `> 10 KiB` prepared verifying-key accounts (`CreateStagedProgramAccount`, `GrowStagedProgramAccount`, `write_staged_chunk`, `aligned_offset`, `aligned_subslice` / `aligned_subslice_mut`, `assert_staged_ready`, `StagedAccountStatus`).
  - Stateful one-time/XMSS replay protection (`assert_monotonic_leaf`, `assert_stateful_account_non_closable`, and `#[account(non_closable)]`). Never close stateful Winternitz or XMSS accounts.
  - Native permutation helpers (`keccak_p1600`, `keccak_f1600`).
- Post-quantum and sysvar safety is enforced directly on stable Rust via `InstructionsView::try_from_account` (top-level stack height by default), `#[account(non_closable)]`, and `pina init`'s `clippy.toml` defaults (`large_stack_arrays`/`large_stack_frames` at 768 B and `disallowed_methods` for `is_on_curve` and unchecked sysvar constructors); see `security/13-quantum-key-exposure/`, `examples/quantum_vault_program/`, and `examples/falcon_vault_program/`.

## Compatibility review

Regenerate and inspect the IDL (`pina generate`) after changing any public account, instruction, event, error, PDA declaration, discriminator value, field layout/capacity, or account ordering/constraint. State every wire-breaking change explicitly and get user approval before proceeding.
