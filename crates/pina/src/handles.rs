//! Zero-cost, `!Copy` account capability handles for compile-time privilege
//! enforcement.
//!
//! Raw Pinocchio [`AccountView`] values implement `Copy`, which lets a handler
//! copy a read-only `&AccountView` into a local `mut` binding and call mutating
//! runtime methods (`resize`, `try_borrow_mut`, `set_lamports`, `close`).
//!
//! Pina's capability handles wrap `&AccountView` and `&mut AccountView` in
//! `#[repr(transparent)]`, `!Copy`, `!Clone` newtypes that carry Solana's
//! account privilege invariants in the Rust type system with zero compute-unit
//! overhead:
//!
//! - [`ReadonlyAccount`] — shared read-only access with no mutating methods and
//!   no `Deref<Target = AccountView>`.
//! - [`WritableAccount`] — validated writable at construction; unlocks mutable
//!   borrows, resizing, lamport mutation, zeroed account closing, and
//!   infallible writable [`CpiHandle`] construction.
//! - [`SignerAccount`] — validated signer at construction (read-only); derefs
//!   to [`ReadonlyAccount`].
//! - [`WritableSignerAccount`] — validated writable and signer at construction;
//!   derefs (immutably) to [`WritableAccount`] and forwards mutating methods
//!   explicitly without implementing `DerefMut`, so callers cannot overwrite
//!   the inner handle with a non-signer.
//! - [`ReadonlyAccounts`] and [`WritableAccounts`] — capability-preserving
//!   wrappers for `#[pina(remaining)]` trailing account slices.

use core::ops::Deref;

use pinocchio::AccountView;
use pinocchio::Address;
#[cfg(feature = "account-resize")]
use pinocchio::Resize;
use pinocchio::account::Ref;
use pinocchio::account::RefMut;
use pinocchio::error::ProgramError;

use crate::AsAccount;
#[cfg(feature = "compact")]
use crate::AsCompactAccount;
#[cfg(feature = "token")]
use crate::AsTokenAccount;
use crate::ClosableAccount;
use crate::CloseAccountWithRecipient;
use crate::CpiHandle;
use crate::CpiProgramId;
use crate::LamportTransfer;
use crate::PinaAccount;
#[cfg(feature = "compact")]
use crate::PinaCompactAccount;
use crate::Program;
use crate::ProgramResult;
use crate::impls::validate_signer;
use crate::impls::validate_writable;

/// A zero-cost, `!Copy` read-only handle over a Solana [`AccountView`].
///
/// Unlike `&AccountView`, this handle cannot be copied into a local `mut`
/// binding and does not expose `try_borrow_mut`, `resize`, `set_lamports`,
/// `close`, or writable CPI handle constructors.
#[repr(transparent)]
#[derive(Debug)]
pub struct ReadonlyAccount<'a>(&'a AccountView);

impl<'a> ReadonlyAccount<'a> {
	/// Wrap a shared [`AccountView`] reference as a read-only capability handle.
	#[inline(always)]
	#[must_use]
	pub const fn new(account: &'a AccountView) -> Self {
		Self(account)
	}

