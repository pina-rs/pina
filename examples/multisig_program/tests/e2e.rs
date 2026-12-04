//! SBF end-to-end tests for the multisig program.
//!
//! Build the program before running these ignored tests:
//!
//! ```sh
//! cargo build-multisig-program
//! ```
//!
//! ```sh
//! SBF_OUT_DIR=target/deploy \
//!     cargo test -p multisig_program --test e2e -- --include-ignored
//! ```

use mollusk_svm::Mollusk;
use mollusk_svm::program::keyed_account_for_system_program;
use mollusk_svm::result::Check;
use mollusk_svm::result::InstructionResult;

// The program is a cdylib only (see Cargo.toml), so its real types come
// in through a source include rather than an rlib dependency. The `pina`
// features mirror the program's own `[dependencies]` so the included
// source compiles identically.
#[path = "../src/lib.rs"]
mod program;
use pina::Address;
use pina::PodU32;
use program::ConfigInitializeIx;
use program::KIND_CONFIG;
use program::KIND_VAULT;
use program::MAX_MESSAGE_BYTES;
use program::Multisig;
use program::MultisigAccountType;
use program::MultisigError;
use program::MultisigInstruction;
use program::MultisigPatch;
use program::PERIOD_DAY;
use program::PERMISSIONS_ALL;
use program::ProgramConfig;
use program::Proposal;
use program::ProposalPatch;
use program::STATUS_ACTIVE;
use program::STATUS_APPROVED;
use program::STATUS_DRAFT;
use program::STATUS_EXECUTED;
use program::SpendingLimit;
use program::SpendingLimitPatch;
use program::SpendingLimitUseIx;
use solana_account::Account;
use solana_instruction::AccountMeta;
use solana_instruction::Instruction;
use solana_pubkey::Pubkey;

const RENT_LAMPORTS: u64 = 100_000_000;
const VAULT_LAMPORTS: u64 = 500_000_000;

fn program_id() -> Pubkey {
	let bytes: &[u8] = program::ID.as_ref();
	let array: [u8; 32] = bytes
		.try_into()
		.unwrap_or_else(|_| panic!("program address must be 32 bytes"));
	Pubkey::new_from_array(array)
}

/// The program that owns the legacy account in the import test.
fn legacy_program_id() -> Pubkey {
	key(99)
}

/// An arbitrary Anchor-style account discriminator for the legacy fixture.
fn legacy_discriminator() -> [u8; 8] {
	[0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88]
}

fn key(seed: u8) -> Pubkey {
	let mut bytes = [0_u8; 32];
	bytes[0] = seed;
	Pubkey::new_from_array(bytes)
}

fn create_mollusk() -> Mollusk {
	let so_name = "multisig_program.so";
	let search_dirs: Vec<std::path::PathBuf> = [
		std::env::var("SBF_OUT_DIR").ok(),
		std::env::var("BPF_OUT_DIR").ok(),
		Some("tests/fixtures".to_owned()),
	]
	.into_iter()
	.flatten()
	.map(std::path::PathBuf::from)
	.collect();

	assert!(
		search_dirs.iter().any(|dir| dir.join(so_name).is_file()),
		"multisig_program SBF binary not found; build it with `cargo build-multisig-program`"
	);

	Mollusk::new(&program_id(), "multisig_program")
}

fn pina_address(pubkey: &Pubkey) -> Address {
	Address::new_from_array(pubkey.to_bytes())
}

fn system_account(lamports: u64) -> Account {
	Account::new(lamports, 0, &solana_sdk_ids::system_program::id())
}

fn stored_account(data: Vec<u8>, lamports: u64) -> Account {
	Account {
		lamports,
		data,
		owner: program_id(),
		executable: false,
		rent_epoch: 0,
	}
}

/// Per-test world: the account list handed to each instruction, updated from
/// every instruction result so state carries across a lifecycle.
struct World {
	accounts: Vec<(Pubkey, Account)>,
}

impl World {
	fn new() -> Self {
		World {
			accounts: Vec::new(),
		}
	}

	fn add(&mut self, pubkey: Pubkey, account: Account) {
		self.accounts.retain(|(candidate, _)| *candidate != pubkey);
		self.accounts.push((pubkey, account));
	}

	fn apply(&mut self, result: &InstructionResult) {
		for (pubkey, account) in &result.resulting_accounts {
			self.add(*pubkey, account.clone());
		}
	}

	fn get(&self, pubkey: &Pubkey) -> &Account {
		&self
			.accounts
			.iter()
			.find(|(candidate, _)| candidate == pubkey)
			.unwrap_or_else(|| panic!("account {pubkey} missing from world"))
			.1
	}

	fn run(
		&mut self,
		mollusk: &Mollusk,
		instruction: &Instruction,
		checks: &[Check],
	) -> InstructionResult {
		let result =
			mollusk.process_and_validate_instruction(instruction, &self.accounts.clone(), checks);
		self.apply(&result);
		result
	}
}

fn account<'a>(result: &'a InstructionResult, address: &Pubkey) -> &'a Account {
	&result
		.resulting_accounts
		.iter()
		.find(|(candidate, _)| candidate == address)
		.unwrap_or_else(|| panic!("account {address} missing from result"))
		.1
}

// ---------------------------------------------------------------------------
// PDA derivation, mirroring the on-chain seeds
// ---------------------------------------------------------------------------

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

/// The legacy multisig PDA under the legacy program, mirroring the
/// `SEED_LEGACY_MULTISIG` seeds the import handler derives with.
fn legacy_multisig_pda(legacy_create_key: &Pubkey) -> (Pubkey, u8) {
	Pubkey::find_program_address(
		&[b"multisig", legacy_create_key.as_ref()],
		&legacy_program_id(),
	)
}

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

/// Three members with every permission, sorted ascending so the on-chain
/// binary-search lookups behave.
fn sorted_member_keys() -> [Pubkey; 3] {
	let mut keys = [key(3), key(1), key(2)];
	keys.sort_unstable();
	keys
}

#[expect(
	clippy::too_many_arguments,
	reason = "fixtures mirror the on-chain fields one to one"
)]
fn multisig_data(
	create_key: &Pubkey,
	threshold: u16,
	timelock: u32,
	ttl: u32,
	member_keys: &[Pubkey],
	bump: u8,
	transaction_index: u64,
) -> Vec<u8> {
	let mut keys = [Address::default(); 16];
	let mut permissions = [0_u8; 16];
	for (position, key) in member_keys.iter().enumerate() {
		keys[position] = pina_address(key);
		permissions[position] = PERMISSIONS_ALL;
	}
	let space =
		Multisig::projected_bytes(member_keys.len() * 32, member_keys.len(), member_keys.len())
			.expect("member space");
	let mut data = vec![0_u8; space];
	Multisig::initialize(
		&mut data,
		&MultisigPatch::new()
			.bump(bump)
			.create_key(pina_address(create_key))
			.config_authority(Address::default())
			.rent_collector(Address::default())
			.threshold(threshold)
			.timelock(timelock)
			.ttl(ttl)
			.transaction_index(transaction_index)
			.stale_transaction_index(0)
			.member_generation(0)
			.replace_member_roster(
				&flatten_fixture_roster(&keys[..member_keys.len()])[..member_keys.len() * 32],
			)
			.replace_member_permissions(&permissions[..member_keys.len()])
			.replace_member_generations(&[PodU32::ZERO; 16][..member_keys.len()]),
	)
	.unwrap_or_else(|error| panic!("encode multisig fixture: {error:?}"));
	data
}

