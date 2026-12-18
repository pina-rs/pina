// normalize-stderr-test: "\n$" -> ""
// aux-build: solana_account_view.rs
// aux-build: pinocchio.rs

#![allow(dead_code)]

extern crate pinocchio;
extern crate solana_account_view;

use solana_account_view::AccountView;

struct Cpi;

impl Cpi {
	fn invoke(&self) -> Result<(), ()> {
		Ok(())
	}

	fn invoke_with_unverified_program(&self) -> Result<(), ()> {
		Ok(())
	}

	fn invoke_signed_with_unverified_program(&self) -> Result<(), ()> {
		Ok(())
	}
}

fn if_else_dual_drop_is_safe(account: &mut AccountView, cpi: &Cpi, cond: bool) -> Result<(), ()> {
	let guard = account.try_borrow_mut()?;
	if cond {
		drop(guard);
	} else {
		drop(guard);
	}
	cpi.invoke()
}

fn single_branch_drop_still_flagged(
	account: &mut AccountView,
	cpi: &Cpi,
	cond: bool,
) -> Result<(), ()> {
	let guard = account.try_borrow_mut()?;
	if cond {
		drop(guard);
	}
	cpi.invoke()
	//~^ ERROR: CPI invoked while a mutable account-data borrow is still alive
}

fn unverified_program_cpi_variants_flagged(account: &mut AccountView, cpi: &Cpi) -> Result<(), ()> {
	let _guard = account.try_borrow_mut()?;
	cpi.invoke_with_unverified_program()?;
	//~^ ERROR: CPI invoked while a mutable account-data borrow is still alive
	cpi.invoke_signed_with_unverified_program()
	//~^ ERROR: CPI invoked while a mutable account-data borrow is still alive
}

fn free_function_pinocchio_cpi_flagged(account: &mut AccountView) -> Result<(), ()> {
	let _guard = account.try_borrow_mut()?;
	pinocchio::cpi::invoke()?;
	//~^ ERROR: CPI invoked while a mutable account-data borrow is still alive
	pinocchio::cpi::invoke_signed()
	//~^ ERROR: CPI invoked while a mutable account-data borrow is still alive
}

mod snapshots {
	use super::*;

	pub fn capture_balance(account: &mut AccountView, cpi: &Cpi) -> Result<(), ()> {
		let _guard = account.try_borrow_mut()?;
		cpi.invoke()
		//~^ ERROR: CPI invoked while a mutable account-data borrow is still alive
	}
}

struct TransferInstruction;
impl TransferInstruction {
	fn invoke(&self) -> Result<(), ()> {
		Ok(())
	}
}

struct CpiHelper;
impl CpiHelper {
	fn invoke(&self) -> Result<(), ()> {
		Ok(())
	}
}

fn helper_receiving_guard_param(_guard: solana_account_view::RefMut, cpi: &Cpi) -> Result<(), ()> {
	cpi.invoke()
	//~^ ERROR: CPI invoked while a mutable account-data borrow is still alive
}

fn else_branch_borrow_merged_at_join(
	account: &mut AccountView,
	cpi: &Cpi,
	cond: bool,
) -> Result<(), ()> {
	let _opt = if cond {
		None
	} else {
		Some(account.try_borrow_mut()?)
	};
	cpi.invoke()
	//~^ ERROR: CPI invoked while a mutable account-data borrow is still alive
}

fn wrapped_guard_moved_into_option_and_dropped(
	account: &mut AccountView,
	cpi: &Cpi,
) -> Result<(), ()> {
	let guard = account.try_borrow_mut()?;
	let wrapped = Some(guard);
	drop(wrapped);
	cpi.invoke()
}

fn option_guard_overwritten_with_none_drops_guard(
	account: &mut AccountView,
	cpi: &Cpi,
) -> Result<(), ()> {
	let mut wrapped = Some(account.try_borrow_mut()?);
	let _ = wrapped.is_some();
	wrapped = None;
	let res = cpi.invoke();
	let _ = wrapped;
	res
}

fn tuple_non_guard_move_keeps_guard_live(account: &mut AccountView, cpi: &Cpi) -> Result<(), ()> {
	let pair = (account.try_borrow_mut()?, String::new());
	let _moved_str = pair.1;
	cpi.invoke()
	//~^ ERROR: CPI invoked while a mutable account-data borrow is still alive
}

fn tuple_with_two_guards_dropping_one_keeps_other_live(
	first: &mut AccountView,
	second: &mut AccountView,
	cpi: &Cpi,
) -> Result<(), ()> {
	let pair = (first.try_borrow_mut()?, second.try_borrow_mut()?);
	drop(pair.0);
	cpi.invoke()
	//~^ ERROR: CPI invoked while a mutable account-data borrow is still alive
}

fn tuple_dropping_sole_guard_is_safe(account: &mut AccountView, cpi: &Cpi) -> Result<(), ()> {
	let pair = (account.try_borrow_mut()?, String::new());
	drop(pair.0);
	cpi.invoke()
}

fn failed_borrow_is_not_live(account: &mut AccountView, cpi: &Cpi) -> Result<(), ()> {
	if let Ok(guard) = account.try_borrow_mut() {
		drop(guard);
	}
	cpi.invoke()
}

fn take_closure<F: FnOnce()>(f: F) {
	let _ = f;
}

fn closure_passed_without_invoking_is_safe(account: &mut AccountView, cpi: &Cpi) -> Result<(), ()> {
	let _guard = account.try_borrow_mut()?;
	let inner = || {
		let _ = cpi.invoke();
	};
	let _cloned = inner.clone();
	let outer = || {
		take_closure(inner);
	};
	outer();
	Ok(())
}

fn recursive_non_leaking_helper(guard: solana_account_view::RefMut, depth: u8) {
	if depth > 0 {
		recursive_non_leaking_helper(guard, depth - 1);
	}
}

fn recursive_helper_drop_is_safe(account: &mut AccountView, cpi: &Cpi) -> Result<(), ()> {
	let guard = account.try_borrow_mut()?;
	recursive_non_leaking_helper(guard, 1);
	cpi.invoke()
}

fn cpi_path_variants_all_flagged(
	account: &mut AccountView,
	tx: &TransferInstruction,
	helper: &CpiHelper,
) -> Result<(), ()> {
	let _guard = account.try_borrow_mut()?;
	pinocchio::invoke()?;
	//~^ ERROR: CPI invoked while a mutable account-data borrow is still alive
	tx.invoke()?;
	//~^ ERROR: CPI invoked while a mutable account-data borrow is still alive
	helper.invoke()
	//~^ ERROR: CPI invoked while a mutable account-data borrow is still alive
}

fn main() {}

// compile-fail
