#![allow(unsafe_code)]

use core::alloc::Layout;
use core::mem::MaybeUninit;
use core::mem::size_of;
use core::ptr::copy_nonoverlapping;
use std::alloc::alloc;
use std::alloc::dealloc;
use std::vec;
use std::vec::Vec;

use pina::*;
use pinocchio::account::MAX_PERMITTED_DATA_INCREASE;
use pinocchio::entrypoint;

const TEST_PROGRAM_ID: Address = address!("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS");
const SYSVAR_OWNER: Address = address!("Sysvar1111111111111111111111111111111111111");
const BPF_ALIGN_OF_U128: usize = 8;
const UNINIT: MaybeUninit<AccountView> = MaybeUninit::<AccountView>::uninit();
const STATIC_ACCOUNT_DATA: usize = 88 + MAX_PERMITTED_DATA_INCREASE;

#[discriminator(crate = ::pina)]
pub enum TestAccountKind {
	BalanceState = 1,
}

#[account(crate = ::pina, discriminator = TestAccountKind)]
pub struct BalanceState {
	pub amount: u64,
}

#[allow(dead_code)]
#[derive(PinaPod)]
struct MigrationAwareState {
	discriminator: [u8; 1],
	migration_version: u8,
	value: u64,
}

impl PinaAccount for MigrationAwareState {
	fn write_zc_discriminator(value: &mut Self::Zc) {
		Self::write_discriminator(&mut value.discriminator);
	}

	fn require_current_migration_envelope(data: &[u8]) -> ProgramResult {
		match data.get(1).copied() {
			Some(1) => Ok(()),
			Some(0) => Err(PinaProgramError::MigrationRequired.into()),
			_ => Err(PinaProgramError::InvalidMigrationVersion.into()),
		}
	}
}

impl HasDiscriminator for MigrationAwareState {
	type Type = u8;

	const VALUE: u8 = 2;
}

#[allow(dead_code)]
#[derive(Accounts, Debug)]
#[pina(crate = pina)]
struct DuplicateMutablePair<'a> {
	pub source: &'a mut AccountView,
	pub destination: &'a mut AccountView,
}

#[derive(Accounts, Debug)]
#[pina(crate = pina)]
struct DuplicateRemainingPassthrough<'a> {
	pub first: &'a AccountView,
	/// Duplicate entries intentionally preserve repeated weights supplied by the caller.
	#[pina(remaining, distinct = false)]
	pub rest: &'a mut [AccountView],
}

#[derive(Accounts, Debug)]
#[pina(crate = pina)]
#[allow(dead_code)]
struct DefaultDistinctRemaining<'a> {
	pub first: &'a AccountView,
	#[pina(remaining)]
	pub rest: &'a mut [AccountView],
}

#[derive(Accounts, Debug)]
#[pina(crate = pina)]
struct ReadThenMutate<'a> {
	pub observed: &'a AccountView,
	pub mutated: &'a mut AccountView,
}

#[derive(Accounts, Debug)]
#[pina(crate = pina)]
struct ReadThenRead<'a> {
	pub first: &'a AccountView,
	pub second: &'a AccountView,
}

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

	fn is_writable(mut self, is_writable: bool) -> Self {
		self.is_writable = is_writable;
		self
	}

	fn executable(mut self, executable: bool) -> Self {
		self.executable = executable;
		self
	}
}

struct AlignedMemory {
	ptr: *mut u8,
	layout: Layout,
}

