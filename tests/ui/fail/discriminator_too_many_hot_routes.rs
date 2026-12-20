use pina::*;

#[discriminator(entrypoint, dispatch = "table")]
pub enum TooManyHotRoutes {
	#[pina(hot)]
	One = 0,
	#[pina(hot)]
	Two = 1,
	#[pina(hot)]
	Three = 2,
	#[pina(hot)]
	Four = 3,
	#[pina(hot)]
	Five = 4,
}

fn main() {}
