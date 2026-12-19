//! Safe planning and execution for `pina deploy`.

mod identity;
mod publication;

use std::ffi::OsStr;
use std::ffi::OsString;
use std::fmt;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::io::BufRead;
use std::io::Read;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;

use ed25519_dalek::SigningKey;
use serde::Serialize;
use serde::Serializer;
use sha2::Digest as _;
use sha2::Sha256;
use thiserror::Error;
use url::Host;
use url::Url;

use crate::project::Project;
use crate::rehearse::CandidateRehearsal;
use crate::rehearse::RehearsalReport;
use crate::rehearse::RehearseCluster;
use crate::rehearse::RehearseError;
use crate::rehearse::RehearseNetwork;

const LOCALNET_URL: &str = "http://127.0.0.1:8899";
const DEVNET_URL: &str = "https://api.devnet.solana.com";
const TESTNET_URL: &str = "https://api.testnet.solana.com";
const MAINNET_URL: &str = "https://api.mainnet.solana.com";
const MAX_KEYPAIR_FILE_BYTES: u64 = 4 * 1024;
const BPF_LOADER_UPGRADEABLE_ID: &str = "BPFLoaderUpgradeab1e11111111111111111111111";
const RENT_SYSVAR_ID: &str = "SysvarRent111111111111111111111111111111111";
const CLOCK_SYSVAR_ID: &str = "SysvarC1ock11111111111111111111111111111111";
/// Canonical base64 encoding of `BPFLoaderUpgradeable::Upgrade` (`3u32.to_le_bytes()`).
const BPF_UPGRADE_INSTRUCTION_DATA_BASE64: &str = "AwAAAA==";

/// A named Solana cluster or an explicit RPC endpoint.
#[derive(Clone, Eq, PartialEq)]
pub enum DeploymentTarget {
	/// A well-known Solana cluster.
	Cluster(Cluster),
	/// A caller-supplied RPC endpoint.
	RpcUrl(String),
}

impl fmt::Debug for DeploymentTarget {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Self::Cluster(cluster) => formatter.debug_tuple("Cluster").field(cluster).finish(),
			Self::RpcUrl(url) => {
				formatter
					.debug_tuple("RpcUrl")
					.field(&redact_rpc_for_diagnostic(url))
					.finish()
			}
		}
	}
}

impl DeploymentTarget {
	/// Parse the value accepted by `pina deploy --cluster`.
	#[must_use]
	pub fn from_cluster_arg(value: &str) -> Self {
		match value {
			"localnet" => Self::Cluster(Cluster::Localnet),
			"devnet" => Self::Cluster(Cluster::Devnet),
			"testnet" => Self::Cluster(Cluster::Testnet),
			"mainnet" | "mainnet-beta" => Self::Cluster(Cluster::MainnetBeta),
			url => Self::RpcUrl(url.to_owned()),
		}
	}
}

/// Well-known Solana deployment clusters.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Cluster {
	/// A validator running on the local machine.
	Localnet,
	/// Solana devnet.
	Devnet,
	/// Solana testnet.
	Testnet,
	/// Solana mainnet beta.
	MainnetBeta,
}

impl Cluster {
	fn name(self) -> &'static str {
		match self {
			Self::Localnet => "localnet",
			Self::Devnet => "devnet",
			Self::Testnet => "testnet",
			Self::MainnetBeta => "mainnet-beta",
		}
	}

	fn rpc_url(self) -> &'static str {
		match self {
			Self::Localnet => LOCALNET_URL,
			Self::Devnet => DEVNET_URL,
			Self::Testnet => TESTNET_URL,
			Self::MainnetBeta => MAINNET_URL,
		}
	}
}

/// Where a deployment takes the program address from.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProgramAddress {
	/// The conventional `target/deploy/<library>-keypair.json` program keypair.
	ConventionalKeypair,
	/// An explicit program keypair.
	Keypair(PathBuf),
	/// The source's declared program ID, without reading any program keypair.
	///
	/// Only an upgrade can use it: the program must already be deployed, because
	/// a first deployment has to be signed by the program keypair and the Solana
	/// CLI rejects one without it. Automation that upgrades a program never has
	/// to hold the key that controls its address on other clusters.
	DeclaredId,
}

/// How a deployment specifies its upgrade authority.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UpgradeAuthority {
	/// A local 64-byte Solana keypair JSON file (EOA signer).
	Keypair(PathBuf),
	/// A base58 public key address (for example an off-curve PDA multisig or
	/// governance vault) with no private key file on disk.
	Address(String),
}

impl UpgradeAuthority {
	/// Parse `--upgrade-authority`: an existing path is treated as a keypair
	/// file, a bare valid base58 Solana address without an existing file is
	/// treated as an address-only authority (such as a PDA), and everything else
	/// falls through as a keypair path so missing-file diagnostics stay clear.
	#[must_use]
	pub fn from_cli_arg(value: &str) -> Self {
		let path = Path::new(value);
		if path.exists() {
			return Self::Keypair(path.to_path_buf());
		}

		if value.parse::<solana_address::Address>().is_ok() {
			return Self::Address(value.to_owned());
		}

		Self::Keypair(path.to_path_buf())
	}
}

/// Inputs used to resolve a deployment plan.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeploymentRequest {
	/// Project directory or a directory below it.
	pub project: PathBuf,
	/// Explicit existing SBF artifact, if conventional discovery is not desired.
	pub program: Option<PathBuf>,
	/// Source of the program address.
	pub program_address: ProgramAddress,
	/// Upgrade-authority keypair file or bare base58 public key address.
	pub upgrade_authority: UpgradeAuthority,
	/// Required deployment fee-payer keypair.
	pub payer: PathBuf,
	/// Explicit cluster or RPC target.
	pub target: DeploymentTarget,
	/// Stage the artifact in a program buffer (`solana program write-buffer`)
	/// instead of invoking `solana program deploy` directly.
	pub buffer_only: bool,
	/// Permanently revoke the upgrade authority (`solana program set-upgrade-authority --final`)
	/// immediately after deployment.
	pub immutable: bool,
	/// Operator-supplied command that replaces `solana program deploy`.
	pub remote_command: Option<String>,
}

/// A command that will be executed as part of a deployment.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CommandPlan {
	/// Executable selected by Pina.
	pub program: String,
	/// Arguments passed directly to the executable without a shell.
	pub args: Vec<String>,
	/// Extra environment variables the executable receives.
	pub env: Vec<(String, String)>,
}

/// One ordered account meta in a governance `BPFLoaderUpgradeable::Upgrade` proposal.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct UpgradeProposalAccount {
	/// Account role required by the upgradeable loader.
	pub role: &'static str,
	/// Base58 address, or `<BUFFER_PUBKEY>` filled in after `write-buffer`.
	pub address: String,
	/// Whether the instruction writes to this account.
	pub writable: bool,
	/// Whether the account must sign the governance transaction.
	pub signer: bool,
}

/// Ready-to-propose `BPFLoaderUpgradeable::Upgrade` instruction template for
/// `--buffer-only` governance/multisig upgrades.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct UpgradeProposalPlan {
	/// Upgradeable BPF loader program ID (`BPFLoaderUpgradeab1e11111111111111111111111`).
	pub program_id: &'static str,
	/// Base64-encoded `BPFLoaderUpgradeable::Upgrade` instruction data (`3u32` LE = `"AwAAAA=="`).
	pub instruction_data_base64: &'static str,
	/// Exact ordered account list required by `BPFLoaderUpgradeable::Upgrade`.
	pub accounts: Vec<UpgradeProposalAccount>,
}

pub(crate) fn build_upgrade_proposal_plan(
	program_id: &str,
	buffer_address: &str,
	spill_address: &str,
	authority_address: &str,
) -> Option<UpgradeProposalPlan> {
	let program = program_id.parse::<solana_address::Address>().ok()?;
	let loader = solana_address::Address::from_str_const(BPF_LOADER_UPGRADEABLE_ID);
	let (program_data, _) =
		solana_address::Address::find_program_address(&[program.as_ref()], &loader);

	Some(UpgradeProposalPlan {
		program_id: BPF_LOADER_UPGRADEABLE_ID,
		instruction_data_base64: BPF_UPGRADE_INSTRUCTION_DATA_BASE64,
		accounts: vec![
			UpgradeProposalAccount {
				role: "program_data",
				address: program_data.to_string(),
				writable: true,
				signer: false,
			},
			UpgradeProposalAccount {
				role: "program",
				address: program_id.to_owned(),
				writable: true,
				signer: false,
			},
			UpgradeProposalAccount {
				role: "buffer",
				address: buffer_address.to_owned(),
				writable: true,
				signer: false,
			},
			UpgradeProposalAccount {
				role: "spill",
				address: spill_address.to_owned(),
				writable: true,
				signer: false,
			},
			UpgradeProposalAccount {
				role: "rent",
				address: RENT_SYSVAR_ID.to_owned(),
				writable: false,
				signer: false,
			},
			UpgradeProposalAccount {
				role: "clock",
				address: CLOCK_SYSVAR_ID.to_owned(),
				writable: false,
				signer: false,
			},
			UpgradeProposalAccount {
				role: "authority",
				address: authority_address.to_owned(),
				writable: false,
				signer: true,
			},
		],
	})
}

/// Complete, immutable deployment plan.
#[derive(Clone, Eq, PartialEq)]
pub struct DeploymentPlan {
	project_root: String,
	program_dir: String,
	library_name: String,
	program: String,
	program_keypair: Option<String>,
	upgrade_authority: String,
	upgrade_authority_pubkey: String,
	upgrade_authority_is_address: bool,
	buffer_only: bool,
	immutable: bool,
	payer: String,
	payer_pubkey: String,
	program_id: String,
	target: ResolvedTarget,
	remote_command: Option<String>,
	input_fingerprint: InputFingerprint,
	warnings: Vec<String>,
}

#[derive(Clone, Eq, PartialEq)]
struct InputFingerprint {
	program: [u8; 32],
	program_keypair: Option<[u8; 32]>,
	upgrade_authority: [u8; 32],
	payer: [u8; 32],
}

struct DeploymentInputSnapshot {
	_directory: tempfile::TempDir,
	program: String,
	program_keypair: Option<String>,
	upgrade_authority: String,
	payer: String,
}

/// Builder for the private directory that holds the deployment input copies.
///
/// Keypair copies are already `0600`, but an owner-only directory also keeps
/// other local users from listing or racing the snapshot's file names.
fn snapshot_directory_builder() -> tempfile::Builder<'static, 'static> {
	let mut builder = tempfile::Builder::new();
	builder.prefix("pina-deploy-");
	#[cfg(unix)]
	{
		use std::os::unix::fs::PermissionsExt;
		builder.permissions(fs::Permissions::from_mode(0o700));
	}
	builder
}

impl DeploymentInputSnapshot {
	fn capture(plan: &DeploymentPlan) -> Result<Self, DeployError> {
		plan.revalidate()?;
		let directory = deployment_snapshot_directory(
			plan.project_root(),
			snapshot_directory_builder().tempdir(),
		)?;
		let program_path = snapshot_input(
			Path::new(plan.program()),
			&directory.path().join("program.so"),
			"program",
		)?;
		let program_keypair_path = match plan.program_keypair() {
			Some(path) => {
				let snapshot = snapshot_input(
					Path::new(path),
					&directory.path().join("program-keypair.json"),
					"program keypair",
				)?;
				Some(snapshot)
			}
			None => None,
		};
		let (upgrade_authority_snapshot, authority_digest) = if plan.upgrade_authority_is_address {
			(
				plan.upgrade_authority().to_owned(),
				Sha256::digest(plan.upgrade_authority().as_bytes()).into(),
			)
		} else {
			let upgrade_authority_path = snapshot_input(
				Path::new(plan.upgrade_authority()),
				&directory.path().join("upgrade-authority.json"),
				"upgrade authority",
			)?;
			protect_snapshot_keypair(&upgrade_authority_path, "upgrade authority")?;
			validate_keypair(&upgrade_authority_path, "upgrade authority")?;
			(
				path_string(&upgrade_authority_path, "upgrade authority snapshot")?,
				file_digest(&upgrade_authority_path, "upgrade authority")?,
			)
		};
		let payer_path = snapshot_input(
			Path::new(plan.payer()),
			&directory.path().join("payer.json"),
			"fee payer",
		)?;
		if let Some(path) = &program_keypair_path {
			protect_snapshot_keypair(path, "program keypair")?;
		}
		protect_snapshot_keypair(&payer_path, "fee payer")?;

		let program_keypair = ProgramKeypairFile::read_optional(program_keypair_path.as_deref())?;
		validate_keypair(&payer_path, "fee payer")?;
		let fingerprint = InputFingerprint {
			program: file_digest(&program_path, "program")?,
			program_keypair: program_keypair.as_ref().map(|keypair| keypair.digest),
			upgrade_authority: authority_digest,
			payer: file_digest(&payer_path, "fee payer")?,
		};
		let keypair_program_id = program_keypair
			.as_ref()
			.map(|keypair| keypair.program_id.as_str());

		validate_snapshot_matches_plan(plan, keypair_program_id, &fingerprint)?;

		let program_keypair_snapshot = match &program_keypair_path {
			Some(path) => Some(path_string(path, "program keypair snapshot")?),
			None => None,
		};

		Ok(Self {
			program: path_string(&program_path, "program snapshot")?,
			program_keypair: program_keypair_snapshot,
			upgrade_authority: upgrade_authority_snapshot,
			payer: path_string(&payer_path, "fee payer snapshot")?,
			_directory: directory,
		})
	}

	fn commands(&self, plan: &DeploymentPlan) -> Vec<CommandPlan> {
		match &plan.remote_command {
			Some(command) => {
				let facts = DeploymentFacts {
					program: &self.program,
					program_id: plan.program_id(),
					program_keypair: self.program_keypair.as_deref(),
					upgrade_authority: &self.upgrade_authority,
					payer: &self.payer,
					rpc_url: plan.rpc_url(),
					cluster: &plan.target.cluster,
				};
				vec![override_command(&facts, command)]
			}
			None if plan.buffer_only => {
				vec![write_buffer_command(
					&self.program,
					&self.payer,
					plan.rpc_url(),
				)]
			}
			None => {
				let mut commands = vec![deploy_command(
					&self.program,
					self.program_keypair.as_deref().unwrap_or(plan.program_id()),
					&self.upgrade_authority,
					&self.payer,
					plan.rpc_url(),
				)];
				if plan.immutable {
					commands.push(set_upgrade_authority_final_command(
						plan.program_id(),
						&self.upgrade_authority,
						&self.payer,
						plan.rpc_url(),
					));
				}
				commands
			}
		}
	}
}

/// Compare a snapshot with its plan. `keypair_program_id` is the snapshot
/// program keypair's address, or `None` when the plan upgrades by declared ID.
fn validate_snapshot_matches_plan(
	plan: &DeploymentPlan,
	keypair_program_id: Option<&str>,
	fingerprint: &InputFingerprint,
) -> Result<(), DeployError> {
	let keypair_matches = keypair_program_id.is_none_or(|program_id| program_id == plan.program_id);
	if !keypair_matches || fingerprint != &plan.input_fingerprint {
		return Err(DeployError::InputsChanged);
	}

	Ok(())
}

impl DeploymentPlan {
	fn serialize_with_rehearsal<S: Serializer>(
		&self,
		name: &'static str,
		rehearsal: Option<&RehearsalReport>,
		serializer: S,
	) -> Result<S::Ok, S::Error> {
		use serde::ser::SerializeStruct as _;

		let buffer_only = self.buffer_only();
		let immutable = self.immutable();
		let handoff = self.handoff_command();
		let proposal = self.upgrade_proposal();
		let has_warnings = !self.warnings.is_empty();
		let field_count = 11
			+ usize::from(buffer_only)
			+ usize::from(immutable)
			+ usize::from(handoff.is_some())
			+ usize::from(proposal.is_some())
			+ usize::from(has_warnings)
			+ usize::from(rehearsal.is_some());

		let mut state = serializer.serialize_struct(name, field_count)?;
		state.serialize_field("project_root", self.project_root())?;
		state.serialize_field("program", self.program())?;
		state.serialize_field("program_keypair", &self.program_keypair())?;
		state.serialize_field("upgrade_authority", self.upgrade_authority())?;
		if buffer_only {
			state.serialize_field("buffer_only", &true)?;
		}
		if immutable {
			state.serialize_field("immutable", &true)?;
		}
		state.serialize_field("payer", self.payer())?;
		state.serialize_field("program_id", self.program_id())?;
		state.serialize_field("cluster", self.cluster())?;
		state.serialize_field("rpc_url", self.rpc_url())?;
		state.serialize_field("is_local", &self.is_local())?;
		state.serialize_field(
			"requires_mainnet_acknowledgement",
			&self.requires_mainnet_acknowledgement(),
		)?;
		state.serialize_field("commands", &self.commands())?;
		if let Some(handoff) = handoff {
			state.serialize_field("handoff_command", &handoff)?;
		}
		if let Some(proposal) = proposal {
			state.serialize_field("upgrade_proposal", &proposal)?;
		}
		if has_warnings {
			state.serialize_field("warnings", &self.warnings)?;
		}
		if let Some(rehearsal) = rehearsal {
			state.serialize_field("rehearsal", rehearsal)?;
		}
		state.end()
	}
}

impl Serialize for DeploymentPlan {
	fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
	where
		S: Serializer,
	{
		self.serialize_with_rehearsal("DeploymentPlan", None, serializer)
	}
}

impl fmt::Debug for DeploymentPlan {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter
			.debug_struct("DeploymentPlan")
			.field("project_root", &self.project_root())
			.field("program", &self.program())
			.field("program_keypair", &self.program_keypair())
			.field("upgrade_authority", &self.upgrade_authority())
			.field("buffer_only", &self.buffer_only())
			.field("immutable", &self.immutable())
			.field("payer", &self.payer())
			.field("program_id", &self.program_id())
			.field("cluster", &self.cluster())
			.field("rpc_url", &self.rpc_url())
			.field("is_local", &self.is_local())
			.field(
				"requires_mainnet_acknowledgement",
				&self.requires_mainnet_acknowledgement(),
			)
			.field("commands", &self.commands())
			.finish_non_exhaustive()
	}
}

impl DeploymentPlan {
	/// Canonical project root used for discovery and command execution.
	#[must_use]
	pub fn project_root(&self) -> &str {
		&self.project_root
	}

	/// SBF artifact that will be deployed.
	#[must_use]
	pub fn program(&self) -> &str {
		&self.program
	}

	/// SHA-256 captured for the exact program artifact in this plan.
	#[must_use]
	pub const fn program_digest(&self) -> [u8; 32] {
		self.input_fingerprint.program
	}

	/// Keypair defining the program address, or `None` when the plan upgrades
	/// the program deployed at its declared ID without one.
	#[must_use]
	pub fn program_keypair(&self) -> Option<&str> {
		self.program_keypair.as_deref()
	}

	/// Keypair path or base58 public key authorized to upgrade the program.
	#[must_use]
	pub fn upgrade_authority(&self) -> &str {
		&self.upgrade_authority
	}

	/// Whether this plan stages a program buffer (`--buffer-only`) instead of
	/// invoking `solana program deploy` directly.
	#[must_use]
	pub const fn buffer_only(&self) -> bool {
		self.buffer_only
	}

	/// Whether this plan permanently revokes upgrade authority (`--final`) after
	/// deployment.
	#[must_use]
	pub const fn immutable(&self) -> bool {
		self.immutable
	}

	/// Keypair that pays deployment transaction fees.
	#[must_use]
	pub fn payer(&self) -> &str {
		&self.payer
	}

	/// Program address declared by the source and, when the plan has one,
	/// verified against the program keypair.
	#[must_use]
	pub fn program_id(&self) -> &str {
		&self.program_id
	}

	/// Named cluster, or `custom` for an explicit URL.
	#[must_use]
	pub fn cluster(&self) -> &str {
		&self.target.cluster
	}

