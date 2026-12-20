//! Native, air-gapped hermetic SBF verified builder and in-toto v1 / v2 build
//! provenance record generator.
//!
//! Unlike external wrappers tied to a single frozen Solana CLI image, this
//! builder executes a strict two-phase protocol:
//!
//! 1. **Host preparation phase (network allowed)**: exports an immutable Git
//!    snapshot (`git read-tree`, `git checkout-index`, and byte-for-byte
//!    `git cat-file` verification), computes `sourceTreeSha256`, runs the
//!    zero-execution static build-time audit
//!    ([`crate::verify_audit::audit_build_surface`]), resolves the decoupled
//!    SBF toolchain (`cargo-build-sbf` or `sbpf-linker` plus SHA-256-pinned
//!    `anza-xyz/platform-tools`), prepares a content-addressed host
//!    `cargo vendor --locked` cache keyed by `cargoLockSha256`, and ensures the
//!    OCI builder image is available (pulling or synthesizing on Day 0).
//!
//! 2. **Air-gapped compilation phase (zero network, read-only rootfs)**:
//!    mounts the clean source snapshot at `/work:ro`, the vendored crates at
//!    `/vendor:ro`, and the rewritten Cargo config at `/vendor-config:ro`;
//!    runs the container with `--platform=linux/amd64`, `--network=none`,
//!    `--read-only`, `--cap-drop=ALL`, `--security-opt=no-new-privileges`, and
//!    deterministic environment variables (`SOURCE_DATE_EPOCH=0`,
//!    `CARGO_INCREMENTAL=0`, `TZ=UTC`, `LC_ALL=C`); and emits a
//!    content-addressed `build-record.v2.schema.json` (in-toto v1 Statement)
//!    with Pina-free reproduction steps (`requiresPina: false`).

use std::ffi::OsStr;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;

use serde::Deserialize;
use serde::Serialize;
use sha2::Digest as _;
use sha2::Sha256;
use tempfile::TempDir;

use crate::project::Project;
use crate::project::VerifyConfig;
use crate::solana_loader::hex_encode;
use crate::verifiable::StagedProjectSnapshot;
use crate::verifiable::VerifyBuildError;
use crate::verify_audit::BuildTimeAuditReport;
use crate::verify_schema::BUILD_RECORD_SCHEMA_URI;
use crate::verify_schema::BUILD_RECORD_SCHEMA_VERSION;
use crate::verify_toolchains::ResolvedToolchain;
use crate::verify_toolchains::ToolchainCatalogError;
use crate::verify_toolchains::VerifyDriver;
use crate::verify_toolchains::load_toolchain_catalog;
use crate::verify_toolchains::local_builder_image_tag;
use crate::verify_toolchains::resolve_toolchain;
use crate::verify_toolchains::synthesize_builder_dockerfile;

/// in-toto Statement v1 envelope type URI.
pub const IN_TOTO_STATEMENT_TYPE: &str = "https://in-toto.io/Statement/v1";
/// Pina Solana SBF provenance predicate type URI.
pub const PINA_SBF_PREDICATE_TYPE: &str = "https://pina.rs/provenance/solana-sbf/v1";
/// Pina Solana SBF build type URI recorded inside the in-toto predicate.
pub const PINA_SBF_BUILD_TYPE: &str = "https://pina.rs/build-types/solana-sbf/v1";
/// Environment variable overriding the container runtime binary (`docker` or `podman`).
pub const PINA_CONTAINER_RUNTIME_ENV: &str = "PINA_CONTAINER_RUNTIME";
/// Environment variable overriding Pina's content-addressed vendor cache directory.
pub const PINA_VERIFY_CACHE_DIR_ENV: &str = "PINA_VERIFY_CACHE_DIR";

const CONTAINER_WORK_DIR: &str = "/work";
const CONTAINER_VENDOR_DIR: &str = "/vendor";
const CONTAINER_VENDOR_CONFIG_DIR: &str = "/vendor-config";
const CONTAINER_TARGET_DIR: &str = "/target";
const REMAP_RUSTFLAGS: &str = "--remap-path-prefix=/work=/pina-src \
                               --remap-path-prefix=/vendor=/pina-vendor \
                               --remap-path-prefix=/tmp/cargo=/pina-cargo";

/// Options configuring Pina's native hermetic container SBF build.
#[non_exhaustive]
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NativeVerifyBuildOptions {
	/// Optional custom `toolchain-catalog` JSON file for Day-0 toolchains.
	pub toolchain_catalog: Option<PathBuf>,
	/// Override `anza-xyz/platform-tools` tag (e.g. `"v1.58"`).
	pub platform_tools: Option<String>,
	/// Override Agave release selector (e.g. `"4.4.2"`).
	pub agave: Option<String>,
	/// Override target SBPF ISA version (`"v0"`..=`"v4"`).
	pub sbpf_arch: Option<String>,
	/// Override compilation driver (`"cargo-build-sbf"` or `"sbpf-linker"`).
	pub driver: Option<String>,
	/// Override prebuilt OCI builder image reference.
	pub builder_image: Option<String>,
	/// Explicit container runtime binary (`docker` or `podman`).
	pub container_runtime: Option<OsString>,
	/// Always synthesize and build the deterministic builder image locally
	/// instead of attempting to pull a prebuilt image.
	pub local_builder: bool,
	/// Redirect container build stdout live to stderr so JSON callers keep
	/// stdout reserved for structured output.
	pub(crate) quiet_stdout: bool,
	/// Apply [`crate::build::COMPACT_RUSTFLAGS`] deterministically inside the
	/// verified build container.
	pub compact: bool,
	/// Optional override for the maximum per-function SBF stack frame limit in bytes.
	pub stack_limit: Option<u64>,
	/// Warn instead of failing when LLVM reports an SBF stack-frame overflow.
	pub allow_stack_overflow: bool,
}

/// Errors returned by Pina's native hermetic verified builder.
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum NativeVerifyBuildError {
	#[error(transparent)]
	Build(#[from] crate::build::BuildError),

	#[error(transparent)]
	Verify(#[from] VerifyBuildError),

	#[error(transparent)]
	Toolchain(#[from] ToolchainCatalogError),

	#[error(
		"no container runtime (`docker` or `podman`) was found; install Docker or Podman, set \
		 `{PINA_CONTAINER_RUNTIME_ENV}`, or pass `--container-runtime`"
	)]
	MissingContainerRuntime,

	#[error("failed to execute `{command}`: {source}")]
	Exec {
		command: String,
		source: std::io::Error,
	},

	#[error("container runtime `{runtime}` failed during `{step}` ({status}): {detail}")]
	ContainerFailed {
		runtime: String,
		step: &'static str,
		status: String,
		detail: String,
	},

	#[error("`cargo vendor --locked` failed ({status}): {detail}")]
	VendorFailed { status: String, detail: String },

	#[error("failed to prepare verified-build cache at `{path}`: {source}")]
	CacheIo {
		path: PathBuf,
		source: std::io::Error,
	},

	#[error("failed to read workspace manifest `{path}`: {source}")]
	ReadManifest {
		path: PathBuf,
		source: std::io::Error,
	},

	#[error("failed to hash source tree at `{path}`: {source}")]
	SourceTreeHash {
		path: PathBuf,
		source: std::io::Error,
	},

	#[error("native verified build completed without producing expected SBF artifact `{path}`")]
	MissingArtifact { path: PathBuf },
}

/// SHA-256 digest envelope inside an in-toto v1 subject.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct InTotoDigest {
	pub sha256: String,
}

/// One in-toto v1 subject binding an artifact filename to its SHA-256 digest.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct InTotoSubject {
	pub name: String,
	pub digest: InTotoDigest,
}

#[expect(
	clippy::trivially_copy_pass_by_ref,
	reason = "serde skip_serializing_if requires &T"
)]
const fn is_false(value: &bool) -> bool {
	!*value
}

/// Canonical Cargo build inputs recorded in `build-record.v2.schema.json`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildRecordInputs {
	pub mount_path: String,
	pub workspace_path: String,
	pub program_path: String,
	pub library_name: String,
	pub features: Vec<String>,
	pub default_features: bool,
	pub cargo_lock_sha256: String,
	#[serde(default, skip_serializing_if = "is_false")]
	pub compact: bool,
}

/// Immutable Git source commitment recorded in `build-record.v2.schema.json`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildRecordSource {
	pub repository: Option<String>,
	pub revision: Option<String>,
	pub source_tree_sha256: Option<String>,
	pub dirty: bool,
}

/// Decoupled SBF toolchain pins recorded in `build-record.v2.schema.json`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildRecordToolchain {
	pub driver: String,
	pub driver_version: Option<String>,
	pub agave_version: Option<String>,
	pub platform_tools_version: Option<String>,
	pub platform_tools_sha256: Option<String>,
	pub sbpf_arch: String,
	pub rust_version: Option<String>,
	pub builder_image: Option<String>,
}

/// Pina-free reproduction steps embedded in `build-record.v2.schema.json`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReproduceInstructions {
	pub requires_pina: bool,
	pub steps: Vec<String>,
}

/// in-toto v1 predicate documenting container isolation and deterministic
/// environment variables.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SbfProvenancePredicate {
	pub build_type: String,
	pub builder_id: String,
	pub builder_image: String,
	pub container_runtime: String,
	pub platform: String,
	pub network: String,
	pub read_only_rootfs: bool,
	pub cap_drop_all: bool,
	pub no_new_privileges: bool,
	pub source_date_epoch: String,
}

/// Content-addressed in-toto v1 / v2 verified build record emitted by
/// `pina build --verify`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifiedBuildRecordV2 {
	#[serde(rename = "$schema")]
	pub schema: String,
	pub schema_version: String,
	#[serde(rename = "_type")]
	pub statement_type: String,
	pub subject: Vec<InTotoSubject>,
	pub predicate_type: String,
	pub predicate: SbfProvenancePredicate,
	pub package_name: String,
	pub library_name: String,
	pub executable_hash: String,
	pub build: BuildRecordInputs,
	pub source: BuildRecordSource,
	pub toolchain: BuildRecordToolchain,
	pub build_time_audit: Option<BuildTimeAuditReport>,
	pub reproduce: Option<ReproduceInstructions>,
	pub diagnostics: Vec<String>,
}

/// Ephemeral native verified build output kept alive until published.
pub(crate) struct NativeVerifiedBuild {
	_snapshot: StagedProjectSnapshot,
	_target_temp: TempDir,
	pub artifact: PathBuf,
	pub program_dir: PathBuf,
	pub record: VerifiedBuildRecordV2,
}

#[derive(Clone, Debug)]
pub(crate) struct RunnerOutput {
	pub success: bool,
	pub status: String,
	pub stdout: Vec<u8>,
	pub stderr: Vec<u8>,
	pub stack_overflows: Vec<crate::build::StackOverflowRecord>,
}

pub(crate) trait BuilderRunner {
	fn capture(
		&self,
		program: &OsStr,
		args: &[OsString],
		cwd: &Path,
	) -> Result<RunnerOutput, std::io::Error>;

	fn inherit(
		&self,
		program: &OsStr,
		args: &[OsString],
		cwd: &Path,
	) -> Result<RunnerOutput, std::io::Error>;

	fn audit_snapshot(&self, program_dir: &Path) -> Option<BuildTimeAuditReport>;
}

struct SystemBuilderRunner {
	quiet_stdout: bool,
}

impl BuilderRunner for SystemBuilderRunner {
	fn capture(
		&self,
		program: &OsStr,
		args: &[OsString],
		cwd: &Path,
	) -> Result<RunnerOutput, std::io::Error> {
		let output = Command::new(program)
			.args(args)
			.current_dir(cwd)
			.stdin(Stdio::null())
			.output()?;
		Ok(RunnerOutput {
			success: output.status.success(),
			status: output.status.to_string(),
			stdout: output.stdout,
			stderr: output.stderr,
			stack_overflows: Vec::new(),
		})
	}

	fn inherit(
		&self,
		program: &OsStr,
		args: &[OsString],
		cwd: &Path,
	) -> Result<RunnerOutput, std::io::Error> {
		let stdout = if self.quiet_stdout {
			Stdio::from(std::io::stderr())
		} else {
			Stdio::inherit()
		};
		let mut command = Command::new(program);
		command
			.args(args)
			.current_dir(cwd)
			.stdin(Stdio::null())
			.stdout(stdout);
		let (status, stack_overflows) = crate::build::spawn_and_tee_stderr(&mut command)?;
		Ok(RunnerOutput {
			success: status.success(),
			status: status.to_string(),
			stdout: Vec::new(),
			stderr: Vec::new(),
			stack_overflows,
		})
	}

