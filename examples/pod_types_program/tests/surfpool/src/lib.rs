//! Deterministic unit and Surfpool integration tests for `pod_types_program`.

#![cfg(test)]
#![allow(missing_docs)]

use core::mem::size_of;

// The program is a cdylib only (see ../../Cargo.toml), so its real types
// come in through a source include rather than an rlib dependency.
#[allow(unused_attributes)]
#[path = "../../../src/lib.rs"]
mod program;

use pina::Address;
use pina::PodOption;
use pina_test::AccountMeta;
use pina_test::Keypair;
use pina_test::ProgramTest;
use pina_test::Pubkey;
use pina_test::Signer;
use program::DEFAULT_LABEL;
use program::FeeConfig;
use program::FeeConfigZc;
use program::FeeTier;
use program::FeeTierZc;
use program::ID;
use program::InitializePolicyInstruction;
use program::InitializeTierBookInstruction;
use program::MarketPolicy;
use program::PolicyAccount;
use program::PolicyUpdated;
use program::SEED_POLICY;
use program::SEED_TIER_BOOK;
use program::TierBook;
use program::TierBookPatch;
use program::UpdatePolicyInstruction;
use program::UpdateTierBookInstruction;
use program::UpdateTierBookInstructionPatch;

fn sample_fee(bps: u16, tier: FeeTier, active: bool) -> FeeConfig {
	FeeConfig { bps, tier, active }
}

fn sample_policy() -> MarketPolicy {
	MarketPolicy {
		primary: sample_fee(25, FeeTier::Standard, true),
		fallback: Some(sample_fee(10, FeeTier::Discount, false)),
		limits: [100, 5_000],
	}
}

fn policy_pda(program_id: &Pubkey, authority: &Pubkey) -> (Pubkey, u8) {
	Pubkey::find_program_address(&[SEED_POLICY, authority.as_ref()], program_id)
}

fn tier_book_pda(program_id: &Pubkey, authority: &Pubkey) -> (Pubkey, u8) {
	Pubkey::find_program_address(&[SEED_TIER_BOOK, authority.as_ref()], program_id)
}

fn encode_initialize_policy(
	bump: u8,
	policy: MarketPolicy,
	override_fee: Option<FeeConfig>,
	tiers: [FeeConfig; 2],
) -> [u8; InitializePolicyInstruction::SIZE] {
	let mut data = [0u8; InitializePolicyInstruction::SIZE];
	InitializePolicyInstruction::initialize(&mut data, |ix| {
		ix.bump = bump;
		ix.policy = policy.into();
		ix.override_fee = match override_fee {
			Some(fee) => PodOption::some(fee.into()),
			None => PodOption::none(),
		};
		ix.tiers = tiers.map(Into::into);
		Ok(())
	})
	.expect("encode InitializePolicyInstruction");
	data
}

fn encode_update_policy(
	policy: MarketPolicy,
	override_fee: Option<FeeConfig>,
	default_tier: FeeTier,
) -> [u8; UpdatePolicyInstruction::SIZE] {
	let mut data = [0u8; UpdatePolicyInstruction::SIZE];
	UpdatePolicyInstruction::initialize(&mut data, |ix| {
		ix.policy = policy.into();
		ix.override_fee = match override_fee {
			Some(fee) => PodOption::some(fee.into()),
			None => PodOption::none(),
		};
		ix.default_tier = default_tier.into();
		Ok(())
	})
	.expect("encode UpdatePolicyInstruction");
	data
}

fn encode_initialize_tier_book(
	bump: u8,
	default_tier: FeeTier,
	default_fee: FeeConfig,
) -> [u8; InitializeTierBookInstruction::SIZE] {
	let mut data = [0u8; InitializeTierBookInstruction::SIZE];
	InitializeTierBookInstruction::initialize(&mut data, |ix| {
		ix.bump = bump;
		ix.default_tier = default_tier.into();
		ix.default_fee = default_fee.into();
		Ok(())
	})
	.expect("encode InitializeTierBookInstruction");
	data
}

fn encode_update_tier_book(
	default_tier: FeeTier,
	default_fee: FeeConfig,
	entries: &[FeeConfig],
) -> Vec<u8> {
	let pod_entries: Vec<FeeConfigZc> = entries.iter().copied().map(Into::into).collect();
	let patch = UpdateTierBookInstructionPatch::new()
		.default_tier(default_tier)
		.default_fee(default_fee)
		.replace_entries(&pod_entries);
	let size = UpdateTierBookInstruction::HEADER_SIZE + entries.len() * size_of::<FeeConfigZc>();
	let mut data = vec![0u8; size];
	UpdateTierBookInstruction::initialize(&mut data, &patch)
		.expect("encode UpdateTierBookInstruction");
	data
}

