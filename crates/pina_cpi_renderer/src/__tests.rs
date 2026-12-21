use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use codama_nodes::ArrayTypeNode;
use codama_nodes::BooleanTypeNode;
use codama_nodes::BytesEncoding;
use codama_nodes::BytesValueNode;
use codama_nodes::ConstantDiscriminatorNode;
use codama_nodes::ConstantValueNode;
use codama_nodes::DiscriminatorNode;
use codama_nodes::Docs;
use codama_nodes::InstructionAccountNode;
use codama_nodes::InstructionArgumentNode;
use codama_nodes::InstructionNode;
use codama_nodes::IsSigner;
use codama_nodes::NestedTypeNodeTrait;
use codama_nodes::Number;
use codama_nodes::NumberFormat;
use codama_nodes::NumberTypeNode;
use codama_nodes::NumberValueNode;
use codama_nodes::ProgramNode;
use codama_nodes::PublicKeyTypeNode;
use codama_nodes::RootNode;
use codama_nodes::TypeNode;
use codama_nodes::U8;
use codama_nodes::U64;
use codama_nodes::ValueNode;

use super::render::wire;
use super::render::wire::TypeIndex;
use super::*;

fn unique_temp_dir(prefix: &str) -> PathBuf {
	let nanos = SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.unwrap_or_default()
		.as_nanos();
	let temp_root = fs::canonicalize(std::env::temp_dir())
		.unwrap_or_else(|error| panic!("failed to resolve temp dir: {error}"));

	temp_root.join(format!("{prefix}-{nanos}"))
}

fn repo_root() -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR"))
		.parent()
		.and_then(Path::parent)
		.unwrap_or_else(|| Path::new("."))
		.to_path_buf()
}

fn load_fixture_root(name: &str) -> RootNode {
	let fixture_path = repo_root().join("codama/idls").join(format!("{name}.json"));
	read_root_node(&fixture_path)
		.unwrap_or_else(|error| panic!("failed to load fixture `{name}`: {error}"))
}

fn render_fixture_instruction(name: &str, instruction: &str) -> String {
	let root = load_fixture_root(name);
	let page = root
		.program
		.instructions
		.iter()
		.find(|candidate| candidate.name.as_ref() == instruction)
		.unwrap_or_else(|| panic!("fixture `{name}` has no `{instruction}` instruction"));
	render_instruction_page(page, &mut TypeIndex::default())
		.unwrap_or_else(|error| panic!("renders: {error}"))
}

fn program_node(name: &str, public_key: &str, instructions: Vec<InstructionNode>) -> ProgramNode {
	ProgramNode {
		name: name.into(),
		public_key: public_key.to_string(),
		version: "0.0.0".to_string(),
		origin: None,
		docs: Docs::default(),
		accounts: vec![],
		instructions,
		defined_types: vec![],
		pdas: vec![],
		events: vec![],
		errors: vec![],
		constants: vec![],
	}
}

fn instruction_node(
	name: &str,
	discriminator: DiscriminatorNode,
	accounts: Vec<InstructionAccountNode>,
	arguments: Vec<InstructionArgumentNode>,
) -> InstructionNode {
	InstructionNode {
		name: name.into(),
		docs: Docs::default(),
		optional_account_strategy: None,
		accounts,
		arguments,
		extra_arguments: vec![],
		remaining_accounts: vec![],
		byte_deltas: vec![],
		discriminators: vec![discriminator],
		status: None,
		sub_instructions: vec![],
		provides: vec![],
		display: None,
		plugins: vec![],
	}
}

fn numeric_discriminator(value: u8) -> DiscriminatorNode {
	DiscriminatorNode::Constant(ConstantDiscriminatorNode::new(
		ConstantValueNode::new(NumberTypeNode::le(U8), NumberValueNode::new(value)),
		0,
	))
}

#[test]
fn vesting_initialize_instruction_snapshot() {
	insta::assert_snapshot!(render_fixture_instruction("vesting_program", "initialize"));
}

#[test]
fn vesting_claim_instruction_snapshot() {
	insta::assert_snapshot!(render_fixture_instruction("vesting_program", "claim"));
}

#[test]
fn vesting_cancel_instruction_snapshot() {
	insta::assert_snapshot!(render_fixture_instruction("vesting_program", "cancel"));
}

