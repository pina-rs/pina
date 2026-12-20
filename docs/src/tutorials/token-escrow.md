# Token Escrow Tutorial

This tutorial walks through building a trustless token exchange between two parties using a PDA-owned vault account (modeled on `examples/escrow_program`), using Pina's capability handles, `TokenProgramHandle`, typestate Token-2022 extension policies, and typed account closing.

## How the escrow works

1. **Make** — the maker deposits token A into a PDA-owned vault and records the desired amount of token B in an escrow state account.
2. **Take** — the taker sends token B to the maker, the vault releases token A to the taker, and both the vault and escrow close with rent returned to the maker.
3. **Cancel** — the maker aborts the offer before a taker appears: the vault returns the full token A balance to the maker, and both the vault and escrow close with rent returned to the maker.

No party needs to trust the other. The program enforces the exchange atomically: either both transfers happen or neither does.

## Project setup

The escrow program enables the `token` feature for SPL Token and Token-2022 helpers:

```toml
[dependencies]
pina = { workspace = true, features = ["logs", "token", "derive"] }

[dev-dependencies]
mollusk-svm = { workspace = true }
```

The `token` feature unlocks `TokenProgramHandle`, typestate Token-2022 extension guards, and CPI wrappers for SPL Token, Token-2022, and Associated Token Account operations.

## Program ID and discriminators

```rust
use pina::token::TokenProgramHandle;
use pina::*;

declare_id!("4ibrEMW5F6hKnkW4jVedswYv6H6VtwPN6ar6dvXDN1nT");

#[discriminator(entrypoint)]
pub enum EscrowInstruction {
	Make = 1,
	Take = 2,
	Cancel = 3,
}

#[discriminator]
pub enum EscrowAccount {
	EscrowState = 1,
}
```

Two discriminator enums serve different purposes. `EscrowInstruction` carries `entrypoint`, which generates the router for `dispatch_entrypoint!(EscrowInstruction)`. `EscrowAccount` tags on-chain account data so the program verifies it is reading the right account type.

## Custom errors

The `#[error]` macro converts an enum into a set of `ProgramError::Custom` error codes:

```rust
#[error]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscrowError {
	/// The token accounts do not match the offer's recorded mint and maker.
	OfferKeyMismatch = 0,
	/// A supplied token account is not the one the offer references.
	TokenAccountMismatch = 1,
	/// One side of the offer is zero, so the exchange gives value away.
	EmptyOffer = 2,
}
```

Each variant's numeric value becomes the custom error code. Return it from any processor via `Err(EscrowError::EmptyOffer.into())`.

Wire values are part of the program ABI: add a new variant with the next value instead of reusing an existing code, and give every variant a doc comment, because the generated IDL uses it as the message that clients and explorers display. `Make` returns `EmptyOffer` before any CPI when either side of the offer is zero, so a fat-fingered amount cannot hand token A over for nothing.

## Escrow state account and PDA seeds

The `#[account]` macro defines the on-chain state layout, and `#[pda]` declares the typed PDA seeds once on the account struct:

```rust
/// Seed prefix for escrow PDAs.
const SEED_PREFIX: &[u8] = b"escrow";

#[account(discriminator = EscrowAccount)]
#[pda(seeds = [SEED_PREFIX, maker: Address, seed: u64], bump = bump)]
pub struct EscrowState {
	pub maker: Address,
	pub mint_a: Address,
	pub mint_b: Address,
	/// The amount of token A that was sent by sender.
	pub amount_a: u64,
	/// The amount of token B to be received by the recipient.
	pub amount_b: u64,
	pub seed: u64,
	pub bump: u8,
}
```

`#[account]` auto-injects the discriminator field as the first byte (set to `EscrowAccount::EscrowState`), implements `ClosableAccount` (so `EscrowState` can be closed through `close_account_typed::<EscrowState>`), and derives PinaPod's native-schema machinery. `EscrowStateZc` is the generated zero-copy storage view whose multi-byte integers are alignment-one little-endian wrappers (`PodU64`).

`#[pda]` generates:

