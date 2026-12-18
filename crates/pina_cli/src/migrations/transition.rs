//! Generation and verification of migration transition sources.

use std::fmt::Write as _;
use std::path::Path;
use std::path::PathBuf;

use pina_abi::CompactTailKind;
use pina_abi::ContractHistory;
use pina_abi::ContractIdentity;
use pina_abi::ContractKind;
use pina_abi::DataSchema;
use pina_abi::LayoutKind;
use pina_abi::MigrationVersionType;
use pina_abi::PhysicalLayout;
use pina_abi::ProcessContract;
use pina_abi::ProcessTransition;
use pina_abi::PublicationLedger;
use pina_abi::SchemaVersion;
use pina_abi::Transition;
use pina_abi::TransitionMode;

use super::CreateMigrationsOutput;
use super::MigrationError;
use super::diff::MovePlan;
use super::diff::SourceIntent;
use super::diff::automatic_move_plan;
use super::remedy::ACCOUNT_GROWTH_REMEDY;
use super::remedy::LAMPORT_BUDGET_REMEDY;
use super::storage::write_atomic;
use crate::project::Project;

#[derive(Clone)]
pub(super) struct TransitionRequest<'a> {
	pub(super) identity: &'a ContractIdentity,
	pub(super) rust_name: &'a str,
	/// The version as it is stored on the wire. Byte offsets and source sizes
	/// come from here, never from the developer's renamed reading of it.
	pub(super) source: &'a SchemaVersion,
	/// Version number of `source`: the index of the version this transition
	/// leaves.
	pub(super) source_version: u32,
	/// Every version a stale account may still hold while migrating inline to
	/// this destination, oldest first; the adjacent source is the last entry.
	/// Each entry carries its own version number, which the version index no
	/// longer stores.
	pub(super) stale_ladder: &'a [(u32, &'a SchemaVersion)],
	/// The developer's resolved reading of which stored field becomes which, and
	/// which stored bytes are deliberately discarded or converted by hand.
	pub(super) intent: SourceIntent,
	pub(super) destination_version: u32,
	pub(super) destination: &'a DataSchema,
	pub(super) destination_process: Option<&'a ProcessContract>,
	pub(super) preserve_manual: bool,
	/// The manifest's version envelope width, which sizes every generated
	/// transition's header.
	pub(super) version_type: MigrationVersionType,
}

pub(super) fn create_transition(
	project: &Project,
	request: TransitionRequest<'_>,
	output: &mut CreateMigrationsOutput,
) -> Result<Transition, MigrationError> {
	let TransitionRequest {
		identity,
		rust_name,
		source,
		source_version,
		stale_ladder,
		intent,
		destination_version,
		destination,
		destination_process,
		preserve_manual,
		version_type,
	} = request;
	// The account-list proof is derived from the neighbouring versions on load
	// rather than stored, so this call only has to fail closed here.
	process_transition(
		identity,
		rust_name,
		source.process.as_ref(),
		destination_process,
	)?;
	// One proof decides both the recorded mode and the emitted bytes, so a
	// transition can never be labelled automatic while writing movement its own
	// plan never justified. The proof already refuses developer-owned
	// conversions, so its verdict is the mode.
	let plan = automatic_move_plan(&source.schema, &intent, destination).filter(|plan| {
		// A zero-filled instruction argument is a default the handler cannot
		// tell from a value the client sent, so the developer chooses it.
		identity.kind != ContractKind::Instruction || plan.zero_fills.is_empty()
	});
	let mode = if plan.is_some() {
		TransitionMode::Automatic
	} else {
		TransitionMode::Manual
	};
	let path = transition_path(project, identity, source_version, destination_version);
	let generated = match (&mode, &plan) {
		(TransitionMode::Automatic, Some(plan)) => {
			automatic_transition_source(
				identity,
				version_type,
				source_version,
				destination_version,
				plan,
			)
		}
		_ => {
			manual_transition_source(
				identity,
				version_type,
				source,
				source_version,
				destination_version,
				destination,
				&intent.renames,
			)?
		}
	};
	let existing = std::fs::read_to_string(&path).ok();
	let existing_is_automatic = existing.as_deref().is_some_and(|contents| {
		contents.starts_with(AUTOMATIC_TRANSITION_HEADER)
			|| contents.starts_with(LEGACY_AUTOMATIC_TRANSITION_HEADER)
	});
	if mode == TransitionMode::Manual
		&& preserve_manual
		&& existing.is_some()
		&& !existing_is_automatic
	{
		// Keep a developer-owned draft body while only its process contract
		// evolves: the byte layouts it converts between are unchanged.
	} else {
		let parent = path.parent().expect("transition path always has parent");
		std::fs::create_dir_all(parent).map_err(|source| {
			MigrationError::CreateDirectory {
				path: parent.to_path_buf(),
				source,
			}
		})?;
		if let Some(existing) = existing.as_deref()
			&& !existing_is_automatic
			&& existing != generated
			&& !existing.contains(MANUAL_MIGRATION_TODO)
		{
			// A finished hand-written body describes the layouts it was written
			// for. Keeping it would compile against the new layout and silently
			// misplace bytes, so it moves aside for the developer to port into
			// the regenerated stub, whose TODO blocks the build until then.
			let stale = path.with_extension("rs.stale");
			write_atomic(&stale, existing.as_bytes())?;
			output.stale_manual_transitions.push(stale);
		}
		write_atomic(&path, generated.as_bytes())?;
	}
	if mode == TransitionMode::Manual {
		output.manual_transitions.push(path.clone());
	}
	warn_about_account_growth(
		identity,
		rust_name,
		(source_version, source),
		stale_ladder,
		destination,
		version_type.bytes(),
		output,
	);
	let implementation_sha256 = Some(hash_transition_file(&path)?);
	Ok(Transition {
		mode,
		renames: intent.renames,
		implementation_sha256,
	})
}

