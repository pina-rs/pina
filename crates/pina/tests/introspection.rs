//! Tests for `pina::introspection` helpers.
//!
//! These tests construct fake Instructions sysvar account data following the
//! exact binary layout that pinocchio's `Instructions` parser expects, then
//! exercise each introspection function end-to-end.
//!
//! ## Sysvar binary layout
//!
//! ```text
//! u16 LE  num_instructions
//! [u16 LE; N]  offset table (byte offset of each instruction from buffer start)
//! instruction 0..N-1:
//!     u16 LE  num_accounts
//!     [account; num_accounts]:
//!         u8       flags (bit 0 = signer, bit 1 = writable)
//!         [u8; 32] account key
//!     [u8; 32] program_id
//!     u16 LE   data_len
//!     [u8; data_len] instruction data
//! u16 LE  current_instruction_index  (last 2 bytes of buffer)
//! ```

#![allow(unsafe_code, dead_code)]

use core::alloc::Layout;
use core::mem::MaybeUninit;
use core::mem::size_of;
use core::ptr::copy_nonoverlapping;
use std::alloc::alloc;
use std::alloc::dealloc;

use pina::Address;
use pina::introspection::assert_current_instruction_program_id;
use pina::introspection::get_current_instruction_index;
use pina::introspection::get_instruction_count;
use pina::introspection::has_instruction_after;
use pina::introspection::has_instruction_before;
use pina::pinocchio::AccountView;
use pina::pinocchio::account::MAX_PERMITTED_DATA_INCREASE;
use pina::pinocchio::entrypoint;
use pina::pinocchio::error::ProgramError;

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

const BPF_ALIGN: usize = 8;
const STATIC_ACCOUNT_DATA: usize = 88 + MAX_PERMITTED_DATA_INCREASE;

/// Instructions sysvar address.
const INSTRUCTIONS_SYSVAR_ID: Address =
	pina::address!("Sysvar1nstructions1111111111111111111111111");

/// Sysvar owner (the native sysvar program).
const SYSVAR_OWNER: Address = pina::address!("Sysvar1111111111111111111111111111111111111");

/// Fake program IDs for testing.
const PROGRAM_A: Address = pina::address!("6UkV1fMrN1Fuf5kJCbSEkmy5Tapenny9CLYq3LRacQ9");
const PROGRAM_B: Address = pina::address!("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS");
const PROGRAM_C: Address = pina::address!("11111111111111111111111111111111");

// ---------------------------------------------------------------------------
// Sysvar data builder
// ---------------------------------------------------------------------------

/// A fake instruction used to build the Instructions sysvar buffer.
struct FakeInstruction {
	program_id: Address,
	accounts: Vec<(Address, bool, bool)>, // (key, is_signer, is_writable)
	data: Vec<u8>,
}

impl FakeInstruction {
	fn simple(program_id: Address) -> Self {
		Self {
			program_id,
			accounts: vec![],
			data: vec![],
		}
	}

	fn with_data(program_id: Address, data: &[u8]) -> Self {
		Self {
			program_id,
			accounts: vec![],
			data: data.to_vec(),
		}
	}
}

/// Build the serialized Instructions sysvar data buffer.
fn build_sysvar_data(instructions: &[FakeInstruction], current_index: u16) -> Vec<u8> {
	let num_ix = instructions.len() as u16;
	let mut buf = Vec::new();

	// u16: num_instructions
	buf.extend_from_slice(&num_ix.to_le_bytes());

	// Offset table placeholder (u16 per instruction)
	let offset_table_pos = buf.len();
	for _ in 0..num_ix {
		buf.extend_from_slice(&0u16.to_le_bytes());
	}

	// Serialize each instruction
	for (i, ix) in instructions.iter().enumerate() {
		let offset = buf.len() as u16;
		// Backfill offset in the table
		buf[offset_table_pos + i * 2..offset_table_pos + i * 2 + 2]
			.copy_from_slice(&offset.to_le_bytes());

		// u16: num_accounts
		buf.extend_from_slice(&(ix.accounts.len() as u16).to_le_bytes());

		// Each account: u8 flags + [u8; 32] key
		for (key, is_signer, is_writable) in &ix.accounts {
			let flags = (*is_signer as u8) | ((*is_writable as u8) << 1);
			buf.push(flags);
			buf.extend_from_slice(key.as_ref());
		}

		// [u8; 32]: program_id
		buf.extend_from_slice(ix.program_id.as_ref());

		// u16: data_len + data bytes
		buf.extend_from_slice(&(ix.data.len() as u16).to_le_bytes());
		buf.extend_from_slice(&ix.data);
	}

	// u16: current_instruction_index (last 2 bytes)
	buf.extend_from_slice(&current_index.to_le_bytes());

	buf
}

// ---------------------------------------------------------------------------
// SVM input buffer helpers (adapted from integration.rs)
// ---------------------------------------------------------------------------

