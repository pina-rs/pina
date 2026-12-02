#![allow(unsafe_code)]

//! End-to-end tests for `nostd_entrypoint!` over SIMD-0449
//! loader-format input (direct account pointers appended after the program ID).

use core::cell::RefCell;
use core::mem::size_of;
use std::vec::Vec;

use pina::*;
use pinocchio::SUCCESS;
use pinocchio::account::MAX_PERMITTED_DATA_INCREASE;
use pinocchio::account::RuntimeAccount;
use pinocchio::entrypoint::NON_DUP_MARKER;

declare_id!("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS");

std::thread_local! {
	static OBSERVED: RefCell<Option<(Vec<u8>, Vec<u8>)>> = const { RefCell::new(None) };
}

fn process_instruction(
	program_id: &Address,
	accounts: &mut [AccountView],
	data: &[u8],
) -> ProgramResult {
	if program_id != &ID {
		return Err(ProgramError::IncorrectProgramId);
	}

	let addrs = accounts
		.iter()
		.map(|account| account.address().as_ref()[0])
		.collect();
	OBSERVED.set(Some((addrs, data.to_vec())));

	match data {
		[0xEE, code] => Err(ProgramError::Custom(u32::from(*code))),
		_ => Ok(()),
	}
}

nostd_entrypoint!(process_instruction);

#[derive(Clone, Copy)]
enum Slot {
	Account { address: u8, data_len: u8 },
	Duplicate(u8),
}

fn run(program_id: &Address, slots: &[Slot], data: &[u8]) -> (u64, Option<(Vec<u8>, Vec<u8>)>) {
	let mut total_bytes = size_of::<u64>();
	for slot in slots {
		match *slot {
			Slot::Account { data_len, .. } => {
				let tail = (usize::from(data_len) + MAX_PERMITTED_DATA_INCREASE + size_of::<u64>())
					.next_multiple_of(8);
				total_bytes += size_of::<RuntimeAccount>() + tail;
			}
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
				Slot::Account { address, data_len } => {
					record_offsets.push(cursor);
					let mut header = [0_u8; size_of::<RuntimeAccount>()];
					header[0] = NON_DUP_MARKER;
					header[2] = 1;
					header[8] = address;
					header[80..88].copy_from_slice(&u64::from(data_len).to_le_bytes());
					write_slice(&mut cursor, &header);
					let tail =
						(usize::from(data_len) + MAX_PERMITTED_DATA_INCREASE + size_of::<u64>())
							.next_multiple_of(8);
					cursor += tail;
				}
				Slot::Duplicate(index) => {
					record_offsets.push(record_offsets[usize::from(index)]);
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
		let status = entrypoint(base, base.add(ix_offset));
		(status, OBSERVED.take())
	}
}

#[test]
fn nostd_entrypoint_handles_all_alignment_padding_counts_and_duplicates() {
	// Exercise every 0..=8 instruction-data length mod 8 (0..=7 padding bytes).
	for len in 0..=9 {
		let data: Vec<u8> = (0..len).map(|b| b as u8).collect();
		let slots = [
			Slot::Account {
				address: 1,
				data_len: 3,
			},
			Slot::Duplicate(0),
			Slot::Account {
				address: 2,
				data_len: 9,
			},
		];
		assert_eq!(
			run(&ID, &slots, &data),
			(SUCCESS, Some((std::vec![1, 1, 2], data)))
		);
	}

	// Zero accounts, 1, 2, 3, 4, 7 accounts (exercises 4-wide + 2 + 1 resize
	// init loops when `account-resize` is enabled).
	for count in [0, 1, 2, 3, 4, 7] {
		let slots: Vec<Slot> = (0..count)
			.map(|i| {
				Slot::Account {
					address: (i + 1) as u8,
					data_len: (i * 3) as u8,
				}
			})
			.collect();
		let expected_addrs: Vec<u8> = (1..=count as u8).collect();
		assert_eq!(
			run(&ID, &slots, &[42]),
			(SUCCESS, Some((expected_addrs, std::vec![42])))
		);
	}

	// Errors propagate cleanly.
	assert_eq!(
		run(&Address::new_from_array([9; 32]), &[], &[]),
		(u64::from(ProgramError::IncorrectProgramId), None)
	);
	assert_eq!(
		run(&ID, &[], &[0xEE, 13]),
		(13, Some((std::vec![], std::vec![0xEE, 13])))
	);
}
