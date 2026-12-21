//! Tests for the migration CLI, grouped by concern.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;

use pina_abi::AutomaticMovePlan;
use pina_abi::ContractHistory;
use pina_abi::ContractIdentity;
use pina_abi::ContractKind;
use pina_abi::DataSchema;
use pina_abi::DefinedTypeSchema;
use pina_abi::FieldSchema;
use pina_abi::LayoutKind;
use pina_abi::MANIFEST_PATH;
use pina_abi::MigrationManifest;
use pina_abi::MigrationVersionType;
use pina_abi::MoveOp;
use pina_abi::PUBLICATIONS_PATH;
use pina_abi::ProcessAccount;
use pina_abi::ProcessContract;
use pina_abi::PublicationLedger;
use pina_abi::PublishedSchema;
use pina_abi::SchemaVersion;
use pina_abi::Transition;
use pina_abi::TransitionMode;
use serde::Serialize;
use sha2::Digest as _;
use sha2::Sha256;
use tempfile::TempDir;

use super::diff::*;
use super::ledger::*;
use super::prompt::*;
use super::scan::*;
use super::storage::*;
use super::transition::*;
use super::*;
use crate::ir::DefaultValueIr;
use crate::ir::DiscriminatorIr;
use crate::ir::InstructionIr;
use crate::project::Project;

/// Empty `definedTypes` map for schema helpers that do not reference custom
/// `PinaPod` enums.
fn no_defined() -> BTreeMap<String, DefinedTypeSchema> {
	BTreeMap::new()
}

/// Build one recorded rename mapping.
fn pin_rename(from: &str, to: &str) -> pina_abi::RenameMapping {
	pina_abi::RenameMapping {
		from: from.to_owned(),
		to: to.to_owned(),
	}
}

fn schema(layout: LayoutKind, fields: &[(&str, &str)]) -> DataSchema {
	DataSchema::try_new(
		layout,
		fields
			.iter()
			.map(|(name, rust_type)| {
				FieldSchema {
					name: (*name).to_owned(),
					rust_type: (*rust_type).to_owned(),
				}
			})
			.collect(),
	)
	.unwrap_or_else(|error| panic!("valid test schema: {error}"))
}

#[test]
fn automatic_fixed_migration_allows_direction_safe_add_and_remove() {
	let old = schema(
		LayoutKind::Fixed,
		&[("authority", "Address"), ("count", "u64")],
	);
	let new = schema(LayoutKind::Fixed, &[("count", "u64"), ("enabled", "bool")]);
	// `authority` is dropped deliberately, which the developer acknowledges
	// before the proof will consider the change automatic.
	let intent = SourceIntent {
		dropped: BTreeSet::from(["authority".to_owned()]),
		..SourceIntent::default()
	};

	assert_eq!(
		transition_mode(&old, &intent, &new),
		TransitionMode::Automatic
	);
}

#[test]
fn automatic_fixed_migration_supports_field_reordering_via_scratch_planner() {
	let old = schema(
		LayoutKind::Fixed,
		&[("authority", "Address"), ("count", "u64")],
	);
	let reordered = schema(
		LayoutKind::Fixed,
		&[("count", "u64"), ("authority", "Address")],
	);

	assert_eq!(
		transition_mode(&old, &SourceIntent::default(), &reordered),
		TransitionMode::Automatic
	);
	let plan = automatic_move_plan(&old, &SourceIntent::default(), &reordered, &no_defined())
		.expect("reordering fixed fields produces an automatic move plan");
	assert!(plan.temp_bytes > 0);
}

#[test]
fn configured_version_width_rejects_exhaustion_before_incrementing() {
	assert_eq!(
		next_migration_version("account:1:01", 254, MigrationVersionType::U8)
			.expect("u8 has one version remaining"),
		255
	);
	assert!(matches!(
		next_migration_version("account:1:01", 255, MigrationVersionType::U8),
		Err(MigrationError::VersionExhausted { identity, .. })
			if identity == "account:1:01"
	));
	assert_eq!(
		next_migration_version(
			"account:1:01",
			u32::from(u16::MAX),
			MigrationVersionType::U32,
		)
		.expect("u32 has remaining versions"),
		u32::from(u16::MAX) + 1
	);
}

#[test]
fn manual_account_transition_is_total_after_schema_preflight() {
	let account = ContractIdentity::try_new(ContractKind::Account, 1, 1).unwrap();
	let instruction = ContractIdentity::try_new(ContractKind::Instruction, 1, 2).unwrap();
	let source_schema = schema(LayoutKind::Fixed, &[("amount", "u8")]);
	let source = SchemaVersion {
		schema: source_schema,
		process: None,
		transition: None,
	};
	let destination = schema(LayoutKind::Fixed, &[("amount", "u16")]);
	let defined = no_defined();

	let account_source = manual_transition_source(
		&account,
		MigrationVersionType::U8,
		&source,
		0,
		1,
		&destination,
		&[],
		&defined,
	)
	.unwrap_or_else(|error| panic!("manual account transition: {error:?}"));
	assert!(account_source.contains("fn migrate(from: &From, to: &mut To) {"));
	assert!(!account_source.contains("fn migrate(from: &From, to: &mut To) -> bool"));
	assert!(account_source.contains("conversion must be total"));

	let instruction_source = manual_transition_source(
		&instruction,
		MigrationVersionType::U8,
		&source,
		0,
		1,
		&destination,
		&[],
		&defined,
	)
	.unwrap_or_else(|error| panic!("manual transition: {error:?}"));

	assert!(instruction_source.contains("fn migrate(from: &From, to: &mut To) -> bool"));

	// Fixed -> Compact uses `from: &From` and `to: &mut Writer<'_>`.
	let compact_destination = schema(LayoutKind::Compact, &[("code", "String<5>")]);
	let fixed_to_compact = manual_transition_source(
		&account,
		MigrationVersionType::U8,
		&source,
		0,
		1,
		&compact_destination,
		&[],
		&defined,
	)
	.unwrap_or_else(|error| panic!("fixed->compact manual transition: {error:?}"));
	assert!(fixed_to_compact.contains("fn target_size(from: &From) -> Option<usize>"));
	assert!(fixed_to_compact.contains("fn migrate(from: &From, to: &mut Writer<'_>)"));

	// Sources exceeding `MAX_MIGRATION_WORKSPACE` (1,024 bytes) fall back to raw
	// in-place slice signatures to stay within the SBF stack budget.
	let oversized_source = SchemaVersion {
		schema: schema(LayoutKind::Fixed, &[("blob", "[u8; 1024]")]),
		process: None,
		transition: None,
	};
	let oversized_account = manual_transition_source(
		&account,
		MigrationVersionType::U8,
		&oversized_source,
		0,
		1,
		&destination,
		&[],
		&defined,
	)
	.unwrap_or_else(|error| panic!("oversized account transition: {error:?}"));
	assert!(oversized_account.contains("pub(crate) const SOURCE_SIZE: usize = 1026;"));
	assert!(oversized_account.contains("fn migrate(data: &mut [u8]) {"));

	let oversized_compact = SchemaVersion {
		schema: schema(
			LayoutKind::Compact,
			&[("blob", "[u8; 1024]"), ("name", "String<4>")],
		),
		process: None,
		transition: None,
	};
	let oversized_compact_src = manual_transition_source(
		&account,
		MigrationVersionType::U8,
		&oversized_compact,
		0,
		1,
		&compact_destination,
		&[],
		&defined,
	)
	.unwrap_or_else(|error| panic!("oversized compact transition: {error:?}"));
	assert!(oversized_compact_src.contains("fn target_size(data: &[u8]) -> Option<usize>"));
	assert!(oversized_compact_src.contains("fn migrate(data: &mut [u8]) {"));

	let oversized_fixed_to_compact = manual_transition_source(
		&account,
		MigrationVersionType::U8,
		&oversized_source,
		0,
		1,
		&compact_destination,
		&[],
		&defined,
	)
	.expect("oversized fixed->compact transition");
	assert!(oversized_fixed_to_compact.contains("fn target_size(data: &[u8]) -> Option<usize>"));
	assert!(oversized_fixed_to_compact.contains("fn working_size("));

	let oversized_compact_to_fixed = manual_transition_source(
		&account,
		MigrationVersionType::U8,
		&oversized_compact,
		0,
		1,
		&destination,
		&[],
		&defined,
	)
	.expect("oversized compact->fixed transition");
	assert!(oversized_compact_to_fixed.contains("fn target_size(_: &[u8]) -> Option<usize>"));
	assert!(oversized_compact_to_fixed.contains("fn working_size("));
}

#[test]
fn compact_account_transition_uses_checked_runtime_sizing() {
	let account = ContractIdentity::try_new(ContractKind::Account, 1, 1).unwrap();
	let source_schema = schema(LayoutKind::Compact, &[("name", "String<4>")]);
	let source = SchemaVersion {
		schema: source_schema,
		process: None,
		transition: None,
	};
	let destination = schema(
		LayoutKind::Compact,
		&[("name", "String<4>"), ("tags", "Vec<u16, 2>")],
	);

	let generated = manual_transition_source(
		&account,
		MigrationVersionType::U8,
		&source,
		0,
		1,
		&destination,
		&[],
		&no_defined(),
	)
	.unwrap_or_else(|error| panic!("manual transition: {error:?}"));

	assert!(generated.contains("Source version: 0 (variable bytes)"));
	assert!(generated.contains("fn target_size(from: &From<'_>) -> Option<usize>"));
	assert!(generated.contains("fn migrate(from: &From<'_>, to: &mut Writer<'_>)"));
	assert!(!generated.contains("const SOURCE_SIZE: usize = dynamic"));
}

#[test]
fn process_transition_accepts_optional_suffix_and_rejects_privilege_changes() {
	let identity = ContractIdentity::try_new(ContractKind::Instruction, 1, 7).unwrap();
	let authority = ProcessAccount {
		name: "authority".to_owned(),
		writable: false,
		signer: true,
		optional: false,
		default_value: None,
		pda: None,
	};
	let source = ProcessContract {
		accounts: vec![authority.clone()],
	};
	let destination = ProcessContract {
		accounts: vec![
			authority.clone(),
			ProcessAccount {
				name: "referrer".to_owned(),
				writable: false,
				signer: false,
				optional: true,
				default_value: None,
				pda: None,
			},
		],
	};
	assert!(process_transition(&identity, "Transfer", Some(&source), Some(&destination),).is_ok());

	let mut escalated = source.clone();
	escalated.accounts[0].writable = true;
	assert!(matches!(
		process_transition(&identity, "Transfer", Some(&source), Some(&escalated),),
		Err(MigrationError::ProcessChanged { .. })
	));
	assert!(matches!(
		process_transition(&identity, "Transfer", Some(&source), None),
		Err(MigrationError::InvalidHistory(_))
	));

	let account = ContractIdentity::try_new(ContractKind::Account, 1, 7).unwrap();
	assert!(matches!(
		process_transition(&account, "State", Some(&source), None),
		Err(MigrationError::InvalidHistory(_))
	));
}

#[test]
fn transition_creation_propagates_process_and_directory_failures() {
	let fixture = migration_fixture();
	let project = Project::discover(&fixture.root)
		.unwrap_or_else(|error| panic!("discover transition fixture: {error}"));
	let identity =
		ContractIdentity::try_new(ContractKind::Instruction, 1, 7).expect("valid identity");
	let source_schema = schema(LayoutKind::Fixed, &[("value", "u64")]);
	let source_process = ProcessContract {
		accounts: vec![ProcessAccount {
			name: "authority".to_owned(),
			writable: false,
			signer: true,
			optional: false,
			default_value: None,
			pda: None,
		}],
	};
	let source = SchemaVersion {
		schema: source_schema.clone(),
		process: Some(source_process.clone()),
		transition: None,
	};
	let mut escalated = source_process;
	escalated.accounts[0].writable = true;
	let defined = no_defined();
	assert!(matches!(
		create_transition(
			&project,
			TransitionRequest {
				identity: &identity,
				rust_name: "Update",
				source: &source,
				source_version: 0,
				stale_ladder: &[(0, &source)],
				intent: SourceIntent::default(),
				destination_version: 1,
				destination: &source_schema,
				destination_process: Some(&escalated),
				preserve_manual: false,
				version_type: MigrationVersionType::U8,
				defined_types: &defined,
			},
			&mut CreateMigrationsOutput::default(),
		),
		Err(MigrationError::ProcessChanged { .. })
	));

	let blocked = migration_fixture();
	std::fs::write(blocked.root.join("migrations/transitions"), b"blocked")
		.unwrap_or_else(|error| panic!("block transition directory: {error}"));
	let project = Project::discover(&blocked.root)
		.unwrap_or_else(|error| panic!("discover blocked fixture: {error}"));
	let account = ContractIdentity::try_new(ContractKind::Account, 1, 1).expect("valid identity");
	let account_source = SchemaVersion {
		schema: source_schema,
		process: None,
		transition: None,
	};
	// Use a manual transition (type change) since automatic transitions do not
	// write `.rs` files or create `migrations/transitions/`.
	let destination = schema(LayoutKind::Fixed, &[("value", "u32")]);
	assert!(matches!(
		create_transition(
			&project,
			TransitionRequest {
				identity: &account,
				rust_name: "State",
				source: &account_source,
				source_version: 0,
				stale_ladder: &[(0, &account_source)],
				intent: SourceIntent::default(),
				destination_version: 1,
				destination: &destination,
				destination_process: None,
				preserve_manual: false,
				version_type: MigrationVersionType::U8,
				defined_types: &defined,
			},
			&mut CreateMigrationsOutput::default(),
		),
		Err(MigrationError::CreateDirectory { .. })
	));
}

#[test]
fn migration_lifecycle_propagates_transition_failures_for_frozen_and_draft_versions() {
	let frozen = publication_fixture();
	publish_current(&frozen);
	std::fs::write(frozen.root.join("migrations/transitions"), b"blocked")
		.unwrap_or_else(|error| panic!("block frozen transition directory: {error}"));
	write_state_source(&frozen, "value: u32");
	assert!(matches!(
		create_migrations(&frozen.root),
		Err(MigrationError::CreateDirectory { .. })
	));

	let draft = publication_fixture();
	publish_current(&draft);
	write_state_source(&draft, "value: u32");
	create_migrations(&draft.root)
		.unwrap_or_else(|error| panic!("create version-one draft: {error}"));
	let transitions = draft.root.join("migrations/transitions");
	std::fs::remove_dir_all(&transitions)
		.unwrap_or_else(|error| panic!("remove generated transitions: {error}"));
	std::fs::write(&transitions, b"blocked")
		.unwrap_or_else(|error| panic!("block draft transition directory: {error}"));
	write_state_source(&draft, "value: u32, counter: u16");
	assert!(matches!(
		create_migrations(&draft.root),
		Err(MigrationError::CreateDirectory { .. })
	));
}

#[test]
fn direction_and_manual_sizing_cover_every_layout_shape() {
	let defined = no_defined();
	let mixed_source = schema(
		LayoutKind::Fixed,
		&[("removed", "u64"), ("first", "u8"), ("second", "u8")],
	);
	let mixed_destination = schema(
		LayoutKind::Fixed,
		&[("first", "u8"), ("inserted", "u128"), ("second", "u8")],
	);
	let mixed_intent = SourceIntent {
		dropped: BTreeSet::from(["removed".to_owned()]),
		..SourceIntent::default()
	};
	// The ABI 0.22 dependency planner handles two-way movement safely.
	let mixed_plan =
		automatic_move_plan(&mixed_source, &mixed_intent, &mixed_destination, &defined)
			.expect("two-way fixed movement produces an automatic move plan");
	assert_eq!(mixed_plan.source_size, 10);
	assert_eq!(mixed_plan.destination_size, 18);

	let source_schema = schema(LayoutKind::Fixed, &[("value", "u64")]);
	let destination = schema(LayoutKind::Fixed, &[("prefix", "u8"), ("value", "u64")]);
	let plan = automatic_move_plan(
		&source_schema,
		&SourceIntent::default(),
		&destination,
		&defined,
	)
	.expect("inserting a leading field keeps every field moving right");
	assert_eq!(
		plan.ops,
		vec![
			MoveOp::Copy {
				src: 0,
				dst: 1,
				len: 8
			},
			MoveOp::Zero { dst: 0, len: 1 },
		]
	);

	let identity = ContractIdentity::try_new(ContractKind::Account, 1, 1).unwrap();
	let compact = schema(LayoutKind::Compact, &[("name", "String<4>")]);
	let compact_source = SchemaVersion {
		schema: compact,
		process: None,
		transition: None,
	};
	let generated = manual_transition_source(
		&identity,
		MigrationVersionType::U8,
		&compact_source,
		0,
		1,
		&destination,
		&[],
		&defined,
	)
	.unwrap_or_else(|error| panic!("manual transition: {error:?}"));

	assert!(generated.contains("fn migrate(from: &From<'_>, to: &mut To)"));
	assert!(generated.contains("Destination version: 1 (11 bytes)"));
}

#[test]
fn transition_hash_matches_rusts_cross_platform_line_ending_normalization() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let source = temp.path().join("transition.rs");
	std::fs::write(&source, "fn migrate() {\n\tlet value = 1;\n}\n")
		.unwrap_or_else(|error| panic!("write LF source: {error}"));
	let lf =
		hash_transition_file(&source).unwrap_or_else(|error| panic!("hash LF source: {error}"));

	std::fs::write(&source, "fn migrate() {\r\n\tlet value = 1;\r\n}\r\n")
		.unwrap_or_else(|error| panic!("write CRLF source: {error}"));
	let crlf =
		hash_transition_file(&source).unwrap_or_else(|error| panic!("hash CRLF source: {error}"));

	assert_eq!(lf, crlf);
}

#[test]
fn filesystem_boundaries_reject_missing_special_and_linked_paths() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let root = std::fs::canonicalize(temp.path())
		.unwrap_or_else(|error| panic!("canonicalize temp dir: {error}"));
	let missing = root.join("missing");
	assert!(matches!(
		read_bytes(&missing),
		Err(MigrationError::Read { .. })
	));
	assert!(matches!(
		hash_regular_file(&missing),
		Err(MigrationError::Read { .. })
	));
	assert!(matches!(
		hash_regular_file(&root),
		Err(MigrationError::InvalidHistory(_))
	));
	assert!(matches!(
		write_json_atomic(Path::new("/"), &serde_json::json!({})),
		Err(MigrationError::InvalidHistory(_))
	));

	let blocked = root.join("blocked");
	std::fs::write(&blocked, b"not a directory")
		.unwrap_or_else(|error| panic!("write blocked path: {error}"));
	assert!(matches!(
		acquire_migration_lock(&blocked),
		Err(MigrationError::Read { .. })
	));
	#[cfg(unix)]
	{
		use std::os::unix::fs::PermissionsExt as _;

		let readonly = root.join("readonly");
		std::fs::create_dir(&readonly)
			.unwrap_or_else(|error| panic!("create readonly directory: {error}"));
		std::fs::set_permissions(&readonly, std::fs::Permissions::from_mode(0o555))
			.unwrap_or_else(|error| panic!("protect readonly directory: {error}"));
		assert!(matches!(
			acquire_migration_lock(&readonly),
			Err(MigrationError::CreateDirectory { .. })
		));
		assert!(matches!(
			write_json_atomic(&readonly.join("nested/value.json"), &serde_json::json!({}),),
			Err(MigrationError::CreateDirectory { .. })
		));
		std::fs::set_permissions(&readonly, std::fs::Permissions::from_mode(0o755))
			.unwrap_or_else(|error| panic!("restore readonly directory: {error}"));
	}
	let lock_root = root.join("lock-root");
	std::fs::create_dir_all(lock_root.join("migrations/.lock"))
		.unwrap_or_else(|error| panic!("create directory lock: {error}"));
	assert!(matches!(
		acquire_migration_lock(&lock_root),
		Err(MigrationError::Lock { .. })
	));

	struct FailingSerialize;
	impl Serialize for FailingSerialize {
		fn serialize<S>(&self, _: S) -> Result<S::Ok, S::Error>
		where
			S: serde::Serializer,
		{
			Err(<S::Error as serde::ser::Error>::custom(
				"intentional failure",
			))
		}
	}
	assert!(matches!(
		write_json_atomic(&root.join("failing.json"), &FailingSerialize),
		Err(MigrationError::SerializeJson { .. })
	));
	assert!(matches!(
		write_atomic(&root.join("absent/target"), b"value"),
		Err(MigrationError::Write { .. })
	));
	let directory_target = root.join("directory-target");
	std::fs::create_dir(&directory_target)
		.unwrap_or_else(|error| panic!("create directory target: {error}"));
	assert!(matches!(
		write_atomic(&directory_target, b"value"),
		Err(MigrationError::Write { .. })
	));

	struct FailingIo;
	impl std::io::Write for FailingIo {
		fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
			Err(std::io::Error::other("intentional write failure"))
		}

		fn flush(&mut self) -> std::io::Result<()> {
			Ok(())
		}
	}
	impl std::io::Read for FailingIo {
		fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
			Err(std::io::Error::other("intentional read failure"))
		}
	}
	std::io::Write::flush(&mut FailingIo)
		.unwrap_or_else(|error| panic!("flush inert failing writer: {error}"));
	assert!(matches!(
		write_all(FailingIo, b"value", &root.join("logical")),
		Err(MigrationError::Write { .. })
	));
	assert!(matches!(
		hash_reader(&root.join("logical"), FailingIo),
		Err(MigrationError::Read { .. })
	));

	#[cfg(unix)]
	{
		use std::os::unix::fs::PermissionsExt as _;
		use std::os::unix::fs::symlink;

		let target = root.join("target");
		let linked = root.join("linked");
		std::fs::write(&target, b"target")
			.unwrap_or_else(|error| panic!("write link target: {error}"));
		symlink(&target, &linked).unwrap_or_else(|error| panic!("create link: {error}"));
		assert!(matches!(
			ensure_safe_path(&linked),
			Err(MigrationError::UnsafePath { .. })
		));

		let unreadable = root.join("unreadable");
		std::fs::write(&unreadable, b"secret")
			.unwrap_or_else(|error| panic!("write unreadable file: {error}"));
		std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o000))
			.unwrap_or_else(|error| panic!("protect unreadable file: {error}"));
		let result = hash_regular_file(&unreadable);
		std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o600))
			.unwrap_or_else(|error| panic!("restore unreadable file: {error}"));
		assert!(matches!(result, Err(MigrationError::Read { .. })));
	}
}

#[test]
fn draft_lifecycle_requires_creates_refreshes_and_removes_snapshots() {
	let fixture = migration_fixture();
	assert!(matches!(
		check_migrations(&fixture.root),
		Err(MigrationError::MissingSnapshot { .. })
	));

	let created = create_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("create migration history: {error}"));
	assert_eq!(created.created_contracts, ["account:1:01"]);
	let statuses = migration_status(&fixture.root)
		.unwrap_or_else(|error| panic!("read draft status: {error}"));
	assert_eq!(statuses.len(), 1);
	assert_eq!(statuses[0].current_version, 0);
	assert!(!statuses[0].published);
	assert!(!statuses[0].publication_pending);
	let metadata = idl_migration_metadata(&fixture.root)
		.unwrap_or_else(|error| panic!("read IDL metadata: {error}"))
		.expect("migration-aware project has IDL metadata");
	assert_eq!(metadata.version_type, MigrationVersionType::U8);
	assert_eq!(metadata.current_versions.get("account:1:01"), Some(&0));

	let unchanged = create_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("refresh unchanged draft: {error}"));
	assert_eq!(unchanged.unchanged_contracts, ["account:1:01"]);
	write_state_source(&fixture, "value: u64, enabled: bool");
	let updated = create_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("replace draft version zero: {error}"));
	assert_eq!(updated.updated_drafts, ["account:1:01@0"]);
	check_migrations(&fixture.root).unwrap_or_else(|error| panic!("check replaced draft: {error}"));

	std::fs::write(
		fixture.root.join("src/lib.rs"),
		format!("use pina::*;\ndeclare_id!(\"{}\");\n", fixture.program_id),
	)
	.unwrap_or_else(|error| panic!("remove migratable account: {error}"));
	assert!(matches!(
		check_migrations(&fixture.root),
		Err(MigrationError::ContractRemoved { .. })
	));
	assert!(matches!(
		create_migrations(&fixture.root),
		Err(MigrationError::ContractRemoved { .. })
	));
}

#[test]
fn discovery_snapshots_accounts_instructions_events_and_processes() {
	let fixture = migration_fixture();
	std::fs::write(
		fixture.root.join("src/lib.rs"),
		include_str!("../../../../examples/migrations_program/src/lib.rs"),
	)
	.unwrap_or_else(|error| panic!("write complete migration source: {error}"));
	let project = Project::discover(&fixture.root)
		.unwrap_or_else(|error| panic!("discover complete fixture: {error}"));
	let current = scan_current_contracts(&project, &MigrationAuto::all())
		.unwrap_or_else(|error| panic!("scan complete fixture: {error}"));
	assert_eq!(current.contracts.len(), 5);
	// The example's relay payload opts out explicitly; auto must not envelop it.
	assert!(
		current
			.opt_outs
			.iter()
			.any(|opt_out| opt_out.rust_name == "RelayInstruction"),
		"RelayInstruction must be reported as an explicit opt-out",
	);
	assert_eq!(
		current
			.contracts
			.iter()
			.filter(|contract| contract.identity.kind == ContractKind::Instruction)
			.count(),
		1
	);
	let instruction = current
		.contracts
		.iter()
		.find(|contract| contract.identity.kind == ContractKind::Instruction)
		.expect("instruction contract");
	assert_eq!(
		instruction
			.process
			.as_ref()
			.expect("process")
			.accounts
			.len(),
		7
	);

	let output = create_with_policy(&fixture, "true")
		.unwrap_or_else(|error| panic!("snapshot complete fixture: {error}"));
	assert_eq!(output.created_contracts.len(), 5);
	assert_eq!(output.auto, ["accounts", "instructions", "events"]);
	assert!(!fixture.root.join("build.rs").exists());
	let manifest = load_manifest(&fixture.root.join(MANIFEST_PATH))
		.unwrap_or_else(|error| panic!("read recorded manifest: {error}"))
		.expect("auto run writes a manifest");
	assert_eq!(manifest.auto, MigrationAuto::all());
	let unchanged = create_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("refresh auto fixture: {error}"));
	assert_eq!(unchanged.unchanged_contracts.len(), 5);
	check_migrations(&fixture.root).unwrap_or_else(|error| panic!("check auto fixture: {error}"));
}

#[test]
fn event_discovery_rejects_invalid_unresolved_and_duplicate_contracts() {
	let fixture = migration_fixture();
	let scan = |body: &str| {
		std::fs::write(
			fixture.root.join("src/lib.rs"),
			format!(
				"use pina::*;\ndeclare_id!(\"{}\");\n#[discriminator]\nenum EventKind {{ Value = \
				 1 }}\n{body}\n",
				fixture.program_id
			),
		)
		.unwrap_or_else(|error| panic!("write event source: {error}"));
		let project = Project::discover(&fixture.root)
			.unwrap_or_else(|error| panic!("discover event fixture: {error}"));
		scan_current_contracts(&project, &MigrationAuto::none())
	};

	let first = scan("#[event(migrations)] struct ValueEvent { value: u64 }")
		.map(|program| format!("Ok({} contracts)", program.contracts.len()))
		.map_err(|error| format!("Err({error})"));
	let failure = first.expect_err("an event without a discriminator argument must fail");
	assert!(
		failure.contains("missing `discriminator` argument"),
		"{failure}"
	);
	// An unresolved discriminator enum now fails during the shared parse
	// stage, before the migration scan can classify it as invalid history.
	let unresolved = scan(
		"#[event(discriminator = Missing::Value, migrations)] struct ValueEvent { value: u64 }",
	)
	.map(|program| format!("Ok({} contracts)", program.contracts.len()))
	.map_err(|error| format!("Err({error})"));
	let failure = unresolved.expect_err("an unresolved event discriminator must fail");
	assert!(failure.contains("Missing"), "{failure}");
	assert!(matches!(
		scan(
			"#[event(discriminator = EventKind::Value, migrations)] struct First { value: u64 \
			 }\n#[event(discriminator = EventKind::Value, migrations)] struct Second { value: u64 \
			 }"
		),
		Err(MigrationError::DuplicateIdentity { .. })
	));
}

