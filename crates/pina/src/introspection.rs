//! Instruction introspection helpers for reading the Instructions sysvar.
//!
//! These utilities enable on-chain programs to inspect the transaction-level
//! instruction list. Common use cases include:
//!
//! - **Top-level authorization via [`InstructionsView`]** — open the
//!   Instructions sysvar with [`InstructionsView::try_from_account`] or
//!   [`InstructionsView::try_from_readonly`], which enforce top-level execution
//!   (`stack_height == 1`, via [`assert_top_level_instruction`]) by default so
//!   CPI callers (including self-CPIs) cannot spoof companion verifier
//!   instructions.
//! - **Program checks** — verify the transaction-level instruction at the
//!   current or preceding index targets the expected program.
//! - **Sandwich detection** — check whether a specific program appears before or
//!   after the current instruction in the transaction.
//! - **Companion verifier & post-quantum transaction digests** — borrow
//!   arbitrarily indexed instructions zero-copy and hash the full Instructions
//!   sysvar while excluding a signature byte range with a single `sol_sha256`
//!   call.
//!
//! Prefer [`InstructionsView`] for authorization checks; use
//! [`InstructionsView::try_from_account_allowing_cpi`] or
//! [`InstructionsView::try_from_readonly_allowing_cpi`] only for explicit
//! non-authorization telemetry inside a CPI. The standalone free functions
//! accept `&AccountView` (and validate the Instructions sysvar address before
//! reading data); pair them with [`assert_top_level_instruction`] whenever
//! trusting sysvar entries for authorization.

use pinocchio::AccountView;
use pinocchio::Address;
use pinocchio::account::Ref;
use pinocchio::error::ProgramError;
pub use pinocchio::sysvars::instructions::INSTRUCTIONS_ID;
use pinocchio::sysvars::instructions::Instructions;
pub use pinocchio::sysvars::instructions::IntrospectedInstruction;
pub use pinocchio::sysvars::instructions::IntrospectedInstructionAccount;

use crate::ProgramResult;

/// Verifies the transaction-level instruction at the current index targets the
/// expected program.
///
/// The Instructions sysvar does not expose CPI stack height. A self-CPI has the
/// same program ID as its transaction-level parent, so this check must not be
/// used as a no-CPI or flash-loan guard. Prefer
/// [`InstructionsView::try_from_account`] (or
/// [`InstructionsView::try_from_readonly`]), or pair this helper with
/// [`assert_top_level_instruction`], whenever rejecting CPI callers.
///
/// # Arguments
///
/// * `instructions_account` - The Instructions sysvar account.
/// * `program_id` - The expected program ID of the current instruction (i.e.
///   the program performing the check).
///
/// # Errors
///
/// Returns `ProgramError::UnsupportedSysvar` if the account address does not
/// match the Instructions sysvar ID.
///
/// Returns `ProgramError::InvalidInstructionData` if the current instruction
/// index is out of bounds.
///
/// Returns `ProgramError::InvalidAccountData` if the program ID at the
/// current transaction-level instruction index does not match the provided
/// `program_id` (for example, when invoked via CPI from another program; note
/// that a self-CPI shares the parent's program ID, so use
/// [`InstructionsView::try_from_account`] or [`assert_top_level_instruction`]
/// to reject CPI callers).
///
/// # Example
///
/// ```ignore
/// use pina::introspection::assert_current_instruction_program_id;
///
/// fn process(accounts: &mut [AccountView], program_id: &Address) -> ProgramResult {
///     let instructions_account = &accounts[0];
///     assert_current_instruction_program_id(instructions_account, program_id)?;
///     // ... rest of the instruction logic
///     Ok(())
/// }
/// ```
pub fn assert_current_instruction_program_id(
	instructions_account: &AccountView,
	program_id: &Address,
) -> ProgramResult {
	let instructions = Instructions::try_from(instructions_account)?;
	let current_index = instructions.load_current_index();
	let current_ix = instructions.load_instruction_at(current_index as usize)?;

	if current_ix.get_program_id() != program_id {
		return Err(ProgramError::InvalidAccountData);
	}

	Ok(())
}

/// Returns the total number of instructions in the transaction.
///
/// # Arguments
///
/// * `instructions_account` - The Instructions sysvar account.
///
/// # Errors
///
/// Returns `ProgramError::UnsupportedSysvar` if the account address does not
/// match the Instructions sysvar ID.
///
/// # Example
///
/// ```ignore
/// use pina::introspection::get_instruction_count;
///
/// fn process(accounts: &mut [AccountView]) -> ProgramResult {
///     let instructions_account = &accounts[0];
///     let count = get_instruction_count(instructions_account)?;
///     // e.g. reject transactions with too many instructions
///     if count > 5 {
///         return Err(ProgramError::InvalidInstructionData);
///     }
///     Ok(())
/// }
/// ```
pub fn get_instruction_count(instructions_account: &AccountView) -> Result<u16, ProgramError> {
	let instructions = Instructions::try_from(instructions_account)?;
	Ok(instructions.num_instructions() as u16)
}

