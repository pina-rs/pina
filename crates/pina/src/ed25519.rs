//! Strict, allocation-free in-program Ed25519 signature verification.
//!
//! Powered by SIMD-0512 (`sol_sha512`) and Solana's Curve25519 Edwards
//! multiscalar multiplication syscall (`sol_curve_multiscalar_mul`), programs
//! can verify Ed25519 signatures directly inside instruction handlers (~3,500–
//! 3,800 CU per signature) without relying on the Ed25519 precompile or
//! `Instructions` sysvar introspection.
//!
//! Verification enforces strict RFC 8032 / Solana precompile rules:
//! - Rejects non-canonical scalar encodings (`s >= L`).
//! - Rejects non-canonical compressed Edwards point encodings (`y >= 2^255 - 19`)
//!   for both the public key `A` and signature commitment `R`.
//! - Rejects all 8 small-order torsion points (identity, order 2, order 4, and
//!   order 8) for both `A` and `R` to prevent weak-key and malleability attacks.
//! - Verifies `s * G - k * A == R` where `k = SHA-512(R || A || M) mod L`.

use crate::Address;
use crate::ProgramError;
use crate::ProgramResult;
use crate::sha512;

/// Length of an Ed25519 signature in bytes (`R || s`).
pub const SIGNATURE_BYTES: usize = 64;

/// Length of an Ed25519 compressed public key in bytes.
pub const PUBLIC_KEY_BYTES: usize = 32;

/// Maximum number of message slices accepted by [`verify_slices`] and
/// [`is_valid_slices`].
///
/// Two slots of [`sha512::MAX_HASH_SLICES`] are reserved for `R` and `A`,
/// leaving up to 14 slices for zero-copy domain-separated message construction.
pub const MAX_MESSAGE_SLICES: usize = sha512::MAX_HASH_SLICES - 2;

/// Maximum number of signatures verified in a single Curve25519 Edwards
/// multiscalar multiplication (`2 * MAX_BATCH_MSM_SIZE + 1 = 33` terms).
///
/// Larger batches are automatically chunked in windows of `MAX_BATCH_MSM_SIZE`
/// to keep the SBF stack frame comfortably below the 4 KiB per-frame limit.
pub const MAX_BATCH_MSM_SIZE: usize = 16;

/// Domain separator for deterministic Fiat-Shamir batch verification weights.
const BATCH_TRANSCRIPT_DOMAIN: &[u8] = b"pina:ed25519:batch:v1";

/// Compressed RFC 8032 Ed25519 basepoint `B` (`y = 4/5 mod p`, even `x`).
pub(crate) const ED25519_BASEPOINT: [u8; 32] = [
	0x58, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66,
	0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66,
];

/// A 64-byte Ed25519 signature (`R[0..32] || s[32..64]`).
pub type Signature = [u8; SIGNATURE_BYTES];

/// Low 128 bits of the Ed25519 subgroup order
/// `L = 2^252 + 27742317777372353535851937790883648493`.
const L_LOW: u128 = 0x14de_f9de_a2f7_9cd6_5812_631a_5cf5_d3ed;

/// Little-endian 32-bit limbs of `c = L - 2^252`.
const L_LOW_LIMBS: [u32; 4] = [0x5cf5_d3ed, 0x5812_631a, 0xa2f7_9cd6, 0x14de_f9de];

/// Little-endian 32-bit limbs of the subgroup order `L`.
const L_LIMBS: [u32; 8] = [
	0x5cf5_d3ed,
	0x5812_631a,
	0xa2f7_9cd6,
	0x14de_f9de,
	0,
	0,
	0,
	0x1000_0000,
];

/// Mask for the low 28 bits of limb 7 (`252 = 7 * 32 + 28`).
const LIMB7_MASK: u32 = 0x0fff_ffff;

/// Canonical `y` coordinate of the two order-8 torsion points starting with
/// `0xc7` (sign bit cleared).
const TORSION_8_A_Y: [u8; 32] = [
	0xc7, 0x17, 0x6a, 0x70, 0x3d, 0x4d, 0xd8, 0x4f, 0xba, 0x3c, 0x0b, 0x76, 0x0d, 0x10, 0x67, 0x0f,
	0x2a, 0x20, 0x53, 0xfa, 0x2c, 0x39, 0xcc, 0xc6, 0x4e, 0xc7, 0xfd, 0x77, 0x92, 0xac, 0x03, 0x7a,
];

/// Canonical `y` coordinate of the two order-8 torsion points starting with
/// `0x26` (sign bit cleared).
const TORSION_8_B_Y: [u8; 32] = [
	0x26, 0xe8, 0x95, 0x8f, 0xc2, 0xb2, 0x27, 0xb0, 0x45, 0xc3, 0xf4, 0x89, 0xf2, 0xef, 0x98, 0xf0,
	0xd5, 0xdf, 0xac, 0x05, 0xd3, 0xc6, 0x33, 0x39, 0xb1, 0x38, 0x02, 0x88, 0x6d, 0x53, 0xfc, 0x05,
];

/// Strictly verify an Ed25519 signature over a single message slice.
///
/// # Errors
///
/// Returns [`ProgramError::InvalidArgument`] if the public key, commitment `R`,
/// or scalar `s` is non-canonical or small-order, or if the signature equation
/// fails.
pub fn verify(pubkey: &Address, message: &[u8], signature: &Signature) -> ProgramResult {
	verify_slices(pubkey, &[message], signature)
}

/// Strictly verify an Ed25519 signature over a sequence of message slices
/// without allocating or copying them into a contiguous buffer.
///
/// Useful for domain-separated signing schemes such as:
/// `&[b"pina:multisig:approve:v1", program_id.as_ref(), multisig.as_ref(), ...]`.
///
/// # Errors
///
/// Returns [`ProgramError::InvalidArgument`] if `messages.len()` exceeds
/// [`MAX_MESSAGE_SLICES`], if `pubkey`, `R`, or `s` fails strict canonical /
/// non-torsion checks, or if the signature does not match.
pub fn verify_slices(pubkey: &Address, messages: &[&[u8]], signature: &Signature) -> ProgramResult {
	if is_valid_slices(pubkey, messages, signature) {
		Ok(())
	} else {
		Err(ProgramError::InvalidArgument)
	}
}

/// Return whether `signature` is a strictly valid Ed25519 signature by `pubkey`
/// over `message`.
#[must_use]
pub fn is_valid(pubkey: &Address, message: &[u8], signature: &Signature) -> bool {
	is_valid_slices(pubkey, &[message], signature)
}

/// Compute `k = SHA-512(R || A || messages...) mod L` for a single signature.
///
/// Precondition: `messages.len() <= MAX_MESSAGE_SLICES`.
fn signature_challenge(
	pubkey_bytes: &[u8; 32],
	r_bytes: &[u8; 32],
	messages: &[&[u8]],
) -> [u8; 32] {
	let mut hash_inputs: [&[u8]; sha512::MAX_HASH_SLICES] = [&[]; sha512::MAX_HASH_SLICES];
	hash_inputs[0] = r_bytes;
	hash_inputs[1] = pubkey_bytes;
	for (dst, &msg) in hash_inputs[2..].iter_mut().zip(messages) {
		*dst = msg;
	}

	let count = 2 + messages.len();
	let digest = sha512::hashv_unchecked(&hash_inputs[..count]);
	scalar_reduce_wide(&digest)
}

/// Return whether `signature` is a strictly valid Ed25519 signature by `pubkey`
/// over the concatenation of `messages`.
///
/// Marked `#[inline(never)]` so programs verifying signatures across multiple
/// routes share one compact verifier and preserve SBF stack headroom.
#[inline(never)]
#[must_use]
pub fn is_valid_slices(pubkey: &Address, messages: &[&[u8]], signature: &Signature) -> bool {
	if messages.len() > MAX_MESSAGE_SLICES {
		return false;
	}

	let pubkey_bytes = pubkey.as_array();
	let sig_chunks = signature.as_chunks::<32>().0;
	let r_bytes = &sig_chunks[0];
	let s_bytes = &sig_chunks[1];

	if !validate_signature_inputs(pubkey_bytes, r_bytes, s_bytes) {
		return false;
	}

	let k_bytes = signature_challenge(pubkey_bytes, r_bytes, messages);
	verify_curve_equation(pubkey_bytes, r_bytes, s_bytes, &k_bytes)
}

/// Return whether `signature` satisfies the cofactored RFC 8032 §5.1.7 /
/// ZIP-215 equation `8 * (s * B - R - k * A) == O`.
///
/// Precondition: `messages.len() <= MAX_MESSAGE_SLICES`.
#[inline(never)]
fn is_valid_slices_cofactored(pubkey: &Address, messages: &[&[u8]], signature: &Signature) -> bool {
	let pubkey_bytes = pubkey.as_array();
	let sig_chunks = signature.as_chunks::<32>().0;
	let r_bytes = &sig_chunks[0];
	let s_bytes = &sig_chunks[1];

	if !validate_signature_inputs(pubkey_bytes, r_bytes, s_bytes) {
		return false;
	}

	let k_bytes = signature_challenge(pubkey_bytes, r_bytes, messages);
	verify_curve_equation_cofactored(pubkey_bytes, r_bytes, s_bytes, &k_bytes)
}

