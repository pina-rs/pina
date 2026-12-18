use pina::*;

#[discriminator(primitive = u8)]
pub enum NarrowDisc {
	Vault = 7,
}

#[discriminator(primitive = u16)]
pub enum WideDisc {
	PqKey = 0x0107,
}

#[account(discriminator = NarrowDisc::Vault)]
pub struct Vault {
	pub amount: PodU64,
}

#[account(discriminator = WideDisc::PqKey, non_closable)]
pub struct PqKey {
	pub leaf: PodU64,
}

pina::assert_unique_account_discriminators!(Vault, PqKey);

fn main() {}