	/// Exact operator-supplied RPC URL exposed in the plan and Solana CLI arguments.
	#[must_use]
	pub fn rpc_url(&self) -> &str {
		&self.target.rpc_url
	}

	/// Whether the endpoint is a loopback address that identified itself as a
	/// private validator or Surfpool when the plan was prepared.
	#[must_use]
	pub fn is_local(&self) -> bool {
		self.target.policy == TargetPolicy::Local
	}

	/// Whether execution requires the explicit mainnet-risk acknowledgement.
	#[must_use]
	pub fn requires_mainnet_acknowledgement(&self) -> bool {
		self.target.policy == TargetPolicy::MainnetOrUnknown
	}

	/// The cluster a rehearsal of this plan replays traffic from: the same
	/// endpoint the deployment writes to. A custom URL has already passed
	/// deployment's URL checks, and the rehearsal checks it again with the
	/// rules `pina rehearse --rpc-url` applies before Surfpool receives it.
	#[must_use]
	pub fn rehearsal_network(&self) -> RehearseNetwork {
		match self.target.named {
			Some(Cluster::Localnet) => RehearseNetwork::Cluster(RehearseCluster::Localnet),
			Some(Cluster::Devnet) => RehearseNetwork::Cluster(RehearseCluster::Devnet),
			Some(Cluster::Testnet) => RehearseNetwork::Cluster(RehearseCluster::Testnet),
			Some(Cluster::MainnetBeta) => RehearseNetwork::Cluster(RehearseCluster::Mainnet),
			None => RehearseNetwork::RpcUrl(self.target.rpc_url.clone()),
		}
	}

	/// Follow-up authority transfer command template for `--buffer-only` plans.
	#[must_use]
	pub fn handoff_command(&self) -> Option<CommandPlan> {
		if !self.buffer_only {
			return None;
		}

		Some(set_buffer_authority_handoff_command(
			self.upgrade_authority(),
			self.payer(),
			self.rpc_url(),
		))
	}

	/// Governance `BPFLoaderUpgradeable::Upgrade` instruction template for
	/// `--buffer-only` plans, ready to import into a multisig or DAO proposal.
	#[must_use]
	pub fn upgrade_proposal(&self) -> Option<UpgradeProposalPlan> {
		if !self.buffer_only {
			return None;
		}

		build_upgrade_proposal_plan(
			&self.program_id,
			"<BUFFER_PUBKEY>",
			&self.payer_pubkey,
			&self.upgrade_authority_pubkey,
		)
	}

	/// Exact modeled commands derived from the validated plan state.
	#[must_use]
	pub fn commands(&self) -> Vec<CommandPlan> {
		match &self.remote_command {
			Some(command) => {
				let facts = DeploymentFacts {
					program: self.program(),
					program_id: self.program_id(),
					program_keypair: self.program_keypair(),
					upgrade_authority: self.upgrade_authority(),
					payer: self.payer(),
					rpc_url: self.rpc_url(),
					cluster: &self.target.cluster,
				};
				vec![override_command(&facts, command)]
			}
			None if self.buffer_only => {
				vec![write_buffer_command(
					self.program(),
					self.payer(),
					self.rpc_url(),
				)]
			}
			None => {
				let mut commands = vec![deploy_command(
					self.program(),
					self.program_keypair().unwrap_or(self.program_id()),
					self.upgrade_authority(),
					self.payer(),
					self.rpc_url(),
				)];
				if self.immutable {
					commands.push(set_upgrade_authority_final_command(
						self.program_id(),
						self.upgrade_authority(),
						self.payer(),
						self.rpc_url(),
					));
				}
				commands
			}
		}
	}

	/// Recheck every planned deployment input against its captured digest.
	///
	/// Call this after a successful deployment before recording publication so
	/// a concurrently replaced artifact cannot be bound to the receipt.
	pub fn verify_inputs_unchanged(&self) -> Result<(), DeployError> {
		self.revalidate()
	}

	/// Ask a loopback endpoint again which cluster it serves, and refuse one
	/// that answers differently than it did at planning time.
	///
	/// A rehearsal or a slow confirmation can leave minutes between planning
	/// and launch, in which a tunnel can take the validator's port. Call this
	/// after approval and immediately before reserving publication and
	/// starting the deploy program. Other targets make no request.
	pub fn verify_target_unchanged(&self) -> Result<(), DeployError> {
		self.target.verify_unchanged(identity::probe)
	}

	/// Independently verify finalized loader state before recording publication.
	///
	/// A successful deployment child is not evidence that the approved program
	/// exists on the selected cluster. Failure leaves publication pending.
	pub fn verify_publication(&self) -> Result<(), DeployError> {
		publication::verify(self)
	}

	fn revalidate(&self) -> Result<(), DeployError> {
		let program = Path::new(self.program());
		let program_keypair = self.program_keypair().map(Path::new);
		let payer = Path::new(self.payer());
		canonical_file(program, "program", None)?;
		if let Some(program_keypair) = program_keypair {
			canonical_file(program_keypair, "program keypair", Some("program keypair"))?;
		}
		let upgrade_authority_digest = if self.upgrade_authority_is_address {
			Sha256::digest(self.upgrade_authority().as_bytes()).into()
		} else {
			let upgrade_authority = Path::new(self.upgrade_authority());
			canonical_file(
				upgrade_authority,
				"upgrade authority",
				Some("upgrade authority"),
			)?;
			file_digest(upgrade_authority, "upgrade authority")?
		};
		canonical_file(payer, "fee payer", Some("fee payer"))?;
		let current_program_id =
			crate::generate_idl(Path::new(&self.program_dir), Some(&self.library_name))
				.map_err(|error| {
					DeployError::Project {
						path: PathBuf::from(self.project_root()),
						reason: format!("could not revalidate the declared program ID: {error}"),
					}
				})?
				.program
				.public_key;
		let program_keypair = ProgramKeypairFile::read_optional(program_keypair)?;
		let fingerprint = InputFingerprint {
			program: file_digest(program, "program")?,
			program_keypair: program_keypair.as_ref().map(|keypair| keypair.digest),
			upgrade_authority: upgrade_authority_digest,
			payer: file_digest(payer, "fee payer")?,
		};

		if current_program_id != self.program_id
			|| program_keypair.is_some_and(|keypair| keypair.program_id != self.program_id)
			|| fingerprint != self.input_fingerprint
		{
			return Err(DeployError::InputsChanged);
		}

		Ok(())
	}

	/// Render a stable human-readable deployment plan.
	#[must_use]
	pub fn render_text(&self) -> String {
		let mut output = String::new();
		output.push_str("Deployment plan\n");
		let _ = writeln!(
			output,
			"  Project:           {}",
			diagnostic_quote(self.project_root())
		);
		let _ = writeln!(
			output,
			"  Program:           {}",
			diagnostic_quote(self.program())
		);
		match self.program_keypair() {
			Some(program_keypair) => {
				let _ = writeln!(
					output,
					"  Program keypair:   {}",
					diagnostic_quote(program_keypair)
				);
			}
			None => output.push_str("  Program keypair:   none (upgrade by declared program ID)\n"),
		}
		let _ = writeln!(
			output,
			"  Upgrade authority: {}",
			diagnostic_quote(self.upgrade_authority())
		);
		let _ = writeln!(
			output,
			"  Fee payer:         {}",
			diagnostic_quote(self.payer())
		);
		let _ = writeln!(
			output,
			"  Program ID:        {}",
			diagnostic_quote(self.program_id())
		);
		let _ = writeln!(
			output,
			"  Cluster:           {}",
			diagnostic_quote(self.cluster())
		);
		let _ = writeln!(
			output,
			"  RPC URL:           {}",
			diagnostic_quote(self.rpc_url())
		);
		output.push_str("  Commands:\n");

		for command in self.commands() {
			output.push_str("    ");
			output.push_str(&diagnostic_quote(&command.program));

			for arg in command.args {
				output.push(' ');
				output.push_str(&diagnostic_quote(&arg));
			}

			output.push('\n');
		}

		if let Some(handoff) = self.handoff_command() {
			output.push_str("  Next step (transfer buffer authority before governance upgrade):\n");
			output.push_str("    ");
			output.push_str(&diagnostic_quote(&handoff.program));
			for arg in handoff.args {
				output.push(' ');
				output.push_str(&diagnostic_quote(&arg));
			}
			output.push('\n');
		}

		if let Some(proposal) = self.upgrade_proposal() {
			output.push_str("  Governance upgrade instruction (BPFLoaderUpgradeable::Upgrade):\n");
			let _ = writeln!(output, "    Loader:   {}", proposal.program_id);
			let _ = writeln!(output, "    Data b64: {}", proposal.instruction_data_base64);
			output.push_str("    Accounts:\n");
			for (index, account) in proposal.accounts.iter().enumerate() {
				let access = if account.signer {
					"signer"
				} else if account.writable {
					"writable"
				} else {
					"readonly"
				};
				let _ = writeln!(
					output,
					"      {index}. {}: {} ({access})",
					account.role,
					diagnostic_quote(&account.address)
				);
			}
		}

		for warning in &self.warnings {
			let _ = writeln!(output, "  Warning: {}", diagnostic_quote(warning));
		}

		output
	}
}

/// Result of a child process invocation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommandStatus {
	/// Whether the child exited successfully.
	pub success: bool,
	/// Child exit code, if one was available.
	pub code: Option<i32>,
}

/// Boundary used to execute planned commands without a shell.
pub trait CommandRunner {
	/// Run one executable with its exact argument vector and environment.
	fn run(
		&mut self,
		program: &OsStr,
		args: &[OsString],
		env: &[(String, String)],
		current_dir: &Path,
	) -> io::Result<CommandStatus>;
}

/// Boundary used to request consequential remote-deployment confirmation.
pub trait DeploymentConfirmer {
	/// Return `true` only when the operator explicitly confirms the prompt.
	fn confirm(&mut self, prompt: &str) -> io::Result<bool>;
}

/// Read the exact interactive confirmation word from a terminal stream.
pub fn read_deployment_confirmation(
	prompt: &str,
	is_terminal: bool,
	input: &mut impl BufRead,
	output: &mut impl Write,
) -> io::Result<bool> {
	if !is_terminal {
		return Ok(false);
	}

	write!(output, "{prompt}")?;
	output.flush()?;
	let mut response = String::new();
	input.read_line(&mut response)?;

	Ok(response.trim() == "deploy")
}

/// Real child-process implementation used by the CLI.
pub struct SystemCommandRunner;

fn split_windows_cmd_args<'a>(
	program: &OsStr,
	args: &'a [OsString],
) -> Option<(&'a OsStr, &'a OsStr)> {
	if program == OsStr::new("cmd")
		&& args.first().is_some_and(|flag| flag == OsStr::new("/C"))
		&& let Some(command) = args.get(1)
	{
		Some((args[0].as_os_str(), command.as_os_str()))
	} else {
		None
	}
}

fn run_system_command(
	program: &OsStr,
	args: &[OsString],
	env: &[(String, String)],
	current_dir: &Path,
	stdout: Stdio,
) -> io::Result<CommandStatus> {
	// Through cmd.exe the operator's command travels as a raw argument:
	// the runtime's automatic quote-escaping mangles nested quotes, and
	// cmd.exe re-parses the raw string itself. Unix shells receive the
	// command as an ordinary argv entry.
	let mut command = Command::new(program);
	let raw_pair = split_windows_cmd_args(program, args);
	#[cfg(windows)]
	if let Some((flag, raw)) = raw_pair {
		use std::os::windows::process::CommandExt as _;
		command.raw_arg(flag).raw_arg(raw);
	} else {
		command.args(args);
	}
	#[cfg(not(windows))]
	{
		let _ = raw_pair;
		command.args(args);
	}

	let mut child = command
		.env_remove("PINA_DEPLOY_PROGRAM_KEYPAIR")
		.envs(env.iter().map(|(key, value)| (key, value)))
		.current_dir(current_dir)
		.stdin(Stdio::null())
		.stdout(stdout)
		.spawn()?;
	let status = wait_for_child(&mut child)?;

	Ok(CommandStatus {
		success: status.success(),
		code: status.code(),
	})
}

impl CommandRunner for SystemCommandRunner {
	fn run(
		&mut self,
		program: &OsStr,
		args: &[OsString],
		env: &[(String, String)],
		current_dir: &Path,
	) -> io::Result<CommandStatus> {
		run_system_command(program, args, env, current_dir, Stdio::inherit())
	}
}

/// Runs deployment commands with child stdout redirected live to stderr so
/// JSON-producing callers keep stdout reserved for the machine-readable report.
#[derive(Debug, Default)]
pub struct StderrCommandRunner;

impl CommandRunner for StderrCommandRunner {
	fn run(
		&mut self,
		program: &OsStr,
		args: &[OsString],
		env: &[(String, String)],
		current_dir: &Path,
	) -> io::Result<CommandStatus> {
		run_system_command(program, args, env, current_dir, Stdio::from(io::stderr()))
	}
}

/// Marks an I/O error raised while waiting for a child that already started.
///
/// The child may have run to completion, so a caller must not treat the
/// failure as proof that nothing was sent.
#[derive(Debug, Error)]
#[error("waiting for the started process failed: {0}")]
pub(crate) struct ChildWaitError(#[source] pub(crate) io::Error);

fn wait_for_child(child: &mut std::process::Child) -> io::Result<std::process::ExitStatus> {
	child.wait().map_err(child_wait_error)
}

/// Wrap a wait failure so [`run_command`] can tell it from a spawn failure.
fn child_wait_error(error: io::Error) -> io::Error {
	io::Error::other(ChildWaitError(error))
}

/// Deployment planning or execution failure.
#[derive(Debug, Error)]
pub enum DeployError {
	/// The selected RPC did not prove the approved deployment is finalized.
	#[error("deployment publication remains pending: {0}")]
	PublicationUnverified(&'static str),

	/// Project discovery did not find a usable Cargo program crate.
	#[error("could not resolve a Pina program project from {path:?}: {reason:?}")]
	Project { path: PathBuf, reason: String },

	/// A required path was absent or did not identify a regular file.
	#[error("{kind} is not a readable regular file: {path:?}")]
	InvalidFile { kind: &'static str, path: PathBuf },

	/// A keypair file was not a valid Solana keypair JSON array.
	#[error("{kind} is not a valid 64-byte Solana keypair JSON file: {path:?}")]
	InvalidKeypair { kind: &'static str, path: PathBuf },

	/// A Unix keypair file is readable by its group or other users.
	#[cfg(unix)]
	#[error(
		"{kind} keypair has unsafe Unix permissions {mode:#o}: {path:?}; remove all group and \
		 other permissions (for example, chmod 600)"
	)]
	InsecureKeypairPermissions {
		kind: &'static str,
		path: PathBuf,
		mode: u32,
	},

	/// The validated program keypair does not match the source declaration.
	#[error("declared program ID {declared:?} does not match program keypair address {keypair:?}")]
	ProgramIdMismatch { declared: String, keypair: String },

	/// An explicit RPC URL was invalid or unsafe to pass through.
	#[error("invalid RPC URL {url:?}: {reason}")]
	InvalidRpcUrl { url: String, reason: String },

	/// A path cannot be represented in the machine-readable plan.
	#[error("{kind} path is not valid UTF-8: {path:?}")]
	NonUtf8Path { kind: &'static str, path: PathBuf },

	/// Mainnet execution was not explicitly acknowledged.
	#[error(
		"mainnet, custom remote, and unidentified loopback deployment require --allow-mainnet in \
		 addition to confirmation or --yes"
	)]
	MainnetNotAllowed,

	/// Mainnet acknowledgement was supplied for another target.
	#[error(
		"--allow-mainnet is valid only for mainnet-beta, a custom remote endpoint, or a loopback \
		 endpoint that reports mainnet-beta or cannot be identified"
	)]
	UnexpectedMainnetAcknowledgement,

	/// A validated input changed after the plan was displayed.
	#[error("deployment inputs changed after planning; review a new plan before deploying")]
	InputsChanged,

	/// A loopback endpoint answered differently than when the plan was
	/// prepared, so it may now forward to another cluster.
	#[error(
		"{url} no longer identifies as the cluster it reported when the deployment was planned \
		 ({reason}); check where the port leads, then review a new plan before deploying"
	)]
	TargetChanged { url: String, reason: String },

	/// A consequential remote deployment was rejected or could not be confirmed.
	#[error(
		"remote deployment was not confirmed; rerun interactively or pass --yes after reviewing \
		 the plan"
	)]
	ConfirmationRequired,

	/// A child process could not be started.
	#[error("failed to start {program:?}: {source}")]
	CommandStart {
		program: String,
		#[source]
		source: io::Error,
	},

	/// A child process started but its exit could not be observed, so it may
	/// have written to the cluster.
	#[error("lost track of {program:?} after it started: {source}")]
	CommandInterrupted {
		program: String,
		#[source]
		source: io::Error,
	},

	/// A child process exited unsuccessfully.
	#[error("{program:?} exited unsuccessfully with status {status}")]
	CommandFailed { program: String, status: String },

	/// A bare public key upgrade authority cannot sign `solana program deploy`.
	#[error(
		"bare public key upgrade authority `{authority}` requires `--buffer-only` (or \
		 `--remote-command`); `solana program deploy` requires a local signing keypair"
	)]
	AddressAuthorityRequiresBufferOnly { authority: String },

	/// `--immutable` revokes authority after direct deployment and cannot combine with `--buffer-only` or `--remote-command`.
	#[error("`--immutable` cannot be combined with `--buffer-only` or `--remote-command`")]
	ImmutableRequiresDirectDeploy,

	/// The project-aware SBF build failed before deployment planning.
	#[error("deployment build failed: {0}")]
	Build(#[from] crate::build::BuildError),
}

/// Why `pina deploy --rehearse` could not rehearse a plan.
#[derive(Debug, Error)]
pub enum DeploymentRehearsalError {
	/// The planned artifact no longer matches the plan, or cannot be read.
	#[error(transparent)]
	Deploy(#[from] DeployError),

	/// The program is not on the target yet. A first deployment has nothing to
	/// rehearse against, so it cannot be verified.
	#[error(
		"program {program_id} is not deployed on {cluster} yet, so there is no deployed program \
		 to rehearse against; deploy it the first time without --rehearse"
	)]
	FirstDeployment { program_id: String, cluster: String },

	/// The rehearsal itself could not run, boxed to keep this error small.
	#[error("the rehearsal failed: {0}")]
	Rehearse(Box<RehearseError>),
}

impl DeploymentRehearsalError {
	/// The process exit code: 3 for a first deployment, which leaves the
	/// upgrade unverified exactly like a rehearsal that compares nothing, and 1
	/// for operational failures.
	#[must_use]
	pub const fn exit_code(&self) -> i32 {
		match self {
			Self::FirstDeployment { .. } => 3,
			Self::Deploy(_) | Self::Rehearse(_) => 1,
		}
	}
}

/// Rehearse the plan's exact artifact against the cluster the plan targets.
///
/// The artifact is read once and checked against the digest the plan pinned,
/// the same digest [`ApprovedDeployment::execute`] checks its private copy
/// against. The rehearsed bytes are therefore exactly the bytes a later
/// execution can deploy; a file replaced in between fails one of the checks.
///
/// # Errors
///
/// Returns an error when the artifact changed or vanished since planning, the
/// program is not deployed on the target yet, or the rehearsal cannot run.
/// Behaviour changes are not errors: they are in the report.
pub fn rehearse_deployment(
	plan: &DeploymentPlan,
	limit: usize,
	progress: &mut dyn Write,
) -> Result<RehearsalReport, DeploymentRehearsalError> {
	let artifact = Path::new(plan.program());
	let candidate = fs::read(artifact).map_err(|_| {
		DeployError::InvalidFile {
			kind: "program",
			path: artifact.to_path_buf(),
		}
	})?;

	if <[u8; 32]>::from(Sha256::digest(&candidate)) != plan.program_digest() {
		return Err(DeployError::InputsChanged.into());
	}

	let network = plan.rehearsal_network();
	let request = CandidateRehearsal {
		project: Path::new(&plan.program_dir),
		program_id: plan.program_id(),
		network: &network,
		artifact,
		candidate: &candidate,
		limit,
	};

	crate::rehearse::rehearse_candidate(&request, progress).map_err(|error| {
		match error {
			RehearseError::ProgramNotFound {
				program_id,
				cluster,
			} => {
				DeploymentRehearsalError::FirstDeployment {
					program_id,
					cluster,
				}
			}
			error => DeploymentRehearsalError::Rehearse(Box::new(error)),
		}
	})
}

