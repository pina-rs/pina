use pina::*;

fn escalate_readonly(mut ro: ReadonlyAccount<'_>, recipient: &mut WritableAccount<'_>) {
	let _copy: ReadonlyAccount<'_> = ro;
	let _again = ro;
	let _ = ro.try_borrow_mut();
	ro.set_lamports(0);
	let _ = ro.resize(0);
	let _ = ro.close_with_recipient(&system::ID, recipient);
}

fn main() {}
