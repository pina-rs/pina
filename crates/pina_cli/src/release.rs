//! Unified 4-stage release lifecycle (`prepare` -> `rehearse` -> `ship` -> `finalize`)
//! backed by content-addressed, tamper-checked release bundles.

use std::fmt::Write as _;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::str::FromStr;
use std::time::Duration;
use std::time::SystemTime;

use pina_abi::MANIFEST_PATH;
use sha2::Digest as _;
use sha2::Sha256;
use solana_address::Address;

use crate::compute_units::COMPUTE_UNITS_FILE_NAME as COMPUTE_UNITS_FILE;
use crate::deploy::CommandPlan;
use crate::deploy::CommandRunner;
use crate::deploy::DeployError;
use crate::deploy::DeploymentConfirmer;
use crate::deploy::DeploymentRequest;
use crate::deploy::DeploymentTarget;
use crate::deploy::ProgramAddress;
use crate::deploy::UpgradeAuthority;
use crate::deploy::UpgradeProposalPlan;
use crate::deploy::approve_deployment;
use crate::deploy::buffer_authority_handoff_command;
use crate::deploy::build_upgrade_proposal_plan;
use crate::deploy::prepare_deployment;
use crate::idl_metadata::ClientOptions;
use crate::idl_metadata::IdlMetadataError;
use crate::idl_metadata::PublishOptions;
use crate::idl_metadata::cluster_display;
use crate::idl_metadata::export_idl_transactions_with_config;
use crate::idl_metadata::load_local_idl;
use crate::idl_metadata::publish_idl_with_config;
use crate::idl_metadata::write_atomic;
use crate::migrations::PublicationOptions;
use crate::migrations::begin_publication_attempt_for_release;
use crate::migrations::discard_unsent_publication;
use crate::migrations::finalize_pending_publication_for_target;
use crate::migrations::record_publication;
use crate::project::DeployMode;
use crate::project::EnvironmentConfig;
use crate::project::Project;
use crate::project::ProjectError;
use crate::project::ReleaseConfig;
use crate::project::expand_user_path;
use crate::rehearse::RehearsalReport;
use crate::rehearse::RehearseCluster;
use crate::rehearse::RehearseNetwork;
use crate::rehearse::RehearseOptions;
use crate::rehearse::rpc::JsonRpc;
use crate::solana_loader::ProgramLoaderKind;
use crate::solana_loader::executable_hash_bytes;
use crate::solana_loader::fetch_deployed_program;
use crate::solana_loader::fetch_finalized_program;
use crate::solana_loader::inspect_sbf_elf;
use crate::verifiable::read_record;
use crate::verifiable::read_record_with_bytes;
use crate::verification::Cluster;
use crate::verification::ExportEncoding;
use crate::verification::read_signing_keypair;
use crate::verify_anchor::AnchorBackend;
use crate::verify_anchor::AnchorError;
use crate::verify_anchor::DEFAULT_CONFIRM_ATTEMPTS;
use crate::verify_anchor::DEFAULT_CONFIRM_POLL_INTERVAL;
use crate::verify_anchor::DEFAULT_RPC_TIMEOUT;
use crate::verify_anchor::NativeRecordOptions;
use crate::verify_anchor::export_unsigned_verify_txs_for_upgrade;
use crate::verify_anchor::record_program_native_with_config;
use crate::verify_anchor::witness_from_build_record;

/// Schema version stamped into `release.json` and `squads-bundle.json`.
pub const RELEASE_SCHEMA_VERSION: u32 = 1;

const RELEASE_MANIFEST_FILE: &str = "release.json";
const IDL_ARTIFACT_FILE: &str = "idl.json";
const MANIFEST_SNAPSHOT_FILE: &str = "manifest.snapshot.json";
const REHEARSAL_REPORT_FILE: &str = "rehearsal.json";
const SQUADS_BUNDLE_FILE: &str = "squads-bundle.json";

/// Errors produced across the 4-stage release pipeline.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ReleaseError {
	#[error(transparent)]
	Project(#[from] ProjectError),

	#[error(transparent)]
	Idl(#[from] IdlMetadataError),

	#[error(transparent)]
	Deploy(#[from] DeployError),

	#[error(transparent)]
	Anchor(#[from] AnchorError),

	#[error("Release preflight check failed: {reason}")]
	PreflightFailed { reason: String },

	#[error("Release build failed: {reason}")]
	BuildFailed { reason: String },

	#[error("Release I/O error at {path:?}: {source}")]
	Io {
		path: PathBuf,
		source: std::io::Error,
	},

	#[error("Invalid release bundle at {path:?}: {reason}")]
	InvalidBundle { path: PathBuf, reason: String },

	#[error("Release bundle integrity check failed for {path:?}: {reason}")]
	BundleTampered { path: PathBuf, reason: String },

	#[error("No release bundle found for environment `{environment}` in {releases_dir:?}")]
	NoBundleFound {
		environment: String,
		releases_dir: PathBuf,
	},

	#[error("Invalid cluster target: {reason}")]
	InvalidCluster { reason: String },

	#[error("Invalid address `{value}`: {reason}")]
	InvalidAddress { value: String, reason: &'static str },

	#[error("Release configuration error: {reason}")]
	InvalidConfiguration { reason: String },

	#[error("Rehearsal failed: {reason}")]
	RehearsalFailed { reason: String },

	#[error("Migration ledger error: {reason}")]
	Migration { reason: String },

	#[error(
		"shipping or finalizing against mainnet or a custom remote RPC requires `--allow-mainnet`"
	)]
	MainnetAcknowledgementRequired,

	#[error(
		"on-chain ProgramData executable hash {deployed} does not match release bundle hash \
		 {expected}"
	)]
	OnChainHashMismatch { expected: String, deployed: String },

	#[error("RPC error during {method}: {detail}")]
	Rpc {
		method: &'static str,
		detail: String,
	},
}

impl ReleaseError {
	/// Return the CLI exit code (`2` for on-chain hash mismatch, `1` otherwise).
	#[must_use]
	pub const fn exit_code(&self) -> i32 {
		if matches!(self, Self::OnChainHashMismatch { .. }) {
			2
		} else {
			1
		}
	}
}

/// Content-addressed manifest stored at `<bundle>/release.json`.
#[derive(Clone, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct ReleaseManifest {
	pub schema_version: u32,
	pub environment: String,
	pub cluster: String,
	pub program_id: String,
	pub library_name: String,
	pub git_revision: String,
	pub verifiable: bool,
	pub deploy_mode: DeployMode,
	pub freeze_migrations: bool,
	pub publish_idl: bool,
	pub anchor_verify: Vec<String>,
	/// Trailing-zero-stripped Solana executable SHA-256 matching on-chain `ProgramData`.
	pub elf_sha256: String,
	/// Raw file SHA-256 of `program.so` matching `migrations/publications.json`.
	pub elf_file_sha256: String,
	pub idl_sha256: String,
	pub build_record_sha256: Option<String>,
	pub manifest_sha256: Option<String>,
	pub compute_units_sha256: Option<String>,
	pub staged_buffer: Option<String>,
	pub deployed: bool,
	pub metadata_target: Option<String>,
	pub idl_published: bool,
	pub verify_anchored: Vec<String>,
	pub finalized: bool,
}

/// One exported unsigned verification transaction entry inside [`SquadsReleaseBundle`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SquadsVerifyEntry {
	pub backend: String,
	pub pda: String,
	pub encoding: String,
	pub transactions: Vec<String>,
}

/// Complete Squads / multisig proposal bundle stored at `<bundle>/squads-bundle.json`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SquadsReleaseBundle {
	pub schema_version: u32,
	pub environment: String,
	pub cluster: String,
	pub program_id: String,
	pub authority: String,
	pub payer: String,
	pub buffer_address: String,
	pub elf_sha256: String,
	pub buffer_authority_handoff: Option<CommandPlan>,
	pub upgrade_proposal: UpgradeProposalPlan,
	pub verify_transactions: Vec<SquadsVerifyEntry>,
	pub idl_transactions: Vec<String>,
}

/// A verified on-disk content-addressed release bundle.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReleaseBundle {
	pub dir: PathBuf,
	pub manifest: ReleaseManifest,
	verified_program_bytes: Vec<u8>,
}

impl ReleaseBundle {
	/// Path to the immutable SBF binary inside this bundle (`<library>-<elf_sha256>.so`).
	#[must_use]
	pub fn program_path(&self) -> PathBuf {
		self.dir.join(format!(
			"{}-{}.so",
			self.manifest.library_name, self.manifest.elf_sha256
		))
	}

	/// Path to the immutable Codama IDL inside this bundle.
	#[must_use]
	pub fn idl_path(&self) -> PathBuf {
		self.dir.join(IDL_ARTIFACT_FILE)
	}

	/// Path to `<library>-<elf_sha256>.json` when this bundle includes build provenance.
	#[must_use]
	pub fn build_record_path(&self) -> Option<PathBuf> {
		self.manifest.build_record_sha256.as_ref().map(|_| {
			self.dir.join(format!(
				"{}-{}.json",
				self.manifest.library_name, self.manifest.elf_sha256
			))
		})
	}

	/// Path to the saved rehearsal report inside this bundle.
	#[must_use]
	pub fn rehearsal_report_path(&self) -> PathBuf {
		self.dir.join(REHEARSAL_REPORT_FILE)
	}

	/// Path to the exported Squads multisig bundle inside this bundle.
	#[must_use]
	pub fn squads_bundle_path(&self) -> PathBuf {
		self.dir.join(SQUADS_BUNDLE_FILE)
	}

	/// Materialize the exact SBF bytes verified by [`Self::load_and_verify`]
	/// into a private temporary directory so downstream rehearsal, deployment
	/// planning, and ledger hashing cannot read a concurrent replacement from
	/// the bundle directory.
	fn stage_verified_program(&self) -> Result<(tempfile::TempDir, PathBuf), ReleaseError> {
		let dir = tempfile::Builder::new()
			.prefix("pina-release-verified-")
			.tempdir()
			.map_err(io_err(&self.dir))?;
		let staged = dir
			.path()
			.join(format!("{}.so", self.manifest.library_name));
		write_atomic(&staged, &self.verified_program_bytes)?;
		Ok((dir, staged))
	}

	/// Load `release.json` from `dir` and verify every pinned SHA-256 digest.
	///
	/// # Errors
	///
	/// Returns [`ReleaseError::InvalidBundle`] if `release.json` cannot be read
	/// or parsed, or [`ReleaseError::BundleTampered`] if any artifact is missing
	/// or modified by even one byte.
	pub fn load_and_verify(dir: &Path) -> Result<Self, ReleaseError> {
		let manifest_path = dir.join(RELEASE_MANIFEST_FILE);
		let raw = fs::read(&manifest_path).map_err(io_err(&manifest_path))?;
		let manifest = parse_release_manifest(&manifest_path, &raw)?;
		if manifest.schema_version != RELEASE_SCHEMA_VERSION {
			return Err(ReleaseError::InvalidBundle {
				path: manifest_path,
				reason: format!(
					"unsupported release manifest schemaVersion {} (expected \
					 {RELEASE_SCHEMA_VERSION})",
					manifest.schema_version
				),
			});
		}
		if manifest.library_name.is_empty()
			|| !manifest
				.library_name
				.bytes()
				.all(|b| b.is_ascii_alphanumeric() || b == b'_')
		{
			return Err(ReleaseError::InvalidBundle {
				path: manifest_path,
				reason: "invalid libraryName in release manifest".to_owned(),
			});
		}
		if manifest.elf_sha256.len() != 64
			|| !manifest.elf_sha256.bytes().all(|b| b.is_ascii_hexdigit())
		{
			return Err(ReleaseError::InvalidBundle {
				path: manifest_path,
				reason: "invalid elfSha256 in release manifest".to_owned(),
			});
		}

		// Verify <library>-<elf_sha256>.so raw digest, executable digest, and SBF ELF header.
		let program_file = format!("{}-{}.so", manifest.library_name, manifest.elf_sha256);
		let program_path = dir.join(&program_file);
		let program_bytes = fs::read(&program_path).map_err(io_err(&program_path))?;
		let actual_file_sha = sha256_hex(&program_bytes);
		if actual_file_sha != manifest.elf_file_sha256 {
			return Err(ReleaseError::BundleTampered {
				path: program_path,
				reason: format!(
					"raw SHA-256 mismatch (expected {}, got {actual_file_sha})",
					manifest.elf_file_sha256
				),
			});
		}
		let actual_exec_sha = executable_hash_bytes(&program_bytes);
		if actual_exec_sha != manifest.elf_sha256 {
			return Err(ReleaseError::BundleTampered {
				path: program_path,
				reason: format!(
					"executable SHA-256 mismatch (expected {}, got {actual_exec_sha})",
					manifest.elf_sha256
				),
			});
		}
		inspect_sbf_elf(&program_bytes).map_err(|err| {
			ReleaseError::BundleTampered {
				path: program_path,
				reason: format!("bundled program is not a valid SBF ELF: {err}"),
			}
		})?;

		// Verify idl.json digest.
		verify_pinned_file(dir, IDL_ARTIFACT_FILE, &manifest.idl_sha256)?;

		// Verify optional pinned artifacts.
		let record_file = format!("{}-{}.json", manifest.library_name, manifest.elf_sha256);
		if manifest.verifiable && manifest.build_record_sha256.is_none() {
			return Err(ReleaseError::BundleTampered {
				path: dir.join(&record_file),
				reason: "verifiable release bundle is missing build-record digest".to_owned(),
			});
		}
		if let Some(expected) = &manifest.build_record_sha256 {
			verify_pinned_file(dir, &record_file, expected)?;
		}
		if let Some(expected) = &manifest.manifest_sha256 {
			verify_pinned_file(dir, MANIFEST_SNAPSHOT_FILE, expected)?;
		}
		if let Some(expected) = &manifest.compute_units_sha256 {
			verify_pinned_file(dir, COMPUTE_UNITS_FILE, expected)?;
		}

		Ok(Self {
			dir: dir.to_path_buf(),
			manifest,
			verified_program_bytes: program_bytes,
		})
	}

	/// Locate and verify the most recently modified bundle matching `environment`.
	///
	/// # Errors
	///
	/// Returns [`ReleaseError::NoBundleFound`] when no matching bundle exists,
	/// or a verification error if the selected bundle was tampered with.
	pub fn find_latest(releases_dir: &Path, environment: &str) -> Result<Self, ReleaseError> {
		if !releases_dir.exists() {
			return Err(ReleaseError::NoBundleFound {
				environment: environment.to_owned(),
				releases_dir: releases_dir.to_path_buf(),
			});
		}
		let entries = fs::read_dir(releases_dir).map_err(io_err(releases_dir))?;

		let mut candidates: Vec<(SystemTime, String, PathBuf)> = Vec::new();
		for entry in entries {
			let entry = entry.map_err(io_err(releases_dir))?;
			let name = entry.file_name().to_string_lossy().into_owned();
			let Some((prefix_and_git, hash_part)) = name.rsplit_once('-') else {
				continue;
			};
			let Some((env_part, git_part)) = prefix_and_git.rsplit_once('-') else {
				continue;
			};
			if env_part != environment || git_part.len() != 8 || hash_part.len() != 8 {
				continue;
			}
			let candidate_dir = entry.path();
			let manifest_path = candidate_dir.join(RELEASE_MANIFEST_FILE);
			if !manifest_path.is_file() {
				continue;
			}
			let modified = fs::metadata(&manifest_path)
				.and_then(|meta| meta.modified())
				.unwrap_or(SystemTime::UNIX_EPOCH);
			candidates.push((modified, name, candidate_dir));
		}

		let (_, _, selected) = candidates
			.into_iter()
			.max_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)))
			.ok_or_else(|| {
				ReleaseError::NoBundleFound {
					environment: environment.to_owned(),
					releases_dir: releases_dir.to_path_buf(),
				}
			})?;
		Self::load_and_verify(&selected)
	}

	/// Render this release bundle as pretty-printed JSON.
	#[must_use]
	#[inline(never)]
	pub fn to_json_pretty(&self) -> String {
		to_json_pretty_value(&serde_json::json!({
			"dir": self.dir.to_string_lossy(),
			"manifest": manifest_to_json_value(&self.manifest),
		}))
	}

	/// Render a concise human-readable summary of this release bundle.
	#[must_use]
	pub fn render_text(&self) -> String {
		let m = &self.manifest;
		let mut out = String::new();
		let _ = writeln!(out, "Release bundle: {}", self.dir.display());
		let _ = writeln!(out, "  Environment  {}", m.environment);
		let _ = writeln!(out, "  Cluster      {}", m.cluster);
		let _ = writeln!(out, "  Program      {}", m.program_id);
		let _ = writeln!(out, "  Deploy mode  {}", m.deploy_mode.as_str());
		let _ = writeln!(out, "  Verifiable   {}", m.verifiable);
		let _ = writeln!(out, "  Freezes ABI  {}", m.freeze_migrations);
		let _ = writeln!(out, "  ELF SHA-256  {}", m.elf_sha256);
		let _ = writeln!(out, "  IDL SHA-256  {}", m.idl_sha256);
		if let Some(buf) = &m.staged_buffer {
			let _ = writeln!(out, "  Buffer       {buf}");
		}
		let _ = writeln!(out, "  Finalized    {}", m.finalized);
		out
	}
}

/// Inputs for Stage 1: `pina release prepare`.
#[derive(Clone, Debug)]
pub struct ReleasePrepareOptions {
	pub project: PathBuf,
	pub env: Option<String>,
	pub program: Option<PathBuf>,
	pub build_record: Option<PathBuf>,
	pub skip_checks: bool,
	pub quiet_stdout: bool,
}

/// Inputs for Stage 2: `pina release rehearse`.
#[derive(Clone, Debug)]
pub struct ReleaseRehearseOptions {
	pub project: PathBuf,
	pub env: Option<String>,
	pub bundle: Option<PathBuf>,
	pub cluster: Option<String>,
	pub limit: usize,
	pub signatures: Vec<String>,
}

/// Inputs for Stage 3: `pina release ship`.
#[derive(Clone, Debug)]
#[allow(clippy::struct_excessive_bools)]
pub struct ReleaseShipOptions {
	pub project: PathBuf,
	pub env: Option<String>,
	pub bundle: Option<PathBuf>,
	pub cluster: Option<String>,
	pub authority: Option<String>,
	pub payer: Option<PathBuf>,
	pub program_keypair: Option<PathBuf>,
	pub upgrade_only: bool,
	pub buffer: Option<String>,
	pub priority_fee: u64,
	pub export_encoding: ExportEncoding,
	pub yes: bool,
	pub allow_mainnet: bool,
	pub record_publication: bool,
	pub remote_command: Option<String>,
}

/// Structured output returned by Stage 3: `pina release ship`.
#[derive(Clone, Debug)]
#[allow(clippy::struct_excessive_bools)]
pub struct ReleaseShipOutcome {
	pub bundle_dir: PathBuf,
	pub environment: String,
	pub cluster: String,
	pub program_id: String,
	pub deploy_mode: DeployMode,
	pub elf_sha256: String,
	pub publication_recorded: bool,
	pub publication_frozen: bool,
	pub idl_published: bool,
	pub verify_anchored: Vec<String>,
	pub squads_bundle_path: Option<PathBuf>,
	pub staged_buffer: Option<String>,
	pub finalized: bool,
}

impl ReleaseShipOutcome {
	/// Render this ship outcome as pretty-printed JSON.
	#[must_use]
	#[inline(never)]
	pub fn to_json_pretty(&self) -> String {
		let mut value = serde_json::json!({
			"bundleDir": self.bundle_dir.to_string_lossy(),
			"environment": self.environment,
			"cluster": self.cluster,
			"programId": self.program_id,
			"deployMode": self.deploy_mode.as_str(),
			"elfSha256": self.elf_sha256,
			"publicationRecorded": self.publication_recorded,
			"publicationFrozen": self.publication_frozen,
			"idlPublished": self.idl_published,
			"verifyAnchored": self.verify_anchored,
			"finalized": self.finalized,
		});
		insert_opt_str(
			&mut value,
			"squadsBundlePath",
			self.squads_bundle_path
				.as_ref()
				.map(|p| p.to_string_lossy().into_owned()),
		);
		insert_opt_str(&mut value, "stagedBuffer", self.staged_buffer.clone());
		to_json_pretty_value(&value)
	}
}

/// Inputs for Stage 4: `pina release finalize`.
#[derive(Clone, Debug)]
pub struct ReleaseFinalizeOptions {
	pub project: PathBuf,
	pub env: Option<String>,
	pub bundle: Option<PathBuf>,
	pub cluster: Option<String>,
	pub allow_mainnet: bool,
}

/// Structured output returned by Stage 4: `pina release finalize`.
#[derive(Clone, Debug)]
pub struct ReleaseFinalizeOutcome {
	pub bundle_dir: PathBuf,
	pub environment: String,
	pub cluster: String,
	pub program_id: String,
	pub elf_sha256: String,
	pub on_chain_hash: String,
	pub receipt_committed: bool,
	pub frozen: bool,
	pub finalized: bool,
}

impl ReleaseFinalizeOutcome {
	/// Render this finalize outcome as pretty-printed JSON.
	#[must_use]
	#[inline(never)]
	pub fn to_json_pretty(&self) -> String {
		to_json_pretty_value(&serde_json::json!({
			"bundleDir": self.bundle_dir.to_string_lossy(),
			"environment": self.environment,
			"cluster": self.cluster,
			"programId": self.program_id,
			"elfSha256": self.elf_sha256,
			"onChainHash": self.on_chain_hash,
			"receiptCommitted": self.receipt_committed,
			"frozen": self.frozen,
			"finalized": self.finalized,
		}))
	}
}

/// Resolve the releases output directory for `project` and `release_config`.
#[must_use]
pub fn releases_root(project: &Project, release_config: &ReleaseConfig) -> PathBuf {
	match &release_config.output_dir {
		Some(custom) => project.root.join(custom),
		None => project.target_dir.join("pina").join("releases"),
	}
}

/// Stage 1: run preflight checks, build (or validate an explicit artifact),
/// generate the canonical IDL, and assemble an immutable content-addressed
/// release bundle under `<output_dir>/<git-short>-<elf-sha8>/`.
///
/// # Errors
///
/// Returns [`ReleaseError`] on environment resolution, preflight, build,
/// provenance, or bundle write failures.
pub fn prepare_release(options: &ReleasePrepareOptions) -> Result<ReleaseBundle, ReleaseError> {
	let project = Project::discover(&options.project)?;
	let release_cfg = project.release_config()?;
	let (env_name, env_cfg) = project.resolve_environment(options.env.as_deref())?;

	if !options.skip_checks {
		if release_cfg.require_migrations_check {
			crate::migrations::check_migrations(&project.program_dir).map_err(|err| {
				ReleaseError::PreflightFailed {
					reason: format!("migration check failed: {err}"),
				}
			})?;
		}
		if release_cfg.require_locks {
			let report = crate::locks::analyze_project(&project.program_dir).map_err(|err| {
				ReleaseError::PreflightFailed {
					reason: format!("write-lock analysis failed: {err}"),
				}
			})?;
			let denied = report.denied_hotspots().count();
			if denied != 0 {
				return Err(ReleaseError::PreflightFailed {
					reason: format!(
						"{denied} write-lock hotspot(s) are not listed in `[locks] allow` in \
						 pina.toml"
					),
				});
			}
		}
	}

	// Generate Codama IDL and enforce declared program ID matches [environments.<name>].
	let local_idl = load_local_idl(&project.program_dir, None)?;
	if let Some(expected_program_id) = &env_cfg.program_id
		&& local_idl.program_id != *expected_program_id
	{
		return Err(ReleaseError::PreflightFailed {
			reason: format!(
				"program declares `{}` but `[environments.{env_name}]` configures `{expected_program_id}`",
				local_idl.program_id
			),
		});
	}

	let build_opts = crate::build::BuildOptions::from_project(&project)?;
	let (program_path, build_record_path) = if let Some(explicit_so) = &options.program {
		if env_cfg.verifiable && options.build_record.is_none() {
			return Err(ReleaseError::InvalidConfiguration {
				reason: format!(
					"`[environments.{env_name}]` requires `verifiable = true`; pass \
					 `--build-record <FILE>` alongside `--program`"
				),
			});
		}
		(explicit_so.clone(), options.build_record.clone())
	} else if env_cfg.verifiable {
		let verify_opts = crate::verify_builder::NativeVerifyBuildOptions {
			quiet_stdout: options.quiet_stdout,
			compact: build_opts.size_profile.is_compact(),
			..crate::verify_builder::NativeVerifyBuildOptions::default()
		};
		let verified = crate::build::build_project_verified_native(&build_opts, &verify_opts)
			.map_err(|err| {
				ReleaseError::BuildFailed {
					reason: err.to_string(),
				}
			})?;
		(
			verified.build.sbf_artifact,
			Some(verified.verification_manifest),
		)
	} else {
		let built = crate::build::build_project_with_options_and_quiet_stdout(
			&build_opts,
			options.quiet_stdout,
		)
		.map_err(|err| {
			ReleaseError::BuildFailed {
				reason: err.to_string(),
			}
		})?;
		(built.sbf_artifact, options.build_record.clone())
	};

	let program_bytes = fs::read(&program_path).map_err(io_err(&program_path))?;
	inspect_sbf_elf(&program_bytes).map_err(|err| {
		ReleaseError::InvalidBundle {
			path: program_path.clone(),
			reason: err.to_string(),
		}
	})?;
	if !options.skip_checks {
		crate::build::check_artifact_stack_frames(
			&program_path,
			None,
			build_opts.stack_limit,
			false,
		)
		.map_err(|err| {
			ReleaseError::PreflightFailed {
				reason: err.to_string(),
			}
		})?;
	}
	let elf_sha256 = executable_hash_bytes(&program_bytes);
	let elf_file_sha256 = sha256_hex(&program_bytes);

	let build_record_bytes = if let Some(record_path) = &build_record_path {
		let (record, bytes) = read_record_with_bytes(record_path).map_err(|err| {
			ReleaseError::InvalidBundle {
				path: record_path.clone(),
				reason: err.to_string(),
			}
		})?;
		if record.executable_hash() != elf_sha256 {
			return Err(ReleaseError::InvalidBundle {
				path: record_path.clone(),
				reason: format!(
					"build record executable hash {} does not match program.so hash {elf_sha256}",
					record.executable_hash()
				),
			});
		}
		Some(bytes)
	} else {
		None
	};

	let idl_bytes = to_json_pretty_value(&local_idl.value).into_bytes();
	let idl_sha256 = sha256_hex(&idl_bytes);
	let build_record_sha256 = build_record_bytes.as_deref().map(sha256_hex);

	let manifest_src = project.program_dir.join(MANIFEST_PATH);
	let manifest_bytes = if manifest_src.is_file() {
		Some(fs::read(&manifest_src).map_err(io_err(&manifest_src))?)
	} else {
		None
	};
	let manifest_sha256 = manifest_bytes.as_deref().map(sha256_hex);

	let cu_src = project.program_dir.join(COMPUTE_UNITS_FILE);
	let cu_bytes = if cu_src.is_file() {
		Some(fs::read(&cu_src).map_err(io_err(&cu_src))?)
	} else {
		None
	};
	let compute_units_sha256 = cu_bytes.as_deref().map(sha256_hex);

	let git_revision = detect_git_revision(&project.root);
	let git_short: String = git_revision.chars().take(8).collect();
	let content_hash = bundle_content_hash(
		&env_name,
		&local_idl.program_id,
		&git_revision,
		&elf_sha256,
		&elf_file_sha256,
		&idl_sha256,
		build_record_sha256.as_deref(),
		manifest_sha256.as_deref(),
		compute_units_sha256.as_deref(),
	);
	let content_short: String = content_hash.chars().take(8).collect();
	let root_dir = releases_root(&project, &release_cfg);
	let bundle_dir = root_dir.join(format!("{env_name}-{git_short}-{content_short}"));
	if bundle_dir.join(RELEASE_MANIFEST_FILE).is_file() {
		return ReleaseBundle::load_and_verify(&bundle_dir);
	}

	let cluster_label = env_cfg
		.cluster
		.as_deref()
		.map_or_else(|| "custom".to_owned(), cluster_display);

	let manifest = ReleaseManifest {
		schema_version: RELEASE_SCHEMA_VERSION,
		environment: env_name,
		cluster: cluster_label,
		program_id: local_idl.program_id,
		library_name: project.library_name.clone(),
		git_revision,
		verifiable: env_cfg.verifiable,
		deploy_mode: env_cfg.deploy_mode,
		freeze_migrations: env_cfg.freezes_migrations(),
		publish_idl: env_cfg.publish_idl,
		anchor_verify: env_cfg.anchor_verify,
		elf_sha256: elf_sha256.clone(),
		elf_file_sha256,
		idl_sha256,
		build_record_sha256,
		manifest_sha256,
		compute_units_sha256,
		staged_buffer: None,
		metadata_target: None,
		deployed: false,
		idl_published: false,
		verify_anchored: Vec::new(),
		finalized: false,
	};

	fs::create_dir_all(&root_dir).map_err(io_err(&root_dir))?;
	let staging_dir = root_dir.join(format!(".tmp-{content_short}-{}", std::process::id()));
	finalize_staged_bundle(&staging_dir, &bundle_dir, |dir| {
		let program_file = format!("{}-{elf_sha256}.so", project.library_name);
		write_atomic(&dir.join(&program_file), &program_bytes)?;
		write_atomic(&dir.join(IDL_ARTIFACT_FILE), &idl_bytes)?;
		if let Some(bytes) = &build_record_bytes {
			let record_file = format!("{}-{elf_sha256}.json", project.library_name);
			write_atomic(&dir.join(&record_file), bytes)?;
		}
		if let Some(bytes) = &manifest_bytes {
			write_atomic(&dir.join(MANIFEST_SNAPSHOT_FILE), bytes)?;
		}
		if let Some(bytes) = &cu_bytes {
			write_atomic(&dir.join(COMPUTE_UNITS_FILE), bytes)?;
		}
		write_release_manifest(dir, &manifest)?;
		let _ = ReleaseBundle::load_and_verify(dir)?;
		Ok(())
	})
}

