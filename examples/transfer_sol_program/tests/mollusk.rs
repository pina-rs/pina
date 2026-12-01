//! Mollusk register-tracing and negative-path tests for `transfer_sol_program`.
//!
//! These tests exercise `DirectTransfer` through `mollusk-svm` (with
//! `register-tracing` enabled) so `pina profile trace --project
//! examples/transfer_sol_program --export-pcs <DIR>` can emit logical PC traces
//! for both the happy path and rejected paths.

#[allow(dead_code, unused_attributes)]
#[path = "../src/lib.rs"]
mod program;

use mollusk_svm::Mollusk;
use mollusk_svm::result::Check;
use pina::ProgramError;
use program::TransferError;
use program::TransferInstruction;
use solana_account::Account;
use solana_instruction::AccountMeta;
use solana_instruction::Instruction;
use solana_pubkey::Pubkey;

fn program_id() -> Pubkey {
	let bytes: [u8; 32] = program::ID
		.as_ref()
		.try_into()
		.unwrap_or_else(|_| panic!("address must be 32 bytes"));
	Pubkey::new_from_array(bytes)
}

fn try_create_mollusk() -> Option<Mollusk> {
	let so_name = "transfer_sol_program.so";
	let search_dirs: Vec<std::path::PathBuf> = [
		std::env::var("SBF_OUT_DIR").ok(),
		std::env::var("BPF_OUT_DIR").ok(),
		Some("tests/fixtures".to_owned()),
	]
	.into_iter()
	.flatten()
	.map(std::path::PathBuf::from)
	.collect();

	let found = search_dirs.iter().any(|dir| dir.join(so_name).is_file());

	if !found {
		return None;
	}

	Some(Mollusk::new(&program_id(), "transfer_sol_program"))
}

fn direct_transfer_ix_data(amount: u64) -> Vec<u8> {
	let mut data = Vec::with_capacity(9);
	data.push(TransferInstruction::DirectTransfer as u8);
	data.extend_from_slice(&amount.to_le_bytes());
	data
}

#[test]
fn mollusk_direct_transfer_succeeds_and_conserves_lamports() {
	let Some(mollusk) = try_create_mollusk() else {
		eprintln!("[SKIP] transfer_sol_program.so not found in SBF_OUT_DIR");
		return;
	};

	let pid = program_id();
	let sender = Pubkey::new_from_array([11u8; 32]);
	let recipient = Pubkey::new_from_array([22u8; 32]);
	let sender_initial = 5_000_000_u64;
	let recipient_initial = 1_000_000_u64;
	let amount = 1_250_000_u64;

	let instruction = Instruction::new_with_bytes(
		pid,
		&direct_transfer_ix_data(amount),
		vec![
			AccountMeta::new(sender, true),
			AccountMeta::new(recipient, false),
		],
	);

	let result = mollusk.process_and_validate_instruction(
		&instruction,
		&[
			(sender, Account::new(sender_initial, 0, &pid)),
			(
				recipient,
				Account::new(recipient_initial, 0, &Pubkey::default()),
			),
		],
		&[
			Check::success(),
			Check::account(&sender)
				.lamports(sender_initial - amount)
				.build(),
			Check::account(&recipient)
				.lamports(recipient_initial + amount)
				.build(),
		],
	);

	assert!(result.program_result.is_ok());
}

#[test]
fn mollusk_direct_transfer_rejects_insufficient_funds() {
	let Some(mollusk) = try_create_mollusk() else {
		eprintln!("[SKIP] transfer_sol_program.so not found in SBF_OUT_DIR");
		return;
	};

	let pid = program_id();
	let sender = Pubkey::new_from_array([11u8; 32]);
	let recipient = Pubkey::new_from_array([22u8; 32]);
	let sender_initial = 500_000_u64;
	let recipient_initial = 1_000_000_u64;
	let amount = 500_001_u64;

	let instruction = Instruction::new_with_bytes(
		pid,
		&direct_transfer_ix_data(amount),
		vec![
			AccountMeta::new(sender, true),
			AccountMeta::new(recipient, false),
		],
	);

	let result = mollusk.process_and_validate_instruction(
		&instruction,
		&[
			(sender, Account::new(sender_initial, 0, &pid)),
			(
				recipient,
				Account::new(recipient_initial, 0, &Pubkey::default()),
			),
		],
		&[
			Check::err(ProgramError::Custom(
				TransferError::InsufficientFunds as u32,
			)),
			Check::account(&sender).lamports(sender_initial).build(),
			Check::account(&recipient)
				.lamports(recipient_initial)
				.build(),
		],
	);

	assert!(result.program_result.is_err());
}

#[test]
fn mollusk_direct_transfer_rejects_missing_signer_and_wrong_owner() {
	let Some(mollusk) = try_create_mollusk() else {
		eprintln!("[SKIP] transfer_sol_program.so not found in SBF_OUT_DIR");
		return;
	};

	let pid = program_id();
	let sender = Pubkey::new_from_array([11u8; 32]);
	let recipient = Pubkey::new_from_array([22u8; 32]);

	// Missing signer on sender.
	let unsigned_ix = Instruction::new_with_bytes(
		pid,
		&direct_transfer_ix_data(100),
		vec![
			AccountMeta::new(sender, false),
			AccountMeta::new(recipient, false),
		],
	);
	let unsigned_result = mollusk.process_and_validate_instruction(
		&unsigned_ix,
		&[
			(sender, Account::new(5_000_000, 0, &pid)),
			(recipient, Account::new(1_000_000, 0, &Pubkey::default())),
		],
		&[Check::err(ProgramError::MissingRequiredSignature)],
	);
	assert!(unsigned_result.program_result.is_err());

	// Sender not owned by transfer_sol_program.
	let signed_ix = Instruction::new_with_bytes(
		pid,
		&direct_transfer_ix_data(100),
		vec![
			AccountMeta::new(sender, true),
			AccountMeta::new(recipient, false),
		],
	);
	let wrong_owner_result = mollusk.process_and_validate_instruction(
		&signed_ix,
		&[
			(sender, Account::new(5_000_000, 0, &Pubkey::default())),
			(recipient, Account::new(1_000_000, 0, &Pubkey::default())),
		],
		&[Check::err(ProgramError::InvalidAccountOwner)],
	);
	assert!(wrong_owner_result.program_result.is_err());
}
