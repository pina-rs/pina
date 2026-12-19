//! Zero-execution static build-time attack surface audit for Solana programs.
//!
//! Even inside a hermetic, network-isolated container build, Cargo build
//! scripts (`build.rs`) and procedural macros (`proc-macro`) execute arbitrary
//! Rust code at compile time and can alter the emitted SBF artifact.
//!
//! [`audit_build_surface`] inspects a program's resolved Cargo dependency
//! closure (`cargo metadata --format-version 1`) and workspace `Cargo.toml`
//! `[patch]` tables **without compiling or executing any crate**, giving human
//! reviewers and independent AI/agent verifiers a deterministic, content-hashed
//! inventory of every compile-time code-execution surface.

use std::collections::BTreeSet;
use std::collections::HashMap;
use std::collections::VecDeque;
use std::fs;
use std::path::Path;

use cargo_metadata::DependencyKind;
use cargo_metadata::Metadata;
use cargo_metadata::MetadataCommand;
use cargo_metadata::Package;
use cargo_metadata::PackageId;
use cargo_metadata::TargetKind;
use serde::Deserialize;
use serde::Serialize;
use sha2::Digest;
use sha2::Sha256;

use crate::project::Project;
use crate::project::ProjectError;
use crate::solana_loader::hex_encode;
use crate::verify_schema::BUILD_AUDIT_SCHEMA_URI;
use crate::verify_schema::BUILD_AUDIT_SCHEMA_VERSION;
use crate::verify_schema::BuildSurfaceDimension;
use crate::verify_schema::BuildSurfaceStatus;

/// Source origin classification of a resolved Cargo package.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DependencySourceKind {
	Registry,
	Git,
	Path,
	Unknown,
}

impl DependencySourceKind {
	/// Classify a `cargo_metadata` package source string.
	#[must_use]
	pub fn from_metadata_source(source: Option<&str>) -> Self {
		match source {
			None => Self::Path,
			Some(raw) if raw.starts_with("registry+") || raw.starts_with("sparse+") => {
				Self::Registry
			}
			Some(raw) if raw.starts_with("git+") => Self::Git,
			Some(_) => Self::Unknown,
		}
	}

	/// Stable machine-readable label.
	#[must_use]
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::Registry => "registry",
			Self::Git => "git",
			Self::Path => "path",
			Self::Unknown => "unknown",
		}
	}
}

/// Overall build-time attack surface risk level.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildAuditRiskLevel {
	Clean,
	ReviewRecommended,
	ElevatedRisk,
}

impl BuildAuditRiskLevel {
	/// Convert to the corresponding [`BuildSurfaceStatus`] in a trust verdict.
	#[must_use]
	pub const fn to_dimension_status(self) -> BuildSurfaceStatus {
		match self {
			Self::Clean => BuildSurfaceStatus::Clean,
			Self::ReviewRecommended => BuildSurfaceStatus::ReviewRecommended,
			Self::ElevatedRisk => BuildSurfaceStatus::ElevatedRisk,
		}
	}

	/// Stable display label.
	#[must_use]
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::Clean => "clean",
			Self::ReviewRecommended => "review_recommended",
			Self::ElevatedRisk => "elevated_risk",
		}
	}
}

/// Severity of an individual static audit finding.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditFindingSeverity {
	Info,
	Warning,
	High,
}

/// A `build.rs` custom build script found in the program's dependency closure.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildScriptEntry {
	pub package: String,
	pub version: String,
	pub source_kind: DependencySourceKind,
	pub source: Option<String>,
	pub script_path: String,
	pub sha256: Option<String>,
	pub is_workspace_member: bool,
}

/// A `proc-macro` crate found in the program's dependency closure.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcMacroEntry {
	pub package: String,
	pub version: String,
	pub source_kind: DependencySourceKind,
	pub source: Option<String>,
	pub is_workspace_member: bool,
}

/// A `[build-dependencies]` edge in the program's dependency closure.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildDependencyEdge {
	pub from_package: String,
	pub to_package: String,
	pub to_version: String,
	pub source_kind: DependencySourceKind,
}

/// A non-registry dependency (`git`, `path`, or unknown source) in the closure.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NonRegistryDependency {
	pub package: String,
	pub version: String,
	pub source_kind: DependencySourceKind,
	pub source: Option<String>,
	pub in_workspace: bool,
}

/// A `[patch.*]` override declared in the workspace root `Cargo.toml`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchOverrideEntry {
	pub registry: String,
	pub crate_name: String,
	pub detail: String,
}

/// Structured audit finding suitable for both human and LLM consumption.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditFinding {
	pub severity: AuditFindingSeverity,
	pub code: String,
	pub message: String,
}

/// Complete zero-execution build-time attack surface report (`build-audit.v1.schema.json`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildTimeAuditReport {
	#[serde(rename = "$schema")]
	pub schema: String,
	pub schema_version: String,
	pub package_name: String,
	pub cargo_lock_sha256: Option<String>,
	pub total_packages: usize,
	pub risk_level: BuildAuditRiskLevel,
	pub build_scripts: Vec<BuildScriptEntry>,
	pub proc_macros: Vec<ProcMacroEntry>,
	pub build_dependencies: Vec<BuildDependencyEdge>,
	pub non_registry_dependencies: Vec<NonRegistryDependency>,
	pub patches: Vec<PatchOverrideEntry>,
	pub findings: Vec<AuditFinding>,
}

impl BuildTimeAuditReport {
	/// Render this build-time audit report as pretty-printed JSON.
	#[inline(never)]
	pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
		serde_json::to_string_pretty(self)
	}

	/// Project this full report into the compact [`BuildSurfaceDimension`] used
	/// inside a Multidimensional Trust Verdict.
	#[must_use]
	pub fn to_dimension(&self) -> BuildSurfaceDimension {
		let summary = format!(
			"{} packages: {} build.rs, {} proc-macro, {} non-registry, {} patches",
			self.total_packages,
			self.build_scripts.len(),
			self.proc_macros.len(),
			self.non_registry_dependencies.len(),
			self.patches.len(),
		);
		BuildSurfaceDimension {
			status: self.risk_level.to_dimension_status(),
			build_script_count: self.build_scripts.len(),
			proc_macro_count: self.proc_macros.len(),
			non_registry_dependency_count: self.non_registry_dependencies.len(),
			patch_count: self.patches.len(),
			summary: Some(summary),
		}
	}
}

