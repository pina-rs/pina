use pina::*;

#[discriminator(dispatch = "table")]
pub enum MissingEntrypoint {
	Run = 0,
}

fn main() {}
