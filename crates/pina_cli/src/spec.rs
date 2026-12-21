//! Generate formal specification cards and verifier skeletons from a Pina program.
//!
//! `pina spec` reads the program's parsed IR ([`crate::ir::ProgramIr`]),
//! migration envelope metadata, and static write-lock report
//! ([`crate::locks::LockReport`]), and renders reviewable specification
//! artifacts:
//!
//! - [`SpecFormat::Markdown`] — human-readable Spec Cards with exact byte
//!   layouts, PDA seeds, account constraints, write-lock conflicts, and
//!   explicit `TODO(human)` placeholders for economic invariants.
//! - [`SpecFormat::Kani`] — `#[cfg(kani)]` guard harnesses and negative-test
//!   checklists per instruction.
//! - [`SpecFormat::QedOverlay`] — `qedsvm` v0.11.0 `.qedoverlay.toml` scaffold
//!   plus account field offset hints for `RefinementDescriptor` JSON.
//! - [`SpecFormat::Cvlr`] — Certora Solana Prover CVLR rule skeletons (external
//!   GPLv3 tool; kept strictly out-of-tree).
//! - [`SpecFormat::Json`] — stable, versioned machine-readable [`ProgramSpec`].

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;
use std::path::PathBuf;

use atomic_write_file::AtomicWriteFile;
use codama_nodes::CamelCaseString;
use codama_nodes::CountNode;
use codama_nodes::NestedTypeNodeTrait;
use codama_nodes::TypeNode;
use heck::ToLowerCamelCase;
use heck::ToSnakeCase;
use pina_abi::DefinedTypeSchema;
use serde::Serialize;

use crate::error::IdlError;
use crate::ir::AccountIr;
use crate::ir::DefaultValueIr;
use crate::ir::FieldIr;
use crate::ir::InstructionIr;
use crate::ir::PdaIr;
use crate::ir::PdaSeedIr;
use crate::ir::PinaPodEnumIr;
use crate::ir::PinaPodStructIr;
use crate::ir::ProgramIr;
use crate::ir::defined_types_map;
use crate::locks::ConflictKind;
use crate::locks::LockReport;
use crate::locks::LocksError;
use crate::locks::SeedSummary;
use crate::parse::types::compact_tail_schema;
use crate::parse::types::try_rust_type_to_codama_with_map;
use crate::parse::types::type_node_size;
use crate::project::Project;
use crate::project::ProjectError;

/// Schema version of the [`ProgramSpec`] JSON document.
pub const SPEC_SCHEMA_VERSION: u32 = 1;

/// Output formats supported by `pina spec`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpecFormat {
	/// Human-readable Markdown Spec Cards.
	#[default]
	Markdown,
	/// Rust `#[cfg(kani)]` entrypoint-guard harnesses and negative-test checklist.
	Kani,
	/// `qedsvm` v0.11.0 `.qedoverlay.toml` skeleton with field-offset hints.
	QedOverlay,
	/// Certora Solana Prover CVLR rule skeleton.
	Cvlr,
	/// Versioned machine-readable JSON document.
	Json,
}

/// Exact byte layout of a single account field or instruction argument.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct FieldLayoutSpec {
	pub name: String,
	#[serde(rename = "type")]
	pub rust_type: String,
	pub offset: Option<usize>,
	pub size: Option<usize>,
	pub docs: Vec<String>,
}

/// On-chain account schema extracted from `#[account]`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct AccountSpec {
	pub name: String,
	pub discriminator: u64,
	pub discriminator_bytes: usize,
	pub migration_version_bytes: usize,
	pub compact: bool,
	pub pda: Option<String>,
	pub total_size: Option<usize>,
	pub fields: Vec<FieldLayoutSpec>,
	pub docs: Vec<String>,
}

/// PDA derivation extracted from `#[pda(...)]`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct PdaSpec {
	pub name: String,
	pub seeds: Vec<SeedSummary>,
}

/// Account slot declaration inside an instruction.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
#[allow(clippy::struct_excessive_bools)]
pub struct AccountSlotSpec {
	pub index: usize,
	pub name: String,
	pub writable: bool,
	pub signer: bool,
	pub optional: bool,
	pub is_pda: bool,
	pub pda: Option<String>,
	pub fixed_address: Option<String>,
	pub constraints: Vec<String>,
	pub docs: Vec<String>,
}

/// Per-instruction formal specification record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct InstructionSpec {
	pub id: String,
	pub name: String,
	pub rust_name: String,
	pub discriminator: u64,
	pub discriminator_bytes: usize,
	pub migration_version_bytes: usize,
	pub payload_size: Option<usize>,
	pub accounts: Vec<AccountSlotSpec>,
	pub arguments: Vec<FieldLayoutSpec>,
	pub always_conflicts_with: Vec<String>,
	pub may_conflicts_with: Vec<String>,
	pub docs: Vec<String>,
}

/// Custom program error variant extracted from `#[error]`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ErrorSpec {
	pub name: String,
	pub code: u32,
	pub docs: Vec<String>,
}

/// Fixed-address write-lock hotspot from [`crate::locks`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct HotspotSpec {
	pub node: String,
	pub name: String,
	pub address: Option<String>,
	pub writers: Vec<String>,
	pub readers: Vec<String>,
	pub allowed: bool,
}

/// Complete specification IR for one Pina program.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct ProgramSpec {
	pub schema_version: u32,
	pub program: String,
	pub public_key: String,
	pub accounts: Vec<AccountSpec>,
	pub pdas: Vec<PdaSpec>,
	pub instructions: Vec<InstructionSpec>,
	pub errors: Vec<ErrorSpec>,
	pub hotspots: Vec<HotspotSpec>,
}

