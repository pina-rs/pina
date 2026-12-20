//! End-to-end tests for hybrid table-driven instruction dispatch
//! (`#[discriminator(entrypoint, dispatch = "table")]` and `#[pina(hot)]`).

#![allow(missing_docs)]

use core::cell::Cell;

use pina::AccountView;
use pina::Accounts;
use pina::Address;
use pina::PinaProgramError;
use pina::ProcessAccountInfos;
use pina::ProgramError;
use pina::ProgramResult;
use pina::ReadonlyAccount;
use pina::SignerAccount;
use pina::WritableAccount;
use pina::WritableSignerAccount;
use pina::address;
use pina::discriminator;
use pina::pinocchio::account::MAX_PERMITTED_DATA_INCREASE;
use pina::pinocchio::account::RuntimeAccount;
use pina::pinocchio::entrypoint::NON_DUP_MARKER;

const ID: Address = address!("11111111111111111111111111111111");

std::thread_local! {
	static LAST_ROUTE: Cell<u8> = const { Cell::new(0xFF) };
}

#[derive(Accounts)]
pub struct NestedSignerGroup<'a> {
	pub info: ReadonlyAccount<'a>,
	pub authority: SignerAccount<'a>,
}

#[derive(Accounts)]
pub struct HotRouteAccounts<'a> {
	pub payer: WritableSignerAccount<'a>,
	pub state: WritableAccount<'a>,
}

impl<'a> ProcessAccountInfos<'a> for HotRouteAccounts<'a> {
	fn process(self, _data: &[u8]) -> ProgramResult {
		LAST_ROUTE.set(0);
		Ok(())
	}
}

#[derive(Accounts)]
pub struct NestedSignerRouteAccounts<'a> {
	pub payer: WritableSignerAccount<'a>,
	pub nested: NestedSignerGroup<'a>,
	pub opt_signer: Option<SignerAccount<'a>>,
}

impl<'a> ProcessAccountInfos<'a> for NestedSignerRouteAccounts<'a> {
	fn process(self, _data: &[u8]) -> ProgramResult {
		LAST_ROUTE.set(1);
		Ok(())
	}
}

#[derive(Accounts)]
pub struct CompactRouteAccounts<'a> {
	#[pina(unique)]
	pub authority: SignerAccount<'a>,
	pub opt_target: Option<WritableAccount<'a>>,
	#[pina(remaining)]
	pub extra: &'a mut [AccountView],
}

impl<'a> ProcessAccountInfos<'a> for CompactRouteAccounts<'a> {
	fn process(self, _data: &[u8]) -> ProgramResult {
		LAST_ROUTE.set(2);
		Ok(())
	}
}

#[derive(Accounts)]
pub struct CustomSignerErrorAccounts<'a> {
	#[cfg_attr(feature = "validation", pina(validate(signer, error = ProgramError::Custom(777))))]
	pub caller: &'a AccountView,
}

impl<'a> ProcessAccountInfos<'a> for CustomSignerErrorAccounts<'a> {
	fn process(self, _data: &[u8]) -> ProgramResult {
		LAST_ROUTE.set(3);
		Ok(())
	}
}

#[discriminator(entrypoint, dispatch = "table", capacity_test = false)]
pub enum HybridTableInstruction {
	#[pina(hot)]
	#[dispatch(accounts = HotRouteAccounts)]
	Hot = 0,
	#[dispatch(accounts = NestedSignerRouteAccounts)]
	NestedSigner = 1,
	#[dispatch(accounts = CompactRouteAccounts)]
	Compact = 3,
	#[dispatch(accounts = CustomSignerErrorAccounts)]
	CustomSigner = 4,
}

#[repr(C)]
struct TestRawAccount {
	header: RuntimeAccount,
	data: [u8; 8],
}

impl TestRawAccount {
	fn new(address: Address, writable: bool, signer: bool) -> Self {
		Self {
			header: RuntimeAccount {
				borrow_state: pina::pinocchio::account::NOT_BORROWED,
				is_signer: u8::from(signer),
				is_writable: u8::from(writable),
				executable: 0,
				padding: [0; 4],
				address,
				owner: ID,
				lamports: 0,
				data_len: 8,
			},
			data: [0; 8],
		}
	}

