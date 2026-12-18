//! LEMMA-style "if and only if" Kani proofs for Pina's account guards,
//! conservation-critical lamport helpers, token reconciliation, and PDA seed
//! boundaries.

use crate::AccountInfoValidation;
use crate::Address;
use crate::CloseAccountWithRecipient;
use crate::LamportTransfer;
use crate::MAX_SEED_LEN;
use crate::MAX_SEEDS;
use crate::ProgramError;
use crate::address;
use crate::create_program_address;
use crate::is_derived_address;
use crate::pda::hashes_to_program_address;
use crate::pinocchio::AccountView;
use crate::pinocchio::account::NOT_BORROWED;
use crate::pinocchio::account::RuntimeAccount;
#[cfg(feature = "token")]
use crate::token::verified;

const SYSVAR_OWNER: Address = address!("Sysvar1111111111111111111111111111111111111");

/// Stack-backed `RuntimeAccount` plus trailing data buffer for Kani proofs.
///
/// Mirrors the exact contiguous `[RuntimeAccount | data...]` layout Pinocchio's
/// `AccountView` expects without invoking heap allocation or runtime syscalls.
#[repr(C)]
pub(super) struct ProofAccount<const N: usize> {
	pub(super) header: RuntimeAccount,
	pub(super) data: [u8; N],
}

impl<const N: usize> ProofAccount<N> {
	pub(super) fn symbolic(data_len: u64) -> Self {
		let is_signer: bool = kani::any();
		let is_writable: bool = kani::any();
		let executable: bool = kani::any();
		let address = Address::new_from_array(kani::any());
		let owner = Address::new_from_array(kani::any());
		let lamports: u64 = kani::any();
		let data: [u8; N] = kani::any();

		Self {
			header: RuntimeAccount {
				borrow_state: NOT_BORROWED,
				is_signer: u8::from(is_signer),
				is_writable: u8::from(is_writable),
				executable: u8::from(executable),
				padding: [0; 4],
				address,
				owner,
				lamports,
				data_len,
			},
			data,
		}
	}

	pub(super) fn view(&mut self) -> AccountView {
		// SAFETY: `ProofAccount<N>` is `repr(C)` and `data` immediately follows
		// `header`. Callers keep `header.data_len <= N` before dereferencing
		// account bytes through the returned `AccountView`.
		unsafe { AccountView::new_unchecked(core::ptr::addr_of_mut!(self.header)) }
	}
}

#[kani::proof]
fn quick_guard_signer_iff_is_signer() {
	let mut account = ProofAccount::<1>::symbolic(1);
	let expected = account.header.is_signer != 0;
	let lamports_before = account.header.lamports;
	let data_before = account.data;
	let view = account.view();

	match view.assert_signer() {
		Ok(_) => assert!(expected),
		Err(ProgramError::MissingRequiredSignature) => assert!(!expected),
		Err(other) => panic!("unexpected signer error: {other:?}"),
	}

	assert_eq!(account.header.lamports, lamports_before);
	assert_eq!(account.data, data_before);
}

#[kani::proof]
fn quick_guard_writable_iff_is_writable() {
	let mut account = ProofAccount::<1>::symbolic(1);
	let expected = account.header.is_writable != 0;
	let view = account.view();

	match view.assert_writable() {
		Ok(_) => assert!(expected),
		Err(ProgramError::InvalidAccountData) => assert!(!expected),
		Err(other) => panic!("unexpected writable error: {other:?}"),
	}
}

#[kani::proof]
fn quick_guard_executable_iff_executable() {
	let mut account = ProofAccount::<1>::symbolic(1);
	let expected = account.header.executable != 0;
	let view = account.view();

	match view.assert_executable() {
		Ok(_) => assert!(expected),
		Err(ProgramError::InvalidAccountData) => assert!(!expected),
		Err(other) => panic!("unexpected executable error: {other:?}"),
	}
}

#[kani::proof]
fn quick_guard_empty_and_not_empty_iff_data_len_zero() {
	let len: u64 = kani::any();
	let mut account = ProofAccount::<1>::symbolic(len);
	let view = account.view();

	match view.assert_empty() {
		Ok(_) => assert_eq!(len, 0),
		Err(ProgramError::AccountAlreadyInitialized) => assert_ne!(len, 0),
		Err(other) => panic!("unexpected empty error: {other:?}"),
	}

	match view.assert_not_empty() {
		Ok(_) => assert_ne!(len, 0),
		Err(ProgramError::UninitializedAccount) => assert_eq!(len, 0),
		Err(other) => panic!("unexpected not_empty error: {other:?}"),
	}
}

