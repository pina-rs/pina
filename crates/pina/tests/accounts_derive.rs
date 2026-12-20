#![allow(unsafe_code)]

use core::alloc::Layout;
use core::ptr::copy_nonoverlapping;
use std::alloc::alloc;
use std::alloc::dealloc;
use std::mem::MaybeUninit;
use std::vec;

use pina::entrypoint::NON_DUP_MARKER;
use pina::entrypoint::deserialize;
use pina::*;
use pinocchio::account::MAX_PERMITTED_DATA_INCREASE;

#[derive(Accounts, Debug)]
#[pina(crate = pina)]
struct TestAccounts<'a> {
	pub one: &'a AccountView,
	pub two: &'a AccountView,
}

#[derive(Accounts)]
#[pina(crate = pina)]
struct TestAccountsRemaining<'a> {
	pub one: &'a AccountView,
	#[pina(remaining)]
	pub remaining: &'a [AccountView],
}

#[derive(Accounts, Debug)]
#[pina(crate = pina)]
struct TestAccountsMut<'a> {
	pub one: &'a mut AccountView,
	pub two: &'a mut AccountView,
}

#[derive(Accounts, Debug)]
#[pina(crate = pina)]
struct NestedAccounts<'a> {
	pub two: &'a AccountView,
	pub three: &'a mut AccountView,
}

#[derive(Accounts, Debug)]
#[pina(crate = pina)]
struct ParentAccounts<'a> {
	pub one: &'a AccountView,
	pub nested: NestedAccounts<'a>,
}

#[cfg(feature = "validation")]
struct HandWrittenNestedAccounts<'a> {
	pub account: &'a AccountView,
}

#[cfg(feature = "validation")]
impl<'a> ParseAccounts<'a> for HandWrittenNestedAccounts<'a> {
	fn parse_accounts(cursor: &mut AccountsCursor<'a>) -> Result<Self, ProgramError> {
		Ok(Self {
			account: cursor.next()?,
		})
	}
}

#[cfg(feature = "validation")]
#[derive(Accounts)]
#[pina(crate = pina)]
struct ParentWithHandWrittenNestedAccounts<'a> {
	pub nested: HandWrittenNestedAccounts<'a>,
}

#[cfg(feature = "validation")]
#[derive(Accounts)]
#[pina(crate = pina)]
struct ValidatedNestedAccounts<'a> {
	#[pina(validate(signer))]
	pub authority: &'a AccountView,
}

#[cfg(feature = "validation")]
#[derive(Accounts)]
#[pina(crate = pina)]
struct ParentWithValidatedNestedAccounts<'a> {
	pub nested: ValidatedNestedAccounts<'a>,
}

#[cfg(feature = "validation")]
#[derive(Accounts)]
#[pina(crate = pina, validate(with = validate_accounts_hook))]
struct ValidatedAccounts<'a> {
	#[pina(validate(signer, address = EXPECTED_SIGNER))]
	pub signer: &'a AccountView,
	#[pina(validate(distinct_from = signer, not_empty))]
	pub data: &'a AccountView,
}

// Keep the complete declarative account vocabulary type-checked. Individual
// runtime behavior is covered by the underlying AccountInfoValidation tests.
#[cfg(feature = "validation")]
#[derive(Accounts)]
#[pina(crate = pina)]
#[allow(dead_code)]
struct AccountValidationVocabulary<'a> {
	#[pina(validate(
		writable,
		addresses = [EXPECTED_SIGNER, MOCK_PROGRAM_ID],
		owners = [EXPECTED_SIGNER, MOCK_PROGRAM_ID],
		data_len = 0,
		error = ProgramError::Custom(52)
	))]
	pub shared_writable: &'a AccountView,
	#[pina(validate(executable))]
	pub executable: &'a AccountView,
	#[pina(validate(program = system::ID))]
	pub system_program: &'a AccountView,
	#[pina(validate(empty))]
	pub empty: &'a AccountView,
	// Optional fields are declarable only in trailing positions: an absent
	// optional consumes its program-address filler slot, so a positional field
	// after one would shift bindings at runtime.
	#[pina(validate(sysvar = CLOCK_SYSVAR_ID))]
	pub clock: Option<&'a AccountView>,
}

#[cfg(feature = "validation")]
fn validate_accounts_hook(accounts: &ValidatedAccounts<'_>) -> ProgramResult {
	if accounts.data.data_len() == 1 {
		Ok(())
	} else {
		Err(ProgramError::Custom(51))
	}
}

#[derive(Accounts)]
#[pina(crate = pina)]
struct TestAccountsRemainingMut<'a> {
	pub one: &'a mut AccountView,
	#[pina(remaining)]
	pub remaining: &'a mut [AccountView],
}

