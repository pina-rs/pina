//! The runtime half of [`crate::nostd_entrypoint!`],
//! [`crate::nostd_entrypoint_legacy!`], [`crate::nostd_entrypoint_alloc!`],
//! [`crate::nostd_entrypoint_alloc_legacy!`], [`crate::dispatch_entrypoint!`],
//! and [`crate::dispatch_entrypoint_legacy!`].

use core::marker::PhantomData;
use core::mem::MaybeUninit;

use crate::AccountView;
use crate::Address;
use crate::PinaProgramError;
use crate::ProgramError;
use crate::ProgramResult;
use crate::pinocchio::account::MAX_PERMITTED_DATA_INCREASE;
use crate::pinocchio::account::RuntimeAccount;
use crate::pinocchio::entrypoint::NON_DUP_MARKER;

/// Bytes a serialized account record reserves past its data: the record
/// header, then the region the account may grow into during the instruction.
const STATIC_ACCOUNT_DATA: usize = size_of::<RuntimeAccount>() + MAX_PERMITTED_DATA_INCREASE;

/// Alignment the loader pads every serialized account record to.
const RECORD_ALIGNMENT: usize = 8;

/// Bit flag set when the loader walk observed at least one duplicate marker
/// referencing a writable account.
pub(crate) const DUP_WRITABLE_MASK: u8 = 1;
/// Bit flag set when the loader walk observed at least one duplicate marker.
pub(crate) const DUP_ANY_MASK: u8 = 2;

/// Status returned by [`walk_accounts_shared`] on a forward duplicate marker.
const WALK_SHARED_INVALID_DATA: u8 = 4;

/// Sealed account slice returned by [`EntrypointInput::parse_route`].
///
/// Private fields prevent external callers from forging the duplicate-free
/// witness. Only [`EntrypointInput::parse_route`] can construct this value
/// after walking the loader input buffer.
#[doc(hidden)]
pub struct RouteAccounts<'a> {
	accounts: &'a mut [AccountView],
	dup_flags: u8,
}

impl<'a> RouteAccounts<'a> {
	#[inline(always)]
	pub(crate) fn into_parts(self) -> (&'a mut [AccountView], u8) {
		(self.accounts, self.dup_flags)
	}

	/// Return the underlying parsed account slice, discarding the loader's
	/// duplicate-free witness.
	#[doc(hidden)]
	#[inline(always)]
	pub fn into_accounts(self) -> &'a mut [AccountView] {
		self.accounts
	}
}

/// Sealed account slice returned by
/// [`EntrypointInput::parse_exact_route_with_mut`] and
/// [`DirectEntrypointInput::parse_exact_route_with_mut`].
///
/// The const generic `MUT_MASK` binds the exact bitmask of slots whose
/// writability and mutual non-aliasing were verified by the loader walk into
/// the Rust type system with zero runtime overhead.
#[doc(hidden)]
pub struct PrecheckedRouteAccounts<'a, const MUT_MASK: u64> {
	accounts: &'a mut [AccountView],
}

impl<'a, const MUT_MASK: u64> PrecheckedRouteAccounts<'a, MUT_MASK> {
	/// Return the underlying parsed account slice.
	#[doc(hidden)]
	#[inline(always)]
	pub fn into_accounts(self) -> &'a mut [AccountView] {
		self.accounts
	}
}

/// The loader's input buffer, before any of its accounts is parsed.
///
/// [`crate::dispatch_entrypoint!`]'s entrypoint creates the only one, and the
/// generated router consumes it to parse the routed instruction's accounts, so
/// generated code never handles the raw pointer. Parsing takes the input by
/// value because the walk reads each record's current data length, which a
/// handler can change by resizing the account: the input is only walked
/// before any handler runs.
#[doc(hidden)]
pub struct EntrypointInput {
	input: *mut u8,
}

impl EntrypointInput {
	#[cfg(test)]
	pub(crate) const fn from_raw_for_test(input: *mut u8) -> Self {
		Self { input }
	}

	/// Parses one route's accounts with the walk `MODE` selects:
	/// [`ROUTE_EXACT`], [`ROUTE_BOUNDED`], or [`ROUTE_UNBOUNDED`].
	///
	/// `dispatch_entrypoint!` picks `MODE` and `SLOTS` per route at compile
	/// time. Selecting the walk here, on const generics, leaves each generated
	/// route with a single call to its accounts struct's parser, which LLVM
	/// inlines; branching in the generated route kept three.
	///
	/// `SHARED` runs the record walk through one out-of-line copy instead of
	/// inlining it; see [`walk`].
	///
	/// # Errors
	///
	/// Returns the chosen walk's errors.
	#[inline(always)]
	#[allow(unsafe_code)]
	pub fn parse_route<const SLOTS: usize, const MODE: u8, const SHARED: bool>(
		self,
		slots: &mut [MaybeUninit<AccountView>; SLOTS],
	) -> Result<RouteAccounts<'_>, ProgramError> {
		// SAFETY: `self` holds the loader's input and has not been walked.
		unsafe {
			let (accounts, dup_flags) = match MODE {
				ROUTE_EXACT => {
					let (accounts, dup_flags) =
						parse_exact_accounts::<SLOTS, SHARED>(self.input, slots)?;
					(accounts.as_mut_slice(), dup_flags)
				}
				ROUTE_BOUNDED => parse_bounded_accounts::<SLOTS, SHARED>(self.input, slots)?,
				_ => parse_leading_accounts::<SLOTS, SHARED>(self.input, slots)?,
			};

			Ok(RouteAccounts {
				accounts,
				dup_flags,
			})
		}
	}

	/// Parses an exact-count route whose static mutable slots fit in `MUT_MASK`,
	/// fusing exact-count checking, record walking, and mutable-slot writability
	/// verification in one pass.
	///
	/// When no duplicate accounts are present, every slot in `MUT_MASK` is
	/// verified writable during the walk and `WRITABLE_PRECHECKED_MASK` is set
	/// so `#[derive(Accounts)]` skips redundant per-field writability checks.
	/// When duplicates are present, writability failure is deferred until after
	/// alias checking so `DuplicateMutableAccount` keeps exact precedence.
	///
	/// # Errors
	///
	/// Returns `NotEnoughAccountKeys`, `TooManyAccountKeys`, or
	/// `InvalidAccountData`.
	#[inline(always)]
	#[allow(unsafe_code)]
	pub fn parse_exact_route_with_mut<
		const SLOTS: usize,
		const SHARED: bool,
		const MUT_MASK: u64,
	>(
		self,
		slots: &mut [MaybeUninit<AccountView>; SLOTS],
	) -> Result<PrecheckedRouteAccounts<'_, MUT_MASK>, u64> {
		const {
			assert!(
				SLOTS >= 64 || (MUT_MASK >> SLOTS) == 0,
				"MUT_MASK names a slot outside SLOTS"
			);
		}
		// SAFETY: `self` holds the loader's input and has not been walked, and
		// the const assertion above guarantees every set bit in `MUT_MASK`
		// indexes within `slots`.
		unsafe {
			let (accounts, _dup_flags) =
				parse_exact_accounts_with_mut::<SLOTS, SHARED, MUT_MASK>(self.input, slots)?;

			Ok(PrecheckedRouteAccounts {
				accounts: accounts.as_mut_slice(),
			})
		}
	}

	/// Parses the first `MAX_ACCOUNTS` accounts and ignores any past them, as
	/// `nostd_entrypoint!` does. The reserved `Migrate` route uses this, with
	/// the same `SHARED` choice as [`Self::parse_route`].
	///
	/// # Errors
	///
	/// Returns `InvalidAccountData` for a duplicate marker that names a later
	/// slot.
	#[inline(always)]
	#[allow(unsafe_code)]
	pub fn parse_leading<const MAX_ACCOUNTS: usize, const SHARED: bool>(
		self,
		slots: &mut [MaybeUninit<AccountView>; MAX_ACCOUNTS],
	) -> Result<&mut [AccountView], ProgramError> {
		self.parse_leading_with_dups::<MAX_ACCOUNTS, SHARED>(slots)
			.map(|(accounts, _)| accounts)
	}

	#[inline(always)]
	#[allow(unsafe_code)]
	fn parse_leading_with_dups<const MAX_ACCOUNTS: usize, const SHARED: bool>(
		self,
		slots: &mut [MaybeUninit<AccountView>; MAX_ACCOUNTS],
	) -> Result<(&mut [AccountView], u8), ProgramError> {
		// SAFETY: `self` holds the loader's input and has not been walked.
		unsafe { parse_leading_accounts::<MAX_ACCOUNTS, SHARED>(self.input, slots) }
	}
}

/// Return-value adapter for [`__dispatch_entrypoint`].
#[doc(hidden)]
pub trait DispatchReturn {
	fn into_status(self) -> u64;
}

impl DispatchReturn for ProgramResult {
	#[inline(always)]
	fn into_status(self) -> u64 {
		__result_to_u64::<false>(self)
	}
}

impl DispatchReturn for u64 {
	#[inline(always)]
	fn into_status(self) -> u64 {
		self
	}
}

/// Converts a [`ProgramResult`] into its SVM entrypoint status code.
///
/// On `Ok(())`, returns `pinocchio::SUCCESS` (`0`) directly at the route exit.
/// On `Err(error)`, inlines conversion when `SHARED == false` (so small routers
/// constant-fold built-in errors and shrink) and calls a single shared cold
/// helper when `SHARED == true` (so large routers avoid duplicating error
/// conversion across every route).
#[doc(hidden)]
#[inline(always)]
pub fn __result_to_u64<const SHARED: bool>(result: ProgramResult) -> u64 {
	let Err(error) = result else {
		return pinocchio::SUCCESS;
	};

	if SHARED {
		program_error_to_u64_outlined(error)
	} else {
		program_error_to_u64(error)
	}
}

/// Converts a [`ProgramError`] into its SVM entrypoint status code.
#[doc(hidden)]
#[inline(always)]
pub fn __error_to_u64(error: ProgramError) -> u64 {
	program_error_to_u64(error)
}

/// Converts a [`ProgramError`] into its SVM entrypoint status code, sharing one
/// cold out-of-line converter when `SHARED == true`.
#[doc(hidden)]
#[inline(always)]
pub fn __error_to_u64_for<const SHARED: bool>(error: ProgramError) -> u64 {
	if SHARED {
		program_error_to_u64_outlined(error)
	} else {
		program_error_to_u64(error)
	}
}

/// Out-of-line [`ProgramResult`] to SVM `u64` status converter shared by all
/// table-dispatch route thunks so each binary carries at most one copy of the
/// 25-variant `ProgramError -> u64` switch via [`program_error_to_u64_outlined`].
#[doc(hidden)]
#[inline(never)]
pub fn __result_to_u64_outlined(result: ProgramResult) -> u64 {
	match result {
		Ok(()) => pinocchio::SUCCESS,
		Err(error) => program_error_to_u64_outlined(error),
	}
}

#[cold]
#[inline(never)]
fn program_error_to_u64_outlined(error: ProgramError) -> u64 {
	program_error_to_u64(error)
}

/// The dispatch-first entrypoint: reads the instruction data from the pointer
/// the loader passes in `r2`, then lets `dispatch` parse only the accounts the
/// routed instruction reads.
///
/// Since SIMD-0321 the loader passes a pointer to the instruction data as the
/// entrypoint's second argument. The data's length is the `u64` in the eight
/// bytes before it, and the program ID follows the data.
///
/// # Safety
///
/// `input` and `instruction_data` must be the two arguments the SVM loader
/// passes to the `entrypoint` symbol on a runtime with SIMD-0321 active, valid
/// for the whole instruction.
#[doc(hidden)]
#[inline(always)]
#[allow(unsafe_code)]
#[expect(
	clippy::cast_ptr_alignment,
	reason = "the loader 8-byte aligns its input region, including every u64 read here"
)]
pub unsafe fn __dispatch_entrypoint<R: DispatchReturn>(
	input: *mut u8,
	instruction_data: *const u8,
	dispatch: fn(EntrypointInput, &Address, &[u8]) -> R,
) -> u64 {
	// SAFETY: the loader writes the data length as an aligned `u64` directly
	// before the data, the data follows, and the 32-byte program ID follows the
	// data, all inside the input region that outlives the instruction.
	let (program_id, data) = unsafe {
		let len = *instruction_data.sub(size_of::<u64>()).cast::<u64>() as usize;
		let data = core::slice::from_raw_parts(instruction_data, len);
		let program_id = &*instruction_data.add(len).cast::<Address>();

		(program_id, data)
	};

	dispatch(EntrypointInput { input }, program_id, data).into_status()
}

/// Converts a [`ProgramError`] into its SVM entrypoint status code.
///
/// `solana-program-error`'s `From<ProgramError> for u64` matches `Custom` and
/// all 25 built-in variants in a single `match` returning 64-bit constants
/// (`(2..=26) << 32`), which LLVM on SBF lowers as a ~976-byte binary-search
/// tree whenever an error crosses an out-of-line boundary. Separating `Custom`
/// leaves a pure dense mapping over the 25 built-in variants that LLVM can
/// fold into a single linear addition and shift.
#[cold]
#[inline(always)]
fn program_error_to_u64(error: ProgramError) -> u64 {
	if let ProgramError::Custom(code) = error
		&& code != 0
	{
		return u64::from(code);
	}

	builtin_program_error_to_u64(error)
}

/// Converts `Custom(0)` and all 25 built-in [`ProgramError`] variants to their
/// SVM status code (`(1..=26) << 32`).
///
/// Every variant here maps linearly to `(tag + 1) << 32` with zero branches.
///
/// Passed by value intentionally: `ProgramError` fits in registers on SBF,
/// whereas passing `&ProgramError` across an out-of-line call would spill it
/// to the caller's stack.
#[cold]
#[inline]
#[allow(clippy::needless_pass_by_value)]
const fn builtin_program_error_to_u64(error: ProgramError) -> u64 {
	let builtin: u64 = match error {
		ProgramError::Custom(_) => 1,
		ProgramError::InvalidArgument => 2,
		ProgramError::InvalidInstructionData => 3,
		ProgramError::InvalidAccountData => 4,
		ProgramError::AccountDataTooSmall => 5,
		ProgramError::InsufficientFunds => 6,
		ProgramError::IncorrectProgramId => 7,
		ProgramError::MissingRequiredSignature => 8,
		ProgramError::AccountAlreadyInitialized => 9,
		ProgramError::UninitializedAccount => 10,
		ProgramError::NotEnoughAccountKeys => 11,
		ProgramError::AccountBorrowFailed => 12,
		ProgramError::MaxSeedLengthExceeded => 13,
		ProgramError::InvalidSeeds => 14,
		ProgramError::BorshIoError => 15,
		ProgramError::AccountNotRentExempt => 16,
		ProgramError::UnsupportedSysvar => 17,
		ProgramError::IllegalOwner => 18,
		ProgramError::MaxAccountsDataAllocationsExceeded => 19,
		ProgramError::InvalidRealloc => 20,
		ProgramError::MaxInstructionTraceLengthExceeded => 21,
		ProgramError::BuiltinProgramsMustConsumeComputeUnits => 22,
		ProgramError::InvalidAccountOwner => 23,
		ProgramError::ArithmeticOverflow => 24,
		ProgramError::Immutable => 25,
		ProgramError::IncorrectAuthority => 26,
	};

	builtin << 32
}

/// Losslessly converts an SVM `u64` status code produced by
/// [`program_error_to_u64`] back into a [`ProgramResult`].
///
/// Round-trips `Ok(())`, `ProgramError::Custom(0)`, every non-zero
/// `ProgramError::Custom(n)`, and all 25 built-in [`ProgramError`] variants.
#[inline(always)]
pub(crate) fn u64_to_program_result(status: u64) -> ProgramResult {
	if pinocchio::hint::likely(status == pinocchio::SUCCESS) {
		return Ok(());
	}

	Err(u64_to_program_error(status))
}

#[cold]
#[inline(never)]
const fn u64_to_program_error(status: u64) -> ProgramError {
	let high = status >> 32;
	if high == 0 {
		return ProgramError::Custom(status as u32);
	}

	match high {
		1 => ProgramError::Custom(0),
		2 => ProgramError::InvalidArgument,
		3 => ProgramError::InvalidInstructionData,
		4 => ProgramError::InvalidAccountData,
		5 => ProgramError::AccountDataTooSmall,
		6 => ProgramError::InsufficientFunds,
		7 => ProgramError::IncorrectProgramId,
		8 => ProgramError::MissingRequiredSignature,
		9 => ProgramError::AccountAlreadyInitialized,
		10 => ProgramError::UninitializedAccount,
		11 => ProgramError::NotEnoughAccountKeys,
		12 => ProgramError::AccountBorrowFailed,
		13 => ProgramError::MaxSeedLengthExceeded,
		14 => ProgramError::InvalidSeeds,
		15 => ProgramError::BorshIoError,
		16 => ProgramError::AccountNotRentExempt,
		17 => ProgramError::UnsupportedSysvar,
		18 => ProgramError::IllegalOwner,
		19 => ProgramError::MaxAccountsDataAllocationsExceeded,
		20 => ProgramError::InvalidRealloc,
		21 => ProgramError::MaxInstructionTraceLengthExceeded,
		22 => ProgramError::BuiltinProgramsMustConsumeComputeUnits,
		23 => ProgramError::InvalidAccountOwner,
		24 => ProgramError::ArithmeticOverflow,
		25 => ProgramError::Immutable,
		26 => ProgramError::IncorrectAuthority,
		_ => ProgramError::Custom(status as u32),
	}
}

/// [`EntrypointInput::parse_route`] mode for a route whose struct reads exactly
/// as many accounts as its array holds.
#[doc(hidden)]
pub const ROUTE_EXACT: u8 = 0;
/// [`EntrypointInput::parse_route`] mode for a route whose struct reads at most
/// as many accounts as its array holds.
#[doc(hidden)]
pub const ROUTE_BOUNDED: u8 = 1;
/// [`EntrypointInput::parse_route`] mode for a route whose parser has no
/// account limit: the route reads the first accounts that fit its array and
/// ignores the rest.
#[doc(hidden)]
pub const ROUTE_UNBOUNDED: u8 = 2;

/// Walks exactly `N` of the loader's serialized accounts into `slots` and
/// returns them as a fixed-length array alongside whether any duplicate marker
/// was observed.
///
/// `dispatch_entrypoint!` calls this for a route whose accounts struct reads
/// exactly `N` accounts (its `ACCOUNT_MINIMUM` equals its `ACCOUNT_LIMIT`).
/// The fixed length lets the struct's own length checks fold away. An input
/// with any other count fails here, before any of the struct's per-account
/// checks, so the count error wins over a field the struct's parser would have
/// rejected first.
///
/// # Errors
///
/// Returns `NotEnoughAccountKeys` when the input holds fewer than `N`
/// accounts, `TooManyAccountKeys` when it holds more, and `InvalidAccountData`
/// for a duplicate marker that names a later slot or a required writable slot
/// that is not writable.
///
/// # Safety
///
/// `input` must point to the program input buffer the SVM loader passes to the
/// `entrypoint` symbol, valid for the whole instruction, and no handler may have
/// resized an account in it.
#[inline(always)]
#[allow(unsafe_code)]
#[expect(
	clippy::cast_ptr_alignment,
	reason = "the loader 8-byte aligns its input region, including every u64 read here"
)]
unsafe fn parse_exact_accounts<const N: usize, const SHARED: bool>(
	input: *mut u8,
	slots: &mut [MaybeUninit<AccountView>; N],
) -> Result<(&mut [AccountView; N], u8), ProgramError> {
	// SAFETY: the input begins with the account count as an aligned `u64`.
	let count = unsafe { *input.cast::<u64>() } as usize;
	if pinocchio::hint::unlikely(count != N) {
		return Err(if count < N {
			ProgramError::NotEnoughAccountKeys
		} else {
			PinaProgramError::TooManyAccountKeys.into()
		});
	}

	// SAFETY: the input holds `N` records, and `slots` has `N` slots.
	let dup_flags =
		unsafe { walk::<SHARED, true>(input, slots.as_mut_ptr().cast::<AccountView>(), N)? };

	// SAFETY: the walk initialized all `N` slots.
	Ok((
		unsafe { &mut *slots.as_mut_ptr().cast::<[AccountView; N]>() },
		dup_flags,
	))
}

/// Maximum fixed account count whose non-duplicate fast path is unrolled
/// inline when `SHARED == true` (multi-route programs) before falling back to
/// [`parse_exact_accounts_shared`].
const INLINE_PRECHECK_FAST_LIMIT: usize = 4;

/// Maximum fixed account count whose non-duplicate fast path is unrolled
/// inline when `SHARED == false` (small routers with few routes).
const INLINE_PRECHECK_FAST_LIMIT_UNSHARED: usize = 8;

/// Walks exactly `N` serialized accounts, verifying exact count, mutable-slot
/// writability, and mutable-slot aliasing.
///
/// For `N <= 4` (`N <= 8` when `SHARED == false`), the common non-duplicate
/// writable path runs inline with zero function calls (skipping cursor
/// advancement after the final slot), while any count mismatch, duplicate
/// marker, or non-writable mutable slot falls back to the single shared
/// [`parse_exact_accounts_shared`] helper so error codes, error precedence,
/// and logging stay exact with minimal binary size.
///
/// # Safety
///
/// Same contract as [`parse_exact_accounts`], and `N <= 64`.
#[inline(always)]
#[allow(unsafe_code)]
#[expect(
	clippy::cast_ptr_alignment,
	reason = "the loader 8-byte aligns its input region, including every u64 and leading u32 header read here"
)]
unsafe fn parse_exact_accounts_with_mut<const N: usize, const SHARED: bool, const MUT_MASK: u64>(
	input: *mut u8,
	slots: &mut [MaybeUninit<AccountView>; N],
) -> Result<(&mut [AccountView; N], u8), u64> {
	let views = slots.as_mut_ptr().cast::<AccountView>();

	if const {
		N <= if SHARED {
			INLINE_PRECHECK_FAST_LIMIT
		} else {
			INLINE_PRECHECK_FAST_LIMIT_UNSHARED
		}
	} {
		let fast_ok = 'fast: {
			// SAFETY: the input begins with the account count as an aligned `u64`.
			let count = unsafe { *input.cast::<u64>() } as usize;
			if pinocchio::hint::unlikely(count != N) {
				break 'fast false;
			}

			// SAFETY: the first record follows the eight-byte account count.
			let mut cursor = unsafe { input.add(size_of::<u64>()) };
			#[cfg(any(target_os = "solana", target_arch = "bpf"))]
			let mut i = if const { N > 0 } {
				let account = cursor.cast::<RuntimeAccount>();
				// On Solana SBF the loader always writes `NON_DUP_MARKER` for
				// slot 0 because no earlier slot exists to duplicate.
				if const { (MUT_MASK & 1) != 0 } {
					// SAFETY: `cursor` points to slot 0's complete header.
					if pinocchio::hint::unlikely(unsafe { (*account).is_writable == 0 }) {
						break 'fast false;
					}
				}
				// SAFETY: `account` is a complete non-duplicate record and `0 < N`.
				unsafe {
					#[cfg(feature = "account-resize")]
					{
						(*account).padding = u32::to_le_bytes((*account).data_len as u32);
					}
					views.write(AccountView::new_unchecked(account));
					if const { N > 1 } {
						cursor = cursor
							.add(
								size_of::<u64>()
									+ STATIC_ACCOUNT_DATA + (*account).data_len as usize,
							)
							.map_addr(|address| {
								(address + RECORD_ALIGNMENT - 1) & !(RECORD_ALIGNMENT - 1)
							});
					}
				}
				1_usize
			} else {
				0_usize
			};
			#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
			let mut i = 0_usize;

			while i < N {
				let account = cursor.cast::<RuntimeAccount>();
				let ok = if (MUT_MASK & (1_u64 << i)) != 0 {
					// SAFETY: `cursor` is 8-byte aligned at record `i`; leading 4 bytes
					// are `[borrow_state, is_signer, is_writable, executable]`.
					let header = u32::from_le(unsafe { *account.cast::<u32>() });
					(header & 0x00ff_00ff) == 0x0001_00ff
				} else {
					// SAFETY: `cursor` is at record `i`'s leading `borrow_state` marker.
					unsafe { (*account).borrow_state == NON_DUP_MARKER }
				};
				if pinocchio::hint::unlikely(!ok) {
					break 'fast false;
				}
				// SAFETY: `account` is a complete non-duplicate record and `i < N`.
				unsafe {
					#[cfg(feature = "account-resize")]
					{
						(*account).padding = u32::to_le_bytes((*account).data_len as u32);
					}
					views.add(i).write(AccountView::new_unchecked(account));
					if i + 1 < N {
						cursor = cursor
							.add(
								size_of::<u64>()
									+ STATIC_ACCOUNT_DATA + (*account).data_len as usize,
							)
							.map_addr(|address| {
								(address + RECORD_ALIGNMENT - 1) & !(RECORD_ALIGNMENT - 1)
							});
					}
				}
				i += 1;
			}
			true
		};

		if pinocchio::hint::unlikely(!fast_ok) {
			// SAFETY: caller upholds the loader input contract and `slots` has `N` slots.
			let status = unsafe { parse_exact_accounts_shared(input, views, N, MUT_MASK) };
			if pinocchio::hint::unlikely(status != pinocchio::SUCCESS) {
				return Err(status);
			}
		}
	} else {
		// SAFETY: caller upholds the loader input contract and `slots` has `N` slots.
		let status = unsafe { parse_exact_accounts_shared(input, views, N, MUT_MASK) };
		if pinocchio::hint::unlikely(status != pinocchio::SUCCESS) {
			return Err(status);
		}
	}

	// SAFETY: the walk initialized all `N` slots and verified writability and aliasing.
	Ok((unsafe { &mut *views.cast::<[AccountView; N]>() }, 0))
}

/// Out-of-line exact-count account walk shared by every simple-mutable exact
/// route in a multi-route program.
///
/// For `N <= 4` (`N <= 8` when `SHARED == false`), this runs only on the cold
/// anomaly path (count mismatch, duplicate marker, or read-only mutable slot).
/// Checks `count == expected`, walks `expected` records directly, returns
/// `pinocchio::SUCCESS` in one pass when no duplicate or read-only mutable slot
/// is present, and otherwise delegates writability and pairwise aliasing
/// verification to [`crate::traits::validate_mut_aliasing_64`]. Returns the
/// exact SVM `u64` status code directly so callers need no error decoding.
///
/// # Safety
///
/// `input` must point to the loader's input buffer, `views` must be valid for
/// `expected` writes, and every set bit in `mut_mask` must index `< expected`.
#[inline(never)]
#[allow(unsafe_code)]
#[expect(
	clippy::cast_ptr_alignment,
	reason = "the loader 8-byte aligns its input region, including every u64 read here"
)]
unsafe fn parse_exact_accounts_shared(
	input: *mut u8,
	views: *mut AccountView,
	expected: usize,
	mut_mask: u64,
) -> u64 {
	// SAFETY: the input begins with the account count as an aligned `u64`.
	let count = unsafe { *input.cast::<u64>() } as usize;
	if pinocchio::hint::unlikely(count != expected) {
		return if count < expected {
			builtin_program_error_to_u64(ProgramError::NotEnoughAccountKeys)
		} else {
			u64::from(PinaProgramError::TooManyAccountKeys as u32)
		};
	}

	// SAFETY: the first record follows the eight-byte account count, and `views`
	// has `expected` slots.
	let mut cursor = unsafe { input.add(size_of::<u64>()) };
	let mut slot = views;
	let end = unsafe { views.add(expected) };
	let mut has_dup = false;

	while slot < end {
		let account = cursor.cast::<RuntimeAccount>();
		// SAFETY: `cursor` is at the start of the current record, which begins
		// with its one-byte duplicate marker.
		let marker = unsafe { (*account).borrow_state };

		if marker == NON_DUP_MARKER {
			// SAFETY: `account` is a complete record header and `slot < end`.
			// Advancing past the final record lands at the aligned instruction-data
			// length inside the loader input buffer.
			unsafe {
				#[cfg(feature = "account-resize")]
				{
					(*account).padding = u32::to_le_bytes((*account).data_len as u32);
				}
				slot.write(AccountView::new_unchecked(account));
				let next = slot.add(1);
				if next < end {
					cursor = cursor
						.add(size_of::<u64>() + STATIC_ACCOUNT_DATA + (*account).data_len as usize)
						.map_addr(|address| {
							(address + RECORD_ALIGNMENT - 1) & !(RECORD_ALIGNMENT - 1)
						});
				}
			}
		} else {
			let original = usize::from(marker);
			// SAFETY: `views <= slot < end` within the same `slots` array.
			let index = unsafe { slot.offset_from(views) as usize };
			if original >= index {
				return builtin_program_error_to_u64(ProgramError::InvalidAccountData);
			}
			has_dup = true;
			// SAFETY: slot `original` is below `index`, so it was written above,
			// and a duplicate record is eight bytes long.
			unsafe {
				slot.write(*views.add(original));
				cursor = cursor.add(size_of::<u64>());
			}
		}

		// SAFETY: `slot < end = views.add(expected)`.
		slot = unsafe { slot.add(1) };
	}

	if pinocchio::hint::likely(!has_dup) {
		let mut mask = mut_mask;
		let mut check = views;
		while mask != 0 {
			if (mask & 1) != 0 {
				// SAFETY: `mut_mask` only sets bits `< expected`, all initialized above.
				if pinocchio::hint::unlikely(!unsafe { *check }.is_writable()) {
					break;
				}
			}
			mask >>= 1;
			// SAFETY: advances within `views..=views.add(expected)`.
			check = unsafe { check.add(1) };
		}
		if pinocchio::hint::likely(mask == 0) {
			return pinocchio::SUCCESS;
		}
	}

	// `validate_mut_aliasing_64` checks every `mut_mask` slot's writability
	// (logging via `log_not_writable`) and pairwise aliasing, returning `0/1/2`
	// for ok / `InvalidAccountData` / `DuplicateMutableAccount`.
	// SAFETY: all `expected` slots were initialized in the loop above.
	let slice = unsafe { core::slice::from_raw_parts(views, expected) };
	match crate::traits::validate_mut_aliasing_64(slice, mut_mask) {
		0 => pinocchio::SUCCESS,
		1 => builtin_program_error_to_u64(ProgramError::InvalidAccountData),
		_ => u64::from(PinaProgramError::DuplicateMutableAccount as u32),
	}
}