/// First line of every automatic transition file.
const AUTOMATIC_TRANSITION_HEADER: &str =
	"// @generated by `pina migrations create`; do not edit an automatic transition.";

/// Previous automatic transition header emitted before `make` was renamed to
/// `create`.
const LEGACY_AUTOMATIC_TRANSITION_HEADER: &str =
	"// @generated by `pina migrations make`; do not edit an automatic transition.";

/// Marker left in a manual transition stub until the developer writes its body.
const MANUAL_MIGRATION_TODO: &str = "TODO(pina-manual-migration)";

/// Approximate rent-exemption cost of one byte of account data.
///
/// Solana charges `LAMPORTS_PER_BYTE_YEAR * EXEMPTION_THRESHOLD`
/// (3,480 * 2) lamports per byte for a rent-exempt account; the constants
/// have been fixed since genesis, so this is a planning figure, not a quote.
pub(crate) const RENT_EXEMPT_LAMPORTS_PER_BYTE: u64 = 6_960;

/// Maximum account growth the Solana runtime permits one top-level
/// instruction to allocate, mirroring
/// `pina::MAX_PERMITTED_DATA_INCREASE` / `pinocchio::account::MAX_PERMITTED_DATA_INCREASE`.
///
/// A transition growing an account by more than this cannot migrate inline;
/// the executor rejects it with `MigrationAccountGrowthExceeded`.
pub(crate) const MAX_PERMITTED_DATA_INCREASE: usize = 10 * 1024;

/// Maximum adjacent transitions one inline ladder may walk, mirroring the
/// `pina_macros`-generated `MAX_INLINE_STEPS` (`current.min(8)`).
///
/// A stale account further behind its program's current version cannot
/// migrate inline and reports `MigrationUnavailable`; the ladder is the
/// window of versions this warning must cover.
pub(crate) const MAX_INLINE_STEPS: u32 = 8;

/// Every version a stale account may still hold while migrating inline to
/// `destination_version`, oldest first.
///
/// The generated `MAX_INLINE_STEPS` bounds the ladder at
/// `destination_version.min(8)` adjacent steps, and the executor captures the
/// account size before the first step, so each of these versions is a distinct
/// starting point for the runtime growth check. Each entry carries its own
/// version number because a history stores positions, not numbers; versions
/// missing from the history are skipped so a malformed manifest produces fewer
/// warnings instead of a panic.
pub(super) fn supported_stale_ladder(
	history: &ContractHistory,
	destination_version: u32,
) -> Vec<(u32, &SchemaVersion)> {
	let steps = destination_version.min(MAX_INLINE_STEPS);
	let first = destination_version.saturating_sub(steps);

	(first..destination_version)
		.filter_map(|version| {
			let entry = history.versions.get(version as usize)?;
			Some((version, entry))
		})
		.collect()
}