#[test]
fn lifecycle_rejects_drift_configuration_changes_and_invalid_documents() {
	let fixture = migration_fixture();
	create_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("create baseline history: {error}"));
	write_state_source(&fixture, "value: u16");
	assert!(matches!(
		check_migrations(&fixture.root),
		Err(MigrationError::SchemaDrift { .. })
	));

	let manifest_path = fixture.root.join(MANIFEST_PATH);
	let mut manifest = load_manifest(&manifest_path)
		.unwrap_or_else(|error| panic!("read baseline manifest: {error}"))
		.expect("baseline manifest");
	manifest.program_id = "11111111111111111111111111111111".to_owned();
	write_json_atomic(&manifest_path, &manifest)
		.unwrap_or_else(|error| panic!("write mismatched program: {error}"));
	assert!(matches!(
		check_migrations(&fixture.root),
		Err(MigrationError::ProgramIdentityChanged { .. })
	));

	manifest.program_id = fixture.program_id.to_owned();
	write_json_atomic(&manifest_path, &manifest)
		.unwrap_or_else(|error| panic!("restore program identity: {error}"));

	std::fs::write(&manifest_path, b"not json")
		.unwrap_or_else(|error| panic!("corrupt manifest: {error}"));
	assert!(matches!(
		load_manifest(&manifest_path),
		Err(MigrationError::InvalidDocument { .. })
	));
	let publications = fixture.root.join(PUBLICATIONS_PATH);
	std::fs::write(&publications, b"not json")
		.unwrap_or_else(|error| panic!("corrupt ledger: {error}"));
	assert!(matches!(
		load_publication_ledger(&publications),
		Err(MigrationError::InvalidDocument { .. })
	));
}

#[test]
fn lifecycle_rejects_a_new_contract_without_a_snapshot() {
	let fixture = migration_fixture();
	create_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("create baseline history: {error}"));
	std::fs::write(
		fixture.root.join("src/lib.rs"),
		format!(
			"use pina::*;\ndeclare_id!(\"{}\");\n#[discriminator]\nenum Kind {{ State = 1, Other \
			 = 2 }}\n#[account(discriminator = Kind::State, migrations)]\nstruct State {{ value: \
			 u64 }}\n#[account(discriminator = Kind::Other, migrations)]\nstruct Other {{ value: \
			 u8 }}\n",
			fixture.program_id
		),
	)
	.unwrap_or_else(|error| panic!("add second contract: {error}"));
	assert!(matches!(
		check_migrations(&fixture.root),
		Err(MigrationError::MissingSnapshot { name, .. }) if name == "Other"
	));
}

#[test]
fn internal_contract_helpers_fail_closed_on_collisions_and_missing_values() {
	let identity = ContractIdentity::try_new(ContractKind::Account, 1, 1).unwrap();
	let contract = CurrentContract {
		identity,
		rust_name: "State".to_owned(),
		envelope: true,
		schema: schema(LayoutKind::Fixed, &[("value", "u64")]),
		process: None,
	};
	let mut contracts = BTreeMap::new();
	insert_current(&mut contracts, contract.clone())
		.unwrap_or_else(|error| panic!("insert first contract: {error}"));
	assert!(matches!(
		insert_current(&mut contracts, contract),
		Err(MigrationError::DuplicateIdentity { .. })
	));
	assert!(
		resolve_discriminator(
			&std::collections::HashMap::new(),
			"Kind",
			"State",
			"account"
		)
		.is_err()
	);

	let instruction = InstructionIr {
		name: "update".to_owned(),
		rust_name: "UpdateInstruction".to_owned(),
		accounts: vec![
			crate::ir::InstructionAccountIr {
				name: "program".to_owned(),
				is_writable: false,
				is_signer: false,
				is_optional: false,
				default_value: Some(DefaultValueIr::ProgramId("program".to_owned())),
				is_pda: false,
				pda_name: None,
				docs: vec![],
				constraints: vec![],
			},
			crate::ir::InstructionAccountIr {
				name: "authority".to_owned(),
				is_writable: false,
				is_signer: false,
				is_optional: false,
				default_value: Some(DefaultValueIr::PublicKey("address".to_owned())),
				is_pda: false,
				pda_name: None,
				docs: vec![],
				constraints: vec![],
			},
		],
		arguments: vec![],
		discriminator: DiscriminatorIr {
			value: 2,
			repr_size: 1,
		},
		docs: vec![],
	};
	let process = process_contract(&instruction);
	assert_eq!(
		process.accounts[0].default_value.as_deref(),
		Some("program:program")
	);
	assert_eq!(
		process.accounts[1].default_value.as_deref(),
		Some("publicKey:address")
	);
}

/// The width sizes every enveloped contract, so `--version-type` rewrites
/// it while every history is still a draft and refuses once published.
#[test]
fn the_version_type_changes_only_while_nothing_is_published() {
	let fixture = publication_fixture();
	let widen = |version_type| {
		let mut answers = MigrationAnswers::default();
		answers.set_policy(None, Some(version_type));
		create_migrations_with_answers(&fixture.root, &answers)
	};

	let output =
		widen(MigrationVersionType::U16).unwrap_or_else(|error| panic!("widen a draft: {error}"));
	assert_eq!(output.previous_version_type, Some(MigrationVersionType::U8));
	assert_eq!(output.version_type, MigrationVersionType::U16);
	assert_eq!(
		read_manifest(&fixture).version_type,
		MigrationVersionType::U16
	);

	// Asking for the recorded width changes nothing.
	let unchanged =
		widen(MigrationVersionType::U16).unwrap_or_else(|error| panic!("keep the width: {error}"));
	assert_eq!(unchanged.previous_version_type, None);

	publish_current(&fixture);
	let error = widen(MigrationVersionType::U32).expect_err("a published width is frozen");
	assert!(
		matches!(error, MigrationError::VersionTypeFrozen { .. }),
		"{error:?}"
	);
	assert!(error.to_string().contains("frozen as u16"), "{error}");
}

#[test]
fn non_migratable_projects_have_no_idl_migration_metadata() {
	let fixture = migration_fixture();
	std::fs::write(
		fixture.root.join("src/lib.rs"),
		format!("use pina::*;\ndeclare_id!(\"{}\");\n", fixture.program_id),
	)
	.unwrap_or_else(|error| panic!("write ordinary source: {error}"));
	std::fs::remove_file(fixture.root.join(PUBLICATIONS_PATH))
		.unwrap_or_else(|error| panic!("remove empty ledger: {error}"));
	assert!(
		idl_migration_metadata(&fixture.root)
			.unwrap_or_else(|error| panic!("read ordinary metadata: {error}"))
			.is_none()
	);
}

#[test]
fn create_rebinds_only_an_unpublished_history_to_a_new_program_id() {
	const NEW_PROGRAM_ID: &str = "11111111111111111111111111111111";
	let rewrite = |fixture: &PublicationFixture| {
		let source = std::fs::read_to_string(fixture.root.join("src/lib.rs"))
			.unwrap_or_else(|error| panic!("read source: {error}"));
		std::fs::write(
			fixture.root.join("src/lib.rs"),
			source.replace(fixture.program_id, NEW_PROGRAM_ID),
		)
		.unwrap_or_else(|error| panic!("rewrite program id: {error}"));
	};

	let draft = publication_fixture();
	assert_eq!(
		recorded_program_id(&draft.root).as_deref(),
		Some(draft.program_id)
	);
	rewrite(&draft);
	assert!(matches!(
		check_migrations(&draft.root),
		Err(MigrationError::ProgramIdentityChanged { .. })
	));
	let output = create_migrations(&draft.root)
		.unwrap_or_else(|error| panic!("rebind unpublished history: {error}"));
	assert_eq!(
		output.rebound_from_program_id.as_deref(),
		Some(draft.program_id)
	);
	assert_eq!(
		recorded_program_id(&draft.root).as_deref(),
		Some(NEW_PROGRAM_ID)
	);
	check_migrations(&draft.root).unwrap_or_else(|error| panic!("check rebound history: {error}"));
	let repeated = create_migrations(&draft.root)
		.unwrap_or_else(|error| panic!("repeat rebound create: {error}"));
	assert_eq!(repeated.rebound_from_program_id, None);

	let published = publication_fixture();
	let digest: [u8; 32] = Sha256::digest(b"artifact").into();
	begin_publication(
		&published.root,
		"devnet",
		"https://api.devnet.solana.com",
		published.program_id,
		&published.artifact,
		digest,
	)
	.unwrap_or_else(|error| panic!("begin publication: {error}"));
	rewrite(&published);
	let error = create_migrations(&published.root)
		.expect_err("a pending deployment pins the program identity");
	assert!(matches!(
		error,
		MigrationError::ProgramIdentityChanged { .. }
	));
	assert!(
		error
			.to_string()
			.contains("restore the original `declare_id!`")
	);
	assert!(recorded_program_id(&published.root.join("missing")).is_none());
}

#[test]
fn unsent_publication_is_discarded_only_when_fresh_and_exact() {
	let fixture = publication_fixture();
	let digest: [u8; 32] = Sha256::digest(b"artifact").into();
	let begin = || {
		begin_publication_attempt(
			&fixture.root,
			"devnet",
			"https://api.devnet.solana.com",
			fixture.program_id,
			&fixture.artifact,
			digest,
		)
		.unwrap_or_else(|error| panic!("begin publication: {error}"))
		.expect("migration-aware fixture has a pending publication")
	};
	let fresh = begin();
	assert!(fresh.fresh);
	let resumed = begin();
	assert!(!resumed.fresh, "a retained record must never read as fresh");
	assert_eq!(resumed.pending, fresh.pending);

	let mut other = fresh.pending.clone();
	other.cluster = "testnet".to_owned();
	assert!(
		!discard_unsent_publication(&fixture.root, &other)
			.unwrap_or_else(|error| panic!("discard mismatched record: {error}")),
		"a different pending record must be left in place"
	);
	assert!(
		load_publication_ledger(&fixture.root.join(PUBLICATIONS_PATH))
			.unwrap_or_else(|error| panic!("reload ledger: {error}"))
			.pending
			.is_some()
	);

	assert!(
		discard_unsent_publication(&fixture.root, &fresh.pending)
			.unwrap_or_else(|error| panic!("discard exact record: {error}"))
	);
	let ledger = load_publication_ledger(&fixture.root.join(PUBLICATIONS_PATH))
		.unwrap_or_else(|error| panic!("reload discarded ledger: {error}"));
	assert!(ledger.pending.is_none());
	assert!(ledger.receipts.is_empty());
	assert!(!ledger.version_is_frozen("account:1:01", 0));
	assert!(begin().fresh, "a discarded record leaves nothing to resume");
}

#[test]
fn publication_records_exact_artifact_and_freezes_current_versions() {
	let fixture = publication_fixture();
	let digest: [u8; 32] = Sha256::digest(b"artifact").into();
	let pending = begin_publication(
		&fixture.root,
		"devnet",
		"https://api.devnet.solana.com",
		fixture.program_id,
		&fixture.artifact,
		digest,
	)
	.unwrap_or_else(|error| panic!("begin publication: {error}"))
	.expect("migration-aware fixture has a pending publication");
	assert_eq!(pending.versions.get("account:1:01").copied(), Some(0));
	let repeated = begin_publication(
		&fixture.root,
		"devnet",
		"https://api.devnet.solana.com",
		fixture.program_id,
		&fixture.artifact,
		digest,
	)
	.unwrap_or_else(|error| panic!("resume publication: {error}"));
	assert_eq!(repeated, Some(pending.clone()));
	let conflicting = begin_publication(
		&fixture.root,
		"testnet",
		"https://api.testnet.solana.com",
		fixture.program_id,
		&fixture.artifact,
		digest,
	);
	assert!(matches!(
		conflicting,
		Err(MigrationError::PublicationPending { .. })
	));

	let rejected = record_publication(
		&fixture.root,
		"devnet",
		"https://api.devnet.solana.com",
		fixture.program_id,
		&fixture.artifact,
		[9; 32],
	);
	assert!(matches!(
		rejected,
		Err(MigrationError::PublicationArtifactChanged { .. })
	));
	let ledger = load_publication_ledger(&fixture.root.join(PUBLICATIONS_PATH))
		.unwrap_or_else(|error| panic!("reload pending publication: {error}"));
	assert!(ledger.pending.is_some());
	assert!(ledger.version_is_frozen("account:1:01", 0));
	assert!(!ledger.ever_published("account:1:01", 0));
	let statuses = migration_status(&fixture.root)
		.unwrap_or_else(|error| panic!("read pending status: {error}"));
	assert!(statuses[0].publication_pending);
	std::fs::write(
		fixture.root.join("src/lib.rs"),
		format!(
			"use pina::*;\ndeclare_id!(\"{}\");\n#[discriminator]\nenum Kind {{ State = 1 \
			 }}\n#[account(discriminator = Kind::State, migrations)]\nstruct State {{ value: u64, \
			 enabled: bool }}\n",
			fixture.program_id
		),
	)
	.unwrap_or_else(|error| panic!("change source during pending deployment: {error}"));
	let advanced = create_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("advance frozen pending version: {error}"));
	assert_eq!(advanced.advanced_versions, ["account:1:01@1"]);
	let resumed = begin_publication(
		&fixture.root,
		"devnet",
		"https://api.devnet.solana.com",
		fixture.program_id,
		&fixture.artifact,
		digest,
	)
	.unwrap_or_else(|error| panic!("resume exact pending publication: {error}"));
	assert_eq!(resumed, Some(pending));

	let receipt = record_publication(
		&fixture.root,
		"devnet",
		"https://api.devnet.solana.com",
		fixture.program_id,
		&fixture.artifact,
		digest,
	)
	.unwrap_or_else(|error| panic!("record publication: {error}"))
	.expect("migration-aware fixture has a receipt");

	assert_eq!(receipt.executable_sha256, hex_digest(digest));
	assert_eq!(receipt.versions.get("account:1:01").copied(), Some(0));
	let ledger = load_publication_ledger(&fixture.root.join(PUBLICATIONS_PATH))
		.unwrap_or_else(|error| panic!("reload publication: {error}"));
	assert!(ledger.pending.is_none());
	assert!(ledger.ever_published("account:1:01", 0));
	assert_eq!(ledger.receipts.len(), 1);

	write_state_source(&fixture, "value: u64, enabled: bool, count: u16");
	let refreshed = create_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("replace unpublished version one: {error}"));
	assert_eq!(refreshed.updated_drafts, ["account:1:01@1"]);
	check_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("check refreshed version one: {error}"));
}

#[test]
fn publication_rejects_mismatched_programs_artifacts_and_attempts() {
	let digest: [u8; 32] = Sha256::digest(b"artifact").into();

	let fixture = publication_fixture();
	assert!(matches!(
		begin_publication(
			&fixture.root,
			"devnet",
			"https://api.devnet.solana.com",
			"11111111111111111111111111111111",
			&fixture.artifact,
			digest,
		),
		Err(MigrationError::PublicationProgramMismatch { .. })
	));
	assert!(matches!(
		begin_publication(
			&fixture.root,
			"devnet",
			"https://api.devnet.solana.com",
			fixture.program_id,
			&fixture.artifact,
			[7; 32],
		),
		Err(MigrationError::PublicationArtifactChanged { .. })
	));

	begin_publication(
		&fixture.root,
		"devnet",
		"https://api.devnet.solana.com",
		fixture.program_id,
		&fixture.artifact,
		digest,
	)
	.unwrap_or_else(|error| panic!("begin exact publication: {error}"));
	std::fs::write(&fixture.artifact, b"swapped artifact")
		.unwrap_or_else(|error| panic!("swap pending artifact: {error}"));
	assert!(matches!(
		begin_publication(
			&fixture.root,
			"devnet",
			"https://api.devnet.solana.com",
			fixture.program_id,
			&fixture.artifact,
			digest,
		),
		Err(MigrationError::PublicationArtifactChanged { .. })
	));
	std::fs::write(&fixture.artifact, b"artifact")
		.unwrap_or_else(|error| panic!("restore pending artifact: {error}"));
	assert!(matches!(
		record_publication(
			&fixture.root,
			"testnet",
			"https://api.testnet.solana.com",
			fixture.program_id,
			&fixture.artifact,
			digest,
		),
		Err(MigrationError::MissingPendingPublication)
	));

	let missing_manifest = publication_fixture();
	begin_publication(
		&missing_manifest.root,
		"devnet",
		"https://api.devnet.solana.com",
		missing_manifest.program_id,
		&missing_manifest.artifact,
		digest,
	)
	.unwrap_or_else(|error| panic!("begin publication before removal: {error}"));
	std::fs::remove_file(missing_manifest.root.join(MANIFEST_PATH))
		.unwrap_or_else(|error| panic!("remove pending manifest: {error}"));
	assert!(matches!(
		begin_publication(
			&missing_manifest.root,
			"devnet",
			"https://api.devnet.solana.com",
			missing_manifest.program_id,
			&missing_manifest.artifact,
			digest,
		),
		Err(MigrationError::InvalidHistory(_))
	));

	let record_without_manifest = publication_fixture();
	std::fs::remove_file(record_without_manifest.root.join(MANIFEST_PATH))
		.unwrap_or_else(|error| panic!("remove record manifest: {error}"));
	assert!(matches!(
		record_publication(
			&record_without_manifest.root,
			"devnet",
			"https://api.devnet.solana.com",
			record_without_manifest.program_id,
			&record_without_manifest.artifact,
			digest,
		),
		Err(MigrationError::InvalidHistory(_))
	));

	let wrong_record_program = publication_fixture();
	assert!(matches!(
		record_publication(
			&wrong_record_program.root,
			"devnet",
			"https://api.devnet.solana.com",
			"11111111111111111111111111111111",
			&wrong_record_program.artifact,
			digest,
		),
		Err(MigrationError::PublicationProgramMismatch { .. })
	));
}

#[test]
fn missing_ledger_with_advanced_versions_fails_closed() {
	let fixture = publication_fixture();
	publish_current(&fixture);

	// Advance to a draft v1 on top of the published v0.
	let advanced_schema = schema(LayoutKind::Fixed, &[("value", "u64"), ("enabled", "bool")]);
	let identity = ContractIdentity::try_new(ContractKind::Account, 1, 1).unwrap();
	let mut advanced =
		MigrationManifest::new(fixture.program_id.to_owned(), MigrationVersionType::U8);
	let base = schema(LayoutKind::Fixed, &[("value", "u64")]);
	let transition = Transition {
		mode: TransitionMode::Automatic,
		renames: Vec::new(),
		implementation_sha256: None,
	};
	advanced.contracts.insert(
		identity.key(),
		ContractHistory {
			identity,
			rust_name: "State".to_owned(),
			envelope: true,
			versions: vec![
				SchemaVersion {
					schema: base,
					process: None,
					transition: None,
				},
				SchemaVersion {
					schema: advanced_schema,
					process: None,
					transition: Some(transition),
				},
			],
		},
	);
	advanced
		.validate()
		.unwrap_or_else(|error| panic!("advanced manifest must be internally valid: {error}"));
	std::fs::write(
		fixture.root.join(MANIFEST_PATH),
		serde_json::to_vec_pretty(&advanced)
			.unwrap_or_else(|error| panic!("serialize manifest: {error}")),
	)
	.unwrap_or_else(|error| panic!("write manifest: {error}"));

	// Losing the ledger must fail closed instead of unfreezing history:
	// without this check `create` would rewrite published v1 in place.
	std::fs::remove_file(fixture.root.join(PUBLICATIONS_PATH))
		.unwrap_or_else(|error| panic!("remove ledger: {error}"));
	let rejection = check_migrations(&fixture.root)
		.expect_err("a missing ledger with advanced versions must fail closed");
	assert!(
		format!("{rejection:?}").contains("publication ledger is missing"),
		"unexpected rejection: {rejection:?}"
	);
}

#[test]
fn reconcile_preserves_publications_committed_before_it_acquires_the_lock() {
	let fixture = publication_fixture();
	let digest = hash_regular_file(&fixture.artifact)
		.unwrap_or_else(|error| panic!("hash fixture artifact: {error:?}"));
	begin_publication(
		&fixture.root,
		"devnet",
		"https://api.devnet.solana.com",
		fixture.program_id,
		&fixture.artifact,
		digest,
	)
	.unwrap_or_else(|error| panic!("begin publication: {error:?}"));

	let lock = acquire_migration_lock(&fixture.root)
		.unwrap_or_else(|error| panic!("lock publication transaction: {error:?}"));
	let (sender, receiver) = std::sync::mpsc::channel();
	let root = fixture.root.clone();
	let reconciliation = std::thread::spawn(move || {
		BEFORE_MIGRATION_LOCK.with(|notification| notification.set(Some(sender)));
		reconcile_publication(&root, true)
	});
	receiver
		.recv_timeout(std::time::Duration::from_secs(10))
		.unwrap_or_else(|error| panic!("reconciliation must reach the held lock: {error}"));

	// Commit the first deployment and stage a second while reconciliation is
	// blocked. It must read this state only after our transaction releases the lock.
	let path = fixture.root.join(PUBLICATIONS_PATH);
	let mut ledger =
		load_publication_ledger(&path).unwrap_or_else(|error| panic!("load ledger: {error:?}"));
	let mut pending = ledger
		.pending
		.take()
		.unwrap_or_else(|| panic!("pending deployment"));
	let committed = pina_abi::PublicationReceipt {
		rpc_url: pending.rpc_url.clone(),
		executable_sha256: pending.executable_sha256.clone(),
		versions: pending.versions.clone(),
		freezes: true,
		abandoned: false,
		environment: None,
	};
	for (contract, pins) in &pending.pins {
		ledger.frozen.insert(contract.clone(), pins.clone());
	}
	ledger.receipts.push(committed.clone());
	pending.cluster = "testnet".to_owned();
	pending.rpc_url = "https://api.testnet.solana.com".to_owned();
	let latest = pending.clone();
	ledger.pending = Some(pending);
	write_json_atomic(&path, &ledger)
		.unwrap_or_else(|error| panic!("commit newer ledger: {error:?}"));
	drop(lock);

	let output = reconciliation
		.join()
		.unwrap_or_else(|error| panic!("reconciliation thread: {error:?}"))
		.unwrap_or_else(|error| panic!("reconcile latest deployment: {error:?}"));
	assert!(output.abandoned);
	let ledger =
		load_publication_ledger(&path).unwrap_or_else(|error| panic!("reload ledger: {error:?}"));
	assert!(ledger.pending.is_none());
	assert_eq!(
		ledger.receipts,
		vec![
			committed,
			pina_abi::PublicationReceipt {
				rpc_url: latest.rpc_url,
				executable_sha256: latest.executable_sha256,
				versions: latest.versions,
				freezes: true,
				abandoned: true,
				environment: None,
			},
		]
	);
}

#[test]
fn reconcile_fails_before_reading_state_when_it_cannot_lock() {
	let fixture = publication_fixture();
	std::fs::create_dir(fixture.root.join("migrations/.lock"))
		.unwrap_or_else(|error| panic!("block migration lock: {error}"));
	std::fs::write(fixture.root.join(MANIFEST_PATH), b"invalid manifest")
		.unwrap_or_else(|error| panic!("write incomplete transaction: {error}"));

	for abandon in [false, true] {
		assert!(matches!(
			reconcile_publication(&fixture.root, abandon),
			Err(MigrationError::Lock { .. })
		));
	}
}

#[test]
fn reconcile_reports_and_abandons_pending_deployments() {
	let fixture = publication_fixture();
	let digest: [u8; 32] = Sha256::digest(
		std::fs::read(&fixture.artifact)
			.unwrap_or_else(|error| panic!("read fixture artifact: {error}")),
	)
	.into();
	begin_publication(
		&fixture.root,
		"devnet",
		"https://api.devnet.solana.com",
		fixture.program_id,
		&fixture.artifact,
		digest,
	)
	.unwrap_or_else(|error| panic!("begin publication: {error}"));

	// Inspection reports the exact deployment that must be resumed and
	// keeps the pending record.
	let report = reconcile_publication(&fixture.root, false)
		.unwrap_or_else(|error| panic!("inspect pending: {error:?}"));
	assert!(!report.no_pending && !report.abandoned);
	assert_eq!(report.cluster.as_deref(), Some("devnet"));
	assert_eq!(
		report.rpc_url.as_deref(),
		Some("https://api.devnet.solana.com")
	);
	assert_eq!(report.program_id.as_deref(), Some(fixture.program_id));
	assert!(report.executable_sha256.is_some());
	let ledger = load_publication_ledger(&fixture.root.join(PUBLICATIONS_PATH))
		.unwrap_or_else(|error| panic!("load ledger: {error:?}"));
	assert!(ledger.pending.is_some());

	// Abandonment converts the pending record into a receipt that still
	// freezes the pinned versions.
	let abandoned = reconcile_publication(&fixture.root, true)
		.unwrap_or_else(|error| panic!("abandon pending: {error:?}"));
	assert!(abandoned.abandoned);
	let ledger = load_publication_ledger(&fixture.root.join(PUBLICATIONS_PATH))
		.unwrap_or_else(|error| panic!("load ledger: {error:?}"));
	assert!(ledger.pending.is_none());
	assert_eq!(ledger.receipts.len(), 1);
	assert!(ledger.receipts[0].abandoned);
	assert!(ledger.version_is_frozen("account:1:01", 0));

	// A different deployment is no longer blocked by the pending record.
	let pending = begin_publication(
		&fixture.root,
		"testnet",
		"https://api.testnet.solana.com",
		fixture.program_id,
		&fixture.artifact,
		digest,
	)
	.unwrap_or_else(|error| panic!("new publication after abandon: {error:?}"))
	.expect("abandonment unblocks new deployments");
	assert_eq!(pending.cluster, "testnet");

	let settled = reconcile_publication(&fixture.root, false)
		.unwrap_or_else(|error| panic!("reconcile again: {error:?}"));
	assert!(!settled.no_pending);

	reconcile_publication(&fixture.root, true)
		.unwrap_or_else(|error| panic!("cleanup abandon: {error:?}"));
	let empty = reconcile_publication(&fixture.root, false)
		.unwrap_or_else(|error| panic!("final reconcile: {error:?}"));
	assert!(empty.no_pending);
}

#[test]
fn receipts_pin_published_schema_hashes() {
	let fixture = publication_fixture();
	publish_current(&fixture);
	let ledger = load_publication_ledger(&fixture.root.join(PUBLICATIONS_PATH))
		.unwrap_or_else(|error| panic!("load ledger: {error:?}"));

	// Rewrite the published version zero with a different schema and
	// recompute every internal hash, so contract validation alone accepts
	// the document. Only the ledger's frozen pin table can detect it.
	let tampered_schema = schema(LayoutKind::Fixed, &[("value", "u32")]);
	let mut tampered =
		MigrationManifest::new(fixture.program_id.to_owned(), MigrationVersionType::U8);
	let identity = ContractIdentity::try_new(ContractKind::Account, 1, 1).unwrap();
	tampered.contracts.insert(
		identity.key(),
		ContractHistory {
			identity,
			rust_name: "State".to_owned(),
			envelope: true,
			versions: vec![SchemaVersion {
				schema: tampered_schema,
				process: None,
				transition: None,
			}],
		},
	);
	tampered
		.validate()
		.unwrap_or_else(|error| panic!("coherent tamper must pass manifest validation: {error}"));

	// A ledger without frozen pins for a freezing receipt fails validation.
	let mut unpinned = ledger.clone();
	unpinned.frozen.clear();
	let rejection = validate_ledger_for_manifest(&unpinned, &tampered)
		.expect_err("unpinned receipts must not accept rewritten published schemas");
	assert!(
		format!("{rejection:?}").contains("missing from `frozen`"),
		"unexpected rejection: {rejection:?}"
	);

	// The frozen table records the schema that actually shipped and
	// rejects the coherent rewrite.
	let rejection = validate_ledger_for_manifest(&ledger, &tampered)
		.expect_err("pinned receipts must reject rewritten published schemas");
	assert!(
		format!("{rejection:?}").contains("pinned schema"),
		"unexpected rejection: {rejection:?}"
	);

	// The untouched manifest still validates against its own receipt.
	let manifest = load_manifest(&fixture.root.join(MANIFEST_PATH))
		.unwrap_or_else(|error| panic!("load manifest: {error:?}"))
		.expect("fixture manifest");
	assert!(validate_ledger_for_manifest(&ledger, &manifest).is_ok());
}

