//! Pina large benchmark: 10-instruction, 3-PDA-account-type multisig treasury
//! (`Treasury`, `Member`, `Proposal`).
#![no_std]

use pina::*;

declare_id!("8VWGXJZJJy9gRVtkNc8AfbwHwXkoAUbuaGeohRZC9SjC");

const SEED_TREASURY: &[u8] = b"treasury";
const SEED_MEMBER: &[u8] = b"member";
const SEED_PROPOSAL: &[u8] = b"proposal";

#[discriminator(entrypoint)]
pub enum TreasuryInstruction {
	InitTreasury = 0,
	SetGuardian = 1,
	SetPaused = 2,
	Deposit = 3,
	AddMember = 4,
	UpdateMember = 5,
	RemoveMember = 6,
	CreateProposal = 7,
	ApproveProposal = 8,
	ExecuteProposal = 9,
}

#[discriminator]
pub enum TreasuryAccountType {
	Treasury = 1,
	Member = 2,
	Proposal = 3,
}

#[account(discriminator = TreasuryAccountType)]
#[pda(seeds = [SEED_TREASURY, admin: Address], bump = bump)]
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

#[account(discriminator = TreasuryAccountType)]
#[pda(seeds = [SEED_MEMBER, treasury: Address, authority: Address], bump = bump)]
pub struct Member {
	pub bump: u8,
	pub role: u8,
	pub active: u8,
	pub treasury: Address,
	pub authority: Address,
	pub spent: u64,
	pub limit: u64,
}

#[account(discriminator = TreasuryAccountType)]
#[pda(seeds = [SEED_PROPOSAL, treasury: Address, id: u64], bump = bump)]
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

#[instruction(discriminator = TreasuryInstruction::InitTreasury)]
pub struct InitTreasuryInstruction {
	pub threshold: u8,
	pub guardian: Address,
	pub bump: u8,
}

#[instruction(discriminator = TreasuryInstruction::SetGuardian)]
pub struct SetGuardianInstruction {
	pub new_guardian: Address,
}

#[instruction(discriminator = TreasuryInstruction::SetPaused)]
pub struct SetPausedInstruction {
	pub paused: u8,
}

#[instruction(discriminator = TreasuryInstruction::Deposit)]
pub struct DepositInstruction {
	pub amount: u64,
}

#[instruction(discriminator = TreasuryInstruction::AddMember)]
pub struct AddMemberInstruction {
	pub role: u8,
	pub limit: u64,
	pub bump: u8,
}

#[instruction(discriminator = TreasuryInstruction::UpdateMember)]
pub struct UpdateMemberInstruction {
	pub role: u8,
	pub limit: u64,
	pub active: u8,
}

#[instruction(discriminator = TreasuryInstruction::RemoveMember)]
pub struct RemoveMemberInstruction {}

#[instruction(discriminator = TreasuryInstruction::CreateProposal)]
pub struct CreateProposalInstruction {
	pub amount: u64,
	pub bump: u8,
}

#[instruction(discriminator = TreasuryInstruction::ApproveProposal)]
pub struct ApproveProposalInstruction {}

#[instruction(discriminator = TreasuryInstruction::ExecuteProposal)]
pub struct ExecuteProposalInstruction {}

#[derive(Accounts, Debug)]
pub struct InitTreasuryAccounts<'a> {
	pub admin: &'a mut AccountView,
	pub treasury: &'a mut AccountView,
	pub system_program: &'a AccountView,
}

#[derive(Accounts, Debug)]
pub struct SetGuardianAccounts<'a> {
	pub admin: &'a AccountView,
	pub treasury: &'a mut AccountView,
}

#[derive(Accounts, Debug)]
pub struct SetPausedAccounts<'a> {
	pub authority: &'a AccountView,
	pub treasury: &'a mut AccountView,
}

#[derive(Accounts, Debug)]
pub struct DepositAccounts<'a> {
	pub depositor: &'a mut AccountView,
	pub treasury: &'a mut AccountView,
	pub system_program: &'a AccountView,
}

#[derive(Accounts, Debug)]
pub struct AddMemberAccounts<'a> {
	pub admin: &'a mut AccountView,
	pub treasury: &'a mut AccountView,
	pub member_wallet: &'a AccountView,
	pub member: &'a mut AccountView,
	pub system_program: &'a AccountView,
}