#[derive(Accounts)]
#[pina(crate = pina)]
struct TestAccountsRemainingMutExplicitDistinct<'a> {
	pub one: &'a AccountView,
	#[pina(remaining, distinct)]
	pub remaining: &'a mut [AccountView],
}

#[test]
fn test_accounts_derive_exact() {
	let ix_data = [3u8; 100];

	// Input with 2 accounts.
	let mut input = create_input(2, &ix_data);
	let mut accounts = [UNINIT; 2];

	let count = unsafe { deserialize(input.as_mut_ptr(), &mut accounts) }.1;
	let accounts: &mut [AccountView] =
		unsafe { core::slice::from_raw_parts_mut(accounts.as_mut_ptr().cast(), count) };
	let one_ptr = core::ptr::addr_of!(accounts[0]);
	let two_ptr = core::ptr::addr_of!(accounts[1]);

	let test_accounts = TestAccounts::try_from_account_infos(&MOCK_PROGRAM_ID, accounts).unwrap();
	assert_eq!(test_accounts.one as *const AccountView, one_ptr);
	assert_eq!(test_accounts.two as *const AccountView, two_ptr);
}

#[test]
fn test_accounts_derive_exact_not_enough() {
	let ix_data = [3u8; 100];

	// Input with 1 account
	let mut input = create_input(1, &ix_data);
	let mut accounts = [UNINIT; 1];

	let count = unsafe { deserialize(input.as_mut_ptr(), &mut accounts) }.1;
	let not_enough_accounts: &mut [AccountView] =
		unsafe { core::slice::from_raw_parts_mut(accounts.as_mut_ptr().cast(), count) };

	let result = TestAccounts::try_from_account_infos(&MOCK_PROGRAM_ID, not_enough_accounts);
	assert!(matches!(result, Err(ProgramError::NotEnoughAccountKeys)));
}

#[test]
fn test_accounts_derive_exact_excess() {
	let ix_data = [3u8; 100];

	// Input with 4 accounts
	let mut input = create_input(4, &ix_data);
	let mut accounts = [UNINIT; 4];

	let count = unsafe { deserialize(input.as_mut_ptr(), &mut accounts) }.1;
	let too_many_accounts: &mut [AccountView] =
		unsafe { core::slice::from_raw_parts_mut(accounts.as_mut_ptr().cast(), count) };

	let result = TestAccounts::try_from_account_infos(&MOCK_PROGRAM_ID, too_many_accounts);
	assert!(result.is_err_and(|error| error.eq(&PinaProgramError::TooManyAccountKeys.into())));
}

#[test]
fn test_accounts_derive_remaining_excess() {
	// Input with 20 accounts.
	let ix_data = [3u8; 100];
	let mut input = create_input(20, &ix_data);
	let mut accounts = [UNINIT; 20];

	let count = unsafe { deserialize(input.as_mut_ptr(), &mut accounts) }.1;
	let accounts: &mut [AccountView] =
		unsafe { core::slice::from_raw_parts_mut(accounts.as_mut_ptr().cast(), count) };
	let one_ptr = core::ptr::addr_of!(accounts[0]);

	let test_accounts =
		TestAccountsRemaining::try_from_account_infos(&MOCK_PROGRAM_ID, accounts).unwrap();
	assert_eq!(test_accounts.one as *const AccountView, one_ptr);
	assert_eq!(test_accounts.remaining.len(), 19);
}

#[test]
fn test_accounts_derive_immutable_remaining_accepts_readonly_accounts() {
	let ix_data = [3u8; 100];
	let mut input = create_input_with_writability(3, &ix_data, |index| index == 0);
	let mut accounts = [UNINIT; 3];

	let count = unsafe { deserialize(input.as_mut_ptr(), &mut accounts) }.1;
	let accounts: &mut [AccountView] =
		unsafe { core::slice::from_raw_parts_mut(accounts.as_mut_ptr().cast(), count) };

	let test_accounts =
		TestAccountsRemaining::try_from_account_infos(&MOCK_PROGRAM_ID, accounts).unwrap();
	assert_eq!(test_accounts.remaining.len(), 2);
	assert!(
		test_accounts
			.remaining
			.iter()
			.all(|account| !account.is_writable())
	);
}

#[test]
fn test_accounts_derive_remaining_exact() {
	// Input with 1 accounts.
	let ix_data = [3u8; 100];
	let mut input = create_input(1, &ix_data);
	let mut accounts = [UNINIT; 1];

	let count = unsafe { deserialize(input.as_mut_ptr(), &mut accounts) }.1;
	let accounts: &mut [AccountView] =
		unsafe { core::slice::from_raw_parts_mut(accounts.as_mut_ptr().cast(), count) };
	let one_ptr = core::ptr::addr_of!(accounts[0]);

	let test_accounts =
		TestAccountsRemaining::try_from_account_infos(&MOCK_PROGRAM_ID, accounts).unwrap();
	assert_eq!(test_accounts.one as *const AccountView, one_ptr);
	assert_eq!(test_accounts.remaining.len(), 0);
}

