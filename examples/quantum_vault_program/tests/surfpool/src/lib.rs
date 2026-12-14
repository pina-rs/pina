//! Live Surfpool end-to-end tests for `quantum_vault_program`.
//!
//! Exercises all eight instructions over SIMD-0385 Transaction v1:
//! - Winternitz one-time signature vault (849-byte compact signature + replay rejection + non-closable guard)
//! - Stateful 256-leaf XMSS vault (1,037-byte compact signature + monotonic leaf skip + replay rejection + non-closable guard)
//! - Stateless FIPS 204 ML-DSA-44 vault (>20 KiB staged prepared-key allocation across 3 steps,
//!   in-place 4-byte-aligned `prepare_into`, 2,420-byte compact signature verification, tampered
//!   signature rejection, and stateless vault closure with rent reclamation)
//! - Single-transaction batched Transaction v1 staged key growth (`InitStagedKey` + 2x `GrowStagedKey`)
//!
//! Uses deterministic keypair seeds and deterministic LCG/KAT fixtures so recorded
//! compute-unit benchmarks stay reproducible across runs.

#![cfg(test)]

use pina::Address;
use pina::PinaAccount as _;
use pina::quantum::SignatureScheme;
use pina::quantum::StagedAccountStatus;
use pina::quantum::domain_digest;
use pina::quantum::hash_identity;
use pina::quantum::ml_dsa;
use pina::quantum::winternitz;
use pina::quantum::xmss;
use pina_test::AccountMeta;
use pina_test::Instruction;
use pina_test::Keypair;
use pina_test::ProgramTest;
use pina_test::Pubkey;
use pina_test::Signer;
use pina_test::TransactionFormat;
use pina_test::assert_custom_error;
use pina_test::default_budget;
use solana_winternitz::hazmat::SecretKey as WinternitzSecretKey;
use solana_xmss::hazmat::SecretKey as XmssSecretKey;

#[allow(unused_attributes)]
#[path = "../../../src/lib.rs"]
mod program;

use program::AuthorizeMlDsa44Ix;
use program::AuthorizeMlDsa44IxPatch;
use program::AuthorizeWinternitzIx;
use program::AuthorizeWinternitzIxPatch;
use program::AuthorizeXmssIx;
use program::AuthorizeXmssIxPatch;
use program::CloseVaultIx;
use program::FinalizeStagedKeyIx;
use program::FinalizeStagedKeyIxPatch;
use program::GrowStagedKeyIx;
use program::InitStagedKeyIx;
use program::InitializeVaultIx;
use program::QuantumVaultError;
use program::SEED_STAGED_KEY;
use program::SEED_VAULT;
use program::STAGED_KEY_HEADER_LEN;
use program::STAGED_KEY_TAG;
use program::STAGED_MLDSA44_ACCOUNT_SIZE;
use program::Vault;

const FUND: u64 = 1_000_000_000;
const SYSTEM_ID: Pubkey = Pubkey::new_from_array([0; 32]);
const HIGH_CU_LIMIT: u32 = 1_400_000;

const MLDSA44_PK: &[u8; ml_dsa::ml_dsa_44::PUBLIC_KEY_LEN] =
	include_bytes!("../fixtures/mldsa44_pk.bin");
const MLDSA44_SIG_ACTION1: &[u8; ml_dsa::ml_dsa_44::SIGNATURE_LEN] =
	include_bytes!("../fixtures/mldsa44_sig_action1.bin");

fn program_id() -> Pubkey {
	let bytes: &[u8] = program::ID.as_ref();
	Pubkey::new_from_array(
		bytes
			.try_into()
			.unwrap_or_else(|error| panic!("32-byte program id: {error:?}")),
	)
}

fn to_pina_address(pubkey: &Pubkey) -> Address {
	Address::new_from_array(pubkey.to_bytes())
}

fn vault_pda(_scheme: SignatureScheme, identity_hash: &[u8; 32]) -> (Pubkey, u8) {
	Pubkey::find_program_address(&[SEED_VAULT, identity_hash], &program_id())
}

fn staged_key_pda(identity_hash: &[u8; 32]) -> (Pubkey, u8) {
	Pubkey::find_program_address(&[SEED_STAGED_KEY, identity_hash], &program_id())
}