	/// Return the account's public key.
	#[inline(always)]
	#[must_use]
	pub fn address(&self) -> &'a Address {
		self.0.address()
	}

	/// Return `true` when the account is owned by `owner`.
	#[inline(always)]
	#[must_use]
	pub fn owned_by(&self, owner: &Address) -> bool {
		self.0.owned_by(owner)
	}

	/// Return the account's current lamport balance.
	#[inline(always)]
	#[must_use]
	pub fn lamports(&self) -> u64 {
		self.0.lamports()
	}

	/// Return the length in bytes of the account's data buffer.
	#[inline(always)]
	#[must_use]
	pub fn data_len(&self) -> usize {
		self.0.data_len()
	}

	/// Return `true` when the account has zero bytes of data.
	#[inline(always)]
	#[must_use]
	pub fn is_data_empty(&self) -> bool {
		self.0.is_data_empty()
	}

	/// Return `true` when the account signed the current instruction.
	#[inline(always)]
	#[must_use]
	pub fn is_signer(&self) -> bool {
		self.0.is_signer()
	}

	/// Return `true` when the account was marked writable in the instruction.
	#[inline(always)]
	#[must_use]
	pub fn is_writable(&self) -> bool {
		self.0.is_writable()
	}

	/// Return `true` when the account is marked executable.
	#[inline(always)]
	#[must_use]
	pub fn executable(&self) -> bool {
		self.0.executable()
	}

	/// Immutably borrow the raw account data bytes.
	#[inline(always)]
	pub fn try_borrow(&self) -> Result<Ref<'_, [u8]>, ProgramError> {
		self.0.try_borrow()
	}

	/// Validate ownership and borrow an immutable typed zero-copy account view.
	#[inline(always)]
	pub fn as_account<T>(&self, program_id: &Address) -> Result<Ref<'_, T::Zc>, ProgramError>
	where
		T: PinaAccount,
	{
		self.0.as_account::<T>(program_id)
	}

	/// Validate ownership and inspect a compact account view within `use_account`.
	#[cfg(feature = "compact")]
	#[inline(always)]
	pub fn with_compact_account<T, R>(
		&self,
		program_id: &Address,
		use_account: impl FnOnce(T::Ref<'_>) -> Result<R, ProgramError>,
	) -> Result<R, ProgramError>
	where
		T: PinaCompactAccount,
	{
		self.0.with_compact_account::<T, R>(program_id, use_account)
	}

	/// Upgrade this handle to a [`SignerAccount`] after checking `is_signer()`.
	#[inline(always)]
	pub fn try_as_signer(self) -> Result<SignerAccount<'a>, ProgramError> {
		SignerAccount::try_new(self.0)
	}

	/// Build a read-only [`CpiHandle`] for this account.
	#[inline(always)]
	pub const fn as_cpi_readonly(&self) -> CpiHandle<'a> {
		CpiHandle::readonly(self.0)
	}

	/// Build a read-only signer [`CpiHandle`] (for transaction or PDA signers).
	#[inline(always)]
	pub const fn as_cpi_readonly_signer(&self) -> CpiHandle<'a> {
		CpiHandle::readonly_signer(self.0)
	}

	/// Validate this account as executable CPI target program `P`.
	#[inline(always)]
	pub fn try_as_program<P: CpiProgramId>(&self) -> Result<Program<'a, P>, ProgramError> {
		Program::try_new(self.0)
	}

	/// Explicit escape hatch exposing the underlying `&AccountView` for
	/// third-party Pinocchio CPI builders.
	///
	/// Avoid copying the returned `AccountView` into a `mut` binding; prefer
	/// [`Self::as_cpi_readonly`] or Pina's typed CPI helpers whenever possible.
	#[inline(always)]
	#[must_use]
	pub const fn as_unchecked_account_view(&self) -> &'a AccountView {
		self.0
	}
}

/// A zero-cost, `!Copy` writable handle over a Solana [`AccountView`].
///
/// Construction enforces [`AccountView::is_writable`], so every mutating
/// operation and writable CPI handle constructor on this type is statically
/// gated on writability.
#[repr(transparent)]
#[derive(Debug)]
pub struct WritableAccount<'a>(&'a mut AccountView);

impl<'a> WritableAccount<'a> {
	/// Validate that `account` is writable and wrap it as a [`WritableAccount`].
	#[inline(always)]
	pub fn try_new(account: &'a mut AccountView) -> Result<Self, ProgramError> {
		validate_writable(*account)?;

		Ok(Self(account))
	}

	/// Internal constructor used after `AccountsCursor` or route prechecks have
	/// already proved writability.
	#[inline(always)]
	#[must_use]
	pub(crate) const fn __from_verified(account: &'a mut AccountView) -> Self {
		Self(account)
	}

