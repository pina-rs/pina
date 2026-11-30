//! The runtime half of [`crate::nostd_entrypoint!`],
//! [`crate::nostd_entrypoint_alloc!`], and [`crate::dispatch_entrypoint!`].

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
	) -> Result<RouteAccounts<'_>, u64> {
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
			let (accounts, dup_flags) =
				parse_exact_accounts_with_mut::<SLOTS, SHARED, MUT_MASK>(self.input, slots)?;

			Ok(RouteAccounts {
				accounts: accounts.as_mut_slice(),
				dup_flags,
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
		// SAFETY: `self` holds the loader's input and has not been walked.
		unsafe { parse_leading_accounts::<MAX_ACCOUNTS, SHARED>(self.input, slots) }
			.map(|(accounts, _)| accounts)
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
}