#[test]
fn ledger_binding_rejects_wrong_unknown_and_future_contracts() {
	let fixture = publication_fixture();
	let digest: [u8; 32] = Sha256::digest(b"artifact").into();
	begin_publication(
		&fixture.root,
		"devnet",
		"https://api.devnet.solana.com",
		fixture.program_id,
		&fixture.artifact,
		digest,
	)
	.unwrap_or_else(|error| panic!("begin publication: {error}"));
	let pending_ledger = load_publication_ledger(&fixture.root.join(PUBLICATIONS_PATH))
		.unwrap_or_else(|error| panic!("read pending ledger: {error}"));
	let manifest = load_manifest(&fixture.root.join(MANIFEST_PATH))
		.unwrap_or_else(|error| panic!("read manifest: {error}"))
		.expect("fixture manifest");

	let mut unknown = pending_ledger.clone();
	let pending_unknown = unknown.pending.as_mut().expect("pending");
	pending_unknown.versions = BTreeMap::from([("account:1:ff".to_owned(), 0)]);
	pending_unknown.pins = BTreeMap::from([("account:1:ff".to_owned(), pinned_history(1))]);
	assert!(validate_ledger_for_manifest(&unknown, &manifest).is_err());

	let mut future = pending_ledger.clone();
	let pending_future = future.pending.as_mut().expect("pending");
	pending_future.versions.insert("account:1:01".to_owned(), 1);
	pending_future
		.pins
		.insert("account:1:01".to_owned(), pinned_history(2));
	assert!(validate_ledger_for_manifest(&future, &manifest).is_err());

	record_publication(
		&fixture.root,
		"devnet",
		"https://api.devnet.solana.com",
		fixture.program_id,
		&fixture.artifact,
		digest,
	)
	.unwrap_or_else(|error| panic!("record publication: {error}"));
	let receipt_ledger = load_publication_ledger(&fixture.root.join(PUBLICATIONS_PATH))
		.unwrap_or_else(|error| panic!("read receipt ledger: {error}"));

	let mut unknown = receipt_ledger.clone();
	unknown.receipts[0].versions = BTreeMap::from([("account:1:ff".to_owned(), 0)]);
	unknown.frozen = BTreeMap::from([("account:1:ff".to_owned(), pinned_history(1))]);
	assert!(validate_ledger_for_manifest(&unknown, &manifest).is_err());

	let mut future = receipt_ledger;
	future.receipts[0]
		.versions
		.insert("account:1:01".to_owned(), 1);
	future
		.frozen
		.insert("account:1:01".to_owned(), pinned_history(2));
	assert!(validate_ledger_for_manifest(&future, &manifest).is_err());
}

/// A well-formed pinned history of `count` versions with placeholder hashes.
fn pinned_history(count: usize) -> Vec<PublishedSchema> {
	(0..count)
		.map(|version| {
			PublishedSchema {
				schema_sha256: "c".repeat(64),
				process_sha256: None,
				process_accounts: None,
				transition_sha256: (version > 0).then(|| "d".repeat(64)),
			}
		})
		.collect()
}

#[test]
fn transition_files_fail_closed_before_and_after_publication() {
	let fixture = publication_fixture();
	publish_current(&fixture);
	write_state_source(&fixture, "value: u32");
	let generated = create_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("generate manual transition: {error}"));
	let path = generated.manual_transitions[0].clone();
	assert!(matches!(
		check_migrations(&fixture.root),
		Err(MigrationError::ManualTransitionIncomplete { .. })
	));

	std::fs::write(&path, "pub(crate) fn migrate(_: &mut [u8]) {}\n")
		.unwrap_or_else(|error| panic!("complete manual transition: {error}"));
	assert!(matches!(
		check_migrations(&fixture.root),
		Err(MigrationError::TransitionDrift { .. })
	));
	let refreshed = create_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("refresh manual hash: {error}"));
	assert_eq!(refreshed.updated_drafts, ["account:1:01@1"]);
	check_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("check completed transition: {error}"));
	let unchanged = create_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("keep matching draft hash: {error}"));
	assert_eq!(unchanged.unchanged_contracts, ["account:1:01"]);

	publish_current(&fixture);
	std::fs::write(&path, "pub(crate) fn migrate(_: &mut [u8]) { panic!() }\n")
		.unwrap_or_else(|error| panic!("tamper frozen transition: {error}"));
	assert!(matches!(
		check_migrations(&fixture.root),
		Err(MigrationError::FrozenImplementationChanged { .. })
	));
	assert!(matches!(
		create_migrations(&fixture.root),
		Err(MigrationError::FrozenImplementationChanged { .. })
	));

	let auto_only = publication_fixture();
	publish_current(&auto_only);
	write_state_source(&auto_only, "value: u64, enabled: bool");
	let auto_out = create_migrations(&auto_only.root)
		.unwrap_or_else(|error| panic!("generate automatic transition: {error}"));
	let auto_manifest = load_manifest(&auto_out.manifest)
		.unwrap_or_else(|error| panic!("read auto manifest: {error}"))
		.expect("auto manifest");
	let auto_transition = auto_manifest.contracts["account:1:01"].versions[1]
		.transition
		.as_ref()
		.expect("automatic transition");
	assert_eq!(auto_transition.mode, TransitionMode::Automatic);
	assert!(auto_transition.implementation_sha256.is_none());
	let auto_path = transition_path(
		&Project::discover(&auto_only.root).expect("discover fixture"),
		&auto_manifest.contracts["account:1:01"].identity,
		0,
		1,
	);
	assert!(!auto_path.exists());
	check_migrations(&auto_only.root).unwrap_or_else(|error| panic!("check automatic: {error}"));

	let missing = publication_fixture();
	publish_current(&missing);
	write_state_source(&missing, "value: u32");
	let generated = create_migrations(&missing.root)
		.unwrap_or_else(|error| panic!("generate manual transition: {error}"));
	let manifest = load_manifest(&generated.manifest)
		.unwrap_or_else(|error| panic!("read generated manifest: {error}"))
		.expect("generated manifest");
	let transition = manifest.contracts["account:1:01"].versions[1]
		.transition
		.as_ref()
		.expect("generated transition");
	assert_eq!(transition.mode, TransitionMode::Manual);
	// The transition sits on `versions[1]`, so it converts v0 into v1.
	let path = transition_path(
		&Project::discover(&missing.root).expect("discover fixture"),
		&manifest.contracts["account:1:01"].identity,
		0,
		1,
	);
	std::fs::write(&path, [0xff])
		.unwrap_or_else(|error| panic!("write invalid transition text: {error}"));
	assert!(matches!(
		check_migrations(&missing.root),
		Err(MigrationError::Read { .. })
	));
	std::fs::remove_file(&path).unwrap_or_else(|error| panic!("remove transition: {error}"));
	assert!(matches!(
		check_migrations(&missing.root),
		Err(MigrationError::MissingTransition { .. })
	));
	assert!(matches!(
		create_migrations(&missing.root),
		Err(MigrationError::MissingTransition { .. })
	));
	assert!(matches!(
		hash_transition_file(&path),
		Err(MigrationError::Read { .. })
	));

	let mut incomplete = manifest.contracts["account:1:01"].clone();
	incomplete.versions[1].transition = None;
	assert!(matches!(
		verify_transition_files(
			&missing.root,
			&PublicationLedger::default(),
			"account:1:01",
			&incomplete,
		),
		Err(MigrationError::InvalidHistory(_))
	));
}

struct PublicationFixture {
	_temp: TempDir,
	root: PathBuf,
	artifact: PathBuf,
	program_id: &'static str,
}

fn migration_fixture() -> PublicationFixture {
	const PROGRAM_ID: &str = "GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS";
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp fixture: {error}"));
	let root = std::fs::canonicalize(temp.path())
		.unwrap_or_else(|error| panic!("canonical fixture: {error}"));
	std::fs::create_dir_all(root.join("src"))
		.unwrap_or_else(|error| panic!("create source: {error}"));
	std::fs::create_dir_all(root.join("migrations"))
		.unwrap_or_else(|error| panic!("create migrations: {error}"));
	std::fs::write(
		root.join("Cargo.toml"),
		"[package]\nname = \"publication_fixture\"\nversion = \"0.0.0\"\nedition = \
		 \"2024\"\n[lib]\npath = \"src/lib.rs\"\n",
	)
	.unwrap_or_else(|error| panic!("write cargo manifest: {error}"));
	std::fs::write(
		root.join("src/lib.rs"),
		format!(
			"use pina::*;\ndeclare_id!(\"{PROGRAM_ID}\");\n#[discriminator]\nenum Kind {{ State = \
			 1 }}\n#[account(discriminator = Kind::State, migrations)]\nstruct State {{ value: \
			 u64 }}\n"
		),
	)
	.unwrap_or_else(|error| panic!("write source: {error}"));
	std::fs::write(
		root.join(PUBLICATIONS_PATH),
		serde_json::to_vec_pretty(&PublicationLedger::default())
			.unwrap_or_else(|error| panic!("serialize publications: {error}")),
	)
	.unwrap_or_else(|error| panic!("write publications: {error}"));
	let artifact = root.join("program.so");
	std::fs::write(&artifact, b"artifact")
		.unwrap_or_else(|error| panic!("write artifact: {error}"));

	PublicationFixture {
		_temp: temp,
		root,
		artifact,
		program_id: PROGRAM_ID,
	}
}

fn publication_fixture() -> PublicationFixture {
	published_fixture_with(&[("value", "u64")])
}

fn published_fixture_with(fields: &[(&str, &str)]) -> PublicationFixture {
	let fixture = migration_fixture();
	let identity = ContractIdentity::try_new(ContractKind::Account, 1, 1).unwrap();
	let schema = schema(LayoutKind::Fixed, fields);
	let mut manifest =
		MigrationManifest::new(fixture.program_id.to_owned(), MigrationVersionType::U8);
	manifest.contracts.insert(
		identity.key(),
		ContractHistory {
			identity,
			rust_name: "State".to_owned(),
			envelope: true,
			versions: vec![SchemaVersion {
				schema,
				process: None,
				transition: None,
			}],
		},
	);
	std::fs::write(
		fixture.root.join(MANIFEST_PATH),
		serde_json::to_vec_pretty(&manifest)
			.unwrap_or_else(|error| panic!("serialize manifest: {error:?}")),
	)
	.unwrap_or_else(|error| panic!("write manifest: {error:?}"));
	let source_fields = fields
		.iter()
		.map(|(name, rust_type)| format!("{name}: {rust_type}"))
		.collect::<Vec<_>>()
		.join(", ");
	write_state_source(&fixture, &source_fields);
	fixture
}

fn publish_current(fixture: &PublicationFixture) {
	let digest: [u8; 32] = Sha256::digest(
		std::fs::read(&fixture.artifact)
			.unwrap_or_else(|error| panic!("read fixture artifact: {error}")),
	)
	.into();
	begin_publication(
		&fixture.root,
		"devnet",
		"https://api.devnet.solana.com",
		fixture.program_id,
		&fixture.artifact,
		digest,
	)
	.unwrap_or_else(|error| panic!("begin fixture publication: {error}"));
	record_publication(
		&fixture.root,
		"devnet",
		"https://api.devnet.solana.com",
		fixture.program_id,
		&fixture.artifact,
		digest,
	)
	.unwrap_or_else(|error| panic!("record fixture publication: {error}"));
}

fn write_state_source(fixture: &PublicationFixture, fields: &str) {
	std::fs::write(
		fixture.root.join("src/lib.rs"),
		format!(
			"use pina::*;\ndeclare_id!(\"{}\");\n#[discriminator]\nenum Kind {{ State = 1 \
			 }}\n#[account(discriminator = Kind::State, migrations)]\nstruct State {{ {fields} \
			 }}\n",
			fixture.program_id
		),
	)
	.unwrap_or_else(|error| panic!("write State source: {error}"));
}

/// Respelling a field as a type that stores the same bytes is not a schema
/// change: it consumes no version, and a real change next to it still gets an
/// automatic byte copy for the respelled field.
#[test]
fn a_wire_equivalent_respelling_is_not_a_schema_change() {
	let fixture = publication_fixture();
	publish_current(&fixture);

	write_state_source(&fixture, "value: PodU64");
	let output =
		create_migrations(&fixture.root).unwrap_or_else(|error| panic!("respell: {error:?}"));
	assert_eq!(output.unchanged_contracts, vec!["account:1:01".to_owned()]);
	assert!(output.advanced_versions.is_empty());
	check_migrations(&fixture.root).unwrap_or_else(|error| panic!("check: {error:?}"));
	// The published spelling, and so its pinned hash, is left as recorded.
	assert_eq!(
		read_manifest(&fixture).contracts["account:1:01"].versions[0]
			.schema
			.fields[0]
			.rust_type,
		"u64"
	);

	write_state_source(&fixture, "value: PodU64, extra: u16");
	let output =
		create_migrations(&fixture.root).unwrap_or_else(|error| panic!("advance: {error:?}"));
	assert_eq!(output.advanced_versions, vec!["account:1:01@1".to_owned()]);
	assert!(output.manual_transitions.is_empty(), "{output:?}");
}

#[test]
fn ambiguous_renames_require_answers_and_generate_copies() {
	let fixture = publication_fixture();
	publish_current(&fixture);
	write_state_source(&fixture, "points: u64");

	// Non-interactive runs fail with the exact command that answers the
	// question instead of guessing between rename and remove+add.
	let rejection = create_migrations_with_answers(
		&fixture.root,
		&MigrationAnswers {
			no_interactive: true,
			..MigrationAnswers::default()
		},
	)
	.expect_err("ambiguous renames must require an answer");
	let rendered = format!("{rejection}");
	assert!(
		rendered.contains("was `value` renamed to `points`"),
		"{rendered}"
	);
	assert!(rendered.contains("--rename value:points"), "{rendered}");
	assert!(rendered.contains("--assume-removed value"), "{rendered}");

	// The answered rename preserves the field's bytes and records the
	// disambiguation in the manifest.
	let answers = MigrationAnswers::from_flags(&["value:points".to_owned()], &[], true)
		.unwrap_or_else(|error| panic!("answers: {error}"));
	let output = create_migrations_with_answers(&fixture.root, &answers)
		.unwrap_or_else(|error| panic!("make with rename: {error:?}"));
	assert_eq!(output.advanced_versions, ["account:1:01@1".to_owned()]);
	assert!(output.data_warnings.is_empty());
	let manifest = load_manifest(&fixture.root.join(MANIFEST_PATH))
		.unwrap_or_else(|error| panic!("load manifest: {error:?}"))
		.expect("fixture manifest");
	let transition = manifest.contracts["account:1:01"].versions[1]
		.transition
		.as_ref()
		.expect("advanced version carries a transition");
	assert_eq!(transition.mode, TransitionMode::Automatic);
	assert_eq!(
		transition.renames,
		vec![pina_abi::RenameMapping {
			from: "value".to_owned(),
			to: "points".to_owned()
		}]
	);
	assert!(
		!fixture
			.root
			.join("migrations/transitions/account_1_01/v0_to_v1.rs")
			.exists(),
		"automatic renames synthesize inline without writing a .rs file"
	);
	let history = &manifest.contracts["account:1:01"];
	let plan = pina_abi::plan_automatic_transition(
		&history.versions[0].schema,
		&history.versions[1].schema,
		&transition.renames,
		&BTreeSet::new(),
		&manifest.defined_types,
	)
	.expect("automatic rename must produce a move plan");
	assert_eq!(plan.source_size, 8);
	assert_eq!(plan.destination_size, 8);
	assert!(
		plan.ops.is_empty(),
		"in-place same-offset rename needs zero byte moves"
	);

	// Re-running make without answers stays stable: the recorded rename
	// already answers the question, so nothing re-asks or rewrites.
	let output = create_migrations_with_answers(&fixture.root, &MigrationAnswers::default())
		.unwrap_or_else(|error| panic!("re-run make: {error:?}"));
	assert_eq!(output.unchanged_contracts, ["account:1:01".to_owned()]);
}

#[test]
fn assumed_removals_drop_data_with_a_warning() {
	let fixture = publication_fixture();
	publish_current(&fixture);
	write_state_source(&fixture, "points: u64");

	let answers = MigrationAnswers::from_flags(&[], &["value".to_owned()], true)
		.unwrap_or_else(|error| panic!("answers: {error}"));
	let output = create_migrations_with_answers(&fixture.root, &answers)
		.unwrap_or_else(|error| panic!("make with removal: {error:?}"));
	assert_eq!(output.advanced_versions, ["account:1:01@1".to_owned()]);
	assert!(
		output
			.data_warnings
			.iter()
			.any(|warning| warning.contains("field `value`")),
		"data-dropping removals must warn: {:?}",
		output.data_warnings
	);
	let manifest = load_manifest(&fixture.root.join(MANIFEST_PATH))
		.unwrap_or_else(|error| panic!("load manifest: {error:?}"))
		.expect("fixture manifest");
	let transition = manifest.contracts["account:1:01"].versions[1]
		.transition
		.as_ref()
		.expect("advanced version carries a transition");
	assert_eq!(transition.mode, TransitionMode::Automatic);
	assert!(transition.renames.is_empty());
}

#[test]
fn answers_naming_fields_outside_the_diff_fail_closed() {
	// `value` is retained by the new source, so acknowledging its removal
	// or renaming it away would silently drop live data.
	let retained = published_fixture_with(&[("value", "u64"), ("extra", "u8")]);
	publish_current(&retained);
	write_state_source(&retained, "value: u64, extra: u8, points: u64");

	let removal = MigrationAnswers::from_flags(&[], &["value".to_owned()], true)
		.unwrap_or_else(|error| panic!("answers: {error}"));
	let rejection = create_migrations_with_answers(&retained.root, &removal)
		.expect_err("answers must match the diff they answer");
	let rendered = format!("{rejection}");
	assert!(
		rendered.contains("`--assume-removed value` names a field that was not removed"),
		"{rendered}"
	);

	let rename = MigrationAnswers::from_flags(&["value:points".to_owned()], &[], true)
		.unwrap_or_else(|error| panic!("answers: {error}"));
	let rejection = create_migrations_with_answers(&retained.root, &rename)
		.expect_err("answers must match the diff they answer");
	let rendered = format!("{rejection}");
	assert!(
		rendered.contains("`--rename value:points` names a field that was not removed"),
		"{rendered}"
	);

	// A field answered twice leaves the intent undefined.
	let ambiguous = published_fixture_with(&[("value", "u64")]);
	publish_current(&ambiguous);
	write_state_source(&ambiguous, "points: u64");
	let both =
		MigrationAnswers::from_flags(&["value:points".to_owned()], &["value".to_owned()], true)
			.unwrap_or_else(|error| panic!("answers: {error}"));
	let rejection = create_migrations_with_answers(&ambiguous.root, &both)
		.expect_err("one field cannot carry two answers");
	let rendered = format!("{rejection}");
	assert!(
		rendered.contains("answered with both `--rename` and `--assume-removed`"),
		"{rendered}"
	);

	// Renaming across types cannot preserve bytes and must stay manual.
	let retyped = published_fixture_with(&[("count", "u64")]);
	publish_current(&retyped);
	write_state_source(&retyped, "total: u32");
	let changed_type = MigrationAnswers::from_flags(&["count:total".to_owned()], &[], true)
		.unwrap_or_else(|error| panic!("answers: {error}"));
	let rejection = create_migrations_with_answers(&retyped.root, &changed_type)
		.expect_err("type-changing renames are manual");
	let rendered = format!("{rejection}");
	assert!(rendered.contains("changes the field type"), "{rendered}");
}

#[test]
fn rename_answers_select_their_own_target() {
	// `one` pairs with `two` by the first-candidate heuristic; the
	// developer's `one:three` answer must win instead of being stuck
	// behind the guess. The move stays direction-safe (everything shifts
	// right), so the transition remains automatic.
	let fixture = published_fixture_with(&[("one", "u64"), ("keep", "u32")]);
	publish_current(&fixture);
	write_state_source(&fixture, "two: u64, three: u64, keep: u32");

	let answers = MigrationAnswers::from_flags(&["one:three".to_owned()], &[], true)
		.unwrap_or_else(|error| panic!("answers: {error}"));
	let output = create_migrations_with_answers(&fixture.root, &answers)
		.unwrap_or_else(|error| panic!("make with overriding rename: {error:?}"));
	assert_eq!(output.advanced_versions, ["account:1:01@1".to_owned()]);
	let manifest = load_manifest(&fixture.root.join(MANIFEST_PATH))
		.unwrap_or_else(|error| panic!("load manifest: {error:?}"))
		.expect("fixture manifest");
	let transition = manifest.contracts["account:1:01"].versions[1]
		.transition
		.as_ref()
		.expect("advanced version carries a transition");
	assert_eq!(transition.mode, TransitionMode::Automatic);
	assert_eq!(
		transition.renames,
		vec![pina_abi::RenameMapping {
			from: "one".to_owned(),
			to: "three".to_owned()
		}]
	);
}

#[test]
fn growing_transitions_warn_about_rent_funding() {
	let fixture = publication_fixture();
	publish_current(&fixture);
	// v0 is 10 bytes; adding `enabled: bool` grows the account to 11.
	write_state_source(&fixture, "value: u64, enabled: bool");

	let output = create_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("make growth transition: {error:?}"));
	let warning = output
		.data_warnings
		.iter()
		.find(|warning| warning.contains("grows from 10 to 11 bytes"))
		.unwrap_or_else(|| {
			panic!(
				"growth must warn about rent funding: {:?}",
				output.data_warnings
			)
		});
	assert!(
		warning.contains("6960 lamports"),
		"the warning sizes the rent deficit: {warning}"
	);
	assert!(
		warning.contains("lamport budget"),
		"the warning names the budget to raise: {warning}"
	);
	// The warning must quote the same remedy the on-chain
	// `MigrationLamportBudgetExceeded` documents, so the pre-deploy estimate
	// and the runtime failure name the same constant.
	assert!(
		warning.contains(super::remedy::LAMPORT_BUDGET_REMEDY),
		"the warning carries the shared remedy text: {warning}"
	);
	assert!(
		warning.contains("MigrationLamportBudgetExceeded"),
		"the warning names the on-chain error: {warning}"
	);
}

#[test]
fn oversized_growth_warns_about_the_runtime_realloc_cap() {
	let identity = ContractIdentity::try_new(ContractKind::Account, 1, 1).unwrap();
	let source = SchemaVersion {
		schema: schema(LayoutKind::Fixed, &[("value", "u64")]),
		process: None,
		transition: None,
	};
	// 2,000 u64 fields grow one transition by more than the runtime's 10 KiB
	// per-instruction realloc cap.
	let fields = (0..2_000)
		.map(|index| (format!("field_{index}"), "u64".to_owned()))
		.collect::<Vec<_>>();
	let fields = fields
		.iter()
		.map(|(name, ty)| (name.as_str(), ty.as_str()))
		.collect::<Vec<_>>();
	let destination = schema(LayoutKind::Fixed, &fields);
	let mut output = CreateMigrationsOutput::default();
	warn_about_account_growth(
		&identity,
		"State",
		(0, &source),
		&[(0, &source)],
		&destination,
		MigrationVersionType::U8.bytes(),
		&no_defined(),
		&mut output,
	);

	let warning = output
		.data_warnings
		.iter()
		.find(|warning| warning.contains("MAX_PERMITTED_DATA_INCREASE"))
		.unwrap_or_else(|| {
			panic!(
				"growth beyond the runtime cap must warn: {:?}",
				output.data_warnings
			)
		});
	assert!(
		warning.contains(super::remedy::ACCOUNT_GROWTH_REMEDY),
		"the warning carries the shared remedy text: {warning}"
	);
	assert!(
		warning.contains("MigrationAccountGrowthExceeded"),
		"the warning names the on-chain error: {warning}"
	);
	assert!(
		warning.contains("in transition v0 to v1"),
		"one adjacent hop keeps the single-transition wording: {warning}"
	);
	// The rent estimate still prints: an oversized transition needs both the
	// budget and a rebalanced ladder.
	assert!(
		output
			.data_warnings
			.iter()
			.any(|warning| warning.contains("lamports of rent exemption")),
		"the rent warning must remain: {:?}",
		output.data_warnings
	);
}

/// A fixed schema of `count` trailing u64 fields, used to build individually
/// sub-limit hops whose cumulative ladder crosses the runtime cap.
fn growing_schema(count: usize) -> DataSchema {
	let fields = (0..count)
		.map(|index| (format!("field_{index}"), "u64".to_owned()))
		.collect::<Vec<_>>();
	let fields = fields
		.iter()
		.map(|(name, ty)| (name.as_str(), ty.as_str()))
		.collect::<Vec<_>>();
	schema(LayoutKind::Fixed, &fields)
}

/// Source text for [`growing_schema`] fields, prefixed with `value: u64`.
fn growing_fields(count: usize) -> String {
	let fields = (0..count)
		.map(|index| format!("field_{index}: u64"))
		.collect::<Vec<_>>();
	if fields.is_empty() {
		"value: u64".to_owned()
	} else {
		format!("value: u64, {}", fields.join(", "))
	}
}

/// Each adjacent hop grows 6,000 bytes, under the 10,240-byte runtime cap on
/// its own, but a v0 account walks two hops in one instruction and the
/// executor measures both against the size captured before the ladder. The
/// warning must use the cumulative worst case, not the adjacent hop.
#[test]
fn cumulative_ladder_growth_warns_about_the_runtime_cap() {
	let identity = ContractIdentity::try_new(ContractKind::Account, 1, 1).unwrap();
	let version = |fields: usize| {
		SchemaVersion {
			schema: growing_schema(fields),
			process: None,
			transition: None,
		}
	};
	let oldest = version(0);
	let adjacent = version(750);
	let destination = growing_schema(1_500);
	let defined = no_defined();

	// The adjacent hop alone stays under the runtime cap.
	let mut adjacent_only = CreateMigrationsOutput::default();
	warn_about_account_growth(
		&identity,
		"State",
		(1, &adjacent),
		&[(1, &adjacent)],
		&destination,
		MigrationVersionType::U8.bytes(),
		&defined,
		&mut adjacent_only,
	);
	assert!(
		!adjacent_only
			.data_warnings
			.iter()
			.any(|warning| warning.contains("MAX_PERMITTED_DATA_INCREASE")),
		"one sub-limit hop must not warn: {:?}",
		adjacent_only.data_warnings
	);

	// A v0 account walks both hops, so the cumulative growth crosses the cap.
	let mut output = CreateMigrationsOutput::default();
	warn_about_account_growth(
		&identity,
		"State",
		(1, &adjacent),
		&[(0, &oldest), (1, &adjacent)],
		&destination,
		MigrationVersionType::U8.bytes(),
		&defined,
		&mut output,
	);
	let warning = output
		.data_warnings
		.iter()
		.find(|warning| warning.contains("MAX_PERMITTED_DATA_INCREASE"))
		.unwrap_or_else(|| {
			panic!(
				"cumulative growth must warn about the runtime cap: {:?}",
				output.data_warnings
			)
		});
	assert!(
		warning.contains("grows from 2 to 12002 bytes across the 2-step inline ladder v0 to v2"),
		"the warning quotes the cumulative ladder: {warning}"
	);
	assert!(
		warning.contains(
			"an intermediate version only resets the runtime cap when it migrates in a separate \
			 transaction"
		),
		"the warning explains when intermediates help: {warning}"
	);
	assert!(
		warning.contains(super::remedy::ACCOUNT_GROWTH_REMEDY),
		"the warning carries the shared remedy text: {warning}"
	);
	assert!(
		warning.contains("MigrationAccountGrowthExceeded"),
		"the warning names the on-chain error: {warning}"
	);
}