	/// Downgrade this writable handle to a shared [`ReadonlyAccount`].
	#[inline(always)]
	#[must_use]
	pub const fn as_readonly(&self) -> ReadonlyAccount<'_> {
		ReadonlyAccount(self.0)
	}

	/// Return the account's public key.
	#[inline(always)]
	#[must_use]
	pub fn address(&self) -> &Address {
		self.0.address()
	}

	/// Return `true` when the account is owned by `owner`.
	#[inline(always)]
	#[must_use]
	pub fn owned_by(&self, owner: &Address) -> bool {
		self.0.owned_by(owner)
	}

	/// Return the account's current lamport balance.
	#[inline(always)]
	#[must_use]
	pub fn lamports(&self) -> u64 {
		self.0.lamports()
	}

	/// Return the length in bytes of the account's data buffer.
	#[inline(always)]
	#[must_use]
	pub fn data_len(&self) -> usize {
		self.0.data_len()
	}

	/// Return `true` when the account has zero bytes of data.
	#[inline(always)]
	#[must_use]
	pub fn is_data_empty(&self) -> bool {
		self.0.is_data_empty()
	}

	/// Return `true` when the account signed the current instruction.
	#[inline(always)]
	#[must_use]
	pub fn is_signer(&self) -> bool {
		self.0.is_signer()
	}

	/// Immutably borrow the raw account data bytes.
	#[inline(always)]
	pub fn try_borrow(&self) -> Result<Ref<'_, [u8]>, ProgramError> {
		self.0.try_borrow()
	}

	/// Mutably borrow the raw account data bytes.
	#[inline(always)]
	pub fn try_borrow_mut(&mut self) -> Result<RefMut<'_, [u8]>, ProgramError> {
		self.0.try_borrow_mut()
	}

	/// Directly set the account's lamport balance.
	#[inline(always)]
	pub fn set_lamports(&mut self, lamports: u64) {
		self.0.set_lamports(lamports);
	}

	/// Resize the account's data buffer to `new_len` bytes.
	///
	/// Writability was already enforced when constructing this handle.
	#[cfg(feature = "account-resize")]
	#[inline(always)]
	pub fn resize(&mut self, new_len: usize) -> ProgramResult {
		self.0.resize(new_len)
	}

	/// Validate ownership and borrow an immutable typed zero-copy account view.
	#[inline(always)]
	pub fn as_account<T>(&self, program_id: &Address) -> Result<Ref<'_, T::Zc>, ProgramError>
	where
		T: PinaAccount,
	{
		self.0.as_account::<T>(program_id)
	}

	/// Validate ownership and borrow a mutable typed zero-copy account view.
	#[inline(always)]
	pub fn as_account_mut<T>(
		&mut self,
		program_id: &Address,
	) -> Result<RefMut<'_, T::Zc>, ProgramError>
	where
		T: PinaAccount,
	{
		self.0.as_account_mut::<T>(program_id)
	}

	/// Validate ownership and inspect a compact account view within `use_account`.
	#[cfg(feature = "compact")]
	#[inline(always)]
	pub fn with_compact_account<T, R>(
		&self,
		program_id: &Address,
		use_account: impl FnOnce(T::Ref<'_>) -> Result<R, ProgramError>,
	) -> Result<R, ProgramError>
	where
		T: PinaCompactAccount,
	{
		self.0.with_compact_account::<T, R>(program_id, use_account)
	}

	/// Apply `patch` to a compact account after validating owner and data.
	///
	/// Structural validation and patch failures leave the existing account
	/// bytes unchanged. When the `validation` feature is enabled and
	/// post-patch application validation fails, the patched bytes remain in
	/// place until the instruction aborts, so callers must propagate returned
	/// errors rather than catching and continuing.
	#[cfg(feature = "compact")]
	#[inline(always)]
	pub fn update_compact_account<T>(
		&mut self,
		program_id: &Address,
		patch: &T::Patch<'_>,
	) -> Result<usize, ProgramError>
	where
		T: PinaCompactAccount,
	{
		self.0.update_compact_account::<T>(program_id, patch)
	}

	/// Debit `lamports` from this program-owned account and credit `recipient`.
	#[inline(always)]
	pub fn send_owned<R: WritableTarget>(
		&mut self,
		program_id: &Address,
		lamports: u64,
		recipient: &mut R,
	) -> ProgramResult {
		self.0.send_owned(
			program_id,
			lamports,
			recipient.writable_view_mut(sealed_writable_target::WritableTargetToken),
		)
	}

	/// Zero this account's data bytes, transfer all lamports to `recipient`,
	/// and close the account.
	#[inline(always)]
	pub fn close_with_recipient<R: WritableTarget>(
		&mut self,
		program_id: &Address,
		recipient: &mut R,
	) -> ProgramResult {
		self.0.close_with_recipient(
			program_id,
			recipient.writable_view_mut(sealed_writable_target::WritableTargetToken),
		)
	}

	/// Verify that this account holds closable schema `T`, zero its data bytes,
	/// transfer all lamports to `recipient`, and close the account.
	///
	/// Accounts declared with `#[account(..., non_closable)]` do not implement
	/// [`ClosableAccount`] and fail to compile when passed here.
	#[inline(always)]
	pub fn close_account_typed<T: ClosableAccount>(
		&mut self,
		program_id: &Address,
		recipient: &mut dyn WritableTarget,
	) -> ProgramResult {
		self.0.close_account_typed::<T>(
			program_id,
			recipient.writable_view_mut(sealed_writable_target::WritableTargetToken),
		)
	}

	/// Upgrade this handle to a [`WritableSignerAccount`] after checking
	/// `is_signer()`.
	#[inline(always)]
	pub fn try_as_signer(self) -> Result<WritableSignerAccount<'a>, ProgramError> {
		WritableSignerAccount::__from_verified_writable(self.0)
	}

	/// Build a read-only [`CpiHandle`] for this account.
	#[inline(always)]
	pub const fn as_cpi_readonly(&self) -> CpiHandle<'_> {
		CpiHandle::readonly(self.0)
	}

	/// Build a read-only signer [`CpiHandle`] for this account.
	#[inline(always)]
	pub const fn as_cpi_readonly_signer(&self) -> CpiHandle<'_> {
		CpiHandle::readonly_signer(self.0)
	}

	/// Build a writable [`CpiHandle`] without repeating the runtime
	/// writability check.
	#[inline(always)]
	pub const fn as_cpi_writable(&self) -> CpiHandle<'_> {
		CpiHandle::from_verified_writable(self.0, false)
	}

	/// Build a writable signer [`CpiHandle`] without repeating the runtime
	/// writability check.
	#[inline(always)]
	pub const fn as_cpi_writable_signer(&self) -> CpiHandle<'_> {
		CpiHandle::from_verified_writable(self.0, true)
	}

	/// Explicit escape hatch exposing the underlying `&AccountView` for
	/// third-party Pinocchio CPI builders.
	#[inline(always)]
	#[must_use]
	pub const fn as_unchecked_account_view(&self) -> &AccountView {
		self.0
	}

	/// Consume this writable capability and return the underlying
	/// `&mut AccountView` for third-party builders that require raw mutable
	/// access.
	///
	/// Consuming the handle prevents replacing the inner `AccountView` with a
	/// read-only view and continuing to use the handle as a verified
	/// [`WritableAccount`].
	#[inline(always)]
	#[must_use]
	pub const fn into_unchecked_account_view_mut(self) -> &'a mut AccountView {
		self.0
	}
}

