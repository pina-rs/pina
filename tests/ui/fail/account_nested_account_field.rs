use pina::*;

#[discriminator]
pub enum Kind {
	Inner = 0,
	Outer = 1,
}

#[account(discriminator = Kind)]
pub struct Inner {
	pub value: u64,
}

#[account(discriminator = Kind)]
pub struct Outer {
	pub inner: Inner,
}

fn main() {}
