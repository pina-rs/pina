//! LEMMA-style `entrypoint_checks` Kani proofs over full Pina instruction
//! dispatch and account-processor pipelines.
//!
//! Each harness drives the real macro-generated `#[discriminator]`,
//! `#[account]`, `#[instruction]`, `#[derive(Accounts)]`, `parse_instruction`,
//! and `ProcessAccountInfos` path so every proof constrains the exact dispatch
//! and validation code that executes on-chain rather than an isolated helper.

use super::guards::ProofAccount;
use crate::*;

const PROOF_PROGRAM_ID: Address = address!("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS");

#[pina_macros::discriminator(crate = crate, primitive = u8, final)]
enum ProofInstructionKind {
	Increment = 0,
	DirectTransfer = 1,
	CloseZeroed = 2,
}

#[pina_macros::discriminator(crate = crate, primitive = u8, final)]
enum ProofAccountKind {
	Counter = 1,
}

#[pina_macros::account(crate = crate, discriminator = ProofAccountKind, variant = Counter)]
struct ProofCounter {
	pub bump: u8,
	pub count: u64,
}

#[pina_macros::instruction(
	crate = crate,
	discriminator = ProofInstructionKind,
	variant = Increment
)]
struct IncrementIx {}

#[pina_macros::instruction(
	crate = crate,
	discriminator = ProofInstructionKind,
	variant = DirectTransfer
)]
struct DirectTransferIx {
	pub amount: u64,
}

#[pina_macros::instruction(
	crate = crate,
	discriminator = ProofInstructionKind,
	variant = CloseZeroed
)]
struct CloseZeroedIx {}

#[derive(pina_macros::Accounts)]
#[pina(crate = crate)]
struct IncrementAccounts<'a> {
	pub authority: &'a AccountView,
	pub counter: &'a mut AccountView,
}

#[derive(pina_macros::Accounts)]
#[pina(crate = crate)]
struct DirectTransferAccounts<'a> {
	pub sender: &'a mut AccountView,
	pub recipient: &'a mut AccountView,
}

#[derive(pina_macros::Accounts)]
#[pina(crate = crate)]
struct CloseZeroedAccounts<'a> {
	pub authority: &'a AccountView,
	pub state: &'a mut AccountView,
	pub recipient: &'a mut AccountView,
}

impl<'a> ProcessAccountInfos<'a> for IncrementAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = IncrementIx::try_from_bytes(data)?;
		self.authority.assert_signer()?;

		let mut counter = self
			.counter
			.as_account_mut::<ProofCounter>(&PROOF_PROGRAM_ID)?;
		let next = counter
			.count
			.get()
			.checked_add(1)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		counter.count.set(next);

		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for DirectTransferAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = DirectTransferIx::try_from_bytes(data)?;
		let amount = args.amount.get();

		self.sender.assert_signer()?;
		self.sender
			.send_owned(&PROOF_PROGRAM_ID, amount, self.recipient)
	}
}

impl<'a> ProcessAccountInfos<'a> for CloseZeroedAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = CloseZeroedIx::try_from_bytes(data)?;
		self.authority.assert_signer()?;
		self.state.assert_type::<ProofCounter>(&PROOF_PROGRAM_ID)?;
		self.state
			.close_account_zeroed(&PROOF_PROGRAM_ID, self.recipient)
	}
}

fn proof_process_instruction(
	program_id: &Address,
	accounts: &mut [AccountView],
	data: &[u8],
) -> ProgramResult {
	let instruction: ProofInstructionKind = parse_instruction(program_id, &PROOF_PROGRAM_ID, data)?;

	match instruction {
		ProofInstructionKind::Increment => {
			IncrementAccounts::try_from((program_id, accounts))?.process(data)
		}
		ProofInstructionKind::DirectTransfer => {
			DirectTransferAccounts::try_from((program_id, accounts))?.process(data)
		}
		ProofInstructionKind::CloseZeroed => {
			CloseZeroedAccounts::try_from((program_id, accounts))?.process(data)
		}
	}
}

#[kani::proof]
fn quick_entrypoint_increment_succeeds_iff_all_checks_hold() {
	let program_id = Address::new_from_array(kani::any());
	let ix_tag: u8 = kani::any();
	let data = [ix_tag];

	let mut authority = ProofAccount::<1>::symbolic(1);
	let mut counter = ProofAccount::<{ ProofCounter::SIZE }>::symbolic(ProofCounter::SIZE as u64);

	let program_ok = program_id == PROOF_PROGRAM_ID;
	let ix_ok = ix_tag == ProofInstructionKind::Increment as u8;
	let signer_ok = authority.header.is_signer != 0;
	let counter_writable = counter.header.is_writable != 0;
	let counter_owner_ok = counter.header.owner == PROOF_PROGRAM_ID;
	let disc_ok = counter.data[0] == ProofAccountKind::Counter as u8;
	let bump_before = counter.data[1];
	let count_before = u64::from_le_bytes([
		counter.data[2],
		counter.data[3],
		counter.data[4],
		counter.data[5],
		counter.data[6],
		counter.data[7],
		counter.data[8],
		counter.data[9],
	]);
	let counter_bytes_before = counter.data;
	let auth_lamports_before = authority.header.lamports;
	let counter_lamports_before = counter.header.lamports;

	// Limit to Increment or invalid discriminators so only Increment can succeed.
	kani::assume(
		ix_tag != ProofInstructionKind::DirectTransfer as u8
			&& ix_tag != ProofInstructionKind::CloseZeroed as u8,
	);

	let mut views = [authority.view(), counter.view()];
	let result = proof_process_instruction(&program_id, &mut views, &data);
	let expected_ok = program_ok
		&& ix_ok
		&& signer_ok
		&& counter_writable
		&& counter_owner_ok
		&& disc_ok
		&& count_before < u64::MAX;

	assert_eq!(result.is_ok(), expected_ok);

	if result.is_ok() {
		let count_after = u64::from_le_bytes([
			counter.data[2],
			counter.data[3],
			counter.data[4],
			counter.data[5],
			counter.data[6],
			counter.data[7],
			counter.data[8],
			counter.data[9],
		]);
		assert_eq!(counter.data[0], ProofAccountKind::Counter as u8);
		assert_eq!(counter.data[1], bump_before);
		assert_eq!(count_after, count_before + 1);
	} else {
		assert_eq!(counter.data, counter_bytes_before);
	}

	assert_eq!(authority.header.lamports, auth_lamports_before);
	assert_eq!(counter.header.lamports, counter_lamports_before);
}

