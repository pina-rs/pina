//! Behavior tests for the migrations program's generated migration contracts.
//!
//! These used to live as `#[cfg(test)]` modules inside `src/lib.rs`. They moved
//! here because a source-including harness outside the program tree (such as the
//! workspace compute-unit harness) cannot discover `migrations/manifest.json`,
//! which would leave the migration-aware codegen unexpanded and these tests
//! uncompilable in that context. From `tests/` the manifest discovery walk finds
//! the program's manifest exactly as it does for an in-crate `#[cfg(test)]` module.

// The program is a cdylib only (see Cargo.toml), so its real types come
// in through a source include rather than an rlib dependency.
#[path = "../src/lib.rs"]
mod program;

// The `#[cfg(test)]` modules these tests came from glob-imported the program
// crate; an integration test imports the included module instead.
use pina::PinaProgramError;
use pina::ProgramError;
use pina::normalize_instruction_data;
use pina::*;
use program::*;

#[repr(C)]
struct ReadOnlyAccount {
	header: pina::pinocchio::account::RuntimeAccount,
	data: [u8; 44],
}

impl ReadOnlyAccount {
	fn new(owner: Address, bytes: &[u8]) -> Self {
		let mut data = [0; 44];
		data[..bytes.len()].copy_from_slice(bytes);

		Self {
			header: pina::pinocchio::account::RuntimeAccount {
				borrow_state: pina::pinocchio::account::NOT_BORROWED,
				is_signer: 0,
				is_writable: 0,
				executable: 0,
				padding: [0; 4],
				address: Address::new_from_array([8; 32]),
				owner,
				lamports: 1,
				data_len: bytes.len() as u64,
			},
			data,
		}
	}

	fn state(owner: Address, version: u8) -> Self {
		let mut data = [0; 44];
		data[0] = MigrationAccount::State as u8;
		data[1] = version;
		data[2..34].fill(9);
		data[34..42].copy_from_slice(&42_u64.to_le_bytes());

		Self::new(owner, &data[..42 + usize::from(version)])
	}

	#[allow(unsafe_code)]
	fn view(&mut self) -> AccountView {
		// SAFETY: the header is followed by enough initialized data for every
		// tested version, and the backing account outlives each view.
		unsafe { AccountView::new_unchecked(core::ptr::addr_of_mut!(self.header)) }
	}
}

#[test]
fn checked_versioned_reader_rejects_foreign_owned_historical_and_current_accounts() {
	for version in 0..=2 {
		let mut backing = ReadOnlyAccount::state(Address::new_from_array([7; 32]), version);
		let account = backing.view();
		let data = account.try_borrow().expect("borrow foreign-owned data");
		let state = State::try_from_bytes_versioned(&data).expect("valid attacker-owned bytes");
		assert_eq!(state.version(), version);
		drop(data);

		let mut alias = backing.view();
		let _guard = alias.try_borrow_mut().expect("hold a conflicting borrow");
		let result: ProgramResult = State::with_versioned_account(&account, &ID, |_| {
			panic!("foreign owners must reject before exposing fields")
		});

		assert_eq!(result, Err(ProgramError::InvalidAccountOwner));
	}
}

#[test]
fn checked_versioned_reader_holds_and_releases_the_read_only_borrow() {
	for version in 0..=2 {
		let mut backing = ReadOnlyAccount::state(ID, version);
		let mut alias = backing.view();
		let account = backing.view();
		let before = backing.data;
		let result = State::with_versioned_account(&account, &ID, |state| {
			assert_eq!(state.version(), version);
			assert_eq!(
				alias.try_borrow_mut().map(|_| ()),
				Err(ProgramError::AccountBorrowFailed),
			);
			let (authority, value) = match state {
				StateVersioned::V0(view) => (view.authority, view.value.get()),
				StateVersioned::V1(view) => (view.authority, view.value.get()),
				StateVersioned::Current(view) => (view.authority, view.value.get()),
			};

			Ok((authority, value))
		});

		assert_eq!(result, Ok((Address::new_from_array([9; 32]), 42)));
		assert_eq!(backing.data, before);
		assert!(
			alias.try_borrow_mut().is_ok(),
			"callback released the borrow"
		);
	}
}