/// The same two sub-limit hops through a real `create` run: the caller must
/// assemble the whole supported stale ladder, not only the adjacent schema.
#[test]
fn make_warns_when_a_stale_ladder_exceeds_the_runtime_cap_cumulatively() {
	let fixture = publication_fixture();
	publish_current(&fixture);
	// v0 is 10 bytes; v1 adds 750 u64 fields (6,000 bytes), still under the cap.
	write_state_source(&fixture, &growing_fields(750));
	let first = create_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("create v1 draft: {error:?}"));
	assert!(
		!first
			.data_warnings
			.iter()
			.any(|warning| warning.contains("MAX_PERMITTED_DATA_INCREASE")),
		"a single sub-limit hop must not warn: {:?}",
		first.data_warnings
	);

	// Publish v1 so the next source appends v2 instead of replacing a draft.
	publish_current(&fixture);
	write_state_source(&fixture, &growing_fields(1_500));
	let second = create_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("create v2 draft: {error:?}"));
	let warning = second
		.data_warnings
		.iter()
		.find(|warning| warning.contains("MAX_PERMITTED_DATA_INCREASE"))
		.unwrap_or_else(|| {
			panic!(
				"cumulative growth must warn about the runtime cap: {:?}",
				second.data_warnings
			)
		});
	assert!(
		warning.contains("across the 2-step inline ladder v0 to v2"),
		"the warning quotes the cumulative ladder: {warning}"
	);
	assert!(
		warning.contains(
			"an intermediate version only resets the runtime cap when it migrates in a separate \
			 transaction"
		),
		"the warning explains when intermediates help: {warning}"
	);
	assert!(
		warning.contains(super::remedy::ACCOUNT_GROWTH_REMEDY),
		"the warning carries the shared remedy text: {warning}"
	);
	assert!(
		warning.contains("MigrationAccountGrowthExceeded"),
		"the warning names the on-chain error: {warning}"
	);
}

#[test]
fn field_type_changes_and_compact_changes_are_manual() {
	let old = schema(LayoutKind::Fixed, &[("count", "u64")]);
	let changed = schema(LayoutKind::Fixed, &[("count", "u32")]);
	let compact = schema(LayoutKind::Compact, &[("label", "String<8>")]);

	assert_eq!(
		transition_mode(&old, &SourceIntent::default(), &changed),
		TransitionMode::Manual
	);
	assert_eq!(
		transition_mode(&old, &SourceIntent::default(), &compact),
		TransitionMode::Manual
	);
}

struct ClosedTerminal;

impl std::io::Write for ClosedTerminal {
	fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
		Err(std::io::Error::other("terminal closed"))
	}

	fn flush(&mut self) -> std::io::Result<()> {
		Err(std::io::Error::other("terminal closed"))
	}
}

impl std::io::Read for ClosedTerminal {
	fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
		Err(std::io::Error::other("terminal closed"))
	}
}

impl std::io::BufRead for ClosedTerminal {
	fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
		Err(std::io::Error::other("terminal closed"))
	}

	fn consume(&mut self, _: usize) {}
}

#[test]
fn prompts_read_scripted_answers_and_print_the_question() {
	let rename_question = DisambiguationQuestion {
		contract: "account:1:01".to_owned(),
		from: "value".to_owned(),
		to: "points".to_owned(),
		rust_type: "u64".to_owned(),
	};
	for (answer, expected) in [
		(&b"y\n"[..], RenameAnswer::Rename),
		(b"yes\n", RenameAnswer::Rename),
		(b"rename\n", RenameAnswer::Rename),
		(b"n\n", RenameAnswer::Remove),
		(b"no\n", RenameAnswer::Remove),
	] {
		let mut reader: &[u8] = answer;
		let mut transcript = Vec::new();
		let mut prompts = PromptIo::new(&mut reader, &mut transcript, true);
		assert_eq!(prompts.prompt_rename(&rename_question), expected);
		assert!(
			String::from_utf8_lossy(&transcript)
				.contains("Field `value` was removed and `points` (same type `u64`)"),
			"the transcript must print the question: {transcript:?}"
		);
	}

	let removal_question = DisambiguationQuestion {
		to: String::new(),
		..rename_question.clone()
	};
	for (answer, expected) in [
		(&b"y\n"[..], RenameAnswer::Remove),
		(b"yes\n", RenameAnswer::Remove),
		(b"remove\n", RenameAnswer::Remove),
		(b"n\n", RenameAnswer::Abort),
		(b"abort\n", RenameAnswer::Abort),
	] {
		let mut reader: &[u8] = answer;
		let mut transcript = Vec::new();
		let mut prompts = PromptIo::new(&mut reader, &mut transcript, true);
		assert_eq!(prompts.prompt_removal(&removal_question), expected);
		assert!(
			String::from_utf8_lossy(&transcript)
				.contains("Field `value` (type `u64`) is removed for `account:1:01`"),
			"the transcript must print the removal: {transcript:?}"
		);
	}
}

#[test]
fn prompts_retry_twice_then_abort_on_invalid_answers() {
	let question = DisambiguationQuestion {
		contract: "account:1:01".to_owned(),
		from: "value".to_owned(),
		to: "points".to_owned(),
		rust_type: "u64".to_owned(),
	};
	let mut reader: &[u8] = b"maybe\nmaybe\nmaybe\n";
	let mut transcript = Vec::new();
	let mut prompts = PromptIo::new(&mut reader, &mut transcript, true);
	assert_eq!(prompts.prompt_rename(&question), RenameAnswer::Abort);
	assert_eq!(
		String::from_utf8_lossy(&transcript)
			.matches("Answer `y` or `n`.")
			.count(),
		3,
		"each invalid answer must be retried exactly three times"
	);

	let mut reader: &[u8] = b"maybe\nmaybe\nmaybe\n";
	let mut transcript = Vec::new();
	let mut prompts = PromptIo::new(&mut reader, &mut transcript, true);
	assert_eq!(prompts.prompt_removal(&question), RenameAnswer::Abort);
	assert_eq!(
		String::from_utf8_lossy(&transcript)
			.matches("Answer `y` or `n`.")
			.count(),
		3
	);

	// An exhausted retry budget degrades to the flag error instead of a
	// wrong guess, and an invalid answer followed by a valid one resolves.
	let mut reader: &[u8] = b"maybe\ny\n";
	let mut transcript = Vec::new();
	let mut prompts = PromptIo::new(&mut reader, &mut transcript, true);
	assert_eq!(prompts.prompt_rename(&question), RenameAnswer::Rename);
}

#[test]
fn prompts_abort_when_the_terminal_breaks() {
	let question = DisambiguationQuestion {
		contract: "account:1:01".to_owned(),
		from: "value".to_owned(),
		to: "points".to_owned(),
		rust_type: "u64".to_owned(),
	};
	let mut closed_write = ClosedTerminal;
	let mut live_read: &[u8] = b"y\n";
	let mut prompts = PromptIo::new(&mut live_read, &mut closed_write, true);
	assert_eq!(prompts.prompt_rename(&question), RenameAnswer::Abort);

	let mut live_write = Vec::new();
	let mut closed_read = ClosedTerminal;
	let mut prompts = PromptIo::new(&mut closed_read, &mut live_write, true);
	assert_eq!(prompts.prompt_rename(&question), RenameAnswer::Abort);

	let mut closed_write = ClosedTerminal;
	let mut live_read: &[u8] = b"y\n";
	let mut prompts = PromptIo::new(&mut live_read, &mut closed_write, true);
	assert_eq!(prompts.prompt_removal(&question), RenameAnswer::Abort);

	let mut live_write = Vec::new();
	let mut closed_read = ClosedTerminal;
	let mut prompts = PromptIo::new(&mut closed_read, &mut live_write, true);
	assert_eq!(prompts.prompt_removal(&question), RenameAnswer::Abort);
}

#[test]
fn recorded_renames_contradicted_by_flags_fail_closed() {
	let source = schema(LayoutKind::Fixed, &[("value", "u64")]);
	let destination = schema(LayoutKind::Fixed, &[("points", "u64"), ("total", "u64")]);
	let answers = MigrationAnswers::from_flags(&["value:total".to_owned()], &[], true).unwrap();
	let mut warnings = Vec::new();
	let mut reader: &[u8] = b"";
	let mut transcript = Vec::new();
	let mut prompts = PromptIo::new(&mut reader, &mut transcript, true);

	let rejection = resolve_field_changes(
		"account:1:01",
		&source,
		&destination,
		&SourceIntent {
			renames: vec![pina_abi::RenameMapping {
				from: "value".to_owned(),
				to: "points".to_owned(),
			}],
			..SourceIntent::default()
		},
		&answers,
		&mut warnings,
		&mut prompts,
	)
	.expect_err("a contradictory --rename must fail closed");
	assert!(
		format!("{rejection}").contains(
			"previously recorded the rename `value:points`; `--rename value:total` contradicts it"
		),
		"{rejection}"
	);
}

#[test]
fn renames_must_target_added_fields() {
	// `spare` is retained by the destination, so renaming the removed `count`
	// onto it would overwrite live bytes through the effective schema.
	let source = schema(LayoutKind::Fixed, &[("count", "u64"), ("spare", "u64")]);
	let destination = schema(LayoutKind::Fixed, &[("spare", "u64")]);
	let answers = MigrationAnswers::from_flags(&["count:spare".to_owned()], &[], true).unwrap();
	let mut warnings = Vec::new();
	let mut reader: &[u8] = b"";
	let mut transcript = Vec::new();
	let mut prompts = PromptIo::new(&mut reader, &mut transcript, true);

	let rejection = resolve_field_changes(
		"account:1:01",
		&source,
		&destination,
		&SourceIntent::default(),
		&answers,
		&mut warnings,
		&mut prompts,
	)
	.expect_err("renaming onto a retained field must fail closed");
	assert!(
		format!("{rejection}")
			.contains("`--rename count:spare` targets `spare`, which is not an added field"),
		"{rejection}"
	);
}

#[test]
fn recorded_renames_settle_draft_refreshes_without_asking_again() {
	let source = schema(LayoutKind::Fixed, &[("value", "u64")]);
	let destination = schema(LayoutKind::Fixed, &[("points", "u64")]);
	let answers = MigrationAnswers::default();
	let mut warnings = Vec::new();
	let mut reader: &[u8] = b"";
	let mut transcript = Vec::new();
	let mut prompts = PromptIo::new(&mut reader, &mut transcript, true);

	let intent = resolve_field_changes(
		"account:1:01",
		&source,
		&destination,
		&SourceIntent {
			renames: vec![pina_abi::RenameMapping {
				from: "value".to_owned(),
				to: "points".to_owned(),
			}],
			..SourceIntent::default()
		},
		&answers,
		&mut warnings,
		&mut prompts,
	)
	.unwrap_or_else(|error| panic!("settled draft refresh: {error:?}"));
	assert_eq!(
		intent.renames,
		vec![pina_abi::RenameMapping {
			from: "value".to_owned(),
			to: "points".to_owned(),
		}]
	);
	assert!(intent.dropped.is_empty());
}

#[test]
fn interactive_rename_prompts_resolve_ambiguities() {
	let source = schema(LayoutKind::Fixed, &[("value", "u64")]);
	let destination = schema(LayoutKind::Fixed, &[("points", "u64")]);
	let answers = MigrationAnswers {
		no_interactive: false,
		..MigrationAnswers::default()
	};

	let mut reader: &[u8] = b"y\n";
	let mut transcript = Vec::new();
	let mut prompts = PromptIo::new(&mut reader, &mut transcript, true);
	let mut warnings = Vec::new();
	let intent = resolve_field_changes(
		"account:1:01",
		&source,
		&destination,
		&SourceIntent::default(),
		&answers,
		&mut warnings,
		&mut prompts,
	)
	.unwrap_or_else(|error| panic!("answered rename: {error:?}"));
	assert_eq!(
		intent.renames,
		vec![pina_abi::RenameMapping {
			from: "value".to_owned(),
			to: "points".to_owned(),
		}]
	);
	assert!(intent.dropped.is_empty());

	let mut reader: &[u8] = b"n\n";
	let mut transcript = Vec::new();
	let mut prompts = PromptIo::new(&mut reader, &mut transcript, true);
	let mut warnings = Vec::new();
	let intent = resolve_field_changes(
		"account:1:01",
		&source,
		&destination,
		&SourceIntent::default(),
		&answers,
		&mut warnings,
		&mut prompts,
	)
	.unwrap_or_else(|error| panic!("declined rename: {error:?}"));
	assert!(intent.renames.is_empty());
	assert!(intent.dropped.contains("value"));
	assert!(
		warnings
			.iter()
			.any(|warning| warning.contains("`points` starts zeroed")),
		"{warnings:?}"
	);

	// An aborted prompt degrades to the flag error with the question intact.
	let mut reader: &[u8] = b"maybe\nmaybe\nmaybe\n";
	let mut transcript = Vec::new();
	let mut prompts = PromptIo::new(&mut reader, &mut transcript, true);
	let mut warnings = Vec::new();
	let rejection = resolve_field_changes(
		"account:1:01",
		&source,
		&destination,
		&SourceIntent::default(),
		&answers,
		&mut warnings,
		&mut prompts,
	)
	.expect_err("an aborted prompt must ask again with flags");
	assert!(
		matches!(rejection, MigrationError::DisambiguationRequired { .. }),
		"{rejection:?}"
	);
}

#[test]
fn interactive_removal_prompts_collect_acknowledgements() {
	let source = schema(LayoutKind::Fixed, &[("value", "u64"), ("kept", "u8")]);
	let destination = schema(LayoutKind::Fixed, &[("kept", "u8")]);
	let answers = MigrationAnswers {
		no_interactive: false,
		..MigrationAnswers::default()
	};

	let mut reader: &[u8] = b"y\n";
	let mut transcript = Vec::new();
	let mut prompts = PromptIo::new(&mut reader, &mut transcript, true);
	let mut warnings = Vec::new();
	let intent = resolve_field_changes(
		"account:1:01",
		&source,
		&destination,
		&SourceIntent::default(),
		&answers,
		&mut warnings,
		&mut prompts,
	)
	.unwrap_or_else(|error| panic!("acknowledged removal: {error:?}"));
	assert!(intent.renames.is_empty());
	assert!(intent.dropped.contains("value"));
	assert!(
		warnings
			.iter()
			.any(|warning| warning.contains("field `value` (type `u64`) is removed")),
		"{warnings:?}"
	);

	let mut reader: &[u8] = b"maybe\nmaybe\nmaybe\n";
	let mut transcript = Vec::new();
	let mut prompts = PromptIo::new(&mut reader, &mut transcript, true);
	let mut warnings = Vec::new();
	let rejection = resolve_field_changes(
		"account:1:01",
		&source,
		&destination,
		&SourceIntent::default(),
		&answers,
		&mut warnings,
		&mut prompts,
	)
	.expect_err("an aborted removal must ask again with flags");
	let rendered = format!("{rejection}");
	assert!(
		rendered.contains("field `value` (type `u64`) is removed and its stored data is discarded"),
		"{rendered}"
	);
	assert!(
		rendered.contains("Answer with `--assume-removed value`"),
		"{rendered}"
	);
}

#[test]
fn dropped_fields_without_candidates_warn_without_questions() {
	let source = schema(LayoutKind::Fixed, &[("value", "u64"), ("kept", "u8")]);
	let destination = schema(LayoutKind::Fixed, &[("kept", "u8")]);
	let answers = MigrationAnswers::from_flags(&[], &["value".to_owned()], true).unwrap();
	let mut warnings = Vec::new();
	let mut reader: &[u8] = b"";
	let mut transcript = Vec::new();
	let mut prompts = PromptIo::new(&mut reader, &mut transcript, true);

	let intent = resolve_field_changes(
		"account:1:01",
		&source,
		&destination,
		&SourceIntent::default(),
		&answers,
		&mut warnings,
		&mut prompts,
	)
	.unwrap_or_else(|error| panic!("acknowledged unpaired removal: {error:?}"));
	assert!(intent.renames.is_empty());
	assert!(intent.dropped.contains("value"));
	assert!(
		warnings
			.iter()
			.any(|warning| warning.contains("field `value` (type `u64`) is removed")),
		"{warnings:?}"
	);
}

#[test]
fn corrupted_manifest_schemas_fail_validation_before_a_transition_is_planned() {
	let mut version = SchemaVersion {
		schema: schema(LayoutKind::Fixed, &[("value", "u64")]),
		process: None,
		transition: None,
	};
	// A hand-edited manifest can carry a field type the closed grammar
	// rejects. Manifest validation is the gate that fails, so no transition is
	// ever planned from a schema the generator cannot measure.
	version.schema.fields[0].rust_type = "Widget".to_owned();
	let rejection = version
		.schema
		.validate()
		.expect_err("corrupted field types must fail schema validation");
	assert!(
		rejection.contains("unsupported fixed ABI type"),
		"{rejection}"
	);
}

#[test]
fn draft_refreshes_ask_new_questions_through_the_recorded_history() {
	let fixture = published_fixture_with(&[("alpha", "u64"), ("beta", "u64")]);
	publish_current(&fixture);
	write_state_source(&fixture, "points: u64, beta: u64");
	let answers = MigrationAnswers::from_flags(&["alpha:points".to_owned()], &[], true).unwrap();
	let output = create_migrations_with_answers(&fixture.root, &answers)
		.unwrap_or_else(|error| panic!("record the rename on the draft: {error:?}"));
	assert_eq!(output.advanced_versions, ["account:1:01@1".to_owned()]);

	// The draft's destination now changes again: `beta` is removed while
	// `total` appears, and the recorded `alpha:points` rename no longer
	// answers the new question, so the refresh must ask instead of guessing.
	write_state_source(&fixture, "points: u64, total: u64");
	let rejection = create_migrations_with_answers(&fixture.root, &MigrationAnswers::default())
		.expect_err("an unanswered draft refresh must ask again");
	let rendered = format!("{rejection}");
	assert!(
		rendered.contains("was `beta` renamed to `total`"),
		"{rendered}"
	);
	assert!(
		!rendered.contains("was `alpha` renamed"),
		"the recorded rename must settle `alpha` instead of re-asking: {rendered}"
	);
}

#[test]
fn from_flags_rejects_one_sided_and_separatorless_renames() {
	for flag in [":points", "value:", ":"] {
		let error = MigrationAnswers::from_flags(&[flag.to_owned()], &[], true)
			.expect_err("a one-sided rename must be rejected");
		assert!(error.contains("must name both fields"), "{error}");
	}
	let error = MigrationAnswers::from_flags(&["value-points".to_owned()], &[], true)
		.expect_err("a rename without the separator must be rejected");
	assert!(
		error.contains("must be written as `--rename from:to`"),
		"{error}"
	);
}

#[test]
fn unpaired_removal_without_candidate_asks_with_flags_when_not_interactive() {
	// `value` is removed and nothing of its type is added, so there is no
	// rename to propose: the question must still demand an explicit answer.
	let source = schema(LayoutKind::Fixed, &[("value", "u64"), ("kept", "u8")]);
	let destination = schema(LayoutKind::Fixed, &[("kept", "u8")]);
	let answers = MigrationAnswers {
		no_interactive: true,
		..MigrationAnswers::default()
	};
	let mut warnings = Vec::new();
	let mut reader: &[u8] = b"";
	let mut transcript = Vec::new();
	let mut prompts = PromptIo::new(&mut reader, &mut transcript, true);

	let rejection = resolve_field_changes(
		"account:1:01",
		&source,
		&destination,
		&SourceIntent::default(),
		&answers,
		&mut warnings,
		&mut prompts,
	)
	.expect_err("an unanswered unpaired removal must ask again");
	let rendered = format!("{rejection}");
	assert!(
		rendered.contains("field `value` (type `u64`) is removed and its stored data is discarded"),
		"{rendered}"
	);
	assert!(
		rendered.contains("Answer with `--assume-removed value`"),
		"{rendered}"
	);
}

#[test]
fn one_added_field_cannot_receive_two_renames() {
	let source = schema(LayoutKind::Fixed, &[("alpha", "u64"), ("beta", "u64")]);
	let destination = schema(LayoutKind::Fixed, &[("points", "u64")]);
	let answers = MigrationAnswers::from_flags(
		&["alpha:points".to_owned(), "beta:points".to_owned()],
		&[],
		true,
	)
	.unwrap();
	let mut warnings = Vec::new();
	let mut reader: &[u8] = b"";
	let mut transcript = Vec::new();
	let mut prompts = PromptIo::new(&mut reader, &mut transcript, true);

	let rejection = resolve_field_changes(
		"account:1:01",
		&source,
		&destination,
		&SourceIntent::default(),
		&answers,
		&mut warnings,
		&mut prompts,
	)
	.expect_err("two renames onto one field must fail closed");
	assert!(
		format!("{rejection}").contains("two renames target `points`"),
		"{rejection}"
	);
}

#[test]
fn unclaimed_candidates_pair_once_across_several_removals() {
	// Two same-typed removals and two additions: each removal pairs with its
	// own candidate instead of both proposing the same field.
	let source = schema(
		LayoutKind::Fixed,
		&[("alpha", "u64"), ("beta", "u64"), ("kept", "u8")],
	);
	let destination = schema(
		LayoutKind::Fixed,
		&[("kept", "u8"), ("points", "u64"), ("total", "u64")],
	);
	let answers = MigrationAnswers::default();
	let mut warnings = Vec::new();
	let mut reader: &[u8] = b"";
	let mut transcript = Vec::new();
	let mut prompts = PromptIo::new(&mut reader, &mut transcript, true);

	let rejection = resolve_field_changes(
		"account:1:01",
		&source,
		&destination,
		&SourceIntent::default(),
		&answers,
		&mut warnings,
		&mut prompts,
	)
	.expect_err("both removals still need answers");
	let rendered = format!("{rejection}");
	assert!(
		rendered.contains("was `alpha` renamed to `points`"),
		"{rendered}"
	);
	assert!(
		rendered.contains("was `beta` renamed to `total`"),
		"{rendered}"
	);
	assert_eq!(
		rendered.matches("renamed to `points`").count(),
		1,
		"`points` must be proposed exactly once: {rendered}"
	);
}

#[test]
fn growth_warnings_only_apply_to_account_contracts() {
	let identity = ContractIdentity::try_new(ContractKind::Instruction, 1, 0).unwrap();
	let source = SchemaVersion {
		schema: schema(LayoutKind::Fixed, &[("value", "u64")]),
		process: None,
		transition: None,
	};
	let destination = schema(
		LayoutKind::Fixed,
		&[("value", "u64"), ("padding", "u64"), ("extra", "u64")],
	);
	let mut output = CreateMigrationsOutput::default();
	warn_about_account_growth(
		&identity,
		"Update",
		(0, &source),
		&[(0, &source)],
		&destination,
		MigrationVersionType::U8.bytes(),
		&no_defined(),
		&mut output,
	);
	assert!(
		output.data_warnings.is_empty(),
		"instruction growth must not warn about rent"
	);
}

#[test]
fn compact_growth_warnings_estimate_rent_from_capacity() {
	let identity = ContractIdentity::try_new(ContractKind::Account, 1, 1).unwrap();
	let source = SchemaVersion {
		schema: schema(LayoutKind::Fixed, &[("value", "u64")]),
		process: None,
		transition: None,
	};
	let destination = schema(
		LayoutKind::Compact,
		&[("label", "String<8>"), ("tags", "Vec<u16, 2>")],
	);
	let mut output = CreateMigrationsOutput::default();
	warn_about_account_growth(
		&identity,
		"State",
		(0, &source),
		&[(0, &source)],
		&destination,
		MigrationVersionType::U8.bytes(),
		&no_defined(),
		&mut output,
	);
	let from_total = 2 + source.schema.maximum_payload_size().expect("fixed size");
	let to_total = 2 + destination.maximum_payload_size().expect("compact maximum");
	assert_eq!(
		(from_total, to_total),
		(10, 17),
		"compact capacity arithmetic"
	);
	let rent = 6_960_u64 * u64::try_from(to_total - from_total).expect("small growth");
	let warning = &output.data_warnings[0];
	assert!(
		warning.contains("worst-case size grows from 10 to 17 bytes"),
		"{warning}"
	);
	assert!(warning.contains("(compact capacity)"), "{warning}");
	assert!(
		warning.contains(&format!("roughly {rent} lamports of rent exemption")),
		"{warning}"
	);
}

#[test]
fn manual_instruction_transitions_require_fixed_layouts() {
	let instruction = ContractIdentity::try_new(ContractKind::Instruction, 1, 0).unwrap();
	let fixed_source = SchemaVersion {
		schema: schema(LayoutKind::Fixed, &[("value", "u64")]),
		process: None,
		transition: None,
	};
	let compact_destination = schema(LayoutKind::Compact, &[("label", "String<8>")]);
	let defined = no_defined();
	let rejection = manual_transition_source(
		&instruction,
		MigrationVersionType::U8,
		&fixed_source,
		0,
		1,
		&compact_destination,
		&[],
		&defined,
	)
	.expect_err("a compact instruction destination must fail closed");
	assert!(
		format!("{rejection}").contains("instruction histories must use fixed layouts"),
		"{rejection}"
	);

	let compact_source = SchemaVersion {
		schema: schema(LayoutKind::Compact, &[("label", "String<8>")]),
		process: None,
		transition: None,
	};
	let fixed_destination = schema(LayoutKind::Fixed, &[("value", "u64")]);
	let rejection = manual_transition_source(
		&instruction,
		MigrationVersionType::U8,
		&compact_source,
		0,
		1,
		&fixed_destination,
		&[],
		&defined,
	)
	.expect_err("a compact instruction source must fail closed");
	assert!(
		format!("{rejection}").contains("instruction histories must use fixed layouts"),
		"{rejection}"
	);
}

#[test]
fn scan_surfaces_the_parser_diagnostic_for_duplicate_account_identities() {
	let fixture = migration_fixture();
	let scan = |body: &str| {
		std::fs::write(fixture.root.join("src/lib.rs"), body.to_owned())
			.unwrap_or_else(|error| panic!("write scan source: {error:?}"));
		let project = Project::discover(&fixture.root)
			.unwrap_or_else(|error| panic!("discover scan fixture: {error:?}"));
		scan_current_contracts(&project, &MigrationAuto::none())
	};

	// Colliding account or instruction identities are rejected by the program
	// parser before discovery assembles contracts.
	let duplicate_accounts = scan(&format!(
		"use pina::*;\ndeclare_id!(\"{}\");\n#[discriminator]\nenum Kind {{ State = 1 \
		 }}\n#[account(discriminator = Kind::State, migrations)]\nstruct First {{ value: u64 \
		 }}\n#[account(discriminator = Kind::State, migrations)]\nstruct Second {{ value: u64 }}\n",
		fixture.program_id
	));
	let rejection = match duplicate_accounts {
		Err(error) => error.to_string(),
		Ok(_) => panic!("colliding accounts must be rejected"),
	};
	assert!(
		rejection.contains("share discriminator value 1"),
		"colliding account identities must surface the parser diagnostic: {rejection}"
	);
}

#[test]
fn insert_current_rejects_one_contract_claiming_an_identity_twice() {
	let mut contracts = BTreeMap::new();
	let identity = ContractIdentity::try_new(ContractKind::Account, 1, 1).unwrap();
	let contract = |rust_name: &str| {
		CurrentContract {
			identity: identity.clone(),
			rust_name: rust_name.to_owned(),
			envelope: true,
			schema: schema(LayoutKind::Fixed, &[("value", "u64")]),
			process: None,
		}
	};

	insert_current(&mut contracts, contract("First"))
		.unwrap_or_else(|error| panic!("first claim: {error:?}"));
	let rejection = insert_current(&mut contracts, contract("Second"))
		.expect_err("a second claim on one identity must fail");
	assert!(
		matches!(rejection, MigrationError::DuplicateIdentity { ref identity } if identity == "account:1:01"),
		"{rejection:?}"
	);
}

#[test]
fn create_transition_propagates_manual_layout_errors() {
	let fixture = migration_fixture();
	let project = Project::discover(&fixture.root)
		.unwrap_or_else(|error| panic!("discover fixture: {error:?}"));
	let identity = ContractIdentity::try_new(ContractKind::Instruction, 1, 0).unwrap();
	let process = ProcessContract {
		accounts: vec![ProcessAccount {
			name: "authority".to_owned(),
			writable: false,
			signer: true,
			optional: false,
			default_value: None,
			pda: None,
		}],
	};
	let source = SchemaVersion {
		schema: schema(LayoutKind::Fixed, &[("value", "u64")]),
		process: Some(process.clone()),
		transition: None,
	};
	let destination = schema(LayoutKind::Compact, &[("label", "String<8>")]);
	let mut output = CreateMigrationsOutput::default();

	let empty_defined = BTreeMap::new();
	let rejection = create_transition(
		&project,
		TransitionRequest {
			identity: &identity,
			rust_name: "Update",
			source: &source,
			source_version: 0,
			stale_ladder: &[(0, &source)],
			intent: SourceIntent::default(),
			destination_version: 1,
			destination: &destination,
			destination_process: Some(&process),
			preserve_manual: false,
			version_type: MigrationVersionType::U8,
			defined_types: &empty_defined,
		},
		&mut output,
	)
	.expect_err("a compact instruction destination has no manual transition");
	assert!(
		format!("{rejection}").contains("instruction histories must use fixed layouts"),
		"{rejection}"
	);
}

