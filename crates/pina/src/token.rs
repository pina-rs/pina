//! SPL Token re-exports, verified multi-program token handles, and typestate
//! Token-2022 extension policies.
//!
//! - [`TokenProgramHandle`] verifies once that a program account is executable
//!   and matches an allowed canonical token program (`token::ID` and/or
//!   `token_2022::ID`), then scopes mint/account/ATA loads and token CPIs
//!   (`transfer`, `transfer_checked`, `mint_to`, `burn`, `close_account`) to
//!   that single program ID.
//! - Multi-program and Token-2022 loaders return `#[must_use]` typestate guards
//!   ([`UncheckedTokenMintRef`], [`UncheckedTokenAccountRef`],
//!   [`UncheckedToken2022MintRef`], [`UncheckedToken2022AccountRef`]) whose
//!   fields are unreadable until the caller declares an explicit extension
//!   policy: `assert_no_extensions`, `assert_ata_default_extensions` (for token
//!   accounts/ATAs, permitting [`ATA_DEFAULT_EXTENSIONS`]),
//!   `assert_extensions_allowed`, or `allow_any_extensions`.
//! - Once checked, [`TokenMintRef`] and [`TokenAccountRef`] expose unified
//!   read-only accessors across SPL Token and Token-2022, while [`verified`]
//!   reconciles pre- and post-CPI vault balance changes.

pub use pinocchio_token::*;

use crate::AccountInfoValidation;
use crate::AccountView;
use crate::Address;
use crate::ProgramError;
use crate::ProgramResult;
use crate::ReadonlyAccount;
use crate::Ref;
use crate::Signer;

#[cfg_attr(not(feature = "outlined-spines"), inline)]
#[cfg_attr(feature = "outlined-spines", inline(never))]
fn extensions_in_allowlist(
	extensions: &[crate::token_2022::state::ExtensionType],
	allowed: &[crate::token_2022::state::ExtensionType],
) -> ProgramResult {
	if extensions
		.iter()
		.all(|extension| allowed.contains(extension))
	{
		return Ok(());
	}

	Err(ProgramError::InvalidAccountData)
}

fn validate_extensions_allowed<B>(
	state: &crate::token_2022::state::StateWithExtensions<B>,
	allowed: &[crate::token_2022::state::ExtensionType],
) -> Result<(), ProgramError>
where
	B: crate::token_2022::state::ExtensionBaseState,
{
	if allowed.is_empty() {
		return state
			.write_extension_types(&mut [])
			.map(|_| ())
			.map_err(|_| ProgramError::InvalidAccountData);
	}

	let mut extensions = [crate::token_2022::state::ExtensionType::Uninitialized;
		crate::token_2022::state::MAX_EXTENSIONS];
	let count = state.write_extension_types(&mut extensions)?;

	extensions_in_allowlist(&extensions[..count], allowed)
}

/// SPL Token state re-exports with pina compatibility aliases.
pub mod state {
	pub use pinocchio_token::state::*;

	/// Validated SPL Token account view alias produced by the token validators.
	pub type TokenAccount = Account;
}

/// Default extension allowlist for Token-2022 associated token accounts
/// (`ImmutableOwner`, which the Associated Token Account program initializes
/// automatically on Token-2022 ATAs).
pub const ATA_DEFAULT_EXTENSIONS: &[crate::token_2022::state::ExtensionType] =
	&[crate::token_2022::state::ExtensionType::ImmutableOwner];

#[derive(Clone, Copy, Debug)]
enum TokenProgramHandleInner<'a> {
	Legacy(&'a AccountView),
	Token2022(&'a AccountView),
}

/// A verified executable SPL Token or Token-2022 program handle.
///
/// Scoping token account loads and token CPIs to a [`TokenProgramHandle`]
/// prevents mixing legacy SPL Token and Token-2022 across accounts and CPIs
/// while allowing multi-token instructions (such as AMM swaps) to hold two
/// independent verified token-program handles simultaneously.
///
/// The inner representation is private so handles can only be constructed via
/// the verified constructors ([`Self::verify`], [`Self::verify_any`],
/// [`Self::verify_legacy`], [`Self::verify_token_2022`],
/// [`Self::verify_readonly`]).
#[derive(Clone, Copy, Debug)]
#[must_use = "token program handle should be used to load token accounts or invoke token CPIs"]
pub struct TokenProgramHandle<'a>(TokenProgramHandleInner<'a>);

