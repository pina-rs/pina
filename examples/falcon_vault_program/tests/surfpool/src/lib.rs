//! Live Surfpool end-to-end tests for `falcon_vault_program`.
//!
//! Exercises all five instructions over SIMD-0385 Transaction v1:
//! - `InitializeVault`: single-allocation 8-byte-aligned 1,024-byte Falcon-512
//!   NTT prepared public key inside a `Vault` PDA (`<= 10 KiB`).
//! - `AuthorizeDomain`: 666-byte compact Falcon-512 signature over a
//!   domain-separated action digest, plus tampered-signature rejection.
//! - `AuthorizeIntrospected`: top-level stack-height guard + single-syscall
//!   `hash_instructions_sysvar_excluding_current_ix_data` over the live
//!   Instructions sysvar with the 666-byte Falcon-512 signature excluded.
//! - `RotateProofScheme`: cryptographic proof-scheme agility rotation
//!   (`Groth16Bn254` -> `HashStark` -> `LatticeZk`) and unauthorized rejection.
//! - `CloseVault`: stateless vault closure with full rent reclamation.

#![cfg(test)]

use pina::Address;
use pina::PinaAccount as _;
use pina::introspection::INSTRUCTIONS_ID;
use pina::quantum::SignatureScheme;
use pina::quantum::domain_digest;
use pina::quantum::falcon512;
use pina::quantum::hash_identity;
use pina_test::AccountMeta;
use pina_test::Instruction;
use pina_test::Keypair;
use pina_test::ProgramTest;
use pina_test::Pubkey;
use pina_test::Signer;
use pina_test::TransactionFormat;
use pina_test::assert_custom_error;
use pina_test::default_budget;

#[allow(unused_attributes)]
#[path = "../../../src/lib.rs"]
mod program;

use program::AuthorizeDomainIx;
use program::AuthorizeDomainIxPatch;
use program::AuthorizeIntrospectedIx;
use program::AuthorizeIntrospectedIxPatch;
use program::CloseVaultIx;
use program::FalconVaultError;
use program::InitializeVaultIx;
use program::InitializeVaultIxPatch;
use program::PROOF_SCHEME_GROTH16_BN254;
use program::PROOF_SCHEME_HASH_STARK;
use program::PROOF_SCHEME_LATTICE_ZK;
use program::RotateProofSchemeIx;
use program::SEED_VAULT;
use program::Vault;

const FUND: u64 = 1_000_000_000;
const SYSTEM_ID: Pubkey = Pubkey::new_from_array([0; 32]);
const HIGH_CU_LIMIT: u32 = 400_000;

const FALCON512_PK: &[u8; falcon512::FALCON_512_PUBKEY_LEN] =
	include_bytes!("../fixtures/falcon512_pk.bin");
const FALCON512_SIG_DOMAIN: &[u8; falcon512::FALCON_512_SIGNATURE_LEN] =
	include_bytes!("../fixtures/falcon512_sig_domain.bin");
const FALCON512_SIG_INTROSPECTED: &[u8; falcon512::FALCON_512_SIGNATURE_LEN] =
	include_bytes!("../fixtures/falcon512_sig_introspected.bin");

fn program_id() -> Pubkey {
	let bytes: &[u8] = program::ID.as_ref();
	Pubkey::new_from_array(
		bytes
			.try_into()
			.unwrap_or_else(|error| panic!("32-byte program id: {error:?}")),
	)
}

fn instructions_sysvar() -> Pubkey {
	let bytes: &[u8] = INSTRUCTIONS_ID.as_ref();
	Pubkey::new_from_array(
		bytes
			.try_into()
			.unwrap_or_else(|error| panic!("32-byte instructions sysvar id: {error:?}")),
	)
}

fn to_pina_address(pubkey: &Pubkey) -> Address {
	Address::new_from_array(pubkey.to_bytes())
}

fn vault_pda(identity_hash: &[u8; 32]) -> (Pubkey, u8) {
	Pubkey::find_program_address(&[SEED_VAULT, identity_hash], &program_id())
}

fn authority_keypair() -> Keypair {
	Keypair::new_from_array([0x61; 32])
}

fn stranger_keypair() -> Keypair {
	Keypair::new_from_array([0x62; 32])
}

fn recipient_keypair() -> Keypair {
	Keypair::new_from_array([0x63; 32])
}

