//! CPI and account-allocation helpers used by on-chain instruction handlers.
//!
//! These builders wrap common system-program patterns (create, allocate,
//! assign, close) with consistent `ProgramError` behavior and PDA signing.
//! All APIs in this module are designed for on-chain determinism and return
//! `ProgramError` values for caller-side propagation with `?` instead of
//! panicking.
//!
//! Seed-based helpers require deterministic seed ordering and consistent
//! program IDs across derivation and verification.
//!
//! The optional `create-account-allow-prefund` feature uses SIMD-0312's
//! `CreateAccountAllowPrefund` and requires that runtime feature on the target
//! cluster. Default builds retain the legacy creation sequence. The typed
//! `invoke_fresh_with` methods reject pre-funded targets in either mode.

use pinocchio::AccountView;
use pinocchio::Address;
#[cfg(feature = "account-resize")]
use pinocchio::Resize;
use pinocchio::cpi::CpiAccount;
use pinocchio::cpi::Seed;
use pinocchio::cpi::Signer;
use pinocchio::error::ProgramError;
use pinocchio::instruction::InstructionAccount;
use pinocchio::instruction::InstructionView;
use pinocchio::sysvars::Sysvar;
use pinocchio::sysvars::rent::Rent;
use pinocchio_system::instructions::CreateAccount as SystemCreateAccount;
#[cfg(feature = "create-account-allow-prefund")]
use pinocchio_system::instructions::CreateAccountAllowPrefund as SystemCreateAccountAllowPrefund;
#[cfg(feature = "create-account-allow-prefund")]
use pinocchio_system::instructions::Funding;
#[cfg(all(not(feature = "outlined-spines"), feature = "account-resize"))]
use pinocchio_system::instructions::Transfer as SystemTransfer;

use crate::AccountInfoValidation;
use crate::CloseAccountWithRecipient;
#[cfg(all(
	not(feature = "outlined-spines"),
	feature = "account-resize",
	feature = "compact"
))]
use crate::CompactAccountInfoValidation;
use crate::MAX_SEEDS;
use crate::PinaAccount;
#[cfg(all(feature = "account-resize", feature = "compact"))]
use crate::PinaCompactAccount;
#[cfg(all(feature = "account-resize", feature = "compact"))]
use crate::PinaCompactPatch;
#[cfg(all(feature = "account-resize", feature = "compact"))]
use crate::PinaCompactStoredBump;
use crate::PinaPodError;
#[cfg(all(feature = "account-resize", feature = "compact"))]
use crate::PinaProgramError;
use crate::ProgramResult;

const MAX_CPI_SIGNERS: usize = 16;

/// Seed-array capacities for the PDA-creation spine, smallest first.
///
/// The derivation seeds and the target signer's seeds are stack arrays whose
/// every slot must be initialized, and because both arrays escape to syscalls
/// LLVM cannot drop the stores to slots the runtime never reads. The spine
/// therefore picks the smallest capacity that holds the seeds plus the bump.
/// At a call site whose seed count is a compile-time constant — every
/// `#[pda]`-generated seed array — only one capacity survives inlining, so a
/// two-seed PDA carries 4-slot arrays instead of 16-slot ones. Seed counts
/// past the medium capacity fall back to `MAX_SEEDS`.
#[cfg(not(feature = "outlined-spines"))]
const SMALL_SEED_CAPACITY: usize = 4;
#[cfg(any(test, not(feature = "outlined-spines")))]
const MEDIUM_SEED_CAPACITY: usize = 8;
#[cfg(any(test, not(feature = "outlined-spines")))]
const MEDIUM_SEED_VERIFY_SLOTS: usize = MEDIUM_SEED_CAPACITY + 2;
#[cfg(any(test, not(feature = "outlined-spines")))]
const FULL_SEED_VERIFY_SLOTS: usize = MAX_SEEDS + 2;

/// Maximum permitted account data length on Solana (10 MiB), matching
/// `pinocchio::sysvars::rent::Rent::try_minimum_balance`.
#[cfg(feature = "const-rent")]
const MAX_PERMITTED_DATA_LENGTH: u64 = 10 * 1024 * 1024;

/// Return a [`Rent`] configured with Pinocchio's compile-time
/// [`DEFAULT_LAMPORTS_PER_BYTE`](pinocchio::sysvars::rent::DEFAULT_LAMPORTS_PER_BYTE)
/// constant (`6_960` lamports/byte, `ACCOUNT_STORAGE_OVERHEAD = 128`).
///
/// Pass this value to any builder's `invoke_signed_with_rent` method to skip
/// the `sol_get_sysvar` syscall (~100 CU) and let LLVM constant-fold fixed
/// account rent balances into immediate values.
///
/// **Important**: This uses the legacy fixed `6_960` lamports/byte default and
/// does **not** track live cluster rent reductions (such as SIMD-0437, which
/// stepped mainnet down to `5_080` lamports/byte and lowers it further in
/// subsequent steps). Using this helper on a cluster with a lower rent rate
/// overfunds newly created accounts (the excess remains recoverable on close)
/// and can reduce or suppress shrink refunds. When exact cluster rent is
/// required, call `Rent::get()?` once per instruction and pass `&rent` to
/// `invoke_signed_with_rent`.
#[cfg(feature = "const-rent")]
#[inline(always)]
#[allow(unsafe_code)]
pub fn default_rent() -> Rent {
	const {
		assert!(size_of::<Rent>() == size_of::<u64>());
	}
	let bytes = pinocchio::sysvars::rent::DEFAULT_LAMPORTS_PER_BYTE.to_le_bytes();
	// SAFETY: `Rent` is a `#[repr(C)]` wrapper around `u64` (`lamports_per_byte`),
	// verified by the compile-time size assertion above, and `bytes` holds the
	// exact 8-byte little-endian encoding of `DEFAULT_LAMPORTS_PER_BYTE`.
	unsafe { Rent::from_bytes_unchecked(&bytes) }
}

/// Compute the rent-exempt minimum balance in lamports for `space` bytes using
/// Pinocchio's legacy compile-time rent constants (`(128 + space) * 6_960`).
///
/// This does **not** track live cluster rent reductions (such as SIMD-0437);
/// use `Rent::get()?.try_minimum_balance(space)` when exact live cluster rent
/// is required.
///
/// Rejects `space > 10 MiB` (`MAX_PERMITTED_DATA_LENGTH`) with
/// [`ProgramError::InvalidArgument`], matching
/// [`Rent::try_minimum_balance`].
#[cfg(feature = "const-rent")]
#[inline(always)]
pub const fn minimum_balance_const(space: usize) -> Result<u64, ProgramError> {
	let space_u64 = space as u64;
	if space_u64 > MAX_PERMITTED_DATA_LENGTH {
		return Err(ProgramError::InvalidArgument);
	}

	Ok(
		(pinocchio::sysvars::rent::ACCOUNT_STORAGE_OVERHEAD + space_u64)
			* pinocchio::sysvars::rent::DEFAULT_LAMPORTS_PER_BYTE,
	)
}

#[cfg(feature = "outlined-spines")]
#[inline(never)]
fn canonical_pda_bump_outlined(
	account: AccountView,
	seeds: &[&[u8]],
	owner: &Address,
	expected_bump: Option<u8>,
) -> Result<u8, ProgramError> {
	let Some((address, bump)) = crate::try_find_program_address(seeds, owner) else {
		return Err(ProgramError::InvalidSeeds);
	};

	if account.address() != &address || expected_bump.is_some_and(|expected| expected != bump) {
		return Err(ProgramError::InvalidSeeds);
	}

	Ok(bump)
}

#[inline(always)]
fn canonical_pda(
	account: &AccountView,
	seeds: &[&[u8]],
	owner: &Address,
	expected_bump: Option<u8>,
) -> Result<(Address, u8), ProgramError> {
	#[cfg(feature = "outlined-spines")]
	{
		let bump = canonical_pda_bump_outlined(*account, seeds, owner, expected_bump)?;
		Ok((*account.address(), bump))
	}

	#[cfg(not(feature = "outlined-spines"))]
	{
		let Some((address, bump)) = crate::try_find_program_address(seeds, owner) else {
			return Err(ProgramError::InvalidSeeds);
		};

		if account.address() != &address || expected_bump.is_some_and(|expected| expected != bump) {
			return Err(ProgramError::InvalidSeeds);
		}

		Ok((address, bump))
	}
}

/// Object-safe compact-account creation hooks used under `outlined-spines` to
/// erase `<P, T>` from [`CreateCompactProgramAccount`] and
/// [`CreateCompactProgramAccountWithBump`].
#[cfg(all(
	feature = "outlined-spines",
	feature = "account-resize",
	feature = "compact"
))]
trait CompactInitOps {
	fn validate_size(&self, space: usize) -> ProgramResult;
	fn initialize_and_verify(&mut self, data: &mut [u8], bump: u8) -> ProgramResult;
}

#[cfg(all(
	feature = "outlined-spines",
	feature = "account-resize",
	feature = "compact"
))]
struct CompactCreateRequest<'a> {
	account: &'a mut AccountView,
	payer: &'a AccountView,
	owner: &'a Address,
	seeds: &'a [&'a [u8]],
	expected_bump: Option<u8>,
	space: usize,
	rent: Option<&'a Rent>,
}

#[cfg(all(
	feature = "outlined-spines",
	feature = "account-resize",
	feature = "compact"
))]
#[inline(never)]
fn create_compact_program_account_outlined(
	request: &mut CompactCreateRequest<'_>,
	signers: &[Signer<'_, '_>],
	ops: &mut dyn CompactInitOps,
) -> Result<u8, ProgramError> {
	request.account.assert_writable()?;
	request.payer.assert_writable()?;
	ops.validate_size(request.space)?;

	let bump = canonical_pda_bump_outlined(
		*request.account,
		request.seeds,
		request.owner,
		request.expected_bump,
	)?;

	let allocate = AllocateAccountWithNonCanonicalBump {
		account: request.account,
		payer: request.payer,
		space: request.space as u64,
		owner: request.owner,
		seeds: request.seeds,
		bump,
	};
	allocate_account_outlined(&allocate, ALLOC_FLAG_REQUIRE_ZEROED, signers, request.rent)?;

	let mut data = request.account.try_borrow_mut()?;
	ops.initialize_and_verify(&mut data, bump)
		.inspect_err(|_| {
			data.fill(0);
		})?;

	Ok(bump)
}

/// The compact-account fields both compact creation builders carry, once
/// their verification step has proven them.
#[cfg(all(
	not(feature = "outlined-spines"),
	feature = "account-resize",
	feature = "compact"
))]
struct CompactCreationTarget<'account, 'address, 'seeds, 'seed> {
	/// PDA account to allocate and initialize.
	account: &'account mut AccountView,

	/// Funding account that pays the rent-exempt balance.
	payer: &'account AccountView,

	/// Program that owns and derives the PDA.
	owner: &'address Address,

	/// PDA seeds without the bump.
	seeds: &'seeds [&'seed [u8]],

	/// PDA bump already verified against `account`'s address.
	bump: u8,

	/// Initial byte length, bounded by the compact schema.
	space: usize,
}

#[cfg(all(
	not(feature = "outlined-spines"),
	feature = "account-resize",
	feature = "compact"
))]
impl CompactCreationTarget<'_, '_, '_, '_> {
	/// Allocates the zeroed target and commits `patch` into it.
	///
	/// Shared tail of both compact creation builders. A failing initialization
	/// or verification clears the data so the target stays uninitialized.
	/// `verify` runs on the committed bytes inside the same borrow, so a
	/// builder with no post-commit check pays nothing for it once inlined.
	fn allocate_and_initialize<T>(
		&mut self,
		patch: &T::Patch<'_>,
		signers: &[Signer<'_, '_>],
		rent: Option<Rent>,
		verify: impl FnOnce(&[u8]) -> ProgramResult,
	) -> ProgramResult
	where
		T: PinaCompactAccount,
	{
		self.allocate_zeroed(signers, rent)?;
		let mut data = self.account.try_borrow_mut()?;
		let encoded_len = T::__initialize_zeroed(&mut data, patch).inspect_err(|_| {
			data.fill(0);
		})?;
		debug_assert!(encoded_len <= data.len());

		verify(&data).inspect_err(|_| {
			data.fill(0);
		})
	}

	/// Rejects a target that already holds data, then runs the allocate CPI.
	///
	/// Split from [`Self::allocate_and_initialize`] because this half depends
	/// only on runtime values — the account, seeds, bump, and space — so every
	/// monomorphized creation builder shares one copy of it instead of
	/// duplicating the seed marshalling, signer assembly, and rent computation
	/// per account type. The generic half above stays small: patch commit and
	/// verification only.
	fn allocate_zeroed(&mut self, signers: &[Signer<'_, '_>], rent: Option<Rent>) -> ProgramResult {
		if pinocchio::hint::unlikely(!self.account.is_data_empty()) {
			ensure_account_data_zeroed(*self.account)?;
		}

		AllocateAccountWithNonCanonicalBump {
			account: self.account,
			payer: self.payer,
			space: self.space as u64,
			owner: self.owner,
			seeds: self.seeds,
			bump: self.bump,
		}
		.invoke_signed_inner_validated_at_full_capacity::<false>(signers, rent)
	}
}

/// Creates a rent-exempt system account owned by another program.
///
/// Use this builder when both the funding account and new account are regular
/// transaction signers. Use [`CreateProgramAccount`] or
/// [`CreateProgramAccountWithBump`] when the new account is a PDA controlled by
/// the executing program. Rent is loaded through the runtime syscall, so no
/// rent-sysvar account belongs in this builder.
///
/// # Errors
///
/// `invoke` returns errors from rent sysvar access, minimum-balance
/// computation, or the system-program CPI. `invoke_signed` can additionally
/// authorize a PDA funding account or PDA destination with signer seeds.
///
/// # Examples
///
/// ```ignore
/// use pina::CreateAccount;
///
/// // Create a new account with 128 bytes of space owned by `program_id`:
/// CreateAccount {
/// 	from: payer,
/// 	to: new_account,
/// 	space: 128,
/// 	owner: &program_id,
/// }
/// .invoke()?;
/// ```
#[derive(Clone, Copy, Debug)]
#[must_use = "account creation has no effect until invoke or invoke_signed is called"]
pub struct CreateAccount<'account, 'address> {
	/// Funding account that pays the new account's rent-exempt balance.
	pub from: &'account AccountView,

	/// New account to fund, allocate, and assign.
	pub to: &'account AccountView,

	/// Number of account-data bytes to allocate.
	pub space: u64,

	/// Program that will own the new account.
	pub owner: &'address Address,
}

impl CreateAccount<'_, '_> {
	/// Creates the account using transaction-level signatures.
	#[inline(always)]
	pub fn invoke(&self) -> ProgramResult {
		self.invoke_signed(&[])
	}

	/// Creates the account with additional PDA signer seeds.
	///
	/// Use this variant when `from`, `to`, or both are PDAs controlled by the
	/// executing program.
	#[inline(always)]
	pub fn invoke_signed(&self, signers: &[Signer<'_, '_>]) -> ProgramResult {
		let space = usize::try_from(self.space).map_err(|_| ProgramError::InvalidArgument)?;
		self.invoke_signed_inner(signers, None, space)
	}

	/// Creates the account with additional PDA signer seeds and a caller-supplied
	/// [`Rent`] value, avoiding an extra `Rent` sysvar syscall when creating
	/// multiple accounts in one instruction.
	#[inline(always)]
	pub fn invoke_signed_with_rent(&self, signers: &[Signer<'_, '_>], rent: Rent) -> ProgramResult {
		let space = usize::try_from(self.space).map_err(|_| ProgramError::InvalidArgument)?;
		self.invoke_signed_inner(signers, Some(rent), space)
	}

	#[cfg_attr(not(feature = "outlined-spines"), inline(always))]
	#[cfg_attr(feature = "outlined-spines", inline(never))]
	fn invoke_signed_inner(
		&self,
		signers: &[Signer<'_, '_>],
		rent: Option<Rent>,
		space: usize,
	) -> ProgramResult {
		let rent = rent.map_or_else(Rent::get, Ok)?;

		SystemCreateAccount {
			from: self.from,
			to: self.to,
			lamports: rent.try_minimum_balance(space)?,
			space: self.space,
			owner: self.owner,
		}
		.invoke_signed(signers)
	}
}

/// Creates and initializes a PDA-backed account for a [`PinaAccount`] type.
///
/// This builder derives the canonical PDA for `seeds` + `owner`, allocates
/// account storage for `T`, initializes its discriminator, and assigns account
/// ownership to `owner`.
///
/// <!-- {=pinaPdaSeedContract|trim|linePrefix:"/// ":true} -->
/// Seed-based APIs require deterministic seed ordering.
///
/// Program IDs must stay consistent across derivation and verification.
///
/// When a bump is required, prefer canonical bump derivation.
///
/// Use explicit bumps when needed.<!-- {/pinaPdaSeedContract} -->
///
/// # Errors
///
/// Returns `InvalidSeeds` when no valid PDA can be derived, plus any errors
/// from allocation/assignment steps.
///
/// # Examples
///
/// ```ignore
/// // Create a PDA-backed escrow account:
/// let seeds: &[&[u8]] = &[b"escrow", authority.address().as_ref()];
/// let (address, bump) = CreateProgramAccount {
/// 	account: escrow_account,
/// 	payer,
/// 	owner: &program_id,
/// 	seeds,
/// }
/// .invoke::<EscrowState>()?;
///
/// // Store the derived bump during initialization without deriving twice:
/// CreateProgramAccount {
/// 	account: escrow_account,
/// 	payer,
/// 	owner: &program_id,
/// 	seeds,
/// }
/// .invoke_with_bump::<EscrowState>(|state, bump| {
/// 	state.bump = bump;
/// 	Ok(())
/// })?;
/// ```
#[must_use = "account creation has no effect until invoke or invoke_signed is called"]
pub struct CreateProgramAccount<'account, 'address, 'seeds, 'seed> {
	/// PDA account to allocate and initialize.
	pub account: &'account mut AccountView,

	/// Funding account that pays any required rent-exempt balance.
	pub payer: &'account AccountView,

	/// Program that owns the PDA and derives it from `seeds`.
	pub owner: &'address Address,

	/// PDA seeds without the canonical bump.
	pub seeds: &'seeds [&'seed [u8]],
}

impl CreateProgramAccount<'_, '_, '_, '_> {
	/// Creates the account using the canonical PDA bump and the all-zero default
	/// for every field other than the discriminator.
	///
	/// Use [`Self::invoke_with`] when any field requires a nonzero initial value.
	#[inline(always)]
	pub fn invoke<T: PinaAccount>(&mut self) -> Result<(Address, u8), ProgramError> {
		self.invoke_with::<T>(|_| Ok(()))
	}

	/// Creates the account and configures its complete fixed representation in
	/// one validated initialization pass.
	#[inline(always)]
	pub fn invoke_with<T: PinaAccount>(
		&mut self,
		initialize: impl FnOnce(&mut T::Zc) -> Result<(), PinaPodError>,
	) -> Result<(Address, u8), ProgramError> {
		self.invoke_signed_with::<T>(&[], initialize)
	}

	/// Creates the account using the canonical PDA bump and additional signers.
	///
	/// Additional signers are useful when `payer` is another PDA. The target
	/// account's signer is derived and supplied automatically.
	#[inline(always)]
	pub fn invoke_signed<T: PinaAccount>(
		&mut self,
		signers: &[Signer<'_, '_>],
	) -> Result<(Address, u8), ProgramError> {
		self.invoke_signed_with::<T>(signers, |_| Ok(()))
	}

	/// Creates the account with additional PDA signers and configures its
	/// complete fixed representation in one validated initialization pass.
	#[inline(always)]
	pub fn invoke_signed_with<T: PinaAccount>(
		&mut self,
		signers: &[Signer<'_, '_>],
		initialize: impl FnOnce(&mut T::Zc) -> Result<(), PinaPodError>,
	) -> Result<(Address, u8), ProgramError> {
		self.invoke_signed_inner::<false, T, _>(signers, None, |state, _bump| initialize(state))
	}

	/// Creates the account and passes the derived canonical bump to the fixed
	/// account initializer.
	///
	/// Use this method when the account stores its own bump. Pina derives and
	/// validates the address once, then passes the same bump to the initializer
	/// and target signer.
	#[inline(always)]
	pub fn invoke_with_bump<T: PinaAccount>(
		&mut self,
		initialize: impl FnOnce(&mut T::Zc, u8) -> Result<(), PinaPodError>,
	) -> Result<(Address, u8), ProgramError> {
		self.invoke_signed_with_bump::<T>(&[], initialize)
	}

	/// Creates the account with additional PDA signers and passes the derived
	/// canonical bump to the fixed account initializer.
	#[inline(always)]
	pub fn invoke_signed_with_bump<T: PinaAccount>(
		&mut self,
		signers: &[Signer<'_, '_>],
		initialize: impl FnOnce(&mut T::Zc, u8) -> Result<(), PinaPodError>,
	) -> Result<(Address, u8), ProgramError> {
		self.invoke_signed_inner::<false, T, _>(signers, None, initialize)
	}

	/// Creates a fresh account with the canonical bump and rejects a target
	/// that already holds lamports or nonzero data.
	///
	/// Identical to [`Self::invoke_with`] on a zero-lamport target, but the
	/// rejection path compiles out the `CreateAccountAllowPrefund` fallback,
	/// so a program that never funds a PDA before creating it carries less
	/// code. That makes the account cheaper to deploy and is the path to use
	/// when an attacker funding the address first is not a concern, or when
	/// the caller already proved the target fresh. Anyone can send one lamport
	/// to a deterministic PDA and make this path fail; prefer [`Self::invoke_with`]
	/// when the address must still initialize after a transfer.
	#[inline(always)]
	pub fn invoke_fresh_with<T: PinaAccount>(
		&mut self,
		initialize: impl FnOnce(&mut T::Zc) -> Result<(), PinaPodError>,
	) -> Result<(Address, u8), ProgramError> {
		self.invoke_signed_inner::<true, T, _>(&[], None, |state, _bump| initialize(state))
	}

	/// [`Self::invoke_fresh_with`] with additional PDA signers.
	#[inline(always)]
	pub fn invoke_signed_fresh_with<T: PinaAccount>(
		&mut self,
		signers: &[Signer<'_, '_>],
		initialize: impl FnOnce(&mut T::Zc) -> Result<(), PinaPodError>,
	) -> Result<(Address, u8), ProgramError> {
		self.invoke_signed_inner::<true, T, _>(signers, None, |state, _bump| initialize(state))
	}

	/// Creates a fresh account with the canonical bump and passes that bump to
	/// the initializer.
	#[inline(always)]
	pub fn invoke_fresh_with_bump<T: PinaAccount>(
		&mut self,
		initialize: impl FnOnce(&mut T::Zc, u8) -> Result<(), PinaPodError>,
	) -> Result<(Address, u8), ProgramError> {
		self.invoke_signed_inner::<true, T, _>(&[], None, initialize)
	}

	/// [`Self::invoke_fresh_with_bump`] with additional PDA signers.
	#[inline(always)]
	pub fn invoke_signed_fresh_with_bump<T: PinaAccount>(
		&mut self,
		signers: &[Signer<'_, '_>],
		initialize: impl FnOnce(&mut T::Zc, u8) -> Result<(), PinaPodError>,
	) -> Result<(Address, u8), ProgramError> {
		self.invoke_signed_inner::<true, T, _>(signers, None, initialize)
	}

	/// Creates the account with additional PDA signers and a caller-supplied
	/// [`Rent`] value, avoiding an extra `Rent` sysvar syscall when creating
	/// multiple accounts in one instruction.
	#[inline(always)]
	pub fn invoke_signed_with_rent<T: PinaAccount>(
		&mut self,
		signers: &[Signer<'_, '_>],
		rent: Rent,
	) -> Result<(Address, u8), ProgramError> {
		self.invoke_signed_inner::<false, T, _>(signers, Some(rent), |_, _bump| Ok(()))
	}

	/// Creates the account with additional PDA signers, a caller-supplied
	/// [`Rent`] value, and an initializer closure receiving the canonical bump.
	#[inline(always)]
	pub fn invoke_signed_with_rent_and_bump<T: PinaAccount>(
		&mut self,
		signers: &[Signer<'_, '_>],
		rent: Rent,
		initialize: impl FnOnce(&mut T::Zc, u8) -> Result<(), PinaPodError>,
	) -> Result<(Address, u8), ProgramError> {
		self.invoke_signed_inner::<false, T, _>(signers, Some(rent), initialize)
	}

	/// Creates a fresh account (rejecting pre-funded targets) with additional
	/// PDA signers, a caller-supplied [`Rent`] value, and an initializer closure
	/// receiving the canonical bump.
	#[inline(always)]
	pub fn invoke_signed_with_rent_fresh_bump<T: PinaAccount>(
		&mut self,
		signers: &[Signer<'_, '_>],
		rent: Rent,
		initialize: impl FnOnce(&mut T::Zc, u8) -> Result<(), PinaPodError>,
	) -> Result<(Address, u8), ProgramError> {
		self.invoke_signed_inner::<true, T, _>(signers, Some(rent), initialize)
	}

	#[inline(always)]
	fn invoke_signed_inner<const FRESH: bool, T: PinaAccount, F>(
		&mut self,
		signers: &[Signer<'_, '_>],
		rent: Option<Rent>,
		initialize: F,
	) -> Result<(Address, u8), ProgramError>
	where
		F: FnOnce(&mut T::Zc, u8) -> Result<(), PinaPodError>,
	{
		let (address, bump) = canonical_pda(self.account, self.seeds, self.owner, None)?;

		CreateProgramAccountWithBump {
			account: self.account,
			payer: self.payer,
			owner: self.owner,
			seeds: self.seeds,
			bump,
		}
		.invoke_signed_inner_validated::<FRESH, T, _>(signers, rent, |state| {
			initialize(state, bump)
		})?;

		Ok((address, bump))
	}
}

