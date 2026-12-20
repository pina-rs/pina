//! PDA (Program Derived Address) functions.
//!
//! These wrapper functions provide PDA derivation across native and Solana
//! targets.
//!
//! Seed-based APIs require deterministic seed ordering and consistent program
//! IDs across derivation and verification.

use crate::Address;
use crate::ProgramError;

#[cfg(all(
	not(feature = "outlined-spines"),
	not(any(target_os = "solana", target_arch = "bpf"))
))]
#[inline(always)]
fn sha256_matches_address(inputs: &[&[u8]], address: &Address) -> bool {
	solana_sha256_hasher::hashv(inputs).to_bytes() == *address.as_array()
}

/// Find a valid program derived address and its corresponding bump seed.
///
/// Returns `None` if no valid PDA exists.
///
/// This is the preferred PDA derivation API in `pina` because it is explicit
/// about failure and avoids panics in on-chain code paths.
///
/// On Solana targets, searches using a single stack preimage over `sol_sha256`
/// and `sol_curve_validate_point` (~260 CU per bump) instead of
/// `sol_try_find_program_address` (~1,500 CU per bump), matching Agave's exact
/// `255..=1` bump range and seed validation limits.
///
/// # Examples
///
/// ```
/// use pina::try_find_program_address;
///
/// let program_id = pina::address!("11111111111111111111111111111111");
/// let seeds: &[&[u8]] = &[b"vault"];
///
/// if let Some((pda, bump)) = try_find_program_address(seeds, &program_id) {
/// 	// `pda` is the derived address, `bump` is the canonical bump seed.
/// 	assert!(bump <= 255);
/// }
/// ```
#[inline]
pub fn try_find_program_address(seeds: &[&[u8]], program_id: &Address) -> Option<(Address, u8)> {
	#[cfg(any(target_os = "solana", target_arch = "bpf"))]
	{
		crate::pda_sbf::try_find_program_address(seeds, program_id)
	}

	#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
	{
		host_find_program_address_with_range(seeds, program_id, u8::MAX)
	}
}

#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
#[inline]
pub(crate) fn validate_pda_seeds(seeds: &[&[u8]], max_seeds: usize) -> Result<(), ProgramError> {
	if seeds.len() > max_seeds {
		return Err(ProgramError::InvalidSeeds);
	}

	for seed in seeds {
		if seed.len() > crate::MAX_SEED_LEN {
			return Err(ProgramError::InvalidSeeds);
		}
	}

	Ok(())
}

#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
fn host_find_program_address_with_range(
	seeds: &[&[u8]],
	program_id: &Address,
	start_bump: u8,
) -> Option<(Address, u8)> {
	if validate_pda_seeds(seeds, crate::MAX_SEEDS - 1).is_err() {
		return None;
	}

	let mut prefix_hasher = solana_sha256_hasher::Hasher::default();
	for seed in seeds {
		prefix_hasher.hash(seed);
	}

	let mut bump = start_bump;
	while bump > 0 {
		let bump_seed = [bump];
		let mut hasher = prefix_hasher.clone();
		hasher.hashv(&[
			&bump_seed,
			program_id.as_ref(),
			solana_address::PDA_MARKER.as_slice(),
		]);
		let derived = hasher.result().to_bytes();
		if !is_on_curve_const(&derived) {
			return Some((Address::new_from_array(derived), bump));
		}
		bump -= 1;
	}

	None
}

/// Create a valid program derived address without searching for a bump seed.
///
/// Use this when your instruction already carries a bump and you want to
/// verify exact PDA derivation against user-provided seeds.
///
/// On Solana targets, derives with `sol_sha256` + `sol_curve_validate_point`
/// (~260 CU) instead of `sol_create_program_address` (~1,500 CU), preserving
/// exact Agave seed limits and off-curve validation.
///
/// <!-- {=pinaPdaSeedContract|trim|linePrefix:"/// ":true} -->
/// Seed-based APIs require deterministic seed ordering.
///
/// Program IDs must stay consistent across derivation and verification.
///
/// When a bump is required, prefer canonical bump derivation.
///
/// Use explicit bumps when needed.<!-- {/pinaPdaSeedContract} -->
///
/// # Examples
///
/// ```
/// use pina::create_program_address;
/// use pina::try_find_program_address;
///
/// let program_id = pina::address!("11111111111111111111111111111111");
/// let seeds: &[&[u8]] = &[b"vault"];
///
/// // First derive the canonical PDA and bump:
/// let (pda, bump) =
/// 	try_find_program_address(seeds, &program_id).unwrap_or_else(|| panic!("no valid PDA"));
///
/// // Then recreate the address using the known bump:
/// let bump_seed = [bump];
/// let recreated = create_program_address(&[b"vault", &bump_seed], &program_id)
/// 	.unwrap_or_else(|e| panic!("failed to recreate: {e:?}"));
/// assert_eq!(pda, recreated);
/// ```
#[inline]
pub fn create_program_address(
	seeds: &[&[u8]],
	program_id: &Address,
) -> Result<Address, ProgramError> {
	#[cfg(any(target_os = "solana", target_arch = "bpf"))]
	{
		crate::pda_sbf::create_program_address(seeds, program_id)
	}

	#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
	{
		validate_pda_seeds(seeds, crate::MAX_SEEDS)?;

		let mut hasher = solana_sha256_hasher::Hasher::default();
		for seed in seeds {
			hasher.hash(seed);
		}
		hasher.hashv(&[program_id.as_ref(), solana_address::PDA_MARKER.as_slice()]);
		let derived = hasher.result().to_bytes();

		if is_on_curve_const(&derived) {
			return Err(ProgramError::InvalidSeeds);
		}

		Ok(Address::new_from_array(derived))
	}
}

