//! Fast Kani proofs over Pina's pure arithmetic and byte-level boundaries.

#![allow(unsafe_code)]

use crate::Address;
use crate::CloseAccountWithRecipient;
use crate::CpiHandle;
use crate::HasDiscriminator;
use crate::HasMigrationVersion;
use crate::IntoDiscriminator;
use crate::LamportTransfer;
#[cfg(feature = "account-resize")]
use crate::MAX_PERMITTED_DATA_INCREASE;
use crate::ProgramError;
#[cfg(feature = "account-resize")]
use crate::ReallocPlan;
#[cfg(feature = "account-resize")]
use crate::RentAdjustment;
use crate::impls::checked_close_balance;
use crate::impls::checked_send_balances;
use crate::pinocchio::AccountView;
use crate::pinocchio::account::NOT_BORROWED;
use crate::pinocchio::account::RuntimeAccount;
use crate::transaction;

struct ProofVersioned;

impl HasDiscriminator for ProofVersioned {
	type Type = u16;

	const VALUE: Self::Type = 0x1234;
}

impl HasMigrationVersion for ProofVersioned {
	type Version = u32;

	const CURRENT_VERSION: Self::Version = 7;
}

#[cfg(feature = "compact")]
mod compact;
#[cfg(feature = "derive")]
mod entrypoint;
mod guards;
#[cfg(feature = "derive")]
mod zero_copy;

#[kani::proof]
fn quick_discriminator_u8_roundtrips() {
	let value: u8 = kani::any();
	let mut bytes = [0u8; 1];
	value.write_discriminator(&mut bytes);

	assert_eq!(u8::discriminator_from_bytes(&bytes), Ok(value));
	assert!(value.matches_discriminator(&bytes));
}

#[kani::proof]
fn quick_discriminator_u16_roundtrips() {
	let value: u16 = kani::any();
	let mut bytes = [0u8; 2];
	value.write_discriminator(&mut bytes);

	assert_eq!(u16::discriminator_from_bytes(&bytes), Ok(value));
	assert!(value.matches_discriminator(&bytes));
}

#[kani::proof]
fn quick_discriminator_u32_roundtrips() {
	let value: u32 = kani::any();
	let mut bytes = [0u8; 4];
	value.write_discriminator(&mut bytes);

	assert_eq!(u32::discriminator_from_bytes(&bytes), Ok(value));
	assert!(value.matches_discriminator(&bytes));
}

#[kani::proof]
fn quick_discriminator_u64_roundtrips() {
	let value: u64 = kani::any();
	let mut bytes = [0u8; 8];
	value.write_discriminator(&mut bytes);

	assert_eq!(u64::discriminator_from_bytes(&bytes), Ok(value));
	assert!(value.matches_discriminator(&bytes));
}

#[kani::proof]
fn quick_discriminator_parsers_reject_every_short_length() {
	let bytes: [u8; 8] = kani::any();
	let len: usize = kani::any();
	kani::assume(len < bytes.len());
	let data = &bytes[..len];

	if len < u8::BYTES {
		assert_eq!(
			u8::discriminator_from_bytes(data),
			Err(ProgramError::InvalidInstructionData)
		);
	}
	if len < u16::BYTES {
		assert_eq!(
			u16::discriminator_from_bytes(data),
			Err(ProgramError::InvalidInstructionData)
		);
		assert!(!kani::any::<u16>().matches_discriminator(data));
	}
	if len < u32::BYTES {
		assert_eq!(
			u32::discriminator_from_bytes(data),
			Err(ProgramError::InvalidInstructionData)
		);
		assert!(!kani::any::<u32>().matches_discriminator(data));
	}
	assert_eq!(
		u64::discriminator_from_bytes(data),
		Err(ProgramError::InvalidInstructionData)
	);
	assert!(!kani::any::<u64>().matches_discriminator(data));
}

#[kani::proof]
fn quick_discriminator_matching_agrees_with_parsing() {
	let bytes: [u8; 8] = kani::any();
	let expected: u64 = kani::any();
	let parsed = u64::discriminator_from_bytes(&bytes);

	assert_eq!(
		expected.matches_discriminator(&bytes),
		parsed == Ok(expected)
	);
}