#[test]
fn test_accounts_derive_exact_mutable() {
	let ix_data = [3u8; 100];
	let mut input = create_input(2, &ix_data);
	let mut accounts = [UNINIT; 2];

	let count = unsafe { deserialize(input.as_mut_ptr(), &mut accounts) }.1;
	let accounts: &mut [AccountView] =
		unsafe { core::slice::from_raw_parts_mut(accounts.as_mut_ptr().cast(), count) };
	let one_ptr = core::ptr::addr_of_mut!(accounts[0]);
	let two_ptr = core::ptr::addr_of_mut!(accounts[1]);

	let test_accounts =
		TestAccountsMut::try_from_account_infos(&MOCK_PROGRAM_ID, accounts).unwrap();
	assert_eq!(test_accounts.one as *mut AccountView, one_ptr);
	assert_eq!(test_accounts.two as *mut AccountView, two_ptr);
}

#[test]
fn test_accounts_derive_remaining_mutable() {
	let ix_data = [3u8; 100];
	let mut input = create_input(4, &ix_data);
	let mut accounts = [UNINIT; 4];

	let count = unsafe { deserialize(input.as_mut_ptr(), &mut accounts) }.1;
	let accounts: &mut [AccountView] =
		unsafe { core::slice::from_raw_parts_mut(accounts.as_mut_ptr().cast(), count) };
	let one_ptr = core::ptr::addr_of_mut!(accounts[0]);

	let test_accounts =
		TestAccountsRemainingMut::try_from_account_infos(&MOCK_PROGRAM_ID, accounts).unwrap();
	assert_eq!(test_accounts.one as *mut AccountView, one_ptr);
	assert_eq!(test_accounts.remaining.len(), 3);
}

#[test]
fn test_accounts_derive_mutable_remaining_rejects_readonly_accounts() {
	let ix_data = [3u8; 100];
	let mut input = create_input_with_writability(3, &ix_data, |index| index != 2);
	let mut accounts = [UNINIT; 3];

	let count = unsafe { deserialize(input.as_mut_ptr(), &mut accounts) }.1;
	let accounts: &mut [AccountView] =
		unsafe { core::slice::from_raw_parts_mut(accounts.as_mut_ptr().cast(), count) };

	let result = TestAccountsRemainingMut::try_from_account_infos(&MOCK_PROGRAM_ID, accounts);
	assert!(matches!(result, Err(ProgramError::InvalidAccountData)));
}

#[test]
fn test_accounts_derive_explicit_distinct_accepts_unique_accounts() {
	let ix_data = [3u8; 100];
	let mut input = create_input(4, &ix_data);
	let mut accounts = [UNINIT; 4];

	let count = unsafe { deserialize(input.as_mut_ptr(), &mut accounts) }.1;
	let accounts: &mut [AccountView] =
		unsafe { core::slice::from_raw_parts_mut(accounts.as_mut_ptr().cast(), count) };

	let parsed = TestAccountsRemainingMutExplicitDistinct::try_from_account_infos(
		&MOCK_PROGRAM_ID,
		accounts,
	)
	.unwrap();
	assert_ne!(parsed.one.address(), parsed.remaining[0].address());
	assert_eq!(parsed.remaining.len(), 3);
}

#[test]
fn test_accounts_derive_explicit_distinct_rejects_readonly_accounts() {
	let ix_data = [3u8; 100];
	let mut input = create_input_with_writability(3, &ix_data, |index| index != 2);
	let mut accounts = [UNINIT; 3];

	let count = unsafe { deserialize(input.as_mut_ptr(), &mut accounts) }.1;
	let accounts: &mut [AccountView] =
		unsafe { core::slice::from_raw_parts_mut(accounts.as_mut_ptr().cast(), count) };

	let result = TestAccountsRemainingMutExplicitDistinct::try_from_account_infos(
		&MOCK_PROGRAM_ID,
		accounts,
	);
	assert!(matches!(result, Err(ProgramError::InvalidAccountData)));
}

