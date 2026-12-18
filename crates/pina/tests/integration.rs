//! Integration tests for pina framework.
//!
//! These tests exercise full program flows using pina's traits and macros,
//! covering account lifecycle, multi-instruction flows, error handling, and
//! CPI-related operations.
//!
//! Since `mollusk-svm` requires compiled ELF binaries and cannot test native
//! Rust functions directly, these tests construct raw account memory buffers
//! that mimic the SVM input format and use `pinocchio::entrypoint::deserialize`
//! to create `AccountView` instances. This allows testing the pina framework's
//! processing logic natively, including validation chains, account
//! deserialization, discriminator checks, and state management.

#![allow(unsafe_code, dead_code)]

use core::alloc::Layout;
use core::mem::MaybeUninit;
use core::ptr::copy_nonoverlapping;
use std::alloc::alloc;
use std::alloc::dealloc;
use std::vec;
use std::vec::Vec;

use pina::*;
use pinocchio::account::MAX_PERMITTED_DATA_INCREASE;

// ---------------------------------------------------------------------------
// Program and discriminator definitions for the test program
// ---------------------------------------------------------------------------

// A fake program ID for our test program.
const TEST_PROGRAM_ID: Address = address!("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS");

/// Instruction discriminator for the test program.
#[discriminator(crate = ::pina)]
#[derive(Debug)]
pub enum TestInstruction {
	Initialize = 0,
	Update = 1,
	Close = 2,
}

/// Account discriminator for the test program.
#[discriminator(crate = ::pina)]
pub enum TestAccountType {
	TestState = 1,
}

/// On-chain state for the test program.
///
/// Layout (12 bytes total):
/// | offset | size | field         |
/// |--------|------|---------------|
/// | 0      | 1    | discriminator |
/// | 1      | 1    | bump          |
/// | 2      | 2    | padding       |
/// | 4      | 8    | value (PodU64)|
#[account(crate = ::pina, discriminator = TestAccountType)]
pub struct TestState {
	pub bump: u8,
	pub _padding: u8,
	pub _padding2: u8,
	pub value: u64,
}

/// Instruction data for Initialize.
#[instruction(crate = ::pina, discriminator = TestInstruction, variant = Initialize)]
pub struct InitializeInstr {
	pub bump: u8,
	pub initial_value: u64,
}

/// Instruction data for Update.
#[instruction(crate = ::pina, discriminator = TestInstruction, variant = Update)]
pub struct UpdateInstr {
	pub new_value: u64,
}

/// Instruction data for Close (no extra fields).
#[instruction(crate = ::pina, discriminator = TestInstruction, variant = Close)]
pub struct CloseInstr {}

/// Accounts for Initialize.
#[derive(Accounts, Debug)]
#[pina(crate = pina)]
pub struct InitializeAccounts<'a> {
	pub authority: &'a AccountView,
	pub state_account: &'a mut AccountView,
	pub system_program: &'a AccountView,
}

/// Accounts for Update.
#[derive(Accounts, Debug)]
#[pina(crate = pina)]
pub struct UpdateAccounts<'a> {
	pub authority: &'a AccountView,
	pub state_account: &'a mut AccountView,
}

/// Accounts for Close.
#[derive(Accounts, Debug)]
#[pina(crate = pina)]
pub struct CloseAccounts<'a> {
	pub authority: &'a mut AccountView,
	pub state_account: &'a mut AccountView,
}

// ---------------------------------------------------------------------------
// Instruction processors
// ---------------------------------------------------------------------------

impl<'a> ProcessAccountInfos<'a> for InitializeAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = InitializeInstr::try_from_bytes(data)?;

		// Validate accounts.
		self.authority.assert_signer()?;
		self.state_account.assert_writable()?;
		self.system_program.assert_address(&system::ID)?;

		let mut account_data = self.state_account.try_borrow_mut()?;
		TestState::initialize(&mut account_data, |state| {
			state.bump = args.bump;
			state.value = args.initial_value;
			Ok(())
		})?;

		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for UpdateAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = UpdateInstr::try_from_bytes(data)?;

		// Validate accounts.
		self.authority.assert_signer()?;
		self.state_account.assert_not_empty()?.assert_writable()?;

		// Update state.
		let mut state = self
			.state_account
			.as_account_mut::<TestState>(&TEST_PROGRAM_ID)?;
		state.value = args.new_value;

		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for CloseAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = CloseInstr::try_from_bytes(data)?;

		// Validate accounts.
		self.authority.assert_signer()?.assert_writable()?;
		self.state_account
			.assert_not_empty()?
			.assert_writable()?
			.assert_type::<TestState>(&TEST_PROGRAM_ID)?;

		// Zero the raw account storage before transferring its lamports. Typed
		// views intentionally cannot expose the complete backing allocation.
		self.state_account.try_borrow_mut()?.fill(0);

		// Transfer lamports back to authority (simulated via direct lamport
		// manipulation).
		let lamports = self.state_account.lamports();
		self.state_account
			.send_owned(&TEST_PROGRAM_ID, lamports, self.authority)?;

		Ok(())
	}
}

/// Top-level instruction dispatch.
fn process_instruction(
	program_id: &Address,
	accounts: &mut [AccountView],
	data: &[u8],
) -> ProgramResult {
	let instruction: TestInstruction = parse_instruction(program_id, &TEST_PROGRAM_ID, data)?;

	match instruction {
		TestInstruction::Initialize => {
			InitializeAccounts::try_from((program_id, accounts))?.process(data)
		}
		TestInstruction::Update => UpdateAccounts::try_from((program_id, accounts))?.process(data),
		TestInstruction::Close => CloseAccounts::try_from((program_id, accounts))?.process(data),
	}
}

// ---------------------------------------------------------------------------
// Test helpers — memory layout for creating AccountView instances
// ---------------------------------------------------------------------------

/// `assert_eq(core::mem::align_of::<u128>(), 8)` is true for BPF but not
/// for some host machines.
const BPF_ALIGN_OF_U128: usize = 8;
/// An uninitialized account view.
const UNINIT: MaybeUninit<AccountView> = MaybeUninit::<AccountView>::uninit();
/// The "static" size of an account in the input buffer (header + max data
/// increase).
const STATIC_ACCOUNT_DATA: usize = 88 + MAX_PERMITTED_DATA_INCREASE;

/// Builder for individual accounts in the test input buffer.
struct AccountBuilder {
	address: Address,
	owner: Address,
	lamports: u64,
	data: Vec<u8>,
	is_signer: bool,
	is_writable: bool,
	executable: bool,
}

impl AccountBuilder {
	fn new() -> Self {
		Self {
			address: Address::default(),
			owner: Address::default(),
			lamports: 0,
			data: Vec::new(),
			is_signer: false,
			is_writable: false,
			executable: false,
		}
	}

	fn address(mut self, address: Address) -> Self {
		self.address = address;
		self
	}

	fn owner(mut self, owner: Address) -> Self {
		self.owner = owner;
		self
	}

	fn lamports(mut self, lamports: u64) -> Self {
		self.lamports = lamports;
		self
	}

	fn data(mut self, data: &[u8]) -> Self {
		self.data = data.to_vec();
		self
	}

	fn is_signer(mut self, is_signer: bool) -> Self {
		self.is_signer = is_signer;
		self
	}

	fn is_writable(mut self, is_writable: bool) -> Self {
		self.is_writable = is_writable;
		self
	}

	fn executable(mut self, executable: bool) -> Self {
		self.executable = executable;
		self
	}
}

/// Struct representing a memory region with a specific alignment.
struct AlignedMemory {
	ptr: *mut u8,
	layout: Layout,
}

impl AlignedMemory {
	fn new(len: usize) -> Self {
		let layout = Layout::from_size_align(len, BPF_ALIGN_OF_U128)
			.unwrap_or_else(|e| panic!("invalid layout: {e:?}"));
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
		unsafe {
			dealloc(self.ptr, self.layout);
		}
	}
}

/// Compute the exact buffer size needed for a given set of accounts and
/// instruction data, following the SVM loader input format.
fn compute_input_size(accounts: &[AccountBuilder], instruction_data: &[u8]) -> usize {
	let mut size = size_of::<u64>(); // number of accounts

	for builder in accounts {
		let data_len = builder.data.len();
		let account_buf_size = STATIC_ACCOUNT_DATA + size_of::<u64>();
		size += account_buf_size;
		// Alignment padding based on data_len.
		let padding = (data_len + (BPF_ALIGN_OF_U128 - 1)) & !(BPF_ALIGN_OF_U128 - 1);
		size += padding;
	}

	size += size_of::<u64>(); // instruction data length
	size += instruction_data.len(); // instruction data
	size += 32; // program ID

	size
}

/// Creates a serialized input buffer with custom accounts and instruction data.
///
/// This mimics the SVM loader input format exactly as `pinocchio::entrypoint::deserialize`
/// expects. Each account occupies:
///
///   `STATIC_ACCOUNT_DATA + size_of::<u64>()` bytes for the header + spare + rent epoch,
///   followed by `align8(data_len)` bytes of alignment padding.
///
/// The RuntimeAccount header layout (88 bytes):
///   offset 0: borrow_state (NON_DUP_MARKER = 0xFF)
///   offset 1: is_signer
///   offset 2: is_writable
///   offset 3: executable
///   offset 4-7: resize_delta (i32, zeroed)
///   offset 8-39: address (32 bytes)
///   offset 40-71: owner (32 bytes)
///   offset 72-79: lamports (u64 LE)
///   offset 80-87: data_len (u64 LE)
///   offset 88+: account data, then spare space, then rent epoch
///
/// # Safety
///
/// The returned `AlignedMemory` must outlive any `AccountView` created from it.
unsafe fn create_test_input(accounts: &[AccountBuilder], instruction_data: &[u8]) -> AlignedMemory {
	let total_size = compute_input_size(accounts, instruction_data);
	let mut input = AlignedMemory::new(total_size);

	// Number of accounts.
	unsafe {
		input.write(&(accounts.len() as u64).to_le_bytes(), 0);
	}
	let mut offset = size_of::<u64>();

	for builder in accounts {
		let data_len = builder.data.len();

		// The account buffer: RuntimeAccount header (88 bytes) + spare
		// (MAX_PERMITTED_DATA_INCREASE) + rent epoch (8 bytes).
		// The data_len bytes of actual data sit inside the spare area starting at
		// offset 88.
		let account_buf_size = STATIC_ACCOUNT_DATA + size_of::<u64>();
		let mut account_buf = vec![0u8; account_buf_size];

		// RuntimeAccount header fields:
		// borrow_state = NON_DUP_MARKER (not borrowed)
		account_buf[0] = entrypoint::NON_DUP_MARKER;
		// is_signer
		account_buf[1] = u8::from(builder.is_signer);
		// is_writable
		account_buf[2] = u8::from(builder.is_writable);
		// executable
		account_buf[3] = u8::from(builder.executable);
		// resize_delta = 0 (bytes 4-7 already zeroed)
		// address (bytes 8-39)
		account_buf[8..40].copy_from_slice(builder.address.as_ref());
		// owner (bytes 40-71)
		account_buf[40..72].copy_from_slice(builder.owner.as_ref());
		// lamports (bytes 72-79)
		account_buf[72..80].copy_from_slice(&builder.lamports.to_le_bytes());
		// data_len (bytes 80-87)
		account_buf[80..88].copy_from_slice(&(data_len as u64).to_le_bytes());
		// Account data starts at byte 88 within the buffer.
		if !builder.data.is_empty() {
			account_buf[88..88 + data_len].copy_from_slice(&builder.data);
		}

		unsafe {
			input.write(&account_buf, offset);
		}
		offset += account_buf_size;

		// Alignment padding based on data_len (aligns pointer to
		// BPF_ALIGN_OF_U128).
		let padding = (data_len + (BPF_ALIGN_OF_U128 - 1)) & !(BPF_ALIGN_OF_U128 - 1);
		if padding > 0 {
			unsafe {
				input.write(&vec![0u8; padding], offset);
			}
			offset += padding;
		}
	}

	// Instruction data length.
	unsafe {
		input.write(&instruction_data.len().to_le_bytes(), offset);
	}
	offset += size_of::<u64>();
	// Instruction data.
	unsafe {
		input.write(instruction_data, offset);
	}
	offset += instruction_data.len();
	// Program ID.
	unsafe {
		input.write(TEST_PROGRAM_ID.as_ref(), offset);
	}

	input
}