#[kani::proof]
fn quick_migration_version_codecs_roundtrip() {
	let value_u8: u8 = kani::any();
	let value_u16: u16 = kani::any();
	let value_u32: u32 = kani::any();
	let mut bytes_u8 = [0_u8; 1];
	let mut bytes_u16 = [0_u8; 2];
	let mut bytes_u32 = [0_u8; 4];

	assert!(<u8 as crate::MigrationVersion>::write_le(value_u8, &mut bytes_u8).is_ok());
	assert!(<u16 as crate::MigrationVersion>::write_le(value_u16, &mut bytes_u16).is_ok());
	assert!(<u32 as crate::MigrationVersion>::write_le(value_u32, &mut bytes_u32).is_ok());
	assert_eq!(
		<u8 as crate::MigrationVersion>::read_le(&bytes_u8),
		Ok(value_u8),
	);
	assert_eq!(
		<u16 as crate::MigrationVersion>::read_le(&bytes_u16),
		Ok(value_u16),
	);
	assert_eq!(
		<u32 as crate::MigrationVersion>::read_le(&bytes_u32),
		Ok(value_u32),
	);
}

#[kani::proof]
fn quick_migration_header_classification_matches_numeric_ordering() {
	let stored: u32 = kani::any();
	let mut data = [0_u8; 6];
	ProofVersioned::write_discriminator(&mut data);
	assert!(ProofVersioned::write_migration_version(stored, &mut data).is_ok());

	let classification = ProofVersioned::inspect_migration_version(&data);
	match stored.cmp(&ProofVersioned::CURRENT_VERSION) {
		core::cmp::Ordering::Less => {
			assert!(matches!(
				classification,
				Ok(crate::StoredVersion::Stale {
					stored: value,
					current: 7,
				}) if value == stored
			))
		}
		core::cmp::Ordering::Equal => {
			assert_eq!(classification, Ok(crate::StoredVersion::Current(stored)));
		}
		core::cmp::Ordering::Greater => {
			assert!(matches!(
				classification,
				Ok(crate::StoredVersion::Future {
					stored: value,
					current: 7,
				}) if value == stored
			))
		}
	}
}

#[kani::proof]
fn quick_checked_send_conserves_lamports_or_rejects_without_a_result() {
	let sender: u64 = kani::any();
	let recipient: u64 = kani::any();
	let lamports: u64 = kani::any();
	let result = checked_send_balances(sender, recipient, lamports);

	match result {
		Ok((new_sender, new_recipient)) => {
			assert_eq!(new_sender, sender - lamports);
			assert_eq!(new_recipient, recipient + lamports);
			assert_eq!(
				u128::from(new_sender) + u128::from(new_recipient),
				u128::from(sender) + u128::from(recipient)
			);
		}
		Err(ProgramError::InsufficientFunds) => assert!(sender < lamports),
		Err(ProgramError::ArithmeticOverflow) => {
			assert!(sender >= lamports);
			assert!(recipient.checked_add(lamports).is_none());
		}
		Err(error) => panic!("unexpected transfer error: {error:?}"),
	}
}

#[kani::proof]
fn quick_checked_close_conserves_lamports_or_rejects_overflow() {
	let sender: u64 = kani::any();
	let recipient: u64 = kani::any();
	let result = checked_close_balance(sender, recipient);

	match result {
		Ok(new_recipient) => {
			assert_eq!(new_recipient, sender + recipient);
			assert_eq!(
				u128::from(new_recipient),
				u128::from(sender) + u128::from(recipient)
			);
		}
		Err(ProgramError::ArithmeticOverflow) => {
			assert!(recipient.checked_add(sender).is_none());
		}
		Err(error) => panic!("unexpected close error: {error:?}"),
	}
}

