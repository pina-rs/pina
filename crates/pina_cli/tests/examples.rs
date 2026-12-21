use std::fs;
use std::path::Path;

use codama_nodes::RootNode;
use pina_cli::generate_idl;
use pina_cli::project::Project;
use serde_json::Value;

const EXAMPLES: &[&str] = &[
	"account_realloc_program",
	"compact_accounts_program",
	"counter_program",
	"custom_errors_program",
	"declare_id_program",
	"declare_program",
	"duplicate_mutable_accounts_program",
	"escrow_program",
	"events_program",
	"float_accounts_program",
	"heap_alloc_program",
	"hello_solana_program",
	"optional_accounts_program",
	"pina_bpf_program",
	"pod_types_program",
	"profile_program",
	"prop_amm_program",
	"role_registry_program",
	"staking_rewards_program",
	"system_accounts_program",
	"sysvar_checks_program",
	"todo_program",
	"transfer_sol_program",
	"validation_program",
	"vesting_program",
];

fn workspace_root() -> &'static Path {
	// The test binary runs from the workspace root.
	Path::new(env!("CARGO_MANIFEST_DIR"))
		.parent()
		.and_then(|p| p.parent())
		.unwrap_or_else(|| Path::new("."))
}

fn example_program_idl(example: &str) -> RootNode {
	let root = workspace_root();
	generate_idl(&root.join("examples").join(example), None)
		.unwrap_or_else(|e| panic!("IDL generation failed for {example}: {e}"))
}

fn assert_matches_committed_idl(example: &str) {
	let root = workspace_root();
	let committed_path = root.join("codama/idls").join(format!("{example}.json"));
	let committed_raw = fs::read_to_string(&committed_path)
		.unwrap_or_else(|e| panic!("failed to read {}: {e}", committed_path.display()));
	let committed: Value = serde_json::from_str(&committed_raw)
		.unwrap_or_else(|e| panic!("failed to parse {}: {e}", committed_path.display()));
	let generated: Value = serde_json::to_value(example_program_idl(example))
		.unwrap_or_else(|e| panic!("failed to serialize generated IDL for {example}: {e}"));

	assert_eq!(
		generated,
		committed,
		"generated IDL for {example} diverged from {}",
		committed_path.display()
	);
}

#[test]
fn counter_program_idl() {
	let idl = example_program_idl("counter_program");
	insta::assert_json_snapshot!("counter_program", idl);
}

#[test]
fn escrow_program_idl() {
	let idl = example_program_idl("escrow_program");
	insta::assert_json_snapshot!("escrow_program", idl);
}

#[test]
fn todo_program_idl() {
	let idl = example_program_idl("todo_program");
	insta::assert_json_snapshot!("todo_program", idl);
}

#[test]
fn transfer_sol_idl() {
	let idl = example_program_idl("transfer_sol_program");
	insta::assert_json_snapshot!("transfer_sol_program", idl);
}

#[test]
fn hello_solana_idl() {
	let idl = example_program_idl("hello_solana_program");
	insta::assert_json_snapshot!("hello_solana_program", idl);
}

