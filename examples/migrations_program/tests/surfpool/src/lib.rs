#![cfg(test)]

// The program is a cdylib only (see ../../Cargo.toml), so its real types
// come in through a source include rather than an rlib dependency.
#[path = "../../../src/lib.rs"]
mod program;
use pina_test::AccountMeta;
use pina_test::HistoricalAccount;
use pina_test::Keypair;
use pina_test::ProgramTest;
use pina_test::Pubkey;
use pina_test::Signer;
use program::ID;

const STATE_DISCRIMINATOR: u8 = 1;
const UPDATE_DISCRIMINATOR: u8 = 0;
const RELAY_DISCRIMINATOR: u8 = 1;
const CURRENT_STATE_SIZE: usize = 44;
const MIGRATE_DISCRIMINATOR: u8 = 0xff;

/// The well-known system program that the reserved instruction's rent
/// transfers invoke.
fn system_program() -> Pubkey {
	Pubkey::new_from_array([0; 32])
}

fn historical_update_data(value: u64) -> Vec<u8> {
	let mut data = vec![UPDATE_DISCRIMINATOR, 0];
	data.extend_from_slice(&value.to_le_bytes());
	data
}

fn relay_data(value: u64) -> Vec<u8> {
	let mut data = vec![RELAY_DISCRIMINATOR];
	data.extend_from_slice(&value.to_le_bytes());
	data
}

fn historical_state_data(authority: &Pubkey, value: u64) -> Vec<u8> {
	let mut data = vec![STATE_DISCRIMINATOR, 0];
	data.extend_from_slice(authority.as_ref());
	data.extend_from_slice(&value.to_le_bytes());
	data
}

/// A released v0 client can still send its shorter payload and one-account
/// process after v1 adds payload data and optional account slots.
#[test]
#[ignore = "run with pina test"]
fn historical_update_confirms_without_appended_optional_accounts() {
	pina_test::run(async {
		let program_id = Pubkey::new_from_array(ID.to_bytes());
		let mut program = ProgramTest::start(program_id)
			.await
			.expect("start isolated program test");
		let authority = program.payer();

		program
			.send(
				&historical_update_data(42),
				vec![AccountMeta::new_readonly(authority, true)],
			)
			.expect("execute historical Update");

		program.stop().expect("stop isolated program test");
	});
}

/// The reserved framework instruction migrates a stale account on its own:
/// no business instruction runs, and the payer authorizes exactly the
/// migration cost.
#[test]
#[ignore = "run with pina test"]
fn reserved_migrate_instruction_advances_a_stale_account() {
	pina_test::run(async {
		let program_id = Pubkey::new_from_array(ID.to_bytes());
		let mut program = ProgramTest::start(program_id)
			.await
			.expect("start isolated program test");
		let authority = program.payer();
		let state = Pubkey::new_from_array([0x22; 32]);
		program
			.install_historical_account(&HistoricalAccount::new(
				0,
				state,
				program_id,
				historical_state_data(&authority, 7),
			))
			.expect("install historical state");

		let stale = program.account(&state).expect("read stale state");
		assert_eq!(stale.data.len(), 42);

		program
			.send(
				&[MIGRATE_DISCRIMINATOR],
				vec![
					AccountMeta::new(authority, true),
					AccountMeta::new_readonly(system_program(), false),
					AccountMeta::new(state, false),
				],
			)
			.expect("execute reserved Migrate");

		let migrated = program.account(&state).expect("read migrated state");
		assert_eq!(migrated.data.len(), CURRENT_STATE_SIZE);
		assert_eq!(migrated.data[1], 2);

		program.stop().expect("stop isolated program test");
	});
}