fn finalize_staged_bundle(
	staging_dir: &Path,
	bundle_dir: &Path,
	write_bundle: impl FnOnce(&Path) -> Result<(), ReleaseError>,
) -> Result<ReleaseBundle, ReleaseError> {
	let _ = fs::remove_dir_all(staging_dir);
	fs::create_dir_all(staging_dir).map_err(io_err(staging_dir))?;
	if let Err(err) = write_bundle(staging_dir) {
		let _ = fs::remove_dir_all(staging_dir);
		return Err(err);
	}
	if let Err(source) = fs::rename(staging_dir, bundle_dir) {
		let _ = fs::remove_dir_all(staging_dir);
		return Err(ReleaseError::Io {
			path: bundle_dir.to_path_buf(),
			source,
		});
	}
	ReleaseBundle::load_and_verify(bundle_dir)
}

/// Stage 2: rehearse live traffic against the release bundle's exact `program.so`
/// and save the JSON rehearsal report into `<bundle>/rehearsal.json`.
///
/// # Errors
///
/// Returns [`ReleaseError`] when bundle verification, environment resolution,
/// Surfpool rehearsal, or report serialization fails.
pub fn rehearse_release(
	options: &ReleaseRehearseOptions,
	progress: &mut impl Write,
) -> Result<RehearsalReport, ReleaseError> {
	rehearse_release_with(options, progress, &mut |opts, out| {
		crate::rehearse::rehearse(opts, out).map_err(|err| {
			ReleaseError::RehearsalFailed {
				reason: err.to_string(),
			}
		})
	})
}

#[inline(never)]
pub(crate) fn rehearse_release_with(
	options: &ReleaseRehearseOptions,
	progress: &mut dyn Write,
	run_rehearse: &mut dyn FnMut(
		&RehearseOptions,
		&mut dyn Write,
	) -> Result<RehearsalReport, ReleaseError>,
) -> Result<RehearsalReport, ReleaseError> {
	let project = Project::discover(&options.project)?;
	let release_cfg = project.release_config()?;
	let (env_name, env_cfg) = project.resolve_environment(options.env.as_deref())?;
	let bundle = resolve_bundle(&project, &release_cfg, &env_name, options.bundle.as_deref())?;
	let checkout_idl = load_local_idl(&project.program_dir, None)?;
	if checkout_idl.program_id != bundle.manifest.program_id {
		return Err(ReleaseError::InvalidBundle {
			path: bundle.dir,
			reason: format!(
				"checkout program ID {} does not match release bundle program ID {}",
				checkout_idl.program_id, bundle.manifest.program_id
			),
		});
	}
	let cluster_raw = resolve_target_string(&env_name, &env_cfg, options.cluster.as_deref())?;
	let network = rehearse_network_from_target(&cluster_raw);
	let (_verified_dir, verified_program) = bundle.stage_verified_program()?;

	let rehearse_opts = RehearseOptions {
		project: project.program_dir.clone(),
		network,
		program: Some(verified_program),
		build: false,
		limit: options.limit,
		signatures: options.signatures.clone(),
	};
	let report = run_rehearse(&rehearse_opts, progress)?;
	let encoded = report.to_json_pretty().unwrap_or_default();
	write_atomic(&bundle.rehearsal_report_path(), encoded.as_bytes())?;
	Ok(report)
}

/// Stage 3: ship a verified release bundle in either `direct` EOA mode or
/// `buffer`/`squads` multisig mode.
///
/// # Errors
///
/// Returns [`ReleaseError`] on bundle tamper, missing `--allow-mainnet`,
/// deployment/buffer failure, migration ledger error, or native PMP anchoring/IDL failure.
pub fn ship_release(
	options: &ReleaseShipOptions,
	runner: &mut impl CommandRunner,
	confirmer: &mut impl DeploymentConfirmer,
) -> Result<ReleaseShipOutcome, ReleaseError> {
	ship_release_with_config(
		options,
		runner,
		confirmer,
		DEFAULT_RPC_TIMEOUT,
		DEFAULT_CONFIRM_ATTEMPTS,
		DEFAULT_CONFIRM_POLL_INTERVAL,
	)
}

#[inline(never)]
pub(crate) fn ship_release_with_config(
	options: &ReleaseShipOptions,
	runner: &mut dyn CommandRunner,
	confirmer: &mut dyn DeploymentConfirmer,
	timeout: Duration,
	confirm_attempts: usize,
	confirm_interval: Duration,
) -> Result<ReleaseShipOutcome, ReleaseError> {
	let project = Project::discover(&options.project)?;
	let release_cfg = project.release_config()?;
	let (env_name, env_cfg) = project.resolve_environment(options.env.as_deref())?;
	let mut bundle = resolve_bundle(&project, &release_cfg, &env_name, options.bundle.as_deref())?;

	let cluster_raw = resolve_target_string(&env_name, &env_cfg, options.cluster.as_deref())?;
	let rpc_cluster = Cluster::from_rpc_target(&cluster_raw).map_err(|_| {
		ReleaseError::InvalidCluster {
			reason: "target must be a known Solana cluster alias or safe HTTP(S) RPC URL"
				.to_owned(),
		}
	})?;
	let display_cluster = rpc_cluster.display_name().to_owned();
	let PublicationTarget {
		cluster: ledger_cluster,
		rpc_key: ledger_rpc_key,
		handoff_url,
	} = publication_target_identity(&rpc_cluster);
	let target_scope = format!("{ledger_cluster}|{ledger_rpc_key}");
	require_mainnet_ack(&rpc_cluster, options.allow_mainnet)?;
	if !env_cfg.anchor_verify.is_empty() && bundle.build_record_path().is_none() {
		return Err(ReleaseError::InvalidBundle {
			path: bundle.dir,
			reason: format!(
				"environment `{env_name}` requires verification anchoring ({}), but this bundle \
				 has no build record",
				env_cfg.anchor_verify.join(", ")
			),
		});
	}
	verify_checkout_migration_matches_bundle(&project, &bundle)?;

	let program_id = Address::from_str(&bundle.manifest.program_id).map_err(|_| {
		ReleaseError::InvalidAddress {
			value: bundle.manifest.program_id.clone(),
			reason: "bundle program_id is not a valid Solana address",
		}
	})?;

	let authority_raw = options
		.authority
		.clone()
		.or_else(|| env_cfg.upgrade_authority.clone())
		.ok_or_else(|| {
			ReleaseError::InvalidConfiguration {
				reason: format!(
					"upgrade authority required: pass `--authority` or set `upgrade_authority` \
					 under `[environments.{env_name}]`"
				),
			}
		})?;
	let payer_path = options
		.payer
		.clone()
		.or_else(|| env_cfg.payer.as_deref().map(expand_user_path));

	let deploy_mode = env_cfg.deploy_mode;
	let freezes = env_cfg.freezes_migrations();
	let file_digest = hex_to_32(&bundle.manifest.elf_file_sha256)?;

	if deploy_mode.uses_buffer() {
		let authority_addr = resolve_address_or_keypair(&authority_raw)?;
		let spill_addr = match &payer_path {
			Some(path) => read_signing_keypair(path).map_err(AnchorError::from)?.0,
			None => authority_addr,
		};

		let (staged_buffer, pending, buffer_authority_handoff) =
			if let Some(explicit_buffer) = &options.buffer {
				let parsed = Address::from_str(explicit_buffer).map_err(|_| {
					ReleaseError::InvalidAddress {
						value: explicit_buffer.clone(),
						reason: "`--buffer` must be a valid Solana public key",
					}
				})?;
				let client = JsonRpc::new(rpc_cluster.rpc(), timeout, rpc_cluster.is_loopback());
				let buffer_bin = fetch_deployed_program(&client, &parsed, true).map_err(|err| {
					ReleaseError::Rpc {
						method: "getAccountInfo",
						detail: err.to_string(),
					}
				})?;
				if buffer_bin.executable_hash != bundle.manifest.elf_sha256 {
					return Err(ReleaseError::OnChainHashMismatch {
						expected: bundle.manifest.elf_sha256,
						deployed: buffer_bin.executable_hash,
					});
				}
				let handoff = match buffer_bin.upgrade_authority {
					Some(current) if current == authority_addr => None,
					Some(_) => {
						let payer_label = payer_path.as_ref().map_or_else(
							|| "<BUFFER_AUTHORITY_KEYPAIR>".to_owned(),
							|p| p.display().to_string(),
						);
						Some(buffer_authority_handoff_command(
							&parsed.to_string(),
							&authority_addr.to_string(),
							&payer_label,
							&handoff_url,
						))
					}
					None => {
						return Err(ReleaseError::InvalidBundle {
							path: bundle.dir,
							reason: "pre-staged buffer is immutable and cannot transfer buffer \
							         authority"
								.to_owned(),
						});
					}
				};
				let (_verified_dir, verified_program) = bundle.stage_verified_program()?;
				let staged = Some(parsed.to_string());
				let pub_opts = PublicationOptions {
					freezes,
					buffer_address: staged.clone(),
					environment: Some(env_name.clone()),
				};
				let pending = begin_publication_attempt_for_release(
					&project.program_dir,
					&ledger_cluster,
					&ledger_rpc_key,
					&bundle.manifest.program_id,
					&verified_program,
					file_digest,
					&pub_opts,
					bundle.manifest.manifest_sha256.as_deref(),
				)
				.map_err(|err| {
					ReleaseError::Migration {
						reason: err.to_string(),
					}
				})?;
				(staged, pending, handoff)
			} else {
				let payer = payer_path.clone().ok_or_else(|| {
					ReleaseError::InvalidConfiguration {
						reason: format!(
							"staging a buffer requires `--payer` or `payer` under \
							 `[environments.{env_name}]` (or pass `--buffer <ADDRESS>` for an \
							 already-staged buffer)"
						),
					}
				})?;
				let (_verified_dir, verified_program) = bundle.stage_verified_program()?;
				let authority = resolve_upgrade_authority(&authority_raw);
				let program_address = resolve_program_address(
					options.program_keypair.clone(),
					options.upgrade_only || env_cfg.program_id.is_some(),
				);
				let request = DeploymentRequest {
					project: project.program_dir.clone(),
					program: Some(verified_program.clone()),
					program_address,
					upgrade_authority: authority,
					payer: payer.clone(),
					target: DeploymentTarget::from_cluster_arg(&cluster_raw),
					buffer_only: true,
					immutable: false,
					remote_command: options.remote_command.clone(),
				};
				let plan = prepare_deployment(&request)?;
				if plan.program_id() != bundle.manifest.program_id
					|| plan.program_digest() != file_digest
				{
					return Err(ReleaseError::InvalidBundle {
						path: bundle.dir,
						reason: format!(
							"deployment plan program ID {} does not match release bundle program \
							 ID {}",
							plan.program_id(),
							bundle.manifest.program_id
						),
					});
				}
				let approved = approve_deployment(
					&plan,
					options.yes,
					options.allow_mainnet,
					&mut DynConfirmer(confirmer),
				)?;
				plan.verify_inputs_unchanged()?;
				plan.verify_target_unchanged()?;
				// Reserve pending publication BEFORE staging the buffer so conflicts fail before writing on-chain.
				let pub_opts = PublicationOptions {
					freezes,
					buffer_address: None,
					environment: Some(env_name.clone()),
				};
				let pending = begin_publication_attempt_for_release(
					&project.program_dir,
					&ledger_cluster,
					&ledger_rpc_key,
					&bundle.manifest.program_id,
					&verified_program,
					file_digest,
					&pub_opts,
					bundle.manifest.manifest_sha256.as_deref(),
				)
				.map_err(|err| {
					ReleaseError::Migration {
						reason: err.to_string(),
					}
				})?;
				if let Err(err) = approved.execute(&mut DynRunner(runner)) {
					if let Some(attempt) = &pending
						&& attempt.fresh && err.is_unsent()
					{
						let _ = discard_unsent_publication(&project.program_dir, &attempt.pending);
					}
					return Err(ReleaseError::Deploy(err));
				}
				let handoff = Some(buffer_authority_handoff_command(
					"<BUFFER_PUBKEY>",
					&authority_addr.to_string(),
					&payer.display().to_string(),
					&handoff_url,
				));
				(None, pending, handoff)
			};

		let buffer_label = staged_buffer
			.clone()
			.unwrap_or_else(|| "<BUFFER_PUBKEY>".to_owned());
		let upgrade_proposal = build_upgrade_proposal_plan(
			&bundle.manifest.program_id,
			&buffer_label,
			&spill_addr.to_string(),
			&authority_addr.to_string(),
		)
		.expect("validated program_id always produces an upgrade proposal");

		let mut verify_transactions = Vec::new();
		if let Some(record_path) = bundle.build_record_path()
			&& !env_cfg.anchor_verify.is_empty()
		{
			let record = read_record(&record_path).map_err(|err| {
				ReleaseError::InvalidBundle {
					path: record_path,
					reason: err.to_string(),
				}
			})?;
			let witness = witness_from_build_record(&program_id, &record)?;
			let enc_label = match options.export_encoding {
				ExportEncoding::Base64 => "base64",
				ExportEncoding::Base58 => "base58",
			};
			for backend_name in &env_cfg.anchor_verify {
				let backend = AnchorBackend::from_str(backend_name)?;
				let (pda, txs) = export_unsigned_verify_txs_for_upgrade(
					&rpc_cluster,
					program_id,
					authority_addr,
					authority_addr,
					backend,
					&witness,
					options.priority_fee,
					options.export_encoding,
					timeout,
				)?;
				verify_transactions.push(SquadsVerifyEntry {
					backend: backend.as_str().to_owned(),
					pda: pda.to_string(),
					encoding: enc_label.to_owned(),
					transactions: txs,
				});
			}
		}

		let idl_transactions = if env_cfg.publish_idl {
			let local_idl = load_local_idl(&project.program_dir, Some(&bundle.idl_path()))?;
			export_idl_transactions_with_config(
				&rpc_cluster,
				program_id,
				&local_idl.value,
				authority_addr,
				authority_addr,
				options.priority_fee,
				options.export_encoding,
				timeout,
			)?
		} else {
			Vec::new()
		};

		let squads_bundle = SquadsReleaseBundle {
			schema_version: RELEASE_SCHEMA_VERSION,
			environment: env_name.clone(),
			cluster: display_cluster.clone(),
			program_id: bundle.manifest.program_id.clone(),
			authority: authority_addr.to_string(),
			payer: authority_addr.to_string(),
			buffer_address: buffer_label,
			elf_sha256: bundle.manifest.elf_sha256.clone(),
			buffer_authority_handoff,
			upgrade_proposal,
			verify_transactions,
			idl_transactions,
		};
		let squads_path = bundle.squads_bundle_path();
		let encoded = to_json_pretty_value(&squads_bundle_to_json_value(&squads_bundle));
		write_atomic(&squads_path, encoded.as_bytes())?;

		bundle.manifest.staged_buffer.clone_from(&staged_buffer);
		write_release_manifest(&bundle.dir, &bundle.manifest)?;

		return Ok(ReleaseShipOutcome {
			bundle_dir: bundle.dir,
			environment: env_name,
			cluster: display_cluster,
			program_id: bundle.manifest.program_id,
			deploy_mode,
			elf_sha256: bundle.manifest.elf_sha256,
			publication_recorded: pending.is_some(),
			publication_frozen: pending.is_some() && freezes,
			idl_published: false,
			verify_anchored: Vec::new(),
			squads_bundle_path: Some(squads_path),
			staged_buffer,
			finalized: false,
		});
	}

	// Direct EOA mode: reserve publication -> deploy bundle .so -> verify finalized on-chain
	// ProgramData -> commit receipt -> publish IDL -> anchor verify witnesses -> finalize.
	// If deployment already completed on an earlier attempt against the same target and
	// metadata failed partway, verify live finalized upgradeable bytecode and resume only
	// unfinished metadata steps.
	let auth_keypair = expand_user_path(&authority_raw);
	let payer_keypair = payer_path.unwrap_or_else(|| auth_keypair.clone());
	let publication_recorded = if bundle.manifest.deployed {
		if bundle.manifest.metadata_target.as_deref() != Some(target_scope.as_str()) {
			return Err(ReleaseError::InvalidBundle {
				path: bundle.dir,
				reason: "bundle deployment and metadata progress belongs to a different target; \
				         prepare a fresh bundle or retry against the original target"
					.to_owned(),
			});
		}
		let client = JsonRpc::new(rpc_cluster.rpc(), timeout, rpc_cluster.is_loopback());
		let live = fetch_finalized_program(&client, &program_id).map_err(|err| {
			ReleaseError::Rpc {
				method: "getMultipleAccounts",
				detail: err.to_string(),
			}
		})?;
		if live.loader != ProgramLoaderKind::BpfLoaderUpgradeable {
			return Err(ReleaseError::Rpc {
				method: "getMultipleAccounts",
				detail: format!(
					"program {program_id} is not a BPF Upgradeable Loader program with a \
					 ProgramData account"
				),
			});
		}
		if live.executable_hash != bundle.manifest.elf_sha256 {
			return Err(ReleaseError::OnChainHashMismatch {
				expected: bundle.manifest.elf_sha256,
				deployed: live.executable_hash,
			});
		}
		finalize_pending_publication_for_target(
			&project.program_dir,
			&ledger_cluster,
			&ledger_rpc_key,
			Some(&env_name),
			&bundle.manifest.program_id,
			&bundle.manifest.elf_file_sha256,
		)
		.map_err(|err| {
			ReleaseError::Migration {
				reason: err.to_string(),
			}
		})?
		.is_some()
	} else {
		let (_verified_dir, verified_program) = bundle.stage_verified_program()?;
		let program_address =
			resolve_program_address(options.program_keypair.clone(), options.upgrade_only);

		let request = DeploymentRequest {
			project: project.program_dir.clone(),
			program: Some(verified_program),
			program_address,
			upgrade_authority: UpgradeAuthority::Keypair(auth_keypair.clone()),
			payer: payer_keypair.clone(),
			target: DeploymentTarget::from_cluster_arg(&cluster_raw),
			buffer_only: false,
			immutable: false,
			remote_command: options.remote_command.clone(),
		};
		let plan = prepare_deployment(&request)?;
		if plan.program_id() != bundle.manifest.program_id || plan.program_digest() != file_digest {
			return Err(ReleaseError::InvalidBundle {
				path: bundle.dir,
				reason: format!(
					"deployment plan program ID {} does not match release bundle program ID {}",
					plan.program_id(),
					bundle.manifest.program_id
				),
			});
		}
		let approved = approve_deployment(
			&plan,
			options.yes,
			options.allow_mainnet,
			&mut DynConfirmer(confirmer),
		)?;
		plan.verify_inputs_unchanged()?;
		plan.verify_target_unchanged()?;

		let track_publication = !plan.is_local() || options.record_publication;
		let pending = if track_publication {
			let pub_opts = PublicationOptions {
				freezes,
				buffer_address: None,
				environment: Some(env_name.clone()),
			};
			begin_publication_attempt_for_release(
				&project.program_dir,
				&ledger_cluster,
				&ledger_rpc_key,
				plan.program_id(),
				Path::new(plan.program()),
				plan.program_digest(),
				&pub_opts,
				bundle.manifest.manifest_sha256.as_deref(),
			)
			.map_err(|err| {
				ReleaseError::Migration {
					reason: err.to_string(),
				}
			})?
		} else {
			None
		};

		if let Err(err) = approved.execute(&mut DynRunner(runner)) {
			if let Some(attempt) = &pending
				&& attempt.fresh
				&& err.is_unsent()
			{
				let _ = discard_unsent_publication(&project.program_dir, &attempt.pending);
			}
			return Err(ReleaseError::Deploy(err));
		}

		plan.verify_inputs_unchanged()?;
		plan.verify_publication()?;

		let recorded = if pending.is_some() {
			record_publication(
				&project.program_dir,
				&ledger_cluster,
				&ledger_rpc_key,
				plan.program_id(),
				Path::new(plan.program()),
				plan.program_digest(),
			)
			.map_err(|err| {
				ReleaseError::Migration {
					reason: err.to_string(),
				}
			})?
			.is_some()
		} else {
			false
		};
		bundle.manifest.deployed = true;
		bundle.manifest.metadata_target = Some(target_scope);
		write_release_manifest(&bundle.dir, &bundle.manifest)?;
		recorded
	};

	let idl_published = if env_cfg.publish_idl {
		if !bundle.manifest.idl_published {
			let local_idl = load_local_idl(&project.program_dir, Some(&bundle.idl_path()))?;
			let _ = publish_idl_with_config(
				&ClientOptions {
					cluster: cluster_raw.clone(),
				},
				&PublishOptions {
					local: &local_idl,
					authority: Some(&auth_keypair),
					payer: Some(payer_keypair.as_path()),
					priority_fee: options.priority_fee,
					export: false,
					export_authority: None,
					export_encoding: "base64",
					allow_mainnet: options.allow_mainnet,
				},
				timeout,
				confirm_attempts,
				confirm_interval,
			)?;
			bundle.manifest.idl_published = true;
			write_release_manifest(&bundle.dir, &bundle.manifest)?;
		}
		true
	} else {
		false
	};

	if let Some(record_path) = bundle.build_record_path()
		&& !env_cfg.anchor_verify.is_empty()
	{
		for backend_name in &env_cfg.anchor_verify {
			let backend = AnchorBackend::from_str(backend_name)?;
			let backend_label = backend.as_str().to_owned();
			if bundle.manifest.verify_anchored.contains(&backend_label) {
				continue;
			}
			let mut rec_opts = NativeRecordOptions::new(
				bundle.manifest.program_id.clone(),
				rpc_cluster.clone(),
				record_path.clone(),
			);
			rec_opts.authority = Some(auth_keypair.clone());
			if backend == AnchorBackend::Pmp {
				rec_opts.payer = Some(payer_keypair.clone());
			}
			rec_opts.priority_fee = options.priority_fee;
			rec_opts.backend = backend;
			rec_opts.confirmed = true;
			rec_opts.mainnet_acknowledged = options.allow_mainnet;
			let _ = record_program_native_with_config(
				&rec_opts,
				timeout,
				confirm_attempts,
				confirm_interval,
			)?;
			bundle.manifest.verify_anchored.push(backend_label);
			write_release_manifest(&bundle.dir, &bundle.manifest)?;
		}
	}

	let verify_anchored = bundle.manifest.verify_anchored.clone();
	bundle.manifest.finalized = true;
	write_release_manifest(&bundle.dir, &bundle.manifest)?;

	Ok(ReleaseShipOutcome {
		bundle_dir: bundle.dir,
		environment: env_name,
		cluster: display_cluster,
		program_id: bundle.manifest.program_id,
		deploy_mode,
		elf_sha256: bundle.manifest.elf_sha256,
		publication_recorded,
		publication_frozen: publication_recorded && freezes,
		idl_published,
		verify_anchored,
		squads_bundle_path: None,
		staged_buffer: None,
		finalized: true,
	})
}

/// Stage 4: verify that the finalized on-chain `ProgramData` SHA-256 matches the
/// release bundle, promote any matching `PendingPublication` (such as a staged
/// multisig buffer) into an immutable `PublicationReceipt`, and mark
/// `release.json` `finalized = true`.
///
/// # Errors
///
/// Returns [`ReleaseError::OnChainHashMismatch`] (`exit_code() == 2`) when the
/// live finalized executable hash does not match the bundle, or other
/// [`ReleaseError`] variants on bundle/RPC/ledger errors.
pub fn finalize_release(
	options: &ReleaseFinalizeOptions,
) -> Result<ReleaseFinalizeOutcome, ReleaseError> {
	finalize_release_with_timeout(options, DEFAULT_RPC_TIMEOUT)
}

