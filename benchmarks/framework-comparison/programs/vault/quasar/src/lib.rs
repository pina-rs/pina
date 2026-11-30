//! Quasar medium benchmark: 4-instruction SOL vault.
#![no_std]

use quasar_lang::prelude::*;

declare_id!("9TRo8vkiNyEFLdtMo8QfCAExaXbBkw7nWssUPFFhKT1G");

#[account(discriminator = 1)]
#[seeds(b"vault", authority: Address)]
pub struct VaultState {
	pub bump: u8,
	pub authority: Address,
	pub balance: u64,
	pub deposits: u64,
}

#[derive(InstructionData)]
pub struct Amount {
	pub amount: u64,
}

#[derive(Accounts)]
pub struct Initialize {
	#[account(mut)]
	pub authority: Signer,
	#[account(init(payer = authority), seeds(authority))]
	pub vault: Pda<Account<VaultState>>,
	pub system_program: Program<SystemProgram>,
}

#[derive(Accounts)]
pub struct Deposit {
	#[account(mut)]
	pub authority: Signer,
	#[account(mut, has_one(authority), seeds(authority, bump = vault.bump()))]
	pub vault: Pda<Account<VaultState>>,
	pub system_program: Program<SystemProgram>,
}

#[derive(Accounts)]
pub struct Withdraw {
	#[account(mut)]
	pub authority: Signer,
	#[account(mut, has_one(authority), seeds(authority, bump = vault.bump()))]
	pub vault: Pda<Account<VaultState>>,
}

#[derive(Accounts)]
pub struct Close {
	#[account(mut)]
	pub authority: Signer,
	#[account(mut, has_one(authority), close(to = authority), seeds(authority, bump = vault.bump()))]
	pub vault: Pda<Account<VaultState>>,
}

#[program]
mod vault_quasar {
	use super::*;

	#[instruction(0)]
	pub fn initialize(mut ctx: Ctx<Initialize>) -> Result<()> {
		let authority = *ctx.accounts.authority.address();
		let bump = ctx.accounts.vault.bump();
		ctx.accounts.vault.set_inner(&VaultState {
			bump,
			authority,
			balance: 0,
			deposits: 0,
		})?;
		Ok(())
	}

	#[instruction(1)]
	pub fn deposit(mut ctx: Ctx<Deposit, Amount>) -> Result<()> {
		let amount = ctx.data.amount;
		require!(amount > 0, ProgramError::InvalidArgument);
		let Deposit {
			authority,
			vault,
			system_program,
		} = &mut ctx.accounts;
		let bump = vault.bump();
		let auth = *authority.address();
		let next_balance = vault
			.balance()
			.checked_add(amount)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		let next_deposits = vault
			.deposits()
			.checked_add(1)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		vault.set_inner(&VaultState {
			bump,
			authority: auth,
			balance: next_balance,
			deposits: next_deposits,
		})?;
		system_program.transfer(authority, vault, amount).invoke()
	}

	#[instruction(2)]
	pub fn withdraw(mut ctx: Ctx<Withdraw, Amount>) -> Result<()> {
		let amount = ctx.data.amount;
		require!(amount > 0, ProgramError::InvalidArgument);
		let Withdraw { authority, vault } = &mut ctx.accounts;
		let bump = vault.bump();
		let auth = *authority.address();
		let deposits = vault.deposits();
		let next_balance = vault
			.balance()
			.checked_sub(amount)
			.ok_or(ProgramError::InsufficientFunds)?;
		vault.set_inner(&VaultState {
			bump,
			authority: auth,
			balance: next_balance,
			deposits,
		})?;
		vault.sub_lamports(amount)?;
		authority.add_lamports(amount)
	}

	#[instruction(3)]
	pub fn close(ctx: Ctx<Close>) -> Result<()> {
		require!(
			ctx.accounts.vault.balance() == 0,
			ProgramError::InvalidAccountData
		);
		Ok(())
	}
}
