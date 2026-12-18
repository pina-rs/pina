//! Schema diffing, rename resolution, and transition-mode decisions.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use pina_abi::DataSchema;
use pina_abi::FieldSchema;
#[cfg(test)]
use pina_abi::TransitionMode;

use super::MigrationError;
use super::prompt::DisambiguationQuestion;
use super::prompt::MigrationAnswers;
use super::prompt::PromptIo;
use super::prompt::RenameAnswer;

/// Resolve every ambiguous field change for one contract against the answers.
///
/// Previously recorded transition renames count as answers so repeated `create`
/// runs over a draft stay stable. Unanswered candidates become interactive
/// prompts on a terminal, or a structured error that names the exact flags
/// that answer them.
///
/// A rename that would otherwise be written automatically can instead be
/// answered with a manual conversion when the developer needs to transform the
/// bytes rather than move them, which is what `--manual <field>` records.
pub(super) fn resolve_field_changes(
	contract: &str,
	source: &DataSchema,
	destination: &DataSchema,
	previous: &SourceIntent,
	answers: &MigrationAnswers,
	warnings: &mut Vec<String>,
	prompts: &mut PromptIo<'_>,
) -> Result<SourceIntent, MigrationError> {
	// Only renames whose source field still exists apply to this hop;
	// earlier hops' renames are already baked into the stored schema.
	let mut renames: Vec<pina_abi::RenameMapping> = previous
		.renames
		.iter()
		.filter(|mapping| source.fields.iter().any(|field| field.name == mapping.from))
		.cloned()
		.collect();
	let mut dropped = answers.removed.clone();
	// A manual answer names a destination field; the stored field it replaces
	// carries the bytes the developer converts by hand.
	let manual = answers.manual.clone();

	for mapping in &renames {
		if let Some(to) = answers.renames.get(&mapping.from)
			&& *to != mapping.to
		{
			return Err(MigrationError::InvalidHistory(format!(
				"contract `{contract}` previously recorded the rename `{}:{}`; `--rename {}:{}` \
				 contradicts it",
				mapping.from, mapping.to, mapping.from, to
			)));
		}
	}

	let source_names = source
		.fields
		.iter()
		.map(|field| field.name.as_str())
		.collect::<BTreeSet<_>>();
	let destination_names = destination
		.fields
		.iter()
		.map(|field| field.name.as_str())
		.collect::<BTreeSet<_>>();

	let removed_fields: Vec<&FieldSchema> = source
		.fields
		.iter()
		.filter(|field| !destination_names.contains(field.name.as_str()))
		.collect();
	let added: Vec<&FieldSchema> = destination
		.fields
		.iter()
		.filter(|field| !source_names.contains(field.name.as_str()))
		.collect();
	let added_types = added
		.iter()
		.map(|field| (field.name.as_str(), field.rust_type.as_str()))
		.collect::<BTreeMap<_, _>>();

	// A manual answer has to name an added field. Naming a retained field would
	// ask for a hand-written value on a field the destination already reads
	// verbatim, and the answer would be silently dropped.
	for field in &manual {
		if !added_types.contains_key(field.as_str()) {
			return Err(MigrationError::InvalidHistory(format!(
				"contract `{contract}`: `--manual {field}` names a field that this change did not \
				 add; a manual conversion replaces an added field's value",
			)));
		}
	}
	// Validate every answer against this diff before it can influence a
	// transition: `--assume-removed` naming a retained field would silently
	// zero its live data through the effective schema, and `--rename` naming
	// anything other than a removed-to-added pair would be silently ignored.
	let removed_types = removed_fields
		.iter()
		.map(|field| (field.name.as_str(), field.rust_type.as_str()))
		.collect::<BTreeMap<_, _>>();
	for field in &answers.removed {
		if !removed_types.contains_key(field.as_str()) {
			return Err(MigrationError::InvalidHistory(format!(
				"contract `{contract}`: `--assume-removed {field}` names a field that was not \
				 removed by this change",
			)));
		}
		if answers.renames.contains_key(field) {
			return Err(MigrationError::InvalidHistory(format!(
				"contract `{contract}`: field `{field}` is answered with both `--rename` and \
				 `--assume-removed`; pick one",
			)));
		}
	}
	for (from, to) in &answers.renames {
		if !removed_types.contains_key(from.as_str()) {
			return Err(MigrationError::InvalidHistory(format!(
				"contract `{contract}`: `--rename {from}:{to}` names a field that was not removed \
				 by this change",
			)));
		}
		// The target must be an added field: a retained name would let one
		// `--rename` overwrite another field's live bytes through the
		// effective schema.
		let Some(&to_type) = added_types.get(to.as_str()) else {
			return Err(MigrationError::InvalidHistory(format!(
				"contract `{contract}`: `--rename {from}:{to}` targets `{to}`, which is not an \
				 added field",
			)));
		};
		let &from_type = removed_types
			.get(from.as_str())
			.expect("removed_types was just checked for `from`");
		// A generated rename copies bytes verbatim, so the two types must match
		// exactly. `--manual` is the escape hatch that makes a differing type
		// legal: the developer writes the conversion, so the width and meaning
		// of the destination are theirs to decide.
		if pina_abi::wire_type(from_type) != pina_abi::wire_type(to_type)
			&& !manual.contains(to.as_str())
		{
			return Err(MigrationError::InvalidHistory(format!(
				"contract `{contract}`: `--rename {from}:{to}` changes the field type \
				 (`{from_type}` to `{to_type}`); add `--manual {to}` to write that conversion by \
				 hand, or pick a field of the same type",
			)));
		}
	}

	// Two renames onto one added field would duplicate that name in the
	// effective schema and overwrite its bytes twice.
	let mut claimed_targets: BTreeSet<String> =
		renames.iter().map(|mapping| mapping.to.clone()).collect();
	for target in answers.renames.values() {
		if !claimed_targets.insert(target.clone()) {
			return Err(MigrationError::InvalidHistory(format!(
				"contract `{contract}`: two renames target `{target}`; each added field can \
				 receive at most one renamed source field",
			)));
		}
	}

	let mut questions = Vec::new();
	for removed_field in &removed_fields {
		if renames
			.iter()
			.any(|mapping| mapping.from == removed_field.name)
		{
			continue;
		}
		// An explicit `--rename from:to` selects the target itself, so a
		// developer can correct the same-type pairing the heuristic proposes.
		// Validation above guarantees `to` is an added field of the same type.
		if let Some(to) = answers.renames.get(removed_field.name.as_str()) {
			claimed_targets.insert(to.clone());
			renames.push(pina_abi::RenameMapping {
				from: removed_field.name.clone(),
				to: to.clone(),
			});
			continue;
		}
		// Pair the removal with the first unclaimed addition of the same
		// type: that is the rename this change most plausibly represents.
		// Claimed targets — by recorded or answered renames, by earlier
		// questions, or by earlier removals — never pair twice.
		let candidate = added.iter().find(|added_field| {
			pina_abi::wire_type(&added_field.rust_type)
				== pina_abi::wire_type(&removed_field.rust_type)
				&& !claimed_targets.contains(added_field.name.as_str())
		});
		if dropped.contains(removed_field.name.as_str()) {
			// The developer answered the rename question with an explicit
			// removal: the old data is discarded and the paired new field, if
			// any, starts zeroed.
			if let Some(candidate) = candidate {
				claimed_targets.insert(candidate.name.clone());
				warnings.push(format!(
					"contract `{contract}`: field `{}` is removed by this migration and its \
					 stored data is discarded; `{}` starts zeroed",
					removed_field.name, candidate.name
				));
			} else {
				warnings.push(format!(
					"contract `{contract}`: field `{}` (type `{}`) is removed by this migration \
					 and its stored data is discarded",
					removed_field.name, removed_field.rust_type
				));
			}
			continue;
		}
		let Some(candidate) = candidate else {
			// An unpaired removal discards stored data, so it needs the same
			// explicit acknowledgement as a declined rename. A field whose
			// name reappears with a different type is not removed at all —
			// the mode classifier sends that diff to a manual transition.
			let question = DisambiguationQuestion {
				contract: contract.to_owned(),
				from: removed_field.name.clone(),
				to: String::new(),
				rust_type: removed_field.rust_type.clone(),
			};
			if answers.no_interactive || !prompts.interactive() {
				questions.push(question);
				continue;
			}
			match prompts.prompt_removal(&question) {
				RenameAnswer::Remove => {
					dropped.insert(removed_field.name.clone());
					warnings.push(format!(
						"contract `{contract}`: field `{}` (type `{}`) is removed by this \
						 migration and its stored data is discarded",
						removed_field.name, removed_field.rust_type
					));
				}
				RenameAnswer::Rename | RenameAnswer::Abort => {
					questions.push(question);
				}
			}
			continue;
		};
		// A developer who asked for a manual conversion already owns this
		// field's value, so the pairing question is settled by naming the
		// destination: the stored bytes are the input to their conversion.
		if manual.contains(candidate.name.as_str()) {
			claimed_targets.insert(candidate.name.clone());
			renames.push(pina_abi::RenameMapping {
				from: removed_field.name.clone(),
				to: candidate.name.clone(),
			});
			continue;
		}
		let question = DisambiguationQuestion {
			contract: contract.to_owned(),
			from: removed_field.name.clone(),
			to: candidate.name.clone(),
			rust_type: removed_field.rust_type.clone(),
		};
		// The pairing is claimed either way: an answered rename moves the
		// bytes, and an acknowledged removal or a pending question explains
		// the new field without leaving it free for a later iteration.
		claimed_targets.insert(candidate.name.clone());
		if answers.no_interactive || !prompts.interactive() {
			questions.push(question);
			continue;
		}
		match prompts.prompt_rename(&question) {
			RenameAnswer::Rename => {
				renames.push(pina_abi::RenameMapping {
					from: removed_field.name.clone(),
					to: candidate.name.clone(),
				});
			}
			RenameAnswer::Remove => {
				dropped.insert(removed_field.name.clone());
				warnings.push(format!(
					"contract `{contract}`: field `{}` is removed by this migration and its \
					 stored data is discarded; `{}` starts zeroed",
					removed_field.name, candidate.name
				));
			}
			RenameAnswer::Abort => {
				questions.push(question);
			}
		}
	}

	if !questions.is_empty() {
		return Err(MigrationError::DisambiguationRequired { questions });
	}

	renames.sort();
	Ok(SourceIntent {
		renames,
		dropped,
		manual: manual.clone(),
		// A `--manual` answer this run is as durable as a recorded one: it keeps
		// the developer's body across later refreshes of the same draft.
		force_manual: previous.force_manual || !manual.is_empty(),
	})
}

