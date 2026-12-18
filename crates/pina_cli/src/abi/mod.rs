//! The `pina abi schema` command: print the JSON Schema of an ABI document.
//!
//! The schema is generated from the same types that read and write the
//! document, so it cannot drift from the code enforcing it. A consumer in any
//! language can validate a checked-in `migrations/manifest.json` or
//! `migrations/publications.json` against the printed schema instead of
//! trusting its bytes.

use std::fmt::Write as _;
use std::path::Path;

use pina_abi::ABI_OLDEST_SUPPORTED;
use pina_abi::ABI_VERSION;
use pina_abi::AbiDocument;
use pina_abi::CompactTailKind;
use pina_abi::MANIFEST_PATH;
use pina_abi::MigrationManifest;
use pina_abi::MigrationVersionType;
use pina_abi::PhysicalLayout;
use pina_abi::embedded_document_schema;
use pina_abi::parse_document_version;
use serde::Serialize;

use crate::project::Project;

/// Machine-readable byte layout summary for one project's ABI manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AbiLayoutReport {
	pub abi_version: String,
	pub program_id: String,
	pub version_type: MigrationVersionType,
	pub contracts: Vec<ContractLayoutReport>,
}

/// Byte layout summary for every recorded version of one contract.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContractLayoutReport {
	pub identity: String,
	pub kind: String,
	pub rust_name: String,
	pub envelope: bool,
	pub discriminator_bytes: u8,
	pub version_bytes: usize,
	pub versions: Vec<VersionLayoutReport>,
}

/// Byte layout summary for one contract version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionLayoutReport {
	pub version: u32,
	pub layout: String,
	pub schema_sha256: String,
	pub header_bytes: usize,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub fixed_total_bytes: Option<usize>,
	pub max_total_bytes: usize,
	pub fields: Vec<FieldLayoutReport>,
}

/// Byte footprint of one field within a contract version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldLayoutReport {
	pub name: String,
	pub rust_type: String,
	pub offset: u64,
	pub size: u64,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub tail: Option<String>,
}

/// Resolve a requested document kind from the `--document` value.
fn document_kind(value: &str) -> Result<AbiDocument, String> {
	AbiDocument::parse(value).ok_or_else(|| {
		format!("unknown ABI document `{value}`; expected `manifest` or `publications`")
	})
}

/// Render the schema for one document at the requested version.
///
/// Only the version this build writes can be described: an older version's
/// fields are not representable by the current types, and printing today's
/// shape under an older version would be a lie about what that release wrote.
/// The error names the supported version and the frozen fixture that records
/// the historical shape.
pub fn render_schema(document: &str, version: Option<&str>) -> Result<String, String> {
	let kind = document_kind(document)?;
	if let Some(requested) = version {
		let parsed = parse_document_version(requested)?;
		let current = parse_document_version(ABI_VERSION)?;
		if parsed != current {
			return Err(format!(
				"ABI version {requested} cannot be printed by this build, which writes \
				 {ABI_VERSION}; version {requested} predates it and its frozen record is checked \
				 in under the `v{requested}` fixture directory"
			));
		}
	}
	Ok(embedded_document_schema(kind).to_owned())
}

/// Run the command, writing the schema to stdout.
///
/// Returns the process exit code.
pub fn run_abi_schema(document: &str, version: Option<&str>) -> i32 {
	match render_schema(document, version) {
		Ok(schema) => {
			print!("{schema}");
			0
		}
		Err(reason) => {
			eprintln!("Error {reason}");
			eprintln!(
				"Available: `--document manifest|publications`, `--version {ABI_VERSION}` (oldest \
				 supported: {ABI_OLDEST_SUPPORTED})."
			);
			1
		}
	}
}

