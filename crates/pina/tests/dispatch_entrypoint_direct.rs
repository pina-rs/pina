#![allow(missing_docs)]
#![allow(unsafe_code)]

//! End-to-end tests for `dispatch_entrypoint!` over SIMD-0449
//! loader-format input (direct account pointers appended after the program ID).
//!
//! Runs under both native `cargo test` and Miri (`-Zmiri-tree-borrows
//! -Zmiri-symbolic-alignment-check`). Covers:
//! - `ROUTE_EXACT` with K = 0, 1, 2, 3, 4, and 5 mutable slots (including
//!   interspersed read-only accounts)
//! - Non-ascending distinct pointer order (cold fallback returning `SUCCESS`)
//! - `ROUTE_BOUNDED` optional mutable accounts (present, absent, sentinel, dup)
//! - `#[pina(unique)]` read-only aliasing rejection
//! - `ROUTE_UNBOUNDED` mutable remaining slice
//! - Manual `TryFrom` route (`!__USES_DERIVED_ROUTE`)
//! - Writability-before-duplicate error precedence
//! - Account-count-before-field error precedence (`NotEnoughAccountKeys` /
//!   `TooManyAccountKeys`)
//! - Program-ID and discriminator validation before account parsing

use core::cell::RefCell;
use core::mem::size_of;
use std::vec::Vec;

use pina::*;
use pinocchio::SUCCESS;
use pinocchio::account::MAX_PERMITTED_DATA_INCREASE;
use pinocchio::account::RuntimeAccount;
use pinocchio::entrypoint::NON_DUP_MARKER;

declare_id!("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS");

#[discriminator(entrypoint)]
pub enum Instruction {
	ReadOnly = 0,
	Initialize = 1,
	Swap2 = 2,
	Batch3 = 3,
	Batch4 = 4,
	Batch5 = 5,
	Close = 6,
	UniqueRoute = 7,
	Sweep = 8,
	Manual = 9,
}

#[derive(Accounts)]
pub struct ReadOnlyAccounts<'a> {
	pub authority: &'a AccountView,
}

#[derive(Accounts)]
pub struct InitializeAccounts<'a> {
	pub state: &'a mut AccountView,
	pub authority: &'a AccountView,
}

#[derive(Accounts)]
pub struct Swap2Accounts<'a> {
	pub first: &'a mut AccountView,
	pub second: &'a mut AccountView,
	pub authority: &'a AccountView,
}

#[derive(Accounts)]
pub struct Batch3Accounts<'a> {
	pub a: &'a mut AccountView,
	pub b: &'a mut AccountView,
	pub c: &'a mut AccountView,
	pub authority: &'a AccountView,
}

#[derive(Accounts)]
pub struct Batch4Accounts<'a> {
	pub a: &'a mut AccountView,
	pub b: &'a mut AccountView,
	pub c: &'a mut AccountView,
	pub d: &'a mut AccountView,
}

#[derive(Accounts)]
pub struct Batch5Accounts<'a> {
	pub a: &'a mut AccountView,
	pub b: &'a mut AccountView,
	pub c: &'a mut AccountView,
	pub d: &'a mut AccountView,
	pub authority: &'a AccountView,
	pub e: &'a mut AccountView,
}

#[derive(Accounts)]
pub struct CloseAccounts<'a> {
	pub state: &'a mut AccountView,
	pub recipient: Option<&'a mut AccountView>,
}

#[derive(Accounts)]
pub struct UniqueRouteAccounts<'a> {
	#[pina(unique)]
	pub authority: &'a AccountView,
	pub state: &'a mut AccountView,
}

#[derive(Accounts)]
pub struct SweepAccounts<'a> {
	pub authority: &'a AccountView,
	#[pina(remaining)]
	pub rest: &'a mut [AccountView],
}

pub struct ManualAccounts<'a> {
	pub first: &'a mut AccountView,
	pub second: &'a mut AccountView,
}