/// Largest allocation an inline ladder reaches from one stale version, and
/// the stale version it starts from.
struct WorstLadderGrowth {
	from_version: u32,
	from_size: usize,
	peak: usize,
}

/// Warn when a growing account must fund rent or can exceed the runtime's
/// per-instruction allocation cap.
///
/// Rent is funded per adjacent step from the migration payer, so the deficit
/// quote stays on the adjacent transition; an undersized `max_lamports` fails
/// the migration with `MigrationLamportBudgetExceeded` until the budget is
/// raised. The runtime cap, however, is measured against the account size
/// captured before the whole ladder: `MAX_INLINE_STEPS` lets a stale account
/// walk several adjacent transitions in one instruction, so the warning
/// evaluates the largest allocation reachable from every supported stale
/// version, not only the adjacent hop. Growth beyond that cap fails with
/// `MigrationAccountGrowthExceeded` however large the lamport budget is.
/// Fixed layouts quote exact byte growth; compact layouts quote the exact
/// worst-case growth the declared capacities imply. `adjacent` pairs the source
/// of the new transition with its version number; `stale_ladder` lists the
/// supported stale versions it walks from, oldest first.
pub(super) fn warn_about_account_growth(
	identity: &ContractIdentity,
	rust_name: &str,
	adjacent: (u32, &SchemaVersion),
	stale_ladder: &[(u32, &SchemaVersion)],
	destination: &DataSchema,
	version_bytes: usize,
	output: &mut CreateMigrationsOutput,
) {
	let (adjacent_version, adjacent) = adjacent;
	if identity.kind != ContractKind::Account {
		return;
	}
	let header = usize::from(identity.discriminator_bytes) + version_bytes;
	let destination_size = header.saturating_add(payload_size(destination));
	let adjacent_size = header.saturating_add(payload_size(&adjacent.schema));
	let compact = stale_ladder
		.iter()
		.any(|(_, source)| source.schema.layout == LayoutKind::Compact)
		|| destination.layout == LayoutKind::Compact;

	if destination_size > adjacent_size {
		let growth = destination_size - adjacent_size;
		let rent =
			RENT_EXEMPT_LAMPORTS_PER_BYTE.saturating_mul(u64::try_from(growth).unwrap_or(u64::MAX));
		let sizes = growth_descriptor(
			compact,
			adjacent_size,
			destination_size,
			&format!(
				"in transition v{adjacent_version} to v{}",
				adjacent_version + 1
			),
		);
		output.data_warnings.push(format!(
			"account `{rust_name}` {sizes}: a stale account funds roughly {rent} lamports of rent \
			 exemption from the migration payer, so pass a signer or PDA payer and \
			 {LAMPORT_BUDGET_REMEDY}; an undersized budget fails the migration with \
			 `MigrationLamportBudgetExceeded`",
		));
	}

	let worst = worst_ladder_growth(
		header,
		adjacent,
		adjacent_version,
		stale_ladder,
		destination,
	);
	if worst.peak.saturating_sub(worst.from_size) > MAX_PERMITTED_DATA_INCREASE {
		// A worst case starting at the adjacent version is the single
		// transition itself; anything older only exceeds the cap cumulatively,
		// and intermediates reset it only across separate transactions.
		let sizes = if worst.from_version == adjacent_version {
			growth_descriptor(
				compact,
				worst.from_size,
				worst.peak,
				&format!(
					"in transition v{adjacent_version} to v{}",
					adjacent_version + 1
				),
			)
		} else {
			let steps = adjacent_version + 1 - worst.from_version;
			growth_descriptor(
				compact,
				worst.from_size,
				worst.peak,
				&format!(
					"across the {steps}-step inline ladder v{} to v{} (an intermediate version \
					 only resets the runtime cap when it migrates in a separate transaction)",
					worst.from_version,
					adjacent_version + 1,
				),
			)
		};
		output.data_warnings.push(format!(
			"account `{rust_name}` {sizes}: that exceeds the runtime's \
			 `MAX_PERMITTED_DATA_INCREASE` ({MAX_PERMITTED_DATA_INCREASE} bytes) for a single \
			 instruction, so {ACCOUNT_GROWTH_REMEDY}; the runtime fails the migration with \
			 `MigrationAccountGrowthExceeded`",
		));
	}
}