#[test]
fn test_accounts_derive_nested_loader_order() {
	let ix_data = [3u8; 100];
	let mut input = create_input(3, &ix_data);
	let mut accounts = [UNINIT; 3];

	let count = unsafe { deserialize(input.as_mut_ptr(), &mut accounts) }.1;
	let accounts: &mut [AccountView] =
		unsafe { core::slice::from_raw_parts_mut(accounts.as_mut_ptr().cast(), count) };
	let one_ptr = core::ptr::addr_of!(accounts[0]);
	let two_ptr = core::ptr::addr_of!(accounts[1]);
	let three_ptr = core::ptr::addr_of_mut!(accounts[2]);

	let test_accounts = ParentAccounts::try_from_account_infos(&MOCK_PROGRAM_ID, accounts).unwrap();
	assert_eq!(test_accounts.one as *const AccountView, one_ptr);
	assert_eq!(test_accounts.nested.two as *const AccountView, two_ptr);
	assert_eq!(test_accounts.nested.three as *mut AccountView, three_ptr);
}

#[cfg(feature = "validation")]
#[test]
fn nested_validation_accepts_a_hand_written_parser_without_pina_validate() {
	let mut input = create_input_with_layout(1, &[], |_| false, |_| false, unique_keys);
	let mut accounts = [UNINIT; 1];
	// SAFETY: the buffer encodes exactly one account.
	let accounts = unsafe { slice_input(&mut input, &mut accounts) };

	let parsed =
		ParentWithHandWrittenNestedAccounts::try_from_account_infos(&MOCK_PROGRAM_ID, accounts)
			.unwrap();
	assert_eq!(parsed.nested.account.address(), &key_from_byte(1));
}

#[cfg(feature = "validation")]
#[test]
fn nested_validation_delegates_to_generated_account_rules() {
	let mut input = create_input_with_layout(1, &[], |_| false, |_| false, unique_keys);
	let mut accounts = [UNINIT; 1];
	// SAFETY: the buffer encodes exactly one account.
	let accounts = unsafe { slice_input(&mut input, &mut accounts) };

	let result =
		ParentWithValidatedNestedAccounts::try_from_account_infos(&MOCK_PROGRAM_ID, accounts);
	assert!(matches!(
		result,
		Err(ProgramError::MissingRequiredSignature)
	));
}

/// The mock program ID used for testing.
const MOCK_PROGRAM_ID: Address = Address::new_from_array([5u8; 32]);
#[cfg(feature = "validation")]
const EXPECTED_SIGNER: Address = Address::new_from_array([7u8; 32]);
#[cfg(feature = "validation")]
#[allow(dead_code)]
const CLOCK_SYSVAR_ID: Address = address!("SysvarC1ock11111111111111111111111111111111");
/// `assert_eq(core::mem::align_of::<u128>(), 8)` is true for BPF but not
/// for some host machines.
const BPF_ALIGN_OF_U128: usize = 8;
/// An uninitialized account view.
const UNINIT: MaybeUninit<AccountView> = MaybeUninit::<AccountView>::uninit();
/// The "static" size of an account in the input buffer.
///
/// This is the size of the account header plus the maximum permitted data
/// increase.
const STATIC_ACCOUNT_DATA: usize = 88 + MAX_PERMITTED_DATA_INCREASE;

/// Struct representing a memory region with a specific alignment.
struct AlignedMemory {
	ptr: *mut u8,
	layout: Layout,
}

impl AlignedMemory {
	pub fn new(len: usize) -> Self {
		let layout = Layout::from_size_align(len, BPF_ALIGN_OF_U128).unwrap();
		// SAFETY: `align` is set to `BPF_ALIGN_OF_U128`.
		unsafe {
			let ptr = alloc(layout);
			if ptr.is_null() {
				std::alloc::handle_alloc_error(layout);
			}
			AlignedMemory { ptr, layout }
		}
	}

	/// Write data to the memory region at the specified offset.
	pub fn write(&mut self, data: &[u8], offset: usize) {
		let end = offset
			.checked_add(data.len())
			.expect("input offset overflow");
		assert!(end <= self.layout.size(), "write exceeds input allocation");

		// SAFETY: the bounds check above keeps the write within the allocation,
		// and source and destination cannot overlap.
		unsafe {
			copy_nonoverlapping(data.as_ptr(), self.ptr.add(offset), data.len());
		}
	}

