//! End-to-end Multidimensional Trust Verdict engine for deployed Solana
//! programs and pre-deploy buffers (`pina verify program`).
//!
//! Evaluates six orthogonal security dimensions independently and emits a
//! strictly `SemVer`-versioned [`TrustVerdict`] matching
//! `verdict.v1.schema.json` alongside Pina-free reproduction steps
//! (`requiresPina: false`) and optional Ed25519 DSSE-signed SLSA v1.0
//! Verification Summary Attestations (VSAs).

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs;
use std::io::Read as _;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::str::FromStr;
use std::time::Duration;
use std::time::Instant;

use base64::Engine as _;
use ed25519_dalek::Signer as _;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use solana_address::Address;

use crate::project::Project;
use crate::project::sanitize_git_environment;
use crate::rehearse::rpc::JsonRpc;
use crate::solana_loader::DeployedProgramBinary;
use crate::solana_loader::fetch_deployed_program;
use crate::verifiable::VerifiedBuildRecord;
use crate::verifiable::read_record;
use crate::verification::Cluster;
use crate::verification::RepositoryUrl;
use crate::verification::VerifyError;
use crate::verification::read_signing_keypair;
use crate::verification::write_export;
use crate::verify_anchor::OnChainVerifyWitness;
use crate::verify_anchor::OtterVerifyParams;
use crate::verify_anchor::ParsedPmpWitness;
use crate::verify_anchor::derive_otter_verify_pda;
use crate::verify_anchor::fetch_otter_verify_pda_with_client;
use crate::verify_anchor::fetch_pmp_witness_with_client;
use crate::verify_builder::BuildRecordInputs;
use crate::verify_builder::BuildRecordSource;
use crate::verify_builder::IN_TOTO_STATEMENT_TYPE;
use crate::verify_builder::InTotoDigest;
use crate::verify_builder::InTotoSubject;
use crate::verify_builder::NativeVerifyBuildOptions;
use crate::verify_builder::build_native;
use crate::verify_builder::build_reproduce_instructions;
use crate::verify_schema::AuthorityDimension;
use crate::verify_schema::AuthorityStatus;
use crate::verify_schema::BuildSurfaceDimension;
use crate::verify_schema::BuildSurfaceStatus;
use crate::verify_schema::BytecodeDimension;
use crate::verify_schema::BytecodeStatus;
use crate::verify_schema::IndependentReproduction;
use crate::verify_schema::ProvenanceDimension;
use crate::verify_schema::ProvenanceSource;
use crate::verify_schema::ProvenanceStatus;
use crate::verify_schema::ReproducibilityDimension;
use crate::verify_schema::ReproducibilityStatus;
use crate::verify_schema::ToolchainDimension;
use crate::verify_schema::ToolchainStatus;
use crate::verify_schema::TrustVerdict;
use crate::verify_schema::VERDICT_SCHEMA_URI;
use crate::verify_schema::VERDICT_SCHEMA_VERSION;
use crate::verify_schema::VerdictDimensions;
use crate::verify_schema::VerdictMode;
use crate::verify_schema::VerdictOverall;
use crate::verify_schema::VerdictTarget;
use crate::verify_schema::VerifySchemaError;
use crate::verify_schema::VerifySchemaKind;
use crate::verify_schema::WitnessEntry;
use crate::verify_schema::validate_json_schema_header;
use crate::verify_toolchains::DEFAULT_DRIVER_VERSION;
use crate::verify_toolchains::DEFAULT_PLATFORM_TOOLS_VERSION;
use crate::verify_toolchains::DEFAULT_SBPF_ARCH;
use crate::verify_toolchains::ResolvedToolchain;
use crate::verify_toolchains::ToolchainCatalog;
use crate::verify_toolchains::ToolchainCatalogError;
use crate::verify_toolchains::VerifyDriver;
use crate::verify_toolchains::load_toolchain_catalog;

/// SLSA v1.0 Verification Summary Attestation predicate type URI.
pub const SLSA_VSA_PREDICATE_TYPE: &str = "https://slsa.dev/verification_summary/v1";

/// Standard DSSE payload MIME type for in-toto v1 Statements.
pub const DSSE_IN_TOTO_PAYLOAD_TYPE: &str = "application/vnd.in-toto+json";

/// Verifier identifier stamped in emitted SLSA Verification Summary Attestations.
pub const PINA_VERIFIER_ID: &str = concat!(
	"https://pina.rs/verifiers/pina-cli@",
	env!("CARGO_PKG_VERSION")
);

const RPC_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_ATTESTATION_BYTES: u64 = 4_194_304;

/// Options controlling [`verify_program`].
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifyProgramOptions {
	/// Base58 address of the deployed program or pre-deploy buffer.
	pub target: String,
	/// Whether `target` is an Upgradeable BPF Loader v3 buffer account.
	pub is_buffer: bool,
	/// Target Solana cluster (`mainnet`, `devnet`, `testnet`, `localnet`, or RPC origin).
	pub cluster: Cluster,
	/// Verification execution mode (`auto`, `rebuild`, `attestation`, or `inspect`).
	pub mode: VerdictMode,
	/// Optional third-party witness authorities whose non-canonical PMP PDAs should be queried.
	pub witnesses: Vec<String>,
	/// Optional external build-record (`build-record.v2` or v1) JSON attestation file.
	pub attestation: Option<PathBuf>,
	/// Optional custom `toolchain-catalog` JSON file for Day-0 toolchain recognition.
	pub toolchain_catalog: Option<PathBuf>,
	/// Optional explicit container runtime binary (`docker` or `podman`) for hermetic rebuilds.
	pub container_runtime: Option<OsString>,
	/// Always synthesize and build the deterministic builder image locally instead of pulling.
	pub local_builder: bool,
	/// Optional path to emit an SLSA v1.0 Verification Summary Attestation (VSA).
	pub emit_vsa: Option<PathBuf>,
	/// Optional Solana Ed25519 keypair file used to sign the emitted VSA in a DSSE envelope.
	pub sign_vsa: Option<PathBuf>,
}

impl VerifyProgramOptions {
	/// Create program verification options with default settings (`mode = Auto`).
	#[must_use]
	pub fn new(target: String, is_buffer: bool, cluster: Cluster) -> Self {
		Self {
			target,
			is_buffer,
			cluster,
			mode: VerdictMode::Auto,
			witnesses: Vec::new(),
			attestation: None,
			toolchain_catalog: None,
			container_runtime: None,
			local_builder: false,
			emit_vsa: None,
			sign_vsa: None,
		}
	}
}

/// Errors produced during `pina verify program` execution.
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum VerifyProgramError {
	#[error("invalid Solana address `{value}`: {reason}")]
	InvalidAddress { value: String, reason: String },

	#[error(
		"unsupported verification mode `{value}`; expected `auto`, `rebuild`, `attestation`, or `inspect`"
	)]
	UnsupportedMode { value: String },

	#[error("RPC/loader error inspecting `{target}`: {detail}")]
	Loader { target: String, detail: String },

	#[error("failed to read attestation file `{path}`: {source}")]
	ReadAttestation {
		path: PathBuf,
		source: std::io::Error,
	},

	#[error("attestation file `{path}` exceeds the 4 MiB safety limit")]
	AttestationTooLarge { path: PathBuf },

	#[error("invalid attestation file `{path}`: {detail}")]
	InvalidAttestation { path: PathBuf, detail: String },

	#[error(transparent)]
	Schema(#[from] VerifySchemaError),

	#[error(transparent)]
	Toolchain(#[from] ToolchainCatalogError),

	#[error(transparent)]
	Verify(#[from] VerifyError),

	#[error(
		"rebuild mode requires source provenance with a public HTTPS `repository` and full \
		 40-character Git `revision`, but none was found on-chain or via `--attestation`"
	)]
	MissingRebuildProvenance,

	#[error("hermetic source rebuild failed during `{step}`: {detail}")]
	RebuildFailed { step: &'static str, detail: String },
}

/// Parse a CLI verification mode string (`auto`, `rebuild`, `attestation`, `inspect`).
///
/// # Errors
///
/// Returns [`VerifyProgramError::UnsupportedMode`] for any other token.
pub fn parse_verdict_mode(value: &str) -> Result<VerdictMode, VerifyProgramError> {
	match value {
		"auto" => Ok(VerdictMode::Auto),
		"rebuild" => Ok(VerdictMode::Rebuild),
		"attestation" => Ok(VerdictMode::Attestation),
		"inspect" => Ok(VerdictMode::Inspect),
		_ => {
			Err(VerifyProgramError::UnsupportedMode {
				value: value.to_owned(),
			})
		}
	}
}

/// Map a [`TrustVerdict`] to Pina's documented CLI exit code contract:
///
/// - `0`: `verified`, `partially_verified`, or `inspect` mode without mismatch
/// - `2`: bytecode mismatch (`VerdictOverall::Mismatch`)
/// - `3`: `unverified` in non-inspect modes
/// - `1`: `VerdictOverall::Error`
#[must_use]
pub const fn verdict_exit_code(verdict: &TrustVerdict) -> i32 {
	match verdict.overall {
		VerdictOverall::Verified | VerdictOverall::PartiallyVerified => 0,
		VerdictOverall::Mismatch => 2,
		VerdictOverall::Unverified => {
			if matches!(verdict.mode, VerdictMode::Inspect) {
				0
			} else {
				3
			}
		}
		VerdictOverall::Error => 1,
	}
}

/// Inputs extracted from on-chain or external provenance needed to rebuild a
/// program deterministically from source.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RebuildSpec {
	pub repository: String,
	pub revision: String,
	pub workspace_path: String,
	pub program_path: String,
	pub library_name: String,
	pub features: Vec<String>,
	pub default_features: bool,
	pub compact: bool,
	pub driver: Option<String>,
	pub agave_version: Option<String>,
	pub platform_tools_version: Option<String>,
	pub sbpf_arch: Option<String>,
	pub builder_image: Option<String>,
}

/// Outcome returned by a hermetic source rebuild.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RebuildOutcome {
	pub executable_sha256: String,
	pub build_surface: Option<BuildSurfaceDimension>,
	pub container_runtime: Option<String>,
	pub hermetic_network_isolated: bool,
	pub duration_ms: u64,
}

pub(crate) trait RebuildExecutor {
	fn rebuild(
		&self,
		spec: &RebuildSpec,
		options: &VerifyProgramOptions,
	) -> Result<RebuildOutcome, VerifyProgramError>;
}

struct NativeRebuildExecutor;

impl RebuildExecutor for NativeRebuildExecutor {
	fn rebuild(
		&self,
		spec: &RebuildSpec,
		options: &VerifyProgramOptions,
	) -> Result<RebuildOutcome, VerifyProgramError> {
		execute_git_hermetic_rebuild("git", spec, options)
	}
}

fn rebuild_io_error(step: &'static str, source: &std::io::Error) -> VerifyProgramError {
	VerifyProgramError::RebuildFailed {
		step,
		detail: source.to_string(),
	}
}

fn verify_checked_out_revision(observed: &str, expected: &str) -> Result<(), VerifyProgramError> {
	if observed != expected {
		return Err(VerifyProgramError::RebuildFailed {
			step: "git-rev-parse",
			detail: format!(
				"checked-out revision `{observed}` does not match expected `{expected}`"
			),
		});
	}
	Ok(())
}

fn is_safe_relative_repo_path(path: &str) -> bool {
	!path.is_empty()
		&& !path.contains('\\')
		&& Path::new(path).components().all(|component| {
			matches!(
				component,
				std::path::Component::CurDir | std::path::Component::Normal(_)
			)
		})
}