// ---------------------------------------------------------------------------
// Native unit tests (run via `cargo test -p pod-types-program-surfpool-tests --lib`)
// ---------------------------------------------------------------------------

#[test]
fn fixed_policy_account_round_trips_and_rejects_corrupt_pod_bytes() {
	let authority = Address::new_from_array([7u8; 32]);
	let policy = sample_policy();
	let override_fee = sample_fee(5, FeeTier::Vip, true);
	let tiers = [
		sample_fee(30, FeeTier::Standard, true),
		sample_fee(15, FeeTier::Discount, false),
	];

	let mut buf = [0u8; PolicyAccount::SIZE];
	PolicyAccount::initialize(&mut buf, |account| {
		account.bump = 254;
		account.authority = authority;
		account.revision.set(3);
		account.policy = policy.into();
		account.override_fee = PodOption::some(override_fee.into());
		account.tiers = tiers.map(Into::into);
		Ok(())
	})
	.expect("initialize PolicyAccount");

	let view = PolicyAccount::try_from_bytes(&buf).expect("decode PolicyAccount");
	assert_eq!(view.bump, 254);
	assert_eq!(view.authority, authority);
	assert_eq!(view.revision.get(), 3);
	assert_eq!(view.policy().primary().bps(), 25);
	assert_eq!(*view.policy().primary().tier(), FeeTier::Standard);
	assert!(view.policy().primary().active());
	assert_eq!(
		view.policy()
			.fallback()
			.expect("fallback present")
			.to_native()
			.expect("native fallback"),
		sample_fee(10, FeeTier::Discount, false),
	);
	assert_eq!(view.policy().limits()[0].get(), 100);
	assert_eq!(view.policy().limits()[1].get(), 5_000);
	assert_eq!(
		view.override_fee()
			.expect("override present")
			.to_native()
			.expect("native override"),
		override_fee,
	);
	assert_eq!(view.tiers()[1].bps(), 15);
	assert_eq!(
		view.tiers()[1]
			.tier()
			.try_to_enum()
			.expect("valid FeeTier enum"),
		FeeTier::Discount,
	);

	// Corrupt enum discriminant inside nested primary FeeConfig (offset:
	// 1 disc + 1 version + 1 bump + 32 authority + 4 revision + 2 bps = 41).
	let mut bad_enum = buf;
	bad_enum[41] = 9;
	assert!(PolicyAccount::try_from_bytes(&bad_enum).is_err());

	// Corrupt bool byte inside nested primary FeeConfig (offset 42).
	let mut bad_bool = buf;
	bad_bool[42] = 2;
	assert!(PolicyAccount::try_from_bytes(&bad_bool).is_err());

	// Corrupt Option tag inside MarketPolicy::fallback (offset 43).
	let mut bad_opt_tag = buf;
	bad_opt_tag[43] = 2;
	assert!(PolicyAccount::try_from_bytes(&bad_opt_tag).is_err());
}

#[test]
fn compact_tier_book_and_instruction_round_trip_without_trailing_padding() {
	let authority = Address::new_from_array([9u8; 32]);
	let default_fee = sample_fee(20, FeeTier::Standard, true);
	let entries = [
		sample_fee(12, FeeTier::Discount, true),
		sample_fee(4, FeeTier::Vip, false),
	];
	let pod_entries: [FeeConfigZc; 2] = entries.map(Into::into);
	let patch = TierBookPatch::new()
		.bump(251)
		.authority(authority)
		.default_tier(FeeTier::Vip)
		.default_fee(default_fee)
		.label("tiers-v1")
		.replace_entries(&pod_entries);
	let expected_size = TierBook::HEADER_SIZE + "tiers-v1".len() + 2 * size_of::<FeeConfigZc>();
	let mut buf = vec![0u8; expected_size];
	TierBook::initialize(&mut buf, &patch).expect("initialize TierBook");

	let view = TierBook::try_from_bytes(&buf).expect("decode TierBook");
	assert_eq!(view.encoded_len(), expected_size);
	assert_eq!(view.bump, 251);
	assert_eq!(view.authority, authority);
	assert_eq!(view.default_tier, FeeTierZc::from(FeeTier::Vip));
	assert_eq!(view.default_fee.to_native().expect("native"), default_fee);
	assert_eq!(view.label(), "tiers-v1");
	assert_eq!(view.entries().len(), 2);
	assert_eq!(view.entries()[0].to_native().expect("entry 0"), entries[0]);
	assert_eq!(view.entries()[1].to_native().expect("entry 1"), entries[1]);

	// Corrupt compact instruction enum discriminant inside tail entry.
	let mut ix_bytes = encode_update_tier_book(FeeTier::Discount, default_fee, &entries);
	let decoded_ix =
		UpdateTierBookInstruction::try_from_bytes(&ix_bytes).expect("decode compact ix");
	assert_eq!(decoded_ix.default_tier, FeeTierZc::from(FeeTier::Discount));
	assert_eq!(decoded_ix.entries().len(), 2);

	let last_entry_tier_offset = ix_bytes.len() - 2;
	ix_bytes[last_entry_tier_offset] = 77;
	assert!(UpdateTierBookInstruction::try_from_bytes(&ix_bytes).is_err());
}