	/// Return a mutable pointer to the memory region.
	pub fn as_mut_ptr(&mut self) -> *mut u8 {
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

/// Creates an input buffer with a specified number of accounts and instruction
/// data.
///
/// This function mimics the input buffer created by the SVM loader.  Each
/// account created has zeroed data, apart from the `data_len` field, which is
/// set to the index of the account.
fn create_input(accounts: usize, instruction_data: &[u8]) -> AlignedMemory {
	create_input_with_writability(accounts, instruction_data, |_| true)
}

/// Creates an input buffer with per-account writable flags.
fn create_input_with_writability(
	accounts: usize,
	instruction_data: &[u8],
	is_writable: impl Fn(usize) -> bool,
) -> AlignedMemory {
	create_input_with_layout(
		accounts,
		instruction_data,
		is_writable,
		|_| false,
		|i| {
			let mut bytes = [0u8; 32];
			// Preserve the historical unique-first-byte addressing used by the
			// duplicate-mutable-account tests.
			bytes[0] = (i + 1) as u8;
			Address::new_from_array(bytes)
		},
	)
}

/// Creates an input buffer with per-account writable, signer, and address
/// configuration.
///
/// This function mimics the input buffer created by the SVM loader. Each
/// account has zeroed data apart from the `data_len` field, which is set to
/// the index of the account.
fn create_input_with_layout(
	accounts: usize,
	instruction_data: &[u8],
	is_writable: impl Fn(usize) -> bool,
	is_signer: impl Fn(usize) -> bool,
	key: impl Fn(usize) -> Address,
) -> AlignedMemory {
	let mut input = AlignedMemory::new(1_000_000_000);
	// Number of accounts.
	input.write(&(accounts as u64).to_le_bytes(), 0);
	let mut offset = size_of::<u64>();

	for i in 0..accounts {
		// Account data.
		let mut account = [0u8; STATIC_ACCOUNT_DATA + size_of::<u64>()];
		account[0] = NON_DUP_MARKER;
		account[1] = u8::from(is_signer(i));
		account[2] = u8::from(is_writable(i));
		// Give each account its configured address so alias checks and
		// optional-slot sentinels behave deterministically.
		account[8..40].copy_from_slice(key(i).as_ref());
		// Set the accounts data length. The actual account data is zeroed.
		account[80..88].copy_from_slice(&i.to_le_bytes());
		input.write(&account, offset);
		offset += account.len();
		// Padding for the account data to align to `BPF_ALIGN_OF_U128`.
		let padding_for_data = (i + (BPF_ALIGN_OF_U128 - 1)) & !(BPF_ALIGN_OF_U128 - 1);
		input.write(&vec![0u8; padding_for_data], offset);
		offset += padding_for_data;
	}

	// Instruction data length.
	input.write(&instruction_data.len().to_le_bytes(), offset);
	offset += size_of::<u64>();
	// Instruction data.
	input.write(instruction_data, offset);
	offset += instruction_data.len();
	// Program ID (mock).
	input.write(MOCK_PROGRAM_ID.as_ref(), offset);

	input
}

#[derive(Accounts, Debug)]
#[pina(crate = pina)]
struct TestAccountsOptional<'a> {
	pub one: &'a AccountView,
	/// An optional immutable account slot.
	pub optional: Option<&'a AccountView>,
}

#[derive(Accounts, Debug)]
#[pina(crate = pina)]
struct TestAccountsOptionalMut<'a> {
	pub one: &'a mut AccountView,
	/// An optional writable account slot.
	pub optional: Option<&'a mut AccountView>,
}

#[cfg(feature = "validation")]
#[derive(Accounts, Debug)]
#[pina(crate = pina)]
struct TestAccountsImmutableLeadingMut<'a> {
	pub one: &'a AccountView,
	#[pina(validate(distinct_from = one, error = ProgramError::Custom(70)))]
	pub two: &'a mut AccountView,
}

#[derive(Accounts, Debug)]
#[pina(crate = pina)]
struct TestAccountsMutThenImmutableReadonly<'a> {
	pub one: &'a mut AccountView,
	pub two: &'a AccountView,
}

#[derive(Accounts, Debug)]
#[pina(crate = pina)]
struct TestAccountsPlainImmutableLeadingMut<'a> {
	pub one: &'a AccountView,
	pub two: &'a mut AccountView,
}

/// Builds an address whose first byte is `byte`, keeping test keys unique.
fn key_from_byte(byte: u8) -> Address {
	let mut bytes = [0u8; 32];
	bytes[0] = byte;
	Address::new_from_array(bytes)
}

/// Runs the entrypoint deserializer over an input buffer and returns the
/// account slice it points at.
///
/// # Safety
///
/// `input` must be a valid SVM-style entrypoint buffer and `capacity` must be
/// at least the account count encoded in the buffer.
unsafe fn slice_input<'a, const CAP: usize>(
	input: &'a mut AlignedMemory,
	accounts: &'a mut [MaybeUninit<AccountView>; CAP],
) -> &'a mut [AccountView] {
	let count = unsafe { deserialize(input.as_mut_ptr(), accounts) }.1;
	unsafe { core::slice::from_raw_parts_mut(accounts.as_mut_ptr().cast(), count) }
}

fn unique_keys(index: usize) -> Address {
	key_from_byte((index + 1) as u8)
}

