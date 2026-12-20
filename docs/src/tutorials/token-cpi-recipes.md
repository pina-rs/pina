# Token CPI Recipes

This page collects idiomatic SPL Token and Token-2022 patterns supported by Pina:

- `TokenProgramHandle` and typestate Token-2022 extension policies
- observed-delta transfer reconciliation (`reconcile_debit` / `reconcile_credit_at_most`)
- token `Batch`
- token `UnwrapLamports`
- token `WithdrawExcessLamports`
- token-2022 `Reallocate`

All examples assume the `token` feature is enabled in your program crate:

```toml
pina = { version = "...", features = ["derive", "logs", "token"] }
```

## Before you invoke token CPIs

Keep the runtime and type-level rules explicit in Pina:

- declare accounts with capability handles (`ReadonlyAccount<'a>`, `WritableAccount<'a>`, `SignerAccount<'a>`, `WritableSignerAccount<'a>`) so writability, signatures, and duplicate-mutable rejection are enforced at parse time
- verify the token program once with `TokenProgramHandle::verify_readonly` (or `verify` / `verify_any` / `verify_legacy` / `verify_token_2022`), which proves `executable` and canonical SPL Token / Token-2022 identity and scopes every subsequent token load and CPI to that single program
- declare an explicit Token-2022 extension policy (`.assert_no_extensions()?`, `.assert_ata_default_extensions()?`, `.assert_extensions_allowed(&[...])?`, or `.allow_any_extensions()`) on every multi-program or Token-2022 mint/account load
- drop every borrow guard (`as_account`, `as_account_mut`, `load_pda*`, `load_mint`, `load_account`, `load_associated_token_account`, `as_token_*`) before any CPI that touches the same account

Because typed loaders hold Solana's runtime borrow open until dropped, always copy out the fields you need and end the guard's scope before invoking a CPI.

## `TokenProgramHandle` and typestate Token-2022 policies

`TokenProgramHandle` verifies that a supplied token program account is executable and matches an allowed canonical token program (`token::ID`, `token_2022::ID`, or both). Scoping loads and CPIs through that handle prevents mixing SPL Token and Token-2022 accounts within one operation while letting multi-token instructions (such as AMM swaps) hold two independent verified handles side by side.

Every multi-program or Token-2022 loader (`TokenProgramHandle::load_mint`, `load_account`, `load_associated_token_account`, as well as `AsTokenAccount::as_token_mint_for_program`, `as_token_account_for_program`, `as_associated_token_account`, `as_token_2022_mint`, and `as_token_2022_account`) returns a `#[must_use]` unchecked typestate guard (`UncheckedTokenMintRef`, `UncheckedTokenAccountRef`, `UncheckedToken2022MintRef`, or `UncheckedToken2022AccountRef`). Mint and token-account fields are intentionally unavailable until you choose an extension policy:

| Policy method                         | Applicable types | Behavior                                                                                             |
| ------------------------------------- | ---------------- | ---------------------------------------------------------------------------------------------------- |
| `.assert_no_extensions()?`            | Mint & Account   | Rejects any Token-2022 extension (recommended default for mints in escrow/vault protocols)           |
| `.assert_ata_default_extensions()?`   | Account only     | Accepts only `ATA_DEFAULT_EXTENSIONS` (`ImmutableOwner`), matching standard Token-2022 ATAs          |
| `.assert_extensions_allowed(&[...])?` | Mint & Account   | Requires every extension on the account to appear in the caller's explicit `ExtensionType` allowlist |
| `.allow_any_extensions()`             | Mint & Account   | Explicit opt-in regardless of extensions (for example, post-CPI balance checks or refunds)           |

Legacy SPL Token accounts carry no extensions and satisfy every policy automatically.