impl AlignedMemory {
	fn new(len: usize) -> Self {
		let layout = Layout::from_size_align(len, BPF_ALIGN_OF_U128)
			.unwrap_or_else(|error| panic!("invalid layout: {error:?}"));
		unsafe {
			let ptr = alloc(layout);
			if ptr.is_null() {
				std::alloc::handle_alloc_error(layout);
			}

			Self { ptr, layout }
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

fn build_balance_state_bytes(amount: u64) -> Vec<u8> {
	let mut bytes = vec![0u8; BalanceState::SIZE];
	BalanceState::initialize(&mut bytes, |state| {
		state.amount.set(amount);
		Ok(())
	})
	.expect("valid account storage");
	bytes
}

fn build_migration_aware_state_bytes(version: u8) -> Vec<u8> {
	let mut bytes = vec![0u8; MigrationAwareState::SIZE];
	MigrationAwareState::write_discriminator(&mut bytes);
	bytes[1] = version;

	bytes
}

fn fake_address(byte: u8) -> Address {
	Address::new_from_array([byte; ADDRESS_BYTES])
}

fn align_to_bpf(data_len: usize) -> usize {
	(data_len + (BPF_ALIGN_OF_U128 - 1)) & !(BPF_ALIGN_OF_U128 - 1)
}

fn compute_input_size(
	unique_accounts: &[AccountBuilder],
	duplicate_count: usize,
	instruction_data: &[u8],
) -> usize {
	let mut size = size_of::<u64>();

	for builder in unique_accounts {
		size += STATIC_ACCOUNT_DATA + size_of::<u64>();
		size += align_to_bpf(builder.data.len());
	}

	size += duplicate_count * size_of::<u64>();
	size += size_of::<u64>();
	size += instruction_data.len();
	size += ADDRESS_BYTES;

	size
}

unsafe fn create_test_input(
	unique_accounts: &[AccountBuilder],
	duplicate_count: usize,
	instruction_data: &[u8],
) -> AlignedMemory {
	assert!(
		duplicate_count == 0 || !unique_accounts.is_empty(),
		"duplicate accounts require at least one unique account"
	);

	let last = unique_accounts.len().saturating_sub(1);
	let layout = (0..unique_accounts.len())
		.chain(core::iter::repeat_n(last, duplicate_count))
		.collect::<Vec<_>>();

	unsafe { create_input_with_layout(unique_accounts, &layout, instruction_data) }
}

/// Serialize an instruction input whose slot `n` holds
/// `unique_accounts[layout[n]]`.
///
/// Like the runtime, the first slot naming an account serializes it and every
/// later slot naming it is a duplicate marker pointing at that first slot.
unsafe fn create_input_with_layout(
	unique_accounts: &[AccountBuilder],
	layout: &[usize],
	instruction_data: &[u8],
) -> AlignedMemory {
	let duplicate_count = layout.len() - unique_accounts.len();
	let total_size = compute_input_size(unique_accounts, duplicate_count, instruction_data);
	let mut input = AlignedMemory::new(total_size);

	unsafe {
		input.write(&(layout.len() as u64).to_le_bytes(), 0);
	}
	let mut offset = size_of::<u64>();
	let mut first_slots: Vec<Option<usize>> = vec![None; unique_accounts.len()];

	for (slot, &unique) in layout.iter().enumerate() {
		if let Some(first_slot) = first_slots[unique] {
			let marker = u8::try_from(first_slot).expect("duplicate index fits the marker byte");
			unsafe {
				input.write(&[marker, 0, 0, 0, 0, 0, 0, 0], offset);
			}
			offset += size_of::<u64>();
			continue;
		}
		first_slots[unique] = Some(slot);

		let builder = &unique_accounts[unique];
		let data_len = builder.data.len();
		let account_buf_size = STATIC_ACCOUNT_DATA + size_of::<u64>();
		let mut account_buf = vec![0u8; account_buf_size];

		account_buf[0] = entrypoint::NON_DUP_MARKER;
		account_buf[1] = u8::from(builder.is_signer);
		account_buf[2] = u8::from(builder.is_writable);
		account_buf[3] = u8::from(builder.executable);
		account_buf[8..40].copy_from_slice(builder.address.as_ref());
		account_buf[40..72].copy_from_slice(builder.owner.as_ref());
		account_buf[72..80].copy_from_slice(&builder.lamports.to_le_bytes());
		account_buf[80..88].copy_from_slice(&(data_len as u64).to_le_bytes());
		if !builder.data.is_empty() {
			account_buf[88..88 + data_len].copy_from_slice(&builder.data);
		}

		unsafe {
			input.write(&account_buf, offset);
		}
		offset += account_buf_size;

		let padding = align_to_bpf(data_len);
		if padding > 0 {
			unsafe {
				input.write(&vec![0u8; padding], offset);
			}
			offset += padding;
		}
	}
	assert!(
		first_slots.iter().all(Option::is_some),
		"every unique account must occupy a slot"
	);

	unsafe {
		input.write(&instruction_data.len().to_le_bytes(), offset);
	}
	offset += size_of::<u64>();

	unsafe {
		input.write(instruction_data, offset);
	}
	offset += instruction_data.len();

	unsafe {
		input.write(TEST_PROGRAM_ID.as_ref(), offset);
	}

	input
}

unsafe fn deserialize_test_input<'input, 'accounts, const MAX_ACCOUNTS: usize>(
	input: &'input mut AlignedMemory,
	accounts: &'accounts mut [MaybeUninit<AccountView>; MAX_ACCOUNTS],
) -> (&'accounts mut [AccountView], &'input [u8]) {
	let (_program_id, count, ix_data) =
		unsafe { entrypoint::deserialize::<MAX_ACCOUNTS>(input.as_mut_ptr(), accounts) };
	let accounts: &mut [AccountView] =
		unsafe { core::slice::from_raw_parts_mut(accounts.as_mut_ptr().cast(), count) };

	(accounts, ix_data)
}

fn initialized_account_views<'accounts, const MAX_ACCOUNTS: usize>(
	accounts: &'accounts mut [MaybeUninit<AccountView>; MAX_ACCOUNTS],
	count: usize,
) -> &'accounts mut [AccountView] {
	unsafe { core::slice::from_raw_parts_mut(accounts.as_mut_ptr().cast(), count) }
}

macro_rules! load_accounts {
	($unique_accounts:expr, $duplicate_count:expr, $max_accounts:expr) => {{
		let mut input = unsafe { create_test_input($unique_accounts, $duplicate_count, &[]) };
		let mut accounts = [UNINIT; $max_accounts];
		let count = {
			let (account_views, _) =
				unsafe { deserialize_test_input::<$max_accounts>(&mut input, &mut accounts) };
			account_views.len()
		};

		(input, accounts, count)
	}};
}

macro_rules! load_layout {
	($unique_accounts:expr, $layout:expr, $max_accounts:expr) => {{
		let mut input = unsafe { create_input_with_layout($unique_accounts, $layout, &[]) };
		let mut accounts = [UNINIT; $max_accounts];
		let count = {
			let (account_views, _) =
				unsafe { deserialize_test_input::<$max_accounts>(&mut input, &mut accounts) };
			account_views.len()
		};

		(input, accounts, count)
	}};
}

fn writable_account(byte: u8) -> AccountBuilder {
	AccountBuilder::new()
		.address(fake_address(byte))
		.owner(TEST_PROGRAM_ID)
		.is_writable(true)
}

fn is_duplicate_mutable_account<T>(result: &Result<T, ProgramError>) -> bool {
	matches!(
		result,
		Err(ProgramError::Custom(error)) if *error == PinaProgramError::DuplicateMutableAccount as u32
	)
}

fn find_non_canonical_pda_fixture() -> ([u8; 2], Address, u8, Address, u8) {
	for counter in 0u16..=u16::MAX {
		let seed_bytes = counter.to_le_bytes();
		let seeds: &[&[u8]] = &[b"noncanonical", &seed_bytes];
		let (canonical_address, canonical_bump) = try_find_program_address(seeds, &TEST_PROGRAM_ID)
			.unwrap_or_else(|| panic!("should derive canonical PDA for counter {counter}"));

		for non_canonical_bump in 0..canonical_bump {
			let bump_seed = [non_canonical_bump];
			let seeds_with_bump: &[&[u8]] = &[b"noncanonical", &seed_bytes, &bump_seed];
			if let Ok(non_canonical_address) =
				create_program_address(seeds_with_bump, &TEST_PROGRAM_ID)
			{
				if non_canonical_address != canonical_address {
					return (
						seed_bytes,
						canonical_address,
						canonical_bump,
						non_canonical_address,
						non_canonical_bump,
					);
				}
			}
		}
	}

	panic!("could not find a non-canonical PDA fixture")
}

#[cfg(feature = "token")]
fn write_address_bytes(data: &mut [u8], offset: usize, address: &Address) {
	data[offset..offset + ADDRESS_BYTES].copy_from_slice(address.as_ref());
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
fn build_token_mint_bytes(decimals: u8, supply: u64) -> Vec<u8> {
	let mut data = vec![0u8; token::state::Mint::LEN];
	data[0] = 1;
	write_address_bytes(&mut data, 4, &system::ID);
	data[36..44].copy_from_slice(&supply.to_le_bytes());
	data[44] = decimals;
	data[45] = 1;
	data
}

#[test]
fn duplicate_mutable_accounts_are_rejected_by_cursor_runtime() {
	let shared_key = fake_address(11);
	let state_bytes = build_balance_state_bytes(7);
	let unique_accounts = [AccountBuilder::new()
		.address(shared_key)
		.owner(TEST_PROGRAM_ID)
		.lamports(1_000)
		.data(&state_bytes)
		.is_writable(true)];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 1, 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let result = DuplicateMutablePair::try_from((&TEST_PROGRAM_ID, account_views));

	assert!(matches!(
		result,
		Err(ProgramError::Custom(error))
			if error == PinaProgramError::DuplicateMutableAccount as u32
	));
}

#[test]
fn duplicate_remaining_opt_out_preserves_order_and_aliasing() {
	let first_key = fake_address(12);
	let duplicated_key = fake_address(13);
	let unique_accounts = [
		AccountBuilder::new()
			.address(first_key)
			.owner(TEST_PROGRAM_ID)
			.lamports(10)
			.is_writable(true),
		AccountBuilder::new()
			.address(duplicated_key)
			.owner(TEST_PROGRAM_ID)
			.lamports(20)
			.data(&build_balance_state_bytes(11))
			.is_writable(true),
	];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 2, 6);
	let account_views = initialized_account_views(&mut accounts, count);
	let parsed = DuplicateRemainingPassthrough::try_from((&TEST_PROGRAM_ID, account_views))
		.unwrap_or_else(|error| panic!("failed to derive remaining accounts: {error:?}"));

	assert_eq!(parsed.first.address(), &first_key);
	assert_eq!(parsed.rest.len(), 3);
	assert_eq!(parsed.rest[0].address(), &duplicated_key);
	assert_eq!(parsed.rest[1].address(), parsed.rest[0].address());
	assert_eq!(parsed.rest[2].address(), parsed.rest[0].address());

	let mut first = parsed.rest[0];
	let mut duplicate = parsed.rest[1];
	let mut third = parsed.rest[2];

	let duplicated_borrow = duplicate
		.try_borrow_mut()
		.unwrap_or_else(|error| panic!("duplicate borrow should succeed once: {error:?}"));
	assert!(matches!(
		first.try_borrow_mut(),
		Err(ProgramError::AccountBorrowFailed)
	));
	assert!(matches!(
		third.try_borrow_mut(),
		Err(ProgramError::AccountBorrowFailed)
	));
	drop(duplicated_borrow);
}

#[test]
fn mutable_remaining_accounts_reject_duplicate_addresses_by_default() {
	let unique_accounts = [
		AccountBuilder::new()
			.address(fake_address(41))
			.owner(TEST_PROGRAM_ID)
			.is_writable(true),
		AccountBuilder::new()
			.address(fake_address(42))
			.owner(TEST_PROGRAM_ID)
			.is_writable(true),
	];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 1, 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let result = DefaultDistinctRemaining::try_from((&TEST_PROGRAM_ID, account_views));

	assert!(matches!(
		result,
		Err(ProgramError::Custom(error))
			if error == PinaProgramError::DuplicateMutableAccount as u32
	));
}

#[test]
fn readonly_then_mutable_alias_is_accepted() {
	// An authority that signs readonly and also pays: the runtime marks both
	// slots writable because one of them is.
	let unique_accounts = [writable_account(51)];
	let (_input, mut accounts, count) = load_layout!(&unique_accounts, &[0, 0], 4);
	let account_views = initialized_account_views(&mut accounts, count);

	let parsed = ReadThenMutate::try_from((&TEST_PROGRAM_ID, account_views))
		.unwrap_or_else(|error| panic!("an earlier readonly alias should parse: {error:?}"));

	assert_eq!(*parsed.observed, *parsed.mutated);
}

#[test]
fn mutable_then_readonly_alias_is_rejected() {
	let unique_accounts = [writable_account(52)];
	let (_input, mut accounts, count) = load_layout!(&unique_accounts, &[0, 0], 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let mut cursor = AccountsCursor::new(TEST_PROGRAM_ID, account_views);

	assert!(is_duplicate_mutable_account(&cursor.next_mut()));
}

#[test]
fn mutable_alias_is_rejected_past_unrelated_slots() {
	let unique_accounts = [writable_account(53), writable_account(54)];
	let (_input, mut accounts, count) = load_layout!(&unique_accounts, &[0, 1, 0], 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let mut cursor = AccountsCursor::new(TEST_PROGRAM_ID, account_views);

	assert!(is_duplicate_mutable_account(&cursor.next_mut()));
}

#[test]
fn optional_mutable_alias_is_rejected() {
	let unique_accounts = [writable_account(55)];
	let (_input, mut accounts, count) = load_layout!(&unique_accounts, &[0, 0], 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let mut cursor = AccountsCursor::new(TEST_PROGRAM_ID, account_views);

	assert!(is_duplicate_mutable_account(&cursor.next_mut_opt()));
}

#[test]
fn readonly_aliases_of_a_writable_account_are_allowed() {
	let unique_accounts = [writable_account(56)];
	let (_input, mut accounts, count) = load_layout!(&unique_accounts, &[0, 0], 4);
	let account_views = initialized_account_views(&mut accounts, count);

	let parsed = ReadThenRead::try_from((&TEST_PROGRAM_ID, account_views))
		.unwrap_or_else(|error| panic!("readonly aliases should parse: {error:?}"));

	assert_eq!(parsed.first, parsed.second);
}

#[test]
fn distinct_mutable_remaining_accounts_reject_a_non_adjacent_duplicate() {
	let unique_accounts = [
		writable_account(57),
		writable_account(58),
		writable_account(59),
	];
	let (_input, mut accounts, count) = load_layout!(&unique_accounts, &[0, 1, 2, 1], 6);
	let account_views = initialized_account_views(&mut accounts, count);

	let result = DefaultDistinctRemaining::try_from((&TEST_PROGRAM_ID, account_views));

	assert!(is_duplicate_mutable_account(&result));
}

#[test]
fn send_owned_conserves_lamports_on_success() {
	let unique_accounts = [
		AccountBuilder::new()
			.address(fake_address(14))
			.owner(TEST_PROGRAM_ID)
			.lamports(400)
			.is_writable(true),
		AccountBuilder::new()
			.address(fake_address(15))
			.owner(TEST_PROGRAM_ID)
			.lamports(600)
			.is_writable(true),
	];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let total_before = account_views[0].lamports() + account_views[1].lamports();

	let (sender, recipient) = account_views.split_at_mut(1);
	sender[0]
		.send_owned(&TEST_PROGRAM_ID, 125, &mut recipient[0])
		.unwrap_or_else(|error| panic!("send should succeed: {error:?}"));

	let total_after = account_views[0].lamports() + account_views[1].lamports();
	assert_eq!(account_views[0].lamports(), 275);
	assert_eq!(account_views[1].lamports(), 725);
	assert_eq!(total_after, total_before);
}

#[test]
fn send_owned_overflow_preserves_balances() {
	let unique_accounts = [
		AccountBuilder::new()
			.address(fake_address(16))
			.owner(TEST_PROGRAM_ID)
			.lamports(25)
			.is_writable(true),
		AccountBuilder::new()
			.address(fake_address(17))
			.owner(TEST_PROGRAM_ID)
			.lamports(u64::MAX)
			.is_writable(true),
	];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let sender_before = account_views[0].lamports();
	let recipient_before = account_views[1].lamports();

	let (sender, recipient) = account_views.split_at_mut(1);
	let result = sender[0].send_owned(&TEST_PROGRAM_ID, 1, &mut recipient[0]);
	assert_eq!(result, Err(ProgramError::ArithmeticOverflow));
	assert_eq!(account_views[0].lamports(), sender_before);
	assert_eq!(account_views[1].lamports(), recipient_before);
}

#[test]
fn send_owned_rejects_wrong_owner_without_mutation() {
	let unique_accounts = [
		AccountBuilder::new()
			.address(fake_address(18))
			.owner(system::ID)
			.lamports(400)
			.is_writable(true),
		AccountBuilder::new()
			.address(fake_address(19))
			.owner(TEST_PROGRAM_ID)
			.lamports(600)
			.is_writable(true),
	];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let sender_before = account_views[0].lamports();
	let recipient_before = account_views[1].lamports();
	let (sender, recipient) = account_views.split_at_mut(1);
	let result = sender[0].send_owned(&TEST_PROGRAM_ID, 125, &mut recipient[0]);

	assert_eq!(result, Err(ProgramError::InvalidAccountOwner));
	assert_eq!(account_views[0].lamports(), sender_before);
	assert_eq!(account_views[1].lamports(), recipient_before);
}

#[test]
fn close_with_recipient_conserves_lamports_and_closes_source() {
	let state_bytes = build_balance_state_bytes(33);
	let unique_accounts = [
		AccountBuilder::new()
			.address(fake_address(18))
			.owner(TEST_PROGRAM_ID)
			.lamports(700)
			.data(&state_bytes)
			.is_writable(true),
		AccountBuilder::new()
			.address(fake_address(19))
			.owner(system::ID)
			.lamports(300)
			.is_writable(true),
	];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let total_before = account_views[0].lamports() + account_views[1].lamports();

	let (closing, recipient) = account_views.split_at_mut(1);
	closing[0]
		.close_with_recipient(&TEST_PROGRAM_ID, &mut recipient[0])
		.unwrap_or_else(|error| panic!("close should succeed: {error:?}"));

	let total_after = account_views[0].lamports() + account_views[1].lamports();
	assert_eq!(account_views[0].lamports(), 0);
	assert_eq!(account_views[0].data_len(), 0);
	assert!(account_views[0].is_data_empty());
	assert_eq!(account_views[1].lamports(), 1_000);
	assert_eq!(total_after, total_before);
}

#[test]
fn close_with_recipient_overflow_preserves_balances_and_data() {
	let state_bytes = build_balance_state_bytes(44);
	let unique_accounts = [
		AccountBuilder::new()
			.address(fake_address(20))
			.owner(TEST_PROGRAM_ID)
			.lamports(1)
			.data(&state_bytes)
			.is_writable(true),
		AccountBuilder::new()
			.address(fake_address(21))
			.owner(system::ID)
			.lamports(u64::MAX)
			.is_writable(true),
	];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let source_before = account_views[0].lamports();
	let recipient_before = account_views[1].lamports();
	let data_len_before = account_views[0].data_len();

	let (closing, recipient) = account_views.split_at_mut(1);
	let result = closing[0].close_with_recipient(&TEST_PROGRAM_ID, &mut recipient[0]);
	assert_eq!(result, Err(ProgramError::ArithmeticOverflow));
	assert_eq!(account_views[0].lamports(), source_before);
	assert_eq!(account_views[1].lamports(), recipient_before);
	assert_eq!(account_views[0].data_len(), data_len_before);
	assert!(!account_views[0].is_data_empty());
}

#[test]
fn close_with_recipient_active_borrow_preserves_balances_and_data() {
	let state_bytes = build_balance_state_bytes(55);
	let unique_accounts = [
		AccountBuilder::new()
			.address(fake_address(22))
			.owner(system::ID)
			.lamports(300)
			.is_writable(true),
		AccountBuilder::new()
			.address(fake_address(23))
			.owner(TEST_PROGRAM_ID)
			.lamports(700)
			.data(&state_bytes)
			.is_writable(true),
	];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 1, 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let recipient_before = account_views[0].lamports();
	let source_before = account_views[1].lamports();
	let data_len_before = account_views[1].data_len();
	let (recipient, sources) = account_views.split_at_mut(1);
	let (source, duplicate) = sources.split_at_mut(1);
	let data = duplicate[0]
		.try_borrow()
		.unwrap_or_else(|error| panic!("borrow duplicate account data: {error:?}"));

	let result = source[0].close_with_recipient(&TEST_PROGRAM_ID, &mut recipient[0]);

	assert_eq!(result, Err(ProgramError::AccountBorrowFailed));
	assert_eq!(recipient[0].lamports(), recipient_before);
	assert_eq!(source[0].lamports(), source_before);
	assert_eq!(source[0].data_len(), data_len_before);
	assert!(!source[0].is_data_empty());
	drop(data);
}

#[test]
fn close_helpers_reject_wrong_owner_without_mutation() {
	let state_bytes = build_balance_state_bytes(66);
	let unique_accounts = [
		AccountBuilder::new()
			.address(fake_address(24))
			.owner(system::ID)
			.lamports(700)
			.data(&state_bytes)
			.is_writable(true),
		AccountBuilder::new()
			.address(fake_address(25))
			.owner(system::ID)
			.lamports(300)
			.is_writable(true),
	];

	for zeroed in [false, true] {
		let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 4);
		let account_views = initialized_account_views(&mut accounts, count);
		let source_before = account_views[0].lamports();
		let recipient_before = account_views[1].lamports();
		let data_before = account_views[0]
			.try_borrow()
			.unwrap_or_else(|error| panic!("borrow source data: {error:?}"))
			.to_vec();
		let (source, recipient) = account_views.split_at_mut(1);
		let result = if zeroed {
			source[0].close_account_zeroed(&TEST_PROGRAM_ID, &mut recipient[0])
		} else {
			source[0].close_with_recipient(&TEST_PROGRAM_ID, &mut recipient[0])
		};

		assert_eq!(result, Err(ProgramError::InvalidAccountOwner));
		assert_eq!(source[0].lamports(), source_before);
		assert_eq!(recipient[0].lamports(), recipient_before);
		let data_after = source[0]
			.try_borrow()
			.unwrap_or_else(|error| panic!("borrow source data after rejection: {error:?}"));
		assert_eq!(&*data_after, data_before.as_slice());
	}
}

#[test]
fn assert_type_rejects_wrong_owner_before_trusting_bytes() {
	let unique_accounts = [AccountBuilder::new()
		.address(fake_address(22))
		.owner(system::ID)
		.lamports(100)
		.data(&build_balance_state_bytes(55))
		.is_writable(true)];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let result = account_views[0].assert_type::<BalanceState>(&TEST_PROGRAM_ID);
	assert_eq!(result, Err(ProgramError::InvalidAccountOwner));
}

#[test]
fn assert_type_rejects_wrong_discriminator() {
	let mut wrong_bytes = vec![0u8; BalanceState::SIZE];
	wrong_bytes[0] = 99;
	let unique_accounts = [AccountBuilder::new()
		.address(fake_address(23))
		.owner(TEST_PROGRAM_ID)
		.lamports(100)
		.data(&wrong_bytes)
		.is_writable(true)];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let result = account_views[0].assert_type::<BalanceState>(&TEST_PROGRAM_ID);
	assert_eq!(result, Err(PinaProgramError::InvalidDiscriminator.into()));
}

#[test]
fn assert_type_rejects_short_fixed_account_data_with_an_exact_size_error() {
	let mut short_bytes = build_balance_state_bytes(55);
	short_bytes.pop();
	let unique_accounts = [AccountBuilder::new()
		.address(fake_address(24))
		.owner(TEST_PROGRAM_ID)
		.lamports(100)
		.data(&short_bytes)
		.is_writable(true)];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let result = account_views[0].assert_type::<BalanceState>(&TEST_PROGRAM_ID);

	assert_eq!(result, Err(PinaProgramError::InvalidAccountSize.into()));
}

#[test]
fn assert_type_rejects_long_fixed_account_data_with_an_exact_size_error() {
	let mut long_bytes = build_balance_state_bytes(55);
	long_bytes.push(0);
	let unique_accounts = [AccountBuilder::new()
		.address(fake_address(25))
		.owner(TEST_PROGRAM_ID)
		.lamports(100)
		.data(&long_bytes)
		.is_writable(true)];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let result = account_views[0].assert_type::<BalanceState>(&TEST_PROGRAM_ID);

	assert_eq!(result, Err(PinaProgramError::InvalidAccountSize.into()));
}

#[test]
fn assert_type_rejects_stale_migration_envelopes() {
	let unique_accounts = [
		AccountBuilder::new()
			.address(fake_address(26))
			.owner(TEST_PROGRAM_ID)
			.lamports(100)
			.data(&build_migration_aware_state_bytes(0)),
		AccountBuilder::new()
			.address(fake_address(27))
			.owner(TEST_PROGRAM_ID)
			.lamports(100)
			.data(&build_migration_aware_state_bytes(1)),
		AccountBuilder::new()
			.address(fake_address(28))
			.owner(TEST_PROGRAM_ID)
			.lamports(100)
			.data(&build_migration_aware_state_bytes(2)),
	];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 4);
	let account_views = initialized_account_views(&mut accounts, count);

	assert_eq!(
		account_views[0].assert_type::<MigrationAwareState>(&TEST_PROGRAM_ID),
		Err(PinaProgramError::MigrationRequired.into())
	);
	assert!(
		account_views[1]
			.assert_type::<MigrationAwareState>(&TEST_PROGRAM_ID)
			.is_ok()
	);
	assert_eq!(
		account_views[2].assert_type::<MigrationAwareState>(&TEST_PROGRAM_ID),
		Err(PinaProgramError::InvalidMigrationVersion.into())
	);
}

#[test]
fn fixed_account_loaders_reject_size_mismatches_with_the_exact_size_error() {
	let mut short_bytes = build_balance_state_bytes(55);
	short_bytes.pop();
	let mut long_bytes = build_balance_state_bytes(55);
	long_bytes.push(0);
	let unique_accounts = [
		AccountBuilder::new()
			.address(fake_address(26))
			.owner(TEST_PROGRAM_ID)
			.lamports(100)
			.data(&short_bytes)
			.is_writable(true),
		AccountBuilder::new()
			.address(fake_address(27))
			.owner(TEST_PROGRAM_ID)
			.lamports(100)
			.data(&long_bytes)
			.is_writable(true),
	];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let short_error = account_views[0]
		.as_account::<BalanceState>(&TEST_PROGRAM_ID)
		.err();
	let long_error = account_views[1]
		.as_account::<BalanceState>(&TEST_PROGRAM_ID)
		.err();

	assert_eq!(
		short_error,
		Some(PinaProgramError::InvalidAccountSize.into())
	);
	assert_eq!(
		long_error,
		Some(PinaProgramError::InvalidAccountSize.into())
	);
}

#[test]
fn mutable_fixed_account_loader_rejects_size_mismatch_without_mutation() {
	let mut short_bytes = build_balance_state_bytes(55);
	short_bytes.pop();
	let original = short_bytes.clone();
	let unique_accounts = [AccountBuilder::new()
		.address(fake_address(28))
		.owner(TEST_PROGRAM_ID)
		.lamports(100)
		.data(&short_bytes)
		.is_writable(true)];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let error = account_views[0]
		.as_account_mut::<BalanceState>(&TEST_PROGRAM_ID)
		.err();

	assert_eq!(error, Some(PinaProgramError::InvalidAccountSize.into()));
	let data = account_views[0]
		.try_borrow()
		.unwrap_or_else(|error| panic!("borrow unchanged account data: {error:?}"));
	assert_eq!(&*data, &original);
}

#[test]
fn assert_program_rejects_wrong_identity_and_non_executable_targets() {
	let unique_accounts = [
		AccountBuilder::new()
			.address(fake_address(24))
			.owner(TEST_PROGRAM_ID)
			.lamports(0)
			.executable(true),
		AccountBuilder::new()
			.address(system::ID)
			.owner(TEST_PROGRAM_ID)
			.lamports(0)
			.executable(false),
	];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 4);
	let account_views = initialized_account_views(&mut accounts, count);

	assert_eq!(
		account_views[0].assert_program(&system::ID),
		Err(ProgramError::InvalidAccountData)
	);
	assert_eq!(
		account_views[1].assert_program(&system::ID),
		Err(ProgramError::InvalidAccountData)
	);
}

#[test]
fn account_validation_accepts_matching_metadata() {
	let address = fake_address(30);
	let unique_accounts = [AccountBuilder::new()
		.address(address)
		.owner(SYSVAR_OWNER)
		.executable(true)];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let account = &account_views[0];

	assert!(account.assert_executable().is_ok());
	assert!(account.assert_program(&address).is_ok());
	assert!(account.assert_empty().is_ok());
	assert!(account.assert_sysvar(&address).is_ok());
	assert_eq!(
		account.assert_sysvar(&fake_address(39)),
		Err(ProgramError::InvalidAccountData)
	);
	assert!(account.assert_owners(&[SYSVAR_OWNER]).is_ok());
}

/// The validations whose message only restates their error still fail with
/// that error when the message is not logged.
#[test]
fn account_validation_rejects_empty_and_foreign_owned_accounts() {
	let unique_accounts = [
		AccountBuilder::new()
			.address(fake_address(31))
			.owner(SYSVAR_OWNER),
		AccountBuilder::new()
			.address(fake_address(32))
			.owner(SYSVAR_OWNER)
			.data(&[1]),
	];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let (empty, filled) = (&account_views[0], &account_views[1]);

	assert_eq!(
		empty.assert_not_empty().err(),
		Some(ProgramError::UninitializedAccount)
	);
	assert_eq!(
		filled.assert_empty().err(),
		Some(ProgramError::AccountAlreadyInitialized)
	);
	assert_eq!(
		empty.assert_owners(&[TEST_PROGRAM_ID]).err(),
		Some(ProgramError::InvalidAccountOwner)
	);
}

#[test]
fn non_canonical_pda_requires_explicit_bump_verification() {
	let (seed_bytes, _canonical_address, canonical_bump, non_canonical_address, non_canonical_bump) =
		find_non_canonical_pda_fixture();
	let unique_accounts = [AccountBuilder::new()
		.address(non_canonical_address)
		.owner(TEST_PROGRAM_ID)
		.lamports(1)
		.is_writable(true)];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let canonical_seeds: &[&[u8]] = &[b"noncanonical", &seed_bytes];
	let bump_seed = [non_canonical_bump];
	let seeds_with_bump: &[&[u8]] = &[b"noncanonical", &seed_bytes, &bump_seed];

	assert!(
		account_views[0]
			.assert_seeds_with_bump(seeds_with_bump, &TEST_PROGRAM_ID)
			.is_ok(),
		"stored non-canonical bump should still derive a valid PDA"
	);
	assert_eq!(
		account_views[0].assert_seeds(canonical_seeds, &TEST_PROGRAM_ID),
		Err(ProgramError::InvalidSeeds)
	);
	assert_eq!(
		account_views[0].assert_canonical_bump(canonical_seeds, &TEST_PROGRAM_ID),
		Err(ProgramError::InvalidSeeds)
	);
	// Exceeding MAX_SEEDS / MAX_SEEDS - 1 triggers the derivation-failure paths.
	let too_many_seeds: [&[u8]; 17] = [b"s"; 17];
	assert_eq!(
		account_views[0].assert_seeds_with_bump(&too_many_seeds, &TEST_PROGRAM_ID),
		Err(ProgramError::InvalidSeeds)
	);
	assert_eq!(
		account_views[0].assert_canonical_bump(&too_many_seeds[..16], &TEST_PROGRAM_ID),
		Err(ProgramError::InvalidSeeds)
	);
	// Valid bump seeds deriving a different address reject with `InvalidSeeds`.
	let other_bump = [canonical_bump];
	let other_seeds_with_bump: &[&[u8]] = &[b"noncanonical", &seed_bytes, &other_bump];
	assert_eq!(
		account_views[0].assert_seeds_with_bump(other_seeds_with_bump, &TEST_PROGRAM_ID),
		Err(ProgramError::InvalidSeeds)
	);
	// Mismatched data length, non-executable, and sysvar owner/address fail with the expected errors.
	assert_eq!(
		account_views[0].assert_data_len(4),
		Err(ProgramError::InvalidAccountData)
	);
	assert_eq!(
		account_views[0].assert_executable(),
		Err(ProgramError::InvalidAccountData)
	);
	assert_eq!(
		account_views[0].assert_sysvar(&non_canonical_address),
		Err(ProgramError::InvalidAccountOwner)
	);
	assert_ne!(canonical_bump, non_canonical_bump);
}

// Token balance overflow and insufficient-funds semantics are enforced by the
// SPL Token programs during CPI. This suite focuses on the invariants that
// Pina itself owns: token account identity, owner allowlists, and ATA checks.
#[cfg(feature = "token")]
#[test]
fn token_loaders_reject_spoofed_program_owners() {
	let mint = fake_address(25);
	let owner = fake_address(26);
	let mint_data = build_token_mint_bytes(6, 1_000);
	let account_data = build_token_account_bytes(&mint, &owner, 55);
	let unique_accounts = [
		AccountBuilder::new()
			.address(fake_address(27))
			.owner(system::ID)
			.lamports(1)
			.data(&mint_data),
		AccountBuilder::new()
			.address(fake_address(28))
			.owner(system::ID)
			.lamports(1)
			.data(&account_data),
		AccountBuilder::new()
			.address(fake_address(29))
			.owner(token::ID)
			.lamports(1)
			.data(&mint_data),
		AccountBuilder::new()
			.address(fake_address(30))
			.owner(token::ID)
			.lamports(1)
			.data(&account_data),
	];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 8);
	let account_views = initialized_account_views(&mut accounts, count);