/// Verify a batch of Ed25519 signatures over the same single message slice
/// using the cofactored RFC 8032 §5.1.7 / ZIP-215 verification equation
/// (`8 * (s_i * B - R_i - k_i * A_i) == O`), folding windows of
/// `4..=MAX_BATCH_MSM_SIZE` signatures into one combined Curve25519 Edwards
/// multiscalar multiplication.
///
/// Enforces canonical `y < p` and rejects all 8 small-order torsion points on
/// every public key `A_i` and commitment `R_i`, rejects non-canonical scalars
/// `s_i >= L`, derives deterministic 128-bit Fiat-Shamir mixing weights bound
/// to the message and all `(A_i, R_i, s_i)` pairs, and enforces the same
/// cofactored verification policy consistently across all batch sizes (including
/// chunks smaller than 4). Use [`verify`] / [`verify_slices`] when strict
/// un-cofactored verification (`s * B - R - k * A == O`) is required. Empty
/// batches succeed vacuously (`Ok(())`).
///
/// # Errors
///
/// Returns [`ProgramError::InvalidArgument`] if `pubkeys.len() !=
/// signatures.len()`, if any signature fails canonical / non-torsion checks,
/// or if the batch equation fails.
pub fn verify_batch_same_message(
	pubkeys: &[&Address],
	message: &[u8],
	signatures: &[&Signature],
) -> ProgramResult {
	verify_batch_same_message_slices(pubkeys, &[message], signatures)
}

/// Verify a batch of Ed25519 signatures over the same sequence of message
/// slices without allocating or copying the message into a contiguous buffer.
///
/// See [`verify_batch_same_message`] for validation and cofactored soundness
/// semantics.
///
/// # Errors
///
/// Returns [`ProgramError::InvalidArgument`] if `pubkeys.len() !=
/// signatures.len()`, if `messages.len() > MAX_MESSAGE_SLICES`, if any
/// signature fails canonical / non-torsion checks, or if the batch equation
/// fails.
pub fn verify_batch_same_message_slices(
	pubkeys: &[&Address],
	messages: &[&[u8]],
	signatures: &[&Signature],
) -> ProgramResult {
	if is_valid_batch_same_message_slices(pubkeys, messages, signatures) {
		Ok(())
	} else {
		Err(ProgramError::InvalidArgument)
	}
}

/// Return whether every `(pubkey, signature)` pair in the batch satisfies the
/// cofactored Ed25519 verification equation over `message`.
#[must_use]
pub fn is_valid_batch_same_message(
	pubkeys: &[&Address],
	message: &[u8],
	signatures: &[&Signature],
) -> bool {
	is_valid_batch_same_message_slices(pubkeys, &[message], signatures)
}

/// Minimum chunk size where a single Curve25519 Edwards multiscalar
/// multiplication beats sequential 2-term MSMs on Solana's compute-unit
/// schedule (`2273 + 758 * (M - 1)`).
const MIN_BATCH_MSM_SIZE: usize = 4;

/// Return whether a chunk of `count` signatures should use the single-MSM
/// batch verifier instead of sequential 2-term MSMs.
const fn should_use_batch_msm(count: usize) -> bool {
	count >= MIN_BATCH_MSM_SIZE
}

/// Return whether every `(pubkey, signature)` pair in the batch satisfies the
/// cofactored RFC 8032 §5.1.7 / ZIP-215 verification equation over the
/// concatenation of `messages`.
///
/// Folds windows of `MIN_BATCH_MSM_SIZE..=MAX_BATCH_MSM_SIZE` signatures into
/// a single Curve25519 Edwards multiscalar multiplication syscall
/// (`sol_curve_multiscalar_mul`), saving compute units on multi-signature
/// batches while evaluating smaller chunks (`< 4`) sequentially under the same
/// cofactored policy so batch size never changes which signatures are accepted.
#[inline(never)]
#[must_use]
pub fn is_valid_batch_same_message_slices(
	pubkeys: &[&Address],
	messages: &[&[u8]],
	signatures: &[&Signature],
) -> bool {
	if pubkeys.len() != signatures.len() || messages.len() > MAX_MESSAGE_SLICES {
		return false;
	}

	for (chunk_pks, chunk_sigs) in pubkeys
		.chunks(MAX_BATCH_MSM_SIZE)
		.zip(signatures.chunks(MAX_BATCH_MSM_SIZE))
	{
		let valid = if should_use_batch_msm(chunk_pks.len()) {
			verify_batch_chunk(chunk_pks, messages, chunk_sigs)
		} else {
			chunk_pks
				.iter()
				.zip(chunk_sigs)
				.all(|(pk, sig)| is_valid_slices_cofactored(pk, messages, sig))
		};
		if !valid {
			return false;
		}
	}

	true
}

/// Validate canonical `y < p` and non-torsion on both `pubkey` and `r_bytes`,
/// plus canonical `s < L` on `s_bytes`.
#[inline(never)]
fn validate_signature_inputs(pubkey: &[u8; 32], r_bytes: &[u8; 32], s_bytes: &[u8; 32]) -> bool {
	is_canonical_y(pubkey)
		&& is_canonical_y(r_bytes)
		&& !is_small_order(pubkey)
		&& !is_small_order(r_bytes)
		&& is_canonical_scalar(s_bytes)
}

/// Return whether the compressed Edwards point's `y` coordinate is strictly
/// canonical (`y < p = 2^255 - 19`).
fn is_canonical_y(point: &[u8; 32]) -> bool {
	if (point[31] & 0x7f) != 0x7f || point[0] < 0xed {
		return true;
	}

	!all_bytes_eq(&point[1..31], 0xff)
}

/// Return whether `point` matches any of Ed25519's 8 small-order torsion
/// points (regardless of sign bit, which also catches non-canonical negative
/// zero encodings of `(0, 1)` and `(0, -1)`).
pub(crate) fn is_small_order(point: &[u8; 32]) -> bool {
	let y_top = point[31] & 0x7f;

	match point[0] {
		// Order 4 (`y == 0`, both sign bits) and Order 1 / identity (`y == 1`).
		0x00 | 0x01 => y_top == 0 && all_bytes_eq(&point[1..31], 0x00),
		// Order 2: y == p - 1 = 2^255 - 20.
		0xec => y_top == 0x7f && all_bytes_eq(&point[1..31], 0xff),
		// Order 8 pair A.
		0xc7 => y_top == TORSION_8_A_Y[31] && point[1..31] == TORSION_8_A_Y[1..31],
		// Order 8 pair B.
		0x26 => y_top == TORSION_8_B_Y[31] && point[1..31] == TORSION_8_B_Y[1..31],
		_ => false,
	}
}

fn all_bytes_eq(bytes: &[u8], expected: u8) -> bool {
	bytes.iter().all(|&byte| byte == expected)
}

/// Return whether `scalar` is strictly less than the Ed25519 subgroup order `L`.
fn is_canonical_scalar(scalar: &[u8; 32]) -> bool {
	if scalar[31] < 0x10 {
		return true;
	}
	if scalar[31] > 0x10 {
		return false;
	}

	// `scalar[31] == 0x10`: bytes 16..31 of `L` are all zero.
	if !all_bytes_eq(&scalar[16..31], 0x00) {
		return false;
	}

	let mut low = [0_u8; 16];
	low.copy_from_slice(&scalar[..16]);
	u128::from_le_bytes(low) < L_LOW
}

/// Convert 8 little-endian `u32` limbs into a 32-byte little-endian array.
fn limbs_to_bytes(limbs: &[u32; 8]) -> [u8; 32] {
	let mut out = [0_u8; 32];
	for (dst, &value) in out.as_chunks_mut::<4>().0.iter_mut().zip(limbs) {
		*dst = value.to_le_bytes();
	}
	out
}

/// Convert a 32-byte little-endian array into 8 `u32` limbs.
fn bytes_to_limbs(bytes: &[u8; 32]) -> [u32; 8] {
	let mut out = [0_u32; 8];
	for (dst, chunk) in out.iter_mut().zip(bytes.as_chunks::<4>().0) {
		*dst = u32::from_le_bytes(*chunk);
	}
	out
}

/// Compute `(pos - neg) mod L` when both `pos` and `neg` are in `[0, L)`.
#[inline(never)]
fn sub_mod_l(pos: &[u32; 8], neg: &[u32; 8]) -> [u32; 8] {
	if cmp_256(pos, neg) >= 0 {
		sub_256(pos, neg)
	} else {
		let lifted = add_256(pos, &L_LIMBS);
		sub_256(&lifted, neg)
	}
}

