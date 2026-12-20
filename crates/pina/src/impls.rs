use pinocchio::ProgramResult;

use crate::AccountInfoValidation;
#[cfg(feature = "token")]
use crate::AccountValidation;
use crate::AccountView;
use crate::Address;
use crate::AsAccount;
#[cfg(feature = "compact")]
use crate::AsCompactAccount;
#[cfg(feature = "token")]
use crate::AsTokenAccount;
use crate::ClosableAccount;
use crate::CloseAccountWithRecipient;
#[cfg(feature = "compact")]
use crate::CompactAccountInfoValidation;
use crate::LamportTransfer;
use crate::PinaAccount;
#[cfg(feature = "compact")]
use crate::PinaCompactAccount;
use crate::PinaProgramError;
use crate::ProgramError;
use crate::ReadonlyAccount;
use crate::Ref;
use crate::RefMut;
use crate::SignerAccount;
use crate::WritableAccount;
use crate::WritableSignerAccount;
#[cfg(feature = "token")]
use crate::log;
use crate::log_caller;
use crate::log_failure;

const SYSVAR_ID: Address = crate::address!("Sysvar1111111111111111111111111111111111111");

/// Logs a failure whose static message only restates the error the caller
/// returns.
///
/// The error code already tells a client which check failed, so default builds
/// log nothing: the message would cost deployed size in every program for no
/// extra information. `verbose-logs` builds log the message and its detail,
/// which names the account involved. Messages that disambiguate a shared error
/// code, such as the several causes of `InvalidAccountData`, use
/// [`log_failure!`] and are always logged.
#[cfg(feature = "verbose-logs")]
macro_rules! log_restated_failure {
	($message:literal, $($arg:tt)*) => {{
		log_failure!($message, $($arg)*);
	}};
}

#[cfg(not(feature = "verbose-logs"))]
macro_rules! log_restated_failure {
	($message:literal, $($arg:tt)*) => {{
		let _ = ($($arg)*);
	}};
}

// `AccountView` is a pointer-sized `Copy` handle. Passing it by value through
// these private validators copies only that handle, never the account data.
#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
pub(crate) fn validate_signer(account: AccountView) -> ProgramResult {
	if pinocchio::hint::unlikely(!account.is_signer()) {
		log_restated_failure!(
			"account is missing a required signature",
			"address: {}",
			account.address().as_ref()
		);
		log_caller();

		return Err(ProgramError::MissingRequiredSignature);
	}

	Ok(())
}

#[cfg(feature = "logs")]
#[cold]
#[inline(never)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
pub(crate) fn log_not_writable(account: AccountView) {
	#[cfg(feature = "verbose-logs")]
	{
		solana_program_log::logger::log_message(b"account has not been marked as writable");
		solana_program_log::log!("address: {}", account.address().as_ref());
		log_caller();
	}

	#[cfg(not(feature = "verbose-logs"))]
	{
		let _ = account;
		solana_program_log::logger::log_message(b"account has not been marked as writable");
	}
}

#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
pub(crate) fn validate_writable(account: AccountView) -> ProgramResult {
	if pinocchio::hint::likely(account.is_writable()) {
		return Ok(());
	}

	#[cfg(feature = "logs")]
	log_not_writable(account);

	Err(ProgramError::InvalidAccountData)
}

#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn validate_executable(account: AccountView) -> ProgramResult {
	if pinocchio::hint::likely(executable_matches(account)) {
		return Ok(());
	}

	Err(ProgramError::InvalidAccountData)
}

#[cfg_attr(feature = "verbose-logs", track_caller)]
fn executable_matches(account: AccountView) -> bool {
	if account.executable() {
		return true;
	}

	log_failure!(
		"account is not executable",
		"address: {}",
		account.address().as_ref()
	);
	log_caller();

	false
}

#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn validate_data_len(account: AccountView, len: usize) -> ProgramResult {
	if pinocchio::hint::likely(data_len_matches(account, len)) {
		return Ok(());
	}

	Err(ProgramError::InvalidAccountData)
}

#[cfg_attr(feature = "verbose-logs", track_caller)]
fn data_len_matches(account: AccountView, len: usize) -> bool {
	if account.data_len() == len {
		return true;
	}

	log_failure!(
		"account has an incorrect length",
		"address: {}",
		account.address().as_ref()
	);
	log_caller();

	false
}

#[cfg(feature = "outlined-spines")]
#[cold]
#[inline(never)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn invalid_fixed_account_size_outlined(account: AccountView) -> ProgramError {
	log_restated_failure!(
		"account has an invalid data length for the fixed account type",
		"address: {}",
		account.address().as_ref()
	);
	log_caller();

	PinaProgramError::InvalidAccountSize.into()
}

#[cfg(not(feature = "outlined-spines"))]
#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn validate_fixed_account_size_for<T: PinaAccount>(account: AccountView) -> ProgramResult {
	if pinocchio::hint::unlikely(account.data_len() != size_of::<T::Zc>()) {
		return if const { T::HAS_HISTORICAL_MIGRATIONS } {
			check_stale_resized_account::<T>(account)
		} else {
			log_restated_failure!(
				"account has an invalid data length for the fixed account type",
				"address: {}",
				account.address().as_ref()
			);
			log_caller();

			Err(PinaProgramError::InvalidAccountSize.into())
		};
	}

	Ok(())
}

#[cfg(not(feature = "outlined-spines"))]
#[cold]
#[inline(never)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn check_stale_resized_account<T: PinaAccount>(account: AccountView) -> ProgramResult {
	let data = account.try_borrow()?;
	if T::matches_discriminator(&data) {
		T::require_current_migration_envelope(&data)?;
	}
	log_restated_failure!(
		"account has an invalid data length for the fixed account type",
		"address: {}",
		account.address().as_ref()
	);
	log_caller();

	Err(PinaProgramError::InvalidAccountSize.into())
}

#[cfg(feature = "outlined-spines")]
#[cold]
#[inline(never)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn check_stale_resized_account_error<T: PinaAccount>(account: AccountView) -> ProgramError {
	let data = match account.try_borrow() {
		Ok(data) => data,
		Err(err) => return err,
	};
	if T::matches_discriminator(&data)
		&& let Err(err) = T::require_current_migration_envelope(&data)
	{
		return err;
	}

	invalid_fixed_account_size_outlined(account)
}

#[cfg(feature = "outlined-spines")]
#[inline(always)]
const fn stale_resized_check<T: PinaAccount>() -> Option<fn(AccountView) -> ProgramError> {
	if const { T::HAS_HISTORICAL_MIGRATIONS } {
		Some(check_stale_resized_account_error::<T>)
	} else {
		None
	}
}

#[cfg(feature = "outlined-spines")]
#[inline(never)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn validate_account_header_outlined(
	account: AccountView,
	program_id: &Address,
	expected_len: usize,
	require_writable: bool,
	check_stale: Option<fn(AccountView) -> ProgramError>,
) -> ProgramResult {
	if require_writable {
		validate_writable(account)?;
	}
	validate_owner(account, program_id)?;
	if pinocchio::hint::unlikely(account.data_len() != expected_len) {
		return Err(match check_stale {
			Some(check) => check(account),
			None => invalid_fixed_account_size_outlined(account),
		});
	}

	Ok(())
}

#[cfg(feature = "outlined-spines")]
#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn borrow_account_bytes_outlined<'account>(
	account: &'account AccountView,
	program_id: &Address,
	expected_len: usize,
	check_stale: Option<fn(AccountView) -> ProgramError>,
) -> Result<Ref<'account, [u8]>, ProgramError> {
	validate_account_header_outlined(*account, program_id, expected_len, false, check_stale)?;
	account.try_borrow()
}

