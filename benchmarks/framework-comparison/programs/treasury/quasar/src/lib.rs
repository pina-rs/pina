//! Quasar large benchmark: 10-instruction, 3-PDA-account-type multisig treasury.
#![no_std]

use quasar_lang::prelude::*;

declare_id!("8VWGXJZJJy9gRVtkNc8AfbwHwXkoAUbuaGeohRZC9SjC");

#[account(discriminator = 1)]
#[seeds(b"treasury", admin: Address)]
pub struct Treasury {
	pub bump: u8,
	pub paused: u8,
	pub member_count: u8,
	pub threshold: u8,
	pub admin: Address,
	pub guardian: Address,
	pub proposal_nonce: u64,
	pub total_deposited: u64,
}

#[account(discriminator = 2)]
#[seeds(b"member", treasury: Address, authority: Address)]
pub struct Member {
	pub bump: u8,
	pub role: u8,
	pub active: u8,
	pub treasury: Address,
	pub authority: Address,
	pub spent: u64,
	pub limit: u64,
}

#[account(discriminator = 3)]
#[seeds(b"proposal", treasury: Address, id: u64)]
pub struct Proposal {
	pub bump: u8,
	pub executed: u8,
	pub approvals: u8,
	pub treasury: Address,
	pub proposer: Address,
	pub recipient: Address,
	pub id: u64,
	pub amount: u64,
	pub last_approver: Address,
}

#[derive(InstructionData)]
pub struct InitTreasuryArgs {
	pub threshold: u8,
	pub guardian: Address,
}

#[derive(InstructionData)]
pub struct SetGuardianArgs {
	pub new_guardian: Address,
}

#[derive(InstructionData)]
pub struct SetPausedArgs {
	pub paused: u8,
}

#[derive(InstructionData)]
pub struct AmountArgs {
	pub amount: u64,
}

#[derive(InstructionData)]
pub struct AddMemberArgs {
	pub role: u8,
	pub limit: u64,
}

#[derive(InstructionData)]
pub struct UpdateMemberArgs {
	pub role: u8,
	pub limit: u64,
	pub active: u8,
}

#[derive(Accounts)]
pub struct InitTreasury {
	#[account(mut)]
	pub admin: Signer,
	#[account(init(payer = admin), seeds(admin))]
	pub treasury: Pda<Account<Treasury>>,
	pub system_program: Program<SystemProgram>,
}

#[derive(Accounts)]
pub struct SetGuardian {
	pub admin: Signer,
	#[account(mut, has_one(admin), seeds(admin, bump = treasury.bump()))]
	pub treasury: Pda<Account<Treasury>>,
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
	pub system_program: Program<SystemProgram>,
}

#[derive(Accounts)]
pub struct AddMember {
	#[account(mut)]
	pub admin: Signer,
	#[account(mut, has_one(admin), seeds(admin, bump = treasury.bump()))]
	pub treasury: Pda<Account<Treasury>>,
	pub member_wallet: UncheckedAccount,
	#[account(init(payer = admin), seeds(treasury, member_wallet))]
	pub member: Pda<Account<Member>>,
	pub system_program: Program<SystemProgram>,
}

#[derive(Accounts)]
pub struct UpdateMember {
	pub admin: Signer,
	#[account(has_one(admin), seeds(admin, bump = treasury.bump()))]
	pub treasury: Pda<Account<Treasury>>,
	#[account(mut, has_one(treasury), seeds(treasury, member.authority(), bump = member.bump()))]
	pub member: Pda<Account<Member>>,
}

#[derive(Accounts)]
pub struct RemoveMember {
	#[account(mut)]
	pub admin: Signer,
	#[account(mut, has_one(admin), seeds(admin, bump = treasury.bump()))]
	pub treasury: Pda<Account<Treasury>>,
	pub member_wallet: UncheckedAccount,
	#[account(
		mut,
		has_one(treasury),
		close(to = admin),
		seeds(treasury, member_wallet, bump = member.bump()),
	)]
	pub member: Pda<Account<Member>>,
}

#[derive(Accounts)]
pub struct CreateProposal {
	#[account(mut)]
	pub proposer: Signer,
	#[account(mut)]
	pub treasury: Account<Treasury>,
	#[account(has_one(treasury), seeds(treasury, proposer, bump = member.bump()))]
	pub member: Pda<Account<Member>>,
	pub recipient: UncheckedAccount,
	#[account(init(payer = proposer), seeds(treasury, treasury.proposal_nonce()))]
	pub proposal: Pda<Account<Proposal>>,
	pub system_program: Program<SystemProgram>,
}

