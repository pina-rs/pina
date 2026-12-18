# Token Escrow Tutorial

This tutorial walks through `examples/escrow_program` step by step. The program implements a trustless token exchange between two parties using a PDA-owned vault account.

## How the escrow works

1. **Make** — the maker deposits token A into a PDA-owned vault and records the desired amount of token B in an escrow state account.
2. **Take** — the taker sends token B to the maker, the vault releases token A to the taker, and both the vault and escrow close with rent returned to the maker.
3. **Cancel** — the maker aborts the offer before a taker appears: the vault returns the full token A balance to the maker, and both the vault and escrow close with rent returned to the maker.

No party needs to trust the other. The program enforces the exchange atomically: either both transfers happen or neither does.

## Project setup

The escrow program enables the `token` feature for SPL token helpers:

```toml
[dependencies]
pina = { workspace = true, features = ["logs", "token", "derive"] }

[dev-dependencies]
mollusk-svm = { workspace = true }
```

The `token` feature unlocks CPI wrappers for SPL Token, Token-2022, and Associated Token Account operations.

## Program ID and discriminators

```rust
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

`#[account]` auto-injects the discriminator field as the first byte (set to `EscrowAccount::EscrowState`) and derives PinaPod's native-schema machinery. `EscrowStateZc` is the generated zero-copy storage view whose multi-byte integers are alignment-one little-endian wrappers (`PodU64`).

`#[pda]` generates:

- `EscrowState::seeds(maker, seed)` — a typed seeds struct with `as_slices()` (without bump) and `with_bump(bump)` (with bump).
- `EscrowState::try_find_pda(...)` / `find_pda(...)` — canonical PDA derivation.
- `EscrowState::load_pda` / `load_pda_mut` and `EscrowState::assert_seeds` — verify an existing account against the stored `bump` field without re-running a canonical bump search on-chain.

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

```rust
#[derive(Accounts, Debug)]
pub struct MakeAccounts<'a> {
	pub maker: &'a mut AccountView,
	pub mint_a: &'a AccountView,
	pub mint_b: &'a AccountView,
	pub maker_ata_a: &'a mut AccountView,
	pub escrow: &'a mut AccountView,
	pub vault: &'a AccountView,
	pub associated_token_program: &'a AccountView,
	pub system_program: &'a AccountView,
	pub token_program: &'a AccountView,
}
```

Accounts are listed in the exact positional order clients must provide them. `#[derive(Accounts)]` enforces writability and non-aliasing for every `&'a mut AccountView` field at parse time.

