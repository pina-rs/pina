//! SECURE: Scheme-agile, top-level-checked, non-closable stateful PQ vault.
//!
//! Mitigations enforced:
//! 1. Authorities are verified via `assert_signer()` + `assert_address(...)`
//!    without Ed25519 curve checks, so off-curve PDA multisigs and post-quantum
//!    smart accounts are first-class authorities.
//! 2. `AuthorizeWinternitzAccounts::process` enforces top-level stack height
//!    (`assert_top_level_instruction`), domain-separated identity binding
//!    (`assert_identity_commitment`), and strictly monotonic leaf advancement
//!    (`assert_monotonic_leaf`).
//! 3. `CloseVaultAccounts::process` calls
//!    `assert_stateful_account_non_closable(scheme.is_stateful())` before
//!    closing so stateful Winternitz/XMSS vaults can never be closed and
//!    re-initialized with a reset leaf counter.

#![allow(missing_docs)]
#![no_std]

#[cfg(all(not(any(target_os = "solana", target_arch = "bpf")), not(test)))]
extern crate std;

use pina::introspection::assert_top_level_instruction;
use pina::quantum::PqVerifier;
use pina::quantum::SignatureScheme;
use pina::quantum::WinternitzVerifier;
use pina::quantum::assert_identity_commitment;
use pina::quantum::assert_monotonic_leaf;
use pina::quantum::assert_stateful_account_non_closable;
use pina::quantum::domain_digest;
use pina::quantum::xmss;
use pina::*;

declare_id!("5x9rY9mF7B5pL1vG6pC4nQ8wR2tK7sV3xM9dJ2cH4aE8");

const SEED_VAULT: &[u8] = b"pq-vault";

#[error]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuantumSecurityError {
	/// Signature scheme tag is unknown or unsupported by this vault.
	InvalidScheme = 0,
	/// Leaf upper bound does not match the selected signature scheme.
	InvalidLeafBound = 1,
}

#[discriminator]
pub enum VaultInstruction {
	Initialize = 0,
	AuthorizeWinternitz = 1,
	CloseVault = 2,
}

#[discriminator]
pub enum VaultAccount {
	Vault = 1,
}

#[account(discriminator = VaultAccount)]
pub struct Vault {
	pub bump: u8,
	pub scheme: u8,
	pub identity_hash: [u8; 32],
	pub close_authority: Address,
	pub next_used_leaf: u32,
	pub max_leaves: u32,
	pub action_count: u64,
}

#[instruction(discriminator = VaultInstruction, variant = Initialize)]
pub struct InitializeVaultIx {
	pub bump: u8,
	pub scheme: u8,
	pub identity_hash: [u8; 32],
	pub close_authority: Address,
	pub max_leaves: u32,
}

#[instruction(discriminator = VaultInstruction, variant = AuthorizeWinternitz)]
pub struct AuthorizeWinternitzIx {
	pub action_tag: u64,
	pub public_key: [u8; 41],
	pub signature: [u8; 849],
}

#[instruction(discriminator = VaultInstruction, variant = CloseVault)]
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
pub struct CloseVaultAccounts<'a> {
	pub authority: &'a AccountView,
	pub vault: &'a mut AccountView,
	pub recipient: &'a mut AccountView,
}

/// Validates that `scheme_byte` identifies a post-quantum scheme supported by
/// this vault and that `max_leaves` matches that scheme's stateful bounds.
pub fn validate_vault_scheme(
	scheme_byte: u8,
	max_leaves: u32,
) -> Result<SignatureScheme, ProgramError> {
	let scheme = SignatureScheme::from_u8(scheme_byte)
		.filter(|candidate| candidate.is_post_quantum())
		.ok_or(QuantumSecurityError::InvalidScheme)?;

	match scheme {
		SignatureScheme::Winternitz if max_leaves == 1 => Ok(scheme),
		SignatureScheme::Xmss if max_leaves > 0 && max_leaves <= xmss::LEAVES => Ok(scheme),
		SignatureScheme::MlDsa44 | SignatureScheme::Falcon512 if max_leaves == 0 => Ok(scheme),
		_ => Err(QuantumSecurityError::InvalidLeafBound.into()),
	}
}

/// Enforces that stateful post-quantum vaults cannot be closed to reclaim rent.
pub fn assert_vault_closable(scheme_byte: u8) -> ProgramResult {
	let scheme =
		SignatureScheme::from_u8(scheme_byte).ok_or(QuantumSecurityError::InvalidScheme)?;
	assert_stateful_account_non_closable(scheme.is_stateful())
}

