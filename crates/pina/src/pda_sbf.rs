//! SBF-only PDA hashing and verification kernels.
//!
//! Compiled exclusively on `any(target_os = "solana", target_arch = "bpf")`
//! where `sol_sha256` and `sol_curve_validate_point` syscalls are available.
//! Verified end-to-end by the Mollusk and Surfpool real-runtime SBF test
//! suites.

use pinocchio::AccountView;
use pinocchio::ProgramResult;
use pinocchio::cpi::Seed;
use pinocchio::cpi::Signer;

use crate::Address;
use crate::ProgramError;

#[repr(C)]
#[derive(Clone, Copy)]
struct SolBytes {
	addr: *const u8,
	len: u64,
}

#[inline(always)]
#[allow(unsafe_code)]
fn sha256_matches_address(inputs: &[&[u8]], address: &Address) -> bool {
	if inputs.len() > crate::MAX_SEEDS + 2 {
		return false;
	}
	let mut descriptors =
		[const { core::mem::MaybeUninit::<SolBytes>::uninit() }; crate::MAX_SEEDS + 2];
	let mut i = 0;
	while i < inputs.len() {
		descriptors[i].write(SolBytes {
			addr: inputs[i].as_ptr(),
			len: inputs[i].len() as u64,
		});
		i += 1;
	}
	let mut derived = core::mem::MaybeUninit::<[u8; crate::ADDRESS_BYTES]>::uninit();
	// SAFETY: `descriptors[..inputs.len()]` contains `inputs.len()` initialized
	// `#[repr(C)] SolBytes` entries whose backing slices outlive the syscall,
	// and `sol_sha256` initializes all 32 bytes of `derived`.
	unsafe {
		solana_sha256_hasher::sol_sha256(
			descriptors.as_ptr().cast::<u8>(),
			inputs.len() as u64,
			derived.as_mut_ptr().cast::<u8>(),
		);
		derived.assume_init_ref() == address.as_array()
	}
}

