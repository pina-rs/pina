# Declarative Validation

<!-- {=pinaValidationOverview} -->

Pina's opt-in `validation` feature adds allocation-free application validation to `#[account]`, `#[instruction]`, `#[event]`, and `#[derive(Accounts)]`. Add it to the program dependency:

```toml
[dependencies]
pina = { version = "0.27.0", features = ["validation"] }
```

Each annotated macro generates a `PinaValidate` implementation with `fn validate(&self) -> ProgramResult`. Validation fails fast with the first Solana `ProgramError`; it does not allocate, collect an error tree, deserialize into a second value, or use dynamic dispatch.

Pina runs generated validation automatically after structural decoding in `try_from_bytes`, after fixed or compact initialization, after compact updates, and after `#[derive(Accounts)]` parses the received account slice. Failed initialization leaves the destination zeroed. Call `.validate()` directly when validating an already-borrowed value.

Mutating a fixed view can invalidate a previously checked rule, so validate again before emitting an event or committing application state when the mutation itself must be checked. Compact updates return an error when the completed representation violates an application rule. Always propagate that error with `?`; Solana transaction rollback is what restores the pre-update bytes and any earlier rent movement.

<!-- {/pinaValidationOverview} -->

## Value Rules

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

## Instruction Account Rules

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

## Manual Validation and Codama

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

<!-- {=pinaValidationBeforeAfter} -->

## Manual vs. Declarative Validation

Boundary checks can be written directly inside each processor:

```rust
let args = TransferInstruction::try_from_bytes(data)?;
if args.amount() == 0 || args.amount() > 1_000_000 {
	return Err(TransferError::InvalidAmount.into());
}

self.authority.assert_signer()?;
self.source.assert_owner(&ID)?.assert_not_empty()?;
self.token_program.assert_program(&token::ID)?;
```

With capability handles and the `validation` feature enabled, signer and writable privileges live in the field types while value, owner, and program checks live beside the fields so `try_from_bytes` and `#[derive(Accounts)]` enforce them automatically before `process` runs:

```rust
#[instruction(discriminator = Instruction::Transfer)]
pub struct TransferInstruction {
	#[pina(validate(
		value >= 1 && value <= 1_000_000,
		error = TransferError::InvalidAmount
	))]
	pub amount: u64,
}

#[derive(Accounts)]
pub struct TransferAccounts<'a> {
	pub authority: SignerAccount<'a>,

	#[pina(validate(owner = ID, not_empty))]
	pub source: WritableAccount<'a>,

	#[pina(validate(program = token::ID))]
	pub token_program: ReadonlyAccount<'a>,
}
```

The generated code calls the same validation primitives as the manual form. Annotations are removable syntax sugar rather than a second security model.

<!-- {/pinaValidationBeforeAfter} -->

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
