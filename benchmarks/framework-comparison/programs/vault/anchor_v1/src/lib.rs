//! Anchor v1 medium benchmark: 4-instruction SOL vault.
use anchor_lang::prelude::*;
use anchor_lang::system_program;

declare_id!("9TRo8vkiNyEFLdtMo8QfCAExaXbBkw7nWssUPFFhKT1G");

#[program]
pub mod vault_anchor_v1 {
	use super::*;

	pub fn initialize(ctx: Context<Initialize>) -> Result<()> {
		ctx.accounts.vault.authority = ctx.accounts.authority.key();
		ctx.accounts.vault.balance = 0;
		ctx.accounts.vault.deposits = 0;
		ctx.accounts.vault.bump = ctx.bumps.vault;
		Ok(())
	}

	pub fn deposit(ctx: Context<Deposit>, amount: u64) -> Result<()> {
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
			CpiContext::new(
				ctx.accounts.system_program.key(),
				system_program::Transfer {
					from: ctx.accounts.authority.to_account_info(),
					to: ctx.accounts.vault.to_account_info(),
				},
			),
			amount,
		)?;
		Ok(())
	}

	pub fn withdraw(ctx: Context<Withdraw>, amount: u64) -> Result<()> {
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

	pub fn close(ctx: Context<Close>) -> Result<()> {
		if ctx.accounts.vault.balance != 0 {
			return Err(ProgramError::InvalidAccountData.into());
		}
		Ok(())
	}
}

#[account]
pub struct VaultState {
	pub authority: Pubkey,
	pub balance: u64,
	pub deposits: u64,
	pub bump: u8,
}

#[derive(Accounts)]
pub struct Initialize<'info> {
	#[account(mut)]
	pub authority: Signer<'info>,
	#[account(
		init,
		payer = authority,
		space = 8 + 32 + 8 + 8 + 1,
		seeds = [b"vault", authority.key().as_ref()],
		bump,
	)]
	pub vault: Account<'info, VaultState>,
	pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct Deposit<'info> {
	#[account(mut)]
	pub authority: Signer<'info>,
	#[account(
		mut,
		has_one = authority,
		seeds = [b"vault", authority.key().as_ref()],
		bump = vault.bump,
	)]
	pub vault: Account<'info, VaultState>,
	pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct Withdraw<'info> {
	#[account(mut)]
	pub authority: Signer<'info>,
	#[account(
		mut,
		has_one = authority,
		seeds = [b"vault", authority.key().as_ref()],
		bump = vault.bump,
	)]
	pub vault: Account<'info, VaultState>,
}

#[derive(Accounts)]
pub struct Close<'info> {
	#[account(mut)]
	pub authority: Signer<'info>,
	#[account(
		mut,
		has_one = authority,
		close = authority,
		seeds = [b"vault", authority.key().as_ref()],
		bump = vault.bump,
	)]
	pub vault: Account<'info, VaultState>,
}