/// Helper to deserialize a test input into AccountViews and instruction data.
///
/// Returns (program_id, count, instruction_data).
///
/// The `accounts` array must be passed in by the caller (stack-allocated in
/// the test function) so that `AccountView` references remain valid for the
/// lifetime of the test. This prevents a use-after-free: if the accounts
/// array were local to this function, the returned `AccountView` slice would
/// point to dead stack memory.
///
/// # Safety
///
/// `input` must be created by `create_test_input` and must outlive any
/// `AccountView` created from it. `accounts` must be stack-allocated in the
/// calling function's frame.
unsafe fn deserialize_test_input<const MAX_ACCOUNTS: usize>(
	input: &mut AlignedMemory,
	accounts: &mut [MaybeUninit<AccountView>; MAX_ACCOUNTS],
) -> (
	&'static Address,
	&'static mut [AccountView],
	&'static [u8],
	usize,
) {
	let (program_id, count, ix_data) =
		unsafe { entrypoint::deserialize::<MAX_ACCOUNTS>(input.as_mut_ptr(), accounts) };
	let accounts: &mut [AccountView] =
		unsafe { core::slice::from_raw_parts_mut(accounts.as_mut_ptr().cast(), count) };
	(program_id, accounts, ix_data, count)
}

/// Create a `TestState` serialized as bytes with proper discriminator.
fn build_test_state_bytes(bump: u8, value: u64) -> Vec<u8> {
	let mut data = vec![0u8; TestState::SIZE];
	TestState::initialize(&mut data, |state| {
		state.bump = bump;
		state.value.set(value);
		Ok(())
	})
	.unwrap_or_else(|error| panic!("state initialization failed: {error:?}"));
	data
}

fn build_initialize_bytes(bump: u8, initial_value: u64) -> Vec<u8> {
	let mut data = vec![0u8; InitializeInstr::SIZE];
	InitializeInstr::initialize(&mut data, |instruction| {
		instruction.bump = bump;
		instruction.initial_value.set(initial_value);
		Ok(())
	})
	.unwrap_or_else(|error| panic!("initialize instruction failed: {error:?}"));
	data
}

fn build_update_bytes(new_value: u64) -> Vec<u8> {
	let mut data = vec![0u8; UpdateInstr::SIZE];
	UpdateInstr::initialize(&mut data, |instruction| {
		instruction.new_value.set(new_value);
		Ok(())
	})
	.unwrap_or_else(|error| panic!("update instruction failed: {error:?}"));
	data
}

fn build_close_bytes() -> Vec<u8> {
	let mut data = vec![0u8; CloseInstr::SIZE];
	CloseInstr::initialize(&mut data, |_| Ok(()))
		.unwrap_or_else(|error| panic!("close instruction failed: {error:?}"));
	data
}

#[cfg(feature = "token")]
fn write_address_bytes(data: &mut [u8], offset: usize, address: &Address) {
	data[offset..offset + ADDRESS_BYTES].copy_from_slice(address.as_ref());
}

#[cfg(feature = "token")]
fn build_token_mint_bytes(decimals: u8, supply: u64) -> Vec<u8> {
	let mut data = vec![0u8; token::state::Mint::LEN];
	data[0] = 1;
	write_address_bytes(&mut data, 4, &system::ID);
	data[36..44].copy_from_slice(&supply.to_le_bytes());
	data[44] = decimals;
	data[45] = 1;
	data[46] = 1;
	write_address_bytes(&mut data, 50, &TEST_PROGRAM_ID);
	data
}

#[cfg(feature = "token")]
fn build_token_account_bytes(mint: &Address, owner: &Address, amount: u64) -> Vec<u8> {
	let mut data = vec![0u8; token::state::TokenAccount::LEN];
	write_address_bytes(&mut data, 0, mint);
	write_address_bytes(&mut data, 32, owner);
	data[64..72].copy_from_slice(&amount.to_le_bytes());
	data[104] = 1;
	data
}

#[cfg(feature = "token")]
fn add_token_2022_account_type(data: &mut Vec<u8>, account_type: token_2022::state::AccountType) {
	const ACCOUNT_TYPE_INDEX: usize = token::state::TokenAccount::LEN;
	data.resize(ACCOUNT_TYPE_INDEX + 1, 0);
	data[ACCOUNT_TYPE_INDEX] = account_type as u8;
}

#[cfg(feature = "token")]
fn add_token_2022_extension(
	data: &mut Vec<u8>,
	extension: token_2022::state::ExtensionType,
	value: &[u8],
) {
	let value_len = u16::try_from(value.len())
		.unwrap_or_else(|error| panic!("extension value is too large: {error}"));
	data.extend_from_slice(&(extension as u16).to_le_bytes());
	data.extend_from_slice(&value_len.to_le_bytes());
	data.extend_from_slice(value);
}

// ---------------------------------------------------------------------------
// Test: Full account lifecycle
// ---------------------------------------------------------------------------

/// Tests the full lifecycle: initialize -> read -> update -> close.
#[test]
fn full_account_lifecycle() {
	let authority_key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let state_key: Address = address!("3Jiy8N6ZGv3ueH9k3svLRaHscmQbE6v7W9FHJaGH2mki");
	let rent_lamports: u64 = 1_000_000;

	// --- Step 1: Initialize ---
	// The state account is pre-created (as if system program CPI already ran)
	// with the correct size and owner, but all data zeroed except discriminator
	// won't be written yet.
	let state_data = vec![0u8; TestState::SIZE];
	let init_bytes = build_initialize_bytes(42, 100);

	let accounts = [
		AccountBuilder::new()
			.address(authority_key)
			.owner(system::ID)
			.lamports(10_000_000)
			.is_signer(true)
			.is_writable(true),
		AccountBuilder::new()
			.address(state_key)
			.owner(TEST_PROGRAM_ID)
			.lamports(rent_lamports)
			.data(&state_data)
			.is_writable(true),
		AccountBuilder::new().address(system::ID).executable(true),
	];

	let mut input = unsafe { create_test_input(&accounts, &init_bytes) };
	let mut accts = [UNINIT; 10];
	let (program_id, account_views, ix_data, _) =
		unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let result = process_instruction(program_id, account_views, ix_data);
	assert!(result.is_ok(), "Initialize should succeed, got: {result:?}");

	// Verify state was written.
	let state = account_views[1]
		.as_account::<TestState>(&TEST_PROGRAM_ID)
		.unwrap_or_else(|e| panic!("failed to read state after init: {e:?}"));
	assert_eq!(state.bump, 42, "bump should be 42");
	assert_eq!(state.value.get(), 100, "initial value should be 100");

	// --- Step 2: Update ---
	// Reuse the same memory (state account now has initialized data).
	let update_bytes = build_update_bytes(999);

	let state_bytes = build_test_state_bytes(42, 100);
	let accounts = [
		AccountBuilder::new()
			.address(authority_key)
			.owner(system::ID)
			.lamports(10_000_000)
			.is_signer(true)
			.is_writable(true),
		AccountBuilder::new()
			.address(state_key)
			.owner(TEST_PROGRAM_ID)
			.lamports(rent_lamports)
			.data(&state_bytes)
			.is_writable(true),
	];

	let mut input = unsafe { create_test_input(&accounts, &update_bytes) };
	let mut accts = [UNINIT; 10];
	let (program_id, account_views, ix_data, _) =
		unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let result = process_instruction(program_id, account_views, ix_data);
	assert!(result.is_ok(), "Update should succeed, got: {result:?}");

	// Verify state was updated.
	let state = account_views[1]
		.as_account::<TestState>(&TEST_PROGRAM_ID)
		.unwrap_or_else(|e| panic!("failed to read state after update: {e:?}"));
	assert_eq!(state.value.get(), 999, "value should be 999");
	assert_eq!(state.bump, 42, "bump should remain 42");

	// --- Step 3: Close ---
	let state_bytes = build_test_state_bytes(42, 999);
	let close_bytes = build_close_bytes();

	let accounts = [
		AccountBuilder::new()
			.address(authority_key)
			.owner(system::ID)
			.lamports(10_000_000)
			.is_signer(true)
			.is_writable(true),
		AccountBuilder::new()
			.address(state_key)
			.owner(TEST_PROGRAM_ID)
			.lamports(rent_lamports)
			.data(&state_bytes)
			.is_writable(true),
	];

	let mut input = unsafe { create_test_input(&accounts, &close_bytes) };
	let mut accts = [UNINIT; 10];
	let (program_id, account_views, ix_data, _) =
		unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let authority_lamports_before = account_views[0].lamports();
	let state_lamports_before = account_views[1].lamports();

	let result = process_instruction(program_id, account_views, ix_data);
	assert!(result.is_ok(), "Close should succeed, got: {result:?}");

	// Verify lamports were returned to authority.
	assert_eq!(
		account_views[0].lamports(),
		authority_lamports_before + state_lamports_before,
		"authority should receive all rent lamports"
	);
	assert_eq!(
		account_views[1].lamports(),
		0,
		"state account should have 0 lamports after close"
	);
}

// ---------------------------------------------------------------------------
// Test: Multi-instruction flow
// ---------------------------------------------------------------------------