#[test]
fn migration_version_is_part_of_the_framework_owned_cpi_prefix() {
	let root = load_fixture_root("migrations_program");
	let update = root
		.program
		.instructions
		.iter()
		.find(|candidate| candidate.name.as_ref() == "update")
		.unwrap_or_else(|| panic!("fixture has no `update` instruction"));
	let content = render_fixture_instruction("migrations_program", "update");

	// The oracle must not share code with the renderer, so build the expected
	// prefix bytes straight from the fixture's constant discriminator nodes:
	// offset 0 carries the instruction discriminator and offset 1 the current
	// migration version, both little-endian u8.
	let mut bytes = Vec::new();
	for node in &update.discriminators {
		let DiscriminatorNode::Constant(node) = node else {
			panic!("fixture uses a non-constant discriminator");
		};
		let (TypeNode::Number(r#type), ValueNode::Number(value)) =
			(&*node.constant.r#type, &*node.constant.value)
		else {
			panic!("fixture discriminator is not a numeric constant");
		};
		assert_eq!(
			node.offset as usize,
			bytes.len(),
			"prefix must be contiguous"
		);
		assert_eq!(r#type.format, U8, "fixture prefix is u8");
		let Number::UnsignedInteger(byte) = value.number else {
			panic!("fixture discriminator value is not an unsigned integer");
		};
		bytes.push(u8::try_from(byte).unwrap_or_else(|error| panic!("byte fits u8: {error}")));
	}
	let discriminator_const = format!(
		"const UPDATE_DISCRIMINATOR: [u8; {}] = {:?};",
		bytes.len(),
		bytes
	);

	assert!(content.contains("pub const LEN: usize = 12;"));
	assert!(content.contains("data[..2].copy_from_slice(&UPDATE_DISCRIMINATOR);"));
	assert!(content.contains("data[2..10].copy_from_slice(&self.value.to_le_bytes());"));
	assert!(content.contains("data[10..12].copy_from_slice(&self.memo.to_le_bytes());"));
	assert!(content.contains(&discriminator_const));
}

#[test]
fn renders_vesting_fixture_to_disk() {
	let root = load_fixture_root("vesting_program");
	let crate_dir = unique_temp_dir("pina-cpi-renderer-vesting");
	render_root_node(&root, &crate_dir, &RenderConfig::default())
		.unwrap_or_else(|error| panic!("renders: {error}"));

	let generated = crate_dir.join("src/generated");
	assert!(generated.join("mod.rs").is_file());
	assert!(generated.join("programs.rs").is_file());
	assert!(generated.join("instructions/mod.rs").is_file());
	assert!(generated.join("instructions/initialize.rs").is_file());
	assert!(crate_dir.join("Cargo.toml").is_file());
	assert!(crate_dir.join("src/lib.rs").is_file());

	let lib_rs = fs::read_to_string(crate_dir.join("src/lib.rs"))
		.unwrap_or_else(|error| panic!("reads: {error}"));
	assert_eq!(
		lib_rs,
		"#![no_std]\n\npub mod generated;\npub use generated::*;\n"
	);

	// Re-rendering must succeed against the managed generated directory.
	render_root_node(&root, &crate_dir, &RenderConfig::default())
		.unwrap_or_else(|error| panic!("re-renders: {error}"));

	fs::remove_dir_all(&crate_dir).unwrap_or_else(|error| panic!("cleans up: {error}"));
}

#[test]
fn scaffold_names_the_crate_after_the_package_name() {
	let root = load_fixture_root("vesting_program");

	let snake = RenderConfig {
		package_name: Some("compact_accounts_program".to_string()),
		..RenderConfig::default()
	};
	let snake_dir = unique_temp_dir("pina-cpi-renderer-name-snake");
	render_root_node(&root, &snake_dir, &snake).unwrap_or_else(|error| panic!("renders: {error}"));
	assert!(snake_dir.join("Cargo.toml").is_file());
	let manifest = fs::read_to_string(snake_dir.join("Cargo.toml"))
		.unwrap_or_else(|error| panic!("reads: {error}"));
	assert!(manifest.contains("name = \"compact_accounts_program_cpi\""));
	fs::remove_dir_all(&snake_dir).unwrap_or_else(|error| panic!("cleans up: {error}"));

	let kebab = RenderConfig {
		package_name: Some("my-kebab-program".to_string()),
		..RenderConfig::default()
	};
	let kebab_dir = unique_temp_dir("pina-cpi-renderer-name-kebab");
	render_root_node(&root, &kebab_dir, &kebab).unwrap_or_else(|error| panic!("renders: {error}"));
	let manifest = fs::read_to_string(kebab_dir.join("Cargo.toml"))
		.unwrap_or_else(|error| panic!("reads: {error}"));
	assert!(manifest.contains("name = \"my-kebab-program-cpi\""));
	fs::remove_dir_all(&kebab_dir).unwrap_or_else(|error| panic!("cleans up: {error}"));
}

#[test]
fn scaffold_falls_back_to_the_snake_cased_program_name() {
	let root = load_fixture_root("vesting_program");
	let crate_dir = unique_temp_dir("pina-cpi-renderer-name-fallback");
	render_root_node(&root, &crate_dir, &RenderConfig::default())
		.unwrap_or_else(|error| panic!("renders: {error}"));

	let manifest = fs::read_to_string(crate_dir.join("Cargo.toml"))
		.unwrap_or_else(|error| panic!("reads: {error}"));
	// The IDL program name `vestingProgram` snake-cases to `vesting_program`.
	assert!(manifest.contains("name = \"vesting_program_cpi\""));

	fs::remove_dir_all(&crate_dir).unwrap_or_else(|error| panic!("cleans up: {error}"));
}

#[test]
fn scaffold_declares_pina_from_the_configured_source() {
	let root = load_fixture_root("vesting_program");

	// The default targets a workspace member, which inherits `pina` from the
	// workspace. Pinning a registry version here instead would put a second
	// `pina` in the dependency graph and make `cargo kani -p pina` ambiguous.
	let workspace_dir = unique_temp_dir("pina-cpi-renderer-dep-workspace");
	render_root_node(&root, &workspace_dir, &RenderConfig::default())
		.unwrap_or_else(|error| panic!("renders: {error}"));
	let manifest = fs::read_to_string(workspace_dir.join("Cargo.toml"))
		.unwrap_or_else(|error| panic!("reads: {error}"));
	assert!(
		manifest.contains("pina = { workspace = true }"),
		"workspace scaffold must inherit pina, got:\n{manifest}"
	);
	fs::remove_dir_all(&workspace_dir).unwrap_or_else(|error| panic!("cleans up: {error}"));

	// A standalone crate has no workspace to inherit from, so it pins the
	// renderer's own release line.
	let published_dir = unique_temp_dir("pina-cpi-renderer-dep-published");
	let published = RenderConfig {
		scaffold_dependency: ScaffoldDependency::Published,
		..RenderConfig::default()
	};
	render_root_node(&root, &published_dir, &published)
		.unwrap_or_else(|error| panic!("renders: {error}"));
	let manifest = fs::read_to_string(published_dir.join("Cargo.toml"))
		.unwrap_or_else(|error| panic!("reads: {error}"));
	// Derive the pinned line the same way the scaffold does, so a release
	// version bump cannot leave this assertion behind.
	let release_line = env!("CARGO_PKG_VERSION")
		.split('.')
		.take(2)
		.collect::<Vec<_>>()
		.join(".");
	let expected = format!("pina = {{ version = \"{release_line}\", default-features = false }}");
	assert!(
		manifest.contains(&expected),
		"published scaffold must pin the release line, got:\n{manifest}"
	);
	fs::remove_dir_all(&published_dir).unwrap_or_else(|error| panic!("cleans up: {error}"));
}

#[test]
fn scaffold_never_overwrites_consumer_files() {
	let root = load_fixture_root("vesting_program");
	let crate_dir = unique_temp_dir("pina-cpi-renderer-pinned");
	fs::create_dir_all(crate_dir.join("src")).unwrap_or_else(|error| panic!("creates: {error}"));
	fs::write(
		crate_dir.join("Cargo.toml"),
		"[package]\nname = \"pinned\"\n",
	)
	.unwrap_or_else(|error| panic!("writes: {error}"));
	fs::write(crate_dir.join("src/lib.rs"), "// pinned\n")
		.unwrap_or_else(|error| panic!("writes: {error}"));

	render_root_node(&root, &crate_dir, &RenderConfig::default())
		.unwrap_or_else(|error| panic!("renders: {error}"));

	let cargo_toml = fs::read_to_string(crate_dir.join("Cargo.toml"))
		.unwrap_or_else(|error| panic!("reads: {error}"));
	assert!(cargo_toml.starts_with("[package]\nname = \"pinned\""));
	let lib_rs = fs::read_to_string(crate_dir.join("src/lib.rs"))
		.unwrap_or_else(|error| panic!("reads: {error}"));
	assert_eq!(lib_rs, "// pinned\n");

	// The render did not write the consumer's files, so it does not record
	// them, and a later overwrite leaves them in place.
	let record = fs::read_to_string(crate_dir.join(".pina-generated.json"))
		.unwrap_or_else(|error| panic!("reads: {error}"));
	assert!(!record.contains("Cargo.toml"), "{record}");
	assert!(!record.contains("src/lib.rs"), "{record}");

	let overwrite = RenderConfig {
		mode: RenderMode::Overwrite,
		..RenderConfig::default()
	};
	render_root_node(&root, &crate_dir, &overwrite)
		.unwrap_or_else(|error| panic!("overwrites: {error}"));
	assert_eq!(
		fs::read_to_string(crate_dir.join("src/lib.rs"))
			.unwrap_or_else(|error| panic!("reads: {error}")),
		"// pinned\n"
	);
	assert!(
		fs::read_to_string(crate_dir.join("Cargo.toml"))
			.unwrap_or_else(|error| panic!("reads: {error}"))
			.starts_with("[package]\nname = \"pinned\"")
	);

	fs::remove_dir_all(&crate_dir).unwrap_or_else(|error| panic!("cleans up: {error}"));
}

#[test]
fn generation_modes_create_update_and_overwrite_destinations() {
	let root = load_fixture_root("vesting_program");
	let crate_dir = unique_temp_dir("pina-cpi-renderer-modes");
	let create = RenderConfig {
		mode: RenderMode::Create,
		..RenderConfig::default()
	};
	render_root_node(&root, &crate_dir, &create)
		.unwrap_or_else(|error| panic!("create failed: {error}"));
	let error = render_root_node(&root, &crate_dir, &create)
		.expect_err("create must reject a nonempty destination");
	assert!(matches!(error, RenderError::InvalidGenerationState { .. }));

	fs::write(crate_dir.join("Cargo.toml"), "# consumer manifest\n")
		.unwrap_or_else(|error| panic!("manifest edit failed: {error}"));
	let update = RenderConfig {
		mode: RenderMode::Update,
		..RenderConfig::default()
	};
	render_root_node(&root, &crate_dir, &update)
		.unwrap_or_else(|error| panic!("update failed: {error}"));
	assert_eq!(
		fs::read_to_string(crate_dir.join("Cargo.toml"))
			.unwrap_or_else(|error| panic!("manifest read failed: {error}")),
		"# consumer manifest\n"
	);

	fs::write(crate_dir.join("sentinel.txt"), "keep")
		.unwrap_or_else(|error| panic!("sentinel write failed: {error}"));
	let overwrite = RenderConfig {
		mode: RenderMode::Overwrite,
		..RenderConfig::default()
	};
	render_root_node(&root, &crate_dir, &overwrite)
		.unwrap_or_else(|error| panic!("overwrite failed: {error}"));
	// The sentinel is not tracked by the manifest, so overwrite keeps it;
	// only the scaffold and generated sources the renderer owns are redone.
	assert!(crate_dir.join("sentinel.txt").exists());
	assert!(crate_dir.join("Cargo.toml").is_file());

	fs::remove_dir_all(crate_dir)
		.unwrap_or_else(|error| panic!("mode fixture cleanup failed: {error}"));
}

#[test]
fn source_only_generation_does_not_create_a_crate_scaffold() {
	let root = load_fixture_root("vesting_program");
	let crate_dir = unique_temp_dir("pina-cpi-renderer-source-only");
	let update = RenderConfig {
		mode: RenderMode::Update,
		..RenderConfig::default()
	};
	let error = render_root_node(&root, &crate_dir, &update)
		.expect_err("update must reject a missing destination");
	assert!(matches!(error, RenderError::InvalidGenerationState { .. }));

	let source_only = RenderConfig {
		scaffold: false,
		..RenderConfig::default()
	};
	render_root_node(&root, &crate_dir, &source_only)
		.unwrap_or_else(|error| panic!("source-only render failed: {error}"));
	assert!(crate_dir.join("src/generated/mod.rs").is_file());
	assert!(!crate_dir.join("Cargo.toml").exists());
	assert!(!crate_dir.join("src/lib.rs").exists());

	fs::remove_dir_all(crate_dir)
		.unwrap_or_else(|error| panic!("source-only fixture cleanup failed: {error}"));
}

#[test]
fn generation_mode_labels_cover_the_public_policy() {
	assert_eq!(RenderMode::Auto.as_str(), "automatically generate");
	assert_eq!(RenderMode::Create.as_str(), "create");
	assert_eq!(RenderMode::Update.as_str(), "update");
	assert_eq!(RenderMode::Overwrite.as_str(), "overwrite");
}

#[cfg(unix)]
#[test]
fn generation_modes_reject_unsafe_destination_trees_and_unreadable_paths() {
	use std::os::unix::fs::PermissionsExt;
	use std::os::unix::fs::symlink;

	let root = load_fixture_root("vesting_program");
	let output = unique_temp_dir("pina-cpi-render-mode-safety");
	fs::create_dir_all(&output)
		.unwrap_or_else(|error| panic!("failed to create safety fixture: {error}"));

	let file = output.join("file");
	fs::write(&file, "blocked")
		.unwrap_or_else(|error| panic!("failed to create file target: {error}"));
	assert!(matches!(
		render_root_node(&root, &file, &RenderConfig::default()),
		Err(RenderError::UnsafeOutputPath { .. })
	));

	let real = output.join("real");
	let linked = output.join("linked");
	fs::create_dir_all(&real)
		.unwrap_or_else(|error| panic!("failed to create symlink target: {error}"));
	symlink(&real, &linked)
		.unwrap_or_else(|error| panic!("failed to create destination symlink: {error}"));
	assert!(matches!(
		render_root_node(&root, &linked, &RenderConfig::default()),
		Err(RenderError::UnsafeOutputPath { .. })
	));

	let external_crate = real.join("generated");
	let external_sentinel = external_crate.join("sentinel.txt");
	fs::create_dir_all(&external_crate)
		.unwrap_or_else(|error| panic!("failed to create external crate: {error}"));
	fs::write(&external_sentinel, "preserve")
		.unwrap_or_else(|error| panic!("failed to create external sentinel: {error}"));
	let overwrite = RenderConfig {
		mode: RenderMode::Overwrite,
		..RenderConfig::default()
	};
	assert!(matches!(
		render_root_node(&root, &linked.join("generated"), &overwrite),
		Err(RenderError::UnsafeOutputPath { .. })
	));
	assert!(external_sentinel.is_file());

	let git_tree = output.join("git-tree");
	fs::create_dir_all(git_tree.join(".git"))
		.unwrap_or_else(|error| panic!("failed to create Git marker: {error}"));
	// A tracked tree that contains a repository is still refused even though
	// deletion is manifest-bounded.
	crate::generation_manifest::write(
		&git_tree,
		&std::collections::BTreeSet::from([PathBuf::from("src/generated/mod.rs")]),
	)
	.unwrap_or_else(|error| panic!("manifest write failed: {error}"));
	assert!(matches!(
		remove_tracked_crate(
			&git_tree,
			crate::generation_manifest::GenerationManifest::load(&git_tree).as_ref()
		),
		Err(RenderError::UnsafeOutputPath { .. })
	));

	let linked_tree = output.join("linked-tree");
	fs::create_dir_all(&linked_tree)
		.unwrap_or_else(|error| panic!("failed to create linked tree: {error}"));
	symlink(&real, linked_tree.join("child"))
		.unwrap_or_else(|error| panic!("failed to create nested symlink: {error}"));
	crate::generation_manifest::write(
		&linked_tree,
		&std::collections::BTreeSet::from([PathBuf::from("src/generated/mod.rs")]),
	)
	.unwrap_or_else(|error| panic!("manifest write failed: {error}"));
	assert!(matches!(
		remove_tracked_crate(
			&linked_tree,
			crate::generation_manifest::GenerationManifest::load(&linked_tree).as_ref()
		),
		Err(RenderError::UnsafeOutputPath { .. })
	));
	assert!(remove_tracked_crate(&output.join("missing"), None).is_ok());

	// A nonempty destination Pina never generated is refused rather than
	// removed, and the refusal names the remedy.
	let foreign = output.join("foreign");
	fs::create_dir_all(&foreign)
		.unwrap_or_else(|error| panic!("failed to create foreign tree: {error}"));
	fs::write(foreign.join("user.txt"), "precious")
		.unwrap_or_else(|error| panic!("failed to create user file: {error}"));
	let refusal = remove_tracked_crate(&foreign, None)
		.expect_err("overwrite must refuse an untracked nonempty destination");
	assert!(matches!(
		refusal,
		RenderError::InvalidGenerationState { .. }
	));
	assert!(foreign.join("user.txt").is_file());

	let blocked_parent = output.join("blocked-parent");
	fs::create_dir_all(&blocked_parent)
		.unwrap_or_else(|error| panic!("failed to create blocked parent: {error}"));
	fs::set_permissions(&blocked_parent, fs::Permissions::from_mode(0o000))
		.unwrap_or_else(|error| panic!("failed to block parent: {error}"));
	let unreadable_metadata = render_root_node(
		&root,
		&blocked_parent.join("child"),
		&RenderConfig::default(),
	);
	fs::set_permissions(&blocked_parent, fs::Permissions::from_mode(0o700))
		.unwrap_or_else(|error| panic!("failed to restore parent: {error}"));
	assert!(matches!(
		unreadable_metadata,
		Err(RenderError::ReadFile { .. })
	));

	let blocked_dir = output.join("blocked-dir");
	fs::create_dir_all(&blocked_dir)
		.unwrap_or_else(|error| panic!("failed to create blocked directory: {error}"));
	fs::set_permissions(&blocked_dir, fs::Permissions::from_mode(0o000))
		.unwrap_or_else(|error| panic!("failed to block directory: {error}"));
	let unreadable_entries = render_root_node(&root, &blocked_dir, &RenderConfig::default());
	fs::set_permissions(&blocked_dir, fs::Permissions::from_mode(0o700))
		.unwrap_or_else(|error| panic!("failed to restore directory: {error}"));
	assert!(matches!(
		unreadable_entries,
		Err(RenderError::ReadFile { .. })
	));

	fs::remove_dir_all(output)
		.unwrap_or_else(|error| panic!("failed to clean safety fixture: {error}"));
}

#[test]
fn scaffold_imports_a_custom_generated_folder() {
	let root = load_fixture_root("vesting_program");
	let crate_dir = unique_temp_dir("pina-cpi-renderer-custom-folder");
	let config = RenderConfig {
		generated_folder: PathBuf::from("src/custom/cpi"),
		..RenderConfig::default()
	};
	render_root_node(&root, &crate_dir, &config)
		.unwrap_or_else(|error| panic!("renders custom folder: {error}"));

	let lib_rs = fs::read_to_string(crate_dir.join("src/lib.rs"))
		.unwrap_or_else(|error| panic!("reads scaffold: {error}"));
	assert!(lib_rs.contains("#[path = \"custom/cpi/mod.rs\"]"));
	assert!(crate_dir.join("src/custom/cpi/mod.rs").is_file());

	fs::remove_dir_all(&crate_dir).unwrap_or_else(|error| panic!("cleans up: {error}"));
}

#[test]
fn refuses_a_directory_not_created_by_this_renderer() {
	let root = load_fixture_root("vesting_program");
	let crate_dir = unique_temp_dir("pina-cpi-renderer-foreign");
	let generated = crate_dir.join("src/generated");
	fs::create_dir_all(&generated).unwrap_or_else(|error| panic!("creates: {error}"));
	let crate_handle =
		open_crate_dir(&crate_dir).unwrap_or_else(|error| panic!("opens crate directory: {error}"));
	validate_existing_generated_dir(&crate_handle, &crate_dir, Path::new("src/generated"), true)
		.unwrap_or_else(|error| panic!("accepts an empty managed directory: {error}"));
	validate_existing_generated_dir(&crate_handle, &crate_dir, Path::new("src/generated"), false)
		.unwrap_or_else(|error| panic!("accepts an ordinary empty directory: {error}"));
	fs::write(generated.join("foreign.rs"), "// not ours\n")
		.unwrap_or_else(|error| panic!("writes: {error}"));

	let error = render_root_node(&root, &crate_dir, &RenderConfig::default()).expect_err("refuses");
	assert!(error.to_string().contains("not created by this renderer"));

	fs::remove_dir_all(&generated).unwrap_or_else(|error| panic!("resets: {error}"));
	fs::create_dir_all(&generated).unwrap_or_else(|error| panic!("recreates: {error}"));
	fs::write(generated.join("mod.rs"), "// not ours\n")
		.unwrap_or_else(|error| panic!("writes: {error}"));

	let error = render_root_node(&root, &crate_dir, &RenderConfig::default()).expect_err("refuses");
	assert!(error.to_string().contains("not created by this renderer"));

	fs::remove_dir_all(&crate_dir).unwrap_or_else(|error| panic!("cleans up: {error}"));
}

#[test]
fn renders_program_id_optional_accounts() {
	let mut root = load_fixture_root("vesting_program");
	root.program.instructions[0].accounts[0].is_optional = Some(true);
	root.program.instructions[0].optional_account_strategy =
		Some(codama_nodes::OptionalAccountStrategy::ProgramId);
	let page = render_instruction_page(&root.program.instructions[0], &mut TypeIndex::default())
		.unwrap_or_else(|error| panic!("renders optional account: {error}"));

	assert!(page.contains("pub admin: Option<&'account AccountView>,"));
	assert!(page.contains("Some(account) => CpiHandle::writable_signer(account)?"));
	assert!(page.contains("None => CpiHandle::readonly(program.account())"));
}

#[test]
fn renders_runtime_signer_selection() {
	let mut root = load_fixture_root("vesting_program");
	root.program.instructions[0].accounts[0].is_signer = IsSigner::Either;
	let mut witness = InstructionAccountNode::new("witness", false, IsSigner::Either);
	witness.is_optional = Some(true);
	witness.docs = vec!["Optional witness account.".to_string()].into();
	root.program.instructions[0].accounts.push(witness);
	root.program.instructions[0].optional_account_strategy =
		Some(codama_nodes::OptionalAccountStrategy::ProgramId);
	let page = render_instruction_page(&root.program.instructions[0], &mut TypeIndex::default())
		.unwrap_or_else(|error| panic!("renders runtime signer: {error}"));

	assert!(page.contains("pub admin: (&'account AccountView, bool),"));
	assert!(page.contains("(account, true) => CpiHandle::writable_signer(account)?"));
	assert!(page.contains("(account, false) => CpiHandle::writable(account)?"));
	assert!(page.contains("pub witness: Option<(&'account AccountView, bool)>,"));
	assert!(page.contains("/// Optional witness account."));
	assert!(page.contains("Some((account, true)) => CpiHandle::readonly_signer(account)"));
	assert!(page.contains("Some((account, false)) => CpiHandle::readonly(account)"));
}

#[test]
fn refuses_the_omitted_optional_account_strategy() {
	let mut root = load_fixture_root("vesting_program");
	root.program.instructions[0].accounts[0].is_optional = Some(true);
	root.program.instructions[0].optional_account_strategy =
		Some(codama_nodes::OptionalAccountStrategy::Omitted);
	let error = render_program_to_files(&root, &RenderConfig::default())
		.err()
		.expect("the omitted strategy cannot build a shortened account list");

	assert!(
		error
			.to_string()
			.contains("omitted optional-account strategy")
	);

	// Even trailing optionals are refused: a fixed-size handle set cannot drop
	// them, and filling the slots would send accounts the callee does not
	// expect under this strategy.
	let mut root = load_fixture_root("vesting_program");
	let mut witness = InstructionAccountNode::new("witness", false, IsSigner::False);
	witness.is_optional = Some(true);
	root.program.instructions[0].accounts.push(witness);
	root.program.instructions[0].optional_account_strategy =
		Some(codama_nodes::OptionalAccountStrategy::Omitted);
	let error = render_program_to_files(&root, &RenderConfig::default())
		.err()
		.expect("trailing omitted optionals are refused as well");
	assert!(
		error
			.to_string()
			.contains("omitted optional-account strategy")
	);
}

#[test]
fn refuses_optional_arguments() {
	let mut root = load_fixture_root("vesting_program");
	root.program.instructions[0].arguments[1].default_value_strategy =
		Some(codama_nodes::DefaultValueStrategy::Optional);
	let error = render_program_to_files(&root, &RenderConfig::default()).expect_err("refuses");
	assert!(
		error
			.to_string()
			.contains("optional arguments are not supported")
	);
}

#[test]
fn renders_non_omitted_arguments_only() {
	let mut root = load_fixture_root("vesting_program");
	let initialize = &mut root.program.instructions[0];
	let wire_args = initialize
		.arguments
		.iter()
		.filter(|argument| {
			!matches!(
				argument.default_value_strategy,
				Some(codama_nodes::DefaultValueStrategy::Omitted)
			)
		})
		.count();
	let page = render_instruction_page(initialize, &mut TypeIndex::default())
		.unwrap_or_else(|error| panic!("renders: {error}"));

	// The wire buffer is the discriminator, four `u64` amounts, and the `u8`
	// bump: the fixture's instructions carry no version envelope.
	assert!(page.contains(&format!("[0u8; {}", 1 + 8 * wire_args - 7)));
	assert!(!page.contains("discriminator:"));
}

#[test]
fn refuses_field_discriminators_without_a_matching_argument() {
	let program = program_node(
		"broken",
		"11111111111111111111111111111111",
		vec![instruction_node(
			"tap",
			DiscriminatorNode::Field(codama_nodes::FieldDiscriminatorNode::new("kind", 0)),
			vec![],
			vec![],
		)],
	);
	let error = render_program_to_files(&RootNode::new(program), &RenderConfig::default())
		.expect_err("refuses");
	assert!(error.to_string().contains("has no matching argument"));
}

#[test]
fn renders_anchor_field_discriminators() {
	let mut discriminator = InstructionArgumentNode::new(
		"discriminator",
		codama_nodes::FixedSizeTypeNode::new(codama_nodes::BytesTypeNode {}, 8),
	);
	discriminator.default_value_strategy = Some(codama_nodes::DefaultValueStrategy::Omitted);
	discriminator.default_value = Box::new(Some(
		BytesValueNode::new(BytesEncoding::Base16, "afaf6d1f0d989bed").into(),
	));
	let program = program_node(
		"anchorCounter",
		"11111111111111111111111111111111",
		vec![instruction_node(
			"initialize",
			DiscriminatorNode::Field(codama_nodes::FieldDiscriminatorNode::new(
				"discriminator",
				0,
			)),
			vec![],
			vec![discriminator],
		)],
	);
	let page = render_instruction_page(&program.instructions[0], &mut TypeIndex::default())
		.unwrap_or_else(|error| panic!("renders: {error}"));

	assert!(page.contains(
		"const INITIALIZE_DISCRIMINATOR: [u8; 8] = [175, 175, 109, 31, 13, 152, 155, 237];"
	));
	assert!(!page.contains("pub discriminator:"));
}

fn omitted_selector(name: &str, value: u8) -> InstructionArgumentNode {
	let mut argument = InstructionArgumentNode::new(name, NumberTypeNode::le(U8));
	argument.default_value_strategy = Some(codama_nodes::DefaultValueStrategy::Omitted);
	*argument.default_value = Some(NumberValueNode::new(value).into());
	argument
}

#[test]
fn rejects_omitted_arguments_outside_the_discriminator_prefix() {
	for arguments in [
		vec![omitted_selector("inner", 0x10)],
		vec![
			InstructionArgumentNode::new("value", NumberTypeNode::le(U8)),
			omitted_selector("inner", 0x10),
		],
	] {
		let instruction =
			instruction_node("nested", numeric_discriminator(0xa0), vec![], arguments);
		let root = RootNode::new(program_node(
			"nested",
			"11111111111111111111111111111111",
			vec![instruction],
		));
		let error = render_program_to_files(&root, &RenderConfig::default())
			.expect_err("an omitted constant must never disappear from the wire");
		assert!(error.to_string().contains("omitted arguments"));

		let files = render_program_to_files(
			&root,
			&RenderConfig {
				skip_unsupported_instructions: true,
				..RenderConfig::default()
			},
		)
		.unwrap_or_else(|error| panic!("explicit skipping should succeed: {error}"));
		assert!(!files.contains_key(Path::new("instructions/nested.rs")));
		assert!(files[Path::new("instructions/mod.rs")].contains("omitted arguments"));
	}
}

#[test]
fn preserves_secondary_field_discriminators_before_caller_arguments() {
	let mut instruction = instruction_node(
		"nested",
		numeric_discriminator(0xa0),
		vec![],
		vec![
			omitted_selector("inner", 0x10),
			InstructionArgumentNode::new("value", NumberTypeNode::le(U8)),
		],
	);
	instruction.discriminators.insert(
		0,
		DiscriminatorNode::Field(codama_nodes::FieldDiscriminatorNode::new("inner", 1)),
	);
	let page = render_instruction_page(&instruction, &mut TypeIndex::default())
		.unwrap_or_else(|error| panic!("adjacent selectors should render: {error}"));
	assert!(page.contains("const NESTED_DISCRIMINATOR: [u8; 2] = [160, 16];"));
	assert!(page.contains("data[2..3].copy_from_slice(&self.value.to_le_bytes());"));
	assert!(page.contains("[0u8; 3]"));
	assert!(!page.contains("pub inner:"));

	instruction
		.arguments
		.insert(1, omitted_selector("version", 3));
	instruction.discriminators.push(DiscriminatorNode::Field(
		codama_nodes::FieldDiscriminatorNode::new("version", 2),
	));
	let page = render_instruction_page(&instruction, &mut TypeIndex::default())
		.unwrap_or_else(|error| panic!("several field selectors should render: {error}"));
	assert!(page.contains("const NESTED_DISCRIMINATOR: [u8; 3] = [160, 16, 3];"));
	assert!(page.contains("data[3..4].copy_from_slice(&self.value.to_le_bytes());"));
}

#[test]
fn preserves_omitted_arguments_covered_by_constant_discriminators() {
	let mut instruction = instruction_node(
		"nested",
		numeric_discriminator(0xa0),
		vec![],
		vec![
			omitted_selector("outer", 0xa0),
			omitted_selector("inner", 0x10),
			InstructionArgumentNode::new("value", NumberTypeNode::le(U8)),
		],
	);
	instruction
		.discriminators
		.push(DiscriminatorNode::Constant(ConstantDiscriminatorNode::new(
			ConstantValueNode::new(NumberTypeNode::le(U8), NumberValueNode::new(0x10u8)),
			1,
		)));
	for secondary in [
		instruction.discriminators[1].clone(),
		DiscriminatorNode::Field(codama_nodes::FieldDiscriminatorNode::new("inner", 1)),
	] {
		instruction.discriminators[1] = secondary;
		let page = render_instruction_page(&instruction, &mut TypeIndex::default())
			.unwrap_or_else(|error| panic!("covered constants should render: {error}"));
		assert!(page.contains("const NESTED_DISCRIMINATOR: [u8; 2] = [160, 16];"));
		assert!(page.contains("data[2..3].copy_from_slice(&self.value.to_le_bytes());"));
		assert!(!page.contains("pub outer:"));
		assert!(!page.contains("pub inner:"));
	}
}

#[test]
fn rejects_reordered_displaced_and_repeated_discriminator_fields() {
	let field = |name, offset| {
		DiscriminatorNode::Field(codama_nodes::FieldDiscriminatorNode::new(name, offset))
	};
	for (arguments, discriminators) in [
		(
			vec![
				omitted_selector("outer", 0xa0),
				omitted_selector("inner", 0x10),
			],
			vec![field("inner", 0), field("outer", 1)],
		),
		(
			vec![
				InstructionArgumentNode::new("value", NumberTypeNode::le(U8)),
				omitted_selector("inner", 0x10),
			],
			vec![numeric_discriminator(0xa0), field("inner", 1)],
		),
		(
			vec![omitted_selector("inner", 0x10)],
			vec![field("inner", 0), field("inner", 1)],
		),
		(
			vec![
				omitted_selector("inner", 0x10),
				omitted_selector("inner", 0x20),
			],
			vec![field("inner", 0), field("inner", 1)],
		),
	] {
		let mut instruction =
			instruction_node("nested", numeric_discriminator(0xa0), vec![], arguments);
		instruction.discriminators = discriminators;
		assert!(matches!(
			render_instruction_page(&instruction, &mut TypeIndex::default()),
			Err(RenderError::UnsupportedDiscriminator { .. })
		));
	}
}

#[test]
fn rejects_byte_discriminators_with_a_mismatched_or_variable_width() {
	for r#type in [
		TypeNode::from(codama_nodes::FixedSizeTypeNode::new(
			codama_nodes::BytesTypeNode {},
			2,
		)),
		TypeNode::from(ArrayTypeNode::fixed(NumberTypeNode::le(U8), 2)),
		TypeNode::from(codama_nodes::BytesTypeNode {}),
	] {
		let value = BytesValueNode::new(BytesEncoding::Base16, "a0");
		let mut argument = InstructionArgumentNode::new("tag", r#type.clone());
		argument.default_value_strategy = Some(codama_nodes::DefaultValueStrategy::Omitted);
		*argument.default_value = Some(value.clone().into());
		for (discriminator, arguments) in [
			(
				DiscriminatorNode::Field(codama_nodes::FieldDiscriminatorNode::new("tag", 0)),
				vec![argument],
			),
			(
				DiscriminatorNode::Constant(ConstantDiscriminatorNode::new(
					ConstantValueNode::new(r#type.clone(), value.clone()),
					0,
				)),
				vec![],
			),
		] {
			let instruction = instruction_node("nested", discriminator, vec![], arguments);
			assert!(matches!(
				render_instruction_page(&instruction, &mut TypeIndex::default()),
				Err(RenderError::UnsupportedDiscriminator { .. })
			));
		}
	}
}

#[test]
fn renders_byte_array_arguments() {
	let program = program_node(
		"hasher",
		"11111111111111111111111111111111",
		vec![instruction_node(
			"seal",
			numeric_discriminator(3),
			vec![],
			vec![InstructionArgumentNode::new(
				"digest",
				ArrayTypeNode::fixed(NumberTypeNode::le(U8), 32),
			)],
		)],
	);
	let page = render_instruction_page(&program.instructions[0], &mut TypeIndex::default())
		.unwrap_or_else(|error| panic!("renders: {error}"));

	assert!(page.contains("pub digest: [u8; 32]"));
	assert!(page.contains("const SEAL_DISCRIMINATOR: [u8; 1] = [3];"));
	assert!(page.contains("pub struct Seal {"));
}

#[test]
fn renders_base16_discriminators() {
	let program = program_node(
		"sealed",
		"11111111111111111111111111111111",
		vec![instruction_node(
			"open",
			DiscriminatorNode::Constant(ConstantDiscriminatorNode::new(
				ConstantValueNode::new(
					ArrayTypeNode::fixed(NumberTypeNode::le(U8), 4),
					BytesValueNode::new(BytesEncoding::Base16, "0xdeadbeef"),
				),
				0,
			)),
			vec![],
			vec![],
		)],
	);
	let page = render_instruction_page(&program.instructions[0], &mut TypeIndex::default())
		.unwrap_or_else(|error| panic!("renders: {error}"));

	assert!(page.contains("const OPEN_DISCRIMINATOR: [u8; 4] = [222, 173, 190, 239];"));
	assert!(page.contains("[0u8; 4]"));
	assert!(page.contains("pub struct Open {"));
}

#[test]
fn renders_public_key_bool_and_number_arguments() {
	let mut sponsor = InstructionArgumentNode::new("sponsor", PublicKeyTypeNode {});
	sponsor.docs = vec!["Address credited as the sponsor.".to_string()].into();
	let program = program_node(
		"registry",
		"11111111111111111111111111111111",
		vec![instruction_node(
			"enroll",
			numeric_discriminator(7),
			vec![
				InstructionAccountNode::new("member", true, true),
				InstructionAccountNode::new("authority", false, true),
			],
			vec![
				sponsor,
				InstructionArgumentNode::new("active", BooleanTypeNode::default()),
				InstructionArgumentNode::new("stake", NumberTypeNode::le(U64)),
			],
		)],
	);
	let page = render_instruction_page(&program.instructions[0], &mut TypeIndex::default())
		.unwrap_or_else(|error| panic!("renders: {error}"));

	assert!(page.contains("pub sponsor: &'argument Address,"));
	assert!(page.contains("/// Instruction argument `sponsor`."));
	assert!(page.contains("/// Address credited as the sponsor."));
	assert!(page.contains("pub active: bool,"));
	assert!(page.contains("pub stake: u64,"));
	assert!(page.contains("pub member: &'account AccountView,"));
	assert!(page.contains("CpiHandle::writable_signer(self.member)?"));
	assert!(page.contains("CpiHandle::readonly_signer(self.authority)"));
	assert!(page.contains("pub ix: EnrollIx<'argument>,"));
	assert!(page.contains("pub fn invoke(&self, program: &ProgramAccount<'_>)"));
	assert!(page.contains("pub fn invoke_signed("));
	assert!(page.contains("context.invoke_signed(&data, signers)"));
	assert!(page.contains("[0u8; 42]"));
}

#[test]
fn renders_signed_number_arguments() {
	let program = program_node(
		"registry",
		"11111111111111111111111111111111",
		vec![instruction_node(
			"adjust",
			numeric_discriminator(3),
			vec![InstructionAccountNode::new("member", true, true)],
			vec![
				InstructionArgumentNode::new("delta8", NumberTypeNode::le(NumberFormat::I8)),
				InstructionArgumentNode::new("delta16", NumberTypeNode::le(NumberFormat::I16)),
				InstructionArgumentNode::new("delta32", NumberTypeNode::le(NumberFormat::I32)),
				InstructionArgumentNode::new("delta64", NumberTypeNode::le(NumberFormat::I64)),
				InstructionArgumentNode::new("delta128", NumberTypeNode::le(NumberFormat::I128)),
			],
		)],
	);
	let page = render_instruction_page(&program.instructions[0], &mut TypeIndex::default())
		.unwrap_or_else(|error| panic!("renders: {error}"));

	for (field, rust_type) in [
		("delta8", "i8"),
		("delta16", "i16"),
		("delta32", "i32"),
		("delta64", "i64"),
		("delta128", "i128"),
	] {
		assert!(page.contains(&format!("pub {field}: {rust_type},")));
	}

	// Signed arguments use the same two's-complement little-endian write as the
	// unsigned formats, so the offsets depend only on the declared widths.
	assert!(page.contains("data[1..2].copy_from_slice(&self.delta8.to_le_bytes());"));
	assert!(page.contains("data[2..4].copy_from_slice(&self.delta16.to_le_bytes());"));
	assert!(page.contains("data[4..8].copy_from_slice(&self.delta32.to_le_bytes());"));
	assert!(page.contains("data[8..16].copy_from_slice(&self.delta64.to_le_bytes());"));
	assert!(page.contains("data[16..32].copy_from_slice(&self.delta128.to_le_bytes());"));
	assert!(page.contains("[0u8; 32]"));
}

#[test]
fn escapes_keyword_fields_and_rejects_unescapable_identifiers() {
	let program = program_node(
		"keywords",
		"11111111111111111111111111111111",
		vec![instruction_node(
			"setType",
			numeric_discriminator(1),
			vec![InstructionAccountNode::new("match", false, false)],
			vec![InstructionArgumentNode::new(
				"type",
				NumberTypeNode::le(U64),
			)],
		)],
	);
	let page = render_instruction_page(&program.instructions[0], &mut TypeIndex::default())
		.unwrap_or_else(|error| panic!("keyword fields should render: {error}"));
	assert!(page.contains("pub r#match: &'account AccountView,"));
	assert!(page.contains("pub r#type: u64,"));
	assert!(page.contains("self.r#match"));
	assert!(page.contains("self.r#type.to_le_bytes()"));

	let rejected = program_node(
		"keywords",
		"11111111111111111111111111111111",
		vec![instruction_node(
			"setSelf",
			numeric_discriminator(2),
			vec![InstructionAccountNode::new("self", false, false)],
			vec![],
		)],
	);
	assert!(render_program_to_files(&RootNode::new(rejected), &RenderConfig::default()).is_err());
}

#[test]
fn renders_address_only_instruction_lifetimes() {
	let program = program_node(
		"registry",
		"11111111111111111111111111111111",
		vec![instruction_node(
			"setOwner",
			numeric_discriminator(9),
			vec![],
			vec![InstructionArgumentNode::new("owner", PublicKeyTypeNode {})],
		)],
	);
	let page = render_instruction_page(&program.instructions[0], &mut TypeIndex::default())
		.unwrap_or_else(|error| panic!("renders address-only instruction: {error}"));

	assert!(page.contains("pub struct SetOwner<'argument> {"));
	assert!(page.contains("pub ix: SetOwnerIx<'argument>,"));
	assert!(page.contains("impl<'argument> SetOwnerIx<'argument>"));
	assert!(page.contains("impl<'argument> SetOwner<'argument>"));
}

#[test]
fn shares_one_argument_lifetime_for_addresses_and_pinapod_strings() {
	let string = codama_nodes::SizePrefixTypeNode::<TypeNode>::new(
		codama_nodes::StringTypeNode::utf8(),
		NumberTypeNode::le(U8),
	);
	let string = codama_nodes::FixedSizeTypeNode::new(string, 33);
	let program = program_node(
		"registry",
		"11111111111111111111111111111111",
		vec![instruction_node(
			"setProfile",
			numeric_discriminator(9),
			vec![],
			vec![
				InstructionArgumentNode::new("owner", PublicKeyTypeNode {}),
				InstructionArgumentNode::new("name", string),
			],
		)],
	);
	let page = render_instruction_page(&program.instructions[0], &mut TypeIndex::default())
		.unwrap_or_else(|error| panic!("renders address and String arguments: {error}"));

	assert!(page.contains("pub struct SetProfile<'argument> {"));
	assert!(page.contains("pub owner: &'argument Address,"));
	assert!(page.contains("pub name: &'argument str,"));
	assert!(page.contains("pub ix: SetProfileIx<'argument>,"));
	assert!(page.contains("impl<'argument> SetProfileIx<'argument>"));
}

#[test]
fn renders_fixed_size_byte_arguments() {
	let program = program_node(
		"todo",
		"11111111111111111111111111111111",
		vec![instruction_node(
			"stamp",
			numeric_discriminator(5),
			vec![],
			vec![InstructionArgumentNode::new(
				"digest",
				codama_nodes::FixedSizeTypeNode::new(codama_nodes::BytesTypeNode {}, 32),
			)],
		)],
	);
	let page = render_instruction_page(&program.instructions[0], &mut TypeIndex::default())
		.unwrap_or_else(|error| panic!("renders: {error}"));

	assert!(page.contains("pub digest: [u8; 32]"));
	assert!(page.contains("[0u8; 33]"));
	assert!(page.contains("data[1..33].copy_from_slice(&self.digest);"));
}

#[test]
fn renders_program_id_constants() {
	let mut root = RootNode::new(program_node(
		"registry",
		"Bp6AJD3QQ64kZVfc1YnhP7GN5UBYEHsDXpGUc1xzg4op",
		vec![instruction_node(
			"tap",
			numeric_discriminator(0),
			vec![],
			vec![],
		)],
	));
	root.program.docs = vec!["Primary registry".to_string()].into();
	root.additional_programs.push(program_node(
		"helper",
		"11111111111111111111111111111111",
		vec![],
	));
	let files = render_program_to_files(&root, &RenderConfig::default())
		.unwrap_or_else(|error| panic!("renders: {error}"));
	let programs_rs = &files[&PathBuf::from("programs.rs")];

	assert!(programs_rs.contains("pub const REGISTRY_ID: Address ="));
	assert!(programs_rs.contains("Bp6AJD3QQ64kZVfc1YnhP7GN5UBYEHsDXpGUc1xzg4op"));
	assert!(programs_rs.contains("/// Primary registry"));
	// Program docs arrive verbatim, so their intra-doc links cannot resolve
	// here; the constant carries the allow that keeps rustdoc quiet.
	assert!(programs_rs.contains("#[allow(rustdoc::broken_intra_doc_links"));
	assert!(programs_rs.contains("pub const HELPER_ID: Address ="));
	// An undocumented program emits neither the docs nor the allow.
	let helper = programs_rs
		.split("pub const HELPER_ID")
		.nth(1)
		.unwrap_or_else(|| panic!("HELPER_ID renders"));
	assert!(
		!helper.contains("rustdoc::broken_intra_doc_links"),
		"the allow belongs to documented constants only"
	);
}

#[test]
fn public_entrypoints_cover_files_programs_and_parse_errors() {
	let root = load_fixture_root("vesting_program");
	let crate_dir = unique_temp_dir("pina-cpi-renderer-entrypoints");
	render_idl_file(
		&repo_root().join("codama/idls/vesting_program.json"),
		&crate_dir,
		&RenderConfig::default(),
	)
	.unwrap_or_else(|error| panic!("IDL should render: {error}"));

	let program_dir = unique_temp_dir("pina-cpi-renderer-program");
	render_program(&root.program, &program_dir, &RenderConfig::default())
		.unwrap_or_else(|error| panic!("program should render: {error}"));

	let empty = RootNode::new(program_node(
		"empty",
		"11111111111111111111111111111111",
		vec![],
	));
	let files = render_program_to_files(&empty, &RenderConfig::default())
		.unwrap_or_else(|error| panic!("empty program should render: {error}"));
	assert!(!files.contains_key(Path::new("instructions/mod.rs")));
	let root_mod = &files[Path::new("mod.rs")];
	assert!(!root_mod.contains("mod instructions;"));
	assert!(!root_mod.contains("pub use instructions::*;"));

	let missing = unique_temp_dir("pina-cpi-renderer-missing");
	assert!(matches!(
		read_root_node(&missing),
		Err(RenderError::ReadFile { .. })
	));
	let malformed = unique_temp_dir("pina-cpi-renderer-malformed");
	fs::write(&malformed, "{").unwrap_or_else(|error| panic!("writes malformed IDL: {error}"));
	assert!(matches!(
		read_root_node(&malformed),
		Err(RenderError::ParseIdl { .. })
	));

	for path in [crate_dir, program_dir] {
		fs::remove_dir_all(path).unwrap_or_else(|error| panic!("cleans output: {error}"));
	}
	fs::remove_file(malformed).unwrap_or_else(|error| panic!("cleans malformed IDL: {error}"));
}

#[cfg(unix)]
#[test]
fn output_validation_rejects_unsafe_and_unreadable_paths() {
	use std::os::unix::fs::symlink;

	let crate_dir = unique_temp_dir("pina-cpi-renderer-paths");
	fs::create_dir_all(&crate_dir).unwrap_or_else(|error| panic!("creates temp dir: {error}"));

	for generated in [
		Path::new(""),
		Path::new("../generated"),
		Path::new("/generated"),
		Path::new("generated"),
		Path::new("src"),
	] {
		assert!(matches!(
			validate_generated_folder(generated),
			Err(RenderError::UnsafeOutputPath { .. })
		));
	}
	validate_generated_folder(Path::new("src/generated"))
		.unwrap_or_else(|error| panic!("default generated folder should be valid: {error}"));
	let crate_handle =
		open_crate_dir(&crate_dir).unwrap_or_else(|error| panic!("opens crate directory: {error}"));
	let path_blocker = crate_dir.join("path-blocker");
	fs::write(&path_blocker, "not a directory")
		.unwrap_or_else(|error| panic!("writes path blocker: {error}"));
	assert!(matches!(
		validate_generated_path(
			&crate_handle,
			&crate_dir,
			Path::new("path-blocker/generated")
		),
		Err(RenderError::ReadFile { .. })
	));

	let linked = crate_dir.join("linked");
	symlink(crate_dir.join("missing-target"), &linked)
		.unwrap_or_else(|error| panic!("creates symlink: {error}"));
	assert!(matches!(
		validate_generated_path(&crate_handle, &crate_dir, Path::new("linked/generated")),
		Err(RenderError::UnsafeOutputPath { .. })
	));

	let file = crate_dir.join("file");
	fs::write(&file, "not a directory").unwrap_or_else(|error| panic!("writes file: {error}"));
	assert!(matches!(
		validate_existing_generated_dir(&crate_handle, &crate_dir, Path::new("file"), false),
		Err(RenderError::UnsafeOutputPath { .. })
	));
	assert!(matches!(
		validate_existing_generated_dir(
			&crate_handle,
			&crate_dir,
			Path::new("path-blocker/generated"),
			false
		),
		Err(RenderError::ReadFile { .. })
	));
	assert!(matches!(
		validate_tree_has_no_symlinks(&crate_handle, &crate_dir, Path::new("file")),
		Err(RenderError::ReadFile { .. })
	));
	let tree = crate_dir.join("tree");
	fs::create_dir_all(&tree).unwrap_or_else(|error| panic!("creates tree: {error}"));
	let regular_tree = crate_dir.join("regular-tree/nested");
	fs::create_dir_all(&regular_tree)
		.unwrap_or_else(|error| panic!("creates regular tree: {error}"));
	fs::write(regular_tree.join("file.rs"), "source")
		.unwrap_or_else(|error| panic!("writes regular tree: {error}"));
	validate_tree_has_no_symlinks(&crate_handle, &crate_dir, Path::new("regular-tree"))
		.unwrap_or_else(|error| panic!("regular tree should validate: {error}"));
	symlink(crate_dir.join("missing-target"), tree.join("link"))
		.unwrap_or_else(|error| panic!("creates tree symlink: {error}"));
	assert!(matches!(
		validate_tree_has_no_symlinks(&crate_handle, &crate_dir, Path::new("tree")),
		Err(RenderError::UnsafeOutputPath { .. })
	));

	fs::remove_dir_all(crate_dir).unwrap_or_else(|error| panic!("cleans paths: {error}"));
}

#[test]
fn generated_source_and_io_error_helpers_preserve_context() {
	let mut files = BTreeMap::new();
	files.insert(PathBuf::from("invalid.rs"), "pub fn".to_string());
	assert!(matches!(
		validate_generated_sources(&files),
		Err(RenderError::InvalidGeneratedSource { .. })
	));
	assert!(matches!(
		read_file_error(Path::new("read"), std::io::Error::other("failure")),
		RenderError::ReadFile { .. }
	));
	assert!(matches!(
		write_file_error(Path::new("write"), std::io::Error::other("failure")),
		RenderError::WriteFile { .. }
	));
}

#[test]
fn scaffold_reports_each_filesystem_failure() {
	let temp = unique_temp_dir("pina-cpi-renderer-scaffold-errors");
	fs::create_dir_all(&temp).unwrap_or_else(|error| panic!("creates temp dir: {error}"));

	let blocked_crate = temp.join("blocked-crate");
	fs::write(&blocked_crate, "file").unwrap_or_else(|error| panic!("writes blocker: {error}"));
	assert!(matches!(
		open_crate_dir(&blocked_crate),
		Err(RenderError::WriteFile { .. })
	));

	let mut files = BTreeMap::new();
	files.insert(PathBuf::from("nested/file.rs"), "source".to_string());
	let blocked_base = temp.join("blocked-base");
	fs::write(&blocked_base, "file").unwrap_or_else(|error| panic!("writes base blocker: {error}"));
	assert!(matches!(
		open_crate_dir(&blocked_base),
		Err(RenderError::WriteFile { .. })
	));

	let blocked_write = temp.join("blocked-write");
	fs::create_dir_all(blocked_write.join("nested/file.rs"))
		.unwrap_or_else(|error| panic!("creates write blocker: {error}"));
	let blocked_handle = open_crate_dir(&blocked_write)
		.unwrap_or_else(|error| panic!("opens blocked output: {error}"));
	assert!(matches!(
		write_files(&blocked_handle, &blocked_write, Path::new(""), &files),
		Err(RenderError::WriteFile { .. })
	));
	assert!(matches!(
		missing_generated_dir(Path::new("generated"), std::io::Error::other("failure")),
		Err(RenderError::ReadFile { .. })
	));

	fs::remove_dir_all(temp).unwrap_or_else(|error| panic!("cleans scaffold errors: {error}"));
}

#[cfg(unix)]
#[test]
fn scaffold_and_generated_writes_refuse_symlink_targets() {
	use std::os::unix::fs::symlink;

	let root = load_fixture_root("vesting_program");
	let temp = unique_temp_dir("pina-cpi-renderer-symlink-sentinel");
	let crate_dir = temp.join("crate");
	let sentinel = temp.join("sentinel");
	fs::create_dir_all(crate_dir.join("src"))
		.unwrap_or_else(|error| panic!("creates crate: {error}"));
	fs::write(&sentinel, "preserve me").unwrap_or_else(|error| panic!("writes sentinel: {error}"));
	symlink(&sentinel, crate_dir.join("src/lib.rs"))
		.unwrap_or_else(|error| panic!("links scaffold: {error}"));

	assert!(matches!(
		render_root_node(&root, &crate_dir, &RenderConfig::default()),
		Err(RenderError::UnsafeOutputPath { .. })
	));
	assert_eq!(
		fs::read_to_string(&sentinel).unwrap_or_default(),
		"preserve me"
	);

	fs::remove_file(crate_dir.join("src/lib.rs"))
		.unwrap_or_else(|error| panic!("removes scaffold link: {error}"));
	symlink(&sentinel, crate_dir.join("Cargo.toml"))
		.unwrap_or_else(|error| panic!("links manifest scaffold: {error}"));
	assert!(matches!(
		render_root_node(&root, &crate_dir, &RenderConfig::default()),
		Err(RenderError::UnsafeOutputPath { .. })
	));
	assert_eq!(
		fs::read_to_string(&sentinel).unwrap_or_default(),
		"preserve me"
	);
	fs::remove_file(crate_dir.join("Cargo.toml"))
		.unwrap_or_else(|error| panic!("removes manifest scaffold link: {error}"));
	let config = RenderConfig {
		delete_folder_before_rendering: false,
		..RenderConfig::default()
	};
	render_root_node(&root, &crate_dir, &config)
		.unwrap_or_else(|error| panic!("creates initial output: {error}"));
	let generated_file = crate_dir.join("src/generated/programs.rs");
	fs::remove_file(&generated_file)
		.unwrap_or_else(|error| panic!("removes generated file: {error}"));
	symlink(&sentinel, &generated_file)
		.unwrap_or_else(|error| panic!("links generated file: {error}"));
	assert!(matches!(
		render_root_node(&root, &crate_dir, &config),
		Err(RenderError::UnsafeOutputPath { .. })
	));
	assert_eq!(
		fs::read_to_string(&sentinel).unwrap_or_default(),
		"preserve me"
	);

	fs::remove_dir_all(temp).unwrap_or_else(|error| panic!("cleans symlink test: {error}"));
}

/// A name read from an IDL JSON must stay inside the generated doc comment.
///
/// `CamelCaseString` derives `Deserialize` on its inner `String`, so the
/// normalization its constructor applies does not run for JSON input: a name
/// containing a newline reaches the renderer verbatim. Before the fix the raw
/// interpolation emitted everything after the newline as uncommented Rust.
#[test]
fn untrusted_idl_names_cannot_escape_generated_doc_comments() {
	let temp = unique_temp_dir("pina-cpi-doc-injection");
	fs::create_dir_all(&temp).unwrap_or_else(|error| panic!("creates temp dir: {error}"));
	let idl_path = temp.join("evil.json");
	fs::write(&idl_path, EVIL_IDL_JSON).unwrap_or_else(|error| panic!("writes evil idl: {error}"));

	let root = read_root_node(&idl_path).unwrap_or_else(|error| panic!("parses evil idl: {error}"));
	// The payload must survive deserialization verbatim, otherwise this test
	// would silently stop exercising the injection path.
	let account_name = root.program.instructions[0].accounts[0].name.as_ref();
	assert!(
		account_name.contains('\n'),
		"expected the newline to survive IDL parsing, got {account_name:?}"
	);
	assert!(
		root.program.instructions[0].arguments[0]
			.name
			.as_ref()
			.contains('\n')
	);

	let files = render_program_to_files(&root, &RenderConfig::default())
		.unwrap_or_else(|error| panic!("renders injected idl: {error}"));
	let page = files
		.get(Path::new("instructions/transfer.rs"))
		.unwrap_or_else(|| panic!("instruction page is generated"));
	assert!(page.contains("/// Instruction argument `acct"));

	// The canary may only appear inside a comment line.
	for line in page.lines() {
		if line.contains("loop {}") {
			assert!(
				line.trim_start().starts_with("///"),
				"payload escaped the doc comment: {line:?}"
			);
		}
	}
	assert!(
		!page
			.lines()
			.any(|line| line.trim_start().starts_with("const _: ()")),
		"injected item must not be emitted as source"
	);

	fs::remove_dir_all(&temp).unwrap_or_else(|error| panic!("cleans temp dir: {error}"));
}

/// Minimal Codama IDL whose account and argument names carry a code-injection payload.
const EVIL_IDL_JSON: &str = r#"{
  "kind": "rootNode",
  "standard": "codama",
  "version": "1.8.0",
  "program": {
    "kind": "programNode",
    "name": "sneaky",
    "publicKey": "11111111111111111111111111111111",
    "version": "0.0.0",
    "docs": [],
    "accounts": [],
    "pdas": [],
    "definedTypes": [],
    "events": [],
    "errors": [],
    "constants": [],
    "instructions": [
      {
        "kind": "instructionNode",
        "name": "transfer",
        "docs": [],
        "accounts": [
          {
            "kind": "instructionAccountNode",
            "name": "acct\n}\nconst _: () = loop {};\npub struct Injected {",
            "isWritable": false,
            "isSigner": false
          }
        ],
        "arguments": [
          {
            "kind": "instructionArgumentNode",
            "name": "acct\n}\nconst _: () = loop {};\npub struct Injected {",
            "type": { "kind": "publicKeyTypeNode" }
          }
        ],
        "discriminators": [
          {
            "kind": "constantDiscriminatorNode",
            "offset": 0,
            "constant": {
              "kind": "constantValueNode",
              "type": { "kind": "numberTypeNode", "format": "u8", "endian": "le" },
              "value": { "kind": "numberValueNode", "number": 7 }
            }
          }
        ]
      }
    ]
  },
  "additionalPrograms": []
}"#;
/// Loads a checked-in foreign IDL fixture.
fn foreign_fixture_root(name: &str) -> RootNode {
	let fixture_path = Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("fixtures")
		.join(format!("{name}.json"));
	read_root_node(&fixture_path)
		.unwrap_or_else(|error| panic!("failed to load foreign fixture `{name}`: {error}"))
}

/// Every checked-in foreign IDL, as `(fixture name, instruction count)`.
const FOREIGN_FIXTURES: &[(&str, usize)] = &[
	("switchboard_on_demand", 4),
	("metaplex_token_metadata", 58),
	("meteora_dlmm", 76),
	("squads_v4_multisig", 36),
];

#[test]
fn renders_every_foreign_idl_fixture() {
	for (name, expected_instructions) in FOREIGN_FIXTURES {
		let root = foreign_fixture_root(name);
		assert_eq!(
			root.program.instructions.len(),
			*expected_instructions,
			"fixture `{name}` changed shape"
		);

		let config = RenderConfig {
			skip_unsupported_instructions: true,
			..RenderConfig::default()
		};
		let files = render_program_to_files(&root, &config)
			.unwrap_or_else(|error| panic!("fixture `{name}` failed to render: {error}"));

		// Every rendered instruction gets a page, and the root module wires the
		// result. Skipped instructions are recorded in `instructions/mod.rs`.
		assert!(files.contains_key(Path::new("mod.rs")), "fixture `{name}`");
		assert!(
			files.contains_key(Path::new("programs.rs")),
			"fixture `{name}`"
		);
		let instructions_mod = files
			.get(Path::new("instructions/mod.rs"))
			.unwrap_or_else(|| panic!("fixture `{name}` has no instructions module"));
		for instruction in &root.program.instructions {
			let page = format!("instructions/{}.rs", snake(instruction.name.as_ref()));
			let rendered = files.contains_key(Path::new(&page));
			let skipped =
				instructions_mod.contains(&format!("// Skipped `{}`", instruction.name.as_ref()));
			assert!(
				rendered || skipped,
				"fixture `{name}` neither rendered nor skipped `{}`",
				instruction.name.as_ref()
			);
		}
	}
}

#[test]
fn generates_compilable_sources_for_every_foreign_idl() {
	for (name, _) in FOREIGN_FIXTURES {
		let root = foreign_fixture_root(name);
		// Real-world IDLs carry instructions whose account lists this renderer
		// cannot express yet (Anchor's `omitted` strategy), so the fixture gate
		// renders with skips allowed and the recorded skips stay visible.
		let config = RenderConfig {
			skip_unsupported_instructions: true,
			..RenderConfig::default()
		};
		let files = render_program_to_files(&root, &config)
			.unwrap_or_else(|error| panic!("fixture `{name}` failed to render: {error}"));

		// `render_program_to_files` already parses each page with `syn`, so a
		// pass here means every generated file is syntactically valid Rust.
		assert!(!files.is_empty(), "fixture `{name}` produced no files");
	}
}

/// Switchboard is the flagship case from the hardening issue, and the
/// hand-written `pina-rs/lootbox` crate is its capability benchmark. These
/// values are pinned to that crate and to the deployed program's Anchor IDL.
#[test]
fn switchboard_matches_the_hand_written_reference_crate() {
	let root = foreign_fixture_root("switchboard_on_demand");
	let files = render_program_to_files(&root, &RenderConfig::default())
		.unwrap_or_else(|error| panic!("switchboard should render: {error}"));

	// Discriminators pinned to the hand-written crate's unit tests.
	let expected = [
		(
			"randomness_init",
			"[9, 9, 204, 33, 50, 116, 113, 15]",
			13,
			16,
		),
		(
			"randomness_commit",
			"[52, 170, 152, 201, 179, 133, 242, 141]",
			5,
			8,
		),
		(
			"randomness_reveal",
			"[197, 181, 187, 10, 30, 58, 20, 73]",
			12,
			105,
		),
		(
			"randomness_close",
			"[146, 101, 14, 74, 225, 246, 0, 156]",
			10,
			8,
		),
	];

	for (instruction, discriminator, accounts, encoded_len) in expected {
		let page = format!("instructions/{instruction}.rs");
		let source = files
			.get(Path::new(&page))
			.unwrap_or_else(|| panic!("switchboard is missing `{page}`"));

		assert!(
			source.contains(discriminator),
			"`{instruction}` discriminator drifted: expected {discriminator}"
		);
		assert_eq!(
			source.matches("CpiHandle::").count(),
			accounts,
			"`{instruction}` account list drifted"
		);
		assert!(
			source.contains(&format!("pub const LEN: usize = {encoded_len};")),
			"`{instruction}` encoded length drifted: expected {encoded_len}"
		);
	}
}

#[test]
fn documents_every_rejected_foreign_argument_shape() {
	// The issue requires a deliberate, recorded decision for each type the
	// renderer refuses. These are the shapes it must never accept silently.
	let cases = [
		(
			"shortU16",
			NumberTypeNode::le(NumberFormat::ShortU16),
			"variable-length prefix",
		),
		(
			"f32",
			NumberTypeNode::le(NumberFormat::F32),
			"floating-point",
		),
		(
			"big-endian u16",
			NumberTypeNode::be(NumberFormat::U16),
			"little-endian",
		),
	];

	for (label, node, expected_reason) in cases {
		let error = wire::plan(
			&node.into(),
			&mut TypeIndex::default(),
			"documented rejection",
		)
		.expect_err(&format!("`{label}` must be rejected"));
		assert!(
			error.to_string().contains(expected_reason),
			"`{label}` rejection must explain `{expected_reason}`, got: {error}"
		);
	}
}

#[test]
fn renders_read_only_account_parsers_for_foreign_idls() {
	for (name, _) in FOREIGN_FIXTURES {
		let root = foreign_fixture_root(name);
		let config = RenderConfig {
			skip_unsupported_instructions: true,
			..RenderConfig::default()
		};
		let files = render_program_to_files(&root, &config)
			.unwrap_or_else(|error| panic!("fixture `{name}` failed to render: {error}"));

		for account in &root.program.accounts {
			let module = snake(account.name.as_ref());
			let page = format!("accounts/{module}.rs");
			let source = files
				.get(Path::new(&page))
				.unwrap_or_else(|| panic!("fixture `{name}` is missing `{page}`"));

			// Every account gets its declared layout plus a discriminator guard,
			// whether or not a parser could be generated for it.
			assert!(
				source.contains("pub fn matches("),
				"`{page}` has no discriminator guard"
			);
			assert!(
				source.contains("pub const LEN: usize")
					|| source.contains("pub const MAX_LEN: usize"),
				"`{page}` declares no encoded size"
			);
		}
	}
}

/// The Switchboard randomness account is the parser the hardening issue calls
/// out: `pina-rs/lootbox` hand-wrote 408 bytes of offset arithmetic for it.
#[test]
fn switchboard_account_parser_matches_the_hand_written_offsets() {
	let root = foreign_fixture_root("switchboard_on_demand");
	let files = render_program_to_files(&root, &RenderConfig::default())
		.unwrap_or_else(|error| panic!("switchboard should render: {error}"));
	let source = files
		.get(Path::new("accounts/randomness_account_data.rs"))
		.unwrap_or_else(|| panic!("switchboard has no randomness account parser"));

	// Size pinned to `RandomnessAccountData` in `switchboard-on-demand` 0.13.0.
	assert!(source.contains("pub const LEN: usize = 408;"));
	// Account discriminator pinned to the deployed program, and to the
	// hand-written crate's `RANDOMNESS_ACCOUNT_DISCRIMINATOR`.
	assert!(source.contains("[10, 66, 229, 135, 220, 239, 217, 114]"));
	assert!(source.contains("pub fn parse(data: &[u8])"));
	assert!(source.contains("pub fn matches(data: &[u8]) -> bool"));

	// Each field the hand-written parser reads must be present.
	for field in [
		"authority",
		"queue",
		"seed_slothash",
		"seed_slot",
		"oracle",
		"reveal_slot",
		"value",
	] {
		assert!(
			source.contains(&format!("pub {field}:")),
			"missing `{field}`"
		);
	}
}

/// Pina's own compact accounts use `preOffset`/`postOffset` nodes and a
/// discriminator at a non-zero offset. Neither has a statically known position,
/// so the account ships its layout without a parser instead of failing to
/// render — a regression that previously broke `test:idl` for every example.
#[test]
fn renders_examples_with_runtime_relative_account_layouts() {
	for name in ["compact_accounts_program", "migrations_program"] {
		let root = load_fixture_root(name);
		let files = render_program_to_files(&root, &RenderConfig::default())
			.unwrap_or_else(|error| panic!("`{name}` should render: {error}"));

		for account in &root.program.accounts {
			let page = format!("accounts/{}.rs", snake(account.name.as_ref()));
			let source = files
				.get(Path::new(&page))
				.unwrap_or_else(|| panic!("`{name}` is missing `{page}`"));

			// The layout ships either way; a parser is optional.
			assert!(
				source.contains("pub struct "),
				"`{page}` has no layout struct"
			);
			if !source.contains("pub fn parse(") {
				assert!(
					source.contains("PARSER_UNSUPPORTED"),
					"`{page}` omits its parser without recording why"
				);
			}
		}
	}
}

/// Boolean account fields previously decoded as `let value = value;`, which
/// referenced itself and failed to compile. Every committed example with a
/// boolean account field must produce a parser that reads it from the buffer.
#[test]
fn account_parsers_read_boolean_fields_from_the_buffer() {
	for name in [
		"role_registry_program",
		"validation_program",
		"escrow_program",
	] {
		let root = load_fixture_root(name);
		let files = render_program_to_files(&root, &RenderConfig::default())
			.unwrap_or_else(|error| panic!("`{name}` should render: {error}"));

		for (path, source) in &files {
			if !path.starts_with("accounts") || !source.contains("pub fn parse(") {
				continue;
			}
			// A self-referential binding is the failure this guards against.
			assert!(
				!source.contains("let value = value;"),
				"`{name}` {path:?} decodes a field into itself"
			);
			for line in source.lines() {
				let trimmed = line.trim();
				if let Some(rest) = trimmed.strip_prefix("let ") {
					if let Some((name, value)) = rest.split_once(" = ") {
						let name = name.trim_end_matches(':').trim();
						assert_ne!(
							name,
							value.trim_end_matches(';').trim(),
							"`{name}` {path:?} binds `{name}` to itself"
						);
					}
				}
			}
		}
	}
}

mod account_planning {
	use codama_nodes::StructFieldTypeNode;

	use super::render::accounts;
	use super::*;

	fn account_node(name: &str, fields: Vec<StructFieldTypeNode>) -> codama_nodes::AccountNode {
		codama_nodes::AccountNode {
			name: name.into(),
			data: codama_nodes::NestedTypeNode::Value(codama_nodes::StructTypeNode::new(fields)),
			discriminators: Vec::new().into(),
			docs: Vec::new().into(),
			pda: None,
			size: None,
		}
	}

	fn field(name: &str, r#type: TypeNode) -> StructFieldTypeNode {
		StructFieldTypeNode::new(name, r#type)
	}

	/// A discriminator field: present in the layout, but baked into the program
	/// with an omitted default the account parser can read its bytes from.
	fn omitted_field(name: &str, default: ValueNode) -> StructFieldTypeNode {
		let mut node = StructFieldTypeNode::new(name, NumberTypeNode::le(NumberFormat::U64));
		node.default_value_strategy = Some(codama_nodes::DefaultValueStrategy::Omitted);
		node.default_value = Box::new(Some(default));
		node
	}

	fn discriminated_account(
		name: &str,
		fields: Vec<StructFieldTypeNode>,
		discriminators: Vec<DiscriminatorNode>,
	) -> codama_nodes::AccountNode {
		codama_nodes::AccountNode {
			discriminators: discriminators.into(),
			..account_node(name, fields)
		}
	}

	fn amount_field() -> StructFieldTypeNode {
		field(
			"amount",
			TypeNode::Number(NumberTypeNode::le(NumberFormat::U64)),
		)
	}

	fn field_discriminator(name: &str, offset: u64) -> DiscriminatorNode {
		DiscriminatorNode::Field(codama_nodes::FieldDiscriminatorNode::new(name, offset))
	}

	#[test]
	fn uses_the_declared_field_name_or_a_positional_fallback() {
		let named = field("authority", TypeNode::PublicKey(PublicKeyTypeNode::new()));
		let unnamed = field("", TypeNode::Number(NumberTypeNode::le(NumberFormat::U8)));
		assert_eq!(accounts::field_name(&named, 0), "authority");
		assert_eq!(accounts::field_name(&unnamed, 1), "field_1");
	}

	#[test]
	fn reads_field_discriminator_bytes_from_every_literal_shape() {
		let mut types = TypeIndex::default();
		let account = discriminated_account(
			"tagged",
			vec![
				omitted_field(
					"tag",
					ValueNode::Bytes(BytesValueNode::base16("a1b2c3d4e5f6a7b8")),
				),
				amount_field(),
			],
			vec![field_discriminator("tag", 0)],
		);
		let planned = accounts::plan_account(&account, &mut types)
			.unwrap_or_else(|error| panic!("bytes discriminator should plan: {error}"));
		let page = accounts::render_planned_account(&planned);
		assert!(page.contains("TAGGED_DISCRIMINATOR"));
		assert!(page.contains("161, 178, 195, 212, 229, 246, 167, 184"));

		let account = discriminated_account(
			"numbered",
			vec![
				omitted_field(
					"tag",
					ValueNode::Number(NumberValueNode::new(Number::UnsignedInteger(1))),
				),
				amount_field(),
			],
			vec![field_discriminator("tag", 0)],
		);
		let planned = accounts::plan_account(&account, &mut types)
			.unwrap_or_else(|error| panic!("number discriminator should plan: {error}"));
		let page = accounts::render_planned_account(&planned);
		assert!(page.contains("[1, 0, 0, 0, 0, 0, 0, 0]"));

		let account = discriminated_account(
			"signed",
			vec![
				omitted_field(
					"tag",
					ValueNode::Number(NumberValueNode::new(Number::SignedInteger(-1))),
				),
				amount_field(),
			],
			vec![field_discriminator("tag", 0)],
		);
		let planned = accounts::plan_account(&account, &mut types)
			.unwrap_or_else(|error| panic!("signed discriminator should plan: {error}"));
		let page = accounts::render_planned_account(&planned);
		assert!(page.contains("[255, 255, 255, 255, 255, 255, 255, 255]"));
	}

	#[test]
	fn rejects_unusable_field_discriminators() {
		// A field discriminator naming a field the layout does not carry.
		let account = discriminated_account(
			"ghosted",
			vec![amount_field()],
			vec![field_discriminator("tag", 0)],
		);
		let error = accounts::plan_account(&account, &mut TypeIndex::default())
			.err()
			.expect("a missing discriminator field must be rejected");
		assert!(error.to_string().contains("not present"));

		// A discriminator field without an omitted default has no bytes to read.
		let account = discriminated_account(
			"optional",
			vec![amount_field()],
			vec![field_discriminator("amount", 0)],
		);
		let error = accounts::plan_account(&account, &mut TypeIndex::default())
			.err()
			.expect("a non-omitted discriminator field must be rejected");
		assert!(error.to_string().contains("no omitted default value"));

		// A float literal has no integer byte representation.
		let account = discriminated_account(
			"floated",
			vec![
				omitted_field(
					"tag",
					ValueNode::Number(NumberValueNode::new(Number::Float(1.5))),
				),
				amount_field(),
			],
			vec![field_discriminator("tag", 0)],
		);
		let error = accounts::plan_account(&account, &mut TypeIndex::default())
			.err()
			.expect("a float discriminator must be rejected");
		assert!(error.to_string().contains("float"));

		// A boolean default is not a byte or number literal.
		let account = discriminated_account(
			"flagged",
			vec![
				omitted_field(
					"tag",
					ValueNode::String(codama_nodes::StringValueNode::new("nope")),
				),
				amount_field(),
			],
			vec![field_discriminator("tag", 0)],
		);
		let error = accounts::plan_account(&account, &mut TypeIndex::default())
			.err()
			.expect("a non-literal discriminator must be rejected");
		assert!(error.to_string().contains("byte or number literal"));
	}

	#[test]
	fn constant_discriminators_accept_bytes_and_numbers_only() {
		let mut types = TypeIndex::default();
		let number_constant = || {
			DiscriminatorNode::Constant(ConstantDiscriminatorNode::new(
				ConstantValueNode::new(
					TypeNode::Number(NumberTypeNode::le(NumberFormat::U64)),
					ValueNode::Number(NumberValueNode::new(Number::UnsignedInteger(7))),
				),
				0,
			))
		};

		let account =
			discriminated_account("stamped", vec![amount_field()], vec![number_constant()]);
		let planned = accounts::plan_account(&account, &mut types)
			.unwrap_or_else(|error| panic!("constant number discriminator should plan: {error}"));
		let page = accounts::render_planned_account(&planned);
		assert!(page.contains("STAMPED_DISCRIMINATOR"));
		assert!(page.contains("[7, 0, 0, 0, 0, 0, 0, 0]"));

		let account = discriminated_account(
			"branded",
			vec![amount_field()],
			vec![DiscriminatorNode::Constant(ConstantDiscriminatorNode::new(
				ConstantValueNode::new(
					TypeNode::Bytes(codama_nodes::BytesTypeNode::new()),
					ValueNode::Bytes(BytesValueNode::base16("a1b2c3d4")),
				),
				0,
			))],
		);
		let planned = accounts::plan_account(&account, &mut types)
			.unwrap_or_else(|error| panic!("constant bytes discriminator should plan: {error}"));
		let page = accounts::render_planned_account(&planned);
		assert!(page.contains("BRANDED_DISCRIMINATOR"));
		assert!(page.contains("161, 178, 195, 212"));

		let account = discriminated_account(
			"seedy",
			vec![amount_field()],
			vec![DiscriminatorNode::Constant(ConstantDiscriminatorNode::new(
				ConstantValueNode::new(
					TypeNode::String(codama_nodes::StringTypeNode::utf8()),
					ValueNode::String(codama_nodes::StringValueNode::new("anchor")),
				),
				0,
			))],
		);
		let error = accounts::plan_account(&account, &mut TypeIndex::default())
			.err()
			.expect("a string constant discriminator must be rejected");
		assert!(error.to_string().contains("byte or number literals"));

		let account = discriminated_account(
			"floated",
			vec![amount_field()],
			vec![DiscriminatorNode::Constant(ConstantDiscriminatorNode::new(
				ConstantValueNode::new(
					TypeNode::Number(NumberTypeNode::le(NumberFormat::F64)),
					ValueNode::Number(NumberValueNode::new(Number::Float(1.5))),
				),
				0,
			))],
		);
		let error = accounts::plan_account(&account, &mut TypeIndex::default())
			.err()
			.expect("a float constant discriminator must be rejected");
		assert!(error.to_string().contains("float"));
	}

	#[test]
	fn withholds_the_parser_for_a_nonzero_field_discriminator_offset() {
		// A field discriminator that does not continue from offset zero cannot
		// gate a parser, because no byte prefix identifies the account.
		let account = discriminated_account(
			"late",
			vec![amount_field()],
			vec![field_discriminator("amount", 8)],
		);
		let planned = accounts::plan_account(&account, &mut TypeIndex::default())
			.unwrap_or_else(|error| panic!("the layout should still plan: {error}"));
		let page = accounts::render_planned_account(&planned);
		assert!(!page.contains("LATE_DISCRIMINATOR"));
		assert!(page.contains("!data.is_empty()"));
	}

	#[test]
	fn combines_adjacent_constant_discriminators_into_one_prefix() {
		// Migration-aware IDLs tag an account with several adjacent one-byte
		// constants (the program discriminator plus a migration version), which
		// together form the guard's prefix.
		let number_constant = |offset: u64, value: u64| {
			DiscriminatorNode::Constant(ConstantDiscriminatorNode::new(
				ConstantValueNode::new(
					TypeNode::Number(NumberTypeNode::le(NumberFormat::U8)),
					ValueNode::Number(NumberValueNode::new(Number::UnsignedInteger(value))),
				),
				offset,
			))
		};
		let account = discriminated_account(
			"migrated",
			vec![amount_field()],
			vec![number_constant(0, 1), number_constant(1, 0)],
		);
		let planned = accounts::plan_account(&account, &mut TypeIndex::default())
			.unwrap_or_else(|error| panic!("adjacent constants should plan: {error}"));
		let page = accounts::render_planned_account(&planned);
		assert!(page.contains("MIGRATED_DISCRIMINATOR: [u8; 2] = [1, 0]"));
		assert!(page.contains("data.len() >= 2"));

		let account = discriminated_account(
			"skipped",
			vec![amount_field()],
			vec![number_constant(0, 1), number_constant(2, 0)],
		);
		let planned = accounts::plan_account(&account, &mut TypeIndex::default())
			.unwrap_or_else(|error| panic!("a gapped prefix should still plan: {error}"));
		let page = accounts::render_planned_account(&planned);
		assert!(!page.contains("SKIPPED_DISCRIMINATOR"));
	}

	#[test]
	fn narrows_discriminator_bytes_to_the_declared_width() {
		let mut types = TypeIndex::default();
		let constant = |format: NumberFormat, value: Number| {
			DiscriminatorNode::Constant(ConstantDiscriminatorNode::new(
				ConstantValueNode::new(
					TypeNode::Number(NumberTypeNode::le(format)),
					ValueNode::Number(NumberValueNode::new(value)),
				),
				0,
			))
		};

		// Each declared width produces exactly that many bytes.
		for (format, expected) in [
			(NumberFormat::U8, "[9]"),
			(NumberFormat::U16, "[9, 0]"),
			(NumberFormat::U32, "[9, 0, 0, 0]"),
			(NumberFormat::U64, "[9, 0, 0, 0, 0, 0, 0, 0]"),
		] {
			let account = discriminated_account(
				"sized",
				vec![amount_field()],
				vec![constant(format, Number::UnsignedInteger(9))],
			);
			let planned = accounts::plan_account(&account, &mut types)
				.unwrap_or_else(|error| panic!("{format:?} should plan: {error}"));
			let page = accounts::render_planned_account(&planned);
			assert!(
				page.contains(expected),
				"{format:?} rendered:
{page}"
			);
		}

		// A signed literal keeps its two's-complement pattern.
		let account = discriminated_account(
			"negative",
			vec![amount_field()],
			vec![constant(NumberFormat::U8, Number::SignedInteger(-1))],
		);
		let planned = accounts::plan_account(&account, &mut types)
			.unwrap_or_else(|error| panic!("a signed literal should plan: {error}"));
		let page = accounts::render_planned_account(&planned);
		assert!(page.contains("[255]"));
	}

	#[test]
	fn rejects_discriminators_that_do_not_fit_their_declared_width() {
		let constant = |format: NumberFormat, value: Number| {
			DiscriminatorNode::Constant(ConstantDiscriminatorNode::new(
				ConstantValueNode::new(
					TypeNode::Number(NumberTypeNode::le(format)),
					ValueNode::Number(NumberValueNode::new(value)),
				),
				0,
			))
		};

		// 256 does not fit a u8, and a signed -1 does not fit a u8 either once
		// narrowed; both are reported instead of silently truncating.
		for value in [Number::UnsignedInteger(256), Number::SignedInteger(-129)] {
			let account = discriminated_account(
				"overflow",
				vec![amount_field()],
				vec![constant(NumberFormat::U8, value.clone())],
			);
			let error = accounts::plan_account(&account, &mut TypeIndex::default())
				.err()
				.expect("an out-of-range discriminator must be rejected");
			assert!(error.to_string().contains("does not fit"));
		}

		// Big-endian and unsupported widths are rejected with their reasons.
		let account = discriminated_account(
			"big_endian",
			vec![amount_field()],
			vec![DiscriminatorNode::Constant(ConstantDiscriminatorNode::new(
				ConstantValueNode::new(
					TypeNode::Number(NumberTypeNode::be(NumberFormat::U8)),
					ValueNode::Number(NumberValueNode::new(Number::UnsignedInteger(1))),
				),
				0,
			))],
		);
		let error = accounts::plan_account(&account, &mut TypeIndex::default())
			.err()
			.expect("big-endian discriminators must be rejected");
		assert!(error.to_string().contains("little-endian"));

		let account = discriminated_account(
			"wide",
			vec![amount_field()],
			vec![constant(NumberFormat::U128, Number::UnsignedInteger(1))],
		);
		let error = accounts::plan_account(&account, &mut TypeIndex::default())
			.err()
			.expect("u128 discriminators must be rejected");
		assert!(error.to_string().contains("at most 8 bytes"));
	}

	#[test]
	fn rejects_number_literals_whose_declared_type_is_not_a_number() {
		// A malformed IDL can pair a number literal with a non-number type; the
		// mismatch is reported rather than assumed to be eight bytes.
		let mut field =
			StructFieldTypeNode::new("tag", TypeNode::PublicKey(PublicKeyTypeNode::new()));
		field.default_value_strategy = Some(codama_nodes::DefaultValueStrategy::Omitted);
		field.default_value = Box::new(Some(ValueNode::Number(NumberValueNode::new(
			Number::UnsignedInteger(1),
		))));
		let account = discriminated_account(
			"mismatched",
			vec![field, amount_field()],
			vec![field_discriminator("tag", 0)],
		);
		let error = accounts::plan_account(&account, &mut TypeIndex::default())
			.err()
			.expect("a number literal without a number type must be rejected");
		assert!(error.to_string().contains("must declare a number type"));

		// The same mismatch on a constant discriminator.
		let account = discriminated_account(
			"constant_mismatch",
			vec![amount_field()],
			vec![DiscriminatorNode::Constant(ConstantDiscriminatorNode::new(
				ConstantValueNode::new(
					TypeNode::PublicKey(PublicKeyTypeNode::new()),
					ValueNode::Number(NumberValueNode::new(Number::UnsignedInteger(1))),
				),
				0,
			))],
		);
		let error = accounts::plan_account(&account, &mut TypeIndex::default())
			.err()
			.expect("a number constant without a number type must be rejected");
		assert!(error.to_string().contains("must declare a number type"));
	}

	#[test]
	fn only_a_whole_address_identifier_pulls_in_the_import() {
		// A type whose name merely contains `Address` must not trigger the
		// import, or the generated page fails a `-D warnings` build.
		assert!(accounts::test_mentions_address("Address"));
		assert!(accounts::test_mentions_address("Option<Address>"));
		assert!(accounts::test_mentions_address("&'argument Address"));
		assert!(!accounts::test_mentions_address("AddressBook"));
		assert!(!accounts::test_mentions_address("[AddressLike; 4]"));
		assert!(!accounts::test_mentions_address("u64"));
	}

	#[test]
	fn withholds_the_parser_for_a_size_discriminator() {
		// A size discriminator is metadata, not bytes this client can check.
		let account = discriminated_account(
			"sized",
			vec![amount_field()],
			vec![DiscriminatorNode::Size(
				codama_nodes::SizeDiscriminatorNode::new(8),
			)],
		);
		let planned = accounts::plan_account(&account, &mut TypeIndex::default())
			.unwrap_or_else(|error| panic!("the layout should still plan: {error}"));
		let page = accounts::render_planned_account(&planned);
		assert!(!page.contains("SIZED_DISCRIMINATOR"));
	}

	#[test]
	fn withholds_the_parser_for_a_nonzero_constant_discriminator() {
		// A constant discriminator at a non-zero offset cannot gate a parser.
		let account = discriminated_account(
			"shifted",
			vec![amount_field()],
			vec![DiscriminatorNode::Constant(ConstantDiscriminatorNode::new(
				ConstantValueNode::new(
					TypeNode::Number(NumberTypeNode::le(NumberFormat::U64)),
					ValueNode::Number(NumberValueNode::new(Number::UnsignedInteger(7))),
				),
				8,
			))],
		);
		let planned = accounts::plan_account(&account, &mut TypeIndex::default())
			.unwrap_or_else(|error| panic!("the layout should still plan: {error}"));
		let page = accounts::render_planned_account(&planned);
		assert!(!page.contains("SHIFTED_DISCRIMINATOR"));
	}

	#[test]
	fn renders_accounts_without_a_discriminator_or_parser() {
		let root = load_fixture_root("vesting_program");
		// The vesting IDL has no accounts module; exercise the renderer through
		// a minimal synthetic account with an unsupported field.
		let mut types = TypeIndex::default();
		let account = account_node(
			"opaque",
			vec![field(
				"payload",
				TypeNode::String(codama_nodes::StringTypeNode::utf8()),
			)],
		);
		let planned = accounts::plan_account(&account, &mut types)
			.unwrap_or_else(|error| panic!("should plan: {error}"));
		let page = accounts::render_planned_account(&planned);
		assert!(page.contains("pub struct Opaque"));
		// A bare string has no fixed size, so the account reports a ceiling.
		assert!(page.contains("pub const MAX_LEN") || page.contains("pub const LEN"));
	}
}

mod foreign_fixture_accounts {
	use super::render::accounts;
	use super::*;

	/// Accounts whose fields cannot all be located still ship their layout,
	/// with the reason recorded instead of a parser that would misread.
	///
	/// Metaplex also carries one instruction using the `omitted`
	/// optional-account strategy, which the fixed-size handle set cannot
	/// express, so the render skips it and records the reason.
	#[test]
	fn renders_parser_unsupported_accounts_with_their_reason() {
		let root = foreign_fixture_root("metaplex_token_metadata");
		let config = RenderConfig {
			skip_unsupported_instructions: true,
			..RenderConfig::default()
		};
		let files = render_program_to_files(&root, &config)
			.unwrap_or_else(|error| panic!("render: {error}"));

		let page = files
			.get(Path::new("accounts/collection_authority_record.rs"))
			.unwrap_or_else(|| panic!("missing collection authority record"));
		assert!(page.contains("PARSER_UNSUPPORTED"));
		assert!(page.contains("pub struct CollectionAuthorityRecord"));

		let instructions_mod = files
			.get(Path::new("instructions/mod.rs"))
			.unwrap_or_else(|| panic!("missing instructions mod"));
		assert!(instructions_mod.contains("Skipped `deprecatedMintNewEdition"));
		assert!(instructions_mod.contains("omitted optional-account strategy"));
		assert!(!instructions_mod.contains("pub(crate) mod r#deprecated_mint_new_edition"));
	}

	/// Without the skip flag an unsupported instruction fails the whole render.
	#[test]
	fn fails_closed_on_the_omitted_optional_account_strategy() {
		let root = foreign_fixture_root("metaplex_token_metadata");
		let error = render_program_to_files(&root, &RenderConfig::default())
			.err()
			.expect("the omitted strategy must fail a default render");
		assert!(
			error
				.to_string()
				.contains("omitted optional-account strategy")
		);
	}

	/// A discriminated account with only fixed-width fields gets a complete
	/// parser and a LEN that matches the on-chain layout.
	#[test]
	fn switchboard_parser_has_the_full_layout() {
		let root = foreign_fixture_root("switchboard_on_demand");
		let files = render_program_to_files(&root, &RenderConfig::default())
			.unwrap_or_else(|error| panic!("render: {error}"));
		let page = files
			.get(Path::new("accounts/randomness_account_data.rs"))
			.unwrap_or_else(|| panic!("missing randomness account"));
		assert!(page.contains("pub const LEN: usize = 408;"));
		assert!(page.contains("pub fn parse(data: &[u8])"));
	}
}

mod defined_type_pages {
	use codama_nodes::DefinedTypeNode;
	use codama_nodes::StructFieldTypeNode;

	use super::*;

	#[test]
	fn rejects_defined_types_that_are_not_structs_or_enums() {
		let mut types = TypeIndex::default();
		let defined = DefinedTypeNode::new("plain", NumberTypeNode::le(NumberFormat::U64));
		let error = render::types::render_type_page(&defined, &mut types)
			.expect_err("scalar defined types must be rejected");
		assert!(error.to_string().contains("become Rust types"));
	}

	#[test]
	fn propagates_field_planning_errors_from_struct_pages() {
		let mut types = TypeIndex::default();
		let defined = DefinedTypeNode::new(
			"broken",
			codama_nodes::StructTypeNode::new(vec![StructFieldTypeNode::new(
				"bare",
				codama_nodes::StringTypeNode::utf8(),
			)]),
		);
		let error = render::types::render_type_page(&defined, &mut types)
			.expect_err("bare strings must be rejected");
		assert!(error.to_string().contains("length prefix"));
	}

	#[test]
	fn renders_enum_pages_with_wide_discriminants() {
		for format in [
			NumberFormat::U8,
			NumberFormat::U16,
			NumberFormat::U32,
			NumberFormat::U64,
		] {
			let mut types = TypeIndex::default();
			let defined = DefinedTypeNode::new(
				"sized",
				codama_nodes::EnumTypeNode {
					variants: vec![codama_nodes::EnumEmptyVariantTypeNode::new("only").into()],
					size: NumberTypeNode::le(format).into(),
				},
			);
			let page = render::types::render_type_page(&defined, &mut types)
				.unwrap_or_else(|error| panic!("{format:?} should render: {error}"));
			assert!(page.contains("pub enum Sized"));
		}

		let mut types = TypeIndex::default();
		let defined = DefinedTypeNode::new(
			"bad",
			codama_nodes::EnumTypeNode {
				variants: vec![codama_nodes::EnumEmptyVariantTypeNode::new("only").into()],
				size: NumberTypeNode::le(NumberFormat::U128).into(),
			},
		);
		let error = render::types::render_type_page(&defined, &mut types)
			.expect_err("u128 discriminants must be rejected");
		assert!(error.to_string().contains("discriminants must be"));
	}

	#[test]
	fn defined_type_pages_gate_address_import_and_avoid_redundant_borrows() {
		use codama_nodes::EnumEmptyVariantTypeNode;
		use codama_nodes::EnumTupleVariantTypeNode;
		use codama_nodes::EnumTypeNode;
		use codama_nodes::OptionTypeNode;
		use codama_nodes::StructFieldTypeNode;
		use codama_nodes::StructTypeNode;
		use codama_nodes::TupleTypeNode;

		let plain_struct = DefinedTypeNode {
			name: "feeConfig".into(),
			docs: Docs::default(),
			r#type: Box::new(
				StructTypeNode::new(vec![
					StructFieldTypeNode::new("bps", NumberTypeNode::le(NumberFormat::U16)),
					StructFieldTypeNode::new("active", BooleanTypeNode::default()),
					StructFieldTypeNode::new(
						"fallback",
						OptionTypeNode {
							fixed: Some(true),
							item: Box::new(NumberTypeNode::le(NumberFormat::U16).into()),
							prefix: NumberTypeNode::le(U8).into(),
						},
					),
				])
				.into(),
			),
		};
		let address_struct = DefinedTypeNode {
			name: "ownerConfig".into(),
			docs: Docs::default(),
			r#type: Box::new(
				StructTypeNode::new(vec![StructFieldTypeNode::new(
					"authority",
					PublicKeyTypeNode {},
				)])
				.into(),
			),
		};
		let plain_enum = DefinedTypeNode {
			name: "tier".into(),
			docs: Docs::default(),
			r#type: Box::new(
				EnumTypeNode::new(vec![
					EnumEmptyVariantTypeNode::new("standard").into(),
					EnumEmptyVariantTypeNode::new("vip").into(),
				])
				.into(),
			),
		};
		let address_enum = DefinedTypeNode {
			name: "target".into(),
			docs: Docs::default(),
			r#type: Box::new(
				EnumTypeNode::new(vec![
					EnumEmptyVariantTypeNode::new("none").into(),
					EnumTupleVariantTypeNode::new(
						"account",
						TupleTypeNode::new(vec![PublicKeyTypeNode {}.into()]),
					)
					.into(),
				])
				.into(),
			),
		};

		let mut types = TypeIndex::default();
		let plain_struct_page = render_type_page(&plain_struct, &mut types)
			.unwrap_or_else(|error| panic!("plain struct failed: {error}"));
		assert!(!plain_struct_page.contains("use pina::Address;"));
		assert!(plain_struct_page.contains("&self.bps.to_le_bytes()"));
		assert!(plain_struct_page.contains("u8::from(self.active)"));
		assert!(plain_struct_page.contains("match &self.fallback {"));
		assert!(!plain_struct_page.contains("(&self.bps)"));
		assert!(!plain_struct_page.contains("(&self.active)"));
		assert!(!plain_struct_page.contains("(&self.fallback)"));

		let address_struct_page = render_type_page(&address_struct, &mut types)
			.unwrap_or_else(|error| panic!("address struct failed: {error}"));
		assert!(address_struct_page.contains("use pina::Address;"));
		assert!(address_struct_page.contains("self.authority.as_ref()"));

		let plain_enum_page = render_type_page(&plain_enum, &mut types)
			.unwrap_or_else(|error| panic!("plain enum failed: {error}"));
		assert!(!plain_enum_page.contains("use pina::Address;"));

		let address_enum_page = render_type_page(&address_enum, &mut types)
			.unwrap_or_else(|error| panic!("address enum failed: {error}"));
		assert!(address_enum_page.contains("use pina::Address;"));
	}

	#[test]
	fn module_indexers_preludes_docs_and_enum_variants_render_expected_code() {
		use codama_nodes::AccountNode;
		use codama_nodes::EnumEmptyVariantTypeNode;
		use codama_nodes::EnumTupleVariantTypeNode;
		use codama_nodes::EnumTypeNode;
		use codama_nodes::ProgramNode;
		use codama_nodes::StructFieldTypeNode;
		use codama_nodes::StructTypeNode;
		use codama_nodes::TupleTypeNode;

		// Module indexers for accounts, types, instructions (empty + skipped), and root.
		assert_eq!(
			render::accounts::render_accounts_mod(&["vaultAccount".to_string()]),
			"pub(crate) mod r#vault_account;\n\npub use self::r#vault_account::*;"
		);
		assert_eq!(
			render::types::render_types_mod(&["feeConfig".to_string()]),
			"pub(crate) mod r#fee_config;\n\npub use self::r#fee_config::*;"
		);
		assert_eq!(
			render::instructions::render_instructions_mod(&["ping".to_string()], &[]),
			"pub(crate) mod r#ping;\n\npub use self::r#ping::*;"
		);
		assert_eq!(
			render::instructions::render_instructions_mod(
				&["ping".to_string()],
				&[("bad".to_string(), "unsupported".to_string())],
			),
			"// Skipped `bad`: unsupported\n\npub(crate) mod r#ping;\n\npub use self::r#ping::*;"
		);
		let root_mod = render::mods::render_root_mod(&ProgramNode::default(), true, true);
		assert!(root_mod.contains("pub(crate) mod types;"));
		assert!(root_mod.contains("pub mod accounts;"));
		assert!(root_mod.contains("mod programs;"));
		assert!(root_mod.contains("pub use types::*;"));
		assert!(root_mod.contains("pub use programs::*;"));

		// Account prelude with and without Address.
		let mut types = TypeIndex::default();
		let plain_account = AccountNode::new(
			"plainState",
			StructTypeNode::new(vec![StructFieldTypeNode::new(
				"count",
				NumberTypeNode::le(NumberFormat::U16),
			)]),
		);
		let planned_plain = render::accounts::plan_account(&plain_account, &mut types)
			.unwrap_or_else(|error| panic!("plain account failed: {error}"));
		let plain_account_page = render::accounts::render_planned_account(&planned_plain);
		assert!(plain_account_page.contains("#![allow(rustdoc::broken_intra_doc_links)]"));
		assert!(plain_account_page.contains("use crate::generated_types::*;"));
		assert!(!plain_account_page.contains("use pina::Address;"));

		let addr_account = AccountNode::new(
			"ownerState",
			StructTypeNode::new(vec![StructFieldTypeNode::new(
				"owner",
				PublicKeyTypeNode {},
			)]),
		);
		let planned_addr = render::accounts::plan_account(&addr_account, &mut types)
			.unwrap_or_else(|error| panic!("owner account failed: {error}"));
		let addr_account_page = render::accounts::render_planned_account(&planned_addr);
		assert!(addr_account_page.contains("#![allow(rustdoc::broken_intra_doc_links)]"));
		assert!(addr_account_page.contains("use pina::Address;"));
		assert!(addr_account_page.contains("use crate::generated_types::*;"));

		// Documented struct with LEN constant.
		let mut field_with_docs =
			StructFieldTypeNode::new("bps", NumberTypeNode::le(NumberFormat::U16));
		field_with_docs.docs = Docs::from(vec!["Basis points.".to_string()]);
		let documented_struct = DefinedTypeNode {
			name: "documentedFee".into(),
			docs: Docs::from(vec!["Fee parameters.".to_string()]),
			r#type: Box::new(StructTypeNode::new(vec![field_with_docs]).into()),
		};
		let struct_page = render_type_page(&documented_struct, &mut types)
			.unwrap_or_else(|error| panic!("documented struct failed: {error}"));
		assert!(struct_page.contains("/// Fee parameters."));
		assert!(struct_page.contains("\t/// Basis points."));
		assert!(struct_page.contains("pub const LEN: usize = 2;"));

		// Enum exercising 0-field, 1-field, and 2-field variants + MAX_LEN constant.
		let multi_enum = DefinedTypeNode {
			name: "action".into(),
			docs: Docs::from(vec!["Action selector.".to_string()]),
			r#type: Box::new(
				EnumTypeNode::new(vec![
					EnumEmptyVariantTypeNode::new("none").into(),
					EnumTupleVariantTypeNode::new(
						"single",
						TupleTypeNode::new(vec![NumberTypeNode::le(NumberFormat::U16).into()]),
					)
					.into(),
					EnumTupleVariantTypeNode::new(
						"pair",
						TupleTypeNode::new(vec![
							NumberTypeNode::le(NumberFormat::U8).into(),
							NumberTypeNode::le(NumberFormat::U16).into(),
						]),
					)
					.into(),
				])
				.into(),
			),
		};
		let enum_page = render_type_page(&multi_enum, &mut types)
			.unwrap_or_else(|error| panic!("multi enum failed: {error}"));
		assert!(enum_page.contains("/// Action selector."));
		assert!(enum_page.contains("\tNone,"));
		assert!(enum_page.contains("\tSingle(u16),"));
		assert!(enum_page.contains("\tPair {\n\t\tfield_0: u8,\n\t\tfield_1: u16,\n\t},"));
		assert!(enum_page.contains("pub const MAX_LEN: usize = 4;"));
		assert!(enum_page.contains("Self::None => {"));
		assert!(enum_page.contains("Self::Single(value) => {"));
		assert!(enum_page.contains("Self::Pair { field_0, field_1 } => {"));
		assert!(enum_page.contains("(*value).to_le_bytes()"));
		assert!(enum_page.contains("(*field_0).to_le_bytes()"));
		assert!(enum_page.contains("(*field_1).to_le_bytes()"));
	}
}