mod sealed_writable_target {
	use crate::AccountView;

	/// Crate-private token preventing external crates from invoking
	/// [`SealedWritableTarget::writable_view_mut`] even through a generic
	/// `T: WritableTarget` bound.
	pub struct WritableTargetToken;

	pub trait SealedWritableTarget {
		fn writable_view_mut(&mut self, token: WritableTargetToken) -> &mut AccountView;
	}

	impl SealedWritableTarget for super::WritableAccount<'_> {
		#[inline(always)]
		fn writable_view_mut(&mut self, _: WritableTargetToken) -> &mut AccountView {
			self.0
		}
	}

	impl SealedWritableTarget for super::WritableSignerAccount<'_> {
		#[inline(always)]
		fn writable_view_mut(&mut self, _: WritableTargetToken) -> &mut AccountView {
			self.0.0
		}
	}
}

/// Sealed capability bound satisfied by [`WritableAccount`] and
/// [`WritableSignerAccount`].
///
/// Allows lamport transfers and account closures to target either a plain
/// writable account or a writable signer without exposing `DerefMut` on
/// [`WritableSignerAccount`].
pub trait WritableTarget: sealed_writable_target::SealedWritableTarget {}

impl WritableTarget for WritableAccount<'_> {}
impl WritableTarget for WritableSignerAccount<'_> {}