#[cfg(feature = "account-resize")]
#[kani::proof]
fn quick_realloc_plan_rejects_only_oversized_growth() {
	let current_size: usize = kani::any();
	let target_size: usize = kani::any();
	let current_lamports: u64 = kani::any();
	let minimum_balance: u64 = kani::any();
	let result = ReallocPlan::try_new(current_size, target_size, current_lamports, minimum_balance);
	let oversized = target_size
		.checked_sub(current_size)
		.is_some_and(|growth| growth > MAX_PERMITTED_DATA_INCREASE);

	assert_eq!(result.is_err(), oversized);
}

#[cfg(feature = "account-resize")]
#[kani::proof]
fn quick_unchanged_realloc_never_transfers_lamports() {
	let size: usize = kani::any();
	let current_lamports: u64 = kani::any();
	let minimum_balance: u64 = kani::any();
	let result = ReallocPlan::try_new(size, size, current_lamports, minimum_balance);

	assert_eq!(
		result,
		Ok(ReallocPlan {
			target_size: size,
			adjustment: RentAdjustment::None,
		})
	);
}

#[cfg(feature = "account-resize")]
#[kani::proof]
fn quick_realloc_plan_direction_and_amount_are_exact() {
	let current_size: usize = kani::any();
	let target_size: usize = kani::any();
	let current_lamports: u64 = kani::any();
	let minimum_balance: u64 = kani::any();
	let result = ReallocPlan::try_new(current_size, target_size, current_lamports, minimum_balance);

	let Ok(plan) = result else {
		assert!(target_size > current_size);
		return;
	};

	match plan.adjustment {
		RentAdjustment::Fund { lamports } => {
			assert!(target_size > current_size);
			assert!(minimum_balance > current_lamports);
			assert_eq!(lamports, minimum_balance - current_lamports);
			assert_eq!(current_lamports + lamports, minimum_balance);
		}
		RentAdjustment::Refund { lamports } => {
			assert!(target_size < current_size);
			assert!(current_lamports > minimum_balance);
			assert_eq!(lamports, current_lamports - minimum_balance);
			assert_eq!(current_lamports - lamports, minimum_balance);
		}
		RentAdjustment::None => {
			assert!(
				target_size == current_size
					|| current_lamports == minimum_balance
					|| (target_size > current_size && current_lamports > minimum_balance)
					|| (target_size < current_size && current_lamports < minimum_balance)
			);
		}
	}
}

#[kani::proof]
fn quick_instruction_metadata_helpers_preserve_address_and_flags() {
	let address = Address::new_from_array(kani::any());

	assert_eq!(
		transaction::writable_signer(&address),
		(address, true, true)
	);
	assert_eq!(transaction::writable(&address), (address, false, true));
	assert_eq!(
		transaction::readonly_signer(&address),
		(address, true, false)
	);
	assert_eq!(transaction::readonly(&address), (address, false, false));
}

#[repr(C)]
struct StoredAccount {
	header: RuntimeAccount,
	data: [u8; 1],
}

impl StoredAccount {
	fn new(address: Address) -> Self {
		Self {
			header: RuntimeAccount {
				borrow_state: NOT_BORROWED,
				is_signer: 0,
				is_writable: 1,
				executable: 0,
				padding: [0; 4],
				address,
				owner: Address::new_from_array([0; 32]),
				lamports: 0,
				data_len: 1,
			},
			data: [0],
		}
	}

	fn view(&mut self) -> AccountView {
		// SAFETY: `StoredAccount` is `repr(C)` and its one-byte data region
		// immediately follows a header whose `data_len` is exactly one.
		unsafe { AccountView::new_unchecked(core::ptr::addr_of_mut!(self.header)) }
	}
}

#[kani::proof]
fn quick_direct_self_transfer_is_rejected_without_mutation() {
	let address = Address::new_from_array(kani::any());
	let program_id = Address::new_from_array([0; 32]);
	let sender_lamports: u64 = kani::any();
	let recipient_lamports: u64 = kani::any();
	let lamports: u64 = kani::any();
	let mut sender = StoredAccount::new(address);
	let mut recipient = StoredAccount::new(address);
	sender.header.lamports = sender_lamports;
	recipient.header.lamports = recipient_lamports;
	let mut sender_view = sender.view();
	let mut recipient_view = recipient.view();

	assert_eq!(
		sender_view.send_owned(&program_id, lamports, &mut recipient_view),
		Err(ProgramError::InvalidArgument)
	);
	assert_eq!(sender_view.lamports(), sender_lamports);
	assert_eq!(recipient_view.lamports(), recipient_lamports);
}