#[test]
fn checked_versioned_reader_propagates_failures_without_calling_the_callback() {
	let mut backing = ReadOnlyAccount::state(ID, 0);
	let mut alias = backing.view();
	let account = backing.view();
	let guard = alias.try_borrow_mut().expect("hold an exclusive borrow");
	let result: ProgramResult = State::with_versioned_account(&account, &ID, |_| {
		panic!("borrow conflicts must reject before the callback")
	});
	assert_eq!(result, Err(ProgramError::AccountBorrowFailed));
	drop(guard);

	backing.data[0] = MigrationAccount::ManualState as u8;
	let result: ProgramResult = State::with_versioned_account(&account, &ID, |_| {
		panic!("malformed data must reject before the callback")
	});
	assert_eq!(result, Err(ProgramError::InvalidAccountData));

	backing.data[0] = MigrationAccount::State as u8;
	let result: ProgramResult =
		State::with_versioned_account(&account, &ID, |_| Err(ProgramError::Custom(42)));
	assert_eq!(result, Err(ProgramError::Custom(42)));
	assert!(alias.try_borrow_mut().is_ok(), "errors release the borrow");
}

#[test]
fn checked_versioned_reader_validates_ownership_for_compact_histories() {
	for owner in [ID, Address::new_from_array([7; 32])] {
		for bytes in [
			&[MigrationAccount::ManualState as u8, 0, 42][..],
			&[MigrationAccount::ManualState as u8, 2, 2, b'4', b'2'][..],
		] {
			let mut backing = ReadOnlyAccount::new(owner, bytes);
			let account = backing.view();
			let result = ManualState::with_versioned_account(&account, &ID, |state| {
				match state {
					ManualStateVersioned::V0(view) => assert_eq!(view.amount, 42),
					ManualStateVersioned::Current(view) => assert_eq!(view.code(), "42"),
					ManualStateVersioned::V1(_) => panic!("unexpected intermediate version"),
				}

				Ok(())
			});
			let expected = if owner == ID {
				Ok(())
			} else {
				Err(ProgramError::InvalidAccountOwner)
			};

			assert_eq!(result, expected);
			assert_eq!(&backing.data[..bytes.len()], bytes);
		}
	}
}

/// The reserved `Migrate` path must reject a mismatched executing program id
/// before any account is migrated, exactly as ordinary instructions do.
#[test]
#[allow(unsafe_code)]
fn reserved_instruction_rejects_a_mismatched_program_id() {
	extern crate std;

	use std::vec::Vec;

	use pina::entrypoint;

	const MAX_ACCOUNTS: usize = 2;

	fn serialize_input() -> Vec<u8> {
		let mut input = Vec::new();
		input.extend_from_slice(&(MAX_ACCOUNTS as u64).to_le_bytes());
		for _ in 0..MAX_ACCOUNTS {
			let mut header = [0_u8; 16];
			header[0] = entrypoint::NON_DUP_MARKER;
			input.extend_from_slice(&header);
			input.extend_from_slice(&[0_u8; 32]);
			input.extend_from_slice(&[0_u8; 32]);
			input.extend_from_slice(&0_u64.to_le_bytes());
			input.extend_from_slice(&0_u64.to_le_bytes());
			input.extend_from_slice(&[0_u8; 10240]);
		}
		// The reserved all-ones discriminator, alone.
		input.extend_from_slice(&1_u64.to_le_bytes());
		input.push(u8::MAX);
		// An executing program id that is not this program's address.
		input.extend_from_slice(&[9_u8; 32]);
		input
	}

	let mut input = serialize_input();
	let mut views = [const { core::mem::MaybeUninit::<AccountView>::uninit() }; MAX_ACCOUNTS];
	// SAFETY: the buffer is a complete runtime input in the layout
	// `deserialize` documents, and it outlives the assertions below.
	let (program_id, count, data) =
		unsafe { entrypoint::deserialize::<MAX_ACCOUNTS>(input.as_mut_ptr(), &mut views) };
	assert_eq!(count, MAX_ACCOUNTS);
	// SAFETY: `count` views were initialized by `deserialize`.
	let accounts = unsafe { core::slice::from_raw_parts_mut(views.as_mut_ptr().cast(), count) };

	let result = MigrationInstruction::process_instruction(program_id, accounts, data);
	assert!(
		result.is_err_and(|error| error.eq(&ProgramError::IncorrectProgramId)),
		"a mismatched program id must be rejected before any migration runs"
	);
}

