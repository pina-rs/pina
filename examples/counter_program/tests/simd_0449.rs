//! End-to-end Mollusk SBPF v3 tests for the default SIMD-0449 direct account
//! pointer entrypoints (`dispatch_entrypoint!`, `nostd_entrypoint!`, and
//! `nostd_entrypoint_alloc!`) and their legacy record-walking fallbacks
//! (`dispatch_entrypoint_legacy!`, `nostd_entrypoint_legacy!`, and
//! `nostd_entrypoint_alloc_legacy!`).
//!
//! `test:program-e2e` synthesizes standalone copies of `counter_program` (one
//! per entrypoint macro) plus a three-mutable-account aliasing fixture
//! (`simd0449_aliasing_direct`), compiles them to SBPF v3, verifies their ELF
//! version, and runs these tests with `SBF_OUT_DIR` set.

// The program is a cdylib only (see Cargo.toml), so its real types come
// in through a source include rather than an rlib dependency.
#[path = "../src/lib.rs"]
mod program;

use mollusk_svm::Mollusk;
use mollusk_svm::program::keyed_account_for_system_program;
use mollusk_svm::result::Check;
use pina::PinaProgramError;
use pina::ProgramError;
use program::CounterInstruction;
use program::CounterState;
use solana_account::Account;
use solana_instruction::AccountMeta;
use solana_instruction::Instruction;
use solana_pubkey::Pubkey;

fn program_id() -> Pubkey {
	let id = program::ID;
	let bytes: &[u8] = id.as_ref();
	let array: [u8; 32] = bytes
		.try_into()
		.unwrap_or_else(|_| panic!("address must be 32 bytes"));
	Pubkey::new_from_array(array)
}

fn create_mollusk(so_stem: &str) -> Mollusk {
	let so_name = format!("{so_stem}.so");
	let search_dirs: Vec<std::path::PathBuf> = [
		std::env::var("SBF_OUT_DIR").ok(),
		std::env::var("BPF_OUT_DIR").ok(),
		Some("tests/fixtures".to_owned()),
	]
	.into_iter()
	.flatten()
	.map(std::path::PathBuf::from)
	.collect();

	assert!(
		search_dirs.iter().any(|dir| dir.join(&so_name).is_file()),
		"{so_name} SBF binary not found; run `devenv shell -- test:program-e2e` to build and \
		 execute SIMD-0449 SBF tests"
	);

	Mollusk::new(&program_id(), so_stem)
}

fn derive_counter_pda(authority: &Pubkey) -> (Pubkey, u8) {
	Pubkey::find_program_address(&[b"counter", authority.as_ref()], &program_id())
}

