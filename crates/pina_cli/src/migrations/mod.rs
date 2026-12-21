//! Migrations CLI: schema diffing, transition generation, publication
//! bookkeeping, and the disambiguation flow that ties them together.

mod cost;
mod diff;
mod ledger;
mod prompt;
mod remedy;
mod scan;
mod storage;
mod transition;

pub mod inspect;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::io::IsTerminal as _;
use std::path::Path;
use std::path::PathBuf;

pub use cost::AccountCostPreview;
pub use cost::InstructionCostPreview;
pub use cost::InstructionLadder;
pub use cost::LadderCost;
pub use cost::MigrationCostPreview;
pub use cost::MostExpensiveTransaction;
pub use cost::StaticCuEstimate;
use diff::SourceIntent;
use diff::resolve_field_changes;
pub use ledger::PublicationAttempt;
pub use ledger::PublicationOptions;
pub use ledger::ReconcileOutput;
pub use ledger::begin_publication;
pub use ledger::begin_publication_attempt;
pub(crate) use ledger::begin_publication_attempt_for_release;
pub use ledger::begin_publication_attempt_with_options;
pub use ledger::discard_unsent_publication;
pub use ledger::finalize_pending_publication;
pub use ledger::finalize_pending_publication_for_target;
use ledger::load_manifest;
use ledger::load_publication_ledger_for_manifest;
pub use ledger::reconcile_publication;
pub use ledger::record_publication;
use ledger::validate_ledger_for_manifest;
use pina_abi::ContractHistory;
use pina_abi::ContractKind;
use pina_abi::MANIFEST_PATH;
use pina_abi::MigrationAuto;
use pina_abi::MigrationManifest;
use pina_abi::MigrationVersionType;
use pina_abi::PUBLICATIONS_PATH;
use pina_abi::PublicationLedger;
use pina_abi::SchemaVersion;
use pina_abi::Transition;
use pina_abi::TransitionMode;
pub use prompt::DisambiguationQuestion;
pub use prompt::MigrationAnswers;
use prompt::PromptIo;
use scan::CurrentContract;
use scan::CurrentOptOut;
use scan::CurrentProgram;
use scan::next_migration_version;
use scan::scan_current_contracts;
use scan::scan_current_contracts_from_parsed;
use scan::validate_program_configuration;
use serde::Serialize;
use storage::acquire_migration_lock;
use storage::write_json_atomic;
use transition::TransitionRequest;
use transition::create_transition;
use transition::refresh_draft_transition_hash;
use transition::supported_stale_ladder;
use transition::verify_transition_files;

use crate::error::IdlError;
use crate::project::Project;
use crate::project::ProjectError;

/// Result of creating or refreshing draft migrations.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateMigrationsOutput {
	pub manifest: PathBuf,
	pub created_contracts: Vec<String>,
	pub advanced_versions: Vec<String>,
	pub updated_drafts: Vec<String>,
	/// Published instruction snapshots whose account list gained appended
	/// optional slots in place. Old clients omit those slots, so the change
	/// needs no new version.
	#[serde(skip_serializing_if = "Vec::is_empty")]
	pub extended_processes: Vec<String>,
	/// Instruction snapshots recorded without an envelope that the source no
	/// longer asks to record (`migrations = false`, or an auto policy that
	/// stopped covering instructions). Nothing on the wire changes.
	#[serde(skip_serializing_if = "Vec::is_empty")]
	pub released_snapshots: Vec<String>,
	pub unchanged_contracts: Vec<String>,
	pub manual_transitions: Vec<PathBuf>,
	/// Data-loss warnings for removals the developer explicitly accepted.
	pub data_warnings: Vec<String>,
	/// Kinds the recorded auto policy covers after this run.
	pub auto: Vec<String>,
	/// The version envelope width recorded after this run.
	pub version_type: MigrationVersionType,
	/// The width this run replaced, when `--version-type` changed it.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub previous_version_type: Option<MigrationVersionType>,
	/// Program ID the unpublished history was bound to before this run moved
	/// it to the current `declare_id!`.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub rebound_from_program_id: Option<String>,
	/// Hand-written transition bodies that no longer match their draft's
	/// layouts, moved aside so the regenerated stub can replace them.
	#[serde(skip_serializing_if = "Vec::is_empty")]
	pub stale_manual_transitions: Vec<PathBuf>,
	/// The history is bound to the shared `pina init` placeholder address.
	#[serde(skip_serializing_if = "std::ops::Not::not")]
	pub placeholder_program_id: bool,
}

/// Current status of one migration-aware wire contract.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationStatus {
	pub identity: String,
	pub kind: String,
	pub rust_name: String,
	/// Whether the contract carries the version envelope. An instruction
	/// recorded by an auto policy without the `migrations` token does not: its
	/// single snapshot only gates wire-breaking changes.
	pub envelope: bool,
	pub current_version: u32,
	pub published: bool,
	pub publication_pending: bool,
	pub schema_sha256: String,
	/// Versions this contract can still consume before its width is exhausted.
	///
	/// Every contract owns an independent history, so this is a per-contract
	/// budget. The width freezes at the first publication, which is why running
	/// out is a planning problem rather than something a later release fixes.
	pub versions_remaining: u32,
}

/// `pina migrations status` output: per-contract state plus the cost preview.
///
/// The `statuses` list keeps the exact `MigrationStatus` shape `check --json`
/// emits, and `costPreview` is the additive pre-deploy cost section.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationStatusReport {
	pub statuses: Vec<MigrationStatus>,
	pub cost_preview: MigrationCostPreview,
}

/// Current version constants required to serialize the latest public IDL.
pub(crate) struct IdlMigrationMetadata {
	pub version_type: MigrationVersionType,
	pub current_versions: BTreeMap<String, u32>,
	/// Every earlier schema of each event, oldest first, keyed like
	/// `current_versions`. Log records emitted before the current version are
	/// decoded with these, so the IDL lists each one as its own event.
	pub historical_events: BTreeMap<String, Vec<pina_abi::DataSchema>>,
	/// Frozen and current defined-type definitions retained by the migration
	/// manifest so historical event versions keep resolving even after an old
	/// `#[pod]` type is removed from current Rust source.
	pub defined_types: BTreeMap<String, pina_abi::DefinedTypeSchema>,
}

