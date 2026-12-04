//! INSECURE: Closes stateful post-quantum vaults and assumes on-curve authorities.
//!
//! Vulnerabilities demonstrated:
//! 1. `CloseVaultAccounts::process` closes any vault PDA — including stateful
//!    Winternitz/XMSS vaults — without calling
//!    `assert_stateful_account_non_closable`. Closing and re-initializing the
//!    PDA resets `next_used_leaf` to `0`, enabling replay of spent leaves.
//! 2. `InitializeVaultAccounts::process` gates `close_authority` with
//!    `bytes_are_curve_point`, rejecting off-curve PDA multisig authorities.
//!
//! Pina's `deny_closing_stateful_pq_account` and
//! `warn_on_curve_signer_assumption` lints flag both patterns at compile time.

#![allow(missing_docs)]
#![no_std]

#[cfg(all(not(any(target_os = "solana", target_arch = "bpf")), not(test)))]
extern crate std;

use pina::quantum::PqVerifier;
use pina::quantum::SignatureScheme;
use pina::quantum::WinternitzVerifier;
use pina::quantum::assert_identity_commitment;
use pina::quantum::assert_monotonic_leaf;
use pina::quantum::domain_digest;
use pina::*;

declare_id!("5x9rY9mF7B5pL1vG6pC4nQ8wR2tK7sV3xM9dJ2cH4aE8");

const SEED_VAULT: &[u8] = b"pq-vault";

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

impl<'a> ProcessAccountInfos<'a> for InitializeVaultAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = InitializeVaultIx::try_from_bytes(data)?;
		self.payer.assert_signer()?.assert_writable()?;
		self.system_program.assert_address(&system::ID)?;
		self.vault.assert_empty()?.assert_writable()?;

		// VULNERABILITY 1: Requiring the close authority to lie on the Ed25519
		// curve rejects off-curve PDA multisigs and post-quantum smart accounts.
		if !bytes_are_curve_point(args.close_authority.as_array()) {
			return Err(ProgramError::InvalidArgument);
		}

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
		let args = AuthorizeWinternitzIx::try_from_bytes(data)?;
		self.vault.assert_writable()?;

		let identity_hash = {
			let vault = self.vault.as_account::<Vault>(&ID)?;
			vault.identity_hash
		};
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

		let (identity_hash, close_authority) = {
			let vault = self.vault.as_account::<Vault>(&ID)?;
			(vault.identity_hash, vault.close_authority)
		};
		self.vault
			.assert_seeds(&[SEED_VAULT, &identity_hash], &ID)?;
		self.authority.assert_address(&close_authority)?;

		// VULNERABILITY 2: Missing `assert_stateful_account_non_closable`.
		// Closing a Winternitz or XMSS vault lets the PDA be recreated with
		// `next_used_leaf == 0`, allowing leaf-0 replay!
		self.vault.close_account_zeroed(&ID, self.recipient)
	}
}