/// Returns the index of the currently executing instruction.
///
/// # Arguments
///
/// * `instructions_account` - The Instructions sysvar account.
///
/// # Errors
///
/// Returns `ProgramError::UnsupportedSysvar` if the account address does not
/// match the Instructions sysvar ID.
///
/// # Example
///
/// ```ignore
/// use pina::introspection::get_current_instruction_index;
///
/// fn process(accounts: &mut [AccountView]) -> ProgramResult {
///     let instructions_account = &accounts[0];
///     let index = get_current_instruction_index(instructions_account)?;
///     // e.g. ensure this is the first instruction in the transaction
///     if index != 0 {
///         return Err(ProgramError::InvalidInstructionData);
///     }
///     Ok(())
/// }
/// ```
pub fn get_current_instruction_index(
	instructions_account: &AccountView,
) -> Result<u16, ProgramError> {
	let instructions = Instructions::try_from(instructions_account)?;
	Ok(instructions.load_current_index())
}

/// Checks if any instruction before the current one targets the given program.
///
/// This is useful for detecting whether a specific program (e.g. a DEX or
/// lending protocol) has already executed an instruction earlier in the
/// transaction.
///
/// # Arguments
///
/// * `instructions_account` - The Instructions sysvar account.
/// * `program_id` - The program ID to search for.
///
/// # Errors
///
/// Returns `ProgramError::UnsupportedSysvar` if the account address does not
/// match the Instructions sysvar ID.
///
/// Returns `ProgramError::InvalidInstructionData` if any instruction index
/// is out of bounds (should not happen for well-formed sysvar data).
///
/// # Example
///
/// ```ignore
/// use pina::introspection::has_instruction_before;
///
/// fn process(
///     accounts: &mut [AccountView],
///     suspect_program: &Address,
/// ) -> ProgramResult {
///     let instructions_account = &accounts[0];
///     if has_instruction_before(instructions_account, suspect_program)? {
///         // Another instruction targeting `suspect_program` was already
///         // executed in this transaction before us.
///         return Err(ProgramError::InvalidInstructionData);
///     }
///     Ok(())
/// }
/// ```
pub fn has_instruction_before(
	instructions_account: &AccountView,
	program_id: &Address,
) -> Result<bool, ProgramError> {
	let instructions = Instructions::try_from(instructions_account)?;
	let current_index = instructions.load_current_index() as usize;

	for i in 0..current_index {
		let ix = instructions.load_instruction_at(i)?;

		if ix.get_program_id() == program_id {
			return Ok(true);
		}
	}

	Ok(false)
}

/// Checks if any instruction after the current one targets the given program.
///
/// This is useful for detecting whether a specific program is scheduled to
/// execute later in the same transaction (e.g. to detect sandwich attacks or
/// ensure a repayment instruction follows a borrow).
///
/// # Arguments
///
/// * `instructions_account` - The Instructions sysvar account.
/// * `program_id` - The program ID to search for.
///
/// # Errors
///
/// Returns `ProgramError::UnsupportedSysvar` if the account address does not
/// match the Instructions sysvar ID.
///
/// Returns `ProgramError::InvalidInstructionData` if any instruction index
/// is out of bounds (should not happen for well-formed sysvar data).
///
/// # Example
///
/// ```ignore
/// use pina::introspection::has_instruction_after;
///
/// fn process(
///     accounts: &mut [AccountView],
///     repay_program: &Address,
/// ) -> ProgramResult {
///     let instructions_account = &accounts[0];
///     if !has_instruction_after(instructions_account, repay_program)? {
///         // No repayment instruction follows — reject the borrow.
///         return Err(ProgramError::InvalidInstructionData);
///     }
///     Ok(())
/// }
/// ```
pub fn has_instruction_after(
	instructions_account: &AccountView,
	program_id: &Address,
) -> Result<bool, ProgramError> {
	let instructions = Instructions::try_from(instructions_account)?;
	let current_index = instructions.load_current_index() as usize;
	let total = instructions.num_instructions();

	for i in (current_index + 1)..total {
		let ix = instructions.load_instruction_at(i)?;
		if ix.get_program_id() == program_id {
			return Ok(true);
		}
	}

	Ok(false)
}

