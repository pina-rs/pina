//! Native Rust canonical IDL fetch, diff, and publication through Solana's
//! Program Metadata Program (`ProgM6JCCvbYkfKqJYHePx4xxSUSqJp7rh8Lyv7nk7S`).
//!
//! Shares legacy transaction compilation, Ed25519 signing, PMP PDA derivation,
//! 96-byte header decoding, zlib compression, and chunked buffer planning with
//! [`crate::verify_anchor`] so the entire release pipeline has zero Node.js /
//! `npx` runtime dependency.

use std::fmt;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::str::FromStr;
use std::time::Duration;

use atomic_write_file::AtomicWriteFile;
use ed25519_dalek::SigningKey;
use serde::Serialize;
use serde_json::Value;
use solana_address::Address;

use crate::generate_idl;
use crate::project::Project;
use crate::rehearse::rpc::JsonRpc;
use crate::solana_loader::fetch_deployed_program;
use crate::verification::Cluster;
use crate::verification::ExportEncoding;
use crate::verify_anchor::AnchorError;
use crate::verify_anchor::DEFAULT_CONFIRM_ATTEMPTS;
use crate::verify_anchor::DEFAULT_CONFIRM_POLL_INTERVAL;
use crate::verify_anchor::DEFAULT_RPC_TIMEOUT;
use crate::verify_anchor::PMP_IDL_SEED;
use crate::verify_anchor::PMP_PROGRAM_ID;
use crate::verify_anchor::PmpWriteRequest;
use crate::verify_anchor::compile_legacy_message;
use crate::verify_anchor::compress_zlib;
use crate::verify_anchor::derive_pmp_pda_with_seed;
use crate::verify_anchor::encode_wire_transaction;
use crate::verify_anchor::fetch_latest_blockhash;
use crate::verify_anchor::fetch_optional_account;
use crate::verify_anchor::parse_pmp_metadata_bytes;
use crate::verify_anchor::plan_pmp_metadata_write;
use crate::verify_anchor::send_and_confirm_transaction;
use crate::verify_anchor::sign_legacy_transaction;
use crate::verify_anchor::unsigned_legacy_transaction;

const MAX_IDL_BYTES: u64 = 16_777_216;

/// Errors returned by canonical IDL network workflows.
#[derive(Debug, thiserror::Error)]
pub enum IdlMetadataError {
	#[error(transparent)]
	Project(#[from] crate::project::ProjectError),

	#[error("Failed to generate the local IDL: {0}")]
	Generate(#[from] crate::error::IdlError),

	#[error("Could not read {path:?}: {source}")]
	Read {
		path: PathBuf,
		source: std::io::Error,
	},

	#[error("Could not write {path:?}: {source}")]
	Write {
		path: PathBuf,
		source: std::io::Error,
	},

	#[error("Invalid IDL JSON at {path:?}: {source}")]
	Json {
		path: PathBuf,
		source: serde_json::Error,
	},

	#[error("Invalid Codama IDL at {path:?}: {reason}")]
	InvalidIdl { path: PathBuf, reason: String },

	#[error("Invalid program address {value:?}")]
	InvalidAddress { value: String },

	#[error("IDL program address {idl} does not match requested program {requested}")]
	ProgramMismatch { idl: String, requested: String },

	#[error("Invalid cluster `{cluster}`: {reason}")]
	InvalidCluster { cluster: String, reason: String },

	#[error("Invalid keypair file {path:?}: {reason}")]
	InvalidKeypair { path: PathBuf, reason: String },

	#[error("Invalid publication signer configuration: {reason}")]
	InvalidSignerConfiguration { reason: &'static str },

	#[error(
		"publishing a canonical IDL to mainnet or a custom remote RPC requires passing \
		 `--allow-mainnet`"
	)]
	MainnetAcknowledgementRequired,

	#[error("Unsupported export encoding `{value}`; expected `base64` or `base58`")]
	UnsupportedExportEncoding { value: String },

	#[error("No canonical Program Metadata IDL account found for program {program_id} (PDA {pda})")]
	NotFound { program_id: String, pda: String },

	#[error(
		"canonical IDL publication requires an upgradeable program with an active ProgramData \
		 account"
	)]
	CanonicalRequiresProgramData,

	#[error(transparent)]
	Anchor(#[from] AnchorError),

	#[error("Unsafe filesystem path {path:?}: {reason}")]
	UnsafePath { path: PathBuf, reason: String },
}

/// A validated local Codama IDL document.
#[derive(Debug, Clone)]
pub struct LocalIdl {
	pub path: PathBuf,
	pub program_id: String,
	pub value: Value,
}

/// Result of semantically comparing two JSON IDLs.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdlDiff {
	pub equal: bool,
	pub program_id: String,
	pub local: Value,
	pub on_chain: Value,
}

/// Target RPC options for native Rust Program Metadata operations.
#[derive(Clone)]
pub struct ClientOptions {
	pub cluster: String,
}

impl fmt::Debug for ClientOptions {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter
			.debug_struct("ClientOptions")
			.field("cluster", &"<redacted>")
			.finish()
	}
}

/// Options for a canonical IDL publication.
#[derive(Debug)]
pub struct PublishOptions<'a> {
	pub local: &'a LocalIdl,
	pub authority: Option<&'a Path>,
	pub payer: Option<&'a Path>,
	pub priority_fee: u64,
	pub export: bool,
	pub export_authority: Option<&'a str>,
	pub export_encoding: &'a str,
	pub allow_mainnet: bool,
}

/// Load a generated or file-backed IDL and enforce the Codama root contract.
///
/// # Errors
///
/// Returns an error when project discovery, generation, file access, JSON
/// parsing, or Codama root validation fails.
pub fn load_local_idl(
	project_dir: &Path,
	file: Option<&Path>,
) -> Result<LocalIdl, IdlMetadataError> {
	let (path, value) = if let Some(path) = file {
		let metadata = std::fs::metadata(path).map_err(read_error(path))?;

		if !metadata.is_file() {
			return Err(IdlMetadataError::InvalidIdl {
				path: path.to_path_buf(),
				reason: "IDL path is not a regular file".to_owned(),
			});
		}

		if metadata.len() > MAX_IDL_BYTES {
			return Err(IdlMetadataError::InvalidIdl {
				path: path.to_path_buf(),
				reason: format!("IDL exceeds the {MAX_IDL_BYTES}-byte safety limit"),
			});
		}

		ensure_safe_path(path, true)?;
		let bytes = std::fs::read(path).map_err(read_error(path))?;
		let value = serde_json::from_slice(&bytes).map_err(json_error(path))?;

		(path.to_path_buf(), value)
	} else {
		let project = Project::discover(project_dir)?;
		let root = generate_idl(&project.program_dir, Some(&project.library_name))?;
		let value = crate::codama_root_to_value(&root)
			.unwrap_or_else(|error| panic!("Codama RootNode serialization failed: {error}"));

		(
			project
				.idl_dir
				.join(format!("{}.json", project.library_name)),
			value,
		)
	};
	let program_id = idl_program_id(&value, &path)?;

	Ok(LocalIdl {
		path,
		program_id,
		value,
	})
}