#[test]
fn reconciliation_fails_when_the_manifest_disappears() {
	let fixture = publication_fixture();
	publish_current(&fixture);
	let digest: [u8; 32] = Sha256::digest(
		std::fs::read(&fixture.artifact)
			.unwrap_or_else(|error| panic!("read fixture artifact: {error:?}")),
	)
	.into();
	write_state_source(&fixture, "value: u64, padding: u64");
	create_migrations(&fixture.root).unwrap_or_else(|error| panic!("advance draft: {error:?}"));
	begin_publication(
		&fixture.root,
		"devnet",
		"https://api.devnet.solana.com",
		fixture.program_id,
		&fixture.artifact,
		digest,
	)
	.unwrap_or_else(|error| panic!("begin fixture publication: {error:?}"));

	std::fs::remove_file(fixture.root.join(MANIFEST_PATH))
		.unwrap_or_else(|error| panic!("remove manifest: {error:?}"));
	let rejection = reconcile_publication(&fixture.root, false)
		.expect_err("a missing manifest cannot be reconciled");
	assert!(
		format!("{rejection}").contains("migration manifest disappeared during reconciliation"),
		"{rejection}"
	);
}

#[test]
fn published_contracts_must_carry_versions_and_matching_pins() {
	let identity = ContractIdentity::try_new(ContractKind::Account, 1, 1).unwrap();
	let mut manifest = MigrationManifest::new("program".to_owned(), MigrationVersionType::U8);
	manifest.contracts.insert(
		identity.key(),
		ContractHistory {
			identity: identity.clone(),
			rust_name: "State".to_owned(),
			envelope: true,
			versions: vec![],
		},
	);
	let rejection =
		validate_pinned_history("receipt", &identity.key(), &pinned_history(1), &manifest)
			.expect_err("a versionless history cannot back a publication");
	assert!(
		format!("{rejection}").contains("has no versions"),
		"{rejection}"
	);

	// The receipt pinned a different transition implementation than the
	// manifest now records, so the publication cannot be trusted.
	let pinned_schema = schema(LayoutKind::Fixed, &[("value", "u64")]);
	let pinned_schema_sha256 = pinned_schema.sha256();
	manifest.contracts.insert(
		identity.key(),
		ContractHistory {
			identity: identity.clone(),
			rust_name: "State".to_owned(),
			envelope: true,
			versions: vec![SchemaVersion {
				schema: pinned_schema,
				process: None,
				transition: Some(Transition {
					mode: TransitionMode::Manual,
					renames: vec![],
					implementation_sha256: Some("manifest-implementation".to_owned()),
				}),
			}],
		},
	);
	let published = vec![PublishedSchema {
		schema_sha256: pinned_schema_sha256,
		process_sha256: None,
		process_accounts: None,
		transition_sha256: Some("pinned-implementation".to_owned()),
	}];
	let rejection = validate_pinned_history("receipt", &identity.key(), &published, &manifest)
		.expect_err("mismatched transition pins must fail closed");
	assert!(
		format!("{rejection}").contains("pinned a different transition implementation"),
		"{rejection}"
	);
}

#[test]
fn persisted_answers_answer_makes_without_flags() {
	let fixture = publication_fixture();
	publish_current(&fixture);
	write_state_source(&fixture, "points: u64");
	std::fs::write(
		fixture.root.join("pina.toml"),
		"[migrations.answers]\nrename = [\"value:points\"]\n",
	)
	.unwrap_or_else(|error| panic!("write pina.toml: {error:?}"));
	let project =
		Project::discover(&fixture.root).unwrap_or_else(|error| panic!("discover: {error:?}"));

	let answers = MigrationAnswers::from_layers(&project.migration_answers, &[], &[], false)
		.unwrap_or_else(|error| panic!("layer answers: {error}"));
	let output = create_migrations_with_answers(&fixture.root, &answers)
		.unwrap_or_else(|error| panic!("make with persisted answers: {error:?}"));
	assert_eq!(output.advanced_versions, ["account:1:01@1".to_owned()]);
}

#[test]
fn flag_answers_override_persisted_answers_without_conflict() {
	let persisted = crate::project::MigrationsAnswersConfig {
		rename: vec!["value:points".to_owned()],
		assume_removed: vec![],
		manual: vec![],
	};
	let answers = MigrationAnswers::from_layers(&persisted, &["value:total".to_owned()], &[], true)
		.unwrap_or_else(|error| panic!("layer overriding answers: {error}"));
	let source = schema(LayoutKind::Fixed, &[("value", "u64")]);
	let destination = schema(LayoutKind::Fixed, &[("total", "u64")]);
	let mut warnings = Vec::new();
	let mut reader: &[u8] = b"";
	let mut transcript = Vec::new();
	let mut prompts = PromptIo::new(&mut reader, &mut transcript, true);

	let intent = resolve_field_changes(
		"account:1:01",
		&source,
		&destination,
		&SourceIntent::default(),
		&answers,
		&mut warnings,
		&mut prompts,
	)
	.unwrap_or_else(|error| panic!("resolved override: {error:?}"));
	assert_eq!(
		intent.renames,
		vec![pina_abi::RenameMapping {
			from: "value".to_owned(),
			to: "total".to_owned(),
		}]
	);
	assert!(intent.dropped.is_empty());
}

#[test]
fn flag_answers_contradicting_persisted_answers_fail_closed() {
	let persisted = crate::project::MigrationsAnswersConfig {
		rename: vec!["value:points".to_owned()],
		assume_removed: vec![],
		manual: vec![],
	};
	let removal_conflict =
		MigrationAnswers::from_layers(&persisted, &[], &["value".to_owned()], true)
			.expect_err("a removal against a persisted rename must fail closed");
	assert!(
		removal_conflict.contains("contradicts the persisted rename `value:points`"),
		"{removal_conflict}"
	);
}

#[test]
fn explicit_rename_accepts_wire_equivalent_respellings() {
	let stored = DataSchema::try_new(
		LayoutKind::Fixed,
		vec![FieldSchema {
			name: "amount".to_owned(),
			rust_type: "u64".to_owned(),
		}],
	)
	.expect("stored schema");
	let destination = DataSchema::try_new(
		LayoutKind::Fixed,
		vec![FieldSchema {
			name: "total".to_owned(),
			rust_type: "PodU64".to_owned(),
		}],
	)
	.expect("destination schema");
	let mut answers = MigrationAnswers::default();
	answers
		.renames
		.insert("amount".to_owned(), "total".to_owned());
	let mut warnings = Vec::new();
	let mut reader: &[u8] = b"";
	let mut transcript = Vec::new();
	let mut prompts = PromptIo::new(&mut reader, &mut transcript, true);

	let intent = resolve_field_changes(
		"account:1:01",
		&stored,
		&destination,
		&SourceIntent::default(),
		&answers,
		&mut warnings,
		&mut prompts,
	)
	.expect("u64 -> PodU64 rename is wire-equivalent and must succeed without --manual");
	assert_eq!(
		intent.renames,
		vec![pina_abi::RenameMapping {
			from: "amount".to_owned(),
			to: "total".to_owned(),
		}]
	);
}

#[test]
fn layout_comment_uses_header_size_for_optional_compact_tails() {
	let stored = DataSchema::try_new(
		LayoutKind::Compact,
		vec![FieldSchema {
			name: "note".to_owned(),
			rust_type: "Option<PodString<300, 2>>".to_owned(),
		}],
	)
	.expect("compact optional schema");
	let destination = DataSchema::try_new(
		LayoutKind::Compact,
		vec![
			FieldSchema {
				name: "flag".to_owned(),
				rust_type: "u8".to_owned(),
			},
			FieldSchema {
				name: "note".to_owned(),
				rust_type: "Option<PodString<300, 2>>".to_owned(),
			},
		],
	)
	.expect("destination schema");

	let comment = layout_comment(&stored, &destination, &[], &no_defined());
	// `Option<PodString<300, 2>>` has a 2-byte length prefix in the tail, while
	// its header slot is only the 1-byte presence tag (`0..1` in stored, `1..2`
	// in destination after `flag`).
	assert!(
		comment.contains("0..1") && comment.contains("1..2") && !comment.contains("0..2"),
		"optional compact tail header range must use header_size (1), not prefix_bytes (2):\n{comment}"
	);
}

#[test]
fn automatic_transition_removes_obsolete_file_and_saves_finished_body() {
	let fixture = publication_fixture();
	publish_current(&fixture);

	// 1. An obsolete TODO stub sitting at the transition path is removed
	//    without creating a `.rs.stale` backup when an automatic v1 is created.
	let transition_file = fixture
		.root
		.join("migrations/transitions/account_1_01/v0_to_v1.rs");
	std::fs::create_dir_all(transition_file.parent().expect("transition parent"))
		.expect("create transition dir");
	std::fs::write(&transition_file, "// TODO(pina-manual-migration)\n")
		.expect("seed obsolete todo stub");

	write_state_source(&fixture, "value: u64, extra: u8");
	let out = create_migrations(&fixture.root).expect("create automatic v1 over obsolete stub");
	assert!(out.stale_manual_transitions.is_empty());
	assert!(!transition_file.exists());
	assert!(!transition_file.with_extension("rs.stale").exists());
	check_migrations(&fixture.root).expect("synthesized automatic v1 checks cleanly");

	// 2. A finished hand-written body sitting at the transition path is
	//    preserved as `.rs.stale` before the obsolete file is removed.
	let body = "pub(crate) fn migrate(_from: &From, _to: &mut To) {}\n";
	std::fs::write(&transition_file, body).expect("seed finished body");

	write_state_source(&fixture, "value: u64, extra: u16");
	let out = create_migrations(&fixture.root).expect("refresh automatic v1 over finished body");
	assert_eq!(out.stale_manual_transitions.len(), 1);
	assert!(!transition_file.exists());
	assert_eq!(
		std::fs::read_to_string(transition_file.with_extension("rs.stale"))
			.expect("read stale backup"),
		body
	);
	check_migrations(&fixture.root).expect("synthesized automatic v1 checks cleanly");
}

#[test]
fn pinapod_enum_defined_types_are_recorded_checked_and_frozen_on_publish() {
	let fixture = migration_fixture();
	let write_enum_source = |variants: &str, extra_fields: &str| {
		std::fs::write(
			fixture.root.join("src/lib.rs"),
			format!(
				"use pina::*;\ndeclare_id!(\"{}\");\n#[discriminator]\nenum Kind {{ State = 1 \
				 }}\n#[derive(PinaPod)]\n#[repr(u8)]\nenum Status {{ {variants} \
				 }}\n#[account(discriminator = Kind::State, migrations)]\nstruct State {{ status: \
				 Status{extra_fields} }}\n",
				fixture.program_id
			),
		)
		.expect("write enum source");
	};
	write_enum_source("Active = 0, Paused = 1", "");

	create_migrations(&fixture.root).expect("create enum v0");
	let manifest = load_manifest(&fixture.root.join(MANIFEST_PATH))
		.expect("load manifest")
		.expect("manifest");
	assert!(manifest.defined_types.contains_key("Status"));
	check_migrations(&fixture.root).expect("check enum v0");

	// Changing a referenced PinaPod enum's variants causes check to report
	// SchemaDrift, and `create` updates the draft manifest.
	write_enum_source("Active = 0, Paused = 1, Closed = 2", "");
	assert!(matches!(
		check_migrations(&fixture.root),
		Err(MigrationError::SchemaDrift { .. })
	));
	create_migrations(&fixture.root).expect("update draft with new enum variant");
	check_migrations(&fixture.root).expect("check updated enum draft");

	// Publishing v0 freezes Status; adding a field still advances cleanly.
	let artifact = fixture.root.join("program.so");
	std::fs::write(&artifact, b"artifact").expect("write artifact");
	let digest: [u8; 32] = Sha256::digest(b"artifact").into();
	begin_publication(
		&fixture.root,
		"devnet",
		"https://api.devnet.solana.com",
		fixture.program_id,
		&artifact,
		digest,
	)
	.expect("begin enum pub");
	record_publication(
		&fixture.root,
		"devnet",
		"https://api.devnet.solana.com",
		fixture.program_id,
		&artifact,
		digest,
	)
	.expect("record enum pub");

	write_enum_source("Active = 0, Paused = 1, Closed = 2", ", amount: u64");
	let advanced = create_migrations(&fixture.root).expect("advance enum contract to v1");
	assert_eq!(advanced.advanced_versions, ["account:1:01@1"]);
	assert!(advanced.manual_transitions.is_empty());
	check_migrations(&fixture.root).expect("check enum v1");

	// Mutating the published enum's wire definition in-place fails closed
	// because v0's frozen schema hash pinned the original variants.
	write_enum_source("Active = 0, Paused = 1", ", amount: u64");
	assert!(matches!(
		create_migrations(&fixture.root),
		Err(MigrationError::InvalidHistory(_))
	));
}

#[test]
fn pod_struct_defined_types_lifecycle_transitive_freeze_and_zero_safety() {
	let fixture = migration_fixture();
	let write_source = |fee_fields: &str, extra_account_fields: &str, extra_defs: &str| {
		std::fs::write(
			fixture.root.join("src/lib.rs"),
			format!(
				"use pina::*;\ndeclare_id!(\"{}\");\n\
				 #[discriminator]\nenum Kind {{ Vault = 1 }}\n\
				 #[pod]\npub enum FeeTier {{ Standard = 0, Discount = 1 }}\n\
				 #[pod]\npub struct FeeConfig {{ {fee_fields} }}\n\
				 #[pod]\npub struct MarketPolicy {{ pub fee: FeeConfig }}\n\
				 #[pod]\npub struct UnusedHelper {{ pub flag: u8 }}\n\
				 {extra_defs}\n\
				 #[account(discriminator = Kind::Vault, migrations)]\n\
				 pub struct VaultState {{ pub policy: MarketPolicy{extra_account_fields} }}\n",
				fixture.program_id
			),
		)
		.expect("write pod struct source");
	};
	write_source("pub bps: u16, pub tier: FeeTier", "", "");

	create_migrations(&fixture.root).expect("create pod struct v0");
	let manifest = load_manifest(&fixture.root.join(MANIFEST_PATH))
		.expect("load manifest")
		.expect("manifest");
	assert!(manifest.defined_types.contains_key("MarketPolicy"));
	assert!(manifest.defined_types.contains_key("FeeConfig"));
	assert!(manifest.defined_types.contains_key("FeeTier"));
	assert!(
		!manifest.defined_types.contains_key("UnusedHelper"),
		"unreferenced #[pod] structs must not bloat manifest.defined_types"
	);
	check_migrations(&fixture.root).expect("check pod struct v0");

	// Editing a transitively referenced #[pod] struct in draft triggers SchemaDrift and refreshes.
	write_source("pub bps: u16, pub min_bps: u16, pub tier: FeeTier", "", "");
	assert!(matches!(
		check_migrations(&fixture.root),
		Err(MigrationError::SchemaDrift { .. })
	));
	create_migrations(&fixture.root).expect("update draft with edited FeeConfig");
	check_migrations(&fixture.root).expect("check refreshed pod struct draft");

	// Publish v0 to freeze VaultState and transitively freeze MarketPolicy, FeeConfig, FeeTier.
	let artifact = fixture.root.join("program.so");
	std::fs::write(&artifact, b"pod-struct-artifact").expect("write artifact");
	let digest: [u8; 32] = Sha256::digest(b"pod-struct-artifact").into();
	begin_publication(
		&fixture.root,
		"devnet",
		"https://api.devnet.solana.com",
		fixture.program_id,
		&artifact,
		digest,
	)
	.expect("begin pub");
	record_publication(
		&fixture.root,
		"devnet",
		"https://api.devnet.solana.com",
		fixture.program_id,
		&artifact,
		digest,
	)
	.expect("record pub");

	// Wire-equivalent spelling edits (`u16` -> `PodU16`) on a frozen #[pod] struct stay valid
	// without rewriting the recorded spelling in manifest.defined_types.
	write_source(
		"pub bps: PodU16, pub min_bps: u16, pub tier: FeeTier",
		"",
		"",
	);
	let spelling_ok =
		create_migrations(&fixture.root).expect("wire-equivalent spelling on frozen pod must pass");
	assert_eq!(spelling_ok.unchanged_contracts, ["account:1:01"]);
	check_migrations(&fixture.root).expect("check after wire-equivalent spelling");

	// Mutating a transitively referenced published #[pod] struct in place fails closed with guidance.
	write_source("pub bps: u32, pub min_bps: u16, pub tier: FeeTier", "", "");
	let mutation_error = create_migrations(&fixture.root)
		.expect_err("in-place mutation of published #[pod] struct must fail closed");
	let message = mutation_error.to_string();
	assert!(
		message.contains("FeeConfig") && message.contains("FeeConfigV2"),
		"error should guide author to introduce FeeConfigV2: {message}"
	);

	// Mutating a transitively referenced published #[pod] enum in place also fails closed.
	std::fs::write(
		fixture.root.join("src/lib.rs"),
		format!(
			"use pina::*;\ndeclare_id!(\"{}\");\n\
			 #[discriminator]\nenum Kind {{ Vault = 1 }}\n\
			 #[pod]\npub enum FeeTier {{ Standard = 0, Discount = 1, Vip = 2 }}\n\
			 #[pod]\npub struct FeeConfig {{ pub bps: u16, pub min_bps: u16, pub tier: FeeTier }}\n\
			 #[pod]\npub struct MarketPolicy {{ pub fee: FeeConfig }}\n\
			 #[account(discriminator = Kind::Vault, migrations)]\n\
			 pub struct VaultState {{ pub policy: MarketPolicy }}\n",
			fixture.program_id
		),
	)
	.expect("write mutated enum source");
	let enum_error = create_migrations(&fixture.root)
		.expect_err("in-place mutation of published #[pod] enum must fail closed");
	assert!(
		enum_error.to_string().contains("FeeTier") && enum_error.to_string().contains("FeeTierV2"),
		"error should guide author to introduce FeeTierV2: {enum_error}"
	);

	// Verify defined_type_same_wire rejects struct field renames, count mismatches, and enum/struct swaps.
	let struct_a = pina_abi::DefinedTypeSchema::Struct {
		fields: vec![pina_abi::FieldSchema {
			name: "bps".to_owned(),
			rust_type: "u16".to_owned(),
		}],
	};
	let struct_pod = pina_abi::DefinedTypeSchema::Struct {
		fields: vec![pina_abi::FieldSchema {
			name: "bps".to_owned(),
			rust_type: "PodU16".to_owned(),
		}],
	};
	let struct_renamed = pina_abi::DefinedTypeSchema::Struct {
		fields: vec![pina_abi::FieldSchema {
			name: "rate".to_owned(),
			rust_type: "u16".to_owned(),
		}],
	};
	let struct_extra = pina_abi::DefinedTypeSchema::Struct {
		fields: vec![
			pina_abi::FieldSchema {
				name: "bps".to_owned(),
				rust_type: "u16".to_owned(),
			},
			pina_abi::FieldSchema {
				name: "cap".to_owned(),
				rust_type: "u16".to_owned(),
			},
		],
	};
	let enum_u8 = pina_abi::DefinedTypeSchema::Enum {
		repr: pina_abi::EnumRepr::U8,
		variants: vec![pina_abi::EnumVariantSchema {
			name: "A".to_owned(),
			value: 0,
		}],
	};
	let enum_u16 = pina_abi::DefinedTypeSchema::Enum {
		repr: pina_abi::EnumRepr::U16,
		variants: vec![pina_abi::EnumVariantSchema {
			name: "A".to_owned(),
			value: 0,
		}],
	};
	assert!(super::defined_type_same_wire(&struct_a, &struct_pod));
	assert!(!super::defined_type_same_wire(&struct_a, &struct_renamed));
	assert!(!super::defined_type_same_wire(&struct_a, &struct_extra));
	assert!(!super::defined_type_same_wire(&struct_a, &enum_u8));
	assert!(!super::defined_type_same_wire(&enum_u8, &enum_u16));

	// Verify reject_frozen_defined_type_mutation skips released snapshot-only
	// instructions while still guarding non-released frozen contracts.
	{
		let ix_id = pina_abi::ContractIdentity::try_new(pina_abi::ContractKind::Instruction, 1, 9)
			.expect("ix identity");
		let ix_key = ix_id.key();
		let ix_schema = pina_abi::DataSchema::try_new_with_defined(
			pina_abi::LayoutKind::Fixed,
			vec![pina_abi::FieldSchema {
				name: "fee".to_owned(),
				rust_type: "FeeConfig".to_owned(),
			}],
			&BTreeMap::from([("FeeConfig".to_owned(), struct_a.clone())]),
		)
		.expect("ix schema");
		let mut snap_manifest =
			MigrationManifest::new(fixture.program_id.to_string(), MigrationVersionType::U8);
		snap_manifest
			.defined_types
			.insert("FeeConfig".to_owned(), struct_a.clone());
		snap_manifest.contracts.insert(
			ix_key.clone(),
			pina_abi::ContractHistory {
				identity: ix_id,
				rust_name: "SetFee".to_owned(),
				envelope: false,
				versions: vec![pina_abi::SchemaVersion {
					schema: ix_schema,
					process: None,
					transition: None,
				}],
			},
		);
		let mut snap_ledger = PublicationLedger::default();
		snap_ledger.receipts.push(pina_abi::PublicationReceipt {
			rpc_url: "https://api.devnet.solana.com".to_owned(),
			executable_sha256: "0".repeat(64),
			versions: BTreeMap::from([(ix_key.clone(), 0)]),
			freezes: true,
			abandoned: false,
			environment: None,
		});
		let mut mutated_current = super::CurrentProgram {
			program_id: fixture.program_id.to_string(),
			defined_types: BTreeMap::from([("FeeConfig".to_owned(), struct_extra.clone())]),
			all_defined_types: BTreeMap::from([("FeeConfig".to_owned(), struct_extra.clone())]),
			contracts: Vec::new(),
			opt_outs: vec![super::CurrentOptOut {
				kind: pina_abi::ContractKind::Instruction,
				rust_name: "SetFee".to_owned(),
			}],
		};
		// Released snapshot-only instruction no longer freezes FeeConfig.
		assert!(
			super::reject_frozen_defined_type_mutation(
				&snap_manifest,
				&snap_ledger,
				&mutated_current,
				&MigrationAuto::none(),
			)
			.is_ok()
		);
		// Enveloped contract absent from current_keys is NOT released and still freezes FeeConfig.
		snap_manifest.contracts.get_mut(&ix_key).unwrap().envelope = true;
		mutated_current.opt_outs.clear();
		assert!(
			super::reject_frozen_defined_type_mutation(
				&snap_manifest,
				&snap_ledger,
				&mutated_current,
				&MigrationAuto::all(),
			)
			.is_err()
		);
	}

	// Adding a zero-safe #[pod] struct field advances automatically to v1.
	write_source(
		"pub bps: u16, pub min_bps: u16, pub tier: FeeTier",
		", pub backup: FeeConfig",
		"",
	);
	let advanced = create_migrations(&fixture.root).expect("advance to v1 automatically");
	assert_eq!(advanced.advanced_versions, ["account:1:01@1"]);
	assert!(advanced.manual_transitions.is_empty());
	check_migrations(&fixture.root).expect("check automatic v1");

	// Updating draft v1 to switch to a new #[pod] struct (`FeeConfigV2`) keeps the
	// published `FeeConfig` in `manifest.defined_types` for v0 and generates a manual
	// transition for the type change.
	std::fs::write(
		fixture.root.join("src/lib.rs"),
		format!(
			"use pina::*;\ndeclare_id!(\"{}\");\n\
			 #[discriminator]\nenum Kind {{ Vault = 1 }}\n\
			 #[pod]\npub enum FeeTier {{ Standard = 0, Discount = 1 }}\n\
			 #[pod]\npub struct FeeConfig {{ pub bps: u16, pub min_bps: u16, pub tier: FeeTier }}\n\
			 #[pod]\npub struct FeeConfigV2 {{ pub bps: u32, pub min_bps: u16, pub tier: FeeTier }}\n\
			 #[pod]\npub struct MarketPolicy {{ pub fee: FeeConfig }}\n\
			 #[pod]\npub struct MarketPolicyV2 {{ pub fee: FeeConfigV2 }}\n\
			 #[account(discriminator = Kind::Vault, migrations)]\n\
			 pub struct VaultState {{ pub policy: MarketPolicyV2, pub backup: FeeConfigV2 }}\n",
			fixture.program_id
		),
	)
	.expect("write v2 pod struct source");
	let manual_draft =
		create_migrations(&fixture.root).expect("update draft v1 with FeeConfigV2 type change");
	assert_eq!(manual_draft.manual_transitions.len(), 1);
	let manifest = load_manifest(&fixture.root.join(MANIFEST_PATH))
		.expect("load manifest")
		.expect("manifest");
	assert!(manifest.defined_types.contains_key("MarketPolicy"));
	assert!(manifest.defined_types.contains_key("FeeConfig"));
	assert!(manifest.defined_types.contains_key("MarketPolicyV2"));
	assert!(manifest.defined_types.contains_key("FeeConfigV2"));
	assert!(manifest.defined_types.contains_key("FeeTier"));

	// Even when no current contract references `FeeConfig`, mutating the still-declared
	// frozen `FeeConfig` in place must fail closed on both `create` and `check`.
	std::fs::write(
		fixture.root.join("src/lib.rs"),
		format!(
			"use pina::*;\ndeclare_id!(\"{}\");\n\
			 #[discriminator]\nenum Kind {{ Vault = 1 }}\n\
			 #[pod]\npub enum FeeTier {{ Standard = 0, Discount = 1 }}\n\
			 #[pod]\npub struct FeeConfig {{ pub bps: u64, pub min_bps: u16, pub tier: FeeTier }}\n\
			 #[pod]\npub struct FeeConfigV2 {{ pub bps: u32, pub min_bps: u16, pub tier: FeeTier }}\n\
			 #[pod]\npub struct MarketPolicy {{ pub fee: FeeConfig }}\n\
			 #[pod]\npub struct MarketPolicyV2 {{ pub fee: FeeConfigV2 }}\n\
			 #[account(discriminator = Kind::Vault, migrations)]\n\
			 pub struct VaultState {{ pub policy: MarketPolicyV2, pub backup: FeeConfigV2 }}\n",
			fixture.program_id
		),
	)
	.expect("write mutated unreferenced frozen FeeConfig");
	assert!(
		create_migrations(&fixture.root)
			.unwrap_err()
			.to_string()
			.contains("FeeConfigV2")
	);
	assert!(
		check_migrations(&fixture.root)
			.unwrap_err()
			.to_string()
			.contains("FeeConfigV2")
	);
}

/// Enabling the migration envelope on a contract in a program that is already
/// live is a wire-format change: every byte after the discriminator shifts, so
/// every generated client, fixture, and hand-written decoder for that contract
/// sees it. The command must say so and require acknowledgement, which is the
/// `[migrations].auto` widening that made kickjump's 0.17 upgrade a 273-file
/// change discovered mid-flight.
#[test]
fn enveloping_new_contracts_on_a_live_program_requires_acknowledgement() {
	let fixture = publication_fixture();
	// The program is live: publish its current single contract.
	publish_current(&fixture);
	// A second contract appears in the source and now opts into migrations.
	write_state_source(&fixture, "value: u64");
	std::fs::write(
		fixture.root.join("src/lib.rs"),
		format!(
			"use pina::*;\ndeclare_id!(\"{}\");\n#[discriminator]\nenum Kind {{ State = 1, Other \
			 = 2 }}\n#[account(discriminator = Kind::State, migrations)]\nstruct State {{ value: \
			 u64 }}\n#[account(discriminator = Kind::Other, migrations)]\nstruct Other {{ amount: \
			 u64 }}\n",
			fixture.program_id
		),
	)
	.unwrap_or_else(|error| panic!("write expanded source: {error}"));

	let error = create_migrations_with_answers(
		&fixture.root,
		&MigrationAnswers {
			no_interactive: true,
			..MigrationAnswers::default()
		},
	)
	.expect_err("enveloping a new contract on a live program must require acknowledgement");
	assert!(
		error.to_string().contains("--envelope-ack"),
		"the error must name the acknowledgement flag: {error}"
	);
	assert!(
		error.to_string().contains("Other"),
		"the error must name the contract it covers: {error}"
	);
}

