//! SBF-only Curve25519 Edwards multiscalar multiplication syscall wrapper for
//! in-program Ed25519 verification.
//!
//! Compiled exclusively on `any(target_os = "solana", target_arch = "bpf")`
//! where `sol_curve_multiscalar_mul` is available. Verified end-to-end by the
//! Surfpool real-runtime SBF test suites.

/// Curve ID for Edwards25519 in `sol_curve_multiscalar_mul`.
const CURVE25519_EDWARDS: u64 = 0;

/// Evaluate `sum_i scalars[i] * points[i]` using a single
/// `sol_curve_multiscalar_mul` syscall, enforcing matching slice lengths in all
/// build profiles and checking the syscall status before reading the output.
#[inline(never)]
#[allow(unsafe_code)]
fn edwards_multiscalar_mul(scalars: &[[u8; 32]], points: &[[u8; 32]]) -> Option<[u8; 32]> {
	if scalars.len() != points.len() {
		return None;
	}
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
		(status == 0).then(|| result.assume_init())
	}
}

/// Compute `s * B + k * (-A)` using `sol_curve_multiscalar_mul` on SBF.
///
/// Because small-order points (including `(0, 1)` and `(0, -1)`, the only
/// points with `x == 0`) were already rejected for `pubkey`, negating `A` is
/// exact via flipping the sign bit (`pubkey[31] ^ 0x80`).
#[inline(always)]
fn expected_r_point(pubkey: &[u8; 32], s_bytes: &[u8; 32], k_bytes: &[u8; 32]) -> Option<[u8; 32]> {
	let mut neg_a = *pubkey;
	neg_a[31] ^= 0x80;

	let scalars = [*s_bytes, *k_bytes];
	let points = [crate::ed25519::ED25519_BASEPOINT, neg_a];
	edwards_multiscalar_mul(&scalars, &points)
}

/// Check exact `s * B + k * (-A) == R` using `sol_curve_multiscalar_mul` on SBF.
#[inline(never)]
pub(crate) fn verify_curve_equation(
	pubkey: &[u8; 32],
	r_bytes: &[u8; 32],
	s_bytes: &[u8; 32],
	k_bytes: &[u8; 32],
) -> bool {
	expected_r_point(pubkey, s_bytes, k_bytes).is_some_and(|expected_r| expected_r == *r_bytes)
}

/// Cold fallback checking `8 * (expected_r - R) == O` when `expected_r != R`.
///
/// Because small-order points were already rejected for `r_bytes`, negating `R`
/// via flipping the sign bit (`r_bytes[31] ^ 0x80`) is exact.
#[cold]
#[inline(never)]
fn is_cofactored_difference_small_order(expected_r: &[u8; 32], r_bytes: &[u8; 32]) -> bool {
	let mut neg_r = *r_bytes;
	neg_r[31] ^= 0x80;

	let mut one = [0_u8; 32];
	one[0] = 1;
	let scalars = [one, one];
	let points = [*expected_r, neg_r];
	edwards_multiscalar_mul(&scalars, &points)
		.is_some_and(|diff| crate::ed25519::is_small_order(&diff))
}

/// Check cofactored `8 * (s * B + k * (-A) - R) == O` on SBF.
///
/// Honest prime-order signatures hit the fast exact equality check
/// (`expected_r == *r_bytes`) with zero extra syscalls; only non-exact
/// residuals invoke the cold torsion difference check so batch verification
/// enforces the same cofactored policy at every batch size.
#[inline(never)]
pub(crate) fn verify_curve_equation_cofactored(
	pubkey: &[u8; 32],
	r_bytes: &[u8; 32],
	s_bytes: &[u8; 32],
	k_bytes: &[u8; 32],
) -> bool {
	let Some(expected_r) = expected_r_point(pubkey, s_bytes, k_bytes) else {
		return false;
	};
	expected_r == *r_bytes || is_cofactored_difference_small_order(&expected_r, r_bytes)
}

/// Evaluate `sum_i scalars[i] * points[i]` using a single
/// `sol_curve_multiscalar_mul` syscall and return whether the resulting
/// Edwards25519 point is in the 8-torsion subgroup (`8 * P == O`).
#[inline(never)]
pub(crate) fn verify_batch_curve_equation(scalars: &[[u8; 32]], points: &[[u8; 32]]) -> bool {
	edwards_multiscalar_mul(scalars, points)
		.is_some_and(|result| crate::ed25519::is_small_order(&result))
}