#[cfg(feature = "outlined-spines")]
#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn borrow_account_bytes_mut_outlined<'account>(
	account: &'account mut AccountView,
	program_id: &Address,
	expected_len: usize,
	check_stale: Option<fn(AccountView) -> ProgramError>,
) -> Result<RefMut<'account, [u8]>, ProgramError> {
	validate_account_header_outlined(*account, program_id, expected_len, true, check_stale)?;
	account.try_borrow_mut()
}

#[cfg(all(feature = "outlined-spines", feature = "compact"))]
#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn borrow_owned_bytes_outlined<'account>(
	account: &'account AccountView,
	program_id: &Address,
) -> Result<Ref<'account, [u8]>, ProgramError> {
	validate_owner(*account, program_id)?;
	account.try_borrow()
}

#[cfg(all(feature = "outlined-spines", feature = "compact"))]
#[inline(never)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn update_compact_bytes_outlined(
	account: &mut AccountView,
	program_id: &Address,
	update: &mut dyn FnMut(&mut [u8]) -> Result<usize, ProgramError>,
) -> Result<usize, ProgramError> {
	validate_writable(*account)?;
	validate_owner(*account, program_id)?;
	let mut data = account.try_borrow_mut()?;

	update(&mut data)
}

#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn validate_empty(account: AccountView) -> ProgramResult {
	if pinocchio::hint::unlikely(!account.is_data_empty()) {
		log_restated_failure!(
			"account is not empty",
			"address: {}",
			account.address().as_ref()
		);
		log_caller();

		return Err(ProgramError::AccountAlreadyInitialized);
	}

	Ok(())
}

#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn validate_not_empty(account: AccountView) -> ProgramResult {
	if pinocchio::hint::unlikely(account.is_data_empty()) {
		log_restated_failure!(
			"account is empty",
			"address: {}",
			account.address().as_ref()
		);
		log_caller();

		return Err(ProgramError::UninitializedAccount);
	}

	Ok(())
}

#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn validate_program(account: AccountView, program_id: &Address) -> ProgramResult {
	if pinocchio::hint::likely(program_matches(account, program_id)) {
		return Ok(());
	}

	Err(ProgramError::InvalidAccountData)
}

#[cfg_attr(feature = "verbose-logs", track_caller)]
fn program_matches(account: AccountView, program_id: &Address) -> bool {
	address_matches(account, program_id) && executable_matches(account)
}

#[cfg_attr(feature = "verbose-logs", track_caller)]
fn validate_type<T: PinaAccount>(account: AccountView, program_id: &Address) -> ProgramResult {
	#[cfg(feature = "outlined-spines")]
	let data = borrow_account_bytes_outlined(
		&account,
		program_id,
		size_of::<T::Zc>(),
		stale_resized_check::<T>(),
	)?;

	#[cfg(not(feature = "outlined-spines"))]
	let data = {
		validate_owner(account, program_id)?;
		validate_fixed_account_size_for::<T>(account)?;

		account.try_borrow()?
	};

	if !T::matches_discriminator(&data) {
		log_failure!(
			"account has an invalid discriminator",
			"address: {}",
			account.address().as_ref()
		);
		log_caller();

		return Err(PinaProgramError::InvalidDiscriminator.into());
	}

	T::require_current_migration_envelope(&data)?;

	#[cfg(not(feature = "validation"))]
	{
		if <T as crate::PinaPodFixed>::validate_exact(&data).is_err() {
			log_failure!(
				"account contains invalid zero-copy account data",
				"address: {}",
				account.address().as_ref()
			);
			log_caller();

			return Err(ProgramError::InvalidAccountData);
		}

		Ok(())
	}

	#[cfg(feature = "validation")]
	{
		let value = <T as crate::PinaPodFixed>::read_exact(&data).map_err(|_| {
			log_failure!(
				"account contains invalid zero-copy account data",
				"address: {}",
				account.address().as_ref()
			);
			log_caller();

			ProgramError::InvalidAccountData
		})?;

		T::validate_account_value(value)
	}
}

#[cfg_attr(feature = "verbose-logs", track_caller)]
#[cfg(feature = "compact")]
fn validate_compact_type<T: PinaCompactAccount>(
	account: AccountView,
	program_id: &Address,
) -> ProgramResult {
	#[cfg(feature = "outlined-spines")]
	let data = borrow_owned_bytes_outlined(&account, program_id)?;

	#[cfg(not(feature = "outlined-spines"))]
	let data = {
		validate_owner(account, program_id)?;
		account.try_borrow()?
	};

	T::validate_account_data(&data)
}

#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn validate_sysvar(account: AccountView, sysvar_id: &Address) -> ProgramResult {
	validate_owner(account, &SYSVAR_ID)?;
	validate_address(account, sysvar_id)
}

#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
pub(crate) fn validate_owner(account: AccountView, owner: &Address) -> ProgramResult {
	if pinocchio::hint::likely(owner_matches(account, owner)) {
		return Ok(());
	}

	Err(ProgramError::InvalidAccountOwner)
}

#[cfg_attr(feature = "verbose-logs", track_caller)]
fn owner_matches(account: AccountView, owner: &Address) -> bool {
	if pinocchio::hint::likely(account.owned_by(owner)) {
		return true;
	}

	log_restated_failure!(
		"account has an invalid owner",
		"address: {} has invalid owner: {}, required: {}",
		account.address().as_ref(),
		account.owner().as_ref(),
		owner.as_ref()
	);
	log_caller();

	false
}

#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn validate_owners(account: AccountView, owners: &[Address]) -> ProgramResult {
	if pinocchio::hint::likely(owners_match(account, owners)) {
		return Ok(());
	}

	Err(ProgramError::InvalidAccountOwner)
}

#[inline(never)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn owners_match(account: AccountView, owners: &[Address]) -> bool {
	if owners.iter().any(|owner| account.owned_by(owner)) {
		return true;
	}

	log_restated_failure!(
		"account has an invalid owner",
		"address: {} has invalid owner: {}",
		account.address().as_ref(),
		account.owner().as_ref(),
	);
	log_caller();

	false
}

#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn validate_address(account: AccountView, addr: &Address) -> ProgramResult {
	if pinocchio::hint::likely(address_matches(account, addr)) {
		return Ok(());
	}

	Err(ProgramError::InvalidAccountData)
}

#[cfg(feature = "logs")]
#[cold]
#[inline(never)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
pub(crate) fn log_invalid_address(account: AccountView, addr: &Address) {
	log_failure!(
		"account address is invalid",
		"address: {} is invalid, expected: {}",
		account.address().as_ref(),
		addr.as_ref()
	);
	log_caller();
}

/// Compares `account`'s address with `addr` and logs a mismatch.
///
/// This returns `bool` rather than [`ProgramResult`] so it can stay out of
/// line while its always-inlined callers build `InvalidAccountData` as a
/// constant at each call site. An out-of-line `ProgramResult` comes back
/// through memory, where neither the caller nor the entrypoint's error
/// conversion can see which error it holds.
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn address_matches(account: AccountView, addr: &Address) -> bool {
	let matches = account.address() == addr;
	#[cfg(feature = "logs")]
	if pinocchio::hint::unlikely(!matches) {
		log_invalid_address(account, addr);
	}

	matches
}

#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn validate_addresses(account: AccountView, addresses: &[Address]) -> ProgramResult {
	if pinocchio::hint::likely(addresses_match(account, addresses)) {
		return Ok(());
	}

	Err(ProgramError::InvalidAccountData)
}

#[cfg_attr(feature = "verbose-logs", track_caller)]
fn addresses_match(account: AccountView, addresses: &[Address]) -> bool {
	if addresses.contains(account.address()) {
		return true;
	}

	log_failure!(
		"account address is invalid",
		"address: {} is invalid",
		account.address().as_ref()
	);
	log_caller();

	false
}

#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn validate_seeds(account: AccountView, seeds: &[&[u8]], program_id: &Address) -> ProgramResult {
	validate_canonical_bump(account, seeds, program_id).map(|_| ())
}

