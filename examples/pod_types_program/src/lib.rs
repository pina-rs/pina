//! Reusable `#[pod]` structs and unit enums across fixed and compact schemas.
//!
//! This example shows how to share fixed-layout helper types ([`FeeTier`],
//! [`FeeConfig`], and nested [`MarketPolicy`]) across:
//!
//! - Fixed PDA state ([`PolicyAccount`]) containing nested `#[pod]` structs,
//!   `Option<FeeConfig>`, and `[FeeConfig; 2]`.
//! - Compact PDA state ([`TierBook`]) storing `#[pod]` fields in its fixed
//!   header and a dynamic `Vec<FeeConfig, MAX_ENTRIES>` tail resized atomically
//!   via [`UpdateResizableAccount`].
//! - Fixed and compact instructions ([`InitializePolicyInstruction`],
//!   [`UpdatePolicyInstruction`], [`InitializeTierBookInstruction`], and
//!   [`UpdateTierBookInstruction`]).
//! - Events ([`PolicyUpdated`]) carrying a `#[pod]` struct payload.
//! - Capability account handles ([`WritableSignerAccount`], [`WritableAccount`],
//!   [`ReadonlyAccount`]) with `#[discriminator(entrypoint)]` and
//!   [`dispatch_entrypoint!`].

#![allow(missing_docs)]
#![allow(clippy::inline_always)]
#![allow(unused_qualifications)]
#![no_std]

#[cfg(all(
	not(any(target_os = "solana", target_arch = "bpf")),
	not(feature = "bpf-entrypoint"),
	not(test)
))]
extern crate std;

use core::mem::size_of;

use pina::*;

declare_id!("DgdMeQUEg3L1rHcuBtwQSg5EAEUof2W8z8yT86FVY2JP");

/// Seed prefix for [`PolicyAccount`] PDAs.
pub const SEED_POLICY: &[u8] = b"pod-policy";
/// Seed prefix for [`TierBook`] compact PDAs.
pub const SEED_TIER_BOOK: &[u8] = b"pod-tier-book";
/// Maximum UTF-8 byte length for [`TierBook::label`].
pub const MAX_LABEL: usize = 24;
/// Maximum number of dynamic [`FeeConfig`] entries stored in [`TierBook`].
pub const MAX_ENTRIES: usize = 4;
/// Maximum permitted fee rate in basis points (100% = 10,000 bps).
pub const MAX_BPS: u16 = 10_000;
/// Default label stored when a [`TierBook`] is created.
pub const DEFAULT_LABEL: &str = "default";

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[error]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PodTypesError {
	/// The signer does not match the recorded account authority.
	AuthorityMismatch = 7200,
	/// A `FeeConfig::bps` value exceeded `MAX_BPS` (10,000).
	InvalidFeeBps = 7201,
}

// ---------------------------------------------------------------------------
// Reusable `#[pod]` types
// ---------------------------------------------------------------------------

/// Fee schedule tier stored as a validated 1-byte `#[pod]` unit enum.
#[pod]
pub enum FeeTier {
	Standard = 0,
	Discount = 1,
	Vip = 2,
}

/// Reusable fee configuration embedded in accounts, instructions, and events.
#[pod]
pub struct FeeConfig {
	/// Fee rate in basis points (`0..=10_000`).
	pub bps: u16,
	/// Schedule tier associated with this fee rate.
	pub tier: FeeTier,
	/// Whether this fee schedule is currently active.
	pub active: bool,
}

/// Nested `#[pod]` struct composing [`FeeConfig`], `Option<FeeConfig>`, and
/// a fixed `[u16; 2]` limit pair.
#[pod]
pub struct MarketPolicy {
	/// Primary fee configuration.
	pub primary: FeeConfig,
	/// Optional fallback fee configuration when the primary schedule is inactive.
	pub fallback: Option<FeeConfig>,
	/// Minimum and maximum trade-size limits.
	pub limits: [u16; 2],
}

// ---------------------------------------------------------------------------
// Discriminators
// ---------------------------------------------------------------------------