/// Reduce a 13-limb little-endian integer `p < 2^385` modulo the Ed25519
/// subgroup order `L = 2^252 + c` using two native 64-bit folds
/// (`2^252 == -c mod L`).
#[inline(never)]
fn reduce_384_limbs(p: &[u32; 13]) -> [u32; 8] {
	let y0 = [p[0], p[1], p[2], p[3], p[4], p[5], p[6], p[7] & LIMB7_MASK];
	let mut y1 = [0_u32; 5];
	for k in 0..5 {
		y1[k] = (p[7 + k] >> 28) + (p[8 + k] << 4);
	}

	// Fold 2: p2 = y1 * c < 2^258; split p2 = z0 + 2^252 * z1 (z1 < 64).
	let mut p2 = [0_u32; 9];
	mul_by_c(&y1, &mut p2);
	let z0 = [
		p2[0],
		p2[1],
		p2[2],
		p2[3],
		p2[4],
		p2[5],
		p2[6],
		p2[7] & LIMB7_MASK,
	];
	let z1 = (p2[7] >> 28) + (p2[8] << 4);

	// Fold 3: p3 = z1 * c < 2^131 < L.
	let mut p3 = [0_u32; 8];
	mul_by_c(&[z1], &mut p3[..5]);

	// p = y0 + 2^252 * y1 == (y0 + p3) - z0 (mod L).
	// `y0 + p3 < 2^252 + 2^131 < 2 * L`, while `z0 < 2^252 < L`.
	let mut pos = add_256(&y0, &p3);
	reduce_mod_l(&mut pos);
	sub_mod_l(&pos, &z0)
}

/// Reduce a 512-bit little-endian integer modulo `L` and return 8 limbs.
#[inline(never)]
fn scalar_reduce_wide_limbs(wide: &[u8; 64]) -> [u32; 8] {
	let mut w = [0_u32; 16];
	for (slot, chunk) in w.iter_mut().zip(wide.as_chunks::<4>().0) {
		*slot = u32::from_le_bytes(*chunk);
	}

	// Split X = x0 + 2^252 * x1, with x0 < 2^252 < L and x1 < 2^260.
	// The low 4 bits (`>> 28`) and high 28 bits (`<< 4`) are disjoint, so `+`
	// merges them without overflow.
	let x0 = [w[0], w[1], w[2], w[3], w[4], w[5], w[6], w[7] & LIMB7_MASK];
	let mut x1 = [0_u32; 9];
	for j in 0..8 {
		x1[j] = (w[7 + j] >> 28) + (w[8 + j] << 4);
	}
	x1[8] = w[15] >> 28;

	// Fold 1: p1 = x1 * c < 2^385; X == x0 - p1 (mod L).
	let mut p1 = [0_u32; 13];
	mul_by_c(&x1, &mut p1);
	let neg = reduce_384_limbs(&p1);
	sub_mod_l(&x0, &neg)
}

/// Reduce a 512-bit little-endian integer modulo the Ed25519 subgroup order
/// `L = 2^252 + c` using three native 64-bit folds (`2^252 == -c mod L`).
///
/// Uses only 32-bit limbs with 64-bit products (zero `u128` software
/// multiplication on SBF, zero heap allocation, zero `unsafe`).
#[inline(never)]
fn scalar_reduce_wide(wide: &[u8; 64]) -> [u8; 32] {
	limbs_to_bytes(&scalar_reduce_wide_limbs(wide))
}

/// Multiply a little-endian integer `a` by `L_LOW_LIMBS` (4 limbs) into
/// `out` (`out.len() == a.len() + 4`, zero-initialized by the caller).
#[inline(never)]
#[allow(clippy::cast_possible_truncation)]
fn mul_by_c(a: &[u32], out: &mut [u32]) {
	for (i, &limb) in a.iter().enumerate() {
		let ai = u64::from(limb);
		let mut carry = 0_u64;
		let (head, tail) = out[i..].split_at_mut(4);
		for (slot, &c_limb) in head.iter_mut().zip(&L_LOW_LIMBS) {
			let product = ai * u64::from(c_limb) + u64::from(*slot) + carry;
			*slot = product as u32;
			carry = product >> 32;
		}
		tail[0] = carry as u32;
	}
}

#[inline(never)]
#[allow(clippy::cast_possible_truncation)]
fn add_256(a: &[u32; 8], b: &[u32; 8]) -> [u32; 8] {
	let mut out = [0_u32; 8];
	let mut carry = 0_u64;
	for i in 0..8 {
		let sum = u64::from(a[i]) + u64::from(b[i]) + carry;
		out[i] = sum as u32;
		carry = sum >> 32;
	}
	out
}

#[inline(never)]
#[allow(clippy::cast_possible_truncation)]
fn sub_256(a: &[u32; 8], b: &[u32; 8]) -> [u32; 8] {
	let mut out = [0_u32; 8];
	let mut borrow = 0_u64;
	for i in 0..8 {
		let lhs = u64::from(a[i]);
		let rhs = u64::from(b[i]) + borrow;
		let (diff, next_borrow) = if lhs >= rhs {
			(lhs - rhs, 0_u64)
		} else {
			((1_u64 << 32) + lhs - rhs, 1_u64)
		};
		out[i] = diff as u32;
		borrow = next_borrow;
	}
	out
}

#[inline(never)]
fn cmp_256(a: &[u32; 8], b: &[u32; 8]) -> i8 {
	for i in (0..8).rev() {
		if a[i] > b[i] {
			return 1;
		}
		if a[i] < b[i] {
			return -1;
		}
	}
	0
}

#[inline(never)]
fn reduce_mod_l(value: &mut [u32; 8]) {
	if cmp_256(value, &L_LIMBS) >= 0 {
		*value = sub_256(value, &L_LIMBS);
	}
}

fn verify_curve_equation(
	pubkey: &[u8; 32],
	r_bytes: &[u8; 32],
	s_bytes: &[u8; 32],
	k_bytes: &[u8; 32],
) -> bool {
	#[cfg(any(target_os = "solana", target_arch = "bpf"))]
	{
		crate::ed25519_sbf::verify_curve_equation(pubkey, r_bytes, s_bytes, k_bytes)
	}

	#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
	{
		host_verify_curve_equation(pubkey, r_bytes, s_bytes, k_bytes)
	}
}

fn verify_curve_equation_cofactored(
	pubkey: &[u8; 32],
	r_bytes: &[u8; 32],
	s_bytes: &[u8; 32],
	k_bytes: &[u8; 32],
) -> bool {
	#[cfg(any(target_os = "solana", target_arch = "bpf"))]
	{
		crate::ed25519_sbf::verify_curve_equation_cofactored(pubkey, r_bytes, s_bytes, k_bytes)
	}

	#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
	{
		host_verify_curve_equation_cofactored(pubkey, r_bytes, s_bytes, k_bytes)
	}
}

/// Host computation of `s * B + k * (-A)` using `curve25519-dalek`.
#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
fn host_expected_r(
	pubkey: &[u8; 32],
	s_bytes: &[u8; 32],
	k_bytes: &[u8; 32],
) -> Option<curve25519_dalek::edwards::EdwardsPoint> {
	use curve25519_dalek::edwards::CompressedEdwardsY;
	use curve25519_dalek::edwards::EdwardsPoint;
	use curve25519_dalek::scalar::Scalar;

	let a_point = CompressedEdwardsY(*pubkey).decompress()?;
	let neg_a = -a_point;
	let k = Scalar::from_bytes_mod_order(*k_bytes);
	let s = Scalar::from_bytes_mod_order(*s_bytes);
	Some(EdwardsPoint::vartime_double_scalar_mul_basepoint(
		&k, &neg_a, &s,
	))
}

/// Host implementation of `s * B + k * (-A) == R` using `curve25519-dalek`.
#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
fn host_verify_curve_equation(
	pubkey: &[u8; 32],
	r_bytes: &[u8; 32],
	s_bytes: &[u8; 32],
	k_bytes: &[u8; 32],
) -> bool {
	host_expected_r(pubkey, s_bytes, k_bytes)
		.is_some_and(|expected_r| expected_r.compress().to_bytes() == *r_bytes)
}

/// Host implementation of `8 * (s * B + k * (-A) - R) == O` using
/// `curve25519-dalek`.
#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
fn host_verify_curve_equation_cofactored(
	pubkey: &[u8; 32],
	r_bytes: &[u8; 32],
	s_bytes: &[u8; 32],
	k_bytes: &[u8; 32],
) -> bool {
	use curve25519_dalek::edwards::CompressedEdwardsY;

	let Some(expected_r) = host_expected_r(pubkey, s_bytes, k_bytes) else {
		return false;
	};
	let Some(r_point) = CompressedEdwardsY(*r_bytes).decompress() else {
		return false;
	};
	is_small_order(&(expected_r - r_point).compress().to_bytes())
}

