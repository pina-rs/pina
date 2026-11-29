//! Hand-written Pinocchio 0.12.0 large benchmark: 10-instruction, 3-PDA-type treasury.
#![no_std]

use pinocchio::account::AccountView;
use pinocchio::address::Address;
use pinocchio::error::ProgramError;
use pinocchio::error::ProgramResult;
use pinocchio::instruction::cpi::Seed;
use pinocchio::instruction::cpi::Signer;
use pinocchio::sysvars::Sysvar;
use pinocchio_system::instructions::CreateAccount;
use pinocchio_system::instructions::Transfer;

pinocchio::program_entrypoint!(process_instruction);
pinocchio::no_allocator!();
pinocchio::nostd_panic_handler!();

const SEED_TREASURY: &[u8] = b"treasury";
const SEED_MEMBER: &[u8] = b"member";
const SEED_PROPOSAL: &[u8] = b"proposal";

const DISC_TREASURY: u8 = 1;
const DISC_MEMBER: u8 = 2;
const DISC_PROPOSAL: u8 = 3;

// Treasury: disc(1) bump(1) paused(1) member_count(1) threshold(1) admin(32) guardian(32) nonce(8) deposited(8) = 85
const TREASURY_SPACE: usize = 85;
// Member: disc(1) bump(1) role(1) active(1) treasury(32) authority(32) spent(8) limit(8) = 84
const MEMBER_SPACE: usize = 84;
// Proposal: disc(1) bump(1) executed(1) approvals(1) treasury(32) proposer(32) recipient(32) id(8) amount(8) last_approver(32) = 148
const PROPOSAL_SPACE: usize = 148;

const SYSTEM_PROGRAM: Address = Address::new_from_array([0u8; 32]);

fn process_instruction(
	program_id: &Address,
	accounts: &mut [AccountView],
	data: &[u8],
) -> ProgramResult {
	let (&disc, rest) = data
		.split_first()
		.ok_or(ProgramError::InvalidInstructionData)?;
	match disc {
		0 => init_treasury(program_id, accounts, rest),
		1 => set_guardian(program_id, accounts, rest),
		2 => set_paused(program_id, accounts, rest),
		3 => deposit(program_id, accounts, rest),
		4 => add_member(program_id, accounts, rest),
		5 => update_member(program_id, accounts, rest),
		6 => remove_member(program_id, accounts, rest),
		7 => create_proposal(program_id, accounts, rest),
		8 => approve_proposal(program_id, accounts, rest),
		9 => execute_proposal(program_id, accounts, rest),
		_ => Err(ProgramError::InvalidInstructionData),
	}
}

fn verify_pda(account: &AccountView, seeds: &[&[u8]], program_id: &Address) -> ProgramResult {
	let derived = Address::create_program_address(seeds, program_id)
		.map_err(|_| ProgramError::InvalidSeeds)?;
	if account.address() != &derived {
		return Err(ProgramError::InvalidSeeds);
	}
	Ok(())
}

fn read_u64(slice: &[u8]) -> u64 {
	u64::from_le_bytes(slice.try_into().unwrap())
}

fn init_treasury(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
	let [admin, treasury, system_program] = accounts else {
		return Err(ProgramError::NotEnoughAccountKeys);
	};
	if data.len() != 34 {
		return Err(ProgramError::InvalidInstructionData);
	}
	let threshold = data[0];
	let guardian = &data[1..33];
	let bump = data[33];
	if threshold == 0 {
		return Err(ProgramError::InvalidArgument);
	}
	if !admin.is_signer() {
		return Err(ProgramError::MissingRequiredSignature);
	}
	if !treasury.is_data_empty() {
		return Err(ProgramError::AccountAlreadyInitialized);
	}
	if system_program.address() != &SYSTEM_PROGRAM {
		return Err(ProgramError::InvalidArgument);
	}
	let bump_seed = [bump];
	let seeds = [
		Seed::from(SEED_TREASURY),
		Seed::from(admin.address().as_ref()),
		Seed::from(&bump_seed[..]),
	];
	CreateAccount {
		from: admin,
		to: treasury,
		lamports: pinocchio::sysvars::rent::Rent::get()?.try_minimum_balance(TREASURY_SPACE)?,
		space: TREASURY_SPACE as u64,
		owner: program_id,
	}
	.invoke_signed(&[Signer::from(&seeds)])?;

	let mut raw = treasury.try_borrow_mut()?;
	raw[0] = DISC_TREASURY;
	raw[1] = bump;
	raw[2] = 0;
	raw[3] = 0;
	raw[4] = threshold;
	raw[5..37].copy_from_slice(admin.address().as_ref());
	raw[37..69].copy_from_slice(guardian);
	raw[69..77].copy_from_slice(&0u64.to_le_bytes());
	raw[77..85].copy_from_slice(&0u64.to_le_bytes());
	Ok(())
}