/// Walks the loader's serialized accounts into `slots` when the input holds at
/// most `N`, and returns them alongside the duplicate bit flags observed.
///
/// `dispatch_entrypoint!` calls this for a route whose accounts struct reads at
/// most `N` accounts but accepts fewer, because it ends with optional fields.
/// An instruction with more than `N` fails here with `TooManyAccountKeys`, as
/// the struct's own parser would, and the parser still reports any required
/// account that is missing.
///
/// # Errors
///
/// Returns `TooManyAccountKeys` when the input holds more than `N` accounts,
/// and `InvalidAccountData` for a duplicate marker that names a later slot.
///
/// # Safety
///
/// `input` must point to the program input buffer the SVM loader passes to the
/// `entrypoint` symbol, valid for the whole instruction, and no handler may have
/// resized an account in it.
#[inline(always)]
#[allow(unsafe_code)]
#[expect(
	clippy::cast_ptr_alignment,
	reason = "the loader 8-byte aligns its input region, including every u64 read here"
)]
unsafe fn parse_bounded_accounts<const N: usize, const SHARED: bool>(
	input: *mut u8,
	slots: &mut [MaybeUninit<AccountView>; N],
) -> Result<(&mut [AccountView], u8), ProgramError> {
	// SAFETY: the input begins with the account count as an aligned `u64`.
	let count = unsafe { *input.cast::<u64>() } as usize;
	if count > N {
		return Err(PinaProgramError::TooManyAccountKeys.into());
	}

	let views = slots.as_mut_ptr().cast::<AccountView>();
	// SAFETY: the input holds `count` records, and `count <= N` slots exist.
	let dup_flags = unsafe { walk::<SHARED, false>(input, views, count)? };

	// SAFETY: the walk initialized the first `count` slots.
	Ok((
		unsafe { core::slice::from_raw_parts_mut(views, count) },
		dup_flags,
	))
}

/// Runs [`walk_accounts`] inline, or through [`walk_accounts_shared`].
///
/// An inlined walk is the faster one: a route that reads a fixed number of
/// accounts unrolls it and folds the checks its positions make impossible. It
/// is also the smaller one while a program has few routes, but every route
/// carries its own copy, so `dispatch_entrypoint!` routes a program with more
/// walks through one shared copy instead.
///
/// # Safety
///
/// The contract of [`walk_accounts`].
#[inline(always)]
#[allow(unsafe_code)]
unsafe fn walk<const SHARED: bool, const FIXED_COUNT: bool>(
	input: *mut u8,
	views: *mut AccountView,
	count: usize,
) -> Result<u8, ProgramError> {
	if !SHARED {
		// SAFETY: the caller upholds `walk_accounts`'s contract.
		return unsafe {
			walk_accounts::<FIXED_COUNT, _>(input, views, count, Ok, || {
				Err(ProgramError::InvalidAccountData)
			})
		};
	}

	// SAFETY: the caller upholds `walk_accounts`'s contract.
	let status = unsafe { walk_accounts_shared(input, views, count) };
	if pinocchio::hint::unlikely(status == WALK_SHARED_INVALID_DATA) {
		return Err(ProgramError::InvalidAccountData);
	}

	Ok(status)
}

/// [`walk_accounts`] as the one out-of-line copy every route of a program
/// calls. It returns either the duplicate bit flags (`0`, `2`, or `3`) or
/// [`WALK_SHARED_INVALID_DATA`] (`4`) in a single register.
///
/// # Safety
///
/// The contract of [`walk_accounts`].
#[inline(never)]
#[allow(unsafe_code)]
unsafe fn walk_accounts_shared(input: *mut u8, views: *mut AccountView, count: usize) -> u8 {
	// SAFETY: the caller upholds `walk_accounts`'s contract.
	unsafe {
		walk_accounts::<false, _>(
			input,
			views,
			count,
			|dup_flags| dup_flags,
			|| WALK_SHARED_INVALID_DATA,
		)
	}
}

/// Writes a view of each of the first `count` serialized accounts to `views`
/// and passes the duplicate bit flags (`DUP_WRITABLE_MASK` / `DUP_ANY_MASK`)
/// to `on_ok`, or invokes `on_invalid` for a duplicate marker that names a
/// later slot.
///
/// A duplicate marker copies the earlier view, as
/// `pinocchio::entrypoint::deserialize` does. A marker that does not name an
/// earlier slot fails: the runtime never writes one, and the check costs
/// nothing on the non-duplicate path. Parameterizing the return encoding lets
/// [`walk_accounts_shared`] return a bare `u8` status register without packing
/// and unpacking a `Result<u8, ProgramError>`, while inlined (`SHARED = false`)
/// walks still return `Result<u8, ProgramError>` directly without an extra
/// `status == WALK_ERR_INVALID_DATA` check.
///
/// When `FIXED_COUNT` is true (constant `count` from [`parse_exact_accounts`]),
/// peeling slot 0, skipping the final cursor advance, and using constant-offset
/// duplicate loads lets LLVM fully unroll and SROA small exact routes into
/// registers. When `FIXED_COUNT` is false (dynamic `count`), keeping one simple
/// loop from index 0 avoids preheader setup and per-iteration branch overhead.
///
/// # Safety
///
/// `input` must point to the loader's input buffer, which holds at least
/// `count` account records, and `views` must be valid for `count` writes.
#[inline(always)]
#[allow(unsafe_code)]
unsafe fn walk_accounts<const FIXED_COUNT: bool, R>(
	input: *mut u8,
	views: *mut AccountView,
	count: usize,
	on_ok: impl FnOnce(u8) -> R,
	on_invalid: impl FnOnce() -> R,
) -> R {
	// SAFETY: the first record follows the eight-byte account count.
	let mut cursor = unsafe { input.add(size_of::<u64>()) };
	let mut dup_flags = 0_u8;

	#[cfg(any(target_os = "solana", target_arch = "bpf"))]
	let mut index = if FIXED_COUNT && count > 0 {
		let account = cursor.cast::<RuntimeAccount>();
		// SAFETY: On Solana SBF the loader always writes `NON_DUP_MARKER` for
		// slot 0 because no earlier slot exists to duplicate.
		unsafe {
			let data_len = (*account).data_len as usize;
			#[cfg(feature = "account-resize")]
			{
				(*account).padding = u32::to_le_bytes(data_len as u32);
			}
			views.write(AccountView::new_unchecked(account));
			if count > 1 {
				cursor = input
					.add(size_of::<u64>() + size_of::<u64>() + STATIC_ACCOUNT_DATA + data_len)
					.map_addr(|address| (address + RECORD_ALIGNMENT - 1) & !(RECORD_ALIGNMENT - 1));
			}
		}
		1_usize
	} else {
		0_usize
	};
	#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
	let mut index = 0_usize;

	while index < count {
		let account = cursor.cast::<RuntimeAccount>();
		// SAFETY: `cursor` is at the start of record `index`, which begins with
		// its one-byte duplicate marker.
		let marker = unsafe { (*account).borrow_state };

		if marker == NON_DUP_MARKER {
			// SAFETY: `account` is a complete record header and `index < count`,
			// so the view slot exists; the next record starts after the header,
			// the data, the growth region, and the eight-byte rent epoch, aligned.
			unsafe {
				let data_len = (*account).data_len as usize;
				#[cfg(feature = "account-resize")]
				{
					(*account).padding = u32::to_le_bytes(data_len as u32);
				}
				views.add(index).write(AccountView::new_unchecked(account));
				if !FIXED_COUNT || index + 1 < count {
					cursor = cursor
						.add(size_of::<u64>() + STATIC_ACCOUNT_DATA + data_len)
						.map_addr(|address| {
							(address + RECORD_ALIGNMENT - 1) & !(RECORD_ALIGNMENT - 1)
						});
				}
			}
		} else {
			let original = usize::from(marker);
			if original >= index {
				return on_invalid();
			}
			// SAFETY: slot `original` is below `index`, so it was written above,
			// and a duplicate record is eight bytes long. Using constant-offset
			// reads for `FIXED_COUNT` with `index <= 2` avoids dynamic indexing
			// into `views` when `count <= 3` is unrolled, letting LLVM SROA keep
			// every account view in registers instead of spilling to stack memory.
			unsafe {
				let view = if FIXED_COUNT && index == 1 {
					*views
				} else if FIXED_COUNT && index == 2 {
					if original == 0 { *views } else { *views.add(1) }
				} else {
					*views.add(original)
				};
				dup_flags |= DUP_ANY_MASK;
				dup_flags |= u8::from(view.is_writable());
				views.add(index).write(view);
				cursor = cursor.add(size_of::<u64>());
			}
		}

		index += 1;
	}

	on_ok(dup_flags)
}

/// Walks the first `MAX_ACCOUNTS` of the loader's serialized accounts into
/// `slots`, ignoring any past them, and returns them alongside the duplicate
/// bit flags observed.
///
/// `dispatch_entrypoint!` calls this for a route whose parser has no account
/// limit, such as one with a `#[pina(remaining)]` slice, and for the reserved
/// `Migrate` route. The route sees the same accounts `nostd_entrypoint!` hands
/// it with the same array, whose deserializer skips accounts past the array.
/// This walk stops there instead: the entrypoint already has the instruction
/// data from its own pointer, so nothing past the array needs reading.
///
/// # Errors
///
/// Returns `InvalidAccountData` for a duplicate marker that names a later slot.
///
/// # Safety
///
/// `input` must point to the program input buffer the SVM loader passes to the
/// `entrypoint` symbol, valid for the whole instruction, and no handler may have
/// resized an account in it.
#[inline(always)]
#[allow(unsafe_code)]
#[expect(
	clippy::cast_ptr_alignment,
	reason = "the loader 8-byte aligns its input region, including every u64 read here"
)]
unsafe fn parse_leading_accounts<const MAX_ACCOUNTS: usize, const SHARED: bool>(
	input: *mut u8,
	slots: &mut [MaybeUninit<AccountView>; MAX_ACCOUNTS],
) -> Result<(&mut [AccountView], u8), ProgramError> {
	// SAFETY: the input begins with the account count as an aligned `u64`.
	let count = (unsafe { *input.cast::<u64>() } as usize).min(MAX_ACCOUNTS);

	let views = slots.as_mut_ptr().cast::<AccountView>();
	// SAFETY: the input holds at least `count` records, and `count <=
	// MAX_ACCOUNTS` slots exist.
	let dup_flags = unsafe { walk::<SHARED, false>(input, views, count)? };

	// SAFETY: the walk initialized the first `count` slots.
	Ok((
		unsafe { core::slice::from_raw_parts_mut(views, count) },
		dup_flags,
	))
}

/// Copies an earlier initialized account view into `slot` for a duplicate marker.
///
/// Marked `#[cold]` so LLVM lays duplicate handling out of line and lets the
/// non-duplicate fast path fall straight through without a jump per account.
#[cold]
#[inline(always)]
#[allow(unsafe_code)]
unsafe fn clone_duplicate_account(slot: *mut AccountView, base: *const AccountView, marker: u8) {
	// SAFETY: duplicate markers reference an already-initialized slot below `slot`.
	unsafe {
		slot.write(*base.add(usize::from(marker)));
	}
}

/// Deserialize a single non-first account record at `cursor` into `slot`.
#[inline(always)]
#[allow(unsafe_code)]
unsafe fn deserialize_next_account(
	cursor: *mut u8,
	slot: *mut AccountView,
	base: *const AccountView,
) -> *mut u8 {
	let account = cursor.cast::<RuntimeAccount>();
	// SAFETY: `account` points to the start of a serialized account record.
	let marker = unsafe { (*account).borrow_state };
	if marker == NON_DUP_MARKER {
		// SAFETY: `account` is a complete non-duplicated record and `slot` is
		// within the initialized output buffer. Reading `data_len` once avoids
		// reloading it after writing `padding` under `account-resize`.
		unsafe {
			slot.write(AccountView::new_unchecked(account));
			let data_len = (*account).data_len as usize;
			#[cfg(feature = "account-resize")]
			{
				(*account).padding = u32::to_le_bytes(data_len as u32);
			}
			cursor
				.add(size_of::<u64>() + STATIC_ACCOUNT_DATA + data_len)
				.map_addr(|address| (address + RECORD_ALIGNMENT - 1) & !(RECORD_ALIGNMENT - 1))
		}
	} else {
		// SAFETY: duplicate markers reference an already-initialized slot below
		// `slot` and occupy 8 bytes in the serialized input buffer.
		unsafe {
			clone_duplicate_account(slot, base, marker);
			cursor.add(size_of::<u64>())
		}
	}
}

/// Deserialize slot 0 (which is always non-duplicated) and advance `cursor`
/// directly from `first_ptr`, keeping `cursor` in the same register as the
/// `total == 0` path so `total == 0` jumps directly to instruction-data reads
/// with zero register copies.
#[inline(always)]
#[allow(unsafe_code)]
unsafe fn deserialize_first_account(first_ptr: *mut u8, base: *mut AccountView) -> *mut u8 {
	let first = first_ptr.cast::<RuntimeAccount>();
	// SAFETY: `total >= 1`, `MAX_ACCOUNTS >= 1`, and slot 0 is always
	// non-duplicated directly after the 8-byte account count.
	unsafe {
		let data_len = (*first).data_len as usize;
		#[cfg(feature = "account-resize")]
		{
			(*first).padding = u32::to_le_bytes(data_len as u32);
		}
		base.write(AccountView::new_unchecked(first));
		first_ptr
			.add(size_of::<u64>() + STATIC_ACCOUNT_DATA + data_len)
			.map_addr(|address| (address + RECORD_ALIGNMENT - 1) & !(RECORD_ALIGNMENT - 1))
	}
}

#[inline(always)]
#[allow(unsafe_code)]
#[expect(
	clippy::cast_ptr_alignment,
	reason = "the loader 8-byte aligns its input region, including every u64 read here"
)]
unsafe fn deserialize_input<const MAX_ACCOUNTS: usize>(
	input: *mut u8,
	accounts: &mut [MaybeUninit<AccountView>; MAX_ACCOUNTS],
) -> (&'static Address, usize, &'static [u8]) {
	const {
		assert!(MAX_ACCOUNTS > 0, "MAX_ACCOUNTS must be at least 1");
		assert!(
			MAX_ACCOUNTS <= pinocchio::MAX_TX_ACCOUNTS,
			"MAX_ACCOUNTS must be less than or equal to MAX_TX_ACCOUNTS"
		);
	}

	// SAFETY: the input begins with the account count as an aligned `u64`,
	// followed immediately by either record 0 or the instruction data length.
	let total = unsafe { *input.cast::<u64>() } as usize;
	let first_ptr = unsafe { input.add(size_of::<u64>()) };
	let mut cursor = first_ptr;
	let mut processed = total;

	if pinocchio::hint::likely(total == 1) {
		let base = accounts.as_mut_ptr().cast::<AccountView>();
		// SAFETY: `total == 1` and `MAX_ACCOUNTS >= 1`.
		cursor = unsafe { deserialize_first_account(first_ptr, base) };
	} else if total > 1 {
		let base = accounts.as_mut_ptr().cast::<AccountView>();
		// SAFETY: `total >= 2` and `MAX_ACCOUNTS >= 1`.
		cursor = unsafe { deserialize_first_account(first_ptr, base) };

		let capped = if MAX_ACCOUNTS < pinocchio::MAX_TX_ACCOUNTS {
			total.min(MAX_ACCOUNTS)
		} else {
			total
		};
		let mut to_skip = total - capped;
		processed = capped;

		if pinocchio::hint::likely(capped == 2) {
			// SAFETY: `capped == 2 <= MAX_ACCOUNTS`, so slot 1 exists.
			cursor = unsafe { deserialize_next_account(cursor, base.add(1), base) };
		} else if capped == 3 {
			// SAFETY: `capped == 3 <= MAX_ACCOUNTS`, so slots 1..=2 exist.
			unsafe {
				cursor = deserialize_next_account(cursor, base.add(1), base);
				cursor = deserialize_next_account(cursor, base.add(2), base);
			}
		} else if capped > 3 {
			let mut remaining = capped - 1;
			let mut slot = unsafe { base.add(1) };

			while remaining >= 4 {
				// SAFETY: at least 4 slots remain within `capped <= MAX_ACCOUNTS`.
				unsafe {
					cursor = deserialize_next_account(cursor, slot, base);
					cursor = deserialize_next_account(cursor, slot.add(1), base);
					cursor = deserialize_next_account(cursor, slot.add(2), base);
					cursor = deserialize_next_account(cursor, slot.add(3), base);
					slot = slot.add(4);
				}
				remaining -= 4;
			}
			if (remaining & 2) != 0 {
				// SAFETY: at least 2 slots remain within `capped <= MAX_ACCOUNTS`.
				unsafe {
					cursor = deserialize_next_account(cursor, slot, base);
					cursor = deserialize_next_account(cursor, slot.add(1), base);
					slot = slot.add(2);
				}
			}
			if (remaining & 1) != 0 {
				// SAFETY: 1 slot remains within `capped <= MAX_ACCOUNTS`.
				unsafe {
					cursor = deserialize_next_account(cursor, slot, base);
				}
			}
		}

		if MAX_ACCOUNTS < pinocchio::MAX_TX_ACCOUNTS {
			while to_skip > 0 {
				to_skip -= 1;
				let account = cursor.cast::<RuntimeAccount>();
				// SAFETY: `account` points to the serialized account record.
				if unsafe { (*account).borrow_state } == NON_DUP_MARKER {
					// SAFETY: advance past the entire non-duplicated record.
					cursor = unsafe {
						let data_len = (*account).data_len as usize;
						cursor
							.add(size_of::<u64>() + STATIC_ACCOUNT_DATA + data_len)
							.map_addr(|address| {
								(address + RECORD_ALIGNMENT - 1) & !(RECORD_ALIGNMENT - 1)
							})
					};
				} else {
					// SAFETY: a duplicate record is 8 bytes long.
					cursor = unsafe { cursor.add(size_of::<u64>()) };
				}
			}
		}
	}

	// SAFETY: after all account records, the loader serializes the 8-byte
	// instruction-data length, the instruction-data bytes, and the 32-byte
	// program ID.
	unsafe {
		let instruction_data_len = *cursor.cast::<u64>() as usize;
		let instruction_data_ptr = cursor.add(size_of::<u64>());
		let instruction_data =
			core::slice::from_raw_parts(instruction_data_ptr, instruction_data_len);
		let program_id = &*instruction_data_ptr
			.add(instruction_data_len)
			.cast::<Address>();

		(program_id, processed, instruction_data)
	}
}

/// Deserializes the loader's input, runs `process_instruction`, and returns
/// its result as the entrypoint's `u64` status.
///
/// Uses [`deserialize_input`] (strict-provenance binary-decomposed unrolling
/// with 1- and 2-account fast paths) while keeping `ProgramError::into`
/// directly on the cold error arm so LLVM neither hoists shifts across the
/// `Ok(())` return nor merges inlined error paths into a dynamic `ProgramResult`
/// epilogue.
///
/// # Safety
///
/// `input` must point to the program input buffer the SVM loader passes to
/// the `entrypoint` symbol, valid for the whole instruction. This is the
/// contract of `pinocchio::entrypoint::deserialize`.
#[doc(hidden)]
#[inline(always)]
#[allow(unsafe_code)]
pub unsafe fn __process_entrypoint<const MAX_ACCOUNTS: usize>(
	input: *mut u8,
	process_instruction: fn(&Address, &mut [AccountView], &[u8]) -> ProgramResult,
) -> u64 {
	let mut accounts = [const { MaybeUninit::<AccountView>::uninit() }; MAX_ACCOUNTS];
	// SAFETY: the caller upholds `deserialize_input`'s contract for `input`.
	let (program_id, count, instruction_data) =
		unsafe { deserialize_input::<MAX_ACCOUNTS>(input, &mut accounts) };
	// SAFETY: `deserialize_input` initialized the first `count` slots, and `count`
	// never exceeds `MAX_ACCOUNTS`.
	let accounts = unsafe {
		core::slice::from_raw_parts_mut(accounts.as_mut_ptr().cast::<AccountView>(), count)
	};

	match process_instruction(program_id, accounts, instruction_data) {
		Ok(()) => pinocchio::SUCCESS,
		Err(error) => error.into(),
	}
}

/// Computes the 8-byte-aligned SIMD-0449 account-pointer slice immediately
/// after the 32-byte program ID.
///
/// # Safety
///
/// `program_id_ptr` must point to the 32-byte program ID inside a complete
/// SIMD-0449 loader input buffer.
#[inline(always)]
#[allow(unsafe_code)]
unsafe fn align_account_pointers(program_id_ptr: *mut u8) -> core::ptr::NonNull<AccountView> {
	const {
		assert!(
			size_of::<AccountView>() == size_of::<*mut RuntimeAccount>(),
			"AccountView must be layout-compatible with a single account pointer"
		);
		assert!(
			align_of::<AccountView>() == RECORD_ALIGNMENT,
			"AccountView alignment must match the 8-byte SIMD-0449 pointer table"
		);
	}

	// SAFETY: under SIMD-0449 the loader writes 0..=7 zero padding bytes after
	// the 32-byte program ID so the `[u64; accounts_len]` pointer slice starts
	// on an 8-byte boundary inside (or one byte past the end of, when empty)
	// the non-null loader input region.
	unsafe {
		let aligned = program_id_ptr
			.add(size_of::<Address>())
			.map_addr(|address| (address + RECORD_ALIGNMENT - 1) & !(RECORD_ALIGNMENT - 1))
			.cast::<AccountView>();
		// Tell LLVM explicitly that pointer alignment inside the non-null input
		// region cannot produce null, eliminating spurious niche null checks on
		// `Result<RouteAccounts, u64>`.
		core::hint::assert_unchecked(!aligned.is_null());
		core::ptr::NonNull::new_unchecked(aligned)
	}
}

/// Copies an account's initial `data_len` into its `padding` header bytes so
/// `AccountView::resize` can enforce the per-instruction growth cap.
#[cfg(feature = "account-resize")]
#[inline(always)]
#[allow(unsafe_code)]
unsafe fn store_original_data_len(account: *mut RuntimeAccount) {
	// SAFETY: `account` points to a valid `RuntimeAccount` header inside the
	// loader input buffer, and no references to it exist yet.
	unsafe {
		let data_len = core::ptr::addr_of!((*account).data_len).read() as u32;
		core::ptr::addr_of_mut!((*account).padding).write(data_len.to_le_bytes());
	}
}

/// Records every account's original `data_len` in `RuntimeAccount::padding`
/// over a SIMD-0449 pointer slice using a compact inline loop (which LLVM
/// completely unrolls for constant small `count` and emits as one tight loop
/// for runtime `count`).
#[cfg(feature = "account-resize")]
#[inline(always)]
#[allow(unsafe_code)]
unsafe fn init_original_data_lengths_inline(accounts_ptr: *mut AccountView, count: usize) {
	let mut cur = accounts_ptr.cast::<*mut RuntimeAccount>();
	// SAFETY: `count` valid pointers exist at `accounts_ptr`.
	let end = unsafe { cur.add(count) };

	while cur < end {
		// SAFETY: `cur < end`, so the pointer slot and its `RuntimeAccount`
		// header are valid inside the loader input buffer.
		unsafe {
			store_original_data_len(*cur);
			cur = cur.add(1);
		}
	}
}

/// Records every account's original `data_len` in `RuntimeAccount::padding`
/// over a runtime-sized SIMD-0449 pointer slice, peeling slots 0 and 1 so
/// 1- and 2-account instructions avoid loop setup overhead.
#[cfg(feature = "account-resize")]
#[inline(always)]
#[allow(unsafe_code)]
unsafe fn init_original_data_lengths_dynamic(accounts_ptr: *mut AccountView, count: usize) {
	if count == 0 {
		return;
	}
	let base = accounts_ptr.cast::<*mut RuntimeAccount>();
	// SAFETY: `count >= 1`, so slot 0 exists.
	unsafe { store_original_data_len(*base) };
	if count == 1 {
		return;
	}
	// SAFETY: `count >= 2`, so slot 1 exists.
	unsafe { store_original_data_len(*base.add(1)) };
	if count == 2 {
		return;
	}
	// SAFETY: `count > 2` valid pointers exist at `accounts_ptr`.
	let mut cur = unsafe { base.add(2) };
	// SAFETY: `count` valid pointers exist at `accounts_ptr`.
	let end = unsafe { base.add(count) };
	while cur < end {
		// SAFETY: `cur < end`, so the pointer slot and its `RuntimeAccount`
		// header are valid inside the loader input buffer.
		unsafe {
			store_original_data_len(*cur);
			cur = cur.add(1);
		}
	}
}

/// Initializes `RuntimeAccount::padding` for `count` accounts, choosing inline
/// codegen or a single out-of-line helper for multi-route programs.
#[cfg(feature = "account-resize")]
#[inline(never)]
#[allow(unsafe_code)]
unsafe fn init_original_data_lengths_shared(accounts_ptr: *mut AccountView, count: usize) {
	// SAFETY: caller upholds the loader pointer-slice contract.
	unsafe { init_original_data_lengths_inline(accounts_ptr, count) };
}

#[cfg(feature = "account-resize")]
#[inline(always)]
#[allow(unsafe_code)]
unsafe fn init_original_data_lengths<const SHARED: bool>(
	accounts_ptr: *mut AccountView,
	count: usize,
) {
	if SHARED {
		// SAFETY: caller upholds the loader pointer-slice contract.
		unsafe { init_original_data_lengths_shared(accounts_ptr, count) };
	} else {
		// SAFETY: caller upholds the loader pointer-slice contract.
		unsafe { init_original_data_lengths_inline(accounts_ptr, count) };
	}
}

/// Sound O(N) duplicate-flag scan over a SIMD-0449 account pointer slice.
///
/// Maintains the running maximum pointer address `prev`:
/// - If `dup_flags & DUP_ANY_MASK == 0`, every address strictly exceeded all
///   earlier addresses (`0 < p[0] < p[1] < ...`), proving no pair is equal.
/// - If `dup_flags & DUP_WRITABLE_MASK == 0`, no writable account repeated an
///   earlier address (since any earlier occurrence leaves `prev >= p[i]`, so a
///   later equal writable slot necessarily sees `addr <= prev` and sets
///   `DUP_WRITABLE_MASK`).
///
/// Distinguishing read-only duplicates from writable duplicates matches legacy
/// `walk_accounts`, so omitted optional accounts filled with read-only
/// `program_id` do not trigger the cold writable-aliasing validator.
#[cfg(any(not(feature = "account-resize"), test, kani))]
#[inline(always)]
pub(crate) fn scan_direct_dup_flags(accounts: &[AccountView]) -> u8 {
	let mut prev = 0_usize;
	let mut dup_flags = 0_u8;

	for &account in accounts {
		let addr = account.account_ptr().addr();
		if pinocchio::hint::unlikely(addr <= prev) {
			dup_flags |= DUP_ANY_MASK;
			if account.is_writable() {
				dup_flags |= DUP_WRITABLE_MASK;
			}
		} else {
			prev = addr;
		}
	}

	dup_flags
}

/// Convenience wrapper returning whether `accounts` has strictly ascending
/// pointer addresses (zero duplicates of any kind).
#[cfg(any(test, kani))]
#[inline(always)]
pub(crate) fn has_no_duplicates_ascending(accounts: &[AccountView]) -> bool {
	scan_direct_dup_flags(accounts) == 0
}

/// Prepares `count` accounts for direct route slicing in a single pass: when
/// `account-resize` is enabled, records each account's original `data_len` in
/// `RuntimeAccount::padding`; when `NEEDS_DUP_CHECK` is `true`, simultaneously
/// computes `DUP_ANY_MASK` / `DUP_WRITABLE_MASK` via running-maximum pointer
/// monotonicity so read-only duplicates (such as omitted optional-account
/// `program_id` sentinels) do not trigger writable-aliasing checks.
#[inline(always)]
#[allow(unsafe_code)]
unsafe fn prepare_direct_route_inline(accounts_ptr: *mut AccountView, count: usize) -> u8 {
	#[cfg(feature = "account-resize")]
	{
		let mut cur = accounts_ptr.cast::<*mut RuntimeAccount>();
		// SAFETY: `count` valid pointers exist at `accounts_ptr`.
		let end = unsafe { cur.add(count) };
		let mut prev = 0_usize;
		let mut dup_flags = 0_u8;

		while cur < end {
			// SAFETY: `cur < end`, so the pointer slot and its
			// `RuntimeAccount` header are valid inside the loader input buffer.
			let account = unsafe { *cur };
			// SAFETY: no references to `account` exist yet.
			unsafe { store_original_data_len(account) };
			let addr = account.addr();
			if pinocchio::hint::unlikely(addr <= prev) {
				dup_flags |= DUP_ANY_MASK;
				// SAFETY: `account` is a valid `RuntimeAccount` header.
				if unsafe { AccountView::new_unchecked(account) }.is_writable() {
					dup_flags |= DUP_WRITABLE_MASK;
				}
			} else {
				prev = addr;
			}
			// SAFETY: `cur < end`.
			cur = unsafe { cur.add(1) };
		}

		dup_flags
	}

	#[cfg(not(feature = "account-resize"))]
	{
		// SAFETY: `accounts_ptr` points to `count` valid `AccountView`s.
		let accounts = unsafe { core::slice::from_raw_parts(accounts_ptr, count) };
		scan_direct_dup_flags(accounts)
	}
}

#[inline(never)]
#[allow(unsafe_code)]
unsafe fn prepare_direct_route_shared_with_dup(accounts_ptr: *mut AccountView, count: usize) -> u8 {
	// SAFETY: caller upholds the loader pointer-slice contract.
	unsafe { prepare_direct_route_inline(accounts_ptr, count) }
}