/// Resolve and validate a requested program ID against the IDL when available.
///
/// # Errors
///
/// Returns an error for malformed addresses or an IDL/target mismatch.
pub fn resolve_program_id(
	requested: Option<&str>,
	local: Option<&LocalIdl>,
) -> Result<String, IdlMetadataError> {
	let value = requested
		.or_else(|| local.map(|idl| idl.program_id.as_str()))
		.ok_or_else(|| {
			IdlMetadataError::InvalidIdl {
				path: PathBuf::from("<local project>"),
				reason: "program ID is unavailable; pass --program-id".to_owned(),
			}
		})?;
	let normalized = parse_address(value)?;

	if let Some(local) = local
		&& local.program_id != normalized
	{
		return Err(IdlMetadataError::ProgramMismatch {
			idl: local.program_id.clone(),
			requested: normalized,
		});
	}

	Ok(normalized)
}

/// Parse an explicit cluster moniker or in-process HTTP(S) RPC URL (including
/// paid RPC paths and query parameters).
///
/// # Errors
///
/// Returns an error for URLs containing credentials, fragments, control
/// characters, or non-loopback plaintext HTTP.
pub fn rpc_url(cluster: &str) -> Result<String, IdlMetadataError> {
	parse_cluster_target(cluster).map(|target| target.rpc().to_owned())
}

/// Return a credential-free cluster label suitable for terminal or JSON output.
#[must_use]
pub fn cluster_display(cluster: &str) -> String {
	Cluster::from_rpc_target(cluster).map_or_else(
		|_| "<redacted>".to_owned(),
		|target| target.display_name().to_owned(),
	)
}

/// Validate a Solana JSON keypair without printing its contents.
///
/// # Errors
///
/// Returns an error unless the file is a regular file containing exactly 64 bytes.
pub fn validate_keypair(path: &Path) -> Result<String, IdlMetadataError> {
	validated_signing_key(path).map(|(address, _)| address.to_string())
}

fn validated_signing_key(path: &Path) -> Result<(Address, SigningKey), IdlMetadataError> {
	let metadata = std::fs::metadata(path).map_err(read_error(path))?;

	if !metadata.is_file() {
		return Err(IdlMetadataError::InvalidKeypair {
			path: path.to_path_buf(),
			reason: "path is not a regular file".to_owned(),
		});
	}

	if metadata.len() > 4_096 {
		return Err(IdlMetadataError::InvalidKeypair {
			path: path.to_path_buf(),
			reason: "keypair file exceeds the 4 KiB safety limit".to_owned(),
		});
	}

	#[cfg(unix)]
	{
		use std::os::unix::fs::PermissionsExt;

		if metadata.permissions().mode() & 0o077 != 0 {
			return Err(IdlMetadataError::InvalidKeypair {
				path: path.to_path_buf(),
				reason: "keypair file must not be readable or writable by group or other users"
					.to_owned(),
			});
		}
	}

	ensure_safe_path(path, true)?;
	let source = std::fs::read(path).map_err(read_error(path))?;
	let bytes: Vec<u8> = serde_json::from_slice(&source).map_err(|_| {
		IdlMetadataError::InvalidKeypair {
			path: path.to_path_buf(),
			reason: "expected a JSON array of 64 byte values".to_owned(),
		}
	})?;

	if bytes.len() != 64 {
		return Err(IdlMetadataError::InvalidKeypair {
			path: path.to_path_buf(),
			reason: format!("expected 64 bytes, found {}", bytes.len()),
		});
	}

	let mut keypair = [0; 64];
	keypair.copy_from_slice(&bytes);
	let signing_key = SigningKey::from_keypair_bytes(&keypair).map_err(|_| {
		IdlMetadataError::InvalidKeypair {
			path: path.to_path_buf(),
			reason: "secret and public key bytes do not form a valid Ed25519 keypair".to_owned(),
		}
	})?;

	let address = Address::from(signing_key.verifying_key().to_bytes());
	Ok((address, signing_key))
}

/// Fetch and parse the canonical on-chain IDL natively over JSON-RPC.
///
/// # Errors
///
/// Returns an error when RPC validation, account fetch, PMP header/zlib
/// decoding, JSON parsing, or program-ID verification fails.
pub fn fetch_idl(client: &ClientOptions, program_id: &str) -> Result<Value, IdlMetadataError> {
	fetch_idl_with_timeout(client, program_id, DEFAULT_RPC_TIMEOUT)
}

pub(crate) fn fetch_idl_with_timeout(
	client: &ClientOptions,
	program_id: &str,
	timeout: Duration,
) -> Result<Value, IdlMetadataError> {
	let target = parse_cluster_target(&client.cluster)?;
	let program_addr = parse_address_raw(program_id)?;
	let rpc = JsonRpc::new(target.rpc(), timeout, target.is_loopback());
	let (pda, _) = derive_pmp_pda_with_seed(&program_addr, None, &PMP_IDL_SEED);
	let account = fetch_optional_account(&rpc, &pda)?.ok_or_else(|| {
		IdlMetadataError::NotFound {
			program_id: program_addr.to_string(),
			pda: pda.to_string(),
		}
	})?;
	if account.owner != PMP_PROGRAM_ID {
		return Err(AnchorError::InvalidPmpAccount {
			reason: "metadata PDA is not owned by the Program Metadata Program",
		}
		.into());
	}
	let parsed = parse_pmp_metadata_bytes(pda, &account.data, &PMP_IDL_SEED, MAX_IDL_BYTES)?;
	let value: Value = serde_json::from_slice(&parsed.data).map_err(|source| {
		IdlMetadataError::Json {
			path: PathBuf::from("<on-chain IDL>"),
			source,
		}
	})?;
	let fetched_program = idl_program_id(&value, Path::new("<on-chain IDL>"))?;

	if fetched_program != program_addr.to_string() {
		return Err(IdlMetadataError::ProgramMismatch {
			idl: fetched_program,
			requested: program_addr.to_string(),
		});
	}

	Ok(value)
}

/// Compare a validated local IDL to canonical on-chain JSON semantically.
#[must_use]
pub fn compare_idls(local: &LocalIdl, on_chain: Value) -> IdlDiff {
	IdlDiff {
		equal: local.value == on_chain,
		program_id: local.program_id.clone(),
		local: local.value.clone(),
		on_chain,
	}
}

