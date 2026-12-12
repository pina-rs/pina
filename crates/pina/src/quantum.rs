//! Opt-in post-quantum primitives for Pina programs (`feature = "quantum"`).
//!
//! Everything in this module is compiled only when a crate explicitly opts into
//! `quantum` (or one of the verifier sub-features `quantum-winternitz`,
//! `quantum-xmss`, `quantum-falcon`, `quantum-mldsa`). Programs that do not
//! enable `quantum` incur zero binary-size or compute-unit overhead.
//!
//! ## Building blocks
//!
//! - **Crypto-agile scheme tagging & hashed identities** ([`SignatureScheme`],
//!   [`hash_identity`], [`domain_digest`], [`assert_identity_commitment`]) so
//!   arbitrarily large post-quantum public keys derive deterministic 32-byte
//!   PDA seeds without colliding across signature schemes.
//! - **Verifier trait & opt-in adapters** ([`PqVerifier`], [`verify_by_scheme`])
//!   wrapping zero-copy `no_std` Solana verifiers for Winternitz OTS, XMSS,
//!   Falcon-512, and ML-DSA-44.
//! - **Aligned zero-copy account-slice views** ([`aligned_offset`],
//!   [`aligned_subslice`], [`aligned_subslice_mut`]) for 2-, 4-, or 8-byte
//!   aligned prepared-key payloads stored directly inside account data (off the
//!   4,096-byte SBF stack).
//! - **Staged `>10 KiB` account lifecycle** ([`MAX_PERMITTED_DATA_INCREASE`],
//!   [`staged_growth_steps`], [`next_staged_len`], [`write_staged_chunk`],
//!   [`assert_staged_ready`], plus [`CreateStagedProgramAccount`] /
//!   [`GrowStagedProgramAccount`] when `account-resize` is enabled) for large
//!   post-quantum accounts such as 20,544-byte ML-DSA-44 prepared keys.
//! - **Stateful OTS/XMSS safety guards** ([`assert_monotonic_leaf`],
//!   [`assert_stateful_account_non_closable`]) preventing catastrophic key or
//!   leaf reuse via replay or close-and-recreate attacks.
//! - **`Keccak-p[1600]` permutation** ([`keccak_p1600`], [`keccak_f1600`]) matching
//!   the SIMD-0579 round-parameterized state shape (`[u64; 25]`).

use pinocchio::Address;
use pinocchio::error::ProgramError;
#[cfg(feature = "quantum-falcon")]
pub use solana_falcon512 as falcon512;
#[cfg(feature = "quantum-mldsa")]
pub use solana_ml_dsa as ml_dsa;
#[cfg(feature = "quantum-winternitz")]
pub use solana_winternitz as winternitz;
#[cfg(feature = "quantum-xmss")]
pub use solana_xmss as xmss;

use crate::ProgramResult;

/// Domain separation prefix for [`hash_identity`].
pub const PQ_IDENTITY_DOMAIN: &[u8] = b"pina:pq-identity:v1";

/// Domain separation prefix for [`domain_digest`].
pub const PQ_MESSAGE_DOMAIN: &[u8] = b"pina:pq-message:v1";

/// Alignment in bytes guaranteed by the Solana runtime for the start of every
/// account's data buffer.
pub const ACCOUNT_DATA_ALIGN: usize = 8;

/// Maximum per-instruction account allocation growth allowed by the Solana
/// runtime (`10 KiB`).
pub const MAX_PERMITTED_DATA_INCREASE: usize = 10_240;

/// Number of 64-bit lanes in a `Keccak-p[1600]` state (`5 * 5 = 25`, 200 bytes).
pub const KECCAK_P1600_LANES: usize = 25;

/// Total number of standard FIPS 202 `Keccak-f[1600]` rounds.
pub const KECCAK_F1600_ROUNDS: usize = 24;

/// Number of rounds used by reduced-round Keccak constructions (`TurboSHAKE` /
/// `KangarooTwelve`).
pub const KECCAK_P1600_TURBO_ROUNDS: usize = 12;

/// Cryptographic signature scheme tag stored on-chain for crypto-agile
/// authorization and PDA identity derivation.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SignatureScheme {
	/// Classical Ed25519 (transitional / hybrid compatibility).
	Ed25519 = 0,
	/// Hash-based one-time signature (DKKW25 target-sum Winternitz, Keccak-256).
	Winternitz = 1,
	/// Stateful hash-based Merkle signature (256-leaf generalized XMSS).
	Xmss = 2,
	/// Lattice-based Falcon-512 (FN-DSA-512) compressed signature.
	Falcon512 = 3,
	/// Lattice-based NIST FIPS 204 ML-DSA-44 (Dilithium2).
	MlDsa44 = 4,
	/// Stateless hash-based NIST FIPS 205 SLH-DSA-SHA2-128s.
	SlhDsaSha2_128s = 5,
}

