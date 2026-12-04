// normalize-stderr-test: "\n$" -> ""

#![allow(dead_code)]

struct Address([u8; 32]);

impl Address {
	fn is_on_curve(&self) -> bool {
		true
	}
}

fn bytes_are_curve_point(_bytes: &[u8; 32]) -> bool {
	true
}

fn process_curve_check(authority: &Address) -> Result<(), ()> {
	if !authority.is_on_curve() {
		return Err(());
	}
	if !bytes_are_curve_point(&authority.0) {
		return Err(());
	}
	Ok(())
}

#[allow(warn_on_curve_signer_assumption)]
fn process_allowlisted_curve_check(authority: &Address) -> Result<(), ()> {
	let _ = authority.is_on_curve();
	Ok(())
}

fn offchain_helper(authority: &Address) -> bool {
	authority.is_on_curve()
}

fn main() {}

// check-warn
