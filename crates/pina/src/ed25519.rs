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

/// Compressed RFC 8032 Ed25519 basepoint `B` (`y = 4/5 mod p`, even `x`).
#[cfg(any(target_os = "solana", target_arch = "bpf"))]
const ED25519_BASEPOINT: [u8; 32] = [
	0x58, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66,
	0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66,
];

/// Curve ID for Edwards25519 in `sol_curve_multiscalar_mul`.
#[cfg(any(target_os = "solana", target_arch = "bpf"))]
const CURVE25519_EDWARDS: u64 = 0;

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
	let mut r_bytes = [0_u8; 32];
	let mut s_bytes = [0_u8; 32];
	r_bytes.copy_from_slice(&signature[..32]);
	s_bytes.copy_from_slice(&signature[32..]);

	if !is_canonical_y(pubkey_bytes)
		|| is_small_order(pubkey_bytes)
		|| !is_canonical_y(&r_bytes)
		|| is_small_order(&r_bytes)
		|| !is_canonical_scalar(&s_bytes)
	{
		return false;
	}

	let mut hash_inputs: [&[u8]; sha512::MAX_HASH_SLICES] = [&[]; sha512::MAX_HASH_SLICES];
	hash_inputs[0] = &r_bytes;
	hash_inputs[1] = pubkey_bytes;
	let mut index = 0;
	while index < messages.len() {
		hash_inputs[2 + index] = messages[index];
		index += 1;
	}

	let digest = sha512::hashv_unchecked(&hash_inputs[..2 + messages.len()]);
	let k_bytes = scalar_reduce_wide(&digest);

	verify_curve_equation(pubkey_bytes, &r_bytes, &s_bytes, &k_bytes)
}

/// Return whether the compressed Edwards point's `y` coordinate is strictly
/// canonical (`y < p = 2^255 - 19`).
fn is_canonical_y(point: &[u8; 32]) -> bool {
	if (point[31] & 0x7f) != 0x7f || point[0] < 0xed {
		return true;
	}

	let mut index = 1;
	while index < 31 {
		if point[index] != 0xff {
			return true;
		}
		index += 1;
	}

	false
}