/// Worst-case payload size for a schema.
///
/// Validated schemas always expose a size; an unmeasurable one saturates so an
/// unexpected layout over-warns instead of silently under-warning.
fn payload_size(schema: &DataSchema) -> usize {
	schema.maximum_payload_size().unwrap_or(usize::MAX)
}

/// Largest allocation reachable from a supported stale version, walking to the
/// destination. The executor compares each step's allocation against the size
/// captured before the ladder, so a middle version can be the worst starting
/// point even when the adjacent hop stays under the cap. The adjacent source
/// seeds the search so a ladder without stored entries still checks its own
/// transition.
fn worst_ladder_growth(
	header: usize,
	adjacent: &SchemaVersion,
	adjacent_version: u32,
	stale_ladder: &[(u32, &SchemaVersion)],
	destination: &DataSchema,
) -> WorstLadderGrowth {
	let destination_size = header.saturating_add(payload_size(destination));
	let adjacent_size = header.saturating_add(payload_size(&adjacent.schema));
	let mut worst = WorstLadderGrowth {
		from_version: adjacent_version,
		from_size: adjacent_size,
		peak: adjacent_size.max(destination_size),
	};
	for (index, (from_version, source)) in stale_ladder.iter().enumerate() {
		let from_size = header.saturating_add(payload_size(&source.schema));
		let mut peak = from_size;
		for (_, later) in &stale_ladder[index + 1..] {
			peak = peak.max(header.saturating_add(payload_size(&later.schema)));
		}
		peak = peak.max(destination_size);
		let growth = peak.saturating_sub(from_size);
		if growth > worst.peak.saturating_sub(worst.from_size) {
			worst = WorstLadderGrowth {
				from_version: *from_version,
				from_size,
				peak,
			};
		}
	}
	worst
}

/// Format the byte-growth clause shared by the rent and runtime-cap warnings.
fn growth_descriptor(compact: bool, from: usize, to: usize, transition: &str) -> String {
	if compact {
		format!("worst-case size grows from {from} to {to} bytes (compact capacity) {transition}")
	} else {
		format!("grows from {from} to {to} bytes {transition}")
	}
}

pub(super) fn process_transition(
	identity: &ContractIdentity,
	rust_name: &str,
	source: Option<&ProcessContract>,
	destination: Option<&ProcessContract>,
) -> Result<Option<ProcessTransition>, MigrationError> {
	match (identity.kind, source, destination) {
		(ContractKind::Instruction, Some(source), Some(destination)) => {
			pina_abi::classify_process_transition(source, destination)
				.map(Some)
				.map_err(|reason| {
					MigrationError::ProcessChanged {
						name: rust_name.to_owned(),
						identity: identity.key(),
						reason,
					}
				})
		}
		(ContractKind::Instruction, ..) => {
			Err(MigrationError::InvalidHistory(format!(
				"instruction contract `{}` is missing a process snapshot",
				identity.key()
			)))
		}
		(ContractKind::Account | ContractKind::Event, None, None) => Ok(None),
		(ContractKind::Account | ContractKind::Event, ..) => {
			Err(MigrationError::InvalidHistory(format!(
				"{} contract `{}` unexpectedly contains a process snapshot",
				identity.kind,
				identity.key()
			)))
		}
	}
}

