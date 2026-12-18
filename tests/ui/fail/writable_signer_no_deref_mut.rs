use pina::*;

fn swap_out_signer<'a>(signer: &mut WritableSignerAccount<'a>, non_signer: WritableAccount<'a>) {
	*signer = non_signer;
}

fn main() {}