impl SignatureScheme {
	/// Convert a raw wire byte into a [`SignatureScheme`].
	#[must_use]
	pub const fn from_u8(value: u8) -> Option<Self> {
		match value {
			0 => Some(Self::Ed25519),
			1 => Some(Self::Winternitz),
			2 => Some(Self::Xmss),
			3 => Some(Self::Falcon512),
			4 => Some(Self::MlDsa44),
			5 => Some(Self::SlhDsaSha2_128s),
			_ => None,
		}
	}

	/// Return the canonical single-byte wire discriminant.
	#[must_use]
	pub const fn as_u8(self) -> u8 {
		self as u8
	}

	/// Returns `true` for every post-quantum scheme (every variant except
	/// [`Self::Ed25519`]).
	#[must_use]
	pub const fn is_post_quantum(self) -> bool {
		!matches!(self, Self::Ed25519)
	}

	/// Returns `true` for stateful signature schemes whose signing keys or leaf
	/// indices must never be reused ([`Self::Winternitz`] and [`Self::Xmss`]).
	#[must_use]
	pub const fn is_stateful(self) -> bool {
		matches!(self, Self::Winternitz | Self::Xmss)
	}
}

/// Compute a 32-byte domain-separated identity commitment over `(scheme, public_key)`.
///
/// The resulting digest fits directly in a single Solana PDA seed
/// (`MAX_SEED_LEN == 32`), allowing programs to derive stable PDAs from
/// arbitrarily large post-quantum public keys (`41 B` Winternitz/XMSS, `897 B`
/// Falcon-512, `1,312 B` ML-DSA-44, `20,544 B` prepared keys) without cross-scheme
/// collisions.
#[must_use]
pub fn hash_identity(scheme: SignatureScheme, public_key: &[u8]) -> [u8; 32] {
	let tag = [scheme.as_u8()];
	solana_sha256_hasher::hashv(&[PQ_IDENTITY_DOMAIN, &tag, public_key]).to_bytes()
}

/// Compute a 32-byte domain-separated message digest bound to `program_id`,
/// `domain`, and `payload`.
///
/// Hash-based schemes such as Winternitz and XMSS sign fixed 32-byte digests;
/// binding `program_id` and an instruction-specific `domain` prevents cross-program
/// and cross-instruction signature replay.
#[must_use]
pub fn domain_digest(program_id: &Address, domain: &[u8], payload: &[u8]) -> [u8; 32] {
	solana_sha256_hasher::hashv(&[PQ_MESSAGE_DOMAIN, program_id.as_ref(), domain, payload])
		.to_bytes()
}

/// Verify that `(scheme, public_key)` matches `expected_hash` as computed by
/// [`hash_identity`].
///
/// # Errors
///
/// Returns [`ProgramError::InvalidAccountData`] when the computed commitment
/// differs from `expected_hash`.
pub fn assert_identity_commitment(
	scheme: SignatureScheme,
	public_key: &[u8],
	expected_hash: &[u8; 32],
) -> ProgramResult {
	if hash_identity(scheme, public_key) != *expected_hash {
		return Err(ProgramError::InvalidAccountData);
	}

	Ok(())
}

/// Allocation-free post-quantum signature verifier interface.
///
/// Implementations borrow `public_key`, `message`, and `signature` directly
/// from account or compact-instruction slices without copying large keys or
/// signatures onto the 4,096-byte SBF stack frame.
pub trait PqVerifier {
	/// Signature scheme verified by this implementation.
	const SCHEME: SignatureScheme;

	/// Verify `signature` over `message` under `public_key`.
	///
	/// # Errors
	///
	/// Returns [`ProgramError::InvalidInstructionData`] when `public_key`,
	/// `message`, or `signature` has an invalid length, encoding, or fails
	/// cryptographic verification.
	fn verify(public_key: &[u8], message: &[u8], signature: &[u8]) -> ProgramResult;
}

/// Winternitz OTS (DKKW25 target-sum, Keccak-256) verifier adapter.
///
/// Expects a 41-byte [`winternitz::VerifyingKey`], a 32-byte message digest
/// (such as the output of [`domain_digest`]), and an 849-byte [`winternitz::SIGNATURE_LEN`]
/// signature.
#[cfg(feature = "quantum-winternitz")]
pub struct WinternitzVerifier;

#[cfg(feature = "quantum-winternitz")]
impl PqVerifier for WinternitzVerifier {
	const SCHEME: SignatureScheme = SignatureScheme::Winternitz;