#[derive(Accounts, Debug)]
pub struct UpdateMemberAccounts<'a> {
	pub admin: &'a AccountView,
	pub treasury: &'a AccountView,
	pub member: &'a mut AccountView,
}

#[derive(Accounts, Debug)]
pub struct RemoveMemberAccounts<'a> {
	pub admin: &'a mut AccountView,
	pub treasury: &'a mut AccountView,
	pub member_wallet: &'a AccountView,
	pub member: &'a mut AccountView,
}

#[derive(Accounts, Debug)]
pub struct CreateProposalAccounts<'a> {
	pub proposer: &'a mut AccountView,
	pub treasury: &'a mut AccountView,
	pub member: &'a AccountView,
	pub recipient: &'a AccountView,
	pub proposal: &'a mut AccountView,
	pub system_program: &'a AccountView,
}

#[derive(Accounts, Debug)]
pub struct ApproveProposalAccounts<'a> {
	pub voter: &'a AccountView,
	pub treasury: &'a AccountView,
	pub voter_member: &'a AccountView,
	pub proposal: &'a mut AccountView,
}

#[derive(Accounts, Debug)]
pub struct ExecuteProposalAccounts<'a> {
	pub executor: &'a AccountView,
	pub treasury: &'a mut AccountView,
	pub executor_member: &'a mut AccountView,
	pub proposal: &'a mut AccountView,
	pub recipient: &'a mut AccountView,
}

impl<'a> ProcessAccountInfos<'a> for InitTreasuryAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = InitTreasuryInstruction::try_from_bytes(data)?;
		if args.threshold == 0 {
			return Err(ProgramError::InvalidArgument);
		}
		self.admin.assert_signer()?;
		self.treasury.assert_empty()?;
		self.system_program.assert_address(&system::ID)?;

		let admin_key = self.admin.address();
		let seeds = Treasury::seeds(admin_key);
		CreateProgramAccountWithUncheckedBump {
			account: self.treasury,
			payer: self.admin,
			owner: &ID,
			seeds: &seeds.as_slices(),
			bump: args.bump,
		}
		.invoke_with::<Treasury>(|t| {
			t.bump = args.bump;
			t.paused = 0;
			t.member_count = 0;
			t.threshold = args.threshold;
			t.admin = *admin_key;
			t.guardian = args.guardian;
			t.proposal_nonce.set(0);
			t.total_deposited.set(0);
			Ok(())
		})
	}
}

impl<'a> ProcessAccountInfos<'a> for SetGuardianAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = SetGuardianInstruction::try_from_bytes(data)?;
		self.admin.assert_signer()?;
		let admin_key = self.admin.address();
		let mut treasury = Treasury::load_pda_mut(self.treasury, admin_key, &ID)?;
		if &treasury.admin != admin_key {
			return Err(ProgramError::IncorrectAuthority);
		}
		treasury.guardian = args.new_guardian;
		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for SetPausedAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = SetPausedInstruction::try_from_bytes(data)?;
		self.authority.assert_signer()?;
		let auth_key = self.authority.address();
		let mut treasury = self.treasury.as_account_mut::<Treasury>(&ID)?;
		if &treasury.admin != auth_key && &treasury.guardian != auth_key {
			return Err(ProgramError::IncorrectAuthority);
		}
		treasury.paused = u8::from(args.paused != 0);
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
		self.depositor.assert_signer()?;
		self.system_program.assert_address(&system::ID)?;
		{
			let mut treasury = self.treasury.as_account_mut::<Treasury>(&ID)?;
			if treasury.paused != 0 {
				return Err(ProgramError::InvalidAccountData);
			}
			let next = treasury
				.total_deposited
				.get()
				.checked_add(amount)
				.ok_or(ProgramError::ArithmeticOverflow)?;
			treasury.total_deposited.set(next);
		}
		self.treasury.collect(amount, self.depositor)
	}
}

