//! Project-aware SBF and IDL build workflow.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::ffi::OsString;
use std::fs::File;
use std::fs::OpenOptions;
use std::io::BufRead;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;

use atomic_write_file::AtomicWriteFile;

use crate::compute_units::MeasurementUse;
use crate::error::IdlError;
use crate::generate_idl;
use crate::generate_idl_with;
use crate::project::Project;
use crate::project::ProjectError;
pub use crate::verifiable::VerifiedBuildRecord;
use crate::verifiable::VerifyBuildError;
pub use crate::verifiable::VerifyBuildOptions;

/// Empirically SBF-proven LLVM and linker flags applied by [`SizeProfile::Compact`].
///
/// Always paired with `opt-level = 3` (never `"s"` or `"z"`, which regress SBF
/// binary size on LLVM's SBF backend).
pub const COMPACT_RUSTFLAGS: &str = "-C passes=mergefunc -C passes=iroutliner \
	-C llvm-args=--inline-threshold=50 -C llvm-args=--inlinehint-threshold=50 \
	-C llvm-args=--unroll-threshold=0 -C link-arg=--icf=all";

/// Outputs produced by [`build_project`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildOutput {
	pub package_name: String,
	pub sbf_artifact: PathBuf,
	pub idl: PathBuf,
}

/// Structured inputs for a project SBF build.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildOptions {
	pub project_dir: PathBuf,
	pub features: Vec<String>,
	pub no_default_features: bool,
	/// Release profile overrides applied to the SBF build.
	pub size_profile: SizeProfile,
	/// Explicitly disable fat LTO independently of [`SizeProfile`].
	pub no_lto: bool,
	/// Explicitly keep arithmetic overflow checks enabled independently of [`SizeProfile`].
	pub overflow_checks: bool,
	/// Append `<pina_dep>/outlined-spines` to Cargo features when the crate depends on `pina`.
	pub outlined_spines: bool,
	/// Maximum allowed per-function SBF stack frame size in bytes (default: 4096).
	pub stack_limit: u64,
	/// Warn instead of failing when a function exceeds `stack_limit`.
	pub allow_stack_overflow: bool,
}

impl BuildOptions {
	/// Default build options targeting `project_dir`.
	#[must_use]
	pub fn for_project(project_dir: impl Into<PathBuf>) -> Self {
		Self {
			project_dir: project_dir.into(),
			..Self::default()
		}
	}

	/// Resolve default build options from `project`'s `[build]` table in `pina.toml`.
	///
	/// # Errors
	///
	/// Returns [`ProjectError`] when `pina.toml` cannot be read or parsed.
	pub fn from_project(project: &Project) -> Result<Self, ProjectError> {
		let cfg = project.build_config()?;
		Ok(Self::from_config(project.program_dir.clone(), &cfg))
	}

	/// Resolve default build options from `start`'s `[build]` table in
	/// `pina.toml`, falling back to defaults when `pina.toml` is absent.
	#[must_use]
	pub fn from_project_path(start: impl Into<PathBuf>) -> Self {
		let project_dir = start.into();
		let cfg = crate::project::build_config_at(&project_dir).unwrap_or_default();
		Self::from_config(project_dir, &cfg)
	}

	fn from_config(project_dir: PathBuf, cfg: &crate::project::BuildConfig) -> Self {
		let size_profile = match cfg.profile.as_deref() {
			Some("compact") => SizeProfile::Compact,
			Some("none") => SizeProfile::None,
			_ => SizeProfile::Production,
		};
		Self {
			project_dir,
			features: Vec::new(),
			no_default_features: false,
			size_profile,
			no_lto: false,
			overflow_checks: false,
			outlined_spines: cfg.outlined_spines,
			stack_limit: cfg
				.max_stack_bytes
				.unwrap_or(pina_profile::DEFAULT_SBF_STACK_LIMIT),
			allow_stack_overflow: false,
		}
	}

	/// Whether fat LTO should be requested after applying explicit switches.
	#[must_use]
	pub(crate) const fn requests_lto(&self) -> bool {
		self.size_profile.requests_lto() && !self.no_lto
	}

	/// Whether LTO should be explicitly disabled after applying explicit switches.
	#[must_use]
	pub(crate) const fn forbids_lto(&self) -> bool {
		self.size_profile.forbids_lto() || self.no_lto
	}

	/// Whether arithmetic overflow checks should remain enabled.
	#[must_use]
	pub(crate) const fn keeps_overflow_checks(&self) -> bool {
		self.size_profile.keeps_overflow_checks() || self.overflow_checks
	}
}

impl Default for BuildOptions {
	fn default() -> Self {
		Self {
			project_dir: PathBuf::new(),
			features: Vec::new(),
			no_default_features: false,
			size_profile: SizeProfile::default(),
			no_lto: false,
			overflow_checks: false,
			outlined_spines: false,
			stack_limit: pina_profile::DEFAULT_SBF_STACK_LIMIT,
			allow_stack_overflow: false,
		}
	}
}

/// Release profile applied to a deployed program build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SizeProfile {
	/// Fat LTO, `codegen-units = 1`, `opt-level = 3`, and overflow checks off.
	///
	/// Overflow checks are disabled because the flag lets arithmetic overflow
	/// wrap instead of panicking; use [`Self::ProductionWithOverflowChecks`]
	/// when a program must fail loudly.
	#[default]
	Production,
	/// The production profile, keeping arithmetic overflow checks enabled.
	ProductionWithOverflowChecks,
	/// The production profile with LTO explicitly disabled.
	///
	/// LTO is turned off as a positive override rather than by leaving the
	/// setting alone, so a manifest that declares `lto = "fat"` (which
	/// `pina init` generates) is still overridden.
	ProductionWithoutLto,
	/// Compact SBF size profile: `opt-level = 3`, fat LTO, `codegen-units = 1`,
	/// `panic = "abort"`, and [`COMPACT_RUSTFLAGS`].
	Compact,
	/// Leave the program's own release profile untouched.
	None,
}

impl SizeProfile {
	/// Whether fat LTO should be requested for this profile.
	#[must_use]
	pub const fn requests_lto(self) -> bool {
		matches!(
			self,
			Self::Production | Self::ProductionWithOverflowChecks | Self::Compact
		)
	}

	/// Whether the profile disables LTO over a manifest that enables it.
	const fn forbids_lto(self) -> bool {
		matches!(self, Self::ProductionWithoutLto)
	}

	/// Whether the profile wants overflow checks left enabled.
	const fn keeps_overflow_checks(self) -> bool {
		matches!(self, Self::ProductionWithOverflowChecks)
	}

	/// Whether the profile applies compact SBF LLVM/linker flags.
	#[must_use]
	pub const fn is_compact(self) -> bool {
		matches!(self, Self::Compact)
	}

	/// Whether this profile writes any release overrides at all.
	const fn applies_overrides(self) -> bool {
		!matches!(self, Self::None)
	}
}

/// Outputs produced by a deterministic Solana Verify build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedBuildOutput {
	pub build: BuildOutput,
	pub verifiable_artifact: PathBuf,
	pub verification_manifest: PathBuf,
}

/// Errors produced by the project build workflow.
#[derive(Debug, thiserror::Error)]
pub enum BuildError {
	#[error(transparent)]
	Project(#[from] ProjectError),

	#[error(transparent)]
	Verify(#[from] VerifyBuildError),

	#[error(transparent)]
	Migration(#[from] crate::migrations::MigrationError),

	#[error("Failed to run `{command}`: {source}")]
	RunCargo {
		command: String,
		source: std::io::Error,
	},

	#[error("`{command}` failed ({status})")]
	CargoFailed { command: String, status: String },

	#[error(
		"SBF stack frame limit ({limit} bytes) exceeded: {summary}.\n\
		 Remediation:\n  \
		 - Use `#[discriminator(entrypoint, dispatch = \"table\")]` or `#[inline(never)]` on \
		 large handlers\n  \
		 - Enable `pina/outlined-spines` (`pina build --outlined-spines` or `[build] \
		 outlined-spines = true`)\n  \
		 - Inspect per-function stack usage with `pina profile <program.so>`\n  \
		 - Override temporarily with `--allow-stack-overflow` or `--stack-limit <BYTES>`"
	)]
	StackFrameOverflow { summary: String, limit: u64 },

	#[error(
		"`sbpf-linker` is required for the upstream build but could not be run: {source}. \
	         Install it with `cargo binstall sbpf-linker` (or run `install:all` in this \
	         repository), keep it on PATH, and read docs/sbpf-linker-evaluation.md for the \
	         measured caveats of the experimental upstream toolchain"
	)]
	MissingSbpfLinker { source: std::io::Error },

	#[error("IDL generation failed for `{package}`: {source}")]
	GenerateIdl { package: String, source: IdlError },

	#[error("Failed to serialize the `{package}` IDL: {source}")]
	SerializeIdl {
		package: String,
		source: serde_json::Error,
	},

	#[error("Failed to create IDL directory {path}: {source}")]
	CreateIdlDir {
		path: PathBuf,
		source: std::io::Error,
	},

	#[error("Failed to write IDL to {path}: {source}")]
	WriteIdl {
		path: PathBuf,
		source: std::io::Error,
	},

	#[error("Cargo completed successfully but the compiler SBF artifact was not created: {path}")]
	MissingArtifact { path: PathBuf },

	#[error("Failed to create artifact directory {path}: {source}")]
	CreateArtifactDir {
		path: PathBuf,
		source: std::io::Error,
	},

	#[error("Failed to stage artifact from {source_path}: {source}")]
	StageArtifact {
		source_path: PathBuf,
		source: std::io::Error,
	},

	#[error("Failed to publish artifact to {path}: {source}")]
	PublishArtifact {
		path: PathBuf,
		source: std::io::Error,
	},

	#[error("Failed to restore {path} after artifact publication failed ({publish}): {rollback}")]
	RollbackIdl {
		path: PathBuf,
		publish: std::io::Error,
		rollback: std::io::Error,
	},

	#[error("Failed to read existing IDL at {path} before publication: {source}")]
	ReadPreviousIdl {
		path: PathBuf,
		source: std::io::Error,
	},

	#[error("Failed to lock build outputs using {path}: {source}")]
	LockPublication {
		path: PathBuf,
		source: std::io::Error,
	},
}

/// Build the discovered program for SBF and write its Codama IDL.
///
/// The standard `CARGO` environment variable can select a Cargo-compatible
/// executable. This keeps the workflow compatible with Rust toolchain wrappers
/// and deterministic test harnesses.
///
/// # Errors
///
/// Returns an error when discovery, the SBF build, IDL extraction, or writing
/// the generated IDL fails.
pub fn build_project(start: &Path) -> Result<BuildOutput, BuildError> {
	build_project_with_options(&default_build_options(start))
}

/// The options `pina build` uses without flags.
fn default_build_options(start: &Path) -> BuildOptions {
	BuildOptions::from_project_path(start)
}

/// Build a project with explicit Cargo feature selection.
///
/// `bpf-entrypoint` is always enabled and deduplicated from caller-provided
/// features.
///
/// # Errors
///
/// Returns the same discovery, Cargo, extraction, and publication errors as
/// [`build_project`].
pub fn build_project_with_options(options: &BuildOptions) -> Result<BuildOutput, BuildError> {
	build_with_measurements(options, MeasurementUse::Lenient, false)
}

/// Build a project with explicit options, optionally sending compiler stdout
/// live to stderr so JSON-producing callers keep stdout machine-readable.
pub(crate) fn build_project_with_options_and_quiet_stdout(
	options: &BuildOptions,
	quiet_stdout: bool,
) -> Result<BuildOutput, BuildError> {
	build_with_measurements(options, MeasurementUse::Lenient, quiet_stdout)
}

/// Build a project for `pina test --record-compute-units`.
///
/// The IDL this build writes carries no compute unit budgets: the recording
/// replaces `compute-units.json`, so whatever the old file says, including
/// measurements of instructions the program no longer declares, must not stop
/// the run that fixes it.
pub(crate) fn build_project_for_recording(start: &Path) -> Result<BuildOutput, BuildError> {
	build_with_measurements(&default_build_options(start), MeasurementUse::Skip, false)
}

fn build_with_measurements(
	options: &BuildOptions,
	measurements: MeasurementUse,
	quiet_stdout: bool,
) -> Result<BuildOutput, BuildError> {
	let project = Project::discover(&options.project_dir)?;
	check_migrations_for_build(&project)?;
	// `sbpf-linker = true` under `[project]` in pina.toml (written by `pina
	// init --sbpf-linker`) routes every build to the upstream toolchain;
	// removing the key reverts to the cargo-build-sbf driver.
	if project.sbpf_linker {
		return build_project_upstream(&project, options);
	}
	if options.requests_lto() {
		warn_lto_unavailable(&project);
	}
	let compiler_artifact = compile_sbf(
		&project,
		options,
		&SbfCompilation {
			out_dir: &project.target_dir.join("sbf-build"),
			line_tables: false,
			quiet_stdout,
		},
	)?;

	let idl = generate_idl_with(
		&project.program_dir,
		Some(&project.library_name),
		measurements,
	)
	.map_err(|source| {
		BuildError::GenerateIdl {
			package: project.package_name.clone(),
			source,
		}
	})?;
	let json = crate::serialize_codama_root_pretty(&idl)
		.map_err(|source| serialize_idl_error(&project.package_name, source))?;

	std::fs::create_dir_all(&project.idl_dir).map_err(|source| {
		BuildError::CreateIdlDir {
			path: project.idl_dir.clone(),
			source,
		}
	})?;

	let deploy_dir = project.target_dir.join("deploy");
	std::fs::create_dir_all(&deploy_dir).map_err(|source| {
		BuildError::CreateArtifactDir {
			path: deploy_dir.clone(),
			source,
		}
	})?;
	let idl_path = project
		.idl_dir
		.join(format!("{}.json", project.library_name));
	let sbf_artifact = deploy_dir.join(format!("{}.so", project.library_name));
	let unstripped = unstripped_artifact(&project);
	check_artifact_stack_frames(
		&compiler_artifact,
		unstripped.as_deref(),
		options.stack_limit,
		options.allow_stack_overflow,
	)?;
	publish_outputs(
		&project.target_dir.join(".pina-build.lock"),
		&idl_path,
		json.as_bytes(),
		&compiler_artifact,
		&sbf_artifact,
	)?;
	warn_sbpf_v3_dynamic_syscalls(&sbf_artifact);

	Ok(BuildOutput {
		package_name: project.package_name.clone(),
		sbf_artifact,
		idl: idl_path,
	})
}

/// One SBF stack-frame overflow diagnostic parsed from LLVM compiler stderr.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StackOverflowRecord {
	pub(crate) function: Option<String>,
	pub(crate) estimated_bytes: Option<u64>,
	pub(crate) limit_bytes: Option<u64>,
}

/// Stateful line-by-line scanner for LLVM's silent SBF stack-frame overflow
/// diagnostic (which LLVM prints to stderr while still exiting with status 0).
#[derive(Debug, Default)]
pub(crate) struct StackOverflowScanner {
	records: Vec<StackOverflowRecord>,
}

impl StackOverflowScanner {
	/// Inspect a single line of compiler stderr.
	pub(crate) fn scan_line(&mut self, line: &str) {
		const OVERFLOW_MARKER: &str = "overflows the maximum allowed frame space";
		const ESTIMATED_MARKER: &str = "Estimated function frame size:";

		if let Some(marker_pos) = line.find(OVERFLOW_MARKER) {
			let prefix = &line[..marker_pos];
			let function = prefix
				.rfind("Function ")
				.map(|start| prefix[start + "Function ".len()..].trim().to_owned())
				.filter(|name| !name.is_empty());
			let limit_bytes = parse_u64_after(line, "maximum of ");
			let estimated_bytes = parse_u64_after(line, ESTIMATED_MARKER);
			self.records.push(StackOverflowRecord {
				function,
				estimated_bytes,
				limit_bytes,
			});
			return;
		}

		if let Some(estimated_bytes) = parse_u64_after(line, ESTIMATED_MARKER) {
			if let Some(last) = self
				.records
				.iter_mut()
				.rev()
				.find(|record| record.estimated_bytes.is_none())
			{
				last.estimated_bytes = Some(estimated_bytes);
			} else {
				self.records.push(StackOverflowRecord {
					function: None,
					estimated_bytes: Some(estimated_bytes),
					limit_bytes: None,
				});
			}
		}
	}

	/// Consume the scanner and return every detected overflow record.
	#[must_use]
	pub(crate) fn into_records(self) -> Vec<StackOverflowRecord> {
		self.records
	}
}

fn parse_u64_after(line: &str, marker: &str) -> Option<u64> {
	let start = line.find(marker)? + marker.len();
	let rest = line[start..].trim_start();
	let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
	digits.parse().ok()
}

/// Filter compiler overflow diagnostics against `stack_limit` and enforce the
/// selected stack budget unless `allow_stack_overflow` downgrades it to a
/// warning.
///
/// Diagnostics whose reported frame size is within `stack_limit` (for example
/// a 5,184-byte LLVM warning when `--stack-limit 8192` is configured) are
/// ignored. Diagnostics with an unknown frame size are conservatively treated
/// as exceeding `stack_limit`.
pub(crate) fn check_compiler_stack_overflows(
	records: &[StackOverflowRecord],
	stack_limit: u64,
	allow_stack_overflow: bool,
) -> Result<(), (String, u64)> {
	let exceeding: Vec<&StackOverflowRecord> = records
		.iter()
		.filter(|record| {
			record
				.estimated_bytes
				.is_none_or(|bytes| bytes > stack_limit)
		})
		.collect();
	if exceeding.is_empty() {
		return Ok(());
	}

	let summary = exceeding
		.iter()
		.map(|record| {
			let name = record.function.as_deref().unwrap_or("<unknown>");
			match record.estimated_bytes {
				Some(bytes) => format!("{name} ({bytes} bytes)"),
				None => name.to_owned(),
			}
		})
		.collect::<Vec<_>>()
		.join(", ");

	if allow_stack_overflow {
		eprintln!(
			"warning: LLVM reported SBF stack frame overflow ({summary}), allowed via \
			 `--allow-stack-overflow`"
		);
		return Ok(());
	}

	Err((summary, stack_limit))
}

