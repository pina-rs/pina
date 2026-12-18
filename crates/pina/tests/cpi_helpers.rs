#![allow(unsafe_code)]

#[cfg(feature = "account-resize")]
use core::mem::size_of;

use pina::Address;
use pina::AllocateAccount;
use pina::AllocateAccountWithNonCanonicalBump;
use pina::CloseAccount;
use pina::CloseAccountWithRecipient;
use pina::CloseAccountZeroed;
use pina::CpiContext;
use pina::CpiHandle;
use pina::CpiProgramId;
use pina::CreateAccount;
#[cfg(all(feature = "account-resize", feature = "compact"))]
use pina::CreateCompactProgramAccount;
#[cfg(all(feature = "account-resize", feature = "compact"))]
use pina::CreateCompactProgramAccountWithBump;
use pina::CreateProgramAccount;
use pina::CreateProgramAccountWithBump;
use pina::CreateProgramAccountWithUncheckedBump;
use pina::IntoDiscriminator;
use pina::PdaSigner;
use pina::Program;
use pina::ProgramError;
#[cfg(feature = "account-resize")]
use pina::ReallocAccount;
#[cfg(feature = "account-resize")]
use pina::ReallocAccountZeroed;
#[cfg(all(feature = "account-resize", feature = "compact"))]
use pina::ReallocCompactAccount;
use pina::Seed;
use pina::Signer;
use pina::ToCpiAccounts;
#[cfg(all(feature = "account-resize", feature = "compact"))]
use pina::UpdateResizableAccount;
use pina::combine_seeds_with_bump;
use pina::create_program_address;
use pina::try_find_program_address;
use pinocchio::AccountView;
#[cfg(feature = "account-resize")]
use pinocchio::account::MAX_PERMITTED_DATA_INCREASE;
use pinocchio::account::NOT_BORROWED;
use pinocchio::account::RuntimeAccount;
use pinocchio::address::MAX_SEEDS;

#[pina::discriminator(crate = ::pina)]
enum BuilderAccountType {
	BuilderState = 1,
	CompactBuilderState = 2,
	CompactBumpBuilderState = 3,
}

#[pina::account(crate = ::pina, discriminator = BuilderAccountType)]
#[allow(dead_code)]
struct BuilderState {
	value: u8,
}

#[cfg(all(feature = "account-resize", feature = "compact"))]
#[pina::account(crate = ::pina, discriminator = BuilderAccountType::CompactBuilderState, compact)]
struct CompactBuilderState {
	value: u8,
	items: pina::Vec<u64, 4>,
}

/// Seed prefix for [`CompactBumpBuilderState`] PDAs.
#[cfg(all(feature = "account-resize", feature = "compact"))]
const SEED_COMPACT_BUMP_BUILDER: &[u8] = b"compact-bump-builder";

/// A compact builder account that stores its own PDA bump, so the explicit
/// bump creation path can verify the patch keeps the stored bump connected.
#[cfg(all(feature = "account-resize", feature = "compact"))]
#[pina::account(crate = ::pina, discriminator = BuilderAccountType::CompactBumpBuilderState, compact)]
#[pina::pda(crate = ::pina, seeds = [SEED_COMPACT_BUMP_BUILDER], bump = bump)]
#[allow(dead_code)]
struct CompactBumpBuilderState {
	pub value: u8,
	pub bump: u8,
	pub items: pina::Vec<u64, 2>,
}

#[test]
fn combine_seeds_with_bump_basic() {
	let seed_a: &[u8] = b"escrow";
	let seed_b: &[u8] = &[1, 2, 3];
	let bump = [42u8; 1];

	let result = combine_seeds_with_bump(&[seed_a, seed_b], &bump)
		.unwrap_or_else(|e| panic!("failed: {e:?}"));

	assert_eq!(&*result[0], b"escrow");
	assert_eq!(&*result[1], &[1, 2, 3]);
	assert_eq!(&*result[2], &[42]);
	for slot in &result[3..] {
		assert!(slot.is_empty());
	}
}

#[test]
fn combine_seeds_with_bump_single_seed() {
	let seed: &[u8] = b"hello";
	let bump = [0u8; 1];

	let result =
		combine_seeds_with_bump(&[seed], &bump).unwrap_or_else(|e| panic!("failed: {e:?}"));

	assert_eq!(&*result[0], b"hello");
	assert_eq!(&*result[1], &[0]);
	for slot in &result[2..] {
		assert!(slot.is_empty());
	}
}

#[test]
fn combine_seeds_with_bump_empty_seeds() {
	let bump = [255u8; 1];

	let result = combine_seeds_with_bump(&[], &bump).unwrap_or_else(|e| panic!("failed: {e:?}"));

	assert_eq!(&*result[0], &[255]);
	for slot in &result[1..] {
		assert!(slot.is_empty());
	}
}

#[test]
fn combine_seeds_with_bump_at_max_minus_one() {
	let seeds: Vec<&[u8]> = (0..MAX_SEEDS - 1).map(|_| &[1u8][..]).collect();
	let bump = [7u8; 1];

	let result = combine_seeds_with_bump(&seeds, &bump).unwrap_or_else(|e| panic!("failed: {e:?}"));

	for (i, slot) in result.iter().enumerate().take(MAX_SEEDS - 1) {
		assert_eq!(&**slot, &[1u8], "slot {i} should be the original seed");
	}
	assert_eq!(&*result[MAX_SEEDS - 1], &[7]);
}

#[test]
fn combine_seeds_with_bump_too_many_seeds_fails() {
	let seeds: Vec<&[u8]> = (0..MAX_SEEDS).map(|_| &[1u8][..]).collect();
	let bump = [7u8; 1];

	let result = combine_seeds_with_bump(&seeds, &bump);
	assert!(result.is_err());
}

#[test]
fn pda_signer_borrows_owned_seed_array() {
	let seed_a: &[u8] = b"escrow";
	let seed_b: &[u8] = &[9, 8, 7];
	let bump: &[u8] = &[42];
	let signer = PdaSigner::from_slices([seed_a, seed_b, bump]);
	let _borrowed = signer.as_signer();

	assert_eq!(&*signer.as_seeds()[0], b"escrow");
	assert_eq!(&*signer.as_seeds()[1], &[9, 8, 7]);
	assert_eq!(&*signer.as_seeds()[2], &[42]);
}

#[test]
fn pda_signer_from_slice_array_matches_constructor() {
	let seed_a: &[u8] = b"escrow";
	let bump: &[u8] = &[42];
	let signer = PdaSigner::from([seed_a, bump]);

	assert_eq!(&*signer.as_seeds()[0], b"escrow");
	assert_eq!(&*signer.as_seeds()[1], &[42]);
}

#[test]
fn pda_signer_from_seed_array_matches_constructor() {
	let seed_a: &[u8] = b"escrow";
	let bump: &[u8] = &[42];
	let seed_array = [Seed::from(seed_a), Seed::from(bump)];
	let signer = PdaSigner::from(seed_array);

	assert_eq!(&*signer.as_seeds()[0], b"escrow");
	assert_eq!(&*signer.as_seeds()[1], &[42]);
}

#[cfg(feature = "account-resize")]
#[test]
fn max_permitted_data_increase_is_10_kib() {
	assert_eq!(MAX_PERMITTED_DATA_INCREASE, 10_240);
}

#[test]
fn create_account_builder_reaches_rent_lookup() {
	let owner = Address::new_from_array([9u8; 32]);
	let mut stored_from = TestAccount::<0>::new(Address::new_from_array([1u8; 32]), true, true);
	let mut stored_to = TestAccount::<0>::new(Address::new_from_array([2u8; 32]), true, true);
	let from = stored_from.view();
	let to = stored_to.view();

	let result = CreateAccount {
		from: &from,
		to: &to,
		space: 8,
		owner: &owner,
	}
	.invoke();

	assert_eq!(result, Err(ProgramError::UnsupportedSysvar));
}