/// Render an automatic transition from its proof.
///
/// The plan already carries payload-relative offsets, so this is a pure
/// translation into source: header bytes are added, moves are emitted in the
/// plan's own order, and zero fills come last so they cannot be overwritten by a
/// later copy.
pub(super) fn automatic_transition_source(
	identity: &ContractIdentity,
	version_type: MigrationVersionType,
	source_version: u32,
	destination_version: u32,
	plan: &MovePlan,
) -> String {
	let header = usize::from(identity.discriminator_bytes) + version_type.bytes();
	let source_size = header + plan.source_size;
	let destination_size = header + plan.destination_size;
	let working_size = source_size.max(destination_size);
	let mut moves = String::new();
	for (source_offset, destination_offset, size) in plan.ordered_moves() {
		let source_start = header + source_offset;
		let source_end = source_start + size;
		let destination_start = header + destination_offset;
		let _ = writeln!(
			moves,
			"\tdata.copy_within({source_start}..{source_end}, {destination_start});"
		);
	}
	let mut zeroes = String::new();
	for (destination_offset, size) in &plan.zero_fills {
		let start = header + destination_offset;
		let end = start + size;
		let _ = writeln!(zeroes, "\tdata[{start}..{end}].fill(0);");
	}
	format!(
		"// @generated by `pina migrations create`; do not edit an automatic \
		 transition.\npub(crate) const FROM_VERSION: u32 = {source_version};\npub(crate) const \
		 TO_VERSION: u32 = {destination_version};\npub(crate) const SOURCE_SIZE: usize = \
		 {source_size};\npub(crate) const DESTINATION_SIZE: usize = \
		 {destination_size};\n\npub(crate) const WORKING_SIZE: usize = \
		 {working_size};\n\npub(crate) fn migrate(data: &mut [u8]) {{\n\tif data.len() < \
		 WORKING_SIZE {{\n\t\treturn;\n\t}}\n{moves}{zeroes}}}\n",
	)
}

/// One field's byte footprint in a manual-transition offset comment.
struct OffsetRow {
	/// Destination name: the name a developer reads in the new schema. A
	/// renamed field appears once, under its new name, with both ranges.
	name: String,
	/// `offset..end` in the stored payload, or `-` when the field is new.
	stored: Option<String>,
	/// `offset..end` in the destination payload, or `-` when removed.
	destination: Option<String>,
	/// What changed for this field, at a glance.
	note: String,
}

/// One field's own footprint in one schema: `(name, range, tail note)`.
///
/// The range is where the field physically lives in that schema's payload.
/// Compact tails add a note because their active length is decided by the
/// stored prefix bytes rather than the schema.
///
/// A schema the grammar rejects yields no rows. `DataSchema::try_new` proves the
/// grammar at construction, so both schemas reaching the generator have a
/// physical layout.
fn own_rows(schema: &DataSchema) -> Vec<(String, String, String)> {
	let Ok(layout) = schema.physical() else {
		return Vec::new();
	};
	// `physical_layout` walks the declared fields in order, so both layouts are
	// already in declaration order — which is also the physical byte order — and
	// no re-sequencing is needed.
	let fields = match layout {
		PhysicalLayout::Fixed { fields, .. } => {
			return fields
				.into_iter()
				.map(|field| {
					(
						field.name,
						format!("{}..{}", field.offset, field.offset + field.size),
						String::new(),
					)
				})
				.collect();
		}
		PhysicalLayout::Compact { fields, .. } => fields,
	};
	fields
		.into_iter()
		.map(|field| {
			let range = |end: u64| format!("{}..{end}", field.header_offset);
			let Some(tail) = &field.tail else {
				return (
					field.name,
					range(field.header_offset + field.header_size),
					String::new(),
				);
			};
			let kind = match tail.kind {
				CompactTailKind::String => "string",
				CompactTailKind::Vector => "vector",
			};
			let mut note = format!("{kind} prefix, capacity {}", tail.capacity);
			if tail.element_size > 1 {
				note = format!("{note}, {}-byte elements", tail.element_size);
			}
			if tail.optional {
				note.push_str(", optional");
			}
			(
				field.name,
				range(field.header_offset + field.header_size),
				note,
			)
		})
		.collect()
}