fn initialize_vault_ix(
	payer: Pubkey,
	vault: Pubkey,
	bump: u8,
	proof_scheme: u8,
	close_authority: Pubkey,
	raw_public_key: &[u8],
) -> Instruction {
	let patch = InitializeVaultIxPatch::new()
		.bump(bump)
		.proof_scheme(proof_scheme)
		.close_authority(to_pina_address(&close_authority))
		.replace_raw_public_key(raw_public_key);
	let mut wire = [0u8; InitializeVaultIx::MAX_SIZE];
	let written = InitializeVaultIx::initialize(&mut wire, &patch)
		.unwrap_or_else(|error| panic!("encode InitializeVaultIx: {error:?}"));
	assert_eq!(
		written,
		InitializeVaultIx::HEADER_SIZE + raw_public_key.len()
	);

	Instruction::new_with_bytes(
		program_id(),
		&wire[..written],
		vec![
			AccountMeta::new(payer, true),
			AccountMeta::new(vault, false),
			AccountMeta::new_readonly(SYSTEM_ID, false),
		],
	)
}

fn authorize_domain_ix(vault: Pubkey, action_tag: u64, signature: &[u8]) -> Instruction {
	let patch = AuthorizeDomainIxPatch::new()
		.action_tag(action_tag)
		.replace_signature(signature);
	let mut wire = [0u8; AuthorizeDomainIx::MAX_SIZE];
	let written = AuthorizeDomainIx::initialize(&mut wire, &patch)
		.unwrap_or_else(|error| panic!("encode AuthorizeDomainIx: {error:?}"));
	assert_eq!(written, AuthorizeDomainIx::HEADER_SIZE + signature.len());

	Instruction::new_with_bytes(
		program_id(),
		&wire[..written],
		vec![AccountMeta::new(vault, false)],
	)
}

fn authorize_introspected_ix(vault: Pubkey, action_tag: u64, signature: &[u8]) -> Instruction {
	let patch = AuthorizeIntrospectedIxPatch::new()
		.action_tag(action_tag)
		.replace_signature(signature);
	let mut wire = [0u8; AuthorizeIntrospectedIx::MAX_SIZE];
	let written = AuthorizeIntrospectedIx::initialize(&mut wire, &patch)
		.unwrap_or_else(|error| panic!("encode AuthorizeIntrospectedIx: {error:?}"));
	assert_eq!(
		written,
		AuthorizeIntrospectedIx::HEADER_SIZE + signature.len()
	);

	Instruction::new_with_bytes(
		program_id(),
		&wire[..written],
		vec![
			AccountMeta::new(vault, false),
			AccountMeta::new_readonly(instructions_sysvar(), false),
		],
	)
}

fn rotate_proof_scheme_ix(authority: Pubkey, vault: Pubkey, proof_scheme: u8) -> Instruction {
	let mut wire = [0u8; RotateProofSchemeIx::SIZE];
	RotateProofSchemeIx::initialize(&mut wire, |ix| {
		ix.proof_scheme = proof_scheme;
		Ok(())
	})
	.unwrap_or_else(|error| panic!("encode RotateProofSchemeIx: {error:?}"));

	Instruction::new_with_bytes(
		program_id(),
		&wire,
		vec![
			AccountMeta::new_readonly(authority, true),
			AccountMeta::new(vault, false),
		],
	)
}

fn close_vault_ix(authority: Pubkey, vault: Pubkey, recipient: Pubkey) -> Instruction {
	let mut wire = [0u8; CloseVaultIx::SIZE];
	CloseVaultIx::initialize(&mut wire, |_| Ok(()))
		.unwrap_or_else(|error| panic!("encode CloseVaultIx: {error:?}"));

	Instruction::new_with_bytes(
		program_id(),
		&wire,
		vec![
			AccountMeta::new_readonly(authority, true),
			AccountMeta::new(vault, false),
			AccountMeta::new(recipient, false),
		],
	)
}