/// Return whether `point` matches any of Ed25519's 8 small-order torsion
/// points (regardless of sign bit, which also catches non-canonical negative
/// zero encodings of `(0, 1)` and `(0, -1)`).
fn is_small_order(point: &[u8; 32]) -> bool {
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
	let mut index = 0;
	while index < bytes.len() {
		if bytes[index] != expected {
			return false;
		}
		index += 1;
	}
	true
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

/// Reduce a 512-bit little-endian integer modulo the Ed25519 subgroup order
/// `L = 2^252 + c` using three native 64-bit folds (`2^252 == -c mod L`).
///
/// Uses only 32-bit limbs with 64-bit products (zero `u128` software
/// multiplication on SBF, zero heap allocation, zero `unsafe`).
fn scalar_reduce_wide(wide: &[u8; 64]) -> [u8; 32] {
	let mut w = [0_u32; 16];
	let mut i = 0;
	while i < 16 {
		let off = i * 4;
		w[i] = u32::from_le_bytes([wide[off], wide[off + 1], wide[off + 2], wide[off + 3]]);
		i += 1;
	}

	// Split X = x0 + 2^252 * x1, with x0 < 2^252 and x1 < 2^260.
	let x0 = [w[0], w[1], w[2], w[3], w[4], w[5], w[6], w[7] & LIMB7_MASK];
	let mut x1 = [0_u32; 9];
	let mut j = 0;
	while j < 8 {
		x1[j] = (w[7 + j] >> 28) | (w[8 + j] << 4);
		j += 1;
	}
	x1[8] = w[15] >> 28;

	// Fold 1: p1 = x1 * c < 2^385; split p1 = y0 + 2^252 * y1 (y1 < 2^133).
	let p1 = mul_by_c::<9, 13>(&x1);
	let y0 = [
		p1[0],
		p1[1],
		p1[2],
		p1[3],
		p1[4],
		p1[5],
		p1[6],
		p1[7] & LIMB7_MASK,
	];
	let mut y1 = [0_u32; 5];
	let mut k = 0;
	while k < 5 {
		y1[k] = (p1[7 + k] >> 28) | (p1[8 + k] << 4);
		k += 1;
	}

	// Fold 2: p2 = y1 * c < 2^258; split p2 = z0 + 2^252 * z1 (z1 < 64).
	let p2 = mul_by_c::<5, 9>(&y1);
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
	let z1 = (p2[7] >> 28) | (p2[8] << 4);

	// Fold 3: p3 = z1 * c < 2^131 < L.
	let p3_short = mul_by_c::<1, 5>(&[z1]);
	let p3 = [
		p3_short[0],
		p3_short[1],
		p3_short[2],
		p3_short[3],
		p3_short[4],
		0,
		0,
		0,
	];

	// X == (x0 + z0) - (y0 + p3) (mod L).
	// Both sums are < 2^253, so they fit in 8 u32 limbs without overflow.
	let mut pos = add_256(&x0, &z0);
	let mut neg = add_256(&y0, &p3);

	reduce_mod_l(&mut pos);
	reduce_mod_l(&mut neg);

	// Both `pos` and `neg` are now in `[0, L)`.
	let reduced = if cmp_256(&pos, &neg) >= 0 {
		sub_256(&pos, &neg)
	} else {
		let lifted = add_256(&pos, &L_LIMBS);
		sub_256(&lifted, &neg)
	};

	let mut out = [0_u8; 32];
	let mut limb = 0;
	while limb < 8 {
		let bytes = reduced[limb].to_le_bytes();
		let off = limb * 4;
		out[off] = bytes[0];
		out[off + 1] = bytes[1];
		out[off + 2] = bytes[2];
		out[off + 3] = bytes[3];
		limb += 1;
	}
	out
}

/// Multiply an `N`-limb little-endian integer by `L_LOW_LIMBS` (4 limbs) into
/// an `OUT`-limb buffer (`OUT == N + 4`).
#[allow(clippy::cast_possible_truncation)]
fn mul_by_c<const N: usize, const OUT: usize>(a: &[u32; N]) -> [u32; OUT] {
	let mut out = [0_u32; OUT];
	let mut i = 0;
	while i < N {
		let ai = u64::from(a[i]);
		let mut carry = 0_u64;
		let mut j = 0;
		while j < 4 {
			let product = ai * u64::from(L_LOW_LIMBS[j]) + u64::from(out[i + j]) + carry;
			out[i + j] = product as u32;
			carry = product >> 32;
			j += 1;
		}
		out[i + 4] = carry as u32;
		i += 1;
	}
	out
}

#[allow(clippy::cast_possible_truncation)]
fn add_256(a: &[u32; 8], b: &[u32; 8]) -> [u32; 8] {
	let mut out = [0_u32; 8];
	let mut carry = 0_u64;
	let mut i = 0;
	while i < 8 {
		let sum = u64::from(a[i]) + u64::from(b[i]) + carry;
		out[i] = sum as u32;
		carry = sum >> 32;
		i += 1;
	}
	out
}

#[allow(clippy::cast_possible_truncation)]
fn sub_256(a: &[u32; 8], b: &[u32; 8]) -> [u32; 8] {
	let mut out = [0_u32; 8];
	let mut borrow = 0_u64;
	let mut i = 0;
	while i < 8 {
		let lhs = u64::from(a[i]);
		let rhs = u64::from(b[i]) + borrow;
		let (diff, next_borrow) = if lhs >= rhs {
			(lhs - rhs, 0_u64)
		} else {
			((1_u64 << 32) + lhs - rhs, 1_u64)
		};
		out[i] = diff as u32;
		borrow = next_borrow;
		i += 1;
	}
	out
}

fn cmp_256(a: &[u32; 8], b: &[u32; 8]) -> i8 {
	let mut i = 8;
	while i > 0 {
		i -= 1;
		if a[i] > b[i] {
			return 1;
		}
		if a[i] < b[i] {
			return -1;
		}
	}
	0
}

fn reduce_mod_l(value: &mut [u32; 8]) {
	while cmp_256(value, &L_LIMBS) >= 0 {
		*value = sub_256(value, &L_LIMBS);
	}
}

/// Check `s * B + k * (-A) == R` using `sol_curve_multiscalar_mul` on SBF.
///
/// Because small-order points (including `(0, 1)` and `(0, -1)`, the only
/// points with `x == 0`) were already rejected for `pubkey`, negating `A` is
/// exact via flipping the sign bit (`pubkey[31] ^ 0x80`).
#[cfg(any(target_os = "solana", target_arch = "bpf"))]
#[allow(unsafe_code)]
fn verify_curve_equation(
	pubkey: &[u8; 32],
	r_bytes: &[u8; 32],
	s_bytes: &[u8; 32],
	k_bytes: &[u8; 32],
) -> bool {
	let mut neg_a = *pubkey;
	neg_a[31] ^= 0x80;

	let scalars = [*s_bytes, *k_bytes];
	let points = [ED25519_BASEPOINT, neg_a];
	let mut expected_r = core::mem::MaybeUninit::<[u8; 32]>::uninit();

	// SAFETY: `scalars` and `points` each hold 2 contiguous 32-byte entries
	// (64 bytes each), and `sol_curve_multiscalar_mul` writes all 32 bytes of
	// `expected_r` whenever it returns 0.
	unsafe {
		let status = pinocchio::syscalls::sol_curve_multiscalar_mul(
			CURVE25519_EDWARDS,
			scalars.as_ptr().cast::<u8>(),
			points.as_ptr().cast::<u8>(),
			2,
			expected_r.as_mut_ptr().cast::<u8>(),
		);
		status == 0 && expected_r.assume_init_ref() == r_bytes
	}
}

/// Host implementation of `s * B + k * (-A) == R` using `curve25519-dalek`.
#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
fn verify_curve_equation(
	pubkey: &[u8; 32],
	r_bytes: &[u8; 32],
	s_bytes: &[u8; 32],
	k_bytes: &[u8; 32],
) -> bool {
	use curve25519_dalek::edwards::CompressedEdwardsY;
	use curve25519_dalek::edwards::EdwardsPoint;
	use curve25519_dalek::scalar::Scalar;

	let Some(a_point) = CompressedEdwardsY(*pubkey).decompress() else {
		return false;
	};
	let neg_a = -a_point;
	let k = Scalar::from_bytes_mod_order(*k_bytes);
	let s = Scalar::from_bytes_mod_order(*s_bytes);
	let expected_r = EdwardsPoint::vartime_double_scalar_mul_basepoint(&k, &neg_a, &s);

	expected_r.compress().to_bytes() == *r_bytes
}

#[cfg(test)]
mod tests {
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

			// y with a non-0xff middle byte and low >= 0xed is canonical.
			let mut canon_mid = [0xff_u8; 32];
			canon_mid[0] = 0xff;
			canon_mid[15] = 0xfe;
			canon_mid[31] = 0x7f | sign_bit;
			assert!(is_canonical_y(&canon_mid));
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

		let mut l_high_nonzero = l_bytes;
		l_high_nonzero[20] = 1;
		assert!(!is_canonical_scalar(&l_high_nonzero));

		let mut top_too_large = [0_u8; 32];
		top_too_large[31] = 0x11;
		assert!(!is_canonical_scalar(&top_too_large));

		let mut malleated_sig = valid_sig;
		malleated_sig[32..].copy_from_slice(&l_bytes);
		assert!(!is_valid(&pubkey, b"hello", &malleated_sig));
	}

	#[test]
	fn enforces_max_message_slices_bound() {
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

	proptest! {
		#![proptest_config(ProptestConfig::with_cases(512))]

		#[test]
		fn scalar_reduce_wide_agrees_with_curve25519_dalek(input in any::<[u8; 64]>()) {
			let expected = Scalar::from_bytes_mod_order_wide(&input).to_bytes();
			prop_assert_eq!(scalar_reduce_wide(&input), expected);
		}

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
}