#[test]
fn program_account_builders_validate_the_target_before_rent_lookup() {
	let owner = Address::new_from_array([5u8; 32]);
	let seeds: &[&[u8]] = &[b"builder"];
	let (address, bump) =
		try_find_program_address(seeds, &owner).unwrap_or_else(|| panic!("expected builder PDA"));
	let mut stored_target = TestAccount::<0>::new(address, false, true);
	stored_target.header.lamports = 0;
	let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([6u8; 32]), true, true);
	let mut target = stored_target.view();
	let payer = stored_payer.view();

	let canonical_result = CreateProgramAccount {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
	}
	.invoke::<BuilderState>();
	assert_eq!(canonical_result, Err(ProgramError::UnsupportedSysvar));

	let explicit_result = CreateProgramAccountWithBump {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
		bump,
	}
	.invoke::<BuilderState>();
	assert_eq!(explicit_result, Err(ProgramError::UnsupportedSysvar));
}

#[test]
fn program_account_public_creation_paths_reach_checked_allocation() {
	let owner = Address::new_from_array([5u8; 32]);
	let seeds: &[&[u8]] = &[b"builder-public-paths"];
	let (address, bump) =
		try_find_program_address(seeds, &owner).unwrap_or_else(|| panic!("expected builder PDA"));
	let mut stored_target = TestAccount::<0>::new(address, false, true);
	stored_target.header.lamports = 0;
	let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([6u8; 32]), true, true);
	let mut target = stored_target.view();
	let payer = stored_payer.view();

	let signed = CreateProgramAccount {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
	}
	.invoke_signed::<BuilderState>(&[]);
	assert_eq!(signed, Err(ProgramError::UnsupportedSysvar));

	let with_bump = CreateProgramAccount {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
	}
	.invoke_with_bump::<BuilderState>(|state, derived_bump| {
		state.value = derived_bump;
		Ok(())
	});
	assert_eq!(with_bump, Err(ProgramError::UnsupportedSysvar));

	let signed_with_bump = CreateProgramAccount {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
	}
	.invoke_signed_with_bump::<BuilderState>(&[], |state, derived_bump| {
		state.value = derived_bump;
		Ok(())
	});
	assert_eq!(signed_with_bump, Err(ProgramError::UnsupportedSysvar));

	let explicit_signed = CreateProgramAccountWithBump {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
		bump,
	}
	.invoke_signed::<BuilderState>(&[]);
	assert_eq!(explicit_signed, Err(ProgramError::UnsupportedSysvar));

	let unchecked_signed_with = CreateProgramAccountWithUncheckedBump {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
		bump,
	}
	.invoke_signed_with::<BuilderState>(&[], |_| Ok(()));
	assert_eq!(unchecked_signed_with, Err(ProgramError::UnsupportedSysvar));
}

#[test]
fn fresh_creation_paths_reach_rent_lookup_on_a_zero_lamport_target() {
	let owner = Address::new_from_array([5u8; 32]);
	let seeds: &[&[u8]] = &[b"builder-fresh"];
	let (address, bump) =
		try_find_program_address(seeds, &owner).unwrap_or_else(|| panic!("expected builder PDA"));
	let mut stored_target = TestAccount::<0>::new(address, false, true);
	stored_target.header.lamports = 0;
	let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([6u8; 32]), true, true);
	let mut target = stored_target.view();
	let payer = stored_payer.view();

	let canonical = CreateProgramAccount {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
	}
	.invoke_fresh_with::<BuilderState>(|_| Ok(()));
	assert_eq!(canonical, Err(ProgramError::UnsupportedSysvar));

	let canonical_with_bump = CreateProgramAccount {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
	}
	.invoke_fresh_with_bump::<BuilderState>(|_, _| Ok(()));
	assert_eq!(canonical_with_bump, Err(ProgramError::UnsupportedSysvar));

	let explicit = CreateProgramAccountWithBump {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
		bump,
	}
	.invoke_fresh_with::<BuilderState>(|_| Ok(()));
	assert_eq!(explicit, Err(ProgramError::UnsupportedSysvar));

	let unchecked = CreateProgramAccountWithUncheckedBump {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
		bump,
	}
	.invoke_fresh_with::<BuilderState>(|_| Ok(()));
	assert_eq!(unchecked, Err(ProgramError::UnsupportedSysvar));
}

#[test]
fn fresh_creation_paths_reject_a_prefunded_target_before_rent_lookup() {
	let owner = Address::new_from_array([5u8; 32]);
	let seeds: &[&[u8]] = &[b"builder-fresh-funded"];
	let (address, bump) =
		try_find_program_address(seeds, &owner).unwrap_or_else(|| panic!("expected builder PDA"));
	let mut stored_target = TestAccount::<0>::new(address, false, true);
	stored_target.header.lamports = 1;
	let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([6u8; 32]), true, true);
	let mut target = stored_target.view();
	let payer = stored_payer.view();

	let canonical = CreateProgramAccount {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
	}
	.invoke_fresh_with::<BuilderState>(|_| Ok(()));
	assert_eq!(canonical, Err(ProgramError::AccountAlreadyInitialized));

	let explicit = CreateProgramAccountWithBump {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
		bump,
	}
	.invoke_fresh_with::<BuilderState>(|_| Ok(()));
	assert_eq!(explicit, Err(ProgramError::AccountAlreadyInitialized));

	let unchecked = CreateProgramAccountWithUncheckedBump {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
		bump,
	}
	.invoke_fresh_with::<BuilderState>(|_| Ok(()));
	assert_eq!(unchecked, Err(ProgramError::AccountAlreadyInitialized));
}

#[test]
fn fresh_signed_paths_reach_rent_lookup_with_extra_signers() {
	let owner = Address::new_from_array([5u8; 32]);
	let seeds: &[&[u8]] = &[b"builder-fresh-signed"];
	let (address, bump) =
		try_find_program_address(seeds, &owner).unwrap_or_else(|| panic!("expected builder PDA"));
	let mut stored_target = TestAccount::<0>::new(address, false, true);
	stored_target.header.lamports = 0;
	let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([6u8; 32]), true, true);
	let mut target = stored_target.view();
	let payer = stored_payer.view();
	let empty_seeds: [Seed; 0] = [];
	let signer = Signer::from(&empty_seeds);
	let signers = core::slice::from_ref(&signer);

	let canonical = CreateProgramAccount {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
	}
	.invoke_signed_fresh_with::<BuilderState>(signers, |_| Ok(()));
	assert_eq!(canonical, Err(ProgramError::UnsupportedSysvar));

	let canonical_with_bump = CreateProgramAccount {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
	}
	.invoke_signed_fresh_with_bump::<BuilderState>(signers, |_, _| Ok(()));
	assert_eq!(canonical_with_bump, Err(ProgramError::UnsupportedSysvar));

	let explicit = CreateProgramAccountWithBump {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
		bump,
	}
	.invoke_signed_fresh_with::<BuilderState>(signers, |_| Ok(()));
	assert_eq!(explicit, Err(ProgramError::UnsupportedSysvar));

	let unchecked = CreateProgramAccountWithUncheckedBump {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
		bump,
	}
	.invoke_signed_fresh_with::<BuilderState>(signers, |_| Ok(()));
	assert_eq!(unchecked, Err(ProgramError::UnsupportedSysvar));
}