/// Returns whether `address` is the program address `seeds` and `bump`
/// derive for `program_id`, without checking that it is off the ed25519
/// curve.
///
/// This hashes the same input as [`create_program_address`] with the
/// `sol_sha256` syscall instead of `sol_create_program_address`, which saves
/// about 1,350 compute units per call. Like [`create_program_address`], it
/// rejects a seed longer than [`MAX_SEED_LEN`](crate::MAX_SEED_LEN): the hash
/// concatenates the seeds, so without that check a 33-byte seed would hash like
/// a 32-byte seed followed by a 1-byte one. The only address it accepts that
/// [`create_program_address`] rejects is an on-curve hash of those inputs.
///
/// That makes it the right check for re-verifying an account the program
/// created at a derived address from the bump it stored: the program created
/// the account through `invoke_signed`, and the runtime only signs for an
/// off-curve address, so the stored bump already derived a valid program
/// address. Use [`create_program_address`] to check a bump a caller supplies,
/// and [`try_find_program_address`] when the bump must be canonical.
///
/// # Examples
///
/// ```
/// use pina::is_derived_address;
/// use pina::try_find_program_address;
///
/// let program_id = pina::address!("11111111111111111111111111111111");
/// let (pda, bump) = try_find_program_address(&[b"vault"], &program_id)
/// 	.unwrap_or_else(|| panic!("no valid PDA"));
///
/// assert!(is_derived_address(&pda, &[b"vault"], bump, &program_id));
/// assert!(!is_derived_address(&pda, &[b"other"], bump, &program_id));
/// ```
#[inline(always)]
pub fn is_derived_address<const N: usize>(
	address: &Address,
	seeds: &[&[u8]; N],
	bump: u8,
	program_id: &Address,
) -> bool {
	const {
		assert!(
			N < crate::MAX_SEEDS,
			"number of seeds must be less than MAX_SEEDS"
		);
	}

	#[cfg(feature = "outlined-spines")]
	{
		is_derived_address_slice(address, seeds.as_slice(), bump, program_id)
	}

	#[cfg(not(feature = "outlined-spines"))]
	{
		#[cfg(any(target_os = "solana", target_arch = "bpf"))]
		{
			crate::pda_sbf::is_derived_address(address, seeds, bump, program_id)
		}

		#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
		{
			if !seeds.iter().all(|seed| seed.len() <= crate::MAX_SEED_LEN) {
				return false;
			}
			let bump_slice = [bump];
			let mut hasher = solana_sha256_hasher::Hasher::default();
			for seed in seeds {
				hasher.hash(seed);
			}
			hasher.hashv(&[
				bump_slice.as_slice(),
				program_id.as_ref(),
				solana_address::PDA_MARKER.as_slice(),
			]);
			hasher.result().to_bytes() == *address.as_array()
		}
	}
}

/// Non-generic slice-backed stored-bump PDA verifier used when
/// `outlined-spines` is enabled.
#[cfg(feature = "outlined-spines")]
#[cfg_attr(any(target_os = "solana", target_arch = "bpf"), inline(always))]
#[cfg_attr(not(any(target_os = "solana", target_arch = "bpf")), inline(never))]
pub(crate) fn is_derived_address_slice(
	address: &Address,
	seeds: &[&[u8]],
	bump: u8,
	program_id: &Address,
) -> bool {
	#[cfg(any(target_os = "solana", target_arch = "bpf"))]
	{
		crate::pda_sbf::is_derived_address_outlined(address, seeds, bump, program_id)
	}

	#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
	{
		if seeds.len() >= crate::MAX_SEEDS
			|| !seeds.iter().all(|seed| seed.len() <= crate::MAX_SEED_LEN)
		{
			return false;
		}
		let bump_slice = [bump];
		let mut hasher = solana_sha256_hasher::Hasher::default();
		for seed in seeds {
			hasher.hash(seed);
		}
		hasher.hashv(&[
			bump_slice.as_slice(),
			program_id.as_ref(),
			solana_address::PDA_MARKER.as_slice(),
		]);
		hasher.result().to_bytes() == *address.as_array()
	}
}

/// Shared out-of-line stored-bump PDA verification spine used when
/// `outlined-spines` is enabled.
#[cfg(feature = "outlined-spines")]
#[inline(never)]
pub(crate) fn verify_stored_bump_pda_outlined(
	address: &Address,
	seeds: &[&[u8]],
	bump: u8,
	program_id: &Address,
) -> crate::ProgramResult {
	if !is_derived_address_slice(address, seeds, bump, program_id) {
		return Err(ProgramError::InvalidSeeds);
	}

	Ok(())
}

/// Shared out-of-line canonical-bump PDA verification spine used when
/// `outlined-spines` is enabled.
#[cfg(feature = "outlined-spines")]
#[inline(never)]
pub(crate) fn verify_canonical_pda_outlined(
	address: &Address,
	seeds: &[&[u8]],
	stored_bump: u8,
	program_id: &Address,
) -> crate::ProgramResult {
	let Some((expected_address, canonical_bump)) = try_find_program_address(seeds, program_id)
	else {
		return Err(ProgramError::InvalidSeeds);
	};
	if address != &expected_address || stored_bump != canonical_bump {
		return Err(ProgramError::InvalidSeeds);
	}

	Ok(())
}