fn authority_keypair() -> Keypair {
	Keypair::new_from_array([0x51; 32])
}

fn recipient_keypair() -> Keypair {
	Keypair::new_from_array([0x52; 32])
}

fn initialize_vault_ix(
	payer: Pubkey,
	vault: Pubkey,
	bump: u8,
	scheme: SignatureScheme,
	identity_hash: [u8; 32],
	close_authority: Pubkey,
	max_leaves: u32,
) -> Instruction {
	let mut wire = [0u8; InitializeVaultIx::SIZE];
	InitializeVaultIx::initialize(&mut wire, |ix| {
		ix.bump = bump;
		ix.scheme = scheme.as_u8();
		ix.identity_hash = identity_hash;
		ix.close_authority = to_pina_address(&close_authority);
		ix.max_leaves.set(max_leaves);
		Ok(())
	})
	.unwrap_or_else(|error| panic!("encode InitializeVaultIx: {error:?}"));

	Instruction::new_with_bytes(
		program_id(),
		&wire,
		vec![
			AccountMeta::new(payer, true),
			AccountMeta::new(vault, false),
			AccountMeta::new_readonly(SYSTEM_ID, false),
		],
	)
}

fn authorize_winternitz_ix(
	vault: Pubkey,
	action_tag: u64,
	public_key: [u8; winternitz::PUBLIC_KEY_LEN],
	signature: &[u8],
) -> Instruction {
	let patch = AuthorizeWinternitzIxPatch::new()
		.action_tag(action_tag)
		.public_key(public_key)
		.replace_signature(signature);
	let mut wire = [0u8; AuthorizeWinternitzIx::MAX_SIZE];
	let written = AuthorizeWinternitzIx::initialize(&mut wire, &patch)
		.unwrap_or_else(|error| panic!("encode AuthorizeWinternitzIx: {error:?}"));
	assert_eq!(
		written,
		AuthorizeWinternitzIx::HEADER_SIZE + signature.len()
	);

	Instruction::new_with_bytes(
		program_id(),
		&wire[..written],
		vec![AccountMeta::new(vault, false)],
	)
}

fn authorize_xmss_ix(
	vault: Pubkey,
	action_tag: u64,
	public_key: [u8; xmss::PUBLIC_KEY_LEN],
	signature: &[u8],
) -> Instruction {
	let patch = AuthorizeXmssIxPatch::new()
		.action_tag(action_tag)
		.public_key(public_key)
		.replace_signature(signature);
	let mut wire = [0u8; AuthorizeXmssIx::MAX_SIZE];
	let written = AuthorizeXmssIx::initialize(&mut wire, &patch)
		.unwrap_or_else(|error| panic!("encode AuthorizeXmssIx: {error:?}"));
	assert_eq!(written, AuthorizeXmssIx::HEADER_SIZE + signature.len());

	Instruction::new_with_bytes(
		program_id(),
		&wire[..written],
		vec![AccountMeta::new(vault, false)],
	)
}

fn init_staged_key_ix(
	payer: Pubkey,
	staged_key: Pubkey,
	bump: u8,
	identity_hash: [u8; 32],
) -> Instruction {
	let mut wire = [0u8; InitStagedKeyIx::SIZE];
	InitStagedKeyIx::initialize(&mut wire, |ix| {
		ix.bump = bump;
		ix.identity_hash = identity_hash;
		Ok(())
	})
	.unwrap_or_else(|error| panic!("encode InitStagedKeyIx: {error:?}"));

	Instruction::new_with_bytes(
		program_id(),
		&wire,
		vec![
			AccountMeta::new(payer, true),
			AccountMeta::new(staged_key, false),
			AccountMeta::new_readonly(SYSTEM_ID, false),
		],
	)
}

fn grow_staged_key_ix(payer: Pubkey, staged_key: Pubkey, identity_hash: [u8; 32]) -> Instruction {
	let mut wire = [0u8; GrowStagedKeyIx::SIZE];
	GrowStagedKeyIx::initialize(&mut wire, |ix| {
		ix.identity_hash = identity_hash;
		Ok(())
	})
	.unwrap_or_else(|error| panic!("encode GrowStagedKeyIx: {error:?}"));

	Instruction::new_with_bytes(
		program_id(),
		&wire,
		vec![
			AccountMeta::new(payer, true),
			AccountMeta::new(staged_key, false),
			AccountMeta::new_readonly(SYSTEM_ID, false),
		],
	)
}