#[test]
fn generated_instruction_migration_accepts_version_zero_exactly() {
	let mut old = [0_u8; 10];
	old[0] = MigrationInstruction::Update as u8;
	old[1] = 0;
	old[2..].copy_from_slice(&42_u64.to_le_bytes());
	let mut workspace = [0xaa; 12];

	let current = normalize_instruction_data::<UpdateInstruction>(&old, &mut workspace)
		.unwrap_or_else(|error| panic!("normalize instruction: {error:?}"));
	assert!(current.was_migrated());
	assert_eq!(current.source_version(), 0);
	// The historical v0 request walks its adjacent transition and lands on
	// the current v1 envelope. Appending optional accounts to v1 consumed no
	// version, because old requests simply omit them.
	assert_eq!(current.as_bytes()[0..2], [0, 1]);
	assert_eq!(&current.as_bytes()[2..10], &42_u64.to_le_bytes());
	assert_eq!(&current.as_bytes()[10..12], &[0, 0]);
}

#[test]
fn generated_instruction_migration_rejects_trailing_bytes() {
	let mut old = [0_u8; 11];
	old[0] = MigrationInstruction::Update as u8;
	old[1] = 0;
	let mut workspace = [0xaa; 12];

	assert_eq!(
		normalize_instruction_data::<UpdateInstruction>(&old, &mut workspace),
		Err(ProgramError::InvalidInstructionData),
	);
}

/// Events are versioned, not migrated: the program only reads its current
/// layout, and a record an older version emitted is refused rather than
/// converted. Generated clients decode it with that version's own event.
#[test]
fn events_decode_only_their_current_version() {
	let mut current = [0_u8; 12];
	current[0] = MigrationEvent::ValueChanged as u8;
	current[1] = 1;
	current[2..10].copy_from_slice(&42_u64.to_le_bytes());
	current[10..12].copy_from_slice(&7_u16.to_le_bytes());
	let event = ValueChangedEvent::try_from_bytes(&current)
		.unwrap_or_else(|error| panic!("decode current event: {error:?}"));
	assert_eq!(event.value.get(), 42);
	assert_eq!(event.memo.get(), 7);

	let mut historical = [0_u8; 10];
	historical[0] = MigrationEvent::ValueChanged as u8;
	historical[1] = 0;
	historical[2..].copy_from_slice(&42_u64.to_le_bytes());
	let future = [MigrationEvent::ValueChanged as u8, 2, 0, 0];
	for rejected in [&historical[..], &future[..], &[5, 0, 0][..]] {
		assert!(ValueChangedEvent::try_from_bytes(rejected).is_err());
	}
}

#[test]
fn generated_account_migration_walks_every_adjacent_step() {
	let authority = Address::new_from_array([9; 32]);
	let mut old = [0_u8; 42];
	old[0] = MigrationAccount::State as u8;
	old[1] = 0;
	old[2..34].copy_from_slice(authority.as_ref());
	old[34..42].copy_from_slice(&42_u64.to_le_bytes());

	// Step one: v0 -> v1 appends the enabled byte.
	let plan = State::plan_migration(&old)
		.unwrap_or_else(|error| panic!("plan account migration: {error:?}"));
	assert_eq!((plan.from_version(), plan.to_version()), (0, 1));
	assert_eq!(plan.target_size(), 43);
	let mut destination = [0xaa; 43];
	destination[..old.len()].copy_from_slice(&old);
	State::apply_migration(plan.into_payload(), &mut destination);
	State::validate_migration_destination(1, &destination)
		.unwrap_or_else(|error| panic!("validate destination: {error:?}"));
	destination[1] = 1;

	// Step two: v1 -> v2 appends the revision byte, planned from the
	// representation produced by step one.
	let plan = State::plan_migration(&destination)
		.unwrap_or_else(|error| panic!("replan account migration: {error:?}"));
	assert_eq!((plan.from_version(), plan.to_version()), (1, 2));
	assert_eq!(plan.target_size(), 44);
	let mut current = [0xaa; 44];
	current[..destination.len()].copy_from_slice(&destination);
	State::apply_migration(plan.into_payload(), &mut current);
	State::validate_migration_destination(2, &current)
		.unwrap_or_else(|error| panic!("validate current destination: {error:?}"));
	State::write_current_migration_version(&mut current)
		.unwrap_or_else(|error| panic!("write version: {error:?}"));

	assert_eq!(current[0..2], [1, 2]);
	assert_eq!(&current[2..34], authority.as_ref());
	assert_eq!(&current[34..42], &42_u64.to_le_bytes());
	assert_eq!(current[42], 0);
	assert_eq!(current[43], 0);
}