#[kani::proof]
fn quick_guard_data_len_iff_exact_length() {
	let actual_len: usize = kani::any();
	let expected_len: usize = kani::any();
	let mut account = ProofAccount::<1>::symbolic(actual_len as u64);
	let view = account.view();

	match view.assert_data_len(expected_len) {
		Ok(_) => assert_eq!(actual_len, expected_len),
		Err(ProgramError::InvalidAccountData) => assert_ne!(actual_len, expected_len),
		Err(other) => panic!("unexpected data_len error: {other:?}"),
	}
}

#[kani::proof]
fn quick_guard_address_and_addresses_iff_matching() {
	let mut account = ProofAccount::<1>::symbolic(1);
	let first = Address::new_from_array(kani::any());
	let second = Address::new_from_array(kani::any());
	let actual = account.header.address;
	let view = account.view();

	match view.assert_address(&first) {
		Ok(_) => assert_eq!(actual, first),
		Err(ProgramError::InvalidAccountData) => assert_ne!(actual, first),
		Err(other) => panic!("unexpected address error: {other:?}"),
	}

	let allowlist = [first, second];
	match view.assert_addresses(&allowlist) {
		Ok(_) => assert!(actual == first || actual == second),
		Err(ProgramError::InvalidAccountData) => assert!(actual != first && actual != second),
		Err(other) => panic!("unexpected addresses error: {other:?}"),
	}
}

#[kani::proof]
fn quick_guard_owner_and_owners_iff_matching() {
	let mut account = ProofAccount::<1>::symbolic(1);
	let first = Address::new_from_array(kani::any());
	let second = Address::new_from_array(kani::any());
	let actual = account.header.owner;
	let view = account.view();

	match view.assert_owner(&first) {
		Ok(_) => assert_eq!(actual, first),
		Err(ProgramError::InvalidAccountOwner) => assert_ne!(actual, first),
		Err(other) => panic!("unexpected owner error: {other:?}"),
	}

	let allowlist = [first, second];
	match view.assert_owners(&allowlist) {
		Ok(_) => assert!(actual == first || actual == second),
		Err(ProgramError::InvalidAccountOwner) => assert!(actual != first && actual != second),
		Err(other) => panic!("unexpected owners error: {other:?}"),
	}
}

#[kani::proof]
fn quick_guard_program_iff_address_and_executable() {
	let mut account = ProofAccount::<1>::symbolic(1);
	let expected_id = Address::new_from_array(kani::any());
	let matches = account.header.address == expected_id && account.header.executable != 0;
	let view = account.view();

	match view.assert_program(&expected_id) {
		Ok(_) => assert!(matches),
		Err(ProgramError::InvalidAccountData) => assert!(!matches),
		Err(other) => panic!("unexpected program error: {other:?}"),
	}
}

#[kani::proof]
fn quick_guard_sysvar_iff_sysvar_owner_and_address() {
	let mut account = ProofAccount::<1>::symbolic(1);
	let expected_sysvar = Address::new_from_array(kani::any());
	let owner_ok = account.header.owner == SYSVAR_OWNER;
	let address_ok = account.header.address == expected_sysvar;
	let view = account.view();

	match view.assert_sysvar(&expected_sysvar) {
		Ok(_) => assert!(owner_ok && address_ok),
		Err(ProgramError::InvalidAccountOwner) => assert!(!owner_ok),
		Err(ProgramError::InvalidAccountData) => assert!(owner_ok && !address_ok),
		Err(other) => panic!("unexpected sysvar error: {other:?}"),
	}
}

#[kani::proof]
fn quick_send_owned_enforces_preconditions_and_conserves_lamports() {
	let program_id = Address::new_from_array(kani::any());
	let lamports: u64 = kani::any();
	let mut sender = ProofAccount::<1>::symbolic(1);
	let mut recipient = ProofAccount::<1>::symbolic(1);

	let owner_ok = sender.header.owner == program_id;
	let sender_writable = sender.header.is_writable != 0;
	let recipient_writable = recipient.header.is_writable != 0;
	let distinct = sender.header.address != recipient.header.address;
	let sender_before = sender.header.lamports;
	let recipient_before = recipient.header.lamports;
	let sender_data_before = sender.data;
	let recipient_data_before = recipient.data;

	let mut sender_view = sender.view();
	let mut recipient_view = recipient.view();
	let result = sender_view.send_owned(&program_id, lamports, &mut recipient_view);

	match result {
		Ok(()) => {
			assert!(owner_ok);
			assert!(sender_writable);
			assert!(recipient_writable);
			assert!(distinct);
			assert!(sender_before >= lamports);
			assert_eq!(sender_view.lamports(), sender_before - lamports);
			assert_eq!(recipient_view.lamports(), recipient_before + lamports);
			assert_eq!(
				u128::from(sender_view.lamports()) + u128::from(recipient_view.lamports()),
				u128::from(sender_before) + u128::from(recipient_before)
			);
		}
		Err(error) => {
			if !owner_ok {
				assert_eq!(error, ProgramError::InvalidAccountOwner);
			} else if !sender_writable || !recipient_writable {
				assert_eq!(error, ProgramError::InvalidAccountData);
			} else if !distinct {
				assert_eq!(error, ProgramError::InvalidArgument);
			} else if sender_before < lamports {
				assert_eq!(error, ProgramError::InsufficientFunds);
			} else {
				assert_eq!(error, ProgramError::ArithmeticOverflow);
				assert!(recipient_before.checked_add(lamports).is_none());
			}
			assert_eq!(sender_view.lamports(), sender_before);
			assert_eq!(recipient_view.lamports(), recipient_before);
		}
	}

	assert_eq!(sender.data, sender_data_before);
	assert_eq!(recipient.data, recipient_data_before);
}

