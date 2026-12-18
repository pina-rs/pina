use pina::*;

#[derive(Accounts)]
pub struct RedundantHandleValidation<'a> {
	#[pina(validate(writable))]
	pub state: WritableAccount<'a>,
	#[pina(validate(signer))]
	pub authority: SignerAccount<'a>,
}

fn main() {}