/// Derive a 64-byte Fiat-Shamir transcript seed committing to the domain
/// separator, message slices, and every `(pubkey, signature)` pair in the chunk.
#[inline(never)]
fn batch_transcript_seed(
	pubkeys: &[&Address],
	messages: &[&[u8]],
	signatures: &[&Signature],
) -> [u8; sha512::HASH_BYTES] {
	let mut seed = {
		let mut hash_inputs: [&[u8]; sha512::MAX_HASH_SLICES] = [&[]; sha512::MAX_HASH_SLICES];
		hash_inputs[0] = BATCH_TRANSCRIPT_DOMAIN;
		for (dst, &msg) in hash_inputs[1..].iter_mut().zip(messages) {
			*dst = msg;
		}
		sha512::hashv_unchecked(&hash_inputs[..=messages.len()])
	};

	// Mix up to 7 `(pubkey, signature)` pairs per SHA-512 call (1 + 2 * 7 = 15
	// slices <= `sha512::MAX_HASH_SLICES`).
	for (pk_chunk, sig_chunk) in pubkeys.chunks(7).zip(signatures.chunks(7)) {
		let next_seed = {
			let mut hash_inputs: [&[u8]; sha512::MAX_HASH_SLICES] = [&[]; sha512::MAX_HASH_SLICES];
			hash_inputs[0] = &seed;
			let mut slice_count = 1;
			for (pair, (pk, sig)) in hash_inputs[1..]
				.as_chunks_mut::<2>()
				.0
				.iter_mut()
				.zip(pk_chunk.iter().zip(sig_chunk))
			{
				pair[0] = pk.as_array();
				pair[1] = *sig;
				slice_count += 2;
			}
			sha512::hashv_unchecked(&hash_inputs[..slice_count])
		};
		seed = next_seed;
	}

	seed
}

/// Compute `acc += zi * x` across 8 aligned `u32` limbs, propagating any carry
/// across the remaining tail of `acc` (`acc.len() >= 8`).
#[inline(never)]
#[allow(clippy::cast_possible_truncation)]
fn mul_add_limb(acc: &mut [u32], zi: u32, x: &[u32; 8]) {
	let zi = u64::from(zi);
	let mut carry = 0_u64;
	let (head, tail) = acc.split_at_mut(8);
	for (slot, &xj) in head.iter_mut().zip(x) {
		let product = zi * u64::from(xj) + u64::from(*slot) + carry;
		*slot = product as u32;
		carry = product >> 32;
	}
	for slot in tail {
		if carry == 0 {
			break;
		}
		let sum = u64::from(*slot) + carry;
		*slot = sum as u32;
		carry = sum >> 32;
	}
}

/// Compute `acc += z * x` where `z` is a 128-bit little-endian integer (4
/// aligned `u32` limbs) and `x` is a 256-bit little-endian integer (`< L`).
/// Up to 16 terms fit in 13 `u32` limbs (`16 * 2^128 * L < 2^385`) without
/// overflow.
#[inline(never)]
fn mul_add_u128_u256(acc: &mut [u32; 13], z: &[u32; 4], x: &[u32; 8]) {
	for (i, &zi) in z.iter().enumerate() {
		mul_add_limb(&mut acc[i..], zi, x);
	}
}

/// Reduce a 13-limb accumulator `< 2^385` modulo `L` into 32 little-endian
/// bytes using only two 64-bit folds.
#[inline(never)]
fn reduce_limbs_13(limbs: &[u32; 13]) -> [u8; 32] {
	limbs_to_bytes(&reduce_384_limbs(limbs))
}

/// Derive the next deterministic 128-bit odd Fiat-Shamir weight `z_index`
/// (`1 <= index < MAX_BATCH_MSM_SIZE`), refreshing `z_block` every 4 indices
/// (`4, 8, 12`).
#[inline(always)]
#[allow(clippy::cast_possible_truncation)]
fn next_batch_weight(
	seed: &[u8; sha512::HASH_BYTES],
	z_block: &mut [u8; sha512::HASH_BYTES],
	index: usize,
) -> [u8; 16] {
	let z_slot = index & 3;
	if z_slot == 0 {
		let block_tag = [(index >> 2) as u8];
		*z_block = sha512::hashv_unchecked(&[seed, &block_tag]);
	}
	let mut z_bytes = z_block.as_chunks::<16>().0[z_slot];
	z_bytes[0] |= 1;
	z_bytes
}

/// Verify a chunk of `MIN_BATCH_MSM_SIZE..=MAX_BATCH_MSM_SIZE` signatures over
/// the same message in one combined Curve25519 Edwards multiscalar
/// multiplication.
///
/// Uses weight `z_0 = 1` for entry 0 and deterministic 128-bit odd Fiat-Shamir
/// weights `z_1..z_{count-1}` derived from the full chunk transcript (standard
/// ZIP-215 / Bernstein et al. batch verification with 127-bit soundness).
#[inline(never)]
fn verify_batch_chunk(pubkeys: &[&Address], messages: &[&[u8]], signatures: &[&Signature]) -> bool {
	const MAX_MSM_TERMS: usize = 2 * MAX_BATCH_MSM_SIZE + 1;

	let count = pubkeys.len();
	let seed = batch_transcript_seed(pubkeys, messages, signatures);

	let mut scalars = [[0_u8; 32]; MAX_MSM_TERMS];
	let mut points = [[0_u8; 32]; MAX_MSM_TERMS];
	points[0] = ED25519_BASEPOINT;

	let mut s_acc = [0_u32; 13];
	let mut z_block = seed;
	let mut hash_inputs: [&[u8]; sha512::MAX_HASH_SLICES] = [&[]; sha512::MAX_HASH_SLICES];
	for (dst, &msg) in hash_inputs[2..].iter_mut().zip(messages) {
		*dst = msg;
	}
	let hash_slice_count = 2 + messages.len();

	for (i, (((pk, sig), scalar_pair), point_pair)) in pubkeys
		.iter()
		.zip(signatures)
		.zip(scalars[1..].as_chunks_mut::<2>().0.iter_mut())
		.zip(points[1..].as_chunks_mut::<2>().0.iter_mut())
		.enumerate()
	{
		let pubkey_bytes = pk.as_array();
		let sig_chunks = sig.as_chunks::<32>().0;
		let r_bytes = &sig_chunks[0];
		let s_bytes = &sig_chunks[1];

		if !validate_signature_inputs(pubkey_bytes, r_bytes, s_bytes) {
			return false;
		}

		hash_inputs[0] = r_bytes;
		hash_inputs[1] = pubkey_bytes;
		let digest = sha512::hashv_unchecked(&hash_inputs[..hash_slice_count]);
		let k_limbs = scalar_reduce_wide_limbs(&digest);
		let s_limbs = bytes_to_limbs(s_bytes);

		let mut neg_a = *pubkey_bytes;
		neg_a[31] ^= 0x80;
		point_pair[0] = neg_a;

		let mut neg_r = *r_bytes;
		neg_r[31] ^= 0x80;
		point_pair[1] = neg_r;

		if i == 0 {
			s_acc[..8].copy_from_slice(&s_limbs);
			scalar_pair[0] = limbs_to_bytes(&k_limbs);
			let mut one = [0_u8; 32];
			one[0] = 1;
			scalar_pair[1] = one;
			continue;
		}

		let z_bytes = next_batch_weight(&seed, &mut z_block, i);
		let mut z_limbs = [0_u32; 4];
		for (dst, chunk) in z_limbs.iter_mut().zip(z_bytes.as_chunks::<4>().0) {
			*dst = u32::from_le_bytes(*chunk);
		}

		mul_add_u128_u256(&mut s_acc, &z_limbs, &s_limbs);

		let mut zk_acc = [0_u32; 13];
		mul_add_u128_u256(&mut zk_acc, &z_limbs, &k_limbs);

		scalar_pair[0] = reduce_limbs_13(&zk_acc);

		let mut z_scalar = [0_u8; 32];
		z_scalar[..16].copy_from_slice(&z_bytes);
		scalar_pair[1] = z_scalar;
	}

	scalars[0] = reduce_limbs_13(&s_acc);
	let terms = 1 + 2 * count;
	verify_batch_curve_equation(&scalars[..terms], &points[..terms])
}

fn verify_batch_curve_equation(scalars: &[[u8; 32]], points: &[[u8; 32]]) -> bool {
	#[cfg(any(target_os = "solana", target_arch = "bpf"))]
	{
		crate::ed25519_sbf::verify_batch_curve_equation(scalars, points)
	}

	#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
	{
		host_verify_batch_curve_equation(scalars, points)
	}
}

