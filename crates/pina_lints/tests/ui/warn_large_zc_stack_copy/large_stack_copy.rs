// normalize-stderr-test: "\n$" -> ""

#![allow(dead_code)]

struct BigPreparedKeyZc {
	bytes: [u8; 1024],
}

fn process_large_stack_copies(borrowed: &BigPreparedKeyZc) -> Result<(), ()> {
	let big_buf = [0u8; 897];
	let big_zc = BigPreparedKeyZc { bytes: [0u8; 1024] };
	let small_buf = [0u8; 64];
	let _ = (big_buf, big_zc, small_buf, borrowed);
	Ok(())
}

#[allow(warn_large_zc_stack_copy)]
fn process_allowlisted_stack_copy() -> Result<(), ()> {
	let big_buf = [0u8; 1024];
	let _ = big_buf;
	Ok(())
}

fn helper_offchain() {
	let _big = [0u8; 2048];
}

fn main() {}

// check-warn