/// Creates a PDA-backed program account using a caller-provided canonical
/// `bump` and initializes `T`'s discriminator.
///
/// Prefer [`CreateProgramAccount`] when you want canonical bump derivation.
/// Use this builder when the bump is instruction data. The builder derives the
/// canonical address once and rejects a supplied bump that does not match it.
///
/// <!-- {=pinaPdaSeedContract|trim|linePrefix:"/// ":true} -->
/// Seed-based APIs require deterministic seed ordering.
///
/// Program IDs must stay consistent across derivation and verification.
///
/// When a bump is required, prefer canonical bump derivation.
///
/// Use explicit bumps when needed.<!-- {/pinaPdaSeedContract} -->
///
/// # Errors
///
/// Returns `InvalidSeeds` when `bump` is not canonical or `account` does not
/// match the canonical address, and `AccountAlreadyInitialized` when the
/// target storage is not zeroed. It also returns allocation and system-program
/// CPI errors from the checked creation path.
///
/// # Examples
///
/// ```ignore
/// // Create a PDA-backed account when you already know the bump:
/// let seeds: &[&[u8]] = &[b"escrow", authority.address().as_ref()];
/// CreateProgramAccountWithBump {
/// 	account: escrow_account,
/// 	payer,
/// 	owner: &program_id,
/// 	seeds,
/// 	bump,
/// }
/// .invoke::<EscrowState>()?;
/// ```
#[must_use = "account creation has no effect until invoke or invoke_signed is called"]
pub struct CreateProgramAccountWithBump<'account, 'address, 'seeds, 'seed> {
	/// PDA account to allocate and initialize.
	pub account: &'account mut AccountView,

	/// Funding account that pays any required rent-exempt balance.
	pub payer: &'account AccountView,

	/// Program that owns the PDA and derives it from `seeds` and `bump`.
	pub owner: &'address Address,

	/// PDA seeds without the bump.
	pub seeds: &'seeds [&'seed [u8]],

	/// PDA bump to validate and append to `seeds`.
	pub bump: u8,
}

impl CreateProgramAccountWithBump<'_, '_, '_, '_> {
	/// Creates the account using the supplied canonical bump and the all-zero
	/// default for every field other than the discriminator.
	///
	/// Use [`Self::invoke_with`] when any field requires a nonzero initial value.
	#[inline(always)]
	pub fn invoke<T: PinaAccount>(&mut self) -> ProgramResult {
		self.invoke_with::<T>(|_| Ok(()))
	}

	/// Creates the account and configures its complete fixed representation in
	/// one validated initialization pass.
	#[inline(always)]
	pub fn invoke_with<T: PinaAccount>(
		&mut self,
		initialize: impl FnOnce(&mut T::Zc) -> Result<(), PinaPodError>,
	) -> ProgramResult {
		self.invoke_signed_with::<T>(&[], initialize)
	}

	/// Creates the account with additional PDA signers and writes `T`'s
	/// discriminator.
	///
	/// The target account signer is derived and supplied automatically.
	#[inline(always)]
	pub fn invoke_signed<T: PinaAccount>(&mut self, signers: &[Signer<'_, '_>]) -> ProgramResult {
		self.invoke_signed_with::<T>(signers, |_| Ok(()))
	}

	/// Creates the account with additional PDA signers and configures its
	/// complete fixed representation in one validated initialization pass.
	#[inline(always)]
	pub fn invoke_signed_with<T: PinaAccount>(
		&mut self,
		signers: &[Signer<'_, '_>],
		initialize: impl FnOnce(&mut T::Zc) -> Result<(), PinaPodError>,
	) -> ProgramResult {
		self.invoke_signed_inner::<false, T, _>(signers, None, initialize)
	}

	/// Creates a fresh account with the supplied canonical bump and rejects a
	/// target that already holds lamports or nonzero data.
	///
	/// The rejection path compiles out the `CreateAccountAllowPrefund`
	/// fallback, so this is the smaller path for a program that never funds a
	/// PDA before creating it. See [`CreateProgramAccount::invoke_fresh_with`].
	#[inline(always)]
	pub fn invoke_fresh_with<T: PinaAccount>(
		&mut self,
		initialize: impl FnOnce(&mut T::Zc) -> Result<(), PinaPodError>,
	) -> ProgramResult {
		self.invoke_signed_inner::<true, T, _>(&[], None, initialize)
	}

	/// [`Self::invoke_fresh_with`] with additional PDA signers.
	#[inline(always)]
	pub fn invoke_signed_fresh_with<T: PinaAccount>(
		&mut self,
		signers: &[Signer<'_, '_>],
		initialize: impl FnOnce(&mut T::Zc) -> Result<(), PinaPodError>,
	) -> ProgramResult {
		self.invoke_signed_inner::<true, T, _>(signers, None, initialize)
	}

	/// Creates the account with additional PDA signers and a caller-supplied
	/// [`Rent`] value, avoiding an extra `Rent` sysvar syscall when creating
	/// multiple accounts in one instruction.
	#[inline(always)]
	pub fn invoke_signed_with_rent<T: PinaAccount>(
		&mut self,
		signers: &[Signer<'_, '_>],
		rent: Rent,
	) -> ProgramResult {
		self.invoke_signed_inner::<false, T, _>(signers, Some(rent), |_| Ok(()))
	}

	/// Creates the account with additional PDA signers, a caller-supplied
	/// [`Rent`] value, and an initializer closure.
	#[inline(always)]
	pub fn invoke_signed_with_rent_with<T: PinaAccount>(
		&mut self,
		signers: &[Signer<'_, '_>],
		rent: Rent,
		initialize: impl FnOnce(&mut T::Zc) -> Result<(), PinaPodError>,
	) -> ProgramResult {
		self.invoke_signed_inner::<false, T, _>(signers, Some(rent), initialize)
	}

	#[inline(always)]
	fn invoke_signed_inner<const FRESH: bool, T: PinaAccount, F>(
		&mut self,
		signers: &[Signer<'_, '_>],
		rent: Option<Rent>,
		initialize: F,
	) -> ProgramResult
	where
		F: FnOnce(&mut T::Zc) -> Result<(), PinaPodError>,
	{
		canonical_pda(self.account, self.seeds, self.owner, Some(self.bump))?;
		self.invoke_signed_inner_validated::<FRESH, T, _>(signers, rent, initialize)
	}

	#[inline(always)]
	// Same `[..len + 1]` rationale as `invoke_signed_inner` above.
	#[allow(clippy::range_plus_one)]
	fn invoke_signed_inner_validated<const FRESH: bool, T: PinaAccount, F>(
		&mut self,
		signers: &[Signer<'_, '_>],
		rent: Option<Rent>,
		initialize: F,
	) -> ProgramResult
	where
		F: FnOnce(&mut T::Zc) -> Result<(), PinaPodError>,
	{
		PdaCreationTarget {
			account: &mut *self.account,
			payer: self.payer,
			owner: self.owner,
			seeds: self.seeds,
			bump: self.bump,
		}
		.allocate_and_initialize::<FRESH, T, _>(
			BumpVerification::Proven,
			signers,
			rent,
			initialize,
		)
	}
}

/// Creates a PDA-backed program account at the address a caller-supplied bump
/// derives, without proving that the bump is canonical, and initializes `T`'s
/// discriminator.
///
/// This is the cheap sibling of [`CreateProgramAccountWithBump`]. It checks
/// one derivation instead of searching for the highest valid bump, which is
/// cheaper for programs accepting an explicit bump. Use it whenever several
/// addresses for one seed namespace cannot cause harm — a per-authority
/// counter, an escrow whose seeds already bind the parties.
///
/// Prefer [`CreateProgramAccountWithBump`] when the program, a CPI target, or
/// an indexer derives the canonical address from `seeds` alone: a non-canonical
/// bump creates a second valid address that canonical derivation will not
/// find. Prefer [`CreateProgramAccount`] to derive the bump on-chain instead
/// of accepting it from instruction data.
///
/// <!-- {=pinaPdaSeedContract|trim|linePrefix:"/// ":true} -->
/// Seed-based APIs require deterministic seed ordering.
///
/// Program IDs must stay consistent across derivation and verification.
///
/// When a bump is required, prefer canonical bump derivation.
///
/// Use explicit bumps when needed.<!-- {/pinaPdaSeedContract} -->
///
/// # Errors
///
/// Returns `AccountAlreadyInitialized` when the target storage is not zeroed,
/// and returns allocation and system-program CPI errors from the checked
/// creation path.
///
/// When `account` is already a transaction signer, when extra `signers` are
/// supplied, or on non-SBF host targets, a mismatched `bump` returns
/// `Err(InvalidSeeds)` before CPI. On Solana SBF when `account` is not yet a
/// signer and no extra signers are passed, the runtime verifies PDA signer
/// derivation inside `sol_invoke_signed_c` and aborts execution for a
/// mismatched or on-curve bump rather than returning a catchable
/// `Err(InvalidSeeds)`. To recover and continue in the same instruction, call
/// [`crate::create_program_address`] with the seeds **including the bump**
/// before invoking this builder. This optional pre-CPI check costs additional
/// compute units. See [`AllocateAccountWithNonCanonicalBump`] for an example.
///
/// # Examples
///
/// ```ignore
/// // Create a PDA-backed account from an instruction-supplied bump:
/// let seeds: &[&[u8]] = &[b"counter", authority.address().as_ref()];
/// CreateProgramAccountWithUncheckedBump {
/// 	account: counter_account,
/// 	payer,
/// 	owner: &program_id,
/// 	seeds,
/// 	bump,
/// }
/// .invoke::<CounterState>()?;
/// ```
#[must_use = "account creation has no effect until invoke or invoke_signed is called"]
pub struct CreateProgramAccountWithUncheckedBump<'account, 'address, 'seeds, 'seed> {
	/// PDA account to allocate and initialize.
	pub account: &'account mut AccountView,

	/// Funding account that pays any required rent-exempt balance.
	pub payer: &'account AccountView,

	/// Program that owns the PDA and derives it from `seeds` and `bump`.
	pub owner: &'address Address,

	/// PDA seeds without the bump.
	pub seeds: &'seeds [&'seed [u8]],

	/// PDA bump to check against `account`'s address and append to `seeds`.
	pub bump: u8,
}

impl CreateProgramAccountWithUncheckedBump<'_, '_, '_, '_> {
	/// Creates the account at the supplied bump's address and the all-zero
	/// default for every field other than the discriminator.
	///
	/// Use [`Self::invoke_with`] when any field requires a nonzero initial value.
	#[inline(always)]
	pub fn invoke<T: PinaAccount>(&mut self) -> ProgramResult {
		self.invoke_with::<T>(|_| Ok(()))
	}

	/// Creates the account and configures its complete fixed representation in
	/// one validated initialization pass.
	#[inline(always)]
	pub fn invoke_with<T: PinaAccount>(
		&mut self,
		initialize: impl FnOnce(&mut T::Zc) -> Result<(), PinaPodError>,
	) -> ProgramResult {
		self.invoke_signed_with::<T>(&[], initialize)
	}

	/// Creates the account with additional PDA signers and writes `T`'s
	/// discriminator.
	///
	/// The target account signer is derived and supplied automatically.
	#[inline(always)]
	pub fn invoke_signed<T: PinaAccount>(&mut self, signers: &[Signer<'_, '_>]) -> ProgramResult {
		self.invoke_signed_with::<T>(signers, |_| Ok(()))
	}

	/// Creates the account with additional PDA signers and configures its
	/// complete fixed representation in one validated initialization pass.
	#[inline(always)]
	pub fn invoke_signed_with<T: PinaAccount>(
		&mut self,
		signers: &[Signer<'_, '_>],
		initialize: impl FnOnce(&mut T::Zc) -> Result<(), PinaPodError>,
	) -> ProgramResult {
		self.invoke_signed_inner::<false, T, _>(signers, None, initialize)
	}

	/// Creates a fresh account at the supplied bump and rejects a target that
	/// already holds lamports or nonzero data.
	///
	/// The rejection path compiles out the `CreateAccountAllowPrefund`
	/// fallback, so this is the smaller path for a program that never funds a
	/// PDA before creating it. See [`CreateProgramAccount::invoke_fresh_with`].
	#[inline(always)]
	pub fn invoke_fresh_with<T: PinaAccount>(
		&mut self,
		initialize: impl FnOnce(&mut T::Zc) -> Result<(), PinaPodError>,
	) -> ProgramResult {
		self.invoke_signed_inner::<true, T, _>(&[], None, initialize)
	}

	/// [`Self::invoke_fresh_with`] with additional PDA signers.
	#[inline(always)]
	pub fn invoke_signed_fresh_with<T: PinaAccount>(
		&mut self,
		signers: &[Signer<'_, '_>],
		initialize: impl FnOnce(&mut T::Zc) -> Result<(), PinaPodError>,
	) -> ProgramResult {
		self.invoke_signed_inner::<true, T, _>(signers, None, initialize)
	}

	/// Creates the account with additional PDA signers and a caller-supplied
	/// [`Rent`] value, avoiding an extra `Rent` sysvar syscall when creating
	/// multiple accounts in one instruction.
	#[inline(always)]
	pub fn invoke_signed_with_rent<T: PinaAccount>(
		&mut self,
		signers: &[Signer<'_, '_>],
		rent: Rent,
	) -> ProgramResult {
		self.invoke_signed_inner::<false, T, _>(signers, Some(rent), |_| Ok(()))
	}

	/// Creates the account with additional PDA signers, a caller-supplied
	/// [`Rent`] value, and an initializer closure.
	#[inline(always)]
	pub fn invoke_signed_with_rent_with<T: PinaAccount>(
		&mut self,
		signers: &[Signer<'_, '_>],
		rent: Rent,
		initialize: impl FnOnce(&mut T::Zc) -> Result<(), PinaPodError>,
	) -> ProgramResult {
		self.invoke_signed_inner::<false, T, _>(signers, Some(rent), initialize)
	}

	#[inline(always)]
	fn invoke_signed_inner<const FRESH: bool, T: PinaAccount, F>(
		&mut self,
		signers: &[Signer<'_, '_>],
		rent: Option<Rent>,
		initialize: F,
	) -> ProgramResult
	where
		F: FnOnce(&mut T::Zc) -> Result<(), PinaPodError>,
	{
		// One derivation inside the allocate path is this builder's whole
		// verification, so nothing proves the bump before it.
		PdaCreationTarget {
			account: &mut *self.account,
			payer: self.payer,
			owner: self.owner,
			seeds: self.seeds,
			bump: self.bump,
		}
		.allocate_and_initialize::<FRESH, T, _>(
			BumpVerification::DeriveAndCheck,
			signers,
			rent,
			initialize,
		)
	}
}

/// How a creation builder proved that `seeds` plus `bump` describe `account`.
#[derive(Copy, Clone)]
enum BumpVerification {
	/// A canonical search or explicit assertion already proved the bump.
	Proven,
	/// Derive the address from `seeds` plus `bump` and reject a mismatch;
	/// this is the unchecked builder's whole verification.
	DeriveAndCheck,
}

/// The account fields both PDA creation builders carry, once their
/// verification step has proven them.
struct PdaCreationTarget<'account, 'address, 'seeds, 'seed> {
	/// PDA account to allocate and initialize.
	account: &'account mut AccountView,

	/// Funding account that pays any required rent-exempt balance.
	payer: &'account AccountView,

	/// Program that owns the PDA and derives it from `seeds` and `bump`.
	owner: &'address Address,

	/// PDA seeds without the bump.
	seeds: &'seeds [&'seed [u8]],

	/// PDA bump already verified against `account`'s address.
	bump: u8,
}

impl PdaCreationTarget<'_, '_, '_, '_> {
	/// Allocates the PDA and writes `T`'s discriminator.
	///
	/// Each builder establishes that its fields describe one PDA its own way —
	/// [`canonical_pda`] by searching for the highest valid bump,
	/// [`BumpVerification::DeriveAndCheck`] by checking a single derivation —
	/// and this performs the checked allocate plus initialization.
	#[inline(always)]
	fn allocate_and_initialize<const FRESH: bool, T: PinaAccount, F>(
		&mut self,
		verification: BumpVerification,
		signers: &[Signer<'_, '_>],
		rent: Option<Rent>,
		initialize: F,
	) -> ProgramResult
	where
		F: FnOnce(&mut T::Zc) -> Result<(), PinaPodError>,
	{
		#[cfg(feature = "outlined-spines")]
		{
			let verify_pda = matches!(verification, BumpVerification::DeriveAndCheck);
			let flags = ALLOC_FLAG_REQUIRE_ZEROED
				| u8::from(FRESH)
				| if verify_pda {
					ALLOC_FLAG_VERIFY_PDA | ALLOC_FLAG_RUNTIME_VERIFIES_PDA
				} else {
					0
				};
			let mut init = Some(initialize);
			let mut init_bytes = |bytes: &mut [u8]| -> ProgramResult {
				init.take().map_or(Ok(()), |f| {
					<T as PinaAccount>::__initialize_zeroed(bytes, f).map(|_| ())
				})
			};
			self.allocate_and_initialize_outlined(
				flags,
				size_of::<T::Zc>() as u64,
				signers,
				rent.as_ref(),
				&mut init_bytes,
			)
		}

		#[cfg(not(feature = "outlined-spines"))]
		{
			self.allocate::<FRESH>(verification, size_of::<T::Zc>() as u64, signers, rent)?;

			let mut data = self.account.try_borrow_mut()?;
			<T as PinaAccount>::__initialize_zeroed(&mut data, initialize)?;

			Ok(())
		}
	}

	/// Type-erased PDA allocation and initialization spine used when
	/// `outlined-spines` is enabled.
	#[cfg(feature = "outlined-spines")]
	#[inline(never)]
	fn allocate_and_initialize_outlined(
		&mut self,
		flags: u8,
		space: u64,
		signers: &[Signer<'_, '_>],
		rent: Option<&Rent>,
		init: &mut dyn FnMut(&mut [u8]) -> ProgramResult,
	) -> ProgramResult {
		let allocate = AllocateAccountWithNonCanonicalBump {
			account: self.account,
			payer: self.payer,
			space,
			owner: self.owner,
			seeds: self.seeds,
			bump: self.bump,
		};
		allocate_account_outlined(&allocate, flags, signers, rent)?;

		let mut data = self.account.try_borrow_mut()?;
		init(&mut data)
	}

	/// Rejects a target that already holds data, then runs the allocate CPI.
	///
	/// Split from [`Self::allocate_and_initialize`] for the same reason as
	/// `CompactCreationTarget::allocate_zeroed`: this half depends only on
	/// runtime values, so every monomorphized creation builder shares one
	/// copy of the seed marshalling, signer assembly, and rent computation
	/// instead of duplicating them per account type. Only the byte length —
	/// `size_of::<T::Zc>()` — crosses the boundary, computed by the generic
	/// half above.
	///
	/// `inline(always)` keeps this textually shared but call-site-inlined:
	/// outlining it as a real call measured +80 CU on the counter benchmark's
	/// `initialize`, and single-instantiation programs have no duplicate to
	/// collapse, so the call boundary only costs.
	#[cfg(not(feature = "outlined-spines"))]
	#[inline(always)]
	fn allocate<const FRESH: bool>(
		&mut self,
		verification: BumpVerification,
		space: u64,
		signers: &[Signer<'_, '_>],
		rent: Option<Rent>,
	) -> ProgramResult {
		if pinocchio::hint::unlikely(!self.account.is_data_empty()) {
			ensure_account_data_zeroed(*self.account)?;
		}

		let allocate = AllocateAccountWithNonCanonicalBump {
			account: self.account,
			payer: self.payer,
			space,
			owner: self.owner,
			seeds: self.seeds,
			bump: self.bump,
		};
		match verification {
			BumpVerification::Proven => {
				allocate.invoke_signed_inner_validated::<FRESH>(signers, rent)?;
			}
			BumpVerification::DeriveAndCheck => {
				allocate.invoke_signed_inner::<FRESH, true>(signers, rent)?;
			}
		}

		Ok(())
	}
}

/// Creates and initializes a variable-length PDA-backed account.
///
/// This builder derives the canonical bump. Pass a patch directly to
/// [`Self::invoke`] when the patch does not need it, or use
/// [`Self::invoke_with_bump`] to construct a patch that stores the derived bump.
///
/// Pina rejects a target whose storage holds any nonzero byte with
/// `AccountAlreadyInitialized`, and clears the new account data if
/// initialization fails. With the `validation` feature, the generated account
/// boundary runs application validation and clears the data before returning
/// its error.
#[cfg(all(feature = "account-resize", feature = "compact"))]
#[must_use = "account creation has no effect until invoke or invoke_signed is called"]
pub struct CreateCompactProgramAccount<'account, 'address, 'seeds, 'seed> {
	/// PDA account to allocate and initialize.
	pub account: &'account mut AccountView,
	/// Funding account that pays the rent-exempt balance.
	pub payer: &'account AccountView,
	/// Program that owns and derives the PDA.
	pub owner: &'address Address,
	/// PDA seeds without the canonical bump.
	pub seeds: &'seeds [&'seed [u8]],
	/// Initial byte length, bounded by the compact schema.
	pub space: usize,
}

#[cfg(all(feature = "account-resize", feature = "compact"))]
impl CreateCompactProgramAccount<'_, '_, '_, '_> {
	/// Creates the compact account using its canonical PDA bump and the provided
	/// initialization patch.
	pub fn invoke<T>(
		&mut self,
		patch: impl PinaCompactPatch<T>,
	) -> Result<(Address, u8), ProgramError>
	where
		T: PinaCompactAccount,
	{
		self.invoke_signed::<T>(&[], patch)
	}

	/// Creates the compact account with additional payer signer seeds and the
	/// provided initialization patch.
	pub fn invoke_signed<T>(
		&mut self,
		signers: &[Signer<'_, '_>],
		patch: impl PinaCompactPatch<T>,
	) -> Result<(Address, u8), ProgramError>
	where
		T: PinaCompactAccount,
	{
		self.invoke_signed_inner::<T, _>(signers, None, |_bump| patch)
	}

	/// Creates the compact account and passes the derived canonical bump to the
	/// patch factory.
	///
	/// Use this method when the compact account stores its own bump. Pina
	/// derives and validates the address once, then passes the same bump to the
	/// patch and target signer.
	pub fn invoke_with_bump<T, P>(
		&mut self,
		patch: impl FnOnce(u8) -> P,
	) -> Result<(Address, u8), ProgramError>
	where
		T: PinaCompactAccount,
		P: PinaCompactPatch<T>,
	{
		self.invoke_signed_with_bump::<T, P>(&[], patch)
	}

	/// Creates the compact account with additional payer signer seeds and passes
	/// the derived canonical bump to the patch factory.
	pub fn invoke_signed_with_bump<T, P>(
		&mut self,
		signers: &[Signer<'_, '_>],
		patch: impl FnOnce(u8) -> P,
	) -> Result<(Address, u8), ProgramError>
	where
		T: PinaCompactAccount,
		P: PinaCompactPatch<T>,
	{
		self.invoke_signed_inner::<T, _>(signers, None, patch)
	}

	/// Creates the compact account with additional payer signer seeds and a
	/// caller-supplied [`Rent`] value, passing the canonical bump to the patch
	/// factory.
	pub fn invoke_signed_with_rent<T, P>(
		&mut self,
		signers: &[Signer<'_, '_>],
		rent: Rent,
		patch: impl FnOnce(u8) -> P,
	) -> Result<(Address, u8), ProgramError>
	where
		T: PinaCompactAccount,
		P: PinaCompactPatch<T>,
	{
		self.invoke_signed_inner::<T, _>(signers, Some(rent), patch)
	}

	#[cfg_attr(feature = "outlined-spines", inline(always))]
	fn invoke_signed_inner<T, P>(
		&mut self,
		signers: &[Signer<'_, '_>],
		rent: Option<Rent>,
		patch: impl FnOnce(u8) -> P,
	) -> Result<(Address, u8), ProgramError>
	where
		T: PinaCompactAccount,
		P: PinaCompactPatch<T>,
	{
		#[cfg(feature = "outlined-spines")]
		{
			struct CompactCreateFactoryOps<T, F> {
				patch_factory: Option<F>,
				_marker: core::marker::PhantomData<fn() -> T>,
			}

			impl<T, P, F> CompactInitOps for CompactCreateFactoryOps<T, F>
			where
				T: PinaCompactAccount,
				P: PinaCompactPatch<T>,
				F: FnOnce(u8) -> P,
			{
				fn validate_size(&self, space: usize) -> ProgramResult {
					T::validate_size(space)
				}

				fn initialize_and_verify(&mut self, data: &mut [u8], bump: u8) -> ProgramResult {
					self.patch_factory.take().map_or(Ok(()), |factory| {
						let patch = factory(bump);
						let encoded_len = T::__initialize_zeroed(data, patch.as_pina_patch())?;
						debug_assert!(encoded_len <= data.len());
						Ok(())
					})
				}
			}

			let mut ops = CompactCreateFactoryOps::<T, _> {
				patch_factory: Some(patch),
				_marker: core::marker::PhantomData,
			};
			let mut request = CompactCreateRequest {
				account: self.account,
				payer: self.payer,
				owner: self.owner,
				seeds: self.seeds,
				expected_bump: None,
				space: self.space,
				rent: rent.as_ref(),
			};
			let bump = create_compact_program_account_outlined(&mut request, signers, &mut ops)?;
			Ok((*self.account.address(), bump))
		}

		#[cfg(not(feature = "outlined-spines"))]
		{
			self.account.assert_writable()?;
			self.payer.assert_writable()?;
			T::validate_size(self.space)?;

			let (address, bump) = canonical_pda(self.account, self.seeds, self.owner, None)?;
			let patch = patch(bump);

			CompactCreationTarget {
				account: self.account,
				payer: self.payer,
				owner: self.owner,
				seeds: self.seeds,
				bump,
				space: self.space,
			}
			.allocate_and_initialize::<T>(patch.as_pina_patch(), signers, rent, |_| Ok(()))?;

			Ok((address, bump))
		}
	}
}

