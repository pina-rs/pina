//! Stateful property-based tests for Pina's conservation, lifecycle,
//! reconciliation, and declarative validation invariants.

#![allow(unsafe_code)]
#![allow(missing_docs)]

use pina::*;
use pinocchio::account::NOT_BORROWED;
use pinocchio::account::RuntimeAccount;
use proptest::prelude::*;

const TEST_PROGRAM_ID: Address = address!("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS");
const OTHER_PROGRAM_ID: Address = address!("BuXKn8EiVMKF8zYThuea3xhLq3jUHTTwDDLfCoehq7WG");

#[repr(C)]
struct TestStoredAccount<const N: usize> {
	header: RuntimeAccount,
	data: [u8; N],
}

impl<const N: usize> TestStoredAccount<N> {
	fn new(address_byte: u8, owned: bool, writable: bool, lamports: u64, data: [u8; N]) -> Self {
		let mut address_bytes = [0u8; 32];
		address_bytes[0] = address_byte;

		Self {
			header: RuntimeAccount {
				borrow_state: NOT_BORROWED,
				is_signer: 1,
				is_writable: u8::from(writable),
				executable: 0,
				padding: [0; 4],
				address: Address::new_from_array(address_bytes),
				owner: if owned {
					TEST_PROGRAM_ID
				} else {
					OTHER_PROGRAM_ID
				},
				lamports,
				data_len: N as u64,
			},
			data,
		}
	}

	fn view(&mut self) -> AccountView {
		// SAFETY: `TestStoredAccount<N>` is `repr(C)` and `data` directly follows
		// `header` with `data_len <= N`.
		unsafe { AccountView::new_unchecked(core::ptr::addr_of_mut!(self.header)) }
	}
}

#[derive(Clone, Debug)]
enum LedgerOp {
	Send {
		from: usize,
		to: usize,
		amount: u64,
	},
	Close {
		from: usize,
		to: usize,
		zeroed: bool,
	},
}

fn ledger_op_strategy() -> impl Strategy<Value = LedgerOp> {
	prop_oneof![
		(0usize..4, 0usize..4, any::<u64>())
			.prop_map(|(from, to, amount)| { LedgerOp::Send { from, to, amount } }),
		(0usize..4, 0usize..4, any::<bool>())
			.prop_map(|(from, to, zeroed)| { LedgerOp::Close { from, to, zeroed } }),
	]
}

proptest! {
	#[test]
	fn stateful_lamport_ledger_always_conserves_total_value(
		init_lamports in prop::array::uniform4(any::<u64>()),
		init_owned in prop::array::uniform4(any::<bool>()),
		init_writable in prop::array::uniform4(any::<bool>()),
		init_data in prop::array::uniform4(any::<[u8; 8]>()),
		ops in prop::collection::vec(ledger_op_strategy(), 1..20),
	) {
		let mut accounts = [
			TestStoredAccount::new(1, init_owned[0], init_writable[0], init_lamports[0], init_data[0]),
			TestStoredAccount::new(2, init_owned[1], init_writable[1], init_lamports[1], init_data[1]),
			TestStoredAccount::new(3, init_owned[2], init_writable[2], init_lamports[2], init_data[2]),
			TestStoredAccount::new(4, init_owned[3], init_writable[3], init_lamports[3], init_data[3]),
		];

		let initial_total: u128 = accounts.iter().map(|acct| u128::from(acct.header.lamports)).sum();

		for op in ops {
			match op {
				LedgerOp::Send { from, to, amount } => {
					let from_before = accounts[from].header.lamports;
					let to_before = accounts[to].header.lamports;
					let result = if from == to {
						let mut view_a = accounts[from].view();
						let mut view_b = view_a;
						view_a.send_owned(&TEST_PROGRAM_ID, amount, &mut view_b)
					} else {
						let mut view_a = accounts[from].view();
						let mut view_b = accounts[to].view();
						view_a.send_owned(&TEST_PROGRAM_ID, amount, &mut view_b)
					};

					if result.is_ok() {
						prop_assert_ne!(from, to);
						prop_assert_eq!(accounts[from].header.lamports, from_before - amount);
						prop_assert_eq!(accounts[to].header.lamports, to_before + amount);
					} else {
						prop_assert_eq!(accounts[from].header.lamports, from_before);
						prop_assert_eq!(accounts[to].header.lamports, to_before);
					}
				}
				LedgerOp::Close { from, to, zeroed } => {
					let from_before = accounts[from].header.lamports;
					let to_before = accounts[to].header.lamports;
					let data_before = accounts[from].data;
					let len_before = accounts[from].header.data_len;
					let result = if from == to {
						let mut view_a = accounts[from].view();
						let mut view_b = view_a;
						if zeroed {
							view_a.close_account_zeroed(&TEST_PROGRAM_ID, &mut view_b)
						} else {
							view_a.close_with_recipient(&TEST_PROGRAM_ID, &mut view_b)
						}
					} else {
						let mut view_a = accounts[from].view();
						let mut view_b = accounts[to].view();
						if zeroed {
							view_a.close_account_zeroed(&TEST_PROGRAM_ID, &mut view_b)
						} else {
							view_a.close_with_recipient(&TEST_PROGRAM_ID, &mut view_b)
						}
					};

					if result.is_ok() {
						prop_assert_ne!(from, to);
						prop_assert_eq!(accounts[from].header.lamports, 0);
						prop_assert_eq!(accounts[from].header.data_len, 0);
						prop_assert_eq!(accounts[to].header.lamports, to_before + from_before);
						if zeroed {
							prop_assert!(accounts[from].data[..len_before as usize].iter().all(|b| *b == 0));
						}
					} else {
						prop_assert_eq!(accounts[from].header.lamports, from_before);
						prop_assert_eq!(accounts[from].header.data_len, len_before);
						prop_assert_eq!(accounts[from].data, data_before);
						prop_assert_eq!(accounts[to].header.lamports, to_before);
					}
				}
			}

			let running_total: u128 = accounts.iter().map(|acct| u128::from(acct.header.lamports)).sum();
			prop_assert_eq!(running_total, initial_total);
		}
	}
}