	assert!(matches!(
		account_views[0].as_token_mint(),
		Err(ProgramError::IncorrectProgramId)
	));
	assert!(matches!(
		account_views[1].as_token_account(),
		Err(ProgramError::IncorrectProgramId)
	));
	assert!(matches!(
		account_views[2].as_token_2022_mint(),
		Err(ProgramError::IncorrectProgramId)
	));
	assert!(matches!(
		account_views[3].as_token_2022_account(),
		Err(ProgramError::IncorrectProgramId)
	));
}

#[cfg(feature = "token")]
#[test]
fn upstream_account_view_token_parsers_reject_spoofed_owners() {
	let mint = fake_address(42);
	let wallet = fake_address(43);
	let mint_data = build_token_mint_bytes(6, 1_000);
	let account_data = build_token_account_bytes(&mint, &wallet, 55);
	let unique_accounts = [
		AccountBuilder::new()
			.address(fake_address(44))
			.owner(system::ID)
			.lamports(1)
			.data(&mint_data),
		AccountBuilder::new()
			.address(fake_address(45))
			.owner(system::ID)
			.lamports(1)
			.data(&account_data),
	];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 4);
	let account_views = initialized_account_views(&mut accounts, count);

	assert!(matches!(
		token::state::Mint::from_account_view(&account_views[0]),
		Err(ProgramError::IncorrectProgramId)
	));
	assert!(matches!(
		token::state::TokenAccount::from_account_view(&account_views[1]),
		Err(ProgramError::IncorrectProgramId)
	));
}