fn verify_counter_variant(so_stem: &str, label: &str) {
	let mollusk = create_mollusk(so_stem);
	let pid = program_id();
	let authority = Pubkey::new_from_array([7; 32]);
	let extra = Pubkey::new_from_array([9; 32]);
	let (counter_pda, bump) = derive_counter_pda(&authority);
	let system_id = solana_sdk_ids::system_program::id();

	let authority_account = Account::new(1_000_000_000, 0, &system_id);

	// 1. Initialize succeeds, creates the PDA via CPI, and writes initial state.
	let init_ix = Instruction::new_with_bytes(
		pid,
		&[CounterInstruction::Initialize as u8, bump],
		vec![
			AccountMeta::new(authority, true),
			AccountMeta::new(counter_pda, false),
			AccountMeta::new_readonly(system_id, false),
		],
	);
	let init_result = mollusk.process_and_validate_instruction(
		&init_ix,
		&[
			(authority, authority_account.clone()),
			(counter_pda, Account::default()),
			keyed_account_for_system_program(),
		],
		&[Check::success()],
	);

	let created_counter = init_result
		.get_account(&counter_pda)
		.unwrap_or_else(|| panic!("{label}: counter account missing after Initialize"))
		.clone();
	assert_eq!(created_counter.owner, pid);
	let state = CounterState::try_from_bytes(&created_counter.data).unwrap_or_else(|error| {
		panic!("{label}: invalid counter state after Initialize: {error:?}")
	});
	assert_eq!(state.bump, bump);
	assert_eq!(state.count.get(), 0);

	// 2. Increment succeeds and updates count from 0 to 1.
	let inc_ix = Instruction::new_with_bytes(
		pid,
		&[CounterInstruction::Increment as u8],
		vec![
			AccountMeta::new_readonly(authority, true),
			AccountMeta::new(counter_pda, false),
		],
	);
	let inc_result = mollusk.process_and_validate_instruction(
		&inc_ix,
		&[
			(authority, authority_account.clone()),
			(counter_pda, created_counter.clone()),
		],
		&[Check::success()],
	);

	let updated_counter = inc_result
		.get_account(&counter_pda)
		.unwrap_or_else(|| panic!("{label}: counter account missing after Increment"));
	let updated_state =
		CounterState::try_from_bytes(&updated_counter.data).unwrap_or_else(|error| {
			panic!("{label}: invalid counter state after Increment: {error:?}")
		});
	assert_eq!(updated_state.count.get(), 1);

	eprintln!(
		"[SIMD-0449] {label}: Initialize={} CU, Increment={} CU",
		init_result.compute_units_consumed, inc_result.compute_units_consumed
	);

	// 3. Account-count error precedence matches across dispatch and nostd variants.
	let init_too_few = Instruction::new_with_bytes(
		pid,
		&[CounterInstruction::Initialize as u8, bump],
		vec![
			AccountMeta::new(authority, true),
			AccountMeta::new(counter_pda, false),
		],
	);
	mollusk.process_and_validate_instruction(
		&init_too_few,
		&[
			(authority, authority_account.clone()),
			(counter_pda, Account::default()),
		],
		&[Check::err(ProgramError::NotEnoughAccountKeys)],
	);

	let init_too_many = Instruction::new_with_bytes(
		pid,
		&[CounterInstruction::Initialize as u8, bump],
		vec![
			AccountMeta::new(authority, true),
			AccountMeta::new(counter_pda, false),
			AccountMeta::new_readonly(system_id, false),
			AccountMeta::new_readonly(extra, false),
		],
	);
	mollusk.process_and_validate_instruction(
		&init_too_many,
		&[
			(authority, authority_account.clone()),
			(counter_pda, Account::default()),
			keyed_account_for_system_program(),
			(extra, Account::default()),
		],
		&[Check::err(PinaProgramError::TooManyAccountKeys.into())],
	);

	let inc_too_few = Instruction::new_with_bytes(
		pid,
		&[CounterInstruction::Increment as u8],
		vec![AccountMeta::new_readonly(authority, true)],
	);
	mollusk.process_and_validate_instruction(
		&inc_too_few,
		&[(authority, authority_account.clone())],
		&[Check::err(ProgramError::NotEnoughAccountKeys)],
	);

	let inc_too_many = Instruction::new_with_bytes(
		pid,
		&[CounterInstruction::Increment as u8],
		vec![
			AccountMeta::new_readonly(authority, true),
			AccountMeta::new(counter_pda, false),
			AccountMeta::new_readonly(extra, false),
		],
	);
	mollusk.process_and_validate_instruction(
		&inc_too_many,
		&[
			(authority, authority_account.clone()),
			(counter_pda, created_counter.clone()),
			(extra, Account::default()),
		],
		&[Check::err(PinaProgramError::TooManyAccountKeys.into())],
	);

	// 4. Read-only counter fails writability validation.
	let inc_readonly_counter = Instruction::new_with_bytes(
		pid,
		&[CounterInstruction::Increment as u8],
		vec![
			AccountMeta::new_readonly(authority, true),
			AccountMeta::new_readonly(counter_pda, false),
		],
	);
	mollusk.process_and_validate_instruction(
		&inc_readonly_counter,
		&[
			(authority, authority_account.clone()),
			(counter_pda, created_counter.clone()),
		],
		&[Check::err(ProgramError::InvalidAccountData)],
	);

	// 5. Missing authority signature fails signer check.
	let inc_unsigned = Instruction::new_with_bytes(
		pid,
		&[CounterInstruction::Increment as u8],
		vec![
			AccountMeta::new_readonly(authority, false),
			AccountMeta::new(counter_pda, false),
		],
	);
	mollusk.process_and_validate_instruction(
		&inc_unsigned,
		&[
			(authority, authority_account.clone()),
			(counter_pda, created_counter),
		],
		&[Check::err(ProgramError::MissingRequiredSignature)],
	);

	// 6. Unknown discriminator fails before account parsing.
	let bad_disc = Instruction::new_with_bytes(pid, &[99], vec![]);
	mollusk.process_and_validate_instruction(
		&bad_disc,
		&[],
		&[Check::err(ProgramError::InvalidInstructionData)],
	);
}

#[test]
#[ignore = "requires compiled SIMD-0449 SBF artifacts; run via test:program-e2e"]
fn counter_simd_0449_entrypoints_initialize_increment_and_validate_errors() {
	for (so_stem, label) in [
		("counter_dispatch_direct", "dispatch_entrypoint!"),
		("counter_nostd_direct", "nostd_entrypoint!"),
		("counter_nostd_alloc_direct", "nostd_entrypoint_alloc!"),
		("counter_dispatch_legacy", "dispatch_entrypoint_legacy!"),
		("counter_nostd_legacy", "nostd_entrypoint_legacy!"),
		(
			"counter_nostd_alloc_legacy",
			"nostd_entrypoint_alloc_legacy!",
		),
	] {
		verify_counter_variant(so_stem, label);
	}
}