/// Creates a variable-length PDA-backed account using an explicit canonical
/// bump.
///
/// The builder derives the canonical PDA once and rejects a supplied bump that
/// does not match it.
///
/// The patch must store the same bump. After committing the patch, the builder
/// reads `T`'s declared bump field back and returns
/// [`PinaProgramError::StoredBumpMismatch`] when it disagrees, clearing the
/// account data: an account whose stored bump differs from its address's
/// canonical bump can never be loaded through the canonical stored-bump
/// loaders, so creating one would strand its rent. `T` declares the field
/// through `#[pda(bump = ...)]`, which generates the
/// [`PinaCompactStoredBump`] implementation this check requires.
/// [`CreateCompactProgramAccount::invoke_with_bump`] threads
/// the derived bump into a patch factory, which keeps the two connected by
/// construction.
///
/// Pina rejects a target whose storage holds any nonzero byte with
/// `AccountAlreadyInitialized`, and clears the new account data if
/// initialization fails. With the `validation` feature, the generated account
/// boundary runs application validation and clears the data before returning
/// its error.
#[cfg(all(feature = "account-resize", feature = "compact"))]
#[must_use = "account creation has no effect until invoke or invoke_signed is called"]
pub struct CreateCompactProgramAccountWithBump<'account, 'address, 'seeds, 'seed, P> {
	/// PDA account to allocate and initialize.
	pub account: &'account mut AccountView,
	/// Funding account that pays the rent-exempt balance.
	pub payer: &'account AccountView,
	/// Program that owns and derives the PDA.
	pub owner: &'address Address,
	/// PDA seeds without the bump.
	pub seeds: &'seeds [&'seed [u8]],
	/// PDA bump to validate and append to `seeds`.
	pub bump: u8,
	/// Complete initial values for the compact account.
	pub patch: P,
	/// Initial byte length, bounded by the compact schema.
	pub space: usize,
}

#[cfg(all(feature = "account-resize", feature = "compact"))]
impl<P> CreateCompactProgramAccountWithBump<'_, '_, '_, '_, P> {
	/// Creates and initializes the compact account.
	pub fn invoke<T>(&mut self) -> ProgramResult
	where
		T: PinaCompactStoredBump,
		P: PinaCompactPatch<T>,
	{
		self.invoke_signed::<T>(&[])
	}

	/// Creates and initializes the compact account with extra payer signers.
	pub fn invoke_signed<T>(&mut self, signers: &[Signer<'_, '_>]) -> ProgramResult
	where
		T: PinaCompactStoredBump,
		P: PinaCompactPatch<T>,
	{
		self.invoke_signed_inner::<T>(signers, None)
	}

	#[cfg_attr(feature = "outlined-spines", inline(always))]
	fn invoke_signed_inner<T>(
		&mut self,
		signers: &[Signer<'_, '_>],
		rent: Option<Rent>,
	) -> ProgramResult
	where
		T: PinaCompactStoredBump,
		P: PinaCompactPatch<T>,
	{
		#[cfg(feature = "outlined-spines")]
		{
			struct CompactCreateWithBumpOps<'a, T, P> {
				patch: &'a P,
				_marker: core::marker::PhantomData<fn() -> T>,
			}

			impl<T, P> CompactInitOps for CompactCreateWithBumpOps<'_, T, P>
			where
				T: PinaCompactStoredBump,
				P: PinaCompactPatch<T>,
			{
				fn validate_size(&self, space: usize) -> ProgramResult {
					T::validate_size(space)
				}

				fn initialize_and_verify(&mut self, data: &mut [u8], bump: u8) -> ProgramResult {
					let encoded_len = T::__initialize_zeroed(data, self.patch.as_pina_patch())?;
					debug_assert!(encoded_len <= data.len());
					if T::stored_bump(data) == Ok(bump) {
						Ok(())
					} else {
						Err(PinaProgramError::StoredBumpMismatch.into())
					}
				}
			}

			let mut ops = CompactCreateWithBumpOps::<T, P> {
				patch: &self.patch,
				_marker: core::marker::PhantomData,
			};
			let mut request = CompactCreateRequest {
				account: self.account,
				payer: self.payer,
				owner: self.owner,
				seeds: self.seeds,
				expected_bump: Some(self.bump),
				space: self.space,
				rent: rent.as_ref(),
			};
			create_compact_program_account_outlined(&mut request, signers, &mut ops)?;
			Ok(())
		}

		#[cfg(not(feature = "outlined-spines"))]
		{
			self.account.assert_writable()?;
			self.payer.assert_writable()?;
			T::validate_size(self.space)?;
			canonical_pda(self.account, self.seeds, self.owner, Some(self.bump))?;
			self.invoke_signed_inner_validated::<T>(signers, rent)
		}
	}

	/// Creates and initializes the compact account with extra payer signers and
	/// a caller-supplied [`Rent`] value.
	pub fn invoke_signed_with_rent<T>(
		&mut self,
		signers: &[Signer<'_, '_>],
		rent: Rent,
	) -> ProgramResult
	where
		T: PinaCompactStoredBump,
		P: PinaCompactPatch<T>,
	{
		self.invoke_signed_inner::<T>(signers, Some(rent))
	}

	#[cfg(not(feature = "outlined-spines"))]
	fn invoke_signed_inner_validated<T>(
		&mut self,
		signers: &[Signer<'_, '_>],
		rent: Option<Rent>,
	) -> ProgramResult
	where
		T: PinaCompactStoredBump,
		P: PinaCompactPatch<T>,
	{
		// The patch's stored bump is an independent value with no compile-time
		// link to the bump this builder validated. An account that stores a
		// different bump sits at the canonical address but can only be loaded
		// through the bump it actually holds, so creation refuses to leave one
		// behind and clears the data like any other failed initialization.
		let bump = self.bump;
		CompactCreationTarget {
			account: self.account,
			payer: self.payer,
			owner: self.owner,
			seeds: self.seeds,
			bump: self.bump,
			space: self.space,
		}
		.allocate_and_initialize::<T>(self.patch.as_pina_patch(), signers, rent, |data| {
			if T::stored_bump(data) == Ok(bump) {
				Ok(())
			} else {
				Err(PinaProgramError::StoredBumpMismatch.into())
			}
		})
	}
}

/// Allocates space for a new program account, returning the derived `address`
/// and the canonical `bump`.
///
/// This is the lower-level allocator used by [`CreateProgramAccount`] for
/// cases where caller code wants manual discriminator/data initialization.
///
/// <!-- {=pinaPdaSeedContract|trim|linePrefix:"/// ":true} -->
/// Seed-based APIs require deterministic seed ordering.
///
/// Program IDs must stay consistent across derivation and verification.
///
/// When a bump is required, prefer canonical bump derivation.
///
/// Use explicit bumps when needed.<!-- {/pinaPdaSeedContract} -->
///
/// # Errors
///
/// Returns `InvalidSeeds` when no canonical PDA can be derived, plus any
/// allocation errors surfaced by [`AllocateAccountWithNonCanonicalBump`].
///
/// # Examples
///
/// ```ignore
/// // Allocate raw space for manual initialization:
/// let seeds: &[&[u8]] = &[b"vault"];
/// let (address, bump) = AllocateAccount {
/// 	account: vault_account,
/// 	payer,
/// 	space: 64,
/// 	owner: &program_id,
/// 	seeds,
/// }
/// .invoke()?;
/// ```
#[derive(Clone, Copy, Debug)]
#[must_use = "account allocation has no effect until invoke or invoke_signed is called"]
pub struct AllocateAccount<'account, 'address, 'seeds, 'seed> {
	/// PDA account to allocate and assign.
	pub account: &'account AccountView,

	/// Funding account that pays any required rent-exempt balance.
	pub payer: &'account AccountView,

	/// Number of account-data bytes to allocate.
	pub space: u64,

	/// Program that owns the PDA and derives it from `seeds`.
	pub owner: &'address Address,

	/// PDA seeds without the canonical bump.
	pub seeds: &'seeds [&'seed [u8]],
}

impl AllocateAccount<'_, '_, '_, '_> {
	/// Allocates the account using the canonical PDA bump.
	#[inline(always)]
	pub fn invoke(&self) -> Result<(Address, u8), ProgramError> {
		self.invoke_signed(&[])
	}

	/// Allocates the account using the canonical PDA bump and additional
	/// signers.
	///
	/// Additional signers are useful when `payer` is another PDA. The target
	/// account's signer is derived and supplied automatically.
	#[inline(always)]
	pub fn invoke_signed(&self, signers: &[Signer<'_, '_>]) -> Result<(Address, u8), ProgramError> {
		self.invoke_signed_inner(signers, None)
	}

	/// Allocates the account using the canonical PDA bump, additional signers,
	/// and a caller-supplied [`Rent`] value.
	#[inline(always)]
	pub fn invoke_signed_with_rent(
		&self,
		signers: &[Signer<'_, '_>],
		rent: Rent,
	) -> Result<(Address, u8), ProgramError> {
		self.invoke_signed_inner(signers, Some(rent))
	}

	#[cfg_attr(not(feature = "outlined-spines"), inline(always))]
	#[cfg_attr(feature = "outlined-spines", inline(never))]
	fn invoke_signed_inner(
		&self,
		signers: &[Signer<'_, '_>],
		rent: Option<Rent>,
	) -> Result<(Address, u8), ProgramError> {
		let (address, bump) = canonical_pda(self.account, self.seeds, self.owner, None)?;

		AllocateAccountWithNonCanonicalBump {
			account: self.account,
			payer: self.payer,
			space: self.space,
			owner: self.owner,
			seeds: self.seeds,
			bump,
		}
		.invoke_signed_inner_validated::<false>(signers, rent)?;

		Ok((address, bump))
	}
}

/// Appends a single-byte bump seed to the provided seeds array, returning
/// a fixed-size `[Seed; MAX_SEEDS]` suitable for PDA signing.
///
/// # Errors
///
/// Returns `ProgramError::InvalidSeeds` if `seeds.len() >= MAX_SEEDS`.
///
/// <!-- {=pinaPdaSeedContract|trim|linePrefix:"/// ":true} -->
/// Seed-based APIs require deterministic seed ordering.
///
/// Program IDs must stay consistent across derivation and verification.
///
/// When a bump is required, prefer canonical bump derivation.
///
/// Use explicit bumps when needed.<!-- {/pinaPdaSeedContract} -->
///
/// # Examples
///
/// ```ignore
/// let escrow_seeds = EscrowState::seeds(&maker, seed).with_bump(bump);
/// let escrow_signer = escrow_seeds.to_signer();
/// let signers = [escrow_signer.as_signer()];
/// ```
///
/// For untyped seed slices, use this lower-level helper directly:
///
/// ```ignore
/// let seeds: &[&[u8]] = &[b"escrow", authority.address().as_ref()];
/// let bump_bytes = [bump];
/// let combined = combine_seeds_with_bump(seeds, &bump_bytes)?;
/// let signer = Signer::from(&combined[..=seeds.len()]);
/// ```
pub fn combine_seeds_with_bump<'a>(
	seeds: &[&'a [u8]],
	bump: &'a [u8; 1],
) -> Result<[Seed<'a>; MAX_SEEDS], ProgramError> {
	if seeds.len() >= MAX_SEEDS {
		return Err(ProgramError::InvalidSeeds);
	}

	// Create our backing storage on the stack, initialized with empty seeds.
	let mut storage: [Seed<'a>; MAX_SEEDS] = core::array::from_fn(|_| Seed::from(&[] as &[u8]));

	for (i, seed) in seeds.iter().enumerate() {
		storage[i] = Seed::from(*seed);
	}

	let seeds_len = seeds.len();
	storage[seeds_len] = Seed::from(bump.as_slice());

	Ok(storage)
}

/// Stack-backed PDA signer seeds for Pinocchio CPI calls.
///
/// Pinocchio's [`Signer`] borrows a seed array. This type owns that fixed-size
/// array so generated PDA helpers can return one compact value, and callers can
/// pass [`PdaSigner::as_signer`] into `invoke_signed` APIs without manually
/// assembling temporary seed storage.
#[derive(Clone, Debug)]
#[must_use]
pub struct PdaSigner<'a, const SEEDS: usize> {
	seeds: [Seed<'a>; SEEDS],
}

impl<'a, const SEEDS: usize> PdaSigner<'a, SEEDS> {
	/// Build a PDA signer from byte-slice seeds.
	#[inline(always)]
	pub fn from_slices(seeds: [&'a [u8]; SEEDS]) -> Self {
		Self {
			seeds: seeds.map(Seed::from),
		}
	}

	/// Build a PDA signer from Pinocchio seed values.
	#[inline(always)]
	pub const fn from_seed_array(seeds: [Seed<'a>; SEEDS]) -> Self {
		Self { seeds }
	}

	/// Return the owned seed array.
	#[inline(always)]
	pub const fn as_seeds(&self) -> &[Seed<'a>; SEEDS] {
		&self.seeds
	}

	/// Borrow these seeds as a Pinocchio CPI signer.
	#[inline(always)]
	pub fn as_signer(&self) -> Signer<'a, '_> {
		Signer::from(&self.seeds)
	}
}

impl<'a, const SEEDS: usize> From<[Seed<'a>; SEEDS]> for PdaSigner<'a, SEEDS> {
	#[inline(always)]
	fn from(seeds: [Seed<'a>; SEEDS]) -> Self {
		Self::from_seed_array(seeds)
	}
}

impl<'a, const SEEDS: usize> From<[&'a [u8]; SEEDS]> for PdaSigner<'a, SEEDS> {
	#[inline(always)]
	fn from(seeds: [&'a [u8]; SEEDS]) -> Self {
		Self::from_slices(seeds)
	}
}

/// Allocates a PDA account with a caller-provided bump that may be
/// noncanonical.
///
/// Prefer [`AllocateAccount`] for new account namespaces. This lower-level
/// escape hatch exists for protocols that already use a valid noncanonical PDA
/// address. It verifies the exact address derived from `seeds` and `bump`, but
/// it does not enforce namespace uniqueness through canonical bump selection.
///
/// Default builds use `CreateAccount` for an empty target and transfer,
/// allocate, and assign a pre-funded target. The optional
/// `create-account-allow-prefund` feature replaces both sequences with one
/// SIMD-0312 CPI and requires that runtime feature on the cluster. The system
/// program rejects existing data allocation or a non-system owner in either mode.
///
/// <!-- {=pinaPdaSeedContract|trim|linePrefix:"/// ":true} -->
/// Seed-based APIs require deterministic seed ordering.
///
/// Program IDs must stay consistent across derivation and verification.
///
/// When a bump is required, prefer canonical bump derivation.
///
/// Use explicit bumps when needed.<!-- {/pinaPdaSeedContract} -->
///
/// # Errors
///
/// Returns seed-validation errors, rent sysvar access errors, and any
/// system-program CPI failure.
/// `invoke_signed` returns `InvalidArgument` when 16 additional
/// signers would exceed the runtime's 16-signer limit after adding the target
/// PDA signer.
///
/// An on-curve address matching the seed hash passes the local address check,
/// but the runtime aborts execution when deriving the CPI signer. The caller
/// cannot catch that abort as a `ProgramError`. If the instruction must recover
/// from an invalid bump, preflight it with [`crate::create_program_address`]
/// before calling `invoke` or `invoke_signed`:
///
/// ```
/// use pina::Address;
/// use pina::ProgramError;
/// use pina::create_program_address;
///
/// // Include the bump in the seed slice, exactly as invoke_signed will.
/// fn recoverable_address(
/// 	seeds_with_bump: &[&[u8]],
/// 	owner: &Address,
/// ) -> Result<Option<Address>, ProgramError> {
/// 	match create_program_address(seeds_with_bump, owner) {
/// 		Ok(address) => Ok(Some(address)),
/// 		Err(ProgramError::InvalidSeeds) => Ok(None),
/// 		Err(error) => Err(error),
/// 	}
/// }
/// ```
///
/// `Ok(None)` lets the instruction choose another path without invoking an
/// allocation CPI. The preflight adds a curve check; callers that propagate
/// creation failures can keep the cheaper default path. Address mismatches
/// and oversized seeds still return a catchable `InvalidSeeds` locally.
///
/// # Examples
///
/// ```ignore
/// let seeds: &[&[u8]] = &[b"vault"];
/// AllocateAccountWithNonCanonicalBump {
/// 	account: vault_account,
/// 	payer,
/// 	space: 64,
/// 	owner: &program_id,
/// 	seeds,
/// 	bump,
/// }
/// .invoke()?;
/// ```
#[derive(Clone, Copy, Debug)]
#[must_use = "account allocation has no effect until invoke or invoke_signed is called"]
pub struct AllocateAccountWithNonCanonicalBump<'account, 'address, 'seeds, 'seed> {
	/// PDA account to allocate and assign.
	pub account: &'account AccountView,

	/// Funding account that pays any required rent-exempt balance.
	pub payer: &'account AccountView,

	/// Number of account-data bytes to allocate.
	pub space: u64,

	/// Program that owns the PDA and derives it from `seeds` and `bump`.
	pub owner: &'address Address,

	/// PDA seeds without the bump.
	pub seeds: &'seeds [&'seed [u8]],

	/// PDA bump to validate and append to `seeds`.
	pub bump: u8,
}

impl AllocateAccountWithNonCanonicalBump<'_, '_, '_, '_> {
	/// Allocates the account with its derived PDA signer.
	#[inline(always)]
	pub fn invoke(&self) -> ProgramResult {
		self.invoke_signed(&[])
	}

	/// Allocates the account with its derived PDA signer and additional signers.
	///
	/// The target account's signer is always included automatically. Pass only
	/// other signers required by the CPI, such as seeds for a PDA payer.
	#[inline(always)]
	pub fn invoke_signed(&self, signers: &[Signer<'_, '_>]) -> ProgramResult {
		self.invoke_signed_inner::<false, false>(signers, None)
	}

	/// Allocates the account with its derived PDA signer, additional signers,
	/// and a caller-supplied [`Rent`] value.
	#[inline(always)]
	pub fn invoke_signed_with_rent(&self, signers: &[Signer<'_, '_>], rent: Rent) -> ProgramResult {
		self.invoke_signed_inner::<false, false>(signers, Some(rent))
	}

	#[inline(always)]
	fn invoke_signed_inner<const FRESH: bool, const RUNTIME_VERIFIES_PDA: bool>(
		&self,
		signers: &[Signer<'_, '_>],
		rent: Option<Rent>,
	) -> ProgramResult {
		#[cfg(feature = "outlined-spines")]
		{
			let flags =
				ALLOC_FLAG_VERIFY_PDA | u8::from(FRESH) | (u8::from(RUNTIME_VERIFIES_PDA) << 2);
			allocate_account_outlined(self, flags, signers, rent.as_ref())
		}

		#[cfg(not(feature = "outlined-spines"))]
		{
			if signers.len() >= MAX_CPI_SIGNERS {
				return Err(ProgramError::InvalidArgument);
			}

			if self.seeds.len() >= MAX_SEEDS {
				return Err(ProgramError::InvalidSeeds);
			}

			if self.seeds.len() < SMALL_SEED_CAPACITY {
				self.allocate_with_seed_capacity::<
					FRESH,
					true,
					RUNTIME_VERIFIES_PDA,
					SMALL_SEED_CAPACITY,
					SMALL_SEED_CAPACITY,
				>(signers, rent)
			} else if self.seeds.len() < MEDIUM_SEED_CAPACITY {
				self.allocate_with_seed_capacity::<
					FRESH,
					true,
					RUNTIME_VERIFIES_PDA,
					MEDIUM_SEED_CAPACITY,
					MEDIUM_SEED_VERIFY_SLOTS,
				>(signers, rent)
			} else {
				self.allocate_with_seed_capacity::<
					FRESH,
					true,
					RUNTIME_VERIFIES_PDA,
					MAX_SEEDS,
					FULL_SEED_VERIFY_SLOTS,
				>(signers, rent)
			}
		}
	}

	#[inline(always)]
	fn invoke_signed_inner_validated<const FRESH: bool>(
		&self,
		signers: &[Signer<'_, '_>],
		rent: Option<Rent>,
	) -> ProgramResult {
		#[cfg(feature = "outlined-spines")]
		{
			allocate_account_outlined(self, u8::from(FRESH), signers, rent.as_ref())
		}

		#[cfg(not(feature = "outlined-spines"))]
		{
			if signers.len() >= MAX_CPI_SIGNERS {
				return Err(ProgramError::InvalidArgument);
			}

			if self.seeds.len() >= MAX_SEEDS {
				return Err(ProgramError::InvalidSeeds);
			}

			if self.seeds.len() < SMALL_SEED_CAPACITY {
				self.allocate_with_seed_capacity::<
					FRESH,
					false,
					false,
					SMALL_SEED_CAPACITY,
					SMALL_SEED_CAPACITY,
				>(signers, rent)
			} else if self.seeds.len() < MEDIUM_SEED_CAPACITY {
				self.allocate_with_seed_capacity::<
					FRESH,
					false,
					false,
					MEDIUM_SEED_CAPACITY,
					MEDIUM_SEED_CAPACITY,
				>(signers, rent)
			} else {
				self.allocate_with_seed_capacity::<FRESH, false, false, MAX_SEEDS, MAX_SEEDS>(
					signers, rent,
				)
			}
		}
	}