fn proposal_data(
	multisig: &Pubkey,
	creator: &Pubkey,
	index: u64,
	kind: u8,
	status: u8,
	status_at: i64,
	message: Option<&[u8]>,
	actions: Option<&[u8]>,
	bump: u8,
) -> Vec<u8> {
	let message = message.unwrap_or(&[]);
	let actions = actions.unwrap_or(&[]);
	let vault_bump = vault_pda(multisig, 0).1;
	let space = Proposal::projected_bytes(0, message.len(), actions.len())
		.unwrap_or_else(|error| panic!("proposal space: {error:?}"));
	let mut data = vec![0_u8; space];
	Proposal::initialize(
		&mut data,
		&ProposalPatch::new()
			.bump(bump)
			.multisig(pina_address(multisig))
			.creator(pina_address(creator))
			.index(index)
			.kind(kind)
			.vault_index(0)
			.vault_bump(vault_bump)
			.status(status)
			.status_at(status_at)
			.expires_at(0)
			.approved_mask(0)
			.rejected_mask(0)
			.approval_epoch(0)
			.replace_message(message)
			.replace_actions(actions),
	)
	.unwrap_or_else(|error| panic!("encode proposal fixture: {error:?}"));
	data
}

/// Flatten addresses into the roster wire form.
fn flatten_fixture_roster(keys: &[Address]) -> [u8; 512] {
	let mut bytes = [0_u8; 512];
	for (position, key) in keys.iter().enumerate() {
		bytes[position * 32..position * 32 + 32].copy_from_slice(key.as_ref());
	}
	bytes
}

/// Decode a roster into owned addresses plus its length.
fn decode_fixture_roster(bytes: &[u8]) -> ([Address; 16], usize) {
	let count = bytes.len() / 32;
	let mut keys = [Address::default(); 16];
	for (position, slot) in keys.iter_mut().take(count).enumerate() {
		*slot = Address::try_from(&bytes[position * 32..position * 32 + 32]).unwrap();
	}
	(keys, count)
}

fn program_config_data(authority: &Pubkey, treasury: &Pubkey, fee: u64, bump: u8) -> Vec<u8> {
	let mut data = vec![0_u8; ProgramConfig::SIZE];
	ProgramConfig::initialize(&mut data, |config| {
		config.bump = bump;
		config.authority = pina_address(authority);
		config.treasury = pina_address(treasury);
		config.creation_fee.set(fee);
		Ok(())
	})
	.expect("encode program config fixture");
	data
}

