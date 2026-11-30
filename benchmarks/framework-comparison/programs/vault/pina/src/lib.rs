//! Pina medium benchmark: 4-instruction SOL vault (`initialize`, `deposit`,
//! `withdraw`, `close`) with PDA state, System CPIs, direct lamport debit, and
//! zeroed account close.
#![no_std]

use pina::*;

declare_id!("9TRo8vkiNyEFLdtMo8QfCAExaXbBkw7nWssUPFFhKT1G");

const SEED_VAULT: &[u8] = b"vault";

#[discriminator(entrypoint)]
pub enum VaultInstruction {
	Initialize = 0,
	Deposit = 1,
	Withdraw = 2,
	Close = 3,
}

#[discriminator]
pub enum VaultAccountType {
	VaultState = 1,
}

#[account(discriminator = VaultAccountType)]
#[pda(seeds = [SEED_VAULT, authority: Address], bump = bump)]
pub struct VaultState {
	pub bump: u8,
	pub authority: Address,
	pub balance: u64,
	pub deposits: u64,
}

#[instruction(discriminator = VaultInstruction::Initialize)]
pub struct InitializeInstruction {
	pub bump: u8,
}

#[instruction(discriminator = VaultInstruction::Deposit)]
pub struct DepositInstruction {
	pub amount: u64,
}

#[instruction(discriminator = VaultInstruction::Withdraw)]
pub struct WithdrawInstruction {
	pub amount: u64,
}

#[instruction(discriminator = VaultInstruction::Close)]
pub struct CloseInstruction {}

#[derive(Accounts, Debug)]
pub struct InitializeAccounts<'a> {
	pub authority: &'a mut AccountView,
	pub vault: &'a mut AccountView,
	pub system_program: &'a AccountView,
}

#[derive(Accounts, Debug)]
pub struct DepositAccounts<'a> {
	pub authority: &'a mut AccountView,
	pub vault: &'a mut AccountView,
	pub system_program: &'a AccountView,
}

#[derive(Accounts, Debug)]
pub struct WithdrawAccounts<'a> {
	pub authority: &'a mut AccountView,
	pub vault: &'a mut AccountView,
}

#[derive(Accounts, Debug)]
pub struct CloseAccounts<'a> {
	pub authority: &'a mut AccountView,
	pub vault: &'a mut AccountView,
}

impl<'a> ProcessAccountInfos<'a> for InitializeAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = InitializeInstruction::try_from_bytes(data)?;
		self.authority.assert_signer()?;
		self.vault.assert_empty()?;
		self.system_program.assert_address(&system::ID)?;

		let authority_key = self.authority.address();
		let seeds = VaultState::seeds(authority_key);

		CreateProgramAccountWithUncheckedBump {
			account: self.vault,
			payer: self.authority,
			owner: &ID,
			seeds: &seeds.as_slices(),
			bump: args.bump,
		}
		.invoke_with::<VaultState>(|vault| {
			vault.bump = args.bump;
			vault.authority = *authority_key;
			vault.balance.set(0);
			vault.deposits.set(0);
			Ok(())
		})?;

		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for DepositAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = DepositInstruction::try_from_bytes(data)?;
		let amount = args.amount.get();
		if amount == 0 {
			return Err(ProgramError::InvalidArgument);
		}

		self.authority.assert_signer()?;
		self.system_program.assert_address(&system::ID)?;
		let authority_key = self.authority.address();

		{
			let mut vault = VaultState::load_pda_mut(self.vault, authority_key, &ID)?;
			if &vault.authority != authority_key {
				return Err(ProgramError::IncorrectAuthority);
			}
			let next_balance = vault
				.balance
				.get()
				.checked_add(amount)
				.ok_or(ProgramError::ArithmeticOverflow)?;
			let next_deposits = vault
				.deposits
				.get()
				.checked_add(1)
				.ok_or(ProgramError::ArithmeticOverflow)?;
			vault.balance.set(next_balance);
			vault.deposits.set(next_deposits);
		}

		self.vault.collect(amount, self.authority)
	}
}

impl<'a> ProcessAccountInfos<'a> for WithdrawAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = WithdrawInstruction::try_from_bytes(data)?;
		let amount = args.amount.get();
		if amount == 0 {
			return Err(ProgramError::InvalidArgument);
		}

		self.authority.assert_signer()?;
		let authority_key = self.authority.address();

		{
			let mut vault = VaultState::load_pda_mut(self.vault, authority_key, &ID)?;
			if &vault.authority != authority_key {
				return Err(ProgramError::IncorrectAuthority);
			}
			let next_balance = vault
				.balance
				.get()
				.checked_sub(amount)
				.ok_or(ProgramError::InsufficientFunds)?;
			vault.balance.set(next_balance);
		}

		self.vault.send_owned(&ID, amount, self.authority)
	}
}

impl<'a> ProcessAccountInfos<'a> for CloseAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = CloseInstruction::try_from_bytes(data)?;

		self.authority.assert_signer()?;
		let authority_key = self.authority.address();

		{
			let vault = VaultState::load_pda(self.vault, authority_key, &ID)?;
			if &vault.authority != authority_key {
				return Err(ProgramError::IncorrectAuthority);
			}
			if vault.balance.get() != 0 {
				return Err(ProgramError::InvalidAccountData);
			}
		}

		self.vault.close_account_zeroed(&ID, self.authority)
	}
}

dispatch_entrypoint!(VaultInstruction);
