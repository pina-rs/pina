//! Post-quantum Falcon-512 (FN-DSA) prepared-key vault and proof-scheme agility
//! showcase built on Pina's opt-in `quantum-falcon`, `compact`, and
//! `introspection` modules over SIMD-0385 Transaction v1.
//!
//! Demonstrates:
//!
//! - **Single-allocation Falcon-512 prepared key** — prepares an 897-byte wire
//!   public key into a 1,024-byte NTT [`falcon512::Falcon512PreparedPubkey`]
//!   stored at an 8-byte-aligned offset directly inside the 1,136-byte [`Vault`]
//!   PDA (`<= 10 KiB`, no staged growth required) and borrows it zero-copy via
//!   [`Falcon512PreparedVerifier`].
//! - **Compact byte-buffer instructions** — transmits 897-byte public keys and
//!   666-byte Falcon-512 signatures via `#[instruction(..., compact)]` with zero
//!   trailing padding (`Vec<u8, N>` lowered to `Uint8Array` / `Uint8List` /
//!   `Vec<u8>`).
//! - **Instructions-sysvar SHA-256 exclusion hashing** — `AuthorizeIntrospected`
//!   enforces [`assert_top_level_instruction`] and hashes the entire
//!   Instructions sysvar in one `sol_sha256` syscall via
//!   [`hash_instructions_sysvar_excluding_current_ix_data`], excluding the
//!   compact signature bytes.
//! - **Proof-scheme agility** — `RotateProofScheme` rotates the vault's
//!   zero-knowledge proof scheme tag (`Groth16Bn254` -> `HashStark` ->
//!   `LatticeZk`) under an EOA or off-curve PDA authority without migrating PDA
//!   identities.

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

use pina::introspection::INSTRUCTIONS_ID;
use pina::introspection::assert_top_level_instruction;
use pina::introspection::hash_instructions_sysvar_excluding_current_ix_data;
use pina::quantum::Falcon512PreparedVerifier;
use pina::quantum::PqVerifier;
use pina::quantum::SignatureScheme;
use pina::quantum::assert_stateful_account_non_closable;
use pina::quantum::domain_digest;
use pina::quantum::falcon512;
use pina::quantum::hash_identity;
use pina::*;

declare_id!("51T5ZJJd816Xi3M3yf81j9AAXsRWJBNTmKystogP5jw9");

/// PDA seed prefix for Falcon-512 prepared-key vaults.
pub const SEED_VAULT: &[u8] = b"falcon-vault";

/// Classical BN254 Groth16 proof scheme (legacy baseline).
pub const PROOF_SCHEME_GROTH16_BN254: u8 = 0;
/// Hash-based STARK proof scheme (quantum-safe target).
pub const PROOF_SCHEME_HASH_STARK: u8 = 1;
/// Lattice-based zero-knowledge proof scheme (quantum-safe target).
pub const PROOF_SCHEME_LATTICE_ZK: u8 = 2;

#[error]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FalconVaultError {
	/// Provided proof scheme tag is unknown.
	InvalidProofScheme = 7300,
	/// Provided Falcon-512 public key failed wire decoding or NTT preparation.
	InvalidPublicKey = 7301,
	/// Signer does not match `vault.close_authority`.
	Unauthorized = 7302,
}

#[discriminator(entrypoint)]
pub enum FalconVaultInstruction {
	InitializeVault = 0,
	AuthorizeDomain = 1,
	AuthorizeIntrospected = 2,
	RotateProofScheme = 3,
	CloseVault = 4,
}

#[discriminator]
pub enum FalconVaultAccount {
	Vault = 1,
}

/// On-chain Falcon-512 vault storing an 8-byte-aligned 1,024-byte NTT-prepared
/// verifying key alongside its crypto-agile `scheme` and `proof_scheme` tags.
#[account(discriminator = FalconVaultAccount)]
#[pda(seeds = [SEED_VAULT, identity_hash: Address], bump = bump)]
pub struct Vault {
	/// Canonical PDA bump.
	pub bump: u8,
	/// Active [`SignatureScheme`] wire tag (`SignatureScheme::Falcon512`).
	pub scheme: u8,
	/// Active zero-knowledge proof scheme tag (`0 = Groth16Bn254`,
	/// `1 = HashStark`, `2 = LatticeZk`).
	pub proof_scheme: u8,
	/// Zero padding aligning `identity_hash` and `prepared_key` on an 8-byte
	/// boundary (after 1-byte discriminator + 1-byte migration version).
	pub reserved: [u8; 3],
	/// 32-byte `hash_identity(SignatureScheme::Falcon512, raw_public_key)` commitment.
	pub identity_hash: [u8; 32],
	/// Authority permitted to rotate `proof_scheme` or close the stateless vault
	/// (EOA or off-curve PDA).
	pub close_authority: Address,
	/// Total verified Falcon-512 authorizations executed by this vault.
	pub action_count: u64,
	/// Most recently authorized 32-byte message or transaction digest.
	pub last_digest: [u8; 32],
	/// 1,024-byte NTT-prepared Falcon-512 public key borrowed zero-copy in place.
	pub prepared_key: [u8; 1024],
}

