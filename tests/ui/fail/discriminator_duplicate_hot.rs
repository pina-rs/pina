use pina::*;

#[discriminator(entrypoint, dispatch = "table")]
pub enum DuplicateHot {
	#[pina(hot)]
	#[pina(hot)]
	Run = 0,
}

fn main() {}