	fn verify(public_key: &[u8], message: &[u8], signature: &[u8]) -> ProgramResult {
		let digest: &[u8; winternitz::MESSAGE_LEN] = message
			.try_into()
			.map_err(|_| ProgramError::InvalidInstructionData)?;
		let vk = winternitz::VerifyingKey::ref_from_bytes(public_key)
			.map_err(|_| ProgramError::InvalidInstructionData)?;
		let sig = winternitz::Signature::ref_from_bytes(signature)
			.map_err(|_| ProgramError::InvalidInstructionData)?;
		vk.verify(digest, sig)
			.map_err(|_| ProgramError::InvalidInstructionData)
	}
}

/// 256-leaf stateful XMSS verifier adapter.
///
/// Callers must pair verification with [`assert_monotonic_leaf`] (using
/// [`Self::extract_leaf`]) and [`assert_stateful_account_non_closable`] so no
/// XMSS leaf can ever be reused.
#[cfg(feature = "quantum-xmss")]
pub struct XmssVerifier;

#[cfg(feature = "quantum-xmss")]
impl XmssVerifier {
	/// Parse the leaf index carried inside a serialized XMSS signature.
	///
	/// # Errors
	///
	/// Returns [`ProgramError::InvalidInstructionData`] if `signature` does not
	/// have length [`xmss::SIGNATURE_LEN`].
	pub fn extract_leaf(signature: &[u8]) -> Result<u32, ProgramError> {
		let sig = xmss::Signature::ref_from_bytes(signature)
			.map_err(|_| ProgramError::InvalidInstructionData)?;
		Ok(sig.leaf())
	}
}

#[cfg(feature = "quantum-xmss")]
impl PqVerifier for XmssVerifier {
	const SCHEME: SignatureScheme = SignatureScheme::Xmss;

	fn verify(public_key: &[u8], message: &[u8], signature: &[u8]) -> ProgramResult {
		let digest: &[u8; xmss::MESSAGE_LEN] = message
			.try_into()
			.map_err(|_| ProgramError::InvalidInstructionData)?;
		let vk = xmss::VerifyingKey::ref_from_bytes(public_key)
			.map_err(|_| ProgramError::InvalidInstructionData)?;
		let sig = xmss::Signature::ref_from_bytes(signature)
			.map_err(|_| ProgramError::InvalidInstructionData)?;
		vk.verify(digest, sig)
			.map_err(|_| ProgramError::InvalidInstructionData)
	}
}

/// Pure-Rust Falcon-512 verifier adapter for uncompressed 897-byte public keys.
#[cfg(feature = "quantum-falcon")]
pub struct Falcon512Verifier;

#[cfg(feature = "quantum-falcon")]
impl PqVerifier for Falcon512Verifier {
	const SCHEME: SignatureScheme = SignatureScheme::Falcon512;

	fn verify(public_key: &[u8], message: &[u8], signature: &[u8]) -> ProgramResult {
		let pk = falcon512::Falcon512Pubkey::<false>::try_from_slice(public_key)?;
		let sig = falcon512::Falcon512Signature::try_from_slice(signature)?;
		sig.verify(message, pk)
			.then_some(())
			.ok_or(ProgramError::InvalidInstructionData)
	}
}

/// Pure-Rust Falcon-512 verifier adapter for 2-byte-aligned 1,024-byte prepared
/// (NTT-form) public keys.
#[cfg(feature = "quantum-falcon")]
pub struct Falcon512PreparedVerifier;

#[cfg(feature = "quantum-falcon")]
impl PqVerifier for Falcon512PreparedVerifier {
	const SCHEME: SignatureScheme = SignatureScheme::Falcon512;

	fn verify(public_key: &[u8], message: &[u8], signature: &[u8]) -> ProgramResult {
		let pk = falcon512::Falcon512PreparedPubkey::<false>::try_from_slice(public_key)?;
		let sig = falcon512::Falcon512Signature::try_from_slice(signature)?;
		sig.verify_with_prepared(message, pk)
			.then_some(())
			.ok_or(ProgramError::InvalidInstructionData)
	}
}

/// Pure-Rust FIPS 204 ML-DSA-44 verifier adapter for 1,312-byte public keys.
#[cfg(feature = "quantum-mldsa")]
pub struct MlDsa44Verifier;

#[cfg(feature = "quantum-mldsa")]
impl PqVerifier for MlDsa44Verifier {
	const SCHEME: SignatureScheme = SignatureScheme::MlDsa44;

	fn verify(public_key: &[u8], message: &[u8], signature: &[u8]) -> ProgramResult {
		let vk = ml_dsa::ml_dsa_44::VerifyingKey::<false>::ref_from_bytes(public_key)
			.map_err(|_| ProgramError::InvalidInstructionData)?;
		let sig = ml_dsa::ml_dsa_44::Signature::ref_from_bytes(signature)
			.map_err(|_| ProgramError::InvalidInstructionData)?;
		vk.verify(message, sig)
			.map_err(|_| ProgramError::InvalidInstructionData)
	}
}