#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn validate_seeds_with_bump(
	account: AccountView,
	seeds: &[&[u8]],
	program_id: &Address,
) -> ProgramResult {
	if pinocchio::hint::likely(seeds_with_bump_match(account, seeds, program_id)) {
		return Ok(());
	}

	Err(ProgramError::InvalidSeeds)
}

#[cfg_attr(feature = "verbose-logs", track_caller)]
#[cfg_attr(not(feature = "logs"), allow(clippy::needless_bool))]
fn seeds_with_bump_match(account: AccountView, seeds: &[&[u8]], program_id: &Address) -> bool {
	#[cfg(any(target_os = "solana", target_arch = "bpf"))]
	{
		crate::pda_sbf::seeds_with_bump_match(account, seeds, program_id)
	}

	#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
	{
		let pda = match crate::create_program_address(seeds, program_id) {
			Ok(pda) => pda,
			Err(_error) => {
				log_failure!("could not create a PDA for the provided seeds and bump");
				log_caller();

				return false;
			}
		};

		if account.address() == &pda {
			return true;
		}

		#[cfg(feature = "logs")]
		log_invalid_address(account, &pda);

		false
	}
}

pub(crate) const INVALID_CANONICAL_BUMP: u16 = u16::MAX;

#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn validate_canonical_bump(
	account: AccountView,
	seeds: &[&[u8]],
	program_id: &Address,
) -> Result<u8, ProgramError> {
	let bump = canonical_bump_matches(account, seeds, program_id);
	if pinocchio::hint::unlikely(bump == INVALID_CANONICAL_BUMP) {
		return Err(ProgramError::InvalidSeeds);
	}

	Ok(bump as u8)
}

#[cfg_attr(feature = "verbose-logs", track_caller)]
fn canonical_bump_matches(account: AccountView, seeds: &[&[u8]], program_id: &Address) -> u16 {
	#[cfg(any(target_os = "solana", target_arch = "bpf"))]
	{
		crate::pda_sbf::canonical_bump_matches(account, seeds, program_id)
	}

	#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
	{
		let Some((pda, bump)) = crate::try_find_program_address(seeds, program_id) else {
			log_failure!(
				"could not find a program address from the provided seeds",
				"could not find program address from seeds with program id: {}",
				program_id.as_ref()
			);
			log_caller();

			return INVALID_CANONICAL_BUMP;
		};

		if pinocchio::hint::likely(account.address() == &pda) {
			return u16::from(bump);
		}

		#[cfg(feature = "logs")]
		log_invalid_address(account, &pda);

		INVALID_CANONICAL_BUMP
	}
}

#[cfg(feature = "token")]
#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
#[cfg_attr(
	all(
		any(target_os = "solana", target_arch = "bpf"),
		not(feature = "verbose-logs")
	),
	allow(unreachable_code)
)]
fn validate_associated_token_address(
	account: AccountView,
	wallet: &Address,
	mint: &Address,
	token_program: &Address,
) -> ProgramResult {
	#[cfg(all(
		any(target_os = "solana", target_arch = "bpf"),
		not(feature = "verbose-logs")
	))]
	return crate::pda_sbf::validate_associated_token_address(account, wallet, mint, token_program);

	let Some((ata_address, _bump)) =
		crate::try_get_associated_token_address(wallet, mint, token_program)
	else {
		log_failure!(
			"could not find the associated token address",
			"could not find associated token address for wallet: {}, mint: {}",
			wallet.as_ref(),
			mint.as_ref(),
		);
		log_caller();

		return Err(ProgramError::InvalidSeeds);
	};

	if ata_address.eq(account.address()) {
		return Ok(());
	}

	log_failure!(
		"account is not the expected associated token address",
		"address: {} is invalid, expected associated token address: {}",
		account.address().as_ref(),
		ata_address.as_ref()
	);
	log_caller();

	Err(ProgramError::InvalidSeeds)
}

macro_rules! account_view_of {
	(raw, $this:ident) => {
		*$this
	};
	(handle, $this:ident) => {
		*$this.as_unchecked_account_view()
	};
}