pub(crate) fn finalize_release_with_timeout(
	options: &ReleaseFinalizeOptions,
	timeout: Duration,
) -> Result<ReleaseFinalizeOutcome, ReleaseError> {
	let project = Project::discover(&options.project)?;
	let release_cfg = project.release_config()?;
	let (env_name, env_cfg) = project.resolve_environment(options.env.as_deref())?;
	let mut bundle = resolve_bundle(&project, &release_cfg, &env_name, options.bundle.as_deref())?;

	let cluster_raw = resolve_target_string(&env_name, &env_cfg, options.cluster.as_deref())?;
	let rpc_cluster = Cluster::from_rpc_target(&cluster_raw).map_err(|_| {
		ReleaseError::InvalidCluster {
			reason: "target must be a known Solana cluster alias or safe HTTP(S) RPC URL"
				.to_owned(),
		}
	})?;
	require_mainnet_ack(&rpc_cluster, options.allow_mainnet)?;
	let display_cluster = rpc_cluster.display_name().to_owned();
	let PublicationTarget {
		cluster: ledger_cluster,
		rpc_key: ledger_rpc_key,
		..
	} = publication_target_identity(&rpc_cluster);
	let target_scope = format!("{ledger_cluster}|{ledger_rpc_key}");
	if bundle
		.manifest
		.metadata_target
		.as_deref()
		.is_some_and(|prev| prev != target_scope)
	{
		return Err(ReleaseError::InvalidBundle {
			path: bundle.dir,
			reason: "bundle deployment and metadata progress belongs to a different target; \
			         prepare a fresh bundle or finalize against the original target"
				.to_owned(),
		});
	}

	let program_id = Address::from_str(&bundle.manifest.program_id).map_err(|_| {
		ReleaseError::InvalidAddress {
			value: bundle.manifest.program_id.clone(),
			reason: "bundle program_id is not a valid Solana address",
		}
	})?;
	let client = JsonRpc::new(rpc_cluster.rpc(), timeout, rpc_cluster.is_loopback());
	let deployed = fetch_finalized_program(&client, &program_id).map_err(|err| {
		ReleaseError::Rpc {
			method: "getMultipleAccounts",
			detail: err.to_string(),
		}
	})?;
	if deployed.loader != ProgramLoaderKind::BpfLoaderUpgradeable {
		return Err(ReleaseError::Rpc {
			method: "getMultipleAccounts",
			detail: format!(
				"program {program_id} is not a BPF Upgradeable Loader program with a ProgramData \
				 account"
			),
		});
	}

	if deployed.executable_hash != bundle.manifest.elf_sha256 {
		return Err(ReleaseError::OnChainHashMismatch {
			expected: bundle.manifest.elf_sha256,
			deployed: deployed.executable_hash,
		});
	}

	let receipt = finalize_pending_publication_for_target(
		&project.program_dir,
		&ledger_cluster,
		&ledger_rpc_key,
		Some(&env_name),
		&bundle.manifest.program_id,
		&bundle.manifest.elf_file_sha256,
	)
	.map_err(|err| {
		ReleaseError::Migration {
			reason: err.to_string(),
		}
	})?;

	let unfinished_idl = env_cfg.publish_idl && !bundle.manifest.idl_published;
	let unfinished_verify = env_cfg
		.anchor_verify
		.iter()
		.any(|backend| !bundle.manifest.verify_anchored.contains(backend));
	if env_cfg.deploy_mode == DeployMode::Direct && (unfinished_idl || unfinished_verify) {
		bundle.manifest.deployed = true;
		bundle.manifest.finalized = false;
		bundle.manifest.metadata_target.get_or_insert(target_scope);
		write_release_manifest(&bundle.dir, &bundle.manifest)?;
		return Err(ReleaseError::PreflightFailed {
			reason: format!(
				"direct release for `{env_name}` has unfinished metadata steps \
				 (idlPublished={}, verifyAnchored={:?}); rerun `pina release ship --env \
				 {env_name} --bundle {}` against the same target (pass `--cluster <TARGET>` if \
				 overridden and `--allow-mainnet` when required) to complete them before \
				 finalizing",
				bundle.manifest.idl_published,
				bundle.manifest.verify_anchored,
				bundle.dir.display()
			),
		});
	}

	bundle.manifest.deployed = true;
	bundle.manifest.metadata_target = Some(target_scope);
	bundle.manifest.finalized = true;
	write_release_manifest(&bundle.dir, &bundle.manifest)?;

	Ok(ReleaseFinalizeOutcome {
		bundle_dir: bundle.dir,
		environment: env_name,
		cluster: display_cluster,
		program_id: bundle.manifest.program_id,
		elf_sha256: bundle.manifest.elf_sha256,
		on_chain_hash: deployed.executable_hash,
		receipt_committed: receipt.is_some(),
		frozen: receipt.as_ref().is_some_and(|r| r.freezes),
		finalized: true,
	})
}

/// Render a human-readable summary for [`ReleaseShipOutcome`].
#[must_use]
pub fn render_ship_text(outcome: &ReleaseShipOutcome) -> String {
	let mut out = String::new();
	let _ = writeln!(out, "Release shipped ({})", outcome.deploy_mode.as_str());
	let _ = writeln!(out, "  Bundle       {}", outcome.bundle_dir.display());
	let _ = writeln!(out, "  Environment  {}", outcome.environment);
	let _ = writeln!(out, "  Cluster      {}", outcome.cluster);
	let _ = writeln!(out, "  Program      {}", outcome.program_id);
	let _ = writeln!(out, "  ELF SHA-256  {}", outcome.elf_sha256);
	let _ = writeln!(
		out,
		"  Publication  recorded={} frozen={}",
		outcome.publication_recorded, outcome.publication_frozen
	);
	if let Some(buf) = &outcome.staged_buffer {
		let _ = writeln!(out, "  Buffer       {buf}");
	}
	if let Some(squads) = &outcome.squads_bundle_path {
		let _ = writeln!(out, "  Squads       {}", squads.display());
	}
	if outcome.idl_published {
		let _ = writeln!(out, "  IDL          published");
	}
	if !outcome.verify_anchored.is_empty() {
		let _ = writeln!(out, "  Verified     {}", outcome.verify_anchored.join(", "));
	}
	let _ = writeln!(out, "  Finalized    {}", outcome.finalized);
	out
}

/// Render a human-readable summary for [`ReleaseFinalizeOutcome`].
#[must_use]
pub fn render_finalize_text(outcome: &ReleaseFinalizeOutcome) -> String {
	let mut out = String::new();
	let _ = writeln!(out, "Release finalized");
	let _ = writeln!(out, "  Bundle       {}", outcome.bundle_dir.display());
	let _ = writeln!(out, "  Environment  {}", outcome.environment);
	let _ = writeln!(out, "  Cluster      {}", outcome.cluster);
	let _ = writeln!(out, "  Program      {}", outcome.program_id);
	let _ = writeln!(out, "  On-chain     {}", outcome.on_chain_hash);
	let _ = writeln!(
		out,
		"  Receipt      committed={} frozen={}",
		outcome.receipt_committed, outcome.frozen
	);
	out
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

struct DynRunner<'a>(&'a mut dyn CommandRunner);

impl CommandRunner for DynRunner<'_> {
	fn run(
		&mut self,
		program: &std::ffi::OsStr,
		args: &[std::ffi::OsString],
		env: &[(String, String)],
		current_dir: &Path,
	) -> std::io::Result<crate::deploy::CommandStatus> {
		self.0.run(program, args, env, current_dir)
	}
}

struct DynConfirmer<'a>(&'a mut dyn DeploymentConfirmer);

impl DeploymentConfirmer for DynConfirmer<'_> {
	fn confirm(&mut self, prompt: &str) -> std::io::Result<bool> {
		self.0.confirm(prompt)
	}
}

#[inline(never)]
fn parse_release_manifest(path: &Path, raw: &[u8]) -> Result<ReleaseManifest, ReleaseError> {
	let bad = |reason: String| {
		ReleaseError::InvalidBundle {
			path: path.to_path_buf(),
			reason,
		}
	};
	let text = std::str::from_utf8(raw).map_err(|e| bad(e.to_string()))?;
	let value: serde_json::Value = serde_json::from_str(text).map_err(|e| bad(e.to_string()))?;
	let obj = value
		.as_object()
		.ok_or_else(|| bad("release.json must be a JSON object".to_owned()))?;
	let req_str = |key: &str| -> Result<String, ReleaseError> {
		obj.get(key)
			.and_then(serde_json::Value::as_str)
			.map(str::to_owned)
			.ok_or_else(|| bad(format!("missing or invalid string field `{key}`")))
	};
	let opt_str = |key: &str| -> Result<Option<String>, ReleaseError> {
		match obj.get(key) {
			None | Some(serde_json::Value::Null) => Ok(None),
			Some(serde_json::Value::String(text)) => Ok(Some(text.clone())),
			Some(_) => {
				Err(bad(format!(
					"optional string field `{key}` must be a string"
				)))
			}
		}
	};
	let req_bool = |key: &str| -> Result<bool, ReleaseError> {
		obj.get(key)
			.and_then(serde_json::Value::as_bool)
			.ok_or_else(|| bad(format!("missing or invalid boolean field `{key}`")))
	};
	let opt_bool = |key: &str| -> bool {
		obj.get(key)
			.and_then(serde_json::Value::as_bool)
			.unwrap_or(false)
	};
	let opt_str_list = |key: &str| -> Vec<String> {
		obj.get(key)
			.and_then(serde_json::Value::as_array)
			.map(|arr| {
				arr.iter()
					.filter_map(serde_json::Value::as_str)
					.map(str::to_owned)
					.collect()
			})
			.unwrap_or_default()
	};
	let schema_version = obj
		.get("schemaVersion")
		.and_then(serde_json::Value::as_u64)
		.and_then(|v| u32::try_from(v).ok())
		.ok_or_else(|| bad("missing or invalid `schemaVersion`".to_owned()))?;
	let deploy_mode = match req_str("deployMode")?.as_str() {
		"direct" => DeployMode::Direct,
		"buffer" => DeployMode::Buffer,
		"squads" => DeployMode::Squads,
		other => return Err(bad(format!("unknown deployMode `{other}`"))),
	};
	Ok(ReleaseManifest {
		schema_version,
		environment: req_str("environment")?,
		cluster: req_str("cluster")?,
		program_id: req_str("programId")?,
		library_name: req_str("libraryName")?,
		git_revision: req_str("gitRevision")?,
		verifiable: req_bool("verifiable")?,
		deploy_mode,
		freeze_migrations: req_bool("freezeMigrations")?,
		publish_idl: req_bool("publishIdl")?,
		anchor_verify: opt_str_list("anchorVerify"),
		elf_sha256: req_str("elfSha256")?,
		elf_file_sha256: req_str("elfFileSha256")?,
		idl_sha256: req_str("idlSha256")?,
		build_record_sha256: opt_str("buildRecordSha256")?,
		manifest_sha256: opt_str("manifestSha256")?,
		compute_units_sha256: opt_str("computeUnitsSha256")?,
		staged_buffer: opt_str("stagedBuffer")?,
		metadata_target: opt_str("metadataTarget")?,
		deployed: opt_bool("deployed"),
		idl_published: opt_bool("idlPublished"),
		verify_anchored: opt_str_list("verifyAnchored"),
		finalized: opt_bool("finalized"),
	})
}

#[allow(clippy::too_many_arguments)]
fn bundle_content_hash(
	environment: &str,
	program_id: &str,
	git_revision: &str,
	elf_sha256: &str,
	elf_file_sha256: &str,
	idl_sha256: &str,
	build_record_sha256: Option<&str>,
	manifest_sha256: Option<&str>,
	compute_units_sha256: Option<&str>,
) -> String {
	let mut hasher = Sha256::new();
	for part in [
		environment,
		program_id,
		git_revision,
		elf_sha256,
		elf_file_sha256,
		idl_sha256,
		build_record_sha256.unwrap_or(""),
		manifest_sha256.unwrap_or(""),
		compute_units_sha256.unwrap_or(""),
	] {
		hasher.update(part.as_bytes());
		hasher.update(b"\0");
	}
	let digest = hasher.finalize();
	let mut out = String::with_capacity(64);
	for byte in digest {
		let _ = write!(out, "{byte:02x}");
	}
	out
}

fn verify_checkout_migration_matches_bundle(
	project: &Project,
	bundle: &ReleaseBundle,
) -> Result<(), ReleaseError> {
	let manifest_path = project.program_dir.join(MANIFEST_PATH);
	match (&bundle.manifest.manifest_sha256, manifest_path.is_file()) {
		(Some(expected), true) => {
			let bytes = fs::read(&manifest_path).map_err(io_err(&manifest_path))?;
			let actual = sha256_hex(&bytes);
			if actual != *expected {
				return Err(ReleaseError::BundleTampered {
					path: manifest_path,
					reason: format!(
						"checkout migration manifest changed since release prepare (expected \
						 {expected}, got {actual})"
					),
				});
			}
			Ok(())
		}
		(Some(_), false) => {
			Err(ReleaseError::BundleTampered {
				path: manifest_path,
				reason: "migration manifest disappeared since release prepare".to_owned(),
			})
		}
		(None, true) => {
			Err(ReleaseError::BundleTampered {
				path: manifest_path,
				reason: "checkout gained a migration manifest after release prepare".to_owned(),
			})
		}
		(None, false) => Ok(()),
	}
}

fn require_mainnet_ack(cluster: &Cluster, allow_mainnet: bool) -> Result<(), ReleaseError> {
	if cluster.requires_mainnet_acknowledgement() && !allow_mainnet {
		return Err(ReleaseError::MainnetAcknowledgementRequired);
	}
	Ok(())
}

fn resolve_bundle(
	project: &Project,
	release_cfg: &ReleaseConfig,
	env_name: &str,
	explicit: Option<&Path>,
) -> Result<ReleaseBundle, ReleaseError> {
	let bundle = match explicit {
		Some(dir) => ReleaseBundle::load_and_verify(dir)?,
		None => ReleaseBundle::find_latest(&releases_root(project, release_cfg), env_name)?,
	};
	if bundle.manifest.environment != env_name {
		return Err(ReleaseError::InvalidBundle {
			path: bundle.dir,
			reason: format!(
				"bundle was prepared for environment `{}` but invoked for `{env_name}`",
				bundle.manifest.environment
			),
		});
	}
	Ok(bundle)
}

fn resolve_target_string(
	env_name: &str,
	env_cfg: &EnvironmentConfig,
	override_cluster: Option<&str>,
) -> Result<String, ReleaseError> {
	match override_cluster {
		Some(explicit) => Ok(explicit.to_owned()),
		None => {
			env_cfg
				.resolve_cluster_target(env_name)
				.map_err(ReleaseError::from)
		}
	}
}

fn rehearse_network_from_target(raw: &str) -> RehearseNetwork {
	match raw {
		"mainnet" | "mainnet-beta" => RehearseNetwork::Cluster(RehearseCluster::Mainnet),
		"devnet" => RehearseNetwork::Cluster(RehearseCluster::Devnet),
		"testnet" => RehearseNetwork::Cluster(RehearseCluster::Testnet),
		"localnet" | "localhost" => RehearseNetwork::RpcUrl("http://127.0.0.1:8899".to_owned()),
		url => RehearseNetwork::RpcUrl(url.to_owned()),
	}
}

fn resolve_upgrade_authority(raw: &str) -> UpgradeAuthority {
	let expanded = expand_user_path(raw);
	if expanded.exists() {
		return UpgradeAuthority::Keypair(expanded);
	}
	if raw.parse::<Address>().is_ok() {
		return UpgradeAuthority::Address(raw.to_owned());
	}
	UpgradeAuthority::Keypair(expanded)
}

fn resolve_address_or_keypair(raw: &str) -> Result<Address, ReleaseError> {
	let expanded = expand_user_path(raw);
	if expanded.is_file() {
		return Ok(read_signing_keypair(&expanded)
			.map_err(AnchorError::from)?
			.0);
	}
	Address::from_str(raw).map_err(|_| {
		ReleaseError::InvalidAddress {
			value: raw.to_owned(),
			reason: "authority must be an existing keypair file or a valid Solana address",
		}
	})
}

fn resolve_program_address(program_keypair: Option<PathBuf>, upgrade_only: bool) -> ProgramAddress {
	if let Some(keypair) = program_keypair {
		ProgramAddress::Keypair(keypair)
	} else if upgrade_only {
		ProgramAddress::DeclaredId
	} else {
		ProgramAddress::ConventionalKeypair
	}
}

fn io_err(path: &Path) -> impl FnOnce(std::io::Error) -> ReleaseError + '_ {
	move |source| {
		ReleaseError::Io {
			path: path.to_path_buf(),
			source,
		}
	}
}

#[inline(never)]
fn to_json_pretty_value(value: &serde_json::Value) -> String {
	serde_json::to_string_pretty(value).unwrap_or_default()
}

fn insert_opt_str(value: &mut serde_json::Value, key: &str, item: Option<String>) {
	if let Some(text) = item {
		value[key] = serde_json::Value::String(text);
	}
}

#[inline(never)]
fn manifest_to_json_value(m: &ReleaseManifest) -> serde_json::Value {
	let mut value = serde_json::json!({
		"schemaVersion": m.schema_version,
		"environment": m.environment,
		"cluster": m.cluster,
		"programId": m.program_id,
		"libraryName": m.library_name,
		"gitRevision": m.git_revision,
		"verifiable": m.verifiable,
		"deployMode": m.deploy_mode.as_str(),
		"freezeMigrations": m.freeze_migrations,
		"publishIdl": m.publish_idl,
		"anchorVerify": m.anchor_verify,
		"elfSha256": m.elf_sha256,
		"elfFileSha256": m.elf_file_sha256,
		"idlSha256": m.idl_sha256,
		"deployed": m.deployed,
		"idlPublished": m.idl_published,
		"verifyAnchored": m.verify_anchored,
		"finalized": m.finalized,
	});
	insert_opt_str(
		&mut value,
		"buildRecordSha256",
		m.build_record_sha256.clone(),
	);
	insert_opt_str(&mut value, "manifestSha256", m.manifest_sha256.clone());
	insert_opt_str(
		&mut value,
		"computeUnitsSha256",
		m.compute_units_sha256.clone(),
	);
	insert_opt_str(&mut value, "stagedBuffer", m.staged_buffer.clone());
	insert_opt_str(&mut value, "metadataTarget", m.metadata_target.clone());
	value
}

#[derive(Debug, Eq, PartialEq)]
struct PublicationTarget {
	cluster: String,
	rpc_key: String,
	handoff_url: String,
}

/// Canonical ledger cluster, non-secret ledger RPC target key, and handoff `--url`
/// label for `rpc_cluster`.
///
/// Named clusters match the exact `cluster` / `rpc_url` pairs written by
/// `pina deploy` so `pina release finalize` promotes buffer reservations created
/// by either `pina release ship` or `pina deploy --env <ENV> --buffer-only`.
/// Custom RPC endpoints fold a non-secret route hash into the ledger key so two
/// routes on the same origin cannot cross-promote each other, while omitting
/// raw credentials and leaving `--url <RPC_URL>` for the operator at handoff.
fn publication_target_identity(rpc_cluster: &Cluster) -> PublicationTarget {
	match rpc_cluster.display_name() {
		"mainnet" => {
			PublicationTarget {
				cluster: "mainnet-beta".to_owned(),
				rpc_key: "https://api.mainnet.solana.com".to_owned(),
				handoff_url: "mainnet-beta".to_owned(),
			}
		}
		"devnet" => {
			PublicationTarget {
				cluster: "devnet".to_owned(),
				rpc_key: "https://api.devnet.solana.com".to_owned(),
				handoff_url: "devnet".to_owned(),
			}
		}
		"testnet" => {
			PublicationTarget {
				cluster: "testnet".to_owned(),
				rpc_key: "https://api.testnet.solana.com".to_owned(),
				handoff_url: "testnet".to_owned(),
			}
		}
		"localnet" => {
			PublicationTarget {
				cluster: "localnet".to_owned(),
				rpc_key: "http://127.0.0.1:8899".to_owned(),
				handoff_url: "localnet".to_owned(),
			}
		}
		origin => {
			let route_path = url::Url::parse(rpc_cluster.rpc())
				.map(|u| u.path().trim_end_matches('/').to_owned())
				.unwrap_or_default();
			let route_hash = sha256_hex(format!("{origin}{route_path}").as_bytes());
			PublicationTarget {
				cluster: "custom".to_owned(),
				rpc_key: format!("{origin}#route:{}", &route_hash[..16]),
				handoff_url: "<RPC_URL>".to_owned(),
			}
		}
	}
}

#[inline(never)]
fn squads_bundle_to_json_value(bundle: &SquadsReleaseBundle) -> serde_json::Value {
	let accounts: Vec<serde_json::Value> = bundle
		.upgrade_proposal
		.accounts
		.iter()
		.map(|a| {
			serde_json::json!({
				"role": a.role,
				"address": a.address,
				"writable": a.writable,
				"signer": a.signer,
			})
		})
		.collect();
	let verify: Vec<serde_json::Value> = bundle
		.verify_transactions
		.iter()
		.map(|v| {
			serde_json::json!({
				"backend": v.backend,
				"pda": v.pda,
				"encoding": v.encoding,
				"transactions": v.transactions,
			})
		})
		.collect();
	let mut value = serde_json::json!({
		"schemaVersion": bundle.schema_version,
		"environment": bundle.environment,
		"cluster": bundle.cluster,
		"programId": bundle.program_id,
		"authority": bundle.authority,
		"payer": bundle.payer,
		"bufferAddress": bundle.buffer_address,
		"elfSha256": bundle.elf_sha256,
		"upgradeProposal": {
			"program_id": bundle.upgrade_proposal.program_id,
			"instruction_data_base64": bundle.upgrade_proposal.instruction_data_base64,
			"accounts": accounts,
		},
		"verifyTransactions": verify,
		"idlTransactions": bundle.idl_transactions,
	});
	if let Some(handoff) = &bundle.buffer_authority_handoff {
		value["bufferAuthorityHandoff"] = serde_json::json!({
			"program": handoff.program,
			"args": handoff.args,
			"env": handoff.env,
		});
	}
	value
}

fn write_release_manifest(dir: &Path, manifest: &ReleaseManifest) -> Result<(), ReleaseError> {
	let encoded = to_json_pretty_value(&manifest_to_json_value(manifest));
	write_atomic(&dir.join(RELEASE_MANIFEST_FILE), encoded.as_bytes())?;
	Ok(())
}

fn verify_pinned_file(dir: &Path, filename: &str, expected: &str) -> Result<(), ReleaseError> {
	let path = dir.join(filename);
	let bytes = fs::read(&path).map_err(|_| {
		ReleaseError::BundleTampered {
			path: path.clone(),
			reason: format!("pinned artifact `{filename}` is missing or unreadable"),
		}
	})?;
	let actual = sha256_hex(&bytes);
	if actual != expected {
		return Err(ReleaseError::BundleTampered {
			path,
			reason: format!("SHA-256 mismatch (expected {expected}, got {actual})"),
		});
	}
	Ok(())
}

fn sha256_hex(bytes: &[u8]) -> String {
	let digest = Sha256::digest(bytes);
	let mut out = String::with_capacity(64);
	for byte in digest {
		let _ = write!(out, "{byte:02x}");
	}
	out
}

fn hex_to_32(hex: &str) -> Result<[u8; 32], ReleaseError> {
	let bad = || {
		ReleaseError::InvalidBundle {
			path: PathBuf::from(RELEASE_MANIFEST_FILE),
			reason: "expected 64-character hex SHA-256 digest".to_owned(),
		}
	};
	if hex.len() != 64 {
		return Err(bad());
	}
	let mut out = [0u8; 32];
	for (slot, pair) in out.iter_mut().zip(hex.as_bytes().as_chunks::<2>().0) {
		*slot = std::str::from_utf8(pair)
			.ok()
			.and_then(|pair_str| u8::from_str_radix(pair_str, 16).ok())
			.ok_or_else(bad)?;
	}
	Ok(out)
}

fn detect_git_revision(root: &Path) -> String {
	Command::new("git")
		.args(["rev-parse", "HEAD"])
		.current_dir(root)
		.output()
		.ok()
		.filter(|output| output.status.success())
		.and_then(|output| String::from_utf8(output.stdout).ok())
		.map(|text| text.trim().to_owned())
		.filter(|rev| rev.len() == 40)
		.unwrap_or_else(|| "untracked".to_owned())
}

#[cfg(test)]
mod tests {
	use std::ffi::OsStr;
	use std::ffi::OsString;
	use std::io::BufRead as _;
	use std::io::BufReader;
	use std::net::TcpListener;
	use std::thread;

	use base64::Engine as _;
	use ed25519_dalek::SigningKey;
	use serde_json::json;

	use super::*;
	use crate::deploy::CommandStatus;
	use crate::solana_loader::BPF_LOADER_UPGRADEABLE;

	const TEST_PROGRAM_ID: &str = "Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS";

	struct FakeRunner {
		exit_code: i32,
		calls: Vec<Vec<String>>,
	}

	impl CommandRunner for FakeRunner {
		fn run(
			&mut self,
			program: &OsStr,
			args: &[OsString],
			_env: &[(String, String)],
			_current_dir: &Path,
		) -> std::io::Result<CommandStatus> {
			let mut cmd = vec![program.to_string_lossy().into_owned()];
			cmd.extend(args.iter().map(|a| a.to_string_lossy().into_owned()));
			self.calls.push(cmd);
			Ok(CommandStatus {
				success: self.exit_code == 0,
				code: Some(self.exit_code),
			})
		}
	}

	struct AutoConfirmer;

	impl DeploymentConfirmer for AutoConfirmer {
		fn confirm(&mut self, _prompt: &str) -> std::io::Result<bool> {
			Ok(true)
		}
	}

	fn sample_sbf_elf(tag: u8) -> Vec<u8> {
		let mut elf = vec![0u8; 64];
		elf[0..4].copy_from_slice(b"\x7fELF");
		elf[4] = 2; // ELFCLASS64
		elf[5] = 1; // ELFDATA2LSB
		elf[18..20].copy_from_slice(&263_u16.to_le_bytes()); // EM_SBF
		elf[63] = tag;
		elf
	}