/// Pure-Rust FIPS 204 ML-DSA-44 verifier adapter for 4-byte-aligned 20,544-byte
/// prepared public keys stored in staged on-chain accounts.
#[cfg(feature = "quantum-mldsa")]
pub struct MlDsa44PreparedVerifier;

#[cfg(feature = "quantum-mldsa")]
impl PqVerifier for MlDsa44PreparedVerifier {
	const SCHEME: SignatureScheme = SignatureScheme::MlDsa44;

	fn verify(public_key: &[u8], message: &[u8], signature: &[u8]) -> ProgramResult {
		let pvk = ml_dsa::ml_dsa_44::PreparedVerifyingKey::<false>::ref_from_bytes(public_key)
			.map_err(|_| ProgramError::InvalidInstructionData)?;
		let sig = ml_dsa::ml_dsa_44::Signature::ref_from_bytes(signature)
			.map_err(|_| ProgramError::InvalidInstructionData)?;
		pvk.verify(message, sig)
			.map_err(|_| ProgramError::InvalidInstructionData)
	}
}

/// Dispatch post-quantum signature verification by [`SignatureScheme`] across
/// whichever `quantum-*` verifier features are enabled in this build.
///
/// # Errors
///
/// Returns [`ProgramError::InvalidInstructionData`] when the scheme is not
/// enabled in this build or when verification fails.
pub fn verify_by_scheme(
	scheme: SignatureScheme,
	public_key: &[u8],
	message: &[u8],
	signature: &[u8],
) -> ProgramResult {
	let _ = (public_key, message, signature);
	match scheme {
		#[cfg(feature = "quantum-winternitz")]
		SignatureScheme::Winternitz => WinternitzVerifier::verify(public_key, message, signature),
		#[cfg(feature = "quantum-xmss")]
		SignatureScheme::Xmss => XmssVerifier::verify(public_key, message, signature),
		#[cfg(feature = "quantum-falcon")]
		SignatureScheme::Falcon512 => Falcon512Verifier::verify(public_key, message, signature),
		#[cfg(feature = "quantum-mldsa")]
		SignatureScheme::MlDsa44 => MlDsa44Verifier::verify(public_key, message, signature),
		_ => Err(ProgramError::InvalidInstructionData),
	}
}

/// Round `offset` up to the next multiple of `align` (a power of two).
///
/// Returns `None` when `align` is not a power of two or the rounded offset
/// overflows `usize`.
#[must_use]
pub const fn aligned_offset(offset: usize, align: usize) -> Option<usize> {
	if !align.is_power_of_two() {
		return None;
	}

	let mask = align - 1;
	match offset.checked_add(mask) {
		Some(rounded) => Some(rounded & !mask),
		None => None,
	}
}

/// Borrow `data[offset..offset + len]` after proving the resulting pointer is
/// aligned to `align` bytes.
///
/// On Solana, account data begins 8-byte aligned ([`ACCOUNT_DATA_ALIGN`]), so
/// placing a 2-, 4-, or 8-byte-aligned prepared key at [`aligned_offset`] lets
/// verifiers such as Falcon-512 and ML-DSA-44 borrow directly from account
/// memory with zero stack copies.
///
/// # Errors
///
/// Returns [`ProgramError::InvalidAccountData`] when `align` is not a power of
/// two, `offset..offset + len` is out of bounds or overflows, or the subslice
/// address is not aligned to `align`.
pub fn aligned_subslice(
	data: &[u8],
	offset: usize,
	len: usize,
	align: usize,
) -> Result<&[u8], ProgramError> {
	if !align.is_power_of_two() {
		return Err(ProgramError::InvalidAccountData);
	}
	let end = offset
		.checked_add(len)
		.ok_or(ProgramError::InvalidAccountData)?;
	let slice = data
		.get(offset..end)
		.ok_or(ProgramError::InvalidAccountData)?;
	if !(slice.as_ptr() as usize).is_multiple_of(align) {
		return Err(ProgramError::InvalidAccountData);
	}

	Ok(slice)
}

/// Mutable counterpart to [`aligned_subslice`].
///
/// # Errors
///
/// Returns [`ProgramError::InvalidAccountData`] when `align` is not a power of
/// two, `offset..offset + len` is out of bounds or overflows, or the subslice
/// address is not aligned to `align`.
pub fn aligned_subslice_mut(
	data: &mut [u8],
	offset: usize,
	len: usize,
	align: usize,
) -> Result<&mut [u8], ProgramError> {
	if !align.is_power_of_two() {
		return Err(ProgramError::InvalidAccountData);
	}
	let end = offset
		.checked_add(len)
		.ok_or(ProgramError::InvalidAccountData)?;
	let slice = data
		.get_mut(offset..end)
		.ok_or(ProgramError::InvalidAccountData)?;
	if !(slice.as_ptr() as usize).is_multiple_of(align) {
		return Err(ProgramError::InvalidAccountData);
	}

	Ok(slice)
}