#[test]
fn test_input_layout_preserves_signer_and_writable_flags() {
	let mut input =
		create_input_with_layout(2, &[], |index| index == 0, |index| index == 1, unique_keys);
	let mut accounts = [UNINIT; 2];
	// SAFETY: the buffer encodes exactly two accounts.
	let accounts = unsafe { slice_input(&mut input, &mut accounts) };

	assert!(accounts[0].is_writable());
	assert!(!accounts[0].is_signer());
	assert!(!accounts[1].is_writable());
	assert!(accounts[1].is_signer());
}

#[cfg(feature = "validation")]
#[test]
fn accounts_validation_runs_after_parsing() {
	let mut input = create_input_with_layout(
		2,
		&[],
		|_| false,
		|index| index == 0,
		|index| {
			if index == 0 {
				EXPECTED_SIGNER
			} else {
				key_from_byte(8)
			}
		},
	);
	let mut accounts = [UNINIT; 2];
	// SAFETY: the buffer encodes exactly two accounts.
	let accounts = unsafe { slice_input(&mut input, &mut accounts) };

	let parsed = ValidatedAccounts::try_from_account_infos(&MOCK_PROGRAM_ID, accounts).unwrap();
	parsed.validate().unwrap();
}

#[cfg(feature = "validation")]
#[test]
fn accounts_validation_rejects_a_missing_signer() {
	let mut input = create_input_with_layout(
		2,
		&[],
		|_| false,
		|_| false,
		|index| {
			if index == 0 {
				EXPECTED_SIGNER
			} else {
				key_from_byte(8)
			}
		},
	);
	let mut accounts = [UNINIT; 2];
	// SAFETY: the buffer encodes exactly two accounts.
	let accounts = unsafe { slice_input(&mut input, &mut accounts) };

	let result = ValidatedAccounts::try_from_account_infos(&MOCK_PROGRAM_ID, accounts);
	assert!(matches!(
		result,
		Err(ProgramError::MissingRequiredSignature)
	));
}

#[cfg(feature = "validation")]
#[test]
fn accounts_validation_rejects_duplicate_relationships() {
	let mut input =
		create_input_with_layout(2, &[], |_| false, |index| index == 0, |_| EXPECTED_SIGNER);
	let mut accounts = [UNINIT; 2];
	// SAFETY: the buffer encodes exactly two accounts.
	let accounts = unsafe { slice_input(&mut input, &mut accounts) };

	let result = ValidatedAccounts::try_from_account_infos(&MOCK_PROGRAM_ID, accounts);
	assert!(matches!(result, Err(ProgramError::InvalidAccountData)));
}

#[test]
fn test_accounts_derive_optional_immutable_present() {
	let ix_data = [3u8; 100];
	let mut input = create_input_with_layout(2, &ix_data, |_| false, |_| false, unique_keys);
	let mut accounts = [UNINIT; 2];
	// SAFETY: the buffer encodes exactly two accounts.
	let accounts = unsafe { slice_input(&mut input, &mut accounts) };

	let test_accounts =
		TestAccountsOptional::try_from_account_infos(&MOCK_PROGRAM_ID, accounts).unwrap();
	assert_eq!(test_accounts.one.address(), &key_from_byte(1));
	assert_eq!(
		test_accounts
			.optional
			.expect("optional slot must be present")
			.address(),
		&key_from_byte(2)
	);
}

#[test]
fn test_accounts_derive_optional_immutable_absent() {
	let ix_data = [3u8; 100];
	let mut input = create_input_with_layout(
		2,
		&ix_data,
		|_| false,
		|_| false,
		|i| {
			if i == 1 {
				MOCK_PROGRAM_ID
			} else {
				unique_keys(i)
			}
		},
	);
	let mut accounts = [UNINIT; 2];
	// SAFETY: the buffer encodes exactly two accounts.
	let accounts = unsafe { slice_input(&mut input, &mut accounts) };

	let test_accounts =
		TestAccountsOptional::try_from_account_infos(&MOCK_PROGRAM_ID, accounts).unwrap();
	assert_eq!(test_accounts.one.address(), &key_from_byte(1));
	assert!(test_accounts.optional.is_none());
}

#[test]
fn test_accounts_derive_trailing_optional_immutable_may_be_absent() {
	let ix_data = [3u8; 100];
	let mut input = create_input_with_layout(1, &ix_data, |_| false, |_| false, unique_keys);
	let mut accounts = [UNINIT; 1];
	// SAFETY: the buffer encodes exactly one account.
	let accounts = unsafe { slice_input(&mut input, &mut accounts) };

	let parsed = TestAccountsOptional::try_from_account_infos(&MOCK_PROGRAM_ID, accounts)
		.unwrap_or_else(|error| panic!("parse trailing optional account: {error:?}"));
	assert_eq!(parsed.one.address(), &key_from_byte(1));
	assert!(parsed.optional.is_none());
}