fn set_guardian(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
	let [admin, treasury] = accounts else {
		return Err(ProgramError::NotEnoughAccountKeys);
	};
	if data.len() != 32 {
		return Err(ProgramError::InvalidInstructionData);
	}
	if !admin.is_signer() {
		return Err(ProgramError::MissingRequiredSignature);
	}
	if !treasury.owned_by(program_id) {
		return Err(ProgramError::InvalidAccountOwner);
	}
	let bump = {
		let raw = treasury.try_borrow()?;
		if raw.len() != TREASURY_SPACE || raw[0] != DISC_TREASURY {
			return Err(ProgramError::InvalidAccountData);
		}
		if &raw[5..37] != admin.address().as_ref() {
			return Err(ProgramError::IncorrectAuthority);
		}
		raw[1]
	};
	verify_pda(
		treasury,
		&[SEED_TREASURY, admin.address().as_ref(), &[bump]],
		program_id,
	)?;
	let mut raw = treasury.try_borrow_mut()?;
	raw[37..69].copy_from_slice(data);
	Ok(())
}

fn set_paused(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
	let [authority, treasury] = accounts else {
		return Err(ProgramError::NotEnoughAccountKeys);
	};
	if data.len() != 1 {
		return Err(ProgramError::InvalidInstructionData);
	}
	if !authority.is_signer() {
		return Err(ProgramError::MissingRequiredSignature);
	}
	if !treasury.owned_by(program_id) {
		return Err(ProgramError::InvalidAccountOwner);
	}
	let mut raw = treasury.try_borrow_mut()?;
	if raw.len() != TREASURY_SPACE || raw[0] != DISC_TREASURY {
		return Err(ProgramError::InvalidAccountData);
	}
	let auth = authority.address().as_ref();
	if &raw[5..37] != auth && &raw[37..69] != auth {
		return Err(ProgramError::IncorrectAuthority);
	}
	raw[2] = u8::from(data[0] != 0);
	Ok(())
}

fn deposit(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
	let [depositor, treasury, system_program] = accounts else {
		return Err(ProgramError::NotEnoughAccountKeys);
	};
	if data.len() != 8 {
		return Err(ProgramError::InvalidInstructionData);
	}
	let amount = read_u64(data);
	if amount == 0 {
		return Err(ProgramError::InvalidArgument);
	}
	if !depositor.is_signer() {
		return Err(ProgramError::MissingRequiredSignature);
	}
	if system_program.address() != &SYSTEM_PROGRAM {
		return Err(ProgramError::InvalidArgument);
	}
	if !treasury.owned_by(program_id) {
		return Err(ProgramError::InvalidAccountOwner);
	}
	{
		let mut raw = treasury.try_borrow_mut()?;
		if raw.len() != TREASURY_SPACE || raw[0] != DISC_TREASURY || raw[2] != 0 {
			return Err(ProgramError::InvalidAccountData);
		}
		let next = read_u64(&raw[77..85])
			.checked_add(amount)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		raw[77..85].copy_from_slice(&next.to_le_bytes());
	}
	Transfer {
		from: depositor,
		to: treasury,
		lamports: amount,
	}
	.invoke()
}