macro_rules! impl_account_info_validation {
	($mode:ident; $($lt:lifetime),+; $type:ty) => {
		impl<$($lt),+> AccountInfoValidation for $type {
			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_signer(self) -> Result<Self, ProgramError> {
				validate_signer(account_view_of!($mode, self))?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_writable(self) -> Result<Self, ProgramError> {
				validate_writable(account_view_of!($mode, self))?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_executable(self) -> Result<Self, ProgramError> {
				validate_executable(account_view_of!($mode, self))?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_data_len(self, len: usize) -> Result<Self, ProgramError> {
				validate_data_len(account_view_of!($mode, self), len)?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_empty(self) -> Result<Self, ProgramError> {
				validate_empty(account_view_of!($mode, self))?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_not_empty(self) -> Result<Self, ProgramError> {
				validate_not_empty(account_view_of!($mode, self))?;

				Ok(self)
			}

			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_type<T: PinaAccount>(
				self,
				program_id: &Address,
			) -> Result<Self, ProgramError> {
				validate_type::<T>(account_view_of!($mode, self), program_id)?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_program(self, program_id: &Address) -> Result<Self, ProgramError> {
				validate_program(account_view_of!($mode, self), program_id)?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_sysvar(self, sysvar_id: &Address) -> Result<Self, ProgramError> {
				validate_sysvar(account_view_of!($mode, self), sysvar_id)?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_address(self, address: &Address) -> Result<Self, ProgramError> {
				validate_address(account_view_of!($mode, self), address)?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_addresses(self, addresses: &[Address]) -> Result<Self, ProgramError> {
				validate_addresses(account_view_of!($mode, self), addresses)?;

				Ok(self)
			}

			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_owner(self, owner: &Address) -> Result<Self, ProgramError> {
				validate_owner(account_view_of!($mode, self), owner)?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_owners(self, owners: &[Address]) -> Result<Self, ProgramError> {
				validate_owners(account_view_of!($mode, self), owners)?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_seeds(
				self,
				seeds: &[&[u8]],
				program_id: &Address,
			) -> Result<Self, ProgramError> {
				validate_seeds(account_view_of!($mode, self), seeds, program_id)?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_seeds_with_bump(
				self,
				seeds: &[&[u8]],
				program_id: &Address,
			) -> Result<Self, ProgramError> {
				validate_seeds_with_bump(account_view_of!($mode, self), seeds, program_id)?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_canonical_bump(
				self,
				seeds: &[&[u8]],
				program_id: &Address,
			) -> Result<u8, ProgramError> {
				validate_canonical_bump(account_view_of!($mode, self), seeds, program_id)
			}

			#[cfg(feature = "token")]
			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_associated_token_address(
				self,
				wallet: &Address,
				mint: &Address,
				token_program: &Address,
			) -> Result<Self, ProgramError> {
				validate_associated_token_address(
					account_view_of!($mode, self),
					wallet,
					mint,
					token_program,
				)?;

				Ok(self)
			}
		}

		#[cfg(feature = "compact")]
		impl<$($lt),+> CompactAccountInfoValidation for $type {
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_compact_type<T: PinaCompactAccount>(
				self,
				program_id: &Address,
			) -> Result<Self, ProgramError> {
				validate_compact_type::<T>(account_view_of!($mode, self), program_id)?;

				Ok(self)
			}
		}
	};
}

impl_account_info_validation!(raw; 'a; &'a AccountView);
impl_account_info_validation!(raw; 'a; &'a mut AccountView);
impl_account_info_validation!(handle; 'a, 'b; &'a ReadonlyAccount<'b>);
impl_account_info_validation!(handle; 'a, 'b; &'a WritableAccount<'b>);
impl_account_info_validation!(handle; 'a, 'b; &'a mut WritableAccount<'b>);
impl_account_info_validation!(handle; 'a, 'b; &'a SignerAccount<'b>);
impl_account_info_validation!(handle; 'a, 'b; &'a WritableSignerAccount<'b>);
impl_account_info_validation!(handle; 'a, 'b; &'a mut WritableSignerAccount<'b>);

impl AsAccount for AccountView {
	#[cfg_attr(feature = "verbose-logs", track_caller)]
	fn as_account<T>(&self, program_id: &Address) -> Result<Ref<'_, T::Zc>, ProgramError>
	where
		T: PinaAccount,
	{
		#[cfg(feature = "outlined-spines")]
		let data = borrow_account_bytes_outlined(
			self,
			program_id,
			size_of::<T::Zc>(),
			stale_resized_check::<T>(),
		)?;

		#[cfg(not(feature = "outlined-spines"))]
		let data = {
			self.assert_owner(program_id)?;
			validate_fixed_account_size_for::<T>(*self)?;

			self.try_borrow()?
		};

		Ref::try_map(data, |data| T::try_from_bytes(data)).map_err(|(_guard, error)| error)
	}

	#[cfg_attr(feature = "verbose-logs", track_caller)]
	fn as_account_mut<T>(&mut self, program_id: &Address) -> Result<RefMut<'_, T::Zc>, ProgramError>
	where
		T: PinaAccount,
	{
		#[cfg(feature = "outlined-spines")]
		let data = borrow_account_bytes_mut_outlined(
			self,
			program_id,
			size_of::<T::Zc>(),
			stale_resized_check::<T>(),
		)?;

		#[cfg(not(feature = "outlined-spines"))]
		let data = {
			self.assert_writable()?.assert_owner(program_id)?;
			validate_fixed_account_size_for::<T>(*self)?;

			self.try_borrow_mut()?
		};

		RefMut::try_map(data, |data| T::try_from_bytes_mut(data)).map_err(|(_guard, error)| error)
	}
}

/// Inlined fixed-account loader used by `#[pda]`'s `load_pda` so LLVM folds
/// redundant route-level checks without forcing `#[inline(always)]` onto direct
/// `AsAccount::as_account` callers in large non-PDA handlers.
#[doc(hidden)]
#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
pub fn __load_account_inlined<'account, T: PinaAccount>(
	account: &'account AccountView,
	program_id: &Address,
) -> Result<Ref<'account, T::Zc>, ProgramError> {
	#[cfg(feature = "outlined-spines")]
	let data = borrow_account_bytes_outlined(
		account,
		program_id,
		size_of::<T::Zc>(),
		stale_resized_check::<T>(),
	)?;

	#[cfg(not(feature = "outlined-spines"))]
	let data = {
		validate_owner(*account, program_id)?;
		validate_fixed_account_size_for::<T>(*account)?;

		account.try_borrow()?
	};

	Ref::try_map(data, |data| T::try_from_bytes(data)).map_err(|(_guard, error)| error)
}

/// Inlined mutable fixed-account loader used by `#[pda]`'s `load_pda_mut` so
/// LLVM folds redundant writability checks after prechecked dispatch routes
/// without forcing `#[inline(always)]` onto direct `AsAccount::as_account_mut`
/// callers in large handlers.
#[doc(hidden)]
#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
pub fn __load_account_mut_inlined<'account, T: PinaAccount>(
	account: &'account mut AccountView,
	program_id: &Address,
) -> Result<RefMut<'account, T::Zc>, ProgramError> {
	#[cfg(feature = "outlined-spines")]
	let data = borrow_account_bytes_mut_outlined(
		account,
		program_id,
		size_of::<T::Zc>(),
		stale_resized_check::<T>(),
	)?;

	#[cfg(not(feature = "outlined-spines"))]
	let data = {
		validate_writable(*account)?;
		validate_owner(*account, program_id)?;
		validate_fixed_account_size_for::<T>(*account)?;

		account.try_borrow_mut()?
	};

	RefMut::try_map(data, |data| T::try_from_bytes_mut(data)).map_err(|(_guard, error)| error)
}

/// Re-establishes for the optimizer that `account` is still owned by
/// `program_id`, has `expected_data_len`, and (when `ASSUME_WRITABLE` is true)
/// is writable after a read-only syscall (such as `sol_sha256` inside PDA
/// verification) that LLVM must otherwise treat as clobbering all memory.
///
/// Uses branchless per-word `assert_unchecked` calls so every load is purely
/// ephemeral and dead-eliminated when no subsequent check reads `owner`,
/// `data_len`, or `is_writable`.
///
/// # Safety
///
/// Caller must have verified `account.owned_by(program_id)`,
/// `account.data_len() == expected_data_len`, and (when `ASSUME_WRITABLE` is
/// true) `account.is_writable()`, with no intervening mutation to `account`'s
/// header.
#[inline(always)]
#[allow(unsafe_code)]
unsafe fn assume_account_owner_and_writable<const ASSUME_WRITABLE: bool>(
	account: AccountView,
	program_id: &Address,
	expected_data_len: usize,
) {
	// SAFETY: Upheld by caller. Both `(*account.account_ptr()).owner` and
	// `program_id` point to `ADDRESS_BYTES` (32) valid bytes.
	unsafe {
		if const { ASSUME_WRITABLE } {
			core::hint::assert_unchecked(account.is_writable());
		}
		core::hint::assert_unchecked(account.data_len() == expected_data_len);
		let owner_ptr = (&raw const (*account.account_ptr()).owner).cast::<[u8; 8]>();
		let expected_ptr = program_id.as_array().as_ptr().cast::<[u8; 8]>();
		core::hint::assert_unchecked(
			u64::from_ne_bytes(owner_ptr.read()) == u64::from_ne_bytes(expected_ptr.read()),
		);
		core::hint::assert_unchecked(
			u64::from_ne_bytes(owner_ptr.add(1).read())
				== u64::from_ne_bytes(expected_ptr.add(1).read()),
		);
		core::hint::assert_unchecked(
			u64::from_ne_bytes(owner_ptr.add(2).read())
				== u64::from_ne_bytes(expected_ptr.add(2).read()),
		);
		core::hint::assert_unchecked(
			u64::from_ne_bytes(owner_ptr.add(3).read())
				== u64::from_ne_bytes(expected_ptr.add(3).read()),
		);
	}
}

/// Inlined stored-bump PDA loader used by `#[pda]`'s `load_pda`.
///
/// Validates ownership, fixed size, borrow, discriminator, and stored-bump PDA
/// derivation, then re-establishes the verified owner and size facts across
/// `is_derived_address` so subsequent operations such as `close_account_zeroed`
/// do not re-verify the 32-byte owner or `data_len`.
#[doc(hidden)]
#[inline(always)]
#[allow(unsafe_code)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
pub fn __load_pda_inlined<'account, T: PinaAccount, const N: usize>(
	account: &'account AccountView,
	seeds: &[&[u8]; N],
	program_id: &Address,
	read_bump: impl FnOnce(&T::Zc) -> u8,
) -> Result<Ref<'account, T::Zc>, ProgramError> {
	let account_view = *account;
	let state = __load_account_inlined::<T>(account, program_id)?;
	let bump = read_bump(&state);
	#[cfg(feature = "outlined-spines")]
	crate::pda::verify_stored_bump_pda_outlined(
		account_view.address(),
		seeds.as_slice(),
		bump,
		program_id,
	)?;
	#[cfg(not(feature = "outlined-spines"))]
	if !crate::is_derived_address(account_view.address(), seeds, bump, program_id) {
		return Err(ProgramError::InvalidSeeds);
	}
	// SAFETY: `__load_account_inlined` verified `account_view.owned_by(program_id)`
	// and `account_view.data_len() == size_of::<T::Zc>()` and holds an active
	// borrow (`state`) preventing any safe mutation of `account_view`'s header
	// during `read_bump`; `account` is a shared reference and
	// `is_derived_address` only reads memory and hashes into a stack-local
	// digest, so `*account` still points to the same `RuntimeAccount`.
	unsafe {
		core::hint::assert_unchecked(account.account_ptr() == account_view.account_ptr());
		assume_account_owner_and_writable::<false>(account_view, program_id, size_of::<T::Zc>());
	}
	Ok(state)
}

/// Inlined mutable stored-bump PDA loader used by `#[pda]`'s `load_pda_mut`.
///
/// Validates writability, ownership, fixed size, mutable borrow, discriminator,
/// and stored-bump PDA derivation, then re-establishes the verified owner,
/// size, and writability facts across `is_derived_address` so subsequent
/// operations such as `send_owned` do not re-verify the 32-byte owner or
/// `is_writable`.
#[doc(hidden)]
#[inline(always)]
#[allow(unsafe_code)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
pub fn __load_pda_mut_inlined<'account, T: PinaAccount, const N: usize>(
	account: &'account mut AccountView,
	seeds: &[&[u8]; N],
	program_id: &Address,
	read_bump: impl FnOnce(&T::Zc) -> u8,
) -> Result<RefMut<'account, T::Zc>, ProgramError> {
	let account_view = *account;
	let state = __load_account_mut_inlined::<T>(account, program_id)?;
	let bump = read_bump(&state);
	#[cfg(feature = "outlined-spines")]
	crate::pda::verify_stored_bump_pda_outlined(
		account_view.address(),
		seeds.as_slice(),
		bump,
		program_id,
	)?;
	#[cfg(not(feature = "outlined-spines"))]
	if !crate::is_derived_address(account_view.address(), seeds, bump, program_id) {
		return Err(ProgramError::InvalidSeeds);
	}
	// SAFETY: `__load_account_mut_inlined` verified `account_view.is_writable()`,
	// `account_view.owned_by(program_id)`, and
	// `account_view.data_len() == size_of::<T::Zc>()` and holds an active
	// mutable borrow (`state`) preventing any safe mutation of `account_view`'s
	// header during `read_bump`; `is_derived_address` only reads memory and
	// hashes into a stack-local digest.
	unsafe {
		assume_account_owner_and_writable::<true>(account_view, program_id, size_of::<T::Zc>());
	}
	Ok(state)
}

#[cfg(feature = "compact")]
impl AsCompactAccount for AccountView {
	#[cfg_attr(feature = "verbose-logs", track_caller)]
	fn with_compact_account<T, R>(
		&self,
		program_id: &Address,
		use_account: impl FnOnce(T::Ref<'_>) -> Result<R, ProgramError>,
	) -> Result<R, ProgramError>
	where
		T: PinaCompactAccount,
	{
		#[cfg(feature = "outlined-spines")]
		let data = borrow_owned_bytes_outlined(self, program_id)?;

		#[cfg(not(feature = "outlined-spines"))]
		let data = {
			self.assert_owner(program_id)?;
			self.try_borrow()?
		};

		let account = T::try_from_bytes(&data)?;

		use_account(account)
	}

	#[cfg_attr(feature = "verbose-logs", track_caller)]
	fn update_compact_account<T>(
		&mut self,
		program_id: &Address,
		patch: &T::Patch<'_>,
	) -> Result<usize, ProgramError>
	where
		T: PinaCompactAccount,
	{
		#[cfg(feature = "outlined-spines")]
		{
			update_compact_bytes_outlined(self, program_id, &mut |data| T::update(data, patch))
		}

		#[cfg(not(feature = "outlined-spines"))]
		{
			self.assert_writable()?.assert_owner(program_id)?;
			let mut data = self.try_borrow_mut()?;

			T::update(&mut data, patch)
		}
	}
}

/// Implements `AccountValidation` for a token-related type. All four assertion
/// methods follow the same pattern: check the condition, log on failure, and
/// return the appropriate error.
#[cfg(feature = "token")]
macro_rules! impl_account_validation {
	($type:ty, $label:literal) => {
		impl AccountValidation for $type {
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert<F>(&self, condition: F) -> Result<&Self, ProgramError>
			where
				F: Fn(&Self) -> bool,
			{
				if !condition(self) {
					log!($label);
					log_caller();

					return Err(ProgramError::InvalidAccountData);
				}

				Ok(self)
			}

			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_msg<F>(&self, condition: F, log: &str) -> Result<&Self, ProgramError>
			where
				F: Fn(&Self) -> bool,
			{
				crate::assert(condition(self), ProgramError::InvalidAccountData, log)?;

				Ok(self)
			}

			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_mut<F>(&mut self, condition: F) -> Result<&mut Self, ProgramError>
			where
				F: Fn(&Self) -> bool,
			{
				if !condition(self) {
					log!($label);
					log_caller();

					return Err(ProgramError::InvalidAccountData);
				}

				Ok(self)
			}

			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_mut_msg<F>(
				&mut self,
				condition: F,
				log: &str,
			) -> Result<&mut Self, ProgramError>
			where
				F: Fn(&Self) -> bool,
			{
				crate::assert(condition(self), ProgramError::InvalidAccountData, log)?;

				Ok(self)
			}
		}
	};
}

#[cfg(feature = "token")]
impl_account_validation!(crate::token::state::Mint, "Mint account data is invalid");

#[cfg(feature = "token")]
impl_account_validation!(
	crate::token_2022::state::Mint,
	"Mint account data is invalid"
);

#[cfg(feature = "token")]
impl_account_validation!(
	crate::token::state::TokenAccount,
	"Token account data is invalid"
);

#[cfg(feature = "token")]
impl_account_validation!(
	crate::token_2022::state::TokenAccount,
	"Token account data is invalid"
);

#[cfg(feature = "token")]
impl AsTokenAccount for AccountView {
	#[inline]
	#[cfg_attr(feature = "verbose-logs", track_caller)]
	fn as_token_mint(&self) -> Result<Ref<'_, crate::token::state::Mint>, ProgramError> {
		crate::token::state::Mint::from_account_view(self)
	}

	#[inline]
	#[cfg_attr(feature = "verbose-logs", track_caller)]
	fn as_token_mint_for_program(
		&self,
		token_program: &Address,
	) -> Result<crate::token::UncheckedTokenMintRef<'_>, ProgramError> {
		crate::token::UncheckedTokenMintRef::from_account_view(self, token_program)
	}

	#[inline]
	#[cfg_attr(feature = "verbose-logs", track_caller)]
	fn as_token_account(&self) -> Result<Ref<'_, crate::token::state::TokenAccount>, ProgramError> {
		crate::token::state::TokenAccount::from_account_view(self)
	}

	#[inline]
	#[cfg_attr(feature = "verbose-logs", track_caller)]
	fn as_token_account_for_program(
		&self,
		token_program: &Address,
	) -> Result<crate::token::UncheckedTokenAccountRef<'_>, ProgramError> {
		crate::token::UncheckedTokenAccountRef::from_account_view(self, token_program)
	}

	#[inline]
	#[cfg_attr(feature = "verbose-logs", track_caller)]
	fn as_token_2022_mint(
		&self,
	) -> Result<crate::token::UncheckedToken2022MintRef<'_>, ProgramError> {
		crate::token::UncheckedToken2022MintRef::from_account_view(self)
	}

	#[inline]
	#[cfg_attr(feature = "verbose-logs", track_caller)]
	fn as_token_2022_account(
		&self,
	) -> Result<crate::token::UncheckedToken2022AccountRef<'_>, ProgramError> {
		crate::token::UncheckedToken2022AccountRef::from_account_view(self)
	}

	#[cfg_attr(feature = "verbose-logs", track_caller)]
	#[inline(always)]
	fn as_associated_token_account(
		&self,
		wallet: &Address,
		mint: &Address,
		token_program: &Address,
	) -> Result<crate::token::UncheckedTokenAccountRef<'_>, ProgramError> {
		self.assert_associated_token_address(wallet, mint, token_program)?;
		let token_account =
			crate::token::UncheckedTokenAccountRef::from_account_view(self, token_program)?;

		if pinocchio::hint::unlikely(
			token_account.inner_owner() != wallet || token_account.inner_mint() != mint,
		) {
			#[cfg(feature = "logs")]
			log_invalid_ata_state();

			return Err(ProgramError::InvalidAccountData);
		}

		Ok(token_account)
	}
}