/// A system-program `Transfer` (discriminator 2) instruction payload.
fn system_transfer_data(lamports: u64) -> Vec<u8> {
	let mut data = Vec::new();
	data.extend_from_slice(&2_u32.to_le_bytes());
	data.extend_from_slice(&lamports.to_le_bytes());
	data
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

fn empty_ix_data(discriminant: u8) -> Vec<u8> {
	// Instructions carry no version envelope, so an argument-free
	// instruction is its discriminator alone.
	vec![discriminant]
}

fn clock_meta() -> AccountMeta {
	AccountMeta::new_readonly(
		solana_pubkey::pubkey!("SysvarC1ock11111111111111111111111111111111"),
		false,
	)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

/// Canonical loader-owned deployment metadata for a chosen test authority.
fn program_data_fixture(authority: &Pubkey) -> (Pubkey, Account) {
	let loader = solana_pubkey::pubkey!("BPFLoaderUpgradeab1e11111111111111111111111");
	let address = Pubkey::find_program_address(&[program_id().as_ref()], &loader).0;
	let mut metadata = Account::new(RENT_LAMPORTS, 45, &loader);
	metadata.data[..4].copy_from_slice(&3_u32.to_le_bytes());
	metadata.data[12] = 1;
	metadata.data[13..45].copy_from_slice(authority.as_ref());
	(address, metadata)
}

#[test]
#[ignore = "build the SBF artifact first"]
fn config_initialize_writes_the_global_pda() {
	let mollusk = create_mollusk();
	let (config_key, bump) = program_config_pda();
	let authority = key(9);
	let treasury = key(10);
	let (metadata_key, metadata) = program_data_fixture(&authority);

	let mut data = vec![0_u8; ConfigInitializeIx::SIZE];
	ConfigInitializeIx::initialize(&mut data, |ix| {
		ix.bump = bump;
		ix.treasury = pina_address(&treasury);
		ix.creation_fee.set(1_000_000);
		Ok(())
	})
	.unwrap();

	let instruction = Instruction::new_with_bytes(
		program_id(),
		&data,
		vec![
			AccountMeta::new(authority, true),
			AccountMeta::new(config_key, false),
			AccountMeta::new_readonly(solana_sdk_ids::system_program::id(), false),
			AccountMeta::new_readonly(metadata_key, false),
		],
	);
	let mut world = World::new();
	world.add(authority, system_account(RENT_LAMPORTS));
	world.add(config_key, Account::default());
	world.add(metadata_key, metadata);
	world.add(
		solana_sdk_ids::system_program::id(),
		keyed_account_for_system_program().1,
	);

	let result = world.run(&mollusk, &instruction, &[Check::success()]);
	assert_eq!(
		account(&result, &config_key).data[0],
		MultisigAccountType::ProgramConfig as u8
	);
	let config = ProgramConfig::try_from_bytes(&account(&result, &config_key).data).unwrap();
	assert_eq!(config.authority, pina_address(&authority));
	assert_eq!(config.treasury, pina_address(&treasury));
	assert_eq!(config.creation_fee.get(), 1_000_000);
}

/// Authenticate every part of deployment metadata before creating the singleton.
#[test]
#[ignore = "build the SBF artifact first"]
fn config_initialize_rejects_untrusted_deployment_metadata() {
	let mollusk = create_mollusk();
	let authority = key(9);
	let (config_key, bump) = program_config_pda();
	let (metadata_key, metadata) = program_data_fixture(&authority);
	let mut cases = Vec::new();

	let mut stranger = metadata.clone();
	stranger.data[13..45].copy_from_slice(key(10).as_ref());
	cases.push((
		metadata_key,
		stranger,
		MultisigError::InvalidConfigAuthority.into(),
	));

	for option in [0, 2] {
		let mut invalid = metadata.clone();
		invalid.data[12] = option;
		cases.push((
			metadata_key,
			invalid,
			MultisigError::InvalidConfigAuthority.into(),
		));
	}

	let mut wrong_variant = metadata.clone();
	wrong_variant.data[..4].copy_from_slice(&2_u32.to_le_bytes());
	cases.push((
		metadata_key,
		wrong_variant,
		MultisigError::InvalidConfigAuthority.into(),
	));

	for len in [0, 3, 12, 13, 44] {
		let mut truncated = metadata.clone();
		truncated.data.truncate(len);
		cases.push((
			metadata_key,
			truncated,
			MultisigError::InvalidConfigAuthority.into(),
		));
	}

	let mut forged = metadata.clone();
	forged.owner = solana_sdk_ids::system_program::id();
	cases.push((
		metadata_key,
		forged,
		pina::ProgramError::InvalidAccountOwner,
	));
	cases.push((key(98), metadata, pina::ProgramError::InvalidAccountData));

	let mut data = vec![0_u8; ConfigInitializeIx::SIZE];
	ConfigInitializeIx::initialize(&mut data, |ix| {
		ix.bump = bump;
		ix.treasury = pina_address(&authority);
		ix.creation_fee.set(1_000_000);
		Ok(())
	})
	.unwrap();

	for (address, metadata, expected_error) in cases {
		let instruction = Instruction::new_with_bytes(
			program_id(),
			&data,
			vec![
				AccountMeta::new(authority, true),
				AccountMeta::new(config_key, false),
				AccountMeta::new_readonly(solana_sdk_ids::system_program::id(), false),
				AccountMeta::new_readonly(address, false),
			],
		);
		let accounts = vec![
			(authority, system_account(RENT_LAMPORTS)),
			(config_key, Account::default()),
			keyed_account_for_system_program(),
			(address, metadata),
		];
		let result = mollusk.process_and_validate_instruction(
			&instruction,
			&accounts,
			&[Check::err(expected_error)],
		);

		for (address, original) in &accounts {
			assert_eq!(account(&result, address), original);
		}
	}
}

#[test]
#[ignore = "build the SBF artifact first"]
fn multisig_create_initializes_the_compact_roster() {
	let mollusk = create_mollusk();
	let create_key = key(7);
	let rent_payer = key(8);
	let (multisig_key, bump) = multisig_pda(&create_key);
	let (config_key, config_bump) = program_config_pda();
	let members = sorted_member_keys();

	let mut data = vec![0_u8; program::MultisigCreateIx::SIZE];
	program::MultisigCreateIx::initialize(&mut data, |ix| {
		ix.bump = bump;
		ix.threshold.set(2);
		ix.timelock.set(0);
		ix.ttl.set(0);
		for (position, _member) in members.iter().enumerate() {
			ix.member_permissions[position] = PERMISSIONS_ALL;
		}
		ix.config_authority = Address::default();
		ix.rent_collector = Address::default();
		Ok(())
	})
	.unwrap();

	let instruction = Instruction::new_with_bytes(
		program_id(),
		&data,
		vec![
			AccountMeta::new_readonly(config_key, false),
			AccountMeta::new_readonly(create_key, true),
			AccountMeta::new(multisig_key, false),
			AccountMeta::new(rent_payer, true),
			AccountMeta::new_readonly(solana_sdk_ids::system_program::id(), false),
			AccountMeta::new_readonly(program_id(), false), // no treasury
			AccountMeta::new_readonly(members[0], false),
			AccountMeta::new_readonly(members[1], false),
			AccountMeta::new_readonly(members[2], false),
		],
	);
	let mut world = World::new();
	world.add(
		config_key,
		stored_account(program_config_data(&key(1), &key(2), 0, config_bump), 1),
	);
	world.add(multisig_key, Account::default());
	world.add(create_key, system_account(RENT_LAMPORTS));
	world.add(rent_payer, system_account(RENT_LAMPORTS));
	for member in &members {
		world.add(*member, system_account(RENT_LAMPORTS));
	}
	world.add(
		solana_sdk_ids::system_program::id(),
		keyed_account_for_system_program().1,
	);

	let result = world.run(&mollusk, &instruction, &[Check::success()]);

	let stored = account(&result, &multisig_key);
	let state = Multisig::try_from_bytes(stored.data.as_slice())
		.unwrap_or_else(|error| panic!("decode created multisig: {error:?}"));
	assert_eq!(state.threshold.get(), 2);
	let roster = decode_fixture_roster(state.member_roster());
	assert_eq!(roster.1, 3);
	assert_eq!(roster.0[0], pina_address(&members[0]));
	assert_eq!(state.transaction_index.get(), 0);
	// Founding members all join at generation zero.
	assert_eq!(state.member_generation.get(), 0);
	assert_eq!(state.member_generations().len(), 3);
	assert!(
		state
			.member_generations()
			.iter()
			.all(|generation| generation.get() == 0)
	);
}

#[test]
#[ignore = "build the SBF artifact first"]
fn multisig_create_rejects_duplicate_members() {
	let mollusk = create_mollusk();
	let create_key = key(7);
	let rent_payer = key(8);
	let (multisig_key, bump) = multisig_pda(&create_key);
	let (config_key, config_bump) = program_config_pda();

	let duplicate = key(1);
	let mut data = vec![0_u8; program::MultisigCreateIx::SIZE];
	program::MultisigCreateIx::initialize(&mut data, |ix| {
		ix.bump = bump;
		ix.threshold.set(1);
		ix.timelock.set(0);
		ix.ttl.set(0);
		ix.member_permissions[0] = PERMISSIONS_ALL;
		ix.member_permissions[1] = PERMISSIONS_ALL;
		ix.config_authority = Address::default();
		ix.rent_collector = Address::default();
		Ok(())
	})
	.unwrap();

	let instruction = Instruction::new_with_bytes(
		program_id(),
		&data,
		vec![
			AccountMeta::new_readonly(config_key, false),
			AccountMeta::new_readonly(create_key, true),
			AccountMeta::new(multisig_key, false),
			AccountMeta::new(rent_payer, true),
			AccountMeta::new_readonly(solana_sdk_ids::system_program::id(), false),
			AccountMeta::new_readonly(program_id(), false), // no treasury
			AccountMeta::new_readonly(duplicate, false),
			AccountMeta::new_readonly(duplicate, false),
		],
	);
	let mut world = World::new();
	world.add(
		config_key,
		stored_account(program_config_data(&key(1), &key(2), 0, config_bump), 1),
	);
	world.add(multisig_key, Account::default());
	world.add(create_key, system_account(RENT_LAMPORTS));
	world.add(rent_payer, system_account(RENT_LAMPORTS));
	world.add(duplicate, system_account(RENT_LAMPORTS));
	world.add(
		solana_sdk_ids::system_program::id(),
		keyed_account_for_system_program().1,
	);

	world.run(
		&mollusk,
		&instruction,
		&[Check::err(MultisigError::DuplicateMember.into())],
	);
}

#[test]
#[ignore = "build the SBF artifact first"]
fn multisig_import_reads_a_legacy_anchor_account() {
	let mollusk = create_mollusk();
	let create_key = key(17);
	let rent_payer = key(18);
	let (multisig_key, bump) = multisig_pda(&create_key);
	let (config_key, config_bump) = program_config_pda();
	let legacy_create_key = key(19);
	// The legacy account only imports from the address its own parsed
	// `create_key` derives under the legacy program, so the fixture has to sit
	// exactly there.
	let (legacy_key, _legacy_bump) = legacy_multisig_pda(&legacy_create_key);
	let members = sorted_member_keys();

	// Hand-build a multisig account in the classic Anchor layout.
	let mut legacy = Vec::new();
	legacy.extend_from_slice(&legacy_discriminator());
	legacy.extend_from_slice(legacy_create_key.as_ref()); // create_key
	legacy.extend_from_slice(&[0_u8; 32]); // autonomous config authority
	legacy.extend_from_slice(&2_u16.to_le_bytes());
	legacy.extend_from_slice(&0_u32.to_le_bytes());
	legacy.extend_from_slice(&5_u64.to_le_bytes());
	legacy.extend_from_slice(&5_u64.to_le_bytes());
	legacy.push(0); // rent_collector: None
	legacy.extend_from_slice(&[0_u8; 32]);
	legacy.push(255); // bump
	legacy.extend_from_slice(&3_u32.to_le_bytes());
	for member in &members {
		legacy.extend_from_slice(member.as_ref());
		legacy.push(PERMISSIONS_ALL);
	}

	let mut data = vec![0_u8; program::MultisigImportIx::SIZE];
	program::MultisigImportIx::initialize(&mut data, |ix| {
		ix.bump = bump;
		ix.legacy_program = pina_address(&legacy_program_id());
		ix.legacy_discriminator = legacy_discriminator();
		ix.set_config_authority = false.into();
		ix.config_authority = Address::default();
		ix.set_rent_collector = false.into();
		ix.rent_collector = Address::default();
		Ok(())
	})
	.unwrap();

	let instruction = Instruction::new_with_bytes(
		program_id(),
		&data,
		vec![
			AccountMeta::new_readonly(legacy_key, false),
			AccountMeta::new_readonly(legacy_create_key, true),
			AccountMeta::new_readonly(config_key, false),
			AccountMeta::new_readonly(create_key, true),
			AccountMeta::new(multisig_key, false),
			AccountMeta::new(rent_payer, true),
			AccountMeta::new_readonly(solana_sdk_ids::system_program::id(), false),
			AccountMeta::new_readonly(program_id(), false), // no treasury
		],
	);
	let mut world = World::new();
	world.add(
		legacy_key,
		Account {
			lamports: 1,
			data: legacy,
			owner: legacy_program_id(),
			executable: false,
			rent_epoch: 0,
		},
	);
	world.add(
		config_key,
		stored_account(program_config_data(&key(1), &key(2), 0, config_bump), 1),
	);
	world.add(multisig_key, Account::default());
	world.add(create_key, system_account(RENT_LAMPORTS));
	world.add(rent_payer, system_account(RENT_LAMPORTS));
	world.add(legacy_create_key, system_account(RENT_LAMPORTS));
	for member in &members {
		world.add(*member, system_account(RENT_LAMPORTS));
	}
	world.add(
		solana_sdk_ids::system_program::id(),
		keyed_account_for_system_program().1,
	);

	let result = world.run(&mollusk, &instruction, &[Check::success()]);

	let stored = account(&result, &multisig_key);
	let state = Multisig::try_from_bytes(stored.data.as_slice())
		.unwrap_or_else(|error| panic!("decode imported multisig: {error:?}"));
	assert_eq!(state.threshold.get(), 2);
	let roster = decode_fixture_roster(state.member_roster());
	assert_eq!(roster.1, 3);
	assert_eq!(roster.0[2], pina_address(&members[2]));
	assert_eq!(state.create_key, pina_address(&create_key));
}

/// The import world for the rejection tests: a valid legacy account whose
/// parsed `create_key` is `legacy_create_key`, installed at
/// `legacy_account_key`, with the instruction's second account pointed at
/// `signer_key` (flagged as a signer exactly when `signer_flag`).
///
/// Returns the mollusk, the world, the ready instruction, and the multisig PDA
/// the import would create.
fn import_world(
	legacy_account_key: Pubkey,
	legacy_create_key: Pubkey,
	signer_key: Pubkey,
	signer_flag: bool,
) -> (Mollusk, World, Instruction, Pubkey) {
	let mollusk = create_mollusk();
	let create_key = key(17);
	let rent_payer = key(18);
	let (multisig_key, bump) = multisig_pda(&create_key);
	let (config_key, config_bump) = program_config_pda();
	let members = sorted_member_keys();

	let mut legacy = Vec::new();
	legacy.extend_from_slice(&legacy_discriminator());
	legacy.extend_from_slice(legacy_create_key.as_ref());
	legacy.extend_from_slice(&[0_u8; 32]);
	legacy.extend_from_slice(&2_u16.to_le_bytes());
	legacy.extend_from_slice(&0_u32.to_le_bytes());
	legacy.extend_from_slice(&5_u64.to_le_bytes());
	legacy.extend_from_slice(&5_u64.to_le_bytes());
	legacy.push(0);
	legacy.extend_from_slice(&[0_u8; 32]);
	legacy.push(255);
	legacy.extend_from_slice(&3_u32.to_le_bytes());
	for member in &members {
		legacy.extend_from_slice(member.as_ref());
		legacy.push(PERMISSIONS_ALL);
	}

	let mut data = vec![0_u8; program::MultisigImportIx::SIZE];
	program::MultisigImportIx::initialize(&mut data, |ix| {
		ix.bump = bump;
		ix.legacy_program = pina_address(&legacy_program_id());
		ix.legacy_discriminator = legacy_discriminator();
		ix.set_config_authority = false.into();
		ix.config_authority = Address::default();
		ix.set_rent_collector = false.into();
		ix.rent_collector = Address::default();
		Ok(())
	})
	.unwrap();

	let instruction = Instruction::new_with_bytes(
		program_id(),
		&data,
		vec![
			AccountMeta::new_readonly(legacy_account_key, false),
			AccountMeta::new_readonly(signer_key, signer_flag),
			AccountMeta::new_readonly(config_key, false),
			AccountMeta::new_readonly(create_key, true),
			AccountMeta::new(multisig_key, false),
			AccountMeta::new(rent_payer, true),
			AccountMeta::new_readonly(solana_sdk_ids::system_program::id(), false),
			AccountMeta::new_readonly(program_id(), false), // no treasury
		],
	);

	let mut world = World::new();
	world.add(
		legacy_account_key,
		Account {
			lamports: 1,
			data: legacy,
			owner: legacy_program_id(),
			executable: false,
			rent_epoch: 0,
		},
	);
	world.add(
		config_key,
		stored_account(program_config_data(&key(1), &key(2), 0, config_bump), 1),
	);
	world.add(multisig_key, Account::default());
	world.add(create_key, system_account(RENT_LAMPORTS));
	world.add(rent_payer, system_account(RENT_LAMPORTS));
	world.add(signer_key, system_account(RENT_LAMPORTS));
	for member in &members {
		world.add(*member, system_account(RENT_LAMPORTS));
	}
	world.add(
		solana_sdk_ids::system_program::id(),
		keyed_account_for_system_program().1,
	);

	(mollusk, world, instruction, multisig_key)
}

/// A fabricated legacy account parked at an arbitrary address cannot import,
/// even with a byte-perfect Anchor layout and a real signer for the
/// `create_key` it names: the address binding is what makes provenance
/// meaningful, since otherwise anyone could mint an account that names a
/// stranger's roster of keys.
#[test]
#[ignore = "build the SBF artifact first"]
fn multisig_import_rejects_a_legacy_account_outside_its_derived_pda() {
	let legacy_create_key = key(19);
	let fabricated = key(20);
	assert_ne!(
		fabricated,
		legacy_multisig_pda(&legacy_create_key).0,
		"the fixture must sit away from the derived legacy PDA"
	);
	let (mollusk, mut world, instruction, _) =
		import_world(fabricated, legacy_create_key, legacy_create_key, true);

	world.run(
		&mollusk,
		&instruction,
		&[Check::err(MultisigError::InvalidLegacyMultisig.into())],
	);
}

/// An account sitting at the derived legacy PDA still fails when the account
/// presented as `legacy_create_key` is not the key the legacy account parsed:
/// the signer is bound to the parsed field, not to a free-floating argument.
#[test]
#[ignore = "build the SBF artifact first"]
fn multisig_import_rejects_a_legacy_create_key_that_is_not_the_parsed_one() {
	let parsed_create_key = key(19);
	let (legacy_pda, _) = legacy_multisig_pda(&parsed_create_key);
	let stranger = key(21);
	assert_ne!(stranger, parsed_create_key);
	// The account sits at the PDA for `parsed_create_key` (so the address
	// binding would hold) but the instruction presents `stranger` as the
	// signer, which the field-level address check refuses.
	let (mollusk, mut world, instruction, _) =
		import_world(legacy_pda, parsed_create_key, stranger, true);

	world.run(
		&mollusk,
		&instruction,
		&[Check::err(pina::ProgramError::InvalidAccountData)],
	);
}

/// The legacy `create_key` holder must sign: without that signature a
/// fabricated account could adopt a roster of keys that never consented.
#[test]
#[ignore = "build the SBF artifact first"]
fn multisig_import_rejects_an_unsigned_legacy_create_key() {
	let legacy_create_key = key(19);
	let (legacy_pda, _) = legacy_multisig_pda(&legacy_create_key);
	let (mollusk, mut world, instruction, _) =
		import_world(legacy_pda, legacy_create_key, legacy_create_key, false);

	world.run(
		&mollusk,
		&instruction,
		&[Check::err(pina::ProgramError::MissingRequiredSignature)],
	);
}

/// Shared fixture for the proposal lifecycle tests: a three-member,
/// threshold-two multisig with one draft proposal at index 1.
fn lifecycle_world(
	now: i64,
	proposal: Option<(&[u8], u8, i64)>,
) -> (Mollusk, World, Pubkey, Pubkey, [Pubkey; 3], u8) {
	let mut mollusk = create_mollusk();
	mollusk.sysvars.clock.unix_timestamp = now;

	let create_key = key(21);
	let members = sorted_member_keys();
	let (multisig_key, multisig_bump) = multisig_pda(&create_key);
	let (proposal_key, proposal_bump) = proposal_pda(&multisig_key, 1);
	let (_, _vault_bump) = vault_pda(&multisig_key, 0);

	let mut world = World::new();
	world.add(
		multisig_key,
		stored_account(
			multisig_data(&create_key, 2, 0, 0, &members, multisig_bump, 1),
			RENT_LAMPORTS,
		),
	);
	let (message, status, status_at) = proposal.unwrap_or((
		&[0, 0, 0, 0, 0, 1], // a minimal valid vault message
		STATUS_DRAFT,
		now,
	));
	world.add(
		proposal_key,
		stored_account(
			proposal_data(
				&multisig_key,
				&members[0],
				1,
				KIND_VAULT,
				status,
				status_at,
				Some(message),
				None,
				proposal_bump,
			),
			RENT_LAMPORTS,
		),
	);
	for member in &members {
		world.add(*member, system_account(RENT_LAMPORTS));
	}
	let (clock_key, clock_account) = mollusk.sysvars.keyed_account_for_clock_sysvar();
	world.add(clock_key, clock_account);
	let (system_key, system_account) = keyed_account_for_system_program();
	world.add(system_key, system_account);

	(
		mollusk,
		world,
		multisig_key,
		proposal_key,
		members,
		proposal_bump,
	)
}

fn proposal_instruction(
	discriminant: u8,
	multisig_key: &Pubkey,
	proposal_key: &Pubkey,
	member: &Pubkey,
) -> Instruction {
	Instruction::new_with_bytes(
		program_id(),
		&empty_ix_data(discriminant),
		vec![
			AccountMeta::new_readonly(*multisig_key, false),
			AccountMeta::new(*proposal_key, false),
			AccountMeta::new_readonly(*member, true),
			clock_meta(),
		],
	)
}

#[test]
#[ignore = "build the SBF artifact first"]
fn proposal_lifecycle_approves_at_threshold() {
	let now = 1_700_000_000;
	let (mollusk, mut world, multisig_key, proposal_key, members, _) = lifecycle_world(now, None);

	world.run(
		&mollusk,
		&proposal_instruction(
			MultisigInstruction::ProposalActivate as u8,
			&multisig_key,
			&proposal_key,
			&members[0],
		),
		&[Check::success()],
	);

	// A repeat approval while still active is a duplicate vote.
	world.run(
		&mollusk,
		&proposal_instruction(
			MultisigInstruction::ProposalApprove as u8,
			&multisig_key,
			&proposal_key,
			&members[0],
		),
		&[Check::success()],
	);
	world.run(
		&mollusk,
		&proposal_instruction(
			MultisigInstruction::ProposalApprove as u8,
			&multisig_key,
			&proposal_key,
			&members[0],
		),
		&[Check::err(MultisigError::AlreadyVoted.into())],
	);

	// The second approval settles the threshold of two.
	world.run(
		&mollusk,
		&proposal_instruction(
			MultisigInstruction::ProposalApprove as u8,
			&multisig_key,
			&proposal_key,
			&members[1],
		),
		&[Check::success()],
	);
	let stored = world.get(&proposal_key);
	let state = Proposal::try_from_bytes(stored.data.as_slice())
		.unwrap_or_else(|error| panic!("decode approved proposal: {error:?}"));
	assert_eq!(state.status, STATUS_APPROVED);
	assert_eq!(state.approved_mask.get(), 0b011);

	// Voting on a settled proposal is a status error, not a duplicate.
	world.run(
		&mollusk,
		&proposal_instruction(
			MultisigInstruction::ProposalApprove as u8,
			&multisig_key,
			&proposal_key,
			&members[2],
		),
		&[Check::err(MultisigError::InvalidProposalStatus.into())],
	);
}

#[test]
#[ignore = "build the SBF artifact first"]
fn proposal_revoke_returns_a_settled_proposal_to_active() {
	let now = 1_700_000_000;
	let (mollusk, mut world, multisig_key, proposal_key, members, _) = lifecycle_world(now, None);

	world.run(
		&mollusk,
		&proposal_instruction(
			MultisigInstruction::ProposalActivate as u8,
			&multisig_key,
			&proposal_key,
			&members[0],
		),
		&[Check::success()],
	);
	for member in &members[..2] {
		world.run(
			&mollusk,
			&proposal_instruction(
				MultisigInstruction::ProposalApprove as u8,
				&multisig_key,
				&proposal_key,
				member,
			),
			&[Check::success()],
		);
	}

	// Revoking one approval drops below the threshold: active again.
	world.run(
		&mollusk,
		&proposal_instruction(
			MultisigInstruction::ProposalRevoke as u8,
			&multisig_key,
			&proposal_key,
			&members[0],
		),
		&[Check::success()],
	);
	let stored = world.get(&proposal_key);
	let state = Proposal::try_from_bytes(stored.data.as_slice())
		.unwrap_or_else(|error| panic!("decode revoked proposal: {error:?}"));
	assert_eq!(state.status, STATUS_ACTIVE);
	assert_eq!(state.approved_mask.get(), 0b010);
}

#[test]
#[ignore = "build the SBF artifact first"]
fn vault_execute_transfers_sol_through_the_vault_pda() {
	let now = 1_700_000_000;
	let (mollusk, mut world, multisig_key, proposal_key, members, proposal_bump) =
		lifecycle_world(now, None);

	// Rewrite the proposal as an approved vault transfer from the vault PDA.
	let (vault_key, _vault_bump) = vault_pda(&multisig_key, 0);
	let destination = key(30);
	let message = encode_message_fixture(
		&[vault_key, destination, solana_sdk_ids::system_program::id()],
		&[(2, &[0, 1], &system_transfer_data(2_000_000))],
	);
	world.add(
		proposal_key,
		stored_account(
			proposal_data(
				&multisig_key,
				&members[0],
				1,
				KIND_VAULT,
				STATUS_APPROVED,
				now - 1,
				Some(&message),
				None,
				proposal_bump,
			),
			RENT_LAMPORTS,
		),
	);
	world.add(vault_key, system_account(VAULT_LAMPORTS));
	world.add(destination, system_account(0));

	let instruction = Instruction::new_with_bytes(
		program_id(),
		&empty_ix_data(MultisigInstruction::VaultExecute as u8),
		vec![
			AccountMeta::new_readonly(multisig_key, false),
			AccountMeta::new(proposal_key, false),
			AccountMeta::new_readonly(members[2], true),
			clock_meta(),
			// Message accounts: vault, destination, system program.
			AccountMeta::new(vault_key, false),
			AccountMeta::new(destination, false),
			AccountMeta::new_readonly(solana_sdk_ids::system_program::id(), false),
		],
	);
	let result = world.run(&mollusk, &instruction, &[Check::success()]);

	assert_eq!(account(&result, &destination).lamports, 2_000_000);
	assert_eq!(
		account(&result, &vault_key).lamports,
		VAULT_LAMPORTS - 2_000_000
	);
	let stored = account(&result, &proposal_key);
	let state = Proposal::try_from_bytes(stored.data.as_slice())
		.unwrap_or_else(|error| panic!("decode executed proposal: {error:?}"));
	assert_eq!(state.status, STATUS_EXECUTED);
}

#[test]
#[ignore = "build the SBF artifact first"]
fn vault_execute_rejects_a_message_that_reuses_the_proposal_account() {
	let now = 1_700_000_000;
	let (mollusk, mut world, multisig_key, proposal_key, members, proposal_bump) =
		lifecycle_world(now, None);

	// The message declares the proposal account itself as writable. Pina's
	// account parser refuses the duplicated writable account before any state
	// is read, so the on-chain protected-account check behind it stays
	// defense-in-depth for callers this parser cannot express.
	let message = encode_message_fixture(
		&[proposal_key, solana_sdk_ids::system_program::id()],
		&[(1, &[0], &[])],
	);
	world.add(
		proposal_key,
		stored_account(
			proposal_data(
				&multisig_key,
				&members[0],
				1,
				KIND_VAULT,
				STATUS_APPROVED,
				now - 1,
				Some(&message),
				None,
				proposal_bump,
			),
			RENT_LAMPORTS,
		),
	);

	let instruction = Instruction::new_with_bytes(
		program_id(),
		&empty_ix_data(MultisigInstruction::VaultExecute as u8),
		vec![
			AccountMeta::new_readonly(multisig_key, false),
			AccountMeta::new(proposal_key, false),
			AccountMeta::new_readonly(members[2], true),
			clock_meta(),
			AccountMeta::new(proposal_key, false),
			AccountMeta::new_readonly(solana_sdk_ids::system_program::id(), false),
		],
	);
	world.run(
		&mollusk,
		&instruction,
		&[Check::err(
			pina::PinaProgramError::DuplicateMutableAccount.into(),
		)],
	);
}

#[test]
#[ignore = "build the SBF artifact first"]
fn config_execute_adds_a_member_and_invalidates_prior_proposals() {
	let now = 1_700_000_000;
	let mut mollusk = create_mollusk();
	mollusk.sysvars.clock.unix_timestamp = now;

	let create_key = key(21);
	let members = sorted_member_keys();
	let (multisig_key, multisig_bump) = multisig_pda(&create_key);
	let (proposal_key, proposal_bump) = proposal_pda(&multisig_key, 1);
	let new_member = key(40);

	// One add-member action.
	let mut actions = vec![1_u8, program::ACTION_ADD_MEMBER];
	actions.extend_from_slice(new_member.as_ref());
	actions.push(PERMISSIONS_ALL);

	let mut world = World::new();
	world.add(
		multisig_key,
		stored_account(
			multisig_data(&create_key, 2, 0, 0, &members, multisig_bump, 1),
			RENT_LAMPORTS,
		),
	);
	world.add(
		proposal_key,
		stored_account(
			proposal_data(
				&multisig_key,
				&members[0],
				1,
				KIND_CONFIG,
				STATUS_APPROVED,
				now - 1,
				None,
				Some(&actions),
				proposal_bump,
			),
			RENT_LAMPORTS,
		),
	);
	for member in &members {
		world.add(*member, system_account(RENT_LAMPORTS));
	}
	let (clock_key, clock_account) = mollusk.sysvars.keyed_account_for_clock_sysvar();
	world.add(clock_key, clock_account);
	let (system_key, system_account) = keyed_account_for_system_program();
	world.add(system_key, system_account);

	let instruction = Instruction::new_with_bytes(
		program_id(),
		&empty_ix_data(MultisigInstruction::ConfigExecute as u8),
		vec![
			AccountMeta::new(multisig_key, false),
			AccountMeta::new(proposal_key, false),
			AccountMeta::new_readonly(members[2], true),
			AccountMeta::new(members[0], true),
			AccountMeta::new_readonly(solana_sdk_ids::system_program::id(), false),
			clock_meta(),
			// No rent collector configured: any writable account fills the
			// refund slot, but it must differ from the rent payer because
			// duplicate mutable accounts are refused at parse time.
			AccountMeta::new(members[1], true),
		],
	);
	let result = world.run(&mollusk, &instruction, &[Check::success()]);

	let stored = account(&result, &multisig_key);
	let state = Multisig::try_from_bytes(stored.data.as_slice())
		.unwrap_or_else(|error| panic!("decode resized multisig: {error:?}"));
	let roster = decode_fixture_roster(state.member_roster());
	assert_eq!(roster.1, 4);
	assert!(roster.0[..4].contains(&pina_address(&new_member)));
	// The join took the next generation; the founders keep theirs, aligned
	// with the roster after the sorted insert.
	assert_eq!(state.member_generation.get(), 1);
	let generations = state.member_generations();
	assert_eq!(generations.len(), 4);
	for (position, member) in roster.0[..4].iter().enumerate() {
		let expected = u32::from(*member == pina_address(&new_member));
		assert_eq!(generations[position].get(), expected);
	}
	// The consensus moved, so every prior proposal is stale.
	assert_eq!(state.stale_transaction_index.get(), 1);

	let proposal = account(&result, &proposal_key);
	let proposal_state = Proposal::try_from_bytes(proposal.data.as_slice())
		.unwrap_or_else(|error| panic!("decode executed config proposal: {error:?}"));
	assert_eq!(proposal_state.status, STATUS_EXECUTED);
}

#[test]
#[ignore = "build the SBF artifact first"]
fn spending_limit_use_resets_the_period_and_moves_sol() {
	let now = 1_700_000_000;
	let mut mollusk = create_mollusk();
	mollusk.sysvars.clock.unix_timestamp = now;

	let create_key = key(21);
	let members = sorted_member_keys();
	let (multisig_key, multisig_bump) = multisig_pda(&create_key);
	let (vault_key, _) = vault_pda(&multisig_key, 0);
	let limit_create_key = key(50);
	let (limit_key, limit_bump) = spending_limit_pda(&multisig_key, &limit_create_key);
	let destination = key(60);
	let day = 24 * 60 * 60;

	let mut member_addresses = [Address::default(); 16];
	for (position, member) in members.iter().enumerate() {
		member_addresses[position] = pina_address(member);
	}
	let space = SpendingLimit::projected_bytes(3 * 32, 0).unwrap();
	let mut limit_account = vec![0_u8; space];
	SpendingLimit::initialize(
		&mut limit_account,
		&SpendingLimitPatch::new()
			.bump(limit_bump)
			.multisig(pina_address(&multisig_key))
			.create_key(pina_address(&limit_create_key))
			.vault_index(0)
			.vault_bump(vault_pda(&multisig_key, 0).1)
			.mint(Address::default())
			.amount(100)
			.remaining_amount(0)
			.last_reset(now - 2 * day)
			.period(PERIOD_DAY)
			.replace_members(&flatten_fixture_roster(&member_addresses[..3])[..3 * 32]),
	)
	.unwrap();

	let mut world = World::new();
	world.add(
		multisig_key,
		stored_account(
			multisig_data(&create_key, 2, 0, 0, &members, multisig_bump, 0),
			RENT_LAMPORTS,
		),
	);
	world.add(limit_key, stored_account(limit_account, RENT_LAMPORTS));
	world.add(vault_key, system_account(VAULT_LAMPORTS));
	world.add(destination, system_account(0));
	for member in &members {
		world.add(*member, system_account(RENT_LAMPORTS));
	}
	let (clock_key, clock_account) = mollusk.sysvars.keyed_account_for_clock_sysvar();
	world.add(clock_key, clock_account);
	let (system_key, system_account) = keyed_account_for_system_program();
	world.add(system_key, system_account);

	let mut data = vec![0_u8; SpendingLimitUseIx::SIZE];
	SpendingLimitUseIx::initialize(&mut data, |ix| {
		ix.amount.set(40);
		ix.decimals = 9;
		Ok(())
	})
	.unwrap();

	let filler = program_id();
	let instruction = Instruction::new_with_bytes(
		program_id(),
		&data,
		vec![
			AccountMeta::new_readonly(multisig_key, false),
			AccountMeta::new(limit_key, false),
			AccountMeta::new_readonly(members[0], true),
			AccountMeta::new(vault_key, false),
			AccountMeta::new(destination, false),
			clock_meta(),
			AccountMeta::new_readonly(filler, false), // no vault token account
			AccountMeta::new_readonly(filler, false), // no mint
			AccountMeta::new_readonly(filler, false), // no token program
			AccountMeta::new_readonly(solana_sdk_ids::system_program::id(), false),
		],
	);
	let result = world.run(&mollusk, &instruction, &[Check::success()]);

	assert_eq!(account(&result, &destination).lamports, 40);
	let stored = account(&result, &limit_key);
	let state = SpendingLimit::try_from_bytes(stored.data.as_slice())
		.unwrap_or_else(|error| panic!("decode drawn limit: {error:?}"));
	// The two-day-old anchor rolled two whole days and reset before the draw.
	assert_eq!(state.remaining_amount.get(), 60);
	assert_eq!(state.last_reset.get(), now - 2 * day + 2 * day);
}

#[test]
#[ignore = "build the SBF artifact first"]
fn spending_limit_use_refuses_a_member_who_joined_after_the_grant() {
	let now = 1_700_000_000;
	let mut mollusk = create_mollusk();
	mollusk.sysvars.clock.unix_timestamp = now;

	let create_key = key(21);
	let members = sorted_member_keys();
	let (multisig_key, multisig_bump) = multisig_pda(&create_key);
	let (vault_key, _) = vault_pda(&multisig_key, 0);
	let limit_create_key = key(50);
	let (limit_key, limit_bump) = spending_limit_pda(&multisig_key, &limit_create_key);
	let destination = key(60);

	// The second member left and rejoined at generation 2, after the limit
	// was granted at generation 1; the other two are founders.
	let mut multisig = multisig_data(&create_key, 2, 0, 0, &members, multisig_bump, 0);
	let generations = [PodU32::from(0), PodU32::from(2), PodU32::from(0)];
	Multisig::update(
		&mut multisig,
		&MultisigPatch::new()
			.member_generation(2)
			.replace_member_generations(&generations),
	)
	.expect("record the rejoin");

	let mut member_addresses = [Address::default(); 16];
	for (position, member) in members.iter().enumerate() {
		member_addresses[position] = pina_address(member);
	}
	let space = SpendingLimit::projected_bytes(3 * 32, 0).unwrap();
	let mut limit_account = vec![0_u8; space];
	SpendingLimit::initialize(
		&mut limit_account,
		&SpendingLimitPatch::new()
			.bump(limit_bump)
			.multisig(pina_address(&multisig_key))
			.create_key(pina_address(&limit_create_key))
			.vault_index(0)
			.vault_bump(vault_pda(&multisig_key, 0).1)
			.mint(Address::default())
			.amount(100)
			.remaining_amount(100)
			.last_reset(now)
			.period(PERIOD_DAY)
			.member_generation(1)
			.replace_members(&flatten_fixture_roster(&member_addresses[..3])[..3 * 32]),
	)
	.unwrap();

	let mut world = World::new();
	world.add(multisig_key, stored_account(multisig, RENT_LAMPORTS));
	world.add(limit_key, stored_account(limit_account, RENT_LAMPORTS));
	world.add(vault_key, system_account(VAULT_LAMPORTS));
	world.add(destination, system_account(0));
	for member in &members {
		world.add(*member, system_account(RENT_LAMPORTS));
	}
	let (clock_key, clock_account) = mollusk.sysvars.keyed_account_for_clock_sysvar();
	world.add(clock_key, clock_account);
	let (system_key, system_account) = keyed_account_for_system_program();
	world.add(system_key, system_account);

	let mut data = vec![0_u8; SpendingLimitUseIx::SIZE];
	SpendingLimitUseIx::initialize(&mut data, |ix| {
		ix.amount.set(40);
		ix.decimals = 9;
		Ok(())
	})
	.unwrap();
	let filler = program_id();
	let draw = |drawer: Pubkey| {
		Instruction::new_with_bytes(
			program_id(),
			&data,
			vec![
				AccountMeta::new_readonly(multisig_key, false),
				AccountMeta::new(limit_key, false),
				AccountMeta::new_readonly(drawer, true),
				AccountMeta::new(vault_key, false),
				AccountMeta::new(destination, false),
				clock_meta(),
				AccountMeta::new_readonly(filler, false), // no vault token account
				AccountMeta::new_readonly(filler, false), // no mint
				AccountMeta::new_readonly(filler, false), // no token program
				AccountMeta::new_readonly(solana_sdk_ids::system_program::id(), false),
			],
		)
	};

	// The rejoined member is a current member named on the roster, but the
	// grant predates their return.
	world.run(
		&mollusk,
		&draw(members[1]),
		&[Check::err(MultisigError::Unauthorized.into())],
	);

	// A founder's grant is untouched by the other member's departure.
	let result = world.run(&mollusk, &draw(members[0]), &[Check::success()]);
	assert_eq!(account(&result, &destination).lamports, 40);
}

#[test]
#[ignore = "build the SBF artifact first"]
fn proposal_close_refunds_the_rent_collector() {
	let now = 1_700_000_000;
	let mut mollusk = create_mollusk();
	mollusk.sysvars.clock.unix_timestamp = now;

	let create_key = key(21);
	let members = sorted_member_keys();
	let (multisig_key, multisig_bump) = multisig_pda(&create_key);
	let (proposal_key, proposal_bump) = proposal_pda(&multisig_key, 1);
	let collector = key(70);

	let mut multisig = multisig_data(&create_key, 2, 0, 0, &members, multisig_bump, 1);
	Multisig::update(
		&mut multisig,
		&MultisigPatch::new().rent_collector(pina_address(&collector)),
	)
	.expect("set rent collector");

	let mut world = World::new();
	world.add(multisig_key, stored_account(multisig, RENT_LAMPORTS));
	world.add(
		proposal_key,
		stored_account(
			proposal_data(
				&multisig_key,
				&members[0],
				1,
				KIND_VAULT,
				STATUS_EXECUTED,
				now,
				None,
				None,
				proposal_bump,
			),
			RENT_LAMPORTS,
		),
	);
	world.add(collector, system_account(0));
	let (clock_key, clock_account) = mollusk.sysvars.keyed_account_for_clock_sysvar();
	world.add(clock_key, clock_account);

	let instruction = Instruction::new_with_bytes(
		program_id(),
		&empty_ix_data(MultisigInstruction::ProposalClose as u8),
		vec![
			AccountMeta::new_readonly(multisig_key, false),
			AccountMeta::new(proposal_key, false),
			AccountMeta::new(collector, false),
			clock_meta(),
		],
	);
	let result = world.run(&mollusk, &instruction, &[Check::success()]);

	assert_eq!(account(&result, &collector).lamports, RENT_LAMPORTS);
	assert_eq!(account(&result, &proposal_key).lamports, 0);
}

/// Spend-limit actions stay behind a governed proposal: the config authority
/// manages configuration, but custody is what the members hold, so the
/// instant authority path must refuse `AddSpendingLimit` instead of letting
/// the authority grant itself an allowance and drain the vault.
#[test]
#[ignore = "build the SBF artifact first"]
fn config_authority_execute_rejects_add_spending_limit() {
	let now = 1_700_000_000;
	let mut mollusk = create_mollusk();
	mollusk.sysvars.clock.unix_timestamp = now;

	let create_key = key(21);
	let authority = key(80);
	let rent_payer = key(81);
	// Fills the refund slot: no rent collector is configured, so any writable
	// account works, but it must differ from the rent payer because duplicate
	// mutable accounts are refused at parse time.
	let refund_filler = key(83);
	let members = sorted_member_keys();
	let (multisig_key, multisig_bump) = multisig_pda(&create_key);

	// A fully-formed AddSpendingLimit action: the rejection must come from the
	// action kind, not from a malformed stream.
	let limit_create_key = key(82);
	let mut actions = vec![1_u8, program::ACTION_ADD_SPENDING_LIMIT];
	actions.extend_from_slice(limit_create_key.as_ref());
	actions.push(0_u8); // vault index
	actions.extend_from_slice(Address::default().as_ref()); // SOL
	actions.extend_from_slice(&1_000_u64.to_le_bytes());
	actions.push(PERIOD_DAY);
	actions.push(1_u8); // members
	actions.extend_from_slice(members[0].as_ref());
	actions.push(0_u8); // destinations: unrestricted

	let mut multisig = multisig_data(&create_key, 2, 0, 0, &members, multisig_bump, 0);
	Multisig::update(
		&mut multisig,
		&MultisigPatch::new().config_authority(pina_address(&authority)),
	)
	.unwrap_or_else(|error| panic!("install the config authority: {error:?}"));

	let mut data = vec![0_u8; program::ConfigAuthorityExecuteIx::SIZE];
	program::ConfigAuthorityExecuteIx::initialize(&mut data, |ix| {
		ix.actions_len.set(actions.len() as u16);
		ix.actions[..actions.len()].copy_from_slice(&actions);
		Ok(())
	})
	.unwrap();

	let instruction = Instruction::new_with_bytes(
		program_id(),
		&data,
		vec![
			AccountMeta::new(multisig_key, false),
			AccountMeta::new_readonly(authority, true),
			AccountMeta::new(rent_payer, true),
			AccountMeta::new_readonly(solana_sdk_ids::system_program::id(), false),
			clock_meta(),
			AccountMeta::new(refund_filler, true),
		],
	);

	let mut world = World::new();
	world.add(multisig_key, stored_account(multisig, RENT_LAMPORTS));
	world.add(authority, system_account(RENT_LAMPORTS));
	world.add(rent_payer, system_account(RENT_LAMPORTS));
	world.add(refund_filler, system_account(RENT_LAMPORTS));
	let (clock_key, clock_account) = mollusk.sysvars.keyed_account_for_clock_sysvar();
	world.add(clock_key, clock_account);
	let (system_key, system_account) = keyed_account_for_system_program();
	world.add(system_key, system_account);

	world.run(
		&mollusk,
		&instruction,
		&[Check::err(
			MultisigError::SpendingLimitRequiresProposal.into(),
		)],
	);

	// The same authority still executes the configuration actions it owns, so
	// the refusal is scoped to custody rather than to the instruction.
	let mut timelock_actions = vec![1_u8, program::ACTION_SET_TIME_LOCK];
	timelock_actions.extend_from_slice(&3600_u32.to_le_bytes());
	let mut allowed = vec![0_u8; program::ConfigAuthorityExecuteIx::SIZE];
	program::ConfigAuthorityExecuteIx::initialize(&mut allowed, |ix| {
		ix.actions_len.set(timelock_actions.len() as u16);
		ix.actions[..timelock_actions.len()].copy_from_slice(&timelock_actions);
		Ok(())
	})
	.unwrap();
	let allowed_instruction = Instruction::new_with_bytes(
		program_id(),
		&allowed,
		vec![
			AccountMeta::new(multisig_key, false),
			AccountMeta::new_readonly(authority, true),
			AccountMeta::new(rent_payer, true),
			AccountMeta::new_readonly(solana_sdk_ids::system_program::id(), false),
			clock_meta(),
			AccountMeta::new(refund_filler, true),
		],
	);
	let result = world.run(&mollusk, &allowed_instruction, &[Check::success()]);
	let stored = account(&result, &multisig_key);
	let state = Multisig::try_from_bytes(stored.data.as_slice())
		.unwrap_or_else(|error| panic!("decode configured multisig: {error:?}"));
	assert_eq!(state.timelock.get(), 3600);
}

/// A vault message may never write program-owned state it does not sign for.
/// A spending-limit account is writable, not a message signer, and owned by
/// this program, so a proposal that names it must be refused rather than let
/// a single approved transfer mutate another governed object mid-message.
#[test]
#[ignore = "build the SBF artifact first"]
fn vault_execute_rejects_a_program_owned_writable_non_signer() {
	let now = 1_700_000_000;
	let (mollusk, mut world, multisig_key, proposal_key, members, proposal_bump) =
		lifecycle_world(now, None);

	// A real spending-limit account: program-owned, writable, and named by the
	// message as a plain (non-signer) writable account.
	let (vault_key, _vault_bump) = vault_pda(&multisig_key, 0);
	let limit_create_key = key(50);
	let (limit_key, limit_bump) = spending_limit_pda(&multisig_key, &limit_create_key);
	let mut member_addresses = [Address::default(); 16];
	for (position, member) in members.iter().enumerate() {
		member_addresses[position] = pina_address(member);
	}
	let space = SpendingLimit::projected_bytes(3 * 32, 0).unwrap();
	let mut limit_account = vec![0_u8; space];
	SpendingLimit::initialize(
		&mut limit_account,
		&SpendingLimitPatch::new()
			.bump(limit_bump)
			.multisig(pina_address(&multisig_key))
			.create_key(pina_address(&limit_create_key))
			.vault_index(0)
			.vault_bump(vault_pda(&multisig_key, 0).1)
			.mint(Address::default())
			.amount(100)
			.remaining_amount(0)
			.last_reset(now)
			.period(PERIOD_DAY)
			.replace_members(&flatten_fixture_roster(&member_addresses[..3])[..3 * 32]),
	)
	.unwrap();
	world.add(limit_key, stored_account(limit_account, RENT_LAMPORTS));
	world.add(vault_key, system_account(VAULT_LAMPORTS));

	// The message declares the vault as its writable signer and the limit as a
	// writable non-signer, then targets the limit with a system transfer: the
	// account is writable, not a message signer, and owned by this program.
	let message = encode_message_fixture(
		&[vault_key, limit_key, solana_sdk_ids::system_program::id()],
		&[(2, &[1], &system_transfer_data(0))],
	);
	world.add(
		proposal_key,
		stored_account(
			proposal_data(
				&multisig_key,
				&members[0],
				1,
				KIND_VAULT,
				STATUS_APPROVED,
				now - 1,
				Some(&message),
				None,
				proposal_bump,
			),
			RENT_LAMPORTS,
		),
	);

	let instruction = Instruction::new_with_bytes(
		program_id(),
		&empty_ix_data(MultisigInstruction::VaultExecute as u8),
		vec![
			AccountMeta::new_readonly(multisig_key, false),
			AccountMeta::new(proposal_key, false),
			AccountMeta::new_readonly(members[2], true),
			clock_meta(),
			AccountMeta::new(vault_key, false),
			AccountMeta::new(limit_key, false),
			AccountMeta::new_readonly(solana_sdk_ids::system_program::id(), false),
		],
	);
	world.run(
		&mollusk,
		&instruction,
		&[Check::err(MultisigError::ProtectedAccount.into())],
	);

	// The program-owned account is untouched and the proposal still holds its
	// approval: a refused execution rolls back whole.
	let stored = world.get(&proposal_key);
	let state = Proposal::try_from_bytes(stored.data.as_slice())
		.unwrap_or_else(|error| panic!("decode refused proposal: {error:?}"));
	assert_eq!(state.status, STATUS_APPROVED);
	assert_eq!(
		world.get(&limit_key).data[0],
		MultisigAccountType::SpendingLimit as u8,
		"the limit state is intact"
	);
}