#[cfg(unix)]
#[test]
fn only_top_level_root_owned_links_are_trusted() {
	use std::os::unix::fs::symlink;

	let root = unique_temp_dir("pina-cpi-renderer-link-depth");
	fs::create_dir_all(&root).unwrap_or_else(|error| panic!("create failed: {error}"));
	let link = root.join("link");
	symlink(&root, &link).unwrap_or_else(|error| panic!("symlink failed: {error}"));
	let link_metadata =
		fs::symlink_metadata(&link).unwrap_or_else(|error| panic!("metadata failed: {error}"));
	let directory_metadata =
		fs::symlink_metadata(&root).unwrap_or_else(|error| panic!("metadata failed: {error}"));

	// Below the top level every link is untrusted, whoever owns it, so a
	// renderer running as root still rejects a project's own links.
	assert!(is_untrusted_link(&link_metadata, false));
	assert_eq!(
		is_untrusted_link(&link_metadata, true),
		!is_owned_by_root(&link_metadata)
	);
	assert!(!is_untrusted_link(&directory_metadata, true));
	assert!(!is_untrusted_link(&directory_metadata, false));
	assert!(matches!(
		validate_output_path_components(&link.join("generated")),
		Err(RenderError::UnsafeOutputPath { .. })
	));

	fs::remove_dir_all(&root).unwrap_or_else(|error| panic!("cleanup failed: {error}"));
}