/// Tests processing Initialize followed by Update on the same account type,
/// verifying state after each step.
#[test]
fn multi_instruction_flow_initialize_then_update() {
	let authority_key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let state_key: Address = address!("3Jiy8N6ZGv3ueH9k3svLRaHscmQbE6v7W9FHJaGH2mki");

	// --- Initialize with value=50 ---
	let state_data = vec![0u8; TestState::SIZE];
	let init_bytes = build_initialize_bytes(7, 50);

	let accounts = [
		AccountBuilder::new()
			.address(authority_key)
			.owner(system::ID)
			.lamports(5_000_000)
			.is_signer(true)
			.is_writable(true),
		AccountBuilder::new()
			.address(state_key)
			.owner(TEST_PROGRAM_ID)
			.lamports(890_880)
			.data(&state_data)
			.is_writable(true),
		AccountBuilder::new().address(system::ID).executable(true),
	];

	let mut input = unsafe { create_test_input(&accounts, &init_bytes) };
	let mut accts = [UNINIT; 10];
	let (program_id, account_views, ix_data, _) =
		unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let result = process_instruction(program_id, account_views, ix_data);
	assert!(result.is_ok(), "Initialize failed: {result:?}");

	// Verify initial state.
	let state = account_views[1]
		.as_account::<TestState>(&TEST_PROGRAM_ID)
		.unwrap_or_else(|e| panic!("read failed: {e:?}"));
	assert_eq!(state.value.get(), 50);
	assert_eq!(state.bump, 7);

	// --- Update to value=200 ---
	let state_bytes = build_test_state_bytes(7, 50);
	let update_bytes = build_update_bytes(200);

	let accounts = [
		AccountBuilder::new()
			.address(authority_key)
			.owner(system::ID)
			.lamports(5_000_000)
			.is_signer(true)
			.is_writable(true),
		AccountBuilder::new()
			.address(state_key)
			.owner(TEST_PROGRAM_ID)
			.lamports(890_880)
			.data(&state_bytes)
			.is_writable(true),
	];

	let mut input = unsafe { create_test_input(&accounts, &update_bytes) };
	let mut accts = [UNINIT; 10];
	let (program_id, account_views, ix_data, _) =
		unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let result = process_instruction(program_id, account_views, ix_data);
	assert!(result.is_ok(), "Update failed: {result:?}");

	let state = account_views[1]
		.as_account::<TestState>(&TEST_PROGRAM_ID)
		.unwrap_or_else(|e| panic!("read failed: {e:?}"));
	assert_eq!(state.value.get(), 200);
	assert_eq!(state.bump, 7, "bump should be preserved across update");
}

/// Tests multiple sequential updates.
#[test]
fn multi_update_flow() {
	let authority_key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let state_key: Address = address!("3Jiy8N6ZGv3ueH9k3svLRaHscmQbE6v7W9FHJaGH2mki");

	let mut current_value: u64 = 10;

	for new_value in [20u64, 30, 40, 50, u64::MAX] {
		let state_bytes = build_test_state_bytes(1, current_value);
		let update_bytes = build_update_bytes(new_value);

		let accounts = [
			AccountBuilder::new()
				.address(authority_key)
				.owner(system::ID)
				.lamports(5_000_000)
				.is_signer(true)
				.is_writable(true),
			AccountBuilder::new()
				.address(state_key)
				.owner(TEST_PROGRAM_ID)
				.lamports(890_880)
				.data(&state_bytes)
				.is_writable(true),
		];

		let mut input = unsafe { create_test_input(&accounts, &update_bytes) };
		let mut accts = [UNINIT; 10];
		let (program_id, account_views, ix_data, _) =
			unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

		let result = process_instruction(program_id, account_views, ix_data);
		assert!(result.is_ok(), "Update to {new_value} failed: {result:?}");

		let state = account_views[1]
			.as_account::<TestState>(&TEST_PROGRAM_ID)
			.unwrap_or_else(|e| panic!("read failed: {e:?}"));
		assert_eq!(state.value.get(), new_value, "value should be {new_value}");

		current_value = new_value;
	}
}

// ---------------------------------------------------------------------------
// Test: Error handling
// ---------------------------------------------------------------------------

/// Tests that a missing signer is rejected.
#[test]
fn error_missing_signer_rejected() {
	let authority_key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let state_key: Address = address!("3Jiy8N6ZGv3ueH9k3svLRaHscmQbE6v7W9FHJaGH2mki");

	let state_data = vec![0u8; TestState::SIZE];
	let init_bytes = build_initialize_bytes(1, 0);

	// Authority is NOT a signer.
	let accounts = [
		AccountBuilder::new()
			.address(authority_key)
			.owner(system::ID)
			.lamports(5_000_000)
			.is_signer(false) // <-- not a signer
			.is_writable(true),
		AccountBuilder::new()
			.address(state_key)
			.owner(TEST_PROGRAM_ID)
			.lamports(890_880)
			.data(&state_data)
			.is_writable(true),
		AccountBuilder::new().address(system::ID).executable(true),
	];

	let mut input = unsafe { create_test_input(&accounts, &init_bytes) };
	let mut accts = [UNINIT; 10];
	let (program_id, account_views, ix_data, _) =
		unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let result = process_instruction(program_id, account_views, ix_data);
	assert!(result.is_err(), "should fail without signer");
	assert_eq!(
		result.unwrap_err(),
		ProgramError::MissingRequiredSignature,
		"error should be MissingRequiredSignature"
	);
}

/// Tests that wrong program owner is rejected.
#[test]
fn error_wrong_program_owner_rejected() {
	let authority_key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let state_key: Address = address!("3Jiy8N6ZGv3ueH9k3svLRaHscmQbE6v7W9FHJaGH2mki");

	let state_bytes = build_test_state_bytes(1, 100);
	let update_bytes = build_update_bytes(200);

	// Wrong owner — system::ID instead of TEST_PROGRAM_ID.
	let wrong_owner = system::ID;

	let accounts = [
		AccountBuilder::new()
			.address(authority_key)
			.owner(system::ID)
			.lamports(5_000_000)
			.is_signer(true)
			.is_writable(true),
		AccountBuilder::new()
			.address(state_key)
			.owner(wrong_owner) // <-- wrong owner
			.lamports(890_880)
			.data(&state_bytes)
			.is_writable(true),
	];

	let mut input = unsafe { create_test_input(&accounts, &update_bytes) };
	let mut accts = [UNINIT; 10];
	let (program_id, account_views, ix_data, _) =
		unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let result = process_instruction(program_id, account_views, ix_data);
	assert!(result.is_err(), "should fail with wrong owner");
	assert_eq!(
		result.unwrap_err(),
		ProgramError::InvalidAccountOwner,
		"error should be InvalidAccountOwner"
	);
}

/// Tests that discriminator mismatch is rejected during `assert_type`.
#[test]
fn error_discriminator_mismatch_rejected() {
	let authority_key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let state_key: Address = address!("3Jiy8N6ZGv3ueH9k3svLRaHscmQbE6v7W9FHJaGH2mki");

	// Wrong discriminator — first byte is 99 instead of
	// TestAccountType::TestState.
	let mut bad_data = vec![0u8; TestState::SIZE];
	bad_data[0] = 99; // Wrong discriminator.

	let update_bytes = build_update_bytes(200);

	let accounts = [
		AccountBuilder::new()
			.address(authority_key)
			.owner(system::ID)
			.lamports(5_000_000)
			.is_signer(true)
			.is_writable(true),
		AccountBuilder::new()
			.address(state_key)
			.owner(TEST_PROGRAM_ID)
			.lamports(890_880)
			.data(&bad_data)
			.is_writable(true),
	];

	let mut input = unsafe { create_test_input(&accounts, &update_bytes) };
	let mut accts = [UNINIT; 10];
	let (program_id, account_views, ix_data, _) =
		unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let result = process_instruction(program_id, account_views, ix_data);
	assert!(result.is_err(), "should fail with discriminator mismatch");
	// A discriminator mismatch reaching a program's account load keeps the
	// framework's combined error. The size/discriminator split lives in the
	// generated reader and in `as_account`'s own size check, which run ahead of
	// this path and are where a caller observes the two failures separately.
	assert_eq!(
		result.unwrap_err(),
		ProgramError::InvalidAccountData,
		"a discriminator mismatch reaches the program as the combined account error"
	);
}

/// Tests that data length mismatch is rejected.
#[test]
fn error_data_length_mismatch_rejected() {
	let authority_key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let state_key: Address = address!("3Jiy8N6ZGv3ueH9k3svLRaHscmQbE6v7W9FHJaGH2mki");

	// Data is too short — only 5 bytes when TestState needs
	// TestState::SIZE.
	let short_data = vec![TestAccountType::TestState as u8, 0, 0, 0, 0];

	let update_bytes = build_update_bytes(200);

	let accounts = [
		AccountBuilder::new()
			.address(authority_key)
			.owner(system::ID)
			.lamports(5_000_000)
			.is_signer(true)
			.is_writable(true),
		AccountBuilder::new()
			.address(state_key)
			.owner(TEST_PROGRAM_ID)
			.lamports(890_880)
			.data(&short_data)
			.is_writable(true),
	];

	let mut input = unsafe { create_test_input(&accounts, &update_bytes) };
	let mut accts = [UNINIT; 10];
	let (program_id, account_views, ix_data, _) =
		unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let result = process_instruction(program_id, account_views, ix_data);
	assert!(result.is_err(), "should fail with data length mismatch");
	assert_eq!(
		result.unwrap_err(),
		PinaProgramError::InvalidAccountSize.into(),
		"typed loading should report the fixed-account size mismatch"
	);
}

/// Tests that an invalid instruction discriminator is rejected.
#[test]
fn error_invalid_instruction_discriminator() {
	let authority_key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let state_key: Address = address!("3Jiy8N6ZGv3ueH9k3svLRaHscmQbE6v7W9FHJaGH2mki");

	// Invalid instruction discriminator byte.
	let bad_ix_data = [99u8, 0, 0, 0, 0, 0, 0, 0, 0, 0];

	let accounts = [
		AccountBuilder::new()
			.address(authority_key)
			.owner(system::ID)
			.lamports(5_000_000)
			.is_signer(true)
			.is_writable(true),
		AccountBuilder::new()
			.address(state_key)
			.owner(TEST_PROGRAM_ID)
			.lamports(890_880)
			.is_writable(true),
	];

	let mut input = unsafe { create_test_input(&accounts, &bad_ix_data) };
	let mut accts = [UNINIT; 10];
	let (program_id, account_views, ix_data, _) =
		unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let result = process_instruction(program_id, account_views, ix_data);
	assert!(result.is_err(), "should fail with invalid discriminator");
	assert_eq!(
		result.unwrap_err(),
		ProgramError::InvalidInstructionData,
		"error should be InvalidInstructionData"
	);
}

/// Tests that an empty instruction data is rejected.
#[test]
fn error_empty_instruction_data() {
	let authority_key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");

	let accounts = [AccountBuilder::new()
		.address(authority_key)
		.owner(system::ID)
		.lamports(5_000_000)
		.is_signer(true)
		.is_writable(true)];

	let mut input = unsafe { create_test_input(&accounts, &[]) };
	let mut accts = [UNINIT; 10];
	let (program_id, account_views, ix_data, _) =
		unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let result = process_instruction(program_id, account_views, ix_data);
	assert!(result.is_err(), "should fail with empty data");
	assert_eq!(
		result.unwrap_err(),
		ProgramError::InvalidInstructionData,
		"error should be InvalidInstructionData for empty data"
	);
}

