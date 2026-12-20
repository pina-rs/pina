#![forbid(unsafe_code)]

use pina::*;

#[pod]
pub enum OrderSide {
	Bid = 0,
	Ask = 1,
}

#[pod]
pub struct FeeConfig {
	pub maker_bps: u16,
	pub taker_bps: u16,
	pub side: OrderSide,
}

#[discriminator]
pub enum Kind {
	Market = 0,
	SetFees = 1,
	FeesSet = 2,
}

#[account(discriminator = Kind)]
pub struct Market {
	pub authority: Address,
	pub fees: FeeConfig,
	pub fallback: Option<FeeConfig>,
	pub tiers: [FeeConfig; 2],
	pub extra: Vec<FeeConfig, 4>,
}

#[instruction(discriminator = Kind)]
pub struct SetFees {
	pub fees: FeeConfig,
}

#[event(discriminator = Kind)]
pub struct FeesSet {
	pub fees: FeeConfig,
}

fn main() {}