fn add_member(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
	let [admin, treasury, member_wallet, member, system_program] = accounts else {
		return Err(ProgramError::NotEnoughAccountKeys);
	};
	if data.len() != 10 {
		return Err(ProgramError::InvalidInstructionData);
	}
	let role = data[0];
	let limit = read_u64(&data[1..9]);
	let bump = data[9];
	if role == 0 || role > 3 {
		return Err(ProgramError::InvalidArgument);
	}
	if !admin.is_signer() {
		return Err(ProgramError::MissingRequiredSignature);
	}
	if !member.is_data_empty() {
		return Err(ProgramError::AccountAlreadyInitialized);
	}
	if system_program.address() != &SYSTEM_PROGRAM {
		return Err(ProgramError::InvalidArgument);
	}
	if !treasury.owned_by(program_id) {
		return Err(ProgramError::InvalidAccountOwner);
	}
	let t_bump = {
		let mut raw = treasury.try_borrow_mut()?;
		if raw.len() != TREASURY_SPACE || raw[0] != DISC_TREASURY {
			return Err(ProgramError::InvalidAccountData);
		}
		if &raw[5..37] != admin.address().as_ref() {
			return Err(ProgramError::IncorrectAuthority);
		}
		raw[3] = raw[3]
			.checked_add(1)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		raw[1]
	};
	verify_pda(
		treasury,
		&[SEED_TREASURY, admin.address().as_ref(), &[t_bump]],
		program_id,
	)?;

	let bump_seed = [bump];
	let seeds = [
		Seed::from(SEED_MEMBER),
		Seed::from(treasury.address().as_ref()),
		Seed::from(member_wallet.address().as_ref()),
		Seed::from(&bump_seed[..]),
	];
	CreateAccount {
		from: admin,
		to: member,
		lamports: pinocchio::sysvars::rent::Rent::get()?.try_minimum_balance(MEMBER_SPACE)?,
		space: MEMBER_SPACE as u64,
		owner: program_id,
	}
	.invoke_signed(&[Signer::from(&seeds)])?;

	let mut raw = member.try_borrow_mut()?;
	raw[0] = DISC_MEMBER;
	raw[1] = bump;
	raw[2] = role;
	raw[3] = 1;
	raw[4..36].copy_from_slice(treasury.address().as_ref());
	raw[36..68].copy_from_slice(member_wallet.address().as_ref());
	raw[68..76].copy_from_slice(&0u64.to_le_bytes());
	raw[76..84].copy_from_slice(&limit.to_le_bytes());
	Ok(())
}

fn update_member(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
	let [admin, treasury, member] = accounts else {
		return Err(ProgramError::NotEnoughAccountKeys);
	};
	if data.len() != 10 {
		return Err(ProgramError::InvalidInstructionData);
	}
	let role = data[0];
	let limit = read_u64(&data[1..9]);
	let active = u8::from(data[9] != 0);
	if role == 0 || role > 3 {
		return Err(ProgramError::InvalidArgument);
	}
	if !admin.is_signer() {
		return Err(ProgramError::MissingRequiredSignature);
	}
	if !treasury.owned_by(program_id) || !member.owned_by(program_id) {
		return Err(ProgramError::InvalidAccountOwner);
	}
	let t_bump = {
		let raw = treasury.try_borrow()?;
		if raw.len() != TREASURY_SPACE || raw[0] != DISC_TREASURY {
			return Err(ProgramError::InvalidAccountData);
		}
		if &raw[5..37] != admin.address().as_ref() {
			return Err(ProgramError::IncorrectAuthority);
		}
		raw[1]
	};
	verify_pda(
		treasury,
		&[SEED_TREASURY, admin.address().as_ref(), &[t_bump]],
		program_id,
	)?;

	let (m_bump, mut m_auth) = (0u8, [0u8; 32]);
	let m_bump = {
		let raw = member.try_borrow()?;
		if raw.len() != MEMBER_SPACE
			|| raw[0] != DISC_MEMBER
			|| &raw[4..36] != treasury.address().as_ref()
		{
			return Err(ProgramError::InvalidAccountData);
		}
		m_auth.copy_from_slice(&raw[36..68]);
		raw[1]
	};
	let _ = m_bump;
	verify_pda(
		member,
		&[SEED_MEMBER, treasury.address().as_ref(), &m_auth, &[m_bump]],
		program_id,
	)?;
	let mut raw = member.try_borrow_mut()?;
	raw[2] = role;
	raw[3] = active;
	raw[76..84].copy_from_slice(&limit.to_le_bytes());
	Ok(())
}

