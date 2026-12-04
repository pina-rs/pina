//! Compact instruction data (`#[instruction(..., compact)]`) paired with a
//! compact PDA account (`#[account(..., compact)]`).
//!
//! Unlike fixed-layout instructions that transmit trailing zero padding for
//! unused `String<N>` or `Vec<u8, N>` capacity, [`PostMemoIx`] and
//! [`PostPayloadIx`] transmit only their active bytes and validate exact wire
//! length on-chain before resizing [`MessageBoard`] via
//! [`UpdateResizableAccount`].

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

use pina::*;

declare_id!("8ymf3QdFVfQ9d9zYdEYrbqa1N2voPdzCPFR3GDHCiuYS");

const SEED_BOARD: &[u8] = b"compact-board";
/// Maximum UTF-8 byte length of a posted memo.
pub const MAX_MEMO: usize = 128;
/// Maximum byte length of a posted binary payload.
pub const MAX_PAYLOAD: usize = 1024;
/// Default memo stored on board initialization.
pub const DEFAULT_MEMO: &str = "ready";

#[error]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompactIxError {
	/// The signer does not match the board's recorded authority.
	AuthorityMismatch = 7100,
	/// The instruction's expected revision did not match the board's revision.
	StaleRevision = 7101,
}

#[discriminator]
pub enum CompactIxInstruction {
	Initialize = 0,
	PostMemo = 1,
	PostPayload = 2,
}

#[discriminator]
pub enum CompactIxAccountType {
	MessageBoard = 1,
}

/// Compact PDA storing the latest UTF-8 memo and binary payload.
#[account(discriminator = CompactIxAccountType, compact)]
#[pda(seeds = [SEED_BOARD, authority: Address], bump = bump)]
pub struct MessageBoard {
	/// Canonical PDA bump.
	pub bump: u8,
	/// Signer authorized to update this board and fund growth.
	pub authority: Address,
	/// Monotonic revision incremented on every update.
	pub revision: u64,
	/// Latest UTF-8 memo stored in active bytes only.
	pub memo: String<MAX_MEMO>,
	/// Latest binary payload stored in active bytes only.
	pub payload: Vec<u8, MAX_PAYLOAD>,
}

/// Create and initialize the caller's [`MessageBoard`] PDA.
#[instruction(discriminator = CompactIxInstruction::Initialize)]
pub struct InitializeIx {
	/// Canonical PDA bump for `[SEED_BOARD, authority]`.
	pub bump: u8,
}

/// Compact instruction carrying only the active UTF-8 bytes of `memo`.
#[instruction(discriminator = CompactIxInstruction::PostMemo, compact)]
pub struct PostMemoIx {
	/// Revision the caller expects before applying this update.
	pub expected_revision: u64,
	/// Variable-length UTF-8 memo (0..=128 bytes on the wire).
	pub memo: String<MAX_MEMO>,
}

/// Compact instruction carrying only the active bytes of `payload`.
#[instruction(discriminator = CompactIxInstruction::PostPayload, compact)]
pub struct PostPayloadIx {
	/// Revision the caller expects before applying this update.
	pub expected_revision: u64,
	/// Variable-length binary payload (0..=1024 bytes on the wire).
	pub payload: Vec<u8, MAX_PAYLOAD>,
}

#[derive(Accounts, Debug)]
pub struct InitializeAccounts<'a> {
	/// Funds rent and becomes the board authority.
	pub authority: &'a mut AccountView,
	/// Empty canonical message board PDA.
	pub board: &'a mut AccountView,
	pub system_program: &'a AccountView,
}

#[derive(Accounts, Debug)]
pub struct PostMemoAccounts<'a> {
	/// Board authority funding growth or receiving rent refunds.
	pub authority: &'a mut AccountView,
	/// Message board PDA to update.
	pub board: &'a mut AccountView,
	pub system_program: &'a AccountView,
}

#[derive(Accounts, Debug)]
pub struct PostPayloadAccounts<'a> {
	/// Board authority funding growth or receiving rent refunds.
	pub authority: &'a mut AccountView,
	/// Message board PDA to update.
	pub board: &'a mut AccountView,
	pub system_program: &'a AccountView,
}