/// The runtime call-stack height of a top-level transaction instruction.
///
/// Direct transaction instructions execute at stack height `1`; the first CPI
/// executes at `2`, and deeper nested CPIs increment from there.
pub const TRANSACTION_LEVEL_STACK_HEIGHT: usize = 1;

#[cfg(all(test, not(any(target_os = "solana", target_arch = "bpf"))))]
static MOCK_STACK_HEIGHT: core::sync::atomic::AtomicUsize =
	core::sync::atomic::AtomicUsize::new(TRANSACTION_LEVEL_STACK_HEIGHT);

/// Returns the current Solana runtime call-stack height.
///
/// On SBF targets this invokes `sol_get_stack_height`. A return value of
/// [`TRANSACTION_LEVEL_STACK_HEIGHT`] (`1`) proves the current frame is a
/// top-level transaction instruction rather than a CPI (including a self-CPI).
///
/// On host targets, where no SBF runtime is active, this returns
/// [`TRANSACTION_LEVEL_STACK_HEIGHT`].
#[must_use]
#[inline]
pub fn get_stack_height() -> usize {
	#[cfg(any(target_os = "solana", target_arch = "bpf"))]
	{
		#[allow(unsafe_code)]
		// SAFETY: `sol_get_stack_height` is a pure read-only Solana runtime
		// syscall that takes no pointers and returns the current CPI stack depth.
		unsafe {
			pinocchio::syscalls::sol_get_stack_height() as usize
		}
	}

	#[cfg(all(test, not(any(target_os = "solana", target_arch = "bpf"))))]
	{
		MOCK_STACK_HEIGHT.load(core::sync::atomic::Ordering::Relaxed)
	}

	#[cfg(all(not(test), not(any(target_os = "solana", target_arch = "bpf"))))]
	{
		TRANSACTION_LEVEL_STACK_HEIGHT
	}
}

/// Returns `true` when the current instruction executes at top-level
/// transaction depth (`stack_height == 1`), rather than inside a CPI.
#[must_use]
#[inline]
pub fn is_top_level_instruction() -> bool {
	get_stack_height() == TRANSACTION_LEVEL_STACK_HEIGHT
}

/// Asserts that the current instruction executes at top-level transaction depth
/// rather than inside a cross-program invocation (including self-CPI).
///
/// Pair this guard with [`assert_current_instruction_program_id`] or any
/// Instructions-sysvar authorization check (such as companion precompile or
/// post-quantum verifier instructions) so a CPI frame cannot spoof top-level
/// instruction state.
///
/// # Errors
///
/// Returns `ProgramError::InvalidAccountData` when the current stack height is
/// greater than [`TRANSACTION_LEVEL_STACK_HEIGHT`].
#[inline]
pub fn assert_top_level_instruction() -> ProgramResult {
	if !is_top_level_instruction() {
		return Err(ProgramError::InvalidAccountData);
	}

	Ok(())
}

/// Zero-copy view over the Solana Instructions sysvar that enforces top-level
/// execution (`stack_height == 1`) by default.
///
/// Use [`Self::try_from_account`] (or [`Self::try_from_readonly`]) for every
/// authorization check against companion instructions (Ed25519, Secp256r1, or
/// post-quantum verifiers). Because the Instructions sysvar records only
/// transaction-level instructions and not CPI depth, checking stack height on
/// construction prevents nested or self-CPI callers from spoofing top-level
/// instructions.
///
/// Only use [`Self::try_from_account_allowing_cpi`] for non-authorization
/// telemetry when a handler intentionally runs under CPI.
pub struct InstructionsView<'a> {
	inner: Instructions<Ref<'a, [u8]>>,
}

impl<'a> InstructionsView<'a> {
	/// Enforce top-level transaction execution (`assert_top_level_instruction`)
	/// and open a zero-copy view over the Instructions sysvar account.
	///
	/// # Errors
	///
	/// - Returns `ProgramError::InvalidAccountData` if invoked inside a CPI.
	/// - Returns `ProgramError::UnsupportedSysvar` if `account` is not the
	///   Instructions sysvar.
	/// - Returns `ProgramError::AccountBorrowFailed` if `account` is mutably
	///   borrowed.
	#[inline]
	pub fn try_from_account(account: &'a AccountView) -> Result<Self, ProgramError> {
		assert_top_level_instruction()?;
		Self::try_from_account_allowing_cpi(account)
	}

	/// Enforce top-level transaction execution and open a view from a
	/// [`crate::ReadonlyAccount`] capability handle.
	#[inline]
	pub fn try_from_readonly(account: &crate::ReadonlyAccount<'a>) -> Result<Self, ProgramError> {
		Self::try_from_account(account.as_unchecked_account_view())
	}

