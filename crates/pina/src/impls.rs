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
use crate::CloseAccountWithRecipient;
#[cfg(feature = "compact")]
use crate::CompactAccountInfoValidation;
use crate::LamportTransfer;
use crate::PinaAccount;
#[cfg(feature = "compact")]
use crate::PinaCompactAccount;
use crate::PinaProgramError;
use crate::ProgramError;
use crate::Ref;
use crate::RefMut;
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
fn validate_signer(account: AccountView) -> ProgramResult {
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

#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
fn validate_fixed_account_size(account: AccountView, len: usize) -> ProgramResult {
	if pinocchio::hint::unlikely(account.data_len() != len) {
		log_restated_failure!(
			"account has an invalid data length for the fixed account type",
			"address: {}",
			account.address().as_ref()
		);
		log_caller();

		return Err(PinaProgramError::InvalidAccountSize.into());
	}

	Ok(())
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
	validate_owner(account, program_id)?;
	validate_fixed_account_size(account, size_of::<T::Zc>())?;

	let data = account.try_borrow()?;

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
	validate_owner(account, program_id)?;

	let data = account.try_borrow()?;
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

macro_rules! impl_account_info_validation {
	($type:ty) => {
		impl<'a> AccountInfoValidation for $type {
			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_signer(self) -> Result<Self, ProgramError> {
				validate_signer(*self)?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_writable(self) -> Result<Self, ProgramError> {
				validate_writable(*self)?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_executable(self) -> Result<Self, ProgramError> {
				validate_executable(*self)?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_data_len(self, len: usize) -> Result<Self, ProgramError> {
				validate_data_len(*self, len)?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_empty(self) -> Result<Self, ProgramError> {
				validate_empty(*self)?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_not_empty(self) -> Result<Self, ProgramError> {
				validate_not_empty(*self)?;

				Ok(self)
			}

			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_type<T: PinaAccount>(
				self,
				program_id: &Address,
			) -> Result<Self, ProgramError> {
				validate_type::<T>(*self, program_id)?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_program(self, program_id: &Address) -> Result<Self, ProgramError> {
				validate_program(*self, program_id)?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_sysvar(self, sysvar_id: &Address) -> Result<Self, ProgramError> {
				validate_sysvar(*self, sysvar_id)?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_address(self, address: &Address) -> Result<Self, ProgramError> {
				validate_address(*self, address)?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_addresses(self, addresses: &[Address]) -> Result<Self, ProgramError> {
				validate_addresses(*self, addresses)?;

				Ok(self)
			}

			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_owner(self, owner: &Address) -> Result<Self, ProgramError> {
				validate_owner(*self, owner)?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_owners(self, owners: &[Address]) -> Result<Self, ProgramError> {
				validate_owners(*self, owners)?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_seeds(
				self,
				seeds: &[&[u8]],
				program_id: &Address,
			) -> Result<Self, ProgramError> {
				validate_seeds(*self, seeds, program_id)?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_seeds_with_bump(
				self,
				seeds: &[&[u8]],
				program_id: &Address,
			) -> Result<Self, ProgramError> {
				validate_seeds_with_bump(*self, seeds, program_id)?;

				Ok(self)
			}

			#[inline(always)]
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_canonical_bump(
				self,
				seeds: &[&[u8]],
				program_id: &Address,
			) -> Result<u8, ProgramError> {
				validate_canonical_bump(*self, seeds, program_id)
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
				validate_associated_token_address(*self, wallet, mint, token_program)?;

				Ok(self)
			}
		}

		#[cfg(feature = "compact")]
		impl<'a> CompactAccountInfoValidation for $type {
			#[cfg_attr(feature = "verbose-logs", track_caller)]
			fn assert_compact_type<T: PinaCompactAccount>(
				self,
				program_id: &Address,
			) -> Result<Self, ProgramError> {
				validate_compact_type::<T>(*self, program_id)?;

				Ok(self)
			}
		}
	};
}

impl_account_info_validation!(&'a AccountView);
impl_account_info_validation!(&'a mut AccountView);

impl AsAccount for AccountView {
	#[cfg_attr(feature = "verbose-logs", track_caller)]
	fn as_account<T>(&self, program_id: &Address) -> Result<Ref<'_, T::Zc>, ProgramError>
	where
		T: PinaAccount,
	{
		self.assert_owner(program_id)?;
		validate_fixed_account_size(*self, size_of::<T::Zc>())?;

		Ref::try_map(self.try_borrow()?, |data| T::try_from_bytes(data))
			.map_err(|(_guard, error)| error)
	}

	#[cfg_attr(feature = "verbose-logs", track_caller)]
	fn as_account_mut<T>(&mut self, program_id: &Address) -> Result<RefMut<'_, T::Zc>, ProgramError>
	where
		T: PinaAccount,
	{
		self.assert_writable()?.assert_owner(program_id)?;
		validate_fixed_account_size(*self, size_of::<T::Zc>())?;

		RefMut::try_map(self.try_borrow_mut()?, |data| T::try_from_bytes_mut(data))
			.map_err(|(_guard, error)| error)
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
	validate_owner(*account, program_id)?;
	validate_fixed_account_size(*account, size_of::<T::Zc>())?;

	Ref::try_map(account.try_borrow()?, |data| T::try_from_bytes(data))
		.map_err(|(_guard, error)| error)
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
	validate_writable(*account)?;
	validate_owner(*account, program_id)?;
	validate_fixed_account_size(*account, size_of::<T::Zc>())?;

	RefMut::try_map(account.try_borrow_mut()?, |data| {
		T::try_from_bytes_mut(data)
	})
	.map_err(|(_guard, error)| error)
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
		self.assert_owner(program_id)?;
		let data = self.try_borrow()?;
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
		self.assert_writable()?.assert_owner(program_id)?;
		let mut data = self.try_borrow_mut()?;

		T::update(&mut data, patch)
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
	) -> Result<crate::token::TokenMintRef<'_>, ProgramError> {
		crate::token::TokenMintRef::from_account_view(self, token_program)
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
	) -> Result<crate::token::TokenAccountRef<'_>, ProgramError> {
		crate::token::TokenAccountRef::from_account_view(self, token_program)
	}

	#[cfg_attr(feature = "verbose-logs", track_caller)]
	fn as_token_2022_mint(
		&self,
	) -> Result<
		Ref<'_, crate::token_2022::state::StateWithExtensions<crate::token_2022::state::Mint>>,
		ProgramError,
	> {
		crate::token_2022::state::StateWithExtensions::<crate::token_2022::state::Mint>::from_account_view(self)
	}

	#[cfg_attr(feature = "verbose-logs", track_caller)]
	fn as_token_2022_account(
		&self,
	) -> Result<
		Ref<
			'_,
			crate::token_2022::state::StateWithExtensions<crate::token_2022::state::TokenAccount>,
		>,
		ProgramError,
	> {
		crate::token_2022::state::StateWithExtensions::<
			crate::token_2022::state::TokenAccount,
		>::from_account_view(self)
	}

	#[cfg_attr(feature = "verbose-logs", track_caller)]
	#[inline(always)]
	fn as_associated_token_account(
		&self,
		wallet: &Address,
		mint: &Address,
		token_program: &Address,
	) -> Result<crate::token::TokenAccountRef<'_>, ProgramError> {
		self.assert_associated_token_address(wallet, mint, token_program)?;
		let token_account = crate::token::TokenAccountRef::from_account_view(self, token_program)?;

		if token_account.owner() != wallet || token_account.mint() != mint {
			log!("Could not load associated token account: stored owner or mint does not match");
			log_caller();

			return Err(ProgramError::InvalidAccountData);
		}

		Ok(token_account)
	}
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

#[inline(always)]
fn is_same_account(a: AccountView, b: AccountView) -> bool {
	#[cfg(any(target_os = "solana", target_arch = "bpf"))]
	{
		// The SVM loader deduplicates every transaction account by address into
		// a single `RuntimeAccount` record, so two views share an address if
		// and only if they point to the same record.
		a.eq(&b)
	}

	#[cfg(not(any(target_os = "solana", target_arch = "bpf")))]
	{
		a.address() == b.address()
	}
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
		validate_owner(*self, program_id)?;
		send_lamports_after_owner_check(self, lamports, recipient)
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
#[inline(always)]
#[cfg_attr(feature = "verbose-logs", track_caller)]
pub(crate) fn send_lamports_after_owner_check(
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

impl CloseAccountWithRecipient for AccountView {
	#[inline(always)]
	#[cfg_attr(feature = "verbose-logs", track_caller)]
	fn close_with_recipient(
		&mut self,
		program_id: &Address,
		recipient: &mut AccountView,
	) -> ProgramResult {
		let new_balance = checked_close_recipient_balance(*self, program_id, *recipient)?;
		self.check_borrow_mut()?;
		recipient.set_lamports(new_balance);
		self.close()
	}

	#[inline(always)]
	#[cfg_attr(feature = "verbose-logs", track_caller)]
	fn close_account_zeroed(
		&mut self,
		program_id: &Address,
		recipient: &mut AccountView,
	) -> ProgramResult {
		let new_balance = checked_close_recipient_balance(*self, program_id, *recipient)?;

		{
			let mut data = self.try_borrow_mut()?;
			data.fill(0);
		}

		recipient.set_lamports(new_balance);
		self.close()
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
}