#[test]
fn event_with_pod_struct_round_trips() {
	let authority = Address::new_from_array([3u8; 32]);
	let primary = sample_fee(50, FeeTier::Vip, true);
	let mut buf = [0u8; PolicyUpdated::SIZE];
	PolicyUpdated::initialize(&mut buf, |event| {
		event.authority = authority;
		event.revision.set(4);
		event.primary = primary.into();
		Ok(())
	})
	.expect("initialize PolicyUpdated");

	let decoded = PolicyUpdated::try_from_bytes(&buf).expect("decode PolicyUpdated");
	assert_eq!(decoded.authority, authority);
	assert_eq!(decoded.revision.get(), 4);
	assert_eq!(decoded.primary().to_native().expect("native"), primary);
}

// ---------------------------------------------------------------------------
// Deterministic Surfpool integration tests (run via `pina test`)
// ---------------------------------------------------------------------------

#[test]
#[ignore = "run with pina test"]
fn policy_account_initialize_update_and_reject_invalid_bps() {
	pina_test::run(async {
		let program_id = Pubkey::new_from_array(ID.to_bytes());
		let program = ProgramTest::start(program_id)
			.await
			.expect("start isolated program test");
		let authority = Keypair::new_from_array([11u8; 32]);
		program
			.fund(&authority.pubkey(), 2_000_000_000)
			.expect("fund authority");
		let (policy_addr, bump) = policy_pda(&program_id, &authority.pubkey());

		let init_policy = sample_policy();
		let init_override = Some(sample_fee(5, FeeTier::Vip, true));
		let init_tiers = [
			sample_fee(30, FeeTier::Standard, true),
			sample_fee(15, FeeTier::Discount, false),
		];
		let init_ix = program.instruction(
			&encode_initialize_policy(bump, init_policy, init_override, init_tiers),
			vec![
				AccountMeta::new(authority.pubkey(), true),
				AccountMeta::new(policy_addr, false),
				AccountMeta::new_readonly(Pubkey::default(), false),
			],
		);
		program
			.send_with_signers(init_ix, &[&authority])
			.expect("initialize PolicyAccount");

		let created = program
			.account(&policy_addr)
			.expect("fetch initialized PolicyAccount");
		let view = PolicyAccount::try_from_bytes(&created.data).expect("decode PolicyAccount");
		assert_eq!(view.revision.get(), 0);
		assert_eq!(view.policy().primary().bps(), 25);
		assert_eq!(*view.policy().primary().tier(), FeeTier::Standard);
		assert_eq!(
			view.override_fee()
				.expect("override")
				.to_native()
				.expect("native"),
			sample_fee(5, FeeTier::Vip, true),
		);

		let updated_policy = MarketPolicy {
			primary: sample_fee(12, FeeTier::Discount, true),
			fallback: None,
			limits: [250, 9_000],
		};
		let update_ix = program.instruction(
			&encode_update_policy(updated_policy, None, FeeTier::Vip),
			vec![
				AccountMeta::new(authority.pubkey(), true),
				AccountMeta::new(policy_addr, false),
			],
		);
		program
			.send_with_signers(update_ix, &[&authority])
			.expect("update PolicyAccount");

		let after_update = program
			.account(&policy_addr)
			.expect("fetch updated PolicyAccount");
		let updated_view =
			PolicyAccount::try_from_bytes(&after_update.data).expect("decode updated");
		assert_eq!(updated_view.revision.get(), 1);
		assert_eq!(updated_view.policy().primary().bps(), 12);
		assert!(updated_view.policy().fallback().is_none());
		assert!(updated_view.override_fee().is_none());
		assert_eq!(*updated_view.tiers()[0].tier(), FeeTier::Vip);

		// Reject fee bps > MAX_BPS (10_000).
		let invalid_policy = MarketPolicy {
			primary: sample_fee(10_001, FeeTier::Standard, true),
			fallback: None,
			limits: [1, 2],
		};
		let bad_ix = program.instruction(
			&encode_update_policy(invalid_policy, None, FeeTier::Standard),
			vec![
				AccountMeta::new(authority.pubkey(), true),
				AccountMeta::new(policy_addr, false),
			],
		);
		assert!(program.send_with_signers(bad_ix, &[&authority]).is_err());
	});
}

