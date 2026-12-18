use pina::*;

fn swap_out_signer<'a>(signer: &mut WritableSignerAccount<'a>, non_signer: WritableAccount<'a>) {
	*signer = non_signer;
}

fn replace_via_writable_target<R: WritableTarget>(handle: &mut R, replacement: AccountView) {
	*handle.writable_view_mut() = replacement;
}

fn main() {}