#[cfg(feature = "token")]
#[test]
fn associated_token_loader_rejects_wrong_ata_address() {
	let wallet = fake_address(31);
	let mint = fake_address(32);
	let wrong_ata = fake_address(33);
	let unique_accounts = [AccountBuilder::new()
		.address(wrong_ata)
		.owner(token::ID)
		.lamports(1)
		.data(&build_token_account_bytes(&mint, &wallet, 99))
		.is_writable(true)];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let result = account_views[0].as_associated_token_account(&wallet, &mint, &token::ID);
	assert!(matches!(result, Err(ProgramError::InvalidSeeds)));
}

#[cfg(feature = "token")]
#[test]
fn associated_token_loader_rejects_spoofed_program_owner() {
	let wallet = fake_address(34);
	let mint = fake_address(35);
	let (ata, _) = try_get_associated_token_address(&wallet, &mint, &token::ID)
		.unwrap_or_else(|| panic!("failed to derive ATA"));
	let unique_accounts = [AccountBuilder::new()
		.address(ata)
		.owner(system::ID)
		.lamports(1)
		.data(&build_token_account_bytes(&mint, &wallet, 99))];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let result = account_views[0].as_associated_token_account(&wallet, &mint, &token::ID);

	assert!(matches!(result, Err(ProgramError::IncorrectProgramId)));
}

