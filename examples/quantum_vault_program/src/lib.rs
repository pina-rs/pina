//! Post-quantum signature vault example showcasing Pina's opt-in `quantum`
//! module, compact instructions (`#[instruction(..., compact)]`), and staged
//! `> 10 KiB` account allocation over SIMD-0385 Transaction v1.
//!
//! Demonstrates three post-quantum signature families on-chain in `no_std`:
//!
//! - **Winternitz (DKKW25)** — one-time 849-byte compact signature verified
//!   against a 41-byte public key bound to `vault.identity_hash`. Stateful
//!   vaults enforce monotonic leaf advancement (`0 -> 1`) and refuse closure.
//! - **XMSS (256 leaves)** — stateful 1,037-byte compact signature carrying a
//!   leaf index with monotonic skipping and replay rejection; non-closable.
//! - **ML-DSA-44 (NIST FIPS 204)** — stateless 2,420-byte compact signature
//!   verified against a 20,544-byte `PreparedVerifyingKey` staged across three
//!   `<= 10 KiB` steps (`InitStagedKey` + 2x `GrowStagedKey`), initialized in
//!   place (`FinalizeStagedKey`) with 4-byte alignment, and closable with rent
//!   reclamation.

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

use pina::introspection::assert_top_level_instruction;
use pina::quantum::CreateStagedProgramAccount;
use pina::quantum::GrowStagedProgramAccount;
use pina::quantum::MlDsa44PreparedVerifier;
use pina::quantum::PqVerifier;
use pina::quantum::SignatureScheme;
use pina::quantum::StagedAccountStatus;
use pina::quantum::WinternitzVerifier;
use pina::quantum::XmssVerifier;
use pina::quantum::aligned_subslice;
use pina::quantum::aligned_subslice_mut;
use pina::quantum::assert_identity_commitment;
use pina::quantum::assert_monotonic_leaf;
use pina::quantum::assert_staged_ready;
use pina::quantum::assert_stateful_account_non_closable;
use pina::quantum::domain_digest;
use pina::quantum::ml_dsa;
use pina::quantum::xmss;
use pina::*;

declare_id!("3K2o269QaN1NVe9LKqr7HLqspB9AWwzhi9F5HEFzJSva");

/// PDA seed prefix for post-quantum vault accounts.
pub const SEED_VAULT: &[u8] = b"pq-vault";
/// PDA seed prefix for staged ML-DSA-44 prepared-key accounts.
pub const SEED_STAGED_KEY: &[u8] = b"staged-key";

/// Byte length of the 8-byte-aligned header preceding a staged ML-DSA-44
/// `PreparedVerifyingKey` payload.
///
/// Layout:
/// - `[0]`: account tag (`STAGED_KEY_TAG`)
/// - `[1]`: lifecycle status (`StagedAccountStatus`)
/// - `[2]`: canonical PDA bump
/// - `[3..8]`: reserved zero padding
/// - `[8..40]`: 32-byte `identity_hash`
/// - `[40..48]`: target payload length (`u64` LE)
pub const STAGED_KEY_HEADER_LEN: usize = 48;

/// Discriminator tag stored at byte `0` of staged ML-DSA-44 key accounts.
pub const STAGED_KEY_TAG: u8 = 0x51;

/// Exact byte length of an ML-DSA-44 `PreparedVerifyingKey`.
pub const PREPARED_MLDSA44_LEN: usize = ml_dsa::ml_dsa_44::PreparedVerifyingKey::<false>::BYTE_LEN;

/// Total byte size of a finalized staged ML-DSA-44 prepared-key account
/// (`48 + PREPARED_MLDSA44_LEN`, requiring 3 staged `<= 10 KiB` growth steps).
pub const STAGED_MLDSA44_ACCOUNT_SIZE: usize = STAGED_KEY_HEADER_LEN + PREPARED_MLDSA44_LEN;

#[error]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuantumVaultError {
	/// Provided signature scheme is unknown or not post-quantum.
	InvalidScheme = 7200,
	/// Provided vault account does not match the instruction's scheme.
	SchemeMismatch = 7201,
	/// Provided `max_leaves` is out of bounds for the selected scheme.
	InvalidLeafBound = 7202,
	/// Staged prepared-key account header or identity commitment is invalid.
	InvalidStagedKey = 7203,
}

