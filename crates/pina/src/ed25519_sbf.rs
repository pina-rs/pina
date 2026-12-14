//! SBF-only Curve25519 Edwards multiscalar multiplication syscall wrapper for
//! in-program Ed25519 verification.
//!
//! Compiled exclusively on `any(target_os = "solana", target_arch = "bpf")`
//! where `sol_curve_multiscalar_mul` is available. Verified end-to-end by the
//! Surfpool real-runtime SBF test suites.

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
	let points = [crate::ed25519::ED25519_BASEPOINT, neg_a];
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

/// Evaluate `sum_i scalars[i] * points[i]` using a single
/// `sol_curve_multiscalar_mul` syscall and return whether the resulting
/// Edwards25519 point is in the 8-torsion subgroup (`8 * P == O`).
#[inline(never)]
#[allow(unsafe_code)]
pub(crate) fn verify_batch_curve_equation(scalars: &[[u8; 32]], points: &[[u8; 32]]) -> bool {
	debug_assert_eq!(scalars.len(), points.len());
	let mut result = core::mem::MaybeUninit::<[u8; 32]>::uninit();

	// SAFETY: `scalars` and `points` have identical length `scalars.len()` of
	// contiguous 32-byte entries, and `sol_curve_multiscalar_mul` writes all
	// 32 bytes of `result` whenever it returns 0.
	unsafe {
		let status = pinocchio::syscalls::sol_curve_multiscalar_mul(
			CURVE25519_EDWARDS,
			scalars.as_ptr().cast::<u8>(),
			points.as_ptr().cast::<u8>(),
			scalars.len() as u64,
			result.as_mut_ptr().cast::<u8>(),
		);
		status == 0 && crate::ed25519::is_small_order(result.assume_init_ref())
	}
}
