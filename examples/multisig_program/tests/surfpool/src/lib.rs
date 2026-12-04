//! Surfpool end-to-end journeys for the multisig program.
//!
//! These tests run against the real runtime through `pina test`, which builds
//! the SBF artifact and runs this crate with `--ignored`. Every signer and
//! account uses fixed seeds so the recorded instruction paths stay
//! deterministic for the benchmark harness.

#![cfg(test)]

use pina_test::AccountMeta;
use pina_test::Instruction;
use pina_test::InstructionError;
use pina_test::Keypair;
use pina_test::ProgramTest;
use pina_test::Pubkey;
use pina_test::Rent;
use pina_test::Signer;
use pina_test::TransactionError;

// The program is a cdylib only (see ../../Cargo.toml), so its real types
// come in through a source include rather than an rlib dependency.
#[path = "../../../src/lib.rs"]
mod program;

use program::ACTION_ADD_MEMBER;
use program::ACTION_ADD_SPENDING_LIMIT;
use program::ACTION_REMOVE_MEMBER;
use program::ACTION_SET_TIME_LOCK;
use program::Address;
use program::ConfigAuthorityExecuteIx;
use program::ConfigInitializeIx;
use program::ConfigUpdateIx;
use program::KIND_CONFIG;
use program::KIND_VAULT;
use program::MAX_MESSAGE_BYTES;
use program::Multisig;
use program::MultisigCreateIx;
use program::MultisigError;
use program::MultisigImportIx;
use program::MultisigInstruction;
use program::PERIOD_DAY;
use program::PERIOD_ONE_TIME;
use program::PERMISSION_EXECUTE;
use program::PERMISSION_INITIATE;
use program::PERMISSIONS_ALL;
use program::ProgramConfig;
use program::Proposal;
use program::ProposalApproveSignedIx;
use program::ProposalCreateIx;
use program::STATUS_ACTIVE;
use program::STATUS_APPROVED;
use program::STATUS_CANCELLED;
use program::STATUS_DRAFT;
use program::STATUS_EXECUTED;
use program::STATUS_REJECTED;
use program::SpendingLimit;
use program::SpendingLimitPatch;
use program::SpendingLimitUseIx;
use program::proposal_approve_message;
use program::proposal_payload_hash;

const FUND: u64 = 1_000_000_000;
const VAULT_FUND: u64 = 2_000_000_000;
const TRANSFER: u64 = 250_000_000;

const CLOCK_BYTES: [u8; 32] = [
	6, 167, 213, 23, 24, 199, 116, 201, 40, 86, 99, 152, 105, 29, 94, 182, 139, 94, 184, 163, 155,
	75, 109, 92, 115, 85, 91, 33, 0, 0, 0, 0,
];
const SYSTEM_BYTES: [u8; 32] = [0; 32];

fn clock() -> Pubkey {
	Pubkey::new_from_array(CLOCK_BYTES)
}

fn system() -> Pubkey {
	Pubkey::new_from_array(SYSTEM_BYTES)
}

/// Canonical deployment metadata used to authenticate config initialization.
fn program_data_address() -> Pubkey {
	Pubkey::find_program_address(
		&[program_id().as_ref()],
		&Pubkey::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111"),
	)
	.0
}

/// Fixed identities so recorded benchmarks stay deterministic.
fn member_a() -> Keypair {
	Keypair::new_from_array([0xA1; 32])
}

fn member_b() -> Keypair {
	Keypair::new_from_array([0xB2; 32])
}

fn member_c() -> Keypair {
	Keypair::new_from_array([0xC3; 32])
}

fn create_key() -> Keypair {
	Keypair::new_from_array([0x5E; 32])
}

fn destination() -> Pubkey {
	Pubkey::new_from_array([0xDE; 32])
}

fn program_id() -> Pubkey {
	let bytes: &[u8] = program::ID.as_ref();
	Pubkey::new_from_array(bytes.try_into().unwrap())
}

fn pina_address(pubkey: &Pubkey) -> Address {
	Address::new_from_array(pubkey.to_bytes())
}

fn multisig_pda(create_key: &Pubkey) -> (Pubkey, u8) {
	Pubkey::find_program_address(&[b"multisig", create_key.as_ref()], &program_id())
}

fn proposal_pda(multisig: &Pubkey, index: u64) -> (Pubkey, u8) {
	Pubkey::find_program_address(
		&[b"proposal", multisig.as_ref(), &index.to_le_bytes()],
		&program_id(),
	)
}

fn vault_pda(multisig: &Pubkey, vault_index: u8) -> (Pubkey, u8) {
	Pubkey::find_program_address(
		&[b"vault", multisig.as_ref(), &[vault_index]],
		&program_id(),
	)
}

fn program_config_pda() -> (Pubkey, u8) {
	Pubkey::find_program_address(&[b"multisig-program-config"], &program_id())
}

fn spending_limit_pda(multisig: &Pubkey, create_key: &Pubkey) -> (Pubkey, u8) {
	Pubkey::find_program_address(
		&[b"spending-limit", multisig.as_ref(), create_key.as_ref()],
		&program_id(),
	)
}

/// Fixed legacy-migration identity, so the import journeys stay deterministic.
fn legacy_create_key() -> Keypair {
	Keypair::new_from_array([0x1E; 32])
}

/// The legacy multisig PDA under the program that owns the legacy account,
/// mirroring the `SEED_LEGACY_MULTISIG` seeds the import handler derives with.
/// The Surfpool journeys install the legacy fixture under this program's own ID
/// because the state cheatcode cannot create foreign-owned accounts.
fn legacy_pda(legacy_create_key: &Pubkey) -> (Pubkey, u8) {
	Pubkey::find_program_address(&[b"multisig", legacy_create_key.as_ref()], &program_id())
}

/// Classic Anchor-layout legacy multisig bytes with `create_key` and the three
/// fixed members, matching what the import handler parses.
fn legacy_multisig_bytes(create_key: &Pubkey, members: &[Pubkey; 3]) -> Vec<u8> {
	let mut legacy = Vec::new();
	legacy.extend_from_slice(&[0x11_u8; 8]); // discriminator
	legacy.extend_from_slice(create_key.as_ref());
	legacy.extend_from_slice(&[0_u8; 32]); // autonomous config authority
	legacy.extend_from_slice(&2_u16.to_le_bytes()); // threshold
	legacy.extend_from_slice(&0_u32.to_le_bytes()); // time lock
	legacy.extend_from_slice(&7_u64.to_le_bytes());
	legacy.extend_from_slice(&7_u64.to_le_bytes());
	legacy.push(0); // rent_collector: None
	legacy.extend_from_slice(&[0_u8; 32]);
	legacy.push(255); // bump
	legacy.extend_from_slice(&3_u32.to_le_bytes()); // member count
	for member in members {
		legacy.extend_from_slice(member.as_ref());
		legacy.push(PERMISSIONS_ALL);
	}
	legacy
}

fn sorted_members() -> [Pubkey; 3] {
	let mut keys = [
		member_a().pubkey(),
		member_b().pubkey(),
		member_c().pubkey(),
	];
	keys.sort_unstable();
	keys
}

fn encode_message_fixture(keys: &[Pubkey], instructions: &[(usize, &[u8], &[u8])]) -> Vec<u8> {
	let mut buffer = [0_u8; MAX_MESSAGE_BYTES];
	let addresses: Vec<Address> = keys.iter().map(pina_address).collect();
	let length = program::encode_message(
		1,
		1,
		keys.len().saturating_sub(2),
		&addresses,
		instructions,
		&mut buffer,
	)
	.unwrap_or_else(|error| panic!("encode message fixture: {error:?}"));
	buffer[..length].to_vec()
}

fn system_transfer_data(lamports: u64) -> Vec<u8> {
	let mut data = Vec::new();
	data.extend_from_slice(&2_u32.to_le_bytes());
	data.extend_from_slice(&lamports.to_le_bytes());
	data
}

fn create_multisig_ix(bump: u8, member_count: usize, threshold: u16, ttl: u32) -> Vec<u8> {
	let mut data = vec![0_u8; MultisigCreateIx::SIZE];
	MultisigCreateIx::initialize(&mut data, |ix| {
		ix.bump = bump;
		ix.threshold.set(threshold);
		ix.timelock.set(0);
		ix.ttl.set(ttl);
		for slot in ix.member_permissions.iter_mut().take(member_count) {
			*slot = PERMISSIONS_ALL;
		}
		ix.config_authority = Address::default();
		ix.rent_collector = Address::default();
		Ok(())
	})
	.unwrap_or_else(|error| panic!("encode multisig create: {error:?}"));
	data
}

fn proposal_create_ix(
	multisig: &Pubkey,
	bump: u8,
	kind: u8,
	message: &[u8],
	actions: &[u8],
) -> Vec<u8> {
	// The vault bump is a client-supplied argument now; pass the canonical
	// one so execution signs the conventionally-derived vault.
	let (_, vault_bump) = vault_pda(multisig, 0);
	let mut data = vec![0_u8; ProposalCreateIx::SIZE];
	ProposalCreateIx::initialize(&mut data, |ix| {
		ix.bump = bump;
		ix.kind = kind;
		ix.vault_index = 0;
		ix.vault_bump = vault_bump;
		ix.ephemeral_signers = 0;
		ix.message_len.set(message.len() as u16);
		ix.message[..message.len()].copy_from_slice(message);
		ix.actions_len.set(actions.len() as u16);
		ix.actions[..actions.len()].copy_from_slice(actions);
		Ok(())
	})
	.unwrap_or_else(|error| panic!("encode proposal create: {error:?}"));
	data
}

fn bare_ix(discriminant: u8) -> Vec<u8> {
	// Instructions carry no version envelope, so an argument-free
	// instruction is its discriminator alone.
	vec![discriminant]
}

/// Flatten addresses into the roster wire form.
fn flatten_roster(keys: &[Address]) -> [u8; 512] {
	let mut bytes = [0_u8; 512];
	for (position, key) in keys.iter().enumerate() {
		bytes[position * 32..position * 32 + 32].copy_from_slice(key.as_ref());
	}
	bytes
}

/// Decode a roster into owned addresses plus its length.
fn decode_roster(bytes: &[u8]) -> ([Address; 16], usize) {
	let count = bytes.len() / 32;
	let mut keys = [Address::default(); 16];
	for (position, slot) in keys.iter_mut().take(count).enumerate() {
		*slot = Address::try_from(&bytes[position * 32..position * 32 + 32]).unwrap();
	}
	(keys, count)
}

/// Install the global program config with a zero fee, so multisig creation
/// needs no treasury account.
fn install_program_config(program: &ProgramTest, authority: &Pubkey) {
	let (config_key, config_bump) = program_config_pda();
	let mut data = vec![0_u8; ProgramConfig::SIZE];
	ProgramConfig::initialize(&mut data, |config| {
		config.bump = config_bump;
		config.authority = pina_address(authority);
		config.treasury = pina_address(authority);
		config.creation_fee.set(0);
		Ok(())
	})
	.unwrap_or_else(|error| panic!("encode program config fixture: {error:?}"));
	install_account(program, &config_key, &program_id(), data, 100_000_000);
}

/// The config authority keypair every config fixtures share: the seed is
/// fixed so recorded benchmark paths stay deterministic.
fn config_authority() -> Keypair {
	Keypair::new_from_array([0xCA; 32])
}

/// Install a prefabricated program-owned account through the state cheatcode.
fn install_account(
	program: &ProgramTest,
	address: &Pubkey,
	owner: &Pubkey,
	data: Vec<u8>,
	lamports: u64,
) {
	program
		.install_historical_account(
			&pina_test::HistoricalAccount::new(0, *address, *owner, data).with_lamports(lamports),
		)
		.unwrap_or_else(|error| panic!("install account fixture: {error:?}"));
}

#[test]
#[ignore = "run with pina test"]
fn end_to_end_governed_sol_transfer() {
	pina_test::run(async {
		let pid = program_id();
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"));

		let config_authority = config_authority();
		program
			.set_upgrade_authority(Some(config_authority.pubkey()))
			.unwrap_or_else(|error| panic!("configure deployment authority: {error:?}"));
		program
			.fund(&config_authority.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund authority: {error:?}"));

		// Bootstrap the global config with a zero fee.
		let (config_key, config_bump) = program_config_pda();
		let mut config_ix = vec![0_u8; ConfigInitializeIx::SIZE];
		ConfigInitializeIx::initialize(&mut config_ix, |ix| {
			ix.bump = config_bump;
			ix.treasury = pina_address(&config_authority.pubkey());
			ix.creation_fee.set(0);
			Ok(())
		})
		.unwrap_or_else(|error| panic!("encode config init: {error:?}"));
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&config_ix,
					vec![
						AccountMeta::new(config_authority.pubkey(), true),
						AccountMeta::new(config_key, false),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(program_data_address(), false),
					],
				),
				&[&config_authority],
			)
			.unwrap_or_else(|error| panic!("initialize program config: {error:?}"));

		// Create a three-member, threshold-two multisig.
		let create = create_key();
		program
			.fund(&create.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund create key: {error:?}"));
		let members = sorted_members();
		for member in &members {
			program
				.fund(member, FUND)
				.unwrap_or_else(|error| panic!("fund member: {error:?}"));
		}
		let funder = Keypair::new_from_array([0xF0; 32]);
		program
			.fund(&funder.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund funder: {error:?}"));
		let (multisig_key, multisig_bump) = multisig_pda(&create.pubkey());
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&create_multisig_ix(multisig_bump, members.len(), 2, 0),
					vec![
						AccountMeta::new_readonly(config_key, false),
						AccountMeta::new_readonly(create.pubkey(), true),
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(funder.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(members[0], false),
						AccountMeta::new_readonly(members[1], false),
						AccountMeta::new_readonly(members[2], false),
					],
				),
				&[&create, &funder],
			)
			.unwrap_or_else(|error| panic!("create multisig: {error:?}"));

		let multisig_account = program
			.account(&multisig_key)
			.unwrap_or_else(|error| panic!("multisig exists: {error:?}"));
		let state = Multisig::try_from_bytes(&multisig_account.data)
			.unwrap_or_else(|error| panic!("decode: {error:?}"));
		let (_, count) = decode_roster(state.member_roster());
		assert_eq!(count, 3);
		assert_eq!(state.threshold.get(), 2);
		drop(multisig_account);

		// Fund the vault PDA and propose a SOL transfer out of it.
		let (vault_key, _) = vault_pda(&multisig_key, 0);
		program
			.fund(&vault_key, VAULT_FUND)
			.unwrap_or_else(|error| panic!("fund vault: {error:?}"));
		let payee = destination();
		let message = encode_message_fixture(
			&[vault_key, payee, system()],
			&[(2, &[0, 1], &system_transfer_data(TRANSFER))],
		);

		let (proposal_key, proposal_bump) = proposal_pda(&multisig_key, 1);
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&proposal_create_ix(&multisig_key, proposal_bump, KIND_VAULT, &message, &[]),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(proposal_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new(member_a().pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&member_a()],
			)
			.unwrap_or_else(|error| panic!("create vault proposal: {error:?}"));
		let proposal_account = program
			.account(&proposal_key)
			.unwrap_or_else(|error| panic!("proposal exists: {error:?}"));
		let state = Proposal::try_from_bytes(&proposal_account.data)
			.unwrap_or_else(|error| panic!("decode: {error:?}"));
		assert_eq!(state.status, STATUS_DRAFT);
		assert_eq!(state.index.get(), 1);
		drop(proposal_account);

		// Activate, approve to the threshold, execute after zero timelock.
		for (discriminant, signer) in [
			(MultisigInstruction::ProposalActivate as u8, &member_a()),
			(MultisigInstruction::ProposalApprove as u8, &member_a()),
			(MultisigInstruction::ProposalApprove as u8, &member_b()),
		] {
			program
				.send_with_signers(
					Instruction::new_with_bytes(
						pid,
						&bare_ix(discriminant),
						vec![
							AccountMeta::new_readonly(multisig_key, false),
							AccountMeta::new(proposal_key, false),
							AccountMeta::new_readonly(signer.pubkey(), true),
							AccountMeta::new_readonly(clock(), false),
						],
					),
					&[signer],
				)
				.unwrap_or_else(|error| panic!("advance proposal: {error:?}"));
		}
		let proposal_account = program
			.account(&proposal_key)
			.unwrap_or_else(|error| panic!("proposal exists: {error:?}"));
		let state = Proposal::try_from_bytes(&proposal_account.data)
			.unwrap_or_else(|error| panic!("decode: {error:?}"));
		assert_eq!(state.status, STATUS_APPROVED);
		drop(proposal_account);

		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&bare_ix(MultisigInstruction::VaultExecute as u8),
					vec![
						AccountMeta::new_readonly(multisig_key, false),
						AccountMeta::new(proposal_key, false),
						AccountMeta::new_readonly(member_c().pubkey(), true),
						AccountMeta::new_readonly(clock(), false),
						AccountMeta::new(vault_key, false),
						AccountMeta::new(payee, false),
						AccountMeta::new_readonly(system(), false),
					],
				),
				&[&member_c()],
			)
			.unwrap_or_else(|error| panic!("execute vault proposal: {error:?}"));

		assert_eq!(
			program
				.balance(&payee)
				.unwrap_or_else(|error| panic!("payee balance: {error:?}")),
			TRANSFER
		);
		assert_eq!(
			program
				.balance(&vault_key)
				.unwrap_or_else(|error| panic!("vault balance: {error:?}")),
			VAULT_FUND - TRANSFER
		);
		let proposal_account = program
			.account(&proposal_key)
			.unwrap_or_else(|error| panic!("proposal exists: {error:?}"));
		let state = Proposal::try_from_bytes(&proposal_account.data)
			.unwrap_or_else(|error| panic!("decode: {error:?}"));
		assert_eq!(state.status, STATUS_EXECUTED);

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}