impl<'a> TokenProgramHandle<'a> {
	/// Verify that `account` is executable, matches one of `allowed_programs`,
	/// and is either canonical SPL Token or Token-2022.
	///
	/// # Errors
	///
	/// - Returns `ProgramError::InvalidAccountData` if `account` is not
	///   executable.
	/// - Returns `ProgramError::IncorrectProgramId` if `account`'s address is
	///   not in `allowed_programs` or is not SPL Token / Token-2022.
	#[inline]
	pub fn verify(
		account: &'a AccountView,
		allowed_programs: &[Address],
	) -> Result<Self, ProgramError> {
		account.assert_executable()?;
		let address = account.address();
		if !allowed_programs.contains(address) {
			return Err(ProgramError::IncorrectProgramId);
		}
		if address == &ID {
			return Ok(Self(TokenProgramHandleInner::Legacy(account)));
		}
		if address == &crate::token_2022::ID {
			return Ok(Self(TokenProgramHandleInner::Token2022(account)));
		}

		Err(ProgramError::IncorrectProgramId)
	}

	/// Verify that `account` is executable and matches either canonical SPL
	/// Token or Token-2022.
	#[inline]
	pub fn verify_any(account: &'a AccountView) -> Result<Self, ProgramError> {
		Self::verify(account, &[ID, crate::token_2022::ID])
	}

	/// Verify that `account` is executable and matches the original SPL Token
	/// program.
	#[inline]
	pub fn verify_legacy(account: &'a AccountView) -> Result<Self, ProgramError> {
		account.assert_program(&ID)?;

		Ok(Self(TokenProgramHandleInner::Legacy(account)))
	}

	/// Verify that `account` is executable and matches Token-2022.
	#[inline]
	pub fn verify_token_2022(account: &'a AccountView) -> Result<Self, ProgramError> {
		account.assert_program(&crate::token_2022::ID)?;

		Ok(Self(TokenProgramHandleInner::Token2022(account)))
	}

	/// Verify a [`ReadonlyAccount`] handle against `allowed_programs`.
	#[inline]
	pub fn verify_readonly(
		account: &ReadonlyAccount<'a>,
		allowed_programs: &[Address],
	) -> Result<Self, ProgramError> {
		Self::verify(account.as_unchecked_account_view(), allowed_programs)
	}