#[test]
fn explicit_bump_creation_rejects_a_valid_noncanonical_pda() {
	let owner = Address::new_from_array([5u8; 32]);
	let seeds: &[&[u8]] = &[b"builder"];
	let (_, canonical_bump) =
		try_find_program_address(seeds, &owner).unwrap_or_else(|| panic!("expected builder PDA"));
	let (address, bump) = (0..=u8::MAX)
		.find_map(|bump| {
			if bump == canonical_bump {
				return None;
			}

			let bump_seed = [bump];
			create_program_address(&[b"builder", &bump_seed], &owner)
				.ok()
				.map(|address| (address, bump))
		})
		.unwrap_or_else(|| panic!("expected a valid noncanonical PDA"));
	let mut stored_target = TestAccount::<0>::new(address, false, true);
	stored_target.header.lamports = 0;
	let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([6u8; 32]), true, true);
	let mut target = stored_target.view();
	let payer = stored_payer.view();

	let result = CreateProgramAccountWithBump {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
		bump,
	}
	.invoke::<BuilderState>();

	assert_eq!(result, Err(ProgramError::InvalidSeeds));
}

#[test]
fn close_account_builders_transfer_lamports_and_optionally_clear_data() {
	let program_id = Address::new_from_array([9u8; 32]);
	let mut stored_plain = TestAccount::<8>::new(Address::new_from_array([1u8; 32]), false, true);
	let mut stored_zeroed = TestAccount::<8>::new(Address::new_from_array([2u8; 32]), false, true);
	let mut stored_recipient =
		TestAccount::<0>::new(Address::new_from_array([3u8; 32]), false, true);
	stored_plain.header.lamports = 10;
	stored_zeroed.header.lamports = 20;
	stored_recipient.header.lamports = 5;
	stored_plain.data.fill(7);
	stored_zeroed.data.fill(9);
	let mut plain = stored_plain.view();
	let mut zeroed = stored_zeroed.view();
	let mut recipient = stored_recipient.view();

	CloseAccount {
		account: &mut plain,
		recipient: &mut recipient,
		program_id: &program_id,
	}
	.invoke()
	.unwrap_or_else(|error| panic!("close plain account: {error:?}"));
	CloseAccountZeroed {
		account: &mut zeroed,
		recipient: &mut recipient,
		program_id: &program_id,
	}
	.invoke()
	.unwrap_or_else(|error| panic!("close zeroed account: {error:?}"));

	let mut stored_unzeroed =
		TestAccount::<8>::new(Address::new_from_array([4u8; 32]), false, true);
	stored_unzeroed.header.owner = program_id;
	stored_unzeroed.header.lamports = 3;
	stored_unzeroed.data.fill(5);
	let mut unzeroed = stored_unzeroed.view();
	unzeroed
		.close_without_zeroing(&program_id, &mut recipient)
		.unwrap_or_else(|error| panic!("close without zeroing: {error:?}"));

	assert_eq!(plain.lamports(), 0);
	assert_eq!(zeroed.lamports(), 0);
	assert_eq!(unzeroed.lamports(), 0);
	assert_eq!(recipient.lamports(), 38);
	assert_eq!(stored_plain.data, [0; 8]);
	assert_eq!(stored_zeroed.data, [0; 8]);
	assert_eq!(stored_unzeroed.data, [5; 8]);
}

#[test]
fn close_account_builders_reject_accounts_owned_by_another_program() {
	let program_id = Address::new_from_array([8u8; 32]);
	let mut stored_plain = TestAccount::<8>::new(Address::new_from_array([1u8; 32]), false, true);
	let mut stored_zeroed = TestAccount::<8>::new(Address::new_from_array([2u8; 32]), false, true);
	let mut stored_recipient =
		TestAccount::<0>::new(Address::new_from_array([3u8; 32]), false, true);
	stored_plain.header.lamports = 10;
	stored_zeroed.header.lamports = 20;
	stored_recipient.header.lamports = 5;
	stored_plain.data.fill(7);
	stored_zeroed.data.fill(9);
	let mut plain = stored_plain.view();
	let mut zeroed = stored_zeroed.view();
	let mut recipient = stored_recipient.view();

	let plain_result = CloseAccount {
		account: &mut plain,
		recipient: &mut recipient,
		program_id: &program_id,
	}
	.invoke();
	let zeroed_result = CloseAccountZeroed {
		account: &mut zeroed,
		recipient: &mut recipient,
		program_id: &program_id,
	}
	.invoke();

	assert_eq!(plain_result, Err(ProgramError::InvalidAccountOwner));
	assert_eq!(zeroed_result, Err(ProgramError::InvalidAccountOwner));
	assert_eq!(plain.lamports(), 10);
	assert_eq!(zeroed.lamports(), 20);
	assert_eq!(recipient.lamports(), 5);
	assert_eq!(stored_plain.data, [7; 8]);
	assert_eq!(stored_zeroed.data, [9; 8]);
}

#[cfg(feature = "account-resize")]
#[test]
fn realloc_builders_are_exported() {
	assert!(size_of::<ReallocAccount<'static, 'static, 'static>>() > 0);
	assert!(size_of::<ReallocAccountZeroed<'static, 'static, 'static>>() > 0);
}

#[cfg(all(feature = "account-resize", feature = "compact"))]
#[test]
fn compact_resize_builders_are_exported() {
	assert!(size_of::<ReallocCompactAccount<'static, 'static, 'static>>() > 0);
	assert!(size_of::<CreateCompactProgramAccount<'static, 'static, 'static, 'static>>() > 0);
	assert!(
		size_of::<
			CreateCompactProgramAccountWithBump<
				'static,
				'static,
				'static,
				'static,
				CompactBuilderStatePatch<'static>,
			>,
		>() > 0
	);
	assert!(
		size_of::<
			UpdateResizableAccount<'static, 'static, 'static, CompactBuilderStatePatch<'static>>,
		>() > 0
	);
}

#[cfg(all(feature = "account-resize", feature = "compact"))]
#[test]
fn compact_creation_rejects_invalid_sizes_before_cpi() {
	let owner = Address::new_from_array([5u8; 32]);
	let seeds: &[&[u8]] = &[b"compact"];
	let (address, bump) =
		try_find_program_address(seeds, &owner).unwrap_or_else(|| panic!("expected compact PDA"));
	let mut stored_target = TestAccount::<0>::new(address, false, true);
	stored_target.header.lamports = 0;
	let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([6u8; 32]), true, true);
	let mut target = stored_target.view();
	let payer = stored_payer.view();
	let split_element = CompactBuilderState::HEADER_SIZE + 1;

	let canonical = CreateCompactProgramAccount {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
		space: split_element,
	}
	.invoke::<CompactBuilderState>(CompactBuilderStatePatch::new());
	assert_eq!(canonical, Err(ProgramError::InvalidAccountData));

	let explicit = CreateCompactProgramAccountWithBump {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
		bump,
		patch: CompactBumpBuilderStatePatch::new(),
		space: CompactBumpBuilderState::MAX_SIZE + 8,
	}
	.invoke::<CompactBumpBuilderState>();
	assert_eq!(explicit, Err(ProgramError::InvalidAccountData));
}

#[cfg(all(feature = "account-resize", feature = "compact"))]
#[test]
fn canonical_compact_creation_rejects_seed_lists_that_cannot_form_a_pda() {
	let owner = Address::new_from_array([5u8; 32]);
	let seed = [1u8];
	let seeds = [&seed[..]; MAX_SEEDS];
	let mut stored_target = TestAccount::<0>::new(Address::new_from_array([7u8; 32]), false, true);
	let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([6u8; 32]), true, true);
	let mut target = stored_target.view();
	let payer = stored_payer.view();

	let result = CreateCompactProgramAccount {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds: &seeds,
		space: CompactBuilderState::HEADER_SIZE,
	}
	.invoke::<CompactBuilderState>(CompactBuilderStatePatch::new());

	assert_eq!(result, Err(ProgramError::InvalidSeeds));
}

#[cfg(all(feature = "account-resize", feature = "compact"))]
#[test]
fn compact_creation_accepts_a_valid_header_before_rent_lookup() {
	let owner = Address::new_from_array([5u8; 32]);
	let seeds: &[&[u8]] = &[b"compact"];
	let (address, _) =
		try_find_program_address(seeds, &owner).unwrap_or_else(|| panic!("expected compact PDA"));
	let mut stored_target = TestAccount::<0>::new(address, false, true);
	stored_target.header.lamports = 0;
	let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([6u8; 32]), true, true);
	let mut target = stored_target.view();
	let payer = stored_payer.view();

	let result = CreateCompactProgramAccount {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
		space: CompactBuilderState::HEADER_SIZE,
	}
	.invoke::<CompactBuilderState>(CompactBuilderStatePatch::new());

	assert_eq!(result, Err(ProgramError::UnsupportedSysvar));
}