/// Errors produced by migration snapshot and compatibility operations.
#[derive(Debug, thiserror::Error)]
pub enum MigrationError {
	#[error(transparent)]
	Project(#[from] ProjectError),

	#[error(transparent)]
	Parse(#[from] IdlError),

	#[error("Could not read migration file {path}: {source}")]
	Read {
		path: PathBuf,
		source: std::io::Error,
	},

	#[error("Could not decode migration file {path}: {reason}")]
	InvalidDocument { path: PathBuf, reason: String },

	#[error("Could not serialize migration file {path}: {source}")]
	SerializeJson {
		path: PathBuf,
		source: serde_json::Error,
	},

	#[error("Could not create migration directory {path}: {source}")]
	CreateDirectory {
		path: PathBuf,
		source: std::io::Error,
	},

	#[error("Could not write migration file {path}: {source}")]
	Write {
		path: PathBuf,
		source: std::io::Error,
	},

	#[error("Invalid migration history: {0}")]
	InvalidHistory(String),

	#[error(
		"These contracts would enter the migration version envelope while their contract kind is \
		 already published: {contracts}. For a contract that was itself published, every byte \
		 after the discriminator shifts, so regenerate clients and update fixtures and \
		 hand-written decoders. For a new contract, or one whose discriminator changed, nothing \
		 live shifts, but existing decoders of that kind must expect the envelope. Re-run with \
		 `--envelope-ack` to record the change."
	)]
	EnvelopeAcknowledgementRequired { contracts: String },

	#[error(
		"Migration history belongs to program {found}, but current source declares {expected}. If \
		 this history was never deployed, run `pina migrations create` to rebind it to the \
		 declared program; published history cannot move to a new program ID, so restore the \
		 original `declare_id!` instead"
	)]
	ProgramIdentityChanged { expected: String, found: String },

	#[error(
		"Migration version encoding is frozen as {recorded} because a deployment published it, \
		 so it cannot become {requested}"
	)]
	VersionTypeFrozen { recorded: String, requested: String },

	#[error(
		"{kind} `{name}` ({identity}) is recorded in the migration manifest but is no longer \
		 migration-aware. Removing an envelope is a wire-format change that `pina migrations \
		 create` must record deliberately; restore its migration coverage (a `migrations` token \
		 or an auto policy covering its kind, set with `pina migrations create --auto`) or \
		 retire the contract deliberately."
	)]
	EnvelopeRemoval {
		kind: String,
		name: String,
		identity: String,
	},

	#[error(
		"Instruction `{name}` ({identity}) is published without a version envelope, so it cannot \
		 gain one: every existing client sends its payload with no version byte. Declare a new \
		 discriminator for the migration-aware instruction."
	)]
	EnvelopeAddition { name: String, identity: String },

	#[error(
		"Instruction `{name}` ({identity}) is published without a version envelope, so its \
		 payload cannot change: no byte tells the program which layout a client sent. Declare a \
		 new discriminator for the new payload, or restore the published fields."
	)]
	PublishedPayloadChanged { name: String, identity: String },

	#[error(
		"Instruction `{name}` ({identity}) no longer asks to be recorded, but the migration \
		 manifest still holds its snapshot. Run `pina migrations create` to release it."
	)]
	StaleSnapshot { name: String, identity: String },

	#[error(
		"Instruction process `{name}` changed incompatibly under discriminator `{identity}`: \
		 {reason}. Pina currently preserves an unchanged positional prefix and permits only newly \
		 appended optional accounts. Use a new instruction discriminator for this process change."
	)]
	ProcessChanged {
		name: String,
		identity: String,
		reason: String,
	},

	#[error(
		"Migration-aware {kind} `{name}` has no checked-in snapshot. Run `pina migrations create`."
	)]
	MissingSnapshot { kind: String, name: String },

	#[error(
		"Migration-aware {kind} `{name}` differs from version {version}. Its data schema or \
		 instruction process ABI changed. Run `pina migrations create` and review the transition."
	)]
	SchemaDrift {
		kind: String,
		name: String,
		version: u32,
	},

	#[error(
		"Migration implementation {path} differs from the recorded hash for {kind} `{name}` \
		 version {version}. Run `pina migrations create` and review the transition."
	)]
	TransitionDrift {
		kind: String,
		name: String,
		version: u32,
		path: PathBuf,
	},

	#[error(
		"Historical {kind} contract `{name}` ({identity}) is no longer present in source. \
		 Published decoders and account migrations cannot be silently removed. Restore it or \
		 perform an explicitly reviewed retirement."
	)]
	ContractRemoved {
		kind: String,
		name: String,
		identity: String,
	},

	#[error(
		"Configured {version_type} migration versions are exhausted for `{identity}`. Versions \
		 are counted per contract, so this is the ceiling for this one contract, not for the \
		 program. The width is program-wide and freezes at the first publication, so it cannot be \
		 widened now: adopt a successor contract with a new discriminator and a fresh version-0 \
		 history, and add a bridge instruction that reads the exhausted account through the \
		 current loaders and writes the successor. Account history cannot be pruned, because a \
		 program cannot enumerate its own accounts without an external completeness proof."
	)]
	VersionExhausted {
		version_type: String,
		identity: String,
	},

	#[error(
		"Frozen migration implementation {path} changed after publication became possible. Add a \
		 repair migration instead of rewriting possibly-live history."
	)]
	FrozenImplementationChanged { path: PathBuf },

	#[error(
		"Manual migration {path} is unfinished. Replace the `TODO(pina-manual-migration)` body \
		 and run `pina migrations create`."
	)]
	ManualTransitionIncomplete { path: PathBuf },

	#[error("Migration transition file is missing: {path}")]
	MissingTransition { path: PathBuf },

	#[error("Multiple migration-aware source contracts resolve to `{identity}`")]
	DuplicateIdentity { identity: String },

	#[error("Migration path is a symbolic link or reparse point: {path}")]
	UnsafePath { path: PathBuf },

	#[error("Could not lock migration history {path}: {source}")]
	Lock {
		path: PathBuf,
		source: std::io::Error,
	},

	#[error("Deployment program ID {deployed} does not match migration history {manifest}")]
	PublicationProgramMismatch { deployed: String, manifest: String },

	#[error("Deployed artifact changed before its migration publication was recorded: {path}")]
	PublicationArtifactChanged { path: PathBuf },

	#[error(
		"Another deployment may already be live for {program_id} on {cluster}. Restore its exact \
		 inputs and rerun `pina deploy` before starting a different deployment."
	)]
	PublicationPending { program_id: String, cluster: String },

	#[error("No matching pending deployment exists to complete its publication receipt")]
	MissingPendingPublication,

	#[error("{}", DisambiguationQuestion::render_all(questions))]
	DisambiguationRequired {
		questions: Vec<DisambiguationQuestion>,
	},
}