/// Host implementation of `8 * (sum_i scalars[i] * points[i]) == O` using
/// `curve25519-dalek`.
#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
fn host_verify_batch_curve_equation(scalars: &[[u8; 32]], points: &[[u8; 32]]) -> bool {
	use curve25519_dalek::edwards::CompressedEdwardsY;
	use curve25519_dalek::edwards::EdwardsPoint;
	use curve25519_dalek::scalar::Scalar;

	let Some(acc) = scalars
		.iter()
		.zip(points.iter())
		.map(|(scalar, point)| {
			CompressedEdwardsY(*point)
				.decompress()
				.map(|decompressed| Scalar::from_bytes_mod_order(*scalar) * decompressed)
		})
		.sum::<Option<EdwardsPoint>>()
	else {
		return false;
	};

	is_small_order(&acc.compress().to_bytes())
}

#[cfg(test)]
mod tests {
	extern crate std;

	use std::vec::Vec;

	use curve25519_dalek::constants::EIGHT_TORSION;
	use curve25519_dalek::scalar::Scalar;
	use ed25519_dalek::Signer as _;
	use ed25519_dalek::SigningKey;
	use ed25519_dalek::VerifyingKey;
	use proptest::prelude::*;

	use super::*;

	fn from_hex<const N: usize>(hex: &str) -> [u8; N] {
		assert_eq!(hex.len(), N * 2);
		let mut out = [0_u8; N];
		let bytes = hex.as_bytes();
		for i in 0..N {
			let hi = (bytes[i * 2] as char).to_digit(16).unwrap_or(0) as u8;
			let lo = (bytes[i * 2 + 1] as char).to_digit(16).unwrap_or(0) as u8;
			out[i] = (hi << 4) | lo;
		}
		out
	}

	#[test]
	fn verifies_rfc_8032_test_vectors() {
		// RFC 8032 §7.1 Test Vector 1 (empty message).
		let pk1 = Address::new_from_array(from_hex::<32>(
			"d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
		));
		let sig1 = from_hex::<64>(
			"e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155\
			 5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
		);
		assert_eq!(verify(&pk1, b"", &sig1), Ok(()));
		assert!(is_valid(&pk1, b"", &sig1));
		assert_eq!(verify_slices(&pk1, &[], &sig1), Ok(()));

		// RFC 8032 §7.1 Test Vector 2 (1-byte message 0x72).
		let pk2 = Address::new_from_array(from_hex::<32>(
			"3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
		));
		let sig2 = from_hex::<64>(
			"92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da\
			 085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
		);
		assert_eq!(verify(&pk2, &[0x72], &sig2), Ok(()));

		// RFC 8032 §7.1 Test Vector 3 (2-byte message 0xaf82).
		let pk3 = Address::new_from_array(from_hex::<32>(
			"fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025",
		));
		let sig3 = from_hex::<64>(
			"6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac\
			 18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a",
		);
		assert_eq!(verify(&pk3, &[0xaf, 0x82], &sig3), Ok(()));
		assert_eq!(verify_slices(&pk3, &[&[0xaf], &[0x82]], &sig3), Ok(()));
	}

	#[test]
	fn rejects_tampered_signature_message_and_pubkey() {
		let signing_key = SigningKey::from_bytes(&[0x42; 32]);
		let verifying_key = signing_key.verifying_key();
		let pubkey = Address::new_from_array(verifying_key.to_bytes());
		let message = b"pina:multisig:approve:v1";
		let signature = signing_key.sign(message).to_bytes();

		assert_eq!(verify(&pubkey, message, &signature), Ok(()));

		// Flip a message byte.
		let mut bad_msg = *message;
		bad_msg[0] ^= 1;
		assert_eq!(
			verify(&pubkey, &bad_msg, &signature),
			Err(ProgramError::InvalidArgument)
		);

		// Flip an R byte.
		let mut bad_r = signature;
		bad_r[0] ^= 1;
		assert_eq!(
			verify(&pubkey, message, &bad_r),
			Err(ProgramError::InvalidArgument)
		);

		// Flip an s byte.
		let mut bad_s = signature;
		bad_s[32] ^= 1;
		assert_eq!(
			verify(&pubkey, message, &bad_s),
			Err(ProgramError::InvalidArgument)
		);

		// Wrong public key.
		let other = SigningKey::from_bytes(&[0x43; 32]).verifying_key();
		let other_addr = Address::new_from_array(other.to_bytes());
		assert!(!is_valid(&other_addr, message, &signature));

		// Non-curve public key (valid canonical y, not small-order, fails decompression).
		let mut invalid_point = [0_u8; 32];
		invalid_point[0] = 2; // y = 2 has no square root for x^2 = (y^2 - 1)/(d y^2 + 1)
		assert!(
			curve25519_dalek::edwards::CompressedEdwardsY(invalid_point)
				.decompress()
				.is_none()
		);
		let invalid_addr = Address::new_from_array(invalid_point);
		assert!(!is_valid(&invalid_addr, message, &signature));
	}

	#[test]
	fn rejects_all_eight_torsion_points_and_non_canonical_encodings() {
		let signing_key = SigningKey::from_bytes(&[0x11; 32]);
		let pubkey = Address::new_from_array(signing_key.verifying_key().to_bytes());
		let valid_sig = signing_key.sign(b"hello").to_bytes();

		// Every compressed 8-torsion point from curve25519-dalek must be
		// detected as small-order and rejected for both pubkey and R.
		for point in &EIGHT_TORSION {
			let bytes = point.compress().to_bytes();
			assert!(
				is_small_order(&bytes),
				"missed small-order point: {bytes:02x?}"
			);

			let weak_addr = Address::new_from_array(bytes);
			assert!(!is_valid(&weak_addr, b"hello", &valid_sig));

			let mut weak_r_sig = valid_sig;
			weak_r_sig[..32].copy_from_slice(&bytes);
			assert!(!is_valid(&pubkey, b"hello", &weak_r_sig));
		}

		// Non-canonical negative zero variants of (0, 1) and (0, -1).
		let mut neg_id = [0_u8; 32];
		neg_id[0] = 0x01;
		neg_id[31] = 0x80;
		assert!(is_small_order(&neg_id));

		let mut neg_order2 = [0xff_u8; 32];
		neg_order2[0] = 0xec;
		assert!(is_small_order(&neg_order2));

		// Non-canonical y >= p = 2^255 - 19 (both sign bits).
		for sign_bit in [0x00_u8, 0x80_u8] {
			for low in [0xed_u8, 0xee, 0xff] {
				let mut non_canon = [0xff_u8; 32];
				non_canon[0] = low;
				non_canon[31] = 0x7f | sign_bit;
				assert!(!is_canonical_y(&non_canon));
				let addr = Address::new_from_array(non_canon);
				assert!(!is_valid(&addr, b"hello", &valid_sig));
				let mut bad_r_sig = valid_sig;
				bad_r_sig[..32].copy_from_slice(&non_canon);
				assert!(!is_valid(&pubkey, b"hello", &bad_r_sig));
			}

			// y = p - 1 is canonical (though order-2 small-order).
			let mut canon_max = [0xff_u8; 32];
			canon_max[0] = 0xec;
			canon_max[31] = 0x7f | sign_bit;
			assert!(is_canonical_y(&canon_max));

			// y with a non-0xff middle byte and low >= 0xed is canonical (test first and last middle index).
			for idx in [1_usize, 15, 30] {
				let mut canon_mid = [0xff_u8; 32];
				canon_mid[0] = 0xed;
				canon_mid[idx] = 0xfe;
				canon_mid[31] = 0x7f | sign_bit;
				assert!(is_canonical_y(&canon_mid));
			}

			// y with top byte < 0x7f and low >= 0xed is canonical.
			let mut canon_top = [0xff_u8; 32];
			canon_top[31] = 0x7e | sign_bit;
			assert!(is_canonical_y(&canon_top));
		}

		// Points sharing a torsion leading byte but differing in y_top or middle
		// bytes must NOT be classified as small-order.
		for point in &EIGHT_TORSION {
			let bytes = point.compress().to_bytes();
			let mut wrong_top = bytes;
			wrong_top[31] ^= 0x01;
			assert!(!is_small_order(&wrong_top));
			let mut wrong_mid = bytes;
			wrong_mid[1] ^= 0x01;
			assert!(!is_small_order(&wrong_mid));
		}

		// Non-canonical scalars s >= L (and canonical boundaries below L).
		let mut l_bytes = [0_u8; 32];
		for (idx, limb) in L_LIMBS.iter().enumerate() {
			l_bytes[idx * 4..(idx + 1) * 4].copy_from_slice(&limb.to_le_bytes());
		}
		assert!(!is_canonical_scalar(&l_bytes));

		let mut l_minus_1 = l_bytes;
		l_minus_1[0] -= 1;
		assert!(is_canonical_scalar(&l_minus_1));

		let mut l_plus_1 = l_bytes;
		l_plus_1[0] += 1;
		assert!(!is_canonical_scalar(&l_plus_1));

		for idx in [16_usize, 20, 30] {
			let mut l_high_nonzero = l_bytes;
			l_high_nonzero[idx] = 1;
			assert!(!is_canonical_scalar(&l_high_nonzero));
		}

		let mut top_below = [0xff_u8; 32];
		top_below[31] = 0x0f;
		assert!(is_canonical_scalar(&top_below));

		let mut top_too_large = [0_u8; 32];
		top_too_large[31] = 0x11;
		assert!(!is_canonical_scalar(&top_too_large));

		// Algebraic bypass attempts: each satisfies `s*B + k*(-A) == R` in curve
		// arithmetic so ONLY its dedicated strict guard can reject it.
		let basepoint = curve25519_dalek::constants::ED25519_BASEPOINT_POINT
			.compress()
			.to_bytes();
		let identity = EIGHT_TORSION[0].compress().to_bytes();
		let mut one_scalar = [0_u8; 32];
		one_scalar[0] = 1;

		// 1. Non-canonical pubkey y = 1 + p (decompresses to identity, not caught by `is_small_order`).
		let mut non_canon_id = [0xff_u8; 32];
		non_canon_id[0] = 0xee;
		non_canon_id[31] = 0x7f;
		assert!(!is_canonical_y(&non_canon_id));
		assert!(!is_small_order(&non_canon_id));
		let mut sig_base_one = [0_u8; 64];
		sig_base_one[..32].copy_from_slice(&basepoint);
		sig_base_one[32..].copy_from_slice(&one_scalar);
		assert!(!is_valid(
			&Address::new_from_array(non_canon_id),
			b"hello",
			&sig_base_one
		));

		// 2. Canonical small-order pubkey (identity): 1*B + k*(-0) == B.
		assert!(!is_valid(
			&Address::new_from_array(identity),
			b"hello",
			&sig_base_one
		));

		// 3. Canonical small-order R (identity) with prime-order pubkey B: k*B + k*(-B) == 0.
		let k_for_id =
			scalar_reduce_wide(&sha512::hashv_unchecked(&[&identity, &basepoint, b"hello"]));
		let mut sig_small_r = [0_u8; 64];
		sig_small_r[..32].copy_from_slice(&identity);
		sig_small_r[32..].copy_from_slice(&k_for_id);
		assert!(!is_valid(
			&Address::new_from_array(basepoint),
			b"hello",
			&sig_small_r
		));

		// 4. Malleated scalar `s + L` (same scalar mod L, so curve check passes without `is_canonical_scalar`).
		let mut s_limbs = [0_u32; 8];
		for (idx, chunk) in valid_sig[32..].chunks_exact(4).enumerate() {
			s_limbs[idx] = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
		}
		let s_plus_l = add_256(&s_limbs, &L_LIMBS);
		let mut malleated_sig = valid_sig;
		for (idx, limb) in s_plus_l.iter().enumerate() {
			malleated_sig[32 + idx * 4..32 + (idx + 1) * 4].copy_from_slice(&limb.to_le_bytes());
		}
		assert!(!is_canonical_scalar(
			malleated_sig[32..].try_into().unwrap_or(&[0; 32])
		));
		assert!(!is_valid(&pubkey, b"hello", &malleated_sig));
	}

