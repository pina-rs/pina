//! Hand-written Pinocchio 0.12.0 medium benchmark: 4-instruction SOL vault.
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

const VAULT_SPACE: usize = 50;
const SEED_VAULT: &[u8] = b"vault";
const ACCOUNT_DISCRIMINATOR: u8 = 1;
const SYSTEM_PROGRAM: Address = Address::new_from_array([0u8; 32]);

fn process_instruction(
	program_id: &Address,
	accounts: &mut [AccountView],
	data: &[u8],
) -> ProgramResult {
	let (&discriminator, rest) = data
		.split_first()
		.ok_or(ProgramError::InvalidInstructionData)?;
	match discriminator {
		0 => initialize(program_id, accounts, rest),
		1 => deposit(program_id, accounts, rest),
		2 => withdraw(program_id, accounts, rest),
		3 => close(program_id, accounts, rest),
		_ => Err(ProgramError::InvalidInstructionData),
	}
}

fn initialize(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
	let [authority, vault, system_program] = accounts else {
		return Err(ProgramError::NotEnoughAccountKeys);
	};
	if data.len() != 1 {
		return Err(ProgramError::InvalidInstructionData);
	}
	let bump = data[0];
	if !authority.is_signer() {
		return Err(ProgramError::MissingRequiredSignature);
	}
	if !vault.is_data_empty() {
		return Err(ProgramError::AccountAlreadyInitialized);
	}
	if system_program.address() != &SYSTEM_PROGRAM {
		return Err(ProgramError::InvalidArgument);
	}

	let bump_seed = [bump];
	let seeds = [
		Seed::from(SEED_VAULT),
		Seed::from(authority.address().as_ref()),
		Seed::from(&bump_seed[..]),
	];
	CreateAccount {
		from: authority,
		to: vault,
		lamports: pinocchio::sysvars::rent::Rent::get()?.try_minimum_balance(VAULT_SPACE)?,
		space: VAULT_SPACE as u64,
		owner: program_id,
	}
	.invoke_signed(&[Signer::from(&seeds)])?;

	let mut raw = vault.try_borrow_mut()?;
	raw[0] = ACCOUNT_DISCRIMINATOR;
	raw[1] = bump;
	raw[2..34].copy_from_slice(authority.address().as_ref());
	raw[34..42].copy_from_slice(&0u64.to_le_bytes());
	raw[42..50].copy_from_slice(&0u64.to_le_bytes());
	Ok(())
}

fn load_and_verify_vault(
	program_id: &Address,
	authority: &AccountView,
	vault: &AccountView,
) -> Result<(u64, u64), ProgramError> {
	if !authority.is_signer() {
		return Err(ProgramError::MissingRequiredSignature);
	}
	if !vault.owned_by(program_id) {
		return Err(ProgramError::InvalidAccountOwner);
	}
	let (bump, balance, deposits) = {
		let raw = vault.try_borrow()?;
		if raw.len() != VAULT_SPACE || raw[0] != ACCOUNT_DISCRIMINATOR {
			return Err(ProgramError::InvalidAccountData);
		}
		if &raw[2..34] != authority.address().as_ref() {
			return Err(ProgramError::IncorrectAuthority);
		}
		let bump = raw[1];
		let balance = u64::from_le_bytes(raw[34..42].try_into().unwrap());
		let deposits = u64::from_le_bytes(raw[42..50].try_into().unwrap());
		(bump, balance, deposits)
	};
	let derived = Address::create_program_address(
		&[SEED_VAULT, authority.address().as_ref(), &[bump]],
		program_id,
	)
	.map_err(|_| ProgramError::InvalidSeeds)?;
	if vault.address() != &derived {
		return Err(ProgramError::InvalidSeeds);
	}
	Ok((balance, deposits))
}

fn deposit(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
	let [authority, vault, system_program] = accounts else {
		return Err(ProgramError::NotEnoughAccountKeys);
	};
	if data.len() != 8 {
		return Err(ProgramError::InvalidInstructionData);
	}
	let amount = u64::from_le_bytes(data.try_into().unwrap());
	if amount == 0 {
		return Err(ProgramError::InvalidArgument);
	}
	if system_program.address() != &SYSTEM_PROGRAM {
		return Err(ProgramError::InvalidArgument);
	}

	let (balance, deposits) = load_and_verify_vault(program_id, authority, vault)?;
	let next_balance = balance
		.checked_add(amount)
		.ok_or(ProgramError::ArithmeticOverflow)?;
	let next_deposits = deposits
		.checked_add(1)
		.ok_or(ProgramError::ArithmeticOverflow)?;

	{
		let mut raw = vault.try_borrow_mut()?;
		raw[34..42].copy_from_slice(&next_balance.to_le_bytes());
		raw[42..50].copy_from_slice(&next_deposits.to_le_bytes());
	}

	Transfer {
		from: authority,
		to: vault,
		lamports: amount,
	}
	.invoke()
}

fn withdraw(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
	let [authority, vault] = accounts else {
		return Err(ProgramError::NotEnoughAccountKeys);
	};
	if data.len() != 8 {
		return Err(ProgramError::InvalidInstructionData);
	}
	let amount = u64::from_le_bytes(data.try_into().unwrap());
	if amount == 0 {
		return Err(ProgramError::InvalidArgument);
	}

	let (balance, _) = load_and_verify_vault(program_id, authority, vault)?;
	let next_balance = balance
		.checked_sub(amount)
		.ok_or(ProgramError::InsufficientFunds)?;

	{
		let mut raw = vault.try_borrow_mut()?;
		raw[34..42].copy_from_slice(&next_balance.to_le_bytes());
	}

	let vault_lamports = vault
		.lamports()
		.checked_sub(amount)
		.ok_or(ProgramError::InsufficientFunds)?;
	let auth_lamports = authority
		.lamports()
		.checked_add(amount)
		.ok_or(ProgramError::ArithmeticOverflow)?;
	vault.set_lamports(vault_lamports);
	authority.set_lamports(auth_lamports);
	Ok(())
}

fn close(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
	let [authority, vault] = accounts else {
		return Err(ProgramError::NotEnoughAccountKeys);
	};
	if !data.is_empty() {
		return Err(ProgramError::InvalidInstructionData);
	}

	let (balance, _) = load_and_verify_vault(program_id, authority, vault)?;
	if balance != 0 {
		return Err(ProgramError::InvalidAccountData);
	}

	{
		let mut raw = vault.try_borrow_mut()?;
		raw.fill(0);
	}
	let dest = authority
		.lamports()
		.checked_add(vault.lamports())
		.ok_or(ProgramError::ArithmeticOverflow)?;
	authority.set_lamports(dest);
	vault.set_lamports(0);
	vault.close()
}