/// A zero-cost, `!Copy` read-only signer handle over a Solana [`AccountView`].
///
/// Construction enforces [`AccountView::is_signer`]. All read-only inspection
/// methods are inherited through [`Deref<Target = ReadonlyAccount<'a>>`].
#[repr(transparent)]
#[derive(Debug)]
pub struct SignerAccount<'a>(ReadonlyAccount<'a>);

impl<'a> SignerAccount<'a> {
	/// Validate that `account` is a signer and wrap it as a [`SignerAccount`].
	#[inline(always)]
	pub fn try_new(account: &'a AccountView) -> Result<Self, ProgramError> {
		validate_signer(*account)?;

		Ok(Self(ReadonlyAccount(account)))
	}

	/// Internal constructor used after the table dispatcher has already verified
	/// [`AccountView::is_signer`].
	#[inline(always)]
	#[must_use]
	pub(crate) const fn __from_verified(account: &'a AccountView) -> Self {
		Self(ReadonlyAccount(account))
	}

	/// Consume this signer handle and return the underlying [`ReadonlyAccount`].
	#[inline(always)]
	#[must_use]
	pub const fn into_readonly(self) -> ReadonlyAccount<'a> {
		self.0
	}
}

impl<'a> Deref for SignerAccount<'a> {
	type Target = ReadonlyAccount<'a>;

	#[inline(always)]
	fn deref(&self) -> &Self::Target {
		&self.0
	}
}

/// A zero-cost, `!Copy` writable signer handle over a Solana [`AccountView`].
///
/// Construction enforces both [`AccountView::is_writable`] and
/// [`AccountView::is_signer`]. Shared operations are inherited through
/// [`Deref<Target = WritableAccount<'a>>`], while mutating operations are
/// forwarded directly rather than via `DerefMut` so callers cannot overwrite
/// the inner [`WritableAccount`] with a non-signer handle.
#[repr(transparent)]
#[derive(Debug)]
pub struct WritableSignerAccount<'a>(WritableAccount<'a>);

impl<'a> WritableSignerAccount<'a> {
	/// Validate that `account` is both writable and a signer, then wrap it.
	#[inline(always)]
	pub fn try_new(account: &'a mut AccountView) -> Result<Self, ProgramError> {
		validate_writable(*account)?;
		validate_signer(*account)?;

		Ok(Self(WritableAccount(account)))
	}

	/// Internal constructor used after `AccountsCursor` or [`WritableAccount`]
	/// has already proved writability.
	#[inline(always)]
	pub(crate) fn __from_verified_writable(
		account: &'a mut AccountView,
	) -> Result<Self, ProgramError> {
		validate_signer(*account)?;

		Ok(Self(WritableAccount(account)))
	}

	/// Internal constructor used after the table dispatcher has already verified
	/// both [`AccountView::is_writable`] and [`AccountView::is_signer`].
	#[inline(always)]
	#[must_use]
	pub(crate) const fn __from_verified_writable_signer(account: &'a mut AccountView) -> Self {
		Self(WritableAccount(account))
	}