```rust
use pina::Address;
use pina::ProgramResult;
use pina::ReadonlyAccount;
use pina::SignerAccount;
use pina::WritableAccount;
use pina::token;
use pina::token::TokenProgramHandle;
use pina::token::verified::reconcile_credit_at_most;
use pina::token_2022;

const ALLOWED_TOKEN_PROGRAMS: [Address; 2] = [token::ID, token_2022::ID];

fn deposit_to_vault(
	token_program_account: &ReadonlyAccount<'_>,
	mint_account: &ReadonlyAccount<'_>,
	source_ata: &WritableAccount<'_>,
	vault_ata: &WritableAccount<'_>,
	depositor: &SignerAccount<'_>,
	vault_owner: &Address,
	amount: u64,
) -> ProgramResult {
	// Verify executable + canonical SPL Token or Token-2022 once.
	let token_program =
		TokenProgramHandle::verify_readonly(token_program_account, &ALLOWED_TOKEN_PROGRAMS)?;

	// Typestate mint check: fields are unavailable until an extension policy is declared.
	let decimals = {
		let mint = token_program
			.load_mint(mint_account.as_unchecked_account_view())?
			.assert_no_extensions()?;
		mint.decimals()
	};

	// Validate canonical ATAs with the default ATA extension policy, then drop borrows before CPI.
	drop(
		token_program
			.load_associated_token_account(
				source_ata.as_unchecked_account_view(),
				depositor.address(),
				mint_account.address(),
			)?
			.assert_ata_default_extensions()?,
	);
	let vault_before = token_program
		.load_associated_token_account(
			vault_ata.as_unchecked_account_view(),
			vault_owner,
			mint_account.address(),
		)?
		.assert_ata_default_extensions()?
		.amount();

	// Invoke TransferChecked through the same verified token program handle.
	token_program.transfer_checked(
		source_ata.as_unchecked_account_view(),
		mint_account.as_unchecked_account_view(),
		vault_ata.as_unchecked_account_view(),
		depositor.as_unchecked_account_view(),
		amount,
		decimals,
		&[],
	)?;

	// Re-read post-CPI balance and reconcile the observed vault credit.
	let vault_after = token_program
		.load_account(vault_ata.as_unchecked_account_view())?
		.allow_any_extensions()
		.amount();
	reconcile_credit_at_most(vault_before, vault_after, amount)?;

	Ok(())
}
```

When you intentionally accept specific Token-2022 extensions directly through `AsTokenAccount` (which is implemented on `ReadonlyAccount`, `WritableAccount`, and `AccountView`), pass an explicit allowlist:

```rust
use pina::AsTokenAccount;
use pina::ProgramResult;
use pina::ReadonlyAccount;
use pina::token_2022::state::ExtensionType;

fn load_token_2022_account_with_memo(account: &ReadonlyAccount<'_>) -> ProgramResult {
	// `as_token_2022_account()` returns `UncheckedToken2022AccountRef<'_>`.
	let token_account = account
		.as_token_2022_account()?
		.assert_extensions_allowed(&[ExtensionType::ImmutableOwner, ExtensionType::MemoTransfer])?;
	let _balance = token_account.base.amount();
	Ok(())
}
```

Use `pina::token::verified::reconcile_debit(before, after, amount)` when verifying that a vault debited by _exact_ `amount`, and `reconcile_credit_at_most(before, after, amount)` when verifying a destination balance where Token-2022 transfer fees or hooks may credit less than the requested transfer.

## Token `Batch`

`pina::token::instructions::Batch` lets you serialize multiple SPL token instructions into one token-program batch CPI. Size the stack buffers to the exact instructions you enqueue (keeping well under Solana's 4 KiB SBF stack frame limit rather than allocating `Batch::MAX_DATA_LEN`), and note that `Batch::invoke_unchecked` is `unsafe` because `pinocchio-token` validates account borrows during `into_batch` rather than when invoking the batch. Programs that deny `unsafe_code` should invoke individual token CPIs instead.

```rust
use core::mem::MaybeUninit;

use pina::InstructionAccount;
use pina::ProgramResult;
use pina::ReadonlyAccount;
use pina::SignerAccount;
use pina::WritableAccount;
use pina::pinocchio::cpi::CpiAccount;
use pina::token::instructions::Batch;
use pina::token::instructions::InitializeAccount3;
use pina::token::instructions::InitializeMint2;
use pina::token::instructions::IntoBatch;

fn initialize_mint_and_vault(
	mint: &WritableAccount<'_>,
	vault: &WritableAccount<'_>,
	mint_authority: &SignerAccount<'_>,
	vault_owner: &ReadonlyAccount<'_>,
) -> ProgramResult {
	let mut data = [MaybeUninit::<u8>::uninit(); 128];
	let mut instruction_accounts = [const { MaybeUninit::<InstructionAccount>::uninit() }; 4];
	let mut accounts = [const { MaybeUninit::<CpiAccount>::uninit() }; 4];

	let mut batch = Batch::new(&mut data, &mut instruction_accounts, &mut accounts)?;

	InitializeMint2::new(
		mint.as_unchecked_account_view(),
		9,
		mint_authority.address(),
		Some(mint_authority.address()),
	)
	.into_batch(&mut batch)?;

	InitializeAccount3::new(
		vault.as_unchecked_account_view(),
		mint.as_unchecked_account_view(),
		vault_owner.address(),
	)
	.into_batch(&mut batch)?;

	// SAFETY: None of the batched accounts were borrowed between `into_batch`
	// and this invocation.
	unsafe { batch.invoke_unchecked() }
}
```

Use `Batch` when:

- all instructions target the same token program
- you can size the stack buffers to the exact instructions up front
- your crate permits audited `unsafe` blocks for `invoke_unchecked` (or `invoke_with_program_unchecked` / `invoke_signed_with_program_unchecked`)

## Token `UnwrapLamports`

`UnwrapLamports` transfers lamports out of a wrapped-native token account. Use `Amount::All` to unwrap everything or `Amount::Some(amount)` for a partial unwrap.

```rust
use pina::ProgramResult;
use pina::SignerAccount;
use pina::WritableAccount;
use pina::token::instructions::Amount;
use pina::token::instructions::UnwrapLamports;