#[cfg(feature = "token")]
#[test]
fn associated_token_loader_rejects_spoofed_wallet_in_data() {
	let wallet = fake_address(36);
	let spoofed_wallet = fake_address(37);
	let mint = fake_address(38);
	let (ata, _) = try_get_associated_token_address(&wallet, &mint, &token::ID)
		.unwrap_or_else(|| panic!("failed to derive ATA"));
	let unique_accounts = [AccountBuilder::new()
		.address(ata)
		.owner(token::ID)
		.lamports(1)
		.data(&build_token_account_bytes(&mint, &spoofed_wallet, 99))];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let result = account_views[0].as_associated_token_account(&wallet, &mint, &token::ID);

	assert!(matches!(result, Err(ProgramError::InvalidAccountData)));
}

#[cfg(feature = "token")]
#[test]
fn associated_token_loader_rejects_spoofed_mint_in_data() {
	let wallet = fake_address(39);
	let mint = fake_address(40);
	let spoofed_mint = fake_address(41);
	let (ata, _) = try_get_associated_token_address(&wallet, &mint, &token_2022::ID)
		.unwrap_or_else(|| panic!("failed to derive ATA"));
	let unique_accounts = [AccountBuilder::new()
		.address(ata)
		.owner(token_2022::ID)
		.lamports(1)
		.data(&build_token_account_bytes(&spoofed_mint, &wallet, 99))];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 4);
	let account_views = initialized_account_views(&mut accounts, count);
	let result = account_views[0].as_associated_token_account(&wallet, &mint, &token_2022::ID);

	assert!(matches!(result, Err(ProgramError::InvalidAccountData)));
}