#[test]
fn manual_account_migration_widens_then_converts_to_compact() {
	let old = [MigrationAccount::ManualState as u8, 0, u8::MAX];

	// Step one: v0 -> v1 widens the amount to u16.
	let plan = ManualState::plan_migration(&old)
		.unwrap_or_else(|error| panic!("plan manual account migration: {error:?}"));
	assert_eq!(plan.target_size(), 4);
	let mut destination = [0xaa; 4];
	destination[..old.len()].copy_from_slice(&old);
	ManualState::apply_migration(plan.into_payload(), &mut destination);
	ManualState::validate_migration_destination(1, &destination)
		.unwrap_or_else(|error| panic!("validate manual destination: {error:?}"));
	destination[1] = 1;
	assert_eq!(u16::from_le_bytes([destination[2], destination[3]]), 255);

	// Step two: v1 -> v2 converts the fixed amount into a compact
	// decimal code through the manual fixed-to-compact transition.
	let plan = ManualState::plan_migration(&destination)
		.unwrap_or_else(|error| panic!("replan manual migration: {error:?}"));
	assert_eq!((plan.from_version(), plan.to_version()), (1, 2));
	assert_eq!(plan.target_size(), 6);
	let mut current = [0xaa; 6];
	current[..destination.len()].copy_from_slice(&destination);
	ManualState::apply_migration(plan.into_payload(), &mut current);
	ManualState::validate_migration_destination(2, &current)
		.unwrap_or_else(|error| panic!("validate compact destination: {error:?}"));
	ManualState::write_current_migration_version(&mut current)
		.unwrap_or_else(|error| panic!("write manual version: {error:?}"));

	assert_eq!(current[..2], [MigrationAccount::ManualState as u8, 2]);
	assert_eq!(current[2], 3);
	assert_eq!(&current[3..6], b"255");
}

#[test]
fn compact_account_migration_preserves_active_data_and_discards_spare_bytes() {
	let old = [
		MigrationAccount::CompactState as u8,
		0,
		3,
		b'A',
		b'd',
		b'a',
		0xee,
	];
	let plan = CompactState::plan_migration(&old)
		.unwrap_or_else(|error| panic!("plan compact account migration: {error:?}"));
	assert_eq!(plan.target_size(), 8);
	assert_eq!(plan.working_size(), 8);

	let mut destination = [0xaa; 8];
	destination[..old.len()].copy_from_slice(&old);
	CompactState::apply_migration(plan.into_payload(), &mut destination);
	CompactState::validate_migration_destination(1, &destination)
		.unwrap_or_else(|error| panic!("validate compact destination: {error:?}"));
	CompactState::write_current_migration_version(&mut destination)
		.unwrap_or_else(|error| panic!("write compact version: {error:?}"));
	let state = CompactState::try_from_bytes(&destination)
		.unwrap_or_else(|error| panic!("read compact destination: {error:?}"));

	assert_eq!(state.name(), "Ada");
	assert!(state.tags().is_empty());
	assert!(!destination.contains(&0xee));
}

#[test]
fn compact_account_planner_rejects_forged_historical_lengths() {
	let forged = [MigrationAccount::CompactState as u8, 0, 5, b'A', b'd', b'a'];
	let wrong_discriminator = [0, 0, 0, b'A', b'd', b'a'];

	assert_eq!(
		CompactState::plan_migration(&forged),
		Err(ProgramError::InvalidAccountData),
	);
	assert_eq!(
		CompactState::plan_migration(&wrong_discriminator),
		Err(ProgramError::InvalidAccountData),
	);
	let mut wrong_fixed = [0_u8; 42];
	wrong_fixed[1] = 0;
	assert_eq!(
		State::plan_migration(&wrong_fixed),
		Err(ProgramError::InvalidAccountData),
	);
}

