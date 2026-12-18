use pina::token::TokenAccountRef;
use pina::token::TokenMintRef;
use pina::token::TokenProgramHandle;

fn forge_handles(account: &pina::AccountView) {
	let _ = TokenProgramHandle::Legacy(account);
	let _ = TokenMintRef::Token2022;
	let _ = TokenAccountRef::Token2022;
}

fn main() {}
