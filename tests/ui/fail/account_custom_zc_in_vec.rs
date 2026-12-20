use pina::*;

mod custom {
	use pina::ZcField;

	#[derive(Clone, Copy)]
	pub struct Custom;

	unsafe impl ZcField for Custom {
		type Pod = u8;
	}
}

#[discriminator]
pub enum Kind {
	CustomVecState = 0,
}

#[account(discriminator = Kind)]
pub struct CustomVecState {
	pub items: Vec<custom::Custom, 4>,
}

fn main() {}
