# `pina_macros`

<p align="center">
	<img
		src="https://raw.githubusercontent.com/pina-rs/pina/main/.github/assets/logo.png"
		alt="Pina: a pineapple made from interlocking ribbons"
		width="140"
	>
</p>

<!-- {=cratePinaMacrosOverview} -->

`pina_macros` provides the procedural macros re-exported by `pina`: `#[discriminator]` (including `entrypoint` routing and reserved `Migrate` dispatch), `#[account]` (fixed and compact schemas, `migrations`), `#[instruction]` (fixed and compact payloads, `migrations`), `#[event]` (`emit` helpers and versioned logs), `#[pda]` (seed builders and checked PDA loaders), `#[error]` (compile-time reserved-range enforcement), and `#[derive(Accounts)]` (alias-checked positional, optional, nested, and `remaining` account parsers with optional `#[pina(validate(...))]` rules).

<!-- {/cratePinaMacrosOverview} -->

<!-- {=crateReadmeBadgeRow:"pina_macros"} -->

<p align="center">
	<a href="https://crates.io/crates/pina_macros"><img alt="Crates.io" src="https://img.shields.io/badge/crates.io-pina__macros-orange?logo=rust&style=flat-square"></a>
	<a href="https://docs.rs/pina_macros/"><img alt="Docs.rs" src="https://img.shields.io/badge/docs.rs-pina__macros-1f425f?logo=docs.rs&style=flat-square"></a>
	<a href="https://github.com/pina-rs/pina/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/pina-rs/pina/ci.yml?label=CI&logo=githubactions&style=flat-square"></a>
	<a href="https://codecov.io/gh/pina-rs/pina"><img alt="Coverage" src="https://img.shields.io/codecov/c/github/pina-rs/pina?label=coverage&logo=codecov&style=flat-square"></a>
	<a href="https://opensource.org/license/apache-2.0"><img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-blue?logo=apache&style=flat-square"></a>
</p>

<!-- {/crateReadmeBadgeRow} -->

## Installation

Most projects should depend on `pina` and use the re-exported macros.

```bash
cargo add pina --features compact,validation
```

For direct macro crate usage:

```bash
cargo add pina_macros --features compact,validation
```

## Macros

- `#[discriminator]`: defines a typed discriminator enum (`u8`, `u16`, `u32`, `u64`), with optional `entrypoint` routing and reserved `Migrate` dispatch.
- `#[account]`: defines discriminator-first fixed or compact account POD structs, generated loaders, and versioned `migrations`.
- `#[instruction]`: defines discriminator-first fixed or compact instruction data POD structs and versioned `migrations`.
- `#[event]`: defines discriminator-first event POD structs with `emit` helpers and versioned logs.
- `#[pda]`: defines typed PDA seed builders, validators, and one-pass fixed (`load_pda*`, `load_checked_pda*`) and compact (`with_stored_bump_pda`, `with_checked_pda`) loaders.
- `#[error]`: maps custom enums to `ProgramError::Custom(code)` with compile-time reserved-range enforcement.
- `#[derive(Accounts)]`: parses `&mut [AccountView]` into named structs of shared, mutable, optional, nested, and `remaining` account references with automatic duplicate-mutable rejection.

## Common usage

```rust
use pina::*;

#[discriminator(entrypoint)]
pub enum Instruction {
	Initialize = 0,
}

#[instruction(discriminator = Instruction::Initialize)]
pub struct InitializeInstruction {
	pub bump: u8,
}

#[derive(Accounts)]
pub struct InitializeAccounts<'a> {
	pub payer: &'a AccountView,
	pub state: &'a mut AccountView,
	pub system_program: &'a AccountView,
}

#[error]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExampleError {
	InvalidAuthority = 6000,
}
```

## Attribute options

### `#[discriminator(...)]`

- `primitive = u8|u16|u32|u64` (defaults to `u8`)
- `entrypoint` (generates `dispatch_entrypoint!` routing and optional `#[dispatch(accounts = ...)]` / `#[dispatch(process = ...)]` variant overrides)
- `migrations` (reserves `Migrate = 0xff` / `0xffff` / `0xffff_ffff` when paired with `entrypoint`)
- `crate = ::pina` (defaults to `::pina`)
- `final` (omits `#[non_exhaustive]`)

### `#[account(...)]`, `#[instruction(...)]`, `#[event(...)]`

- `discriminator = PathToEnum` (or `PathToEnum::Variant`)
- `variant = EnumVariant` (optional; defaults to inferred struct name; cannot be combined with a `discriminator` path that already names a variant)
- `crate = ::pina` (optional)
- `compact` (on `#[account]` and `#[instruction]`; requires the `compact` feature; generates checked read and patch APIs for trailing compact fields)
- `migrations` (enables versioned migration envelopes and transitions checked against `migrations/manifest.json`)
- `validate(with = function)` (requires `validation`; runs after generated field rules)

### `#[error(...)]`

- `crate = ::pina` (optional)
- `final` (omits `#[non_exhaustive]`)

<!-- {=pinaReservedErrorRange} -->