/// Render the payload-offset comment for a manual transition.
///
/// Every row shows a field's stored range beside its destination range, so a
/// developer sees at a glance which bytes each field occupies and which offsets
/// move. Rows appear in stored order first, then added fields in destination
/// order. A field only in the destination marks the bytes the conversion must
/// initialize; one only in the stored schema marks bytes the conversion must
/// read before overwriting. Ranges are payload relative — the discriminator and
/// version envelope occupy the leading bytes of `data`, so indices into `data`
/// shift by the header width.
pub(super) fn layout_comment(
	source: &DataSchema,
	destination: &DataSchema,
	renames: &[pina_abi::RenameMapping],
) -> String {
	let stored_rows = own_rows(source);
	let destination_rows = own_rows(destination);
	// A renamed field's bytes live under the stored name, so pairing resolves
	// through the recorded rename: one row shows both ranges under the new
	// name the developer reads in the destination schema.
	let destination_name = |stored: &str| -> String {
		renames
			.iter()
			.find(|mapping| mapping.from == stored)
			.map_or_else(|| stored.to_owned(), |mapping| mapping.to.clone())
	};
	let mut paired: Vec<OffsetRow> = Vec::new();
	let mut seen = std::collections::BTreeSet::new();
	for (name, range, note) in &stored_rows {
		let target = destination_name(name);
		seen.insert(target.clone());
		let Some((_, destination_range, destination_note)) = destination_rows
			.iter()
			.find(|(candidate, ..)| *candidate == target)
		else {
			paired.push(OffsetRow {
				name: target,
				stored: Some(range.clone()),
				destination: None,
				note: "removed".to_owned(),
			});
			continue;
		};
		paired.push(OffsetRow {
			name: target,
			stored: Some(range.clone()),
			destination: Some(destination_range.clone()),
			// A compact field's note describes the layout it belongs to, and the
			// conversion writes the destination's shape: a `String<12>` grown to
			// `String<20>` must be written at capacity 20, so the destination's
			// note wins where it has one.
			note: if destination_note.is_empty() {
				note.clone()
			} else {
				destination_note.clone()
			},
		});
	}
	for (name, range, note) in &destination_rows {
		if seen.contains(name) {
			continue;
		}
		paired.push(OffsetRow {
			name: name.clone(),
			stored: None,
			destination: Some(range.clone()),
			note: if note.is_empty() {
				"added".to_owned()
			} else {
				note.clone()
			},
		});
	}

	let name_width = paired
		.iter()
		.map(|row| row.name.chars().count())
		.chain(std::iter::once("field".len()))
		.max()
		.unwrap_or(0);
	let stored_width = paired
		.iter()
		.map(|row| row.stored.as_deref().map_or(1, str::len))
		.chain(std::iter::once("stored".len()))
		.max()
		.unwrap_or(0);
	let destination_width = paired
		.iter()
		.map(|row| row.destination.as_deref().map_or(1, str::len))
		.chain(std::iter::once("destination".len()))
		.max()
		.unwrap_or(0);

	// The header and every row flow through the same padding, so the columns
	// line up whatever the longest field name or range is.
	let render_row = |name: &str, stored: &str, destination: &str, note: &str| {
		let note = if note.is_empty() {
			String::new()
		} else {
			format!("  ({note})")
		};
		// Rows without a note carry trailing padding otherwise; trim it so the
		// comment stays clean at any column width.
		format!(
			"// {name:<name_width$}  {stored:<stored_width$}  \
			 {destination:<destination_width$}{note}\n",
		)
		.trim_end()
		.to_owned()
			+ "\n"
	};
	let mut comment = format!(
		"// Payload offsets, relative to the version envelope header:\n{}",
		render_row("field", "stored", "destination", ""),
	);
	for row in &paired {
		comment.push_str(&render_row(
			&row.name,
			row.stored.as_deref().unwrap_or("-"),
			row.destination.as_deref().unwrap_or("-"),
			&row.note,
		));
	}
	comment
}