#[test]
#[ignore = "run with pina test"]
fn falcon_vault_end_to_end_on_surfpool() {
	pina_test::run(async {
		let mut program = ProgramTest::start(program_id())
			.await
			.unwrap_or_else(|error| panic!("start Surfpool for falcon_vault_program: {error:?}"));
		program = program.with_transaction_format(TransactionFormat::V1(
			default_budget().with_compute_unit_limit(HIGH_CU_LIMIT),
		));

		let authority = authority_keypair();
		let stranger = stranger_keypair();
		let recipient = recipient_keypair();
		for key in [authority.pubkey(), stranger.pubkey(), recipient.pubkey()] {
			program
				.fund(&key, FUND)
				.unwrap_or_else(|error| panic!("fund account: {error:?}"));
		}

		let id_hash = hash_identity(SignatureScheme::Falcon512, FALCON512_PK);
		let (vault, bump) = vault_pda(&id_hash);
		assert!(!vault.is_on_curve(), "vault PDA must be off-curve");

		// 1. Initialize vault in a single <=10 KiB allocation preparing the
		//    897-byte wire public key into an 8-byte-aligned 1,024-byte NTT key.
		program
			.send_with_signers(
				initialize_vault_ix(
					authority.pubkey(),
					vault,
					bump,
					PROOF_SCHEME_GROTH16_BN254,
					authority.pubkey(),
					FALCON512_PK,
				),
				&[&authority],
			)
			.unwrap_or_else(|error| panic!("initialize Falcon-512 vault: {error:?}"));

		let acct = program
			.account(&vault)
			.unwrap_or_else(|error| panic!("fetch initialized vault: {error:?}"));
		let state = Vault::try_from_bytes(&acct.data)
			.unwrap_or_else(|error| panic!("decode vault: {error:?}"));
		assert_eq!(state.scheme, SignatureScheme::Falcon512.as_u8());
		assert_eq!(state.proof_scheme, PROOF_SCHEME_GROTH16_BN254);
		assert_eq!(state.identity_hash, id_hash);
		assert_eq!(state.action_count.get(), 0);

		// 2. Verify a 666-byte compact Falcon-512 signature over a
		//    domain-separated digest using the zero-copy prepared key.
		program
			.send_with_signers(authorize_domain_ix(vault, 1, FALCON512_SIG_DOMAIN), &[])
			.unwrap_or_else(|error| panic!("authorize Falcon-512 domain action: {error:?}"));

		let acct = program
			.account(&vault)
			.unwrap_or_else(|error| panic!("fetch vault after domain auth: {error:?}"));
		let state = Vault::try_from_bytes(&acct.data)
			.unwrap_or_else(|error| panic!("decode vault: {error:?}"));
		assert_eq!(state.action_count.get(), 1);
		assert_eq!(
			state.last_digest,
			domain_digest(&program::ID, b"authorize-falcon", &1u64.to_le_bytes())
		);

		// Tampered signature must fail.
		let mut bad_sig = *FALCON512_SIG_DOMAIN;
		bad_sig[10] ^= 0x01;
		program
			.send_with_signers(authorize_domain_ix(vault, 1, &bad_sig), &[])
			.expect_err("tampered Falcon-512 signature must fail");

		// 3. Verify a 666-byte compact Falcon-512 signature over the
		//    single-syscall Instructions-sysvar exclusion SHA-256 digest!
		program
			.send_with_signers(
				authorize_introspected_ix(vault, 2, FALCON512_SIG_INTROSPECTED),
				&[],
			)
			.unwrap_or_else(|error| {
				panic!("authorize Falcon-512 via Instructions-sysvar exclusion hash: {error:?}")
			});

		let acct = program
			.account(&vault)
			.unwrap_or_else(|error| panic!("fetch vault after introspected auth: {error:?}"));
		let state = Vault::try_from_bytes(&acct.data)
			.unwrap_or_else(|error| panic!("decode vault: {error:?}"));
		assert_eq!(state.action_count.get(), 2);

		// Different action_tag alters the hashed sysvar bytes and must fail.
		program
			.send_with_signers(
				authorize_introspected_ix(vault, 3, FALCON512_SIG_INTROSPECTED),
				&[],
			)
			.expect_err("mutated action_tag must invalidate Instructions-sysvar digest");

		// 4. Proof-scheme agility: rotate Groth16Bn254 -> HashStark -> LatticeZk.
		let unauth_err = program
			.send_with_signers(
				rotate_proof_scheme_ix(stranger.pubkey(), vault, PROOF_SCHEME_HASH_STARK),
				&[&stranger],
			)
			.expect_err("stranger must not rotate proof scheme");
		assert_custom_error(&unauth_err, FalconVaultError::Unauthorized as u32);

		let bad_scheme_err = program
			.send_with_signers(
				rotate_proof_scheme_ix(authority.pubkey(), vault, 99),
				&[&authority],
			)
			.expect_err("unknown proof scheme must fail");
		assert_custom_error(&bad_scheme_err, FalconVaultError::InvalidProofScheme as u32);

		program
			.send_with_signers(
				rotate_proof_scheme_ix(authority.pubkey(), vault, PROOF_SCHEME_HASH_STARK),
				&[&authority],
			)
			.unwrap_or_else(|error| panic!("rotate to HashStark: {error:?}"));
		program
			.send_with_signers(
				rotate_proof_scheme_ix(authority.pubkey(), vault, PROOF_SCHEME_LATTICE_ZK),
				&[&authority],
			)
			.unwrap_or_else(|error| panic!("rotate to LatticeZk: {error:?}"));

		let acct = program
			.account(&vault)
			.unwrap_or_else(|error| panic!("fetch vault after rotation: {error:?}"));
		let state = Vault::try_from_bytes(&acct.data)
			.unwrap_or_else(|error| panic!("decode vault: {error:?}"));
		assert_eq!(state.proof_scheme, PROOF_SCHEME_LATTICE_ZK);

		// 4b. Verify all four PDA rejection paths by mutating only the stored
		//     bump on the canonical vault address and asserting `InvalidSeeds`
		//     with unchanged state.
		let mut bad_vault_data = acct.data.clone();
		{
			let bad_vault = Vault::try_from_bytes_mut(&mut bad_vault_data)
				.unwrap_or_else(|error| panic!("decode mutable vault: {error:?}"));
			bad_vault.bump = bad_vault.bump.wrapping_add(1);
		}
		program
			.install_historical_account(&pina_test::HistoricalAccount::new(
				1,
				vault,
				program_id(),
				bad_vault_data.clone(),
			))
			.unwrap_or_else(|error| panic!("install bad-bump vault fixture: {error:?}"));

		for (label, ix, signers) in [
			(
				"AuthorizeDomain",
				authorize_domain_ix(vault, 1, FALCON512_SIG_DOMAIN),
				Vec::new(),
			),
			(
				"AuthorizeIntrospected",
				authorize_introspected_ix(vault, 2, FALCON512_SIG_INTROSPECTED),
				Vec::new(),
			),
			(
				"RotateProofScheme",
				rotate_proof_scheme_ix(authority.pubkey(), vault, PROOF_SCHEME_GROTH16_BN254),
				vec![&authority as &dyn Signer],
			),
			(
				"CloseVault",
				close_vault_ix(authority.pubkey(), vault, recipient.pubkey()),
				vec![&authority as &dyn Signer],
			),
		] {
			let err = program
				.send_with_signers(ix, &signers)
				.expect_err(&format!("{label} must reject mismatched stored bump"));
			assert_eq!(
				err.transaction_error(),
				Some(pina_test::TransactionError::InstructionError(
					0,
					pina_test::InstructionError::InvalidSeeds,
				)),
				"{label} expected InvalidSeeds, got {err:?}"
			);
			let after = program
				.account(&vault)
				.unwrap_or_else(|error| panic!("fetch vault after {label} rejection: {error:?}"));
			assert_eq!(
				after.data, bad_vault_data,
				"{label} rejection must leave vault state unchanged"
			);
		}

		program
			.install_historical_account(&pina_test::HistoricalAccount::new(
				1,
				vault,
				program_id(),
				acct.data.clone(),
			))
			.unwrap_or_else(|error| panic!("restore valid vault fixture: {error:?}"));

		// 5. Close stateless Falcon-512 vault and reclaim rent.
		let recipient_before = program
			.balance(&recipient.pubkey())
			.unwrap_or_else(|error| panic!("recipient balance before close: {error:?}"));
		program
			.send_with_signers(
				close_vault_ix(authority.pubkey(), vault, recipient.pubkey()),
				&[&authority],
			)
			.unwrap_or_else(|error| panic!("close stateless Falcon-512 vault: {error:?}"));
		let recipient_after = program
			.balance(&recipient.pubkey())
			.unwrap_or_else(|error| panic!("recipient balance after close: {error:?}"));
		assert!(
			recipient_after > recipient_before,
			"closing Falcon-512 vault must refund rent to recipient"
		);

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop Surfpool: {error:?}"));
	});
}