#[cfg(all(feature = "token", feature = "logs"))]
#[cold]
#[inline(never)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn log_invalid_ata_state() {
	log!("Could not load associated token account: stored owner or mint does not match");
	log_caller();
}

#[inline(always)]
pub(crate) fn checked_send_balances(
	current: u64,
	recipient_balance: u64,
	lamports: u64,
) -> Result<(u64, u64), ProgramError> {
	if pinocchio::hint::unlikely(current < lamports) {
		return Err(ProgramError::InsufficientFunds);
	}
	let new_balance = current.wrapping_sub(lamports);
	let new_recipient_balance = recipient_balance.wrapping_add(lamports);
	if pinocchio::hint::unlikely(new_recipient_balance < recipient_balance) {
		return Err(ProgramError::ArithmeticOverflow);
	}

	Ok((new_balance, new_recipient_balance))
}

#[inline(always)]
pub(crate) fn checked_close_balance(
	sender_balance: u64,
	recipient_balance: u64,
) -> Result<u64, ProgramError> {
	let new_balance = recipient_balance.wrapping_add(sender_balance);
	if pinocchio::hint::unlikely(new_balance < recipient_balance) {
		return Err(ProgramError::ArithmeticOverflow);
	}

	Ok(new_balance)
}

/// Compare two `AccountView`s for address identity.
///
/// On SBF, the SVM loader deduplicates every transaction account by address
/// into one `RuntimeAccount` record, so two views share an address if and only
/// if their pointers match — one register comparison instead of loading and
/// comparing 32 address bytes.
#[doc(hidden)]
#[inline(always)]
#[must_use]
pub fn __is_same_account(a: &AccountView, b: &AccountView) -> bool {
	#[cfg(any(target_os = "solana", target_arch = "bpf"))]
	{
		a.eq(b)
	}

	#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
	{
		a.address() == b.address()
	}
}