	/// Consume this handle and downgrade to a [`WritableAccount`].
	#[inline(always)]
	#[must_use]
	pub const fn into_writable(self) -> WritableAccount<'a> {
		self.0
	}

	/// Borrow this handle as a read-only [`SignerAccount`].
	#[inline(always)]
	#[must_use]
	pub const fn as_signer(&self) -> SignerAccount<'_> {
		SignerAccount(ReadonlyAccount(self.0.0))
	}

	/// Mutably borrow the raw account data bytes.
	#[inline(always)]
	pub fn try_borrow_mut(&mut self) -> Result<RefMut<'_, [u8]>, ProgramError> {
		self.0.try_borrow_mut()
	}

	/// Directly set the account's lamport balance.
	#[inline(always)]
	pub fn set_lamports(&mut self, lamports: u64) {
		self.0.set_lamports(lamports);
	}

	/// Resize the account's data buffer to `new_len` bytes.
	#[cfg(feature = "account-resize")]
	#[inline(always)]
	pub fn resize(&mut self, new_len: usize) -> ProgramResult {
		self.0.resize(new_len)
	}

	/// Validate ownership and borrow a mutable typed zero-copy account view.
	#[inline(always)]
	pub fn as_account_mut<T>(
		&mut self,
		program_id: &Address,
	) -> Result<RefMut<'_, T::Zc>, ProgramError>
	where
		T: PinaAccount,
	{
		self.0.as_account_mut::<T>(program_id)
	}

	/// Apply `patch` to a compact account after validating owner and data.
	///
	/// See [`WritableAccount::update_compact_account`] for rollback semantics.
	#[cfg(feature = "compact")]
	#[inline(always)]
	pub fn update_compact_account<T>(
		&mut self,
		program_id: &Address,
		patch: &T::Patch<'_>,
	) -> Result<usize, ProgramError>
	where
		T: PinaCompactAccount,
	{
		self.0.update_compact_account::<T>(program_id, patch)
	}

	/// Debit `lamports` from this program-owned account and credit `recipient`.
	#[inline(always)]
	pub fn send_owned<R: WritableTarget>(
		&mut self,
		program_id: &Address,
		lamports: u64,
		recipient: &mut R,
	) -> ProgramResult {
		self.0.send_owned(program_id, lamports, recipient)
	}

	/// Zero this account's data bytes, transfer all lamports to `recipient`,
	/// and close the account.
	#[inline(always)]
	pub fn close_with_recipient<R: WritableTarget>(
		&mut self,
		program_id: &Address,
		recipient: &mut R,
	) -> ProgramResult {
		self.0.close_with_recipient(program_id, recipient)
	}

	/// Verify that this account holds closable schema `T`, zero its data bytes,
	/// transfer all lamports to `recipient`, and close the account.
	#[inline(always)]
	pub fn close_account_typed<T: ClosableAccount>(
		&mut self,
		program_id: &Address,
		recipient: &mut dyn WritableTarget,
	) -> ProgramResult {
		self.0.close_account_typed::<T>(program_id, recipient)
	}

	/// Consume this writable-signer capability and return the underlying
	/// `&mut AccountView`.
	#[inline(always)]
	#[must_use]
	pub const fn into_unchecked_account_view_mut(self) -> &'a mut AccountView {
		self.0.into_unchecked_account_view_mut()
	}
}

impl<'a> Deref for WritableSignerAccount<'a> {
	type Target = WritableAccount<'a>;

	#[inline(always)]
	fn deref(&self) -> &Self::Target {
		&self.0
	}
}

/// A zero-cost capability handle over a slice of read-only trailing accounts.
///
/// Use this as a `#[pina(remaining)]` field type in `#[derive(Accounts)]` to
/// inspect trailing accounts without exposing raw `Copy` [`AccountView`]s.
#[repr(transparent)]
#[derive(Debug)]
pub struct ReadonlyAccounts<'a>(&'a [AccountView]);

impl<'a> ReadonlyAccounts<'a> {
	/// Wrap an immutable account slice.
	#[inline(always)]
	#[must_use]
	pub const fn new(accounts: &'a [AccountView]) -> Self {
		Self(accounts)
	}