- `EscrowState::seeds(maker, seed)` — a typed seeds struct with `as_slices()` (without bump) and `with_bump(bump)` (with bump).
- `EscrowState::try_find_pda(...)` / `find_pda(...)` — canonical PDA derivation.
- `EscrowState::load_pda` / `load_pda_mut` (single stored-bump derivation), `EscrowState::load_checked_pda` / `load_checked_pda_mut` (canonical bump search), and `EscrowState::assert_seeds`.

Supported seed types are `Address`, `u8`, `u16`, `u32`, `u64`, `[u8; N]`, and `const &[u8]` references.

## Instruction data

```rust
#[instruction(discriminator = EscrowInstruction::Make)]
pub struct MakeInstruction {
	pub seed: u64,
	pub amount_a: u64,
	pub amount_b: u64,
	pub bump: u8,
}

#[instruction(discriminator = EscrowInstruction::Take)]
pub struct TakeInstruction {}

#[instruction(discriminator = EscrowInstruction::Cancel)]
pub struct CancelInstruction {}
```

`MakeInstruction` carries the parameters needed to set up the escrow. `TakeInstruction` and `CancelInstruction` have no payload beyond their discriminator byte.

## Make: accounts and validation

Declare account privileges directly in the struct using capability handles (`WritableSignerAccount<'a>`, `WritableAccount<'a>`, and `ReadonlyAccount<'a>`):

```rust
#[derive(Accounts, Debug)]
pub struct MakeAccounts<'a> {
	pub maker: WritableSignerAccount<'a>,
	pub mint_a: ReadonlyAccount<'a>,
	pub mint_b: ReadonlyAccount<'a>,
	pub maker_ata_a: WritableAccount<'a>,
	pub escrow: WritableAccount<'a>,
	pub vault: WritableAccount<'a>,
	pub associated_token_program: ReadonlyAccount<'a>,
	pub system_program: ReadonlyAccount<'a>,
	pub token_program: ReadonlyAccount<'a>,
}
```

Accounts are listed in the exact positional order clients must provide them. `#[derive(Accounts)]` enforces signer and writable privileges plus symmetric non-aliasing across every mutable handle at parse time with zero runtime overhead, and `pina idl` infers signer and writable flags directly from the handle types.

The processor verifies `TokenProgramHandle` once and checks every mint, ATA, and extension policy before mutating state:

```rust
const SPL_PROGRAM_IDS: [Address; 2] = [token::ID, token_2022::ID];

impl<'a> ProcessAccountInfos<'a> for MakeAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = MakeInstruction::try_from_bytes(data)?;
		if args.amount_a.get() == 0 || args.amount_b.get() == 0 {
			return Err(EscrowError::EmptyOffer.into());
		}

		let maker_address = *self.maker.address();
		let escrow_seeds = EscrowState::seeds(&maker_address, args.seed.get());

		// Verify program accounts (executable + canonical ID) before mutating anything.
		// `self.maker` (`WritableSignerAccount`) and writable slots are already enforced
		// by `#[derive(Accounts)]`.
		let token_program =
			TokenProgramHandle::verify_readonly(&self.token_program, &SPL_PROGRAM_IDS)?;
		self.associated_token_program
			.assert_program(&associated_token_account::ID)?;
		self.system_program.assert_program(&system::ID)?;

		// Typestate mint checks: mint fields are inaccessible until an extension policy is chosen.
		let decimals = {
			let mint_a = token_program
				.load_mint(self.mint_a.as_unchecked_account_view())?
				.assert_no_extensions()?;
			mint_a.decimals()
		};
		drop(
			token_program
				.load_mint(self.mint_b.as_unchecked_account_view())?
				.assert_no_extensions()?,
		);
		drop(
			token_program
				.load_associated_token_account(
					self.maker_ata_a.as_unchecked_account_view(),
					self.maker.address(),
					self.mint_a.address(),
				)?
				.assert_ata_default_extensions()?,
		);

		// Tolerate a pre-created empty vault ATA with no delegate so a griefer
		// cannot block a `(maker, seed)` slot by pre-initializing the ATA.
		let create_vault = match self.vault.assert_empty() {
			Ok(_) => true,
			Err(rejected) => {
				let tolerated = token_program
					.load_associated_token_account(
						self.vault.as_unchecked_account_view(),
						self.escrow.address(),
						self.mint_a.address(),
					)
					.and_then(|vault| vault.assert_ata_default_extensions())
					.is_ok_and(|vault| vault.amount() == 0 && vault.delegate().is_none());
				if !tolerated {
					return Err(rejected);
				}
				false
			}
		};

		// ... create escrow, create vault if needed, and transfer tokens ...
		Ok(())
	}
}
```

Key validation patterns:

- `TokenProgramHandle::verify_readonly` proves that `self.token_program` is executable and matches either SPL Token or Token-2022, then scopes every subsequent `load_mint`, `load_account`, `load_associated_token_account`, `transfer_checked`, and `close_account` call to that exact program.
- `load_mint(...).assert_no_extensions()` returns `UncheckedTokenMintRef` and explicitly enforces a no-extension policy for Token-2022 mints before reading `decimals()`.
- `load_associated_token_account(...).assert_ata_default_extensions()` checks the canonical token-program owner, derived ATA address, stored owner, stored mint, and default Token-2022 ATA extensions (`ImmutableOwner`) together.
- Pre-created empty vault tolerance prevents an attacker from griefing a `(maker, seed)` slot by pre-creating the vault ATA before `Make` runs.

## Make: creating the escrow and funding the vault

After validation, bridge `self.escrow` into `&mut AccountView` once for the lower-level creation and ATA builders, transfer token A through `token_program.transfer_checked(...)`, and record the observed vault balance delta:

```rust
let escrow = self.escrow.into_unchecked_account_view_mut();

