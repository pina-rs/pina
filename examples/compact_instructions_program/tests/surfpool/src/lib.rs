//! Live Surfpool end-to-end tests for `compact_instructions_program`.
//!
//! Uses deterministic keypair seeds so recorded compute-unit benchmarks stay
//! reproducible across runs.

#![cfg(test)]

use pina_test::AccountMeta;
use pina_test::Instruction;
use pina_test::Keypair;
use pina_test::ProgramTest;
use pina_test::Pubkey;
use pina_test::Signer;
use pina_test::assert_custom_error;

#[allow(unused_attributes)]
#[path = "../../../src/lib.rs"]
mod program;

use program::CompactIxError;
use program::CompactIxInstruction;
use program::DEFAULT_MEMO;
use program::MessageBoard;
use program::PostMemoIx;
use program::PostMemoIxPatch;
use program::PostPayloadIx;
use program::PostPayloadIxPatch;

const FUND: u64 = 1_000_000_000;
const SYSTEM_ID: Pubkey = Pubkey::new_from_array([0; 32]);

fn program_id() -> Pubkey {
	let bytes: &[u8] = program::ID.as_ref();
	Pubkey::new_from_array(
		bytes
			.try_into()
			.unwrap_or_else(|error| panic!("32-byte program id: {error:?}")),
	)
}

fn board_pda(authority: &Pubkey) -> (Pubkey, u8) {
	Pubkey::find_program_address(&[b"compact-board", authority.as_ref()], &program_id())
}

fn authority_keypair() -> Keypair {
	Keypair::new_from_array([0x41; 32])
}

fn intruder_keypair() -> Keypair {
	Keypair::new_from_array([0x42; 32])
}

fn initialize_ix(authority: Pubkey, board: Pubkey, bump: u8) -> Instruction {
	Instruction::new_with_bytes(
		program_id(),
		&[CompactIxInstruction::Initialize as u8, bump],
		vec![
			AccountMeta::new(authority, true),
			AccountMeta::new(board, false),
			AccountMeta::new_readonly(SYSTEM_ID, false),
		],
	)
}

fn post_memo_ix(
	authority: Pubkey,
	board: Pubkey,
	expected_revision: u64,
	memo: &str,
) -> Instruction {
	let patch = PostMemoIxPatch::new()
		.expected_revision(expected_revision)
		.memo(memo);
	let mut wire = [0_u8; PostMemoIx::MAX_SIZE];
	let written = PostMemoIx::initialize(&mut wire, &patch)
		.unwrap_or_else(|error| panic!("encode PostMemoIx: {error:?}"));
	assert_eq!(written, PostMemoIx::HEADER_SIZE + memo.len());

	Instruction::new_with_bytes(
		program_id(),
		&wire[..written],
		vec![
			AccountMeta::new(authority, true),
			AccountMeta::new(board, false),
			AccountMeta::new_readonly(SYSTEM_ID, false),
		],
	)
}

fn post_payload_ix(
	authority: Pubkey,
	board: Pubkey,
	expected_revision: u64,
	payload: &[u8],
) -> Instruction {
	let patch = PostPayloadIxPatch::new()
		.expected_revision(expected_revision)
		.replace_payload(payload);
	let mut wire = [0_u8; PostPayloadIx::MAX_SIZE];
	let written = PostPayloadIx::initialize(&mut wire, &patch)
		.unwrap_or_else(|error| panic!("encode PostPayloadIx: {error:?}"));
	assert_eq!(written, PostPayloadIx::HEADER_SIZE + payload.len());

	Instruction::new_with_bytes(
		program_id(),
		&wire[..written],
		vec![
			AccountMeta::new(authority, true),
			AccountMeta::new(board, false),
			AccountMeta::new_readonly(SYSTEM_ID, false),
		],
	)
}