fn is_safe_library_name(name: &str) -> bool {
	!name.is_empty()
		&& name.len() <= 128
		&& name
			.bytes()
			.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn execute_git_hermetic_rebuild(
	git_bin: &str,
	spec: &RebuildSpec,
	options: &VerifyProgramOptions,
) -> Result<RebuildOutcome, VerifyProgramError> {
	if !is_safe_relative_repo_path(&spec.workspace_path)
		|| !is_safe_relative_repo_path(&spec.program_path)
	{
		return Err(VerifyProgramError::RebuildFailed {
			step: "validate-paths",
			detail: format!(
				"refusing unsafe repository path (workspace=`{}`, program=`{}`)",
				spec.workspace_path, spec.program_path
			),
		});
	}

	let started = Instant::now();
	let temp = tempfile::tempdir().map_err(|source| rebuild_io_error("tempdir", &source))?;
	let repo_dir = temp.path();

	run_git(git_bin, repo_dir, &["init", "--quiet"], "git-init")?;
	run_git(
		git_bin,
		repo_dir,
		&["remote", "add", "--", "origin", &spec.repository],
		"git-remote",
	)?;
	run_git(
		git_bin,
		repo_dir,
		&["fetch", "--depth", "1", "--", "origin", &spec.revision],
		"git-fetch",
	)?;
	run_git(
		git_bin,
		repo_dir,
		&["checkout", "--quiet", "--detach", "FETCH_HEAD"],
		"git-checkout",
	)?;

	let checked_out = run_git(git_bin, repo_dir, &["rev-parse", "HEAD"], "git-rev-parse")?;
	verify_checked_out_revision(&checked_out, &spec.revision)?;

	let program_dir = repo_dir.join(&spec.program_path);
	let project = Project::discover(&program_dir).map_err(|error| {
		VerifyProgramError::RebuildFailed {
			step: "project-discover",
			detail: error.to_string(),
		}
	})?;

	let mut build_opts = NativeVerifyBuildOptions::default();
	build_opts
		.toolchain_catalog
		.clone_from(&options.toolchain_catalog);
	build_opts.driver.clone_from(&spec.driver);
	build_opts.agave.clone_from(&spec.agave_version);
	build_opts
		.platform_tools
		.clone_from(&spec.platform_tools_version);
	build_opts.sbpf_arch.clone_from(&spec.sbpf_arch);
	build_opts.builder_image.clone_from(&spec.builder_image);
	build_opts
		.container_runtime
		.clone_from(&options.container_runtime);
	build_opts.local_builder = options.local_builder;
	build_opts.compact = spec.compact;

	let built = build_native(
		&project,
		&spec.features,
		!spec.default_features,
		&build_opts,
	)
	.map_err(|error| {
		VerifyProgramError::RebuildFailed {
			step: "native-build",
			detail: error.to_string(),
		}
	})?;

	let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
	let build_surface = built
		.record
		.build_time_audit
		.as_ref()
		.map(crate::verify_audit::BuildTimeAuditReport::to_dimension);

	Ok(RebuildOutcome {
		executable_sha256: built.record.executable_hash,
		build_surface,
		container_runtime: Some(built.record.predicate.container_runtime),
		hermetic_network_isolated: built.record.predicate.network == "none",
		duration_ms,
	})
}

fn run_git(
	git_bin: &str,
	cwd: &Path,
	args: &[&str],
	step: &'static str,
) -> Result<String, VerifyProgramError> {
	let mut command = Command::new(git_bin);
	command
		.args(args)
		.current_dir(cwd)
		.env("GIT_TERMINAL_PROMPT", "0");
	// The hermetic rebuild clones a foreign repository, but git exports the
	// invoking repository's GIT_DIR and friends to hooks and child processes.
	// Clear them so an inherited hook environment cannot redirect the clone.
	sanitize_git_environment(&mut command);
	let output = command
		.output()
		.map_err(|source| rebuild_io_error(step, &source))?;
	if !output.status.success() {
		let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
		return Err(VerifyProgramError::RebuildFailed {
			step,
			detail: stderr,
		});
	}
	Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Evaluate all six verification dimensions for a deployed Solana program or
/// pre-deploy buffer and optionally emit an SLSA v1.0 VSA.
///
/// # Errors
///
/// Returns [`VerifyProgramError`] on invalid addresses, RPC/loader errors,
/// invalid custom catalogs or attestation files, failed forced rebuilds, or
/// VSA emission errors.
pub fn verify_program(options: &VerifyProgramOptions) -> Result<TrustVerdict, VerifyProgramError> {
	verify_program_with_executor(options, RPC_TIMEOUT, &NativeRebuildExecutor)
}

#[derive(Clone, Debug)]
struct ExtractedProvenance {
	status: ProvenanceStatus,
	source: ProvenanceSource,
	pda_address: Option<String>,
	uploader: Option<String>,
	repository: Option<String>,
	revision: Option<String>,
	source_tree_sha256: Option<String>,
	cargo_lock_sha256: Option<String>,
	attested_sha256: Option<String>,
	driver: Option<String>,
	driver_version: Option<String>,
	agave_version: Option<String>,
	platform_tools_version: Option<String>,
	platform_tools_sha256: Option<String>,
	sbpf_arch: Option<String>,
	rust_version: Option<String>,
	builder_image: Option<String>,
	workspace_path: String,
	program_path: String,
	library_name: String,
	features: Vec<String>,
	default_features: bool,
	compact: bool,
	build_surface: Option<BuildSurfaceDimension>,
}

pub(crate) fn verify_program_with_executor(
	options: &VerifyProgramOptions,
	timeout: Duration,
	executor: &dyn RebuildExecutor,
) -> Result<TrustVerdict, VerifyProgramError> {
	let target_addr = parse_address(&options.target)?;
	let mut witness_addrs = Vec::with_capacity(options.witnesses.len());
	for raw in &options.witnesses {
		witness_addrs.push(parse_address(raw)?);
	}

	let catalog = load_toolchain_catalog(options.toolchain_catalog.as_deref())?;
	let external_attestation = match options.attestation.as_deref() {
		Some(path) => Some(read_attestation_file(path)?),
		None => None,
	};

	let client = JsonRpc::new(
		options.cluster.rpc(),
		timeout,
		options.cluster.is_loopback(),
	);
	let deployed =
		fetch_deployed_program(&client, &target_addr, options.is_buffer).map_err(|error| {
			VerifyProgramError::Loader {
				target: options.target.clone(),
				detail: error.to_string(),
			}
		})?;

	let mut diagnostics: Vec<String> = Vec::new();
	let canonical_pmp = match fetch_pmp_witness_with_client(&client, &target_addr, None) {
		Ok(found) => found,
		Err(error) => {
			diagnostics.push(format!(
				"canonical Program Metadata witness could not be parsed: {error}"
			));
			None
		}
	};

	let mut witness_entries: Vec<WitnessEntry> = Vec::new();
	let mut first_valid_witness: Option<ParsedPmpWitness> = None;
	for auth_addr in &witness_addrs {
		match fetch_pmp_witness_with_client(&client, &target_addr, Some(auth_addr)) {
			Ok(Some(parsed)) => {
				witness_entries.push(WitnessEntry {
					authority: auth_addr.to_string(),
					pda_address: parsed.pda.to_string(),
					executable_sha256: parsed.witness.executable_sha256.clone(),
					matches_on_chain: parsed.witness.executable_sha256 == deployed.executable_hash,
				});
				first_valid_witness.get_or_insert(parsed);
			}
			Ok(None) => {
				diagnostics.push(format!(
					"no Program Metadata witness found for authority `{auth_addr}`"
				));
			}
			Err(error) => {
				diagnostics.push(format!(
					"Program Metadata witness for authority `{auth_addr}` could not be parsed: {error}"
				));
			}
		}
	}

	let primary = if let Some(bundle) = external_attestation {
		if let Some(parsed) = canonical_pmp {
			if bundle.attested_sha256.as_deref() == Some(parsed.witness.executable_sha256.as_str())
			{
				diagnostics.push(format!(
					"using explicit --attestation alongside matching on-chain canonical Program \
					 Metadata witness ({})",
					parsed.pda
				));
			} else {
				diagnostics.push(format!(
					"explicit --attestation overrides on-chain canonical Program Metadata witness \
					 ({}) with a different executable hash",
					parsed.pda
				));
			}
		}
		Some(bundle)
	} else if let Some(parsed) = canonical_pmp {
		Some(provenance_from_pmp(&parsed, true))
	} else if let Some(parsed) = first_valid_witness {
		Some(provenance_from_pmp(&parsed, false))
	} else {
		let fallback_auth = deployed
			.upgrade_authority
			.or_else(|| witness_addrs.first().copied());
		if let Some(auth) = fallback_auth {
			match fetch_otter_verify_pda_with_client(&client, &target_addr, &auth) {
				Ok(Some(params)) => Some(provenance_from_otter(&target_addr, &auth, &params)),
				Ok(None) => None,
				Err(error) => {
					diagnostics.push(format!(
						"legacy otter-verify PDA for `{auth}` could not be parsed: {error}"
					));
					None
				}
			}
		} else {
			None
		}
	};

	let authority = build_authority_dimension(&deployed);
	let toolchain = build_toolchain_dimension(primary.as_ref(), &catalog);
	let mut build_surface = primary
		.as_ref()
		.and_then(|p| p.build_surface.clone())
		.unwrap_or_else(unavailable_build_surface);

	let attested_sha256 = primary.as_ref().and_then(|p| p.attested_sha256.clone());
	let rebuild_spec = primary.as_ref().and_then(rebuild_spec_from_provenance);

	let mut rebuilt_sha256: Option<String> = None;
	let mut container_runtime: Option<String> = None;
	let mut hermetic_network_isolated = false;
	let mut rebuild_duration_ms: Option<u64> = None;

	let should_rebuild = match options.mode {
		VerdictMode::Rebuild => true,
		VerdictMode::Auto => rebuild_spec.is_some(),
		VerdictMode::Attestation | VerdictMode::Inspect => false,
	};

	if should_rebuild {
		let Some(spec) = rebuild_spec.as_ref() else {
			return Err(VerifyProgramError::MissingRebuildProvenance);
		};
		match executor.rebuild(spec, options) {
			Ok(outcome) => {
				rebuilt_sha256 = Some(outcome.executable_sha256);
				container_runtime = outcome.container_runtime;
				hermetic_network_isolated = outcome.hermetic_network_isolated;
				rebuild_duration_ms = Some(outcome.duration_ms);
				if let Some(surface) = outcome.build_surface {
					build_surface = surface;
				}
			}
			Err(error) if matches!(options.mode, VerdictMode::Auto) => {
				diagnostics.push(format!(
					"automatic hermetic rebuild was skipped ({error}); falling back to attestation \
					 evaluation"
				));
			}
			Err(error) => return Err(error),
		}
	}

	let (bytecode_status, reproducibility_status) = classify_bytecode_and_repro(
		&deployed.executable_hash,
		rebuilt_sha256.as_deref(),
		attested_sha256.as_deref(),
	);

	let overall = match (bytecode_status, reproducibility_status) {
		(BytecodeStatus::Mismatch, _) => VerdictOverall::Mismatch,
		(BytecodeStatus::Match, ReproducibilityStatus::RebuiltBitExact) => VerdictOverall::Verified,
		(BytecodeStatus::Match, _) => VerdictOverall::PartiallyVerified,
		(BytecodeStatus::Unverified, _) => VerdictOverall::Unverified,
	};

	if matches!(authority.status, AuthorityStatus::Upgradeable) {
		diagnostics.push(
			"program remains upgradeable; on-chain bytecode can be replaced by the upgrade \
			 authority at any time"
				.to_owned(),
		);
		if let Some(pq_warning) = post_quantum_authority_diagnostic(deployed.upgrade_authority) {
			diagnostics.push(pq_warning);
		}
	}
	if matches!(overall, VerdictOverall::Unverified) {
		diagnostics.push(
			"no verifiable bytecode digest matched this deployment; anchor provenance with `pina \
			 verify record` or pass `--attestation`"
				.to_owned(),
		);
	}

	let provenance = match primary.as_ref() {
		Some(p) => {
			ProvenanceDimension {
				status: p.status,
				source: p.source,
				pda_address: p.pda_address.clone(),
				uploader: p.uploader.clone(),
				repository: p.repository.clone(),
				revision: p.revision.clone(),
				source_tree_sha256: p.source_tree_sha256.clone(),
				cargo_lock_sha256: p.cargo_lock_sha256.clone(),
				witness_count: witness_entries.len(),
				witnesses: witness_entries,
			}
		}
		None => {
			ProvenanceDimension {
				status: ProvenanceStatus::None,
				source: ProvenanceSource::None,
				pda_address: None,
				uploader: None,
				repository: None,
				revision: None,
				source_tree_sha256: None,
				cargo_lock_sha256: None,
				witness_count: witness_entries.len(),
				witnesses: witness_entries,
			}
		}
	};

	let target_address = target_addr.to_string();
	let independent_reproduction = build_independent_reproduction(
		&target_address,
		options.cluster.display_name(),
		&deployed.executable_hash,
		primary.as_ref(),
		&toolchain,
	);

	let verdict = TrustVerdict {
		schema: VERDICT_SCHEMA_URI.to_owned(),
		schema_version: VERDICT_SCHEMA_VERSION.to_owned(),
		overall,
		mode: options.mode,
		cluster: options.cluster.display_name().to_owned(),
		target: VerdictTarget {
			address: target_address,
			is_buffer: options.is_buffer,
			loader: deployed.loader.as_str().to_owned(),
			programdata_address: deployed.programdata_address.map(|a| a.to_string()),
			deployed_slot: deployed.deployed_slot,
		},
		dimensions: VerdictDimensions {
			bytecode: BytecodeDimension {
				status: bytecode_status,
				on_chain_sha256: deployed.executable_hash,
				rebuilt_sha256,
				attested_sha256,
				size_bytes: deployed.elf.size_bytes,
				trimmed_size_bytes: deployed.elf.trimmed_size_bytes,
				sbpf_version: deployed.elf.sbpf_version,
			},
			authority,
			provenance,
			toolchain,
			build_surface,
			reproducibility: ReproducibilityDimension {
				status: reproducibility_status,
				hermetic_network_isolated,
				container_runtime,
				rebuild_duration_ms,
			},
		},
		independent_reproduction,
		diagnostics,
	};

	if let Some(vsa_path) = options.emit_vsa.as_deref() {
		emit_vsa_file(&verdict, vsa_path, options.sign_vsa.as_deref())?;
	}

	Ok(verdict)
}

fn parse_address(raw: &str) -> Result<Address, VerifyProgramError> {
	Address::from_str(raw).map_err(|error| {
		VerifyProgramError::InvalidAddress {
			value: raw.to_owned(),
			reason: error.to_string(),
		}
	})
}

fn build_authority_dimension(deployed: &DeployedProgramBinary) -> AuthorityDimension {
	AuthorityDimension {
		status: if deployed.mutable {
			AuthorityStatus::Upgradeable
		} else {
			AuthorityStatus::Immutable
		},
		mutable: deployed.mutable,
		upgrade_authority: deployed.upgrade_authority.map(|a| a.to_string()),
	}
}

/// Emit a post-quantum advisory when an upgradeable program is controlled by
/// an on-curve Ed25519 keypair rather than an off-curve PDA authority.
fn post_quantum_authority_diagnostic(authority: Option<Address>) -> Option<String> {
	let auth = authority?;
	if !auth.is_on_curve() {
		return None;
	}

	Some(format!(
		"upgrade authority `{auth}` is an on-curve Ed25519 key; for post-quantum resilience, \
		 migrate to an off-curve PDA multisig/governance authority or revoke upgradeability \
		 (`--final`), and avoid seedless/MPC Ed25519 custody because Ed25519-PoKoS recovery \
		 requires RFC 8032 seed-derived keys"
	))
}

fn unavailable_build_surface() -> BuildSurfaceDimension {
	BuildSurfaceDimension {
		status: BuildSurfaceStatus::Unavailable,
		build_script_count: 0,
		proc_macro_count: 0,
		non_registry_dependency_count: 0,
		patch_count: 0,
		summary: None,
	}
}

fn provenance_from_pmp(parsed: &ParsedPmpWitness, canonical: bool) -> ExtractedProvenance {
	let w: &OnChainVerifyWitness = &parsed.witness;
	ExtractedProvenance {
		status: if canonical {
			ProvenanceStatus::CanonicalOnchain
		} else {
			ProvenanceStatus::WitnessOnchain
		},
		source: if canonical {
			ProvenanceSource::PmpCanonical
		} else {
			ProvenanceSource::PmpWitness
		},
		pda_address: Some(parsed.pda.to_string()),
		uploader: parsed.authority.map(|a| a.to_string()),
		repository: Some(w.repository.clone()),
		revision: Some(w.revision.clone()),
		source_tree_sha256: w.source_tree_sha256.clone(),
		cargo_lock_sha256: Some(w.cargo_lock_sha256.clone()),
		attested_sha256: Some(w.executable_sha256.clone()),
		driver: Some(w.driver.clone()),
		driver_version: w.driver_version.clone(),
		agave_version: w.agave_version.clone(),
		platform_tools_version: w.platform_tools_version.clone(),
		platform_tools_sha256: w.platform_tools_sha256.clone(),
		sbpf_arch: Some(w.sbpf_arch.clone()),
		rust_version: None,
		builder_image: w.builder_image.clone(),
		workspace_path: w.workspace_path.clone(),
		program_path: w.program_path.clone(),
		library_name: w.library_name.clone(),
		features: w.features.clone(),
		default_features: w.default_features,
		compact: w.compact,
		build_surface: None,
	}
}

fn provenance_from_otter(
	program_id: &Address,
	authority: &Address,
	params: &OtterVerifyParams,
) -> ExtractedProvenance {
	let (pda, _) = derive_otter_verify_pda(program_id, authority);
	let mut library_name = String::from("program");
	let mut workspace_path = String::from(".");
	let mut features = Vec::new();
	let mut default_features = true;

	let mut iter = params.args.iter();
	while let Some(arg) = iter.next() {
		match arg.as_str() {
			"--library-name" => {
				library_name = iter.next().cloned().unwrap_or(library_name);
			}
			"--mount-path" => {
				workspace_path = iter.next().cloned().unwrap_or(workspace_path);
			}
			"--features" => {
				features = iter.next().map_or(features, |val| {
					val.split(',')
						.filter(|item| !item.is_empty())
						.map(str::to_owned)
						.collect()
				});
			}
			"--no-default-features" => {
				default_features = false;
			}
			_ => {}
		}
	}

	ExtractedProvenance {
		status: ProvenanceStatus::CompatOtterVerify,
		source: ProvenanceSource::OtterVerify,
		pda_address: Some(pda.to_string()),
		uploader: Some(params.signer.clone()),
		repository: Some(params.git_url.clone()),
		revision: Some(params.commit.clone()),
		source_tree_sha256: None,
		cargo_lock_sha256: None,
		attested_sha256: None,
		driver: Some("solana-verify".to_owned()),
		driver_version: Some(params.version.clone()),
		agave_version: None,
		platform_tools_version: None,
		platform_tools_sha256: None,
		sbpf_arch: Some(DEFAULT_SBPF_ARCH.to_owned()),
		rust_version: None,
		builder_image: None,
		workspace_path: workspace_path.clone(),
		program_path: workspace_path,
		library_name,
		features,
		default_features,
		compact: false,
		build_surface: None,
	}
}

fn read_attestation_file(path: &Path) -> Result<ExtractedProvenance, VerifyProgramError> {
	let file = fs::File::open(path).map_err(|source| {
		VerifyProgramError::ReadAttestation {
			path: path.to_path_buf(),
			source,
		}
	})?;
	let mut raw = Vec::new();
	file.take(MAX_ATTESTATION_BYTES + 1)
		.read_to_end(&mut raw)
		.map_err(|source| {
			VerifyProgramError::ReadAttestation {
				path: path.to_path_buf(),
				source,
			}
		})?;
	if raw.len() as u64 > MAX_ATTESTATION_BYTES {
		return Err(VerifyProgramError::AttestationTooLarge {
			path: path.to_path_buf(),
		});
	}

	let value: Value = crate::json_from_slice(&raw).map_err(|error| {
		VerifyProgramError::InvalidAttestation {
			path: path.to_path_buf(),
			detail: error.to_string(),
		}
	})?;

	if value.get("schemaVersion").and_then(Value::as_str).is_some() {
		validate_json_schema_header(VerifySchemaKind::BuildRecord, &value)?;
		let record =
			crate::verify_builder::parse_v2_record_from_value(&value).map_err(|error| {
				VerifyProgramError::InvalidAttestation {
					path: path.to_path_buf(),
					detail: error.to_string(),
				}
			})?;
		let subject_matches =
			record.subject.len() == 1 && record.subject[0].digest.sha256 == record.executable_hash;
		if !is_hex_sha256(&record.executable_hash) || !subject_matches {
			return Err(VerifyProgramError::InvalidAttestation {
				path: path.to_path_buf(),
				detail: "build record subject sha256 digest does not match executableHash"
					.to_owned(),
			});
		}
		return Ok(ExtractedProvenance {
			status: ProvenanceStatus::ExternalBundle,
			source: ProvenanceSource::AttestationBundle,
			pda_address: None,
			uploader: None,
			repository: record.source.repository,
			revision: record.source.revision,
			source_tree_sha256: record.source.source_tree_sha256,
			cargo_lock_sha256: Some(record.build.cargo_lock_sha256),
			attested_sha256: Some(record.executable_hash),
			driver: Some(record.toolchain.driver),
			driver_version: record.toolchain.driver_version,
			agave_version: record.toolchain.agave_version,
			platform_tools_version: record.toolchain.platform_tools_version,
			platform_tools_sha256: record.toolchain.platform_tools_sha256,
			sbpf_arch: Some(record.toolchain.sbpf_arch),
			rust_version: record.toolchain.rust_version,
			builder_image: record.toolchain.builder_image,
			workspace_path: record.build.workspace_path,
			program_path: record.build.program_path,
			library_name: record.build.library_name,
			features: record.build.features,
			default_features: record.build.default_features,
			compact: record.build.compact,
			build_surface: record.build_time_audit.map(|audit| audit.to_dimension()),
		});
	}

	let record: VerifiedBuildRecord = read_record(path).map_err(|error| {
		VerifyProgramError::InvalidAttestation {
			path: path.to_path_buf(),
			detail: error.to_string(),
		}
	})?;

	Ok(ExtractedProvenance {
		status: ProvenanceStatus::ExternalBundle,
		source: ProvenanceSource::AttestationBundle,
		pda_address: None,
		uploader: None,
		repository: record.repository().map(str::to_owned),
		revision: record.revision().map(str::to_owned),
		source_tree_sha256: record.source_tree_sha256().map(str::to_owned),
		cargo_lock_sha256: Some(record.cargo_lock_sha256().to_owned()),
		attested_sha256: Some(record.executable_hash().to_owned()),
		driver: Some("solana-verify".to_owned()),
		driver_version: Some(record.solana_verify_version().to_owned()),
		agave_version: None,
		platform_tools_version: None,
		platform_tools_sha256: None,
		sbpf_arch: Some(DEFAULT_SBPF_ARCH.to_owned()),
		rust_version: None,
		builder_image: None,
		workspace_path: record.workspace_path().to_owned(),
		program_path: record.program_path().to_owned(),
		library_name: record.library_name().to_owned(),
		features: record.features().to_vec(),
		default_features: record.default_features(),
		compact: false,
		build_surface: None,
	})
}

fn build_toolchain_dimension(
	provenance: Option<&ExtractedProvenance>,
	catalog: &ToolchainCatalog,
) -> ToolchainDimension {
	let Some(prov) = provenance else {
		return ToolchainDimension {
			status: ToolchainStatus::Unverified,
			driver: "unknown".to_owned(),
			driver_version: None,
			agave_version: None,
			platform_tools_version: None,
			platform_tools_sha256: None,
			sbpf_arch: None,
			rust_version: None,
			builder_image: None,
		};
	};

	let driver = match prov.driver.as_deref() {
		Some("cargo-build-sbf") => "cargo-build-sbf",
		Some("sbpf-linker") => "sbpf-linker",
		Some("solana-verify") => "solana-verify",
		_ => "unknown",
	};

	let catalog_match = prov.platform_tools_version.as_deref().and_then(|ver| {
		catalog
			.platform_tools
			.iter()
			.find(|entry| entry.version == ver)
	});

	let (status, resolved_sha256, resolved_rust, resolved_image) =
		if let Some(entry) = catalog_match {
			let digest_matches = prov
				.platform_tools_sha256
				.as_deref()
				.is_none_or(|digest| digest == entry.linux_x86_64_sha256);
			if digest_matches {
				(
					ToolchainStatus::CatalogPinned,
					Some(entry.linux_x86_64_sha256.clone()),
					prov.rust_version
						.clone()
						.or_else(|| Some(entry.rust_version.clone())),
					prov.builder_image
						.clone()
						.or_else(|| entry.builder_image.clone()),
				)
			} else {
				(
					ToolchainStatus::Unverified,
					prov.platform_tools_sha256.clone(),
					prov.rust_version.clone(),
					prov.builder_image.clone(),
				)
			}
		} else {
			let custom_sha = prov
				.platform_tools_sha256
				.as_deref()
				.filter(|digest| is_hex_sha256(digest));
			let status = if custom_sha.is_some() {
				ToolchainStatus::CustomDigest
			} else {
				ToolchainStatus::Unverified
			};
			(
				status,
				prov.platform_tools_sha256.clone(),
				prov.rust_version.clone(),
				prov.builder_image.clone(),
			)
		};

	ToolchainDimension {
		status,
		driver: driver.to_owned(),
		driver_version: prov.driver_version.clone(),
		agave_version: prov.agave_version.clone(),
		platform_tools_version: prov.platform_tools_version.clone(),
		platform_tools_sha256: resolved_sha256,
		sbpf_arch: prov.sbpf_arch.clone(),
		rust_version: resolved_rust,
		builder_image: resolved_image,
	}
}

fn is_hex_sha256(value: &str) -> bool {
	value.len() == 64
		&& value
			.bytes()
			.all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn rebuild_spec_from_provenance(prov: &ExtractedProvenance) -> Option<RebuildSpec> {
	let repository = RepositoryUrl::from_str(prov.repository.as_deref()?).ok()?;
	let revision = prov.revision.as_ref()?.clone();
	if revision.len() != 40
		|| !revision
			.bytes()
			.all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
		|| !is_safe_relative_repo_path(&prov.workspace_path)
		|| !is_safe_relative_repo_path(&prov.program_path)
	{
		return None;
	}
	Some(RebuildSpec {
		repository: repository.as_str().to_owned(),
		revision,
		workspace_path: prov.workspace_path.clone(),
		program_path: prov.program_path.clone(),
		library_name: prov.library_name.clone(),
		features: prov.features.clone(),
		default_features: prov.default_features,
		compact: prov.compact,
		driver: prov.driver.clone().filter(|d| d != "solana-verify"),
		agave_version: prov.agave_version.clone(),
		platform_tools_version: prov.platform_tools_version.clone(),
		sbpf_arch: prov.sbpf_arch.clone(),
		builder_image: prov.builder_image.clone(),
	})
}

fn classify_bytecode_and_repro(
	on_chain_sha256: &str,
	rebuilt_sha256: Option<&str>,
	attested_sha256: Option<&str>,
) -> (BytecodeStatus, ReproducibilityStatus) {
	if let Some(rebuilt) = rebuilt_sha256 {
		if rebuilt == on_chain_sha256 {
			(
				BytecodeStatus::Match,
				ReproducibilityStatus::RebuiltBitExact,
			)
		} else {
			(BytecodeStatus::Mismatch, ReproducibilityStatus::Mismatch)
		}
	} else if let Some(attested) = attested_sha256 {
		if attested == on_chain_sha256 {
			(BytecodeStatus::Match, ReproducibilityStatus::AttestedOnly)
		} else {
			(BytecodeStatus::Mismatch, ReproducibilityStatus::Mismatch)
		}
	} else {
		(
			BytecodeStatus::Unverified,
			ReproducibilityStatus::NotRebuilt,
		)
	}
}

fn build_independent_reproduction(
	target: &str,
	cluster: &str,
	on_chain_sha256: &str,
	provenance: Option<&ExtractedProvenance>,
	toolchain: &ToolchainDimension,
) -> IndependentReproduction {
	let Some(prov) = provenance else {
		let verify_cmd = format!(
			"solana program dump --url {cluster} {target} dumped.so && python3 -c 'import \
			 hashlib,pathlib; data=pathlib.Path(\"dumped.so\").read_bytes().rstrip(b\"\\x00\"); \
			 print(hashlib.sha256(data).hexdigest())' # expected {on_chain_sha256}"
		);
		return IndependentReproduction {
			requires_pina: false,
			steps: vec![verify_cmd.clone()],
			docker_command: None,
			verify_hash_command: Some(verify_cmd),
		};
	};

	let driver = if toolchain.driver == "sbpf-linker" {
		VerifyDriver::SbpfLinker
	} else {
		VerifyDriver::CargoBuildSbf
	};
	let image_ref = toolchain
		.builder_image
		.as_deref()
		.unwrap_or("ghcr.io/pina-rs/sbf-builder:v1.58-cbf4.6.0");

	let resolved = ResolvedToolchain {
		status: toolchain.status,
		driver,
		driver_version: toolchain
			.driver_version
			.clone()
			.unwrap_or_else(|| DEFAULT_DRIVER_VERSION.to_owned()),
		agave_version: toolchain.agave_version.clone(),
		platform_tools_version: toolchain
			.platform_tools_version
			.clone()
			.or_else(|| Some(DEFAULT_PLATFORM_TOOLS_VERSION.to_owned())),
		platform_tools_url: None,
		platform_tools_sha256: toolchain.platform_tools_sha256.clone(),
		sbpf_arch: toolchain
			.sbpf_arch
			.clone()
			.unwrap_or_else(|| DEFAULT_SBPF_ARCH.to_owned()),
		rust_version: toolchain.rust_version.clone(),
		builder_image: Some(image_ref.to_owned()),
	};

	let source = BuildRecordSource {
		repository: prov.repository.clone(),
		revision: prov.revision.clone(),
		source_tree_sha256: prov.source_tree_sha256.clone(),
		dirty: false,
	};
	let inputs = BuildRecordInputs {
		mount_path: ".".to_owned(),
		workspace_path: prov.workspace_path.clone(),
		program_path: prov.program_path.clone(),
		library_name: prov.library_name.clone(),
		features: prov.features.clone(),
		default_features: prov.default_features,
		cargo_lock_sha256: prov.cargo_lock_sha256.clone().unwrap_or_default(),
		compact: prov.compact,
	};

	let repro = build_reproduce_instructions(&source, &inputs, &resolved, image_ref);
	let docker_command = repro.steps.get(2).cloned();
	let verify_hash_command = is_safe_library_name(&prov.library_name).then(|| {
		let artifact_rel = match driver {
			VerifyDriver::CargoBuildSbf => format!("out/deploy/{}.so", prov.library_name),
			VerifyDriver::SbpfLinker => {
				format!("out/bpfel-unknown-none/release/lib{}.so", prov.library_name)
			}
		};
		format!(
			"python3 -c 'import hashlib,pathlib; data=pathlib.Path(\"{artifact_rel}\").read_bytes()\
			 .rstrip(b\"\\x00\"); assert hashlib.sha256(data).hexdigest() == \"{on_chain_sha256}\"'"
		)
	});

	IndependentReproduction {
		requires_pina: false,
		steps: repro.steps,
		docker_command,
		verify_hash_command,
	}
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct VsaVerifier {
	id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SlsaVsaPredicate {
	verifier: VsaVerifier,
	resource_uri: String,
	verification_result: &'static str,
	verified_levels: Vec<&'static str>,
	pina_verdict: TrustVerdict,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SlsaVsaStatement {
	#[serde(rename = "_type")]
	statement_type: &'static str,
	subject: Vec<InTotoSubject>,
	predicate_type: &'static str,
	predicate: SlsaVsaPredicate,
}

#[derive(Debug, Serialize, Deserialize)]
struct DsseSignature {
	keyid: String,
	sig: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DsseEnvelope {
	payload_type: String,
	payload: String,
	signatures: Vec<DsseSignature>,
}

/// Compute the canonical DSSE Pre-Authentication Encoding (PAE) byte string.
#[must_use]
pub fn dsse_pae(payload_type: &str, payload: &[u8]) -> Vec<u8> {
	let mut pae = format!(
		"DSSEv1 {} {payload_type} {} ",
		payload_type.len(),
		payload.len()
	)
	.into_bytes();
	pae.extend_from_slice(payload);
	pae
}

fn emit_vsa_file(
	verdict: &TrustVerdict,
	output_path: &Path,
	sign_keypair: Option<&Path>,
) -> Result<(), VerifyProgramError> {
	let verification_result = match verdict.overall {
		VerdictOverall::Verified | VerdictOverall::PartiallyVerified => "PASSED",
		VerdictOverall::Unverified | VerdictOverall::Mismatch | VerdictOverall::Error => "FAILED",
	};

	let mut verified_levels: Vec<&'static str> = Vec::new();
	if matches!(
		verdict.dimensions.reproducibility.status,
		ReproducibilityStatus::RebuiltBitExact
	) {
		verified_levels.push("PINA_HERMETIC_REBUILD_L3");
	}
	if matches!(
		verdict.dimensions.provenance.status,
		ProvenanceStatus::CanonicalOnchain
	) {
		verified_levels.push("SOLANA_PMP_CANONICAL");
	}
	if matches!(
		verdict.dimensions.authority.status,
		AuthorityStatus::Immutable
	) {
		verified_levels.push("SOLANA_IMMUTABLE_PROGRAM");
	}

	let statement = SlsaVsaStatement {
		statement_type: IN_TOTO_STATEMENT_TYPE,
		subject: vec![InTotoSubject {
			name: verdict.target.address.clone(),
			digest: InTotoDigest {
				sha256: verdict.dimensions.bytecode.on_chain_sha256.clone(),
			},
		}],
		predicate_type: SLSA_VSA_PREDICATE_TYPE,
		predicate: SlsaVsaPredicate {
			verifier: VsaVerifier {
				id: PINA_VERIFIER_ID.to_owned(),
			},
			resource_uri: format!("solana://{}/{}", verdict.cluster, verdict.target.address),
			verification_result,
			verified_levels,
			pina_verdict: verdict.clone(),
		},
	};

	let payload_bytes = serde_json::to_vec_pretty(&statement).unwrap_or_default();

	let final_bytes = if let Some(keypair_path) = sign_keypair {
		let (pubkey, signing_key) = read_signing_keypair(keypair_path)?;
		let pae = dsse_pae(DSSE_IN_TOTO_PAYLOAD_TYPE, &payload_bytes);
		let signature = signing_key.sign(&pae);
		let envelope = DsseEnvelope {
			payload_type: DSSE_IN_TOTO_PAYLOAD_TYPE.to_owned(),
			payload: base64::engine::general_purpose::STANDARD.encode(&payload_bytes),
			signatures: vec![DsseSignature {
				keyid: pubkey.to_string(),
				sig: base64::engine::general_purpose::STANDARD.encode(signature.to_bytes()),
			}],
		};
		serde_json::to_vec_pretty(&envelope).unwrap_or_default()
	} else {
		payload_bytes
	};

	write_export(output_path, &final_bytes)?;
	Ok(())
}

/// Render a human-readable terminal report for a [`TrustVerdict`].
#[must_use]
pub fn render_trust_verdict_text(verdict: &TrustVerdict) -> String {
	let mut out = String::new();
	let overall_label = match verdict.overall {
		VerdictOverall::Verified => "VERIFIED",
		VerdictOverall::PartiallyVerified => "PARTIALLY VERIFIED",
		VerdictOverall::Unverified => "UNVERIFIED",
		VerdictOverall::Mismatch => "MISMATCH",
		VerdictOverall::Error => "ERROR",
	};
	let mode_label = match verdict.mode {
		VerdictMode::Auto => "auto",
		VerdictMode::Rebuild => "rebuild",
		VerdictMode::Attestation => "attestation",
		VerdictMode::Inspect => "inspect",
	};
	let kind_label = if verdict.target.is_buffer {
		"Buffer"
	} else {
		"Program"
	};

	let _ = writeln!(
		out,
		"Trust Verdict: {overall_label} (schema v{})",
		verdict.schema_version
	);
	let _ = writeln!(out, "  Mode      {mode_label}");
	let _ = writeln!(out, "  Cluster   {}", verdict.cluster);
	let _ = writeln!(out, "  {kind_label:<9} {}", verdict.target.address);
	let _ = writeln!(out, "  Loader    {}", verdict.target.loader);
	if let Some(pd) = &verdict.target.programdata_address {
		let _ = writeln!(out, "  Data      {pd}");
	}
	if let Some(slot) = verdict.target.deployed_slot {
		let _ = writeln!(out, "  Slot      {slot}");
	}

	let bc = &verdict.dimensions.bytecode;
	let _ = writeln!(
		out,
		"\nDimensions:\n  1. Bytecode        {:?} (on-chain {}, {} bytes trimmed, SBPF v{})",
		bc.status, bc.on_chain_sha256, bc.trimmed_size_bytes, bc.sbpf_version
	);
	if let Some(rebuilt) = &bc.rebuilt_sha256 {
		let _ = writeln!(out, "                     rebuilt  {rebuilt}");
	}
	if let Some(attested) = &bc.attested_sha256 {
		let _ = writeln!(out, "                     attested {attested}");
	}

	let auth = &verdict.dimensions.authority;
	let auth_detail = auth
		.upgrade_authority
		.as_deref()
		.unwrap_or("none (immutable)");
	let _ = writeln!(
		out,
		"  2. Authority       {:?} (mutable={}, authority={auth_detail})",
		auth.status, auth.mutable
	);

	let prov = &verdict.dimensions.provenance;
	let _ = writeln!(
		out,
		"  3. Provenance      {:?} (source={:?}, witnesses={})",
		prov.status, prov.source, prov.witness_count
	);
	if let Some(repo) = &prov.repository {
		let _ = writeln!(out, "                     repo     {repo}");
	}
	if let Some(rev) = &prov.revision {
		let _ = writeln!(out, "                     revision {rev}");
	}

	let tc = &verdict.dimensions.toolchain;
	let _ = writeln!(
		out,
		"  4. Toolchain       {:?} (driver={}, tools={}, arch={})",
		tc.status,
		tc.driver,
		tc.platform_tools_version.as_deref().unwrap_or("unknown"),
		tc.sbpf_arch.as_deref().unwrap_or("unknown")
	);

	let bs = &verdict.dimensions.build_surface;
	let _ = writeln!(
		out,
		"  5. Build surface   {:?} (build.rs={}, proc-macro={}, non-registry={}, patches={})",
		bs.status,
		bs.build_script_count,
		bs.proc_macro_count,
		bs.non_registry_dependency_count,
		bs.patch_count
	);

	let rep = &verdict.dimensions.reproducibility;
	let _ = writeln!(
		out,
		"  6. Reproducibility {:?} (network_isolated={}, runtime={})",
		rep.status,
		rep.hermetic_network_isolated,
		rep.container_runtime.as_deref().unwrap_or("none")
	);

	if !verdict.diagnostics.is_empty() {
		out.push_str("\nDiagnostics:\n");
		for note in &verdict.diagnostics {
			let _ = writeln!(out, "  - {note}");
		}
	}

	out.push_str("\nIndependent reproduction (requiresPina=false):\n");
	for (idx, step) in verdict.independent_reproduction.steps.iter().enumerate() {
		let _ = writeln!(out, "  {}. {step}", idx + 1);
	}

	out
}

#[cfg(test)]
mod tests {
	use std::io::BufRead as _;
	use std::io::BufReader;
	use std::io::Write as _;
	use std::net::TcpListener;
	use std::thread;

	use ed25519_dalek::SigningKey;
	use ed25519_dalek::VerifyingKey;
	use serde_json::json;
	use sha2::Digest as _;

	use super::*;
	use crate::solana_loader::BPF_LOADER_UPGRADEABLE;
	use crate::solana_loader::BPF_LOADER_V2;
	use crate::solana_loader::executable_hash_bytes;
	use crate::verify_anchor::OTTER_VERIFY_PROGRAM_ID;
	use crate::verify_anchor::PINA_VERIFY_SEED;
	use crate::verify_anchor::PMP_HEADER_BYTES;
	use crate::verify_anchor::PMP_PROGRAM_ID;
	use crate::verify_anchor::WITNESS_SCHEMA_VERSION;
	use crate::verify_anchor::encode_pmp_witness;

	struct MockRebuildExecutor {
		response: Result<RebuildOutcome, &'static str>,
	}

	impl RebuildExecutor for MockRebuildExecutor {
		fn rebuild(
			&self,
			_spec: &RebuildSpec,
			_options: &VerifyProgramOptions,
		) -> Result<RebuildOutcome, VerifyProgramError> {
			match &self.response {
				Ok(outcome) => Ok(outcome.clone()),
				Err(detail) => {
					Err(VerifyProgramError::RebuildFailed {
						step: "mock-rebuild",
						detail: (*detail).to_owned(),
					})
				}
			}
		}
	}

	fn make_valid_elf(marker: u8) -> Vec<u8> {
		let mut elf = vec![0_u8; 96];
		elf[0..4].copy_from_slice(b"\x7fELF");
		elf[4] = 2;
		elf[5] = 1;
		elf[18..20].copy_from_slice(&263_u16.to_le_bytes());
		elf[48..52].copy_from_slice(&3_u32.to_le_bytes());
		elf[64] = marker;
		elf
	}

	fn make_pmp_bytes(
		program: &Address,
		authority: Option<&Address>,
		canonical: bool,
		witness: &OnChainVerifyWitness,
	) -> Vec<u8> {
		let compressed = encode_pmp_witness(witness);
		let mut out = vec![0_u8; PMP_HEADER_BYTES + compressed.len()];
		out[0] = 2; // AccountDiscriminator::Metadata
		out[1..33].copy_from_slice(program.as_ref());
		if let Some(auth) = authority {
			out[33..65].copy_from_slice(auth.as_ref());
		}
		out[65] = 1;
		out[66] = u8::from(canonical);
		out[67..83].copy_from_slice(&PINA_VERIFY_SEED);
		out[83] = 1; // UTF-8
		out[84] = 2; // Zlib
		out[85] = 1; // JSON
		out[86] = 0; // Direct
		out[87..91].copy_from_slice(&(compressed.len() as u32).to_le_bytes());
		out[PMP_HEADER_BYTES..].copy_from_slice(&compressed);
		out
	}

	fn make_witness(program_id: &Address, hash: &str) -> OnChainVerifyWitness {
		OnChainVerifyWitness {
			schema_version: WITNESS_SCHEMA_VERSION.to_owned(),
			program_id: program_id.to_string(),
			executable_sha256: hash.to_owned(),
			repository: "https://github.com/pina-rs/pina".to_owned(),
			revision: "0123456789abcdef0123456789abcdef01234567".to_owned(),
			source_tree_sha256: Some("b".repeat(64)),
			cargo_lock_sha256: "a".repeat(64),
			driver: "cargo-build-sbf".to_owned(),
			driver_version: Some("4.6.0".to_owned()),
			agave_version: Some("4.4.2".to_owned()),
			platform_tools_version: Some("v1.58".to_owned()),
			platform_tools_sha256: None,
			sbpf_arch: "v3".to_owned(),
			builder_image: Some("ghcr.io/pina-rs/sbf-builder:v1.58-cbf4.6.0".to_owned()),
			library_name: "counter_program".to_owned(),
			workspace_path: ".".to_owned(),
			program_path: "examples/counter_program".to_owned(),
			features: vec!["bpf-entrypoint".to_owned()],
			default_features: true,
			compact: false,
		}
	}

	fn make_upgradeable_program_rpc(
		programdata: &Address,
		authority: Option<&Address>,
		elf: &[u8],
	) -> (String, String) {
		let mut prog = vec![0_u8; 36];
		prog[0..4].copy_from_slice(&2_u32.to_le_bytes());
		prog[4..36].copy_from_slice(programdata.as_ref());
		let mut pd = vec![0_u8; 45 + elf.len()];
		pd[0..4].copy_from_slice(&3_u32.to_le_bytes());
		pd[4..12].copy_from_slice(&123_u64.to_le_bytes());
		if let Some(auth) = authority {
			pd[12] = 1;
			pd[13..45].copy_from_slice(auth.as_ref());
		}
		pd[45..].copy_from_slice(elf);
		let prog_rpc = json!({
			"jsonrpc": "2.0", "id": 1,
			"result": { "context": { "slot": 123 }, "value": {
				"lamports": 1, "owner": BPF_LOADER_UPGRADEABLE,
				"executable": true, "rentEpoch": 0,
				"data": [base64::engine::general_purpose::STANDARD.encode(&prog), "base64"]
			}}
		})
		.to_string();
		let pd_rpc = json!({
			"jsonrpc": "2.0", "id": 2,
			"result": { "context": { "slot": 123 }, "value": {
				"lamports": 1, "owner": BPF_LOADER_UPGRADEABLE,
				"executable": false, "rentEpoch": 0,
				"data": [base64::engine::general_purpose::STANDARD.encode(&pd), "base64"]
			}}
		})
		.to_string();
		(prog_rpc, pd_rpc)
	}

	fn account_rpc(owner: &str, data: &[u8]) -> String {
		json!({
			"jsonrpc": "2.0", "id": 3,
			"result": { "context": { "slot": 123 }, "value": {
				"lamports": 1_000_000, "owner": owner,
				"executable": false, "rentEpoch": 0,
				"data": [base64::engine::general_purpose::STANDARD.encode(data), "base64"]
			}}
		})
		.to_string()
	}

	fn null_rpc() -> String {
		json!({
			"jsonrpc": "2.0", "id": 3,
			"result": { "context": { "slot": 123 }, "value": null }
		})
		.to_string()
	}

	fn spawn_mock_rpc(responses: Vec<String>) -> (String, thread::JoinHandle<()>) {
		let listener = TcpListener::bind("127.0.0.1:0").unwrap();
		listener.set_nonblocking(true).unwrap();
		let port = listener.local_addr().unwrap().port();
		let handle = thread::spawn(move || {
			for body in responses {
				let deadline = Instant::now() + Duration::from_secs(3);
				let mut stream = loop {
					match listener.accept() {
						Ok((stream, _)) => {
							stream.set_nonblocking(false).unwrap();
							break stream;
						}
						Err(err) => {
							assert_eq!(err.kind(), std::io::ErrorKind::WouldBlock);
							assert!(
								Instant::now() < deadline,
								"mock RPC timed out waiting for request"
							);
							thread::sleep(Duration::from_millis(5));
						}
					}
				};
				let mut reader = BufReader::new(stream.try_clone().unwrap());
				let mut line = String::new();
				reader.read_line(&mut line).unwrap();
				let mut content_len = 0_usize;
				loop {
					line.clear();
					reader.read_line(&mut line).unwrap();
					if line == "\r\n" || line.is_empty() {
						break;
					}
					if let Some(rest) = line.to_ascii_lowercase().strip_prefix("content-length:") {
						content_len = rest.trim().parse().unwrap_or(0);
					}
				}
				let mut req = vec![0_u8; content_len];
				reader.read_exact(&mut req).unwrap();
				let reply = format!(
					"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
					body.len()
				);
				stream.write_all(reply.as_bytes()).unwrap();
				stream.flush().unwrap();
			}
		});
		(format!("http://127.0.0.1:{port}"), handle)
	}

	fn write_keypair(dir: &Path, seed: u8) -> (PathBuf, Address, VerifyingKey) {
		let sk = SigningKey::from_bytes(&[seed; 32]);
		let vk = sk.verifying_key();
		let pk = vk.to_bytes();
		let mut bytes = Vec::with_capacity(64);
		bytes.extend_from_slice(&sk.to_bytes());
		bytes.extend_from_slice(&pk);
		let path = dir.join("signer.json");
		fs::write(&path, serde_json::to_vec(&bytes).unwrap()).unwrap();
		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt as _;
			fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
		}
		(path, Address::new_from_array(pk), vk)
	}

	#[test]
	fn verifies_canonical_pmp_with_rebuild_witnesses_and_signed_vsa() {
		let dir = tempfile::tempdir().unwrap();
		let elf = make_valid_elf(0x95);
		let hash = executable_hash_bytes(&elf);
		let prog = Address::new_from_array([1_u8; 32]);
		let pd = Address::new_from_array([2_u8; 32]);
		let witness_auth = Address::new_from_array([3_u8; 32]);
		let missing_auth = Address::new_from_array([4_u8; 32]);
		let bad_auth = Address::new_from_array([5_u8; 32]);
		let (keypair_path, signer_addr, signer_vk) = write_keypair(dir.path(), 7);

		let canon_witness = make_witness(&prog, &hash);
		let canon_bytes = make_pmp_bytes(&prog, None, true, &canon_witness);
		let non_canon_bytes = make_pmp_bytes(&prog, Some(&witness_auth), false, &canon_witness);

		let (prog_rpc, pd_rpc) = make_upgradeable_program_rpc(&pd, None, &elf);
		let (url, handle) = spawn_mock_rpc(vec![
			prog_rpc,
			pd_rpc,
			account_rpc(PMP_PROGRAM_ID, &canon_bytes),
			account_rpc(PMP_PROGRAM_ID, &non_canon_bytes),
			null_rpc(),
			account_rpc(PMP_PROGRAM_ID, &[0_u8; 10]), // malformed witness
		]);

		let vsa_path = dir.path().join("verdict.vsa.json");
		let mut opts = VerifyProgramOptions::new(prog.to_string(), false, url.parse().unwrap());
		opts.mode = VerdictMode::Auto;
		opts.witnesses = vec![
			witness_auth.to_string(),
			missing_auth.to_string(),
			bad_auth.to_string(),
		];
		opts.emit_vsa = Some(vsa_path.clone());
		opts.sign_vsa = Some(keypair_path);

		let mock_exec = MockRebuildExecutor {
			response: Ok(RebuildOutcome {
				executable_sha256: hash.clone(),
				build_surface: Some(BuildSurfaceDimension {
					status: BuildSurfaceStatus::Clean,
					build_script_count: 0,
					proc_macro_count: 1,
					non_registry_dependency_count: 0,
					patch_count: 0,
					summary: Some("clean".to_owned()),
				}),
				container_runtime: Some("docker".to_owned()),
				hermetic_network_isolated: true,
				duration_ms: 420,
			}),
		};

		let verdict =
			verify_program_with_executor(&opts, Duration::from_secs(5), &mock_exec).unwrap();
		handle.join().unwrap();

		assert_eq!(verdict.schema, VERDICT_SCHEMA_URI);
		assert_eq!(verdict.schema_version, VERDICT_SCHEMA_VERSION);
		assert_eq!(verdict.overall, VerdictOverall::Verified);
		assert_eq!(verdict_exit_code(&verdict), 0);
		assert_eq!(verdict.dimensions.bytecode.status, BytecodeStatus::Match);
		assert_eq!(
			verdict.dimensions.bytecode.rebuilt_sha256.as_deref(),
			Some(hash.as_str())
		);
		assert_eq!(
			verdict.dimensions.authority.status,
			AuthorityStatus::Immutable
		);
		assert!(!verdict.dimensions.authority.mutable);
		assert_eq!(
			verdict.dimensions.provenance.status,
			ProvenanceStatus::CanonicalOnchain
		);
		assert_eq!(verdict.dimensions.provenance.witness_count, 1);
		assert!(verdict.dimensions.provenance.witnesses[0].matches_on_chain);
		assert_eq!(
			verdict.dimensions.toolchain.status,
			ToolchainStatus::CatalogPinned
		);
		assert_eq!(
			verdict.dimensions.toolchain.rust_version.as_deref(),
			Some("1.95.0")
		);
		assert_eq!(verdict.dimensions.toolchain.driver, "cargo-build-sbf");
		assert_eq!(
			verdict.dimensions.build_surface.status,
			BuildSurfaceStatus::Clean
		);
		assert_eq!(
			verdict.dimensions.reproducibility.status,
			ReproducibilityStatus::RebuiltBitExact
		);
		assert!(verdict.dimensions.reproducibility.hermetic_network_isolated);
		assert!(!verdict.independent_reproduction.requires_pina);
		assert!(
			verdict
				.independent_reproduction
				.docker_command
				.as_deref()
				.unwrap()
				.contains("cargo-build-sbf")
		);
		assert!(
			verdict
				.independent_reproduction
				.verify_hash_command
				.as_deref()
				.unwrap()
				.contains(&hash)
		);
		assert_eq!(verdict.diagnostics.len(), 2);
		assert_eq!(dsse_pae("text/plain", b"hi"), b"DSSEv1 10 text/plain 2 hi");

		// Verify the emitted DSSE Ed25519 VSA signature cryptographically!
		let env_json = fs::read_to_string(&vsa_path).unwrap();
		let envelope: DsseEnvelope = serde_json::from_str(&env_json).unwrap();
		assert_eq!(envelope.payload_type, DSSE_IN_TOTO_PAYLOAD_TYPE);
		assert_eq!(envelope.signatures.len(), 1);
		assert_eq!(envelope.signatures[0].keyid, signer_addr.to_string());
		let payload_bytes = base64::engine::general_purpose::STANDARD
			.decode(&envelope.payload)
			.unwrap();
		let sig_bytes: [u8; 64] = base64::engine::general_purpose::STANDARD
			.decode(&envelope.signatures[0].sig)
			.unwrap()
			.try_into()
			.unwrap();
		let pae = dsse_pae(DSSE_IN_TOTO_PAYLOAD_TYPE, &payload_bytes);
		let signature = ed25519_dalek::Signature::from_bytes(&sig_bytes);
		signer_vk.verify_strict(&pae, &signature).unwrap();

		let stmt: Value = serde_json::from_slice(&payload_bytes).unwrap();
		assert_eq!(stmt["predicateType"], SLSA_VSA_PREDICATE_TYPE);
		assert_eq!(stmt["predicate"]["verificationResult"], "PASSED");
		assert_eq!(
			stmt["predicate"]["verifiedLevels"],
			json!([
				"PINA_HERMETIC_REBUILD_L3",
				"SOLANA_PMP_CANONICAL",
				"SOLANA_IMMUTABLE_PROGRAM"
			])
		);

		let rendered = render_trust_verdict_text(&verdict);
		assert!(rendered.contains("Trust Verdict: VERIFIED (schema v1.0.0)"));
		assert!(rendered.contains("Independent reproduction (requiresPina=false)"));
		assert!(rendered.contains("Diagnostics:"));
	}

	#[test]
	fn covers_auto_fallback_attestation_v1_v2_witness_otter_mismatch_and_unsigned_vsa() {
		let dir = tempfile::tempdir().unwrap();
		let elf = make_valid_elf(0x42);
		let hash = executable_hash_bytes(&elf);
		let prog = Address::new_from_array([10_u8; 32]);
		let pd = Address::new_from_array([11_u8; 32]);
		let auth = Address::new_from_array([12_u8; 32]);
		let (prog_rpc, pd_rpc) = make_upgradeable_program_rpc(&pd, Some(&auth), &elf);

		// 1. Auto mode with canonical PMP where rebuild fails -> graceful fallback to PartiallyVerified.
		let witness = make_witness(&prog, &hash);
		let canon_bytes = make_pmp_bytes(&prog, Some(&auth), true, &witness);
		let (url1, h1) = spawn_mock_rpc(vec![
			prog_rpc.clone(),
			pd_rpc.clone(),
			account_rpc(PMP_PROGRAM_ID, &canon_bytes),
		]);
		let opts1 = VerifyProgramOptions::new(prog.to_string(), false, url1.parse().unwrap());
		let failing_exec = MockRebuildExecutor {
			response: Err("docker unavailable"),
		};
		let v1 =
			verify_program_with_executor(&opts1, Duration::from_secs(5), &failing_exec).unwrap();
		h1.join().unwrap();
		assert_eq!(v1.overall, VerdictOverall::PartiallyVerified);
		assert_eq!(verdict_exit_code(&v1), 0);
		assert_eq!(
			v1.dimensions.reproducibility.status,
			ReproducibilityStatus::AttestedOnly
		);
		assert_eq!(v1.dimensions.authority.status, AuthorityStatus::Upgradeable);
		assert!(v1.diagnostics.iter().any(|d| d.contains("falling back")));
		assert!(v1.diagnostics.iter().any(|d| d.contains("upgradeable")));
		assert!(render_trust_verdict_text(&v1).contains("PARTIALLY VERIFIED"));

		// 2. Forced rebuild mode with mismatching rebuilt hash -> Mismatch (exit code 2) + unsigned VSA.
		let (url2, h2) = spawn_mock_rpc(vec![
			prog_rpc.clone(),
			pd_rpc.clone(),
			account_rpc(PMP_PROGRAM_ID, &canon_bytes),
		]);
		let vsa_unsigned = dir.path().join("mismatch.vsa.json");
		let mut opts2 = VerifyProgramOptions::new(prog.to_string(), false, url2.parse().unwrap());
		opts2.mode = VerdictMode::Rebuild;
		opts2.emit_vsa = Some(vsa_unsigned.clone());
		let mismatch_exec = MockRebuildExecutor {
			response: Ok(RebuildOutcome {
				executable_sha256: "f".repeat(64),
				build_surface: None,
				container_runtime: Some("podman".to_owned()),
				hermetic_network_isolated: true,
				duration_ms: 100,
			}),
		};
		let v2 =
			verify_program_with_executor(&opts2, Duration::from_secs(5), &mismatch_exec).unwrap();
		h2.join().unwrap();
		assert_eq!(v2.overall, VerdictOverall::Mismatch);
		assert_eq!(verdict_exit_code(&v2), 2);
		assert_eq!(v2.dimensions.bytecode.status, BytecodeStatus::Mismatch);
		let vsa_val: Value =
			serde_json::from_str(&fs::read_to_string(&vsa_unsigned).unwrap()).unwrap();
		assert_eq!(vsa_val["predicate"]["verificationResult"], "FAILED");
		assert!(render_trust_verdict_text(&v2).contains("MISMATCH"));

		// 3. External build-record v2 attestation with custom platform_tools digest + sbpf-linker + inspect mode.
		let v2_path = dir.path().join("record-v2.json");
		let v2_doc = json!({
			"$schema": crate::verify_schema::BUILD_RECORD_SCHEMA_URI,
			"schemaVersion": "2.0.0",
			"_type": IN_TOTO_STATEMENT_TYPE,
			"subject": [{ "name": "demo.so", "digest": { "sha256": hash } }],
			"predicateType": crate::verify_builder::PINA_SBF_PREDICATE_TYPE,
			"predicate": {
				"buildType": crate::verify_builder::PINA_SBF_BUILD_TYPE,
				"builderId": "https://pina.rs/builders/pina-cli@0.25.1",
				"builderImage": "ghcr.io/pina-rs/sbpf-linker:nightly",
				"containerRuntime": "docker",
				"platform": "linux/amd64",
				"network": "none",
				"readOnlyRootfs": true,
				"capDropAll": true,
				"noNewPrivileges": true,
				"sourceDateEpoch": "0"
			},
			"packageName": "demo",
			"libraryName": "demo",
			"executableHash": hash,
			"build": {
				"mountPath": ".",
				"workspacePath": ".",
				"programPath": ".",
				"libraryName": "demo",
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
				"driver": "sbpf-linker",
				"driverVersion": "0.1.0",
				"agaveVersion": null,
				"platformToolsVersion": "v9.99",
				"platformToolsSha256": "d".repeat(64),
				"sbpfArch": "v3",
				"rustVersion": "nightly-2026-10-01",
				"builderImage": "ghcr.io/pina-rs/sbpf-linker:nightly"
			},
			"buildTimeAudit": null,
			"reproduce": null,
			"diagnostics": []
		});
		fs::write(&v2_path, serde_json::to_vec(&v2_doc).unwrap()).unwrap();
		let (url3, h3) = spawn_mock_rpc(vec![prog_rpc.clone(), pd_rpc.clone(), null_rpc()]);
		let mut opts3 = VerifyProgramOptions::new(prog.to_string(), false, url3.parse().unwrap());
		opts3.mode = VerdictMode::Inspect;
		opts3.attestation = Some(v2_path);
		let v3 =
			verify_program_with_executor(&opts3, Duration::from_secs(5), &failing_exec).unwrap();
		h3.join().unwrap();
		assert_eq!(
			v3.dimensions.provenance.status,
			ProvenanceStatus::ExternalBundle
		);
		assert_eq!(
			v3.dimensions.toolchain.status,
			ToolchainStatus::CustomDigest
		);
		assert_eq!(v3.dimensions.toolchain.driver, "sbpf-linker");
		assert!(
			v3.independent_reproduction
				.docker_command
				.as_deref()
				.unwrap()
				.contains("bpfel-unknown-none")
		);
		assert!(
			v3.independent_reproduction
				.verify_hash_command
				.as_deref()
				.unwrap()
				.contains("out/bpfel-unknown-none/release/libdemo.so")
		);
		assert_eq!(verdict_exit_code(&v3), 0);

		// 4. External v1 build record with mismatched executable hash -> Mismatch.
		let v1_path = dir.path().join(format!("demo-{}.json", "0".repeat(64)));
		let v1_so = v1_path.with_extension("so");
		let other_elf = make_valid_elf(0xaa);
		let other_hash = executable_hash_bytes(&other_elf);
		let v1_path = dir.path().join(format!("demo-{other_hash}.json"));
		fs::write(v1_path.with_extension("so"), &other_elf).unwrap();
		let v1_doc = json!({
			"schemaVersion": 1,
			"packageName": "demo",
			"libraryName": "demo",
			"executableHash": other_hash,
			"solanaVerifyVersion": "0.5.2",
			"build": {
				"mountPath": ".",
				"workspacePath": ".",
				"programPath": ".",
				"libraryName": "demo",
				"features": ["bpf-entrypoint"],
				"defaultFeatures": true,
				"cargoLockSha256": "a".repeat(64)
			},
			"source": {
				"repository": "https://github.com/pina-rs/pina",
				"revision": "0123456789abcdef0123456789abcdef01234567",
				"dirty": false
			},
			"diagnostics": []
		});
		fs::write(&v1_path, serde_json::to_vec(&v1_doc).unwrap()).unwrap();
		let (url4, h4) = spawn_mock_rpc(vec![prog_rpc.clone(), pd_rpc.clone(), null_rpc()]);
		let mut opts4 = VerifyProgramOptions::new(prog.to_string(), false, url4.parse().unwrap());
		opts4.mode = VerdictMode::Attestation;
		opts4.attestation = Some(v1_path);
		let v4 =
			verify_program_with_executor(&opts4, Duration::from_secs(5), &failing_exec).unwrap();
		h4.join().unwrap();
		assert_eq!(v4.overall, VerdictOverall::Mismatch);
		assert_eq!(v4.dimensions.toolchain.driver, "solana-verify");
		assert_eq!(v4.dimensions.toolchain.status, ToolchainStatus::Unverified);

		// 5. Non-canonical witness as primary provenance when canonical PDA is missing (and catalog SHA mismatch -> Unverified toolchain).
		let mut bad_sha_witness = make_witness(&prog, &hash);
		bad_sha_witness.platform_tools_sha256 = Some("0".repeat(64));
		let witness_bytes = make_pmp_bytes(&prog, Some(&auth), false, &bad_sha_witness);
		let (url5, h5) = spawn_mock_rpc(vec![
			prog_rpc.clone(),
			pd_rpc.clone(),
			null_rpc(),
			account_rpc(PMP_PROGRAM_ID, &witness_bytes),
		]);
		let mut opts5 = VerifyProgramOptions::new(prog.to_string(), false, url5.parse().unwrap());
		opts5.mode = VerdictMode::Attestation;
		opts5.witnesses = vec![auth.to_string()];
		let v5 =
			verify_program_with_executor(&opts5, Duration::from_secs(5), &failing_exec).unwrap();
		h5.join().unwrap();
		assert_eq!(
			v5.dimensions.provenance.status,
			ProvenanceStatus::WitnessOnchain
		);
		assert_eq!(v5.dimensions.toolchain.status, ToolchainStatus::Unverified);
		assert_eq!(v5.overall, VerdictOverall::PartiallyVerified);

		// 6. Legacy otter-verify PDA fallback when PMP is absent.
		let mut otter_data = Vec::new();
		let disc = sha2::Sha256::digest(b"account:BuildParams");
		otter_data.extend_from_slice(&disc[..8]);
		otter_data.extend_from_slice(prog.as_ref());
		otter_data.extend_from_slice(auth.as_ref());
		for s in [
			"4.3.0",
			"https://github.com/pina-rs/pina",
			"0123456789abcdef0123456789abcdef01234567",
		] {
			otter_data.extend_from_slice(&(s.len() as u32).to_le_bytes());
			otter_data.extend_from_slice(s.as_bytes());
		}
		let args = [
			"--library-name",
			"demo",
			"--mount-path",
			"programs/demo",
			"--features",
			"a,,b",
			"--no-default-features",
			"--ignored",
		];
		otter_data.extend_from_slice(&(args.len() as u32).to_le_bytes());
		for a in args {
			otter_data.extend_from_slice(&(a.len() as u32).to_le_bytes());
			otter_data.extend_from_slice(a.as_bytes());
		}
		otter_data.extend_from_slice(&123_u64.to_le_bytes());
		otter_data.push(254);

		let (url6, h6) = spawn_mock_rpc(vec![
			prog_rpc.clone(),
			pd_rpc.clone(),
			null_rpc(),
			account_rpc(OTTER_VERIFY_PROGRAM_ID, &otter_data),
		]);
		let mut opts6 = VerifyProgramOptions::new(prog.to_string(), false, url6.parse().unwrap());
		opts6.mode = VerdictMode::Inspect;
		let v6 =
			verify_program_with_executor(&opts6, Duration::from_secs(5), &failing_exec).unwrap();
		h6.join().unwrap();
		assert_eq!(
			v6.dimensions.provenance.status,
			ProvenanceStatus::CompatOtterVerify
		);
		let otter_docker = v6
			.independent_reproduction
			.docker_command
			.as_deref()
			.unwrap();
		assert!(otter_docker.contains("programs/demo"));
		assert!(otter_docker.contains("--features a,b"));
		assert!(otter_docker.contains("--no-default-features"));
		assert!(
			v6.independent_reproduction
				.verify_hash_command
				.as_deref()
				.unwrap()
				.contains("demo.so")
		);
		assert_eq!(v6.overall, VerdictOverall::Unverified);
		assert_eq!(verdict_exit_code(&v6), 0); // Inspect mode returns 0 even when Unverified!
		assert!(render_trust_verdict_text(&v6).contains("UNVERIFIED"));

		// 7. No provenance at all on an immutable BPF Loader v2 program -> Unverified (exit code 3).
		let v2_prog_rpc = json!({
			"jsonrpc": "2.0", "id": 1,
			"result": { "context": { "slot": 1 }, "value": {
				"lamports": 1, "owner": BPF_LOADER_V2,
				"executable": true, "rentEpoch": 0,
				"data": [base64::engine::general_purpose::STANDARD.encode(&elf), "base64"]
			}}
		})
		.to_string();
		let (url7, h7) = spawn_mock_rpc(vec![v2_prog_rpc, null_rpc()]);
		let mut opts7 = VerifyProgramOptions::new(prog.to_string(), false, url7.parse().unwrap());
		opts7.mode = VerdictMode::Attestation;
		let v7 =
			verify_program_with_executor(&opts7, Duration::from_secs(5), &failing_exec).unwrap();
		h7.join().unwrap();
		assert_eq!(v7.overall, VerdictOverall::Unverified);
		assert_eq!(verdict_exit_code(&v7), 3);
		assert_eq!(v7.dimensions.provenance.status, ProvenanceStatus::None);
		assert_eq!(v7.dimensions.toolchain.driver, "unknown");
		assert!(v7.independent_reproduction.docker_command.is_none());
		assert!(
			v7.independent_reproduction
				.verify_hash_command
				.as_deref()
				.unwrap()
				.contains("solana program dump")
		);

		// 8. Malformed canonical PMP + malformed otter-verify fallback -> diagnostics recorded, Unverified.
		let (url8, h8) = spawn_mock_rpc(vec![
			prog_rpc,
			pd_rpc,
			account_rpc(PMP_PROGRAM_ID, &[0_u8; 4]),
			account_rpc(OTTER_VERIFY_PROGRAM_ID, &[0_u8; 4]),
		]);
		let mut opts8 = VerifyProgramOptions::new(prog.to_string(), false, url8.parse().unwrap());
		opts8.mode = VerdictMode::Attestation;
		let v8 =
			verify_program_with_executor(&opts8, Duration::from_secs(5), &failing_exec).unwrap();
		h8.join().unwrap();
		assert_eq!(v8.overall, VerdictOverall::Unverified);
		assert!(
			v8.diagnostics
				.iter()
				.any(|d| d.contains("canonical Program Metadata"))
		);
		assert!(
			v8.diagnostics
				.iter()
				.any(|d| d.contains("legacy otter-verify PDA"))
		);
		let _ = v1_so;
	}

	#[test]
	fn validates_modes_errors_attestation_limits_and_native_git_rebuild_executor() {
		assert_eq!(parse_verdict_mode("auto").unwrap(), VerdictMode::Auto);
		assert_eq!(parse_verdict_mode("rebuild").unwrap(), VerdictMode::Rebuild);
		assert_eq!(
			parse_verdict_mode("attestation").unwrap(),
			VerdictMode::Attestation
		);
		assert_eq!(parse_verdict_mode("inspect").unwrap(), VerdictMode::Inspect);
		assert!(matches!(
			parse_verdict_mode("bogus"),
			Err(VerifyProgramError::UnsupportedMode { .. })
		));

		let dir = tempfile::tempdir().unwrap();
		let elf = make_valid_elf(0x55);
		let prog = Address::new_from_array([20_u8; 32]);
		let pd = Address::new_from_array([21_u8; 32]);
		let (prog_rpc, pd_rpc) = make_upgradeable_program_rpc(&pd, None, &elf);

		// Invalid target / witness addresses.
		let bad_opts = VerifyProgramOptions::new(
			"not-base58".to_owned(),
			false,
			Cluster::from_str("mainnet").unwrap(),
		);
		assert!(matches!(
			verify_program(&bad_opts),
			Err(VerifyProgramError::InvalidAddress { .. })
		));
		let mut bad_wit = VerifyProgramOptions::new(
			prog.to_string(),
			false,
			Cluster::from_str("mainnet").unwrap(),
		);
		bad_wit.witnesses = vec!["bad-witness".to_owned()];
		assert!(matches!(
			verify_program(&bad_wit),
			Err(VerifyProgramError::InvalidAddress { .. })
		));

		// Missing, oversized, malformed, and bad-major attestation files.
		let mut missing_att = VerifyProgramOptions::new(
			prog.to_string(),
			false,
			Cluster::from_str("mainnet").unwrap(),
		);
		missing_att.attestation = Some(dir.path().join("nope.json"));
		assert!(matches!(
			verify_program(&missing_att),
			Err(VerifyProgramError::ReadAttestation { .. })
		));

		let big_path = dir.path().join("big.json");
		fs::write(&big_path, vec![b' '; (MAX_ATTESTATION_BYTES + 1) as usize]).unwrap();
		assert!(matches!(
			read_attestation_file(&big_path),
			Err(VerifyProgramError::AttestationTooLarge { .. })
		));

		let bad_json = dir.path().join("bad.json");
		fs::write(&bad_json, b"{not-json").unwrap();
		assert!(matches!(
			read_attestation_file(&bad_json),
			Err(VerifyProgramError::InvalidAttestation { .. })
		));

		let bad_v2 = dir.path().join("bad-v2.json");
		fs::write(&bad_v2, br#"{"schemaVersion":"2.0.0","broken":true}"#).unwrap();
		assert!(matches!(
			read_attestation_file(&bad_v2),
			Err(VerifyProgramError::InvalidAttestation { .. })
		));

		let bad_v1 = dir.path().join("bad-v1.json");
		fs::write(&bad_v1, br#"{"schemaVersion":1,"broken":true}"#).unwrap();
		assert!(matches!(
			read_attestation_file(&bad_v1),
			Err(VerifyProgramError::InvalidAttestation { .. })
		));

		// Loader RPC failure on closed port.
		let closed = TcpListener::bind("127.0.0.1:0").unwrap();
		let closed_port = closed.local_addr().unwrap().port();
		drop(closed);
		let closed_opts = VerifyProgramOptions::new(
			prog.to_string(),
			false,
			format!("http://127.0.0.1:{closed_port}").parse().unwrap(),
		);
		assert!(matches!(
			verify_program(&closed_opts),
			Err(VerifyProgramError::Loader { .. })
		));

		// Rebuild mode with no provenance -> MissingRebuildProvenance.
		let (url_no_prov, h_np) =
			spawn_mock_rpc(vec![prog_rpc.clone(), pd_rpc.clone(), null_rpc()]);
		let mut opts_np =
			VerifyProgramOptions::new(prog.to_string(), false, url_no_prov.parse().unwrap());
		opts_np.mode = VerdictMode::Rebuild;
		let mock_fail = MockRebuildExecutor {
			response: Err("nope"),
		};
		assert!(matches!(
			verify_program_with_executor(&opts_np, Duration::from_secs(5), &mock_fail),
			Err(VerifyProgramError::MissingRebuildProvenance)
		));
		h_np.join().unwrap();

		// Rebuild mode propagates executor error.
		let hash = executable_hash_bytes(&elf);
		let canon_bytes = make_pmp_bytes(&prog, None, true, &make_witness(&prog, &hash));
		let (url_rb_err, h_re) = spawn_mock_rpc(vec![
			prog_rpc,
			pd_rpc,
			account_rpc(PMP_PROGRAM_ID, &canon_bytes),
		]);
		let mut opts_re =
			VerifyProgramOptions::new(prog.to_string(), false, url_rb_err.parse().unwrap());
		opts_re.mode = VerdictMode::Rebuild;
		assert!(matches!(
			verify_program_with_executor(&opts_re, Duration::from_secs(5), &mock_fail),
			Err(VerifyProgramError::RebuildFailed {
				step: "mock-rebuild",
				..
			})
		));
		h_re.join().unwrap();

		// Invalid revision rejected by rebuild_spec_from_provenance.
		let mut bad_rev = provenance_from_pmp(
			&ParsedPmpWitness {
				pda: prog,
				program: prog,
				authority: None,
				canonical: true,
				mutable: false,
				witness: make_witness(&prog, &hash),
			},
			true,
		);
		bad_rev.revision = Some("not-a-40-char-sha".to_owned());
		assert!(rebuild_spec_from_provenance(&bad_rev).is_none());
		bad_rev.revision = Some("Z".repeat(40));
		assert!(rebuild_spec_from_provenance(&bad_rev).is_none());
		let mut valid_rev = bad_rev;
		valid_rev.revision = Some("0123456789abcdef0123456789abcdef01234567".to_owned());
		assert_eq!(
			rebuild_spec_from_provenance(&valid_rev)
				.unwrap()
				.driver
				.as_deref(),
			Some("cargo-build-sbf")
		);
		valid_rev.driver = Some("solana-verify".to_owned());
		assert_eq!(
			rebuild_spec_from_provenance(&valid_rev).unwrap().driver,
			None
		);

		// is_hex_sha256 exact length & character boundaries.
		assert!(is_hex_sha256(&"0123456789abcdef".repeat(4)));
		assert!(!is_hex_sha256(&"a".repeat(63)));
		assert!(!is_hex_sha256(&"a".repeat(65)));
		assert!(!is_hex_sha256(&"G".repeat(64)));

		// verify_checked_out_revision match and mismatch.
		assert!(verify_checked_out_revision("abc", "abc").is_ok());
		assert!(matches!(
			verify_checked_out_revision("abc", "def"),
			Err(VerifyProgramError::RebuildFailed {
				step: "git-rev-parse",
				..
			})
		));

		// read_attestation_file on a directory hits read_to_end IO error; exact 4 MiB JSON hits size boundary.
		assert!(matches!(
			read_attestation_file(dir.path()),
			Err(VerifyProgramError::ReadAttestation { .. })
		));
		let exact_4mib = dir.path().join("exact-4mib.json");
		let mut exact_bytes = b"{\"broken\":true}".to_vec();
		exact_bytes.resize(MAX_ATTESTATION_BYTES as usize, b' ');
		fs::write(&exact_4mib, &exact_bytes).unwrap();
		// Exact 4 MiB passes size check and fails at schema/v1 parse (not AttestationTooLarge!).
		assert!(matches!(
			read_attestation_file(&exact_4mib),
			Err(VerifyProgramError::InvalidAttestation { .. })
		));

		// Unknown driver + None builder_image/driver_version/sbpf_arch fallback paths.
		let mut custom_prov = provenance_from_pmp(
			&ParsedPmpWitness {
				pda: prog,
				program: prog,
				authority: None,
				canonical: true,
				mutable: false,
				witness: make_witness(&prog, &hash),
			},
			true,
		);
		custom_prov.driver = Some("custom-compiler".to_owned());
		custom_prov.driver_version = None;
		custom_prov.builder_image = None;
		custom_prov.sbpf_arch = None;
		let catalog = crate::verify_toolchains::builtin_toolchain_catalog();
		let tc_custom = build_toolchain_dimension(Some(&custom_prov), &catalog);
		assert_eq!(tc_custom.driver, "unknown");
		assert_eq!(tc_custom.status, ToolchainStatus::CatalogPinned);
		let repro_custom = build_independent_reproduction(
			&prog.to_string(),
			"mainnet",
			&hash,
			Some(&custom_prov),
			&tc_custom,
		);
		assert!(!repro_custom.requires_pina);
		assert!(repro_custom.docker_command.is_some());

		// Upgradeable program with missing canonical PMP AND missing otter-verify PDA (Ok(None) fallback).
		let auth_fb = Address::new_from_array([25_u8; 32]);
		let (p_rpc_fb, pd_rpc_fb) = make_upgradeable_program_rpc(&pd, Some(&auth_fb), &elf);
		let (url_fb, h_fb) = spawn_mock_rpc(vec![p_rpc_fb, pd_rpc_fb, null_rpc(), null_rpc()]);
		let mut opts_fb =
			VerifyProgramOptions::new(prog.to_string(), false, url_fb.parse().unwrap());
		opts_fb.mode = VerdictMode::Attestation;
		let v_fb =
			verify_program_with_executor(&opts_fb, Duration::from_secs(5), &mock_fail).unwrap();
		h_fb.join().unwrap();
		assert_eq!(v_fb.overall, VerdictOverall::Unverified);
		assert_eq!(v_fb.dimensions.provenance.status, ProvenanceStatus::None);

		// Missing git binary hits run_git spawn error (`rebuild_io_error`).
		let missing_git_spec = RebuildSpec {
			repository: "file:///nonexistent".to_owned(),
			revision: "a".repeat(40),
			workspace_path: ".".to_owned(),
			program_path: ".".to_owned(),
			library_name: "demo".to_owned(),
			features: Vec::new(),
			default_features: true,
			compact: false,
			driver: None,
			agave_version: None,
			platform_tools_version: None,
			sbpf_arch: None,
			builder_image: None,
		};
		assert!(matches!(
			execute_git_hermetic_rebuild(
				"definitely-missing-git-bin",
				&missing_git_spec,
				&closed_opts
			),
			Err(VerifyProgramError::RebuildFailed {
				step: "git-init",
				..
			})
		));

		// Real NativeRebuildExecutor against a local Git repository (exercises git init/remote/fetch/checkout/rev-parse/project-discover + full build_native success & failure!).
		let src_repo = dir.path().join("local-repo");
		fs::create_dir_all(&src_repo).unwrap();
		fs::write(src_repo.join("README.md"), b"hello\n").unwrap();
		let run = |args: &[&str]| {
			let mut command = Command::new("git");
			command
				.args(args)
				.current_dir(&src_repo)
				// Git exports its local environment to hooks so a hook can find
				// the repository it was invoked for. These commands create and
				// inspect a foreign repository, so that inherited state must not
				// apply; `git help hooks` prescribes clearing it.
				.env("GIT_AUTHOR_NAME", "test")
				.env("GIT_AUTHOR_EMAIL", "test@example.com")
				.env("GIT_COMMITTER_NAME", "test")
				.env("GIT_COMMITTER_EMAIL", "test@example.com");
			sanitize_git_environment(&mut command);
			let out = command.output().unwrap();
			assert!(
				out.status.success(),
				"{args:?}: {}",
				String::from_utf8_lossy(&out.stderr)
			);
			String::from_utf8_lossy(&out.stdout).trim().to_owned()
		};
		run(&["init", "--quiet"]);
		run(&["add", "README.md"]);
		run(&["commit", "--quiet", "-m", "init"]);
		let rev_no_cargo = run(&["rev-parse", "HEAD"]);

		let spec = RebuildSpec {
			repository: format!("file://{}", src_repo.display()),
			revision: rev_no_cargo,
			workspace_path: ".".to_owned(),
			program_path: ".".to_owned(),
			library_name: "demo_prog".to_owned(),
			features: Vec::new(),
			default_features: true,
			compact: false,
			driver: None,
			agave_version: None,
			platform_tools_version: None,
			sbpf_arch: None,
			builder_image: None,
		};
		// Missing Cargo.toml -> fails cleanly at project-discover.
		assert!(matches!(
			NativeRebuildExecutor.rebuild(&spec, &closed_opts),
			Err(VerifyProgramError::RebuildFailed {
				step: "project-discover",
				..
			})
		));

		// Bad git fetch revision -> fails cleanly at git-fetch.
		let mut bad_fetch = spec.clone();
		bad_fetch.revision = "0".repeat(40);
		assert!(matches!(
			NativeRebuildExecutor.rebuild(&bad_fetch, &closed_opts),
			Err(VerifyProgramError::RebuildFailed {
				step: "git-fetch",
				..
			})
		));

		// Commit a valid minimal nested crate (`programs/demo`) with `Cargo.lock` and exercise BOTH
		// `native-build` failure (bad runtime) and full end-to-end `NativeRebuildExecutor` success!
		let prog_sub = src_repo.join("programs/demo");
		fs::create_dir_all(prog_sub.join("src")).unwrap();
		fs::write(
			src_repo.join("Cargo.toml"),
			"[workspace]\nmembers = [\"programs/demo\"]\nresolver = \"2\"\n",
		)
		.unwrap();
		fs::write(
			prog_sub.join("Cargo.toml"),
			"[package]\nname = \"demo_prog\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
			 [lib]\ncrate-type = [\"cdylib\", \"lib\"]\nname = \"demo_prog\"\n\n\
			 [features]\nbpf-entrypoint = []\n",
		)
		.unwrap();
		fs::write(prog_sub.join("src/lib.rs"), "pub fn ok() {}\n").unwrap();
		fs::write(
			src_repo.join("Cargo.lock"),
			"# This file is automatically @generated by Cargo.\nversion = 4\n\n\
			 [[package]]\nname = \"demo_prog\"\nversion = \"0.1.0\"\n",
		)
		.unwrap();
		run(&["add", "-A"]);
		run(&["commit", "--quiet", "-m", "add demo crate"]);
		let rev_with_crate = run(&["rev-parse", "HEAD"]);

		let nested_spec = RebuildSpec {
			repository: format!("file://{}", src_repo.display()),
			revision: rev_with_crate,
			workspace_path: ".".to_owned(),
			program_path: "programs/demo".to_owned(),
			library_name: "demo_prog".to_owned(),
			features: vec!["bpf-entrypoint".to_owned()],
			default_features: true,
			compact: false,
			driver: Some("cargo-build-sbf".to_owned()),
			agave_version: Some("4.4.2".to_owned()),
			platform_tools_version: Some("v1.58".to_owned()),
			sbpf_arch: Some("v3".to_owned()),
			builder_image: Some("ghcr.io/pina-rs/sbf-builder:v1.58-cbf4.6.0".to_owned()),
		};

		let mut failing_rt_opts = closed_opts.clone();
		failing_rt_opts.container_runtime = Some(OsString::from("definitely-missing-runtime-bin"));
		assert!(matches!(
			NativeRebuildExecutor.rebuild(&nested_spec, &failing_rt_opts),
			Err(VerifyProgramError::RebuildFailed {
				step: "native-build",
				..
			})
		));

		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt as _;
			let fake_rt = dir.path().join("fake-docker.sh");
			let fake_script = r#"#!/bin/sh
if [ "$1" = "image" ] && [ "$2" = "inspect" ]; then
  echo "ghcr.io/pina-rs/sbf-builder@sha256:123456"
  exit 0
fi
if [ "$1" = "run" ]; then
  case "$*" in
    *--no-default-features*) exit 1 ;;
  esac
  for arg in "$@"; do
    case "$arg" in
      *:/target:rw)
        out="${arg%:/target:rw}/deploy"
        mkdir -p "$out"
        printf '\177ELFfake-sbf' > "$out/demo_prog.so"
        ;;
    esac
  done
  exit 0
fi
exit 0
"#;
			fs::write(&fake_rt, fake_script).unwrap();
			fs::set_permissions(&fake_rt, fs::Permissions::from_mode(0o755)).unwrap();

			let mut ok_rt_opts = closed_opts;
			ok_rt_opts.container_runtime = Some(fake_rt.into_os_string());
			let outcome = NativeRebuildExecutor
				.rebuild(&nested_spec, &ok_rt_opts)
				.unwrap();
			assert_eq!(
				outcome.executable_sha256,
				executable_hash_bytes(b"\x7fELFfake-sbf")
			);
			assert!(outcome.hermetic_network_isolated);
			assert!(outcome.build_surface.is_some());
			assert!(outcome.container_runtime.is_some());
		}

		// Render & exit code for Error variant and Buffer target.
		let mut err_verdict = TrustVerdict {
			schema: VERDICT_SCHEMA_URI.to_owned(),
			schema_version: VERDICT_SCHEMA_VERSION.to_owned(),
			overall: VerdictOverall::Error,
			mode: VerdictMode::Rebuild,
			cluster: "mainnet".to_owned(),
			target: VerdictTarget {
				address: prog.to_string(),
				is_buffer: true,
				loader: "bpf_loader_upgradeable_buffer".to_owned(),
				programdata_address: None,
				deployed_slot: None,
			},
			dimensions: VerdictDimensions {
				bytecode: BytecodeDimension {
					status: BytecodeStatus::Unverified,
					on_chain_sha256: hash,
					rebuilt_sha256: None,
					attested_sha256: None,
					size_bytes: 96,
					trimmed_size_bytes: 65,
					sbpf_version: 3,
				},
				authority: AuthorityDimension {
					status: AuthorityStatus::Immutable,
					mutable: false,
					upgrade_authority: None,
				},
				provenance: ProvenanceDimension {
					status: ProvenanceStatus::None,
					source: ProvenanceSource::None,
					pda_address: None,
					uploader: None,
					repository: None,
					revision: None,
					source_tree_sha256: None,
					cargo_lock_sha256: None,
					witness_count: 0,
					witnesses: Vec::new(),
				},
				toolchain: ToolchainDimension {
					status: ToolchainStatus::Unverified,
					driver: "unknown".to_owned(),
					driver_version: None,
					agave_version: None,
					platform_tools_version: None,
					platform_tools_sha256: None,
					sbpf_arch: None,
					rust_version: None,
					builder_image: None,
				},
				build_surface: unavailable_build_surface(),
				reproducibility: ReproducibilityDimension {
					status: ReproducibilityStatus::NotRebuilt,
					hermetic_network_isolated: false,
					container_runtime: None,
					rebuild_duration_ms: None,
				},
			},
			independent_reproduction: IndependentReproduction {
				requires_pina: false,
				steps: vec!["echo step".to_owned()],
				docker_command: None,
				verify_hash_command: None,
			},
			diagnostics: Vec::new(),
		};
		assert_eq!(verdict_exit_code(&err_verdict), 1);
		let rendered_err = render_trust_verdict_text(&err_verdict);
		assert!(rendered_err.contains("Trust Verdict: ERROR"));
		assert!(rendered_err.contains("Buffer    "));
		err_verdict.mode = VerdictMode::Attestation;
		assert!(render_trust_verdict_text(&err_verdict).contains("Mode      attestation"));
	}

	#[test]
	fn hardens_paths_urls_attestation_precedence_and_reproduction_commands() {
		assert!(is_safe_relative_repo_path("."));
		assert!(is_safe_relative_repo_path("programs/demo"));
		assert!(!is_safe_relative_repo_path(""));
		assert!(!is_safe_relative_repo_path("../escape"));
		assert!(!is_safe_relative_repo_path("/etc/passwd"));
		assert!(!is_safe_relative_repo_path("programs\\demo"));

		assert!(is_safe_library_name("demo_prog-1"));
		assert!(is_safe_library_name(&"a".repeat(128)));
		assert!(!is_safe_library_name(""));
		assert!(!is_safe_library_name(&"a".repeat(129)));
		assert!(!is_safe_library_name("bad\"quote"));

		let dir = tempfile::tempdir().unwrap();
		let elf = make_valid_elf(0x77);
		let hash = executable_hash_bytes(&elf);
		let prog = Address::new_from_array([30_u8; 32]);
		let pd = Address::new_from_array([31_u8; 32]);
		let (prog_rpc, pd_rpc) = make_upgradeable_program_rpc(&pd, None, &elf);
		let dummy_opts = VerifyProgramOptions::new(
			prog.to_string(),
			false,
			Cluster::from_str("mainnet").unwrap(),
		);

		// execute_git_hermetic_rebuild rejects traversal in either workspace_path or program_path.
		let base_spec = RebuildSpec {
			repository: "https://github.com/pina-rs/pina".to_owned(),
			revision: "0123456789abcdef0123456789abcdef01234567".to_owned(),
			workspace_path: ".".to_owned(),
			program_path: "programs/demo".to_owned(),
			library_name: "demo".to_owned(),
			features: Vec::new(),
			default_features: true,
			compact: false,
			driver: None,
			agave_version: None,
			platform_tools_version: None,
			sbpf_arch: None,
			builder_image: None,
		};
		let mut compact_witness = make_witness(&prog, &hash);
		compact_witness.compact = true;
		let compact_parsed = ParsedPmpWitness {
			pda: prog,
			program: prog,
			authority: None,
			canonical: true,
			mutable: false,
			witness: compact_witness,
		};
		let compact_prov = provenance_from_pmp(&compact_parsed, true);
		assert!(compact_prov.compact);
		let compact_spec = rebuild_spec_from_provenance(&compact_prov).unwrap();
		assert!(compact_spec.compact);
		let compact_repro = build_independent_reproduction(
			&prog.to_string(),
			"mainnet",
			&hash,
			Some(&compact_prov),
			&ToolchainDimension {
				status: ToolchainStatus::Unverified,
				driver: "cargo-build-sbf".to_owned(),
				driver_version: Some("4.6.0".to_owned()),
				agave_version: Some("4.4.2".to_owned()),
				platform_tools_version: Some("v1.58".to_owned()),
				platform_tools_sha256: None,
				sbpf_arch: Some("v3".to_owned()),
				rust_version: None,
				builder_image: Some("ghcr.io/pina-rs/sbf-builder:v1.58-cbf4.6.0".to_owned()),
			},
		);
		assert!(compact_repro.steps.iter().any(|step| {
			step.contains("CARGO_PROFILE_RELEASE_PANIC=abort")
				&& step.contains(crate::build::COMPACT_RUSTFLAGS)
		}));
		let mut bad_ws_spec = base_spec.clone();
		bad_ws_spec.workspace_path = "../outside".to_owned();
		assert!(matches!(
			execute_git_hermetic_rebuild("git", &bad_ws_spec, &dummy_opts),
			Err(VerifyProgramError::RebuildFailed {
				step: "validate-paths",
				..
			})
		));
		let mut bad_prog_spec = base_spec;
		bad_prog_spec.program_path = "/tmp/escape".to_owned();
		assert!(matches!(
			execute_git_hermetic_rebuild("git", &bad_prog_spec, &dummy_opts),
			Err(VerifyProgramError::RebuildFailed {
				step: "validate-paths",
				..
			})
		));

		// rebuild_spec_from_provenance rejects non-HTTPS repositories and unsafe paths.
		let base_prov = provenance_from_pmp(
			&ParsedPmpWitness {
				pda: prog,
				program: prog,
				authority: None,
				canonical: true,
				mutable: false,
				witness: make_witness(&prog, &hash),
			},
			true,
		);
		let mut file_repo_prov = base_prov.clone();
		file_repo_prov.repository = Some("file:///tmp/evil".to_owned());
		assert!(rebuild_spec_from_provenance(&file_repo_prov).is_none());

		let mut flag_repo_prov = base_prov.clone();
		flag_repo_prov.repository = Some("--upload-pack=evil".to_owned());
		assert!(rebuild_spec_from_provenance(&flag_repo_prov).is_none());

		let mut bad_ws_prov = base_prov.clone();
		bad_ws_prov.workspace_path = "../outside".to_owned();
		assert!(rebuild_spec_from_provenance(&bad_ws_prov).is_none());

		let mut bad_pp_prov = base_prov.clone();
		bad_pp_prov.program_path = "/etc/passwd".to_owned();
		assert!(rebuild_spec_from_provenance(&bad_pp_prov).is_none());

		// Unsafe library_name suppresses verify_hash_command to prevent shell/python injection.
		let mut unsafe_lib_prov = base_prov;
		unsafe_lib_prov.library_name = "evil\"); __import__('os').system('id')#".to_owned();
		let catalog = crate::verify_toolchains::builtin_toolchain_catalog();
		let tc = build_toolchain_dimension(Some(&unsafe_lib_prov), &catalog);
		let repro = build_independent_reproduction(
			&prog.to_string(),
			"mainnet",
			&hash,
			Some(&unsafe_lib_prov),
			&tc,
		);
		assert!(repro.verify_hash_command.is_none());

		// read_attestation_file enforces build-record v2 subject/executableHash consistency.
		let make_v2_doc = |exec_hash: &str, subjects: Value| {
			json!({
				"$schema": crate::verify_schema::BUILD_RECORD_SCHEMA_URI,
				"schemaVersion": "2.0.0",
				"_type": IN_TOTO_STATEMENT_TYPE,
				"subject": subjects,
				"predicateType": crate::verify_builder::PINA_SBF_PREDICATE_TYPE,
				"predicate": {
					"buildType": crate::verify_builder::PINA_SBF_BUILD_TYPE,
					"builderId": "https://pina.rs/builders/pina-cli@0.25.1",
					"builderImage": "ghcr.io/pina-rs/sbf-builder:v1.58-cbf4.6.0",
					"containerRuntime": "docker",
					"platform": "linux/amd64",
					"network": "none",
					"readOnlyRootfs": true,
					"capDropAll": true,
					"noNewPrivileges": true,
					"sourceDateEpoch": "0"
				},
				"packageName": "demo",
				"libraryName": "demo",
				"executableHash": exec_hash,
				"build": {
					"mountPath": ".",
					"workspacePath": ".",
					"programPath": ".",
					"libraryName": "demo",
					"features": [],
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
					"platformToolsSha256": null,
					"sbpfArch": "v3",
					"rustVersion": "1.95.0",
					"builderImage": "ghcr.io/pina-rs/sbf-builder:v1.58-cbf4.6.0"
				},
				"buildTimeAudit": null,
				"reproduce": null,
				"diagnostics": []
			})
		};

		let cases = [
			("empty-subjects.json", hash.as_str(), json!([])),
			(
				"two-subjects.json",
				hash.as_str(),
				json!([
					{ "name": "a.so", "digest": { "sha256": hash } },
					{ "name": "b.so", "digest": { "sha256": hash } }
				]),
			),
			(
				"mismatched-subject.json",
				hash.as_str(),
				json!([{ "name": "demo.so", "digest": { "sha256": "f".repeat(64) } }]),
			),
			(
				"bad-hex-hash.json",
				"not-a-sha256",
				json!([{ "name": "demo.so", "digest": { "sha256": "not-a-sha256" } }]),
			),
		];
		for (name, exec_hash, subjects) in cases {
			let path = dir.path().join(name);
			let doc = make_v2_doc(exec_hash, subjects);
			fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
			assert!(
				matches!(
					read_attestation_file(&path),
					Err(VerifyProgramError::InvalidAttestation { .. })
				),
				"expected InvalidAttestation for {name}"
			);
		}

		// Explicit --attestation takes precedence over on-chain canonical PMP (both matching & differing hashes).
		let canon_bytes = make_pmp_bytes(&prog, None, true, &make_witness(&prog, &hash));
		let failing_exec = MockRebuildExecutor {
			response: Err("unused"),
		};

		let matching_att_path = dir.path().join("att-match.json");
		let matching_doc = make_v2_doc(
			&hash,
			json!([{ "name": "demo.so", "digest": { "sha256": hash } }]),
		);
		fs::write(
			&matching_att_path,
			serde_json::to_vec(&matching_doc).unwrap(),
		)
		.unwrap();
		let (url_m, hm) = spawn_mock_rpc(vec![
			prog_rpc.clone(),
			pd_rpc.clone(),
			account_rpc(PMP_PROGRAM_ID, &canon_bytes),
		]);
		let ext_vsa_path = dir.path().join("ext.vsa.json");
		let mut opts_m = VerifyProgramOptions::new(prog.to_string(), false, url_m.parse().unwrap());
		opts_m.mode = VerdictMode::Attestation;
		opts_m.attestation = Some(matching_att_path);
		opts_m.emit_vsa = Some(ext_vsa_path.clone());
		let vm =
			verify_program_with_executor(&opts_m, Duration::from_secs(5), &failing_exec).unwrap();
		hm.join().unwrap();
		assert_eq!(vm.overall, VerdictOverall::PartiallyVerified);
		assert_eq!(
			vm.dimensions.provenance.status,
			ProvenanceStatus::ExternalBundle
		);
		assert!(
			vm.diagnostics
				.iter()
				.any(|d| d.contains("alongside matching"))
		);
		let ext_vsa: Value =
			serde_json::from_str(&fs::read_to_string(&ext_vsa_path).unwrap()).unwrap();
		assert_eq!(ext_vsa["predicate"]["verificationResult"], "PASSED");
		assert_eq!(
			ext_vsa["predicate"]["verifiedLevels"],
			json!(["SOLANA_IMMUTABLE_PROGRAM"])
		);

		let diff_hash = "c".repeat(64);
		let diff_att_path = dir.path().join("att-diff.json");
		let diff_doc = make_v2_doc(
			&diff_hash,
			json!([{ "name": "demo.so", "digest": { "sha256": diff_hash } }]),
		);
		fs::write(&diff_att_path, serde_json::to_vec(&diff_doc).unwrap()).unwrap();
		let (url_d, hd) = spawn_mock_rpc(vec![
			prog_rpc,
			pd_rpc,
			account_rpc(PMP_PROGRAM_ID, &canon_bytes),
		]);
		let mut opts_d = VerifyProgramOptions::new(prog.to_string(), false, url_d.parse().unwrap());
		opts_d.mode = VerdictMode::Attestation;
		opts_d.attestation = Some(diff_att_path);
		let vd =
			verify_program_with_executor(&opts_d, Duration::from_secs(5), &failing_exec).unwrap();
		hd.join().unwrap();
		assert_eq!(vd.overall, VerdictOverall::Mismatch);
		assert_eq!(
			vd.dimensions.provenance.status,
			ProvenanceStatus::ExternalBundle
		);
		assert!(
			vd.diagnostics
				.iter()
				.any(|d| d.contains("overrides on-chain canonical"))
		);
	}

	#[test]
	fn post_quantum_authority_diagnostic_flags_on_curve_and_skips_pda_or_immutable() {
		assert_eq!(post_quantum_authority_diagnostic(None), None);

		let program = Address::from_str_const(PMP_PROGRAM_ID);
		let (pda, _) = Address::find_program_address(&[b"gov"], &program);
		assert!(!pda.is_on_curve());
		assert_eq!(post_quantum_authority_diagnostic(Some(pda)), None);

		let key = SigningKey::from_bytes(&[7u8; 32]);
		let eoa = Address::new_from_array(key.verifying_key().to_bytes());
		assert!(eoa.is_on_curve());
		let msg = post_quantum_authority_diagnostic(Some(eoa))
			.expect("on-curve Ed25519 authority must emit PQ diagnostic");
		assert!(msg.contains("on-curve Ed25519"));
		assert!(msg.contains("Ed25519-PoKoS"));
		assert!(msg.contains("RFC 8032"));

		// Verify the end-to-end verdict surfaces the PQ diagnostic for an on-curve EOA.
		let elf = make_valid_elf(0x33);
		let pd = Address::new_from_array([0x44; 32]);
		let (prog_rpc, pd_rpc) = make_upgradeable_program_rpc(&pd, Some(&eoa), &elf);
		let (url, handle) = spawn_mock_rpc(vec![prog_rpc, pd_rpc, null_rpc(), null_rpc()]);
		let mut opts = VerifyProgramOptions::new(program.to_string(), false, url.parse().unwrap());
		opts.mode = VerdictMode::Attestation;
		let exec = MockRebuildExecutor {
			response: Err("unused"),
		};
		let verdict = verify_program_with_executor(&opts, Duration::from_secs(5), &exec).unwrap();
		handle.join().unwrap();
		assert!(
			verdict
				.diagnostics
				.iter()
				.any(|diag| diag.contains("on-curve Ed25519") && diag.contains("Ed25519-PoKoS")),
			"expected PQ authority diagnostic in verdict: {:?}",
			verdict.diagnostics
		);
	}
}