impl<'a> ProcessAccountInfos<'a> for AddMemberAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = AddMemberInstruction::try_from_bytes(data)?;
		if args.role == 0 || args.role > 3 {
			return Err(ProgramError::InvalidArgument);
		}
		self.admin.assert_signer()?;
		self.member.assert_empty()?;
		self.system_program.assert_address(&system::ID)?;

		let admin_key = self.admin.address();
		let treasury_view = *self.treasury;
		let treasury_key = treasury_view.address();
		let wallet_key = self.member_wallet.address();
		{
			let mut treasury = Treasury::load_pda_mut(self.treasury, admin_key, &ID)?;
			if &treasury.admin != admin_key {
				return Err(ProgramError::IncorrectAuthority);
			}
			treasury.member_count = treasury
				.member_count
				.checked_add(1)
				.ok_or(ProgramError::ArithmeticOverflow)?;
		}

		let seeds = Member::seeds(treasury_key, wallet_key);
		CreateProgramAccountWithUncheckedBump {
			account: self.member,
			payer: self.admin,
			owner: &ID,
			seeds: &seeds.as_slices(),
			bump: args.bump,
		}
		.invoke_with::<Member>(|m| {
			m.bump = args.bump;
			m.role = args.role;
			m.active = 1;
			m.treasury = *treasury_key;
			m.authority = *wallet_key;
			m.spent.set(0);
			m.limit.set(args.limit.get());
			Ok(())
		})
	}
}

impl<'a> ProcessAccountInfos<'a> for UpdateMemberAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = UpdateMemberInstruction::try_from_bytes(data)?;
		if args.role == 0 || args.role > 3 {
			return Err(ProgramError::InvalidArgument);
		}
		self.admin.assert_signer()?;
		let admin_key = self.admin.address();
		let treasury_key = self.treasury.address();
		let treasury = Treasury::load_pda(self.treasury, admin_key, &ID)?;
		if &treasury.admin != admin_key {
			return Err(ProgramError::IncorrectAuthority);
		}
		drop(treasury);

		let member_view = *self.member;
		let mut member = self.member.as_account_mut::<Member>(&ID)?;
		if &member.treasury != treasury_key {
			return Err(ProgramError::InvalidAccountData);
		}
		if !is_derived_address(
			member_view.address(),
			&Member::seeds(treasury_key, &member.authority).as_slices(),
			member.bump,
			&ID,
		) {
			return Err(ProgramError::InvalidSeeds);
		}
		member.role = args.role;
		member.limit.set(args.limit.get());
		member.active = u8::from(args.active != 0);
		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for RemoveMemberAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = RemoveMemberInstruction::try_from_bytes(data)?;
		self.admin.assert_signer()?;
		let admin_view = *self.admin;
		let admin_key = admin_view.address();
		let treasury_view = *self.treasury;
		let treasury_key = treasury_view.address();
		let wallet_key = self.member_wallet.address();
		{
			let mut treasury = Treasury::load_pda_mut(self.treasury, admin_key, &ID)?;
			if &treasury.admin != admin_key {
				return Err(ProgramError::IncorrectAuthority);
			}
			treasury.member_count = treasury
				.member_count
				.checked_sub(1)
				.ok_or(ProgramError::InvalidAccountData)?;
		}
		{
			let member = Member::load_pda(self.member, treasury_key, wallet_key, &ID)?;
			if &member.treasury != treasury_key || &member.authority != wallet_key {
				return Err(ProgramError::InvalidAccountData);
			}
		}
		self.member.close_account_zeroed(&ID, self.admin)
	}
}

impl<'a> ProcessAccountInfos<'a> for CreateProposalAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = CreateProposalInstruction::try_from_bytes(data)?;
		let amount = args.amount.get();
		if amount == 0 {
			return Err(ProgramError::InvalidArgument);
		}
		self.proposer.assert_signer()?;
		self.proposal.assert_empty()?;
		self.system_program.assert_address(&system::ID)?;

		let proposer_key = self.proposer.address();
		let treasury_view = *self.treasury;
		let treasury_key = treasury_view.address();
		let recipient_key = self.recipient.address();

		let id = {
			let mut treasury = self.treasury.as_account_mut::<Treasury>(&ID)?;
			if treasury.paused != 0 {
				return Err(ProgramError::InvalidAccountData);
			}
			let current = treasury.proposal_nonce.get();
			let next = current
				.checked_add(1)
				.ok_or(ProgramError::ArithmeticOverflow)?;
			treasury.proposal_nonce.set(next);
			current
		};
		{
			let member = Member::load_pda(self.member, treasury_key, proposer_key, &ID)?;
			if &member.treasury != treasury_key
				|| &member.authority != proposer_key
				|| member.active == 0
			{
				return Err(ProgramError::IncorrectAuthority);
			}
			if amount > member.limit.get() {
				return Err(ProgramError::InvalidArgument);
			}
		}

		let seeds = Proposal::seeds(treasury_key, id);
		CreateProgramAccountWithUncheckedBump {
			account: self.proposal,
			payer: self.proposer,
			owner: &ID,
			seeds: &seeds.as_slices(),
			bump: args.bump,
		}
		.invoke_with::<Proposal>(|p| {
			p.bump = args.bump;
			p.executed = 0;
			p.approvals = 0;
			p.treasury = *treasury_key;
			p.proposer = *proposer_key;
			p.recipient = *recipient_key;
			p.id.set(id);
			p.amount.set(amount);
			p.last_approver = Address::default();
			Ok(())
		})
	}
}