/// Lifecycle state stored in the header of a staged `>10 KiB` account.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StagedAccountStatus {
	/// Account is still being grown or populated across instructions and must
	/// not be accepted as a finalized key or state account.
	Incomplete = 0,
	/// Account has reached its target size, all payload bytes have been written
	/// and validated, and it is ready for use.
	Ready = 1,
}

impl StagedAccountStatus {
	/// Parse a raw status byte.
	#[must_use]
	pub const fn from_u8(value: u8) -> Option<Self> {
		match value {
			0 => Some(Self::Incomplete),
			1 => Some(Self::Ready),
			_ => None,
		}
	}

	/// Return the single-byte wire representation.
	#[must_use]
	pub const fn as_u8(self) -> u8 {
		self as u8
	}
}

/// Number of `<= 10 KiB` allocation/growth instructions needed to allocate
/// `target_size` bytes on Solana.
#[must_use]
pub const fn staged_growth_steps(target_size: usize) -> usize {
	if target_size == 0 {
		1
	} else {
		target_size.div_ceil(MAX_PERMITTED_DATA_INCREASE)
	}
}

/// Compute the next legal account length for one staged growth step from
/// `current_len` toward `target_len` (at most [`MAX_PERMITTED_DATA_INCREASE`]
/// bytes per instruction).
///
/// # Errors
///
/// Returns [`ProgramError::InvalidArgument`] when `current_len >= target_len`.
pub const fn next_staged_len(current_len: usize, target_len: usize) -> Result<usize, ProgramError> {
	if current_len >= target_len {
		return Err(ProgramError::InvalidArgument);
	}

	let remaining = target_len - current_len;
	let step = if remaining > MAX_PERMITTED_DATA_INCREASE {
		MAX_PERMITTED_DATA_INCREASE
	} else {
		remaining
	};

	Ok(current_len + step)
}

/// Copy one upload `chunk` into a staged account's payload region starting at
/// `header_size + chunk_offset`, enforcing both `target_payload_len` and the
/// account's currently allocated `data.len()`.
///
/// # Errors
///
/// Returns [`ProgramError::InvalidInstructionData`] when `chunk_offset + chunk.len()`
/// overflows or exceeds `target_payload_len`, or [`ProgramError::AccountDataTooSmall`]
/// when the account has not yet been grown to cover the written range.
pub fn write_staged_chunk(
	data: &mut [u8],
	header_size: usize,
	chunk_offset: usize,
	chunk: &[u8],
	target_payload_len: usize,
) -> ProgramResult {
	let payload_end = chunk_offset
		.checked_add(chunk.len())
		.ok_or(ProgramError::InvalidInstructionData)?;
	if payload_end > target_payload_len {
		return Err(ProgramError::InvalidInstructionData);
	}

	let start = header_size
		.checked_add(chunk_offset)
		.ok_or(ProgramError::InvalidInstructionData)?;
	let end = header_size
		.checked_add(payload_end)
		.ok_or(ProgramError::InvalidInstructionData)?;
	let dst = data
		.get_mut(start..end)
		.ok_or(ProgramError::AccountDataTooSmall)?;
	dst.copy_from_slice(chunk);

	Ok(())
}

/// Assert that a staged account has been marked [`StagedAccountStatus::Ready`]
/// and has reached its full `target_space`.
///
/// # Errors
///
/// Returns [`ProgramError::UninitializedAccount`] when the status is not
/// `Ready` or [`ProgramError::InvalidAccountData`] when `data_len != target_space`.
pub const fn assert_staged_ready(
	status: u8,
	data_len: usize,
	target_space: usize,
) -> ProgramResult {
	if status != StagedAccountStatus::Ready.as_u8() {
		return Err(ProgramError::UninitializedAccount);
	}
	if data_len != target_space {
		return Err(ProgramError::InvalidAccountData);
	}

	Ok(())
}

/// Create the initial `<= 10 KiB` slice of a staged PDA account whose final
/// `target_space` may exceed Solana's per-instruction `10 KiB` allocation cap
/// (for example, a 20,544-byte ML-DSA-44 prepared key account).
///
/// Funding the full rent-exempt balance for `target_space` up front (when
/// `fund_full_rent` is `true`) lets subsequent [`GrowStagedProgramAccount`]
/// instructions resize without extra System Program transfers.
#[cfg(feature = "account-resize")]
pub struct CreateStagedProgramAccount<'account, 'address, 'seeds, 'seed> {
	/// Uninitialized PDA account to allocate.
	pub account: &'account mut pinocchio::AccountView,
	/// Payer funding rent-exempt lamports.
	pub payer: &'account pinocchio::AccountView,
	/// Program that owns and derives `account`.
	pub owner: &'address Address,
	/// PDA seeds without the bump.
	pub seeds: &'seeds [&'seed [u8]],
	/// Canonical PDA bump.
	pub bump: u8,
	/// Final target byte size of the account after all growth steps.
	pub target_space: usize,
	/// When `true`, pre-fund rent for `target_space` up front; when `false`,
	/// fund only the initial chunk's rent and top up during growth.
	pub fund_full_rent: bool,
}

