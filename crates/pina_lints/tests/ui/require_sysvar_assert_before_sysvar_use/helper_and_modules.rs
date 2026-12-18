// normalize-stderr-test: "\n$" -> ""
// aux-build: pinocchio.rs
// aux-build: pina.rs
// aux-build: pina_sdk_ids.rs

#![allow(dead_code, noop_method_call)]

extern crate pina;
extern crate pina_sdk_ids;

use pina::AccountInfoValidation;
use pina::ClockView;
use pina_sdk_ids::sysvar;

/// Helper functions without `process`/`instruction` in their name are linted.
fn read_clock_helper(clock_account: &ClockView) -> u64 {
	clock_account.slot()
	//~^ ERROR: raw sysvar access should be preceded by `assert_sysvar()` on the same account
}

fn verified_helper(clock_account: &ClockView) -> Result<u64, ()> {
	clock_account.assert_sysvar(&sysvar::clock::ID)?;
	Ok(clock_account.slot())
}

fn core_method_on_unchecked_sysvar_is_ignored(clock_account: &ClockView) {
	let _ = clock_account.clone();
}

/// Production modules named `snapshots` are never skipped.
mod snapshots {
	use super::*;

	pub fn capture_slot(clock_account: &ClockView) -> u64 {
		clock_account.slot()
		//~^ ERROR: raw sysvar access should be preceded by `assert_sysvar()` on the same account
	}
}

/// Test modules named `tests` are still skipped.
mod tests {
	use super::*;

	pub fn helper_in_tests(clock_account: &ClockView) -> u64 {
		clock_account.slot()
	}
}

struct Holder<'a> {
	clock: &'a ClockView,
}

fn inspect_holder(_holder: &Holder<'_>) {}

fn closure_struct_field_sysvar_flagged(holder: &Holder<'_>) -> u64 {
	let read = || {
		inspect_holder(holder);
		holder.clock.slot()
		//~^ ERROR: raw sysvar access should be preceded by `assert_sysvar()` on the same account
	};
	read()
}

fn main() {}

// compile-fail