/// Read byte lines from `reader`, forward the exact original bytes to `sink`,
/// and lossily decode each line for LLVM stack-overflow diagnostic scanning.
///
/// Propagates underlying I/O read errors instead of treating them as EOF so
/// non-UTF-8 output never truncates subsequent compiler diagnostics.
fn tee_and_scan_stderr<R: std::io::Read, W: Write>(
	reader: R,
	sink: &mut W,
) -> std::io::Result<Vec<StackOverflowRecord>> {
	let mut scanner = StackOverflowScanner::default();
	let mut reader = std::io::BufReader::new(reader);
	let mut line = Vec::new();
	while let Some(_read) = std::num::NonZeroUsize::new(reader.read_until(b'\n', &mut line)?) {
		let _ = sink.write_all(&line);
		let decoded = String::from_utf8_lossy(&line);
		scanner.scan_line(&decoded);
		line.clear();
	}
	Ok(scanner.into_records())
}

/// Spawn `command` with piped `stderr`, teeing every byte line live to the
/// parent process's `stderr` while scanning for LLVM's silent SBF
/// stack-overflow diagnostic.
pub(crate) fn spawn_and_tee_stderr(
	command: &mut Command,
) -> std::io::Result<(std::process::ExitStatus, Vec<StackOverflowRecord>)> {
	command.stderr(Stdio::piped());
	let mut child = command.spawn()?;
	let reader_handle = child
		.stderr
		.take()
		.map(|pipe| std::thread::spawn(move || tee_and_scan_stderr(pipe, &mut std::io::stderr())));

	let status = child.wait()?;
	let joined = reader_handle.and_then(|h| h.join().ok());
	let records = joined.transpose()?.unwrap_or_default();
	Ok((status, records))
}

/// Format near-limit stack warnings for functions using `>= 75%` of
/// `stack_limit` without exceeding it.
fn stack_frame_warnings(
	profile: &pina_profile::ProgramProfile,
	display_path: &Path,
	stack_limit: u64,
) -> Vec<String> {
	let warn_threshold = stack_limit.saturating_mul(3) / 4;
	if warn_threshold == 0 {
		return Vec::new();
	}
	profile
		.functions
		.iter()
		.filter(|func| func.stack_bytes >= warn_threshold && func.stack_bytes <= stack_limit)
		.map(|func| {
			format!(
				"warning: function `{}` uses {} bytes of stack ({}% of the {stack_limit}-byte SBF \
				 frame limit); run `pina profile {}` to inspect",
				func.name,
				func.stack_bytes,
				func.stack_bytes.saturating_mul(100) / stack_limit.max(1),
				display_path.display(),
			)
		})
		.collect()
}

/// Enforce the SBF stack-frame budget against an already-parsed program profile.
fn check_profile_stack_frames(
	profile: &pina_profile::ProgramProfile,
	display_path: &Path,
	stack_limit: u64,
	allow_stack_overflow: bool,
) -> Result<(), BuildError> {
	for warning in stack_frame_warnings(profile, display_path, stack_limit) {
		eprintln!("{warning}");
	}

	let overflows = pina_profile::check_stack_frames(profile, stack_limit);
	if overflows.is_empty() {
		return Ok(());
	}

	let summary = overflows
		.into_iter()
		.map(|func| format!("{} ({} bytes)", func.name, func.stack_bytes))
		.collect::<Vec<_>>()
		.join(", ");

	if allow_stack_overflow {
		eprintln!(
			"warning: SBF stack frame limit ({stack_limit} bytes) exceeded ({summary}), allowed \
			 via `--allow-stack-overflow`"
		);
		return Ok(());
	}

	Err(BuildError::StackFrameOverflow {
		summary,
		limit: stack_limit,
	})
}

/// Check compiled SBF ELF stack frames after build (Layer 2).
///
/// Prefers `unstripped` when present for full demangled function names, falls
/// back to `artifact`, and gracefully skips non-ELF stubs. Emits warnings for
/// functions using `>= 75%` of `stack_limit` and fails with
/// [`BuildError::StackFrameOverflow`] when any function exceeds `stack_limit`
/// unless `allow_stack_overflow` is set.
pub(crate) fn check_artifact_stack_frames(
	artifact: &Path,
	unstripped: Option<&Path>,
	stack_limit: u64,
	allow_stack_overflow: bool,
) -> Result<(), BuildError> {
	let profile = if let Some(profile) = unstripped
		.filter(|path| path.is_file())
		.and_then(|path| pina_profile::profile_program(path).ok())
	{
		profile
	} else {
		let Ok(profile) = pina_profile::profile_program(artifact) else {
			return Ok(());
		};
		profile
	};

	check_profile_stack_frames(&profile, artifact, stack_limit, allow_stack_overflow)
}

/// Check compiled SBF ELF stack frames directly on an in-memory artifact
/// snapshot, avoiding TOCTOU races between reading the artifact and checking
/// its stack frames. Gracefully skips minimal header-only stubs that have no
/// `.text` section or executable segment.
pub(crate) fn check_artifact_bytes_stack_frames(
	bytes: &[u8],
	display_path: &Path,
	stack_limit: u64,
	allow_stack_overflow: bool,
) -> Result<(), BuildError> {
	let Ok(profile) = pina_profile::profile_program_bytes(bytes, display_path) else {
		return Ok(());
	};
	check_profile_stack_frames(&profile, display_path, stack_limit, allow_stack_overflow)
}

/// Inspect a compiled SBPF v3 ELF artifact for unresolved dynamic `sol_*`
/// syscall symbols and return a warning message if any are present.
#[must_use]
pub(crate) fn sbpf_v3_dynamic_syscall_warning(elf_bytes: &[u8], artifact: &Path) -> Option<String> {
	let syscalls = pina_profile::elf::find_dynamic_syscall_relocations(elf_bytes);
	if syscalls.is_empty() {
		return None;
	}

	Some(format!(
		"warning: {} contains unresolved dynamic syscall relocation(s) ({}); SBPF v3 \
		 (SIMD-0178) requires static syscall hashing — ensure you build with `cargo-build-sbf` \
		 4.4+ (`--arch v3`) and static-syscall `pinocchio` / `solana-define-syscall` bindings",
		artifact.display(),
		syscalls.join(", ")
	))
}

fn warn_sbpf_v3_dynamic_syscalls(artifact: &Path) {
	if let Ok(bytes) = std::fs::read(artifact)
		&& let Some(warning) = sbpf_v3_dynamic_syscall_warning(&bytes, artifact)
	{
		eprintln!("{warning}");
	}
}

/// Resolve the dependency key name under `[dependencies]` that refers to `pina`
/// (either `"pina"` directly, a renamed table with `package = "pina"`, or a
/// `workspace = true` entry whose `[workspace.dependencies]` entry specifies
/// `package = "pina"`).
pub(crate) fn resolve_pina_dependency_name(
	manifest_path: &Path,
	workspace_manifest_path: &Path,
) -> Option<String> {
	let text = std::fs::read_to_string(manifest_path).ok()?;
	let manifest = crate::parse_toml_value(&text).ok()?;
	let deps = manifest.get("dependencies")?.as_table()?;
	if deps.contains_key("pina") {
		return Some("pina".to_owned());
	}
	let workspace_deps = std::fs::read_to_string(workspace_manifest_path)
		.ok()
		.and_then(|ws| crate::parse_toml_value(&ws).ok())
		.and_then(|ws| {
			ws.get("workspace")
				.and_then(|table| table.get("dependencies"))
				.and_then(toml::Value::as_table)
				.cloned()
		});
	deps.iter().find_map(|(name, spec)| {
		let table = spec.as_table()?;
		let direct = table.get("package").and_then(toml::Value::as_str);
		if direct == Some("pina") {
			return Some(name.clone());
		}
		let inherited = table.get("workspace").and_then(toml::Value::as_bool) == Some(true);
		let ws_pkg = workspace_deps
			.as_ref()
			.and_then(|ws| ws.get(name))
			.and_then(toml::Value::as_table)
			.and_then(|ws_spec| ws_spec.get("package"))
			.and_then(toml::Value::as_str);
		(inherited && ws_pkg == Some("pina")).then(|| name.clone())
	})
}

/// Compute the sorted, deduplicated Cargo feature list for a build, always
/// including `bpf-entrypoint` and appending `<pina_dep>/outlined-spines` when
/// `options.outlined_spines` is enabled and the crate depends on `pina`.
pub(crate) fn effective_features(project: &Project, options: &BuildOptions) -> Vec<String> {
	let mut set: BTreeSet<String> = options.features.iter().cloned().collect();
	set.insert("bpf-entrypoint".to_owned());
	if options.outlined_spines {
		let ws_root = project.workspace_root().ok();
		let workspace_manifest = ws_root
			.as_deref()
			.unwrap_or(&project.root)
			.join("Cargo.toml");
		if let Some(dep) = resolve_pina_dependency_name(
			&project.program_dir.join("Cargo.toml"),
			&workspace_manifest,
		) {
			set.insert(format!("{dep}/outlined-spines"));
		}
	}
	set.into_iter().collect()
}

/// Append `extra` compiler flags to an optional existing `RUSTFLAGS` value.
#[must_use]
pub(crate) fn append_rustflags(existing: Option<&OsStr>, extra: &str) -> OsString {
	match existing {
		Some(current) if !current.to_string_lossy().trim().is_empty() => {
			let mut merged = current.to_os_string();
			merged.push(" ");
			merged.push(extra);
			merged
		}
		_ => OsString::from(extra),
	}
}

/// Where and how one `cargo build-sbf` run writes its artifact.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SbfCompilation<'a> {
	/// The `--sbf-out-dir` that receives the stripped program.
	pub(crate) out_dir: &'a Path,
	/// Emit DWARF line tables and keep the linker output's symbols.
	pub(crate) line_tables: bool,
	/// Send the compiler's stdout to stderr so stdout stays machine-readable.
	pub(crate) quiet_stdout: bool,
}

/// Run `cargo build-sbf` for `project` and return the stripped program it
/// published in `compilation.out_dir`.
///
/// The unstripped linker output stays under the Cargo target directory; see
/// [`unstripped_artifact`].
pub(crate) fn compile_sbf(
	project: &Project,
	options: &BuildOptions,
	compilation: &SbfCompilation<'_>,
) -> Result<PathBuf, BuildError> {
	let manifest_path = project.program_dir.join("Cargo.toml");
	let cargo = std::env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"));
	let features = effective_features(project, options).join(",");
	let args = build_sbf_args(
		project,
		&manifest_path,
		&features,
		options,
		compilation.out_dir,
	);
	let command_label = command_label(&cargo, &args);
	let mut command = Command::new(&cargo);
	command
		.current_dir(&project.root)
		.env("CARGO_TARGET_DIR", &project.target_dir)
		.args(&args);
	keep_host_units_unstripped(&mut command);
	let declared = declared_release_profile(project);
	if let Some(warning) = opt_level_size_warning(declared.opt_level) {
		eprintln!("{warning}");
	}
	apply_size_profile(&mut command, options, declared);

	if compilation.line_tables {
		apply_line_tables(&mut command);
	}

	if compilation.quiet_stdout {
		command.stdout(std::io::stderr());
	}

	let (status, stack_overflows) = spawn_and_tee_stderr(&mut command).map_err(|source| {
		BuildError::RunCargo {
			command: command_label.clone(),
			source,
		}
	})?;

	if !status.success() {
		return Err(BuildError::CargoFailed {
			command: command_label,
			status: status.to_string(),
		});
	}

	if let Err((summary, limit)) = check_compiler_stack_overflows(
		&stack_overflows,
		options.stack_limit,
		options.allow_stack_overflow,
	) {
		return Err(BuildError::StackFrameOverflow { summary, limit });
	}

	let artifact = compilation
		.out_dir
		.join(format!("{}.so", project.library_name));

	if !artifact.is_file() {
		return Err(BuildError::MissingArtifact { path: artifact });
	}

	Ok(artifact)
}

/// Request DWARF line tables and an unstripped linker output.
///
/// Both are Cargo profile overrides, which `cargo build-sbf` passes through
/// to its Cargo invocation. They override the manifest, including the
/// `strip = true` that `pina init` scaffolds. Debug information can change
/// SBF code generation, so callers compare the result with a release build.
fn apply_line_tables(command: &mut Command) {
	command
		.env("CARGO_PROFILE_RELEASE_DEBUG", "line-tables-only")
		.env("CARGO_PROFILE_RELEASE_STRIP", "none");
}

/// Leave the host units of an SBF build unstripped.
///
/// A release build strips the build scripts, proc macros, and their
/// dependencies that it compiles for the host. On macOS, rustc strips them
/// with the llvm-objcopy bundled in its toolchain, and before LLVM 23 that tool
/// leaves `__LINKEDIT` entries misaligned. Darwin 27's dyld refuses to load
/// such a proc macro, so the build fails with "can't find crate" (Agave's
/// platform-tools v1.54 ship LLVM 20). Host units never reach the deployed
/// program, so keeping their symbols costs only target-directory space, and
/// stripping them buys nothing on any host.
fn keep_host_units_unstripped(command: &mut Command) {
	command.env("CARGO_PROFILE_RELEASE_BUILD_OVERRIDE_STRIP", "false");
}

/// The unstripped linker output of the project's latest SBF release build.
pub(crate) fn unstripped_artifact(project: &Project) -> Option<PathBuf> {
	pina_profile::elf::UNSTRIPPED_ARTIFACT_DIRS
		.iter()
		.map(|directory| {
			project
				.target_dir
				.join(directory)
				.join(format!("{}.so", project.library_name))
		})
		.find(|path| path.is_file())
}

fn merge_verify_options(options: &BuildOptions, verify: &VerifyBuildOptions) -> VerifyBuildOptions {
	let mut merged = verify.clone();
	merged.stack_limit = verify.stack_limit.or(Some(options.stack_limit));
	merged.allow_stack_overflow = verify.allow_stack_overflow || options.allow_stack_overflow;
	merged
}

fn merge_native_verify_options(
	options: &BuildOptions,
	native: &crate::verify_builder::NativeVerifyBuildOptions,
) -> crate::verify_builder::NativeVerifyBuildOptions {
	let mut merged = native.clone();
	merged.compact = native.compact || options.size_profile.is_compact();
	merged.stack_limit = native.stack_limit.or(Some(options.stack_limit));
	merged.allow_stack_overflow = native.allow_stack_overflow || options.allow_stack_overflow;
	merged
}

/// Build a project deterministically through Solana Verify 0.5.2.
///
/// The ordinary build API remains unchanged. This function switches only the
/// SBF compiler backend, publishes a content-addressed Pina build record, and
/// then publishes the canonical deploy artifact and IDL.
///
/// # Errors
///
/// Returns an error when project discovery, source staging, Solana Verify,
/// IDL generation, hashing, or atomic file publication fails.
pub fn build_project_verified_with_options(
	options: &BuildOptions,
	verify: &VerifyBuildOptions,
) -> Result<VerifiedBuildOutput, BuildError> {
	let project = Project::discover(&options.project_dir)?;
	check_migrations_for_build(&project)?;
	if let Some(warning) = verified_profile_divergence_warning(&project, options, false) {
		eprintln!("{warning}");
	}
	let features = effective_features(&project, options);
	let verify_opts = merge_verify_options(options, verify);
	let verified = crate::verifiable::build(
		&project,
		&features,
		options.no_default_features,
		&verify_opts,
	)?;
	check_artifact_stack_frames(
		&verified.artifact,
		None,
		verify_opts
			.stack_limit
			.unwrap_or(pina_profile::DEFAULT_SBF_STACK_LIMIT),
		verify_opts.allow_stack_overflow,
	)?;
	let manifest_path = crate::verifiable::publish_record(&verified, &project.target_dir)?;
	publish_verified_artifact_and_idl(
		&project,
		manifest_path,
		&verified.artifact,
		&verified.program_dir,
	)
}

/// Build a project deterministically through Pina's native two-phase
/// air-gapped container builder and emit an in-toto v1 / v2 build record.
///
/// # Errors
///
/// Returns [`crate::verify_builder::NativeVerifyBuildError`] when project
/// discovery, clean Git staging, toolchain resolution, host vendoring,
/// container compilation, IDL generation, or atomic publication fails.
pub fn build_project_verified_native(
	options: &BuildOptions,
	native: &crate::verify_builder::NativeVerifyBuildOptions,
) -> Result<VerifiedBuildOutput, crate::verify_builder::NativeVerifyBuildError> {
	let project = Project::discover(&options.project_dir).map_err(BuildError::from)?;
	check_migrations_for_build(&project)?;
	if let Some(warning) = verified_profile_divergence_warning(&project, options, true) {
		eprintln!("{warning}");
	}
	let features = effective_features(&project, options);
	let native_opts = merge_native_verify_options(options, native);
	let verified = crate::verify_builder::build_native(
		&project,
		&features,
		options.no_default_features,
		&native_opts,
	)?;
	check_artifact_stack_frames(
		&verified.artifact,
		None,
		native_opts
			.stack_limit
			.unwrap_or(pina_profile::DEFAULT_SBF_STACK_LIMIT),
		native_opts.allow_stack_overflow,
	)?;
	let manifest_path = crate::verify_builder::publish_v2_record(&verified, &project.target_dir)?;
	publish_verified_artifact_and_idl(
		&project,
		manifest_path,
		&verified.artifact,
		&verified.program_dir,
	)
	.map_err(Into::into)
}

fn check_migrations_for_build(project: &Project) -> Result<(), BuildError> {
	match crate::migrations::check_project_migrations(project) {
		Ok(_) => Ok(()),
		Err(crate::migrations::MigrationError::Parse(source)) => {
			Err(BuildError::GenerateIdl {
				package: project.package_name.clone(),
				source,
			})
		}
		Err(error) => Err(BuildError::Migration(error)),
	}
}

/// Read a Pina-local deterministic build record and verify its adjacent
/// content-addressed artifact before returning any provenance.
///
/// # Errors
///
/// Returns an error for aliases, malformed records, missing artifacts, or hash
/// mismatches.
pub fn read_verified_build_record(path: &Path) -> Result<VerifiedBuildRecord, VerifyBuildError> {
	crate::verifiable::read_record(path)
}