/// A dry-run plan with the rehearsal that gated it: the document
/// `pina deploy --dry-run --json --rehearse` prints. The plan's own keys are
/// unchanged, and `rehearsal` is the complete `pina rehearse --json` report
/// (`schemaVersion` 1).
#[derive(Debug)]
pub struct RehearsedDeploymentPlan<'a> {
	pub plan: &'a DeploymentPlan,
	pub rehearsal: &'a RehearsalReport,
}

impl Serialize for RehearsedDeploymentPlan<'_> {
	fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
	where
		S: Serializer,
	{
		self.plan.serialize_with_rehearsal(
			"RehearsedDeploymentPlan",
			Some(self.rehearsal),
			serializer,
		)
	}
}

impl RehearsedDeploymentPlan<'_> {
	/// Render this rehearsed deployment plan as pretty-printed JSON.
	#[inline(never)]
	pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
		serde_json::to_string_pretty(self)
	}
}

impl DeploymentPlan {
	/// Render this deployment plan as pretty-printed JSON.
	#[inline(never)]
	pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
		serde_json::to_string_pretty(self)
	}
}

/// Resolve and validate an inspectable deployment plan without executing it.
///
/// A loopback target, `localnet` included, is asked which cluster it serves
/// before the plan settles its policy, so this makes up to two RPC requests.
pub fn prepare_deployment(request: &DeploymentRequest) -> Result<DeploymentPlan, DeployError> {
	prepare_deployment_with(request, identity::probe)
}

fn prepare_deployment_with(
	request: &DeploymentRequest,
	probe: impl FnOnce(&str) -> Result<identity::Identity, String>,
) -> Result<DeploymentPlan, DeployError> {
	let project = Project::discover(&request.project).map_err(|error| {
		DeployError::Project {
			path: request.project.clone(),
			reason: error.to_string(),
		}
	})?;
	let deploy_dir = project.target_dir.join("deploy");
	let program_path = request.program.as_deref().map_or_else(
		|| {
			canonical_file(
				&deploy_dir.join(format!("{}.so", project.library_name)),
				"program",
				None,
			)
		},
		|path| canonical_file(path, "program", None),
	)?;
	let program_keypair_path = match &request.program_address {
		ProgramAddress::ConventionalKeypair => {
			Some(canonical_file(
				&deploy_dir.join(format!("{}-keypair.json", project.library_name)),
				"program keypair",
				Some("program keypair"),
			)?)
		}
		ProgramAddress::Keypair(path) => {
			Some(canonical_file(
				path,
				"program keypair",
				Some("program keypair"),
			)?)
		}
		ProgramAddress::DeclaredId => None,
	};
	if request.immutable && (request.buffer_only || request.remote_command.is_some()) {
		return Err(DeployError::ImmutableRequiresDirectDeploy);
	}
	let (upgrade_authority, upgrade_authority_is_address, authority_pubkey, authority_digest) =
		match &request.upgrade_authority {
			UpgradeAuthority::Keypair(path) => {
				let authority_path =
					canonical_file(path, "upgrade authority", Some("upgrade authority"))?;
				let authority_str = path_string(&authority_path, "upgrade authority")?;
				let (authority_bytes, authority_digest) =
					read_keypair_with_digest(&authority_path, "upgrade authority")?;
				let mut pubkey = [0u8; 32];
				pubkey.copy_from_slice(&authority_bytes[32..64]);
				(authority_str, false, pubkey, authority_digest)
			}
			UpgradeAuthority::Address(address) => {
				if !request.buffer_only && request.remote_command.is_none() {
					return Err(DeployError::AddressAuthorityRequiresBufferOnly {
						authority: address.clone(),
					});
				}
				let parsed: solana_address::Address = address.parse().map_err(|_| {
					DeployError::InvalidFile {
						kind: "upgrade authority",
						path: PathBuf::from(address),
					}
				})?;
				let digest: [u8; 32] = Sha256::digest(address.as_bytes()).into();
				(address.clone(), true, parsed.to_bytes(), digest)
			}
		};
	let payer_path = canonical_file(&request.payer, "fee payer", Some("fee payer"))?;
	let (payer_bytes, payer_digest) = read_keypair_with_digest(&payer_path, "fee payer")?;
	let payer_pubkey = bs58::encode(&payer_bytes[32..64]).into_string();
	let upgrade_authority_pubkey = bs58::encode(&authority_pubkey).into_string();
	let declared_program_id =
		crate::generate_idl(&project.program_dir, Some(&project.library_name))
			.map_err(|error| {
				DeployError::Project {
					path: project.root.clone(),
					reason: format!("could not read the program's declared ID and IDL: {error}"),
				}
			})?
			.program
			.public_key;
	let program_keypair_file = ProgramKeypairFile::read_optional(program_keypair_path.as_deref())?;
	if let Some(keypair) = &program_keypair_file
		&& keypair.program_id != declared_program_id
	{
		return Err(DeployError::ProgramIdMismatch {
			declared: declared_program_id,
			keypair: keypair.program_id.clone(),
		});
	}

	let mut target = ResolvedTarget::resolve(&request.target)?;
	let program = path_string(&program_path, "program")?;
	let program_keypair = match &program_keypair_path {
		Some(path) => Some(path_string(path, "program keypair")?),
		None => None,
	};
	let payer = path_string(&payer_path, "fee payer")?;
	let project_root = path_string(&project.root, "project root")?;
	let program_dir = path_string(&project.program_dir, "program directory")?;
	let input_fingerprint = InputFingerprint {
		program: file_digest(&program_path, "program")?,
		program_keypair: program_keypair_file.map(|keypair| keypair.digest),
		upgrade_authority: authority_digest,
		payer: payer_digest,
	};
	let mut warnings =
		deployment_warnings_for_pubkey(&program_path, &authority_pubkey, &declared_program_id);
	// Every local input is valid before anything is sent to the endpoint.
	warnings.extend(target.identify(probe));
	if request.immutable {
		warnings.push(
			"deploying with --immutable permanently revokes the upgrade authority (`--final`); \
			 the program can never be upgraded again"
				.to_owned(),
		);
	}
	if target.policy == TargetPolicy::MainnetOrUnknown
		&& !request.immutable
		&& is_on_curve_ed25519(&authority_pubkey)
	{
		warnings.push(
			"upgrade authority is an on-curve Ed25519 key; for post-quantum resilience on \
			 mainnet, prefer an off-curve PDA multisig or governance authority and stage upgrades \
			 with --buffer-only (or pass --immutable), and avoid seedless/MPC Ed25519 custody \
			 because Ed25519-PoKoS recovery requires RFC 8032 seed-derived keys"
				.to_owned(),
		);
	}

	Ok(DeploymentPlan {
		remote_command: request.remote_command.clone(),
		project_root,
		program_dir,
		library_name: project.library_name,
		program,
		program_keypair,
		upgrade_authority,
		upgrade_authority_pubkey,
		upgrade_authority_is_address,
		buffer_only: request.buffer_only,
		immutable: request.immutable,
		payer,
		payer_pubkey,
		program_id: declared_program_id,
		target,
		input_fingerprint,
		warnings,
	})
}

/// Returns `true` when `pubkey_bytes` is a valid on-curve Ed25519 point (EOA)
/// rather than an off-curve PDA.
#[must_use]
pub fn is_on_curve_ed25519(pubkey_bytes: &[u8; 32]) -> bool {
	solana_address::Address::new_from_array(*pubkey_bytes).is_on_curve()
}

/// Plan-time findings that are legal but almost always a mistake.
#[cfg(test)]
fn deployment_warnings(program: &Path, upgrade_authority: &[u8], program_id: &str) -> Vec<String> {
	let mut pubkey = [0u8; 32];
	pubkey.copy_from_slice(&upgrade_authority[32..64]);
	deployment_warnings_for_pubkey(program, &pubkey, program_id)
}

fn deployment_warnings_for_pubkey(
	program: &Path,
	authority_pubkey: &[u8; 32],
	program_id: &str,
) -> Vec<String> {
	let mut warnings = Vec::new();
	if bs58::encode(authority_pubkey).into_string() == program_id {
		warnings.push(
			"the program keypair is also the upgrade authority, so anyone holding the program \
			 keypair can upgrade the program; use a separate authority"
				.to_owned(),
		);
	}
	let mut magic = [0_u8; 4];
	let is_elf = fs::File::open(program)
		.and_then(|mut file| file.read_exact(&mut magic))
		.is_ok_and(|()| magic == *b"\x7fELF");
	if !is_elf {
		warnings.push(format!(
			"{} is not an ELF shared object; check that it is the SBF artifact `pina build` \
			 produced",
			program.display()
		));
	}
	warnings
}

/// Validate an explicit deployment target before project discovery, building, or execution.
pub fn validate_deployment_target(target: &DeploymentTarget) -> Result<(), DeployError> {
	ResolvedTarget::resolve(target).map(|_| ())
}

/// Build the project before resolving and displaying its final deployment plan.
pub fn build_deployment_program(project: &Path) -> Result<(), DeployError> {
	build_deployment_program_with(project, crate::build::build_project)
}

fn build_deployment_program_with(
	project: &Path,
	build: impl FnOnce(&Path) -> Result<crate::build::BuildOutput, crate::build::BuildError>,
) -> Result<(), DeployError> {
	build(project).map(|_| ()).map_err(DeployError::Build)
}

/// The `solana program write-buffer` command used by `--buffer-only` plans.
///
/// The fee payer signs chunk writes as temporary buffer authority; the operator
/// then transfers buffer authority to the PDA or governance vault via
/// [`set_buffer_authority_handoff_command`].
fn write_buffer_command(program: &str, payer: &str, rpc_url: &str) -> CommandPlan {
	CommandPlan {
		program: "solana".to_owned(),
		args: vec![
			"program".to_owned(),
			"write-buffer".to_owned(),
			program.to_owned(),
			"--buffer-authority".to_owned(),
			payer.to_owned(),
			"--fee-payer".to_owned(),
			payer.to_owned(),
			"--url".to_owned(),
			rpc_url.to_owned(),
			"--keypair".to_owned(),
			payer.to_owned(),
			"--commitment".to_owned(),
			"finalized".to_owned(),
		],
		env: Vec::new(),
	}
}

/// Follow-up command template transferring buffer authority to the target
/// PDA multisig or governance upgrade authority.
fn set_buffer_authority_handoff_command(
	upgrade_authority: &str,
	payer: &str,
	rpc_url: &str,
) -> CommandPlan {
	buffer_authority_handoff_command("<BUFFER_PUBKEY>", upgrade_authority, payer, rpc_url)
}

pub(crate) fn buffer_authority_handoff_command(
	buffer: &str,
	upgrade_authority: &str,
	payer: &str,
	rpc_url: &str,
) -> CommandPlan {
	CommandPlan {
		program: "solana".to_owned(),
		args: vec![
			"program".to_owned(),
			"set-buffer-authority".to_owned(),
			buffer.to_owned(),
			"--new-buffer-authority".to_owned(),
			upgrade_authority.to_owned(),
			"--buffer-authority".to_owned(),
			payer.to_owned(),
			"--fee-payer".to_owned(),
			payer.to_owned(),
			"--url".to_owned(),
			rpc_url.to_owned(),
			"--keypair".to_owned(),
			payer.to_owned(),
			"--commitment".to_owned(),
			"finalized".to_owned(),
		],
		env: Vec::new(),
	}
}

/// The `solana program deploy` command. `program_id` is the program keypair
/// path, or the bare address when upgrading by declared ID: the Solana CLI
/// accepts either, and an address alone can only upgrade.
///
/// The fee payer is also the CLI's `--keypair`: `solana program deploy`
/// loads that default signer even when every role is explicit, and without
/// it falls back to the operator's Solana CLI configuration, which a CI
/// runner does not have and which Pina never inherits.
fn deploy_command(
	program: &str,
	program_id: &str,
	upgrade_authority: &str,
	payer: &str,
	rpc_url: &str,
) -> CommandPlan {
	CommandPlan {
		program: "solana".to_owned(),
		args: vec![
			"program".to_owned(),
			"deploy".to_owned(),
			program.to_owned(),
			"--program-id".to_owned(),
			program_id.to_owned(),
			"--upgrade-authority".to_owned(),
			upgrade_authority.to_owned(),
			"--fee-payer".to_owned(),
			payer.to_owned(),
			"--url".to_owned(),
			rpc_url.to_owned(),
			"--keypair".to_owned(),
			payer.to_owned(),
			"--commitment".to_owned(),
			"finalized".to_owned(),
		],
		env: Vec::new(),
	}
}

/// Permanently revoke the program's upgrade authority (`--final`) after
/// deployment when `--immutable` is requested.
fn set_upgrade_authority_final_command(
	program_id: &str,
	upgrade_authority: &str,
	payer: &str,
	rpc_url: &str,
) -> CommandPlan {
	CommandPlan {
		program: "solana".to_owned(),
		args: vec![
			"program".to_owned(),
			"set-upgrade-authority".to_owned(),
			program_id.to_owned(),
			"--final".to_owned(),
			"--upgrade-authority".to_owned(),
			upgrade_authority.to_owned(),
			"--fee-payer".to_owned(),
			payer.to_owned(),
			"--url".to_owned(),
			rpc_url.to_owned(),
			"--keypair".to_owned(),
			payer.to_owned(),
			"--commitment".to_owned(),
			"finalized".to_owned(),
		],
		env: Vec::new(),
	}
}

/// Build the operator-supplied deployment command with exported facts.
///
/// The override runs through the platform shell so simple commands like
/// `make deploy-remote` or `node scripts/deploy.mjs` work without a wrapper.
/// Deployment facts exported to an operator-supplied remote command.
struct DeploymentFacts<'a> {
	program: &'a str,
	program_id: &'a str,
	program_keypair: Option<&'a str>,
	upgrade_authority: &'a str,
	payer: &'a str,
	rpc_url: &'a str,
	cluster: &'a str,
}

fn override_command(facts: &DeploymentFacts<'_>, command: &str) -> CommandPlan {
	let DeploymentFacts {
		program,
		program_id,
		program_keypair,
		upgrade_authority,
		payer,
		rpc_url,
		cluster,
	} = *facts;
	#[cfg(unix)]
	let (shell, flag) = ("sh", "-c");
	#[cfg(not(unix))]
	let (shell, flag) = ("cmd", "/C");
	let mut env = vec![
		("PINA_DEPLOY_PROGRAM".to_owned(), program.to_owned()),
		("PINA_DEPLOY_PROGRAM_ID".to_owned(), program_id.to_owned()),
	];
	// An upgrade by declared ID has no program keypair to export.
	if let Some(program_keypair) = program_keypair {
		env.push((
			"PINA_DEPLOY_PROGRAM_KEYPAIR".to_owned(),
			program_keypair.to_owned(),
		));
	}
	env.extend([
		(
			"PINA_DEPLOY_UPGRADE_AUTHORITY".to_owned(),
			upgrade_authority.to_owned(),
		),
		("PINA_DEPLOY_PAYER".to_owned(), payer.to_owned()),
		("PINA_DEPLOY_RPC_URL".to_owned(), rpc_url.to_owned()),
		("PINA_DEPLOY_CLUSTER".to_owned(), cluster.to_owned()),
	]);
	CommandPlan {
		program: shell.to_owned(),
		args: vec![flag.to_owned(), command.to_owned()],
		env,
	}
}

/// A deployment that passed target policy and operator confirmation.
///
/// Only [`approve_deployment`] can construct this token. Callers may therefore
/// persist any required pre-execution state before handing it to [`Self::execute`].
#[must_use = "an approved deployment has not executed yet"]
pub struct ApprovedDeployment<'plan> {
	plan: &'plan DeploymentPlan,
}

impl ApprovedDeployment<'_> {
	/// Execute the planned command(s) from private copies that match every planned input.
	pub fn execute(self, runner: &mut impl CommandRunner) -> Result<(), DeployError> {
		let snapshot = DeploymentInputSnapshot::capture(self.plan)?;
		for command in snapshot.commands(self.plan) {
			run_command(&command, Path::new(self.plan.project_root()), runner)?;
		}
		Ok(())
	}
}

/// Enforce target policy and obtain any required operator confirmation.
pub fn approve_deployment<'plan>(
	plan: &'plan DeploymentPlan,
	yes: bool,
	allow_mainnet: bool,
	confirmer: &mut impl DeploymentConfirmer,
) -> Result<ApprovedDeployment<'plan>, DeployError> {
	if allow_mainnet && !plan.requires_mainnet_acknowledgement() {
		return Err(DeployError::UnexpectedMainnetAcknowledgement);
	}

	if plan.requires_mainnet_acknowledgement() && !allow_mainnet {
		return Err(DeployError::MainnetNotAllowed);
	}

	if !plan.is_local() && !yes {
		let prompt = format!(
			"Type `deploy` to deploy {} to {} ({}): ",
			diagnostic_quote(plan.program()),
			diagnostic_quote(plan.cluster()),
			diagnostic_quote(plan.rpc_url())
		);
		let approved = confirmer
			.confirm(&prompt)
			.map_err(|_| DeployError::ConfirmationRequired)?;

		if !approved {
			return Err(DeployError::ConfirmationRequired);
		}
	}

	Ok(ApprovedDeployment { plan })
}

impl DeployError {
	/// Whether the deployment provably never reached the network.
	///
	/// Every error [`ApprovedDeployment::execute`] can return is raised before
	/// the deploy program runs, except a program that started and then failed
	/// or whose exit was lost. Those may have written to the cluster, so their
	/// pending publication must be reconciled rather than discarded.
	pub fn is_unsent(&self) -> bool {
		!matches!(
			self,
			Self::CommandFailed { .. }
				| Self::CommandInterrupted { .. }
				| Self::PublicationUnverified(_)
		)
	}
}

/// Approve and execute an already-reviewed deployment plan.
pub fn execute_deployment(
	plan: &DeploymentPlan,
	yes: bool,
	allow_mainnet: bool,
	runner: &mut impl CommandRunner,
	confirmer: &mut impl DeploymentConfirmer,
) -> Result<(), DeployError> {
	approve_deployment(plan, yes, allow_mainnet, confirmer)?.execute(runner)
}

fn run_command(
	command: &CommandPlan,
	current_dir: &Path,
	runner: &mut impl CommandRunner,
) -> Result<(), DeployError> {
	let args = command.args.iter().map(OsString::from).collect::<Vec<_>>();
	let status = runner
		.run(
			OsStr::new(&command.program),
			&args,
			&command.env,
			current_dir,
		)
		.map_err(|source| {
			let started = matches!(source.get_ref(), Some(inner) if inner.is::<ChildWaitError>());
			if started {
				DeployError::CommandInterrupted {
					program: command.program.clone(),
					source,
				}
			} else {
				DeployError::CommandStart {
					program: command.program.clone(),
					source,
				}
			}
		})?;

	if !status.success {
		return Err(DeployError::CommandFailed {
			program: command.program.clone(),
			status: status.code.map_or_else(
				|| "terminated by signal".to_owned(),
				|code| code.to_string(),
			),
		});
	}

	Ok(())
}