pub(super) fn manual_transition_source(
	identity: &ContractIdentity,
	version_type: MigrationVersionType,
	source: &SchemaVersion,
	source_version: u32,
	destination_version: u32,
	destination: &DataSchema,
	renames: &[pina_abi::RenameMapping],
) -> Result<String, MigrationError> {
	let header = usize::from(identity.discriminator_bytes) + version_type.bytes();
	let source_size = source.schema.fixed_payload_size().map(|size| header + size);
	let destination_size = destination.fixed_payload_size().map(|size| header + size);
	let source_max_size = source
		.schema
		.maximum_payload_size()
		.and_then(|size| header.checked_add(size));
	let source_description =
		source_size.map_or_else(|| "variable".to_owned(), |size| size.to_string());
	let destination_description =
		destination_size.map_or_else(|| "variable".to_owned(), |size| size.to_string());
	let typed = source_max_size.is_some_and(|size| size <= pina_abi::MAX_MIGRATION_WORKSPACE);
	let dynamic =
		source.schema.layout == LayoutKind::Compact || destination.layout == LayoutKind::Compact;
	let (requirement, body) = match identity.kind {
		ContractKind::Account if typed => {
			let body = match (source.schema.layout, destination.layout) {
				(LayoutKind::Fixed, LayoutKind::Fixed) => {
					"pub(crate) fn migrate(from: &From, to: &mut To) {\n\tlet _ = (from, to);\n}\n"
						.to_owned()
				}
				(LayoutKind::Fixed, LayoutKind::Compact) => {
					"pub(crate) fn target_size(from: &From) -> Option<usize> {\n\tlet _ = \
					 from;\n\tNone\n}\n\npub(crate) fn migrate(from: &From, to: &mut Writer<'_>) \
					 {\n\tlet _ = (from, to);\n}\n"
						.to_owned()
				}
				(LayoutKind::Compact, LayoutKind::Fixed) => {
					"pub(crate) fn migrate(from: &From<'_>, to: &mut To) {\n\tlet _ = (from, \
					 to);\n}\n"
						.to_owned()
				}
				(LayoutKind::Compact, LayoutKind::Compact) => {
					"pub(crate) fn target_size(from: &From<'_>) -> Option<usize> {\n\tlet _ = \
					 from;\n\tNone\n}\n\npub(crate) fn migrate(from: &From<'_>, to: &mut \
					 Writer<'_>) {\n\tlet _ = (from, to);\n}\n"
						.to_owned()
				}
			};
			(
				"the source shape is preflighted; this conversion must be total and fully \
				 initialize destination",
				body,
			)
		}
		ContractKind::Account => {
			let sizing = if dynamic {
				let target = destination_size.map_or_else(
					|| {
						"pub(crate) fn target_size(data: &[u8]) -> Option<usize> {\n\tlet _ = \
						 data;\n\tNone\n}\n"
							.to_owned()
					},
					|size| {
						format!(
							"pub(crate) fn target_size(_: &[u8]) -> Option<usize> \
							 {{\n\tSome({size})\n}}\n"
						)
					},
				);
				format!(
					"{target}\n#[allow(clippy::unnecessary_wraps)]\npub(crate) fn \
					 working_size(\n\tdata: &[u8],\n\ttarget_size: usize,\n) -> Option<usize> \
					 {{\n\tSome(data.len().max(target_size))\n}}\n"
				)
			} else {
				let source_size = source_size.expect("fixed source size");
				let destination_size = destination_size.expect("fixed destination size");
				let working_size = source_size.max(destination_size);
				format!(
					"pub(crate) const SOURCE_SIZE: usize = {source_size};\npub(crate) const \
					 DESTINATION_SIZE: usize = {destination_size};\npub(crate) const \
					 WORKING_SIZE: usize = {working_size};\n"
				)
			};
			let migrate = if dynamic {
				// Variable-length migrations size the destination through the
				// functions above; the executor resizes before calling.
				"pub(crate) fn migrate(data: &mut [u8]) {\n\tlet _ = data;\n}\n"
			} else {
				"pub(crate) fn migrate(data: &mut [u8]) {\n\tif data.len() < WORKING_SIZE \
				 {\n\t\treturn;\n\t}\n\tlet _ = data;\n}\n"
			};
			(
				"the source shape is preflighted; this conversion must be total and fully \
				 initialize destination",
				format!("{sizing}\n{migrate}"),
			)
		}
		// Events carry no transitions; only instructions reach this arm.
		ContractKind::Instruction | ContractKind::Event => {
			source_size.ok_or_else(|| {
				MigrationError::InvalidHistory(format!(
					"instruction histories must use fixed layouts; `{}` does not",
					identity.key()
				))
			})?;
			destination_size.ok_or_else(|| {
				MigrationError::InvalidHistory(format!(
					"instruction histories must use fixed layouts; `{}` does not",
					identity.key()
				))
			})?;
			(
				"validate the exact historical bytes, then fully initialize destination",
				"pub(crate) fn migrate(from: &From, to: &mut To) -> bool {\n\tlet _ = (from, \
				 to);\n\tfalse\n}\n"
					.to_owned(),
			)
		}
	};
	let offsets = layout_comment(&source.schema, destination, renames);
	Ok(format!(
		"// Manual adjacent ABI migration generated by `pina migrations create`.\n// Source \
		 version: {source_version} ({source_description} bytes)\n// Destination version: \
		 {destination_version} ({destination_description} bytes)\n// TODO(pina-manual-migration): \
		 {requirement}.\n{offsets}\n{body}",
	))
}