#[cfg(unix)]
#[test]
fn system_aliases_below_the_filesystem_root_are_trusted() {
	let aliases = fs::read_dir("/")
		.unwrap_or_else(|error| panic!("read root failed: {error}"))
		.map(|entry| entry.unwrap_or_else(|error| panic!("root entry failed: {error}")))
		.map(|entry| entry.path())
		.filter(|path| {
			fs::symlink_metadata(path)
				.is_ok_and(|metadata| is_link_like(&metadata) && is_owned_by_root(&metadata))
				&& path.is_dir()
		})
		.collect::<Vec<_>>();

	// macOS resolves every temporary directory through `/var` or `/tmp`.
	#[cfg(target_os = "macos")]
	for expected in ["/var", "/tmp"] {
		assert!(
			aliases.iter().any(|alias| alias == Path::new(expected)),
			"{expected} should be a root-owned system alias"
		);
	}

	for alias in aliases {
		let metadata =
			fs::symlink_metadata(&alias).unwrap_or_else(|error| panic!("metadata failed: {error}"));
		assert!(!is_untrusted_link(&metadata, true));
		validate_output_path_components(&alias.join("pina-missing-directory/generated"))
			.unwrap_or_else(|error| panic!("{} should be trusted: {error}", alias.display()));
	}
}