/// Outcome returned by [`CreateStagedProgramAccount::invoke`] describing the
/// initial chunk allocated and any extra rent lamports pre-funded for future
/// growth steps.
#[cfg(feature = "account-resize")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StagedCreateOutcome {
	/// Initial data length allocated (`min(target_space, MAX_PERMITTED_DATA_INCREASE)`).
	pub allocated_space: usize,
	/// Additional rent-exempt lamports pre-funded above the initial allocation.
	pub prefunded_lamports: u64,
}

#[cfg(feature = "account-resize")]
impl CreateStagedProgramAccount<'_, '_, '_, '_> {
	/// Allocate the first `min(target_space, 10_240)` bytes of the staged PDA
	/// account using the live `Rent` sysvar and return the allocation outcome.
	///
	/// # Errors
	///
	/// Returns [`ProgramError::InvalidArgument`] if `target_space == 0`,
	/// [`ProgramError::InvalidSeeds`] if the PDA derivation or canonical bump
	/// does not match, or propagates any System Program CPI failure.
	pub fn invoke(&mut self) -> Result<StagedCreateOutcome, ProgramError> {
		self.invoke_inner(None)
	}

	/// Allocate the first `min(target_space, 10_240)` bytes of the staged PDA
	/// account using a caller-supplied [`pinocchio::sysvars::rent::Rent`] value.
	///
	/// # Errors
	///
	/// Returns [`ProgramError::InvalidArgument`] if `target_space == 0`,
	/// [`ProgramError::InvalidSeeds`] if the PDA derivation or canonical bump
	/// does not match, or propagates any System Program CPI failure.
	pub fn invoke_with_rent(
		&mut self,
		rent: pinocchio::sysvars::rent::Rent,
	) -> Result<StagedCreateOutcome, ProgramError> {
		self.invoke_inner(Some(rent))
	}

	fn invoke_inner(
		&mut self,
		rent: Option<pinocchio::sysvars::rent::Rent>,
	) -> Result<StagedCreateOutcome, ProgramError> {
		use core::num::NonZeroU64;

		use pinocchio::sysvars::Sysvar;
		use pinocchio::sysvars::rent::Rent;

		if self.target_space == 0 {
			return Err(ProgramError::InvalidArgument);
		}

		let rent = rent.map_or_else(Rent::get, Ok)?;
		let initial_space = next_staged_len(0, self.target_space)?;
		let (_, derived_bump) = crate::AllocateAccount {
			account: self.account,
			payer: self.payer,
			space: initial_space as u64,
			owner: self.owner,
			seeds: self.seeds,
		}
		.invoke_signed_with_rent(&[], rent)?;

		if derived_bump != self.bump {
			return Err(ProgramError::InvalidSeeds);
		}

		let mut prefunded_lamports = 0;
		if self.fund_full_rent && self.target_space > initial_space {
			let full_rent = rent.try_minimum_balance(self.target_space)?;
			let initial_rent = rent.try_minimum_balance(initial_space)?;
			if let Some(extra) = NonZeroU64::new(full_rent.saturating_sub(initial_rent)) {
				pinocchio_system::instructions::Transfer {
					from: self.payer,
					to: self.account,
					lamports: extra.get(),
				}
				.invoke()?;
				prefunded_lamports = extra.get();
			}
		}

		Ok(StagedCreateOutcome {
			allocated_space: initial_space,
			prefunded_lamports,
		})
	}
}

/// Grow a staged program-owned account by one `<= 10 KiB` step toward
/// `target_space`, topping up rent from `payer` if needed.
#[cfg(feature = "account-resize")]
pub struct GrowStagedProgramAccount<'account, 'address> {
	/// Program-owned staged account being grown.
	pub account: &'account mut pinocchio::AccountView,
	/// Payer funding any additional rent required for the next step.
	pub payer: &'account mut pinocchio::AccountView,
	/// Program ID that owns `account`.
	pub owner: &'address Address,
	/// Final target byte size of the account.
	pub target_space: usize,
}

#[cfg(feature = "account-resize")]
impl GrowStagedProgramAccount<'_, '_> {
	/// Resize `account` by up to [`MAX_PERMITTED_DATA_INCREASE`] bytes toward
	/// `target_space` using the live `Rent` sysvar and return the new account
	/// data length.
	///
	/// # Errors
	///
	/// Returns [`ProgramError::InvalidArgument`] if the account has already
	/// reached or exceeded `target_space`, or propagates owner/writability/rent
	/// resize errors.
	pub fn invoke(&mut self) -> Result<usize, ProgramError> {
		self.invoke_inner(None)
	}