pub(super) fn transition_path(
	project: &Project,
	identity: &ContractIdentity,
	from: u32,
	to: u32,
) -> PathBuf {
	transition_path_in_dir(&project.program_dir, identity, from, to)
}

fn transition_path_in_dir(
	program_dir: &Path,
	identity: &ContractIdentity,
	from: u32,
	to: u32,
) -> PathBuf {
	program_dir.join(pina_abi::transition_path(identity, from, to))
}

pub(super) fn hash_transition_contents(source: &str) -> String {
	pina_abi::sha256_normalized_source(source.as_bytes())
}

pub(super) fn hash_transition_file(path: &Path) -> Result<String, MigrationError> {
	let source = std::fs::read_to_string(path).map_err(|source| {
		MigrationError::Read {
			path: path.to_path_buf(),
			source,
		}
	})?;
	Ok(hash_transition_contents(&source))
}

pub(super) fn verify_transition_files(
	program_dir: &Path,
	ledger: &PublicationLedger,
	key: &str,
	history: &ContractHistory,
) -> Result<(), MigrationError> {
	// Events and snapshot-only instructions record no transitions.
	if !history.is_migrated() {
		return Ok(());
	}
	// A transition sits on the version it converts into, so the entering
	// transition of version `number` is the step from `number - 1`.
	for (number, version) in history.versions.iter().enumerate().skip(1) {
		let number = u32::try_from(number).map_err(|_| {
			MigrationError::InvalidHistory(format!(
				"contract `{key}` has more versions than u32 can index"
			))
		})?;
		let transition = version.transition.as_ref().ok_or_else(|| {
			MigrationError::InvalidHistory(format!(
				"contract `{key}` version {number} has no transition"
			))
		})?;
		let path = transition_path_in_dir(program_dir, &history.identity, number - 1, number);
		if !path.is_file() {
			return Err(MigrationError::MissingTransition { path });
		}
		let contents = std::fs::read_to_string(&path).map_err(|source| {
			MigrationError::Read {
				path: path.clone(),
				source,
			}
		})?;
		if transition.mode == TransitionMode::Manual
			&& contents.contains("TODO(pina-manual-migration)")
		{
			return Err(MigrationError::ManualTransitionIncomplete { path });
		}
		let current_hash = hash_transition_contents(&contents);
		if transition.implementation_sha256.as_deref() != Some(current_hash.as_str()) {
			if ledger.version_is_frozen(key, number) {
				return Err(MigrationError::FrozenImplementationChanged { path });
			}
			return Err(MigrationError::TransitionDrift {
				kind: history.identity.kind.to_string(),
				name: history.rust_name.clone(),
				version: number,
				path,
			});
		}
	}
	Ok(())
}

pub(super) fn refresh_draft_transition_hash(
	project: &Project,
	ledger: &PublicationLedger,
	key: &str,
	history: &mut ContractHistory,
	output: &mut CreateMigrationsOutput,
) -> Result<(), MigrationError> {
	let latest_version = history
		.current_version()
		.unwrap_or_else(|| panic!("decoded migration histories always contain a current version"));
	let latest = history
		.versions
		.last_mut()
		.expect("decoded migration histories always contain a current version");
	let Some(transition) = latest.transition.as_mut() else {
		return Ok(());
	};
	let path = transition_path(
		project,
		&history.identity,
		latest_version - 1,
		latest_version,
	);
	if !path.is_file() {
		return Err(MigrationError::MissingTransition { path });
	}
	let hash = hash_transition_file(&path)?;
	if transition.implementation_sha256.as_deref() == Some(hash.as_str()) {
		return Ok(());
	}
	if ledger.version_is_frozen(key, latest_version) {
		return Err(MigrationError::FrozenImplementationChanged { path });
	}
	transition.implementation_sha256 = Some(hash);
	output
		.updated_drafts
		.push(format!("{key}@{latest_version}"));
	Ok(())
}