#[cfg(all(feature = "account-resize", feature = "compact"))]
#[test]
fn compact_public_bump_creation_paths_reach_checked_allocation() {
	let owner = Address::new_from_array([5u8; 32]);
	let seeds: &[&[u8]] = &[b"compact-public-paths"];
	let (address, bump) =
		try_find_program_address(seeds, &owner).unwrap_or_else(|| panic!("expected compact PDA"));
	let mut stored_target = TestAccount::<0>::new(address, false, true);
	stored_target.header.lamports = 0;
	let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([6u8; 32]), true, true);
	let mut target = stored_target.view();
	let payer = stored_payer.view();

	let with_bump = CreateCompactProgramAccount {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
		space: CompactBuilderState::HEADER_SIZE,
	}
	.invoke_with_bump::<CompactBuilderState, _>(|derived_bump| {
		assert_eq!(derived_bump, bump);
		CompactBuilderStatePatch::new().value(derived_bump)
	});
	assert_eq!(with_bump, Err(ProgramError::UnsupportedSysvar));

	let signed_with_bump = CreateCompactProgramAccount {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
		space: CompactBuilderState::HEADER_SIZE,
	}
	.invoke_signed_with_bump::<CompactBuilderState, _>(&[], |derived_bump| {
		assert_eq!(derived_bump, bump);
		CompactBuilderStatePatch::new().value(derived_bump)
	});
	assert_eq!(signed_with_bump, Err(ProgramError::UnsupportedSysvar));

	let explicit = CreateCompactProgramAccountWithBump {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
		bump,
		patch: CompactBumpBuilderStatePatch::new().value(bump).bump(bump),
		space: CompactBumpBuilderState::HEADER_SIZE,
	}
	.invoke::<CompactBumpBuilderState>();
	assert_eq!(explicit, Err(ProgramError::UnsupportedSysvar));
}

#[cfg(all(feature = "account-resize", feature = "compact"))]
#[test]
fn explicit_bump_compact_creation_rejects_a_valid_noncanonical_pda() {
	let owner = Address::new_from_array([5u8; 32]);
	let seeds: &[&[u8]] = &[b"compact"];
	let (_, canonical_bump) =
		try_find_program_address(seeds, &owner).unwrap_or_else(|| panic!("expected compact PDA"));
	let (address, bump) = (0..=u8::MAX)
		.find_map(|bump| {
			if bump == canonical_bump {
				return None;
			}

			let bump_seed = [bump];
			create_program_address(&[b"compact", &bump_seed], &owner)
				.ok()
				.map(|address| (address, bump))
		})
		.unwrap_or_else(|| panic!("expected a valid noncanonical compact PDA"));
	let mut stored_target = TestAccount::<0>::new(address, false, true);
	stored_target.header.lamports = 0;
	let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([6u8; 32]), true, true);
	let mut target = stored_target.view();
	let payer = stored_payer.view();

	let result = CreateCompactProgramAccountWithBump {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds,
		bump,
		patch: CompactBumpBuilderStatePatch::new(),
		space: CompactBumpBuilderState::HEADER_SIZE,
	}
	.invoke::<CompactBumpBuilderState>();

	assert_eq!(result, Err(ProgramError::InvalidSeeds));
}

#[cfg(all(feature = "account-resize", feature = "compact"))]
#[test]
fn resizable_update_applies_an_owned_patch_without_reallocation() {
	let owner = Address::new_from_array([9u8; 32]);
	let mut stored_account = TestAccount::<{ CompactBuilderState::HEADER_SIZE }>::new(
		Address::new_from_array([1u8; 32]),
		false,
		true,
	);
	let mut stored_rent = TestAccount::<8>::new(Address::new_from_array([2u8; 32]), true, true);
	let mut account = stored_account.view();
	let mut rent_account = stored_rent.view();
	{
		let mut data = account
			.try_borrow_mut()
			.unwrap_or_else(|error| panic!("borrow compact data: {error:?}"));
		CompactBuilderState::initialize(&mut data, &CompactBuilderStatePatch::new())
			.unwrap_or_else(|error| panic!("initialize compact state: {error:?}"));
	}

	let encoded_len = UpdateResizableAccount {
		account: &mut account,
		rent_account: &mut rent_account,
		program_id: &owner,
		patch: CompactBuilderStatePatch::new().value(7),
	}
	.invoke::<CompactBuilderState>()
	.unwrap_or_else(|error| panic!("update compact account: {error:?}"));

	assert_eq!(encoded_len, CompactBuilderState::HEADER_SIZE);
	let data = account
		.try_borrow()
		.unwrap_or_else(|error| panic!("borrow updated compact data: {error:?}"));
	let state = CompactBuilderState::try_from_bytes(&data)
		.unwrap_or_else(|error| panic!("read updated compact data: {error:?}"));
	assert!(state.items().is_empty());
	assert_eq!(data[1], 7);
}

#[cfg(all(feature = "account-resize", feature = "compact"))]
#[test]
fn resizable_update_rejects_readonly_accounts_without_changing_bytes() {
	let owner = Address::new_from_array([9u8; 32]);
	let mut stored_account = TestAccount::<{ CompactBuilderState::HEADER_SIZE }>::new(
		Address::new_from_array([1u8; 32]),
		false,
		false,
	);
	CompactBuilderState::initialize(&mut stored_account.data, &CompactBuilderStatePatch::new())
		.unwrap_or_else(|error| panic!("initialize compact state: {error:?}"));
	let before = stored_account.data;
	let mut stored_rent = TestAccount::<8>::new(Address::new_from_array([2u8; 32]), true, true);
	let mut account = stored_account.view();
	let mut rent_account = stored_rent.view();

	let result = UpdateResizableAccount {
		account: &mut account,
		rent_account: &mut rent_account,
		program_id: &owner,
		patch: CompactBuilderStatePatch::new().value(7),
	}
	.invoke::<CompactBuilderState>();

	assert_eq!(result, Err(ProgramError::InvalidAccountData));
	let data = account
		.try_borrow()
		.unwrap_or_else(|error| panic!("borrow unchanged compact data: {error:?}"));
	assert_eq!(&*data, &before);
}

#[cfg(all(feature = "account-resize", feature = "compact"))]
#[test]
fn compact_creation_rejects_readonly_target_or_payer_before_cpi() {
	let owner = Address::new_from_array([5u8; 32]);
	let seeds: &[&[u8]] = &[b"compact"];
	let (address, _) =
		try_find_program_address(seeds, &owner).unwrap_or_else(|| panic!("expected compact PDA"));

	for (target_writable, payer_writable) in [(false, true), (true, false)] {
		let mut stored_target = TestAccount::<0>::new(address, false, target_writable);
		stored_target.header.lamports = 0;
		let mut stored_payer =
			TestAccount::<0>::new(Address::new_from_array([6u8; 32]), true, payer_writable);
		let mut target = stored_target.view();
		let payer = stored_payer.view();

		let result = CreateCompactProgramAccount {
			account: &mut target,
			payer: &payer,
			owner: &owner,
			seeds,
			space: CompactBuilderState::HEADER_SIZE,
		}
		.invoke::<CompactBuilderState>(CompactBuilderStatePatch::new());

		assert_eq!(result, Err(ProgramError::InvalidAccountData));
	}
}