/// Publish or export a canonical IDL transaction plan natively over JSON-RPC.
///
/// # Errors
///
/// Returns an error when validation, mainnet safety checks, RPC planning, or
/// transaction submission fails.
pub fn publish_idl(
	client: &ClientOptions,
	options: &PublishOptions<'_>,
) -> Result<Option<String>, IdlMetadataError> {
	publish_idl_with_config(
		client,
		options,
		DEFAULT_RPC_TIMEOUT,
		DEFAULT_CONFIRM_ATTEMPTS,
		DEFAULT_CONFIRM_POLL_INTERVAL,
	)
}

pub(crate) fn publish_idl_with_config(
	client: &ClientOptions,
	options: &PublishOptions<'_>,
	timeout: Duration,
	confirm_attempts: usize,
	confirm_interval: Duration,
) -> Result<Option<String>, IdlMetadataError> {
	validate_publish_signers(options)?;
	let validated_program_id = idl_program_id(&options.local.value, &options.local.path)?;

	if validated_program_id != options.local.program_id {
		return Err(IdlMetadataError::ProgramMismatch {
			idl: validated_program_id,
			requested: options.local.program_id.clone(),
		});
	}

	let encoding = parse_export_encoding(options.export_encoding)?;
	let target = parse_cluster_target(&client.cluster)?;

	if !options.export && target.requires_mainnet_acknowledgement() && !options.allow_mainnet {
		return Err(IdlMetadataError::MainnetAcknowledgementRequired);
	}

	let program_id = parse_address_raw(&options.local.program_id)?;

	if options.export {
		let (authority_addr, payer_addr) = if let Some(export_auth) = options.export_authority {
			let addr = parse_address_raw(export_auth)?;
			(addr, addr)
		} else {
			let auth_path = options
				.authority
				.expect("validated export without export_authority requires local authority");
			let (auth_addr, _) = validated_signing_key(auth_path)?;
			let payer_addr = match options.payer {
				Some(payer_path) => validated_signing_key(payer_path)?.0,
				None => auth_addr,
			};
			(auth_addr, payer_addr)
		};
		let encoded = export_idl_transactions_with_config(
			&target,
			program_id,
			&options.local.value,
			authority_addr,
			payer_addr,
			options.priority_fee,
			encoding,
			timeout,
		)?;
		return Ok(Some(format_exported_transactions(&encoded)));
	}

	let auth_path = options
		.authority
		.expect("validated direct publish requires local authority");
	let (authority_addr, authority_key) = validated_signing_key(auth_path)?;
	let (payer_addr, payer_key) = match options.payer {
		Some(payer_path) => validated_signing_key(payer_path)?,
		None => (authority_addr, authority_key.clone()),
	};

	let rpc = JsonRpc::new(target.rpc(), timeout, target.is_loopback());
	let deployed = fetch_deployed_program(&rpc, &program_id, false).map_err(|error| {
		AnchorError::Rpc {
			method: "getAccountInfo",
			detail: error.to_string(),
		}
	})?;
	let program_data = deployed
		.programdata_address
		.ok_or(IdlMetadataError::CanonicalRequiresProgramData)?;

	let serialized = json_bytes(&options.local.value);
	let compressed = compress_zlib(&serialized);
	let blockhash = fetch_latest_blockhash(&rpc)?;
	let plan = plan_pmp_metadata_write(
		&rpc,
		&PmpWriteRequest {
			program_id,
			program_data: Some(program_data),
			authority: authority_addr,
			payer: payer_addr,
			seed: PMP_IDL_SEED,
			compressed_payload: &compressed,
			priority_fee: options.priority_fee,
			blockhash,
		},
	)?;

	let mut signer_refs: Vec<(Address, &SigningKey)> = vec![(payer_addr, &payer_key)];
	if authority_addr != payer_addr {
		signer_refs.push((authority_addr, &authority_key));
	}

	for (index, instructions) in plan.transactions.iter().enumerate() {
		let tx_blockhash = if index == 0 {
			blockhash
		} else {
			fetch_latest_blockhash(&rpc)?
		};
		let (message, required_signers) =
			compile_legacy_message(&payer_addr, tx_blockhash, instructions)?;
		let wire = sign_legacy_transaction(&message, &required_signers, &signer_refs)?;
		let _ = send_and_confirm_transaction(&rpc, &wire, confirm_attempts, confirm_interval)?;
	}

	Ok(None)
}

/// Build and encode every unsigned legacy transaction needed to publish a
/// canonical PMP IDL (reused by `pina idl publish --export` and `pina release ship`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn export_idl_transactions_with_config(
	target: &Cluster,
	program_id: Address,
	idl_value: &Value,
	authority: Address,
	payer: Address,
	priority_fee: u64,
	encoding: ExportEncoding,
	timeout: Duration,
) -> Result<Vec<String>, IdlMetadataError> {
	let rpc = JsonRpc::new(target.rpc(), timeout, target.is_loopback());
	let deployed = fetch_deployed_program(&rpc, &program_id, false).map_err(|error| {
		AnchorError::Rpc {
			method: "getAccountInfo",
			detail: error.to_string(),
		}
	})?;
	let program_data = deployed
		.programdata_address
		.ok_or(IdlMetadataError::CanonicalRequiresProgramData)?;

	let serialized = json_bytes(idl_value);
	let compressed = compress_zlib(&serialized);
	let blockhash = fetch_latest_blockhash(&rpc)?;
	let plan = plan_pmp_metadata_write(
		&rpc,
		&PmpWriteRequest {
			program_id,
			program_data: Some(program_data),
			authority,
			payer,
			seed: PMP_IDL_SEED,
			compressed_payload: &compressed,
			priority_fee,
			blockhash,
		},
	)?;

	let mut encoded = Vec::with_capacity(plan.transactions.len());
	for instructions in &plan.transactions {
		let (message, required_signers) = compile_legacy_message(&payer, blockhash, instructions)?;
		let wire = unsigned_legacy_transaction(&message, required_signers.len())?;
		encoded.push(encode_wire_transaction(&wire, encoding));
	}
	Ok(encoded)
}

fn json_bytes(value: &Value) -> Vec<u8> {
	serde_json::to_vec(value).unwrap_or_else(|e| panic!("json: {e}"))
}

fn format_exported_transactions(transactions: &[String]) -> String {
	use std::fmt::Write as _;

	let mut out = String::new();
	let _ = writeln!(out, "Exporting {} transactions:", transactions.len());
	for (index, tx) in transactions.iter().enumerate() {
		let _ = writeln!(out, "[Transaction #{}]", index + 1);
		let _ = writeln!(out, "{tx}");
	}
	out
}