	fn audit_snapshot(&self, program_dir: &Path) -> Option<BuildTimeAuditReport> {
		crate::verify_audit::audit_build_surface(program_dir).ok()
	}
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct VendorCacheEntry {
	vendor_dir: PathBuf,
	config_dir: PathBuf,
}

/// Run Pina's native two-phase air-gapped container build for `project`.
pub(crate) fn build_native(
	project: &Project,
	features: &[String],
	no_default_features: bool,
	options: &NativeVerifyBuildOptions,
) -> Result<NativeVerifiedBuild, NativeVerifyBuildError> {
	let snapshot = crate::verifiable::stage_clean_project_snapshot(project)?;
	let project_config = project
		.verify_config()
		.map_err(crate::build::BuildError::from)?;
	let cache_root = resolve_vendor_cache_root(verify_vendor_cache_root(), &project.target_dir);
	let runner = SystemBuilderRunner {
		quiet_stdout: options.quiet_stdout,
	};
	build_native_from_snapshot(
		project,
		snapshot,
		&project_config,
		features,
		no_default_features,
		options,
		&cache_root,
		std::env::var_os(PINA_CONTAINER_RUNTIME_ENV).as_deref(),
		&runner,
	)
}

fn resolve_vendor_cache_root(user_cache: Option<PathBuf>, target_dir: &Path) -> PathBuf {
	user_cache.unwrap_or_else(|| target_dir.join("pina").join("verify-vendor-cache"))
}

#[allow(clippy::too_many_arguments)]
fn build_native_from_snapshot(
	project: &Project,
	snapshot: StagedProjectSnapshot,
	project_config: &VerifyConfig,
	features: &[String],
	no_default_features: bool,
	options: &NativeVerifyBuildOptions,
	cache_root: &Path,
	env_runtime: Option<&OsStr>,
	runner: &impl BuilderRunner,
) -> Result<NativeVerifiedBuild, NativeVerifyBuildError> {
	if !crate::verifiable::valid_features(features) {
		return Err(VerifyBuildError::InvalidFeatureSelection.into());
	}

	let snapshot_workspace = snapshot.snapshot_root.join(&snapshot.workspace_relative);
	let snapshot_program = snapshot.snapshot_root.join(&snapshot.program_relative);
	let workspace_manifest_path = snapshot_workspace.join("Cargo.toml");
	let workspace_manifest = fs::read_to_string(&workspace_manifest_path).map_err(|source| {
		NativeVerifyBuildError::ReadManifest {
			path: workspace_manifest_path,
			source,
		}
	})?;

	let catalog = load_toolchain_catalog(options.toolchain_catalog.as_deref())?;
	let merged_config = merge_verify_config(project_config, options);
	let toolchain = resolve_toolchain(&catalog, &merged_config, &workspace_manifest)?;

	let source_tree_sha256 = compute_source_tree_sha256(&snapshot.snapshot_root)?;
	let cargo_lock_sha256 = crate::verifiable::sha256_file(&snapshot_workspace.join("Cargo.lock"))?;
	let build_time_audit = runner.audit_snapshot(&snapshot_program);

	let runtime = detect_container_runtime(
		options.container_runtime.as_deref(),
		env_runtime,
		&snapshot.snapshot_root,
		runner,
	)?;
	let resolved_image = ensure_builder_image(
		&runtime,
		&toolchain,
		options.local_builder,
		&snapshot.snapshot_root,
		runner,
	)?;

	let vendor_entry =
		prepare_vendor_cache(&snapshot_workspace, &cargo_lock_sha256, cache_root, runner)?;

	let (target_temp, target_out) =
		prepare_target_out_dir().map_err(|source| VerifyBuildError::CreateSnapshot { source })?;

	let compile_args = build_container_compile_args(&ContainerCompileSpec {
		snapshot_root: &snapshot.snapshot_root,
		workspace_relative: &snapshot.workspace_relative,
		program_relative: &snapshot.program_relative,
		vendor_dir: &vendor_entry.vendor_dir,
		vendor_config_dir: &vendor_entry.config_dir,
		target_out: &target_out,
		image_ref: &resolved_image,
		toolchain: &toolchain,
		features,
		no_default_features,
		user_spec: container_user_spec(&target_out),
		compact: options.compact,
	});

	let compile_output = runner
		.inherit(&runtime, &compile_args, &snapshot.snapshot_root)
		.map_err(|source| exec_err(&format!("{} run", runtime.to_string_lossy()), source))?;
	if !compile_output.success {
		return Err(NativeVerifyBuildError::ContainerFailed {
			runtime: runtime.to_string_lossy().into_owned(),
			step: "compile",
			status: compile_output.status,
			detail: stderr_summary(&compile_output.stderr),
		});
	}
	let stack_limit = options
		.stack_limit
		.unwrap_or(pina_profile::DEFAULT_SBF_STACK_LIMIT);
	if let Err((summary, limit)) = crate::build::check_compiler_stack_overflows(
		&compile_output.stack_overflows,
		stack_limit,
		options.allow_stack_overflow,
	) {
		return Err(crate::build::BuildError::StackFrameOverflow { summary, limit }.into());
	}

	let artifact = locate_compiled_artifact(&target_out, &toolchain, &project.library_name)?;
	crate::verifiable::ensure_regular_file(&artifact)?;
	let executable_hash = crate::verifiable::executable_hash(&artifact)?;

	let workspace_path = crate::verifiable::portable_path(&snapshot.workspace_relative);
	let program_path = crate::verifiable::portable_path(&snapshot.program_relative);
	let mut diagnostics: Vec<String> = snapshot
		.diagnostics
		.iter()
		.map(|item| (*item).to_owned())
		.collect();
	if build_time_audit.is_none() {
		diagnostics.push("build-time-audit-unavailable".to_owned());
	}

	let build_inputs = BuildRecordInputs {
		mount_path: ".".to_owned(),
		workspace_path,
		program_path,
		library_name: project.library_name.clone(),
		features: features.to_vec(),
		default_features: !no_default_features,
		cargo_lock_sha256,
		compact: options.compact,
	};
	let source_info = BuildRecordSource {
		repository: snapshot.repository.clone(),
		revision: Some(snapshot.revision.clone()),
		source_tree_sha256: Some(source_tree_sha256),
		dirty: false,
	};
	let record_toolchain = BuildRecordToolchain {
		driver: toolchain.driver.as_str().to_owned(),
		driver_version: Some(toolchain.driver_version.clone()),
		agave_version: toolchain.agave_version.clone(),
		platform_tools_version: toolchain.platform_tools_version.clone(),
		platform_tools_sha256: toolchain.platform_tools_sha256.clone(),
		sbpf_arch: toolchain.sbpf_arch.clone(),
		rust_version: toolchain.rust_version.clone(),
		builder_image: Some(resolved_image.clone()),
	};
	let reproduce =
		build_reproduce_instructions(&source_info, &build_inputs, &toolchain, &resolved_image);

	let record = VerifiedBuildRecordV2 {
		schema: BUILD_RECORD_SCHEMA_URI.to_owned(),
		schema_version: BUILD_RECORD_SCHEMA_VERSION.to_owned(),
		statement_type: IN_TOTO_STATEMENT_TYPE.to_owned(),
		subject: vec![InTotoSubject {
			name: format!("{}.so", project.library_name),
			digest: InTotoDigest {
				sha256: executable_hash.clone(),
			},
		}],
		predicate_type: PINA_SBF_PREDICATE_TYPE.to_owned(),
		predicate: SbfProvenancePredicate {
			build_type: PINA_SBF_BUILD_TYPE.to_owned(),
			builder_id: format!(
				"https://pina.rs/builders/pina-cli@{}",
				env!("CARGO_PKG_VERSION")
			),
			builder_image: resolved_image,
			container_runtime: runtime.to_string_lossy().into_owned(),
			platform: "linux/amd64".to_owned(),
			network: "none".to_owned(),
			read_only_rootfs: true,
			cap_drop_all: true,
			no_new_privileges: true,
			source_date_epoch: "0".to_owned(),
		},
		package_name: project.package_name.clone(),
		library_name: project.library_name.clone(),
		executable_hash,
		build: build_inputs,
		source: source_info,
		toolchain: record_toolchain,
		build_time_audit,
		reproduce: Some(reproduce),
		diagnostics,
	};

	Ok(NativeVerifiedBuild {
		_snapshot: snapshot,
		_target_temp: target_temp,
		artifact,
		program_dir: snapshot_program,
		record,
	})
}

/// Publish a native v2 build record and its content-addressed `.so` artifact
/// atomically under `<target_dir>/pina/verifiable/`.
pub(crate) fn publish_v2_record(
	verified: &NativeVerifiedBuild,
	target_dir: &Path,
) -> Result<PathBuf, VerifyBuildError> {
	let output_dir = target_dir.join("pina/verifiable");
	let stem = format!(
		"{}-{}",
		verified.record.library_name, verified.record.executable_hash
	);
	let artifact_path = output_dir.join(format!("{stem}.so"));
	let manifest_path = output_dir.join(format!("{stem}.json"));
	fs::create_dir_all(&output_dir).map_err(|source| {
		VerifyBuildError::PublishRecord {
			path: output_dir.clone(),
			source,
		}
	})?;
	crate::verifiable::ensure_record_path(&output_dir, true)?;
	crate::verifiable::ensure_record_path(&artifact_path, false)?;
	crate::verifiable::ensure_record_path(&manifest_path, false)?;
	crate::verifiable::copy_atomic(&verified.artifact, &artifact_path)?;
	let manifest = encode_v2_record(&verified.record)?;
	crate::verifiable::write_atomic(&manifest_path, &manifest)?;

	Ok(manifest_path)
}

fn encode_v2_record(record: &VerifiedBuildRecordV2) -> Result<Vec<u8>, VerifyBuildError> {
	serde_json::to_vec_pretty(record).map_err(|source| VerifyBuildError::SerializeRecord { source })
}

/// Parse a [`VerifiedBuildRecordV2`] directly from an already-parsed JSON
/// [`serde_json::Value`] so the CLI binary does not monomorphize `serde_derive`
/// map/seq deserializers for the full provenance and audit object graphs.
#[inline(never)]
pub(crate) fn parse_v2_record_from_value<'a>(
	raw: &'a serde_json::Value,
) -> Result<VerifiedBuildRecordV2, serde_json::Error> {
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
	let json_opt_bool = |obj: &serde_json::Map<String, serde_json::Value>,
	                     key: &str|
	 -> Result<bool, serde_json::Error> {
		match obj.get(key) {
			None | Some(serde_json::Value::Null) => Ok(false),
			Some(serde_json::Value::Bool(flag)) => Ok(*flag),
			Some(_) => {
				Err(json_de_err(&format!(
					"optional field `{key}` must be a boolean"
				)))
			}
		}
	};
	let json_req_arr = |obj: &'a serde_json::Map<String, serde_json::Value>,
	                    key: &str|
	 -> Result<&'a [serde_json::Value], serde_json::Error> {
		obj.get(key)
			.and_then(serde_json::Value::as_array)
			.map(Vec::as_slice)
			.ok_or_else(|| json_de_err(&format!("missing or invalid array field `{key}`")))
	};
	let json_req_obj =
		|obj: &'a serde_json::Map<String, serde_json::Value>,
		 key: &str|
		 -> Result<&'a serde_json::Map<String, serde_json::Value>, serde_json::Error> {
			obj.get(key)
				.and_then(serde_json::Value::as_object)
				.ok_or_else(|| json_de_err(&format!("missing or invalid object field `{key}`")))
		};
	let json_req_str_vec = |obj: &'a serde_json::Map<String, serde_json::Value>,
	                        key: &str|
	 -> Result<Vec<String>, serde_json::Error> {
		json_req_arr(obj, key)?
			.iter()
			.map(|v| {
				v.as_str()
					.map(str::to_owned)
					.ok_or_else(|| json_de_err(&format!("expected string element in `{key}`")))
			})
			.collect()
	};

	let obj = raw
		.as_object()
		.ok_or_else(|| json_de_err("build record must be a JSON object"))?;
	let subject = json_req_arr(obj, "subject")?
		.iter()
		.map(|entry| {
			let s = entry
				.as_object()
				.ok_or_else(|| json_de_err("subject entry must be an object"))?;
			let d = json_req_obj(s, "digest")?;
			Ok(InTotoSubject {
				name: json_req_str(s, "name")?,
				digest: InTotoDigest {
					sha256: json_req_str(d, "sha256")?,
				},
			})
		})
		.collect::<Result<Vec<_>, _>>()?;
	let pred = json_req_obj(obj, "predicate")?;
	let predicate = SbfProvenancePredicate {
		build_type: json_req_str(pred, "buildType")?,
		builder_id: json_req_str(pred, "builderId")?,
		builder_image: json_req_str(pred, "builderImage")?,
		container_runtime: json_req_str(pred, "containerRuntime")?,
		platform: json_req_str(pred, "platform")?,
		network: json_req_str(pred, "network")?,
		read_only_rootfs: json_req_bool(pred, "readOnlyRootfs")?,
		cap_drop_all: json_req_bool(pred, "capDropAll")?,
		no_new_privileges: json_req_bool(pred, "noNewPrivileges")?,
		source_date_epoch: json_req_str(pred, "sourceDateEpoch")?,
	};
	let b = json_req_obj(obj, "build")?;
	let build = BuildRecordInputs {
		mount_path: json_req_str(b, "mountPath")?,
		workspace_path: json_req_str(b, "workspacePath")?,
		program_path: json_req_str(b, "programPath")?,
		library_name: json_req_str(b, "libraryName")?,
		features: json_req_str_vec(b, "features")?,
		default_features: json_req_bool(b, "defaultFeatures")?,
		cargo_lock_sha256: json_req_str(b, "cargoLockSha256")?,
		compact: json_opt_bool(b, "compact")?,
	};
	let src = json_req_obj(obj, "source")?;
	let source = BuildRecordSource {
		repository: json_opt_str(src, "repository")?,
		revision: json_opt_str(src, "revision")?,
		source_tree_sha256: json_opt_str(src, "sourceTreeSha256")?,
		dirty: json_req_bool(src, "dirty")?,
	};
	let tc = json_req_obj(obj, "toolchain")?;
	let toolchain = BuildRecordToolchain {
		driver: json_req_str(tc, "driver")?,
		driver_version: json_opt_str(tc, "driverVersion")?,
		agave_version: json_opt_str(tc, "agaveVersion")?,
		platform_tools_version: json_opt_str(tc, "platformToolsVersion")?,
		platform_tools_sha256: json_opt_str(tc, "platformToolsSha256")?,
		sbpf_arch: json_req_str(tc, "sbpfArch")?,
		rust_version: json_opt_str(tc, "rustVersion")?,
		builder_image: json_opt_str(tc, "builderImage")?,
	};
	let build_time_audit = match obj.get("buildTimeAudit") {
		None | Some(serde_json::Value::Null) => None,
		Some(v) => Some(crate::verify_audit::parse_build_time_audit_from_value(v)?),
	};
	let reproduce = match obj.get("reproduce") {
		None | Some(serde_json::Value::Null) => None,
		Some(v) => {
			let r = v
				.as_object()
				.ok_or_else(|| json_de_err("`reproduce` must be a JSON object"))?;
			Some(ReproduceInstructions {
				requires_pina: json_req_bool(r, "requiresPina")?,
				steps: json_req_str_vec(r, "steps")?,
			})
		}
	};

	Ok(VerifiedBuildRecordV2 {
		schema: json_req_str(obj, "$schema")?,
		schema_version: json_req_str(obj, "schemaVersion")?,
		statement_type: json_req_str(obj, "_type")?,
		subject,
		predicate_type: json_req_str(obj, "predicateType")?,
		predicate,
		package_name: json_req_str(obj, "packageName")?,
		library_name: json_req_str(obj, "libraryName")?,
		executable_hash: json_req_str(obj, "executableHash")?,
		build,
		source,
		toolchain,
		build_time_audit,
		reproduce,
		diagnostics: json_req_str_vec(obj, "diagnostics")?,
	})
}