#[test]
#[ignore = "run with pina test"]
fn compact_instructions_grow_shrink_and_reject_trailing_garbage_on_v1() {
	pina_test::run(async {
		let pid = program_id();
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"));
		let authority = authority_keypair();
		let intruder = intruder_keypair();
		program
			.fund(&authority.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund authority: {error:?}"));
		program
			.fund(&intruder.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund intruder: {error:?}"));

		let (board, bump) = board_pda(&authority.pubkey());

		// 1. Initialize compact board PDA.
		program
			.send_with_signers(
				initialize_ix(authority.pubkey(), board, bump),
				&[&authority],
			)
			.unwrap_or_else(|error| panic!("initialize board: {error:?}"));

		let account = program
			.account(&board)
			.unwrap_or_else(|error| panic!("fetch board: {error:?}"));
		let state = MessageBoard::try_from_bytes(&account.data)
			.unwrap_or_else(|error| panic!("decode board: {error:?}"));
		assert_eq!(state.revision.get(), 0);
		assert_eq!(state.memo(), DEFAULT_MEMO);
		assert!(state.payload().is_empty());

		// 2. Post a compact UTF-8 memo (grows account, transmits zero padding).
		let long_memo = "post-quantum compact instructions transmit only active UTF-8 bytes";
		program
			.send_with_signers(
				post_memo_ix(authority.pubkey(), board, 0, long_memo),
				&[&authority],
			)
			.unwrap_or_else(|error| panic!("post long memo: {error:?}"));

		let account = program
			.account(&board)
			.unwrap_or_else(|error| panic!("fetch board after memo: {error:?}"));
		let state = MessageBoard::try_from_bytes(&account.data)
			.unwrap_or_else(|error| panic!("decode board after memo: {error:?}"));
		assert_eq!(state.revision.get(), 1);
		assert_eq!(state.memo(), long_memo);

		// 3. Post an 897-byte Falcon-512-sized payload over Transaction v1
		// (would nearly exhaust legacy 1,232 B packets if padded or batched).
		let pq_blob: Vec<u8> = (0..897_usize).map(|idx| (idx % 251) as u8).collect();
		program
			.send_with_signers(
				post_payload_ix(authority.pubkey(), board, 1, &pq_blob),
				&[&authority],
			)
			.unwrap_or_else(|error| panic!("post 897 B payload: {error:?}"));

		let account = program
			.account(&board)
			.unwrap_or_else(|error| panic!("fetch board after payload: {error:?}"));
		let state = MessageBoard::try_from_bytes(&account.data)
			.unwrap_or_else(|error| panic!("decode board after payload: {error:?}"));
		assert_eq!(state.revision.get(), 2);
		assert_eq!(state.payload(), pq_blob.as_slice());

		// 4. Shrink both memo and payload back down to refund rent cleanly.
		program
			.send_with_signers(
				post_memo_ix(authority.pubkey(), board, 2, "ok"),
				&[&authority],
			)
			.unwrap_or_else(|error| panic!("shrink memo: {error:?}"));
		program
			.send_with_signers(
				post_payload_ix(authority.pubkey(), board, 3, &[0xDE, 0xAD]),
				&[&authority],
			)
			.unwrap_or_else(|error| panic!("shrink payload: {error:?}"));

		let account = program
			.account(&board)
			.unwrap_or_else(|error| panic!("fetch shrunken board: {error:?}"));
		let state = MessageBoard::try_from_bytes(&account.data)
			.unwrap_or_else(|error| panic!("decode shrunken board: {error:?}"));
		assert_eq!(state.revision.get(), 4);
		assert_eq!(state.memo(), "ok");
		assert_eq!(state.payload(), &[0xDE, 0xAD]);

		// 5. Adversarial checks: trailing garbage bytes, stale revision, wrong authority.
		let mut trailing = post_memo_ix(authority.pubkey(), board, 4, "bad");
		trailing.data.push(0xFF);
		program
			.send_with_signers(trailing, &[&authority])
			.expect_err("compact instruction must reject trailing unreferenced bytes");

		let stale_err = program
			.send_with_signers(
				post_memo_ix(authority.pubkey(), board, 0, "stale"),
				&[&authority],
			)
			.expect_err("stale revision must be rejected");
		assert_custom_error(&stale_err, CompactIxError::StaleRevision as u32);

		program
			.send_with_signers(
				post_memo_ix(intruder.pubkey(), board, 4, "intruder"),
				&[&intruder],
			)
			.expect_err("non-authority signer must be rejected");

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}
