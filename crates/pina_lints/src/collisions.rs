//! Collision detection for account discriminators.
//!
//! The lint pass in [`crate::lints::deny_colliding_account_discriminators`]
//! reads rustc data structures and can only run inside the bundled driver,
//! which the coverage job cannot instrument. The decision logic lives here
//! instead, so the host test suite exercises it directly.

/// One reported collision: the type that claims a value, the value and width
/// it claims, the other account types whose wire bytes collide with it, and
/// whether any colliding counterpart uses a different discriminator width.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Collision<'a> {
	pub(crate) type_name: &'a str,
	pub(crate) width: u64,
	pub(crate) value: u128,
	pub(crate) others: String,
	pub(crate) mixed_width: bool,
}

/// Return whether two little-endian discriminators share a byte prefix on the
/// wire (either identical bytes at the same width, or the narrower
/// discriminator matches the leading bytes of the wider discriminator).
fn prefixes_collide(width_a: u64, value_a: u128, width_b: u64, value_b: u128) -> bool {
	let min_width = usize::try_from(width_a.min(width_b)).unwrap_or(0);
	if min_width == 0 || min_width > 16 {
		return false;
	}
	value_a.to_le_bytes()[..min_width] == value_b.to_le_bytes()[..min_width]
}

/// Resolve which account types collide on wire discriminator bytes (including
/// mixed-width byte-prefix overlaps).
///
/// Pure so it can be tested on the host: the lint pass itself only runs
/// inside the bundled driver, which the coverage job cannot instrument.
/// Only types that implement pina's account traits are considered — events
/// share the `HasDiscriminator` shape but live in the log namespace, so a
/// value shared with an event is not a type-cosplay path.
pub(crate) fn resolve_collisions<'a>(
	discriminators: &'a [(&'a str, u64, u128)],
	account_types: &[&str],
) -> Vec<Collision<'a>> {
	let accounts: Vec<(&'a str, u64, u128)> = discriminators
		.iter()
		.copied()
		.filter(|(type_name, ..)| account_types.contains(type_name))
		.collect();

	let mut collisions = Vec::new();
	for (index, &(type_name, width, value)) in accounts.iter().enumerate() {
		let mut others = Vec::new();
		let mut mixed_width = false;
		for (other_index, &(other_name, other_width, other_value)) in accounts.iter().enumerate() {
			if index == other_index || other_name == type_name {
				continue;
			}
			if prefixes_collide(width, value, other_width, other_value)
				&& !others.contains(&other_name)
			{
				mixed_width |= other_width != width;
				others.push(other_name);
			}
		}
		if !others.is_empty() {
			collisions.push(Collision {
				type_name,
				width,
				value,
				others: others.join(", "),
				mixed_width,
			});
		}
	}
	collisions
}