/// Tests that wrong program ID is rejected.
#[test]
fn error_wrong_program_id() {
	let authority_key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let wrong_program_id = system::ID;

	let init_bytes = build_initialize_bytes(1, 0);

	let accounts = [AccountBuilder::new()
		.address(authority_key)
		.owner(system::ID)
		.lamports(5_000_000)
		.is_signer(true)
		.is_writable(true)];

	// Process with wrong program ID.
	let result =
		parse_instruction::<TestInstruction>(&wrong_program_id, &TEST_PROGRAM_ID, &init_bytes);
	assert!(result.is_err(), "should fail with wrong program ID");
	assert_eq!(
		result.unwrap_err(),
		ProgramError::IncorrectProgramId,
		"error should be IncorrectProgramId"
	);
	drop(accounts);
}

/// Tests that not enough accounts is rejected.
#[test]
fn error_not_enough_accounts() {
	let authority_key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");

	let init_bytes = build_initialize_bytes(1, 0);

	// Only 1 account, but Initialize needs 3.
	let accounts = [AccountBuilder::new()
		.address(authority_key)
		.owner(system::ID)
		.lamports(5_000_000)
		.is_signer(true)
		.is_writable(true)];

	let mut input = unsafe { create_test_input(&accounts, &init_bytes) };
	let mut accts = [UNINIT; 10];
	let (program_id, account_views, ix_data, _) =
		unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let result = process_instruction(program_id, account_views, ix_data);
	assert!(result.is_err(), "should fail with not enough accounts");
	assert_eq!(
		result.unwrap_err(),
		ProgramError::NotEnoughAccountKeys,
		"error should be NotEnoughAccountKeys"
	);
}

/// Tests that non-writable state account is rejected during update.
#[test]
fn error_non_writable_rejected() {
	let authority_key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let state_key: Address = address!("3Jiy8N6ZGv3ueH9k3svLRaHscmQbE6v7W9FHJaGH2mki");

	let state_bytes = build_test_state_bytes(1, 100);
	let update_bytes = build_update_bytes(200);

	// State account is NOT writable.
	let accounts = [
		AccountBuilder::new()
			.address(authority_key)
			.owner(system::ID)
			.lamports(5_000_000)
			.is_signer(true)
			.is_writable(true),
		AccountBuilder::new()
			.address(state_key)
			.owner(TEST_PROGRAM_ID)
			.lamports(890_880)
			.data(&state_bytes)
			.is_writable(false), // <-- not writable
	];

	let mut input = unsafe { create_test_input(&accounts, &update_bytes) };
	let mut accts = [UNINIT; 10];
	let (program_id, account_views, ix_data, _) =
		unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let result = process_instruction(program_id, account_views, ix_data);
	assert!(result.is_err(), "should fail with non-writable account");
	assert_eq!(
		result.unwrap_err(),
		ProgramError::InvalidAccountData,
		"error should be InvalidAccountData for non-writable"
	);
}

/// Tests that operating on an empty account (uninitialized) is rejected by
/// assert_not_empty.
#[test]
fn error_empty_account_rejected_for_update() {
	let authority_key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let state_key: Address = address!("3Jiy8N6ZGv3ueH9k3svLRaHscmQbE6v7W9FHJaGH2mki");

	let update_bytes = build_update_bytes(200);

	// Account has no data — it's empty.
	let accounts = [
		AccountBuilder::new()
			.address(authority_key)
			.owner(system::ID)
			.lamports(5_000_000)
			.is_signer(true)
			.is_writable(true),
		AccountBuilder::new()
			.address(state_key)
			.owner(TEST_PROGRAM_ID)
			.lamports(0)
			.is_writable(true),
	];

	let mut input = unsafe { create_test_input(&accounts, &update_bytes) };
	let mut accts = [UNINIT; 10];
	let (program_id, account_views, ix_data, _) =
		unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let result = process_instruction(program_id, account_views, ix_data);
	assert!(result.is_err(), "should fail on empty account");
	assert_eq!(
		result.unwrap_err(),
		ProgramError::UninitializedAccount,
		"error should be UninitializedAccount for empty account"
	);
}

// ---------------------------------------------------------------------------
// Test: CPI helpers (system_program transfer simulation)
// ---------------------------------------------------------------------------

/// Tests the lamport transfer trait (`send_owned`) on AccountView: debit
/// sender, credit recipient.
#[test]
fn lamport_transfer_send_owned() {
	let sender_key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let recipient_key: Address = address!("3Jiy8N6ZGv3ueH9k3svLRaHscmQbE6v7W9FHJaGH2mki");

	let accounts = [
		AccountBuilder::new()
			.address(sender_key)
			.owner(TEST_PROGRAM_ID) // Must be owned by program to send
			.lamports(1_000_000)
			.is_writable(true),
		AccountBuilder::new()
			.address(recipient_key)
			.owner(TEST_PROGRAM_ID)
			.lamports(500_000)
			.is_writable(true),
	];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };
	let (sender_accounts, recipient_accounts) = account_views.split_at_mut(1);
	let sender = &mut sender_accounts[0];
	let recipient = &mut recipient_accounts[0];

	// Transfer 300_000 lamports from sender to recipient.
	let result = sender.send_owned(&TEST_PROGRAM_ID, 300_000, recipient);
	assert!(result.is_ok(), "send should succeed: {result:?}");

	assert_eq!(sender.lamports(), 700_000, "sender should have 700_000");
	assert_eq!(
		recipient.lamports(),
		800_000,
		"recipient should have 800_000"
	);
}

/// Tests that sending more lamports than available fails with
/// InsufficientFunds.
#[test]
fn lamport_transfer_insufficient_funds() {
	let sender_key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let recipient_key: Address = address!("3Jiy8N6ZGv3ueH9k3svLRaHscmQbE6v7W9FHJaGH2mki");

	let accounts = [
		AccountBuilder::new()
			.address(sender_key)
			.owner(TEST_PROGRAM_ID)
			.lamports(100)
			.is_writable(true),
		AccountBuilder::new()
			.address(recipient_key)
			.owner(TEST_PROGRAM_ID)
			.lamports(0)
			.is_writable(true),
	];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };
	let (sender_accounts, recipient_accounts) = account_views.split_at_mut(1);
	let sender = &mut sender_accounts[0];
	let recipient = &mut recipient_accounts[0];

	let result = sender.send_owned(&TEST_PROGRAM_ID, 101, recipient);
	assert!(result.is_err(), "should fail with insufficient funds");
	assert_eq!(
		result.unwrap_err(),
		ProgramError::InsufficientFunds,
		"error should be InsufficientFunds"
	);

	// Balances should be unchanged.
	assert_eq!(sender.lamports(), 100);
	assert_eq!(recipient.lamports(), 0);
}

/// Tests that sending to the same account fails with InvalidArgument.
#[test]
fn lamport_transfer_same_account_rejected() {
	let key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");

	let accounts = [AccountBuilder::new()
		.address(key)
		.owner(TEST_PROGRAM_ID)
		.lamports(1_000)
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };
	let mut sender = account_views[0];
	let mut recipient = account_views[0];

	let result = sender.send_owned(&TEST_PROGRAM_ID, 500, &mut recipient);
	assert!(result.is_err(), "should fail sending to self");
	assert_eq!(
		result.unwrap_err(),
		ProgramError::InvalidArgument,
		"error should be InvalidArgument for same account"
	);
}

/// Tests `close_with_recipient`: zero lamports and close the account view.
#[test]
fn close_account_with_recipient() {
	let account_key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let recipient_key: Address = address!("3Jiy8N6ZGv3ueH9k3svLRaHscmQbE6v7W9FHJaGH2mki");

	let state_data = build_test_state_bytes(1, 42);

	let accounts = [
		AccountBuilder::new()
			.address(account_key)
			.owner(TEST_PROGRAM_ID)
			.lamports(1_000_000)
			.data(&state_data)
			.is_writable(true),
		AccountBuilder::new()
			.address(recipient_key)
			.owner(system::ID)
			.lamports(500_000)
			.is_writable(true),
	];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };
	let (closed_accounts, recipient_accounts) = account_views.split_at_mut(1);
	let closed_account = &mut closed_accounts[0];
	let recipient = &mut recipient_accounts[0];

	let result = closed_account.close_with_recipient(&TEST_PROGRAM_ID, recipient);
	assert!(result.is_ok(), "close should succeed: {result:?}");

	assert_eq!(
		closed_account.lamports(),
		0,
		"closed account should have 0 lamports"
	);
	assert_eq!(
		recipient.lamports(),
		1_500_000,
		"recipient should have 1_500_000 lamports"
	);
}

#[test]
fn close_account_zeroed_clears_source_bytes_before_close() {
	let account_key: Address = address!("2Eg4H7V2Cd9uBSXreMKe1KjEo9e4NMpM4GZpsLtkj6pp");
	let recipient_key: Address = address!("9Z6iYoJ1E9nQ7h6nC3ieUzYDRKsAqPPYUajF2iGaGLjm");
	let state_data = build_test_state_bytes(9, 99);

	let accounts = [
		AccountBuilder::new()
			.address(account_key)
			.owner(TEST_PROGRAM_ID)
			.lamports(600_000)
			.data(&state_data)
			.is_writable(true),
		AccountBuilder::new()
			.address(recipient_key)
			.owner(system::ID)
			.lamports(400_000)
			.is_writable(true),
	];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };
	let (closed_accounts, recipient_accounts) = account_views.split_at_mut(1);
	let closed_account = &mut closed_accounts[0];
	let recipient = &mut recipient_accounts[0];
	let source_len = closed_account.data_len();
	let source_ptr = closed_account.data_ptr();

	let result = closed_account.close_account_zeroed(&TEST_PROGRAM_ID, recipient);
	assert!(result.is_ok(), "close should succeed: {result:?}");

	let source_bytes = unsafe {
		// SAFETY: the serialized test input buffer remains allocated for the
		// duration of this test, and the helper only zeroes the account bytes
		// before closing the account metadata.
		core::slice::from_raw_parts(source_ptr, source_len)
	};

	assert!(
		source_bytes.iter().all(|byte| *byte == 0),
		"source bytes should be zeroed before close"
	);
	assert_eq!(closed_account.lamports(), 0);
	assert_eq!(closed_account.data_len(), 0);
	assert_eq!(recipient.lamports(), 1_000_000);
}

/// The separate zeroing step that `require_zeroed_before_close` accepts and
/// recommends before a non-zeroing close, written exactly as its help text
/// spells it.
fn close_after_zero_fill(account: &mut AccountView, recipient: &mut AccountView) -> ProgramResult {
	account.try_borrow_mut()?.fill(0);
	account.close_with_recipient(&TEST_PROGRAM_ID, recipient)
}

