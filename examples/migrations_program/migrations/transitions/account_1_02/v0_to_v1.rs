// Manual adjacent ABI migration.
// Source version: 0 (3 bytes)
// Destination version: 1 (4 bytes)
// The planner validates the exact three-byte source before this total conversion runs.
pub(crate) fn migrate(from: &From, to: &mut To) {
	to.amount.set(u16::from(from.amount));
}