#[discriminator(entrypoint)]
pub enum QuantumVaultInstruction {
	InitializeVault = 0,
	AuthorizeWinternitz = 1,
	AuthorizeXmss = 2,
	InitStagedKey = 3,
	GrowStagedKey = 4,
	FinalizeStagedKey = 5,
	AuthorizeMlDsa44 = 6,
	CloseVault = 7,
}

#[discriminator]
pub enum QuantumVaultAccount {
	Vault = 1,
}

/// On-chain post-quantum vault state bound to a domain-separated identity hash.
#[account(discriminator = QuantumVaultAccount)]
#[pda(seeds = [SEED_VAULT, identity_hash: Address], bump = bump)]
pub struct Vault {
	/// Canonical PDA bump.
	pub bump: u8,
	/// Active [`SignatureScheme`] wire tag.
	pub scheme: u8,
	/// 32-byte `hash_identity(scheme, public_key)` commitment.
	pub identity_hash: [u8; 32],
	/// Authority permitted to close stateless vaults (blocked for stateful OTS/XMSS).
	pub close_authority: Address,
	/// Monotonic leaf index for stateful schemes (next unused leaf).
	pub next_used_leaf: u32,
	/// Upper bound on valid leaf indices (`1` for Winternitz, `<= 256` for XMSS, `0` for stateless).
	pub max_leaves: u32,
	/// Total verified post-quantum authorizations executed by this vault.
	pub action_count: u64,
	/// Most recently authorized domain-separated 32-byte message digest.
	pub last_digest: [u8; 32],
}

/// Typed PDA schema for staged >20 KiB ML-DSA-44 prepared verifying key accounts.
#[pda(seeds = [SEED_STAGED_KEY, identity_hash: Address])]
pub struct StagedKey {}

/// Initialize a post-quantum vault PDA bound to `(scheme, identity_hash)`.
#[instruction(discriminator = QuantumVaultInstruction::InitializeVault)]
pub struct InitializeVaultIx {
	/// Canonical PDA bump for `[b"pq-vault", &identity_hash]`.
	pub bump: u8,
	/// Post-quantum signature scheme tag (`SignatureScheme::as_u8()`).
	pub scheme: u8,
	/// 32-byte `hash_identity(scheme, public_key)` commitment.
	pub identity_hash: [u8; 32],
	/// Authority permitted to close stateless vaults.
	pub close_authority: Address,
	/// Leaf upper bound (`1` for Winternitz, `1..=256` for XMSS, `0` for ML-DSA-44).
	pub max_leaves: u32,
}

/// Authorize a vault action using a one-time 849-byte Winternitz signature.
#[instruction(discriminator = QuantumVaultInstruction::AuthorizeWinternitz, compact)]
pub struct AuthorizeWinternitzIx {
	/// Application-level action identifier bound into the signed digest.
	pub action_tag: u64,
	/// Raw 41-byte Winternitz verifying key whose hash matches `vault.identity_hash`.
	pub public_key: [u8; 41],
	/// Compact 849-byte DKKW25 target-sum Winternitz signature.
	pub signature: Vec<u8, 849>,
}

/// Authorize a vault action using a 1,037-byte stateful 256-leaf XMSS signature.
#[instruction(discriminator = QuantumVaultInstruction::AuthorizeXmss, compact)]
pub struct AuthorizeXmssIx {
	/// Application-level action identifier bound into the signed digest.
	pub action_tag: u64,
	/// Raw 41-byte XMSS root verifying key whose hash matches `vault.identity_hash`.
	pub public_key: [u8; 41],
	/// Compact 1,037-byte XMSS signature (carries its big-endian leaf index).
	pub signature: Vec<u8, 1037>,
}

