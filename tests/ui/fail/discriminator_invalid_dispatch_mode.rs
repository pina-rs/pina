use pina::*;

#[discriminator(entrypoint, dispatch = "bogus")]
pub enum InvalidDispatchMode {
	Run = 0,
}

fn main() {}