#[inline(always)]
#[allow(unsafe_code)]
unsafe fn prepare_direct_route<const NEEDS_DUP_CHECK: bool, const SHARED: bool>(
	accounts_ptr: *mut AccountView,
	count: usize,
) -> u8 {
	if const { NEEDS_DUP_CHECK } {
		if SHARED {
			// SAFETY: caller upholds the loader pointer-slice contract.
			unsafe { prepare_direct_route_shared_with_dup(accounts_ptr, count) }
		} else {
			// SAFETY: caller upholds the loader pointer-slice contract.
			unsafe { prepare_direct_route_inline(accounts_ptr, count) }
		}
	} else {
		#[cfg(feature = "account-resize")]
		// SAFETY: caller upholds the loader pointer-slice contract.
		unsafe {
			init_original_data_lengths::<SHARED>(accounts_ptr, count);
		}
		0
	}
}

#[inline(always)]
fn inline_count_mismatch_status(count: usize, expected: usize) -> u64 {
	match count.cmp(&expected) {
		core::cmp::Ordering::Less => {
			builtin_program_error_to_u64(ProgramError::NotEnoughAccountKeys)
		}
		core::cmp::Ordering::Equal | core::cmp::Ordering::Greater => {
			u64::from(PinaProgramError::TooManyAccountKeys as u32)
		}
	}
}

#[cold]
#[inline(never)]
fn direct_not_writable_status(account: AccountView) -> u64 {
	let _ = crate::impls::validate_writable(account);
	builtin_program_error_to_u64(ProgramError::InvalidAccountData)
}

/// Exact pairwise writability and mutable-aliasing validator returning the SVM
/// `u64` status directly so cold fallbacks avoid an intermediate `u8 -> u64`
/// status-mapping stub.
#[cold]
#[inline(never)]
pub(crate) fn direct_validate_mut_aliasing_64_status(
	mut accounts: &[AccountView],
	mut mask_i: u64,
) -> u64 {
	while mask_i != 0 {
		let Some((&account_i, rest)) = accounts.split_first() else {
			break;
		};
		let next_mask = mask_i >> 1;
		if (mask_i & 1) != 0 {
			if !account_i.is_writable() {
				let _ = crate::impls::validate_writable(account_i);
				return builtin_program_error_to_u64(ProgramError::InvalidAccountData);
			}
			let mut rem = rest;
			let mut mask_j = next_mask;
			while mask_j != 0 {
				let Some((&account_j, inner_rest)) = rem.split_first() else {
					break;
				};
				if (mask_j & 1) != 0 && account_i == account_j {
					return u64::from(PinaProgramError::DuplicateMutableAccount as u32);
				}
				rem = inner_rest;
				mask_j >>= 1;
			}
		}
		accounts = rest;
		mask_i = next_mask;
	}

	pinocchio::SUCCESS
}

/// Linear O(K) writability and strict-monotonicity fast-path predicate over a
/// direct pointer slice.
///
/// Returns `true` only when every slot marked in `mut_mask` is writable and its
/// pointer address strictly exceeds every earlier mutable slot's address,
/// guaranteeing pairwise distinctness. Returns `false` when any mutable slot is
/// read-only or non-ascending so the caller can invoke the exact pairwise
/// fallback [`direct_validate_mut_aliasing_64_status`].
#[inline(always)]
pub(crate) fn precheck_direct_mut_64_fast(mut accounts: &[AccountView], mut mut_mask: u64) -> bool {
	let mut prev_addr = 0_usize;

	while mut_mask != 0 {
		let Some((&account, rest)) = accounts.split_first() else {
			break;
		};
		if (mut_mask & 1) != 0 {
			let addr = account.account_ptr().addr();
			if pinocchio::hint::unlikely(!account.is_writable() || addr <= prev_addr) {
				return false;
			}
			prev_addr = addr;
		}
		accounts = rest;
		mut_mask >>= 1;
	}

	true
}

/// Shared single-pass count, `account-resize` padding, writability, and
/// strict-monotonicity precheck for multi-route (`SHARED == true`) or
/// high-mutable-count (`K >= 5`) exact routes.
///
/// Places `(accounts_ptr, expected, mut_mask)` in `r1..r3` so the cold
/// fallback to [`direct_validate_mut_aliasing_64_status`] needs zero register
/// shuffles, then fuses count validation, `RuntimeAccount::padding`
/// initialization (when `account-resize` is enabled), and mutable-slot
/// writability + monotonicity verification into one out-of-line pass.
#[inline(never)]
#[allow(unsafe_code)]
#[expect(
	clippy::cast_ptr_alignment,
	reason = "the loader 8-byte aligns its input region, including accounts_len"
)]
unsafe fn validate_exact_direct_shared(
	accounts_ptr: *mut AccountView,
	expected: usize,
	mut_mask: u64,
	input: *mut u8,
) -> u64 {
	// SAFETY: `input` begins with the 8-byte aligned `accounts_len`.
	let accounts_len = unsafe { *input.cast::<u64>() } as usize;
	if pinocchio::hint::unlikely(accounts_len != expected) {
		return inline_count_mismatch_status(accounts_len, expected);
	}

	// SAFETY: `accounts_len == expected` valid pointers exist at `accounts_ptr`.
	unsafe { validate_exact_direct_slice_shared(accounts_ptr, expected, mut_mask) }
}

/// Single-pass `account-resize` padding + mutable-slot writability and
/// strict-monotonicity verification over `accounts_ptr[0..expected]`.
#[inline(always)]
#[allow(unsafe_code)]
unsafe fn validate_exact_direct_slice_shared(
	accounts_ptr: *mut AccountView,
	expected: usize,
	mut_mask: u64,
) -> u64 {
	#[cfg(feature = "account-resize")]
	{
		let mut cur = accounts_ptr.cast::<*mut RuntimeAccount>();
		// SAFETY: `expected` valid pointers exist at `accounts_ptr`.
		let end = unsafe { cur.add(expected) };
		let mut mask = mut_mask;
		let mut prev_addr = 0_usize;

		while cur < end {
			// SAFETY: `cur < end`.
			let account = unsafe { *cur };
			// SAFETY: no references to `account` exist yet.
			unsafe { store_original_data_len(account) };
			if (mask & 1) != 0 {
				let addr = account.addr();
				// SAFETY: `account` is a valid `RuntimeAccount` header.
				if pinocchio::hint::likely(
					unsafe { AccountView::new_unchecked(account) }.is_writable()
						&& addr > prev_addr,
				) {
					prev_addr = addr;
				} else {
					// Sentinel: `usize::MAX` cannot be exceeded by any valid
					// address, so it stays latched for the rest of the loop
					// while remaining accounts still get their original
					// `data_len` stored, then triggers exact validation below.
					prev_addr = usize::MAX;
				}
			}
			mask >>= 1;
			// SAFETY: `cur < end`.
			cur = unsafe { cur.add(1) };
		}

		if pinocchio::hint::unlikely(prev_addr == usize::MAX) {
			// SAFETY: `expected` valid `AccountView`s exist.
			let accounts = unsafe { core::slice::from_raw_parts(accounts_ptr, expected) };
			return direct_validate_mut_aliasing_64_status(accounts, mut_mask);
		}

		pinocchio::SUCCESS
	}

	#[cfg(not(feature = "account-resize"))]
	{
		// SAFETY: `expected` valid `AccountView`s exist at `accounts_ptr`.
		let accounts = unsafe { core::slice::from_raw_parts(accounts_ptr, expected) };
		if pinocchio::hint::likely(precheck_direct_mut_64_fast(accounts, mut_mask)) {
			pinocchio::SUCCESS
		} else {
			direct_validate_mut_aliasing_64_status(accounts, mut_mask)
		}
	}
}

/// Fused single-pass `account-resize` padding + writability/monotonicity fast
/// path for small constant `SLOTS <= 4` exact routes in multi-route routers.
///
/// Unrolls cleanly at compile time, loads each account pointer once, skips the
/// `addr <= prev_addr` check on the first mutable slot, and uses exact `!=`
/// when `K == 2`. Any failure returns `false` so the caller falls back to
/// [`validate_exact_direct_shared`], which finishes any remaining padding
/// stores and performs exact pairwise validation.
#[inline(always)]
#[allow(unsafe_code)]
unsafe fn validate_exact_direct_inline_fast_and_resize<const SLOTS: usize, const MUT_MASK: u64>(
	accounts_ptr: *mut AccountView,
) -> bool {
	let base = accounts_ptr.cast::<*mut RuntimeAccount>();
	let mut prev_addr = 0_usize;
	let mut seen_mut = false;
	let mut i = 0_usize;

	while i < SLOTS {
		// SAFETY: `i < SLOTS` valid pointers exist at `accounts_ptr`.
		let account = unsafe { *base.add(i) };
		#[cfg(feature = "account-resize")]
		// SAFETY: no references to `account` exist yet.
		unsafe {
			store_original_data_len(account);
		}
		if (MUT_MASK & (1_u64 << i)) != 0 {
			// SAFETY: `account` is a valid `RuntimeAccount` header.
			if pinocchio::hint::unlikely(
				!unsafe { AccountView::new_unchecked(account) }.is_writable(),
			) {
				return false;
			}
			let addr = account.addr();
			if seen_mut {
				let conflict = if const { MUT_MASK.count_ones() == 2 } {
					addr == prev_addr
				} else {
					addr <= prev_addr
				};
				if pinocchio::hint::unlikely(conflict) {
					return false;
				}
			}
			prev_addr = addr;
			seen_mut = true;
		}
		i += 1;
	}

	true
}

/// Validates an exact route on a shared multi-route router (`SHARED == true`),
/// inlining the fused count + resize + writability/monotonicity fast path for
/// small routes (`SLOTS <= 4` or `!account-resize`) with cold fallback to
/// [`validate_exact_direct_shared`].
#[inline(always)]
#[allow(unsafe_code)]
#[expect(
	clippy::cast_ptr_alignment,
	reason = "the loader 8-byte aligns its input region, including accounts_len"
)]
unsafe fn validate_exact_direct_shared_or_inline<const SLOTS: usize, const MUT_MASK: u64>(
	accounts_ptr: *mut AccountView,
	input: *mut u8,
) -> u64 {
	if const {
		(SLOTS <= INLINE_PRECHECK_FAST_LIMIT || !cfg!(feature = "account-resize"))
			&& MUT_MASK.count_ones() <= 4
	} {
		// SAFETY: `input` begins with the 8-byte aligned `accounts_len`.
		let accounts_len = unsafe { *input.cast::<u64>() } as usize;
		let fast_ok = pinocchio::hint::likely(accounts_len == SLOTS)
			// SAFETY: `accounts_len == SLOTS` valid pointers exist at `accounts_ptr`.
			&& unsafe {
				validate_exact_direct_inline_fast_and_resize::<SLOTS, MUT_MASK>(accounts_ptr)
			};
		if pinocchio::hint::likely(fast_ok) {
			return pinocchio::SUCCESS;
		}
	}

	// SAFETY: `input` and `accounts_ptr` belong to the loader input.
	unsafe { validate_exact_direct_shared(accounts_ptr, SLOTS, MUT_MASK, input) }
}

/// Inline boolean fast-path predicate for `2 <= K = MUT_MASK.count_ones() <= 4`.
///
/// Caller (`validate_exact_direct_inline`) already handles `K == 0` and
/// `K == 1`. Returns `true` only when every mutable slot is writable and
/// pairwise distinct (strictly ascending addresses for `K >= 3`).
#[inline(always)]
fn validate_exact_direct_inline_fast<const MUT_MASK: u64>(accounts: &[AccountView]) -> bool {
	if const { MUT_MASK.count_ones() == 2 } {
		let a = accounts[const { crate::traits::nth_set_bit(MUT_MASK, 0) }];
		let b = accounts[const { crate::traits::nth_set_bit(MUT_MASK, 1) }];
		a.is_writable() && b.is_writable() && a != b
	} else if const { MUT_MASK.count_ones() == 3 } {
		let a = accounts[const { crate::traits::nth_set_bit(MUT_MASK, 0) }];
		let b = accounts[const { crate::traits::nth_set_bit(MUT_MASK, 1) }];
		let c = accounts[const { crate::traits::nth_set_bit(MUT_MASK, 2) }];
		a.is_writable()
			&& b.is_writable()
			&& c.is_writable()
			&& a.account_ptr().addr() < b.account_ptr().addr()
			&& b.account_ptr().addr() < c.account_ptr().addr()
	} else {
		let a = accounts[const { crate::traits::nth_set_bit(MUT_MASK, 0) }];
		let b = accounts[const { crate::traits::nth_set_bit(MUT_MASK, 1) }];
		let c = accounts[const { crate::traits::nth_set_bit(MUT_MASK, 2) }];
		let d = accounts[const { crate::traits::nth_set_bit(MUT_MASK, 3) }];
		a.is_writable()
			&& b.is_writable()
			&& c.is_writable()
			&& d.is_writable()
			&& a.account_ptr().addr() < b.account_ptr().addr()
			&& b.account_ptr().addr() < c.account_ptr().addr()
			&& c.account_ptr().addr() < d.account_ptr().addr()
	}
}

/// Inline writability and strict-monotonicity validation specialized by the
/// compile-time mutable count `K = MUT_MASK.count_ones()` (`0..=4`).
///
/// Used directly by [`DirectEntrypointInput::parse_exact_route_with_mut`] and
/// verified exhaustively by Kani against [`direct_validate_mut_aliasing_64_status`].
#[inline(always)]
pub(crate) fn validate_exact_direct_inline<const MUT_MASK: u64>(accounts: &[AccountView]) -> u64 {
	if const { MUT_MASK.is_power_of_two() } {
		let account = accounts[const { crate::traits::nth_set_bit(MUT_MASK, 0) }];
		if pinocchio::hint::unlikely(!account.is_writable()) {
			return direct_not_writable_status(account);
		}
	} else if const { MUT_MASK != 0 }
		&& pinocchio::hint::unlikely(!validate_exact_direct_inline_fast::<MUT_MASK>(accounts))
	{
		return direct_validate_mut_aliasing_64_status(accounts, MUT_MASK);
	}

	pinocchio::SUCCESS
}

/// Shared O(K) writability and strict-monotonicity check entry point for Kani
/// proofs and direct slice unit tests (delegates to the same shared logic used
/// by [`DirectEntrypointInput::parse_exact_route_with_mut`]).
#[cfg(any(test, kani))]
#[allow(unsafe_code)]
pub(crate) fn precheck_direct_mut_64_shared(accounts: &mut [AccountView], mut_mask: u64) -> u64 {
	// SAFETY: `accounts` is a valid mutable slice of `accounts.len()`
	// `AccountView`s pointing to valid `RuntimeAccount` headers.
	unsafe { validate_exact_direct_slice_shared(accounts.as_mut_ptr(), accounts.len(), mut_mask) }
}

/// Pre-resolved SIMD-0449 account-pointer slice used by multi-route
/// (`SHARED_WALK == true`) generated routers so [`align_account_pointers`] is
/// computed once before the route `match` instead of being duplicated in every
/// match arm while keeping `input` in `r1`.
#[doc(hidden)]
pub struct ResolvedDirectInput<'a> {
	input: *mut u8,
	accounts_ptr: core::ptr::NonNull<AccountView>,
	instruction_data: *mut u8,
	_marker: PhantomData<&'a mut [AccountView]>,
}

impl<'a> ResolvedDirectInput<'a> {
	#[inline(always)]
	#[allow(unsafe_code)]
	#[expect(
		clippy::cast_ptr_alignment,
		reason = "the loader 8-byte aligns its input region, including accounts_len"
	)]
	fn accounts_len(&self) -> usize {
		// SAFETY: `self.input` begins with the 8-byte aligned `accounts_len`.
		unsafe { *self.input.cast::<u64>() as usize }
	}

	#[inline(always)]
	#[allow(unsafe_code)]
	pub fn parse_route<
		const SLOTS: usize,
		const MODE: u8,
		const NEEDS_DUP_CHECK: bool,
		const SHARED: bool,
	>(
		self,
	) -> Result<RouteAccounts<'a>, ProgramError> {
		let accounts_len = self.accounts_len();
		let count = match MODE {
			ROUTE_EXACT => {
				if pinocchio::hint::unlikely(accounts_len != SLOTS) {
					return Err(match accounts_len.cmp(&SLOTS) {
						core::cmp::Ordering::Less => ProgramError::NotEnoughAccountKeys,
						core::cmp::Ordering::Equal | core::cmp::Ordering::Greater => {
							PinaProgramError::TooManyAccountKeys.into()
						}
					});
				}
				SLOTS
			}
			ROUTE_BOUNDED => {
				if pinocchio::hint::unlikely(accounts_len > SLOTS) {
					return Err(PinaProgramError::TooManyAccountKeys.into());
				}
				accounts_len
			}
			_ => accounts_len.min(SLOTS),
		};

		let accounts_ptr = self.accounts_ptr.as_ptr();
		// SAFETY: `self.accounts_ptr` is `NonNull`.
		unsafe { core::hint::assert_unchecked(!accounts_ptr.is_null()) };
		// SAFETY: `count <= accounts_len` pointers exist at `accounts_ptr`.
		let dup_flags =
			unsafe { prepare_direct_route::<NEEDS_DUP_CHECK, SHARED>(accounts_ptr, count) };
		// SAFETY: `count <= accounts_len`, and consuming `self` by value
		// guarantees unique mutable access for lifetime `'a`.
		let accounts = unsafe { core::slice::from_raw_parts_mut(accounts_ptr, count) };

		Ok(RouteAccounts {
			accounts,
			dup_flags,
		})
	}

	#[inline(always)]
	#[allow(unsafe_code)]
	pub fn parse_exact_route_with_mut<
		's,
		const SLOTS: usize,
		const SHARED: bool,
		const MUT_MASK: u64,
	>(
		self,
		_single: &'s mut MaybeUninit<AccountView>,
	) -> Result<PrecheckedRouteAccounts<'s, MUT_MASK>, u64>
	where
		'a: 's,
	{
		const {
			assert!(
				SLOTS >= 64 || (MUT_MASK >> SLOTS) == 0,
				"MUT_MASK names a slot outside SLOTS"
			);
		}

		if const { SLOTS == 0 } {
			if pinocchio::hint::unlikely(self.accounts_len() != 0) {
				return Err(u64::from(PinaProgramError::TooManyAccountKeys as u32));
			}
			return Ok(PrecheckedRouteAccounts { accounts: &mut [] });
		}

		let accounts_ptr = self.accounts_ptr.as_ptr();

		if const { SHARED } {
			// SAFETY: `self.input` and `accounts_ptr` belong to the loader input.
			let status = unsafe {
				validate_exact_direct_shared_or_inline::<SLOTS, MUT_MASK>(accounts_ptr, self.input)
			};
			if pinocchio::hint::unlikely(status != pinocchio::SUCCESS) {
				return Err(status);
			}
			// SAFETY: `self.accounts_ptr` is `NonNull`, and the checks above
			// verified `accounts_len == SLOTS`.
			unsafe { core::hint::assert_unchecked(!accounts_ptr.is_null()) };
			let accounts = unsafe { core::slice::from_raw_parts_mut(accounts_ptr, SLOTS) };
			return Ok(PrecheckedRouteAccounts { accounts });
		}

		if const { MUT_MASK.count_ones() >= 5 } {
			// SAFETY: `self.input` and `accounts_ptr` belong to the loader input.
			let status =
				unsafe { validate_exact_direct_shared(accounts_ptr, SLOTS, MUT_MASK, self.input) };
			if pinocchio::hint::unlikely(status != pinocchio::SUCCESS) {
				return Err(status);
			}
			// SAFETY: `self.accounts_ptr` is `NonNull`, and
			// `validate_exact_direct_shared` verified `accounts_len == SLOTS`.
			unsafe { core::hint::assert_unchecked(!accounts_ptr.is_null()) };
			let accounts = unsafe { core::slice::from_raw_parts_mut(accounts_ptr, SLOTS) };
			return Ok(PrecheckedRouteAccounts { accounts });
		}

		let accounts_len = self.accounts_len();
		if pinocchio::hint::unlikely(accounts_len != SLOTS) {
			return Err(inline_count_mismatch_status(accounts_len, SLOTS));
		}

		#[cfg(feature = "account-resize")]
		// SAFETY: `accounts_len == SLOTS` valid pointers exist at `accounts_ptr`.
		unsafe {
			init_original_data_lengths_inline(accounts_ptr, SLOTS);
		}

		// SAFETY: `self.accounts_ptr` is `NonNull` and `accounts_len == SLOTS`.
		unsafe { core::hint::assert_unchecked(!accounts_ptr.is_null()) };
		let accounts = unsafe { core::slice::from_raw_parts_mut(accounts_ptr, SLOTS) };
		let status = validate_exact_direct_inline::<MUT_MASK>(accounts);
		if pinocchio::hint::unlikely(status != pinocchio::SUCCESS) {
			return Err(status);
		}

		Ok(PrecheckedRouteAccounts { accounts })
	}

	/// Projects the resolved direct input back to its two raw SIMD-0449
	/// entrypoint pointers for a cold `Migrate` fallback helper.
	#[inline(always)]
	pub fn into_migrate_input(self) -> DirectMigrateInput<'a> {
		DirectMigrateInput {
			input: self.input,
			instruction_data: self.instruction_data,
			_marker: PhantomData,
		}
	}
}

/// The loader's SIMD-0449 input state, before the routed instruction validates
/// or claims its accounts.
///
/// [`crate::dispatch_entrypoint!`]'s entrypoint creates the only one, and the
/// generated router consumes it by value so generated code never handles raw
/// pointers and cannot construct aliasing mutable account slices.
///
/// Storing `input` (`r1`), `program_id_ptr`, and `instruction_data` (`r2`)
/// defers `accounts_len` loads and pointer-table alignment until after
/// program-ID and discriminator routing, lets `SLOTS == 0` / `SLOTS == 1`
/// routes bypass pointer-table math completely, and lets multi-route programs
/// hoist pointer resolution once via [`Self::resolve`].
#[doc(hidden)]
pub struct DirectEntrypointInput<'a> {
	input: *mut u8,
	program_id_ptr: *mut u8,
	instruction_data: *mut u8,
	_marker: PhantomData<&'a mut [AccountView]>,
}

impl<'a> DirectEntrypointInput<'a> {
	/// Resolves the aligned account-pointer table once for a multi-route router
	/// (`SHARED_WALK == true`).
	#[inline(always)]
	#[allow(unsafe_code)]
	pub fn resolve(self) -> ResolvedDirectInput<'a> {
		// SAFETY: `self.program_id_ptr` points to the 32-byte program ID inside
		// a complete SIMD-0449 loader input buffer.
		unsafe {
			let accounts_ptr = align_account_pointers(self.program_id_ptr);
			ResolvedDirectInput {
				input: self.input,
				accounts_ptr,
				instruction_data: self.instruction_data,
				_marker: PhantomData,
			}
		}
	}

	/// Projects the direct input to its two raw SIMD-0449 entrypoint pointers
	/// for a cold `Migrate` fallback helper.
	#[inline(always)]
	pub fn into_migrate_input(self) -> DirectMigrateInput<'a> {
		DirectMigrateInput {
			input: self.input,
			instruction_data: self.instruction_data,
			_marker: PhantomData,
		}
	}

	/// Slices one route's accounts directly from the SIMD-0449 pointer table
	/// with the mode `MODE` selects: [`ROUTE_EXACT`], [`ROUTE_BOUNDED`], or
	/// [`ROUTE_UNBOUNDED`].
	///
	/// # Errors
	///
	/// Returns `NotEnoughAccountKeys` or `TooManyAccountKeys` on a count
	/// violation.
	#[inline(always)]
	#[allow(unsafe_code)]
	pub fn parse_route<
		const SLOTS: usize,
		const MODE: u8,
		const NEEDS_DUP_CHECK: bool,
		const SHARED: bool,
	>(
		self,
	) -> Result<RouteAccounts<'a>, ProgramError> {
		if const { MODE == ROUTE_EXACT && SLOTS == 0 } {
			#[expect(
				clippy::cast_ptr_alignment,
				reason = "the loader 8-byte aligns its input region, including accounts_len"
			)]
			// SAFETY: `self.input` begins with the 8-byte aligned `accounts_len`.
			let accounts_len = unsafe { *self.input.cast::<u64>() } as usize;
			if pinocchio::hint::unlikely(accounts_len != 0) {
				return Err(PinaProgramError::TooManyAccountKeys.into());
			}
			return Ok(RouteAccounts {
				accounts: &mut [],
				dup_flags: 0,
			});
		}

		self.resolve()
			.parse_route::<SLOTS, MODE, NEEDS_DUP_CHECK, SHARED>()
	}

	/// Slices an exact-count route directly from the SIMD-0449 input and
	/// verifies writability and non-aliasing of every slot in `MUT_MASK`.
	///
	/// Specializes `SLOTS == 0` (zero pointer-table math) and `SLOTS == 1`
	/// (direct `r1 + 8` `RuntimeAccount` view into `single`, SROA'd into a
	/// register by LLVM); delegates `SLOTS >= 2` to [`ResolvedDirectInput`].
	///
	/// # Errors
	///
	/// Returns the SVM `u64` status for `NotEnoughAccountKeys`,
	/// `TooManyAccountKeys`, `InvalidAccountData`, or
	/// `DuplicateMutableAccount`.
	#[inline(always)]
	#[allow(unsafe_code)]
	#[expect(
		clippy::cast_ptr_alignment,
		reason = "the loader 8-byte aligns its input region, including accounts_len"
	)]
	pub fn parse_exact_route_with_mut<
		's,
		const SLOTS: usize,
		const SHARED: bool,
		const MUT_MASK: u64,
	>(
		self,
		single: &'s mut MaybeUninit<AccountView>,
	) -> Result<PrecheckedRouteAccounts<'s, MUT_MASK>, u64>
	where
		'a: 's,
	{
		const {
			assert!(
				SLOTS >= 64 || (MUT_MASK >> SLOTS) == 0,
				"MUT_MASK names a slot outside SLOTS"
			);
		}

		if const { SLOTS == 0 } {
			// SAFETY: `self.input` begins with the 8-byte aligned `accounts_len`.
			let accounts_len = unsafe { *self.input.cast::<u64>() } as usize;
			if pinocchio::hint::unlikely(accounts_len != 0) {
				return Err(u64::from(PinaProgramError::TooManyAccountKeys as u32));
			}
			return Ok(PrecheckedRouteAccounts { accounts: &mut [] });
		}

		if const { SLOTS == 1 } {
			// SAFETY: `self.input` begins with the 8-byte aligned `accounts_len`.
			let accounts_len = unsafe { *self.input.cast::<u64>() } as usize;
			if pinocchio::hint::unlikely(accounts_len != 1) {
				return Err(inline_count_mismatch_status(accounts_len, 1));
			}
			// SAFETY: when `accounts_len == 1`, slot 0 can never be a
			// duplicate and its `RuntimeAccount` header always starts at
			// `input + 8`.
			let account = unsafe { self.input.add(size_of::<u64>()).cast::<RuntimeAccount>() };
			#[cfg(feature = "account-resize")]
			// SAFETY: `account` is a valid `RuntimeAccount` header with no references yet.
			unsafe {
				store_original_data_len(account);
			}
			// SAFETY: `account` is a valid, aligned `RuntimeAccount` header.
			let view = unsafe { AccountView::new_unchecked(account) };
			if const { MUT_MASK != 0 } && pinocchio::hint::unlikely(!view.is_writable()) {
				return Err(direct_not_writable_status(view));
			}
			single.write(view);
			// SAFETY: `single` was initialized immediately above.
			let accounts = unsafe { core::slice::from_raw_parts_mut(single.as_mut_ptr(), 1) };
			return Ok(PrecheckedRouteAccounts { accounts });
		}

		self.resolve()
			.parse_exact_route_with_mut::<SLOTS, SHARED, MUT_MASK>(single)
	}

	/// Slices up to `MAX_ACCOUNTS` leading accounts directly from the SIMD-0449
	/// pointer table for the reserved `Migrate` route.
	#[inline(always)]
	#[allow(unsafe_code)]
	pub fn parse_leading<const MAX_ACCOUNTS: usize, const SHARED: bool>(
		self,
	) -> &'a mut [AccountView] {
		let resolved = self.resolve();
		let count = resolved.accounts_len().min(MAX_ACCOUNTS);
		let accounts_ptr = resolved.accounts_ptr.as_ptr();
		#[cfg(feature = "account-resize")]
		// SAFETY: `count <= resolved.accounts_len` pointers exist at `accounts_ptr`.
		unsafe {
			init_original_data_lengths::<SHARED>(accounts_ptr, count);
		}
		// SAFETY: `count <= resolved.accounts_len`, and consuming `self` by value
		// guarantees unique mutable access for lifetime `'a`.
		unsafe { core::slice::from_raw_parts_mut(accounts_ptr, count) }
	}
}

/// Compact two-register (`r1 = input`, `r2 = instruction_data`) handle for
/// SIMD-0449 cold `Migrate` fallback helpers.
///
/// Recomputing `data.len()`, `program_id`, and `accounts_ptr` inside the cold
/// fallback lets LLVM kill those registers before entering the hot
/// discriminator switch, avoiding register spills in inlined route handlers.
#[doc(hidden)]
#[repr(C)]
pub struct DirectMigrateInput<'a> {
	input: *mut u8,
	instruction_data: *mut u8,
	_marker: PhantomData<&'a mut [AccountView]>,
}