#[cfg(feature = "token")]
proptest! {
	#[test]
	fn token_reconcile_debit_matches_exact_iff_specification(
		before in any::<u64>(),
		after in any::<u64>(),
		amount in any::<u64>(),
	) {
		let expected = amount > 0 && before >= after && (before - after) == amount;
		let result = token::verified::reconcile_debit(before, after, amount);
		prop_assert_eq!(result.is_ok(), expected);
	}

	#[test]
	fn token_reconcile_credit_at_most_matches_exact_iff_specification(
		before in any::<u64>(),
		after in any::<u64>(),
		amount in any::<u64>(),
	) {
		let expected = amount > 0 && after > before && (after - before) <= amount;
		let result = token::verified::reconcile_credit_at_most(before, after, amount);
		prop_assert_eq!(result.is_ok(), expected);
	}
}

#[cfg(all(feature = "derive", feature = "validation"))]
mod validated_lifecycle {
	use super::*;

	#[discriminator(crate = ::pina)]
	enum PropAccountKind {
		BoundedVault = 5,
	}

	#[account(crate = ::pina, discriminator = PropAccountKind)]
	struct BoundedVault {
		#[pina(validate(value >= 1 && value <= 10_000))]
		pub limit: u64,
		pub active: bool,
	}

	fn raw_vault_strategy() -> impl Strategy<Value = [u8; BoundedVault::SIZE]> {
		prop_oneof![
			any::<[u8; BoundedVault::SIZE]>(),
			(1u64..=10_000u64, any::<bool>()).prop_map(|(limit, active)| {
				let mut bytes = [0u8; BoundedVault::SIZE];
				bytes[0] = PropAccountKind::BoundedVault as u8;
				bytes[1..9].copy_from_slice(&limit.to_le_bytes());
				bytes[9] = u8::from(active);
				bytes
			}),
		]
	}

	proptest! {
		#[test]
		fn validated_account_decode_and_close_lifecycle(
			raw in raw_vault_strategy(),
			init_limit in 1u64..=10_000u64,
			init_active in any::<bool>(),
			lamports in 1u64..=1_000_000u64,
			recipient_lamports in 0u64..=1_000_000u64,
		) {
			let limit_val = u64::from_le_bytes([
				raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7], raw[8],
			]);
			let expected_valid = raw[0] == PropAccountKind::BoundedVault as u8
				&& (1..=10_000).contains(&limit_val)
				&& raw[9] <= 1;

			let mut scratch = raw;
			let decode = BoundedVault::try_from_bytes_mut(&mut scratch);
			prop_assert_eq!(decode.is_ok(), expected_valid);
			if decode.is_err() {
				prop_assert_eq!(scratch, raw);
			}

			let mut account = TestStoredAccount::new(10, true, true, lamports, [0u8; BoundedVault::SIZE]);
			let mut recipient = TestStoredAccount::new(11, false, true, recipient_lamports, [0u8; 1]);

			let init_result = BoundedVault::initialize(&mut account.data, |state| {
				state.limit.set(init_limit);
				state.active.set(init_active);
				Ok(())
			});
			prop_assert!(init_result.is_ok());

			let mut acct_view = account.view();
			let mut rec_view = recipient.view();
			{
				let loaded = acct_view.as_account::<BoundedVault>(&TEST_PROGRAM_ID);
				prop_assert!(loaded.is_ok());
				if let Ok(loaded) = loaded {
					prop_assert_eq!(loaded.limit.get(), init_limit);
					prop_assert_eq!(loaded.active.get(), init_active);
				}
			}

			prop_assert!(acct_view.close_account_zeroed(&TEST_PROGRAM_ID, &mut rec_view).is_ok());

			prop_assert_eq!(account.header.lamports, 0);
			prop_assert_eq!(account.header.data_len, 0);
			prop_assert_eq!(recipient.header.lamports, lamports + recipient_lamports);
			prop_assert!(account.data.iter().all(|b| *b == 0));
			prop_assert!(acct_view.as_account::<BoundedVault>(&TEST_PROGRAM_ID).is_err());
		}
	}
}