	/// Return the number of accounts in this slice.
	#[inline(always)]
	#[must_use]
	pub const fn len(&self) -> usize {
		self.0.len()
	}

	/// Return `true` when this slice contains no accounts.
	#[inline(always)]
	#[must_use]
	pub const fn is_empty(&self) -> bool {
		self.0.is_empty()
	}

	/// Return the account at `index` as a [`ReadonlyAccount`].
	#[inline(always)]
	#[must_use]
	pub fn get(&self, index: usize) -> Option<ReadonlyAccount<'a>> {
		self.0.get(index).map(ReadonlyAccount)
	}

	/// Iterate over every account in this slice as a [`ReadonlyAccount`].
	#[inline(always)]
	pub fn iter(&self) -> impl ExactSizeIterator<Item = ReadonlyAccount<'a>> {
		self.0.iter().map(ReadonlyAccount)
	}

	/// Explicit escape hatch exposing the underlying `&[AccountView]`.
	#[inline(always)]
	#[must_use]
	pub const fn as_unchecked_slice(&self) -> &'a [AccountView] {
		self.0
	}
}

/// A zero-cost capability handle over a slice of validated writable trailing
/// accounts.
///
/// Use this as a `#[pina(remaining)]` field type in `#[derive(Accounts)]`.
/// Construction guarantees every element in the slice is writable.
#[repr(transparent)]
#[derive(Debug)]
pub struct WritableAccounts<'a>(&'a mut [AccountView]);

impl<'a> WritableAccounts<'a> {
	/// Validate that every account in `accounts` is writable, then wrap the slice.
	#[inline]
	pub fn try_new(accounts: &'a mut [AccountView]) -> Result<Self, ProgramError> {
		for account in &*accounts {
			validate_writable(*account)?;
		}

		Ok(Self(accounts))
	}

	/// Internal constructor used after `AccountsCursor` has already verified
	/// every account in the slice is writable.
	#[inline(always)]
	#[must_use]
	pub(crate) const fn __from_verified(accounts: &'a mut [AccountView]) -> Self {
		Self(accounts)
	}

	/// Return the number of accounts in this slice.
	#[inline(always)]
	#[must_use]
	pub const fn len(&self) -> usize {
		self.0.len()
	}

	/// Return `true` when this slice contains no accounts.
	#[inline(always)]
	#[must_use]
	pub const fn is_empty(&self) -> bool {
		self.0.is_empty()
	}

	/// Downgrade this slice to a shared [`ReadonlyAccounts`] handle.
	#[inline(always)]
	#[must_use]
	pub const fn as_readonly(&self) -> ReadonlyAccounts<'_> {
		ReadonlyAccounts(self.0)
	}

	/// Return the account at `index` as a [`ReadonlyAccount`].
	#[inline(always)]
	#[must_use]
	pub fn get(&self, index: usize) -> Option<ReadonlyAccount<'_>> {
		self.0.get(index).map(ReadonlyAccount)
	}

	/// Return the account at `index` as a [`WritableAccount`].
	#[inline(always)]
	#[must_use]
	pub fn get_mut(&mut self, index: usize) -> Option<WritableAccount<'_>> {
		self.0.get_mut(index).map(WritableAccount)
	}

	/// Iterate over every account in this slice as a [`ReadonlyAccount`].
	#[inline(always)]
	pub fn iter(&self) -> impl ExactSizeIterator<Item = ReadonlyAccount<'_>> {
		self.0.iter().map(ReadonlyAccount)
	}

	/// Iterate mutably over every account in this slice as a [`WritableAccount`].
	#[inline(always)]
	pub fn iter_mut(&mut self) -> impl ExactSizeIterator<Item = WritableAccount<'_>> {
		self.0.iter_mut().map(WritableAccount)
	}

	/// Explicit escape hatch exposing the underlying `&[AccountView]`.
	#[inline(always)]
	#[must_use]
	pub const fn as_unchecked_slice(&self) -> &[AccountView] {
		self.0
	}

	/// Consume this writable-slice capability and return the underlying
	/// `&mut [AccountView]`.
	///
	/// Consuming the handle prevents overwriting slice elements with read-only
	/// views while retaining the [`WritableAccounts`] invariant.
	#[inline(always)]
	#[must_use]
	pub const fn into_unchecked_slice_mut(self) -> &'a mut [AccountView] {
		self.0
	}
}