/// Merge CLI overrides onto a project's `[verify]` configuration.
#[must_use]
pub fn merge_verify_config(
	project_config: &VerifyConfig,
	options: &NativeVerifyBuildOptions,
) -> VerifyConfig {
	let mut merged = project_config.clone();
	if let Some(agave) = &options.agave {
		merged.agave = Some(agave.clone());
	}
	if let Some(driver) = &options.driver {
		merged.driver = Some(driver.clone());
	}
	if let Some(platform_tools) = &options.platform_tools {
		merged.platform_tools = Some(platform_tools.clone());
	}
	if let Some(sbpf_arch) = &options.sbpf_arch {
		merged.sbpf_arch = Some(sbpf_arch.clone());
	}
	if let Some(builder_image) = &options.builder_image {
		merged.builder_image = Some(builder_image.clone());
	}
	merged
}

/// Compute a canonical, cross-platform SHA-256 digest over every regular file
/// in a staged clean source tree.
///
/// Files are sorted byte-lexicographically by POSIX relative path (`/`), and
/// each file contributes `path \0 length_le \0 bytes \n` so directory traversal
/// order and host OS path separators never affect the digest.
///
/// # Errors
///
/// Returns [`NativeVerifyBuildError::SourceTreeHash`] if walking or reading
/// any file fails.
pub fn compute_source_tree_sha256(root: &Path) -> Result<String, NativeVerifyBuildError> {
	let mut entries: Vec<(String, PathBuf)> = Vec::new();
	for entry in walkdir::WalkDir::new(root).follow_links(false) {
		let entry = entry.map_err(|error| {
			let path = error
				.path()
				.map_or_else(|| root.to_path_buf(), Path::to_path_buf);
			source_tree_hash_err(path, std::io::Error::from(error))
		})?;
		if entry.file_type().is_file() {
			let rel = entry.path().strip_prefix(root).unwrap_or(entry.path());
			entries.push((crate::verifiable::portable_path(rel), entry.into_path()));
		}
	}

	entries.sort_by(|left, right| left.0.cmp(&right.0));
	hash_source_tree_entries(&entries)
}

fn hash_source_tree_entries(
	entries: &[(String, PathBuf)],
) -> Result<String, NativeVerifyBuildError> {
	let mut hasher = Sha256::new();
	for (rel, path) in entries {
		hash_source_tree_file(rel, path, &mut hasher)
			.map_err(|source| source_tree_hash_err(path.clone(), source))?;
	}

	Ok(hex_encode(&hasher.finalize()))
}

fn hash_source_tree_file(rel: &str, path: &Path, hasher: &mut Sha256) -> std::io::Result<()> {
	let bytes = fs::read(path)?;
	hasher.update(rel.as_bytes());
	hasher.update(b"\0");
	hasher.update((bytes.len() as u64).to_le_bytes());
	hasher.update(b"\0");
	hasher.update(&bytes);
	hasher.update(b"\n");
	Ok(())
}

fn source_tree_hash_err(path: PathBuf, source: std::io::Error) -> NativeVerifyBuildError {
	NativeVerifyBuildError::SourceTreeHash { path, source }
}

/// Resolve Pina's per-user content-addressed vendor cache directory.
#[must_use]
pub fn verify_vendor_cache_root() -> Option<PathBuf> {
	let override_dir = std::env::var_os(PINA_VERIFY_CACHE_DIR_ENV);
	let xdg = std::env::var_os("XDG_CACHE_HOME");
	let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
	verify_vendor_cache_root_from(override_dir.as_deref(), xdg.as_deref(), home.as_deref())
}

fn verify_vendor_cache_root_from(
	override_dir: Option<&OsStr>,
	xdg_cache_home: Option<&OsStr>,
	home_dir: Option<&OsStr>,
) -> Option<PathBuf> {
	if let Some(dir) = override_dir.filter(|value| !value.is_empty()) {
		return Some(PathBuf::from(dir));
	}
	if let Some(xdg) = xdg_cache_home.filter(|value| !value.is_empty()) {
		return Some(PathBuf::from(xdg).join("pina").join("verify-vendor"));
	}
	home_dir.filter(|value| !value.is_empty()).map(|home| {
		PathBuf::from(home)
			.join(".cache")
			.join("pina")
			.join("verify-vendor")
	})
}

/// Rewrite `cargo vendor` TOML stdout so every `directory = "..."` entry points
/// to `/vendor` inside the air-gapped build container.
#[must_use]
pub fn rewrite_vendor_config(raw_config: &str) -> String {
	let mut out = String::with_capacity(raw_config.len());
	for line in raw_config.lines() {
		let trimmed = line.trim_start();
		if trimmed.starts_with("directory") && trimmed.contains('=') {
			let indent_len = line.len() - trimmed.len();
			out.push_str(&line[..indent_len]);
			out.push_str("directory = \"/vendor\"\n");
		} else {
			out.push_str(line);
			out.push('\n');
		}
	}
	out
}

/// Detect a working container runtime (`docker` or `podman`) from explicit CLI
/// flag, `PINA_CONTAINER_RUNTIME`, or `PATH` probing.
fn detect_container_runtime(
	override_runtime: Option<&OsStr>,
	env_runtime: Option<&OsStr>,
	cwd: &Path,
	runner: &impl BuilderRunner,
) -> Result<OsString, NativeVerifyBuildError> {
	if let Some(explicit) = override_runtime
		.filter(|value| !value.is_empty())
		.or_else(|| env_runtime.filter(|value| !value.is_empty()))
	{
		let check = runner
			.capture(explicit, &[OsString::from("--version")], cwd)
			.map_err(|source| {
				NativeVerifyBuildError::Exec {
					command: explicit.to_string_lossy().into_owned(),
					source,
				}
			})?;
		if !check.success {
			return Err(NativeVerifyBuildError::ContainerFailed {
				runtime: explicit.to_string_lossy().into_owned(),
				step: "version",
				status: check.status,
				detail: stderr_summary(&check.stderr),
			});
		}
		return Ok(explicit.to_os_string());
	}

	for candidate in ["docker", "podman"] {
		let program = OsStr::new(candidate);
		if let Ok(output) = runner.capture(program, &[OsString::from("--version")], cwd)
			&& output.success
		{
			return Ok(program.to_os_string());
		}
	}

	Err(NativeVerifyBuildError::MissingContainerRuntime)
}

/// Ensure the requested builder OCI image is available locally, preferring a
/// prebuilt image when allowed and falling back to Day-0 deterministic
/// Dockerfile synthesis.
fn ensure_builder_image(
	runtime: &OsStr,
	toolchain: &ResolvedToolchain,
	local_builder: bool,
	cwd: &Path,
	runner: &impl BuilderRunner,
) -> Result<String, NativeVerifyBuildError> {
	if !local_builder && let Some(image) = toolchain.builder_image.as_deref() {
		if let Some(resolved) = inspect_image_ref(runtime, image, cwd, runner) {
			return Ok(resolved);
		}
		let pull_args = [
			OsString::from("pull"),
			OsString::from("--platform=linux/amd64"),
			OsString::from(image),
		];
		if let Ok(pull) = runner.inherit(runtime, &pull_args, cwd)
			&& pull.success
		{
			return Ok(
				inspect_image_ref(runtime, image, cwd, runner).unwrap_or_else(|| image.to_owned())
			);
		}
	}

	let dockerfile = synthesize_builder_dockerfile(toolchain);
	let tag = local_builder_image_tag(&dockerfile);
	if inspect_image_format(runtime, "{{.Id}}", &tag, cwd, runner).is_some() {
		return Ok(tag);
	}

	let (build_ctx, dockerfile_path) = prepare_dockerfile_context_in(None, &dockerfile)?;

	let build_args = [
		OsString::from("build"),
		OsString::from("--platform=linux/amd64"),
		OsString::from("-t"),
		OsString::from(&tag),
		OsString::from("-f"),
		dockerfile_path.into_os_string(),
		build_ctx.path().as_os_str().to_owned(),
	];
	let build = runner
		.inherit(runtime, &build_args, cwd)
		.map_err(|source| exec_err(&format!("{} build", runtime.to_string_lossy()), source))?;
	if !build.success {
		return Err(NativeVerifyBuildError::ContainerFailed {
			runtime: runtime.to_string_lossy().into_owned(),
			step: "build-image",
			status: build.status,
			detail: stderr_summary(&build.stderr),
		});
	}

	Ok(tag)
}

fn prepare_dockerfile_context_in(
	base_dir: Option<&Path>,
	dockerfile: &str,
) -> Result<(TempDir, PathBuf), NativeVerifyBuildError> {
	write_dockerfile_tempdir(base_dir, dockerfile).map_err(|source| {
		NativeVerifyBuildError::Verify(VerifyBuildError::CreateSnapshot { source })
	})
}

fn write_dockerfile_tempdir(
	base_dir: Option<&Path>,
	dockerfile: &str,
) -> std::io::Result<(TempDir, PathBuf)> {
	let mut builder = tempfile::Builder::new();
	builder.prefix("pina-sbf-builder-");
	let build_ctx = match base_dir {
		Some(dir) => builder.tempdir_in(dir)?,
		None => builder.tempdir()?,
	};
	let dockerfile_path = build_ctx.path().join("Dockerfile");
	fs::write(&dockerfile_path, dockerfile.as_bytes())?;
	Ok((build_ctx, dockerfile_path))
}

fn inspect_image_ref(
	runtime: &OsStr,
	image: &str,
	cwd: &Path,
	runner: &impl BuilderRunner,
) -> Option<String> {
	inspect_image_format(
		runtime,
		"{{if .RepoDigests}}{{index .RepoDigests 0}}{{else}}{{.Id}}{{end}}",
		image,
		cwd,
		runner,
	)
}

