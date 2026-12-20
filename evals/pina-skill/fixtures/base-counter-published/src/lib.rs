//! A minimal Pina program with one migration-aware account and two instructions.
//!
//! This fixture exists to be modified by an evaluating agent. It is deliberately
//! small so that the *process* of changing a schema — snapshot, transition,
//! build, check — is the interesting part rather than the application logic.

#![allow(missing_docs)]
#![no_std]

use pina::*;

declare_id!("Counter111111111111111111111111111111111111");

/// Instruction discriminators.
#[discriminator(entrypoint, migrations_max_lamports = MAX_MIGRATION_LAMPORTS)]
pub enum CounterInstruction {
	/// Increments the stored counter.
	Increment = 0,
	/// Resets the stored counter to zero.
	Reset = 1,
}

/// Account discriminators.
#[discriminator]
pub enum CounterAccount {
	/// The single counter this program stores.
	Counter = 1,
}

/// Rent-exemption headroom for on-demand growth.
///
/// Roughly 6,960 lamports per grown byte, and a whole stale ladder has to be
/// funded in one transaction rather than one step.
const MAX_MIGRATION_LAMPORTS: u64 = 20_000;

/// The stored counter.
#[account(discriminator = CounterAccount::Counter)]
pub struct Counter {
	/// The signer allowed to increment this counter.
	pub authority: Address,
	/// The current count.
	pub count: u64,
}

/// Increments the counter by `amount`.
#[instruction(discriminator = CounterInstruction::Increment)]
pub struct IncrementInstruction {
	/// How much to add.
	pub amount: u64,
}

/// Resets the counter, discarding its current value.
#[instruction(discriminator = CounterInstruction::Reset)]
pub struct ResetInstruction {
	/// Reserved so the payload stays non-empty.
	pub reserved: u8,
}

/// Accounts for `Increment`.
#[derive(Accounts)]
pub struct IncrementAccounts<'a> {
	/// The counter authority.
	pub authority: SignerAccount<'a>,
	/// The counter to update.
	pub counter: WritableAccount<'a>,
	/// Optional payer used when the counter must be migrated first.
	pub migration_payer: Option<WritableSignerAccount<'a>>,
	/// The system program, required alongside `migration_payer`.
	#[pina(validate(program = system::ID))]
	pub system_program: Option<ReadonlyAccount<'a>>,
}

/// Accounts for `Reset`.
#[derive(Accounts)]
pub struct ResetAccounts<'a> {
	/// The counter authority.
	pub authority: SignerAccount<'a>,
	/// The counter to reset.
	pub counter: WritableAccount<'a>,
}

impl<'a> ProcessAccountInfos<'a> for IncrementAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let instruction = IncrementInstruction::try_from_bytes(data)?;
		let authority_key = *self.authority.address();

		self.counter.assert_owner(&ID)?;

		let payer = self
			.migration_payer
			.as_ref()
			.map(|account| account.as_unchecked_account_view());
		let counter_view = self.counter.into_unchecked_account_view_mut();

		MigrateAccount {
			account: counter_view,
			payer,
			program_id: &ID,
			max_lamports: Some(MAX_MIGRATION_LAMPORTS),
		}
		.invoke::<Counter>()?;

		let mut counter = counter_view.as_account_mut::<Counter>(&ID)?;
		if counter.authority != authority_key {
			return Err(ProgramError::InvalidAccountData);
		}
		let next = counter.count().saturating_add(instruction.amount.get());
		counter.count.set(next);

		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for ResetAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = ResetInstruction::try_from_bytes(data)?;
		let authority_key = *self.authority.address();

		self.counter.assert_owner(&ID)?;

		let counter_view = self.counter.into_unchecked_account_view_mut();

		MigrateAccount {
			account: counter_view,
			payer: None,
			program_id: &ID,
			max_lamports: None,
		}
		.invoke::<Counter>()?;

		let mut counter = counter_view.as_account_mut::<Counter>(&ID)?;
		if counter.authority != authority_key {
			return Err(ProgramError::InvalidAccountData);
		}
		counter.count.set(0);

		Ok(())
	}
}

#[cfg(feature = "bpf-entrypoint")]
pub mod entrypoint {
	use super::*;

	dispatch_entrypoint!(CounterInstruction);
}