#[derive(Clone, Eq, PartialEq)]
struct ResolvedTarget {
	cluster: String,
	rpc_url: String,
	policy: TargetPolicy,
	/// The named cluster, or `None` for a custom URL.
	named: Option<Cluster>,
	/// Whether the endpoint's host is a loopback address, including `localnet`.
	loopback: bool,
	/// What a loopback endpoint reported at planning time. Launch and
	/// publication verification require the same answer.
	identity: Option<identity::Identity>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum TargetPolicy {
	Local,
	KnownRemote,
	MainnetOrUnknown,
}

impl ResolvedTarget {
	fn resolve(target: &DeploymentTarget) -> Result<Self, DeployError> {
		match target {
			DeploymentTarget::Cluster(cluster) => {
				Ok(Self {
					cluster: cluster.name().to_owned(),
					rpc_url: cluster.rpc_url().to_owned(),
					// `localnet` is a loopback endpoint like any other, so it
					// stays unknown until `identify` hears from it.
					policy: match cluster {
						Cluster::Devnet | Cluster::Testnet => TargetPolicy::KnownRemote,
						Cluster::Localnet | Cluster::MainnetBeta => TargetPolicy::MainnetOrUnknown,
					},
					named: Some(*cluster),
					loopback: *cluster == Cluster::Localnet,
					identity: None,
				})
			}
			DeploymentTarget::RpcUrl(value) => Self::custom(value),
		}
	}

	fn custom(value: &str) -> Result<Self, DeployError> {
		let diagnostic_url = redact_rpc_for_diagnostic(value);
		if value.chars().any(char::is_control) {
			return Err(DeployError::InvalidRpcUrl {
				url: diagnostic_url,
				reason: "control characters are not accepted".to_owned(),
			});
		}

		if !value.contains("://") {
			// A bare word is a mistyped cluster name far more often than a URL.
			return Err(DeployError::InvalidRpcUrl {
				url: diagnostic_url,
				reason: "expected a named cluster (`localnet`, `devnet`, `testnet`, `mainnet`, or \
				         `mainnet-beta`) or an http(s) URL"
					.to_owned(),
			});
		}

		let parsed = Url::parse(value).map_err(|error| {
			DeployError::InvalidRpcUrl {
				url: diagnostic_url.clone(),
				reason: error.to_string(),
			}
		})?;

		if parsed.scheme() != "http" && parsed.scheme() != "https" {
			return Err(DeployError::InvalidRpcUrl {
				url: diagnostic_url.clone(),
				reason: "only http and https endpoints are accepted".to_owned(),
			});
		}

		if !parsed.username().is_empty() || parsed.password().is_some() {
			return Err(DeployError::InvalidRpcUrl {
				url: diagnostic_url.clone(),
				reason: "embedded credentials are not accepted".to_owned(),
			});
		}

		let host = require_rpc_host(parsed.host(), &diagnostic_url)?;

		if parsed.fragment().is_some() {
			return Err(DeployError::InvalidRpcUrl {
				url: diagnostic_url,
				reason: "URL fragments are not accepted".to_owned(),
			});
		}

		if parsed.query().is_some() {
			return Err(DeployError::InvalidRpcUrl {
				url: diagnostic_url,
				reason: "query parameters are rejected because RPC URLs are visible in process \
				         arguments"
					.to_owned(),
			});
		}

		let loopback = match host {
			Host::Domain(domain) => domain.eq_ignore_ascii_case("localhost"),
			Host::Ipv4(address) => address.is_loopback(),
			Host::Ipv6(address) => address.is_loopback(),
		};

		let rpc_url = parsed.to_string();

		// Every custom URL starts unknown. A loopback one can still prove it is
		// local through `identify`.
		Ok(Self {
			cluster: "custom".to_owned(),
			rpc_url,
			policy: TargetPolicy::MainnetOrUnknown,
			named: None,
			loopback,
			identity: None,
		})
	}

	/// Settle a loopback endpoint's policy from the cluster it reports, and
	/// return a plan warning when that is not a local validator.
	///
	/// A port on this machine can forward to a live cluster, so a loopback
	/// endpoint is local only once it answers as a private validator or as
	/// Surfpool. One that reports a public cluster's genesis hash gets that
	/// cluster's safeguards, and one that cannot be identified stays unknown.
	fn identify(
		&mut self,
		probe: impl FnOnce(&str) -> Result<identity::Identity, String>,
	) -> Option<String> {
		if !self.loopback {
			return None;
		}

		let url = self.rpc_url.clone();
		let classified = probe(&url).and_then(|identity| {
			let public = identity.public_cluster().map_err(str::to_owned);
			// A hash is pinned even when `getVersion` failed, so publication
			// can still tell whether the endpoint changed cluster.
			self.identity = Some(identity);
			public
		});
		match classified {
			Ok(None) => {
				self.policy = TargetPolicy::Local;
				None
			}
			Ok(Some(cluster)) => {
				self.policy = if cluster == Cluster::MainnetBeta {
					TargetPolicy::MainnetOrUnknown
				} else {
					TargetPolicy::KnownRemote
				};
				Some(format!(
					"{url} reports the {name} genesis hash, so it gets {name} safeguards instead \
					 of being treated as a local validator; a loopback port can forward to a live \
					 cluster",
					name = cluster.name()
				))
			}
			Err(reason) => {
				self.policy = TargetPolicy::MainnetOrUnknown;
				Some(format!(
					"could not identify the cluster at {url} ({reason}), so it is treated as an \
					 unknown cluster that may be mainnet; start the local validator, or review \
					 the endpoint before passing --allow-mainnet"
				))
			}
		}
	}

	/// Refuse a loopback endpoint that no longer answers as it did when the
	/// plan was prepared.
	fn verify_unchanged(
		&self,
		probe: impl FnOnce(&str) -> Result<identity::Identity, String>,
	) -> Result<(), DeployError> {
		let Some(planned) = &self.identity else {
			return Ok(());
		};

		let reason = match probe(&self.rpc_url) {
			Ok(current) if planned.matches(&current) => return Ok(()),
			Ok(_) => "it now reports a different genesis hash or version".to_owned(),
			Err(reason) => reason,
		};

		Err(DeployError::TargetChanged {
			url: self.rpc_url.clone(),
			reason,
		})
	}
}

fn require_rpc_host<'a>(
	host: Option<Host<&'a str>>,
	diagnostic_url: &str,
) -> Result<Host<&'a str>, DeployError> {
	host.ok_or_else(|| {
		DeployError::InvalidRpcUrl {
			url: diagnostic_url.to_owned(),
			reason: "an endpoint host is required".to_owned(),
		}
	})
}

fn canonical_file(
	path: &Path,
	kind: &'static str,
	keypair_kind: Option<&'static str>,
) -> Result<PathBuf, DeployError> {
	let canonical = fs::canonicalize(path).map_err(|_| {
		DeployError::InvalidFile {
			kind,
			path: path.to_path_buf(),
		}
	})?;
	if !canonical.is_file() {
		return Err(DeployError::InvalidFile {
			kind,
			path: path.to_path_buf(),
		});
	}

	if let Some(keypair_kind) = keypair_kind {
		validate_keypair(&canonical, keypair_kind)?;
	}

	Ok(canonical)
}

/// The address and digest a program keypair file had when it was read.
struct ProgramKeypairFile {
	program_id: String,
	digest: [u8; 32],
}

impl ProgramKeypairFile {
	/// Read the program keypair at `path`, or nothing when the deployment
	/// upgrades by declared ID and has no program keypair.
	fn read_optional(path: Option<&Path>) -> Result<Option<Self>, DeployError> {
		let Some(path) = path else {
			return Ok(None);
		};
		let keypair = read_keypair(path, "program keypair")?;
		let digest = file_digest(path, "program keypair")?;

		Ok(Some(Self {
			program_id: bs58::encode(&keypair[32..]).into_string(),
			digest,
		}))
	}
}

fn validate_keypair(path: &Path, kind: &'static str) -> Result<(), DeployError> {
	read_keypair(path, kind).map(|_| ())
}

fn deployment_snapshot_directory(
	project_root: &str,
	directory: io::Result<tempfile::TempDir>,
) -> Result<tempfile::TempDir, DeployError> {
	directory.map_err(|error| {
		DeployError::Project {
			path: PathBuf::from(project_root),
			reason: format!("could not create a private deployment snapshot: {error}"),
		}
	})
}

fn snapshot_input(
	source: &Path,
	destination: &Path,
	kind: &'static str,
) -> Result<PathBuf, DeployError> {
	fs::copy(source, destination).map_err(|_| {
		DeployError::InvalidFile {
			kind,
			path: source.to_path_buf(),
		}
	})?;
	Ok(destination.to_path_buf())
}

#[cfg(unix)]
fn protect_snapshot_keypair(path: &Path, kind: &'static str) -> Result<(), DeployError> {
	use std::os::unix::fs::PermissionsExt as _;

	fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(|_| {
		DeployError::InvalidKeypair {
			kind,
			path: path.to_path_buf(),
		}
	})
}

#[cfg(not(unix))]
fn protect_snapshot_keypair(_: &Path, _: &'static str) -> Result<(), DeployError> {
	Ok(())
}

fn file_digest(path: &Path, kind: &'static str) -> Result<[u8; 32], DeployError> {
	let file = fs::File::open(path).map_err(|_| {
		DeployError::InvalidFile {
			kind,
			path: path.to_path_buf(),
		}
	})?;
	digest_reader(file).map_err(|_| {
		DeployError::InvalidFile {
			kind,
			path: path.to_path_buf(),
		}
	})
}

fn digest_reader(mut reader: impl Read) -> io::Result<[u8; 32]> {
	let mut digest = Sha256::new();
	let mut buffer = [0_u8; 8 * 1024];

	loop {
		let read = reader.read(&mut buffer)?;
		if read == 0 {
			break;
		}
		digest.update(&buffer[..read]);
	}

	Ok(digest.finalize().into())
}

fn read_keypair(path: &Path, kind: &'static str) -> Result<Vec<u8>, DeployError> {
	read_keypair_with_digest(path, kind).map(|(keypair, _)| keypair)
}

/// Bind the parsed keypair and fingerprint to one bounded file read.
fn read_keypair_with_digest(
	path: &Path,
	kind: &'static str,
) -> Result<(Vec<u8>, [u8; 32]), DeployError> {
	let file = fs::File::open(path).map_err(|_| {
		DeployError::InvalidKeypair {
			kind,
			path: path.to_path_buf(),
		}
	})?;
	let metadata = keypair_metadata(file.metadata(), path, kind)?;

	if !metadata.is_file() || metadata.len() > MAX_KEYPAIR_FILE_BYTES {
		return Err(DeployError::InvalidKeypair {
			kind,
			path: path.to_path_buf(),
		});
	}

	#[cfg(unix)]
	validate_keypair_permissions(path, kind, &metadata)?;

	let bytes = read_keypair_content(file, path, kind)?;
	let keypair = crate::json_from_slice::<Vec<u8>>(&bytes).map_err(|_| {
		DeployError::InvalidKeypair {
			kind,
			path: path.to_path_buf(),
		}
	})?;

	if keypair.len() != 64 {
		return Err(DeployError::InvalidKeypair {
			kind,
			path: path.to_path_buf(),
		});
	}
	let mut secret = [0_u8; 32];
	secret.copy_from_slice(&keypair[..32]);
	let public = SigningKey::from_bytes(&secret).verifying_key().to_bytes();

	if keypair[32..] != public {
		return Err(DeployError::InvalidKeypair {
			kind,
			path: path.to_path_buf(),
		});
	}

	Ok((keypair, Sha256::digest(&bytes).into()))
}

fn keypair_metadata(
	metadata: io::Result<fs::Metadata>,
	path: &Path,
	kind: &'static str,
) -> Result<fs::Metadata, DeployError> {
	metadata.map_err(|_| {
		DeployError::InvalidKeypair {
			kind,
			path: path.to_path_buf(),
		}
	})
}

fn read_keypair_content(
	mut reader: impl Read,
	path: &Path,
	kind: &'static str,
) -> Result<Vec<u8>, DeployError> {
	let mut bytes = Vec::with_capacity(MAX_KEYPAIR_FILE_BYTES as usize);
	reader
		.by_ref()
		.take(MAX_KEYPAIR_FILE_BYTES + 1)
		.read_to_end(&mut bytes)
		.map_err(|_| {
			DeployError::InvalidKeypair {
				kind,
				path: path.to_path_buf(),
			}
		})?;

	if bytes.len() as u64 > MAX_KEYPAIR_FILE_BYTES {
		return Err(DeployError::InvalidKeypair {
			kind,
			path: path.to_path_buf(),
		});
	}

	Ok(bytes)
}

#[cfg(unix)]
fn validate_keypair_permissions(
	path: &Path,
	kind: &'static str,
	metadata: &fs::Metadata,
) -> Result<(), DeployError> {
	use std::os::unix::fs::PermissionsExt as _;

	let mode = metadata.permissions().mode() & 0o777;
	if mode & 0o077 != 0 {
		return Err(DeployError::InsecureKeypairPermissions {
			kind,
			path: path.to_path_buf(),
			mode,
		});
	}

	Ok(())
}

fn redact_rpc_for_diagnostic(value: &str) -> String {
	let without_userinfo = if let Some(scheme_end) = value.find("://") {
		let authority_start = scheme_end + 3;
		let authority_end = value[authority_start..]
			.find(['/', '?', '#'])
			.map_or(value.len(), |offset| authority_start + offset);
		let authority = &value[authority_start..authority_end];

		if let Some(at) = authority.rfind('@') {
			format!(
				"{}<redacted>@{}{}",
				&value[..authority_start],
				&authority[at + 1..],
				&value[authority_end..]
			)
		} else {
			value.to_owned()
		}
	} else {
		value.to_owned()
	};
	let query_start = without_userinfo.find('?');
	let fragment_start = without_userinfo.find('#');

	match (query_start, fragment_start) {
		(Some(query), Some(fragment)) if query < fragment => {
			format!("{}?<redacted>#<redacted>", &without_userinfo[..query])
		}
		(Some(query), _) => format!("{}?<redacted>", &without_userinfo[..query]),
		(None, Some(fragment)) => format!("{}#<redacted>", &without_userinfo[..fragment]),
		(None, None) => without_userinfo,
	}
}

fn diagnostic_quote(value: &str) -> String {
	format!("{value:?}")
}

fn path_string(path: &Path, kind: &'static str) -> Result<String, DeployError> {
	path.to_str().map(str::to_owned).ok_or_else(|| {
		DeployError::NonUtf8Path {
			kind,
			path: path.to_path_buf(),
		}
	})
}

/// Plan as if every loopback endpoint were a private validator, so a unit test
/// never depends on what listens on this machine's port 8899. Test modules
/// import it as `prepare_deployment`; tests of the identification itself call
/// [`prepare_deployment_with`].
#[cfg(test)]
fn prepare_private_deployment(request: &DeploymentRequest) -> Result<DeploymentPlan, DeployError> {
	prepare_deployment_with(request, |_| {
		Ok(identity::Identity {
			genesis_hash: "11111111111111111111111111111111".to_owned(),
			surfpool: Ok(false),
		})
	})
}

#[cfg(test)]
#[path = "deploy_rehearsal_tests.rs"]
mod rehearsal_tests;

#[cfg(test)]
mod tests {
	use std::collections::VecDeque;
	use std::fs;
	use std::io;
	use std::path::Path;

	use tempfile::TempDir;

	use super::prepare_private_deployment as prepare_deployment;
	use super::*;

	struct Fixture {
		_temp: TempDir,
		root: PathBuf,
		program: PathBuf,
		program_keypair: PathBuf,
		authority: PathBuf,
		payer: PathBuf,
	}

	impl Fixture {
		fn new() -> Self {
			// `Project` resolves a project's target directory through cargo
			// metadata, which honors `CARGO_TARGET_DIR`. Exporting that
			// variable points every fixture at the shared workspace artifacts
			// instead of its own temp target, so digest-change assertions read
			// files another test wrote. Fail with the fix instead of a
			// misleading mismatch.
			assert!(
				std::env::var_os("CARGO_TARGET_DIR").is_none(),
				"unset CARGO_TARGET_DIR before running the deploy tests: it redirects fixture \
				 projects at shared workspace artifacts and breaks their isolation"
			);
			let temp = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
			let root = temp.path().join("project");
			let deploy = root.join("target/deploy");
			let program = deploy.join("example_program.so");
			let program_keypair = deploy.join("example_program-keypair.json");
			let authority = root.join("authority.json");
			let payer = root.join("payer.json");
			fs::create_dir_all(&deploy).unwrap_or_else(|error| panic!("create fixture: {error}"));
			fs::create_dir_all(root.join("src"))
				.unwrap_or_else(|error| panic!("create source fixture: {error}"));
			fs::write(
				root.join("Cargo.toml"),
				"[package]\nname = \"example-program\"\nversion = \"0.1.0\"\n",
			)
			.unwrap_or_else(|error| panic!("write manifest: {error}"));
			fs::write(&program, b"SBF").unwrap_or_else(|error| panic!("write program: {error}"));
			write_keypair(&program_keypair);
			write_keypair(&authority);
			write_keypair(&payer);
			let keypair = read_keypair(&program_keypair, "fixture")
				.unwrap_or_else(|error| panic!("read fixture keypair: {error}"));
			let program_id = bs58::encode(&keypair[32..]).into_string();
			fs::write(
				root.join("src/lib.rs"),
				format!("use pina::prelude::*;\ndeclare_id!(\"{program_id}\");\n"),
			)
			.unwrap_or_else(|error| panic!("write source: {error}"));

			Self {
				_temp: temp,
				root,
				program,
				program_keypair,
				authority,
				payer,
			}
		}

		fn request(&self, target: DeploymentTarget) -> DeploymentRequest {
			DeploymentRequest {
				remote_command: None,
				project: self.root.clone(),
				program: None,
				program_address: ProgramAddress::ConventionalKeypair,
				upgrade_authority: UpgradeAuthority::Keypair(self.authority.clone()),
				payer: self.payer.clone(),
				target,
				buffer_only: false,
				immutable: false,
			}
		}
	}

	fn write_keypair(path: &Path) {
		let signing_key = SigningKey::from_bytes(&[7u8; 32]);
		let mut bytes = signing_key.to_bytes().to_vec();
		bytes.extend_from_slice(&signing_key.verifying_key().to_bytes());
		fs::write(
			path,
			serde_json::to_vec(&bytes).unwrap_or_else(|error| panic!("serialize keypair: {error}")),
		)
		.unwrap_or_else(|error| panic!("write keypair: {error}"));
		make_keypair_private(path);
	}

	#[cfg(unix)]
	fn make_keypair_private(path: &Path) {
		use std::os::unix::fs::PermissionsExt as _;

		fs::set_permissions(path, fs::Permissions::from_mode(0o600))
			.unwrap_or_else(|error| panic!("protect keypair: {error}"));
	}

	#[cfg(not(unix))]
	fn make_keypair_private(_: &Path) {}

	#[derive(Default)]
	struct FakeRunner {
		calls: Vec<(String, Vec<String>, PathBuf)>,
		results: VecDeque<io::Result<CommandStatus>>,
	}

	struct FailingReader;