pub(crate) fn parse_build_time_audit_from_value<'a>(
	value: &'a serde_json::Value,
) -> Result<BuildTimeAuditReport, serde_json::Error> {
	let json_de_err = |message: &str| <serde_json::Error as serde::de::Error>::custom(message);
	let json_req_str = |obj: &serde_json::Map<String, serde_json::Value>,
	                    key: &str|
	 -> Result<String, serde_json::Error> {
		obj.get(key)
			.and_then(serde_json::Value::as_str)
			.map(str::to_owned)
			.ok_or_else(|| json_de_err(&format!("missing or invalid string field `{key}`")))
	};
	let json_opt_str = |obj: &serde_json::Map<String, serde_json::Value>,
	                    key: &str|
	 -> Result<Option<String>, serde_json::Error> {
		match obj.get(key) {
			None | Some(serde_json::Value::Null) => Ok(None),
			Some(serde_json::Value::String(text)) => Ok(Some(text.clone())),
			Some(_) => {
				Err(json_de_err(&format!(
					"optional field `{key}` must be a string"
				)))
			}
		}
	};
	let json_req_bool = |obj: &serde_json::Map<String, serde_json::Value>,
	                     key: &str|
	 -> Result<bool, serde_json::Error> {
		obj.get(key)
			.and_then(serde_json::Value::as_bool)
			.ok_or_else(|| json_de_err(&format!("missing or invalid boolean field `{key}`")))
	};
	let json_req_arr = |obj: &'a serde_json::Map<String, serde_json::Value>, key: &str| {
		obj.get(key)
			.and_then(serde_json::Value::as_array)
			.map(Vec::as_slice)
			.ok_or_else(|| json_de_err(&format!("missing or invalid array field `{key}`")))
	};
	let parse_source_kind = |raw: &str| -> Result<DependencySourceKind, serde_json::Error> {
		const KINDS: [(&str, DependencySourceKind); 4] = [
			("registry", DependencySourceKind::Registry),
			("git", DependencySourceKind::Git),
			("path", DependencySourceKind::Path),
			("unknown", DependencySourceKind::Unknown),
		];
		KINDS
			.iter()
			.find_map(|&(label, kind)| (label == raw).then_some(kind))
			.ok_or_else(|| json_de_err("invalid dependency sourceKind"))
	};

	let obj = value
		.as_object()
		.ok_or_else(|| json_de_err("buildTimeAudit must be a JSON object"))?;
	let total_packages = obj
		.get("totalPackages")
		.and_then(serde_json::Value::as_u64)
		.and_then(|n| usize::try_from(n).ok())
		.ok_or_else(|| json_de_err("missing or invalid `totalPackages`"))?;
	const RISK_LEVELS: [(&str, BuildAuditRiskLevel); 3] = [
		("clean", BuildAuditRiskLevel::Clean),
		("review_recommended", BuildAuditRiskLevel::ReviewRecommended),
		("elevated_risk", BuildAuditRiskLevel::ElevatedRisk),
	];
	let risk_raw = json_req_str(obj, "riskLevel")?;
	let risk_level = RISK_LEVELS
		.iter()
		.find_map(|&(label, level)| (label == risk_raw).then_some(level))
		.ok_or_else(|| json_de_err("invalid `riskLevel`"))?;
	let build_scripts = json_req_arr(obj, "buildScripts")?
		.iter()
		.map(|item| {
			let m = item
				.as_object()
				.ok_or_else(|| json_de_err("buildScript entry must be an object"))?;
			Ok(BuildScriptEntry {
				package: json_req_str(m, "package")?,
				version: json_req_str(m, "version")?,
				source_kind: parse_source_kind(&json_req_str(m, "sourceKind")?)?,
				source: json_opt_str(m, "source")?,
				script_path: json_req_str(m, "scriptPath")?,
				sha256: json_opt_str(m, "sha256")?,
				is_workspace_member: json_req_bool(m, "isWorkspaceMember")?,
			})
		})
		.collect::<Result<Vec<_>, _>>()?;
	let proc_macros = json_req_arr(obj, "procMacros")?
		.iter()
		.map(|item| {
			let m = item
				.as_object()
				.ok_or_else(|| json_de_err("procMacro entry must be an object"))?;
			Ok(ProcMacroEntry {
				package: json_req_str(m, "package")?,
				version: json_req_str(m, "version")?,
				source_kind: parse_source_kind(&json_req_str(m, "sourceKind")?)?,
				source: json_opt_str(m, "source")?,
				is_workspace_member: json_req_bool(m, "isWorkspaceMember")?,
			})
		})
		.collect::<Result<Vec<_>, _>>()?;
	let build_dependencies = json_req_arr(obj, "buildDependencies")?
		.iter()
		.map(|item| {
			let m = item
				.as_object()
				.ok_or_else(|| json_de_err("buildDependency entry must be an object"))?;
			Ok(BuildDependencyEdge {
				from_package: json_req_str(m, "fromPackage")?,
				to_package: json_req_str(m, "toPackage")?,
				to_version: json_req_str(m, "toVersion")?,
				source_kind: parse_source_kind(&json_req_str(m, "sourceKind")?)?,
			})
		})
		.collect::<Result<Vec<_>, _>>()?;
	let non_registry_dependencies = json_req_arr(obj, "nonRegistryDependencies")?
		.iter()
		.map(|item| {
			let m = item
				.as_object()
				.ok_or_else(|| json_de_err("nonRegistryDependency entry must be an object"))?;
			Ok(NonRegistryDependency {
				package: json_req_str(m, "package")?,
				version: json_req_str(m, "version")?,
				source_kind: parse_source_kind(&json_req_str(m, "sourceKind")?)?,
				source: json_opt_str(m, "source")?,
				in_workspace: json_req_bool(m, "inWorkspace")?,
			})
		})
		.collect::<Result<Vec<_>, _>>()?;
	let patches = json_req_arr(obj, "patches")?
		.iter()
		.map(|item| {
			let m = item
				.as_object()
				.ok_or_else(|| json_de_err("patch entry must be an object"))?;
			Ok(PatchOverrideEntry {
				registry: json_req_str(m, "registry")?,
				crate_name: json_req_str(m, "crateName")?,
				detail: json_req_str(m, "detail")?,
			})
		})
		.collect::<Result<Vec<_>, _>>()?;
	const SEVERITIES: [(&str, AuditFindingSeverity); 3] = [
		("info", AuditFindingSeverity::Info),
		("warning", AuditFindingSeverity::Warning),
		("high", AuditFindingSeverity::High),
	];
	let findings = json_req_arr(obj, "findings")?
		.iter()
		.map(|item| {
			let m = item
				.as_object()
				.ok_or_else(|| json_de_err("finding entry must be an object"))?;
			let severity_raw = json_req_str(m, "severity")?;
			let severity = SEVERITIES
				.iter()
				.find_map(|&(label, sev)| (label == severity_raw).then_some(sev))
				.ok_or_else(|| json_de_err("invalid finding `severity`"))?;
			Ok(AuditFinding {
				severity,
				code: json_req_str(m, "code")?,
				message: json_req_str(m, "message")?,
			})
		})
		.collect::<Result<Vec<_>, _>>()?;

	Ok(BuildTimeAuditReport {
		schema: json_req_str(obj, "$schema")?,
		schema_version: json_req_str(obj, "schemaVersion")?,
		package_name: json_req_str(obj, "packageName")?,
		cargo_lock_sha256: json_opt_str(obj, "cargoLockSha256")?,
		total_packages,
		risk_level,
		build_scripts,
		proc_macros,
		build_dependencies,
		non_registry_dependencies,
		patches,
		findings,
	})
}