	/// Resize `account` by up to [`MAX_PERMITTED_DATA_INCREASE`] bytes toward
	/// `target_space` using a caller-supplied [`pinocchio::sysvars::rent::Rent`]
	/// value and return the new account data length.
	///
	/// # Errors
	///
	/// Returns [`ProgramError::InvalidArgument`] if the account has already
	/// reached or exceeded `target_space`, or propagates owner/writability/rent
	/// resize errors.
	pub fn invoke_with_rent(
		&mut self,
		rent: pinocchio::sysvars::rent::Rent,
	) -> Result<usize, ProgramError> {
		self.invoke_inner(Some(rent))
	}

	fn invoke_inner(
		&mut self,
		rent: Option<pinocchio::sysvars::rent::Rent>,
	) -> Result<usize, ProgramError> {
		use pinocchio::sysvars::Sysvar;
		use pinocchio::sysvars::rent::Rent;

		let next_len = next_staged_len(self.account.data_len(), self.target_space)?;
		let rent = rent.map_or_else(Rent::get, Ok)?;
		crate::ReallocAccount {
			account: self.account,
			target_size: next_len,
			rent_account: self.payer,
			program_id: self.owner,
		}
		.invoke_signed_with_rent(&[], rent)?;

		Ok(next_len)
	}
}

/// Enforce monotonic leaf advancement for stateful hash-based signature schemes
/// (XMSS / Merkle-OTS).
///
/// Verifies `signature_leaf >= next_used_leaf` and `signature_leaf < max_leaves`,
/// returning the new `next_used_leaf = signature_leaf + 1` to persist on-chain.
/// Rejecting any previously used or out-of-range leaf prevents catastrophic
/// one-time key reuse.
///
/// # Errors
///
/// Returns [`ProgramError::InvalidInstructionData`] when `signature_leaf` is
/// below `next_used_leaf`, at or above `max_leaves`, or overflows `u32`.
pub const fn assert_monotonic_leaf(
	next_used_leaf: u32,
	signature_leaf: u32,
	max_leaves: u32,
) -> Result<u32, ProgramError> {
	if signature_leaf < next_used_leaf || signature_leaf >= max_leaves {
		return Err(ProgramError::InvalidInstructionData);
	}

	// Guaranteed not to overflow because `signature_leaf < max_leaves <= u32::MAX`.
	Ok(signature_leaf.wrapping_add(1))
}

/// Reject closing an account that protects stateful one-time or XMSS leaf
/// counters.
///
/// Closing a stateful key account allows an attacker (or careless client) to
/// recreate the PDA at the same address with a reset `next_used_leaf = 0`,
/// enabling replay of previously signed transactions.
///
/// # Errors
///
/// Returns [`ProgramError::InvalidAccountData`] when `is_stateful` is `true`.
pub const fn assert_stateful_account_non_closable(is_stateful: bool) -> ProgramResult {
	if is_stateful {
		return Err(ProgramError::InvalidAccountData);
	}

	Ok(())
}

/// FIPS 202 `Keccak-p[1600]` round constants (24 rounds).
const KECCAK_RC: [u64; KECCAK_F1600_ROUNDS] = [
	0x0000_0000_0000_0001,
	0x0000_0000_0000_8082,
	0x8000_0000_0000_808A,
	0x8000_0000_8000_8000,
	0x0000_0000_0000_808B,
	0x0000_0000_8000_0001,
	0x8000_0000_8000_8081,
	0x8000_0000_0000_8009,
	0x0000_0000_0000_008A,
	0x0000_0000_0000_0088,
	0x0000_0000_8000_8009,
	0x0000_0000_8000_000A,
	0x0000_0000_8000_808B,
	0x8000_0000_0000_008B,
	0x8000_0000_0000_8089,
	0x8000_0000_0000_8003,
	0x8000_0000_0000_8002,
	0x8000_0000_0000_0080,
	0x0000_0000_0000_800A,
	0x8000_0000_8000_000A,
	0x8000_0000_8000_8081,
	0x8000_0000_0000_8080,
	0x0000_0000_8000_0001,
	0x8000_0000_8000_8008,
];

