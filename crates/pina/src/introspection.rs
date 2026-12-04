//! Instruction introspection helpers for reading the Instructions sysvar.
//!
//! These utilities enable on-chain programs to inspect the transaction-level
//! instruction list. Common use cases include:
//!
//! - **Program checks** — verify the transaction-level instruction at the
//!   current or preceding index targets the expected program.
//! - **Sandwich detection** — check whether a specific program appears before or
//!   after the current instruction in the transaction.
//! - **Companion verifier & post-quantum transaction digests** — borrow
//!   arbitrarily indexed instructions zero-copy and hash the full Instructions
//!   sysvar while excluding a signature byte range with a single `sol_sha256`
//!   call.
//!
//! All functions accept a reference to the Instructions sysvar account
//! (`&AccountView`) and validate its address before reading data.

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
/// used as a no-CPI or flash-loan guard.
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
/// current instruction index does not match the provided `program_id`,
/// indicating the instruction is being invoked via CPI.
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
	use core::sync::atomic::Ordering;

	use super::*;

	#[test]
	fn stack_height_guards_accept_top_level_and_reject_nested_cpi() {
		MOCK_STACK_HEIGHT.store(TRANSACTION_LEVEL_STACK_HEIGHT, Ordering::Relaxed);
		assert_eq!(get_stack_height(), TRANSACTION_LEVEL_STACK_HEIGHT);
		assert!(is_top_level_instruction());
		assert_eq!(assert_top_level_instruction(), Ok(()));

		MOCK_STACK_HEIGHT.store(TRANSACTION_LEVEL_STACK_HEIGHT + 1, Ordering::Relaxed);
		assert_eq!(get_stack_height(), 2);
		assert!(!is_top_level_instruction());
		assert_eq!(
			assert_top_level_instruction(),
			Err(ProgramError::InvalidAccountData)
		);

		MOCK_STACK_HEIGHT.store(TRANSACTION_LEVEL_STACK_HEIGHT, Ordering::Relaxed);
	}
}