/// The acknowledgement flag records the change.
#[test]
fn envelope_acknowledgement_allows_the_change() {
	let fixture = publication_fixture();
	publish_current(&fixture);
	std::fs::write(
		fixture.root.join("src/lib.rs"),
		format!(
			"use pina::*;\ndeclare_id!(\"{}\");\n#[discriminator]\nenum Kind {{ State = 1, Other \
			 = 2 }}\n#[account(discriminator = Kind::State, migrations)]\nstruct State {{ value: \
			 u64 }}\n#[account(discriminator = Kind::Other, migrations)]\nstruct Other {{ amount: \
			 u64 }}\n",
			fixture.program_id
		),
	)
	.unwrap_or_else(|error| panic!("write expanded source: {error}"));

	create_migrations_with_answers(
		&fixture.root,
		&MigrationAnswers {
			no_interactive: true,
			envelope_ack: true,
			..MigrationAnswers::default()
		},
	)
	.unwrap_or_else(|error| panic!("acknowledged envelope must be recorded: {error}"));
}

/// A program with nothing published has nothing live to break, so a
/// first-time envelope needs no acknowledgement.
#[test]
fn enveloping_on_an_unpublished_program_needs_no_acknowledgement() {
	let fixture = publication_fixture();
	create_migrations_with_answers(
		&fixture.root,
		&MigrationAnswers {
			no_interactive: true,
			..MigrationAnswers::default()
		},
	)
	.unwrap_or_else(|error| panic!("unpublished envelope must not need an ack: {error}"));
}

/// Apply an [`AutomaticMovePlan`] to raw account bytes (`[header][payload]`).
///
/// Mirrors the on-chain executor: resizes the buffer to
/// `header + max(source_size, destination_size)`, executes each [`MoveOp`]
/// against the payload slice with a scratch buffer of `plan.temp_bytes`, and
/// truncates to `header + destination_size`.
fn apply_move_plan(plan: &AutomaticMovePlan, header: usize, mut data: Vec<u8>) -> Vec<u8> {
	let working_size = header + plan.source_size.max(plan.destination_size);
	let destination_size = header + plan.destination_size;
	assert!(
		data.len() <= working_size,
		"executor only grows an account, never shrinks before `migrate`"
	);
	data.resize(working_size, 0);
	let mut temp = vec![0_u8; plan.temp_bytes];
	let payload = &mut data[header..];
	for op in &plan.ops {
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
	data.truncate(destination_size);
	data
}

/// Read one field out of an already-generated destination payload.
fn field_bytes(data: &[u8], offsets: &BTreeMap<String, (usize, usize)>, name: &str) -> Vec<u8> {
	let &(offset, size) = offsets
		.get(name)
		.unwrap_or_else(|| panic!("destination has no field `{name}`"));
	data[offset..offset + size].to_vec()
}

/// Payload offsets for a schema, panicking when it is not fixed.
fn offsets(schema: &DataSchema) -> BTreeMap<String, (usize, usize)> {
	schema
		.fixed_field_offsets()
		.unwrap_or_else(|| panic!("test schema must be a fixed layout"))
}

/// Plan an automatic transition, failing closed when the proof refuses the change.
fn plan_automatic(
	stored: &DataSchema,
	intent: &SourceIntent,
	destination: &DataSchema,
) -> AutomaticMovePlan {
	automatic_move_plan(stored, intent, destination, &no_defined()).unwrap_or_else(|| {
		panic!(
			"expected an automatic plan for {:?} -> {:?}",
			stored.fields.iter().map(|f| &f.name).collect::<Vec<_>>(),
			destination
				.fields
				.iter()
				.map(|f| &f.name)
				.collect::<Vec<_>>()
		)
	})
}

/// Encode a fixed-layout version payload by concatenating field values.
fn payload(offsets: &BTreeMap<String, (usize, usize)>, values: &[(&str, &[u8])]) -> Vec<u8> {
	let total = offsets.values().map(|(o, s)| o + s).max().unwrap_or(0);
	let mut out = vec![0_u8; total];
	for (name, value) in values {
		let &(offset, size) = offsets
			.get(*name)
			.unwrap_or_else(|| panic!("no field `{name}`"));
		assert_eq!(value.len(), size, "field `{name}` takes {size} bytes");
		out[offset..offset + size].copy_from_slice(value);
	}
	out
}

/// Every removed field keeps occupying its bytes, so a retained field that
/// follows one must be read from the stored offset, not the compacted one.
#[test]
fn automatic_transition_reads_retained_fields_from_the_stored_layout() {
	// Stored v0: a, b, c. Destination v1: a, c (the middle field is dropped).
	let stored = schema(LayoutKind::Fixed, &[("a", "u8"), ("b", "u8"), ("c", "u8")]);
	let destination = schema(LayoutKind::Fixed, &[("a", "u8"), ("c", "u8")]);
	let intent = SourceIntent {
		dropped: BTreeSet::from(["b".to_owned()]),
		..SourceIntent::default()
	};

	let plan = plan_automatic(&stored, &intent, &destination);
	// The stored payload is three bytes even though only two survive.
	assert_eq!(plan.source_size, 3);
	assert_eq!(plan.destination_size, 2);

	let stored_offsets = offsets(&stored);
	let destination_offsets = offsets(&destination);
	let header = 2_usize;
	let mut account = vec![1_u8, 0];
	account.extend(payload(
		&stored_offsets,
		&[("a", &[0xAA]), ("b", &[0xBB]), ("c", &[0xCC])],
	));

	let migrated = apply_move_plan(&plan, header, account);
	let body = &migrated[header..];
	assert_eq!(
		field_bytes(body, &destination_offsets, "c"),
		vec![0xCC],
		"`c` must keep its own byte, not inherit the dropped field's"
	);
	assert_eq!(field_bytes(body, &destination_offsets, "a"), vec![0xAA]);
}

/// The same proof for a removal at the head, where every retained field shifts
/// down and the last one is most easily overwritten.
#[test]
fn automatic_transition_handles_a_leading_removal_without_shifting_bytes() {
	let stored = schema(
		LayoutKind::Fixed,
		&[("gone", "u64"), ("first", "u8"), ("second", "u16")],
	);
	let destination = schema(LayoutKind::Fixed, &[("first", "u8"), ("second", "u16")]);
	let intent = SourceIntent {
		dropped: BTreeSet::from(["gone".to_owned()]),
		..SourceIntent::default()
	};

	let plan = plan_automatic(&stored, &intent, &destination);

	let stored_offsets = offsets(&stored);
	let destination_offsets = offsets(&destination);
	let mut account = vec![1_u8, 0];
	account.extend(payload(
		&stored_offsets,
		&[
			("gone", &[0xDE, 0xAD, 0xBE, 0xEF, 0xDE, 0xAD, 0xBE, 0xEF]),
			("first", &[0x11]),
			("second", &[0x22, 0x33]),
		],
	));

	let migrated = apply_move_plan(&plan, 2, account);
	let body = &migrated[2..];
	assert_eq!(field_bytes(body, &destination_offsets, "first"), vec![0x11]);
	assert_eq!(
		field_bytes(body, &destination_offsets, "second"),
		vec![0x22, 0x33]
	);
}

/// A rename is a stored field arriving under a new name, so its bytes move from
/// the *old* name's offset. The stored schema is what supplies that offset.
#[test]
fn automatic_transition_moves_renamed_bytes_from_the_stored_field() {
	let stored = schema(
		LayoutKind::Fixed,
		&[("authority", "Address"), ("value", "u64")],
	);
	let destination = schema(
		LayoutKind::Fixed,
		&[("authority", "Address"), ("points", "u64")],
	);
	let intent = SourceIntent {
		renames: vec![pina_abi::RenameMapping {
			from: "value".to_owned(),
			to: "points".to_owned(),
		}],
		..SourceIntent::default()
	};

	let plan = plan_automatic(&stored, &intent, &destination);
	assert!(
		!plan.ops.iter().any(|op| matches!(op, MoveOp::Zero { .. })),
		"a rename creates nothing new"
	);

	let stored_offsets = offsets(&stored);
	let destination_offsets = offsets(&destination);
	let authority = [7_u8; 32];
	let mut account = vec![1_u8, 0];
	account.extend(payload(
		&stored_offsets,
		&[
			("authority", &authority),
			("value", &[0x39, 0x30, 0, 0, 0, 0, 0, 0]),
		],
	));

	let migrated = apply_move_plan(&plan, 2, account);
	let body = &migrated[2..];
	assert_eq!(
		field_bytes(body, &destination_offsets, "points"),
		vec![0x39, 0x30, 0, 0, 0, 0, 0, 0]
	);
	assert_eq!(
		field_bytes(body, &destination_offsets, "authority"),
		authority
	);
}

/// An inserted field with no stored counterpart is zero-filled, and the fields
/// around it must still arrive intact.
#[test]
fn automatic_transition_zero_fills_an_inserted_field_and_keeps_neighbours() {
	let stored = schema(
		LayoutKind::Fixed,
		&[("authority", "Address"), ("value", "u64")],
	);
	let destination = schema(
		LayoutKind::Fixed,
		&[
			("authority", "Address"),
			("enabled", "bool"),
			("value", "u64"),
		],
	);
	let intent = SourceIntent::default();

	let plan = plan_automatic(&stored, &intent, &destination);
	assert_eq!(
		plan.ops
			.iter()
			.filter(|op| matches!(op, MoveOp::Zero { .. }))
			.count(),
		1
	);

	let stored_offsets = offsets(&stored);
	let destination_offsets = offsets(&destination);
	let authority = [3_u8; 32];
	let mut account = vec![1_u8, 0];
	account.extend(payload(
		&stored_offsets,
		&[
			("authority", &authority),
			("value", &[1, 2, 3, 4, 5, 6, 7, 8]),
		],
	));

	let migrated = apply_move_plan(&plan, 2, account);
	let body = &migrated[2..];
	assert_eq!(field_bytes(body, &destination_offsets, "enabled"), vec![0]);
	assert_eq!(
		field_bytes(body, &destination_offsets, "value"),
		vec![1, 2, 3, 4, 5, 6, 7, 8]
	);
	assert_eq!(
		field_bytes(body, &destination_offsets, "authority"),
		authority
	);
}

/// Widening the version envelope must not shift the payload offsets the plan
/// reports: the plan is payload-relative and compile-time synthesis indexes
/// past the header.
#[test]
fn automatic_transition_offsets_are_payload_relative_across_version_widths() {
	let stored = schema(LayoutKind::Fixed, &[("a", "u8"), ("b", "u8"), ("c", "u8")]);
	let destination = schema(LayoutKind::Fixed, &[("a", "u8"), ("c", "u8")]);
	let intent = SourceIntent {
		dropped: BTreeSet::from(["b".to_owned()]),
		..SourceIntent::default()
	};
	let plan = automatic_move_plan(&stored, &intent, &destination, &no_defined())
		.expect("removal after a survives");
	assert_eq!(
		plan.source_size, 3,
		"the stored payload keeps the dropped byte"
	);
	assert_eq!(
		plan.ops,
		vec![MoveOp::Copy {
			src: 2,
			dst: 1,
			len: 1
		}]
	);

	for version_type in [
		MigrationVersionType::U8,
		MigrationVersionType::U16,
		MigrationVersionType::U32,
	] {
		let header = 1 + version_type.bytes();
		let mut data = vec![1_u8; header];
		data.extend_from_slice(&[0xAA, 0xBB, 0xCC]);
		let migrated = apply_move_plan(&plan, header, data);
		assert_eq!(&migrated[header..], &[0xAA, 0xCC]);
	}
}

/// Two-way movement (one field moving left while another moves right) is
/// handled cleanly by the ABI 0.22 scratch-register dependency planner.
#[test]
fn automatic_plan_handles_two_way_movement_safely() {
	let stored = schema(
		LayoutKind::Fixed,
		&[("removed", "u64"), ("first", "u8"), ("second", "u8")],
	);
	let destination = schema(
		LayoutKind::Fixed,
		&[("first", "u8"), ("inserted", "u128"), ("second", "u8")],
	);
	let intent = SourceIntent {
		dropped: BTreeSet::from(["removed".to_owned()]),
		..SourceIntent::default()
	};
	let plan = plan_automatic(&stored, &intent, &destination);
	let mut account = vec![1_u8, 0];
	account.extend_from_slice(&[0xFF; 8]); // removed
	account.push(0x11); // first
	account.push(0x22); // second
	let migrated = apply_move_plan(&plan, 2, account);
	let body = &migrated[2..];
	assert_eq!(body[0], 0x11);
	assert_eq!(&body[1..17], &[0_u8; 16]);
	assert_eq!(body[17], 0x22);
}

/// A stored field whose type changes in place reinterprets live bytes, so it is
/// never automatic even when the widths happen to match. `Address` is also
/// distinct from `[u8; 32]`, while genuine respellings (`Address` <-> `Pubkey`,
/// `u64` <-> `PodU64`) stay automatic.
#[test]
fn automatic_plan_refuses_a_same_width_type_change() {
	let defined = no_defined();
	for (before, after) in [
		("u64", "i64"),
		("u32", "f32"),
		("u8", "bool"),
		("Address", "[u8; 32]"),
	] {
		let stored = schema(LayoutKind::Fixed, &[("value", before)]);
		let destination = schema(LayoutKind::Fixed, &[("value", after)]);
		assert!(
			automatic_move_plan(&stored, &SourceIntent::default(), &destination, &defined)
				.is_none(),
			"{before} -> {after} must stay manual"
		);
	}
	for (before, after) in [("Address", "Pubkey"), ("u64", "PodU64")] {
		let stored = schema(LayoutKind::Fixed, &[("value", before), ("extra", "u8")]);
		let destination = schema(LayoutKind::Fixed, &[("value", after), ("extra", "u8")]);
		assert!(
			automatic_move_plan(&stored, &SourceIntent::default(), &destination, &defined)
				.is_some(),
			"{before} -> {after} is a respelling"
		);
	}
}

/// Every stored field must be accounted for. A type change in the middle leaves
/// the changed field unpaired, and the plan fails closed rather than emitting
/// copies that skip it.
#[test]
fn automatic_plan_requires_every_stored_field_to_be_accounted_for() {
	let stored = schema(
		LayoutKind::Fixed,
		&[("head", "u8"), ("amount", "u32"), ("tail", "u8")],
	);
	let destination = schema(
		LayoutKind::Fixed,
		&[("head", "u8"), ("amount", "u64"), ("tail", "u8")],
	);
	assert!(
		automatic_move_plan(
			&stored,
			&SourceIntent::default(),
			&destination,
			&no_defined()
		)
		.is_none(),
		"an unpaired stored field cannot be copied or discarded silently"
	);
}

/// Two destination fields may not claim the same stored field: the second copy
/// would duplicate bytes the developer meant to place once.
#[test]
fn automatic_plan_refuses_two_fields_reading_one_stored_field() {
	let stored = schema(LayoutKind::Fixed, &[("value", "u64")]);
	let destination = schema(LayoutKind::Fixed, &[("left", "u64"), ("right", "u64")]);
	let intent = SourceIntent {
		renames: vec![
			pina_abi::RenameMapping {
				from: "value".to_owned(),
				to: "left".to_owned(),
			},
			pina_abi::RenameMapping {
				from: "value".to_owned(),
				to: "right".to_owned(),
			},
		],
		..SourceIntent::default()
	};
	assert!(automatic_move_plan(&stored, &intent, &destination, &no_defined()).is_none());
}

/// A manual conversion is developer-owned by definition, so the proof refuses
/// the change even when the byte movement would otherwise be trivial.
#[test]
fn manual_intent_forces_a_manual_transition() {
	let stored = schema(
		LayoutKind::Fixed,
		&[("first_name", "String<8>"), ("last_name", "String<8>")],
	);
	let destination = schema(LayoutKind::Fixed, &[("name", "String<16>")]);
	let intent = SourceIntent {
		renames: vec![pina_abi::RenameMapping {
			from: "first_name".to_owned(),
			to: "name".to_owned(),
		}],
		manual: BTreeSet::from(["name".to_owned()]),
		dropped: BTreeSet::from(["last_name".to_owned()]),
		..SourceIntent::default()
	};
	assert!(automatic_move_plan(&stored, &intent, &destination, &no_defined()).is_none());
	assert_eq!(
		transition_mode(&stored, &intent, &destination),
		TransitionMode::Manual
	);
}

/// A rename that only changes the name is automatic; the same rename with a
/// manual answer is not. This is the escape hatch that lets a developer own the
/// conversion without making the schema look different.
#[test]
fn a_manual_answer_turns_an_otherwise_automatic_rename_into_a_manual_transition() {
	let stored = schema(LayoutKind::Fixed, &[("value", "u64")]);
	let destination = schema(LayoutKind::Fixed, &[("points", "u64")]);
	let rename = pina_abi::RenameMapping {
		from: "value".to_owned(),
		to: "points".to_owned(),
	};
	let automatic = SourceIntent {
		renames: vec![rename.clone()],
		..SourceIntent::default()
	};
	assert_eq!(
		transition_mode(&stored, &automatic, &destination),
		TransitionMode::Automatic
	);

	let manual = SourceIntent {
		renames: vec![rename],
		manual: BTreeSet::from(["points".to_owned()]),
		..SourceIntent::default()
	};
	assert_eq!(
		transition_mode(&stored, &manual, &destination),
		TransitionMode::Manual
	);
}

/// An unacknowledged removal cannot become automatic: the stored bytes would be
/// copied over a retained field or silently left behind.
#[test]
fn an_unacknowledged_removal_is_not_automatic() {
	let stored = schema(LayoutKind::Fixed, &[("a", "u8"), ("b", "u8"), ("c", "u8")]);
	let destination = schema(LayoutKind::Fixed, &[("a", "u8"), ("c", "u8")]);
	assert!(
		automatic_move_plan(
			&stored,
			&SourceIntent::default(),
			&destination,
			&no_defined()
		)
		.is_none(),
		"dropping `b` needs the developer's acknowledgement"
	);
}

/// A trailing removal shifts nothing, so it stays automatic with or without the
/// dropped field's bytes being read by anything.
#[test]
fn a_trailing_removal_shifts_nothing() {
	let stored = schema(
		LayoutKind::Fixed,
		&[("a", "u8"), ("b", "u8"), ("stale", "u64")],
	);
	let destination = schema(LayoutKind::Fixed, &[("a", "u8"), ("b", "u8")]);
	let intent = SourceIntent {
		dropped: BTreeSet::from(["stale".to_owned()]),
		..SourceIntent::default()
	};
	let plan = automatic_move_plan(&stored, &intent, &destination, &no_defined())
		.expect("trailing removal");
	assert!(plan.ops.is_empty());

	let stored_offsets = offsets(&stored);
	let destination_offsets = offsets(&destination);
	let mut account = vec![1_u8, 0];
	account.extend(payload(
		&stored_offsets,
		&[("a", &[0x0A]), ("b", &[0x0B]), ("stale", &[9; 8])],
	));
	let migrated = apply_move_plan(&plan, 2, account);
	let body = &migrated[2..];
	assert_eq!(field_bytes(body, &destination_offsets, "a"), vec![0x0A]);
	assert_eq!(field_bytes(body, &destination_offsets, "b"), vec![0x0B]);
}

/// The rename escape hatch: a fixed-layout rename that Pina would otherwise
/// generate can be handed to the developer so a conversion such as combining
/// two fields into one is written by hand.
#[test]
fn manual_answers_generate_an_editable_transition_for_a_rename() {
	let fixture = publication_fixture();
	publish_current(&fixture);
	write_state_source(&fixture, "points: u64");

	let answers = MigrationAnswers::from_flags_with_manual(&[], &[], &["points".to_owned()], true)
		.unwrap_or_else(|error| panic!("answers: {error}"));
	let output = create_migrations_with_answers(&fixture.root, &answers)
		.unwrap_or_else(|error| panic!("make with manual answer: {error:?}"));
	assert_eq!(output.advanced_versions, ["account:1:01@1".to_owned()]);
	// Windows reports manual transition paths with the `\\?\` extended-length
	// prefix while `join` builds a plain path, so compare the file names.
	assert_eq!(
		output
			.manual_transitions
			.iter()
			.map(|path| path.file_name().and_then(|name| name.to_str()))
			.collect::<Vec<_>>(),
		[Some("v0_to_v1.rs")]
	);

	let manifest = load_manifest(&fixture.root.join(MANIFEST_PATH))
		.unwrap_or_else(|error| panic!("load manifest: {error:?}"))
		.expect("fixture manifest");
	let transition = manifest.contracts["account:1:01"].versions[1]
		.transition
		.as_ref()
		.expect("advanced version carries a transition");
	assert_eq!(transition.mode, TransitionMode::Manual);
	// The manual field is derived from `mode` plus the recorded renames, so the
	// recorded history is what keeps a repeated run manual.
	assert_eq!(
		recorded_intent(Some(transition)).manual,
		BTreeSet::from(["points".to_owned()]),
		"the manual answer survives into the recorded intent"
	);
	// A version with no recorded transition — the initial draft — carries no
	// intent at all, so the first hop is diffed from scratch.
	let fresh = recorded_intent(None);
	assert!(fresh.manual.is_empty() && fresh.renames.is_empty() && !fresh.force_manual);

	let generated = std::fs::read_to_string(
		fixture
			.root
			.join("migrations/transitions/account_1_01/v0_to_v1.rs"),
	)
	.unwrap_or_else(|error| panic!("read transition: {error}"));
	assert!(
		generated.contains("TODO(pina-manual-migration)"),
		"the developer owns the body: {generated}"
	);
	assert!(
		generated.contains("Source version: 0 (10 bytes)"),
		"the preflight still describes the stored shape: {generated}"
	);
	assert!(
		generated.contains("fn migrate(from: &From, to: &mut To)"),
		"the scaffold uses typed From/To handles: {generated}"
	);
}

/// A manual answer is a standing instruction: replacing the stub body and
/// re-running `make` must not regenerate an automatic transition over it.
#[test]
fn a_manual_answer_keeps_the_developers_body_across_repeated_runs() {
	let fixture = publication_fixture();
	publish_current(&fixture);
	write_state_source(&fixture, "points: u64");

	let answers = MigrationAnswers::from_flags_with_manual(&[], &[], &["points".to_owned()], true)
		.unwrap_or_else(|error| panic!("answers: {error}"));
	create_migrations_with_answers(&fixture.root, &answers)
		.unwrap_or_else(|error| panic!("make with manual answer: {error:?}"));

	let path = fixture
		.root
		.join("migrations/transitions/account_1_01/v0_to_v1.rs");
	let body = "// developer-owned conversion\npub(crate) const FROM_VERSION: u32 = \
	            0;\npub(crate) const TO_VERSION: u32 = 1;\npub(crate) const SOURCE_SIZE: usize = \
	            10;\npub(crate) const DESTINATION_SIZE: usize = 10;\npub(crate) const \
	            WORKING_SIZE: usize = 10;\npub(crate) fn migrate(data: &mut [u8]) {\n\tlet _ = \
	            data;\n}\n";
	std::fs::write(&path, body).unwrap_or_else(|error| panic!("write body: {error}"));

	// A run whose recorded answers already include the manual field keeps the
	// developer's body instead of replacing it with a regenerated stub.
	let output = create_migrations_with_answers(&fixture.root, &MigrationAnswers::default())
		.unwrap_or_else(|error| panic!("re-run make: {error:?}"));
	assert_eq!(output.unchanged_contracts, ["account:1:01".to_owned()]);
	let after = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("read: {error}"));
	assert_eq!(after, body, "the developer's conversion must survive");
}

/// `--manual` names an added field. Naming anything else is a mistake worth
/// reporting rather than silently ignoring.
#[test]
fn manual_answers_reject_fields_the_change_did_not_add() {
	let source = schema(LayoutKind::Fixed, &[("value", "u64")]);
	let destination = schema(LayoutKind::Fixed, &[("value", "u64"), ("added", "u8")]);
	let answers =
		MigrationAnswers::from_flags_with_manual(&[], &[], &["value".to_owned()], true).unwrap();
	let mut warnings = Vec::new();
	let mut reader: &[u8] = b"";
	let mut transcript = Vec::new();
	let mut prompts = PromptIo::new(&mut reader, &mut transcript, false);

	let rejection = resolve_field_changes(
		"account:1:01",
		&source,
		&destination,
		&SourceIntent::default(),
		&answers,
		&mut warnings,
		&mut prompts,
	)
	.expect_err("`--manual value` names a retained field");
	assert!(
		format!("{rejection}")
			.contains("`--manual value` names a field that this change did not add"),
		"{rejection}"
	);
}

/// `--manual` claims an added field's value, and a rename pairs it with a
/// stored field. Acknowledging that stored field's removal contradicts both, so
/// the pair fails closed instead of leaving a conversion without its input.
#[test]
fn manual_and_removal_answers_contradict_each_other() {
	let source = schema(
		LayoutKind::Fixed,
		&[("first_name", "String<8>"), ("last_name", "String<8>")],
	);
	let destination = schema(LayoutKind::Fixed, &[("name", "String<17>")]);
	let answers = MigrationAnswers::from_flags_with_manual(
		&["first_name:name".to_owned()],
		&["first_name".to_owned()],
		&["name".to_owned()],
		true,
	)
	.unwrap();
	let mut warnings = Vec::new();
	let mut reader: &[u8] = b"";
	let mut transcript = Vec::new();
	let mut prompts = PromptIo::new(&mut reader, &mut transcript, false);

	let rejection = resolve_field_changes(
		"account:1:01",
		&source,
		&destination,
		&SourceIntent::default(),
		&answers,
		&mut warnings,
		&mut prompts,
	)
	.expect_err("a field cannot be both renamed and discarded");
	assert!(
		format!("{rejection}")
			.contains("field `first_name` is answered with both `--rename` and `--assume-removed`"),
		"{rejection}"
	);
}

/// Combining two stored fields into one is the motivating case: a manual answer
/// pairs the destination with a stored field even when the types differ, so the
/// developer can write the conversion.
#[test]
fn manual_answers_pair_a_destination_with_a_differently_typed_stored_field() {
	let source = schema(
		LayoutKind::Fixed,
		&[("first_name", "String<8>"), ("last_name", "String<8>")],
	);
	let destination = schema(LayoutKind::Fixed, &[("name", "String<17>")]);
	let answers = MigrationAnswers::from_flags_with_manual(
		&["first_name:name".to_owned()],
		&["last_name".to_owned()],
		&["name".to_owned()],
		true,
	)
	.unwrap();
	let mut warnings = Vec::new();
	let mut reader: &[u8] = b"";
	let mut transcript = Vec::new();
	let mut prompts = PromptIo::new(&mut reader, &mut transcript, false);

	let intent = resolve_field_changes(
		"account:1:01",
		&source,
		&destination,
		&SourceIntent::default(),
		&answers,
		&mut warnings,
		&mut prompts,
	)
	.unwrap_or_else(|error| panic!("manual pairing: {error}"));
	assert_eq!(
		intent.renames,
		[pin_rename("first_name", "name")],
		"the destination pairs with the field whose bytes it reads"
	);
	assert_eq!(intent.manual, BTreeSet::from(["name".to_owned()]));
	assert_eq!(intent.dropped, BTreeSet::from(["last_name".to_owned()]));
	assert!(
		automatic_move_plan(&source, &intent, &destination, &no_defined()).is_none(),
		"a manual field is never automatic"
	);
}

