//! Deterministic automatic fixed-layout transition planner.
//!
//! Shared by `pina_cli` (diff classification, cost preview) and `pina_macros`
//! (compile-time codegen) so automatic transitions never need checked-in Rust
//! files and both sides prove the exact same byte movement.
//!
//! Optimizations built into every plan:
//! - **Self-copy elimination:** stationary fields (`src == dst`) emit zero ops.
//! - **Cycle-decomposed swaps:** arbitrary field reorderings (including
//!   unequal-width swaps and multi-cycles) decompose into in-place
//!   `copy_within` moves plus a minimal stack scratch buffer bounded by
//!   [`crate::MAX_MIGRATION_WORKSPACE`].
//! - **Adjacent zero-fill coalescing:** contiguous zero-initialized destination
//!   ranges merge into a single `fill(0)`.
//! - **Consecutive automatic hop collapsing:** chains `v_k -> v_{k+1} -> ... -> v_m`
//!   of automatic fixed transitions collapse into one direct move plan.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use crate::DataSchema;
use crate::DefinedTypeSchema;
use crate::LayoutKind;
use crate::MAX_MIGRATION_WORKSPACE;
use crate::RenameMapping;
use crate::SchemaVersion;
use crate::TransitionMode;
use crate::WireType;
use crate::wire_type;

/// One atomic payload-relative byte operation emitted for an automatic
/// fixed-layout transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveOp {
	/// Copy `len` bytes from payload offset `src` to payload offset `dst`.
	Copy { src: usize, dst: usize, len: usize },
	/// Save `len` bytes from payload offset `src` into stack scratch buffer at
	/// `temp_offset`.
	SaveToTemp {
		src: usize,
		temp_offset: usize,
		len: usize,
	},
	/// Restore `len` bytes from stack scratch buffer at `temp_offset` into
	/// payload offset `dst`.
	RestoreFromTemp {
		temp_offset: usize,
		dst: usize,
		len: usize,
	},
	/// Zero-fill `len` bytes starting at payload offset `dst`.
	Zero { dst: usize, len: usize },
}

/// Complete, proven payload-relative execution plan for an automatic fixed
/// transition (either single-hop or collapsed across consecutive automatic hops).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutomaticMovePlan {
	/// Stored payload size read from (excluding discriminator and version).
	pub source_size: usize,
	/// Destination payload size written to (excluding discriminator and version).
	pub destination_size: usize,
	/// Stack scratch buffer size required to break overlap cycles (`0` when no
	/// cycle exists). Guaranteed `<= MAX_MIGRATION_WORKSPACE`.
	pub temp_bytes: usize,
	/// Exact ordered sequence of payload-relative byte operations.
	pub ops: Vec<MoveOp>,
}

impl AutomaticMovePlan {
	/// Minimum payload working buffer size required during the rewrite.
	#[must_use]
	pub fn working_size(&self) -> usize {
		self.source_size.max(self.destination_size)
	}

	/// Execute this plan in-place on a payload buffer of at least
	/// [`Self::working_size`] bytes (used for verification and tests).
	pub fn execute_on_payload(&self, payload: &mut [u8]) {
		let mut temp = vec![0_u8; self.temp_bytes];
		for op in &self.ops {
			match *op {
				MoveOp::Copy { src, dst, len } => {
					payload.copy_within(src..src + len, dst);
				}
				MoveOp::SaveToTemp {
					src,
					temp_offset,
					len,
				} => {
					temp[temp_offset..temp_offset + len].copy_from_slice(&payload[src..src + len]);
				}
				MoveOp::RestoreFromTemp {
					temp_offset,
					dst,
					len,
				} => {
					payload[dst..dst + len].copy_from_slice(&temp[temp_offset..temp_offset + len]);
				}
				MoveOp::Zero { dst, len } => {
					payload[dst..dst + len].fill(0);
				}
			}
		}
	}
}

/// A collapsed automatic transition spanning `from_version -> to_version`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollapsedAutomaticPlan {
	/// Starting version number.
	pub from_version: u32,
	/// Target version number (`> from_version`).
	pub to_version: u32,
	/// Proven payload-relative move plan.
	pub plan: AutomaticMovePlan,
}