impl<'a> ParseAccounts<'a> for ManualAccounts<'a> {
	fn parse_accounts(cursor: &mut AccountsCursor<'a>) -> Result<Self, ProgramError> {
		let first = cursor.next_mut()?;
		let second = cursor.next_mut()?;
		cursor.finish_exact()?;
		Ok(Self { first, second })
	}
}

impl<'a> TryFromAccountInfos<'a> for ManualAccounts<'a> {
	fn try_from_account_infos(
		program_id: &Address,
		accounts: &'a mut [AccountView],
	) -> Result<Self, ProgramError> {
		let mut cursor = AccountsCursor::new(*program_id, accounts);
		Self::parse_accounts(&mut cursor)
	}
}

impl<'a> TryFrom<(&'a Address, &'a mut [AccountView])> for ManualAccounts<'a> {
	type Error = ProgramError;

	fn try_from(
		(program_id, accounts): (&'a Address, &'a mut [AccountView]),
	) -> Result<Self, Self::Error> {
		Self::try_from_account_infos(program_id, accounts)
	}
}

impl<'a> ProcessAccountInfos<'a> for ReadOnlyAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		handle(&[self.authority], data)
	}
}

impl<'a> ProcessAccountInfos<'a> for InitializeAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		handle(&[self.state, self.authority], data)
	}
}

impl<'a> ProcessAccountInfos<'a> for Swap2Accounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		handle(&[self.first, self.second, self.authority], data)
	}
}

impl<'a> ProcessAccountInfos<'a> for Batch3Accounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		handle(&[self.a, self.b, self.c, self.authority], data)
	}
}

impl<'a> ProcessAccountInfos<'a> for Batch4Accounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		handle(&[self.a, self.b, self.c, self.d], data)
	}
}

impl<'a> ProcessAccountInfos<'a> for Batch5Accounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		handle(
			&[self.a, self.b, self.c, self.d, self.authority, self.e],
			data,
		)
	}
}

impl<'a> ProcessAccountInfos<'a> for CloseAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let mut accounts = std::vec![&*self.state];
		if let Some(recipient) = self.recipient {
			accounts.push(&*recipient);
		}
		handle(&accounts, data)
	}
}

impl<'a> ProcessAccountInfos<'a> for UniqueRouteAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		handle(&[self.authority, self.state], data)
	}
}

impl<'a> ProcessAccountInfos<'a> for SweepAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let mut accounts = std::vec![self.authority];
		for account in &*self.rest {
			accounts.push(account);
		}
		handle(&accounts, data)
	}
}

impl<'a> ProcessAccountInfos<'a> for ManualAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		handle(&[self.first, self.second], data)
	}
}

dispatch_entrypoint!(Instruction);

std::thread_local! {
	static HANDLED: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
}

fn handle(accounts: &[&AccountView], data: &[u8]) -> ProgramResult {
	let addresses = accounts
		.iter()
		.map(|account| account.address().as_ref()[0])
		.collect();
	HANDLED.set(Some(addresses));

	match data {
		[_, code] => Err(ProgramError::Custom(u32::from(*code))),
		_ => Ok(()),
	}
}

#[derive(Clone, Copy)]
enum Slot {
	Account { address: Address, writable: bool },
	Duplicate(u8),
}

fn addr(byte: u8) -> Address {
	let mut bytes = [0_u8; 32];
	bytes[0] = byte;
	Address::new_from_array(bytes)
}

fn rw(byte: u8) -> Slot {
	Slot::Account {
		address: addr(byte),
		writable: true,
	}
}

fn ro(byte: u8) -> Slot {
	Slot::Account {
		address: addr(byte),
		writable: false,
	}
}

fn sentinel() -> Slot {
	Slot::Account {
		address: ID,
		writable: false,
	}
}