#[kani::proof]
fn quick_close_with_recipient_enforces_preconditions_and_conserves_lamports() {
	let program_id = Address::new_from_array(kani::any());
	let mut source = ProofAccount::<4>::symbolic(4);
	let mut recipient = ProofAccount::<1>::symbolic(1);

	let source_writable = source.header.is_writable != 0;
	let owner_ok = source.header.owner == program_id;
	let recipient_writable = recipient.header.is_writable != 0;
	let distinct = source.header.address != recipient.header.address;
	let source_before = source.header.lamports;
	let recipient_before = recipient.header.lamports;
	let source_data_before = source.data;

	let mut source_view = source.view();
	let mut recipient_view = recipient.view();
	let result = source_view.close_with_recipient(&program_id, &mut recipient_view);

	match result {
		Ok(()) => {
			assert!(source_writable);
			assert!(owner_ok);
			assert!(recipient_writable);
			assert!(distinct);
			assert_eq!(source_view.lamports(), 0);
			assert_eq!(source_view.data_len(), 0);
			assert_eq!(
				u128::from(recipient_view.lamports()),
				u128::from(source_before) + u128::from(recipient_before)
			);
			assert!(source.data.iter().all(|byte| *byte == 0));
		}
		Err(error) => {
			if !source_writable {
				assert_eq!(error, ProgramError::InvalidAccountData);
			} else if !owner_ok {
				assert_eq!(error, ProgramError::InvalidAccountOwner);
			} else if !recipient_writable {
				assert_eq!(error, ProgramError::InvalidAccountData);
			} else if !distinct {
				assert_eq!(error, ProgramError::InvalidArgument);
			} else {
				assert_eq!(error, ProgramError::ArithmeticOverflow);
				assert!(recipient_before.checked_add(source_before).is_none());
			}
			assert_eq!(source_view.lamports(), source_before);
			assert_eq!(source_view.data_len(), 4);
			assert_eq!(recipient_view.lamports(), recipient_before);
			assert_eq!(source.data, source_data_before);
		}
	}
}

#[kani::proof]
fn quick_close_account_zeroed_enforces_preconditions_conserves_lamports_and_zeroes_data() {
	let program_id = Address::new_from_array(kani::any());
	let mut source = ProofAccount::<8>::symbolic(8);
	let mut recipient = ProofAccount::<1>::symbolic(1);

	let source_writable = source.header.is_writable != 0;
	let owner_ok = source.header.owner == program_id;
	let recipient_writable = recipient.header.is_writable != 0;
	let distinct = source.header.address != recipient.header.address;
	let source_before = source.header.lamports;
	let recipient_before = recipient.header.lamports;
	let source_data_before = source.data;

	let mut source_view = source.view();
	let mut recipient_view = recipient.view();
	let result = source_view.close_account_zeroed(&program_id, &mut recipient_view);

	match result {
		Ok(()) => {
			assert!(source_writable);
			assert!(owner_ok);
			assert!(recipient_writable);
			assert!(distinct);
			assert_eq!(source_view.lamports(), 0);
			assert_eq!(source_view.data_len(), 0);
			assert_eq!(
				u128::from(recipient_view.lamports()),
				u128::from(source_before) + u128::from(recipient_before)
			);
			assert!(source.data.iter().all(|byte| *byte == 0));
		}
		Err(error) => {
			if !source_writable {
				assert_eq!(error, ProgramError::InvalidAccountData);
			} else if !owner_ok {
				assert_eq!(error, ProgramError::InvalidAccountOwner);
			} else if !recipient_writable {
				assert_eq!(error, ProgramError::InvalidAccountData);
			} else if !distinct {
				assert_eq!(error, ProgramError::InvalidArgument);
			} else {
				assert_eq!(error, ProgramError::ArithmeticOverflow);
				assert!(recipient_before.checked_add(source_before).is_none());
			}
			assert_eq!(source_view.lamports(), source_before);
			assert_eq!(source_view.data_len(), 8);
			assert_eq!(recipient_view.lamports(), recipient_before);
			assert_eq!(source.data, source_data_before);
		}
	}
}