fn publish_verified_artifact_and_idl(
	project: &Project,
	manifest_path: PathBuf,
	verified_artifact: &Path,
	program_dir: &Path,
) -> Result<VerifiedBuildOutput, BuildError> {
	let deploy_dir = project.target_dir.join("deploy");
	std::fs::create_dir_all(&project.idl_dir).map_err(|source| {
		BuildError::CreateIdlDir {
			path: project.idl_dir.clone(),
			source,
		}
	})?;
	std::fs::create_dir_all(&deploy_dir).map_err(|source| {
		BuildError::CreateArtifactDir {
			path: deploy_dir.clone(),
			source,
		}
	})?;
	let idl = generate_idl(program_dir, Some(&project.library_name)).map_err(|source| {
		BuildError::GenerateIdl {
			package: project.package_name.clone(),
			source,
		}
	})?;
	let json = crate::serialize_codama_root_pretty(&idl)
		.map_err(|source| serialize_idl_error(&project.package_name, source))?;
	let idl_path = project
		.idl_dir
		.join(format!("{}.json", project.library_name));
	let canonical_artifact = deploy_dir.join(format!("{}.so", project.library_name));
	publish_outputs(
		&project.target_dir.join(".pina-build.lock"),
		&idl_path,
		json.as_bytes(),
		verified_artifact,
		&canonical_artifact,
	)?;

	Ok(VerifiedBuildOutput {
		build: BuildOutput {
			package_name: project.package_name.clone(),
			sbf_artifact: canonical_artifact,
			idl: idl_path,
		},
		verifiable_artifact: manifest_path.with_extension("so"),
		verification_manifest: manifest_path,
	})
}

/// Applies the release profile to an SBF build command, reading `RUSTFLAGS`
/// from the current process environment when appending compact flags.
fn apply_size_profile(
	command: &mut Command,
	options: &BuildOptions,
	declared: DeclaredReleaseProfile,
) {
	apply_size_profile_with_rustflags(
		command,
		options,
		declared,
		std::env::var_os("RUSTFLAGS").as_deref(),
	);
}

/// Whether `pina build` should warn that the workspace manifest's explicit
/// `overflow-checks = true` overrides the size profile's default.
fn should_warn_manifest_overflow_checks(
	options: &BuildOptions,
	declared: DeclaredReleaseProfile,
) -> bool {
	!options.keeps_overflow_checks() && declared.overflow_checks == Some(true)
}

/// Applies the release profile to an SBF build command.
///
/// The SBF toolchain honors Cargo profile environment overrides, so setting
/// them here gives every `pina build` the production or compact profile without
/// editing the program's manifest. `lto` and `codegen-units` are pure size wins;
/// `overflow-checks` is a semantic switch because disabling it turns
/// arithmetic overflow from a panic into a wrap.
///
/// `declared` is what the workspace release profile already says. Environment
/// overrides beat `[profile.release]`, so a program that explicitly opts into
/// overflow checks keeps them: the profile may only disable the check when the
/// manifest expresses no opinion about it, or agrees with disabling it.
fn apply_size_profile_with_rustflags(
	command: &mut Command,
	options: &BuildOptions,
	declared: DeclaredReleaseProfile,
	existing_rustflags: Option<&OsStr>,
) {
	if !options.size_profile.applies_overrides() {
		return;
	}

	if options.requests_lto() {
		command.env("CARGO_PROFILE_RELEASE_LTO", "fat");
	}
	if options.forbids_lto() {
		command.env("CARGO_PROFILE_RELEASE_LTO", "false");
	}
	let overflow_checks = options.keeps_overflow_checks() || declared.overflow_checks == Some(true);
	if should_warn_manifest_overflow_checks(options, declared) {
		warn_manifest_overflow_checks();
	}
	command
		.env("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "1")
		.env("CARGO_PROFILE_RELEASE_OPT_LEVEL", "3")
		.env(
			"CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS",
			if overflow_checks { "true" } else { "false" },
		);

	if options.size_profile.is_compact() {
		command.env("CARGO_PROFILE_RELEASE_PANIC", "abort").env(
			"RUSTFLAGS",
			append_rustflags(existing_rustflags, COMPACT_RUSTFLAGS),
		);
	}
}

/// Report that the manifest's overflow-check opt-in outranks the size profile.
fn warn_manifest_overflow_checks() {
	eprintln!(
		"warning: the release profile sets `overflow-checks = true`, so `pina build` keeps \
		 arithmetic overflow checks enabled and gives up the size profile's `overflow-checks = \
		 false` override. Pass `--no-size-profile` to leave the profile untouched, or drop the \
		 manifest setting to accept the size win."
	);
}

/// Optimization level declared under `[profile.release]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OptLevel {
	/// Numeric optimization level (`0`, `1`, `2`, `3`).
	Level(u32),
	/// Size optimization (`"s"`).
	Size,
	/// Aggressive size optimization (`"z"`).
	MinSize,
}

/// Return a warning message when `[profile.release]` uses `opt-level = "s"` or
/// `"z"`, which empirically regress SBF binary size on LLVM's SBF backend.
#[must_use]
pub(crate) const fn opt_level_size_warning(opt_level: Option<OptLevel>) -> Option<&'static str> {
	match opt_level {
		Some(OptLevel::Size | OptLevel::MinSize) => {
			Some(
				"warning: `[profile.release]` sets `opt-level = \"s\"` or `\"z\"`, which \
				 regresses SBF binary size on LLVM's SBF backend (disabling optimizations that \
				 eliminate redundant loads and branches). Switch to `opt-level = 3` and use \
				 `pina build --profile compact` (or `[build] profile = \"compact\"` in \
				 pina.toml) for smaller SBF binaries.",
			)
		}
		_ => None,
	}
}

/// Release-profile settings declared by the manifest that owns the build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct DeclaredReleaseProfile {
	pub(crate) lto: Option<bool>,
	pub(crate) codegen_units: Option<u32>,
	pub(crate) opt_level: Option<OptLevel>,
	pub(crate) overflow_checks: Option<bool>,
	pub(crate) panic_abort: Option<bool>,
}

/// Read `[profile.release]` from the workspace manifest that owns the build.
///
/// Cargo applies `[profile]` tables from the workspace root manifest only, so
/// that is the file consulted. A missing file, table, or key all mean the
/// manifest expresses no opinion, which lets the size profile choose.
pub(crate) fn declared_release_profile(project: &Project) -> DeclaredReleaseProfile {
	let manifest_path = project.workspace_root().ok().map_or_else(
		|| project.program_dir.join("Cargo.toml"),
		|root| root.join("Cargo.toml"),
	);
	let Some(release) = std::fs::read_to_string(manifest_path)
		.ok()
		.and_then(|text| crate::parse_toml_value(&text).ok())
		.and_then(|manifest| manifest.get("profile")?.get("release").cloned())
	else {
		return DeclaredReleaseProfile::default();
	};

	DeclaredReleaseProfile {
		lto: release.get("lto").and_then(|value| {
			match value {
				toml::Value::Boolean(enabled) => Some(*enabled),
				toml::Value::String(name) => Some(name != "off" && name != "false"),
				_ => None,
			}
		}),
		codegen_units: release
			.get("codegen-units")
			.and_then(toml::Value::as_integer)
			.and_then(|value| u32::try_from(value).ok()),
		opt_level: release.get("opt-level").and_then(parse_opt_level),
		overflow_checks: release
			.get("overflow-checks")
			.and_then(toml::Value::as_bool),
		panic_abort: release
			.get("panic")
			.and_then(toml::Value::as_str)
			.map(|value| value == "abort"),
	}
}

fn parse_opt_level(value: &toml::Value) -> Option<OptLevel> {
	match value {
		toml::Value::Integer(level) => u32::try_from(*level).ok().map(OptLevel::Level),
		toml::Value::String(name) => {
			match name.as_str() {
				"s" => Some(OptLevel::Size),
				"z" => Some(OptLevel::MinSize),
				other => other.parse::<u32>().ok().map(OptLevel::Level),
			}
		}
		_ => None,
	}
}

/// Describe why a verified build cannot carry the requested size profile.
///
/// Solana Verify rebuilds from the recorded Git revision, so a verified
/// artifact is only reproducible when the profile it was built with is declared
/// in the committed manifest. Pina's native container builder additionally
/// forwards [`COMPACT_RUSTFLAGS`] deterministically when `--profile compact`
/// (or `[build] profile = "compact"`) is selected.
fn verified_profile_divergence_for_options(
	declared: DeclaredReleaseProfile,
	options: &BuildOptions,
	native_verified: bool,
) -> Option<&'static str> {
	if !options.size_profile.applies_overrides() {
		return None;
	}

	// What each backend would build. The ordinary build applies the profile on
	// top of the manifest; the verified build gets the manifest as-is, with
	// Cargo's release defaults filling in whatever the manifest leaves unset.
	let verified_lto = declared.lto.unwrap_or(false);
	let verified_codegen_units = declared.codegen_units.unwrap_or(16);
	let verified_opt_level = declared.opt_level.unwrap_or(OptLevel::Level(3));
	let verified_overflow_checks = declared.overflow_checks.unwrap_or(false);
	let ordinary_lto = if options.requests_lto() {
		true
	} else if options.forbids_lto() {
		false
	} else {
		declared.lto.unwrap_or(false)
	};
	let ordinary_overflow_checks =
		options.keeps_overflow_checks() || declared.overflow_checks == Some(true);

	if verified_overflow_checks != ordinary_overflow_checks {
		return Some("its `overflow-checks` setting");
	}
	if verified_codegen_units != 1 {
		return Some("its `codegen-units` setting");
	}
	if verified_opt_level != OptLevel::Level(3) {
		return Some("its `opt-level` setting");
	}
	if verified_lto != ordinary_lto {
		return Some("its `lto` setting");
	}
	if options.size_profile.is_compact() {
		if !native_verified {
			return Some("its compact LLVM/linker flags (`--profile compact`)");
		}
		if declared.panic_abort != Some(true) {
			return Some("its `panic` setting");
		}
	}

	None
}

#[cfg(test)]
fn verified_profile_divergence_for(
	declared: DeclaredReleaseProfile,
	size_profile: SizeProfile,
	native_verified: bool,
) -> Option<&'static str> {
	let options = BuildOptions {
		size_profile,
		..BuildOptions::default()
	};
	verified_profile_divergence_for_options(declared, &options, native_verified)
}

/// Format a warning when a verified build will not match the ordinary deploy artifact.
fn verified_profile_divergence_warning(
	project: &Project,
	options: &BuildOptions,
	native_verified: bool,
) -> Option<String> {
	let declared = declared_release_profile(project);
	let reason = verified_profile_divergence_for_options(declared, options, native_verified)?;
	Some(format!(
		"warning: `pina build --verify` does not apply the size profile because a verified \
		 artifact must stay reproducible from its recorded Git revision, so the verified build \
		 keeps {reason} from the workspace manifest. The verified artifact will differ from the \
		 artifact an ordinary `pina build` deploys. Declare the settings under `[profile.release]` \
		 in the workspace manifest (as `pina init` does) so both backends shrink, or build without \
		 `--verify` and accept the difference."
	))
}

/// Arguments that delegate SBF compilation to the Agave `cargo-build-sbf`
/// driver.
///
/// The driver owns the SBF toolchain (platform-tools rustc and sbf-linker),
/// produces artifacts whose relocations are applied correctly by the real
/// runtimes, and honors `CARGO_TARGET_DIR` for its intermediate output.
///
/// Fat LTO is requested through the driver's `--lto` flag rather than
/// `CARGO_PROFILE_RELEASE_LTO`: the SBF toolchain ignores profile overrides,
/// and `--lto` only compiles when the program crate produces a cdylib without
/// a second rlib/lib output, so [`library_supports_lto`] gates it.
///
/// `--arch v3` is unconditional. `cargo-build-sbf` 4.4 and newer default to
/// SBPF v3, but 4.3 and older silently emit v0. SIMD-0500 rejects v0, v1, and
/// v2 deploys once it is active, so the flag is passed even when the installed
/// driver would have chosen v3 on its own.
fn build_sbf_args(
	project: &Project,
	manifest_path: &Path,
	features: &str,
	options: &BuildOptions,
	out_dir: &Path,
) -> Vec<OsString> {
	let mut args = vec![
		OsString::from("build-sbf"),
		OsString::from("--manifest-path"),
		manifest_path.as_os_str().to_owned(),
		OsString::from("--sbf-out-dir"),
		out_dir.as_os_str().to_owned(),
		OsString::from("--features"),
		OsString::from(features),
	];

	if options.no_default_features {
		args.push(OsString::from("--no-default-features"));
	}

	if options.requests_lto() && library_supports_lto(project) {
		args.push(OsString::from("--lto"));
	}

	args.push(OsString::from("--arch"));
	args.push(OsString::from("v3"));
	args
}

/// Whether the program crate can be linked with fat LTO.
///
/// rustc rejects `-C lto` when one invocation emits a cdylib together with a
/// second lib/rlib output, so programs that also build as a Rust library for
/// host-side tests must ship `crate-type = ["cdylib"]` (moving shared logic
/// into a separate crate) before LTO applies.
fn library_supports_lto(project: &Project) -> bool {
	project
		.library_crate_types
		.iter()
		.all(|crate_type| crate_type == "cdylib")
}

/// Report when a program crate gives up the default fat-LTO build.
fn warn_lto_unavailable(project: &Project) {
	if !project
		.library_crate_types
		.iter()
		.any(|crate_type| crate_type != "cdylib")
	{
		return;
	}
	let crate_types = project.library_crate_types.join(", ");
	eprintln!(
		"warning: library crate-type [{crate_types}] precludes link-time optimization; deployed \
		 programs built from `[\"cdylib\"]` only are typically 20-30% smaller. Move shared logic \
		 into a separate crate, or pass --no-lto to silence this warning. Check the entrypoint's \
		 stack frame after switching: LTO inlines every handler into it, and a program with many \
		 instructions can exceed the 4 KB per-frame limit in a build that still exits 0. Raise \
		 the limit with cargo build-sbf --sbf-stack-size <BYTES> when it does; see \
		 docs/src/program-size.md."
	);
}

/// Maximum number of libcall exports the upstream build adds across retries.
const UPSTREAM_EXPORT_RETRY_LIMIT: usize = 8;

/// The `sbpf-linker` binary name, resolved from PATH by rustc's `-C linker`.
const SBPF_LINKER: &str = "sbpf-linker";

/// Rustflags for the upstream `bpfel-unknown-none` build.
///
/// Mirrors the `[target.bpfel-unknown-none]` table in the repository's
/// `.cargo/config.toml` and the `--sbpf-linker` variant of `pina init`
/// scaffolding (the blueshift-gg solana-upstream-bpf-template flag set). The
/// two `--cfg` flags are load-bearing: they switch pinocchio's syscall
/// externs to static hash-encoded calls, which sbpf-linker links correctly;
/// without them the relocation-based fallback produces programs that load
/// but silently corrupt data. `extra_exports` appends the `--export=<symbol>`
/// requests collected from the linker's missing-symbol diagnostics.
fn upstream_rustflags(extra_exports: &[String]) -> String {
	let mut flags = String::from(
		"-C linker=sbpf-linker -C panic=abort -C relocation-model=static -C target-cpu=v4 \
		 -C target-feature=+allows-misaligned-mem-access -C \
		 link-arg=--llvm-args=--bpf-stack-size=4096 \
		 -C link-arg=--llvm-args=--bpf-max-stores-per-memfunc=5 -C \
		 link-arg=--llvm-args=--disable-gotox -C link-arg=--llvm-args=--disable-ldsx -C \
		 link-arg=--llvm-args=--disable-movsx --cfg=target_os=\"solana\" \
		 --cfg=target_feature=\"static-syscalls\" -A explicit_builtin_cfgs_in_flags",
	);
	for symbol in extra_exports {
		flags.push_str(" -C link-arg=--export=");
		flags.push_str(symbol);
	}
	flags
}

/// Arguments that drive an upstream sbpf-linker build with plain cargo.
///
/// Unlike the `cargo-build-sbf` driver, plain `cargo build` needs the
/// `bpfel-unknown-none` target and the build-std sysroot on the command line;
/// the linker and its tuning flags arrive through
/// `CARGO_TARGET_BPFEL_UNKNOWN_NONE_RUSTFLAGS` (see the `upstream_rustflags`
/// helper).
fn upstream_bpf_args(
	manifest_path: &Path,
	features: &str,
	options: &BuildOptions,
) -> Vec<OsString> {
	let mut args = vec![
		OsString::from("build"),
		OsString::from("--release"),
		OsString::from("--manifest-path"),
		manifest_path.as_os_str().to_owned(),
		OsString::from("--target"),
		OsString::from("bpfel-unknown-none"),
		OsString::from("--features"),
		OsString::from(features),
		OsString::from("-Z"),
		OsString::from("build-std=core,alloc"),
	];

	if options.no_default_features {
		args.push(OsString::from("--no-default-features"));
	}

	args
}

/// The libcall symbol named by sbpf-linker's missing-export diagnostic.
///
/// sbpf-linker reports one missing symbol at a time, for example
/// ``Symbol __udivti3 is missing. Export it with the `--export=__udivti3` flag.``
/// The upstream build retries with the suggested export appended, so u128
/// division programs link without manual flag bookkeeping.
fn missing_export_symbol(output: &str) -> Option<String> {
	let start = output.find("Symbol ")? + "Symbol ".len();
	let rest = &output[start..];
	let end = rest.find(" is missing")?;
	if rest[..end].is_empty() {
		return None;
	}
	Some(rest[..end].to_owned())
}

/// The `sbpf-linker` binary, overridable for pinned checkouts and tests.
///
/// `PINA_SBPF_LINKER` can name or point at the binary — for example the
/// repository pin at `.bin/rust-nightly/sbpf-linker/<version>/bin/sbpf-linker`.
/// The default is `sbpf-linker`, resolved from `PATH` by both this probe and
/// rustc's `-C linker` flag.
fn sbpf_linker_command() -> OsString {
	std::env::var_os("PINA_SBPF_LINKER").unwrap_or_else(|| OsString::from(SBPF_LINKER))
}

