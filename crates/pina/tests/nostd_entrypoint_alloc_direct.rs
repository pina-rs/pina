#![cfg(feature = "alloc")]
#![allow(unsafe_code)]

//! End-to-end test for `nostd_entrypoint_alloc!` over SIMD-0449
//! loader-format input.

use core::cell::Cell;
use core::mem::size_of;

use pina::*;
use pinocchio::SUCCESS;
use pinocchio::account::MAX_PERMITTED_DATA_INCREASE;
use pinocchio::account::RuntimeAccount;
use pinocchio::entrypoint::NON_DUP_MARKER;

declare_id!("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS");

std::thread_local! {
	static SEEN_COUNT: Cell<usize> = const { Cell::new(0) };
}

fn process_instruction(
	program_id: &Address,
	accounts: &mut [AccountView],
	data: &[u8],
) -> ProgramResult {
	assert_eq!(program_id, &ID);
	assert_eq!(data, [7, 8, 9]);
	SEEN_COUNT.set(accounts.len());
	Ok(())
}

nostd_entrypoint_alloc!(process_instruction);

#[test]
fn nostd_entrypoint_alloc_runs_over_direct_pointer_input() {
	let account_stride = size_of::<RuntimeAccount>()
		+ MAX_PERMITTED_DATA_INCREASE.next_multiple_of(8)
		+ size_of::<u64>();
	let data = [7_u8, 8, 9];
	let acct_offset = size_of::<u64>();
	let ix_len_offset = acct_offset + account_stride;
	let ix_offset = ix_len_offset + size_of::<u64>();
	let ptr_table_offset =
		(ix_offset + data.len() + size_of::<Address>()).next_multiple_of(size_of::<u64>());
	let final_bytes = ptr_table_offset + size_of::<*mut RuntimeAccount>();

	let mut words = std::vec![0_u64; final_bytes.div_ceil(size_of::<u64>())];
	let base = words.as_mut_ptr().cast::<u8>();
	let mut header = [0_u8; size_of::<RuntimeAccount>()];
	header[0] = NON_DUP_MARKER;
	header[2] = 1;
	header[8] = 42;

	// SAFETY: `words` is 8-byte aligned with `final_bytes` zeroed bytes; every
	// write stays strictly within `0..final_bytes`.
	let status = unsafe {
		core::ptr::copy_nonoverlapping(1_u64.to_le_bytes().as_ptr(), base, size_of::<u64>());
		core::ptr::copy_nonoverlapping(header.as_ptr(), base.add(acct_offset), header.len());
		core::ptr::copy_nonoverlapping(
			(data.len() as u64).to_le_bytes().as_ptr(),
			base.add(ix_len_offset),
			size_of::<u64>(),
		);
		core::ptr::copy_nonoverlapping(data.as_ptr(), base.add(ix_offset), data.len());
		core::ptr::copy_nonoverlapping(
			ID.as_ref().as_ptr(),
			base.add(ix_offset + data.len()),
			size_of::<Address>(),
		);
		base.add(ptr_table_offset)
			.cast::<*mut RuntimeAccount>()
			.write(base.add(acct_offset).cast::<RuntimeAccount>());
		entrypoint(base, base.add(ix_offset))
	};

	assert_eq!(status, SUCCESS);
	assert_eq!(SEEN_COUNT.get(), 1);
}