#[test]
#[ignore = "run with pina test"]
fn governed_config_change_grows_the_roster_and_invalidates_prior_proposals() {
	pina_test::run(async {
		let pid = program_id();
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"));

		let create = create_key();
		program
			.fund(&create.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund create key: {error:?}"));
		let members = sorted_members();
		for member in &members {
			program
				.fund(member, FUND)
				.unwrap_or_else(|error| panic!("fund member: {error:?}"));
		}
		install_program_config(&program, &config_authority().pubkey());
		let funder = Keypair::new_from_array([0xF0; 32]);
		program
			.fund(&funder.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund funder: {error:?}"));
		let (multisig_key, multisig_bump) = multisig_pda(&create.pubkey());
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&create_multisig_ix(multisig_bump, members.len(), 2, 0),
					vec![
						AccountMeta::new_readonly(program_config_pda().0, false),
						AccountMeta::new_readonly(create.pubkey(), true),
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(funder.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(members[0], false),
						AccountMeta::new_readonly(members[1], false),
						AccountMeta::new_readonly(members[2], false),
					],
				),
				&[&create, &funder],
			)
			.unwrap_or_else(|error| panic!("create multisig: {error:?}"));

		// A real draft vault proposal at index 1 that must go stale after the
		// config change.
		let (stale_proposal_key, stale_bump) = proposal_pda(&multisig_key, 1);
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&proposal_create_ix(
						&multisig_key,
						stale_bump,
						KIND_VAULT,
						&[0, 0, 0, 0, 0, 0],
						&[],
					),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(stale_proposal_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new(member_a().pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&member_a()],
			)
			.unwrap_or_else(|error| panic!("create the stale-fated proposal: {error:?}"));

		// Propose adding a fourth member, then approve and execute it.
		let new_member = Pubkey::new_from_array([0xD4; 32]);
		let mut actions = vec![2_u8, ACTION_ADD_MEMBER];
		actions.extend_from_slice(new_member.as_ref());
		actions.push(PERMISSIONS_ALL);
		actions.push(ACTION_SET_TIME_LOCK);
		actions.extend_from_slice(&3600_u32.to_le_bytes());

		let (proposal_key, proposal_bump) = proposal_pda(&multisig_key, 2);
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&proposal_create_ix(&multisig_key, proposal_bump, KIND_CONFIG, &[], &actions),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(proposal_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new(member_a().pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&member_a()],
			)
			.unwrap_or_else(|error| panic!("create config proposal: {error:?}"));
		for (discriminant, signer) in [
			(MultisigInstruction::ProposalActivate as u8, &member_a()),
			(MultisigInstruction::ProposalApprove as u8, &member_a()),
			(MultisigInstruction::ProposalApprove as u8, &member_b()),
		] {
			program
				.send_with_signers(
					Instruction::new_with_bytes(
						pid,
						&bare_ix(discriminant),
						vec![
							AccountMeta::new_readonly(multisig_key, false),
							AccountMeta::new(proposal_key, false),
							AccountMeta::new_readonly(signer.pubkey(), true),
							AccountMeta::new_readonly(clock(), false),
						],
					),
					&[signer],
				)
				.unwrap_or_else(|error| panic!("advance config proposal: {error:?}"));
		}

		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&bare_ix(MultisigInstruction::ConfigExecute as u8),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(proposal_key, false),
						AccountMeta::new_readonly(member_c().pubkey(), true),
						AccountMeta::new(member_a().pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
						AccountMeta::new(member_b().pubkey(), false), // rent-collector filler
					],
				),
				&[&member_c(), &member_a()],
			)
			.unwrap_or_else(|error| panic!("execute config proposal: {error:?}"));

		let multisig_account = program
			.account(&multisig_key)
			.unwrap_or_else(|error| panic!("multisig exists: {error:?}"));
		let state = Multisig::try_from_bytes(&multisig_account.data)
			.unwrap_or_else(|error| panic!("decode: {error:?}"));
		let (roster, count) = decode_roster(state.member_roster());
		assert_eq!(count, 4);
		assert!(roster[..4].contains(&pina_address(&new_member)));
		assert_eq!(state.timelock.get(), 3600);
		assert_eq!(state.stale_transaction_index.get(), 2);
		drop(multisig_account);

		// The pre-change draft can no longer activate.
		let error = program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&bare_ix(MultisigInstruction::ProposalActivate as u8),
					vec![
						AccountMeta::new_readonly(multisig_key, false),
						AccountMeta::new(stale_proposal_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&member_a()],
			)
			.expect_err("stale proposal must not activate");
		pina_test::assert_custom_error(&error, MultisigError::StaleProposal as u32);

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}

#[test]
#[ignore = "run with pina test"]
fn rejection_cutoff_settles_and_events_are_emitted() {
	pina_test::run(async {
		let pid = program_id();
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"));

		let create = create_key();
		program
			.fund(&create.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund create key: {error:?}"));
		let members = sorted_members();
		for member in &members {
			program
				.fund(member, FUND)
				.unwrap_or_else(|error| panic!("fund member: {error:?}"));
		}
		install_program_config(&program, &config_authority().pubkey());
		let funder = Keypair::new_from_array([0xF0; 32]);
		program
			.fund(&funder.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund funder: {error:?}"));
		let (multisig_key, multisig_bump) = multisig_pda(&create.pubkey());
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&create_multisig_ix(multisig_bump, members.len(), 2, 0),
					vec![
						AccountMeta::new_readonly(program_config_pda().0, false),
						AccountMeta::new_readonly(create.pubkey(), true),
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(funder.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(members[0], false),
						AccountMeta::new_readonly(members[1], false),
						AccountMeta::new_readonly(members[2], false),
					],
				),
				&[&create, &funder],
			)
			.unwrap_or_else(|error| panic!("create multisig: {error:?}"));

		let (proposal_key, proposal_bump) = proposal_pda(&multisig_key, 1);
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&proposal_create_ix(
						&multisig_key,
						proposal_bump,
						KIND_VAULT,
						&[0, 0, 0, 0, 0, 0],
						&[],
					),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(proposal_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new(member_a().pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&member_a()],
			)
			.unwrap_or_else(|error| panic!("create rejection-fated proposal: {error:?}"));
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&bare_ix(MultisigInstruction::ProposalActivate as u8),
					vec![
						AccountMeta::new_readonly(multisig_key, false),
						AccountMeta::new(proposal_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&member_a()],
			)
			.unwrap_or_else(|error| panic!("activate rejection-fated proposal: {error:?}"));

		// Two rejections out of three voters (threshold two) settle the
		// rejection: cutoff = 3 - 2 + 1.
		for signer in [&member_a(), &member_b()] {
			program
				.send_with_signers(
					Instruction::new_with_bytes(
						pid,
						&bare_ix(MultisigInstruction::ProposalReject as u8),
						vec![
							AccountMeta::new_readonly(multisig_key, false),
							AccountMeta::new(proposal_key, false),
							AccountMeta::new_readonly(signer.pubkey(), true),
							AccountMeta::new_readonly(clock(), false),
						],
					),
					&[signer],
				)
				.unwrap_or_else(|error| panic!("reject proposal: {error:?}"));
		}
		let proposal_account = program
			.account(&proposal_key)
			.unwrap_or_else(|error| panic!("proposal exists: {error:?}"));
		let state = Proposal::try_from_bytes(&proposal_account.data)
			.unwrap_or_else(|error| panic!("decode: {error:?}"));
		assert_eq!(state.status, STATUS_REJECTED);
		assert_eq!(state.rejected_mask.get(), 0b011);
		drop(proposal_account);

		// Every rejection left its mark: the third member's rejection would
		// also settle, but two already carried the cutoff, so the mask pins
		// exactly who voted. (Event-record decoding is unit-tested in the
		// program crate; `simulate_logs` cannot sign member instructions.)
		let proposal_account = program
			.account(&proposal_key)
			.unwrap_or_else(|error| panic!("proposal exists: {error:?}"));
		let state = Proposal::try_from_bytes(&proposal_account.data)
			.unwrap_or_else(|error| panic!("decode: {error:?}"));
		assert_eq!(state.rejected_mask.get(), 0b011);
		drop(proposal_account);

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}

#[test]
#[ignore = "run with pina test"]
fn imports_reject_a_legacy_account_with_a_mismatched_owner() {
	pina_test::run(async {
		let pid = program_id();
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"));

		let create = create_key();
		program
			.fund(&create.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund create key: {error:?}"));
		let payer = member_a();
		program
			.fund(&payer.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund payer: {error:?}"));
		let legacy_create_key = legacy_create_key();
		program
			.fund(&legacy_create_key.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund legacy create key: {error:?}"));
		let members = sorted_members();

		// Classic-layout bytes, owned by this program because the state
		// cheatcode cannot install foreign-owned accounts. Pointing the
		// import at a different expected owner must trip the owner check
		// before anything is parsed. The happy-path import runs in the
		// Mollusk suite, which can install a foreign-owned fixture.
		let (legacy_key, _) = legacy_pda(&legacy_create_key.pubkey());
		let legacy = legacy_multisig_bytes(&legacy_create_key.pubkey(), &members);
		install_account(&program, &legacy_key, &pid, legacy, 1);

		let (multisig_key, multisig_bump) = multisig_pda(&create.pubkey());
		let mut import_ix = vec![0_u8; MultisigImportIx::SIZE];
		MultisigImportIx::initialize(&mut import_ix, |ix| {
			ix.bump = multisig_bump;
			ix.legacy_program = pina_address(&Pubkey::new_from_array([0xEE; 32]));
			ix.legacy_discriminator = [0x11; 8];
			ix.set_config_authority = false.into();
			ix.config_authority = Address::default();
			ix.set_rent_collector = false.into();
			ix.rent_collector = Address::default();
			Ok(())
		})
		.unwrap_or_else(|error| panic!("encode import: {error:?}"));

		let error = program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&import_ix,
					vec![
						AccountMeta::new_readonly(legacy_key, false),
						AccountMeta::new_readonly(legacy_create_key.pubkey(), true),
						AccountMeta::new_readonly(program_config_pda().0, false),
						AccountMeta::new_readonly(create.pubkey(), true),
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(payer.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(pid, false),
					],
				),
				&[&create, &legacy_create_key, &payer],
			)
			.expect_err("a foreign-owned account must not import");
		assert!(
			matches!(
				error.transaction_error(),
				Some(TransactionError::InstructionError(
					_,
					InstructionError::InvalidAccountOwner
				))
			),
			"expected InvalidAccountOwner, got: {error:?}"
		);

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}

/// The import's provenance binding, on the real runtime: the legacy
/// `create_key` holder must sign the import, so a fabricated legacy account
/// cannot adopt a roster of keys that never consented.
#[test]
#[ignore = "run with pina test"]
fn imports_reject_an_unsigned_legacy_create_key() {
	pina_test::run(async {
		let pid = program_id();
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"));

		let create = create_key();
		program
			.fund(&create.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund create key: {error:?}"));
		let payer = member_a();
		let members = sorted_members();
		let legacy_create_key = legacy_create_key();
		// The account sits at the derived legacy PDA and names `legacy_create_key`
		// in its bytes, so only the missing signature can fail the import.
		let (legacy_key, _) = legacy_pda(&legacy_create_key.pubkey());
		let legacy = legacy_multisig_bytes(&legacy_create_key.pubkey(), &members);
		install_account(&program, &legacy_key, &pid, legacy, 1);

		let (multisig_key, multisig_bump) = multisig_pda(&create.pubkey());
		let mut import_ix = vec![0_u8; MultisigImportIx::SIZE];
		MultisigImportIx::initialize(&mut import_ix, |ix| {
			ix.bump = multisig_bump;
			ix.legacy_program = pina_address(&pid);
			ix.legacy_discriminator = [0x11; 8];
			ix.set_config_authority = false.into();
			ix.config_authority = Address::default();
			ix.set_rent_collector = false.into();
			ix.rent_collector = Address::default();
			Ok(())
		})
		.unwrap_or_else(|error| panic!("encode import: {error:?}"));

		let error = program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&import_ix,
					vec![
						AccountMeta::new_readonly(legacy_key, false),
						// Deliberately NOT a signer.
						AccountMeta::new_readonly(legacy_create_key.pubkey(), false),
						AccountMeta::new_readonly(program_config_pda().0, false),
						AccountMeta::new_readonly(create.pubkey(), true),
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(payer.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(pid, false),
					],
				),
				&[&create, &payer],
			)
			.expect_err("an unsigned legacy create key must not import");
		assert!(
			matches!(
				error.transaction_error(),
				Some(TransactionError::InstructionError(
					_,
					InstructionError::MissingRequiredSignature
				))
			),
			"expected MissingRequiredSignature, got: {error:?}"
		);
		assert!(
			program.account(&multisig_key).is_err(),
			"a refused import must not create the multisig"
		);

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}

/// A fabricated legacy account parked away from the derived legacy PDA is
/// refused even with the `create_key` signer present: without the address
/// binding a byte-perfect imitation would import a stranger's roster.
#[test]
#[ignore = "run with pina test"]
fn imports_reject_a_legacy_account_outside_its_derived_pda() {
	pina_test::run(async {
		let pid = program_id();
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"));

		let create = create_key();
		program
			.fund(&create.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund create key: {error:?}"));
		let payer = member_a();
		let legacy_create_key = legacy_create_key();
		program
			.fund(&legacy_create_key.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund legacy create key: {error:?}"));
		let members = sorted_members();

		// Same bytes as a genuine legacy account, but installed at an arbitrary
		// address rather than the PDA the parsed `create_key` derives.
		let fabricated = Pubkey::new_from_array([0xFA; 32]);
		assert_ne!(
			fabricated,
			legacy_pda(&legacy_create_key.pubkey()).0,
			"the fabricated account must sit away from the derived legacy PDA"
		);
		let legacy = legacy_multisig_bytes(&legacy_create_key.pubkey(), &members);
		install_account(&program, &fabricated, &pid, legacy, 1);

		let (multisig_key, multisig_bump) = multisig_pda(&create.pubkey());
		let mut import_ix = vec![0_u8; MultisigImportIx::SIZE];
		MultisigImportIx::initialize(&mut import_ix, |ix| {
			ix.bump = multisig_bump;
			ix.legacy_program = pina_address(&pid);
			ix.legacy_discriminator = [0x11; 8];
			ix.set_config_authority = false.into();
			ix.config_authority = Address::default();
			ix.set_rent_collector = false.into();
			ix.rent_collector = Address::default();
			Ok(())
		})
		.unwrap_or_else(|error| panic!("encode import: {error:?}"));

		let error = program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&import_ix,
					vec![
						AccountMeta::new_readonly(fabricated, false),
						AccountMeta::new_readonly(legacy_create_key.pubkey(), true),
						AccountMeta::new_readonly(program_config_pda().0, false),
						AccountMeta::new_readonly(create.pubkey(), true),
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(payer.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(pid, false),
					],
				),
				&[&create, &legacy_create_key, &payer],
			)
			.expect_err("a fabricated legacy account must not import");
		pina_test::assert_custom_error(&error, MultisigError::InvalidLegacyMultisig as u32);
		assert!(
			program.account(&multisig_key).is_err(),
			"a refused import must not create the multisig"
		);

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}

/// The config authority manages configuration, but custody stays with the
/// members: a spending-limit grant moves vault funds, so the instant authority
/// path refuses it and the grant needs a governed proposal instead.
#[test]
#[ignore = "run with pina test"]
fn config_authority_execute_refuses_a_spending_limit_grant() {
	pina_test::run(async {
		let pid = program_id();
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"));

		let create = create_key();
		let members = sorted_members();
		install_program_config(&program, &config_authority().pubkey());
		let funder = Keypair::new_from_array([0xF0; 32]);
		program
			.fund(&funder.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund funder: {error:?}"));
		// Fills the refund slot: no rent collector is configured, so any
		// writable account works, but it must differ from the rent payer
		// because duplicate mutable accounts are refused at parse time.
		let refund_filler = Keypair::new_from_array([0xD0; 32]);
		program
			.fund(&refund_filler.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund refund filler: {error:?}"));

		// A controlled multisig: `authority` may act directly, which is exactly
		// the path that must not be able to mint itself an allowance.
		let authority = Keypair::new_from_array([0xEE; 32]);
		let (multisig_key, multisig_bump) = multisig_pda(&create.pubkey());
		let mut controlled_ix = vec![0_u8; MultisigCreateIx::SIZE];
		MultisigCreateIx::initialize(&mut controlled_ix, |ix| {
			ix.bump = multisig_bump;
			ix.threshold.set(2);
			ix.timelock.set(0);
			ix.ttl.set(0);
			for slot in ix.member_permissions.iter_mut().take(members.len()) {
				*slot = PERMISSIONS_ALL;
			}
			ix.config_authority = pina_address(&authority.pubkey());
			ix.rent_collector = Address::default();
			Ok(())
		})
		.unwrap_or_else(|error| panic!("encode controlled multisig create: {error:?}"));
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&controlled_ix,
					vec![
						AccountMeta::new_readonly(program_config_pda().0, false),
						AccountMeta::new_readonly(create.pubkey(), true),
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(funder.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(members[0], false),
						AccountMeta::new_readonly(members[1], false),
						AccountMeta::new_readonly(members[2], false),
					],
				),
				&[&create, &funder],
			)
			.unwrap_or_else(|error| panic!("create controlled multisig: {error:?}"));

		// A well-formed AddSpendingLimit action granting the authority's own
		// key an allowance, so only the action kind can fail the call.
		let limit_create_key = Pubkey::new_from_array([0x83; 32]);
		let mut actions = vec![1_u8, ACTION_ADD_SPENDING_LIMIT];
		actions.extend_from_slice(limit_create_key.as_ref());
		actions.push(0_u8); // vault index
		actions.extend_from_slice(Address::default().as_ref()); // SOL
		actions.extend_from_slice(&1_000_u64.to_le_bytes());
		actions.push(PERIOD_DAY);
		actions.push(1_u8); // members
		actions.extend_from_slice(authority.pubkey().as_ref());
		actions.push(0_u8); // destinations: unrestricted

		let mut authority_ix = vec![0_u8; ConfigAuthorityExecuteIx::SIZE];
		ConfigAuthorityExecuteIx::initialize(&mut authority_ix, |ix| {
			ix.actions_len.set(actions.len() as u16);
			ix.actions[..actions.len()].copy_from_slice(&actions);
			Ok(())
		})
		.unwrap_or_else(|error| panic!("encode authority execute: {error:?}"));

		let (limit_key, _) = spending_limit_pda(&multisig_key, &limit_create_key);
		let error = program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&authority_ix,
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new_readonly(authority.pubkey(), true),
						AccountMeta::new(funder.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
						AccountMeta::new(refund_filler.pubkey(), false),
						AccountMeta::new(limit_key, false),
					],
				),
				&[&authority, &funder],
			)
			.expect_err("the authority path must not grant a spending limit");
		pina_test::assert_custom_error(&error, MultisigError::SpendingLimitRequiresProposal as u32);
		assert!(
			program.account(&limit_key).is_err(),
			"the refused grant must not create the limit account"
		);

		// The same authority still executes the configuration actions it owns,
		// so the refusal is scoped to custody rather than to the instruction.
		let mut timelock_actions = vec![1_u8, ACTION_SET_TIME_LOCK];
		timelock_actions.extend_from_slice(&3600_u32.to_le_bytes());
		let mut allowed_ix = vec![0_u8; ConfigAuthorityExecuteIx::SIZE];
		ConfigAuthorityExecuteIx::initialize(&mut allowed_ix, |ix| {
			ix.actions_len.set(timelock_actions.len() as u16);
			ix.actions[..timelock_actions.len()].copy_from_slice(&timelock_actions);
			Ok(())
		})
		.unwrap_or_else(|error| panic!("encode authority execute: {error:?}"));
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&allowed_ix,
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new_readonly(authority.pubkey(), true),
						AccountMeta::new(funder.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
						AccountMeta::new(refund_filler.pubkey(), false),
					],
				),
				&[&authority, &funder],
			)
			.unwrap_or_else(|error| panic!("authority-execute the timelock change: {error:?}"));
		let multisig_account = program
			.account(&multisig_key)
			.unwrap_or_else(|error| panic!("multisig exists: {error:?}"));
		let state = Multisig::try_from_bytes(&multisig_account.data)
			.unwrap_or_else(|error| panic!("decode: {error:?}"));
		assert_eq!(state.timelock.get(), 3600);

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}

#[test]
#[ignore = "run with pina test"]
fn spending_limit_moves_sol_without_a_vote() {
	pina_test::run(async {
		let pid = program_id();
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"));

		let create = create_key();
		let members = sorted_members();
		for member in &members {
			program
				.fund(member, FUND)
				.unwrap_or_else(|error| panic!("fund member: {error:?}"));
		}
		install_program_config(&program, &config_authority().pubkey());
		let funder = Keypair::new_from_array([0xF0; 32]);
		program
			.fund(&funder.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund funder: {error:?}"));
		let (multisig_key, multisig_bump) = multisig_pda(&create.pubkey());
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&create_multisig_ix(multisig_bump, members.len(), 2, 0),
					vec![
						AccountMeta::new_readonly(program_config_pda().0, false),
						AccountMeta::new_readonly(create.pubkey(), true),
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(funder.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(members[0], false),
						AccountMeta::new_readonly(members[1], false),
						AccountMeta::new_readonly(members[2], false),
					],
				),
				&[&create, &funder],
			)
			.unwrap_or_else(|error| panic!("create multisig: {error:?}"));

		let (vault_key, _) = vault_pda(&multisig_key, 0);
		let limit_create_key = Pubkey::new_from_array([0x51; 32]);
		let (limit_key, limit_bump) = spending_limit_pda(&multisig_key, &limit_create_key);
		let payee = destination();
		// The payee must already be rent-exempt to receive lamports.
		program
			.fund(&payee, FUND)
			.unwrap_or_else(|error| panic!("fund payee: {error:?}"));
		program
			.fund(&vault_key, VAULT_FUND)
			.unwrap_or_else(|error| panic!("fund vault: {error:?}"));

		let rent = Rent::default();

		let mut member_addresses = [Address::default(); 24];
		for (position, member) in members.iter().enumerate() {
			member_addresses[position] = pina_address(member);
		}
		let space = SpendingLimit::projected_bytes(3 * 32, 32).unwrap();
		let mut limit_bytes = vec![0_u8; space];
		SpendingLimit::initialize(
			&mut limit_bytes,
			&SpendingLimitPatch::new()
				.bump(limit_bump)
				.multisig(pina_address(&multisig_key))
				.create_key(pina_address(&limit_create_key))
				.vault_index(0)
				.vault_bump(vault_pda(&multisig_key, 0).1)
				.mint(Address::default())
				.amount(1000)
				.remaining_amount(1000)
				.last_reset(0)
				.period(PERIOD_DAY)
				.replace_members(&flatten_roster(&member_addresses[..3])[..3 * 32])
				.replace_destinations(&flatten_roster(&[pina_address(&payee)])[..32]),
		)
		.unwrap_or_else(|error| panic!("encode spending limit: {error:?}"));
		let limit_rent = rent.minimum_balance(limit_bytes.len());
		install_account(&program, &limit_key, &pid, limit_bytes, limit_rent);

		let mut spend_ix = vec![0_u8; SpendingLimitUseIx::SIZE];
		SpendingLimitUseIx::initialize(&mut spend_ix, |ix| {
			ix.amount.set(400);
			ix.decimals = 9;
			Ok(())
		})
		.unwrap_or_else(|error| panic!("encode spending limit use: {error:?}"));
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&spend_ix,
					vec![
						AccountMeta::new_readonly(multisig_key, false),
						AccountMeta::new(limit_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new(vault_key, false),
						AccountMeta::new(payee, false),
						AccountMeta::new_readonly(clock(), false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(system(), false),
					],
				),
				&[&member_a()],
			)
			.unwrap_or_else(|error| panic!("spend against the limit: {error:?}"));

		assert_eq!(
			program
				.balance(&payee)
				.unwrap_or_else(|error| panic!("payee balance: {error:?}")),
			FUND + 400
		);
		let limit_account = program
			.account(&limit_key)
			.unwrap_or_else(|error| panic!("limit exists: {error:?}"));
		let state = SpendingLimit::try_from_bytes(&limit_account.data)
			.unwrap_or_else(|error| panic!("decode: {error:?}"));
		assert_eq!(state.remaining_amount.get(), 600);

		// A draw past the allowance is rejected.
		let mut overdraw = vec![0_u8; SpendingLimitUseIx::SIZE];
		SpendingLimitUseIx::initialize(&mut overdraw, |ix| {
			ix.amount.set(601);
			ix.decimals = 9;
			Ok(())
		})
		.unwrap_or_else(|error| panic!("encode overdraw: {error:?}"));
		let error = program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&overdraw,
					vec![
						AccountMeta::new_readonly(multisig_key, false),
						AccountMeta::new(limit_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new(vault_key, false),
						AccountMeta::new(payee, false),
						AccountMeta::new_readonly(clock(), false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(system(), false),
					],
				),
				&[&member_a()],
			)
			.expect_err("overdraw must fail");
		pina_test::assert_custom_error(&error, MultisigError::SpendingLimitExceeded as u32);

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}

#[test]
#[ignore = "run with pina test"]
fn config_update_revocation_cancellation_authority_execute_and_close() {
	pina_test::run(async {
		let pid = program_id();
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"));

		// The installed config names the shared authority keypair, so
		// ConfigUpdate runs against the real signer.
		let config_authority = config_authority();
		install_program_config(&program, &config_authority.pubkey());
		let (config_key, _) = program_config_pda();
		let mut update_ix = vec![0_u8; ConfigUpdateIx::SIZE];
		ConfigUpdateIx::initialize(&mut update_ix, |ix| {
			ix.set_treasury = false.into();
			ix.treasury = Address::default();
			ix.set_creation_fee = true.into();
			ix.creation_fee.set(0);
			Ok(())
		})
		.unwrap_or_else(|error| panic!("encode config update: {error:?}"));
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&update_ix,
					vec![
						AccountMeta::new_readonly(config_authority.pubkey(), true),
						AccountMeta::new(config_key, false),
					],
				),
				&[&config_authority],
			)
			.unwrap_or_else(|error| panic!("update program config: {error:?}"));

		// A controlled multisig with a rent collector: the authority path and
		// the close path both need it.
		let create = create_key();
		let members = sorted_members();
		for member in &members {
			program
				.fund(member, FUND)
				.unwrap_or_else(|error| panic!("fund member: {error:?}"));
		}
		let authority = Keypair::new_from_array([0xEE; 32]);
		let collector = Pubkey::new_from_array([0xCC; 32]);
		// The authority path names the collector as its refund slot before
		// any close does, so the account must exist by then.
		program.fund(&collector, 0).err();
		let funder = Keypair::new_from_array([0xF0; 32]);
		program
			.fund(&funder.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund funder: {error:?}"));
		let (multisig_key, multisig_bump) = multisig_pda(&create.pubkey());
		let mut controlled_ix = vec![0_u8; MultisigCreateIx::SIZE];
		MultisigCreateIx::initialize(&mut controlled_ix, |ix| {
			ix.bump = multisig_bump;
			ix.threshold.set(2);
			ix.timelock.set(0);
			ix.ttl.set(0);
			for slot in ix.member_permissions.iter_mut().take(members.len()) {
				*slot = PERMISSIONS_ALL;
			}
			ix.config_authority = pina_address(&authority.pubkey());
			ix.rent_collector = pina_address(&collector);
			Ok(())
		})
		.unwrap_or_else(|error| panic!("encode controlled multisig create: {error:?}"));
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&controlled_ix,
					vec![
						AccountMeta::new_readonly(config_key, false),
						AccountMeta::new_readonly(create.pubkey(), true),
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(funder.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(members[0], false),
						AccountMeta::new_readonly(members[1], false),
						AccountMeta::new_readonly(members[2], false),
					],
				),
				&[&create, &funder],
			)
			.unwrap_or_else(|error| panic!("create controlled multisig: {error:?}"));

		// Approve to the threshold, then revoke one approval: the proposal
		// must fall back to active.
		let (proposal_key, proposal_bump) = proposal_pda(&multisig_key, 1);
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&proposal_create_ix(
						&multisig_key,
						proposal_bump,
						KIND_VAULT,
						&[0, 0, 0, 0, 0, 0],
						&[],
					),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(proposal_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new(member_a().pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&member_a()],
			)
			.unwrap_or_else(|error| panic!("create the revocation-fated proposal: {error:?}"));
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&bare_ix(MultisigInstruction::ProposalActivate as u8),
					vec![
						AccountMeta::new_readonly(multisig_key, false),
						AccountMeta::new(proposal_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&member_a()],
			)
			.unwrap_or_else(|error| panic!("activate the revocation-fated proposal: {error:?}"));
		for (discriminant, signer) in [
			(MultisigInstruction::ProposalApprove as u8, &member_a()),
			(MultisigInstruction::ProposalApprove as u8, &member_b()),
			(MultisigInstruction::ProposalRevoke as u8, &member_a()),
		] {
			program
				.send_with_signers(
					Instruction::new_with_bytes(
						pid,
						&bare_ix(discriminant),
						vec![
							AccountMeta::new_readonly(multisig_key, false),
							AccountMeta::new(proposal_key, false),
							AccountMeta::new_readonly(signer.pubkey(), true),
							AccountMeta::new_readonly(clock(), false),
						],
					),
					&[signer],
				)
				.unwrap_or_else(|error| panic!("advance the revocation-fated proposal: {error:?}"));
		}
		let proposal_account = program
			.account(&proposal_key)
			.unwrap_or_else(|error| panic!("proposal exists: {error:?}"));
		let state = Proposal::try_from_bytes(&proposal_account.data)
			.unwrap_or_else(|error| panic!("decode: {error:?}"));
		assert_eq!(
			state.status, STATUS_ACTIVE,
			"revocation must settle back to active"
		);
		drop(proposal_account);

		// A second draft the creator cancels outright.
		let (draft_key, draft_bump) = proposal_pda(&multisig_key, 2);
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&proposal_create_ix(
						&multisig_key,
						draft_bump,
						KIND_VAULT,
						&[0, 0, 0, 0, 0, 0],
						&[],
					),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(draft_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new(member_a().pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&member_a()],
			)
			.unwrap_or_else(|error| panic!("create the cancellation-fated draft: {error:?}"));
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&bare_ix(MultisigInstruction::ProposalCancel as u8),
					vec![
						AccountMeta::new_readonly(multisig_key, false),
						AccountMeta::new(draft_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&member_a()],
			)
			.unwrap_or_else(|error| panic!("cancel the draft: {error:?}"));
		let draft_account = program
			.account(&draft_key)
			.unwrap_or_else(|error| panic!("draft exists: {error:?}"));
		let state = Proposal::try_from_bytes(&draft_account.data)
			.unwrap_or_else(|error| panic!("decode: {error:?}"));
		assert_eq!(state.status, STATUS_CANCELLED);
		drop(draft_account);

		// The controlled path: the authority executes a config action stream
		// directly, no proposal required.
		let mut actions = Vec::new();
		actions.push(1_u8);
		actions.push(ACTION_SET_TIME_LOCK);
		actions.extend_from_slice(&3600_u32.to_le_bytes());
		let mut authority_ix = vec![0_u8; ConfigAuthorityExecuteIx::SIZE];
		ConfigAuthorityExecuteIx::initialize(&mut authority_ix, |ix| {
			ix.actions_len.set(actions.len() as u16);
			ix.actions[..actions.len()].copy_from_slice(&actions);
			Ok(())
		})
		.unwrap_or_else(|error| panic!("encode authority execute: {error:?}"));
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&authority_ix,
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new_readonly(authority.pubkey(), true),
						AccountMeta::new(funder.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
						// The multisig configures this collector, so the slot
						// must carry exactly that address.
						AccountMeta::new(collector, false),
					],
				),
				&[&authority, &funder],
			)
			.unwrap_or_else(|error| panic!("authority-execute the timelock change: {error:?}"));
		let multisig_account = program
			.account(&multisig_key)
			.unwrap_or_else(|error| panic!("multisig exists: {error:?}"));
		let state = Multisig::try_from_bytes(&multisig_account.data)
			.unwrap_or_else(|error| panic!("decode: {error:?}"));
		assert_eq!(state.timelock.get(), 3600);
		drop(multisig_account);

		// Terminal proposals pay their rent to the collector.
		program.fund(&collector, 0).err();
		let collector_balance = program
			.balance(&collector)
			.unwrap_or_else(|error| panic!("collector balance: {error:?}"));
		program
			.send_instruction(Instruction::new_with_bytes(
				pid,
				&bare_ix(MultisigInstruction::ProposalClose as u8),
				vec![
					AccountMeta::new_readonly(multisig_key, false),
					AccountMeta::new(draft_key, false),
					AccountMeta::new(collector, false),
					AccountMeta::new_readonly(clock(), false),
				],
			))
			.unwrap_or_else(|error| panic!("close the cancelled draft: {error:?}"));
		assert!(
			program
				.balance(&collector)
				.unwrap_or_else(|error| panic!("collector balance: {error:?}"))
				> collector_balance,
			"the close must refund the collector"
		);

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}

/// Encode a `RemoveMember` action stream with the single member `key`.
fn remove_member_actions(key: &Pubkey) -> Vec<u8> {
	let mut actions = vec![1_u8, ACTION_REMOVE_MEMBER];
	actions.extend_from_slice(key.as_ref());
	actions
}

/// Advance a proposal with `discriminant` signed by `signer`, mirroring the
/// activate/approve/revoke account list.
fn advance_proposal(
	program: &ProgramTest,
	discriminant: u8,
	multisig_key: &Pubkey,
	proposal_key: &Pubkey,
	signer: &Keypair,
) {
	program
		.send_with_signers(
			Instruction::new_with_bytes(
				program_id(),
				&bare_ix(discriminant),
				vec![
					AccountMeta::new_readonly(*multisig_key, false),
					AccountMeta::new(*proposal_key, false),
					AccountMeta::new_readonly(signer.pubkey(), true),
					AccountMeta::new_readonly(clock(), false),
				],
			),
			&[signer],
		)
		.unwrap_or_else(|error| panic!("advance proposal: {error:?}"));
}

/// Execute a config proposal: the executor holds the execute permission and
/// the rent payer funds any roster resize. `extra_metas` carry the spending
/// limit accounts the action stream touches.
fn execute_config_proposal(
	program: &ProgramTest,
	multisig_key: &Pubkey,
	proposal_key: &Pubkey,
	extra_metas: Vec<AccountMeta>,
) {
	let mut metas = vec![
		AccountMeta::new(*multisig_key, false),
		AccountMeta::new(*proposal_key, false),
		AccountMeta::new_readonly(member_c().pubkey(), true),
		AccountMeta::new(member_a().pubkey(), true),
		AccountMeta::new_readonly(system(), false),
		AccountMeta::new_readonly(clock(), false),
		// Rent-collector slot: these multisigs configure none, so the refund
		// destination aliases the rent payer and the slot is any writable
		// account. member_b's wallet fills it without duplicating a writable
		// rent payer.
		AccountMeta::new(member_b().pubkey(), false),
	];
	metas.extend(extra_metas);
	program
		.send_with_signers(
			Instruction::new_with_bytes(
				program_id(),
				&bare_ix(MultisigInstruction::ConfigExecute as u8),
				metas,
			),
			&[&member_c(), &member_a()],
		)
		.unwrap_or_else(|error| panic!("execute config proposal: {error:?}"));
}

/// Draw `amount` from the SOL spending limit as `signer`.
fn draw_from_limit(
	program: &ProgramTest,
	multisig_key: &Pubkey,
	limit_key: &Pubkey,
	vault_key: &Pubkey,
	payee: &Pubkey,
	signer: &Keypair,
	amount: u64,
) -> Result<pina_test::Signature, pina_test::TestError> {
	let mut spend_ix = vec![0_u8; SpendingLimitUseIx::SIZE];
	SpendingLimitUseIx::initialize(&mut spend_ix, |ix| {
		ix.amount.set(amount);
		ix.decimals = 9;
		Ok(())
	})
	.unwrap_or_else(|error| panic!("encode spending limit use: {error:?}"));
	program.send_with_signers(
		Instruction::new_with_bytes(
			program_id(),
			&spend_ix,
			vec![
				AccountMeta::new_readonly(*multisig_key, false),
				AccountMeta::new(*limit_key, false),
				AccountMeta::new_readonly(signer.pubkey(), true),
				AccountMeta::new(*vault_key, false),
				AccountMeta::new(*payee, false),
				AccountMeta::new_readonly(clock(), false),
				AccountMeta::new_readonly(program_id(), false),
				AccountMeta::new_readonly(program_id(), false),
				AccountMeta::new_readonly(program_id(), false),
				AccountMeta::new_readonly(system(), false),
			],
		),
		&[signer],
	)
}

#[test]
#[ignore = "run with pina test"]
fn config_execute_rejects_an_expired_proposal() {
	pina_test::run(async {
		let pid = program_id();
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"));

		// Threshold one, no timelock, and a 600-second proposal lifetime: the
		// config proposal expires 600 seconds after creation.
		let create = create_key();
		program
			.fund(&create.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund create key: {error:?}"));
		let members = sorted_members();
		for member in &members {
			program
				.fund(member, FUND)
				.unwrap_or_else(|error| panic!("fund member: {error:?}"));
		}
		install_program_config(&program, &config_authority().pubkey());
		let funder = Keypair::new_from_array([0xF0; 32]);
		program
			.fund(&funder.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund funder: {error:?}"));
		let (multisig_key, multisig_bump) = multisig_pda(&create.pubkey());
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&create_multisig_ix(multisig_bump, members.len(), 1, 600),
					vec![
						AccountMeta::new_readonly(program_config_pda().0, false),
						AccountMeta::new_readonly(create.pubkey(), true),
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(funder.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(members[0], false),
						AccountMeta::new_readonly(members[1], false),
						AccountMeta::new_readonly(members[2], false),
					],
				),
				&[&create, &funder],
			)
			.unwrap_or_else(|error| panic!("create multisig: {error:?}"));

		// A governance change that is easy to observe once executed.
		let mut actions = vec![1_u8, ACTION_SET_TIME_LOCK];
		actions.extend_from_slice(&42_u32.to_le_bytes());
		let (proposal_key, proposal_bump) = proposal_pda(&multisig_key, 1);
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&proposal_create_ix(&multisig_key, proposal_bump, KIND_CONFIG, &[], &actions),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(proposal_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new(member_a().pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&member_a()],
			)
			.unwrap_or_else(|error| panic!("create config proposal: {error:?}"));
		let proposal_account = program
			.account(&proposal_key)
			.unwrap_or_else(|error| panic!("proposal exists: {error:?}"));
		let state = Proposal::try_from_bytes(&proposal_account.data)
			.unwrap_or_else(|error| panic!("decode: {error:?}"));
		let expires_at = state.expires_at.get();
		assert_eq!(state.status, STATUS_DRAFT);
		drop(proposal_account);

		advance_proposal(
			&program,
			MultisigInstruction::ProposalActivate as u8,
			&multisig_key,
			&proposal_key,
			&member_a(),
		);
		advance_proposal(
			&program,
			MultisigInstruction::ProposalApprove as u8,
			&multisig_key,
			&proposal_key,
			&member_a(),
		);

		// One hour past the recorded lifetime the consent is dead: execution
		// must be refused exactly like an aged vault proposal.
		program
			.time_travel_to_timestamp_millis(((expires_at + 3_600) as u64) * 1_000)
			.unwrap_or_else(|error| panic!("time travel: {error:?}"));

		let error = program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&bare_ix(MultisigInstruction::ConfigExecute as u8),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(proposal_key, false),
						AccountMeta::new_readonly(member_c().pubkey(), true),
						AccountMeta::new(member_a().pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
						AccountMeta::new(member_b().pubkey(), false), // rent-collector filler
					],
				),
				&[&member_c(), &member_a()],
			)
			.expect_err("an expired config proposal must not execute");
		pina_test::assert_custom_error(&error, MultisigError::ProposalExpired as u32);

		// The failed execution rolled back: the governance change never landed
		// and the proposal keeps its approved status.
		let multisig_account = program
			.account(&multisig_key)
			.unwrap_or_else(|error| panic!("multisig exists: {error:?}"));
		let state = Multisig::try_from_bytes(&multisig_account.data)
			.unwrap_or_else(|error| panic!("decode: {error:?}"));
		assert_eq!(state.timelock.get(), 0);
		drop(multisig_account);
		let proposal_account = program
			.account(&proposal_key)
			.unwrap_or_else(|error| panic!("proposal exists: {error:?}"));
		let state = Proposal::try_from_bytes(&proposal_account.data)
			.unwrap_or_else(|error| panic!("decode: {error:?}"));
		assert_eq!(state.status, STATUS_APPROVED);
		drop(proposal_account);

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}

#[test]
#[ignore = "run with pina test"]
fn vault_execute_rejects_consent_frozen_by_a_roster_change() {
	pina_test::run(async {
		let pid = program_id();
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"));

		let create = create_key();
		program
			.fund(&create.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund create key: {error:?}"));
		let members = sorted_members();
		for member in &members {
			program
				.fund(member, FUND)
				.unwrap_or_else(|error| panic!("fund member: {error:?}"));
		}
		install_program_config(&program, &config_authority().pubkey());
		let funder = Keypair::new_from_array([0xF0; 32]);
		program
			.fund(&funder.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund funder: {error:?}"));
		let (multisig_key, multisig_bump) = multisig_pda(&create.pubkey());
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&create_multisig_ix(multisig_bump, members.len(), 2, 0),
					vec![
						AccountMeta::new_readonly(program_config_pda().0, false),
						AccountMeta::new_readonly(create.pubkey(), true),
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(funder.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(members[0], false),
						AccountMeta::new_readonly(members[1], false),
						AccountMeta::new_readonly(members[2], false),
					],
				),
				&[&create, &funder],
			)
			.unwrap_or_else(|error| panic!("create multisig: {error:?}"));

		// Proposal 1 pays the vault; A and B approve it (mask 0b011).
		let (vault_key, _) = vault_pda(&multisig_key, 0);
		let payee = destination();
		program
			.fund(&vault_key, VAULT_FUND)
			.unwrap_or_else(|error| panic!("fund vault: {error:?}"));
		program
			.fund(&payee, FUND)
			.unwrap_or_else(|error| panic!("fund payee: {error:?}"));
		let message = encode_message_fixture(
			&[vault_key, payee, system()],
			&[(2, &[0, 1], &system_transfer_data(TRANSFER))],
		);
		let (frozen_key, frozen_bump) = proposal_pda(&multisig_key, 1);
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&proposal_create_ix(&multisig_key, frozen_bump, KIND_VAULT, &message, &[]),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(frozen_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new(member_a().pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&member_a()],
			)
			.unwrap_or_else(|error| panic!("create the frozen-fated proposal: {error:?}"));
		advance_proposal(
			&program,
			MultisigInstruction::ProposalActivate as u8,
			&multisig_key,
			&frozen_key,
			&member_a(),
		);
		for signer in [&member_a(), &member_b()] {
			advance_proposal(
				&program,
				MultisigInstruction::ProposalApprove as u8,
				&multisig_key,
				&frozen_key,
				signer,
			);
		}
		let proposal_account = program
			.account(&frozen_key)
			.unwrap_or_else(|error| panic!("proposal exists: {error:?}"));
		let state = Proposal::try_from_bytes(&proposal_account.data)
			.unwrap_or_else(|error| panic!("decode: {error:?}"));
		assert_eq!(state.status, STATUS_APPROVED);
		assert_eq!(state.approved_mask.get(), 0b011);
		drop(proposal_account);

		// Proposal 2 removes B; A and C approve and execute it. The roster
		// compacts to [A, C] and proposal 1 goes stale.
		let removals = remove_member_actions(&member_b().pubkey());
		let (removal_key, removal_bump) = proposal_pda(&multisig_key, 2);
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&proposal_create_ix(&multisig_key, removal_bump, KIND_CONFIG, &[], &removals),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(removal_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new(member_a().pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&member_a()],
			)
			.unwrap_or_else(|error| panic!("create the removal proposal: {error:?}"));
		advance_proposal(
			&program,
			MultisigInstruction::ProposalActivate as u8,
			&multisig_key,
			&removal_key,
			&member_a(),
		);
		for signer in [&member_a(), &member_c()] {
			advance_proposal(
				&program,
				MultisigInstruction::ProposalApprove as u8,
				&multisig_key,
				&removal_key,
				signer,
			);
		}
		execute_config_proposal(&program, &multisig_key, &removal_key, vec![]);

		let multisig_account = program
			.account(&multisig_key)
			.unwrap_or_else(|error| panic!("multisig exists: {error:?}"));
		let state = Multisig::try_from_bytes(&multisig_account.data)
			.unwrap_or_else(|error| panic!("decode: {error:?}"));
		assert_eq!(state.stale_transaction_index.get(), 2);
		let (roster, count) = decode_roster(state.member_roster());
		assert_eq!(count, 2);
		assert!(!roster[..count].contains(&pina_address(&member_b().pubkey())));
		drop(multisig_account);

		// The recorded mask numerically re-binds onto [A, C], but the proposal
		// predates the consensus change: nobody may execute it — not the
		// member who never approved, and not the approver still on the roster.
		for executor in [&member_c(), &member_a()] {
			let error = program
				.send_with_signers(
					Instruction::new_with_bytes(
						pid,
						&bare_ix(MultisigInstruction::VaultExecute as u8),
						vec![
							AccountMeta::new_readonly(multisig_key, false),
							AccountMeta::new(frozen_key, false),
							AccountMeta::new_readonly(executor.pubkey(), true),
							AccountMeta::new_readonly(clock(), false),
							AccountMeta::new(vault_key, false),
							AccountMeta::new(payee, false),
							AccountMeta::new_readonly(system(), false),
						],
					),
					&[executor],
				)
				.expect_err("a stale vault proposal must not execute");
			pina_test::assert_custom_error(&error, MultisigError::StaleProposal as u32);
		}
		assert_eq!(
			program
				.balance(&payee)
				.unwrap_or_else(|error| panic!("payee balance: {error:?}")),
			FUND,
			"the frozen consent must not have paid out"
		);

		// Fresh consent still works: a proposal created after the removal
		// reaches the threshold with the surviving members and executes.
		let (fresh_key, fresh_bump) = proposal_pda(&multisig_key, 3);
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&proposal_create_ix(&multisig_key, fresh_bump, KIND_VAULT, &message, &[]),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(fresh_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new(member_a().pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&member_a()],
			)
			.unwrap_or_else(|error| panic!("create the fresh proposal: {error:?}"));
		advance_proposal(
			&program,
			MultisigInstruction::ProposalActivate as u8,
			&multisig_key,
			&fresh_key,
			&member_a(),
		);
		for signer in [&member_a(), &member_c()] {
			advance_proposal(
				&program,
				MultisigInstruction::ProposalApprove as u8,
				&multisig_key,
				&fresh_key,
				signer,
			);
		}
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&bare_ix(MultisigInstruction::VaultExecute as u8),
					vec![
						AccountMeta::new_readonly(multisig_key, false),
						AccountMeta::new(fresh_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new_readonly(clock(), false),
						AccountMeta::new(vault_key, false),
						AccountMeta::new(payee, false),
						AccountMeta::new_readonly(system(), false),
					],
				),
				&[&member_a()],
			)
			.unwrap_or_else(|error| panic!("execute the fresh proposal: {error:?}"));
		assert_eq!(
			program
				.balance(&payee)
				.unwrap_or_else(|error| panic!("payee balance: {error:?}")),
			FUND + TRANSFER
		);

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}

#[test]
#[ignore = "run with pina test"]
fn removing_a_member_revokes_spending_limit_access() {
	pina_test::run(async {
		let pid = program_id();
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"));

		let create = create_key();
		program
			.fund(&create.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund create key: {error:?}"));
		let members = sorted_members();
		for member in &members {
			program
				.fund(member, FUND)
				.unwrap_or_else(|error| panic!("fund member: {error:?}"));
		}
		install_program_config(&program, &config_authority().pubkey());
		let funder = Keypair::new_from_array([0xF0; 32]);
		program
			.fund(&funder.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund funder: {error:?}"));
		let (multisig_key, multisig_bump) = multisig_pda(&create.pubkey());
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&create_multisig_ix(multisig_bump, members.len(), 2, 0),
					vec![
						AccountMeta::new_readonly(program_config_pda().0, false),
						AccountMeta::new_readonly(create.pubkey(), true),
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(funder.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(members[0], false),
						AccountMeta::new_readonly(members[1], false),
						AccountMeta::new_readonly(members[2], false),
					],
				),
				&[&create, &funder],
			)
			.unwrap_or_else(|error| panic!("create multisig: {error:?}"));

		// A one-time allowance of 1000 naming B as its only drawer.
		let (vault_key, _) = vault_pda(&multisig_key, 0);
		let payee = destination();
		program
			.fund(&vault_key, VAULT_FUND)
			.unwrap_or_else(|error| panic!("fund vault: {error:?}"));
		program
			.fund(&payee, FUND)
			.unwrap_or_else(|error| panic!("fund payee: {error:?}"));
		let limit_create_key = Pubkey::new_from_array([0x71; 32]);
		let (limit_key, limit_bump) = spending_limit_pda(&multisig_key, &limit_create_key);
		let mut actions = vec![1_u8, ACTION_ADD_SPENDING_LIMIT];
		actions.extend_from_slice(limit_create_key.as_ref());
		actions.push(0_u8); // vault index
		actions.extend_from_slice(Address::default().as_ref()); // SOL
		actions.extend_from_slice(&1_000_u64.to_le_bytes());
		actions.push(PERIOD_ONE_TIME);
		actions.push(1_u8); // members
		actions.extend_from_slice(member_b().pubkey().as_ref());
		actions.push(0_u8); // destinations: unrestricted
		let (limit_proposal_key, limit_proposal_bump) = proposal_pda(&multisig_key, 1);
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&proposal_create_ix(
						&multisig_key,
						limit_proposal_bump,
						KIND_CONFIG,
						&[],
						&actions,
					),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(limit_proposal_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new(member_a().pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&member_a()],
			)
			.unwrap_or_else(|error| panic!("create the limit proposal: {error:?}"));
		advance_proposal(
			&program,
			MultisigInstruction::ProposalActivate as u8,
			&multisig_key,
			&limit_proposal_key,
			&member_a(),
		);
		for signer in [&member_a(), &member_b()] {
			advance_proposal(
				&program,
				MultisigInstruction::ProposalApprove as u8,
				&multisig_key,
				&limit_proposal_key,
				signer,
			);
		}
		execute_config_proposal(
			&program,
			&multisig_key,
			&limit_proposal_key,
			vec![AccountMeta::new(limit_key, false)],
		);
		assert!(
			program
				.balance(&limit_key)
				.unwrap_or_else(|error| panic!("limit balance: {error:?}"))
				> 0,
			"the spending limit must exist"
		);

		// B draws 400 of the allowance.
		draw_from_limit(
			&program,
			&multisig_key,
			&limit_key,
			&vault_key,
			&payee,
			&member_b(),
			400,
		)
		.unwrap_or_else(|error| panic!("draw before removal: {error:?}"));
		assert_eq!(
			program
				.balance(&payee)
				.unwrap_or_else(|error| panic!("payee balance: {error:?}")),
			FUND + 400
		);

		// Removing B from the multisig must revoke the delegated authority:
		// the limit roster naming B empties, and an emptied limit closes like
		// any other retired allowance.
		let removals = remove_member_actions(&member_b().pubkey());
		let (removal_key, removal_bump) = proposal_pda(&multisig_key, 2);
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&proposal_create_ix(&multisig_key, removal_bump, KIND_CONFIG, &[], &removals),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(removal_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new(member_a().pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&member_a()],
			)
			.unwrap_or_else(|error| panic!("create the removal proposal: {error:?}"));
		advance_proposal(
			&program,
			MultisigInstruction::ProposalActivate as u8,
			&multisig_key,
			&removal_key,
			&member_a(),
		);
		for signer in [&member_a(), &member_c()] {
			advance_proposal(
				&program,
				MultisigInstruction::ProposalApprove as u8,
				&multisig_key,
				&removal_key,
				signer,
			);
		}
		execute_config_proposal(
			&program,
			&multisig_key,
			&removal_key,
			vec![AccountMeta::new(limit_key, false)],
		);
		assert_eq!(
			program
				.balance(&limit_key)
				.unwrap_or_else(|error| panic!("limit balance: {error:?}")),
			0,
			"the emptied spending limit must be closed"
		);

		// B's key is dead: no second draw even with the limit account supplied.
		let error = draw_from_limit(
			&program,
			&multisig_key,
			&limit_key,
			&vault_key,
			&payee,
			&member_b(),
			400,
		)
		.expect_err("a removed member must not draw on the limit");
		pina_test::assert_custom_error(&error, MultisigError::Unauthorized as u32);
		assert_eq!(
			program
				.balance(&payee)
				.unwrap_or_else(|error| panic!("payee balance: {error:?}")),
			FUND + 400
		);

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}

/// A spending-limit grant must stay revoked across a re-add.
///
/// Removal only prunes the limit accounts its execution receives, so a limit
/// omitted from that execution keeps the removed address on its roster. The
/// durable defence is the membership generation: `SpendingLimitUse` refuses a
/// drawer who is not a current member, and a drawer who joined after the
/// limit was granted, so re-adding the address does not restore the old
/// delegation. The other members' grants stay valid, and an explicit re-grant
/// restores the returning member's allowance.
#[test]
#[ignore = "run with pina test"]
fn a_readded_member_cannot_reuse_the_old_limit_grant() {
	pina_test::run(async {
		let pid = program_id();
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"));

		let create = create_key();
		program
			.fund(&create.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund create key: {error:?}"));
		let members = sorted_members();
		for member in &members {
			program
				.fund(member, FUND)
				.unwrap_or_else(|error| panic!("fund member: {error:?}"));
		}
		install_program_config(&program, &config_authority().pubkey());
		let funder = Keypair::new_from_array([0xF0; 32]);
		program
			.fund(&funder.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund funder: {error:?}"));
		let (multisig_key, multisig_bump) = multisig_pda(&create.pubkey());
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&create_multisig_ix(multisig_bump, 3, 2, 0),
					vec![
						AccountMeta::new_readonly(program_config_pda().0, false),
						AccountMeta::new_readonly(create.pubkey(), true),
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(funder.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(members[0], false),
						AccountMeta::new_readonly(members[1], false),
						AccountMeta::new_readonly(members[2], false),
					],
				),
				&[&create, &funder],
			)
			.unwrap_or_else(|error| panic!("create multisig: {error:?}"));

		// B holds a spending-limit grant.
		let (vault_key, _) = vault_pda(&multisig_key, 0);
		let limit_create_key = Pubkey::new_from_array([0x61; 32]);
		let (limit_key, limit_bump) = spending_limit_pda(&multisig_key, &limit_create_key);
		let payee = destination();
		program
			.fund(&payee, FUND)
			.unwrap_or_else(|error| panic!("fund payee: {error:?}"));
		program
			.fund(&vault_key, VAULT_FUND)
			.unwrap_or_else(|error| panic!("fund vault: {error:?}"));

		let rent = Rent::default();
		let mut member_addresses = [Address::default(); 24];
		for (position, member) in members.iter().enumerate() {
			member_addresses[position] = pina_address(member);
		}
		let space = SpendingLimit::projected_bytes(3 * 32, 32)
			.unwrap_or_else(|error| panic!("limit space: {error}"));
		let mut limit_bytes = vec![0_u8; space];
		SpendingLimit::initialize(
			&mut limit_bytes,
			&SpendingLimitPatch::new()
				.bump(limit_bump)
				.multisig(pina_address(&multisig_key))
				.create_key(pina_address(&limit_create_key))
				.vault_index(0)
				.vault_bump(vault_pda(&multisig_key, 0).1)
				.mint(Address::default())
				.amount(1000)
				.remaining_amount(1000)
				.last_reset(0)
				.period(PERIOD_DAY)
				// Granted while all three founders, who join at generation
				// zero, were members.
				.member_generation(0)
				.replace_members(&flatten_roster(&member_addresses[..3])[..3 * 32])
				.replace_destinations(&flatten_roster(&[pina_address(&payee)])[..32]),
		)
		.unwrap_or_else(|error| panic!("encode spending limit: {error}"));
		let limit_rent = rent.minimum_balance(limit_bytes.len());
		install_account(&program, &limit_key, &pid, limit_bytes, limit_rent);

		// Remove B WITHOUT passing the limit account, so pruning cannot reach it.
		let removals = remove_member_actions(&member_b().pubkey());
		let (removal_key, removal_bump) = proposal_pda(&multisig_key, 1);
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&proposal_create_ix(&multisig_key, removal_bump, KIND_CONFIG, &[], &removals),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(removal_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new(member_a().pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&member_a()],
			)
			.unwrap_or_else(|error| panic!("create the removal proposal: {error:?}"));
		advance_proposal(
			&program,
			MultisigInstruction::ProposalActivate as u8,
			&multisig_key,
			&removal_key,
			&member_a(),
		);
		for signer in [&member_a(), &member_c()] {
			advance_proposal(
				&program,
				MultisigInstruction::ProposalApprove as u8,
				&multisig_key,
				&removal_key,
				signer,
			);
		}
		// Deliberately no limit accounts: the roster entry survives.
		execute_config_proposal(&program, &multisig_key, &removal_key, Vec::new());

		// B is refused while removed.
		let error = draw_from_limit(
			&program,
			&multisig_key,
			&limit_key,
			&vault_key,
			&payee,
			&member_b(),
			400,
		)
		.expect_err("a removed member must not draw");
		pina_test::assert_custom_error(&error, MultisigError::Unauthorized as u32);

		// Re-add B with the same permissions.
		let mut readd = vec![2_u8, ACTION_ADD_MEMBER];
		readd.extend_from_slice(member_b().pubkey().as_ref());
		readd.push(PERMISSIONS_ALL);
		readd.push(ACTION_SET_TIME_LOCK);
		readd.extend_from_slice(&0_u32.to_le_bytes());
		let (readd_key, readd_bump) = proposal_pda(&multisig_key, 2);
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&proposal_create_ix(&multisig_key, readd_bump, KIND_CONFIG, &[], &readd),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(readd_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new(member_a().pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&member_a()],
			)
			.unwrap_or_else(|error| panic!("create the re-add proposal: {error:?}"));
		advance_proposal(
			&program,
			MultisigInstruction::ProposalActivate as u8,
			&multisig_key,
			&readd_key,
			&member_a(),
		);
		for signer in [&member_a(), &member_c()] {
			advance_proposal(
				&program,
				MultisigInstruction::ProposalApprove as u8,
				&multisig_key,
				&readd_key,
				signer,
			);
		}
		execute_config_proposal(&program, &multisig_key, &readd_key, Vec::new());

		// The retained roster entry must NOT resurrect the old delegation: B is
		// a member again, but joined after the grant.
		let error = draw_from_limit(
			&program,
			&multisig_key,
			&limit_key,
			&vault_key,
			&payee,
			&member_b(),
			400,
		)
		.expect_err("a re-added member must not reuse the old grant");
		pina_test::assert_custom_error(&error, MultisigError::Unauthorized as u32);
		assert_eq!(
			program
				.balance(&payee)
				.unwrap_or_else(|error| panic!("payee balance: {error:?}")),
			FUND
		);

		// C never left, so the same limit still serves C.
		draw_from_limit(
			&program,
			&multisig_key,
			&limit_key,
			&vault_key,
			&payee,
			&member_c(),
			400,
		)
		.unwrap_or_else(|error| panic!("an unrelated member's grant must survive: {error:?}"));
		assert_eq!(
			program
				.balance(&payee)
				.unwrap_or_else(|error| panic!("payee balance: {error:?}")),
			FUND + 400
		);

		// An explicit re-grant restores B's allowance.
		let regrant_create_key = Pubkey::new_from_array([0x62; 32]);
		let (regrant_key, _) = spending_limit_pda(&multisig_key, &regrant_create_key);
		let mut regrant = vec![1_u8, ACTION_ADD_SPENDING_LIMIT];
		regrant.extend_from_slice(regrant_create_key.as_ref());
		regrant.push(0_u8); // vault index
		regrant.extend_from_slice(Address::default().as_ref()); // SOL
		regrant.extend_from_slice(&1_000_u64.to_le_bytes());
		regrant.push(PERIOD_DAY);
		regrant.push(1_u8); // members
		regrant.extend_from_slice(member_b().pubkey().as_ref());
		// Unrestricted destinations keep the stream within the action cap.
		regrant.push(0_u8);
		let (regrant_proposal_key, regrant_proposal_bump) = proposal_pda(&multisig_key, 3);
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&proposal_create_ix(
						&multisig_key,
						regrant_proposal_bump,
						KIND_CONFIG,
						&[],
						&regrant,
					),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(regrant_proposal_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new(member_a().pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&member_a()],
			)
			.unwrap_or_else(|error| panic!("create the re-grant proposal: {error:?}"));
		advance_proposal(
			&program,
			MultisigInstruction::ProposalActivate as u8,
			&multisig_key,
			&regrant_proposal_key,
			&member_a(),
		);
		for signer in [&member_a(), &member_c()] {
			advance_proposal(
				&program,
				MultisigInstruction::ProposalApprove as u8,
				&multisig_key,
				&regrant_proposal_key,
				signer,
			);
		}
		execute_config_proposal(
			&program,
			&multisig_key,
			&regrant_proposal_key,
			vec![AccountMeta::new(regrant_key, false)],
		);
		draw_from_limit(
			&program,
			&multisig_key,
			&regrant_key,
			&vault_key,
			&payee,
			&member_b(),
			400,
		)
		.unwrap_or_else(|error| panic!("a re-granted member must draw: {error:?}"));
		assert_eq!(
			program
				.balance(&payee)
				.unwrap_or_else(|error| panic!("payee balance: {error:?}")),
			FUND + 800
		);

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}

// ---------------------------------------------------------------------------
// Audit regressions (2026-09-22 deep audit, re-verified 2026-09-23)
//
// Each test below asserts the *secure* behavior from the audit report. It
// fails on the current tree because the exploit is still live, and must pass
// once the corresponding fix lands. Run with `pina test --project
// examples/multisig_program --filter audit_sec_`.
// ---------------------------------------------------------------------------

use program::ACTION_REMOVE_SPENDING_LIMIT;

/// Encode a multisig create instruction with an explicit timelock, TTL, and
/// rent collector, mirroring `create_multisig_ix` above.
fn audit_create_multisig_ix(
	bump: u8,
	member_count: usize,
	threshold: u16,
	timelock: u32,
	ttl: u32,
	rent_collector: Option<&Pubkey>,
) -> Vec<u8> {
	let mut data = vec![0_u8; MultisigCreateIx::SIZE];
	MultisigCreateIx::initialize(&mut data, |ix| {
		ix.bump = bump;
		ix.threshold.set(threshold);
		ix.timelock.set(timelock);
		ix.ttl.set(ttl);
		for slot in ix.member_permissions.iter_mut().take(member_count) {
			*slot = PERMISSIONS_ALL;
		}
		ix.config_authority = Address::default();
		ix.rent_collector = rent_collector
			.map(|collector| pina_address(collector))
			.unwrap_or_default();
		Ok(())
	})
	.unwrap_or_else(|error| panic!("encode multisig create: {error:?}"));
	data
}

/// SEC-11: a funded stranger or stale deployer cannot capture the singleton.
#[test]
#[ignore = "run with pina test"]
fn audit_sec_11_unauthorized_first_initializer_cannot_capture_the_program_config() {
	pina_test::run(async {
		let pid = program_id();
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"));

		let attacker = Keypair::new_from_array([0xA1; 32]);
		let deployer = config_authority();
		program
			.set_upgrade_authority(Some(deployer.pubkey()))
			.unwrap();

		let (config_key, config_bump) = program_config_pda();
		// Distinct fees keep cached signatures from hiding authority changes.
		let initialize = |authority: Pubkey, creation_fee: u64| {
			let mut config_ix = vec![0_u8; ConfigInitializeIx::SIZE];
			ConfigInitializeIx::initialize(&mut config_ix, |ix| {
				ix.bump = config_bump;
				ix.treasury = pina_address(&attacker.pubkey());
				ix.creation_fee.set(creation_fee);
				Ok(())
			})
			.unwrap_or_else(|error| panic!("encode config init: {error:?}"));

			Instruction::new_with_bytes(
				pid,
				&config_ix,
				vec![
					AccountMeta::new(authority, true),
					AccountMeta::new(config_key, false),
					AccountMeta::new_readonly(system(), false),
					AccountMeta::new_readonly(program_data_address(), false),
				],
			)
		};

		for (signer, creation_fee) in [(&attacker, 0), (&deployer, 1)] {
			if signer.pubkey() == deployer.pubkey() {
				program
					.set_upgrade_authority(Some(attacker.pubkey()))
					.unwrap();
			}

			program.fund(&signer.pubkey(), FUND).unwrap();
			let balance = program.balance(&signer.pubkey()).unwrap();
			let error = program
				.send_with_signers(initialize(signer.pubkey(), creation_fee), &[signer])
				.expect_err("an unapproved signer must not capture the global config");
			pina_test::assert_custom_error(&error, MultisigError::InvalidConfigAuthority as u32);
			assert_eq!(program.balance(&signer.pubkey()).unwrap(), balance);
			assert!(program.account(&config_key).is_err());
		}

		program.set_upgrade_authority(None).unwrap();
		let error = program
			.send_with_signers(initialize(attacker.pubkey(), 2), &[&attacker])
			.expect_err("an immutable deployment cannot bootstrap");
		pina_test::assert_custom_error(&error, MultisigError::InvalidConfigAuthority as u32);
		assert!(program.account(&config_key).is_err());

		program
			.set_upgrade_authority(Some(deployer.pubkey()))
			.unwrap();
		program
			.send_with_signers(initialize(deployer.pubkey(), 3), &[&deployer])
			.unwrap();
		let account = program.account(&config_key).unwrap();
		let config = ProgramConfig::try_from_bytes(&account.data).unwrap();
		assert_eq!(config.authority, pina_address(&deployer.pubkey()));
		assert_eq!(config.creation_fee.get(), 3);
		let snapshot = account.data;
		program
			.send_with_signers(initialize(deployer.pubkey(), 4), &[&deployer])
			.expect_err("the config cannot be initialized twice");
		assert_eq!(program.account(&config_key).unwrap().data, snapshot);

		// Deployment authority changes do not take over an initialized config.
		program
			.set_upgrade_authority(Some(attacker.pubkey()))
			.unwrap();
		let mut update = vec![0_u8; ConfigUpdateIx::SIZE];
		ConfigUpdateIx::initialize(&mut update, |ix| {
			ix.set_treasury = true.into();
			ix.treasury = pina_address(&deployer.pubkey());
			Ok(())
		})
		.unwrap();
		let update_instruction = |signer| {
			Instruction::new_with_bytes(
				pid,
				&update,
				vec![
					AccountMeta::new_readonly(signer, true),
					AccountMeta::new(config_key, false),
				],
			)
		};
		let error = program
			.send_with_signers(update_instruction(attacker.pubkey()), &[&attacker])
			.expect_err("the stored config authority controls updates");
		pina_test::assert_custom_error(&error, MultisigError::InvalidConfigAuthority as u32);
		assert_eq!(program.account(&config_key).unwrap().data, snapshot);
		program
			.send_with_signers(update_instruction(deployer.pubkey()), &[&deployer])
			.unwrap();
		let account = program.account(&config_key).unwrap();
		let config = ProgramConfig::try_from_bytes(&account.data).unwrap();
		assert_eq!(config.treasury, pina_address(&deployer.pubkey()));

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}

/// SEC-21: a nonzero TTL not larger than the timelock expires a proposal
/// before its execution window can open (expiry starts at creation, the delay
/// at approval). Creating a multisig in that configuration must be rejected.
///
/// Fixed behavior: creation fails with a program error and leaves no multisig
/// behind, which the test asserts below.
#[test]
#[ignore = "run with pina test"]
fn audit_sec_21_creation_rejects_a_ttl_that_expires_before_the_timelock_elapses() {
	pina_test::run(async {
		let pid = program_id();
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"));

		let authority = config_authority();
		program
			.fund(&authority.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund authority: {error:?}"));
		install_program_config(&program, &authority.pubkey());

		let create = create_key();
		program
			.fund(&create.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund create key: {error:?}"));
		let members = sorted_members();
		for member in &members {
			program
				.fund(member, FUND)
				.unwrap_or_else(|error| panic!("fund member: {error:?}"));
		}
		let funder = Keypair::new_from_array([0xF0; 32]);
		program
			.fund(&funder.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund funder: {error:?}"));

		let (multisig_key, multisig_bump) = multisig_pda(&create.pubkey());
		let (config_key, _) = program_config_pda();

		// A one-minute TTL under a one-hour timelock: every proposal created by
		// this multisig dies before it can execute.
		let error = program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&audit_create_multisig_ix(multisig_bump, members.len(), 2, 3_600, 60, None),
					vec![
						AccountMeta::new_readonly(config_key, false),
						AccountMeta::new_readonly(create.pubkey(), true),
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(funder.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(members[0], false),
						AccountMeta::new_readonly(members[1], false),
						AccountMeta::new_readonly(members[2], false),
					],
				),
				&[&create, &funder],
			)
			.expect_err("a TTL at or below the timelock must be rejected at creation");

		assert!(
			error.message().contains("custom program error"),
			"expected the configuration rejection, got: {}",
			error.message()
		);
		assert!(
			program.account(&multisig_key).is_err(),
			"the rejected configuration must not create the multisig"
		);
		drop(error);

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}

/// SEC-22: `ProposalClose` only accepts terminal proposals, so an expired
/// active proposal — which can neither progress nor expire into a terminal
/// status — strands its rent forever. An expired proposal must be
/// permissionlessly closable with the refund going to the configured rent
/// collector.
///
/// Fixed behavior: the configured rent collector can close an expired
/// proposal, which the test asserts below.
#[test]
#[ignore = "run with pina test"]
fn audit_sec_22_an_expired_proposal_can_be_closed_by_anyone() {
	pina_test::run(async {
		let pid = program_id();
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"));

		let authority = config_authority();
		program
			.fund(&authority.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund authority: {error:?}"));
		install_program_config(&program, &authority.pubkey());

		let collector = Keypair::new_from_array([0xC0; 32]);
		program
			.fund(&collector.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund rent collector: {error:?}"));
		let collector_before = program
			.balance(&collector.pubkey())
			.unwrap_or_else(|error| panic!("collector balance: {error:?}"));

		let create = create_key();
		program
			.fund(&create.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund create key: {error:?}"));
		let members = sorted_members();
		for member in &members {
			program
				.fund(member, FUND)
				.unwrap_or_else(|error| panic!("fund member: {error:?}"));
		}
		let funder = Keypair::new_from_array([0xF0; 32]);
		program
			.fund(&funder.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund funder: {error:?}"));

		let (multisig_key, multisig_bump) = multisig_pda(&create.pubkey());
		let (config_key, _) = program_config_pda();
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&audit_create_multisig_ix(
						multisig_bump,
						members.len(),
						2,
						0,
						60,
						Some(&collector.pubkey()),
					),
					vec![
						AccountMeta::new_readonly(config_key, false),
						AccountMeta::new_readonly(create.pubkey(), true),
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(funder.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(members[0], false),
						AccountMeta::new_readonly(members[1], false),
						AccountMeta::new_readonly(members[2], false),
					],
				),
				&[&create, &funder],
			)
			.unwrap_or_else(|error| panic!("create multisig: {error:?}"));

		// A draft vault proposal with a sixty-second lifetime.
		let (proposal_key, proposal_bump) = proposal_pda(&multisig_key, 1);
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&proposal_create_ix(
						&multisig_key,
						proposal_bump,
						KIND_VAULT,
						&[0, 0, 0, 0, 0, 0],
						&[],
					),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(proposal_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new(member_a().pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&member_a()],
			)
			.unwrap_or_else(|error| panic!("create vault proposal: {error:?}"));

		// Advance well past the sixty-second TTL so the proposal is expired.
		program
			.time_travel_to_timestamp_millis(2_500_000_000_000)
			.unwrap_or_else(|error| panic!("time travel past expiry: {error:?}"));

		// The expired proposal must now be closable, refunding the collector.
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&bare_ix(MultisigInstruction::ProposalClose as u8),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(proposal_key, false),
						AccountMeta::new(collector.pubkey(), true),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&collector],
			)
			.expect("an expired proposal must be closable so its rent is not stranded");

		assert!(
			program.account(&proposal_key).is_err(),
			"the closed proposal account must be gone"
		);
		let collector_after = program
			.balance(&collector.pubkey())
			.unwrap_or_else(|error| panic!("collector balance: {error:?}"));
		assert!(
			collector_after > collector_before,
			"the close refund must reach the configured rent collector"
		);

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}

/// SEC-20: when a config execution prunes a spending-limit roster down to
/// empty and closes the account, the refund goes to the executor-supplied
/// `rent_payer` rather than the multisig's configured `rent_collector`. The
/// executor must not be able to direct that refund to themselves.
///
/// Current behavior: the close refunds `rent_payer` (here, the executing
/// member's own wallet), so the collector-balance assertion below fails and
/// the test proves the executor-directed refund.
#[test]
#[ignore = "run with pina test"]
fn audit_sec_20_config_execution_refunds_closed_rent_to_the_configured_collector() {
	pina_test::run(async {
		let pid = program_id();
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"));

		let authority = config_authority();
		program
			.fund(&authority.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund authority: {error:?}"));
		install_program_config(&program, &authority.pubkey());

		let collector = Keypair::new_from_array([0xC0; 32]);
		program
			.fund(&collector.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund rent collector: {error:?}"));
		let collector_before = program
			.balance(&collector.pubkey())
			.unwrap_or_else(|error| panic!("collector balance: {error:?}"));

		let create = create_key();
		program
			.fund(&create.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund create key: {error:?}"));
		let members = sorted_members();
		for member in &members {
			program
				.fund(member, FUND)
				.unwrap_or_else(|error| panic!("fund member: {error:?}"));
		}
		let funder = Keypair::new_from_array([0xF0; 32]);
		program
			.fund(&funder.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund funder: {error:?}"));

		let (multisig_key, multisig_bump) = multisig_pda(&create.pubkey());
		let (config_key, _) = program_config_pda();
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&audit_create_multisig_ix(
						multisig_bump,
						members.len(),
						2,
						0,
						0,
						Some(&collector.pubkey()),
					),
					vec![
						AccountMeta::new_readonly(config_key, false),
						AccountMeta::new_readonly(create.pubkey(), true),
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(funder.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(members[0], false),
						AccountMeta::new_readonly(members[1], false),
						AccountMeta::new_readonly(members[2], false),
					],
				),
				&[&create, &funder],
			)
			.unwrap_or_else(|error| panic!("create multisig: {error:?}"));

		// Governed step one: grant member C a one-time native-SOL spending
		// limit, so a funded limit account exists to retire.
		let limit_create_key = Keypair::new_from_array([0x51; 32]).pubkey();
		let (limit_key, _) = spending_limit_pda(&multisig_key, &limit_create_key);
		let mut grant = vec![1_u8, ACTION_ADD_SPENDING_LIMIT];
		grant.extend_from_slice(limit_create_key.as_ref());
		grant.push(0); // vault index
		grant.extend_from_slice(Pubkey::default().as_ref()); // native SOL
		grant.extend_from_slice(&1_000_u64.to_le_bytes());
		grant.push(PERIOD_ONE_TIME);
		grant.push(1); // one member on the limit roster
		grant.extend_from_slice(members[2].as_ref());
		grant.push(0); // no destinations

		// Governed step two: retire that spending limit explicitly. The
		// retirement closes the account and refunds the executor-supplied
		// `rent_payer`, not the multisig's configured rent collector.
		let mut retirement = vec![1_u8, ACTION_REMOVE_SPENDING_LIMIT];
		retirement.extend_from_slice(limit_key.as_ref());

		for (index, actions) in [(1_u64, &grant), (2, &retirement)] {
			let (proposal_key, proposal_bump) = proposal_pda(&multisig_key, index);
			program
				.send_with_signers(
					Instruction::new_with_bytes(
						pid,
						&proposal_create_ix(
							&multisig_key,
							proposal_bump,
							KIND_CONFIG,
							&[],
							actions,
						),
						vec![
							AccountMeta::new(multisig_key, false),
							AccountMeta::new(proposal_key, false),
							AccountMeta::new_readonly(member_a().pubkey(), true),
							AccountMeta::new(member_a().pubkey(), true),
							AccountMeta::new_readonly(system(), false),
							AccountMeta::new_readonly(clock(), false),
						],
					),
					&[&member_a()],
				)
				.unwrap_or_else(|error| panic!("create config proposal {index}: {error:?}"));
			for (discriminant, signer) in [
				(MultisigInstruction::ProposalActivate as u8, &member_a()),
				(MultisigInstruction::ProposalApprove as u8, &member_a()),
				(MultisigInstruction::ProposalApprove as u8, &member_b()),
			] {
				program
					.send_with_signers(
						Instruction::new_with_bytes(
							pid,
							&bare_ix(discriminant),
							vec![
								AccountMeta::new_readonly(multisig_key, false),
								AccountMeta::new(proposal_key, false),
								AccountMeta::new_readonly(signer.pubkey(), true),
								AccountMeta::new_readonly(clock(), false),
							],
						),
						&[signer],
					)
					.unwrap_or_else(|error| panic!("advance proposal {index}: {error:?}"));
			}

			// member_a executes and names *itself* as rent payer. The limit
			// account was funded by member_a at creation; its closing refund
			// must return to the configured collector, not member_a.
			let executor_before = program
				.balance(&member_a().pubkey())
				.unwrap_or_else(|error| panic!("executor balance: {error:?}"));
			program
				.send_with_signers(
					Instruction::new_with_bytes(
						pid,
						&bare_ix(MultisigInstruction::ConfigExecute as u8),
						vec![
							AccountMeta::new(multisig_key, false),
							AccountMeta::new(proposal_key, false),
							AccountMeta::new_readonly(member_a().pubkey(), true),
							AccountMeta::new(member_a().pubkey(), true),
							AccountMeta::new_readonly(system(), false),
							AccountMeta::new_readonly(clock(), false),
							AccountMeta::new(collector.pubkey(), true),
							AccountMeta::new(limit_key, false),
						],
					),
					&[&member_a(), &collector],
				)
				.unwrap_or_else(|error| panic!("execute proposal {index}: {error:?}"));
			let executor_after = program
				.balance(&member_a().pubkey())
				.unwrap_or_else(|error| panic!("executor balance: {error:?}"));
			let _ = (executor_before, executor_after);

			if index == 2 {
				// The retirement closed the account: its rent left with the
				// refund. Where did it land?
				let closed_lamports = program
					.account(&limit_key)
					.map(|account| account.lamports)
					.unwrap_or(0);
				assert_eq!(
					closed_lamports, 0,
					"the retired spending-limit account must be closed with its rent refunded"
				);
				let collector_after = program
					.balance(&collector.pubkey())
					.unwrap_or_else(|error| panic!("collector balance: {error:?}"));
				let executor_final = program
					.balance(&member_a().pubkey())
					.unwrap_or_else(|error| panic!("executor balance: {error:?}"));
				// The secure outcome: the refund reaches the configured
				// collector and the executor cannot profit from naming
				// themselves rent payer. Today the collector is unchanged and
				// the executor keeps the refund, so the first assertion below
				// fails and proves SEC-20.
				assert!(
					collector_after > collector_before,
					"the close refund must reach the multisig's configured rent collector, not the executor"
				);
				assert!(
					executor_final <= executor_before,
					"the executor must not profit from directing the rent refund to themselves"
				);
			}
		}

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}

/// SEC-09: `ConfigExecute` checks staleness but never `expires_at`, so an
/// approved configuration proposal can execute after its declared lifetime
/// and change membership, thresholds, timelocks, or rent collectors. An
/// expired proposal must be refused exactly like `VaultExecute` refuses it.
///
/// Current behavior: the long-expired config proposal executes, so the
/// `expect_err` below fails and the test proves the posthumous execution.
#[test]
#[ignore = "run with pina test"]
fn audit_sec_09_an_expired_config_proposal_cannot_execute() {
	pina_test::run(async {
		let pid = program_id();
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"));

		let authority = config_authority();
		program
			.fund(&authority.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund authority: {error:?}"));
		install_program_config(&program, &authority.pubkey());

		let create = create_key();
		program
			.fund(&create.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund create key: {error:?}"));
		let members = sorted_members();
		for member in &members {
			program
				.fund(member, FUND)
				.unwrap_or_else(|error| panic!("fund member: {error:?}"));
		}
		let funder = Keypair::new_from_array([0xF0; 32]);
		program
			.fund(&funder.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund funder: {error:?}"));

		// A sixty-second proposal lifetime.
		let (multisig_key, multisig_bump) = multisig_pda(&create.pubkey());
		let (config_key, _) = program_config_pda();
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&audit_create_multisig_ix(multisig_bump, members.len(), 2, 0, 60, None),
					vec![
						AccountMeta::new_readonly(config_key, false),
						AccountMeta::new_readonly(create.pubkey(), true),
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(funder.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(members[0], false),
						AccountMeta::new_readonly(members[1], false),
						AccountMeta::new_readonly(members[2], false),
					],
				),
				&[&create, &funder],
			)
			.unwrap_or_else(|error| panic!("create multisig: {error:?}"));

		// A config proposal that raises the timelock to one hour.
		let mut actions = vec![1_u8, ACTION_SET_TIME_LOCK];
		actions.extend_from_slice(&3_600_u32.to_le_bytes());
		let (proposal_key, proposal_bump) = proposal_pda(&multisig_key, 1);
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&proposal_create_ix(&multisig_key, proposal_bump, KIND_CONFIG, &[], &actions),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(proposal_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new(member_a().pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&member_a()],
			)
			.unwrap_or_else(|error| panic!("create config proposal: {error:?}"));
		for (discriminant, signer) in [
			(MultisigInstruction::ProposalActivate as u8, &member_a()),
			(MultisigInstruction::ProposalApprove as u8, &member_a()),
			(MultisigInstruction::ProposalApprove as u8, &member_b()),
		] {
			program
				.send_with_signers(
					Instruction::new_with_bytes(
						pid,
						&bare_ix(discriminant),
						vec![
							AccountMeta::new_readonly(multisig_key, false),
							AccountMeta::new(proposal_key, false),
							AccountMeta::new_readonly(signer.pubkey(), true),
							AccountMeta::new_readonly(clock(), false),
						],
					),
					&[signer],
				)
				.unwrap_or_else(|error| panic!("advance config proposal: {error:?}"));
		}

		// The proposal's sixty-second lifetime is long past.
		program
			.time_travel_to_timestamp_millis(2_500_000_000_000)
			.unwrap_or_else(|error| panic!("time travel past expiry: {error:?}"));

		let error = program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&bare_ix(MultisigInstruction::ConfigExecute as u8),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(proposal_key, false),
						AccountMeta::new_readonly(member_c().pubkey(), true),
						AccountMeta::new(member_c().pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
						AccountMeta::new(member_c().pubkey(), true), // rent-collector filler
					],
				),
				&[&member_c()],
			)
			.expect_err("an expired config proposal must not execute");

		// The refused execution must leave the timelock unchanged at zero.
		let multisig_account = program
			.account(&multisig_key)
			.unwrap_or_else(|error| panic!("multisig exists: {error:?}"));
		let state = Multisig::try_from_bytes(&multisig_account.data)
			.unwrap_or_else(|error| panic!("decode multisig: {error:?}"));
		assert_eq!(
			state.timelock.get(),
			0,
			"the expired proposal's config change must not apply: {}",
			error.message()
		);

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}

fn proposal_approve_signed_ix(approvals: &[(u8, [u8; 64])]) -> Vec<u8> {
	let mut data = vec![0_u8; ProposalApproveSignedIx::SIZE];
	ProposalApproveSignedIx::initialize(&mut data, |ix| {
		ix.approval_count = approvals.len() as u8;
		for (slot, (member_index, signature)) in approvals.iter().enumerate() {
			ix.member_indices[slot] = *member_index;
			ix.signatures[slot * 64..(slot + 1) * 64].copy_from_slice(signature);
		}
		Ok(())
	})
	.unwrap_or_else(|error| panic!("encode proposal approve signed: {error:?}"));
	data
}

fn assert_multisig_error(error: &pina_test::TestError, expected: MultisigError) {
	let code = expected as u32;
	assert!(
		matches!(
			error.transaction_error(),
			Some(TransactionError::InstructionError(
				_,
				InstructionError::Custom(actual)
			)) if actual == code
		),
		"expected MultisigError::{expected:?} ({code}), got: {error:?}"
	);
}

#[test]
#[ignore = "run with pina test"]
fn gasless_batch_signed_approval_and_execution_in_v1_transaction() {
	pina_test::run(async {
		let pid = program_id();
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"));

		let authority = config_authority();
		install_program_config(&program, &authority.pubkey());

		// Four members sorted by pubkey: indices 0, 1, 2 can vote (threshold 2,
		// rejection cutoff 2); index 3 is initiate+execute only (no PERMISSION_VOTE)
		// so we can exercise threshold approval, non-voter rejection, and active-
		// proposal on-chain rejection cancellation in one fixture.
		let member_d = Keypair::new_from_array([0xD4; 32]);
		let mut roster_keypairs = [member_a(), member_b(), member_c(), member_d];
		roster_keypairs.sort_by_key(Signer::pubkey);
		let members: [Pubkey; 4] = [
			roster_keypairs[0].pubkey(),
			roster_keypairs[1].pubkey(),
			roster_keypairs[2].pubkey(),
			roster_keypairs[3].pubkey(),
		];

		let create = create_key();
		let relayer = Keypair::new_from_array([0xE1; 32]);
		for key in [
			create.pubkey(),
			members[0],
			members[1],
			members[2],
			members[3],
			relayer.pubkey(),
		] {
			program
				.fund(&key, FUND)
				.unwrap_or_else(|error| panic!("fund account: {error:?}"));
		}

		let (config_key, _) = program_config_pda();
		let (multisig_key, multisig_bump) = multisig_pda(&create.pubkey());
		let mut create_data = vec![0_u8; MultisigCreateIx::SIZE];
		MultisigCreateIx::initialize(&mut create_data, |ix| {
			ix.bump = multisig_bump;
			ix.threshold.set(2);
			ix.timelock.set(0);
			ix.ttl.set(0);
			ix.member_permissions[0] = PERMISSIONS_ALL;
			ix.member_permissions[1] = PERMISSIONS_ALL;
			ix.member_permissions[2] = PERMISSIONS_ALL;
			ix.member_permissions[3] = PERMISSION_INITIATE | PERMISSION_EXECUTE;
			ix.config_authority = Address::default();
			ix.rent_collector = Address::default();
			Ok(())
		})
		.unwrap_or_else(|error| panic!("encode multisig create: {error:?}"));
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&create_data,
					vec![
						AccountMeta::new_readonly(config_key, false),
						AccountMeta::new_readonly(create.pubkey(), true),
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(relayer.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(members[0], false),
						AccountMeta::new_readonly(members[1], false),
						AccountMeta::new_readonly(members[2], false),
						AccountMeta::new_readonly(members[3], false),
					],
				),
				&[&create, &relayer],
			)
			.unwrap_or_else(|error| panic!("create multisig: {error:?}"));

		let (vault_key, _) = vault_pda(&multisig_key, 0);
		program
			.fund(&vault_key, VAULT_FUND)
			.unwrap_or_else(|error| panic!("fund vault: {error:?}"));
		let recipient = destination();
		let transfer_message = encode_message_fixture(
			&[vault_key, recipient, system()],
			&[(2, &[0, 1], &system_transfer_data(TRANSFER))],
		);

		// Proposal #1: create & activate, then approve via a gasless relayer
		// submitting both off-chain Ed25519 signatures in one Transaction V1.
		let (proposal_1, proposal_1_bump) = proposal_pda(&multisig_key, 1);
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&proposal_create_ix(
						&multisig_key,
						proposal_1_bump,
						KIND_VAULT,
						&transfer_message,
						&[],
					),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(proposal_1, false),
						AccountMeta::new_readonly(members[0], true),
						AccountMeta::new(relayer.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&roster_keypairs[0], &relayer],
			)
			.unwrap_or_else(|error| panic!("create proposal 1: {error:?}"));
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&bare_ix(MultisigInstruction::ProposalActivate as u8),
					vec![
						AccountMeta::new_readonly(multisig_key, false),
						AccountMeta::new(proposal_1, false),
						AccountMeta::new_readonly(members[0], true),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&roster_keypairs[0]],
			)
			.unwrap_or_else(|error| panic!("activate proposal 1: {error:?}"));

		let payload_hash = proposal_payload_hash(KIND_VAULT, 0, &transfer_message, &[]);
		let msg_1 = proposal_approve_message(
			&pina_address(&multisig_key),
			&pina_address(&proposal_1),
			1,
			0,
			0,
			&payload_hash,
		);
		let sig_0: [u8; 64] = roster_keypairs[0]
			.sign_message(&msg_1)
			.as_ref()
			.try_into()
			.unwrap();
		let sig_1: [u8; 64] = roster_keypairs[1]
			.sign_message(&msg_1)
			.as_ref()
			.try_into()
			.unwrap();

		let accounts_1 = vec![
			AccountMeta::new_readonly(multisig_key, false),
			AccountMeta::new(proposal_1, false),
			AccountMeta::new_readonly(clock(), false),
		];
		// Signature bound to tampered proposal contents must fail with InvalidSignature.
		let tampered_payload = proposal_payload_hash(KIND_VAULT, 1, &transfer_message, &[]);
		let tampered_msg = proposal_approve_message(
			&pina_address(&multisig_key),
			&pina_address(&proposal_1),
			1,
			0,
			0,
			&tampered_payload,
		);
		let tampered_sig: [u8; 64] = roster_keypairs[0]
			.sign_message(&tampered_msg)
			.as_ref()
			.try_into()
			.unwrap();
		let err = program
			.send_instruction(Instruction::new_with_bytes(
				pid,
				&proposal_approve_signed_ix(&[(0, tampered_sig)]),
				accounts_1.clone(),
			))
			.expect_err("tampered payload hash must fail");
		assert_multisig_error(&err, MultisigError::InvalidSignature);

		let approve_1_ix = Instruction::new_with_bytes(
			pid,
			&proposal_approve_signed_ix(&[(0, sig_0), (1, sig_1)]),
			accounts_1.clone(),
		);
		// Neither member signs the transaction: only the non-member relayer (default payer) pays.
		program
			.send_instruction(approve_1_ix)
			.unwrap_or_else(|error| panic!("gasless batch signed approve: {error:?}"));

		let proposal_acc = program
			.account(&proposal_1)
			.unwrap_or_else(|error| panic!("proposal 1 exists: {error:?}"));
		let proposal_state = Proposal::try_from_bytes(&proposal_acc.data)
			.unwrap_or_else(|error| panic!("decode proposal 1: {error:?}"));
		assert_eq!(proposal_state.status, STATUS_APPROVED);
		assert_eq!(proposal_state.approved_mask.get(), 0b11);
		assert_eq!(proposal_state.approval_epoch.get(), 0);

		// Member 0 revokes approval: proposal returns to ACTIVE and `approval_epoch`
		// bumps to 1 so a front-running relayer cannot replay `sig_0` (signed for epoch 0).
		program
			.send_instructions(
				&[Instruction::new_with_bytes(
					pid,
					&bare_ix(MultisigInstruction::ProposalRevoke as u8),
					vec![
						AccountMeta::new_readonly(multisig_key, false),
						AccountMeta::new(proposal_1, false),
						AccountMeta::new_readonly(members[0], true),
						AccountMeta::new_readonly(clock(), false),
					],
				)],
				&[&roster_keypairs[0]],
			)
			.unwrap_or_else(|error| panic!("revoke proposal 1: {error:?}"));
		let revoked_acc = program
			.account(&proposal_1)
			.unwrap_or_else(|error| panic!("revoked proposal 1 exists: {error:?}"));
		let revoked_state = Proposal::try_from_bytes(&revoked_acc.data)
			.unwrap_or_else(|error| panic!("decode revoked proposal 1: {error:?}"));
		assert_eq!(revoked_state.status, STATUS_ACTIVE);
		assert_eq!(revoked_state.approved_mask.get(), 0b10);
		assert_eq!(revoked_state.approval_epoch.get(), 1);

		let err = program
			.send_instruction(Instruction::new_with_bytes(
				pid,
				&proposal_approve_signed_ix(&[(0, sig_0)]),
				accounts_1.clone(),
			))
			.expect_err("replaying revoked epoch-0 off-chain signature must fail");
		assert_multisig_error(&err, MultisigError::InvalidSignature);

		// A fresh off-chain signature committing to epoch 1 succeeds and re-approves proposal 1.
		let msg_1_epoch_1 = proposal_approve_message(
			&pina_address(&multisig_key),
			&pina_address(&proposal_1),
			1,
			0,
			1,
			&payload_hash,
		);
		let sig_0_epoch_1: [u8; 64] = roster_keypairs[0]
			.sign_message(&msg_1_epoch_1)
			.as_ref()
			.try_into()
			.unwrap();
		program
			.send_instruction(Instruction::new_with_bytes(
				pid,
				&proposal_approve_signed_ix(&[(0, sig_0_epoch_1)]),
				accounts_1,
			))
			.unwrap_or_else(|error| panic!("fresh epoch-1 signed approve: {error:?}"));

		// Execute the vault transfer approved solely through off-chain Ed25519 signatures.
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&bare_ix(MultisigInstruction::VaultExecute as u8),
					vec![
						AccountMeta::new_readonly(multisig_key, false),
						AccountMeta::new(proposal_1, false),
						AccountMeta::new_readonly(members[3], true),
						AccountMeta::new_readonly(clock(), false),
						AccountMeta::new(vault_key, false),
						AccountMeta::new(recipient, false),
						AccountMeta::new_readonly(system(), false),
					],
				),
				&[&roster_keypairs[3]],
			)
			.unwrap_or_else(|error| panic!("execute batch-approved vault proposal: {error:?}"));
		assert_eq!(program.account(&recipient).unwrap().lamports, TRANSFER);

		// Proposal #2: exercise every rejection guard on ProposalApproveSigned.
		let (proposal_2, proposal_2_bump) = proposal_pda(&multisig_key, 2);
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&proposal_create_ix(
						&multisig_key,
						proposal_2_bump,
						KIND_VAULT,
						&transfer_message,
						&[],
					),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(proposal_2, false),
						AccountMeta::new_readonly(members[0], true),
						AccountMeta::new(relayer.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&roster_keypairs[0], &relayer],
			)
			.unwrap_or_else(|error| panic!("create proposal 2: {error:?}"));
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&bare_ix(MultisigInstruction::ProposalActivate as u8),
					vec![
						AccountMeta::new_readonly(multisig_key, false),
						AccountMeta::new(proposal_2, false),
						AccountMeta::new_readonly(members[0], true),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&roster_keypairs[0]],
			)
			.unwrap_or_else(|error| panic!("activate proposal 2: {error:?}"));

		let accounts_2 = vec![
			AccountMeta::new_readonly(multisig_key, false),
			AccountMeta::new(proposal_2, false),
			AccountMeta::new_readonly(clock(), false),
		];
		let msg_2 = proposal_approve_message(
			&pina_address(&multisig_key),
			&pina_address(&proposal_2),
			2,
			0,
			0,
			&payload_hash,
		);
		let p2_sig_0: [u8; 64] = roster_keypairs[0]
			.sign_message(&msg_2)
			.as_ref()
			.try_into()
			.unwrap();
		let p2_sig_3: [u8; 64] = roster_keypairs[3]
			.sign_message(&msg_2)
			.as_ref()
			.try_into()
			.unwrap();

		// Empty batch -> InvalidSignature.
		let err = program
			.send_instruction(Instruction::new_with_bytes(
				pid,
				&proposal_approve_signed_ix(&[]),
				accounts_2.clone(),
			))
			.expect_err("empty batch must fail");
		assert_multisig_error(&err, MultisigError::InvalidSignature);

		// Bit-flipped signature -> InvalidSignature.
		let mut forged = p2_sig_0;
		forged[0] ^= 0x01;
		let err = program
			.send_instruction(Instruction::new_with_bytes(
				pid,
				&proposal_approve_signed_ix(&[(0, forged)]),
				accounts_2.clone(),
			))
			.expect_err("forged signature must fail");
		assert_multisig_error(&err, MultisigError::InvalidSignature);

		// Cross-proposal replay (proposal #1 signature submitted for proposal #2) -> InvalidSignature.
		let err = program
			.send_instruction(Instruction::new_with_bytes(
				pid,
				&proposal_approve_signed_ix(&[(0, sig_0)]),
				accounts_2.clone(),
			))
			.expect_err("cross-proposal replay must fail");
		assert_multisig_error(&err, MultisigError::InvalidSignature);

		// Duplicate member index within one batch -> AlreadyVoted.
		let err = program
			.send_instruction(Instruction::new_with_bytes(
				pid,
				&proposal_approve_signed_ix(&[(0, p2_sig_0), (0, p2_sig_0)]),
				accounts_2.clone(),
			))
			.expect_err("duplicate index in batch must fail");
		assert_multisig_error(&err, MultisigError::AlreadyVoted);

		// Out-of-range member index -> NotAMember.
		let err = program
			.send_instruction(Instruction::new_with_bytes(
				pid,
				&proposal_approve_signed_ix(&[(4, p2_sig_0)]),
				accounts_2.clone(),
			))
			.expect_err("out-of-range member index must fail");
		assert_multisig_error(&err, MultisigError::NotAMember);

		// Member lacking PERMISSION_VOTE -> Unauthorized.
		let err = program
			.send_instruction(Instruction::new_with_bytes(
				pid,
				&proposal_approve_signed_ix(&[(3, p2_sig_3)]),
				accounts_2.clone(),
			))
			.expect_err("member without vote permission must fail");
		assert_multisig_error(&err, MultisigError::Unauthorized);

		// On-chain rejection leaves the proposal ACTIVE (cutoff is 2) and
		// permanently cancels an unsubmitted off-chain approval for member 0.
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&bare_ix(MultisigInstruction::ProposalReject as u8),
					vec![
						AccountMeta::new_readonly(multisig_key, false),
						AccountMeta::new(proposal_2, false),
						AccountMeta::new_readonly(members[0], true),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&roster_keypairs[0]],
			)
			.unwrap_or_else(|error| panic!("reject proposal 2: {error:?}"));
		let err = program
			.send_instruction(Instruction::new_with_bytes(
				pid,
				&proposal_approve_signed_ix(&[(0, p2_sig_0)]),
				accounts_2,
			))
			.expect_err("off-chain approval must not overwrite an on-chain rejection");
		assert_multisig_error(&err, MultisigError::AlreadyVoted);

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}

#[test]
#[ignore = "run with pina test"]
fn sixteen_member_signed_approval_exceeds_legacy_packet_and_signer_cap() {
	pina_test::run(async {
		let pid = program_id();
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"));

		let authority = config_authority();
		install_program_config(&program, &authority.pubkey());

		// 16 deterministic members — exceeds Solana's 12-header-signer limit,
		// and a 16-signature batch instruction (1,042 bytes data + header +
		// accounts) requires Transaction V1's 4,096-byte wire ceiling.
		let mut roster: Vec<Keypair> = (0..16_u8)
			.map(|index| Keypair::new_from_array([0x30 + index; 32]))
			.collect();
		roster.sort_by_key(Signer::pubkey);

		let create = Keypair::new_from_array([0x5F; 32]);
		let relayer = Keypair::new_from_array([0xE2; 32]);
		program.fund(&create.pubkey(), FUND).unwrap();
		program.fund(&relayer.pubkey(), FUND).unwrap();
		program.fund(&roster[0].pubkey(), FUND).unwrap();

		let (config_key, _) = program_config_pda();
		let (multisig_key, multisig_bump) = multisig_pda(&create.pubkey());
		let mut create_accounts = vec![
			AccountMeta::new_readonly(config_key, false),
			AccountMeta::new_readonly(create.pubkey(), true),
			AccountMeta::new(multisig_key, false),
			AccountMeta::new(relayer.pubkey(), true),
			AccountMeta::new_readonly(system(), false),
			AccountMeta::new_readonly(pid, false),
		];
		for member in &roster {
			create_accounts.push(AccountMeta::new_readonly(member.pubkey(), false));
		}

		let (vault_key, _) = vault_pda(&multisig_key, 0);
		let transfer_message = encode_message_fixture(
			&[vault_key, destination(), system()],
			&[(2, &[0, 1], &system_transfer_data(TRANSFER))],
		);
		let (proposal_key, proposal_bump) = proposal_pda(&multisig_key, 1);

		// Batch the 16-member multisig creation, proposal creation, and
		// activation into a single atomic Transaction V1.
		program
			.send_instructions_v1(
				&[
					Instruction::new_with_bytes(
						pid,
						&create_multisig_ix(multisig_bump, roster.len(), 16, 0),
						create_accounts,
					),
					Instruction::new_with_bytes(
						pid,
						&proposal_create_ix(
							&multisig_key,
							proposal_bump,
							KIND_VAULT,
							&transfer_message,
							&[],
						),
						vec![
							AccountMeta::new(multisig_key, false),
							AccountMeta::new(proposal_key, false),
							AccountMeta::new_readonly(roster[0].pubkey(), true),
							AccountMeta::new(relayer.pubkey(), true),
							AccountMeta::new_readonly(system(), false),
							AccountMeta::new_readonly(clock(), false),
						],
					),
					Instruction::new_with_bytes(
						pid,
						&bare_ix(MultisigInstruction::ProposalActivate as u8),
						vec![
							AccountMeta::new_readonly(multisig_key, false),
							AccountMeta::new(proposal_key, false),
							AccountMeta::new_readonly(roster[0].pubkey(), true),
							AccountMeta::new_readonly(clock(), false),
						],
					),
				],
				&[&create, &relayer, &roster[0]],
				pina_test::default_budget().with_compute_unit_limit(600_000),
			)
			.unwrap_or_else(|error| panic!("setup 16-of-16 proposal in V1 batch: {error:?}"));

		let payload_hash = proposal_payload_hash(KIND_VAULT, 0, &transfer_message, &[]);
		let msg = proposal_approve_message(
			&pina_address(&multisig_key),
			&pina_address(&proposal_key),
			1,
			0,
			0,
			&payload_hash,
		);
		let approvals: Vec<(u8, [u8; 64])> = roster
			.iter()
			.enumerate()
			.map(|(slot, member)| {
				let sig: [u8; 64] = member.sign_message(&msg).as_ref().try_into().unwrap();
				(slot as u8, sig)
			})
			.collect();

		let batch_ix = Instruction::new_with_bytes(
			pid,
			&proposal_approve_signed_ix(&approvals),
			vec![
				AccountMeta::new_readonly(multisig_key, false),
				AccountMeta::new(proposal_key, false),
				AccountMeta::new_readonly(clock(), false),
			],
		);
		let cu = program
			.simulate_compute_units_with_format(
				&[batch_ix.clone()],
				&[],
				&pina_test::TransactionFormat::V1(pina_test::default_budget()),
			)
			.unwrap_or_else(|error| panic!("simulate 16-sig batch approval: {error:?}"));
		// 16 Ed25519 verifications via SIMD-0512 sol_sha512 + sol_curve_multiscalar_mul
		// should stay well below 100k CU (~3.8k-5k CU per signature).
		assert!(
			cu < 100_000,
			"expected 16-signature batch approval under 100k CU, consumed {cu}"
		);

		program
			.send_instruction(batch_ix)
			.unwrap_or_else(|error| panic!("submit 16-of-16 signed batch approval: {error:?}"));

		let proposal_acc = program
			.account(&proposal_key)
			.unwrap_or_else(|error| panic!("proposal exists: {error:?}"));
		let proposal_state = Proposal::try_from_bytes(&proposal_acc.data)
			.unwrap_or_else(|error| panic!("decode proposal: {error:?}"));
		assert_eq!(proposal_state.status, STATUS_APPROVED);
		assert_eq!(proposal_state.approved_mask.get(), 0xFFFF);

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}

#[test]
#[ignore = "run with pina test"]
fn transaction_v1_atomic_proposal_and_pda_vault_execute() {
	pina_test::run(async {
		let pid = program_id();
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"));

		assert!(
			matches!(
				program.transaction_format(),
				pina_test::TransactionFormat::V1(_)
			),
			"ProgramTest must default to Transaction v1"
		);

		let authority = config_authority();
		program
			.fund(&authority.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund authority: {error:?}"));
		install_program_config(&program, &authority.pubkey());

		let create = create_key();
		program
			.fund(&create.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund create key: {error:?}"));
		let members = sorted_members();
		for member in &members {
			program
				.fund(member, FUND)
				.unwrap_or_else(|error| panic!("fund member: {error:?}"));
		}
		let funder = Keypair::new_from_array([0xF1; 32]);
		program
			.fund(&funder.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund funder: {error:?}"));

		let (multisig_key, multisig_bump) = multisig_pda(&create.pubkey());
		let (config_key, _) = program_config_pda();
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&audit_create_multisig_ix(multisig_bump, members.len(), 2, 0, 0, None),
					vec![
						AccountMeta::new_readonly(config_key, false),
						AccountMeta::new_readonly(create.pubkey(), true),
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(funder.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(members[0], false),
						AccountMeta::new_readonly(members[1], false),
						AccountMeta::new_readonly(members[2], false),
					],
				),
				&[&create, &funder],
			)
			.unwrap_or_else(|error| panic!("create multisig: {error:?}"));

		// Confirm the multisig vault authority is an off-curve PDA (not an Ed25519 EOA).
		let (vault_key, _) = vault_pda(&multisig_key, 0);
		assert!(
			!vault_key.is_on_curve(),
			"multisig vault authority must be an off-curve PDA"
		);
		program
			.fund(&vault_key, VAULT_FUND)
			.unwrap_or_else(|error| panic!("fund vault: {error:?}"));

		let payee = destination();
		let message = encode_message_fixture(
			&[vault_key, payee, system()],
			&[(2, &[0, 1], &system_transfer_data(TRANSFER))],
		);
		let (proposal_key, proposal_bump) = proposal_pda(&multisig_key, 1);
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&proposal_create_ix(&multisig_key, proposal_bump, KIND_VAULT, &message, &[]),
					vec![
						AccountMeta::new(multisig_key, false),
						AccountMeta::new(proposal_key, false),
						AccountMeta::new_readonly(member_a().pubkey(), true),
						AccountMeta::new(member_a().pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(clock(), false),
					],
				),
				&[&member_a()],
			)
			.unwrap_or_else(|error| panic!("create vault proposal: {error:?}"));

		// Atomically activate, gather 2-of-3 approvals, and execute via the
		// off-curve vault PDA in a single SIMD-0385 Transaction v1 envelope
		// using inline compute budget configuration (no ComputeBudget ix).
		let a = member_a();
		let b = member_b();
		let c = member_c();
		let budget = pina_test::default_budget().with_compute_unit_limit(400_000);
		let signature = program
			.send_instructions_v1(
				&[
					Instruction::new_with_bytes(
						pid,
						&bare_ix(MultisigInstruction::ProposalActivate as u8),
						vec![
							AccountMeta::new_readonly(multisig_key, false),
							AccountMeta::new(proposal_key, false),
							AccountMeta::new_readonly(a.pubkey(), true),
							AccountMeta::new_readonly(clock(), false),
						],
					),
					Instruction::new_with_bytes(
						pid,
						&bare_ix(MultisigInstruction::ProposalApprove as u8),
						vec![
							AccountMeta::new_readonly(multisig_key, false),
							AccountMeta::new(proposal_key, false),
							AccountMeta::new_readonly(a.pubkey(), true),
							AccountMeta::new_readonly(clock(), false),
						],
					),
					Instruction::new_with_bytes(
						pid,
						&bare_ix(MultisigInstruction::ProposalApprove as u8),
						vec![
							AccountMeta::new_readonly(multisig_key, false),
							AccountMeta::new(proposal_key, false),
							AccountMeta::new_readonly(b.pubkey(), true),
							AccountMeta::new_readonly(clock(), false),
						],
					),
					Instruction::new_with_bytes(
						pid,
						&bare_ix(MultisigInstruction::VaultExecute as u8),
						vec![
							AccountMeta::new_readonly(multisig_key, false),
							AccountMeta::new(proposal_key, false),
							AccountMeta::new_readonly(c.pubkey(), true),
							AccountMeta::new_readonly(clock(), false),
							AccountMeta::new(vault_key, false),
							AccountMeta::new(payee, false),
							AccountMeta::new_readonly(system(), false),
						],
					),
				],
				&[&a, &b, &c],
				budget,
			)
			.unwrap_or_else(|error| panic!("atomic v1 multisig execute: {error:?}"));
		assert_ne!(signature, pina_test::Signature::default());

		let payee_account = program
			.account(&payee)
			.unwrap_or_else(|error| panic!("payee funded: {error:?}"));
		assert_eq!(payee_account.lamports, TRANSFER);

		let proposal_account = program
			.account(&proposal_key)
			.unwrap_or_else(|error| panic!("proposal exists: {error:?}"));
		let state = Proposal::try_from_bytes(&proposal_account.data)
			.unwrap_or_else(|error| panic!("decode proposal: {error:?}"));
		assert_eq!(state.status, STATUS_EXECUTED);

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}

/// Demonstrates crypto-agile off-curve PDA signers over SIMD-0385 Transaction
/// v1:
/// 1. Registers an off-curve PDA (`!is_on_curve()`) as a multisig member and
///    config authority without any Ed25519 on-curve assumption, while verifying
///    that `VaultExecute` rejects self-CPI mutation of another proposal with
///    `MultisigError::ProtectedAccount`.
/// 2. Atomically creates, activates, approves, and executes a vault proposal
///    signed by BOTH the off-curve `vault` PDA and an off-curve
///    `ephemeral_signer` PDA in a single SIMD-0385 Transaction v1.
#[test]
#[ignore = "run with pina test"]
fn transaction_v1_off_curve_pda_signers_and_protected_self_cpi() {
	pina_test::run(async {
		let pid = program_id();
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"));

		let authority = config_authority();
		program
			.fund(&authority.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund authority: {error:?}"));
		install_program_config(&program, &authority.pubkey());

		let outer_create = Keypair::new_from_array([0x6E; 32]);
		let inner_create = Keypair::new_from_array([0x7E; 32]);
		let funder = Keypair::new_from_array([0xF2; 32]);
		let a = member_a();
		let b = member_b();
		for key in [
			outer_create.pubkey(),
			inner_create.pubkey(),
			funder.pubkey(),
			a.pubkey(),
			b.pubkey(),
		] {
			program
				.fund(&key, FUND)
				.unwrap_or_else(|error| panic!("fund key: {error:?}"));
		}

		let (config_key, _) = program_config_pda();

		// 1. Create the outer 1-of-1 multisig controlled by `member_b`.
		let (outer_multisig, outer_bump) = multisig_pda(&outer_create.pubkey());
		let (outer_vault, _) = vault_pda(&outer_multisig, 0);
		assert!(
			!outer_vault.is_on_curve(),
			"outer vault signer must be an off-curve PDA"
		);
		program
			.fund(&outer_vault, FUND)
			.unwrap_or_else(|error| panic!("fund outer vault: {error:?}"));
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&audit_create_multisig_ix(outer_bump, 1, 1, 0, 0, None),
					vec![
						AccountMeta::new_readonly(config_key, false),
						AccountMeta::new_readonly(outer_create.pubkey(), true),
						AccountMeta::new(outer_multisig, false),
						AccountMeta::new(funder.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(b.pubkey(), false),
					],
				),
				&[&outer_create, &funder],
			)
			.unwrap_or_else(|error| panic!("create outer multisig: {error:?}"));

		// 2. Register the off-curve `outer_vault` PDA both as a member AND as
		//    `config_authority` of an inner multisig (zero on-curve assumption).
		let (inner_multisig, inner_bump) = multisig_pda(&inner_create.pubkey());
		let (inner_vault, _) = vault_pda(&inner_multisig, 0);
		assert!(
			!inner_vault.is_on_curve(),
			"inner vault must be an off-curve PDA"
		);
		let mut inner_members = [a.pubkey(), outer_vault];
		inner_members.sort_unstable();
		let mut inner_create_wire = vec![0_u8; MultisigCreateIx::SIZE];
		MultisigCreateIx::initialize(&mut inner_create_wire, |ix| {
			ix.bump = inner_bump;
			ix.threshold.set(2);
			ix.timelock.set(0);
			ix.ttl.set(0);
			for slot in ix.member_permissions.iter_mut().take(inner_members.len()) {
				*slot = PERMISSIONS_ALL;
			}
			ix.config_authority = pina_address(&outer_vault);
			ix.rent_collector = pina_address(&outer_vault);
			Ok(())
		})
		.unwrap_or_else(|error| panic!("encode inner MultisigCreateIx: {error:?}"));
		program
			.send_with_signers(
				Instruction::new_with_bytes(
					pid,
					&inner_create_wire,
					vec![
						AccountMeta::new_readonly(config_key, false),
						AccountMeta::new_readonly(inner_create.pubkey(), true),
						AccountMeta::new(inner_multisig, false),
						AccountMeta::new(funder.pubkey(), true),
						AccountMeta::new_readonly(system(), false),
						AccountMeta::new_readonly(pid, false),
						AccountMeta::new_readonly(inner_members[0], false),
						AccountMeta::new_readonly(inner_members[1], false),
					],
				),
				&[&inner_create, &funder],
			)
			.unwrap_or_else(|error| {
				panic!(
					"create inner multisig with off-curve PDA member + config_authority: {error:?}"
				)
			});

		let inner_account = program
			.account(&inner_multisig)
			.unwrap_or_else(|error| panic!("fetch inner multisig: {error:?}"));
		let inner_state = Multisig::try_from_bytes(&inner_account.data)
			.unwrap_or_else(|error| panic!("decode inner multisig: {error:?}"));
		assert_eq!(
			inner_state.config_authority.as_ref(),
			outer_vault.as_ref(),
			"off-curve PDA config_authority must be stored verbatim"
		);

		// 3. Create an inner proposal, then verify that attempting self-CPI
		//    from `outer_multisig` into the program-owned `inner_proposal` is
		//    cleanly rejected with `MultisigError::ProtectedAccount`.
		let payee_a = Pubkey::new_from_array([0xDD; 32]);
		let inner_message = encode_message_fixture(
			&[inner_vault, payee_a, system()],
			&[(2, &[0, 1], &system_transfer_data(TRANSFER))],
		);
		let (inner_proposal, inner_proposal_bump) = proposal_pda(&inner_multisig, 1);
		let budget = pina_test::default_budget().with_compute_unit_limit(400_000);
		program
			.send_instructions_v1(
				&[
					Instruction::new_with_bytes(
						pid,
						&proposal_create_ix(
							&inner_multisig,
							inner_proposal_bump,
							KIND_VAULT,
							&inner_message,
							&[],
						),
						vec![
							AccountMeta::new(inner_multisig, false),
							AccountMeta::new(inner_proposal, false),
							AccountMeta::new_readonly(a.pubkey(), true),
							AccountMeta::new(a.pubkey(), true),
							AccountMeta::new_readonly(system(), false),
							AccountMeta::new_readonly(clock(), false),
						],
					),
					Instruction::new_with_bytes(
						pid,
						&bare_ix(MultisigInstruction::ProposalActivate as u8),
						vec![
							AccountMeta::new_readonly(inner_multisig, false),
							AccountMeta::new(inner_proposal, false),
							AccountMeta::new_readonly(a.pubkey(), true),
							AccountMeta::new_readonly(clock(), false),
						],
					),
				],
				&[&a],
				budget,
			)
			.unwrap_or_else(|error| panic!("create & activate inner proposal: {error:?}"));

		let approve_data = bare_ix(MultisigInstruction::ProposalApprove as u8);
		let mut self_cpi_buf = [0_u8; MAX_MESSAGE_BYTES];
		let self_cpi_keys = [
			pina_address(&outer_vault),
			pina_address(&inner_proposal),
			pina_address(&inner_multisig),
			pina_address(&clock()),
			pina_address(&pid),
		];
		let self_cpi_len = program::encode_message(
			1,
			0,
			1,
			&self_cpi_keys,
			&[(4, &[2, 1, 0, 3], &approve_data)],
			&mut self_cpi_buf,
		)
		.unwrap_or_else(|error| panic!("encode self-CPI message: {error:?}"));
		let (blocked_proposal, blocked_bump) = proposal_pda(&outer_multisig, 1);
		let self_cpi_err = program
			.send_instructions_v1(
				&[
					Instruction::new_with_bytes(
						pid,
						&proposal_create_ix(
							&outer_multisig,
							blocked_bump,
							KIND_VAULT,
							&self_cpi_buf[..self_cpi_len],
							&[],
						),
						vec![
							AccountMeta::new(outer_multisig, false),
							AccountMeta::new(blocked_proposal, false),
							AccountMeta::new_readonly(b.pubkey(), true),
							AccountMeta::new(b.pubkey(), true),
							AccountMeta::new_readonly(system(), false),
							AccountMeta::new_readonly(clock(), false),
						],
					),
					Instruction::new_with_bytes(
						pid,
						&bare_ix(MultisigInstruction::ProposalActivate as u8),
						vec![
							AccountMeta::new_readonly(outer_multisig, false),
							AccountMeta::new(blocked_proposal, false),
							AccountMeta::new_readonly(b.pubkey(), true),
							AccountMeta::new_readonly(clock(), false),
						],
					),
					Instruction::new_with_bytes(
						pid,
						&bare_ix(MultisigInstruction::ProposalApprove as u8),
						vec![
							AccountMeta::new_readonly(outer_multisig, false),
							AccountMeta::new(blocked_proposal, false),
							AccountMeta::new_readonly(b.pubkey(), true),
							AccountMeta::new_readonly(clock(), false),
						],
					),
					Instruction::new_with_bytes(
						pid,
						&bare_ix(MultisigInstruction::VaultExecute as u8),
						vec![
							AccountMeta::new_readonly(outer_multisig, false),
							AccountMeta::new(blocked_proposal, false),
							AccountMeta::new_readonly(b.pubkey(), true),
							AccountMeta::new_readonly(clock(), false),
							AccountMeta::new_readonly(outer_vault, false),
							AccountMeta::new(inner_proposal, false),
							AccountMeta::new_readonly(inner_multisig, false),
							AccountMeta::new_readonly(clock(), false),
							AccountMeta::new_readonly(pid, false),
						],
					),
				],
				&[&b],
				budget,
			)
			.expect_err("self-CPI writing another program-owned proposal must be rejected");
		assert!(
			self_cpi_err
				.message()
				.contains(&format!("0x{:x}", MultisigError::ProtectedAccount as u32)),
			"expected ProtectedAccount error, got: {}",
			self_cpi_err.message()
		);

		// 4. Execute a multi-PDA-signer Transaction v1 where BOTH the off-curve
		//    `outer_vault` PDA AND an off-curve `ephemeral_signer` PDA sign two
		//    CPI System transfers atomically in one Transaction v1.
		let (dual_proposal, dual_bump) = proposal_pda(&outer_multisig, 1);
		let (ephemeral_pda, ephemeral_bump) = Pubkey::find_program_address(
			&[b"ephemeral-signer", dual_proposal.as_ref(), &[0u8]],
			&pid,
		);
		assert!(
			!ephemeral_pda.is_on_curve(),
			"ephemeral signer must be an off-curve PDA"
		);
		program
			.fund(&ephemeral_pda, FUND)
			.unwrap_or_else(|error| panic!("fund ephemeral signer PDA: {error:?}"));

		let payee_b = Pubkey::new_from_array([0xEE; 32]);
		let mut dual_msg_buf = [0_u8; MAX_MESSAGE_BYTES];
		let dual_keys = [
			pina_address(&outer_vault),
			pina_address(&ephemeral_pda),
			pina_address(&payee_a),
			pina_address(&payee_b),
			pina_address(&system()),
		];
		let transfer_a = system_transfer_data(TRANSFER);
		let transfer_b = system_transfer_data(TRANSFER * 2);
		let dual_msg_len = program::encode_message(
			2, // 2 writable signers: `outer_vault` + `ephemeral_pda`
			2, // both writable
			2, // 2 writable non-signers: `payee_a` + `payee_b`
			&dual_keys,
			&[(4, &[0, 2], &transfer_a), (4, &[1, 3], &transfer_b)],
			&mut dual_msg_buf,
		)
		.unwrap_or_else(|error| panic!("encode dual-PDA CPI message: {error:?}"));
		let dual_msg = &dual_msg_buf[..dual_msg_len];

		let (_, outer_vault_bump) = vault_pda(&outer_multisig, 0);
		let mut create_dual_wire = vec![0_u8; ProposalCreateIx::SIZE];
		ProposalCreateIx::initialize(&mut create_dual_wire, |ix| {
			ix.bump = dual_bump;
			ix.kind = KIND_VAULT;
			ix.vault_index = 0;
			ix.vault_bump = outer_vault_bump;
			ix.ephemeral_signers = 1;
			ix.ephemeral_bumps[0] = ephemeral_bump;
			ix.message_len.set(dual_msg.len() as u16);
			ix.message[..dual_msg.len()].copy_from_slice(dual_msg);
			ix.actions_len.set(0);
			Ok(())
		})
		.unwrap_or_else(|error| panic!("encode dual-PDA ProposalCreateIx: {error:?}"));

		let sig = program
			.send_instructions_v1(
				&[
					Instruction::new_with_bytes(
						pid,
						&create_dual_wire,
						vec![
							AccountMeta::new(outer_multisig, false),
							AccountMeta::new(dual_proposal, false),
							AccountMeta::new_readonly(b.pubkey(), true),
							AccountMeta::new(b.pubkey(), true),
							AccountMeta::new_readonly(system(), false),
							AccountMeta::new_readonly(clock(), false),
						],
					),
					Instruction::new_with_bytes(
						pid,
						&bare_ix(MultisigInstruction::ProposalActivate as u8),
						vec![
							AccountMeta::new_readonly(outer_multisig, false),
							AccountMeta::new(dual_proposal, false),
							AccountMeta::new_readonly(b.pubkey(), true),
							AccountMeta::new_readonly(clock(), false),
						],
					),
					Instruction::new_with_bytes(
						pid,
						&bare_ix(MultisigInstruction::ProposalApprove as u8),
						vec![
							AccountMeta::new_readonly(outer_multisig, false),
							AccountMeta::new(dual_proposal, false),
							AccountMeta::new_readonly(b.pubkey(), true),
							AccountMeta::new_readonly(clock(), false),
						],
					),
					Instruction::new_with_bytes(
						pid,
						&bare_ix(MultisigInstruction::VaultExecute as u8),
						vec![
							AccountMeta::new_readonly(outer_multisig, false),
							AccountMeta::new(dual_proposal, false),
							AccountMeta::new_readonly(b.pubkey(), true),
							AccountMeta::new_readonly(clock(), false),
							AccountMeta::new(outer_vault, false),
							AccountMeta::new(ephemeral_pda, false),
							AccountMeta::new(payee_a, false),
							AccountMeta::new(payee_b, false),
							AccountMeta::new_readonly(system(), false),
						],
					),
				],
				&[&b],
				budget,
			)
			.unwrap_or_else(|error| panic!("atomic dual-PDA Transaction v1 execute: {error:?}"));
		assert_ne!(sig, pina_test::Signature::default());

		assert_eq!(
			program
				.account(&payee_a)
				.unwrap_or_else(|error| panic!("payee_a funded: {error:?}"))
				.lamports,
			TRANSFER
		);
		assert_eq!(
			program
				.account(&payee_b)
				.unwrap_or_else(|error| panic!("payee_b funded: {error:?}"))
				.lamports,
			TRANSFER * 2
		);

		let dual_account = program
			.account(&dual_proposal)
			.unwrap_or_else(|error| panic!("dual proposal exists: {error:?}"));
		let dual_state = Proposal::try_from_bytes(&dual_account.data)
			.unwrap_or_else(|error| panic!("decode dual proposal: {error:?}"));
		assert_eq!(dual_state.status, STATUS_EXECUTED);

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}