#[test]
fn compact_accounts_idl_preserves_multiple_dynamic_tails() {
	let idl = serde_json::to_value(example_program_idl("compact_accounts_program"))
		.unwrap_or_else(|error| panic!("serialize compact_accounts_program IDL: {error}"));
	let fields = idl
		.pointer("/program/accounts/0/data/fields")
		.and_then(Value::as_array)
		.expect("compact account fields");
	assert_eq!(fields.len(), 10);
	// `migrationVersion` is inserted after the discriminator, shifting every
	// payload field by one index.
	let featured_entry = &fields[5];
	let title = &fields[6];
	let entries = &fields[7];
	let markers = &fields[8];
	let note = &fields[9];

	assert_eq!(
		featured_entry.pointer("/name").and_then(Value::as_str),
		Some("featuredEntry"),
	);
	assert_eq!(
		featured_entry.pointer("/type/kind").and_then(Value::as_str),
		Some("optionTypeNode"),
	);
	assert_eq!(
		featured_entry
			.pointer("/type/fixed")
			.and_then(Value::as_bool),
		Some(true),
	);
	assert_eq!(
		title.pointer("/name").and_then(Value::as_str),
		Some("title")
	);
	assert_eq!(
		title.pointer("/type/type/kind").and_then(Value::as_str),
		Some("sizePrefixTypeNode"),
	);
	assert_eq!(
		title
			.pointer("/type/type/type/encoding")
			.and_then(Value::as_str),
		Some("utf8"),
	);
	assert_eq!(
		entries.pointer("/name").and_then(Value::as_str),
		Some("entries")
	);
	assert_eq!(
		entries.pointer("/type/count/kind").and_then(Value::as_str),
		Some("prefixedCountNode"),
	);
	assert_eq!(
		entries
			.pointer("/type/count/prefix/type/type/format")
			.and_then(Value::as_str),
		Some("u16"),
	);
	assert_eq!(
		entries.pointer("/type/item/format").and_then(Value::as_str),
		Some("u64"),
	);
	assert_eq!(
		markers.pointer("/name").and_then(Value::as_str),
		Some("markers")
	);
	assert_eq!(
		markers.pointer("/type/kind").and_then(Value::as_str),
		Some("sizePrefixTypeNode"),
	);
	assert_eq!(
		markers
			.pointer("/type/prefix/type/type/format")
			.and_then(Value::as_str),
		Some("u64"),
	);
	assert_eq!(
		markers.pointer("/type/type/kind").and_then(Value::as_str),
		Some("bytesTypeNode"),
	);
	assert_eq!(note.pointer("/name").and_then(Value::as_str), Some("note"));
	assert_eq!(
		note.pointer("/type/kind").and_then(Value::as_str),
		Some("optionTypeNode"),
	);
	assert_eq!(
		note.pointer("/type/item/kind").and_then(Value::as_str),
		Some("sizePrefixTypeNode"),
	);
	assert_eq!(
		note.pointer("/type/item/type/encoding")
			.and_then(Value::as_str),
		Some("utf8"),
	);
}

#[test]
fn pod_types_program_idl_emits_defined_types() {
	let idl = serde_json::to_value(example_program_idl("pod_types_program"))
		.unwrap_or_else(|error| panic!("serialize pod_types_program IDL: {error}"));
	let defined_types = idl
		.pointer("/program/definedTypes")
		.and_then(Value::as_array)
		.expect("pod_types_program definedTypes");
	let names: Vec<&str> = defined_types
		.iter()
		.filter_map(|entry| entry.pointer("/name").and_then(Value::as_str))
		.collect();
	assert!(names.contains(&"feeTier"), "missing feeTier in {names:?}");
	assert!(
		names.contains(&"feeConfig"),
		"missing feeConfig in {names:?}"
	);
	assert!(
		names.contains(&"marketPolicy"),
		"missing marketPolicy in {names:?}"
	);
}

#[test]
fn committed_example_idls_match_generated_output() {
	for example in [
		"compact_accounts_program",
		"counter_program",
		"escrow_program",
		"heap_alloc_program",
		"hello_solana_program",
		"pod_types_program",
		"todo_program",
		"transfer_sol_program",
	] {
		assert_matches_committed_idl(example);
	}
}

#[test]
fn every_example_is_a_complete_pina_project() {
	let examples_dir = workspace_root().join("examples");

	for example in EXAMPLES {
		let root = examples_dir.join(example);
		let project = Project::discover(&root)
			.unwrap_or_else(|error| panic!("discover {example} through pina.toml: {error}"));

		assert_eq!(
			project.root,
			root.canonicalize()
				.unwrap_or_else(|error| panic!("canonicalize {example} root: {error}"))
		);
		assert_eq!(project.package_name, *example);

		let surfpool_manifest = root.join("tests/surfpool/Cargo.toml");
		let surfpool_cargo = fs::read_to_string(&surfpool_manifest)
			.unwrap_or_else(|error| panic!("read {}: {error}", surfpool_manifest.display()));
		assert!(surfpool_cargo.contains("pina_test = { workspace = true }"));
		assert!(!surfpool_cargo.contains("pina_test = { path ="));
		assert!(root.join("tests/surfpool/src/lib.rs").is_file());
	}
}