/// Create the initial ABI database or refresh its latest draft versions.
///
/// An unfrozen latest version is mutable. A published or pending latest
/// version is immutable and a source change appends one adjacent version.
/// Rebuild the developer's recorded intent for the version a transition sits on.
///
/// A recorded manual transition has no automatic proof, so its recorded renames
/// name exactly the fields whose bytes the developer converts by hand. Deriving
/// the manual set from `mode` and `renames` keeps repeated `create` runs stable
/// without a second copy of the same fact in the manifest.
fn recorded_intent(transition: Option<&Transition>) -> SourceIntent {
	let Some(transition) = transition else {
		return SourceIntent::default();
	};
	// Only a manual transition's renames name hand-written conversions. An
	// automatic transition's renames are ordinary byte moves, so populating
	// `manual` from them would turn every rename into a manual draft.
	let manual = match transition.mode {
		TransitionMode::Manual => {
			transition
				.renames
				.iter()
				.map(|mapping| mapping.to.clone())
				.collect()
		}
		TransitionMode::Automatic => BTreeSet::new(),
	};
	SourceIntent {
		renames: transition.renames.clone(),
		dropped: BTreeSet::new(),
		manual,
		// A recorded manual transition keeps the developer's body regardless of
		// what the current diff would otherwise prove, so a refreshed draft
		// cannot silently replace it with generated bytes.
		force_manual: transition.mode == TransitionMode::Manual,
	}
}

/// Program ID recorded by the project's migration manifest, when one exists
/// and can be decoded.
pub(crate) fn recorded_program_id(program_dir: &Path) -> Option<String> {
	load_manifest(&program_dir.join(MANIFEST_PATH))
		.ok()
		.flatten()
		.map(|manifest| manifest.program_id)
}

/// Whether `ledger` contains any freezing publication receipt or freezing
/// pending deployment.
fn has_freezing_publication(ledger: &PublicationLedger) -> bool {
	!ledger.frozen.is_empty()
		|| ledger
			.pending
			.as_ref()
			.is_some_and(|pending| pending.freezes)
}

/// Apply a `--version-type` request, returning the width it replaced.
///
/// The width sizes every enveloped contract's version field, so it may change
/// only while nothing is published: before then every history is a single
/// draft that simply re-expands with the new width.
fn change_version_type(
	manifest: &mut MigrationManifest,
	ledger: &PublicationLedger,
	requested: Option<MigrationVersionType>,
) -> Result<Option<MigrationVersionType>, MigrationError> {
	let Some(requested) = requested.filter(|requested| *requested != manifest.version_type) else {
		return Ok(None);
	};
	if has_freezing_publication(ledger) {
		return Err(MigrationError::VersionTypeFrozen {
			recorded: manifest.version_type.to_string(),
			requested: requested.to_string(),
		});
	}
	Ok(Some(std::mem::replace(
		&mut manifest.version_type,
		requested,
	)))
}

/// Move a never-published history to the program ID the source now declares.
///
/// Returns the previous program ID when the manifest was rebound.
fn rebind_unpublished_history(
	manifest: &mut MigrationManifest,
	ledger: &PublicationLedger,
	current: &CurrentProgram,
) -> Option<String> {
	let unpublished = ledger.receipts.is_empty()
		&& ledger.pending.is_none()
		&& manifest
			.contracts
			.values()
			.all(|history| history.versions.len() <= 1);
	if !unpublished || manifest.program_id == current.program_id {
		return None;
	}
	Some(std::mem::replace(
		&mut manifest.program_id,
		current.program_id.clone(),
	))
}

pub fn create_migrations(start: &Path) -> Result<CreateMigrationsOutput, MigrationError> {
	create_migrations_with_answers(start, &MigrationAnswers::default())
}