	/// Return the canonical program ID represented by this handle.
	#[inline(always)]
	#[must_use]
	pub const fn program_id(&self) -> &'static Address {
		match self.0 {
			TokenProgramHandleInner::Legacy(_) => &ID,
			TokenProgramHandleInner::Token2022(_) => &crate::token_2022::ID,
		}
	}

	/// Return `true` when this handle targets Token-2022.
	#[inline(always)]
	#[must_use]
	pub const fn is_token_2022(&self) -> bool {
		matches!(self.0, TokenProgramHandleInner::Token2022(_))
	}

	/// Borrow the underlying verified executable program account as a
	/// [`ReadonlyAccount`].
	#[inline(always)]
	#[must_use]
	pub const fn account(&self) -> ReadonlyAccount<'a> {
		match self.0 {
			TokenProgramHandleInner::Legacy(account)
			| TokenProgramHandleInner::Token2022(account) => ReadonlyAccount::new(account),
		}
	}

	/// Load and validate a mint owned by this token program.
	///
	/// Returns [`UncheckedTokenMintRef`] so the caller must explicitly declare
	/// its Token-2022 extension policy before reading mint fields.
	#[inline]
	pub fn load_mint<'b>(
		&self,
		account: &'b AccountView,
	) -> Result<UncheckedTokenMintRef<'b>, ProgramError> {
		match self.0 {
			TokenProgramHandleInner::Legacy(_) => {
				Ok(UncheckedTokenMintRef(TokenMintRefInner::Legacy(
					state::Mint::from_account_view(account)?,
				)))
			}
			TokenProgramHandleInner::Token2022(_) => {
				Ok(UncheckedTokenMintRef(
					TokenMintRefInner::Token2022(crate::token_2022::state::StateWithExtensions::<
						crate::token_2022::state::Mint,
					>::from_account_view(account)?),
				))
			}
		}
	}

	/// Load and validate a token account owned by this token program.
	///
	/// Returns [`UncheckedTokenAccountRef`] so the caller must explicitly
	/// declare its Token-2022 extension policy before reading fields.
	#[inline]
	pub fn load_account<'b>(
		&self,
		account: &'b AccountView,
	) -> Result<UncheckedTokenAccountRef<'b>, ProgramError> {
		match self.0 {
			TokenProgramHandleInner::Legacy(_) => {
				Ok(UncheckedTokenAccountRef(TokenAccountRefInner::Legacy(
					state::TokenAccount::from_account_view(account)?,
				)))
			}
			TokenProgramHandleInner::Token2022(_) => {
				Ok(UncheckedTokenAccountRef(TokenAccountRefInner::Token2022(
					crate::token_2022::state::StateWithExtensions::<
						crate::token_2022::state::TokenAccount,
					>::from_account_view(account)?,
				)))
			}
		}
	}

	/// Load and validate an associated token account owned by this token
	/// program.
	#[inline]
	pub fn load_associated_token_account<'b>(
		&self,
		account: &'b AccountView,
		wallet: &Address,
		mint: &Address,
	) -> Result<UncheckedTokenAccountRef<'b>, ProgramError> {
		let program_id = self.program_id();
		account.assert_associated_token_address(wallet, mint, program_id)?;
		let token_account = self.load_account(account)?;
		if pinocchio::hint::unlikely(
			token_account.inner_owner() != wallet || token_account.inner_mint() != mint,
		) {
			return Err(ProgramError::InvalidAccountData);
		}

		Ok(token_account)
	}

	/// Invoke `Transfer` against this verified token program.
	#[inline]
	pub fn transfer(
		&self,
		from: &AccountView,
		to: &AccountView,
		authority: &AccountView,
		amount: u64,
		signers: &[Signer<'_, '_>],
	) -> ProgramResult {
		instructions::Transfer::new(from, to, authority, amount)
			.invoke_signed_with_program(signers, self.program_id())
	}

	/// Invoke `TransferChecked` against this verified token program.
	#[inline]
	#[allow(clippy::too_many_arguments)]
	pub fn transfer_checked(
		&self,
		from: &AccountView,
		mint: &AccountView,
		to: &AccountView,
		authority: &AccountView,
		amount: u64,
		decimals: u8,
		signers: &[Signer<'_, '_>],
	) -> ProgramResult {
		instructions::TransferChecked::new(from, mint, to, authority, amount, decimals)
			.invoke_signed_with_program(signers, self.program_id())
	}

	/// Invoke `MintTo` against this verified token program.
	#[inline]
	pub fn mint_to(
		&self,
		mint: &AccountView,
		account: &AccountView,
		mint_authority: &AccountView,
		amount: u64,
		signers: &[Signer<'_, '_>],
	) -> ProgramResult {
		instructions::MintTo::new(mint, account, mint_authority, amount)
			.invoke_signed_with_program(signers, self.program_id())
	}

	/// Invoke `Burn` against this verified token program.
	#[inline]
	pub fn burn(
		&self,
		account: &AccountView,
		mint: &AccountView,
		authority: &AccountView,
		amount: u64,
		signers: &[Signer<'_, '_>],
	) -> ProgramResult {
		instructions::Burn::new(account, mint, authority, amount)
			.invoke_signed_with_program(signers, self.program_id())
	}

	/// Invoke `CloseAccount` against this verified token program.
	#[inline]
	pub fn close_account(
		&self,
		account: &AccountView,
		destination: &AccountView,
		authority: &AccountView,
		signers: &[Signer<'_, '_>],
	) -> ProgramResult {
		instructions::CloseAccount::new(account, destination, authority)
			.invoke_signed_with_program(signers, self.program_id())
	}
}

/// A Token-2022 mint borrow whose extension policy has not yet been declared.
///
/// Transition to a usable
/// `Ref<'a, StateWithExtensions<crate::token_2022::state::Mint>>` by calling
/// [`Self::assert_no_extensions`], [`Self::assert_extensions_allowed`], or
/// [`Self::allow_any_extensions`].
#[repr(transparent)]
#[must_use = "declare a Token-2022 mint extension policy before reading mint fields"]
pub struct UncheckedToken2022MintRef<'a>(
	Ref<'a, crate::token_2022::state::StateWithExtensions<crate::token_2022::state::Mint>>,
);

impl<'a> UncheckedToken2022MintRef<'a> {
	/// Validate `account` as a Token-2022 mint without declaring an extension
	/// policy yet.
	#[inline]
	pub fn from_account_view(account: &'a AccountView) -> Result<Self, ProgramError> {
		crate::token_2022::state::StateWithExtensions::<
			crate::token_2022::state::Mint,
		>::from_account_view(account)
		.map(Self)
	}