#[derive(Accounts)]
pub struct ApproveProposal {
	pub voter: Signer,
	pub treasury: Account<Treasury>,
	#[account(has_one(treasury), seeds(treasury, voter, bump = voter_member.bump()))]
	pub voter_member: Pda<Account<Member>>,
	#[account(mut, has_one(treasury), seeds(treasury, proposal.id(), bump = proposal.bump()))]
	pub proposal: Pda<Account<Proposal>>,
}

#[derive(Accounts)]
pub struct ExecuteProposal {
	pub executor: Signer,
	#[account(mut)]
	pub treasury: Account<Treasury>,
	#[account(mut, has_one(treasury), seeds(treasury, executor, bump = executor_member.bump()))]
	pub executor_member: Pda<Account<Member>>,
	#[account(mut, has_one(treasury), has_one(recipient), seeds(treasury, proposal.id(), bump = proposal.bump()))]
	pub proposal: Pda<Account<Proposal>>,
	#[account(mut)]
	pub recipient: UncheckedAccount,
}

#[program]
mod treasury_quasar {
	use super::*;

	#[instruction(0)]
	pub fn init_treasury(mut ctx: Ctx<InitTreasury, InitTreasuryArgs>) -> Result<()> {
		require!(ctx.data.threshold > 0, ProgramError::InvalidArgument);
		let admin = *ctx.accounts.admin.address();
		let bump = ctx.accounts.treasury.bump();
		ctx.accounts.treasury.set_inner(&Treasury {
			bump,
			paused: 0,
			member_count: 0,
			threshold: ctx.data.threshold,
			admin,
			guardian: ctx.data.guardian,
			proposal_nonce: 0,
			total_deposited: 0,
		})?;
		Ok(())
	}

	#[instruction(1)]
	pub fn set_guardian(mut ctx: Ctx<SetGuardian, SetGuardianArgs>) -> Result<()> {
		ctx.accounts.treasury.set_guardian(ctx.data.new_guardian)?;
		Ok(())
	}

	#[instruction(2)]
	pub fn set_paused(mut ctx: Ctx<SetPaused, SetPausedArgs>) -> Result<()> {
		let auth = *ctx.accounts.authority.address();
		let t = &mut ctx.accounts.treasury;
		require!(
			*t.admin() == auth || *t.guardian() == auth,
			ProgramError::IncorrectAuthority
		);
		t.set_paused(u8::from(ctx.data.paused != 0))?;
		Ok(())
	}

	#[instruction(3)]
	pub fn deposit(mut ctx: Ctx<Deposit, AmountArgs>) -> Result<()> {
		let amount = ctx.data.amount;
		require!(amount > 0, ProgramError::InvalidArgument);
		let Deposit {
			depositor,
			treasury,
			system_program,
		} = &mut ctx.accounts;
		require!(treasury.paused() == 0, ProgramError::InvalidAccountData);
		let next = treasury
			.total_deposited()
			.checked_add(amount)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		treasury.set_total_deposited(next)?;
		system_program
			.transfer(depositor, treasury, amount)
			.invoke()
	}

	#[instruction(4)]
	pub fn add_member(mut ctx: Ctx<AddMember, AddMemberArgs>) -> Result<()> {
		require!(
			ctx.data.role >= 1 && ctx.data.role <= 3,
			ProgramError::InvalidArgument
		);
		let next_count = ctx
			.accounts
			.treasury
			.member_count()
			.checked_add(1)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		ctx.accounts.treasury.set_member_count(next_count)?;
		let treasury_key = *ctx.accounts.treasury.address();
		let wallet_key = *ctx.accounts.member_wallet.address();
		let bump = ctx.accounts.member.bump();
		ctx.accounts.member.set_inner(&Member {
			bump,
			role: ctx.data.role,
			active: 1,
			treasury: treasury_key,
			authority: wallet_key,
			spent: 0,
			limit: ctx.data.limit,
		})?;
		Ok(())
	}

	#[instruction(5)]
	pub fn update_member(mut ctx: Ctx<UpdateMember, UpdateMemberArgs>) -> Result<()> {
		require!(
			ctx.data.role >= 1 && ctx.data.role <= 3,
			ProgramError::InvalidArgument
		);
		let m = &mut ctx.accounts.member;
		m.set_role(ctx.data.role)?;
		m.set_limit(ctx.data.limit)?;
		m.set_active(u8::from(ctx.data.active != 0))?;
		Ok(())
	}