/// [`create_migrations`] with explicit disambiguation answers.
pub fn create_migrations_with_answers(
	start: &Path,
	answers: &MigrationAnswers,
) -> Result<CreateMigrationsOutput, MigrationError> {
	let project = Project::discover(start)?;
	let _lock = acquire_migration_lock(&project.program_dir)?;
	// Attach the process terminal once: with a tty the disambiguation
	// questions below can be answered inline, and a piped stdin simply makes
	// the prompts report themselves unavailable.
	let stdin = std::io::stdin();
	let stdout = std::io::stdout();
	let interactive = stdin.is_terminal();
	let mut stdin_lock = stdin.lock();
	let mut stdout_lock = stdout.lock();
	let mut prompts = PromptIo::new(&mut stdin_lock, &mut stdout_lock, interactive);
	// The manifest is the only home of the policy: `--auto` and
	// `--version-type` change it, and every reader (macros, build, IDL) trusts
	// what it records. Without a manifest the policy starts empty with `u8`
	// versions.
	let manifest_path = project.program_dir.join(MANIFEST_PATH);
	let publication_path = project.program_dir.join(PUBLICATIONS_PATH);
	let recorded = load_manifest(&manifest_path)?;
	let auto = answers.auto.clone().unwrap_or_else(|| {
		recorded
			.as_ref()
			.map_or_else(MigrationAuto::none, |manifest| manifest.auto.clone())
	});
	let current = scan_current_contracts(&project, &auto)?;
	let mut manifest = recorded.unwrap_or_else(|| {
		MigrationManifest::new(
			current.program_id.clone(),
			answers.version_type.unwrap_or_default(),
		)
	});
	reject_opt_outs(&manifest, &current.opt_outs)?;
	let ledger = load_publication_ledger_for_manifest(&publication_path, &manifest)?;
	// A history nothing was ever deployed from belongs to no program yet, so a
	// new identity (for example from `pina keys new`) simply rebinds it. Once a
	// receipt or pending deployment exists the identity is part of the
	// published record and the mismatch below stays a hard error.
	let rebound_from_program_id = rebind_unpublished_history(&mut manifest, &ledger, &current);
	validate_program_configuration(&current.program_id, &manifest)?;
	validate_ledger_for_manifest(&ledger, &manifest)?;
	let previous_version_type = change_version_type(&mut manifest, &ledger, answers.version_type)?;
	let version_type = manifest.version_type;
	let frozen_defined = reject_frozen_defined_type_mutation(&manifest, &ledger, &current, &auto)?;
	let recorded_defined_types = manifest.defined_types.clone();
	let mut effective_defined_types = recorded_defined_types.clone();
	for (name, schema) in &current.defined_types {
		if !frozen_defined.contains(name.as_str()) {
			effective_defined_types.insert(name.clone(), schema.clone());
		}
	}

	let mut output = CreateMigrationsOutput {
		manifest: manifest_path.clone(),
		rebound_from_program_id,
		previous_version_type,
		placeholder_program_id: current.program_id == crate::init::PLACEHOLDER_PROGRAM_ID,
		..CreateMigrationsOutput::default()
	};
	let mut seen = BTreeMap::new();

	// Opting a contract into the version envelope inserts a byte after its
	// discriminator, shifting every byte that follows. When the contract was
	// already published, that reaches every generated client, fixture, and
	// hand-written decoder for it, so the command must say so and require an
	// explicit acknowledgement instead of recording the change quietly.
	if !answers.envelope_ack {
		let newly_enveloped = first_time_envelopes(&current.contracts, &manifest, &ledger);
		if !newly_enveloped.is_empty() {
			return Err(MigrationError::EnvelopeAcknowledgementRequired {
				contracts: newly_enveloped.join(", "),
			});
		}
	}

	for source in current.contracts {
		let key = source.identity.key();
		seen.insert(
			key.clone(),
			(source.identity.kind, source.rust_name.clone()),
		);
		let Some(history) = manifest.contracts.get_mut(&key) else {
			manifest.contracts.insert(
				key.clone(),
				ContractHistory {
					identity: source.identity,
					rust_name: source.rust_name,
					envelope: source.envelope,
					versions: vec![SchemaVersion {
						schema: source.schema,
						process: source.process,
						transition: None,
					}],
				},
			);
			output.created_contracts.push(key);
			continue;
		};
		history.rust_name.clone_from(&source.rust_name);
		if history.envelope != source.envelope {
			change_envelope(&ledger, &key, history, source, &mut output)?;
			continue;
		}
		if !history.is_migrated() {
			record_unmigrated(
				manifest.version_type,
				&ledger,
				&key,
				history,
				source,
				&current.defined_types,
				&recorded_defined_types,
				&mut output,
			)?;
			continue;
		}
		let latest = history
			.current()
			.expect("decoded migration histories always contain a current version");
		// `--manual <field>` must turn an unchanged automatic draft into a
		// hand-written one; otherwise the answer would be silently dropped.
		let converts_to_manual = !answers.manual.is_empty()
			&& latest
				.transition
				.as_ref()
				.is_some_and(|transition| transition.mode == TransitionMode::Automatic)
			&& !ledger.version_is_frozen(&key, history.current_version().unwrap_or(0))
			&& source
				.schema
				.fields
				.iter()
				.any(|field| answers.manual.contains(&field.name));
		if source.matches_wire_with_defined(latest, &current.defined_types, &recorded_defined_types)
			&& !converts_to_manual
		{
			refresh_draft_transition_hash(&project, &ledger, &key, history, &mut output)?;
			output.unchanged_contracts.push(key);
			continue;
		}

		let latest_version = history
			.current_version()
			.expect("decoded migration histories always contain a current version");
		let same_schema_wire = latest.schema.sha256_with_defined(&recorded_defined_types)
			== source.schema.sha256_with_defined(&current.defined_types);
		if ledger.version_is_frozen(&key, latest_version) {
			if same_schema_wire {
				extend_published_process(&key, history, source, &mut output)?;
				continue;
			}
			let next = next_migration_version(&key, latest_version, manifest.version_type)?;
			// The frozen version's recorded transition describes the hop
			// that produced it, not this new adjacent one. Its renames
			// are already baked into the stored schema, and replaying its
			// manual mode here would brand every hop after a hand-written
			// transition manual forever.
			let intent = resolve_field_changes(
				&key,
				&latest.schema,
				&source.schema,
				&SourceIntent::default(),
				answers,
				&mut output.data_warnings,
				&mut prompts,
			)?;
			let stale_ladder = supported_stale_ladder(history, next);
			let transition = create_transition(
				&project,
				TransitionRequest {
					identity: &history.identity,
					rust_name: &history.rust_name,
					source: latest,
					source_version: latest_version,
					stale_ladder: &stale_ladder,
					intent,
					destination_version: next,
					destination: &source.schema,
					destination_process: source.process.as_ref(),
					preserve_manual: false,
					version_type,
					defined_types: &effective_defined_types,
				},
				&mut output,
			)?;
			history.versions.push(SchemaVersion {
				schema: source.schema,
				process: source.process,
				transition: Some(transition),
			});
			output.advanced_versions.push(format!("{key}@{next}"));
		} else {
			let replacement = if latest_version == 0 {
				SchemaVersion {
					schema: source.schema,
					process: source.process,
					transition: None,
				}
			} else {
				let previous = history
					.version(latest_version - 1)
					.expect("decoded histories contain every adjacent prior version");
				// The draft's own transition carries the disambiguation
				// answers recorded when it was created; reusing them
				// keeps repeated `create` runs over the draft stable
				// instead of re-asking settled questions.
				let previous_intent = recorded_intent(latest.transition.as_ref());
				let intent = resolve_field_changes(
					&key,
					&previous.schema,
					&source.schema,
					&previous_intent,
					answers,
					&mut output.data_warnings,
					&mut prompts,
				)?;
				let stale_ladder = supported_stale_ladder(history, latest_version);
				let transition = create_transition(
					&project,
					TransitionRequest {
						identity: &history.identity,
						rust_name: &history.rust_name,
						source: previous,
						source_version: latest_version - 1,
						stale_ladder: &stale_ladder,
						intent,
						destination_version: latest_version,
						destination: &source.schema,
						destination_process: source.process.as_ref(),
						// A hand-written body is only valid for the byte
						// layouts it was written against. A process-only
						// change keeps it; any change to the destination
						// schema or to the recorded intent regenerates it.
						preserve_manual: same_schema_wire,
						version_type,
						defined_types: &effective_defined_types,
					},
					&mut output,
				)?;
				SchemaVersion {
					schema: source.schema,
					process: source.process,
					transition: Some(transition),
				}
			};
			let index = latest_version as usize;
			history.versions[index] = replacement;
			output
				.updated_drafts
				.push(format!("{key}@{latest_version}"));
		}
	}

	// A contract the source no longer declares is removed history, except an
	// instruction snapshot the source explicitly stopped recording: it carries
	// no envelope, so releasing it changes nothing on the wire.
	let dropped = auto.removed_since(&manifest.auto);
	let mut released = Vec::new();
	for (key, history) in &manifest.contracts {
		if seen.contains_key(key) {
			continue;
		}
		if snapshot_released(history, &auto, &current.opt_outs) {
			released.push(key.clone());
			continue;
		}
		if dropped.contains(&history.identity.kind) {
			return Err(envelope_removal(history));
		}
		return Err(MigrationError::ContractRemoved {
			kind: history.identity.kind.to_string(),
			name: history.rust_name.clone(),
			identity: key.clone(),
		});
	}
	for key in released {
		manifest.contracts.remove(&key);
		output.released_snapshots.push(key);
	}

	let mut referenced_defined = BTreeSet::new();
	for wire in manifest
		.contracts
		.values()
		.flat_map(|history| &history.versions)
		.flat_map(|version| &version.schema.fields)
		.filter_map(|field| pina_abi::WireType::parse(&field.rust_type).ok())
	{
		let mut names = BTreeSet::new();
		wire.collect_defined_type_refs_transitive(&effective_defined_types, &mut names);
		referenced_defined.extend(names.into_iter().map(str::to_owned));
	}
	manifest.defined_types = effective_defined_types
		.into_iter()
		.filter(|(name, _)| referenced_defined.contains(name))
		.collect();

	manifest.auto = auto;
	manifest
		.validate()
		.map_err(MigrationError::InvalidHistory)?;
	ledger::validate_frozen_contracts_in_manifest(&ledger, &manifest)?;
	write_json_atomic(&manifest_path, &manifest)?;
	write_json_atomic(&publication_path, &ledger)?;
	output.auto = manifest
		.auto
		.iter()
		.map(|kind| kind.config_name().to_owned())
		.collect();
	output.version_type = manifest.version_type;
	Ok(output)
}