fn finalize_staged_key_ix(
	staged_key: Pubkey,
	identity_hash: [u8; 32],
	raw_public_key: &[u8],
) -> Instruction {
	let patch = FinalizeStagedKeyIxPatch::new()
		.identity_hash(identity_hash)
		.replace_raw_public_key(raw_public_key);
	let mut wire = [0u8; FinalizeStagedKeyIx::MAX_SIZE];
	let written = FinalizeStagedKeyIx::initialize(&mut wire, &patch)
		.unwrap_or_else(|error| panic!("encode FinalizeStagedKeyIx: {error:?}"));
	assert_eq!(
		written,
		FinalizeStagedKeyIx::HEADER_SIZE + raw_public_key.len()
	);

	Instruction::new_with_bytes(
		program_id(),
		&wire[..written],
		vec![AccountMeta::new(staged_key, false)],
	)
}

fn authorize_mldsa44_ix(
	vault: Pubkey,
	staged_key: Pubkey,
	action_tag: u64,
	signature: &[u8],
) -> Instruction {
	let patch = AuthorizeMlDsa44IxPatch::new()
		.action_tag(action_tag)
		.replace_signature(signature);
	let mut wire = [0u8; AuthorizeMlDsa44Ix::MAX_SIZE];
	let written = AuthorizeMlDsa44Ix::initialize(&mut wire, &patch)
		.unwrap_or_else(|error| panic!("encode AuthorizeMlDsa44Ix: {error:?}"));
	assert_eq!(written, AuthorizeMlDsa44Ix::HEADER_SIZE + signature.len());

	Instruction::new_with_bytes(
		program_id(),
		&wire[..written],
		vec![
			AccountMeta::new(vault, false),
			AccountMeta::new_readonly(staged_key, false),
		],
	)
}