	/// [`Self::invoke_signed_inner_validated`] at the full seed capacity, for
	/// an outlined creation path shared by callers with different seed
	/// counts.
	///
	/// Picking a capacity from a runtime seed count keeps every capacity's
	/// copy of the CPI sequence, so a shared path such as
	/// `CompactCreationTarget::allocate_zeroed` carries one full-capacity copy
	/// instead of three.
	// Only the compact creation path calls it; tests reach it under every
	// feature set.
	#[cfg(any(
		test,
		all(
			not(feature = "outlined-spines"),
			feature = "account-resize",
			feature = "compact"
		)
	))]
	#[inline(always)]
	fn invoke_signed_inner_validated_at_full_capacity<const FRESH: bool>(
		&self,
		signers: &[Signer<'_, '_>],
		rent: Option<Rent>,
	) -> ProgramResult {
		#[cfg(feature = "outlined-spines")]
		{
			allocate_account_outlined(self, u8::from(FRESH), signers, rent.as_ref())
		}

		#[cfg(not(feature = "outlined-spines"))]
		{
			if signers.len() >= MAX_CPI_SIGNERS {
				return Err(ProgramError::InvalidArgument);
			}

			if self.seeds.len() >= MAX_SEEDS {
				return Err(ProgramError::InvalidSeeds);
			}

			self.allocate_with_seed_capacity::<FRESH, false, false, MAX_SEEDS, MAX_SEEDS>(
				signers, rent,
			)
		}
	}

	/// Optionally verifies that `seeds` and `bump` hash to the target address
	/// (`VERIFY_PDA`), then allocates the target signing for it with `seeds`
	/// plus `bump`.
	///
	/// The caller guarantees `seeds.len() < CAPACITY`,
	/// `SEED_SLOTS >= CAPACITY + 2` when `VERIFY_PDA` is true (else
	/// `SEED_SLOTS >= CAPACITY`), and `signers.len() < MAX_CPI_SIGNERS`.
	///
	/// When `RUNTIME_VERIFIES_PDA` is true on Solana SBF, `signers` is empty,
	/// and `self.account` is not already marked as a signer (the normal on-chain
	/// [`CreateProgramAccountWithUncheckedBump`] path, which writes account data
	/// immediately after allocation so the SVM enforces
	/// `owner == executing_program_id`), the System Program CPI
	/// (`CreateAccount` / `CreateAccountAllowPrefund` / `Allocate` + `Assign`)
	/// requires `target_signer` to derive `self.account.address()` off-curve
	/// under the executing program ID, eliminating a redundant pre-CPI
	/// `sol_sha256` syscall. If `self.account.is_signer()` is already true
	/// (e.g. an attacker-signed keypair, re-entrant CPI, or test fixture),
	/// execution falls back to pre-CPI PDA hash verification so non-PDA signers
	/// are still rejected with `InvalidSeeds`.
	///
	/// `FRESH` selects the zero-lamport path: it rejects a target that already
	/// holds lamports and creates a fresh one with a single `CreateAccount`
	/// call. The permissive path uses `CreateAccountAllowPrefund` for both
	/// account states, so `FRESH` compiles that instruction out.
	#[inline(always)]
	#[allow(unsafe_code)]
	fn allocate_with_seed_capacity<
		const FRESH: bool,
		const VERIFY_PDA: bool,
		const RUNTIME_VERIFIES_PDA: bool,
		const CAPACITY: usize,
		const SEED_SLOTS: usize,
	>(
		&self,
		signers: &[Signer<'_, '_>],
		rent: Option<Rent>,
	) -> ProgramResult {
		const {
			assert!(SEED_SLOTS >= CAPACITY);
			#[cfg(not(feature = "outlined-spines"))]
			assert!(!VERIFY_PDA || CAPACITY == SMALL_SEED_CAPACITY || SEED_SLOTS >= CAPACITY + 2);
		}

		let seeds_len = self.seeds.len();
		let bump_array = [self.bump];
		#[cfg(not(feature = "outlined-spines"))]
		let is_small_capacity = CAPACITY == SMALL_SEED_CAPACITY;

		#[cfg(all(
			not(feature = "outlined-spines"),
			any(target_os = "solana", target_arch = "bpf")
		))]
		let runtime_verifies = crate::pda_sbf::runtime_verifies_pda(
			VERIFY_PDA,
			RUNTIME_VERIFIES_PDA,
			signers,
			self.account,
		);
		#[cfg(all(
			not(feature = "outlined-spines"),
			not(any(target_os = "solana", target_arch = "bpf"))
		))]
		let runtime_verifies = false;

		#[cfg(not(feature = "outlined-spines"))]
		if VERIFY_PDA && !runtime_verifies && is_small_capacity {
			let matches = match self.seeds {
				[] => crate::is_derived_address(self.account.address(), &[], self.bump, self.owner),
				[s0] => {
					crate::is_derived_address(self.account.address(), &[*s0], self.bump, self.owner)
				}
				[s0, s1] => {
					crate::is_derived_address(
						self.account.address(),
						&[*s0, *s1],
						self.bump,
						self.owner,
					)
				}
				[s0, s1, s2, ..] => {
					crate::is_derived_address(
						self.account.address(),
						&[*s0, *s1, *s2],
						self.bump,
						self.owner,
					)
				}
			};
			if pinocchio::hint::unlikely(!matches) {
				return Err(ProgramError::InvalidSeeds);
			}
		}

		#[cfg(all(
			not(feature = "outlined-spines"),
			not(any(target_os = "solana", target_arch = "bpf"))
		))]
		if VERIFY_PDA && !is_small_capacity {
			let mut hash_inputs: [&[u8]; SEED_SLOTS] = [&[]; SEED_SLOTS];
			if !crate::pda::hashes_to_program_address(
				self.account.address(),
				self.seeds,
				&bump_array,
				self.owner,
				&mut hash_inputs,
			) {
				return Err(ProgramError::InvalidSeeds);
			}
		}

		let mut target_seeds = [const { core::mem::MaybeUninit::<Seed<'_>>::uninit() }; SEED_SLOTS];
		let mut seed_index = 0;
		while seed_index < seeds_len {
			let seed = self.seeds[seed_index];
			#[cfg(all(
				not(feature = "outlined-spines"),
				any(target_os = "solana", target_arch = "bpf")
			))]
			crate::pda_sbf::check_seed_len_sbf(
				VERIFY_PDA,
				runtime_verifies,
				is_small_capacity,
				seed,
			)?;
			target_seeds[seed_index].write(Seed::from(seed));
			seed_index += 1;
		}
		target_seeds[seeds_len].write(Seed::from(bump_array.as_slice()));

		#[cfg(all(
			not(feature = "outlined-spines"),
			any(target_os = "solana", target_arch = "bpf")
		))]
		// SAFETY: slots `0..=seeds_len` were initialized above, and
		// `seeds_len < CAPACITY <= SEED_SLOTS - 2` whenever verification runs.
		unsafe {
			crate::pda_sbf::verify_non_small_seeds_sbf(
				VERIFY_PDA,
				runtime_verifies,
				is_small_capacity,
				&mut target_seeds,
				seeds_len,
				self.owner,
				self.account.address(),
			)?;
		}

		// SAFETY: slots `0..=seeds_len` were initialized above, and
		// `seeds_len < CAPACITY <= SEED_SLOTS`.
		let target_signer_seeds = unsafe {
			core::slice::from_raw_parts(target_seeds.as_ptr().cast::<Seed<'_>>(), seeds_len + 1)
		};
		let target_signer = Signer::from(target_signer_seeds);

		// Without extra signers the target's signer is the whole list, so the
		// 16-slot array only exists on the path that needs it.
		let mut extended_signers =
			[const { core::mem::MaybeUninit::<Signer<'_, '_>>::uninit() }; MAX_CPI_SIGNERS];
		let all_signers = if signers.is_empty() {
			core::slice::from_ref(&target_signer)
		} else {
			extended_signers[0].write(target_signer.clone());
			let mut signer_index = 0;
			while signer_index < signers.len() {
				extended_signers[signer_index + 1].write(signers[signer_index].clone());
				signer_index += 1;
			}
			// SAFETY: slots `0..=signers.len()` were initialized above, and the
			// caller guarantees `signers.len() < MAX_CPI_SIGNERS`.
			unsafe {
				core::slice::from_raw_parts(
					extended_signers.as_ptr().cast::<Signer<'_, '_>>(),
					signers.len() + 1,
				)
			}
		};

		let space = usize::try_from(self.space).map_err(|_| ProgramError::InvalidArgument)?;
		#[cfg(not(feature = "outlined-spines"))]
		if FRESH && self.account.lamports() != 0 {
			return Err(ProgramError::AccountAlreadyInitialized);
		}

		let min_balance = if let Some(rent) = rent {
			rent.try_minimum_balance(space)?
		} else {
			Rent::get()?.try_minimum_balance(space)?
		};
		#[cfg(any(
			not(feature = "outlined-spines"),
			feature = "create-account-allow-prefund"
		))]
		if FRESH {
			return self.create_account(all_signers, min_balance);
		}

		#[cfg(not(feature = "create-account-allow-prefund"))]
		{
			self.create_legacy_account(all_signers, min_balance)
		}

		#[cfg(feature = "create-account-allow-prefund")]
		{
			let target = PrefundTarget {
				account: *self.account,
				payer: *self.payer,
				owner: self.owner,
				space: self.space,
			};
			create_account_allow_prefund(&target, all_signers, min_balance)
		}
	}

	/// Creates a zero-lamport or pre-funded target using the legacy System
	/// Program instruction sequence (`CreateAccount` when zero-lamport, else
	/// optional `Transfer` + `Allocate` + `Assign`).
	#[cfg(any(test, not(feature = "create-account-allow-prefund")))]
	#[inline(always)]
	fn create_legacy_account(
		&self,
		all_signers: &[Signer<'_, '_>],
		min_balance: u64,
	) -> ProgramResult {
		let ok = if pinocchio::hint::likely(self.account.lamports() == 0) {
			invoke_system_create_account_ok(
				*self.payer,
				*self.account,
				min_balance,
				self.space,
				self.owner,
				all_signers,
			)
		} else {
			let target = PrefundTarget {
				account: *self.account,
				payer: *self.payer,
				owner: self.owner,
				space: self.space,
			};
			create_prefunded_account(&target, all_signers, min_balance)
		};
		if pinocchio::hint::likely(ok) {
			Ok(())
		} else {
			Err(ProgramError::AccountBorrowFailed)
		}
	}

	/// Creates a zero-lamport target with one `CreateAccount` call.
	///
	/// The `FRESH` path uses this instruction independently of Cargo features.
	#[cfg(any(
		not(feature = "outlined-spines"),
		feature = "create-account-allow-prefund"
	))]
	#[inline(always)]
	fn create_account(&self, all_signers: &[Signer<'_, '_>], lamports: u64) -> ProgramResult {
		invoke_system_create_account(
			self.payer,
			self.account,
			lamports,
			self.space,
			self.owner,
			all_signers,
		)
	}
}

#[cfg(feature = "outlined-spines")]
const ALLOC_FLAG_FRESH: u8 = 1 << 0;
#[cfg(feature = "outlined-spines")]
const ALLOC_FLAG_VERIFY_PDA: u8 = 1 << 1;
#[cfg(feature = "outlined-spines")]
const ALLOC_FLAG_RUNTIME_VERIFIES_PDA: u8 = 1 << 2;
#[cfg(feature = "outlined-spines")]
const ALLOC_FLAG_REQUIRE_ZEROED: u8 = 1 << 3;

/// Shared non-generic PDA allocation spine instantiated once at `MAX_SEEDS`
/// when `outlined-spines` is enabled.
///
/// Packs all four mode flags into `flags` and passes `rent` by reference so
/// all arguments fit in five SBF registers (`r1..r5`). Unchecked-bump PDA
/// verification reuses [`crate::pda::verify_stored_bump_pda_outlined`] instead
/// of duplicating a second SHA-256 kernel inside the allocation spine.
#[cfg(feature = "outlined-spines")]
#[inline(never)]
fn allocate_account_outlined(
	target: &AllocateAccountWithNonCanonicalBump<'_, '_, '_, '_>,
	flags: u8,
	signers: &[Signer<'_, '_>],
	rent: Option<&Rent>,
) -> ProgramResult {
	if (flags & ALLOC_FLAG_REQUIRE_ZEROED) != 0
		&& pinocchio::hint::unlikely(!target.account.is_data_empty())
	{
		ensure_account_data_zeroed(*target.account)?;
	}

	if signers.len() >= MAX_CPI_SIGNERS {
		return Err(ProgramError::InvalidArgument);
	}

	if target.seeds.len() >= MAX_SEEDS {
		return Err(ProgramError::InvalidSeeds);
	}

	if (flags & ALLOC_FLAG_VERIFY_PDA) != 0 {
		#[cfg(any(target_os = "solana", target_arch = "bpf"))]
		if !crate::pda_sbf::runtime_verifies_pda(
			true,
			(flags & ALLOC_FLAG_RUNTIME_VERIFIES_PDA) != 0,
			signers,
			target.account,
		) {
			crate::pda::verify_stored_bump_pda_outlined(
				target.account.address(),
				target.seeds,
				target.bump,
				target.owner,
			)?;
		}

		#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
		crate::pda::verify_stored_bump_pda_outlined(
			target.account.address(),
			target.seeds,
			target.bump,
			target.owner,
		)?;
	}

	let fresh = (flags & ALLOC_FLAG_FRESH) != 0;
	if fresh && target.account.lamports() != 0 {
		return Err(ProgramError::AccountAlreadyInitialized);
	}

	#[cfg(feature = "create-account-allow-prefund")]
	if fresh {
		return target.allocate_with_seed_capacity::<true, false, false, MAX_SEEDS, MAX_SEEDS>(
			signers,
			rent.copied(),
		);
	}

	target.allocate_with_seed_capacity::<false, false, false, MAX_SEEDS, MAX_SEEDS>(
		signers,
		rent.copied(),
	)
}

#[cfg(any(test, feature = "create-account-allow-prefund"))]
#[inline(always)]
const fn prefund_shortfall(min_balance: u64, current_lamports: u64) -> Option<u64> {
	if min_balance > current_lamports {
		Some(min_balance - current_lamports)
	} else {
		None
	}
}

/// Rejects an account that already contains non-zero data bytes.
///
/// Freshly created accounts have `data_len() == 0`, so this check only runs
/// when a caller passes a pre-allocated account. Keeping the scan out of line
/// avoids duplicating the borrow and byte loop across every creation site.
#[cold]
#[inline(never)]
fn ensure_account_data_zeroed(account: AccountView) -> ProgramResult {
	if account.try_borrow()?.iter().any(|byte| *byte != 0) {
		return Err(ProgramError::AccountAlreadyInitialized);
	}

	Ok(())
}

#[inline(always)]
const fn pack_cpi_lens(data_len: u64, signers_len: usize) -> u64 {
	data_len | ((signers_len as u64) << 8)
}

#[inline(always)]
#[allow(unsafe_code)]
fn invoke_system_create_account_ok(
	from: AccountView,
	to: AccountView,
	lamports: u64,
	space: u64,
	owner: &Address,
	signers: &[Signer<'_, '_>],
) -> bool {
	let mut data = core::mem::MaybeUninit::<[u8; 52]>::uninit();
	let dst = data.as_mut_ptr().cast::<u8>();
	let lens = pack_cpi_lens(52, signers.len());
	// SAFETY: Every byte in `0..52` is initialized before `invoke_system_cpi`
	// reads `data_len = 52` bytes from `dst`, and `to.account_ptr()` is a valid
	// non-null `RuntimeAccount` pointer.
	unsafe {
		core::ptr::copy_nonoverlapping(0_u32.to_le_bytes().as_ptr(), dst, 4);
		core::ptr::copy_nonoverlapping(lamports.to_le_bytes().as_ptr(), dst.add(4), 8);
		core::ptr::copy_nonoverlapping(space.to_le_bytes().as_ptr(), dst.add(12), 8);
		core::ptr::copy_nonoverlapping(owner.as_ref().as_ptr(), dst.add(20), crate::ADDRESS_BYTES);
		invoke_system_cpi(from, to.account_ptr(), dst, signers.as_ptr(), lens)
	}
}

#[cfg(any(
	not(feature = "outlined-spines"),
	feature = "create-account-allow-prefund"
))]
#[inline(always)]
fn invoke_system_create_account(
	from: &AccountView,
	to: &AccountView,
	lamports: u64,
	space: u64,
	owner: &Address,
	signers: &[Signer<'_, '_>],
) -> ProgramResult {
	if pinocchio::hint::likely(invoke_system_create_account_ok(
		*from, *to, lamports, space, owner, signers,
	)) {
		Ok(())
	} else {
		Err(ProgramError::AccountBorrowFailed)
	}
}

#[cfg_attr(not(feature = "outlined-spines"), inline(always))]
#[cfg_attr(feature = "outlined-spines", inline(never))]
#[allow(unsafe_code)]
pub(crate) fn invoke_system_transfer(
	from: &AccountView,
	to: &AccountView,
	lamports: u64,
	signers: &[Signer<'_, '_>],
) -> ProgramResult {
	let mut data = core::mem::MaybeUninit::<[u8; 12]>::uninit();
	let dst = data.as_mut_ptr().cast::<u8>();
	let lens = pack_cpi_lens(12, signers.len());
	// SAFETY: Every byte in `0..12` is initialized before `invoke_system_cpi`
	// reads `data_len = 12` bytes from `dst`, and `to.account_ptr()` is a valid
	// non-null `RuntimeAccount` pointer.
	let ok = unsafe {
		core::ptr::copy_nonoverlapping(2_u32.to_le_bytes().as_ptr(), dst, 4);
		core::ptr::copy_nonoverlapping(lamports.to_le_bytes().as_ptr(), dst.add(4), 8);
		invoke_system_cpi(*from, to.account_ptr(), dst, signers.as_ptr(), lens)
	};

	if pinocchio::hint::likely(ok) {
		Ok(())
	} else {
		Err(ProgramError::AccountBorrowFailed)
	}
}

/// Invokes a 1-account (`Allocate`, `Assign`) or 2-account (`CreateAccount`
/// when `data_len == 52`, `Transfer` when `data_len == 12`) System Program
/// CPI after verifying every participating account is unborrowed.
///
/// Packs `data_len` (low 8 bits, `<= 52`) and `signers_len` (upper bits) into
/// `lens` and passes the optional second account as a nullable
/// `*mut RuntimeAccount` so all 5 arguments fit in SBF registers `r1..r5` with
/// zero stack-spilled arguments and zero caller-side `AccountView` stack spills.
///
/// Returns `true` on success and `false` when a participating account is
/// currently borrowed (`ProgramError::AccountBorrowFailed`).
///
/// # Safety
///
/// `to_ptr` must be either null or a valid `RuntimeAccount` pointer from an
/// `AccountView`, `data_ptr` must be valid for reads of `(lens & 0xFF)` bytes,
/// and `signers_ptr` must be valid for reads of `(lens >> 8)` [`Signer`]
/// entries.
#[inline(never)]
#[allow(unsafe_code)]
unsafe fn invoke_system_cpi(
	from: AccountView,
	to_ptr: *const pinocchio::account::RuntimeAccount,
	data_ptr: *const u8,
	signers_ptr: *const Signer<'_, '_>,
	lens: u64,
) -> bool {
	if pinocchio::hint::unlikely(from.is_borrowed()) {
		return false;
	}

	let data_len = (lens & 0xff) as usize;
	let signers_len = (lens >> 8) as usize;

	let mut instruction_accounts =
		[const { core::mem::MaybeUninit::<InstructionAccount>::uninit() }; 2];
	let mut accounts = [const { core::mem::MaybeUninit::<CpiAccount>::uninit() }; 2];
	instruction_accounts[0].write(InstructionAccount::writable_signer(from.address()));
	CpiAccount::init_from_account_view(&from, &mut accounts[0]);

	let to_view;
	let count = if to_ptr.is_null() {
		1
	} else {
		// SAFETY: Caller guarantees non-null `to_ptr` came from a valid `AccountView`.
		to_view = unsafe { AccountView::new_unchecked(to_ptr.cast_mut()) };
		if pinocchio::hint::unlikely(to_view.is_borrowed()) {
			return false;
		}
		instruction_accounts[1].write(if data_len == 52 {
			InstructionAccount::writable_signer(to_view.address())
		} else {
			InstructionAccount::writable(to_view.address())
		});
		CpiAccount::init_from_account_view(&to_view, &mut accounts[1]);
		2
	};

	// SAFETY: Slots `0..count` in both `instruction_accounts` and `accounts`
	// were initialized above from unborrowed `AccountView`s and match 1:1;
	// caller upholds the validity of `data_ptr[..data_len]` and
	// `signers_ptr[..signers_len]`.
	unsafe {
		let data = core::slice::from_raw_parts(data_ptr, data_len);
		let signers = core::slice::from_raw_parts(signers_ptr, signers_len);
		let instruction = InstructionView {
			program_id: &pinocchio_system::ID,
			accounts: core::slice::from_raw_parts(
				instruction_accounts.as_ptr().cast::<InstructionAccount>(),
				count,
			),
			data,
		};
		pinocchio::cpi::invoke_signed_unchecked(
			&instruction,
			core::slice::from_raw_parts(accounts.as_ptr().cast::<CpiAccount>(), count),
			signers,
		);
	}

	true
}

struct PrefundTarget<'a> {
	account: AccountView,
	payer: AccountView,
	owner: &'a Address,
	space: u64,
}

/// Funds (if needed), allocates, and assigns a system account in one
/// SIMD-0312 `CreateAccountAllowPrefund` CPI.
#[cfg(feature = "create-account-allow-prefund")]
fn create_account_allow_prefund(
	target: &PrefundTarget<'_>,
	signers: &[Signer<'_, '_>],
	min_balance: u64,
) -> ProgramResult {
	let current_lamports = target.account.lamports();
	let funding = prefund_shortfall(min_balance, current_lamports).map(|lamports| {
		Funding {
			from: &target.payer,
			lamports,
		}
	});

	SystemCreateAccountAllowPrefund {
		to: &target.account,
		space: target.space,
		owner: target.owner,
		funding,
	}
	.invoke_signed(signers)
}

/// Funds (if needed), allocates, and assigns a pre-funded system account using
/// the legacy three-instruction System Program sequence.
///
/// Outlined with `#[cold] #[inline(never)]` and passed `&PrefundTarget`
/// constructed only on the cold `lamports != 0` branch so normal zero-lamport
/// creation never spills `AllocateAccountWithNonCanonicalBump` onto the stack.
#[cfg(any(test, not(feature = "create-account-allow-prefund")))]
#[cold]
#[inline(never)]
#[allow(unsafe_code)]
fn create_prefunded_account(
	target: &PrefundTarget<'_>,
	signers: &[Signer<'_, '_>],
	min_balance: u64,
) -> bool {
	let shortfall = min_balance.saturating_sub(target.account.lamports());

	if shortfall > 0
		&& invoke_system_transfer(&target.payer, &target.account, shortfall, signers).is_err()
	{
		return false;
	}

	// System Program `Allocate` (discriminator = 8u32, 12 bytes) and `Assign`
	// (discriminator = 1u32, 36 bytes) both take a single `[WRITE, SIGNER]`
	// account and reuse `invoke_system_cpi`.
	let mut data = core::mem::MaybeUninit::<[u8; 36]>::uninit();
	let dst = data.as_mut_ptr().cast::<u8>();
	// SAFETY: `0..12` is initialized for `Allocate`, then `0..36` for `Assign`.
	unsafe {
		core::ptr::copy_nonoverlapping(8_u32.to_le_bytes().as_ptr(), dst, 4);
		core::ptr::copy_nonoverlapping(target.space.to_le_bytes().as_ptr(), dst.add(4), 8);
		if !invoke_system_cpi(
			target.account,
			core::ptr::null(),
			dst,
			signers.as_ptr(),
			pack_cpi_lens(12, signers.len()),
		) {
			return false;
		}
		core::ptr::copy_nonoverlapping(1_u32.to_le_bytes().as_ptr(), dst, 4);
		core::ptr::copy_nonoverlapping(
			target.owner.as_ref().as_ptr(),
			dst.add(4),
			crate::ADDRESS_BYTES,
		);
		invoke_system_cpi(
			target.account,
			core::ptr::null(),
			dst,
			signers.as_ptr(),
			pack_cpi_lens(36, signers.len()),
		)
	}
}

/// Maximum number of bytes an account may grow by in a single instruction.
///
/// Currently `10 KiB` (`1_024 * 10 = 10_240` bytes), mirroring the Solana
/// runtime constant of the same name. This is the historical, still-current
/// cap; there has never been a 1 KiB per-instruction limit.
///
/// This limit is enforced by the Solana runtime itself. Attempting to grow an
/// account by more than this amount returns `ProgramError::InvalidRealloc`,
/// both from the runtime when it deserializes the account and from Pina's
/// reallocation builders before any rent is moved.
#[cfg(feature = "account-resize")]
pub const MAX_PERMITTED_DATA_INCREASE: usize = pinocchio::account::MAX_PERMITTED_DATA_INCREASE;

/// Lamport movement required to make a resized account rent-exempt.
#[cfg(feature = "account-resize")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RentAdjustment {
	/// No lamport movement is appropriate for this size transition.
	None,

	/// Transfer lamports from the rent account into the resized account.
	Fund {
		/// Missing lamports required by the target rent minimum.
		lamports: u64,
	},

	/// Return lamports above the target rent minimum to the rent account.
	Refund {
		/// Excess lamports that can be returned safely.
		lamports: u64,
	},
}

/// Pure account-reallocation plan computed before any balance or data mutation.
#[cfg(feature = "account-resize")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReallocPlan {
	/// Required account-data length after reallocation.
	pub target_size: usize,

	/// Rent transfer required for the target length.
	pub adjustment: RentAdjustment,
}

#[cfg(feature = "account-resize")]
impl ReallocPlan {
	/// Plan a resize using the already-computed rent minimum for `target_size`.
	///
	/// This function is pure: an error never changes account data or balances,
	/// and a successful plan can be inspected before any CPI or direct lamport
	/// mutation occurs.
	///
	/// # Errors
	///
	/// Returns [`ProgramError::InvalidRealloc`] when one growth request exceeds
	/// [`MAX_PERMITTED_DATA_INCREASE`]. Shrinking and unchanged sizes are always
	/// accepted.
	pub fn try_new(
		current_size: usize,
		target_size: usize,
		current_lamports: u64,
		target_minimum_balance: u64,
	) -> Result<Self, ProgramError> {
		validate_realloc_size(current_size, target_size)?;

		Ok(Self::from_valid_size(
			current_size,
			target_size,
			current_lamports,
			target_minimum_balance,
		))
	}

	#[inline(always)]
	fn from_valid_size(
		current_size: usize,
		target_size: usize,
		current_lamports: u64,
		target_minimum_balance: u64,
	) -> Self {
		let adjustment = match target_size.cmp(&current_size) {
			core::cmp::Ordering::Greater => {
				let lamports = target_minimum_balance.saturating_sub(current_lamports);

				if lamports == 0 {
					RentAdjustment::None
				} else {
					RentAdjustment::Fund { lamports }
				}
			}
			core::cmp::Ordering::Less => {
				let lamports = current_lamports.saturating_sub(target_minimum_balance);

				if lamports == 0 {
					RentAdjustment::None
				} else {
					RentAdjustment::Refund { lamports }
				}
			}
			core::cmp::Ordering::Equal => RentAdjustment::None,
		};

		Self {
			target_size,
			adjustment,
		}
	}
}

/// Validates one runtime reallocation step against Solana's growth limit.
#[cfg(feature = "account-resize")]
#[inline(always)]
fn validate_realloc_size(current_size: usize, target_size: usize) -> ProgramResult {
	if pinocchio::hint::unlikely(
		target_size
			.checked_sub(current_size)
			.is_some_and(|growth| growth > MAX_PERMITTED_DATA_INCREASE),
	) {
		return Err(ProgramError::InvalidRealloc);
	}

	Ok(())
}

/// Reallocates an account and adjusts its rent-exempt balance.
///
/// <!-- {=accountReallocationContract|trim|linePrefix:"/// ":true} -->
/// `UpdateResizableAccount` derives the target allocation from its patch. Lower-level reallocation builders take an explicit `target_size`. Every reallocation builder uses `rent_account` for the account that funds growth or receives a shrink refund. When a compact account grows, `rent_account` funds the missing rent before Pina applies the patch. When it shrinks, Pina applies the shorter representation before returning excess rent to `rent_account`. The Solana runtime zero-initializes new bytes.
///
/// The Solana runtime limits account growth to `MAX_PERMITTED_DATA_INCREASE` bytes per top-level instruction. Pina rejects a single larger increase before it moves rent. Pinocchio does not expose the original serialized length, so cumulative growth from several reallocations in one instruction can still fail during `AccountView::resize`.
///
/// Propagate reallocation errors. If a later resize or update fails after rent moves, Solana restores the account only when the instruction returns that error.<!-- {/accountReallocationContract} -->
///
/// # Examples
///
/// <!-- {=accountReallocationLowLevelExample|trim|linePrefix:"/// ":true} -->
/// Use `ReallocAccount` when the bytes do not use a compact Pina schema:
///
/// ```ignore
/// ReallocAccount {
/// 	account,
/// 	rent_account,
/// 	target_size,
/// 	program_id,
/// }
/// .invoke()?;
/// ```
///
/// Use `invoke_signed` when `rent_account` is a PDA that must sign the system transfer used for growth:
///
/// ```ignore
/// ReallocAccount {
/// 	account,
/// 	rent_account,
/// 	target_size,
/// 	program_id,
/// }
/// .invoke_signed(rent_account_signers)?;
/// ```
///
/// `ReallocAccountZeroed` has the same field names. Its name records the caller's intent that newly allocated bytes start at zero. The current Solana runtime zero-initializes new bytes for both builders.<!-- {/accountReallocationLowLevelExample} -->
///
/// # Errors
///
/// Returns `ProgramError::InvalidAccountData` if the account is not writable,
/// `ProgramError::InvalidAccountOwner` if the account is not owned by
/// `program_id`, and propagates any errors from rent sysvar access, lamport
/// transfer, or the runtime `resize` call.
#[cfg(feature = "account-resize")]
#[must_use = "account reallocation has no effect until invoke or invoke_signed is called"]
pub struct ReallocAccount<'account, 'rent_account, 'address> {
	/// Program-owned account whose data length and rent balance will change.
	pub account: &'account mut AccountView,

	/// Account that funds growth or receives excess rent after shrinking.
	pub rent_account: &'rent_account mut AccountView,

	/// Required account-data length after reallocation.
	pub target_size: usize,

	/// Executing program ID used to validate account ownership.
	pub program_id: &'address Address,
}

#[cfg(feature = "account-resize")]
impl ReallocAccount<'_, '_, '_> {
	/// Reallocates the account using transaction-level signatures.
	#[inline(always)]
	pub fn invoke(&mut self) -> ProgramResult {
		self.invoke_signed(&[])
	}

	/// Reallocates the account with PDA signer seeds for the rent account.
	///
	/// Signers are used only when growth requires a system transfer. Shrinking
	/// moves lamports directly from the program-owned account.
	#[inline(always)]
	pub fn invoke_signed(&mut self, signers: &[Signer<'_, '_>]) -> ProgramResult {
		realloc_account_inner(
			self.account,
			self.target_size,
			self.rent_account,
			self.program_id,
			signers,
		)
	}

	/// Reallocates the account with PDA signer seeds and a caller-supplied
	/// [`Rent`] value, avoiding an extra `Rent` sysvar syscall.
	#[inline(always)]
	pub fn invoke_signed_with_rent(
		&mut self,
		signers: &[Signer<'_, '_>],
		rent: Rent,
	) -> ProgramResult {
		realloc_account_inner_with_rent(
			self.account,
			self.target_size,
			self.rent_account,
			self.program_id,
			signers,
			Some(&rent),
		)
	}
}