impl<'a> ProcessAccountInfos<'a> for InitializeVaultAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = InitializeVaultIx::try_from_bytes(data)?;
		self.payer.assert_signer()?.assert_writable()?;
		self.system_program.assert_address(&system::ID)?;
		self.vault.assert_empty()?.assert_writable()?;

		let _ = validate_vault_scheme(args.scheme, args.max_leaves.get())?;

		// No Ed25519 curve check: `close_authority` may be an off-curve PDA
		// multisig or post-quantum smart account.
		let mut vault = self.vault.as_account_mut::<Vault>(&ID)?;
		vault.bump = args.bump;
		vault.scheme = args.scheme;
		vault.identity_hash = args.identity_hash;
		vault.close_authority = args.close_authority;
		vault.next_used_leaf.set(0);
		vault.max_leaves = args.max_leaves;
		vault.action_count.set(0);

		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for AuthorizeWinternitzAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		assert_top_level_instruction()?;
		let args = AuthorizeWinternitzIx::try_from_bytes(data)?;
		self.vault.assert_writable()?;

		let (scheme, identity_hash) = {
			let vault = self.vault.as_account::<Vault>(&ID)?;
			(vault.scheme, vault.identity_hash)
		};
		if scheme != SignatureScheme::Winternitz.as_u8() {
			return Err(QuantumSecurityError::InvalidScheme.into());
		}
		self.vault
			.assert_seeds(&[SEED_VAULT, &identity_hash], &ID)?;
		assert_identity_commitment(
			SignatureScheme::Winternitz,
			&args.public_key,
			&identity_hash,
		)?;

		let mut vault = self.vault.as_account_mut::<Vault>(&ID)?;
		let next_leaf =
			assert_monotonic_leaf(vault.next_used_leaf.get(), 0, vault.max_leaves.get())?;
		let digest = domain_digest(
			&ID,
			b"authorize-winternitz",
			&args.action_tag.get().to_le_bytes(),
		);
		WinternitzVerifier::verify(&args.public_key, &digest, &args.signature)?;

		vault.next_used_leaf.set(next_leaf);
		let next_count = vault
			.action_count
			.get()
			.checked_add(1)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		vault.action_count.set(next_count);

		Ok(())
	}
}

impl<'a> ProcessAccountInfos<'a> for CloseVaultAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = CloseVaultIx::try_from_bytes(data)?;
		self.authority.assert_signer()?;
		self.vault.assert_writable()?;
		self.recipient.assert_writable()?;

		let (scheme_byte, identity_hash, close_authority) = {
			let vault = self.vault.as_account::<Vault>(&ID)?;
			(vault.scheme, vault.identity_hash, vault.close_authority)
		};
		self.vault
			.assert_seeds(&[SEED_VAULT, &identity_hash], &ID)?;
		self.authority.assert_address(&close_authority)?;

		// Unconditionally block closing stateful Winternitz/XMSS vaults so the
		// PDA cannot be recreated with `next_used_leaf == 0`.
		let scheme =
			SignatureScheme::from_u8(scheme_byte).ok_or(QuantumSecurityError::InvalidScheme)?;
		assert_stateful_account_non_closable(scheme.is_stateful())?;

		self.vault.close_account_zeroed(&ID, self.recipient)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn stateful_vaults_cannot_be_closed_while_stateless_vaults_can() {
		assert_eq!(
			assert_vault_closable(SignatureScheme::Winternitz.as_u8()),
			Err(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			assert_vault_closable(SignatureScheme::Xmss.as_u8()),
			Err(ProgramError::InvalidAccountData)
		);
		assert_eq!(
			assert_vault_closable(SignatureScheme::MlDsa44.as_u8()),
			Ok(())
		);
		assert_eq!(
			assert_vault_closable(SignatureScheme::Falcon512.as_u8()),
			Ok(())
		);
		assert_eq!(
			assert_vault_closable(0xff),
			Err(QuantumSecurityError::InvalidScheme.into())
		);
	}

	#[test]
	fn scheme_and_leaf_bounds_are_validated() {
		assert_eq!(
			validate_vault_scheme(SignatureScheme::Winternitz.as_u8(), 1),
			Ok(SignatureScheme::Winternitz)
		);
		assert_eq!(
			validate_vault_scheme(SignatureScheme::Winternitz.as_u8(), 2),
			Err(QuantumSecurityError::InvalidLeafBound.into())
		);
		assert_eq!(
			validate_vault_scheme(SignatureScheme::Xmss.as_u8(), xmss::LEAVES),
			Ok(SignatureScheme::Xmss)
		);
		assert_eq!(
			validate_vault_scheme(SignatureScheme::Xmss.as_u8(), 0),
			Err(QuantumSecurityError::InvalidLeafBound.into())
		);
		assert_eq!(
			validate_vault_scheme(SignatureScheme::MlDsa44.as_u8(), 0),
			Ok(SignatureScheme::MlDsa44)
		);
		assert_eq!(
			validate_vault_scheme(SignatureScheme::Falcon512.as_u8(), 0),
			Ok(SignatureScheme::Falcon512)
		);
		assert_eq!(
			validate_vault_scheme(SignatureScheme::Ed25519.as_u8(), 0),
			Err(QuantumSecurityError::InvalidScheme.into())
		);
	}

	#[test]
	fn monotonic_leaf_guard_rejects_replay_after_leaf_zero() {
		assert_eq!(assert_monotonic_leaf(0, 0, 1), Ok(1));
		assert_eq!(
			assert_monotonic_leaf(1, 0, 1),
			Err(ProgramError::InvalidInstructionData)
		);
		assert_eq!(
			assert_monotonic_leaf(1, 1, 1),
			Err(ProgramError::InvalidInstructionData)
		);
	}
}