struct AlignedMemory {
	ptr: *mut u8,
	layout: Layout,
}

impl AlignedMemory {
	fn new(len: usize) -> Self {
		let layout =
			Layout::from_size_align(len, BPF_ALIGN).unwrap_or_else(|e| panic!("layout: {e:?}"));
		unsafe {
			let ptr = alloc(layout);
			if ptr.is_null() {
				std::alloc::handle_alloc_error(layout);
			}
			AlignedMemory { ptr, layout }
		}
	}

	unsafe fn write(&mut self, data: &[u8], offset: usize) {
		unsafe {
			copy_nonoverlapping(data.as_ptr(), self.ptr.add(offset), data.len());
		}
	}

	fn as_mut_ptr(&mut self) -> *mut u8 {
		self.ptr
	}
}

impl Drop for AlignedMemory {
	fn drop(&mut self) {
		unsafe { dealloc(self.ptr, self.layout) }
	}
}

struct AccountBuilder {
	address: Address,
	owner: Address,
	lamports: u64,
	data: Vec<u8>,
}

impl AccountBuilder {
	fn sysvar(data: Vec<u8>) -> Self {
		Self {
			address: INSTRUCTIONS_SYSVAR_ID,
			owner: SYSVAR_OWNER,
			lamports: 1,
			data,
		}
	}
}

/// Compute buffer size for a single-account input.
fn compute_input_size(data_len: usize, ix_data: &[u8]) -> usize {
	let mut size = size_of::<u64>(); // num accounts
	let account_buf_size = STATIC_ACCOUNT_DATA + size_of::<u64>();
	size += account_buf_size;
	let padding = (data_len + (BPF_ALIGN - 1)) & !(BPF_ALIGN - 1);
	size += padding;
	size += size_of::<u64>(); // ix data len
	size += ix_data.len();
	size += 32; // program id
	size
}

/// Create a serialized SVM input buffer with a single sysvar account.
unsafe fn create_sysvar_input(builder: &AccountBuilder, ix_data: &[u8]) -> AlignedMemory {
	let data_len = builder.data.len();
	let total_size = compute_input_size(data_len, ix_data);
	let mut input = AlignedMemory::new(total_size);

	// 1 account
	unsafe { input.write(&1u64.to_le_bytes(), 0) };
	let mut offset = size_of::<u64>();

	let account_buf_size = STATIC_ACCOUNT_DATA + size_of::<u64>();
	let mut account_buf = vec![0u8; account_buf_size];

	account_buf[0] = entrypoint::NON_DUP_MARKER; // borrow_state
	account_buf[1] = 0; // not signer
	account_buf[2] = 0; // not writable
	account_buf[3] = 0; // not executable
	account_buf[8..40].copy_from_slice(builder.address.as_ref());
	account_buf[40..72].copy_from_slice(builder.owner.as_ref());
	account_buf[72..80].copy_from_slice(&builder.lamports.to_le_bytes());
	account_buf[80..88].copy_from_slice(&(data_len as u64).to_le_bytes());
	if !builder.data.is_empty() {
		account_buf[88..88 + data_len].copy_from_slice(&builder.data);
	}

	unsafe { input.write(&account_buf, offset) };
	offset += account_buf_size;

	let padding = (data_len + (BPF_ALIGN - 1)) & !(BPF_ALIGN - 1);
	if padding > 0 {
		unsafe { input.write(&vec![0u8; padding], offset) };
		offset += padding;
	}

	// Instruction data
	unsafe { input.write(&ix_data.len().to_le_bytes(), offset) };
	offset += size_of::<u64>();
	unsafe { input.write(ix_data, offset) };
	offset += ix_data.len();

	// Program ID (dummy)
	unsafe { input.write(PROGRAM_A.as_ref(), offset) };

	input
}

const UNINIT: MaybeUninit<AccountView> = MaybeUninit::<AccountView>::uninit();

/// Deserialize a single-account input.
unsafe fn deserialize_input(
	input: &mut AlignedMemory,
	accounts: &mut [MaybeUninit<AccountView>; 1],
) -> &'static AccountView {
	let (_program_id, count, _ix_data) =
		unsafe { entrypoint::deserialize::<1>(input.as_mut_ptr(), accounts) };
	assert_eq!(count, 1, "expected 1 account");
	unsafe { &*accounts[0].as_ptr() }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn get_instruction_count_single() {
	let sysvar_data = build_sysvar_data(&[FakeInstruction::simple(PROGRAM_A)], 0);
	let builder = AccountBuilder::sysvar(sysvar_data);
	let mut input = unsafe { create_sysvar_input(&builder, &[]) };
	let mut accounts = [UNINIT];
	let account = unsafe { deserialize_input(&mut input, &mut accounts) };

	let count = get_instruction_count(account)
		.unwrap_or_else(|e| panic!("get_instruction_count failed: {e:?}"));
	assert_eq!(count, 1);
}