#[discriminator(entrypoint)]
pub enum PodTypesInstruction {
	InitializePolicy = 0,
	UpdatePolicy = 1,
	InitializeTierBook = 2,
	UpdateTierBook = 3,
}

#[discriminator]
pub enum PodTypesAccountType {
	PolicyAccount = 1,
	TierBook = 2,
}

#[discriminator]
pub enum PodTypesEventType {
	PolicyUpdated = 1,
}

// ---------------------------------------------------------------------------
// Accounts and events
// ---------------------------------------------------------------------------

/// Fixed-layout PDA storing nested `#[pod]` structs, options, and arrays.
#[account(discriminator = PodTypesAccountType)]
#[pda(seeds = [SEED_POLICY, authority: Address], bump = bump)]
pub struct PolicyAccount {
	/// Canonical PDA bump.
	pub bump: u8,
	/// Authority permitted to update this policy.
	pub authority: Address,
	/// Monotonic revision incremented on every update.
	pub revision: u32,
	/// Nested market fee policy.
	pub policy: MarketPolicy,
	/// Optional fee override.
	pub override_fee: Option<FeeConfig>,
	/// Two fixed tier slots.
	pub tiers: [FeeConfig; 2],
}

/// Compact PDA storing `#[pod]` fields in its fixed header plus dynamic UTF-8
/// label and `Vec<FeeConfig, MAX_ENTRIES>` tails.
#[account(discriminator = PodTypesAccountType, compact)]
#[pda(seeds = [SEED_TIER_BOOK, authority: Address], bump = bump)]
pub struct TierBook {
	/// Canonical PDA bump.
	pub bump: u8,
	/// Authority permitted to update and fund this tier book.
	pub authority: Address,
	/// Default tier stored in the compact header.
	pub default_tier: FeeTier,
	/// Default fee configuration stored in the compact header.
	pub default_fee: FeeConfig,
	/// Human-readable label stored as active UTF-8 bytes.
	pub label: String<MAX_LABEL>,
	/// Active fee entries. Unused capacity consumes no account bytes.
	pub entries: Vec<FeeConfig, MAX_ENTRIES>,
}

/// Event emitted whenever [`PolicyAccount`] is initialized or updated.
#[event(discriminator = PodTypesEventType)]
pub struct PolicyUpdated {
	/// Policy authority.
	pub authority: Address,
	/// Policy revision after the transition.
	pub revision: u32,
	/// Active primary fee configuration.
	pub primary: FeeConfig,
}

// ---------------------------------------------------------------------------
// Instruction payloads
// ---------------------------------------------------------------------------

/// Create and initialize the caller's [`PolicyAccount`] PDA.
#[instruction(discriminator = PodTypesInstruction::InitializePolicy)]
pub struct InitializePolicyInstruction {
	/// PDA bump seed for `[SEED_POLICY, authority]`.
	pub bump: u8,
	/// Initial market fee policy.
	pub policy: MarketPolicy,
	/// Optional initial override fee.
	pub override_fee: Option<FeeConfig>,
	/// Initial fixed tier slots.
	pub tiers: [FeeConfig; 2],
}

/// Update an existing [`PolicyAccount`] PDA and advance its revision.
#[instruction(discriminator = PodTypesInstruction::UpdatePolicy)]
pub struct UpdatePolicyInstruction {
	/// Replacement market fee policy.
	pub policy: MarketPolicy,
	/// Replacement optional override fee.
	pub override_fee: Option<FeeConfig>,
	/// Tier applied to `tiers[0].tier`.
	pub default_tier: FeeTier,
}

/// Create and initialize the caller's compact [`TierBook`] PDA.
#[instruction(discriminator = PodTypesInstruction::InitializeTierBook)]
pub struct InitializeTierBookInstruction {
	/// PDA bump seed for `[SEED_TIER_BOOK, authority]`.
	pub bump: u8,
	/// Initial header default tier.
	pub default_tier: FeeTier,
	/// Initial header default fee configuration.
	pub default_fee: FeeConfig,
}