/// Runs `entrypoint` over a complete SIMD-0449 loader input buffer whose
/// trailing pointer table contains real `*mut RuntimeAccount` pointers with
/// provenance from the buffer allocation (Miri Tree Borrows safe).
///
/// When `swap_ptrs` is `Some((i, j))`, swaps pointer slots `i` and `j` in the
/// pointer table to exercise the non-ascending distinct-pointer fallback.
fn run_custom(
	program_id: &Address,
	slots: &[Slot],
	data: &[u8],
	swap_ptrs: Option<(usize, usize)>,
) -> (u64, Option<Vec<u8>>) {
	let account_stride = size_of::<RuntimeAccount>()
		+ MAX_PERMITTED_DATA_INCREASE.next_multiple_of(8)
		+ size_of::<u64>();
	let mut total_bytes = size_of::<u64>();
	for slot in slots {
		match *slot {
			Slot::Account { .. } => total_bytes += account_stride,
			Slot::Duplicate(_) => total_bytes += size_of::<u64>(),
		}
	}
	let ix_offset = total_bytes + size_of::<u64>();
	let ptr_table_offset =
		(ix_offset + data.len() + size_of::<Address>()).next_multiple_of(size_of::<u64>());
	let final_bytes = ptr_table_offset + slots.len() * size_of::<*mut RuntimeAccount>();

	let mut words = std::vec![0_u64; final_bytes.div_ceil(size_of::<u64>())];
	let base = words.as_mut_ptr().cast::<u8>();
	let mut record_offsets = Vec::with_capacity(slots.len());

	// SAFETY: `words` is 8-byte aligned with `final_bytes` zeroed bytes; every
	// write stays strictly within `0..final_bytes`.
	unsafe {
		let write_slice = |cursor: &mut usize, src: &[u8]| {
			core::ptr::copy_nonoverlapping(src.as_ptr(), base.add(*cursor), src.len());
			*cursor += src.len();
		};
		let mut cursor = 0_usize;
		write_slice(&mut cursor, &(slots.len() as u64).to_le_bytes());

		for slot in slots {
			match *slot {
				Slot::Account { address, writable } => {
					record_offsets.push(cursor);
					let mut header = [0_u8; size_of::<RuntimeAccount>()];
					header[0] = NON_DUP_MARKER;
					header[2] = u8::from(writable);
					header[8..40].copy_from_slice(address.as_ref());
					header[40..72].copy_from_slice(ID.as_ref());
					write_slice(&mut cursor, &header);
					cursor += account_stride - size_of::<RuntimeAccount>();
				}
				Slot::Duplicate(index) => {
					let target = record_offsets[usize::from(index)];
					record_offsets.push(target);
					write_slice(&mut cursor, &[index, 0, 0, 0, 0, 0, 0, 0]);
				}
			}
		}

		write_slice(&mut cursor, &(data.len() as u64).to_le_bytes());
		write_slice(&mut cursor, data);
		write_slice(&mut cursor, program_id.as_ref());

		let ptr_table = base.add(ptr_table_offset).cast::<*mut RuntimeAccount>();
		for (i, &offset) in record_offsets.iter().enumerate() {
			ptr_table
				.add(i)
				.write(base.add(offset).cast::<RuntimeAccount>());
		}
		if let Some((i, j)) = swap_ptrs {
			let a = ptr_table.add(i).read();
			let b = ptr_table.add(j).read();
			ptr_table.add(i).write(b);
			ptr_table.add(j).write(a);
		}
		let status = entrypoint(base, base.add(ix_offset));
		(status, HANDLED.take())
	}
}

fn run(slots: &[Slot], data: &[u8]) -> (u64, Option<Vec<u8>>) {
	run_custom(&ID, slots, data, None)
}

fn status(error: impl Into<ProgramError>) -> u64 {
	u64::from(error.into())
}