CreateProgramAccountWithUncheckedBump {
	account: escrow,
	payer: self.maker.as_unchecked_account_view(),
	owner: &ID,
	seeds: &escrow_seeds.as_slices(),
	bump: args.bump,
}
.invoke_with::<EscrowState>(|state| {
	state.maker = *self.maker.address();
	state.mint_a = *self.mint_a.address();
	state.mint_b = *self.mint_b.address();
	state.amount_a.set(0);
	state.amount_b = args.amount_b;
	state.seed = args.seed;
	state.bump = args.bump;
	Ok(())
})?;

if create_vault {
	associated_token_account::instructions::Create {
		account: self.vault.as_unchecked_account_view(),
		funding_account: self.maker.as_unchecked_account_view(),
		wallet: escrow,
		mint: self.mint_a.as_unchecked_account_view(),
		system_program: self.system_program.as_unchecked_account_view(),
		token_program: self.token_program.as_unchecked_account_view(),
	}
	.invoke()?;
}

let vault_before = token_program
	.load_account(self.vault.as_unchecked_account_view())?
	.allow_any_extensions()
	.amount();

token_program.transfer_checked(
	self.maker_ata_a.as_unchecked_account_view(),
	self.mint_a.as_unchecked_account_view(),
	self.vault.as_unchecked_account_view(),
	self.maker.as_unchecked_account_view(),
	args.amount_a.get(),
	decimals,
	&[],
)?;

let vault_after = token_program
	.load_account(self.vault.as_unchecked_account_view())?
	.allow_any_extensions()
	.amount();
let received = vault_after
	.checked_sub(vault_before)
	.ok_or(ProgramError::ArithmeticOverflow)?;