The processor validates every account before mutating state:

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

		// Validate program and signer accounts before mutating anything.
		self.token_program.assert_addresses(&SPL_PROGRAM_IDS)?;
		let token_program = *self.token_program.address();
		self.associated_token_program
			.assert_address(&associated_token_account::ID)?;
		self.system_program.assert_address(&system::ID)?;
		self.maker.assert_signer()?;

		let mint_a = self
			.mint_a
			.as_token_mint_for_program(&token_program)?
			.assert_no_extensions()?;
		let decimals = mint_a.decimals();
		drop(mint_a);
		drop(
			self.mint_b
				.as_token_mint_for_program(&token_program)?
				.assert_no_extensions()?,
		);
		drop(self.maker_ata_a.as_associated_token_account(
			self.maker.address(),
			self.mint_a.address(),
			&token_program,
		)?);

		// Tolerate a pre-created empty vault ATA with no delegate so a griefer
		// cannot block a `(maker, seed)` slot by pre-initializing the ATA.
		let create_vault = match self.vault.assert_empty() {
			Ok(empty) => {
				empty.assert_writable()?;
				true
			}
			Err(rejected) => {
				let tolerated = self.vault.assert_writable().is_ok()
					&& self
						.vault
						.as_associated_token_account(
							self.escrow.address(),
							self.mint_a.address(),
							&token_program,
						)
						.is_ok_and(|vault| {
							let vault = vault.allow_any_extensions();
							vault.amount() == 0 && vault.delegate().is_none()
						});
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

- `assert_addresses` checks that the token program is either SPL Token or Token-2022.
- `as_token_mint_for_program(...).assert_no_extensions()` validates the mint owner, parses its concrete layout, and explicitly enforces a no-extension policy for Token-2022 mints.
- `as_associated_token_account` checks the canonical token-program owner, derived address, stored current authority, and stored mint together.
- Pre-created empty vault tolerance prevents an attacker from griefing a `(maker, seed)` slot by pre-creating the vault ATA before `Make` runs.

Validation methods return the same reference type they receive, so mutable chains stay mutable all the way to `as_account_mut()`.

## Make: creating the escrow and funding the vault

After validation, the processor creates the escrow PDA, initializes the vault ATA if it was empty, transfers token A, and records the observed vault balance delta:

```rust
CreateProgramAccountWithUncheckedBump {
	account: self.escrow,
	payer: self.maker,
	owner: &ID,
	seeds: &escrow_seeds.as_slices(),
	bump: args.bump,
}
.invoke_with::<EscrowState>(|escrow| {
	escrow.maker = *self.maker.address();
	escrow.mint_a = *self.mint_a.address();
	escrow.mint_b = *self.mint_b.address();
	escrow.amount_a.set(0);
	escrow.amount_b = args.amount_b;
	escrow.seed = args.seed;
	escrow.bump = args.bump;
	Ok(())
})?;

if create_vault {
	associated_token_account::instructions::Create {
		account: self.vault,
		funding_account: self.maker,
		wallet: self.escrow,
		mint: self.mint_a,
		system_program: self.system_program,
		token_program: self.token_program,
	}
	.invoke()?;
}

let vault_before = self
	.vault
	.as_token_account_for_program(&token_program)?
	.allow_any_extensions()
	.amount();

token::instructions::TransferChecked::new(
	self.maker_ata_a,
	self.mint_a,
	self.vault,
	self.maker,
	args.amount_a.into(),
	decimals,
)
.invoke_with_program(&token_program)?;

let vault_after = self
	.vault
	.as_token_account_for_program(&token_program)?
	.allow_any_extensions()
	.amount();
let received = vault_after
	.checked_sub(vault_before)
	.ok_or(ProgramError::ArithmeticOverflow)?;

let mut escrow = self.escrow.as_account_mut::<EscrowState>(&ID)?;
escrow.amount_a.set(received);
```

Because `maker` signs and binds the seed namespace, `escrow_program` uses `CreateProgramAccountWithUncheckedBump` to save canonical-search compute units while the runtime still enforces off-curve PDA derivation during `invoke_signed`. For singleton or third-party-derived namespaces where only one canonical address may exist per seed tuple, use `CreateProgramAccount` (or `CreateProgramAccountWithBump`) instead.

Recording `vault_after - vault_before` rather than trusting `args.amount_a` ensures on-chain accounting always reflects the exact tokens delivered to the vault.

## Take: completing the exchange

The `Take` instruction validates all parties, creates the maker's token B ATA if needed (`CreateIdempotent`), performs both token transfers, and closes both accounts:

1. Validate program IDs, taker signature, and canonical taker ATAs.
2. Borrow `EscrowState` once, copy out its fields, and verify the stored-bump PDA via `is_derived_address` inside the same borrow.
3. Validate maker, mints (with `assert_no_extensions()`), and vault balance.
4. Create `maker_ata_b` idempotently and transfer `amount_b` of token B from taker to maker.
5. Sign with the escrow PDA seeds (`invoke_signed_with_program`) to transfer `vault_amount` of token A from vault to taker, then close the vault to the maker.
6. Zero and close the escrow state account with `close_account_zeroed`.

```rust
impl<'a> ProcessAccountInfos<'a> for TakeAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = TakeInstruction::try_from_bytes(data)?;

		// ... program and taker validation (see examples/escrow_program/src/lib.rs) ...

		self.escrow.assert_not_empty()?;
		let (maker, mint_a, mint_b, amount_b, seed, bump) = {
			let escrow = self.escrow.as_account::<EscrowState>(&ID)?;
			if !is_derived_address(
				self.escrow.address(),
				&EscrowState::seeds(&escrow.maker, u64::from(escrow.seed)).as_slices(),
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

		// ... validate maker, mints, vault_amount, and CreateIdempotent maker_ata_b ...

		// Transfer token B: taker -> maker
		token::instructions::TransferChecked::new(
			self.taker_ata_b,
			self.mint_b,
			self.maker_ata_b,
			self.taker,
			u64::from(amount_b),
			decimals_b,
		)
		.invoke_with_program(&token_program)?;

		// Transfer token A: vault -> taker (PDA-signed)
		let escrow_seeds = EscrowState::seeds(&maker, u64::from(seed)).with_bump(bump);
		let escrow_signer = escrow_seeds.to_signer();
		let signers = [escrow_signer.as_signer()];

		token::instructions::TransferChecked::new(
			self.vault,
			self.mint_a,
			self.taker_ata_a,
			self.escrow,
			vault_amount,
			decimals_a,
		)
		.invoke_signed_with_program(&signers, &token_program)?;

		// Close vault and escrow, returning rent to the maker
		token::instructions::CloseAccount::new(self.vault, self.maker, self.escrow)
			.invoke_signed_with_program(&signers, &token_program)?;

		self.escrow.close_account_zeroed(&ID, self.maker)
	}
}
```

`close_account_zeroed` (and `close_with_recipient`) verifies that `ID` owns the escrow, zeroes its data in-place, transfers the remaining lamports to the maker, and closes the account. Use `close_account_typed::<EscrowState>(&ID, self.maker)` to additionally enforce at compile time that the schema is closable (not marked `non_closable`).

## Cancel: aborting an open offer

`Cancel` lets the recorded `maker` (and only the `maker`) unwind an unfilled escrow: it validates the maker signature and escrow PDA, creates `maker_ata_a` idempotently if the maker closed it after `Make`, transfers the full vault balance back to the maker, closes the vault, and closes the escrow with `close_account_zeroed`.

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

Run `pina test` (or `examples/escrow_program`'s Surfpool and Mollusk suites) to simulate full transactions with real token accounts and verify Make, Take, Cancel, and adversarial rejection cases end to end.

## Key takeaways

- **PDA vaults** hold tokens on behalf of the program. Only the program can sign for them using `invoke_signed_with_program`.
- **Validation-first** — check every account, mint policy, and offer invariant before performing any mutation or CPI.
- **Observed-delta accounting** — measure the vault balance before and after token transfers rather than assuming the requested amount arrived intact.
- **Typed CPI builders** in the `token` feature eliminate raw account-meta boilerplate.
- **Dispatch-first entrypoints** with `#[discriminator(entrypoint)]` + `dispatch_entrypoint!` keep binary size and compute overhead minimal.