/// Fail closed before writing any transition files when a `#[pod]` enum or
/// struct referenced by a frozen published version is edited in place.
fn reject_frozen_defined_type_mutation(
	manifest: &MigrationManifest,
	ledger: &PublicationLedger,
	current: &CurrentProgram,
	auto: &MigrationAuto,
) -> Result<BTreeSet<String>, MigrationError> {
	let current_keys: BTreeSet<String> = current
		.contracts
		.iter()
		.map(|contract| contract.identity.key())
		.collect();
	let mut frozen_defined = BTreeSet::new();
	for (key, history) in &manifest.contracts {
		if !current_keys.contains(key) && snapshot_released(history, auto, &current.opt_outs) {
			continue;
		}
		for (index, version) in history.versions.iter().enumerate() {
			if !ledger.version_is_frozen(key, index as u32) {
				continue;
			}
			for wire in version
				.schema
				.fields
				.iter()
				.filter_map(|field| pina_abi::WireType::parse(&field.rust_type).ok())
			{
				wire.collect_defined_type_refs_transitive(
					&manifest.defined_types,
					&mut frozen_defined,
				);
			}
		}
	}
	for name in &frozen_defined {
		if let (Some(recorded), Some(updated)) = (
			manifest.defined_types.get(*name),
			current.all_defined_types.get(*name),
		) && !defined_type_same_wire(recorded, updated)
		{
			return Err(MigrationError::InvalidHistory(format!(
				"defined type `{name}` is referenced by a published contract version and cannot \
				 be modified in place; keep `{name}` unchanged and introduce a new `#[pod]` type \
				 (for example `{name}V2`) for the updated layout"
			)));
		}
	}
	Ok(frozen_defined.into_iter().map(str::to_owned).collect())
}

pub(crate) fn defined_type_same_wire(
	recorded: &pina_abi::DefinedTypeSchema,
	updated: &pina_abi::DefinedTypeSchema,
) -> bool {
	match (recorded, updated) {
		(
			pina_abi::DefinedTypeSchema::Enum {
				repr: recorded_repr,
				variants: recorded_variants,
			},
			pina_abi::DefinedTypeSchema::Enum {
				repr: updated_repr,
				variants: updated_variants,
			},
		) => recorded_repr == updated_repr && recorded_variants == updated_variants,
		(
			pina_abi::DefinedTypeSchema::Struct {
				fields: recorded_fields,
			},
			pina_abi::DefinedTypeSchema::Struct {
				fields: updated_fields,
			},
		) => {
			recorded_fields.len() == updated_fields.len()
				&& recorded_fields.iter().zip(updated_fields).all(|(a, b)| {
					a.name == b.name
						&& pina_abi::WireType::parse(&a.rust_type).ok()
							== pina_abi::WireType::parse(&b.rust_type).ok()
				})
		}
		_ => false,
	}
}

