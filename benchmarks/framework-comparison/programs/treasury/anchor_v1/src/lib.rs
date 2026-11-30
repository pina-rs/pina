//! Anchor v1 large benchmark: 10-instruction, 3-PDA-type treasury.
use anchor_lang::prelude::*;
use anchor_lang::system_program;

declare_id!("8VWGXJZJJy9gRVtkNc8AfbwHwXkoAUbuaGeohRZC9SjC");

#[program]
pub mod treasury_anchor_v1 {
	use super::*;

	pub fn init_treasury(
		ctx: Context<InitTreasury>,
		threshold: u8,
		guardian: Pubkey,
	) -> Result<()> {
		if threshold == 0 {
			return Err(ProgramError::InvalidArgument.into());
		}
		let t = &mut ctx.accounts.treasury;
		t.admin = ctx.accounts.admin.key();
		t.guardian = guardian;
		t.proposal_nonce = 0;
		t.total_deposited = 0;
		t.bump = ctx.bumps.treasury;
		t.paused = 0;
		t.member_count = 0;
		t.threshold = threshold;
		Ok(())
	}

	pub fn set_guardian(ctx: Context<SetGuardian>, new_guardian: Pubkey) -> Result<()> {
		ctx.accounts.treasury.guardian = new_guardian;
		Ok(())
	}

	pub fn set_paused(ctx: Context<SetPaused>, paused: u8) -> Result<()> {
		let auth = ctx.accounts.authority.key();
		let t = &mut ctx.accounts.treasury;
		if t.admin != auth && t.guardian != auth {
			return Err(ProgramError::IncorrectAuthority.into());
		}
		t.paused = u8::from(paused != 0);
		Ok(())
	}

	pub fn deposit(ctx: Context<Deposit>, amount: u64) -> Result<()> {
		if amount == 0 {
			return Err(ProgramError::InvalidArgument.into());
		}
		if ctx.accounts.treasury.paused != 0 {
			return Err(ProgramError::InvalidAccountData.into());
		}
		ctx.accounts.treasury.total_deposited = ctx
			.accounts
			.treasury
			.total_deposited
			.checked_add(amount)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		system_program::transfer(
			CpiContext::new(
				ctx.accounts.system_program.key(),
				system_program::Transfer {
					from: ctx.accounts.depositor.to_account_info(),
					to: ctx.accounts.treasury.to_account_info(),
				},
			),
			amount,
		)?;
		Ok(())
	}

	pub fn add_member(ctx: Context<AddMember>, role: u8, limit: u64) -> Result<()> {
		if role == 0 || role > 3 {
			return Err(ProgramError::InvalidArgument.into());
		}
		ctx.accounts.treasury.member_count = ctx
			.accounts
			.treasury
			.member_count
			.checked_add(1)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		let m = &mut ctx.accounts.member;
		m.treasury = ctx.accounts.treasury.key();
		m.authority = ctx.accounts.member_wallet.key();
		m.spent = 0;
		m.limit = limit;
		m.bump = ctx.bumps.member;
		m.role = role;
		m.active = 1;
		Ok(())
	}

	pub fn update_member(
		ctx: Context<UpdateMember>,
		role: u8,
		limit: u64,
		active: u8,
	) -> Result<()> {
		if role == 0 || role > 3 {
			return Err(ProgramError::InvalidArgument.into());
		}
		let m = &mut ctx.accounts.member;
		m.role = role;
		m.limit = limit;
		m.active = u8::from(active != 0);
		Ok(())
	}

	pub fn remove_member(ctx: Context<RemoveMember>) -> Result<()> {
		if ctx.accounts.member.authority != ctx.accounts.member_wallet.key() {
			return Err(ProgramError::InvalidAccountData.into());
		}
		ctx.accounts.treasury.member_count = ctx
			.accounts
			.treasury
			.member_count
			.checked_sub(1)
			.ok_or(ProgramError::InvalidAccountData)?;
		Ok(())
	}