	/// Explicit opt-in constructor that opens the Instructions sysvar without
	/// requiring top-level transaction execution.
	///
	/// Never use this constructor to authorize state mutations against
	/// companion instructions unless you separately enforce CPI depth.
	#[inline]
	pub fn try_from_account_allowing_cpi(account: &'a AccountView) -> Result<Self, ProgramError> {
		let inner = Instructions::try_from(account)?;

		Ok(Self { inner })
	}

	/// Explicit opt-in constructor accepting a [`crate::ReadonlyAccount`]
	/// without requiring top-level execution.
	#[inline]
	pub fn try_from_readonly_allowing_cpi(
		account: &crate::ReadonlyAccount<'a>,
	) -> Result<Self, ProgramError> {
		Self::try_from_account_allowing_cpi(account.as_unchecked_account_view())
	}

	/// Return the total number of top-level instructions in the transaction.
	#[inline]
	#[must_use]
	pub fn num_instructions(&self) -> usize {
		self.inner.num_instructions()
	}

	/// Return the index of the currently executing top-level instruction.
	#[inline]
	#[must_use]
	pub fn current_index(&self) -> u16 {
		self.inner.load_current_index()
	}

	/// Load the instruction at `index` zero-copy.
	#[inline]
	pub fn load_instruction_at(
		&self,
		index: usize,
	) -> Result<IntrospectedInstruction<'_>, ProgramError> {
		self.inner.load_instruction_at(index)
	}

	/// Load the currently executing top-level instruction zero-copy.
	#[inline]
	pub fn load_current_instruction(&self) -> Result<IntrospectedInstruction<'_>, ProgramError> {
		self.inner
			.load_instruction_at(usize::from(self.inner.load_current_index()))
	}

	/// Load the instruction immediately preceding the current instruction
	/// zero-copy.
	#[inline]
	pub fn load_preceding_instruction(&self) -> Result<IntrospectedInstruction<'_>, ProgramError> {
		let current_index = usize::from(self.inner.load_current_index());
		let preceding_index = current_index
			.checked_sub(1)
			.ok_or(ProgramError::InvalidInstructionData)?;
		self.inner.load_instruction_at(preceding_index)
	}

	/// Verify that the currently executing top-level instruction targets
	/// `program_id`.
	#[inline]
	pub fn assert_current_program_id(&self, program_id: &Address) -> ProgramResult {
		let current = self.load_current_instruction()?;
		if current.get_program_id() != program_id {
			return Err(ProgramError::InvalidAccountData);
		}

		Ok(())
	}

	/// Verify that the instruction immediately preceding the current
	/// instruction targets `expected_program_id`.
	#[inline]
	pub fn assert_preceding_program_id(&self, expected_program_id: &Address) -> ProgramResult {
		let preceding = self.load_preceding_instruction()?;
		if preceding.get_program_id() != expected_program_id {
			return Err(ProgramError::InvalidAccountData);
		}

		Ok(())
	}

	/// Return `true` when any earlier transaction instruction targets
	/// `program_id`.
	pub fn has_instruction_before(&self, program_id: &Address) -> Result<bool, ProgramError> {
		let current_index = usize::from(self.inner.load_current_index());
		for i in 0..current_index {
			if self.inner.load_instruction_at(i)?.get_program_id() == program_id {
				return Ok(true);
			}
		}

		Ok(false)
	}

	/// Return `true` when any later transaction instruction targets
	/// `program_id`.
	pub fn has_instruction_after(&self, program_id: &Address) -> Result<bool, ProgramError> {
		let current_index = usize::from(self.inner.load_current_index());
		let total = self.inner.num_instructions();
		for i in current_index.saturating_add(1)..total {
			if self.inner.load_instruction_at(i)?.get_program_id() == program_id {
				return Ok(true);
			}
		}

		Ok(false)
	}
}

/// Verifies that the instruction immediately preceding the current instruction
/// in the transaction targets `expected_program_id`.
///
/// Useful for verifying companion precompile or signature-verification
/// instructions (such as Ed25519, Secp256r1, or future post-quantum native
/// verifiers) immediately ahead of a state-mutating instruction. Always pair
/// with [`assert_top_level_instruction`] so a nested CPI cannot reuse a
/// parent instruction's index.
///
/// # Errors
///
/// - Returns `ProgramError::UnsupportedSysvar` if `instructions_account` is not
///   the Instructions sysvar.
/// - Returns `ProgramError::InvalidInstructionData` if the current instruction
///   is index `0` (there is no preceding instruction) or the sysvar is malformed.
/// - Returns `ProgramError::InvalidAccountData` if the immediately preceding
///   instruction targets a different program.
pub fn assert_preceding_instruction_program_id(
	instructions_account: &AccountView,
	expected_program_id: &Address,
) -> ProgramResult {
	let instructions = Instructions::try_from(instructions_account)?;
	let current_index = instructions.load_current_index() as usize;
	let Some(preceding_index) = current_index.checked_sub(1) else {
		return Err(ProgramError::InvalidInstructionData);
	};
	let preceding_ix = instructions.load_instruction_at(preceding_index)?;

	if preceding_ix.get_program_id() != expected_program_id {
		return Err(ProgramError::InvalidAccountData);
	}

	Ok(())
}