fn close_vault_ix(authority: Pubkey, vault: Pubkey, recipient: Pubkey) -> Instruction {
	let mut wire = [0u8; CloseVaultIx::SIZE];
	CloseVaultIx::initialize(&mut wire, |_ix| Ok(()))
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
fn quantum_vault_verifies_winternitz_xmss_and_staged_mldsa44_on_v1() {
	pina_test::run(async {
		let pid = program_id();
		let high_cu_budget = default_budget().with_compute_unit_limit(HIGH_CU_LIMIT);
		let mut program = ProgramTest::start(pid)
			.await
			.unwrap_or_else(|error| panic!("start program test: {error:?}"))
			.with_transaction_format(TransactionFormat::V1(high_cu_budget));

		let authority = authority_keypair();
		let recipient = recipient_keypair();
		program
			.fund(&authority.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund authority: {error:?}"));
		program
			.fund(&recipient.pubkey(), FUND)
			.unwrap_or_else(|error| panic!("fund recipient: {error:?}"));

		// ------------------------------------------------------------------
		// 1. Winternitz one-time signature vault (849-byte compact signature)
		// ------------------------------------------------------------------
		let mut w_rng = 0x1111_2222_3333_4444u64;
		let mut w_fill = |buf: &mut [u8]| {
			for byte in buf.iter_mut() {
				w_rng = w_rng
					.wrapping_mul(6_364_136_223_846_793_005)
					.wrapping_add(1);
				*byte = (w_rng >> 56) as u8;
			}
			Ok(())
		};
		let w_sk = WinternitzSecretKey::generate(&mut w_fill)
			.unwrap_or_else(|error| panic!("generate Winternitz key: {error:?}"));
		let w_vk = w_sk.verifying_key();
		let w_pk_bytes: [u8; winternitz::PUBLIC_KEY_LEN] = w_vk
			.as_ref()
			.try_into()
			.unwrap_or_else(|error| panic!("Winternitz pk len: {error:?}"));
		let w_id_hash = hash_identity(SignatureScheme::Winternitz, &w_pk_bytes);
		let (w_vault, w_bump) = vault_pda(SignatureScheme::Winternitz, &w_id_hash);

		program
			.send_with_signers(
				initialize_vault_ix(
					authority.pubkey(),
					w_vault,
					w_bump,
					SignatureScheme::Winternitz,
					w_id_hash,
					authority.pubkey(),
					1,
				),
				&[&authority],
			)
			.unwrap_or_else(|error| panic!("initialize Winternitz vault: {error:?}"));

		let w_action_tag = 42u64;
		let w_digest = domain_digest(
			&program::ID,
			b"authorize-winternitz",
			&w_action_tag.to_le_bytes(),
		);
		let w_sig = w_sk
			.sign_at(0, &w_digest, &mut w_fill)
			.unwrap_or_else(|error| panic!("sign Winternitz: {error:?}"));

		program
			.send_with_signers(
				authorize_winternitz_ix(w_vault, w_action_tag, w_pk_bytes, w_sig.as_ref()),
				&[],
			)
			.unwrap_or_else(|error| panic!("authorize Winternitz: {error:?}"));

		let account = program
			.account(&w_vault)
			.unwrap_or_else(|error| panic!("fetch Winternitz vault: {error:?}"));
		let state = Vault::try_from_bytes(&account.data)
			.unwrap_or_else(|error| panic!("decode Winternitz vault: {error:?}"));
		assert_eq!(state.next_used_leaf.get(), 1);
		assert_eq!(state.action_count.get(), 1);
		assert_eq!(state.last_digest, w_digest);

		// Replaying the one-time Winternitz signature must fail.
		program
			.send_with_signers(
				authorize_winternitz_ix(w_vault, w_action_tag, w_pk_bytes, w_sig.as_ref()),
				&[],
			)
			.expect_err("replayed Winternitz OTS must be rejected");

		// Stateful Winternitz vaults must refuse closing so leaf 0 can never be reset.
		program
			.send_with_signers(
				close_vault_ix(authority.pubkey(), w_vault, recipient.pubkey()),
				&[&authority],
			)
			.expect_err("stateful Winternitz vault must not be closable");

		// Mutating only the stored bump on the Winternitz vault must fail with InvalidSeeds.
		{
			let mut bad_w_data = account.data.clone();
			let bad_w = Vault::try_from_bytes_mut(&mut bad_w_data)
				.unwrap_or_else(|error| panic!("decode mutable Winternitz vault: {error:?}"));
			bad_w.bump = bad_w.bump.wrapping_add(1);
			program
				.install_historical_account(&pina_test::HistoricalAccount::new(
					1,
					w_vault,
					program_id(),
					bad_w_data.clone(),
				))
				.unwrap_or_else(|error| panic!("install bad-bump Winternitz vault: {error:?}"));
			let err = program
				.send_with_signers(
					authorize_winternitz_ix(w_vault, w_action_tag, w_pk_bytes, w_sig.as_ref()),
					&[],
				)
				.expect_err("Winternitz vault with wrong stored bump must fail");
			assert_eq!(
				err.transaction_error(),
				Some(pina_test::TransactionError::InstructionError(
					0,
					pina_test::InstructionError::InvalidSeeds,
				))
			);
			let after = program.account(&w_vault).unwrap_or_else(|error| {
				panic!("fetch Winternitz vault after rejection: {error:?}")
			});
			assert_eq!(after.data, bad_w_data);
		}

		// ------------------------------------------------------------------
		// 2. Stateful 256-leaf XMSS vault (1,037-byte compact signature)
		// ------------------------------------------------------------------
		let mut x_rng = 0x5555_6666_7777_8888u64;
		let mut x_fill = |buf: &mut [u8]| {
			for byte in buf.iter_mut() {
				x_rng = x_rng
					.wrapping_mul(6_364_136_223_846_793_005)
					.wrapping_add(1_442_695_040_888_963_407);
				*byte = (x_rng >> 56) as u8;
			}
			Ok(())
		};
		let x_sk = XmssSecretKey::generate(&mut x_fill)
			.unwrap_or_else(|error| panic!("generate XMSS key: {error:?}"));
		let x_vk = x_sk.verifying_key();
		let x_pk_bytes: [u8; xmss::PUBLIC_KEY_LEN] = x_vk
			.as_ref()
			.try_into()
			.unwrap_or_else(|error| panic!("XMSS pk len: {error:?}"));
		let x_id_hash = hash_identity(SignatureScheme::Xmss, &x_pk_bytes);
		let (x_vault, x_bump) = vault_pda(SignatureScheme::Xmss, &x_id_hash);

		program
			.send_with_signers(
				initialize_vault_ix(
					authority.pubkey(),
					x_vault,
					x_bump,
					SignatureScheme::Xmss,
					x_id_hash,
					authority.pubkey(),
					xmss::LEAVES,
				),
				&[&authority],
			)
			.unwrap_or_else(|error| panic!("initialize XMSS vault: {error:?}"));

		let x_digest_0 = domain_digest(&program::ID, b"authorize-xmss", &1u64.to_le_bytes());
		let x_sig_0 = x_sk
			.sign_at(0, &x_digest_0, &mut x_fill)
			.unwrap_or_else(|error| panic!("sign XMSS leaf 0: {error:?}"));
		program
			.send_with_signers(
				authorize_xmss_ix(x_vault, 1, x_pk_bytes, x_sig_0.as_ref()),
				&[],
			)
			.unwrap_or_else(|error| panic!("authorize XMSS leaf 0: {error:?}"));

		// Monotonic forward jump (leaf 0 -> leaf 3) succeeds and advances next_used_leaf to 4.
		let x_digest_3 = domain_digest(&program::ID, b"authorize-xmss", &2u64.to_le_bytes());
		let x_sig_3 = x_sk
			.sign_at(3, &x_digest_3, &mut x_fill)
			.unwrap_or_else(|error| panic!("sign XMSS leaf 3: {error:?}"));
		program
			.send_with_signers(
				authorize_xmss_ix(x_vault, 2, x_pk_bytes, x_sig_3.as_ref()),
				&[],
			)
			.unwrap_or_else(|error| panic!("authorize XMSS leaf 3: {error:?}"));

		let account = program
			.account(&x_vault)
			.unwrap_or_else(|error| panic!("fetch XMSS vault: {error:?}"));
		let state = Vault::try_from_bytes(&account.data)
			.unwrap_or_else(|error| panic!("decode XMSS vault: {error:?}"));
		assert_eq!(state.next_used_leaf.get(), 4);
		assert_eq!(state.action_count.get(), 2);
		assert_eq!(state.last_digest, x_digest_3);

		// Backtracking to skipped leaf 2 must be rejected.
		let x_digest_2 = domain_digest(&program::ID, b"authorize-xmss", &3u64.to_le_bytes());
		let x_sig_2 = x_sk
			.sign_at(2, &x_digest_2, &mut x_fill)
			.unwrap_or_else(|error| panic!("sign XMSS leaf 2: {error:?}"));
		program
			.send_with_signers(
				authorize_xmss_ix(x_vault, 3, x_pk_bytes, x_sig_2.as_ref()),
				&[],
			)
			.expect_err("backtracking to skipped XMSS leaf 2 must fail");

		// Stateful XMSS vaults must refuse closing.
		program
			.send_with_signers(
				close_vault_ix(authority.pubkey(), x_vault, recipient.pubkey()),
				&[&authority],
			)
			.expect_err("stateful XMSS vault must not be closable");

		// Mutating only the stored bump on the XMSS vault must fail with InvalidSeeds.
		{
			let mut bad_x_data = account.data.clone();
			let bad_x = Vault::try_from_bytes_mut(&mut bad_x_data)
				.unwrap_or_else(|error| panic!("decode mutable XMSS vault: {error:?}"));
			bad_x.bump = bad_x.bump.wrapping_add(1);
			program
				.install_historical_account(&pina_test::HistoricalAccount::new(
					1,
					x_vault,
					program_id(),
					bad_x_data.clone(),
				))
				.unwrap_or_else(|error| panic!("install bad-bump XMSS vault: {error:?}"));
			let err = program
				.send_with_signers(
					authorize_xmss_ix(x_vault, 3, x_pk_bytes, x_sig_2.as_ref()),
					&[],
				)
				.expect_err("XMSS vault with wrong stored bump must fail");
			assert_eq!(
				err.transaction_error(),
				Some(pina_test::TransactionError::InstructionError(
					0,
					pina_test::InstructionError::InvalidSeeds,
				))
			);
			let after = program
				.account(&x_vault)
				.unwrap_or_else(|error| panic!("fetch XMSS vault after rejection: {error:?}"));
			assert_eq!(after.data, bad_x_data);
		}

		// ------------------------------------------------------------------
		// 3. Stateless ML-DSA-44 vault + staged >20 KiB PreparedVerifyingKey
		//    (each instruction sent individually via `send_with_signers` so
		//    every instruction's compute units are recorded automatically)
		// ------------------------------------------------------------------
		let m_id_hash = hash_identity(SignatureScheme::MlDsa44, MLDSA44_PK);
		let (m_vault, m_vault_bump) = vault_pda(SignatureScheme::MlDsa44, &m_id_hash);
		let (staged_key, staged_bump) = staged_key_pda(&m_id_hash);

		program
			.send_with_signers(
				initialize_vault_ix(
					authority.pubkey(),
					m_vault,
					m_vault_bump,
					SignatureScheme::MlDsa44,
					m_id_hash,
					authority.pubkey(),
					0,
				),
				&[&authority],
			)
			.unwrap_or_else(|error| panic!("initialize ML-DSA-44 vault: {error:?}"));

		// Step 1/3: allocate first 10 KiB and pre-fund rent for full 20,592 B.
		program
			.send_with_signers(
				init_staged_key_ix(authority.pubkey(), staged_key, staged_bump, m_id_hash),
				&[&authority],
			)
			.unwrap_or_else(|error| panic!("init staged ML-DSA-44 key: {error:?}"));

		// Step 2/3: grow 10,240 -> 20,480 B.
		program
			.send_with_signers(
				grow_staged_key_ix(authority.pubkey(), staged_key, m_id_hash),
				&[&authority],
			)
			.unwrap_or_else(|error| panic!("grow staged ML-DSA-44 key (step 2): {error:?}"));

		// Step 3/3: grow 20,480 -> 20,592 B.
		program
			.send_with_signers(
				grow_staged_key_ix(authority.pubkey(), staged_key, m_id_hash),
				&[&authority],
			)
			.unwrap_or_else(|error| panic!("grow staged ML-DSA-44 key (step 3): {error:?}"));

		let staged_acct = program
			.account(&staged_key)
			.unwrap_or_else(|error| panic!("fetch grown staged key: {error:?}"));
		assert_eq!(staged_acct.data.len(), STAGED_MLDSA44_ACCOUNT_SIZE);
		assert_eq!(staged_acct.data[0], STAGED_KEY_TAG);
		assert_eq!(staged_acct.data[1], StagedAccountStatus::Incomplete.as_u8());

		// Attempting to authorize before FinalizeStagedKey must fail.
		program
			.send_with_signers(
				authorize_mldsa44_ix(m_vault, staged_key, 1, MLDSA44_SIG_ACTION1),
				&[],
			)
			.expect_err("incomplete staged key must not verify signatures");

		// Mutating only the stored bump on the incomplete staged key must fail
		// both GrowStagedKey and FinalizeStagedKey with InvalidSeeds.
		{
			let mut bad_staged = staged_acct.data.clone();
			bad_staged[2] = bad_staged[2].wrapping_add(1);
			program
				.install_historical_account(&pina_test::HistoricalAccount::new(
					1,
					staged_key,
					program_id(),
					bad_staged.clone(),
				))
				.unwrap_or_else(|error| {
					panic!("install bad-bump incomplete staged key: {error:?}")
				});
			for (label, ix, signers) in [
				(
					"GrowStagedKey",
					grow_staged_key_ix(authority.pubkey(), staged_key, m_id_hash),
					vec![&authority as &dyn Signer],
				),
				(
					"FinalizeStagedKey",
					finalize_staged_key_ix(staged_key, m_id_hash, MLDSA44_PK),
					Vec::new(),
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
					))
				);
				let after = program.account(&staged_key).unwrap_or_else(|error| {
					panic!("fetch staged key after {label} rejection: {error:?}")
				});
				assert_eq!(after.data, bad_staged);
			}
			program
				.install_historical_account(&pina_test::HistoricalAccount::new(
					1,
					staged_key,
					program_id(),
					staged_acct.data.clone(),
				))
				.unwrap_or_else(|error| panic!("restore valid incomplete staged key: {error:?}"));
		}

		// Finalize: expand 1,312-byte raw public key into 4-byte-aligned 20,544-byte PreparedVerifyingKey in place.
		program
			.send_with_signers(
				finalize_staged_key_ix(staged_key, m_id_hash, MLDSA44_PK),
				&[],
			)
			.unwrap_or_else(|error| panic!("finalize staged ML-DSA-44 key: {error:?}"));

		let ready_acct = program
			.account(&staged_key)
			.unwrap_or_else(|error| panic!("fetch finalized staged key: {error:?}"));
		assert_eq!(ready_acct.data.len(), STAGED_MLDSA44_ACCOUNT_SIZE);
		assert_eq!(ready_acct.data[1], StagedAccountStatus::Ready.as_u8());
		assert_eq!(
			&ready_acct.data[8..40],
			&m_id_hash[..],
			"staged header preserves identity commitment"
		);
		assert!(ready_acct.data.len() > STAGED_KEY_HEADER_LEN);

		// Verify 2,420-byte ML-DSA-44 compact signature over Transaction v1!
		program
			.send_with_signers(
				authorize_mldsa44_ix(m_vault, staged_key, 1, MLDSA44_SIG_ACTION1),
				&[],
			)
			.unwrap_or_else(|error| panic!("authorize ML-DSA-44: {error:?}"));

		let m_account = program
			.account(&m_vault)
			.unwrap_or_else(|error| panic!("fetch ML-DSA-44 vault: {error:?}"));
		let m_state = Vault::try_from_bytes(&m_account.data)
			.unwrap_or_else(|error| panic!("decode ML-DSA-44 vault: {error:?}"));
		let expected_m_digest =
			domain_digest(&program::ID, b"authorize-mldsa44", &1u64.to_le_bytes());
		assert_eq!(m_state.action_count.get(), 1);
		assert_eq!(m_state.last_digest, expected_m_digest);

		// Tampered ML-DSA-44 signature must be rejected.
		let mut bad_sig = *MLDSA44_SIG_ACTION1;
		bad_sig[0] ^= 0xFF;
		program
			.send_with_signers(authorize_mldsa44_ix(m_vault, staged_key, 1, &bad_sig), &[])
			.expect_err("tampered ML-DSA-44 signature must fail");

		// Scheme mismatch (calling AuthorizeWinternitz on an ML-DSA-44 vault) fails with SchemeMismatch.
		let mismatch_err = program
			.send_with_signers(
				authorize_winternitz_ix(m_vault, w_action_tag, w_pk_bytes, w_sig.as_ref()),
				&[],
			)
			.expect_err("cross-scheme authorization must fail");
		assert_custom_error(&mismatch_err, QuantumVaultError::SchemeMismatch as u32);

		// Mutate only `m_vault` stored bump (valid staged key) and verify both
		// AuthorizeMlDsa44 and CloseVault fail with InvalidSeeds and leave state unchanged.
		{
			let mut bad_m_data = m_account.data.clone();
			let bad_m = Vault::try_from_bytes_mut(&mut bad_m_data)
				.unwrap_or_else(|error| panic!("decode mutable ML-DSA-44 vault: {error:?}"));
			bad_m.bump = bad_m.bump.wrapping_add(1);
			program
				.install_historical_account(&pina_test::HistoricalAccount::new(
					1,
					m_vault,
					program_id(),
					bad_m_data.clone(),
				))
				.unwrap_or_else(|error| panic!("install bad-bump ML-DSA-44 vault: {error:?}"));
			for (label, ix, signers) in [
				(
					"AuthorizeMlDsa44 (vault)",
					authorize_mldsa44_ix(m_vault, staged_key, 1, MLDSA44_SIG_ACTION1),
					Vec::new(),
				),
				(
					"CloseVault",
					close_vault_ix(authority.pubkey(), m_vault, recipient.pubkey()),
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
					))
				);
				let after = program.account(&m_vault).unwrap_or_else(|error| {
					panic!("fetch ML-DSA-44 vault after {label} rejection: {error:?}")
				});
				assert_eq!(after.data, bad_m_data);
			}
			program
				.install_historical_account(&pina_test::HistoricalAccount::new(
					1,
					m_vault,
					program_id(),
					m_account.data.clone(),
				))
				.unwrap_or_else(|error| panic!("restore valid ML-DSA-44 vault: {error:?}"));
		}

		// Mutate only `staged_key` stored bump (valid ML-DSA-44 vault) and verify
		// AuthorizeMlDsa44 fails with InvalidSeeds and leaves both accounts unchanged.
		{
			let mut bad_ready = ready_acct.data.clone();
			bad_ready[2] = bad_ready[2].wrapping_add(1);
			program
				.install_historical_account(&pina_test::HistoricalAccount::new(
					1,
					staged_key,
					program_id(),
					bad_ready.clone(),
				))
				.unwrap_or_else(|error| panic!("install bad-bump ready staged key: {error:?}"));
			let err = program
				.send_with_signers(
					authorize_mldsa44_ix(m_vault, staged_key, 1, MLDSA44_SIG_ACTION1),
					&[],
				)
				.expect_err("AuthorizeMlDsa44 must reject mismatched staged-key bump");
			assert_eq!(
				err.transaction_error(),
				Some(pina_test::TransactionError::InstructionError(
					0,
					pina_test::InstructionError::InvalidSeeds,
				))
			);
			let after_vault = program
				.account(&m_vault)
				.unwrap_or_else(|error| panic!("fetch ML-DSA-44 vault after rejection: {error:?}"));
			assert_eq!(after_vault.data, m_account.data);
			let after_staged = program
				.account(&staged_key)
				.unwrap_or_else(|error| panic!("fetch staged key after rejection: {error:?}"));
			assert_eq!(after_staged.data, bad_ready);
			program
				.install_historical_account(&pina_test::HistoricalAccount::new(
					1,
					staged_key,
					program_id(),
					ready_acct.data.clone(),
				))
				.unwrap_or_else(|error| panic!("restore valid ready staged key: {error:?}"));
		}

		// Stateless ML-DSA-44 vault closes cleanly and refunds rent to recipient.
		let recipient_before = program
			.balance(&recipient.pubkey())
			.unwrap_or_else(|error| panic!("fetch recipient balance before close: {error:?}"));
		program
			.send_with_signers(
				close_vault_ix(authority.pubkey(), m_vault, recipient.pubkey()),
				&[&authority],
			)
			.unwrap_or_else(|error| panic!("close stateless ML-DSA-44 vault: {error:?}"));
		let recipient_after = program
			.balance(&recipient.pubkey())
			.unwrap_or_else(|error| panic!("fetch recipient balance after close: {error:?}"));
		assert!(
			recipient_after > recipient_before,
			"closing stateless vault must refund rent to recipient"
		);

		// ------------------------------------------------------------------
		// 4. Batched single-Transaction-v1 staged key allocation (3 steps in 1 tx)
		// ------------------------------------------------------------------
		let batched_id_hash = [0x99u8; 32];
		let (batched_staged, batched_bump) = staged_key_pda(&batched_id_hash);
		program
			.send_instructions_v1(
				&[
					init_staged_key_ix(
						authority.pubkey(),
						batched_staged,
						batched_bump,
						batched_id_hash,
					),
					grow_staged_key_ix(authority.pubkey(), batched_staged, batched_id_hash),
					grow_staged_key_ix(authority.pubkey(), batched_staged, batched_id_hash),
				],
				&[&authority],
				high_cu_budget,
			)
			.unwrap_or_else(|error| panic!("batched v1 staged allocation: {error:?}"));
		let batched_acct = program
			.account(&batched_staged)
			.unwrap_or_else(|error| panic!("fetch batched staged key: {error:?}"));
		assert_eq!(batched_acct.data.len(), STAGED_MLDSA44_ACCOUNT_SIZE);

		program
			.stop()
			.unwrap_or_else(|error| panic!("stop program test: {error:?}"));
	});
}