	fn write_keypair(dir: &Path, name: &str, seed: [u8; 32]) -> (PathBuf, Address) {
		let key = SigningKey::from_bytes(&seed);
		let addr = Address::from(key.verifying_key().to_bytes());
		let path = dir.join(name);
		let bytes = key.to_keypair_bytes();
		fs::write(&path, serde_json::to_vec(bytes.as_slice()).unwrap()).unwrap();
		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt;
			fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
		}
		(path, addr)
	}

	fn write_build_record_v2(dir: &Path, elf: &[u8]) -> (PathBuf, PathBuf, String) {
		let elf_sha256 = executable_hash_bytes(elf);
		let elf_path = dir.join(format!("rel_prog-{elf_sha256}.so"));
		let path = dir.join(format!("rel_prog-{elf_sha256}.json"));
		fs::write(&elf_path, elf).unwrap();
		let doc = json!({
			"$schema": crate::verify_schema::BUILD_RECORD_SCHEMA_URI,
			"schemaVersion": "2.0.0",
			"_type": crate::verify_builder::IN_TOTO_STATEMENT_TYPE,
			"subject": [{"name": "rel_prog.so", "digest": {"sha256": elf_sha256}}],
			"predicateType": crate::verify_builder::PINA_SBF_PREDICATE_TYPE,
			"predicate": {
				"buildType": crate::verify_builder::PINA_SBF_BUILD_TYPE,
				"builderId": "https://pina.rs/builders/pina-cli@0.22.0",
				"builderImage": "ghcr.io/pina-rs/sbf-builder:v1.58-cbf4.6.0",
				"containerRuntime": "docker",
				"platform": "linux/amd64",
				"network": "none",
				"readOnlyRootfs": true,
				"capDropAll": true,
				"noNewPrivileges": true,
				"sourceDateEpoch": "0"
			},
			"packageName": "rel_prog",
			"libraryName": "rel_prog",
			"executableHash": elf_sha256,
			"build": {
				"mountPath": ".",
				"workspacePath": ".",
				"programPath": ".",
				"libraryName": "rel_prog",
				"features": ["bpf-entrypoint"],
				"defaultFeatures": true,
				"cargoLockSha256": "a".repeat(64)
			},
			"source": {
				"repository": "https://github.com/pina-rs/pina",
				"revision": "0123456789abcdef0123456789abcdef01234567",
				"sourceTreeSha256": "b".repeat(64),
				"dirty": false
			},
			"toolchain": {
				"driver": "cargo-build-sbf",
				"driverVersion": "4.6.0",
				"agaveVersion": "4.4.2",
				"platformToolsVersion": "v1.58",
				"platformToolsSha256": "c".repeat(64),
				"sbpfArch": "v3",
				"rustVersion": "1.95.0",
				"builderImage": "ghcr.io/pina-rs/sbf-builder:v1.58-cbf4.6.0"
			},
			"buildTimeAudit": null,
			"reproduce": {
				"requiresPina": false,
				"steps": ["echo reproduce"]
			},
			"diagnostics": []
		});
		fs::write(&path, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
		(elf_path, path, elf_sha256)
	}

	fn toml_path(path: &Path) -> String {
		path.display().to_string().replace('\\', "\\\\")
	}

	fn make_release_project(dir: &Path, auth: &str, payer: &str) -> PathBuf {
		let auth = auth.replace('\\', "\\\\");
		let payer = payer.replace('\\', "\\\\");
		let proj = dir.join("proj");
		fs::create_dir_all(proj.join("src")).unwrap();
		fs::write(
			proj.join("Cargo.toml"),
			"[package]\nname = \"rel_prog\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
		)
		.unwrap();
		fs::write(
			proj.join("src/lib.rs"),
			format!(
				"use pina::*;\ndeclare_id!(\"{TEST_PROGRAM_ID}\");\n#[discriminator]\nenum Kind \
				 {{ State = 1 }}\n#[account(discriminator = Kind::State, migrations)]\nstruct \
				 State {{ value: u64 }}\n"
			),
		)
		.unwrap();
		fs::write(
			proj.join("pina.toml"),
			format!(
				"[release]\ndefault_env = \"devnet\"\n\n[environments.devnet]\ncluster = \
				 \"devnet\"\nprogram_id = \"{TEST_PROGRAM_ID}\"\nupgrade_authority = \
				 \"{auth}\"\npayer = \"{payer}\"\nfreeze_migrations = false\nverifiable = \
				 false\npublish_idl = false\n\n[environments.mainnet]\ncluster = \
				 \"mainnet\"\nprogram_id = \"{TEST_PROGRAM_ID}\"\nupgrade_authority = \
				 \"{auth}\"\npayer = \"{payer}\"\ndeploy_mode = \"squads\"\nfreeze_migrations = \
				 true\nverifiable = true\npublish_idl = true\nanchor_verify = [\"pmp\", \
				 \"otter-verify\"]\n"
			),
		)
		.unwrap();
		fs::write(
			proj.join(COMPUTE_UNITS_FILE),
			r#"{"schemaVersion":1,"measurement":"surfpool-simulation-max","instructions":{}}"#,
		)
		.unwrap();
		crate::migrations::create_migrations(&proj).expect("init migrations");
		proj
	}

	struct MockRpcHandle {
		stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
		program_elf: Option<std::sync::Arc<std::sync::Mutex<Option<Vec<u8>>>>>,
		fail_send_tx_after: Option<std::sync::Arc<std::sync::Mutex<Option<usize>>>>,
		genesis_hash: Option<std::sync::Arc<std::sync::Mutex<String>>>,
		loader_v2: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
		handle: Option<thread::JoinHandle<()>>,
	}

	impl MockRpcHandle {
		fn set_program_elf(&self, elf: Option<Vec<u8>>) {
			*self
				.program_elf
				.as_ref()
				.expect("program_elf")
				.lock()
				.unwrap() = elf;
		}

		fn set_fail_send_tx_after(&self, limit: Option<usize>) {
			*self
				.fail_send_tx_after
				.as_ref()
				.expect("fail_send_tx_after")
				.lock()
				.unwrap() = limit;
		}

		fn set_genesis_hash(&self, hash: &str) {
			*self
				.genesis_hash
				.as_ref()
				.expect("genesis_hash")
				.lock()
				.unwrap() = hash.to_owned();
		}

		fn set_loader_v2(&self, v2: bool) {
			self.loader_v2
				.as_ref()
				.expect("loader_v2")
				.store(v2, std::sync::atomic::Ordering::Relaxed);
		}

		fn join(mut self) -> thread::Result<()> {
			self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
			self.handle.take().expect("handle").join()
		}
	}

	impl Drop for MockRpcHandle {
		fn drop(&mut self) {
			self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
		}
	}

	fn spawn_mock_rpc(responses: Vec<String>) -> (String, MockRpcHandle) {
		let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
		listener.set_nonblocking(true).expect("nonblocking");
		let url = format!(
			"http://{}/rpc?api-key=secret",
			listener.local_addr().unwrap()
		);
		let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
		let stop_thread = std::sync::Arc::clone(&stop);
		let handle = thread::spawn(move || {
			let mut served = 0usize;
			while !stop_thread.load(std::sync::atomic::Ordering::Relaxed)
				&& served < responses.len()
			{
				let Ok((mut stream, _)) = listener.accept() else {
					thread::sleep(Duration::from_millis(1));
					continue;
				};
				stream.set_nonblocking(false).expect("blocking");
				let body = &responses[served];
				served += 1;
				let mut reader = BufReader::new(stream.try_clone().expect("clone"));
				let mut content_length = 0usize;
				loop {
					let mut line = String::new();
					let _ = reader.read_line(&mut line);
					if line.trim().is_empty() {
						break;
					}
					if let Some((k, v)) = line.trim().split_once(':')
						&& k.eq_ignore_ascii_case("content-length")
					{
						content_length = v.trim().parse().unwrap_or(0);
					}
				}
				let mut req_body = vec![0u8; content_length];
				std::io::Read::read_exact(&mut reader, &mut req_body).expect("read");
				let reply = format!(
					"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
					 {}\r\nConnection: close\r\n\r\n{body}",
					body.len()
				);
				stream.write_all(reply.as_bytes()).expect("write");
			}
		});
		(
			url,
			MockRpcHandle {
				stop,
				program_elf: None,
				fail_send_tx_after: None,
				genesis_hash: None,
				loader_v2: None,
				handle: Some(handle),
			},
		)
	}

	fn canonical_programdata(program_id: &Address) -> Address {
		let loader = Address::from_str_const(BPF_LOADER_UPGRADEABLE);
		Address::find_program_address(&[program_id.as_ref()], &loader).0
	}

	fn program_and_programdata_accounts(
		program_id: &Address,
		authority: Option<Address>,
		elf: &[u8],
		deployed_slot: u64,
	) -> (serde_json::Value, serde_json::Value) {
		let pd = canonical_programdata(program_id);
		let mut prog_data = vec![0u8; 36];
		prog_data[0..4].copy_from_slice(&2_u32.to_le_bytes());
		prog_data[4..36].copy_from_slice(pd.as_ref());
		let mut pd_bytes = vec![0u8; 45 + elf.len()];
		pd_bytes[0..4].copy_from_slice(&3_u32.to_le_bytes());
		pd_bytes[4..12].copy_from_slice(&deployed_slot.to_le_bytes());
		let auth = authority.expect("program_authority");
		pd_bytes[12] = 1;
		pd_bytes[13..45].copy_from_slice(auth.as_ref());
		pd_bytes[45..].copy_from_slice(elf);
		(
			json!({
				"lamports": 1_000_000,
				"owner": BPF_LOADER_UPGRADEABLE,
				"executable": true,
				"data": [base64::engine::general_purpose::STANDARD.encode(&prog_data), "base64"]
			}),
			json!({
				"lamports": 10_000_000,
				"owner": BPF_LOADER_UPGRADEABLE,
				"executable": false,
				"data": [base64::engine::general_purpose::STANDARD.encode(&pd_bytes), "base64"]
			}),
		)
	}

	fn buffer_account_value(authority: Option<Address>, elf: &[u8]) -> serde_json::Value {
		let mut buf_bytes = vec![0u8; 37 + elf.len()];
		buf_bytes[0..4].copy_from_slice(&1_u32.to_le_bytes());
		if let Some(auth) = authority {
			buf_bytes[4] = 1;
			buf_bytes[5..37].copy_from_slice(auth.as_ref());
		}
		buf_bytes[37..].copy_from_slice(elf);
		json!({
			"lamports": 5_000_000,
			"owner": BPF_LOADER_UPGRADEABLE,
			"executable": false,
			"data": [base64::engine::general_purpose::STANDARD.encode(&buf_bytes), "base64"]
		})
	}

	struct SmartMockRpcConfig {
		program_id: Address,
		program_authority: Option<Address>,
		program_elf: Option<Vec<u8>>,
		buffer: Option<(Address, Option<Address>, Vec<u8>)>,
		fail_send_tx_after: Option<usize>,
		with_query: bool,
	}

	fn spawn_smart_mock_rpc(cfg: SmartMockRpcConfig) -> (String, MockRpcHandle) {
		let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
		listener.set_nonblocking(true).expect("nonblocking");
		let addr = listener.local_addr().unwrap();
		let url = if cfg.with_query {
			format!("http://{addr}/rpc?api-key=secret")
		} else {
			format!("http://{addr}")
		};
		let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
		let stop_thread = std::sync::Arc::clone(&stop);
		let elf_cell = std::sync::Arc::new(std::sync::Mutex::new(cfg.program_elf));
		let elf_thread = std::sync::Arc::clone(&elf_cell);
		let fail_cell = std::sync::Arc::new(std::sync::Mutex::new(cfg.fail_send_tx_after));
		let fail_thread = std::sync::Arc::clone(&fail_cell);
		let genesis_cell = std::sync::Arc::new(std::sync::Mutex::new(
			"11111111111111111111111111111111".to_owned(),
		));
		let genesis_thread = std::sync::Arc::clone(&genesis_cell);
		let v2_cell = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
		let v2_thread = std::sync::Arc::clone(&v2_cell);
		let handle = thread::spawn(move || {
			let prog_str = cfg.program_id.to_string();
			let pd_str = canonical_programdata(&cfg.program_id).to_string();
			let blockhash_b58 = bs58::encode([3u8; 32]).into_string();
			let mut sends = 0usize;
			while !stop_thread.load(std::sync::atomic::Ordering::Relaxed) {
				let Ok((mut stream, _)) = listener.accept() else {
					thread::sleep(Duration::from_millis(1));
					continue;
				};
				stream.set_nonblocking(false).expect("blocking");
				let mut reader = BufReader::new(stream.try_clone().expect("clone"));
				let mut content_length = 0usize;
				loop {
					let mut line = String::new();
					let _ = reader.read_line(&mut line);
					if line.trim().is_empty() {
						break;
					}
					if let Some((k, v)) = line.trim().split_once(':')
						&& k.eq_ignore_ascii_case("content-length")
					{
						content_length = v.trim().parse().unwrap_or(0);
					}
				}
				let mut req_body = vec![0u8; content_length];
				let _ = std::io::Read::read_exact(&mut reader, &mut req_body);
				let req: serde_json::Value =
					serde_json::from_slice(&req_body).unwrap_or_else(|_| json!({}));
				let method = req["method"].as_str().unwrap_or("");
				let id = req.get("id").cloned().unwrap_or_else(|| json!(1));
				let current_elf = elf_thread.lock().unwrap().clone();
				let body = match method {
					"getGenesisHash" => {
						let hash = genesis_thread.lock().unwrap().clone();
						json!({"jsonrpc":"2.0","id":id,"result":hash})
					}
					"getVersion" => {
						json!({"jsonrpc":"2.0","id":id,"result":{"solana-core":"2.2.0"}})
					}
					"getLatestBlockhash" => {
						json!({"jsonrpc":"2.0","id":id,"result":{"value":{"blockhash":blockhash_b58}}})
					}
					"getMinimumBalanceForRentExemption" => {
						json!({"jsonrpc":"2.0","id":id,"result":1_500_000})
					}
					"sendTransaction" => {
						let idx = sends;
						sends += 1;
						let limit = *fail_thread.lock().unwrap();
						if limit.is_some_and(|l| idx >= l) {
							json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":"simulated tx failure"}})
						} else {
							json!({"jsonrpc":"2.0","id":id,"result":format!("5igMockTx{idx}")})
						}
					}
					"getMultipleAccounts" => {
						let keys = req["params"][0]
							.as_array()
							.cloned()
							.unwrap_or_default();
						let vals: Vec<serde_json::Value> = if let Some(elf) = &current_elf {
							if v2_thread.load(std::sync::atomic::Ordering::Relaxed) {
								let v2_val = json!({
									"lamports": 1_000_000,
									"owner": crate::solana_loader::BPF_LOADER_V2,
									"executable": true,
									"data": [base64::engine::general_purpose::STANDARD.encode(elf), "base64"]
								});
								keys.iter()
									.map(|k| {
										if k.as_str() == Some(prog_str.as_str()) {
											v2_val.clone()
										} else {
											serde_json::Value::Null
										}
									})
									.collect()
							} else {
								let (p_val, pd_val) = program_and_programdata_accounts(
									&cfg.program_id,
									cfg.program_authority,
									elf,
									42,
								);
								keys.iter()
									.map(|k| {
										if k.as_str() == Some(prog_str.as_str()) {
											p_val.clone()
										} else {
											pd_val.clone()
										}
									})
									.collect()
							}
						} else {
							vec![serde_json::Value::Null; keys.len()]
						};
						json!({"jsonrpc":"2.0","id":id,"result":{"context":{"slot":100},"value":vals}})
					}
					"getAccountInfo" => {
						let key = req["params"][0].as_str().unwrap_or("");
						let val = if let Some((buf_addr, buf_auth, buf_elf)) = &cfg.buffer
							&& key == buf_addr.to_string()
						{
							buffer_account_value(*buf_auth, buf_elf)
						} else if let Some(elf) = &current_elf {
							let (p_val, pd_val) = program_and_programdata_accounts(
								&cfg.program_id,
								cfg.program_authority,
								elf,
								42,
							);
							if key == prog_str {
								p_val
							} else if key == pd_str {
								pd_val
							} else {
								serde_json::Value::Null
							}
						} else {
							serde_json::Value::Null
						};
						json!({"jsonrpc":"2.0","id":id,"result":{"context":{"slot":100},"value":val}})
					}
					_ => {
						json!({"jsonrpc":"2.0","id":id,"result":{"value":[{"err":null,"confirmationStatus":"confirmed"}]}})
					}
				}
				.to_string();
				let reply = format!(
					"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
					 {}\r\nConnection: close\r\n\r\n{body}",
					body.len()
				);
				let _ = stream.write_all(reply.as_bytes());
			}
		});
		(
			url,
			MockRpcHandle {
				stop,
				program_elf: Some(elf_cell),
				fail_send_tx_after: Some(fail_cell),
				genesis_hash: Some(genesis_cell),
				loader_v2: Some(v2_cell),
				handle: Some(handle),
			},
		)
	}

	#[test]
	fn release_bundle_prepare_tamper_rehearse_squads_ship_and_finalize_end_to_end() {
		let temp = tempfile::tempdir().unwrap();
		let (auth_path, auth_addr) = write_keypair(temp.path(), "auth.json", [1u8; 32]);
		let (payer_path, _) = write_keypair(temp.path(), "payer.json", [2u8; 32]);
		let proj = make_release_project(
			temp.path(),
			&auth_path.display().to_string(),
			&payer_path.display().to_string(),
		);
		let elf = sample_sbf_elf(0x42);
		let (elf_path, record_path, elf_sha) = write_build_record_v2(temp.path(), &elf);

		// Verifiable env rejects --program without --build-record.
		assert!(matches!(
			prepare_release(&ReleasePrepareOptions {
				project: proj.clone(),
				env: Some("mainnet".to_owned()),
				program: Some(elf_path.clone()),
				build_record: None,
				skip_checks: false,
				quiet_stdout: false,
			}),
			Err(ReleaseError::InvalidConfiguration { .. })
		));

		// Prepare mainnet verifiable bundle (captures program.so, idl.json, build-record.json,
		// manifest.snapshot.json, compute-units.json, release.json).
		let bundle = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("mainnet".to_owned()),
			program: Some(elf_path.clone()),
			build_record: Some(record_path.clone()),
			skip_checks: false,
			quiet_stdout: false,
		})
		.expect("prepare mainnet bundle");
		assert_eq!(bundle.manifest.environment, "mainnet");
		assert_eq!(bundle.manifest.elf_sha256, elf_sha);
		assert!(bundle.manifest.verifiable);
		assert!(bundle.manifest.freeze_migrations);
		assert!(bundle.manifest.build_record_sha256.is_some());
		assert!(bundle.manifest.manifest_sha256.is_some());
		assert!(bundle.manifest.compute_units_sha256.is_some());
		assert!(bundle.render_text().contains("Release bundle:"));

		// Tamper detection: modifying 1 byte of program.so fails closed!
		let orig_so = fs::read(bundle.program_path()).unwrap();
		let mut tampered = orig_so.clone();
		tampered[63] ^= 0xff;
		fs::write(bundle.program_path(), &tampered).unwrap();
		assert!(matches!(
			ReleaseBundle::load_and_verify(&bundle.dir),
			Err(ReleaseError::BundleTampered { .. })
		));
		fs::write(bundle.program_path(), &orig_so).unwrap();

		// Tampering with idl.json also fails closed!
		let orig_idl = fs::read(bundle.idl_path()).unwrap();
		fs::write(bundle.idl_path(), b"{}").unwrap();
		assert!(matches!(
			ReleaseBundle::load_and_verify(&bundle.dir),
			Err(ReleaseError::BundleTampered { .. })
		));
		fs::write(bundle.idl_path(), &orig_idl).unwrap();

		// Stage 2: rehearse_release_with verifies bundle and persists rehearsal.json.
		let mut progress = Vec::new();
		let report = rehearse_release_with(
			&ReleaseRehearseOptions {
				project: proj.clone(),
				env: Some("mainnet".to_owned()),
				bundle: None, // auto-discovers latest mainnet bundle!
				cluster: Some("devnet".to_owned()),
				limit: 5,
				signatures: Vec::new(),
			},
			&mut progress,
			&mut |opts, _| {
				let staged = opts.program.as_deref().expect("staged verified program");
				assert_ne!(staged, bundle.program_path().as_path());
				assert_eq!(
					fs::read(staged).unwrap(),
					fs::read(bundle.program_path()).unwrap()
				);
				Ok(RehearsalReport {
					schema_version: 1,
					cluster: "devnet".to_owned(),
					program_id: TEST_PROGRAM_ID.to_owned(),
					deployed_sha256: elf_sha.clone(),
					candidate_sha256: elf_sha.clone(),
					slot: 42,
					summary: Default::default(),
					instructions: Vec::new(),
					transactions: Vec::new(),
				})
			},
		)
		.expect("rehearse_release_with");
		assert_eq!(report.program_id, TEST_PROGRAM_ID);
		assert!(bundle.rehearsal_report_path().is_file());

		// Stage 3: Squads/buffer ship with explicit --buffer verifies the buffer on-chain,
		// stages PendingPublication & exports squads-bundle.json (including bufferAuthorityHandoff
		// when buffer authority != upgrade authority, plus upgrade proposal + PMP verify + otter-verify + PMP IDL)!
		let program_addr = Address::from_str(TEST_PROGRAM_ID).unwrap();
		let buffer_addr_key = Address::new_from_array([77u8; 32]);
		let buffer_addr = buffer_addr_key.to_string();
		let payer_signer = Address::new_from_array([2u8; 32]);
		let (rpc_url, server) = spawn_smart_mock_rpc(SmartMockRpcConfig {
			program_id: program_addr,
			program_authority: Some(auth_addr),
			program_elf: Some(sample_sbf_elf(0x99)),
			buffer: Some((buffer_addr_key, Some(payer_signer), elf.clone())),
			fail_send_tx_after: None,
			with_query: true,
		});
		let mut runner = FakeRunner {
			exit_code: 0,
			calls: Vec::new(),
		};
		let shipped = ship_release_with_config(
			&ReleaseShipOptions {
				project: proj.clone(),
				env: Some("mainnet".to_owned()),
				bundle: Some(bundle.dir.clone()),
				cluster: Some(rpc_url.clone()),
				authority: Some(auth_addr.to_string()),
				payer: None,
				program_keypair: None,
				upgrade_only: true,
				buffer: Some(buffer_addr.clone()),
				priority_fee: 1_000,
				export_encoding: ExportEncoding::Base64,
				yes: true,
				allow_mainnet: true,
				record_publication: false,
				remote_command: None,
			},
			&mut runner,
			&mut AutoConfirmer,
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.expect("squads ship");
		assert_eq!(shipped.deploy_mode, DeployMode::Squads);
		assert!(shipped.publication_recorded);
		assert!(shipped.publication_frozen);
		assert!(!shipped.finalized);
		assert_eq!(shipped.staged_buffer.as_deref(), Some(buffer_addr.as_str()));
		assert!(render_ship_text(&shipped).contains("Release shipped (squads)"));

		let squads_json: serde_json::Value =
			serde_json::from_slice(&fs::read(bundle.squads_bundle_path()).unwrap()).unwrap();
		assert_eq!(squads_json["bufferAddress"], buffer_addr);
		assert_eq!(
			squads_json["bufferAuthorityHandoff"]["args"][2],
			buffer_addr
		);
		assert_eq!(
			squads_json["upgradeProposal"]["accounts"][2]["address"],
			buffer_addr
		);
		assert_eq!(
			squads_json["verifyTransactions"].as_array().unwrap().len(),
			2
		);
		assert_eq!(squads_json["idlTransactions"].as_array().unwrap().len(), 1);

		// Stage 4: finalize fails with exit code 2 when on-chain bytecode hash does NOT match!
		let err = finalize_release_with_timeout(
			&ReleaseFinalizeOptions {
				project: proj.clone(),
				env: Some("mainnet".to_owned()),
				bundle: None,
				cluster: Some(rpc_url.clone()),
				allow_mainnet: false,
			},
			Duration::from_secs(5),
		)
		.expect_err("hash mismatch must fail");
		assert_eq!(err.exit_code(), 2);

		// Stage 4: finalize succeeds once finalized ProgramData matches bundle ELF SHA-256 on the same target!
		server.set_program_elf(Some(elf.clone()));
		let finalized = finalize_release_with_timeout(
			&ReleaseFinalizeOptions {
				project: proj.clone(),
				env: Some("mainnet".to_owned()),
				bundle: None,
				cluster: Some(rpc_url),
				allow_mainnet: false,
			},
			Duration::from_secs(5),
		)
		.expect("finalize matching release");
		server.join().unwrap();
		assert!(finalized.receipt_committed);
		assert!(finalized.frozen);
		assert!(finalized.finalized);
		assert_eq!(finalized.on_chain_hash, elf_sha);
		assert!(render_finalize_text(&finalized).contains("Release finalized"));
		assert!(
			ReleaseBundle::load_and_verify(&bundle.dir)
				.unwrap()
				.manifest
				.finalized
		);
	}

	#[test]
	fn release_direct_devnet_mode_error_helpers_and_guards_work() {
		let temp = tempfile::tempdir().unwrap();
		let (auth_path, auth_addr) = write_keypair(temp.path(), "auth.json", [11u8; 32]);
		let (payer_path, _) = write_keypair(temp.path(), "payer.json", [12u8; 32]);
		let proj = make_release_project(
			temp.path(),
			&auth_path.display().to_string(),
			&payer_path.display().to_string(),
		);
		let elf = sample_sbf_elf(0x55);
		let elf_path = temp.path().join("devnet.so");
		fs::write(&elf_path, &elf).unwrap();

		// Default env ("devnet") prepares a non-verifiable, non-freezing bundle.
		let bundle = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: None,
			program: Some(elf_path),
			build_record: None,
			skip_checks: false,
			quiet_stdout: false,
		})
		.expect("prepare devnet bundle");
		assert_eq!(bundle.manifest.environment, "devnet");
		assert!(!bundle.manifest.verifiable);
		assert!(!bundle.manifest.freeze_migrations);

		// Direct ship verifies finalized on-chain ProgramData, records a non-freezing receipt, and marks finalized!
		let program_addr = Address::from_str(TEST_PROGRAM_ID).unwrap();
		let (rpc_url, server) = spawn_smart_mock_rpc(SmartMockRpcConfig {
			program_id: program_addr,
			program_authority: Some(auth_addr),
			program_elf: Some(elf),
			buffer: None,
			fail_send_tx_after: None,
			with_query: false,
		});
		let mut runner = FakeRunner {
			exit_code: 0,
			calls: Vec::new(),
		};
		let shipped = ship_release_with_config(
			&ReleaseShipOptions {
				project: proj.clone(),
				env: Some("devnet".to_owned()),
				bundle: Some(bundle.dir.clone()),
				cluster: Some(rpc_url),
				authority: None,
				payer: None,
				program_keypair: None,
				upgrade_only: true,
				buffer: None,
				priority_fee: 0,
				export_encoding: ExportEncoding::Base64,
				yes: true,
				allow_mainnet: false,
				record_publication: true,
				remote_command: None,
			},
			&mut runner,
			&mut AutoConfirmer,
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.expect("direct devnet ship");
		server.join().unwrap();
		assert!(shipped.publication_recorded);
		assert!(!shipped.publication_frozen);
		assert!(shipped.finalized);
		assert_eq!(runner.calls.len(), 1);

		// Mainnet guard on ship & finalize without --allow-mainnet.
		assert!(matches!(
			finalize_release(&ReleaseFinalizeOptions {
				project: proj.clone(),
				env: Some("devnet".to_owned()),
				bundle: Some(bundle.dir.clone()),
				cluster: Some("mainnet".to_owned()),
				allow_mainnet: false,
			}),
			Err(ReleaseError::MainnetAcknowledgementRequired)
		));
		assert_eq!(ReleaseError::MainnetAcknowledgementRequired.exit_code(), 1);

		// Helper edge cases: rehearse_network_from_target, hex_to_32, missing bundle, wrong env.
		assert!(matches!(
			rehearse_network_from_target("mainnet"),
			RehearseNetwork::Cluster(RehearseCluster::Mainnet)
		));
		assert!(matches!(
			rehearse_network_from_target("testnet"),
			RehearseNetwork::Cluster(RehearseCluster::Testnet)
		));
		assert!(matches!(
			rehearse_network_from_target("localnet"),
			RehearseNetwork::RpcUrl(_)
		));
		assert!(matches!(
			rehearse_network_from_target("https://rpc.example"),
			RehearseNetwork::RpcUrl(_)
		));
		assert!(hex_to_32("short").is_err());
		assert!(hex_to_32(&"z".repeat(64)).is_err());
		assert!(matches!(
			ReleaseBundle::find_latest(&temp.path().join("missing-dir"), "devnet"),
			Err(ReleaseError::NoBundleFound { .. })
		));
		assert!(matches!(
			resolve_bundle(
				&Project::discover(&proj).unwrap(),
				&ReleaseConfig::default(),
				"mainnet",
				Some(&bundle.dir),
			),
			Err(ReleaseError::InvalidBundle { .. })
		));
	}

	struct FailingRunner;

	impl CommandRunner for FailingRunner {
		fn run(
			&mut self,
			_program: &OsStr,
			_args: &[OsString],
			_env: &[(String, String)],
			_current_dir: &Path,
		) -> std::io::Result<CommandStatus> {
			Err(std::io::Error::new(
				std::io::ErrorKind::NotFound,
				"solana missing",
			))
		}
	}

	#[test]
	fn bundle_validation_find_latest_and_helper_edge_cases() {
		let temp = tempfile::tempdir().unwrap();
		let (auth_kp, auth_addr) = write_keypair(temp.path(), "auth.json", [0x11; 32]);
		let (payer_kp, _) = write_keypair(temp.path(), "payer.json", [0x12; 32]);
		let proj = make_release_project(
			temp.path(),
			&auth_kp.display().to_string(),
			&payer_kp.display().to_string(),
		);
		let elf = sample_sbf_elf(0x21);
		let (elf_path, record_path, _) = write_build_record_v2(temp.path(), &elf);

		let bundle = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("mainnet".to_owned()),
			program: Some(elf_path),
			build_record: Some(record_path),
			skip_checks: true,
			quiet_stdout: false,
		})
		.expect("prepare mainnet");

		// Custom releases_root output_dir, render_text with staged_buffer, render_ship_text with IDL+verify, git rev.
		let discovered = Project::discover(&proj).unwrap();
		let custom_root = releases_root(
			&discovered,
			&ReleaseConfig {
				output_dir: Some("custom-releases".to_owned()),
				..ReleaseConfig::default()
			},
		);
		assert!(custom_root.ends_with("custom-releases"));

		let mut with_buf = bundle.clone();
		with_buf.manifest.staged_buffer = Some(auth_addr.to_string());
		assert!(with_buf.render_text().contains("Buffer"));

		let rendered_ship = render_ship_text(&ReleaseShipOutcome {
			bundle_dir: bundle.dir.clone(),
			environment: "devnet".to_owned(),
			cluster: "devnet".to_owned(),
			program_id: TEST_PROGRAM_ID.to_owned(),
			deploy_mode: DeployMode::Direct,
			elf_sha256: bundle.manifest.elf_sha256.clone(),
			publication_recorded: true,
			publication_frozen: false,
			idl_published: true,
			verify_anchored: vec!["pmp".to_owned()],
			squads_bundle_path: None,
			staged_buffer: None,
			finalized: true,
		});
		assert!(rendered_ship.contains("IDL          published"));
		assert!(rendered_ship.contains("Verified     pmp"));
		let rendered_unverified = render_ship_text(&ReleaseShipOutcome {
			bundle_dir: bundle.dir.clone(),
			environment: "devnet".to_owned(),
			cluster: "devnet".to_owned(),
			program_id: TEST_PROGRAM_ID.to_owned(),
			deploy_mode: DeployMode::Direct,
			elf_sha256: bundle.manifest.elf_sha256.clone(),
			publication_recorded: false,
			publication_frozen: false,
			idl_published: false,
			verify_anchored: Vec::new(),
			squads_bundle_path: None,
			staged_buffer: None,
			finalized: false,
		});
		assert!(!rendered_unverified.contains("Verified"));

		// Authority / program address helpers + real git revision detection.
		assert!(matches!(
			resolve_upgrade_authority(&auth_kp.display().to_string()),
			UpgradeAuthority::Keypair(_)
		));
		assert!(matches!(
			resolve_upgrade_authority(&auth_addr.to_string()),
			UpgradeAuthority::Address(_)
		));
		assert!(matches!(
			resolve_upgrade_authority("/nonexistent/keypair.json"),
			UpgradeAuthority::Keypair(_)
		));
		assert_eq!(
			resolve_address_or_keypair(&auth_kp.display().to_string()).unwrap(),
			auth_addr
		);
		assert!(resolve_address_or_keypair("not-an-address-or-file").is_err());
		assert!(matches!(
			resolve_program_address(Some(auth_kp.clone()), false),
			ProgramAddress::Keypair(_)
		));
		assert!(matches!(
			resolve_program_address(None, false),
			ProgramAddress::ConventionalKeypair
		));
		let repo_rev = detect_git_revision(Path::new(env!("CARGO_MANIFEST_DIR")));
		assert_eq!(repo_rev.len(), 40);

		// Missing manifest file -> ReleaseError::Io.
		assert!(matches!(
			ReleaseBundle::load_and_verify(&temp.path().join("no-such-bundle")),
			Err(ReleaseError::Io { .. })
		));

		// parse_release_manifest error arms + deployMode = "buffer".
		let mpath = bundle.dir.join(RELEASE_MANIFEST_FILE);
		let orig_manifest_raw = fs::read(&mpath).unwrap();
		assert!(parse_release_manifest(&mpath, b"[]").is_err());
		assert!(parse_release_manifest(&mpath, br#"{"schemaVersion":1}"#).is_err());
		assert!(
			parse_release_manifest(&mpath, br#"{"environment":"dev","schemaVersion":"bad"}"#)
				.is_err()
		);
		let mut mut_val: serde_json::Value = serde_json::from_slice(&orig_manifest_raw).unwrap();
		mut_val["deployMode"] = json!("buffer");
		let buf_parsed =
			parse_release_manifest(&mpath, &serde_json::to_vec(&mut_val).unwrap()).unwrap();
		assert_eq!(buf_parsed.deploy_mode, DeployMode::Buffer);
		mut_val["deployMode"] = json!("unknown");
		assert!(parse_release_manifest(&mpath, &serde_json::to_vec(&mut_val).unwrap()).is_err());
		mut_val["deployMode"] = json!("direct");
		mut_val["verifiable"] = json!("not-a-bool");
		assert!(parse_release_manifest(&mpath, &serde_json::to_vec(&mut_val).unwrap()).is_err());

		// load_and_verify validation rejections on cloned bundle dirs.
		let write_mod_manifest = |dir: &Path, f: &dyn Fn(&mut serde_json::Value)| {
			let mut v: serde_json::Value = serde_json::from_slice(&orig_manifest_raw).unwrap();
			f(&mut v);
			fs::write(
				dir.join(RELEASE_MANIFEST_FILE),
				serde_json::to_vec(&v).unwrap(),
			)
			.unwrap();
		};
		write_mod_manifest(&bundle.dir, &|v| v["schemaVersion"] = json!(99));
		assert!(matches!(
			ReleaseBundle::load_and_verify(&bundle.dir),
			Err(ReleaseError::InvalidBundle { .. })
		));
		write_mod_manifest(&bundle.dir, &|v| v["libraryName"] = json!("bad/name"));
		assert!(matches!(
			ReleaseBundle::load_and_verify(&bundle.dir),
			Err(ReleaseError::InvalidBundle { .. })
		));
		write_mod_manifest(&bundle.dir, &|v| v["elfSha256"] = json!("nothex"));
		assert!(matches!(
			ReleaseBundle::load_and_verify(&bundle.dir),
			Err(ReleaseError::InvalidBundle { .. })
		));
		// Verifiable bundle missing buildRecordSha256.
		write_mod_manifest(&bundle.dir, &|v| {
			v.as_object_mut().unwrap().remove("buildRecordSha256");
		});
		assert!(matches!(
			ReleaseBundle::load_and_verify(&bundle.dir),
			Err(ReleaseError::BundleTampered { .. })
		));
		// Restore manifest, then corrupt program.so with valid raw digest but wrong exec digest, then non-ELF.
		fs::write(&mpath, &orig_manifest_raw).unwrap();
		let other_elf = sample_sbf_elf(0x99);
		let other_raw_sha = sha256_hex(&other_elf);
		let prog_file = bundle.program_path();
		let orig_prog = fs::read(&prog_file).unwrap();
		fs::write(&prog_file, &other_elf).unwrap();
		write_mod_manifest(&bundle.dir, &|v| v["elfFileSha256"] = json!(other_raw_sha));
		assert!(matches!(
			ReleaseBundle::load_and_verify(&bundle.dir),
			Err(ReleaseError::BundleTampered { .. })
		));
		let not_elf = b"not-an-elf-binary";
		let not_elf_sha = sha256_hex(not_elf);
		fs::write(&prog_file, not_elf).unwrap();
		write_mod_manifest(&bundle.dir, &|v| v["elfFileSha256"] = json!(not_elf_sha));
		assert!(matches!(
			ReleaseBundle::load_and_verify(&bundle.dir),
			Err(ReleaseError::BundleTampered { .. })
		));
		// Restore program & manifest, delete pinned idl.json to trigger verify_pinned_file missing error.
		fs::write(&prog_file, &orig_prog).unwrap();
		fs::write(&mpath, &orig_manifest_raw).unwrap();
		let idl_saved = fs::read(bundle.idl_path()).unwrap();
		fs::remove_file(bundle.idl_path()).unwrap();
		assert!(matches!(
			ReleaseBundle::load_and_verify(&bundle.dir),
			Err(ReleaseError::BundleTampered { .. })
		));
		fs::write(bundle.idl_path(), &idl_saved).unwrap();

		// find_latest edge cases: non-directory releases_dir (Io), mixed entries + 2 matching bundles + no matching env.
		let file_not_dir = temp.path().join("not-a-dir");
		fs::write(&file_not_dir, b"x").unwrap();
		assert!(matches!(
			ReleaseBundle::find_latest(&file_not_dir, "mainnet"),
			Err(ReleaseError::Io { .. })
		));

		let rel_root = temp.path().join("scan-root");
		fs::create_dir_all(&rel_root).unwrap();
		fs::write(rel_root.join("stray-file.txt"), b"x").unwrap();
		fs::create_dir_all(rel_root.join("empty-subdir")).unwrap();
		let bad_json_dir = rel_root.join("bad-json");
		fs::create_dir_all(&bad_json_dir).unwrap();
		fs::write(bad_json_dir.join(RELEASE_MANIFEST_FILE), b"not-json").unwrap();
		let other_env_dir = rel_root.join("other-env");
		fs::create_dir_all(&other_env_dir).unwrap();
		fs::write(
			other_env_dir.join(RELEASE_MANIFEST_FILE),
			br#"{"environment":"devnet"}"#,
		)
		.unwrap();
		#[cfg(unix)]
		let unreadable_manifest = {
			use std::os::unix::fs::PermissionsExt as _;
			let d = rel_root.join("unreadable-dir");
			fs::create_dir_all(&d).unwrap();
			let p = d.join(RELEASE_MANIFEST_FILE);
			fs::write(&p, b"{}").unwrap();
			fs::set_permissions(&p, fs::Permissions::from_mode(0o000)).unwrap();
			p
		};
		// Copy valid bundle three times with exact `<env>-<8>-<8>` names and add newer distractor
		// directories (`mainnet-canary-*`, short git/hash suffixes) that must be ignored.
		for name in [
			"mainnet-11111111-aaaaaaaa",
			"mainnet-22222222-bbbbbbbb",
			"mainnet-33333333-cccccccc",
		] {
			let dst = rel_root.join(name);
			fs::create_dir_all(&dst).unwrap();
			for entry in fs::read_dir(&bundle.dir).unwrap() {
				let entry = entry.unwrap();
				fs::copy(entry.path(), dst.join(entry.file_name())).unwrap();
			}
		}
		for distractor in [
			"nohyphens",
			"mainnet-canary-99999999-ffffffff",
			"mainnet-short-ffffffff",
			"mainnet-99999999-short",
		] {
			let dst = rel_root.join(distractor);
			fs::create_dir_all(&dst).unwrap();
			fs::write(dst.join(RELEASE_MANIFEST_FILE), b"{corrupt").unwrap();
		}
		fs::create_dir_all(rel_root.join("mainnet-88888888-eeeeeeee")).unwrap();
		let latest = ReleaseBundle::find_latest(&rel_root, "mainnet").unwrap();
		assert_eq!(latest.manifest.environment, "mainnet");
		assert!(matches!(
			ReleaseBundle::find_latest(&rel_root, "staging"),
			Err(ReleaseError::NoBundleFound { .. })
		));
		// A newer corrupt manifest for the exact environment must fail closed instead of falling back.
		let corrupt_newest = rel_root.join("mainnet-zzzzzzzz-ffffffff");
		fs::create_dir_all(&corrupt_newest).unwrap();
		fs::write(corrupt_newest.join(RELEASE_MANIFEST_FILE), b"{truncated").unwrap();
		assert!(matches!(
			ReleaseBundle::find_latest(&rel_root, "mainnet"),
			Err(ReleaseError::InvalidBundle { .. })
		));
		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt as _;
			let _ = fs::set_permissions(&unreadable_manifest, fs::Permissions::from_mode(0o644));
		}
	}

	#[test]
	fn prepare_release_preflight_and_build_error_paths() {
		let temp = tempfile::tempdir().unwrap();
		let (auth_kp, _) = write_keypair(temp.path(), "auth.json", [0x21; 32]);
		let (payer_kp, _) = write_keypair(temp.path(), "payer.json", [0x22; 32]);
		let proj = make_release_project(
			temp.path(),
			&auth_kp.display().to_string(),
			&payer_kp.display().to_string(),
		);
		let elf = sample_sbf_elf(0x25);
		let (elf_path, record_path, _) = write_build_record_v2(temp.path(), &elf);

		// 1) Preflight migration check failure: corrupt manifest AND missing manifest on a
		//    migration-aware project even when passing explicit `--program`.
		let manifest_file = proj.join(MANIFEST_PATH);
		let saved_manifest = fs::read(&manifest_file).unwrap();
		fs::write(&manifest_file, b"{corrupt").unwrap();
		assert!(matches!(
			prepare_release(&ReleasePrepareOptions {
				project: proj.clone(),
				env: Some("devnet".to_owned()),
				program: Some(elf_path.clone()),
				build_record: None,
				skip_checks: false,
				quiet_stdout: false,
			}),
			Err(ReleaseError::PreflightFailed { .. })
		));
		fs::remove_file(&manifest_file).unwrap();
		let missing_manifest_err = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("devnet".to_owned()),
			program: Some(elf_path.clone()),
			build_record: None,
			skip_checks: false,
			quiet_stdout: false,
		})
		.expect_err("migration-aware project missing manifest.json must fail preflight");
		assert!(
			missing_manifest_err
				.to_string()
				.contains("migration check failed"),
			"got: {missing_manifest_err}"
		);

		// 2) Preflight locks analysis failure (invalid Rust syntax) & denied hotspot.
		// Disable migration preflight temporarily so invalid Rust reaches locks analysis directly.
		let pina_toml_path = proj.join("pina.toml");
		let saved_pina_toml = fs::read_to_string(&pina_toml_path).unwrap();
		fs::write(
			&pina_toml_path,
			saved_pina_toml.replacen(
				"[release]\n",
				"[release]\nrequire_migrations_check = false\n",
				1,
			),
		)
		.unwrap();
		let lib_rs = proj.join("src/lib.rs");
		let saved_lib = fs::read_to_string(&lib_rs).unwrap();
		fs::write(&lib_rs, "this is not valid rust {{{{").unwrap();
		let locks_parse_err = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("devnet".to_owned()),
			program: Some(elf_path.clone()),
			build_record: None,
			skip_checks: false,
			quiet_stdout: false,
		})
		.expect_err("invalid Rust must fail locks analysis");
		assert!(
			locks_parse_err
				.to_string()
				.contains("write-lock analysis failed"),
			"got: {locks_parse_err}"
		);
		fs::write(&pina_toml_path, &saved_pina_toml).unwrap();
		// Constant-seed singleton PDA write hotspot triggers denied hotspot preflight failure.
		fs::write(
			&lib_rs,
			format!(
				"use pina::*;\ndeclare_id!(\"{TEST_PROGRAM_ID}\");\n\
				 #[discriminator(entrypoint)]\npub enum Ix {{ Tick = 0 }}\n\
				 #[discriminator]\npub enum Acc {{ Global = 1 }}\n\
				 #[account(discriminator = Acc)]\n\
				 #[pda(seeds = [b\"global\"], bump = bump)]\n\
				 pub struct Global {{ pub bump: u8 }}\n\
				 #[instruction(discriminator = Ix, variant = Tick)]\n\
				 pub struct TickInstruction {{}}\n\
				 #[derive(Accounts)]\n\
				 pub struct TickAccounts<'a> {{\n\
				 \tpub global: &'a mut AccountView,\n\
				 }}\n\
				 impl<'a> ProcessAccountInfos<'a> for TickAccounts<'a> {{\n\
				 \tfn process(self, _data: &[u8]) -> ProgramResult {{\n\
				 \t\tlet _ = self.global.load_pda_mut::<Global>(&[b\"global\"], &ID)?;\n\
				 \t\tOk(())\n\
				 \t}}\n\
				 }}\n"
			),
		)
		.unwrap();
		let hotspot_err = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("devnet".to_owned()),
			program: Some(elf_path.clone()),
			build_record: None,
			skip_checks: false,
			quiet_stdout: false,
		})
		.expect_err("denied write-lock hotspot must fail preflight");
		assert!(
			hotspot_err.to_string().contains("write-lock hotspot"),
			"expected hotspot error, got: {hotspot_err}"
		);
		// Also test clean preflight with require_locks = false (skips locks check).
		let saved_toml = fs::read_to_string(proj.join("pina.toml")).unwrap();
		fs::write(
			proj.join("pina.toml"),
			saved_toml.replace(
				"[release]\n",
				"[release]\nrequire_locks = false\nrequire_migrations_check = false\n",
			),
		)
		.unwrap();
		let _ = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("devnet".to_owned()),
			program: Some(elf_path.clone()),
			build_record: None,
			skip_checks: false,
			quiet_stdout: false,
		})
		.expect("prepare with require_locks = false succeeds even with hotspot");
		fs::write(proj.join("pina.toml"), &saved_toml).unwrap();

		// 3) Program ID mismatch between source declare_id! and [environments.devnet].
		fs::write(
			&lib_rs,
			"use pina::*;\ndeclare_id!(\"11111111111111111111111111111111\");\n",
		)
		.unwrap();
		assert!(matches!(
			prepare_release(&ReleasePrepareOptions {
				project: proj.clone(),
				env: Some("devnet".to_owned()),
				program: Some(elf_path.clone()),
				build_record: None,
				skip_checks: true,
				quiet_stdout: false,
			}),
			Err(ReleaseError::PreflightFailed { .. })
		));

		// Non-migration lib.rs (no manifest.json -> covers manifest_sha256 = None!).
		fs::write(
			&lib_rs,
			format!(
				"use pina::*;\ndeclare_id!(\"{TEST_PROGRAM_ID}\");\n#[discriminator]\nenum Kind \
				 {{ State = 1 }}\n#[account(discriminator = Kind::State)]\nstruct State {{ value: \
				 u64 }}\n"
			),
		)
		.unwrap();
		let no_manifest_bundle = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("devnet".to_owned()),
			program: Some(elf_path.clone()),
			build_record: None,
			skip_checks: true,
			quiet_stdout: false,
		})
		.expect("prepare without manifest");
		assert!(no_manifest_bundle.manifest.manifest_sha256.is_none());
		fs::write(&lib_rs, &saved_lib).unwrap();
		crate::migrations::create_migrations(&proj).unwrap();

		// 4) Missing --program, bad --build-record, and mismatched --build-record hash.
		assert!(matches!(
			prepare_release(&ReleasePrepareOptions {
				project: proj.clone(),
				env: Some("devnet".to_owned()),
				program: Some(temp.path().join("missing-program.so")),
				build_record: None,
				skip_checks: true,
				quiet_stdout: false,
			}),
			Err(ReleaseError::Io { .. })
		));
		let bad_rec = temp.path().join("bad-rec.json");
		fs::write(&bad_rec, b"{}").unwrap();
		assert!(matches!(
			prepare_release(&ReleasePrepareOptions {
				project: proj.clone(),
				env: Some("mainnet".to_owned()),
				program: Some(elf_path.clone()),
				build_record: Some(bad_rec),
				skip_checks: true,
				quiet_stdout: false,
			}),
			Err(ReleaseError::InvalidBundle { .. })
		));
		let other_elf = sample_sbf_elf(0x77);
		let other_so = temp.path().join("other.so");
		fs::write(&other_so, &other_elf).unwrap();
		assert!(matches!(
			prepare_release(&ReleasePrepareOptions {
				project: proj.clone(),
				env: Some("mainnet".to_owned()),
				program: Some(other_so),
				build_record: Some(record_path),
				skip_checks: true,
				quiet_stdout: false,
			}),
			Err(ReleaseError::InvalidBundle { .. })
		));

		// 5) Auto-build error paths when `--program` is omitted (both verifiable = true and false).
		assert!(matches!(
			prepare_release(&ReleasePrepareOptions {
				project: proj.clone(),
				env: Some("mainnet".to_owned()),
				program: None,
				build_record: None,
				skip_checks: true,
				quiet_stdout: false,
			}),
			Err(ReleaseError::BuildFailed { .. })
		));
		// Broken Cargo.toml triggers build_project BuildFailed fast for non-verifiable devnet.
		let bad_cargo = temp.path().join("bad-build");
		fs::create_dir_all(bad_cargo.join("src")).unwrap();
		fs::write(
			bad_cargo.join("Cargo.toml"),
			"[package]\nname = \"bad_build\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
		)
		.unwrap();
		fs::write(
			bad_cargo.join("src/lib.rs"),
			format!("use pina::*;\ndeclare_id!(\"{TEST_PROGRAM_ID}\");\n"),
		)
		.unwrap();
		fs::write(
			bad_cargo.join("pina.toml"),
			"[environments.devnet]\ncluster = \"devnet\"\nverifiable = false\n",
		)
		.unwrap();
		assert!(matches!(
			prepare_release(&ReleasePrepareOptions {
				project: bad_cargo,
				env: Some("devnet".to_owned()),
				program: None,
				build_record: None,
				skip_checks: true,
				quiet_stdout: false,
			}),
			Err(ReleaseError::BuildFailed { .. })
		));
	}

	#[test]
	fn ship_and_finalize_comprehensive_paths() {
		let temp = tempfile::tempdir().unwrap();
		let (auth_kp, auth_addr) = write_keypair(temp.path(), "auth.json", [0x31; 32]);
		let (payer_kp, payer_addr) = write_keypair(temp.path(), "payer.json", [0x32; 32]);
		let proj = make_release_project(
			temp.path(),
			&auth_kp.display().to_string(),
			&payer_kp.display().to_string(),
		);
		let elf = sample_sbf_elf(0x35);
		let (elf_path, record_path, _) = write_build_record_v2(temp.path(), &elf);

		// 1) `rehearse_release` public wrapper propagates RehearsalFailed cleanly on missing surfpool/bad rpc.
		let dev_bundle = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("devnet".to_owned()),
			program: Some(elf_path.clone()),
			build_record: Some(record_path.clone()),
			skip_checks: true,
			quiet_stdout: false,
		})
		.expect("prepare devnet");
		let mut progress = Vec::new();
		assert!(matches!(
			rehearse_release(
				&ReleaseRehearseOptions {
					project: proj.clone(),
					env: Some("devnet".to_owned()),
					bundle: Some(dev_bundle.dir.clone()),
					cluster: Some("http://127.0.0.1:1".to_owned()),
					limit: 1,
					signatures: Vec::new(),
				},
				&mut progress,
			),
			Err(ReleaseError::RehearsalFailed { .. })
		));

		// 2) Buffer/squads mode WITHOUT `--buffer` (stages via deploy runner + DynConfirmer + Base58 + no IDL).
		let squads_toml = format!(
			"[environments.stage]\ncluster = \"devnet\"\nprogram_id = \"{TEST_PROGRAM_ID}\"\n\
			 upgrade_authority = \"{auth}\"\npayer = \"{payer}\"\ndeploy_mode = \"buffer\"\n\
			 freeze_migrations = false\nverifiable = false\npublish_idl = false\n\n\
			 [environments.direct_full]\ncluster = \"devnet\"\nprogram_id = \"{TEST_PROGRAM_ID}\"\n\
			 upgrade_authority = \"{auth}\"\npayer = \"{payer}\"\ndeploy_mode = \"direct\"\n\
			 freeze_migrations = false\nverifiable = true\npublish_idl = true\n\
			 anchor_verify = [\"pmp\", \"otter-verify\"]\n\n\
			 [environments.no_auth]\ncluster = \"devnet\"\ndeploy_mode = \"buffer\"\n\n\
			 [environments.no_payer]\ncluster = \"devnet\"\nupgrade_authority = \"{auth}\"\n\
			 deploy_mode = \"buffer\"\n",
			auth = toml_path(&auth_kp),
			payer = toml_path(&payer_kp),
		);
		fs::write(proj.join("pina.toml"), &squads_toml).unwrap();

		let stage_bundle = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("stage".to_owned()),
			program: Some(elf_path.clone()),
			build_record: None,
			skip_checks: true,
			quiet_stdout: false,
		})
		.expect("prepare stage");

		// Stage without `--buffer`, `yes = false` so `DynConfirmer::confirm` runs,
		// and `upgrade_only = false` while `env_cfg.program_id = Some(...)` so `||` is exercised!
		let mut runner = FakeRunner {
			exit_code: 0,
			calls: Vec::new(),
		};
		let shipped_stage = ship_release_with_config(
			&ReleaseShipOptions {
				project: proj.clone(),
				env: Some("stage".to_owned()),
				bundle: Some(stage_bundle.dir.clone()),
				cluster: Some("devnet".to_owned()),
				authority: None,
				payer: None,
				program_keypair: None,
				upgrade_only: false,
				buffer: None,
				priority_fee: 0,
				export_encoding: ExportEncoding::Base58,
				yes: false,
				allow_mainnet: false,
				record_publication: false,
				remote_command: None,
			},
			&mut runner,
			&mut AutoConfirmer,
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.expect("stage buffer without --buffer");
		assert!(shipped_stage.staged_buffer.is_none());
		assert!(shipped_stage.squads_bundle_path.is_some());
		let squads_doc: serde_json::Value =
			serde_json::from_slice(&fs::read(shipped_stage.squads_bundle_path.unwrap()).unwrap())
				.unwrap();
		assert_eq!(squads_doc["bufferAddress"], "<BUFFER_PUBKEY>");

		// 3) Buffer/squads mode error paths: invalid cluster, missing authority, invalid --buffer, missing allow-mainnet, missing payer.
		let base_stage_opts = || {
			ReleaseShipOptions {
				project: proj.clone(),
				env: Some("stage".to_owned()),
				bundle: Some(stage_bundle.dir.clone()),
				cluster: Some("devnet".to_owned()),
				authority: None,
				payer: None,
				program_keypair: None,
				upgrade_only: true,
				buffer: None,
				priority_fee: 0,
				export_encoding: ExportEncoding::Base64,
				yes: true,
				allow_mainnet: false,
				record_publication: false,
				remote_command: None,
			}
		};
		let mut bad_cluster = base_stage_opts();
		bad_cluster.cluster = Some("ftp://bad".to_owned());
		assert!(matches!(
			ship_release_with_config(
				&bad_cluster,
				&mut runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::InvalidCluster { .. })
		));
		let mut bad_buf = base_stage_opts();
		bad_buf.buffer = Some("not-a-pubkey".to_owned());
		assert!(matches!(
			ship_release_with_config(
				&bad_buf,
				&mut runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::InvalidAddress { .. })
		));
		let mut mainnet_no_ack = base_stage_opts();
		mainnet_no_ack.cluster = Some("mainnet".to_owned());
		assert!(matches!(
			ship_release_with_config(
				&mainnet_no_ack,
				&mut runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::MainnetAcknowledgementRequired)
		));
		// Missing authority & missing payer environments.
		let no_auth_b = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("no_auth".to_owned()),
			program: Some(elf_path.clone()),
			build_record: None,
			skip_checks: true,
			quiet_stdout: false,
		})
		.unwrap();
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					env: Some("no_auth".to_owned()),
					bundle: Some(no_auth_b.dir),
					..base_stage_opts()
				},
				&mut runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::InvalidConfiguration { .. })
		));
		let no_payer_elf = sample_sbf_elf(0x36);
		let no_payer_elf_path = temp.path().join("no_payer.so");
		fs::write(&no_payer_elf_path, &no_payer_elf).unwrap();
		let no_payer_b = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("no_payer".to_owned()),
			program: Some(no_payer_elf_path),
			build_record: None,
			skip_checks: true,
			quiet_stdout: false,
		})
		.unwrap();
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					env: Some("no_payer".to_owned()),
					bundle: Some(no_payer_b.dir.clone()),
					..base_stage_opts()
				},
				&mut runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::InvalidConfiguration { .. })
		));
		// With `--buffer` on `no_payer`, `payer_path` is None -> `spill_addr = authority_addr`!
		let program_addr = Address::from_str(TEST_PROGRAM_ID).unwrap();
		let pub_path = proj.join("migrations/publications.json");
		let _ = fs::remove_file(&pub_path);
		let (no_payer_url, no_payer_srv) = spawn_smart_mock_rpc(SmartMockRpcConfig {
			program_id: program_addr,
			program_authority: Some(auth_addr),
			program_elf: Some(no_payer_elf.clone()),
			buffer: Some((payer_addr, Some(auth_addr), no_payer_elf)),
			fail_send_tx_after: None,
			with_query: false,
		});
		let no_payer_with_buf = ship_release_with_config(
			&ReleaseShipOptions {
				env: Some("no_payer".to_owned()),
				bundle: Some(no_payer_b.dir),
				cluster: Some(no_payer_url),
				buffer: Some(payer_addr.to_string()),
				..base_stage_opts()
			},
			&mut runner,
			&mut AutoConfirmer,
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.expect("buffer mode without payer falls back to authority_addr");
		no_payer_srv.join().unwrap();
		assert_eq!(
			no_payer_with_buf.staged_buffer.as_deref(),
			Some(payer_addr.to_string().as_str())
		);

		// 4) Direct mode: missing allow-mainnet, unsent deploy rollback, AND full publish_idl + anchor_verify["pmp", "otter-verify"] with separate payer!
		let direct_elf = sample_sbf_elf(0x37);
		let (direct_elf_path, direct_record_path, _) =
			write_build_record_v2(temp.path(), &direct_elf);
		let direct_bundle = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("direct_full".to_owned()),
			program: Some(direct_elf_path),
			build_record: Some(direct_record_path),
			skip_checks: true,
			quiet_stdout: false,
		})
		.expect("prepare direct_full");

		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					env: Some("direct_full".to_owned()),
					bundle: Some(direct_bundle.dir.clone()),
					cluster: Some("mainnet".to_owned()),
					allow_mainnet: false,
					..base_stage_opts()
				},
				&mut runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::MainnetAcknowledgementRequired)
		));

		// Clear prior pending publication from buffer staging, then trigger FailingRunner (fresh + is_unsent -> discard pending!).
		let _ = fs::remove_file(&pub_path);
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					env: Some("direct_full".to_owned()),
					bundle: Some(direct_bundle.dir.clone()),
					cluster: Some("devnet".to_owned()),
					..base_stage_opts()
				},
				&mut FailingRunner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::Deploy(_))
		));
		let pub_after_unsent_direct: serde_json::Value =
			serde_json::from_slice(&fs::read(&pub_path).unwrap()).unwrap();
		assert!(
			pub_after_unsent_direct["pending"].is_null(),
			"fresh unsent direct failure must discard pending reservation"
		);

		// Fresh + sent failure (nonzero exit, !is_unsent) must RETAIN pending, and a subsequent
		// retried (!fresh) unsent failure must STILL retain that pending reservation.
		struct ExitFailRunner;
		impl CommandRunner for ExitFailRunner {
			fn run(
				&mut self,
				_: &OsStr,
				_: &[OsString],
				_: &[(String, String)],
				_: &Path,
			) -> std::io::Result<crate::deploy::CommandStatus> {
				Ok(crate::deploy::CommandStatus {
					success: false,
					code: Some(1),
				})
			}
		}
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					env: Some("direct_full".to_owned()),
					bundle: Some(direct_bundle.dir.clone()),
					cluster: Some("devnet".to_owned()),
					..base_stage_opts()
				},
				&mut ExitFailRunner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::Deploy(_))
		));
		let pub_after_exit_fail: serde_json::Value =
			serde_json::from_slice(&fs::read(&pub_path).unwrap()).unwrap();
		assert!(
			!pub_after_exit_fail["pending"].is_null(),
			"sent direct failure must retain pending reservation"
		);
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					env: Some("direct_full".to_owned()),
					bundle: Some(direct_bundle.dir.clone()),
					cluster: Some("devnet".to_owned()),
					..base_stage_opts()
				},
				&mut FailingRunner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::Deploy(_))
		));
		let pub_after_retry_unsent: serde_json::Value =
			serde_json::from_slice(&fs::read(&pub_path).unwrap()).unwrap();
		assert!(
			!pub_after_retry_unsent["pending"].is_null(),
			"unsent retry of an existing pending reservation must not discard it"
		);
		let _ = fs::remove_file(&pub_path);

		// Now run full direct ship with smart mock RPC for loopback identify + finalized verify + IDL publish + PMP & OtterVerify verify records!
		let (mock_origin, handle) = spawn_smart_mock_rpc(SmartMockRpcConfig {
			program_id: program_addr,
			program_authority: Some(auth_addr),
			program_elf: Some(direct_elf.clone()),
			buffer: None,
			fail_send_tx_after: None,
			with_query: false,
		});
		let shipped_full = ship_release_with_config(
			&ReleaseShipOptions {
				env: Some("direct_full".to_owned()),
				bundle: Some(direct_bundle.dir.clone()),
				cluster: Some(mock_origin),
				record_publication: true,
				..base_stage_opts()
			},
			&mut runner,
			&mut AutoConfirmer,
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.expect("direct ship with IDL + PMP & OtterVerify verify");
		handle.join().unwrap();
		assert!(shipped_full.idl_published);
		assert_eq!(shipped_full.verify_anchored, vec!["pmp", "otter-verify"]);

		// 5) Direct ship on a project WITHOUT migrations/manifest.json (`pending = None`, `publication_recorded = false`).
		let no_mig_proj = temp.path().join("no-mig-proj");
		fs::create_dir_all(no_mig_proj.join("src")).unwrap();
		fs::write(
			no_mig_proj.join("Cargo.toml"),
			"[package]\nname = \"rel_prog\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
		)
		.unwrap();
		fs::write(
			no_mig_proj.join("src/lib.rs"),
			format!("use pina::*;\ndeclare_id!(\"{TEST_PROGRAM_ID}\");\n"),
		)
		.unwrap();
		fs::write(
			no_mig_proj.join("pina.toml"),
			format!(
				"[environments.dev]\ncluster = \"devnet\"\nprogram_id = \"{TEST_PROGRAM_ID}\"\n\
				 upgrade_authority = \"{}\"\npayer = \"{}\"\nverifiable = false\npublish_idl = false\n",
				toml_path(&auth_kp),
				toml_path(&payer_kp)
			),
		)
		.unwrap();
		let no_mig_b = prepare_release(&ReleasePrepareOptions {
			project: no_mig_proj.clone(),
			env: Some("dev".to_owned()),
			program: Some(elf_path.clone()),
			build_record: None,
			skip_checks: true,
			quiet_stdout: false,
		})
		.unwrap();
		let (no_mig_url, no_mig_srv) = spawn_smart_mock_rpc(SmartMockRpcConfig {
			program_id: program_addr,
			program_authority: Some(auth_addr),
			program_elf: Some(elf.clone()),
			buffer: None,
			fail_send_tx_after: None,
			with_query: false,
		});
		let shipped_no_mig = ship_release_with_config(
			&ReleaseShipOptions {
				project: no_mig_proj,
				env: Some("dev".to_owned()),
				bundle: Some(no_mig_b.dir),
				cluster: Some(no_mig_url),
				..base_stage_opts()
			},
			&mut runner,
			&mut AutoConfirmer,
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.unwrap();
		no_mig_srv.join().unwrap();
		assert!(!shipped_no_mig.publication_recorded);

		// 6) Finalize error paths: invalid cluster, RPC error, invalid program_id, migration ledger error.
		assert!(matches!(
			finalize_release_with_timeout(
				&ReleaseFinalizeOptions {
					project: proj.clone(),
					env: Some("stage".to_owned()),
					bundle: Some(stage_bundle.dir.clone()),
					cluster: Some("ftp://bad".to_owned()),
					allow_mainnet: true,
				},
				Duration::from_secs(5),
			),
			Err(ReleaseError::InvalidCluster { .. })
		));
		let rpc_err = json!({"jsonrpc":"2.0","id":1,"error":{"code":-32000,"message":"rpc fail"}})
			.to_string();
		let (err_url, handle) = spawn_mock_rpc(vec![rpc_err]);
		assert!(matches!(
			finalize_release_with_timeout(
				&ReleaseFinalizeOptions {
					project: proj.clone(),
					env: Some("stage".to_owned()),
					bundle: Some(stage_bundle.dir.clone()),
					cluster: Some(err_url),
					allow_mainnet: true,
				},
				Duration::from_secs(5),
			),
			Err(ReleaseError::Rpc { .. })
		));
		handle.join().unwrap();

		// Direct ship migration error paths:
		// a) Conflicting active pending publication triggers `begin_publication_attempt_with_options` error.
		let _ = fs::remove_file(&pub_path);
		let (seed_url, seed_srv) = spawn_smart_mock_rpc(SmartMockRpcConfig {
			program_id: program_addr,
			program_authority: Some(auth_addr),
			program_elf: Some(direct_elf.clone()),
			buffer: Some((auth_addr, Some(auth_addr), elf.clone())),
			fail_send_tx_after: None,
			with_query: false,
		});
		let _ = ship_release_with_config(
			&ReleaseShipOptions {
				env: Some("stage".to_owned()),
				bundle: Some(stage_bundle.dir.clone()),
				cluster: Some(seed_url.clone()),
				buffer: Some(auth_addr.to_string()),
				..base_stage_opts()
			},
			&mut runner,
			&mut AutoConfirmer,
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.expect("seed active pending publication");
		// Reset deployed flag on direct_bundle so direct ship runs the fresh reservation path against the conflict!
		let mut direct_m: serde_json::Value = serde_json::from_slice(
			&fs::read(direct_bundle.dir.join(RELEASE_MANIFEST_FILE)).unwrap(),
		)
		.unwrap();
		direct_m["deployed"] = json!(false);
		direct_m["finalized"] = json!(false);
		fs::write(
			direct_bundle.dir.join(RELEASE_MANIFEST_FILE),
			serde_json::to_vec(&direct_m).unwrap(),
		)
		.unwrap();
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					env: Some("direct_full".to_owned()),
					bundle: Some(direct_bundle.dir.clone()),
					cluster: Some(seed_url.clone()),
					record_publication: true,
					..base_stage_opts()
				},
				&mut runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::Migration { .. })
		));

		// b) Runner that removes publications.json mid-deploy triggers `record_publication` MissingPendingPublication error
		//    after `verify_inputs_unchanged` and `verify_publication` succeed.
		struct DeletePubRunner(PathBuf);
		impl CommandRunner for DeletePubRunner {
			fn run(
				&mut self,
				_program: &OsStr,
				_args: &[OsString],
				_env: &[(String, String)],
				_current_dir: &Path,
			) -> std::io::Result<CommandStatus> {
				let _ = fs::remove_file(&self.0);
				Ok(CommandStatus {
					success: true,
					code: Some(0),
				})
			}
		}
		let _ = fs::remove_file(&pub_path);
		let missing_pub_res = ship_release_with_config(
			&ReleaseShipOptions {
				env: Some("direct_full".to_owned()),
				bundle: Some(direct_bundle.dir.clone()),
				cluster: Some(seed_url.clone()),
				record_publication: true,
				..base_stage_opts()
			},
			&mut DeletePubRunner(pub_path.clone()),
			&mut AutoConfirmer,
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		);
		assert!(
			matches!(missing_pub_res, Err(ReleaseError::Migration { .. })),
			"expected Migration error, got {missing_pub_res:?}"
		);

		// Corrupt publications.json hits migration error paths in buffer ship and finalize!
		fs::write(&pub_path, b"{corrupt-ledger").unwrap();
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					env: Some("stage".to_owned()),
					bundle: Some(stage_bundle.dir.clone()),
					cluster: Some(seed_url.clone()),
					buffer: Some(auth_addr.to_string()),
					..base_stage_opts()
				},
				&mut runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::Migration { .. })
		));
		seed_srv.set_program_elf(Some(elf.clone()));
		assert!(matches!(
			finalize_release_with_timeout(
				&ReleaseFinalizeOptions {
					project: proj.clone(),
					env: Some("stage".to_owned()),
					bundle: Some(stage_bundle.dir.clone()),
					cluster: Some(seed_url),
					allow_mainnet: true,
				},
				Duration::from_secs(5),
			),
			Err(ReleaseError::Migration { .. })
		));
		seed_srv.join().unwrap();

		// 7) Remaining ship_release_with_config branches:
		let _ = fs::remove_file(&pub_path);
		let extra_envs = format!(
			"{squads_toml}\n[environments.stage_verify]\ncluster = \"devnet\"\nprogram_id = \
			 \"{TEST_PROGRAM_ID}\"\nupgrade_authority = \"{auth}\"\npayer = \"{payer}\"\n\
			 deploy_mode = \"squads\"\nfreeze_migrations = false\nverifiable = true\n\
			 publish_idl = false\nanchor_verify = [\"pmp\"]\n\n\
			 [environments.direct_plain]\ncluster = \"devnet\"\nprogram_id = \
			 \"{TEST_PROGRAM_ID}\"\nupgrade_authority = \"{auth}\"\npayer = \"{auth}\"\n\
			 deploy_mode = \"direct\"\nfreeze_migrations = false\nverifiable = true\n\
			 publish_idl = false\nanchor_verify = [\"pmp\"]\n",
			auth = toml_path(&auth_kp),
			payer = toml_path(&payer_kp),
		);
		fs::write(proj.join("pina.toml"), &extra_envs).unwrap();

		// (a) Local loopback direct ship with record_publication = false and same-payer PMP verify.
		let plain_bundle = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("direct_plain".to_owned()),
			program: Some(elf_path.clone()),
			build_record: Some(record_path.clone()),
			skip_checks: true,
			quiet_stdout: false,
		})
		.expect("prepare direct_plain");
		let (local_origin, handle) = spawn_smart_mock_rpc(SmartMockRpcConfig {
			program_id: program_addr,
			program_authority: Some(auth_addr),
			program_elf: Some(elf.clone()),
			buffer: Some((auth_addr, Some(auth_addr), elf.clone())),
			fail_send_tx_after: None,
			with_query: false,
		});
		let local_shipped = ship_release_with_config(
			&ReleaseShipOptions {
				env: Some("direct_plain".to_owned()),
				bundle: Some(plain_bundle.dir.clone()),
				cluster: Some(local_origin.clone()),
				record_publication: false,
				..base_stage_opts()
			},
			&mut runner,
			&mut AutoConfirmer,
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.expect("local direct ship without recording publication");
		assert!(!local_shipped.publication_recorded);
		assert_eq!(local_shipped.verify_anchored, vec!["pmp"]);

		// (b) Non-unsent deploy failure (`exit_code = 1`) leaves pending publication intact.
		let _ = fs::remove_file(&pub_path);
		let mut plain_m: serde_json::Value = serde_json::from_slice(
			&fs::read(plain_bundle.dir.join(RELEASE_MANIFEST_FILE)).unwrap(),
		)
		.unwrap();
		plain_m["deployed"] = json!(false);
		fs::write(
			plain_bundle.dir.join(RELEASE_MANIFEST_FILE),
			serde_json::to_vec(&plain_m).unwrap(),
		)
		.unwrap();
		let mut fail_exit_runner = FakeRunner {
			exit_code: 1,
			calls: Vec::new(),
		};
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					env: Some("direct_plain".to_owned()),
					bundle: Some(plain_bundle.dir),
					cluster: Some("devnet".to_owned()),
					..base_stage_opts()
				},
				&mut fail_exit_runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::Deploy(_))
		));

		// (d) Squads verify export with ExportEncoding::Base58, then corrupt pinned build record (`InvalidBundle`).
		let _ = fs::remove_file(&pub_path);
		let sv_bundle = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("stage_verify".to_owned()),
			program: Some(elf_path),
			build_record: Some(record_path),
			skip_checks: true,
			quiet_stdout: false,
		})
		.expect("prepare stage_verify");
		let sv_shipped = ship_release_with_config(
			&ReleaseShipOptions {
				env: Some("stage_verify".to_owned()),
				bundle: Some(sv_bundle.dir.clone()),
				cluster: Some(local_origin.clone()),
				buffer: Some(auth_addr.to_string()),
				export_encoding: ExportEncoding::Base58,
				..base_stage_opts()
			},
			&mut runner,
			&mut AutoConfirmer,
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.expect("squads verify export base58");
		let sv_doc: serde_json::Value =
			serde_json::from_slice(&fs::read(sv_shipped.squads_bundle_path.unwrap()).unwrap())
				.unwrap();
		assert_eq!(sv_doc["verifyTransactions"][0]["encoding"], "base58");
		assert!(sv_doc.get("bufferAuthorityHandoff").is_none());

		// Corrupt pinned build record JSON AND update its pinned digest so load_and_verify passes and read_record fails!
		let _ = fs::remove_file(&pub_path);
		let rec_path = sv_bundle.build_record_path().unwrap();
		fs::write(&rec_path, b"{}").unwrap();
		let corrupt_rec_sha = sha256_hex(b"{}");
		let mut sv_manifest_val: serde_json::Value =
			serde_json::from_slice(&fs::read(sv_bundle.dir.join(RELEASE_MANIFEST_FILE)).unwrap())
				.unwrap();
		sv_manifest_val["buildRecordSha256"] = json!(corrupt_rec_sha);
		fs::write(
			sv_bundle.dir.join(RELEASE_MANIFEST_FILE),
			serde_json::to_vec(&sv_manifest_val).unwrap(),
		)
		.unwrap();
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					env: Some("stage_verify".to_owned()),
					bundle: Some(sv_bundle.dir),
					cluster: Some(local_origin),
					buffer: Some(auth_addr.to_string()),
					..base_stage_opts()
				},
				&mut runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::InvalidBundle { .. })
		));
		handle.join().unwrap();

		// Invalid program_id inside bundle manifest hits InvalidAddress in both ship & finalize.
		let mut bad_pid_val: serde_json::Value = serde_json::from_slice(
			&fs::read(stage_bundle.dir.join(RELEASE_MANIFEST_FILE)).unwrap(),
		)
		.unwrap();
		bad_pid_val["programId"] = json!("not-a-valid-pubkey");
		fs::write(
			stage_bundle.dir.join(RELEASE_MANIFEST_FILE),
			serde_json::to_vec(&bad_pid_val).unwrap(),
		)
		.unwrap();
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					env: Some("stage".to_owned()),
					bundle: Some(stage_bundle.dir.clone()),
					cluster: Some("devnet".to_owned()),
					..base_stage_opts()
				},
				&mut runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::InvalidAddress { .. })
		));
		assert!(matches!(
			finalize_release_with_timeout(
				&ReleaseFinalizeOptions {
					project: proj,
					env: Some("stage".to_owned()),
					bundle: Some(stage_bundle.dir),
					cluster: Some("devnet".to_owned()),
					allow_mainnet: true,
				},
				Duration::from_secs(5),
			),
			Err(ReleaseError::InvalidAddress { .. })
		));
	}

	struct RejectConfirmer;

	impl DeploymentConfirmer for RejectConfirmer {
		fn confirm(&mut self, _prompt: &str) -> std::io::Result<bool> {
			Ok(false)
		}
	}

	#[test]
	fn release_json_and_edge_case_invariants() {
		let temp = tempfile::tempdir().unwrap();
		let (auth_kp, auth_addr) = write_keypair(temp.path(), "auth.json", [0x51; 32]);
		let (payer_kp, _) = write_keypair(temp.path(), "payer.json", [0x52; 32]);

		// Project WITHOUT migrations/manifest.json and with freeze_migrations = true in buffer mode.
		let proj = temp.path().join("no_mig_freeze");
		fs::create_dir_all(proj.join("src")).unwrap();
		fs::write(
			proj.join("Cargo.toml"),
			"[package]\nname = \"rel_prog\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
		)
		.unwrap();
		fs::write(
			proj.join("src/lib.rs"),
			format!("use pina::*;\ndeclare_id!(\"{TEST_PROGRAM_ID}\");\n"),
		)
		.unwrap();
		fs::write(
			proj.join("pina.toml"),
			format!(
				"[environments.freeze_buf]\ncluster = \"devnet\"\nprogram_id = \
				 \"{TEST_PROGRAM_ID}\"\nupgrade_authority = \"{}\"\npayer = \"{}\"\ndeploy_mode = \
				 \"buffer\"\nfreeze_migrations = true\nverifiable = false\npublish_idl = false\n",
				toml_path(&auth_kp),
				toml_path(&payer_kp)
			),
		)
		.unwrap();

		let elf = sample_sbf_elf(0x55);
		let elf_path = temp.path().join("rel_prog.so");
		fs::write(&elf_path, &elf).unwrap();
		let bundle = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("freeze_buf".to_owned()),
			program: Some(elf_path),
			build_record: None,
			skip_checks: true,
			quiet_stdout: false,
		})
		.expect("prepare freeze_buf");

		// 1) Exercise ReleaseBundle::to_json_pretty.
		let bundle_json: serde_json::Value =
			serde_json::from_str(&bundle.to_json_pretty()).expect("parse bundle json");
		assert_eq!(bundle_json["manifest"]["environment"], "freeze_buf");
		assert_eq!(
			bundle_json["manifest"]["elfSha256"],
			bundle.manifest.elf_sha256
		);

		// 2) RejectConfirmer with yes=false kills DynConfirmer::confirm -> Ok(true).
		let mut runner = FakeRunner {
			exit_code: 0,
			calls: Vec::new(),
		};
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					project: proj.clone(),
					env: Some("freeze_buf".to_owned()),
					bundle: Some(bundle.dir.clone()),
					cluster: Some("devnet".to_owned()),
					authority: None,
					payer: None,
					program_keypair: None,
					upgrade_only: true,
					buffer: None,
					priority_fee: 0,
					export_encoding: ExportEncoding::Base64,
					yes: false,
					allow_mainnet: false,
					record_publication: false,
					remote_command: None,
				},
				&mut runner,
				&mut RejectConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::Deploy(DeployError::ConfirmationRequired))
		));

		// 3) Buffer ship with freezes=true and NO migrations manifest => pending is None =>
		//    publication_recorded == false && publication_frozen == false!
		let program_addr = Address::from_str(TEST_PROGRAM_ID).unwrap();
		let (buf_url, buf_srv) = spawn_smart_mock_rpc(SmartMockRpcConfig {
			program_id: program_addr,
			program_authority: Some(auth_addr),
			program_elf: Some(elf.clone()),
			buffer: Some((auth_addr, Some(auth_addr), elf)),
			fail_send_tx_after: None,
			with_query: false,
		});
		let shipped = ship_release_with_config(
			&ReleaseShipOptions {
				project: proj,
				env: Some("freeze_buf".to_owned()),
				bundle: Some(bundle.dir.clone()),
				cluster: Some(buf_url),
				authority: None,
				payer: None,
				program_keypair: None,
				upgrade_only: true,
				buffer: Some(auth_addr.to_string()),
				priority_fee: 0,
				export_encoding: ExportEncoding::Base64,
				yes: true,
				allow_mainnet: false,
				record_publication: false,
				remote_command: None,
			},
			&mut runner,
			&mut AutoConfirmer,
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.expect("ship buffer without migrations manifest");
		buf_srv.join().unwrap();
		assert!(!shipped.publication_recorded);
		assert!(!shipped.publication_frozen);

		// 4) Exercise ReleaseShipOutcome::to_json_pretty (both Some & None optional fields)
		//    and ReleaseFinalizeOutcome::to_json_pretty.
		let ship_json: serde_json::Value =
			serde_json::from_str(&shipped.to_json_pretty()).expect("parse ship json");
		assert_eq!(ship_json["environment"], "freeze_buf");
		assert_eq!(ship_json["stagedBuffer"], auth_addr.to_string());
		assert!(ship_json.get("squadsBundlePath").is_some());

		let mut shipped_minimal = shipped;
		shipped_minimal.staged_buffer = None;
		shipped_minimal.squads_bundle_path = None;
		let min_json: serde_json::Value =
			serde_json::from_str(&shipped_minimal.to_json_pretty()).expect("parse min ship json");
		assert!(min_json.get("stagedBuffer").is_none());
		assert!(min_json.get("squadsBundlePath").is_none());

		let finalize_out = ReleaseFinalizeOutcome {
			bundle_dir: bundle.dir.clone(),
			environment: "freeze_buf".to_owned(),
			cluster: "devnet".to_owned(),
			program_id: TEST_PROGRAM_ID.to_owned(),
			elf_sha256: bundle.manifest.elf_sha256.clone(),
			on_chain_hash: bundle.manifest.elf_sha256.clone(),
			receipt_committed: true,
			frozen: true,
			finalized: true,
		};
		let fin_json: serde_json::Value =
			serde_json::from_str(&finalize_out.to_json_pretty()).expect("parse finalize json");
		assert_eq!(fin_json["environment"], "freeze_buf");
		assert_eq!(fin_json["receiptCommitted"], true);

		// 5) Load-and-verify rejects BOTH 64 non-hex chars AND 63 hex chars, plus malformed optional string fields!
		let orig = fs::read(bundle.dir.join(RELEASE_MANIFEST_FILE)).unwrap();
		for bad_sha in ["z".repeat(64), "a".repeat(63)] {
			let mut doc: serde_json::Value = serde_json::from_slice(&orig).unwrap();
			doc["elfSha256"] = json!(bad_sha);
			fs::write(
				bundle.dir.join(RELEASE_MANIFEST_FILE),
				serde_json::to_vec(&doc).unwrap(),
			)
			.unwrap();
			assert!(matches!(
				ReleaseBundle::load_and_verify(&bundle.dir),
				Err(ReleaseError::InvalidBundle { .. })
			));
		}
		for opt_key in ["manifestSha256", "buildRecordSha256", "computeUnitsSha256"] {
			let mut doc: serde_json::Value = serde_json::from_slice(&orig).unwrap();
			doc[opt_key] = json!(12345);
			fs::write(
				bundle.dir.join(RELEASE_MANIFEST_FILE),
				serde_json::to_vec(&doc).unwrap(),
			)
			.unwrap();
			assert!(matches!(
				ReleaseBundle::load_and_verify(&bundle.dir),
				Err(ReleaseError::InvalidBundle { .. })
			));
		}
	}

	#[test]
	fn release_hardening_invariants_and_recovery_paths() {
		let temp = tempfile::tempdir().unwrap();
		let (auth_kp, auth_addr) = write_keypair(temp.path(), "auth.json", [0x61; 32]);
		let (payer_kp, payer_addr) = write_keypair(temp.path(), "payer.json", [0x62; 32]);
		let proj = make_release_project(
			temp.path(),
			&auth_kp.display().to_string(),
			&payer_kp.display().to_string(),
		);
		let elf = sample_sbf_elf(0x63);
		let (elf_path, record_path, _) = write_build_record_v2(temp.path(), &elf);
		let program_addr = Address::from_str(TEST_PROGRAM_ID).unwrap();

		// 1) Content-addressed bundle immutability: identical prepare reuses bundle without resetting lifecycle state;
		//    changing a pinned input (compute-units.json) creates a distinct bundle directory without overwriting the first!
		let b1 = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("mainnet".to_owned()),
			program: Some(elf_path.clone()),
			build_record: Some(record_path.clone()),
			skip_checks: true,
			quiet_stdout: false,
		})
		.expect("prepare b1");
		let mut m1 = b1.manifest.clone();
		m1.finalized = true;
		write_release_manifest(&b1.dir, &m1).unwrap();
		let b1_reused = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("mainnet".to_owned()),
			program: Some(elf_path.clone()),
			build_record: Some(record_path.clone()),
			skip_checks: true,
			quiet_stdout: false,
		})
		.expect("reuse identical b1");
		assert_eq!(b1_reused.dir, b1.dir);
		assert!(
			b1_reused.manifest.finalized,
			"re-prepare must not reset lifecycle state"
		);

		fs::write(
			proj.join(COMPUTE_UNITS_FILE),
			r#"{"schemaVersion":1,"measurement":"surfpool-simulation-max","instructions":{"inc":{"computeUnits":99,"samples":1}}}"#,
		)
		.unwrap();
		let b2 = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("mainnet".to_owned()),
			program: Some(elf_path.clone()),
			build_record: Some(record_path.clone()),
			skip_checks: true,
			quiet_stdout: false,
		})
		.expect("prepare b2 with updated compute units");
		assert_ne!(b2.dir, b1.dir);
		assert!(!b2.manifest.finalized);
		assert!(
			ReleaseBundle::load_and_verify(&b1.dir)
				.unwrap()
				.manifest
				.finalized
		);

		// 2) Pre-staged --buffer security checks:
		//    a) Mainnet without --allow-mainnet fails closed.
		let mut runner = FakeRunner {
			exit_code: 0,
			calls: Vec::new(),
		};
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					project: proj.clone(),
					env: Some("mainnet".to_owned()),
					bundle: Some(b2.dir.clone()),
					cluster: Some("mainnet".to_owned()),
					authority: None,
					payer: None,
					program_keypair: None,
					upgrade_only: true,
					buffer: Some(payer_addr.to_string()),
					priority_fee: 0,
					export_encoding: ExportEncoding::Base64,
					yes: true,
					allow_mainnet: false,
					record_publication: false,
					remote_command: None,
				},
				&mut runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::MainnetAcknowledgementRequired)
		));

		//    b) Buffer hash mismatch fails with OnChainHashMismatch (exit code 2).
		let (bad_buf_url, bad_buf_srv) = spawn_smart_mock_rpc(SmartMockRpcConfig {
			program_id: program_addr,
			program_authority: Some(auth_addr),
			program_elf: Some(elf.clone()),
			buffer: Some((payer_addr, Some(auth_addr), sample_sbf_elf(0x77))),
			fail_send_tx_after: None,
			with_query: false,
		});
		let mismatch_err = ship_release_with_config(
			&ReleaseShipOptions {
				project: proj.clone(),
				env: Some("mainnet".to_owned()),
				bundle: Some(b2.dir.clone()),
				cluster: Some(bad_buf_url),
				authority: None,
				payer: None,
				program_keypair: None,
				upgrade_only: true,
				buffer: Some(payer_addr.to_string()),
				priority_fee: 0,
				export_encoding: ExportEncoding::Base64,
				yes: true,
				allow_mainnet: true,
				record_publication: false,
				remote_command: None,
			},
			&mut runner,
			&mut AutoConfirmer,
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.expect_err("buffer hash mismatch");
		bad_buf_srv.join().unwrap();
		assert_eq!(mismatch_err.exit_code(), 2);

		//    c) Immutable buffer (authority = None) fails closed with InvalidBundle.
		let (imm_buf_url, imm_buf_srv) = spawn_smart_mock_rpc(SmartMockRpcConfig {
			program_id: program_addr,
			program_authority: Some(auth_addr),
			program_elf: Some(elf.clone()),
			buffer: Some((payer_addr, None, elf.clone())),
			fail_send_tx_after: None,
			with_query: false,
		});
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					project: proj.clone(),
					env: Some("mainnet".to_owned()),
					bundle: Some(b2.dir.clone()),
					cluster: Some(imm_buf_url),
					authority: None,
					payer: None,
					program_keypair: None,
					upgrade_only: true,
					buffer: Some(payer_addr.to_string()),
					priority_fee: 0,
					export_encoding: ExportEncoding::Base64,
					yes: true,
					allow_mainnet: true,
					record_publication: false,
					remote_command: None,
				},
				&mut runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::InvalidBundle { .. })
		));
		imm_buf_srv.join().unwrap();

		//    d) Pre-staged buffer with no payer configured & authority != upgrade_authority emits placeholder payer in handoff.
		let (handoff_url, handoff_srv) = spawn_smart_mock_rpc(SmartMockRpcConfig {
			program_id: program_addr,
			program_authority: Some(auth_addr),
			program_elf: Some(elf.clone()),
			buffer: Some((payer_addr, Some(payer_addr), elf.clone())),
			fail_send_tx_after: None,
			with_query: false,
		});
		let pina_toml = fs::read_to_string(proj.join("pina.toml")).unwrap();
		fs::write(
			proj.join("pina.toml"),
			format!(
				"{pina_toml}\n[environments.buf_no_payer]\ncluster = \"devnet\"\nprogram_id = \
				 \"{TEST_PROGRAM_ID}\"\nupgrade_authority = \"{auth_addr}\"\ndeploy_mode = \
				 \"buffer\"\nfreeze_migrations = false\nverifiable = false\npublish_idl = false\n\
				 \n[environments.need_verify]\ncluster = \"devnet\"\nprogram_id = \
				 \"{TEST_PROGRAM_ID}\"\nupgrade_authority = \"{}\"\npayer = \"{}\"\ndeploy_mode = \
				 \"direct\"\nfreeze_migrations = false\nverifiable = false\npublish_idl = false\n\
				 anchor_verify = [\"pmp\"]\n",
				toml_path(&auth_kp),
				toml_path(&payer_kp),
			),
		)
		.unwrap();
		let b_np = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("buf_no_payer".to_owned()),
			program: Some(elf_path.clone()),
			build_record: None,
			skip_checks: true,
			quiet_stdout: false,
		})
		.unwrap();
		let out_np = ship_release_with_config(
			&ReleaseShipOptions {
				project: proj.clone(),
				env: Some("buf_no_payer".to_owned()),
				bundle: Some(b_np.dir.clone()),
				cluster: Some(handoff_url.clone()),
				authority: None,
				payer: None,
				program_keypair: None,
				upgrade_only: true,
				buffer: Some(payer_addr.to_string()),
				priority_fee: 0,
				export_encoding: ExportEncoding::Base64,
				yes: true,
				allow_mainnet: true,
				record_publication: false,
				remote_command: None,
			},
			&mut runner,
			&mut AutoConfirmer,
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.expect("pre-staged buffer handoff without payer");
		let sq_np: serde_json::Value =
			serde_json::from_slice(&fs::read(out_np.squads_bundle_path.unwrap()).unwrap()).unwrap();
		assert_eq!(
			sq_np["bufferAuthorityHandoff"]["args"][6],
			"<BUFFER_AUTHORITY_KEYPAIR>"
		);

		// 3) anchor_verify configured without build record fails closed BEFORE deploying or staging!
		let b_nv = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("need_verify".to_owned()),
			program: Some(elf_path.clone()),
			build_record: None,
			skip_checks: true,
			quiet_stdout: false,
		})
		.unwrap();
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					project: proj.clone(),
					env: Some("need_verify".to_owned()),
					bundle: Some(b_nv.dir),
					cluster: Some(handoff_url.clone()),
					authority: None,
					payer: None,
					program_keypair: None,
					upgrade_only: true,
					buffer: None,
					priority_fee: 0,
					export_encoding: ExportEncoding::Base64,
					yes: true,
					allow_mainnet: false,
					record_publication: false,
					remote_command: None,
				},
				&mut runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::InvalidBundle { .. })
		));

		// 4) Automatic staging reserves pending publication BEFORE running write-buffer, discards on unsent failure,
		//    and a follow-up --buffer retry attaches the real buffer address to the reservation!
		let pub_path = proj.join("migrations/publications.json");
		let _ = fs::remove_file(&pub_path);
		struct UnsentRunner;
		impl CommandRunner for UnsentRunner {
			fn run(
				&mut self,
				_p: &OsStr,
				_a: &[OsString],
				_e: &[(String, String)],
				_c: &Path,
			) -> std::io::Result<CommandStatus> {
				Err(std::io::Error::new(std::io::ErrorKind::NotFound, "missing"))
			}
		}
		let unsent_err = ship_release_with_config(
			&ReleaseShipOptions {
				project: proj.clone(),
				env: Some("mainnet".to_owned()),
				bundle: Some(b2.dir.clone()),
				cluster: Some(handoff_url.clone()),
				authority: None,
				payer: None,
				program_keypair: None,
				upgrade_only: true,
				buffer: None,
				priority_fee: 0,
				export_encoding: ExportEncoding::Base64,
				yes: true,
				allow_mainnet: false,
				record_publication: false,
				remote_command: None,
			},
			&mut UnsentRunner,
			&mut AutoConfirmer,
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.expect_err("unsent runner must fail");
		assert!(
			matches!(&unsent_err, ReleaseError::Deploy(err) if err.is_unsent()),
			"expected unsent deploy error, got {unsent_err:?}"
		);
		let pub_after_unsent: serde_json::Value =
			serde_json::from_slice(&fs::read(&pub_path).unwrap()).unwrap();
		assert!(
			pub_after_unsent["pending"].is_null(),
			"unsent buffer staging must discard its fresh pending reservation"
		);
		// Sent buffer staging failure (nonzero exit, !is_unsent) must RETAIN pending, and a
		// retried (!fresh) unsent failure must NOT discard that pre-existing pending reservation.
		struct BufferExitFailRunner;
		impl CommandRunner for BufferExitFailRunner {
			fn run(
				&mut self,
				_p: &OsStr,
				_a: &[OsString],
				_e: &[(String, String)],
				_c: &Path,
			) -> std::io::Result<CommandStatus> {
				Ok(CommandStatus {
					success: false,
					code: Some(1),
				})
			}
		}
		let buffer_stage_opts = || {
			ReleaseShipOptions {
				project: proj.clone(),
				env: Some("mainnet".to_owned()),
				bundle: Some(b2.dir.clone()),
				cluster: Some(handoff_url.clone()),
				authority: None,
				payer: None,
				program_keypair: None,
				upgrade_only: true,
				buffer: None,
				priority_fee: 0,
				export_encoding: ExportEncoding::Base64,
				yes: true,
				allow_mainnet: false,
				record_publication: false,
				remote_command: None,
			}
		};
		assert!(matches!(
			ship_release_with_config(
				&buffer_stage_opts(),
				&mut BufferExitFailRunner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::Deploy(_))
		));
		let pub_after_buf_exit: serde_json::Value =
			serde_json::from_slice(&fs::read(&pub_path).unwrap()).unwrap();
		assert!(
			!pub_after_buf_exit["pending"].is_null(),
			"sent buffer staging failure must retain pending reservation"
		);
		assert!(matches!(
			ship_release_with_config(
				&buffer_stage_opts(),
				&mut UnsentRunner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::Deploy(err)) if err.is_unsent()
		));
		let pub_after_buf_retry_unsent: serde_json::Value =
			serde_json::from_slice(&fs::read(&pub_path).unwrap()).unwrap();
		assert!(
			!pub_after_buf_retry_unsent["pending"].is_null(),
			"unsent retry of an existing buffer pending reservation must not discard it"
		);
		// Now stage successfully (buffer_address = None), then retry with `--buffer <payer_addr>` to attach real address!
		let staged1 = ship_release_with_config(
			&ReleaseShipOptions {
				project: proj.clone(),
				env: Some("mainnet".to_owned()),
				bundle: Some(b2.dir.clone()),
				cluster: Some(handoff_url.clone()),
				authority: None,
				payer: None,
				program_keypair: None,
				upgrade_only: true,
				buffer: None,
				priority_fee: 0,
				export_encoding: ExportEncoding::Base64,
				yes: true,
				allow_mainnet: false,
				record_publication: false,
				remote_command: None,
			},
			&mut runner,
			&mut AutoConfirmer,
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.expect("auto stage buffer");
		assert!(staged1.staged_buffer.is_none());
		let attached = ship_release_with_config(
			&ReleaseShipOptions {
				project: proj.clone(),
				env: Some("mainnet".to_owned()),
				bundle: Some(b2.dir.clone()),
				cluster: Some(handoff_url.clone()),
				authority: None,
				payer: None,
				program_keypair: None,
				upgrade_only: true,
				buffer: Some(payer_addr.to_string()),
				priority_fee: 0,
				export_encoding: ExportEncoding::Base64,
				yes: true,
				allow_mainnet: false,
				record_publication: false,
				remote_command: None,
			},
			&mut runner,
			&mut AutoConfirmer,
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.expect("attach real buffer address on retry");
		assert_eq!(
			attached.staged_buffer.as_deref(),
			Some(payer_addr.to_string().as_str())
		);

		// 5) Direct ship metadata retry recovery: fail sendTransaction after IDL succeeds so verify fails mid-way,
		//    then rerun ship -> skips redeploy & skips already-published IDL, finishes verify & marks finalized!
		let _ = fs::remove_file(&pub_path);
		fs::write(
			proj.join("pina.toml"),
			format!(
				"{pina_toml}\n[environments.direct_retry]\ncluster = \"devnet\"\nprogram_id = \
				 \"{TEST_PROGRAM_ID}\"\nupgrade_authority = \"{}\"\npayer = \"{}\"\ndeploy_mode = \
				 \"direct\"\nfreeze_migrations = false\nverifiable = true\npublish_idl = true\n\
				 anchor_verify = [\"pmp\", \"otter-verify\"]\n",
				toml_path(&auth_kp),
				toml_path(&payer_kp),
			),
		)
		.unwrap();
		let b_retry = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("direct_retry".to_owned()),
			program: Some(elf_path.clone()),
			build_record: Some(record_path.clone()),
			skip_checks: true,
			quiet_stdout: false,
		})
		.unwrap();
		let (retry_url, retry_srv) = spawn_smart_mock_rpc(SmartMockRpcConfig {
			program_id: program_addr,
			program_authority: Some(auth_addr),
			program_elf: Some(elf.clone()),
			buffer: None,
			fail_send_tx_after: Some(2), /* tx 0 = IDL, tx 1 = pmp verify, tx 2 = otter-verify fails! */
			with_query: false,
		});
		let mut deploy_runner = FakeRunner {
			exit_code: 0,
			calls: Vec::new(),
		};
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					project: proj.clone(),
					env: Some("direct_retry".to_owned()),
					bundle: Some(b_retry.dir.clone()),
					cluster: Some(retry_url.clone()),
					authority: None,
					payer: None,
					program_keypair: None,
					upgrade_only: true,
					buffer: None,
					priority_fee: 0,
					export_encoding: ExportEncoding::Base64,
					yes: true,
					allow_mainnet: false,
					record_publication: true,
					remote_command: None,
				},
				&mut deploy_runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::Anchor(_))
		));
		assert_eq!(deploy_runner.calls.len(), 1);
		let mid_state = ReleaseBundle::load_and_verify(&b_retry.dir).unwrap();
		assert!(mid_state.manifest.deployed);
		assert!(mid_state.manifest.idl_published);
		assert_eq!(mid_state.manifest.verify_anchored, vec!["pmp"]);
		assert!(!mid_state.manifest.finalized);

		// Calling finalize before otter-verify completes must fail and leave finalized = false!
		assert!(matches!(
			finalize_release_with_timeout(
				&ReleaseFinalizeOptions {
					project: proj.clone(),
					env: Some("direct_retry".to_owned()),
					bundle: Some(b_retry.dir.clone()),
					cluster: Some(retry_url.clone()),
					allow_mainnet: false,
				},
				Duration::from_secs(5),
			),
			Err(ReleaseError::PreflightFailed { .. })
		));
		assert!(
			!ReleaseBundle::load_and_verify(&b_retry.dir)
				.unwrap()
				.manifest
				.finalized
		);

		// Retrying against a DIFFERENT target (`handoff_url`) must fail closed with InvalidBundle!
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					project: proj.clone(),
					env: Some("direct_retry".to_owned()),
					bundle: Some(b_retry.dir.clone()),
					cluster: Some(handoff_url.clone()),
					authority: None,
					payer: None,
					program_keypair: None,
					upgrade_only: true,
					buffer: None,
					priority_fee: 0,
					export_encoding: ExportEncoding::Base64,
					yes: true,
					allow_mainnet: false,
					record_publication: true,
					remote_command: None,
				},
				&mut deploy_runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::InvalidBundle { .. })
		));

		// Retry on same target with Loader v2 fails with Rpc (exit code 1).
		retry_srv.set_loader_v2(true);
		let retry_v2 = ship_release_with_config(
			&ReleaseShipOptions {
				project: proj.clone(),
				env: Some("direct_retry".to_owned()),
				bundle: Some(b_retry.dir.clone()),
				cluster: Some(retry_url.clone()),
				authority: None,
				payer: None,
				program_keypair: None,
				upgrade_only: true,
				buffer: None,
				priority_fee: 0,
				export_encoding: ExportEncoding::Base64,
				yes: true,
				allow_mainnet: false,
				record_publication: true,
				remote_command: None,
			},
			&mut deploy_runner,
			&mut AutoConfirmer,
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.expect_err("retry with Loader v2 must fail");
		assert!(matches!(retry_v2, ReleaseError::Rpc { .. }));
		retry_srv.set_loader_v2(false);

		// Retry on same target against mismatching on-chain Upgradeable ELF fails closed with exit_code 2!
		retry_srv.set_program_elf(Some(sample_sbf_elf(0x99)));
		let retry_mismatch = ship_release_with_config(
			&ReleaseShipOptions {
				project: proj.clone(),
				env: Some("direct_retry".to_owned()),
				bundle: Some(b_retry.dir.clone()),
				cluster: Some(retry_url.clone()),
				authority: None,
				payer: None,
				program_keypair: None,
				upgrade_only: true,
				buffer: None,
				priority_fee: 0,
				export_encoding: ExportEncoding::Base64,
				yes: true,
				allow_mainnet: false,
				record_publication: true,
				remote_command: None,
			},
			&mut deploy_runner,
			&mut AutoConfirmer,
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.expect_err("retry with wrong on-chain hash fails");
		assert_eq!(retry_mismatch.exit_code(), 2);

		// Retry on same target with matching Upgradeable ELF completes otter-verify without redeploying!
		retry_srv.set_program_elf(Some(elf.clone()));
		retry_srv.set_fail_send_tx_after(None);
		let resumed = ship_release_with_config(
			&ReleaseShipOptions {
				project: proj.clone(),
				env: Some("direct_retry".to_owned()),
				bundle: Some(b_retry.dir.clone()),
				cluster: Some(retry_url.clone()),
				authority: None,
				payer: None,
				program_keypair: None,
				upgrade_only: true,
				buffer: None,
				priority_fee: 0,
				export_encoding: ExportEncoding::Base64,
				yes: true,
				allow_mainnet: false,
				record_publication: true,
				remote_command: None,
			},
			&mut deploy_runner,
			&mut AutoConfirmer,
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.expect("resume unfinished metadata");
		let finalized_direct = finalize_release_with_timeout(
			&ReleaseFinalizeOptions {
				project: proj.clone(),
				env: Some("direct_retry".to_owned()),
				bundle: Some(b_retry.dir.clone()),
				cluster: Some(retry_url),
				allow_mainnet: false,
			},
			Duration::from_secs(5),
		)
		.expect("finalize completed direct release");
		assert!(finalized_direct.finalized);
		retry_srv.join().unwrap();
		assert_eq!(deploy_runner.calls.len(), 1, "must not redeploy on retry");
		assert!(resumed.idl_published);
		assert_eq!(resumed.verify_anchored, vec!["pmp", "otter-verify"]);
		assert!(resumed.finalized);

		// 6) Migration snapshot drift checks (modified, disappeared, appeared).
		let mig_manifest_path = proj.join(MANIFEST_PATH);
		let orig_mig_manifest = fs::read(&mig_manifest_path).unwrap();
		fs::write(&mig_manifest_path, b"{\"changed\":true}").unwrap();
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					project: proj.clone(),
					env: Some("mainnet".to_owned()),
					bundle: Some(b2.dir.clone()),
					cluster: Some(handoff_url.clone()),
					authority: None,
					payer: None,
					program_keypair: None,
					upgrade_only: true,
					buffer: Some(payer_addr.to_string()),
					priority_fee: 0,
					export_encoding: ExportEncoding::Base64,
					yes: true,
					allow_mainnet: true,
					record_publication: false,
					remote_command: None,
				},
				&mut runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::BundleTampered { .. })
		));
		fs::remove_file(&mig_manifest_path).unwrap();
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					project: proj.clone(),
					env: Some("mainnet".to_owned()),
					bundle: Some(b2.dir.clone()),
					cluster: Some(handoff_url.clone()),
					authority: None,
					payer: None,
					program_keypair: None,
					upgrade_only: true,
					buffer: Some(payer_addr.to_string()),
					priority_fee: 0,
					export_encoding: ExportEncoding::Base64,
					yes: true,
					allow_mainnet: true,
					record_publication: false,
					remote_command: None,
				},
				&mut runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::BundleTampered { .. })
		));
		// Prepare a bundle while manifest is absent (non-migration program), then restore manifest -> fails closed!
		let orig_lib_rs = fs::read_to_string(proj.join("src/lib.rs")).unwrap();
		fs::write(
			proj.join("src/lib.rs"),
			orig_lib_rs.replace(", migrations", ""),
		)
		.unwrap();
		let b_no_mig = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("devnet".to_owned()),
			program: Some(elf_path),
			build_record: None,
			skip_checks: true,
			quiet_stdout: false,
		})
		.unwrap();
		fs::write(proj.join("src/lib.rs"), &orig_lib_rs).unwrap();
		fs::write(&mig_manifest_path, &orig_mig_manifest).unwrap();
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					project: proj.clone(),
					env: Some("devnet".to_owned()),
					bundle: Some(b_no_mig.dir),
					cluster: Some(handoff_url.clone()),
					authority: None,
					payer: None,
					program_keypair: None,
					upgrade_only: true,
					buffer: None,
					priority_fee: 0,
					export_encoding: ExportEncoding::Base64,
					yes: true,
					allow_mainnet: false,
					record_publication: false,
					remote_command: None,
				},
				&mut runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::BundleTampered { .. })
		));

		// 6b) Additional hardening coverage:
		//     - find_latest skips incomplete `{env}-*` directories lacking release.json
		let rel_dir = b2.dir.parent().unwrap();
		let incomplete_dir = rel_dir.join("mainnet-incomplete");
		fs::create_dir_all(&incomplete_dir).unwrap();
		assert!(ReleaseBundle::find_latest(rel_dir, "mainnet").is_ok());
		fs::remove_dir_all(&incomplete_dir).unwrap();

		//     - finalize_staged_bundle removes staging_dir on write error and on rename error
		let tmp_stage = temp.path().join("stage-write-err");
		let tmp_dest = temp.path().join("dest-write-err");
		assert!(matches!(
			finalize_staged_bundle(&tmp_stage, &tmp_dest, |_| {
				Err(ReleaseError::InvalidConfiguration {
					reason: "forced staging error".to_owned(),
				})
			}),
			Err(ReleaseError::InvalidConfiguration { .. })
		));
		assert!(!tmp_stage.exists());

		let tmp_stage2 = temp.path().join("stage-rename-err");
		let occupied_dest = temp.path().join("occupied-dest");
		fs::create_dir_all(&occupied_dest).unwrap();
		fs::write(occupied_dest.join("blocker"), b"x").unwrap();
		assert!(matches!(
			finalize_staged_bundle(&tmp_stage2, &occupied_dest, |_| Ok(())),
			Err(ReleaseError::Io { .. })
		));
		assert!(!tmp_stage2.exists());

		//     - `cluster: None` resolves cluster from `[environments.mainnet]` via resolve_target_string
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					project: proj.clone(),
					env: Some("mainnet".to_owned()),
					bundle: Some(b2.dir.clone()),
					cluster: None,
					authority: None,
					payer: None,
					program_keypair: None,
					upgrade_only: true,
					buffer: Some(payer_addr.to_string()),
					priority_fee: 0,
					export_encoding: ExportEncoding::Base64,
					yes: true,
					allow_mainnet: false,
					record_publication: false,
					remote_command: None,
				},
				&mut runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::MainnetAcknowledgementRequired)
		));

		//     - Empty mock RPC exercises missing-account RPC errors on pre-staged --buffer and direct retry
		let (empty_url, empty_srv) = spawn_smart_mock_rpc(SmartMockRpcConfig {
			program_id: program_addr,
			program_authority: Some(auth_addr),
			program_elf: None,
			buffer: None,
			fail_send_tx_after: None,
			with_query: false,
		});
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					project: proj.clone(),
					env: Some("mainnet".to_owned()),
					bundle: Some(b2.dir.clone()),
					cluster: Some(empty_url.clone()),
					authority: None,
					payer: None,
					program_keypair: None,
					upgrade_only: true,
					buffer: Some(payer_addr.to_string()),
					priority_fee: 0,
					export_encoding: ExportEncoding::Base64,
					yes: true,
					allow_mainnet: false,
					record_publication: false,
					remote_command: None,
				},
				&mut runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::Rpc {
				method: "getAccountInfo",
				..
			})
		));
		let empty_cluster = Cluster::from_rpc_target(&empty_url).unwrap();
		let empty_target = publication_target_identity(&empty_cluster);
		let mut m_empty = ReleaseBundle::load_and_verify(&b_retry.dir)
			.unwrap()
			.manifest;
		m_empty.metadata_target =
			Some(format!("{}|{}", empty_target.cluster, empty_target.rpc_key));
		write_release_manifest(&b_retry.dir, &m_empty).unwrap();
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					project: proj.clone(),
					env: Some("direct_retry".to_owned()),
					bundle: Some(b_retry.dir.clone()),
					cluster: Some(empty_url),
					authority: None,
					payer: None,
					program_keypair: None,
					upgrade_only: true,
					buffer: None,
					priority_fee: 0,
					export_encoding: ExportEncoding::Base64,
					yes: true,
					allow_mainnet: false,
					record_publication: false,
					remote_command: None,
				},
				&mut runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::Rpc {
				method: "getMultipleAccounts",
				..
			})
		));
		empty_srv.join().unwrap();

		//     - Non-unsent auto-stage runner failure preserves pending publication; corrupt ledger errors both paths
		let _ = fs::remove_file(&pub_path);
		let mut sent_fail_runner = FakeRunner {
			exit_code: 1,
			calls: Vec::new(),
		};
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					project: proj.clone(),
					env: Some("mainnet".to_owned()),
					bundle: Some(b2.dir.clone()),
					cluster: Some(handoff_url.clone()),
					authority: None,
					payer: None,
					program_keypair: None,
					upgrade_only: true,
					buffer: None,
					priority_fee: 0,
					export_encoding: ExportEncoding::Base64,
					yes: true,
					allow_mainnet: false,
					record_publication: false,
					remote_command: None,
				},
				&mut sent_fail_runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::Deploy(_))
		));
		let mut pub_after_sent_fail: serde_json::Value =
			serde_json::from_slice(&fs::read(&pub_path).unwrap()).unwrap();
		assert!(
			!pub_after_sent_fail["pending"].is_null(),
			"non-unsent buffer failure must preserve pending reservation"
		);

		pub_after_sent_fail["pending"]["environment"] = json!("other_env");
		fs::write(&pub_path, serde_json::to_vec(&pub_after_sent_fail).unwrap()).unwrap();
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					project: proj.clone(),
					env: Some("mainnet".to_owned()),
					bundle: Some(b2.dir.clone()),
					cluster: Some(handoff_url.clone()),
					authority: None,
					payer: None,
					program_keypair: None,
					upgrade_only: true,
					buffer: None,
					priority_fee: 0,
					export_encoding: ExportEncoding::Base64,
					yes: true,
					allow_mainnet: false,
					record_publication: false,
					remote_command: None,
				},
				&mut runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::Migration { .. })
		));
		let handoff_cluster = Cluster::from_rpc_target(&handoff_url).unwrap();
		let handoff_target = publication_target_identity(&handoff_cluster);
		let mut m_handoff = ReleaseBundle::load_and_verify(&b_retry.dir)
			.unwrap()
			.manifest;
		m_handoff.metadata_target = Some(format!(
			"{}|{}",
			handoff_target.cluster, handoff_target.rpc_key
		));
		write_release_manifest(&b_retry.dir, &m_handoff).unwrap();
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					project: proj.clone(),
					env: Some("direct_retry".to_owned()),
					bundle: Some(b_retry.dir.clone()),
					cluster: Some(handoff_url.clone()),
					authority: None,
					payer: None,
					program_keypair: None,
					upgrade_only: true,
					buffer: None,
					priority_fee: 0,
					export_encoding: ExportEncoding::Base64,
					yes: true,
					allow_mainnet: false,
					record_publication: false,
					remote_command: None,
				},
				&mut runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::Migration { .. })
		));
		let _ = fs::remove_file(&pub_path);

		// 7) Checkout program ID drift rejected by rehearse, buffer ship, and direct ship!
		let other_pid = Address::new_from_array([0x99; 32]).to_string();
		fs::write(
			proj.join("src/lib.rs"),
			format!("use pina::*;\ndeclare_id!(\"{other_pid}\");\n"),
		)
		.unwrap();
		let mut progress = Vec::new();
		assert!(matches!(
			rehearse_release(
				&ReleaseRehearseOptions {
					project: proj.clone(),
					env: Some("mainnet".to_owned()),
					bundle: Some(b2.dir.clone()),
					cluster: Some("devnet".to_owned()),
					limit: 1,
					signatures: Vec::new(),
				},
				&mut progress,
			),
			Err(ReleaseError::InvalidBundle { .. })
		));
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					project: proj.clone(),
					env: Some("mainnet".to_owned()),
					bundle: Some(b2.dir),
					cluster: Some(handoff_url.clone()),
					authority: None,
					payer: None,
					program_keypair: None,
					upgrade_only: true,
					buffer: None,
					priority_fee: 0,
					export_encoding: ExportEncoding::Base64,
					yes: true,
					allow_mainnet: true,
					record_publication: false,
					remote_command: None,
				},
				&mut runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::InvalidBundle { .. })
		));
		let mut m_direct = ReleaseBundle::load_and_verify(&b_retry.dir)
			.unwrap()
			.manifest;
		m_direct.deployed = false;
		write_release_manifest(&b_retry.dir, &m_direct).unwrap();
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					project: proj,
					env: Some("direct_retry".to_owned()),
					bundle: Some(b_retry.dir),
					cluster: Some(handoff_url),
					authority: None,
					payer: None,
					program_keypair: None,
					upgrade_only: true,
					buffer: None,
					priority_fee: 0,
					export_encoding: ExportEncoding::Base64,
					yes: true,
					allow_mainnet: false,
					record_publication: false,
					remote_command: None,
				},
				&mut runner,
				&mut AutoConfirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::InvalidBundle { .. })
		));
		handoff_srv.join().unwrap();
	}

	#[test]
	fn release_security_review_regressions() {
		let temp = tempfile::tempdir().unwrap();
		let (auth_kp, auth_addr) = write_keypair(temp.path(), "auth.json", [0x81; 32]);
		let (payer_kp, payer_addr) = write_keypair(temp.path(), "payer.json", [0x82; 32]);
		let proj = make_release_project(
			temp.path(),
			&auth_kp.display().to_string(),
			&payer_kp.display().to_string(),
		);
		let elf = sample_sbf_elf(0x83);
		let (elf_path, record_path, _) = write_build_record_v2(temp.path(), &elf);
		let program_addr = Address::from_str(TEST_PROGRAM_ID).unwrap();

		// 1) prepare_release rejects non-ELF text files, and load_and_verify rejects a non-ELF
		//    even when both elfFileSha256 and elfSha256 in release.json match it.
		let bad_so = temp.path().join("candidate.so");
		fs::write(&bad_so, b"not an sbf elf file").unwrap();
		assert!(matches!(
			prepare_release(&ReleasePrepareOptions {
				project: proj.clone(),
				env: Some("devnet".to_owned()),
				program: Some(bad_so),
				build_record: None,
				skip_checks: true,
				quiet_stdout: false,
			}),
			Err(ReleaseError::InvalidBundle { .. })
		));
		let valid_dev = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("devnet".to_owned()),
			program: Some(elf_path.clone()),
			build_record: None,
			skip_checks: true,
			quiet_stdout: false,
		})
		.unwrap();
		let tampered_dir = temp.path().join("non-elf-bundle");
		fs::create_dir_all(&tampered_dir).unwrap();
		for entry in fs::read_dir(&valid_dev.dir).unwrap() {
			let entry = entry.unwrap();
			fs::copy(entry.path(), tampered_dir.join(entry.file_name())).unwrap();
		}
		let non_elf = b"plain-text-not-elf";
		let non_elf_raw_sha = sha256_hex(non_elf);
		let non_elf_exec_sha = executable_hash_bytes(non_elf);
		fs::write(
			tampered_dir.join(format!("rel_prog-{non_elf_exec_sha}.so")),
			non_elf,
		)
		.unwrap();
		let mut tampered_doc: serde_json::Value =
			serde_json::from_slice(&fs::read(tampered_dir.join(RELEASE_MANIFEST_FILE)).unwrap())
				.unwrap();
		tampered_doc["elfSha256"] = json!(non_elf_exec_sha);
		tampered_doc["elfFileSha256"] = json!(non_elf_raw_sha);
		fs::write(
			tampered_dir.join(RELEASE_MANIFEST_FILE),
			serde_json::to_vec_pretty(&tampered_doc).unwrap(),
		)
		.unwrap();
		assert!(matches!(
			ReleaseBundle::load_and_verify(&tampered_dir),
			Err(ReleaseError::BundleTampered { .. })
		));

		// 2) publication_target_identity aligns all 4 named clusters with deploy.rs and
		//    produces distinct non-secret route keys + `<RPC_URL>` handoff for custom routes.
		for (alias, exp_cluster, exp_rpc, exp_handoff) in [
			(
				"mainnet",
				"mainnet-beta",
				"https://api.mainnet.solana.com",
				"mainnet-beta",
			),
			(
				"devnet",
				"devnet",
				"https://api.devnet.solana.com",
				"devnet",
			),
			(
				"testnet",
				"testnet",
				"https://api.testnet.solana.com",
				"testnet",
			),
			("localnet", "localnet", "http://127.0.0.1:8899", "localnet"),
		] {
			let c = Cluster::from_rpc_target(alias).unwrap();
			assert_eq!(
				publication_target_identity(&c),
				PublicationTarget {
					cluster: exp_cluster.to_owned(),
					rpc_key: exp_rpc.to_owned(),
					handoff_url: exp_handoff.to_owned(),
				}
			);
		}
		let route_a_cluster =
			Cluster::from_rpc_target("https://rpc.example.com/cluster-a?api-key=secret-A").unwrap();
		let route_a_rotated =
			Cluster::from_rpc_target("https://rpc.example.com/cluster-a?api-key=secret-A-v2")
				.unwrap();
		let route_b_cluster =
			Cluster::from_rpc_target("https://rpc.example.com/cluster-b?api-key=secret-B").unwrap();
		let ta = publication_target_identity(&route_a_cluster);
		let ta_rot = publication_target_identity(&route_a_rotated);
		let tb = publication_target_identity(&route_b_cluster);
		assert_eq!(ta.cluster, "custom");
		assert_eq!(tb.cluster, "custom");
		assert_eq!(ta.handoff_url, "<RPC_URL>");
		assert_eq!(tb.handoff_url, "<RPC_URL>");
		assert_eq!(ta.rpc_key, ta_rot.rpc_key);
		assert_ne!(ta.rpc_key, tb.rpc_key);
		assert!(ta.rpc_key.starts_with("https://rpc.example.com#route:"));
		assert!(!ta.rpc_key.contains("secret-A"));
		assert!(!tb.rpc_key.contains("secret-B"));

		// Named-cluster reservation written in `deploy --env devnet --buffer-only` format
		// is promoted cleanly by `finalize_pending_publication_for_target` using `publication_target_identity`.
		let pub_path = proj.join(pina_abi::PUBLICATIONS_PATH);
		let _ = fs::remove_file(&pub_path);
		let file_digest = hex_to_32(&valid_dev.manifest.elf_file_sha256).unwrap();
		let dev_opts = PublicationOptions {
			freezes: false,
			buffer_address: None,
			environment: Some("devnet".to_owned()),
		};
		let deploy_plan_pending = crate::migrations::begin_publication_attempt_with_options(
			&proj,
			"devnet",
			"https://api.devnet.solana.com",
			TEST_PROGRAM_ID,
			&valid_dev.program_path(),
			file_digest,
			&dev_opts,
		)
		.expect("reserve deploy buffer")
		.expect("pending created");
		assert_eq!(deploy_plan_pending.pending.cluster, "devnet");
		let dev_target = publication_target_identity(&Cluster::from_rpc_target("devnet").unwrap());
		let promoted = finalize_pending_publication_for_target(
			&proj,
			&dev_target.cluster,
			&dev_target.rpc_key,
			Some("devnet"),
			TEST_PROGRAM_ID,
			&valid_dev.manifest.elf_file_sha256,
		)
		.expect("finalize deploy reservation");
		assert!(promoted.is_some());

		// 3) Same-origin cross-route finalize rejection, query-credential rotation acceptance,
		//    and custom `<RPC_URL>` buffer handoff.
		let _ = fs::remove_file(&pub_path);
		let (base_url, srv) = spawn_smart_mock_rpc(SmartMockRpcConfig {
			program_id: program_addr,
			program_authority: Some(auth_addr),
			program_elf: Some(elf.clone()),
			buffer: Some((payer_addr, Some(payer_addr), elf.clone())),
			fail_send_tx_after: None,
			with_query: false,
		});
		let route_a_url = format!("{base_url}/route-a?token=alpha");
		let route_a_rotated_url = format!("{base_url}/route-a?token=alpha-rotated");
		let route_b_url = format!("{base_url}/route-b?token=beta");
		let main_bundle = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("mainnet".to_owned()),
			program: Some(elf_path.clone()),
			build_record: Some(record_path.clone()),
			skip_checks: true,
			quiet_stdout: false,
		})
		.unwrap();
		let mut runner = FakeRunner {
			exit_code: 0,
			calls: Vec::new(),
		};
		let shipped_a = ship_release_with_config(
			&ReleaseShipOptions {
				project: proj.clone(),
				env: Some("mainnet".to_owned()),
				bundle: Some(main_bundle.dir.clone()),
				cluster: Some(route_a_url.clone()),
				authority: None,
				payer: None,
				program_keypair: None,
				upgrade_only: true,
				buffer: Some(payer_addr.to_string()),
				priority_fee: 0,
				export_encoding: ExportEncoding::Base64,
				yes: true,
				allow_mainnet: true,
				record_publication: false,
				remote_command: None,
			},
			&mut runner,
			&mut AutoConfirmer,
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.expect("ship route A");
		let squads_doc: serde_json::Value =
			serde_json::from_slice(&fs::read(shipped_a.squads_bundle_path.unwrap()).unwrap())
				.unwrap();
		let handoff_args = squads_doc["bufferAuthorityHandoff"]["args"]
			.as_array()
			.unwrap();
		assert!(handoff_args.iter().any(|v| v == "<RPC_URL>"));
		assert!(!squads_doc.to_string().contains("alpha"));
		let pub_text = fs::read_to_string(&pub_path).unwrap();
		assert!(!pub_text.contains("alpha"));

		// Route B on the same origin must NOT promote route A's pending reservation!
		assert!(matches!(
			finalize_release_with_timeout(
				&ReleaseFinalizeOptions {
					project: proj.clone(),
					env: Some("mainnet".to_owned()),
					bundle: Some(main_bundle.dir.clone()),
					cluster: Some(route_b_url),
					allow_mainnet: true,
				},
				Duration::from_secs(5),
			),
			Err(ReleaseError::Migration { .. })
		));

		// 4) finalize_release rejects Loader v2 with exit code 1 (even when hash matches),
		//    preserves exit code 2 for Upgradeable ProgramData mismatch, and promotes on match
		//    even after rotating the RPC query credential on the same route.
		srv.set_loader_v2(true);
		let v2_err = finalize_release_with_timeout(
			&ReleaseFinalizeOptions {
				project: proj.clone(),
				env: Some("mainnet".to_owned()),
				bundle: Some(main_bundle.dir.clone()),
				cluster: Some(route_a_url),
				allow_mainnet: true,
			},
			Duration::from_secs(5),
		)
		.expect_err("Loader v2 must be rejected");
		assert_eq!(v2_err.exit_code(), 1);
		assert!(matches!(v2_err, ReleaseError::Rpc { .. }));

		srv.set_loader_v2(false);
		let finalized_a = finalize_release_with_timeout(
			&ReleaseFinalizeOptions {
				project: proj.clone(),
				env: Some("mainnet".to_owned()),
				bundle: Some(main_bundle.dir.clone()),
				cluster: Some(route_a_rotated_url),
				allow_mainnet: true,
			},
			Duration::from_secs(5),
		)
		.expect("finalize route A with rotated query credential");
		assert!(finalized_a.receipt_committed);
		assert!(finalized_a.finalized);

		// 5) Loopback genesis flip between planning and approval is rejected before reserving
		//    or deploying in BOTH automatic buffer staging and direct EOA mode.
		struct FlipGenesisConfirmer<'a> {
			srv: &'a MockRpcHandle,
			new_genesis: &'a str,
		}
		impl DeploymentConfirmer for FlipGenesisConfirmer<'_> {
			fn confirm(&mut self, _prompt: &str) -> std::io::Result<bool> {
				self.srv.set_genesis_hash(self.new_genesis);
				Ok(true)
			}
		}

		let _ = fs::remove_file(&pub_path);
		let orig_pina_toml = fs::read_to_string(proj.join("pina.toml")).unwrap();
		fs::write(
			proj.join("pina.toml"),
			format!(
				"{orig_pina_toml}\n[environments.buf_auto]\ncluster = \"devnet\"\nprogram_id = \
				 \"{TEST_PROGRAM_ID}\"\nupgrade_authority = \"{}\"\npayer = \"{}\"\ndeploy_mode = \
				 \"buffer\"\nfreeze_migrations = false\nverifiable = false\npublish_idl = false\n",
				toml_path(&auth_kp),
				toml_path(&payer_kp),
			),
		)
		.unwrap();
		let buf_bundle = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("buf_auto".to_owned()),
			program: Some(elf_path.clone()),
			build_record: None,
			skip_checks: true,
			quiet_stdout: false,
		})
		.unwrap();
		let mut flip_runner = FakeRunner {
			exit_code: 0,
			calls: Vec::new(),
		};
		// Start with devnet genesis on loopback so approve_deployment prompts `confirm()`,
		// then flip genesis to mainnet during confirmation!
		srv.set_genesis_hash("EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG");
		let mut flip_confirmer = FlipGenesisConfirmer {
			srv: &srv,
			new_genesis: "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
		};
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					project: proj.clone(),
					env: Some("buf_auto".to_owned()),
					bundle: Some(buf_bundle.dir.clone()),
					cluster: Some(base_url.clone()),
					authority: None,
					payer: None,
					program_keypair: None,
					upgrade_only: true,
					buffer: None,
					priority_fee: 0,
					export_encoding: ExportEncoding::Base64,
					yes: false,
					allow_mainnet: false,
					record_publication: false,
					remote_command: None,
				},
				&mut flip_runner,
				&mut flip_confirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::Deploy(_))
		));
		assert!(flip_runner.calls.is_empty());

		// Direct mode loopback genesis flip is also rejected before execution.
		srv.set_genesis_hash("EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG");
		let mut flip_confirmer_direct = FlipGenesisConfirmer {
			srv: &srv,
			new_genesis: "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
		};
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					project: proj.clone(),
					env: Some("devnet".to_owned()),
					bundle: Some(valid_dev.dir.clone()),
					cluster: Some(base_url.clone()),
					authority: None,
					payer: None,
					program_keypair: None,
					upgrade_only: true,
					buffer: None,
					priority_fee: 0,
					export_encoding: ExportEncoding::Base64,
					yes: false,
					allow_mainnet: false,
					record_publication: true,
					remote_command: None,
				},
				&mut flip_runner,
				&mut flip_confirmer_direct,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::Deploy(_))
		));
		assert!(flip_runner.calls.is_empty());

		// 6) Migration manifest mutated during confirmation is rejected under ledger lock
		//    before any deployment command runs.
		srv.set_genesis_hash("EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG");
		struct MutateManifestConfirmer {
			manifest_path: PathBuf,
		}
		impl DeploymentConfirmer for MutateManifestConfirmer {
			fn confirm(&mut self, _prompt: &str) -> std::io::Result<bool> {
				let mut raw = fs::read_to_string(&self.manifest_path)?;
				raw.push('\n');
				fs::write(&self.manifest_path, raw)?;
				Ok(true)
			}
		}
		let mig_manifest_path = proj.join(MANIFEST_PATH);
		let saved_mig = fs::read(&mig_manifest_path).unwrap();
		let mut mutate_confirmer = MutateManifestConfirmer {
			manifest_path: mig_manifest_path.clone(),
		};
		assert!(matches!(
			ship_release_with_config(
				&ReleaseShipOptions {
					project: proj.clone(),
					env: Some("devnet".to_owned()),
					bundle: Some(valid_dev.dir.clone()),
					cluster: Some(base_url.clone()),
					authority: None,
					payer: None,
					program_keypair: None,
					upgrade_only: true,
					buffer: None,
					priority_fee: 0,
					export_encoding: ExportEncoding::Base64,
					yes: false,
					allow_mainnet: false,
					record_publication: true,
					remote_command: None,
				},
				&mut flip_runner,
				&mut mutate_confirmer,
				Duration::from_secs(5),
				1,
				Duration::ZERO,
			),
			Err(ReleaseError::Migration { .. })
		));
		assert!(flip_runner.calls.is_empty());
		fs::write(&mig_manifest_path, &saved_mig).unwrap();
		srv.set_genesis_hash("11111111111111111111111111111111");

		// 7) finalize_release refuses to mark a Direct release finalized when publish_idl is incomplete.
		fs::write(
			proj.join("pina.toml"),
			format!(
				"{orig_pina_toml}\n[environments.direct_idl]\ncluster = \"devnet\"\nprogram_id = \
				 \"{TEST_PROGRAM_ID}\"\nupgrade_authority = \"{}\"\npayer = \"{}\"\ndeploy_mode = \
				 \"direct\"\nfreeze_migrations = false\nverifiable = false\npublish_idl = true\n",
				toml_path(&auth_kp),
				toml_path(&payer_kp),
			),
		)
		.unwrap();
		let direct_idl_bundle = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("direct_idl".to_owned()),
			program: Some(elf_path),
			build_record: None,
			skip_checks: true,
			quiet_stdout: false,
		})
		.unwrap();
		assert!(matches!(
			finalize_release_with_timeout(
				&ReleaseFinalizeOptions {
					project: proj.clone(),
					env: Some("direct_idl".to_owned()),
					bundle: Some(direct_idl_bundle.dir.clone()),
					cluster: Some(base_url.clone()),
					allow_mainnet: false,
				},
				Duration::from_secs(5),
			),
			Err(ReleaseError::PreflightFailed { .. })
		));
		let reloaded = ReleaseBundle::load_and_verify(&direct_idl_bundle.dir).unwrap();
		assert!(reloaded.manifest.deployed);
		assert!(!reloaded.manifest.finalized);

		// A Direct release with no required IDL/verify metadata finalizes cleanly.
		let dev_fin = finalize_release_with_timeout(
			&ReleaseFinalizeOptions {
				project: proj.clone(),
				env: Some("devnet".to_owned()),
				bundle: Some(valid_dev.dir.clone()),
				cluster: Some(base_url.clone()),
				allow_mainnet: false,
			},
			Duration::from_secs(5),
		)
		.expect("finalize direct devnet with no metadata requirements");
		assert!(dev_fin.finalized);
		let saved_target = ReleaseBundle::load_and_verify(&valid_dev.dir)
			.unwrap()
			.manifest
			.metadata_target
			.clone();
		assert!(saved_target.is_some());

		// Finalizing the same bundle against a DIFFERENT target route must fail closed
		// without overwriting `metadata_target` or reusing target A's completion!
		let other_target_url = format!("{base_url}/other-target");
		assert!(matches!(
			finalize_release_with_timeout(
				&ReleaseFinalizeOptions {
					project: proj.clone(),
					env: Some("devnet".to_owned()),
					bundle: Some(valid_dev.dir.clone()),
					cluster: Some(other_target_url),
					allow_mainnet: false,
				},
				Duration::from_secs(5),
			),
			Err(ReleaseError::InvalidBundle { .. })
		));
		assert_eq!(
			ReleaseBundle::load_and_verify(&valid_dev.dir)
				.unwrap()
				.manifest
				.metadata_target,
			saved_target
		);

		// If `publish_idl` is enabled after direct finalization, re-running finalize on the
		// same target fails with PreflightFailed AND clears `finalized` back to `false`!
		fs::write(
			proj.join("pina.toml"),
			orig_pina_toml.replacen("publish_idl = false", "publish_idl = true", 1),
		)
		.unwrap();
		assert!(matches!(
			finalize_release_with_timeout(
				&ReleaseFinalizeOptions {
					project: proj,
					env: Some("devnet".to_owned()),
					bundle: Some(valid_dev.dir.clone()),
					cluster: Some(base_url),
					allow_mainnet: false,
				},
				Duration::from_secs(5),
			),
			Err(ReleaseError::PreflightFailed { .. })
		));
		assert!(
			!ReleaseBundle::load_and_verify(&valid_dev.dir)
				.unwrap()
				.manifest
				.finalized
		);
		srv.join().unwrap();
	}

	#[test]
	fn prepare_release_rejects_stack_frame_overflow_unless_skip_checks() {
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

		let temp = tempfile::TempDir::new().unwrap();
		let proj = make_release_project(temp.path(), TEST_PROGRAM_ID, TEST_PROGRAM_ID);
		// Disable migration check so only our stack-frame preflight triggers.
		let mut pina_toml = fs::read_to_string(proj.join("pina.toml")).unwrap();
		pina_toml = pina_toml.replacen(
			"[release]\n",
			"[release]\nrequire_migrations_check = false\nrequire_locks = false\n",
			1,
		);
		fs::write(proj.join("pina.toml"), pina_toml).unwrap();

		let mut obj = Object::new(BinaryFormat::Elf, Architecture::Sbf, Endianness::Little);
		let section = obj.add_section(Vec::new(), b".text".to_vec(), SectionKind::Text);
		let off: i16 = -5184;
		let text = vec![
			0x7b,
			0x1a,
			off.to_le_bytes()[0],
			off.to_le_bytes()[1],
			0,
			0,
			0,
			0,
			0x95,
			0x00,
			0x00,
			0x00,
			0,
			0,
			0,
			0,
		];
		obj.set_section_data(section, text, 8);
		obj.add_symbol(Symbol {
			name: b"entrypoint".to_vec(),
			value: 0,
			size: 16,
			kind: SymbolKind::Text,
			scope: SymbolScope::Dynamic,
			weak: false,
			section: SymbolSection::Section(section),
			flags: SymbolFlags::None,
		});
		let program_so = temp.path().join("overflow.so");
		fs::write(&program_so, obj.write().unwrap()).unwrap();

		let err = prepare_release(&ReleasePrepareOptions {
			project: proj.clone(),
			env: Some("devnet".to_owned()),
			program: Some(program_so.clone()),
			build_record: None,
			skip_checks: false,
			quiet_stdout: false,
		})
		.expect_err("overflowing ELF must fail release prepare preflight");
		assert!(
			matches!(err, ReleaseError::PreflightFailed { ref reason } if reason.contains("5184 bytes")),
			"unexpected error: {err:?}"
		);

		let ok = prepare_release(&ReleasePrepareOptions {
			project: proj,
			env: Some("devnet".to_owned()),
			program: Some(program_so),
			build_record: None,
			skip_checks: true,
			quiet_stdout: false,
		});
		assert!(
			ok.is_ok(),
			"skip_checks should bypass stack preflight: {ok:?}"
		);
	}
}