#[kani::proof]
fn quick_entrypoint_direct_transfer_succeeds_iff_all_checks_hold() {
	let program_id = Address::new_from_array(kani::any());
	let ix_tag: u8 = kani::any();
	let amount: u64 = kani::any();
	let amount_bytes = amount.to_le_bytes();
	let data = [
		ix_tag,
		amount_bytes[0],
		amount_bytes[1],
		amount_bytes[2],
		amount_bytes[3],
		amount_bytes[4],
		amount_bytes[5],
		amount_bytes[6],
		amount_bytes[7],
	];

	// Restrict tags outside Increment / CloseZeroed (both require length 1 anyway).
	kani::assume(
		ix_tag != ProofInstructionKind::Increment as u8
			&& ix_tag != ProofInstructionKind::CloseZeroed as u8,
	);

	let mut sender = ProofAccount::<1>::symbolic(1);
	let mut recipient = ProofAccount::<1>::symbolic(1);

	let program_ok = program_id == PROOF_PROGRAM_ID;
	let ix_ok = ix_tag == ProofInstructionKind::DirectTransfer as u8;
	let sender_signer = sender.header.is_signer != 0;
	let sender_writable = sender.header.is_writable != 0;
	let recipient_writable = recipient.header.is_writable != 0;
	let sender_owner_ok = sender.header.owner == PROOF_PROGRAM_ID;
	let distinct = sender.header.address != recipient.header.address;
	let sender_before = sender.header.lamports;
	let recipient_before = recipient.header.lamports;
	let sender_data_before = sender.data;
	let recipient_data_before = recipient.data;

	let mut views = [sender.view(), recipient.view()];
	let result = proof_process_instruction(&program_id, &mut views, &data);
	let expected_ok = program_ok
		&& ix_ok
		&& sender_signer
		&& sender_writable
		&& recipient_writable
		&& sender_owner_ok
		&& distinct
		&& sender_before >= amount
		&& recipient_before.checked_add(amount).is_some();

	assert_eq!(result.is_ok(), expected_ok);

	if result.is_ok() {
		assert_eq!(sender.header.lamports, sender_before - amount);
		assert_eq!(recipient.header.lamports, recipient_before + amount);
		assert_eq!(
			u128::from(sender.header.lamports) + u128::from(recipient.header.lamports),
			u128::from(sender_before) + u128::from(recipient_before)
		);
	} else {
		assert_eq!(sender.header.lamports, sender_before);
		assert_eq!(recipient.header.lamports, recipient_before);
	}

	assert_eq!(sender.data, sender_data_before);
	assert_eq!(recipient.data, recipient_data_before);
}

#[kani::proof]
fn quick_entrypoint_close_zeroed_succeeds_iff_all_checks_hold() {
	let program_id = Address::new_from_array(kani::any());
	let ix_tag = ProofInstructionKind::CloseZeroed as u8;
	let data = [ix_tag];

	let mut authority = ProofAccount::<1>::symbolic(1);
	let mut state = ProofAccount::<{ ProofCounter::SIZE }>::symbolic(ProofCounter::SIZE as u64);
	let mut recipient = ProofAccount::<1>::symbolic(1);

	let program_ok = program_id == PROOF_PROGRAM_ID;
	let signer_ok = authority.header.is_signer != 0;
	let state_writable = state.header.is_writable != 0;
	let state_owner_ok = state.header.owner == PROOF_PROGRAM_ID;
	let state_disc_ok = state.data[0] == ProofAccountKind::Counter as u8;
	let recipient_writable = recipient.header.is_writable != 0;
	let distinct = state.header.address != recipient.header.address;
	let state_lamports_before = state.header.lamports;
	let recipient_lamports_before = recipient.header.lamports;
	let state_data_before = state.data;

	let mut views = [authority.view(), state.view(), recipient.view()];
	let result = proof_process_instruction(&program_id, &mut views, &data);
	let expected_ok = program_ok
		&& signer_ok
		&& state_writable
		&& state_owner_ok
		&& state_disc_ok
		&& recipient_writable
		&& distinct
		&& recipient_lamports_before
			.checked_add(state_lamports_before)
			.is_some();

	assert_eq!(result.is_ok(), expected_ok);

	if result.is_ok() {
		assert_eq!(state.header.lamports, 0);
		assert_eq!(state.header.data_len, 0);
		assert!(state.data.iter().all(|byte| *byte == 0));
		assert_eq!(
			u128::from(recipient.header.lamports),
			u128::from(state_lamports_before) + u128::from(recipient_lamports_before)
		);
	} else {
		assert_eq!(state.header.lamports, state_lamports_before);
		assert_eq!(state.header.data_len, ProofCounter::SIZE as u64);
		assert_eq!(state.data, state_data_before);
		assert_eq!(recipient.header.lamports, recipient_lamports_before);
	}
}