#[test]
fn get_instruction_count_multiple() {
	let instructions = vec![
		FakeInstruction::simple(PROGRAM_A),
		FakeInstruction::simple(PROGRAM_B),
		FakeInstruction::simple(PROGRAM_C),
	];
	let sysvar_data = build_sysvar_data(&instructions, 1);
	let builder = AccountBuilder::sysvar(sysvar_data);
	let mut input = unsafe { create_sysvar_input(&builder, &[]) };
	let mut accounts = [UNINIT];
	let account = unsafe { deserialize_input(&mut input, &mut accounts) };

	let count = get_instruction_count(account)
		.unwrap_or_else(|e| panic!("get_instruction_count failed: {e:?}"));
	assert_eq!(count, 3);
}

#[test]
fn get_current_instruction_index_returns_correct_value() {
	let instructions = vec![
		FakeInstruction::simple(PROGRAM_A),
		FakeInstruction::simple(PROGRAM_B),
		FakeInstruction::simple(PROGRAM_C),
	];
	let sysvar_data = build_sysvar_data(&instructions, 2);
	let builder = AccountBuilder::sysvar(sysvar_data);
	let mut input = unsafe { create_sysvar_input(&builder, &[]) };
	let mut accounts = [UNINIT];
	let account = unsafe { deserialize_input(&mut input, &mut accounts) };

	let index = get_current_instruction_index(account)
		.unwrap_or_else(|e| panic!("get_current_instruction_index failed: {e:?}"));
	assert_eq!(index, 2);
}

#[test]
fn current_instruction_program_id_accepts_match() {
	let instructions = vec![FakeInstruction::simple(PROGRAM_A)];
	let sysvar_data = build_sysvar_data(&instructions, 0);
	let builder = AccountBuilder::sysvar(sysvar_data);
	let mut input = unsafe { create_sysvar_input(&builder, &[]) };
	let mut accounts = [UNINIT];
	let account = unsafe { deserialize_input(&mut input, &mut accounts) };

	assert_current_instruction_program_id(account, &PROGRAM_A)
		.unwrap_or_else(|e| panic!("program ID check should accept a match: {e:?}"));
}

#[test]
fn current_instruction_program_id_rejects_mismatch() {
	// Current instruction is PROGRAM_A, but we claim to be PROGRAM_B
	let instructions = vec![FakeInstruction::simple(PROGRAM_A)];
	let sysvar_data = build_sysvar_data(&instructions, 0);
	let builder = AccountBuilder::sysvar(sysvar_data);
	let mut input = unsafe { create_sysvar_input(&builder, &[]) };
	let mut accounts = [UNINIT];
	let account = unsafe { deserialize_input(&mut input, &mut accounts) };

	let result = assert_current_instruction_program_id(account, &PROGRAM_B);
	assert_eq!(result, Err(ProgramError::InvalidAccountData));
}

#[test]
fn current_instruction_program_id_checks_correct_index() {
	// 3 instructions: [A, B, C], current=1 → B is the current program
	let instructions = vec![
		FakeInstruction::simple(PROGRAM_A),
		FakeInstruction::simple(PROGRAM_B),
		FakeInstruction::simple(PROGRAM_C),
	];
	let sysvar_data = build_sysvar_data(&instructions, 1);
	let builder = AccountBuilder::sysvar(sysvar_data);
	let mut input = unsafe { create_sysvar_input(&builder, &[]) };
	let mut accounts = [UNINIT];
	let account = unsafe { deserialize_input(&mut input, &mut accounts) };

	// B is at index 1, so this should pass
	assert_current_instruction_program_id(account, &PROGRAM_B)
		.unwrap_or_else(|e| panic!("should pass for PROGRAM_B at index 1: {e:?}"));

	// A is NOT at index 1, so this should fail
	let result = assert_current_instruction_program_id(account, &PROGRAM_A);
	assert_eq!(result, Err(ProgramError::InvalidAccountData));
}

#[test]
fn has_instruction_before_finds_earlier_program() {
	// [A, B, C], current=2 → both A and B are before C
	let instructions = vec![
		FakeInstruction::simple(PROGRAM_A),
		FakeInstruction::simple(PROGRAM_B),
		FakeInstruction::simple(PROGRAM_C),
	];
	let sysvar_data = build_sysvar_data(&instructions, 2);
	let builder = AccountBuilder::sysvar(sysvar_data);
	let mut input = unsafe { create_sysvar_input(&builder, &[]) };
	let mut accounts = [UNINIT];
	let account = unsafe { deserialize_input(&mut input, &mut accounts) };

	assert!(
		has_instruction_before(account, &PROGRAM_A).unwrap_or_else(|e| panic!("failed: {e:?}"))
	);
	assert!(
		has_instruction_before(account, &PROGRAM_B).unwrap_or_else(|e| panic!("failed: {e:?}"))
	);
	// C is at the current index, not before
	assert!(
		!has_instruction_before(account, &PROGRAM_C).unwrap_or_else(|e| panic!("failed: {e:?}"))
	);
}