/// A program declared with `nostd_entrypoint_legacy!`, so its generated
/// `entrypoint` symbol can be run over legacy loader-format input with a
/// bounded account array.
mod declared_entrypoint {
	use core::sync::atomic::AtomicUsize;
	use core::sync::atomic::Ordering;

	use super::*;

	/// How many accounts the last invocation received.
	pub(super) static SEEN_ACCOUNTS: AtomicUsize = AtomicUsize::new(0);

	/// Succeeds on empty data, fails with the custom code a one-byte payload
	/// names, and rejects anything longer.
	fn process(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
		assert_eq!(program_id, &TEST_PROGRAM_ID);
		SEEN_ACCOUNTS.store(accounts.len(), Ordering::SeqCst);

		match data {
			[] => Ok(()),
			[code] => Err(ProgramError::Custom(u32::from(*code))),
			_ => Err(ProgramError::InvalidInstructionData),
		}
	}

	pina::nostd_entrypoint_legacy!(process, 2);
}

/// The declared entrypoint hands the program only its array's accounts, finds
/// the instruction data past the skipped ones, and returns the program's
/// result as the same status `u64::from(ProgramError)` produces.
#[test]
fn declared_entrypoint_runs_the_program_and_returns_its_status() {
	let accounts = [
		writable_account(1),
		writable_account(2),
		writable_account(3),
	];
	let cases: [(&[u8], u64); 4] = [
		(&[], 0),
		(&[7], 7),
		(&[0], u64::from(ProgramError::Custom(0))),
		(&[1, 2], u64::from(ProgramError::InvalidInstructionData)),
	];

	for (data, status) in cases {
		let mut input = unsafe { create_test_input(&accounts, 0, data) };
		let returned = unsafe { declared_entrypoint::entrypoint(input.as_mut_ptr()) };

		assert_eq!(returned, status, "instruction data {data:?}");
		assert_eq!(
			declared_entrypoint::SEEN_ACCOUNTS.load(core::sync::atomic::Ordering::SeqCst),
			2
		);
	}
}