impl<'a> DirectMigrateInput<'a> {
	/// Reads the instruction data slice from the SIMD-0449 buffer header.
	#[inline(always)]
	#[allow(unsafe_code)]
	#[expect(
		clippy::cast_ptr_alignment,
		reason = "the loader 8-byte aligns its input region, including ix_data_len"
	)]
	pub fn data(&self) -> &'a [u8] {
		// SAFETY: `DirectMigrateInput` is constructed exclusively from a
		// validated `DirectEntrypointInput` or `ResolvedDirectInput` over a
		// complete SIMD-0449 loader buffer.
		unsafe {
			let ix_data_len = *self.instruction_data.sub(size_of::<u64>()).cast::<u64>() as usize;
			core::slice::from_raw_parts(self.instruction_data, ix_data_len)
		}
	}

	/// Recovers `(program_id, accounts, data)` for the reserved `Migrate` route.
	#[inline(always)]
	#[allow(unsafe_code)]
	#[expect(
		clippy::cast_ptr_alignment,
		reason = "the loader 8-byte aligns its input region, including ix_data_len"
	)]
	pub fn into_parts<const MAX_ACCOUNTS: usize, const SHARED: bool>(
		self,
	) -> (&'a Address, &'a mut [AccountView], &'a [u8]) {
		// SAFETY: `DirectMigrateInput` owns unique mutable access to the
		// SIMD-0449 account slice for `'a`, and `instruction_data` retains full
		// loader-buffer provenance from `__dispatch_entrypoint_direct`.
		unsafe {
			let ix_data_len = *self.instruction_data.sub(size_of::<u64>()).cast::<u64>() as usize;
			let data = core::slice::from_raw_parts(self.instruction_data, ix_data_len);
			let program_id_ptr = self.instruction_data.add(ix_data_len);
			let program_id = &*program_id_ptr.cast::<Address>();
			let accounts = DirectEntrypointInput {
				input: self.input,
				program_id_ptr,
				instruction_data: self.instruction_data,
				_marker: PhantomData,
			}
			.parse_leading::<MAX_ACCOUNTS, SHARED>();
			(program_id, accounts, data)
		}
	}
}

/// Processes a Solana program entrypoint directly from the SIMD-0321 `r2`
/// instruction-data pointer and the SIMD-0449 trailing account-pointer slice.
///
/// Allocates no stack array and walks no account records when `account-resize`
/// is disabled. Under `account-resize`, initializes each account's original
/// `data_len` in `RuntimeAccount::padding` before invoking
/// `process_instruction`.
///
/// # Safety
///
/// `input` and `instruction_data` must be the `r1` and `r2` arguments passed by
/// an SVM loader with both SIMD-0321 and SIMD-0449 active, valid for the whole
/// instruction.
#[doc(hidden)]
#[inline(always)]
#[allow(unsafe_code)]
#[expect(
	clippy::cast_ptr_alignment,
	reason = "the loader 8-byte aligns its input region, including every u64 read here"
)]
pub unsafe fn __process_entrypoint_direct(
	input: *mut u8,
	instruction_data: *mut u8,
	process_instruction: fn(&Address, &mut [AccountView], &[u8]) -> ProgramResult,
) -> u64 {
	// SAFETY: under SIMD-0321 + SIMD-0449 the loader writes `accounts_len` at
	// `input`, `ix_data_len` at `instruction_data - 8`, `ix_data` at
	// `instruction_data`, `program_id` immediately after `ix_data`, 0..=7 bytes
	// of alignment padding, and `[AccountView; accounts_len]` immediately after.
	let (program_id, accounts, data) = unsafe {
		let ix_data_len = *instruction_data.sub(size_of::<u64>()).cast::<u64>() as usize;
		let program_id_ptr = instruction_data.add(ix_data_len);
		let program_id = &*program_id_ptr.cast::<Address>();
		let accounts_len = *input.cast::<u64>() as usize;
		let accounts_ptr = align_account_pointers(program_id_ptr).as_ptr();

		#[cfg(feature = "account-resize")]
		init_original_data_lengths_dynamic(accounts_ptr, accounts_len);

		let accounts = core::slice::from_raw_parts_mut(accounts_ptr, accounts_len);
		let data = core::slice::from_raw_parts(instruction_data, ix_data_len);

		(program_id, accounts, data)
	};

	match process_instruction(program_id, accounts, data) {
		Ok(()) => pinocchio::SUCCESS,
		Err(error) => program_error_to_u64(error),
	}
}

/// Dispatch-first entrypoint using SIMD-0321 (`r2`) and SIMD-0449 (direct
/// account pointers).
///
/// Reads the instruction data and program ID once, then hands
/// [`DirectEntrypointInput`] to the generated router so each route validates
/// counts and mutable aliasing directly on the loader input with zero stack
/// array and zero record walking.
///
/// # Safety
///
/// `input` and `instruction_data` must be the `r1` and `r2` arguments passed by
/// an SVM loader with both SIMD-0321 and SIMD-0449 active, valid for the whole
/// instruction.
#[doc(hidden)]
#[inline(always)]
#[allow(unsafe_code)]
#[expect(
	clippy::cast_ptr_alignment,
	reason = "the loader 8-byte aligns its input region, including every u64 read here"
)]
pub unsafe fn __dispatch_entrypoint_direct<R: DispatchReturn>(
	input: *mut u8,
	instruction_data: *mut u8,
	dispatch: for<'a> fn(DirectEntrypointInput<'a>, &'a Address, &'a [u8]) -> R,
) -> u64 {
	// SAFETY: under SIMD-0321 + SIMD-0449 all regions below lie within the
	// loader's input buffer for the duration of the instruction and are
	// mutually disjoint byte ranges (`accounts` vs `data` vs `program_id`).
	let (program_id, data, direct_input) = unsafe {
		let ix_data_len = *instruction_data.sub(size_of::<u64>()).cast::<u64>() as usize;
		let data = core::slice::from_raw_parts(instruction_data, ix_data_len);
		let program_id_ptr = instruction_data.add(ix_data_len);
		let program_id = &*program_id_ptr.cast::<Address>();

		(
			program_id,
			data,
			DirectEntrypointInput {
				input,
				program_id_ptr,
				instruction_data,
				_marker: PhantomData,
			},
		)
	};

	dispatch(direct_input, program_id, data).into_status()
}

/// Sentinel value in a dense route index table indicating that a discriminator
/// slot either has no route or is handled inline by a `#[pina(hot)]` fast
/// path.
#[doc(hidden)]
pub const ROUTE_INVALID: u8 = u8::MAX;

/// Sentinel value for [`DirectRouteDesc::rem_mut_start`] when a route has no
/// trailing mutable `#[pina(remaining)]` slice.
#[doc(hidden)]
pub const ROUTE_NO_REMAINING_MUT: u8 = 0xFF;

/// [`DirectRouteDesc::flags`] bit indicating the table dispatcher validates
/// writability and aliasing via `mut_mask` (or compact aliasing when
/// [`ROUTE_FLAG_COMPACT_ALIAS`] is set).
#[doc(hidden)]
pub const ROUTE_FLAG_PRECHECK_MUT: u8 = 1 << 0;

/// [`DirectRouteDesc::flags`] bit indicating the table dispatcher validates
/// signer capability handles via `signer_mask` + `opt_mask`.
#[doc(hidden)]
pub const ROUTE_FLAG_PRECHECK_SIGNER: u8 = 1 << 1;

/// [`DirectRouteDesc::flags`] bit indicating the route uses compact aliasing
/// (`Option<&mut>`, `#[pina(unique)]`, or trailing mutable `#[pina(remaining)]`).
#[doc(hidden)]
pub const ROUTE_FLAG_COMPACT_ALIAS: u8 = 1 << 2;

/// [`DirectRouteDesc::flags`] bit indicating a trailing mutable
/// `#[pina(remaining)]` slice rejects intra-slice duplicates.
#[doc(hidden)]
pub const ROUTE_FLAG_REM_DISTINCT: u8 = 1 << 3;

/// Sealed single-register dispatch context passed to [`TableRouteHandler`]
/// thunks by [`__dispatch_direct_table`], [`__dispatch_legacy_table`], and
/// [`__dispatch_slice_table`].
///
/// Private fields bind the account slice to the exact [`DirectRouteDesc`] and
/// `verified_flags` bitmask of prechecks that actually ran and succeeded, so
/// [`crate::__parse_table_route`] can verify that every required writability,
/// aliasing, count, and signer check actually executed before trusting
/// prechecked cursor parsing.
#[doc(hidden)]
pub struct TableDispatchContext<'a> {
	program_id: &'a Address,
	accounts: &'a mut [AccountView],
	data: &'a [u8],
	desc: &'static DirectRouteDesc,
	verified_flags: u8,
}

impl<'a> TableDispatchContext<'a> {
	#[inline(always)]
	pub(crate) fn new(
		program_id: &'a Address,
		accounts: &'a mut [AccountView],
		data: &'a [u8],
		desc: &'static DirectRouteDesc,
		verified_flags: u8,
	) -> Self {
		Self {
			program_id,
			accounts,
			data,
			desc,
			verified_flags,
		}
	}

	#[inline(always)]
	pub(crate) const fn program_id(&self) -> &'a Address {
		self.program_id
	}

	#[inline(always)]
	pub(crate) const fn data(&self) -> &'a [u8] {
		self.data
	}

	#[inline(always)]
	pub(crate) fn take_accounts(&mut self) -> &'a mut [AccountView] {
		core::mem::take(&mut self.accounts)
	}

	/// Verify that the dispatcher actually ran and passed every precheck
	/// required by `plan`.
	#[inline(always)]
	pub(crate) const fn verified_matches(&self, plan: &crate::traits::TablePrecheckPlan) -> bool {
		self.verified_flags == plan.flags()
			&& self.desc.mut_mask == plan.mut_mask
			&& self.desc.signer_mask == plan.signer_mask
			&& self.desc.opt_mask == plan.opt_mask
			&& self.desc.unique_mask == plan.unique_mask
			&& self.desc.min_accounts == plan.min_accounts
			&& self.desc.max_accounts == plan.max_accounts
			&& self.desc.mode == plan.mode
			&& self.desc.rem_mut_start == plan.rem_mut_start
	}
}

/// Non-generic single-register SBF thunk signature invoked via `callx` by the
/// table-driven dispatcher.
///
/// Register layout on SBF:
/// - `r1`: `ctx: &mut TableDispatchContext<'a>`
/// - return `r0`: SVM `u64` status code (`0` for `Ok(())`).
#[doc(hidden)]
pub type TableRouteHandler = for<'a> fn(ctx: &mut TableDispatchContext<'a>) -> u64;

/// Compact 32-byte (power-of-two) `.rodata` descriptor for one
/// table-dispatched instruction route, shared across `dispatch_entrypoint!`,
/// `dispatch_entrypoint_legacy!`, and `nostd_entrypoint!`.
///
/// Fields are crate-private so external callers can only construct descriptors
/// through [`__table_route_desc`], and [`TableDispatchContext::verified_matches`]
/// enforces descriptor/thunk agreement at dispatch time.
///
/// The power-of-two 32-byte stride lets SBF lower table indexing to a single
/// bit-shift (`lsh64 r, 5`) instead of a 64-bit multiply.
#[doc(hidden)]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DirectRouteDesc {
	/// Non-generic thunk that parses accounts and runs the handler.
	pub(crate) handler: TableRouteHandler,
	/// Bitmask of mutable account slots (`0..32`).
	pub(crate) mut_mask: u32,
	/// Bitmask of signer capability-handle slots (`0..32`).
	pub(crate) signer_mask: u32,
	/// Bitmask of optional account slots (`0..32`).
	pub(crate) opt_mask: u32,
	/// Bitmask of `#[pina(unique)]` account slots (`0..32`).
	pub(crate) unique_mask: u32,
	/// Minimum required accounts (`ACCOUNT_MINIMUM`).
	pub(crate) min_accounts: u8,
	/// Maximum accepted accounts (`ACCOUNT_LIMIT`, or
	/// `ENTRYPOINT_ACCOUNT_CAPACITY` when `mode == ROUTE_UNBOUNDED`).
	pub(crate) max_accounts: u8,
	/// Route count mode: [`ROUTE_EXACT`], [`ROUTE_BOUNDED`], or
	/// [`ROUTE_UNBOUNDED`].
	pub(crate) mode: u8,
	/// Precheck bitflags (`ROUTE_FLAG_*`).
	pub(crate) flags: u8,
	/// Starting index of a trailing mutable `#[pina(remaining)]` slice, or
	/// [`ROUTE_NO_REMAINING_MUT`] (`0xFF`) when absent.
	pub(crate) rem_mut_start: u8,
}

const _: () = assert!(
	size_of::<DirectRouteDesc>() == 32,
	"DirectRouteDesc must stay 32 bytes (power-of-two stride) in .rodata"
);

/// Builds a compile-time [`DirectRouteDesc`] for accounts struct `T` and its
/// generated [`TableRouteHandler`] thunk.
#[doc(hidden)]
pub const fn __table_route_desc<'a, T>(
	handler: TableRouteHandler,
	entrypoint_capacity: usize,
) -> DirectRouteDesc
where
	T: crate::ParseAccounts<'a> + crate::TryFromAccountInfos<'a>,
{
	let plan = crate::traits::TablePrecheckPlan::for_accounts::<T>(entrypoint_capacity);

	DirectRouteDesc {
		handler,
		mut_mask: plan.mut_mask,
		signer_mask: plan.signer_mask,
		opt_mask: plan.opt_mask,
		unique_mask: plan.unique_mask,
		min_accounts: plan.min_accounts,
		max_accounts: plan.max_accounts,
		mode: plan.mode,
		flags: plan.flags(),
		rem_mut_start: plan.rem_mut_start,
	}
}

/// Panic-free `O(1)` direct route lookup for gap-free contiguous
/// discriminators `base..base + routes.len()` using `disc.wrapping_sub(base)`.
#[doc(hidden)]
#[inline(always)]
pub fn __lookup_contiguous_route(
	disc: u64,
	base: u64,
	routes: &[DirectRouteDesc],
) -> Option<&DirectRouteDesc> {
	let offset = disc.wrapping_sub(base);
	let slot = offset.min(routes.len() as u64) as usize;
	routes.get(slot)
}

/// Panic-free `O(1)` dense route lookup using `disc.wrapping_sub(base)`.
///
/// Returns `None` when `disc` falls outside `base..base + index_table.len()`,
/// hits a [`ROUTE_INVALID`] gap or `#[pina(hot)]` slot, or references an
/// out-of-range descriptor index.
#[doc(hidden)]
#[inline(always)]
pub fn __lookup_dense_route<'a>(
	disc: u64,
	base: u64,
	index_table: &[u8],
	routes: &'a [DirectRouteDesc],
) -> Option<&'a DirectRouteDesc> {
	let offset = disc.wrapping_sub(base);
	let slot = offset.min(index_table.len() as u64) as usize;
	let &route_idx = index_table.get(slot)?;
	if route_idx == ROUTE_INVALID {
		return None;
	}
	routes.get(usize::from(route_idx))
}

/// Panic-free `O(log N)` binary search over sorted `u64` discriminators.
#[doc(hidden)]
#[inline(never)]
pub fn __lookup_sparse_sorted_route<'a>(
	disc: u64,
	discs: &[u64],
	routes: &'a [DirectRouteDesc],
) -> Option<&'a DirectRouteDesc> {
	let mut lo = 0_usize;
	let mut hi = discs.len();
	while lo < hi {
		let mid = lo + ((hi - lo) >> 1);
		let &key = discs.get(mid)?;
		match key.cmp(&disc) {
			core::cmp::Ordering::Less => lo = mid + 1,
			core::cmp::Ordering::Greater => hi = mid,
			core::cmp::Ordering::Equal => return routes.get(mid),
		}
	}
	None
}

/// Panic-free `O(N)` linear scan for discriminators defined via non-literal
/// `const` expressions.
#[doc(hidden)]
#[inline(never)]
pub fn __lookup_sparse_unsorted_route<'a>(
	disc: u64,
	discs: &[u64],
	routes: &'a [DirectRouteDesc],
) -> Option<&'a DirectRouteDesc> {
	let mut i = 0_usize;
	while let Some(&key) = discs.get(i) {
		if key == disc {
			return routes.get(i);
		}
		i += 1;
	}
	None
}

/// Panic-free signer capability-handle validation for table-dispatched routes.
///
/// Checks every set bit in `signer_mask` against `accounts` in ascending slot
/// order, skipping any slot also marked in `opt_mask` when it is absent past
/// the end of `accounts` or holds `program_id`.
#[inline(always)]
pub(crate) fn validate_signer_mask_64(
	program_id: &Address,
	mut accounts: &[AccountView],
	mut signer_mask: u64,
	mut opt_mask: u64,
) -> u64 {
	while signer_mask != 0 {
		let Some((&account, rest)) = accounts.split_first() else {
			break;
		};
		if (signer_mask & 1) != 0 {
			let omitted = (opt_mask & 1) != 0 && account.address() == program_id;
			if !omitted && pinocchio::hint::unlikely(!account.is_signer()) {
				let _ = crate::impls::validate_signer(account);
				return builtin_program_error_to_u64(ProgramError::MissingRequiredSignature);
			}
		}
		accounts = rest;
		signer_mask >>= 1;
		opt_mask >>= 1;
	}

	pinocchio::SUCCESS
}

/// Returns whether `routes` contains any descriptor requiring compact aliasing
/// validation (`Option<&mut>`, `#[pina(unique)]`, or mutable `#[pina(remaining)]`).
#[doc(hidden)]
pub const fn __table_has_compact(routes: &[DirectRouteDesc]) -> bool {
	let mut i = 0;
	while i < routes.len() {
		if (routes[i].flags & ROUTE_FLAG_COMPACT_ALIAS) != 0 {
			return true;
		}
		i += 1;
	}
	false
}

/// Returns whether `routes` contains any descriptor with prechecked signer
/// capability handles.
#[doc(hidden)]
pub const fn __table_has_signer(routes: &[DirectRouteDesc]) -> bool {
	let mut i = 0;
	while i < routes.len() {
		if (routes[i].flags & ROUTE_FLAG_PRECHECK_SIGNER) != 0 && routes[i].signer_mask != 0 {
			return true;
		}
		i += 1;
	}
	false
}

/// Single-pass `O(N)` writability check for compact-aliasing routes when the
/// legacy loader already proved no forbidden account duplicates exist.
#[inline]
fn validate_compact_writable_only(
	program_id: &Address,
	accounts: &[AccountView],
	mut_mask: u32,
	opt_mask: u32,
	rem_mut_start: u8,
) -> u64 {
	let rem_start = if rem_mut_start == ROUTE_NO_REMAINING_MUT {
		usize::MAX
	} else {
		usize::from(rem_mut_start)
	};
	let mut k = 0_usize;
	while k < accounts.len() {
		let bit_k = 1_u32.checked_shl(k as u32).unwrap_or(0);
		if ((mut_mask & bit_k) != 0 || k >= rem_start)
			&& !((opt_mask & bit_k) != 0 && accounts[k].address() == program_id)
			&& pinocchio::hint::unlikely(!accounts[k].is_writable())
		{
			let _ = crate::impls::validate_writable(accounts[k]);
			return builtin_program_error_to_u64(ProgramError::InvalidAccountData);
		}
		k += 1;
	}
	pinocchio::SUCCESS
}

/// Single-pass `O(K)` writability check for simple-mutable routes when the
/// legacy loader already proved no writable account duplicates exist.
#[inline]
fn validate_simple_writable_only(mut accounts: &[AccountView], mut mut_mask: u64) -> u64 {
	while mut_mask != 0 {
		let Some((&account, rest)) = accounts.split_first() else {
			break;
		};
		if (mut_mask & 1) != 0 && pinocchio::hint::unlikely(!account.is_writable()) {
			let _ = crate::impls::validate_writable(account);
			return builtin_program_error_to_u64(ProgramError::InvalidAccountData);
		}
		accounts = rest;
		mut_mask >>= 1;
	}
	pinocchio::SUCCESS
}

/// Shared non-generic count, writability/aliasing, signer, and thunk-dispatch
/// core used by [`__dispatch_direct_table`], [`__dispatch_legacy_table`], and
/// [`__dispatch_slice_table`].
#[inline]
fn dispatch_table_slice_status<
	const HAS_COMPACT: bool,
	const HAS_SIGNER: bool,
	const MAY_SKIP_DUPS: bool,
>(
	program_id: &Address,
	accounts: &mut [AccountView],
	data: &[u8],
	desc: &'static DirectRouteDesc,
	truncate_unbounded: bool,
	dup_flags: u8,
) -> u64 {
	let min = usize::from(desc.min_accounts);
	let max = usize::from(desc.max_accounts);
	if pinocchio::hint::unlikely(accounts.len() < min) {
		return builtin_program_error_to_u64(ProgramError::NotEnoughAccountKeys);
	}
	let accounts = if pinocchio::hint::unlikely(accounts.len() > max) {
		if desc.mode != ROUTE_UNBOUNDED {
			return u64::from(PinaProgramError::TooManyAccountKeys as u32);
		}
		if truncate_unbounded {
			accounts.split_at_mut(max).0
		} else {
			accounts
		}
	} else {
		accounts
	};

	let mut verified_flags = 0_u8;
	if (desc.flags & ROUTE_FLAG_PRECHECK_MUT) != 0 {
		let mut_mask = u64::from(desc.mut_mask);
		let status = if (desc.flags & ROUTE_FLAG_COMPACT_ALIAS) != 0 {
			if const { !HAS_COMPACT } {
				return builtin_program_error_to_u64(ProgramError::InvalidAccountData);
			}
			let required_dup_mask = if desc.unique_mask != 0 {
				DUP_ANY_MASK
			} else {
				DUP_WRITABLE_MASK
			};
			if const { MAY_SKIP_DUPS }
				&& pinocchio::hint::likely((dup_flags & required_dup_mask) == 0)
			{
				validate_compact_writable_only(
					program_id,
					accounts,
					desc.mut_mask,
					desc.opt_mask,
					desc.rem_mut_start,
				)
			} else {
				let mut_and_opt = mut_mask | (u64::from(desc.opt_mask) << 32);
				let distinct_bit = u64::from((desc.flags & ROUTE_FLAG_REM_DISTINCT) != 0) << 40;
				let unique_and_rem = u64::from(desc.unique_mask)
					| (u64::from(desc.rem_mut_start) << 32)
					| distinct_bit;
				match crate::traits::validate_account_aliasing_compact(
					program_id,
					accounts,
					mut_and_opt,
					unique_and_rem,
				) {
					0 => pinocchio::SUCCESS,
					1 => builtin_program_error_to_u64(ProgramError::InvalidAccountData),
					_ => u64::from(PinaProgramError::DuplicateMutableAccount as u32),
				}
			}
		} else if mut_mask != 0 {
			if const { MAY_SKIP_DUPS }
				&& pinocchio::hint::likely((dup_flags & DUP_WRITABLE_MASK) == 0)
			{
				validate_simple_writable_only(accounts, mut_mask)
			} else if pinocchio::hint::likely(precheck_direct_mut_64_fast(accounts, mut_mask)) {
				pinocchio::SUCCESS
			} else {
				direct_validate_mut_aliasing_64_status(accounts, mut_mask)
			}
		} else {
			pinocchio::SUCCESS
		};
		if pinocchio::hint::unlikely(status != pinocchio::SUCCESS) {
			return status;
		}
		verified_flags |= ROUTE_FLAG_PRECHECK_MUT
			| (desc.flags & (ROUTE_FLAG_COMPACT_ALIAS | ROUTE_FLAG_REM_DISTINCT));
	}

	if (desc.flags & ROUTE_FLAG_PRECHECK_SIGNER) != 0 {
		if desc.signer_mask != 0 {
			if const { !HAS_SIGNER } {
				return builtin_program_error_to_u64(ProgramError::MissingRequiredSignature);
			}
			let status = validate_signer_mask_64(
				program_id,
				accounts,
				u64::from(desc.signer_mask),
				u64::from(desc.opt_mask),
			);
			if pinocchio::hint::unlikely(status != pinocchio::SUCCESS) {
				return status;
			}
		}
		verified_flags |= ROUTE_FLAG_PRECHECK_SIGNER;
	}

	let mut ctx = TableDispatchContext::new(program_id, accounts, data, desc, verified_flags);
	(desc.handler)(&mut ctx)
}

/// Non-generic SIMD-0449 table-dispatch executor behind `dispatch_entrypoint!`.
///
/// Accepts `raw` (`r1 = input`, `r2 = instruction_data`) and `desc` (`r3`) in
/// three SBF registers with zero stack spills, validates count,
/// writability/aliasing, and signer flags, and invokes `desc.handler` via
/// `callx`.
#[doc(hidden)]
#[inline(never)]
pub fn __dispatch_direct_table<const HAS_COMPACT: bool, const HAS_SIGNER: bool>(
	raw: DirectMigrateInput<'_>,
	desc: &'static DirectRouteDesc,
) -> u64 {
	let (program_id, accounts, data) =
		raw.into_parts::<{ pinocchio::MAX_TX_ACCOUNTS + 1 }, false>();
	dispatch_table_slice_status::<HAS_COMPACT, HAS_SIGNER, false>(
		program_id,
		accounts,
		data,
		desc,
		true,
		DUP_ANY_MASK | DUP_WRITABLE_MASK,
	)
}

/// Legacy record-walking table-dispatch executor behind
/// `dispatch_entrypoint_legacy!`.
///
/// Shares the exact same `.rodata` [`DirectRouteDesc`] table and
/// [`TableRouteHandler`] thunks as [`__dispatch_direct_table`].
#[doc(hidden)]
#[inline(never)]
pub fn __dispatch_legacy_table<
	const MAX_ACCOUNTS: usize,
	const HAS_COMPACT: bool,
	const HAS_SIGNER: bool,
>(
	input: EntrypointInput,
	program_id: &Address,
	data: &[u8],
	desc: &'static DirectRouteDesc,
) -> u64 {
	let mut slots = [const { MaybeUninit::<AccountView>::uninit() }; MAX_ACCOUNTS];
	let (accounts, dup_flags) =
		match input.parse_leading_with_dups::<MAX_ACCOUNTS, true>(&mut slots) {
			Ok(parsed) => parsed,
			Err(err) => return program_error_to_u64_outlined(err),
		};
	dispatch_table_slice_status::<HAS_COMPACT, HAS_SIGNER, true>(
		program_id, accounts, data, desc, true, dup_flags,
	)
}

/// Slice-based table-dispatch executor behind `process_instruction` /
/// `nostd_entrypoint!`.
///
/// Shares the exact same `.rodata` [`DirectRouteDesc`] table and
/// [`TableRouteHandler`] thunks as [`__dispatch_direct_table`], round-tripping
/// the thunk's SVM status code back to [`ProgramResult`].
#[doc(hidden)]
#[inline(never)]
pub fn __dispatch_slice_table<const HAS_COMPACT: bool, const HAS_SIGNER: bool>(
	program_id: &Address,
	accounts: &mut [AccountView],
	data: &[u8],
	desc: &'static DirectRouteDesc,
) -> ProgramResult {
	u64_to_program_result(
		dispatch_table_slice_status::<HAS_COMPACT, HAS_SIGNER, false>(
			program_id,
			accounts,
			data,
			desc,
			false,
			DUP_ANY_MASK | DUP_WRITABLE_MASK,
		),
	)
}

#[cfg(test)]
#[allow(unsafe_code)]
mod tests {
	extern crate std;

	use std::cell::Cell;
	use std::cell::RefCell;
	use std::vec::Vec;

	use super::*;

	const PROGRAM_ID: Address = Address::new_from_array([7; 32]);

	/// One account slot in a serialized loader input.
	#[derive(Clone, Copy, Debug)]
	enum Slot {
		/// A distinct read-only account with this address and data length.
		Account { address: u8, data_len: u8 },
		/// A distinct writable account with this address and data length.
		WritableAccount { address: u8, data_len: u8 },
		/// A duplicate of the account at this index.
		Duplicate(u8),
	}

	/// Serializes the aligned input the SVM loader passes to `entrypoint`.
	///
	/// The buffer is `u64`-backed so every field the deserializer reads is
	/// eight-byte aligned, as it is in the loader's input region.
	fn serialize(slots: &[Slot], instruction_data: &[u8]) -> Vec<u64> {
		let mut bytes = Vec::new();
		bytes.extend_from_slice(&(slots.len() as u64).to_le_bytes());

		for slot in slots {
			match slot {
				Slot::Account { address, data_len }
				| Slot::WritableAccount { address, data_len } => {
					let writable = matches!(slot, Slot::WritableAccount { .. });
					let mut header = [0_u8; size_of::<RuntimeAccount>()];
					header[0] = NON_DUP_MARKER;
					header[2] = u8::from(writable);
					header[8..40].fill(*address);
					header[80..88].copy_from_slice(&u64::from(*data_len).to_le_bytes());
					bytes.extend_from_slice(&header);
					// Data, the growth region, and the trailing rent epoch,
					// padded so the next slot starts eight-byte aligned.
					let tail =
						(usize::from(*data_len) + MAX_PERMITTED_DATA_INCREASE + size_of::<u64>())
							.next_multiple_of(size_of::<u64>());
					bytes.resize(bytes.len() + tail, 0);
				}
				Slot::Duplicate(index) => {
					bytes.extend_from_slice(&[*index, 0, 0, 0, 0, 0, 0, 0]);
				}
			}
		}

		bytes.extend_from_slice(&(instruction_data.len() as u64).to_le_bytes());
		bytes.extend_from_slice(instruction_data);
		bytes.extend_from_slice(PROGRAM_ID.as_ref());
		bytes.resize(bytes.len().next_multiple_of(size_of::<u64>()), 0);

		bytes
			.as_chunks::<{ size_of::<u64>() }>()
			.0
			.iter()
			.map(|word| u64::from_ne_bytes(*word))
			.collect()
	}

	fn run<const MAX_ACCOUNTS: usize>(
		input: &mut [u64],
		process_instruction: fn(&Address, &mut [AccountView], &[u8]) -> ProgramResult,
	) -> u64 {
		// SAFETY: `input` is a complete, aligned loader input built by
		// `serialize` that outlives the call.
		unsafe {
			__process_entrypoint::<MAX_ACCOUNTS>(input.as_mut_ptr().cast(), process_instruction)
		}
	}

	std::thread_local! {
		static RESULT: RefCell<ProgramResult> = const { RefCell::new(Ok(())) };
		static SEEN_ACCOUNTS: Cell<usize> = const { Cell::new(0) };
	}

	/// Records what the program saw and returns the result the test chose.
	fn record(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) -> ProgramResult {
		assert_eq!(program_id, &PROGRAM_ID);
		assert_eq!(data, [1, 2, 3]);
		SEEN_ACCOUNTS.set(accounts.len());

		RESULT.with_borrow(Clone::clone)
	}

