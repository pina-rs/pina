// Manual adjacent ABI migration.
// Source version: 0 (variable bytes)
// Destination version: 1 (variable bytes)
pub(crate) fn target_size(from: &From<'_>) -> Option<usize> {
	To::projected_bytes(from.name().len(), 0).ok()
}

pub(crate) fn migrate(from: &From<'_>, to: &mut Writer<'_>) {
	let _ = to.write(ToPatch::new().name(from.name()).replace_tags(&[]));
}