#[test]
fn versioned_view_reads_fixed_historical_representations_without_mutating() {
	let authority = Address::new_from_array([9; 32]);

	// v0: authority + value.
	let mut historical = [0_u8; 42];
	historical[0] = MigrationAccount::State as u8;
	historical[1] = 0;
	historical[2..34].copy_from_slice(authority.as_ref());
	historical[34..42].copy_from_slice(&42_u64.to_le_bytes());
	let snapshot = historical;

	let versioned = State::try_from_bytes_versioned(&historical)
		.unwrap_or_else(|error| panic!("view state v0: {error:?}"));
	assert_eq!(versioned.version(), 0);
	match versioned {
		StateVersioned::V0(view) => {
			assert_eq!(view.authority, authority);
			assert_eq!(view.value.get(), 42);
		}
		_ => panic!("expected the state v0 representation"),
	}
	assert_eq!(historical, snapshot, "reading a view must not mutate bytes");

	// v1: v0 plus `enabled`.
	let mut enabled = [0_u8; 43];
	enabled[..42].copy_from_slice(&historical);
	enabled[1] = 1;
	enabled[42] = 1;
	let versioned = State::try_from_bytes_versioned(&enabled)
		.unwrap_or_else(|error| panic!("view state v1: {error:?}"));
	assert_eq!(versioned.version(), 1);
	match versioned {
		StateVersioned::V1(view) => {
			assert_eq!(view.authority, authority);
			assert_eq!(view.value.get(), 42);
			assert!(bool::from(view.enabled));
		}
		_ => panic!("expected the state v1 representation"),
	}

	// Current v2: v1 plus `revision`.
	let mut current = [0_u8; 44];
	current[..43].copy_from_slice(&enabled);
	current[1] = 2;
	current[43] = 7;
	let versioned = State::try_from_bytes_versioned(&current)
		.unwrap_or_else(|error| panic!("view state current: {error:?}"));
	assert_eq!(versioned.version(), 2);
	match versioned {
		StateVersioned::Current(view) => {
			assert_eq!(view.authority, authority);
			assert_eq!(view.value.get(), 42);
			assert!(bool::from(view.enabled));
			assert_eq!(view.revision, 7);
		}
		_ => panic!("expected the state current representation"),
	}
}

#[test]
fn versioned_view_reads_a_fixed_history_that_ends_compact() {
	let v0 = [MigrationAccount::ManualState as u8, 0, 255];
	let versioned = ManualState::try_from_bytes_versioned(&v0)
		.unwrap_or_else(|error| panic!("view manual v0: {error:?}"));
	assert_eq!(versioned.version(), 0);
	match versioned {
		ManualStateVersioned::V0(view) => assert_eq!(view.amount, 255),
		_ => panic!("expected the manual v0 representation"),
	}

	let v1 = [MigrationAccount::ManualState as u8, 1, 255, 0];
	let versioned = ManualState::try_from_bytes_versioned(&v1)
		.unwrap_or_else(|error| panic!("view manual v1: {error:?}"));
	assert_eq!(versioned.version(), 1);
	match versioned {
		ManualStateVersioned::V1(view) => assert_eq!(view.amount.get(), 255),
		_ => panic!("expected the manual v1 representation"),
	}

	let current = [MigrationAccount::ManualState as u8, 2, 3, b'2', b'5', b'5'];
	let versioned = ManualState::try_from_bytes_versioned(&current)
		.unwrap_or_else(|error| panic!("view manual current: {error:?}"));
	assert_eq!(versioned.version(), 2);
	match versioned {
		ManualStateVersioned::Current(view) => assert_eq!(view.code(), "255"),
		_ => panic!("expected the manual current representation"),
	}
}

#[test]
fn versioned_view_reads_a_compact_history_with_spare_bytes() {
	let v0 = [
		MigrationAccount::CompactState as u8,
		0,
		3,
		b'A',
		b'd',
		b'a',
		0xee,
	];
	let snapshot = v0;
	let versioned = CompactState::try_from_bytes_versioned(&v0)
		.unwrap_or_else(|error| panic!("view compact v0: {error:?}"));
	assert_eq!(versioned.version(), 0);
	match versioned {
		CompactStateVersioned::V0(view) => assert_eq!(view.name(), "Ada"),
		CompactStateVersioned::Current(_) => panic!("expected the compact v0 representation"),
	}
	assert_eq!(v0, snapshot, "reading a view must not mutate bytes");

	// Current v1 header: name length, then the two-byte tags length, then
	// the name payload.
	let current = [
		MigrationAccount::CompactState as u8,
		1,
		3,
		0,
		0,
		b'A',
		b'd',
		b'a',
	];
	let versioned = CompactState::try_from_bytes_versioned(&current)
		.unwrap_or_else(|error| panic!("view compact current: {error:?}"));
	assert_eq!(versioned.version(), 1);
	match versioned {
		CompactStateVersioned::Current(view) => {
			assert_eq!(view.name(), "Ada");
			assert!(view.tags().is_empty());
		}
		CompactStateVersioned::V0(_) => panic!("expected the compact current representation"),
	}
}