#[test]
fn test_accounts_derive_try_from_tuple() {
	let ix_data = [3u8; 100];
	let mut input = create_input_with_layout(2, &ix_data, |_| false, |_| false, unique_keys);
	let mut accounts = [UNINIT; 2];
	// SAFETY: the buffer encodes exactly two accounts.
	let accounts = unsafe { slice_input(&mut input, &mut accounts) };

	let test_accounts = TestAccountsOptional::try_from((&MOCK_PROGRAM_ID, accounts)).unwrap();
	assert!(test_accounts.optional.is_some());
}

#[test]
fn test_accounts_derive_optional_mutable_present() {
	let ix_data = [3u8; 100];
	let mut input = create_input_with_layout(2, &ix_data, |_| true, |_| false, unique_keys);
	let mut accounts = [UNINIT; 2];
	// SAFETY: the buffer encodes exactly two accounts.
	let accounts = unsafe { slice_input(&mut input, &mut accounts) };
	let optional_ptr = core::ptr::addr_of_mut!(accounts[1]);

	let test_accounts =
		TestAccountsOptionalMut::try_from_account_infos(&MOCK_PROGRAM_ID, accounts).unwrap();
	assert_eq!(test_accounts.one.address(), &key_from_byte(1));
	assert_eq!(
		test_accounts
			.optional
			.expect("optional slot must be present") as *mut AccountView,
		optional_ptr
	);
}

#[test]
fn test_accounts_derive_optional_mutable_absent() {
	let ix_data = [3u8; 100];
	let mut input = create_input_with_layout(
		2,
		&ix_data,
		|i| i == 0,
		|_| false,
		|i| {
			if i == 1 {
				MOCK_PROGRAM_ID
			} else {
				unique_keys(i)
			}
		},
	);
	let mut accounts = [UNINIT; 2];
	// SAFETY: the buffer encodes exactly two accounts.
	let accounts = unsafe { slice_input(&mut input, &mut accounts) };

	let test_accounts =
		TestAccountsOptionalMut::try_from_account_infos(&MOCK_PROGRAM_ID, accounts).unwrap();
	assert_eq!(test_accounts.one.address(), &key_from_byte(1));
	assert!(test_accounts.optional.is_none());
}

/// A writable filler in an absent slot is still parsed as `None`. The runtime
/// rejects writable executable accounts before the program runs, so treating
/// address equality as authoritative keeps parsing deterministic.
#[test]
fn test_accounts_derive_optional_writable_filler_still_absent() {
	let ix_data = [3u8; 100];
	let mut input = create_input_with_layout(
		2,
		&ix_data,
		|_| true,
		|_| false,
		|i| {
			if i == 1 {
				MOCK_PROGRAM_ID
			} else {
				unique_keys(i)
			}
		},
	);
	let mut accounts = [UNINIT; 2];
	// SAFETY: the buffer encodes exactly two accounts.
	let accounts = unsafe { slice_input(&mut input, &mut accounts) };

	let test_accounts =
		TestAccountsOptionalMut::try_from_account_infos(&MOCK_PROGRAM_ID, accounts).unwrap();
	assert!(test_accounts.optional.is_none());
}

/// A present value for an optional mutable slot still requires writability.
#[test]
fn test_accounts_derive_optional_mutable_rejects_readonly_value() {
	let ix_data = [3u8; 100];
	let mut input = create_input_with_layout(2, &ix_data, |i| i == 0, |_| false, unique_keys);
	let mut accounts = [UNINIT; 2];
	// SAFETY: the buffer encodes exactly two accounts.
	let accounts = unsafe { slice_input(&mut input, &mut accounts) };

	let result = TestAccountsOptionalMut::try_from_account_infos(&MOCK_PROGRAM_ID, accounts);
	assert!(matches!(result, Err(ProgramError::InvalidAccountData)));
}

/// A writable account that aliases an earlier immutable-declared slot parses
/// by default: same-address immutable bindings are a deliberate idiom (a
/// signer that also pays rent), so the runtime duplicate guard only compares
/// `&mut`-declared pairs. Programs that rely on distinctness opt in with
/// `distinct_from` (sweep finding RC-1) — see the paired test below.
#[test]
fn test_accounts_derive_immutable_leading_mutable_alias_parses_by_default() {
	let ix_data = [3u8; 100];
	let shared_key = key_from_byte(9);
	let mut input = create_input_with_layout(2, &ix_data, |_| true, |_| false, |_| shared_key);
	let mut accounts = [UNINIT; 2];
	// SAFETY: the buffer encodes exactly two accounts.
	let accounts = unsafe { slice_input(&mut input, &mut accounts) };

	let result =
		TestAccountsPlainImmutableLeadingMut::try_from_account_infos(&MOCK_PROGRAM_ID, accounts);
	let parsed = result.unwrap();
	assert_eq!(parsed.one.address(), &shared_key);
	assert_eq!(parsed.two.address(), &shared_key);
}

