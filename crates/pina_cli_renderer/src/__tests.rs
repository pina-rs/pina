use std::fs;
use std::path::Path;
use std::path::PathBuf;

use super::RenderConfig;
use super::RenderMode;
use super::emit::render_files;
use super::emit::render_scaffold;
use super::read_root_node;
use super::render_root_node;

fn fixture(name: &str) -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR"))
		.parent()
		.and_then(Path::parent)
		.unwrap_or_else(|| Path::new("."))
		.join("codama/idls")
		.join(format!("{name}.json"))
}

fn config() -> RenderConfig {
	RenderConfig {
		mode: RenderMode::Create,
		scaffold: true,
		client_package: "fixture-client".to_string(),
		client_path: "../../rust/fixture".to_string(),
	}
}

fn render_fixture_files(name: &str) -> String {
	let root = read_root_node(&fixture(name)).unwrap_or_else(|error| panic!("{name}: {error}"));
	let model =
		super::model::CliModel::from_root(&root).unwrap_or_else(|error| panic!("{name}: {error}"));
	let mut files =
		render_files(&model, "fixture-client").unwrap_or_else(|error| panic!("{name}: {error}"));
	files.extend(render_scaffold(
		&model,
		"fixture-client",
		"../../rust/fixture",
	));
	files
		.iter()
		.map(|(path, contents)| format!("==== {path} ====\n{contents}"))
		.collect::<Vec<_>>()
		.join("\n")
}

#[test]
fn counter_program_cli_snapshot() {
	insta::assert_snapshot!(
		"counter_program_cli",
		render_fixture_files("counter_program")
	);
}

#[test]
fn profile_program_cli_snapshot() {
	insta::assert_snapshot!(
		"profile_program_cli",
		render_fixture_files("profile_program")
	);
}

#[test]
fn escrow_program_cli_snapshot() {
	insta::assert_snapshot!("escrow_program_cli", render_fixture_files("escrow_program"));
}

#[test]
fn todo_program_cli_snapshot() {
	insta::assert_snapshot!("todo_program_cli", render_fixture_files("todo_program"));
}

#[test]
fn custom_errors_program_cli_snapshot() {
	insta::assert_snapshot!(
		"custom_errors_program_cli",
		render_fixture_files("custom_errors_program")
	);
}

#[test]
fn optional_accounts_program_cli_snapshot() {
	insta::assert_snapshot!(
		"optional_accounts_program_cli",
		render_fixture_files("optional_accounts_program")
	);
}

#[test]
fn compact_accounts_program_cli_snapshot() {
	insta::assert_snapshot!(
		"compact_accounts_program_cli",
		render_fixture_files("compact_accounts_program")
	);
}

#[test]
fn rejects_idl_names_that_break_rust_identifiers() {
	let program_json = |name: &str, instruction: &str| {
		format!(
			concat!(
				r#"{{"kind":"rootNode","standard":"codama","version":"1.0.0","#,
				r#""program":{{"kind":"programNode","name":"{name}","#,
				r#""publicKey":"GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS","version":"0.0.0","#,
				r#""instructions":[{{"kind":"instructionNode","name":"{instruction}","accounts":[],"#,
				r#""arguments":[]}}],"accounts":[],"pdas":[]}}}}"#
			),
			name = name,
			instruction = instruction,
		)
	};
	let model_from = |json: &str| {
		let root: codama_nodes::RootNode =
			serde_json::from_str(json).unwrap_or_else(|error| panic!("parse idl: {error}"));
		super::model::CliModel::from_root(&root)
	};

	let keyword = model_from(&program_json("counter_program", "match"))
		.unwrap_err()
		.to_string();
	assert!(
		keyword.contains("Rust keyword `match`"),
		"unexpected error: {keyword}"
	);

	let leading_digit = model_from(&program_json("3proxy", "do_work"))
		.unwrap_err()
		.to_string();
	assert!(
		leading_digit.contains("invalid identifier `3proxy`"),
		"unexpected error: {leading_digit}"
	);

	let instruction_keyword = model_from(&program_json("counter_program", "self"))
		.unwrap_err()
		.to_string();
	assert!(
		instruction_keyword.contains("Rust keyword `self`"),
		"unexpected error: {instruction_keyword}"
	);

	assert!(
		model_from(&program_json("counter_program", "increment_v2")).is_ok(),
		"ordinary names must keep rendering"
	);
}

#[test]
fn rendering_without_a_scaffold_writes_and_tracks_sources_only() {
	let temp = tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir: {error}"));
	let temp_root = fs::canonicalize(temp.path())
		.unwrap_or_else(|error| panic!("canonicalize temp dir: {error}"));
	let root = temp_root.join("cli");
	let fixture_root = read_root_node(&fixture("counter_program"))
		.unwrap_or_else(|error| panic!("fixture: {error}"));
	let mut sources_only = config();
	sources_only.scaffold = false;

	render_root_node(&fixture_root, &root, &sources_only)
		.unwrap_or_else(|error| panic!("render without a scaffold: {error}"));

	let record = fs::read_to_string(root.join(".pina-generated.json"))
		.unwrap_or_else(|error| panic!("read record: {error}"));
	assert!(root.join("src/main.rs").is_file());
	assert!(!root.join("Cargo.toml").exists());
	assert!(record.contains("src/main.rs"));
	assert!(
		!record.contains("Cargo.toml"),
		"a scaffold that was never written is not tracked: {record}"
	);

	// A manifest the developer adds afterwards is theirs: an overwrite that
	// scaffolds around it neither replaces nor records it.
	fs::write(root.join("Cargo.toml"), "# consumer manifest")
		.unwrap_or_else(|error| panic!("write manifest: {error}"));
	let mut overwrite = config();
	overwrite.mode = RenderMode::Overwrite;
	for _ in 0..2 {
		render_root_node(&fixture_root, &root, &overwrite)
			.unwrap_or_else(|error| panic!("overwrite with a scaffold: {error}"));
		assert_eq!(
			fs::read_to_string(root.join("Cargo.toml"))
				.unwrap_or_else(|error| panic!("read manifest: {error}")),
			"# consumer manifest"
		);
	}
	let record = fs::read_to_string(root.join(".pina-generated.json"))
		.unwrap_or_else(|error| panic!("read record: {error}"));
	assert!(!record.contains("Cargo.toml"), "{record}");
}