#[test]
fn load_account_inlined_helpers_enforce_owner_writable_size_borrow_and_discriminator()
-> ProgramResult {
	let mut valid_bytes = [0_u8; BalanceState::SIZE];
	BalanceState::initialize(&mut valid_bytes, |state| {
		state.amount.set(77);
		Ok(())
	})?;

	let mut wrong_disc = valid_bytes;
	wrong_disc[0] = 99;
	let wrong_size = [valid_bytes[0]; BalanceState::SIZE - 1];

	let unique_accounts = [
		AccountBuilder::new()
			.address(fake_address(80))
			.owner(TEST_PROGRAM_ID)
			.lamports(100)
			.data(&valid_bytes)
			.is_writable(true),
		AccountBuilder::new()
			.address(fake_address(81))
			.owner(TEST_PROGRAM_ID)
			.lamports(100)
			.data(&valid_bytes)
			.is_writable(false),
		AccountBuilder::new()
			.address(fake_address(82))
			.owner(SYSVAR_OWNER)
			.lamports(100)
			.data(&valid_bytes)
			.is_writable(true),
		AccountBuilder::new()
			.address(fake_address(83))
			.owner(TEST_PROGRAM_ID)
			.lamports(100)
			.data(&wrong_size)
			.is_writable(true),
		AccountBuilder::new()
			.address(fake_address(84))
			.owner(TEST_PROGRAM_ID)
			.lamports(100)
			.data(&wrong_disc)
			.is_writable(true),
	];

	let (_input, mut accounts, count) = load_accounts!(&unique_accounts, 0, 8);
	let views = initialized_account_views(&mut accounts, count);

	// Happy path immutable and mutable loads.
	{
		let state = __load_account_inlined::<BalanceState>(&views[0], &TEST_PROGRAM_ID)?;
		assert_eq!(state.amount.get(), 77);
	}
	{
		let mut state =
			__load_account_mut_inlined::<BalanceState>(&mut views[0], &TEST_PROGRAM_ID)?;
		state.amount.set(88);
	}
	{
		let state = __load_account_inlined::<BalanceState>(&views[0], &TEST_PROGRAM_ID)?;
		assert_eq!(state.amount.get(), 88);
	}

	// Read-only account rejected by mutable loader, accepted by immutable loader.
	assert!(__load_account_inlined::<BalanceState>(&views[1], &TEST_PROGRAM_ID).is_ok());
	assert_eq!(
		__load_account_mut_inlined::<BalanceState>(&mut views[1], &TEST_PROGRAM_ID).err(),
		Some(ProgramError::InvalidAccountData)
	);

	// Foreign owner rejected by both loaders.
	assert_eq!(
		__load_account_inlined::<BalanceState>(&views[2], &TEST_PROGRAM_ID).err(),
		Some(ProgramError::InvalidAccountOwner)
	);
	assert_eq!(
		__load_account_mut_inlined::<BalanceState>(&mut views[2], &TEST_PROGRAM_ID).err(),
		Some(ProgramError::InvalidAccountOwner)
	);

	// Wrong size rejected by both loaders.
	assert_eq!(
		__load_account_inlined::<BalanceState>(&views[3], &TEST_PROGRAM_ID).err(),
		Some(PinaProgramError::InvalidAccountSize.into())
	);
	assert_eq!(
		__load_account_mut_inlined::<BalanceState>(&mut views[3], &TEST_PROGRAM_ID).err(),
		Some(PinaProgramError::InvalidAccountSize.into())
	);

	// Wrong discriminator rejected by both loaders.
	assert_eq!(
		__load_account_inlined::<BalanceState>(&views[4], &TEST_PROGRAM_ID).err(),
		Some(ProgramError::InvalidAccountData)
	);
	assert_eq!(
		__load_account_mut_inlined::<BalanceState>(&mut views[4], &TEST_PROGRAM_ID).err(),
		Some(ProgramError::InvalidAccountData)
	);

	// Active mutable borrow rejected with `AccountBorrowFailed`.
	let mut alias = views[0];
	let _guard = alias.try_borrow_mut()?;
	assert_eq!(
		__load_account_inlined::<BalanceState>(&views[0], &TEST_PROGRAM_ID).err(),
		Some(ProgramError::AccountBorrowFailed)
	);
	assert_eq!(
		__load_account_mut_inlined::<BalanceState>(&mut views[0], &TEST_PROGRAM_ID).err(),
		Some(ProgramError::AccountBorrowFailed)
	);

	Ok(())
}