#[test]
fn readonly_and_single_mut_exact_routes_enforce_counts_and_writability() {
	// K = 0 (`ReadOnly`)
	assert_eq!(run(&[ro(1)], &[0]), (SUCCESS, Some(std::vec![1])));
	assert_eq!(
		run(&[], &[0]),
		(status(ProgramError::NotEnoughAccountKeys), None)
	);
	assert_eq!(
		run(&[ro(1), ro(2)], &[0]),
		(status(PinaProgramError::TooManyAccountKeys), None)
	);

	// K = 1 (`Initialize`)
	assert_eq!(run(&[rw(1), ro(2)], &[1]), (SUCCESS, Some(std::vec![1, 2])));
	assert_eq!(
		run(&[rw(1), Slot::Duplicate(0)], &[1]),
		(SUCCESS, Some(std::vec![1, 1]))
	);
	assert_eq!(
		run(&[ro(1), ro(2)], &[1]),
		(status(ProgramError::InvalidAccountData), None)
	);
	// Count precedence over per-account writability check.
	assert_eq!(
		run(&[ro(1)], &[1]),
		(status(ProgramError::NotEnoughAccountKeys), None)
	);
	assert_eq!(
		run(&[ro(1), ro(2), ro(3)], &[1]),
		(status(PinaProgramError::TooManyAccountKeys), None)
	);
}

#[test]
fn two_mut_exact_route_rejects_duplicates_and_preserves_writability_precedence() {
	assert_eq!(
		run(&[rw(1), rw(2), ro(3)], &[2]),
		(SUCCESS, Some(std::vec![1, 2, 3]))
	);
	// Non-ascending distinct pointers still take the `a != b` fast path.
	assert_eq!(
		run_custom(&ID, &[rw(1), rw(2), ro(3)], &[2], Some((0, 1))),
		(SUCCESS, Some(std::vec![2, 1, 3]))
	);
	// Mutable + readonly alias is allowed symmetrically.
	assert_eq!(
		run(&[rw(1), rw(2), Slot::Duplicate(0)], &[2]),
		(SUCCESS, Some(std::vec![1, 2, 1]))
	);
	// Duplicate mutable account fails.
	assert_eq!(
		run(&[rw(1), Slot::Duplicate(0), ro(3)], &[2]),
		(status(PinaProgramError::DuplicateMutableAccount), None)
	);
	// Read-only duplicate reports `InvalidAccountData` before duplicate.
	assert_eq!(
		run(&[ro(1), Slot::Duplicate(0), ro(3)], &[2]),
		(status(ProgramError::InvalidAccountData), None)
	);
}

#[test]
fn three_four_and_five_mut_routes_handle_ascending_non_ascending_and_duplicates() {
	// K = 3 (`Batch3`)
	assert_eq!(
		run(&[rw(1), rw(2), rw(3), ro(4)], &[3]),
		(SUCCESS, Some(std::vec![1, 2, 3, 4]))
	);
	assert_eq!(
		run_custom(&ID, &[rw(1), rw(2), rw(3), ro(4)], &[3], Some((0, 2))),
		(SUCCESS, Some(std::vec![3, 2, 1, 4]))
	);
	assert_eq!(
		run(&[rw(1), rw(2), Slot::Duplicate(0), ro(4)], &[3]),
		(status(PinaProgramError::DuplicateMutableAccount), None)
	);
	assert_eq!(
		run(&[rw(1), ro(2), rw(3), ro(4)], &[3]),
		(status(ProgramError::InvalidAccountData), None)
	);

	// K = 4 (`Batch4`)
	assert_eq!(
		run(&[rw(1), rw(2), rw(3), rw(4)], &[4]),
		(SUCCESS, Some(std::vec![1, 2, 3, 4]))
	);
	assert_eq!(
		run_custom(&ID, &[rw(1), rw(2), rw(3), rw(4)], &[4], Some((1, 3))),
		(SUCCESS, Some(std::vec![1, 4, 3, 2]))
	);
	assert_eq!(
		run(&[rw(1), rw(2), rw(3), Slot::Duplicate(1)], &[4]),
		(status(PinaProgramError::DuplicateMutableAccount), None)
	);
	assert_eq!(
		run(&[rw(1), rw(2), ro(3), Slot::Duplicate(0)], &[4]),
		(status(PinaProgramError::DuplicateMutableAccount), None)
	);
	assert_eq!(
		run(&[rw(1), ro(2), rw(3), Slot::Duplicate(2)], &[4]),
		(status(ProgramError::InvalidAccountData), None)
	);

	// K = 5 (`Batch5`, shared O(K) loop skipping read-only slot 4)
	assert_eq!(
		run(&[rw(1), rw(2), rw(3), rw(4), ro(5), rw(6)], &[5]),
		(SUCCESS, Some(std::vec![1, 2, 3, 4, 5, 6]))
	);
	assert_eq!(
		run_custom(
			&ID,
			&[rw(1), rw(2), rw(3), rw(4), ro(5), rw(6)],
			&[5],
			Some((0, 5)),
		),
		(SUCCESS, Some(std::vec![6, 2, 3, 4, 5, 1]))
	);
	assert_eq!(
		run(
			&[rw(1), rw(2), rw(3), rw(4), ro(5), Slot::Duplicate(2)],
			&[5]
		),
		(status(PinaProgramError::DuplicateMutableAccount), None)
	);
	assert_eq!(
		run(&[rw(1), rw(2), rw(3), rw(4), ro(5), ro(6)], &[5]),
		(status(ProgramError::InvalidAccountData), None)
	);
}