	impl Read for FailingReader {
		fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
			Err(io::Error::other("synthetic failure"))
		}
	}

	impl CommandRunner for FakeRunner {
		fn run(
			&mut self,
			program: &OsStr,
			args: &[OsString],
			_env: &[(String, String)],
			current_dir: &Path,
		) -> io::Result<CommandStatus> {
			self.calls.push((
				program.to_string_lossy().into_owned(),
				args.iter()
					.map(|arg| arg.to_string_lossy().into_owned())
					.collect(),
				current_dir.to_path_buf(),
			));
			self.results.pop_front().unwrap_or(Ok(CommandStatus {
				success: true,
				code: Some(0),
			}))
		}
	}

	struct InputSwapRunner {
		originals: Vec<PathBuf>,
		observed_paths: Vec<PathBuf>,
		observed_contents: Vec<Vec<u8>>,
	}

	impl CommandRunner for InputSwapRunner {
		fn run(
			&mut self,
			program: &OsStr,
			args: &[OsString],
			env: &[(String, String)],
			_current_dir: &Path,
		) -> io::Result<CommandStatus> {
			for original in &self.originals {
				fs::write(original, b"attacker-controlled replacement")?;
			}

			self.observed_paths = if program == OsStr::new("solana") {
				[2, 4, 6, 8]
					.into_iter()
					.map(|index| PathBuf::from(&args[index]))
					.collect()
			} else {
				[
					"PINA_DEPLOY_PROGRAM",
					"PINA_DEPLOY_PROGRAM_KEYPAIR",
					"PINA_DEPLOY_UPGRADE_AUTHORITY",
					"PINA_DEPLOY_PAYER",
				]
				.into_iter()
				.map(|name| {
					env.iter()
						.find_map(|(key, value)| (key == name).then(|| PathBuf::from(value)))
						.expect("deployment fact should be present")
				})
				.collect()
			};
			self.observed_contents = self
				.observed_paths
				.iter()
				.map(fs::read)
				.collect::<io::Result<_>>()?;

			Ok(CommandStatus {
				success: true,
				code: Some(0),
			})
		}
	}

	struct FakeConfirmer {
		confirmed: io::Result<bool>,
		prompts: Vec<String>,
	}

	impl DeploymentConfirmer for FakeConfirmer {
		fn confirm(&mut self, prompt: &str) -> io::Result<bool> {
			self.prompts.push(prompt.to_owned());
			match &self.confirmed {
				Ok(confirmed) => Ok(*confirmed),
				Err(error) => Err(io::Error::new(error.kind(), error.to_string())),
			}
		}
	}

	fn rejecting_confirmer() -> FakeConfirmer {
		FakeConfirmer {
			confirmed: Ok(false),
			prompts: Vec::new(),
		}
	}

	#[test]
	fn cluster_argument_recognizes_named_targets_and_preserves_urls() {
		assert_eq!(
			DeploymentTarget::from_cluster_arg("localnet"),
			DeploymentTarget::Cluster(Cluster::Localnet)
		);
		assert_eq!(
			DeploymentTarget::from_cluster_arg("devnet"),
			DeploymentTarget::Cluster(Cluster::Devnet)
		);
		assert_eq!(
			DeploymentTarget::from_cluster_arg("testnet"),
			DeploymentTarget::Cluster(Cluster::Testnet)
		);
		assert_eq!(
			DeploymentTarget::from_cluster_arg("mainnet"),
			DeploymentTarget::Cluster(Cluster::MainnetBeta)
		);
		assert_eq!(
			DeploymentTarget::from_cluster_arg("mainnet-beta"),
			DeploymentTarget::Cluster(Cluster::MainnetBeta)
		);
		assert_eq!(
			DeploymentTarget::from_cluster_arg("https://rpc.example.com"),
			DeploymentTarget::RpcUrl("https://rpc.example.com".to_owned())
		);
	}

	#[test]
	fn plan_resolves_conventional_project_inputs_and_exact_command() {
		let fixture = Fixture::new();
		let plan = prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Devnet)))
			.unwrap_or_else(|error| panic!("prepare deployment: {error}"));

		assert_eq!(plan.program(), canonical(&fixture.program));
		assert_eq!(
			plan.program_keypair(),
			Some(canonical(&fixture.program_keypair).as_str())
		);
		assert_eq!(plan.upgrade_authority(), canonical(&fixture.authority));
		assert_eq!(plan.payer(), canonical(&fixture.payer));
		assert_eq!(plan.cluster(), "devnet");
		assert_eq!(plan.rpc_url(), DEVNET_URL);
		assert!(!plan.is_local());
		assert!(!plan.requires_mainnet_acknowledgement());
		assert_eq!(plan.commands().len(), 1);
		assert_eq!(
			plan.commands()[0],
			CommandPlan {
				program: "solana".to_owned(),
				args: vec![
					"program".to_owned(),
					"deploy".to_owned(),
					canonical(&fixture.program),
					"--program-id".to_owned(),
					canonical(&fixture.program_keypair),
					"--upgrade-authority".to_owned(),
					canonical(&fixture.authority),
					"--fee-payer".to_owned(),
					canonical(&fixture.payer),
					"--url".to_owned(),
					DEVNET_URL.to_owned(),
					"--keypair".to_owned(),
					canonical(&fixture.payer),
					"--commitment".to_owned(),
					"finalized".to_owned(),
				],
				env: Vec::new(),
			}
		);
	}

	#[test]
	fn upgrade_by_declared_id_never_reads_a_program_keypair() {
		let fixture = Fixture::new();
		// The conventional keypair is gone, so a plan that touched it would fail.
		fs::remove_file(&fixture.program_keypair).expect("remove program keypair");
		let mut request = fixture.request(DeploymentTarget::Cluster(Cluster::Devnet));
		request.program_address = ProgramAddress::DeclaredId;
		let plan = prepare_deployment(&request).expect("prepare upgrade");
		let json = serde_json::to_value(&plan).expect("serialize upgrade plan");
		let plan_pretty = plan.to_json_pretty().expect("pretty plan");
		assert_eq!(
			serde_json::from_str::<serde_json::Value>(&plan_pretty).expect("parse pretty plan"),
			json
		);
		let rehearsal = RehearsalReport {
			schema_version: 1,
			cluster: "devnet".to_owned(),
			program_id: plan.program_id().to_owned(),
			deployed_sha256: "a".repeat(64),
			candidate_sha256: "b".repeat(64),
			slot: 1,
			summary: crate::rehearse::RehearsalSummary::default(),
			instructions: Vec::new(),
			transactions: Vec::new(),
		};
		let rehearsed_pretty = RehearsedDeploymentPlan {
			plan: &plan,
			rehearsal: &rehearsal,
		}
		.to_json_pretty()
		.expect("pretty rehearsed plan");
		assert_eq!(
			serde_json::from_str::<serde_json::Value>(&rehearsed_pretty).expect("parse")["rehearsal"]
				["cluster"],
			"devnet"
		);

		assert_eq!(plan.program_keypair(), None);
		assert_eq!(json["program_keypair"], serde_json::Value::Null);
		assert!(
			plan.render_text()
				.contains("Program keypair:   none (upgrade by declared program ID)")
		);
		assert_eq!(
			plan.commands()[0].args,
			vec![
				"program".to_owned(),
				"deploy".to_owned(),
				canonical(&fixture.program),
				"--program-id".to_owned(),
				plan.program_id().to_owned(),
				"--upgrade-authority".to_owned(),
				canonical(&fixture.authority),
				"--fee-payer".to_owned(),
				canonical(&fixture.payer),
				"--url".to_owned(),
				DEVNET_URL.to_owned(),
				"--keypair".to_owned(),
				canonical(&fixture.payer),
				"--commitment".to_owned(),
				"finalized".to_owned(),
			]
		);

		let mut runner = FakeRunner::default();
		execute_deployment(&plan, true, false, &mut runner, &mut rejecting_confirmer())
			.expect("execute upgrade");
		assert_eq!(runner.calls.len(), 1);
		assert_eq!(runner.calls[0].1[4], plan.program_id());
		plan.verify_inputs_unchanged().expect("revalidate upgrade");
	}

	#[test]
	fn upgrade_by_declared_id_exports_no_program_keypair_to_a_remote_command() {
		let fixture = Fixture::new();
		let mut request = fixture.request(DeploymentTarget::Cluster(Cluster::Localnet));
		request.program_address = ProgramAddress::DeclaredId;
		request.remote_command = Some("deploy-wrapper".to_owned());
		let plan = prepare_deployment(&request).expect("prepare remote upgrade");
		let keys = |command: &CommandPlan| {
			command
				.env
				.iter()
				.map(|(key, _)| key.clone())
				.collect::<Vec<_>>()
		};
		let expected = [
			"PINA_DEPLOY_PROGRAM",
			"PINA_DEPLOY_PROGRAM_ID",
			"PINA_DEPLOY_UPGRADE_AUTHORITY",
			"PINA_DEPLOY_PAYER",
			"PINA_DEPLOY_RPC_URL",
			"PINA_DEPLOY_CLUSTER",
		];

		assert_eq!(keys(&plan.commands()[0]), expected);

		let snapshot = DeploymentInputSnapshot::capture(&plan).expect("capture upgrade snapshot");
		assert_eq!(snapshot.program_keypair, None);
		assert_eq!(keys(&snapshot.commands(&plan)[0]), expected);
	}

	#[test]
	fn upgrade_by_declared_id_still_rejects_drifted_inputs() {
		let fixture = Fixture::new();
		let mut request = fixture.request(DeploymentTarget::Cluster(Cluster::Localnet));
		request.program_address = ProgramAddress::DeclaredId;
		let plan = prepare_deployment(&request).expect("prepare upgrade");

		validate_snapshot_matches_plan(&plan, None, &plan.input_fingerprint)
			.expect("an unchanged upgrade snapshot matches");
		assert!(matches!(
			validate_snapshot_matches_plan(&plan, Some("another-program"), &plan.input_fingerprint),
			Err(DeployError::InputsChanged)
		));

		fs::write(&fixture.program, b"changed SBF").expect("change program");
		assert!(matches!(
			plan.verify_inputs_unchanged(),
			Err(DeployError::InputsChanged)
		));
	}

	#[test]
	fn foundation_build_boundary_runs_before_plan_and_uses_library_name() {
		let fixture = Fixture::new();
		fs::write(
			fixture.root.join("Cargo.toml"),
			"[package]\nname = \"package-name\"\nversion = \"0.1.0\"\n\n[lib]\nname = \
			 \"program_lib\"\n",
		)
		.unwrap_or_else(|error| panic!("write manifest: {error}"));
		let lib_keypair = fixture.root.join("target/deploy/program_lib-keypair.json");
		let lib_program = fixture.root.join("target/deploy/program_lib.so");
		write_keypair(&lib_keypair);
		fs::write(&lib_program, b"built SBF")
			.unwrap_or_else(|error| panic!("write built program: {error}"));
		let request = fixture.request(DeploymentTarget::Cluster(Cluster::Localnet));
		let mut built_from = None;
		build_deployment_program_with(&fixture.root, |project| {
			built_from = Some(project.to_path_buf());
			Ok(crate::build::BuildOutput {
				package_name: "package-name".to_owned(),
				sbf_artifact: lib_program.clone(),
				idl: fixture.root.join("target/idl/program_lib.json"),
			})
		})
		.unwrap_or_else(|error| panic!("build deployment: {error}"));
		let plan = prepare_deployment(&request)
			.unwrap_or_else(|error| panic!("prepare deployment: {error}"));
		let expected_program = fs::canonicalize(&lib_program)
			.unwrap_or_else(|error| panic!("canonicalize program: {error}"));

		assert_eq!(plan.program(), path(&expected_program));
		assert_eq!(
			plan.program_keypair(),
			Some(canonical(&lib_keypair).as_str())
		);
		assert_eq!(plan.commands().len(), 1);
		assert_eq!(built_from.as_deref(), Some(fixture.root.as_path()));
		assert_eq!(plan.commands()[0].program, "solana");
	}

	#[test]
	fn foundation_build_failures_stop_deployment_workflow() {
		let error = build_deployment_program_with(Path::new("project"), |_| {
			Err(crate::build::BuildError::MissingArtifact {
				path: PathBuf::from("missing.so"),
			})
		})
		.unwrap_err();

		assert!(matches!(error, DeployError::Build(_)));
		assert!(error.to_string().contains("missing.so"));
	}

	#[test]
	fn explicit_paths_override_conventional_paths() {
		let fixture = Fixture::new();
		let explicit_program = fixture.root.join("artifact.so");
		let explicit_keypair = fixture.root.join("program.json");
		fs::write(&explicit_program, b"SBF")
			.unwrap_or_else(|error| panic!("write program: {error}"));
		write_keypair(&explicit_keypair);
		let mut request = fixture.request(DeploymentTarget::Cluster(Cluster::Testnet));
		request.program = Some(explicit_program.clone());
		request.program_address = ProgramAddress::Keypair(explicit_keypair.clone());
		let plan = prepare_deployment(&request)
			.unwrap_or_else(|error| panic!("prepare deployment: {error}"));

		assert_eq!(plan.program(), canonical(&explicit_program));
		assert_eq!(
			plan.program_keypair(),
			Some(canonical(&explicit_keypair).as_str())
		);
		assert_eq!(plan.rpc_url(), TESTNET_URL);
	}

	#[test]
	fn configured_program_uses_foundation_metadata_target_directory() {
		let fixture = Fixture::new();
		let program_dir = fixture.root.join("programs/example");
		fs::create_dir_all(&program_dir)
			.unwrap_or_else(|error| panic!("create configured program: {error}"));
		fs::rename(
			fixture.root.join("Cargo.toml"),
			program_dir.join("Cargo.toml"),
		)
		.unwrap_or_else(|error| panic!("move manifest: {error}"));
		fs::rename(fixture.root.join("src"), program_dir.join("src"))
			.unwrap_or_else(|error| panic!("move source: {error}"));
		fs::write(
			fixture.root.join("pina.toml"),
			"[project]\nprogram = \"programs/example\"\n",
		)
		.unwrap_or_else(|error| panic!("write Pina config: {error}"));
		let project = Project::discover(&fixture.root)
			.unwrap_or_else(|error| panic!("discover configured project: {error}"));
		let deploy_dir = project.target_dir.join("deploy");
		let program = deploy_dir.join("example_program.so");
		let program_keypair = deploy_dir.join("example_program-keypair.json");
		fs::create_dir_all(&deploy_dir)
			.unwrap_or_else(|error| panic!("create metadata deploy directory: {error}"));
		fs::write(&program, b"configured SBF")
			.unwrap_or_else(|error| panic!("write configured artifact: {error}"));
		write_keypair(&program_keypair);
		let plan =
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Localnet)))
				.unwrap_or_else(|error| panic!("prepare configured deployment: {error}"));

		assert_eq!(plan.project_root(), canonical(&fixture.root));
		assert_eq!(plan.program(), canonical(&program));
		assert_eq!(
			plan.program_keypair(),
			Some(canonical(&program_keypair).as_str())
		);
	}

	#[test]
	fn custom_url_is_normalized_and_classified() {
		let fixture = Fixture::new();
		let local = prepare_deployment(
			&fixture.request(DeploymentTarget::RpcUrl("http://localhost:8899".to_owned())),
		)
		.unwrap_or_else(|error| panic!("prepare local deployment: {error}"));
		let remote = prepare_deployment(&fixture.request(DeploymentTarget::RpcUrl(
			"https://rpc.example.com/solana".to_owned(),
		)))
		.unwrap_or_else(|error| panic!("prepare remote deployment: {error}"));

		assert!(local.is_local());
		assert_eq!(local.cluster(), "custom");
		assert_eq!(local.rpc_url(), "http://localhost:8899/");
		assert!(!remote.is_local());
		assert!(remote.requires_mainnet_acknowledgement());
		assert_eq!(remote.rpc_url(), "https://rpc.example.com/solana");

		for loopback in ["http://127.0.0.1:8899", "http://[::1]:8899"] {
			let plan =
				prepare_deployment(&fixture.request(DeploymentTarget::RpcUrl(loopback.to_owned())))
					.unwrap_or_else(|error| panic!("prepare loopback deployment: {error}"));
			assert!(plan.is_local());
		}
	}

	type Probe = Box<dyn FnOnce(&str) -> Result<identity::Identity, String>>;

	/// A probe that hears `genesis_hash`, from Surfpool when `surfpool` is set.
	fn reports(genesis_hash: &'static str, surfpool: bool) -> Probe {
		Box::new(move |_| {
			Ok(identity::Identity {
				genesis_hash: genesis_hash.to_owned(),
				surfpool: Ok(surfpool),
			})
		})
	}

	fn identity_warnings(plan: &DeploymentPlan) -> Vec<&str> {
		plan.warnings
			.iter()
			.map(String::as_str)
			.filter(|warning| warning.contains("genesis hash") || warning.contains("identify"))
			.collect()
	}

	/// SEC-13: a loopback port proves where the socket is, not which cluster
	/// answers it. Every loopback target, `localnet` included, is classified by
	/// the cluster it reports, and the reported hash is pinned for publication.
	#[test]
	fn audit_sec_13_loopback_targets_are_classified_by_the_cluster_they_report() {
		let fixture = Fixture::new();
		let private = "11111111111111111111111111111111";

		for target in [
			DeploymentTarget::Cluster(Cluster::Localnet),
			DeploymentTarget::RpcUrl("http://localhost:8899".to_owned()),
			DeploymentTarget::RpcUrl("http://127.0.0.1:8899".to_owned()),
			DeploymentTarget::RpcUrl("http://127.1:8899".to_owned()),
			DeploymentTarget::RpcUrl("http://[::1]:8899".to_owned()),
		] {
			let request = fixture.request(target.clone());
			// New lines in this module stay on `unwrap`, because an error closure
			// that never runs counts against patch coverage.
			let plan = |probe: Probe| prepare_deployment_with(&request, probe).unwrap();

			// A private validator and a Surfpool fork of mainnet stay local.
			for (genesis_hash, surfpool) in [(private, false), (identity::MAINNET_GENESIS, true)] {
				let local = plan(reports(genesis_hash, surfpool));
				assert!(local.is_local(), "{target:?}");
				assert!(!local.requires_mainnet_acknowledgement());
				let pinned = local.target.identity.as_ref().unwrap();
				assert_eq!(pinned.genesis_hash, genesis_hash);
				assert_eq!(pinned.surfpool, Ok(surfpool));
				assert!(identity_warnings(&local).is_empty(), "{target:?}");
			}

			// A tunnel to mainnet gets mainnet's safeguards.
			let mainnet = plan(reports(identity::MAINNET_GENESIS, false));
			assert!(!mainnet.is_local());
			assert!(mainnet.requires_mainnet_acknowledgement());
			assert!(
				mainnet
					.render_text()
					.contains("reports the mainnet-beta genesis hash"),
				"{}",
				mainnet.render_text()
			);

			// A tunnel to devnet or testnet needs confirmation, not --allow-mainnet.
			for (genesis_hash, name) in [
				(identity::DEVNET_GENESIS, "devnet"),
				(identity::TESTNET_GENESIS, "testnet"),
			] {
				let remote = plan(reports(genesis_hash, false));
				assert!(!remote.is_local());
				assert!(!remote.requires_mainnet_acknowledgement());
				assert_eq!(
					identity_warnings(&remote),
					[format!(
						"{} reports the {name} genesis hash, so it gets {name} safeguards instead \
						 of being treated as a local validator; a loopback port can forward to a \
						 live cluster",
						remote.rpc_url()
					)]
				);
			}

			// An endpoint that cannot be identified stays unknown.
			let unknown = plan(Box::new(|_| {
				Err("getGenesisHash request failed: connection refused".to_owned())
			}));
			assert!(!unknown.is_local());
			assert!(unknown.requires_mainnet_acknowledgement());
			assert_eq!(unknown.target.identity, None);
			let warnings = identity_warnings(&unknown);
			assert_eq!(warnings.len(), 1);
			assert!(
				warnings[0].contains("could not identify the cluster")
					&& warnings[0].contains("connection refused"),
				"{warnings:?}"
			);

			// Without a `getVersion` answer the endpoint stays unknown, but the
			// genesis hash it did report is pinned for publication.
			let unversioned = identity::Identity {
				genesis_hash: identity::DEVNET_GENESIS.to_owned(),
				surfpool: Err("getVersion request failed: timed out".to_owned()),
			};
			let pinned = unversioned.clone();
			let unknown = plan(Box::new(move |_| Ok(pinned)));
			assert!(unknown.requires_mainnet_acknowledgement());
			assert_eq!(unknown.target.identity.as_ref(), Some(&unversioned));
			let warnings = identity_warnings(&unknown);
			assert!(
				warnings.len() == 1
					&& warnings[0].contains("(getVersion request failed: timed out)"),
				"{warnings:?}"
			);
		}

		// Only loopback endpoints are asked: a private validator's answer would
		// have made these local and pinned its hash.
		for target in [
			DeploymentTarget::Cluster(Cluster::Devnet),
			DeploymentTarget::RpcUrl("https://rpc.example.com".to_owned()),
		] {
			let plan =
				prepare_deployment_with(&fixture.request(target), reports(private, false)).unwrap();
			assert!(!plan.is_local());
			assert_eq!(plan.target.identity, None);
			assert!(identity_warnings(&plan).is_empty());
		}
	}

	/// A tunnel can take a validator's port while the operator rehearses or
	/// confirms, so a loopback endpoint must answer as it did at planning time
	/// right before launch.
	#[test]
	fn audit_sec_13_a_loopback_endpoint_must_answer_as_planned_before_launch() {
		let fixture = Fixture::new();
		let request = fixture.request(DeploymentTarget::Cluster(Cluster::Localnet));
		let private = "11111111111111111111111111111111";
		let local = prepare_deployment_with(&request, reports(private, false)).unwrap();
		local
			.target
			.verify_unchanged(reports(private, false))
			.unwrap();

		let changes: [(Probe, &str); 4] = [
			(
				reports(identity::MAINNET_GENESIS, false),
				"(it now reports a different genesis hash or version)",
			),
			(
				reports(private, true),
				"(it now reports a different genesis hash or version)",
			),
			(
				Box::new(|_| {
					Ok(identity::Identity {
						genesis_hash: private.to_owned(),
						surfpool: Err("getVersion request failed: timed out".to_owned()),
					})
				}),
				"(it now reports a different genesis hash or version)",
			),
			(
				Box::new(|_| Err("getGenesisHash request failed: connection refused".to_owned())),
				"(getGenesisHash request failed: connection refused)",
			),
		];
		for (probe, reason) in changes {
			let error = local.target.verify_unchanged(probe).unwrap_err();
			assert!(
				matches!(error, DeployError::TargetChanged { .. })
					&& error.to_string().starts_with(
						"http://127.0.0.1:8899 no longer identifies as the cluster it reported"
					) && error.to_string().contains(reason),
				"{error}"
			);
			assert!(error.is_unsent());
		}

		// A plan that could not read the version pinned only the hash.
		let unversioned = prepare_deployment_with(&request, |_| {
			Ok(identity::Identity {
				genesis_hash: identity::DEVNET_GENESIS.to_owned(),
				surfpool: Err("getVersion request failed: timed out".to_owned()),
			})
		})
		.unwrap();
		unversioned
			.target
			.verify_unchanged(reports(identity::DEVNET_GENESIS, true))
			.unwrap();
		unversioned
			.target
			.verify_unchanged(reports(identity::MAINNET_GENESIS, false))
			.unwrap_err();

		// Nothing is pinned for an unidentified loopback endpoint or a remote
		// target, so neither is asked again.
		let unknown = prepare_deployment_with(&request, |_| Err("no answer".to_owned())).unwrap();
		let devnet = prepare_deployment_with(
			&fixture.request(DeploymentTarget::Cluster(Cluster::Devnet)),
			reports(private, false),
		)
		.unwrap();
		for plan in [&unknown, &devnet] {
			plan.verify_target_unchanged().unwrap();
		}
	}

	/// The audit's reproduction: an explicit `127.0.0.1` target, run without a
	/// terminal, `--yes`, or `--allow-mainnet`, deployed. It must now stop
	/// before the child unless the endpoint identifies as a local validator.
	#[test]
	fn audit_sec_13_a_loopback_tunnel_needs_the_safeguards_of_its_cluster() {
		let fixture = Fixture::new();
		let request = fixture.request(DeploymentTarget::RpcUrl("http://127.0.0.1:8899".to_owned()));
		let mut runner = FakeRunner::default();
		let mut confirmer = rejecting_confirmer();

		let unknown = prepare_deployment_with(&request, |_| Err("no answer".to_owned())).unwrap();
		let mainnet =
			prepare_deployment_with(&request, reports(identity::MAINNET_GENESIS, false)).unwrap();

		for plan in [&unknown, &mainnet] {
			for yes in [false, true] {
				let error =
					execute_deployment(plan, yes, false, &mut runner, &mut confirmer).unwrap_err();
				assert!(matches!(error, DeployError::MainnetNotAllowed), "{error}");
			}
			let error =
				execute_deployment(plan, false, true, &mut runner, &mut confirmer).unwrap_err();
			assert!(
				matches!(error, DeployError::ConfirmationRequired),
				"{error}"
			);
		}
		assert!(runner.calls.is_empty(), "no unacknowledged child may run");

		let devnet =
			prepare_deployment_with(&request, reports(identity::DEVNET_GENESIS, false)).unwrap();
		let error =
			execute_deployment(&devnet, false, false, &mut runner, &mut confirmer).unwrap_err();
		assert!(
			matches!(error, DeployError::ConfirmationRequired),
			"{error}"
		);
		let error =
			execute_deployment(&devnet, true, true, &mut runner, &mut confirmer).unwrap_err();
		assert!(
			matches!(error, DeployError::UnexpectedMainnetAcknowledgement),
			"{error}"
		);
		assert!(runner.calls.is_empty());

		// An acknowledged mainnet tunnel, a confirmed devnet tunnel, and an
		// unconfirmed private validator each deploy.
		execute_deployment(&mainnet, true, true, &mut runner, &mut confirmer).unwrap();
		execute_deployment(&devnet, true, false, &mut runner, &mut confirmer).unwrap();
		let local =
			prepare_deployment_with(&request, reports("11111111111111111111111111111111", false))
				.unwrap();
		execute_deployment(&local, false, false, &mut runner, &mut confirmer).unwrap();
		assert_eq!(runner.calls.len(), 3);
	}

	#[test]
	fn accepted_custom_url_paths_remain_visible_in_plans_and_child_arguments() {
		let fixture = Fixture::new();
		let rpc_url = "https://rpc.example.com/operator-visible-path";
		let plan =
			prepare_deployment(&fixture.request(DeploymentTarget::RpcUrl(rpc_url.to_owned())))
				.unwrap_or_else(|error| panic!("prepare remote deployment: {error}"));
		let json = serde_json::to_string(&plan)
			.unwrap_or_else(|error| panic!("serialize deployment plan: {error}"));
		let commands = plan.commands();

		assert_eq!(plan.rpc_url(), rpc_url);
		assert!(plan.render_text().contains(rpc_url));
		assert!(json.contains(rpc_url));
		assert!(commands[0].args.iter().any(|argument| argument == rpc_url));
	}

	#[test]
	fn custom_url_query_is_rejected_without_leaking_the_value() {
		let fixture = Fixture::new();
		let request = fixture.request(DeploymentTarget::RpcUrl(
			"https://rpc.example.com/?api-key=sentinel-secret".to_owned(),
		));
		let error = prepare_deployment(&request).unwrap_err();
		let request_debug = format!("{request:?}");
		let error_display = error.to_string();
		let error_debug = format!("{error:?}");

		for public_output in [&request_debug, &error_display, &error_debug] {
			assert!(!public_output.contains("sentinel-secret"));
		}
		assert!(error_display.contains("process arguments"));
	}

	#[test]
	fn custom_url_rejects_unsupported_schemes_and_embedded_credentials() {
		let fixture = Fixture::new();

		for url in [
			"not a URL",
			"file:///tmp/rpc",
			"https://user:secret@rpc.example.com",
			"https://rpc.example.com/#fragment",
			"https://rpc.example.com/\nstripped-by-url-parser",
		] {
			let error =
				prepare_deployment(&fixture.request(DeploymentTarget::RpcUrl(url.to_owned())))
					.unwrap_err();
			assert!(matches!(error, DeployError::InvalidRpcUrl { .. }));
		}

		let error = require_rpc_host(None, "https://<missing>").unwrap_err();
		assert!(matches!(error, DeployError::InvalidRpcUrl { .. }));
	}

	#[test]
	fn project_discovery_reports_missing_malformed_and_invalid_sources() {
		let fixture = Fixture::new();
		let nested = fixture.root.join("src");
		let mut nested_request = fixture.request(DeploymentTarget::Cluster(Cluster::Localnet));
		nested_request.project = nested;
		prepare_deployment(&nested_request)
			.unwrap_or_else(|error| panic!("discover ancestor project: {error}"));

		let missing = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
		let mut missing_request = fixture.request(DeploymentTarget::Cluster(Cluster::Localnet));
		missing_request.project = missing.path().to_path_buf();
		assert!(matches!(
			prepare_deployment(&missing_request),
			Err(DeployError::Project { .. })
		));

		fs::write(fixture.root.join("Cargo.toml"), "not valid TOML = [")
			.unwrap_or_else(|error| panic!("write malformed manifest: {error}"));
		assert!(matches!(
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Localnet))),
			Err(DeployError::Project { .. })
		));

		fs::write(
			fixture.root.join("Cargo.toml"),
			"[package]\nname = \"example-program\"\nversion = \"0.1.0\"\n",
		)
		.unwrap_or_else(|error| panic!("restore manifest: {error}"));
		fs::write(
			fixture.root.join("src/lib.rs"),
			"pub fn missing_program_id() {}",
		)
		.unwrap_or_else(|error| panic!("write invalid source: {error}"));
		assert!(matches!(
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Localnet))),
			Err(DeployError::Project { .. })
		));
	}

	#[test]
	fn project_discovery_rejects_nonexistent_start_and_directory_artifact() {
		let fixture = Fixture::new();
		let mut request = fixture.request(DeploymentTarget::Cluster(Cluster::Localnet));
		request.project = fixture.root.join("missing");
		assert!(matches!(
			prepare_deployment(&request),
			Err(DeployError::Project { .. })
		));

		fs::remove_file(&fixture.program)
			.unwrap_or_else(|error| panic!("remove artifact: {error}"));
		fs::create_dir(&fixture.program)
			.unwrap_or_else(|error| panic!("create artifact directory: {error}"));
		assert!(matches!(
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Localnet))),
			Err(DeployError::InvalidFile { .. })
		));
	}

	#[test]
	fn invalid_rpc_error_redacts_credentials_query_and_fragment() {
		let fixture = Fixture::new();
		let error = prepare_deployment(&fixture.request(DeploymentTarget::RpcUrl(
			"https://user:sentinel-secret@rpc.example.com/?token=sentinel-secret#sentinel-secret"
				.to_owned(),
		)))
		.unwrap_err();
		let display = error.to_string();
		let debug = format!("{error:?}");

		assert!(!display.contains("sentinel-secret"));
		assert!(!debug.contains("sentinel-secret"));
		assert!(display.contains("<redacted>"));
	}

	#[test]
	fn missing_project_artifact_and_keys_fail_closed() {
		let fixture = Fixture::new();
		fs::remove_file(&fixture.program).unwrap_or_else(|error| panic!("remove program: {error}"));
		let error =
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Localnet)))
				.unwrap_err();
		assert!(matches!(
			error,
			DeployError::InvalidFile {
				kind: "program",
				..
			}
		));

		fs::write(&fixture.program, b"SBF")
			.unwrap_or_else(|error| panic!("restore program: {error}"));
		fs::remove_file(&fixture.program_keypair)
			.unwrap_or_else(|error| panic!("remove keypair: {error}"));
		let error =
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Localnet)))
				.unwrap_err();
		assert!(matches!(
			error,
			DeployError::InvalidFile {
				kind: "program keypair",
				..
			}
		));
	}

	#[test]
	fn malformed_keypairs_fail_closed() {
		let fixture = Fixture::new();
		assert!(matches!(
			read_keypair(&fixture.root.join("missing-keypair.json"), "missing"),
			Err(DeployError::InvalidKeypair { .. })
		));

		fs::write(&fixture.authority, "not JSON")
			.unwrap_or_else(|error| panic!("write invalid JSON keypair: {error}"));
		assert!(matches!(
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Localnet))),
			Err(DeployError::InvalidKeypair { .. })
		));

		fs::write(&fixture.authority, "[1, 2, 3]")
			.unwrap_or_else(|error| panic!("write malformed keypair: {error}"));
		let error =
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Localnet)))
				.unwrap_err();

		assert!(matches!(
			error,
			DeployError::InvalidKeypair {
				kind: "upgrade authority",
				..
			}
		));

		let inconsistent = serde_json::to_vec(&vec![1u8; 64])
			.unwrap_or_else(|error| panic!("serialize inconsistent keypair: {error}"));
		fs::write(&fixture.authority, inconsistent)
			.unwrap_or_else(|error| panic!("write inconsistent keypair: {error}"));
		let error =
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Localnet)))
				.unwrap_err();
		assert!(matches!(error, DeployError::InvalidKeypair { .. }));
	}

	#[test]
	fn oversized_and_non_regular_keypairs_fail_before_json_parsing() {
		let fixture = Fixture::new();
		fs::write(
			&fixture.authority,
			vec![b' '; (MAX_KEYPAIR_FILE_BYTES + 1) as usize],
		)
		.unwrap_or_else(|error| panic!("write oversized keypair: {error}"));
		make_keypair_private(&fixture.authority);

		assert!(matches!(
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Localnet))),
			Err(DeployError::InvalidKeypair {
				kind: "upgrade authority",
				..
			})
		));
		assert!(matches!(
			read_keypair(&fixture.root, "directory"),
			Err(DeployError::InvalidKeypair { .. })
		));
		assert!(matches!(
			keypair_metadata(
				Err(io::Error::other("synthetic metadata failure")),
				Path::new("keypair.json"),
				"synthetic",
			),
			Err(DeployError::InvalidKeypair { .. })
		));
		assert!(matches!(
			read_keypair_content(
				io::Cursor::new(vec![0_u8; (MAX_KEYPAIR_FILE_BYTES + 1) as usize]),
				Path::new("keypair.json"),
				"synthetic",
			),
			Err(DeployError::InvalidKeypair { .. })
		));
		assert!(matches!(
			read_keypair_content(FailingReader, Path::new("keypair.json"), "synthetic",),
			Err(DeployError::InvalidKeypair { .. })
		));
	}

	#[cfg(unix)]
	#[test]
	fn group_or_world_accessible_keypairs_fail_closed() {
		use std::os::unix::fs::PermissionsExt as _;

		let fixture = Fixture::new();
		fs::set_permissions(&fixture.authority, fs::Permissions::from_mode(0o640))
			.unwrap_or_else(|error| panic!("weaken keypair permissions: {error}"));
		let error =
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Localnet)))
				.unwrap_err();

		assert!(matches!(
			error,
			DeployError::InsecureKeypairPermissions {
				kind: "upgrade authority",
				mode: 0o640,
				..
			}
		));
		assert!(error.to_string().contains("chmod 600"));
	}

	#[test]
	fn artifact_digest_streams_large_inputs_and_propagates_read_failures() {
		let bytes = vec![7_u8; 2 * 64 * 1024 + 17];
		let digest = digest_reader(io::Cursor::new(&bytes))
			.unwrap_or_else(|error| panic!("digest large input: {error}"));
		let expected: [u8; 32] = Sha256::digest(&bytes).into();

		assert_eq!(digest, expected);
		assert!(digest_reader(FailingReader).is_err());
		assert!(matches!(
			file_digest(Path::new("missing-artifact.so"), "program"),
			Err(DeployError::InvalidFile { .. })
		));
		let directory =
			tempfile::tempdir().unwrap_or_else(|error| panic!("create digest directory: {error}"));
		assert!(matches!(
			file_digest(directory.path(), "program"),
			Err(DeployError::InvalidFile { .. })
		));
	}

	#[test]
	fn program_keypair_must_match_the_declared_program_id() {
		let fixture = Fixture::new();
		let signing_key = SigningKey::from_bytes(&[9u8; 32]);
		let mut different = signing_key.to_bytes().to_vec();
		different.extend_from_slice(&signing_key.verifying_key().to_bytes());
		fs::write(
			&fixture.program_keypair,
			serde_json::to_vec(&different)
				.unwrap_or_else(|error| panic!("serialize keypair: {error}")),
		)
		.unwrap_or_else(|error| panic!("write different keypair: {error}"));
		let error =
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Localnet)))
				.unwrap_err();

		assert!(matches!(error, DeployError::ProgramIdMismatch { .. }));
	}

	#[test]
	fn virtual_workspace_is_rejected_as_ambiguous() {
		let fixture = Fixture::new();
		fs::write(
			fixture.root.join("Cargo.toml"),
			"[workspace]\nmembers = []\n",
		)
		.unwrap_or_else(|error| panic!("write workspace manifest: {error}"));
		let error =
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Localnet)))
				.unwrap_err();

		assert!(matches!(error, DeployError::Project { .. }));
	}

	#[test]
	fn local_execution_needs_no_confirmation() {
		let fixture = Fixture::new();
		let plan =
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Localnet)))
				.unwrap_or_else(|error| panic!("prepare deployment: {error}"));
		let mut runner = FakeRunner::default();
		let mut confirmer = rejecting_confirmer();

		execute_deployment(&plan, false, false, &mut runner, &mut confirmer)
			.unwrap_or_else(|error| panic!("execute deployment: {error}"));

		assert_eq!(runner.calls.len(), 1);
		assert!(confirmer.prompts.is_empty());
	}

	#[test]
	fn remote_execution_requires_confirmation_unless_yes() {
		let fixture = Fixture::new();
		let plan = prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Devnet)))
			.unwrap_or_else(|error| panic!("prepare deployment: {error}"));
		let mut runner = FakeRunner::default();
		let mut confirmer = rejecting_confirmer();
		let error =
			execute_deployment(&plan, false, false, &mut runner, &mut confirmer).unwrap_err();
		assert!(matches!(error, DeployError::ConfirmationRequired));
		assert!(runner.calls.is_empty());
		assert_eq!(confirmer.prompts.len(), 1);

		execute_deployment(&plan, true, false, &mut runner, &mut confirmer)
			.unwrap_or_else(|error| panic!("execute with yes: {error}"));
		assert_eq!(runner.calls.len(), 1);
	}

	#[test]
	fn unreadable_confirmation_fails_before_child_execution() {
		let fixture = Fixture::new();
		let plan = prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Devnet)))
			.unwrap_or_else(|error| panic!("prepare deployment: {error}"));
		let mut runner = FakeRunner::default();
		let mut confirmer = FakeConfirmer {
			confirmed: Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed")),
			prompts: Vec::new(),
		};
		let error =
			execute_deployment(&plan, false, false, &mut runner, &mut confirmer).unwrap_err();

		assert!(matches!(error, DeployError::ConfirmationRequired));
		assert!(runner.calls.is_empty());
	}

	#[test]
	fn terminal_confirmation_requires_the_exact_word() {
		let mut output = Vec::new();
		assert!(!read_deployment_confirmation(
			"prompt",
			false,
			&mut "deploy\n".as_bytes(),
			&mut output,
		)
		.unwrap_or_else(|error| panic!("non-terminal confirmation: {error}")));
		assert!(output.is_empty());

		assert!(
			read_deployment_confirmation("prompt", true, &mut "deploy\n".as_bytes(), &mut output,)
				.unwrap_or_else(|error| panic!("terminal confirmation: {error}"))
		);
		assert_eq!(output, b"prompt");

		output.clear();
		assert!(
			!read_deployment_confirmation("prompt", true, &mut "yes\n".as_bytes(), &mut output,)
				.unwrap_or_else(|error| panic!("rejected confirmation: {error}"))
		);
	}

	#[test]
	fn positive_confirmation_allows_remote_execution() {
		let fixture = Fixture::new();
		let plan =
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Testnet)))
				.unwrap_or_else(|error| panic!("prepare deployment: {error}"));
		let mut runner = FakeRunner::default();
		let mut confirmer = FakeConfirmer {
			confirmed: Ok(true),
			prompts: Vec::new(),
		};

		let approved = approve_deployment(&plan, false, false, &mut confirmer)
			.unwrap_or_else(|error| panic!("approve deployment: {error}"));
		assert!(runner.calls.is_empty());
		assert_eq!(confirmer.prompts.len(), 1);
		approved
			.execute(&mut runner)
			.unwrap_or_else(|error| panic!("execute approved deployment: {error}"));
		assert_eq!(runner.calls.len(), 1);
	}

	#[test]
	fn mainnet_needs_separate_acknowledgement() {
		let fixture = Fixture::new();
		let plan =
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::MainnetBeta)))
				.unwrap_or_else(|error| panic!("prepare deployment: {error}"));
		let mut runner = FakeRunner::default();
		let mut confirmer = rejecting_confirmer();

		let error =
			execute_deployment(&plan, true, false, &mut runner, &mut confirmer).unwrap_err();
		assert!(matches!(error, DeployError::MainnetNotAllowed));
		assert!(runner.calls.is_empty());

		execute_deployment(&plan, true, true, &mut runner, &mut confirmer)
			.unwrap_or_else(|error| panic!("execute acknowledged mainnet: {error}"));
		assert_eq!(runner.calls.len(), 1);

		let custom = prepare_deployment(&fixture.request(DeploymentTarget::RpcUrl(
			"https://rpc.example.com".to_owned(),
		)))
		.unwrap_or_else(|error| panic!("prepare custom remote: {error}"));
		let error =
			execute_deployment(&custom, true, false, &mut runner, &mut confirmer).unwrap_err();
		assert!(matches!(error, DeployError::MainnetNotAllowed));
		execute_deployment(&custom, true, true, &mut runner, &mut confirmer)
			.unwrap_or_else(|error| panic!("execute acknowledged custom remote: {error}"));
	}

	#[test]
	fn mainnet_acknowledgement_is_rejected_for_other_targets() {
		let fixture = Fixture::new();
		let plan = prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Devnet)))
			.unwrap_or_else(|error| panic!("prepare deployment: {error}"));
		let mut runner = FakeRunner::default();
		let mut confirmer = rejecting_confirmer();
		let error = execute_deployment(&plan, true, true, &mut runner, &mut confirmer).unwrap_err();

		assert!(matches!(
			error,
			DeployError::UnexpectedMainnetAcknowledgement
		));
		assert!(runner.calls.is_empty());
	}

	#[test]
	fn deployment_warnings_flag_self_authority_and_non_elf_artifacts() {
		let temp = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
		let elf = temp.path().join("program.so");
		fs::write(&elf, b"\x7fELF\x02\x01\x01").unwrap_or_else(|error| panic!("write: {error}"));
		let mut authority = vec![7_u8; 32];
		authority.extend([9_u8; 32]);
		let program_id = bs58::encode([3_u8; 32]).into_string();
		assert!(deployment_warnings(&elf, &authority, &program_id).is_empty());

		let self_owned = bs58::encode([9_u8; 32]).into_string();
		let warnings = deployment_warnings(&elf, &authority, &self_owned);
		assert_eq!(warnings.len(), 1);
		assert!(warnings[0].contains("also the upgrade authority"));

		let missing = temp.path().join("missing.so");
		let warnings = deployment_warnings(&missing, &authority, &program_id);
		assert!(warnings[0].contains("not an ELF shared object"));
	}

	#[cfg(unix)]
	#[test]
	fn deployment_snapshot_directory_is_owner_only() {
		use std::os::unix::fs::PermissionsExt;

		let directory = snapshot_directory_builder().tempdir();
		let directory = directory.unwrap_or_else(|error| panic!("create directory: {error}"));
		let metadata = fs::metadata(directory.path());
		let metadata = metadata.unwrap_or_else(|error| panic!("inspect directory: {error}"));
		let mode = metadata.permissions().mode();
		assert_eq!(mode & 0o777, 0o700);
	}

	#[test]
	fn child_start_and_failure_stop_the_plan() {
		let fixture = Fixture::new();
		let request = fixture.request(DeploymentTarget::Cluster(Cluster::Localnet));
		let plan = prepare_deployment(&request)
			.unwrap_or_else(|error| panic!("prepare deployment: {error}"));
		let mut confirmer = rejecting_confirmer();
		let mut start_failure = FakeRunner {
			calls: Vec::new(),
			results: VecDeque::from([Err(io::Error::new(io::ErrorKind::NotFound, "missing"))]),
		};
		let error = execute_deployment(&plan, false, false, &mut start_failure, &mut confirmer)
			.unwrap_err();
		assert!(matches!(error, DeployError::CommandStart { .. }));
		assert!(
			error.is_unsent(),
			"a program that never started sent nothing"
		);
		assert_eq!(start_failure.calls.len(), 1);

		let mut child_failure = FakeRunner {
			calls: Vec::new(),
			results: VecDeque::from([Ok(CommandStatus {
				success: false,
				code: Some(7),
			})]),
		};
		let error = execute_deployment(&plan, false, false, &mut child_failure, &mut confirmer)
			.unwrap_err();
		assert!(matches!(error, DeployError::CommandFailed { .. }));
		assert!(
			!error.is_unsent(),
			"a started program may have reached the cluster"
		);
		assert_eq!(child_failure.calls.len(), 1);

		let mut lost_child = FakeRunner {
			calls: Vec::new(),
			results: VecDeque::from([Err(child_wait_error(io::Error::new(
				io::ErrorKind::Interrupted,
				"wait failed",
			)))]),
		};
		let error =
			execute_deployment(&plan, false, false, &mut lost_child, &mut confirmer).unwrap_err();
		assert!(matches!(error, DeployError::CommandInterrupted { .. }));
		assert!(
			!error.is_unsent(),
			"a program whose exit was lost may have reached the cluster"
		);

		let mut signaled_child = FakeRunner {
			calls: Vec::new(),
			results: VecDeque::from([Ok(CommandStatus {
				success: false,
				code: None,
			})]),
		};
		let error = execute_deployment(&plan, false, false, &mut signaled_child, &mut confirmer)
			.unwrap_err();
		assert!(error.to_string().contains("terminated by signal"));
		assert_eq!(signaled_child.calls.len(), 1);
	}

	#[test]
	fn changed_inputs_are_rejected_immediately_before_deploy() {
		let fixture = Fixture::new();
		let plan =
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Localnet)))
				.unwrap_or_else(|error| panic!("prepare deployment: {error}"));
		fs::write(&fixture.program, b"changed SBF")
			.unwrap_or_else(|error| panic!("change program: {error}"));
		let mut runner = FakeRunner::default();
		let mut confirmer = rejecting_confirmer();
		let error =
			execute_deployment(&plan, false, false, &mut runner, &mut confirmer).unwrap_err();

		assert!(matches!(error, DeployError::InputsChanged));
		assert!(runner.calls.is_empty());

		let fixture = Fixture::new();
		let plan =
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Localnet)))
				.unwrap_or_else(|error| panic!("prepare deployment: {error}"));
		fs::remove_file(&fixture.authority)
			.unwrap_or_else(|error| panic!("remove authority: {error}"));
		let error =
			execute_deployment(&plan, false, false, &mut runner, &mut confirmer).unwrap_err();
		assert!(matches!(error, DeployError::InvalidFile { .. }));

		let fixture = Fixture::new();
		let plan =
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Localnet)))
				.unwrap_or_else(|error| panic!("prepare deployment: {error}"));
		fs::write(fixture.root.join("src/lib.rs"), "not valid Rust {")
			.unwrap_or_else(|error| panic!("change source: {error}"));
		let error =
			execute_deployment(&plan, false, false, &mut runner, &mut confirmer).unwrap_err();
		assert!(matches!(error, DeployError::Project { .. }));

		assert!(matches!(
			file_digest(&fixture.root.join("missing.so"), "program"),
			Err(DeployError::InvalidFile { .. })
		));
	}

	#[test]
	fn execution_uses_private_snapshots_for_local_and_override_commands() {
		for remote_command in [None, Some("deploy-wrapper --verbose".to_owned())] {
			let fixture = Fixture::new();
			let mut request = fixture.request(DeploymentTarget::Cluster(Cluster::Localnet));
			request.remote_command = remote_command;
			let plan = prepare_deployment(&request).expect("deployment should prepare");
			let originals = [
				plan.program(),
				plan.program_keypair()
					.expect("a conventional plan has a program keypair"),
				plan.upgrade_authority(),
				plan.payer(),
			]
			.into_iter()
			.map(PathBuf::from)
			.collect::<Vec<_>>();
			let expected_contents = originals
				.iter()
				.map(fs::read)
				.collect::<io::Result<Vec<_>>>()
				.expect("deployment inputs should be readable");
			let mut runner = InputSwapRunner {
				originals: originals.clone(),
				observed_paths: Vec::new(),
				observed_contents: Vec::new(),
			};

			execute_deployment(&plan, false, false, &mut runner, &mut rejecting_confirmer())
				.expect("deployment should execute");

			assert_eq!(runner.observed_contents, expected_contents);
			assert!(
				runner
					.observed_paths
					.iter()
					.zip(&originals)
					.all(|(observed, original)| observed != original)
			);
			assert!(runner.observed_paths.iter().all(|path| !path.exists()));
		}
	}

	#[test]
	fn snapshot_failures_are_reported_and_input_drift_is_rejected() {
		let directory_error = deployment_snapshot_directory(
			"/project",
			Err(io::Error::other("snapshot directory unavailable")),
		)
		.expect_err("snapshot creation should fail");
		assert!(matches!(directory_error, DeployError::Project { .. }));

		let temp = tempfile::tempdir().expect("temporary directory should be created");
		let missing = temp.path().join("missing");
		let copy_error = snapshot_input(&missing, &temp.path().join("copy"), "program")
			.expect_err("a missing source should fail closed");
		assert!(matches!(copy_error, DeployError::InvalidFile { .. }));

		#[cfg(unix)]
		{
			let permission_error = protect_snapshot_keypair(&missing, "fee payer")
				.expect_err("a missing keypair should not be protected");
			assert!(matches!(
				permission_error,
				DeployError::InvalidKeypair { .. }
			));
		}

		let fixture = Fixture::new();
		let mut plan =
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Localnet)))
				.expect("deployment should prepare");
		let approved_fingerprint = plan.input_fingerprint.clone();
		plan.input_fingerprint.program[0] ^= 1;
		let drift_error =
			validate_snapshot_matches_plan(&plan, Some(plan.program_id()), &approved_fingerprint)
				.expect_err("a mismatched fingerprint should fail closed");
		assert!(matches!(drift_error, DeployError::InputsChanged));
	}

	#[test]
	fn human_plan_lists_every_resolved_input() {
		let fixture = Fixture::new();
		let plan =
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Localnet)))
				.unwrap_or_else(|error| panic!("prepare deployment: {error}"));
		let output = plan.render_text();

		for expected in [
			plan.project_root(),
			plan.program(),
			plan.program_keypair()
				.expect("a conventional plan has a program keypair"),
			plan.upgrade_authority(),
			plan.payer(),
			plan.program_id(),
			plan.rpc_url(),
		] {
			assert!(output.contains(&diagnostic_quote(expected)));
		}
		assert!(format!("{:?}", DeploymentTarget::Cluster(Cluster::Localnet)).contains("Localnet"));
		assert!(format!("{plan:?}").contains("DeploymentPlan"));
	}

	#[test]
	fn remote_command_plan_exports_facts_and_executes_through_the_runner() {
		let fixture = Fixture::new();
		let mut request = fixture.request(DeploymentTarget::Cluster(Cluster::Localnet));
		request.remote_command = Some("deploy-wrapper --verbose".to_owned());
		let plan = prepare_deployment(&request)
			.unwrap_or_else(|error| panic!("prepare remote deployment: {error}"));

		let commands = plan.commands();
		assert_eq!(commands.len(), 1);
		#[cfg(unix)]
		let (shell, flag) = ("sh", "-c");
		#[cfg(not(unix))]
		let (shell, flag) = ("cmd", "/C");
		assert_eq!(commands[0].program, shell);
		assert_eq!(
			commands[0].args,
			vec![flag.to_owned(), "deploy-wrapper --verbose".to_owned()]
		);
		let env = commands[0]
			.env
			.iter()
			.cloned()
			.collect::<std::collections::BTreeMap<_, _>>();
		assert_eq!(env["PINA_DEPLOY_PROGRAM"], plan.program());
		assert_eq!(env["PINA_DEPLOY_PROGRAM_ID"], plan.program_id());
		assert_eq!(
			Some(env["PINA_DEPLOY_PROGRAM_KEYPAIR"].as_str()),
			plan.program_keypair()
		);
		assert_eq!(
			env["PINA_DEPLOY_UPGRADE_AUTHORITY"],
			plan.upgrade_authority()
		);
		assert_eq!(env["PINA_DEPLOY_PAYER"], plan.payer());
		assert_eq!(env["PINA_DEPLOY_RPC_URL"], plan.rpc_url());
		assert_eq!(env["PINA_DEPLOY_CLUSTER"], plan.cluster());

		let approved = approve_deployment(&plan, true, false, &mut rejecting_confirmer())
			.unwrap_or_else(|error| panic!("approve remote deployment: {error}"));
		let mut runner = FakeRunner::default();
		approved
			.execute(&mut runner)
			.unwrap_or_else(|error| panic!("execute remote deployment: {error}"));
		assert_eq!(runner.calls.len(), 1);
		assert_eq!(runner.calls[0].0, shell);
		assert_eq!(
			runner.calls[0].1,
			vec![flag.to_owned(), "deploy-wrapper --verbose".to_owned()]
		);
		assert_eq!(runner.calls[0].2, PathBuf::from(plan.project_root()));
	}

	#[test]
	fn diagnostic_quoting_escapes_control_characters() {
		assert_eq!(
			diagnostic_quote("line\nbreak\ttab"),
			r#""line\nbreak\ttab""#
		);

		let fixture = Fixture::new();
		let mut plan =
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Devnet)))
				.unwrap_or_else(|error| panic!("prepare deployment: {error}"));
		plan.program = "program\nwith-control.so".to_owned();
		let output = plan.render_text();
		let mut runner = FakeRunner::default();
		let mut confirmer = rejecting_confirmer();
		let error =
			execute_deployment(&plan, false, false, &mut runner, &mut confirmer).unwrap_err();

		assert!(matches!(error, DeployError::ConfirmationRequired));
		assert!(!output.contains("program\nwith-control"));
		assert!(output.contains(r#""program\nwith-control.so""#));
		assert!(!confirmer.prompts[0].contains("program\nwith-control"));
		assert!(confirmer.prompts[0].contains(r#""program\nwith-control.so""#));
	}

	#[test]
	fn diagnostic_redaction_handles_every_url_shape() {
		assert_eq!(redact_rpc_for_diagnostic("relative"), "relative");
		assert_eq!(
			redact_rpc_for_diagnostic("https://rpc.example.com/#sentinel"),
			"https://rpc.example.com/#<redacted>"
		);
		assert_eq!(
			redact_rpc_for_diagnostic("https://rpc.example.com/?key=sentinel#sentinel"),
			"https://rpc.example.com/?<redacted>#<redacted>"
		);
	}

	#[cfg(unix)]
	#[test]
	fn non_utf8_plan_path_fails_closed() {
		use std::ffi::OsString;
		use std::os::unix::ffi::OsStringExt;

		let non_utf8 = PathBuf::from(OsString::from_vec(vec![0xff]));
		assert!(matches!(
			path_string(&non_utf8, "program"),
			Err(DeployError::NonUtf8Path { .. })
		));
	}

	fn canonical(path: &Path) -> String {
		fs::canonicalize(path)
			.unwrap_or_else(|error| panic!("canonicalize {}: {error}", path.display()))
			.to_string_lossy()
			.into_owned()
	}

	fn path(path: &Path) -> String {
		path.to_string_lossy().into_owned()
	}

	#[test]
	fn pda_upgrade_authority_buffer_only_and_mainnet_eoa_warning() {
		let fixture = Fixture::new();
		let loader =
			solana_address::Address::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");
		let (pda_authority, _) =
			solana_address::Address::find_program_address(&[b"pq-governance"], &loader);
		assert!(!is_on_curve_ed25519(pda_authority.as_array()));

		// `UpgradeAuthority::from_cli_arg` distinguishes existing keypair files,
		// bare base58 pubkeys, and missing paths.
		assert_eq!(
			UpgradeAuthority::from_cli_arg(&path(&fixture.authority)),
			UpgradeAuthority::Keypair(fixture.authority.clone())
		);
		assert_eq!(
			UpgradeAuthority::from_cli_arg(&pda_authority.to_string()),
			UpgradeAuthority::Address(pda_authority.to_string())
		);
		assert_eq!(
			UpgradeAuthority::from_cli_arg("/nonexistent/authority.json"),
			UpgradeAuthority::Keypair(PathBuf::from("/nonexistent/authority.json"))
		);

		// Bare pubkey without --buffer-only or --remote-command is rejected cleanly.
		let missing_buffer_only = DeploymentRequest {
			upgrade_authority: UpgradeAuthority::Address(pda_authority.to_string()),
			buffer_only: false,
			..fixture.request(DeploymentTarget::Cluster(Cluster::MainnetBeta))
		};
		assert!(matches!(
			prepare_deployment(&missing_buffer_only),
			Err(DeployError::AddressAuthorityRequiresBufferOnly { .. })
		));

		// Off-curve PDA + --buffer-only plans `write-buffer` + handoff without an EOA warning.
		let pda_buffer_plan = prepare_deployment(&DeploymentRequest {
			upgrade_authority: UpgradeAuthority::Address(pda_authority.to_string()),
			buffer_only: true,
			..fixture.request(DeploymentTarget::Cluster(Cluster::MainnetBeta))
		})
		.unwrap_or_else(|error| panic!("PDA buffer plan should succeed: {error}"));
		assert!(pda_buffer_plan.buffer_only());
		assert!(format!("{pda_buffer_plan:?}").contains("buffer_only: true"));
		let write_cmd = &pda_buffer_plan.commands()[0];
		assert_eq!(write_cmd.program, "solana");
		assert_eq!(
			write_cmd.args,
			vec![
				"program",
				"write-buffer",
				pda_buffer_plan.program(),
				"--buffer-authority",
				pda_buffer_plan.payer(),
				"--fee-payer",
				pda_buffer_plan.payer(),
				"--url",
				pda_buffer_plan.rpc_url(),
				"--keypair",
				pda_buffer_plan.payer(),
				"--commitment",
				"finalized",
			]
		);
		let handoff = pda_buffer_plan
			.handoff_command()
			.expect("buffer-only plans include a handoff command");
		assert_eq!(handoff.program, "solana");
		assert_eq!(
			handoff.args,
			vec![
				"program",
				"set-buffer-authority",
				"<BUFFER_PUBKEY>",
				"--new-buffer-authority",
				&pda_authority.to_string(),
				"--buffer-authority",
				pda_buffer_plan.payer(),
				"--fee-payer",
				pda_buffer_plan.payer(),
				"--url",
				pda_buffer_plan.rpc_url(),
				"--keypair",
				pda_buffer_plan.payer(),
				"--commitment",
				"finalized",
			]
		);
		assert!(
			!pda_buffer_plan
				.warnings
				.iter()
				.any(|warning| warning.contains("on-curve Ed25519")),
			"off-curve PDA must not trigger EOA warning: {:?}",
			pda_buffer_plan.warnings
		);
		let text = pda_buffer_plan.render_text();
		assert!(text.contains("write-buffer"));
		assert!(text.contains("set-buffer-authority"));
		assert!(text.contains("Governance upgrade instruction (BPFLoaderUpgradeable::Upgrade)"));
		assert!(text.contains("Data b64: AwAAAA=="));
		assert!(text.contains("program_data:"));
		assert!(text.contains("(signer)"));
		assert!(text.contains("(readonly)"));
		let proposal = pda_buffer_plan
			.upgrade_proposal()
			.expect("buffer-only plans include a governance upgrade proposal");
		assert_eq!(proposal.program_id, BPF_LOADER_UPGRADEABLE_ID);
		assert_eq!(proposal.instruction_data_base64, "AwAAAA==");
		assert_eq!(proposal.accounts.len(), 7);
		assert_eq!(proposal.accounts[1].address, pda_buffer_plan.program_id());
		assert_eq!(proposal.accounts[2].address, "<BUFFER_PUBKEY>");
		assert_eq!(proposal.accounts[6].address, pda_authority.to_string());
		assert!(proposal.accounts[6].signer);
		let json_value = serde_json::to_value(&pda_buffer_plan)
			.unwrap_or_else(|error| panic!("serialize plan: {error}"));
		assert_eq!(json_value["buffer_only"], true);
		assert_eq!(
			json_value["handoff_command"]["args"][1],
			"set-buffer-authority"
		);
		assert_eq!(
			json_value["upgrade_proposal"]["instruction_data_base64"],
			"AwAAAA=="
		);
		assert_eq!(
			json_value["upgrade_proposal"]["accounts"][6]["address"],
			pda_authority.to_string()
		);

		// Executing the approved buffer-only plan captures inputs without reading a keypair file
		// for the address authority and runs `write-buffer`.
		let mut runner = FakeRunner::default();
		let mut confirmer = FakeConfirmer {
			confirmed: Ok(true),
			prompts: Vec::new(),
		};
		let approved = approve_deployment(&pda_buffer_plan, true, true, &mut confirmer)
			.unwrap_or_else(|error| panic!("approve PDA buffer plan: {error}"));
		approved
			.execute(&mut runner)
			.unwrap_or_else(|error| panic!("execute PDA buffer plan: {error}"));
		assert_eq!(runner.calls.len(), 1);
		assert_eq!(runner.calls[0].1[1], "write-buffer");

		// Bare pubkey with --remote-command is allowed without --buffer-only.
		let pda_remote_plan = prepare_deployment(&DeploymentRequest {
			upgrade_authority: UpgradeAuthority::Address(pda_authority.to_string()),
			buffer_only: false,
			remote_command: Some("echo remote-upgrade".to_owned()),
			..fixture.request(DeploymentTarget::Cluster(Cluster::Devnet))
		})
		.unwrap_or_else(|error| panic!("PDA remote plan should succeed: {error}"));
		assert!(!pda_remote_plan.buffer_only());
		assert!(pda_remote_plan.handoff_command().is_none());
		assert!(pda_remote_plan.upgrade_proposal().is_none());

		// Mainnet with an on-curve Ed25519 keypair emits the post-quantum EOA + Ed25519-PoKoS
		// warning, while Devnet does not.
		let authority_bytes = read_keypair_with_digest(&fixture.authority, "upgrade authority")
			.unwrap()
			.0;
		let mut authority_pubkey = [0u8; 32];
		authority_pubkey.copy_from_slice(&authority_bytes[32..64]);
		assert!(is_on_curve_ed25519(&authority_pubkey));

		let eoa_mainnet =
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::MainnetBeta)))
				.unwrap_or_else(|error| panic!("mainnet EOA plan: {error}"));
		assert!(
			eoa_mainnet.warnings.iter().any(|warning| {
				warning.contains("on-curve Ed25519") && warning.contains("Ed25519-PoKoS")
			}),
			"mainnet on-curve EOA should emit post-quantum + PoKoS warning: {:?}",
			eoa_mainnet.warnings
		);
		assert!(eoa_mainnet.handoff_command().is_none());
		assert!(eoa_mainnet.upgrade_proposal().is_none());

		let eoa_devnet =
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Devnet)))
				.unwrap_or_else(|error| panic!("devnet EOA plan: {error}"));
		assert!(
			!eoa_devnet
				.warnings
				.iter()
				.any(|warning| warning.contains("on-curve Ed25519")),
			"devnet EOA should not trigger mainnet post-quantum warning: {:?}",
			eoa_devnet.warnings
		);

		// Invalid bare address returns InvalidFile even with --buffer-only.
		let failing = DeploymentRequest {
			upgrade_authority: UpgradeAuthority::Address("not-a-pubkey".to_owned()),
			buffer_only: true,
			..fixture.request(DeploymentTarget::Cluster(Cluster::Devnet))
		};
		assert!(matches!(
			prepare_deployment(&failing),
			Err(DeployError::InvalidFile {
				kind: "upgrade authority",
				..
			})
		));
	}

	#[test]
	fn immutable_deployment_plans_and_executes_final_authority_revocation() {
		let fixture = Fixture::new();

		// `--immutable` conflicts with `--buffer-only` and `--remote-command`.
		let conflict_buffer = DeploymentRequest {
			buffer_only: true,
			immutable: true,
			..fixture.request(DeploymentTarget::Cluster(Cluster::Devnet))
		};
		assert!(matches!(
			prepare_deployment(&conflict_buffer),
			Err(DeployError::ImmutableRequiresDirectDeploy)
		));
		let conflict_remote = DeploymentRequest {
			remote_command: Some("echo custom".to_owned()),
			immutable: true,
			..fixture.request(DeploymentTarget::Cluster(Cluster::Devnet))
		};
		assert!(matches!(
			prepare_deployment(&conflict_remote),
			Err(DeployError::ImmutableRequiresDirectDeploy)
		));

		// `--immutable` on mainnet schedules deploy + set-upgrade-authority --final,
		// emits permanence warning, and suppresses the ongoing on-curve EOA warning.
		let plan = prepare_deployment(&DeploymentRequest {
			immutable: true,
			..fixture.request(DeploymentTarget::Cluster(Cluster::MainnetBeta))
		})
		.unwrap_or_else(|error| panic!("immutable plan should succeed: {error}"));
		assert!(plan.immutable());
		assert!(format!("{plan:?}").contains("immutable: true"));
		let commands = plan.commands();
		assert_eq!(commands.len(), 2);
		assert_eq!(commands[0].args[1], "deploy");
		assert_eq!(commands[1].args[1], "set-upgrade-authority");
		assert_eq!(commands[1].args[2], plan.program_id());
		assert_eq!(commands[1].args[3], "--final");
		assert!(
			plan.warnings
				.iter()
				.any(|warning| warning.contains("--immutable") && warning.contains("--final")),
			"expected immutable permanence warning: {:?}",
			plan.warnings
		);
		assert!(
			!plan
				.warnings
				.iter()
				.any(|warning| warning.contains("on-curve Ed25519")),
			"immutable deploy revokes the EOA authority immediately: {:?}",
			plan.warnings
		);
		let json_value = serde_json::to_value(&plan).unwrap();
		assert_eq!(json_value["immutable"], true);
		assert_eq!(json_value["commands"][1]["args"][3], "--final");

		let mut runner = FakeRunner::default();
		let mut confirmer = FakeConfirmer {
			confirmed: Ok(true),
			prompts: Vec::new(),
		};
		let approved = approve_deployment(&plan, true, true, &mut confirmer)
			.unwrap_or_else(|error| panic!("approve immutable plan: {error}"));
		approved
			.execute(&mut runner)
			.unwrap_or_else(|error| panic!("execute immutable plan: {error}"));
		assert_eq!(runner.calls.len(), 2);
		assert_eq!(runner.calls[0].1[1], "deploy");
		assert_eq!(runner.calls[1].1[1], "set-upgrade-authority");
		assert_eq!(runner.calls[1].1[3], "--final");
	}

	#[test]
	fn deployment_plan_and_rehearsed_plan_declare_exact_serde_struct_lengths() {
		use serde::Serializer as _;
		use serde::ser::Error as _;
		use serde::ser::Impossible;
		use serde::ser::SerializeStruct;

		#[derive(Debug)]
		struct LenErr;

		impl fmt::Display for LenErr {
			fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
				f.write_str("struct-only serializer")
			}
		}

		impl std::error::Error for LenErr {}

		impl serde::ser::Error for LenErr {
			fn custom<T: fmt::Display>(_msg: T) -> Self {
				Self
			}
		}

		struct LenRecorder {
			declared: usize,
			actual: usize,
		}

		impl SerializeStruct for LenRecorder {
			type Error = LenErr;
			type Ok = usize;

			fn serialize_field<T: ?Sized + Serialize>(
				&mut self,
				_key: &'static str,
				_value: &T,
			) -> Result<(), LenErr> {
				self.actual += 1;
				Ok(())
			}

			fn end(self) -> Result<usize, LenErr> {
				assert_eq!(
					self.actual, self.declared,
					"serialize_struct declared {} fields but emitted {}",
					self.declared, self.actual
				);
				Ok(self.declared)
			}
		}

		struct StructLenSerializer;

		impl serde::Serializer for StructLenSerializer {
			type Error = LenErr;
			type Ok = usize;
			type SerializeMap = Impossible<usize, LenErr>;
			type SerializeSeq = Impossible<usize, LenErr>;
			type SerializeStruct = LenRecorder;
			type SerializeStructVariant = Impossible<usize, LenErr>;
			type SerializeTuple = Impossible<usize, LenErr>;
			type SerializeTupleStruct = Impossible<usize, LenErr>;
			type SerializeTupleVariant = Impossible<usize, LenErr>;

			fn serialize_bool(self, _: bool) -> Result<usize, LenErr> {
				Err(LenErr)
			}

			fn serialize_i8(self, _: i8) -> Result<usize, LenErr> {
				Err(LenErr)
			}

			fn serialize_i16(self, _: i16) -> Result<usize, LenErr> {
				Err(LenErr)
			}

			fn serialize_i32(self, _: i32) -> Result<usize, LenErr> {
				Err(LenErr)
			}

			fn serialize_i64(self, _: i64) -> Result<usize, LenErr> {
				Err(LenErr)
			}

			fn serialize_u8(self, _: u8) -> Result<usize, LenErr> {
				Err(LenErr)
			}

			fn serialize_u16(self, _: u16) -> Result<usize, LenErr> {
				Err(LenErr)
			}

			fn serialize_u32(self, _: u32) -> Result<usize, LenErr> {
				Err(LenErr)
			}

			fn serialize_u64(self, _: u64) -> Result<usize, LenErr> {
				Err(LenErr)
			}

			fn serialize_f32(self, _: f32) -> Result<usize, LenErr> {
				Err(LenErr)
			}

			fn serialize_f64(self, _: f64) -> Result<usize, LenErr> {
				Err(LenErr)
			}

			fn serialize_char(self, _: char) -> Result<usize, LenErr> {
				Err(LenErr)
			}

			fn serialize_str(self, _: &str) -> Result<usize, LenErr> {
				Err(LenErr)
			}

			fn serialize_bytes(self, _: &[u8]) -> Result<usize, LenErr> {
				Err(LenErr)
			}

			fn serialize_none(self) -> Result<usize, LenErr> {
				Err(LenErr)
			}

			fn serialize_some<T: ?Sized + Serialize>(self, _: &T) -> Result<usize, LenErr> {
				Err(LenErr)
			}

			fn serialize_unit(self) -> Result<usize, LenErr> {
				Err(LenErr)
			}

			fn serialize_unit_struct(self, _: &'static str) -> Result<usize, LenErr> {
				Err(LenErr)
			}

			fn serialize_unit_variant(
				self,
				_: &'static str,
				_: u32,
				_: &'static str,
			) -> Result<usize, LenErr> {
				Err(LenErr)
			}

			fn serialize_newtype_struct<T: ?Sized + Serialize>(
				self,
				_: &'static str,
				_: &T,
			) -> Result<usize, LenErr> {
				Err(LenErr)
			}

			fn serialize_newtype_variant<T: ?Sized + Serialize>(
				self,
				_: &'static str,
				_: u32,
				_: &'static str,
				_: &T,
			) -> Result<usize, LenErr> {
				Err(LenErr)
			}

			fn serialize_seq(self, _: Option<usize>) -> Result<Self::SerializeSeq, LenErr> {
				Err(LenErr)
			}

			fn serialize_tuple(self, _: usize) -> Result<Self::SerializeTuple, LenErr> {
				Err(LenErr)
			}

			fn serialize_tuple_struct(
				self,
				_: &'static str,
				_: usize,
			) -> Result<Self::SerializeTupleStruct, LenErr> {
				Err(LenErr)
			}

			fn serialize_tuple_variant(
				self,
				_: &'static str,
				_: u32,
				_: &'static str,
				_: usize,
			) -> Result<Self::SerializeTupleVariant, LenErr> {
				Err(LenErr)
			}

			fn serialize_map(self, _: Option<usize>) -> Result<Self::SerializeMap, LenErr> {
				Err(LenErr)
			}

			fn serialize_struct(
				self,
				_: &'static str,
				len: usize,
			) -> Result<Self::SerializeStruct, LenErr> {
				Ok(LenRecorder {
					declared: len,
					actual: 0,
				})
			}

			fn serialize_struct_variant(
				self,
				_: &'static str,
				_: u32,
				_: &'static str,
				_: usize,
			) -> Result<Self::SerializeStructVariant, LenErr> {
				Err(LenErr)
			}
		}

		// Exercise LenErr & non-struct paths of the test harness.
		assert_eq!(format!("{}", LenErr::custom("x")), "struct-only serializer");
		assert!(StructLenSerializer.serialize_bool(false).is_err());
		assert!(StructLenSerializer.serialize_i8(0).is_err());
		assert!(StructLenSerializer.serialize_i16(0).is_err());
		assert!(StructLenSerializer.serialize_i32(0).is_err());
		assert!(StructLenSerializer.serialize_i64(0).is_err());
		assert!(StructLenSerializer.serialize_u8(0).is_err());
		assert!(StructLenSerializer.serialize_u16(0).is_err());
		assert!(StructLenSerializer.serialize_u32(0).is_err());
		assert!(StructLenSerializer.serialize_u64(0).is_err());
		assert!(StructLenSerializer.serialize_f32(0.0).is_err());
		assert!(StructLenSerializer.serialize_f64(0.0).is_err());
		assert!(StructLenSerializer.serialize_char('a').is_err());
		assert!(StructLenSerializer.serialize_str("").is_err());
		assert!(StructLenSerializer.serialize_bytes(&[]).is_err());
		assert!(StructLenSerializer.serialize_none().is_err());
		assert!(StructLenSerializer.serialize_some(&1u8).is_err());
		assert!(StructLenSerializer.serialize_unit().is_err());
		assert!(StructLenSerializer.serialize_unit_struct("U").is_err());
		assert!(
			StructLenSerializer
				.serialize_unit_variant("E", 0, "V")
				.is_err()
		);
		assert!(
			StructLenSerializer
				.serialize_newtype_struct("N", &1u8)
				.is_err()
		);
		assert!(
			StructLenSerializer
				.serialize_newtype_variant("E", 0, "V", &1u8)
				.is_err()
		);
		assert!(StructLenSerializer.serialize_seq(None).is_err());
		assert!(StructLenSerializer.serialize_tuple(0).is_err());
		assert!(StructLenSerializer.serialize_tuple_struct("T", 0).is_err());
		assert!(
			StructLenSerializer
				.serialize_tuple_variant("E", 0, "V", 0)
				.is_err()
		);
		assert!(StructLenSerializer.serialize_map(None).is_err());
		assert!(
			StructLenSerializer
				.serialize_struct_variant("E", 0, "V", 0)
				.is_err()
		);

		let fixture = Fixture::new();
		fs::write(&fixture.program, b"\x7fELF\x02\x01\x01\x00").expect("write elf header");
		let distinct_authority = SigningKey::from_bytes(&[9u8; 32]);
		let mut authority_bytes = distinct_authority.to_bytes().to_vec();
		authority_bytes.extend_from_slice(&distinct_authority.verifying_key().to_bytes());
		fs::write(
			&fixture.authority,
			serde_json::to_vec(&authority_bytes).expect("serialize distinct authority"),
		)
		.expect("write distinct authority");
		let minimal =
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::Devnet)))
				.expect("minimal devnet plan");
		let mainnet_eoa =
			prepare_deployment(&fixture.request(DeploymentTarget::Cluster(Cluster::MainnetBeta)))
				.expect("mainnet EOA plan");
		let immutable_plan = prepare_deployment(&DeploymentRequest {
			immutable: true,
			..fixture.request(DeploymentTarget::Cluster(Cluster::MainnetBeta))
		})
		.expect("immutable plan");
		let program_addr: solana_address::Address =
			minimal.program_id().parse().expect("program id");
		let (pda_authority, _) =
			solana_address::Address::find_program_address(&[b"authority"], &program_addr);
		let pda_buffer_plan = prepare_deployment(&DeploymentRequest {
			upgrade_authority: UpgradeAuthority::Address(pda_authority.to_string()),
			buffer_only: true,
			..fixture.request(DeploymentTarget::Cluster(Cluster::MainnetBeta))
		})
		.expect("pda buffer plan");
		let eoa_buffer_plan = prepare_deployment(&DeploymentRequest {
			buffer_only: true,
			..fixture.request(DeploymentTarget::Cluster(Cluster::MainnetBeta))
		})
		.expect("eoa buffer plan");

		let rehearsal = RehearsalReport {
			schema_version: 1,
			cluster: "devnet".to_owned(),
			program_id: minimal.program_id().to_owned(),
			deployed_sha256: "a".repeat(64),
			candidate_sha256: "b".repeat(64),
			slot: 1,
			summary: crate::rehearse::RehearsalSummary::default(),
			instructions: Vec::new(),
			transactions: Vec::new(),
		};

		for (plan, expected_len) in [
			(&minimal, 11),
			(&mainnet_eoa, 12),
			(&immutable_plan, 13),
			(&pda_buffer_plan, 14),
			(&eoa_buffer_plan, 15),
		] {
			let declared = plan
				.serialize(StructLenSerializer)
				.expect("exact DeploymentPlan struct length");
			assert_eq!(declared, expected_len);
			let json_len = serde_json::to_value(plan)
				.expect("json value")
				.as_object()
				.expect("json object")
				.len();
			assert_eq!(declared, json_len);

			let rehearsed = RehearsedDeploymentPlan {
				plan,
				rehearsal: &rehearsal,
			};
			let rehearsed_declared = rehearsed
				.serialize(StructLenSerializer)
				.expect("exact RehearsedDeploymentPlan struct length");
			assert_eq!(rehearsed_declared, expected_len + 1);
			let rehearsed_json_len = serde_json::to_value(&rehearsed)
				.expect("rehearsed json value")
				.as_object()
				.expect("rehearsed json object")
				.len();
			assert_eq!(rehearsed_declared, rehearsed_json_len);
		}
	}

	#[test]
	fn split_windows_cmd_args_matches_only_cmd_c_with_command() {
		let os = OsStr::new;
		let args = |items: &[&str]| items.iter().map(OsString::from).collect::<Vec<_>>();
		assert_eq!(
			split_windows_cmd_args(os("cmd"), &args(&["/C", "echo \"a b\""])),
			Some((os("/C"), os("echo \"a b\"")))
		);
		assert_eq!(
			split_windows_cmd_args(os("sh"), &args(&["/C", "echo hi"])),
			None
		);
		assert_eq!(
			split_windows_cmd_args(os("cmd"), &args(&["/K", "echo hi"])),
			None
		);
		assert_eq!(split_windows_cmd_args(os("cmd"), &args(&["/C"])), None);
		assert_eq!(split_windows_cmd_args(os("cmd"), &args(&[])), None);

		let mut stderr_runner = StderrCommandRunner;
		#[cfg(windows)]
		let (prog, run_args) = (os("cmd"), args(&["/C", "exit /b 0"]));
		#[cfg(not(windows))]
		let (prog, run_args) = (os("true"), Vec::new());
		let status = stderr_runner
			.run(prog, &run_args, &[], Path::new("."))
			.expect("stderr runner succeeds");
		assert!(status.success);
		assert_eq!(status.code, Some(0));
	}
}

#[cfg(all(test, windows))]
mod windows_remote_command_tests {
	use super::*;

	/// The `if` comparison only balances when the quotes reach cmd.exe
	/// intact; runtime quote-escaping mangles them and cmd exits nonzero.
	#[test]
	fn system_runner_passes_nested_quotes_through_cmd_intact() {
		let mut runner = SystemCommandRunner;
		let command = OsString::from("if \"a b\" == \"a b\" (exit /b 0) else (exit /b 1)");
		let status = runner
			.run(
				OsStr::new("cmd"),
				&[OsString::from("/C"), command],
				&[],
				Path::new("."),
			)
			.expect("run cmd");
		assert!(
			status.success,
			"nested quotes must survive the cmd.exe round trip: {:?}",
			status.code
		);

		// And the same runner surfaces a genuine nonzero exit.
		let failing = runner
			.run(
				OsStr::new("cmd"),
				&[OsString::from("/C"), OsString::from("exit /b 7")],
				&[],
				Path::new("."),
			)
			.expect("run cmd failure");
		assert_eq!(failing.code, Some(7));
	}
}