#[inline(always)]
fn is_same_account(a: AccountView, b: AccountView) -> bool {
	__is_same_account(&a, &b)
}

#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn checked_close_recipient_balance(
	account: AccountView,
	program_id: &Address,
	recipient: AccountView,
) -> Result<u64, ProgramError> {
	validate_writable(account)?;
	validate_owner(account, program_id)?;
	recipient.assert_writable()?;

	if pinocchio::hint::unlikely(is_same_account(account, recipient)) {
		log_restated_failure!(
			"Could not close account: recipient must differ from account",
			"address: {}",
			account.address().as_ref()
		);
		log_caller();
		return Err(ProgramError::InvalidArgument);
	}

	checked_close_balance(account.lamports(), recipient.lamports()).inspect_err(|_| {
		log_restated_failure!(
			"Could not close account: lamport overflow",
			"address: {}",
			account.address().as_ref()
		);
		log_caller();
	})
}

#[cfg(feature = "outlined-spines")]
#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn send_owned_outlined(
	sender: &mut AccountView,
	program_id: &Address,
	lamports: u64,
	recipient: &mut AccountView,
) -> ProgramResult {
	send_lamports_outlined(sender, Some(program_id), lamports, recipient)
}

#[cfg(feature = "outlined-spines")]
#[inline(never)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn send_lamports_outlined(
	sender: &mut AccountView,
	owner: Option<&Address>,
	lamports: u64,
	recipient: &mut AccountView,
) -> ProgramResult {
	if let Some(program_id) = owner {
		validate_owner(*sender, program_id)?;
	}
	send_lamports_after_owner_check_core(sender, lamports, recipient)
}

impl LamportTransfer for AccountView {
	/// Send the specified lamports to the `recipient` account.
	/// The sender must be writable and owned by `program_id`.
	#[inline(always)]
	#[cfg_attr(feature = "verbose-logs", track_caller)]
	fn send_owned(
		&mut self,
		program_id: &Address,
		lamports: u64,
		recipient: &mut AccountView,
	) -> ProgramResult {
		#[cfg(feature = "outlined-spines")]
		{
			send_owned_outlined(self, program_id, lamports, recipient)
		}

		#[cfg(not(feature = "outlined-spines"))]
		{
			validate_owner(*self, program_id)?;
			send_lamports_after_owner_check(self, lamports, recipient)
		}
	}

	/// The `from` account must be mutable and a signer for this to be
	/// possible.
	#[inline(always)]
	fn collect(&self, lamports: u64, from: &AccountView) -> Result<(), ProgramError> {
		crate::cpi::invoke_system_transfer(from, self, lamports, &[])
	}
}

/// Transfer lamports after the caller has established sender ownership.
///
/// Reallocation uses this helper because it validates ownership before
/// calculating the rent adjustment. Public callers use
/// [`LamportTransfer::send_owned`], which performs that check itself.
#[cfg(any(feature = "account-resize", not(feature = "outlined-spines")))]
#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
pub(crate) fn send_lamports_after_owner_check(
	sender: &mut AccountView,
	lamports: u64,
	recipient: &mut AccountView,
) -> ProgramResult {
	#[cfg(feature = "outlined-spines")]
	{
		send_lamports_outlined(sender, None, lamports, recipient)
	}

	#[cfg(not(feature = "outlined-spines"))]
	{
		send_lamports_after_owner_check_core(sender, lamports, recipient)
	}
}

#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn send_lamports_after_owner_check_core(
	sender: &mut AccountView,
	lamports: u64,
	recipient: &mut AccountView,
) -> ProgramResult {
	sender.assert_writable()?;
	recipient.assert_writable()?;

	if pinocchio::hint::unlikely(is_same_account(*sender, *recipient)) {
		log_restated_failure!(
			"Could not send lamports: sender and recipient must differ",
			"address: {}",
			sender.address().as_ref()
		);
		log_caller();

		return Err(ProgramError::InvalidArgument);
	}

	let (new_balance, new_recipient_balance) =
		match checked_send_balances(sender.lamports(), recipient.lamports(), lamports) {
			Ok(balances) => balances,
			Err(ProgramError::InsufficientFunds) => {
				log_restated_failure!(
					"Could not subtract lamports: insufficient funds",
					"address: {}",
					sender.address().as_ref()
				);
				log_caller();

				return Err(ProgramError::InsufficientFunds);
			}
			Err(error) => {
				log_restated_failure!(
					"Could not add lamports: arithmetic overflow",
					"address: {}",
					recipient.address().as_ref()
				);
				log_caller();

				return Err(error);
			}
		};

	sender.set_lamports(new_balance);
	recipient.set_lamports(new_recipient_balance);

	Ok(())
}

#[cfg(feature = "outlined-spines")]
#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn close_with_recipient_outlined(
	account: &mut AccountView,
	program_id: &Address,
	recipient: &mut AccountView,
	zero_data: bool,
) -> ProgramResult {
	close_account_outlined(account, program_id, recipient, zero_data, None)
}

#[cfg(feature = "outlined-spines")]
#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn close_account_typed_outlined(
	account: &mut AccountView,
	program_id: &Address,
	recipient: &mut AccountView,
	matches_closable_data: fn(&[u8]) -> bool,
) -> ProgramResult {
	close_account_outlined(
		account,
		program_id,
		recipient,
		true,
		Some(matches_closable_data),
	)
}

#[cfg(feature = "outlined-spines")]
#[inline(never)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn close_account_outlined(
	account: &mut AccountView,
	program_id: &Address,
	recipient: &mut AccountView,
	zero_data: bool,
	matches_closable_data: Option<fn(&[u8]) -> bool>,
) -> ProgramResult {
	let new_balance = checked_close_recipient_balance(*account, program_id, *recipient)?;

	if zero_data {
		let mut data = account.try_borrow_mut()?;
		if let Some(check) = matches_closable_data
			&& pinocchio::hint::unlikely(!check(&data))
		{
			return Err(ProgramError::InvalidAccountData);
		}
		data.fill(0);
	} else {
		account.check_borrow_mut()?;
	}

	recipient.set_lamports(new_balance);
	account.close()
}