/// A type change without `--manual` still fails closed, and the message names
/// the flag that makes it legal.
#[test]
fn a_type_changing_rename_needs_a_manual_answer() {
	let source = schema(LayoutKind::Fixed, &[("amount", "u16")]);
	let destination = schema(LayoutKind::Fixed, &[("amount", "u64")]);
	let answers = MigrationAnswers::from_flags(&["amount:amount".to_owned()], &[], true);
	let mut warnings = Vec::new();
	let mut reader: &[u8] = b"";
	let mut transcript = Vec::new();
	let mut prompts = PromptIo::new(&mut reader, &mut transcript, false);

	// `amount` is retained, so the rename cannot target it at all.
	let rejection = resolve_field_changes(
		"account:1:01",
		&source,
		&destination,
		&SourceIntent::default(),
		&answers.unwrap_or_else(|error| panic!("answers: {error}")),
		&mut warnings,
		&mut prompts,
	)
	.expect_err("a retained field is not a rename target");
	assert!(
		format!("{rejection}").contains("was not removed by this change"),
		"{rejection}"
	);
}

/// A width change under an unchanged name is a manual transition, and the
/// generated stub reports both stored and destination sizes so the developer
/// can see the conversion they own.
#[test]
fn a_same_name_width_change_generates_a_manual_stub_with_both_sizes() {
	let fixture = published_fixture_with(&[("amount", "u16")]);
	publish_current(&fixture);
	write_state_source(&fixture, "amount: u64");

	let output = create_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("make with widen: {error:?}"));
	assert_eq!(output.advanced_versions, ["account:1:01@1".to_owned()]);
	assert_eq!(output.manual_transitions.len(), 1);

	let generated = std::fs::read_to_string(
		fixture
			.root
			.join("migrations/transitions/account_1_01/v0_to_v1.rs"),
	)
	.unwrap_or_else(|error| panic!("read transition: {error}"));
	assert!(
		generated.contains("Source version: 0 (4 bytes)"),
		"{generated}"
	);
	assert!(
		generated.contains("Destination version: 1 (10 bytes)"),
		"{generated}"
	);
}

/// Manual answers travel with the persisted table like the other disambiguation
/// answers, so a fresh clone reproduces the developer's conversion.
#[test]
fn persisted_manual_answers_replay_without_flags() {
	let persisted = crate::project::MigrationsAnswersConfig {
		rename: vec!["first_name:name".to_owned()],
		assume_removed: vec!["last_name".to_owned()],
		manual: vec!["name".to_owned()],
	};
	let answers = MigrationAnswers::from_layers_with_manual(&persisted, &[], &[], &[], false)
		.unwrap_or_else(|error| panic!("replay persisted answers: {error}"));
	assert_eq!(
		answers.manual,
		BTreeSet::from(["name".to_owned()]),
		"the manual conversion is remembered without a flag"
	);
	assert_eq!(
		answers.renames.get("first_name").map(String::as_str),
		Some("name")
	);

	// The persisted answers resolve the same diff the flags did, producing a
	// manual transition rather than a generated one.
	let source = schema(
		LayoutKind::Fixed,
		&[("first_name", "String<8>"), ("last_name", "String<8>")],
	);
	let destination = schema(LayoutKind::Fixed, &[("name", "String<17>")]);
	let mut warnings = Vec::new();
	let mut reader: &[u8] = b"";
	let mut transcript = Vec::new();
	let mut prompts = PromptIo::new(&mut reader, &mut transcript, false);
	let intent = resolve_field_changes(
		"account:1:01",
		&source,
		&destination,
		&SourceIntent::default(),
		&answers,
		&mut warnings,
		&mut prompts,
	)
	.unwrap_or_else(|error| panic!("resolve persisted answers: {error}"));
	assert!(automatic_move_plan(&source, &intent, &destination, &no_defined()).is_none());
}

/// A flag answer replaces the persisted answer for the same destination field
/// in either direction: the developer's newest answer is the one that applies.
#[test]
fn flag_answers_replace_conflicting_persisted_manual_answers() {
	let persisted = crate::project::MigrationsAnswersConfig {
		rename: vec!["first_name:name".to_owned()],
		assume_removed: Vec::new(),
		manual: Vec::new(),
	};
	// `--manual name` upgrades a persisted automatic rename into a manual one.
	let manual = MigrationAnswers::from_layers_with_manual(
		&persisted,
		&[],
		&[],
		&["name".to_owned()],
		false,
	)
	.unwrap_or_else(|error| panic!("flag manual over persisted rename: {error}"));
	assert!(manual.manual.contains("name"));
	assert!(
		!manual.renames.contains_key("first_name"),
		"the persisted rename is superseded, not layered underneath"
	);

	// And a persisted manual answer is replaced by an explicit flag rename:
	// moving the bytes verbatim is a different decision from converting them.
	let persisted_manual = crate::project::MigrationsAnswersConfig {
		rename: Vec::new(),
		assume_removed: Vec::new(),
		manual: vec!["name".to_owned()],
	};
	let renamed = MigrationAnswers::from_layers_with_manual(
		&persisted_manual,
		&["first_name:name".to_owned()],
		&[],
		&[],
		false,
	)
	.unwrap_or_else(|error| panic!("flag rename over persisted manual: {error}"));
	assert!(!renamed.manual.contains("name"));
	assert_eq!(
		renamed.renames.get("first_name").map(String::as_str),
		Some("name")
	);
}

/// Answers that contradict each other fail closed whichever source they come
/// from: a persisted answer must not silently override a flag, or the reverse.
#[test]
fn persisted_and_flag_manual_answers_fail_closed_on_contradiction() {
	// A persisted removal of the field a flag now converts by hand.
	let persisted = crate::project::MigrationsAnswersConfig {
		rename: Vec::new(),
		assume_removed: vec!["name".to_owned()],
		manual: Vec::new(),
	};
	let rejection = MigrationAnswers::from_layers_with_manual(
		&persisted,
		&[],
		&[],
		&["name".to_owned()],
		false,
	)
	.expect_err("a persisted removal cannot coexist with a manual conversion");
	assert!(
		rejection.contains("contradicts the persisted removal of `name` in pina.toml"),
		"{rejection}"
	);
	assert!(
		!rejection.contains('\t'),
		"continuation padding must not reach the message: {rejection:?}"
	);

	// And the reverse: a flag removal against a persisted manual conversion.
	let persisted = crate::project::MigrationsAnswersConfig {
		rename: Vec::new(),
		assume_removed: Vec::new(),
		manual: vec!["name".to_owned()],
	};
	let rejection = MigrationAnswers::from_layers_with_manual(
		&persisted,
		&[],
		&["name".to_owned()],
		&[],
		false,
	)
	.expect_err("a persisted manual conversion cannot coexist with a removal");
	// The rendered sentence must read cleanly: the fragment says "manual
	// conversion" (not "manual conversion for") and no continuation padding
	// leaks into the message.
	assert!(
		rejection.contains("contradicts the persisted manual conversion in pina.toml"),
		"{rejection}"
	);

	// A flag removal for a field no persisted answer mentions is not a
	// contradiction at all: it layers cleanly and answers the question.
	let unrelated = crate::project::MigrationsAnswersConfig {
		rename: vec!["first_name:name".to_owned()],
		assume_removed: Vec::new(),
		manual: Vec::new(),
	};
	let layered = MigrationAnswers::from_layers_with_manual(
		&unrelated,
		&[],
		&["last_name".to_owned()],
		&[],
		false,
	)
	.unwrap_or_else(|error| panic!("an unrelated removal is not a contradiction: {error}"));
	assert!(layered.removed.contains("last_name"));
	assert_eq!(
		layered.renames.get("first_name").map(String::as_str),
		Some("name"),
		"the persisted rename survives alongside the new removal"
	);
}

/// A `--manual` answer on a brand-new field has no rename to record it, so the
/// recorded mode is the only durable marker. A later schema change re-derives
/// the draft: it must stay manual rather than become a generated transition,
/// and the developer's body, written for the old layout, must move aside
/// instead of compiling against the new one and misplacing bytes.
#[test]
fn a_manual_answer_on_an_added_field_survives_a_draft_refresh() {
	let fixture = publication_fixture();
	publish_current(&fixture);
	// A plain addition would be automatic; the developer chooses to own it.
	write_state_source(&fixture, "value: u64, derived: u64");

	let answers = MigrationAnswers::from_flags_with_manual(&[], &[], &["derived".to_owned()], true)
		.unwrap_or_else(|error| panic!("answers: {error}"));
	let output = create_migrations_with_answers(&fixture.root, &answers)
		.unwrap_or_else(|error| panic!("make with manual add: {error:?}"));
	assert_eq!(output.manual_transitions.len(), 1, "{output:?}");

	let path = fixture
		.root
		.join("migrations/transitions/account_1_01/v0_to_v1.rs");
	let body = "// developer-owned conversion\npub(crate) const FROM_VERSION: u32 = \
	            0;\npub(crate) const TO_VERSION: u32 = 1;\npub(crate) const SOURCE_SIZE: usize = \
	            10;\npub(crate) const DESTINATION_SIZE: usize = 18;\npub(crate) const \
	            WORKING_SIZE: usize = 18;\npub(crate) fn migrate(data: &mut [u8]) {\n\tlet _ = \
	            data;\n}\n";
	std::fs::write(&path, body).unwrap_or_else(|error| panic!("write body: {error}"));

	// A further change to the same draft forces the transition to be re-derived.
	// Without a durable marker the mode would flip to automatic and the body
	// would be regenerated over.
	write_state_source(&fixture, "value: u64, derived: u64, extra: u16");
	let output = create_migrations_with_answers(&fixture.root, &MigrationAnswers::default())
		.unwrap_or_else(|error| panic!("refresh draft: {error:?}"));
	assert_eq!(output.updated_drafts, ["account:1:01@1".to_owned()]);
	assert_eq!(
		output.manual_transitions.len(),
		1,
		"the transition stays manual across the refresh: {output:?}"
	);

	let stale = path.with_extension("rs.stale");
	assert_eq!(
		canonical_paths(&output.stale_manual_transitions),
		canonical_paths(&[stale.clone()])
	);
	let preserved =
		std::fs::read_to_string(&stale).unwrap_or_else(|error| panic!("read stale: {error}"));
	assert_eq!(preserved, body, "the developer's conversion must be kept");
	let after = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("read: {error}"));
	assert!(
		after.contains("TODO(pina-manual-migration)") && after.contains("20 bytes"),
		"the regenerated stub describes the new layout and blocks the build: {after}"
	);
	assert!(
		matches!(
			check_migrations(&fixture.root),
			Err(MigrationError::ManualTransitionIncomplete { .. })
		),
		"an unported body must fail the gate"
	);

	// A process-only change leaves the byte layouts alone, so a finished
	// body for the current layout is kept as written.
	std::fs::write(&path, body).unwrap_or_else(|error| panic!("rewrite body: {error}"));
	let refreshed = create_migrations_with_answers(&fixture.root, &MigrationAnswers::default())
		.unwrap_or_else(|error| panic!("unchanged refresh: {error:?}"));
	assert!(refreshed.stale_manual_transitions.is_empty());
	assert_eq!(
		std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("read: {error}")),
		body
	);
}

/// Canonicalize reported paths so a comparison holds whichever spelling of the
/// fixture root (Windows verbatim or not) the command reports.
fn canonical_paths(paths: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
	paths
		.iter()
		.map(|path| {
			std::fs::canonicalize(path)
				.unwrap_or_else(|error| panic!("canonicalize {}: {error}", path.display()))
		})
		.collect()
}

/// `--manual` on a field an automatic draft already moves must convert that
/// draft instead of being ignored.
#[test]
fn a_manual_answer_converts_an_unchanged_automatic_draft() {
	let fixture = publication_fixture();
	publish_current(&fixture);
	write_state_source(&fixture, "value: u64, derived: u64");
	create_migrations(&fixture.root).unwrap_or_else(|error| panic!("automatic draft: {error:?}"));
	let path = fixture
		.root
		.join("migrations/transitions/account_1_01/v0_to_v1.rs");
	assert!(
		!path.exists(),
		"automatic drafts are synthesized inline and write no transition file"
	);

	let answers = MigrationAnswers::from_flags_with_manual(&[], &[], &["derived".to_owned()], true)
		.unwrap_or_else(|error| panic!("answers: {error}"));
	let output = create_migrations_with_answers(&fixture.root, &answers)
		.unwrap_or_else(|error| panic!("convert to manual: {error:?}"));
	assert_eq!(
		canonical_paths(&output.manual_transitions),
		canonical_paths(&[path.clone()])
	);
	assert!(
		output.stale_manual_transitions.is_empty(),
		"an automatic draft has no manual body to move aside"
	);
	assert!(
		std::fs::read_to_string(&path)
			.unwrap_or_else(|error| panic!("read: {error}"))
			.contains("TODO(pina-manual-migration)")
	);
}

/// A manual transition Pina could not prove — an in-place type change — is
/// recorded with an empty `manual` set, since no answer named a field. The
/// recorded mode alone has to keep it manual across a refresh.
#[test]
fn an_unprovable_transition_stays_manual_without_a_named_field() {
	let stored = schema(LayoutKind::Fixed, &[("amount", "u16")]);
	let destination = schema(LayoutKind::Fixed, &[("amount", "u64")]);
	let defined = no_defined();

	let plan = automatic_move_plan(&stored, &SourceIntent::default(), &destination, &defined);
	assert!(plan.is_none(), "a width change is not provable");
	assert_eq!(
		transition_mode(&stored, &SourceIntent::default(), &destination),
		TransitionMode::Manual
	);

	// Recording that mode reproduces an intent that still refuses to generate.
	let recorded = SourceIntent {
		force_manual: true,
		..SourceIntent::default()
	};
	assert!(recorded.manual.is_empty());
	assert!(
		automatic_move_plan(&stored, &recorded, &destination, &defined).is_none(),
		"a recorded manual transition is never re-derived as automatic"
	);
}

/// A recorded manual transition describes only the hop it was written for.
/// The change that follows it is a fresh diff: seeding that new hop with the
/// previous hop's manual mode would brand every later hop manual forever, even
/// one the byte-level proof fully justifies.
#[test]
fn a_manual_hop_does_not_brand_later_hops_manual() {
	let fixture = published_fixture_with(&[("value", "u64")]);
	publish_current(&fixture);

	// A same-name width change has no automatic proof, so v0 -> v1 is manual.
	write_state_source(&fixture, "value: u32");
	let manual_hop =
		create_migrations(&fixture.root).unwrap_or_else(|error| panic!("manual make: {error:?}"));
	assert_eq!(manual_hop.advanced_versions, ["account:1:01@1".to_owned()]);

	// Publishing v1 freezes it, but only once the developer replaces the TODO
	// body; the narrowing implementation mirrors what a developer would write.
	let stub_path = fixture
		.root
		.join("migrations/transitions/account_1_01/v0_to_v1.rs");
	let stub = std::fs::read_to_string(&stub_path)
		.unwrap_or_else(|error| panic!("read transition stub: {error}"));
	let implemented = stub
		.replace(
			"// TODO(pina-manual-migration): the source shape is preflighted; this conversion \
			 must be total and fully initialize destination.",
			"// Narrows the u64 value into u32, saturating at u32::MAX.",
		)
		.replace(
			"\tlet _ = data;\n}",
			concat!(
				"\tlet wide = u64::from_le_bytes(data[2..10].try_into().unwrap());\n",
				"\tlet narrowed = u32::try_from(wide).unwrap_or(u32::MAX);\n",
				"\tdata[2..6].copy_from_slice(&narrowed.to_le_bytes());\n",
				"\tdata[6..10].fill(0);\n",
				"}",
			),
		);
	assert_ne!(
		stub, implemented,
		"the stub TODO body should be replaceable"
	);
	std::fs::write(&stub_path, implemented)
		.unwrap_or_else(|error| panic!("write transition: {error}"));
	create_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("refresh draft hash: {error:?}"));
	publish_current(&fixture);

	// Freezing v1 makes the next source change a new adjacent hop. Adding a
	// field is provable, so it must record automatic despite the manual hop
	// beneath it.
	write_state_source(&fixture, "value: u32, extra: u64");
	let automatic_hop = create_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("make after manual hop: {error:?}"));
	assert_eq!(
		automatic_hop.advanced_versions,
		["account:1:01@2".to_owned()]
	);
	let manifest = load_manifest(&fixture.root.join(MANIFEST_PATH))
		.unwrap_or_else(|error| panic!("load manifest: {error:?}"))
		.expect("fixture manifest");
	let later = manifest.contracts["account:1:01"].versions[2]
		.transition
		.as_ref()
		.expect("the new hop carries a transition");
	assert_eq!(later.mode, TransitionMode::Automatic);

	// The manual hop itself keeps its recorded mode: the flag belongs to the
	// hop that earned it, and a refresh of that draft still replays it.
	let manual = manifest.contracts["account:1:01"].versions[1]
		.transition
		.as_ref()
		.expect("the manual hop carries a transition");
	assert_eq!(manual.mode, TransitionMode::Manual);
}

/// A compact layout has no fixed offsets to prove, so the plan refuses it and
/// the developer owns the conversion. Both directions of the pair are covered:
/// compact source, compact destination, and the mixed shape.
#[test]
fn automatic_plan_refuses_every_non_fixed_layout() {
	let fixed = schema(LayoutKind::Fixed, &[("name", "u64")]);
	let compact = schema(LayoutKind::Compact, &[("name", "String<8>")]);
	let intent = SourceIntent {
		renames: vec![pin_rename("name", "name")],
		dropped: BTreeSet::from(["name".to_owned()]),
		..SourceIntent::default()
	};
	let defined = no_defined();

	for (stored, destination) in [(&compact, &compact), (&compact, &fixed), (&fixed, &compact)] {
		assert!(
			automatic_move_plan(stored, &intent, destination, &defined).is_none(),
			"a non-fixed layout ({:?} -> {:?}) must stay manual",
			stored.layout,
			destination.layout
		);
	}
}

/// A flag removal against a persisted manual conversion fails closed, mirroring
/// the check for a persisted rename. Both are answers about what happens to one
/// field's bytes, so a stale `pina.toml` must not silently drop the conversion.
#[test]
fn flag_removals_contradicting_a_persisted_manual_answer_fail_closed() {
	let persisted = crate::project::MigrationsAnswersConfig {
		rename: Vec::new(),
		assume_removed: Vec::new(),
		manual: vec!["name".to_owned()],
	};
	let rejection = MigrationAnswers::from_layers_with_manual(
		&persisted,
		&[],
		&["name".to_owned()],
		&[],
		false,
	)
	.expect_err("a flag removal cannot contradict a persisted manual conversion");
	assert!(
		rejection.contains("contradicts the persisted manual conversion"),
		"{rejection}"
	);
}

/// The manual stub's offset comment shows each field's stored range beside its
/// destination range, aligned in fixed columns. These tests exercise the
/// comment directly: every layout family, rename pairing, and annotation.
#[test]
fn offset_comment_aligns_fixed_removal_and_addition() {
	let stored = schema(
		LayoutKind::Fixed,
		&[("authority", "Address"), ("value", "u64"), ("memo", "u16")],
	);
	let destination = schema(
		LayoutKind::Fixed,
		&[("authority", "Address"), ("memo", "u16"), ("flags", "u8")],
	);

	let comment = layout_comment(&stored, &destination, &[], &no_defined());
	let lines: Vec<&str> = comment.trim_end().split('\n').collect();
	assert_eq!(
		lines[0], "// Payload offsets, relative to the version envelope header:",
		"{comment}"
	);
	// The header row and every field row share the same column padding.
	assert_eq!(lines[1], "// field      stored  destination", "{comment}");
	// Rows follow stored declaration order, then added fields in destination
	// order, so a reader scans the stored layout top to bottom.
	assert_eq!(lines[2], "// authority  0..32   0..32", "{comment}");
	assert_eq!(
		lines[3], "// value      32..40  -            (removed)",
		"{comment}"
	);
	assert_eq!(lines[4], "// memo       40..42  32..34", "{comment}");
	assert_eq!(
		lines[5], "// flags      -       34..35       (added)",
		"{comment}"
	);
	assert!(
		!comment.contains("  \n"),
		"no row may end in trailing padding: {comment:?}"
	);
}

#[test]
fn offset_comment_pairs_a_renamed_field_under_its_new_name() {
	let stored = schema(
		LayoutKind::Fixed,
		&[("authority", "Address"), ("first_name", "String<8>")],
	);
	let destination = schema(
		LayoutKind::Fixed,
		&[("authority", "Address"), ("name", "String<20>")],
	);
	let renames = vec![pin_rename("first_name", "name")];
	let comment = layout_comment(&stored, &destination, &renames, &no_defined());
	assert!(
		comment.contains("// name       32..41  32..53"),
		"the renamed field shows its stored bytes under the new name: {comment}"
	);
	assert!(
		!comment.contains("first_name"),
		"the stored name must not appear as its own row: {comment}"
	);
}

#[test]
fn offset_comment_annotates_compact_tails() {
	let stored = schema(
		LayoutKind::Fixed,
		&[("owner", "Address"), ("balance", "u64")],
	);
	let destination = schema(
		LayoutKind::Compact,
		&[
			("owner", "Address"),
			("title", "String<12>"),
			("tags", "Vec<u16, 3>"),
		],
	);

	let comment = layout_comment(&stored, &destination, &[], &no_defined());
	assert!(
		comment.contains("// balance  32..40  -            (removed)"),
		"{comment}"
	);
	assert!(
		comment.contains("(string prefix, capacity 12)"),
		"a string tail's prefix location and capacity are named: {comment}"
	);
	assert!(
		comment.contains("(vector prefix, capacity 3, 2-byte elements)"),
		"a vector tail's element width is named: {comment}"
	);
	// The title tail's prefix sits at payload offset 32: one presence byte the
	// conversion must read before its payload.
	assert!(
		comment.contains("title") && comment.contains("32..33"),
		"tail prefix ranges are exact: {comment}"
	);
}

#[test]
fn offset_comment_marks_optional_tails_and_header_fields() {
	let source = schema(
		LayoutKind::Compact,
		&[("title", "String<12>"), ("note", "Option<String<64>>")],
	);
	let destination = schema(
		LayoutKind::Compact,
		&[
			("title", "String<12>"),
			("note", "Option<String<64>>"),
			("tags", "Vec<u32, 5>"),
		],
	);
	let comment = layout_comment(&source, &destination, &[], &no_defined());
	assert!(
		comment.contains("optional"),
		"an optional tail's presence byte is named: {comment}"
	);
	assert!(
		comment.contains("(vector prefix, capacity 5, 4-byte elements)"),
		"{comment}"
	);
}

/// The stub embeds the comment, so the developer opening the file sees the
/// offsets without running anything.
#[test]
fn manual_stub_embeds_the_offset_comment() {
	let account = ContractIdentity::try_new(ContractKind::Account, 1, 1).unwrap();
	let source = SchemaVersion {
		schema: schema(LayoutKind::Fixed, &[("value", "u64")]),
		process: None,
		transition: None,
	};
	let destination = schema(LayoutKind::Fixed, &[("value", "u32")]);
	let generated = manual_transition_source(
		&account,
		MigrationVersionType::U8,
		&source,
		0,
		1,
		&destination,
		&[],
		&no_defined(),
	)
	.unwrap_or_else(|error| panic!("stub: {error:?}"));
	assert!(
		generated.contains("// Payload offsets, relative to the version envelope header:"),
		"{generated}"
	);
	assert!(generated.contains("// value  0..8    0..4"), "{generated}");
}

/// A hand-built schema the grammar rejects has no physical layout, so it
/// contributes no offset rows instead of failing the comment. `try_new` refuses
/// such a schema, which is why the generator's own schemas always carry one.
#[test]
fn offset_comment_skips_a_schema_the_grammar_rejects() {
	let unphysical = DataSchema {
		layout: LayoutKind::Fixed,
		fields: vec![FieldSchema {
			name: "value".to_owned(),
			rust_type: "NotAType".to_owned(),
		}],
	};
	assert!(
		unphysical.physical().is_err(),
		"the fixture must be a schema the grammar rejects"
	);

	let valid = schema(LayoutKind::Fixed, &[("value", "u64")]);
	let defined = no_defined();
	let comment = layout_comment(&unphysical, &valid, &[], &defined);
	// The stored side contributes nothing, so the destination field reads as an
	// addition that the conversion must initialize.
	assert!(
		comment.contains("value"),
		"the destination rows still render: {comment}"
	);
	// With neither side physical there are no rows at all, so only the header
	// and its column labels remain.
	let header_only = layout_comment(&unphysical, &unphysical, &[], &defined);
	assert_eq!(
		header_only.lines().count(),
		2,
		"the header and column row remain: {header_only}"
	);
	assert!(!header_only.contains("value"), "{header_only}");
}

/// A paired compact row describes the shape the conversion writes, not the one
/// it reads. Growing `String<12>` to `String<20>` keeps the stored range beside
/// the destination's, and the note must name the capacity the developer has to
/// write — the stored capacity would be a lie about the destination layout.
#[test]
fn offset_comment_prefers_the_destination_capacity_on_a_paired_row() {
	let stored = schema(LayoutKind::Compact, &[("title", "String<12>")]);
	let destination = schema(LayoutKind::Compact, &[("title", "String<20>")]);
	let defined = no_defined();
	let comment = layout_comment(&stored, &destination, &[], &defined);
	assert!(
		comment.contains("(string prefix, capacity 20)"),
		"the destination capacity is the one to write: {comment}"
	);
	assert!(
		!comment.contains("capacity 12"),
		"the stored capacity must not be offered as the destination shape: {comment}"
	);

	// A paired fixed row has a note on neither side, so none is fabricated.
	let fixed_stored = schema(LayoutKind::Fixed, &[("value", "u64")]);
	let fixed_destination = schema(LayoutKind::Fixed, &[("value", "u32"), ("added", "u8")]);
	let fixed_comment = layout_comment(&fixed_stored, &fixed_destination, &[], &defined);
	assert!(
		!fixed_comment.contains("(string prefix"),
		"fixed rows carry no compact note: {fixed_comment}"
	);
}

/// Write a program with one `Go` instruction and one `Done` event.
///
/// `instruction_args` and `event_fields` are inserted into the attribute
/// argument lists, so a test can add `migrations` or `migrations = false`.
fn write_versioned_program(
	fixture: &PublicationFixture,
	instruction_args: &str,
	instruction_fields: &str,
	accounts: &str,
	event_fields: &str,
) {
	std::fs::write(
		fixture.root.join("src/lib.rs"),
		format!(
			"use pina::*;\ndeclare_id!(\"{}\");\n#[discriminator]\nenum Ix {{ Go = 0 }}\n#[discriminator]\nenum \
			 Ev {{ Done = 0 }}\n#[instruction(discriminator = Ix::Go{instruction_args})]\nstruct \
			 GoInstruction {{ {instruction_fields} }}\n#[event(discriminator = \
			 Ev::Done)]\nstruct DoneEvent {{ {event_fields} }}\n#[derive(Accounts)]\npub struct \
			 GoAccounts<'a> {{ {accounts} }}\nimpl<'a> ProcessAccountInfos<'a> for GoAccounts<'a> \
			 {{ fn process(self, _data: &[u8]) -> ProgramResult {{ Ok(()) }} }}\npub fn \
			 process_instruction(program_id: &Address, accounts: &mut [AccountView], data: &[u8]) \
			 -> ProgramResult {{ let instruction: Ix = parse_instruction(program_id, &ID, data)?; \
			 match instruction {{ Ix::Go => GoAccounts::try_from((program_id, \
			 accounts))?.process(data) }} }}\n",
			fixture.program_id
		),
	)
	.unwrap_or_else(|error| panic!("write versioned program: {error}"));
}

/// Record `auto` as the fixture's policy in an otherwise empty manifest, the
/// state a program is in after `create --auto` with nothing yet declared.
fn configure_auto(fixture: &PublicationFixture, auto: &str) {
	let mut manifest =
		MigrationManifest::new(fixture.program_id.to_owned(), MigrationVersionType::U8);
	manifest.auto = auto
		.parse()
		.unwrap_or_else(|error| panic!("test policy: {error}"));
	write_json_atomic(&fixture.root.join(MANIFEST_PATH), &manifest)
		.unwrap_or_else(|error| panic!("write manifest: {error}"));
	std::fs::write(
		fixture.root.join("build.rs"),
		"fn main() {\n\tprintln!(\"cargo:rerun-if-changed=migrations/manifest.json\");\n}\n",
	)
	.unwrap_or_else(|error| panic!("write build script: {error}"));
}