#[cfg(feature = "token")]
#[kani::proof]
fn quick_reconcile_debit_iff_exact_nonzero_debit() {
	let before: u64 = kani::any();
	let after: u64 = kani::any();
	let amount: u64 = kani::any();
	let expected = amount > 0 && before >= after && (before - after) == amount;
	let result = verified::reconcile_debit(before, after, amount);

	assert_eq!(result.is_ok(), expected);
	if let Err(error) = result {
		assert_eq!(
			error,
			ProgramError::from(crate::PinaProgramError::UnverifiedTransfer)
		);
	}
}

#[cfg(feature = "token")]
#[kani::proof]
fn quick_reconcile_credit_at_most_iff_bounded_nonzero_credit() {
	let before: u64 = kani::any();
	let after: u64 = kani::any();
	let amount: u64 = kani::any();
	let expected = amount > 0 && after > before && (after - before) <= amount;
	let result = verified::reconcile_credit_at_most(before, after, amount);

	assert_eq!(result.is_ok(), expected);
	if let Err(error) = result {
		assert_eq!(
			error,
			ProgramError::from(crate::PinaProgramError::UnverifiedTransfer)
		);
	}
}

#[kani::proof]
#[kani::unwind(19)]
fn quick_pda_validate_seeds_iff_within_limits() {
	let buf0 = [0u8; MAX_SEED_LEN + 2];
	let buf1 = [0u8; MAX_SEED_LEN + 2];
	let oversized = [0u8; MAX_SEED_LEN + 1];
	let len0: usize = kani::any();
	let len1: usize = kani::any();
	let seed_count: usize = kani::any();
	let max_seeds: usize = kani::any();
	let bad_index: usize = kani::any();
	let inject_bad: bool = kani::any();
	kani::assume(len0 <= buf0.len());
	kani::assume(len1 <= buf1.len());
	kani::assume(seed_count <= MAX_SEEDS + 1);
	kani::assume(max_seeds == MAX_SEEDS || max_seeds == MAX_SEEDS - 1);
	kani::assume(bad_index < MAX_SEEDS + 1);

	let mut seeds: [&[u8]; MAX_SEEDS + 1] = [b""; MAX_SEEDS + 1];
	seeds[0] = &buf0[..len0];
	seeds[1] = &buf1[..len1];
	if inject_bad {
		seeds[bad_index] = oversized.as_slice();
	}
	let active = &seeds[..seed_count];

	let active_bad = inject_bad && bad_index < seed_count;
	let pos0_ok = (inject_bad && bad_index == 0) || len0 <= MAX_SEED_LEN;
	let pos1_ok = (inject_bad && bad_index == 1) || len1 <= MAX_SEED_LEN;
	let expected = seed_count <= max_seeds
		&& !active_bad
		&& (seed_count == 0 || pos0_ok)
		&& (seed_count <= 1 || pos1_ok);
	let result = crate::pda::validate_pda_seeds(active, max_seeds);

	assert_eq!(result.is_ok(), expected);
	if let Err(error) = result {
		assert_eq!(error, ProgramError::InvalidSeeds);
	}
}

#[kani::proof]
fn quick_pda_create_rejects_excess_seed_count_and_oversized_seed() {
	let program_id = Address::new_from_array(kani::any());
	let too_many: [&[u8]; MAX_SEEDS + 1] = [b""; MAX_SEEDS + 1];

	assert_eq!(
		create_program_address(&too_many, &program_id),
		Err(ProgramError::InvalidSeeds)
	);

	let oversized = [0u8; MAX_SEED_LEN + 1];
	assert_eq!(
		create_program_address(&[oversized.as_slice()], &program_id),
		Err(ProgramError::InvalidSeeds)
	);
}

#[kani::proof]
fn quick_pda_is_derived_address_rejects_oversized_seed() {
	let address = Address::new_from_array(kani::any());
	let program_id = Address::new_from_array(kani::any());
	let bump: u8 = kani::any();
	let oversized = [0u8; MAX_SEED_LEN + 1];

	assert!(!is_derived_address(
		&address,
		&[b"prefix", oversized.as_slice()],
		bump,
		&program_id
	));

	let bump_slice = [bump];
	let mut scratch: [&[u8]; 5] = [&[]; 5];
	assert!(!hashes_to_program_address(
		&address,
		&[b"prefix", oversized.as_slice()],
		&bump_slice,
		&program_id,
		&mut scratch
	));
}
