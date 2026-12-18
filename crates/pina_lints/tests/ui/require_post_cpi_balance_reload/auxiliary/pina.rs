#![allow(dead_code)]

//! Minimal mock of `pina`'s token-account extension policy helpers for
//! `require_post_cpi_balance_reload` UI tests.

pub struct AccountView;
pub struct UncheckedTokenAccountRef;
pub struct TokenAccountRef;

impl AccountView {
	pub fn as_token_account(&self, _program: &AccountView) -> Result<UncheckedTokenAccountRef, ()> {
		Ok(UncheckedTokenAccountRef)
	}
}

impl UncheckedTokenAccountRef {
	pub fn assert_no_extensions(self) -> Result<TokenAccountRef, ()> {
		Ok(TokenAccountRef)
	}

	pub fn allow_any_extensions(self) -> TokenAccountRef {
		TokenAccountRef
	}

	/// A non-passthrough method whose return value does not represent the
	/// receiver account (e.g., reading a separate companion account).
	pub fn unrelated_account(self) -> TokenAccountRef {
		TokenAccountRef
	}
}

impl TokenAccountRef {
	pub fn amount(&self) -> u64 {
		0
	}
}

pub struct AccountsCursor<'a> {
	accounts: &'a [AccountView],
	index: usize,
}

impl<'a> AccountsCursor<'a> {
	pub fn new(accounts: &'a [AccountView]) -> Self {
		Self { accounts, index: 0 }
	}

	pub fn next_account(&mut self) -> Result<&'a AccountView, ()> {
		let account = self.accounts.get(self.index).ok_or(())?;
		self.index += 1;
		Ok(account)
	}

	pub fn current(&mut self) -> Result<&'a AccountView, ()> {
		self.accounts.get(self.index).ok_or(())
	}
}