/// Compact instruction updating [`TierBook`] header fields and its dynamic
/// `entries` tail with zero trailing wire padding.
#[instruction(discriminator = PodTypesInstruction::UpdateTierBook, compact)]
pub struct UpdateTierBookInstruction {
	/// Updated header default tier.
	pub default_tier: FeeTier,
	/// Updated header default fee configuration.
	pub default_fee: FeeConfig,
	/// Updated dynamic fee entries (0..=4 items on the wire).
	pub entries: Vec<FeeConfig, MAX_ENTRIES>,
}

// ---------------------------------------------------------------------------
// Account contexts (capability handles)
// ---------------------------------------------------------------------------

#[derive(Accounts, Debug)]
pub struct InitializePolicyAccounts<'a> {
	/// Funds rent and becomes the policy authority.
	pub authority: WritableSignerAccount<'a>,
	/// Empty policy PDA account.
	pub policy_account: WritableAccount<'a>,
	/// System program required for PDA creation.
	pub system_program: ReadonlyAccount<'a>,
}

#[derive(Accounts, Debug)]
pub struct UpdatePolicyAccounts<'a> {
	/// Recorded policy authority.
	pub authority: WritableSignerAccount<'a>,
	/// Existing policy PDA account.
	pub policy_account: WritableAccount<'a>,
}

#[derive(Accounts, Debug)]
pub struct InitializeTierBookAccounts<'a> {
	/// Funds rent and becomes the tier-book authority.
	pub authority: WritableSignerAccount<'a>,
	/// Empty compact tier-book PDA account.
	pub tier_book: WritableAccount<'a>,
	/// System program required for PDA creation.
	pub system_program: ReadonlyAccount<'a>,
}

#[derive(Accounts, Debug)]
pub struct UpdateTierBookAccounts<'a> {
	/// Recorded tier-book authority funding growth or receiving rent refunds.
	pub authority: WritableSignerAccount<'a>,
	/// Existing compact tier-book PDA account.
	pub tier_book: WritableAccount<'a>,
	/// System program required for rent top-ups on growth.
	pub system_program: ReadonlyAccount<'a>,
}

// ---------------------------------------------------------------------------
// Validation helpers
// ---------------------------------------------------------------------------

fn validate_fee_config(config: FeeConfigZc) -> ProgramResult {
	if config.bps() > MAX_BPS {
		return Err(PodTypesError::InvalidFeeBps.into());
	}

	Ok(())
}

fn validate_market_policy(policy: &MarketPolicyZc) -> ProgramResult {
	validate_fee_config(*policy.primary())?;
	if let Some(fallback) = policy.fallback() {
		validate_fee_config(*fallback)?;
	}

	Ok(())
}

fn assert_authority(stored: Address, signer: &Address) -> ProgramResult {
	if stored != *signer {
		return Err(PodTypesError::AuthorityMismatch.into());
	}

	Ok(())
}

fn tier_book_space(label_len: usize, entry_count: usize) -> Result<usize, ProgramError> {
	let entry_bytes = entry_count
		.checked_mul(size_of::<FeeConfigZc>())
		.ok_or(ProgramError::ArithmeticOverflow)?;
	TierBook::HEADER_SIZE
		.checked_add(label_len)
		.and_then(|size| size.checked_add(entry_bytes))
		.ok_or(ProgramError::ArithmeticOverflow)
}

// ---------------------------------------------------------------------------
// Instruction processors
// ---------------------------------------------------------------------------