impl CloseAccountWithRecipient for AccountView {
	#[inline(always)]
	#[cfg_attr(feature = "verbose-logs", track_caller)]
	fn close_with_recipient(
		&mut self,
		program_id: &Address,
		recipient: &mut AccountView,
	) -> ProgramResult {
		#[cfg(feature = "outlined-spines")]
		{
			close_with_recipient_outlined(self, program_id, recipient, true)
		}

		#[cfg(not(feature = "outlined-spines"))]
		{
			let new_balance = checked_close_recipient_balance(*self, program_id, *recipient)?;

			{
				let mut data = self.try_borrow_mut()?;
				data.fill(0);
			}

			recipient.set_lamports(new_balance);
			self.close()
		}
	}

	#[inline(always)]
	#[cfg_attr(feature = "verbose-logs", track_caller)]
	fn close_account_zeroed(
		&mut self,
		program_id: &Address,
		recipient: &mut AccountView,
	) -> ProgramResult {
		self.close_with_recipient(program_id, recipient)
	}

	#[inline(always)]
	#[cfg_attr(feature = "verbose-logs", track_caller)]
	fn close_without_zeroing(
		&mut self,
		program_id: &Address,
		recipient: &mut AccountView,
	) -> ProgramResult {
		#[cfg(feature = "outlined-spines")]
		{
			close_with_recipient_outlined(self, program_id, recipient, false)
		}

		#[cfg(not(feature = "outlined-spines"))]
		{
			let new_balance = checked_close_recipient_balance(*self, program_id, *recipient)?;
			self.check_borrow_mut()?;
			recipient.set_lamports(new_balance);
			self.close()
		}
	}