/// A v0 `ManualState` walks its full two-step ladder (3 → 4 → 6 bytes: u8 →
/// u16 → the compact `String<5>`) through the reserved instruction and lands
/// on the current compact representation. The three grown bytes cost
/// 3 × 6,960 = 20,880 lamports of rent; before the lamport budget covered the
/// whole ladder, the first step mutated the account and the second step's
/// cumulative budget check (20,880 > 20,000) then failed post-effect, so the
/// program panicked and the transaction rolled back — stranding the account
/// behind permanent `ProgramFailedToComplete` failures (sweep finding N1).
#[test]
#[ignore = "run with pina test"]
fn reserved_migrate_walks_a_manual_state_ladder_to_completion() {
	pina_test::run(async {
		let program_id = Pubkey::new_from_array(ID.to_bytes());
		let mut program = ProgramTest::start(program_id)
			.await
			.expect("start isolated program test");
		let authority = program.payer();
		let manual_state = Pubkey::new_from_array([0x28; 32]);

		// v0 `ManualState`: discriminator 02, migration version 0, and
		// `amount: u8` = 255 — the value whose current code is "255", which is
		// what makes the ladder grow the full three bytes.
		program
			.install_historical_account(&HistoricalAccount::new(
				0,
				manual_state,
				program_id,
				vec![2, 0, 255],
			))
			.expect("install v0 manual state");
		let stale = program
			.account(&manual_state)
			.expect("read stale manual state");
		assert_eq!(stale.data.len(), 3);

		// Ladder slots run `[payer, systemProgram, state, manualState,
		// compactState, state]`; the placeholders skip the `State` and
		// `CompactState` slots and the trailing slot is simply absent.
		program
			.send(
				&[MIGRATE_DISCRIMINATOR],
				vec![
					AccountMeta::new(authority, true),
					AccountMeta::new_readonly(system_program(), false),
					AccountMeta::new_readonly(program_id, false),
					AccountMeta::new(manual_state, false),
					AccountMeta::new_readonly(program_id, false),
				],
			)
			.expect("execute reserved Migrate across the full ManualState ladder");

		let migrated = program
			.account(&manual_state)
			.expect("read migrated manual state");
		// amount 255 became the compact code "255": the 6-byte current
		// representation `[02, 02, 03, '2', '5', '5']`.
		assert_eq!(
			migrated.data.len(),
			6,
			"the ladder reached the current size"
		);
		assert_eq!(&migrated.data[0..2], &[2, 2], "the version is current");
		assert_eq!(migrated.data[2], 3);
		assert_eq!(
			&migrated.data[3..6],
			b"255",
			"the code preserves the amount"
		);

		program.stop().expect("stop isolated program test");
	});
}

/// A client may send only the slots it needs and fill the rest with the
/// program address; a foreign account in a declared slot fails closed.
#[test]
#[ignore = "run with pina test"]
fn reserved_migrate_instruction_skips_placeholders_and_rejects_foreign_accounts() {
	pina_test::run(async {
		let program_id = Pubkey::new_from_array(ID.to_bytes());
		let mut program = ProgramTest::start(program_id)
			.await
			.expect("start isolated program test");
		let authority = program.payer();
		let state = Pubkey::new_from_array([0x24; 32]);
		program
			.install_historical_account(&HistoricalAccount::new(
				0,
				state,
				program_id,
				historical_state_data(&authority, 7),
			))
			.expect("install historical state");

		// The trailing slots hold the program-address placeholder and are skipped.
		program
			.send(
				&[MIGRATE_DISCRIMINATOR],
				vec![
					AccountMeta::new(authority, true),
					AccountMeta::new_readonly(system_program(), false),
					AccountMeta::new(state, false),
					AccountMeta::new_readonly(program_id, false),
					AccountMeta::new_readonly(program_id, false),
				],
			)
			.expect("execute reserved Migrate with placeholders");
		assert_eq!(
			program
				.account(&state)
				.expect("read migrated state")
				.data
				.len(),
			CURRENT_STATE_SIZE
		);

		// A funded account is owned by the system program, not by this program.
		let foreign = Pubkey::new_from_array([0x25; 32]);
		program
			.fund(&foreign, 1_000_000)
			.expect("fund foreign account");
		let rejection = program.send(
			&[MIGRATE_DISCRIMINATOR],
			vec![
				AccountMeta::new(authority, true),
				AccountMeta::new_readonly(system_program(), false),
				AccountMeta::new(foreign, false),
			],
		);
		assert!(rejection.is_err(), "a foreign account was migrated");

		program.stop().expect("stop isolated program test");
	});
}