	fn run_with_result(result: ProgramResult) -> u64 {
		RESULT.set(result);
		let mut input = serialize(
			&[Slot::Account {
				address: 1,
				data_len: 3,
			}],
			&[1, 2, 3],
		);

		run::<{ pinocchio::MAX_TX_ACCOUNTS }>(&mut input, record)
	}

	#[test]
	fn success_returns_the_success_status() {
		assert_eq!(run_with_result(Ok(())), pinocchio::SUCCESS);
		assert_eq!(SEEN_ACCOUNTS.get(), 1);
	}

	#[test]
	fn errors_return_the_same_status_as_the_program_error_conversion() {
		let errors = [
			ProgramError::Custom(0),
			ProgramError::Custom(1),
			ProgramError::Custom(u32::MAX),
			ProgramError::InvalidArgument,
			ProgramError::InvalidInstructionData,
			ProgramError::InvalidAccountData,
			ProgramError::AccountDataTooSmall,
			ProgramError::InsufficientFunds,
			ProgramError::IncorrectProgramId,
			ProgramError::MissingRequiredSignature,
			ProgramError::AccountAlreadyInitialized,
			ProgramError::UninitializedAccount,
			ProgramError::NotEnoughAccountKeys,
			ProgramError::AccountBorrowFailed,
			ProgramError::MaxSeedLengthExceeded,
			ProgramError::InvalidSeeds,
			ProgramError::BorshIoError,
			ProgramError::AccountNotRentExempt,
			ProgramError::UnsupportedSysvar,
			ProgramError::IllegalOwner,
			ProgramError::MaxAccountsDataAllocationsExceeded,
			ProgramError::InvalidRealloc,
			ProgramError::MaxInstructionTraceLengthExceeded,
			ProgramError::BuiltinProgramsMustConsumeComputeUnits,
			ProgramError::InvalidAccountOwner,
			ProgramError::ArithmeticOverflow,
			ProgramError::Immutable,
			ProgramError::IncorrectAuthority,
		];

		for error in errors {
			assert_eq!(
				run_with_result(Err(error.clone())),
				u64::from(error.clone()),
				"{error:?}"
			);
		}
	}

	/// With an account array smaller than the transaction, the program sees
	/// only the array's accounts, and the instruction data and program ID are
	/// still found past the skipped ones — including a skipped duplicate.
	#[test]
	fn accounts_past_the_array_are_skipped_before_the_instruction_data() {
		RESULT.set(Ok(()));
		let mut input = serialize(
			&[
				Slot::Account {
					address: 1,
					data_len: 0,
				},
				Slot::Duplicate(0),
				Slot::Account {
					address: 2,
					data_len: 5,
				},
				Slot::Duplicate(2),
			],
			&[1, 2, 3],
		);

		assert_eq!(run::<2>(&mut input, record), pinocchio::SUCCESS);
		assert_eq!(SEEN_ACCOUNTS.get(), 2);
		assert_eq!(run::<4>(&mut input, record), pinocchio::SUCCESS);
		assert_eq!(SEEN_ACCOUNTS.get(), 4);
	}