/// Canonical-bump fixed PDA loader backing `#[pda]`'s `load_checked_pda`.
///
/// Inlines identically when `outlined-spines` is disabled and routes canonical
/// address and bump verification through [`verify_canonical_pda_outlined`] when
/// `outlined-spines` is enabled.
#[doc(hidden)]
#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
pub fn __load_checked_pda<'account, T: crate::PinaAccount, const N: usize>(
	account: &'account crate::AccountView,
	seeds: &[&[u8]; N],
	program_id: &Address,
	read_bump: impl FnOnce(&T::Zc) -> u8,
) -> Result<crate::Ref<'account, T::Zc>, ProgramError> {
	let account_view = *account;
	let state = crate::AsAccount::as_account::<T>(account, program_id)?;

	#[cfg(feature = "outlined-spines")]
	{
		verify_canonical_pda_outlined(
			account_view.address(),
			seeds.as_slice(),
			read_bump(&state),
			program_id,
		)?;
	}

	#[cfg(not(feature = "outlined-spines"))]
	{
		let Some((expected_address, canonical_bump)) =
			try_find_program_address(seeds.as_slice(), program_id)
		else {
			return Err(ProgramError::InvalidSeeds);
		};
		if account_view.address() != &expected_address || read_bump(&state) != canonical_bump {
			return Err(ProgramError::InvalidSeeds);
		}
	}

	Ok(state)
}

/// Mutable canonical-bump fixed PDA loader backing `#[pda]`'s
/// `load_checked_pda_mut`.
///
/// Inlines identically when `outlined-spines` is disabled and routes canonical
/// address and bump verification through [`verify_canonical_pda_outlined`] when
/// `outlined-spines` is enabled.
#[doc(hidden)]
#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
pub fn __load_checked_pda_mut<'account, T: crate::PinaAccount, const N: usize>(
	account: &'account mut crate::AccountView,
	seeds: &[&[u8]; N],
	program_id: &Address,
	read_bump: impl FnOnce(&T::Zc) -> u8,
) -> Result<crate::RefMut<'account, T::Zc>, ProgramError> {
	let account_view = *account;
	let state = crate::AsAccount::as_account_mut::<T>(account, program_id)?;

	#[cfg(feature = "outlined-spines")]
	{
		verify_canonical_pda_outlined(
			account_view.address(),
			seeds.as_slice(),
			read_bump(&state),
			program_id,
		)?;
	}

	#[cfg(not(feature = "outlined-spines"))]
	{
		let Some((expected_address, canonical_bump)) =
			try_find_program_address(seeds.as_slice(), program_id)
		else {
			return Err(ProgramError::InvalidSeeds);
		};
		if account_view.address() != &expected_address || read_bump(&state) != canonical_bump {
			return Err(ProgramError::InvalidSeeds);
		}
	}

	Ok(state)
}