	/// Require every Token-2022 extension on this mint to appear in `allowed`.
	#[inline]
	pub fn assert_extensions_allowed(
		self,
		allowed: &[crate::token_2022::state::ExtensionType],
	) -> Result<
		Ref<'a, crate::token_2022::state::StateWithExtensions<crate::token_2022::state::Mint>>,
		ProgramError,
	> {
		validate_extensions_allowed(&self.0, allowed)?;

		Ok(self.0)
	}

	/// Reject every Token-2022 extension on this mint.
	#[inline]
	pub fn assert_no_extensions(
		self,
	) -> Result<
		Ref<'a, crate::token_2022::state::StateWithExtensions<crate::token_2022::state::Mint>>,
		ProgramError,
	> {
		self.assert_extensions_allowed(&[])
	}

	/// Explicitly opt in to reading this Token-2022 mint regardless of which
	/// extensions are present.
	#[inline(always)]
	#[must_use]
	pub fn allow_any_extensions(
		self,
	) -> Ref<'a, crate::token_2022::state::StateWithExtensions<crate::token_2022::state::Mint>> {
		self.0
	}
}

/// A Token-2022 token-account borrow whose extension policy has not yet been
/// declared.
///
/// Transition to a usable
/// `Ref<'a, StateWithExtensions<crate::token_2022::state::TokenAccount>>` by
/// calling [`Self::assert_no_extensions`],
/// [`Self::assert_ata_default_extensions`],
/// [`Self::assert_extensions_allowed`], or [`Self::allow_any_extensions`].
#[repr(transparent)]
#[must_use = "declare a Token-2022 account extension policy before reading fields"]
pub struct UncheckedToken2022AccountRef<'a>(
	Ref<'a, crate::token_2022::state::StateWithExtensions<crate::token_2022::state::TokenAccount>>,
);

impl<'a> UncheckedToken2022AccountRef<'a> {
	/// Validate `account` as a Token-2022 token account without declaring an
	/// extension policy yet.
	#[inline]
	pub fn from_account_view(account: &'a AccountView) -> Result<Self, ProgramError> {
		crate::token_2022::state::StateWithExtensions::<
			crate::token_2022::state::TokenAccount,
		>::from_account_view(account)
		.map(Self)
	}

	/// Require every Token-2022 extension on this token account to appear in
	/// `allowed`.
	#[inline]
	pub fn assert_extensions_allowed(
		self,
		allowed: &[crate::token_2022::state::ExtensionType],
	) -> Result<
		Ref<
			'a,
			crate::token_2022::state::StateWithExtensions<crate::token_2022::state::TokenAccount>,
		>,
		ProgramError,
	> {
		validate_extensions_allowed(&self.0, allowed)?;

		Ok(self.0)
	}

	/// Reject every Token-2022 extension on this token account.
	#[inline]
	pub fn assert_no_extensions(
		self,
	) -> Result<
		Ref<
			'a,
			crate::token_2022::state::StateWithExtensions<crate::token_2022::state::TokenAccount>,
		>,
		ProgramError,
	> {
		self.assert_extensions_allowed(&[])
	}

	/// Accept only the default Token-2022 ATA extension set
	/// ([`ATA_DEFAULT_EXTENSIONS`], i.e. `ImmutableOwner`).
	#[inline]
	pub fn assert_ata_default_extensions(
		self,
	) -> Result<
		Ref<
			'a,
			crate::token_2022::state::StateWithExtensions<crate::token_2022::state::TokenAccount>,
		>,
		ProgramError,
	> {
		self.assert_extensions_allowed(ATA_DEFAULT_EXTENSIONS)
	}

	/// Explicitly opt in to reading this Token-2022 token account regardless of
	/// which extensions are present.
	#[inline(always)]
	#[must_use]
	pub fn allow_any_extensions(
		self,
	) -> Ref<
		'a,
		crate::token_2022::state::StateWithExtensions<crate::token_2022::state::TokenAccount>,
	> {
		self.0
	}
}

enum TokenMintRefInner<'a> {
	Legacy(Ref<'a, state::Mint>),
	Token2022(
		Ref<'a, crate::token_2022::state::StateWithExtensions<crate::token_2022::state::Mint>>,
	),
}

enum TokenAccountRefInner<'a> {
	Legacy(Ref<'a, state::TokenAccount>),
	Token2022(
		Ref<
			'a,
			crate::token_2022::state::StateWithExtensions<crate::token_2022::state::TokenAccount>,
		>,
	),
}