#[test]
fn zero_fill_then_close_with_recipient_clears_source_bytes() {
	let account_key: Address = address!("2Eg4H7V2Cd9uBSXreMKe1KjEo9e4NMpM4GZpsLtkj6pp");
	let recipient_key: Address = address!("9Z6iYoJ1E9nQ7h6nC3ieUzYDRKsAqPPYUajF2iGaGLjm");
	let state_data = build_test_state_bytes(9, 99);

	let accounts = [
		AccountBuilder::new()
			.address(account_key)
			.owner(TEST_PROGRAM_ID)
			.lamports(600_000)
			.data(&state_data)
			.is_writable(true),
		AccountBuilder::new()
			.address(recipient_key)
			.owner(system::ID)
			.lamports(400_000)
			.is_writable(true),
	];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };
	let (closed_accounts, recipient_accounts) = account_views.split_at_mut(1);
	let closed_account = &mut closed_accounts[0];
	let recipient = &mut recipient_accounts[0];
	let source_len = closed_account.data_len();
	let source_ptr = closed_account.data_ptr();

	let result = close_after_zero_fill(closed_account, recipient);
	assert!(result.is_ok(), "close should succeed: {result:?}");

	let source_bytes = unsafe {
		// SAFETY: the serialized test input buffer remains allocated for the
		// duration of this test, and closing only rewrites the account metadata.
		core::slice::from_raw_parts(source_ptr, source_len)
	};

	assert!(
		source_bytes.iter().all(|byte| *byte == 0),
		"source bytes should be zeroed before close"
	);
	assert_eq!(closed_account.lamports(), 0);
	assert_eq!(closed_account.data_len(), 0);
	assert_eq!(recipient.lamports(), 1_000_000);
}

// ---------------------------------------------------------------------------
// Test: AccountView validation chain
// ---------------------------------------------------------------------------