/// Hashes `count` contiguous `pinocchio::cpi::Seed` entries directly via
/// `sol_sha256` and compares the digest against `address`.
///
/// `Seed` is `#[repr(C)] { seed: *const u8, len: u64 }` — identical to
/// Solana's `SolBytes` syscall descriptor — allowing creation builders to
/// verify a PDA and construct its CPI `Signer` from one stack seed buffer.
///
/// # Safety
///
/// `seeds_ptr` must point to at least `count` initialized `Seed` entries whose
/// backing byte slices remain valid for the duration of the syscall.
#[inline(never)]
#[allow(unsafe_code)]
pub(crate) unsafe fn sha256_seed_slices_matches_address(
	seeds_ptr: *const Seed<'_>,
	count: usize,
	address: &Address,
) -> bool {
	const {
		assert!(size_of::<Seed<'_>>() == size_of::<SolBytes>());
		assert!(align_of::<Seed<'_>>() == align_of::<SolBytes>());
	}
	let mut derived = core::mem::MaybeUninit::<[u8; crate::ADDRESS_BYTES]>::uninit();
	// SAFETY: `Seed` has the exact `#[repr(C)] { ptr, len }` layout expected by
	// `sol_sha256`, and the caller guarantees `count` initialized entries.
	unsafe {
		solana_sha256_hasher::sol_sha256(
			seeds_ptr.cast::<u8>(),
			count as u64,
			derived.as_mut_ptr().cast::<u8>(),
		);
		derived.assume_init_ref() == address.as_array()
	}
}

#[inline(always)]
#[allow(unsafe_code)]
unsafe fn sbf_sha256_verify_3_inline(
	prefix_ptr: *const u8,
	prefix_len: u64,
	program_id: &Address,
	address: &Address,
) -> bool {
	let descriptors = [
		SolBytes {
			addr: prefix_ptr,
			len: prefix_len,
		},
		SolBytes {
			addr: program_id.as_ref().as_ptr(),
			len: crate::ADDRESS_BYTES as u64,
		},
		SolBytes {
			addr: solana_address::PDA_MARKER.as_ptr(),
			len: solana_address::PDA_MARKER.len() as u64,
		},
	];
	let mut derived = core::mem::MaybeUninit::<[u8; crate::ADDRESS_BYTES]>::uninit();
	// SAFETY: `descriptors` holds 3 initialized `SolBytes` entries valid for
	// the syscall, and `sol_sha256` initializes all 32 bytes of `derived`.
	unsafe {
		solana_sha256_hasher::sol_sha256(
			descriptors.as_ptr().cast::<u8>(),
			descriptors.len() as u64,
			derived.as_mut_ptr().cast::<u8>(),
		);
		derived.assume_init_ref() == address.as_array()
	}
}

/// Hashes `[prefix, program_id, PDA_MARKER]` via `sol_sha256` and compares the
/// 32-byte digest against `address`.
///
/// Outlined with `#[inline(never)]` so generic [`is_derived_address`] shapes
/// and [`sbf_verify_pda_short_addr_addr`] share one copy of the descriptor
/// setup, `sol_sha256` syscall, and 32-byte digest comparison while taking
/// only 4 SBF argument registers (`prefix_ptr`, `prefix_len`, `program_id`,
/// `address`).
///
/// # Safety
///
/// `prefix_ptr` must be valid for reads of `prefix_len` bytes.
#[inline(never)]
#[allow(unsafe_code)]
unsafe fn sbf_verify_pda_3(
	prefix_ptr: *const u8,
	prefix_len: u64,
	program_id: &Address,
	address: &Address,
) -> bool {
	// SAFETY: Caller upholds `prefix_ptr[..prefix_len]` validity.
	unsafe { sbf_sha256_verify_3_inline(prefix_ptr, prefix_len, program_id, address) }
}

/// Out-of-line verifier for the common two-seed `[short prefix (<= 7 B),
/// 32-byte address]` PDA shape (e.g. `b"vault"`, `b"counter"`, `b"escrow"`).
///
/// Packs the `<= 7`-byte prefix in bits `0..56` and `prefix_len` (`0..=7`) in
/// bits `56..64` of `prefix_and_len` while keeping runtime `bump` in its own
/// register. When all call sites pass the same constant seed prefix, LLVM's
/// IPSCCP constant-folds both the prefix bytes and `prefix_len` completely —
/// removing the argument register, every shift/mask/add, and ~96 B per call
/// site with zero extra CU.
///
/// # Safety
///
/// `(prefix_and_len >> 56)` must be `<= 7`, and `seed_addr` must be valid for
/// reads of [`crate::ADDRESS_BYTES`] (32) bytes.
#[inline(never)]
#[allow(unsafe_code)]
unsafe fn sbf_verify_pda_short_prefix_addr(
	prefix_and_len: u64,
	seed_addr: *const u8,
	bump: u8,
	program_id: &Address,
	address: &Address,
) -> bool {
	let prefix_len = (prefix_and_len >> 56) as usize;
	let total_len = prefix_len + crate::ADDRESS_BYTES + 1;
	let mut buf = core::mem::MaybeUninit::<[u8; 8 + crate::ADDRESS_BYTES + 1]>::uninit();
	let base = buf.as_mut_ptr().cast::<u8>();

	// SAFETY: Caller guarantees `prefix_len <= 7`, so `base..base+8` lies inside
	// `buf`, `base+prefix_len..base+prefix_len+32` overwrites the top length
	// byte and any unused padding bytes, and `base+prefix_len+32` (`<= 39`)
	// lies inside `buf`. Every byte in `0..total_len` is initialized before
	// `sol_sha256`, which initializes all 32 bytes of `derived`.
	unsafe {
		base.cast::<[u8; 8]>().write(prefix_and_len.to_le_bytes());
		core::ptr::copy_nonoverlapping(seed_addr, base.add(prefix_len), crate::ADDRESS_BYTES);
		*base.add(prefix_len + crate::ADDRESS_BYTES) = bump;
		sbf_sha256_verify_3_inline(base.cast_const(), total_len as u64, program_id, address)
	}
}

/// Out-of-line verifier for the two-seed `[8-byte prefix, 32-byte address]`
/// PDA shape (e.g. `b"treasury"`, `b"proposal"`).
///
/// # Safety
///
/// `seed_addr` must be valid for reads of [`crate::ADDRESS_BYTES`] (32) bytes.
#[inline(never)]
#[allow(unsafe_code)]
unsafe fn sbf_verify_pda_prefix8_addr(
	prefix_word: u64,
	seed_addr: *const u8,
	bump: u8,
	program_id: &Address,
	address: &Address,
) -> bool {
	const TOTAL_LEN: usize = 8 + crate::ADDRESS_BYTES + 1;
	let mut buf = core::mem::MaybeUninit::<[u8; TOTAL_LEN]>::uninit();
	let base = buf.as_mut_ptr().cast::<u8>();

	// SAFETY: Writes bytes `0..8`, `8..40`, and `40` of the 41-byte `buf`,
	// initializing all `TOTAL_LEN` bytes before `sbf_verify_pda_3`.
	unsafe {
		base.cast::<[u8; 8]>().write(prefix_word.to_le_bytes());
		core::ptr::copy_nonoverlapping(seed_addr, base.add(8), crate::ADDRESS_BYTES);
		*base.add(8 + crate::ADDRESS_BYTES) = bump;
		sbf_verify_pda_3(base.cast_const(), TOTAL_LEN as u64, program_id, address)
	}
}

/// Out-of-line verifier for the common three-seed `[short prefix (<= 7 B),
/// 32-byte address, 32-byte address]` PDA shape (e.g. `b"member"`, `b"pool"`).
///
/// Packs the `<= 7`-byte prefix in bits `0..56` and `bump` in bits `56..64` of
/// `prefix_and_bump` while passing `PREFIX_LEN` as a const generic so all five
/// arguments fit in SBF registers `r1..r5`, every buffer offset folds at compile
/// time, and the SHA-256 syscall and digest comparison share [`sbf_verify_pda_3`].
///
/// # Safety
///
/// `PREFIX_LEN` must be `<= 7`, and both `seed_addr0` and `seed_addr1` must be
/// valid for reads of [`crate::ADDRESS_BYTES`] (32) bytes.
#[inline(never)]
#[allow(unsafe_code)]
unsafe fn sbf_verify_pda_short_addr_addr<const PREFIX_LEN: usize>(
	prefix_and_bump: u64,
	seed_addr0: *const u8,
	seed_addr1: *const u8,
	program_id: &Address,
	address: &Address,
) -> bool {
	let bump = (prefix_and_bump >> 56) as u8;
	let total_len = PREFIX_LEN + crate::ADDRESS_BYTES * 2 + 1;
	let mut buf = core::mem::MaybeUninit::<[u8; 8 + crate::ADDRESS_BYTES * 2 + 1]>::uninit();
	let base = buf.as_mut_ptr().cast::<u8>();

	// SAFETY: Caller guarantees `PREFIX_LEN <= 7`, so `base..base+8` lies inside
	// `buf`, `seed_addr0` overwrites bytes `PREFIX_LEN..PREFIX_LEN+32` (covering
	// the packed bump byte), `seed_addr1` initializes the next 32 bytes, and
	// `base+PREFIX_LEN+64` (`<= 71`) stores `bump`, initializing all `total_len`
	// bytes before `sbf_verify_pda_3`.
	unsafe {
		base.cast::<[u8; 8]>().write(prefix_and_bump.to_le_bytes());
		core::ptr::copy_nonoverlapping(seed_addr0, base.add(PREFIX_LEN), crate::ADDRESS_BYTES);
		core::ptr::copy_nonoverlapping(
			seed_addr1,
			base.add(PREFIX_LEN + crate::ADDRESS_BYTES),
			crate::ADDRESS_BYTES,
		);
		*base.add(PREFIX_LEN + crate::ADDRESS_BYTES * 2) = bump;
		sbf_verify_pda_3(base.cast_const(), total_len as u64, program_id, address)
	}
}

/// Out-of-line verifier for the three-seed `[8-byte prefix, 32-byte address,
/// 8-byte word]` PDA shape (e.g. `b"proposal"` + treasury + `id: u64`).
///
/// Shares one outlined kernel across all call sites while IPSCCP folds
/// `prefix_word` and `program_id` away (leaving 4 register arguments `r1..r4`)
/// and passes the 8-byte seed directly in a register without stack spilling.
///
/// # Safety
///
/// `seed_addr` must be valid for reads of [`crate::ADDRESS_BYTES`] (32) bytes.
#[inline(never)]
#[allow(unsafe_code)]
unsafe fn sbf_verify_pda_prefix8_addr_u64(
	prefix_word: u64,
	seed_addr: *const u8,
	seed_word: u64,
	bump: u8,
	program_id: &Address,
	address: &Address,
) -> bool {
	const TOTAL_LEN: usize = 8 + crate::ADDRESS_BYTES + 8 + 1;
	let mut buf = core::mem::MaybeUninit::<[u8; TOTAL_LEN]>::uninit();
	let base = buf.as_mut_ptr().cast::<u8>();

	// SAFETY: Writes bytes `0..8`, `8..40`, `40..48`, and `48` of the 49-byte
	// `buf`, initializing all `TOTAL_LEN` bytes before `sbf_verify_pda_3`.
	unsafe {
		base.cast::<[u8; 8]>().write(prefix_word.to_le_bytes());
		core::ptr::copy_nonoverlapping(seed_addr, base.add(8), crate::ADDRESS_BYTES);
		base.add(8 + crate::ADDRESS_BYTES)
			.cast::<[u8; 8]>()
			.write(seed_word.to_le_bytes());
		*base.add(8 + crate::ADDRESS_BYTES + 8) = bump;
		sbf_verify_pda_3(base.cast_const(), TOTAL_LEN as u64, program_id, address)
	}
}

/// Shared SBF PDA derivation kernel for [`try_find_program_address`]
/// (`search_bump = true`) and [`create_program_address`] (`search_bump = false`).
///
/// Using one out-of-line kernel avoids duplicating the `SolBytes` setup and
/// `sol_sha256` + `bytes_are_curve_point` loop in programs that call both APIs,
/// and raw-pointer writes inside the already-bounds-checked `MAX_SEEDS + 2`
/// stack buffer avoid emitting per-index panic stubs.
///
/// When `search_bump` is true, `[bump (1 B) || program_id (32 B)]` is coalesced
/// into a single 33-byte slice so `sol_sha256` charges `max(10, 33 / 2) = 16`
/// CU instead of `10 + 16 = 26` CU on every bump iteration (-10 CU/bump).
#[inline(never)]
#[allow(unsafe_code)]
pub(crate) fn sbf_derive_pda(
	seeds: &[&[u8]],
	program_id: &Address,
	search_bump: bool,
	out: &mut core::mem::MaybeUninit<[u8; crate::ADDRESS_BYTES]>,
) -> u8 {
	let max_seeds = if search_bump {
		crate::MAX_SEEDS - 1
	} else {
		crate::MAX_SEEDS
	};
	let seeds_len = seeds.len();
	if pinocchio::hint::unlikely(seeds_len > max_seeds) {
		return 0;
	}

	// When `search_bump` is false, starting at `1` makes `bump <= 1` exit after
	// a single hash with zero extra branch inside the hot loop. Keeping `bump`
	// as `u64` avoids zero-extending `u8` on every bump iteration.
	let mut bump = if search_bump { u8::MAX as u64 } else { 1_u64 };
	let mut tail = core::mem::MaybeUninit::<[u8; 1 + crate::ADDRESS_BYTES]>::uninit();
	let bump_ptr = tail.as_mut_ptr().cast::<u8>();
	let mut inputs = [const { core::mem::MaybeUninit::<SolBytes>::uninit() }; crate::MAX_SEEDS + 2];

	// SAFETY: `seeds_len <= MAX_SEEDS` (and `<= MAX_SEEDS - 1` when
	// `search_bump` is true), so every write at `0..count` stays strictly
	// within `inputs[0..MAX_SEEDS + 2]`. When `search_bump` is true, all 33
	// bytes of `tail` are initialized before hashing and `tail[0]` is updated
	// exclusively through `bump_ptr` to preserve strict provenance across loop
	// iterations. When `search_bump` is false, `bump == 1` exits before writing
	// `*bump_ptr`, and `sol_sha256` initializes all 32 bytes of `out`.
	unsafe {
		let dst = inputs.as_mut_ptr();
		let mut i = 0;

		while i < seeds_len {
			let seed = *seeds.get_unchecked(i);
			if pinocchio::hint::unlikely(seed.len() > crate::MAX_SEED_LEN) {
				return 0;
			}
			(*dst.add(i)).write(SolBytes {
				addr: seed.as_ptr(),
				len: seed.len() as u64,
			});
			i += 1;
		}

		if search_bump {
			*bump_ptr = bump as u8;
			core::ptr::copy_nonoverlapping(
				program_id.as_ref().as_ptr(),
				bump_ptr.add(1),
				crate::ADDRESS_BYTES,
			);
			(*dst.add(i)).write(SolBytes {
				addr: bump_ptr.cast_const(),
				len: (1 + crate::ADDRESS_BYTES) as u64,
			});
		} else {
			(*dst.add(i)).write(SolBytes {
				addr: program_id.as_ref().as_ptr(),
				len: crate::ADDRESS_BYTES as u64,
			});
		}
		(*dst.add(i + 1)).write(SolBytes {
			addr: solana_address::PDA_MARKER.as_ptr(),
			len: solana_address::PDA_MARKER.len() as u64,
		});

		let count = (i + 2) as u64;
		let out_ptr = out.as_mut_ptr().cast::<u8>();

		// Match Agave's `Pubkey::try_find_program_address` / `sol_try_find_program_address`
		// exact bump domain (`255` down through `1`, 255 iterations) when searching.
		loop {
			solana_sha256_hasher::sol_sha256(dst.cast::<u8>(), count, out_ptr);
			if !solana_address::bytes_are_curve_point(out.assume_init_ref()) {
				return bump as u8;
			}

			if bump <= 1 {
				return 0;
			}
			bump -= 1;
			*bump_ptr = bump as u8;
		}
	}
}

/// Dedicated SBF ATA PDA derivation kernel.
///
/// Exploits the fixed 3×32-byte seed shape (`[wallet, token_program, mint]`)
/// and coalesces `[bump (1 B) || ATA_PROGRAM_ID (32 B)]` into a single 33-byte
/// stack slice so `sol_sha256` charges `max(10, 33 / 2) = 16 CU` instead of
/// `max(10, 0) + max(10, 16) = 26 CU` on every bump iteration (-10 CU/bump)
/// without seed-length loops or intermediate slice copies.
#[cfg(feature = "token")]
#[inline(never)]
#[allow(unsafe_code)]
pub(crate) fn sbf_derive_ata(
	wallet_address: &Address,
	token_mint_address: &Address,
	token_program_id: &Address,
) -> Option<(Address, u8)> {
	const TAIL_LEN: usize = 1 + crate::ADDRESS_BYTES;
	const INITIAL_TAIL: [u8; TAIL_LEN] = {
		let mut buf = [0_u8; TAIL_LEN];
		buf[0] = u8::MAX;
		let id = pinocchio_associated_token_account::ID.as_array();
		let mut i = 0;
		while i < crate::ADDRESS_BYTES {
			buf[i + 1] = id[i];
			i += 1;
		}
		buf
	};

	let mut tail = INITIAL_TAIL;
	let bump_ptr = tail.as_mut_ptr();
	let inputs = [
		SolBytes {
			addr: wallet_address.as_ref().as_ptr(),
			len: crate::ADDRESS_BYTES as u64,
		},
		SolBytes {
			addr: token_program_id.as_ref().as_ptr(),
			len: crate::ADDRESS_BYTES as u64,
		},
		SolBytes {
			addr: token_mint_address.as_ref().as_ptr(),
			len: crate::ADDRESS_BYTES as u64,
		},
		SolBytes {
			addr: bump_ptr.cast_const(),
			len: TAIL_LEN as u64,
		},
		SolBytes {
			addr: solana_address::PDA_MARKER.as_ptr(),
			len: solana_address::PDA_MARKER.len() as u64,
		},
	];
	let mut out = core::mem::MaybeUninit::<[u8; crate::ADDRESS_BYTES]>::uninit();
	let mut bump = u8::MAX as u64;

	// SAFETY: All 5 `SolBytes` descriptors point to valid memory for the
	// lifetime of this function; `bump_ptr` is the sole pointer provenance for
	// `tail`, and `sol_sha256` initializes all 32 bytes of `out`.
	unsafe {
		let inputs_ptr = inputs.as_ptr().cast::<u8>();
		let out_ptr = out.as_mut_ptr().cast::<u8>();

		loop {
			solana_sha256_hasher::sol_sha256(inputs_ptr, inputs.len() as u64, out_ptr);
			if !solana_address::bytes_are_curve_point(out.assume_init_ref()) {
				return Some((Address::new_from_array(out.assume_init()), bump as u8));
			}

			if bump <= 1 {
				return None;
			}
			bump -= 1;
			*bump_ptr = bump as u8;
		}
	}
}

#[cfg(feature = "token")]
pub(crate) const ATA_MATCH: u8 = 0;
#[cfg(feature = "token")]
pub(crate) const ATA_MISMATCH: u8 = 1;
#[cfg(feature = "token")]
pub(crate) const ATA_NOT_FOUND: u8 = 2;

/// Out-of-line SBF ATA address verifier with a 4-register ABI (`r1..r4`) and
/// scalar `u8` status return.
///
/// Avoids returning a 40-byte `Option<(Address, u8)>` through stack memory and
/// repeating the 32-byte address comparison at every
/// `assert_associated_token_address` call site.
#[cfg(feature = "token")]
#[inline(never)]
#[allow(unsafe_code)]
pub(crate) fn sbf_verify_ata(
	expected_address: &Address,
	wallet_address: &Address,
	token_mint_address: &Address,
	token_program_id: &Address,
) -> u8 {
	const TAIL_LEN: usize = 1 + crate::ADDRESS_BYTES;
	const INITIAL_TAIL: [u8; TAIL_LEN] = {
		let mut buf = [0_u8; TAIL_LEN];
		buf[0] = u8::MAX;
		let id = pinocchio_associated_token_account::ID.as_array();
		let mut i = 0;
		while i < crate::ADDRESS_BYTES {
			buf[i + 1] = id[i];
			i += 1;
		}
		buf
	};

	let mut tail = INITIAL_TAIL;
	let bump_ptr = tail.as_mut_ptr();
	let inputs = [
		SolBytes {
			addr: wallet_address.as_ref().as_ptr(),
			len: crate::ADDRESS_BYTES as u64,
		},
		SolBytes {
			addr: token_program_id.as_ref().as_ptr(),
			len: crate::ADDRESS_BYTES as u64,
		},
		SolBytes {
			addr: token_mint_address.as_ref().as_ptr(),
			len: crate::ADDRESS_BYTES as u64,
		},
		SolBytes {
			addr: bump_ptr.cast_const(),
			len: TAIL_LEN as u64,
		},
		SolBytes {
			addr: solana_address::PDA_MARKER.as_ptr(),
			len: solana_address::PDA_MARKER.len() as u64,
		},
	];
	let mut out = core::mem::MaybeUninit::<[u8; crate::ADDRESS_BYTES]>::uninit();
	let mut bump = u8::MAX as u64;

	// SAFETY: All 5 `SolBytes` descriptors point to valid memory for the
	// lifetime of this function; `bump_ptr` is the sole pointer provenance for
	// `tail`, and `sol_sha256` initializes all 32 bytes of `out`.
	unsafe {
		let inputs_ptr = inputs.as_ptr().cast::<u8>();
		let out_ptr = out.as_mut_ptr().cast::<u8>();

		loop {
			solana_sha256_hasher::sol_sha256(inputs_ptr, inputs.len() as u64, out_ptr);
			if !solana_address::bytes_are_curve_point(out.assume_init_ref()) {
				return if out.assume_init_ref() == expected_address.as_array() {
					ATA_MATCH
				} else {
					ATA_MISMATCH
				};
			}

			if bump <= 1 {
				return ATA_NOT_FOUND;
			}
			bump -= 1;
			*bump_ptr = bump as u8;
		}
	}
}

#[inline(always)]
#[allow(unsafe_code)]
pub(crate) fn try_find_program_address(
	seeds: &[&[u8]],
	program_id: &Address,
) -> Option<(Address, u8)> {
	let mut out = core::mem::MaybeUninit::<[u8; crate::ADDRESS_BYTES]>::uninit();
	let bump = sbf_derive_pda(seeds, program_id, true, &mut out);
	if bump == 0 {
		return None;
	}
	// SAFETY: `sbf_derive_pda` only returns non-zero after `sol_sha256`
	// initialized all 32 bytes of `out`.
	Some((Address::new_from_array(unsafe { out.assume_init() }), bump))
}

#[inline(always)]
#[allow(unsafe_code)]
pub(crate) fn create_program_address(
	seeds: &[&[u8]],
	program_id: &Address,
) -> Result<Address, ProgramError> {
	let mut out = core::mem::MaybeUninit::<[u8; crate::ADDRESS_BYTES]>::uninit();
	if sbf_derive_pda(seeds, program_id, false, &mut out) == 0 {
		return Err(ProgramError::InvalidSeeds);
	}
	// SAFETY: `sbf_derive_pda` only returns non-zero after `sol_sha256`
	// initialized all 32 bytes of `out`.
	Ok(Address::new_from_array(unsafe { out.assume_init() }))
}

#[inline(always)]
#[allow(unsafe_code)]
pub(crate) fn is_derived_address<const N: usize>(
	address: &Address,
	seeds: &[&[u8]; N],
	bump: u8,
	program_id: &Address,
) -> bool {
	if N == 2 && seeds[1].len() == crate::ADDRESS_BYTES && seeds[0].len() <= 8 {
		let prefix = seeds[0];
		let prefix_len = prefix.len();
		let mut prefix_word = 0_u64;
		let mut k = prefix_len;
		while k > 0 {
			k -= 1;
			prefix_word = (prefix_word << 8) | u64::from(prefix[k]);
		}
		// SAFETY: `seeds[1].len() == ADDRESS_BYTES` (32), and the branch
		// enforces `prefix_len <= 7` or `prefix_len == 8`.
		return unsafe {
			if prefix_len == 8 {
				sbf_verify_pda_prefix8_addr(
					prefix_word,
					seeds[1].as_ptr(),
					bump,
					program_id,
					address,
				)
			} else {
				let prefix_and_len = prefix_word | ((prefix_len as u64) << 56);
				sbf_verify_pda_short_prefix_addr(
					prefix_and_len,
					seeds[1].as_ptr(),
					bump,
					program_id,
					address,
				)
			}
		};
	}

	if N == 3
		&& seeds[1].len() == crate::ADDRESS_BYTES
		&& seeds[2].len() == crate::ADDRESS_BYTES
		&& seeds[0].len() <= 7
	{
		let prefix = seeds[0];
		let prefix_len = prefix.len();
		let mut prefix_word = 0_u64;
		let mut k = prefix_len;
		while k > 0 {
			k -= 1;
			prefix_word = (prefix_word << 8) | u64::from(prefix[k]);
		}
		let prefix_and_bump = prefix_word | (u64::from(bump) << 56);
		let addr0 = seeds[1].as_ptr();
		let addr1 = seeds[2].as_ptr();
		// SAFETY: `seeds[1].len() == seeds[2].len() == ADDRESS_BYTES` (32),
		// and each match arm passes the exact `prefix_len <= 7`.
		return unsafe {
			match prefix_len {
				0 => {
					sbf_verify_pda_short_addr_addr::<0>(
						prefix_and_bump,
						addr0,
						addr1,
						program_id,
						address,
					)
				}
				1 => {
					sbf_verify_pda_short_addr_addr::<1>(
						prefix_and_bump,
						addr0,
						addr1,
						program_id,
						address,
					)
				}
				2 => {
					sbf_verify_pda_short_addr_addr::<2>(
						prefix_and_bump,
						addr0,
						addr1,
						program_id,
						address,
					)
				}
				3 => {
					sbf_verify_pda_short_addr_addr::<3>(
						prefix_and_bump,
						addr0,
						addr1,
						program_id,
						address,
					)
				}
				4 => {
					sbf_verify_pda_short_addr_addr::<4>(
						prefix_and_bump,
						addr0,
						addr1,
						program_id,
						address,
					)
				}
				5 => {
					sbf_verify_pda_short_addr_addr::<5>(
						prefix_and_bump,
						addr0,
						addr1,
						program_id,
						address,
					)
				}
				6 => {
					sbf_verify_pda_short_addr_addr::<6>(
						prefix_and_bump,
						addr0,
						addr1,
						program_id,
						address,
					)
				}
				_ => {
					sbf_verify_pda_short_addr_addr::<7>(
						prefix_and_bump,
						addr0,
						addr1,
						program_id,
						address,
					)
				}
			}
		};
	}

	if N == 3
		&& seeds[0].len() == 8
		&& seeds[1].len() == crate::ADDRESS_BYTES
		&& seeds[2].len() == 8
	{
		// SAFETY: `seeds[0].len() == 8`, `seeds[1].len() == 32`, and
		// `seeds[2].len() == 8`.
		return unsafe {
			let prefix_word =
				u64::from_le_bytes(seeds[0].as_ptr().cast::<[u8; 8]>().read_unaligned());
			let seed_word =
				u64::from_le_bytes(seeds[2].as_ptr().cast::<[u8; 8]>().read_unaligned());
			sbf_verify_pda_prefix8_addr_u64(
				prefix_word,
				seeds[1].as_ptr(),
				seed_word,
				bump,
				program_id,
				address,
			)
		};
	}

	// Coalesce `[seed_0 || ... || seed_{N-1} || bump]` into one stack slice
	// whenever total length fits in a small stack buffer (guaranteed for
	// every `N <= 4` since each seed is `<= 32` bytes). Sizing the buffer
	// tightly (`N * 32 + 1` for `N <= 4`) keeps large multi-route
	// entrypoints well inside SBF's 4096-byte stack frame.
	let mut total_len = 1_usize;
	let mut i = 0;
	while i < N {
		let len = seeds[i].len();
		if pinocchio::hint::unlikely(len > crate::MAX_SEED_LEN) {
			return false;
		}
		total_len += len;
		i += 1;
	}

	#[inline(always)]
	#[allow(unsafe_code)]
	unsafe fn coalesce_and_verify<const BUF: usize, const N: usize>(
		seeds: &[&[u8]; N],
		total_len: usize,
		bump: u8,
		program_id: &Address,
		address: &Address,
	) -> bool {
		let mut buf = core::mem::MaybeUninit::<[u8; BUF]>::uninit();
		// SAFETY: Caller guarantees `total_len <= BUF` and every seed fits
		// inside `buf`, so all `total_len` bytes are initialized before
		// calling `sbf_verify_pda_3`.
		unsafe {
			let base = buf.as_mut_ptr().cast::<u8>();
			let mut offset = 0_usize;
			let mut j = 0;
			while j < N {
				let seed = seeds[j];
				let len = seed.len();
				core::ptr::copy_nonoverlapping(seed.as_ptr(), base.add(offset), len);
				offset += len;
				j += 1;
			}
			*base.add(offset) = bump;
			sbf_verify_pda_3(base, total_len as u64, program_id, address)
		}
	}

	if N <= 4 || total_len <= 160 {
		// SAFETY: Every seed has `len <= MAX_SEED_LEN` (32), so `N <= 4`
		// guarantees `total_len <= N * 32 + 1`; otherwise `total_len <= 160`.
		return unsafe {
			match N {
				0 => coalesce_and_verify::<1, N>(seeds, total_len, bump, program_id, address),
				1 => coalesce_and_verify::<33, N>(seeds, total_len, bump, program_id, address),
				2 => coalesce_and_verify::<65, N>(seeds, total_len, bump, program_id, address),
				3 => coalesce_and_verify::<97, N>(seeds, total_len, bump, program_id, address),
				4 => coalesce_and_verify::<129, N>(seeds, total_len, bump, program_id, address),
				_ => coalesce_and_verify::<160, N>(seeds, total_len, bump, program_id, address),
			}
		};
	}

	// A seed of constant or fixed-size length folds this check away.
	if !seeds.iter().all(|seed| seed.len() <= crate::MAX_SEED_LEN) {
		return false;
	}

	let bump_slice = [bump];
	let mut inputs = [const { core::mem::MaybeUninit::<&[u8]>::uninit() }; crate::MAX_SEEDS + 2];
	let mut j = 0;

	while j < N {
		inputs[j].write(seeds[j]);
		j += 1;
	}

	inputs[N].write(bump_slice.as_slice());
	inputs[N + 1].write(program_id.as_ref());
	inputs[N + 2].write(solana_address::PDA_MARKER.as_slice());

	// SAFETY: slots `0..N + 3` were all initialized above, and `N < MAX_SEEDS`,
	// so `N + 3 <= MAX_SEEDS + 2`.
	let slice = unsafe { core::slice::from_raw_parts(inputs.as_ptr().cast::<&[u8]>(), N + 3) };

	sha256_matches_address(slice, address)
}

#[inline(always)]
pub(crate) fn runtime_verifies_pda(
	verify_pda: bool,
	runtime_verifies: bool,
	signers: &[Signer<'_, '_>],
	account: &AccountView,
) -> bool {
	verify_pda
		&& runtime_verifies
		&& signers.is_empty()
		&& pinocchio::hint::likely(!account.is_signer())
}

#[inline(always)]
pub(crate) fn check_seed_len_sbf(
	verify_pda: bool,
	runtime_verifies: bool,
	is_small_capacity: bool,
	seed: &[u8],
) -> ProgramResult {
	if verify_pda && !runtime_verifies && !is_small_capacity && seed.len() > crate::MAX_SEED_LEN {
		return Err(ProgramError::InvalidSeeds);
	}
	Ok(())
}

/// # Safety
///
/// `target_seeds[..seeds_len + 1]` must be initialized, and `SEED_SLOTS` must
/// satisfy `seeds_len + 3 <= SEED_SLOTS` when verification runs.
#[inline(always)]
#[allow(unsafe_code)]
pub(crate) unsafe fn verify_non_small_seeds_sbf<'a, const SEED_SLOTS: usize>(
	verify_pda: bool,
	runtime_verifies: bool,
	is_small_capacity: bool,
	target_seeds: &mut [core::mem::MaybeUninit<Seed<'a>>; SEED_SLOTS],
	seeds_len: usize,
	owner: &'a Address,
	account_address: &Address,
) -> ProgramResult {
	if verify_pda && !runtime_verifies && !is_small_capacity {
		target_seeds[seeds_len + 1].write(Seed::from(owner.as_ref()));
		target_seeds[seeds_len + 2].write(Seed::from(solana_address::PDA_MARKER.as_slice()));
		// SAFETY: slots `0..seeds_len + 3` are initialized and within `SEED_SLOTS`.
		let matches = unsafe {
			sha256_seed_slices_matches_address(
				target_seeds.as_ptr().cast::<Seed<'_>>(),
				seeds_len + 3,
				account_address,
			)
		};
		if !matches {
			return Err(ProgramError::InvalidSeeds);
		}
	}
	Ok(())
}

#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
#[allow(unsafe_code)]
pub(crate) fn seeds_with_bump_match(
	account: AccountView,
	seeds: &[&[u8]],
	program_id: &Address,
) -> bool {
	let mut out = core::mem::MaybeUninit::<[u8; crate::ADDRESS_BYTES]>::uninit();
	if pinocchio::hint::unlikely(sbf_derive_pda(seeds, program_id, false, &mut out) == 0) {
		crate::log_failure!("could not create a PDA for the provided seeds and bump");
		crate::log_caller();

		return false;
	}

	// SAFETY: `sbf_derive_pda` only returns non-zero after `sol_sha256`
	// initialized all 32 bytes of `out`.
	let derived = unsafe { out.assume_init_ref() };
	if pinocchio::hint::likely(account.address().as_array() == derived) {
		return true;
	}

	#[cfg(feature = "logs")]
	{
		let pda = Address::new_from_array(*derived);
		crate::impls::log_invalid_address(account, &pda);
	}

	false
}

#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
#[allow(unsafe_code)]
pub(crate) fn canonical_bump_matches(
	account: AccountView,
	seeds: &[&[u8]],
	program_id: &Address,
) -> u16 {
	let mut out = core::mem::MaybeUninit::<[u8; crate::ADDRESS_BYTES]>::uninit();
	let bump = sbf_derive_pda(seeds, program_id, true, &mut out);
	if pinocchio::hint::unlikely(bump == 0) {
		crate::log_failure!(
			"could not find a program address from the provided seeds",
			"could not find program address from seeds with program id: {}",
			program_id.as_ref()
		);
		crate::log_caller();

		return crate::impls::INVALID_CANONICAL_BUMP;
	}

	// SAFETY: `sbf_derive_pda` only returns non-zero after `sol_sha256`
	// initialized all 32 bytes of `out`.
	let derived = unsafe { out.assume_init_ref() };
	if pinocchio::hint::likely(account.address().as_array() == derived) {
		return u16::from(bump);
	}

	#[cfg(feature = "logs")]
	{
		let pda = Address::new_from_array(*derived);
		crate::impls::log_invalid_address(account, &pda);
	}

	crate::impls::INVALID_CANONICAL_BUMP
}

#[cfg(all(feature = "token", not(feature = "verbose-logs")))]
#[inline(always)]
pub(crate) fn validate_associated_token_address(
	account: AccountView,
	wallet: &Address,
	mint: &Address,
	token_program: &Address,
) -> ProgramResult {
	let status = sbf_verify_ata(account.address(), wallet, mint, token_program);
	if status == ATA_MATCH {
		return Ok(());
	}

	#[cfg(feature = "logs")]
	log_invalid_ata(status);

	Err(ProgramError::InvalidSeeds)
}

#[cfg(all(feature = "token", feature = "logs", not(feature = "verbose-logs")))]
#[cold]
#[inline(never)]
fn log_invalid_ata(status: u8) {
	if status == ATA_NOT_FOUND {
		solana_program_log::logger::log_message(b"could not find the associated token address");
	} else {
		solana_program_log::logger::log_message(
			b"account is not the expected associated token address",
		);
	}
}