fn remove_member(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
	let [admin, treasury, member_wallet, member] = accounts else {
		return Err(ProgramError::NotEnoughAccountKeys);
	};
	if !data.is_empty() {
		return Err(ProgramError::InvalidInstructionData);
	}
	if !admin.is_signer() {
		return Err(ProgramError::MissingRequiredSignature);
	}
	if !treasury.owned_by(program_id) || !member.owned_by(program_id) {
		return Err(ProgramError::InvalidAccountOwner);
	}
	let t_bump = {
		let mut raw = treasury.try_borrow_mut()?;
		if raw.len() != TREASURY_SPACE || raw[0] != DISC_TREASURY {
			return Err(ProgramError::InvalidAccountData);
		}
		if &raw[5..37] != admin.address().as_ref() {
			return Err(ProgramError::IncorrectAuthority);
		}
		raw[3] = raw[3]
			.checked_sub(1)
			.ok_or(ProgramError::InvalidAccountData)?;
		raw[1]
	};
	verify_pda(
		treasury,
		&[SEED_TREASURY, admin.address().as_ref(), &[t_bump]],
		program_id,
	)?;

	let m_bump = {
		let raw = member.try_borrow()?;
		if raw.len() != MEMBER_SPACE
			|| raw[0] != DISC_MEMBER
			|| &raw[4..36] != treasury.address().as_ref()
			|| &raw[36..68] != member_wallet.address().as_ref()
		{
			return Err(ProgramError::InvalidAccountData);
		}
		raw[1]
	};
	verify_pda(
		member,
		&[
			SEED_MEMBER,
			treasury.address().as_ref(),
			member_wallet.address().as_ref(),
			&[m_bump],
		],
		program_id,
	)?;

	{
		let mut raw = member.try_borrow_mut()?;
		raw.fill(0);
	}
	let dest = admin
		.lamports()
		.checked_add(member.lamports())
		.ok_or(ProgramError::ArithmeticOverflow)?;
	admin.set_lamports(dest);
	member.set_lamports(0);
	member.close()
}