#[test]
fn has_instruction_before_returns_false_when_first() {
	// [A, B], current=0 → nothing before A
	let instructions = vec![
		FakeInstruction::simple(PROGRAM_A),
		FakeInstruction::simple(PROGRAM_B),
	];
	let sysvar_data = build_sysvar_data(&instructions, 0);
	let builder = AccountBuilder::sysvar(sysvar_data);
	let mut input = unsafe { create_sysvar_input(&builder, &[]) };
	let mut accounts = [UNINIT];
	let account = unsafe { deserialize_input(&mut input, &mut accounts) };

	assert!(
		!has_instruction_before(account, &PROGRAM_A).unwrap_or_else(|e| panic!("failed: {e:?}"))
	);
	assert!(
		!has_instruction_before(account, &PROGRAM_B).unwrap_or_else(|e| panic!("failed: {e:?}"))
	);
}

#[test]
fn has_instruction_after_finds_later_program() {
	// [A, B, C], current=0 → both B and C are after A
	let instructions = vec![
		FakeInstruction::simple(PROGRAM_A),
		FakeInstruction::simple(PROGRAM_B),
		FakeInstruction::simple(PROGRAM_C),
	];
	let sysvar_data = build_sysvar_data(&instructions, 0);
	let builder = AccountBuilder::sysvar(sysvar_data);
	let mut input = unsafe { create_sysvar_input(&builder, &[]) };
	let mut accounts = [UNINIT];
	let account = unsafe { deserialize_input(&mut input, &mut accounts) };

	assert!(has_instruction_after(account, &PROGRAM_B).unwrap_or_else(|e| panic!("failed: {e:?}")));
	assert!(has_instruction_after(account, &PROGRAM_C).unwrap_or_else(|e| panic!("failed: {e:?}")));
	// A is at current index, not after
	assert!(
		!has_instruction_after(account, &PROGRAM_A).unwrap_or_else(|e| panic!("failed: {e:?}"))
	);
}

#[test]
fn has_instruction_after_returns_false_when_last() {
	// [A, B], current=1 → nothing after B
	let instructions = vec![
		FakeInstruction::simple(PROGRAM_A),
		FakeInstruction::simple(PROGRAM_B),
	];
	let sysvar_data = build_sysvar_data(&instructions, 1);
	let builder = AccountBuilder::sysvar(sysvar_data);
	let mut input = unsafe { create_sysvar_input(&builder, &[]) };
	let mut accounts = [UNINIT];
	let account = unsafe { deserialize_input(&mut input, &mut accounts) };

	assert!(
		!has_instruction_after(account, &PROGRAM_A).unwrap_or_else(|e| panic!("failed: {e:?}"))
	);
	assert!(
		!has_instruction_after(account, &PROGRAM_B).unwrap_or_else(|e| panic!("failed: {e:?}"))
	);
}

#[test]
fn instructions_with_accounts_and_data() {
	// Test that instructions with actual account metas and data serialize correctly
	let account_key = pina::address!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
	let instructions = vec![FakeInstruction {
		program_id: PROGRAM_A,
		accounts: vec![(account_key, true, true)],
		data: vec![0x42, 0x43],
	}];
	let sysvar_data = build_sysvar_data(&instructions, 0);
	let builder = AccountBuilder::sysvar(sysvar_data);
	let mut input = unsafe { create_sysvar_input(&builder, &[]) };
	let mut accounts = [UNINIT];
	let account = unsafe { deserialize_input(&mut input, &mut accounts) };

	// Should still be able to read the instruction count and program ID
	let count = get_instruction_count(account).unwrap_or_else(|e| panic!("failed: {e:?}"));
	assert_eq!(count, 1);

	assert_current_instruction_program_id(account, &PROGRAM_A)
		.unwrap_or_else(|e| panic!("program ID check should pass: {e:?}"));
}

#[test]
fn wrong_sysvar_address_rejected() {
	// Build valid sysvar data but put it in a non-sysvar account
	let sysvar_data = build_sysvar_data(&[FakeInstruction::simple(PROGRAM_A)], 0);
	let builder = AccountBuilder {
		address: PROGRAM_A, // wrong address — not the sysvar ID
		owner: SYSVAR_OWNER,
		lamports: 1,
		data: sysvar_data,
	};
	let mut input = unsafe { create_sysvar_input(&builder, &[]) };
	let mut accounts = [UNINIT];
	let account = unsafe { deserialize_input(&mut input, &mut accounts) };

	let result = get_instruction_count(account);
	assert_eq!(result, Err(ProgramError::UnsupportedSysvar));
}