/// The reserved instruction is self-describing: callers pass any mix and count
/// of stale accounts in arbitrary order (including repeated instances of the
/// same account type) without fixed positional slots, and an unknown
/// discriminator fails closed before any mutation commits.
#[test]
#[ignore = "run with pina test"]
fn reserved_migrate_batches_arbitrary_order_and_rejects_unknown_discriminators() {
	pina_test::run(async {
		let program_id = Pubkey::new_from_array(ID.to_bytes());
		let mut program = ProgramTest::start(program_id)
			.await
			.expect("start isolated program test");
		let authority = program.payer();
		let state_a = Pubkey::new_from_array([0x29; 32]);
		let state_b = Pubkey::new_from_array([0x2a; 32]);
		let manual_state = Pubkey::new_from_array([0x2b; 32]);
		let compact_state = Pubkey::new_from_array([0x2c; 32]);

		// Install two `State` accounts (prefunded so growing both fits well
		// inside the single-tx budget), a v0 `ManualState`, and a v0
		// `CompactState`, then pass them in reverse/mixed order.
		for (address, value) in [(state_a, 11_u64), (state_b, 22_u64)] {
			program
				.install_historical_account(&HistoricalAccount::new(
					0,
					address,
					program_id,
					historical_state_data(&authority, value),
				))
				.expect("install historical state");
			program
				.fund(&address, 20_000)
				.expect("prefund historical state");
		}
		program
			.install_historical_account(&HistoricalAccount::new(
				0,
				manual_state,
				program_id,
				vec![2, 0, 42],
			))
			.expect("install v0 manual state");
		program
			.fund(&manual_state, 20_000)
			.expect("prefund historical manual state");
		program
			.install_historical_account(&HistoricalAccount::new(
				0,
				compact_state,
				program_id,
				vec![3, 0, 4, b'L', b'o', b'g', b'z'],
			))
			.expect("install v0 compact state");

		program
			.send(
				&[MIGRATE_DISCRIMINATOR],
				vec![
					AccountMeta::new(authority, true),
					AccountMeta::new_readonly(system_program(), false),
					AccountMeta::new(compact_state, false),
					AccountMeta::new(state_b, false),
					AccountMeta::new(manual_state, false),
					AccountMeta::new(state_a, false),
				],
			)
			.expect("execute self-describing multi-instance Migrate");

		for (address, expected_value) in [(state_a, 11_u64), (state_b, 22_u64)] {
			let migrated = program.account(&address).expect("read migrated state");
			assert_eq!(migrated.data.len(), CURRENT_STATE_SIZE);
			assert_eq!(migrated.data[1], 2);
			assert_eq!(&migrated.data[34..42], &expected_value.to_le_bytes());
		}
		let manual = program
			.account(&manual_state)
			.expect("read migrated manual state");
		assert_eq!(&manual.data, &[2, 2, 2, b'4', b'2']);
		let compact = program
			.account(&compact_state)
			.expect("read migrated compact state");
		assert_eq!(compact.data.len(), 9);
		assert_eq!(&compact.data[0..2], &[3, 1]);

		// A program-owned account with an unknown discriminator is rejected.
		let unknown = Pubkey::new_from_array([0x2d; 32]);
		program
			.install_historical_account(&HistoricalAccount::new(
				0,
				unknown,
				program_id,
				vec![99, 0, 1, 2],
			))
			.expect("install unknown-discriminator account");
		let rejection = program.send(
			&[MIGRATE_DISCRIMINATOR],
			vec![
				AccountMeta::new(authority, true),
				AccountMeta::new_readonly(system_program(), false),
				AccountMeta::new(unknown, false),
			],
		);
		assert!(
			rejection.is_err(),
			"unknown discriminator account must be rejected"
		);

		program.stop().expect("stop isolated program test");
	});
}