fn parse_export_encoding(value: &str) -> Result<ExportEncoding, IdlMetadataError> {
	match value {
		"base64" => Ok(ExportEncoding::Base64),
		"base58" => Ok(ExportEncoding::Base58),
		_ => {
			Err(IdlMetadataError::UnsupportedExportEncoding {
				value: value.to_owned(),
			})
		}
	}
}

fn parse_cluster_target(cluster: &str) -> Result<Cluster, IdlMetadataError> {
	Cluster::from_rpc_target(cluster).map_err(|_| {
		IdlMetadataError::InvalidCluster {
			cluster: "<redacted>".to_owned(),
			reason: "use mainnet, devnet, testnet, localnet, or a valid HTTP(S) URL without \
			         credentials, fragments, or control characters (plaintext HTTP allowed only \
			         on loopback)"
				.to_owned(),
		}
	})
}

fn validate_publish_signers(options: &PublishOptions<'_>) -> Result<(), IdlMetadataError> {
	let local_authority = options.authority.is_some();
	let exported_authority = options.export_authority.is_some();

	if options.payer.is_some() && !local_authority {
		return Err(IdlMetadataError::InvalidSignerConfiguration {
			reason: "a payer keypair requires a local authority keypair",
		});
	}

	if exported_authority && (local_authority || options.payer.is_some()) {
		return Err(IdlMetadataError::InvalidSignerConfiguration {
			reason: "an exported authority cannot be combined with local authority or payer \
			         keypairs",
		});
	}

	if !options.export && !local_authority {
		return Err(IdlMetadataError::InvalidSignerConfiguration {
			reason: "direct publication requires a local authority keypair",
		});
	}

	if options.export && !exported_authority && !local_authority {
		return Err(IdlMetadataError::InvalidSignerConfiguration {
			reason: "local transaction export requires a local authority keypair",
		});
	}

	Ok(())
}

/// Atomically write user-visible IDL or export output.
///
/// # Errors
///
/// Returns an error when the destination cannot be opened, written, or committed.
pub fn write_atomic(path: &Path, contents: &[u8]) -> Result<(), IdlMetadataError> {
	let parent = path.parent().unwrap_or_else(|| Path::new("."));
	ensure_safe_path(path, false)?;
	std::fs::create_dir_all(parent).map_err(write_error(parent))?;
	let mut file = AtomicWriteFile::open(path).map_err(write_error(path))?;
	file.write_all(contents)
		.and_then(|()| file.commit())
		.map_err(write_error(path))
}

fn idl_program_id(value: &Value, path: &Path) -> Result<String, IdlMetadataError> {
	let encoded = serde_json::to_string(value).unwrap_or_default();
	let root = crate::parse_codama_root(&encoded).map_err(|error| {
		IdlMetadataError::InvalidIdl {
			path: path.to_path_buf(),
			reason: error.to_string(),
		}
	})?;

	if root.standard != "codama" {
		return Err(IdlMetadataError::InvalidIdl {
			path: path.to_path_buf(),
			reason: "expected the codama standard".to_owned(),
		});
	}

	parse_address(&root.program.public_key)
}

fn parse_address(value: &str) -> Result<String, IdlMetadataError> {
	parse_address_raw(value).map(|address| address.to_string())
}

fn parse_address_raw(value: &str) -> Result<Address, IdlMetadataError> {
	Address::from_str(value).map_err(|_| {
		IdlMetadataError::InvalidAddress {
			value: value.to_owned(),
		}
	})
}

fn read_error(path: &Path) -> impl FnOnce(std::io::Error) -> IdlMetadataError + '_ {
	move |source| {
		IdlMetadataError::Read {
			path: path.to_path_buf(),
			source,
		}
	}
}

fn write_error(path: &Path) -> impl FnOnce(std::io::Error) -> IdlMetadataError + '_ {
	move |source| {
		IdlMetadataError::Write {
			path: path.to_path_buf(),
			source,
		}
	}
}

fn json_error(path: &Path) -> impl FnOnce(serde_json::Error) -> IdlMetadataError + '_ {
	move |source| {
		IdlMetadataError::Json {
			path: path.to_path_buf(),
			source,
		}
	}
}

fn ensure_safe_path(path: &Path, include_self: bool) -> Result<(), IdlMetadataError> {
	if include_self || path.exists() {
		let metadata = std::fs::symlink_metadata(path).map_err(read_error(path))?;

		if is_link_or_reparse(&metadata) {
			return Err(IdlMetadataError::UnsafePath {
				path: path.to_path_buf(),
				reason: "the final path is a symbolic link or reparse point".to_owned(),
			});
		}
	}

	Ok(())
}

fn is_link_or_reparse(metadata: &std::fs::Metadata) -> bool {
	#[cfg(windows)]
	{
		use std::os::windows::fs::MetadataExt;

		metadata.file_type().is_symlink() || metadata.file_attributes() & 0x0400 != 0
	}

	#[cfg(not(windows))]
	metadata.file_type().is_symlink()
}

#[cfg(test)]
mod tests {
	use std::io::BufRead as _;
	use std::io::BufReader;
	use std::net::TcpListener;
	use std::thread;

	use base64::Engine as _;
	use serde_json::json;

	use super::*;
	use crate::solana_loader::BPF_LOADER_UPGRADEABLE;
	use crate::verify_anchor::PMP_HEADER_BYTES;

	fn idl(program_id: &str) -> Value {
		json!({
			"kind": "rootNode",
			"standard": "codama",
			"version": "1.8.0",
			"program": {
				"kind": "programNode",
				"name": "fixture",
				"publicKey": program_id,
				"version": "0.0.0",
				"instructions": []
			},
			"additionalPrograms": []
		})
	}

	fn make_idl_pmp_account(program: &Address, compressed_payload: &[u8]) -> Vec<u8> {
		let mut out = vec![0_u8; PMP_HEADER_BYTES + compressed_payload.len()];
		out[0] = 2; // Metadata discriminator
		out[1..33].copy_from_slice(program.as_ref());
		out[65] = 1; // mutable
		out[66] = 1; // canonical
		out[67..83].copy_from_slice(&PMP_IDL_SEED);
		out[83] = 1; // UTF-8
		out[84] = 2; // Zlib
		out[85] = 1; // JSON
		out[86] = 0; // Direct
		out[87..91].copy_from_slice(&(compressed_payload.len() as u32).to_le_bytes());
		out[PMP_HEADER_BYTES..].copy_from_slice(compressed_payload);
		out
	}

	struct MockRpcHandle {
		stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
		handle: Option<thread::JoinHandle<Vec<(String, String)>>>,
	}