#[test]
fn preceding_instruction_program_id_and_stack_height_checks() {
	use pina::introspection::TRANSACTION_LEVEL_STACK_HEIGHT;
	use pina::introspection::assert_preceding_instruction_program_id;
	use pina::introspection::assert_top_level_instruction;
	use pina::introspection::get_stack_height;
	use pina::introspection::is_top_level_instruction;

	assert_eq!(get_stack_height(), TRANSACTION_LEVEL_STACK_HEIGHT);
	assert!(is_top_level_instruction());
	assert_eq!(assert_top_level_instruction(), Ok(()));

	// Index 0 has no preceding instruction.
	let sysvar_at_zero = build_sysvar_data(&[FakeInstruction::simple(PROGRAM_A)], 0);
	let builder_zero = AccountBuilder::sysvar(sysvar_at_zero);
	let mut input_zero = unsafe { create_sysvar_input(&builder_zero, &[]) };
	let mut accounts_zero = [UNINIT];
	let account_zero = unsafe { deserialize_input(&mut input_zero, &mut accounts_zero) };
	assert_eq!(
		assert_preceding_instruction_program_id(account_zero, &PROGRAM_A),
		Err(ProgramError::InvalidInstructionData)
	);

	// Index 1 checks index 0's program ID.
	let sysvar_pair = build_sysvar_data(
		&[
			FakeInstruction::simple(PROGRAM_A),
			FakeInstruction::simple(PROGRAM_B),
		],
		1,
	);
	let builder_pair = AccountBuilder::sysvar(sysvar_pair);
	let mut input_pair = unsafe { create_sysvar_input(&builder_pair, &[]) };
	let mut accounts_pair = [UNINIT];
	let account_pair = unsafe { deserialize_input(&mut input_pair, &mut accounts_pair) };
	assert_eq!(
		assert_preceding_instruction_program_id(account_pair, &PROGRAM_A),
		Ok(())
	);
	assert_eq!(
		assert_preceding_instruction_program_id(account_pair, &PROGRAM_B),
		Err(ProgramError::InvalidAccountData)
	);

	// Non-sysvar account is rejected with UnsupportedSysvar.
	let non_sysvar_builder = AccountBuilder {
		address: PROGRAM_A,
		owner: SYSVAR_OWNER,
		lamports: 1,
		data: vec![0u8; 4],
	};
	let mut non_sysvar_input = unsafe { create_sysvar_input(&non_sysvar_builder, &[]) };
	let mut non_sysvar_accounts = [UNINIT];
	let non_sysvar_account =
		unsafe { deserialize_input(&mut non_sysvar_input, &mut non_sysvar_accounts) };
	assert_eq!(
		assert_preceding_instruction_program_id(non_sysvar_account, &PROGRAM_A),
		Err(ProgramError::UnsupportedSysvar)
	);
}