#[test]
fn bounded_unique_remaining_and_manual_routes_enforce_aliasing_and_counts() {
	// Bounded optional mutable (`Close`)
	assert_eq!(run(&[rw(1)], &[6]), (SUCCESS, Some(std::vec![1])));
	assert_eq!(run(&[rw(1), rw(2)], &[6]), (SUCCESS, Some(std::vec![1, 2])));
	assert_eq!(
		run(&[rw(1), sentinel()], &[6]),
		(SUCCESS, Some(std::vec![1]))
	);
	assert_eq!(
		run(&[rw(1), Slot::Duplicate(0)], &[6]),
		(status(PinaProgramError::DuplicateMutableAccount), None)
	);
	assert_eq!(
		run(&[rw(1), rw(2), rw(3)], &[6]),
		(status(PinaProgramError::TooManyAccountKeys), None)
	);
	assert_eq!(
		run(&[], &[6]),
		(status(ProgramError::NotEnoughAccountKeys), None)
	);

	// `#[pina(unique)]` (`UniqueRoute`)
	assert_eq!(run(&[ro(1), rw(2)], &[7]), (SUCCESS, Some(std::vec![1, 2])));
	assert_eq!(
		run(&[rw(1), Slot::Duplicate(0)], &[7]),
		(status(PinaProgramError::DuplicateMutableAccount), None)
	);

	// Unbounded mutable remaining (`Sweep`)
	assert_eq!(
		run(&[ro(1), rw(2), rw(3), rw(4)], &[8]),
		(SUCCESS, Some(std::vec![1, 2, 3, 4]))
	);
	assert_eq!(
		run(&[ro(1), rw(2), rw(3), Slot::Duplicate(1)], &[8]),
		(status(PinaProgramError::DuplicateMutableAccount), None)
	);

	// Manual `TryFrom` (`Manual`)
	assert_eq!(run(&[rw(1), rw(2)], &[9]), (SUCCESS, Some(std::vec![1, 2])));
	assert_eq!(
		run(&[rw(1), Slot::Duplicate(0)], &[9]),
		(status(PinaProgramError::DuplicateMutableAccount), None)
	);
}

#[test]
fn program_id_discriminator_and_handler_errors_behave_identically() {
	let other_program = Address::new_from_array([9; 32]);
	assert_eq!(
		run_custom(&other_program, &[ro(1)], &[0], None),
		(status(ProgramError::IncorrectProgramId), None)
	);
	assert_eq!(
		run(&[ro(1)], &[99]),
		(status(ProgramError::InvalidInstructionData), None)
	);
	assert_eq!(
		run(&[ro(1)], &[]),
		(status(ProgramError::InvalidInstructionData), None)
	);
	// Handler custom error propagation (and non-8-byte-aligned 2-byte ix data).
	assert_eq!(run(&[ro(1)], &[0, 7]), (7, Some(std::vec![1])));
}