#[cfg(feature = "token")]
macro_rules! impl_as_token_account_for_handle {
	($ty:ty) => {
		impl AsTokenAccount for $ty {
			#[inline]
			fn as_token_mint(&self) -> Result<Ref<'_, crate::token::state::Mint>, ProgramError> {
				self.0.as_token_mint()
			}

			#[inline]
			fn as_token_mint_for_program(
				&self,
				token_program: &Address,
			) -> Result<crate::token::UncheckedTokenMintRef<'_>, ProgramError> {
				self.0.as_token_mint_for_program(token_program)
			}

			#[inline]
			fn as_token_account(
				&self,
			) -> Result<Ref<'_, crate::token::state::TokenAccount>, ProgramError> {
				self.0.as_token_account()
			}

			#[inline]
			fn as_token_account_for_program(
				&self,
				token_program: &Address,
			) -> Result<crate::token::UncheckedTokenAccountRef<'_>, ProgramError> {
				self.0.as_token_account_for_program(token_program)
			}

			#[inline]
			fn as_token_2022_mint(
				&self,
			) -> Result<crate::token::UncheckedToken2022MintRef<'_>, ProgramError> {
				self.0.as_token_2022_mint()
			}

			#[inline]
			fn as_token_2022_account(
				&self,
			) -> Result<crate::token::UncheckedToken2022AccountRef<'_>, ProgramError> {
				self.0.as_token_2022_account()
			}

			#[inline]
			fn as_associated_token_account(
				&self,
				wallet: &Address,
				mint: &Address,
				token_program: &Address,
			) -> Result<crate::token::UncheckedTokenAccountRef<'_>, ProgramError> {
				self.0
					.as_associated_token_account(wallet, mint, token_program)
			}
		}
	};
}

#[cfg(feature = "token")]
impl_as_token_account_for_handle!(ReadonlyAccount<'_>);

#[cfg(feature = "token")]
impl_as_token_account_for_handle!(WritableAccount<'_>);

#[cfg(test)]
#[allow(unsafe_code)]
mod tests {
	use super::*;
	use crate::pinocchio::account::NOT_BORROWED;
	use crate::pinocchio::account::RuntimeAccount;

	#[repr(C)]
	struct TestAccount {
		header: RuntimeAccount,
		data: [u8; 8],
	}

	impl TestAccount {
		fn new(address: Address, writable: bool, signer: bool) -> Self {
			Self {
				header: RuntimeAccount {
					borrow_state: NOT_BORROWED,
					is_signer: u8::from(signer),
					is_writable: u8::from(writable),
					executable: 0,
					padding: [0; 4],
					address,
					owner: Address::default(),
					lamports: 0,
					data_len: 8,
				},
				data: [0; 8],
			}
		}

		fn view(&mut self) -> AccountView {
			// SAFETY: `TestAccount` is `repr(C)` with 8 trailing bytes matching `data_len`.
			unsafe { AccountView::new_unchecked(core::ptr::addr_of_mut!(self.header)) }
		}
	}

	#[test]
	fn table_verified_signer_constructors_preserve_underlying_view() {
		let addr_a = Address::new_from_array([11; 32]);
		let addr_b = Address::new_from_array([22; 32]);
		let mut raw_a = TestAccount::new(addr_a, false, true);
		let mut raw_b = TestAccount::new(addr_b, true, true);
		let view_a = raw_a.view();
		let mut view_b = raw_b.view();

		let signer = SignerAccount::__from_verified(&view_a);
		assert_eq!(signer.address(), &addr_a);

		let writable_signer = WritableSignerAccount::__from_verified_writable_signer(&mut view_b);
		assert_eq!(writable_signer.address(), &addr_b);
	}
}