	#[test]
	fn enforces_max_message_slices_bound() {
		assert_eq!(MAX_MESSAGE_SLICES, 14);
		let signing_key = SigningKey::from_bytes(&[0x77; 32]);
		let pubkey = Address::new_from_array(signing_key.verifying_key().to_bytes());
		let msg = [b'a'; MAX_MESSAGE_SLICES];
		let sig = signing_key.sign(&msg).to_bytes();

		let max_slices: [&[u8]; MAX_MESSAGE_SLICES] = [b"a"; MAX_MESSAGE_SLICES];
		assert_eq!(verify_slices(&pubkey, &max_slices, &sig), Ok(()));

		let too_many: [&[u8]; MAX_MESSAGE_SLICES + 1] = [b"a"; MAX_MESSAGE_SLICES + 1];
		assert_eq!(
			verify_slices(&pubkey, &too_many, &sig),
			Err(ProgramError::InvalidArgument)
		);
	}

	#[test]
	fn scalar_reduce_wide_matches_curve25519_dalek_on_edge_cases() {
		let mut cases: [[u8; 64]; 6] = [
			[0x00; 64], [0xff; 64], [0x00; 64], [0x00; 64], [0x00; 64], [0x00; 64],
		];
		// Exact L in low 32 bytes.
		for (idx, limb) in L_LIMBS.iter().enumerate() {
			cases[2][idx * 4..(idx + 1) * 4].copy_from_slice(&limb.to_le_bytes());
		}
		// 2^252.
		cases[3][31] = 0x10;
		// 2^256.
		cases[4][32] = 0x01;
		// High bit only (2^511).
		cases[5][63] = 0x80;

		for input in &cases {
			let expected = Scalar::from_bytes_mod_order_wide(input).to_bytes();
			assert_eq!(scalar_reduce_wide(input), expected);
		}
	}

	#[test]
	fn scalar_limb_helpers_handle_boundaries_and_borrows() {
		// Exact `cmp_256` equal, greater, and less across high and low limbs.
		assert_eq!(cmp_256(&L_LIMBS, &L_LIMBS), 0);
		let mut l_minus_1 = L_LIMBS;
		l_minus_1[0] -= 1;
		assert_eq!(cmp_256(&L_LIMBS, &l_minus_1), 1);
		assert_eq!(cmp_256(&l_minus_1, &L_LIMBS), -1);

		// `sub_256` exact equality in low limb must NOT propagate a borrow.
		let a = [5, 1, 0, 0, 0, 0, 0, 0];
		let b = [5, 0, 0, 0, 0, 0, 0, 0];
		assert_eq!(sub_256(&a, &b), [0, 1, 0, 0, 0, 0, 0, 0]);
		// `sub_256` underflow in low limb MUST propagate a borrow.
		let c = [4, 1, 0, 0, 0, 0, 0, 0];
		assert_eq!(sub_256(&c, &b), [u32::MAX, 0, 0, 0, 0, 0, 0, 0]);

		// `reduce_mod_l` exact boundary at `L`, `L - 1`, `L + 1`, and `2 * L - 1`.
		let mut exact_l = L_LIMBS;
		reduce_mod_l(&mut exact_l);
		assert_eq!(exact_l, [0; 8]);

		let mut below_l = l_minus_1;
		reduce_mod_l(&mut below_l);
		assert_eq!(below_l, l_minus_1);

		let mut above_l = L_LIMBS;
		above_l[0] += 1;
		reduce_mod_l(&mut above_l);
		assert_eq!(above_l, [1, 0, 0, 0, 0, 0, 0, 0]);

		let mut max_in_range = add_256(&L_LIMBS, &l_minus_1);
		reduce_mod_l(&mut max_in_range);
		assert_eq!(max_in_range, l_minus_1);
	}