/// Fail early when the sbpf-linker binary cannot be spawned.
///
/// Returns the directory to prepend to the cargo child's `PATH` when the
/// override names a specific file, so rustc's `-C linker=sbpf-linker` and
/// the probe resolve to the same binary.
fn ensure_sbpf_linker_runnable(linker: &OsStr) -> Result<Option<PathBuf>, BuildError> {
	if let Err(source) = Command::new(linker).arg("--version").output() {
		return Err(BuildError::MissingSbpfLinker { source });
	}
	let path = PathBuf::from(linker);
	Ok(if path.components().count() > 1 {
		path.parent().map(Path::to_path_buf)
	} else {
		None
	})
}

/// Apply release-profile overrides for the upstream sbpf-linker build.
///
/// LTO is always disabled: fat LTO under sbpf-linker inflates runtime
/// compute units by 17-77% on pina examples and makes u128 division
/// unresolvable at link time, so the override beats a manifest that declares
/// `lto` (which `pina init` scaffolds). The remaining overrides mirror
/// [`apply_size_profile`].
fn apply_upstream_profile(
	command: &mut Command,
	options: &BuildOptions,
	declared: DeclaredReleaseProfile,
) {
	command.env("CARGO_PROFILE_RELEASE_LTO", "false");
	if !options.size_profile.applies_overrides() {
		return;
	}
	let overflow_checks = options.keeps_overflow_checks() || declared.overflow_checks == Some(true);
	if should_warn_manifest_overflow_checks(options, declared) {
		warn_manifest_overflow_checks();
	}
	command
		.env("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "1")
		.env("CARGO_PROFILE_RELEASE_OPT_LEVEL", "3")
		.env(
			"CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS",
			if overflow_checks { "true" } else { "false" },
		);
}

/// Build a project with upstream nightly Rust and the sbpf-linker binary.
///
/// Selected by `sbpf-linker = true` under `[project]` in pina.toml (`pina
/// init --sbpf-linker` records it): every `pina build` compiles for the
/// upstream `bpfel-unknown-none` target with `-Z build-std`, links with the
/// `sbpf-linker` binary from PATH, and encodes syscalls statically
/// (see the `upstream_rustflags` helper). Requires a nightly toolchain with `rust-src`,
/// which `pina init` scaffolds. The build runs without LTO and retries with
/// `--export=<symbol>` flags, up to `UPSTREAM_EXPORT_RETRY_LIMIT` times,
/// when the linker reports missing libcall symbols. The cdylib lands in
/// `target/bpfel-unknown-none/release` and is published like any build. An
/// explicit `--verify` build is unaffected and keeps the solana-verify
/// backend.
///
/// # Errors
///
/// Returns the same discovery, Cargo, extraction, and publication errors as
/// [`build_project_with_options`], plus [`BuildError::MissingSbpfLinker`]
/// when the linker binary cannot be spawned.
pub fn build_project_upstream(
	project: &Project,
	options: &BuildOptions,
) -> Result<BuildOutput, BuildError> {
	let cargo = std::env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"));
	let linker = sbpf_linker_command();
	build_project_upstream_with(project, options, &cargo, &linker)
}

/// Drive one upstream build, from cargo invocation through IDL publication.
///
/// Split from [`build_project_upstream`] so unit tests can supply the cargo
/// and sbpf-linker paths directly — the wrapper reads them from environment
/// variables, which parallel tests cannot safely set.
fn build_project_upstream_with(
	project: &Project,
	options: &BuildOptions,
	cargo: &OsStr,
	linker: &OsStr,
) -> Result<BuildOutput, BuildError> {
	eprintln!("note: building with the upstream sbpf-linker (`sbpf-linker = true` in pina.toml)");
	let manifest_path = project.program_dir.join("Cargo.toml");
	let features = effective_features(project, options).join(",");
	let linker_dir = ensure_sbpf_linker_runnable(linker)?;
	let declared = declared_release_profile(project);
	if let Some(warning) = opt_level_size_warning(declared.opt_level) {
		eprintln!("{warning}");
	}

	let mut exports: Vec<String> = Vec::new();
	let output = loop {
		let args = upstream_bpf_args(&manifest_path, &features, options);
		let command_label = command_label(cargo, &args);
		let mut command = Command::new(cargo);
		command
			.current_dir(&project.root)
			.env("CARGO_TARGET_DIR", &project.target_dir)
			.env(
				"CARGO_TARGET_BPFEL_UNKNOWN_NONE_RUSTFLAGS",
				upstream_rustflags(&exports),
			)
			.args(&args);
		if let Some(dir) = &linker_dir {
			// The `:` separator is unix-only, matching sbpf-linker itself,
			// which does not ship Windows binaries. `join_paths` was tried
			// but re-joining the devenv shell's very long PATH breaks the
			// child's ability to find bash through `#!/usr/bin/env`.
			let mut prefixed = dir.as_os_str().to_owned();
			prefixed.push(":");
			if let Some(path) = std::env::var_os("PATH") {
				prefixed.push(path);
			}
			command.env("PATH", prefixed);
		}
		keep_host_units_unstripped(&mut command);
		apply_upstream_profile(&mut command, options, declared);

		let output = command.output().map_err(|source| {
			BuildError::RunCargo {
				command: command_label.clone(),
				source,
			}
		})?;

		if output.status.success() {
			break output;
		}

		let diagnostics = format!(
			"{}{}",
			String::from_utf8_lossy(&output.stderr),
			String::from_utf8_lossy(&output.stdout),
		);
		if let Some(symbol) = missing_export_symbol(&diagnostics)
			&& !exports.contains(&symbol)
			&& exports.len() < UPSTREAM_EXPORT_RETRY_LIMIT
		{
			exports.push(symbol);
			continue;
		}

		// `command.output()` captures both streams; surface the compiler
		// diagnostics so upstream-build failures are diagnosable.
		eprint!("{diagnostics}");
		return Err(BuildError::CargoFailed {
			command: command_label,
			status: output.status.to_string(),
		});
	};
	let mut scanner = StackOverflowScanner::default();
	for line in String::from_utf8_lossy(&output.stderr).lines() {
		scanner.scan_line(line);
	}
	let stack_overflows = scanner.into_records();
	if let Err((summary, limit)) = check_compiler_stack_overflows(
		&stack_overflows,
		options.stack_limit,
		options.allow_stack_overflow,
	) {
		return Err(BuildError::StackFrameOverflow { summary, limit });
	}

	let compiler_artifact = project
		.target_dir
		.join("bpfel-unknown-none")
		.join("release")
		.join(format!("lib{}.so", project.library_name));

	if !compiler_artifact.is_file() {
		return Err(BuildError::MissingArtifact {
			path: compiler_artifact,
		});
	}
	check_artifact_stack_frames(
		&compiler_artifact,
		None,
		options.stack_limit,
		options.allow_stack_overflow,
	)?;

	let idl =
		generate_idl(&project.program_dir, Some(&project.library_name)).map_err(|source| {
			BuildError::GenerateIdl {
				package: project.package_name.clone(),
				source,
			}
		})?;
	let json = crate::serialize_codama_root_pretty(&idl)
		.map_err(|source| serialize_idl_error(&project.package_name, source))?;

	std::fs::create_dir_all(&project.idl_dir).map_err(|source| {
		BuildError::CreateIdlDir {
			path: project.idl_dir.clone(),
			source,
		}
	})?;

	let deploy_dir = project.target_dir.join("deploy");
	std::fs::create_dir_all(&deploy_dir).map_err(|source| {
		BuildError::CreateArtifactDir {
			path: deploy_dir.clone(),
			source,
		}
	})?;
	let idl_path = project
		.idl_dir
		.join(format!("{}.json", project.library_name));
	let sbf_artifact = deploy_dir.join(format!("{}.so", project.library_name));
	publish_outputs(
		&project.target_dir.join(".pina-build.lock"),
		&idl_path,
		json.as_bytes(),
		&compiler_artifact,
		&sbf_artifact,
	)?;

	Ok(BuildOutput {
		package_name: project.package_name.clone(),
		sbf_artifact,
		idl: idl_path,
	})
}

fn command_label(cargo: &OsStr, args: &[OsString]) -> String {
	std::iter::once(cargo)
		.chain(args.iter().map(OsString::as_os_str))
		.map(debug_argument)
		.collect::<Vec<_>>()
		.join(" ")
}

#[allow(clippy::unnecessary_debug_formatting)]
fn debug_argument(argument: &OsStr) -> String {
	// Debug formatting preserves argument boundaries and escapes non-Unicode bytes.
	format!("{argument:?}")
}

fn serialize_idl_error(package: &str, source: serde_json::Error) -> BuildError {
	BuildError::SerializeIdl {
		package: package.to_owned(),
		source,
	}
}

fn publish_outputs(
	lock_path: &Path,
	idl_path: &Path,
	idl: &[u8],
	compiler_artifact: &Path,
	sbf_artifact: &Path,
) -> Result<(), BuildError> {
	use std::io::Write;

	let _lock = acquire_publication_lock(lock_path)?;
	let previous_idl = match std::fs::read(idl_path) {
		Ok(contents) => Some(contents),
		Err(source) if source.kind() == std::io::ErrorKind::NotFound => None,
		Err(source) => {
			return Err(BuildError::ReadPreviousIdl {
				path: idl_path.to_path_buf(),
				source,
			});
		}
	};
	let mut idl_file = AtomicWriteFile::open(idl_path).map_err(|source| {
		BuildError::WriteIdl {
			path: idl_path.to_path_buf(),
			source,
		}
	})?;
	idl_file
		.write_all(idl)
		.map_err(|source| write_idl_error(idl_path, source))?;
	let mut source_file = File::open(compiler_artifact).map_err(|source| {
		BuildError::StageArtifact {
			source_path: compiler_artifact.to_path_buf(),
			source,
		}
	})?;
	let mut artifact_file = AtomicWriteFile::open(sbf_artifact).map_err(|source| {
		BuildError::StageArtifact {
			source_path: compiler_artifact.to_path_buf(),
			source,
		}
	})?;
	std::io::copy(&mut source_file, &mut artifact_file).map_err(|source| {
		BuildError::StageArtifact {
			source_path: compiler_artifact.to_path_buf(),
			source,
		}
	})?;

	idl_file
		.commit()
		.map_err(|source| write_idl_error(idl_path, source))?;

	if let Err(publish) = artifact_file.commit() {
		return Err(handle_publish_failure(
			idl_path,
			sbf_artifact,
			previous_idl.as_deref(),
			publish,
		));
	}

	Ok(())
}

#[derive(Debug)]
struct PublicationLock(File);

impl Drop for PublicationLock {
	fn drop(&mut self) {
		let _ = fs2::FileExt::unlock(&self.0);
	}
}

fn acquire_publication_lock(path: &Path) -> Result<PublicationLock, BuildError> {
	let file = OpenOptions::new()
		.read(true)
		.write(true)
		.create(true)
		.truncate(false)
		.open(path)
		.map_err(|source| publication_lock_error(path, source))?;
	fs2::FileExt::lock_exclusive(&file).map_err(|source| publication_lock_error(path, source))?;

	Ok(PublicationLock(file))
}

fn publication_lock_error(path: &Path, source: std::io::Error) -> BuildError {
	BuildError::LockPublication {
		path: path.to_path_buf(),
		source,
	}
}

fn handle_publish_failure(
	idl_path: &Path,
	sbf_artifact: &Path,
	previous_idl: Option<&[u8]>,
	publish: std::io::Error,
) -> BuildError {
	match restore_idl(idl_path, previous_idl) {
		Ok(()) => {
			BuildError::PublishArtifact {
				path: sbf_artifact.to_path_buf(),
				source: publish,
			}
		}
		Err(rollback) => rollback_idl_error(idl_path, publish, rollback),
	}
}

fn write_idl_error(path: &Path, source: std::io::Error) -> BuildError {
	BuildError::WriteIdl {
		path: path.to_path_buf(),
		source,
	}
}

fn rollback_idl_error(
	path: &Path,
	publish: std::io::Error,
	rollback: std::io::Error,
) -> BuildError {
	BuildError::RollbackIdl {
		path: path.to_path_buf(),
		publish,
		rollback,
	}
}

fn restore_idl(path: &Path, previous: Option<&[u8]>) -> std::io::Result<()> {
	use std::io::Write;

	let Some(previous) = previous else {
		return match std::fs::remove_file(path) {
			Ok(()) => Ok(()),
			Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(()),
			Err(source) => Err(source),
		};
	};
	let mut file = AtomicWriteFile::open(path)?;
	file.write_all(previous)?;
	file.commit()
}

#[cfg(test)]
mod tests {
	use std::fs;
	#[cfg(unix)]
	use std::os::unix::fs::PermissionsExt;

	use tempfile::TempDir;

	use super::*;

	#[test]
	fn upstream_args_target_the_upstream_bpf_target() {
		let options = BuildOptions::default();
		let args = upstream_bpf_args(
			Path::new("/tmp/prog/Cargo.toml"),
			"bpf-entrypoint,logs",
			&options,
		);
		let args: Vec<String> = args
			.iter()
			.map(|argument| argument.to_string_lossy().into_owned())
			.collect();
		assert_eq!(
			args,
			vec![
				"build",
				"--release",
				"--manifest-path",
				"/tmp/prog/Cargo.toml",
				"--target",
				"bpfel-unknown-none",
				"--features",
				"bpf-entrypoint,logs",
				"-Z",
				"build-std=core,alloc",
			]
		);
	}

	#[test]
	fn upstream_args_forward_no_default_features() {
		let options = BuildOptions {
			no_default_features: true,
			..BuildOptions::default()
		};
		let args = upstream_bpf_args(Path::new("Cargo.toml"), "bpf-entrypoint", &options);
		let args: Vec<String> = args
			.iter()
			.map(|argument| argument.to_string_lossy().into_owned())
			.collect();
		assert_eq!(
			args.last().map(String::as_str),
			Some("--no-default-features")
		);
	}

	#[test]
	fn upstream_rustflags_enable_static_syscalls() {
		let flags = upstream_rustflags(&[]);
		assert!(flags.contains("-C linker=sbpf-linker"));
		assert!(flags.contains("--cfg=target_os=\"solana\""));
		assert!(flags.contains("--cfg=target_feature=\"static-syscalls\""));
	}

	#[test]
	fn upstream_rustflags_append_missing_export_requests() {
		let flags = upstream_rustflags(&["__udivti3".to_owned()]);
		assert!(flags.ends_with(" -C link-arg=--export=__udivti3"));
	}

	#[test]
	fn missing_export_symbol_parses_the_linker_diagnostic() {
		let output = "error: linking with `sbpf-linker` failed: exit status: 1\n  = note: \
		 Error: Symbol __udivti3 is missing. Export it with the `--export=__udivti3` flag.";
		assert_eq!(missing_export_symbol(output).as_deref(), Some("__udivti3"));
	}

	#[test]
	fn missing_export_symbol_ignores_other_diagnostics() {
		assert_eq!(
			missing_export_symbol("ERROR llvm: stack limit exceeded"),
			None
		);
		assert_eq!(missing_export_symbol("Symbol  is missing"), None);
	}

	#[test]
	fn upstream_profile_forces_lto_off_even_for_none_profile() {
		let mut command = Command::new("cargo");
		apply_upstream_profile(
			&mut command,
			&BuildOptions {
				size_profile: SizeProfile::None,
				..BuildOptions::default()
			},
			DeclaredReleaseProfile::default(),
		);
		assert_eq!(
			command
				.get_envs()
				.find(|(key, _)| *key == "CARGO_PROFILE_RELEASE_LTO")
				.and_then(|(_, value)| value),
			Some(std::ffi::OsStr::new("false"))
		);
		assert!(
			command
				.get_envs()
				.find(|(key, _)| *key == "CARGO_PROFILE_RELEASE_CODEGEN_UNITS")
				.is_none(),
			"SizeProfile::None should not set codegen-units"
		);
	}

	#[test]
	fn upstream_profile_sets_production_overrides() {
		let mut command = Command::new("cargo");
		apply_upstream_profile(
			&mut command,
			&BuildOptions::default(),
			DeclaredReleaseProfile {
				overflow_checks: Some(true),
				..DeclaredReleaseProfile::default()
			},
		);
		let envs: Vec<_> = command.get_envs().collect();
		let env = |name: &str| {
			envs.iter()
				.find(|(key, _)| *key == std::ffi::OsStr::new(name))
				.and_then(|(_, value)| *value)
		};
		assert_eq!(
			env("CARGO_PROFILE_RELEASE_LTO"),
			Some(std::ffi::OsStr::new("false"))
		);
		assert_eq!(
			env("CARGO_PROFILE_RELEASE_CODEGEN_UNITS"),
			Some(std::ffi::OsStr::new("1"))
		);
		assert_eq!(
			env("CARGO_PROFILE_RELEASE_OPT_LEVEL"),
			Some(std::ffi::OsStr::new("3"))
		);
		assert_eq!(
			env("CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS"),
			Some(std::ffi::OsStr::new("true"))
		);
	}

	#[test]
	fn upstream_profile_respects_explicit_overflow_checks_request() {
		let mut command = Command::new("cargo");
		apply_upstream_profile(
			&mut command,
			&BuildOptions {
				size_profile: SizeProfile::ProductionWithOverflowChecks,
				..BuildOptions::default()
			},
			DeclaredReleaseProfile::default(),
		);
		assert_eq!(
			command
				.get_envs()
				.find(|(key, _)| *key == "CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS")
				.and_then(|(_, value)| value),
			Some(std::ffi::OsStr::new("true"))
		);
	}

	#[test]
	fn build_wrapper_forwards_discovery_errors() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let error = build_project(&temp.path().join("missing"))
			.expect_err("missing project should fail discovery");

		assert!(matches!(error, BuildError::Project(_)));
	}

	/// Write a dependency-free pina project fixture whose `pina.toml` carries
	/// the upstream key and whose `cargo metadata` resolves offline.
	#[cfg(unix)]
	fn upstream_fixture(root: &Path) -> Project {
		fs::create_dir_all(root.join("src"))
			.unwrap_or_else(|error| panic!("create source: {error}"));
		fs::write(
			root.join("Cargo.toml"),
			r#"[package]
name = "upstream_test"
version = "0.0.0"
edition = "2024"

[lib]
crate-type = ["cdylib"]

[features]
bpf-entrypoint = []
"#,
		)
		.unwrap_or_else(|error| panic!("write manifest: {error}"));
		fs::write(
			root.join("pina.toml"),
			r#"[project]
program = "."
sbpf-linker = true
"#,
		)
		.unwrap_or_else(|error| panic!("write pina.toml: {error}"));
		fs::write(
			root.join("src/lib.rs"),
			r#"use pina::*;

declare_id!("11111111111111111111111111111111");

#[discriminator]
pub enum UpstreamInstruction {
	Hello = 0,
}

#[instruction(discriminator = UpstreamInstruction::Hello)]
pub struct HelloInstruction {}

#[derive(Accounts)]
pub struct HelloAccounts<'a> {
	pub user: &'a AccountView,
}

impl<'a> ProcessAccountInfos<'a> for HelloAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = HelloInstruction::try_from_bytes(data)?;
		self.user.assert_signer()?;
		Ok(())
	}
}