const _: () = assert!(core::mem::offset_of!(VaultZc, prepared_key).is_multiple_of(8));
const _: () = assert!(falcon512::FALCON_512_PREPARED_PUBKEY_LEN == 1024);

/// Initialize a Falcon-512 vault PDA and prepare its 897-byte public key into
/// the 8-byte-aligned 1,024-byte NTT buffer in a single transaction.
#[instruction(discriminator = FalconVaultInstruction::InitializeVault, compact)]
pub struct InitializeVaultIx {
	/// Canonical PDA bump for `[b"falcon-vault", &identity_hash]`.
	pub bump: u8,
	/// Initial proof-scheme agility tag (`0..=2`).
	pub proof_scheme: u8,
	/// Authority permitted to rotate `proof_scheme` and close the vault.
	pub close_authority: Address,
	/// Raw 897-byte Falcon-512 wire public key.
	pub raw_public_key: Vec<u8, 897>,
}

/// Authorize a vault action using a 666-byte Falcon-512 signature over a
/// domain-separated action digest.
#[instruction(discriminator = FalconVaultInstruction::AuthorizeDomain, compact)]
pub struct AuthorizeDomainIx {
	/// Application-level action identifier bound into the signed digest.
	pub action_tag: u64,
	/// Compact 666-byte compressed Falcon-512 signature (`0x39` header).
	pub signature: Vec<u8, 666>,
}

/// Authorize a vault action by verifying a 666-byte Falcon-512 signature over
/// the single-syscall SHA-256 exclusion digest of the Instructions sysvar.
#[instruction(discriminator = FalconVaultInstruction::AuthorizeIntrospected, compact)]
pub struct AuthorizeIntrospectedIx {
	/// Application-level action identifier included inside the hashed sysvar.
	pub action_tag: u64,
	/// Compact 666-byte compressed Falcon-512 signature excluded from the digest.
	pub signature: Vec<u8, 666>,
}

/// Rotate the vault's zero-knowledge proof-scheme tag without migrating its
/// PDA identity or post-quantum verifying key.
#[instruction(discriminator = FalconVaultInstruction::RotateProofScheme)]
pub struct RotateProofSchemeIx {
	/// Next proof-scheme tag (`0 = Groth16Bn254`, `1 = HashStark`, `2 = LatticeZk`).
	pub proof_scheme: u8,
}

/// Close a stateless Falcon-512 vault and reclaim its rent.
#[instruction(discriminator = FalconVaultInstruction::CloseVault)]
pub struct CloseVaultIx {}

#[derive(Accounts, Debug)]
pub struct InitializeVaultAccounts<'a> {
	pub payer: &'a mut AccountView,
	pub vault: &'a mut AccountView,
	pub system_program: &'a AccountView,
}

#[derive(Accounts, Debug)]
pub struct AuthorizeDomainAccounts<'a> {
	pub vault: &'a mut AccountView,
}

#[derive(Accounts, Debug)]
pub struct AuthorizeIntrospectedAccounts<'a> {
	pub vault: &'a mut AccountView,
	pub instructions_sysvar: &'a AccountView,
}

#[derive(Accounts, Debug)]
pub struct RotateProofSchemeAccounts<'a> {
	pub authority: &'a AccountView,
	pub vault: &'a mut AccountView,
}

#[derive(Accounts, Debug)]
pub struct CloseVaultAccounts<'a> {
	pub authority: &'a AccountView,
	pub vault: &'a mut AccountView,
	pub recipient: &'a mut AccountView,
}

fn validate_proof_scheme(tag: u8) -> ProgramResult {
	if tag > PROOF_SCHEME_LATTICE_ZK {
		return Err(FalconVaultError::InvalidProofScheme.into());
	}
	Ok(())
}

