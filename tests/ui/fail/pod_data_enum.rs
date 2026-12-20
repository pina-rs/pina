use pina::*;

#[pod]
pub enum State {
	Pending = 0,
	Active(u64) = 1,
}

fn main() {}
