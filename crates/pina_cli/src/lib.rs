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
pub mod release;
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
	let ParsedProgramWithManifest {
		ir,
		files,
		manifest,
	} = parse_program_with_manifest(program_path, name_override)?;
	let needs_migration_constants = ir.accounts.iter().any(ir::AccountIr::is_migratable)
		|| ir.instructions.iter().any(ir::InstructionIr::is_migratable)
		|| ir.events.iter().any(ir::EventIr::is_migratable);
	let migrations = needs_migration_constants
		.then(|| {
			let manifest = manifest?;
			migrations::idl_migration_metadata_from_parsed(program_path, manifest, &ir, &files)
		})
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

/// Program IR, parsed source syntax trees, and loaded migration manifest from a
/// single parse pass.
pub(crate) struct ParsedProgramWithManifest {
	pub(crate) ir: ir::ProgramIr,
	pub(crate) files: Vec<parse::module_resolver::ResolvedFile>,
	pub(crate) manifest: Result<Option<pina_abi::MigrationManifest>, migrations::MigrationError>,
}

/// Parse a Pina program crate together with its source syntax trees and loaded
/// migration manifest so callers that also verify migration history do not
/// re-read the manifest or re-parse every source file.
pub(crate) fn parse_program_with_manifest(
	program_path: &Path,
	name_override: Option<&str>,
) -> Result<ParsedProgramWithManifest, IdlError> {
	let manifest = migrations::load_program_manifest(program_path);
	let auto = manifest
		.as_ref()
		.ok()
		.and_then(Option::as_ref)
		.map_or_else(pina_abi::MigrationAuto::none, |manifest| {
			manifest.auto.clone()
		});
	let (ir, files) = parse::parse_program_with_sources(program_path, name_override, &auto)?;
	Ok(ParsedProgramWithManifest {
		ir,
		files,
		manifest,
	})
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

/// Deserialize JSON bytes through `serde_json::from_str` (`StrRead`) so the CLI
/// binary does not instantiate a second full `serde_json::Deserializer` for
/// `SliceRead`.
pub(crate) fn json_from_slice<T: serde::de::DeserializeOwned>(
	bytes: &[u8],
) -> Result<T, serde_json::Error> {
	match std::str::from_utf8(bytes) {
		Ok(text) => serde_json::from_str(text),
		Err(err) => Err(<serde_json::Error as serde::de::Error>::custom(err)),
	}
}

/// Parse a TOML document into a [`toml::Value`] through a single
/// monomorphization so callers do not instantiate separate `toml::Table` and
/// `toml::Value` deserializers.
#[inline(never)]
pub(crate) fn parse_toml_value(input: &str) -> Result<toml::Value, toml::de::Error> {
	toml::from_str(input)
}

/// Format a string as a quoted TOML basic string literal without requiring
/// `toml`'s `display` serializer feature.
pub(crate) fn format_toml_string(value: &str) -> String {
	use std::fmt::Write as _;

	let mut out = String::with_capacity(value.len() + 2);
	out.push('"');
	for ch in value.chars() {
		match ch {
			'\\' => out.push_str("\\\\"),
			'"' => out.push_str("\\\""),
			'\n' => out.push_str("\\n"),
			'\r' => out.push_str("\\r"),
			'\t' => out.push_str("\\t"),
			c if c.is_control() => {
				let _ = write!(out, "\\u{:04x}", u32::from(c));
			}
			c => out.push(c),
		}
	}
	out.push('"');
	out
}

/// Format a TOML key, quoting it whenever it is not a valid bare key.
fn format_toml_key(key: &str) -> std::borrow::Cow<'_, str> {
	if !key.is_empty()
		&& key
			.bytes()
			.all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
	{
		std::borrow::Cow::Borrowed(key)
	} else {
		std::borrow::Cow::Owned(format_toml_string(key))
	}
}

/// Format an `f64` as a valid TOML float literal, preserving integral values
/// with a `.0` suffix and using lowercase `nan`/`inf`/`-inf` spellings.
fn format_toml_float(num: f64) -> String {
	if num.is_nan() {
		"nan".to_owned()
	} else if num.is_infinite() {
		if num.is_sign_negative() {
			"-inf".to_owned()
		} else {
			"inf".to_owned()
		}
	} else {
		let text = num.to_string();
		if text.contains('.') {
			text
		} else {
			format!("{text}.0")
		}
	}
}

/// Format a [`toml::Table`]'s entries as comma-separated `key = value` pairs.
pub(crate) fn format_toml_table_entries(table: &toml::Table) -> String {
	table
		.iter()
		.map(|(key, value)| format!("{} = {}", format_toml_key(key), format_toml_value(value)))
		.collect::<Vec<_>>()
		.join(", ")
}

/// Render a [`toml::Value`] as inline TOML without requiring `toml`'s `display`
/// serializer feature.
pub(crate) fn format_toml_value(value: &toml::Value) -> String {
	match value {
		toml::Value::String(text) => format_toml_string(text),
		toml::Value::Integer(num) => num.to_string(),
		toml::Value::Float(num) => format_toml_float(*num),
		toml::Value::Boolean(flag) => flag.to_string(),
		toml::Value::Datetime(dt) => dt.to_string(),
		toml::Value::Array(items) => {
			let joined = items
				.iter()
				.map(format_toml_value)
				.collect::<Vec<_>>()
				.join(", ");
			format!("[{joined}]")
		}
		toml::Value::Table(table) => format!("{{ {} }}", format_toml_table_entries(table)),
	}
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

pub(crate) fn compact_json(pretty: &str) -> String {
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

/// Shared single-monomorphization `syn::visit::Visit` adapter so the CLI binary
/// instantiates the full `syn` AST visitor table once instead of once per caller.
struct SharedAstVisitor<'a, 'ast> {
	on_macro: Option<&'a mut dyn FnMut(&'ast syn::Macro)>,
	on_call: Option<&'a mut dyn FnMut(&'ast syn::ExprCall)>,
}