	impl MockRpcHandle {
		fn join(mut self) -> thread::Result<Vec<(String, String)>> {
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
		let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock rpc");
		listener.set_nonblocking(true).expect("nonblocking");
		let addr = listener.local_addr().expect("local addr");
		let url = format!("http://{addr}/rpc?api-key=mock-secret");
		let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
		let stop_thread = std::sync::Arc::clone(&stop);
		let handle = thread::spawn(move || {
			let mut recorded = Vec::new();
			while !stop_thread.load(std::sync::atomic::Ordering::Relaxed)
				&& recorded.len() < responses.len()
			{
				let Ok((mut stream, _)) = listener.accept() else {
					thread::sleep(std::time::Duration::from_millis(1));
					continue;
				};
				stream.set_nonblocking(false).expect("blocking");
				let body = &responses[recorded.len()];
				let mut reader = BufReader::new(stream.try_clone().expect("clone"));
				let mut request_line = String::new();
				let _ = reader.read_line(&mut request_line);
				let mut content_length = 0usize;
				loop {
					let mut line = String::new();
					let _ = reader.read_line(&mut line);
					let trimmed = line.trim();
					if trimmed.is_empty() {
						break;
					}
					if let Some((k, v)) = trimmed.split_once(':')
						&& k.eq_ignore_ascii_case("content-length")
					{
						content_length = v.trim().parse().unwrap_or(0);
					}
				}
				let mut req_body = vec![0u8; content_length];
				std::io::Read::read_exact(&mut reader, &mut req_body).expect("read body");
				recorded.push((
					request_line.trim().to_owned(),
					String::from_utf8_lossy(&req_body).into_owned(),
				));
				let reply = format!(
					"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
					 {}\r\nConnection: close\r\n\r\n{body}",
					body.len()
				);
				stream.write_all(reply.as_bytes()).expect("write reply");
			}
			recorded
		});
		(
			url,
			MockRpcHandle {
				stop,
				handle: Some(handle),
			},
		)
	}

	fn write_keypair(dir: &Path, name: &str, seed: [u8; 32]) -> (PathBuf, Address) {
		let key = SigningKey::from_bytes(&seed);
		let addr = Address::from(key.verifying_key().to_bytes());
		let path = dir.join(name);
		let bytes = key.to_keypair_bytes();
		std::fs::write(
			&path,
			serde_json::to_vec(bytes.as_slice()).expect("serialize"),
		)
		.unwrap();
		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt;
			let mut perms = std::fs::metadata(&path).unwrap().permissions();
			perms.set_mode(0o600);
			std::fs::set_permissions(&path, perms).unwrap();
		}
		(path, addr)
	}