/// Errors returned by [`audit_build_surface`].
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum BuildAuditError {
	#[error(transparent)]
	Project(#[from] ProjectError),

	#[error("failed to inspect Cargo metadata: {0}")]
	Metadata(String),

	#[error("resolved Cargo metadata does not contain dependency graph for `{package}`")]
	MissingResolveGraph { package: String },

	#[error("could not locate package `{package}` in Cargo metadata")]
	MissingPackage { package: String },

	#[error("failed to read `{path}`: {source}")]
	ReadFile {
		path: String,
		source: std::io::Error,
	},

	#[error("failed to parse workspace manifest `{path}`: {reason}")]
	ParseManifest { path: String, reason: String },
}

fn read_file_bytes(path: &Path) -> Result<Vec<u8>, BuildAuditError> {
	fs::read(path).map_err(|source| {
		BuildAuditError::ReadFile {
			path: path.display().to_string(),
			source,
		}
	})
}

fn read_file_string(path: &Path) -> Result<String, BuildAuditError> {
	fs::read_to_string(path).map_err(|source| {
		BuildAuditError::ReadFile {
			path: path.display().to_string(),
			source,
		}
	})
}

fn normalize_script_path(script_path: &Path, workspace_root: &Path) -> String {
	script_path
		.strip_prefix(workspace_root)
		.map_or_else(
			|_| script_path.display().to_string(),
			|rel| rel.display().to_string(),
		)
		.replace('\\', "/")
}

/// Audit the build-time attack surface of a Pina program crate without
/// executing any build scripts, proc-macros, or compiler invocations.
///
/// # Errors
///
/// Returns [`BuildAuditError`] when project discovery, `cargo metadata`, or
/// manifest/lockfile reading fails.
pub fn audit_build_surface(project_dir: &Path) -> Result<BuildTimeAuditReport, BuildAuditError> {
	let (project, workspace_root) = Project::discover_with_workspace_root(project_dir)?;
	let manifest_path = project.program_dir.join("Cargo.toml");
	let lock_path = workspace_root.join("Cargo.lock");
	let cargo_lock_sha256 = if lock_path.is_file() {
		let lock_bytes = read_file_bytes(&lock_path)?;
		Some(hex_encode(&Sha256::digest(&lock_bytes)))
	} else {
		None
	};

	let mut command = MetadataCommand::new();
	command.current_dir(&project.program_dir);
	command.manifest_path(&manifest_path);
	if cargo_lock_sha256.is_some() {
		command.other_options(["--locked".to_owned()]);
	}

	let metadata = command
		.exec()
		.map_err(|error| BuildAuditError::Metadata(error.to_string()))?;

	let root_manifest_path = workspace_root.join("Cargo.toml");
	let root_manifest = read_file_string(&root_manifest_path)?;
	let patches = parse_patch_overrides(&root_manifest, &root_manifest_path.display().to_string())?;

	audit_from_metadata(&metadata, &project.package_name, cargo_lock_sha256, patches)
}

/// Analyze an already-loaded [`Metadata`] graph for the package named
/// `root_package_name`.
///
/// Traverses only normal and build dependencies reachable from
/// `root_package_name` (excluding `dev-dependencies` and unrelated workspace
/// members) so the report reflects the exact SBF compilation closure.
///
/// # Errors
///
/// Returns [`BuildAuditError`] when `root_package_name` or the resolved
/// dependency graph is absent from `metadata`.
pub fn audit_from_metadata(
	metadata: &Metadata,
	root_package_name: &str,
	cargo_lock_sha256: Option<String>,
	mut patches: Vec<PatchOverrideEntry>,
) -> Result<BuildTimeAuditReport, BuildAuditError> {
	let resolve = metadata.resolve.as_ref().ok_or_else(|| {
		BuildAuditError::MissingResolveGraph {
			package: root_package_name.to_owned(),
		}
	})?;

	let packages_by_id: HashMap<&PackageId, &Package> = metadata
		.packages
		.iter()
		.map(|package| (&package.id, package))
		.collect();
	let workspace_members: BTreeSet<&PackageId> = metadata.workspace_members.iter().collect();

	let root_pkg = metadata
		.packages
		.iter()
		.find(|package| {
			package.name.as_str() == root_package_name && workspace_members.contains(&package.id)
		})
		.or_else(|| {
			metadata
				.packages
				.iter()
				.find(|package| package.name.as_str() == root_package_name)
		})
		.ok_or_else(|| {
			BuildAuditError::MissingPackage {
				package: root_package_name.to_owned(),
			}
		})?;

	let nodes_by_id: HashMap<&PackageId, &cargo_metadata::Node> =
		resolve.nodes.iter().map(|node| (&node.id, node)).collect();

	// BFS across normal and build dependencies only (skip dev-only edges).
	let mut visited: BTreeSet<&PackageId> = BTreeSet::new();
	let mut queue: VecDeque<&PackageId> = VecDeque::new();
	let mut build_dependencies: Vec<BuildDependencyEdge> = Vec::new();

	visited.insert(&root_pkg.id);
	queue.push_back(&root_pkg.id);

	while let Some(current_id) = queue.pop_front() {
		let Some(node) = nodes_by_id.get(current_id) else {
			continue;
		};
		let from_name = packages_by_id
			.get(current_id)
			.map_or("", |pkg| pkg.name.as_str());

		for dep in &node.deps {
			let is_non_dev = dep.dep_kinds.is_empty()
				|| dep
					.dep_kinds
					.iter()
					.any(|info| !matches!(info.kind, DependencyKind::Development));
			if !is_non_dev {
				continue;
			}

			let has_build_edge = dep
				.dep_kinds
				.iter()
				.any(|info| matches!(info.kind, DependencyKind::Build));
			if has_build_edge && let Some(target_pkg) = packages_by_id.get(&dep.pkg) {
				build_dependencies.push(BuildDependencyEdge {
					from_package: from_name.to_owned(),
					to_package: target_pkg.name.to_string(),
					to_version: target_pkg.version.to_string(),
					source_kind: DependencySourceKind::from_metadata_source(
						target_pkg.source.as_ref().map(|src| src.repr.as_str()),
					),
				});
			}

			if visited.insert(&dep.pkg) {
				queue.push_back(&dep.pkg);
			}
		}
	}

	let workspace_root = metadata.workspace_root.as_std_path();
	let mut build_scripts = Vec::new();
	let mut proc_macros = Vec::new();
	let mut non_registry_dependencies = Vec::new();

	for pkg_id in &visited {
		let Some(&pkg) = packages_by_id.get(pkg_id) else {
			continue;
		};
		let source_str = pkg.source.as_ref().map(|src| src.repr.clone());
		let source_kind = DependencySourceKind::from_metadata_source(source_str.as_deref());
		let is_workspace_member = workspace_members.contains(pkg_id);

		for target in &pkg.targets {
			if target
				.kind
				.iter()
				.any(|kind| matches!(kind, TargetKind::CustomBuild))
			{
				let script_std = target.src_path.as_std_path();
				let sha256 = fs::read(script_std)
					.ok()
					.map(|bytes| hex_encode(&Sha256::digest(&bytes)));
				let script_path = normalize_script_path(script_std, workspace_root);

				build_scripts.push(BuildScriptEntry {
					package: pkg.name.to_string(),
					version: pkg.version.to_string(),
					source_kind,
					source: source_str.clone(),
					script_path,
					sha256,
					is_workspace_member,
				});
			}

			if target
				.kind
				.iter()
				.any(|kind| matches!(kind, TargetKind::ProcMacro))
			{
				proc_macros.push(ProcMacroEntry {
					package: pkg.name.to_string(),
					version: pkg.version.to_string(),
					source_kind,
					source: source_str.clone(),
					is_workspace_member,
				});
			}
		}

		if source_kind != DependencySourceKind::Registry && pkg.id != root_pkg.id {
			let in_workspace =
				is_workspace_member || pkg.manifest_path.as_std_path().starts_with(workspace_root);
			non_registry_dependencies.push(NonRegistryDependency {
				package: pkg.name.to_string(),
				version: pkg.version.to_string(),
				source_kind,
				source: source_str,
				in_workspace,
			});
		}
	}

	build_scripts.sort_by(|a, b| {
		(
			a.package.as_str(),
			a.version.as_str(),
			a.script_path.as_str(),
		)
			.cmp(&(
				b.package.as_str(),
				b.version.as_str(),
				b.script_path.as_str(),
			))
	});
	proc_macros.sort_by(|a, b| {
		(a.package.as_str(), a.version.as_str()).cmp(&(b.package.as_str(), b.version.as_str()))
	});
	build_dependencies.sort_by(|a, b| {
		(
			a.from_package.as_str(),
			a.to_package.as_str(),
			a.to_version.as_str(),
		)
			.cmp(&(
				b.from_package.as_str(),
				b.to_package.as_str(),
				b.to_version.as_str(),
			))
	});
	non_registry_dependencies.sort_by(|a, b| {
		(a.package.as_str(), a.version.as_str()).cmp(&(b.package.as_str(), b.version.as_str()))
	});
	patches.sort_by(|a, b| {
		(a.registry.as_str(), a.crate_name.as_str())
			.cmp(&(b.registry.as_str(), b.crate_name.as_str()))
	});

	let (risk_level, findings) = classify_audit_findings(
		cargo_lock_sha256.is_some(),
		&build_scripts,
		&proc_macros,
		&non_registry_dependencies,
		&patches,
	);

	Ok(BuildTimeAuditReport {
		schema: BUILD_AUDIT_SCHEMA_URI.to_owned(),
		schema_version: BUILD_AUDIT_SCHEMA_VERSION.to_owned(),
		package_name: root_pkg.name.to_string(),
		cargo_lock_sha256,
		total_packages: visited.len(),
		risk_level,
		build_scripts,
		proc_macros,
		build_dependencies,
		non_registry_dependencies,
		patches,
		findings,
	})
}

/// Extract every `[patch.<registry>]` crate override declared in `manifest_toml`.
///
/// # Errors
///
/// Returns [`BuildAuditError::ParseManifest`] when `manifest_toml` is not valid
/// TOML.
pub fn parse_patch_overrides(
	manifest_toml: &str,
	manifest_path: &str,
) -> Result<Vec<PatchOverrideEntry>, BuildAuditError> {
	let parsed = crate::parse_toml_value(manifest_toml).map_err(|error| {
		BuildAuditError::ParseManifest {
			path: manifest_path.to_owned(),
			reason: error.to_string(),
		}
	})?;

	let Some(patch_table) = parsed.get("patch").and_then(toml::Value::as_table) else {
		return Ok(Vec::new());
	};

	let mut entries = Vec::new();
	for (registry, overrides) in patch_table {
		let Some(crates) = overrides.as_table() else {
			continue;
		};
		for (crate_name, spec) in crates {
			entries.push(PatchOverrideEntry {
				registry: registry.clone(),
				crate_name: crate_name.clone(),
				detail: format_patch_spec(spec),
			});
		}
	}

	entries.sort_by(|a, b| {
		(a.registry.as_str(), a.crate_name.as_str())
			.cmp(&(b.registry.as_str(), b.crate_name.as_str()))
	});
	Ok(entries)
}

fn format_patch_spec(spec: &toml::Value) -> String {
	if let Some(table) = spec.as_table() {
		return crate::format_toml_table_entries(table);
	}

	crate::format_toml_value(spec)
}

fn classify_audit_findings(
	has_lockfile: bool,
	build_scripts: &[BuildScriptEntry],
	proc_macros: &[ProcMacroEntry],
	non_registry_dependencies: &[NonRegistryDependency],
	patches: &[PatchOverrideEntry],
) -> (BuildAuditRiskLevel, Vec<AuditFinding>) {
	let mut findings = Vec::new();
	let mut elevated = false;
	let mut review = false;

	if !has_lockfile {
		elevated = true;
		findings.push(AuditFinding {
			severity: AuditFindingSeverity::High,
			code: "missing_cargo_lock".to_owned(),
			message: "workspace has no Cargo.lock; dependency versions are not pinned".to_owned(),
		});
	}

	if !patches.is_empty() {
		elevated = true;
		findings.push(AuditFinding {
			severity: AuditFindingSeverity::High,
			code: "cargo_patch_overrides".to_owned(),
			message: format!(
				"{} `[patch]` override(s) redirect Cargo dependencies at build time",
				patches.len()
			),
		});
	}

	for dep in non_registry_dependencies {
		if dep.source_kind == DependencySourceKind::Git {
			elevated = true;
			findings.push(AuditFinding {
				severity: AuditFindingSeverity::High,
				code: "git_dependency".to_owned(),
				message: format!(
					"non-registry Git dependency `{} {}` requires commit/source review",
					dep.package, dep.version
				),
			});
		} else if !dep.in_workspace {
			elevated = true;
			findings.push(AuditFinding {
				severity: AuditFindingSeverity::High,
				code: "external_path_dependency".to_owned(),
				message: format!(
					"non-registry dependency `{} {}` resides outside the workspace root",
					dep.package, dep.version
				),
			});
		}
	}

	for script in build_scripts {
		if script.source_kind == DependencySourceKind::Registry {
			review = true;
		} else {
			elevated = true;
			findings.push(AuditFinding {
				severity: AuditFindingSeverity::High,
				code: "non_registry_build_script".to_owned(),
				message: format!(
					"non-registry `build.rs` in `{} {}` ({}) executes arbitrary code at compile time",
					script.package, script.version, script.script_path
				),
			});
		}
	}

	for proc_macro in proc_macros {
		if proc_macro.source_kind != DependencySourceKind::Registry
			&& !proc_macro.is_workspace_member
		{
			elevated = true;
			findings.push(AuditFinding {
				severity: AuditFindingSeverity::High,
				code: "external_proc_macro".to_owned(),
				message: format!(
					"non-registry proc-macro `{} {}` executes arbitrary code at compile time",
					proc_macro.package, proc_macro.version
				),
			});
		} else {
			review = true;
		}
	}

	if !build_scripts.is_empty() {
		findings.push(AuditFinding {
			severity: AuditFindingSeverity::Warning,
			code: "build_scripts_present".to_owned(),
			message: format!(
				"{} `build.rs` script(s) execute during compilation",
				build_scripts.len()
			),
		});
	}

	if !proc_macros.is_empty() {
		findings.push(AuditFinding {
			severity: AuditFindingSeverity::Info,
			code: "proc_macros_present".to_owned(),
			message: format!(
				"{} `proc-macro` crate(s) expand tokens during compilation",
				proc_macros.len()
			),
		});
	}

	let level = if elevated {
		BuildAuditRiskLevel::ElevatedRisk
	} else if review {
		BuildAuditRiskLevel::ReviewRecommended
	} else {
		BuildAuditRiskLevel::Clean
	};

	(level, findings)
}

/// Format a [`BuildTimeAuditReport`] as human-readable terminal text.
#[must_use]
pub fn render_audit_report_text(report: &BuildTimeAuditReport) -> String {
	use std::fmt::Write as _;

	let mut out = String::new();
	let _ = writeln!(
		out,
		"Build-time attack surface audit: {}",
		report.package_name
	);
	let _ = writeln!(out, "  Risk level        {}", report.risk_level.as_str());
	let _ = writeln!(out, "  Packages          {}", report.total_packages);
	let _ = writeln!(
		out,
		"  Cargo.lock SHA256 {}",
		report.cargo_lock_sha256.as_deref().unwrap_or("(missing)")
	);
	let _ = writeln!(out, "  build.rs scripts  {}", report.build_scripts.len());
	let _ = writeln!(out, "  proc-macro crates {}", report.proc_macros.len());
	let _ = writeln!(
		out,
		"  [build-deps]      {}",
		report.build_dependencies.len()
	);
	let _ = writeln!(
		out,
		"  Non-registry deps {}",
		report.non_registry_dependencies.len()
	);
	let _ = writeln!(out, "  [patch] overrides {}", report.patches.len());

	if !report.build_scripts.is_empty() {
		out.push_str("\nBuild scripts (build.rs):\n");
		for entry in &report.build_scripts {
			let digest = entry.sha256.as_deref().unwrap_or("unhashed");
			let _ = writeln!(
				out,
				"  - {} {} [{}] {} (sha256: {})",
				entry.package,
				entry.version,
				entry.source_kind.as_str(),
				entry.script_path,
				digest
			);
		}
	}

	if !report.proc_macros.is_empty() {
		out.push_str("\nProc-macro crates:\n");
		for entry in &report.proc_macros {
			let _ = writeln!(
				out,
				"  - {} {} [{}]",
				entry.package,
				entry.version,
				entry.source_kind.as_str()
			);
		}
	}

	if !report.patches.is_empty() {
		out.push_str("\nWorkspace [patch] overrides:\n");
		for entry in &report.patches {
			let _ = writeln!(
				out,
				"  - [patch.{}] {} => {}",
				entry.registry, entry.crate_name, entry.detail
			);
		}
	}

	if !report.findings.is_empty() {
		out.push_str("\nFindings:\n");
		for finding in &report.findings {
			let severity = match finding.severity {
				AuditFindingSeverity::Info => "info",
				AuditFindingSeverity::Warning => "warning",
				AuditFindingSeverity::High => "high",
			};
			let _ = writeln!(out, "  [{severity}] {}: {}", finding.code, finding.message);
		}
	}

	out
}

#[cfg(test)]
mod tests {
	use serde_json::json;

	use super::*;
	use crate::verify_schema::VerifySchemaKind;
	use crate::verify_schema::validate_json_schema_header;

	fn synthetic_metadata(
		workspace_root: &Path,
		packages: serde_json::Value,
		nodes: serde_json::Value,
		members: serde_json::Value,
	) -> Metadata {
		let raw = json!({
			"packages": packages,
			"workspace_members": members,
			"workspace_default_members": members,
			"resolve": {
				"nodes": nodes,
				"root": null
			},
			"target_directory": workspace_root.join("target").display().to_string(),
			"version": 1,
			"workspace_root": workspace_root.display().to_string(),
			"metadata": null
		});
		serde_json::from_value(raw).unwrap()
	}

	fn pkg_json(
		id: &str,
		name: &str,
		version: &str,
		source: Option<&str>,
		manifest_path: &Path,
		targets: serde_json::Value,
	) -> serde_json::Value {
		json!({
			"name": name,
			"version": version,
			"id": id,
			"license": "Apache-2.0",
			"license_file": null,
			"description": null,
			"source": source,
			"dependencies": [],
			"targets": targets,
			"features": {},
			"manifest_path": manifest_path.display().to_string(),
			"metadata": null,
			"publish": null,
			"authors": [],
			"categories": [],
			"keywords": [],
			"readme": null,
			"repository": null,
			"homepage": null,
			"documentation": null,
			"edition": "2024",
			"links": null,
			"default_run": null,
			"rust_version": null
		})
	}

	fn target_json(name: &str, kind: &str, src_path: &Path) -> serde_json::Value {
		json!({
			"kind": [kind],
			"crate_types": [kind],
			"name": name,
			"src_path": src_path.display().to_string(),
			"edition": "2024",
			"doc": true,
			"doctest": false,
			"test": false
		})
	}

	#[test]
	fn classifies_dependency_sources_and_parses_patch_overrides() {
		assert_eq!(
			DependencySourceKind::from_metadata_source(None),
			DependencySourceKind::Path
		);
		assert_eq!(
			DependencySourceKind::from_metadata_source(Some(
				"registry+https://github.com/rust-lang/crates.io-index"
			)),
			DependencySourceKind::Registry
		);
		assert_eq!(
			DependencySourceKind::from_metadata_source(Some("sparse+https://index.crates.io/")),
			DependencySourceKind::Registry
		);
		assert_eq!(
			DependencySourceKind::from_metadata_source(Some("git+https://github.com/example/repo")),
			DependencySourceKind::Git
		);
		assert_eq!(
			DependencySourceKind::from_metadata_source(Some("custom+scheme")),
			DependencySourceKind::Unknown
		);
		assert_eq!(DependencySourceKind::Registry.as_str(), "registry");
		assert_eq!(DependencySourceKind::Git.as_str(), "git");
		assert_eq!(DependencySourceKind::Path.as_str(), "path");
		assert_eq!(DependencySourceKind::Unknown.as_str(), "unknown");

		assert!(
			parse_patch_overrides("[package]\nname = \"a\"\n", "Cargo.toml")
				.unwrap()
				.is_empty()
		);
		assert!(
			parse_patch_overrides("[patch]\ninvalid = \"scalar\"\n", "Cargo.toml")
				.unwrap()
				.is_empty()
		);
		let patches = parse_patch_overrides(
			"[patch.crates-io]\nfoo = { path = \"../foo\", package = \"foo_alt\" }\nbar = \"1.0\"\n\
			 baz = { count = 2, ratio = 1.5, whole = 1.0, active = true, ts = 2026-01-01T00:00:00Z, list = [\"a\", \"b\"], nested = { \"a.b\" = \"v\", k = \"v\" } }\n",
			"Cargo.toml",
		)
		.unwrap();
		assert_eq!(patches.len(), 3);
		assert_eq!(patches[0].crate_name, "bar");
		assert_eq!(patches[0].detail, "\"1.0\"");
		assert_eq!(patches[1].crate_name, "baz");
		assert_eq!(
			patches[1].detail,
			"active = true, count = 2, list = [\"a\", \"b\"], nested = { \"a.b\" = \"v\", k = \"v\" }, ratio = 1.5, ts = 2026-01-01T00:00:00Z, whole = 1.0"
		);
		assert_eq!(patches[2].crate_name, "foo");
		assert_eq!(
			patches[2].detail,
			"package = \"foo_alt\", path = \"../foo\""
		);

		assert!(matches!(
			parse_patch_overrides("not = [valid toml", "Cargo.toml"),
			Err(BuildAuditError::ParseManifest { .. })
		));
	}

	#[test]
	fn clean_and_review_recommended_closures_exclude_dev_dependencies() {
		let dir = tempfile::tempdir().unwrap();
		let ws = dir.path();
		let root_manifest = ws.join("Cargo.toml");
		let lib_rs = ws.join("src/lib.rs");

		let root_pkg = pkg_json(
			"root#0.1.0",
			"demo_prog",
			"0.1.0",
			None,
			&root_manifest,
			json!([target_json("demo_prog", "cdylib", &lib_rs)]),
		);
		let dev_macro = pkg_json(
			"dev_macro#1.0.0",
			"dev_macro",
			"1.0.0",
			Some("registry+https://crates.io"),
			&ws.join("dev_macro/Cargo.toml"),
			json!([target_json(
				"dev_macro",
				"proc-macro",
				&ws.join("dev_macro/src/lib.rs")
			)]),
		);

		let clean_meta = synthetic_metadata(
			ws,
			json!([root_pkg.clone(), dev_macro]),
			json!([
				{
					"id": "root#0.1.0",
					"dependencies": ["dev_macro#1.0.0"],
					"deps": [{
						"name": "dev_macro",
						"pkg": "dev_macro#1.0.0",
						"dep_kinds": [{ "kind": "dev", "target": null }]
					}],
					"features": []
				},
				{
					"id": "dev_macro#1.0.0",
					"dependencies": [],
					"deps": [],
					"features": []
				}
			]),
			json!(["root#0.1.0"]),
		);

		let clean = audit_from_metadata(&clean_meta, "demo_prog", Some("a".repeat(64)), Vec::new())
			.unwrap();
		assert_eq!(clean.total_packages, 1);
		assert_eq!(clean.risk_level, BuildAuditRiskLevel::Clean);
		assert_eq!(clean.risk_level.as_str(), "clean");
		assert_eq!(clean.to_dimension().status, BuildSurfaceStatus::Clean);
		assert!(clean.proc_macros.is_empty());
		assert!(clean.findings.is_empty());

		let clean_text = render_audit_report_text(&clean);
		assert!(clean_text.contains("clean"));
		assert!(!clean_text.contains("Findings:"));

		// Add a registry proc-macro + registry build.rs -> review_recommended.
		let reg_macro = pkg_json(
			"reg_macro#1.0.0",
			"reg_macro",
			"1.0.0",
			Some("registry+https://crates.io"),
			&ws.join("reg_macro/Cargo.toml"),
			json!([target_json(
				"reg_macro",
				"proc-macro",
				&ws.join("reg_macro/src/lib.rs")
			)]),
		);
		let reg_build = pkg_json(
			"reg_build#2.0.0",
			"reg_build",
			"2.0.0",
			Some("registry+https://crates.io"),
			&ws.join("reg_build/Cargo.toml"),
			json!([target_json(
				"build-script-build",
				"custom-build",
				&ws.join("reg_build/build.rs")
			)]),
		);
		let review_meta = synthetic_metadata(
			ws,
			json!([root_pkg, reg_macro, reg_build]),
			json!([
				{
					"id": "root#0.1.0",
					"dependencies": ["reg_macro#1.0.0", "reg_build#2.0.0"],
					"deps": [
						{
							"name": "reg_macro",
							"pkg": "reg_macro#1.0.0",
							"dep_kinds": [{ "kind": null, "target": null }]
						},
						{
							"name": "reg_build",
							"pkg": "reg_build#2.0.0",
							"dep_kinds": [{ "kind": "build", "target": null }]
						}
					],
					"features": []
				},
				{ "id": "reg_macro#1.0.0", "dependencies": [], "deps": [], "features": [] },
				{ "id": "reg_build#2.0.0", "dependencies": [], "deps": [], "features": [] }
			]),
			json!(["root#0.1.0"]),
		);
		let review =
			audit_from_metadata(&review_meta, "demo_prog", Some("b".repeat(64)), Vec::new())
				.unwrap();
		assert_eq!(review.risk_level, BuildAuditRiskLevel::ReviewRecommended);
		assert_eq!(review.risk_level.as_str(), "review_recommended");
		assert_eq!(
			review.to_dimension().status,
			BuildSurfaceStatus::ReviewRecommended
		);
		assert_eq!(review.build_scripts.len(), 1);
		assert_eq!(review.proc_macros.len(), 1);
		assert_eq!(review.build_dependencies.len(), 1);
	}

	#[test]
	fn elevated_risk_detects_missing_lock_git_external_path_local_build_rs_and_patches() {
		let dir = tempfile::tempdir().unwrap();
		let ws = dir.path().join("workspace");
		let external = dir.path().join("external");
		fs::create_dir_all(ws.join("src")).unwrap();
		fs::create_dir_all(external.join("src")).unwrap();
		let local_build_rs = ws.join("build.rs");
		fs::write(
			&local_build_rs,
			"fn main() { println!(\"cargo:rerun-if-changed=build.rs\"); }",
		)
		.unwrap();

		let root_pkg = pkg_json(
			"root#0.1.0",
			"vault",
			"0.1.0",
			None,
			&ws.join("Cargo.toml"),
			json!([
				target_json("vault", "cdylib", &ws.join("src/lib.rs")),
				target_json("build-script-build", "custom-build", &local_build_rs)
			]),
		);
		let git_dep = pkg_json(
			"git_dep#0.2.0",
			"git_dep",
			"0.2.0",
			Some("git+https://github.com/example/git_dep#abcdef"),
			&external.join("git_dep/Cargo.toml"),
			json!([target_json(
				"git_dep",
				"lib",
				&external.join("git_dep/src/lib.rs")
			)]),
		);
		let ext_macro = pkg_json(
			"ext_macro#0.3.0",
			"ext_macro",
			"0.3.0",
			None,
			&external.join("Cargo.toml"),
			json!([target_json(
				"ext_macro",
				"proc-macro",
				&external.join("src/lib.rs")
			)]),
		);

		let meta = synthetic_metadata(
			&ws,
			json!([root_pkg, git_dep, ext_macro]),
			json!([
				{
					"id": "root#0.1.0",
					"dependencies": ["git_dep#0.2.0", "ext_macro#0.3.0"],
					"deps": [
						{ "name": "git_dep", "pkg": "git_dep#0.2.0", "dep_kinds": [] },
						{ "name": "ext_macro", "pkg": "ext_macro#0.3.0", "dep_kinds": [] }
					],
					"features": []
				},
				{ "id": "git_dep#0.2.0", "dependencies": [], "deps": [], "features": [] },
				{ "id": "ext_macro#0.3.0", "dependencies": [], "deps": [], "features": [] }
			]),
			json!(["root#0.1.0"]),
		);

		let patches = vec![PatchOverrideEntry {
			registry: "crates-io".to_owned(),
			crate_name: "solana-program".to_owned(),
			detail: "path = \"../fork\"".to_owned(),
		}];
		let report = audit_from_metadata(&meta, "vault", None, patches).unwrap();
		assert_eq!(report.risk_level, BuildAuditRiskLevel::ElevatedRisk);
		assert_eq!(report.risk_level.as_str(), "elevated_risk");
		assert_eq!(
			report.to_dimension().status,
			BuildSurfaceStatus::ElevatedRisk
		);
		assert_eq!(report.build_scripts.len(), 1);
		assert_eq!(report.build_scripts[0].script_path, "build.rs");
		assert!(report.build_scripts[0].sha256.as_ref().unwrap().len() == 64);
		assert_eq!(report.non_registry_dependencies.len(), 2);

		let codes: BTreeSet<&str> = report.findings.iter().map(|f| f.code.as_str()).collect();
		assert!(codes.contains("missing_cargo_lock"));
		assert!(codes.contains("cargo_patch_overrides"));
		assert!(codes.contains("git_dependency"));
		assert!(codes.contains("external_path_dependency"));
		assert!(codes.contains("non_registry_build_script"));
		assert!(codes.contains("external_proc_macro"));

		let json_val = serde_json::to_value(&report).unwrap();
		validate_json_schema_header(VerifySchemaKind::BuildAudit, &json_val).unwrap();
		let text = render_audit_report_text(&report);
		assert!(text.contains("Build-time attack surface audit: vault"));
		assert!(text.contains("Risk level        elevated_risk"));
		assert!(text.contains("Packages          3"));
		assert!(text.contains("Cargo.lock SHA256 (missing)"));
		assert!(text.contains("build.rs scripts  1"));
		assert!(text.contains("proc-macro crates 1"));
		assert!(text.contains("[build-deps]      0"));
		assert!(text.contains("Non-registry deps 2"));
		assert!(text.contains("[patch] overrides 1"));
		assert!(text.contains("Build scripts (build.rs):"));
		assert!(text.contains("Proc-macro crates:"));
		assert!(text.contains("Workspace [patch] overrides:"));
		assert!(text.contains("[patch.crates-io] solana-program => path = \"../fork\""));
		assert!(text.contains("[high]"));
		assert!(text.contains("[warning]"));
		assert!(text.contains("[info]"));

		// Error paths: missing package and missing resolve graph.
		assert!(matches!(
			audit_from_metadata(&meta, "absent", None, Vec::new()),
			Err(BuildAuditError::MissingPackage { .. })
		));
		let mut no_resolve = meta;
		no_resolve.resolve = None;
		assert!(matches!(
			audit_from_metadata(&no_resolve, "vault", None, Vec::new()),
			Err(BuildAuditError::MissingResolveGraph { .. })
		));
	}

	#[test]
	fn covers_helpers_diamond_graph_workspace_proc_macro_sorting_and_real_errors() {
		let dir = tempfile::tempdir().unwrap();
		let missing = dir.path().join("does-not-exist");
		assert!(matches!(
			read_file_bytes(&missing),
			Err(BuildAuditError::ReadFile { .. })
		));
		assert!(matches!(
			read_file_string(&missing),
			Err(BuildAuditError::ReadFile { .. })
		));
		assert_eq!(
			normalize_script_path(Path::new("/ws/crates\\sub/build.rs"), Path::new("/ws")),
			"crates/sub/build.rs"
		);
		assert_eq!(
			normalize_script_path(Path::new("/other/build.rs"), Path::new("/ws")),
			"/other/build.rs"
		);

		// Diamond graph, non-workspace root fallback, dangling node/pkg, workspace proc-macro,
		// and unsorted entries to verify deterministic sorting.
		let ws = dir.path().join("ws");
		let external = dir.path().join("ext");
		let root_pkg = pkg_json(
			"root#0.1.0",
			"root_app",
			"0.1.0",
			None,
			&ws.join("Cargo.toml"),
			json!([target_json("root_app", "cdylib", &ws.join("src/lib.rs"))]),
		);
		let ws_macro = pkg_json(
			"ws_macro#0.1.0",
			"z_macro",
			"0.1.0",
			None,
			&ws.join("z_macro/Cargo.toml"),
			json!([target_json(
				"z_macro",
				"proc-macro",
				&ws.join("z_macro/src/lib.rs")
			)]),
		);
		let reg_macro = pkg_json(
			"a_macro#0.1.0",
			"a_macro",
			"0.1.0",
			Some("registry+https://crates.io"),
			&external.join("a_macro/Cargo.toml"),
			json!([target_json(
				"a_macro",
				"proc-macro",
				&external.join("a_macro/src/lib.rs")
			)]),
		);
		let leaf_a = pkg_json(
			"leaf_a#1.0.0",
			"a_leaf",
			"1.0.0",
			Some("registry+https://crates.io"),
			&external.join("a_leaf/Cargo.toml"),
			json!([target_json(
				"build-script-build",
				"custom-build",
				&external.join("a_leaf/build.rs")
			)]),
		);
		let leaf_z = pkg_json(
			"leaf_z#1.0.0",
			"z_leaf",
			"1.0.0",
			Some("registry+https://crates.io"),
			&external.join("z_leaf/Cargo.toml"),
			json!([target_json(
				"build-script-build",
				"custom-build",
				&ws.join("z_leaf/build.rs")
			)]),
		);

		let ws_local = pkg_json(
			"ws_local#0.1.0",
			"ws_local",
			"0.1.0",
			None,
			&ws.join("local_dep/Cargo.toml"),
			json!([target_json(
				"ws_local",
				"lib",
				&ws.join("local_dep/src/lib.rs")
			)]),
		);

		let meta = synthetic_metadata(
			&ws,
			json!([root_pkg, ws_macro, reg_macro, leaf_z, leaf_a, ws_local]),
			json!([
				{
					"id": "root#0.1.0",
					"dependencies": ["ws_macro#0.1.0", "a_macro#0.1.0", "leaf_z#1.0.0", "dangling#0.1.0", "ws_local#0.1.0"],
					"deps": [
						{ "name": "z_macro", "pkg": "ws_macro#0.1.0", "dep_kinds": [{ "kind": null, "target": null }] },
						{ "name": "a_macro", "pkg": "a_macro#0.1.0", "dep_kinds": [{ "kind": null, "target": null }] },
						{ "name": "z_leaf", "pkg": "leaf_z#1.0.0", "dep_kinds": [{ "kind": "build", "target": null }] },
						{ "name": "dangling", "pkg": "dangling#0.1.0", "dep_kinds": [{ "kind": null, "target": null }] },
						{ "name": "ws_local", "pkg": "ws_local#0.1.0", "dep_kinds": [{ "kind": null, "target": null }] }
					],
					"features": []
				},
				{
					"id": "ws_macro#0.1.0",
					"dependencies": ["leaf_a#1.0.0"],
					"deps": [
						{ "name": "a_leaf", "pkg": "leaf_a#1.0.0", "dep_kinds": [{ "kind": "build", "target": null }] }
					],
					"features": []
				},
				{
					"id": "a_macro#0.1.0",
					"dependencies": ["leaf_a#1.0.0"],
					"deps": [
						{ "name": "a_leaf", "pkg": "leaf_a#1.0.0", "dep_kinds": [{ "kind": "build", "target": null }] }
					],
					"features": []
				},
				{ "id": "ws_local#0.1.0", "dependencies": [], "deps": [], "features": [] }
			]),
			// Only ws_macro is a workspace member; root_app exercises the `.or_else` fallback,
			// and ws_local lives inside workspace_root without being a workspace member.
			json!(["ws_macro#0.1.0"]),
		);

		let unsorted_patches = vec![
			PatchOverrideEntry {
				registry: "crates-io".to_owned(),
				crate_name: "zeta".to_owned(),
				detail: "path = \"../z\"".to_owned(),
			},
			PatchOverrideEntry {
				registry: "crates-io".to_owned(),
				crate_name: "alpha".to_owned(),
				detail: "path = \"../a\"".to_owned(),
			},
		];
		let report =
			audit_from_metadata(&meta, "root_app", Some("c".repeat(64)), unsorted_patches).unwrap();
		assert_eq!(report.proc_macros[0].package, "a_macro");
		assert_eq!(report.proc_macros[1].package, "z_macro");
		assert_eq!(report.build_scripts[0].package, "a_leaf");
		assert_eq!(report.build_scripts[1].package, "z_leaf");
		assert_eq!(report.build_dependencies[0].from_package, "a_macro");
		assert_eq!(report.build_dependencies[1].from_package, "root_app");
		assert_eq!(report.build_dependencies[2].from_package, "z_macro");
		assert_eq!(report.patches[0].crate_name, "alpha");
		assert_eq!(report.patches[1].crate_name, "zeta");
		assert_eq!(report.non_registry_dependencies.len(), 2);
		assert_eq!(report.non_registry_dependencies[0].package, "ws_local");
		assert!(report.non_registry_dependencies[0].in_workspace);
		assert_eq!(report.non_registry_dependencies[1].package, "z_macro");
		assert!(report.non_registry_dependencies[1].in_workspace);
		// Workspace-member path proc-macro and in-workspace path dep should NOT trigger
		// `external_proc_macro` or `external_path_dependency`.
		let codes: BTreeSet<&str> = report.findings.iter().map(|f| f.code.as_str()).collect();
		assert!(!codes.contains("external_proc_macro"));
		assert!(!codes.contains("external_path_dependency"));

		// Without patches and with lockfile, workspace proc-macro + registry build scripts -> ReviewRecommended.
		let review_only =
			audit_from_metadata(&meta, "root_app", Some("c".repeat(64)), Vec::new()).unwrap();
		assert_eq!(
			review_only.risk_level,
			BuildAuditRiskLevel::ReviewRecommended
		);
		let dim = review_only.to_dimension();
		assert_eq!(dim.build_script_count, 2);
		assert_eq!(dim.proc_macro_count, 2);
		assert_eq!(dim.non_registry_dependency_count, 2);
		assert_eq!(dim.patch_count, 0);
		assert!(dim.summary.as_deref().unwrap().contains("2 build.rs"));

		// Real directory without Cargo.lock (valid standalone crate with no deps).
		let standalone = dir.path().join("standalone");
		fs::create_dir_all(standalone.join("src")).unwrap();
		fs::write(
			standalone.join("Cargo.toml"),
			"[package]\nname = \"mini_prog\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\ncrate-type = [\"cdylib\", \"lib\"]\n",
		)
		.unwrap();
		fs::write(standalone.join("src/lib.rs"), "pub fn entry() {}\n").unwrap();
		let standalone_report = audit_build_surface(&standalone).unwrap();
		assert_eq!(standalone_report.package_name, "mini_prog");
		assert!(standalone_report.cargo_lock_sha256.is_none());
		assert_eq!(
			standalone_report.risk_level,
			BuildAuditRiskLevel::ElevatedRisk
		);

		// Real error paths: missing project and broken Cargo.toml for cargo metadata.
		assert!(matches!(
			audit_build_surface(&missing),
			Err(BuildAuditError::Project(_))
		));
		let broken = dir.path().join("broken");
		fs::create_dir_all(broken.join("src")).unwrap();
		fs::write(
			broken.join("Cargo.toml"),
			"[package]\nname = \"broken\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nnonexistent = { path = \"./nope\" }\n",
		)
		.unwrap();
		fs::write(broken.join("src/lib.rs"), "").unwrap();
		assert!(matches!(
			audit_build_surface(&broken),
			Err(BuildAuditError::Metadata(_))
		));
	}

	#[test]
	fn audits_real_counter_program_without_executing_code() {
		let counter_dir =
			Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/counter_program");
		let report = audit_build_surface(&counter_dir).unwrap();
		assert_eq!(report.package_name, "counter_program");
		assert!(report.cargo_lock_sha256.as_ref().unwrap().len() == 64);
		assert!(report.total_packages >= 2);
		assert!(
			report
				.proc_macros
				.iter()
				.any(|p| p.package == "pina_macros")
		);
		assert!(report.patches.is_empty());

		let json_val = serde_json::to_value(&report).unwrap();
		let pretty = report.to_json_pretty().unwrap();
		assert_eq!(
			serde_json::from_str::<serde_json::Value>(&pretty).unwrap(),
			json_val
		);
		validate_json_schema_header(VerifySchemaKind::BuildAudit, &json_val).unwrap();
	}

	#[test]
	fn parse_build_time_audit_from_value_round_trips_and_validates() {
		let full = BuildTimeAuditReport {
			schema: "https://pina.rs/schemas/build-audit.v1.schema.json".to_owned(),
			schema_version: "1.0.0".to_owned(),
			package_name: "demo".to_owned(),
			cargo_lock_sha256: Some("a".repeat(64)),
			total_packages: 4,
			risk_level: BuildAuditRiskLevel::ElevatedRisk,
			build_scripts: vec![
				BuildScriptEntry {
					package: "a".to_owned(),
					version: "1.0.0".to_owned(),
					source_kind: DependencySourceKind::Registry,
					source: Some("registry+https://x".to_owned()),
					script_path: "build.rs".to_owned(),
					sha256: Some("b".repeat(64)),
					is_workspace_member: false,
				},
				BuildScriptEntry {
					package: "b".to_owned(),
					version: "1.0.0".to_owned(),
					source_kind: DependencySourceKind::Git,
					source: None,
					script_path: "b/build.rs".to_owned(),
					sha256: None,
					is_workspace_member: false,
				},
			],
			proc_macros: vec![ProcMacroEntry {
				package: "pm".to_owned(),
				version: "0.1.0".to_owned(),
				source_kind: DependencySourceKind::Path,
				source: None,
				is_workspace_member: true,
			}],
			build_dependencies: vec![BuildDependencyEdge {
				from_package: "a".to_owned(),
				to_package: "u".to_owned(),
				to_version: "0.2.0".to_owned(),
				source_kind: DependencySourceKind::Unknown,
			}],
			non_registry_dependencies: vec![NonRegistryDependency {
				package: "g".to_owned(),
				version: "0.1.0".to_owned(),
				source_kind: DependencySourceKind::Git,
				source: Some("git+https://example.com".to_owned()),
				in_workspace: false,
			}],
			patches: vec![PatchOverrideEntry {
				registry: "crates-io".to_owned(),
				crate_name: "foo".to_owned(),
				detail: "path = \"../foo\"".to_owned(),
			}],
			findings: vec![
				AuditFinding {
					severity: AuditFindingSeverity::Info,
					code: "info".to_owned(),
					message: "i".to_owned(),
				},
				AuditFinding {
					severity: AuditFindingSeverity::Warning,
					code: "warn".to_owned(),
					message: "w".to_owned(),
				},
				AuditFinding {
					severity: AuditFindingSeverity::High,
					code: "high".to_owned(),
					message: "h".to_owned(),
				},
			],
		};
		let value = serde_json::to_value(&full).unwrap();
		assert_eq!(parse_build_time_audit_from_value(&value).unwrap(), full);

		for (risk, expected) in [
			("clean", BuildAuditRiskLevel::Clean),
			("review_recommended", BuildAuditRiskLevel::ReviewRecommended),
		] {
			let mut v = value.clone();
			v["riskLevel"] = serde_json::json!(risk);
			assert_eq!(
				parse_build_time_audit_from_value(&v).unwrap().risk_level,
				expected
			);
		}

		// Error cases for every validation branch.
		assert!(parse_build_time_audit_from_value(&serde_json::json!(123)).is_err());
		let mut bad = value.clone();
		bad["totalPackages"] = serde_json::json!("bad");
		assert!(parse_build_time_audit_from_value(&bad).is_err());
		let mut bad = value.clone();
		bad["riskLevel"] = serde_json::json!("unknown");
		assert!(parse_build_time_audit_from_value(&bad).is_err());
		let mut bad = value.clone();
		bad["buildScripts"][0]["sourceKind"] = serde_json::json!("bogus");
		assert!(parse_build_time_audit_from_value(&bad).is_err());
		let mut bad = value.clone();
		bad["findings"][0]["severity"] = serde_json::json!("bogus");
		assert!(parse_build_time_audit_from_value(&bad).is_err());
		let mut bad = value.clone();
		bad["packageName"] = serde_json::json!(123);
		assert!(parse_build_time_audit_from_value(&bad).is_err());
		let mut bad = value.clone();
		bad["cargoLockSha256"] = serde_json::json!(123);
		assert!(parse_build_time_audit_from_value(&bad).is_err());
		let mut bad = value.clone();
		bad["buildScripts"][0]["isWorkspaceMember"] = serde_json::json!("nope");
		assert!(parse_build_time_audit_from_value(&bad).is_err());
		let mut bad = value.clone();
		bad["buildScripts"] = serde_json::json!("not-array");
		assert!(parse_build_time_audit_from_value(&bad).is_err());
		for key in [
			"buildScripts",
			"procMacros",
			"buildDependencies",
			"nonRegistryDependencies",
			"patches",
			"findings",
		] {
			let mut bad = value.clone();
			bad[key] = serde_json::json!([123]);
			assert!(parse_build_time_audit_from_value(&bad).is_err());
		}
	}
}