fn create_proposal(
	program_id: &Address,
	accounts: &mut [AccountView],
	data: &[u8],
) -> ProgramResult {
	let [
		proposer,
		treasury,
		member,
		recipient,
		proposal,
		system_program,
	] = accounts
	else {
		return Err(ProgramError::NotEnoughAccountKeys);
	};
	if data.len() != 9 {
		return Err(ProgramError::InvalidInstructionData);
	}
	let amount = read_u64(&data[0..8]);
	let bump = data[8];
	if amount == 0 {
		return Err(ProgramError::InvalidArgument);
	}
	if !proposer.is_signer() {
		return Err(ProgramError::MissingRequiredSignature);
	}
	if !proposal.is_data_empty() {
		return Err(ProgramError::AccountAlreadyInitialized);
	}
	if system_program.address() != &SYSTEM_PROGRAM {
		return Err(ProgramError::InvalidArgument);
	}
	if !treasury.owned_by(program_id) || !member.owned_by(program_id) {
		return Err(ProgramError::InvalidAccountOwner);
	}
	let id = {
		let mut raw = treasury.try_borrow_mut()?;
		if raw.len() != TREASURY_SPACE || raw[0] != DISC_TREASURY || raw[2] != 0 {
			return Err(ProgramError::InvalidAccountData);
		}
		let current = read_u64(&raw[69..77]);
		let next = current
			.checked_add(1)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		raw[69..77].copy_from_slice(&next.to_le_bytes());
		current
	};
	let m_bump = {
		let raw = member.try_borrow()?;
		if raw.len() != MEMBER_SPACE || raw[0] != DISC_MEMBER {
			return Err(ProgramError::InvalidAccountData);
		}
		if &raw[4..36] != treasury.address().as_ref()
			|| &raw[36..68] != proposer.address().as_ref()
			|| raw[3] == 0
		{
			return Err(ProgramError::IncorrectAuthority);
		}
		if amount > read_u64(&raw[76..84]) {
			return Err(ProgramError::InvalidArgument);
		}
		raw[1]
	};
	verify_pda(
		member,
		&[
			SEED_MEMBER,
			treasury.address().as_ref(),
			proposer.address().as_ref(),
			&[m_bump],
		],
		program_id,
	)?;

	let id_bytes = id.to_le_bytes();
	let bump_seed = [bump];
	let seeds = [
		Seed::from(SEED_PROPOSAL),
		Seed::from(treasury.address().as_ref()),
		Seed::from(&id_bytes[..]),
		Seed::from(&bump_seed[..]),
	];
	CreateAccount {
		from: proposer,
		to: proposal,
		lamports: pinocchio::sysvars::rent::Rent::get()?.try_minimum_balance(PROPOSAL_SPACE)?,
		space: PROPOSAL_SPACE as u64,
		owner: program_id,
	}
	.invoke_signed(&[Signer::from(&seeds)])?;

	let mut raw = proposal.try_borrow_mut()?;
	raw[0] = DISC_PROPOSAL;
	raw[1] = bump;
	raw[2] = 0;
	raw[3] = 0;
	raw[4..36].copy_from_slice(treasury.address().as_ref());
	raw[36..68].copy_from_slice(proposer.address().as_ref());
	raw[68..100].copy_from_slice(recipient.address().as_ref());
	raw[100..108].copy_from_slice(&id_bytes);
	raw[108..116].copy_from_slice(&amount.to_le_bytes());
	raw[116..148].fill(0);
	Ok(())
}

fn approve_proposal(
	program_id: &Address,
	accounts: &mut [AccountView],
	data: &[u8],
) -> ProgramResult {
	let [voter, treasury, voter_member, proposal] = accounts else {
		return Err(ProgramError::NotEnoughAccountKeys);
	};
	if !data.is_empty() {
		return Err(ProgramError::InvalidInstructionData);
	}
	if !voter.is_signer() {
		return Err(ProgramError::MissingRequiredSignature);
	}
	if !treasury.owned_by(program_id)
		|| !voter_member.owned_by(program_id)
		|| !proposal.owned_by(program_id)
	{
		return Err(ProgramError::InvalidAccountOwner);
	}
	{
		let raw = treasury.try_borrow()?;
		if raw.len() != TREASURY_SPACE || raw[0] != DISC_TREASURY || raw[2] != 0 {
			return Err(ProgramError::InvalidAccountData);
		}
	}
	let m_bump = {
		let raw = voter_member.try_borrow()?;
		if raw.len() != MEMBER_SPACE || raw[0] != DISC_MEMBER {
			return Err(ProgramError::InvalidAccountData);
		}
		if &raw[4..36] != treasury.address().as_ref()
			|| &raw[36..68] != voter.address().as_ref()
			|| raw[3] == 0
			|| (raw[2] & 1) == 0
		{
			return Err(ProgramError::IncorrectAuthority);
		}
		raw[1]
	};
	verify_pda(
		voter_member,
		&[
			SEED_MEMBER,
			treasury.address().as_ref(),
			voter.address().as_ref(),
			&[m_bump],
		],
		program_id,
	)?;
	let (p_bump, id) = {
		let raw = proposal.try_borrow()?;
		if raw.len() != PROPOSAL_SPACE
			|| raw[0] != DISC_PROPOSAL
			|| &raw[4..36] != treasury.address().as_ref()
			|| raw[2] != 0
		{
			return Err(ProgramError::InvalidAccountData);
		}
		if &raw[116..148] == voter.address().as_ref() {
			return Err(ProgramError::InvalidArgument);
		}
		(raw[1], read_u64(&raw[100..108]))
	};
	let id_bytes = id.to_le_bytes();
	verify_pda(
		proposal,
		&[
			SEED_PROPOSAL,
			treasury.address().as_ref(),
			&id_bytes,
			&[p_bump],
		],
		program_id,
	)?;
	let mut raw = proposal.try_borrow_mut()?;
	raw[3] = raw[3]
		.checked_add(1)
		.ok_or(ProgramError::ArithmeticOverflow)?;
	raw[116..148].copy_from_slice(voter.address().as_ref());
	Ok(())
}