#[test]
#[ignore = "run with pina test"]
fn compact_tier_book_initialize_grow_and_shrink() {
	pina_test::run(async {
		let program_id = Pubkey::new_from_array(ID.to_bytes());
		let program = ProgramTest::start(program_id)
			.await
			.expect("start isolated program test");
		let authority = Keypair::new_from_array([22u8; 32]);
		program
			.fund(&authority.pubkey(), 2_000_000_000)
			.expect("fund authority");
		let (book_addr, bump) = tier_book_pda(&program_id, &authority.pubkey());

		let initial_fee = sample_fee(20, FeeTier::Standard, true);
		let init_ix = program.instruction(
			&encode_initialize_tier_book(bump, FeeTier::Standard, initial_fee),
			vec![
				AccountMeta::new(authority.pubkey(), true),
				AccountMeta::new(book_addr, false),
				AccountMeta::new_readonly(Pubkey::default(), false),
			],
		);
		program
			.send_with_signers(init_ix, &[&authority])
			.expect("initialize TierBook");

		let initial_acc = program.account(&book_addr).expect("fetch TierBook");
		let initial_view = TierBook::try_from_bytes(&initial_acc.data).expect("decode TierBook");
		assert_eq!(initial_view.label(), DEFAULT_LABEL);
		assert!(initial_view.entries().is_empty());

		// Grow compact TierBook with two `#[pod]` entries while preserving label.
		let grown_entries = [
			sample_fee(15, FeeTier::Discount, true),
			sample_fee(5, FeeTier::Vip, true),
		];
		let grow_ix = program.instruction(
			&encode_update_tier_book(
				FeeTier::Vip,
				sample_fee(8, FeeTier::Vip, true),
				&grown_entries,
			),
			vec![
				AccountMeta::new(authority.pubkey(), true),
				AccountMeta::new(book_addr, false),
				AccountMeta::new_readonly(Pubkey::default(), false),
			],
		);
		program
			.send_with_signers(grow_ix, &[&authority])
			.expect("grow TierBook");

		let grown_acc = program.account(&book_addr).expect("fetch grown TierBook");
		let grown_view = TierBook::try_from_bytes(&grown_acc.data).expect("decode grown TierBook");
		assert_eq!(grown_view.label(), DEFAULT_LABEL);
		assert_eq!(grown_view.default_tier, FeeTierZc::from(FeeTier::Vip));
		assert_eq!(grown_view.entries().len(), 2);
		assert_eq!(
			grown_view.entries()[1].to_native().expect("entry 1"),
			sample_fee(5, FeeTier::Vip, true),
		);

		// Shrink compact TierBook back down to empty entries.
		let shrink_ix = program.instruction(
			&encode_update_tier_book(FeeTier::Standard, initial_fee, &[]),
			vec![
				AccountMeta::new(authority.pubkey(), true),
				AccountMeta::new(book_addr, false),
				AccountMeta::new_readonly(Pubkey::default(), false),
			],
		);
		program
			.send_with_signers(shrink_ix, &[&authority])
			.expect("shrink TierBook");

		let shrunk_acc = program.account(&book_addr).expect("fetch shrunk TierBook");
		let shrunk_view =
			TierBook::try_from_bytes(&shrunk_acc.data).expect("decode shrunk TierBook");
		assert_eq!(shrunk_view.label(), DEFAULT_LABEL);
		assert!(shrunk_view.entries().is_empty());
		assert_eq!(
			shrunk_acc.data.len(),
			TierBook::HEADER_SIZE + DEFAULT_LABEL.len()
		);
	});
}