fn unwrap_all_native_sol(
	source: &WritableAccount<'_>,
	destination: &WritableAccount<'_>,
	authority: &SignerAccount<'_>,
) -> ProgramResult {
	UnwrapLamports::new(
		source.as_unchecked_account_view(),
		destination.as_unchecked_account_view(),
		authority.as_unchecked_account_view(),
		Amount::All,
	)
	.invoke()
}
```

This is the right helper when the source account is a wrapped SOL token account and you want to move lamports back out to a system account.

## Token `WithdrawExcessLamports`

`WithdrawExcessLamports` is the "rescue stray SOL" helper. It moves lamports that were sent to a token-owned account by mistake while leaving the required rent-exempt balance behind.

```rust
use pina::ProgramResult;
use pina::SignerAccount;
use pina::WritableAccount;
use pina::token::instructions::WithdrawExcessLamports;

fn rescue_stray_sol(
	source: &WritableAccount<'_>,
	destination: &WritableAccount<'_>,
	authority: &SignerAccount<'_>,
) -> ProgramResult {
	WithdrawExcessLamports::new(
		source.as_unchecked_account_view(),
		destination.as_unchecked_account_view(),
		authority.as_unchecked_account_view(),
	)
	.invoke()
}
```

Reach for this when the source account is still a token-program-owned account and you want to keep it valid instead of closing it.

## Token-2022 `Reallocate`

`Reallocate` grows a token-2022 account so it can hold additional extension state. The payer funds the extra rent, the system program is passed explicitly, and the owner/delegate still authorizes the change. For a single-owner authority, specify the `MultisigSigner` type parameter (`Reallocate::<&AccountView>::new(...)`):

```rust
use pina::AccountInfoValidation;
use pina::AccountView;
use pina::ProgramResult;
use pina::ReadonlyAccount;
use pina::SignerAccount;
use pina::WritableAccount;
use pina::WritableSignerAccount;
use pina::system;
use pina::token_2022;
use pina::token_2022::instructions::Reallocate;
use pina::token_2022::state::ExtensionType;

fn enable_token_extensions(
	account: &WritableAccount<'_>,
	payer: &WritableSignerAccount<'_>,
	system_program: &ReadonlyAccount<'_>,
	owner: &SignerAccount<'_>,
) -> ProgramResult {
	system_program.assert_program(&system::ID)?;

	let extensions = [ExtensionType::MemoTransfer, ExtensionType::TransferHook];

	Reallocate::<&AccountView>::new(
		&token_2022::ID,
		account.as_unchecked_account_view(),
		payer.as_unchecked_account_view(),
		system_program.as_unchecked_account_view(),
		owner.as_unchecked_account_view(),
		&extensions,
	)
	.invoke()
}
```

Use this before initializing or relying on token-2022 extensions that require additional account space.

## Practical token CPI rules

Keep these patterns in mind whenever invoking SPL Token or Token-2022 instructions:

- declare writable accounts as `WritableAccount<'a>` / `WritableSignerAccount<'a>` and signers as `SignerAccount<'a>` / `WritableSignerAccount<'a>` in `#[derive(Accounts)]` so writability, signatures, and symmetric non-aliasing are enforced at parse time
- verify the token program once with `TokenProgramHandle::verify_readonly` (or `verify` / `verify_any` / `verify_legacy` / `verify_token_2022`) and route `load_mint`, `load_account`, `load_associated_token_account`, `transfer`, `transfer_checked`, `mint_to`, `burn`, and `close_account` through that handle
- keep borrow guards (`as_account`, `as_account_mut`, `load_pda*`, `load_mint`, `load_account`, `as_token_*`) short-lived and drop them before any token CPI that touches the same account
- `as_token_mint()` and `as_token_account()` require the original SPL Token owner and return readable `Ref<...>` views directly
- `as_token_2022_mint()`, `as_token_2022_account()`, `as_token_mint_for_program()`, `as_token_account_for_program()`, and `as_associated_token_account()` return `#[must_use]` `UncheckedToken*Ref` typestate guards that require `.assert_no_extensions()?`, `.assert_ata_default_extensions()?`, `.assert_extensions_allowed(&[...])?`, or `.allow_any_extensions()` before reading fields
- use `assert_owner()` or `assert_associated_token_address()` only for validation-only paths that do not need typed token state

For a larger end-to-end token flow, see the [`token-escrow` tutorial](./token-escrow.md).