/// Build the layout report from a decoded manifest.
pub fn build_layout_report(manifest: &MigrationManifest) -> Result<AbiLayoutReport, String> {
	let mut contracts = Vec::with_capacity(manifest.contracts.len());
	for (identity, history) in &manifest.contracts {
		let discriminator_bytes = history.identity.discriminator_bytes;
		let version_bytes = if history.envelope {
			manifest.version_type.bytes()
		} else {
			0
		};
		let header_bytes = usize::from(discriminator_bytes) + version_bytes;
		let header_u64 = header_bytes as u64;
		let mut versions = Vec::with_capacity(history.versions.len());
		for (index, entry) in history.versions.iter().enumerate() {
			let physical = entry
				.schema
				.physical_with_defined(&manifest.defined_types)?;
			let (layout_name, fixed_total_bytes, max_total_bytes, fields) = match physical {
				PhysicalLayout::Fixed { size, fields } => {
					let total = header_bytes.saturating_add(size as usize);
					let rows = fields
						.into_iter()
						.zip(&entry.schema.fields)
						.map(|(phys, schema_field)| {
							FieldLayoutReport {
								name: phys.name,
								rust_type: schema_field.rust_type.clone(),
								offset: header_u64 + phys.offset,
								size: phys.size,
								tail: None,
							}
						})
						.collect();
					("fixed".to_owned(), Some(total), total, rows)
				}
				PhysicalLayout::Compact { fields, .. } => {
					let max_total = header_bytes.saturating_add(
						entry
							.schema
							.maximum_payload_size_with_defined(&manifest.defined_types)
							.expect("validated compact schema always has a maximum payload size"),
					);
					let rows = fields
						.into_iter()
						.zip(&entry.schema.fields)
						.map(|(phys, schema_field)| {
							let tail = phys.tail.map(|tail| {
								let kind = match tail.kind {
									CompactTailKind::String => "string",
									CompactTailKind::Vector => "vector",
								};
								let optional = if tail.optional { ", optional" } else { "" };
								format!(
									"{kind} tail (capacity {}, elem {}B{optional})",
									tail.capacity, tail.element_size
								)
							});
							FieldLayoutReport {
								name: phys.name,
								rust_type: schema_field.rust_type.clone(),
								offset: header_u64 + phys.header_offset,
								size: phys.header_size,
								tail,
							}
						})
						.collect();
					("compact".to_owned(), None, max_total, rows)
				}
			};
			versions.push(VersionLayoutReport {
				version: index as u32,
				layout: layout_name,
				schema_sha256: entry.schema_sha256_with_defined(&manifest.defined_types),
				header_bytes,
				fixed_total_bytes,
				max_total_bytes,
				fields,
			});
		}
		contracts.push(ContractLayoutReport {
			identity: identity.clone(),
			kind: history.identity.kind.to_string(),
			rust_name: history.rust_name.clone(),
			envelope: history.envelope,
			discriminator_bytes,
			version_bytes,
			versions,
		});
	}
	Ok(AbiLayoutReport {
		abi_version: manifest.abi_version.clone(),
		program_id: manifest.program_id.clone(),
		version_type: manifest.version_type,
		contracts,
	})
}

/// Load a project's checked-in manifest and build its [`AbiLayoutReport`].
pub fn project_layout_report(start: &Path) -> Result<AbiLayoutReport, String> {
	let project = Project::discover(start).map_err(|error| error.to_string())?;
	let manifest_path = project.program_dir.join(MANIFEST_PATH);
	let manifest = crate::migrations::load_program_manifest(&project.program_dir)
		.map_err(|error| error.to_string())?
		.ok_or_else(|| format!("no migration manifest found at {}", manifest_path.display()))?;
	build_layout_report(&manifest)
}

/// Render an [`AbiLayoutReport`] as human-readable aligned text.
pub fn render_layout_text(report: &AbiLayoutReport) -> String {
	let mut out = String::new();
	let _ = writeln!(
		out,
		"Program: {} (ABI {}, version type: {})",
		report.program_id, report.abi_version, report.version_type
	);
	for contract in &report.contracts {
		let _ = writeln!(
			out,
			"\n{} `{}` ({}, disc {}B, version {}B)",
			contract.kind,
			contract.rust_name,
			contract.identity,
			contract.discriminator_bytes,
			contract.version_bytes
		);
		for version in &contract.versions {
			let size_desc = match version.fixed_total_bytes {
				Some(fixed) => format!("{fixed}B fixed"),
				None => format!("up to {}B compact", version.max_total_bytes),
			};
			let _ = writeln!(
				out,
				"  v{} [{}, {}, sha256: {}]",
				version.version, version.layout, size_desc, version.schema_sha256
			);
			for field in &version.fields {
				let end = field.offset + field.size;
				let suffix = field
					.tail
					.as_deref()
					.map_or_else(String::new, |tail| format!("  ({tail})"));
				let _ = writeln!(
					out,
					"    {}..{} ({}B)  {}: {}{suffix}",
					field.offset, end, field.size, field.name, field.rust_type
				);
			}
		}
	}
	out
}

/// Run `pina abi layout`, writing human or JSON layout inspection to stdout.
pub fn run_abi_layout(project: &Path, json: bool) -> i32 {
	match project_layout_report(project) {
		Ok(report) => {
			if json {
				println!(
					"{}",
					serde_json::to_string_pretty(&report).unwrap_or_default()
				);
			} else {
				print!("{}", render_layout_text(&report));
			}
			0
		}
		Err(reason) => {
			eprintln!("Error {reason}");
			1
		}
	}
}

#[cfg(test)]
mod tests {
	use pina_abi::ContractHistory;
	use pina_abi::ContractIdentity;
	use pina_abi::ContractKind;
	use pina_abi::DataSchema;
	use pina_abi::FieldSchema;
	use pina_abi::LayoutKind;
	use pina_abi::SchemaVersion;

	use super::*;

	#[test]
	fn schema_renders_for_both_documents_at_the_current_version() {
		for document in ["manifest", "publications"] {
			let rendered =
				render_schema(document, None).unwrap_or_else(|error| panic!("{document}: {error}"));
			assert!(rendered.ends_with('\n'), "output must be redirect-safe");
			// The schema names the release that wrote it and the permanent URL
			// where it is published, so a consumer can cite a stable address.
			assert!(
				rendered.contains(&format!(
					"https://pina-rs.github.io/pina/abi/schemas/{ABI_VERSION}/{document}.schema.json"
				)),
				"the schema must carry its published URL"
			);
			let explicit = render_schema(document, Some(ABI_VERSION))
				.unwrap_or_else(|error| panic!("{document} at {ABI_VERSION}: {error}"));
			assert_eq!(rendered, explicit);
		}
	}