impl<'a> ProcessAccountInfos<'a> for ApproveProposalAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = ApproveProposalInstruction::try_from_bytes(data)?;
		self.voter.assert_signer()?;
		let voter_key = self.voter.address();
		let treasury_key = self.treasury.address();
		{
			let treasury = self.treasury.as_account::<Treasury>(&ID)?;
			if treasury.paused != 0 {
				return Err(ProgramError::InvalidAccountData);
			}
		}
		{
			let member = Member::load_pda(self.voter_member, treasury_key, voter_key, &ID)?;
			if &member.treasury != treasury_key
				|| &member.authority != voter_key
				|| member.active == 0
				|| (member.role & 1) == 0
			{
				return Err(ProgramError::IncorrectAuthority);
			}
		}
		let proposal_view = *self.proposal;
		let mut proposal = self.proposal.as_account_mut::<Proposal>(&ID)?;
		if &proposal.treasury != treasury_key || proposal.executed != 0 {
			return Err(ProgramError::InvalidAccountData);
		}
		if &proposal.last_approver == voter_key {
			return Err(ProgramError::InvalidArgument);
		}
		let id = proposal.id.get();
		if !is_derived_address(
			proposal_view.address(),
			&Proposal::seeds(treasury_key, id).as_slices(),
			proposal.bump,
			&ID,
		) {
			return Err(ProgramError::InvalidSeeds);
		}
		proposal.approvals = proposal
			.approvals
			.checked_add(1)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		proposal.last_approver = *voter_key;
		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for ExecuteProposalAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = ExecuteProposalInstruction::try_from_bytes(data)?;
		self.executor.assert_signer()?;
		let executor_key = self.executor.address();
		let treasury_view = *self.treasury;
		let treasury_key = treasury_view.address();
		let recipient_view = *self.recipient;
		let recipient_key = recipient_view.address();
		let proposal_view = *self.proposal;

		let threshold = {
			let treasury = self.treasury.as_account::<Treasury>(&ID)?;
			if treasury.paused != 0 {
				return Err(ProgramError::InvalidAccountData);
			}
			treasury.threshold
		};

		let amount = {
			let mut proposal = self.proposal.as_account_mut::<Proposal>(&ID)?;
			if &proposal.treasury != treasury_key
				|| proposal.executed != 0
				|| &proposal.recipient != recipient_key
			{
				return Err(ProgramError::InvalidAccountData);
			}
			if proposal.approvals < threshold {
				return Err(ProgramError::MissingRequiredSignature);
			}
			let id = proposal.id.get();
			if !is_derived_address(
				proposal_view.address(),
				&Proposal::seeds(treasury_key, id).as_slices(),
				proposal.bump,
				&ID,
			) {
				return Err(ProgramError::InvalidSeeds);
			}
			proposal.executed = 1;
			proposal.amount.get()
		};

		{
			let mut member =
				Member::load_pda_mut(self.executor_member, treasury_key, executor_key, &ID)?;
			if &member.treasury != treasury_key
				|| &member.authority != executor_key
				|| member.active == 0
				|| (member.role & 2) == 0
			{
				return Err(ProgramError::IncorrectAuthority);
			}
			let next_spent = member
				.spent
				.get()
				.checked_add(amount)
				.ok_or(ProgramError::ArithmeticOverflow)?;
			if next_spent > member.limit.get() {
				return Err(ProgramError::InvalidArgument);
			}
			member.spent.set(next_spent);
		}

		self.treasury.send_owned(&ID, amount, self.recipient)
	}
}

dispatch_entrypoint!(TreasuryInstruction);