#[cfg(all(feature = "account-resize", feature = "compact"))]
#[test]
fn compact_realloc_validates_current_data_and_target_size() {
	let owner = Address::new_from_array([9u8; 32]);
	let mut stored_account = TestAccount::<{ CompactBuilderState::HEADER_SIZE }>::new(
		Address::new_from_array([1u8; 32]),
		false,
		true,
	);
	let mut stored_rent_account =
		TestAccount::<8>::new(Address::new_from_array([2u8; 32]), true, true);
	let mut account = stored_account.view();
	let mut rent_account = stored_rent_account.view();
	{
		let mut data = account
			.try_borrow_mut()
			.unwrap_or_else(|error| panic!("borrow compact data: {error:?}"));
		CompactBuilderState::initialize(&mut data, &CompactBuilderStatePatch::new())
			.unwrap_or_else(|error| panic!("initialize compact state: {error:?}"));
	}

	let unchanged = ReallocCompactAccount {
		account: &mut account,
		rent_account: &mut rent_account,
		target_size: CompactBuilderState::HEADER_SIZE,
		program_id: &owner,
	}
	.invoke::<CompactBuilderState>();
	assert_eq!(unchanged, Ok(()));

	let invalid_target = ReallocCompactAccount {
		account: &mut account,
		rent_account: &mut rent_account,
		target_size: CompactBuilderState::HEADER_SIZE + 1,
		program_id: &owner,
	}
	.invoke::<CompactBuilderState>();
	assert_eq!(invalid_target, Err(ProgramError::InvalidAccountData));

	{
		let mut data = account
			.try_borrow_mut()
			.unwrap_or_else(|error| panic!("borrow compact data: {error:?}"));
		data[0] = 99;
	}
	let invalid_data = ReallocCompactAccount {
		account: &mut account,
		rent_account: &mut rent_account,
		target_size: CompactBuilderState::HEADER_SIZE,
		program_id: &owner,
	}
	.invoke::<CompactBuilderState>();
	assert_eq!(invalid_data, Err(ProgramError::InvalidAccountData));
}

#[cfg(all(feature = "account-resize", feature = "compact"))]
#[test]
fn compact_realloc_rejects_shrinking_below_the_active_tail() {
	const ACTIVE_SIZE: usize = CompactBuilderState::HEADER_SIZE + size_of::<pina::PodU64>();

	let owner = Address::new_from_array([9u8; 32]);
	let mut stored_account =
		TestAccount::<ACTIVE_SIZE>::new(Address::new_from_array([1u8; 32]), false, true);
	let mut stored_rent_account =
		TestAccount::<8>::new(Address::new_from_array([2u8; 32]), true, true);
	let mut account = stored_account.view();
	let mut rent_account = stored_rent_account.view();
	{
		let mut data = account
			.try_borrow_mut()
			.unwrap_or_else(|error| panic!("borrow compact data: {error:?}"));
		let items = [pina::PodU64::from(7)];
		assert_eq!(
			CompactBuilderState::initialize(
				&mut data,
				&CompactBuilderStatePatch::new().replace_items(&items),
			)
			.unwrap_or_else(|error| panic!("initialize compact state: {error:?}")),
			ACTIVE_SIZE
		);
	}

	let result = ReallocCompactAccount {
		account: &mut account,
		rent_account: &mut rent_account,
		target_size: CompactBuilderState::HEADER_SIZE,
		program_id: &owner,
	}
	.invoke::<CompactBuilderState>();

	assert_eq!(result, Err(ProgramError::InvalidAccountData));
	assert_eq!(account.data_len(), ACTIVE_SIZE);
}

#[cfg(feature = "account-resize")]
#[test]
fn realloc_zeroed_builder_accepts_an_unchanged_size() {
	let owner = Address::new_from_array([9u8; 32]);
	let mut stored_account = TestAccount::<8>::new(Address::new_from_array([1u8; 32]), false, true);
	let mut stored_rent_account =
		TestAccount::<8>::new(Address::new_from_array([2u8; 32]), true, true);
	let mut account = stored_account.view();
	let mut rent_account = stored_rent_account.view();

	let result = ReallocAccountZeroed {
		account: &mut account,
		rent_account: &mut rent_account,
		target_size: 8,
		program_id: &owner,
	}
	.invoke();

	assert_eq!(result, Ok(()));
}

#[cfg(feature = "account-resize")]
#[test]
fn realloc_rejects_an_active_borrow_before_moving_rent() {
	let owner = Address::new_from_array([9u8; 32]);
	let mut stored_account = TestAccount::<8>::new(Address::new_from_array([1u8; 32]), false, true);
	let mut stored_rent_account =
		TestAccount::<8>::new(Address::new_from_array([2u8; 32]), true, true);
	let mut account = stored_account.view();
	let duplicate = account;
	let mut rent_account = stored_rent_account.view();
	let account_lamports = account.lamports();
	let rent_account_lamports = rent_account.lamports();
	let data = duplicate
		.try_borrow()
		.unwrap_or_else(|error| panic!("borrow account data: {error:?}"));

	let result = ReallocAccount {
		account: &mut account,
		rent_account: &mut rent_account,
		target_size: 16,
		program_id: &owner,
	}
	.invoke();

	assert_eq!(result, Err(ProgramError::AccountBorrowFailed));
	assert_eq!(account.lamports(), account_lamports);
	assert_eq!(rent_account.lamports(), rent_account_lamports);
	assert_eq!(account.data_len(), 8);
	drop(data);
}

#[cfg(feature = "account-resize")]
#[test]
fn realloc_rejects_oversized_single_growth_before_moving_rent() {
	let owner = Address::new_from_array([9u8; 32]);
	let mut stored_account = TestAccount::<8>::new(Address::new_from_array([1u8; 32]), false, true);
	let mut stored_rent_account =
		TestAccount::<8>::new(Address::new_from_array([2u8; 32]), true, true);
	let mut account = stored_account.view();
	let mut rent_account = stored_rent_account.view();
	let account_lamports = account.lamports();
	let rent_account_lamports = rent_account.lamports();
	let target_size = account.data_len() + MAX_PERMITTED_DATA_INCREASE + 1;

	let result = ReallocAccount {
		account: &mut account,
		rent_account: &mut rent_account,
		target_size,
		program_id: &owner,
	}
	.invoke();

	assert_eq!(result, Err(ProgramError::InvalidRealloc));
	assert_eq!(account.lamports(), account_lamports);
	assert_eq!(rent_account.lamports(), rent_account_lamports);
	assert_eq!(account.data_len(), 8);
}

#[cfg(feature = "account-resize")]
#[test]
fn realloc_allows_the_maximum_single_growth_through_preflight() {
	let owner = Address::new_from_array([9u8; 32]);
	let mut stored_account = TestAccount::<8>::new(Address::new_from_array([1u8; 32]), false, true);
	let mut stored_rent_account =
		TestAccount::<8>::new(Address::new_from_array([2u8; 32]), true, true);
	let mut account = stored_account.view();
	let mut rent_account = stored_rent_account.view();
	let account_lamports = account.lamports();
	let rent_account_lamports = rent_account.lamports();
	let target_size = account.data_len() + MAX_PERMITTED_DATA_INCREASE;

	let result = ReallocAccount {
		account: &mut account,
		rent_account: &mut rent_account,
		target_size,
		program_id: &owner,
	}
	.invoke();

	// Host tests cannot load the on-chain Rent sysvar. Reaching that error proves
	// the exact runtime growth limit passed the preflight `>` check.
	assert_eq!(result, Err(ProgramError::UnsupportedSysvar));
	assert_eq!(account.lamports(), account_lamports);
	assert_eq!(rent_account.lamports(), rent_account_lamports);
	assert_eq!(account.data_len(), 8);
}

