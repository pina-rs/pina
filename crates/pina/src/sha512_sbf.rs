//! SBF-only SHA-512 syscall wrapper backed by SIMD-0512 (`sol_sha512`).
//!
//! Compiled exclusively on `any(target_os = "solana", target_arch = "bpf")`
//! where `sol_sha512` is available. Verified end-to-end by the Surfpool
//! real-runtime SBF test suites.

use crate::sha512::HASH_BYTES;
use crate::sha512::MAX_HASH_SLICES;

#[repr(C)]
#[derive(Clone, Copy)]
struct SolBytes {
	addr: *const u8,
	len: u64,
}

#[inline(never)]
#[allow(unsafe_code)]
pub(crate) fn hashv_unchecked(slices: &[&[u8]]) -> [u8; HASH_BYTES] {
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