	pub fn create_proposal(ctx: Context<CreateProposal>, amount: u64) -> Result<()> {
		if amount == 0 {
			return Err(ProgramError::InvalidArgument.into());
		}
		if ctx.accounts.treasury.paused != 0 {
			return Err(ProgramError::InvalidAccountData.into());
		}
		if ctx.accounts.member.authority != ctx.accounts.proposer.key()
			|| ctx.accounts.member.active == 0
		{
			return Err(ProgramError::IncorrectAuthority.into());
		}
		if amount > ctx.accounts.member.limit {
			return Err(ProgramError::InvalidArgument.into());
		}
		let id = ctx.accounts.treasury.proposal_nonce;
		ctx.accounts.treasury.proposal_nonce =
			id.checked_add(1).ok_or(ProgramError::ArithmeticOverflow)?;
		let p = &mut ctx.accounts.proposal;
		p.treasury = ctx.accounts.treasury.key();
		p.proposer = ctx.accounts.proposer.key();
		p.recipient = ctx.accounts.recipient.key();
		p.last_approver = Pubkey::default();
		p.id = id;
		p.amount = amount;
		p.bump = ctx.bumps.proposal;
		p.executed = 0;
		p.approvals = 0;
		Ok(())
	}

	pub fn approve_proposal(ctx: Context<ApproveProposal>) -> Result<()> {
		if ctx.accounts.treasury.paused != 0 {
			return Err(ProgramError::InvalidAccountData.into());
		}
		let voter_key = ctx.accounts.voter.key();
		let m = &ctx.accounts.voter_member;
		if m.authority != voter_key || m.active == 0 || (m.role & 1) == 0 {
			return Err(ProgramError::IncorrectAuthority.into());
		}
		let p = &mut ctx.accounts.proposal;
		if p.executed != 0 {
			return Err(ProgramError::InvalidAccountData.into());
		}
		if p.last_approver == voter_key {
			return Err(ProgramError::InvalidArgument.into());
		}
		p.approvals = p
			.approvals
			.checked_add(1)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		p.last_approver = voter_key;
		Ok(())
	}

	pub fn execute_proposal(ctx: Context<ExecuteProposal>) -> Result<()> {
		if ctx.accounts.treasury.paused != 0 {
			return Err(ProgramError::InvalidAccountData.into());
		}
		let exec_key = ctx.accounts.executor.key();
		let m = &mut ctx.accounts.executor_member;
		if m.authority != exec_key || m.active == 0 || (m.role & 2) == 0 {
			return Err(ProgramError::IncorrectAuthority.into());
		}
		let p = &mut ctx.accounts.proposal;
		if p.executed != 0 {
			return Err(ProgramError::InvalidAccountData.into());
		}
		if p.approvals < ctx.accounts.treasury.threshold {
			return Err(ProgramError::MissingRequiredSignature.into());
		}
		let amount = p.amount;
		let next_spent = m
			.spent
			.checked_add(amount)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		if next_spent > m.limit {
			return Err(ProgramError::InvalidArgument.into());
		}
		m.spent = next_spent;
		p.executed = 1;
		ctx.accounts.treasury.sub_lamports(amount)?;
		ctx.accounts.recipient.add_lamports(amount)?;
		Ok(())
	}
}

#[account]
pub struct Treasury {
	pub admin: Pubkey,
	pub guardian: Pubkey,
	pub proposal_nonce: u64,
	pub total_deposited: u64,
	pub bump: u8,
	pub paused: u8,
	pub member_count: u8,
	pub threshold: u8,
}

#[account]
pub struct Member {
	pub treasury: Pubkey,
	pub authority: Pubkey,
	pub spent: u64,
	pub limit: u64,
	pub bump: u8,
	pub role: u8,
	pub active: u8,
}

#[account]
pub struct Proposal {
	pub treasury: Pubkey,
	pub proposer: Pubkey,
	pub recipient: Pubkey,
	pub last_approver: Pubkey,
	pub id: u64,
	pub amount: u64,
	pub bump: u8,
	pub executed: u8,
	pub approvals: u8,
}

#[derive(Accounts)]
pub struct InitTreasury<'info> {
	#[account(mut)]
	pub admin: Signer<'info>,
	#[account(
		init,
		payer = admin,
		space = 8 + 32 + 32 + 8 + 8 + 4,
		seeds = [b"treasury", admin.key().as_ref()],
		bump,
	)]
	pub treasury: Account<'info, Treasury>,
	pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct SetGuardian<'info> {
	pub admin: Signer<'info>,
	#[account(
		mut,
		has_one = admin,
		seeds = [b"treasury", admin.key().as_ref()],
		bump = treasury.bump,
	)]
	pub treasury: Account<'info, Treasury>,
}

#[derive(Accounts)]
pub struct SetPaused<'info> {
	pub authority: Signer<'info>,
	#[account(mut)]
	pub treasury: Account<'info, Treasury>,
}