	/// A duplicate slot resolves to the same account view as the slot it names.
	#[test]
	fn duplicate_slots_alias_their_original_account() {
		#[allow(
			clippy::unnecessary_wraps,
			reason = "the entrypoint calls it through the `process_instruction` signature"
		)]
		fn check_aliases(
			_program_id: &Address,
			accounts: &mut [AccountView],
			_data: &[u8],
		) -> ProgramResult {
			assert_eq!(accounts.len(), 3);
			assert_eq!(accounts[0], accounts[2]);
			assert_ne!(accounts[0], accounts[1]);
			assert_eq!(accounts[1].address(), &Address::new_from_array([2; 32]));

			Ok(())
		}

		let mut input = serialize(
			&[
				Slot::Account {
					address: 1,
					data_len: 1,
				},
				Slot::Account {
					address: 2,
					data_len: 9,
				},
				Slot::Duplicate(0),
			],
			&[],
		);

		assert_eq!(run::<3>(&mut input, check_aliases), pinocchio::SUCCESS);
	}

	/// Byte offset of the instruction data in a `serialize`d input: past the
	/// account count, every record, and the data length.
	fn instruction_data_offset(slots: &[Slot]) -> usize {
		let records: usize = slots
			.iter()
			.map(|slot| {
				match slot {
					Slot::Account { data_len, .. } | Slot::WritableAccount { data_len, .. } => {
						size_of::<RuntimeAccount>()
							+ (usize::from(*data_len)
								+ MAX_PERMITTED_DATA_INCREASE
								+ size_of::<u64>())
							.next_multiple_of(size_of::<u64>())
					}
					Slot::Duplicate(_) => size_of::<u64>(),
				}
			})
			.sum();

		size_of::<u64>() + records + size_of::<u64>()
	}

	fn slots<const N: usize>() -> [MaybeUninit<AccountView>; N] {
		[const { MaybeUninit::uninit() }; N]
	}

	fn addresses(accounts: &[AccountView]) -> Vec<u8> {
		accounts
			.iter()
			.map(|account| account.address().as_ref()[0])
			.collect()
	}

	/// Accounts of varied data lengths, so every record boundary is aligned
	/// differently.
	fn varied_accounts() -> [Slot; 3] {
		[
			Slot::Account {
				address: 1,
				data_len: 3,
			},
			Slot::Account {
				address: 2,
				data_len: 0,
			},
			Slot::Account {
				address: 3,
				data_len: 9,
			},
		]
	}

	#[test]
	fn exact_parse_walks_every_record_and_rejects_other_counts() {
		let mut input = serialize(&varied_accounts(), &[]);
		let input = input.as_mut_ptr().cast::<u8>();

		// SAFETY: `input` is a complete loader input built by `serialize`.
		unsafe {
			let mut exact = slots::<3>();
			let accounts = parse_exact_accounts::<3, false>(input, &mut exact);
			assert_eq!(
				accounts.map(|(accounts, dup)| (addresses(accounts), dup)),
				Ok((std::vec![1, 2, 3], 0))
			);

			let mut wider = slots::<4>();
			assert_eq!(
				parse_exact_accounts::<4, false>(input, &mut wider).map(|_| ()),
				Err(ProgramError::NotEnoughAccountKeys)
			);

			let mut narrower = slots::<2>();
			assert_eq!(
				parse_exact_accounts::<2, false>(input, &mut narrower).map(|_| ()),
				Err(PinaProgramError::TooManyAccountKeys.into())
			);
		}
	}

	#[test]
	fn bounded_parse_accepts_fewer_accounts_and_rejects_more() {
		let mut input = serialize(&varied_accounts(), &[]);
		let input = input.as_mut_ptr().cast::<u8>();

		// SAFETY: `input` is a complete loader input built by `serialize`.
		unsafe {
			let mut wider = slots::<5>();
			let accounts = parse_bounded_accounts::<5, false>(input, &mut wider);
			assert_eq!(
				accounts.map(|(accounts, dup)| (addresses(accounts), dup)),
				Ok((std::vec![1, 2, 3], 0))
			);

			let mut narrower = slots::<2>();
			assert_eq!(
				parse_bounded_accounts::<2, false>(input, &mut narrower).map(|_| ()),
				Err(PinaProgramError::TooManyAccountKeys.into())
			);
		}

		let mut empty = serialize(&[], &[]);
		let mut none = slots::<2>();
		// SAFETY: `empty` is a complete loader input built by `serialize`.
		let accounts =
			unsafe { parse_bounded_accounts::<2, false>(empty.as_mut_ptr().cast(), &mut none) };
		assert_eq!(
			accounts.map(|(accounts, dup)| (accounts.len(), dup)),
			Ok((0, 0))
		);
	}

	/// A duplicate marker resolves to the view of the slot it names, in both
	/// walks, distinguishes read-only vs writable duplicates, and rejects a
	/// marker naming the current or a later slot.
	#[test]
	fn walks_resolve_duplicates_and_reject_forward_markers() {
		let mut readonly_dup_input = serialize(
			&[
				Slot::Account {
					address: 1,
					data_len: 2,
				},
				Slot::Duplicate(0),
				Slot::Account {
					address: 2,
					data_len: 0,
				},
			],
			&[],
		);
		let readonly_dup = readonly_dup_input.as_mut_ptr().cast::<u8>();

		let mut writable_dup_input = serialize(
			&[
				Slot::WritableAccount {
					address: 1,
					data_len: 2,
				},
				Slot::Duplicate(0),
				Slot::Account {
					address: 2,
					data_len: 0,
				},
			],
			&[],
		);
		let writable_dup = writable_dup_input.as_mut_ptr().cast::<u8>();

		// SAFETY: both buffers are complete loader inputs built by `serialize`.
		unsafe {
			let mut exact = slots::<3>();
			let aliases = parse_exact_accounts::<3, false>(readonly_dup, &mut exact).map(
				|(accounts, dup)| (accounts[0] == accounts[1], accounts[0] == accounts[2], dup),
			);
			assert_eq!(aliases, Ok((true, false, DUP_ANY_MASK)));

			let mut shared = slots::<3>();
			let shared_route = EntrypointInput {
				input: readonly_dup,
			}
			.parse_route::<3, ROUTE_EXACT, true>(&mut shared);
			assert_eq!(
				shared_route.map(|route| {
					let (accounts, dup) = route.into_parts();
					(addresses(accounts), dup)
				}),
				Ok((std::vec![1, 1, 2], DUP_ANY_MASK))
			);

			let mut bounded = slots::<4>();
			let accounts = parse_bounded_accounts::<4, false>(readonly_dup, &mut bounded)
				.map(|(accounts, dup)| (addresses(accounts), dup));
			assert_eq!(accounts, Ok((std::vec![1, 1, 2], DUP_ANY_MASK)));

			let mut exact_w = slots::<3>();
			let aliases_w = parse_exact_accounts::<3, false>(writable_dup, &mut exact_w).map(
				|(accounts, dup)| (accounts[0].is_writable(), accounts[0] == accounts[1], dup),
			);
			assert_eq!(
				aliases_w,
				Ok((true, true, DUP_ANY_MASK | DUP_WRITABLE_MASK))
			);

			let mut shared_w = slots::<3>();
			let shared_route_w = EntrypointInput {
				input: writable_dup,
			}
			.parse_route::<3, ROUTE_EXACT, true>(&mut shared_w);
			assert_eq!(
				shared_route_w.map(|route| {
					let (accounts, dup) = route.into_parts();
					(addresses(accounts), dup)
				}),
				Ok((std::vec![1, 1, 2], DUP_ANY_MASK | DUP_WRITABLE_MASK))
			);

			// Multiple duplicates accumulate bits monotonically (never toggling
			// or clearing `DUP_WRITABLE_MASK` on subsequent read-only duplicates).
			let mut two_ro = serialize(
				&[
					Slot::Account {
						address: 1,
						data_len: 0,
					},
					Slot::Duplicate(0),
					Slot::Duplicate(0),
				],
				&[],
			);
			let mut s3 = slots::<3>();
			assert_eq!(
				parse_exact_accounts::<3, false>(two_ro.as_mut_ptr().cast(), &mut s3)
					.map(|(_, dup)| dup),
				Ok(DUP_ANY_MASK)
			);

			let mut two_wr = serialize(
				&[
					Slot::WritableAccount {
						address: 1,
						data_len: 0,
					},
					Slot::Duplicate(0),
					Slot::Duplicate(0),
				],
				&[],
			);
			let mut s3 = slots::<3>();
			assert_eq!(
				parse_exact_accounts::<3, false>(two_wr.as_mut_ptr().cast(), &mut s3)
					.map(|(_, dup)| dup),
				Ok(DUP_ANY_MASK | DUP_WRITABLE_MASK)
			);

			let mut wr_then_ro = serialize(
				&[
					Slot::WritableAccount {
						address: 1,
						data_len: 0,
					},
					Slot::Account {
						address: 2,
						data_len: 0,
					},
					Slot::Duplicate(0),
					Slot::Duplicate(1),
				],
				&[],
			);
			let mut s4 = slots::<4>();
			assert_eq!(
				parse_exact_accounts::<4, false>(wr_then_ro.as_mut_ptr().cast(), &mut s4)
					.map(|(_, dup)| dup),
				Ok(DUP_ANY_MASK | DUP_WRITABLE_MASK)
			);
		}

		for forward in [1, 2] {
			let mut input = serialize(
				&[
					Slot::Account {
						address: 1,
						data_len: 0,
					},
					Slot::Duplicate(forward),
					Slot::Account {
						address: 2,
						data_len: 0,
					},
				],
				&[],
			);
			let input = input.as_mut_ptr().cast::<u8>();
			let mut exact = slots::<3>();
			// SAFETY: `input` is a complete loader input built by `serialize`.
			let rejected = unsafe { parse_exact_accounts::<3, false>(input, &mut exact) };
			assert_eq!(
				rejected.map(|_| ()),
				Err(ProgramError::InvalidAccountData),
				"marker {forward}"
			);

			let mut leading = slots::<3>();
			let rejected = EntrypointInput { input }.parse_leading::<3, false>(&mut leading);
			assert_eq!(
				rejected.map(|_| ()),
				Err(ProgramError::InvalidAccountData),
				"marker {forward}"
			);

			// The shared walk reports the same error through its status code.
			let mut shared = slots::<3>();
			let rejected =
				EntrypointInput { input }.parse_route::<3, ROUTE_EXACT, true>(&mut shared);
			assert_eq!(
				rejected.map(|_| ()),
				Err(ProgramError::InvalidAccountData),
				"marker {forward}"
			);
		}
	}

	/// The input token runs the walk each mode names.
	#[test]
	fn route_modes_select_their_walk() {
		let mut input = serialize(&varied_accounts(), &[]);
		let input = input.as_mut_ptr().cast::<u8>();
		// Each walk gets a fresh token over the same unresized input, as each
		// instruction's entrypoint does.
		let token = || EntrypointInput { input };

		let mut exact = slots::<3>();
		let accounts = token().parse_route::<3, ROUTE_EXACT, false>(&mut exact);
		assert_eq!(
			accounts.map(|route| {
				let (accounts, dup) = route.into_parts();
				(accounts.len(), dup)
			}),
			Ok((3, 0))
		);

		let mut exact_mismatch = slots::<4>();
		assert_eq!(
			token()
				.parse_route::<4, ROUTE_EXACT, false>(&mut exact_mismatch)
				.map(|_| ()),
			Err(ProgramError::NotEnoughAccountKeys)
		);

		let mut bounded = slots::<4>();
		let accounts = token().parse_route::<4, ROUTE_BOUNDED, false>(&mut bounded);
		assert_eq!(accounts.map(|route| route.into_accounts().len()), Ok(3));

		// The unbounded walks skip accounts past their array instead of failing.
		let mut unbounded = slots::<2>();
		let accounts = token().parse_route::<2, ROUTE_UNBOUNDED, false>(&mut unbounded);
		assert_eq!(
			accounts.map(|route| addresses(route.into_accounts())),
			Ok(std::vec![1, 2])
		);

		let mut leading = slots::<2>();
		let accounts = token().parse_leading::<2, false>(&mut leading);
		assert_eq!(
			accounts.map(|accounts| addresses(accounts)),
			Ok(std::vec![1, 2])
		);

		// Fewer accounts than the array are all read.
		let mut wider = slots::<5>();
		let accounts = token().parse_leading::<5, false>(&mut wider);
		assert_eq!(
			accounts.map(|accounts| addresses(accounts)),
			Ok(std::vec![1, 2, 3])
		);

		// The shared walk reads the same accounts in every mode.
		let mut exact = slots::<3>();
		let accounts = token().parse_route::<3, ROUTE_EXACT, true>(&mut exact);
		assert_eq!(
			accounts.map(|route| {
				let (accounts, dup) = route.into_parts();
				(addresses(accounts), dup)
			}),
			Ok((std::vec![1, 2, 3], 0))
		);
		let mut bounded = slots::<4>();
		let accounts = token().parse_route::<4, ROUTE_BOUNDED, true>(&mut bounded);
		assert_eq!(
			accounts.map(|route| addresses(route.into_accounts())),
			Ok(std::vec![1, 2, 3])
		);
		let mut leading = slots::<2>();
		let accounts = token().parse_leading::<2, true>(&mut leading);
		assert_eq!(
			accounts.map(|accounts| addresses(accounts)),
			Ok(std::vec![1, 2])
		);
	}

	std::thread_local! {
		static DISPATCHED: RefCell<Option<(Address, Vec<u8>, usize)>> = const { RefCell::new(None) };
	}

	/// Records what the dispatch-first entrypoint handed the router.
	fn record_dispatch(input: EntrypointInput, program_id: &Address, data: &[u8]) -> ProgramResult {
		let mut all = slots::<4>();
		let accounts = input.parse_leading::<4, false>(&mut all)?;
		DISPATCHED.set(Some((*program_id, data.to_vec(), accounts.len())));

		RESULT.with_borrow(Clone::clone)
	}

	/// The entrypoint reads the data and program ID through the instruction
	/// data pointer, and converts the router's result to its status.
	#[test]
	fn dispatch_entrypoint_reads_the_instruction_data_pointer() {
		let [first, second, third] = varied_accounts();
		let accounts = [first, second, third, Slot::Duplicate(0)];
		let data = [4, 5, 6, 7, 8];
		let mut input = serialize(&accounts, &data);
		let offset = instruction_data_offset(&accounts);
		let input = input.as_mut_ptr().cast::<u8>();

		for (result, status) in [
			(Ok(()), pinocchio::SUCCESS),
			(
				Err(ProgramError::InvalidAccountData),
				u64::from(ProgramError::InvalidAccountData),
			),
		] {
			RESULT.set(result);
			// SAFETY: `offset` is where `serialize` wrote the instruction data.
			let returned =
				unsafe { __dispatch_entrypoint(input, input.add(offset), record_dispatch) };
			assert_eq!(returned, status);
			assert_eq!(
				DISPATCHED.take(),
				Some((PROGRAM_ID, data.to_vec(), accounts.len()))
			);
		}
	}

	/// With `account-resize`, the walk records each account's original data
	/// length in its header padding, as pinocchio's deserializer does.
	#[cfg(feature = "account-resize")]
	#[test]
	fn walks_record_the_original_data_length() {
		let mut input = serialize(&varied_accounts(), &[]);
		let mut exact = slots::<3>();
		// SAFETY: `input` is a complete loader input built by `serialize`.
		let lengths =
			unsafe { parse_exact_accounts::<3, false>(input.as_mut_ptr().cast(), &mut exact) }.map(
				|(accounts, _)| {
					accounts
						.iter()
						// SAFETY: every view points at a record header inside `input`.
						.map(|account| {
							u32::from_le_bytes(unsafe { (*account.account_ptr()).padding })
						})
						.collect::<Vec<_>>()
				},
			);

		assert_eq!(lengths, Ok(std::vec![3, 0, 9]));
	}

	/// A layout of up to eight slots the runtime can write: each is a distinct
	/// account with a varied data length, or a duplicate of an earlier slot.
	fn layouts() -> impl proptest::strategy::Strategy<Value = Vec<Slot>> {
		use proptest::strategy::Strategy;

		proptest::collection::vec(
			(
				proptest::bool::ANY,
				proptest::bool::ANY,
				0_u8..24,
				proptest::num::u8::ANY,
			),
			0..=8,
		)
		.prop_map(|layout| {
			(0_u8..)
				.zip(layout)
				.map(|(position, (duplicate, writable, data_len, pick))| {
					if duplicate && position > 0 {
						Slot::Duplicate(pick % position)
					} else if writable {
						Slot::WritableAccount {
							address: position,
							data_len,
						}
					} else {
						Slot::Account {
							address: position,
							data_len,
						}
					}
				})
				.collect()
		})
	}

	fn expected_dup_flags(layout: &[Slot]) -> u8 {
		let mut flags = 0_u8;
		for slot in layout {
			if let Slot::Duplicate(mut original) = *slot {
				flags |= DUP_ANY_MASK;
				while let Slot::Duplicate(prev) = layout[usize::from(original)] {
					original = prev;
				}
				if matches!(layout[usize::from(original)], Slot::WritableAccount { .. }) {
					flags |= DUP_WRITABLE_MASK;
				}
			}
		}
		flags
	}

	/// Each view's byte offset into the input it was walked from.
	fn offsets(accounts: &[AccountView], input: *const u64) -> Vec<usize> {
		accounts
			.iter()
			.map(|account| account.account_ptr() as usize - input as usize)
			.collect()
	}

	/// Runs pinocchio's deserializer with `MAX_ACCOUNTS` slots over `layout`,
	/// and returns the view offsets and the input it leaves.
	fn deserialized<const MAX_ACCOUNTS: usize>(layout: &[Slot]) -> (Vec<usize>, Vec<u64>) {
		let mut input = serialize(layout, &[1, 2, 3]);
		let mut views = slots::<MAX_ACCOUNTS>();
		// SAFETY: `input` is a complete loader input built by `serialize`.
		let (_program_id, count, _data) = unsafe {
			pinocchio::entrypoint::deserialize::<MAX_ACCOUNTS>(
				input.as_mut_ptr().cast(),
				&mut views,
			)
		};
		// SAFETY: `deserialize` initialized the first `count` slots.
		let accounts =
			unsafe { core::slice::from_raw_parts(views.as_ptr().cast::<AccountView>(), count) };

		(offsets(accounts, input.as_ptr()), input)
	}

	/// Runs the prefix walk with `MAX_ACCOUNTS` slots over `layout`, and
	/// returns the view offsets and the input it leaves.
	fn walked<const MAX_ACCOUNTS: usize>(
		layout: &[Slot],
		shared: bool,
	) -> (Result<Vec<usize>, ProgramError>, Vec<u64>) {
		let mut input = serialize(layout, &[1, 2, 3]);
		let base = input.as_mut_ptr();
		let token = EntrypointInput { input: base.cast() };
		let mut views = slots::<MAX_ACCOUNTS>();
		let accounts = if shared {
			token.parse_leading::<MAX_ACCOUNTS, true>(&mut views)
		} else {
			token.parse_leading::<MAX_ACCOUNTS, false>(&mut views)
		};
		let offsets = accounts.map(|accounts| offsets(accounts, base));

		(offsets, input)
	}

	proptest::proptest! {
		// No failure persistence: it reads the working directory, which Miri's
		// isolation forbids.
		#![proptest_config(proptest::prelude::ProptestConfig {
			cases: if cfg!(miri) { 4 } else { 256 },
			failure_persistence: None,
			..proptest::prelude::ProptestConfig::default()
		})]

		/// For any input the runtime can write, the prefix walk and
		/// `deserialize_input` find the views pinocchio's deserializer finds
		/// with the same array, and leave the input byte for byte as it does,
		/// including the original data lengths `account-resize` records.
		#[test]
		fn prefix_walk_matches_pinocchio_deserialize(layout in layouts(), shared in proptest::bool::ANY) {
			let (expected, expected_input) = deserialized::<8>(&layout);
			let (actual, actual_input) = walked::<8>(&layout, shared);
			proptest::prop_assert_eq!(actual, Ok(expected.clone()));
			proptest::prop_assert_eq!(actual_input, expected_input.clone());

			// `deserialize_input` must match `pinocchio::entrypoint::deserialize`
			// on account view offsets, count, program ID, instruction data, and
			// modified input bytes (`account-resize` padding).
			let mut custom_input = serialize(&layout, &[1, 2, 3]);
			let mut custom_views = slots::<8>();
			// SAFETY: `custom_input` is a complete loader input built by `serialize`.
			let (pid, count, data) = unsafe {
				deserialize_input::<8>(custom_input.as_mut_ptr().cast(), &mut custom_views)
			};
			// SAFETY: `deserialize_input` initialized the first `count` slots.
			let custom_accounts = unsafe {
				core::slice::from_raw_parts(custom_views.as_ptr().cast::<AccountView>(), count)
			};
			proptest::prop_assert_eq!(pid, &PROGRAM_ID);
			proptest::prop_assert_eq!(data, &[1, 2, 3]);
			proptest::prop_assert_eq!(offsets(custom_accounts, custom_input.as_ptr()), expected);
			proptest::prop_assert_eq!(custom_input, expected_input);

			// A smaller array reads the leading accounts and ignores the rest.
			let (expected, expected_input) = deserialized::<3>(&layout);
			let (actual, actual_input) = walked::<3>(&layout, shared);
			proptest::prop_assert_eq!(actual, Ok(expected.clone()));
			proptest::prop_assert_eq!(actual_input, expected_input.clone());

			let mut capped_input = serialize(&layout, &[1, 2, 3]);
			let mut capped_views = slots::<3>();
			// SAFETY: `capped_input` is a complete loader input built by `serialize`.
			let (pid, count, data) = unsafe {
				deserialize_input::<3>(capped_input.as_mut_ptr().cast(), &mut capped_views)
			};
			// SAFETY: `deserialize_input` initialized the first `count` slots.
			let capped_accounts = unsafe {
				core::slice::from_raw_parts(capped_views.as_ptr().cast::<AccountView>(), count)
			};
			proptest::prop_assert_eq!(pid, &PROGRAM_ID);
			proptest::prop_assert_eq!(data, &[1, 2, 3]);
			proptest::prop_assert_eq!(
				offsets(capped_accounts, capped_input.as_ptr()),
				expected.clone()
			);
			proptest::prop_assert_eq!(capped_input, expected_input);

			// The bounded walk reads the same accounts when they fit its array,
			// and rejects the input when they do not.
			let mut input = serialize(&layout, &[1, 2, 3]);
			let base = input.as_mut_ptr();
			let mut views = slots::<3>();
			// SAFETY: `input` is a complete loader input built by `serialize`.
			let bounded = unsafe { parse_bounded_accounts::<3, false>(base.cast(), &mut views) }
				.map(|(accounts, dup)| (offsets(accounts, base), dup));
			if layout.len() <= 3 {
				let expected_dup = expected_dup_flags(&layout);
				proptest::prop_assert_eq!(bounded, Ok((expected, expected_dup)));
			} else {
				proptest::prop_assert_eq!(bounded, Err(PinaProgramError::TooManyAccountKeys.into()));
			}
		}
	}

	#[test]
	fn deserialize_input_covers_all_counts_duplicates_and_skip_paths() {
		let ix_data = [1, 2, 3];

		macro_rules! check_case {
			($max:expr, $layout:expr) => {{
				let layout = $layout;
				let (expected_offsets, expected_buf) = deserialized::<$max>(&layout);
				let mut input = serialize(&layout, &ix_data);
				let mut views = slots::<$max>();
				// SAFETY: `input` is a complete loader input built by `serialize`.
				let (pid, count, data) =
					unsafe { deserialize_input::<$max>(input.as_mut_ptr().cast(), &mut views) };
				// SAFETY: `deserialize_input` initialized the first `count` slots.
				let accounts = unsafe {
					core::slice::from_raw_parts(views.as_ptr().cast::<AccountView>(), count)
				};
				assert_eq!(pid, &PROGRAM_ID);
				assert_eq!(data, &ix_data);
				assert_eq!(offsets(accounts, input.as_ptr()), expected_offsets);
				assert_eq!(input, expected_buf);
			}};
		}

		let w = |address: u8, data_len: u8| Slot::WritableAccount { address, data_len };

		// 0 accounts (fast return).
		check_case!(2, []);
		// 1 account (`total == 1` fast path).
		check_case!(1, [w(1, 3)]);
		// `total == 2, MAX == 1` (`capped == 1`, skips duplicate tail).
		check_case!(1, [w(1, 3), Slot::Duplicate(0)]);
		// 2 accounts (`capped == 2`, duplicate at slot 1).
		check_case!(2, [w(1, 5), Slot::Duplicate(0)]);
		// 3 accounts (`capped == 3`, non-dup + dup).
		check_case!(3, [w(1, 0), w(2, 7), Slot::Duplicate(0)]);
		// `total > MAX_ACCOUNTS`: skips both a non-dup and a duplicate tail account.
		check_case!(
			2,
			[w(1, 1), Slot::Duplicate(0), w(3, 9), Slot::Duplicate(0)]
		);
		// `capped == 8` with `MAX_TX_ACCOUNTS`: exercises the 4-wide unrolled loop
		// (`remaining = 7 -> 3`), the `& 2` tail, and the `& 1` tail while keeping
		// total serialized buffer size tiny under Miri.
		check_case!(
			{ pinocchio::MAX_TX_ACCOUNTS },
			[
				w(1, 0),
				Slot::Duplicate(0),
				w(3, 11),
				Slot::Duplicate(0),
				Slot::Duplicate(2),
				Slot::Duplicate(0),
				Slot::Duplicate(2),
				Slot::Duplicate(0),
			]
		);
	}

	#[test]
	fn parse_exact_route_with_mut_handles_over_inline_limit() {
		const OVER_LIMIT: usize = INLINE_PRECHECK_FAST_LIMIT + 1;
		let all_writable_layout = core::array::from_fn::<Slot, OVER_LIMIT, _>(|index| {
			Slot::WritableAccount {
				address: (index + 1) as u8,
				data_len: 0,
			}
		});

		// Happy path for `N > INLINE_PRECHECK_FAST_LIMIT` goes straight through
		// `parse_exact_accounts_shared`.
		let mut ok_input = serialize(&all_writable_layout, &[1]);
		let mut views = slots::<OVER_LIMIT>();
		let route = EntrypointInput {
			input: ok_input.as_mut_ptr().cast(),
		}
		.parse_exact_route_with_mut::<OVER_LIMIT, true, 0b10010>(&mut views)
		.unwrap();
		assert_eq!(route.into_accounts().len(), OVER_LIMIT);

		// Read-only duplicate on non-mutable slots succeeds via
		// `validate_mut_aliasing_64` returning 0.
		let mut ro_dup_layout = all_writable_layout;
		ro_dup_layout[0] = Slot::Account {
			address: 1,
			data_len: 0,
		};
		ro_dup_layout[2] = Slot::Duplicate(0);
		let mut ro_dup_input = serialize(&ro_dup_layout, &[1]);
		let mut views = slots::<OVER_LIMIT>();
		let route = EntrypointInput {
			input: ro_dup_input.as_mut_ptr().cast(),
		}
		.parse_exact_route_with_mut::<OVER_LIMIT, true, 0b10010>(&mut views)
		.unwrap();
		assert_eq!(route.into_accounts().len(), OVER_LIMIT);

		// Forward duplicate marker (`original >= index`) fails with `InvalidAccountData`.
		let mut fwd_dup_layout = all_writable_layout;
		fwd_dup_layout[1] = Slot::Duplicate(2);
		let mut fwd_dup_input = serialize(&fwd_dup_layout, &[1]);
		let mut views = slots::<OVER_LIMIT>();
		let err = EntrypointInput {
			input: fwd_dup_input.as_mut_ptr().cast(),
		}
		.parse_exact_route_with_mut::<OVER_LIMIT, true, 0b11>(&mut views)
		.err();
		assert_eq!(err, Some(u64::from(ProgramError::InvalidAccountData)));

		// Fewer than `OVER_LIMIT` accounts fails with `NotEnoughAccountKeys`.
		let mut short_input = serialize(&all_writable_layout[..OVER_LIMIT - 1], &[1]);
		let mut views = slots::<OVER_LIMIT>();
		let err = EntrypointInput {
			input: short_input.as_mut_ptr().cast(),
		}
		.parse_exact_route_with_mut::<OVER_LIMIT, true, 0b11>(&mut views)
		.err();
		assert_eq!(err, Some(u64::from(ProgramError::NotEnoughAccountKeys)));

		// More than `OVER_LIMIT` accounts fails with `TooManyAccountKeys`.
		let mut long_layout = all_writable_layout.to_vec();
		long_layout.push(Slot::Account {
			address: 99,
			data_len: 0,
		});
		let mut long_input = serialize(&long_layout, &[1]);
		let mut views = slots::<OVER_LIMIT>();
		let err = EntrypointInput {
			input: long_input.as_mut_ptr().cast(),
		}
		.parse_exact_route_with_mut::<OVER_LIMIT, true, 0b11>(&mut views)
		.err();
		assert_eq!(
			err,
			Some(u64::from(ProgramError::from(
				PinaProgramError::TooManyAccountKeys
			)))
		);

		// Duplicate mutable slots fail with `DuplicateMutableAccount`.
		let mut dup_layout = all_writable_layout;
		dup_layout[1] = Slot::Duplicate(0);
		let mut dup_input = serialize(&dup_layout, &[1]);
		let mut views = slots::<OVER_LIMIT>();
		let err = EntrypointInput {
			input: dup_input.as_mut_ptr().cast(),
		}
		.parse_exact_route_with_mut::<OVER_LIMIT, true, 0b11>(&mut views)
		.err();
		assert_eq!(
			err,
			Some(u64::from(ProgramError::from(
				PinaProgramError::DuplicateMutableAccount
			)))
		);

		// Non-writable mutable slot at bit 0 and at bit 4 both fail with `InvalidAccountData`.
		let mut ro_layout = all_writable_layout;
		ro_layout[0] = Slot::Account {
			address: 1,
			data_len: 0,
		};
		let mut ro_input = serialize(&ro_layout, &[1]);
		let mut views = slots::<OVER_LIMIT>();
		let err = EntrypointInput {
			input: ro_input.as_mut_ptr().cast(),
		}
		.parse_exact_route_with_mut::<OVER_LIMIT, true, 0b11>(&mut views)
		.err();
		assert_eq!(err, Some(u64::from(ProgramError::InvalidAccountData)));

		let mut ro_high_layout = all_writable_layout;
		ro_high_layout[4] = Slot::Account {
			address: 5,
			data_len: 0,
		};
		let mut ro_high_input = serialize(&ro_high_layout, &[1]);
		let mut views = slots::<OVER_LIMIT>();
		let err = EntrypointInput {
			input: ro_high_input.as_mut_ptr().cast(),
		}
		.parse_exact_route_with_mut::<OVER_LIMIT, true, 0b10000>(&mut views)
		.err();
		assert_eq!(err, Some(u64::from(ProgramError::InvalidAccountData)));

		// Inline fast path (`N <= INLINE_PRECHECK_FAST_LIMIT`) covers happy path
		// and fallback on count mismatch, duplicate, and read-only mutable slot.
		let inline_layout = [
			Slot::WritableAccount {
				address: 1,
				data_len: 3,
			},
			Slot::Account {
				address: 2,
				data_len: 5,
			},
			Slot::WritableAccount {
				address: 3,
				data_len: 0,
			},
		];
		let mut inline_ok = serialize(&inline_layout, &[1]);
		let mut views = slots::<3>();
		let route = EntrypointInput {
			input: inline_ok.as_mut_ptr().cast(),
		}
		.parse_exact_route_with_mut::<3, true, 0b101>(&mut views)
		.unwrap();
		assert_eq!(route.into_accounts().len(), 3);

		let mut inline_short = serialize(&inline_layout[..2], &[1]);
		let mut views = slots::<3>();
		assert_eq!(
			EntrypointInput {
				input: inline_short.as_mut_ptr().cast(),
			}
			.parse_exact_route_with_mut::<3, true, 0b101>(&mut views)
			.err(),
			Some(u64::from(ProgramError::NotEnoughAccountKeys))
		);

		let mut inline_ro = inline_layout;
		inline_ro[2] = Slot::Account {
			address: 3,
			data_len: 0,
		};
		let mut inline_ro_input = serialize(&inline_ro, &[1]);
		let mut views = slots::<3>();
		assert_eq!(
			EntrypointInput {
				input: inline_ro_input.as_mut_ptr().cast(),
			}
			.parse_exact_route_with_mut::<3, true, 0b101>(&mut views)
			.err(),
			Some(u64::from(ProgramError::InvalidAccountData))
		);

		let mut inline_dup = inline_layout;
		inline_dup[2] = Slot::Duplicate(0);
		let mut inline_dup_input = serialize(&inline_dup, &[1]);
		let mut views = slots::<3>();
		assert_eq!(
			EntrypointInput {
				input: inline_dup_input.as_mut_ptr().cast(),
			}
			.parse_exact_route_with_mut::<3, true, 0b101>(&mut views)
			.err(),
			Some(u64::from(ProgramError::from(
				PinaProgramError::DuplicateMutableAccount
			)))
		);

		// Boundary `SLOTS = 0` with `MUT_MASK = 0` and `SLOTS = 64` with bit 63
		// set both pass the compile-time bounds assertion without shift overflow.
		let mut empty_input = serialize(&[], &[1]);
		let mut zero_views = slots::<0>();
		let zero_route = EntrypointInput {
			input: empty_input.as_mut_ptr().cast(),
		}
		.parse_exact_route_with_mut::<0, true, 0>(&mut zero_views)
		.unwrap();
		assert!(zero_route.into_accounts().is_empty());

		let mut views64 = slots::<64>();
		assert_eq!(
			EntrypointInput {
				input: empty_input.as_mut_ptr().cast(),
			}
			.parse_exact_route_with_mut::<64, true, { 1_u64 << 63 }>(&mut views64)
			.err(),
			Some(u64::from(ProgramError::NotEnoughAccountKeys))
		);
	}

	#[test]
	fn dispatch_return_and_status_helpers_cover_inline_and_shared_paths() {
		assert_eq!(DispatchReturn::into_status(Ok(())), pinocchio::SUCCESS);
		assert_eq!(
			DispatchReturn::into_status(Err(ProgramError::InvalidInstructionData)),
			u64::from(ProgramError::InvalidInstructionData)
		);
		assert_eq!(DispatchReturn::into_status(0x1234_u64), 0x1234_u64);

		assert_eq!(__result_to_u64::<false>(Ok(())), pinocchio::SUCCESS);
		assert_eq!(__result_to_u64::<true>(Ok(())), pinocchio::SUCCESS);

		// Verify every single `ProgramError` variant (all 25 built-ins plus
		// `Custom(0)`, `Custom(1)`, `Custom(42)`, and `Custom(u32::MAX)`)
		// matches `u64::from(error)` through both inline and outlined paths.
		let all_errors = [
			ProgramError::Custom(0),
			ProgramError::Custom(1),
			ProgramError::Custom(42),
			ProgramError::Custom(u32::MAX),
			ProgramError::InvalidArgument,
			ProgramError::InvalidInstructionData,
			ProgramError::InvalidAccountData,
			ProgramError::AccountDataTooSmall,
			ProgramError::InsufficientFunds,
			ProgramError::IncorrectProgramId,
			ProgramError::MissingRequiredSignature,
			ProgramError::AccountAlreadyInitialized,
			ProgramError::UninitializedAccount,
			ProgramError::NotEnoughAccountKeys,
			ProgramError::AccountBorrowFailed,
			ProgramError::MaxSeedLengthExceeded,
			ProgramError::InvalidSeeds,
			ProgramError::BorshIoError,
			ProgramError::AccountNotRentExempt,
			ProgramError::UnsupportedSysvar,
			ProgramError::IllegalOwner,
			ProgramError::MaxAccountsDataAllocationsExceeded,
			ProgramError::InvalidRealloc,
			ProgramError::MaxInstructionTraceLengthExceeded,
			ProgramError::BuiltinProgramsMustConsumeComputeUnits,
			ProgramError::InvalidAccountOwner,
			ProgramError::ArithmeticOverflow,
			ProgramError::Immutable,
			ProgramError::IncorrectAuthority,
		];
		for error in all_errors {
			let expected = u64::from(error.clone());
			assert_eq!(
				__result_to_u64::<false>(Err(error.clone())),
				expected,
				"{error:?}"
			);
			assert_eq!(
				__result_to_u64::<true>(Err(error.clone())),
				expected,
				"{error:?}"
			);
			assert_eq!(__error_to_u64(error.clone()), expected, "{error:?}");
		}
	}

	#[test]
	fn walk_accounts_handles_duplicates_at_indices_one_two_and_three() {
		// Duplicate at index 2 referencing slot 0 and slot 1, plus index 3 referencing slot 2.
		for (layout, expected_addrs) in [
			(
				[
					Slot::Account {
						address: 10,
						data_len: 0,
					},
					Slot::Duplicate(0),
					Slot::Duplicate(0),
					Slot::Duplicate(1),
				],
				[10_u8, 10, 10, 10],
			),
			(
				[
					Slot::Account {
						address: 10,
						data_len: 0,
					},
					Slot::Account {
						address: 20,
						data_len: 0,
					},
					Slot::Duplicate(1),
					Slot::Duplicate(2),
				],
				[10_u8, 20, 20, 20],
			),
		] {
			let mut input = serialize(&layout, &[1]);
			let mut views = slots::<4>();
			let route = EntrypointInput {
				input: input.as_mut_ptr().cast(),
			}
			.parse_route::<4, ROUTE_EXACT, false>(&mut views)
			.unwrap();
			let addrs: Vec<u8> = route
				.into_accounts()
				.iter()
				.map(|account| account.address().as_ref()[0])
				.collect();
			assert_eq!(addrs, expected_addrs);
		}
	}

	/// Serializes a complete SIMD-0449 loader input (including the trailing
	/// pointer table populated with valid `*mut RuntimeAccount` provenance)
	/// and returns `(words, ix_data_offset, ptr_table_offset, record_offsets)`.
	fn serialize_direct(
		slots: &[Slot],
		instruction_data: &[u8],
	) -> (Vec<u64>, usize, usize, Vec<usize>) {
		let mut total_bytes = size_of::<u64>();
		for slot in slots {
			match slot {
				Slot::Account { data_len, .. } | Slot::WritableAccount { data_len, .. } => {
					let tail =
						(usize::from(*data_len) + MAX_PERMITTED_DATA_INCREASE + size_of::<u64>())
							.next_multiple_of(size_of::<u64>());
					total_bytes += size_of::<RuntimeAccount>() + tail;
				}
				Slot::Duplicate(_) => total_bytes += size_of::<u64>(),
			}
		}
		let ix_offset = total_bytes + size_of::<u64>();
		let ptr_table_offset = (ix_offset + instruction_data.len() + size_of::<Address>())
			.next_multiple_of(size_of::<u64>());
		let final_bytes = ptr_table_offset + slots.len() * size_of::<*mut RuntimeAccount>();

		let mut words = std::vec![0_u64; final_bytes.div_ceil(size_of::<u64>())];
		let base = words.as_mut_ptr().cast::<u8>();
		let mut record_offsets = Vec::with_capacity(slots.len());

		// SAFETY: `words` is 8-byte aligned with `final_bytes` zeroed bytes;
		// every write below stays strictly within `0..final_bytes`.
		unsafe {
			let write_slice = |cursor: &mut usize, src: &[u8]| {
				core::ptr::copy_nonoverlapping(src.as_ptr(), base.add(*cursor), src.len());
				*cursor += src.len();
			};
			let mut cursor = 0_usize;
			write_slice(&mut cursor, &(slots.len() as u64).to_le_bytes());

			for slot in slots {
				match slot {
					Slot::Account { address, data_len }
					| Slot::WritableAccount { address, data_len } => {
						record_offsets.push(cursor);
						let writable = matches!(slot, Slot::WritableAccount { .. });
						let mut header = [0_u8; size_of::<RuntimeAccount>()];
						header[0] = NON_DUP_MARKER;
						header[2] = u8::from(writable);
						header[8..40].fill(*address);
						header[80..88].copy_from_slice(&u64::from(*data_len).to_le_bytes());
						write_slice(&mut cursor, &header);
						let tail = (usize::from(*data_len)
							+ MAX_PERMITTED_DATA_INCREASE
							+ size_of::<u64>())
						.next_multiple_of(size_of::<u64>());
						cursor += tail;
					}
					Slot::Duplicate(index) => {
						let target = record_offsets[usize::from(*index)];
						record_offsets.push(target);
						write_slice(&mut cursor, &[*index, 0, 0, 0, 0, 0, 0, 0]);
					}
				}
			}

			write_slice(&mut cursor, &(instruction_data.len() as u64).to_le_bytes());
			write_slice(&mut cursor, instruction_data);
			write_slice(&mut cursor, PROGRAM_ID.as_ref());

			let ptr_table = base.add(ptr_table_offset).cast::<*mut RuntimeAccount>();
			for (i, &offset) in record_offsets.iter().enumerate() {
				ptr_table
					.add(i)
					.write(base.add(offset).cast::<RuntimeAccount>());
			}
		}

		(words, ix_offset, ptr_table_offset, record_offsets)
	}

	/// Build a fresh `DirectEntrypointInput` over a serialized direct buffer,
	/// optionally swapping two pointer slots to simulate non-ascending pointers.
	fn direct_input_from<'a>(
		words: &'a mut [u64],
		ix_offset: usize,
		ptr_table_offset: usize,
		swap_ptrs: Option<(usize, usize)>,
	) -> DirectEntrypointInput<'a> {
		let base = words.as_mut_ptr().cast::<u8>();
		// SAFETY: `words` is a complete SIMD-0449 input buffer produced by `serialize_direct`.
		unsafe {
			if let Some((i, j)) = swap_ptrs {
				let accounts_ptr = base.add(ptr_table_offset).cast::<AccountView>();
				let a = accounts_ptr.add(i).read();
				let b = accounts_ptr.add(j).read();
				accounts_ptr.add(i).write(b);
				accounts_ptr.add(j).write(a);
			}
			let instruction_data = base.add(ix_offset);
			let ix_len = *instruction_data.sub(size_of::<u64>()).cast::<u64>() as usize;
			let program_id_ptr = instruction_data.add(ix_len);
			DirectEntrypointInput {
				input: base,
				program_id_ptr,
				instruction_data,
				_marker: PhantomData,
			}
		}
	}

	#[test]
	fn direct_migrate_input_recovers_parts_from_both_direct_and_resolved_inputs() {
		let [first, second, third] = varied_accounts();
		let layout = [first, second, third];
		let ix_data = [0xff, 2];

		// DirectEntrypointInput -> DirectMigrateInput
		let (mut words, ix_offset, ptr_table_offset, _) = serialize_direct(&layout, &ix_data);
		let migrate_input =
			direct_input_from(&mut words, ix_offset, ptr_table_offset, None).into_migrate_input();
		assert_eq!(migrate_input.data(), &ix_data);
		let (program_id, accounts, data) = migrate_input.into_parts::<2, false>();
		assert_eq!(*program_id, PROGRAM_ID);
		assert_eq!(data, &ix_data);
		assert_eq!(accounts.len(), 2);

		// ResolvedDirectInput -> DirectMigrateInput
		let (mut words, ix_offset, ptr_table_offset, _) = serialize_direct(&layout, &ix_data);
		let migrate_input = direct_input_from(&mut words, ix_offset, ptr_table_offset, None)
			.resolve()
			.into_migrate_input();
		assert_eq!(migrate_input.data(), &ix_data);
		let (program_id, accounts, data) = migrate_input.into_parts::<4, true>();
		assert_eq!(*program_id, PROGRAM_ID);
		assert_eq!(data, &ix_data);
		assert_eq!(accounts.len(), 3);
	}

	fn record_direct_dispatch(
		input: DirectEntrypointInput<'_>,
		program_id: &Address,
		data: &[u8],
	) -> ProgramResult {
		let accounts = input.parse_leading::<4, false>();
		DISPATCHED.set(Some((*program_id, data.to_vec(), accounts.len())));
		RESULT.with_borrow(Clone::clone)
	}

	#[test]
	fn direct_entrypoints_process_and_dispatch_over_simd_0449_input() {
		let [first, second, third] = varied_accounts();
		let layout = [first, second, third, Slot::Duplicate(0)];
		let ix_data = [1, 2, 3];

		for (result, expected_status) in [
			(Ok(()), pinocchio::SUCCESS),
			(
				Err(ProgramError::InvalidAccountData),
				u64::from(ProgramError::InvalidAccountData),
			),
		] {
			RESULT.set(result.clone());
			let (mut words, ix_offset, ..) = serialize_direct(&layout, &ix_data);
			let base = words.as_mut_ptr().cast::<u8>();
			// SAFETY: `words` is a complete SIMD-0449 input buffer.
			let status = unsafe { __process_entrypoint_direct(base, base.add(ix_offset), record) };
			assert_eq!(status, expected_status);
			assert_eq!(SEEN_ACCOUNTS.get(), 4);

			RESULT.set(result);
			let (mut words, ix_offset, ..) = serialize_direct(&layout, &ix_data);
			let base = words.as_mut_ptr().cast::<u8>();
			// SAFETY: `words` is a complete SIMD-0449 input buffer.
			let status = unsafe {
				__dispatch_entrypoint_direct(base, base.add(ix_offset), record_direct_dispatch)
			};
			assert_eq!(status, expected_status);
			assert_eq!(DISPATCHED.take(), Some((PROGRAM_ID, ix_data.to_vec(), 4)));
		}

		// Exercise 0, 1, 2, and 3+ accounts in `__process_entrypoint_direct`
		// (covering every peeled branch of `init_original_data_lengths_dynamic`).
		RESULT.set(Ok(()));
		for count in 0..=4 {
			let small_layout: Vec<Slot> = (0..count)
				.map(|i| {
					Slot::WritableAccount {
						address: (i + 1) as u8,
						data_len: (i * 2 + 1) as u8,
					}
				})
				.collect();
			let (mut words, ix_offset, ptr_off, _) = serialize_direct(&small_layout, &ix_data);
			let base = words.as_mut_ptr().cast::<u8>();
			// SAFETY: `words` is a complete SIMD-0449 input buffer.
			let status = unsafe { __process_entrypoint_direct(base, base.add(ix_offset), record) };
			assert_eq!(status, pinocchio::SUCCESS);
			assert_eq!(SEEN_ACCOUNTS.get(), count);
			#[cfg(feature = "account-resize")]
			{
				// SAFETY: `ptr_off` holds `count` aligned account pointers inside `words`.
				let views = unsafe {
					core::slice::from_raw_parts(base.add(ptr_off).cast::<AccountView>(), count)
				};
				let actual: Vec<u32> = views
					.iter()
					.map(|account| u32::from_le_bytes(unsafe { (*account.account_ptr()).padding }))
					.collect();
				let expected: Vec<u32> = (0..count).map(|i| (i * 2 + 1) as u32).collect();
				assert_eq!(actual, expected, "count={count}");
			}
			#[cfg(not(feature = "account-resize"))]
			let _ = ptr_off;
		}
	}

	#[test]
	fn direct_parse_route_and_parse_leading_cover_modes_shared_and_dup_checks() {
		let layout = varied_accounts();
		let (mut words, ix_off, ptr_off, _) = serialize_direct(&layout, &[1, 2]);

		// SLOTS = 0 fast path on `DirectEntrypointInput::parse_route`.
		let (mut w0, ix0, ptr0, _) = serialize_direct(&[], &[]);
		assert_eq!(
			direct_input_from(&mut w0, ix0, ptr0, None)
				.parse_route::<0, ROUTE_EXACT, false, false>()
				.unwrap()
				.into_accounts()
				.len(),
			0
		);
		assert_eq!(
			direct_input_from(&mut words, ix_off, ptr_off, None)
				.parse_route::<0, ROUTE_EXACT, false, false>()
				.map(|_| ()),
			Err(PinaProgramError::TooManyAccountKeys.into())
		);
		assert_eq!(
			direct_input_from(&mut words, ix_off, ptr_off, None)
				.parse_route::<0, ROUTE_UNBOUNDED, false, false>()
				.unwrap()
				.into_accounts()
				.len(),
			0
		);

		// ROUTE_EXACT: exact match, too few, too many.
		let route = direct_input_from(&mut words, ix_off, ptr_off, None)
			.parse_route::<3, ROUTE_EXACT, false, false>()
			.unwrap();
		let (accts, dup) = route.into_parts();
		assert_eq!(addresses(accts), std::vec![1, 2, 3]);
		assert_eq!(dup, 0);

		assert_eq!(
			direct_input_from(&mut words, ix_off, ptr_off, None)
				.parse_route::<4, ROUTE_EXACT, false, false>()
				.map(|_| ()),
			Err(ProgramError::NotEnoughAccountKeys)
		);
		assert_eq!(
			direct_input_from(&mut words, ix_off, ptr_off, None)
				.parse_route::<2, ROUTE_EXACT, false, false>()
				.map(|_| ()),
			Err(PinaProgramError::TooManyAccountKeys.into())
		);

		// ROUTE_BOUNDED: fits and exceeds.
		let route = direct_input_from(&mut words, ix_off, ptr_off, None)
			.parse_route::<4, ROUTE_BOUNDED, true, false>()
			.unwrap();
		let (accts, dup) = route.into_parts();
		assert_eq!(addresses(accts), std::vec![1, 2, 3]);
		assert_eq!(dup, 0);
		assert_eq!(
			direct_input_from(&mut words, ix_off, ptr_off, None)
				.parse_route::<2, ROUTE_BOUNDED, true, true>()
				.map(|_| ()),
			Err(PinaProgramError::TooManyAccountKeys.into())
		);

		// ROUTE_UNBOUNDED & parse_leading (both inline and shared).
		let route = direct_input_from(&mut words, ix_off, ptr_off, None)
			.parse_route::<2, ROUTE_UNBOUNDED, true, true>()
			.unwrap();
		assert_eq!(route.into_parts().1, 0);
		assert_eq!(
			addresses(
				direct_input_from(&mut words, ix_off, ptr_off, None).parse_leading::<2, false>()
			),
			std::vec![1, 2]
		);
		assert_eq!(
			addresses(
				direct_input_from(&mut words, ix_off, ptr_off, None).parse_leading::<5, true>()
			),
			std::vec![1, 2, 3]
		);

		// Writable duplicate sets `DUP_ANY_MASK | DUP_WRITABLE_MASK`.
		let dup_layout = [
			Slot::WritableAccount {
				address: 1,
				data_len: 1,
			},
			Slot::Duplicate(0),
		];
		let (mut dup_words, dup_ix, dup_off, _) = serialize_direct(&dup_layout, &[]);
		let route = direct_input_from(&mut dup_words, dup_ix, dup_off, None)
			.parse_route::<2, ROUTE_EXACT, true, false>()
			.unwrap();
		assert_eq!(route.into_parts().1, DUP_ANY_MASK | DUP_WRITABLE_MASK);

		let route = direct_input_from(&mut dup_words, dup_ix, dup_off, None)
			.parse_route::<2, ROUTE_EXACT, true, true>()
			.unwrap();
		assert_eq!(route.into_parts().1, DUP_ANY_MASK | DUP_WRITABLE_MASK);

		// Read-only duplicate (e.g. omitted optional-account `program_id` sentinel)
		// sets ONLY `DUP_ANY_MASK`, keeping `DUP_WRITABLE_MASK` clear.
		let ro_dup_layout = [
			Slot::Account {
				address: 1,
				data_len: 0,
			},
			Slot::WritableAccount {
				address: 2,
				data_len: 4,
			},
			Slot::Duplicate(0),
		];
		let (mut ro_dup_words, ro_dup_ix, ro_dup_off, _) = serialize_direct(&ro_dup_layout, &[]);
		let route = direct_input_from(&mut ro_dup_words, ro_dup_ix, ro_dup_off, None)
			.parse_route::<3, ROUTE_EXACT, true, false>()
			.unwrap();
		assert_eq!(route.into_parts().1, DUP_ANY_MASK);

		let ro_views = unsafe {
			core::slice::from_raw_parts(
				ro_dup_words
					.as_mut_ptr()
					.cast::<u8>()
					.add(ro_dup_off)
					.cast::<AccountView>(),
				3,
			)
		};
		assert_eq!(scan_direct_dup_flags(ro_views), DUP_ANY_MASK);
		assert!(!has_no_duplicates_ascending(ro_views));
	}

	#[test]
	fn direct_parse_exact_route_with_mut_covers_k0_through_k5_and_fallbacks() {
		let rw = |address: u8| {
			Slot::WritableAccount {
				address,
				data_len: address,
			}
		};
		let ro = |address: u8| {
			Slot::Account {
				address,
				data_len: 0,
			}
		};
		let mut single = MaybeUninit::<AccountView>::uninit();

		// SLOTS = 0, K = 0: exact 0 ok, count 1 -> TooManyAccountKeys (both direct & resolved).
		let (mut w0, ix0, off0, _) = serialize_direct(&[], &[]);
		assert_eq!(
			direct_input_from(&mut w0, ix0, off0, None)
				.parse_exact_route_with_mut::<0, false, 0>(&mut single)
				.unwrap()
				.into_accounts()
				.len(),
			0
		);
		assert_eq!(
			direct_input_from(&mut w0, ix0, off0, None)
				.resolve()
				.parse_exact_route_with_mut::<0, true, 0>(&mut single)
				.unwrap()
				.into_accounts()
				.len(),
			0
		);
		let (mut w1, ix1, off1, _) = serialize_direct(&[ro(1)], &[]);
		assert_eq!(
			direct_input_from(&mut w1, ix1, off1, None)
				.parse_exact_route_with_mut::<0, false, 0>(&mut single)
				.map(|_| ()),
			Err(u64::from(PinaProgramError::TooManyAccountKeys as u32))
		);
		assert_eq!(
			direct_input_from(&mut w1, ix1, off1, None)
				.resolve()
				.parse_exact_route_with_mut::<0, true, 0>(&mut single)
				.map(|_| ()),
			Err(u64::from(PinaProgramError::TooManyAccountKeys as u32))
		);

		// SLOTS = 1 fast path (r1 + 8 SROA): count mismatch (0 and 2), ro ok, rw ok, ro fails mut.
		assert_eq!(
			direct_input_from(&mut w0, ix0, off0, None)
				.parse_exact_route_with_mut::<1, false, 0>(&mut single)
				.map(|_| ()),
			Err(u64::from(ProgramError::NotEnoughAccountKeys))
		);
		let (mut w1_rw, ix1_rw, off1_rw, _) = serialize_direct(&[rw(7)], &[]);
		assert_eq!(
			addresses(
				direct_input_from(&mut w1_rw, ix1_rw, off1_rw, None)
					.parse_exact_route_with_mut::<1, false, 0b1>(&mut single)
					.unwrap()
					.into_accounts()
			),
			std::vec![7]
		);
		assert_eq!(
			addresses(
				direct_input_from(&mut w1, ix1, off1, None)
					.parse_exact_route_with_mut::<1, false, 0>(&mut single)
					.unwrap()
					.into_accounts()
			),
			std::vec![1]
		);
		assert_eq!(
			direct_input_from(&mut w1, ix1, off1, None)
				.parse_exact_route_with_mut::<1, false, 0b1>(&mut single)
				.map(|_| ()),
			Err(u64::from(ProgramError::InvalidAccountData))
		);

		// Count mismatch inline (`SHARED = false`) and shared (`SHARED = true`).
		assert_eq!(
			direct_input_from(&mut w1, ix1, off1, None)
				.parse_exact_route_with_mut::<2, false, 0>(&mut single)
				.map(|_| ()),
			Err(u64::from(ProgramError::NotEnoughAccountKeys))
		);
		assert_eq!(
			direct_input_from(&mut w1, ix1, off1, None)
				.resolve()
				.parse_exact_route_with_mut::<2, true, 0>(&mut single)
				.map(|_| ()),
			Err(u64::from(ProgramError::NotEnoughAccountKeys))
		);
		let (mut w3, ix3, off3, _) = serialize_direct(&[ro(1), ro(2), ro(3)], &[]);
		assert_eq!(
			direct_input_from(&mut w3, ix3, off3, None)
				.parse_exact_route_with_mut::<1, false, 0>(&mut single)
				.map(|_| ()),
			Err(u64::from(PinaProgramError::TooManyAccountKeys as u32))
		);
		assert_eq!(
			direct_input_from(&mut w3, ix3, off3, None)
				.parse_exact_route_with_mut::<2, false, 0>(&mut single)
				.map(|_| ()),
			Err(u64::from(PinaProgramError::TooManyAccountKeys as u32))
		);
		assert_eq!(
			direct_input_from(&mut w3, ix3, off3, None)
				.resolve()
				.parse_exact_route_with_mut::<2, true, 0>(&mut single)
				.map(|_| ()),
			Err(u64::from(PinaProgramError::TooManyAccountKeys as u32))
		);

		// K = 0 on SLOTS = 2 (both inline and shared).
		let (mut k0_ok, k0_ix, k0_off, _) = serialize_direct(&[ro(1), ro(2)], &[]);
		assert_eq!(
			direct_input_from(&mut k0_ok, k0_ix, k0_off, None)
				.parse_exact_route_with_mut::<2, false, 0>(&mut single)
				.unwrap()
				.into_accounts()
				.len(),
			2
		);
		assert_eq!(
			direct_input_from(&mut k0_ok, k0_ix, k0_off, None)
				.resolve()
				.parse_exact_route_with_mut::<2, true, 0>(&mut single)
				.unwrap()
				.into_accounts()
				.len(),
			2
		);

		// K = 1: writable ok, read-only fails (both inline and shared).
		for shared in [false, true] {
			let (mut k1_ok, k1_ix, k1_off, _) = serialize_direct(&[ro(1), rw(2)], &[]);
			let ok = if shared {
				direct_input_from(&mut k1_ok, k1_ix, k1_off, None)
					.resolve()
					.parse_exact_route_with_mut::<2, true, 0b10>(&mut single)
			} else {
				direct_input_from(&mut k1_ok, k1_ix, k1_off, None)
					.parse_exact_route_with_mut::<2, false, 0b10>(&mut single)
			};
			assert_eq!(ok.unwrap().into_accounts().len(), 2);

			let (mut k1_ro, k1_ro_ix, k1_ro_off, _) = serialize_direct(&[ro(1), ro(2)], &[]);
			let res = if shared {
				direct_input_from(&mut k1_ro, k1_ro_ix, k1_ro_off, None)
					.resolve()
					.parse_exact_route_with_mut::<2, true, 0b10>(&mut single)
					.map(|_| ())
			} else {
				direct_input_from(&mut k1_ro, k1_ro_ix, k1_ro_off, None)
					.parse_exact_route_with_mut::<2, false, 0b10>(&mut single)
					.map(|_| ())
			};
			assert_eq!(res, Err(u64::from(ProgramError::InvalidAccountData)));
		}

		// K = 2: distinct ok (ascending & non-ascending), duplicate fails, readonly fails.
		for shared in [false, true] {
			let (mut k2_ok, k2_ix, k2_off, _) = serialize_direct(&[rw(1), rw(2)], &[]);
			let ok = if shared {
				direct_input_from(&mut k2_ok, k2_ix, k2_off, None)
					.resolve()
					.parse_exact_route_with_mut::<2, true, 0b11>(&mut single)
			} else {
				direct_input_from(&mut k2_ok, k2_ix, k2_off, None)
					.parse_exact_route_with_mut::<2, false, 0b11>(&mut single)
			};
			assert!(ok.is_ok());

			let (mut k2_swap, k2_swap_ix, k2_swap_off, _) = serialize_direct(&[rw(1), rw(2)], &[]);
			let swap_ok = if shared {
				direct_input_from(&mut k2_swap, k2_swap_ix, k2_swap_off, Some((0, 1)))
					.resolve()
					.parse_exact_route_with_mut::<2, true, 0b11>(&mut single)
			} else {
				direct_input_from(&mut k2_swap, k2_swap_ix, k2_swap_off, Some((0, 1)))
					.parse_exact_route_with_mut::<2, false, 0b11>(&mut single)
			};
			assert!(swap_ok.is_ok());

			let (mut k2_dup, k2_dup_ix, k2_dup_off, _) =
				serialize_direct(&[rw(1), Slot::Duplicate(0)], &[]);
			let dup = if shared {
				direct_input_from(&mut k2_dup, k2_dup_ix, k2_dup_off, None)
					.resolve()
					.parse_exact_route_with_mut::<2, true, 0b11>(&mut single)
					.map(|_| ())
			} else {
				direct_input_from(&mut k2_dup, k2_dup_ix, k2_dup_off, None)
					.parse_exact_route_with_mut::<2, false, 0b11>(&mut single)
					.map(|_| ())
			};
			assert_eq!(
				dup,
				Err(u64::from(PinaProgramError::DuplicateMutableAccount as u32))
			);

			let (mut k2_ro, k2_ro_ix, k2_ro_off, _) =
				serialize_direct(&[ro(1), Slot::Duplicate(0)], &[]);
			let ro_err = if shared {
				direct_input_from(&mut k2_ro, k2_ro_ix, k2_ro_off, None)
					.resolve()
					.parse_exact_route_with_mut::<2, true, 0b11>(&mut single)
					.map(|_| ())
			} else {
				direct_input_from(&mut k2_ro, k2_ro_ix, k2_ro_off, None)
					.parse_exact_route_with_mut::<2, false, 0b11>(&mut single)
					.map(|_| ())
			};
			assert_eq!(ro_err, Err(u64::from(ProgramError::InvalidAccountData)));
		}

		// K = 3: ascending ok, non-ascending distinct ok (fallback returns 0), dup fails
		// across both `SHARED = false` (inline) and `SHARED = true`.
		for shared in [false, true] {
			let (mut k3, k3_ix, k3_off, _) = serialize_direct(&[rw(1), rw(2), rw(3)], &[]);
			let ok = if shared {
				direct_input_from(&mut k3, k3_ix, k3_off, None)
					.resolve()
					.parse_exact_route_with_mut::<3, true, 0b111>(&mut single)
			} else {
				direct_input_from(&mut k3, k3_ix, k3_off, None)
					.parse_exact_route_with_mut::<3, false, 0b111>(&mut single)
			};
			assert!(ok.is_ok(), "k3 ascending shared={shared}");

			let (mut k3_swap, k3_swap_ix, k3_swap_off, _) =
				serialize_direct(&[rw(1), rw(2), rw(3)], &[]);
			let swapped = if shared {
				direct_input_from(&mut k3_swap, k3_swap_ix, k3_swap_off, Some((0, 2)))
					.resolve()
					.parse_exact_route_with_mut::<3, true, 0b111>(&mut single)
			} else {
				direct_input_from(&mut k3_swap, k3_swap_ix, k3_swap_off, Some((0, 2)))
					.parse_exact_route_with_mut::<3, false, 0b111>(&mut single)
			};
			let swapped_accts = swapped.expect("k3 non-ascending distinct must succeed");
			#[cfg(feature = "account-resize")]
			{
				let recorded: Vec<u32> = swapped_accts
					.into_accounts()
					.iter()
					// SAFETY: every view points to a valid header inside `k3_swap`.
					.map(|account| u32::from_le_bytes(unsafe { (*account.account_ptr()).padding }))
					.collect();
				assert_eq!(recorded, std::vec![3, 2, 1]);
			}
			#[cfg(not(feature = "account-resize"))]
			let _ = swapped_accts;

			let (mut k3_dup, k3_dup_ix, k3_dup_off, _) =
				serialize_direct(&[rw(1), rw(2), Slot::Duplicate(0)], &[]);
			let dup_res = if shared {
				direct_input_from(&mut k3_dup, k3_dup_ix, k3_dup_off, None)
					.resolve()
					.parse_exact_route_with_mut::<3, true, 0b111>(&mut single)
					.map(|_| ())
			} else {
				direct_input_from(&mut k3_dup, k3_dup_ix, k3_dup_off, None)
					.parse_exact_route_with_mut::<3, false, 0b111>(&mut single)
					.map(|_| ())
			};
			assert_eq!(
				dup_res,
				Err(u64::from(PinaProgramError::DuplicateMutableAccount as u32))
			);
		}

		// K = 4: ascending ok, non-ascending distinct ok, dup fails across inline & shared.
		for shared in [false, true] {
			let (mut k4, k4_ix, k4_off, _) = serialize_direct(&[rw(1), rw(2), rw(3), rw(4)], &[]);
			let ok = if shared {
				direct_input_from(&mut k4, k4_ix, k4_off, None)
					.resolve()
					.parse_exact_route_with_mut::<4, true, 0b1111>(&mut single)
			} else {
				direct_input_from(&mut k4, k4_ix, k4_off, None)
					.parse_exact_route_with_mut::<4, false, 0b1111>(&mut single)
			};
			assert!(ok.is_ok(), "k4 ascending shared={shared}");

			let (mut k4_swap, k4_swap_ix, k4_swap_off, _) =
				serialize_direct(&[rw(1), rw(2), rw(3), rw(4)], &[]);
			let swapped = if shared {
				direct_input_from(&mut k4_swap, k4_swap_ix, k4_swap_off, Some((1, 3)))
					.resolve()
					.parse_exact_route_with_mut::<4, true, 0b1111>(&mut single)
			} else {
				direct_input_from(&mut k4_swap, k4_swap_ix, k4_swap_off, Some((1, 3)))
					.parse_exact_route_with_mut::<4, false, 0b1111>(&mut single)
			};
			assert!(swapped.is_ok(), "k4 non-ascending shared={shared}");

			let (mut k4_dup, k4_dup_ix, k4_dup_off, _) =
				serialize_direct(&[rw(1), rw(2), rw(3), Slot::Duplicate(1)], &[]);
			let dup_res = if shared {
				direct_input_from(&mut k4_dup, k4_dup_ix, k4_dup_off, None)
					.resolve()
					.parse_exact_route_with_mut::<4, true, 0b1111>(&mut single)
					.map(|_| ())
			} else {
				direct_input_from(&mut k4_dup, k4_dup_ix, k4_dup_off, None)
					.parse_exact_route_with_mut::<4, false, 0b1111>(&mut single)
					.map(|_| ())
			};
			assert_eq!(
				dup_res,
				Err(u64::from(PinaProgramError::DuplicateMutableAccount as u32))
			);
		}

		// K = 5 with interspersed read-only slot 2 (`MUT_MASK = 0b111011`) across inline & shared.
		for shared in [false, true] {
			let (mut k5, k5_ix, k5_off, _) =
				serialize_direct(&[rw(1), rw(2), ro(3), rw(4), rw(5), rw(6)], &[]);
			let ok = if shared {
				direct_input_from(&mut k5, k5_ix, k5_off, None)
					.resolve()
					.parse_exact_route_with_mut::<6, true, 0b11_1011>(&mut single)
			} else {
				direct_input_from(&mut k5, k5_ix, k5_off, None)
					.parse_exact_route_with_mut::<6, false, 0b11_1011>(&mut single)
			};
			assert!(ok.is_ok(), "k5 ascending shared={shared}");

			let (mut k5_swap, k5_swap_ix, k5_swap_off, _) =
				serialize_direct(&[rw(1), rw(2), ro(3), rw(4), rw(5), rw(6)], &[]);
			let swapped = if shared {
				direct_input_from(&mut k5_swap, k5_swap_ix, k5_swap_off, Some((0, 5)))
					.resolve()
					.parse_exact_route_with_mut::<6, true, 0b11_1011>(&mut single)
			} else {
				direct_input_from(&mut k5_swap, k5_swap_ix, k5_swap_off, Some((0, 5)))
					.parse_exact_route_with_mut::<6, false, 0b11_1011>(&mut single)
			};
			assert!(swapped.is_ok(), "k5 non-ascending shared={shared}");

			let (mut k5_dup, k5_dup_ix, k5_dup_off, _) = serialize_direct(
				&[rw(1), rw(2), ro(3), rw(4), rw(5), Slot::Duplicate(3)],
				&[],
			);
			let dup_res = if shared {
				direct_input_from(&mut k5_dup, k5_dup_ix, k5_dup_off, None)
					.resolve()
					.parse_exact_route_with_mut::<6, true, 0b11_1011>(&mut single)
					.map(|_| ())
			} else {
				direct_input_from(&mut k5_dup, k5_dup_ix, k5_dup_off, None)
					.parse_exact_route_with_mut::<6, false, 0b11_1011>(&mut single)
					.map(|_| ())
			};
			assert_eq!(
				dup_res,
				Err(u64::from(PinaProgramError::DuplicateMutableAccount as u32))
			);

			let (mut k5_ro, k5_ro_ix, k5_ro_off, _) =
				serialize_direct(&[rw(1), rw(2), ro(3), rw(4), rw(5), ro(6)], &[]);
			let ro_res = if shared {
				direct_input_from(&mut k5_ro, k5_ro_ix, k5_ro_off, None)
					.resolve()
					.parse_exact_route_with_mut::<6, true, 0b11_1011>(&mut single)
					.map(|_| ())
			} else {
				direct_input_from(&mut k5_ro, k5_ro_ix, k5_ro_off, None)
					.parse_exact_route_with_mut::<6, false, 0b11_1011>(&mut single)
					.map(|_| ())
			};
			assert_eq!(ro_res, Err(u64::from(ProgramError::InvalidAccountData)));
		}

		// SLOTS = 5, K = 2 (`SHARED = true`): hits the out-of-line `validate_exact_direct_shared`
		// path under `account-resize` and the inline path without `account-resize`.
		let (mut s5, s5_ix, s5_off, _) =
			serialize_direct(&[rw(1), ro(2), rw(3), ro(4), ro(5)], &[]);
		assert!(
			direct_input_from(&mut s5, s5_ix, s5_off, None)
				.resolve()
				.parse_exact_route_with_mut::<5, true, 0b00101>(&mut single)
				.is_ok()
		);
		let (mut s5_short, s5_short_ix, s5_short_off, _) = serialize_direct(&[rw(1), ro(2)], &[]);
		assert_eq!(
			direct_input_from(&mut s5_short, s5_short_ix, s5_short_off, None)
				.resolve()
				.parse_exact_route_with_mut::<5, true, 0b00101>(&mut single)
				.map(|_| ()),
			Err(u64::from(ProgramError::NotEnoughAccountKeys))
		);
	}

	#[test]
	fn direct_mut_precheck_covers_adjacent_non_ascending_duplicates_and_fast_predicate() {
		let rw = |address: u8| {
			Slot::WritableAccount {
				address,
				data_len: address,
			}
		};
		let ro = |address: u8| {
			Slot::Account {
				address,
				data_len: 0,
			}
		};
		let dup_err = Err(u64::from(PinaProgramError::DuplicateMutableAccount as u32));
		let not_writable_err = Err(u64::from(ProgramError::InvalidAccountData));
		let mut single = MaybeUninit::<AccountView>::uninit();

		// ROUTE_BOUNDED accepts the exact upper bound (`accounts_len == SLOTS`).
		let (mut bounded_exact, bounded_ix, bounded_off, _) =
			serialize_direct(&[rw(1), rw(2)], &[]);
		assert_eq!(
			direct_input_from(&mut bounded_exact, bounded_ix, bounded_off, None)
				.parse_route::<2, ROUTE_BOUNDED, false, false>()
				.unwrap()
				.into_accounts()
				.len(),
			2
		);

		// K = 3 adjacent duplicates `[a, a, c]`, `[a, b, b]` and non-ascending
		// duplicate `[p1, p0, p1]` (`a > b && b < c` with `a == c`).
		let k3_cases: &[(&[Slot], Option<(usize, usize)>)] = &[
			(&[rw(1), Slot::Duplicate(0), rw(2)], None),
			(&[rw(1), rw(2), Slot::Duplicate(1)], None),
			(&[rw(1), rw(2), Slot::Duplicate(1)], Some((0, 1))),
		];
		for &(slots, swap) in k3_cases {
			let (mut words, ix, off, _) = serialize_direct(slots, &[]);
			assert_eq!(
				direct_input_from(&mut words, ix, off, swap)
					.parse_exact_route_with_mut::<3, false, 0b111>(&mut single)
					.map(|_| ()),
				dup_err
			);
		}

		// K = 4 adjacent duplicates `[a, a, c, d]`, `[a, b, b, d]`, `[a, b, c, c]`
		// and non-ascending duplicates `[p1, p0, p1, p2]` and `[p0, p2, p1, p2]`.
		let k4_cases: &[(&[Slot], Option<(usize, usize)>)] = &[
			(&[rw(1), Slot::Duplicate(0), rw(2), rw(3)], None),
			(&[rw(1), rw(2), Slot::Duplicate(1), rw(3)], None),
			(&[rw(1), rw(2), rw(3), Slot::Duplicate(2)], None),
			(&[rw(1), rw(2), Slot::Duplicate(1), rw(3)], Some((0, 1))),
			(&[rw(1), rw(2), rw(3), Slot::Duplicate(2)], Some((1, 2))),
		];
		for &(slots, swap) in k4_cases {
			let (mut words, ix, off, _) = serialize_direct(slots, &[]);
			assert_eq!(
				direct_input_from(&mut words, ix, off, swap)
					.parse_exact_route_with_mut::<4, false, 0b1111>(&mut single)
					.map(|_| ()),
				dup_err
			);
		}

		// K = 5 all-mutable (`MUT_MASK = 0b1_1111`): duplicate at last bit and all-read-only.
		let (mut k5_all_dup, k5_all_dup_ix, k5_all_dup_off, _) =
			serialize_direct(&[rw(1), rw(2), rw(3), rw(4), Slot::Duplicate(0)], &[]);
		assert_eq!(
			direct_input_from(&mut k5_all_dup, k5_all_dup_ix, k5_all_dup_off, None)
				.resolve()
				.parse_exact_route_with_mut::<5, true, 0b1_1111>(&mut single)
				.map(|_| ()),
			dup_err
		);
		let (mut k5_all_ro, k5_all_ro_ix, k5_all_ro_off, _) =
			serialize_direct(&[ro(1), ro(2), ro(3), ro(4), ro(5)], &[]);
		assert_eq!(
			direct_input_from(&mut k5_all_ro, k5_all_ro_ix, k5_all_ro_off, None)
				.resolve()
				.parse_exact_route_with_mut::<5, true, 0b1_1111>(&mut single)
				.map(|_| ()),
			not_writable_err
		);

		// Direct `precheck_direct_mut_64_fast`, `precheck_direct_mut_64_shared`,
		// and `direct_validate_mut_aliasing_64_status` tests:
		// 1. Ascending writable with interspersed read-only slot passes the fast path.
		let (mut fast_words, _, fast_off, _) =
			serialize_direct(&[rw(1), rw(2), ro(3), rw(4), rw(5), rw(6)], &[]);
		// SAFETY: `fast_off` holds 6 aligned `AccountView` pointers inside `fast_words`.
		let fast_views = unsafe {
			core::slice::from_raw_parts_mut(
				fast_words
					.as_mut_ptr()
					.cast::<u8>()
					.add(fast_off)
					.cast::<AccountView>(),
				6,
			)
		};
		assert!(precheck_direct_mut_64_fast(fast_views, 0b11_1011));
		assert_eq!(
			direct_validate_mut_aliasing_64_status(fast_views, 0b11_1011),
			pinocchio::SUCCESS
		);
		assert_eq!(
			validate_exact_direct_inline::<0>(fast_views),
			pinocchio::SUCCESS
		);
		// Short slice with higher bits set in `mut_mask` stops at `accounts.len()`.
		assert!(precheck_direct_mut_64_fast(&fast_views[..2], 0b1_1111));
		assert_eq!(
			precheck_direct_mut_64_shared(&mut fast_views[..2], 0b1_1111),
			pinocchio::SUCCESS
		);

		// 2. Non-ascending distinct fails fast path (`false`) but succeeds via fallback.
		let mut non_asc = [fast_views[1], fast_views[0]];
		assert!(!precheck_direct_mut_64_fast(&non_asc, 0b11));
		assert_eq!(
			precheck_direct_mut_64_shared(&mut non_asc, 0b11),
			pinocchio::SUCCESS
		);
		// Single mutable bit at index 1 skips writable index 0 and rejects read-only index 1.
		non_asc = [fast_views[0], fast_views[2]];
		assert!(!precheck_direct_mut_64_fast(&non_asc, 0b10));
		assert_eq!(
			precheck_direct_mut_64_shared(&mut non_asc, 0b10),
			u64::from(ProgramError::InvalidAccountData)
		);
		// Writable duplicate in `scan_direct_dup_flags` sets both bits; `has_no_duplicates_ascending` agrees.
		let rw_dup = [fast_views[0], fast_views[0]];
		assert!(has_no_duplicates_ascending(fast_views));
		assert!(!has_no_duplicates_ascending(&rw_dup));
		assert_eq!(
			scan_direct_dup_flags(&rw_dup),
			DUP_ANY_MASK | DUP_WRITABLE_MASK
		);
		// Pairwise validator directly reports duplicate mutable accounts, stops at `accounts.len()`
		// even when higher `mut_mask` bits are set, and ignores non-mutable slots aliasing a mutable slot.
		assert_eq!(
			direct_validate_mut_aliasing_64_status(&rw_dup, 0b11),
			u64::from(PinaProgramError::DuplicateMutableAccount as u32)
		);
		assert_eq!(
			direct_validate_mut_aliasing_64_status(&fast_views[..2], 0b111),
			pinocchio::SUCCESS
		);
		assert_eq!(
			direct_validate_mut_aliasing_64_status(
				&[fast_views[0], fast_views[0], fast_views[1]],
				0b101
			),
			pinocchio::SUCCESS
		);

		// 3. Direct `validate_exact_direct_inline_fast` coverage for K = 2, 3, 4:
		// `fast_views` = [rw(1), rw(2), ro(3), rw(4), rw(5), rw(6)] in strictly ascending address order.
		let (w0, w1, ro2, w3, w4) = (
			fast_views[0],
			fast_views[1],
			fast_views[2],
			fast_views[3],
			fast_views[4],
		);
		// K = 2 (`0b11`): distinct writable (ascending or descending) succeeds; read-only or equal fails.
		assert!(validate_exact_direct_inline_fast::<0b11>(&[w0, w1]));
		assert!(validate_exact_direct_inline_fast::<0b11>(&[w1, w0]));
		assert!(!validate_exact_direct_inline_fast::<0b11>(&[ro2, w1]));
		assert!(!validate_exact_direct_inline_fast::<0b11>(&[w0, ro2]));
		assert!(!validate_exact_direct_inline_fast::<0b11>(&[w0, w0]));
		// K = 3 (`0b111`): strictly ascending writable succeeds; any read-only, equal, or descending pair fails.
		assert!(validate_exact_direct_inline_fast::<0b111>(&[w0, w1, w3]));
		assert!(!validate_exact_direct_inline_fast::<0b111>(&[ro2, w1, w3]));
		assert!(!validate_exact_direct_inline_fast::<0b111>(&[w0, ro2, w3]));
		assert!(!validate_exact_direct_inline_fast::<0b111>(&[w0, w1, ro2]));
		assert!(!validate_exact_direct_inline_fast::<0b111>(&[w0, w0, w3]));
		assert!(!validate_exact_direct_inline_fast::<0b111>(&[w0, w3, w3]));
		assert!(!validate_exact_direct_inline_fast::<0b111>(&[w1, w0, w3]));
		assert!(!validate_exact_direct_inline_fast::<0b111>(&[w0, w3, w1]));
		// K = 4 (`0b1111`): strictly ascending writable succeeds; any read-only, equal, or descending pair fails.
		assert!(validate_exact_direct_inline_fast::<0b1111>(&[
			w0, w1, w3, w4
		]));
		assert!(!validate_exact_direct_inline_fast::<0b1111>(&[
			ro2, w1, w3, w4
		]));
		assert!(!validate_exact_direct_inline_fast::<0b1111>(&[
			w0, ro2, w3, w4
		]));
		assert!(!validate_exact_direct_inline_fast::<0b1111>(&[
			w0, w1, ro2, w4
		]));
		assert!(!validate_exact_direct_inline_fast::<0b1111>(&[
			w0, w1, w3, ro2
		]));
		assert!(!validate_exact_direct_inline_fast::<0b1111>(&[
			w0, w0, w3, w4
		]));
		assert!(!validate_exact_direct_inline_fast::<0b1111>(&[
			w0, w1, w1, w4
		]));
		assert!(!validate_exact_direct_inline_fast::<0b1111>(&[
			w0, w1, w3, w3
		]));
		assert!(!validate_exact_direct_inline_fast::<0b1111>(&[
			w1, w0, w3, w4
		]));
		assert!(!validate_exact_direct_inline_fast::<0b1111>(&[
			w0, w3, w1, w4
		]));
		assert!(!validate_exact_direct_inline_fast::<0b1111>(&[
			w0, w1, w4, w3
		]));
	}

	#[cfg(feature = "account-resize")]
	#[test]
	fn direct_entrypoints_record_original_data_lengths_for_all_remainder_counts() {
		for count in 0..=7 {
			let layout: Vec<Slot> = (0..count)
				.map(|i| {
					Slot::WritableAccount {
						address: (i + 1) as u8,
						data_len: (i * 3 + 1) as u8,
					}
				})
				.collect();
			let expected: Vec<u32> = (0..count).map(|i| (i * 3 + 1) as u32).collect();

			for shared in [false, true] {
				let (mut words, ix_off, ptr_off, _) = serialize_direct(&layout, &[1, 2, 3]);
				let accounts = if shared {
					direct_input_from(&mut words, ix_off, ptr_off, None).parse_leading::<8, true>()
				} else {
					direct_input_from(&mut words, ix_off, ptr_off, None).parse_leading::<8, false>()
				};
				let actual: Vec<u32> = accounts
					.iter()
					// SAFETY: every view points to a valid header inside `words`.
					.map(|account| u32::from_le_bytes(unsafe { (*account.account_ptr()).padding }))
					.collect();
				assert_eq!(actual, expected, "count={count}, shared={shared}");
			}
		}
	}

	proptest::proptest! {
		#![proptest_config(proptest::prelude::ProptestConfig {
			cases: if cfg!(miri) { 4 } else { 128 },
			failure_persistence: None,
			..proptest::prelude::ProptestConfig::default()
		})]

		/// For every layout and instruction-data alignment, `__process_entrypoint_direct`
		/// produces the exact same account offsets, program ID, instruction data, and
		/// input buffer mutations (`account-resize` padding) as `deserialize_input`
		/// (and `pinocchio::entrypoint::process_program_input`).
		#[test]
		fn direct_process_entrypoint_matches_legacy_deserializer(
			layout in layouts(),
			ix_data in proptest::collection::vec(proptest::num::u8::ANY, 0..=16),
		) {
			let (mut direct_words, ix_offset, _, expected_offsets) =
				serialize_direct(&layout, &ix_data);

			let mut seen_offsets = Vec::new();
			let base = direct_words.as_mut_ptr().cast::<u8>();
			// SAFETY: `direct_words` is a complete SIMD-0449 loader input.
			let (pid, accounts, data) = unsafe {
				let ix_ptr = base.add(ix_offset);
				let len = *ix_ptr.sub(size_of::<u64>()).cast::<u64>() as usize;
				let pid_ptr = ix_ptr.add(len);
				let pid = &*pid_ptr.cast::<Address>();
				let accts_len = *base.cast::<u64>() as usize;
				let accts_ptr = align_account_pointers(pid_ptr).as_ptr();
				#[cfg(feature = "account-resize")]
				init_original_data_lengths_dynamic(accts_ptr, accts_len);
				let accts = core::slice::from_raw_parts_mut(accts_ptr, accts_len);
				let data = core::slice::from_raw_parts(ix_ptr, len);
				(pid, accts, data)
			};
			for account in accounts.iter() {
				seen_offsets.push(account.account_ptr().addr() - base.addr());
			}
			proptest::prop_assert_eq!(pid, &PROGRAM_ID);
			proptest::prop_assert_eq!(data, ix_data.as_slice());
			proptest::prop_assert_eq!(seen_offsets, expected_offsets);

			// Compare against `pinocchio::entrypoint::process_program_input` when not under
			// Miri (`pinocchio`'s `align_pointer!` uses `expose_provenance`).
			#[cfg(not(miri))]
			{
				let (mut pinocchio_words, pin_ix_offset, _, _) =
					serialize_direct(&layout, &ix_data);
				let pin_base = pinocchio_words.as_mut_ptr().cast::<u8>();
				let mut pin_offsets = Vec::new();
				// SAFETY: `pinocchio_words` is a complete SIMD-0449 loader input.
				let status = unsafe {
					pinocchio::entrypoint::process_program_input(
						pin_base,
						pin_base.add(pin_ix_offset),
						|p_pid, p_accts, p_data| {
							assert_eq!(p_pid, &PROGRAM_ID);
							assert_eq!(p_data, ix_data.as_slice());
							for account in p_accts.iter() {
								pin_offsets.push(account.account_ptr().addr() - pin_base.addr());
							}
							Ok(())
						},
					)
				};
				proptest::prop_assert_eq!(status, pinocchio::SUCCESS);
				proptest::prop_assert_eq!(pin_offsets.len(), layout.len());
				// Account record headers (including `account-resize` padding) must match byte-for-byte.
				let header_words = ix_offset / size_of::<u64>();
				proptest::prop_assert_eq!(
					&direct_words[..header_words],
					&pinocchio_words[..header_words]
				);
			}
		}
	}

	#[test]
	fn result_and_error_status_roundtrip_covers_all_variants() {
		assert_eq!(__result_to_u64_outlined(Ok(())), pinocchio::SUCCESS);
		assert_eq!(
			__result_to_u64_outlined(Err(ProgramError::InvalidArgument)),
			__error_to_u64_for::<false>(ProgramError::InvalidArgument)
		);
		assert_eq!(__error_to_u64_for::<true>(ProgramError::Custom(42)), 42);
		assert_eq!(
			__error_to_u64_for::<false>(ProgramError::Custom(0)),
			1_u64 << 32
		);

		assert_eq!(u64_to_program_result(pinocchio::SUCCESS), Ok(()));
		let all_errors = [
			ProgramError::Custom(0),
			ProgramError::Custom(1),
			ProgramError::Custom(u32::MAX),
			ProgramError::InvalidArgument,
			ProgramError::InvalidInstructionData,
			ProgramError::InvalidAccountData,
			ProgramError::AccountDataTooSmall,
			ProgramError::InsufficientFunds,
			ProgramError::IncorrectProgramId,
			ProgramError::MissingRequiredSignature,
			ProgramError::AccountAlreadyInitialized,
			ProgramError::UninitializedAccount,
			ProgramError::NotEnoughAccountKeys,
			ProgramError::AccountBorrowFailed,
			ProgramError::MaxSeedLengthExceeded,
			ProgramError::InvalidSeeds,
			ProgramError::BorshIoError,
			ProgramError::AccountNotRentExempt,
			ProgramError::UnsupportedSysvar,
			ProgramError::IllegalOwner,
			ProgramError::MaxAccountsDataAllocationsExceeded,
			ProgramError::InvalidRealloc,
			ProgramError::MaxInstructionTraceLengthExceeded,
			ProgramError::BuiltinProgramsMustConsumeComputeUnits,
			ProgramError::InvalidAccountOwner,
			ProgramError::ArithmeticOverflow,
			ProgramError::Immutable,
			ProgramError::IncorrectAuthority,
		];
		for error in all_errors {
			let encoded = program_error_to_u64(error.clone());
			assert_eq!(u64_to_program_result(encoded), Err(error));
		}
		// Unknown high tag falls back safely to Custom(low32) without panicking.
		assert_eq!(
			u64_to_program_result((27_u64 << 32) | 0x63),
			Err(ProgramError::Custom(0x63))
		);
	}

	fn ok_table_handler<'a>(ctx: &mut TableDispatchContext<'a>) -> u64 {
		SEEN_ACCOUNTS.set(ctx.take_accounts().len());
		pinocchio::SUCCESS
	}

	#[test]
	fn table_lookup_helpers_cover_dense_sparse_sorted_and_sparse_unsorted() {
		let desc_a = DirectRouteDesc {
			handler: ok_table_handler,
			mut_mask: 1,
			signer_mask: 0,
			opt_mask: 0,
			unique_mask: 0,
			min_accounts: 1,
			max_accounts: 1,
			mode: ROUTE_EXACT,
			flags: ROUTE_FLAG_PRECHECK_MUT,
			rem_mut_start: ROUTE_NO_REMAINING_MUT,
		};
		let desc_b = DirectRouteDesc {
			mut_mask: 2,
			signer_mask: 1,
			flags: ROUTE_FLAG_PRECHECK_MUT
				| ROUTE_FLAG_PRECHECK_SIGNER
				| ROUTE_FLAG_COMPACT_ALIAS
				| ROUTE_FLAG_REM_DISTINCT,
			..desc_a
		};
		let routes = [desc_a, desc_b];

		assert!(!__table_has_compact(&[desc_a]));
		assert!(__table_has_compact(&routes));
		assert!(!__table_has_signer(&[desc_a]));
		assert!(__table_has_signer(&routes));

		// Contiguous lookup: hit, below-base wraparound, above-len.
		assert_eq!(
			__lookup_contiguous_route(10, 10, &routes).unwrap().mut_mask,
			1
		);
		assert_eq!(
			__lookup_contiguous_route(11, 10, &routes).unwrap().mut_mask,
			2
		);
		assert!(__lookup_contiguous_route(9, 10, &routes).is_none());
		assert!(__lookup_contiguous_route(12, 10, &routes).is_none());

		// Dense lookup: hit, ROUTE_INVALID gap, below-base wraparound, above-span, and bad index.
		let index = [0_u8, ROUTE_INVALID, 1_u8, 99_u8];
		assert_eq!(
			__lookup_dense_route(10, 10, &index, &routes)
				.unwrap()
				.mut_mask,
			1
		);
		assert!(__lookup_dense_route(11, 10, &index, &routes).is_none());
		assert_eq!(
			__lookup_dense_route(12, 10, &index, &routes)
				.unwrap()
				.mut_mask,
			2
		);
		assert!(__lookup_dense_route(13, 10, &index, &routes).is_none());
		assert!(__lookup_dense_route(9, 10, &index, &routes).is_none());
		assert!(__lookup_dense_route(14, 10, &index, &routes).is_none());

		// Sparse sorted binary search.
		let discs_sorted = [100_u64, 500_u64];
		assert_eq!(
			__lookup_sparse_sorted_route(100, &discs_sorted, &routes)
				.unwrap()
				.mut_mask,
			1
		);
		assert_eq!(
			__lookup_sparse_sorted_route(500, &discs_sorted, &routes)
				.unwrap()
				.mut_mask,
			2
		);
		assert!(__lookup_sparse_sorted_route(50, &discs_sorted, &routes).is_none());
		assert!(__lookup_sparse_sorted_route(250, &discs_sorted, &routes).is_none());
		assert!(__lookup_sparse_sorted_route(999, &discs_sorted, &routes).is_none());
		assert!(__lookup_sparse_sorted_route(100, &[], &[]).is_none());

		// Sparse unsorted linear scan.
		let discs_unsorted = [500_u64, 100_u64];
		assert_eq!(
			__lookup_sparse_unsorted_route(500, &discs_unsorted, &routes)
				.unwrap()
				.mut_mask,
			1
		);
		assert_eq!(
			__lookup_sparse_unsorted_route(100, &discs_unsorted, &routes)
				.unwrap()
				.mut_mask,
			2
		);
		assert!(__lookup_sparse_unsorted_route(7, &discs_unsorted, &routes).is_none());
	}

	#[test]
	fn table_dispatch_executors_cover_direct_legacy_slice_modes_and_errors() {
		#[repr(C)]
		struct RawAcc {
			header: RuntimeAccount,
			data: [u8; 8],
		}
		impl RawAcc {
			fn new(addr: Address, writable: bool, signer: bool) -> Self {
				Self {
					header: RuntimeAccount {
						borrow_state: pinocchio::account::NOT_BORROWED,
						is_signer: u8::from(signer),
						is_writable: u8::from(writable),
						executable: 0,
						padding: [0; 4],
						address: addr,
						owner: Address::default(),
						lamports: 0,
						data_len: 8,
					},
					data: [0; 8],
				}
			}

			fn view(&mut self) -> AccountView {
				// SAFETY: `RawAcc` is `repr(C)` with 8 bytes of data.
				unsafe { AccountView::new_unchecked(core::ptr::addr_of_mut!(self.header)) }
			}
		}

		// Build descriptor via `__table_route_desc` to cover all flag builders.
		struct CompactSignerAccounts<'a>(core::marker::PhantomData<&'a ()>);
		impl<'a> crate::ParseAccounts<'a> for CompactSignerAccounts<'a> {
			const ACCOUNT_BOUND: usize = 2;
			const ACCOUNT_LIMIT: usize = Self::UNBOUNDED;
			const ACCOUNT_MINIMUM: usize = 1;
			const ALIAS_LAYOUT: crate::__AliasLayout = crate::__AliasLayout {
				static_layout: true,
				mut_mask: [0b01, 0, 0, 0],
				signer_mask: [0b01, 0, 0, 0],
				optional_mask: [0; 4],
				unique_mask: [0; 4],
				remaining_mut_start: 1,
				remaining_mut_distinct: true,
			};

			fn parse_accounts(
				_cursor: &mut crate::AccountsCursor<'a>,
			) -> Result<Self, ProgramError> {
				Ok(Self(core::marker::PhantomData))
			}
		}
		impl<'a> crate::TryFromAccountInfos<'a> for CompactSignerAccounts<'a> {
			const __USES_DERIVED_ROUTE: bool = true;

			fn try_from_account_infos(
				_program_id: &Address,
				_accounts: &'a mut [AccountView],
			) -> Result<Self, ProgramError> {
				Ok(Self(core::marker::PhantomData))
			}
		}

		static DESC_COMPACT: DirectRouteDesc =
			__table_route_desc::<CompactSignerAccounts<'_>>(ok_table_handler, 3);
		let runtime_desc = __table_route_desc::<CompactSignerAccounts<'_>>(ok_table_handler, 3);
		assert_eq!(runtime_desc.mode, ROUTE_UNBOUNDED);
		assert_eq!(
			runtime_desc.flags,
			ROUTE_FLAG_PRECHECK_MUT
				| ROUTE_FLAG_PRECHECK_SIGNER
				| ROUTE_FLAG_COMPACT_ALIAS
				| ROUTE_FLAG_REM_DISTINCT
		);
		// Exercise test struct's trait methods for full patch coverage.
		let mut empty_check: [AccountView; 0] = [];
		assert!(
			<CompactSignerAccounts<'_> as crate::TryFromAccountInfos>::try_from_account_infos(
				&PROGRAM_ID,
				&mut empty_check,
			)
			.is_ok()
		);
		assert!(
			<CompactSignerAccounts<'_> as crate::ParseAccounts>::parse_accounts(
				&mut crate::AccountsCursor::new(PROGRAM_ID, &mut empty_check),
			)
			.is_ok()
		);
		struct NonStaticAcc<'a>(core::marker::PhantomData<&'a ()>);
		impl<'a> crate::ParseAccounts<'a> for NonStaticAcc<'a> {
			fn parse_accounts(
				_cursor: &mut crate::AccountsCursor<'a>,
			) -> Result<Self, ProgramError> {
				Ok(Self(core::marker::PhantomData))
			}
		}
		impl<'a> crate::TryFromAccountInfos<'a> for NonStaticAcc<'a> {
			fn try_from_account_infos(
				_program_id: &Address,
				_accounts: &'a mut [AccountView],
			) -> Result<Self, ProgramError> {
				Ok(Self(core::marker::PhantomData))
			}
		}
		let non_static_desc = __table_route_desc::<NonStaticAcc<'_>>(ok_table_handler, 4);
		assert_eq!(non_static_desc.flags, 0);
		assert!(
			<NonStaticAcc<'_> as crate::TryFromAccountInfos>::try_from_account_infos(
				&PROGRAM_ID,
				&mut empty_check,
			)
			.is_ok()
		);
		assert!(
			<NonStaticAcc<'_> as crate::ParseAccounts>::parse_accounts(
				&mut crate::AccountsCursor::new(PROGRAM_ID, &mut empty_check),
			)
			.is_ok()
		);

		static DESC_EXACT_SIMPLE: DirectRouteDesc = DirectRouteDesc {
			handler: ok_table_handler,
			mut_mask: 0b11,
			signer_mask: 0b01,
			opt_mask: 0,
			unique_mask: 0,
			min_accounts: 2,
			max_accounts: 2,
			mode: ROUTE_EXACT,
			flags: ROUTE_FLAG_PRECHECK_MUT | ROUTE_FLAG_PRECHECK_SIGNER,
			rem_mut_start: ROUTE_NO_REMAINING_MUT,
		};
		static DESC_BOUNDED_OPT: DirectRouteDesc = DirectRouteDesc {
			handler: ok_table_handler,
			mut_mask: 0,
			signer_mask: 0b10,
			opt_mask: 0b10,
			unique_mask: 0,
			min_accounts: 1,
			max_accounts: 2,
			mode: ROUTE_BOUNDED,
			flags: ROUTE_FLAG_PRECHECK_MUT | ROUTE_FLAG_PRECHECK_SIGNER,
			rem_mut_start: ROUTE_NO_REMAINING_MUT,
		};
		static DESC_NON_STATIC: DirectRouteDesc = DirectRouteDesc {
			handler: ok_table_handler,
			mut_mask: 0,
			signer_mask: 0,
			opt_mask: 0,
			unique_mask: 0,
			min_accounts: 0,
			max_accounts: 2,
			mode: ROUTE_UNBOUNDED,
			flags: 0,
			rem_mut_start: ROUTE_NO_REMAINING_MUT,
		};

		let mut a1 = RawAcc::new(Address::new_from_array([1; 32]), true, true);
		let mut a2 = RawAcc::new(Address::new_from_array([2; 32]), true, false);
		let mut a3 = RawAcc::new(Address::new_from_array([3; 32]), false, false);
		let mut filler = RawAcc::new(PROGRAM_ID, false, false);

		// Slice table: exact ok, too few, too many.
		let mut two_ok = [a1.view(), a2.view()];
		assert_eq!(
			__dispatch_slice_table::<false, true>(
				&PROGRAM_ID,
				&mut two_ok,
				&[0],
				&DESC_EXACT_SIMPLE
			),
			Ok(())
		);
		assert_eq!(SEEN_ACCOUNTS.get(), 2);

		// Out-of-order descending addresses trigger exact pairwise fallback and succeed.
		let mut two_desc = [a2.view(), a1.view()];
		let mut a1_s = RawAcc::new(Address::new_from_array([1; 32]), true, true);
		let mut a2_s = RawAcc::new(Address::new_from_array([2; 32]), true, true);
		let mut desc_pair = [a2_s.view(), a1_s.view()];
		assert_eq!(
			__dispatch_slice_table::<false, true>(
				&PROGRAM_ID,
				&mut desc_pair,
				&[0],
				&DESC_EXACT_SIMPLE
			),
			Ok(())
		);
		// Missing signature on slot 0 (a2 is not signer).
		assert_eq!(
			__dispatch_slice_table::<false, true>(
				&PROGRAM_ID,
				&mut two_desc,
				&[0],
				&DESC_EXACT_SIMPLE
			),
			Err(ProgramError::MissingRequiredSignature)
		);

		let mut one_short = [a1.view()];
		assert_eq!(
			__dispatch_slice_table::<false, true>(
				&PROGRAM_ID,
				&mut one_short,
				&[0],
				&DESC_EXACT_SIMPLE
			),
			Err(ProgramError::NotEnoughAccountKeys)
		);
		let mut three_long = [a1.view(), a2.view(), a3.view()];
		assert_eq!(
			__dispatch_slice_table::<false, true>(
				&PROGRAM_ID,
				&mut three_long,
				&[0],
				&DESC_EXACT_SIMPLE
			),
			Err(PinaProgramError::TooManyAccountKeys.into())
		);

		// Duplicate mutable in exact route -> DuplicateMutableAccount.
		let mut dup_mut = [a1.view(), a1.view()];
		assert_eq!(
			__dispatch_slice_table::<false, true>(
				&PROGRAM_ID,
				&mut dup_mut,
				&[0],
				&DESC_EXACT_SIMPLE
			),
			Err(PinaProgramError::DuplicateMutableAccount.into())
		);
		// Non-writable mutable slot -> InvalidAccountData.
		let mut ro_mut = [a1.view(), a3.view()];
		assert_eq!(
			__dispatch_slice_table::<false, true>(
				&PROGRAM_ID,
				&mut ro_mut,
				&[0],
				&DESC_EXACT_SIMPLE
			),
			Err(ProgramError::InvalidAccountData)
		);
		// Same simple-mut cold fallback when HAS_COMPACT == true reuses compact validator.
		assert_eq!(
			__dispatch_slice_table::<true, true>(
				&PROGRAM_ID,
				&mut desc_pair,
				&[0],
				&DESC_EXACT_SIMPLE
			),
			Ok(())
		);
		assert_eq!(
			__dispatch_slice_table::<true, true>(
				&PROGRAM_ID,
				&mut ro_mut,
				&[0],
				&DESC_EXACT_SIMPLE
			),
			Err(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			__dispatch_slice_table::<true, true>(
				&PROGRAM_ID,
				&mut dup_mut,
				&[0],
				&DESC_EXACT_SIMPLE
			),
			Err(PinaProgramError::DuplicateMutableAccount.into())
		);

		// Bounded mode: too few, too many, absent optional signer (1 acct), omitted filler signer (2 accts), missing present optional signer.
		let mut empty: [AccountView; 0] = [];
		assert_eq!(
			__dispatch_slice_table::<false, true>(&PROGRAM_ID, &mut empty, &[0], &DESC_BOUNDED_OPT),
			Err(ProgramError::NotEnoughAccountKeys)
		);
		let mut three_bounded = [a1.view(), a2.view(), a3.view()];
		assert_eq!(
			__dispatch_slice_table::<false, true>(
				&PROGRAM_ID,
				&mut three_bounded,
				&[0],
				&DESC_BOUNDED_OPT
			),
			Err(PinaProgramError::TooManyAccountKeys.into())
		);
		let mut one_bounded = [a3.view()];
		assert_eq!(
			__dispatch_slice_table::<false, true>(
				&PROGRAM_ID,
				&mut one_bounded,
				&[0],
				&DESC_BOUNDED_OPT
			),
			Ok(())
		);
		let mut two_filler = [a3.view(), filler.view()];
		assert_eq!(
			__dispatch_slice_table::<false, true>(
				&PROGRAM_ID,
				&mut two_filler,
				&[0],
				&DESC_BOUNDED_OPT
			),
			Ok(())
		);
		let mut two_bad_opt_signer = [a3.view(), a2.view()];
		assert_eq!(
			__dispatch_slice_table::<false, true>(
				&PROGRAM_ID,
				&mut two_bad_opt_signer,
				&[0],
				&DESC_BOUNDED_OPT
			),
			Err(ProgramError::MissingRequiredSignature)
		);

		// Compact + unbounded mode: too few, ok, not writable, duplicate mutable, untruncated slice.
		assert_eq!(
			__dispatch_slice_table::<true, true>(&PROGRAM_ID, &mut empty, &[0], &DESC_COMPACT),
			Err(ProgramError::NotEnoughAccountKeys)
		);
		let mut compact_ok = [a1.view(), a2.view(), a1_s.view(), a2_s.view()];
		assert_eq!(
			__dispatch_slice_table::<true, true>(&PROGRAM_ID, &mut compact_ok, &[0], &DESC_COMPACT),
			Ok(())
		);
		assert_eq!(SEEN_ACCOUNTS.get(), 4);
		let mut compact_ro = [a1.view(), a3.view()];
		assert_eq!(
			__dispatch_slice_table::<true, true>(&PROGRAM_ID, &mut compact_ro, &[0], &DESC_COMPACT),
			Err(ProgramError::InvalidAccountData)
		);
		let mut compact_dup = [a1.view(), a2.view(), a2.view()];
		assert_eq!(
			__dispatch_slice_table::<true, true>(
				&PROGRAM_ID,
				&mut compact_dup,
				&[0],
				&DESC_COMPACT
			),
			Err(PinaProgramError::DuplicateMutableAccount.into())
		);

		// Non-static descriptor skips precheck and passes slice straight through.
		let mut non_static_slice = [a3.view()];
		assert_eq!(
			__dispatch_slice_table::<false, false>(
				&PROGRAM_ID,
				&mut non_static_slice,
				&[0],
				&DESC_NON_STATIC
			),
			Ok(())
		);

		// SIMD-0449 `__dispatch_direct_table` including unbounded truncation to `max_accounts`.
		let (mut direct_buf, ix_offset, ..) = serialize_direct(
			&[
				Slot::WritableAccount {
					address: 1,
					data_len: 4,
				},
				Slot::WritableAccount {
					address: 2,
					data_len: 4,
				},
				Slot::WritableAccount {
					address: 3,
					data_len: 4,
				},
				Slot::WritableAccount {
					address: 4,
					data_len: 4,
				},
			],
			&[0],
		);
		// SAFETY: `direct_buf` is a complete SIMD-0449 buffer from `serialize_direct`.
		let direct_status = unsafe {
			let base = direct_buf.as_mut_ptr().cast::<u8>();
			let ix_ptr = base.add(ix_offset);
			__dispatch_direct_table::<false, false>(
				DirectMigrateInput {
					input: base,
					instruction_data: ix_ptr,
					_marker: PhantomData,
				},
				&DESC_NON_STATIC,
			)
		};
		assert_eq!(direct_status, pinocchio::SUCCESS);
		assert_eq!(SEEN_ACCOUNTS.get(), 2);

		// Fail-closed guard: calling an executor with `HAS_COMPACT = false` on a compact
		// route or `HAS_SIGNER = false` on a signer route must reject instead of skipping checks.
		let mut fail_closed_compact = [a1.view(), a2.view()];
		assert_eq!(
			__dispatch_slice_table::<false, true>(
				&PROGRAM_ID,
				&mut fail_closed_compact,
				&[0],
				&DESC_COMPACT
			),
			Err(ProgramError::InvalidAccountData)
		);
		let mut fail_closed_signer = [a1.view(), a2.view()];
		assert_eq!(
			__dispatch_slice_table::<false, false>(
				&PROGRAM_ID,
				&mut fail_closed_signer,
				&[0],
				&DESC_EXACT_SIMPLE
			),
			Err(ProgramError::MissingRequiredSignature)
		);

		// Every single field of `TableDispatchContext::verified_matches` must reject mismatch.
		let base_plan = crate::traits::TablePrecheckPlan {
			precheck_mut: true,
			precheck_signer: true,
			compact_alias: false,
			rem_distinct: false,
			mut_mask: DESC_EXACT_SIMPLE.mut_mask,
			signer_mask: DESC_EXACT_SIMPLE.signer_mask,
			opt_mask: DESC_EXACT_SIMPLE.opt_mask,
			unique_mask: DESC_EXACT_SIMPLE.unique_mask,
			rem_mut_start: DESC_EXACT_SIMPLE.rem_mut_start,
			min_accounts: DESC_EXACT_SIMPLE.min_accounts,
			max_accounts: DESC_EXACT_SIMPLE.max_accounts,
			mode: DESC_EXACT_SIMPLE.mode,
		};
		let mut match_accounts: [AccountView; 0] = [];
		let ctx_full = TableDispatchContext::new(
			&PROGRAM_ID,
			&mut match_accounts,
			&[],
			&DESC_EXACT_SIMPLE,
			base_plan.flags(),
		);
		assert!(ctx_full.verified_matches(&base_plan));
		let mut bad_flags = base_plan;
		bad_flags.compact_alias = true;
		assert!(!ctx_full.verified_matches(&bad_flags));
		let mut bad_mut = base_plan;
		bad_mut.mut_mask ^= 1;
		assert!(!ctx_full.verified_matches(&bad_mut));
		let mut bad_signer = base_plan;
		bad_signer.signer_mask ^= 1;
		assert!(!ctx_full.verified_matches(&bad_signer));
		let mut bad_opt = base_plan;
		bad_opt.opt_mask ^= 1;
		assert!(!ctx_full.verified_matches(&bad_opt));
		let mut bad_unique = base_plan;
		bad_unique.unique_mask ^= 1;
		assert!(!ctx_full.verified_matches(&bad_unique));
		let mut bad_min = base_plan;
		bad_min.min_accounts += 1;
		assert!(!ctx_full.verified_matches(&bad_min));
		let mut bad_max = base_plan;
		bad_max.max_accounts += 1;
		assert!(!ctx_full.verified_matches(&bad_max));
		let mut bad_mode = base_plan;
		bad_mode.mode = ROUTE_BOUNDED;
		assert!(!ctx_full.verified_matches(&bad_mode));
		let mut bad_rem = base_plan;
		bad_rem.rem_mut_start = 0;
		assert!(!ctx_full.verified_matches(&bad_rem));

		// Legacy `__dispatch_legacy_table`: zero-dup simple/compact fast paths,
		// duplicate fallback paths, and forward-duplicate error path.
		static DESC_EXACT_SIMPLE_NO_SIGNER: DirectRouteDesc = DirectRouteDesc {
			handler: ok_table_handler,
			mut_mask: 0b11,
			signer_mask: 0,
			opt_mask: 0,
			unique_mask: 0,
			min_accounts: 2,
			max_accounts: 2,
			mode: ROUTE_EXACT,
			flags: ROUTE_FLAG_PRECHECK_MUT | ROUTE_FLAG_PRECHECK_SIGNER,
			rem_mut_start: ROUTE_NO_REMAINING_MUT,
		};
		static DESC_COMPACT_NO_SIGNER: DirectRouteDesc = DirectRouteDesc {
			handler: ok_table_handler,
			mut_mask: 0b01,
			signer_mask: 0,
			opt_mask: 0,
			unique_mask: 0,
			min_accounts: 1,
			max_accounts: 3,
			mode: ROUTE_UNBOUNDED,
			flags: ROUTE_FLAG_PRECHECK_MUT | ROUTE_FLAG_COMPACT_ALIAS | ROUTE_FLAG_REM_DISTINCT,
			rem_mut_start: 1,
		};
		let mut legacy_ok = serialize(
			&[
				Slot::WritableAccount {
					address: 1,
					data_len: 4,
				},
				Slot::WritableAccount {
					address: 2,
					data_len: 4,
				},
			],
			&[0],
		);
		assert_eq!(
			__dispatch_legacy_table::<4, false, false>(
				EntrypointInput::from_raw_for_test(legacy_ok.as_mut_ptr().cast()),
				&PROGRAM_ID,
				&[0],
				&DESC_EXACT_SIMPLE_NO_SIGNER,
			),
			pinocchio::SUCCESS
		);

		let mut legacy_simple_ro = serialize(
			&[
				Slot::WritableAccount {
					address: 1,
					data_len: 4,
				},
				Slot::Account {
					address: 2,
					data_len: 4,
				},
			],
			&[0],
		);
		assert_eq!(
			__dispatch_legacy_table::<4, false, false>(
				EntrypointInput::from_raw_for_test(legacy_simple_ro.as_mut_ptr().cast()),
				&PROGRAM_ID,
				&[0],
				&DESC_EXACT_SIMPLE_NO_SIGNER,
			),
			builtin_program_error_to_u64(ProgramError::InvalidAccountData)
		);

		let mut legacy_simple_dup = serialize(
			&[
				Slot::WritableAccount {
					address: 1,
					data_len: 4,
				},
				Slot::Duplicate(0),
			],
			&[0],
		);
		assert_eq!(
			__dispatch_legacy_table::<4, false, false>(
				EntrypointInput::from_raw_for_test(legacy_simple_dup.as_mut_ptr().cast()),
				&PROGRAM_ID,
				&[0],
				&DESC_EXACT_SIMPLE_NO_SIGNER,
			),
			u64::from(PinaProgramError::DuplicateMutableAccount as u32)
		);

		let mut legacy_compact_ok = serialize(
			&[
				Slot::WritableAccount {
					address: 1,
					data_len: 4,
				},
				Slot::WritableAccount {
					address: 2,
					data_len: 4,
				},
			],
			&[0],
		);
		assert_eq!(
			__dispatch_legacy_table::<4, true, false>(
				EntrypointInput::from_raw_for_test(legacy_compact_ok.as_mut_ptr().cast()),
				&PROGRAM_ID,
				&[0],
				&DESC_COMPACT_NO_SIGNER,
			),
			pinocchio::SUCCESS
		);

		let mut legacy_compact_ro = serialize(
			&[
				Slot::WritableAccount {
					address: 1,
					data_len: 4,
				},
				Slot::Account {
					address: 2,
					data_len: 4,
				},
			],
			&[0],
		);
		assert_eq!(
			__dispatch_legacy_table::<4, true, false>(
				EntrypointInput::from_raw_for_test(legacy_compact_ro.as_mut_ptr().cast()),
				&PROGRAM_ID,
				&[0],
				&DESC_COMPACT_NO_SIGNER,
			),
			builtin_program_error_to_u64(ProgramError::InvalidAccountData)
		);

		// Compact route with unique_mask requires DUP_ANY_MASK (even readonly dups trigger fallback).
		static DESC_COMPACT_UNIQUE: DirectRouteDesc = DirectRouteDesc {
			handler: ok_table_handler,
			mut_mask: 0b010,
			signer_mask: 0,
			opt_mask: 0b010,
			unique_mask: 0b001,
			min_accounts: 2,
			max_accounts: 3,
			mode: ROUTE_BOUNDED,
			flags: ROUTE_FLAG_PRECHECK_MUT | ROUTE_FLAG_COMPACT_ALIAS,
			rem_mut_start: ROUTE_NO_REMAINING_MUT,
		};
		static DESC_COMPACT_UNIQUE_RO_DUP: DirectRouteDesc = DirectRouteDesc {
			handler: ok_table_handler,
			mut_mask: 0,
			signer_mask: 0,
			opt_mask: 0,
			unique_mask: 0b001,
			min_accounts: 2,
			max_accounts: 2,
			mode: ROUTE_EXACT,
			flags: ROUTE_FLAG_PRECHECK_MUT | ROUTE_FLAG_COMPACT_ALIAS,
			rem_mut_start: ROUTE_NO_REMAINING_MUT,
		};
		let mut legacy_unique_dup = serialize(
			&[
				Slot::Account {
					address: 1,
					data_len: 4,
				},
				Slot::Duplicate(0),
			],
			&[0],
		);
		assert_eq!(
			__dispatch_legacy_table::<4, true, false>(
				EntrypointInput::from_raw_for_test(legacy_unique_dup.as_mut_ptr().cast()),
				&PROGRAM_ID,
				&[0],
				&DESC_COMPACT_UNIQUE,
			),
			builtin_program_error_to_u64(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			__dispatch_legacy_table::<4, true, false>(
				EntrypointInput::from_raw_for_test(legacy_unique_dup.as_mut_ptr().cast()),
				&PROGRAM_ID,
				&[0],
				&DESC_COMPACT_UNIQUE_RO_DUP,
			),
			u64::from(PinaProgramError::DuplicateMutableAccount as u32)
		);
		let mut legacy_unique_ok = serialize(
			&[
				Slot::Account {
					address: 1,
					data_len: 4,
				},
				Slot::WritableAccount {
					address: 2,
					data_len: 4,
				},
			],
			&[0],
		);
		assert_eq!(
			__dispatch_legacy_table::<4, true, false>(
				EntrypointInput::from_raw_for_test(legacy_unique_ok.as_mut_ptr().cast()),
				&PROGRAM_ID,
				&[0],
				&DESC_COMPACT_UNIQUE,
			),
			pinocchio::SUCCESS
		);

		// Direct unit coverage for `validate_compact_writable_only` and `validate_simple_writable_only`.
		let opt_views = [a3.view(), filler.view()];
		assert_eq!(
			validate_compact_writable_only(
				&PROGRAM_ID,
				&opt_views,
				0b10,
				0b10,
				ROUTE_NO_REMAINING_MUT
			),
			pinocchio::SUCCESS
		);
		let ro_opt_views = [a3.view(), a3.view()];
		assert_eq!(
			validate_compact_writable_only(
				&PROGRAM_ID,
				&ro_opt_views,
				0b10,
				0b10,
				ROUTE_NO_REMAINING_MUT
			),
			builtin_program_error_to_u64(ProgramError::InvalidAccountData)
		);
		let short_mut = [a1.view()];
		assert_eq!(
			validate_simple_writable_only(&short_mut, 0b111),
			pinocchio::SUCCESS
		);

		let mut legacy_bad_dup = serialize(&[Slot::Duplicate(1)], &[0]);
		assert_eq!(
			__dispatch_legacy_table::<4, false, false>(
				EntrypointInput::from_raw_for_test(legacy_bad_dup.as_mut_ptr().cast()),
				&PROGRAM_ID,
				&[0],
				&DESC_NON_STATIC,
			),
			builtin_program_error_to_u64(ProgramError::InvalidAccountData)
		);
	}
}