#[test]
fn versioned_view_fails_closed_on_foreign_unknown_future_and_malformed_bytes() {
	// A foreign discriminator is rejected before the version is read.
	let mut foreign = [0_u8; 44];
	foreign[0] = MigrationAccount::ManualState as u8;
	foreign[1] = 0;
	assert_eq!(
		State::try_from_bytes_versioned(&foreign).map(|_| ()),
		Err(ProgramError::InvalidAccountData),
	);

	// Future and unknown versions fail without trial decoding.
	let mut versioned = [0_u8; 44];
	versioned[0] = MigrationAccount::State as u8;
	for rejected in [3, 200] {
		versioned[1] = rejected;
		assert_eq!(
			State::try_from_bytes_versioned(&versioned).map(|_| ()),
			Err(PinaProgramError::InvalidMigrationVersion.into()),
		);
	}

	// A slice too short for the version envelope fails closed.
	assert_eq!(
		State::try_from_bytes_versioned(&[MigrationAccount::State as u8]).map(|_| ()),
		Err(PinaProgramError::DataTooShort.into()),
	);

	// A stale envelope with a trailing byte is not one exact representation.
	let mut trailing = [0_u8; 43];
	trailing[0] = MigrationAccount::State as u8;
	trailing[1] = 0;
	assert_eq!(
		State::try_from_bytes_versioned(&trailing).map(|_| ()),
		Err(ProgramError::InvalidAccountData),
	);

	// A stale envelope with an invalid field value is rejected.
	let mut invalid_enabled = [0_u8; 43];
	invalid_enabled[0] = MigrationAccount::State as u8;
	invalid_enabled[1] = 1;
	invalid_enabled[42] = 2;
	assert_eq!(
		State::try_from_bytes_versioned(&invalid_enabled).map(|_| ()),
		Err(ProgramError::InvalidAccountData),
	);

	// A truncated fixed historical representation is rejected.
	assert_eq!(
		ManualState::try_from_bytes_versioned(&[MigrationAccount::ManualState as u8, 1, 255,])
			.map(|_| ()),
		Err(ProgramError::InvalidAccountData),
	);

	// A forged compact tail length is rejected.
	assert_eq!(
		CompactState::try_from_bytes_versioned(
			&[MigrationAccount::CompactState as u8, 0, 5, b'A',]
		)
		.map(|_| ()),
		Err(ProgramError::InvalidAccountData),
	);

	// A malformed current compact representation fails through the same
	// accessor that serves the `Current` variant.
	assert_eq!(
		ManualState::try_from_bytes_versioned(&[MigrationAccount::ManualState as u8, 2, 5, b'A',])
			.map(|_| ()),
		Err(ProgramError::InvalidAccountData),
	);
}

#[test]
fn generic_read_paths_reject_stale_version_envelopes() {
	// A stale account whose physical size already matches the current
	// layout (the shape produced by every same-size migration: reorders,
	// semantic changes, field-type splits). The bytes carry a stale
	// version envelope but otherwise validate as the current layout.
	let mut stale = [0_u8; State::SIZE];
	stale[0] = MigrationAccount::State as u8;
	stale[1] = 1;
	stale[2..34].copy_from_slice(&[7; 32]);
	stale[34..42].copy_from_slice(&42_u64.to_le_bytes());
	stale[42] = 1;
	stale[43] = 0;

	// The generated inherent reader already refuses the stale envelope.
	assert_eq!(
		State::try_from_bytes(&stale).map(|_| ()),
		Err(PinaProgramError::MigrationRequired.into()),
	);

	// `AccountView::as_account` and `as_account_mut` resolve
	// `T::try_from_bytes` through the `PinaAccount` trait bound, so this
	// generic shim reproduces their method resolution exactly.
	fn read_through_trait<T: PinaAccount>(data: &[u8]) -> Result<(), ProgramError> {
		T::validate_account_data(data)?;
		T::try_from_bytes(data).map(|_| ())
	}

	assert_eq!(
		read_through_trait::<State>(&stale),
		Err(PinaProgramError::MigrationRequired.into()),
	);
}