#[test]
fn with_instruction_at_and_preceding_helpers() {
	use pina::introspection::get_instruction_program_id;
	use pina::introspection::get_preceding_instruction_program_id;
	use pina::introspection::with_instruction_at;
	use pina::introspection::with_preceding_instruction;

	let sysvar_data = build_sysvar_data(
		&[
			FakeInstruction {
				program_id: PROGRAM_A,
				accounts: vec![(PROGRAM_C, true, false)],
				data: vec![0xaa, 0xbb, 0xcc],
			},
			FakeInstruction::with_data(PROGRAM_B, &[1, 2, 3, 4]),
		],
		1,
	);
	let builder = AccountBuilder::sysvar(sysvar_data);
	let mut input = unsafe { create_sysvar_input(&builder, &[]) };
	let mut accounts = [UNINIT];
	let account = unsafe { deserialize_input(&mut input, &mut accounts) };

	assert_eq!(get_instruction_program_id(account, 0), Ok(PROGRAM_A));
	assert_eq!(get_instruction_program_id(account, 1), Ok(PROGRAM_B));
	assert_eq!(
		get_instruction_program_id(account, 2),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(get_preceding_instruction_program_id(account), Ok(PROGRAM_A));

	let (acct_count, first_signer, data_copy) = with_instruction_at(account, 0, |ix| {
		let meta = ix.get_instruction_account_at(0)?;
		Ok((
			ix.num_account_metas(),
			meta.is_signer(),
			ix.get_instruction_data().to_vec(),
		))
	})
	.expect("instruction 0 should load");
	assert_eq!(acct_count, 1);
	assert!(first_signer);
	assert_eq!(data_copy, vec![0xaa, 0xbb, 0xcc]);

	let propagated: Result<(), ProgramError> =
		with_instruction_at(account, 1, |_| Err(ProgramError::Custom(99)));
	assert_eq!(propagated, Err(ProgramError::Custom(99)));

	let preceding_data = with_preceding_instruction(account, |ix| {
		assert_eq!(ix.get_program_id(), &PROGRAM_A);
		Ok(ix.get_instruction_data().to_vec())
	})
	.expect("preceding instruction should load");
	assert_eq!(preceding_data, vec![0xaa, 0xbb, 0xcc]);

	// Index 0 has no preceding instruction.
	let sysvar_zero = build_sysvar_data(&[FakeInstruction::simple(PROGRAM_A)], 0);
	let builder_zero = AccountBuilder::sysvar(sysvar_zero);
	let mut input_zero = unsafe { create_sysvar_input(&builder_zero, &[]) };
	let mut accounts_zero = [UNINIT];
	let account_zero = unsafe { deserialize_input(&mut input_zero, &mut accounts_zero) };
	assert_eq!(
		get_preceding_instruction_program_id(account_zero),
		Err(ProgramError::InvalidInstructionData)
	);

	// Out-of-bounds preceding index (current_index = 5 with only 1 instruction).
	let sysvar_oob = build_sysvar_data(&[FakeInstruction::simple(PROGRAM_A)], 5);
	let builder_oob = AccountBuilder::sysvar(sysvar_oob);
	let mut input_oob = unsafe { create_sysvar_input(&builder_oob, &[]) };
	let mut accounts_oob = [UNINIT];
	let account_oob = unsafe { deserialize_input(&mut input_oob, &mut accounts_oob) };
	assert_eq!(
		with_preceding_instruction(account_oob, |_| Ok(())),
		Err(ProgramError::InvalidInstructionData)
	);

	// Non-sysvar account rejected.
	let bad_builder = AccountBuilder {
		address: PROGRAM_A,
		owner: SYSVAR_OWNER,
		lamports: 1,
		data: vec![0u8; 4],
	};
	let mut bad_input = unsafe { create_sysvar_input(&bad_builder, &[]) };
	let mut bad_accounts = [UNINIT];
	let bad_account = unsafe { deserialize_input(&mut bad_input, &mut bad_accounts) };
	assert_eq!(
		get_instruction_program_id(bad_account, 0),
		Err(ProgramError::UnsupportedSysvar)
	);
	assert_eq!(
		get_preceding_instruction_program_id(bad_account),
		Err(ProgramError::UnsupportedSysvar)
	);
}

#[test]
fn hash_bytes_excluding_matches_sha256_and_checks_bounds() {
	use pina::introspection::hash_bytes_excluding;

	// Standard NIST SHA-256 test vectors.
	let sha256_empty: [u8; 32] = [
		0xe3, 0xb0, 0xc4, 0x42, 0x98, 0xfc, 0x1c, 0x14, 0x9a, 0xfb, 0xf4, 0xc8, 0x99, 0x6f, 0xb9,
		0x24, 0x27, 0xae, 0x41, 0xe4, 0x64, 0x9b, 0x93, 0x4c, 0xa4, 0x95, 0x99, 0x1b, 0x78, 0x52,
		0xb8, 0x55,
	];
	let sha256_abc: [u8; 32] = [
		0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22,
		0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00,
		0x15, 0xad,
	];

	// Excluding the entire buffer yields SHA-256("").
	assert_eq!(hash_bytes_excluding(b"abc", 0, 3), Ok(sha256_empty));
	// Excluding 0 bytes yields SHA-256(bytes) at any valid offset.
	assert_eq!(hash_bytes_excluding(b"abc", 0, 0), Ok(sha256_abc));
	assert_eq!(hash_bytes_excluding(b"abc", 1, 0), Ok(sha256_abc));
	assert_eq!(hash_bytes_excluding(b"abc", 3, 0), Ok(sha256_abc));
	// Excluding a middle signature placeholder from "a<SIG>bc" yields SHA-256("abc").
	assert_eq!(hash_bytes_excluding(b"aXXXXbc", 1, 4), Ok(sha256_abc));
	assert_eq!(hash_bytes_excluding(b"aYYYYbc", 1, 4), Ok(sha256_abc));
	assert_ne!(hash_bytes_excluding(b"aXXXXbd", 1, 4), Ok(sha256_abc));

	// Out-of-bounds and overflow spans are rejected.
	assert_eq!(
		hash_bytes_excluding(b"abc", usize::MAX, 1),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		hash_bytes_excluding(b"abc", 4, 0),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		hash_bytes_excluding(b"abc", 2, 2),
		Err(ProgramError::InvalidInstructionData)
	);
}

#[test]
fn hash_instructions_sysvar_excluding_binds_transaction_and_omits_signature() {
	use pina::introspection::hash_bytes_excluding;
	use pina::introspection::hash_instructions_sysvar_excluding;
	use pina::introspection::hash_instructions_sysvar_excluding_current_ix_data;
	use pina::introspection::hash_instructions_sysvar_excluding_ix_data;

	let mut ix1_data_sig_a = vec![0x01, 0x02, 0x03, 0x04];
	ix1_data_sig_a.extend_from_slice(&[0x11; 32]); // embedded signature at offset 4..36
	ix1_data_sig_a.extend_from_slice(&[0xfe, 0xed]);

	let mut ix1_data_sig_b = vec![0x01, 0x02, 0x03, 0x04];
	ix1_data_sig_b.extend_from_slice(&[0x99; 32]); // different signature bytes at offset 4..36
	ix1_data_sig_b.extend_from_slice(&[0xfe, 0xed]);

	let mut ix1_data_tampered = ix1_data_sig_a.clone();
	ix1_data_tampered[0] ^= 0xff; // non-signature prefix mutated

	let sysvar_a = build_sysvar_data(
		&[
			FakeInstruction {
				program_id: PROGRAM_A,
				accounts: vec![(PROGRAM_C, true, true)],
				data: vec![0xde, 0xad, 0xbe, 0xef],
			},
			FakeInstruction {
				program_id: PROGRAM_B,
				accounts: vec![(PROGRAM_A, false, true), (PROGRAM_C, true, false)],
				data: ix1_data_sig_a,
			},
		],
		1,
	);
	let sysvar_b = build_sysvar_data(
		&[
			FakeInstruction {
				program_id: PROGRAM_A,
				accounts: vec![(PROGRAM_C, true, true)],
				data: vec![0xde, 0xad, 0xbe, 0xef],
			},
			FakeInstruction {
				program_id: PROGRAM_B,
				accounts: vec![(PROGRAM_A, false, true), (PROGRAM_C, true, false)],
				data: ix1_data_sig_b,
			},
		],
		1,
	);
	let sysvar_tampered = build_sysvar_data(
		&[
			FakeInstruction {
				program_id: PROGRAM_A,
				accounts: vec![(PROGRAM_C, true, true)],
				data: vec![0xde, 0xad, 0xbe, 0xef],
			},
			FakeInstruction {
				program_id: PROGRAM_B,
				accounts: vec![(PROGRAM_A, false, true), (PROGRAM_C, true, false)],
				data: ix1_data_tampered,
			},
		],
		1,
	);

	let builder_a = AccountBuilder::sysvar(sysvar_a.clone());
	let mut input_a = unsafe { create_sysvar_input(&builder_a, &[]) };
	let mut accounts_a = [UNINIT];
	let account_a = unsafe { deserialize_input(&mut input_a, &mut accounts_a) };

	let builder_b = AccountBuilder::sysvar(sysvar_b);
	let mut input_b = unsafe { create_sysvar_input(&builder_b, &[]) };
	let mut accounts_b = [UNINIT];
	let account_b = unsafe { deserialize_input(&mut input_b, &mut accounts_b) };

	let builder_t = AccountBuilder::sysvar(sysvar_tampered);
	let mut input_t = unsafe { create_sysvar_input(&builder_t, &[]) };
	let mut accounts_t = [UNINIT];
	let account_t = unsafe { deserialize_input(&mut input_t, &mut accounts_t) };

	// Raw sysvar exclusion matches hash_bytes_excluding directly.
	assert_eq!(
		hash_instructions_sysvar_excluding(account_a, 2, 4),
		hash_bytes_excluding(&sysvar_a, 2, 4)
	);

	// Current-ix exclusion matches explicit ix-index exclusion and is invariant to
	// the excluded signature bytes while sensitive to non-signature bytes.
	let digest_a = hash_instructions_sysvar_excluding_current_ix_data(account_a, 4, 32)
		.expect("current ix exclusion should succeed");
	let digest_a_indexed = hash_instructions_sysvar_excluding_ix_data(account_a, 1, 4, 32)
		.expect("indexed ix exclusion should succeed");
	let digest_b = hash_instructions_sysvar_excluding_current_ix_data(account_b, 4, 32)
		.expect("signature mutation should produce same digest");
	let digest_t = hash_instructions_sysvar_excluding_current_ix_data(account_t, 4, 32)
		.expect("tampered payload should still hash");

	assert_eq!(digest_a, digest_a_indexed);
	assert_eq!(digest_a, digest_b);
	assert_ne!(digest_a, digest_t);

	// Out-of-bounds index, overflow, and overlong data range are rejected.
	assert_eq!(
		hash_instructions_sysvar_excluding_ix_data(account_a, 2, 0, 0),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		hash_instructions_sysvar_excluding_ix_data(account_a, 1, usize::MAX, 1),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		hash_instructions_sysvar_excluding_ix_data(account_a, 1, 4, 35),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		hash_instructions_sysvar_excluding(account_a, sysvar_a.len(), 1),
		Err(ProgramError::InvalidInstructionData)
	);
}

#[test]
fn hash_instructions_sysvar_excluding_rejects_wrong_sysvar_and_malformed_layouts() {
	use pina::introspection::hash_instructions_sysvar_excluding;
	use pina::introspection::hash_instructions_sysvar_excluding_current_ix_data;
	use pina::introspection::hash_instructions_sysvar_excluding_ix_data;

	// Non-sysvar address rejected across all three helpers.
	let wrong_builder = AccountBuilder {
		address: PROGRAM_A,
		owner: SYSVAR_OWNER,
		lamports: 1,
		data: build_sysvar_data(&[FakeInstruction::simple(PROGRAM_A)], 0),
	};
	let mut wrong_input = unsafe { create_sysvar_input(&wrong_builder, &[]) };
	let mut wrong_accounts = [UNINIT];
	let wrong_account = unsafe { deserialize_input(&mut wrong_input, &mut wrong_accounts) };
	assert_eq!(
		hash_instructions_sysvar_excluding(wrong_account, 0, 0),
		Err(ProgramError::UnsupportedSysvar)
	);
	assert_eq!(
		hash_instructions_sysvar_excluding_ix_data(wrong_account, 0, 0, 0),
		Err(ProgramError::UnsupportedSysvar)
	);
	assert_eq!(
		hash_instructions_sysvar_excluding_current_ix_data(wrong_account, 0, 0),
		Err(ProgramError::UnsupportedSysvar)
	);

	// 1-byte buffer: too short for num_instructions and trailing current_index.
	let short_builder = AccountBuilder::sysvar(vec![0u8]);
	let mut short_input = unsafe { create_sysvar_input(&short_builder, &[]) };
	let mut short_accounts = [UNINIT];
	let short_account = unsafe { deserialize_input(&mut short_input, &mut short_accounts) };
	assert_eq!(
		hash_instructions_sysvar_excluding_ix_data(short_account, 0, 0, 0),
		Err(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		hash_instructions_sysvar_excluding_current_ix_data(short_account, 0, 0),
		Err(ProgramError::InvalidInstructionData)
	);

	// Truncated offset table: claims 1 instruction but stops after the count.
	let trunc_table_builder = AccountBuilder::sysvar(1u16.to_le_bytes().to_vec());
	let mut trunc_table_input = unsafe { create_sysvar_input(&trunc_table_builder, &[]) };
	let mut trunc_table_accounts = [UNINIT];
	let trunc_table_account =
		unsafe { deserialize_input(&mut trunc_table_input, &mut trunc_table_accounts) };
	assert_eq!(
		hash_instructions_sysvar_excluding_ix_data(trunc_table_account, 0, 0, 0),
		Err(ProgramError::InvalidInstructionData)
	);

	// Offset points past the end of the sysvar buffer.
	let mut bad_offset = Vec::new();
	bad_offset.extend_from_slice(&1u16.to_le_bytes()); // num_instructions = 1
	bad_offset.extend_from_slice(&500u16.to_le_bytes()); // out-of-range offset
	bad_offset.extend_from_slice(&0u16.to_le_bytes()); // current_index = 0
	let bad_offset_builder = AccountBuilder::sysvar(bad_offset);
	let mut bad_offset_input = unsafe { create_sysvar_input(&bad_offset_builder, &[]) };
	let mut bad_offset_accounts = [UNINIT];
	let bad_offset_account =
		unsafe { deserialize_input(&mut bad_offset_input, &mut bad_offset_accounts) };
	assert_eq!(
		hash_instructions_sysvar_excluding_ix_data(bad_offset_account, 0, 0, 0),
		Err(ProgramError::InvalidInstructionData)
	);

	// Instruction header truncated before data_len.
	let mut trunc_ix = Vec::new();
	trunc_ix.extend_from_slice(&1u16.to_le_bytes()); // num_instructions = 1
	trunc_ix.extend_from_slice(&4u16.to_le_bytes()); // ix 0 starts at 4
	trunc_ix.extend_from_slice(&0u16.to_le_bytes()); // num_accounts = 0
	trunc_ix.extend_from_slice(&[0u8; 10]); // truncated program_id (missing 22 bytes + data_len)
	let trunc_ix_builder = AccountBuilder::sysvar(trunc_ix);
	let mut trunc_ix_input = unsafe { create_sysvar_input(&trunc_ix_builder, &[]) };
	let mut trunc_ix_accounts = [UNINIT];
	let trunc_ix_account =
		unsafe { deserialize_input(&mut trunc_ix_input, &mut trunc_ix_accounts) };
	assert_eq!(
		hash_instructions_sysvar_excluding_ix_data(trunc_ix_account, 0, 0, 0),
		Err(ProgramError::InvalidInstructionData)
	);

	// Declared data_len overflows into / past the trailing 2-byte current_index.
	let mut overlong_data = build_sysvar_data(&[FakeInstruction::with_data(PROGRAM_A, &[1, 2])], 0);
	// Data length field sits at: 2 (num_ix) + 2 (offset[0]) + 2 (num_accts) + 32 (program_id) = 38.
	overlong_data[38..40].copy_from_slice(&4u16.to_le_bytes());
	let overlong_builder = AccountBuilder::sysvar(overlong_data);
	let mut overlong_input = unsafe { create_sysvar_input(&overlong_builder, &[]) };
	let mut overlong_accounts = [UNINIT];
	let overlong_account =
		unsafe { deserialize_input(&mut overlong_input, &mut overlong_accounts) };
	assert_eq!(
		hash_instructions_sysvar_excluding_ix_data(overlong_account, 0, 0, 0),
		Err(ProgramError::InvalidInstructionData)
	);
}
