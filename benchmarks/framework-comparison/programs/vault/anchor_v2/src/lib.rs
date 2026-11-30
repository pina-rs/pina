//! Anchor v2 (`lang-v2`) medium benchmark: 4-instruction SOL vault.
use anchor_lang::prelude::*;

declare_id!("9TRo8vkiNyEFLdtMo8QfCAExaXbBkw7nWssUPFFhKT1G");

#[program]
mod vault_anchor_v2 {
	use super::*;

	pub fn initialize(ctx: &mut Context<Initialize>) -> Result<()> {
		ctx.accounts.vault.authority = *ctx.accounts.authority.address();
		ctx.accounts.vault.balance = 0;
		ctx.accounts.vault.deposits = 0;
		ctx.accounts.vault.bump = ctx.bumps.vault;
		Ok(())
	}

	pub fn deposit(ctx: &mut Context<Deposit>, amount: u64) -> Result<()> {
		if amount == 0 {
			return Err(ProgramError::InvalidArgument.into());
		}
		ctx.accounts.vault.balance = ctx
			.accounts
			.vault
			.balance
			.checked_add(amount)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		ctx.accounts.vault.deposits = ctx
			.accounts
			.vault
			.deposits
			.checked_add(1)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		system_program::transfer(
			CpiContext::<_, 2>::new(
				ctx.accounts.system_program.address(),
				system_program::Transfer {
					from: ctx.accounts.authority.cpi_handle_mut(),
					to: ctx.accounts.vault.cpi_handle_mut(),
				},
			),
			amount,
		)?;
		Ok(())
	}

	pub fn withdraw(ctx: &mut Context<Withdraw>, amount: u64) -> Result<()> {
		if amount == 0 {
			return Err(ProgramError::InvalidArgument.into());
		}
		ctx.accounts.vault.balance = ctx
			.accounts
			.vault
			.balance
			.checked_sub(amount)
			.ok_or(ProgramError::InsufficientFunds)?;
		ctx.accounts.vault.sub_lamports(amount)?;
		ctx.accounts.authority.add_lamports(amount)?;
		Ok(())
	}

	pub fn close(ctx: &mut Context<Close>) -> Result<()> {
		if ctx.accounts.vault.balance != 0 {
			return Err(ProgramError::InvalidAccountData.into());
		}
		Ok(())
	}
}

#[account]
pub struct VaultState {
	pub authority: Address,
	pub balance: u64,
	pub deposits: u64,
	pub bump: u8,
	pub _pad: [u8; 7],
}

#[derive(Accounts)]
pub struct Initialize {
	#[account(mut)]
	pub authority: Signer,
	#[account(init, payer = authority, seeds = [b"vault", authority.address().as_ref()], bump)]
	pub vault: Account<VaultState>,
	pub system_program: Program<System>,
}

#[derive(Accounts)]
pub struct Deposit {
	#[account(mut)]
	pub authority: Signer,
	#[account(
		mut,
		has_one = authority,
		seeds = [b"vault", authority.address().as_ref()],
		bump = vault.bump,
	)]
	pub vault: Account<VaultState>,
	pub system_program: Program<System>,
}

#[derive(Accounts)]
pub struct Withdraw {
	#[account(mut)]
	pub authority: Signer,
	#[account(
		mut,
		has_one = authority,
		seeds = [b"vault", authority.address().as_ref()],
		bump = vault.bump,
	)]
	pub vault: Account<VaultState>,
}

#[derive(Accounts)]
pub struct Close {
	#[account(mut)]
	pub authority: Signer,
	#[account(
		mut,
		has_one = authority,
		close = authority,
		seeds = [b"vault", authority.address().as_ref()],
		bump = vault.bump,
	)]
	pub vault: Account<VaultState>,
}
