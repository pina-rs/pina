use pina::*;

fn read_mint_without_policy(
	mint: &AccountView,
	token_program: &Address,
) -> Result<u8, ProgramError> {
	let unchecked = mint.as_token_mint_for_program(token_program)?;
	Ok(unchecked.decimals())
}

fn main() {}