#[repr(C)]
struct TestAccount<const N: usize> {
	header: RuntimeAccount,
	data: [u8; N],
}

impl<const N: usize> TestAccount<N> {
	fn new(address: Address, is_signer: bool, is_writable: bool) -> Self {
		Self::new_with_executable(address, is_signer, is_writable, false)
	}

	fn new_with_executable(
		address: Address,
		is_signer: bool,
		is_writable: bool,
		executable: bool,
	) -> Self {
		Self {
			header: RuntimeAccount {
				borrow_state: NOT_BORROWED,
				is_signer: u8::from(is_signer),
				is_writable: u8::from(is_writable),
				executable: u8::from(executable),
				padding: [0; 4],
				address,
				owner: Address::new_from_array([9u8; 32]),
				lamports: 1,
				data_len: N as u64,
			},
			data: [0u8; N],
		}
	}

	fn view(&mut self) -> AccountView {
		unsafe { AccountView::new_unchecked(core::ptr::addr_of_mut!(self.header)) }
	}
}

struct ExampleProgram;

impl CpiProgramId for ExampleProgram {
	const ID: Address = Address::new_from_array([6u8; 32]);
}

#[derive(Clone, Copy)]
struct ExampleAccounts<'a> {
	first: CpiHandle<'a>,
	second: CpiHandle<'a>,
}

impl<'a> ToCpiAccounts<'a, 2> for ExampleAccounts<'a> {
	fn to_cpi_handles(&self) -> [CpiHandle<'a>; 2] {
		[self.first, self.second]
	}
}

#[test]
fn cpi_handle_preserves_writable_and_signer_flags() {
	let mut writable = TestAccount::<8>::new(Address::new_from_array([1u8; 32]), true, true);
	let mut readonly = TestAccount::<8>::new(Address::new_from_array([2u8; 32]), false, false);
	let writable_view = writable.view();
	let readonly_view = readonly.view();

	let writable_handle = CpiHandle::writable_signer(&writable_view)
		.unwrap_or_else(|e| panic!("writable signer handle: {e:?}"));
	let readonly_handle = CpiHandle::readonly(&readonly_view);

	assert!(writable_handle.is_writable());
	assert!(writable_handle.is_signer());
	assert!(!readonly_handle.is_writable());
	assert!(!readonly_handle.is_signer());
	assert_eq!(writable_handle.address(), writable_view.address());
	assert_eq!(readonly_handle.address(), readonly_view.address());
}

#[test]
fn non_signer_cpi_handle_does_not_forward_transaction_signature() {
	let mut signed = TestAccount::<8>::new(Address::new_from_array([8u8; 32]), true, false);
	let signed_view = signed.view();
	let handle = CpiHandle::readonly(&signed_view);

	assert!(!handle.is_signer());
}

#[test]
fn signer_cpi_handles_encode_target_instruction_requirements() {
	let mut account = TestAccount::<8>::new(Address::new_from_array([8u8; 32]), false, true);
	let view = account.view();
	let readonly = CpiHandle::readonly_signer(&view);
	let writable = CpiHandle::writable_signer(&view)
		.unwrap_or_else(|e| panic!("writable signer handle: {e:?}"));

	assert!(readonly.is_signer());
	assert!(!readonly.is_writable());
	assert!(writable.is_signer());
	assert!(writable.is_writable());
}

#[test]
fn cpi_handle_rejects_readonly_writable_requests() {
	let mut readonly = TestAccount::<8>::new(Address::new_from_array([3u8; 32]), false, false);
	let readonly_view = readonly.view();

	let result = CpiHandle::writable(&readonly_view);
	assert!(matches!(result, Err(ProgramError::InvalidAccountData)));
	let signer_result = CpiHandle::writable_signer(&readonly_view);
	assert!(matches!(
		signer_result,
		Err(ProgramError::InvalidAccountData)
	));
}

fn assert_noncanonical_allocation_rejected(lamports: u64) {
	let owner = Address::new_from_array([5u8; 32]);
	let seeds: &[&[u8]] = &[b"state"];
	let (expected, bump) =
		try_find_program_address(seeds, &owner).unwrap_or_else(|| panic!("expected state PDA"));
	let wrong_address = if expected == Address::new_from_array([7u8; 32]) {
		Address::new_from_array([8u8; 32])
	} else {
		Address::new_from_array([7u8; 32])
	};
	let mut target = TestAccount::<0>::new(wrong_address, true, true);
	target.header.lamports = lamports;
	let mut payer = TestAccount::<0>::new(Address::new_from_array([6u8; 32]), true, true);
	let target_view = target.view();
	let payer_view = payer.view();

	let result = AllocateAccountWithNonCanonicalBump {
		account: &target_view,
		payer: &payer_view,
		space: 8,
		owner: &owner,
		seeds,
		bump,
	}
	.invoke();
	assert!(matches!(result, Err(ProgramError::InvalidSeeds)));
}

#[test]
fn allocation_rejects_noncanonical_zero_balance_target_before_cpi() {
	assert_noncanonical_allocation_rejected(0);
}

#[test]
fn allocation_rejects_noncanonical_prefunded_target_before_cpi() {
	assert_noncanonical_allocation_rejected(1_000_000);
}

#[test]
fn allocation_accepts_canonical_target_before_rent_lookup() {
	let owner = Address::new_from_array([5u8; 32]);
	let seeds: &[&[u8]] = &[b"state"];
	let (address, bump) =
		try_find_program_address(seeds, &owner).unwrap_or_else(|| panic!("expected state PDA"));
	let mut target = TestAccount::<0>::new(address, false, true);
	target.header.lamports = 0;
	let mut payer = TestAccount::<0>::new(Address::new_from_array([6u8; 32]), true, true);
	let target_view = target.view();
	let payer_view = payer.view();

	let result = AllocateAccountWithNonCanonicalBump {
		account: &target_view,
		payer: &payer_view,
		space: 8,
		owner: &owner,
		seeds,
		bump,
	}
	.invoke();
	assert_eq!(result, Err(ProgramError::UnsupportedSysvar));
}

#[test]
fn canonical_allocation_builder_reaches_rent_lookup() {
	let owner = Address::new_from_array([5u8; 32]);
	let seeds: &[&[u8]] = &[b"state"];
	let (address, _) =
		try_find_program_address(seeds, &owner).unwrap_or_else(|| panic!("expected state PDA"));
	let mut target = TestAccount::<0>::new(address, false, true);
	target.header.lamports = 0;
	let mut payer = TestAccount::<0>::new(Address::new_from_array([6u8; 32]), true, true);
	let target_view = target.view();
	let payer_view = payer.view();

	let result = AllocateAccount {
		account: &target_view,
		payer: &payer_view,
		space: 8,
		owner: &owner,
		seeds,
	}
	.invoke();

	assert_eq!(result, Err(ProgramError::UnsupportedSysvar));
}

