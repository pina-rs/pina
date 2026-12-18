// aux-build: pina.rs
// normalize-stderr-test: "\n$" -> ""

#![allow(dead_code)]

extern crate pina;

use pina::AccountView;

struct TransferChecked;

impl TransferChecked {
	fn new(
		_: &AccountView,
		_: &AccountView,
		_: &AccountView,
		_: &AccountView,
		_: u64,
		_: u8,
	) -> Self {
		Self
	}

	fn invoke_with_program(&self, _program: &AccountView) -> Result<(), ()> {
		Ok(())
	}
}

// 1. `pina` `assert_*` method passes receiver through (no error).
fn process_with_assert_no_extensions(
	source: &AccountView,
	mint: &AccountView,
	vault: &AccountView,
	owner: &AccountView,
) -> Result<(), ()> {
	let _before = vault
		.as_token_account(owner)?
		.assert_no_extensions()?
		.amount();
	TransferChecked::new(source, mint, vault, owner, 10, 0).invoke_with_program(owner)?;
	let _after = vault
		.as_token_account(owner)?
		.assert_no_extensions()?
		.amount();
	Ok(())
}

// 2. `pina` `allow_any_extensions` + `core::result::Result::unwrap` pass receiver through (no error).
fn process_with_allow_any_extensions_and_core_unwrap(
	source: &AccountView,
	mint: &AccountView,
	vault: &AccountView,
	owner: &AccountView,
) -> Result<(), ()> {
	let _before = vault
		.as_token_account(owner)
		.unwrap()
		.allow_any_extensions()
		.amount();
	TransferChecked::new(source, mint, vault, owner, 10, 0).invoke_with_program(owner)?;
	let _after = vault
		.as_token_account(owner)
		.unwrap()
		.allow_any_extensions()
		.amount();
	Ok(())
}

// 3. A non-passthrough `pina` method MUST NOT be treated as reloading `vault`.
fn process_with_non_passthrough_pina_method(
	source: &AccountView,
	mint: &AccountView,
	vault: &AccountView,
	owner: &AccountView,
) -> Result<(), ()> {
	let _before = vault.as_token_account(owner)?.unrelated_account().amount();
	TransferChecked::new(source, mint, vault, owner, 10, 0).invoke_with_program(owner)?;
	//~^ ERROR: transfer into `vault` is not accounted from its observed balance delta
	let _after = vault.as_token_account(owner)?.unrelated_account().amount();
	Ok(())
}

fn main() {}

// compile-fail