#[test]
fn requests_the_client_limit_only_for_measured_instructions()
-> Result<(), Box<dyn std::error::Error>> {
	let command_for = |plugins: &str| -> Result<String, Box<dyn std::error::Error>> {
		let json = format!(
			concat!(
				r#"{{"kind":"rootNode","standard":"codama","version":"1.0.0","#,
				r#""program":{{"kind":"programNode","name":"counterProgram","#,
				r#""publicKey":"GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS","version":"0.0.0","#,
				r#""instructions":[{{"kind":"instructionNode","name":"makeOffer","accounts":[],"#,
				r#""arguments":[],"plugins":[{plugins}]}}],"accounts":[],"pdas":[]}}}}"#
			),
			plugins = plugins,
		);
		let root: codama_nodes::RootNode = serde_json::from_str(&json)?;
		let model = super::model::CliModel::from_root(&root)?;
		let mut files = render_files(&model, "fixture-client")?;

		Ok(files
			.remove("src/commands/make_offer.rs")
			.ok_or("the instruction renders a command")?)
	};

	let measured = command_for(
		r#"{"kind":"pluginNode","name":"pinaComputeUnits","payload":{"measured":379,"limit":800}}"#,
	)?;
	assert!(
		measured.contains(
			"context.send(accounts.instruction(data), \
			 Some(fixture_client::instructions::MAKE_OFFER_COMPUTE_UNIT_LIMIT))"
		),
		"{measured}"
	);

	let unmeasured = command_for(r#"{"kind":"pluginNode","name":"anchor"}"#)?;
	assert!(
		unmeasured.contains("context.send(accounts.instruction(data), None)"),
		"{unmeasured}"
	);

	Ok(())
}

#[test]
fn render_root_node_enforces_modes_and_safety() {
	let temp = tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir: {error}"));
	let temp_root = fs::canonicalize(temp.path())
		.unwrap_or_else(|error| panic!("canonicalize temp dir: {error}"));
	let root = temp_root.join("cli");
	let fixture_root = || {
		read_root_node(&fixture("counter_program"))
			.unwrap_or_else(|error| panic!("fixture: {error}"))
	};
	render_root_node(&fixture_root(), &root, &config())
		.unwrap_or_else(|error| panic!("create mode renders: {error}"));
	assert!(root.join("src/main.rs").is_file());
	assert!(root.join("Cargo.toml").is_file());
	assert!(
		root.join(super::MARKER_FILE).is_file(),
		"created crates carry the regeneration marker"
	);

	// An existing tree without the marker was not generated by this renderer,
	// so update mode must refuse it instead of clobbering user edits.
	let foreign = temp_root.join("foreign");
	fs::create_dir_all(&foreign).unwrap_or_else(|error| panic!("mkdir: {error}"));
	fs::write(foreign.join("notes.txt"), "hand-written")
		.unwrap_or_else(|error| panic!("write: {error}"));
	let mut update = config();
	update.mode = RenderMode::Update;
	let update = update;
	assert!(
		render_root_node(&fixture_root(), &foreign, &update).is_err(),
		"update mode must refuse trees without the marker"
	);
	assert!(
		foreign.join("notes.txt").is_file(),
		"refused destinations are left untouched"
	);

	let mut overwrite_foreign = config();
	overwrite_foreign.mode = RenderMode::Overwrite;
	let refusal = render_root_node(&fixture_root(), &foreign, &overwrite_foreign)
		.expect_err("overwrite must refuse an untracked nonempty destination");
	assert!(
		matches!(refusal, super::RenderError::InvalidGenerationState { .. }),
		"the refusal names the remedy: {refusal}"
	);
	assert!(foreign.join("notes.txt").is_file());

	let mut update_generated = config();
	update_generated.mode = RenderMode::Update;
	fs::write(root.join("Cargo.toml"), "# custom manifest")
		.unwrap_or_else(|error| panic!("write manifest: {error}"));
	render_root_node(&fixture_root(), &root, &update_generated)
		.unwrap_or_else(|error| panic!("update mode preserves the manifest: {error}"));
	assert_eq!(
		fs::read_to_string(root.join("Cargo.toml"))
			.unwrap_or_else(|error| panic!("read manifest: {error}")),
		"# custom manifest"
	);

	let mut create_over_existing = config();
	create_over_existing.mode = RenderMode::Create;
	assert!(
		render_root_node(&fixture_root(), &root, &create_over_existing).is_err(),
		"create mode must reject a nonempty destination"
	);

	fs::write(root.join("keep.txt"), "keep")
		.unwrap_or_else(|error| panic!("write keep file: {error}"));
	let mut overwrite = config();
	overwrite.mode = RenderMode::Overwrite;
	render_root_node(&fixture_root(), &root, &overwrite)
		.unwrap_or_else(|error| panic!("overwrite mode replaces the crate: {error}"));
	assert_ne!(
		fs::read_to_string(root.join("Cargo.toml"))
			.unwrap_or_else(|error| panic!("read manifest: {error}")),
		"# custom manifest",
		"the scaffold stays tracked through an update, so overwrite regenerates it"
	);
	assert!(root.join(super::MARKER_FILE).is_file());
	assert!(
		root.join("keep.txt").is_file(),
		"untracked files survive the manifest-bounded overwrite"
	);
}

#[cfg(unix)]
#[test]
fn tracked_overwrite_still_refuses_repository_trees() {
	use std::os::unix::fs::symlink;

	let temp = tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp: {error}"));
	let temp_root = fs::canonicalize(temp.path())
		.unwrap_or_else(|error| panic!("canonicalize temp dir: {error}"));
	let root = read_root_node(&fixture("counter_program"))
		.unwrap_or_else(|error| panic!("fixture: {error}"));

	// A tracked tree that contains a repository is refused even though
	// deletion is manifest-bounded.
	let git_tree = temp_root.join("git-tree");
	fs::create_dir_all(git_tree.join(".git")).unwrap_or_else(|error| panic!("mkdir: {error}"));
	super::generation_manifest::write(
		&git_tree,
		&std::collections::BTreeSet::from([std::path::PathBuf::from("src/main.rs")]),
	)
	.unwrap_or_else(|error| panic!("manifest write: {error}"));

	let mut overwrite = config();
	overwrite.mode = RenderMode::Overwrite;
	let refusal = render_root_node(&root, &git_tree, &overwrite)
		.expect_err("overwrite must refuse a repository tree");
	assert!(
		matches!(refusal, super::RenderError::UnsafeOutputPath { .. }),
		"the guards still apply to tracked trees: {refusal}"
	);
	assert!(git_tree.join(".git").is_dir());
}

#[cfg(unix)]
#[test]
fn overwrite_rejects_a_symlinked_destination_ancestor() {
	use std::os::unix::fs::symlink;

	let temp = tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir: {error}"));
	let temp_root = fs::canonicalize(temp.path())
		.unwrap_or_else(|error| panic!("canonicalize temp dir: {error}"));
	let real = temp_root.join("real");
	let link = temp_root.join("link");
	let external_crate = real.join("generated");
	let sentinel = external_crate.join("sentinel.txt");
	fs::create_dir_all(&external_crate).unwrap_or_else(|error| panic!("mkdir: {error}"));
	fs::write(&sentinel, "preserve").unwrap_or_else(|error| panic!("write: {error}"));
	symlink(&real, &link).unwrap_or_else(|error| panic!("symlink: {error}"));

	let root = read_root_node(&fixture("counter_program"))
		.unwrap_or_else(|error| panic!("fixture: {error}"));
	let mut overwrite = config();
	overwrite.mode = RenderMode::Overwrite;

	assert!(matches!(
		render_root_node(&root, &link.join("generated"), &overwrite),
		Err(super::RenderError::UnsafeOutputPath { .. })
	));
	assert!(sentinel.is_file());

	let blocked = temp_root.join("blocked");
	fs::write(&blocked, "not a directory").unwrap_or_else(|error| panic!("write: {error}"));
	assert!(render_root_node(&root, &blocked.join("generated"), &overwrite).is_err());
}

#[test]
fn scaffold_requires_client_configuration() {
	let temp = tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir: {error}"));
	let root = read_root_node(&fixture("counter_program"))
		.unwrap_or_else(|error| panic!("fixture: {error}"));

	let mut missing_path = config();
	missing_path.client_path = String::default();
	assert!(matches!(
		render_root_node(&root, &temp.path().join("a"), &missing_path),
		Err(super::RenderError::MissingClientConfig)
	));

	let mut missing_package = config();
	missing_package.client_package = String::default();
	assert!(matches!(
		render_root_node(&root, &temp.path().join("b"), &missing_package),
		Err(super::RenderError::MissingClientConfig)
	));
}

#[cfg(unix)]
#[test]
fn only_top_level_root_owned_links_are_trusted() {
	use std::os::unix::fs::symlink;

	let temp = tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir: {error}"));
	let root = fs::canonicalize(temp.path())
		.unwrap_or_else(|error| panic!("canonicalize temp dir: {error}"));
	let link = root.join("link");
	symlink(&root, &link).unwrap_or_else(|error| panic!("symlink failed: {error}"));
	let link_metadata =
		fs::symlink_metadata(&link).unwrap_or_else(|error| panic!("metadata failed: {error}"));
	let directory_metadata =
		fs::symlink_metadata(&root).unwrap_or_else(|error| panic!("metadata failed: {error}"));

	// Below the top level every link is untrusted, whoever owns it, so a
	// renderer running as root still rejects a project's own links.
	assert!(super::is_untrusted_link(&link_metadata, false));
	assert_eq!(
		super::is_untrusted_link(&link_metadata, true),
		!super::is_owned_by_root(&link_metadata)
	);
	assert!(!super::is_untrusted_link(&directory_metadata, true));
	assert!(!super::is_untrusted_link(&directory_metadata, false));
	assert!(matches!(
		super::validate_output_path_components(&link.join("generated")),
		Err(super::RenderError::UnsafeOutputPath { .. })
	));
}

#[cfg(unix)]
#[test]
fn system_aliases_below_the_filesystem_root_are_trusted() {
	let aliases = fs::read_dir("/")
		.unwrap_or_else(|error| panic!("read root failed: {error}"))
		.map(|entry| entry.unwrap_or_else(|error| panic!("root entry failed: {error}")))
		.map(|entry| entry.path())
		.filter(|path| {
			fs::symlink_metadata(path).is_ok_and(|metadata| {
				super::is_link_like(&metadata) && super::is_owned_by_root(&metadata)
			}) && path.is_dir()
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
		assert!(!super::is_untrusted_link(&metadata, true));
		super::validate_output_path_components(&alias.join("pina-missing-directory/generated"))
			.unwrap_or_else(|error| panic!("{} should be trusted: {error}", alias.display()));
	}
}

#[test]
fn renders_compact_instruction_cli_command() {
	let temp = tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir: {error}"));
	let mut root = read_root_node(&fixture("counter_program"))
		.unwrap_or_else(|error| panic!("fixture: {error}"));
	let mut disc_arg = codama_nodes::InstructionArgumentNode::new(
		"discriminator",
		codama_nodes::NumberTypeNode::le(codama_nodes::NumberFormat::U8),
	);
	disc_arg.default_value = Box::new(Some(codama_nodes::NumberValueNode::new(1u8).into()));
	disc_arg.default_value_strategy = Some(codama_nodes::DefaultValueStrategy::Omitted);

	root.program.instructions = vec![codama_nodes::InstructionNode {
		name: "verifyPayload".into(),
		accounts: vec![],
		arguments: vec![
			disc_arg,
			codama_nodes::InstructionArgumentNode::new(
				"nonce",
				codama_nodes::NumberTypeNode::le(codama_nodes::NumberFormat::U64),
			),
			codama_nodes::InstructionArgumentNode::new(
				"flag",
				codama_nodes::BooleanTypeNode::default(),
			),
			codama_nodes::InstructionArgumentNode::new(
				"digest",
				codama_nodes::ArrayTypeNode::fixed(
					codama_nodes::NumberTypeNode::le(codama_nodes::NumberFormat::U8),
					32,
				),
			),
			codama_nodes::InstructionArgumentNode::new(
				"author",
				codama_nodes::PublicKeyTypeNode::new(),
			),
			codama_nodes::InstructionArgumentNode::new(
				"memo",
				codama_nodes::PreOffsetTypeNode::new(
					codama_nodes::SizePrefixTypeNode::new(
						codama_nodes::StringTypeNode::utf8(),
						codama_nodes::NumberTypeNode::le(codama_nodes::NumberFormat::U8),
					),
					codama_nodes::PreOffsetStrategy::Relative,
					0,
				),
			),
			codama_nodes::InstructionArgumentNode::new(
				"signature",
				codama_nodes::PostOffsetTypeNode::new(
					codama_nodes::ArrayTypeNode::prefixed(
						codama_nodes::NumberTypeNode::le(codama_nodes::NumberFormat::U8),
						codama_nodes::NumberTypeNode::le(codama_nodes::NumberFormat::U16),
					),
					codama_nodes::PostOffsetStrategy::Relative,
					0,
				),
			),
		],
		..codama_nodes::InstructionNode::default()
	}];

	let output = temp.path().join("compact_ix_cli");
	render_root_node(&root, &output, &config())
		.unwrap_or_else(|error| panic!("compact ix cli render failed: {error}"));

	let cmd_rs = fs::read_to_string(output.join("src/commands/verify_payload.rs"))
		.unwrap_or_else(|error| panic!("read verify_payload.rs: {error}"));
	assert!(cmd_rs.contains("VerifyPayloadInstructionPatch"));
	assert!(cmd_rs.contains(".nonce(args.nonce)"));
	assert!(cmd_rs.contains(".flag(args.flag)"));
	assert!(cmd_rs.contains(".digest(digest)"));
	assert!(cmd_rs.contains(".author(author)"));
	assert!(cmd_rs.contains(".memo(&args.memo)"));
	assert!(cmd_rs.contains(".replace_signature(&signature)"));
	assert!(cmd_rs.contains("VerifyPayloadInstructionData::new(patch)"));

	let mut reject_cases: Vec<(&str, codama_nodes::TypeNode, &str)> = vec![
		(
			"non-string non-bytes size prefix",
			codama_nodes::SizePrefixTypeNode::new(
				codama_nodes::NumberTypeNode::le(codama_nodes::NumberFormat::U32),
				codama_nodes::NumberTypeNode::le(codama_nodes::NumberFormat::U8),
			)
			.into(),
			"only UTF-8 size-prefixed strings or bytes",
		),
		(
			"unsupported array item type",
			codama_nodes::ArrayTypeNode::prefixed(
				codama_nodes::BytesTypeNode::new(),
				codama_nodes::NumberTypeNode::le(codama_nodes::NumberFormat::U8),
			)
			.into(),
			"type `bytesTypeNode` is not supported",
		),
		(
			"unsupported float array item",
			codama_nodes::ArrayTypeNode::prefixed(
				codama_nodes::NumberTypeNode::le(codama_nodes::NumberFormat::F32),
				codama_nodes::NumberTypeNode::le(codama_nodes::NumberFormat::U8),
			)
			.into(),
			"number format `F32` is not supported",
		),
		(
			"big-endian u8 array item",
			codama_nodes::ArrayTypeNode::prefixed(
				codama_nodes::NumberTypeNode::be(codama_nodes::NumberFormat::U8),
				codama_nodes::NumberTypeNode::le(codama_nodes::NumberFormat::U8),
			)
			.into(),
			"only little-endian numbers",
		),
		(
			"remainder u8 array count",
			codama_nodes::ArrayTypeNode::remainder(codama_nodes::NumberTypeNode::le(
				codama_nodes::NumberFormat::U8,
			))
			.into(),
			"a bounded item count",
		),
		(
			"remainder non-u8 array count",
			codama_nodes::ArrayTypeNode::remainder(codama_nodes::NumberTypeNode::le(
				codama_nodes::NumberFormat::U16,
			))
			.into(),
			"a bounded item count",
		),
	];

	for (label, ty, expected) in reject_cases.drain(..) {
		let mut bad_root = read_root_node(&fixture("counter_program"))
			.unwrap_or_else(|error| panic!("fixture: {error}"));
		bad_root.program.instructions = vec![codama_nodes::InstructionNode {
			name: "bad".into(),
			accounts: vec![],
			arguments: vec![codama_nodes::InstructionArgumentNode::new("field", ty)],
			..codama_nodes::InstructionNode::default()
		}];
		let err = render_root_node(
			&bad_root,
			&temp.path().join(label.replace(' ', "_")),
			&config(),
		)
		.expect_err(&format!("{label} must be rejected"));
		assert!(
			err.to_string().contains(expected),
			"{label}: expected `{expected}`, got `{err}`"
		);
	}
}

#[test]
fn renders_defined_types_enums_structs_options_and_arrays() -> Result<(), Box<dyn std::error::Error>>
{
	use codama_nodes::AccountNode;
	use codama_nodes::ArrayTypeNode;
	use codama_nodes::BooleanTypeNode;
	use codama_nodes::BytesTypeNode;
	use codama_nodes::DefinedTypeLinkNode;
	use codama_nodes::DefinedTypeNode;
	use codama_nodes::EnumEmptyVariantTypeNode;
	use codama_nodes::EnumStructVariantTypeNode;
	use codama_nodes::EnumTypeNode;
	use codama_nodes::FixedSizeTypeNode;
	use codama_nodes::InstructionArgumentNode;
	use codama_nodes::InstructionNode;
	use codama_nodes::NumberFormat;
	use codama_nodes::NumberTypeNode;
	use codama_nodes::OptionTypeNode;
	use codama_nodes::PreOffsetStrategy;
	use codama_nodes::PreOffsetTypeNode;
	use codama_nodes::PublicKeyTypeNode;
	use codama_nodes::SizePrefixTypeNode;
	use codama_nodes::StringTypeNode;
	use codama_nodes::StructFieldTypeNode;
	use codama_nodes::StructTypeNode;
	use codama_nodes::TypeNode;

	let mut root = read_root_node(&fixture("counter_program"))?;
	let fee_tier_enum = EnumTypeNode {
		size: NumberTypeNode::le(NumberFormat::U8).into(),
		variants: vec![
			EnumEmptyVariantTypeNode::new("standard").into(),
			EnumEmptyVariantTypeNode {
				discriminator: Some(1),
				..EnumEmptyVariantTypeNode::new("vipTier")
			}
			.into(),
		],
	};
	let fixed_string: TypeNode = FixedSizeTypeNode::<TypeNode>::new(
		SizePrefixTypeNode::<TypeNode>::new(
			StringTypeNode::utf8(),
			NumberTypeNode::le(NumberFormat::U8),
		),
		17,
	)
	.into();
	let fixed_byte_vec: TypeNode = FixedSizeTypeNode::<TypeNode>::new(
		SizePrefixTypeNode::<TypeNode>::new(
			BytesTypeNode::new(),
			NumberTypeNode::le(NumberFormat::U16),
		),
		10,
	)
	.into();
	let fixed_bytes: TypeNode = FixedSizeTypeNode::<TypeNode>::new(BytesTypeNode::new(), 4).into();
	let fee_tier_link: TypeNode = DefinedTypeLinkNode::new("feeTier").into();
	let fixed_fee_tier: TypeNode =
		FixedSizeTypeNode::<TypeNode>::new(fee_tier_link.clone(), 1).into();
	let fee_config_link: TypeNode = DefinedTypeLinkNode::new("feeConfig").into();
	let fixed_fee_config: TypeNode =
		FixedSizeTypeNode::<TypeNode>::new(fee_config_link.clone(), 120).into();
	let opt_u8: TypeNode = OptionTypeNode {
		fixed: Some(true),
		item: Box::new(NumberTypeNode::le(NumberFormat::U8).into()),
		prefix: NumberTypeNode::le(NumberFormat::U8).into(),
	}
	.into();
	let opt_u64: TypeNode = OptionTypeNode {
		fixed: Some(true),
		item: Box::new(NumberTypeNode::le(NumberFormat::U64).into()),
		prefix: NumberTypeNode::le(NumberFormat::U8).into(),
	}
	.into();
	let opt_string: TypeNode = OptionTypeNode {
		fixed: Some(true),
		item: Box::new(
			FixedSizeTypeNode::<TypeNode>::new(
				SizePrefixTypeNode::<TypeNode>::new(
					StringTypeNode::utf8(),
					NumberTypeNode::le(NumberFormat::U8),
				),
				17,
			)
			.into(),
		),
		prefix: NumberTypeNode::le(NumberFormat::U8).into(),
	}
	.into();
	let wide_opt_u16: TypeNode = OptionTypeNode {
		fixed: Some(true),
		item: Box::new(NumberTypeNode::le(NumberFormat::U16).into()),
		prefix: NumberTypeNode::le(NumberFormat::U16).into(),
	}
	.into();
	let opt_fee: TypeNode = OptionTypeNode {
		fixed: Some(true),
		item: Box::new(fixed_fee_config.clone()),
		prefix: NumberTypeNode::le(NumberFormat::U8).into(),
	}
	.into();

	let fee_config_struct = StructTypeNode::new(vec![
		StructFieldTypeNode::new("version", NumberTypeNode::le(NumberFormat::U8)),
		StructFieldTypeNode::new("bps", NumberTypeNode::le(NumberFormat::U16)),
		StructFieldTypeNode::new("active", BooleanTypeNode::default()),
		StructFieldTypeNode::new("authority", PublicKeyTypeNode::new()),
		StructFieldTypeNode::new("tag", fixed_bytes.clone()),
		StructFieldTypeNode::new("label", fixed_string),
		StructFieldTypeNode::new("blob", fixed_byte_vec),
		StructFieldTypeNode::new("tier", fixed_fee_tier.clone()),
		StructFieldTypeNode::new("smallOpt", opt_u8.clone()),
		StructFieldTypeNode::new("bigOpt", opt_u64.clone()),
		StructFieldTypeNode::new("wideOpt", wide_opt_u16.clone()),
		StructFieldTypeNode::new("noteOpt", opt_string),
		StructFieldTypeNode::new(
			"scores",
			ArrayTypeNode::fixed(NumberTypeNode::le(NumberFormat::U64), 2),
		),
		StructFieldTypeNode::new(
			"rawFlags",
			ArrayTypeNode::fixed(NumberTypeNode::le(NumberFormat::U8), 2),
		),
		StructFieldTypeNode::new(
			"recentTiers",
			FixedSizeTypeNode::<TypeNode>::new(
				ArrayTypeNode::prefixed(
					fixed_fee_tier.clone(),
					NumberTypeNode::le(NumberFormat::U16),
				),
				6,
			),
		),
	]);
	let market_policy_struct = StructTypeNode::new(vec![
		StructFieldTypeNode::new("primary", fee_config_link.clone()),
		StructFieldTypeNode::new("backup", opt_fee.clone()),
		StructFieldTypeNode::new("slots", ArrayTypeNode::fixed(fixed_fee_config.clone(), 2)),
	]);
	let account_only_struct = StructTypeNode::new(vec![StructFieldTypeNode::new(
		"code",
		NumberTypeNode::le(NumberFormat::U8),
	)]);
	let ix_only_struct = StructTypeNode::new(vec![StructFieldTypeNode::new(
		"delta",
		NumberTypeNode::le(NumberFormat::I16),
	)]);

	root.program.defined_types = vec![
		DefinedTypeNode::new("feeTier", fee_tier_enum),
		DefinedTypeNode::new("feeConfig", fee_config_struct),
		DefinedTypeNode::new("marketPolicy", market_policy_struct),
		DefinedTypeNode::new("feeAlias", DefinedTypeLinkNode::new("feeConfig")),
		DefinedTypeNode::new("accountOnlyMeta", account_only_struct),
		DefinedTypeNode::new("ixOnlyParams", ix_only_struct),
	];

	let policy_link: TypeNode = DefinedTypeLinkNode::new("marketPolicy").into();
	let alias_link: TypeNode = DefinedTypeLinkNode::new("feeAlias").into();
	let ix_only_link: TypeNode = DefinedTypeLinkNode::new("ixOnlyParams").into();
	let account_only_link: TypeNode = DefinedTypeLinkNode::new("accountOnlyMeta").into();

	root.program.instructions = vec![
		InstructionNode {
			name: "configureFixed".into(),
			accounts: vec![],
			arguments: vec![
				InstructionArgumentNode::new("tier", fee_tier_link.clone()),
				InstructionArgumentNode::new("policy", policy_link.clone()),
				InstructionArgumentNode::new("aliasFee", alias_link.clone()),
				InstructionArgumentNode::new("extra", ix_only_link),
				InstructionArgumentNode::new("optFee", opt_fee.clone()),
				InstructionArgumentNode::new("optU8", opt_u8.clone()),
				InstructionArgumentNode::new("wideOpt", wide_opt_u16.clone()),
				InstructionArgumentNode::new(
					"optFlag",
					OptionTypeNode {
						fixed: Some(true),
						item: Box::new(BooleanTypeNode::default().into()),
						prefix: NumberTypeNode::le(NumberFormat::U8).into(),
					},
				),
				InstructionArgumentNode::new(
					"optNested",
					OptionTypeNode {
						fixed: Some(true),
						item: Box::new(
							OptionTypeNode {
								fixed: Some(true),
								item: Box::new(NumberTypeNode::le(NumberFormat::U16).into()),
								prefix: NumberTypeNode::le(NumberFormat::U8).into(),
							}
							.into(),
						),
						prefix: NumberTypeNode::le(NumberFormat::U8).into(),
					},
				),
				InstructionArgumentNode::new(
					"pair",
					ArrayTypeNode::fixed(fixed_fee_tier.clone(), 2),
				),
				InstructionArgumentNode::new(
					"history",
					FixedSizeTypeNode::<TypeNode>::new(
						ArrayTypeNode::prefixed(
							fixed_fee_config.clone(),
							NumberTypeNode::le(NumberFormat::U16),
						),
						242,
					),
				),
				InstructionArgumentNode::new(
					"payload",
					FixedSizeTypeNode::<TypeNode>::new(
						SizePrefixTypeNode::<TypeNode>::new(
							BytesTypeNode::new(),
							NumberTypeNode::le(NumberFormat::U8),
						),
						9,
					),
				),
			],
			..InstructionNode::default()
		},
		InstructionNode {
			name: "configureCompact".into(),
			accounts: vec![],
			arguments: vec![
				InstructionArgumentNode::new("tier", fixed_fee_tier.clone()),
				InstructionArgumentNode::new("policy", policy_link.clone()),
				InstructionArgumentNode::new("optFee", opt_fee.clone()),
				InstructionArgumentNode::new("wideOpt", wide_opt_u16),
				InstructionArgumentNode::new(
					"optMemo",
					OptionTypeNode {
						fixed: None,
						item: Box::new(
							SizePrefixTypeNode::<TypeNode>::new(
								StringTypeNode::utf8(),
								NumberTypeNode::le(NumberFormat::U8),
							)
							.into(),
						),
						prefix: NumberTypeNode::le(NumberFormat::U8).into(),
					},
				),
				InstructionArgumentNode::new(
					"optBlob",
					OptionTypeNode {
						fixed: None,
						item: Box::new(
							SizePrefixTypeNode::<TypeNode>::new(
								BytesTypeNode::new(),
								NumberTypeNode::le(NumberFormat::U16),
							)
							.into(),
						),
						prefix: NumberTypeNode::le(NumberFormat::U8).into(),
					},
				),
				InstructionArgumentNode::new(
					"optEntries",
					OptionTypeNode {
						fixed: None,
						item: Box::new(
							ArrayTypeNode::prefixed(
								fixed_fee_config.clone(),
								NumberTypeNode::le(NumberFormat::U16),
							)
							.into(),
						),
						prefix: NumberTypeNode::le(NumberFormat::U8).into(),
					},
				),
				InstructionArgumentNode::new("context", fixed_fee_tier.clone()),
				InstructionArgumentNode::new(
					"pair",
					ArrayTypeNode::fixed(fixed_fee_tier.clone(), 2),
				),
				InstructionArgumentNode::new(
					"weights",
					ArrayTypeNode::fixed(NumberTypeNode::le(NumberFormat::U16), 2),
				),
				InstructionArgumentNode::new(
					"matrix",
					ArrayTypeNode::fixed(
						ArrayTypeNode::fixed(NumberTypeNode::le(NumberFormat::U16), 2),
						2,
					),
				),
				InstructionArgumentNode::new(
					"optPair",
					ArrayTypeNode::fixed(
						OptionTypeNode {
							fixed: Some(true),
							item: Box::new(NumberTypeNode::le(NumberFormat::U16).into()),
							prefix: NumberTypeNode::le(NumberFormat::U8).into(),
						},
						2,
					),
				),
				InstructionArgumentNode::new(
					"optArr",
					OptionTypeNode {
						fixed: Some(true),
						item: Box::new(
							ArrayTypeNode::fixed(NumberTypeNode::le(NumberFormat::U16), 2).into(),
						),
						prefix: NumberTypeNode::le(NumberFormat::U8).into(),
					},
				),
				InstructionArgumentNode::new(
					"optOpt",
					OptionTypeNode {
						fixed: Some(true),
						item: Box::new(
							OptionTypeNode {
								fixed: Some(true),
								item: Box::new(NumberTypeNode::le(NumberFormat::U16).into()),
								prefix: NumberTypeNode::le(NumberFormat::U8).into(),
							}
							.into(),
						),
						prefix: NumberTypeNode::le(NumberFormat::U8).into(),
					},
				),
				InstructionArgumentNode::new(
					"entries",
					ArrayTypeNode::prefixed(
						fixed_fee_config.clone(),
						NumberTypeNode::le(NumberFormat::U16),
					),
				),
			],
			..InstructionNode::default()
		},
		InstructionNode {
			name: "setOptionalMemo".into(),
			accounts: vec![],
			arguments: vec![InstructionArgumentNode::new(
				"memo",
				OptionTypeNode {
					fixed: None,
					item: Box::new(
						SizePrefixTypeNode::<TypeNode>::new(
							StringTypeNode::utf8(),
							NumberTypeNode::le(NumberFormat::U8),
						)
						.into(),
					),
					prefix: NumberTypeNode::le(NumberFormat::U8).into(),
				},
			)],
			..InstructionNode::default()
		},
		InstructionNode {
			name: "setFixedOptStr".into(),
			accounts: vec![],
			arguments: vec![InstructionArgumentNode::new(
				"memo",
				OptionTypeNode {
					fixed: Some(true),
					item: Box::new(
						SizePrefixTypeNode::<TypeNode>::new(
							StringTypeNode::utf8(),
							NumberTypeNode::le(NumberFormat::U8),
						)
						.into(),
					),
					prefix: NumberTypeNode::le(NumberFormat::U8).into(),
				},
			)],
			..InstructionNode::default()
		},
	];

	root.program.accounts = vec![
		AccountNode::new(
			"fixedBook",
			StructTypeNode::new(vec![
				StructFieldTypeNode::new("tier", fee_tier_link.clone()),
				StructFieldTypeNode::new("policy", policy_link.clone()),
				StructFieldTypeNode::new("aliasFee", alias_link),
				StructFieldTypeNode::new("meta", account_only_link),
				StructFieldTypeNode::new("smallOpt", opt_u8),
				StructFieldTypeNode::new("optFee", opt_fee.clone()),
				StructFieldTypeNode::new(
					"slots",
					ArrayTypeNode::fixed(fixed_fee_config.clone(), 2),
				),
			]),
		),
		AccountNode::new(
			"compactBook",
			StructTypeNode::new(vec![
				StructFieldTypeNode::new("tier", fee_tier_link),
				StructFieldTypeNode::new("policy", policy_link),
				StructFieldTypeNode::new(
					"digest",
					FixedSizeTypeNode::<TypeNode>::new(BytesTypeNode::new(), 4),
				),
				StructFieldTypeNode::new("optFee", opt_fee),
				StructFieldTypeNode::new(
					"optNonFixedFee",
					OptionTypeNode {
						fixed: None,
						item: Box::new(fixed_fee_config.clone()),
						prefix: NumberTypeNode::le(NumberFormat::U8).into(),
					},
				),
				StructFieldTypeNode::new(
					"optPreNote",
					OptionTypeNode {
						fixed: None,
						item: Box::new(
							PreOffsetTypeNode::new(
								TypeNode::from(SizePrefixTypeNode::<TypeNode>::new(
									StringTypeNode::utf8(),
									NumberTypeNode::le(NumberFormat::U8),
								)),
								PreOffsetStrategy::Relative,
								0,
							)
							.into(),
						),
						prefix: NumberTypeNode::le(NumberFormat::U8).into(),
					},
				),
				StructFieldTypeNode::new(
					"optBytes",
					OptionTypeNode {
						fixed: None,
						item: Box::new(
							SizePrefixTypeNode::<TypeNode>::new(
								BytesTypeNode::new(),
								NumberTypeNode::le(NumberFormat::U16),
							)
							.into(),
						),
						prefix: NumberTypeNode::le(NumberFormat::U8).into(),
					},
				),
				StructFieldTypeNode::new(
					"fixedSlots",
					ArrayTypeNode::fixed(fixed_fee_tier.clone(), 2),
				),
				StructFieldTypeNode::new(
					"fixedHeaderVec",
					FixedSizeTypeNode::<TypeNode>::new(
						ArrayTypeNode::prefixed(
							fixed_fee_tier,
							NumberTypeNode::le(NumberFormat::U16),
						),
						6,
					),
				),
				StructFieldTypeNode::new(
					"dynamicEntries",
					ArrayTypeNode::prefixed(
						fixed_fee_config,
						NumberTypeNode::le(NumberFormat::U16),
					),
				),
			]),
		),
	];

	let model = super::model::CliModel::from_root(&root)?;
	assert!(model.needs_types_module());
	assert_eq!(model.defined_types.len(), 5);
	assert!(
		model
			.instructions
			.iter()
			.find(|ix| ix.snake == "set_optional_memo")
			.is_some_and(|ix| ix.compact)
	);
	assert!(
		model
			.instructions
			.iter()
			.find(|ix| ix.snake == "set_fixed_opt_str")
			.is_some_and(|ix| !ix.compact)
	);
	let files = render_files(&model, "fixture-client")?;

	let main_rs = files.get("src/main.rs").ok_or("missing main.rs")?;
	assert!(main_rs.contains("mod types;"));

	let types_rs = files.get("src/types.rs").ok_or("missing types.rs")?;
	assert!(!types_rs.contains("#![allow(dead_code)]"));
	assert!(types_rs.contains("pub(crate) fn json_u128("));
	assert!(types_rs.contains("pub(crate) fn json_i128("));
	assert!(types_rs.contains("pub(crate) fn parse_defined_str_fee_tier("));
	assert!(
		types_rs.contains("\"standard\" | \"0\" => Ok(fixture_client::types::FeeTier::Standard)")
	);
	assert!(types_rs.contains("\"vip_tier\" | \"vip-tier\" | \"viptier\" | \"1\""));
	assert!(types_rs.contains(
		"pub(crate) fn parse_defined_str_fee_config(flag: &str, raw: &str) -> Result<fixture_client::types::FeeConfig, CliError>"
	));
	assert!(types_rs.contains("&[\"version\", \"bps\", \"active\", \"authority\", \"tag\", \"label\", \"blob\", \"tier\", \"small_opt\", \"smallOpt\","));
	assert!(types_rs.contains("crate::types::json_u8("));
	assert!(types_rs.contains("let flag_bps = format!(\"{flag}.bps\");"));
	assert!(types_rs.contains("let flag_bps = flag_bps.as_str();"));
	assert!(
		types_rs
			.contains("bps: crate::types::json_u16(flag_bps, json_field(map, \"bps\", \"bps\"))?,")
	);
	assert!(types_rs.contains("crate::types::json_bool("));
	assert!(types_rs.contains("crate::types::json_pubkey("));
	assert!(types_rs.contains("crate::types::json_fixed_bytes::<4>("));
	assert!(types_rs.contains(
		"let mut field: fixture_client::types::__pina::PodString<16, 1> = Default::default();"
	));
	assert!(types_rs.contains(
		"let mut field: fixture_client::types::__pina::PodVec<u8, 8, 2> = Default::default();"
	));
	assert!(types_rs.contains(
		"let mut field: fixture_client::types::__pina::PodOption<<u16 as fixture_client::types::__pina::ZcField>::Pod, 2> = Default::default();"
	));
	assert!(types_rs.contains(
		"let mut field: fixture_client::types::__pina::PodVec<fixture_client::types::FeeTier, 4, 2> = Default::default();"
	));
	assert!(types_rs.contains("crate::types::parse_defined_json_fee_tier("));
	assert!(types_rs.contains("crate::types::parse_defined_json_fee_config("));
	assert!(types_rs.contains("match json_field(map, \"small_opt\", \"smallOpt\")"));
	assert!(types_rs.contains("expected 2 items"));
	assert!(types_rs.contains("field.try_set_from_slice(&parsed)"));
	assert!(types_rs.contains("pub(crate) fn defined_fee_config_json("));
	assert!(types_rs.contains("serde_json::json!({"));
	assert!(types_rs.contains("\"version\": value.version,"));
	assert!(types_rs.contains("\"bps\": value.bps.get(),"));
	assert!(types_rs.contains("\"active\": value.active.get(),"));
	assert!(types_rs.contains("\"authority\": value.authority.to_string(),"));
	assert!(types_rs.contains(
		"\"tag\": value.tag.iter().map(|byte| format!(\"{byte:02x}\")).collect::<String>(),"
	));
	assert!(types_rs.contains("\"label\": value.label.as_str(),"));
	assert!(types_rs.contains("\"blob\": value.blob.to_vec(),"));
	assert!(types_rs.contains("\"tier\": value.tier.to_string(),"));
	assert!(types_rs.contains("\"big_opt\": value.big_opt.get().map(|value| value.get()),"));
	assert!(
		types_rs.contains("\"note_opt\": value.note_opt.get_ref().map(|value| value.as_str()),")
	);
	assert!(
		types_rs.contains(
			"\"scores\": value.scores.iter().map(|value| value.get()).collect::<Vec<_>>(),"
		)
	);
	assert!(types_rs.contains("\"raw_flags\": value.raw_flags.to_vec(),"));
	assert!(types_rs.contains(
		"\"recent_tiers\": value.recent_tiers.iter().map(|value| value.to_string()).collect::<Vec<_>>(),"
	));
	assert!(types_rs.contains("pub(crate) fn parse_defined_str_market_policy("));
	assert!(types_rs.contains("pub(crate) fn defined_market_policy_json("));
	assert!(
		types_rs.contains("\"primary\": crate::types::defined_fee_config_json(&value.primary),")
	);
	assert!(types_rs.contains(
		"\"backup\": value.backup.get_ref().map(crate::types::defined_fee_config_json),"
	));
	assert!(types_rs.contains(
		"\"slots\": value.slots.iter().map(crate::types::defined_fee_config_json).collect::<Vec<_>>(),"
	));
	assert!(types_rs.contains("pub(crate) fn defined_account_only_meta_json("));
	assert!(!types_rs.contains("pub(crate) fn parse_defined_str_account_only_meta("));
	assert!(types_rs.contains("pub(crate) fn parse_defined_str_ix_only_params("));
	assert!(!types_rs.contains("pub(crate) fn defined_ix_only_params_json("));

	let fixed_ix = files
		.get("src/commands/configure_fixed.rs")
		.ok_or("missing configure_fixed.rs")?;
	assert!(
		fixed_ix
			.contains("let parsed_arg_tier = crate::types::parse_defined_str_fee_tier(\"--tier\"")
	);
	assert!(fixed_ix.contains(
		"let parsed_arg_policy = crate::types::parse_defined_str_market_policy(\"--policy\""
	));
	assert!(fixed_ix.contains("data.tier = parsed_arg_tier.into();"));
	assert!(fixed_ix.contains("data.policy = parsed_arg_policy.into();"));
	assert!(fixed_ix.contains(
		"crate::types::parse_defined_json_fee_config(\"--opt-fee\", Some(&item))?.into()"
	));
	assert!(fixed_ix.contains("Some(crate::types::json_u8(\"--opt-u8\", Some(&item))?)"));
	assert!(fixed_ix.contains("Some(crate::types::json_u16(\"--wide-opt\", Some(&item))?.into())"));
	assert!(fixed_ix.contains("data.wide_opt.set(parsed_arg_wide_opt);"));
	assert!(fixed_ix.contains("let parsed_arg_opt_nested = {"));
	assert!(fixed_ix.contains("crate::types::json_u16(\"--opt-nested\", Some(item))?.into()"));
	assert!(fixed_ix.contains("crate::types::json_bool(\"--opt-flag\", Some(&item))?.into()"));
	assert!(fixed_ix.contains(
		"let mut field: fixture_client::types::__pina::PodOption<<u16 as fixture_client::types::__pina::ZcField>::Pod, 1> = Default::default();"
	));
	assert!(fixed_ix.contains("field.set(opt); field"));
	assert!(fixed_ix.contains("data.opt_fee.set(parsed_arg_opt_fee);"));
	assert!(fixed_ix.contains("let parsed_arg_pair = {"));
	assert!(fixed_ix.contains("data.pair = parsed_arg_pair;"));
	assert!(fixed_ix.contains(
		"parsed.push(crate::types::parse_defined_json_fee_tier(item_flag, Some(item))?.into());"
	));
	assert!(fixed_ix.contains("data.history.try_set_from_slice(&parsed_arg_history)"));
	assert!(fixed_ix.contains("data.payload.try_set_from_slice(&payload)"));
	assert!(fixed_ix.contains("--payload: {error}"));

	let compact_ix = files
		.get("src/commands/configure_compact.rs")
		.ok_or("missing configure_compact.rs")?;
	assert!(compact_ix.contains("let parsed_arg_context = crate::types::parse_defined_str_fee_tier(\"--context\", &args.context)?;"));
	assert!(!compact_ix.contains("let context ="));
	assert!(compact_ix.contains(".context(parsed_arg_context)"));
	assert!(compact_ix.contains(".tier(parsed_arg_tier)"));
	assert!(compact_ix.contains(".policy(parsed_arg_policy)"));
	assert!(compact_ix.contains("let parsed_arg_opt_fee = {"));
	assert!(compact_ix.contains(
		"item => Some(crate::types::parse_defined_json_fee_config(\"--opt-fee\", Some(&item))?),"
	));
	assert!(compact_ix.contains(".opt_fee(parsed_arg_opt_fee)"));
	assert!(compact_ix.contains(
		"let mut field: fixture_client::types::__pina::PodOption<<u16 as fixture_client::types::__pina::ZcField>::Pod, 2> = Default::default();"
	));
	assert!(compact_ix.contains(".wide_opt(parsed_arg_wide_opt)"));
	assert!(compact_ix.contains(
		"item => Some(crate::types::json_string(\"--opt-memo\", Some(&item))?.to_string()),"
	));
	assert!(
		compact_ix
			.contains("item => Some(crate::types::json_byte_vec(\"--opt-blob\", Some(&item))?),")
	);
	assert!(compact_ix.contains(
		"let item_flag = format!(\"--opt-entries[{index}]\"); let item_flag = item_flag.as_str(); out.push(crate::types::parse_defined_json_fee_config(item_flag, Some(elem))?.into());"
	));
	assert!(!compact_ix.contains("field.try_set_from_slice(&parsed)"));
	assert!(compact_ix.contains("let parsed_arg_pair: [fixture_client::types::FeeTier; 2] = {"));
	assert!(compact_ix.contains(
		"parsed.push(crate::types::parse_defined_json_fee_tier(item_flag, Some(item))?);"
	));
	assert!(compact_ix.contains("let parsed_arg_weights: [u16; 2] = {"));
	assert!(compact_ix.contains("parsed.push(crate::types::json_u16(item_flag, Some(item))?);"));
	assert!(compact_ix.contains(
		"let parsed_arg_matrix: <[[u16; 2]; 2] as fixture_client::types::__pina::ZcField>::Pod = {"
	));
	assert!(compact_ix.contains(
		"let parsed_arg_opt_pair: <[Option<u16>; 2] as fixture_client::types::__pina::ZcField>::Pod = {"
	));
	assert!(compact_ix.contains(
		"let parsed_arg_opt_arr: Option<<[u16; 2] as fixture_client::types::__pina::ZcField>::Pod> = {"
	));
	assert!(compact_ix.contains(
		"let parsed_arg_opt_opt: Option<<Option<u16> as fixture_client::types::__pina::ZcField>::Pod> = {"
	));
	assert!(
		compact_ix.contains("parsed.push(crate::types::json_u16(item_flag, Some(item))?.into());")
	);
	assert!(compact_ix.contains(".weights(parsed_arg_weights)"));
	assert!(compact_ix.contains(".matrix(parsed_arg_matrix)"));
	assert!(compact_ix.contains(".opt_pair(parsed_arg_opt_pair)"));
	assert!(compact_ix.contains(".opt_arr(parsed_arg_opt_arr)"));
	assert!(compact_ix.contains(".opt_opt(parsed_arg_opt_opt)"));
	assert!(compact_ix.contains(".opt_memo(parsed_arg_opt_memo.as_deref())"));
	assert!(compact_ix.contains(".replace_opt_blob(parsed_arg_opt_blob.as_deref())"));
	assert!(compact_ix.contains(".replace_opt_entries(parsed_arg_opt_entries.as_deref())"));
	assert!(compact_ix.contains(".replace_entries(&parsed_arg_entries)"));

	let opt_memo_ix = files
		.get("src/commands/set_optional_memo.rs")
		.ok_or("missing set_optional_memo.rs")?;
	assert!(opt_memo_ix.contains("SetOptionalMemoInstructionPatch::new()"));
	assert!(opt_memo_ix.contains(".memo(parsed_arg_memo.as_deref())"));

	let fetch_rs = files.get("src/fetch.rs").ok_or("missing fetch.rs")?;
	assert!(fetch_rs.contains("crate::types::defined_market_policy_json(&account.policy)"));
	assert!(fetch_rs.contains("\"digest\": account.digest.to_string(),"));
	assert!(fetch_rs.contains("\"opt_pre_note\": account.opt_pre_note(),"));
	assert!(fetch_rs.contains(
		"\"opt_fee\": account.opt_fee.get_ref().map(crate::types::defined_fee_config_json),"
	));
	assert!(fetch_rs.contains(
		"\"opt_non_fixed_fee\": account.opt_non_fixed_fee.get_ref().map(crate::types::defined_fee_config_json),"
	));
	assert!(fetch_rs.contains("\"opt_bytes\": account.opt_bytes().map(|value| value.to_vec()),"));
	assert!(fetch_rs.contains("account.fixed_slots.iter().map("));
	assert!(fetch_rs.contains("account.fixed_header_vec.iter().map("));
	assert!(fetch_rs.contains("account.dynamic_entries().iter().map("));
	assert!(fetch_rs.contains("account.small_opt.get_ref().map(|value| *value)"));

	// Defined types named `json`, `foo`, and `fooValue` never collide with `parse_json` or each other.
	let mut json_named = read_root_node(&fixture("counter_program"))?;
	json_named.program.defined_types = vec![
		DefinedTypeNode::new(
			"json",
			StructTypeNode::new(vec![StructFieldTypeNode::new(
				"code",
				NumberTypeNode::le(NumberFormat::U8),
			)]),
		),
		DefinedTypeNode::new(
			"foo",
			EnumTypeNode {
				size: NumberTypeNode::le(NumberFormat::U8).into(),
				variants: vec![EnumEmptyVariantTypeNode::new("a").into()],
			},
		),
		DefinedTypeNode::new(
			"fooValue",
			EnumTypeNode {
				size: NumberTypeNode::le(NumberFormat::U8).into(),
				variants: vec![EnumEmptyVariantTypeNode::new("b").into()],
			},
		),
	];
	json_named.program.instructions = vec![InstructionNode {
		name: "setJson".into(),
		accounts: vec![],
		arguments: vec![
			InstructionArgumentNode::new("payload", DefinedTypeLinkNode::new("json")),
			InstructionArgumentNode::new("foo", DefinedTypeLinkNode::new("foo")),
			InstructionArgumentNode::new("fooValue", DefinedTypeLinkNode::new("fooValue")),
		],
		..InstructionNode::default()
	}];
	json_named.program.accounts = vec![AccountNode::new(
		"jsonHolder",
		StructTypeNode::new(vec![StructFieldTypeNode::new(
			"payload",
			DefinedTypeLinkNode::new("json"),
		)]),
	)];
	let json_model = super::model::CliModel::from_root(&json_named)?;
	let json_files = render_files(&json_model, "json-client")?;
	let json_types = json_files.get("src/types.rs").ok_or("missing types.rs")?;
	assert!(json_types.contains("pub(crate) fn parse_json("));
	assert!(json_types.contains("pub(crate) fn parse_defined_str_json("));
	assert!(json_types.contains("pub(crate) fn parse_defined_json_json("));
	assert!(json_types.contains("pub(crate) fn parse_defined_str_foo("));
	assert!(json_types.contains("pub(crate) fn parse_defined_json_foo("));
	assert!(json_types.contains("pub(crate) fn parse_defined_str_foo_value("));
	assert!(json_types.contains("pub(crate) fn parse_defined_json_foo_value("));
	assert!(json_types.contains("pub(crate) fn defined_json_json("));

	// Unsupported SizePrefix payload in an account field is rejected cleanly.
	let mut bad_prefix_acc = read_root_node(&fixture("counter_program"))?;
	bad_prefix_acc.program.accounts = vec![AccountNode::new(
		"badPrefix",
		StructTypeNode::new(vec![StructFieldTypeNode::new(
			"bad",
			SizePrefixTypeNode::<TypeNode>::new(
				NumberTypeNode::le(NumberFormat::U16),
				NumberTypeNode::le(NumberFormat::U8),
			),
		)]),
	)];
	assert!(super::model::CliModel::from_root(&bad_prefix_acc).is_err());

	// Account-only defined type with zero instructions still triggers needs_types_module().
	let mut acc_only = read_root_node(&fixture("counter_program"))?;
	acc_only.program.instructions.clear();
	acc_only.program.defined_types = vec![DefinedTypeNode::new(
		"soloMeta",
		StructTypeNode::new(vec![StructFieldTypeNode::new(
			"code",
			NumberTypeNode::le(NumberFormat::U8),
		)]),
	)];
	acc_only.program.accounts = vec![AccountNode::new(
		"soloAcc",
		StructTypeNode::new(vec![StructFieldTypeNode::new(
			"meta",
			DefinedTypeLinkNode::new("soloMeta"),
		)]),
	)];
	let acc_only_model = super::model::CliModel::from_root(&acc_only)?;
	assert!(acc_only_model.needs_types_module());

	// Option-only instruction without defined types still triggers needs_types_module(),
	// and dynamic compact optional tails do not require `types::__pina`.
	let mut opt_only = read_root_node(&fixture("counter_program"))?;
	opt_only.program.defined_types.clear();
	opt_only.program.accounts.clear();
	opt_only.program.instructions = vec![
		InstructionNode {
			name: "setFlag".into(),
			accounts: vec![],
			arguments: vec![
				InstructionArgumentNode::new(
					"flag",
					OptionTypeNode {
						fixed: Some(true),
						item: Box::new(BooleanTypeNode::default().into()),
						prefix: NumberTypeNode::le(NumberFormat::U8).into(),
					},
				),
				InstructionArgumentNode::new(
					"pair",
					ArrayTypeNode::fixed(NumberTypeNode::le(NumberFormat::U16), 2),
				),
				InstructionArgumentNode::new(
					"matrix",
					ArrayTypeNode::fixed(
						ArrayTypeNode::fixed(NumberTypeNode::le(NumberFormat::U16), 2),
						2,
					),
				),
				InstructionArgumentNode::new(
					"optArr",
					OptionTypeNode {
						fixed: Some(true),
						item: Box::new(
							ArrayTypeNode::fixed(NumberTypeNode::le(NumberFormat::U16), 2).into(),
						),
						prefix: NumberTypeNode::le(NumberFormat::U8).into(),
					},
				),
				InstructionArgumentNode::new(
					"nums",
					FixedSizeTypeNode::<TypeNode>::new(
						ArrayTypeNode::prefixed(
							NumberTypeNode::le(NumberFormat::U16),
							NumberTypeNode::le(NumberFormat::U16),
						),
						6,
					),
				),
			],
			..InstructionNode::default()
		},
		InstructionNode {
			name: "setCompactOpt".into(),
			accounts: vec![],
			arguments: vec![
				InstructionArgumentNode::new(
					"optFlag",
					OptionTypeNode {
						fixed: Some(true),
						item: Box::new(BooleanTypeNode::default().into()),
						prefix: NumberTypeNode::le(NumberFormat::U8).into(),
					},
				),
				InstructionArgumentNode::new(
					"optMemo",
					OptionTypeNode {
						fixed: None,
						item: Box::new(
							SizePrefixTypeNode::<TypeNode>::new(
								StringTypeNode::utf8(),
								NumberTypeNode::le(NumberFormat::U8),
							)
							.into(),
						),
						prefix: NumberTypeNode::le(NumberFormat::U8).into(),
					},
				),
				InstructionArgumentNode::new(
					"optBlob",
					OptionTypeNode {
						fixed: None,
						item: Box::new(
							SizePrefixTypeNode::<TypeNode>::new(
								BytesTypeNode::new(),
								NumberTypeNode::le(NumberFormat::U16),
							)
							.into(),
						),
						prefix: NumberTypeNode::le(NumberFormat::U8).into(),
					},
				),
				InstructionArgumentNode::new(
					"optNums",
					OptionTypeNode {
						fixed: None,
						item: Box::new(
							ArrayTypeNode::prefixed(
								NumberTypeNode::le(NumberFormat::U16),
								NumberTypeNode::le(NumberFormat::U16),
							)
							.into(),
						),
						prefix: NumberTypeNode::le(NumberFormat::U8).into(),
					},
				),
				InstructionArgumentNode::new(
					"pair",
					ArrayTypeNode::fixed(NumberTypeNode::le(NumberFormat::U16), 2),
				),
			],
			..InstructionNode::default()
		},
	];
	let opt_model = super::model::CliModel::from_root(&opt_only)?;
	assert!(opt_model.defined_types.is_empty());
	assert!(opt_model.needs_types_module());
	assert!(!opt_model.instructions[0].compact);
	assert!(opt_model.instructions[1].compact);

	// Instructions that need `types::__pina` (nested containers or wide Option) fail cleanly
	// when the program has no public defined types (including when only capacity markers exist),
	// and succeed when the client emits `types/mod.rs` for an unused public defined type.
	let pina_reexport_cases: Vec<Vec<InstructionArgumentNode>> = vec![
		vec![InstructionArgumentNode::new(
			"optStr",
			OptionTypeNode {
				fixed: Some(true),
				item: Box::new(
					FixedSizeTypeNode::<TypeNode>::new(
						SizePrefixTypeNode::<TypeNode>::new(
							StringTypeNode::utf8(),
							NumberTypeNode::le(NumberFormat::U8),
						),
						17,
					)
					.into(),
				),
				prefix: NumberTypeNode::le(NumberFormat::U8).into(),
			},
		)],
		vec![InstructionArgumentNode::new(
			"arrOpt",
			ArrayTypeNode::fixed(
				OptionTypeNode {
					fixed: Some(true),
					item: Box::new(NumberTypeNode::le(NumberFormat::U16).into()),
					prefix: NumberTypeNode::le(NumberFormat::U8).into(),
				},
				2,
			),
		)],
		vec![InstructionArgumentNode::new(
			"vecStr",
			FixedSizeTypeNode::<TypeNode>::new(
				ArrayTypeNode::prefixed(
					FixedSizeTypeNode::<TypeNode>::new(
						SizePrefixTypeNode::<TypeNode>::new(
							StringTypeNode::utf8(),
							NumberTypeNode::le(NumberFormat::U8),
						),
						5,
					),
					NumberTypeNode::le(NumberFormat::U16),
				),
				12,
			),
		)],
		vec![
			InstructionArgumentNode::new(
				"wideOpt",
				OptionTypeNode {
					fixed: Some(true),
					item: Box::new(NumberTypeNode::le(NumberFormat::U16).into()),
					prefix: NumberTypeNode::le(NumberFormat::U16).into(),
				},
			),
			InstructionArgumentNode::new(
				"tail",
				SizePrefixTypeNode::<TypeNode>::new(
					StringTypeNode::utf8(),
					NumberTypeNode::le(NumberFormat::U8),
				),
			),
		],
		vec![
			InstructionArgumentNode::new(
				"headerOptStr",
				OptionTypeNode {
					fixed: Some(true),
					item: Box::new(
						FixedSizeTypeNode::<TypeNode>::new(
							SizePrefixTypeNode::<TypeNode>::new(
								StringTypeNode::utf8(),
								NumberTypeNode::le(NumberFormat::U8),
							),
							5,
						)
						.into(),
					),
					prefix: NumberTypeNode::le(NumberFormat::U8).into(),
				},
			),
			InstructionArgumentNode::new(
				"tail",
				SizePrefixTypeNode::<TypeNode>::new(
					StringTypeNode::utf8(),
					NumberTypeNode::le(NumberFormat::U8),
				),
			),
		],
		vec![
			InstructionArgumentNode::new(
				"arrWideOpt",
				ArrayTypeNode::fixed(
					OptionTypeNode {
						fixed: Some(true),
						item: Box::new(NumberTypeNode::le(NumberFormat::U16).into()),
						prefix: NumberTypeNode::le(NumberFormat::U16).into(),
					},
					2,
				),
			),
			InstructionArgumentNode::new(
				"tail",
				SizePrefixTypeNode::<TypeNode>::new(
					StringTypeNode::utf8(),
					NumberTypeNode::le(NumberFormat::U8),
				),
			),
		],
		vec![
			InstructionArgumentNode::new(
				"arrOptStr",
				ArrayTypeNode::fixed(
					OptionTypeNode {
						fixed: Some(true),
						item: Box::new(
							FixedSizeTypeNode::<TypeNode>::new(
								SizePrefixTypeNode::<TypeNode>::new(
									StringTypeNode::utf8(),
									NumberTypeNode::le(NumberFormat::U8),
								),
								5,
							)
							.into(),
						),
						prefix: NumberTypeNode::le(NumberFormat::U8).into(),
					},
					2,
				),
			),
			InstructionArgumentNode::new(
				"tail",
				SizePrefixTypeNode::<TypeNode>::new(
					StringTypeNode::utf8(),
					NumberTypeNode::le(NumberFormat::U8),
				),
			),
		],
		vec![
			InstructionArgumentNode::new(
				"arrStr",
				ArrayTypeNode::fixed(
					FixedSizeTypeNode::<TypeNode>::new(
						SizePrefixTypeNode::<TypeNode>::new(
							StringTypeNode::utf8(),
							NumberTypeNode::le(NumberFormat::U8),
						),
						5,
					),
					2,
				),
			),
			InstructionArgumentNode::new(
				"tail",
				SizePrefixTypeNode::<TypeNode>::new(
					StringTypeNode::utf8(),
					NumberTypeNode::le(NumberFormat::U8),
				),
			),
		],
		vec![
			InstructionArgumentNode::new(
				"matrix",
				ArrayTypeNode::fixed(
					ArrayTypeNode::fixed(NumberTypeNode::le(NumberFormat::U16), 2),
					2,
				),
			),
			InstructionArgumentNode::new(
				"tail",
				SizePrefixTypeNode::<TypeNode>::new(
					StringTypeNode::utf8(),
					NumberTypeNode::le(NumberFormat::U8),
				),
			),
		],
		vec![
			InstructionArgumentNode::new(
				"optPair",
				ArrayTypeNode::fixed(
					OptionTypeNode {
						fixed: Some(true),
						item: Box::new(NumberTypeNode::le(NumberFormat::U16).into()),
						prefix: NumberTypeNode::le(NumberFormat::U8).into(),
					},
					2,
				),
			),
			InstructionArgumentNode::new(
				"tail",
				SizePrefixTypeNode::<TypeNode>::new(
					StringTypeNode::utf8(),
					NumberTypeNode::le(NumberFormat::U8),
				),
			),
		],
		vec![
			InstructionArgumentNode::new(
				"optArr",
				OptionTypeNode {
					fixed: Some(true),
					item: Box::new(
						ArrayTypeNode::fixed(NumberTypeNode::le(NumberFormat::U16), 2).into(),
					),
					prefix: NumberTypeNode::le(NumberFormat::U8).into(),
				},
			),
			InstructionArgumentNode::new(
				"tail",
				SizePrefixTypeNode::<TypeNode>::new(
					StringTypeNode::utf8(),
					NumberTypeNode::le(NumberFormat::U8),
				),
			),
		],
		vec![
			InstructionArgumentNode::new(
				"optOpt",
				OptionTypeNode {
					fixed: Some(true),
					item: Box::new(
						OptionTypeNode {
							fixed: Some(true),
							item: Box::new(NumberTypeNode::le(NumberFormat::U16).into()),
							prefix: NumberTypeNode::le(NumberFormat::U8).into(),
						}
						.into(),
					),
					prefix: NumberTypeNode::le(NumberFormat::U8).into(),
				},
			),
			InstructionArgumentNode::new(
				"tail",
				SizePrefixTypeNode::<TypeNode>::new(
					StringTypeNode::utf8(),
					NumberTypeNode::le(NumberFormat::U8),
				),
			),
		],
		vec![InstructionArgumentNode::new(
			"optVecStr",
			OptionTypeNode {
				fixed: None,
				item: Box::new(
					ArrayTypeNode::prefixed(
						FixedSizeTypeNode::<TypeNode>::new(
							SizePrefixTypeNode::<TypeNode>::new(
								StringTypeNode::utf8(),
								NumberTypeNode::le(NumberFormat::U8),
							),
							5,
						),
						NumberTypeNode::le(NumberFormat::U16),
					)
					.into(),
				),
				prefix: NumberTypeNode::le(NumberFormat::U8).into(),
			},
		)],
		vec![InstructionArgumentNode::new(
			"optArrStr",
			OptionTypeNode {
				fixed: Some(true),
				item: Box::new(
					ArrayTypeNode::fixed(
						FixedSizeTypeNode::<TypeNode>::new(
							SizePrefixTypeNode::<TypeNode>::new(
								StringTypeNode::utf8(),
								NumberTypeNode::le(NumberFormat::U8),
							),
							5,
						),
						2,
					)
					.into(),
				),
				prefix: NumberTypeNode::le(NumberFormat::U8).into(),
			},
		)],
	];
	for args in &pina_reexport_cases {
		let mut bad = read_root_node(&fixture("counter_program"))?;
		bad.program.defined_types = vec![DefinedTypeNode::new(
			"pinaPodV1CompactCapacityI3RunF4Tail",
			StructTypeNode::new(vec![]),
		)];
		bad.program.accounts.clear();
		bad.program.instructions = vec![InstructionNode {
			name: "run".into(),
			accounts: vec![],
			arguments: args.clone(),
			..InstructionNode::default()
		}];
		let err = super::model::CliModel::from_root(&bad)
			.unwrap_err()
			.to_string();
		assert!(err.contains("types::__pina"), "unexpected error: {err}");
	}

	let mut unused_public_defined = read_root_node(&fixture("counter_program"))?;
	unused_public_defined.program.defined_types = vec![DefinedTypeNode::new(
		"unusedTier",
		EnumTypeNode {
			size: NumberTypeNode::le(NumberFormat::U8).into(),
			variants: vec![EnumEmptyVariantTypeNode::new("base").into()],
		},
	)];
	unused_public_defined.program.accounts.clear();
	unused_public_defined.program.instructions = vec![InstructionNode {
		name: "run".into(),
		accounts: vec![],
		arguments: pina_reexport_cases[0].clone(),
		..InstructionNode::default()
	}];
	let unused_model = super::model::CliModel::from_root(&unused_public_defined)?;
	assert!(unused_model.defined_types.is_empty());
	assert!(unused_model.needs_types_module());

	// Variable PDA seed typed as a defined enum is rejected in fetch_seeds.
	let mut bad_seed = read_root_node(&fixture("counter_program"))?;
	bad_seed.program.instructions.clear();
	bad_seed.program.defined_types = vec![DefinedTypeNode::new(
		"seedTier",
		EnumTypeNode::new(vec![EnumEmptyVariantTypeNode::new("a").into()]),
	)];
	bad_seed.program.pdas = vec![codama_nodes::PdaNode::new(
		"badPda",
		vec![
			codama_nodes::VariablePdaSeedNode::new("tier", DefinedTypeLinkNode::new("seedTier"))
				.into(),
		],
	)];
	bad_seed.program.accounts = vec![AccountNode {
		pda: Some(codama_nodes::PdaLinkNode::new("badPda")),
		..AccountNode::new("badSeedAcc", StructTypeNode::new(vec![]))
	}];
	let bad_seed_err = super::model::CliModel::from_root(&bad_seed)
		.unwrap_err()
		.to_string();
	assert!(
		bad_seed_err.contains("PDA seed `tier` must be a pubkey or number value"),
		"unexpected error: {bad_seed_err}"
	);

	// Exact depth boundary: 8 nested defined-type hops succeed, 9 fail, regardless of resolution order.
	let make_chain =
		|hops: usize, preload_tail: bool, for_account: bool| -> codama_nodes::RootNode {
			let mut chain_root = read_root_node(&fixture("counter_program"))
				.unwrap_or_else(|error| panic!("fixture: {error}"));
			chain_root.program.accounts.clear();
			chain_root.program.instructions.clear();
			chain_root.program.defined_types = (0..hops)
				.map(|index| {
					let field_type: TypeNode = if index + 1 == hops {
						NumberTypeNode::le(NumberFormat::U8).into()
					} else {
						DefinedTypeLinkNode::new(format!("node{}", index + 1)).into()
					};
					DefinedTypeNode::new(
						format!("node{index}"),
						StructTypeNode::new(vec![StructFieldTypeNode::new("inner", field_type)]),
					)
				})
				.collect();
			if for_account {
				let mut fields = Vec::new();
				if preload_tail {
					fields.push(StructFieldTypeNode::new(
						"tail",
						DefinedTypeLinkNode::new("node1"),
					));
				}
				fields.push(StructFieldTypeNode::new(
					"root",
					DefinedTypeLinkNode::new("node0"),
				));
				chain_root.program.accounts =
					vec![AccountNode::new("chainAcc", StructTypeNode::new(fields))];
			} else {
				let mut arguments = Vec::new();
				if preload_tail {
					arguments.push(InstructionArgumentNode::new(
						"tail",
						DefinedTypeLinkNode::new("node1"),
					));
				}
				arguments.push(InstructionArgumentNode::new(
					"root",
					DefinedTypeLinkNode::new("node0"),
				));
				chain_root.program.instructions = vec![InstructionNode {
					name: "run".into(),
					accounts: vec![],
					arguments,
					..InstructionNode::default()
				}];
			}
			chain_root
		};
	for (preload, for_account) in [(false, false), (true, false), (false, true), (true, true)] {
		assert!(super::model::CliModel::from_root(&make_chain(8, preload, for_account)).is_ok());
		let too_deep = super::model::CliModel::from_root(&make_chain(9, preload, for_account))
			.unwrap_err()
			.to_string();
		assert!(
			too_deep.contains("maximum nesting depth of 8"),
			"{too_deep}"
		);
	}
	// Alias link counts toward the cached depth of a parent struct.
	for for_account in [false, true] {
		let mut alias_chain = make_chain(8, true, for_account);
		alias_chain.program.defined_types.push(DefinedTypeNode::new(
			"node1Alias",
			DefinedTypeLinkNode::new("node2"),
		));
		alias_chain.program.defined_types[1] = DefinedTypeNode::new(
			"node1",
			StructTypeNode::new(vec![StructFieldTypeNode::new(
				"inner",
				DefinedTypeLinkNode::new("node1Alias"),
			)]),
		);
		let err = super::model::CliModel::from_root(&alias_chain)
			.unwrap_err()
			.to_string();
		assert!(err.contains("maximum nesting depth of 8"), "{err}");
	}

	// Prefix widths and fixed_type_node_size validation paths.
	let mut prefix_sizes_root = read_root_node(&fixture("counter_program"))?;
	prefix_sizes_root.program.accounts.clear();
	prefix_sizes_root.program.defined_types = vec![DefinedTypeNode::new(
		"wideHolder",
		StructTypeNode::new(vec![
			StructFieldTypeNode::new(
				"s4",
				FixedSizeTypeNode::<TypeNode>::new(
					SizePrefixTypeNode::<TypeNode>::new(
						StringTypeNode::utf8(),
						NumberTypeNode::le(NumberFormat::U32),
					),
					12,
				),
			),
			StructFieldTypeNode::new(
				"b8",
				FixedSizeTypeNode::<TypeNode>::new(
					ArrayTypeNode::prefixed(
						NumberTypeNode::le(NumberFormat::U8),
						NumberTypeNode::le(NumberFormat::U64),
					),
					12,
				),
			),
			StructFieldTypeNode::new(
				"o4",
				OptionTypeNode {
					fixed: Some(true),
					item: Box::new(NumberTypeNode::le(NumberFormat::U32).into()),
					prefix: NumberTypeNode::le(NumberFormat::U32).into(),
				},
			),
			StructFieldTypeNode::new(
				"v_bool",
				FixedSizeTypeNode::<TypeNode>::new(
					ArrayTypeNode::prefixed(
						BooleanTypeNode::default(),
						NumberTypeNode::le(NumberFormat::U16),
					),
					4,
				),
			),
			StructFieldTypeNode::new(
				"v_pk",
				FixedSizeTypeNode::<TypeNode>::new(
					ArrayTypeNode::prefixed(
						PublicKeyTypeNode::new(),
						NumberTypeNode::le(NumberFormat::U16),
					),
					34,
				),
			),
			StructFieldTypeNode::new(
				"v_u32",
				FixedSizeTypeNode::<TypeNode>::new(
					ArrayTypeNode::prefixed(
						NumberTypeNode::le(NumberFormat::U32),
						NumberTypeNode::le(NumberFormat::U16),
					),
					6,
				),
			),
			StructFieldTypeNode::new(
				"v_u64",
				FixedSizeTypeNode::<TypeNode>::new(
					ArrayTypeNode::prefixed(
						NumberTypeNode::le(NumberFormat::U64),
						NumberTypeNode::le(NumberFormat::U16),
					),
					10,
				),
			),
			StructFieldTypeNode::new(
				"v_arr",
				FixedSizeTypeNode::<TypeNode>::new(
					ArrayTypeNode::prefixed(
						ArrayTypeNode::fixed(NumberTypeNode::le(NumberFormat::U16), 2),
						NumberTypeNode::le(NumberFormat::U16),
					),
					10,
				),
			),
			StructFieldTypeNode::new(
				"v_opt",
				FixedSizeTypeNode::<TypeNode>::new(
					ArrayTypeNode::prefixed(
						OptionTypeNode {
							fixed: Some(true),
							item: Box::new(NumberTypeNode::le(NumberFormat::U16).into()),
							prefix: NumberTypeNode::le(NumberFormat::U8).into(),
						},
						NumberTypeNode::le(NumberFormat::U16),
					),
					8,
				),
			),
			StructFieldTypeNode::new(
				"v_opt2",
				FixedSizeTypeNode::<TypeNode>::new(
					ArrayTypeNode::prefixed(
						OptionTypeNode {
							fixed: Some(true),
							item: Box::new(NumberTypeNode::le(NumberFormat::U16).into()),
							prefix: NumberTypeNode::le(NumberFormat::U16).into(),
						},
						NumberTypeNode::le(NumberFormat::U16),
					),
					10,
				),
			),
			StructFieldTypeNode::new(
				"v_opt4",
				FixedSizeTypeNode::<TypeNode>::new(
					ArrayTypeNode::prefixed(
						OptionTypeNode {
							fixed: Some(true),
							item: Box::new(NumberTypeNode::le(NumberFormat::U16).into()),
							prefix: NumberTypeNode::le(NumberFormat::U32).into(),
						},
						NumberTypeNode::le(NumberFormat::U16),
					),
					14,
				),
			),
			StructFieldTypeNode::new(
				"v_pre",
				FixedSizeTypeNode::<TypeNode>::new(
					ArrayTypeNode::prefixed(
						PreOffsetTypeNode::new(
							codama_nodes::PostOffsetTypeNode::new(
								NumberTypeNode::le(NumberFormat::I8),
								codama_nodes::PostOffsetStrategy::Relative,
								0,
							),
							PreOffsetStrategy::Relative,
							0,
						),
						NumberTypeNode::le(NumberFormat::U16),
					),
					4,
				),
			),
			StructFieldTypeNode::new(
				"v_bytes",
				FixedSizeTypeNode::<TypeNode>::new(
					ArrayTypeNode::prefixed(
						FixedSizeTypeNode::<TypeNode>::new(BytesTypeNode::new(), 4),
						NumberTypeNode::le(NumberFormat::U16),
					),
					10,
				),
			),
			StructFieldTypeNode::new(
				"v_str",
				FixedSizeTypeNode::<TypeNode>::new(
					ArrayTypeNode::prefixed(
						FixedSizeTypeNode::<TypeNode>::new(
							SizePrefixTypeNode::<TypeNode>::new(
								StringTypeNode::utf8(),
								NumberTypeNode::le(NumberFormat::U8),
							),
							5,
						),
						NumberTypeNode::le(NumberFormat::U16),
					),
					12,
				),
			),
			StructFieldTypeNode::new(
				"v_bvec",
				FixedSizeTypeNode::<TypeNode>::new(
					ArrayTypeNode::prefixed(
						FixedSizeTypeNode::<TypeNode>::new(
							SizePrefixTypeNode::<TypeNode>::new(
								BytesTypeNode::new(),
								NumberTypeNode::le(NumberFormat::U16),
							),
							6,
						),
						NumberTypeNode::le(NumberFormat::U16),
					),
					14,
				),
			),
			StructFieldTypeNode::new(
				"v_vec",
				FixedSizeTypeNode::<TypeNode>::new(
					ArrayTypeNode::prefixed(
						FixedSizeTypeNode::<TypeNode>::new(
							ArrayTypeNode::prefixed(
								NumberTypeNode::le(NumberFormat::U16),
								NumberTypeNode::le(NumberFormat::U16),
							),
							6,
						),
						NumberTypeNode::le(NumberFormat::U16),
					),
					14,
				),
			),
		]),
	)];
	prefix_sizes_root.program.instructions = vec![InstructionNode {
		name: "useWide".into(),
		accounts: vec![],
		arguments: vec![InstructionArgumentNode::new(
			"holder",
			DefinedTypeLinkNode::new("wideHolder"),
		)],
		..InstructionNode::default()
	}];
	let wide_model = super::model::CliModel::from_root(&prefix_sizes_root)?;
	let wide_files = render_files(&wide_model, "wide-client")?;
	let wide_types = wide_files.get("src/types.rs").ok_or("missing types.rs")?;
	assert!(wide_types.contains("PodString<8, 4>"));
	assert!(wide_types.contains("PodVec<u8, 4, 8>"));
	assert!(wide_types.contains("PodOption<<u32 as wide_client::types::__pina::ZcField>::Pod, 4>"));
	assert!(wide_types.contains("PodVec<bool, 2, 2>"));
	assert!(wide_types.contains("PodVec<solana_sdk::pubkey::Pubkey, 1, 2>"));
	assert!(wide_types.contains("PodVec<u32, 1, 2>"));
	assert!(wide_types.contains("PodVec<u64, 1, 2>"));
	assert!(wide_types.contains("PodVec<i8, 2, 2>"));
	assert!(wide_types.contains("PodVec<[u16; 2], 2, 2>"));
	assert!(wide_types.contains("PodVec<Option<u16>, 2, 2>"));
	assert!(wide_types.contains("PodVec<wide_client::types::__pina::PodOption<<u16 as wide_client::types::__pina::ZcField>::Pod, 2>, 2, 2>"));
	assert!(wide_types.contains("PodVec<wide_client::types::__pina::PodOption<<u16 as wide_client::types::__pina::ZcField>::Pod, 4>, 2, 2>"));
	assert!(wide_types.contains("PodVec<[u8; 4], 2, 2>"));
	assert!(wide_types.contains("PodVec<wide_client::types::__pina::PodString<4, 1>, 2, 2>"));
	assert!(wide_types.contains("PodVec<wide_client::types::__pina::PodVec<u8, 4, 2>, 2, 2>"));
	assert!(wide_types.contains("PodVec<wide_client::types::__pina::PodVec<u16, 2, 2>, 2, 2>"));

	let bad_arg_cases: Vec<(TypeNode, &str)> = vec![
		(
			FixedSizeTypeNode::<TypeNode>::new(
				SizePrefixTypeNode::<TypeNode>::new(
					StringTypeNode::utf8(),
					NumberTypeNode::le(NumberFormat::U32),
				),
				2,
			)
			.into(),
			"smaller than its length prefix",
		),
		(
			FixedSizeTypeNode::<TypeNode>::new(
				ArrayTypeNode::prefixed(
					NumberTypeNode::le(NumberFormat::U8),
					NumberTypeNode::le(NumberFormat::U32),
				),
				2,
			)
			.into(),
			"smaller than its length prefix",
		),
		(
			FixedSizeTypeNode::<TypeNode>::new(
				ArrayTypeNode::prefixed(
					NumberTypeNode::le(NumberFormat::U16),
					NumberTypeNode::le(NumberFormat::U32),
				),
				2,
			)
			.into(),
			"smaller than its length prefix",
		),
		(
			FixedSizeTypeNode::<TypeNode>::new(
				ArrayTypeNode::prefixed(
					NumberTypeNode::le(NumberFormat::U16),
					NumberTypeNode::le(NumberFormat::U16),
				),
				5,
			)
			.into(),
			"not an exact number of elements",
		),
		(
			FixedSizeTypeNode::<TypeNode>::new(
				ArrayTypeNode::prefixed(
					FixedSizeTypeNode::<TypeNode>::new(BytesTypeNode::new(), 0),
					NumberTypeNode::le(NumberFormat::U16),
				),
				6,
			)
			.into(),
			"not an exact number of elements",
		),
		(
			FixedSizeTypeNode::<TypeNode>::new(
				ArrayTypeNode::prefixed(
					OptionTypeNode {
						fixed: None,
						item: Box::new(NumberTypeNode::le(NumberFormat::U16).into()),
						prefix: NumberTypeNode::le(NumberFormat::U8).into(),
					},
					NumberTypeNode::le(NumberFormat::U16),
				),
				6,
			)
			.into(),
			"cannot determine fixed element byte size",
		),
		(
			FixedSizeTypeNode::<TypeNode>::new(
				ArrayTypeNode::prefixed(
					ArrayTypeNode::prefixed(
						NumberTypeNode::le(NumberFormat::U16),
						NumberTypeNode::le(NumberFormat::U16),
					),
					NumberTypeNode::le(NumberFormat::U16),
				),
				6,
			)
			.into(),
			"cannot determine fixed element byte size",
		),
		(
			OptionTypeNode {
				fixed: Some(true),
				item: Box::new(NumberTypeNode::le(NumberFormat::U8).into()),
				prefix: NumberTypeNode::le(NumberFormat::U64).into(),
			}
			.into(),
			"number format `U64` is not supported",
		),
	];
	for (ty, expected) in bad_arg_cases {
		let mut bad = read_root_node(&fixture("counter_program"))?;
		bad.program.accounts.clear();
		bad.program.instructions = vec![InstructionNode {
			name: "run".into(),
			accounts: vec![],
			arguments: vec![InstructionArgumentNode::new("bad", ty)],
			..InstructionNode::default()
		}];
		let err = super::model::CliModel::from_root(&bad)
			.unwrap_err()
			.to_string();
		assert!(err.contains(expected), "expected `{expected}`, got `{err}`");
	}

	// Error cases: missing link, cycle, empty enum, data enum, invalid enum repr, remainder field array.
	let mut missing = read_root_node(&fixture("counter_program"))?;
	missing.program.instructions = vec![InstructionNode {
		name: "run".into(),
		accounts: vec![],
		arguments: vec![InstructionArgumentNode::new(
			"x",
			DefinedTypeLinkNode::new("ghost"),
		)],
		..InstructionNode::default()
	}];
	assert!(
		super::model::CliModel::from_root(&missing)
			.unwrap_err()
			.to_string()
			.contains("missing defined type `ghost`")
	);

	let mut cyclic = read_root_node(&fixture("counter_program"))?;
	cyclic.program.defined_types = vec![DefinedTypeNode::new(
		"loopType",
		StructTypeNode::new(vec![StructFieldTypeNode::new(
			"next",
			DefinedTypeLinkNode::new("loopType"),
		)]),
	)];
	cyclic.program.instructions = vec![InstructionNode {
		name: "run".into(),
		accounts: vec![],
		arguments: vec![InstructionArgumentNode::new(
			"x",
			DefinedTypeLinkNode::new("loopType"),
		)],
		..InstructionNode::default()
	}];
	assert!(
		super::model::CliModel::from_root(&cyclic)
			.unwrap_err()
			.to_string()
			.contains("cyclic reference")
	);

	let mut empty_enum = read_root_node(&fixture("counter_program"))?;
	empty_enum.program.defined_types =
		vec![DefinedTypeNode::new("emptyKind", EnumTypeNode::new(vec![]))];
	empty_enum.program.instructions = vec![InstructionNode {
		name: "run".into(),
		accounts: vec![],
		arguments: vec![InstructionArgumentNode::new(
			"x",
			DefinedTypeLinkNode::new("emptyKind"),
		)],
		..InstructionNode::default()
	}];
	assert!(
		super::model::CliModel::from_root(&empty_enum)
			.unwrap_err()
			.to_string()
			.contains("at least one unit variant")
	);

	let mut data_enum = read_root_node(&fixture("counter_program"))?;
	data_enum.program.defined_types = vec![DefinedTypeNode::new(
		"dataKind",
		EnumTypeNode::new(vec![
			EnumStructVariantTypeNode::new("payload", StructTypeNode::new(vec![])).into(),
		]),
	)];
	data_enum.program.instructions = vec![InstructionNode {
		name: "run".into(),
		accounts: vec![],
		arguments: vec![InstructionArgumentNode::new(
			"x",
			DefinedTypeLinkNode::new("dataKind"),
		)],
		..InstructionNode::default()
	}];
	assert!(
		super::model::CliModel::from_root(&data_enum)
			.unwrap_err()
			.to_string()
			.contains("only supports unit variants")
	);

	let mut bad_repr_enum = read_root_node(&fixture("counter_program"))?;
	bad_repr_enum.program.defined_types = vec![DefinedTypeNode::new(
		"signedKind",
		EnumTypeNode {
			size: NumberTypeNode::le(NumberFormat::I8).into(),
			variants: vec![EnumEmptyVariantTypeNode::new("a").into()],
		},
	)];
	bad_repr_enum.program.instructions = vec![InstructionNode {
		name: "run".into(),
		accounts: vec![],
		arguments: vec![InstructionArgumentNode::new(
			"x",
			DefinedTypeLinkNode::new("signedKind"),
		)],
		..InstructionNode::default()
	}];
	assert!(
		super::model::CliModel::from_root(&bad_repr_enum)
			.unwrap_err()
			.to_string()
			.contains("number format `I8` is not supported")
	);

	let mut bad_field_array = read_root_node(&fixture("counter_program"))?;
	bad_field_array.program.accounts = vec![AccountNode::new(
		"badAcc",
		StructTypeNode::new(vec![StructFieldTypeNode::new(
			"items",
			ArrayTypeNode::remainder(BooleanTypeNode::default()),
		)]),
	)];
	assert!(
		super::model::CliModel::from_root(&bad_field_array)
			.unwrap_err()
			.to_string()
			.contains("a bounded item count")
	);

	let mut bad_fixed_field = read_root_node(&fixture("counter_program"))?;
	bad_fixed_field.program.accounts = vec![AccountNode::new(
		"badFixedAcc",
		StructTypeNode::new(vec![StructFieldTypeNode::new(
			"flag",
			FixedSizeTypeNode::<TypeNode>::new(BooleanTypeNode::default(), 1),
		)]),
	)];
	assert!(
		super::model::CliModel::from_root(&bad_fixed_field)
			.unwrap_err()
			.to_string()
			.contains("only strings, bytes, vectors, or defined types")
	);

	let mut bad_fixed_arg = read_root_node(&fixture("counter_program"))?;
	bad_fixed_arg.program.instructions = vec![InstructionNode {
		name: "run".into(),
		accounts: vec![],
		arguments: vec![InstructionArgumentNode::new(
			"flag",
			FixedSizeTypeNode::<TypeNode>::new(BooleanTypeNode::default(), 1),
		)],
		..InstructionNode::default()
	}];
	assert!(
		super::model::CliModel::from_root(&bad_fixed_arg)
			.unwrap_err()
			.to_string()
			.contains("bytes, size-prefixed strings or bytes, arrays, or defined types")
	);

	// Additional field_kind branches: PostOffset, PreOffset OptionString, and nested OptionString.
	let mut extra_fields = read_root_node(&fixture("counter_program"))?;
	extra_fields.program.accounts = vec![AccountNode::new(
		"extraAcc",
		StructTypeNode::new(vec![
			StructFieldTypeNode::new(
				"postByte",
				codama_nodes::PostOffsetTypeNode::new(
					NumberTypeNode::le(NumberFormat::U8),
					codama_nodes::PostOffsetStrategy::Relative,
					0,
				),
			),
			StructFieldTypeNode::new(
				"preOptStr",
				OptionTypeNode {
					fixed: None,
					item: Box::new(
						PreOffsetTypeNode::new(
							SizePrefixTypeNode::<TypeNode>::new(
								StringTypeNode::utf8(),
								NumberTypeNode::le(NumberFormat::U8),
							),
							PreOffsetStrategy::Relative,
							0,
						)
						.into(),
					),
					prefix: NumberTypeNode::le(NumberFormat::U8).into(),
				},
			),
			StructFieldTypeNode::new(
				"optStrList",
				ArrayTypeNode::fixed(
					OptionTypeNode {
						fixed: Some(true),
						item: Box::new(
							SizePrefixTypeNode::<TypeNode>::new(
								StringTypeNode::utf8(),
								NumberTypeNode::le(NumberFormat::U8),
							)
							.into(),
						),
						prefix: NumberTypeNode::le(NumberFormat::U8).into(),
					},
					2,
				),
			),
		]),
	)];
	let extra_model = super::model::CliModel::from_root(&extra_fields)?;
	assert_eq!(extra_model.accounts[0].fields.len(), 3);
	let extra_rendered = render_files(&extra_model, "extra-client")?;
	assert!(
		extra_rendered
			.get("src/fetch.rs")
			.ok_or("missing fetch.rs")?
			.contains("value.get_ref().map(|value| value.as_str())")
	);

	let field_error_cases: Vec<(TypeNode, &str)> = vec![
		(
			NumberTypeNode::le(NumberFormat::F32).into(),
			"number format `F32` is not supported",
		),
		(
			FixedSizeTypeNode::<TypeNode>::new(
				SizePrefixTypeNode::<TypeNode>::new(
					NumberTypeNode::le(NumberFormat::U16),
					NumberTypeNode::le(NumberFormat::U8),
				),
				4,
			)
			.into(),
			"only UTF-8 size-prefixed strings or bytes",
		),
		(
			OptionTypeNode {
				fixed: Some(true),
				item: Box::new(NumberTypeNode::le(NumberFormat::F32).into()),
				prefix: NumberTypeNode::le(NumberFormat::U8).into(),
			}
			.into(),
			"number format `F32` is not supported",
		),
		(
			BytesTypeNode::new().into(),
			"numbers, booleans, pubkeys, strings, options, vectors, or defined types",
		),
	];
	for (ty, expected) in field_error_cases {
		let mut bad = read_root_node(&fixture("counter_program"))?;
		bad.program.accounts = vec![AccountNode::new(
			"errAcc",
			StructTypeNode::new(vec![StructFieldTypeNode::new("bad", ty)]),
		)];
		let err = super::model::CliModel::from_root(&bad)
			.unwrap_err()
			.to_string();
		assert!(err.contains(expected), "expected `{expected}`, got `{err}`");
	}

	Ok(())
}
