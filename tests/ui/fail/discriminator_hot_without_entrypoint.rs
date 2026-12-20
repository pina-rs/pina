use pina::*;

#[discriminator]
pub enum HotWithoutEntrypoint {
	#[pina(hot)]
	Run = 0,
}

fn main() {}
