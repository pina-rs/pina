//! <!-- {=cratePinaCliOverview|trim|linePrefix:"//! ":true} -->
//! `pina_cli` is the developer CLI (`pina`) and embeddable library for Pina Solana programs. It discovers projects from `pina.toml` or Cargo metadata and drives scaffolding, security linting, write-lock analysis, interactive lock maps, formal Spec Card generation, SBPF v3 and air-gapped verifiable builds, ABI migration workflows, Codama IDL extraction and on-chain publication, multi-language client and CLI generation, static and trace-driven CU profiling, live-traffic upgrade rehearsal, deployment planning, and bundled offline agent skills and terminal docs.<!-- {/cratePinaCliOverview} -->

#![allow(missing_docs)]
pub mod abi;
pub mod build;
mod client_compute_units;
mod client_manifest;
mod client_migrations;
pub mod codama;
pub mod codegen;
mod compact_capacity;
pub mod compute_units;
pub mod cpi;
pub mod deploy;
pub mod doctor;
pub mod error;
pub mod explain;
pub mod idl_metadata;
pub mod import_idl;
pub mod init;
pub mod ir;
pub mod keys;
pub mod lint;
pub mod lint_catalog;
pub mod lint_driver;
pub mod lint_reference;
pub mod lint_toolchain;
pub mod locks;
pub mod map;
pub mod migrations;
mod npm_isolation;
pub mod parse;
mod path_security;
pub mod profile;
pub mod profile_trace;
pub mod project;
pub mod rehearse;
pub mod skill;
pub(crate) mod solana_loader;
pub mod spec;
pub mod tools;
#[doc(hidden)]
pub mod ui;
pub mod verification;
pub mod verify_anchor;
pub mod verify_audit;
pub mod verify_builder;
pub mod verify_program;
pub mod verify_schema;
pub mod verify_toolchains;
pub mod workflow;

mod dart_client;
mod dart_events;
mod generation_manifest;
mod js_client;
mod js_events;
#[cfg(all(test, unix))]
#[path = "../tests/support/mod.rs"]
mod test_support;
mod verifiable;

use std::path::Path;

use codama_nodes::RootNode;
pub use pina_abi::MigrationVersionType;

pub use crate::codama::ProjectGenerateOptions;
pub use crate::codama::ProjectGenerateOutput;
pub use crate::codama::generate_project_clients;
use crate::codegen::try_ir_to_root_node_with_migrations;
use crate::compute_units::MeasurementUse;
pub use crate::cpi::CpiGenerateOptions;
pub use crate::cpi::generate_cpi_crate;
pub use crate::cpi::generate_cpi_crate_from_reader;
pub use crate::cpi::generate_cpi_crate_from_reader_with_config;
use crate::error::IdlError;
pub use crate::init::InitOptions;
pub use crate::init::init_project;
pub use crate::init::init_project_with_options;
pub use crate::init::print_next_steps;
pub use crate::init::print_next_steps_with_options;
use crate::parse::parse_program_with_auto;
pub use crate::project::GenerationMode;

/// Generate a Codama IDL `RootNode` from a Pina program crate.
///
/// `program_path` should point to the crate root (the directory containing
/// `Cargo.toml`). If `name_override` is provided it replaces the package name
/// from `Cargo.toml`.
///
/// A `compute-units.json` beside the manifest attaches each recorded
/// instruction's measured compute units and requested limit as its
/// `pinaComputeUnits` plugin. A measurement for an instruction the program no
/// longer declares is reported on stderr and ignored, so renaming an
/// instruction never stops IDL generation.
pub fn generate_idl(
	program_path: &Path,
	name_override: Option<&str>,
) -> Result<RootNode, IdlError> {
	generate_idl_with(program_path, name_override, MeasurementUse::Lenient)
}

/// Generate an IDL, choosing what happens to recorded compute unit
/// measurements.
pub(crate) fn generate_idl_with(
	program_path: &Path,
	name_override: Option<&str>,
	measurements: MeasurementUse,
) -> Result<RootNode, IdlError> {
	let ir = parse_program_ir(program_path, name_override)?;
	let needs_migration_constants = ir.accounts.iter().any(ir::AccountIr::is_migratable)
		|| ir.instructions.iter().any(ir::InstructionIr::is_migratable)
		|| ir.events.iter().any(ir::EventIr::is_migratable);
	let migrations = needs_migration_constants
		.then(|| migrations::idl_migration_metadata(program_path))
		.transpose()
		.map_err(|error| IdlError::Other(error.to_string()))?
		.flatten();
	let mut root = try_ir_to_root_node_with_migrations(&ir, migrations.as_ref())?;
	let warning = compute_units::attach_compute_unit_budgets(program_path, &mut root, measurements)
		.map_err(|error| IdlError::Other(error.to_string()))?;

	if let Some(warning) = warning {
		eprintln!("warning: {warning}");
	}

	Ok(root)
}