/// Run `create` with `--auto auto`.
fn create_with_policy(
	fixture: &PublicationFixture,
	auto: &str,
) -> Result<CreateMigrationsOutput, MigrationError> {
	let mut answers = MigrationAnswers::default();
	answers.set_policy(
		Some(
			auto.parse()
				.unwrap_or_else(|error| panic!("test policy: {error}")),
		),
		None,
	);
	create_migrations_with_answers(&fixture.root, &answers)
}

/// A versioned fixture with nothing recorded yet.
fn versioned_fixture(auto: &str) -> PublicationFixture {
	let fixture = migration_fixture();
	std::fs::remove_file(fixture.root.join(PUBLICATIONS_PATH))
		.unwrap_or_else(|error| panic!("reset publications: {error}"));
	configure_auto(&fixture, auto);
	write_versioned_program(
		&fixture,
		"",
		"value: u8",
		"pub payer: &'a AccountView",
		"value: u8",
	);
	fixture
}

fn read_manifest(fixture: &PublicationFixture) -> MigrationManifest {
	load_manifest(&fixture.root.join(MANIFEST_PATH))
		.unwrap_or_else(|error| panic!("read manifest: {error}"))
		.unwrap_or_else(|| panic!("the manifest exists"))
}

#[test]
fn an_auto_policy_records_instructions_without_an_envelope() {
	let fixture = versioned_fixture("instructions");
	let output =
		create_migrations(&fixture.root).unwrap_or_else(|error| panic!("create baseline: {error}"));
	assert_eq!(
		output.created_contracts,
		vec!["instruction:1:00".to_owned()]
	);

	let manifest = read_manifest(&fixture);
	let history = &manifest.contracts["instruction:1:00"];
	assert!(!history.envelope);
	assert!(!history.is_migrated());
	let statuses = check_migrations(&fixture.root).unwrap_or_else(|error| panic!("check: {error}"));
	assert_eq!(statuses.len(), 1);
	assert!(!statuses[0].envelope);
	assert_eq!(statuses[0].versions_remaining, 0);

	// Recording a new snapshot-only instruction on a live program adds no
	// byte to the wire, so no envelope acknowledgement is needed.
	publish_current(&fixture);
	std::fs::write(
		fixture.root.join("src/lib.rs"),
		std::fs::read_to_string(fixture.root.join("src/lib.rs"))
			.unwrap_or_else(|error| panic!("read source: {error}"))
			.replace("enum Ix { Go = 0 }", "enum Ix { Go = 0, Stop = 1 }")
			.replace(
				"#[event(",
				"#[instruction(discriminator = Ix::Stop)]\nstruct StopInstruction {}\n#[event(",
			)
			.replace(
				"Ix::Go => GoAccounts::try_from((program_id, accounts))?.process(data) }",
				"Ix::Go | Ix::Stop => GoAccounts::try_from((program_id, \
				 accounts))?.process(data) }",
			),
	)
	.unwrap_or_else(|error| panic!("add instruction: {error}"));
	let output = create_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("record a second instruction: {error}"));
	assert_eq!(
		output.created_contracts,
		vec!["instruction:1:01".to_owned()]
	);
}

#[test]
fn a_published_unenveloped_instruction_only_appends_optional_accounts() {
	let fixture = versioned_fixture("instructions");
	create_migrations(&fixture.root).unwrap_or_else(|error| panic!("create baseline: {error}"));
	publish_current(&fixture);

	// No byte names a layout, so a published payload cannot change.
	write_versioned_program(
		&fixture,
		"",
		"value: u8, memo: u16",
		"pub payer: &'a AccountView",
		"value: u8",
	);
	let error = create_migrations(&fixture.root).expect_err("a published payload is fixed");
	assert!(
		matches!(error, MigrationError::PublishedPayloadChanged { .. }),
		"{error}"
	);

	// Appended optional accounts are compatible and need no version.
	write_versioned_program(
		&fixture,
		"",
		"value: u8",
		"pub payer: &'a AccountView, pub referrer: Option<&'a AccountView>",
		"value: u8",
	);
	let output = create_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("append an optional account: {error}"));
	assert_eq!(
		output.extended_processes,
		vec!["instruction:1:00@0".to_owned()]
	);
	let manifest = read_manifest(&fixture);
	let history = &manifest.contracts["instruction:1:00"];
	assert_eq!(history.versions.len(), 1);
	assert_eq!(
		history.versions[0]
			.process
			.as_ref()
			.map(|process| process.accounts.len()),
		Some(2)
	);

	// A required account would break every existing request.
	write_versioned_program(
		&fixture,
		"",
		"value: u8",
		"pub payer: &'a AccountView, pub referrer: Option<&'a AccountView>, pub treasury: &'a \
		 AccountView",
		"value: u8",
	);
	let error = create_migrations(&fixture.root).expect_err("a required account is breaking");
	assert!(
		matches!(error, MigrationError::ProcessChanged { .. }),
		"{error}"
	);
}

#[test]
fn a_published_instruction_ignores_client_hint_changes() {
	// Both a snapshot-only instruction and an enveloped one.
	for instruction_args in ["", ", migrations"] {
		let fixture = versioned_fixture("instructions");
		write_versioned_program(
			&fixture,
			instruction_args,
			"value: u8",
			"pub payer: &'a AccountView",
			"value: u8",
		);
		create_migrations(&fixture.root).unwrap_or_else(|error| panic!("create baseline: {error}"));
		publish_current(&fixture);
		let manifest_path = fixture.root.join(MANIFEST_PATH);
		let recorded =
			std::fs::read(&manifest_path).unwrap_or_else(|error| panic!("read: {error}"));

		// Generated clients now fill in `payer`, but the account list is the
		// same: the slot gains a `defaultValue` hint and nothing else.
		write_versioned_program(
			&fixture,
			instruction_args,
			"value: u8",
			"#[pina(validate(address = system::ID))] pub payer: &'a AccountView",
			"value: u8",
		);
		check_migrations(&fixture.root)
			.unwrap_or_else(|error| panic!("a hint is not drift ({instruction_args}): {error}"));
		let output = create_migrations(&fixture.root).unwrap_or_else(|error| {
			panic!("a hint needs no version ({instruction_args}): {error}")
		});
		assert_eq!(output.unchanged_contracts, ["instruction:1:00"]);
		assert!(output.extended_processes.is_empty() && output.updated_drafts.is_empty());
		let carried = std::fs::read(&manifest_path).unwrap_or_else(|error| panic!("read: {error}"));
		assert_eq!(carried, recorded, "the published snapshot keeps its hints");

		// A wire fact still breaks the published account list.
		write_versioned_program(
			&fixture,
			instruction_args,
			"value: u8",
			"#[pina(validate(signer))] pub payer: &'a AccountView",
			"value: u8",
		);
		let error = check_migrations(&fixture.root).expect_err("a new signer is drift");
		assert!(
			matches!(error, MigrationError::SchemaDrift { .. }),
			"{error}"
		);
		let error = create_migrations(&fixture.root).expect_err("a new signer is breaking");
		assert!(
			matches!(error, MigrationError::ProcessChanged { .. }),
			"{error}"
		);
	}
}

#[test]
fn an_unpublished_draft_carries_its_hints_until_a_wire_change() {
	let fixture = versioned_fixture("instructions");
	create_migrations(&fixture.root).unwrap_or_else(|error| panic!("create baseline: {error}"));
	let process = |fixture: &PublicationFixture| {
		read_manifest(fixture).contracts["instruction:1:00"].versions[0]
			.process
			.clone()
			.unwrap_or_else(|| panic!("an instruction records a process"))
	};

	write_versioned_program(
		&fixture,
		"",
		"value: u8",
		"#[pina(validate(address = system::ID))] pub payer: &'a AccountView",
		"value: u8",
	);
	let output = create_migrations(&fixture.root).unwrap_or_else(|error| panic!("hint: {error}"));
	assert_eq!(output.unchanged_contracts, ["instruction:1:00"]);
	assert_eq!(process(&fixture).accounts[0].default_value, None);

	// The next wire change replaces the draft, hints included.
	write_versioned_program(
		&fixture,
		"",
		"value: u8",
		"#[pina(validate(address = system::ID))] pub payer: &'a mut AccountView",
		"value: u8",
	);
	let output = create_migrations(&fixture.root).unwrap_or_else(|error| panic!("wire: {error}"));
	assert_eq!(output.updated_drafts, ["instruction:1:00@0"]);
	let recorded = process(&fixture);
	assert!(recorded.accounts[0].writable);
	assert_eq!(
		recorded.accounts[0].default_value.as_deref(),
		Some("publicKey:11111111111111111111111111111111")
	);
}

#[test]
fn an_instruction_changes_framing_only_while_unpublished() {
	let fixture = versioned_fixture("instructions");
	create_migrations(&fixture.root).unwrap_or_else(|error| panic!("create baseline: {error}"));

	// Unpublished: opting in restarts the history with an envelope.
	write_versioned_program(
		&fixture,
		", migrations",
		"value: u8",
		"pub payer: &'a AccountView",
		"value: u8",
	);
	let output = create_migrations(&fixture.root).unwrap_or_else(|error| panic!("opt in: {error}"));
	assert_eq!(output.updated_drafts, vec!["instruction:1:00@0".to_owned()]);
	assert!(read_manifest(&fixture).contracts["instruction:1:00"].envelope);

	// Published: dropping the token would strip the version byte.
	publish_current(&fixture);
	write_versioned_program(
		&fixture,
		"",
		"value: u8",
		"pub payer: &'a AccountView",
		"value: u8",
	);
	let error = check_migrations(&fixture.root).expect_err("check sees the removal");
	assert!(
		matches!(error, MigrationError::EnvelopeRemoval { .. }),
		"{error}"
	);
	let error = create_migrations(&fixture.root).expect_err("create refuses the removal");
	assert!(
		matches!(error, MigrationError::EnvelopeRemoval { .. }),
		"{error}"
	);
}

#[test]
fn a_published_snapshot_cannot_gain_an_envelope() {
	let fixture = versioned_fixture("instructions");
	create_migrations(&fixture.root).unwrap_or_else(|error| panic!("create baseline: {error}"));
	publish_current(&fixture);

	write_versioned_program(
		&fixture,
		", migrations",
		"value: u8",
		"pub payer: &'a AccountView",
		"value: u8",
	);
	let error = check_migrations(&fixture.root).expect_err("check sees the new envelope");
	assert!(
		matches!(error, MigrationError::SchemaDrift { .. }),
		"{error}"
	);
	let error = create_migrations(&fixture.root).expect_err("create refuses the new envelope");
	assert!(
		matches!(error, MigrationError::EnvelopeAddition { .. }),
		"{error}"
	);
	assert!(error.to_string().contains("Declare a new discriminator"));
}

#[test]
fn opting_out_releases_a_snapshot_without_an_envelope() {
	let fixture = versioned_fixture("instructions");
	create_migrations(&fixture.root).unwrap_or_else(|error| panic!("create baseline: {error}"));
	publish_current(&fixture);

	write_versioned_program(
		&fixture,
		", migrations = false",
		"value: u8",
		"pub payer: &'a AccountView",
		"value: u8",
	);
	let error = check_migrations(&fixture.root).expect_err("the snapshot is stale");
	assert!(
		matches!(error, MigrationError::StaleSnapshot { .. }),
		"{error}"
	);
	let output = create_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("release the snapshot: {error}"));
	assert_eq!(
		output.released_snapshots,
		vec!["instruction:1:00".to_owned()]
	);
	assert!(read_manifest(&fixture).contracts.is_empty());
}

#[test]
fn dropping_instructions_from_the_policy_releases_their_snapshots() {
	let fixture = versioned_fixture("instructions,accounts");
	create_migrations(&fixture.root).unwrap_or_else(|error| panic!("create baseline: {error}"));

	let output = create_with_policy(&fixture, "accounts")
		.unwrap_or_else(|error| panic!("release by policy: {error}"));
	assert_eq!(
		output.released_snapshots,
		vec!["instruction:1:00".to_owned()]
	);
}

#[test]
fn events_are_versioned_without_transitions() {
	let fixture = versioned_fixture("events");
	create_migrations(&fixture.root).unwrap_or_else(|error| panic!("create baseline: {error}"));

	// A draft is replaced in place.
	write_versioned_program(
		&fixture,
		"",
		"value: u8",
		"pub payer: &'a AccountView",
		"value: u16",
	);
	let output =
		create_migrations(&fixture.root).unwrap_or_else(|error| panic!("draft event: {error}"));
	assert_eq!(output.updated_drafts, vec!["event:1:00@0".to_owned()]);
	let output =
		create_migrations(&fixture.root).unwrap_or_else(|error| panic!("unchanged event: {error}"));
	assert_eq!(output.unchanged_contracts, vec!["event:1:00".to_owned()]);

	// A published event gains a version and nothing to convert.
	publish_current(&fixture);
	write_versioned_program(
		&fixture,
		"",
		"value: u8",
		"pub payer: &'a AccountView",
		"value: u16, memo: u8",
	);
	let output =
		create_migrations(&fixture.root).unwrap_or_else(|error| panic!("advance event: {error}"));
	assert_eq!(output.advanced_versions, vec!["event:1:00@1".to_owned()]);
	assert!(output.manual_transitions.is_empty());
	let manifest = read_manifest(&fixture);
	let history = &manifest.contracts["event:1:00"];
	assert_eq!(history.versions.len(), 2);
	assert!(
		history
			.versions
			.iter()
			.all(|version| version.transition.is_none())
	);
	assert!(!fixture.root.join("migrations/transitions").exists());
	check_migrations(&fixture.root).unwrap_or_else(|error| panic!("check event: {error}"));

	// The next draft on top of the published version is replaced in place.
	write_versioned_program(
		&fixture,
		"",
		"value: u8",
		"pub payer: &'a AccountView",
		"value: u16, memo: u16",
	);
	let output = create_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("replace event draft: {error}"));
	assert_eq!(output.updated_drafts, vec!["event:1:00@1".to_owned()]);
}

#[test]
fn an_added_instruction_argument_needs_a_manual_transition() {
	let fixture = versioned_fixture("none");
	write_versioned_program(
		&fixture,
		", migrations",
		"value: u8",
		"pub payer: &'a AccountView",
		"value: u8",
	);
	create_migrations(&fixture.root).unwrap_or_else(|error| panic!("create baseline: {error}"));
	publish_current(&fixture);

	// A zero-filled argument would be indistinguishable from a client's zero.
	write_versioned_program(
		&fixture,
		", migrations",
		"value: u8, limit: u16",
		"pub payer: &'a AccountView",
		"value: u8",
	);
	let output = create_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("advance instruction: {error}"));
	assert_eq!(
		output.advanced_versions,
		vec!["instruction:1:00@1".to_owned()]
	);
	assert_eq!(output.manual_transitions.len(), 1);
	let manifest = read_manifest(&fixture);
	assert_eq!(
		manifest.contracts["instruction:1:00"].versions[1]
			.transition
			.as_ref()
			.map(|transition| transition.mode),
		Some(TransitionMode::Manual)
	);
}

#[test]
fn a_published_enveloped_instruction_appends_optional_accounts_in_place() {
	let fixture = versioned_fixture("none");
	write_versioned_program(
		&fixture,
		", migrations",
		"value: u8",
		"pub payer: &'a AccountView",
		"value: u8",
	);
	create_migrations(&fixture.root).unwrap_or_else(|error| panic!("create baseline: {error}"));
	publish_current(&fixture);

	write_versioned_program(
		&fixture,
		", migrations",
		"value: u8",
		"pub payer: &'a AccountView, pub referrer: Option<&'a AccountView>",
		"value: u8",
	);
	let output = create_migrations(&fixture.root)
		.unwrap_or_else(|error| panic!("append an optional account: {error}"));
	assert_eq!(
		output.extended_processes,
		vec!["instruction:1:00@0".to_owned()]
	);
	assert!(output.advanced_versions.is_empty());
	assert_eq!(
		read_manifest(&fixture).contracts["instruction:1:00"]
			.versions
			.len(),
		1
	);
}

#[test]
fn manifest_version_type_reports_absent_invalid_and_configured_widths() {
	let temp = TempDir::new().expect("temp dir");
	assert_eq!(manifest_version_type(temp.path()), None);

	let manifest_path = temp.path().join(MANIFEST_PATH);
	std::fs::create_dir_all(manifest_path.parent().expect("manifest parent"))
		.expect("create manifest dir");
	std::fs::write(&manifest_path, "not valid json").expect("write invalid manifest");
	assert_eq!(manifest_version_type(temp.path()), None);

	for version_type in [MigrationVersionType::U16, MigrationVersionType::U8] {
		let manifest =
			MigrationManifest::new("11111111111111111111111111111111".to_owned(), version_type);
		std::fs::write(
			&manifest_path,
			serde_json::to_vec_pretty(&manifest).expect("serialize manifest"),
		)
		.expect("write manifest");
		assert_eq!(manifest_version_type(temp.path()), Some(version_type));
	}
}

#[test]
fn manifest_auto_policy_reports_absent_invalid_and_configured_policies() {
	let temp = TempDir::new().expect("temp dir");
	assert_eq!(manifest_auto_policy(temp.path()), MigrationAuto::none());

	let manifest_path = temp.path().join(MANIFEST_PATH);
	std::fs::create_dir_all(manifest_path.parent().expect("manifest parent"))
		.expect("create manifest dir");
	std::fs::write(&manifest_path, "not valid json").expect("write invalid manifest");
	assert_eq!(manifest_auto_policy(temp.path()), MigrationAuto::none());

	let mut manifest = MigrationManifest::new(
		"11111111111111111111111111111111".to_owned(),
		MigrationVersionType::U16,
	);
	manifest.auto = MigrationAuto::all();
	std::fs::write(
		&manifest_path,
		serde_json::to_vec_pretty(&manifest).expect("serialize manifest"),
	)
	.expect("write manifest");
	assert_eq!(manifest_auto_policy(temp.path()), MigrationAuto::all());
}

#[test]
fn scan_current_contracts_distinguishes_compact_and_fixed_instructions() {
	let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
	let project = Project::discover(&workspace.join("examples/compact_instructions_program"))
		.expect("compact_instructions_program should discover");
	let program = scan_current_contracts(&project, &pina_abi::MigrationAuto::all())
		.expect("compact_instructions_program should scan");

	let fixed_ix = program
		.contracts
		.iter()
		.find(|contract| contract.rust_name == "InitializeIx")
		.expect("InitializeIx should be scanned");
	assert_eq!(fixed_ix.schema.layout, LayoutKind::Fixed);

	let compact_ix = program
		.contracts
		.iter()
		.find(|contract| contract.rust_name == "PostMemoIx")
		.expect("PostMemoIx should be scanned");
	assert_eq!(compact_ix.schema.layout, LayoutKind::Compact);
}

#[test]
fn publication_options_support_non_freezing_devnet_and_staged_buffer_finalization() {
	let fixture = migration_fixture();
	create_migrations(&fixture.root).expect("create baseline");
	let digest: [u8; 32] =
		Sha256::digest(std::fs::read(&fixture.artifact).expect("read fixture artifact")).into();
	let hex_sha = hex_digest(digest);

	// Finalizing with no pending publication is a no-op returning Ok(None).
	assert_eq!(
		finalize_pending_publication(&fixture.root, fixture.program_id, &hex_sha)
			.expect("no pending is ok"),
		None
	);

	// 1) Non-freezing devnet publication: records receipt with environment and freezes=false
	// without populating `frozen`, so v0 remains editable in place!
	let devnet_opts = PublicationOptions {
		freezes: false,
		buffer_address: None,
		environment: Some("devnet".to_owned()),
	};
	let first = begin_publication_attempt_with_options(
		&fixture.root,
		"devnet",
		"https://api.devnet.solana.com",
		fixture.program_id,
		&fixture.artifact,
		digest,
		&devnet_opts,
	)
	.expect("begin non-freezing attempt")
	.expect("pending attempt");
	assert!(first.fresh);
	assert!(!first.pending.freezes);
	assert!(first.pending.pins.is_empty());
	assert_eq!(first.pending.environment.as_deref(), Some("devnet"));

	// Retrying with identical options is idempotent (fresh = false).
	let retry = begin_publication_attempt_with_options(
		&fixture.root,
		"devnet",
		"https://api.devnet.solana.com",
		fixture.program_id,
		&fixture.artifact,
		digest,
		&devnet_opts,
	)
	.expect("retry identical non-freezing attempt")
	.expect("resumed attempt");
	assert!(!retry.fresh);

	// Differing freezes or environment rejects while pending.
	for bad_opts in [
		PublicationOptions {
			freezes: true,
			..devnet_opts.clone()
		},
		PublicationOptions {
			environment: Some("staging".to_owned()),
			..devnet_opts.clone()
		},
	] {
		assert!(matches!(
			begin_publication_attempt_with_options(
				&fixture.root,
				"devnet",
				"https://api.devnet.solana.com",
				fixture.program_id,
				&fixture.artifact,
				digest,
				&bad_opts,
			),
			Err(MigrationError::PublicationPending { .. })
		));
	}

	let devnet_receipt = record_publication(
		&fixture.root,
		"devnet",
		"https://api.devnet.solana.com",
		fixture.program_id,
		&fixture.artifact,
		digest,
	)
	.expect("record devnet receipt")
	.expect("receipt");
	assert!(!devnet_receipt.freezes);
	assert_eq!(devnet_receipt.environment.as_deref(), Some("devnet"));

	// Because devnet did not freeze v0, updating State edits v0 in place instead of bumping to v1.
	write_state_source(&fixture, "value: u16");
	let refreshed = create_migrations(&fixture.root).expect("edit unfrozen v0 in place");
	assert!(refreshed.advanced_versions.is_empty());

	// 2) Freezing mainnet staged buffer publication -> finalize_pending_publication.
	let buffer_addr = "11111111111111111111111111111111".to_owned();
	let mainnet_opts = PublicationOptions {
		freezes: true,
		buffer_address: Some(buffer_addr.clone()),
		environment: Some("mainnet".to_owned()),
	};
	let staged = begin_publication_attempt_with_options(
		&fixture.root,
		"mainnet",
		"https://api.mainnet-beta.solana.com",
		fixture.program_id,
		&fixture.artifact,
		digest,
		&mainnet_opts,
	)
	.expect("stage freezing buffer")
	.expect("staged pending");
	assert!(staged.fresh);
	assert!(staged.pending.freezes);
	assert!(!staged.pending.pins.is_empty());
	assert_eq!(
		staged.pending.buffer_address.as_deref(),
		Some(buffer_addr.as_str())
	);
	assert_eq!(staged.pending.environment.as_deref(), Some("mainnet"));

	// Mismatched program ID fails closed and preserves pending record.
	assert!(matches!(
		finalize_pending_publication(&fixture.root, "11111111111111111111111111111111", &hex_sha,),
		Err(MigrationError::PublicationProgramMismatch { .. })
	));
	// Mismatched executable hash fails closed and preserves pending record.
	assert!(matches!(
		finalize_pending_publication(&fixture.root, fixture.program_id, &"0".repeat(64)),
		Err(MigrationError::MissingPendingPublication)
	));

	// Missing manifest fails closed while pending exists.
	let manifest_path = fixture.root.join(MANIFEST_PATH);
	let saved_manifest = std::fs::read(&manifest_path).expect("read manifest backup");
	std::fs::remove_file(&manifest_path).expect("remove manifest temporarily");
	assert!(matches!(
		finalize_pending_publication(&fixture.root, fixture.program_id, &hex_sha),
		Err(MigrationError::InvalidHistory(_))
	));
	std::fs::write(&manifest_path, saved_manifest).expect("restore manifest");

	// Happy path promotes pending buffer into a frozen immutable receipt.
	let finalized = finalize_pending_publication(&fixture.root, fixture.program_id, &hex_sha)
		.expect("finalize matching buffer")
		.expect("finalized receipt");
	assert!(finalized.freezes);
	assert!(!finalized.abandoned);
	assert_eq!(finalized.environment.as_deref(), Some("mainnet"));
	assert_eq!(finalized.executable_sha256, hex_sha);

	let ledger = load_publication_ledger(&fixture.root.join(PUBLICATIONS_PATH)).expect("ledger");
	assert!(ledger.pending.is_none());
	assert!(ledger.frozen.contains_key("account:1:01"));
	assert_eq!(ledger.receipts.len(), 2);

	// 3) Buffer staging with buffer_address = None followed by retry attaching Some(buffer_addr),
	//    then target-bound finalize_pending_publication_for_target rejecting cluster/rpc/env mismatches.
	let stage_none = PublicationOptions {
		freezes: false,
		buffer_address: None,
		environment: Some("staging".to_owned()),
	};
	let first = begin_publication_attempt_with_options(
		&fixture.root,
		"devnet",
		"devnet",
		fixture.program_id,
		&fixture.artifact,
		digest,
		&stage_none,
	)
	.expect("reserve without buffer")
	.expect("pending");
	assert!(first.fresh);
	assert!(first.pending.buffer_address.is_none());

	// Invalid buffer addresses must be rejected before persisting and preserve the original reservation.
	for invalid_buf in ["", "bad\nbuffer"] {
		let bad_opts = PublicationOptions {
			freezes: false,
			buffer_address: Some(invalid_buf.to_owned()),
			environment: Some("staging".to_owned()),
		};
		assert!(matches!(
			begin_publication_attempt_with_options(
				&fixture.root,
				"devnet",
				"devnet",
				fixture.program_id,
				&fixture.artifact,
				digest,
				&bad_opts,
			),
			Err(MigrationError::InvalidHistory(_))
		));
		let persisted =
			load_publication_ledger(&fixture.root.join(PUBLICATIONS_PATH)).expect("ledger");
		assert_eq!(
			persisted
				.pending
				.as_ref()
				.and_then(|pending| pending.buffer_address.as_deref()),
			None
		);
	}

	let attach_opts = PublicationOptions {
		freezes: false,
		buffer_address: Some(buffer_addr.clone()),
		environment: Some("staging".to_owned()),
	};
	let attached = begin_publication_attempt_with_options(
		&fixture.root,
		"devnet",
		"devnet",
		fixture.program_id,
		&fixture.artifact,
		digest,
		&attach_opts,
	)
	.expect("attach buffer address to pending reservation")
	.expect("attached pending");
	assert!(!attached.fresh);
	assert_eq!(
		attached.pending.buffer_address.as_deref(),
		Some(buffer_addr.as_str())
	);
	// Different buffer address or None after attachment conflicts!
	for conflicting in [
		PublicationOptions {
			freezes: false,
			buffer_address: Some("22222222222222222222222222222222".to_owned()),
			environment: Some("staging".to_owned()),
		},
		PublicationOptions {
			freezes: false,
			buffer_address: None,
			environment: Some("staging".to_owned()),
		},
	] {
		assert!(matches!(
			begin_publication_attempt_with_options(
				&fixture.root,
				"devnet",
				"devnet",
				fixture.program_id,
				&fixture.artifact,
				digest,
				&conflicting,
			),
			Err(MigrationError::PublicationPending { .. })
		));
	}

	// Target-bound finalization rejects mismatched cluster, rpc_url, or environment.
	assert!(matches!(
		finalize_pending_publication_for_target(
			&fixture.root,
			"mainnet",
			"devnet",
			Some("staging"),
			fixture.program_id,
			&hex_sha,
		),
		Err(MigrationError::MissingPendingPublication)
	));
	assert!(matches!(
		finalize_pending_publication_for_target(
			&fixture.root,
			"devnet",
			"mainnet",
			Some("staging"),
			fixture.program_id,
			&hex_sha,
		),
		Err(MigrationError::MissingPendingPublication)
	));
	assert!(matches!(
		finalize_pending_publication_for_target(
			&fixture.root,
			"devnet",
			"devnet",
			Some("mainnet"),
			fixture.program_id,
			&hex_sha,
		),
		Err(MigrationError::MissingPendingPublication)
	));
	// Exact matching target promotes the pending publication cleanly.
	let promoted = finalize_pending_publication_for_target(
		&fixture.root,
		"devnet",
		"devnet",
		Some("staging"),
		fixture.program_id,
		&hex_sha,
	)
	.expect("finalize matching target")
	.expect("promoted receipt");
	assert_eq!(promoted.environment.as_deref(), Some("staging"));
	assert!(!promoted.freezes);
}