fn execute_proposal(
	program_id: &Address,
	accounts: &mut [AccountView],
	data: &[u8],
) -> ProgramResult {
	let [executor, treasury, executor_member, proposal, recipient] = accounts else {
		return Err(ProgramError::NotEnoughAccountKeys);
	};
	if !data.is_empty() {
		return Err(ProgramError::InvalidInstructionData);
	}
	if !executor.is_signer() {
		return Err(ProgramError::MissingRequiredSignature);
	}
	if !treasury.owned_by(program_id)
		|| !executor_member.owned_by(program_id)
		|| !proposal.owned_by(program_id)
	{
		return Err(ProgramError::InvalidAccountOwner);
	}
	let threshold = {
		let raw = treasury.try_borrow()?;
		if raw.len() != TREASURY_SPACE || raw[0] != DISC_TREASURY || raw[2] != 0 {
			return Err(ProgramError::InvalidAccountData);
		}
		raw[4]
	};
	let (p_bump, id, amount) = {
		let raw = proposal.try_borrow()?;
		if raw.len() != PROPOSAL_SPACE
			|| raw[0] != DISC_PROPOSAL
			|| &raw[4..36] != treasury.address().as_ref()
			|| raw[2] != 0
			|| &raw[68..100] != recipient.address().as_ref()
		{
			return Err(ProgramError::InvalidAccountData);
		}
		if raw[3] < threshold {
			return Err(ProgramError::MissingRequiredSignature);
		}
		(raw[1], read_u64(&raw[100..108]), read_u64(&raw[108..116]))
	};
	let id_bytes = id.to_le_bytes();
	verify_pda(
		proposal,
		&[
			SEED_PROPOSAL,
			treasury.address().as_ref(),
			&id_bytes,
			&[p_bump],
		],
		program_id,
	)?;
	let m_bump = {
		let mut raw = executor_member.try_borrow_mut()?;
		if raw.len() != MEMBER_SPACE || raw[0] != DISC_MEMBER {
			return Err(ProgramError::InvalidAccountData);
		}
		if &raw[4..36] != treasury.address().as_ref()
			|| &raw[36..68] != executor.address().as_ref()
			|| raw[3] == 0
			|| (raw[2] & 2) == 0
		{
			return Err(ProgramError::IncorrectAuthority);
		}
		let next_spent = read_u64(&raw[68..76])
			.checked_add(amount)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		if next_spent > read_u64(&raw[76..84]) {
			return Err(ProgramError::InvalidArgument);
		}
		raw[68..76].copy_from_slice(&next_spent.to_le_bytes());
		raw[1]
	};
	verify_pda(
		executor_member,
		&[
			SEED_MEMBER,
			treasury.address().as_ref(),
			executor.address().as_ref(),
			&[m_bump],
		],
		program_id,
	)?;
	{
		let mut raw = proposal.try_borrow_mut()?;
		raw[2] = 1;
	}
	let next_t = treasury
		.lamports()
		.checked_sub(amount)
		.ok_or(ProgramError::InsufficientFunds)?;
	let next_r = recipient
		.lamports()
		.checked_add(amount)
		.ok_or(ProgramError::ArithmeticOverflow)?;
	treasury.set_lamports(next_t);
	recipient.set_lamports(next_r);
	Ok(())
}