	proptest! {
		#![proptest_config(ProptestConfig {
			cases: 128,
			max_shrink_iters: 16,
			..ProptestConfig::default()
		})]

		#[test]
		fn scalar_reduce_wide_agrees_with_curve25519_dalek(input in any::<[u8; 64]>()) {
			let expected = Scalar::from_bytes_mod_order_wide(&input).to_bytes();
			prop_assert_eq!(scalar_reduce_wide(&input), expected);
		}
	}

	proptest! {
		#![proptest_config(ProptestConfig {
			cases: 64,
			max_shrink_iters: 16,
			..ProptestConfig::default()
		})]

		#[test]
		fn verify_slices_agrees_with_ed25519_dalek_verify_strict(
			seed in any::<[u8; 32]>(),
			part_a in proptest::collection::vec(any::<u8>(), 0..64),
			part_b in proptest::collection::vec(any::<u8>(), 0..64),
		) {
			let signing_key = SigningKey::from_bytes(&seed);
			let verifying_key: VerifyingKey = signing_key.verifying_key();
			let pubkey = Address::new_from_array(verifying_key.to_bytes());
			let mut combined = part_a.clone();
			combined.extend_from_slice(&part_b);
			let signature = signing_key.sign(&combined);
			let sig_bytes = signature.to_bytes();

			prop_assert!(verifying_key.verify_strict(&combined, &signature).is_ok());
			prop_assert_eq!(
				verify_slices(&pubkey, &[part_a.as_slice(), part_b.as_slice()], &sig_bytes),
				Ok(())
			);
		}
	}

	fn make_batch(count: usize, message: &[u8]) -> (Vec<Address>, Vec<Signature>) {
		let mut pks = Vec::with_capacity(count);
		let mut sigs = Vec::with_capacity(count);
		for i in 0..count {
			let mut seed = [0_u8; 32];
			seed[0] = (i as u8).wrapping_add(1);
			seed[1] = (i as u8).wrapping_mul(37);
			seed[31] = 0xa5 ^ (i as u8);
			let sk = SigningKey::from_bytes(&seed);
			pks.push(Address::new_from_array(sk.verifying_key().to_bytes()));
			sigs.push(sk.sign(message).to_bytes());
		}
		(pks, sigs)
	}

	#[test]
	fn verify_batch_same_message_accepts_all_chunk_boundaries() {
		let message = b"pina:multisig:batch-test:v1";
		let slices: [&[u8]; 3] = [b"pina:", b"multisig:", b"batch-test:v1"];

		for count in [0, 1, 3, 4, 5, 16, 17] {
			let (pks, sigs) = make_batch(count, message);
			let pk_refs: Vec<&Address> = pks.iter().collect();
			let sig_refs: Vec<&Signature> = sigs.iter().collect();

			assert_eq!(
				verify_batch_same_message(&pk_refs, message, &sig_refs),
				Ok(()),
				"count={count}"
			);
			if count == 4 {
				assert!(is_valid_batch_same_message(&pk_refs, message, &sig_refs));
				assert_eq!(
					verify_batch_same_message_slices(&pk_refs, &slices, &sig_refs),
					Ok(()),
					"slices count={count}"
				);
			}
		}
	}

	#[test]
	fn verify_batch_same_message_rejects_mismatched_lengths_and_slice_overflow() {
		let exact_slices: [&[u8]; MAX_MESSAGE_SLICES] = [b"x"; MAX_MESSAGE_SLICES];
		let message = [b'x'; MAX_MESSAGE_SLICES];
		let (pks, sigs) = make_batch(4, &message);
		let pk_refs: Vec<&Address> = pks.iter().collect();
		let sig_refs: Vec<&Signature> = sigs.iter().collect();

		// Exact `MAX_MESSAGE_SLICES` boundary must succeed; `MAX_MESSAGE_SLICES + 1` must fail.
		assert_eq!(
			verify_batch_same_message_slices(&pk_refs, &exact_slices, &sig_refs),
			Ok(())
		);
		assert_eq!(
			verify_batch_same_message(&pk_refs[..3], &message, &sig_refs),
			Err(ProgramError::InvalidArgument)
		);
		assert_eq!(
			verify_batch_same_message(&pk_refs, &message, &sig_refs[..3]),
			Err(ProgramError::InvalidArgument)
		);

		let too_many_slices: [&[u8]; MAX_MESSAGE_SLICES + 1] = [b"x"; MAX_MESSAGE_SLICES + 1];
		assert_eq!(
			verify_batch_same_message_slices(&pk_refs, &too_many_slices, &sig_refs),
			Err(ProgramError::InvalidArgument)
		);
	}

	#[test]
	fn verify_batch_same_message_rejects_single_tampered_entry_across_chunks() {
		let message = b"tamper-batch";
		// Covers sequential path (`2`), batch path (`4`), and second-chunk rollover (`17 = 16 + 1`).
		for count in [2, 4, 17] {
			let (pks, sigs) = make_batch(count, message);
			let pk_refs: Vec<&Address> = pks.iter().collect();
			for bad_idx in [0, count - 1] {
				let mut bad_sigs = sigs.clone();
				bad_sigs[bad_idx][0] ^= 0x01;
				let sig_refs: Vec<&Signature> = bad_sigs.iter().collect();
				assert!(
					!is_valid_batch_same_message(&pk_refs, message, &sig_refs),
					"tampered R at {bad_idx} in batch of {count} must fail"
				);

				let mut bad_s = sigs.clone();
				bad_s[bad_idx][32] ^= 0x01;
				let sig_refs_s: Vec<&Signature> = bad_s.iter().collect();
				assert!(
					!is_valid_batch_same_message(&pk_refs, message, &sig_refs_s),
					"tampered s at {bad_idx} in batch of {count} must fail"
				);
			}
		}
	}

	#[test]
	fn verify_batch_rejects_cancelling_scalar_forgeries_across_all_weight_blocks() {
		// Forging `s_a' = s_a + 1` and `s_b' = s_b - 1` keeps `k_a, k_b` unchanged
		// and makes the unweighted error sum to `(+1 - 1) * B == O`. Distinct
		// Fiat-Shamir weights across slots 0..16 MUST reject every pair.
		let message = b"cancelling-forgery";
		let (pks, sigs) = make_batch(16, message);
		let pk_refs: Vec<&Address> = pks.iter().collect();
		let one = Scalar::ONE;

		for (idx_a, idx_b) in [(0, 1), (1, 5), (4, 8), (11, 15)] {
			let mut forged = sigs.clone();
			let mut sa = [0_u8; 32];
			let mut sb = [0_u8; 32];
			sa.copy_from_slice(&forged[idx_a][32..]);
			sb.copy_from_slice(&forged[idx_b][32..]);
			let sa_forged = (Scalar::from_bytes_mod_order(sa) + one).to_bytes();
			let sb_forged = (Scalar::from_bytes_mod_order(sb) - one).to_bytes();
			forged[idx_a][32..].copy_from_slice(&sa_forged);
			forged[idx_b][32..].copy_from_slice(&sb_forged);

			let sig_refs: Vec<&Signature> = forged.iter().collect();
			assert!(
				!is_valid_batch_same_message(&pk_refs, message, &sig_refs),
				"cancelling forgery on ({idx_a}, {idx_b}) must be rejected"
			);
		}
	}

	#[test]
	fn verify_batch_rejects_torsion_non_canonical_and_non_curve_inputs() {
		let message = b"strict-batch-inputs";
		let (pks, sigs) = make_batch(4, message);

		// Small-order pubkey and small-order R.
		for point in &EIGHT_TORSION {
			let bytes = point.compress().to_bytes();

			let mut bad_pks = pks.clone();
			bad_pks[1] = Address::new_from_array(bytes);
			let pk_refs: Vec<&Address> = bad_pks.iter().collect();
			let sig_refs: Vec<&Signature> = sigs.iter().collect();
			assert!(!is_valid_batch_same_message(&pk_refs, message, &sig_refs));

			let mut bad_sigs = sigs.clone();
			bad_sigs[1][..32].copy_from_slice(&bytes);
			let pk_refs_ok: Vec<&Address> = pks.iter().collect();
			let sig_refs_bad: Vec<&Signature> = bad_sigs.iter().collect();
			assert!(!is_valid_batch_same_message(
				&pk_refs_ok,
				message,
				&sig_refs_bad
			));
		}

		// Non-canonical y == p = 2^255 - 19 for pubkey and R.
		let mut non_canonical_y = [0xff_u8; 32];
		non_canonical_y[0] = 0xed;
		non_canonical_y[31] = 0x7f;

		let mut bad_pks = pks.clone();
		bad_pks[2] = Address::new_from_array(non_canonical_y);
		let pk_refs: Vec<&Address> = bad_pks.iter().collect();
		let sig_refs: Vec<&Signature> = sigs.iter().collect();
		assert!(!is_valid_batch_same_message(&pk_refs, message, &sig_refs));

		let mut bad_sigs = sigs.clone();
		bad_sigs[2][..32].copy_from_slice(&non_canonical_y);
		let pk_refs_ok: Vec<&Address> = pks.iter().collect();
		let sig_refs_bad: Vec<&Signature> = bad_sigs.iter().collect();
		assert!(!is_valid_batch_same_message(
			&pk_refs_ok,
			message,
			&sig_refs_bad
		));

		// Non-canonical scalar s == L.
		let mut exact_l = [0_u8; 32];
		for (i, &limb) in L_LIMBS.iter().enumerate() {
			exact_l[i * 4..i * 4 + 4].copy_from_slice(&limb.to_le_bytes());
		}
		let mut bad_s = sigs.clone();
		bad_s[1][32..].copy_from_slice(&exact_l);
		let sig_refs_l: Vec<&Signature> = bad_s.iter().collect();
		assert!(!is_valid_batch_same_message(
			&pk_refs_ok,
			message,
			&sig_refs_l
		));

		// Canonical, non-small-order point not on the curve (y = 2) for both A and R.
		let mut off_curve = [0_u8; 32];
		off_curve[0] = 2;
		let mut bad_pks_curve = pks.clone();
		bad_pks_curve[0] = Address::new_from_array(off_curve);
		let pk_refs_curve: Vec<&Address> = bad_pks_curve.iter().collect();
		assert!(!is_valid_batch_same_message(
			&pk_refs_curve,
			message,
			&sig_refs
		));

		let mut bad_sigs_curve = sigs.clone();
		bad_sigs_curve[0][..32].copy_from_slice(&off_curve);
		let sig_refs_curve: Vec<&Signature> = bad_sigs_curve.iter().collect();
		assert!(!is_valid_batch_same_message(
			&pk_refs_ok,
			message,
			&sig_refs_curve
		));
	}

	#[test]
	fn batch_transcript_weights_and_mul_add_cover_all_boundaries() {
		assert!(!should_use_batch_msm(0));
		assert!(!should_use_batch_msm(1));
		assert!(!should_use_batch_msm(MIN_BATCH_MSM_SIZE - 1));
		assert!(should_use_batch_msm(MIN_BATCH_MSM_SIZE));
		assert!(should_use_batch_msm(MIN_BATCH_MSM_SIZE + 1));
		assert!(should_use_batch_msm(MAX_BATCH_MSM_SIZE));

		// `sub_mod_l` boundary when `pos == neg` must return 0 (not `L`).
		let sample_limbs = [1, 2, 3, 4, 5, 6, 7, 0];
		assert_eq!(sub_mod_l(&sample_limbs, &sample_limbs), [0_u32; 8]);

		// `next_batch_weight` refreshes `z_block` with tag `index >> 2` only on
		// multiples of 4 (`4, 8, 12`) and always forces LSB to 1 whether the
		// underlying byte is even or odd.
		let mut seed = [0_u8; sha512::HASH_BYTES];
		for (i, byte) in seed.iter_mut().enumerate() {
			*byte = i as u8;
		}
		// Slot 1 starts at byte 16 (even: 0x10), slot 2 at byte 32 (even: 0x20),
		// slot 3 at byte 48 (even: 0x30) — make slot 2 odd to test both parities.
		seed[32] = 0x21;
		let mut z_block = seed;
		for index in 1..MAX_BATCH_MSM_SIZE {
			let expected_block = if index & 3 == 0 {
				sha512::hashv_unchecked(&[&seed, &[(index >> 2) as u8]])
			} else {
				z_block
			};
			let got = next_batch_weight(&seed, &mut z_block, index);
			assert_eq!(z_block, expected_block, "z_block mismatch at index={index}");
			let mut expected_weight = expected_block.as_chunks::<16>().0[index & 3];
			expected_weight[0] |= 1;
			assert_eq!(got, expected_weight, "weight mismatch at index={index}");
			assert_eq!(got[0] & 1, 1);
		}

		let message = b"transcript-sensitivity";
		let (pks, sigs) = make_batch(16, message);
		let pk_refs: Vec<&Address> = pks.iter().collect();
		let sig_refs: Vec<&Signature> = sigs.iter().collect();
		let base_seed = batch_transcript_seed(&pk_refs, &[message], &sig_refs);

		// Changing message or any pubkey/signature across all 3 transcript blocks
		// (0..7, 7..14, 14..16) must change the transcript seed.
		assert_ne!(
			base_seed,
			batch_transcript_seed(&pk_refs, &[b"transcript-sensitivitz"], &sig_refs)
		);
		for idx in [0, 6, 7, 13, 14, 15] {
			let mut alt_pks = pks.clone();
			let mut bytes = *alt_pks[idx].as_array();
			bytes[0] ^= 1;
			alt_pks[idx] = Address::new_from_array(bytes);
			let alt_pk_refs: Vec<&Address> = alt_pks.iter().collect();
			assert_ne!(
				base_seed,
				batch_transcript_seed(&alt_pk_refs, &[message], &sig_refs)
			);

			let mut alt_sigs = sigs.clone();
			alt_sigs[idx][63] ^= 1;
			let alt_sig_refs: Vec<&Signature> = alt_sigs.iter().collect();
			assert_ne!(
				base_seed,
				batch_transcript_seed(&pk_refs, &[message], &alt_sig_refs)
			);
		}

		// Carry-propagation stress test for `mul_add_u128_u256` and `reduce_limbs_13`.
		let mut acc = [
			u32::MAX,
			u32::MAX,
			u32::MAX,
			u32::MAX,
			u32::MAX,
			u32::MAX,
			u32::MAX,
			u32::MAX,
			u32::MAX,
			u32::MAX,
			u32::MAX,
			u32::MAX,
			0,
		];
		let z = [u32::MAX; 4];
		let x = [u32::MAX; 8];
		mul_add_u128_u256(&mut acc, &z, &x);
		// Verify carry cascaded all the way into limb 12.
		assert!(acc[12] > 0);
		let _ = reduce_limbs_13(&acc);

		// Compare `mul_add_u128_u256` + `reduce_limbs_13` against `curve25519_dalek::Scalar`.
		let mut acc2 = [0_u32; 13];
		let z1 = [0x1122_3345, 0x5566_7788, 0x99aa_bbcc, 0xddee_ff01];
		let x1 = [0x37_u8; 32];
		let z2 = [0xfedc_ba99, 0x7654_3210, 0x0123_4567, 0x89ab_cdef];
		let x2 = [0x91_u8; 32];
		mul_add_u128_u256(&mut acc2, &z1, &bytes_to_limbs(&x1));
		mul_add_u128_u256(&mut acc2, &z2, &bytes_to_limbs(&x2));

		let to_scalar_u128 = |limbs: [u32; 4]| -> Scalar {
			let mut bytes = [0_u8; 32];
			for (dst, &limb) in bytes[..16].as_chunks_mut::<4>().0.iter_mut().zip(&limbs) {
				*dst = limb.to_le_bytes();
			}
			Scalar::from_bytes_mod_order(bytes)
		};
		let expected = (to_scalar_u128(z1) * Scalar::from_bytes_mod_order(x1)
			+ to_scalar_u128(z2) * Scalar::from_bytes_mod_order(x2))
		.to_bytes();
		assert_eq!(reduce_limbs_13(&acc2), expected);
	}

	#[test]
	fn batch_verification_applies_cofactored_policy_consistently_across_batch_sizes() {
		use curve25519_dalek::constants::ED25519_BASEPOINT_POINT;
		use curve25519_dalek::edwards::CompressedEdwardsY;
		use curve25519_dalek::traits::IsIdentity as _;

		let message = b"consistent-cofactored-policy";
		let secret = Scalar::from(42_u64);
		let pubkey_bytes = (secret * ED25519_BASEPOINT_POINT).compress().to_bytes();
		let pubkey = Address::new_from_array(pubkey_bytes);

		let nonce = Scalar::from(99_u64);
		let torsion = EIGHT_TORSION[4];
		assert!(!torsion.is_identity());
		let r_torsion = (nonce * ED25519_BASEPOINT_POINT + torsion)
			.compress()
			.to_bytes();
		let k_bytes = signature_challenge(&pubkey_bytes, &r_torsion, &[message]);
		let s_bytes = (nonce + Scalar::from_bytes_mod_order(k_bytes) * secret).to_bytes();

		let mut torsion_sig = [0_u8; SIGNATURE_BYTES];
		torsion_sig[..32].copy_from_slice(&r_torsion);
		torsion_sig[32..].copy_from_slice(&s_bytes);

		// Strict single-signature verification rejects nonzero torsion residuals.
		assert!(!is_valid(&pubkey, message, &torsion_sig));

		// Batch verification applies the same cofactored policy at every batch size
		// (both `< 4` sequential chunks and `>= 4` combined MSM chunks, including
		// multi-chunk remainders).
		let (base_pks, base_sigs) = make_batch(16, message);
		for size in [1_usize, 3, 4] {
			let mut pks: Vec<&Address> = Vec::with_capacity(size);
			let mut sigs: Vec<&Signature> = Vec::with_capacity(size);
			pks.push(&pubkey);
			sigs.push(&torsion_sig);
			for idx in 0..(size - 1) {
				pks.push(&base_pks[idx]);
				sigs.push(&base_sigs[idx]);
			}
			assert!(
				is_valid_batch_same_message(&pks, message, &sigs),
				"batch size {size} must consistently accept cofactored signature"
			);
		}

		// Multi-chunk batch (16 + 1) accepts the torsion-residual signature in the
		// trailing single-signature chunk as well.
		let mut pks_17: Vec<&Address> = base_pks.iter().collect();
		let mut sigs_17: Vec<&Signature> = base_sigs.iter().collect();
		pks_17.push(&pubkey);
		sigs_17.push(&torsion_sig);
		assert!(is_valid_batch_same_message(&pks_17, message, &sigs_17));

		// `y = 2` is canonical and not small-order, yet fails curve decompression;
		// exercise every rejection branch of `is_valid_slices_cofactored`.
		let mut off_curve = [0_u8; 32];
		off_curve[0] = 2;
		assert!(is_canonical_y(&off_curve));
		assert!(!is_small_order(&off_curve));
		assert!(CompressedEdwardsY(off_curve).decompress().is_none());

		let off_curve_pk = Address::new_from_array(off_curve);
		assert!(!is_valid_batch_same_message(
			&[&off_curve_pk],
			message,
			&[&torsion_sig]
		));

		let mut off_curve_r_sig = torsion_sig;
		off_curve_r_sig[..32].copy_from_slice(&off_curve);
		assert!(!is_valid_batch_same_message(
			&[&pubkey],
			message,
			&[&off_curve_r_sig]
		));

		let mut bad_s_sig = torsion_sig;
		bad_s_sig[32] ^= 1;
		assert!(!is_valid_batch_same_message(
			&[&pubkey],
			message,
			&[&bad_s_sig]
		));

		let small_order_pk = Address::new_from_array(EIGHT_TORSION[0].compress().to_bytes());
		assert!(!is_valid_batch_same_message(
			&[&small_order_pk],
			message,
			&[&torsion_sig]
		));
	}
}