#[test]
fn canonical_builders_reject_seed_lists_that_cannot_form_a_pda() {
	let owner = Address::new_from_array([5u8; 32]);
	let seed = [1u8];
	let seeds = [&seed[..]; MAX_SEEDS];
	let mut stored_target = TestAccount::<0>::new(Address::new_from_array([7u8; 32]), false, true);
	let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([6u8; 32]), true, true);
	let mut target = stored_target.view();
	let payer = stored_payer.view();

	let create_result = CreateProgramAccount {
		account: &mut target,
		payer: &payer,
		owner: &owner,
		seeds: &seeds,
	}
	.invoke::<BuilderState>();
	assert_eq!(create_result, Err(ProgramError::InvalidSeeds));

	let allocate_result = AllocateAccount {
		account: &target,
		payer: &payer,
		space: 8,
		owner: &owner,
		seeds: &seeds,
	}
	.invoke();
	assert_eq!(allocate_result, Err(ProgramError::InvalidSeeds));
}

#[test]
fn allocation_rejects_more_signers_than_the_runtime_accepts() {
	let owner = Address::new_from_array([5u8; 32]);
	let seeds: &[&[u8]] = &[b"state"];
	let mut target = TestAccount::<0>::new(Address::new_from_array([7u8; 32]), false, true);
	let mut payer = TestAccount::<0>::new(Address::new_from_array([6u8; 32]), true, true);
	let target_view = target.view();
	let payer_view = payer.view();
	let empty_seeds: [Seed<'_>; 0] = [];
	let signer = Signer::from(&empty_seeds);
	let signers: [Signer<'_, '_>; 16] = core::array::from_fn(|_| signer.clone());

	let result = AllocateAccountWithNonCanonicalBump {
		account: &target_view,
		payer: &payer_view,
		space: 8,
		owner: &owner,
		seeds,
		bump: 0,
	}
	.invoke_signed(&signers);

	assert_eq!(result, Err(ProgramError::InvalidArgument));

	let (canonical_address, _) =
		try_find_program_address(seeds, &owner).unwrap_or_else(|| panic!("expected state PDA"));
	let mut canonical_target = TestAccount::<0>::new(canonical_address, false, true);
	canonical_target.header.lamports = 0;
	let canonical_target_view = canonical_target.view();
	let canonical_result = AllocateAccount {
		account: &canonical_target_view,
		payer: &payer_view,
		space: 8,
		owner: &owner,
		seeds,
	}
	.invoke_signed(&signers);

	assert_eq!(canonical_result, Err(ProgramError::InvalidArgument));
}

#[test]
fn noncanonical_allocation_rejects_a_seed_list_without_a_bump_slot() {
	let owner = Address::new_from_array([5u8; 32]);
	let seed = [1u8];
	let seeds = [&seed[..]; MAX_SEEDS];
	let mut target = TestAccount::<0>::new(Address::new_from_array([7u8; 32]), false, true);
	let mut payer = TestAccount::<0>::new(Address::new_from_array([6u8; 32]), true, true);
	let target_view = target.view();
	let payer_view = payer.view();

	let result = AllocateAccountWithNonCanonicalBump {
		account: &target_view,
		payer: &payer_view,
		space: 8,
		owner: &owner,
		seeds: &seeds,
		bump: 0,
	}
	.invoke();

	assert_eq!(result, Err(ProgramError::InvalidSeeds));
}

#[test]
fn cpi_context_accepts_typed_account_structs() {
	let mut first = TestAccount::<8>::new(Address::new_from_array([4u8; 32]), true, true);
	let mut second = TestAccount::<8>::new(Address::new_from_array([5u8; 32]), false, false);
	let first_view = first.view();
	let second_view = second.view();
	let accounts = ExampleAccounts {
		first: CpiHandle::writable(&first_view).unwrap_or_else(|e| panic!("first handle: {e:?}")),
		second: CpiHandle::readonly(&second_view),
	};
	let mut stored_program =
		TestAccount::<8>::new_with_executable(ExampleProgram::ID, false, false, true);
	let program_view = stored_program.view();
	let program = Program::<ExampleProgram>::try_new(&program_view)
		.unwrap_or_else(|e| panic!("program validation: {e:?}"));
	let context = CpiContext::new(program, accounts);
	let ordered = context.accounts.to_cpi_handles();

	assert_eq!(ordered[0].address(), first_view.address());
	assert!(ordered[0].is_writable());
	assert_eq!(ordered[1].address(), second_view.address());
	assert!(!ordered[1].is_writable());
	assert_eq!(context.invoke(&[]), Ok(()));
	assert_eq!(context.invoke_signed(&[], &[]), Ok(()));
}

#[test]
fn program_wrapper_validates_executable_program_address() {
	let mut stored_program =
		TestAccount::<8>::new_with_executable(ExampleProgram::ID, false, false, true);
	let program_view = stored_program.view();
	let program = Program::<ExampleProgram>::try_new(&program_view)
		.unwrap_or_else(|e| panic!("program validation: {e:?}"));
	let copied_program = program;
	let cloned_program = program.clone();
	let debug_output = format!("{program:?}");

	assert_eq!(program.address(), &ExampleProgram::ID);
	assert_eq!(program.account().address(), &ExampleProgram::ID);
	assert_eq!(copied_program.address(), &ExampleProgram::ID);
	assert_eq!(cloned_program.address(), &ExampleProgram::ID);
	assert!(debug_output.contains("Program"));
}

#[test]
fn program_wrapper_rejects_wrong_address() {
	let wrong_address = Address::new_from_array([7u8; 32]);
	let mut stored_program =
		TestAccount::<8>::new_with_executable(wrong_address, false, false, true);
	let program_view = stored_program.view();
	let error = Program::<ExampleProgram>::try_new(&program_view)
		.expect_err("wrong program address should fail validation");

	assert_eq!(error, ProgramError::InvalidAccountData);
}

#[cfg(all(feature = "account-resize", feature = "compact"))]
#[test]
#[allow(unsafe_code)]
fn resizable_update_rejects_manual_validate_size_before_mutating_bytes() {
	struct StrictSizeCompact;
	struct StrictPatch<'a>(CompactBuilderStatePatch<'a>);

	impl pina::PinaPod for StrictSizeCompact {}

	// SAFETY: Delegates all compact pod invariants to `CompactBuilderState`.
	unsafe impl pina::PinaPodCompact for StrictSizeCompact {
		type Header = <CompactBuilderState as pina::PinaPodCompact>::Header;

		const HEADER_SIZE: usize = CompactBuilderState::HEADER_SIZE;
		const MAX_SIZE: usize = CompactBuilderState::MAX_SIZE;
		const MIN_SIZE: usize = CompactBuilderState::MIN_SIZE;
		const TAIL_ALIGNMENT: usize = CompactBuilderState::TAIL_ALIGNMENT;

		fn validate(data: &[u8]) -> Result<(), pina::PinaPodError> {
			<CompactBuilderState as pina::PinaPodCompact>::validate(data)
		}
	}

	impl pina::PinaPodPatch<StrictSizeCompact> for StrictPatch<'_> {
		fn updated_len(&self, data: &[u8]) -> Result<usize, pina::PinaPodError> {
			self.0.updated_len(data)
		}

		fn update(&self, data: &mut [u8]) -> Result<usize, pina::PinaPodError> {
			self.0.update(data)
		}

		fn initialize(&self, data: &mut [u8]) -> Result<usize, pina::PinaPodError> {
			self.0.initialize(data)
		}
	}

	impl pina::HasDiscriminator for StrictSizeCompact {
		type Type = <CompactBuilderState as pina::HasDiscriminator>::Type;

		const VALUE: Self::Type = CompactBuilderState::VALUE;
	}

	impl pina::PinaCompactAccount for StrictSizeCompact {
		type Patch<'patch>
			= StrictPatch<'patch>
		where
			Self: 'patch;
		type Ref<'data>
			= <CompactBuilderState as pina::PinaCompactAccount>::Ref<'data>
		where
			Self: 'data;

		fn validate_size(_size: usize) -> Result<(), ProgramError> {
			Err(ProgramError::Custom(0xDEAD))
		}

		fn try_from_bytes(data: &[u8]) -> Result<Self::Ref<'_>, ProgramError> {
			CompactBuilderState::try_from_bytes(data)
		}

		fn updated_len(data: &[u8], patch: &Self::Patch<'_>) -> Result<usize, ProgramError> {
			CompactBuilderState::updated_len(data, &patch.0)
		}

		fn update(data: &mut [u8], patch: &Self::Patch<'_>) -> Result<usize, ProgramError> {
			CompactBuilderState::update(data, &patch.0)
		}

		fn initialize(data: &mut [u8], patch: &Self::Patch<'_>) -> Result<usize, ProgramError> {
			CompactBuilderState::initialize(data, &patch.0)
		}
	}

	impl pina::PinaCompactPatch<StrictSizeCompact> for StrictPatch<'_> {
		fn as_pina_patch(&self) -> &<StrictSizeCompact as pina::PinaCompactAccount>::Patch<'_> {
			self
		}
	}

	let owner = Address::new_from_array([9u8; 32]);
	let mut stored_account = TestAccount::<{ CompactBuilderState::HEADER_SIZE }>::new(
		Address::new_from_array([1u8; 32]),
		false,
		true,
	);
	CompactBuilderState::initialize(
		&mut stored_account.data,
		&CompactBuilderStatePatch::new().value(3),
	)
	.unwrap_or_else(|e| panic!("init compact: {e:?}"));
	let before = stored_account.data;
	let mut stored_rent = TestAccount::<8>::new(Address::new_from_array([2u8; 32]), true, true);
	let mut account = stored_account.view();
	let mut rent_account = stored_rent.view();

	let result = UpdateResizableAccount {
		account: &mut account,
		rent_account: &mut rent_account,
		program_id: &owner,
		patch: StrictPatch(CompactBuilderStatePatch::new().value(99)),
	}
	.invoke::<StrictSizeCompact>();

	assert_eq!(result, Err(ProgramError::Custom(0xDEAD)));
	// Account bytes MUST remain untouched when `validate_size` rejects.
	assert_eq!(stored_account.data, before);

	// Exercise the local test delegates directly so every helper method matches
	// `CompactBuilderState`.
	assert!(<StrictSizeCompact as pina::PinaPodCompact>::validate(&before).is_ok());
	let patch = StrictPatch(CompactBuilderStatePatch::new().value(9));
	let expected_len = CompactBuilderState::updated_len(&before, &patch.0)
		.unwrap_or_else(|e| panic!("expected updated_len: {e:?}"));
	assert_eq!(
		<StrictPatch<'_> as pina::PinaPodPatch<StrictSizeCompact>>::updated_len(&patch, &before)
			.unwrap_or_else(|e| panic!("pod updated_len: {e:?}")),
		expected_len
	);
	let mut init_buf = [0u8; CompactBuilderState::HEADER_SIZE];
	let mut expected_init = [0u8; CompactBuilderState::HEADER_SIZE];
	let init_len = <StrictPatch<'_> as pina::PinaPodPatch<StrictSizeCompact>>::initialize(
		&patch,
		&mut init_buf,
	)
	.unwrap_or_else(|e| panic!("pod initialize: {e:?}"));
	let expected_init_len = patch
		.0
		.initialize(&mut expected_init)
		.unwrap_or_else(|e| panic!("expected pod initialize: {e:?}"));
	assert_eq!(init_len, expected_init_len);
	assert_eq!(init_buf, expected_init);
	let mut account_init = [0u8; CompactBuilderState::HEADER_SIZE];
	assert_eq!(
		<StrictSizeCompact as pina::PinaCompactAccount>::initialize(&mut account_init, &patch)
			.unwrap_or_else(|e| panic!("account initialize: {e:?}")),
		CompactBuilderState::initialize(&mut expected_init, &patch.0)
			.unwrap_or_else(|e| panic!("expected account initialize: {e:?}"))
	);
	assert_eq!(account_init, expected_init);
	let update_patch = StrictPatch(CompactBuilderStatePatch::new().value(42));
	let mut pod_updated = account_init;
	let mut expected_updated = expected_init;
	assert_eq!(
		<StrictPatch<'_> as pina::PinaPodPatch<StrictSizeCompact>>::update(
			&update_patch,
			&mut pod_updated
		)
		.unwrap_or_else(|e| panic!("pod update: {e:?}")),
		update_patch
			.0
			.update(&mut expected_updated)
			.unwrap_or_else(|e| panic!("expected pod update: {e:?}"))
	);
	assert_eq!(pod_updated, expected_updated);
	let mut account_updated = account_init;
	assert_eq!(
		<StrictSizeCompact as pina::PinaCompactAccount>::update(
			&mut account_updated,
			&update_patch
		)
		.unwrap_or_else(|e| panic!("account update: {e:?}")),
		CompactBuilderState::update(&mut expected_init, &update_patch.0)
			.unwrap_or_else(|e| panic!("expected account update: {e:?}"))
	);
	assert_eq!(account_updated, expected_init);
	let view = <StrictSizeCompact as pina::PinaCompactAccount>::try_from_bytes(&account_updated)
		.unwrap_or_else(|e| panic!("strict try_from_bytes: {e:?}"));
	let expected_view = CompactBuilderState::try_from_bytes(&expected_init)
		.unwrap_or_else(|e| panic!("expected try_from_bytes: {e:?}"));
	assert_eq!(view.encoded_len(), expected_view.encoded_len());
	assert_eq!(view.storage_len(), expected_view.storage_len());
}

