use pina::*;

#[discriminator]
pub enum AccountKind {
	Vault = 1,
	PqKey = 2,
}

#[account(discriminator = AccountKind::Vault)]
pub struct Vault {
	pub balance: PodU64,
}

#[account(discriminator = AccountKind::PqKey, non_closable)]
pub struct PqKey {
	pub leaf_index: PodU64,
}

#[derive(Accounts)]
pub struct SecureAccounts<'a> {
	pub payer: WritableSignerAccount<'a>,
	pub authority: SignerAccount<'a>,
	pub vault: WritableAccount<'a>,
	pub config: ReadonlyAccount<'a>,
	pub optional_target: Option<WritableAccount<'a>>,
	#[pina(remaining)]
	pub extra: ReadonlyAccounts<'a>,
}

fn close_vault(
	vault: &mut WritableAccount<'_>,
	recipient: &mut WritableAccount<'_>,
	program_id: &Address,
) -> ProgramResult {
	vault.close_account_typed::<Vault>(program_id, recipient)
}

fn main() {
	let _ = close_vault;
}