#[kani::proof]
fn quick_close_to_self_is_rejected_without_mutation() {
	let address = Address::new_from_array(kani::any());
	let program_id = Address::new_from_array([0; 32]);
	let sender_lamports: u64 = kani::any();
	let recipient_lamports: u64 = kani::any();
	let mut sender = StoredAccount::new(address);
	let mut recipient = StoredAccount::new(address);
	sender.header.lamports = sender_lamports;
	recipient.header.lamports = recipient_lamports;
	let mut sender_view = sender.view();
	let mut recipient_view = recipient.view();

	assert_eq!(
		sender_view.close_with_recipient(&program_id, &mut recipient_view),
		Err(ProgramError::InvalidArgument)
	);
	assert_eq!(sender_view.lamports(), sender_lamports);
	assert_eq!(recipient_view.lamports(), recipient_lamports);
}

#[kani::proof]
fn quick_cpi_handle_conversion_preserves_order_and_privileges() {
	let first_address = Address::new_from_array(kani::any());
	let second_address = Address::new_from_array(kani::any());
	let third_address = Address::new_from_array(kani::any());
	let mut first = StoredAccount::new(first_address);
	let mut second = StoredAccount::new(second_address);
	let mut third = StoredAccount::new(third_address);
	let first_view = first.view();
	let second_view = second.view();
	let third_view = third.view();
	let handles = [
		CpiHandle::writable_signer(&first_view)
			.unwrap_or_else(|error| panic!("writable fixture rejected: {error:?}")),
		CpiHandle::writable(&second_view)
			.unwrap_or_else(|error| panic!("writable fixture rejected: {error:?}")),
		CpiHandle::readonly(&third_view),
	];
	let accounts = handles.map(CpiHandle::instruction_account);

	assert_eq!(*accounts[0].address, first_address);
	assert!(accounts[0].is_writable);
	assert!(accounts[0].is_signer);
	assert_eq!(*accounts[1].address, second_address);
	assert!(accounts[1].is_writable);
	assert!(!accounts[1].is_signer);
	assert_eq!(*accounts[2].address, third_address);
	assert!(!accounts[2].is_writable);
	assert!(!accounts[2].is_signer);
}

#[kani::proof]
#[kani::unwind(6)]
fn quick_has_no_duplicates_ascending_implies_pairwise_distinct() {
	let mut pool = [
		StoredAccount::new(Address::new_from_array([1; 32])),
		StoredAccount::new(Address::new_from_array([2; 32])),
		StoredAccount::new(Address::new_from_array([3; 32])),
		StoredAccount::new(Address::new_from_array([4; 32])),
	];
	for account in &mut pool {
		account.header.is_writable = u8::from(kani::any::<bool>());
	}
	let views_pool = [
		pool[0].view(),
		pool[1].view(),
		pool[2].view(),
		pool[3].view(),
	];

	let len: usize = kani::any();
	kani::assume(len <= 4);
	let mut selected = [views_pool[0]; 4];
	let mut i = 0;
	while i < len {
		let pick: usize = kani::any();
		kani::assume(pick < 4);
		selected[i] = views_pool[pick];
		i += 1;
	}

	let slice = &selected[..len];
	let dup_flags = crate::entry::scan_direct_dup_flags(slice);
	if (dup_flags & crate::entry::DUP_ANY_MASK) == 0 {
		assert!(crate::entry::has_no_duplicates_ascending(slice));
		let mut a = 0;
		while a < len {
			let mut b = a + 1;
			while b < len {
				assert!(slice[a] != slice[b]);
				b += 1;
			}
			a += 1;
		}
	}
	if (dup_flags & crate::entry::DUP_WRITABLE_MASK) == 0 {
		let mut a = 0;
		while a < len {
			let mut b = a + 1;
			while b < len {
				if slice[a].is_writable() && slice[b].is_writable() {
					assert!(slice[a] != slice[b]);
				}
				b += 1;
			}
			a += 1;
		}
	}
}