	fn program_and_programdata_responses(pd_addr: &Address) -> (String, String) {
		let mut prog_data = vec![0u8; 36];
		prog_data[0..4].copy_from_slice(&2_u32.to_le_bytes()); // UpgradeableLoaderState::Program
		prog_data[4..36].copy_from_slice(pd_addr.as_ref());
		let mut pd_bytes = vec![0u8; 45 + 64];
		pd_bytes[0..4].copy_from_slice(&3_u32.to_le_bytes()); // ProgramData
		pd_bytes[4..12].copy_from_slice(&123_u64.to_le_bytes()); // slot
		pd_bytes[45..49].copy_from_slice(b"\x7fELF");
		pd_bytes[49] = 2; // ELFCLASS64
		pd_bytes[50] = 1; // ELFDATA2LSB
		pd_bytes[63..65].copy_from_slice(&263_u16.to_le_bytes()); // EM_SBF
		pd_bytes[45 + 63] = 1; // prevent trailing-zero stripping from truncating the 64-byte header
		let resp1 = json!({"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":{
			"lamports": 1_000_000,
			"owner": BPF_LOADER_UPGRADEABLE,
			"executable": true,
			"data": [base64::engine::general_purpose::STANDARD.encode(&prog_data), "base64"]
		}}})
		.to_string();
		let resp2 = json!({"jsonrpc":"2.0","id":2,"result":{"context":{"slot":1},"value":{
			"lamports": 10_000_000,
			"owner": BPF_LOADER_UPGRADEABLE,
			"executable": false,
			"data": [base64::engine::general_purpose::STANDARD.encode(&pd_bytes), "base64"]
		}}})
		.to_string();
		(resp1, resp2)
	}

	#[test]
	fn cluster_aliases_and_api_key_urls_are_accepted_and_redacted() {
		assert_eq!(
			rpc_url("mainnet").unwrap(),
			"https://api.mainnet.solana.com"
		);
		assert_eq!(
			rpc_url("mainnet-beta").unwrap(),
			"https://api.mainnet.solana.com"
		);
		assert_eq!(cluster_display("mainnet"), "mainnet");
		assert_eq!(rpc_url("devnet").unwrap(), "https://api.devnet.solana.com");
		assert_eq!(
			rpc_url("https://mainnet.helius-rpc.com/?api-key=secret").unwrap(),
			"https://mainnet.helius-rpc.com/?api-key=secret"
		);
		assert_eq!(
			cluster_display("https://mainnet.helius-rpc.com/?api-key=secret"),
			"https://mainnet.helius-rpc.com"
		);
		assert_eq!(
			rpc_url("https://solana-mainnet.g.alchemy.com/v2/token").unwrap(),
			"https://solana-mainnet.g.alchemy.com/v2/token"
		);
		assert_eq!(
			cluster_display("https://rpc.example.test:9443/v2?key=secret"),
			"https://rpc.example.test:9443"
		);
		assert_eq!(cluster_display("not a URL"), "<redacted>");
		assert!(rpc_url("http://127.0.0.1:8899").is_ok());
		assert!(rpc_url("http://[::1]:8899").is_ok());

		for unsafe_cluster in [
			"https://user:secret@rpc.example.test",
			"https://rpc.example.test#secret",
			"https://rpc.example.test:invalid",
			"https://rpc.example.test\n.evil.test",
			"http://localhost.attacker.test",
			"file:///tmp/rpc",
			"ftp://rpc.example.test",
		] {
			let err = rpc_url(unsafe_cluster)
				.expect_err("unsafe URL must fail")
				.to_string();
			assert!(!err.contains("secret"));
		}

		let client = ClientOptions {
			cluster: "https://mainnet.helius-rpc.com/?api-key=secret".to_owned(),
		};
		let debug = format!("{client:?}");
		assert!(debug.contains("<redacted>"));
		assert!(!debug.contains("secret"));
	}

	#[test]
	fn semantic_comparison_and_program_id_resolution_work() {
		let program_id = "Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS";
		let local = LocalIdl {
			path: PathBuf::from("idl.json"),
			program_id: program_id.to_owned(),
			value: idl(program_id),
		};
		assert!(compare_idls(&local, local.value.clone()).equal);
		let mut changed = local.value.clone();
		changed["program"]["instructions"] = json!([2, 1]);
		assert!(!compare_idls(&local, changed).equal);

		assert_eq!(resolve_program_id(None, Some(&local)).unwrap(), program_id);
		assert!(matches!(
			resolve_program_id(None, None),
			Err(IdlMetadataError::InvalidIdl { .. })
		));
		assert!(matches!(
			resolve_program_id(Some("not-an-address"), Some(&local)),
			Err(IdlMetadataError::InvalidAddress { .. })
		));
		assert!(matches!(
			resolve_program_id(Some(PMP_PROGRAM_ID), Some(&local)),
			Err(IdlMetadataError::ProgramMismatch { .. })
		));
	}

	#[test]
	fn load_local_idl_validates_files_standards_and_projects() {
		let dir = tempfile::tempdir().unwrap();
		assert!(matches!(
			load_local_idl(dir.path(), Some(dir.path())),
			Err(IdlMetadataError::InvalidIdl { .. })
		));
		let bad_json = dir.path().join("bad.json");
		std::fs::write(&bad_json, b"{").unwrap();
		assert!(matches!(
			load_local_idl(dir.path(), Some(&bad_json)),
			Err(IdlMetadataError::Json { .. })
		));
		let bad_standard = dir.path().join("wrong_std.json");
		let mut wrong = idl("Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS");
		wrong["standard"] = Value::String("other".to_owned());
		std::fs::write(&bad_standard, serde_json::to_vec(&wrong).unwrap()).unwrap();
		assert!(matches!(
			load_local_idl(dir.path(), Some(&bad_standard)),
			Err(IdlMetadataError::InvalidIdl { .. })
		));
		let good = dir.path().join("good.json");
		std::fs::write(
			&good,
			serde_json::to_vec(&idl("Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS")).unwrap(),
		)
		.unwrap();
		let loaded = load_local_idl(dir.path(), Some(&good)).unwrap();
		assert_eq!(
			loaded.program_id,
			"Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS"
		);

		let exact_limit = dir.path().join("exact_limit.json");
		let good_bytes =
			serde_json::to_vec(&idl("Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS")).unwrap();
		let mut exact_buf = vec![b' '; MAX_IDL_BYTES as usize];
		exact_buf[..good_bytes.len()].copy_from_slice(&good_bytes);
		std::fs::write(&exact_limit, &exact_buf).unwrap();
		assert_eq!(
			load_local_idl(dir.path(), Some(&exact_limit))
				.unwrap()
				.program_id,
			"Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS"
		);

		let example_dir =
			Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/declare_id_program");
		let generated = load_local_idl(&example_dir, None).unwrap();
		assert_eq!(
			generated.program_id,
			"Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS"
		);
	}

	#[test]
	fn keypair_validation_and_atomic_write_enforce_safety_rules() {
		let dir = tempfile::tempdir().unwrap();
		assert!(matches!(
			validate_keypair(dir.path()),
			Err(IdlMetadataError::InvalidKeypair { .. })
		));
		let big = dir.path().join("big.json");
		std::fs::write(&big, vec![b' '; 4_097]).unwrap();
		assert!(matches!(
			validate_keypair(&big),
			Err(IdlMetadataError::InvalidKeypair { .. })
		));
		let bad_json = dir.path().join("bad.json");
		std::fs::write(&bad_json, b"nope").unwrap();
		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt;
			let mut perms = std::fs::metadata(&bad_json).unwrap().permissions();
			perms.set_mode(0o644);
			std::fs::set_permissions(&bad_json, perms).unwrap();
			assert!(matches!(
				validate_keypair(&bad_json),
				Err(IdlMetadataError::InvalidKeypair { .. })
			));
			let mut perms = std::fs::metadata(&bad_json).unwrap().permissions();
			perms.set_mode(0o600);
			std::fs::set_permissions(&bad_json, perms).unwrap();
		}
		assert!(matches!(
			validate_keypair(&bad_json),
			Err(IdlMetadataError::InvalidKeypair { .. })
		));
		let short = dir.path().join("short.json");
		std::fs::write(&short, "[1,2,3]").unwrap();
		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt;
			std::fs::set_permissions(&short, std::fs::Permissions::from_mode(0o600)).unwrap();
		}
		assert!(matches!(
			validate_keypair(&short),
			Err(IdlMetadataError::InvalidKeypair { .. })
		));
		let invalid_ed = dir.path().join("bad_ed.json");
		std::fs::write(&invalid_ed, serde_json::to_vec(&vec![0u8; 64]).unwrap()).unwrap();
		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt;
			std::fs::set_permissions(&invalid_ed, std::fs::Permissions::from_mode(0o600)).unwrap();
		}
		assert!(matches!(
			validate_keypair(&invalid_ed),
			Err(IdlMetadataError::InvalidKeypair { .. })
		));

		let (kp_path, expected_addr) = write_keypair(dir.path(), "ok.json", [7u8; 32]);
		assert_eq!(
			validate_keypair(&kp_path).unwrap(),
			expected_addr.to_string()
		);

		let out = dir.path().join("nested/out.json");
		write_atomic(&out, b"hello").unwrap();
		assert_eq!(std::fs::read(&out).unwrap(), b"hello");

		#[cfg(unix)]
		{
			let link = dir.path().join("link.json");
			std::os::unix::fs::symlink(&out, &link).unwrap();
			assert!(matches!(
				write_atomic(&link, b"nope"),
				Err(IdlMetadataError::UnsafePath { .. })
			));
		}
	}

	#[test]
	fn native_fetch_idl_succeeds_and_rejects_missing_wrong_owner_and_mismatch() {
		let program_id = "Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS";
		let prog_addr = Address::from_str(program_id).unwrap();
		let expected_idl = idl(program_id);
		let compressed = compress_zlib(&serde_json::to_vec(&expected_idl).unwrap());
		let acc_bytes = make_idl_pmp_account(&prog_addr, &compressed);

		// 1. Happy path over custom RPC URL with path & query.
		let (url, handle) = spawn_mock_rpc(vec![
			json!({"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":{
				"lamports": 1_000_000,
				"owner": PMP_PROGRAM_ID,
				"executable": false,
				"data": [base64::engine::general_purpose::STANDARD.encode(&acc_bytes), "base64"]
			}}})
			.to_string(),
		]);
		let fetched = fetch_idl(&ClientOptions { cluster: url }, program_id).unwrap();
		let reqs = handle.join().unwrap();
		assert_eq!(fetched, expected_idl);
		assert!(reqs[0].0.contains("/rpc?api-key=mock-secret"));

		// 2. Missing PDA returns NotFound.
		let (url, handle) = spawn_mock_rpc(vec![
			json!({"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":null}})
				.to_string(),
		]);
		assert!(matches!(
			fetch_idl_with_timeout(
				&ClientOptions { cluster: url },
				program_id,
				Duration::from_secs(5)
			),
			Err(IdlMetadataError::NotFound { .. })
		));
		handle.join().unwrap();

		// 3. Wrong account owner returns Anchor(InvalidPmpAccount).
		let (url, handle) = spawn_mock_rpc(vec![
			json!({"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":{
				"lamports": 1,
				"owner": "11111111111111111111111111111111",
				"executable": false,
				"data": [base64::engine::general_purpose::STANDARD.encode(&acc_bytes), "base64"]
			}}})
			.to_string(),
		]);
		assert!(matches!(
			fetch_idl_with_timeout(
				&ClientOptions { cluster: url },
				program_id,
				Duration::from_secs(5)
			),
			Err(IdlMetadataError::Anchor(
				AnchorError::InvalidPmpAccount { .. }
			))
		));
		handle.join().unwrap();

		// 4. Invalid JSON payload returns Json error.
		let bad_acc = make_idl_pmp_account(&prog_addr, &compress_zlib(b"not-json"));
		let (url, handle) = spawn_mock_rpc(vec![
			json!({"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":{
				"lamports": 1,
				"owner": PMP_PROGRAM_ID,
				"executable": false,
				"data": [base64::engine::general_purpose::STANDARD.encode(&bad_acc), "base64"]
			}}})
			.to_string(),
		]);
		assert!(matches!(
			fetch_idl_with_timeout(
				&ClientOptions { cluster: url },
				program_id,
				Duration::from_secs(5)
			),
			Err(IdlMetadataError::Json { .. })
		));
		handle.join().unwrap();

		// 5. Mismatched program ID in fetched JSON returns ProgramMismatch.
		let other = idl(PMP_PROGRAM_ID);
		let other_acc = make_idl_pmp_account(
			&prog_addr,
			&compress_zlib(&serde_json::to_vec(&other).unwrap()),
		);
		let (url, handle) = spawn_mock_rpc(vec![
			json!({"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":{
				"lamports": 1,
				"owner": PMP_PROGRAM_ID,
				"executable": false,
				"data": [base64::engine::general_purpose::STANDARD.encode(&other_acc), "base64"]
			}}})
			.to_string(),
		]);
		assert!(matches!(
			fetch_idl_with_timeout(
				&ClientOptions { cluster: url },
				program_id,
				Duration::from_secs(5)
			),
			Err(IdlMetadataError::ProgramMismatch { .. })
		));
		handle.join().unwrap();
	}

	#[test]
	fn native_publish_idl_supports_export_direct_chunked_and_safety_gates() {
		let dir = tempfile::tempdir().unwrap();
		let program_id = "Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS";
		let pd_addr = Address::new_from_array([42u8; 32]);
		let blockhash_b58 = bs58::encode([9u8; 32]).into_string();
		let (auth_path, auth_addr) = write_keypair(dir.path(), "auth.json", [1u8; 32]);
		let (payer_path, _) = write_keypair(dir.path(), "payer.json", [2u8; 32]);
		let local = LocalIdl {
			path: dir.path().join("idl.json"),
			program_id: program_id.to_owned(),
			value: idl(program_id),
		};

		// Signer & mainnet & encoding validation errors.
		let mainnet_client = ClientOptions {
			cluster: "mainnet".to_owned(),
		};
		assert!(matches!(
			publish_idl(
				&mainnet_client,
				&PublishOptions {
					local: &local,
					authority: Some(&auth_path),
					payer: None,
					priority_fee: 0,
					export: false,
					export_authority: None,
					export_encoding: "base64",
					allow_mainnet: false,
				}
			),
			Err(IdlMetadataError::MainnetAcknowledgementRequired)
		));
		assert!(matches!(
			publish_idl(
				&mainnet_client,
				&PublishOptions {
					local: &local,
					authority: Some(&auth_path),
					payer: None,
					priority_fee: 0,
					export: false,
					export_authority: None,
					export_encoding: "hex",
					allow_mainnet: true,
				}
			),
			Err(IdlMetadataError::UnsupportedExportEncoding { .. })
		));
		// Invalid signer combinations.
		for opts in [
			PublishOptions {
				local: &local,
				authority: None,
				payer: Some(&payer_path),
				priority_fee: 0,
				export: false,
				export_authority: None,
				export_encoding: "base64",
				allow_mainnet: true,
			},
			PublishOptions {
				local: &local,
				authority: Some(&auth_path),
				payer: None,
				priority_fee: 0,
				export: true,
				export_authority: Some(PMP_PROGRAM_ID),
				export_encoding: "base64",
				allow_mainnet: false,
			},
			PublishOptions {
				local: &local,
				authority: None,
				payer: None,
				priority_fee: 0,
				export: false,
				export_authority: None,
				export_encoding: "base64",
				allow_mainnet: true,
			},
			PublishOptions {
				local: &local,
				authority: None,
				payer: None,
				priority_fee: 0,
				export: true,
				export_authority: None,
				export_encoding: "base64",
				allow_mainnet: false,
			},
		] {
			assert!(matches!(
				validate_publish_signers(&opts),
				Err(IdlMetadataError::InvalidSignerConfiguration { .. })
			));
		}

		// Program mismatch on LocalIdl struct itself.
		let mismatched_local = LocalIdl {
			path: dir.path().join("idl.json"),
			program_id: PMP_PROGRAM_ID.to_owned(),
			value: idl(program_id),
		};
		assert!(matches!(
			publish_idl(
				&mainnet_client,
				&PublishOptions {
					local: &mismatched_local,
					authority: Some(&auth_path),
					payer: None,
					priority_fee: 0,
					export: true,
					export_authority: None,
					export_encoding: "base64",
					allow_mainnet: false,
				}
			),
			Err(IdlMetadataError::ProgramMismatch { .. })
		));

		// 1. Export with bare export_authority (base64, inline 1 tx).
		let (p1, p2) = program_and_programdata_responses(&pd_addr);
		let (url, handle) = spawn_mock_rpc(vec![
			p1,
			p2,
			json!({"jsonrpc":"2.0","id":3,"result":{"value":{"blockhash":blockhash_b58}}})
				.to_string(),
			json!({"jsonrpc":"2.0","id":4,"result":{"context":{"slot":1},"value":null}})
				.to_string(),
			json!({"jsonrpc":"2.0","id":5,"result":1_500_000}).to_string(),
		]);
		let exported = publish_idl_with_config(
			&ClientOptions { cluster: url },
			&PublishOptions {
				local: &local,
				authority: None,
				payer: None,
				priority_fee: 100,
				export: true,
				export_authority: Some(&auth_addr.to_string()),
				export_encoding: "base64",
				allow_mainnet: false,
			},
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.unwrap()
		.expect("export output");
		handle.join().unwrap();
		assert!(exported.contains("Exporting 1 transactions:"));
		assert!(exported.contains("[Transaction #1]"));

		// 2. Export with local authority + separate payer in base58.
		let (p1, p2) = program_and_programdata_responses(&pd_addr);
		let (url, handle) = spawn_mock_rpc(vec![
			p1,
			p2,
			json!({"jsonrpc":"2.0","id":3,"result":{"value":{"blockhash":blockhash_b58}}})
				.to_string(),
			json!({"jsonrpc":"2.0","id":4,"result":{"context":{"slot":1},"value":null}})
				.to_string(),
			json!({"jsonrpc":"2.0","id":5,"result":1_500_000}).to_string(),
		]);
		let exported_b58 = publish_idl_with_config(
			&ClientOptions { cluster: url },
			&PublishOptions {
				local: &local,
				authority: Some(&auth_path),
				payer: Some(&payer_path),
				priority_fee: 0,
				export: true,
				export_authority: None,
				export_encoding: "base58",
				allow_mainnet: false,
			},
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.unwrap()
		.expect("export b58");
		handle.join().unwrap();
		assert!(exported_b58.contains("[Transaction #1]"));

		// 3. Direct publish with chunked multi-tx IDL (large uncompressible random-ish payload -> >1 tx)
		//    and separate payer!
		let mut large_idl = idl(program_id);
		let mut docs = Vec::new();
		let mut state: u64 = 0x1234_5678_9abc_def0;
		for i in 0..80 {
			let mut chunk = String::with_capacity(48);
			for _ in 0..24 {
				state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
				let byte = (state >> 56) as u8;
				let _ = std::fmt::Write::write_fmt(&mut chunk, format_args!("{byte:02x}"));
			}
			docs.push(json!({
				"kind": "instructionNode",
				"name": format!("ix{i}"),
				"docs": [chunk],
				"accounts": [],
				"arguments": []
			}));
		}
		large_idl["program"]["instructions"] = Value::Array(docs);
		let large_local = LocalIdl {
			path: dir.path().join("large.json"),
			program_id: program_id.to_owned(),
			value: large_idl,
		};
		let compressed_len = compress_zlib(&serde_json::to_vec(&large_local.value).unwrap()).len();
		assert!(
			compressed_len > 1_232,
			"compressed_len={compressed_len} must force chunking"
		);
		let expected_txs = 1 + compressed_len.div_ceil(800) + 1;

		let (p1, p2) = program_and_programdata_responses(&pd_addr);
		let mut rpc_resps = vec![
			p1,
			p2,
			json!({"jsonrpc":"2.0","id":3,"result":{"value":{"blockhash":blockhash_b58}}})
				.to_string(),
			json!({"jsonrpc":"2.0","id":4,"result":{"context":{"slot":1},"value":null}})
				.to_string(),
			json!({"jsonrpc":"2.0","id":5,"result":5_000_000}).to_string(),
		];
		for tx_idx in 0..expected_txs {
			if tx_idx > 0 {
				rpc_resps.push(
					json!({"jsonrpc":"2.0","id":10 + tx_idx,"result":{"value":{"blockhash":blockhash_b58}}})
						.to_string(),
				);
			}
			rpc_resps.push(
				json!({"jsonrpc":"2.0","id":100 + tx_idx,"result":format!("sig{tx_idx}")})
					.to_string(),
			);
			rpc_resps.push(
				json!({"jsonrpc":"2.0","id":200 + tx_idx,"result":{"value":[{"err":null,"confirmationStatus":"confirmed"}]}})
					.to_string(),
			);
		}
		let (url, handle) = spawn_mock_rpc(rpc_resps);
		let result = publish_idl_with_config(
			&ClientOptions { cluster: url },
			&PublishOptions {
				local: &large_local,
				authority: Some(&auth_path),
				payer: Some(&payer_path),
				priority_fee: 0,
				export: false,
				export_authority: None,
				export_encoding: "base64",
				allow_mainnet: false,
			},
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.unwrap();
		assert_eq!(result, None);
		let reqs = handle.join().unwrap();
		let send_count = reqs
			.iter()
			.filter(|(_, body)| body.contains("\"sendTransaction\""))
			.count();
		assert_eq!(send_count, expected_txs);
	}

	#[test]
	fn oversized_idl_and_rpc_error_paths_are_handled() {
		let temp = tempfile::tempdir().unwrap();
		let huge = temp.path().join("huge.json");
		std::fs::write(&huge, vec![b' '; (MAX_IDL_BYTES as usize) + 16]).unwrap();
		let err = load_local_idl(temp.path(), Some(&huge)).unwrap_err();
		assert!(err.to_string().contains("safety limit"));

		let prog = Address::new_from_array([0x41u8; 32]);
		let (auth_path, _) = write_keypair(temp.path(), "auth.json", [0x42; 32]);
		let local = LocalIdl {
			program_id: prog.to_string(),
			value: idl(&prog.to_string()),
			path: temp.path().join("idl.json"),
		};

		// RPC error on getAccountInfo in publish_idl_with_config.
		let rpc_err =
			json!({"jsonrpc":"2.0","id":1,"error":{"code":-32000,"message":"boom"}}).to_string();
		let (url, handle) = spawn_mock_rpc(vec![rpc_err.clone()]);
		let err = publish_idl_with_config(
			&ClientOptions { cluster: url },
			&PublishOptions {
				local: &local,
				authority: Some(&auth_path),
				payer: None,
				priority_fee: 0,
				export: false,
				export_authority: None,
				export_encoding: "base64",
				allow_mainnet: true,
			},
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.unwrap_err();
		assert!(err.to_string().contains("getAccountInfo"));
		handle.join().unwrap();

		// RPC error on getAccountInfo in export_idl_transactions_with_config.
		let (url, handle) = spawn_mock_rpc(vec![rpc_err]);
		let target = Cluster::from_rpc_target(&url).unwrap();
		let err = export_idl_transactions_with_config(
			&target,
			prog,
			&local.value,
			prog,
			prog,
			0,
			ExportEncoding::Base64,
			Duration::from_secs(5),
		)
		.unwrap_err();
		assert!(err.to_string().contains("getAccountInfo"));
		handle.join().unwrap();
	}
}
