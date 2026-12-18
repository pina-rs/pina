// Manual adjacent ABI migration.
// Source version: 1 (4 bytes)
// Destination version: 2 (variable bytes)
// Converts the fixed `amount: u16` into a compact decimal `code: String<5>`.
pub(crate) fn target_size(from: &From) -> Option<usize> {
	let amount = from.amount.get();
	let mut digits = 1;
	let mut remaining = amount / 10;
	while remaining > 0 {
		digits += 1;
		remaining /= 10;
	}
	To::projected_bytes(digits).ok()
}

pub(crate) fn migrate(from: &From, to: &mut Writer<'_>) {
	let amount = from.amount.get();
	let mut digits = [0_u8; 5];
	let mut count = 0;
	let mut remaining = amount;
	loop {
		digits[count] = b'0' + u8::try_from(remaining % 10).unwrap_or(0);
		count += 1;
		remaining /= 10;
		if remaining == 0 || count == digits.len() {
			break;
		}
	}
	if remaining > 0 {
		digits = *b"99999";
		count = digits.len();
	}
	digits[..count].reverse();
	let code = core::str::from_utf8(&digits[..count]).unwrap_or("");
	let _ = to.write(ToPatch::new().code(code));
}