fn inspect_image_format(
	runtime: &OsStr,
	format: &str,
	image: &str,
	cwd: &Path,
	runner: &impl BuilderRunner,
) -> Option<String> {
	let args = [
		OsString::from("image"),
		OsString::from("inspect"),
		OsString::from("--format"),
		OsString::from(format),
		OsString::from(image),
	];
	let output = runner.capture(runtime, &args, cwd).ok()?;
	if !output.success {
		return None;
	}
	let value = String::from_utf8(output.stdout).ok()?;
	let trimmed = value.trim();
	(!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn is_complete_vendor_cache(entry_dir: &Path) -> bool {
	entry_dir.join(".complete").is_file()
		&& entry_dir.join("vendor").is_dir()
		&& entry_dir.join("config").join("config.toml").is_file()
}

/// Prepare or reuse a content-addressed `cargo vendor --locked` directory keyed
/// by `cargo_lock_sha256`.
fn prepare_vendor_cache(
	workspace_dir: &Path,
	cargo_lock_sha256: &str,
	cache_root: &Path,
	runner: &impl BuilderRunner,
) -> Result<VendorCacheEntry, NativeVerifyBuildError> {
	let entry_dir = cache_root.join(cargo_lock_sha256);
	let vendor_dir = entry_dir.join("vendor");
	let config_dir = entry_dir.join("config");
	if is_complete_vendor_cache(&entry_dir) {
		return Ok(VendorCacheEntry {
			vendor_dir,
			config_dir,
		});
	}

	let (staging, staging_vendor, staging_config_dir) =
		init_vendor_staging(cache_root).map_err(|source| cache_io_err(cache_root, source))?;

	let cargo = std::env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"));
	let manifest_path = workspace_dir.join("Cargo.toml");
	let vendor_args = [
		OsString::from("vendor"),
		OsString::from("--locked"),
		OsString::from("--versioned-dirs"),
		OsString::from("--manifest-path"),
		manifest_path.into_os_string(),
		staging_vendor.into_os_string(),
	];
	let output = runner
		.capture(&cargo, &vendor_args, workspace_dir)
		.map_err(|source| exec_err("cargo vendor --locked", source))?;
	if !output.success {
		return Err(NativeVerifyBuildError::VendorFailed {
			status: output.status,
			detail: stderr_summary(&output.stderr),
		});
	}

	let raw_config = String::from_utf8_lossy(&output.stdout);
	let rewritten = rewrite_vendor_config(&raw_config);
	write_vendor_staging(
		staging.path(),
		&staging_config_dir,
		&rewritten,
		cargo_lock_sha256,
	)?;

	let staging_path = staging.keep();
	if let Err(rename_err) = fs::rename(&staging_path, &entry_dir) {
		let _ = fs::remove_dir_all(&staging_path);
		if !is_complete_vendor_cache(&entry_dir) {
			return Err(cache_io_err(&entry_dir, rename_err));
		}
	}

	Ok(VendorCacheEntry {
		vendor_dir,
		config_dir,
	})
}

fn init_vendor_staging(cache_root: &Path) -> std::io::Result<(TempDir, PathBuf, PathBuf)> {
	fs::create_dir_all(cache_root)?;
	let staging = tempfile::Builder::new()
		.prefix(".staging-")
		.tempdir_in(cache_root)?;
	let staging_vendor = staging.path().join("vendor");
	let staging_config_dir = staging.path().join("config");
	fs::create_dir(&staging_vendor)?;
	fs::create_dir(&staging_config_dir)?;
	Ok((staging, staging_vendor, staging_config_dir))
}

fn write_vendor_staging(
	staging_dir: &Path,
	staging_config_dir: &Path,
	rewritten_config: &str,
	cargo_lock_sha256: &str,
) -> Result<(), NativeVerifyBuildError> {
	write_vendor_staging_files(
		staging_dir,
		staging_config_dir,
		rewritten_config,
		cargo_lock_sha256,
	)
	.map_err(|source| cache_io_err(staging_dir, source))
}

fn write_vendor_staging_files(
	staging_dir: &Path,
	staging_config_dir: &Path,
	rewritten_config: &str,
	cargo_lock_sha256: &str,
) -> std::io::Result<()> {
	fs::write(
		staging_config_dir.join("config.toml"),
		rewritten_config.as_bytes(),
	)?;
	fs::write(staging_dir.join(".complete"), cargo_lock_sha256.as_bytes())?;
	Ok(())
}

fn cache_io_err(path: &Path, source: std::io::Error) -> NativeVerifyBuildError {
	NativeVerifyBuildError::CacheIo {
		path: path.to_path_buf(),
		source,
	}
}

fn exec_err(command: &str, source: std::io::Error) -> NativeVerifyBuildError {
	NativeVerifyBuildError::Exec {
		command: command.to_owned(),
		source,
	}
}

struct ContainerCompileSpec<'a> {
	snapshot_root: &'a Path,
	workspace_relative: &'a Path,
	program_relative: &'a Path,
	vendor_dir: &'a Path,
	vendor_config_dir: &'a Path,
	target_out: &'a Path,
	image_ref: &'a str,
	toolchain: &'a ResolvedToolchain,
	features: &'a [String],
	no_default_features: bool,
	user_spec: Option<String>,
	compact: bool,
}

fn container_rustflags(driver: VerifyDriver, compact: bool) -> Option<String> {
	match (driver, compact) {
		(VerifyDriver::CargoBuildSbf, false) => None,
		(VerifyDriver::CargoBuildSbf, true) => Some(crate::build::COMPACT_RUSTFLAGS.to_owned()),
		(VerifyDriver::SbpfLinker, false) => Some(REMAP_RUSTFLAGS.to_owned()),
		(VerifyDriver::SbpfLinker, true) => {
			Some(format!(
				"{REMAP_RUSTFLAGS} {}",
				crate::build::COMPACT_RUSTFLAGS
			))
		}
	}
}

/// Build the air-gapped, read-only container invocation arguments for
/// `docker run` / `podman run`.
fn build_container_compile_args(spec: &ContainerCompileSpec<'_>) -> Vec<OsString> {
	let workspace_in_container = container_path(CONTAINER_WORK_DIR, spec.workspace_relative);
	let program_manifest = format!(
		"{}/Cargo.toml",
		container_path(CONTAINER_WORK_DIR, spec.program_relative)
	);

	let mut args = vec![
		OsString::from("run"),
		OsString::from("--rm"),
		OsString::from("--platform=linux/amd64"),
		OsString::from("--network=none"),
		OsString::from("--read-only"),
		OsString::from("--cap-drop=ALL"),
		OsString::from("--security-opt=no-new-privileges"),
		OsString::from("--tmpfs"),
		OsString::from("/tmp:rw,nosuid,size=512m"),
	];

	if let Some(user) = &spec.user_spec {
		args.push(OsString::from("--user"));
		args.push(OsString::from(user));
	}

	for (key, value) in [
		("HOME", "/tmp/home"),
		("CARGO_HOME", "/tmp/cargo"),
		("CARGO_TARGET_DIR", CONTAINER_TARGET_DIR),
		("SOURCE_DATE_EPOCH", "0"),
		("CARGO_INCREMENTAL", "0"),
		("TZ", "UTC"),
		("LC_ALL", "C"),
	] {
		args.push(OsString::from("-e"));
		args.push(OsString::from(format!("{key}={value}")));
	}
	if let Some(rustflags) = container_rustflags(spec.toolchain.driver, spec.compact) {
		args.push(OsString::from("-e"));
		args.push(OsString::from(format!("RUSTFLAGS={rustflags}")));
	}
	if spec.compact {
		args.push(OsString::from("-e"));
		args.push(OsString::from("CARGO_PROFILE_RELEASE_PANIC=abort"));
	}

	args.push(OsString::from("-v"));
	args.push(mount_spec(spec.snapshot_root, CONTAINER_WORK_DIR, "ro"));
	args.push(OsString::from("-v"));
	args.push(mount_spec(spec.vendor_dir, CONTAINER_VENDOR_DIR, "ro"));
	args.push(OsString::from("-v"));
	args.push(mount_spec(
		spec.vendor_config_dir,
		CONTAINER_VENDOR_CONFIG_DIR,
		"ro",
	));
	args.push(OsString::from("-v"));
	args.push(mount_spec(spec.target_out, CONTAINER_TARGET_DIR, "rw"));
	args.push(OsString::from("-w"));
	args.push(OsString::from(workspace_in_container));
	args.push(OsString::from(spec.image_ref));

	// Pass all compiler flags as positional argv to `exec "$@"` so untrusted
	// paths or feature names are never interpolated into shell syntax.
	args.push(OsString::from("/bin/sh"));
	args.push(OsString::from("-ec"));
	args.push(OsString::from(
		"mkdir -p /tmp/home/.cache /tmp/cargo && { [ ! -d /opt/solana/platform-tools ] || ln -sfn \
		 /opt/solana/platform-tools /tmp/home/.cache/solana; } && cp /vendor-config/config.toml \
		 /tmp/cargo/config.toml && exec \"$@\"",
	));
	args.push(OsString::from("--"));

	let features_joined = spec.features.join(",");
	match spec.toolchain.driver {
		VerifyDriver::CargoBuildSbf => {
			args.push(OsString::from("cargo-build-sbf"));
			args.push(OsString::from("--manifest-path"));
			args.push(OsString::from(program_manifest));
			args.push(OsString::from("--sbf-out-dir"));
			args.push(OsString::from(format!("{CONTAINER_TARGET_DIR}/deploy")));
			if let Some(tools_ver) = spec.toolchain.platform_tools_version.as_deref() {
				args.push(OsString::from("--tools-version"));
				args.push(OsString::from(tools_ver));
			}
			args.push(OsString::from("--arch"));
			args.push(OsString::from(&spec.toolchain.sbpf_arch));
			args.push(OsString::from("--skip-tools-install"));
			args.push(OsString::from("--no-rustup-override"));
			args.push(OsString::from("--offline"));
			if !features_joined.is_empty() {
				args.push(OsString::from("--features"));
				args.push(OsString::from(features_joined));
			}
			if spec.no_default_features {
				args.push(OsString::from("--no-default-features"));
			}
			args.push(OsString::from("--"));
			args.push(OsString::from("--locked"));
		}
		VerifyDriver::SbpfLinker => {
			args.push(OsString::from("cargo"));
			args.push(OsString::from("build"));
			args.push(OsString::from("--release"));
			args.push(OsString::from("--offline"));
			args.push(OsString::from("--locked"));
			args.push(OsString::from("--manifest-path"));
			args.push(OsString::from(program_manifest));
			args.push(OsString::from("--target"));
			args.push(OsString::from("bpfel-unknown-none"));
			args.push(OsString::from("-Z"));
			args.push(OsString::from("build-std=core"));
			if !features_joined.is_empty() {
				args.push(OsString::from("--features"));
				args.push(OsString::from(features_joined));
			}
			if spec.no_default_features {
				args.push(OsString::from("--no-default-features"));
			}
		}
	}

	args
}

fn locate_compiled_artifact(
	target_out: &Path,
	toolchain: &ResolvedToolchain,
	library_name: &str,
) -> Result<PathBuf, NativeVerifyBuildError> {
	let candidate = match toolchain.driver {
		VerifyDriver::CargoBuildSbf => target_out.join("deploy").join(format!("{library_name}.so")),
		VerifyDriver::SbpfLinker => {
			target_out
				.join("bpfel-unknown-none")
				.join("release")
				.join(format!("lib{library_name}.so"))
		}
	};
	if !candidate.is_file() {
		return Err(NativeVerifyBuildError::MissingArtifact { path: candidate });
	}
	Ok(candidate)
}

/// Construct Pina-independent reproduction steps embedded in every v2 build
/// record (`requiresPina: false`).
#[must_use]
pub fn build_reproduce_instructions(
	source: &BuildRecordSource,
	build: &BuildRecordInputs,
	toolchain: &ResolvedToolchain,
	image_ref: &str,
) -> ReproduceInstructions {
	build_reproduce_instructions_with_compact(source, build, toolchain, image_ref, build.compact)
}

/// Construct Pina-independent reproduction steps, optionally recording
/// [`crate::build::COMPACT_RUSTFLAGS`] for `--profile compact` verified builds.
#[must_use]
pub fn build_reproduce_instructions_with_compact(
	source: &BuildRecordSource,
	build: &BuildRecordInputs,
	toolchain: &ResolvedToolchain,
	image_ref: &str,
	compact: bool,
) -> ReproduceInstructions {
	let repo = source.repository.as_deref().unwrap_or("<REPOSITORY_URL>");
	let rev = source.revision.as_deref().unwrap_or("<GIT_COMMIT_SHA>");
	let manifest_rel = if build.program_path == "." {
		"Cargo.toml".to_owned()
	} else {
		format!("{}/Cargo.toml", build.program_path)
	};
	let ws_manifest_rel = if build.workspace_path == "." {
		"Cargo.toml".to_owned()
	} else {
		format!("{}/Cargo.toml", build.workspace_path)
	};
	let features_arg = if build.features.is_empty() {
		String::new()
	} else {
		format!(" --features {}", build.features.join(","))
	};
	let no_default_arg = if build.default_features {
		""
	} else {
		" --no-default-features"
	};

	let compile_cmd = match toolchain.driver {
		VerifyDriver::CargoBuildSbf => {
			let tools_ver = toolchain
				.platform_tools_version
				.as_deref()
				.unwrap_or("v1.58");
			format!(
				"cargo-build-sbf --manifest-path /work/{manifest_rel} --sbf-out-dir /target/deploy \
				 --tools-version {tools_ver} --arch {} --skip-tools-install --no-rustup-override \
				 --offline{features_arg}{no_default_arg} -- --locked",
				toolchain.sbpf_arch
			)
		}
		VerifyDriver::SbpfLinker => {
			format!(
				"cargo build --release --offline --locked --manifest-path /work/{manifest_rel} \
				 --target bpfel-unknown-none -Z build-std=core{features_arg}{no_default_arg}"
			)
		}
	};

	let rustflags_arg =
		container_rustflags(toolchain.driver, compact).map_or_else(String::new, |flags| {
			if compact {
				format!(" -e RUSTFLAGS=\"{flags}\" -e CARGO_PROFILE_RELEASE_PANIC=abort")
			} else {
				format!(" -e RUSTFLAGS=\"{flags}\"")
			}
		});
	let output_so_path = match toolchain.driver {
		VerifyDriver::CargoBuildSbf => format!("out/deploy/{}.so", build.library_name),
		VerifyDriver::SbpfLinker => {
			format!(
				"out/bpfel-unknown-none/release/lib{}.so",
				build.library_name
			)
		}
	};

	let steps = vec![
		format!("git clone {repo} src && git -C src checkout --detach {rev}"),
		format!(
			"cargo vendor --locked --versioned-dirs --manifest-path src/{ws_manifest_rel} vendor \
			 | sed 's|^directory = .*|directory = \"/vendor\"|' > vendor-config.toml"
		),
		format!(
			"docker run --rm --platform=linux/amd64 --network=none --read-only --cap-drop=ALL \
			 --security-opt=no-new-privileges --tmpfs /tmp:rw,nosuid,size=512m -e HOME=/tmp/home \
			 -e CARGO_HOME=/tmp/cargo -e CARGO_TARGET_DIR=/target -e SOURCE_DATE_EPOCH=0 -e \
			 CARGO_INCREMENTAL=0 -e TZ=UTC -e LC_ALL=C{rustflags_arg} -v \"$PWD/src:/work:ro\" \
			 -v \"$PWD/vendor:/vendor:ro\" -v \"$PWD/vendor-config.toml:/vendor-config/config.toml:ro\" \
			 -v \"$PWD/out:/target:rw\" -w /work/{} {image_ref} /bin/sh -ec 'mkdir -p /tmp/home/.cache \
			 /tmp/cargo && {{ [ ! -d /opt/solana/platform-tools ] || ln -sfn \
			 /opt/solana/platform-tools /tmp/home/.cache/solana; }} && cp /vendor-config/config.toml \
			 /tmp/cargo/config.toml && exec {compile_cmd}'",
			build.workspace_path
		),
		format!("sha256sum {output_so_path}"),
	];

	ReproduceInstructions {
		requires_pina: false,
		steps,
	}
}

fn container_path(base: &str, relative: &Path) -> String {
	let portable = crate::verifiable::portable_path(relative);
	if portable == "." {
		base.to_owned()
	} else {
		format!("{base}/{portable}")
	}
}

fn mount_spec(host: &Path, container: &str, mode: &str) -> OsString {
	let mut spec = host.as_os_str().to_owned();
	spec.push(":");
	spec.push(container);
	spec.push(":");
	spec.push(mode);
	spec
}

fn prepare_target_out_dir() -> std::io::Result<(TempDir, PathBuf)> {
	let target_temp = tempfile::Builder::new()
		.prefix("pina-verify-target-")
		.tempdir()?;
	let target_out = target_temp.path().join("target");
	fs::create_dir(&target_out)?;
	ensure_container_writable_dir(&target_out)?;
	Ok((target_temp, target_out))
}

fn container_user_spec(owned_dir: &Path) -> Option<String> {
	#[cfg(unix)]
	{
		use std::os::unix::fs::MetadataExt as _;
		let meta = fs::metadata(owned_dir).ok()?;
		container_user_spec_for_ids(meta.uid(), meta.gid())
	}
	#[cfg(not(unix))]
	{
		let _ = owned_dir;
		None
	}
}

#[cfg(unix)]
fn container_user_spec_for_ids(uid: u32, gid: u32) -> Option<String> {
	if uid == 0 {
		return None;
	}
	Some(format!("{uid}:{gid}"))
}

fn ensure_container_writable_dir(dir: &Path) -> std::io::Result<()> {
	#[cfg(unix)]
	{
		use std::os::unix::fs::PermissionsExt as _;
		fs::set_permissions(dir, fs::Permissions::from_mode(0o777))
	}
	#[cfg(not(unix))]
	{
		let _ = dir;
		Ok(())
	}
}

fn stderr_summary(stderr: &[u8]) -> String {
	let text = String::from_utf8_lossy(stderr);
	let trimmed = text.trim();
	if trimmed.is_empty() {
		"see container output above".to_owned()
	} else {
		trimmed.to_owned()
	}
}

#[cfg(test)]
mod tests {
	use std::cell::RefCell;
	use std::collections::VecDeque;

	use super::*;
	use crate::verify_schema::VerifySchemaKind;
	use crate::verify_schema::validate_json_schema_header;
	use crate::verify_toolchains::builtin_toolchain_catalog;

	#[derive(Debug, Clone)]
	struct RecordedCall {
		program: OsString,
		args: Vec<OsString>,
		inherit: bool,
	}

	struct MockRunner {
		outputs: RefCell<VecDeque<Result<RunnerOutput, std::io::Error>>>,
		calls: RefCell<Vec<RecordedCall>>,
		on_capture: Option<Box<dyn Fn(&[OsString])>>,
		on_inherit: Option<Box<dyn Fn(&[OsString])>>,
		audit: Option<BuildTimeAuditReport>,
	}

	impl MockRunner {
		fn new(outputs: Vec<Result<RunnerOutput, std::io::Error>>) -> Self {
			Self {
				outputs: RefCell::new(VecDeque::from(outputs)),
				calls: RefCell::new(Vec::new()),
				on_capture: None,
				on_inherit: None,
				audit: None,
			}
		}

		fn ok_out(stdout: &str) -> Result<RunnerOutput, std::io::Error> {
			Ok(RunnerOutput {
				success: true,
				status: "exit status: 0".to_owned(),
				stdout: stdout.as_bytes().to_vec(),
				stderr: Vec::new(),
				stack_overflows: Vec::new(),
			})
		}

		fn fail_out(stderr: &str) -> Result<RunnerOutput, std::io::Error> {
			Ok(RunnerOutput {
				success: false,
				status: "exit status: 1".to_owned(),
				stdout: Vec::new(),
				stderr: stderr.as_bytes().to_vec(),
				stack_overflows: Vec::new(),
			})
		}
	}

	impl BuilderRunner for MockRunner {
		fn capture(
			&self,
			program: &OsStr,
			args: &[OsString],
			_cwd: &Path,
		) -> Result<RunnerOutput, std::io::Error> {
			self.calls.borrow_mut().push(RecordedCall {
				program: program.to_os_string(),
				args: args.to_vec(),
				inherit: false,
			});
			if let Some(callback) = &self.on_capture {
				callback(args);
			}
			self.outputs
				.borrow_mut()
				.pop_front()
				.expect("mock capture output")
		}

		fn inherit(
			&self,
			program: &OsStr,
			args: &[OsString],
			_cwd: &Path,
		) -> Result<RunnerOutput, std::io::Error> {
			self.calls.borrow_mut().push(RecordedCall {
				program: program.to_os_string(),
				args: args.to_vec(),
				inherit: true,
			});
			if let Some(callback) = &self.on_inherit {
				callback(args);
			}
			self.outputs
				.borrow_mut()
				.pop_front()
				.expect("mock inherit output")
		}

		fn audit_snapshot(&self, _program_dir: &Path) -> Option<BuildTimeAuditReport> {
			self.audit.clone()
		}
	}

	#[test]
	fn source_tree_hash_is_deterministic_and_sensitive_to_paths_and_bytes() {
		let dir_a = tempfile::tempdir().unwrap();
		let dir_b = tempfile::tempdir().unwrap();

		fs::create_dir_all(dir_a.path().join("src")).unwrap();
		fs::write(
			dir_a.path().join("Cargo.toml"),
			b"[package]\nname = \"a\"\n",
		)
		.unwrap();
		fs::write(dir_a.path().join("src/lib.rs"), b"pub fn x() {}\n").unwrap();

		// Write in reverse order into dir_b.
		fs::create_dir_all(dir_b.path().join("src")).unwrap();
		fs::write(dir_b.path().join("src/lib.rs"), b"pub fn x() {}\n").unwrap();
		fs::write(
			dir_b.path().join("Cargo.toml"),
			b"[package]\nname = \"a\"\n",
		)
		.unwrap();

		let hash_a = compute_source_tree_sha256(dir_a.path()).unwrap();
		let hash_b = compute_source_tree_sha256(dir_b.path()).unwrap();
		assert_eq!(hash_a, hash_b);
		assert_eq!(hash_a.len(), 64);

		// Changing 1 byte changes the tree digest.
		fs::write(dir_b.path().join("src/lib.rs"), b"pub fn y() {}\n").unwrap();
		let hash_c = compute_source_tree_sha256(dir_b.path()).unwrap();
		assert_ne!(hash_a, hash_c);

		// Missing root returns SourceTreeHash error.
		assert!(matches!(
			compute_source_tree_sha256(&dir_a.path().join("does-not-exist")),
			Err(NativeVerifyBuildError::SourceTreeHash { .. })
		));
	}

	#[test]
	fn vendor_cache_root_and_config_rewriting_work() {
		assert_eq!(
			verify_vendor_cache_root_from(Some(OsStr::new("/custom")), None, None),
			Some(PathBuf::from("/custom"))
		);
		assert_eq!(
			verify_vendor_cache_root_from(
				Some(OsStr::new("")),
				Some(OsStr::new("/xdg")),
				Some(OsStr::new("/home/u"))
			),
			Some(PathBuf::from("/xdg/pina/verify-vendor"))
		);
		assert_eq!(
			verify_vendor_cache_root_from(None, None, Some(OsStr::new("/home/u"))),
			Some(PathBuf::from("/home/u/.cache/pina/verify-vendor"))
		);
		assert_eq!(verify_vendor_cache_root_from(None, None, None), None);

		let raw = "[source.crates-io]\nreplace-with = \"vendored-sources\"\n\n\
		           [source.vendored-sources]\n  directory = \"/tmp/host/staging/vendor\"\n";
		let rewritten = rewrite_vendor_config(raw);
		assert!(rewritten.contains("  directory = \"/vendor\"\n"));
		assert!(!rewritten.contains("/tmp/host/staging/vendor"));
		assert!(rewritten.contains("replace-with = \"vendored-sources\""));
	}

	#[test]
	fn merges_verify_config_and_builds_container_args_and_reproduce_steps() {
		let base = VerifyConfig {
			agave: Some("4.3.0".to_owned()),
			sbpf_arch: Some("v2".to_owned()),
			..VerifyConfig::default()
		};
		let opts = NativeVerifyBuildOptions {
			agave: Some("4.4.2".to_owned()),
			driver: Some("cargo-build-sbf".to_owned()),
			platform_tools: Some("v1.58".to_owned()),
			sbpf_arch: Some("v3".to_owned()),
			builder_image: Some("ghcr.io/pina-rs/sbf-builder@sha256:abc".to_owned()),
			..NativeVerifyBuildOptions::default()
		};
		let merged = merge_verify_config(&base, &opts);
		assert_eq!(merged.agave.as_deref(), Some("4.4.2"));
		assert_eq!(merged.driver.as_deref(), Some("cargo-build-sbf"));
		assert_eq!(merged.platform_tools.as_deref(), Some("v1.58"));
		assert_eq!(merged.sbpf_arch.as_deref(), Some("v3"));
		assert_eq!(
			merged.builder_image.as_deref(),
			Some("ghcr.io/pina-rs/sbf-builder@sha256:abc")
		);

		let catalog = builtin_toolchain_catalog();
		let sbf_tc = resolve_toolchain(&catalog, &VerifyConfig::default(), "").unwrap();
		let features = vec!["bpf-entrypoint".to_owned(), "logs".to_owned()];
		let args = build_container_compile_args(&ContainerCompileSpec {
			snapshot_root: Path::new("/host/src"),
			workspace_relative: Path::new(""),
			program_relative: Path::new("programs/demo"),
			vendor_dir: Path::new("/host/vendor"),
			vendor_config_dir: Path::new("/host/vcfg"),
			target_out: Path::new("/host/target"),
			image_ref: "ghcr.io/pina-rs/sbf-builder:v1.58-cbf4.6.0",
			toolchain: &sbf_tc,
			features: &features,
			no_default_features: true,
			user_spec: Some("1000:1000".to_owned()),
			compact: false,
		});
		let rendered: Vec<String> = args
			.iter()
			.map(|item| item.to_string_lossy().into_owned())
			.collect();
		assert!(rendered.contains(&"--network=none".to_owned()));
		assert!(rendered.contains(&"--read-only".to_owned()));
		assert!(rendered.contains(&"--cap-drop=ALL".to_owned()));
		assert!(rendered.contains(&"--security-opt=no-new-privileges".to_owned()));
		assert!(rendered.contains(&"--user".to_owned()));
		assert!(rendered.contains(&"1000:1000".to_owned()));
		assert!(rendered.contains(&"/host/src:/work:ro".to_owned()));
		assert!(rendered.contains(&"/host/vendor:/vendor:ro".to_owned()));
		assert!(rendered.contains(&"/host/target:/target:rw".to_owned()));
		assert!(rendered.contains(&"cargo-build-sbf".to_owned()));
		assert!(rendered.contains(&"--skip-tools-install".to_owned()));
		assert!(rendered.contains(&"--no-rustup-override".to_owned()));
		assert!(rendered.contains(&"--offline".to_owned()));
		assert!(rendered.contains(&"--no-default-features".to_owned()));
		assert!(rendered.contains(&"bpf-entrypoint,logs".to_owned()));
		assert!(rendered.contains(&"/work/programs/demo/Cargo.toml".to_owned()));
		assert!(!rendered.iter().any(|item| item.starts_with("RUSTFLAGS=")));

		// Also verify sbpf-linker driver args and reproduce steps.
		let linker_tc = resolve_toolchain(
			&catalog,
			&VerifyConfig {
				driver: Some("sbpf-linker".to_owned()),
				..VerifyConfig::default()
			},
			"",
		)
		.unwrap();
		let linker_args = build_container_compile_args(&ContainerCompileSpec {
			snapshot_root: Path::new("/host/src"),
			workspace_relative: Path::new("ws"),
			program_relative: Path::new("ws"),
			vendor_dir: Path::new("/host/vendor"),
			vendor_config_dir: Path::new("/host/vcfg"),
			target_out: Path::new("/host/target"),
			image_ref: "pina-sbf-builder:local-1234",
			toolchain: &linker_tc,
			features: &features,
			no_default_features: true,
			user_spec: None,
			compact: false,
		});
		let linker_rendered: Vec<String> = linker_args
			.iter()
			.map(|item| item.to_string_lossy().into_owned())
			.collect();
		assert!(linker_rendered.contains(&"bpfel-unknown-none".to_owned()));
		assert!(linker_rendered.contains(&"build-std=core".to_owned()));
		assert!(linker_rendered.contains(&"/work/ws".to_owned()));
		assert!(
			linker_rendered
				.iter()
				.any(|item| item.starts_with("RUSTFLAGS="))
		);

		let build_inputs = BuildRecordInputs {
			mount_path: ".".to_owned(),
			workspace_path: ".".to_owned(),
			program_path: ".".to_owned(),
			library_name: "demo".to_owned(),
			features: vec!["bpf-entrypoint".to_owned()],
			default_features: false,
			cargo_lock_sha256: "a".repeat(64),
			compact: false,
		};
		let source_info = BuildRecordSource {
			repository: Some("https://github.com/pina-rs/pina".to_owned()),
			revision: Some("1".repeat(40)),
			source_tree_sha256: Some("b".repeat(64)),
			dirty: false,
		};
		let sbf_repro = build_reproduce_instructions(
			&source_info,
			&build_inputs,
			&sbf_tc,
			"ghcr.io/pina-rs/sbf-builder:v1.58-cbf4.6.0",
		);
		assert!(!sbf_repro.requires_pina);
		assert_eq!(sbf_repro.steps.len(), 4);
		assert!(sbf_repro.steps[2].contains("--network=none"));
		assert!(sbf_repro.steps[2].contains("cargo-build-sbf"));
		assert!(sbf_repro.steps[2].contains("--manifest-path /work/Cargo.toml"));
		assert!(sbf_repro.steps[2].contains("--no-default-features"));
		assert!(!sbf_repro.steps[2].contains("RUSTFLAGS="));
		assert_eq!(sbf_repro.steps[3], "sha256sum out/deploy/demo.so");

		let linker_repro = build_reproduce_instructions(
			&source_info,
			&BuildRecordInputs {
				workspace_path: "ws".to_owned(),
				program_path: "ws/prog".to_owned(),
				features: Vec::new(),
				default_features: true,
				..build_inputs
			},
			&linker_tc,
			"pina-sbf-builder:local-1234",
		);
		assert!(!linker_repro.requires_pina);
		assert!(linker_repro.steps[1].contains("src/ws/Cargo.toml"));
		assert!(linker_repro.steps[2].contains("--manifest-path /work/ws/prog/Cargo.toml"));
		assert!(linker_repro.steps[2].contains("bpfel-unknown-none"));
		assert!(linker_repro.steps[2].contains("RUSTFLAGS="));
		assert_eq!(
			linker_repro.steps[3],
			"sha256sum out/bpfel-unknown-none/release/libdemo.so"
		);
	}

	#[test]
	fn detects_container_runtime_and_handles_missing_or_failing_runtimes() {
		let dir = tempfile::tempdir().unwrap();

		// Explicit runtime succeeds; empty override falls back to non-empty env runtime;
		// empty env runtime falls back to PATH probing.
		let runner = MockRunner::new(vec![MockRunner::ok_out("Docker version 29.0")]);
		let rt = detect_container_runtime(Some(OsStr::new("my-docker")), None, dir.path(), &runner)
			.unwrap();
		assert_eq!(rt, OsString::from("my-docker"));

		let env_runner = MockRunner::new(vec![MockRunner::ok_out("podman 5.0")]);
		let rt = detect_container_runtime(
			Some(OsStr::new("")),
			Some(OsStr::new("env-podman")),
			dir.path(),
			&env_runner,
		)
		.unwrap();
		assert_eq!(rt, OsString::from("env-podman"));

		let empty_env_runner = MockRunner::new(vec![MockRunner::ok_out("Docker version 29.0")]);
		let rt =
			detect_container_runtime(None, Some(OsStr::new("")), dir.path(), &empty_env_runner)
				.unwrap();
		assert_eq!(rt, OsString::from("docker"));

		// Explicit runtime fails non-zero -> ContainerFailed.
		let runner = MockRunner::new(vec![MockRunner::fail_out("daemon down")]);
		assert!(matches!(
			detect_container_runtime(Some(OsStr::new("my-docker")), None, dir.path(), &runner),
			Err(NativeVerifyBuildError::ContainerFailed {
				step: "version",
				..
			})
		));

		// Explicit runtime spawn error -> Exec.
		let runner = MockRunner::new(vec![Err(std::io::Error::new(
			std::io::ErrorKind::NotFound,
			"not found",
		))]);
		assert!(matches!(
			detect_container_runtime(Some(OsStr::new("missing-rt")), None, dir.path(), &runner),
			Err(NativeVerifyBuildError::Exec { .. })
		));

		// Auto-detect falls back from docker to podman.
		let runner = MockRunner::new(vec![
			MockRunner::fail_out(""),
			MockRunner::ok_out("podman 5.0"),
		]);
		let rt = detect_container_runtime(None, None, dir.path(), &runner).unwrap();
		assert_eq!(rt, OsString::from("podman"));

		// Neither docker nor podman -> MissingContainerRuntime.
		let runner = MockRunner::new(vec![
			Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no")),
			Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no")),
		]);
		assert!(matches!(
			detect_container_runtime(None, None, dir.path(), &runner),
			Err(NativeVerifyBuildError::MissingContainerRuntime)
		));
	}

	#[test]
	fn ensures_builder_image_via_cache_pull_and_local_synthesis() {
		let dir = tempfile::tempdir().unwrap();
		let catalog = builtin_toolchain_catalog();
		let tc = resolve_toolchain(&catalog, &VerifyConfig::default(), "").unwrap();

		// 1. Prebuilt image already present locally -> returns RepoDigest.
		let runner = MockRunner::new(vec![MockRunner::ok_out(
			"ghcr.io/pina-rs/sbf-builder@sha256:deadbeef\n",
		)]);
		let img =
			ensure_builder_image(OsStr::new("docker"), &tc, false, dir.path(), &runner).unwrap();
		assert_eq!(img, "ghcr.io/pina-rs/sbf-builder@sha256:deadbeef");

		// 2. Prebuilt not local -> pull succeeds -> inspect returns digest.
		let runner = MockRunner::new(vec![
			MockRunner::fail_out("no such image"),
			MockRunner::ok_out("pulled"),
			MockRunner::ok_out("ghcr.io/pina-rs/sbf-builder@sha256:cafe\n"),
		]);
		let img =
			ensure_builder_image(OsStr::new("docker"), &tc, false, dir.path(), &runner).unwrap();
		assert_eq!(img, "ghcr.io/pina-rs/sbf-builder@sha256:cafe");

		// 3. Prebuilt inspect & pull fail -> synthesizes local Dockerfile & builds image.
		let expected_tag = local_builder_image_tag(&synthesize_builder_dockerfile(&tc));
		let runner = MockRunner::new(vec![
			MockRunner::fail_out("no such image"),
			MockRunner::fail_out("pull denied"),
			MockRunner::fail_out("local tag not built yet"),
			MockRunner::ok_out("built"),
		]);
		let img =
			ensure_builder_image(OsStr::new("docker"), &tc, false, dir.path(), &runner).unwrap();
		assert_eq!(img, expected_tag);

		// 4. Local builder cache hit skips `docker build`.
		let runner = MockRunner::new(vec![MockRunner::ok_out("sha256:1234\n")]);
		let img =
			ensure_builder_image(OsStr::new("docker"), &tc, true, dir.path(), &runner).unwrap();
		assert_eq!(img, expected_tag);
		let calls = runner.calls.borrow();
		assert_eq!(calls.len(), 1);
		assert_eq!(calls[0].program, OsString::from("docker"));
		assert!(!calls[0].inherit);
		assert!(calls[0].args.contains(&OsString::from("inspect")));

		// 5. Local builder failure returns ContainerFailed(build-image).
		let runner = MockRunner::new(vec![
			MockRunner::fail_out("missing"),
			MockRunner::fail_out("build error"),
		]);
		assert!(matches!(
			ensure_builder_image(OsStr::new("docker"), &tc, true, dir.path(), &runner),
			Err(NativeVerifyBuildError::ContainerFailed {
				step: "build-image",
				..
			})
		));
	}

	#[test]
	fn vendor_cache_populates_and_reuses_content_addressed_entries() {
		let dir = tempfile::tempdir().unwrap();
		let ws = dir.path().join("ws");
		let cache = dir.path().join("cache");
		fs::create_dir_all(&ws).unwrap();
		fs::write(ws.join("Cargo.toml"), "[workspace]\n").unwrap();
		let lock_hash = "c".repeat(64);

		// Miss: calls `cargo vendor --locked`, writes rewritten config and `.complete`.
		let runner = MockRunner::new(vec![MockRunner::ok_out(
			"[source.crates-io]\nreplace-with = \"vendored-sources\"\n\
			 [source.vendored-sources]\ndirectory = \"/host/tmp/vendor\"\n",
		)]);
		let entry = prepare_vendor_cache(&ws, &lock_hash, &cache, &runner).unwrap();
		assert_eq!(runner.calls.borrow().len(), 1);
		assert!(entry.vendor_dir.is_dir());
		let cfg = fs::read_to_string(entry.config_dir.join("config.toml")).unwrap();
		assert!(cfg.contains("directory = \"/vendor\""));

		// Hit: zero subprocess invocations.
		let runner_hit = MockRunner::new(vec![]);
		let entry_hit = prepare_vendor_cache(&ws, &lock_hash, &cache, &runner_hit).unwrap();
		assert_eq!(entry_hit, entry);
		assert!(runner_hit.calls.borrow().is_empty());

		// Vendor failure returns VendorFailed.
		let runner_fail = MockRunner::new(vec![MockRunner::fail_out("lockfile out of date")]);
		assert!(matches!(
			prepare_vendor_cache(&ws, &"d".repeat(64), &cache, &runner_fail),
			Err(NativeVerifyBuildError::VendorFailed { .. })
		));
	}

	#[test]
	fn build_native_from_snapshot_produces_valid_v2_record_and_publishes_atomically() {
		let temp = tempfile::tempdir().unwrap();
		let proj_dir = temp.path().join("proj");
		fs::create_dir_all(proj_dir.join("src")).unwrap();
		fs::write(
			proj_dir.join("Cargo.toml"),
			"[package]\nname = \"demo_prog\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
			 [lib]\ncrate-type = [\"cdylib\", \"lib\"]\n",
		)
		.unwrap();
		fs::write(proj_dir.join("src/lib.rs"), "// demo\n").unwrap();
		let mut project = Project::discover(&proj_dir).unwrap();
		project.target_dir = temp.path().join("target");
		project.idl_dir = temp.path().join("target/idl");

		let snap_temp = tempfile::tempdir().unwrap();
		let snap_root = snap_temp.path().join("source");
		fs::create_dir_all(snap_root.join("src")).unwrap();
		fs::write(
			snap_root.join("Cargo.toml"),
			"[package]\nname = \"demo_prog\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
		)
		.unwrap();
		fs::write(snap_root.join("Cargo.lock"), "version = 4\n").unwrap();
		fs::write(snap_root.join("src/lib.rs"), "// demo\n").unwrap();

		let snapshot = StagedProjectSnapshot {
			snapshot_dir: snap_temp,
			snapshot_root: snap_root,
			workspace_relative: PathBuf::new(),
			program_relative: PathBuf::new(),
			repository: Some("https://github.com/pina-rs/pina".to_owned()),
			revision: "a".repeat(40),
			diagnostics: vec!["remote-revision-reachability-not-checked"],
		};

		let mut runner = MockRunner::new(vec![
			// 1. docker --version
			MockRunner::ok_out("Docker version 29.0"),
			// 2. docker image inspect (prebuilt local cache hit)
			MockRunner::ok_out("ghcr.io/pina-rs/sbf-builder@sha256:123456\n"),
			// 3. cargo vendor --locked
			MockRunner::ok_out("[source.vendored-sources]\ndirectory = \"/tmp/vendor\"\n"),
			// 4. docker run compile
			MockRunner::ok_out(""),
		]);
		runner.on_inherit = Some(Box::new(|args: &[OsString]| {
			// Find the `/target:rw` bind mount and write a deterministic dummy `.so`.
			for arg in args {
				let s = arg.to_string_lossy();
				if let Some(host_target) = s.strip_suffix(":/target:rw") {
					let deploy = Path::new(host_target).join("deploy");
					fs::create_dir_all(&deploy).unwrap();
					fs::write(deploy.join("demo_prog.so"), b"\x7fELFdemo-sbf\0\0").unwrap();
				}
			}
		}));

		let cache_root = temp.path().join("vendor-cache");
		let built = build_native_from_snapshot(
			&project,
			snapshot,
			&VerifyConfig::default(),
			&["bpf-entrypoint".to_owned()],
			false,
			&NativeVerifyBuildOptions::default(),
			&cache_root,
			None,
			&runner,
		)
		.unwrap();

		assert_eq!(built.record.schema_version, "2.0.0");
		assert_eq!(built.record.statement_type, IN_TOTO_STATEMENT_TYPE);
		assert_eq!(built.record.predicate_type, PINA_SBF_PREDICATE_TYPE);
		assert!(built.record.build.default_features);
		assert_eq!(built.record.subject.len(), 1);
		assert_eq!(built.record.subject[0].name, "demo_prog.so");
		assert_eq!(
			built.record.subject[0].digest.sha256,
			built.record.executable_hash
		);
		assert!(built.record.source.source_tree_sha256.is_some());
		assert!(
			built
				.record
				.diagnostics
				.contains(&"build-time-audit-unavailable".to_owned())
		);
		assert!(!built.record.reproduce.as_ref().unwrap().requires_pina);

		let cache_entry = cache_root.join(&built.record.build.cargo_lock_sha256);
		assert_eq!(
			fs::read_to_string(cache_entry.join(".complete")).unwrap(),
			built.record.build.cargo_lock_sha256
		);
		assert!(
			fs::read_to_string(cache_entry.join("config/config.toml"))
				.unwrap()
				.contains("directory = \"/vendor\"")
		);

		let val = serde_json::to_value(&built.record).unwrap();
		validate_json_schema_header(VerifySchemaKind::BuildRecord, &val).unwrap();

		// Publish atomically and verify the `.json` + `.so` pair round-trips through `read_record`.
		let manifest_path = publish_v2_record(&built, &project.target_dir).unwrap();
		assert!(manifest_path.is_file());
		assert!(manifest_path.with_extension("so").is_file());
		let reloaded = crate::verifiable::read_record(&manifest_path).unwrap();
		assert_eq!(reloaded.executable_hash(), built.record.executable_hash);
		assert_eq!(reloaded.schema_version(), "2.0.0");
	}

	#[test]
	fn locate_compiled_artifact_handles_both_drivers_and_missing_file() {
		let temp = tempfile::tempdir().unwrap();
		let catalog = builtin_toolchain_catalog();
		let sbf_tc = resolve_toolchain(&catalog, &VerifyConfig::default(), "").unwrap();
		assert!(matches!(
			locate_compiled_artifact(temp.path(), &sbf_tc, "demo"),
			Err(NativeVerifyBuildError::MissingArtifact { .. })
		));

		let linker_tc = resolve_toolchain(
			&catalog,
			&VerifyConfig {
				driver: Some("sbpf-linker".to_owned()),
				..VerifyConfig::default()
			},
			"",
		)
		.unwrap();
		let linker_so = temp.path().join("bpfel-unknown-none/release/libdemo.so");
		fs::create_dir_all(linker_so.parent().unwrap()).unwrap();
		fs::write(&linker_so, b"\x7fELF").unwrap();
		assert_eq!(
			locate_compiled_artifact(temp.path(), &linker_tc, "demo").unwrap(),
			linker_so
		);
	}

	#[test]
	fn covers_error_paths_cache_races_and_container_arg_boundaries() {
		let temp = tempfile::tempdir().unwrap();
		let proj_dir = temp.path().join("proj");
		fs::create_dir_all(proj_dir.join("src")).unwrap();
		fs::write(
			proj_dir.join("Cargo.toml"),
			"[package]\nname = \"demo_prog\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
		)
		.unwrap();
		fs::write(proj_dir.join("src/lib.rs"), "// demo\n").unwrap();
		let mut project = Project::discover(&proj_dir).unwrap();
		project.target_dir = temp.path().join("target");
		project.idl_dir = temp.path().join("target/idl");

		let make_snapshot = |with_manifest: bool| {
			let snap_temp = tempfile::tempdir().unwrap();
			let snap_root = snap_temp.path().join("source");
			fs::create_dir_all(snap_root.join("src")).unwrap();
			if with_manifest {
				fs::write(
					snap_root.join("Cargo.toml"),
					"[package]\nname = \"demo_prog\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
				)
				.unwrap();
			}
			fs::write(snap_root.join("Cargo.lock"), "version = 4\n").unwrap();
			fs::write(snap_root.join("src/lib.rs"), "// demo\n").unwrap();
			StagedProjectSnapshot {
				snapshot_dir: snap_temp,
				snapshot_root: snap_root,
				workspace_relative: PathBuf::new(),
				program_relative: PathBuf::new(),
				repository: Some("https://github.com/pina-rs/pina".to_owned()),
				revision: "a".repeat(40),
				diagnostics: vec![],
			}
		};

		// 1. resolve_vendor_cache_root fallback to target_dir when user_cache is None.
		assert_eq!(
			resolve_vendor_cache_root(None, Path::new("/t")),
			PathBuf::from("/t/pina/verify-vendor-cache")
		);
		assert_eq!(
			resolve_vendor_cache_root(Some(PathBuf::from("/u")), Path::new("/t")),
			PathBuf::from("/u")
		);

		// 2. Invalid feature selection fails before reading workspace.
		let empty_runner = MockRunner::new(vec![]);
		assert!(matches!(
			build_native_from_snapshot(
				&project,
				make_snapshot(true),
				&VerifyConfig::default(),
				&[],
				false,
				&NativeVerifyBuildOptions::default(),
				&temp.path().join("c1"),
				None,
				&empty_runner,
			),
			Err(NativeVerifyBuildError::Verify(
				VerifyBuildError::InvalidFeatureSelection
			))
		));

		// 3. Missing Cargo.toml in snapshot -> ReadManifest.
		assert!(matches!(
			build_native_from_snapshot(
				&project,
				make_snapshot(false),
				&VerifyConfig::default(),
				&["bpf-entrypoint".to_owned()],
				false,
				&NativeVerifyBuildOptions::default(),
				&temp.path().join("c2"),
				None,
				&empty_runner,
			),
			Err(NativeVerifyBuildError::ReadManifest { .. })
		));

		// 4. Container `run` IO error -> Exec; also test `build_time_audit: Some(...)`.
		let mut io_err_runner = MockRunner::new(vec![
			MockRunner::ok_out("Docker 29"),
			MockRunner::ok_out("ghcr.io/pina-rs/sbf-builder@sha256:1234\n"),
			MockRunner::ok_out(""),
			Err(std::io::Error::new(
				std::io::ErrorKind::PermissionDenied,
				"cannot spawn",
			)),
		]);
		io_err_runner.audit = Some(BuildTimeAuditReport {
			schema: crate::verify_schema::BUILD_AUDIT_SCHEMA_URI.to_owned(),
			schema_version: crate::verify_schema::BUILD_AUDIT_SCHEMA_VERSION.to_owned(),
			package_name: "demo_prog".to_owned(),
			cargo_lock_sha256: Some("a".repeat(64)),
			total_packages: 1,
			risk_level: crate::verify_audit::BuildAuditRiskLevel::Clean,
			build_scripts: vec![],
			proc_macros: vec![],
			build_dependencies: vec![],
			non_registry_dependencies: vec![],
			patches: vec![],
			findings: vec![],
		});
		assert!(matches!(
			build_native_from_snapshot(
				&project,
				make_snapshot(true),
				&VerifyConfig::default(),
				&["bpf-entrypoint".to_owned()],
				false,
				&NativeVerifyBuildOptions::default(),
				&temp.path().join("c3"),
				None,
				&io_err_runner,
			),
			Err(NativeVerifyBuildError::Exec { .. })
		));

		// 5. Present build_time_audit omits "build-time-audit-unavailable" diagnostic,
		//    and publish_v2_record fails cleanly when target_dir is blocked by a file.
		let mut audited_runner = MockRunner::new(vec![
			MockRunner::ok_out("Docker 29"),
			MockRunner::ok_out("ghcr.io/pina-rs/sbf-builder@sha256:1234\n"),
			MockRunner::ok_out(""),
			MockRunner::ok_out(""),
		]);
		audited_runner.audit = io_err_runner.audit.clone();
		audited_runner.on_inherit = Some(Box::new(|args: &[OsString]| {
			for arg in args {
				if let Some(host_target) = arg.to_string_lossy().strip_suffix(":/target:rw") {
					let deploy = Path::new(host_target).join("deploy");
					fs::create_dir_all(&deploy).unwrap();
					fs::write(deploy.join("demo_prog.so"), b"\x7fELFaudited").unwrap();
				}
			}
		}));
		let built = build_native_from_snapshot(
			&project,
			make_snapshot(true),
			&VerifyConfig::default(),
			&["bpf-entrypoint".to_owned()],
			false,
			&NativeVerifyBuildOptions::default(),
			&temp.path().join("c4"),
			None,
			&audited_runner,
		)
		.unwrap();
		assert!(built.record.diagnostics.is_empty());
		assert!(built.record.build_time_audit.is_some());

		let blocking_target = temp.path().join("not-a-dir");
		fs::write(&blocking_target, b"file").unwrap();
		assert!(matches!(
			publish_v2_record(&built, &blocking_target),
			Err(VerifyBuildError::PublishRecord { .. })
		));

		// 5b. Live LLVM stack-frame overflow diagnostic during container compile
		//     must fail with BuildError::StackFrameOverflow unless allowed.
		let overflow_runner = MockRunner::new(vec![
			MockRunner::ok_out("Docker 29"),
			MockRunner::ok_out("ghcr.io/pina-rs/sbf-builder@sha256:1234\n"),
			Ok(RunnerOutput {
				success: true,
				status: "exit status: 0".to_owned(),
				stdout: Vec::new(),
				stderr: Vec::new(),
				stack_overflows: vec![crate::build::StackOverflowRecord {
					function: Some("entrypoint".to_owned()),
					estimated_bytes: Some(5184),
					limit_bytes: Some(4096),
				}],
			}),
		]);
		assert!(matches!(
			build_native_from_snapshot(
				&project,
				make_snapshot(true),
				&VerifyConfig::default(),
				&["bpf-entrypoint".to_owned()],
				false,
				&NativeVerifyBuildOptions::default(),
				&temp.path().join("c4"),
				None,
				&overflow_runner,
			),
			Err(NativeVerifyBuildError::Build(
				crate::build::BuildError::StackFrameOverflow { limit: 4096, .. }
			))
		));

		// 6. Local builder `docker build` spawn IO error -> Exec.
		let catalog = builtin_toolchain_catalog();
		let tc = resolve_toolchain(&catalog, &VerifyConfig::default(), "").unwrap();
		let build_io_runner = MockRunner::new(vec![
			MockRunner::fail_out("missing"),
			Err(std::io::Error::new(
				std::io::ErrorKind::NotFound,
				"no docker",
			)),
		]);
		assert!(matches!(
			ensure_builder_image(
				OsStr::new("docker"),
				&tc,
				true,
				temp.path(),
				&build_io_runner
			),
			Err(NativeVerifyBuildError::Exec { .. })
		));

		// 7. Vendor cache IO failures: blocked cache_root, vendor spawn IO error,
		//    and rename collision onto an incomplete existing directory.
		let ws = temp.path().join("vws");
		fs::create_dir_all(&ws).unwrap();
		fs::write(ws.join("Cargo.toml"), "[workspace]\n").unwrap();
		assert!(matches!(
			prepare_vendor_cache(&ws, &"1".repeat(64), &blocking_target, &empty_runner),
			Err(NativeVerifyBuildError::CacheIo { .. })
		));

		let vendor_exec_runner = MockRunner::new(vec![Err(std::io::Error::new(
			std::io::ErrorKind::NotFound,
			"no cargo",
		))]);
		assert!(matches!(
			prepare_vendor_cache(
				&ws,
				&"2".repeat(64),
				&temp.path().join("vc1"),
				&vendor_exec_runner
			),
			Err(NativeVerifyBuildError::Exec { .. })
		));

		// Rename collision against a non-empty incomplete directory fails with CacheIo.
		let vc_race = temp.path().join("vc-race");
		let incomplete_entry = vc_race.join("3".repeat(64));
		fs::create_dir_all(incomplete_entry.join("leftover")).unwrap();
		let race_runner = MockRunner::new(vec![MockRunner::ok_out("")]);
		assert!(matches!(
			prepare_vendor_cache(&ws, &"3".repeat(64), &vc_race, &race_runner),
			Err(NativeVerifyBuildError::CacheIo { .. })
		));

		// 8. Container compile args with empty features, default features enabled,
		//    and platform_tools_version = None, plus root UID user spec check.
		let mut tc_no_tools = tc;
		tc_no_tools.platform_tools_version = None;
		let sbf_empty = build_container_compile_args(&ContainerCompileSpec {
			snapshot_root: Path::new("/s"),
			workspace_relative: Path::new(""),
			program_relative: Path::new(""),
			vendor_dir: Path::new("/v"),
			vendor_config_dir: Path::new("/vc"),
			target_out: Path::new("/t"),
			image_ref: "img:1",
			toolchain: &tc_no_tools,
			features: &[],
			no_default_features: false,
			user_spec: None,
			compact: false,
		});
		assert!(!sbf_empty.contains(&OsString::from("--tools-version")));
		assert!(!sbf_empty.contains(&OsString::from("--features")));
		assert!(!sbf_empty.contains(&OsString::from("--no-default-features")));

		let sbf_compact = build_container_compile_args(&ContainerCompileSpec {
			snapshot_root: Path::new("/s"),
			workspace_relative: Path::new(""),
			program_relative: Path::new(""),
			vendor_dir: Path::new("/v"),
			vendor_config_dir: Path::new("/vc"),
			target_out: Path::new("/t"),
			image_ref: "img:1",
			toolchain: &tc_no_tools,
			features: &[],
			no_default_features: false,
			user_spec: None,
			compact: true,
		});
		assert!(sbf_compact.contains(&OsString::from(format!(
			"RUSTFLAGS={}",
			crate::build::COMPACT_RUSTFLAGS
		))));
		assert!(sbf_compact.contains(&OsString::from("CARGO_PROFILE_RELEASE_PANIC=abort")));

		let linker_tc = resolve_toolchain(
			&catalog,
			&VerifyConfig {
				driver: Some("sbpf-linker".to_owned()),
				..VerifyConfig::default()
			},
			"",
		)
		.unwrap();
		let linker_empty = build_container_compile_args(&ContainerCompileSpec {
			snapshot_root: Path::new("/s"),
			workspace_relative: Path::new(""),
			program_relative: Path::new(""),
			vendor_dir: Path::new("/v"),
			vendor_config_dir: Path::new("/vc"),
			target_out: Path::new("/t"),
			image_ref: "img:2",
			toolchain: &linker_tc,
			features: &[],
			no_default_features: false,
			user_spec: None,
			compact: false,
		});
		assert!(!linker_empty.contains(&OsString::from("--features")));
		assert!(!linker_empty.contains(&OsString::from("--no-default-features")));

		let linker_compact = build_container_compile_args(&ContainerCompileSpec {
			snapshot_root: Path::new("/s"),
			workspace_relative: Path::new(""),
			program_relative: Path::new(""),
			vendor_dir: Path::new("/v"),
			vendor_config_dir: Path::new("/vc"),
			target_out: Path::new("/t"),
			image_ref: "img:2",
			toolchain: &linker_tc,
			features: &[],
			no_default_features: false,
			user_spec: None,
			compact: true,
		});
		assert!(linker_compact.contains(&OsString::from(format!(
			"RUSTFLAGS={REMAP_RUSTFLAGS} {}",
			crate::build::COMPACT_RUSTFLAGS
		))));

		let compact_repro = build_reproduce_instructions(
			&BuildRecordSource {
				repository: None,
				revision: None,
				source_tree_sha256: None,
				dirty: false,
			},
			&BuildRecordInputs {
				mount_path: ".".to_owned(),
				workspace_path: ".".to_owned(),
				program_path: ".".to_owned(),
				library_name: "demo".to_owned(),
				features: vec!["bpf-entrypoint".to_owned()],
				default_features: true,
				cargo_lock_sha256: "0".repeat(64),
				compact: true,
			},
			&tc_no_tools,
			"img:1",
		);
		assert!(compact_repro.steps.iter().any(|step| {
			step.contains("CARGO_PROFILE_RELEASE_PANIC=abort")
				&& step.contains(crate::build::COMPACT_RUSTFLAGS)
		}));

		#[cfg(unix)]
		{
			use std::os::unix::fs::MetadataExt as _;
			use std::os::unix::fs::PermissionsExt as _;

			assert_eq!(container_user_spec_for_ids(0, 0), None);
			assert_eq!(
				container_user_spec_for_ids(1001, 1001),
				Some("1001:1001".to_owned())
			);
			let (_target_temp, target_out) = prepare_target_out_dir().unwrap();
			let meta = fs::metadata(&target_out).unwrap();
			assert_eq!(meta.permissions().mode() & 0o777, 0o777);
			assert_eq!(
				container_user_spec(&target_out),
				container_user_spec_for_ids(meta.uid(), meta.gid())
			);
		}

		// Direct coverage for vendor cache env resolution, rewrite edge case, stderr summary,
		// and SystemBuilderRunner::audit_snapshot.
		assert!(verify_vendor_cache_root().is_some_and(|path| !path.as_os_str().is_empty()));
		assert_eq!(
			rewrite_vendor_config("directory_without_equals\n"),
			"directory_without_equals\n"
		);
		assert_eq!(stderr_summary(b""), "see container output above");
		assert_eq!(stderr_summary(b"  boom \n"), "boom");
		let sys_runner = SystemBuilderRunner {
			quiet_stdout: false,
		};
		let sys_audit = sys_runner.audit_snapshot(&proj_dir);
		assert_eq!(
			sys_audit
				.as_ref()
				.map(|report| report.package_name.as_str()),
			Some("demo_prog")
		);
		#[cfg(windows)]
		let (probe_prog, probe_args) = (
			OsStr::new("cmd"),
			vec![OsString::from("/C"), OsString::from("exit /b 0")],
		);
		#[cfg(not(windows))]
		let (probe_prog, probe_args): (&OsStr, Vec<OsString>) = (OsStr::new("true"), Vec::new());
		assert!(
			sys_runner
				.inherit(probe_prog, &probe_args, &proj_dir)
				.expect("inherit normal stdout")
				.success
		);
		assert!(
			(SystemBuilderRunner { quiet_stdout: true })
				.inherit(probe_prog, &probe_args, &proj_dir)
				.expect("inherit quiet stdout")
				.success
		);

		// 9. Source-tree file read error, dockerfile context error, and vendor staging write error.
		let missing_entry = temp.path().join("vanished.rs");
		assert!(matches!(
			hash_source_tree_entries(&[("src/vanished.rs".to_owned(), missing_entry)]),
			Err(NativeVerifyBuildError::SourceTreeHash { .. })
		));
		assert!(matches!(
			prepare_dockerfile_context_in(Some(&blocking_target), "FROM scratch\n"),
			Err(NativeVerifyBuildError::Verify(
				VerifyBuildError::CreateSnapshot { .. }
			))
		));
		let missing_staging = temp.path().join("no-such-staging");
		assert!(matches!(
			write_vendor_staging(&missing_staging, &missing_staging, "", "0"),
			Err(NativeVerifyBuildError::CacheIo { .. })
		));

		// 10. Vendor cache completeness matrix + concurrent cache-populate rename recovery.
		let partial = temp.path().join("partial-cache");
		fs::create_dir_all(&partial).unwrap();
		assert!(!is_complete_vendor_cache(&partial));
		fs::write(partial.join(".complete"), b"x").unwrap();
		assert!(!is_complete_vendor_cache(&partial));
		fs::create_dir_all(partial.join("vendor")).unwrap();
		assert!(!is_complete_vendor_cache(&partial));
		fs::create_dir_all(partial.join("config")).unwrap();
		fs::write(partial.join("config/config.toml"), b"").unwrap();
		assert!(is_complete_vendor_cache(&partial));

		let vc_concurrent = temp.path().join("vc-concurrent");
		let concurrent_key = "4".repeat(64);
		let concurrent_entry = vc_concurrent.join(&concurrent_key);
		let mut concurrent_runner = MockRunner::new(vec![MockRunner::ok_out("")]);
		let entry_for_cb = concurrent_entry.clone();
		let key_for_cb = concurrent_key.clone();
		concurrent_runner.on_capture = Some(Box::new(move |_| {
			fs::create_dir_all(entry_for_cb.join("vendor")).unwrap();
			fs::create_dir_all(entry_for_cb.join("config")).unwrap();
			fs::write(
				entry_for_cb.join("config/config.toml"),
				b"[source.vendored-sources]\ndirectory = \"/vendor\"\n",
			)
			.unwrap();
			fs::write(entry_for_cb.join(".complete"), key_for_cb.as_bytes()).unwrap();
		}));
		let recovered =
			prepare_vendor_cache(&ws, &concurrent_key, &vc_concurrent, &concurrent_runner).unwrap();
		assert_eq!(recovered.vendor_dir, concurrent_entry.join("vendor"));
		assert_eq!(recovered.config_dir, concurrent_entry.join("config"));
	}

	#[test]
	fn parse_v2_record_from_value_round_trips_and_validates() {
		let record = VerifiedBuildRecordV2 {
			schema: "https://pina.rs/schemas/build-record.v2.schema.json".to_owned(),
			schema_version: "2.0.0".to_owned(),
			statement_type: IN_TOTO_STATEMENT_TYPE.to_owned(),
			subject: vec![InTotoSubject {
				name: "demo.so".to_owned(),
				digest: InTotoDigest {
					sha256: "a".repeat(64),
				},
			}],
			predicate_type: PINA_SBF_PREDICATE_TYPE.to_owned(),
			predicate: SbfProvenancePredicate {
				build_type: "https://pina.rs/build/solana-sbf/v1".to_owned(),
				builder_id: "pina".to_owned(),
				builder_image: "img@sha256:0".to_owned(),
				container_runtime: "docker".to_owned(),
				platform: "linux/amd64".to_owned(),
				network: "none".to_owned(),
				read_only_rootfs: true,
				cap_drop_all: true,
				no_new_privileges: true,
				source_date_epoch: "1700000000".to_owned(),
			},
			package_name: "demo".to_owned(),
			library_name: "demo".to_owned(),
			executable_hash: "a".repeat(64),
			build: BuildRecordInputs {
				mount_path: ".".to_owned(),
				workspace_path: ".".to_owned(),
				program_path: ".".to_owned(),
				library_name: "demo".to_owned(),
				features: vec!["bpf-entrypoint".to_owned()],
				default_features: true,
				cargo_lock_sha256: "b".repeat(64),
				compact: false,
			},
			source: BuildRecordSource {
				repository: Some("https://example.com/repo".to_owned()),
				revision: Some("0".repeat(40)),
				source_tree_sha256: Some("c".repeat(64)),
				dirty: false,
			},
			toolchain: BuildRecordToolchain {
				driver: "agave".to_owned(),
				driver_version: Some("2.0.0".to_owned()),
				agave_version: Some("2.0.0".to_owned()),
				platform_tools_version: Some("1.43".to_owned()),
				platform_tools_sha256: None,
				sbpf_arch: "v3".to_owned(),
				rust_version: Some("1.89.0".to_owned()),
				builder_image: Some("img".to_owned()),
			},
			build_time_audit: None,
			reproduce: Some(ReproduceInstructions {
				requires_pina: false,
				steps: vec!["cargo build-sbf".to_owned()],
			}),
			diagnostics: vec!["ok".to_owned()],
		};
		let val = serde_json::to_value(&record).unwrap();
		assert!(val["build"].get("compact").is_none());
		assert_eq!(parse_v2_record_from_value(&val).unwrap(), record);

		// Compact=true is serialized explicitly and round-trips through manual parsing.
		let mut compact_record = record.clone();
		compact_record.build.compact = true;
		let compact_val = serde_json::to_value(&compact_record).unwrap();
		assert_eq!(compact_val["build"]["compact"], serde_json::json!(true));
		assert_eq!(
			parse_v2_record_from_value(&compact_val).unwrap(),
			compact_record
		);

		// Error cases for every helper branch.
		assert!(parse_v2_record_from_value(&serde_json::json!(123)).is_err());
		let mut bad = val.clone();
		bad["build"]["compact"] = serde_json::json!("yes");
		assert!(parse_v2_record_from_value(&bad).is_err());
		let mut bad = val.clone();
		bad["subject"] = serde_json::json!([123]);
		assert!(parse_v2_record_from_value(&bad).is_err());
		let mut bad = val.clone();
		bad["predicate"] = serde_json::json!(123);
		assert!(parse_v2_record_from_value(&bad).is_err());
		let mut bad = val.clone();
		bad["diagnostics"] = serde_json::json!([123]);
		assert!(parse_v2_record_from_value(&bad).is_err());
		let mut bad = val.clone();
		bad["diagnostics"] = serde_json::json!("not-array");
		assert!(parse_v2_record_from_value(&bad).is_err());
		let mut bad = val.clone();
		bad["source"]["repository"] = serde_json::json!(99);
		assert!(parse_v2_record_from_value(&bad).is_err());
		let mut bad = val.clone();
		bad["source"]["dirty"] = serde_json::json!("nope");
		assert!(parse_v2_record_from_value(&bad).is_err());
		let mut bad = val.clone();
		bad["reproduce"] = serde_json::json!("not-object");
		assert!(parse_v2_record_from_value(&bad).is_err());
		let mut bad = val.clone();
		bad["packageName"] = serde_json::json!(123);
		assert!(parse_v2_record_from_value(&bad).is_err());
		let mut bad = val.clone();
		bad["buildTimeAudit"] = serde_json::json!("not-object");
		assert!(parse_v2_record_from_value(&bad).is_err());
		let mut no_reproduce = val;
		no_reproduce["reproduce"] = serde_json::Value::Null;
		assert!(
			parse_v2_record_from_value(&no_reproduce)
				.unwrap()
				.reproduce
				.is_none()
		);
	}
}