/// Reallocates an account to `target_size` bytes with explicit zero-initialization.
///
/// This builder behaves identically to [`ReallocAccount`]. In the current
/// Solana runtime, new bytes are always zero-initialized regardless of which
/// variant is called. This builder exists for API symmetry with the runtime's
/// `realloc(new_len, zero_init)` parameter and to make zero-initialization
/// intent explicit at the call site.
///
/// <!-- {=accountReallocationContract|trim|linePrefix:"/// ":true} -->
/// `UpdateResizableAccount` derives the target allocation from its patch. Lower-level reallocation builders take an explicit `target_size`. Every reallocation builder uses `rent_account` for the account that funds growth or receives a shrink refund. When a compact account grows, `rent_account` funds the missing rent before Pina applies the patch. When it shrinks, Pina applies the shorter representation before returning excess rent to `rent_account`. The Solana runtime zero-initializes new bytes.
///
/// The Solana runtime limits account growth to `MAX_PERMITTED_DATA_INCREASE` bytes per top-level instruction. Pina rejects a single larger increase before it moves rent. Pinocchio does not expose the original serialized length, so cumulative growth from several reallocations in one instruction can still fail during `AccountView::resize`.
///
/// Propagate reallocation errors. If a later resize or update fails after rent moves, Solana restores the account only when the instruction returns that error.<!-- {/accountReallocationContract} -->
///
/// # Errors
///
/// Returns `ProgramError::InvalidAccountData` if the account is not writable,
/// `ProgramError::InvalidAccountOwner` if the account is not owned by
/// `program_id`, and propagates any errors from rent sysvar access, lamport
/// transfer, or the runtime `resize` call.
#[cfg(feature = "account-resize")]
#[must_use = "account reallocation has no effect until invoke or invoke_signed is called"]
pub struct ReallocAccountZeroed<'account, 'rent_account, 'address> {
	/// Program-owned account whose data length and rent balance will change.
	pub account: &'account mut AccountView,

	/// Account that funds growth or receives excess rent after shrinking.
	pub rent_account: &'rent_account mut AccountView,

	/// Required account-data length after reallocation.
	pub target_size: usize,

	/// Executing program ID used to validate account ownership.
	pub program_id: &'address Address,
}

#[cfg(feature = "account-resize")]
impl ReallocAccountZeroed<'_, '_, '_> {
	/// Reallocates the account using transaction-level signatures.
	#[inline(always)]
	pub fn invoke(&mut self) -> ProgramResult {
		self.invoke_signed(&[])
	}

	/// Reallocates the account with PDA signer seeds for the rent account.
	///
	/// Signers are used only when growth requires a system transfer. The Solana
	/// runtime zero-initializes every newly allocated byte.
	#[inline(always)]
	pub fn invoke_signed(&mut self, signers: &[Signer<'_, '_>]) -> ProgramResult {
		realloc_account_inner(
			self.account,
			self.target_size,
			self.rent_account,
			self.program_id,
			signers,
		)
	}

	/// Reallocates the account with PDA signer seeds and a caller-supplied
	/// [`Rent`] value, avoiding an extra `Rent` sysvar syscall.
	#[inline(always)]
	pub fn invoke_signed_with_rent(
		&mut self,
		signers: &[Signer<'_, '_>],
		rent: Rent,
	) -> ProgramResult {
		realloc_account_inner_with_rent(
			self.account,
			self.target_size,
			self.rent_account,
			self.program_id,
			signers,
			Some(&rent),
		)
	}
}

/// Applies a structurally atomic patch and rent-adjusts the compact account.
///
/// Growth happens before the patch is written. Shrinkage happens after the
/// shorter representation is complete, so no account-data borrow crosses the
/// reallocation CPI. The account's generated patch validates the representation
/// and, with the `validation` feature, the completed application state.
/// Propagate any post-patch error so Solana rolls back the patch and any
/// preceding rent movement.
#[cfg(all(feature = "account-resize", feature = "compact"))]
#[must_use = "account updates have no effect until invoke or invoke_signed is called"]
pub struct UpdateResizableAccount<'account, 'rent, 'address, P> {
	/// Program-owned compact account to update and resize.
	pub account: &'account mut AccountView,
	/// Account that funds growth or receives excess rent after shrinkage.
	pub rent_account: &'rent mut AccountView,
	/// Executing program ID used to validate ownership.
	pub program_id: &'address Address,
	/// Atomic compact-account update.
	pub patch: P,
}

#[cfg(all(feature = "account-resize", feature = "compact"))]
impl<P> UpdateResizableAccount<'_, '_, '_, P> {
	/// Applies the patch and adjusts the account to its resulting encoded size.
	#[inline(always)]
	pub fn invoke<T>(&mut self) -> Result<usize, ProgramError>
	where
		T: PinaCompactAccount,
		P: PinaCompactPatch<T>,
	{
		self.invoke_signed::<T>(&[])
	}

	/// Applies the patch with additional signer seeds for rent adjustment.
	#[inline(always)]
	pub fn invoke_signed<T>(&mut self, signers: &[Signer<'_, '_>]) -> Result<usize, ProgramError>
	where
		T: PinaCompactAccount,
		P: PinaCompactPatch<T>,
	{
		self.invoke_signed_inner::<T>(signers, None)
	}

	/// Applies the patch with additional signer seeds and a caller-supplied
	/// [`Rent`] value, avoiding an extra `Rent` sysvar syscall.
	#[inline(always)]
	pub fn invoke_signed_with_rent<T>(
		&mut self,
		signers: &[Signer<'_, '_>],
		rent: Rent,
	) -> Result<usize, ProgramError>
	where
		T: PinaCompactAccount,
		P: PinaCompactPatch<T>,
	{
		self.invoke_signed_inner::<T>(signers, Some(&rent))
	}

	#[cfg_attr(feature = "outlined-spines", inline(always))]
	fn invoke_signed_inner<T>(
		&mut self,
		signers: &[Signer<'_, '_>],
		rent: Option<&Rent>,
	) -> Result<usize, ProgramError>
	where
		T: PinaCompactAccount,
		P: PinaCompactPatch<T>,
	{
		#[cfg(feature = "outlined-spines")]
		{
			if const { !T::__DERIVED_COMPACT_VALIDATE_SIZE } {
				crate::impls::validate_writable(*self.account)?;
				crate::impls::validate_owner(*self.account, self.program_id)?;
				let preflight_size = {
					let data = self.account.try_borrow()?;
					T::updated_len(&data, self.patch.as_pina_patch())?
				};
				T::validate_size(preflight_size)?;
			}

			struct CompactUpdateOpsAdapter<'a, T, P> {
				patch: &'a P,
				_marker: core::marker::PhantomData<fn() -> T>,
			}

			impl<T, P> CompactUpdateOps for CompactUpdateOpsAdapter<'_, T, P>
			where
				T: PinaCompactAccount,
				P: PinaCompactPatch<T>,
			{
				fn validate_size(&self, size: usize) -> ProgramResult {
					T::validate_size(size)
				}

				fn try_update_or_len(
					&self,
					data: &mut [u8],
				) -> Result<Result<usize, usize>, ProgramError> {
					T::__try_update_or_len(data, self.patch.as_pina_patch())
				}

				fn update(&self, data: &mut [u8]) -> Result<usize, ProgramError> {
					T::update(data, self.patch.as_pina_patch())
				}
			}

			let ops = CompactUpdateOpsAdapter::<T, P> {
				patch: &self.patch,
				_marker: core::marker::PhantomData,
			};
			let mut request = CompactUpdateRequest {
				account: self.account,
				rent_account: self.rent_account,
				program_id: self.program_id,
				rent,
			};
			update_resizable_account_outlined(&mut request, signers, &ops)
		}

		#[cfg(not(feature = "outlined-spines"))]
		{
			crate::impls::validate_writable(*self.account)?;
			crate::impls::validate_owner(*self.account, self.program_id)?;

			let current_size = self.account.data_len();
			// Manual `PinaCompactAccount` implementations may override
			// `validate_size` to reject sizes accepted by `updated_len` / `update`.
			// Preflight `validate_size` before mutating bytes for those types so a
			// rejected size leaves storage untouched, while derived compact
			// accounts (whose `validate_size` matches `PinaPodCompact::validate_storage_len`,
			// already enforced before writes in `try_update_or_len`) stay single-pass.
			if const { !T::__DERIVED_COMPACT_VALIDATE_SIZE } {
				let preflight_size = {
					let data = self.account.try_borrow()?;
					T::updated_len(&data, self.patch.as_pina_patch())?
				};
				T::validate_size(preflight_size)?;
			}
			// Single-pass preflight + in-place update: enforces the storage
			// length, discriminator, migration envelope, and structural bounds
			// once, committing directly when the result fits in the current
			// allocation (same-size or shrink) and returning
			// `Ok(Err(target_size))` without mutating `data` when the account
			// must grow first.
			let target_size = match {
				let mut data = self.account.try_borrow_mut()?;
				T::__try_update_or_len(&mut data, self.patch.as_pina_patch())?
			} {
				Ok(encoded_len) => {
					T::validate_size(encoded_len)?;
					if encoded_len < current_size {
						realloc_shrink_validated(
							self.account,
							encoded_len,
							self.rent_account,
							rent,
						)?;
					}

					return Ok(encoded_len);
				}
				Err(target_size) => target_size,
			};

			T::validate_size(target_size)?;
			validate_realloc_size(current_size, target_size)?;
			realloc_grow_validated(self.account, target_size, self.rent_account, signers, rent)?;

			let encoded_len = {
				let mut data = self.account.try_borrow_mut()?;
				T::update(&mut data, self.patch.as_pina_patch())?
			};
			// The preflight and the writer must agree on the encoded size: a
			// divergence would resize the account to the preflight's target while
			// the writer produced a different length.
			if pinocchio::hint::unlikely(encoded_len != target_size) {
				return Err(ProgramError::InvalidAccountData);
			}

			Ok(encoded_len)
		}
	}
}

/// Object-safe compact-account update hooks used under `outlined-spines` to
/// erase `<P, T>` from [`UpdateResizableAccount::invoke_signed_inner`].
#[cfg(all(
	feature = "outlined-spines",
	feature = "account-resize",
	feature = "compact"
))]
trait CompactUpdateOps {
	fn validate_size(&self, size: usize) -> ProgramResult;
	fn try_update_or_len(&self, data: &mut [u8]) -> Result<Result<usize, usize>, ProgramError>;
	fn update(&self, data: &mut [u8]) -> Result<usize, ProgramError>;
}

#[cfg(all(
	feature = "outlined-spines",
	feature = "account-resize",
	feature = "compact"
))]
struct CompactUpdateRequest<'a> {
	account: &'a mut AccountView,
	rent_account: &'a mut AccountView,
	program_id: &'a Address,
	rent: Option<&'a Rent>,
}

#[cfg(all(
	feature = "outlined-spines",
	feature = "account-resize",
	feature = "compact"
))]
#[inline(never)]
fn update_resizable_account_outlined(
	request: &mut CompactUpdateRequest<'_>,
	signers: &[Signer<'_, '_>],
	ops: &dyn CompactUpdateOps,
) -> Result<usize, ProgramError> {
	crate::impls::validate_writable(*request.account)?;
	crate::impls::validate_owner(*request.account, request.program_id)?;

	let current_size = request.account.data_len();
	let target_size = match {
		let mut data = request.account.try_borrow_mut()?;
		ops.try_update_or_len(&mut data)?
	} {
		Ok(encoded_len) => {
			ops.validate_size(encoded_len)?;
			if encoded_len < current_size {
				realloc_shrink_validated(
					request.account,
					encoded_len,
					request.rent_account,
					request.rent,
				)?;
			}

			return Ok(encoded_len);
		}
		Err(target_size) => target_size,
	};

	ops.validate_size(target_size)?;
	validate_realloc_size(current_size, target_size)?;
	realloc_grow_validated(
		request.account,
		target_size,
		request.rent_account,
		signers,
		request.rent,
	)?;

	let encoded_len = {
		let mut data = request.account.try_borrow_mut()?;
		ops.update(&mut data)?
	};
	if pinocchio::hint::unlikely(encoded_len != target_size) {
		return Err(ProgramError::InvalidAccountData);
	}

	Ok(encoded_len)
}

#[cfg(all(
	feature = "outlined-spines",
	feature = "account-resize",
	feature = "compact"
))]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn realloc_compact_account_outlined(
	account: &mut AccountView,
	rent_account: &mut AccountView,
	target_size: usize,
	program_id: &Address,
	signers: &[Signer<'_, '_>],
	rent: Option<&Rent>,
	validate_data: fn(&[u8]) -> ProgramResult,
	validate_size: fn(usize) -> ProgramResult,
) -> ProgramResult {
	crate::impls::validate_writable(*account)?;
	crate::impls::validate_owner(*account, program_id)?;
	{
		let data = account.try_borrow()?;
		validate_data(&data)?;
	}
	validate_size(target_size)?;

	if target_size < account.data_len() {
		let data = account.try_borrow()?;
		validate_data(&data[..target_size])?;
	}

	realloc_validated_account_inner_with_rent(account, target_size, rent_account, signers, rent)
}

/// Reallocates a compact account to an explicit physical size.
///
/// Prefer [`UpdateResizableAccount`] for atomic patching with automatic
/// grow-before-update and shrink-after-update ordering. This lower-level
/// builder is useful when callers only need to change the allocation.
#[cfg(all(feature = "account-resize", feature = "compact"))]
#[must_use = "account reallocation has no effect until invoke or invoke_signed is called"]
pub struct ReallocCompactAccount<'account, 'rent_account, 'address> {
	/// Program-owned compact account to resize.
	pub account: &'account mut AccountView,
	/// Account that funds growth or receives excess rent after shrinkage.
	pub rent_account: &'rent_account mut AccountView,
	/// Required account-data length after reallocation.
	pub target_size: usize,
	/// Executing program ID used to validate ownership.
	pub program_id: &'address Address,
}

#[cfg(all(feature = "account-resize", feature = "compact"))]
impl ReallocCompactAccount<'_, '_, '_> {
	/// Validates and resizes the compact account.
	pub fn invoke<T: PinaCompactAccount>(&mut self) -> ProgramResult {
		self.invoke_signed::<T>(&[])
	}

	/// Validates and resizes the compact account with rent-account signer seeds.
	pub fn invoke_signed<T: PinaCompactAccount>(
		&mut self,
		signers: &[Signer<'_, '_>],
	) -> ProgramResult {
		self.invoke_signed_inner::<T>(signers, None)
	}

	/// Validates and resizes the compact account with rent-account signer seeds
	/// and a caller-supplied [`Rent`] value.
	pub fn invoke_signed_with_rent<T: PinaCompactAccount>(
		&mut self,
		signers: &[Signer<'_, '_>],
		rent: Rent,
	) -> ProgramResult {
		self.invoke_signed_inner::<T>(signers, Some(&rent))
	}

	#[cfg_attr(feature = "outlined-spines", inline(always))]
	fn invoke_signed_inner<T: PinaCompactAccount>(
		&mut self,
		signers: &[Signer<'_, '_>],
		rent: Option<&Rent>,
	) -> ProgramResult {
		#[cfg(feature = "outlined-spines")]
		{
			realloc_compact_account_outlined(
				self.account,
				self.rent_account,
				self.target_size,
				self.program_id,
				signers,
				rent,
				T::validate_account_data,
				T::validate_size,
			)
		}

		#[cfg(not(feature = "outlined-spines"))]
		{
			self.account
				.assert_writable()?
				.assert_compact_type::<T>(self.program_id)?;
			T::validate_size(self.target_size)?;

			if self.target_size < self.account.data_len() {
				let data = self.account.try_borrow()?;
				T::validate_account_data(&data[..self.target_size])?;
			}

			realloc_validated_account_inner_with_rent(
				self.account,
				self.target_size,
				self.rent_account,
				signers,
				rent,
			)
		}
	}
}

/// Shared implementation for [`ReallocAccount`] and [`ReallocAccountZeroed`].
///
/// Validates the account, computes the rent delta, performs the lamport
/// transfer, and resizes the account data.
#[cfg(feature = "account-resize")]
#[inline(always)]
fn realloc_account_inner(
	account: &mut AccountView,
	target_size: usize,
	rent_account: &mut AccountView,
	program_id: &Address,
	signers: &[Signer<'_, '_>],
) -> ProgramResult {
	realloc_account_inner_with_rent(
		account,
		target_size,
		rent_account,
		program_id,
		signers,
		None,
	)
}

#[cfg(feature = "account-resize")]
#[cfg_attr(not(feature = "outlined-spines"), inline(always))]
#[cfg_attr(feature = "outlined-spines", inline(never))]
fn realloc_account_inner_with_rent(
	account: &mut AccountView,
	target_size: usize,
	rent_account: &mut AccountView,
	program_id: &Address,
	signers: &[Signer<'_, '_>],
	rent: Option<&Rent>,
) -> ProgramResult {
	crate::impls::validate_writable(*account)?;
	crate::impls::validate_owner(*account, program_id)?;

	realloc_validated_account_inner_with_rent(account, target_size, rent_account, signers, rent)
}

/// Reallocates an account after its caller has validated writability and owner.
///
/// Compact update paths validate the representation as well as these account
/// properties before they call this helper. Keeping the resize work separate
/// prevents duplicate owner checks in those hot paths.
#[cfg(feature = "account-resize")]
fn realloc_validated_account_inner_with_rent(
	account: &mut AccountView,
	target_size: usize,
	rent_account: &mut AccountView,
	signers: &[Signer<'_, '_>],
	rent: Option<&Rent>,
) -> ProgramResult {
	let current_size = account.data_len();

	// Early return when the size is unchanged.
	if target_size == current_size {
		return Ok(());
	}

	// `resize` would reject either condition after rent movement. The original
	// serialized length is not exposed, so cumulative growth is still checked by
	// the runtime and its error must be propagated by callers.
	account.check_borrow_mut()?;

	if target_size > current_size {
		validate_realloc_size(current_size, target_size)?;
		realloc_grow_validated(account, target_size, rent_account, signers, rent)
	} else {
		realloc_shrink_validated(account, target_size, rent_account, rent)
	}
}

#[cfg(feature = "account-resize")]
#[inline(always)]
fn realloc_minimum_balance(target_size: usize, rent: Option<&Rent>) -> Result<u64, ProgramError> {
	if let Some(rent) = rent {
		rent.try_minimum_balance(target_size)
	} else {
		Rent::get()?.try_minimum_balance(target_size)
	}
}

#[cfg(feature = "account-resize")]
#[cfg_attr(feature = "outlined-spines", inline(never))]
fn realloc_grow_validated(
	account: &mut AccountView,
	target_size: usize,
	rent_account: &mut AccountView,
	signers: &[Signer<'_, '_>],
	rent: Option<&Rent>,
) -> ProgramResult {
	let target_minimum_balance = realloc_minimum_balance(target_size, rent)?;
	let lamports = target_minimum_balance.saturating_sub(account.lamports());

	if lamports > 0 {
		#[cfg(feature = "outlined-spines")]
		invoke_system_transfer(rent_account, account, lamports, signers)?;

		#[cfg(not(feature = "outlined-spines"))]
		SystemTransfer {
			from: rent_account,
			to: account,
			lamports,
		}
		.invoke_signed(signers)?;
	}

	// Resize the account data. The runtime zero-initializes new bytes.
	account.resize(target_size)
}

#[cfg(feature = "account-resize")]
#[cfg_attr(feature = "outlined-spines", inline(never))]
fn realloc_shrink_validated(
	account: &mut AccountView,
	target_size: usize,
	rent_account: &mut AccountView,
	rent: Option<&Rent>,
) -> ProgramResult {
	let target_minimum_balance = realloc_minimum_balance(target_size, rent)?;
	let lamports = account.lamports().saturating_sub(target_minimum_balance);

	if lamports > 0 {
		crate::impls::send_lamports_after_owner_check(account, lamports, rent_account)?;
	}

	account.resize(target_size)
}

/// Closes an account and returns its remaining lamports to a recipient.
///
/// Use this builder when stale data reuse is not part of the account's threat
/// model. Use [`CloseAccountZeroed`] to clear the account bytes first.
///
/// Closing is a direct mutation of program-owned accounts, not a CPI, so this
/// builder intentionally has no `invoke_signed` variant.
///
/// <!-- {=pinaPublicResultContract|trim|linePrefix:"/// ":true} -->
/// All APIs in this section are designed for on-chain determinism.
///
/// They return `ProgramError` values for caller-side propagation with `?`.
///
/// No panics needed.<!-- {/pinaPublicResultContract} -->
///
/// # Errors
///
/// Returns `ProgramError::InvalidAccountOwner` when `program_id` does not own
/// `account`, plus errors from lamport transfer or account close operations.
///
/// # Examples
///
/// ```ignore
/// // Close the escrow account and return rent to the authority:
/// CloseAccount {
/// 	account: escrow_account,
/// 	recipient: authority,
/// 	program_id: &program_id,
/// }
/// .invoke()?;
/// ```
#[must_use = "account closure has no effect until invoke is called"]
pub struct CloseAccount<'account, 'recipient, 'address> {
	/// Program-owned account to close.
	pub account: &'account mut AccountView,

	/// Writable account that receives the closed account's lamports.
	pub recipient: &'recipient mut AccountView,

	/// Executing program that must own `account`.
	pub program_id: &'address Address,
}

impl CloseAccount<'_, '_, '_> {
	/// Zeroes the account data, transfers its lamports to the recipient, and
	/// closes it.
	#[inline(always)]
	pub fn invoke(&mut self) -> ProgramResult {
		self.account
			.close_with_recipient(self.program_id, self.recipient)
	}
}

/// Closes an account after zeroing its current data bytes in-place.
///
/// This builder clears the raw account data before transferring the remaining
/// lamports and closing the account. It does not implicitly reallocate the
/// account, even when the `account-resize` feature is enabled.
///
/// <!-- {=pinaPublicResultContract|trim|linePrefix:"/// ":true} -->
/// All APIs in this section are designed for on-chain determinism.
///
/// They return `ProgramError` values for caller-side propagation with `?`.
///
/// No panics needed.<!-- {/pinaPublicResultContract} -->
///
/// # Errors
///
/// Returns `ProgramError::InvalidAccountOwner` when `program_id` does not own
/// `account`, plus errors from account borrowing, lamport transfer, or account
/// close operations.
///
/// # Examples
///
/// ```ignore
/// // Zero the raw account bytes, then close the account and return rent:
/// CloseAccountZeroed {
/// 	account: escrow_account,
/// 	recipient: authority,
/// 	program_id: &program_id,
/// }
/// .invoke()?;
/// ```
#[must_use = "account closure has no effect until invoke is called"]
pub struct CloseAccountZeroed<'account, 'recipient, 'address> {
	/// Program-owned account whose bytes will be cleared before closing.
	pub account: &'account mut AccountView,

	/// Writable account that receives the closed account's lamports.
	pub recipient: &'recipient mut AccountView,

	/// Executing program that must own `account`.
	pub program_id: &'address Address,
}

impl CloseAccountZeroed<'_, '_, '_> {
	/// Clears the account data, transfers its lamports, and closes it.
	#[inline(always)]
	pub fn invoke(&mut self) -> ProgramResult {
		self.account
			.close_account_zeroed(self.program_id, self.recipient)
	}
}

/// Typed handle for passing validated accounts into CPI builders.
///
/// This is a lightweight, allocator-free wrapper around `&AccountView` plus the
/// writable bit the callee should observe. It is intentionally separate from
/// the raw `AccountView` so callers can build typed CPI account structs without
/// immediately reaching for unchecked runtime APIs.
///
/// This prototype keeps Pina's current architecture constraints intact:
///
/// - no heap allocation in the on-chain CPI path
/// - no `unsafe` in the wrapper layer
/// - const-generic account counts instead of `Vec`
/// - checked `pinocchio::cpi::invoke_signed` as the execution path for now
#[derive(Clone, Copy, Debug)]
#[must_use]
pub struct CpiHandle<'a> {
	view: &'a AccountView,
	writable: bool,
	signer: bool,
}

impl<'a> CpiHandle<'a> {
	/// Construct a read-only CPI handle.
	#[inline(always)]
	pub const fn readonly(view: &'a AccountView) -> Self {
		Self {
			view,
			writable: false,
			signer: false,
		}
	}

	/// Construct a read-only handle that the callee requires to sign.
	///
	/// The signer bit describes the target instruction schema, not the outer
	/// instruction's current privileges. This permits [`Signer`] seeds passed to
	/// [`CpiContext::invoke_signed`] to satisfy PDA signer requirements.
	#[inline(always)]
	pub const fn readonly_signer(view: &'a AccountView) -> Self {
		Self {
			view,
			writable: false,
			signer: true,
		}
	}

	/// Construct a writable CPI handle.
	///
	/// Returns `InvalidAccountData` when the source account was not declared
	/// writable in the current instruction.
	#[inline(always)]
	pub fn writable(view: &'a AccountView) -> Result<Self, ProgramError> {
		if !view.is_writable() {
			return Err(ProgramError::InvalidAccountData);
		}

		Ok(Self {
			view,
			writable: true,
			signer: false,
		})
	}

	/// Construct a writable handle that the callee requires to sign.
	///
	/// Returns `InvalidAccountData` when the source account was not declared
	/// writable in the current instruction. The runtime verifies the requested
	/// signer privilege during invocation or derives it from supplied PDA seeds.
	#[inline(always)]
	pub fn writable_signer(view: &'a AccountView) -> Result<Self, ProgramError> {
		if !view.is_writable() {
			return Err(ProgramError::InvalidAccountData);
		}

		Ok(Self {
			view,
			writable: true,
			signer: true,
		})
	}

