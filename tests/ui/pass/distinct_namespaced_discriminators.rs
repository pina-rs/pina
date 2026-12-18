use pina::*;

mod left {
	use pina::*;

	#[discriminator]
	pub enum Kind {
		Slot = 1,
	}
}

mod right {
	use pina::*;

	#[discriminator]
	pub enum Kind {
		Slot = 2,
	}
}

#[account(discriminator = left::Kind::Slot)]
pub struct LeftState {
	pub value: PodU64,
}

#[account(discriminator = right::Kind::Slot)]
pub struct RightState {
	pub value: PodU64,
}

pina::assert_unique_account_discriminators!(LeftState, RightState);

fn main() {}
