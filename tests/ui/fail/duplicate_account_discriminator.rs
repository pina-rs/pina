use pina::*;

#[discriminator]
pub enum SharedKind {
	Slot = 1,
}

#[account(discriminator = SharedKind::Slot)]
pub struct FirstAccount {
	pub value: PodU64,
}

#[account(discriminator = SharedKind::Slot)]
pub struct CollidingAccount {
	pub other: PodU64,
}

fn main() {}