#[kani::proof]
#[kani::unwind(5)]
fn quick_direct_mut_precheck_k1_k2_matches_pairwise_validator() {
	let mut pool = [
		StoredAccount::new(Address::new_from_array([1; 32])),
		StoredAccount::new(Address::new_from_array([2; 32])),
		StoredAccount::new(Address::new_from_array([3; 32])),
	];
	for account in &mut pool {
		account.header.is_writable = u8::from(kani::any::<bool>());
	}
	let views_pool = [pool[0].view(), pool[1].view(), pool[2].view()];
	let mut table = [views_pool[0]; 3];
	for slot in &mut table {
		let pick: usize = kani::any();
		kani::assume(pick < 3);
		*slot = views_pool[pick];
	}

	if kani::any::<bool>() {
		// K = 1 (`MUT_MASK = 0b010`)
		let expected = crate::entry::direct_validate_mut_aliasing_64_status(&table, 0b010);
		let actual = crate::entry::validate_exact_direct_inline::<0b010>(&table);
		assert_eq!(actual, expected);
	} else {
		// K = 2 (`MUT_MASK = 0b101`)
		let expected = crate::entry::direct_validate_mut_aliasing_64_status(&table, 0b101);
		let actual = crate::entry::validate_exact_direct_inline::<0b101>(&table);
		assert_eq!(actual, expected);
	}
}

#[kani::proof]
#[kani::unwind(5)]
fn quick_direct_mut_precheck_k3_matches_pairwise_validator() {
	let mut pool = [
		StoredAccount::new(Address::new_from_array([1; 32])),
		StoredAccount::new(Address::new_from_array([2; 32])),
		StoredAccount::new(Address::new_from_array([3; 32])),
	];
	for account in &mut pool {
		account.header.is_writable = u8::from(kani::any::<bool>());
	}
	let views_pool = [pool[0].view(), pool[1].view(), pool[2].view()];
	let mut table = [views_pool[0]; 3];
	for slot in &mut table {
		let pick: usize = kani::any();
		kani::assume(pick < 3);
		*slot = views_pool[pick];
	}

	let expected = crate::entry::direct_validate_mut_aliasing_64_status(&table, 0b111);
	let actual = crate::entry::validate_exact_direct_inline::<0b111>(&table);
	assert_eq!(actual, expected);
}

#[kani::proof]
#[kani::unwind(6)]
fn quick_direct_mut_precheck_k4_matches_pairwise_validator() {
	let mut pool = [
		StoredAccount::new(Address::new_from_array([1; 32])),
		StoredAccount::new(Address::new_from_array([2; 32])),
		StoredAccount::new(Address::new_from_array([3; 32])),
		StoredAccount::new(Address::new_from_array([4; 32])),
	];
	for account in &mut pool {
		account.header.is_writable = u8::from(kani::any::<bool>());
	}
	let views_pool = [
		pool[0].view(),
		pool[1].view(),
		pool[2].view(),
		pool[3].view(),
	];
	let mut table = [views_pool[0]; 4];
	for slot in &mut table {
		let pick: usize = kani::any();
		kani::assume(pick < 4);
		*slot = views_pool[pick];
	}

	let expected = crate::entry::direct_validate_mut_aliasing_64_status(&table, 0b1111);
	let actual = crate::entry::validate_exact_direct_inline::<0b1111>(&table);
	assert_eq!(actual, expected);
}