#[test]
#[ignore = "requires compiled SIMD-0449 SBF artifacts; run via test:program-e2e"]
fn simd_0449_aliasing_program_enforces_pointer_monotonicity_and_duplicates() {
	let mollusk = create_mollusk("simd0449_aliasing_direct");
	let pid = program_id();
	let system_id = solana_sdk_ids::system_program::id();

	let authority = Pubkey::new_from_array([1; 32]);
	let acct_a = Pubkey::new_from_array([2; 32]);
	let acct_b = Pubkey::new_from_array([3; 32]);
	let acct_c = Pubkey::new_from_array([4; 32]);
	let extra = Pubkey::new_from_array([5; 32]);

	let base_accounts = vec![
		(authority, Account::new(1_000_000, 0, &system_id)),
		(acct_a, Account::new(1_000_000, 0, &pid)),
		(acct_b, Account::new(1_000_000, 0, &pid)),
		(acct_c, Account::new(1_000_000, 0, &pid)),
	];

	// 1. Distinct writable accounts pass the K=3 ascending-pointer fast path.
	let valid_ix = Instruction::new_with_bytes(
		pid,
		&[0],
		vec![
			AccountMeta::new_readonly(authority, false),
			AccountMeta::new(acct_a, false),
			AccountMeta::new(acct_b, false),
			AccountMeta::new(acct_c, false),
		],
	);
	let ok_result =
		mollusk.process_and_validate_instruction(&valid_ix, &base_accounts, &[Check::success()]);
	eprintln!(
		"[SIMD-0449] simd0449_aliasing_direct (1 ro + 3 mut): {} CU",
		ok_result.compute_units_consumed
	);

	// 2. Every duplicate mutable pair is rejected with DuplicateMutableAccount.
	for duplicate_metas in [
		vec![
			AccountMeta::new_readonly(authority, false),
			AccountMeta::new(acct_a, false),
			AccountMeta::new(acct_a, false),
			AccountMeta::new(acct_c, false),
		],
		vec![
			AccountMeta::new_readonly(authority, false),
			AccountMeta::new(acct_a, false),
			AccountMeta::new(acct_b, false),
			AccountMeta::new(acct_a, false),
		],
		vec![
			AccountMeta::new_readonly(authority, false),
			AccountMeta::new(acct_a, false),
			AccountMeta::new(acct_b, false),
			AccountMeta::new(acct_b, false),
		],
	] {
		let dup_ix = Instruction::new_with_bytes(pid, &[0], duplicate_metas);
		mollusk.process_and_validate_instruction(
			&dup_ix,
			&base_accounts,
			&[Check::err(PinaProgramError::DuplicateMutableAccount.into())],
		);
	}

	// 3. Read-only duplicate reports InvalidAccountData (writability before duplicate).
	let readonly_dup_ix = Instruction::new_with_bytes(
		pid,
		&[0],
		vec![
			AccountMeta::new_readonly(authority, false),
			AccountMeta::new_readonly(acct_a, false),
			AccountMeta::new_readonly(acct_a, false),
			AccountMeta::new(acct_c, false),
		],
	);
	mollusk.process_and_validate_instruction(
		&readonly_dup_ix,
		&base_accounts,
		&[Check::err(ProgramError::InvalidAccountData)],
	);

	// 4. Exact count precedence still fires before per-account checks.
	let too_few_ix = Instruction::new_with_bytes(
		pid,
		&[0],
		vec![
			AccountMeta::new_readonly(authority, false),
			AccountMeta::new(acct_a, false),
			AccountMeta::new(acct_b, false),
		],
	);
	mollusk.process_and_validate_instruction(
		&too_few_ix,
		&base_accounts[..3],
		&[Check::err(ProgramError::NotEnoughAccountKeys)],
	);

	let too_many_ix = Instruction::new_with_bytes(
		pid,
		&[0],
		vec![
			AccountMeta::new_readonly(authority, false),
			AccountMeta::new(acct_a, false),
			AccountMeta::new(acct_b, false),
			AccountMeta::new(acct_c, false),
			AccountMeta::new_readonly(extra, false),
		],
	);
	let mut five_accounts = base_accounts;
	five_accounts.push((extra, Account::default()));
	mollusk.process_and_validate_instruction(
		&too_many_ix,
		&five_accounts,
		&[Check::err(PinaProgramError::TooManyAccountKeys.into())],
	);
}