/// A validated multi-program mint borrow whose Token-2022 extension policy has
/// not yet been declared.
///
/// Mint fields (`supply`, `decimals`, `mint_authority`, `freeze_authority`) are
/// intentionally unavailable on this type. Call [`Self::assert_no_extensions`],
/// [`Self::assert_extensions_allowed`], or [`Self::allow_any_extensions`] to
/// transition to a [`TokenMintRef`].
#[repr(transparent)]
#[must_use = "declare a Token-2022 extension policy before reading mint fields"]
pub struct UncheckedTokenMintRef<'a>(TokenMintRefInner<'a>);

impl<'a> UncheckedTokenMintRef<'a> {
	/// Validate `account` using the selected canonical token program.
	///
	/// # Errors
	///
	/// Returns `IncorrectProgramId` for unsupported programs, or the validation
	/// error returned by the selected upstream token crate.
	#[inline]
	pub fn from_account_view(
		account: &'a AccountView,
		token_program: &Address,
	) -> Result<Self, ProgramError> {
		if token_program == &ID {
			return state::Mint::from_account_view(account)
				.map(|mint| Self(TokenMintRefInner::Legacy(mint)));
		}

		if token_program == &crate::token_2022::ID {
			return crate::token_2022::state::StateWithExtensions::<
				crate::token_2022::state::Mint,
			>::from_account_view(account)
			.map(|mint| Self(TokenMintRefInner::Token2022(mint)));
		}

		Err(ProgramError::IncorrectProgramId)
	}

	/// Return the canonical program that validated this mint.
	#[inline(always)]
	#[must_use]
	pub const fn program_id(&self) -> &'static Address {
		match &self.0 {
			TokenMintRefInner::Legacy(_) => &ID,
			TokenMintRefInner::Token2022(_) => &crate::token_2022::ID,
		}
	}

	/// Require every Token-2022 extension on this mint to appear in `allowed`.
	///
	/// Legacy SPL Token mints have no extensions and always satisfy the policy.
	#[inline]
	pub fn assert_extensions_allowed(
		self,
		allowed: &[crate::token_2022::state::ExtensionType],
	) -> Result<TokenMintRef<'a>, ProgramError> {
		if let TokenMintRefInner::Token2022(mint) = &self.0 {
			validate_extensions_allowed(mint, allowed)?;
		}

		Ok(TokenMintRef(self.0))
	}

	/// Reject every Token-2022 mint extension.
	#[inline]
	pub fn assert_no_extensions(self) -> Result<TokenMintRef<'a>, ProgramError> {
		self.assert_extensions_allowed(&[])
	}

	/// Explicitly opt in to inspecting this mint regardless of Token-2022
	/// extensions.
	#[inline(always)]
	#[must_use]
	pub fn allow_any_extensions(self) -> TokenMintRef<'a> {
		TokenMintRef(self.0)
	}
}

/// A validated multi-program token-account borrow whose Token-2022 extension
/// policy has not yet been declared.
///
/// Account fields (`amount`, `mint`, `owner`, `delegate`, etc.) are
/// intentionally unavailable on this type. Call [`Self::assert_no_extensions`],
/// [`Self::assert_ata_default_extensions`],
/// [`Self::assert_extensions_allowed`], or [`Self::allow_any_extensions`] to
/// transition to a [`TokenAccountRef`].
#[repr(transparent)]
#[must_use = "declare a Token-2022 extension policy before reading token-account fields"]
pub struct UncheckedTokenAccountRef<'a>(TokenAccountRefInner<'a>);

impl<'a> UncheckedTokenAccountRef<'a> {
	/// Validate `account` using the selected canonical token program.
	///
	/// # Errors
	///
	/// Returns `IncorrectProgramId` for unsupported programs, or the validation
	/// error returned by the selected upstream token crate.
	#[inline]
	pub fn from_account_view(
		account: &'a AccountView,
		token_program: &Address,
	) -> Result<Self, ProgramError> {
		if token_program == &ID {
			return state::TokenAccount::from_account_view(account)
				.map(|acc| Self(TokenAccountRefInner::Legacy(acc)));
		}

		if token_program == &crate::token_2022::ID {
			return crate::token_2022::state::StateWithExtensions::<
				crate::token_2022::state::TokenAccount,
			>::from_account_view(account)
			.map(|acc| Self(TokenAccountRefInner::Token2022(acc)));
		}

		Err(ProgramError::IncorrectProgramId)
	}