/// Allocate the first `<= 10 KiB` chunk of a staged ML-DSA-44 prepared-key PDA
/// and pre-fund rent for the full `>20 KiB` target size.
#[instruction(discriminator = QuantumVaultInstruction::InitStagedKey)]
pub struct InitStagedKeyIx {
	/// Canonical PDA bump for `[b"staged-key", &identity_hash]`.
	pub bump: u8,
	/// 32-byte `hash_identity(MlDsa44, raw_public_key)` commitment.
	pub identity_hash: [u8; 32],
}

/// Grow a staged ML-DSA-44 prepared-key PDA by one `<= 10 KiB` step toward
/// `STAGED_MLDSA44_ACCOUNT_SIZE`.
#[instruction(discriminator = QuantumVaultInstruction::GrowStagedKey)]
pub struct GrowStagedKeyIx {
	/// 32-byte `hash_identity(MlDsa44, raw_public_key)` commitment.
	pub identity_hash: [u8; 32],
}

/// Prepare a 1,312-byte ML-DSA-44 public key in place into the 4-byte-aligned
/// staged account buffer and flip its lifecycle status to `Ready`.
#[instruction(discriminator = QuantumVaultInstruction::FinalizeStagedKey, compact)]
pub struct FinalizeStagedKeyIx {
	/// 32-byte `hash_identity(MlDsa44, raw_public_key)` commitment.
	pub identity_hash: [u8; 32],
	/// Raw 1,312-byte NIST FIPS 204 ML-DSA-44 public key.
	pub raw_public_key: Vec<u8, 1312>,
}

/// Authorize a vault action using a 2,420-byte FIPS 204 ML-DSA-44 signature
/// verified against a finalized 4-byte-aligned staged prepared-key account.
#[instruction(discriminator = QuantumVaultInstruction::AuthorizeMlDsa44, compact)]
pub struct AuthorizeMlDsa44Ix {
	/// Application-level action identifier bound into the signed digest.
	pub action_tag: u64,
	/// Compact 2,420-byte ML-DSA-44 signature.
	pub signature: Vec<u8, 2420>,
}

/// Close a stateless post-quantum vault and reclaim its rent.
///
/// Stateful vaults (`Winternitz`, `Xmss`) are unconditionally refused via
/// `assert_stateful_account_non_closable` so leaf counters cannot be reset.
#[instruction(discriminator = QuantumVaultInstruction::CloseVault)]
pub struct CloseVaultIx {}

#[derive(Accounts, Debug)]
pub struct InitializeVaultAccounts<'a> {
	pub payer: &'a mut AccountView,
	pub vault: &'a mut AccountView,
	pub system_program: &'a AccountView,
}

#[derive(Accounts, Debug)]
pub struct AuthorizeWinternitzAccounts<'a> {
	pub vault: &'a mut AccountView,
}

#[derive(Accounts, Debug)]
pub struct AuthorizeXmssAccounts<'a> {
	pub vault: &'a mut AccountView,
}

#[derive(Accounts, Debug)]
pub struct InitStagedKeyAccounts<'a> {
	pub payer: &'a mut AccountView,
	pub staged_key: &'a mut AccountView,
	pub system_program: &'a AccountView,
}

#[derive(Accounts, Debug)]
pub struct GrowStagedKeyAccounts<'a> {
	pub payer: &'a mut AccountView,
	pub staged_key: &'a mut AccountView,
	pub system_program: &'a AccountView,
}

#[derive(Accounts, Debug)]
pub struct FinalizeStagedKeyAccounts<'a> {
	pub staged_key: &'a mut AccountView,
}

#[derive(Accounts, Debug)]
pub struct AuthorizeMlDsa44Accounts<'a> {
	pub vault: &'a mut AccountView,
	pub staged_key: &'a AccountView,
}

#[derive(Accounts, Debug)]
pub struct CloseVaultAccounts<'a> {
	pub authority: &'a AccountView,
	pub vault: &'a mut AccountView,
	pub recipient: &'a mut AccountView,
}