fn assert_authority_and_revision(
	stored_authority: Address,
	signer: &Address,
	stored_revision: u64,
	expected_revision: u64,
) -> Result<u64, ProgramError> {
	if stored_authority != *signer {
		return Err(CompactIxError::AuthorityMismatch.into());
	}
	if stored_revision != expected_revision {
		return Err(CompactIxError::StaleRevision.into());
	}

	stored_revision
		.checked_add(1)
		.ok_or(ProgramError::ArithmeticOverflow)
}

impl<'a> ProcessAccountInfos<'a> for InitializeAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = InitializeIx::try_from_bytes(data)?;
		let authority_key = *self.authority.address();
		let seeds = MessageBoard::seeds(&authority_key);

		self.authority.assert_signer()?.assert_writable()?;
		self.system_program.assert_address(&system::ID)?;

		let space = MessageBoard::HEADER_SIZE
			.checked_add(DEFAULT_MEMO.len())
			.ok_or(ProgramError::ArithmeticOverflow)?;

		CreateCompactProgramAccountWithBump {
			account: self.board,
			payer: self.authority,
			owner: &ID,
			seeds: &seeds.as_slices(),
			bump: args.bump,
			patch: MessageBoardPatch::new()
				.bump(args.bump)
				.authority(authority_key)
				.revision(0)
				.memo(DEFAULT_MEMO)
				.replace_payload(&[]),
			space,
		}
		.invoke::<MessageBoard>()?;

		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for PostMemoAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = PostMemoIx::try_from_bytes(data)?;
		let authority_key = *self.authority.address();

		self.authority.assert_signer()?.assert_writable()?;
		self.system_program.assert_address(&system::ID)?;
		self.board.assert_writable()?;

		let next_revision =
			MessageBoard::with_stored_bump_pda(self.board, &authority_key, &ID, |board| {
				assert_authority_and_revision(
					board.authority,
					&authority_key,
					board.revision.get(),
					args.expected_revision.get(),
				)
			})?;

		UpdateResizableAccount {
			account: self.board,
			rent_account: self.authority,
			program_id: &ID,
			patch: MessageBoardPatch::new()
				.revision(next_revision)
				.memo(args.memo()),
		}
		.invoke::<MessageBoard>()?;

		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for PostPayloadAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = PostPayloadIx::try_from_bytes(data)?;
		let authority_key = *self.authority.address();

		self.authority.assert_signer()?.assert_writable()?;
		self.system_program.assert_address(&system::ID)?;
		self.board.assert_writable()?;

		let next_revision =
			MessageBoard::with_stored_bump_pda(self.board, &authority_key, &ID, |board| {
				assert_authority_and_revision(
					board.authority,
					&authority_key,
					board.revision.get(),
					args.expected_revision.get(),
				)
			})?;

		UpdateResizableAccount {
			account: self.board,
			rent_account: self.authority,
			program_id: &ID,
			patch: MessageBoardPatch::new()
				.revision(next_revision)
				.replace_payload(args.payload()),
		}
		.invoke::<MessageBoard>()?;

		Ok(())
	}
}

#[cfg(feature = "bpf-entrypoint")]
pub mod entrypoint {
	use super::*;

	nostd_entrypoint!(process_instruction);

	#[inline(always)]
	pub fn process_instruction(
		program_id: &Address,
		accounts: &mut [AccountView],
		data: &[u8],
	) -> ProgramResult {
		let instruction: CompactIxInstruction = parse_instruction(program_id, &ID, data)?;

		match instruction {
			CompactIxInstruction::Initialize => {
				InitializeAccounts::try_from((program_id, accounts))?.process(data)
			}
			CompactIxInstruction::PostMemo => {
				PostMemoAccounts::try_from((program_id, accounts))?.process(data)
			}
			CompactIxInstruction::PostPayload => {
				PostPayloadAccounts::try_from((program_id, accounts))?.process(data)
			}
		}
	}
}