	/// Return the canonical program that validated this token account.
	#[inline(always)]
	#[must_use]
	pub const fn program_id(&self) -> &'static Address {
		match &self.0 {
			TokenAccountRefInner::Legacy(_) => &ID,
			TokenAccountRefInner::Token2022(_) => &crate::token_2022::ID,
		}
	}

	#[inline]
	pub(crate) fn inner_owner(&self) -> &Address {
		match &self.0 {
			TokenAccountRefInner::Legacy(account) => account.owner(),
			TokenAccountRefInner::Token2022(account) => account.base.owner(),
		}
	}

	#[inline]
	pub(crate) fn inner_mint(&self) -> &Address {
		match &self.0 {
			TokenAccountRefInner::Legacy(account) => account.mint(),
			TokenAccountRefInner::Token2022(account) => account.base.mint(),
		}
	}

	/// Require every Token-2022 extension on this token account to appear in
	/// `allowed`.
	///
	/// Legacy SPL Token accounts have no extensions and always satisfy the
	/// policy.
	#[inline]
	pub fn assert_extensions_allowed(
		self,
		allowed: &[crate::token_2022::state::ExtensionType],
	) -> Result<TokenAccountRef<'a>, ProgramError> {
		if let TokenAccountRefInner::Token2022(account) = &self.0 {
			validate_extensions_allowed(account, allowed)?;
		}

		Ok(TokenAccountRef(self.0))
	}

	/// Reject every Token-2022 token-account extension.
	#[inline]
	pub fn assert_no_extensions(self) -> Result<TokenAccountRef<'a>, ProgramError> {
		self.assert_extensions_allowed(&[])
	}

	/// Accept only the default Token-2022 ATA extension set
	/// ([`ATA_DEFAULT_EXTENSIONS`], i.e. `ImmutableOwner`).
	#[inline]
	pub fn assert_ata_default_extensions(self) -> Result<TokenAccountRef<'a>, ProgramError> {
		self.assert_extensions_allowed(ATA_DEFAULT_EXTENSIONS)
	}

	/// Explicitly opt in to inspecting this token account regardless of
	/// Token-2022 extensions (for example, when reading pre/post-CPI balances
	/// after enforcing the mint's extension policy).
	#[inline(always)]
	#[must_use]
	pub fn allow_any_extensions(self) -> TokenAccountRef<'a> {
		TokenAccountRef(self.0)
	}
}

/// A validated mint borrow for either supported SPL Token program whose
/// extension policy has been explicitly declared via [`UncheckedTokenMintRef`].
///
/// The inner representation is private so callers cannot construct a
/// [`TokenMintRef`] directly without first passing through an explicit
/// extension-policy transition on [`UncheckedTokenMintRef`]. Common mint fields
/// are exposed directly; callers that need extensions can call
/// [`Self::token_2022`] or [`Self::legacy`].
#[repr(transparent)]
pub struct TokenMintRef<'a>(TokenMintRefInner<'a>);

impl TokenMintRef<'_> {
	/// Return the program that validated this mint.
	#[inline]
	pub const fn program_id(&self) -> &'static Address {
		match &self.0 {
			TokenMintRefInner::Legacy(_) => &ID,
			TokenMintRefInner::Token2022(_) => &crate::token_2022::ID,
		}
	}

	/// Borrow the legacy mint when this view belongs to SPL Token.
	#[inline]
	pub fn legacy(&self) -> Option<&state::Mint> {
		match &self.0 {
			TokenMintRefInner::Legacy(mint) => Some(mint),
			TokenMintRefInner::Token2022(_) => None,
		}
	}

	/// Borrow the complete Token-2022 state when extensions are available.
	#[inline]
	pub fn token_2022(
		&self,
	) -> Option<&crate::token_2022::state::StateWithExtensions<crate::token_2022::state::Mint>> {
		match &self.0 {
			TokenMintRefInner::Legacy(_) => None,
			TokenMintRefInner::Token2022(mint) => Some(mint),
		}
	}

	/// Return the optional mint authority.
	#[inline]
	pub fn mint_authority(&self) -> Option<&Address> {
		match &self.0 {
			TokenMintRefInner::Legacy(mint) => mint.mint_authority(),
			TokenMintRefInner::Token2022(mint) => mint.base.mint_authority(),
		}
	}

	/// Return the total token supply.
	#[inline]
	pub fn supply(&self) -> u64 {
		match &self.0 {
			TokenMintRefInner::Legacy(mint) => mint.supply(),
			TokenMintRefInner::Token2022(mint) => mint.base.supply(),
		}
	}

	/// Return the number of base-ten decimal places.
	#[inline]
	pub fn decimals(&self) -> u8 {
		match &self.0 {
			TokenMintRefInner::Legacy(mint) => mint.decimals(),
			TokenMintRefInner::Token2022(mint) => mint.base.decimals(),
		}
	}

	/// Return whether the mint is initialized.
	#[inline]
	pub fn is_initialized(&self) -> bool {
		match &self.0 {
			TokenMintRefInner::Legacy(mint) => mint.is_initialized(),
			TokenMintRefInner::Token2022(mint) => mint.base.is_initialized(),
		}
	}

	/// Return the optional freeze authority.
	#[inline]
	pub fn freeze_authority(&self) -> Option<&Address> {
		match &self.0 {
			TokenMintRefInner::Legacy(mint) => mint.freeze_authority(),
			TokenMintRefInner::Token2022(mint) => mint.base.freeze_authority(),
		}
	}
}