/// The developer's resolved reading of one schema change.
///
/// Field *pairing* follows these logical names, but every byte offset in a
/// generated transition comes from the stored schema: a renamed field keeps its
/// original name on the wire, and a dropped field keeps occupying its bytes.
#[derive(Clone, Debug, Default)]
pub(super) struct SourceIntent {
	/// Confirmed renames, pairing an original field name with its new one.
	pub(super) renames: Vec<pina_abi::RenameMapping>,
	/// Fields whose stored bytes the developer acknowledged discarding.
	pub(super) dropped: BTreeSet<String>,
	/// Fields whose conversion the developer writes by hand.
	pub(super) manual: BTreeSet<String>,
	/// Whether the developer owns this conversion outright.
	///
	/// Distinct from a non-empty `manual`: a recorded manual transition is a
	/// standing instruction even when it names no field, which is the case when
	/// the change was unprovable (a type change, say) rather than answered. It
	/// is what a draft refresh replays so a developer-authored body survives.
	pub(super) force_manual: bool,
}

/// Prove and plan the byte movement for an automatic transition via `pina_abi`.
///
/// `None` means the change cannot be expressed as synthesized in-place moves
/// plus zero fills (or the developer requested a manual conversion), so the
/// developer owns a manual transition.
pub(super) fn automatic_move_plan(
	stored: &DataSchema,
	intent: &SourceIntent,
	destination: &DataSchema,
	defined_types: &BTreeMap<String, pina_abi::DefinedTypeSchema>,
) -> Option<pina_abi::AutomaticMovePlan> {
	// A manual conversion is developer-owned by definition: the generated bytes
	// for that field would be a guess, so the change is not expressible as
	// copies and zero fills.
	if intent.force_manual || !intent.manual.is_empty() {
		return None;
	}
	pina_abi::plan_automatic_transition(
		stored,
		destination,
		&intent.renames,
		&intent.dropped,
		defined_types,
	)
}

/// The mode one adjacent transition is recorded with.
///
/// Kept as a named entry point so tests can classify a change without
/// generating it. It is exactly the plan's own verdict, which is what keeps a
/// recorded mode from disagreeing with compile-time synthesis.
#[cfg(test)]
pub(super) fn transition_mode(
	stored: &DataSchema,
	intent: &SourceIntent,
	destination: &DataSchema,
) -> TransitionMode {
	if automatic_move_plan(stored, intent, destination, &BTreeMap::new()).is_some() {
		TransitionMode::Automatic
	} else {
		TransitionMode::Manual
	}
}