/// The reserved instruction accepts an optional trailing `max_steps: u8` byte
/// so multi-step ladders can advance across multiple transactions, while a
/// zero step cap is rejected with `InvalidInstructionData`.
#[test]
#[ignore = "run with pina test"]
fn reserved_migrate_advances_ladders_in_chunks_with_max_steps() {
	pina_test::run(async {
		let program_id = Pubkey::new_from_array(ID.to_bytes());
		let mut program = ProgramTest::start(program_id)
			.await
			.expect("start isolated program test");
		let authority = program.payer();
		let state = Pubkey::new_from_array([0x2e; 32]);
		let manual_state = Pubkey::new_from_array([0x2f; 32]);

		program
			.install_historical_account(&HistoricalAccount::new(
				0,
				state,
				program_id,
				historical_state_data(&authority, 99),
			))
			.expect("install v0 state");
		program
			.install_historical_account(&HistoricalAccount::new(
				0,
				manual_state,
				program_id,
				vec![2, 0, 255],
			))
			.expect("install v0 manual state");

		// A zero step cap must fail closed without mutating any account.
		let zero_err = program
			.send(
				&[MIGRATE_DISCRIMINATOR, 0],
				vec![
					AccountMeta::new(authority, true),
					AccountMeta::new_readonly(system_program(), false),
					AccountMeta::new(state, false),
				],
			)
			.expect_err("max_steps = 0 must be rejected");
		assert_eq!(zero_err.operation(), "execute program instruction");
		assert_eq!(
			program.account(&state).expect("read untouched state").data[1],
			0
		);

		// Chunk 1 (`max_steps = 1`): both accounts advance v0 -> v1 and stop.
		program
			.send(
				&[MIGRATE_DISCRIMINATOR, 1],
				vec![
					AccountMeta::new(authority, true),
					AccountMeta::new_readonly(system_program(), false),
					AccountMeta::new(state, false),
					AccountMeta::new(manual_state, false),
				],
			)
			.expect("execute first max_steps = 1 chunk");

		let state_v1 = program.account(&state).expect("read v1 state");
		assert_eq!(state_v1.data.len(), 43);
		assert_eq!(state_v1.data[1], 1);
		let manual_v1 = program
			.account(&manual_state)
			.expect("read v1 manual state");
		assert_eq!(&manual_v1.data, &[2, 1, 255, 0]);

		// Chunk 2 (`max_steps = 1`): both accounts advance v1 -> v2 (current).
		program
			.send(
				&[MIGRATE_DISCRIMINATOR, 1],
				vec![
					AccountMeta::new(authority, true),
					AccountMeta::new_readonly(system_program(), false),
					AccountMeta::new(state, false),
					AccountMeta::new(manual_state, false),
				],
			)
			.expect("execute second max_steps = 1 chunk");

		let state_v2 = program.account(&state).expect("read v2 state");
		assert_eq!(state_v2.data.len(), CURRENT_STATE_SIZE);
		assert_eq!(state_v2.data[1], 2);
		assert_eq!(&state_v2.data[34..42], &99_u64.to_le_bytes());
		let manual_v2 = program
			.account(&manual_state)
			.expect("read v2 manual state");
		assert_eq!(&manual_v2.data, &[2, 2, 3, b'2', b'5', b'5']);

		program.stop().expect("stop isolated program test");
	});
}

/// The reserved instruction charges one shared lamport budget: a cap that
/// funds one growing account must not fund two in the same invocation.
#[test]
#[ignore = "run with pina test"]
fn reserved_migrate_instruction_shares_one_lamport_budget_across_slots() {
	pina_test::run(async {
		let program_id = Pubkey::new_from_array(ID.to_bytes());
		let mut program = ProgramTest::start(program_id)
			.await
			.expect("start isolated program test");
		let authority = program.payer();
		let state_a = Pubkey::new_from_array([0x26; 32]);
		let state_b = Pubkey::new_from_array([0x27; 32]);
		for state in [&state_a, &state_b] {
			program
				.install_historical_account(&HistoricalAccount::new(
					0,
					*state,
					program_id,
					historical_state_data(&authority, 7),
				))
				.expect("install historical state");
		}

		// Each v0 state is rent-exempt at 42 bytes and collapses `v0 -> v1 -> v2`
		// into a single two-byte growth (10,160 lamports at the mainnet rent
		// Surfpool applies), so two accounts need 20,320 lamports — above the
		// 18,000-lamport cap (which exceeds `ManualState`'s three-byte ladder at
		// 15,240 lamports). Because the second account's collapsed `v0 -> v2`
		// transition exceeds the remaining budget in preflight before any effect
		// lands on `state_b`, the executor fails closed with the typed
		// `MigrationLamportBudgetExceeded` error and the transaction rolls back
		// atomically.
		let rejection = program.send(
			&[MIGRATE_DISCRIMINATOR],
			vec![
				AccountMeta::new(authority, true),
				AccountMeta::new_readonly(system_program(), false),
				AccountMeta::new(state_a, false),
				AccountMeta::new_readonly(program_id, false),
				AccountMeta::new_readonly(program_id, false),
				AccountMeta::new(state_b, false),
			],
		);
		let error = rejection.expect_err("two growing migrations must exceed the shared budget");
		assert_eq!(
			error.transaction_error(),
			Some(pina_test::TransactionError::InstructionError(
				0,
				pina_test::InstructionError::Custom(
					pina::PinaProgramError::MigrationLamportBudgetExceeded as u32
				)
			)),
			"expected MigrationLamportBudgetExceeded, got: {}",
			error.message()
		);
		for state in [&state_a, &state_b] {
			assert_eq!(
				program
					.account(state)
					.expect("read rolled back state")
					.data
					.len(),
				42,
				"a failed sweep must leave every account stale"
			);
		}

		// The same cap funds one account alone, so the rejection above was the
		// shared budget, not an undersized per-account one.
		program
			.send(
				&[MIGRATE_DISCRIMINATOR],
				vec![
					AccountMeta::new(authority, true),
					AccountMeta::new_readonly(system_program(), false),
					AccountMeta::new_readonly(program_id, false),
					AccountMeta::new_readonly(program_id, false),
					AccountMeta::new_readonly(program_id, false),
					AccountMeta::new(state_b, false),
				],
			)
			.expect("execute reserved Migrate within the shared budget");
		assert_eq!(
			program
				.account(&state_b)
				.expect("read migrated state")
				.data
				.len(),
			CURRENT_STATE_SIZE
		);

		program.stop().expect("stop isolated program test");
	});
}