/// A validated token-account borrow for either supported SPL Token program
/// whose extension policy has been explicitly declared via
/// [`UncheckedTokenAccountRef`].
///
/// The inner representation is private so callers cannot construct a
/// [`TokenAccountRef`] directly without first passing through an explicit
/// extension-policy transition on [`UncheckedTokenAccountRef`]. Common
/// base-account fields are exposed directly; call [`Self::token_2022`] or
/// [`Self::legacy`] when an extension must be inspected.
#[repr(transparent)]
pub struct TokenAccountRef<'a>(TokenAccountRefInner<'a>);

impl TokenAccountRef<'_> {
	/// Return the program that validated this token account.
	#[inline]
	pub const fn program_id(&self) -> &'static Address {
		match &self.0 {
			TokenAccountRefInner::Legacy(_) => &ID,
			TokenAccountRefInner::Token2022(_) => &crate::token_2022::ID,
		}
	}

	/// Borrow the legacy token account when this view belongs to SPL Token.
	#[inline]
	pub fn legacy(&self) -> Option<&state::TokenAccount> {
		match &self.0 {
			TokenAccountRefInner::Legacy(account) => Some(account),
			TokenAccountRefInner::Token2022(_) => None,
		}
	}

	/// Borrow the complete Token-2022 state when extensions are available.
	#[inline]
	pub fn token_2022(
		&self,
	) -> Option<
		&crate::token_2022::state::StateWithExtensions<crate::token_2022::state::TokenAccount>,
	> {
		match &self.0 {
			TokenAccountRefInner::Legacy(_) => None,
			TokenAccountRefInner::Token2022(account) => Some(account),
		}
	}

	/// Return the mint associated with this account.
	#[inline]
	pub fn mint(&self) -> &Address {
		match &self.0 {
			TokenAccountRefInner::Legacy(account) => account.mint(),
			TokenAccountRefInner::Token2022(account) => account.base.mint(),
		}
	}

	/// Return the wallet that owns this token account.
	#[inline]
	pub fn owner(&self) -> &Address {
		match &self.0 {
			TokenAccountRefInner::Legacy(account) => account.owner(),
			TokenAccountRefInner::Token2022(account) => account.base.owner(),
		}
	}

	/// Return the token balance.
	#[inline]
	pub fn amount(&self) -> u64 {
		match &self.0 {
			TokenAccountRefInner::Legacy(account) => account.amount(),
			TokenAccountRefInner::Token2022(account) => account.base.amount(),
		}
	}

	/// Return the optional transfer delegate.
	#[inline]
	pub fn delegate(&self) -> Option<&Address> {
		match &self.0 {
			TokenAccountRefInner::Legacy(account) => account.delegate(),
			TokenAccountRefInner::Token2022(account) => account.base.delegate(),
		}
	}

	/// Return whether this account wraps native SOL.
	#[inline]
	pub fn is_native(&self) -> bool {
		match &self.0 {
			TokenAccountRefInner::Legacy(account) => account.is_native(),
			TokenAccountRefInner::Token2022(account) => account.base.is_native(),
		}
	}

	/// Return the rent reserve for a native account.
	#[inline]
	pub fn native_amount(&self) -> Option<u64> {
		match &self.0 {
			TokenAccountRefInner::Legacy(account) => account.native_amount(),
			TokenAccountRefInner::Token2022(account) => account.base.native_amount(),
		}
	}

	/// Return the amount currently delegated.
	#[inline]
	pub fn delegated_amount(&self) -> u64 {
		match &self.0 {
			TokenAccountRefInner::Legacy(account) => account.delegated_amount(),
			TokenAccountRefInner::Token2022(account) => account.base.delegated_amount(),
		}
	}

	/// Return the optional close authority.
	#[inline]
	pub fn close_authority(&self) -> Option<&Address> {
		match &self.0 {
			TokenAccountRefInner::Legacy(account) => account.close_authority(),
			TokenAccountRefInner::Token2022(account) => account.base.close_authority(),
		}
	}

	/// Return whether the account is initialized.
	#[inline]
	pub fn is_initialized(&self) -> bool {
		match &self.0 {
			TokenAccountRefInner::Legacy(account) => account.is_initialized(),
			TokenAccountRefInner::Token2022(account) => account.base.is_initialized(),
		}
	}

	/// Return whether the account is frozen.
	#[inline]
	pub fn is_frozen(&self) -> bool {
		match &self.0 {
			TokenAccountRefInner::Legacy(account) => account.is_frozen(),
			TokenAccountRefInner::Token2022(account) => account.base.is_frozen(),
		}
	}
}