#[kani::proof]
#[kani::unwind(7)]
fn quick_direct_mut_precheck_k5_shared_matches_pairwise_validator() {
	let mut pool = [
		StoredAccount::new(Address::new_from_array([1; 32])),
		StoredAccount::new(Address::new_from_array([2; 32])),
		StoredAccount::new(Address::new_from_array([3; 32])),
		StoredAccount::new(Address::new_from_array([4; 32])),
		StoredAccount::new(Address::new_from_array([5; 32])),
	];
	for account in &mut pool {
		account.header.is_writable = u8::from(kani::any::<bool>());
	}
	let views_pool = [
		pool[0].view(),
		pool[1].view(),
		pool[2].view(),
		pool[3].view(),
		pool[4].view(),
	];
	let mut table = [views_pool[0]; 5];
	for slot in &mut table {
		let pick: usize = kani::any();
		kani::assume(pick < 5);
		*slot = views_pool[pick];
	}

	let expected = crate::entry::direct_validate_mut_aliasing_64_status(&table, 0b1_1111);
	let actual = crate::entry::precheck_direct_mut_64_shared(&mut table, 0b1_1111);
	assert_eq!(actual, expected);
}

#[kani::proof]
#[kani::unwind(34)]
fn quick_validate_signer_mask_64_matches_reference() {
	let program_id = Address::new_from_array([0xAA; 32]);
	let other_id = Address::new_from_array([0x11; 32]);
	let mut accounts = [
		StoredAccount::new(other_id),
		StoredAccount::new(other_id),
		StoredAccount::new(other_id),
		StoredAccount::new(other_id),
	];
	for account in &mut accounts {
		account.header.is_signer = u8::from(kani::any::<bool>());
		if kani::any::<bool>() {
			account.header.address = program_id;
		}
	}
	let views = [
		accounts[0].view(),
		accounts[1].view(),
		accounts[2].view(),
		accounts[3].view(),
	];

	let len: usize = kani::any();
	kani::assume(len <= 4);
	let slice = &views[..len];
	let signer_mask: u64 = u64::from(kani::any::<u8>() & 0x0F);
	let opt_mask: u64 = u64::from(kani::any::<u8>() & 0x0F);

	let actual = crate::entry::validate_signer_mask_64(&program_id, slice, signer_mask, opt_mask);

	let mut expected = crate::pinocchio::SUCCESS;
	let mut i = 0;
	while i < len {
		let bit = 1_u64 << i;
		if (signer_mask & bit) != 0 {
			let omitted = (opt_mask & bit) != 0 && slice[i].address() == &program_id;
			if !omitted && !slice[i].is_signer() {
				expected = crate::entry::__error_to_u64(ProgramError::MissingRequiredSignature);
				break;
			}
		}
		i += 1;
	}

	assert_eq!(actual, expected);
}

#[kani::proof]
#[kani::unwind(10)]
fn quick_dense_route_lookup_bounds_and_exactness() {
	fn dummy_handler<'a>(_ctx: &mut crate::TableDispatchContext<'a>) -> u64 {
		0
	}

	let desc_a = crate::DirectRouteDesc {
		handler: dummy_handler,
		mut_mask: 1,
		signer_mask: 0,
		opt_mask: 0,
		unique_mask: 0,
		min_accounts: 1,
		max_accounts: 1,
		mode: crate::ROUTE_EXACT,
		flags: 0,
		rem_mut_start: crate::ROUTE_NO_REMAINING_MUT,
	};
	let desc_b = crate::DirectRouteDesc {
		mut_mask: 2,
		..desc_a
	};
	let routes = [desc_a, desc_b];

	let len: usize = kani::any();
	kani::assume((1..=8).contains(&len));
	let base: u64 = kani::any();
	kani::assume(base <= u64::MAX - (len as u64 - 1));

	let mut index_table = [crate::ROUTE_INVALID; 8];
	let mut i = 0;
	while i < len {
		let raw: u8 = kani::any();
		kani::assume(raw < 2 || raw == crate::ROUTE_INVALID);
		index_table[i] = raw;
		i += 1;
	}

	let disc: u64 = kani::any();
	let result = crate::__lookup_dense_route(disc, base, &index_table[..len], &routes);

	if disc >= base && disc - base < len as u64 {
		let slot = (disc - base) as usize;
		let idx = index_table[slot];
		if idx == crate::ROUTE_INVALID {
			assert!(result.is_none());
		} else {
			let found = result.expect("in-bounds valid slot must return Some");
			assert_eq!(found.mut_mask, routes[usize::from(idx)].mut_mask);
		}
	} else {
		assert!(result.is_none());
	}
}