/// Errors produced by `pina spec`.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SpecError {
	#[error(transparent)]
	Project(#[from] ProjectError),

	#[error(transparent)]
	Idl(#[from] IdlError),

	#[error(transparent)]
	Locks(#[from] LocksError),

	#[error("no instruction is named {requested:?}; available: {available}")]
	UnknownInstruction {
		requested: String,
		available: String,
	},

	#[error("failed to serialize program specification: {0}")]
	Json(#[from] serde_json::Error),

	#[error("refusing to write {path:?}: the path contains a symbolic link or reparse point")]
	UnsafeOutput { path: PathBuf },

	#[error("failed to write {path:?}: {source}")]
	Write {
		path: PathBuf,
		source: std::io::Error,
	},
}

/// Discover the project at or above `start` and build its [`ProgramSpec`].
///
/// # Errors
///
/// Returns an error when project discovery, source parsing, migration metadata
/// lookup, or lock analysis fails.
pub fn spec_project(start: &Path) -> Result<ProgramSpec, SpecError> {
	let project = Project::discover(start)?;
	let allow = project.locks_config()?.allow;
	let parsed = crate::parse_program_with_manifest(&project.program_dir, None)?;
	let migration_width = parsed
		.manifest
		.and_then(|manifest| {
			crate::migrations::idl_migration_metadata_from_parsed(
				&project.program_dir,
				manifest,
				&parsed.ir,
				&parsed.files,
			)
		})
		.map_err(|error| IdlError::Other(error.to_string()))?
		.map_or(0, |meta| meta.version_type.bytes());
	let locks = crate::locks::analyze(&parsed.ir, &allow)?;

	Ok(build_spec(&parsed.ir, &locks, migration_width))
}

/// Build a [`ProgramSpec`] from parsed program IR, its lock report, and the
/// workspace migration envelope byte width (`0` when migrations are not used).
#[must_use]
pub fn build_spec(ir: &ProgramIr, locks: &LockReport, migration_width: usize) -> ProgramSpec {
	let node_addresses: BTreeMap<&str, Option<&str>> = locks
		.nodes
		.iter()
		.map(|node| (node.id.as_str(), node.address.as_deref()))
		.collect();

	let defined = defined_types_map(&ir.pinapod_enums, &ir.pinapod_structs).unwrap_or_default();
	let accounts = ir
		.accounts
		.iter()
		.map(|account| {
			build_account_spec(
				account,
				&ir.pinapod_enums,
				&ir.pinapod_structs,
				&defined,
				migration_width,
			)
		})
		.collect();
	let pdas = ir.pdas.iter().map(build_pda_spec).collect();
	let spec_prefix = spec_id_prefix(&ir.name);
	let instructions = ir
		.instructions
		.iter()
		.enumerate()
		.map(|(index, instruction)| {
			build_instruction_spec(
				instruction,
				index + 1,
				&spec_prefix,
				&ir.pinapod_enums,
				&ir.pinapod_structs,
				&defined,
				migration_width,
				locks,
			)
		})
		.collect();
	let errors = ir
		.errors
		.iter()
		.map(|error| {
			ErrorSpec {
				name: error.name.clone(),
				code: error.code,
				docs: error.docs.clone(),
			}
		})
		.collect();
	let hotspots = locks
		.hotspots
		.iter()
		.map(|hotspot| {
			HotspotSpec {
				node: hotspot.node.clone(),
				name: hotspot.name.clone(),
				address: node_addresses
					.get(hotspot.node.as_str())
					.copied()
					.flatten()
					.map(str::to_owned),
				writers: hotspot.writers.clone(),
				readers: hotspot.readers.clone(),
				allowed: hotspot.allowed,
			}
		})
		.collect();

	ProgramSpec {
		schema_version: SPEC_SCHEMA_VERSION,
		program: ir.name.clone(),
		public_key: ir.public_key.clone(),
		accounts,
		pdas,
		instructions,
		errors,
		hotspots,
	}
}

/// Keep only the instruction matching `requested` (in any case style).
///
/// # Errors
///
/// Returns [`SpecError::UnknownInstruction`] listing all available instruction
/// names when no instruction matches.
pub fn filter_instruction(spec: &mut ProgramSpec, requested: &str) -> Result<(), SpecError> {
	let wanted = requested.to_snake_case();
	let available = spec
		.instructions
		.iter()
		.map(|instruction| instruction.name.clone())
		.collect::<Vec<_>>()
		.join(", ");

	spec.instructions.retain(|instruction| {
		instruction.name.to_snake_case() == wanted
			|| instruction.rust_name.to_snake_case() == wanted
	});

	if spec.instructions.is_empty() {
		return Err(SpecError::UnknownInstruction {
			requested: requested.to_owned(),
			available,
		});
	}

	Ok(())
}

/// Render `spec` in the requested [`SpecFormat`].
///
/// # Errors
///
/// Returns [`SpecError::Json`] if JSON serialization fails.
pub fn render_spec(spec: &ProgramSpec, format: SpecFormat) -> Result<String, SpecError> {
	match format {
		SpecFormat::Markdown => Ok(render_markdown(spec)),
		SpecFormat::Kani => Ok(render_kani(spec)),
		SpecFormat::QedOverlay => Ok(render_qedoverlay(spec)),
		SpecFormat::Cvlr => Ok(render_cvlr(spec)),
		SpecFormat::Json => {
			let mut json = serde_json::to_string_pretty(spec)?;
			json.push('\n');
			Ok(json)
		}
	}
}

/// Atomically write `contents` to `path`, refusing paths through symbolic links.
///
/// # Errors
///
/// Returns [`SpecError::UnsafeOutput`] if any path component is a symbolic link
/// or reparse point, or [`SpecError::Write`] when creating or writing fails.
pub fn write_spec_output(path: &Path, contents: &[u8]) -> Result<(), SpecError> {
	let write_error = |source| {
		SpecError::Write {
			path: path.to_path_buf(),
			source,
		}
	};

	if crate::path_security::has_untrusted_link_component(path).map_err(write_error)? {
		return Err(SpecError::UnsafeOutput {
			path: path.to_path_buf(),
		});
	}

	if let Some(parent) = path.parent()
		&& !parent.as_os_str().is_empty()
	{
		std::fs::create_dir_all(parent).map_err(write_error)?;
	}

	let mut file = AtomicWriteFile::open(path).map_err(write_error)?;
	file.write_all(contents).map_err(write_error)?;
	file.commit().map_err(write_error)
}

fn spec_id_prefix(program_name: &str) -> String {
	let trimmed = program_name
		.strip_suffix("_program")
		.unwrap_or(program_name);
	let upper: String = trimmed
		.chars()
		.filter(char::is_ascii_alphanumeric)
		.map(|character| character.to_ascii_uppercase())
		.collect();

	if upper.is_empty() {
		"PROG".to_owned()
	} else {
		upper
	}
}

fn resolved_type_node_size(
	node: &TypeNode,
	pinapod_enums: &[PinaPodEnumIr],
	pinapod_structs: &[PinaPodStructIr],
	defined: &BTreeMap<String, DefinedTypeSchema>,
) -> Option<usize> {
	match node {
		TypeNode::Link(link) => {
			if let Some(item) = pinapod_enums
				.iter()
				.find(|item| CamelCaseString::new(&item.name) == link.name)
			{
				return Some(item.repr_size);
			}
			pinapod_structs
				.iter()
				.find(|item| CamelCaseString::new(&item.name) == link.name)
				.and_then(|item| {
					defined
						.get(&item.name)
						.and_then(|schema| schema.fixed_size(defined))
				})
		}
		TypeNode::Array(array) => {
			match array.count.as_ref() {
				CountNode::Fixed(count) => {
					let count = usize::try_from(count.value).ok()?;
					resolved_type_node_size(&array.item, pinapod_enums, pinapod_structs, defined)?
						.checked_mul(count)
				}
				_ => None,
			}
		}
		TypeNode::Option(option) if option.fixed == Some(true) => {
			let prefix = TypeNode::Number(option.prefix.get_nested_type_node().clone());
			let prefix_size = type_node_size(&prefix)?;
			let item_size =
				resolved_type_node_size(&option.item, pinapod_enums, pinapod_structs, defined)?;
			prefix_size.checked_add(item_size)
		}
		_ => type_node_size(node),
	}
}

fn field_size(
	rust_type: &str,
	pinapod_enums: &[PinaPodEnumIr],
	pinapod_structs: &[PinaPodStructIr],
	defined: &BTreeMap<String, DefinedTypeSchema>,
	is_compact: bool,
) -> Option<usize> {
	if is_compact && compact_tail_schema(rust_type).ok().flatten().is_some() {
		return None;
	}

	try_rust_type_to_codama_with_map(rust_type, pinapod_enums, pinapod_structs, defined)
		.ok()
		.and_then(|node| resolved_type_node_size(&node, pinapod_enums, pinapod_structs, defined))
}

fn layout_fields(
	fields: &[FieldIr],
	pinapod_enums: &[PinaPodEnumIr],
	pinapod_structs: &[PinaPodStructIr],
	defined: &BTreeMap<String, DefinedTypeSchema>,
	start_offset: usize,
	is_compact: bool,
) -> (Vec<FieldLayoutSpec>, Option<usize>) {
	let mut cursor = Some(start_offset);
	let mut out = Vec::with_capacity(fields.len());

	for field in fields {
		let size = field_size(
			&field.rust_type,
			pinapod_enums,
			pinapod_structs,
			defined,
			is_compact,
		);
		let offset = cursor;
		cursor = offset.zip(size).and_then(|(off, sz)| off.checked_add(sz));
		out.push(FieldLayoutSpec {
			name: field.name.clone(),
			rust_type: field.rust_type.clone(),
			offset,
			size,
			docs: field.docs.clone(),
		});
	}

	(out, cursor)
}

fn build_account_spec(
	account: &AccountIr,
	pinapod_enums: &[PinaPodEnumIr],
	pinapod_structs: &[PinaPodStructIr],
	defined: &BTreeMap<String, DefinedTypeSchema>,
	migration_width: usize,
) -> AccountSpec {
	let version_bytes = if account.is_migratable() {
		migration_width
	} else {
		0
	};
	let header_size = account.discriminator.repr_size + version_bytes;
	let is_compact = account.is_compact();
	let (fields, total_size) = layout_fields(
		&account.fields,
		pinapod_enums,
		pinapod_structs,
		defined,
		header_size,
		is_compact,
	);

	AccountSpec {
		name: account.name.clone(),
		discriminator: account.discriminator.value,
		discriminator_bytes: account.discriminator.repr_size,
		migration_version_bytes: version_bytes,
		compact: is_compact,
		pda: account.pda_name.clone(),
		total_size,
		fields,
		docs: account.visible_docs(),
	}
}

fn build_pda_spec(pda: &PdaIr) -> PdaSpec {
	let seeds = pda
		.seeds
		.iter()
		.map(|seed| {
			match seed {
				PdaSeedIr::Constant { value } => {
					let hex = value.iter().fold(String::new(), |mut acc, byte| {
						let _ = write!(acc, "{byte:02x}");
						acc
					});
					let text = std::str::from_utf8(value)
						.ok()
						.filter(|text| text.bytes().all(|byte| (0x20..=0x7e).contains(&byte)))
						.map(str::to_owned);
					SeedSummary::Constant { hex, text }
				}
				PdaSeedIr::Variable { name, rust_type } => {
					SeedSummary::Variable {
						name: name.clone(),
						rust_type: rust_type.clone(),
					}
				}
			}
		})
		.collect();

	PdaSpec {
		name: pda.name.clone(),
		seeds,
	}
}

#[allow(clippy::too_many_arguments)]
fn build_instruction_spec(
	instruction: &InstructionIr,
	ordinal: usize,
	spec_prefix: &str,
	pinapod_enums: &[PinaPodEnumIr],
	pinapod_structs: &[PinaPodStructIr],
	defined: &BTreeMap<String, DefinedTypeSchema>,
	migration_width: usize,
	locks: &LockReport,
) -> InstructionSpec {
	let version_bytes = if instruction.is_migratable() {
		migration_width
	} else {
		0
	};
	let header_size = instruction.discriminator.repr_size + version_bytes;
	let (arguments, payload_size) = layout_fields(
		&instruction.arguments,
		pinapod_enums,
		pinapod_structs,
		defined,
		header_size,
		false,
	);

	let accounts = instruction
		.accounts
		.iter()
		.enumerate()
		.map(|(index, slot)| {
			let fixed_address = slot.default_value.as_ref().map(|default| {
				match default {
					DefaultValueIr::ProgramId(addr) | DefaultValueIr::PublicKey(addr) => {
						addr.clone()
					}
				}
			});
			AccountSlotSpec {
				index,
				name: slot.name.clone(),
				writable: slot.is_writable,
				signer: slot.is_signer,
				optional: slot.is_optional,
				is_pda: slot.is_pda,
				pda: slot.pda_name.clone(),
				fixed_address,
				constraints: slot.constraints.clone(),
				docs: slot.docs.clone(),
			}
		})
		.collect();

	let mut always_set = BTreeSet::new();
	let mut may_set = BTreeSet::new();

	for conflict in &locks.conflicts {
		let other = if conflict.instructions[0] == instruction.name {
			Some(conflict.instructions[1].as_str())
		} else if conflict.instructions[1] == instruction.name {
			Some(conflict.instructions[0].as_str())
		} else {
			None
		};

		if let Some(peer) = other {
			match conflict.kind {
				ConflictKind::Always => {
					always_set.insert(peer.to_owned());
				}
				ConflictKind::May => {
					may_set.insert(peer.to_owned());
				}
			}
		}
	}

	InstructionSpec {
		id: format!("SPEC-{spec_prefix}-{ordinal:02}"),
		name: instruction.name.clone(),
		rust_name: instruction.rust_name.clone(),
		discriminator: instruction.discriminator.value,
		discriminator_bytes: instruction.discriminator.repr_size,
		migration_version_bytes: version_bytes,
		payload_size,
		accounts,
		arguments,
		always_conflicts_with: always_set.into_iter().collect(),
		may_conflicts_with: may_set.into_iter().collect(),
		docs: instruction.visible_docs(),
	}
}

fn format_seed(seed: &SeedSummary) -> String {
	match seed {
		SeedSummary::Constant {
			text: Some(text), ..
		} => format!("b{text:?}"),
		SeedSummary::Constant { hex, text: None } => format!("0x{hex}"),
		SeedSummary::Variable { name, rust_type } => format!("{name}: {rust_type}"),
	}
}

fn format_opt_usize(value: Option<usize>) -> String {
	value.map_or_else(|| "dynamic".to_owned(), |number| number.to_string())
}

fn render_markdown(spec: &ProgramSpec) -> String {
	let mut out = String::new();
	let _ = writeln!(out, "# `{}` Spec Card\n", spec.program);
	let _ = writeln!(
		out,
		"> Auto-generated structural Spec Card from `pina spec`. Review every section and replace every `TODO(human)` marker with explicit economic invariants, conservation laws, and failure semantics before relying on this specification.\n"
	);
	let _ = writeln!(out, "- **Program:** `{}`", spec.program);
	let _ = writeln!(out, "- **Program ID:** `{}`", spec.public_key);
	let _ = writeln!(out, "- **Schema Version:** `{}`", spec.schema_version);

	if !spec.accounts.is_empty() {
		out.push_str("\n## Account Layouts\n");
		for account in &spec.accounts {
			let kind = if account.compact { "compact" } else { "fixed" };
			let size_note = account
				.total_size
				.map_or_else(|| "variable".to_owned(), |size| format!("{size} bytes"));
			let _ = writeln!(
				out,
				"\n### `{}` ({size_note}, {kind}, discriminator = `{}`)\n",
				account.name, account.discriminator
			);
			if let Some(pda) = &account.pda {
				let _ = writeln!(out, "- **PDA:** `{pda}`\n");
			}
			out.push_str("| Offset | Size | Field | Type |\n");
			out.push_str("| -----: | ---: | ----- | ---- |\n");
			let _ = writeln!(
				out,
				"| 0 | {} | `discriminator` | `u{}` (= `{}`) |",
				account.discriminator_bytes,
				account.discriminator_bytes * 8,
				account.discriminator
			);
			if account.migration_version_bytes > 0 {
				let _ = writeln!(
					out,
					"| {} | {} | `migration_version` | `u{}` |",
					account.discriminator_bytes,
					account.migration_version_bytes,
					account.migration_version_bytes * 8
				);
			}
			for field in &account.fields {
				let _ = writeln!(
					out,
					"| {} | {} | `{}` | `{}` |",
					format_opt_usize(field.offset),
					format_opt_usize(field.size),
					field.name,
					field.rust_type
				);
			}
		}
	}

	if !spec.pdas.is_empty() {
		out.push_str("\n## PDA Derivations\n\n");
		out.push_str("| PDA | Seeds |\n");
		out.push_str("| --- | ----- |\n");
		for pda in &spec.pdas {
			let seeds = pda
				.seeds
				.iter()
				.map(format_seed)
				.collect::<Vec<_>>()
				.join(", ");
			let _ = writeln!(out, "| `{}` | `[{seeds}]` |", pda.name);
		}
	}

	if !spec.hotspots.is_empty() {
		out.push_str("\n## Write-Lock Hotspots\n\n");
		out.push_str("| Account | Address | Writers | Readers | Allowed |\n");
		out.push_str("| ------- | ------- | ------- | ------- | ------- |\n");
		for hotspot in &spec.hotspots {
			let addr = hotspot.address.as_deref().unwrap_or("—");
			let writers = hotspot.writers.join(", ");
			let readers = if hotspot.readers.is_empty() {
				"—".to_owned()
			} else {
				hotspot.readers.join(", ")
			};
			let _ = writeln!(
				out,
				"| `{}` | `{addr}` | {writers} | {readers} | {} |",
				hotspot.name, hotspot.allowed
			);
		}
	}

	if !spec.errors.is_empty() {
		out.push_str("\n## Custom Errors\n\n");
		out.push_str("| Variant | Code |\n");
		out.push_str("| ------- | ---: |\n");
		for error in &spec.errors {
			let _ = writeln!(out, "| `{}` | `{}` |", error.name, error.code);
		}
	}

	for instruction in &spec.instructions {
		let _ = writeln!(
			out,
			"\n---\n\n## `{}` — `{}` (`discriminator = {}`)\n",
			instruction.id, instruction.name, instruction.discriminator
		);
		let _ = writeln!(out, "- **Rust struct:** `{}`", instruction.rust_name);
		let _ = writeln!(
			out,
			"- **Payload size:** {} bytes",
			format_opt_usize(instruction.payload_size)
		);

		if !instruction.accounts.is_empty() {
			out.push_str("\n### Accounts\n\n");
			out.push_str(
				"| # | Slot | Signer | Writable | Optional | PDA / Fixed Address | Constraints |\n",
			);
			out.push_str(
				"| -: | ---- | ------ | -------- | -------- | ------------------- | ----------- |\n",
			);
			for slot in &instruction.accounts {
				let binding = slot
					.pda
					.as_ref()
					.map(|pda| format!("pda:`{pda}`"))
					.or_else(|| slot.fixed_address.as_ref().map(|addr| format!("`{addr}`")))
					.unwrap_or_else(|| "—".to_owned());
				let constraints = if slot.constraints.is_empty() {
					"—".to_owned()
				} else {
					slot.constraints.join("; ")
				};
				let _ = writeln!(
					out,
					"| {} | `{}` | {} | {} | {} | {binding} | {constraints} |",
					slot.index, slot.name, slot.signer, slot.writable, slot.optional
				);
			}
		}

		out.push_str("\n### Instruction Data\n\n");
		out.push_str("| Offset | Size | Field | Type |\n");
		out.push_str("| -----: | ---: | ----- | ---- |\n");
		let _ = writeln!(
			out,
			"| 0 | {} | `discriminator` | `u{}` (= `{}`) |",
			instruction.discriminator_bytes,
			instruction.discriminator_bytes * 8,
			instruction.discriminator
		);
		if instruction.migration_version_bytes > 0 {
			let _ = writeln!(
				out,
				"| {} | {} | `migration_version` | `u{}` |",
				instruction.discriminator_bytes,
				instruction.migration_version_bytes,
				instruction.migration_version_bytes * 8
			);
		}
		for arg in &instruction.arguments {
			let _ = writeln!(
				out,
				"| {} | {} | `{}` | `{}` |",
				format_opt_usize(arg.offset),
				format_opt_usize(arg.size),
				arg.name,
				arg.rust_type
			);
		}

		out.push_str("\n### Preconditions (Extracted)\n\n");
		let _ = writeln!(out, "- `program_id == &ID` (`{}`).", spec.public_key);
		let _ = writeln!(
			out,
			"- Instruction accounts match declared arity (`{}` slots); writable accounts must not alias.",
			instruction.accounts.len()
		);
		for slot in &instruction.accounts {
			if slot.signer {
				let _ = writeln!(out, "- `{}.is_signer()` holds.", slot.name);
			}
			if slot.writable {
				let _ = writeln!(out, "- `{}.is_writable()` holds.", slot.name);
			}
			if let Some(addr) = &slot.fixed_address {
				let _ = writeln!(out, "- `{}.address() == {addr}`.", slot.name);
			}
			if slot.is_pda
				&& let Some(pda) = &slot.pda
			{
				let _ = writeln!(out, "- `{}` matches PDA `{pda}`.", slot.name);
			}
		}

		if !instruction.always_conflicts_with.is_empty()
			|| !instruction.may_conflicts_with.is_empty()
		{
			out.push_str("\n### Write-Lock Conflicts\n\n");
			if !instruction.always_conflicts_with.is_empty() {
				let _ = writeln!(
					out,
					"- **Always serializes with:** {}",
					instruction.always_conflicts_with.join(", ")
				);
			}
			if !instruction.may_conflicts_with.is_empty() {
				let _ = writeln!(
					out,
					"- **May contend with:** {}",
					instruction.may_conflicts_with.join(", ")
				);
			}
		}

		out.push_str("\n### Postconditions & Economic Invariants\n\n");
		out.push_str("- `TODO(human)`: Specify exact state transitions on `Ok(())`.\n");
		out.push_str("- `TODO(human)`: Specify conservation laws (lamports, token supply, shares) and unauthorized-caller rejection semantics.\n");
	}

	out.push_str("\n---\n\n## Trusted Computing Base (TCB) & Scope\n\n");
	out.push_str("- Generated structural Spec Cards enumerate declared accounts, byte offsets, PDA bindings, and write locks; they do **not** prove economic correctness or replace an independent security audit.\n");
	out.push_str("- Pair every instruction with negative unit/Mollusk tests, Kani guard proofs (`pina spec --format kani`), and path-scoped sBPF v3 bytecode proofs (`pina profile trace --export-pcs` + `pina spec --format qedoverlay`).\n");

	out
}

fn render_kani(spec: &ProgramSpec) -> String {
	let mut out = String::new();
	let _ = writeln!(
		out,
		"// Auto-generated Kani guard & negative-test scaffold for `{}` ({}).",
		spec.program, spec.public_key
	);
	out.push_str(
		"// Fill in every `TODO(human)` assertion before treating these harnesses as complete.\n\n",
	);
	out.push_str("#[cfg(kani)]\nmod verification {\n");

	for instruction in &spec.instructions {
		let fn_name = instruction.name.to_snake_case();
		let expected_accounts = instruction.accounts.len();
		let _ = writeln!(
			out,
			"\t/// `{}`: `{}` (discriminator = {}, {} account slot(s)).",
			instruction.id, instruction.name, instruction.discriminator, expected_accounts
		);
		let _ = writeln!(out, "\t#[kani::proof]");
		let _ = writeln!(out, "\tfn verify_{fn_name}_entrypoint_guards() {{");
		let _ = writeln!(out, "\t\tlet program_id_matches: bool = kani::any();");
		let _ = writeln!(out, "\t\tlet account_count: usize = kani::any();");
		let _ = writeln!(out, "\t\tlet disc: u64 = kani::any();");
		let mut guard_terms = vec![
			"program_id_matches".to_owned(),
			format!("account_count == {expected_accounts}"),
			format!("disc == {}", instruction.discriminator),
		];
		if let Some(payload_size) = instruction.payload_size {
			let _ = writeln!(out, "\t\tlet data_len: usize = kani::any();");
			guard_terms.push(format!("data_len == {payload_size}"));
		}
		for slot in &instruction.accounts {
			let slot_ident = slot.name.to_snake_case();
			if slot.signer {
				let _ = writeln!(out, "\t\tlet {slot_ident}_is_signer: bool = kani::any();");
				guard_terms.push(format!("{slot_ident}_is_signer"));
			}
			if slot.writable {
				let _ = writeln!(out, "\t\tlet {slot_ident}_is_writable: bool = kani::any();");
				guard_terms.push(format!("{slot_ident}_is_writable"));
			}
		}
		let writable_slots: Vec<String> = instruction
			.accounts
			.iter()
			.filter(|slot| slot.writable)
			.map(|slot| slot.name.to_snake_case())
			.collect();
		if writable_slots.len() >= 2 {
			let _ = writeln!(
				out,
				"\t\tlet writable_slots_distinct: bool = kani::any(); // distinct keys across: {}",
				writable_slots.join(", ")
			);
			guard_terms.push("writable_slots_distinct".to_owned());
		}

		let _ = writeln!(
			out,
			"\t\tlet all_preconditions_hold = {};",
			guard_terms.join(" && ")
		);
		out.push_str("\t\t// TODO(human): Invoke the real handler's guard helper and assert:\n");
		out.push_str("\t\t//   assert_eq!(handler_guards(...).is_ok(), all_preconditions_hold);\n");
		out.push_str(
			"\t\t// TODO(human): Assert state-transition postconditions and conservation laws.\n",
		);
		out.push_str("\t\tlet _ = all_preconditions_hold;\n");
		out.push_str("\t}\n\n");
	}

	out.push_str("}\n\n");
	out.push_str("// Negative-test checklist (add to tests/ or Surfpool suite):\n");
	for instruction in &spec.instructions {
		let _ = writeln!(out, "// - `{}` (`{}`):", instruction.name, instruction.id);
		out.push_str("//   [ ] wrong program_id -> IncorrectProgramId\n");
		out.push_str(
			"//   [ ] wrong discriminator or truncated payload -> InvalidInstructionData\n",
		);
		for slot in &instruction.accounts {
			if slot.signer {
				let _ = writeln!(
					out,
					"//   [ ] `{}` missing signer flag -> MissingRequiredSignature",
					slot.name
				);
			}
			if slot.writable {
				let _ = writeln!(
					out,
					"//   [ ] `{}` read-only -> AccountNotWritable / InvalidAccountData",
					slot.name
				);
			}
			if slot.is_pda
				&& let Some(pda) = &slot.pda
			{
				let _ = writeln!(
					out,
					"//   [ ] `{}` wrong PDA seeds or non-canonical bump (`{pda}`) -> InvalidSeeds",
					slot.name
				);
			}
		}
	}

	out
}

fn render_qedoverlay(spec: &ProgramSpec) -> String {
	let mut out = String::new();
	let _ = writeln!(
		out,
		"# Auto-generated qedsvm overlay skeleton for `{}` ({}).",
		spec.program, spec.public_key
	);
	out.push_str("# Consume with out-of-tree `qedrecover` and `qedlift` (MIT).\n");
	out.push_str("# Replace every `TODO(human)` intrinsic name and CU budget before running.\n\n");
	out.push_str("schema_version = 1\n");
	let _ = writeln!(out, "idl = \"codama/idls/{}.json\"\n", spec.program);

	// Map PDA name -> lowerCamelCase IDL account name for automatic layout binding.
	let pda_to_account: BTreeMap<&str, String> = spec
		.accounts
		.iter()
		.filter_map(|account| {
			account
				.pda
				.as_deref()
				.map(|pda| (pda, account.name.to_lower_camel_case()))
		})
		.collect();

	for instruction in &spec.instructions {
		let idl_name = instruction.name.to_lower_camel_case();
		out.push_str("[[instruction]]\n");
		let _ = writeln!(out, "name = \"{idl_name}\"");
		let _ = writeln!(
			out,
			"refines = \"TODO(human): {}.{}Spec\"",
			spec.program.to_lower_camel_case(),
			idl_name
		);
		out.push_str("cu_budget = 200000 # TODO(human): tighten to measured CU budget\n");

		let bindings: Vec<(String, String)> = instruction
			.accounts
			.iter()
			.filter_map(|slot| {
				slot.pda
					.as_deref()
					.and_then(|pda| pda_to_account.get(pda))
					.map(|account| (slot.name.to_lower_camel_case(), account.clone()))
			})
			.collect();

		if !bindings.is_empty() {
			out.push_str("\n[instruction.account_layouts]\n");
			for (role, layout) in bindings {
				let _ = writeln!(out, "{role} = \"{layout}\"");
			}
		}

		out.push('\n');
	}

	if !spec.accounts.is_empty() {
		out.push_str(
			"# Account field layouts (exact byte offsets for qedsvm RefinementDescriptor JSON):\n",
		);
		for account in &spec.accounts {
			let idl_account = account.name.to_lower_camel_case();
			let _ = writeln!(
				out,
				"#   account `{idl_account}` (size = {}):",
				format_opt_usize(account.total_size)
			);
			for field in &account.fields {
				let _ = writeln!(
					out,
					"#     offset={} size={} name={} type={}",
					format_opt_usize(field.offset),
					format_opt_usize(field.size),
					field.name.to_lower_camel_case(),
					field.rust_type
				);
			}
		}
	}

	out
}

fn render_cvlr(spec: &ProgramSpec) -> String {
	let mut out = String::new();
	let _ = writeln!(
		out,
		"// Auto-generated Certora Solana Prover (CVLR) rule skeleton for `{}` ({}).",
		spec.program, spec.public_key
	);
	out.push_str(
		"// Keep Certora CVLR rules in an out-of-tree verification crate (Certora Prover is GPLv3).\n",
	);
	out.push_str(
		"// Replace every `TODO(human)` assertion with domain-specific protocol invariants.\n\n",
	);
	out.push_str("use cvlr::prelude::*;\n\n");

	for instruction in &spec.instructions {
		let rule_name = instruction.name.to_snake_case();
		let _ = writeln!(
			out,
			"/// `{}`: `{}` (discriminator = {}).",
			instruction.id, instruction.name, instruction.discriminator
		);
		let _ = writeln!(out, "#[rule]");
		let _ = writeln!(out, "pub fn rule_{rule_name}_invariants() {{");
		out.push_str("\t// Account preconditions (extracted from Pina IR):\n");
		for slot in &instruction.accounts {
			let _ = writeln!(
				out,
				"\t// slot[{}] `{}`: signer={}, writable={}, optional={}",
				slot.index, slot.name, slot.signer, slot.writable, slot.optional
			);
		}
		out.push_str(
			"\t// TODO(human): Initialize symbolic AccountInfo / instruction payload and call entrypoint.\n",
		);
		out.push_str(
			"\t// TODO(human): Replace placeholder with real safety / conservation assertion.\n",
		);
		out.push_str("\tcvlr_assert!(false); // TODO(human): replace with real postcondition\n");
		out.push_str("}\n\n");
	}

	out
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::ir::DiscriminatorIr;
	use crate::ir::ErrorIr;
	use crate::ir::InstructionAccountIr;

	fn sample_ir() -> ProgramIr {
		ProgramIr {
			docs: vec!["Demo program".to_owned()],
			name: "demo_program".to_owned(),
			public_key: "11111111111111111111111111111111".to_owned(),
			pinapod_enums: vec![PinaPodEnumIr {
				name: "Status".to_owned(),
				repr_size: 1,
				variants: Vec::new(),
				docs: Vec::new(),
			}],
			pinapod_structs: Vec::new(),
			accounts: vec![
				AccountIr {
					name: "Config".to_owned(),
					fields: vec![
						FieldIr {
							name: "status".to_owned(),
							rust_type: "Status".to_owned(),
							docs: Vec::new(),
						},
						FieldIr {
							name: "balance".to_owned(),
							rust_type: "u64".to_owned(),
							docs: Vec::new(),
						},
					],
					discriminator: DiscriminatorIr {
						value: 1,
						repr_size: 1,
					},
					docs: vec![crate::ir::MIGRATABLE_DOC_MARKER.to_owned()],
					pda_name: Some("config".to_owned()),
				},
				AccountIr {
					name: "Note".to_owned(),
					fields: vec![FieldIr {
						name: "body".to_owned(),
						rust_type: "String<64>".to_owned(),
						docs: Vec::new(),
					}],
					discriminator: DiscriminatorIr {
						value: 2,
						repr_size: 1,
					},
					docs: vec![crate::ir::COMPACT_ACCOUNT_DOC_MARKER.to_owned()],
					pda_name: None,
				},
			],
			instructions: vec![
				InstructionIr {
					name: "update_config".to_owned(),
					rust_name: "UpdateConfigInstruction".to_owned(),
					accounts: vec![
						InstructionAccountIr {
							name: "admin".to_owned(),
							is_writable: true,
							is_signer: true,
							is_optional: false,
							default_value: None,
							is_pda: false,
							pda_name: None,
							constraints: vec!["signer".to_owned()],
							docs: Vec::new(),
						},
						InstructionAccountIr {
							name: "config".to_owned(),
							is_writable: true,
							is_signer: false,
							is_optional: false,
							default_value: None,
							is_pda: true,
							pda_name: Some("config".to_owned()),
							constraints: Vec::new(),
							docs: Vec::new(),
						},
						InstructionAccountIr {
							name: "system_program".to_owned(),
							is_writable: false,
							is_signer: false,
							is_optional: false,
							default_value: Some(DefaultValueIr::ProgramId(
								"11111111111111111111111111111111".to_owned(),
							)),
							is_pda: false,
							pda_name: None,
							constraints: Vec::new(),
							docs: Vec::new(),
						},
					],
					arguments: vec![FieldIr {
						name: "amount".to_owned(),
						rust_type: "u64".to_owned(),
						docs: Vec::new(),
					}],
					discriminator: DiscriminatorIr {
						value: 1,
						repr_size: 1,
					},
					docs: vec![crate::ir::MIGRATABLE_DOC_MARKER.to_owned()],
				},
				InstructionIr {
					name: "read_config".to_owned(),
					rust_name: "ReadConfigInstruction".to_owned(),
					accounts: vec![
						InstructionAccountIr {
							name: "config".to_owned(),
							is_writable: false,
							is_signer: false,
							is_optional: false,
							default_value: None,
							is_pda: true,
							pda_name: Some("config".to_owned()),
							constraints: Vec::new(),
							docs: Vec::new(),
						},
						InstructionAccountIr {
							name: "user_vault".to_owned(),
							is_writable: true,
							is_signer: false,
							is_optional: true,
							default_value: None,
							is_pda: true,
							pda_name: Some("vault".to_owned()),
							constraints: Vec::new(),
							docs: Vec::new(),
						},
					],
					arguments: Vec::new(),
					discriminator: DiscriminatorIr {
						value: 2,
						repr_size: 1,
					},
					docs: Vec::new(),
				},
			],
			events: Vec::new(),
			errors: vec![ErrorIr {
				name: "Unauthorized".to_owned(),
				code: 0,
				docs: vec!["Caller is not admin.".to_owned()],
			}],
			pdas: vec![
				PdaIr {
					name: "config".to_owned(),
					seeds: vec![
						PdaSeedIr::Constant {
							value: b"config".to_vec(),
						},
						PdaSeedIr::Constant {
							value: vec![0x00, 0xff],
						},
					],
				},
				PdaIr {
					name: "vault".to_owned(),
					seeds: vec![
						PdaSeedIr::Constant {
							value: b"vault".to_vec(),
						},
						PdaSeedIr::Variable {
							name: "owner".to_owned(),
							rust_type: "Address".to_owned(),
						},
					],
				},
			],
		}
	}

	#[test]
	fn build_spec_computes_exact_offsets_hotspots_and_conflicts() {
		let ir = sample_ir();
		let locks = crate::locks::analyze(&ir, &[]).expect("locks analysis");
		let spec = build_spec(&ir, &locks, 1);

		assert_eq!(spec.schema_version, SPEC_SCHEMA_VERSION);
		assert_eq!(spec.accounts[0].total_size, Some(11)); // 1 disc + 1 ver + 1 enum + 8 u64
		assert_eq!(spec.accounts[0].fields[0].offset, Some(2));
		assert_eq!(spec.accounts[0].fields[0].size, Some(1));
		assert_eq!(spec.accounts[0].fields[1].offset, Some(3));
		assert_eq!(spec.accounts[0].fields[1].size, Some(8));
		assert!(spec.accounts[1].compact);
		assert_eq!(spec.accounts[1].migration_version_bytes, 0);
		assert_eq!(spec.accounts[1].fields[0].offset, Some(1));
		assert_eq!(spec.accounts[1].fields[0].size, None);
		assert_eq!(spec.accounts[1].total_size, None);

		assert_eq!(spec.instructions[0].id, "SPEC-DEMO-01");
		assert_eq!(spec.instructions[1].id, "SPEC-DEMO-02");
		assert_eq!(spec.instructions[0].payload_size, Some(10)); // 1 disc + 1 ver + 8 u64
		assert_eq!(spec.instructions[1].payload_size, Some(1)); // 1 disc + 0 ver + 0 args
		assert_eq!(
			spec.instructions[0].always_conflicts_with,
			vec!["read_config", "update_config"]
		);
		assert!(spec.instructions[0].may_conflicts_with.is_empty());
		assert_eq!(
			spec.instructions[1].always_conflicts_with,
			vec!["update_config"]
		);
		assert_eq!(spec.instructions[1].may_conflicts_with, vec!["read_config"]);
		assert_eq!(spec.hotspots.len(), 1);
		assert_eq!(spec.hotspots[0].name, "config");
		assert_eq!(spec.hotspots[0].readers, vec!["read_config"]);
		assert_eq!(spec_id_prefix("___"), "PROG");

		// Verify ASCII printability boundaries in build_pda_spec (0x1f/0x7f -> hex, 0x20..=0x7e -> text).
		let boundary_pda = build_pda_spec(&PdaIr {
			name: "edge".to_owned(),
			seeds: vec![
				PdaSeedIr::Constant {
					value: vec![0x20, 0x7e],
				},
				PdaSeedIr::Constant { value: vec![0x1f] },
				PdaSeedIr::Constant { value: vec![0x7f] },
			],
		});
		assert_eq!(format_seed(&boundary_pda.seeds[0]), "b\" ~\"");
		assert_eq!(format_seed(&boundary_pda.seeds[1]), "0x1f");
		assert_eq!(format_seed(&boundary_pda.seeds[2]), "0x7f");
	}

	#[test]
	fn resolves_nested_enum_containers_compact_tails_and_enforced_pda_guards() {
		use codama_nodes::ArrayTypeNode;
		use codama_nodes::DefinedTypeLinkNode;
		use codama_nodes::NumberFormat;
		use codama_nodes::NumberTypeNode;
		use codama_nodes::OptionTypeNode;

		let enums = vec![
			PinaPodEnumIr {
				name: "Status".to_owned(),
				repr_size: 1,
				variants: Vec::new(),
				docs: Vec::new(),
			},
			PinaPodEnumIr {
				name: "OrderKind".to_owned(),
				repr_size: 2,
				variants: Vec::new(),
				docs: Vec::new(),
			},
			PinaPodEnumIr {
				name: "XMLState".to_owned(),
				repr_size: 4,
				variants: Vec::new(),
				docs: Vec::new(),
			},
		];

		let structs = vec![PinaPodStructIr {
			name: "FeeConfig".to_owned(),
			fields: vec![
				FieldIr {
					name: "bps".to_owned(),
					rust_type: "u16".to_owned(),
					docs: Vec::new(),
				},
				FieldIr {
					name: "status".to_owned(),
					rust_type: "Status".to_owned(),
					docs: Vec::new(),
				},
			],
			docs: Vec::new(),
		}];
		let defined = defined_types_map(&enums, &structs).expect("defined types");

		// Direct enum, acronym enum, pod struct, fixed array, nested fixed array, and fixed option sizing.
		assert_eq!(
			field_size("Status", &enums, &structs, &defined, false),
			Some(1)
		);
		assert_eq!(
			field_size("OrderKind", &enums, &structs, &defined, false),
			Some(2)
		);
		assert_eq!(
			field_size("XMLState", &enums, &structs, &defined, false),
			Some(4)
		);
		assert_eq!(
			field_size("FeeConfig", &enums, &structs, &defined, false),
			Some(3)
		);
		assert_eq!(
			field_size("[FeeConfig; 2]", &enums, &structs, &defined, false),
			Some(6)
		);
		assert_eq!(
			field_size("Option<FeeConfig>", &enums, &structs, &defined, false),
			Some(4)
		);
		assert_eq!(
			field_size("[Status; 4]", &enums, &structs, &defined, false),
			Some(4)
		);
		assert_eq!(
			field_size("[OrderKind; 4]", &enums, &structs, &defined, false),
			Some(8)
		);
		assert_eq!(
			field_size("[XMLState; 2]", &enums, &structs, &defined, false),
			Some(8)
		);
		assert_eq!(
			field_size("[[OrderKind; 2]; 3]", &enums, &structs, &defined, false),
			Some(12)
		);
		assert_eq!(
			field_size("Option<OrderKind>", &enums, &structs, &defined, false),
			Some(3)
		);

		// Unwrapped Link inside Option and non-fixed Option/Array nodes.
		let fixed_opt_link: TypeNode = OptionTypeNode {
			fixed: Some(true),
			prefix: NumberTypeNode::le(NumberFormat::U8).into(),
			item: Box::new(DefinedTypeLinkNode::new("OrderKind").into()),
		}
		.into();
		assert_eq!(
			resolved_type_node_size(&fixed_opt_link, &enums, &structs, &defined),
			Some(3)
		);

		let fixed_opt_array: TypeNode = OptionTypeNode {
			fixed: Some(true),
			prefix: NumberTypeNode::le(NumberFormat::U16).into(),
			item: Box::new(ArrayTypeNode::fixed(DefinedTypeLinkNode::new("OrderKind"), 3).into()),
		}
		.into();
		assert_eq!(
			resolved_type_node_size(&fixed_opt_array, &enums, &structs, &defined),
			Some(8)
		);

		let dynamic_opt_link: TypeNode = OptionTypeNode {
			fixed: None,
			prefix: NumberTypeNode::le(NumberFormat::U8).into(),
			item: Box::new(DefinedTypeLinkNode::new("OrderKind").into()),
		}
		.into();
		assert_eq!(
			resolved_type_node_size(&dynamic_opt_link, &enums, &structs, &defined),
			None
		);

		let remainder_array: TypeNode =
			ArrayTypeNode::remainder(DefinedTypeLinkNode::new("Status")).into();
		assert_eq!(
			resolved_type_node_size(&remainder_array, &enums, &structs, &defined),
			None
		);

		// Compact vs non-compact field sizing (fixed-capacity String<N> vs dynamic compact tail).
		assert_eq!(
			field_size("String<64>", &enums, &structs, &defined, false),
			Some(65)
		);
		assert_eq!(
			field_size("String<64>", &enums, &structs, &defined, true),
			None
		);
		assert_eq!(field_size("u32", &enums, &structs, &defined, true), Some(4));

		// Account with enum array and pod struct keeps exact offsets for every following field.
		let enum_account = build_account_spec(
			&AccountIr {
				name: "OrderBook".to_owned(),
				fields: vec![
					FieldIr {
						name: "statuses".to_owned(),
						rust_type: "[Status; 4]".to_owned(),
						docs: Vec::new(),
					},
					FieldIr {
						name: "kind".to_owned(),
						rust_type: "OrderKind".to_owned(),
						docs: Vec::new(),
					},
					FieldIr {
						name: "fee".to_owned(),
						rust_type: "FeeConfig".to_owned(),
						docs: Vec::new(),
					},
					FieldIr {
						name: "trailing".to_owned(),
						rust_type: "u64".to_owned(),
						docs: Vec::new(),
					},
				],
				discriminator: DiscriminatorIr {
					value: 3,
					repr_size: 1,
				},
				docs: Vec::new(),
				pda_name: None,
			},
			&enums,
			&structs,
			&defined,
			0,
		);
		assert_eq!(enum_account.fields[0].offset, Some(1));
		assert_eq!(enum_account.fields[0].size, Some(4));
		assert_eq!(enum_account.fields[1].offset, Some(5));
		assert_eq!(enum_account.fields[1].size, Some(2));
		assert_eq!(enum_account.fields[2].offset, Some(7));
		assert_eq!(enum_account.fields[2].size, Some(3));
		assert_eq!(enum_account.fields[3].offset, Some(10));
		assert_eq!(enum_account.fields[3].size, Some(8));
		assert_eq!(enum_account.total_size, Some(18));

		// Real compact example keeps fixed header offsets while marking dynamic tails variable.
		let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
			.parent()
			.and_then(Path::parent)
			.expect("workspace root");
		let compact_spec = spec_project(&workspace_root.join("examples/compact_accounts_program"))
			.expect("compact_accounts_program spec");
		let journal = &compact_spec.accounts[0];
		assert_eq!(journal.name, "Journal");
		assert!(journal.compact);
		assert_eq!(journal.total_size, None);
		assert_eq!(journal.fields[0].offset, Some(2));
		assert_eq!(journal.fields[0].size, Some(1));
		assert_eq!(journal.fields[3].name, "featured_entry");
		assert_eq!(journal.fields[3].offset, Some(39));
		assert_eq!(journal.fields[3].size, Some(9));
		assert_eq!(journal.fields[4].name, "title");
		assert_eq!(journal.fields[4].offset, Some(48));
		assert_eq!(journal.fields[4].size, None);
		assert_eq!(journal.fields[5].offset, None);
		assert_eq!(journal.fields[5].size, None);

		// Slots with pda hints (is_pda = false) keep qedoverlay layout bindings
		// without claiming enforced PDA seed checks in Markdown or Kani output.
		let mut ir = sample_ir();
		ir.instructions[0].arguments.push(FieldIr {
			name: "memo".to_owned(),
			rust_type: "String<16>".to_owned(),
			docs: Vec::new(),
		});
		ir.instructions[1].accounts.push(InstructionAccountIr {
			name: "hinted_config".to_owned(),
			is_writable: false,
			is_signer: false,
			is_optional: false,
			default_value: None,
			is_pda: false,
			pda_name: Some("config".to_owned()),
			constraints: Vec::new(),
			docs: Vec::new(),
		});
		ir.instructions[1].accounts.push(InstructionAccountIr {
			name: "unnamed_pda".to_owned(),
			is_writable: false,
			is_signer: false,
			is_optional: false,
			default_value: None,
			is_pda: true,
			pda_name: None,
			constraints: Vec::new(),
			docs: Vec::new(),
		});
		let locks = crate::locks::analyze(&ir, &[]).expect("locks analysis");
		let spec = build_spec(&ir, &locks, 1);
		assert_eq!(spec.instructions[0].payload_size, Some(27)); // 1 disc + 1 ver + 8 u64 + 17 String<16>

		let markdown = render_spec(&spec, SpecFormat::Markdown).expect("markdown");
		assert!(markdown.contains("- `config` matches PDA `config`."));
		assert!(!markdown.contains("- `hinted_config` matches PDA `config`."));
		assert!(!markdown.contains("- `unnamed_pda` matches PDA"));

		let kani = render_spec(&spec, SpecFormat::Kani).expect("kani");
		assert!(kani.contains("`config` wrong PDA seeds or non-canonical bump (`config`)"));
		assert!(!kani.contains("`hinted_config` wrong PDA seeds"));
		assert!(!kani.contains("`unnamed_pda` wrong PDA seeds"));

		let overlay = render_spec(&spec, SpecFormat::QedOverlay).expect("qedoverlay");
		assert!(overlay.contains("hintedConfig = \"config\""));
	}

	#[test]
	fn all_five_formats_render_and_filter_instruction_works() {
		let ir = sample_ir();
		let locks = crate::locks::analyze(&ir, &[]).expect("locks analysis");
		let mut spec = build_spec(&ir, &locks, 1);

		let markdown = render_spec(&spec, SpecFormat::Markdown).expect("markdown");
		assert!(markdown.contains("# `demo_program` Spec Card"));
		assert!(markdown.contains("## Account Layouts"));
		assert!(markdown.contains("| 0 | 1 | `discriminator` | `u8` (= `1`) |"));
		assert!(markdown.contains("| 1 | 1 | `migration_version` | `u8` |"));
		assert!(markdown.contains("| 3 | 8 | `balance` | `u64` |"));
		assert!(markdown.contains("## PDA Derivations"));
		assert!(markdown.contains("b\"config\", 0x00ff"));
		assert!(markdown.contains("owner: Address"));
		assert!(markdown.contains("## Write-Lock Hotspots"));
		assert!(markdown.contains("| `config` |"));
		assert!(markdown.contains("| read_config | false |"));
		assert!(markdown.contains("## Custom Errors"));
		assert!(markdown.contains("| `Unauthorized` | `0` |"));
		assert!(markdown.contains("`SPEC-DEMO-01` — `update_config`"));
		assert!(markdown.contains("### Accounts"));
		assert!(markdown.contains("| 0 | `admin` | true | true | false | — | signer |"));
		assert!(markdown.contains(
			"| 2 | `system_program` | false | false | false | `11111111111111111111111111111111` | — |"
		));
		assert!(markdown.contains("- `admin.is_signer()` holds."));
		assert!(markdown.contains("- `config.is_writable()` holds."));
		assert!(
			markdown.contains("- `system_program.address() == 11111111111111111111111111111111`.")
		);
		assert!(markdown.contains("- `config` matches PDA `config`."));
		assert!(markdown.contains("**Always serializes with:** read_config, update_config"));
		assert!(markdown.contains("**May contend with:** read_config"));
		assert!(markdown.contains("TODO(human)"));
		// `Config` and `update_config` emit non-zero `u8` migration_version rows; `Note` and `read_config` emit none.
		assert_eq!(
			markdown
				.matches("| 1 | 1 | `migration_version` | `u8` |")
				.count(),
			2
		);
		assert!(!markdown.contains("`u0`"));

		let kani = render_spec(&spec, SpecFormat::Kani).expect("kani");
		assert!(kani.contains("fn verify_update_config_entrypoint_guards()"));
		assert!(kani.contains("admin_is_signer"));
		assert!(kani.contains("config_is_writable"));
		assert!(!kani.contains("system_program_is_signer"));
		assert!(!kani.contains("system_program_is_writable"));
		assert!(kani.contains("writable_slots_distinct"));
		assert_eq!(kani.matches("writable_slots_distinct").count(), 2); // 1 decl + 1 term on update_config only
		assert!(kani.contains("MissingRequiredSignature"));
		assert!(kani.contains("AccountNotWritable"));
		assert!(kani.contains("InvalidSeeds"));
		assert!(kani.contains("TODO(human)"));

		// Verify 3 writable slots also trigger writable_slots_distinct (`>= 2`, not `== 2`).
		let mut three_writable = spec.clone();
		three_writable.instructions[0].accounts[2].writable = true;
		let kani_three = render_spec(&three_writable, SpecFormat::Kani).expect("kani 3 writable");
		assert!(kani_three.contains("distinct keys across: admin, config, system_program"));

		let overlay = render_spec(&spec, SpecFormat::QedOverlay).expect("qedoverlay");
		assert!(overlay.contains("schema_version = 1"));
		assert!(overlay.contains("name = \"updateConfig\""));
		assert!(overlay.contains("[instruction.account_layouts]"));
		assert!(overlay.contains("config = \"config\""));
		assert!(overlay.contains("# Account field layouts"));
		assert!(overlay.contains("offset=3 size=8 name=balance type=u64"));

		let cvlr = render_spec(&spec, SpecFormat::Cvlr).expect("cvlr");
		assert!(cvlr.contains("pub fn rule_update_config_invariants()"));
		assert!(cvlr.contains("slot[0] `admin`: signer=true, writable=true, optional=false"));
		assert!(cvlr.contains("slot[1] `user_vault`: signer=false, writable=true, optional=true"));
		assert!(cvlr.contains("cvlr_assert!(false);"));

		let json = render_spec(&spec, SpecFormat::Json).expect("json");
		let parsed: serde_json::Value = serde_json::from_str(&json).expect("valid json");
		assert_eq!(parsed["schemaVersion"], 1);
		assert_eq!(parsed["program"], "demo_program");

		// Filter by rust_name (distinct from IDL name).
		let mut by_rust = spec.clone();
		filter_instruction(&mut by_rust, "ReadConfigInstruction").expect("filter by rust_name");
		assert_eq!(by_rust.instructions.len(), 1);
		assert_eq!(by_rust.instructions[0].name, "read_config");

		// Filter by IDL name.
		filter_instruction(&mut spec, "UpdateConfig").expect("filter matches");
		assert_eq!(spec.instructions.len(), 1);
		assert_eq!(spec.instructions[0].name, "update_config");

		// Also cover hotspot with no readers and instruction with only `may` conflicts.
		spec.hotspots[0].readers.clear();
		spec.instructions[0].always_conflicts_with.clear();
		spec.instructions[0].may_conflicts_with = vec!["peer_ix".to_owned()];
		let markdown_may_only = render_spec(&spec, SpecFormat::Markdown).expect("markdown");
		assert!(markdown_may_only.contains("| — | false |"));
		assert!(markdown_may_only.contains("### Write-Lock Conflicts"));
		assert!(!markdown_may_only.contains("**Always serializes with:**"));
		assert!(markdown_may_only.contains("**May contend with:** peer_ix"));

		// Verify empty sections are omitted cleanly across Markdown and QedOverlay.
		let empty_spec = ProgramSpec {
			schema_version: SPEC_SCHEMA_VERSION,
			program: "empty_program".to_owned(),
			public_key: "11111111111111111111111111111111".to_owned(),
			accounts: Vec::new(),
			pdas: Vec::new(),
			instructions: vec![InstructionSpec {
				id: "SPEC-EMPTY-01".to_owned(),
				name: "noop".to_owned(),
				rust_name: "Noop".to_owned(),
				discriminator: 0,
				discriminator_bytes: 1,
				migration_version_bytes: 0,
				payload_size: None,
				accounts: Vec::new(),
				arguments: Vec::new(),
				always_conflicts_with: Vec::new(),
				may_conflicts_with: Vec::new(),
				docs: Vec::new(),
			}],
			errors: Vec::new(),
			hotspots: Vec::new(),
		};
		let empty_md = render_spec(&empty_spec, SpecFormat::Markdown).expect("empty md");
		assert!(!empty_md.contains("## Account Layouts"));
		assert!(!empty_md.contains("## PDA Derivations"));
		assert!(!empty_md.contains("## Write-Lock Hotspots"));
		assert!(!empty_md.contains("## Custom Errors"));
		assert!(!empty_md.contains("### Accounts"));
		assert!(!empty_md.contains("### Write-Lock Conflicts"));
		assert!(empty_md.contains("dynamic bytes"));
		let empty_kani = render_spec(&empty_spec, SpecFormat::Kani).expect("empty kani");
		assert!(!empty_kani.contains("data_len"));
		let empty_overlay =
			render_spec(&empty_spec, SpecFormat::QedOverlay).expect("empty overlay");
		assert!(!empty_overlay.contains("[instruction.account_layouts]"));
		assert!(!empty_overlay.contains("# Account field layouts"));

		let missing = filter_instruction(&mut spec, "nonexistent")
			.expect_err("unknown instruction must fail");
		assert!(matches!(missing, SpecError::UnknownInstruction { .. }));
	}

	#[test]
	fn spec_project_matches_counter_program_layout_and_write_refuses_links() {
		let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
			.parent()
			.and_then(Path::parent)
			.expect("workspace root");
		let counter_dir = workspace_root.join("examples/counter_program");
		let spec = spec_project(&counter_dir).expect("counter spec");

		assert_eq!(spec.program, "counter_program");
		assert_eq!(spec.accounts.len(), 1);
		assert_eq!(spec.accounts[0].name, "CounterState");
		assert_eq!(spec.accounts[0].total_size, Some(11));
		assert_eq!(spec.accounts[0].fields[1].name, "count");
		assert_eq!(spec.accounts[0].fields[1].offset, Some(3));
		assert_eq!(spec.accounts[0].fields[1].size, Some(8));

		let temp = tempfile::tempdir().expect("temp dir");
		let root = std::fs::canonicalize(temp.path()).expect("canon");
		let target = root.join("nested/spec.md");
		write_spec_output(&target, b"# Spec\n").expect("write spec");
		assert_eq!(std::fs::read_to_string(&target).expect("read"), "# Spec\n");

		// A corrupt migrations/manifest.json surfaces as SpecError::Idl.
		let bad_proj = root.join("bad_mig_proj");
		crate::init_project(&bad_proj, "bad_mig_prog", false).expect("init temp project");
		let manifest_path = bad_proj.join("Cargo.toml");
		let manifest_text = std::fs::read_to_string(&manifest_path).expect("read Cargo.toml");
		std::fs::write(&manifest_path, format!("{manifest_text}\n[workspace]\n"))
			.expect("isolate Cargo.toml");
		std::fs::create_dir_all(bad_proj.join("migrations")).expect("create migrations dir");
		std::fs::write(bad_proj.join("migrations/manifest.json"), "{invalid json")
			.expect("write corrupt manifest");
		let bad_err = spec_project(&bad_proj).expect_err("corrupt migration manifest must fail");
		assert!(matches!(bad_err, SpecError::Idl(_)));

		#[cfg(unix)]
		{
			let link = root.join("link");
			std::os::unix::fs::symlink(root.join("nested"), &link).expect("symlink");
			let refused = write_spec_output(&link.join("spec.md"), b"no")
				.expect_err("symlinked output must fail");
			assert!(matches!(refused, SpecError::UnsafeOutput { .. }));
		}
	}
}