/// Execute the `Keccak-p[1600, rounds]` permutation in place on a 25-lane
/// little-endian state, matching the SIMD-0579 `sol_keccak_p1600` interface.
///
/// Standard FIPS 202 (SHA3 / SHAKE) uses `rounds = 24` ([`keccak_f1600`]);
/// `TurboSHAKE` / `KangarooTwelve` uses `rounds = 12` ([`KECCAK_P1600_TURBO_ROUNDS`]).
///
/// # Errors
///
/// Returns [`ProgramError::InvalidArgument`] when `rounds == 0` or `rounds > 24`.
pub fn keccak_p1600(state: &mut [u64; KECCAK_P1600_LANES], rounds: usize) -> ProgramResult {
	if rounds == 0 || rounds > KECCAK_F1600_ROUNDS {
		return Err(ProgramError::InvalidArgument);
	}

	let start_round = KECCAK_F1600_ROUNDS - rounds;
	let mut s = *state;

	for &rc in &KECCAK_RC[start_round..] {
		// Theta
		let c0 = s[0] ^ s[5] ^ s[10] ^ s[15] ^ s[20];
		let c1 = s[1] ^ s[6] ^ s[11] ^ s[16] ^ s[21];
		let c2 = s[2] ^ s[7] ^ s[12] ^ s[17] ^ s[22];
		let c3 = s[3] ^ s[8] ^ s[13] ^ s[18] ^ s[23];
		let c4 = s[4] ^ s[9] ^ s[14] ^ s[19] ^ s[24];

		let d0 = c4 ^ c1.rotate_left(1);
		let d1 = c0 ^ c2.rotate_left(1);
		let d2 = c1 ^ c3.rotate_left(1);
		let d3 = c2 ^ c4.rotate_left(1);
		let d4 = c3 ^ c0.rotate_left(1);

		let mut next = [0u64; KECCAK_P1600_LANES];

		// Row 0: Theta XOR + Rho + Pi + Chi + Iota
		let b0 = s[0] ^ d0;
		let b1 = (s[6] ^ d1).rotate_left(44);
		let b2 = (s[12] ^ d2).rotate_left(43);
		let b3 = (s[18] ^ d3).rotate_left(21);
		let b4 = (s[24] ^ d4).rotate_left(14);
		next[0] = (b0 ^ ((!b1) & b2)) ^ rc;
		next[1] = b1 ^ ((!b2) & b3);
		next[2] = b2 ^ ((!b3) & b4);
		next[3] = b3 ^ ((!b4) & b0);
		next[4] = b4 ^ ((!b0) & b1);

		// Row 1
		let b0 = (s[3] ^ d3).rotate_left(28);
		let b1 = (s[9] ^ d4).rotate_left(20);
		let b2 = (s[10] ^ d0).rotate_left(3);
		let b3 = (s[16] ^ d1).rotate_left(45);
		let b4 = (s[22] ^ d2).rotate_left(61);
		next[5] = b0 ^ ((!b1) & b2);
		next[6] = b1 ^ ((!b2) & b3);
		next[7] = b2 ^ ((!b3) & b4);
		next[8] = b3 ^ ((!b4) & b0);
		next[9] = b4 ^ ((!b0) & b1);

		// Row 2
		let b0 = (s[1] ^ d1).rotate_left(1);
		let b1 = (s[7] ^ d2).rotate_left(6);
		let b2 = (s[13] ^ d3).rotate_left(25);
		let b3 = (s[19] ^ d4).rotate_left(8);
		let b4 = (s[20] ^ d0).rotate_left(18);
		next[10] = b0 ^ ((!b1) & b2);
		next[11] = b1 ^ ((!b2) & b3);
		next[12] = b2 ^ ((!b3) & b4);
		next[13] = b3 ^ ((!b4) & b0);
		next[14] = b4 ^ ((!b0) & b1);

		// Row 3
		let b0 = (s[4] ^ d4).rotate_left(27);
		let b1 = (s[5] ^ d0).rotate_left(36);
		let b2 = (s[11] ^ d1).rotate_left(10);
		let b3 = (s[17] ^ d2).rotate_left(15);
		let b4 = (s[23] ^ d3).rotate_left(56);
		next[15] = b0 ^ ((!b1) & b2);
		next[16] = b1 ^ ((!b2) & b3);
		next[17] = b2 ^ ((!b3) & b4);
		next[18] = b3 ^ ((!b4) & b0);
		next[19] = b4 ^ ((!b0) & b1);

		// Row 4
		let b0 = (s[2] ^ d2).rotate_left(62);
		let b1 = (s[8] ^ d3).rotate_left(55);
		let b2 = (s[14] ^ d4).rotate_left(39);
		let b3 = (s[15] ^ d0).rotate_left(41);
		let b4 = (s[21] ^ d1).rotate_left(2);
		next[20] = b0 ^ ((!b1) & b2);
		next[21] = b1 ^ ((!b2) & b3);
		next[22] = b2 ^ ((!b3) & b4);
		next[23] = b3 ^ ((!b4) & b0);
		next[24] = b4 ^ ((!b0) & b1);

		s = next;
	}

	*state = s;

	Ok(())
}

/// Execute the full 24-round FIPS 202 `Keccak-f[1600]` permutation in place.
#[inline]
pub fn keccak_f1600(state: &mut [u64; KECCAK_P1600_LANES]) {
	let _ = keccak_p1600(state, KECCAK_F1600_ROUNDS);
}
