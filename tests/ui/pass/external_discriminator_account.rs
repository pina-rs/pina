use pina::*;
use pina_root::pina_macros::account::AccountDisc;

#[account(discriminator = AccountDisc::ConfigState)]
pub struct ExternalConfig {
	pub value: PodU64,
}

#[account(discriminator = pina_root::pina_macros::account::AccountDisc::GameState)]
pub struct ExternalGame {
	pub score: PodU64,
}

pina::assert_unique_account_discriminators!(ExternalConfig, ExternalGame);

fn main() {
	let _ = ExternalConfig::SIZE;
	let _ = ExternalGame::SIZE;
}
