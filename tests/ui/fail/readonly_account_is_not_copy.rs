use pina::*;

fn copy_readonly(ro: ReadonlyAccount<'_>) -> (ReadonlyAccount<'_>, ReadonlyAccount<'_>) {
	let first = ro;
	let second = ro;
	(first, second)
}

fn main() {
	let _ = copy_readonly;
}