let mut state = escrow.as_account_mut::<EscrowState>(&ID)?;
state.amount_a.set(received);
```

Because `maker` signs and binds the seed namespace, `Make` uses `CreateProgramAccountWithUncheckedBump` to save canonical-search compute units while the runtime still enforces off-curve PDA derivation during `invoke_signed`. For singleton or third-party-derived namespaces where only one canonical address may exist per seed tuple, use `CreateProgramAccount` (or `CreateProgramAccountWithBump`) instead.

Recording `vault_after - vault_before` rather than trusting `args.amount_a` ensures on-chain accounting always reflects the exact tokens delivered to the vault.

## Take: completing the exchange

The `Take` instruction validates all parties, creates the maker's token B ATA if needed (`CreateIdempotent`), performs both token transfers through `TokenProgramHandle`, and closes both accounts safely:

1. Verify `TokenProgramHandle`, `associated_token_program`, `system_program`, and canonical taker ATAs.
2. Borrow `EscrowState` once directly from `self.escrow`, copy out its fields, and verify the stored-bump PDA via `is_derived_address` inside the same borrow.
3. Validate maker, mints (with `assert_no_extensions()`), and vault balance.
4. Create `maker_ata_b` idempotently and transfer `amount_b` of token B from taker to maker via `token_program.transfer_checked(...)`.
5. Sign with the escrow PDA seeds via `token_program.transfer_checked(..., &signers)` to move `vault_amount` of token A from vault to taker, then close the vault via `token_program.close_account(..., &signers)`.
6. Zero and close the escrow state account with `self.escrow.close_account_typed::<EscrowState>(&ID, &mut self.maker)`.

```rust
#[derive(Accounts, Debug)]
pub struct TakeAccounts<'a> {
	pub taker: WritableSignerAccount<'a>,
	pub mint_a: ReadonlyAccount<'a>,
	pub mint_b: ReadonlyAccount<'a>,
	pub taker_ata_a: WritableAccount<'a>,
	pub taker_ata_b: WritableAccount<'a>,
	pub maker: WritableAccount<'a>,
	pub maker_ata_b: WritableAccount<'a>,
	pub escrow: WritableAccount<'a>,
	pub vault: WritableAccount<'a>,
	pub token_program: ReadonlyAccount<'a>,
	pub associated_token_program: ReadonlyAccount<'a>,
	pub system_program: ReadonlyAccount<'a>,
}

impl<'a> ProcessAccountInfos<'a> for TakeAccounts<'a> {
	fn process(mut self, data: &[u8]) -> ProgramResult {
		let _ = TakeInstruction::try_from_bytes(data)?;

		let token_program =
			TokenProgramHandle::verify_readonly(&self.token_program, &SPL_PROGRAM_IDS)?;
		self.associated_token_program
			.assert_program(&associated_token_account::ID)?;
		self.system_program.assert_program(&system::ID)?;

		// ... validate canonical taker ATAs via `token_program.load_associated_token_account` ...

		self.escrow.assert_not_empty()?;
		let (maker, mint_a, mint_b, amount_b, seed, bump) = {
			let escrow = self.escrow.as_account::<EscrowState>(&ID)?;
			if !is_derived_address(
				self.escrow.address(),
				&EscrowState::seeds(&escrow.maker, escrow.seed.get()).as_slices(),
				escrow.bump,
				&ID,
			) {
				return Err(ProgramError::InvalidSeeds);
			}
			(
				escrow.maker,
				escrow.mint_a,
				escrow.mint_b,
				escrow.amount_b,
				escrow.seed,
				escrow.bump,
			)
		};

		// ... validate maker, mints (`assert_no_extensions()`), vault_amount, and CreateIdempotent maker_ata_b ...

		// Transfer token B: taker -> maker
		token_program.transfer_checked(
			self.taker_ata_b.as_unchecked_account_view(),
			self.mint_b.as_unchecked_account_view(),
			self.maker_ata_b.as_unchecked_account_view(),
			self.taker.as_unchecked_account_view(),
			amount_b.get(),
			decimals_b,
			&[],
		)?;

		// Transfer token A: vault -> taker (PDA-signed)
		let escrow_seeds = EscrowState::seeds(&maker, seed.get()).with_bump(bump);
		let escrow_signer = escrow_seeds.to_signer();
		let signers = [escrow_signer.as_signer()];

		token_program.transfer_checked(
			self.vault.as_unchecked_account_view(),
			self.mint_a.as_unchecked_account_view(),
			self.taker_ata_a.as_unchecked_account_view(),
			self.escrow.as_unchecked_account_view(),
			vault_amount,
			decimals_a,
			&signers,
		)?;

		// Close vault and escrow, returning rent to the maker
		token_program.close_account(
			self.vault.as_unchecked_account_view(),
			self.maker.as_unchecked_account_view(),
			self.escrow.as_unchecked_account_view(),
			&signers,
		)?;

		self.escrow
			.close_account_typed::<EscrowState>(&ID, &mut self.maker)
	}
}
```

`close_account_typed::<EscrowState>(&ID, &mut self.maker)` validates that `ID` owns the escrow and that its data matches `EscrowState` (enforcing at compile time that `EscrowState` implements `ClosableAccount`, not `#[account(..., non_closable)]`), zeroes all account bytes in-place to prevent same-transaction revival, transfers all remaining lamports to `self.maker`, and closes the account. Plain `close_with_recipient(&ID, &mut self.maker)` performs the same default-zeroing close without the schema-level `ClosableAccount` bound.