	#[instruction(6)]
	pub fn remove_member(mut ctx: Ctx<RemoveMember>) -> Result<()> {
		require!(
			*ctx.accounts.member.authority() == *ctx.accounts.member_wallet.address(),
			ProgramError::InvalidAccountData
		);
		let next = ctx
			.accounts
			.treasury
			.member_count()
			.checked_sub(1)
			.ok_or(ProgramError::InvalidAccountData)?;
		ctx.accounts.treasury.set_member_count(next)?;
		Ok(())
	}

	#[instruction(7)]
	pub fn create_proposal(mut ctx: Ctx<CreateProposal, AmountArgs>) -> Result<()> {
		let amount = ctx.data.amount;
		require!(amount > 0, ProgramError::InvalidArgument);
		require!(
			ctx.accounts.treasury.paused() == 0,
			ProgramError::InvalidAccountData
		);
		require!(
			*ctx.accounts.member.authority() == *ctx.accounts.proposer.address()
				&& ctx.accounts.member.active() != 0,
			ProgramError::IncorrectAuthority
		);
		require!(
			amount <= ctx.accounts.member.limit(),
			ProgramError::InvalidArgument
		);
		let id = ctx.accounts.treasury.proposal_nonce();
		let next_nonce = id.checked_add(1).ok_or(ProgramError::ArithmeticOverflow)?;
		ctx.accounts.treasury.set_proposal_nonce(next_nonce)?;
		let treasury_key = *ctx.accounts.treasury.address();
		let proposer_key = *ctx.accounts.proposer.address();
		let recipient_key = *ctx.accounts.recipient.address();
		let bump = ctx.accounts.proposal.bump();
		ctx.accounts.proposal.set_inner(&Proposal {
			bump,
			executed: 0,
			approvals: 0,
			treasury: treasury_key,
			proposer: proposer_key,
			recipient: recipient_key,
			id,
			amount,
			last_approver: Address::default(),
		})?;
		Ok(())
	}

	#[instruction(8)]
	pub fn approve_proposal(mut ctx: Ctx<ApproveProposal>) -> Result<()> {
		require!(
			ctx.accounts.treasury.paused() == 0,
			ProgramError::InvalidAccountData
		);
		let voter_key = *ctx.accounts.voter.address();
		require!(
			*ctx.accounts.voter_member.authority() == voter_key
				&& ctx.accounts.voter_member.active() != 0
				&& (ctx.accounts.voter_member.role() & 1) != 0,
			ProgramError::IncorrectAuthority
		);
		require!(
			ctx.accounts.proposal.executed() == 0,
			ProgramError::InvalidAccountData
		);
		require!(
			*ctx.accounts.proposal.last_approver() != voter_key,
			ProgramError::InvalidArgument
		);
		let next = ctx
			.accounts
			.proposal
			.approvals()
			.checked_add(1)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		ctx.accounts.proposal.set_approvals(next)?;
		ctx.accounts.proposal.set_last_approver(voter_key)?;
		Ok(())
	}

	#[instruction(9)]
	pub fn execute_proposal(mut ctx: Ctx<ExecuteProposal>) -> Result<()> {
		require!(
			ctx.accounts.treasury.paused() == 0,
			ProgramError::InvalidAccountData
		);
		let exec_key = *ctx.accounts.executor.address();
		let ExecuteProposal {
			treasury,
			executor_member,
			proposal,
			recipient,
			..
		} = &mut ctx.accounts;
		require!(
			*executor_member.authority() == exec_key
				&& executor_member.active() != 0
				&& (executor_member.role() & 2) != 0,
			ProgramError::IncorrectAuthority
		);
		require!(proposal.executed() == 0, ProgramError::InvalidAccountData);
		require!(
			proposal.approvals() >= treasury.threshold(),
			ProgramError::MissingRequiredSignature
		);
		let amount = proposal.amount();
		let next_spent = executor_member
			.spent()
			.checked_add(amount)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		require!(
			next_spent <= executor_member.limit(),
			ProgramError::InvalidArgument
		);
		executor_member.set_spent(next_spent)?;
		proposal.set_executed(1)?;
		treasury.sub_lamports(amount)?;
		recipient.add_lamports(amount)
	}
}