	#[test]
	fn schema_rejects_unknown_documents_and_versions() {
		let error = render_schema("other", None).unwrap_err();
		assert!(error.contains("unknown ABI document"));

		let error = render_schema("manifest", Some("0.1")).unwrap_err();
		assert!(error.contains("cannot be printed"), "got: {error}");

		let error = render_schema("manifest", Some("not-a-version")).unwrap_err();
		assert!(error.contains("invalid ABI version"));
	}

	#[test]
	fn schema_command_exit_codes_are_stable() {
		assert_eq!(run_abi_schema("manifest", None), 0);
		assert_eq!(run_abi_schema("other", None), 1);
	}

	#[test]
	fn layout_report_renders_fixed_and_compact_contracts() {
		let mut manifest =
			MigrationManifest::new("Program111".to_owned(), MigrationVersionType::U8);
		let fixed_id = ContractIdentity::try_new(ContractKind::Account, 1, 1).expect("id");
		manifest.contracts.insert(
			fixed_id.key(),
			ContractHistory {
				identity: fixed_id,
				rust_name: "State".to_owned(),
				envelope: true,
				versions: vec![SchemaVersion {
					schema: DataSchema::try_new(
						LayoutKind::Fixed,
						vec![
							FieldSchema {
								name: "owner".to_owned(),
								rust_type: "Address".to_owned(),
							},
							FieldSchema {
								name: "count".to_owned(),
								rust_type: "u64".to_owned(),
							},
						],
					)
					.expect("fixed schema"),
					process: None,
					transition: None,
				}],
			},
		);
		let compact_id = ContractIdentity::try_new(ContractKind::Account, 1, 2).expect("id");
		manifest.contracts.insert(
			compact_id.key(),
			ContractHistory {
				identity: compact_id,
				rust_name: "Note".to_owned(),
				envelope: false,
				versions: vec![SchemaVersion {
					schema: DataSchema::try_new(
						LayoutKind::Compact,
						vec![
							FieldSchema {
								name: "id".to_owned(),
								rust_type: "u32".to_owned(),
							},
							FieldSchema {
								name: "name".to_owned(),
								rust_type: "String<8>".to_owned(),
							},
							FieldSchema {
								name: "items".to_owned(),
								rust_type: "Option<Vec<u16, 4>>".to_owned(),
							},
						],
					)
					.expect("compact schema"),
					process: None,
					transition: None,
				}],
			},
		);

		let report = build_layout_report(&manifest).expect("layout report");
		assert_eq!(report.contracts.len(), 2);
		assert_eq!(report.contracts[0].versions[0].fixed_total_bytes, Some(42));
		assert_eq!(report.contracts[0].versions[0].fields[0].offset, 2);
		assert_eq!(report.contracts[0].versions[0].fields[1].offset, 34);
		assert_eq!(report.contracts[1].versions[0].fixed_total_bytes, None);
		assert_eq!(report.contracts[1].versions[0].fields[0].offset, 1);
		assert_eq!(report.contracts[1].versions[0].fields[1].offset, 5);
		assert!(report.contracts[1].versions[0].fields[1].tail.is_some());
		assert!(
			report.contracts[1].versions[0].fields[2]
				.tail
				.as_deref()
				.is_some_and(|t| t.contains("optional"))
		);

		let text = render_layout_text(&report);
		assert!(text.contains("Program: Program111"));
		assert!(text.contains("42B fixed"));
		assert!(text.contains("2..34 (32B)  owner: Address"));
		assert!(text.contains("compact"));
		assert!(text.contains("string tail"));
		assert!(text.contains("vector tail"));
	}

	#[test]
	fn run_abi_layout_reports_missing_manifest_and_reads_temp_project() {
		let dir = tempfile::tempdir().expect("tempdir");
		std::fs::write(
			dir.path().join("Cargo.toml"),
			"[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
		)
		.expect("cargo.toml");
		std::fs::create_dir_all(dir.path().join("src")).expect("src");
		std::fs::write(dir.path().join("src/lib.rs"), "").expect("lib.rs");
		assert_eq!(run_abi_layout(dir.path(), false), 1);

		let manifest_path = dir.path().join(MANIFEST_PATH);
		std::fs::create_dir_all(manifest_path.parent().expect("parent")).expect("migrations dir");
		std::fs::write(&manifest_path, b"not-json").expect("write broken manifest");
		assert_eq!(run_abi_layout(dir.path(), false), 1);

		let manifest = MigrationManifest::new("Program111".to_owned(), MigrationVersionType::U8);
		std::fs::write(
			&manifest_path,
			pina_abi::encode_manifest(&manifest).expect("encode"),
		)
		.expect("write manifest");
		assert_eq!(run_abi_layout(dir.path(), false), 0);
		assert_eq!(run_abi_layout(dir.path(), true), 0);
	}
}