/// Parse a Pina program crate into the intermediate representation that IDL
/// generation lowers.
pub(crate) fn parse_program_ir(
	program_path: &Path,
	name_override: Option<&str>,
) -> Result<ir::ProgramIr, IdlError> {
	// The manifest is the checked-in policy source, so IDL discovery marks the
	// same contracts the macros enveloped.
	let auto = migrations::manifest_auto_policy(program_path);

	parse_program_with_auto(program_path, name_override, &auto)
}

/// Deserialize a Codama [`RootNode`] through a single `serde_json::from_str`
/// monomorphization so the CLI binary does not duplicate the large Codama
/// deserializer across `from_slice` and `from_value`.
#[inline(never)]
pub(crate) fn parse_codama_root(input: &str) -> Result<RootNode, serde_json::Error> {
	serde_json::from_str(input)
}

/// Serialize a Codama [`RootNode`] with pretty formatting through a single
/// monomorphization so neither library CGUs nor the `pina` binary duplicate
/// the Codama serializer.
#[doc(hidden)]
#[inline(never)]
pub fn serialize_codama_root_pretty(root: &RootNode) -> Result<String, serde_json::Error> {
	serde_json::to_string_pretty(root)
}

/// Serialize a Codama [`RootNode`] in either pretty or compact JSON while
/// preserving exact field order and reusing [`serialize_codama_root_pretty`].
#[doc(hidden)]
pub fn serialize_codama_root(root: &RootNode, pretty: bool) -> Result<String, serde_json::Error> {
	let encoded = serialize_codama_root_pretty(root)?;

	if pretty {
		Ok(encoded)
	} else {
		Ok(compact_json(&encoded))
	}
}

/// Convert a Codama [`RootNode`] to [`serde_json::Value`] without
/// monomorphizing `serde_json::value::Serializer` for the Codama AST.
///
/// Generated in-memory roots may nest arrays arbitrarily deeply, so the
/// internal parse disables `serde_json`'s default 128-level recursion limit
/// while disk-backed IDL reads continue to enforce it.
pub(crate) fn codama_root_to_value(
	root: &RootNode,
) -> Result<serde_json::Value, serde_json::Error> {
	let encoded = serialize_codama_root_pretty(root)?;
	let mut deserializer = serde_json::Deserializer::from_str(&encoded);
	deserializer.disable_recursion_limit();
	serde::Deserialize::deserialize(&mut deserializer)
}

fn compact_json(pretty: &str) -> String {
	let mut out = String::with_capacity(pretty.len());
	let mut in_string = false;
	let mut escaped = false;

	for ch in pretty.chars() {
		if in_string {
			out.push(ch);
			if escaped {
				escaped = false;
			} else if ch == '\\' {
				escaped = true;
			} else if ch == '"' {
				in_string = false;
			}
		} else if ch == '"' {
			in_string = true;
			out.push(ch);
		} else if !ch.is_ascii_whitespace() {
			out.push(ch);
		}
	}

	out
}

#[cfg(test)]
mod codama_serde_tests {
	use codama_nodes::ArrayTypeNode;
	use codama_nodes::DefinedTypeNode;
	use codama_nodes::FixedCountNode;
	use codama_nodes::NumberFormat;
	use codama_nodes::NumberTypeNode;
	use codama_nodes::ProgramNode;
	use codama_nodes::RootNode;
	use codama_nodes::TypeNode;

	use super::*;

	#[test]
	fn compact_json_preserves_strings_escapes_and_field_order() {
		let pretty = "{\n  \"b\": \"hello \\\"world\\\" \\\\ \",\n  \"a\": [1, 2, true]\n}";
		assert_eq!(
			compact_json(pretty),
			"{\"b\":\"hello \\\"world\\\" \\\\ \",\"a\":[1,2,true]}"
		);
	}

	#[test]
	fn serialize_and_value_helpers_round_trip_root_node() {
		let root = RootNode::new(ProgramNode::new("demo", "11111111111111111111111111111111"));
		let pretty = serialize_codama_root(&root, true).unwrap();
		let compact = serialize_codama_root(&root, false).unwrap();
		let expected_compact = serde_json::to_string(&root).unwrap();

		assert!(pretty.contains('\n'));
		assert_eq!(compact, expected_compact);

		let parsed = parse_codama_root(&compact).unwrap();
		assert_eq!(parsed.program.name.as_ref(), "demo");

		let value = codama_root_to_value(&root).unwrap();
		assert_eq!(value["program"]["name"], "demo");

		// Verify deeply nested generated types beyond serde_json's 128-level limit still convert.
		let mut nested: TypeNode = NumberTypeNode::le(NumberFormat::U8).into();
		for _ in 0..140 {
			nested = ArrayTypeNode::new(nested, FixedCountNode::new(1)).into();
		}
		let mut deep_program = ProgramNode::new("deep", "11111111111111111111111111111111");
		deep_program
			.defined_types
			.push(DefinedTypeNode::new("DeepArray", nested));
		let deep_root = RootNode::new(deep_program);
		let deep_value = codama_root_to_value(&deep_root).unwrap();
		assert_eq!(deep_value["program"]["name"], "deep");
	}
}