/// The same aliasing shape with an explicit `distinct_from` opt-in is
/// rejected at validation time with the declared custom error, closing the
/// RC-1 exploit path for programs that rely on slot distinctness.
#[cfg(feature = "validation")]
#[test]
fn test_accounts_derive_distinct_from_rejects_the_writable_alias() {
	let ix_data = [3u8; 100];
	let shared_key = key_from_byte(9);
	let mut input = create_input_with_layout(2, &ix_data, |_| true, |_| false, |_| shared_key);
	let mut accounts = [UNINIT; 2];
	// SAFETY: the buffer encodes exactly two accounts.
	let accounts = unsafe { slice_input(&mut input, &mut accounts) };

	let result =
		TestAccountsImmutableLeadingMut::try_from_account_infos(&MOCK_PROGRAM_ID, accounts);
	assert!(matches!(result, Err(ProgramError::Custom(70))));
}

/// A duplicate alias is accepted when the second occurrence stays readonly,
/// matching the existing behaviour of required immutable fields.
#[test]
fn test_accounts_derive_mutable_then_readonly_allows_duplicate() {
	let ix_data = [3u8; 100];
	let shared_key = key_from_byte(9);
	let mut input = create_input_with_layout(2, &ix_data, |i| i == 0, |_| false, |_| shared_key);
	let mut accounts = [UNINIT; 2];
	// SAFETY: the buffer encodes exactly two accounts.
	let accounts = unsafe { slice_input(&mut input, &mut accounts) };

	// The first slot is mutable; the second is readonly so no writable alias
	// exists and parsing succeeds.
	let result =
		TestAccountsMutThenImmutableReadonly::try_from_account_infos(&MOCK_PROGRAM_ID, accounts);
	let parsed = result.unwrap();
	assert_eq!(parsed.one.address(), &shared_key);
	assert_eq!(parsed.two.address(), &shared_key);
}

struct TestAccountsFourUniqueMut<'a> {
	pub one: &'a mut AccountView,
	pub two: &'a mut AccountView,
	pub three: &'a mut AccountView,
	pub four: &'a mut AccountView,
}

impl<'a> ParseAccounts<'a> for TestAccountsFourUniqueMut<'a> {
	const ACCOUNT_BOUND: usize = 4;
	const ACCOUNT_LIMIT: usize = 4;
	const ACCOUNT_MINIMUM: usize = 4;
	const ALIAS_LAYOUT: __AliasLayout = __AliasLayout {
		static_layout: true,
		mut_mask: [0b1111, 0, 0, 0],
		signer_mask: [0; 4],
		optional_mask: [0; 4],
		unique_mask: [0b0001, 0, 0, 0],
		remaining_mut_start: usize::MAX,
		remaining_mut_distinct: false,
	};

	fn parse_accounts(cursor: &mut AccountsCursor<'a>) -> Result<Self, ProgramError> {
		Ok(Self {
			one: cursor.next_mut()?,
			two: cursor.next_mut()?,
			three: cursor.next_mut()?,
			four: cursor.next_mut()?,
		})
	}
}

#[test]
fn test_accounts_derive_four_unique_mut_fast_path_and_alias_rejection() {
	let ix_data = [0u8; 16];
	let mut distinct_input =
		create_input_with_layout(4, &ix_data, |_| true, |_| false, unique_keys);
	let mut distinct_accounts = [UNINIT; 4];
	// SAFETY: the buffer encodes exactly four accounts.
	let distinct_accounts = unsafe { slice_input(&mut distinct_input, &mut distinct_accounts) };
	let parsed = __parse_derived_accounts::<TestAccountsFourUniqueMut<'_>, true>(
		&MOCK_PROGRAM_ID,
		distinct_accounts,
	)
	.unwrap();
	assert_eq!(parsed.one.address(), &unique_keys(0));
	assert_eq!(parsed.two.address(), &unique_keys(1));
	assert_eq!(parsed.three.address(), &unique_keys(2));
	assert_eq!(parsed.four.address(), &unique_keys(3));

	let mut aliased = [
		distinct_accounts[0],
		distinct_accounts[1],
		distinct_accounts[2],
		distinct_accounts[2],
	];
	let expected: ProgramError = PinaProgramError::DuplicateMutableAccount.into();
	assert!(matches!(
		__parse_derived_accounts::<TestAccountsFourUniqueMut<'_>, true>(
			&MOCK_PROGRAM_ID,
			&mut aliased,
		),
		Err(err) if err == expected
	));
}