/// Reconcile the balance change a token CPI already caused.
///
/// Every program holding a vault writes the same three steps by hand: read the
/// token balance before the CPI, invoke, read it again, and check that the
/// observed debit matches the amount the instruction was supposed to move. The
/// transfer builders perform the move; this module is the check that the move
/// did what it claimed.
///
/// Rejecting a mismatch is the point. A CPI that moves less than requested —
/// through a fee, a transfer hook, or a partial transfer — credits the
/// recipient short while the program's own accounting records the full amount,
/// so the two diverge silently. A CPI that moves *more* means the caller's
/// arithmetic is wrong in the other direction. Neither is safe to guess about,
/// so every discrepancy fails with [`crate::PinaProgramError::UnverifiedTransfer`].
pub mod verified {
	use crate::PinaProgramError;
	use crate::ProgramError;

	/// Check that a token balance fell by exactly `amount`.
	///
	/// `before` and `after` are reads of the same account's token balance taken
	/// immediately before and after the CPI. On a validated token account,
	/// `amount()` reads them.
	///
	/// # Errors
	///
	/// Returns [`crate::PinaProgramError::UnverifiedTransfer`] when `amount` is
	/// zero, when the balance did not change, when it changed by a different
	/// amount, or when it increased.
	#[inline]
	pub fn reconcile_debit(before: u64, after: u64, amount: u64) -> Result<(), ProgramError> {
		if amount == 0 {
			return Err(PinaProgramError::UnverifiedTransfer.into());
		}

		let Some(debit) = before.checked_sub(after) else {
			// `after > before` means the account gained tokens during the CPI.
			return Err(PinaProgramError::UnverifiedTransfer.into());
		};

		if debit != amount {
			return Err(PinaProgramError::UnverifiedTransfer.into());
		}

		Ok(())
	}

	/// Check that a token balance rose by *at most* `amount`.
	///
	/// The recipient side cannot always be checked exactly: Token-2022
	/// transfer fees and hooks make the credit smaller than the debit, so a
	/// caller verifying the destination must accept a credit no larger than the
	/// amount it sent. An increase beyond `amount` means the destination
	/// account received tokens from somewhere else in the same instruction, so
	/// the caller's attribution is wrong.
	///
	/// # Errors
	///
	/// Returns [`crate::PinaProgramError::UnverifiedTransfer`] when `amount` is
	/// zero, when the balance did not increase, or when the increase exceeds
	/// `amount`.
	#[inline]
	pub fn reconcile_credit_at_most(
		before: u64,
		after: u64,
		amount: u64,
	) -> Result<(), ProgramError> {
		if amount == 0 {
			return Err(PinaProgramError::UnverifiedTransfer.into());
		}

		let Some(credit) = after.checked_sub(before) else {
			return Err(PinaProgramError::UnverifiedTransfer.into());
		};

		if credit == 0 || credit > amount {
			return Err(PinaProgramError::UnverifiedTransfer.into());
		}

		Ok(())
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::token_2022::state::ExtensionType;

	#[test]
	fn extensions_in_allowlist_accepts_subset_and_rejects_disallowed() {
		assert_eq!(extensions_in_allowlist(&[], ATA_DEFAULT_EXTENSIONS), Ok(()));
		assert_eq!(
			extensions_in_allowlist(&[ExtensionType::ImmutableOwner], ATA_DEFAULT_EXTENSIONS),
			Ok(())
		);
		assert_eq!(
			extensions_in_allowlist(
				&[
					ExtensionType::ImmutableOwner,
					ExtensionType::TransferFeeAmount
				],
				ATA_DEFAULT_EXTENSIONS,
			),
			Err(ProgramError::InvalidAccountData)
		);
	}
}
