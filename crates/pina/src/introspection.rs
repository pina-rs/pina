//! Instruction introspection helpers for reading the Instructions sysvar.
//!
//! These utilities enable on-chain programs to inspect the transaction-level
//! instruction list. Common use cases include:
//!
//! - **Program checks** — verify the transaction-level instruction at the
//!   current index targets the expected program.
//! - **Sandwich detection** — check whether a specific program appears before or
//!   after the current instruction in the transaction.
//!
//! All functions accept a reference to the Instructions sysvar account
//! (`&AccountView`) and validate its address before reading data.

use pinocchio::AccountView;
use pinocchio::Address;
use pinocchio::error::ProgramError;
use pinocchio::sysvars::instructions::Instructions;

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
			unsafe extern "C" {
				fn sol_get_stack_height() -> u64;
			}
			sol_get_stack_height() as usize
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
