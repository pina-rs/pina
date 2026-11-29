//! Anchor v2 (`lang-v2`) large benchmark: 10-instruction, 3-PDA-type treasury.
use anchor_lang::prelude::*;

declare_id!("8VWGXJZJJy9gRVtkNc8AfbwHwXkoAUbuaGeohRZC9SjC");

#[program]
mod treasury_anchor_v2 {
	use super::*;

	pub fn init_treasury(
		ctx: &mut Context<InitTreasury>,
		threshold: u8,
		guardian: Address,
	) -> Result<()> {
		if threshold == 0 {
			return Err(ProgramError::InvalidArgument.into());
		}
		let t = &mut ctx.accounts.treasury;
		t.admin = *ctx.accounts.admin.address();
		t.guardian = guardian;
		t.proposal_nonce = 0;
		t.total_deposited = 0;
		t.bump = ctx.bumps.treasury;
		t.paused = 0;
		t.member_count = 0;
		t.threshold = threshold;
		Ok(())
	}

	pub fn set_guardian(ctx: &mut Context<SetGuardian>, new_guardian: Address) -> Result<()> {
		ctx.accounts.treasury.guardian = new_guardian;
		Ok(())
	}

	pub fn set_paused(ctx: &mut Context<SetPaused>, paused: u8) -> Result<()> {
		let auth = *ctx.accounts.authority.address();
		let t = &mut ctx.accounts.treasury;
		if t.admin != auth && t.guardian != auth {
			return Err(ProgramError::IncorrectAuthority.into());
		}
		t.paused = u8::from(paused != 0);
		Ok(())
	}

	pub fn deposit(ctx: &mut Context<Deposit>, amount: u64) -> Result<()> {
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
			CpiContext::<_, 2>::new(
				ctx.accounts.system_program.address(),
				system_program::Transfer {
					from: ctx.accounts.depositor.cpi_handle_mut(),
					to: ctx.accounts.treasury.cpi_handle_mut(),
				},
			),
			amount,
		)?;
		Ok(())
	}

	pub fn add_member(ctx: &mut Context<AddMember>, role: u8, limit: u64) -> Result<()> {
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
		m.treasury = *ctx.accounts.treasury.address();
		m.authority = *ctx.accounts.member_wallet.address();
		m.spent = 0;
		m.limit = limit;
		m.bump = ctx.bumps.member;
		m.role = role;
		m.active = 1;
		Ok(())
	}

	pub fn update_member(
		ctx: &mut Context<UpdateMember>,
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

	pub fn remove_member(ctx: &mut Context<RemoveMember>) -> Result<()> {
		if ctx.accounts.member.authority != *ctx.accounts.member_wallet.address() {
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

	pub fn create_proposal(ctx: &mut Context<CreateProposal>, amount: u64) -> Result<()> {
		if amount == 0 {
			return Err(ProgramError::InvalidArgument.into());
		}
		if ctx.accounts.treasury.paused != 0 {
			return Err(ProgramError::InvalidAccountData.into());
		}
		if ctx.accounts.member.authority != *ctx.accounts.proposer.address()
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
		p.treasury = *ctx.accounts.treasury.address();
		p.proposer = *ctx.accounts.proposer.address();
		p.recipient = *ctx.accounts.recipient.address();
		p.last_approver = Address::default();
		p.id = id;
		p.amount = amount;
		p.bump = ctx.bumps.proposal;
		p.executed = 0;
		p.approvals = 0;
		Ok(())
	}

	pub fn approve_proposal(ctx: &mut Context<ApproveProposal>) -> Result<()> {
		if ctx.accounts.treasury.paused != 0 {
			return Err(ProgramError::InvalidAccountData.into());
		}
		let voter_key = *ctx.accounts.voter.address();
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

	pub fn execute_proposal(ctx: &mut Context<ExecuteProposal>) -> Result<()> {
		if ctx.accounts.treasury.paused != 0 {
			return Err(ProgramError::InvalidAccountData.into());
		}
		let exec_key = *ctx.accounts.executor.address();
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
	pub admin: Address,
	pub guardian: Address,
	pub proposal_nonce: u64,
	pub total_deposited: u64,
	pub bump: u8,
	pub paused: u8,
	pub member_count: u8,
	pub threshold: u8,
	pub _pad: [u8; 4],
}

#[account]
pub struct Member {
	pub treasury: Address,
	pub authority: Address,
	pub spent: u64,
	pub limit: u64,
	pub bump: u8,
	pub role: u8,
	pub active: u8,
	pub _pad: [u8; 5],
}

#[account]
pub struct Proposal {
	pub treasury: Address,
	pub proposer: Address,
	pub recipient: Address,
	pub last_approver: Address,
	pub id: u64,
	pub amount: u64,
	pub bump: u8,
	pub executed: u8,
	pub approvals: u8,
	pub _pad: [u8; 5],
}

#[derive(Accounts)]
pub struct InitTreasury {
	#[account(mut)]
	pub admin: Signer,
	#[account(init, payer = admin, seeds = [b"treasury", admin.address().as_ref()], bump)]
	pub treasury: Account<Treasury>,
	pub system_program: Program<System>,
}

#[derive(Accounts)]
pub struct SetGuardian {
	pub admin: Signer,
	#[account(
		mut,
		has_one = admin,
		seeds = [b"treasury", admin.address().as_ref()],
		bump = treasury.bump,
	)]
	pub treasury: Account<Treasury>,
}

#[derive(Accounts)]
pub struct SetPaused {
	pub authority: Signer,
	#[account(mut)]
	pub treasury: Account<Treasury>,
}

#[derive(Accounts)]
pub struct Deposit {
	#[account(mut)]
	pub depositor: Signer,
	#[account(mut)]
	pub treasury: Account<Treasury>,
	pub system_program: Program<System>,
}

#[derive(Accounts)]
pub struct AddMember {
	#[account(mut)]
	pub admin: Signer,
	#[account(
		mut,
		has_one = admin,
		seeds = [b"treasury", admin.address().as_ref()],
		bump = treasury.bump,
	)]
	pub treasury: Account<Treasury>,
	pub member_wallet: UncheckedAccount,
	#[account(
		init,
		payer = admin,
		seeds = [b"member", treasury.address().as_ref(), member_wallet.address().as_ref()],
		bump,
	)]
	pub member: Account<Member>,
	pub system_program: Program<System>,
}