impl<'a> ProcessAccountInfos<'a> for InitializePolicyAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = InitializePolicyInstruction::try_from_bytes(data)?;
		validate_market_policy(args.policy())?;
		if let Some(override_fee) = args.override_fee() {
			validate_fee_config(*override_fee)?;
		}
		for tier in args.tiers() {
			validate_fee_config(*tier)?;
		}

		let authority_key = *self.authority.address();
		let seeds = PolicyAccount::seeds(&authority_key);
		self.policy_account.assert_empty()?;
		self.system_program.assert_address(&system::ID)?;

		CreateProgramAccountWithUncheckedBump {
			account: self.policy_account.into_unchecked_account_view_mut(),
			payer: self.authority.as_unchecked_account_view(),
			owner: &ID,
			seeds: &seeds.as_slices(),
			bump: args.bump,
		}
		.invoke_with::<PolicyAccount>(|account| {
			account.bump = args.bump;
			account.authority = authority_key;
			account.revision.set(0);
			account.policy = *args.policy();
			account.override_fee = args.override_fee;
			account.tiers = args.tiers;
			Ok(())
		})?;

		PolicyUpdated::emit(|event| {
			event.authority = authority_key;
			event.revision.set(0);
			event.primary = *args.policy().primary();
			Ok(())
		})?;

		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for UpdatePolicyAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = UpdatePolicyInstruction::try_from_bytes(data)?;
		validate_market_policy(args.policy())?;
		if let Some(override_fee) = args.override_fee() {
			validate_fee_config(*override_fee)?;
		}

		let authority_key = *self.authority.address();
		let mut account = PolicyAccount::load_pda_mut(
			self.policy_account.into_unchecked_account_view_mut(),
			&authority_key,
			&ID,
		)?;
		assert_authority(account.authority, &authority_key)?;

		let next_revision = account
			.revision
			.get()
			.checked_add(1)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		account.revision.set(next_revision);
		account.policy = *args.policy();
		account.override_fee = args.override_fee;
		account.tiers[0].tier = args.default_tier;

		let primary = *args.policy().primary();
		drop(account);

		PolicyUpdated::emit(|event| {
			event.authority = authority_key;
			event.revision.set(next_revision);
			event.primary = primary;
			Ok(())
		})?;

		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for InitializeTierBookAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = InitializeTierBookInstruction::try_from_bytes(data)?;
		validate_fee_config(*args.default_fee())?;

		let authority_key = *self.authority.address();
		let seeds = TierBook::seeds(&authority_key);
		let space = tier_book_space(DEFAULT_LABEL.len(), 0)?;
		self.system_program.assert_address(&system::ID)?;

		CreateCompactProgramAccountWithBump {
			account: self.tier_book.into_unchecked_account_view_mut(),
			payer: self.authority.into_unchecked_account_view_mut(),
			owner: &ID,
			seeds: &seeds.as_slices(),
			bump: args.bump,
			patch: TierBookPatch::new()
				.bump(args.bump)
				.authority(authority_key)
				.default_tier(args.default_tier)
				.default_fee(*args.default_fee())
				.label(DEFAULT_LABEL),
			space,
		}
		.invoke::<TierBook>()?;

		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for UpdateTierBookAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = UpdateTierBookInstruction::try_from_bytes(data)?;
		validate_fee_config(args.default_fee)?;
		for entry in args.entries() {
			validate_fee_config(*entry)?;
		}

		let authority_key = *self.authority.address();
		self.system_program.assert_address(&system::ID)?;

		let tier_book = self.tier_book.into_unchecked_account_view_mut();
		let stored_authority =
			TierBook::with_stored_bump_pda(tier_book, &authority_key, &ID, |book| {
				Ok(book.authority)
			})?;
		assert_authority(stored_authority, &authority_key)?;

		UpdateResizableAccount {
			account: tier_book,
			rent_account: self.authority.into_unchecked_account_view_mut(),
			program_id: &ID,
			patch: TierBookPatch::new()
				.default_tier(args.default_tier)
				.default_fee(args.default_fee)
				.replace_entries(args.entries()),
		}
		.invoke::<TierBook>()?;

		Ok(())
	}
}

// ---------------------------------------------------------------------------
// Entrypoint
// ---------------------------------------------------------------------------

#[cfg(feature = "bpf-entrypoint")]
pub mod entrypoint {
	use super::*;

	dispatch_entrypoint!(PodTypesInstruction);
}