/// The current generated client owns the migration version and emits it
/// without asking the caller to understand the account's migration history.
#[test]
#[ignore = "run with pina test"]
fn generated_current_update_writes_the_current_version() {
	pina_test::run(async {
		let program_id = Pubkey::new_from_array(ID.to_bytes());
		let mut program = ProgramTest::start(program_id)
			.await
			.expect("start isolated program test");
		let authority = program.payer();
		let data = generated_client::instructions::UpdateInstructionData::new(|instruction| {
			instruction.value.set(42);
			instruction.memo.set(7);
		})
		.expect("encode current Update data");
		let instruction = generated_client::instructions::Update::new(authority).instruction(data);

		assert_eq!(&instruction.data[0..2], &[UPDATE_DISCRIMINATOR, 1]);
		program
			.send_instruction(instruction)
			.expect("execute generated current Update");

		program.stop().expect("stop isolated program test");
	});
}

/// A self-CPI can migrate stale state, resize it, execute current business
/// logic, and return a fresh readable account view to its caller.
#[test]
#[ignore = "run with pina test"]
fn relay_migrates_historical_state_through_self_cpi() {
	pina_test::run(async {
		let program_id = Pubkey::new_from_array(ID.to_bytes());
		let mut program = ProgramTest::start(program_id)
			.await
			.expect("start isolated program test");
		let authority = program.payer();
		let referrer = Pubkey::new_from_array([0x11; 32]);
		let state = Pubkey::new_from_array([0x22; 32]);
		let migration_payer = Keypair::new_from_array([0x33; 32]);

		program
			.fund(&referrer, 1_000_000)
			.expect("fund deterministic referrer");
		program
			.fund(&migration_payer.pubkey(), 1_000_000_000)
			.expect("fund deterministic migration payer");
		program
			.install_historical_account(&HistoricalAccount::new(
				0,
				state,
				program_id,
				historical_state_data(&authority, 7),
			))
			.expect("install historical state");

		let instruction = program.instruction(
			&relay_data(144),
			vec![
				AccountMeta::new_readonly(authority, true),
				AccountMeta::new_readonly(referrer, false),
				AccountMeta::new(state, false),
				AccountMeta::new(migration_payer.pubkey(), true),
				AccountMeta::new_readonly(Pubkey::default(), false),
				AccountMeta::new_readonly(program_id, false),
			],
		);
		program
			.send_with_signers(instruction, &[&migration_payer])
			.expect("execute Relay through self-CPI");

		let account = program.account(&state).expect("fetch migrated state");
		assert_eq!(account.data.len(), CURRENT_STATE_SIZE);
		assert_eq!(&account.data[0..2], &[STATE_DISCRIMINATOR, 2]);
		assert_eq!(&account.data[2..34], authority.as_ref());
		assert_eq!(&account.data[34..42], &144_u64.to_le_bytes());
		assert_eq!(account.data[42], 1);
		assert_eq!(account.data[43], 1);

		program.stop().expect("stop isolated program test");
	});
}