## Cancel: aborting an open offer

`Cancel` lets the recorded `maker` (`WritableSignerAccount<'a>`) unwind an unfilled escrow: it verifies `TokenProgramHandle` and the escrow PDA, creates `maker_ata_a` idempotently if the maker closed it after `Make`, transfers the full vault balance back to the maker through `token_program.transfer_checked(...)`, closes the vault via `token_program.close_account(...)`, and closes the escrow with `self.escrow.close_account_typed::<EscrowState>(&ID, &mut self.maker)`.

## Entrypoint

Because `EscrowInstruction` carries `#[discriminator(entrypoint)]`, the entire BPF entrypoint is one macro call:

```rust
#[cfg(feature = "bpf-entrypoint")]
pub mod entrypoint {
	use super::*;

	dispatch_entrypoint!(EscrowInstruction);
}
```

`dispatch_entrypoint!` reads the instruction discriminator first via SIMD-0321, slices the exact accounts for the matched route via SIMD-0449, checks writability and duplicate-mutable aliasing, and calls the corresponding `Accounts` processor.

## Testing

Unit tests verify discriminator stability, seed construction, and program ID validation:

```rust
#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn instruction_discriminators_are_stable() {
		assert_eq!(EscrowInstruction::Make as u8, 1);
		assert_eq!(EscrowInstruction::Take as u8, 2);
		assert_eq!(EscrowInstruction::Cancel as u8, 3);
	}

	#[test]
	fn seeds_build_expected_seed_arrays() {
		let maker = Address::new_from_array([3u8; 32]);
		let seed = 42u64;
		let bump = 7u8;

		let seeds = EscrowState::seeds(&maker, seed);
		assert_eq!(seeds.as_slices().len(), 3);

		let seeds_with_bump = seeds.with_bump(bump);
		assert_eq!(seeds_with_bump.as_slices().len(), 4);
	}

	#[test]
	fn parse_instruction_rejects_program_id_mismatch() {
		let wrong_program_id: Address = [9u8; 32].into();
		let data = [EscrowInstruction::Make as u8];
		let result = parse_instruction::<EscrowInstruction>(&wrong_program_id, &ID, &data);
		assert!(matches!(result, Err(ProgramError::IncorrectProgramId)));
	}
}
```

Run `pina lint` and `pina test` (or `examples/escrow_program`'s Surfpool and Mollusk suites) to check security invariants and simulate full transactions with real token accounts, verifying Make, Take, Cancel, and adversarial rejection cases end to end.

## Key takeaways

- **Capability handles** (`WritableSignerAccount`, `WritableAccount`, `ReadonlyAccount`) enforce signer, writable, and symmetric duplicate-mutable invariants at parse time with zero runtime cost.
- **Verified `TokenProgramHandle` + typestate extension policies** prevent mixing SPL Token and Token-2022 accounts and force every Token-2022 mint and token-account load to state its extension policy explicitly.
- **Observed-delta accounting** measures the vault balance before and after token transfers rather than assuming the requested amount arrived intact.
- **Default-zeroing typed closing** (`close_account_typed::<EscrowState>`) zeroes bytes in-place and proves the closed schema is closable at compile time.
- **Dispatch-first entrypoints** with `#[discriminator(entrypoint)]` + `dispatch_entrypoint!` keep binary size and compute overhead minimal.