#[cfg(feature = "account-resize")]
#[test]
fn migrate_account_growth_reads_runtime_rent_sysvar() {
	use pina::MigratableAccount as _;

	struct GrowingHostAccount;

	impl pina::HasDiscriminator for GrowingHostAccount {
		type Type = u8;

		const VALUE: Self::Type = 7;
	}

	impl pina::HasMigrationVersion for GrowingHostAccount {
		type Version = u8;

		const CURRENT_VERSION: Self::Version = 1;
		const VERSION_OFFSET: usize = 1;
	}

	impl pina::MigratableAccount for GrowingHostAccount {
		type Plan = u32;

		const MAX_INLINE_STEPS: u16 = 8;

		fn plan_migration(
			data: &[u8],
		) -> Result<pina::AccountMigrationPlan<Self::Plan>, ProgramError> {
			pina::AccountMigrationPlan::try_new(0, 1, data.len() + 8, 1, 0)
		}

		fn apply_migration(_plan: Self::Plan, _destination: &mut [u8]) {}

		fn validate_migration_destination(
			_version: u32,
			_destination: &[u8],
		) -> Result<(), ProgramError> {
			Ok(())
		}
	}

	let owner = Address::new_from_array([9u8; 32]);
	let mut stored = TestAccount::<8>::new(Address::new_from_array([1u8; 32]), false, true);
	stored.data[0] = 7;
	stored.data[1] = 0;
	let mut account = stored.view();

	let result = pina::MigrateAccount {
		account: &mut account,
		payer: None,
		program_id: &owner,
		max_lamports: Some(1_000_000),
	}
	.invoke::<GrowingHostAccount>();
	// Host integration tests run against `pina` with `#[cfg(not(test))]`,
	// exercising the production `Rent::get()` sysvar lookup.
	assert_eq!(result, Err(ProgramError::UnsupportedSysvar));

	let mut scratch = [0_u8; 8];
	GrowingHostAccount::apply_migration(0, &mut scratch);
	assert_eq!(
		GrowingHostAccount::validate_migration_destination(1, &scratch),
		Ok(())
	);
}