	/// Construct a writable handle for an account whose writability has
	/// already been verified (for example via [`crate::WritableAccount`]).
	#[inline(always)]
	pub(crate) const fn from_verified_writable(view: &'a AccountView, signer: bool) -> Self {
		Self {
			view,
			writable: true,
			signer,
		}
	}

	/// Return the account address with the original borrow lifetime.
	#[inline(always)]
	pub fn address(&self) -> &'a Address {
		self.view.address()
	}

	/// Whether this handle should be passed to the callee as writable.
	#[inline(always)]
	pub const fn is_writable(&self) -> bool {
		self.writable
	}

	/// Whether the target instruction requires this account to sign.
	#[inline(always)]
	pub const fn is_signer(&self) -> bool {
		self.signer
	}

	#[inline(always)]
	pub(crate) fn instruction_account(self) -> InstructionAccount<'a> {
		InstructionAccount::new(self.address(), self.is_writable(), self.is_signer())
	}

	#[inline(always)]
	fn account_view(self) -> &'a AccountView {
		self.view
	}
}

/// Marker trait for a known CPI target program.
///
/// Generated CPI modules should emit a zero-sized program marker that
/// implements this trait. Pair it with [`Program`] to validate the executable
/// account once, before constructing Pinocchio-style instruction builders.
pub trait CpiProgramId {
	/// Canonical program address.
	const ID: Address;
}

/// A validated CPI target program account.
///
/// This wrapper makes program-ID verification structural for generated CPI
/// builders. It stores the original account view so callers can keep the
/// executable account in the same typed accounts struct as the rest of the CPI
/// inputs.
#[must_use]
pub struct Program<'a, T: CpiProgramId> {
	account: &'a AccountView,
	_marker: core::marker::PhantomData<T>,
}

impl<T: CpiProgramId> Clone for Program<'_, T> {
	#[inline(always)]
	fn clone(&self) -> Self {
		*self
	}
}

impl<T: CpiProgramId> Copy for Program<'_, T> {}

impl<T: CpiProgramId> core::fmt::Debug for Program<'_, T> {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		f.debug_struct("Program")
			.field("account", &self.account)
			.finish_non_exhaustive()
	}
}

impl<'a, T: CpiProgramId> Program<'a, T> {
	/// Validate `account` as the expected executable program.
	///
	/// # Errors
	///
	/// Returns [`ProgramError::InvalidAccountData`] when the account is not
	/// executable or does not have the expected program address.
	#[inline(always)]
	pub fn try_new(account: &'a AccountView) -> Result<Self, ProgramError> {
		account.assert_program(&T::ID)?;

		Ok(Self {
			account,
			_marker: core::marker::PhantomData,
		})
	}

	/// The validated program account.
	#[inline(always)]
	pub const fn account(&self) -> &'a AccountView {
		self.account
	}

	/// The validated program address.
	#[inline(always)]
	pub fn address(&self) -> &'a Address {
		self.account.address()
	}
}

/// Convert a typed CPI accounts struct into a fixed-size array of handles.
///
/// This is the no-allocation counterpart to Anchor lang-v2's `ToCpiAccounts`.
/// The const generic keeps the final account count explicit at compile time so
/// Pina programs stay allocator-free by default.
pub trait ToCpiAccounts<'a, const ACCOUNTS: usize> {
	/// Collect the handles in the exact order expected by the callee
	/// instruction.
	fn to_cpi_handles(&self) -> [CpiHandle<'a>; ACCOUNTS];
}

impl<'a, const ACCOUNTS: usize> ToCpiAccounts<'a, ACCOUNTS> for [CpiHandle<'a>; ACCOUNTS] {
	#[inline(always)]
	fn to_cpi_handles(&self) -> [CpiHandle<'a>; ACCOUNTS] {
		*self
	}
}

/// Minimal typed CPI context built around [`CpiHandle`] and const generics.
///
/// This prototype intentionally omits heap-backed remaining-account lists.
/// Callers should include every required account in the typed accounts struct
/// for now. A future cursor-based account runtime can extend this with richer
/// remaining-account support while preserving `no_std` compatibility.
#[derive(Clone, Copy, Debug)]
#[must_use]
pub struct CpiContext<'a, P, T, const ACCOUNTS: usize>
where
	P: CpiProgramId,
	T: ToCpiAccounts<'a, ACCOUNTS>,
{
	/// Typed account set in the exact order expected by the target program.
	pub accounts: T,

	/// Validated executable account for the target program.
	pub program: Program<'a, P>,
}

impl<'a, P, T, const ACCOUNTS: usize> CpiContext<'a, P, T, ACCOUNTS>
where
	P: CpiProgramId,
	T: ToCpiAccounts<'a, ACCOUNTS>,
{
	/// Builds a typed CPI context from a validated program and account set.
	#[inline(always)]
	pub const fn new(program: Program<'a, P>, accounts: T) -> Self {
		Self { accounts, program }
	}

	/// Invokes the CPI using transaction-level signatures.
	#[inline(always)]
	pub fn invoke(&self, data: &[u8]) -> ProgramResult {
		self.invoke_signed(data, &[])
	}

	/// Invokes the CPI with additional PDA signer seeds.
	///
	/// Both invocation paths use Pinocchio's checked static-array implementation.
	/// This keeps the context allocator-free, which is the default for Pina
	/// programs, and avoids unchecked invocation until Pina can prove stronger
	/// duplicate-account and aliasing invariants.
	#[inline(always)]
	pub fn invoke_signed(&self, data: &[u8], signers: &[Signer<'_, '_>]) -> ProgramResult {
		let handles = self.accounts.to_cpi_handles();
		#[cfg(feature = "outlined-spines")]
		{
			invoke_cpi_handles_outlined::<ACCOUNTS>(self.program.address(), &handles, data, signers)
		}

		#[cfg(not(feature = "outlined-spines"))]
		{
			let instruction_accounts = handles.map(CpiHandle::instruction_account);
			let account_views = handles.map(CpiHandle::account_view);
			let instruction = InstructionView {
				program_id: self.program.address(),
				data,
				accounts: &instruction_accounts,
			};

			pinocchio::cpi::invoke_signed::<ACCOUNTS, _>(&instruction, &account_views, signers)
		}
	}
}