impl<'a> ProcessAccountInfos<'a> for InitializeVaultAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = InitializeVaultIx::try_from_bytes(data)?;
		self.payer.assert_signer()?.assert_writable()?;
		self.system_program.assert_address(&system::ID)?;
		self.vault.assert_empty()?.assert_writable()?;

		let scheme = SignatureScheme::from_u8(args.scheme)
			.filter(|scheme| scheme.is_post_quantum())
			.ok_or(QuantumVaultError::InvalidScheme)?;
		let max_leaves = args.max_leaves.get();
		match scheme {
			SignatureScheme::Winternitz => {
				if max_leaves != 1 {
					return Err(QuantumVaultError::InvalidLeafBound.into());
				}
			}
			SignatureScheme::Xmss => {
				if max_leaves == 0 || max_leaves > xmss::LEAVES {
					return Err(QuantumVaultError::InvalidLeafBound.into());
				}
			}
			SignatureScheme::MlDsa44 => {
				if max_leaves != 0 {
					return Err(QuantumVaultError::InvalidLeafBound.into());
				}
			}
			SignatureScheme::Ed25519
			| SignatureScheme::Falcon512
			| SignatureScheme::SlhDsaSha2_128s => {
				return Err(QuantumVaultError::InvalidScheme.into());
			}
		}

		let id_addr = Address::new_from_array(args.identity_hash);
		let seeds = Vault::seeds(&id_addr);
		CreateProgramAccountWithBump {
			account: self.vault,
			payer: self.payer,
			owner: &ID,
			seeds: &seeds.as_slices(),
			bump: args.bump,
		}
		.invoke_with::<Vault>(|vault| {
			vault.bump = args.bump;
			vault.scheme = args.scheme;
			vault.identity_hash = args.identity_hash;
			vault.close_authority = args.close_authority;
			vault.next_used_leaf.set(0);
			vault.max_leaves.set(max_leaves);
			vault.action_count.set(0);
			vault.last_digest = [0u8; 32];
			Ok(())
		})?;

		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for AuthorizeWinternitzAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		assert_top_level_instruction()?;
		let args = AuthorizeWinternitzIx::try_from_bytes(data)?;
		self.vault.assert_writable()?;

		let vault_address = *self.vault.address();
		let mut vault = self.vault.as_account_mut::<Vault>(&ID)?;
		if vault.scheme != SignatureScheme::Winternitz.as_u8() {
			return Err(QuantumVaultError::SchemeMismatch.into());
		}
		if !is_derived_address(
			&vault_address,
			&[SEED_VAULT, &vault.identity_hash],
			vault.bump,
			&ID,
		) {
			return Err(ProgramError::InvalidSeeds);
		}

		assert_identity_commitment(
			SignatureScheme::Winternitz,
			&args.public_key,
			&vault.identity_hash,
		)?;

		let next_leaf =
			assert_monotonic_leaf(vault.next_used_leaf.get(), 0, vault.max_leaves.get())?;
		let action_tag_bytes = args.action_tag.get().to_le_bytes();
		let digest = domain_digest(&ID, b"authorize-winternitz", &action_tag_bytes);
		WinternitzVerifier::verify(&args.public_key, &digest, args.signature())?;

		vault.next_used_leaf.set(next_leaf);
		let next_count = vault
			.action_count
			.get()
			.checked_add(1)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		vault.action_count.set(next_count);
		vault.last_digest = digest;

		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for AuthorizeXmssAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		assert_top_level_instruction()?;
		let args = AuthorizeXmssIx::try_from_bytes(data)?;
		self.vault.assert_writable()?;

		let vault_address = *self.vault.address();
		let mut vault = self.vault.as_account_mut::<Vault>(&ID)?;
		if vault.scheme != SignatureScheme::Xmss.as_u8() {
			return Err(QuantumVaultError::SchemeMismatch.into());
		}
		if !is_derived_address(
			&vault_address,
			&[SEED_VAULT, &vault.identity_hash],
			vault.bump,
			&ID,
		) {
			return Err(ProgramError::InvalidSeeds);
		}

		assert_identity_commitment(
			SignatureScheme::Xmss,
			&args.public_key,
			&vault.identity_hash,
		)?;

		let sig_bytes = args.signature();
		let leaf = XmssVerifier::extract_leaf(sig_bytes)?;
		let next_leaf =
			assert_monotonic_leaf(vault.next_used_leaf.get(), leaf, vault.max_leaves.get())?;
		let action_tag_bytes = args.action_tag.get().to_le_bytes();
		let digest = domain_digest(&ID, b"authorize-xmss", &action_tag_bytes);
		XmssVerifier::verify(&args.public_key, &digest, sig_bytes)?;

		vault.next_used_leaf.set(next_leaf);
		let next_count = vault
			.action_count
			.get()
			.checked_add(1)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		vault.action_count.set(next_count);
		vault.last_digest = digest;

		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for InitStagedKeyAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = InitStagedKeyIx::try_from_bytes(data)?;
		self.payer.assert_signer()?.assert_writable()?;
		self.system_program.assert_address(&system::ID)?;
		self.staged_key.assert_empty()?.assert_writable()?;

		let id_addr = Address::new_from_array(args.identity_hash);
		let seeds = StagedKey::seeds(&id_addr);
		CreateStagedProgramAccount {
			account: self.staged_key,
			payer: self.payer,
			owner: &ID,
			seeds: &seeds.as_slices(),
			bump: args.bump,
			target_space: STAGED_MLDSA44_ACCOUNT_SIZE,
			fund_full_rent: true,
		}
		.invoke()?;

		let mut bytes = self.staged_key.try_borrow_mut()?;
		let header = bytes
			.get_mut(..STAGED_KEY_HEADER_LEN)
			.ok_or(ProgramError::AccountDataTooSmall)?;
		header[0] = STAGED_KEY_TAG;
		header[1] = StagedAccountStatus::Incomplete.as_u8();
		header[2] = args.bump;
		header[8..40].copy_from_slice(&args.identity_hash);
		header[40..48].copy_from_slice(&(PREPARED_MLDSA44_LEN as u64).to_le_bytes());

		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for GrowStagedKeyAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = GrowStagedKeyIx::try_from_bytes(data)?;
		self.payer.assert_signer()?.assert_writable()?;
		self.system_program.assert_address(&system::ID)?;
		self.staged_key.assert_owner(&ID)?.assert_writable()?;

		let staged_bump = {
			let bytes = self.staged_key.try_borrow()?;
			let header = bytes
				.get(..STAGED_KEY_HEADER_LEN)
				.ok_or(ProgramError::AccountDataTooSmall)?;
			if header[0] != STAGED_KEY_TAG
				|| header[1] != StagedAccountStatus::Incomplete.as_u8()
				|| header[8..40] != args.identity_hash
			{
				return Err(QuantumVaultError::InvalidStagedKey.into());
			}
			header[2]
		};
		if !is_derived_address(
			self.staged_key.address(),
			&[SEED_STAGED_KEY, &args.identity_hash],
			staged_bump,
			&ID,
		) {
			return Err(ProgramError::InvalidSeeds);
		}

		GrowStagedProgramAccount {
			account: self.staged_key,
			payer: self.payer,
			owner: &ID,
			target_space: STAGED_MLDSA44_ACCOUNT_SIZE,
		}
		.invoke()?;

		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for FinalizeStagedKeyAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = FinalizeStagedKeyIx::try_from_bytes(data)?;
		self.staged_key.assert_owner(&ID)?.assert_writable()?;

		let raw_pk = args.raw_public_key();
		assert_identity_commitment(SignatureScheme::MlDsa44, raw_pk, &args.identity_hash)?;

		let vk = ml_dsa::ml_dsa_44::VerifyingKey::<false>::ref_from_bytes(raw_pk)
			.map_err(|_| ProgramError::InvalidInstructionData)?;

		let staged_address = *self.staged_key.address();
		let mut bytes = self.staged_key.try_borrow_mut()?;
		if bytes.len() != STAGED_MLDSA44_ACCOUNT_SIZE {
			return Err(ProgramError::AccountDataTooSmall);
		}
		let staged_bump = {
			let header = bytes
				.get(..STAGED_KEY_HEADER_LEN)
				.ok_or(ProgramError::AccountDataTooSmall)?;
			if header[0] != STAGED_KEY_TAG
				|| header[1] != StagedAccountStatus::Incomplete.as_u8()
				|| header[8..40] != args.identity_hash
			{
				return Err(QuantumVaultError::InvalidStagedKey.into());
			}
			header[2]
		};
		if !is_derived_address(
			&staged_address,
			&[SEED_STAGED_KEY, &args.identity_hash],
			staged_bump,
			&ID,
		) {
			return Err(ProgramError::InvalidSeeds);
		}

		let payload =
			aligned_subslice_mut(&mut bytes, STAGED_KEY_HEADER_LEN, PREPARED_MLDSA44_LEN, 4)?;
		let pvk_mut = ml_dsa::ml_dsa_44::PreparedVerifyingKey::<false>::mut_from_bytes(payload)
			.map_err(|_| ProgramError::InvalidAccountData)?;
		vk.prepare_into(pvk_mut);
		bytes[1] = StagedAccountStatus::Ready.as_u8();

		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for AuthorizeMlDsa44Accounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		assert_top_level_instruction()?;
		let args = AuthorizeMlDsa44Ix::try_from_bytes(data)?;
		self.vault.assert_writable()?;
		self.staged_key.assert_owner(&ID)?;

		let vault_address = *self.vault.address();
		let mut vault = self.vault.as_account_mut::<Vault>(&ID)?;
		if vault.scheme != SignatureScheme::MlDsa44.as_u8() {
			return Err(QuantumVaultError::SchemeMismatch.into());
		}
		let identity_hash = vault.identity_hash;
		if !is_derived_address(
			&vault_address,
			&[SEED_VAULT, &identity_hash],
			vault.bump,
			&ID,
		) {
			return Err(ProgramError::InvalidSeeds);
		}

		let staged_bytes = self.staged_key.try_borrow()?;
		let header = staged_bytes
			.get(..STAGED_KEY_HEADER_LEN)
			.ok_or(ProgramError::AccountDataTooSmall)?;
		if header[0] != STAGED_KEY_TAG || header[8..40] != identity_hash {
			return Err(QuantumVaultError::InvalidStagedKey.into());
		}
		assert_staged_ready(header[1], staged_bytes.len(), STAGED_MLDSA44_ACCOUNT_SIZE)?;

		if !is_derived_address(
			self.staged_key.address(),
			&[SEED_STAGED_KEY, &identity_hash],
			header[2],
			&ID,
		) {
			return Err(ProgramError::InvalidSeeds);
		}

		let prepared_key = aligned_subslice(
			&staged_bytes,
			STAGED_KEY_HEADER_LEN,
			PREPARED_MLDSA44_LEN,
			4,
		)?;
		let action_tag_bytes = args.action_tag.get().to_le_bytes();
		let digest = domain_digest(&ID, b"authorize-mldsa44", &action_tag_bytes);
		MlDsa44PreparedVerifier::verify(prepared_key, &digest, args.signature())?;

		let next_count = vault
			.action_count
			.get()
			.checked_add(1)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		vault.action_count.set(next_count);
		vault.last_digest = digest;

		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for CloseVaultAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = CloseVaultIx::try_from_bytes(data)?;
		self.authority.assert_signer()?;
		self.vault.assert_writable()?;
		self.recipient.assert_writable()?;

		let (scheme_byte, identity_hash, bump, close_authority) = {
			let vault = self.vault.as_account::<Vault>(&ID)?;
			(
				vault.scheme,
				vault.identity_hash,
				vault.bump,
				vault.close_authority,
			)
		};
		if !is_derived_address(
			self.vault.address(),
			&[SEED_VAULT, &identity_hash],
			bump,
			&ID,
		) {
			return Err(ProgramError::InvalidSeeds);
		}
		self.authority.assert_address(&close_authority)?;
		let scheme =
			SignatureScheme::from_u8(scheme_byte).ok_or(QuantumVaultError::InvalidScheme)?;
		assert_stateful_account_non_closable(scheme.is_stateful())?;

		self.vault.close_account_zeroed(&ID, self.recipient)
	}
}

#[cfg(feature = "bpf-entrypoint")]
pub mod entrypoint {
	use super::*;

	dispatch_entrypoint!(QuantumVaultInstruction);
}