/// Move a contract between the enveloped and snapshot-only framings.
///
/// Only an instruction can change framing, and only while nothing is
/// published: once live, existing clients send exactly the bytes they were
/// generated with, so neither adding nor removing the version byte can be
/// reconciled under the same discriminator.
fn change_envelope(
	ledger: &PublicationLedger,
	key: &str,
	history: &mut ContractHistory,
	source: CurrentContract,
	output: &mut CreateMigrationsOutput,
) -> Result<(), MigrationError> {
	if ledger.version_is_frozen(key, 0) {
		return Err(if history.envelope {
			envelope_removal(history)
		} else {
			MigrationError::EnvelopeAddition {
				name: history.rust_name.clone(),
				identity: key.to_owned(),
			}
		});
	}
	// Unpublished history holds a single draft version, so the new framing
	// starts a fresh baseline.
	history.envelope = source.envelope;
	history.versions = vec![SchemaVersion {
		schema: source.schema,
		process: source.process,
		transition: None,
	}];
	output.updated_drafts.push(format!("{key}@0"));
	Ok(())
}

/// Record a change to a history that carries no transitions.
///
/// An event is decoded with the schema of the version that emitted it, so a
/// published event gains a new version with nothing to convert. An instruction
/// recorded without an envelope has a single snapshot: a draft is replaced,
/// and a published one may only append optional accounts.
#[allow(clippy::too_many_arguments)]
fn record_unmigrated(
	version_type: MigrationVersionType,
	ledger: &PublicationLedger,
	key: &str,
	history: &mut ContractHistory,
	source: CurrentContract,
	current_defined: &BTreeMap<String, pina_abi::DefinedTypeSchema>,
	recorded_defined: &BTreeMap<String, pina_abi::DefinedTypeSchema>,
	output: &mut CreateMigrationsOutput,
) -> Result<(), MigrationError> {
	let latest_version = history
		.current_version()
		.expect("decoded migration histories always contain a current version");
	let latest = &history.versions[latest_version as usize];
	if source.matches_wire_with_defined(latest, current_defined, recorded_defined) {
		output.unchanged_contracts.push(key.to_owned());
		return Ok(());
	}
	if !ledger.version_is_frozen(key, latest_version) {
		history.versions[latest_version as usize] = SchemaVersion {
			schema: source.schema,
			process: source.process,
			transition: None,
		};
		output
			.updated_drafts
			.push(format!("{key}@{latest_version}"));
		return Ok(());
	}
	if history.identity.kind == ContractKind::Event {
		let next = next_migration_version(key, latest_version, version_type)?;
		history.versions.push(SchemaVersion {
			schema: source.schema,
			process: None,
			transition: None,
		});
		output.advanced_versions.push(format!("{key}@{next}"));
		return Ok(());
	}
	if latest.schema.sha256_with_defined(recorded_defined)
		!= source.schema.sha256_with_defined(current_defined)
	{
		return Err(MigrationError::PublishedPayloadChanged {
			name: history.rust_name.clone(),
			identity: key.to_owned(),
		});
	}
	extend_published_process(key, history, source, output)
}

/// Append optional accounts to a published instruction's current version.
///
/// A request built for the shorter list still parses: the accounts parser
/// reads a missing trailing optional slot as absent. The published payload is
/// unchanged, so no version is consumed and no transition is written; any
/// other account-list change fails closed.
fn extend_published_process(
	key: &str,
	history: &mut ContractHistory,
	source: CurrentContract,
	output: &mut CreateMigrationsOutput,
) -> Result<(), MigrationError> {
	let latest_version = history
		.current_version()
		.expect("decoded migration histories always contain a current version");
	let latest = &mut history.versions[latest_version as usize];
	transition::process_transition(
		&history.identity,
		&history.rust_name,
		latest.process.as_ref(),
		source.process.as_ref(),
	)?;
	latest.process = source.process;
	output
		.extended_processes
		.push(format!("{key}@{latest_version}"));
	Ok(())
}

/// Whether an unseen history is an instruction snapshot the source released.
///
/// A snapshot without an envelope is released when its declaration opts out
/// with `migrations = false` or the auto policy stops covering instructions.
/// An enveloped contract is never released this way: dropping its envelope
/// is a wire-format change.
fn snapshot_released(
	history: &ContractHistory,
	auto: &MigrationAuto,
	opt_outs: &[CurrentOptOut],
) -> bool {
	!history.envelope
		&& (!auto.contains(ContractKind::Instruction)
			|| opt_outs.iter().any(|opt_out| {
				opt_out.kind == ContractKind::Instruction && opt_out.rust_name == history.rust_name
			}))
}

/// Return the contracts this run envelopes for the first time on a program
/// that already has published deployments.
///
/// Ledger validation guarantees every published contract is also in the
/// manifest, so "published but missing" cannot happen. The reachable case is a
/// program that is already live where the auto policy widens — accounts
/// only today, accounts and events tomorrow — so contracts that carried no
/// envelope gain one. Their wire format changes even though nothing was
/// removed: every byte after the discriminator shifts, and every generated
/// client and hand-written decoder for that contract sees it.
///
/// A program with no receipts at all has nothing live to break, so a
/// first-time envelope there is free.
fn first_time_envelopes(
	contracts: &[CurrentContract],
	manifest: &MigrationManifest,
	ledger: &PublicationLedger,
) -> Vec<String> {
	if !has_freezing_publication(ledger) {
		return Vec::new();
	}
	let mut names = Vec::new();
	for source in contracts {
		let key = source.identity.key();
		// A snapshot without an envelope adds no byte to the wire.
		if !source.envelope || manifest.contracts.contains_key(&key) {
			continue;
		}
		names.push(format!("{} ({})", source.rust_name, key));
	}
	names
}

