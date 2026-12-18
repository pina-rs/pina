use pina::*;

#[discriminator]
pub enum PqAccountKind {
	WinternitzKey = 1,
}

#[account(discriminator = PqAccountKind::WinternitzKey, non_closable)]
pub struct WinternitzKey {
	pub next_leaf: PodU64,
}

fn close_pq_key(
	account: &mut WritableAccount<'_>,
	recipient: &mut WritableAccount<'_>,
	program_id: &Address,
) -> ProgramResult {
	account.close_account_typed::<WinternitzKey>(program_id, recipient)
}

fn main() {}
