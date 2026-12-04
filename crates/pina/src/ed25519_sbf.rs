//! SBF-only Curve25519 Edwards multiscalar multiplication syscall wrapper for
//! in-program Ed25519 verification.
//!
//! Compiled exclusively on `any(target_os = "solana", target_arch = "bpf")`
//! where `sol_curve_multiscalar_mul` is available. Verified end-to-end by the
//! Surfpool real-runtime SBF test suites.

/// Compressed RFC 8032 Ed25519 basepoint `B` (`y = 4/5 mod p`, even `x`).
const ED25519_BASEPOINT: [u8; 32] = [
	0x58, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66,
	0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66,
];

/// Curve ID for Edwards25519 in `sol_curve_multiscalar_mul`.
const CURVE25519_EDWARDS: u64 = 0;

/// Check `s * B + k * (-A) == R` using `sol_curve_multiscalar_mul` on SBF.
///
/// Because small-order points (including `(0, 1)` and `(0, -1)`, the only
/// points with `x == 0`) were already rejected for `pubkey`, negating `A` is
/// exact via flipping the sign bit (`pubkey[31] ^ 0x80`).
#[inline(never)]
#[allow(unsafe_code)]
pub(crate) fn verify_curve_equation(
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
