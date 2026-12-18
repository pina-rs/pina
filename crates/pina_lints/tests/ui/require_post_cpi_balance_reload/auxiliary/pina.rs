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