	#[allow(unsafe_code)]
	fn view(&mut self) -> AccountView {
		// SAFETY: `TestRawAccount` is `repr(C)` with 8 trailing bytes matching `data_len`.
		unsafe { AccountView::new_unchecked(core::ptr::addr_of_mut!(self.header)) }
	}
}

#[derive(Clone, Copy)]
struct DirectSlot {
	address: [u8; 32],
	writable: bool,
	signer: bool,
}

fn serialize_direct_input(slots: &[DirectSlot], ix_data: &[u8]) -> (Vec<u64>, usize) {
	let mut bytes = Vec::new();
	bytes.extend_from_slice(&(slots.len() as u64).to_le_bytes());

	let mut offsets = Vec::with_capacity(slots.len());
	for slot in slots {
		offsets.push(bytes.len());
		let mut header = [0_u8; size_of::<RuntimeAccount>()];
		header[0] = NON_DUP_MARKER;
		header[1] = u8::from(slot.signer);
		header[2] = u8::from(slot.writable);
		header[8..40].copy_from_slice(&slot.address);
		header[80..88].copy_from_slice(&0_u64.to_le_bytes());
		bytes.extend_from_slice(&header);
		let tail = (MAX_PERMITTED_DATA_INCREASE + size_of::<u64>()).next_multiple_of(8);
		bytes.resize(bytes.len() + tail, 0);
	}

	bytes.extend_from_slice(&(ix_data.len() as u64).to_le_bytes());
	let ix_offset = bytes.len();
	bytes.extend_from_slice(ix_data);
	bytes.extend_from_slice(ID.as_ref());
	bytes.resize(bytes.len().next_multiple_of(8), 0);
	let table_offset = bytes.len();
	bytes.resize(table_offset + slots.len() * 8, 0);

	let mut words: Vec<u64> = bytes
		.chunks_exact(8)
		.map(|chunk| u64::from_ne_bytes(chunk.try_into().unwrap()))
		.collect();

	let base_addr = words.as_mut_ptr().addr();
	for (i, &offset) in offsets.iter().enumerate() {
		words[(table_offset / 8) + i] = (base_addr + offset) as u64;
	}

	(words, ix_offset)
}

#[allow(unsafe_code)]
fn run_direct(slots: &[DirectSlot], ix_data: &[u8]) -> u64 {
	let (mut words, ix_offset) = serialize_direct_input(slots, ix_data);
	// SAFETY: `words` is a complete SIMD-0449 loader buffer.
	unsafe {
		let base = words.as_mut_ptr().cast::<u8>();
		pina::__dispatch_entrypoint_direct(
			base,
			base.add(ix_offset),
			HybridTableInstruction::__dispatch_direct,
		)
	}
}

#[allow(unsafe_code)]
fn run_legacy(slots: &[DirectSlot], ix_data: &[u8]) -> u64 {
	let (mut words, ix_offset) = serialize_direct_input(slots, ix_data);
	// SAFETY: `words` begins with a valid legacy loader buffer before the trailing pointer table.
	unsafe {
		let base = words.as_mut_ptr().cast::<u8>();
		pina::__dispatch_entrypoint(
			base,
			base.add(ix_offset),
			HybridTableInstruction::__dispatch,
		)
	}
}