	#[inline(always)]
	#[cfg_attr(feature = "verbose-logs", track_caller)]
	fn close_account_typed<T: ClosableAccount>(
		&mut self,
		program_id: &Address,
		recipient: &mut AccountView,
	) -> ProgramResult {
		#[cfg(feature = "outlined-spines")]
		{
			close_account_typed_outlined(self, program_id, recipient, T::matches_closable_data)
		}

		#[cfg(not(feature = "outlined-spines"))]
		{
			let new_balance = checked_close_recipient_balance(*self, program_id, *recipient)?;

			{
				let mut data = self.try_borrow_mut()?;
				if pinocchio::hint::unlikely(!T::matches_closable_data(&data)) {
					return Err(ProgramError::InvalidAccountData);
				}
				data.fill(0);
			}

			recipient.set_lamports(new_balance);
			self.close()
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn checked_send_balances_rejects_insufficient_funds() {
		let result = checked_send_balances(3, 10, 4);
		assert_eq!(result, Err(ProgramError::InsufficientFunds));
	}

	#[test]
	fn checked_send_balances_rejects_destination_overflow() {
		let result = checked_send_balances(10, u64::MAX, 1);
		assert_eq!(result, Err(ProgramError::ArithmeticOverflow));
	}

	#[test]
	fn checked_send_balances_conserves_lamports() {
		let (sender, recipient) = checked_send_balances(10, 4, 3)
			.unwrap_or_else(|err| panic!("expected valid transfer: {err:?}"));
		assert_eq!(sender + recipient, 14);
	}

	#[test]
	fn checked_close_balance_rejects_overflow() {
		let result = checked_close_balance(1, u64::MAX);
		assert_eq!(result, Err(ProgramError::ArithmeticOverflow));
	}

	#[test]
	fn checked_close_balance_moves_all_lamports() {
		let result = checked_close_balance(7, 2)
			.unwrap_or_else(|err| panic!("expected valid close balance: {err:?}"));
		assert_eq!(result, 9);
	}

	#[test]
	fn checked_send_balances_exact_balance() {
		let (sender, recipient) = checked_send_balances(5, 3, 5)
			.unwrap_or_else(|err| panic!("expected valid transfer: {err:?}"));
		assert_eq!(sender, 0);
		assert_eq!(recipient, 8);
	}

	#[test]
	fn checked_send_balances_zero_transfer() {
		let (sender, recipient) = checked_send_balances(10, 5, 0)
			.unwrap_or_else(|err| panic!("expected valid transfer: {err:?}"));
		assert_eq!(sender, 10);
		assert_eq!(recipient, 5);
	}

	#[test]
	fn checked_send_balances_max_values() {
		// Test with large values near u64::MAX boundaries.
		let result = checked_send_balances(u64::MAX, 0, u64::MAX);
		let (sender, recipient) =
			result.unwrap_or_else(|err| panic!("expected valid transfer: {err:?}"));
		assert_eq!(sender, 0);
		assert_eq!(recipient, u64::MAX);
	}

	#[test]
	fn checked_close_balance_zero_sender() {
		let result = checked_close_balance(0, 5)
			.unwrap_or_else(|err| panic!("expected valid close: {err:?}"));
		assert_eq!(result, 5);
	}

	#[test]
	fn checked_close_balance_both_zero() {
		let result = checked_close_balance(0, 0)
			.unwrap_or_else(|err| panic!("expected valid close: {err:?}"));
		assert_eq!(result, 0);
	}

	#[test]
	fn checked_close_balance_max_sender_zero_recipient() {
		let result = checked_close_balance(u64::MAX, 0)
			.unwrap_or_else(|err| panic!("expected valid close: {err:?}"));
		assert_eq!(result, u64::MAX);
	}

	#[test]
	#[allow(unsafe_code)]
	fn load_pda_inlined_and_mut_cover_owner_writable_and_seed_checks() {
		use core::mem::size_of;

		use pinocchio::account::NOT_BORROWED;
		use pinocchio::account::RuntimeAccount;
		use pinocchio::entrypoint::NON_DUP_MARKER;

		#[repr(C)]
		#[derive(Clone, Copy, Debug)]
		struct DummyStateZc {
			disc: u8,
			bump: u8,
		}

		impl pinapod::ZcValidate for DummyStateZc {
			const TRIVIALLY_VALID: bool = true;

			fn validate_ref(_: &Self) -> Result<(), pinapod::PinaPodError> {
				Ok(())
			}
		}

		// SAFETY: `DummyStateZc` is `#[repr(C)]`, alignment 1, no padding, all bit patterns valid.
		unsafe impl pinapod::ZcElem for DummyStateZc {}

		struct DummyState;

		impl pinapod::PinaPod for DummyState {}

		// SAFETY: `DummyStateZc` is the complete fixed representation of `DummyState`.
		unsafe impl pinapod::PinaPodFixed for DummyState {
			type Zc = DummyStateZc;
		}

		impl crate::HasDiscriminator for DummyState {
			type Type = u8;

			const VALUE: u8 = 7;
		}

		impl PinaAccount for DummyState {
			fn write_zc_discriminator(value: &mut Self::Zc) {
				value.disc = <Self as crate::HasDiscriminator>::VALUE;
			}
		}

		let mut dummy_zc = DummyStateZc { disc: 0, bump: 0 };
		DummyState::write_zc_discriminator(&mut dummy_zc);
		assert_eq!(dummy_zc.disc, 7);
		assert!(<DummyStateZc as pinapod::ZcValidate>::validate_ref(&dummy_zc).is_ok());

		#[repr(C, align(8))]
		struct RawAccount {
			header: RuntimeAccount,
			data: [u8; 8],
		}

		fn make_account(
			address: Address,
			owner: Address,
			writable: bool,
			disc: u8,
			bump: u8,
		) -> RawAccount {
			RawAccount {
				header: RuntimeAccount {
					borrow_state: NOT_BORROWED,
					is_signer: 0,
					is_writable: u8::from(writable),
					executable: 0,
					padding: [0; 4],
					address,
					owner,
					lamports: 100,
					data_len: size_of::<DummyStateZc>() as u64,
				},
				data: [disc, bump, 0, 0, 0, 0, 0, 0],
			}
		}

		let program_id = Address::new_from_array([0xAA; 32]);
		let other_owner = Address::new_from_array([0xBB; 32]);
		let (pda, bump) = crate::try_find_program_address(&[b"unit-pda"], &program_id).unwrap();
		let seeds: [&[u8]; 1] = [b"unit-pda"];

		fn dummy_bump(state: &DummyStateZc) -> u8 {
			state.bump
		}

		// Read-only valid PDA (`was_writable == false`).
		let mut readonly_raw = make_account(pda, program_id, false, 7, bump);
		let mut readonly_view =
			unsafe { AccountView::new_unchecked((&raw mut readonly_raw).cast::<RuntimeAccount>()) };
		let state =
			__load_pda_inlined::<DummyState, 1>(&readonly_view, &seeds, &program_id, dummy_bump)
				.unwrap();
		assert_eq!(state.bump, bump);
		drop(state);

		// Read-only fails mutable PDA load.
		assert_eq!(
			__load_pda_mut_inlined::<DummyState, 1>(
				&mut readonly_view,
				&seeds,
				&program_id,
				dummy_bump,
			)
			.unwrap_err(),
			ProgramError::InvalidAccountData
		);

		// Writable valid PDA (`was_writable == true`) succeeds for both `load_pda` and `load_pda_mut`.
		let mut writable_raw = make_account(pda, program_id, true, 7, bump);
		let mut writable_view =
			unsafe { AccountView::new_unchecked((&raw mut writable_raw).cast::<RuntimeAccount>()) };
		let state =
			__load_pda_inlined::<DummyState, 1>(&writable_view, &seeds, &program_id, dummy_bump)
				.unwrap();
		assert_eq!(state.bump, bump);
		drop(state);

		let mut state_mut = __load_pda_mut_inlined::<DummyState, 1>(
			&mut writable_view,
			&seeds,
			&program_id,
			dummy_bump,
		)
		.unwrap();
		assert_eq!(state_mut.bump, bump);
		state_mut.bump = bump.wrapping_sub(1);
		drop(state_mut);

		// Wrong stored bump triggers `InvalidSeeds` on both `load_pda` and `load_pda_mut`.
		assert_eq!(
			__load_pda_inlined::<DummyState, 1>(&writable_view, &seeds, &program_id, dummy_bump)
				.unwrap_err(),
			ProgramError::InvalidSeeds
		);
		assert_eq!(
			__load_pda_mut_inlined::<DummyState, 1>(
				&mut writable_view,
				&seeds,
				&program_id,
				dummy_bump,
			)
			.unwrap_err(),
			ProgramError::InvalidSeeds
		);

		// Wrong owner fails `__load_account_inlined` inside `__load_pda_inlined`.
		let mut wrong_owner_raw = make_account(pda, other_owner, true, 7, bump);
		let wrong_owner_view = unsafe {
			AccountView::new_unchecked((&raw mut wrong_owner_raw).cast::<RuntimeAccount>())
		};
		assert_eq!(
			__load_pda_inlined::<DummyState, 1>(&wrong_owner_view, &seeds, &program_id, dummy_bump)
				.unwrap_err(),
			ProgramError::InvalidAccountOwner
		);

		// Active borrow rejects `close_with_recipient` and `close_account_zeroed`.
		let mut close_raw = make_account(pda, program_id, true, 7, bump);
		close_raw.header.borrow_state = NON_DUP_MARKER;
		let mut recipient_raw = make_account(other_owner, program_id, true, 7, bump);
		let mut close_view =
			unsafe { AccountView::new_unchecked((&raw mut close_raw).cast::<RuntimeAccount>()) };
		let close_alias = close_view;
		let mut recipient_view = unsafe {
			AccountView::new_unchecked((&raw mut recipient_raw).cast::<RuntimeAccount>())
		};
		{
			let _borrow = close_alias.try_borrow().unwrap();
			assert_eq!(
				close_view.close_with_recipient(&program_id, &mut recipient_view),
				Err(ProgramError::AccountBorrowFailed)
			);
			assert_eq!(
				close_view.close_account_zeroed(&program_id, &mut recipient_view),
				Err(ProgramError::AccountBorrowFailed)
			);
		}
		close_view
			.close_account_zeroed(&program_id, &mut recipient_view)
			.unwrap();
		assert_eq!(&close_raw.data[..size_of::<DummyStateZc>()], &[0, 0]);
		assert_eq!(close_raw.header.lamports, 0);
		assert_eq!(recipient_raw.header.lamports, 200);

		let mut close_raw_plain = make_account(pda, program_id, true, 7, bump);
		close_raw_plain.header.borrow_state = NON_DUP_MARKER;
		let mut close_view_plain = unsafe {
			AccountView::new_unchecked((&raw mut close_raw_plain).cast::<RuntimeAccount>())
		};
		close_view_plain
			.close_with_recipient(&program_id, &mut recipient_view)
			.unwrap();
		assert_eq!(close_raw_plain.header.lamports, 0);
		assert_eq!(recipient_raw.header.lamports, 300);
		assert!(__is_same_account(&close_view_plain, &close_view_plain));
		assert!(!__is_same_account(&close_view_plain, &recipient_view));

		// Exercise `__load_checked_pda` and `__load_checked_pda_mut` across valid,
		// wrong-bump, and invalid-seed inputs.
		let mut checked_raw = make_account(pda, program_id, true, 7, bump);
		let mut checked_view =
			unsafe { AccountView::new_unchecked((&raw mut checked_raw).cast::<RuntimeAccount>()) };
		let checked = crate::__load_checked_pda::<DummyState, 1>(
			&checked_view,
			&seeds,
			&program_id,
			dummy_bump,
		)
		.unwrap();
		assert_eq!(checked.bump, bump);
		drop(checked);

		let mut checked_mut = crate::__load_checked_pda_mut::<DummyState, 1>(
			&mut checked_view,
			&seeds,
			&program_id,
			dummy_bump,
		)
		.unwrap();
		assert_eq!(checked_mut.bump, bump);
		checked_mut.bump = bump.wrapping_sub(1);
		drop(checked_mut);

		assert_eq!(
			crate::__load_checked_pda::<DummyState, 1>(
				&checked_view,
				&seeds,
				&program_id,
				dummy_bump,
			)
			.unwrap_err(),
			ProgramError::InvalidSeeds
		);
		assert_eq!(
			crate::__load_checked_pda_mut::<DummyState, 1>(
				&mut checked_view,
				&seeds,
				&program_id,
				dummy_bump,
			)
			.unwrap_err(),
			ProgramError::InvalidSeeds
		);
		let oversized_seed: [&[u8]; 1] = [&[0_u8; 33]];
		assert_eq!(
			crate::__load_checked_pda_mut::<DummyState, 1>(
				&mut checked_view,
				&oversized_seed,
				&program_id,
				dummy_bump,
			)
			.unwrap_err(),
			ProgramError::InvalidSeeds
		);

		#[cfg(feature = "outlined-spines")]
		{
			// Active mutable borrow hits the `try_borrow()` error path inside
			// `check_stale_resized_account_error`.
			let mut borrowed_raw = make_account(pda, program_id, true, 7, bump);
			borrowed_raw.header.borrow_state = NON_DUP_MARKER;
			let mut borrowed_view = unsafe {
				AccountView::new_unchecked((&raw mut borrowed_raw).cast::<RuntimeAccount>())
			};
			let borrowed_alias = borrowed_view;
			let _mut_guard = borrowed_view.try_borrow_mut().unwrap();
			assert_eq!(
				check_stale_resized_account_error::<DummyState>(borrowed_alias),
				ProgramError::AccountBorrowFailed
			);
		}
	}
}