/// Borrows the instruction at `index` in the transaction zero-copy and passes
/// it to `inspect`.
///
/// The borrow guard stays scoped to this call so callers can inspect companion
/// precompile or signature-verification instructions (program ID, account
/// metas, and instruction data) without allocating or copying buffers. Always
/// pair with [`assert_top_level_instruction`] before trusting sysvar entries
/// for authorization.
///
/// # Errors
///
/// - Returns `ProgramError::UnsupportedSysvar` if `instructions_account` is not
///   the Instructions sysvar.
/// - Returns `ProgramError::InvalidInstructionData` if `index` is out of bounds.
/// - Propagates any error returned by `inspect`.
pub fn with_instruction_at<R>(
	instructions_account: &AccountView,
	index: usize,
	inspect: impl FnOnce(&IntrospectedInstruction<'_>) -> Result<R, ProgramError>,
) -> Result<R, ProgramError> {
	let instructions = Instructions::try_from(instructions_account)?;
	let instruction = instructions.load_instruction_at(index)?;
	inspect(&instruction)
}

/// Borrows the instruction immediately preceding the current instruction
/// zero-copy and passes it to `inspect`.
///
/// Always pair with [`assert_top_level_instruction`] before trusting companion
/// verifier instructions for authorization.
///
/// # Errors
///
/// - Returns `ProgramError::UnsupportedSysvar` if `instructions_account` is not
///   the Instructions sysvar.
/// - Returns `ProgramError::InvalidInstructionData` if the current instruction
///   is index `0` or the preceding index is out of bounds.
/// - Propagates any error returned by `inspect`.
pub fn with_preceding_instruction<R>(
	instructions_account: &AccountView,
	inspect: impl FnOnce(&IntrospectedInstruction<'_>) -> Result<R, ProgramError>,
) -> Result<R, ProgramError> {
	let instructions = Instructions::try_from(instructions_account)?;
	let current_index = instructions.load_current_index() as usize;
	let preceding_index = current_index
		.checked_sub(1)
		.ok_or(ProgramError::InvalidInstructionData)?;
	let instruction = instructions.load_instruction_at(preceding_index)?;
	inspect(&instruction)
}

/// Returns the program ID of the transaction-level instruction at `index`.
///
/// # Errors
///
/// - Returns `ProgramError::UnsupportedSysvar` if `instructions_account` is not
///   the Instructions sysvar.
/// - Returns `ProgramError::InvalidInstructionData` if `index` is out of bounds.
pub fn get_instruction_program_id(
	instructions_account: &AccountView,
	index: usize,
) -> Result<Address, ProgramError> {
	with_instruction_at(instructions_account, index, |ix| Ok(*ix.get_program_id()))
}

/// Returns the program ID of the instruction immediately preceding the current
/// instruction.
///
/// # Errors
///
/// - Returns `ProgramError::UnsupportedSysvar` if `instructions_account` is not
///   the Instructions sysvar.
/// - Returns `ProgramError::InvalidInstructionData` if the current instruction
///   is index `0` or the preceding index is out of bounds.
pub fn get_preceding_instruction_program_id(
	instructions_account: &AccountView,
) -> Result<Address, ProgramError> {
	with_preceding_instruction(instructions_account, |ix| Ok(*ix.get_program_id()))
}

/// Computes `SHA-256(bytes[..excluded_offset] || bytes[excluded_offset + excluded_len..])`
/// in a single syscall with zero allocations or copies.
///
/// This is useful for signing a serialized buffer (such as the Instructions
/// sysvar or an instruction payload) while omitting an embedded post-quantum
/// signature slice from the signed preimage.
///
/// # Errors
///
/// Returns `ProgramError::InvalidInstructionData` if `excluded_offset +
/// excluded_len` overflows or extends past `bytes.len()`.
pub fn hash_bytes_excluding(
	bytes: &[u8],
	excluded_offset: usize,
	excluded_len: usize,
) -> Result<[u8; 32], ProgramError> {
	let excluded_end = excluded_offset
		.checked_add(excluded_len)
		.ok_or(ProgramError::InvalidInstructionData)?;
	let prefix = bytes
		.get(..excluded_offset)
		.ok_or(ProgramError::InvalidInstructionData)?;
	let suffix = bytes
		.get(excluded_end..)
		.ok_or(ProgramError::InvalidInstructionData)?;
	Ok(solana_sha256_hasher::hashv(&[prefix, suffix]).to_bytes())
}

fn borrow_sysvar_data(instructions_account: &AccountView) -> Result<Ref<'_, [u8]>, ProgramError> {
	if instructions_account.address() != &INSTRUCTIONS_ID {
		return Err(ProgramError::UnsupportedSysvar);
	}

	instructions_account.try_borrow()
}

fn read_u16_le(bytes: &[u8], offset: usize) -> Result<u16, ProgramError> {
	let slice = bytes
		.get(offset..)
		.and_then(|rest| rest.get(..2))
		.ok_or(ProgramError::InvalidInstructionData)?;
	Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

/// Locate `(data_start, data_len)` within the serialized Instructions sysvar
/// buffer for instruction `ix_index` using bounds-checked slice reads.
fn locate_instruction_data_range(
	bytes: &[u8],
	ix_index: usize,
) -> Result<(usize, usize), ProgramError> {
	let num_instructions = usize::from(read_u16_le(bytes, 0)?);
	if ix_index >= num_instructions {
		return Err(ProgramError::InvalidInstructionData);
	}

	let ix_offset = usize::from(read_u16_le(bytes, 2 + ix_index * 2)?);
	let num_accounts = usize::from(read_u16_le(bytes, ix_offset)?);
	let data_len_offset =
		ix_offset + 2 + num_accounts * size_of::<IntrospectedInstructionAccount>() + 32;
	let data_len = usize::from(read_u16_le(bytes, data_len_offset)?);
	let data_start = data_len_offset + 2;
	let data_end = data_start + data_len;
	if data_end > bytes.len() - 2 {
		return Err(ProgramError::InvalidInstructionData);
	}

	Ok((data_start, data_len))
}

fn hash_sysvar_bytes_excluding_ix_data(
	sysvar_bytes: &[u8],
	ix_index: usize,
	data_offset: usize,
	data_len: usize,
) -> Result<[u8; 32], ProgramError> {
	let (ix_data_start, ix_data_len) = locate_instruction_data_range(sysvar_bytes, ix_index)?;
	let rel_end = data_offset
		.checked_add(data_len)
		.ok_or(ProgramError::InvalidInstructionData)?;
	if rel_end > ix_data_len {
		return Err(ProgramError::InvalidInstructionData);
	}

	hash_bytes_excluding(sysvar_bytes, ix_data_start + data_offset, data_len)
}

/// Hashes the raw Instructions sysvar bytes while excluding the raw byte span
/// `excluded_offset..excluded_offset + excluded_len`.
///
/// Validates that `instructions_account` is the Instructions sysvar and
/// computes the digest in one `sol_sha256` call with zero heap allocations.
/// Pair with [`assert_top_level_instruction`] when binding transaction-wide
/// digests to post-quantum authorization.
///
/// # Errors
///
/// - Returns `ProgramError::UnsupportedSysvar` if `instructions_account` is not
///   the Instructions sysvar.
/// - Returns `ProgramError::AccountBorrowFailed` if the account is mutably
///   borrowed.
/// - Returns `ProgramError::InvalidInstructionData` if the excluded span
///   overflows or exceeds the sysvar data length.
pub fn hash_instructions_sysvar_excluding(
	instructions_account: &AccountView,
	excluded_offset: usize,
	excluded_len: usize,
) -> Result<[u8; 32], ProgramError> {
	let data = borrow_sysvar_data(instructions_account)?;
	hash_bytes_excluding(&data, excluded_offset, excluded_len)
}

/// Hashes the entire Instructions sysvar while excluding the byte range
/// `data_offset..data_offset + data_len` inside instruction `ix_index`'s
/// instruction data.
///
/// This binds every instruction's program ID, account keys, signer/writable
/// flags, instruction ordering, and non-signature payload bytes into a single
/// 32-byte digest suitable for post-quantum signature verification without
/// copying or allocating. Always pair with [`assert_top_level_instruction`].
///
/// # Errors
///
/// - Returns `ProgramError::UnsupportedSysvar` if `instructions_account` is not
///   the Instructions sysvar.
/// - Returns `ProgramError::AccountBorrowFailed` if the account is mutably
///   borrowed.
/// - Returns `ProgramError::InvalidInstructionData` if `ix_index` is out of
///   bounds, the sysvar layout is truncated/malformed, or
///   `data_offset..data_offset + data_len` exceeds instruction `ix_index`'s
///   data length.
pub fn hash_instructions_sysvar_excluding_ix_data(
	instructions_account: &AccountView,
	ix_index: usize,
	data_offset: usize,
	data_len: usize,
) -> Result<[u8; 32], ProgramError> {
	let data = borrow_sysvar_data(instructions_account)?;
	hash_sysvar_bytes_excluding_ix_data(&data, ix_index, data_offset, data_len)
}

/// Hashes the entire Instructions sysvar while excluding the byte range
/// `data_offset..data_offset + data_len` inside the currently executing
/// instruction's data.
///
/// Convenience wrapper over [`hash_instructions_sysvar_excluding_ix_data`] that
/// resolves the current instruction index from the trailing 2 bytes of the
/// Instructions sysvar. Always pair with [`assert_top_level_instruction`].
///
/// # Errors
///
/// Returns the same errors as [`hash_instructions_sysvar_excluding_ix_data`],
/// plus `ProgramError::InvalidInstructionData` if the sysvar buffer is shorter
/// than 2 bytes.
pub fn hash_instructions_sysvar_excluding_current_ix_data(
	instructions_account: &AccountView,
	data_offset: usize,
	data_len: usize,
) -> Result<[u8; 32], ProgramError> {
	let data = borrow_sysvar_data(instructions_account)?;
	let current_offset = data
		.len()
		.checked_sub(2)
		.ok_or(ProgramError::InvalidInstructionData)?;
	let current_index = usize::from(read_u16_le(&data, current_offset)?);
	hash_sysvar_bytes_excluding_ix_data(&data, current_index, data_offset, data_len)
}

#[cfg(all(test, not(any(target_os = "solana", target_arch = "bpf"))))]
mod tests {
	extern crate alloc;

	use alloc::vec::Vec;
	use core::sync::atomic::Ordering;

	use pinocchio::account::NOT_BORROWED;
	use pinocchio::account::RuntimeAccount;

	use super::*;

	#[repr(C)]
	struct SysvarAccount<const N: usize> {
		header: RuntimeAccount,
		data: [u8; N],
	}

	impl<const N: usize> SysvarAccount<N> {
		fn new(address: Address, bytes: &[u8]) -> Self {
			assert!(bytes.len() <= N);
			let mut data = [0u8; N];
			data[..bytes.len()].copy_from_slice(bytes);
			Self {
				header: RuntimeAccount {
					borrow_state: NOT_BORROWED,
					is_signer: 0,
					is_writable: 0,
					executable: 0,
					padding: [0; 4],
					address,
					owner: Address::new_from_array([9u8; 32]),
					lamports: 1,
					data_len: bytes.len() as u64,
				},
				data,
			}
		}

		#[allow(unsafe_code)]
		fn view(&mut self) -> AccountView {
			// SAFETY: `SysvarAccount<N>` is `#[repr(C)]` with `data`
			// immediately following `header` and `data_len <= N`.
			unsafe { AccountView::new_unchecked(core::ptr::addr_of_mut!(self.header)) }
		}
	}

	fn encode_instructions_sysvar(programs: &[Address], current_index: u16) -> Vec<u8> {
		let count = programs.len() as u16;
		let mut buf = Vec::new();
		buf.extend_from_slice(&count.to_le_bytes());
		let table_start = buf.len();
		for _ in 0..count {
			buf.extend_from_slice(&0u16.to_le_bytes());
		}
		for (i, program) in programs.iter().enumerate() {
			let offset = buf.len() as u16;
			buf[table_start + i * 2..table_start + i * 2 + 2]
				.copy_from_slice(&offset.to_le_bytes());
			buf.extend_from_slice(&0u16.to_le_bytes()); // 0 accounts
			buf.extend_from_slice(program.as_ref());
			buf.extend_from_slice(&1u16.to_le_bytes()); // 1 data byte
			buf.push(i as u8);
		}
		buf.extend_from_slice(&current_index.to_le_bytes());
		buf
	}

	#[test]
	fn stack_height_guards_and_instructions_view_enforce_top_level_by_default() {
		let prog_a = Address::new_from_array([1u8; 32]);
		let prog_b = Address::new_from_array([2u8; 32]);
		let prog_c = Address::new_from_array([3u8; 32]);
		let prog_other = Address::new_from_array([4u8; 32]);

		let bytes_mid = encode_instructions_sysvar(&[prog_a, prog_b, prog_c], 1);
		let mut sysvar_mid = SysvarAccount::<256>::new(INSTRUCTIONS_ID, &bytes_mid);
		let view_mid = sysvar_mid.view();
		let ro_mid = crate::ReadonlyAccount::new(&view_mid);

		let bytes_first = encode_instructions_sysvar(&[prog_a, prog_b], 0);
		let mut sysvar_first = SysvarAccount::<256>::new(INSTRUCTIONS_ID, &bytes_first);
		let view_first = sysvar_first.view();

		let mut wrong_addr = SysvarAccount::<256>::new(prog_other, &bytes_mid);
		let wrong_view = wrong_addr.view();

		// Top-level execution (stack_height == 1): accepted.
		MOCK_STACK_HEIGHT.store(TRANSACTION_LEVEL_STACK_HEIGHT, Ordering::Relaxed);
		assert_eq!(get_stack_height(), TRANSACTION_LEVEL_STACK_HEIGHT);
		assert!(is_top_level_instruction());
		assert_eq!(assert_top_level_instruction(), Ok(()));

		assert_eq!(
			InstructionsView::try_from_account(&wrong_view).err(),
			Some(ProgramError::UnsupportedSysvar)
		);

		{
			let iv = InstructionsView::try_from_account(&view_mid).unwrap();
			assert_eq!(iv.num_instructions(), 3);
			assert_eq!(iv.current_index(), 1);
			assert_eq!(iv.load_instruction_at(0).unwrap().get_program_id(), &prog_a);
			assert_eq!(iv.load_instruction_at(2).unwrap().get_program_id(), &prog_c);
			assert!(iv.load_instruction_at(3).is_err());
			assert_eq!(
				iv.load_current_instruction().unwrap().get_program_id(),
				&prog_b
			);
			assert_eq!(
				iv.load_preceding_instruction().unwrap().get_program_id(),
				&prog_a
			);
			assert_eq!(iv.assert_current_program_id(&prog_b), Ok(()));
			assert_eq!(
				iv.assert_current_program_id(&prog_a),
				Err(ProgramError::InvalidAccountData)
			);
			assert_eq!(iv.assert_preceding_program_id(&prog_a), Ok(()));
			assert_eq!(
				iv.assert_preceding_program_id(&prog_c),
				Err(ProgramError::InvalidAccountData)
			);
			assert_eq!(iv.has_instruction_before(&prog_a), Ok(true));
			assert_eq!(iv.has_instruction_before(&prog_b), Ok(false));
			assert_eq!(iv.has_instruction_before(&prog_c), Ok(false));
			assert_eq!(iv.has_instruction_after(&prog_c), Ok(true));
			assert_eq!(iv.has_instruction_after(&prog_b), Ok(false));
			assert_eq!(iv.has_instruction_after(&prog_a), Ok(false));
			assert_eq!(iv.has_instruction_after(&prog_other), Ok(false));
		}

		// ReadonlyAccount constructor at top-level.
		{
			let iv = InstructionsView::try_from_readonly(&ro_mid).unwrap();
			assert_eq!(iv.num_instructions(), 3);
			assert_eq!(iv.current_index(), 1);
		}

		// At index 0, preceding instruction must fail and has_instruction_before is false.
		{
			let iv = InstructionsView::try_from_account(&view_first).unwrap();
			assert_eq!(iv.current_index(), 0);
			assert_eq!(
				iv.load_preceding_instruction().err(),
				Some(ProgramError::InvalidInstructionData)
			);
			assert_eq!(
				iv.assert_preceding_program_id(&prog_a),
				Err(ProgramError::InvalidInstructionData)
			);
			assert_eq!(iv.has_instruction_before(&prog_a), Ok(false));
			assert_eq!(iv.has_instruction_after(&prog_b), Ok(true));
			assert_eq!(iv.has_instruction_after(&prog_a), Ok(false));
		}

		// Nested CPI (stack_height == 2): default constructors reject, allowing_cpi accepts.
		MOCK_STACK_HEIGHT.store(TRANSACTION_LEVEL_STACK_HEIGHT + 1, Ordering::Relaxed);
		assert_eq!(get_stack_height(), 2);
		assert!(!is_top_level_instruction());
		assert_eq!(
			assert_top_level_instruction(),
			Err(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			InstructionsView::try_from_account(&view_mid).err(),
			Some(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			InstructionsView::try_from_readonly(&ro_mid).err(),
			Some(ProgramError::InvalidAccountData)
		);
		{
			let iv = InstructionsView::try_from_account_allowing_cpi(&view_mid).unwrap();
			assert_eq!(iv.current_index(), 1);
		}
		{
			let iv = InstructionsView::try_from_readonly_allowing_cpi(&ro_mid).unwrap();
			assert_eq!(iv.num_instructions(), 3);
		}

		MOCK_STACK_HEIGHT.store(TRANSACTION_LEVEL_STACK_HEIGHT, Ordering::Relaxed);
	}
}
