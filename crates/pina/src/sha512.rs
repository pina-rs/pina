//! Native SHA-512 hashing backed by SIMD-0512 (`sol_sha512`) on SBF.
//!
//! On SBF targets (`target_os = "solana"` or `target_arch = "bpf"`), this
//! module invokes Solana's native `sol_sha512` syscall directly with zero heap
//! allocation. On host targets (unit tests and off-chain tooling), it delegates
//! to `sha2::Sha512`.

use crate::ProgramError;

/// Length of a SHA-512 digest in bytes.
pub const HASH_BYTES: usize = 64;

/// Maximum number of input slices accepted by [`hashv`] in a single call.
///
/// Bounded so the SBF `SolBytes` descriptor array lives in a small, fixed
/// stack frame with zero heap allocation.
pub const MAX_HASH_SLICES: usize = 16;

/// Compute the SHA-512 digest of a single byte slice.
#[must_use]
pub fn hash(data: &[u8]) -> [u8; HASH_BYTES] {
	hashv_unchecked(&[data])
}

/// Compute the SHA-512 digest of a sequence of byte slices without copying
/// them into a contiguous buffer.
///
/// # Errors
///
/// Returns [`ProgramError::InvalidArgument`] when `slices.len()` exceeds
/// [`MAX_HASH_SLICES`].
pub fn hashv(slices: &[&[u8]]) -> Result<[u8; HASH_BYTES], ProgramError> {
	if slices.len() > MAX_HASH_SLICES {
		return Err(ProgramError::InvalidArgument);
	}

	Ok(hashv_unchecked(slices))
}

/// Internal vectored SHA-512 entry point for callers that have already verified
/// `slices.len() <= MAX_HASH_SLICES`.
pub(crate) fn hashv_unchecked(slices: &[&[u8]]) -> [u8; HASH_BYTES] {
	#[cfg(any(target_os = "solana", target_arch = "bpf"))]
	{
		sbf_hashv_unchecked(slices)
	}

	#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
	{
		host_hashv(slices)
	}
}

#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
fn host_hashv(slices: &[&[u8]]) -> [u8; HASH_BYTES] {
	use sha2::Digest as _;

	let mut hasher = sha2::Sha512::new();
	for slice in slices {
		hasher.update(slice);
	}
	hasher.finalize().into()
}

#[cfg(any(target_os = "solana", target_arch = "bpf"))]
#[repr(C)]
#[derive(Clone, Copy)]
struct SolBytes {
	addr: *const u8,
	len: u64,
}

#[cfg(any(target_os = "solana", target_arch = "bpf"))]
#[inline(never)]
#[allow(unsafe_code)]
fn sbf_hashv_unchecked(slices: &[&[u8]]) -> [u8; HASH_BYTES] {
	let mut descriptors = [const { core::mem::MaybeUninit::<SolBytes>::uninit() }; MAX_HASH_SLICES];
	let mut index = 0;
	while index < slices.len() {
		descriptors[index].write(SolBytes {
			addr: slices[index].as_ptr(),
			len: slices[index].len() as u64,
		});
		index += 1;
	}

	let mut digest = core::mem::MaybeUninit::<[u8; HASH_BYTES]>::uninit();
	// SAFETY: `slices.len() <= MAX_HASH_SLICES` is enforced by callers, so
	// `descriptors[..slices.len()]` contains `slices.len()` initialized
	// `#[repr(C)] SolBytes` descriptors whose backing slices outlive the
	// syscall, and `sol_sha512` initializes all 64 bytes of `digest`.
	unsafe {
		pinocchio::syscalls::sol_sha512(
			descriptors.as_ptr().cast::<u8>(),
			slices.len() as u64,
			digest.as_mut_ptr().cast::<u8>(),
		);
		digest.assume_init()
	}
}

#[cfg(test)]
mod tests {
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
	fn matches_fips_180_4_test_vectors() {
		// SHA-512("")
		let empty = from_hex::<HASH_BYTES>(
			"cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce\
			 47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e",
		);
		assert_eq!(hash(b""), empty);
		assert_eq!(hashv(&[]), Ok(empty));
		assert_eq!(hashv(&[b""]), Ok(empty));

		// SHA-512("abc")
		let abc = from_hex::<HASH_BYTES>(
			"ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
			 2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
		);
		assert_eq!(hash(b"abc"), abc);
		assert_eq!(hashv(&[b"a", b"b", b"c"]), Ok(abc));

		// Multi-block NIST vector (112 bytes).
		let msg = b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmno\
		            ijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu";
		let expected = from_hex::<HASH_BYTES>(
			"8e959b75dae313da8cf4f72814fc143f8f7779c6eb9f7fa17299aeadb6889018\
			 501d289e4900f7e4331b99dec4b5433ac7d329eeb6dd26545e96e55b874be909",
		);
		assert_eq!(hash(msg), expected);
		assert_eq!(hashv(&[&msg[..37], &msg[37..79], &msg[79..]]), Ok(expected));
	}

	#[test]
	fn enforces_max_hash_slices_bound() {
		let max_slices: [&[u8]; MAX_HASH_SLICES] = [b"x"; MAX_HASH_SLICES];
		assert_eq!(hashv(&max_slices), Ok(hash(&[b'x'; MAX_HASH_SLICES])));

		let too_many: [&[u8]; MAX_HASH_SLICES + 1] = [b"x"; MAX_HASH_SLICES + 1];
		assert_eq!(hashv(&too_many), Err(ProgramError::InvalidArgument));
	}
}