#[derive(Accounts)]
pub struct Deposit<'info> {
	#[account(mut)]
	pub depositor: Signer<'info>,
	#[account(mut)]
	pub treasury: Account<'info, Treasury>,
	pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct AddMember<'info> {
	#[account(mut)]
	pub admin: Signer<'info>,
	#[account(
		mut,
		has_one = admin,
		seeds = [b"treasury", admin.key().as_ref()],
		bump = treasury.bump,
	)]
	pub treasury: Account<'info, Treasury>,
	/// CHECK: Wallet address used as member PDA seed.
	pub member_wallet: UncheckedAccount<'info>,
	#[account(
		init,
		payer = admin,
		space = 8 + 32 + 32 + 8 + 8 + 3,
		seeds = [b"member", treasury.key().as_ref(), member_wallet.key().as_ref()],
		bump,
	)]
	pub member: Account<'info, Member>,
	pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct UpdateMember<'info> {
	pub admin: Signer<'info>,
	#[account(
		has_one = admin,
		seeds = [b"treasury", admin.key().as_ref()],
		bump = treasury.bump,
	)]
	pub treasury: Account<'info, Treasury>,
	#[account(
		mut,
		has_one = treasury,
		seeds = [b"member", treasury.key().as_ref(), member.authority.as_ref()],
		bump = member.bump,
	)]
	pub member: Account<'info, Member>,
}

#[derive(Accounts)]
pub struct RemoveMember<'info> {
	#[account(mut)]
	pub admin: Signer<'info>,
	#[account(
		mut,
		has_one = admin,
		seeds = [b"treasury", admin.key().as_ref()],
		bump = treasury.bump,
	)]
	pub treasury: Account<'info, Treasury>,
	/// CHECK: Wallet address used as member PDA seed.
	pub member_wallet: UncheckedAccount<'info>,
	#[account(
		mut,
		has_one = treasury,
		close = admin,
		seeds = [b"member", treasury.key().as_ref(), member_wallet.key().as_ref()],
		bump = member.bump,
	)]
	pub member: Account<'info, Member>,
}

#[derive(Accounts)]
pub struct CreateProposal<'info> {
	#[account(mut)]
	pub proposer: Signer<'info>,
	#[account(mut)]
	pub treasury: Account<'info, Treasury>,
	#[account(
		has_one = treasury,
		seeds = [b"member", treasury.key().as_ref(), proposer.key().as_ref()],
		bump = member.bump,
	)]
	pub member: Account<'info, Member>,
	/// CHECK: Recipient of proposed transfer.
	pub recipient: UncheckedAccount<'info>,
	#[account(
		init,
		payer = proposer,
		space = 8 + 32 + 32 + 32 + 32 + 8 + 8 + 3,
		seeds = [b"proposal", treasury.key().as_ref(), &treasury.proposal_nonce.to_le_bytes()],
		bump,
	)]
	pub proposal: Account<'info, Proposal>,
	pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct ApproveProposal<'info> {
	pub voter: Signer<'info>,
	pub treasury: Account<'info, Treasury>,
	#[account(
		has_one = treasury,
		seeds = [b"member", treasury.key().as_ref(), voter.key().as_ref()],
		bump = voter_member.bump,
	)]
	pub voter_member: Account<'info, Member>,
	#[account(
		mut,
		has_one = treasury,
		seeds = [b"proposal", treasury.key().as_ref(), &proposal.id.to_le_bytes()],
		bump = proposal.bump,
	)]
	pub proposal: Account<'info, Proposal>,
}

#[derive(Accounts)]
pub struct ExecuteProposal<'info> {
	pub executor: Signer<'info>,
	#[account(mut)]
	pub treasury: Account<'info, Treasury>,
	#[account(
		mut,
		has_one = treasury,
		seeds = [b"member", treasury.key().as_ref(), executor.key().as_ref()],
		bump = executor_member.bump,
	)]
	pub executor_member: Account<'info, Member>,
	#[account(
		mut,
		has_one = treasury,
		has_one = recipient,
		seeds = [b"proposal", treasury.key().as_ref(), &proposal.id.to_le_bytes()],
		bump = proposal.bump,
	)]
	pub proposal: Account<'info, Proposal>,
	/// CHECK: Verified via `has_one = recipient` on proposal.
	#[account(mut)]
	pub recipient: UncheckedAccount<'info>,
}