impl<'ast> syn::visit::Visit<'ast> for SharedAstVisitor<'_, 'ast> {
	fn visit_macro(&mut self, item: &'ast syn::Macro) {
		if let Some(callback) = &mut self.on_macro {
			callback(item);
		}
		syn::visit::visit_macro(self, item);
	}

	fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
		if let Some(callback) = &mut self.on_call {
			callback(call);
		}
		syn::visit::visit_expr_call(self, call);
	}

	// Leaf and non-executable subtrees that cannot contain a `declare_id!` macro
	// or `Accounts::try_from(...)` call.
	fn visit_use_tree(&mut self, _: &'ast syn::UseTree) {}

	fn visit_visibility(&mut self, _: &'ast syn::Visibility) {}

	fn visit_ident(&mut self, _: &'ast syn::Ident) {}

	fn visit_lit(&mut self, _: &'ast syn::Lit) {}

	fn visit_attribute(&mut self, _: &'ast syn::Attribute) {}

	fn visit_generics(&mut self, _: &'ast syn::Generics) {}

	fn visit_signature(&mut self, _: &'ast syn::Signature) {}

	fn visit_item_struct(&mut self, _: &'ast syn::ItemStruct) {}

	fn visit_item_enum(&mut self, _: &'ast syn::ItemEnum) {}

	fn visit_item_union(&mut self, _: &'ast syn::ItemUnion) {}

	fn visit_item_type(&mut self, _: &'ast syn::ItemType) {}

	fn visit_item_trait_alias(&mut self, _: &'ast syn::ItemTraitAlias) {}
}

pub(crate) fn visit_file_macros<'ast>(
	file: &'ast syn::File,
	on_macro: &mut dyn FnMut(&'ast syn::Macro),
) {
	use syn::visit::Visit as _;

	let mut visitor = SharedAstVisitor {
		on_macro: Some(on_macro),
		on_call: None,
	};
	visitor.visit_file(file);
}

pub(crate) fn visit_expr_calls<'ast>(
	expr: &'ast syn::Expr,
	on_call: &mut dyn FnMut(&'ast syn::ExprCall),
) {
	use syn::visit::Visit as _;

	let mut visitor = SharedAstVisitor {
		on_macro: None,
		on_call: Some(on_call),
	};
	visitor.visit_expr(expr);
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

	#[test]
	fn format_toml_string_escapes_control_and_special_characters() {
		let raw = "a\\b\"c\nd\re\tf\x08g";
		let formatted = format_toml_string(raw);
		assert_eq!(formatted, "\"a\\\\b\\\"c\\nd\\re\\tf\\u0008g\"");
		let parsed = parse_toml_value(&format!("key = {formatted}")).expect("valid TOML");
		assert_eq!(parsed["key"].as_str(), Some(raw));
	}

	#[test]
	fn format_toml_key_and_float_preserve_toml_syntax() {
		assert_eq!(format_toml_key("alpha-1_2").as_ref(), "alpha-1_2");
		assert_eq!(format_toml_key("").as_ref(), "\"\"");
		assert_eq!(format_toml_key("a.b").as_ref(), "\"a.b\"");
		assert_eq!(format_toml_float(1.0), "1.0");
		assert_eq!(format_toml_float(1.5), "1.5");
		assert_eq!(format_toml_float(f64::INFINITY), "inf");
		assert_eq!(format_toml_float(f64::NEG_INFINITY), "-inf");
		assert_eq!(format_toml_float(f64::NAN), "nan");
	}

	#[test]
	fn json_from_slice_parses_utf8_and_rejects_invalid_utf8() {
		let parsed: serde_json::Value = json_from_slice(br#"{"ok":true}"#).expect("valid json");
		assert_eq!(parsed["ok"], true);
		assert!(json_from_slice::<serde_json::Value>(&[0xff, 0xfe]).is_err());
	}

	#[test]
	fn shared_ast_visitor_traverses_nested_macros_and_calls() {
		let file: syn::File = syn::parse_str(
			r#"
			#![allow(dead_code)]
			use std::fmt;
			pub struct S<T> where T: Copy { x: T }
			pub enum E { A = 1 }
			pub union U { a: u8 }
			pub type Alias = u8;
			pub trait TA = Copy;
			impl<T> S<T> where T: Copy {}
			#[allow(unused)]
			pub fn wrapper<T: Copy>() where T: Copy {
				let _x = helper(1);
				declare_id!("11111111111111111111111111111111");
			}
			"#,
		)
		.expect("parse fixture file");
		let mut macro_names = Vec::new();
		visit_file_macros(&file, &mut |m| {
			let name = m
				.path
				.segments
				.iter()
				.map(|seg| seg.ident.to_string())
				.collect::<Vec<_>>()
				.join("::");
			macro_names.push(name);
		});
		assert_eq!(macro_names, vec!["declare_id"]);

		let expr: syn::Expr = syn::parse_str(
			"(|| { let _ = vec![1]; UpdateAccounts::try_from((program_id, accounts)) })()",
		)
		.expect("parse closure call");
		let mut call_count = 0usize;
		visit_expr_calls(&expr, &mut |_| call_count += 1);
		assert_eq!(call_count, 2);
	}
}