/// Reject an explicit `migrations = false` on a contract recorded with an
/// envelope.
fn reject_opt_outs(
	manifest: &MigrationManifest,
	opt_outs: &[CurrentOptOut],
) -> Result<(), MigrationError> {
	for opt_out in opt_outs {
		let Ok(history) = manifest.contract_for_source(opt_out.kind, &opt_out.rust_name) else {
			continue;
		};
		if history.envelope {
			return Err(envelope_removal(history));
		}
	}
	Ok(())
}

fn envelope_removal(history: &ContractHistory) -> MigrationError {
	MigrationError::EnvelopeRemoval {
		kind: history.identity.kind.to_string(),
		name: history.rust_name.clone(),
		identity: history.identity.key(),
	}
}

/// Verify source, snapshots, process contracts, and frozen transition code.
pub fn check_migrations(start: &Path) -> Result<Vec<MigrationStatus>, MigrationError> {
	let project = Project::discover(start)?;
	check_project_migrations(&project)
}

pub(crate) fn check_project_migrations(
	project: &Project,
) -> Result<Vec<MigrationStatus>, MigrationError> {
	Ok(check_project_migrations_with_manifest(project)?.0)
}

pub(super) fn check_project_migrations_using_manifest(
	project: &Project,
	manifest: Option<MigrationManifest>,
) -> Result<(Vec<MigrationStatus>, Option<MigrationManifest>), MigrationError> {
	// Verification follows the recorded policy because that is what macros
	// expanded against; without a manifest there is no policy at all.
	let auto = manifest
		.as_ref()
		.map_or_else(MigrationAuto::none, |manifest| manifest.auto.clone());
	let current = scan_current_contracts(project, &auto)?;
	check_program_migrations_with_manifest(&project.program_dir, manifest, current)
}

/// [`check_project_migrations`] keeping the validated manifest for the cost
/// preview, so a status report does not load and validate history twice.
fn check_project_migrations_with_manifest(
	project: &Project,
) -> Result<(Vec<MigrationStatus>, Option<MigrationManifest>), MigrationError> {
	let manifest = load_program_manifest(&project.program_dir)?;
	check_project_migrations_using_manifest(project, manifest)
}

#[inline(never)]
fn check_program_migrations_with_manifest(
	program_dir: &Path,
	manifest: Option<MigrationManifest>,
	current: CurrentProgram,
) -> Result<(Vec<MigrationStatus>, Option<MigrationManifest>), MigrationError> {
	if current.contracts.is_empty() && manifest.is_none() {
		return Ok((Vec::new(), None));
	}
	let manifest = manifest.ok_or_else(|| {
		let first = &current.contracts[0];
		MigrationError::MissingSnapshot {
			kind: first.identity.kind.to_string(),
			name: first.rust_name.clone(),
		}
	})?;
	let auto = manifest.auto.clone();
	reject_opt_outs(&manifest, &current.opt_outs)?;
	let publication_path = program_dir.join(PUBLICATIONS_PATH);
	let ledger = load_publication_ledger_for_manifest(&publication_path, &manifest)?;
	validate_program_configuration(&current.program_id, &manifest)?;
	manifest
		.validate()
		.map_err(MigrationError::InvalidHistory)?;
	validate_ledger_for_manifest(&ledger, &manifest)?;
	reject_frozen_defined_type_mutation(&manifest, &ledger, &current, &auto)?;

	let mut seen = BTreeMap::new();
	let mut statuses = Vec::new();
	for source in current.contracts {
		let key = source.identity.key();
		seen.insert(
			key.clone(),
			(source.identity.kind, source.rust_name.clone()),
		);
		let history = manifest.contracts.get(&key).ok_or_else(|| {
			MigrationError::MissingSnapshot {
				kind: source.identity.kind.to_string(),
				name: source.rust_name.clone(),
			}
		})?;
		let latest = history
			.current()
			.expect("validated migration histories always contain a current version");
		let latest_version = history.current_version().unwrap_or_else(|| {
			panic!("validated migration histories always contain a current version")
		});
		if history.envelope && !source.envelope {
			return Err(envelope_removal(history));
		}
		if !source.matches_wire_with_defined(
			latest,
			&current.defined_types,
			&manifest.defined_types,
		) || history.envelope != source.envelope
		{
			return Err(MigrationError::SchemaDrift {
				kind: source.identity.kind.to_string(),
				name: source.rust_name,
				version: latest_version,
			});
		}
		verify_transition_files(program_dir, &ledger, &key, history)?;
		statuses.push(MigrationStatus {
			identity: key.clone(),
			kind: source.identity.kind.to_string(),
			rust_name: source.rust_name,
			envelope: history.envelope,
			current_version: latest_version,
			published: ledger.ever_published(&key, latest_version),
			publication_pending: ledger.pending.as_ref().is_some_and(|pending| {
				pending
					.versions
					.get(&key)
					.is_some_and(|published| latest_version <= *published)
			}),
			schema_sha256: latest.schema_sha256_with_defined(&manifest.defined_types),
			// A snapshot without an envelope never consumes a version.
			versions_remaining: if history.envelope {
				manifest
					.version_type
					.max_version()
					.saturating_sub(latest_version)
			} else {
				0
			},
		});
	}
	for (key, history) in &manifest.contracts {
		if seen.contains_key(key) {
			continue;
		}
		if snapshot_released(history, &auto, &current.opt_outs) {
			return Err(MigrationError::StaleSnapshot {
				name: history.rust_name.clone(),
				identity: key.clone(),
			});
		}
		return Err(MigrationError::ContractRemoved {
			kind: history.identity.kind.to_string(),
			name: history.rust_name.clone(),
			identity: key.clone(),
		});
	}
	Ok((statuses, Some(manifest)))
}

/// Return migration status after applying every build-time compatibility check.
pub fn migration_status(start: &Path) -> Result<Vec<MigrationStatus>, MigrationError> {
	check_migrations(start)
}