Pina reserves the custom error codes `0xFFFF_0000..=0xFFFF_FFFF` for its framework errors (`PinaProgramError`), so a client can always tell a program's own error from a framework one. Every `#[error]` variant must use a discriminant below `0xFFFF_0000` (`pina::RESERVED_ERROR_CODE_START`). The macro checks each explicit and implicit discriminant at compile time and rejects a variant in the reserved range; the check emits no code, so it costs no compute units and does not change program size.

<!-- {/pinaReservedErrorRange} -->

### `#[derive(Accounts)]`

- Supports one lifetime parameter.
- Supports `&'a AccountView`, `&'a mut AccountView`, `Option<&'a AccountView>`, `Option<&'a mut AccountView>`, nested `Accounts` structs, `&'a [AccountView]`, and `&'a mut [AccountView]` fields.
- Automatically rejects duplicate addresses across mutable slots; mark read-only or mixed slots with `#[pina(unique)]` when aliasing must also be rejected across non-mutable accounts.
- Supports `#[pina(remaining)]` on a single trailing field to capture remaining accounts. Mutable trailing addresses are distinct by default; `#[pina(remaining, distinct = false)]` permits duplicates only with a documented safety invariant.
- Supports `#[pina(crate = ::pina)]` on the struct to override the crate path.
- Supports `#[pina(validate(with = function))]` on the struct and `#[pina(validate(...))]` on account fields when `validation` is enabled.

## Declarative Validation

<!-- {=pinaValidationOverview} -->

Pina's opt-in `validation` feature adds allocation-free application validation to `#[account]`, `#[instruction]`, `#[event]`, and `#[derive(Accounts)]`. Add it to the program dependency:

```toml
[dependencies]
pina = { version = "0.26.0", features = ["validation"] }
```

Each annotated macro generates a `PinaValidate` implementation with `fn validate(&self) -> ProgramResult`. Validation fails fast with the first Solana `ProgramError`; it does not allocate, collect an error tree, deserialize into a second value, or use dynamic dispatch.

Pina runs generated validation automatically after structural decoding in `try_from_bytes`, after fixed or compact initialization, after compact updates, and after `#[derive(Accounts)]` parses the received account slice. Failed initialization leaves the destination zeroed. Call `.validate()` directly when validating an already-borrowed value.

Mutating a fixed view can invalidate a previously checked rule, so validate again before emitting an event or committing application state when the mutation itself must be checked. Compact updates return an error when the completed representation violates an application rule. Always propagate that error with `?`; Solana transaction rollback is what restores the pre-update bytes and any earlier rent movement.

<!-- {/pinaValidationOverview} -->

### Value Rules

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

### Instruction Account Rules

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

### Manual Alternatives and Codama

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

<!-- {=pinaValidationExampleGuide} -->

## Complete Boundary-Validation Example

The `examples/validation_program` project uses the feature across every supported macro boundary:

| Boundary             | Example coverage                                                                             |
| -------------------- | -------------------------------------------------------------------------------------------- |
| Instruction data     | Numeric bounds, bounded strings, exact vector lengths, custom errors, and a cross-field hook |
| Instruction accounts | Signer, writable, owner, program, empty, non-empty, distinct-account rules, and struct hooks |
| Stored account state | Numeric bounds and a hook that keeps the minimum no greater than the maximum                 |
| Events               | Numeric, string, and vector constraints plus a hook that rejects duplicate approvals         |

The processor also keeps one policy rule explicit because it combines decoded instruction data with loaded account state. That distinction is intentional: annotations validate one received value or account list, while ordinary Rust remains the clearest place for rules spanning multiple boundaries.

Run its native and deployed-program tests from the repository root:

```bash
devenv shell -- cargo test -p validation_program
devenv shell -- pina test --project examples/validation_program
```

The existing `events_program` also enables `validation` and applies event rules without changing its transport-focused structure. It is the smaller reference for adding validation to an established program.

<!-- {/pinaValidationExampleGuide} -->

## Notes

- Generated instructions, events, and ordinary accounts accept audited scalars, addresses, byte arrays, bounded `String` and `Vec` fields, and recursively fixed `Option` fields. PinaPod supplies alignment-one storage and load-bearing validation.
- `#[account(compact)]` accepts a final suffix made from `String<N>`, `Vec<T, N>` for fixed `T`, `Option<String<N>>`, `Option<Vec<T, N>>` for fixed `T`, and `Vec<String<M>, N>`. Fixed `Option<T>` fields stay in the header. Unsupported nesting produces a compile-time error that lists these forms.
- A fixed `#[account]` with `#[pda(bump = ...)]` generates `load_pda` / `load_pda_mut` (verifying the stored bump) and `load_checked_pda` / `load_checked_pda_mut` (re-deriving and enforcing the canonical bump). Both validate the typed representation and PDA address in one pass.
- A compact `#[account]` with `#[pda(bump = ...)]` generates `with_stored_bump_pda` and `with_checked_pda`. Both validate compact data and the PDA address during one runtime borrow: `with_stored_bump_pda` derives the address once from the stored bump, while `with_checked_pda` searches for the canonical bump and so also rejects a shadow account created at a noncanonical bump.
- Use `PodString<N, PFX>` or `PodVec<T, N, PFX>` for an explicit `1`, `2`, `4`, or `8` byte prefix. Prefix widths are const arguments, not macro attributes.
- The macros are designed for `no_std` Solana program crates.
- If you use `pina`, these macros are available directly without importing `pina_macros`.