#[cfg(feature = "outlined-spines")]
fn invoke_cpi_handles_outlined<const ACCOUNTS: usize>(
	program_id: &Address,
	handles: &[CpiHandle<'_>; ACCOUNTS],
	data: &[u8],
	signers: &[Signer<'_, '_>],
) -> ProgramResult {
	let instruction_accounts = handles.map(CpiHandle::instruction_account);
	let account_views = handles.map(CpiHandle::account_view);
	let instruction = InstructionView {
		program_id,
		data,
		accounts: &instruction_accounts,
	};

	pinocchio::cpi::invoke_signed::<ACCOUNTS, _>(&instruction, &account_views, signers)
}

#[cfg(test)]
#[allow(unsafe_code)]
mod tests {
	use pinocchio::account::NOT_BORROWED;
	use pinocchio::account::RuntimeAccount;

	use super::*;
	#[cfg(all(feature = "account-resize", feature = "compact"))]
	use crate::AsCompactAccount;
	use crate::HasDiscriminator;
	use crate::PinaPod;
	use crate::PinaPodFixed;

	#[cfg(all(feature = "account-resize", feature = "compact"))]
	mod compact_cpi_state {
		include!(concat!(
			env!("CARGO_MANIFEST_DIR"),
			"/tests/support/compact_cpi_state.rs"
		));
	}
	#[cfg(all(feature = "account-resize", feature = "compact"))]
	use compact_cpi_state::SEED_TEST_COMPACT_BUMP;
	#[cfg(all(feature = "account-resize", feature = "compact"))]
	use compact_cpi_state::TestCompactBumpState;
	#[cfg(all(feature = "account-resize", feature = "compact"))]
	use compact_cpi_state::TestCompactBumpStatePatch;
	#[cfg(all(feature = "account-resize", feature = "compact"))]
	use compact_cpi_state::TestCompactState;
	#[cfg(all(feature = "account-resize", feature = "compact"))]
	use compact_cpi_state::TestCompactStatePatch;
	#[cfg(all(
		feature = "account-resize",
		feature = "compact",
		feature = "validation"
	))]
	use compact_cpi_state::ValidatedTestCompactState;
	#[cfg(all(
		feature = "account-resize",
		feature = "compact",
		feature = "validation"
	))]
	use compact_cpi_state::ValidatedTestCompactStatePatch;

	struct TestState;

	impl PinaPod for TestState {}

	unsafe impl PinaPodFixed for TestState {
		type Zc = [u8; 1];
	}

	impl PinaAccount for TestState {
		fn write_zc_discriminator(value: &mut Self::Zc) {
			Self::write_discriminator(value);
		}
	}

	impl HasDiscriminator for TestState {
		type Type = u8;

		const VALUE: u8 = 7;
	}

	#[derive(PinaPod)]
	#[repr(u8)]
	enum RequiredMode {
		Ready = 1,
	}

	#[derive(PinaPod)]
	#[allow(dead_code)]
	struct RequiredState {
		discriminator: u8,
		mode: RequiredMode,
		bump: u8,
	}

	impl PinaAccount for RequiredState {
		fn write_zc_discriminator(value: &mut Self::Zc) {
			Self::write_discriminator(core::slice::from_mut(&mut value.discriminator));
		}
	}

	impl HasDiscriminator for RequiredState {
		type Type = u8;

		const VALUE: u8 = 8;
	}

	#[repr(C)]
	struct TestAccount<const N: usize> {
		header: RuntimeAccount,
		data: [u8; N],
	}

	impl<const N: usize> TestAccount<N> {
		fn new(address: Address, owner: Address, lamports: u64, data_len: usize) -> Self {
			assert!(data_len <= N);

			Self {
				header: RuntimeAccount {
					borrow_state: NOT_BORROWED,
					is_signer: 1,
					is_writable: 1,
					executable: 0,
					padding: (data_len as u32).to_le_bytes(),
					address,
					owner,
					lamports,
					data_len: data_len as u64,
				},
				data: [0; N],
			}
		}

		fn view(&mut self) -> AccountView {
			unsafe { AccountView::new_unchecked(core::ptr::addr_of_mut!(self.header)) }
		}
	}

	fn test_rent() -> Rent {
		Rent::from_bytes(&1u64.to_le_bytes()).unwrap_or_else(|error| panic!("test rent: {error:?}"))
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn realloc_plan_covers_unchanged_growth_and_shrinkage() {
		assert_eq!(
			ReallocPlan::try_new(8, 8, 10, 20),
			Ok(ReallocPlan {
				target_size: 8,
				adjustment: RentAdjustment::None,
			})
		);
		assert_eq!(
			ReallocPlan::try_new(8, 16, 10, 25),
			Ok(ReallocPlan {
				target_size: 16,
				adjustment: RentAdjustment::Fund { lamports: 15 },
			})
		);
		assert_eq!(
			ReallocPlan::try_new(8, 16, 25, 25),
			Ok(ReallocPlan {
				target_size: 16,
				adjustment: RentAdjustment::None,
			})
		);
		assert_eq!(
			ReallocPlan::try_new(16, 8, 25, 10),
			Ok(ReallocPlan {
				target_size: 8,
				adjustment: RentAdjustment::Refund { lamports: 15 },
			})
		);
		assert_eq!(
			ReallocPlan::try_new(16, 8, 10, 10),
			Ok(ReallocPlan {
				target_size: 8,
				adjustment: RentAdjustment::None,
			})
		);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn realloc_plan_rejects_oversized_growth() {
		let target_size = MAX_PERMITTED_DATA_INCREASE + 1;

		assert_eq!(
			ReallocPlan::try_new(0, target_size, 0, 0),
			Err(ProgramError::InvalidRealloc)
		);
	}

	/// Pins the documented growth limit to the Solana runtime's 10 KiB cap. If
	/// pinocchio ever changes the constant, the framework's reallocation
	/// documentation and guards must be re-reviewed against the runtime
	/// instead of silently drifting (issue #277 reported a phantom 1 KiB cap).
	#[cfg(feature = "account-resize")]
	#[test]
	fn max_permitted_data_increase_is_the_runtime_ten_kib_cap() {
		assert_eq!(MAX_PERMITTED_DATA_INCREASE, 10 * 1024);
	}

	#[test]
	fn cpi_handle_arrays_are_typed_account_sets() {
		let owner = Address::new_from_array([9; 32]);
		let mut stored = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let view = stored.view();
		let accounts = [CpiHandle::readonly_signer(&view)];
		let handles = accounts.to_cpi_handles();

		assert_eq!(handles[0].address(), view.address());
		assert!(!handles[0].is_writable());
		assert!(handles[0].is_signer());
	}

	#[test]
	fn create_account_executes_with_calculated_rent() {
		let owner = Address::new_from_array([9; 32]);
		let mut stored_from = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let mut stored_to = TestAccount::<0>::new(Address::new_from_array([2; 32]), owner, 0, 0);
		let from = stored_from.view();
		let to = stored_to.view();

		CreateAccount {
			from: &from,
			to: &to,
			space: 8,
			owner: &owner,
		}
		.invoke_signed_with_rent(&[], test_rent())
		.unwrap_or_else(|error| panic!("create account: {error:?}"));
	}

	#[test]
	fn typed_and_raw_pda_builders_execute_with_calculated_rent() {
		let owner = Address::new_from_array([9; 32]);
		let seeds: &[&[u8]] = &[b"state"];
		let (address, bump) = crate::try_find_program_address(seeds, &owner)
			.unwrap_or_else(|| panic!("derive test address"));
		let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let payer = stored_payer.view();
		let rent = test_rent();
		let state_size = size_of::<<TestState as PinaPodFixed>::Zc>();

		let mut stored_typed = TestAccount::<32>::new(address, owner, 0, state_size);
		let mut typed = stored_typed.view();
		let result = CreateProgramAccount {
			account: &mut typed,
			payer: &payer,
			owner: &owner,
			seeds,
		}
		.invoke_signed_with_rent::<TestState>(&[], rent)
		.unwrap_or_else(|error| panic!("create typed PDA: {error:?}"));
		assert_eq!(result, (address, bump));
		assert_eq!(stored_typed.data[0], TestState::VALUE);
		<TestState as PinaPodFixed>::validate_exact(&stored_typed.data[..state_size])
			.unwrap_or_else(|error| panic!("validate initialized state: {error:?}"));
		let state = TestState::read_exact(&stored_typed.data[..state_size])
			.unwrap_or_else(|error| panic!("read initialized state: {error:?}"));
		assert_eq!(state[0], TestState::VALUE);
		let mut copied_state = [0; size_of::<<TestState as PinaPodFixed>::Zc>()];
		copied_state.copy_from_slice(&stored_typed.data[..state_size]);
		let _state = TestState::read_exact_mut(&mut copied_state)
			.unwrap_or_else(|error| panic!("mutably read initialized state: {error:?}"));

		let mut stored_explicit = TestAccount::<32>::new(address, owner, 0, state_size);
		let mut explicit = stored_explicit.view();
		CreateProgramAccountWithBump {
			account: &mut explicit,
			payer: &payer,
			owner: &owner,
			seeds,
			bump,
		}
		.invoke_signed_with_rent::<TestState>(&[], rent)
		.unwrap_or_else(|error| panic!("create typed PDA with explicit bump: {error:?}"));
		assert_eq!(stored_explicit.data[0], TestState::VALUE);

		let mut stored_raw = TestAccount::<32>::new(address, owner, 0, 8);
		let raw = stored_raw.view();
		let result = AllocateAccount {
			account: &raw,
			payer: &payer,
			space: 8,
			owner: &owner,
			seeds,
		}
		.invoke_signed_with_rent(&[], rent)
		.unwrap_or_else(|error| panic!("allocate raw PDA: {error:?}"));
		assert_eq!(result, (address, bump));
	}

	#[test]
	fn unchecked_bump_creates_the_account_at_the_supplied_address() {
		let owner = Address::new_from_array([9; 32]);
		let seeds: &[&[u8]] = &[b"unchecked-pda"];
		let (address, bump) = crate::try_find_program_address(seeds, &owner)
			.unwrap_or_else(|| panic!("derive unchecked-pda address"));
		let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let payer = stored_payer.view();
		let state_size = size_of::<<TestState as PinaPodFixed>::Zc>();

		let mut stored = TestAccount::<32>::new(address, owner, 0, state_size);
		let mut view = stored.view();
		CreateProgramAccountWithUncheckedBump {
			account: &mut view,
			payer: &payer,
			owner: &owner,
			seeds,
			bump,
		}
		.invoke_signed_with_rent::<TestState>(&[], test_rent())
		.unwrap_or_else(|error| panic!("create with unchecked bump: {error:?}"));
		assert_eq!(stored.data[0], TestState::VALUE);
	}

	#[test]
	fn unchecked_bump_accepts_a_bump_the_canonical_builder_rejects() {
		// The behavioral difference between the two builders, spelled out: the
		// lowest valid bump is not the canonical one, and the unchecked builder
		// creates the account there because the derivation checks out.
		let owner = Address::new_from_array([9; 32]);
		let seeds: &[&[u8]] = &[b"non-canonical-seeds"];
		let (canonical_address, canonical_bump) = crate::try_find_program_address(seeds, &owner)
			.unwrap_or_else(|| panic!("derive canonical address"));

		let mut supplied = None;
		for candidate in 0..=255_u8 {
			let bump_seed = [candidate];
			if crate::create_program_address(&[seeds[0], bump_seed.as_slice()], &owner).is_ok() {
				supplied = Some(candidate);
				break;
			}
		}
		let bump = supplied.expect("at least one valid bump");
		assert_ne!(bump, canonical_bump, "need a non-canonical bump");
		let address =
			crate::create_program_address(&[seeds[0], [bump].as_slice()], &owner).expect("address");

		let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let payer = stored_payer.view();
		let state_size = size_of::<<TestState as PinaPodFixed>::Zc>();

		let mut stored_unchecked = TestAccount::<32>::new(address, owner, 0, state_size);
		let mut unchecked_view = stored_unchecked.view();
		CreateProgramAccountWithUncheckedBump {
			account: &mut unchecked_view,
			payer: &payer,
			owner: &owner,
			seeds,
			bump,
		}
		.invoke_signed_with_rent::<TestState>(&[], test_rent())
		.unwrap_or_else(|error| panic!("create at non-canonical bump: {error:?}"));
		assert_eq!(stored_unchecked.data[0], TestState::VALUE);

		// The canonical builder rejects the same setup: the supplied bump is
		// not the canonical one for these seeds.
		let mut stored_canonical = TestAccount::<32>::new(address, owner, 0, state_size);
		let mut canonical_view = stored_canonical.view();
		let rejected = CreateProgramAccountWithBump {
			account: &mut canonical_view,
			payer: &payer,
			owner: &owner,
			seeds,
			bump,
		}
		.invoke_signed_with_rent::<TestState>(&[], test_rent());
		assert_eq!(rejected, Err(ProgramError::InvalidSeeds));
		assert!(
			stored_canonical.data[..state_size]
				.iter()
				.all(|byte| *byte == 0)
		);
		assert_ne!(address, canonical_address);
	}

	#[test]
	fn unchecked_bump_rejects_a_bump_that_does_not_derive_the_address() {
		let owner = Address::new_from_array([9; 32]);
		let seeds: &[&[u8]] = &[b"wrong-bump"];
		let (address, bump) = crate::try_find_program_address(seeds, &owner)
			.unwrap_or_else(|| panic!("derive wrong-bump address"));
		let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let payer = stored_payer.view();
		let state_size = size_of::<<TestState as PinaPodFixed>::Zc>();

		let mut stored = TestAccount::<32>::new(address, owner, 0, state_size);
		let mut view = stored.view();
		let rejected = CreateProgramAccountWithUncheckedBump {
			account: &mut view,
			payer: &payer,
			owner: &owner,
			seeds,
			bump: bump ^ 1,
		}
		.invoke_signed_with_rent::<TestState>(&[], test_rent());
		assert_eq!(rejected, Err(ProgramError::InvalidSeeds));
		assert!(stored.data[..state_size].iter().all(|byte| *byte == 0));
	}

	/// A 33-byte seed hashes like a valid 32-byte seed followed by a 1-byte
	/// one. The builder must reject it itself, as it did when it checked the
	/// address with `create_program_address`.
	#[test]
	fn unchecked_bump_rejects_a_seed_longer_than_the_limit() {
		let owner = Address::new_from_array([9; 32]);
		let bytes = [3_u8; 33];
		let split: &[&[u8]] = &[&bytes[..32], &bytes[32..]];
		let (address, bump) = crate::try_find_program_address(split, &owner)
			.expect("the split seeds derive a program address");
		let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let payer = stored_payer.view();
		let state_size = size_of::<<TestState as PinaPodFixed>::Zc>();

		let mut stored = TestAccount::<32>::new(address, owner, 0, state_size);
		let mut view = stored.view();
		let rejected = CreateProgramAccountWithUncheckedBump {
			account: &mut view,
			payer: &payer,
			owner: &owner,
			seeds: &[&bytes],
			bump,
		}
		.invoke_signed_with_rent::<TestState>(&[], test_rent());
		assert_eq!(rejected, Err(ProgramError::InvalidSeeds));
		assert!(stored.data[..state_size].iter().all(|byte| *byte == 0));
	}

	#[test]
	fn fixed_pda_creation_requires_complete_valid_initialization() {
		let owner = Address::new_from_array([9; 32]);
		let seeds: &[&[u8]] = &[b"required-state"];
		let (address, bump) = crate::try_find_program_address(seeds, &owner)
			.unwrap_or_else(|| panic!("derive required-state address"));
		let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let payer = stored_payer.view();
		let state_size = size_of::<<RequiredState as PinaPodFixed>::Zc>();

		let mut stored_default = TestAccount::<32>::new(address, owner, 0, state_size);
		let mut default_state = stored_default.view();
		let default_result = CreateProgramAccountWithBump {
			account: &mut default_state,
			payer: &payer,
			owner: &owner,
			seeds,
			bump,
		}
		.invoke_signed_with_rent::<RequiredState>(&[], test_rent());
		assert_eq!(default_result, Err(ProgramError::InvalidAccountData));
		assert!(
			stored_default.data[..state_size]
				.iter()
				.all(|byte| *byte == 0)
		);

		let mut stored_initialized = TestAccount::<32>::new(address, owner, 0, state_size);
		let mut initialized_state = stored_initialized.view();
		let result = CreateProgramAccount {
			account: &mut initialized_state,
			payer: &payer,
			owner: &owner,
			seeds,
		}
		.invoke_signed_inner::<false, RequiredState, _>(
			&[],
			Some(test_rent()),
			|state, derived_bump| {
				state.mode = RequiredMode::Ready.into();
				state.bump = derived_bump;
				Ok(())
			},
		)
		.unwrap_or_else(|error| panic!("initialize required state: {error:?}"));
		assert_eq!(result, (address, bump));

		let state = RequiredState::read_exact(&stored_initialized.data[..state_size])
			.unwrap_or_else(|error| panic!("read required state: {error:?}"));
		assert_eq!(state.discriminator, RequiredState::VALUE);
		assert!(state.mode.is(RequiredMode::Ready));
		assert_eq!(state.bump, bump);
	}

	#[cfg(all(feature = "account-resize", feature = "compact"))]
	#[test]
	fn compact_pda_builder_executes_with_calculated_rent() {
		let owner = Address::new_from_array([9; 32]);
		let seeds: &[&[u8]] = &[b"compact-state"];
		let (address, bump) = crate::try_find_program_address(seeds, &owner)
			.unwrap_or_else(|| panic!("derive compact test address"));
		let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let payer = stored_payer.view();
		let initial_size = TestCompactState::HEADER_SIZE + 2 * size_of::<u64>();
		let mut stored_state = TestAccount::<64>::new(address, owner, 0, initial_size);
		let mut state = stored_state.view();

		let result = CreateCompactProgramAccount {
			account: &mut state,
			payer: &payer,
			owner: &owner,
			seeds,
			space: initial_size,
		}
		.invoke_signed_with_rent::<TestCompactState, _>(&[], test_rent(), |derived_bump| {
			TestCompactStatePatch::new().value(derived_bump)
		})
		.unwrap_or_else(|error| panic!("create compact PDA: {error:?}"));

		assert_eq!(result, (address, bump));
		assert_eq!(state.data_len(), initial_size);
		let data = state
			.try_borrow()
			.unwrap_or_else(|error| panic!("borrow compact state: {error:?}"));
		let compact = TestCompactState::try_from_bytes(&data)
			.unwrap_or_else(|error| panic!("validate compact state: {error:?}"));
		assert!(TestCompactState::matches_discriminator(&data));
		assert_eq!(compact.value, bump);
		assert!(compact.items().is_empty());
		drop(compact);
		drop(data);

		let mut data = state
			.try_borrow_mut()
			.unwrap_or_else(|error| panic!("mutably borrow compact state: {error:?}"));
		let values = [crate::PodU64::from(8), crate::PodU64::from(13)];
		assert_eq!(
			TestCompactState::update(
				&mut data,
				&TestCompactStatePatch::new().value(4).replace_items(&values),
			)
			.unwrap_or_else(|error| panic!("update compact state: {error:?}")),
			initial_size
		);
	}

	#[cfg(all(
		feature = "account-resize",
		feature = "compact",
		feature = "validation"
	))]
	#[test]
	fn compact_pda_builder_clears_storage_after_application_validation_fails() {
		let owner = Address::new_from_array([9; 32]);
		let seeds: &[&[u8]] = &[b"validated-compact-state"];
		let (address, _) = crate::try_find_program_address(seeds, &owner)
			.unwrap_or_else(|| panic!("derive validated compact test address"));
		let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let payer = stored_payer.view();
		let initial_size = ValidatedTestCompactState::HEADER_SIZE;
		let mut stored_state = TestAccount::<64>::new(address, owner, 0, initial_size);
		let mut state = stored_state.view();

		let result = CreateCompactProgramAccount {
			account: &mut state,
			payer: &payer,
			owner: &owner,
			seeds,
			space: initial_size,
		}
		.invoke_signed_with_rent::<ValidatedTestCompactState, _>(&[], test_rent(), |_| {
			ValidatedTestCompactStatePatch::new().value(7)
		});

		assert_eq!(result, Err(ProgramError::Custom(71)));
		assert!(
			stored_state.data[..initial_size]
				.iter()
				.all(|byte| *byte == 0)
		);
	}

	#[cfg(all(feature = "account-resize", feature = "compact"))]
	#[test]
	fn compact_explicit_bump_creation_rejects_a_patch_storing_a_different_bump() {
		let owner = Address::new_from_array([9; 32]);
		let seeds: &[&[u8]] = &[SEED_TEST_COMPACT_BUMP];
		let (address, bump) = crate::try_find_program_address(seeds, &owner)
			.expect("derive compact bump test address");
		let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let payer = stored_payer.view();
		let initial_size = TestCompactBumpState::HEADER_SIZE;
		let mut stored_state = TestAccount::<64>::new(address, owner, 0, initial_size);
		let mut state = stored_state.view();

		let result = CreateCompactProgramAccountWithBump {
			account: &mut state,
			payer: &payer,
			owner: &owner,
			seeds,
			bump,
			patch: TestCompactBumpStatePatch::new()
				.value(3)
				.bump(bump.wrapping_sub(1)),
			space: initial_size,
		}
		.invoke_signed_with_rent::<TestCompactBumpState>(&[], test_rent());

		assert_eq!(
			result,
			Err(ProgramError::Custom(
				PinaProgramError::StoredBumpMismatch as u32
			))
		);
		assert!(
			stored_state.data[..initial_size]
				.iter()
				.all(|byte| *byte == 0)
		);
	}

	#[cfg(all(feature = "account-resize", feature = "compact"))]
	#[test]
	fn compact_explicit_bump_creation_accepts_a_patch_storing_the_derived_bump() {
		let owner = Address::new_from_array([9; 32]);
		let seeds: &[&[u8]] = &[SEED_TEST_COMPACT_BUMP];
		let (address, bump) = crate::try_find_program_address(seeds, &owner)
			.expect("derive compact bump test address");
		let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let payer = stored_payer.view();
		let initial_size = TestCompactBumpState::HEADER_SIZE;
		let mut stored_state = TestAccount::<64>::new(address, owner, 0, initial_size);
		let mut state = stored_state.view();

		CreateCompactProgramAccountWithBump {
			account: &mut state,
			payer: &payer,
			owner: &owner,
			seeds,
			bump,
			patch: TestCompactBumpStatePatch::new().value(3).bump(bump),
			space: initial_size,
		}
		.invoke_signed_with_rent::<TestCompactBumpState>(&[], test_rent())
		.expect("create compact bump PDA");

		let data = state.try_borrow().expect("borrow compact state");
		let compact = TestCompactBumpState::try_from_bytes(&data).expect("read compact state");
		assert_eq!(compact.bump, bump);
		assert_eq!(compact.value, 3);
	}

	#[cfg(all(feature = "account-resize", feature = "compact"))]
	#[test]
	fn compact_stored_bump_reads_the_header_byte_without_validating() {
		// The read is a direct offset load, so only a slice too short to hold
		// the header errors; the bump field always follows at least the
		// discriminator and the `value` field, so one byte cannot reach it.
		assert_eq!(
			<TestCompactBumpState as PinaCompactStoredBump>::stored_bump(&[0; 1]),
			Err(ProgramError::InvalidAccountData)
		);

		let mut storage = [0; TestCompactBumpState::HEADER_SIZE];
		<TestCompactBumpState as PinaCompactAccount>::initialize(
			&mut storage,
			&TestCompactBumpStatePatch::new().value(1).bump(254),
		)
		.expect("initialize compact bump state");
		assert_eq!(
			<TestCompactBumpState as PinaCompactStoredBump>::stored_bump(&storage),
			Ok(254)
		);
		// Even a cleared buffer returns the byte at the field's offset rather
		// than re-validating the discriminator: creation only compares the
		// value, and the data it passes was just committed by `initialize`.
		assert_eq!(
			<TestCompactBumpState as PinaCompactStoredBump>::stored_bump(
				&[0; TestCompactBumpState::HEADER_SIZE]
			),
			Ok(0)
		);
	}

	#[test]
	fn fixed_creation_builder_rejects_non_empty_target() {
		let owner = Address::new_from_array([9; 32]);
		let seeds: &[&[u8]] = &[b"occupied-state"];
		let (address, bump) = crate::try_find_program_address(seeds, &owner)
			.unwrap_or_else(|| panic!("derive occupied-state address"));
		let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let payer = stored_payer.view();
		let state_size = size_of::<<TestState as PinaPodFixed>::Zc>();

		let mut stored_state = TestAccount::<32>::new(address, owner, 0, state_size);
		stored_state.data[0] = TestState::VALUE;
		let mut state = stored_state.view();

		let result = CreateProgramAccountWithBump {
			account: &mut state,
			payer: &payer,
			owner: &owner,
			seeds,
			bump,
		}
		.invoke_signed_with_rent::<TestState>(&[], test_rent());

		assert_eq!(result, Err(ProgramError::AccountAlreadyInitialized));
		assert_eq!(stored_state.data[0], TestState::VALUE);
	}

	#[cfg(all(feature = "account-resize", feature = "compact"))]
	#[test]
	fn compact_creation_builder_rejects_non_empty_target() {
		let owner = Address::new_from_array([9; 32]);
		let seeds: &[&[u8]] = &[b"occupied-compact"];
		let (address, _) = crate::try_find_program_address(seeds, &owner)
			.unwrap_or_else(|| panic!("derive occupied-compact address"));
		let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let payer = stored_payer.view();
		let initial_size = TestCompactState::HEADER_SIZE;

		let mut stored_state = TestAccount::<64>::new(address, owner, 0, initial_size);
		stored_state.data[0] = 1;
		let mut state = stored_state.view();

		let result = CreateCompactProgramAccount {
			account: &mut state,
			payer: &payer,
			owner: &owner,
			seeds,
			space: initial_size,
		}
		.invoke_signed_with_rent::<TestCompactState, _>(&[], test_rent(), |_| {
			TestCompactStatePatch::new().value(7)
		});

		assert_eq!(result, Err(ProgramError::AccountAlreadyInitialized));
		assert_eq!(stored_state.data[0], 1);
	}

	#[cfg(all(feature = "account-resize", feature = "compact"))]
	#[test]
	fn compact_update_builder_grows_before_applying_the_patch() {
		let owner = Address::new_from_array([9; 32]);
		let target_size = TestCompactState::projected_bytes(2)
			.unwrap_or_else(|error| panic!("calculate compact target: {error:?}"));
		let mut stored_account = TestAccount::<64>::new(
			Address::new_from_array([1; 32]),
			owner,
			1,
			TestCompactState::MIN_SIZE,
		);
		let mut stored_rent_account =
			TestAccount::<0>::new(Address::new_from_array([2; 32]), owner, 1_000, 0);
		let mut account = stored_account.view();
		let mut rent_account = stored_rent_account.view();
		let items = [crate::PodU64::from(8), crate::PodU64::from(13)];
		let initial_lamports = account.lamports() + rent_account.lamports();

		{
			let mut data = account
				.try_borrow_mut()
				.unwrap_or_else(|error| panic!("borrow compact state: {error:?}"));
			TestCompactState::initialize(&mut data, &TestCompactStatePatch::new())
				.unwrap_or_else(|error| panic!("initialize compact state: {error:?}"));
		}

		let encoded_len = UpdateResizableAccount {
			account: &mut account,
			rent_account: &mut rent_account,
			program_id: &owner,
			patch: TestCompactStatePatch::new().value(21).replace_items(&items),
		}
		.invoke_signed_with_rent::<TestCompactState>(&[], test_rent())
		.unwrap_or_else(|error| panic!("grow compact state: {error:?}"));

		assert_eq!(encoded_len, target_size);
		assert_eq!(account.data_len(), target_size);
		assert_eq!(
			account.lamports() + rent_account.lamports(),
			initial_lamports
		);
		account
			.with_compact_account::<TestCompactState, _>(&owner, |state| {
				assert_eq!(state.value, 21);
				assert_eq!(state.items(), items);

				Ok(())
			})
			.unwrap_or_else(|error| panic!("read grown compact state: {error:?}"));
	}

	#[cfg(all(
		feature = "account-resize",
		feature = "compact",
		feature = "validation"
	))]
	#[test]
	fn compact_update_builder_validates_the_completed_representation() {
		let owner = Address::new_from_array([9; 32]);
		let mut stored_account = TestAccount::<64>::new(
			Address::new_from_array([1; 32]),
			owner,
			1,
			ValidatedTestCompactState::MIN_SIZE,
		);
		let mut stored_rent_account =
			TestAccount::<0>::new(Address::new_from_array([2; 32]), owner, 1_000, 0);
		let mut account = stored_account.view();
		let mut rent_account = stored_rent_account.view();
		{
			let mut data = account
				.try_borrow_mut()
				.unwrap_or_else(|error| panic!("borrow compact state: {error:?}"));
			ValidatedTestCompactState::initialize(
				&mut data,
				&ValidatedTestCompactStatePatch::new().value(1),
			)
			.unwrap_or_else(|error| panic!("initialize compact state: {error:?}"));
		}

		let result = UpdateResizableAccount {
			account: &mut account,
			rent_account: &mut rent_account,
			program_id: &owner,
			patch: ValidatedTestCompactStatePatch::new().value(7),
		}
		.invoke_signed_with_rent::<ValidatedTestCompactState>(&[], test_rent());

		assert_eq!(result, Err(ProgramError::Custom(71)));
	}

	#[cfg(all(feature = "account-resize", feature = "compact"))]
	#[test]
	fn compact_update_builder_shrinks_after_applying_the_patch() {
		let owner = Address::new_from_array([9; 32]);
		let initial_size = TestCompactState::projected_bytes(2)
			.unwrap_or_else(|error| panic!("calculate initial compact size: {error:?}"));
		let mut stored_account =
			TestAccount::<64>::new(Address::new_from_array([1; 32]), owner, 1_000, initial_size);
		let mut stored_rent_account =
			TestAccount::<0>::new(Address::new_from_array([2; 32]), owner, 1, 0);
		let mut account = stored_account.view();
		let mut rent_account = stored_rent_account.view();
		let items = [crate::PodU64::from(8), crate::PodU64::from(13)];
		let initial_lamports = account.lamports() + rent_account.lamports();
		let initial_rent_lamports = rent_account.lamports();

		{
			let mut data = account
				.try_borrow_mut()
				.unwrap_or_else(|error| panic!("borrow compact state: {error:?}"));
			TestCompactState::initialize(
				&mut data,
				&TestCompactStatePatch::new().replace_items(&items),
			)
			.unwrap_or_else(|error| panic!("commit compact items: {error:?}"));
		}

		let encoded_len = UpdateResizableAccount {
			account: &mut account,
			rent_account: &mut rent_account,
			program_id: &owner,
			patch: TestCompactStatePatch::new().replace_items(&[]),
		}
		.invoke_signed_with_rent::<TestCompactState>(&[], test_rent())
		.unwrap_or_else(|error| panic!("shrink compact state: {error:?}"));

		assert_eq!(encoded_len, TestCompactState::MIN_SIZE);
		assert_eq!(account.data_len(), TestCompactState::MIN_SIZE);
		assert_eq!(
			account.lamports() + rent_account.lamports(),
			initial_lamports
		);
		assert!(rent_account.lamports() > initial_rent_lamports);
	}

	#[cfg(all(feature = "account-resize", feature = "compact"))]
	#[test]
	fn compact_update_builder_skips_realloc_for_an_unchanged_size() {
		let owner = Address::new_from_array([9; 32]);
		let mut stored_account = TestAccount::<64>::new(
			Address::new_from_array([1; 32]),
			owner,
			1,
			TestCompactState::MIN_SIZE,
		);
		let mut stored_rent_account =
			TestAccount::<0>::new(Address::new_from_array([2; 32]), owner, 1, 0);
		let mut account = stored_account.view();
		let mut rent_account = stored_rent_account.view();

		{
			let mut data = account
				.try_borrow_mut()
				.unwrap_or_else(|error| panic!("borrow compact state: {error:?}"));
			TestCompactState::initialize(&mut data, &TestCompactStatePatch::new())
				.unwrap_or_else(|error| panic!("initialize compact state: {error:?}"));
		}

		let empty_seeds: [Seed<'_>; 0] = [];
		let signer = Signer::from(&empty_seeds);
		let encoded_len = UpdateResizableAccount {
			account: &mut account,
			rent_account: &mut rent_account,
			program_id: &owner,
			patch: TestCompactStatePatch::new().value(55),
		}
		.invoke_signed::<TestCompactState>(&[signer])
		.unwrap_or_else(|error| panic!("update compact state: {error:?}"));

		assert_eq!(encoded_len, TestCompactState::MIN_SIZE);
		assert_eq!(account.data_len(), TestCompactState::MIN_SIZE);
	}

	#[cfg(all(feature = "account-resize", feature = "compact"))]
	#[test]
	fn compact_update_builder_rejects_a_patch_over_capacity() {
		let owner = Address::new_from_array([9; 32]);
		let mut stored_account = TestAccount::<64>::new(
			Address::new_from_array([1; 32]),
			owner,
			1,
			TestCompactState::MIN_SIZE,
		);
		let mut stored_rent_account =
			TestAccount::<0>::new(Address::new_from_array([2; 32]), owner, 1, 0);
		let mut account = stored_account.view();
		let mut rent_account = stored_rent_account.view();

		{
			let mut data = account
				.try_borrow_mut()
				.unwrap_or_else(|error| panic!("borrow compact state: {error:?}"));
			TestCompactState::initialize(&mut data, &TestCompactStatePatch::new())
				.unwrap_or_else(|error| panic!("initialize compact state: {error:?}"));
		}

		let items = [
			crate::PodU64::from(1),
			crate::PodU64::from(2),
			crate::PodU64::from(3),
			crate::PodU64::from(5),
			crate::PodU64::from(8),
		];
		let result = UpdateResizableAccount {
			account: &mut account,
			rent_account: &mut rent_account,
			program_id: &owner,
			patch: TestCompactStatePatch::new().replace_items(&items),
		}
		.invoke::<TestCompactState>();

		assert_eq!(result, Err(ProgramError::InvalidAccountData));
		assert_eq!(account.data_len(), TestCompactState::MIN_SIZE);
	}

	#[cfg(all(feature = "account-resize", feature = "compact"))]
	#[test]
	fn compact_update_builder_rejects_malformed_source_before_moving_rent() {
		let owner = Address::new_from_array([9; 32]);
		let mut stored_account = TestAccount::<64>::new(
			Address::new_from_array([1; 32]),
			owner,
			1,
			TestCompactState::MIN_SIZE,
		);
		let mut stored_rent_account =
			TestAccount::<0>::new(Address::new_from_array([2; 32]), owner, 1_000, 0);
		let mut account = stored_account.view();
		let mut rent_account = stored_rent_account.view();
		{
			let mut data = account
				.try_borrow_mut()
				.unwrap_or_else(|error| panic!("borrow compact state: {error:?}"));
			data.fill(u8::MAX);
			TestCompactState::write_discriminator(&mut data);
		}
		let original_data = stored_account.data;
		let original_lamports = (account.lamports(), rent_account.lamports());

		let result = UpdateResizableAccount {
			account: &mut account,
			rent_account: &mut rent_account,
			program_id: &owner,
			patch: TestCompactStatePatch::new().value(34),
		}
		.invoke::<TestCompactState>();

		assert_eq!(result, Err(ProgramError::InvalidAccountData));
		assert_eq!(stored_account.data, original_data);
		assert_eq!(
			(account.lamports(), rent_account.lamports()),
			original_lamports
		);
	}

	#[cfg(all(feature = "account-resize", feature = "compact"))]
	#[test]
	fn compact_update_builder_propagates_growth_and_shrink_realloc_failures() {
		let owner = Address::new_from_array([9; 32]);
		let grown_size = TestCompactState::projected_bytes(1)
			.unwrap_or_else(|error| panic!("calculate grown compact size: {error:?}"));
		let mut stored_growth_account = TestAccount::<64>::new(
			Address::new_from_array([1; 32]),
			owner,
			1,
			TestCompactState::MIN_SIZE,
		);
		let mut stored_empty_rent_account =
			TestAccount::<0>::new(Address::new_from_array([2; 32]), owner, 0, 0);
		let mut growth_account = stored_growth_account.view();
		let mut empty_rent_account = stored_empty_rent_account.view();
		{
			let mut data = growth_account
				.try_borrow_mut()
				.unwrap_or_else(|error| panic!("borrow growth state: {error:?}"));
			TestCompactState::initialize(&mut data, &TestCompactStatePatch::new())
				.unwrap_or_else(|error| panic!("initialize growth state: {error:?}"));
		}
		let item = [crate::PodU64::from(8)];
		let growth = UpdateResizableAccount {
			account: &mut growth_account,
			rent_account: &mut empty_rent_account,
			program_id: &owner,
			patch: TestCompactStatePatch::new().replace_items(&item),
		}
		.invoke_signed_with_rent::<TestCompactState>(
			&[],
			Rent::from_bytes(&u64::MAX.to_le_bytes())
				.unwrap_or_else(|error| panic!("overflowing test rent: {error:?}")),
		);
		assert!(growth.is_err());
		assert_eq!(growth_account.data_len(), TestCompactState::MIN_SIZE);

		let mut stored_shrink_account =
			TestAccount::<64>::new(Address::new_from_array([3; 32]), owner, 1_000, grown_size);
		let mut stored_full_rent_account =
			TestAccount::<0>::new(Address::new_from_array([4; 32]), owner, u64::MAX, 0);
		let mut shrink_account = stored_shrink_account.view();
		let mut full_rent_account = stored_full_rent_account.view();
		{
			let mut data = shrink_account
				.try_borrow_mut()
				.unwrap_or_else(|error| panic!("borrow shrink state: {error:?}"));
			TestCompactState::initialize(
				&mut data,
				&TestCompactStatePatch::new().replace_items(&item),
			)
			.unwrap_or_else(|error| panic!("commit shrink item: {error:?}"));
		}
		let shrink = UpdateResizableAccount {
			account: &mut shrink_account,
			rent_account: &mut full_rent_account,
			program_id: &owner,
			patch: TestCompactStatePatch::new().replace_items(&[]),
		}
		.invoke_signed_with_rent::<TestCompactState>(&[], test_rent());
		assert_eq!(shrink, Err(ProgramError::ArithmeticOverflow));
	}

	/// SEC-34: the resizable update builder must fail closed in release builds
	/// when its size preflight and its writer disagree, instead of persisting an
	/// allocation sized for the prediction while the bytes encode another
	/// length. A real generated account cannot disagree with itself, so this
	/// hand-written account simulates the only failure mode the guard exists
	/// for — a generator or dependency regression — by predicting one byte more
	/// than its commit produces.
	#[cfg(all(feature = "account-resize", feature = "compact"))]
	#[test]
	fn compact_update_builder_rejects_a_preflight_commit_length_disagreement() {
		use compact_cpi_state::TestCompactStateRef;

		use crate::PinaCompactAccount;
		use crate::PinaCompactPatch;
		use crate::PinaPodCompact;
		use crate::PinaPodPatch;

		/// A patch newtype delegating to the generated patch, retargeted to
		/// [`MisPredictingState`].
		struct MisPredictingPatch<'a>(TestCompactStatePatch<'a>);

		impl PinaPodPatch<MisPredictingState> for MisPredictingPatch<'_> {
			fn updated_len(&self, data: &[u8]) -> Result<usize, PinaPodError> {
				self.0.updated_len(data)
			}

			fn update(&self, data: &mut [u8]) -> Result<usize, PinaPodError> {
				self.0.update(data)
			}

			fn initialize(&self, data: &mut [u8]) -> Result<usize, PinaPodError> {
				self.0.initialize(data)
			}
		}

		/// A compact account that predicts its encoded length one byte over
		/// what its writer commits, standing in for a codegen regression.
		struct MisPredictingState;

		impl PinaPod for MisPredictingState {}

		unsafe impl PinaPodCompact for MisPredictingState {
			type Header = <TestCompactState as PinaPodCompact>::Header;

			const HEADER_SIZE: usize = TestCompactState::HEADER_SIZE;
			const MAX_SIZE: usize = TestCompactState::MAX_SIZE;
			const MIN_SIZE: usize = TestCompactState::MIN_SIZE;
			const TAIL_ALIGNMENT: usize = TestCompactState::TAIL_ALIGNMENT;

			fn validate(data: &[u8]) -> Result<(), PinaPodError> {
				TestCompactState::validate(data)
			}
		}

		impl HasDiscriminator for MisPredictingState {
			type Type = <TestCompactState as HasDiscriminator>::Type;

			const VALUE: Self::Type = TestCompactState::VALUE;
		}

		impl PinaCompactAccount for MisPredictingState {
			type Patch<'patch>
				= MisPredictingPatch<'patch>
			where
				Self: 'patch;
			type Ref<'data>
				= TestCompactStateRef<'data>
			where
				Self: 'data;

			fn try_from_bytes(data: &[u8]) -> Result<Self::Ref<'_>, ProgramError> {
				TestCompactState::try_from_bytes(data)
			}

			fn updated_len(data: &[u8], patch: &Self::Patch<'_>) -> Result<usize, ProgramError> {
				// One full tail slot more than the commit will produce: an
				// invalid-size lie would be caught by the size gate before the
				// disagreement guard runs.
				TestCompactState::updated_len(data, &patch.0)
					.map(|length| length + usize::from(TestCompactState::TAIL_ALIGNMENT))
					.map_err(|_| ProgramError::InvalidAccountData)
			}

			fn update(data: &mut [u8], patch: &Self::Patch<'_>) -> Result<usize, ProgramError> {
				TestCompactState::update(data, &patch.0)
			}

			fn initialize(data: &mut [u8], patch: &Self::Patch<'_>) -> Result<usize, ProgramError> {
				TestCompactState::initialize(data, &patch.0)
			}
		}

		impl PinaCompactPatch<MisPredictingState> for MisPredictingPatch<'_> {
			fn as_pina_patch(&self) -> &MisPredictingPatch<'_> {
				self
			}
		}

		let owner = Address::new_from_array([9; 32]);
		let mut stored_account = TestAccount::<64>::new(
			Address::new_from_array([1; 32]),
			owner,
			1_000,
			TestCompactState::MIN_SIZE,
		);
		let mut stored_rent_account =
			TestAccount::<0>::new(Address::new_from_array([2; 32]), owner, 1_000, 0);
		let mut account = stored_account.view();
		let mut rent_account = stored_rent_account.view();
		{
			let mut data = account.try_borrow_mut().expect("borrow compact state");
			TestCompactState::initialize(&mut data, &TestCompactStatePatch::new())
				.expect("initialize compact state");
		}
		// The prediction rounds the appended item up one extra tail slot, so
		// the account is grown to a size the commit never fills and the
		// preflight-versus-commit guard must refuse the whole update.
		let items = [crate::PodU64::from(8)];
		let result = UpdateResizableAccount {
			account: &mut account,
			rent_account: &mut rent_account,
			program_id: &owner,
			patch: MisPredictingPatch(TestCompactStatePatch::new().replace_items(&items)),
		}
		.invoke_signed_with_rent::<MisPredictingState>(&[], test_rent());

		// The guard is the last line of defense: the account was already grown
		// to the predicted size and the commit wrote its shorter encoding, so
		// a host fixture keeps the intermediate state instead of rolling it
		// back. The returned error is what fails the instruction, and Solana
		// rolls the realloc and the patch back with the rest of the
		// transaction — the allocation sized for the prediction is exactly
		// what the runtime undoes.
		assert_eq!(result, Err(ProgramError::InvalidAccountData));
		assert_eq!(
			account.data_len(),
			TestCompactState::MIN_SIZE + 2 * usize::from(TestCompactState::TAIL_ALIGNMENT),
			"the account grew to the predicted size before the guard refused it"
		);

		// Exercise the delegation surface the builder path does not reach, so
		// the wrapper stays honest about forwarding every trait method to the
		// generated account it stands in for.
		let patch = MisPredictingPatch(TestCompactStatePatch::new().value(3));
		let mut stored = TestAccount::<64>::new(
			Address::new_from_array([3; 32]),
			owner,
			1,
			TestCompactState::MIN_SIZE,
		);
		{
			let mut view = stored.view();
			let mut data = view.try_borrow_mut().expect("borrow state");
			TestCompactState::initialize(&mut data, &TestCompactStatePatch::new())
				.expect("initialize wrapper fixture");
		}
		let data: [u8; 64] = stored.data;
		let storage = &data[..TestCompactState::MIN_SIZE];
		assert!(<MisPredictingState as HasDiscriminator>::matches_discriminator(storage));
		assert_eq!(
			<MisPredictingState as PinaPodCompact>::validate(storage),
			TestCompactState::validate(storage)
		);
		let reference =
			MisPredictingState::try_from_bytes(storage).expect("decode through the wrapper");
		assert_eq!(reference.value, 0);

		let mut scratch = [0_u8; 64];
		scratch[..storage.len()].copy_from_slice(storage);
		let scratch = &mut scratch[..storage.len()];
		let predicted = PinaPodPatch::<MisPredictingState>::updated_len(&patch, storage)
			.expect("patch preflight");
		let committed =
			PinaPodPatch::<MisPredictingState>::update(&patch, scratch).expect("patch commit");
		assert_eq!(predicted, committed);

		let fresh_buffer = &mut [0_u8; 64];
		let fresh = &mut fresh_buffer[..TestCompactState::MIN_SIZE];
		let initialized = PinaPodPatch::<MisPredictingState>::initialize(&patch, fresh)
			.expect("patch initialize");
		assert_eq!(initialized, TestCompactState::MIN_SIZE);

		let wrapper_buffer = &mut [0_u8; 64];
		wrapper_buffer[..storage.len()].copy_from_slice(storage);
		let wrapper_scratch = &mut wrapper_buffer[..storage.len()];
		let wrapper_initialized =
			MisPredictingState::initialize(wrapper_scratch, &patch).expect("account initialize");
		assert_eq!(wrapper_initialized, TestCompactState::MIN_SIZE);
	}

	#[test]
	fn prefunded_pda_allocation_builds_the_prefund_cpi() {
		let owner = Address::new_from_array([9; 32]);
		let seeds: &[&[u8]] = &[b"prefunded"];
		let (address, bump) = crate::try_find_program_address(seeds, &owner)
			.unwrap_or_else(|| panic!("derive prefunded address"));
		let mut stored_target = TestAccount::<32>::new(address, owner, 1, 8);
		let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let target = stored_target.view();
		let payer = stored_payer.view();
		let empty_seeds: [Seed<'_>; 0] = [];
		let extra_signer = Signer::from(&empty_seeds);

		AllocateAccountWithNonCanonicalBump {
			account: &target,
			payer: &payer,
			space: 8,
			owner: &owner,
			seeds,
			bump,
		}
		.invoke_signed_with_rent(&[extra_signer], test_rent())
		.unwrap_or_else(|error| panic!("allocate prefunded PDA: {error:?}"));

		let rent = test_rent();
		let fully_funded = rent
			.try_minimum_balance(8)
			.unwrap_or_else(|error| panic!("calculate full funding: {error:?}"));
		let mut stored_funded = TestAccount::<32>::new(address, owner, fully_funded, 8);
		let funded = stored_funded.view();
		AllocateAccountWithNonCanonicalBump {
			account: &funded,
			payer: &payer,
			space: 8,
			owner: &owner,
			seeds,
			bump,
		}
		.invoke_signed_with_rent(&[], rent)
		.unwrap_or_else(|error| panic!("allocate fully funded PDA: {error:?}"));
	}

	/// Every seed count the runtime accepts routes through one of the spine's
	/// seed-array capacities. Each must derive, sign for, and allocate the PDA
	/// on both the derive-and-check and the already-proven paths, with and
	/// without extra signers, and must still reject a mismatched address.
	#[test]
	fn pda_allocation_covers_every_seed_capacity() {
		let owner = Address::new_from_array([9; 32]);
		let seed_bytes: [[u8; 1]; MAX_SEEDS - 1] =
			core::array::from_fn(|index| [u8::try_from(index).unwrap_or(u8::MAX)]);
		let all_seeds: [&[u8]; MAX_SEEDS - 1] =
			core::array::from_fn(|index| seed_bytes[index].as_slice());
		let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let payer = stored_payer.view();
		let empty_seeds: [Seed<'_>; 0] = [];
		let extra_signer = Signer::from(&empty_seeds);
		let signer_lists: [&[Signer<'_, '_>]; 2] = [&[], core::slice::from_ref(&extra_signer)];

		for count in 1..MAX_SEEDS {
			let seeds = &all_seeds[..count];
			let found = crate::try_find_program_address(seeds, &owner);
			assert!(found.is_some(), "derive the {count}-seed address");
			let (address, bump) = found.unwrap_or_default();

			for signers in signer_lists {
				let mut stored_derived = TestAccount::<8>::new(address, owner, 0, 0);
				let derived = stored_derived.view();
				let result = AllocateAccountWithNonCanonicalBump {
					account: &derived,
					payer: &payer,
					space: 8,
					owner: &owner,
					seeds,
					bump,
				}
				.invoke_signed_with_rent(signers, test_rent());
				assert_eq!(result, Ok(()), "derive and allocate {count} seeds");

				let mut stored_proven = TestAccount::<8>::new(address, owner, 0, 0);
				let proven = stored_proven.view();
				let result = AllocateAccountWithNonCanonicalBump {
					account: &proven,
					payer: &payer,
					space: 8,
					owner: &owner,
					seeds,
					bump,
				}
				.invoke_signed_inner_validated::<false>(signers, Some(test_rent()));
				assert_eq!(result, Ok(()), "allocate {count} proven seeds");

				let mut stored_shared = TestAccount::<8>::new(address, owner, 0, 0);
				let shared = stored_shared.view();
				let result = AllocateAccountWithNonCanonicalBump {
					account: &shared,
					payer: &payer,
					space: 8,
					owner: &owner,
					seeds,
					bump,
				}
				.invoke_signed_inner_validated_at_full_capacity::<false>(
					signers,
					Some(test_rent()),
				);
				assert_eq!(result, Ok(()), "allocate {count} shared-path seeds");

				let mut stored_mismatch =
					TestAccount::<8>::new(Address::new_from_array([7; 32]), owner, 0, 0);
				let mismatch = stored_mismatch.view();
				let rejected = AllocateAccountWithNonCanonicalBump {
					account: &mismatch,
					payer: &payer,
					space: 8,
					owner: &owner,
					seeds,
					bump,
				}
				.invoke_signed_with_rent(signers, test_rent());
				assert_eq!(rejected, Err(ProgramError::InvalidSeeds), "{count} seeds");
			}
		}
	}

	/// Every entry into the allocation spine rejects a seed list that leaves no
	/// room for the bump, before any capacity is chosen.
	#[test]
	fn pda_allocation_rejects_seed_lists_without_room_for_the_bump() {
		let owner = Address::new_from_array([9; 32]);
		let seeds: [&[u8]; MAX_SEEDS] = [b"seed"; MAX_SEEDS];
		let mut stored_target =
			TestAccount::<8>::new(Address::new_from_array([2; 32]), owner, 0, 0);
		let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let target = stored_target.view();
		let payer = stored_payer.view();
		let allocate = AllocateAccountWithNonCanonicalBump {
			account: &target,
			payer: &payer,
			space: 8,
			owner: &owner,
			seeds: &seeds,
			bump: 255,
		};

		assert_eq!(
			allocate.invoke_signed_with_rent(&[], test_rent()),
			Err(ProgramError::InvalidSeeds)
		);
		assert_eq!(
			allocate.invoke_signed_inner_validated::<false>(&[], Some(test_rent())),
			Err(ProgramError::InvalidSeeds)
		);
		assert_eq!(
			allocate
				.invoke_signed_inner_validated_at_full_capacity::<false>(&[], Some(test_rent())),
			Err(ProgramError::InvalidSeeds)
		);
	}

	/// Every entry into the allocation spine rejects a signer list that leaves
	/// no room for the target's own signer.
	#[test]
	fn pda_allocation_rejects_signer_lists_without_room_for_the_target() {
		let owner = Address::new_from_array([9; 32]);
		let seeds: &[&[u8]] = &[b"seed"];
		let mut stored_target =
			TestAccount::<8>::new(Address::new_from_array([2; 32]), owner, 0, 0);
		let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let target = stored_target.view();
		let payer = stored_payer.view();
		let empty_seeds: [Seed<'_>; 0] = [];
		let signers: [Signer<'_, '_>; MAX_CPI_SIGNERS] =
			core::array::from_fn(|_| Signer::from(&empty_seeds));
		let allocate = AllocateAccountWithNonCanonicalBump {
			account: &target,
			payer: &payer,
			space: 8,
			owner: &owner,
			seeds,
			bump: 255,
		};

		assert_eq!(
			allocate.invoke_signed_with_rent(&signers, test_rent()),
			Err(ProgramError::InvalidArgument)
		);
		assert_eq!(
			allocate.invoke_signed_inner_validated::<false>(&signers, Some(test_rent())),
			Err(ProgramError::InvalidArgument)
		);
		assert_eq!(
			allocate.invoke_signed_inner_validated_at_full_capacity::<false>(
				&signers,
				Some(test_rent())
			),
			Err(ProgramError::InvalidArgument)
		);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn realloc_growth_executes_rent_transfer_and_resize() {
		let owner = Address::new_from_array([9; 32]);
		let mut stored_account =
			TestAccount::<32>::new(Address::new_from_array([1; 32]), owner, 1, 8);
		let mut stored_rent_account =
			TestAccount::<0>::new(Address::new_from_array([2; 32]), owner, 1, 0);
		let mut account = stored_account.view();
		let mut rent_account = stored_rent_account.view();

		realloc_account_inner_with_rent(
			&mut account,
			16,
			&mut rent_account,
			&owner,
			&[],
			Some(&test_rent()),
		)
		.unwrap_or_else(|error| panic!("grow account: {error:?}"));

		assert_eq!(account.data_len(), 16);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn realloc_prefunded_growth_resizes_without_moving_lamports() {
		let owner = Address::new_from_array([9; 32]);
		let mut stored_account =
			TestAccount::<32>::new(Address::new_from_array([1; 32]), owner, 1_000, 8);
		let mut stored_rent_account =
			TestAccount::<0>::new(Address::new_from_array([2; 32]), owner, 1, 0);
		let mut account = stored_account.view();
		let mut rent_account = stored_rent_account.view();

		realloc_account_inner_with_rent(
			&mut account,
			16,
			&mut rent_account,
			&owner,
			&[],
			Some(&test_rent()),
		)
		.unwrap_or_else(|error| panic!("grow prefunded account: {error:?}"));

		assert_eq!(account.data_len(), 16);
		assert_eq!(account.lamports(), 1_000);
		assert_eq!(rent_account.lamports(), 1);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn realloc_shrink_returns_excess_rent_and_resizes() {
		let owner = Address::new_from_array([9; 32]);
		let mut stored_account =
			TestAccount::<32>::new(Address::new_from_array([1; 32]), owner, 1_000, 16);
		let mut stored_rent_account =
			TestAccount::<0>::new(Address::new_from_array([2; 32]), owner, 1, 0);
		let mut account = stored_account.view();
		let mut rent_account = stored_rent_account.view();
		let initial_total = account.lamports() + rent_account.lamports();

		realloc_account_inner_with_rent(
			&mut account,
			8,
			&mut rent_account,
			&owner,
			&[],
			Some(&test_rent()),
		)
		.unwrap_or_else(|error| panic!("shrink account: {error:?}"));

		assert_eq!(account.data_len(), 8);
		assert_eq!(account.lamports() + rent_account.lamports(), initial_total);
		assert!(rent_account.lamports() > 1);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn realloc_shrink_without_excess_rent_resizes_without_moving_lamports() {
		let owner = Address::new_from_array([9; 32]);
		let mut stored_account =
			TestAccount::<32>::new(Address::new_from_array([1; 32]), owner, 1, 16);
		let mut stored_rent_account =
			TestAccount::<0>::new(Address::new_from_array([2; 32]), owner, 1, 0);
		let mut account = stored_account.view();
		let mut rent_account = stored_rent_account.view();

		realloc_account_inner_with_rent(
			&mut account,
			8,
			&mut rent_account,
			&owner,
			&[],
			Some(&test_rent()),
		)
		.expect("shrink account without excess rent");

		assert_eq!(account.data_len(), 8);
		assert_eq!(account.lamports(), 1);
		assert_eq!(rent_account.lamports(), 1);
	}

	#[test]
	fn canonical_fresh_builder_passes_the_derived_bump_to_the_initializer() {
		let owner = Address::new_from_array([9; 32]);
		let seeds: &[&[u8]] = &[b"canonical-fresh"];
		let (address, bump) = crate::try_find_program_address(seeds, &owner).unwrap();
		let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let payer = stored_payer.view();
		let mut stored = TestAccount::<1>::new(address, owner, 0, 1);
		let mut view = stored.view();
		let mut seen = None;

		let result = CreateProgramAccount {
			account: &mut view,
			payer: &payer,
			owner: &owner,
			seeds,
		}
		.invoke_signed_with_rent_fresh_bump::<TestState>(
			&[],
			test_rent(),
			|_state, derived_bump| {
				seen = Some(derived_bump);
				Ok(())
			},
		);

		assert!(result.is_ok(), "{result:?}");
		assert_eq!(seen, Some(bump));
	}

	#[test]
	fn permissive_builder_initializes_state_after_the_prefund_cpi_stub() {
		let owner = Address::new_from_array([9; 32]);
		let seeds: &[&[u8]] = &[b"prefunded-account"];
		let (address, bump) = crate::try_find_program_address(seeds, &owner).unwrap();
		let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let payer = stored_payer.view();
		let state_size = size_of::<<TestState as PinaPodFixed>::Zc>();

		// Host CPI stubs cannot allocate or transfer. Preallocate the state to
		// test the initializer here; the framework verifier checks actual
		// prefunding, ownership, allocation, and balances in the SBF runtime.
		let mut stored = TestAccount::<32>::new(address, owner, 1, state_size);
		stored.data.fill(0);
		let mut view = stored.view();
		let result = CreateProgramAccountWithUncheckedBump {
			account: &mut view,
			payer: &payer,
			owner: &owner,
			seeds,
			bump,
		}
		.invoke_signed_with_rent::<TestState>(&[], test_rent());
		assert_eq!(result, Ok(()));

		assert_eq!(stored.data[0], TestState::VALUE);

		// A target that already covers its rent takes the same instruction
		// without a funding account.
		let mut stored_enough = TestAccount::<32>::new(address, owner, 1_000, state_size);
		let mut enough_view = stored_enough.view();
		let result = CreateProgramAccountWithUncheckedBump {
			account: &mut enough_view,
			payer: &payer,
			owner: &owner,
			seeds,
			bump,
		}
		.invoke_signed_with_rent::<TestState>(&[], test_rent());
		assert_eq!(result, Ok(()));

		assert_eq!(stored_enough.data[0], TestState::VALUE);
	}

	#[expect(
		clippy::unnecessary_wraps,
		reason = "the creation callback requires this result type"
	)]
	fn initialize_test_state(_: &mut <TestState as PinaPodFixed>::Zc) -> Result<(), PinaPodError> {
		Ok(())
	}

	#[test]
	fn fresh_builder_creates_a_zero_lamport_target() {
		let owner = Address::new_from_array([9; 32]);
		let seeds: &[&[u8]] = &[b"fresh-account"];
		let (address, bump) = crate::try_find_program_address(seeds, &owner).unwrap();
		let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let payer = stored_payer.view();
		let state_size = size_of::<<TestState as PinaPodFixed>::Zc>();

		let mut stored = TestAccount::<32>::new(address, owner, 0, state_size);
		let mut view = stored.view();
		let result = CreateProgramAccountWithUncheckedBump {
			account: &mut view,
			payer: &payer,
			owner: &owner,
			seeds,
			bump,
		}
		.invoke_signed_inner::<true, TestState, _>(&[], Some(test_rent()), initialize_test_state);
		assert_eq!(result, Ok(()));

		assert_eq!(stored.data[0], TestState::VALUE);
	}

	#[test]
	fn fresh_builder_rejects_a_prefunded_target() {
		let owner = Address::new_from_array([9; 32]);
		let seeds: &[&[u8]] = &[b"fresh-funded"];
		let (address, bump) = crate::try_find_program_address(seeds, &owner).unwrap();
		let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let payer = stored_payer.view();
		let state_size = size_of::<<TestState as PinaPodFixed>::Zc>();

		let mut stored = TestAccount::<32>::new(address, owner, 1, state_size);
		let mut view = stored.view();
		let result = CreateProgramAccountWithUncheckedBump {
			account: &mut view,
			payer: &payer,
			owner: &owner,
			seeds,
			bump,
		}
		.invoke_fresh_with::<TestState>(initialize_test_state);

		assert_eq!(result, Err(ProgramError::AccountAlreadyInitialized));
		assert!(stored.data[..state_size].iter().all(|byte| *byte == 0));
	}

	#[test]
	fn fresh_builder_rejects_a_target_holding_data() {
		let owner = Address::new_from_array([9; 32]);
		let seeds: &[&[u8]] = &[b"fresh-data"];
		let (address, bump) = crate::try_find_program_address(seeds, &owner).unwrap();
		let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let payer = stored_payer.view();
		let state_size = size_of::<<TestState as PinaPodFixed>::Zc>();

		let mut stored = TestAccount::<32>::new(address, owner, 0, state_size);
		stored.data[0] = 1;
		let mut view = stored.view();
		let result = CreateProgramAccountWithUncheckedBump {
			account: &mut view,
			payer: &payer,
			owner: &owner,
			seeds,
			bump,
		}
		.invoke_fresh_with::<TestState>(initialize_test_state);

		assert_eq!(result, Err(ProgramError::AccountAlreadyInitialized));
		assert_eq!(stored.data[0], 1);
	}

	#[test]
	fn public_with_rent_initializer_variants_initialize_state() {
		let owner = Address::new_from_array([9; 32]);
		let seeds: &[&[u8]] = &[b"with-rent-variants"];
		let (address, bump) = crate::try_find_program_address(seeds, &owner).unwrap();
		let mut stored_payer = TestAccount::<0>::new(Address::new_from_array([1; 32]), owner, 1, 0);
		let payer = stored_payer.view();
		let state_size = size_of::<<TestState as PinaPodFixed>::Zc>();

		let mut stored_a = TestAccount::<32>::new(address, owner, 0, state_size);
		let mut view_a = stored_a.view();
		let mut seen_bump = None;
		let (derived_a, bump_a) = CreateProgramAccount {
			account: &mut view_a,
			payer: &payer,
			owner: &owner,
			seeds,
		}
		.invoke_signed_with_rent_and_bump::<TestState>(&[], test_rent(), |state, b| {
			seen_bump = Some(b);
			assert_eq!(state[0], TestState::VALUE);
			Ok(())
		})
		.unwrap();
		assert_eq!((derived_a, bump_a), (address, bump));
		assert_eq!(seen_bump, Some(bump));
		assert_eq!(stored_a.data[0], TestState::VALUE);

		let mut stored_b = TestAccount::<32>::new(address, owner, 0, state_size);
		let mut view_b = stored_b.view();
		CreateProgramAccountWithBump {
			account: &mut view_b,
			payer: &payer,
			owner: &owner,
			seeds,
			bump,
		}
		.invoke_signed_with_rent_with::<TestState>(&[], test_rent(), |state| {
			assert_eq!(state[0], TestState::VALUE);
			Ok(())
		})
		.unwrap();
		assert_eq!(stored_b.data[0], TestState::VALUE);

		let mut stored_c = TestAccount::<32>::new(address, owner, 0, state_size);
		let mut view_c = stored_c.view();
		CreateProgramAccountWithUncheckedBump {
			account: &mut view_c,
			payer: &payer,
			owner: &owner,
			seeds,
			bump,
		}
		.invoke_signed_with_rent_with::<TestState>(&[], test_rent(), |state| {
			assert_eq!(state[0], TestState::VALUE);
			Ok(())
		})
		.unwrap();
		assert_eq!(stored_c.data[0], TestState::VALUE);
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn realloc_builders_invoke_signed_with_rent() {
		let owner = Address::new_from_array([9; 32]);
		let mut stored_account =
			TestAccount::<64>::new(Address::new_from_array([3; 32]), owner, 1_000, 8);
		let mut stored_rent =
			TestAccount::<0>::new(Address::new_from_array([4; 32]), owner, 1_000, 0);
		let mut account = stored_account.view();
		let mut rent_account = stored_rent.view();

		ReallocAccount {
			account: &mut account,
			target_size: 16,
			rent_account: &mut rent_account,
			program_id: &owner,
		}
		.invoke_signed_with_rent(&[], test_rent())
		.unwrap();
		assert_eq!(account.data_len(), 16);

		ReallocAccountZeroed {
			account: &mut account,
			target_size: 24,
			rent_account: &mut rent_account,
			program_id: &owner,
		}
		.invoke_signed_with_rent(&[], test_rent())
		.unwrap();
		assert_eq!(account.data_len(), 24);
	}

	#[cfg(all(feature = "account-resize", feature = "compact"))]
	#[test]
	fn realloc_compact_account_invoke_signed_with_rent() {
		let owner = Address::new_from_array([9; 32]);
		let mut stored_account = TestAccount::<64>::new(
			Address::new_from_array([5; 32]),
			owner,
			1_000,
			TestCompactState::MIN_SIZE,
		);
		let mut stored_rent =
			TestAccount::<0>::new(Address::new_from_array([6; 32]), owner, 1_000, 0);
		let mut account = stored_account.view();
		let mut rent_account = stored_rent.view();
		{
			let mut data = account.try_borrow_mut().unwrap();
			TestCompactState::initialize(&mut data, &TestCompactStatePatch::new()).unwrap();
		}

		ReallocCompactAccount {
			account: &mut account,
			rent_account: &mut rent_account,
			target_size: TestCompactState::MIN_SIZE + 8,
			program_id: &owner,
		}
		.invoke_signed_with_rent::<TestCompactState>(&[], test_rent())
		.unwrap();
		assert_eq!(account.data_len(), TestCompactState::MIN_SIZE + 8);
	}

	#[test]
	#[allow(unsafe_code)]
	fn system_cpi_helpers_and_empty_seed_verification() {
		let owner = Address::new_from_array([9; 32]);
		let (empty_pda, empty_bump) = crate::try_find_program_address(&[], &owner).unwrap();
		let mut stored_from =
			TestAccount::<8>::new(Address::new_from_array([1; 32]), owner, 500, 8);
		let mut stored_to = TestAccount::<8>::new(empty_pda, owner, 0, 8);
		let from = stored_from.view();
		let to = stored_to.view();

		// Seed verification slot capacities and CPI lens packing.
		assert_eq!(MEDIUM_SEED_VERIFY_SLOTS, 10);
		assert_eq!(FULL_SEED_VERIFY_SLOTS, 18);
		assert_eq!(pack_cpi_lens(52, 0), 52);
		assert_eq!(pack_cpi_lens(12, 3), 12 | (3 << 8));
		assert_eq!(pack_cpi_lens(0, 1), 256);
		assert_eq!(pack_cpi_lens(0x101, 1), 0x101);

		// Prefund shortfall boundary cases.
		assert_eq!(prefund_shortfall(100, 40), Some(60));
		assert_eq!(prefund_shortfall(100, 100), None);
		assert_eq!(prefund_shortfall(40, 100), None);

		// 0-seed PDA allocation path (`[] => is_derived_address(...)`).
		AllocateAccountWithNonCanonicalBump {
			account: &to,
			payer: &from,
			space: 8,
			owner: &owner,
			seeds: &[],
			bump: empty_bump,
		}
		.invoke_signed_with_rent(&[], test_rent())
		.unwrap();

		// Successful 2-account System Transfer CPI (`data_len = 12`).
		invoke_system_transfer(&from, &to, 42, &[]).unwrap();

		// Borrowed `from` rejects `CreateAccount`, `Transfer`, and `LamportTransfer::collect`.
		{
			let mut from_alias = from;
			let _borrow = from_alias.try_borrow_mut().unwrap();
			assert_eq!(
				invoke_system_create_account(&from, &to, 100, 8, &owner, &[]),
				Err(ProgramError::AccountBorrowFailed)
			);
			assert_eq!(
				invoke_system_transfer(&from, &to, 42, &[]),
				Err(ProgramError::AccountBorrowFailed)
			);
			assert_eq!(
				crate::LamportTransfer::collect(&to, 42, &from),
				Err(ProgramError::AccountBorrowFailed)
			);
		}

		// Legacy zero-lamport and pre-funded creation paths.
		let legacy_zero = AllocateAccountWithNonCanonicalBump {
			account: &to,
			payer: &from,
			space: 8,
			owner: &owner,
			seeds: &[],
			bump: empty_bump,
		};
		assert!(legacy_zero.create_legacy_account(&[], 0).is_ok());
		{
			let mut from_alias = from;
			let _borrow = from_alias.try_borrow_mut().unwrap();
			assert_eq!(
				legacy_zero.create_legacy_account(&[], 0),
				Err(ProgramError::AccountBorrowFailed)
			);
		}

		let mut stored_prefunded = TestAccount::<8>::new(empty_pda, owner, 50, 8);
		let prefunded_view = stored_prefunded.view();
		let legacy_prefunded = AllocateAccountWithNonCanonicalBump {
			account: &prefunded_view,
			payer: &from,
			space: 8,
			owner: &owner,
			seeds: &[],
			bump: empty_bump,
		};
		assert!(legacy_prefunded.create_legacy_account(&[], 50).is_ok());
		assert!(legacy_prefunded.create_legacy_account(&[], 100).is_ok());
		{
			let mut from_alias = from;
			let _borrow = from_alias.try_borrow_mut().unwrap();
			// Already funded (`shortfall == 0`) skips payer transfer even if payer is borrowed.
			assert!(legacy_prefunded.create_legacy_account(&[], 50).is_ok());
			assert!(legacy_prefunded.create_legacy_account(&[], 25).is_ok());
			// Underfunded (`shortfall > 0`) transfers from payer and fails when payer is borrowed.
			assert_eq!(
				legacy_prefunded.create_legacy_account(&[], 100),
				Err(ProgramError::AccountBorrowFailed)
			);
		}
		{
			let mut target_alias = prefunded_view;
			let _borrow = target_alias.try_borrow_mut().unwrap();
			// Borrowed target rejects Allocate/Assign even when already funded.
			assert_eq!(
				legacy_prefunded.create_legacy_account(&[], 50),
				Err(ProgramError::AccountBorrowFailed)
			);
		}

		// Borrowed `to` rejects `Transfer`.
		{
			let mut to_alias = to;
			let _borrow = to_alias.try_borrow_mut().unwrap();
			assert_eq!(
				invoke_system_transfer(&from, &to, 42, &[]),
				Err(ProgramError::AccountBorrowFailed)
			);
		}

		// 1-account System CPI (`to_ptr == null`, e.g. `Allocate`/`Assign`).
		let mut alloc_data = [0_u8; 12];
		alloc_data[..4].copy_from_slice(&8_u32.to_le_bytes());
		alloc_data[4..12].copy_from_slice(&8_u64.to_le_bytes());
		// SAFETY: `alloc_data` is 12 initialized bytes matching `lens = 12`.
		assert!(unsafe {
			invoke_system_cpi(to, core::ptr::null(), alloc_data.as_ptr(), [].as_ptr(), 12)
		});

		// `LamportTransfer::collect` delegates to `invoke_system_transfer`.
		crate::LamportTransfer::collect(&to, 42, &from).unwrap();

		// Closing an account into itself must fail with `InvalidArgument`.
		let mut stored_self_close = TestAccount::<8>::new(empty_pda, owner, 100, 8);
		let mut self_close = stored_self_close.view();
		let mut same_recipient = self_close;
		assert_eq!(
			self_close.close_account_zeroed(&owner, &mut same_recipient),
			Err(ProgramError::InvalidArgument)
		);
	}
}