/// Return migration status plus the pre-deploy cost preview.
///
/// The preview derives from the same validated history and, when the compiled
/// SBF artifact exists, from `pina profile`'s static per-function estimates.
/// A missing or unparsable artifact turns every CU figure into an explicit
/// `unavailable` reason rather than a zero.
pub fn migration_status_report(start: &Path) -> Result<MigrationStatusReport, MigrationError> {
	let project = Project::discover(start)?;
	let (statuses, manifest) = check_project_migrations_with_manifest(&project)?;
	let source = cost::load_profile_source(&project, manifest.as_ref());
	let slot_map = manifest.as_ref().and_then(|manifest| {
		crate::parse::parse_program_with_sources(&project.program_dir, None, &manifest.auto)
			.ok()
			.map(|(program, files)| {
				let syn_files: Vec<&syn::File> = files.iter().map(|rf| &rf.file).collect();
				cost::SlotAccountMap::from_program_and_sources(&program, &syn_files)
			})
	});
	let cost_preview =
		cost::build_cost_preview_with_slots(manifest.as_ref(), &source, slot_map.as_ref());

	Ok(MigrationStatusReport {
		statuses,
		cost_preview,
	})
}

/// Load a program's checked-in migration manifest, if present.
pub(crate) fn load_program_manifest(
	program_dir: &Path,
) -> Result<Option<MigrationManifest>, MigrationError> {
	load_manifest(&program_dir.join(MANIFEST_PATH))
}

/// Read the recorded auto policy without running compatibility checks.
///
/// IDL extraction needs the policy before it can assemble the IR, and the full
/// migration check runs afterwards. An unreadable or invalid manifest returns
/// no policy here; the check that follows reports the real failure.
pub(crate) fn manifest_auto_policy(program_dir: &Path) -> MigrationAuto {
	load_program_manifest(program_dir)
		.ok()
		.flatten()
		.map_or_else(MigrationAuto::none, |manifest| manifest.auto)
}

/// The checked-in manifest's version-envelope width, read as tolerantly as
/// [`manifest_auto_policy`]: callers use it only to present account bytes.
pub(crate) fn manifest_version_type(program_dir: &Path) -> Option<MigrationVersionType> {
	load_program_manifest(program_dir)
		.ok()
		.flatten()
		.map(|manifest| manifest.version_type)
}

fn build_idl_migration_metadata(
	statuses: Vec<MigrationStatus>,
	manifest: Option<MigrationManifest>,
) -> Option<IdlMigrationMetadata> {
	let manifest = manifest.filter(|_| !statuses.is_empty())?;

	Some(IdlMigrationMetadata {
		version_type: manifest.version_type,
		current_versions: statuses
			.into_iter()
			.map(|status| (status.identity, status.current_version))
			.collect(),
		historical_events: manifest
			.contracts
			.into_iter()
			.filter(|(_, history)| history.identity.kind == ContractKind::Event)
			.map(|(key, mut history)| {
				history.versions.pop();
				let schemas = history
					.versions
					.into_iter()
					.map(|version| version.schema)
					.collect();
				(key, schemas)
			})
			.collect(),
		defined_types: manifest.defined_types,
	})
}

/// Verify history and return only the current constants needed by IDL codegen
/// using already-parsed program IR and source syntax trees.
pub(crate) fn idl_migration_metadata_from_parsed(
	program_dir: &Path,
	manifest: Option<MigrationManifest>,
	ir: &crate::ir::ProgramIr,
	files: &[crate::parse::module_resolver::ResolvedFile],
) -> Result<Option<IdlMigrationMetadata>, MigrationError> {
	let auto = manifest
		.as_ref()
		.map_or_else(MigrationAuto::none, |manifest| manifest.auto.clone());
	let current = scan_current_contracts_from_parsed(ir, files, &auto)?;
	let (statuses, manifest) =
		check_program_migrations_with_manifest(program_dir, manifest, current)?;
	Ok(build_idl_migration_metadata(statuses, manifest))
}

/// Verify history and return only the current constants needed by IDL codegen.
#[cfg(test)]
pub(crate) fn idl_migration_metadata(
	start: &Path,
) -> Result<Option<IdlMigrationMetadata>, MigrationError> {
	let project = Project::discover(start)?;
	let (statuses, manifest) = check_project_migrations_with_manifest(&project)?;
	Ok(build_idl_migration_metadata(statuses, manifest))
}

/// Machine-actionable failure envelope printed when a migration command
/// fails under `--json`.
///
/// `error` carries the human-readable message and `questions` the exact
/// disambiguation state, so CI logs and agents can answer with flags
/// without re-parsing prose.
#[derive(Debug, Serialize)]
pub struct JsonErrorEnvelope<'a> {
	/// The rendered failure message.
	pub error: String,
	/// The unanswered disambiguation questions, when the failure is
	/// [`MigrationError::DisambiguationRequired`].
	#[serde(skip_serializing_if = "Option::is_none")]
	pub questions: Option<&'a [DisambiguationQuestion]>,
}

#[cfg(test)]
mod freezing_publication_tests {
	use std::collections::BTreeMap;

	use pina_abi::PendingPublication;
	use pina_abi::PublicationLedger;
	use pina_abi::PublishedSchema;

	use super::has_freezing_publication;

	#[test]
	fn has_freezing_publication_detects_frozen_pins_or_freezing_pending_independently() {
		let empty = PublicationLedger::default();
		assert!(!has_freezing_publication(&empty));

		let mut frozen_only = PublicationLedger::default();
		frozen_only.frozen.insert(
			"account:1:01".to_owned(),
			vec![PublishedSchema {
				schema_sha256: "a".repeat(64),
				process_sha256: None,
				process_accounts: None,
				transition_sha256: None,
			}],
		);
		assert!(has_freezing_publication(&frozen_only));

		let mut pending_only = PublicationLedger::default();
		pending_only.pending = Some(PendingPublication {
			cluster: "mainnet".to_owned(),
			rpc_url: "https://api.mainnet-beta.solana.com".to_owned(),
			executable_sha256: "b".repeat(64),
			freezes: true,
			versions: BTreeMap::new(),
			pins: BTreeMap::new(),
			buffer_address: None,
			environment: None,
		});
		assert!(has_freezing_publication(&pending_only));
	}
}