/// Plan one adjacent automatic fixed-layout transition given explicit renames
/// and acknowledged drops.
///
/// Returns `None` when the transition cannot be expressed automatically (e.g.
/// compact layout, type change, unaccounted dropped field, or overlap cycle
/// requiring more than [`MAX_MIGRATION_WORKSPACE`] scratch bytes).
#[must_use]
pub fn plan_automatic_transition(
	stored: &DataSchema,
	destination: &DataSchema,
	renames: &[RenameMapping],
	dropped: &BTreeSet<String>,
	defined_types: &BTreeMap<String, DefinedTypeSchema>,
) -> Option<AutomaticMovePlan> {
	let source_offsets = stored.fixed_field_offsets_with_defined(defined_types)?;
	let destination_offsets = destination.fixed_field_offsets_with_defined(defined_types)?;
	let source_size = stored.fixed_payload_size_with_defined(defined_types)?;
	let destination_size = destination.fixed_payload_size_with_defined(defined_types)?;

	let mut raw_moves = Vec::with_capacity(destination.fields.len());
	let mut zero_fills = Vec::new();
	let mut matched = BTreeSet::new();

	for field in &destination.fields {
		let &(dst_offset, dst_size) = destination_offsets.get(&field.name)?;
		let stored_name = renames
			.iter()
			.find(|mapping| mapping.to == field.name)
			.map_or(field.name.as_str(), |mapping| mapping.from.as_str());
		let Some(&(src_offset, src_size)) = source_offsets.get(stored_name) else {
			if !WireType::parse(&field.rust_type)
				.ok()?
				.allows_zero_bytes(defined_types)
			{
				return None;
			}
			zero_fills.push((dst_offset, dst_size));
			continue;
		};
		let stored_type = stored
			.fields
			.iter()
			.find(|candidate| candidate.name == stored_name)
			.map(|candidate| wire_type(&candidate.rust_type));
		if stored_type != Some(wire_type(&field.rust_type)) {
			return None;
		}
		if !matched.insert(stored_name) {
			return None;
		}
		raw_moves.push(FieldMove {
			src: src_offset,
			dst: dst_offset,
			len: src_size,
		});
	}

	let accounted = stored
		.fields
		.iter()
		.all(|field| matched.contains(field.name.as_str()) || dropped.contains(&field.name));
	if !accounted {
		return None;
	}

	compile_move_plan(source_size, destination_size, raw_moves, zero_fills)
}