pub fn process_instruction(
	program_id: &Address,
	accounts: &mut [AccountView],
	data: &[u8],
) -> ProgramResult {
	let instruction: UpstreamInstruction = parse_instruction(program_id, &ID, data)?;
	match instruction {
		UpstreamInstruction::Hello => {
			HelloAccounts::try_from((program_id, accounts))?.process(data)
		}
	}
}
"#,
		)
		.unwrap_or_else(|error| panic!("write lib.rs: {error}"));
		Project::discover(root).unwrap_or_else(|error| panic!("discover fixture: {error}"))
	}

	/// Write a fake cargo that fabricates the upstream cdylib at the expected
	/// path, and a fake sbpf-linker that answers `--version`.
	#[cfg(unix)]
	fn fake_upstream_binaries(dir: &Path) -> (PathBuf, PathBuf) {
		let cargo = dir.join("fake-cargo.sh");
		fs::write(
			&cargo,
			format!(
				r#"#!/usr/bin/env bash
set -euo pipefail
if [[ "${{1:-}}" == "metadata" ]]; then
  exec "$REAL_CARGO" "$@"
fi
mkdir -p "$CARGO_TARGET_DIR/bpfel-unknown-none/release"
printf 'upstream-elf' > "$CARGO_TARGET_DIR/bpfel-unknown-none/release/libupstream_test.so"
"#
			),
		)
		.unwrap_or_else(|error| panic!("write fake cargo: {error}"));
		let mut perms = fs::metadata(&cargo)
			.unwrap_or_else(|error| panic!("stat fake cargo: {error}"))
			.permissions();
		perms.set_mode(0o755);
		fs::set_permissions(&cargo, perms)
			.unwrap_or_else(|error| panic!("chmod fake cargo: {error}"));

		let linker = dir.join("fake-sbpf-linker.sh");
		fs::write(&linker, "#!/usr/bin/env bash\nexit 0\n")
			.unwrap_or_else(|error| panic!("write fake linker: {error}"));
		let mut perms = fs::metadata(&linker)
			.unwrap_or_else(|error| panic!("stat fake linker: {error}"))
			.permissions();
		perms.set_mode(0o755);
		fs::set_permissions(&linker, perms)
			.unwrap_or_else(|error| panic!("chmod fake linker: {error}"));

		(cargo, linker)
	}

	/// Drive `build_project_upstream_with` in-process with fake binaries so
	/// the whole function body — preflight, cargo invocation, retry loop,
	/// artifact discovery, and publication — runs under coverage
	/// instrumentation.
	#[test]
	#[cfg(unix)]
	fn upstream_build_publishes_the_cdylib_and_idl() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let fake_dir = temp.path().join("fake");
		fs::create_dir_all(&fake_dir).unwrap_or_else(|error| panic!("fake dir: {error}"));
		let (cargo, linker) = fake_upstream_binaries(&fake_dir);
		let project_dir = temp.path().join("project");
		let project = upstream_fixture(&project_dir);

		// The fixture's Project::discover already ran with the real cargo; the
		// build itself uses the fake, which fabricates the expected artifact
		// at the discover-time target directory.
		let target_dir = project.target_dir.clone();

		let output = build_project_upstream_with(
			&project,
			&BuildOptions::for_project(&project_dir),
			cargo.as_os_str(),
			linker.as_os_str(),
		)
		.unwrap_or_else(|error| panic!("upstream build should succeed: {error}"));

		assert!(
			target_dir.join("deploy/upstream_test.so").is_file(),
			"expected the upstream artifact to be published to target/deploy"
		);
		assert!(
			target_dir.join("idl/upstream_test.json").is_file(),
			"expected the IDL next to the deployed artifact"
		);
		assert!(output.sbf_artifact.ends_with("upstream_test.so"));
	}

	/// The upstream build reports a `MissingSbpfLinker` error when the
	/// configured binary cannot be spawned.
	#[test]
	#[cfg(unix)]
	fn upstream_build_fails_when_the_linker_is_missing() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let project_dir = temp.path().join("project");
		let project = upstream_fixture(&project_dir);

		let missing_linker = temp.path().join("nonexistent-sbpf-linker");
		let error = build_project_upstream_with(
			&project,
			&BuildOptions::for_project(project_dir),
			OsString::from("cargo").as_os_str(),
			missing_linker.as_os_str(),
		)
		.expect_err("missing sbpf-linker should fail the preflight");

		assert!(matches!(error, BuildError::MissingSbpfLinker { .. }));
	}

	/// The upstream build retries with `--export=<symbol>` when cargo reports
	/// the linker's missing-libcall diagnostic, then succeeds.
	#[test]
	#[cfg(unix)]
	fn upstream_build_retries_with_the_reported_export_symbol() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let fake_dir = temp.path().join("fake");
		fs::create_dir_all(&fake_dir).unwrap_or_else(|error| panic!("fake dir: {error}"));
		let (cargo, linker) = fake_upstream_binaries(&fake_dir);
		// Wrap the fake cargo to fail on the first invocation with the
		// sbpf-linker missing-export diagnostic, then delegate.
		let retry_cargo = fake_dir.join("retry-cargo.sh");
		fs::write(
			&retry_cargo,
			format!(
				r#"#!/usr/bin/env bash
if [[ ! -f "{sentinel}" ]]; then
  touch "{sentinel}"
  printf 'error: linking with `sbpf-linker` failed: exit status: 1\n' >&2
  printf '  = note: Error: Symbol __udivti3 is missing. Export it with the `--export=__udivti3` flag.\n' >&2
  exit 1
fi
exec "{cargo}" "$@"
"#,
				sentinel = fake_dir.join("first-attempt.sentinel").display(),
				cargo = cargo.display(),
			),
		)
		.unwrap_or_else(|error| panic!("write retry cargo: {error}"));
		let mut perms = fs::metadata(&retry_cargo)
			.unwrap_or_else(|error| panic!("stat retry cargo: {error}"))
			.permissions();
		perms.set_mode(0o755);
		fs::set_permissions(&retry_cargo, perms)
			.unwrap_or_else(|error| panic!("chmod retry cargo: {error}"));

		let project_dir = temp.path().join("project");
		let project = upstream_fixture(&project_dir);
		let target_dir = project.target_dir.clone();

		let output = build_project_upstream_with(
			&project,
			&BuildOptions::for_project(project_dir),
			retry_cargo.as_os_str(),
			linker.as_os_str(),
		)
		.unwrap_or_else(|error| panic!("upstream retry should succeed: {error}"));

		assert!(
			target_dir.join("deploy/upstream_test.so").is_file(),
			"expected the artifact after the retry"
		);
	}

	/// The upstream build surfaces a `MissingArtifact` error when cargo
	/// succeeds but the cdylib is not at the expected path.
	#[test]
	#[cfg(unix)]
	fn upstream_build_reports_a_missing_artifact() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let fake_dir = temp.path().join("fake");
		fs::create_dir_all(&fake_dir).unwrap_or_else(|error| panic!("fake dir: {error}"));
		// A no-op cargo that exits 0 without producing anything.
		let no_op_cargo = fake_dir.join("no-op-cargo.sh");
		fs::write(&no_op_cargo, "#!/usr/bin/env bash\nexit 0\n")
			.unwrap_or_else(|error| panic!("write no-op cargo: {error}"));
		let mut perms = fs::metadata(&no_op_cargo)
			.unwrap_or_else(|error| panic!("stat no-op cargo: {error}"))
			.permissions();
		perms.set_mode(0o755);
		fs::set_permissions(&no_op_cargo, perms)
			.unwrap_or_else(|error| panic!("chmod no-op cargo: {error}"));

		let linker = fake_dir.join("fake-sbpf-linker.sh");
		fs::write(&linker, "#!/usr/bin/env bash\nexit 0\n")
			.unwrap_or_else(|error| panic!("write fake linker: {error}"));
		let mut perms = fs::metadata(&linker)
			.unwrap_or_else(|error| panic!("stat fake linker: {error}"))
			.permissions();
		perms.set_mode(0o755);
		fs::set_permissions(&linker, perms)
			.unwrap_or_else(|error| panic!("chmod fake linker: {error}"));

		let project_dir = temp.path().join("project");
		let project = upstream_fixture(&project_dir);
		let target_dir = project.target_dir.clone();

		let error = build_project_upstream_with(
			&project,
			&BuildOptions::for_project(project_dir),
			no_op_cargo.as_os_str(),
			linker.as_os_str(),
		)
		.expect_err("no-op cargo should leave the artifact missing");

		assert!(matches!(error, BuildError::MissingArtifact { .. }));
	}

	// The routing from `build_with_measurements` through the env-reading
	// wrapper (`build_project_upstream` → `sbpf_linker_command`) is exercised
	// end-to-end by `upstream_build_drives_the_upstream_recipe` in
	// `tests/upstream_build_command.rs`, which spawns the CLI binary with the
	// CARGO and PINA_SBPF_LINKER environment variables set on the child — the
	// only safe way to cover env-var readers, since Rust marks `set_var`
	// unsafe for multithreaded processes.

	/// The upstream build surfaces a `CargoFailed` error when cargo exits
	/// nonzero without a missing-export diagnostic to retry with.
	#[test]
	#[cfg(unix)]
	fn upstream_build_fails_on_a_non_retryable_cargo_error() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let fake_dir = temp.path().join("fake");
		fs::create_dir_all(&fake_dir).unwrap_or_else(|error| panic!("fake dir: {error}"));
		let failing_cargo = fake_dir.join("failing-cargo.sh");
		fs::write(
			&failing_cargo,
			"#!/usr/bin/env bash\nprintf 'error: unresolved dependency\\n' >&2\nexit 1\n",
		)
		.unwrap_or_else(|error| panic!("write failing cargo: {error}"));
		let mut perms = fs::metadata(&failing_cargo)
			.unwrap_or_else(|error| panic!("stat failing cargo: {error}"))
			.permissions();
		perms.set_mode(0o755);
		fs::set_permissions(&failing_cargo, perms)
			.unwrap_or_else(|error| panic!("chmod failing cargo: {error}"));

		let linker = fake_dir.join("fake-sbpf-linker.sh");
		fs::write(&linker, "#!/usr/bin/env bash\nexit 0\n")
			.unwrap_or_else(|error| panic!("write fake linker: {error}"));
		let mut perms = fs::metadata(&linker)
			.unwrap_or_else(|error| panic!("stat fake linker: {error}"))
			.permissions();
		perms.set_mode(0o755);
		fs::set_permissions(&linker, perms)
			.unwrap_or_else(|error| panic!("chmod fake linker: {error}"));

		let project_dir = temp.path().join("project");
		let project = upstream_fixture(&project_dir);
		let target_dir = project.target_dir.clone();

		let error = build_project_upstream_with(
			&project,
			&BuildOptions::for_project(project_dir),
			failing_cargo.as_os_str(),
			linker.as_os_str(),
		)
		.expect_err("a non-retryable cargo error should surface");

		assert!(matches!(error, BuildError::CargoFailed { .. }));
	}

	#[test]
	#[cfg(unix)]
	fn upstream_build_fails_on_silent_llvm_stack_overflow() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let fake_dir = temp.path().join("fake");
		fs::create_dir_all(&fake_dir).unwrap_or_else(|error| panic!("fake dir: {error}"));
		let (cargo, linker) = fake_upstream_binaries(&fake_dir);
		let overflow_cargo = fake_dir.join("overflow-cargo.sh");
		fs::write(
			&overflow_cargo,
			format!(
				"#!/usr/bin/env bash\nprintf 'Error: Function entrypoint overflows the maximum \
				 allowed frame space by accessing an offset 1088 bytes greater than the maximum \
				 of 4096. Estimated function frame size: 5184 bytes.\\n' >&2\nexec \"{}\" \"$@\"\n",
				cargo.display()
			),
		)
		.expect("write overflow cargo");
		let mut perms = fs::metadata(&overflow_cargo)
			.expect("stat overflow cargo")
			.permissions();
		perms.set_mode(0o755);
		fs::set_permissions(&overflow_cargo, perms).expect("chmod overflow cargo");

		let project_dir = temp.path().join("project");
		let project = upstream_fixture(&project_dir);
		let err = build_project_upstream_with(
			&project,
			&BuildOptions::for_project(project_dir),
			overflow_cargo.as_os_str(),
			linker.as_os_str(),
		)
		.expect_err("silent LLVM stack overflow must fail build");
		assert!(matches!(
			err,
			BuildError::StackFrameOverflow { limit: 4096, .. }
		));
	}

	#[test]
	fn build_requires_checked_migration_history() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		fs::create_dir_all(temp.path().join("src")).expect("create source");
		fs::write(
			temp.path().join("Cargo.toml"),
			"[package]\nname = \"migration-build\"\nversion = \"0.0.0\"\nedition = \
			 \"2024\"\n[lib]\npath = \"src/lib.rs\"\n",
		)
		.unwrap_or_else(|error| panic!("write manifest: {error}"));
		fs::write(
			temp.path().join("src/lib.rs"),
			"use pina::*;\ndeclare_id!(\"GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS\");\n#\
			 [discriminator]\nenum Kind { State = 1 }\n#[account(discriminator = Kind::State, \
			 migrations)]\nstruct State { value: u64 }\n",
		)
		.unwrap_or_else(|error| panic!("write source: {error}"));
		let project = Project::discover(temp.path())
			.unwrap_or_else(|error| panic!("discover fixture: {error}"));

		assert!(matches!(
			check_migrations_for_build(&project),
			Err(BuildError::Migration(
				crate::migrations::MigrationError::MissingSnapshot { .. }
			))
		));
	}

	#[test]
	fn publication_replaces_both_outputs_repeatedly() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let idl = temp.path().join("program.json");
		let compiler = temp.path().join("compiler.so");
		let artifact = temp.path().join("program.so");
		let lock = temp.path().join("build.lock");
		fs::write(&compiler, b"first artifact")
			.unwrap_or_else(|error| panic!("failed to write compiler artifact: {error}"));

		publish_outputs(&lock, &idl, b"first idl", &compiler, &artifact)
			.unwrap_or_else(|error| panic!("initial publish failed: {error}"));
		fs::write(&compiler, b"second artifact")
			.unwrap_or_else(|error| panic!("failed to replace compiler artifact: {error}"));
		publish_outputs(&lock, &idl, b"second idl", &compiler, &artifact)
			.unwrap_or_else(|error| panic!("repeat publish failed: {error}"));

		assert_eq!(fs::read(&idl).unwrap_or_default(), b"second idl");
		assert_eq!(fs::read(&artifact).unwrap_or_default(), b"second artifact");
	}

	#[test]
	fn publication_lock_excludes_another_publisher() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let lock_path = temp.path().join("build.lock");
		let first = acquire_publication_lock(&lock_path)
			.unwrap_or_else(|error| panic!("failed to acquire first lock: {error}"));
		let second = OpenOptions::new()
			.read(true)
			.write(true)
			.open(&lock_path)
			.unwrap_or_else(|error| panic!("failed to open second lock handle: {error}"));

		assert!(fs2::FileExt::try_lock_exclusive(&second).is_err());
		drop(first);
		fs2::FileExt::try_lock_exclusive(&second)
			.unwrap_or_else(|error| panic!("lock should be released: {error}"));
	}

	#[test]
	fn publication_lock_errors_preserve_the_lock_path() {
		let error = acquire_publication_lock(Path::new("missing-parent/build.lock"))
			.expect_err("missing lock parent should fail");
		assert!(matches!(error, BuildError::LockPublication { .. }));

		let error = publication_lock_error(
			Path::new("build.lock"),
			std::io::Error::other("lock failure"),
		);
		assert!(error.to_string().contains("build.lock"));
	}

	#[test]
	fn publication_reports_staging_and_destination_errors() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let idl = temp.path().join("program.json");
		let artifact = temp.path().join("program.so");
		let missing = temp.path().join("missing.so");
		let lock = temp.path().join("build.lock");
		assert!(matches!(
			publish_outputs(&lock, &idl, b"idl", &missing, &artifact),
			Err(BuildError::StageArtifact { .. })
		));

		let compiler = temp.path().join("compiler.so");
		fs::write(&compiler, b"artifact")
			.unwrap_or_else(|error| panic!("failed to write compiler artifact: {error}"));
		let missing_parent = temp.path().join("missing/program.so");
		assert!(matches!(
			publish_outputs(&lock, &idl, b"idl", &compiler, &missing_parent),
			Err(BuildError::StageArtifact { .. })
		));

		let idl_missing_parent = temp.path().join("idl/program.json");
		assert!(matches!(
			publish_outputs(&lock, &idl_missing_parent, b"idl", &compiler, &artifact),
			Err(BuildError::WriteIdl { .. })
		));

		let compiler_directory = temp.path().join("compiler-directory");
		fs::create_dir(&compiler_directory)
			.unwrap_or_else(|error| panic!("failed to create compiler directory: {error}"));
		assert!(matches!(
			publish_outputs(&lock, &idl, b"idl", &compiler_directory, &artifact),
			Err(BuildError::StageArtifact { .. })
		));
	}

	#[test]
	fn publication_rolls_back_the_idl_when_artifact_commit_fails() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let idl = temp.path().join("program.json");
		let compiler = temp.path().join("compiler.so");
		let artifact = temp.path().join("artifact-directory");
		let lock = temp.path().join("build.lock");
		fs::write(&idl, b"previous idl")
			.unwrap_or_else(|error| panic!("failed to write previous IDL: {error}"));
		fs::write(&compiler, b"artifact")
			.unwrap_or_else(|error| panic!("failed to write compiler artifact: {error}"));
		fs::create_dir(&artifact)
			.unwrap_or_else(|error| panic!("failed to create artifact directory: {error}"));

		let error = publish_outputs(&lock, &idl, b"new idl", &compiler, &artifact)
			.expect_err("publishing over a directory should fail");

		assert!(matches!(error, BuildError::PublishArtifact { .. }));
		assert_eq!(fs::read(&idl).unwrap_or_default(), b"previous idl");
	}

	#[test]
	fn restore_idl_handles_present_absent_and_missing_previous_outputs() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let idl = temp.path().join("program.json");
		fs::write(&idl, b"current")
			.unwrap_or_else(|error| panic!("failed to write current IDL: {error}"));

		restore_idl(&idl, Some(b"previous"))
			.unwrap_or_else(|error| panic!("failed to restore previous IDL: {error}"));
		assert_eq!(fs::read(&idl).unwrap_or_default(), b"previous");
		restore_idl(&idl, None).unwrap_or_else(|error| panic!("failed to remove new IDL: {error}"));
		assert!(!idl.exists());
		restore_idl(&idl, None)
			.unwrap_or_else(|error| panic!("missing IDL should already be restored: {error}"));

		let directory = temp.path().join("directory");
		fs::create_dir(&directory)
			.unwrap_or_else(|error| panic!("failed to create directory: {error}"));
		assert!(restore_idl(&directory, None).is_err());
	}

	#[test]
	fn publication_rejects_an_unreadable_existing_idl() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let idl = temp.path().join("idl-directory");
		let compiler = temp.path().join("compiler.so");
		let artifact = temp.path().join("program.so");
		let lock = temp.path().join("build.lock");
		fs::create_dir(&idl)
			.unwrap_or_else(|error| panic!("failed to create IDL directory: {error}"));
		fs::write(&compiler, b"artifact")
			.unwrap_or_else(|error| panic!("failed to write compiler artifact: {error}"));

		assert!(matches!(
			publish_outputs(&lock, &idl, b"idl", &compiler, &artifact),
			Err(BuildError::ReadPreviousIdl { .. })
		));
	}

	#[test]
	fn publication_error_helpers_preserve_context() {
		let write = write_idl_error(Path::new("program.json"), std::io::Error::other("write"));
		assert!(matches!(write, BuildError::WriteIdl { .. }));
		let rollback = rollback_idl_error(
			Path::new("program.json"),
			std::io::Error::other("publish"),
			std::io::Error::other("rollback"),
		);
		assert!(matches!(rollback, BuildError::RollbackIdl { .. }));

		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let directory = temp.path().join("idl-directory");
		fs::create_dir(&directory)
			.unwrap_or_else(|error| panic!("failed to create IDL directory: {error}"));
		let rollback = handle_publish_failure(
			&directory,
			Path::new("program.so"),
			None,
			std::io::Error::other("publish"),
		);
		assert!(matches!(rollback, BuildError::RollbackIdl { .. }));
	}

	#[test]
	fn idl_serialization_error_preserves_package_context() {
		let error = serialize_idl_error(
			"counter",
			serde_json::Error::io(std::io::Error::other("serializer failure")),
		);

		assert!(matches!(error, BuildError::SerializeIdl { .. }));
		assert!(error.to_string().contains("counter"));
	}

	fn discover_fixture_with_crate_types(name: &str, crate_types: &str) -> (TempDir, Project) {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		fs::create_dir_all(temp.path().join("src"))
			.unwrap_or_else(|error| panic!("create source: {error}"));
		fs::write(
			temp.path().join("Cargo.toml"),
			format!(
				"[package]\nname = \"{name}\"\nversion = \"0.0.0\"\nedition = \
				 \"2024\"\n[lib]\ncrate-type = [{crate_types}]\npath = \"src/lib.rs\"\n"
			),
		)
		.unwrap_or_else(|error| panic!("write manifest: {error}"));
		fs::write(temp.path().join("src/lib.rs"), "")
			.unwrap_or_else(|error| panic!("write source: {error}"));
		let project = Project::discover(temp.path())
			.unwrap_or_else(|error| panic!("discover fixture: {error}"));
		(temp, project)
	}

	fn build_args_for(project: &Project, size_profile: SizeProfile) -> Vec<String> {
		let manifest_path = project.program_dir.join("Cargo.toml");
		let options = BuildOptions {
			project_dir: project.root.clone(),
			size_profile,
			..BuildOptions::default()
		};
		build_sbf_args(
			project,
			&manifest_path,
			"bpf-entrypoint",
			&options,
			&project.target_dir.join("sbf-build"),
		)
		.into_iter()
		.map(|argument| argument.to_string_lossy().into_owned())
		.collect()
	}

	#[test]
	fn build_args_request_lto_for_cdylib_only_programs() {
		let (_temp, project) =
			discover_fixture_with_crate_types("lto-cdylib-fixture", "\"cdylib\"");

		assert!(library_supports_lto(&project));
		let args = build_args_for(&project, SizeProfile::Production);
		assert!(args.contains(&"--lto".to_owned()));

		let args = build_args_for(&project, SizeProfile::Compact);
		assert!(args.contains(&"--lto".to_owned()));

		let args = build_args_for(&project, SizeProfile::None);
		assert!(!args.contains(&"--lto".to_owned()));
		assert_eq!(
			args.iter()
				.position(|argument| argument == "--arch")
				.map(|index| args.get(index + 1).map(String::as_str)),
			Some(Some("v3"))
		);
	}

	#[test]
	fn build_args_omit_lto_for_dual_crate_type_programs() {
		let (_temp, project) =
			discover_fixture_with_crate_types("lto-dual-fixture", "\"cdylib\", \"lib\"");

		assert!(!library_supports_lto(&project));
		let args = build_args_for(&project, SizeProfile::Production);
		assert!(!args.contains(&"--lto".to_owned()));
	}

	#[test]
	fn line_tables_request_dwarf_and_an_unstripped_linker_output() {
		let mut command = Command::new("cargo");
		apply_line_tables(&mut command);
		let env: Vec<(String, Option<String>)> = command
			.get_envs()
			.map(|(key, value)| {
				(
					key.to_string_lossy().into_owned(),
					value.map(|value| value.to_string_lossy().into_owned()),
				)
			})
			.collect();

		assert_eq!(
			env,
			[
				(
					"CARGO_PROFILE_RELEASE_DEBUG".to_owned(),
					Some("line-tables-only".to_owned())
				),
				(
					"CARGO_PROFILE_RELEASE_STRIP".to_owned(),
					Some("none".to_owned())
				),
			]
		);
	}

	#[test]
	fn unstripped_artifact_finds_the_linker_output() {
		let (temp, mut project) =
			discover_fixture_with_crate_types("unstripped-fixture", "\"cdylib\"");
		// An ambient CARGO_TARGET_DIR (such as llvm-cov's) must not be touched.
		project.target_dir = temp.path().join("target");
		assert_eq!(unstripped_artifact(&project), None);

		let release = project.target_dir.join("sbpf-solana-solana/release");
		fs::create_dir_all(&release).unwrap_or_else(|error| panic!("create release: {error}"));
		let artifact = release.join(format!("{}.so", project.library_name));
		fs::write(&artifact, b"elf").unwrap_or_else(|error| panic!("write artifact: {error}"));

		assert_eq!(unstripped_artifact(&project), Some(artifact));

		let v3 = project.target_dir.join("sbpfv3-solana-solana/release");
		fs::create_dir_all(&v3).unwrap_or_else(|error| panic!("create v3 release: {error}"));
		let v3_artifact = v3.join(format!("{}.so", project.library_name));
		fs::write(&v3_artifact, b"v3").unwrap_or_else(|error| panic!("write v3 artifact: {error}"));
		assert_eq!(unstripped_artifact(&project), Some(v3_artifact));
	}

	fn profile_env_for(size_profile: SizeProfile) -> Vec<(String, String)> {
		profile_env_with_manifest(size_profile, None)
	}

	fn profile_env_with_manifest(
		size_profile: SizeProfile,
		manifest_overflow_checks: Option<bool>,
	) -> Vec<(String, String)> {
		let options = BuildOptions {
			size_profile,
			..BuildOptions::default()
		};
		let declared = DeclaredReleaseProfile {
			overflow_checks: manifest_overflow_checks,
			..DeclaredReleaseProfile::default()
		};
		let mut command = Command::new("cargo");
		apply_size_profile_with_rustflags(&mut command, &options, declared, None);
		command
			.get_envs()
			.map(|(key, value)| {
				(
					key.to_string_lossy().into_owned(),
					value
						.map(|value| value.to_string_lossy().into_owned())
						.unwrap_or_default(),
				)
			})
			.collect()
	}

	#[test]
	fn size_profile_sets_lto_codegen_units_and_opt_level() {
		let env = profile_env_for(SizeProfile::Production);
		let lookup = |key: &str| {
			env.iter()
				.find(|(name, _)| name == key)
				.map(|(_, value)| value.clone())
		};

		assert_eq!(lookup("CARGO_PROFILE_RELEASE_LTO").as_deref(), Some("fat"));
		assert_eq!(
			lookup("CARGO_PROFILE_RELEASE_CODEGEN_UNITS").as_deref(),
			Some("1")
		);
		assert_eq!(
			lookup("CARGO_PROFILE_RELEASE_OPT_LEVEL").as_deref(),
			Some("3")
		);
		// Overflow checks stay off unless the caller opts in.
		assert_eq!(
			lookup("CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS").as_deref(),
			Some("false")
		);
	}

	#[test]
	fn compact_profile_uses_opt_level_3_panic_abort_and_appends_rustflags() {
		let options = BuildOptions {
			size_profile: SizeProfile::Compact,
			..BuildOptions::default()
		};
		let mut fresh = Command::new("cargo");
		apply_size_profile_with_rustflags(
			&mut fresh,
			&options,
			DeclaredReleaseProfile::default(),
			None,
		);
		let lookup = |cmd: &Command, key: &str| {
			cmd.get_envs()
				.find(|(name, _)| *name == OsStr::new(key))
				.and_then(|(_, val)| val)
				.map(|val| val.to_string_lossy().into_owned())
		};
		assert_eq!(
			lookup(&fresh, "CARGO_PROFILE_RELEASE_OPT_LEVEL").as_deref(),
			Some("3")
		);
		assert_eq!(
			lookup(&fresh, "CARGO_PROFILE_RELEASE_LTO").as_deref(),
			Some("fat")
		);
		assert_eq!(
			lookup(&fresh, "CARGO_PROFILE_RELEASE_CODEGEN_UNITS").as_deref(),
			Some("1")
		);
		assert_eq!(
			lookup(&fresh, "CARGO_PROFILE_RELEASE_PANIC").as_deref(),
			Some("abort")
		);
		assert_eq!(
			lookup(&fresh, "RUSTFLAGS").as_deref(),
			Some(COMPACT_RUSTFLAGS)
		);

		let mut appended = Command::new("cargo");
		apply_size_profile_with_rustflags(
			&mut appended,
			&options,
			DeclaredReleaseProfile::default(),
			Some(OsStr::new("-C target-cpu=v3")),
		);
		assert_eq!(
			lookup(&appended, "RUSTFLAGS").as_deref(),
			Some(format!("-C target-cpu=v3 {COMPACT_RUSTFLAGS}").as_str())
		);
	}

	#[test]
	fn overflow_checks_flag_restores_the_safety_check() {
		let env = profile_env_for(SizeProfile::ProductionWithOverflowChecks);
		let overflow = env
			.iter()
			.find(|(name, _)| name == "CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS")
			.map(|(_, value)| value.clone());

		assert_eq!(overflow.as_deref(), Some("true"));
	}

	#[test]
	fn size_profile_none_leaves_every_override_unset() {
		let env = profile_env_for(SizeProfile::None);

		assert!(env.is_empty());
	}

	#[test]
	fn production_without_lto_disables_lto_and_keeps_the_rest() {
		let env = profile_env_for(SizeProfile::ProductionWithoutLto);
		let lookup = |key: &str| {
			env.iter()
				.find(|(name, _)| name == key)
				.map(|(_, value)| value.clone())
		};

		// A manifest that declares `lto = "fat"` must still be overridden, so
		// the profile sets it explicitly rather than omitting the variable.
		assert_eq!(
			lookup("CARGO_PROFILE_RELEASE_LTO").as_deref(),
			Some("false")
		);
		assert_eq!(
			lookup("CARGO_PROFILE_RELEASE_CODEGEN_UNITS").as_deref(),
			Some("1")
		);
		assert_eq!(
			lookup("CARGO_PROFILE_RELEASE_OPT_LEVEL").as_deref(),
			Some("3")
		);
		assert_eq!(
			lookup("CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS").as_deref(),
			Some("false")
		);
	}

	#[test]
	fn manifest_overflow_checks_opt_in_outranks_the_size_profile() {
		let env = profile_env_with_manifest(SizeProfile::Production, Some(true));
		let lookup = |key: &str| {
			env.iter()
				.find(|(name, _)| name == key)
				.map(|(_, value)| value.clone())
		};

		// The manifest explicitly asks for overflow checks, so the profile keeps
		// them on: env overrides beat `[profile.release]`, and silently wrapping
		// arithmetic the manifest opted into would be a semantic change.
		assert_eq!(
			lookup("CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS").as_deref(),
			Some("true")
		);
		// The pure size knobs still apply.
		assert_eq!(lookup("CARGO_PROFILE_RELEASE_LTO").as_deref(), Some("fat"));
	}

	#[test]
	fn manifest_overflow_checks_opt_out_matches_the_size_profile() {
		let env = profile_env_with_manifest(SizeProfile::Production, Some(false));
		let lookup = |key: &str| {
			env.iter()
				.find(|(name, _)| name == key)
				.map(|(_, value)| value.clone())
		};

		assert_eq!(
			lookup("CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS").as_deref(),
			Some("false")
		);
	}

	#[test]
	fn silent_manifest_leaves_the_size_profile_in_charge() {
		let env = profile_env_with_manifest(SizeProfile::Production, None);
		let lookup = |key: &str| {
			env.iter()
				.find(|(name, _)| name == key)
				.map(|(_, value)| value.clone())
		};

		assert_eq!(
			lookup("CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS").as_deref(),
			Some("false")
		);
	}

	#[test]
	fn explicit_overflow_checks_flag_still_wins_over_a_silent_manifest() {
		let env = profile_env_with_manifest(SizeProfile::ProductionWithOverflowChecks, Some(false));
		let lookup = |key: &str| {
			env.iter()
				.find(|(name, _)| name == key)
				.map(|(_, value)| value.clone())
		};

		assert_eq!(
			lookup("CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS").as_deref(),
			Some("true")
		);
	}

	#[test]
	fn manifest_overflow_checks_reads_the_workspace_release_profile() {
		let (_temp, project) = discover_workspace_fixture(
			"overflow-manifest-fixture",
			"[profile.release]\noverflow-checks = true\n",
		);

		assert_eq!(
			declared_release_profile(&project).overflow_checks,
			Some(true)
		);
	}

	#[test]
	fn manifest_overflow_checks_ignores_a_program_local_release_profile() {
		let (_temp, project) = discover_workspace_fixture("overflow-program-fixture", "");
		// Cargo applies `[profile]` tables from the workspace root only, so a
		// program-local table must not be mistaken for a manifest opt-in.
		fs::write(
			project.program_dir.join("Cargo.toml"),
			"[package]\nname = \"overflow-program-fixture\"\nversion = \"0.0.0\"\nedition = \
			 \"2024\"\n[lib]\ncrate-type = [\"cdylib\"]\npath = \
			 \"src/lib.rs\"\n\n[profile.release]\noverflow-checks = true\n",
		)
		.unwrap_or_else(|error| panic!("write program manifest: {error}"));

		assert_eq!(declared_release_profile(&project).overflow_checks, None);
	}

	#[test]
	fn manifest_overflow_checks_is_none_without_a_release_profile() {
		let (_temp, project) = discover_workspace_fixture("silent-manifest-fixture", "");

		assert_eq!(declared_release_profile(&project).overflow_checks, None);
	}

	#[test]
	fn declared_profile_reads_every_size_setting() {
		let (_temp, project) = discover_workspace_fixture(
			"declared-profile-fixture",
			"[profile.release]\nlto = \"fat\"\ncodegen-units = 1\noverflow-checks = false\n\
			 panic = \"abort\"\n",
		);

		assert_eq!(
			declared_release_profile(&project),
			DeclaredReleaseProfile {
				lto: Some(true),
				codegen_units: Some(1),
				opt_level: None,
				overflow_checks: Some(false),
				panic_abort: Some(true),
			}
		);
	}

	#[test]
	fn declared_profile_parses_string_opt_levels_and_warns_on_s_and_z() {
		let (_ts, s_proj) = discover_workspace_fixture(
			"opt-level-s-fixture",
			"[profile.release]\nopt-level = \"s\"\n",
		);
		let s_profile = declared_release_profile(&s_proj);
		assert_eq!(s_profile.opt_level, Some(OptLevel::Size));
		assert!(
			opt_level_size_warning(s_profile.opt_level)
				.is_some_and(|warning| warning.contains("opt-level = 3"))
		);

		let (_tz, z_proj) = discover_workspace_fixture(
			"opt-level-z-fixture",
			"[profile.release]\nopt-level = \"z\"\n",
		);
		let z_profile = declared_release_profile(&z_proj);
		assert_eq!(z_profile.opt_level, Some(OptLevel::MinSize));
		assert!(
			opt_level_size_warning(z_profile.opt_level)
				.is_some_and(|warning| warning.contains("opt-level = 3"))
		);

		let (_t3, str_num_proj) = discover_workspace_fixture(
			"opt-level-str3-fixture",
			"[profile.release]\nopt-level = \"3\"\n",
		);
		let num_profile = declared_release_profile(&str_num_proj);
		assert_eq!(num_profile.opt_level, Some(OptLevel::Level(3)));
		assert_eq!(opt_level_size_warning(num_profile.opt_level), None);
		assert_eq!(parse_opt_level(&toml::Value::Boolean(true)), None);
		assert_eq!(
			str_num_proj.build_config().ok(),
			Some(crate::project::BuildConfig::default())
		);
	}

	#[test]
	fn verified_build_diverges_when_the_manifest_lacks_the_size_profile() {
		// The manifest `pina init` writes declares the whole profile, so a
		// verified build reproduces the ordinary artifact.
		assert_eq!(
			verified_profile_divergence_for(
				DeclaredReleaseProfile {
					lto: Some(true),
					codegen_units: Some(1),
					opt_level: Some(OptLevel::Level(3)),
					overflow_checks: Some(false),
					panic_abort: Some(true),
				},
				SizeProfile::Production,
				false,
			),
			None
		);

		// A silent manifest cannot reproduce the production profile.
		assert!(
			verified_profile_divergence_for(
				DeclaredReleaseProfile::default(),
				SizeProfile::Production,
				false,
			)
			.is_some()
		);

		// `--no-size-profile` never diverges: it asks for the manifest as-is.
		assert_eq!(
			verified_profile_divergence_for(
				DeclaredReleaseProfile::default(),
				SizeProfile::None,
				false,
			),
			None
		);

		// A manifest that keeps overflow checks on agrees with the ordinary
		// build, which honours the manifest over the profile's override.
		assert_eq!(
			verified_profile_divergence_for(
				DeclaredReleaseProfile {
					lto: Some(true),
					codegen_units: Some(1),
					opt_level: Some(OptLevel::Level(3)),
					overflow_checks: Some(true),
					panic_abort: None,
				},
				SizeProfile::Production,
				false,
			),
			None
		);

		// The `--overflow-checks` flag turns checks on for the ordinary build
		// even under a silent manifest, so the verified build diverges.
		assert!(
			verified_profile_divergence_for(
				DeclaredReleaseProfile::default(),
				SizeProfile::ProductionWithOverflowChecks,
				false,
			)
			.is_some()
		);

		// `--no-lto` turns LTO off for the ordinary build even when the
		// manifest enables it, so the verified build diverges.
		assert!(
			verified_profile_divergence_for(
				DeclaredReleaseProfile {
					lto: Some(true),
					codegen_units: Some(1),
					opt_level: Some(OptLevel::Level(3)),
					overflow_checks: Some(false),
					panic_abort: None,
				},
				SizeProfile::ProductionWithoutLto,
				false,
			)
			.is_some()
		);

		// Compact profile diverges under legacy solana-verify, requires `panic = "abort"`
		// under native verification, and matches cleanly when manifest declares it.
		let conforming_compact = DeclaredReleaseProfile {
			lto: Some(true),
			codegen_units: Some(1),
			opt_level: Some(OptLevel::Level(3)),
			overflow_checks: Some(false),
			panic_abort: Some(true),
		};
		assert!(
			verified_profile_divergence_for(conforming_compact, SizeProfile::Compact, false)
				.is_some()
		);
		assert_eq!(
			verified_profile_divergence_for(conforming_compact, SizeProfile::Compact, true),
			None
		);
		assert!(
			verified_profile_divergence_for(
				DeclaredReleaseProfile {
					panic_abort: None,
					..conforming_compact
				},
				SizeProfile::Compact,
				true,
			)
			.is_some()
		);
	}

	#[test]
	fn lto_string_off_is_not_treated_as_enabled() {
		let (_temp, project) = discover_workspace_fixture(
			"lto-off-fixture",
			"[profile.release]\nlto = \"off\"\ncodegen-units = 1\noverflow-checks = false\n",
		);

		let declared = declared_release_profile(&project);
		assert_eq!(declared.lto, Some(false));
		assert!(
			verified_profile_divergence_for(declared, SizeProfile::Production, false).is_some(),
			"fat LTO requested but the manifest disables it"
		);
	}

	#[test]
	fn a_non_default_opt_level_diverges_from_the_profile() {
		// The profile compiles at opt-level 3; a manifest pinned to `2` builds
		// the verified artifact with different codegen.
		let (_temp, project) = discover_workspace_fixture(
			"opt-level-fixture",
			"[profile.release]\nlto = \"fat\"\ncodegen-units = 1\nopt-level = 2\noverflow-checks \
			 = false\n",
		);

		assert!(
			verified_profile_divergence_for(
				declared_release_profile(&project),
				SizeProfile::Production,
				false,
			)
			.is_some()
		);
	}

	#[test]
	fn lto_named_modes_count_as_enabled() {
		// A named LTO mode other than the disabling spellings means LTO is on,
		// so the manifest already reproduces that part of the profile. A
		// malformed value never reaches here: `cargo metadata` rejects it while
		// the project is discovered.
		let (_named, named) = discover_workspace_fixture(
			"lto-named-fixture",
			"[profile.release]\nlto = \"thin\"\ncodegen-units = 1\noverflow-checks = false\n",
		);
		assert_eq!(declared_release_profile(&named).lto, Some(true));
		assert_eq!(
			verified_profile_divergence_for(
				declared_release_profile(&named),
				SizeProfile::Production,
				false,
			),
			None,
			"a named LTO mode and matching knobs reproduce the production profile"
		);
	}

	#[test]
	fn warning_paths_run_for_both_opt_in_and_divergence() {
		// The printers are reached only when a warning fires, so exercise both
		// so the guidance text is covered and cannot rot.
		warn_manifest_overflow_checks();

		let (_temp, project) = discover_workspace_fixture("warn-fixture", "");
		let warning = verified_profile_divergence_warning(
			&project,
			&BuildOptions {
				size_profile: SizeProfile::Production,
				..BuildOptions::default()
			},
			false,
		)
		.expect("silent manifest should warn on verified build");
		assert!(
			warning.contains("pina build --verify") && warning.contains("codegen-units"),
			"unexpected divergence warning: {warning}"
		);

		// A conforming manifest stays quiet rather than warning.
		let (_conforming, conforming) = discover_workspace_fixture(
			"quiet-fixture",
			"[profile.release]\nlto = \"fat\"\ncodegen-units = 1\noverflow-checks = false\n",
		);
		assert_eq!(
			verified_profile_divergence_for(
				declared_release_profile(&conforming),
				SizeProfile::Production,
				false,
			),
			None
		);
		assert_eq!(
			verified_profile_divergence_warning(
				&conforming,
				&BuildOptions {
					size_profile: SizeProfile::Production,
					..BuildOptions::default()
				},
				false,
			),
			None
		);
		assert_eq!(
			verified_profile_divergence_warning(
				&conforming,
				&BuildOptions {
					size_profile: SizeProfile::None,
					..BuildOptions::default()
				},
				false,
			),
			None
		);
	}

	#[test]
	fn stack_overflow_scanner_parses_single_line_multiline_and_estimated_only_diagnostics() {
		let mut scanner = StackOverflowScanner::default();
		scanner.scan_line("Compiling demo v0.1.0");
		scanner.scan_line(
			"Error: Function entrypoint overflows the maximum allowed frame space by accessing",
		);
		scanner.scan_line(
			"an offset 1088 bytes greater than the maximum of 4096. Estimated function frame \
			 size: 5184 bytes.",
		);
		scanner.scan_line(
			"Error: Function helper overflows the maximum allowed frame space by accessing an \
			 offset 64 bytes greater than the maximum of 4096. Estimated function frame size: \
			 4160 bytes.",
		);
		scanner.scan_line("Estimated function frame size: 4300 bytes.");
		scanner.scan_line("Error: Function no_size overflows the maximum allowed frame space");
		let records = scanner.into_records();
		assert_eq!(records.len(), 4);
		assert_eq!(records[0].function.as_deref(), Some("entrypoint"));
		assert_eq!(records[0].estimated_bytes, Some(5184));
		assert_eq!(records[1].function.as_deref(), Some("helper"));
		assert_eq!(records[1].estimated_bytes, Some(4160));
		assert_eq!(records[1].limit_bytes, Some(4096));
		assert_eq!(records[2].function, None);
		assert_eq!(records[2].estimated_bytes, Some(4300));
		assert_eq!(records[3].function.as_deref(), Some("no_size"));
		assert_eq!(records[3].estimated_bytes, None);

		let (summary, limit) = check_compiler_stack_overflows(&records, 4096, false)
			.expect_err("records above 4096 must fail");
		assert_eq!(limit, 4096);
		assert!(summary.contains("entrypoint (5184 bytes)"), "{summary}");
		assert!(summary.contains("helper (4160 bytes)"), "{summary}");
		assert!(summary.contains("<unknown> (4300 bytes)"), "{summary}");
		assert!(summary.contains("no_size"), "{summary}");

		// A raised --stack-limit (8192) allows 5184-byte LLVM diagnostics while still
		// rejecting records above 8192 or records without a parsed byte estimate.
		let known_only: Vec<StackOverflowRecord> = records
			.iter()
			.filter(|record| record.estimated_bytes.is_some())
			.cloned()
			.collect();
		assert!(check_compiler_stack_overflows(&known_only, 8192, false).is_ok());
		let (unknown_summary, unknown_limit) =
			check_compiler_stack_overflows(&records, 8192, false)
				.expect_err("unknown-size overflow must fail closed");
		assert_eq!(unknown_limit, 8192);
		assert_eq!(unknown_summary, "no_size");
		assert!(check_compiler_stack_overflows(&records, 4096, true).is_ok());
	}

	#[test]
	fn tee_and_scan_stderr_handles_non_utf8_bytes_and_propagates_read_errors() {
		struct FailingReader;
		impl std::io::Read for FailingReader {
			fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
				Err(std::io::Error::other("simulated pipe failure"))
			}
		}

		let raw = b"note \xff\xfe non-utf8\nError: Function big overflows the maximum allowed frame space by accessing an offset 1088 bytes greater than the maximum of 4096.\nEstimated function frame size: 5184 bytes.\n";
		let mut forwarded = Vec::new();
		let records =
			tee_and_scan_stderr(std::io::Cursor::new(&raw[..]), &mut forwarded).expect("tee ok");
		assert_eq!(forwarded, raw);
		assert_eq!(records.len(), 1);
		assert_eq!(records[0].function.as_deref(), Some("big"));
		assert_eq!(records[0].estimated_bytes, Some(5184));

		let err = tee_and_scan_stderr(FailingReader, &mut Vec::new())
			.expect_err("read failures must propagate instead of returning EOF");
		assert!(err.to_string().contains("simulated pipe failure"), "{err}");
	}

	#[test]
	#[cfg(unix)]
	fn spawn_and_tee_stderr_captures_silent_llvm_overflow_on_zero_exit() {
		let mut cmd = Command::new("/bin/sh");
		cmd.args([
			"-c",
			"printf 'Error: Function entrypoint overflows the maximum allowed frame space by \
			 accessing an offset 1088 bytes greater than the maximum of 4096. Estimated function \
			 frame size: 5184 bytes.\\n' >&2",
		]);
		let (status, records) =
			spawn_and_tee_stderr(&mut cmd).expect("spawn_and_tee_stderr failed");
		assert!(status.success());
		assert_eq!(records.len(), 1);
		assert_eq!(records[0].function.as_deref(), Some("entrypoint"));
		assert_eq!(records[0].estimated_bytes, Some(5184));
	}

	#[test]
	fn check_artifact_stack_frames_skips_stubs_warns_near_limit_and_fails_on_overflow() {
		use object::Architecture;
		use object::BinaryFormat;
		use object::Endianness;
		use object::SectionKind;
		use object::SymbolFlags;
		use object::SymbolKind;
		use object::SymbolScope;
		use object::write::Object;
		use object::write::Symbol;
		use object::write::SymbolSection;

		let make_stack_elf = |name: &str, neg_offset: i16| {
			let mut obj = Object::new(BinaryFormat::Elf, Architecture::Sbf, Endianness::Little);
			let section = obj.add_section(Vec::new(), b".text".to_vec(), SectionKind::Text);
			let off = neg_offset.to_le_bytes();
			let text = vec![
				0x7b, 0x1a, off[0], off[1], 0, 0, 0, 0, // stxdw [r10 + off], r1
				0x95, 0x00, 0x00, 0x00, 0, 0, 0, 0, // exit
			];
			obj.set_section_data(section, text, 8);
			obj.add_symbol(Symbol {
				name: name.as_bytes().to_vec(),
				value: 0,
				size: 16,
				kind: SymbolKind::Text,
				scope: SymbolScope::Dynamic,
				weak: false,
				section: SymbolSection::Section(section),
				flags: SymbolFlags::None,
			});
			obj.write().expect("write synthetic ELF")
		};

		let temp = TempDir::new().expect("temp dir failed");
		// Non-ELF test stubs are gracefully skipped.
		let stub = temp.path().join("stub.so");
		fs::write(&stub, b"fake-sbf").expect("write stub");
		assert!(check_artifact_stack_frames(&stub, None, 4096, false).is_ok());
		assert!(check_artifact_bytes_stack_frames(b"fake-sbf", &stub, 4096, false).is_ok());

		// Near-limit (3200 B >= 3072 B) warns and passes.
		let warn_so = temp.path().join("warn.so");
		let warn_bytes = make_stack_elf("heavy_fn", -3200);
		fs::write(&warn_so, &warn_bytes).expect("write warn ELF");
		assert!(check_artifact_stack_frames(&warn_so, None, 4096, false).is_ok());
		assert!(check_artifact_bytes_stack_frames(&warn_bytes, &warn_so, 4096, false).is_ok());

		// Overflow (5184 B > 4096 B) fails unless allow_stack_overflow is true.
		let overflow_so = temp.path().join("overflow.so");
		let overflow_bytes = make_stack_elf("entrypoint", -5184);
		fs::write(&overflow_so, &overflow_bytes).expect("write overflow ELF");
		let err = check_artifact_stack_frames(&stub, Some(&overflow_so), 4096, false)
			.expect_err("overflowing ELF must fail hard");
		assert!(matches!(
			err,
			BuildError::StackFrameOverflow { limit: 4096, .. }
		));
		assert!(err.to_string().contains("entrypoint (5184 bytes)"));
		assert!(err.to_string().contains("dispatch = \"table\""));
		assert!(err.to_string().contains("outlined-spines"));
		assert!(err.to_string().contains("--allow-stack-overflow"));
		let bytes_err =
			check_artifact_bytes_stack_frames(&overflow_bytes, &overflow_so, 4096, false)
				.expect_err("overflowing in-memory bytes must fail");
		assert!(
			bytes_err.to_string().contains("entrypoint (5184 bytes)"),
			"{bytes_err}"
		);

		assert!(check_artifact_stack_frames(&overflow_so, None, 4096, true).is_ok());
	}

	#[test]
	fn compact_profile_respects_independent_no_lto_and_overflow_checks_switches() {
		let (_ws, project) = discover_workspace_fixture("compact-switches", "");
		let manifest = project.program_dir.join("Cargo.toml");
		let options = BuildOptions {
			project_dir: project.root.clone(),
			size_profile: SizeProfile::Compact,
			no_lto: true,
			overflow_checks: true,
			..BuildOptions::default()
		};
		assert!(!options.requests_lto());
		assert!(options.forbids_lto());
		assert!(options.keeps_overflow_checks());

		let args = build_sbf_args(
			&project,
			&manifest,
			"bpf-entrypoint",
			&options,
			&project.target_dir,
		);
		assert!(!args.iter().any(|arg| arg == "--lto"));

		let mut cmd = Command::new("cargo");
		apply_size_profile_with_rustflags(
			&mut cmd,
			&options,
			DeclaredReleaseProfile::default(),
			None,
		);
		let envs: Vec<(String, String)> = cmd
			.get_envs()
			.filter_map(|(k, v)| {
				Some((
					k.to_string_lossy().into_owned(),
					v?.to_string_lossy().into_owned(),
				))
			})
			.collect();
		assert!(envs.contains(&("CARGO_PROFILE_RELEASE_LTO".to_owned(), "false".to_owned())));
		assert!(envs.contains(&(
			"CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS".to_owned(),
			"true".to_owned()
		)));
		assert!(envs.contains(&("CARGO_PROFILE_RELEASE_PANIC".to_owned(), "abort".to_owned())));
		assert!(
			envs.iter()
				.any(|(k, v)| k == "RUSTFLAGS" && v == COMPACT_RUSTFLAGS)
		);

		// default_build_options / from_project_path reads all [build] settings from pina.toml.
		fs::write(
			project.root.join("pina.toml"),
			"[project]\nprogram = \"program\"\n[build]\nprofile = \"compact\"\n\
			 outlined-spines = true\nmax-stack-bytes = 6144\n",
		)
		.expect("write pina.toml");
		let implicit = default_build_options(&project.program_dir);
		assert_eq!(implicit.stack_limit, 6144);
		assert_eq!(implicit.size_profile, SizeProfile::Compact);
		assert!(implicit.outlined_spines);
	}

	#[test]
	fn resolve_pina_dep_and_build_options_from_project_honor_pina_toml() {
		let temp = TempDir::new().expect("temp dir failed");
		let empty_ws = temp.path().join("empty_ws.toml");
		fs::write(&empty_ws, "[workspace]\nmembers = []\n").expect("write empty workspace");

		let direct = temp.path().join("direct.toml");
		fs::write(&direct, "[dependencies]\npina = \"0.26\"\n").expect("write direct manifest");
		assert_eq!(
			resolve_pina_dependency_name(&direct, &empty_ws).as_deref(),
			Some("pina")
		);

		let renamed = temp.path().join("renamed.toml");
		fs::write(
			&renamed,
			"[dependencies]\npina_sdk = { package = \"pina\", version = \"0.26\" }\n",
		)
		.expect("write renamed manifest");
		assert_eq!(
			resolve_pina_dependency_name(&renamed, &empty_ws).as_deref(),
			Some("pina_sdk")
		);

		let ws_renamed = temp.path().join("ws_renamed.toml");
		fs::write(
			&ws_renamed,
			"[workspace.dependencies]\npina_sdk = { package = \"pina\", version = \"0.26\" }\n\
			 other_sdk = { package = \"serde\", version = \"1\" }\n",
		)
		.expect("write workspace deps manifest");
		let inherited = temp.path().join("inherited.toml");
		fs::write(
			&inherited,
			"[dependencies]\npina_sdk = { workspace = true }\n",
		)
		.expect("write inherited manifest");
		assert_eq!(
			resolve_pina_dependency_name(&inherited, &ws_renamed).as_deref(),
			Some("pina_sdk")
		);

		let not_inherited = temp.path().join("not_inherited.toml");
		fs::write(
			&not_inherited,
			"[dependencies]\npina_sdk = { workspace = false, version = \"0.26\" }\n",
		)
		.expect("write non-inherited manifest");
		assert_eq!(
			resolve_pina_dependency_name(&not_inherited, &ws_renamed),
			None
		);

		let inherited_other = temp.path().join("inherited_other.toml");
		fs::write(
			&inherited_other,
			"[dependencies]\nother_sdk = { workspace = true }\n",
		)
		.expect("write inherited other manifest");
		assert_eq!(
			resolve_pina_dependency_name(&inherited_other, &ws_renamed),
			None
		);

		let none = temp.path().join("none.toml");
		fs::write(&none, "[dependencies]\nserde = \"1\"\n").expect("write none manifest");
		assert_eq!(resolve_pina_dependency_name(&none, &empty_ws), None);

		let (_ws, project) = discover_workspace_fixture(
			"outlined-fixture",
			"[workspace.dependencies]\npina_sdk = { package = \"pina\", version = \"0.26\" }\n",
		);
		fs::write(
			project.root.join("pina.toml"),
			"[project]\nprogram = \"program\"\n[build]\nprofile = \"compact\"\n\
			 outlined-spines = true\nmax-stack-bytes = 3584\n",
		)
		.expect("write pina.toml");
		let opts = BuildOptions::from_project(&project).expect("from_project failed");
		assert_eq!(opts.size_profile, SizeProfile::Compact);
		assert!(opts.outlined_spines);
		assert_eq!(opts.stack_limit, 3584);
		assert_eq!(
			effective_features(&project, &opts),
			vec!["bpf-entrypoint".to_owned()]
		);

		// Workspace-inherited renamed `pina_sdk` expands to `pina_sdk/outlined-spines`.
		let manifest_path = project.program_dir.join("Cargo.toml");
		let mut manifest = fs::read_to_string(&manifest_path).expect("read manifest");
		manifest.push_str("\n[dependencies]\npina_sdk = { workspace = true }\n");
		fs::write(&manifest_path, manifest).expect("rewrite manifest");
		assert_eq!(
			effective_features(&project, &opts),
			vec![
				"bpf-entrypoint".to_owned(),
				"pina_sdk/outlined-spines".to_owned()
			]
		);

		fs::write(
			project.root.join("pina.toml"),
			"[project]\nprogram = \"program\"\n[build]\nprofile = \"none\"\n",
		)
		.expect("write none pina.toml");
		let none_opts = BuildOptions::from_project(&project).expect("from_project none failed");
		assert_eq!(none_opts.size_profile, SizeProfile::None);
		assert_eq!(none_opts.stack_limit, pina_profile::DEFAULT_SBF_STACK_LIMIT);
	}

	/// Build a workspace whose root manifest carries `extra_manifest` and whose
	/// single member is a cdylib program.
	fn discover_workspace_fixture(name: &str, extra_manifest: &str) -> (TempDir, Project) {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let program_dir = temp.path().join("program");
		fs::create_dir_all(program_dir.join("src"))
			.unwrap_or_else(|error| panic!("create source: {error}"));
		fs::write(
			temp.path().join("Cargo.toml"),
			format!("[workspace]\nmembers = [\"program\"]\nresolver = \"2\"\n\n{extra_manifest}"),
		)
		.unwrap_or_else(|error| panic!("write workspace manifest: {error}"));
		fs::write(
			program_dir.join("Cargo.toml"),
			format!(
				"[package]\nname = \"{name}\"\nversion = \"0.0.0\"\nedition = \
				 \"2024\"\n[lib]\ncrate-type = [\"cdylib\"]\npath = \"src/lib.rs\"\n"
			),
		)
		.unwrap_or_else(|error| panic!("write program manifest: {error}"));
		fs::write(program_dir.join("src/lib.rs"), "")
			.unwrap_or_else(|error| panic!("write source: {error}"));
		let project = Project::discover(&program_dir)
			.unwrap_or_else(|error| panic!("discover fixture: {error}"));
		(temp, project)
	}

	#[test]
	fn sbpf_v3_dynamic_syscall_warning_flags_unresolved_sol_symbols() {
		use object::Architecture;
		use object::BinaryFormat;
		use object::Endianness;
		use object::SectionKind;
		use object::SymbolFlags;
		use object::SymbolKind;
		use object::SymbolScope;
		use object::write::Object;
		use object::write::Symbol;
		use object::write::SymbolSection;

		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let artifact = temp.path().join("demo.so");

		// Missing artifact file does not panic.
		warn_sbpf_v3_dynamic_syscalls(&artifact);

		// Clean ELF without `sol_*` relocations emits no warning.
		let mut clean = Object::new(BinaryFormat::Elf, Architecture::Bpf, Endianness::Little);
		let text = clean.add_section(Vec::new(), b".text".to_vec(), SectionKind::Text);
		clean.set_section_data(text, vec![0u8; 8], 8);
		let clean_bytes = clean
			.write()
			.unwrap_or_else(|error| panic!("write clean ELF: {error}"));
		assert_eq!(
			sbpf_v3_dynamic_syscall_warning(&clean_bytes, &artifact),
			None
		);
		fs::write(&artifact, &clean_bytes)
			.unwrap_or_else(|error| panic!("write artifact: {error}"));
		warn_sbpf_v3_dynamic_syscalls(&artifact);

		// ELF with an unresolved `sol_log_` symbol produces an actionable warning.
		let mut dynamic = Object::new(BinaryFormat::Elf, Architecture::Bpf, Endianness::Little);
		let text = dynamic.add_section(Vec::new(), b".text".to_vec(), SectionKind::Text);
		dynamic.set_section_data(text, vec![0u8; 8], 8);
		dynamic.add_symbol(Symbol {
			name: b"sol_log_".to_vec(),
			value: 0,
			size: 0,
			kind: SymbolKind::Text,
			scope: SymbolScope::Dynamic,
			weak: false,
			section: SymbolSection::Undefined,
			flags: SymbolFlags::None,
		});
		let dynamic_bytes = dynamic
			.write()
			.unwrap_or_else(|error| panic!("write dynamic ELF: {error}"));
		let warning = sbpf_v3_dynamic_syscall_warning(&dynamic_bytes, &artifact)
			.unwrap_or_else(|| panic!("expected dynamic syscall warning"));
		assert!(
			warning.contains("sol_log_"),
			"unexpected warning: {warning}"
		);
		assert!(
			warning.contains("SIMD-0178"),
			"unexpected warning: {warning}"
		);
		fs::write(&artifact, &dynamic_bytes)
			.unwrap_or_else(|error| panic!("write dynamic artifact: {error}"));
		warn_sbpf_v3_dynamic_syscalls(&artifact);
	}

	#[test]
	fn stack_frame_warnings_enforces_75_percent_and_limit_boundaries() {
		let profile = pina_profile::ProgramProfile {
			program_name: "demo".to_owned(),
			binary_size: 1024,
			text_size: 64,
			total_instructions: 8,
			total_syscalls: 0,
			total_cu: 8,
			max_stack_bytes: 4097,
			stack_overflow_functions: vec!["over_limit".to_owned()],
			functions: vec![
				pina_profile::FunctionProfile {
					name: "below_threshold".to_owned(),
					offset: 0,
					size: 16,
					instruction_count: 2,
					syscall_count: 0,
					estimated_cu: 2,
					stack_bytes: 3071,
				},
				pina_profile::FunctionProfile {
					name: "at_75_percent".to_owned(),
					offset: 16,
					size: 16,
					instruction_count: 2,
					syscall_count: 0,
					estimated_cu: 2,
					stack_bytes: 3072,
				},
				pina_profile::FunctionProfile {
					name: "at_exact_limit".to_owned(),
					offset: 32,
					size: 16,
					instruction_count: 2,
					syscall_count: 0,
					estimated_cu: 2,
					stack_bytes: 4096,
				},
				pina_profile::FunctionProfile {
					name: "over_limit".to_owned(),
					offset: 48,
					size: 16,
					instruction_count: 2,
					syscall_count: 0,
					estimated_cu: 2,
					stack_bytes: 4097,
				},
			],
		};

		let warnings = stack_frame_warnings(&profile, Path::new("demo.so"), 4096);
		assert_eq!(warnings.len(), 2, "unexpected warnings: {warnings:?}");
		assert!(
			warnings[0].contains("at_75_percent") && warnings[0].contains("75% of the 4096-byte"),
			"unexpected 75% warning: {}",
			warnings[0]
		);
		assert!(
			warnings[1].contains("at_exact_limit") && warnings[1].contains("100% of the 4096-byte"),
			"unexpected 100% warning: {}",
			warnings[1]
		);

		assert!(
			stack_frame_warnings(&profile, Path::new("demo.so"), 0).is_empty(),
			"zero stack_limit must not divide by zero or emit warnings"
		);
	}

	#[test]
	fn merge_verify_options_and_compiler_stack_limit_boundaries() {
		let base = BuildOptions {
			size_profile: SizeProfile::Production,
			stack_limit: 3072,
			allow_stack_overflow: false,
			..BuildOptions::default()
		};
		let verify_default = VerifyBuildOptions::default();
		let merged = merge_verify_options(&base, &verify_default);
		assert_eq!(merged.stack_limit, Some(3072));
		assert!(!merged.allow_stack_overflow);

		let verify_explicit = VerifyBuildOptions {
			stack_limit: Some(2048),
			allow_stack_overflow: true,
			..VerifyBuildOptions::default()
		};
		let merged_explicit = merge_verify_options(&base, &verify_explicit);
		assert_eq!(merged_explicit.stack_limit, Some(2048));
		assert!(merged_explicit.allow_stack_overflow);

		let allow_build = BuildOptions {
			allow_stack_overflow: true,
			size_profile: SizeProfile::Compact,
			..base.clone()
		};
		let merged_from_build = merge_verify_options(&allow_build, &verify_default);
		assert!(merged_from_build.allow_stack_overflow);

		let native_default = crate::verify_builder::NativeVerifyBuildOptions::default();
		let merged_native_base = merge_native_verify_options(&base, &native_default);
		assert!(!merged_native_base.compact);
		assert_eq!(merged_native_base.stack_limit, Some(3072));
		assert!(!merged_native_base.allow_stack_overflow);

		let merged_native_compact = merge_native_verify_options(&allow_build, &native_default);
		assert!(merged_native_compact.compact);
		assert!(merged_native_compact.allow_stack_overflow);

		let native_explicit = crate::verify_builder::NativeVerifyBuildOptions {
			compact: true,
			stack_limit: Some(2048),
			allow_stack_overflow: true,
			..crate::verify_builder::NativeVerifyBuildOptions::default()
		};
		let merged_native_explicit = merge_native_verify_options(&base, &native_explicit);
		assert!(merged_native_explicit.compact);
		assert_eq!(merged_native_explicit.stack_limit, Some(2048));
		assert!(merged_native_explicit.allow_stack_overflow);

		// Compiler stack overflow filter boundary: `estimated_bytes == stack_limit`
		// fits, `stack_limit + 1` fails, `None` fails conservatively.
		let exact = [StackOverflowRecord {
			function: Some("exact_fit".to_owned()),
			estimated_bytes: Some(4096),
			limit_bytes: Some(4096),
		}];
		assert_eq!(check_compiler_stack_overflows(&exact, 4096, false), Ok(()));
		let under = [StackOverflowRecord {
			function: Some("under_fit".to_owned()),
			estimated_bytes: Some(4095),
			limit_bytes: Some(4096),
		}];
		assert_eq!(check_compiler_stack_overflows(&under, 4096, false), Ok(()));
		let over = [StackOverflowRecord {
			function: Some("over_fit".to_owned()),
			estimated_bytes: Some(4097),
			limit_bytes: Some(4096),
		}];
		assert_eq!(
			check_compiler_stack_overflows(&over, 4096, false),
			Err(("over_fit (4097 bytes)".to_owned(), 4096))
		);
		assert_eq!(check_compiler_stack_overflows(&over, 4096, true), Ok(()));
		let unknown = [StackOverflowRecord {
			function: None,
			estimated_bytes: None,
			limit_bytes: None,
		}];
		assert_eq!(
			check_compiler_stack_overflows(&unknown, 4096, false),
			Err(("<unknown>".to_owned(), 4096))
		);
	}

	#[test]
	fn build_options_helpers_default_build_options_and_effective_features_off() {
		let prod = BuildOptions {
			size_profile: SizeProfile::Production,
			..BuildOptions::default()
		};
		assert!(prod.requests_lto());
		assert!(!prod.forbids_lto());
		assert!(!prod.keeps_overflow_checks());

		let compact_no_lto_overflow = BuildOptions {
			size_profile: SizeProfile::Compact,
			no_lto: true,
			overflow_checks: true,
			..BuildOptions::default()
		};
		assert!(!compact_no_lto_overflow.requests_lto());
		assert!(compact_no_lto_overflow.forbids_lto());
		assert!(compact_no_lto_overflow.keeps_overflow_checks());

		let no_lto_profile = BuildOptions {
			size_profile: SizeProfile::ProductionWithoutLto,
			..BuildOptions::default()
		};
		assert!(!no_lto_profile.requests_lto());
		assert!(no_lto_profile.forbids_lto());
		assert!(!no_lto_profile.keeps_overflow_checks());

		let overflow_profile = BuildOptions {
			size_profile: SizeProfile::ProductionWithOverflowChecks,
			..BuildOptions::default()
		};
		assert!(overflow_profile.requests_lto());
		assert!(!overflow_profile.forbids_lto());
		assert!(overflow_profile.keeps_overflow_checks());

		let none_profile = BuildOptions {
			size_profile: SizeProfile::None,
			..BuildOptions::default()
		};
		assert!(!none_profile.requests_lto());
		assert!(!none_profile.forbids_lto());
		assert!(!none_profile.keeps_overflow_checks());

		let (_ws, project) = discover_workspace_fixture("defaults-fixture", "");
		let manifest_path = project.program_dir.join("Cargo.toml");
		let mut manifest = fs::read_to_string(&manifest_path).expect("read manifest");
		manifest.push_str("\n[dependencies]\npina = \"0.26\"\n");
		fs::write(&manifest_path, manifest).expect("rewrite manifest");

		// When `outlined_spines` is false, `pina/outlined-spines` must not be added.
		let without_spines = BuildOptions::for_project(&project.program_dir);
		assert_eq!(without_spines.project_dir, project.program_dir);
		assert_eq!(
			effective_features(&project, &without_spines),
			vec!["bpf-entrypoint".to_owned()]
		);

		// `default_build_options` inherits default stack limit when `pina.toml` omits it,
		// and reads `[build] max-stack-bytes` when configured.
		let default_without_cfg = default_build_options(&project.program_dir);
		assert_eq!(
			default_without_cfg.stack_limit,
			pina_profile::DEFAULT_SBF_STACK_LIMIT
		);
		fs::write(
			project.root.join("pina.toml"),
			"[project]\nprogram = \"program\"\n[build]\nmax-stack-bytes = 2560\n",
		)
		.expect("write pina.toml");
		let default_with_cfg = default_build_options(&project.program_dir);
		assert_eq!(default_with_cfg.stack_limit, 2560);

		let manifest_true = DeclaredReleaseProfile {
			overflow_checks: Some(true),
			..DeclaredReleaseProfile::default()
		};
		let manifest_false = DeclaredReleaseProfile {
			overflow_checks: Some(false),
			..DeclaredReleaseProfile::default()
		};
		assert!(should_warn_manifest_overflow_checks(&prod, manifest_true));
		assert!(!should_warn_manifest_overflow_checks(
			&overflow_profile,
			manifest_true
		));
		assert!(!should_warn_manifest_overflow_checks(&prod, manifest_false));
		assert!(!should_warn_manifest_overflow_checks(
			&prod,
			DeclaredReleaseProfile::default()
		));

		assert_eq!(append_rustflags(None, "-C a"), OsString::from("-C a"));
		assert_eq!(
			append_rustflags(Some(OsStr::new("")), "-C a"),
			OsString::from("-C a")
		);
		assert_eq!(
			append_rustflags(Some(OsStr::new("   ")), "-C a"),
			OsString::from("-C a")
		);
		assert_eq!(
			append_rustflags(Some(OsStr::new("-C opt-level=3")), "-C a"),
			OsString::from("-C opt-level=3 -C a")
		);
	}

	#[test]
	#[cfg(unix)]
	fn upstream_opt_level_warning_and_verified_none_profile_paths() {
		let (_ws, project) = discover_workspace_fixture(
			"opt-s-upstream-fixture",
			"[profile.release]\nopt-level = \"s\"\n",
		);
		let fake_dir = project.root.join("fake");
		fs::create_dir_all(&fake_dir).expect("create fake dir");
		let no_op = fake_dir.join("no-op.sh");
		fs::write(&no_op, "#!/usr/bin/env bash\nexit 0\n").expect("write no-op script");
		let mut perms = fs::metadata(&no_op).expect("stat script").permissions();
		perms.set_mode(0o755);
		fs::set_permissions(&no_op, perms).expect("chmod script");

		let upstream_err = build_project_upstream_with(
			&project,
			&BuildOptions::for_project(&project.program_dir),
			no_op.as_os_str(),
			no_op.as_os_str(),
		)
		.expect_err("no-op upstream build should fail with MissingArtifact");
		assert!(matches!(upstream_err, BuildError::MissingArtifact { .. }));

		fs::write(
			project.program_dir.join("src/lib.rs"),
			"use pina::*;\ndeclare_id!(\"GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS\");\n",
		)
		.expect("write minimal lib.rs");

		let none_opts = BuildOptions {
			project_dir: project.program_dir.clone(),
			size_profile: SizeProfile::None,
			..BuildOptions::default()
		};
		let verify_err = build_project_verified_with_options(
			&none_opts,
			&VerifyBuildOptions {
				executable: OsString::from("/nonexistent/solana-verify-bin"),
				..VerifyBuildOptions::default()
			},
		)
		.expect_err("verified build with nonexistent binary must fail");
		assert!(matches!(verify_err, BuildError::Verify(_)), "{verify_err}");

		let native_err = build_project_verified_native(
			&none_opts,
			&crate::verify_builder::NativeVerifyBuildOptions::default(),
		)
		.expect_err("native verified build outside git repo must fail");
		assert!(!native_err.to_string().is_empty());
	}
}