/// Render the `(primary_message, note, help)` diagnostic tuple for a reported
/// account discriminator collision, distinguishing mixed-width wire-prefix
/// overlaps from exact same-width collisions.
pub(crate) fn format_collision_diagnostic(
	collision: &Collision<'_>,
) -> (String, &'static str, &'static str) {
	let plural = if collision.width == 1 { "" } else { "s" };
	if collision.mixed_width {
		(
			format!(
				"account discriminator value {value} ({width} byte{plural}) overlaps on the wire \
				 with {others}",
				value = collision.value,
				width = collision.width,
				others = collision.others,
			),
			"account discriminators of different widths whose leading little-endian bytes match \
			 can pass the narrower type's discriminator check on accounts created for the wider \
			 type: a type-cosplay path",
			"give every account type non-overlapping discriminator byte prefixes or use one \
			 shared discriminator width across the program",
		)
	} else {
		(
			format!(
				"account discriminator value {value} ({width} byte{plural}) is also claimed by \
				 {others}",
				value = collision.value,
				width = collision.width,
				others = collision.others,
			),
			"two account types that share a discriminator value and a serialized width pass every \
			 typed loader check (owner, discriminator, exact size), so either account \
			 deserializes as the other: the type-cosplay class",
			"give every account type across every discriminator enum a unique value; one enum for \
			 all accounts of a program makes this impossible by construction",
		)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn colliding_values_report_each_type_with_its_counterpart() {
		let discriminators = [("VaultLedger", 1, 31), ("AdminRegistry", 1, 31)];

		let collisions = resolve_collisions(&discriminators, &["VaultLedger", "AdminRegistry"]);

		assert_eq!(
			collisions,
			vec![
				Collision {
					type_name: "VaultLedger",
					width: 1,
					value: 31,
					others: "AdminRegistry".to_owned(),
					mixed_width: false,
				},
				Collision {
					type_name: "AdminRegistry",
					width: 1,
					value: 31,
					others: "VaultLedger".to_owned(),
					mixed_width: false,
				},
			]
		);
	}

	#[test]
	fn distinct_values_do_not_collide() {
		let discriminators = [("VaultLedger", 1, 31), ("AdminRegistry", 1, 32)];

		let collisions = resolve_collisions(&discriminators, &["VaultLedger", "AdminRegistry"]);

		assert!(collisions.is_empty());
	}

	#[test]
	fn differing_widths_collide_when_wire_bytes_share_a_prefix() {
		// u8(31) = [0x1f] matches the leading byte of u16(31) = [0x1f, 0x00].
		let colliding = [("VaultLedger", 1, 31), ("AdminRegistry", 2, 31)];
		let collisions = resolve_collisions(&colliding, &["VaultLedger", "AdminRegistry"]);
		assert_eq!(
			collisions,
			vec![
				Collision {
					type_name: "VaultLedger",
					width: 1,
					value: 31,
					others: "AdminRegistry".to_owned(),
					mixed_width: true,
				},
				Collision {
					type_name: "AdminRegistry",
					width: 2,
					value: 31,
					others: "VaultLedger".to_owned(),
					mixed_width: true,
				},
			]
		);

		// u8(31) = [0x1f] does NOT match the leading byte of u16(32) = [0x20, 0x00].
		let disjoint = [("VaultLedger", 1, 31), ("AdminRegistry", 2, 32)];
		assert!(resolve_collisions(&disjoint, &["VaultLedger", "AdminRegistry"]).is_empty());

		// Width 16 is valid; zero or oversized widths never report spurious matches.
		assert!(prefixes_collide(16, 1, 16, 1));
		assert!(!prefixes_collide(0, 1, 1, 1));
		assert!(!prefixes_collide(17, 1, 17, 1));

		// Duplicate claims for the same type name do not self-collide or duplicate `others`.
		let duplicated = [
			("VaultLedger", 1, 31),
			("VaultLedger", 1, 31),
			("AdminRegistry", 2, 31),
			("AdminRegistry", 2, 31),
		];
		let deduped = resolve_collisions(&duplicated, &["VaultLedger", "AdminRegistry"]);
		assert_eq!(deduped.len(), 4);
		assert!(deduped[0].others == "AdminRegistry");
		assert!(deduped[0].mixed_width);
		assert!(deduped[2].others == "VaultLedger");
		assert!(deduped[2].mixed_width);
	}

	#[test]
	fn values_shared_with_non_account_types_do_not_collide() {
		// Events carry `HasDiscriminator` too, but they are logged rather than
		// deserialized, so a shared value is not a cosplay path.
		let discriminators = [("ProgramConfig", 1, 1), ("ProposalStatusEvent", 1, 1)];

		let collisions = resolve_collisions(&discriminators, &["ProgramConfig"]);

		assert!(collisions.is_empty());
	}

	#[test]
	fn three_way_collisions_name_every_other_type() {
		let discriminators = [("A", 1, 7), ("B", 1, 7), ("C", 1, 7)];

		let collisions = resolve_collisions(&discriminators, &["A", "B", "C"]);

		assert_eq!(collisions.len(), 3);
		assert_eq!(collisions[0].others, "B, C");
		assert_eq!(collisions[1].others, "A, C");
		assert_eq!(collisions[2].others, "A, B");
		assert!(!collisions[0].mixed_width);

		let (same_msg, same_note, same_help) = format_collision_diagnostic(&collisions[0]);
		assert!(same_msg.contains("is also claimed by B, C"));
		assert!(same_msg.contains("1 byte)"));
		assert!(same_note.contains("type-cosplay"));
		assert!(same_help.contains("unique value"));

		let mixed = Collision {
			type_name: "AdminRegistry",
			width: 2,
			value: 31,
			others: "VaultLedger".to_owned(),
			mixed_width: true,
		};
		let (mixed_msg, mixed_note, mixed_help) = format_collision_diagnostic(&mixed);
		assert!(mixed_msg.contains("2 bytes) overlaps on the wire with VaultLedger"));
		assert!(mixed_note.contains("leading little-endian bytes"));
		assert!(mixed_help.contains("shared discriminator width"));
	}
}