/// Compile-time and behavior coverage for generated views on non-public accounts.
///
/// The historical struct, its payload fields, and the versioned enum all inherit
/// the account's visibility, so a private or `pub(crate)` account must not widen
/// its API (or emit `private_interfaces` warnings) through the read path.
#[cfg(test)]
mod versioned_visibility {
	mod crate_visible {
		use pina::*;

		#[discriminator]
		pub(crate) enum LocalAccount {
			State = 1,
		}

		#[account(discriminator = LocalAccount::State, migrations)]
		pub(crate) struct State {
			pub(crate) authority: Address,
			pub(crate) value: u64,
			pub(crate) enabled: bool,
			pub(crate) revision: u8,
		}

		#[test]
		fn reads_historical_and_current_bytes() {
			let mut historical = [0_u8; 43];
			historical[0] = LocalAccount::State as u8;
			historical[1] = 1;
			historical[42] = 1;

			let versioned = State::try_from_bytes_versioned(&historical)
				.unwrap_or_else(|error| panic!("view crate-visible v1: {error:?}"));
			assert_eq!(versioned.version(), 1);
			match versioned {
				StateVersioned::V1(view) => assert!(bool::from(view.enabled)),
				_ => panic!("expected the crate-visible v1 representation"),
			}

			let mut current = [0_u8; 44];
			current[..43].copy_from_slice(&historical);
			current[1] = 2;
			let versioned = State::try_from_bytes_versioned(&current)
				.unwrap_or_else(|error| panic!("view crate-visible current: {error:?}"));
			assert_eq!(versioned.version(), 2);
		}
	}

	mod module_private {
		use pina::*;

		#[discriminator]
		enum LocalAccount {
			State = 1,
		}

		#[account(discriminator = LocalAccount::State, migrations)]
		struct State {
			authority: Address,
			value: u64,
			enabled: bool,
			revision: u8,
		}

		#[test]
		fn reads_historical_and_current_bytes() {
			let mut historical = [0_u8; 42];
			historical[0] = LocalAccount::State as u8;
			historical[1] = 0;
			historical[34..42].copy_from_slice(&42_u64.to_le_bytes());

			let versioned = State::try_from_bytes_versioned(&historical)
				.unwrap_or_else(|error| panic!("view private v0: {error:?}"));
			assert_eq!(versioned.version(), 0);
			match versioned {
				StateVersioned::V0(view) => assert_eq!(view.value.get(), 42),
				_ => panic!("expected the private v0 representation"),
			}

			let mut current = [0_u8; 44];
			current[0] = LocalAccount::State as u8;
			current[1] = 2;
			current[42] = 1;
			let versioned = State::try_from_bytes_versioned(&current)
				.unwrap_or_else(|error| panic!("view private current: {error:?}"));
			assert_eq!(versioned.version(), 2);
			match versioned {
				StateVersioned::Current(view) => assert!(bool::from(view.enabled)),
				_ => panic!("expected the private current representation"),
			}
		}
	}

	mod crate_visible_compact {
		use pina::*;

		#[discriminator]
		pub(crate) enum LocalAccount {
			CompactState = 3,
		}

		#[account(discriminator = LocalAccount::CompactState, compact, migrations)]
		pub(crate) struct CompactState {
			pub(crate) name: String<4>,
			pub(crate) tags: Vec<u16, 2>,
		}