/// Stored-bump compact PDA loader backing `#[pda]`'s `with_stored_bump_pda`.
///
/// Inlines identically when `outlined-spines` is disabled and routes PDA
/// verification through [`verify_stored_bump_pda_outlined`] when
/// `outlined-spines` is enabled.
#[cfg(feature = "compact")]
#[doc(hidden)]
#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
pub fn __with_stored_bump_pda<T, R, const N: usize>(
	account: &crate::AccountView,
	seeds: &[&[u8]; N],
	program_id: &Address,
	read_bump: impl FnOnce(&T::Ref<'_>) -> u8,
	use_account: impl FnOnce(T::Ref<'_>) -> Result<R, ProgramError>,
) -> Result<R, ProgramError>
where
	T: crate::PinaCompactAccount,
{
	let account_view = *account;

	crate::AsCompactAccount::with_compact_account::<T, _>(account, program_id, |state| {
		#[cfg(feature = "outlined-spines")]
		{
			verify_stored_bump_pda_outlined(
				account_view.address(),
				seeds.as_slice(),
				read_bump(&state),
				program_id,
			)?;
		}

		#[cfg(not(feature = "outlined-spines"))]
		{
			if !is_derived_address(account_view.address(), seeds, read_bump(&state), program_id) {
				return Err(ProgramError::InvalidSeeds);
			}
		}

		use_account(state)
	})
}

/// Canonical-bump compact PDA loader backing `#[pda]`'s `with_checked_pda`.
///
/// Inlines identically when `outlined-spines` is disabled and routes canonical
/// PDA verification through [`verify_canonical_pda_outlined`] when
/// `outlined-spines` is enabled.
#[cfg(feature = "compact")]
#[doc(hidden)]
#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
pub fn __with_checked_pda<T, R, const N: usize>(
	account: &crate::AccountView,
	seeds: &[&[u8]; N],
	program_id: &Address,
	read_bump: impl FnOnce(&T::Ref<'_>) -> u8,
	use_account: impl FnOnce(T::Ref<'_>) -> Result<R, ProgramError>,
) -> Result<R, ProgramError>
where
	T: crate::PinaCompactAccount,
{
	let account_address = *account.address();

	crate::AsCompactAccount::with_compact_account::<T, _>(account, program_id, |state| {
		#[cfg(feature = "outlined-spines")]
		{
			verify_canonical_pda_outlined(
				&account_address,
				seeds.as_slice(),
				read_bump(&state),
				program_id,
			)?;
		}

		#[cfg(not(feature = "outlined-spines"))]
		{
			let Some((expected_address, canonical_bump)) =
				try_find_program_address(seeds.as_slice(), program_id)
			else {
				return Err(ProgramError::InvalidSeeds);
			};

			if account_address != expected_address || read_bump(&state) != canonical_bump {
				return Err(ProgramError::InvalidSeeds);
			}
		}

		use_account(state)
	})
}

/// Returns whether `address` is the program address `seeds` and `bump`
/// derive for `program_id`, for a seed list whose length is only known at
/// run time, without checking that the address is off the ed25519 curve.
///
/// `inputs` is scratch space for the hash inputs: it must hold at least
/// `seeds.len() + 3` slices. This is the creation builders' counterpart of
/// [`is_derived_address`], used where the account is about to be created
/// through `invoke_signed` with the same seeds and bump. The runtime derives
/// the signer's address with the curve check during that call, so an on-curve
/// hash is still rejected, just by the runtime instead of by this check.
///
/// Like [`is_derived_address`], it rejects a seed longer than
/// [`MAX_SEED_LEN`](crate::MAX_SEED_LEN) before hashing, so the builder
/// returns `InvalidSeeds` for it as it did with `create_program_address`,
/// instead of leaving the rejection to the runtime.
#[cfg(all(
	not(feature = "outlined-spines"),
	not(any(target_os = "solana", target_arch = "bpf"))
))]
#[inline(always)]
pub(crate) fn hashes_to_program_address<'a>(
	address: &Address,
	seeds: &[&'a [u8]],
	bump: &'a [u8; 1],
	program_id: &'a Address,
	inputs: &mut [&'a [u8]],
) -> bool {
	if seeds.iter().any(|seed| seed.len() > crate::MAX_SEED_LEN) {
		return false;
	}

	let seeds_len = seeds.len();
	inputs[..seeds_len].copy_from_slice(seeds);
	inputs[seeds_len] = bump.as_slice();
	inputs[seeds_len + 1] = program_id.as_ref();
	inputs[seeds_len + 2] = solana_address::PDA_MARKER.as_slice();

	sha256_matches_address(&inputs[..seeds_len + 3], address)
}

/// Pure `const fn` Ed25519 prime-field element ($\mathbb{F}_{2^{255}-19}$) in
/// 5 radix-$2^{51}$ limbs, used for compile-time PDA off-curve verification.
#[derive(Clone, Copy)]
struct Fe51([u64; 5]);

impl Fe51 {
	/// Ed25519 curve constant $d = -121665 / 121666 \bmod (2^{255} - 19)$.
	const EDWARDS_D: Self = Self([
		929_955_233_495_203,
		466_365_720_129_213,
		1_662_059_464_998_953,
		2_033_849_074_728_123,
		1_442_794_654_840_575,
	]);
	const MASK: u64 = (1_u64 << 51) - 1;
	const ONE: Self = Self([1, 0, 0, 0, 0]);

	const fn load8(bytes: &[u8; 32], offset: usize) -> u64 {
		u64::from_le_bytes([
			bytes[offset],
			bytes[offset + 1],
			bytes[offset + 2],
			bytes[offset + 3],
			bytes[offset + 4],
			bytes[offset + 5],
			bytes[offset + 6],
			bytes[offset + 7],
		])
	}

	/// Matches `curve25519_dalek`'s `FieldElement51::from_bytes` bit extraction
	/// (clears bit 255 and reduces mod $2^{255} - 19$).
	const fn from_bytes(bytes: &[u8; 32]) -> Self {
		Self([
			Self::load8(bytes, 0) & Self::MASK,
			(Self::load8(bytes, 6) >> 3) & Self::MASK,
			(Self::load8(bytes, 12) >> 6) & Self::MASK,
			(Self::load8(bytes, 19) >> 1) & Self::MASK,
			(Self::load8(bytes, 24) >> 12) & Self::MASK,
		])
	}

	const fn reduce(mut h: [u64; 5]) -> Self {
		let c0 = h[0] >> 51;
		h[0] &= Self::MASK;
		h[1] += c0;
		let c1 = h[1] >> 51;
		h[1] &= Self::MASK;
		h[2] += c1;
		let c2 = h[2] >> 51;
		h[2] &= Self::MASK;
		h[3] += c2;
		let c3 = h[3] >> 51;
		h[3] &= Self::MASK;
		h[4] += c3;
		let c4 = h[4] >> 51;
		h[4] &= Self::MASK;
		h[0] += c4 * 19;
		let c0 = h[0] >> 51;
		h[0] &= Self::MASK;
		h[1] += c0;
		Self(h)
	}

	const fn add(self, rhs: Self) -> Self {
		Self::reduce([
			self.0[0] + rhs.0[0],
			self.0[1] + rhs.0[1],
			self.0[2] + rhs.0[2],
			self.0[3] + rhs.0[3],
			self.0[4] + rhs.0[4],
		])
	}

	const fn sub(self, rhs: Self) -> Self {
		// Add 2p before subtracting so every limb remains positive.
		Self::reduce([
			(self.0[0] + 2 * (Self::MASK - 18)) - rhs.0[0],
			(self.0[1] + 2 * Self::MASK) - rhs.0[1],
			(self.0[2] + 2 * Self::MASK) - rhs.0[2],
			(self.0[3] + 2 * Self::MASK) - rhs.0[3],
			(self.0[4] + 2 * Self::MASK) - rhs.0[4],
		])
	}

	const fn mul(self, rhs: Self) -> Self {
		let a0 = self.0[0] as u128;
		let a1 = self.0[1] as u128;
		let a2 = self.0[2] as u128;
		let a3 = self.0[3] as u128;
		let a4 = self.0[4] as u128;

		let b0 = rhs.0[0] as u128;
		let b1 = rhs.0[1] as u128;
		let b2 = rhs.0[2] as u128;
		let b3 = rhs.0[3] as u128;
		let b4 = rhs.0[4] as u128;

		let b1_19 = b1 * 19;
		let b2_19 = b2 * 19;
		let b3_19 = b3 * 19;
		let b4_19 = b4 * 19;

		let c0 = a0 * b0 + a1 * b4_19 + a2 * b3_19 + a3 * b2_19 + a4 * b1_19;
		let mut c1 = a0 * b1 + a1 * b0 + a2 * b4_19 + a3 * b3_19 + a4 * b2_19;
		let mut c2 = a0 * b2 + a1 * b1 + a2 * b0 + a3 * b4_19 + a4 * b3_19;
		let mut c3 = a0 * b3 + a1 * b2 + a2 * b1 + a3 * b0 + a4 * b4_19;
		let mut c4 = a0 * b4 + a1 * b3 + a2 * b2 + a3 * b1 + a4 * b0;

		let mut h0 = (c0 as u64) & Self::MASK;
		c1 += c0 >> 51;
		let h1 = (c1 as u64) & Self::MASK;
		c2 += c1 >> 51;
		let h2 = (c2 as u64) & Self::MASK;
		c3 += c2 >> 51;
		let h3 = (c3 as u64) & Self::MASK;
		c4 += c3 >> 51;
		let h4 = (c4 as u64) & Self::MASK;
		h0 += ((c4 >> 51) as u64) * 19;

		Self::reduce([h0, h1, h2, h3, h4])
	}

	const fn square(self) -> Self {
		let a0 = self.0[0] as u128;
		let a1 = self.0[1] as u128;
		let a2 = self.0[2] as u128;
		let a3 = self.0[3] as u128;
		let a4 = self.0[4] as u128;

		let a0_2 = a0 * 2;
		let a1_2 = a1 * 2;
		let a3_19 = a3 * 19;
		let a4_19 = a4 * 19;
		let a4_38 = a4_19 * 2;

		let c0 = a0 * a0 + a1 * a4_38 + (a2 * 2) * a3_19;
		let mut c1 = a0_2 * a1 + a2 * a4_38 + a3 * a3_19;
		let mut c2 = a0_2 * a2 + a1 * a1 + a3 * a4_38;
		let mut c3 = a0_2 * a3 + a1_2 * a2 + a4 * a4_19;
		let mut c4 = a0_2 * a4 + a1_2 * a3 + a2 * a2;

		let mut h0 = (c0 as u64) & Self::MASK;
		c1 += c0 >> 51;
		let h1 = (c1 as u64) & Self::MASK;
		c2 += c1 >> 51;
		let h2 = (c2 as u64) & Self::MASK;
		c3 += c2 >> 51;
		let h3 = (c3 as u64) & Self::MASK;
		c4 += c3 >> 51;
		let h4 = (c4 as u64) & Self::MASK;
		h0 += ((c4 >> 51) as u64) * 19;

		Self::reduce([h0, h1, h2, h3, h4])
	}

	const fn canonical(self) -> [u64; 5] {
		// Two reductions guarantee every limb is strictly `< 2^51` even when the
		// first reduction's wrap carry leaves `h[1] == 2^51`.
		let h = Self::reduce(Self::reduce(self.0).0).0;
		let mut t0 = h[0] + 19;
		let mut t1 = h[1] + (t0 >> 51);
		t0 &= Self::MASK;
		let mut t2 = h[2] + (t1 >> 51);
		t1 &= Self::MASK;
		let mut t3 = h[3] + (t2 >> 51);
		t2 &= Self::MASK;
		let t4 = h[4] + (t3 >> 51);
		t3 &= Self::MASK;

		if (t4 >> 51) != 0 {
			[t0, t1, t2, t3, t4 & Self::MASK]
		} else {
			h
		}
	}
}

#[inline(always)]
const fn sub_with_borrow(lhs: u64, rhs: u64, borrow_in: bool) -> (u64, bool) {
	let (diff, underflow) = lhs.overflowing_sub(rhs);
	let (final_diff, borrow_underflow) = diff.overflowing_sub(borrow_in as u64);
	(final_diff, underflow | borrow_underflow)
}

/// Evaluates whether canonical `a` in `[0, p)` is zero or a quadratic residue
/// modulo $p = 2^{255} - 19$ using a branchless binary Jacobi symbol.
///
/// Since $p$ is prime, for any $0 < a < p$ we have $\gcd(a, p) = 1$, so the
/// binary Euclidean loop preserves $\gcd(a, b) = 1$ until reaching `a == 1`.
const fn jacobi_is_non_negative_mod_p(mut a: [u64; 4]) -> bool {
	if (a[0] | a[1] | a[2] | a[3]) == 0 {
		return true;
	}

	let mut b: [u64; 4] = [u64::MAX - 18, u64::MAX, u64::MAX, 0x7FFF_FFFF_FFFF_FFFF];
	// Bit 0 tracks the sign parity (`0` => +1, `1` => -1).
	let mut sign = 0_u64;

	// Strip initial powers of 2 from `a` once before the loop so every later
	// difference `|a - b|` is guaranteed non-zero and even (`tz >= 1`).
	while a[0] == 0 {
		a = [a[1], a[2], a[3], 0];
	}
	let init_tz = a[0].trailing_zeros();
	if init_tz != 0 {
		sign ^= (init_tz as u64) & (b[0].wrapping_add(2) >> 2);
		let rev = 64 - init_tz;
		a[0] = (a[0] >> init_tz) | (a[1] << rev);
		a[1] = (a[1] >> init_tz) | (a[2] << rev);
		a[2] = (a[2] >> init_tz) | (a[3] << rev);
		a[3] >>= init_tz;
	}

	if a[0] == 1 && (a[1] | a[2] | a[3]) == 0 {
		return (sign & 1) == 0;
	}

	while (a[2] | a[3] | b[2] | b[3]) != 0 && !(a[0] == 1 && (a[1] | a[2] | a[3]) == 0) {
		let a_lt_b = if a[3] != b[3] {
			a[3] < b[3]
		} else if a[2] != b[2] {
			a[2] < b[2]
		} else if a[1] != b[1] {
			a[1] < b[1]
		} else {
			a[0] < b[0]
		};

		if a_lt_b {
			sign ^= (a[0] & b[0]) >> 1;
			let tmp = a;
			a = b;
			b = tmp;
		}

		let (d0, b0) = a[0].overflowing_sub(b[0]);
		let (d1, b1) = sub_with_borrow(a[1], b[1], b0);
		let (d2, b2) = sub_with_borrow(a[2], b[2], b1);
		let d3 = a[3].wrapping_sub(b[3]).wrapping_sub(b2 as u64);
		a = [d0, d1, d2, d3];

		while a[0] == 0 {
			a = [a[1], a[2], a[3], 0];
		}
		let tz = a[0].trailing_zeros();
		if tz != 0 {
			sign ^= (tz as u64) & (b[0].wrapping_add(2) >> 2);
			let rev = 64 - tz;
			a[0] = (a[0] >> tz) | (a[1] << rev);
			a[1] = (a[1] >> tz) | (a[2] << rev);
			a[2] = (a[2] >> tz) | (a[3] << rev);
			a[3] >>= tz;
		}
	}

	let mut a128 = (a[0] as u128) | ((a[1] as u128) << 64);
	let mut b128 = (b[0] as u128) | ((b[1] as u128) << 64);

	while a128 != 1 && ((a128 | b128) >> 64) != 0 {
		if a128 < b128 {
			sign ^= ((a128 as u64) & (b128 as u64)) >> 1;
			let tmp = a128;
			a128 = b128;
			b128 = tmp;
		}
		a128 -= b128;
		let tz = a128.trailing_zeros();
		sign ^= (tz as u64) & ((b128 as u64).wrapping_add(2) >> 2);
		a128 >>= tz;
	}

	let mut a64 = a128 as u64;
	let mut b64 = b128 as u64;

	while a64 != 1 {
		if a64 < b64 {
			sign ^= (a64 & b64) >> 1;
			let tmp = a64;
			a64 = b64;
			b64 = tmp;
		}
		a64 -= b64;
		let tz = a64.trailing_zeros();
		sign ^= (tz as u64) & (b64.wrapping_add(2) >> 2);
		a64 >>= tz;
	}

	(sign & 1) == 0
}

/// Pure `const fn` check matching `solana_address::bytes_are_curve_point`
/// (`curve25519_dalek::edwards::CompressedEdwardsY::decompress().is_some()`).
///
/// Since $v = d y^2 + 1 \not\equiv 0 \pmod p$ for all $y \in \mathbb{F}_p$,
/// $x^2 = u / v$ has a root in $\mathbb{F}_p$ iff $u v \equiv 0 \pmod p$ or
/// the Legendre symbol $\left(\frac{u v}{p}\right) = +1$.
pub(crate) const fn is_on_curve_const(bytes: &[u8; 32]) -> bool {
	let y = Fe51::from_bytes(bytes);
	let yy = y.square();
	let u = yy.sub(Fe51::ONE);
	let v = yy.mul(Fe51::EDWARDS_D).add(Fe51::ONE);
	let uv = u.mul(v).canonical();

	let a0 = uv[0] | (uv[1] << 51);
	let a1 = (uv[1] >> 13) | (uv[2] << 38);
	let a2 = (uv[2] >> 26) | (uv[3] << 25);
	let a3 = (uv[3] >> 39) | (uv[4] << 12);

	jacobi_is_non_negative_mod_p([a0, a1, a2, a3])
}

/// Derive a canonical PDA and bump seed at compile time.
///
/// Evaluates the exact same SHA-256 preimage, Ed25519 off-curve check,
/// `255..=1` bump search order, and seed length limits as
/// [`try_find_program_address`], but runs purely in `const` evaluation so
/// programs with constant seeds pay **0 compute units** at runtime.
///
/// Unlike [`try_find_program_address`], which returns `None` both when
/// `seeds.len() >= MAX_SEEDS` and when any seed exceeds `MAX_SEED_LEN`, this
/// helper enforces `N < MAX_SEEDS` via a compile-time `const` assertion (so
/// `N >= MAX_SEEDS` fails compilation rather than returning `None`). Oversized
/// individual seeds (`seed.len() > MAX_SEED_LEN`) and exhausted bump ranges
/// return `None`.
///
/// Only use this in `const` contexts where all seeds and `program_id` are
/// compile-time constants; at runtime, call [`try_find_program_address`] so
/// Solana targets use hardware-accelerated syscalls instead of software SHA-256
/// and field arithmetic.
///
/// # Examples
///
/// ```
/// use pina::Address;
/// use pina::try_find_program_address;
/// use pina::try_find_program_address_const;
///
/// const PROGRAM_ID: Address = pina::address!("11111111111111111111111111111111");
/// const CONFIG_PDA: Option<(Address, u8)> =
/// 	try_find_program_address_const(&[b"config"], &PROGRAM_ID);
///
/// assert_eq!(
/// 	CONFIG_PDA,
/// 	try_find_program_address(&[b"config"], &PROGRAM_ID)
/// );
/// ```
pub const fn try_find_program_address_const<const N: usize>(
	seeds: &[&[u8]; N],
	program_id: &Address,
) -> Option<(Address, u8)> {
	const {
		assert!(
			N < crate::MAX_SEEDS,
			"number of seeds must be less than MAX_SEEDS"
		);
	}

	let mut i = 0;
	while i < N {
		if seeds[i].len() > crate::MAX_SEED_LEN {
			return None;
		}
		i += 1;
	}

	let mut result = None;
	let mut bump = u8::MAX;
	while bump > 0 {
		let candidate = Address::derive_address_const(seeds, Some(bump), program_id);
		if !is_on_curve_const(candidate.as_array()) {
			result = Some((candidate, bump));
			break;
		}
		bump -= 1;
	}

	result
}

/// Derive a canonical PDA and bump seed at compile time, failing compilation
/// in `const` contexts (or panicking if called at runtime) when the seeds are
/// invalid or no bump exists.
///
/// # Panics
///
/// Passing `N >= MAX_SEEDS` always fails compilation (via the `const`
/// assertion in [`try_find_program_address_const`]). An oversized seed
/// (`seed.len() > MAX_SEED_LEN`) or an exhausted bump range fails compilation
/// when evaluated in a `const` context, and panics if invoked at runtime.
///
/// # Examples
///
/// ```
/// use pina::Address;
/// use pina::find_program_address_const;
/// use pina::try_find_program_address;
///
/// const PROGRAM_ID: Address = pina::address!("11111111111111111111111111111111");
/// const CONFIG_PDA: (Address, u8) = find_program_address_const(&[b"config"], &PROGRAM_ID);
///
/// assert_eq!(
/// 	Some(CONFIG_PDA),
/// 	try_find_program_address(&[b"config"], &PROGRAM_ID)
/// );
/// ```
pub const fn find_program_address_const<const N: usize>(
	seeds: &[&[u8]; N],
	program_id: &Address,
) -> (Address, u8) {
	match try_find_program_address_const(seeds, program_id) {
		Some(result) => result,
		None => panic!("could not find program address from seeds"),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn native_find_and_create_program_address_roundtrip() {
		let seeds: &[&[u8]] = &[b"pina-test"];
		let (pda, bump) =
			try_find_program_address(seeds, &crate::system::ID).unwrap_or_else(|| {
				panic!("expected to derive pda");
			});
		let bump_seed = [bump];
		let seeds_with_bump: &[&[u8]] = &[b"pina-test", &bump_seed];
		let recreated = create_program_address(seeds_with_bump, &crate::system::ID)
			.unwrap_or_else(|err| panic!("failed to recreate pda: {err:?}"));

		assert_eq!(pda, recreated);
	}

	/// Seeds are hashed back to back, so a 33-byte seed hashes like a valid
	/// 32-byte seed followed by a 1-byte one. The check must reject it, as
	/// `create_program_address` does, instead of accepting that address.
	#[test]
	fn derived_address_check_rejects_a_seed_longer_than_the_limit() {
		let bytes = [3_u8; 33];
		let split: [&[u8]; 2] = [&bytes[..32], &bytes[32..]];
		let (address, bump) = try_find_program_address(&split, &crate::system::ID)
			.expect("the split seeds derive a program address");
		let bump_seed = [bump];

		assert!(is_derived_address(
			&address,
			&split,
			bump,
			&crate::system::ID
		));
		assert_eq!(
			create_program_address(&[&bytes, &bump_seed], &crate::system::ID),
			Err(ProgramError::InvalidSeeds)
		);
		assert!(!is_derived_address(
			&address,
			&[&bytes],
			bump,
			&crate::system::ID
		));
	}

	/// The hash-only check agrees with `create_program_address` for every
	/// bump that derives a valid program address, and rejects other seeds,
	/// bumps, and program IDs.
	#[test]
	fn derived_address_check_matches_create_program_address() {
		let seeds: [&[u8]; 2] = [b"pina-test", b"derived"];
		let mut checked_bumps = 0;

		for bump in 0..=u8::MAX {
			let bump_seed = [bump];
			let Ok(address) =
				create_program_address(&[seeds[0], seeds[1], &bump_seed], &crate::system::ID)
			else {
				continue;
			};

			assert!(is_derived_address(
				&address,
				&seeds,
				bump,
				&crate::system::ID
			));
			assert!(!is_derived_address(
				&address,
				&seeds,
				bump.wrapping_add(1),
				&crate::system::ID
			));
			assert!(!is_derived_address(
				&address,
				&[seeds[0]],
				bump,
				&crate::system::ID
			));
			assert!(!is_derived_address(
				&address,
				&seeds,
				bump,
				&Address::new_from_array([9; 32])
			));
			checked_bumps += 1;
		}

		assert!(checked_bumps > 0);
	}

	/// For an on-curve hash, `create_program_address` fails while the
	/// hash-only check still matches the hash, which is the one case the two
	/// disagree on.
	#[test]
	fn derived_address_check_skips_only_the_curve_check() {
		let seeds: [&[u8]; 1] = [b"pina-test"];
		let on_curve_bump = (0..=u8::MAX).find(|bump| {
			create_program_address(&[seeds[0], &[*bump]], &crate::system::ID).is_err()
		});
		assert!(on_curve_bump.is_some(), "expected an on-curve bump");
		let on_curve_bump = on_curve_bump.unwrap_or_default();
		let hash = Address::derive_address(&seeds, Some(on_curve_bump), &crate::system::ID);

		assert!(is_derived_address(
			&hash,
			&seeds,
			on_curve_bump,
			&crate::system::ID
		));
	}

	/// Adversarial differential test for `is_on_curve_const` against
	/// `solana_address::bytes_are_curve_point`: covers $y \in \{0, 1, 2, p-1,
	/// p, p+1, p+18, 2^{255}-1\}$ with both sign bits, torsion points,
	/// basepoint, and 500 deterministic hashes.
	#[test]
	fn const_curve_check_matches_solana_address_on_all_edge_cases() {
		// p = 2^255 - 19 = 0x7fff...ffed
		let mut p_minus_1 = [0xFF_u8; 32];
		p_minus_1[0] = 0xEC;
		p_minus_1[31] = 0x7F;

		let mut p_exact = [0xFF_u8; 32];
		p_exact[0] = 0xED;
		p_exact[31] = 0x7F;

		let mut p_plus_1 = [0xFF_u8; 32];
		p_plus_1[0] = 0xEE;
		p_plus_1[31] = 0x7F;

		let mut max_255 = [0xFF_u8; 32];
		max_255[31] = 0x7F;

		let mut zero = [0_u8; 32];
		let mut one = [0_u8; 32];
		one[0] = 1;
		let mut two = [0_u8; 32];
		two[0] = 2;

		// Ed25519 basepoint y = 4/5 mod p.
		let basepoint: [u8; 32] = [
			0x58, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66,
			0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66,
			0x66, 0x66, 0x66, 0x66,
		];
		// Small-order torsion points on Ed25519.
		let torsion_order_4: [u8; 32] = [
			0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
			0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
			0x00, 0x00, 0x00, 0x00,
		];

		let edge_cases = [
			zero,
			one,
			two,
			p_minus_1,
			p_exact,
			p_plus_1,
			max_255,
			basepoint,
			torsion_order_4,
		];

		for base in edge_cases {
			for sign_mask in [0x00_u8, 0x80_u8] {
				let mut candidate = base;
				candidate[31] = (candidate[31] & 0x7F) | sign_mask;
				assert_eq!(
					is_on_curve_const(&candidate),
					solana_address::bytes_are_curve_point(candidate),
					"mismatch on edge point {candidate:02x?}"
				);
			}
		}

		// Deterministic sweep over SHA-256 outputs (bounded under Miri).
		let sweep = if cfg!(miri) { 16_u32 } else { 500_u32 };
		let mut on = 0_usize;
		let mut off = 0_usize;
		for counter in 0_u32..sweep {
			let hash = solana_sha256_hasher::hash(&counter.to_le_bytes()).to_bytes();
			let expected = solana_address::bytes_are_curve_point(hash);
			let actual = is_on_curve_const(&hash);
			assert_eq!(actual, expected, "mismatch on hash {counter}");
			if actual {
				on += 1;
			} else {
				off += 1;
			}
		}
		let min_expected = if cfg!(miri) { 1 } else { 200 };
		assert!(on >= min_expected && off >= min_expected);

		// Confirm zero-hash edge case exercises `y = 0` / `v == 0` paths cleanly.
		zero[0] = 0;
		assert_eq!(
			is_on_curve_const(&zero),
			solana_address::bytes_are_curve_point(zero)
		);

		// Confirm `Fe51::canonical` uniquely normalizes limb-1 carry states
		// (`h[1] == 2^51` when value < p, and all-MASK wrap carry).
		assert_eq!(
			Fe51([0, 1_u64 << 51, 0, 0, 0]).canonical(),
			Fe51([0, 0, 1, 0, 0]).canonical()
		);
		assert_eq!(
			Fe51([Fe51::MASK, 1_u64 << 51, Fe51::MASK, Fe51::MASK, Fe51::MASK]).canonical(),
			Fe51([18, 1, 0, 0, 0]).canonical()
		);

		// Exercise every branch of `jacobi_is_non_negative_mod_p`:
		// zero, powers of 2^64 (whole-limb shifts), quadratic residue/non-residue
		// small values, and all four limb-comparison tie-breakers against `p`.
		assert!(jacobi_is_non_negative_mod_p([0, 0, 0, 0]));
		assert!(jacobi_is_non_negative_mod_p([1, 0, 0, 0]));
		// 2 is a non-residue mod p since p == 5 (mod 8).
		assert!(!jacobi_is_non_negative_mod_p([2, 0, 0, 0]));
		// 2^64 = (2^32)^2, 2^128, 2^192 are squares mod p.
		assert!(jacobi_is_non_negative_mod_p([0, 1, 0, 0]));
		assert!(jacobi_is_non_negative_mod_p([0, 0, 1, 0]));
		assert!(jacobi_is_non_negative_mod_p([0, 0, 0, 1]));
		// Tie-breakers where top 1, 2, or 3 limbs equal `p`'s limbs:
		// `p == 1 (mod 4)`, so `-1 == p - 1` is a square and `-2 == p - 2` is not.
		assert!(jacobi_is_non_negative_mod_p([
			u64::MAX - 19,
			u64::MAX,
			u64::MAX,
			0x7FFF_FFFF_FFFF_FFFF,
		]));
		// Odd `p - 2` matches `p` in limbs 3, 2, 1 so `a[0] < b[0]` breaks the tie.
		assert!(!jacobi_is_non_negative_mod_p([
			u64::MAX - 20,
			u64::MAX,
			u64::MAX,
			0x7FFF_FFFF_FFFF_FFFF,
		]));
		// Matches `p` in limb 3 only (`a[2] != b[2]`) and in limbs 3..=2 (`a[1] != b[1]`).
		let _ = jacobi_is_non_negative_mod_p([1, 0, 1, 0x7FFF_FFFF_FFFF_FFFF]);
		let _ = jacobi_is_non_negative_mod_p([1, 1, u64::MAX, 0x7FFF_FFFF_FFFF_FFFF]);
		// `p - 2^64`: matches `p` in limbs 3, 2, 0 so `b - a = 2^64` triggers
		// the post-subtraction whole-limb shift and early `a == 1` exit.
		// `-2^64 == (-1) * (2^32)^2` is a square mod p since p == 1 (mod 4).
		assert!(jacobi_is_non_negative_mod_p([
			u64::MAX - 18,
			u64::MAX - 1,
			u64::MAX,
			0x7FFF_FFFF_FFFF_FFFF,
		]));

		// Host PDA search matches `solana_address::Address::try_find_program_address`
		// and handles all error / exhaustion boundaries.
		for seed in [
			b"a".as_slice(),
			b"vault",
			b"escrow",
			b"profile-seed-longer-than-block-12345",
		] {
			assert_eq!(
				try_find_program_address(&[seed], &crate::system::ID),
				Address::try_find_program_address(&[seed], &crate::system::ID)
			);
		}
		assert_eq!(
			try_find_program_address(&[&[0_u8; 33]], &crate::system::ID),
			None
		);
		let too_many: [&[u8]; crate::MAX_SEEDS] = [b"s"; crate::MAX_SEEDS];
		assert_eq!(
			try_find_program_address(&too_many, &crate::system::ID),
			None
		);
		assert_eq!(
			host_find_program_address_with_range(&[b"x"], &crate::system::ID, 0),
			None
		);

		#[cfg(feature = "outlined-spines")]
		{
			assert!(!is_derived_address_slice(
				&crate::system::ID,
				&too_many,
				255,
				&crate::system::ID,
			));
			assert_eq!(
				verify_canonical_pda_outlined(
					&crate::system::ID,
					&[&[0_u8; 33]],
					255,
					&crate::system::ID,
				),
				Err(ProgramError::InvalidSeeds)
			);
		}
	}
}
