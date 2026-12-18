use pina::*;

#[derive(Accounts)]
pub struct UndocumentedDuplicates<'a> {
	/// Too short.
	#[pina(remaining, distinct = false)]
	pub targets: WritableAccounts<'a>,
}

fn main() {}