#[derive(Accounts)]
pub struct UpdateMember {
	pub admin: Signer,
	#[account(
		has_one = admin,
		seeds = [b"treasury", admin.address().as_ref()],
		bump = treasury.bump,
	)]
	pub treasury: Account<Treasury>,
	#[account(
		mut,
		has_one = treasury,
		seeds = [b"member", treasury.address().as_ref(), member.authority.as_ref()],
		bump = member.bump,
	)]
	pub member: Account<Member>,
}

#[derive(Accounts)]
pub struct RemoveMember {
	#[account(mut)]
	pub admin: Signer,
	#[account(
		mut,
		has_one = admin,
		seeds = [b"treasury", admin.address().as_ref()],
		bump = treasury.bump,
	)]
	pub treasury: Account<Treasury>,
	pub member_wallet: UncheckedAccount,
	#[account(
		mut,
		has_one = treasury,
		close = admin,
		seeds = [b"member", treasury.address().as_ref(), member_wallet.address().as_ref()],
		bump = member.bump,
	)]
	pub member: Account<Member>,
}

#[derive(Accounts)]
pub struct CreateProposal {
	#[account(mut)]
	pub proposer: Signer,
	#[account(mut)]
	pub treasury: Account<Treasury>,
	#[account(
		has_one = treasury,
		seeds = [b"member", treasury.address().as_ref(), proposer.address().as_ref()],
		bump = member.bump,
	)]
	pub member: Account<Member>,
	pub recipient: UncheckedAccount,
	#[account(
		init,
		payer = proposer,
		seeds = [b"proposal", treasury.address().as_ref(), &treasury.proposal_nonce.to_le_bytes()],
		bump,
	)]
	pub proposal: Account<Proposal>,
	pub system_program: Program<System>,
}

#[derive(Accounts)]
pub struct ApproveProposal {
	pub voter: Signer,
	pub treasury: Account<Treasury>,
	#[account(
		has_one = treasury,
		seeds = [b"member", treasury.address().as_ref(), voter.address().as_ref()],
		bump = voter_member.bump,
	)]
	pub voter_member: Account<Member>,
	#[account(
		mut,
		has_one = treasury,
		seeds = [b"proposal", treasury.address().as_ref(), &proposal.id.to_le_bytes()],
		bump = proposal.bump,
	)]
	pub proposal: Account<Proposal>,
}

#[derive(Accounts)]
pub struct ExecuteProposal {
	pub executor: Signer,
	#[account(mut)]
	pub treasury: Account<Treasury>,
	#[account(
		mut,
		has_one = treasury,
		seeds = [b"member", treasury.address().as_ref(), executor.address().as_ref()],
		bump = executor_member.bump,
	)]
	pub executor_member: Account<Member>,
	#[account(
		mut,
		has_one = treasury,
		has_one = recipient,
		seeds = [b"proposal", treasury.address().as_ref(), &proposal.id.to_le_bytes()],
		bump = proposal.bump,
	)]
	pub proposal: Account<Proposal>,
	#[account(mut)]
	pub recipient: UncheckedAccount,
}