/// Collapse the longest consecutive automatic fixed-layout chain starting at
/// `start_version` up to at most `max_end_version`.
///
/// Every hop `(v -> v + 1)` in `start_version..end` must have
/// `TransitionMode::Automatic` and fixed source/destination schemas. Returns
/// `None` if the first hop is not automatic or the composed move plan exceeds
/// [`MAX_MIGRATION_WORKSPACE`].
#[must_use]
pub fn collapse_automatic_chain(
	versions: &[SchemaVersion],
	start_version: u32,
	max_end_version: u32,
	defined_types: &BTreeMap<String, DefinedTypeSchema>,
) -> Option<CollapsedAutomaticPlan> {
	let start_idx = start_version as usize;
	let max_end_idx = (max_end_version as usize).min(versions.len().checked_sub(1)?);
	if start_idx >= max_end_idx {
		return None;
	}
	let start_schema = &versions[start_idx].schema;
	if start_schema.layout != LayoutKind::Fixed {
		return None;
	}

	// Track each field's provenance back to `start_schema`.
	// `Some(original_name)` means the field still carries bytes from
	// `start_schema`; `None` means it was newly introduced (zero-initialized)
	// in an intermediate hop.
	let mut provenance: BTreeMap<String, Option<String>> = start_schema
		.fields
		.iter()
		.map(|field| (field.name.clone(), Some(field.name.clone())))
		.collect();

	let mut end_idx = start_idx;
	for next_idx in (start_idx + 1)..=max_end_idx {
		let next_version = &versions[next_idx];
		let Some(transition) = next_version.transition.as_ref() else {
			break;
		};
		if transition.mode != TransitionMode::Automatic
			|| next_version.schema.layout != LayoutKind::Fixed
		{
			break;
		}
		let prev_schema = &versions[next_idx - 1].schema;
		let mut next_provenance = BTreeMap::new();
		let mut hop_claimed = BTreeSet::new();
		let mut valid_hop = true;
		for field in &next_version.schema.fields {
			let prev_name = transition
				.renames
				.iter()
				.find(|mapping| mapping.to == field.name)
				.map_or(field.name.as_str(), |mapping| mapping.from.as_str());
			if let Some(prev_field) = prev_schema.fields.iter().find(|f| f.name == prev_name) {
				if wire_type(&prev_field.rust_type) != wire_type(&field.rust_type)
					|| !hop_claimed.insert(prev_name)
				{
					valid_hop = false;
					break;
				}
				let origin = provenance.get(prev_name).cloned().flatten();
				next_provenance.insert(field.name.clone(), origin);
			} else {
				if !WireType::parse(&field.rust_type)
					.is_ok_and(|wire| wire.allows_zero_bytes(defined_types))
				{
					valid_hop = false;
					break;
				}
				next_provenance.insert(field.name.clone(), None);
			}
		}
		if !valid_hop {
			break;
		}
		provenance = next_provenance;
		end_idx = next_idx;
	}

	if end_idx == start_idx {
		return None;
	}

	let end_schema = &versions[end_idx].schema;
	let source_offsets = start_schema.fixed_field_offsets_with_defined(defined_types)?;
	let destination_offsets = end_schema.fixed_field_offsets_with_defined(defined_types)?;
	let source_size = start_schema.fixed_payload_size_with_defined(defined_types)?;
	let destination_size = end_schema.fixed_payload_size_with_defined(defined_types)?;

	let mut raw_moves = Vec::with_capacity(end_schema.fields.len());
	let mut zero_fills = Vec::new();

	for field in &end_schema.fields {
		let &(dst_offset, dst_size) = destination_offsets.get(&field.name)?;
		match provenance.get(&field.name).and_then(Option::as_deref) {
			Some(origin_name) => {
				let &(src_offset, src_size) = source_offsets.get(origin_name)?;
				raw_moves.push(FieldMove {
					src: src_offset,
					dst: dst_offset,
					len: src_size,
				});
			}
			None => {
				zero_fills.push((dst_offset, dst_size));
			}
		}
	}

	let Some(plan) = compile_move_plan(source_size, destination_size, raw_moves, zero_fills) else {
		return collapse_automatic_chain(
			versions,
			start_version,
			(end_idx - 1) as u32,
			defined_types,
		);
	};
	Some(CollapsedAutomaticPlan {
		from_version: start_version,
		to_version: end_idx as u32,
		plan,
	})
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FieldMove {
	src: usize,
	dst: usize,
	len: usize,
}

fn ranges_overlap(a_start: usize, a_len: usize, b_start: usize, b_len: usize) -> bool {
	a_start < b_start.saturating_add(b_len) && b_start < a_start.saturating_add(a_len)
}

fn compile_move_plan(
	source_size: usize,
	destination_size: usize,
	raw_moves: Vec<FieldMove>,
	mut zero_fills: Vec<(usize, usize)>,
) -> Option<AutomaticMovePlan> {
	// Eliminate zero-length and stationary (`src == dst`) self-copies.
	let mut pending: Vec<FieldMove> = raw_moves
		.into_iter()
		.filter(|m| m.len > 0 && m.src != m.dst)
		.collect();

	let mut ops = Vec::new();
	let mut deferred_restores = Vec::new();
	let mut temp_bytes = 0_usize;

	while !pending.is_empty() {
		// Find a move whose destination does not clobber any other pending move's source.
		let safe_index = pending.iter().enumerate().position(|(idx, candidate)| {
			pending.iter().enumerate().all(|(other_idx, other)| {
				idx == other_idx
					|| !ranges_overlap(candidate.dst, candidate.len, other.src, other.len)
			})
		});

		if let Some(index) = safe_index {
			let mv = pending.remove(index);
			ops.push(MoveOp::Copy {
				src: mv.src,
				dst: mv.dst,
				len: mv.len,
			});
			continue;
		}

		// Every remaining move belongs to a cycle: break the cycle by saving the
		// smallest pending field to the stack scratch buffer.
		let (min_index, _) = pending
			.iter()
			.enumerate()
			.min_by_key(|(_, mv)| (mv.len, mv.src))?;
		let mv = pending.remove(min_index);
		let next_temp = temp_bytes.checked_add(mv.len)?;
		if next_temp > MAX_MIGRATION_WORKSPACE {
			return None;
		}
		ops.push(MoveOp::SaveToTemp {
			src: mv.src,
			temp_offset: temp_bytes,
			len: mv.len,
		});
		deferred_restores.push(MoveOp::RestoreFromTemp {
			temp_offset: temp_bytes,
			dst: mv.dst,
			len: mv.len,
		});
		temp_bytes = next_temp;
	}

	ops.extend(deferred_restores);

	// Sort and coalesce contiguous zero-fills into minimal `fill(0)` ops.
	zero_fills.retain(|(_, len)| *len > 0);
	zero_fills.sort_by_key(|(dst, _)| *dst);
	let mut coalesced: Vec<(usize, usize)> = Vec::new();
	for (dst, len) in zero_fills {
		if let Some((last_dst, last_len)) = coalesced.last_mut()
			&& *last_dst + *last_len == dst
		{
			*last_len += len;
			continue;
		}
		coalesced.push((dst, len));
	}
	for (dst, len) in coalesced {
		ops.push(MoveOp::Zero { dst, len });
	}

	Some(AutomaticMovePlan {
		source_size,
		destination_size,
		temp_bytes,
		ops,
	})
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::FieldSchema;
	use crate::Transition;

	fn fixed(fields: &[(&str, &str)]) -> DataSchema {
		DataSchema {
			layout: LayoutKind::Fixed,
			fields: fields
				.iter()
				.map(|(name, ty)| {
					FieldSchema {
						name: (*name).to_owned(),
						rust_type: (*ty).to_owned(),
					}
				})
				.collect(),
		}
	}

	#[test]
	fn append_eliminates_self_copies_and_coalesces_adjacent_zeros() {
		let stored = fixed(&[("a", "u64"), ("b", "u32")]);
		let dest = fixed(&[("a", "u64"), ("b", "u32"), ("c", "u16"), ("d", "u32")]);
		let plan =
			plan_automatic_transition(&stored, &dest, &[], &BTreeSet::new(), &BTreeMap::new())
				.expect("append plan");

		assert_eq!(plan.source_size, 12);
		assert_eq!(plan.destination_size, 18);
		assert_eq!(plan.working_size(), 18);
		assert_eq!(plan.temp_bytes, 0);
		// Stationary fields `a` and `b` emit zero copies; `c` (2 B) and `d` (4 B) coalesce into one 6 B Zero.
		assert_eq!(plan.ops, vec![MoveOp::Zero { dst: 12, len: 6 }]);

		let mut buf = vec![0xAA; 18];
		buf[0..12].copy_from_slice(&(1u8..=12).collect::<Vec<_>>());
		plan.execute_on_payload(&mut buf);
		assert_eq!(&buf[0..12], &(1u8..=12).collect::<Vec<_>>()[..]);
		assert_eq!(&buf[12..18], &[0; 6]);
	}

	#[test]
	fn prepend_shifts_in_place_without_temp_and_zeros_prefix() {
		let stored = fixed(&[("a", "u32"), ("b", "u64")]);
		let dest = fixed(&[("prefix", "u16"), ("a", "u32"), ("b", "u64")]);
		let plan =
			plan_automatic_transition(&stored, &dest, &[], &BTreeSet::new(), &BTreeMap::new())
				.expect("prepend plan");

		assert_eq!(plan.temp_bytes, 0);
		let mut buf = vec![0u8; plan.working_size()];
		buf[0..4].copy_from_slice(&[1, 2, 3, 4]);
		buf[4..12].copy_from_slice(&[5, 6, 7, 8, 9, 10, 11, 12]);
		plan.execute_on_payload(&mut buf);
		assert_eq!(&buf[0..2], &[0, 0]);
		assert_eq!(&buf[2..6], &[1, 2, 3, 4]);
		assert_eq!(&buf[6..14], &[5, 6, 7, 8, 9, 10, 11, 12]);
	}

	#[test]
	fn equal_and_unequal_swaps_and_three_cycles_use_minimal_scratch() {
		// Unequal-width swap: (u8, u64) -> (u64, u8) needs only 1 byte of stack scratch!
		let stored = fixed(&[("small", "u8"), ("big", "u64")]);
		let dest = fixed(&[("big", "u64"), ("small", "u8")]);
		let swap =
			plan_automatic_transition(&stored, &dest, &[], &BTreeSet::new(), &BTreeMap::new())
				.expect("swap plan");
		assert_eq!(swap.temp_bytes, 1);

		let mut buf = vec![0x99, 1, 2, 3, 4, 5, 6, 7, 8];
		swap.execute_on_payload(&mut buf);
		assert_eq!(buf, vec![1, 2, 3, 4, 5, 6, 7, 8, 0x99]);

		// Unequal 3-cycle: (a: u16, b: u32, c: u8) -> (b, c, a) needs 1 + 2 = 3 B
		// (saving c then a rather than 4 B for b).
		let s3 = fixed(&[("a", "u16"), ("b", "u32"), ("c", "u8")]);
		let d3 = fixed(&[("b", "u32"), ("c", "u8"), ("a", "u16")]);
		let cycle = plan_automatic_transition(&s3, &d3, &[], &BTreeSet::new(), &BTreeMap::new())
			.expect("3-cycle plan");
		assert_eq!(cycle.temp_bytes, 3);
		let mut buf3 = vec![10, 11, 20, 21, 22, 23, 30];
		cycle.execute_on_payload(&mut buf3);
		assert_eq!(buf3, vec![20, 21, 22, 23, 30, 10, 11]);

		// Equal-width 3-cycle: (u16, u16, u16) -> (b, c, a) breaks cleanly with 2 B scratch.
		let eq_s = fixed(&[("a", "u16"), ("b", "u16"), ("c", "u16")]);
		let eq_d = fixed(&[("b", "u16"), ("c", "u16"), ("a", "u16")]);
		let eq_cycle =
			plan_automatic_transition(&eq_s, &eq_d, &[], &BTreeSet::new(), &BTreeMap::new())
				.expect("equal 3-cycle plan");
		assert_eq!(eq_cycle.temp_bytes, 2);
		let mut eq_buf = vec![1, 2, 3, 4, 5, 6];
		eq_cycle.execute_on_payload(&mut eq_buf);
		assert_eq!(eq_buf, vec![3, 4, 5, 6, 1, 2]);
	}

	#[test]
	fn oversized_swap_cycle_returns_none_and_rejects_unaccounted_drops_or_compact() {
		// Swapping two 1025-byte fields requires > MAX_MIGRATION_WORKSPACE (1024 B) scratch.
		let stored = fixed(&[("a", "[u8; 1025]"), ("b", "[u8; 1025]")]);
		let dest = fixed(&[("b", "[u8; 1025]"), ("a", "[u8; 1025]")]);
		assert!(
			plan_automatic_transition(&stored, &dest, &[], &BTreeSet::new(), &BTreeMap::new())
				.is_none()
		);

		// Compact layout cannot be planned automatically.
		let compact = DataSchema {
			layout: LayoutKind::Compact,
			fields: vec![FieldSchema {
				name: "name".to_owned(),
				rust_type: "String<8>".to_owned(),
			}],
		};
		assert!(
			plan_automatic_transition(&stored, &compact, &[], &BTreeSet::new(), &BTreeMap::new())
				.is_none()
		);

		// Dropping a field without declaring it in `dropped` returns None; declaring it succeeds.
		let s = fixed(&[("keep", "u32"), ("drop_me", "u16")]);
		let d = fixed(&[("keep", "u32")]);
		assert!(
			plan_automatic_transition(&s, &d, &[], &BTreeSet::new(), &BTreeMap::new()).is_none()
		);
		let dropped = BTreeSet::from(["drop_me".to_owned()]);
		let drop_plan =
			plan_automatic_transition(&s, &d, &[], &dropped, &BTreeMap::new()).expect("drop plan");
		assert!(drop_plan.ops.is_empty());

		// Type change returns None.
		let d_type = fixed(&[("keep", "u64")]);
		assert!(plan_automatic_transition(&s, &d_type, &[], &dropped, &BTreeMap::new()).is_none());

		// Duplicate source claim via rename returns None.
		let s_dup = fixed(&[("a", "u32")]);
		let d_dup = fixed(&[("a", "u32"), ("b", "u32")]);
		let renames = vec![RenameMapping {
			from: "a".to_owned(),
			to: "b".to_owned(),
		}];
		assert!(
			plan_automatic_transition(&s_dup, &d_dup, &renames, &BTreeSet::new(), &BTreeMap::new())
				.is_none()
		);
	}

	#[test]
	fn collapse_automatic_chain_matches_hop_by_hop_execution_and_stops_at_manual_or_limit() {
		let v0 = fixed(&[("a", "u32"), ("b", "u64")]);
		let v1 = fixed(&[("b", "u64"), ("a_renamed", "u32"), ("c", "u16")]);
		let v2 = fixed(&[("d", "u8"), ("a_final", "u32"), ("c", "u16"), ("b", "u64")]);
		let v3 = fixed(&[("manual_field", "u128")]);

		let versions = vec![
			SchemaVersion {
				schema: v0.clone(),
				process: None,
				transition: None,
			},
			SchemaVersion {
				schema: v1.clone(),
				process: None,
				transition: Some(Transition {
					mode: TransitionMode::Automatic,
					renames: vec![RenameMapping {
						from: "a".to_owned(),
						to: "a_renamed".to_owned(),
					}],
					implementation_sha256: None,
				}),
			},
			SchemaVersion {
				schema: v2.clone(),
				process: None,
				transition: Some(Transition {
					mode: TransitionMode::Automatic,
					renames: vec![RenameMapping {
						from: "a_renamed".to_owned(),
						to: "a_final".to_owned(),
					}],
					implementation_sha256: None,
				}),
			},
			SchemaVersion {
				schema: v3,
				process: None,
				transition: Some(Transition {
					mode: TransitionMode::Manual,
					renames: Vec::new(),
					implementation_sha256: Some("a".repeat(64)),
				}),
			},
		];

		let defined = BTreeMap::new();
		// Collapse v0 -> v3 stops at v2 because v2 -> v3 is Manual.
		let collapsed =
			collapse_automatic_chain(&versions, 0, 3, &defined).expect("collapse v0->v2");
		assert_eq!(collapsed.from_version, 0);
		assert_eq!(collapsed.to_version, 2);

		// Respecting `max_end_version = 1` stops at v1.
		let one_hop = collapse_automatic_chain(&versions, 0, 1, &defined).expect("collapse v0->v1");
		assert_eq!(one_hop.to_version, 1);

		// Starting at v2 (next hop is Manual) returns None.
		assert!(collapse_automatic_chain(&versions, 2, 3, &defined).is_none());
		// Starting at or past end returns None.
		assert!(collapse_automatic_chain(&versions, 3, 3, &defined).is_none());

		// Execute collapsed v0 -> v2 and verify byte-for-byte identity with hop-by-hop v0->v1->v2!
		let hop1 = plan_automatic_transition(
			&v0,
			&v1,
			&versions[1].transition.as_ref().unwrap().renames,
			&BTreeSet::new(),
			&defined,
		)
		.expect("hop1");
		let hop2 = plan_automatic_transition(
			&v1,
			&v2,
			&versions[2].transition.as_ref().unwrap().renames,
			&BTreeSet::new(),
			&defined,
		)
		.expect("hop2");

		let initial = vec![1, 2, 3, 4, 10, 11, 12, 13, 14, 15, 16, 17];
		let mut via_hops = vec![0xFF; 15];
		via_hops[..12].copy_from_slice(&initial);
		hop1.execute_on_payload(&mut via_hops);
		hop2.execute_on_payload(&mut via_hops);

		let mut via_collapsed = vec![0xFF; 15];
		via_collapsed[..12].copy_from_slice(&initial);
		collapsed.plan.execute_on_payload(&mut via_collapsed);

		assert_eq!(via_collapsed, via_hops);

		// Compact start schema returns None.
		let compact_versions = vec![
			SchemaVersion {
				schema: DataSchema {
					layout: LayoutKind::Compact,
					fields: vec![crate::FieldSchema {
						name: "name".to_owned(),
						rust_type: "String<8>".to_owned(),
					}],
				},
				process: None,
				transition: None,
			},
			SchemaVersion {
				schema: DataSchema {
					layout: LayoutKind::Compact,
					fields: vec![crate::FieldSchema {
						name: "name".to_owned(),
						rust_type: "String<16>".to_owned(),
					}],
				},
				process: None,
				transition: Some(Transition {
					mode: TransitionMode::Automatic,
					renames: Vec::new(),
					implementation_sha256: None,
				}),
			},
		];
		assert!(collapse_automatic_chain(&compact_versions, 0, 1, &defined).is_none());

		// Missing transition metadata breaks the chain cleanly.
		let missing_transition = vec![
			SchemaVersion {
				schema: v0.clone(),
				process: None,
				transition: None,
			},
			SchemaVersion {
				schema: v1,
				process: None,
				transition: None,
			},
		];
		assert!(collapse_automatic_chain(&missing_transition, 0, 1, &defined).is_none());

		// Multi-hop collapse backs off to `end_idx - 1` when collapsing the final
		// hop exceeds `MAX_MIGRATION_WORKSPACE` scratch bytes, and returns `None`
		// for a single oversized swap hop.
		let oversized = vec![
			SchemaVersion {
				schema: fixed(&[("a", "[u8; 1025]"), ("b", "[u8; 1025]")]),
				process: None,
				transition: None,
			},
			SchemaVersion {
				schema: fixed(&[("a", "[u8; 1025]"), ("b", "[u8; 1025]"), ("flag", "u8")]),
				process: None,
				transition: Some(Transition {
					mode: TransitionMode::Automatic,
					renames: Vec::new(),
					implementation_sha256: None,
				}),
			},
			SchemaVersion {
				schema: fixed(&[("b", "[u8; 1025]"), ("a", "[u8; 1025]"), ("flag", "u8")]),
				process: None,
				transition: Some(Transition {
					mode: TransitionMode::Automatic,
					renames: Vec::new(),
					implementation_sha256: None,
				}),
			},
		];
		let backed_off =
			collapse_automatic_chain(&oversized, 0, 2, &defined).expect("backs off to v0->v1");
		assert_eq!(backed_off.from_version, 0);
		assert_eq!(backed_off.to_version, 1);
		assert!(collapse_automatic_chain(&oversized, 1, 2, &defined).is_none());

		// Same-size wire-type change (`u64` -> `i64`) is rejected in both single and collapsed plans.
		assert!(
			plan_automatic_transition(
				&fixed(&[("a", "u64")]),
				&fixed(&[("a", "i64")]),
				&[],
				&BTreeSet::new(),
				&defined,
			)
			.is_none()
		);
		let bad_collapse_type = vec![
			SchemaVersion {
				schema: fixed(&[("a", "u64")]),
				process: None,
				transition: None,
			},
			SchemaVersion {
				schema: fixed(&[("a", "i64")]),
				process: None,
				transition: Some(Transition {
					mode: TransitionMode::Automatic,
					renames: Vec::new(),
					implementation_sha256: None,
				}),
			},
		];
		assert!(collapse_automatic_chain(&bad_collapse_type, 0, 1, &defined).is_none());

		// Duplicate source claim with matching wire type stops chain collapse cleanly.
		let bad_collapse_dup = vec![
			SchemaVersion {
				schema: fixed(&[("a", "u64")]),
				process: None,
				transition: None,
			},
			SchemaVersion {
				schema: fixed(&[("x", "u64"), ("y", "u64")]),
				process: None,
				transition: Some(Transition {
					mode: TransitionMode::Automatic,
					renames: vec![
						RenameMapping {
							from: "a".to_owned(),
							to: "x".to_owned(),
						},
						RenameMapping {
							from: "a".to_owned(),
							to: "y".to_owned(),
						},
					],
					implementation_sha256: None,
				}),
			},
		];
		assert!(collapse_automatic_chain(&bad_collapse_dup, 0, 1, &defined).is_none());

		// Touching (non-overlapping) ranges in both directions must not spill to scratch temp.
		// Direction 1: `c` moves `16..24 -> 8..16` touching `a.src = 0..8` at byte 8 while `a` moves `0..8 -> 16..24`.
		let touch_left = plan_automatic_transition(
			&fixed(&[("a", "u64"), ("drop_mid", "u64"), ("c", "u64")]),
			&fixed(&[("pad", "u64"), ("c", "u64"), ("a", "u64")]),
			&[],
			&BTreeSet::from(["drop_mid".to_owned()]),
			&defined,
		)
		.expect("touching left plan");
		assert_eq!(touch_left.temp_bytes, 0);

		// Direction 2: `a` moves `0..8 -> 8..16` touching `c.src = 16..24` at byte 16 while `c` moves `16..24 -> 0..8`.
		let touch_right = plan_automatic_transition(
			&fixed(&[("a", "u64"), ("drop_mid", "u64"), ("c", "u64")]),
			&fixed(&[("c", "u64"), ("a", "u64")]),
			&[],
			&BTreeSet::from(["drop_mid".to_owned()]),
			&defined,
		)
		.expect("touching right plan");
		assert_eq!(touch_right.temp_bytes, 0);

		// Zero-length moved and added `[u8; 0]` fields produce no redundant Copy or Zero ops.
		let zst_plan = plan_automatic_transition(
			&fixed(&[("z1", "[u8; 0]"), ("a", "u64")]),
			&fixed(&[("a", "u64"), ("z1", "[u8; 0]"), ("z2", "[u8; 0]")]),
			&[],
			&BTreeSet::new(),
			&defined,
		)
		.expect("zero-length field plan");
		assert!(zst_plan.ops.is_empty(), "got ops: {:?}", zst_plan.ops);

		// Exact `MAX_MIGRATION_WORKSPACE` (1024-byte) swap cycle is accepted.
		let exact_cap = plan_automatic_transition(
			&fixed(&[("a", "[u8; 1024]"), ("b", "[u8; 1024]")]),
			&fixed(&[("b", "[u8; 1024]"), ("a", "[u8; 1024]")]),
			&[],
			&BTreeSet::new(),
			&defined,
		)
		.expect("exact workspace cap swap must succeed");
		assert_eq!(exact_cap.temp_bytes, MAX_MIGRATION_WORKSPACE);
	}

	#[test]
	fn automatic_zero_fill_rejects_added_fields_without_zero_representation() {
		let mut defined = BTreeMap::new();
		defined.insert(
			"ZeroEnum".to_owned(),
			DefinedTypeSchema::Enum {
				repr: crate::EnumRepr::U8,
				variants: vec![
					crate::EnumVariantSchema {
						name: "Default".to_owned(),
						value: 0,
					},
					crate::EnumVariantSchema {
						name: "Active".to_owned(),
						value: 1,
					},
				],
			},
		);
		defined.insert(
			"NonZeroEnum".to_owned(),
			DefinedTypeSchema::Enum {
				repr: crate::EnumRepr::U16,
				variants: vec![
					crate::EnumVariantSchema {
						name: "Low".to_owned(),
						value: 1,
					},
					crate::EnumVariantSchema {
						name: "High".to_owned(),
						value: 10,
					},
				],
			},
		);
		defined.insert(
			"SafeConfig".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![
					FieldSchema {
						name: "bps".to_owned(),
						rust_type: "u16".to_owned(),
					},
					FieldSchema {
						name: "state".to_owned(),
						rust_type: "ZeroEnum".to_owned(),
					},
					FieldSchema {
						name: "optional_priority".to_owned(),
						rust_type: "Option<NonZeroEnum>".to_owned(),
					},
				],
			},
		);
		defined.insert(
			"UnsafeConfig".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![
					FieldSchema {
						name: "bps".to_owned(),
						rust_type: "u16".to_owned(),
					},
					FieldSchema {
						name: "priority".to_owned(),
						rust_type: "NonZeroEnum".to_owned(),
					},
				],
			},
		);

		let base = fixed(&[("authority", "Address")]);

		// Adding a zero-safe struct, Option<NonZeroEnum>, Vec<NonZeroEnum, 4>, or
		// empty [NonZeroEnum; 0] is valid to zero-fill automatically.
		let safe_dst = fixed(&[
			("authority", "Address"),
			("cfg", "SafeConfig"),
			("opt_prio", "Option<NonZeroEnum>"),
			("vec_prio", "Vec<NonZeroEnum, 4>"),
			("empty_arr", "[NonZeroEnum; 0]"),
		]);
		let safe_plan =
			plan_automatic_transition(&base, &safe_dst, &[], &BTreeSet::new(), &defined)
				.expect("zero-safe added defined types must plan automatically");
		assert_eq!(safe_plan.source_size, 32);
		assert_eq!(safe_plan.destination_size, 32 + 6 + 3 + (2 + 8));

		// Adding NonZeroEnum directly, inside UnsafeConfig, or inside a non-empty
		// array must refuse automatic zero-fill so migrations require manual code.
		for field_ty in ["NonZeroEnum", "UnsafeConfig", "[NonZeroEnum; 2]"] {
			let unsafe_dst = fixed(&[("authority", "Address"), ("added", field_ty)]);
			assert!(
				plan_automatic_transition(&base, &unsafe_dst, &[], &BTreeSet::new(), &defined)
					.is_none(),
				"adding `{field_ty}` must require a manual transition"
			);

			let chain = vec![
				SchemaVersion {
					schema: base.clone(),
					process: None,
					transition: None,
				},
				SchemaVersion {
					schema: unsafe_dst,
					process: None,
					transition: Some(Transition {
						mode: TransitionMode::Automatic,
						renames: Vec::new(),
						implementation_sha256: None,
					}),
				},
			];
			assert!(
				collapse_automatic_chain(&chain, 0, 1, &defined).is_none(),
				"collapsing an automatic hop that zero-fills `{field_ty}` must fail closed"
			);
		}

		// Copying an already-existing UnsafeConfig across versions (reorder/add
		// other zero-safe field) remains automatic because existing bytes are valid.
		let existing_unsafe = fixed(&[("cfg", "UnsafeConfig")]);
		let reordered_unsafe = fixed(&[("extra", "u64"), ("cfg", "UnsafeConfig")]);
		let copied_plan = plan_automatic_transition(
			&existing_unsafe,
			&reordered_unsafe,
			&[],
			&BTreeSet::new(),
			&defined,
		)
		.expect("copying an existing non-zero struct must stay automatic");
		assert_eq!(copied_plan.source_size, 4);
		assert_eq!(copied_plan.destination_size, 12);
	}
}