		#[test]
		fn reads_compact_historical_and_current_bytes() {
			let historical = [
				LocalAccount::CompactState as u8,
				0,
				3,
				b'A',
				b'd',
				b'a',
				0xee,
			];
			let versioned = CompactState::try_from_bytes_versioned(&historical)
				.unwrap_or_else(|error| panic!("view crate-visible compact v0: {error:?}"));
			assert_eq!(versioned.version(), 0);
			match versioned {
				CompactStateVersioned::V0(view) => assert_eq!(view.name(), "Ada"),
				CompactStateVersioned::Current(_) => {
					panic!("expected the crate-visible compact v0 representation")
				}
			}

			let current = [
				LocalAccount::CompactState as u8,
				1,
				3,
				0,
				0,
				b'A',
				b'd',
				b'a',
			];
			let versioned = CompactState::try_from_bytes_versioned(&current)
				.unwrap_or_else(|error| panic!("view crate-visible compact current: {error:?}"));
			assert_eq!(versioned.version(), 1);
			match versioned {
				CompactStateVersioned::Current(view) => assert!(view.tags().is_empty()),
				CompactStateVersioned::V0(_) => {
					panic!("expected the crate-visible compact current representation")
				}
			}

			// A stale v0 compact account shorter than v1's MIN_SIZE (3 bytes < 5)
			// must return MigrationRequired rather than InvalidAccountData.
			let stale_short_compact = [LocalAccount::CompactState as u8, 0, 0];
			assert!(stale_short_compact.len() < CompactState::MIN_SIZE);
			assert_eq!(
				CompactState::try_from_bytes(&stale_short_compact).err(),
				Some(PinaProgramError::MigrationRequired.into())
			);
			// A stale resized fixed v0 State (42 bytes != v1's 46 bytes) must
			// return MigrationRequired rather than InvalidAccountSize.
			let mut stale_fixed = [0_u8; 42];
			stale_fixed[0] = super::super::MigrationAccount::State as u8;
			stale_fixed[1] = 0;
			assert_eq!(
				super::super::State::try_from_bytes(&stale_fixed).err(),
				Some(PinaProgramError::MigrationRequired.into())
			);
		}
	}
}

#[test]
fn migrate_route_sets_unbounded_entrypoint_account_capacity() {
	assert_eq!(
		MigrationInstruction::ENTRYPOINT_ACCOUNT_CAPACITY,
		pinocchio::MAX_TX_ACCOUNTS,
	);
}

#[test]
fn generated_abi_constants_and_collapsed_automatic_jump_match_manifest() {
	assert_eq!(State::ABI_VERSION, 2);
	assert_eq!(
		State::SCHEMA_SHA256,
		"a4aaf89086b9d10d3874753007dae38c20ac7f50d6fe627420c42bdae963de05"
	);
	assert_eq!(ManualState::ABI_VERSION, 2);
	assert_eq!(
		ManualState::SCHEMA_SHA256,
		"6fa44f9998506683074b28f7232ce4655331f49d1cd85249249fd797d256b1c1"
	);
	assert_eq!(CompactState::ABI_VERSION, 1);
	assert_eq!(
		CompactState::SCHEMA_SHA256,
		"6df091cab98908e26f4536a026f72c888d01cff2dc1610b2b743dcff646e01ca"
	);
	assert_eq!(UpdateInstruction::ABI_VERSION, 1);
	assert_eq!(
		UpdateInstruction::SCHEMA_SHA256,
		"b16746feb2ea35413fcc06f392d263dbbe11febcd227806b70d1885f95c86df6"
	);

	// Bounded planning collapses v0 -> v1 -> v2 into a single automatic jump when
	// max_steps >= 2, and stops at v0 -> v1 when max_steps == 1.
	let authority = Address::new_from_array([5; 32]);
	let mut old = [0_u8; 42];
	old[0] = MigrationAccount::State as u8;
	old[1] = 0;
	old[2..34].copy_from_slice(authority.as_ref());
	old[34..42].copy_from_slice(&99_u64.to_le_bytes());

	let single = State::plan_migration_bounded(&old, 1).expect("single-step bounded plan");
	assert_eq!((single.from_version(), single.to_version()), (0, 1));
	assert_eq!(single.target_size(), 43);

	let collapsed = State::plan_migration_bounded(&old, 2).expect("collapsed two-hop plan");
	assert_eq!((collapsed.from_version(), collapsed.to_version()), (0, 2));
	assert_eq!(collapsed.target_size(), 44);
	assert_eq!(collapsed.working_size(), 44);
	let mut buf = [0xdd; 44];
	buf[..old.len()].copy_from_slice(&old);
	State::apply_migration(collapsed.into_payload(), &mut buf);
	State::validate_migration_destination(2, &buf).expect("validate collapsed v2");
	State::write_current_migration_version(&mut buf).expect("write v2 version");
	let state = State::try_from_bytes(&buf).expect("decode collapsed v2");
	assert_eq!(state.authority, authority);
	assert_eq!(state.value.get(), 99);
	assert!(!bool::from(state.enabled));
	assert_eq!(state.revision, 0);

	assert_eq!(
		State::plan_migration_bounded(&old, 0),
		Err(PinaProgramError::MigrationUnavailable.into())
	);
}