/// Tests various validation chains on AccountView.
#[test]
fn account_view_validation_chain() {
	let key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let state_bytes = build_test_state_bytes(5, 77);

	let accounts = [AccountBuilder::new()
		.address(key)
		.owner(TEST_PROGRAM_ID)
		.lamports(1_000_000)
		.data(&state_bytes)
		.is_signer(true)
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let account = &account_views[0];

	// Chain of successful assertions.
	let result = account
		.assert_signer()
		.and_then(|a| a.assert_writable())
		.and_then(|a| a.assert_not_empty())
		.and_then(|a| a.assert_owner(&TEST_PROGRAM_ID))
		.and_then(|a| a.assert_address(&key))
		.and_then(|a| a.assert_data_len(TestState::SIZE))
		.and_then(|a| a.assert_type::<TestState>(&TEST_PROGRAM_ID));

	assert!(
		result.is_ok(),
		"validation chain should succeed: {result:?}"
	);
}

/// Tests that validation chain short-circuits on first failure.
#[test]
fn account_view_validation_chain_short_circuits() {
	let key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let state_bytes = build_test_state_bytes(5, 77);

	// Account is NOT a signer.
	let accounts = [AccountBuilder::new()
		.address(key)
		.owner(TEST_PROGRAM_ID)
		.lamports(1_000_000)
		.data(&state_bytes)
		.is_signer(false) // <-- not a signer
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let account = &account_views[0];

	// Should fail at assert_signer, never reaching later assertions.
	let result = account
		.assert_signer()
		.and_then(|a| a.assert_writable())
		.and_then(|a| a.assert_owner(&TEST_PROGRAM_ID));

	assert!(result.is_err());
	assert_eq!(result.unwrap_err(), ProgramError::MissingRequiredSignature);
}

// ---------------------------------------------------------------------------
// Test: Account deserialization round-trips
// ---------------------------------------------------------------------------

/// Tests that account data can be written and read back through AccountView.
#[test]
fn account_data_roundtrip_through_account_view() {
	let key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let state_data = vec![0u8; TestState::SIZE];

	let accounts = [AccountBuilder::new()
		.address(key)
		.owner(TEST_PROGRAM_ID)
		.lamports(1_000_000)
		.data(&state_data)
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	// Write state directly to the raw account bytes (simulates initialization
	// of a freshly created account with zeroed data).
	{
		let mut account_data = account_views[0]
			.try_borrow_mut()
			.unwrap_or_else(|e| panic!("borrow failed: {e:?}"));
		TestState::initialize(&mut account_data, |state| {
			state.bump = 123;
			state.value.set(u64::MAX);
			Ok(())
		})
		.unwrap_or_else(|e| panic!("initialization failed: {e:?}"));
	}

	// Read state back via as_account (discriminator is now valid).
	let state = account_views[0]
		.as_account::<TestState>(&TEST_PROGRAM_ID)
		.unwrap_or_else(|e| panic!("read failed: {e:?}"));
	assert_eq!(state.bump, 123);
	assert_eq!(state.value.get(), u64::MAX);
}

/// Tests that modifying state through as_account_mut persists.
#[test]
fn account_data_mutation_persists() {
	let key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let state_bytes = build_test_state_bytes(10, 500);

	let accounts = [AccountBuilder::new()
		.address(key)
		.owner(TEST_PROGRAM_ID)
		.lamports(1_000_000)
		.data(&state_bytes)
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	// Mutate value.
	{
		let mut state = account_views[0]
			.as_account_mut::<TestState>(&TEST_PROGRAM_ID)
			.unwrap_or_else(|e| panic!("write failed: {e:?}"));
		state.value.set(12345);
	}

	// Verify persistence.
	let state = account_views[0]
		.as_account::<TestState>(&TEST_PROGRAM_ID)
		.unwrap_or_else(|e| panic!("read failed: {e:?}"));
	assert_eq!(state.value.get(), 12345);
	assert_eq!(state.bump, 10, "bump should be unchanged");
}

#[test]
fn as_account_mut_rejects_readonly_accounts_without_changing_bytes() {
	let key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let state_bytes = build_test_state_bytes(10, 500);
	let accounts = [AccountBuilder::new()
		.address(key)
		.owner(TEST_PROGRAM_ID)
		.lamports(1_000_000)
		.data(&state_bytes)];
	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let error = account_views[0]
		.as_account_mut::<TestState>(&TEST_PROGRAM_ID)
		.err();

	assert_eq!(error, Some(ProgramError::InvalidAccountData));
	let data = account_views[0]
		.try_borrow()
		.unwrap_or_else(|error| panic!("borrow unchanged account data: {error:?}"));
	assert_eq!(&*data, &state_bytes);
}

/// Tests that as_account keeps the runtime borrow active until drop.
#[test]
fn as_account_keeps_borrow_guard_alive_until_drop() {
	let key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let state_bytes = build_test_state_bytes(7, 900);

	let accounts = [AccountBuilder::new()
		.address(key)
		.owner(TEST_PROGRAM_ID)
		.lamports(1_000_000)
		.data(&state_bytes)
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let account = account_views[0];
	let mut shadow = account_views[0];
	let state = account
		.as_account::<TestState>(&TEST_PROGRAM_ID)
		.unwrap_or_else(|e| panic!("read failed: {e:?}"));

	assert_eq!(state.bump, 7);
	assert!(matches!(
		shadow.try_borrow_mut(),
		Err(ProgramError::AccountBorrowFailed)
	));

	drop(state);

	let borrow = shadow
		.try_borrow_mut()
		.unwrap_or_else(|e| panic!("mutable borrow should succeed after drop: {e:?}"));
	assert_eq!(borrow.len(), TestState::SIZE);
}

/// Tests that as_account_mut blocks overlapping borrows until drop.
#[test]
fn as_account_mut_blocks_overlapping_borrows_until_drop() {
	let key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let state_bytes = build_test_state_bytes(11, 77);

	let accounts = [AccountBuilder::new()
		.address(key)
		.owner(TEST_PROGRAM_ID)
		.lamports(1_000_000)
		.data(&state_bytes)
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let mut account = account_views[0];
	let mut shadow = account_views[0];
	let mut state = account
		.as_account_mut::<TestState>(&TEST_PROGRAM_ID)
		.unwrap_or_else(|e| panic!("write failed: {e:?}"));
	state.value.set(88);

	assert!(matches!(
		shadow.try_borrow(),
		Err(ProgramError::AccountBorrowFailed)
	));
	assert!(matches!(
		shadow.try_borrow_mut(),
		Err(ProgramError::AccountBorrowFailed)
	));

	drop(state);

	let state = account
		.as_account::<TestState>(&TEST_PROGRAM_ID)
		.unwrap_or_else(|e| panic!("read after drop failed: {e:?}"));
	assert_eq!(state.value.get(), 88);
}

#[cfg(feature = "token")]
#[test]
fn as_token_mint_keeps_borrow_guard_alive_until_drop() {
	let mint_key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let mint_data = build_token_mint_bytes(6, 1_000);

	let accounts = [AccountBuilder::new()
		.address(mint_key)
		.owner(token::ID)
		.lamports(1_000_000)
		.data(&mint_data)
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let account = account_views[0];
	let mut shadow = account_views[0];
	let mint = account
		.as_token_mint()
		.unwrap_or_else(|e| panic!("mint load failed: {e:?}"));
	assert_eq!(mint.decimals(), 6);
	assert_eq!(mint.supply(), 1_000);

	assert!(matches!(
		shadow.try_borrow_mut(),
		Err(ProgramError::AccountBorrowFailed)
	));

	drop(mint);

	assert!(shadow.try_borrow_mut().is_ok());
}

#[cfg(feature = "token")]
#[test]
fn as_token_account_keeps_borrow_guard_alive_until_drop() {
	let token_account_key: Address = address!("3Jiy8N6ZGv3ueH9k3svLRaHscmQbE6v7W9FHJaGH2mki");
	let mint: Address = address!("4hT5gDpr9HMmXzttW2Kz7LxyzKDn5XxhxL7sRKqGZo4x");
	let owner: Address = address!("6QWeT6FpJrm8AF1btu6WH2k2Xhq6t5vbheKVfQavmeoZ");
	let token_account_data = build_token_account_bytes(&mint, &owner, 77);

	let accounts = [AccountBuilder::new()
		.address(token_account_key)
		.owner(token::ID)
		.lamports(1_000_000)
		.data(&token_account_data)
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let account = account_views[0];
	let mut shadow = account_views[0];
	let token_account = account
		.as_token_account()
		.unwrap_or_else(|e| panic!("token account load failed: {e:?}"));
	assert_eq!(token_account.amount(), 77);
	assert_eq!(token_account.mint(), &mint);
	assert_eq!(token_account.owner(), &owner);

	assert!(matches!(
		shadow.try_borrow_mut(),
		Err(ProgramError::AccountBorrowFailed)
	));

	drop(token_account);

	assert!(shadow.try_borrow_mut().is_ok());
}

#[cfg(feature = "token")]
#[test]
fn as_token_2022_mint_keeps_borrow_guard_alive_until_drop() {
	let mint_key: Address = address!("8qbHbw2BbbTHBW1sK7d7Yx4Z4DccnE9vrFica8FWHQrP");
	let mint_data = build_token_mint_bytes(9, 42);

	let accounts = [AccountBuilder::new()
		.address(mint_key)
		.owner(token_2022::ID)
		.lamports(1_000_000)
		.data(&mint_data)
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let account = account_views[0];
	let mut shadow = account_views[0];
	let mint = account
		.as_token_2022_mint()
		.unwrap_or_else(|e| panic!("token-2022 mint load failed: {e:?}"))
		.assert_no_extensions()
		.unwrap_or_else(|e| panic!("token-2022 mint extension check failed: {e:?}"));
	assert_eq!(mint.base.decimals(), 9);
	assert_eq!(mint.base.supply(), 42);

	assert!(matches!(
		shadow.try_borrow_mut(),
		Err(ProgramError::AccountBorrowFailed)
	));

	drop(mint);

	assert!(shadow.try_borrow_mut().is_ok());
}

#[cfg(feature = "token")]
#[test]
fn as_token_2022_account_keeps_borrow_guard_alive_until_drop() {
	let token_account_key: Address = address!("4vJ9JU1bJJE96FWSJKv9J5xBqHkM7SspGq2pZ7uS5k4x");
	let mint: Address = address!("CktRuQ2mttxyPjdvVSxGJySLjeRGna43E77gzHu6HotE");
	let owner: Address = address!("4Nd1mL5g7dUvNbKQjnYQgQki71RJKVQ1BM8DT6vKrrf5");
	let token_account_data = build_token_account_bytes(&mint, &owner, 123);

	let accounts = [AccountBuilder::new()
		.address(token_account_key)
		.owner(token_2022::ID)
		.lamports(1_000_000)
		.data(&token_account_data)
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let account = account_views[0];
	let mut shadow = account_views[0];
	let token_account = account
		.as_token_2022_account()
		.unwrap_or_else(|e| panic!("token-2022 account load failed: {e:?}"))
		.assert_no_extensions()
		.unwrap_or_else(|e| panic!("token-2022 account extension check failed: {e:?}"));
	assert_eq!(token_account.base.amount(), 123);
	assert_eq!(token_account.base.mint(), &mint);
	assert_eq!(token_account.base.owner(), &owner);

	assert!(matches!(
		shadow.try_borrow_mut(),
		Err(ProgramError::AccountBorrowFailed)
	));

	drop(token_account);

	assert!(shadow.try_borrow_mut().is_ok());
}

#[cfg(feature = "token")]
#[test]
fn as_token_account_for_program_preserves_token_2022_state() {
	let token_account_key: Address = address!("6QWeT6FpJrm8AF1btu6WH2k2Xhq6t5vbheKVfQavmeoZ");
	let mint: Address = address!("4hT5gDpr9HMmXzttW2Kz7LxyzKDn5XxhxL7sRKqGZo4x");
	let owner: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let mut token_account_data = build_token_account_bytes(&mint, &owner, 88);
	add_token_2022_account_type(
		&mut token_account_data,
		token_2022::state::AccountType::Account,
	);

	let accounts = [AccountBuilder::new()
		.address(token_account_key)
		.owner(token_2022::ID)
		.lamports(1_000_000)
		.data(&token_account_data)
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let account = account_views[0];
	let mut shadow = account_views[0];
	let token_account = account
		.as_token_account_for_program(&token_2022::ID)
		.unwrap_or_else(|e| panic!("token-program account load failed: {e:?}"))
		.assert_no_extensions()
		.unwrap_or_else(|e| panic!("token-account extension policy failed: {e:?}"));
	assert_eq!(token_account.amount(), 88);
	assert_eq!(token_account.program_id(), &token_2022::ID);
	assert!(token_account.legacy().is_none());
	assert!(token_account.token_2022().is_some());

	assert!(matches!(
		shadow.try_borrow_mut(),
		Err(ProgramError::AccountBorrowFailed)
	));

	drop(token_account);

	assert!(shadow.try_borrow_mut().is_ok());
}

#[cfg(feature = "token")]
#[test]
fn as_token_mint_for_program_preserves_token_2022_extensions() {
	let mint_key: Address = address!("8qbHbw2BbbTHBW1sK7d7Yx4Z4DccnE9vrFica8FWHQrP");
	let mut mint_data = build_token_mint_bytes(9, 42);
	add_token_2022_account_type(&mut mint_data, token_2022::state::AccountType::Mint);

	let accounts = [AccountBuilder::new()
		.address(mint_key)
		.owner(token_2022::ID)
		.lamports(1_000_000)
		.data(&mint_data)
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let mint = account_views[0]
		.as_token_mint_for_program(&token_2022::ID)
		.unwrap_or_else(|error| panic!("token-program mint load failed: {error:?}"))
		.assert_no_extensions()
		.unwrap_or_else(|error| panic!("mint extension policy failed: {error:?}"));
	assert_eq!(mint.decimals(), 9);
	assert_eq!(mint.program_id(), &token_2022::ID);
	assert!(mint.legacy().is_none());
	assert!(mint.token_2022().is_some());
}

#[cfg(feature = "token")]
#[test]
fn token_mint_extension_policy_requires_an_explicit_allow_list() {
	let mint_key: Address = address!("8qbHbw2BbbTHBW1sK7d7Yx4Z4DccnE9vrFica8FWHQrP");
	let mut mint_data = build_token_mint_bytes(9, 42);
	add_token_2022_account_type(&mut mint_data, token_2022::state::AccountType::Mint);
	add_token_2022_extension(
		&mut mint_data,
		token_2022::state::ExtensionType::NonTransferable,
		&[],
	);

	let accounts = [AccountBuilder::new()
		.address(mint_key)
		.owner(token_2022::ID)
		.lamports(1_000_000)
		.data(&mint_data)];

	let mut input = unsafe { create_test_input(&accounts, &[0u8]) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };
	let load_mint = || {
		account_views[0]
			.as_token_mint_for_program(&token_2022::ID)
			.unwrap_or_else(|error| panic!("token-program mint load failed: {error:?}"))
	};

	assert!(matches!(
		load_mint().assert_no_extensions(),
		Err(ProgramError::InvalidAccountData)
	));
	assert!(matches!(
		load_mint()
			.assert_extensions_allowed(&[token_2022::state::ExtensionType::PermanentDelegate,]),
		Err(ProgramError::InvalidAccountData)
	));
	let mint = load_mint()
		.assert_extensions_allowed(&[token_2022::state::ExtensionType::NonTransferable])
		.unwrap_or_else(|error| panic!("allowed mint extension was rejected: {error:?}"));
	assert_eq!(mint.decimals(), 9);
}

#[cfg(feature = "token")]
#[test]
fn token_account_extension_policy_requires_an_explicit_allow_list() {
	let token_account_key: Address = address!("6QWeT6FpJrm8AF1btu6WH2k2Xhq6t5vbheKVfQavmeoZ");
	let mint: Address = address!("4hT5gDpr9HMmXzttW2Kz7LxyzKDn5XxhxL7sRKqGZo4x");
	let owner: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let mut token_account_data = build_token_account_bytes(&mint, &owner, 88);
	add_token_2022_account_type(
		&mut token_account_data,
		token_2022::state::AccountType::Account,
	);
	add_token_2022_extension(
		&mut token_account_data,
		token_2022::state::ExtensionType::ImmutableOwner,
		&[],
	);

	let accounts = [AccountBuilder::new()
		.address(token_account_key)
		.owner(token_2022::ID)
		.lamports(1_000_000)
		.data(&token_account_data)];

	let mut input = unsafe { create_test_input(&accounts, &[0u8]) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };
	let load_token_account = || {
		account_views[0]
			.as_token_account_for_program(&token_2022::ID)
			.unwrap_or_else(|error| panic!("token-program account load failed: {error:?}"))
	};

	assert!(matches!(
		load_token_account().assert_no_extensions(),
		Err(ProgramError::InvalidAccountData)
	));
	assert!(matches!(
		load_token_account()
			.assert_extensions_allowed(&[token_2022::state::ExtensionType::TransferHookAccount,]),
		Err(ProgramError::InvalidAccountData)
	));
	let token_account = load_token_account()
		.assert_extensions_allowed(&[token_2022::state::ExtensionType::ImmutableOwner])
		.unwrap_or_else(|error| panic!("allowed account extension was rejected: {error:?}"));
	assert_eq!(token_account.amount(), 88);
}

/// Builds a token account whose base fields all hold distinct nonzero values,
/// so a helper that reads the wrong offset cannot return the expected value.
/// A non-native account still carries nonzero reserve bytes, which
/// `native_amount` must ignore.
#[cfg(feature = "token")]
fn build_token_account_state_bytes(
	state: token::state::AccountState,
	native_reserve: Option<u64>,
) -> Vec<u8> {
	let mut data = vec![0u8; token::state::TokenAccount::LEN];
	data[0..32].fill(0x11);
	data[32..64].fill(0x22);
	data[64..72].copy_from_slice(&0x3333_u64.to_le_bytes());
	data[72] = 1;
	data[76..108].fill(0x44);
	data[108] = state as u8;
	data[109] = u8::from(native_reserve.is_some());
	data[113..121].copy_from_slice(&native_reserve.unwrap_or(0x7777).to_le_bytes());
	data[121..129].copy_from_slice(&0x5555_u64.to_le_bytes());
	data[129] = 1;
	data[133..165].fill(0x66);
	data
}

#[cfg(feature = "token")]
#[test]
fn token_account_ref_reads_state_and_native_reserve_for_both_programs() {
	use token::state::AccountState;

	let cases = [
		(AccountState::Initialized, Some(2_039_280_u64)),
		(AccountState::Frozen, None),
		(AccountState::Uninitialized, None),
	];

	for program in [token::ID, token_2022::ID] {
		for (state, native_reserve) in cases {
			let mut data = build_token_account_state_bytes(state, native_reserve);
			if program == token_2022::ID {
				add_token_2022_account_type(&mut data, token_2022::state::AccountType::Account);
			}
			let accounts = [AccountBuilder::new()
				.address(address!("6QWeT6FpJrm8AF1btu6WH2k2Xhq6t5vbheKVfQavmeoZ"))
				.owner(program)
				.lamports(1_000_000)
				.data(&data)];
			let mut input = unsafe { create_test_input(&accounts, &[0u8]) };
			let mut accts = [UNINIT; 10];
			let (_, account_views, ..) =
				unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

			let account = account_views[0]
				.as_token_account_for_program(&program)
				.unwrap_or_else(|error| panic!("token account load failed: {error:?}"))
				.assert_no_extensions()
				.unwrap_or_else(|error| panic!("extension policy failed: {error:?}"));
			let label = format!("{state:?} account owned by {program:?}");

			assert_eq!(account.program_id(), &program, "{label}");
			assert_eq!(account.legacy().is_some(), program == token::ID, "{label}");
			assert_eq!(
				account.token_2022().is_some(),
				program == token_2022::ID,
				"{label}"
			);
			assert_eq!(
				account.mint(),
				&Address::new_from_array([0x11; 32]),
				"{label}"
			);
			assert_eq!(
				account.owner(),
				&Address::new_from_array([0x22; 32]),
				"{label}"
			);
			assert_eq!(account.amount(), 0x3333, "{label}");
			assert_eq!(
				account.delegate(),
				Some(&Address::new_from_array([0x44; 32])),
				"{label}"
			);
			assert_eq!(account.delegated_amount(), 0x5555, "{label}");
			assert_eq!(
				account.close_authority(),
				Some(&Address::new_from_array([0x66; 32])),
				"{label}"
			);
			assert_eq!(
				account.is_initialized(),
				state != AccountState::Uninitialized,
				"{label}"
			);
			assert_eq!(
				account.is_frozen(),
				state == AccountState::Frozen,
				"{label}"
			);
			assert_eq!(account.is_native(), native_reserve.is_some(), "{label}");
			assert_eq!(account.native_amount(), native_reserve, "{label}");
		}
	}
}

#[cfg(feature = "token")]
#[test]
fn as_associated_token_account_accepts_token_2022_owner() {
	let wallet: Address = address!("4Nd1mL5g7dUvNbKQjnYQgQki71RJKVQ1BM8DT6vKrrf5");
	let mint: Address = address!("CktRuQ2mttxyPjdvVSxGJySLjeRGna43E77gzHu6HotE");
	let (ata_address, _bump) = try_get_associated_token_address(&wallet, &mint, &token_2022::ID)
		.unwrap_or_else(|| panic!("failed to derive ata"));
	let token_account_data = build_token_account_bytes(&mint, &wallet, 99);

	let accounts = [AccountBuilder::new()
		.address(ata_address)
		.owner(token_2022::ID)
		.lamports(1_000_000)
		.data(&token_account_data)
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let account = account_views[0];
	let mut shadow = account_views[0];
	let token_account = account
		.as_associated_token_account(&wallet, &mint, &token_2022::ID)
		.unwrap_or_else(|e| panic!("associated token account load failed: {e:?}"))
		.assert_ata_default_extensions()
		.unwrap_or_else(|e| panic!("associated token account extension check failed: {e:?}"));
	assert_eq!(token_account.amount(), 99);
	assert_eq!(token_account.owner(), &wallet);

	assert!(matches!(
		shadow.try_borrow_mut(),
		Err(ProgramError::AccountBorrowFailed)
	));

	drop(token_account);

	assert!(shadow.try_borrow_mut().is_ok());
}

#[cfg(feature = "token")]
#[test]
fn as_token_account_rejects_overlong_account() {
	let token_account_key: Address = address!("6QWeT6FpJrm8AF1btu6WH2k2Xhq6t5vbheKVfQavmeoZ");
	let mint: Address = address!("4hT5gDpr9HMmXzttW2Kz7LxyzKDn5XxhxL7sRKqGZo4x");
	let owner: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let mut token_account_data = build_token_account_bytes(&mint, &owner, 88);
	// SPL token accounts are fixed-size; extra bytes are rejected.
	token_account_data.push(0);

	let accounts = [AccountBuilder::new()
		.address(token_account_key)
		.owner(token::ID)
		.lamports(1_000_000)
		.data(&token_account_data)
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let account = account_views[0];
	assert!(matches!(
		account.as_token_account(),
		Err(ProgramError::InvalidAccountData)
	));
}

#[cfg(feature = "token")]
#[test]
fn as_token_account_rejects_short_account() {
	let token_account_key: Address = address!("6QWeT6FpJrm8AF1btu6WH2k2Xhq6t5vbheKVfQavmeoZ");
	let mint: Address = address!("4hT5gDpr9HMmXzttW2Kz7LxyzKDn5XxhxL7sRKqGZo4x");
	let owner: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let mut token_account_data = build_token_account_bytes(&mint, &owner, 88);
	token_account_data.pop();

	let accounts = [AccountBuilder::new()
		.address(token_account_key)
		.owner(token::ID)
		.lamports(1_000_000)
		.data(&token_account_data)
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let account = account_views[0];
	assert!(matches!(
		account.as_token_account(),
		Err(ProgramError::InvalidAccountData)
	));
}

#[cfg(feature = "token")]
#[test]
fn as_token_mint_rejects_overlong_mint() {
	let mint_key: Address = address!("8qbHbw2BbbTHBW1sK7d7Yx4Z4DccnE9vrFica8FWHQrP");
	let mut mint_data = build_token_mint_bytes(9, 42);
	// SPL token mints are fixed-size; extra bytes are rejected.
	mint_data.push(0);

	let accounts = [AccountBuilder::new()
		.address(mint_key)
		.owner(token::ID)
		.lamports(1_000_000)
		.data(&mint_data)
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let account = account_views[0];
	assert!(matches!(
		account.as_token_mint(),
		Err(ProgramError::InvalidAccountData)
	));
}

#[cfg(feature = "token")]
#[test]
fn as_token_2022_account_accepts_extension_data() {
	let token_account_key: Address = address!("4vJ9JU1bJJE96FWSJKv9J5xBqHkM7SspGq2pZ7uS5k4x");
	let mint: Address = address!("CktRuQ2mttxyPjdvVSxGJySLjeRGna43E77gzHu6HotE");
	let owner: Address = address!("4Nd1mL5g7dUvNbKQjnYQgQki71RJKVQ1BM8DT6vKrrf5");
	let mut token_account_data = build_token_account_bytes(&mint, &owner, 123);
	add_token_2022_account_type(
		&mut token_account_data,
		token_2022::state::AccountType::Account,
	);

	let accounts = [AccountBuilder::new()
		.address(token_account_key)
		.owner(token_2022::ID)
		.lamports(1_000_000)
		.data(&token_account_data)
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let account = account_views[0];
	let token_account = account
		.as_token_2022_account()
		.unwrap_or_else(|e| panic!("token-2022 account load failed: {e:?}"))
		.assert_no_extensions()
		.unwrap_or_else(|e| panic!("token-2022 account extension check failed: {e:?}"));
	assert_eq!(token_account.base.amount(), 123);
	assert_eq!(token_account.base.mint(), &mint);
	assert_eq!(token_account.base.owner(), &owner);
}

#[cfg(feature = "token")]
#[test]
fn as_token_2022_account_rejects_wrong_account_type() {
	let token_account_key: Address = address!("4vJ9JU1bJJE96FWSJKv9J5xBqHkM7SspGq2pZ7uS5k4x");
	let mint: Address = address!("CktRuQ2mttxyPjdvVSxGJySLjeRGna43E77gzHu6HotE");
	let owner: Address = address!("4Nd1mL5g7dUvNbKQjnYQgQki71RJKVQ1BM8DT6vKrrf5");
	let mut token_account_data = build_token_account_bytes(&mint, &owner, 123);
	add_token_2022_account_type(
		&mut token_account_data,
		token_2022::state::AccountType::Mint,
	);

	let accounts = [AccountBuilder::new()
		.address(token_account_key)
		.owner(token_2022::ID)
		.lamports(1_000_000)
		.data(&token_account_data)
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	assert!(matches!(
		account_views[0].as_token_2022_account(),
		Err(ProgramError::InvalidAccountData)
	));
}

#[cfg(feature = "token")]
#[test]
fn as_token_2022_account_rejects_short_account() {
	let token_account_key: Address = address!("4vJ9JU1bJJE96FWSJKv9J5xBqHkM7SspGq2pZ7uS5k4x");
	let mint: Address = address!("CktRuQ2mttxyPjdvVSxGJySLjeRGna43E77gzHu6HotE");
	let owner: Address = address!("4Nd1mL5g7dUvNbKQjnYQgQki71RJKVQ1BM8DT6vKrrf5");
	let mut token_account_data = build_token_account_bytes(&mint, &owner, 123);
	token_account_data.pop();

	let accounts = [AccountBuilder::new()
		.address(token_account_key)
		.owner(token_2022::ID)
		.lamports(1_000_000)
		.data(&token_account_data)
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let account = account_views[0];
	assert!(matches!(
		account.as_token_2022_account(),
		Err(ProgramError::InvalidAccountData)
	));
}

#[cfg(feature = "token")]
#[test]
fn as_associated_token_account_accepts_overlong_data() {
	let wallet: Address = address!("4Nd1mL5g7dUvNbKQjnYQgQki71RJKVQ1BM8DT6vKrrf5");
	let mint: Address = address!("CktRuQ2mttxyPjdvVSxGJySLjeRGna43E77gzHu6HotE");
	let (ata_address, _bump) = try_get_associated_token_address(&wallet, &mint, &token_2022::ID)
		.unwrap_or_else(|| panic!("failed to derive ata"));
	let mut token_account_data = build_token_account_bytes(&mint, &wallet, 99);
	add_token_2022_account_type(
		&mut token_account_data,
		token_2022::state::AccountType::Account,
	);

	let accounts = [AccountBuilder::new()
		.address(ata_address)
		.owner(token_2022::ID)
		.lamports(1_000_000)
		.data(&token_account_data)
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let account = account_views[0];
	let token_account = account
		.as_associated_token_account(&wallet, &mint, &token_2022::ID)
		.unwrap_or_else(|e| panic!("associated token account load failed: {e:?}"))
		.assert_ata_default_extensions()
		.unwrap_or_else(|e| panic!("associated token account extension check failed: {e:?}"));
	assert_eq!(token_account.amount(), 99);
	assert_eq!(token_account.owner(), &wallet);
}

#[cfg(feature = "token")]
#[test]
fn as_associated_token_account_rejects_overlong_legacy_data() {
	let wallet: Address = address!("4Nd1mL5g7dUvNbKQjnYQgQki71RJKVQ1BM8DT6vKrrf5");
	let mint: Address = address!("CktRuQ2mttxyPjdvVSxGJySLjeRGna43E77gzHu6HotE");
	let (ata_address, _bump) = try_get_associated_token_address(&wallet, &mint, &token::ID)
		.unwrap_or_else(|| panic!("failed to derive ata"));
	let mut token_account_data = build_token_account_bytes(&mint, &wallet, 99);
	token_account_data.push(0);

	let accounts = [AccountBuilder::new()
		.address(ata_address)
		.owner(token::ID)
		.lamports(1_000_000)
		.data(&token_account_data)
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	assert!(matches!(
		account_views[0].as_associated_token_account(&wallet, &mint, &token::ID),
		Err(ProgramError::InvalidAccountData)
	));
}

// ---------------------------------------------------------------------------
// Test: TryFromAccountInfos derive
// ---------------------------------------------------------------------------

/// Tests that TryFromAccountInfos correctly maps accounts to named fields.
#[test]
fn try_from_account_infos_maps_correctly() {
	let authority_key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let state_key: Address = address!("3Jiy8N6ZGv3ueH9k3svLRaHscmQbE6v7W9FHJaGH2mki");

	let state_bytes = build_test_state_bytes(1, 100);

	let accounts = [
		AccountBuilder::new()
			.address(authority_key)
			.owner(system::ID)
			.lamports(5_000_000)
			.is_signer(true)
			.is_writable(true),
		AccountBuilder::new()
			.address(state_key)
			.owner(TEST_PROGRAM_ID)
			.lamports(890_880)
			.data(&state_bytes)
			.is_writable(true),
	];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let update_accounts = UpdateAccounts::try_from((&TEST_PROGRAM_ID, account_views))
		.unwrap_or_else(|e| panic!("failed to deserialize accounts: {e:?}"));

	assert_eq!(
		update_accounts.authority.address(),
		&authority_key,
		"authority should match"
	);
	assert_eq!(
		update_accounts.state_account.address(),
		&state_key,
		"state_account should match"
	);
}

/// Tests that too many accounts triggers TooManyAccountKeys.
#[test]
fn try_from_account_infos_rejects_too_many() {
	let accounts = [
		AccountBuilder::new()
			.address(address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY"))
			.is_signer(true),
		AccountBuilder::new()
			.address(address!("3Jiy8N6ZGv3ueH9k3svLRaHscmQbE6v7W9FHJaGH2mki"))
			.is_writable(true),
		AccountBuilder::new().address(address!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA")),
	];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	// UpdateAccounts expects exactly 2 accounts; 3 should fail.
	let result = UpdateAccounts::try_from((&TEST_PROGRAM_ID, account_views));
	assert!(result.is_err(), "should fail with too many accounts");
	assert!(
		result.is_err_and(|error| error.eq(&PinaProgramError::TooManyAccountKeys.into())),
		"error should be TooManyAccountKeys"
	);
}

// ---------------------------------------------------------------------------
// Test: PDA seed verification
// ---------------------------------------------------------------------------

/// Tests PDA derivation and verification round-trip (pure function tests,
/// no AccountView).
#[test]
fn pda_derive_and_verify_roundtrip() {
	let seeds: &[&[u8]] = &[b"test", b"pda"];
	let (pda, bump) = try_find_program_address(seeds, &TEST_PROGRAM_ID)
		.unwrap_or_else(|| panic!("should derive PDA"));

	// Verify round-trip via create_program_address.
	let bump_seed = [bump];
	let seeds_with_bump: &[&[u8]] = &[b"test", b"pda", &bump_seed];
	let recreated = create_program_address(seeds_with_bump, &TEST_PROGRAM_ID)
		.unwrap_or_else(|e| panic!("failed to recreate: {e:?}"));

	assert_eq!(pda, recreated, "PDA should match after round-trip");

	// Verify determinism.
	let (pda2, bump2) = try_find_program_address(seeds, &TEST_PROGRAM_ID)
		.unwrap_or_else(|| panic!("second derivation failed"));
	assert_eq!(pda, pda2, "PDA derivation should be deterministic");
	assert_eq!(bump, bump2, "bump should be deterministic");
}

/// Tests assert_seeds_with_bump on an AccountView whose address is a valid
/// PDA.
///
/// Note: `assert_seeds` / `assert_canonical_bump` internally call
/// `try_find_program_address`, which allocates a `Vec` on the heap during
/// iteration. On some native testing platforms this heap activity can
/// invalidate the raw pointer held by `AccountView` (which points into an
/// `AlignedMemory` test buffer). `assert_seeds_with_bump` uses
/// `create_program_address` instead, which does not iterate and has fewer
/// heap allocations, but still uses `sha2::Sha256` internally.
///
/// To avoid this issue entirely, we call `create_program_address` directly
/// (outside the AccountView) and compare the result manually, which
/// exercises the same validation logic without coupling PDA derivation to
/// the AccountView memory layout.
#[test]
fn pda_assert_seeds_with_bump_on_account_view() {
	let seeds: &[&[u8]] = &[b"view", b"test"];
	// Derive the PDA BEFORE creating the AccountView buffer.
	let (pda, bump) = try_find_program_address(seeds, &TEST_PROGRAM_ID)
		.unwrap_or_else(|| panic!("should derive PDA"));

	let bump_seed = [bump];
	let seeds_with_bump: &[&[u8]] = &[b"view", b"test", &bump_seed];

	let accounts = [AccountBuilder::new()
		.address(pda)
		.owner(TEST_PROGRAM_ID)
		.lamports(1_000_000)
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	// Verify address stored correctly.
	assert_eq!(
		account_views[0].address(),
		&pda,
		"account address should match the PDA"
	);

	// Verify the PDA round-trip using create_program_address. This exercises
	// the same code path as assert_seeds_with_bump.
	let recreated = create_program_address(seeds_with_bump, &TEST_PROGRAM_ID)
		.unwrap_or_else(|e| panic!("create_program_address failed: {e:?}"));
	assert_eq!(
		account_views[0].address(),
		&recreated,
		"AccountView address should match PDA from create_program_address"
	);

	// Also test assert_seeds_with_bump directly on the AccountView.
	let result = account_views[0].assert_seeds_with_bump(seeds_with_bump, &TEST_PROGRAM_ID);
	assert!(
		result.is_ok(),
		"assert_seeds_with_bump should pass: {result:?}"
	);

	// Test assert_seeds (which calls try_find_program_address internally).
	let result = account_views[0].assert_seeds(seeds, &TEST_PROGRAM_ID);
	assert!(result.is_ok(), "assert_seeds should pass: {result:?}");

	// Test assert_canonical_bump.
	let result_bump = account_views[0]
		.assert_canonical_bump(seeds, &TEST_PROGRAM_ID)
		.unwrap_or_else(|e| panic!("assert_canonical_bump failed: {e:?}"));
	assert_eq!(result_bump, bump, "canonical bump should match");
}

/// Tests that assert_seeds fails for a wrong address.
#[test]
fn pda_assert_seeds_rejects_wrong_address() {
	let seeds: &[&[u8]] = &[b"test", b"pda"];
	let wrong_address: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");

	let accounts = [AccountBuilder::new()
		.address(wrong_address)
		.owner(TEST_PROGRAM_ID)
		.lamports(1_000_000)
		.is_writable(true)];

	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let result = account_views[0].assert_seeds(seeds, &TEST_PROGRAM_ID);
	assert!(result.is_err(), "should fail with wrong address");
	assert_eq!(result.unwrap_err(), ProgramError::InvalidSeeds);
}

/// Tests that assert_canonical_bump returns the expected bump.
///
/// Note: `assert_canonical_bump` calls `try_find_program_address` internally
/// and compares the result against `self.address()`. To avoid memory layout
/// issues with `AccountView` and PDA derivation in tests, we test the raw
/// PDA derivation here and separately verify that AccountView addresses
/// are stored correctly (in `assert_address_succeeds`).
#[test]
fn pda_assert_canonical_bump() {
	let seeds: &[&[u8]] = &[b"canonical", b"bump"];
	let (pda, expected_bump) = try_find_program_address(seeds, &TEST_PROGRAM_ID)
		.unwrap_or_else(|| panic!("should derive PDA"));

	// The bump is always a valid u8 by type.

	// Verify the PDA is not on the ed25519 curve (which is the point of
	// PDAs).
	let bump_seed = [expected_bump];
	let seeds_with_bump: &[&[u8]] = &[b"canonical", b"bump", &bump_seed];
	let recreated = create_program_address(seeds_with_bump, &TEST_PROGRAM_ID)
		.unwrap_or_else(|e| panic!("failed to recreate with bump: {e:?}"));
	assert_eq!(pda, recreated, "PDA should match with canonical bump");

	// Verify that a non-canonical bump (expected_bump - 1, if > 0)
	// gives a different PDA.
	if expected_bump > 0 {
		let non_canonical_bump = [expected_bump - 1];
		let non_canonical_seeds: &[&[u8]] = &[b"canonical", b"bump", &non_canonical_bump];
		// create_program_address may succeed or fail for non-canonical bumps.
		if let Ok(other_pda) = create_program_address(non_canonical_seeds, &TEST_PROGRAM_ID) {
			assert_ne!(
				pda, other_pda,
				"non-canonical bump should produce a different PDA"
			);
		}
	}
}

// ---------------------------------------------------------------------------
// Test: Discriminator dispatch
// ---------------------------------------------------------------------------

/// Tests that instruction discriminators dispatch correctly through
/// parse_instruction.
#[test]
fn discriminator_dispatch_all_variants() {
	for (byte, expected_name) in [(0u8, "Initialize"), (1u8, "Update"), (2u8, "Close")] {
		let data = [byte];
		let result: TestInstruction = parse_instruction(&TEST_PROGRAM_ID, &TEST_PROGRAM_ID, &data)
			.unwrap_or_else(|e| panic!("parse variant {expected_name} failed: {e:?}"));

		match (byte, result) {
			(0, TestInstruction::Initialize) => {}
			(1, TestInstruction::Update) => {}
			(2, TestInstruction::Close) => {}
			_ => panic!("unexpected dispatch for byte {byte}"),
		}
	}
}

/// Tests that HasDiscriminator::matches_discriminator works for account types.
#[test]
fn has_discriminator_matches_for_account_type() {
	assert!(TestState::matches_discriminator(&[
		TestAccountType::TestState as u8
	]));
	assert!(!TestState::matches_discriminator(&[0u8]));
	assert!(!TestState::matches_discriminator(&[99u8]));
	assert!(!TestState::matches_discriminator(&[]));
}

// ---------------------------------------------------------------------------
// Test: assert_address and assert_addresses
// ---------------------------------------------------------------------------

/// Tests assert_address succeeds for matching address.
#[test]
fn assert_address_succeeds() {
	let key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");

	let accounts = [AccountBuilder::new().address(key)];
	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let result = account_views[0].assert_address(&key);
	assert!(result.is_ok());
}

/// Tests assert_address fails for non-matching address.
#[test]
fn assert_address_fails_for_wrong_address() {
	let key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let wrong: Address = address!("3Jiy8N6ZGv3ueH9k3svLRaHscmQbE6v7W9FHJaGH2mki");

	let accounts = [AccountBuilder::new().address(key)];
	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let result = account_views[0].assert_address(&wrong);
	assert!(result.is_err());
	assert_eq!(result.unwrap_err(), ProgramError::InvalidAccountData);
}

/// Tests assert_addresses succeeds when account matches one of the addresses.
#[test]
fn assert_addresses_succeeds_for_matching() {
	let key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let other: Address = address!("3Jiy8N6ZGv3ueH9k3svLRaHscmQbE6v7W9FHJaGH2mki");

	let accounts = [AccountBuilder::new().address(key)];
	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let result = account_views[0].assert_addresses(&[other, key]);
	assert!(result.is_ok());
}

/// Tests assert_addresses fails when account matches none of the addresses.
#[test]
fn assert_addresses_fails_for_no_match() {
	let key: Address = address!("BHvLHF6mJpWxywWY5S2tsHdDtHirHyeRxoS6uF6T5FoY");
	let other1: Address = address!("3Jiy8N6ZGv3ueH9k3svLRaHscmQbE6v7W9FHJaGH2mki");
	let other2: Address = address!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");

	let accounts = [AccountBuilder::new().address(key)];
	let dummy_data: &[u8] = &[0u8];
	let mut input = unsafe { create_test_input(&accounts, dummy_data) };
	let mut accts = [UNINIT; 10];
	let (_, account_views, ..) = unsafe { deserialize_test_input::<10>(&mut input, &mut accts) };

	let result = account_views[0].assert_addresses(&[other1, other2]);
	assert!(result.is_err());
	assert_eq!(result.unwrap_err(), ProgramError::InvalidAccountData);
}