impl<'a> ProcessAccountInfos<'a> for InitializeVaultAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = InitializeVaultIx::try_from_bytes(data)?;
		validate_proof_scheme(args.proof_scheme)?;

		let raw_pk = args.raw_public_key();
		let prepared = falcon512::Falcon512Pubkey::<false>::try_from_slice(raw_pk)
			.map_err(|_| ProgramError::from(FalconVaultError::InvalidPublicKey))?
			.try_prepare_pubkey()
			.map_err(|_| ProgramError::from(FalconVaultError::InvalidPublicKey))?;

		let identity_hash = hash_identity(SignatureScheme::Falcon512, raw_pk);
		let identity_address = Address::new_from_array(identity_hash);
		let close_authority = args.close_authority;
		let bump = args.bump;
		let proof_scheme = args.proof_scheme;

		self.payer.assert_signer()?.assert_writable()?;
		self.vault.assert_empty()?.assert_writable()?;
		self.system_program.assert_address(&system::ID)?;

		let seeds = Vault::seeds(&identity_address);
		CreateProgramAccountWithBump {
			account: self.vault,
			payer: self.payer,
			owner: &ID,
			seeds: &seeds.as_slices(),
			bump,
		}
		.invoke_with::<Vault>(|vault| {
			vault.bump = bump;
			vault.scheme = SignatureScheme::Falcon512.as_u8();
			vault.proof_scheme = proof_scheme;
			vault.reserved = [0u8; 3];
			vault.identity_hash = identity_hash;
			vault.close_authority = close_authority;
			vault.action_count.set(0);
			vault.last_digest = [0u8; 32];
			vault.prepared_key.copy_from_slice(prepared.as_bytes());
			Ok(())
		})?;

		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for AuthorizeDomainAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		assert_top_level_instruction()?;
		let args = AuthorizeDomainIx::try_from_bytes(data)?;
		self.vault.assert_writable()?;

		let vault_address = *self.vault.address();
		let mut vault = self.vault.as_account_mut::<Vault>(&ID)?;
		if !is_derived_address(
			&vault_address,
			&[SEED_VAULT, &vault.identity_hash],
			vault.bump,
			&ID,
		) {
			return Err(ProgramError::InvalidSeeds);
		}
		let digest = domain_digest(
			&ID,
			b"authorize-falcon",
			&args.action_tag.get().to_le_bytes(),
		);
		Falcon512PreparedVerifier::verify(&vault.prepared_key, &digest, args.signature())?;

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

impl<'a> ProcessAccountInfos<'a> for AuthorizeIntrospectedAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		assert_top_level_instruction()?;
		let args = AuthorizeIntrospectedIx::try_from_bytes(data)?;
		self.vault.assert_writable()?;
		self.instructions_sysvar.assert_sysvar(&INSTRUCTIONS_ID)?;

		let vault_address = *self.vault.address();
		let mut vault = self.vault.as_account_mut::<Vault>(&ID)?;
		if !is_derived_address(
			&vault_address,
			&[SEED_VAULT, &vault.identity_hash],
			vault.bump,
			&ID,
		) {
			return Err(ProgramError::InvalidSeeds);
		}

		let sig_len = args.signature().len();
		let sig_start = data
			.len()
			.checked_sub(sig_len)
			.ok_or(ProgramError::InvalidInstructionData)?;
		let digest = hash_instructions_sysvar_excluding_current_ix_data(
			self.instructions_sysvar,
			sig_start,
			sig_len,
		)?;

		Falcon512PreparedVerifier::verify(&vault.prepared_key, &digest, args.signature())?;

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

impl<'a> ProcessAccountInfos<'a> for RotateProofSchemeAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = RotateProofSchemeIx::try_from_bytes(data)?;
		validate_proof_scheme(args.proof_scheme)?;

		self.authority.assert_signer()?;
		self.vault.assert_writable()?;

		let vault_address = *self.vault.address();
		let mut vault = self.vault.as_account_mut::<Vault>(&ID)?;
		if !is_derived_address(
			&vault_address,
			&[SEED_VAULT, &vault.identity_hash],
			vault.bump,
			&ID,
		) {
			return Err(ProgramError::InvalidSeeds);
		}
		if self.authority.address() != &vault.close_authority {
			return Err(FalconVaultError::Unauthorized.into());
		}

		vault.proof_scheme = args.proof_scheme;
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
		if self.authority.address() != &close_authority {
			return Err(FalconVaultError::Unauthorized.into());
		}

		let scheme =
			SignatureScheme::from_u8(scheme_byte).ok_or(ProgramError::InvalidAccountData)?;
		assert_stateful_account_non_closable(scheme.is_stateful())?;

		self.vault.close_account_zeroed(&ID, self.recipient)
	}
}

#[cfg(feature = "bpf-entrypoint")]
pub mod entrypoint {
	use super::*;

	dispatch_entrypoint!(FalconVaultInstruction);
}