#[test]
fn hybrid_table_dispatch_routes_hot_and_cold_identically_across_all_three_entrypoints() {
	// Verify nested signer_mask shifting at compile time!
	assert_eq!(
		<NestedSignerRouteAccounts<'_> as pina::ParseAccounts<'_>>::ALIAS_LAYOUT.signer_mask[0],
		0b1101
	);
	// `#[pina(validate(signer))]` must NOT set `signer_mask` so custom errors survive.
	assert_eq!(
		<CustomSignerErrorAccounts<'_> as pina::ParseAccounts<'_>>::ALIAS_LAYOUT.signer_mask[0],
		0
	);

	// 1. Hot route (disc = 0) across direct, legacy, and slice entrypoints.
	let hot_slots = [
		DirectSlot {
			address: [1; 32],
			writable: true,
			signer: true,
		},
		DirectSlot {
			address: [2; 32],
			writable: true,
			signer: false,
		},
	];
	LAST_ROUTE.set(0xFF);
	assert_eq!(run_direct(&hot_slots, &[0]), 0);
	assert_eq!(LAST_ROUTE.get(), 0);

	LAST_ROUTE.set(0xFF);
	assert_eq!(run_legacy(&hot_slots, &[0]), 0);
	assert_eq!(LAST_ROUTE.get(), 0);

	let mut a1 = TestRawAccount::new(Address::new_from_array([1; 32]), true, true);
	let mut a2 = TestRawAccount::new(Address::new_from_array([2; 32]), true, false);
	let mut a3 = TestRawAccount::new(Address::new_from_array([3; 32]), false, true);
	let mut filler = TestRawAccount::new(ID, false, false);
	let mut hot_slice = [a1.view(), a2.view()];
	LAST_ROUTE.set(0xFF);
	assert_eq!(
		HybridTableInstruction::process_instruction(&ID, &mut hot_slice, &[0]),
		Ok(())
	);
	assert_eq!(LAST_ROUTE.get(), 0);

	// 2. Cold route with nested SignerAccount + optional SignerAccount (disc = 1).
	let nested_slots = [
		DirectSlot {
			address: [1; 32],
			writable: true,
			signer: true,
		},
		DirectSlot {
			address: [2; 32],
			writable: false,
			signer: false,
		},
		DirectSlot {
			address: [3; 32],
			writable: false,
			signer: true,
		},
	];
	LAST_ROUTE.set(0xFF);
	assert_eq!(run_direct(&nested_slots, &[1]), 0);
	assert_eq!(LAST_ROUTE.get(), 1);

	LAST_ROUTE.set(0xFF);
	assert_eq!(run_legacy(&nested_slots, &[1]), 0);
	assert_eq!(LAST_ROUTE.get(), 1);

	// Missing nested signer fails with MissingRequiredSignature.
	let bad_nested_slots = [
		nested_slots[0],
		nested_slots[1],
		DirectSlot {
			address: [3; 32],
			writable: false,
			signer: false,
		},
	];
	assert_eq!(
		run_direct(&bad_nested_slots, &[1]),
		pina::__error_to_u64(ProgramError::MissingRequiredSignature)
	);

	// Omitted optional signer (program_id filler) succeeds.
	let mut filler_nested = [a1.view(), a2.view(), a3.view(), filler.view()];
	assert_eq!(
		HybridTableInstruction::process_instruction(&ID, &mut filler_nested, &[1]),
		Ok(())
	);

	// 3. Gap slot (disc = 2) returns InvalidInstructionData.
	assert_eq!(
		run_direct(&hot_slots, &[2]),
		pina::__error_to_u64(ProgramError::InvalidInstructionData)
	);
	assert_eq!(
		HybridTableInstruction::process_instruction(&ID, &mut hot_slice, &[2]),
		Err(ProgramError::InvalidInstructionData)
	);

	// 4. Compact route with unique + Option<WritableAccount> + mutable remaining (disc = 3).
	let mut dup_unique = [a1.view(), a1.view()];
	assert_eq!(
		HybridTableInstruction::process_instruction(&ID, &mut dup_unique, &[3]),
		Err(PinaProgramError::DuplicateMutableAccount.into())
	);
	let mut ro_opt_target = [a3.view(), a3.view()];
	assert_eq!(
		HybridTableInstruction::process_instruction(&ID, &mut ro_opt_target, &[3]),
		Err(ProgramError::InvalidAccountData)
	);
	let mut compact_ok = [a3.view(), a1.view(), a2.view()];
	LAST_ROUTE.set(0xFF);
	assert_eq!(
		HybridTableInstruction::process_instruction(&ID, &mut compact_ok, &[3]),
		Ok(())
	);
	assert_eq!(LAST_ROUTE.get(), 2);

	// 5. Custom validation route (disc = 4): valid signer succeeds; non-signer returns Custom(777) when `validation` is enabled.
	let signer_slot = [DirectSlot {
		address: [9; 32],
		writable: false,
		signer: true,
	}];
	LAST_ROUTE.set(0xFF);
	assert_eq!(run_direct(&signer_slot, &[4]), 0);
	assert_eq!(LAST_ROUTE.get(), 3);

	#[cfg(feature = "validation")]
	{
		let non_signer_slot = [DirectSlot {
			address: [9; 32],
			writable: false,
			signer: false,
		}];
		assert_eq!(run_direct(&non_signer_slot, &[4]), 777);
	}
}
