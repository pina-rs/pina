//! Native on-chain verification anchoring, legacy transaction compilation,
//! Program Metadata Program (`pina-verify/v1`) and `otter-verify` compatibility
//! codecs, and direct HTTP remote-verifier client.
//!
//! Replaces `solana-verify 0.5.2` for `pina verify record`, `pina verify submit`,
//! and `pina verify status` without requiring any external verifier binary or
//! Node.js subprocess.

use std::collections::HashMap;
use std::fmt;
use std::io::Read as _;
use std::io::Write as _;
use std::path::PathBuf;
use std::str::FromStr;
use std::time::Duration;

use base64::Engine as _;
use ed25519_dalek::Signer as _;
use ed25519_dalek::SigningKey;
use flate2::Compression as ZlibLevel;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;
use sha2::Digest as _;
use sha2::Sha256;
use solana_address::Address;

use crate::rehearse::rpc::JsonRpc;
use crate::rehearse::rpc::parse_account_info;
use crate::solana_loader::fetch_deployed_program;
use crate::verifiable::VerifiedBuildRecord;
use crate::verifiable::read_record;
use crate::verification::Cluster;
use crate::verification::ExportEncoding;
use crate::verification::VerifyError;
use crate::verification::read_signing_keypair;
use crate::verification::validate_transaction_wire;
use crate::verification::write_export;

/// Canonical Solana Program Metadata Program ID.
pub const PMP_PROGRAM_ID: &str = "ProgM6JCCvbYkfKqJYHePx4xxSUSqJp7rh8Lyv7nk7S";

/// Fixed 16-byte Program Metadata Program seed for Pina verification witnesses.
pub const PINA_VERIFY_SEED: [u8; 16] = *b"pina-verify\0\0\0\0\0";

/// Fixed 16-byte Program Metadata Program seed for canonical program IDLs.
pub const PMP_IDL_SEED: [u8; 16] = *b"idl\0\0\0\0\0\0\0\0\0\0\0\0\0";

/// Fixed 16-byte Program Metadata Program seed for non-canonical staging buffers.
pub(crate) const PMP_STAGING_SEED: [u8; 16] = *b"pina-staging\0\0\0\0";

/// Legacy `otter-verify` on-chain program ID (used for compatibility reading/writing).
pub const OTTER_VERIFY_PROGRAM_ID: &str = "verifycLy8mB96wd9wqq3WDXQwM4oU6r42Th37Db9fC";

/// Solana System Program ID.
pub const SYSTEM_PROGRAM_ID: &str = "11111111111111111111111111111111";

/// Solana Compute Budget Program ID.
pub const COMPUTE_BUDGET_PROGRAM_ID: &str = "ComputeBudget111111111111111111111111111111";

/// Default mainnet remote verifier base URL.
pub const MAINNET_REMOTE_VERIFIER_URL: &str = "https://verify.osec.io";

/// Default devnet remote verifier base URL.
pub const DEVNET_REMOTE_VERIFIER_URL: &str = "https://verify-devnet.osec.io";

/// Schema version stamped inside on-chain `pina-verify` witness JSON payloads.
pub const WITNESS_SCHEMA_VERSION: &str = "1.0.0";

/// Exact byte length of a Program Metadata Program `Header`.
pub const PMP_HEADER_BYTES: usize = 96;

/// Maximum decompressed byte length accepted from an on-chain PMP witness account.
const MAX_WITNESS_DECOMPRESSED_BYTES: u64 = 65_536;

/// Maximum serialized Solana legacy transaction wire size (IPv6 MTU packet limit).
const MAX_SOLANA_TX_BYTES: usize = 1_232;

/// Maximum HTTP response body read from a remote verification API (1 MiB).
const MAX_REMOTE_HTTP_BYTES: u64 = 1_048_576;

/// Maximum bytes a single Solana transaction may reallocate (`MAX_PERMITTED_DATA_INCREASE`).
pub(crate) const PMP_REALLOC_LIMIT: usize = 10_240;

/// Payload bytes written per chunked `Write` transaction (comfortably under the 1,232-byte MTU).
pub(crate) const PMP_WRITE_CHUNK_BYTES: usize = 800;

pub(crate) const PMP_ACCOUNT_DISCRIMINATOR_BUFFER: u8 = 1;
const PMP_ACCOUNT_DISCRIMINATOR_METADATA: u8 = 2;
const PMP_IX_WRITE: u8 = 0;
const PMP_IX_INITIALIZE: u8 = 1;
const PMP_IX_SET_DATA: u8 = 3;
const PMP_IX_CLOSE: u8 = 6;
const PMP_IX_ALLOCATE: u8 = 7;
const PMP_IX_EXTEND: u8 = 8;
const PMP_ENCODING_UTF8: u8 = 1;
const PMP_COMPRESSION_NONE: u8 = 0;
const PMP_COMPRESSION_ZLIB: u8 = 2;
const PMP_FORMAT_JSON: u8 = 1;
const PMP_DATA_SOURCE_DIRECT: u8 = 0;

pub(crate) const DEFAULT_RPC_TIMEOUT: Duration = Duration::from_secs(30);
pub(crate) const DEFAULT_CONFIRM_ATTEMPTS: usize = 20;
pub(crate) const DEFAULT_CONFIRM_POLL_INTERVAL: Duration = Duration::from_millis(500);

/// On-chain verification anchor protocol backend.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AnchorBackend {
	/// Solana Program Metadata Program (`pina-verify` seed, canonical or witness).
	#[default]
	Pmp,
	/// Legacy `otter-verify` Anchor PDA (`verifycLy8...`).
	OtterVerify,
}

impl AnchorBackend {
	/// Stable CLI and JSON identifier.
	#[must_use]
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::Pmp => "pmp",
			Self::OtterVerify => "otter-verify",
		}
	}
}

impl fmt::Display for AnchorBackend {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.as_str())
	}
}

impl FromStr for AnchorBackend {
	type Err = AnchorError;

	fn from_str(value: &str) -> Result<Self, Self::Err> {
		match value {
			"pmp" => Ok(Self::Pmp),
			"otter-verify" => Ok(Self::OtterVerify),
			_ => {
				Err(AnchorError::UnsupportedBackend {
					backend: value.to_owned(),
				})
			}
		}
	}
}

/// Errors produced by native on-chain anchoring and remote verifier operations.
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum AnchorError {
	#[error("invalid Solana address `{value}`")]
	InvalidAddress { value: String },

	#[error("unsupported anchor backend `{backend}`; expected `pmp` or `otter-verify`")]
	UnsupportedBackend { backend: String },

	#[error(transparent)]
	Verify(#[from] VerifyError),

	#[error(transparent)]
	VerifyBuild(#[from] crate::verifiable::VerifyBuildError),

	#[error("verified build hash {local} does not match deployed program hash {deployed}")]
	HashMismatch { local: String, deployed: String },

	#[error("separate `--payer` is not supported with `--compat otter-verify`")]
	SeparatePayerUnsupported,

	#[error(
		"canonical Program Metadata anchoring requires an upgradeable program with an active \
		 ProgramData account; pass `--non-canonical` to write a third-party witness PDA"
	)]
	CanonicalRequiresProgramData,

	#[error("invalid transaction structure: {reason}")]
	InvalidTransaction { reason: &'static str },

	#[error(
		"transaction payload exceeds Solana's {MAX_SOLANA_TX_BYTES}-byte packet limit ({size} bytes)"
	)]
	TransactionTooLarge { size: usize },

	#[error("invalid Program Metadata witness account: {reason}")]
	InvalidPmpAccount { reason: &'static str },

	#[error("invalid otter-verify account data: {reason}")]
	InvalidOtterAccount { reason: &'static str },

	#[error("failed to encode or decode witness payload: {reason}")]
	WitnessCodec { reason: String },

	#[error("RPC error during {method}: {detail}")]
	Rpc {
		method: &'static str,
		detail: String,
	},

	#[error("transaction {signature} failed on-chain: {detail}")]
	TransactionFailed { signature: String, detail: String },

	#[error("transaction {signature} was not confirmed within the polling window")]
	ConfirmationTimeout { signature: String },

	#[error(
		"transaction {signature} was submitted, but confirmation status could not be polled (it \
		 may still land): {detail}"
	)]
	ConfirmationUnknown { signature: String, detail: String },

	#[error("invalid remote verifier URL: {reason}")]
	InvalidRemoteUrl { reason: &'static str },

	#[error("remote verifier request to {url} failed: {detail}")]
	RemoteHttp { url: String, detail: String },
}

impl AnchorError {
	/// Return the documented CLI exit code (`2` for hash mismatches, `1` for errors).
	#[must_use]
	pub const fn exit_code(&self) -> i32 {
		if matches!(self, Self::HashMismatch { .. }) {
			2
		} else {
			1
		}
	}
}

/// One account reference inside a compiled legacy Solana instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AccountMeta {
	pub pubkey: Address,
	pub is_signer: bool,
	pub is_writable: bool,
}

/// One instruction ready to compile into a legacy Solana message.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompiledInstruction {
	pub program_id: Address,
	pub accounts: Vec<AccountMeta>,
	pub data: Vec<u8>,
}

/// Compact on-chain verification witness stored zlib-compressed inside a
/// Program Metadata Program account under the `pina-verify` seed.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnChainVerifyWitness {
	pub schema_version: String,
	pub program_id: String,
	pub executable_sha256: String,
	pub repository: String,
	pub revision: String,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub source_tree_sha256: Option<String>,
	pub cargo_lock_sha256: String,
	pub driver: String,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub driver_version: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub agave_version: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub platform_tools_version: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub platform_tools_sha256: Option<String>,
	pub sbpf_arch: String,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub builder_image: Option<String>,
	pub library_name: String,
	pub workspace_path: String,
	pub program_path: String,
	pub features: Vec<String>,
	pub default_features: bool,
	#[serde(default, skip_serializing_if = "is_false")]
	pub compact: bool,
}

#[expect(
	clippy::trivially_copy_pass_by_ref,
	reason = "serde skip_serializing_if requires &T"
)]
const fn is_false(value: &bool) -> bool {
	!*value
}

/// Decoded Program Metadata Program account carrying an [`OnChainVerifyWitness`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParsedPmpWitness {
	pub pda: Address,
	pub program: Address,
	pub authority: Option<Address>,
	pub canonical: bool,
	pub mutable: bool,
	pub witness: OnChainVerifyWitness,
}

/// Decoded legacy `otter-verify` on-chain `BuildParams` PDA.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OtterVerifyParams {
	pub address: String,
	pub signer: String,
	pub version: String,
	pub git_url: String,
	pub commit: String,
	pub args: Vec<String>,
	pub deploy_slot: u64,
	pub bump: u8,
}

/// Inputs for `pina verify record` using Pina's native Rust anchoring engine.
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeRecordOptions {
	pub program_id: String,
	pub cluster: Cluster,
	pub build_record: PathBuf,
	pub authority: Option<PathBuf>,
	pub payer: Option<PathBuf>,
	pub export_authority: Option<String>,
	pub export_output: Option<PathBuf>,
	pub export_encoding: ExportEncoding,
	pub priority_fee: u64,
	pub non_canonical: bool,
	pub backend: AnchorBackend,
	pub confirmed: bool,
	pub mainnet_acknowledged: bool,
}

impl NativeRecordOptions {
	/// Create native on-chain anchoring options with default settings.
	#[must_use]
	pub fn new(program_id: String, cluster: Cluster, build_record: PathBuf) -> Self {
		Self {
			program_id,
			cluster,
			build_record,
			authority: None,
			payer: None,
			export_authority: None,
			export_output: None,
			export_encoding: ExportEncoding::Base64,
			priority_fee: 0,
			non_canonical: false,
			backend: AnchorBackend::Pmp,
			confirmed: false,
			mainnet_acknowledged: false,
		}
	}
}

/// Structured result emitted by [`record_program_native`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeRecordOutcome {
	pub backend: String,
	pub canonical: bool,
	pub action: String,
	pub cluster: String,
	pub program_id: String,
	pub pda_address: String,
	pub authority: String,
	pub payer: String,
	pub executable_hash: String,
	pub deployed_slot: Option<u64>,
	pub signature: Option<String>,
	pub exported_path: Option<String>,
}

/// Structured result emitted by [`submit_remote_verification`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteVerifySubmitResponse {
	pub remote_url: String,
	pub program_id: String,
	pub uploader: String,
	pub status_code: u16,
	pub body: Value,
}

/// Structured result emitted by [`fetch_remote_verification_status`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteVerifyStatusResponse {
	pub remote_url: String,
	pub program_id: String,
	pub is_verified: bool,
	pub message: Option<String>,
	pub on_chain_hash: Option<String>,
	pub executable_hash: Option<String>,
	pub last_verified_at: Option<String>,
	pub repo_url: Option<String>,
	pub raw: Value,
}

/// Derive a Program Metadata Program PDA for an arbitrary 16-byte `seed`.
///
/// Pass `authority = None` for the canonical PDA (`[program_id, seed]`) or
/// `authority = Some(&pubkey)` for a non-canonical PDA
/// (`[program_id, authority, seed]`).
#[must_use]
pub fn derive_pmp_pda_with_seed(
	program_id: &Address,
	authority: Option<&Address>,
	seed: &[u8; 16],
) -> (Address, u8) {
	let pmp = pmp_program_id();
	match authority {
		None => Address::find_program_address(&[program_id.as_ref(), seed], &pmp),
		Some(auth) => {
			Address::find_program_address(&[program_id.as_ref(), auth.as_ref(), seed], &pmp)
		}
	}
}

/// Derive a Program Metadata Program PDA for `pina-verify`.
///
/// Pass `authority = None` for the canonical PDA (`[program_id, seed]`) or
/// `authority = Some(&pubkey)` for a non-canonical witness PDA
/// (`[program_id, authority, seed]`).
#[must_use]
pub fn derive_pmp_pda(program_id: &Address, authority: Option<&Address>) -> (Address, u8) {
	derive_pmp_pda_with_seed(program_id, authority, &PINA_VERIFY_SEED)
}

/// Derive a legacy `otter-verify` PDA (`["otter_verify", authority, program_id]`).
#[must_use]
pub fn derive_otter_verify_pda(program_id: &Address, authority: &Address) -> (Address, u8) {
	let otter = otter_verify_program_id();
	Address::find_program_address(
		&[b"otter_verify", authority.as_ref(), program_id.as_ref()],
		&otter,
	)
}

/// Encode a `compact-u16` (`short_vec` length prefix) per Solana wire format.
///
/// # Errors
///
/// Returns [`AnchorError::InvalidTransaction`] if `value > u16::MAX`.
pub fn encode_compact_u16(value: usize, out: &mut Vec<u8>) -> Result<(), AnchorError> {
	let v = u16::try_from(value).map_err(|_| {
		AnchorError::InvalidTransaction {
			reason: "compact-u16 value exceeds u16::MAX",
		}
	})?;
	if v < 0x80 {
		out.push(v as u8);
	} else if v < 0x4000 {
		out.push((v as u8) | 0x80);
		out.push((v >> 7) as u8);
	} else {
		out.push((v as u8) | 0x80);
		out.push(((v >> 7) as u8) | 0x80);
		out.push((v >> 14) as u8);
	}
	Ok(())
}

/// Compile a Solana legacy transaction message from ordered instructions.
///
/// Deduplicates account keys, always places `payer` at index `0` as a writable
/// signer, and orders accounts strictly into Solana's four canonical buckets:
/// `(writable signers, readonly signers, writable non-signers, readonly non-signers)`.
///
/// # Errors
///
/// Returns [`AnchorError::InvalidTransaction`] when `instructions` is empty or
/// account/instruction sizes exceed Solana's legacy message bounds.
pub fn compile_legacy_message(
	payer: &Address,
	recent_blockhash: [u8; 32],
	instructions: &[CompiledInstruction],
) -> Result<(Vec<u8>, Vec<Address>), AnchorError> {
	if instructions.is_empty() {
		return Err(AnchorError::InvalidTransaction {
			reason: "transaction must contain at least one instruction",
		});
	}

	// Track (is_signer, is_writable) per unique account key while preserving insertion order.
	let mut order: Vec<Address> = Vec::new();
	let mut flags: HashMap<Address, (bool, bool)> = HashMap::new();

	let mut record_key = |key: Address, signer: bool, writable: bool| {
		flags
			.entry(key)
			.and_modify(|(s, w)| {
				*s |= signer;
				*w |= writable;
			})
			.or_insert_with(|| {
				order.push(key);
				(signer, writable)
			});
	};

	record_key(*payer, true, true);
	for ix in instructions {
		for meta in &ix.accounts {
			record_key(meta.pubkey, meta.is_signer, meta.is_writable);
		}
		record_key(ix.program_id, false, false);
	}

	let mut writable_signers = Vec::new();
	let mut readonly_signers = Vec::new();
	let mut writable_non_signers = Vec::new();
	let mut readonly_non_signers = Vec::new();

	for key in order {
		let (is_signer, is_writable) = flags[&key];
		match (is_signer, is_writable) {
			(true, true) => writable_signers.push(key),
			(true, false) => readonly_signers.push(key),
			(false, true) => writable_non_signers.push(key),
			(false, false) => readonly_non_signers.push(key),
		}
	}

	let mut account_keys = Vec::with_capacity(
		writable_signers.len()
			+ readonly_signers.len()
			+ writable_non_signers.len()
			+ readonly_non_signers.len(),
	);
	account_keys.extend_from_slice(&writable_signers);
	account_keys.extend_from_slice(&readonly_signers);
	account_keys.extend_from_slice(&writable_non_signers);
	account_keys.extend_from_slice(&readonly_non_signers);

	if account_keys.len() > usize::from(u8::MAX) {
		return Err(AnchorError::InvalidTransaction {
			reason: "account count exceeds 255-entry legacy message table",
		});
	}

	let num_required_signatures = (writable_signers.len() + readonly_signers.len()) as u8;
	let num_readonly_signed = readonly_signers.len() as u8;
	let num_readonly_unsigned = readonly_non_signers.len() as u8;

	let mut required_signers = Vec::with_capacity(usize::from(num_required_signatures));
	required_signers.extend_from_slice(&writable_signers);
	required_signers.extend_from_slice(&readonly_signers);

	let index_of: HashMap<Address, u8> = account_keys
		.iter()
		.enumerate()
		.map(|(idx, key)| (*key, idx as u8))
		.collect();

	let mut message = Vec::with_capacity(128 + account_keys.len() * 32);
	message.push(num_required_signatures);
	message.push(num_readonly_signed);
	message.push(num_readonly_unsigned);
	encode_compact_u16(account_keys.len(), &mut message)?;
	for key in &account_keys {
		message.extend_from_slice(key.as_ref());
	}
	message.extend_from_slice(&recent_blockhash);
	encode_compact_u16(instructions.len(), &mut message)?;
	for ix in instructions {
		message.push(index_of[&ix.program_id]);
		encode_compact_u16(ix.accounts.len(), &mut message)?;
		for meta in &ix.accounts {
			message.push(index_of[&meta.pubkey]);
		}
		encode_compact_u16(ix.data.len(), &mut message)?;
		message.extend_from_slice(&ix.data);
	}

	Ok((message, required_signers))
}

/// Sign a compiled legacy Solana message with every required signer in exact
/// header order and validate the resulting wire envelope.
///
/// # Errors
///
/// Returns [`AnchorError::InvalidTransaction`] if any required signer is
/// missing or the envelope fails validation, or [`AnchorError::TransactionTooLarge`]
/// if the wire payload exceeds 1,232 bytes.
pub fn sign_legacy_transaction(
	message: &[u8],
	required_signers: &[Address],
	available_signers: &[(Address, &SigningKey)],
) -> Result<Vec<u8>, AnchorError> {
	if message.first().copied().map(usize::from) != Some(required_signers.len()) {
		return Err(AnchorError::InvalidTransaction {
			reason: "signer count does not match compiled message header",
		});
	}
	let mut wire = Vec::with_capacity(1 + required_signers.len() * 64 + message.len());
	encode_compact_u16(required_signers.len(), &mut wire)?;
	for expected in required_signers {
		let (_, key) = available_signers
			.iter()
			.find(|(addr, _)| addr == expected)
			.ok_or(AnchorError::InvalidTransaction {
				reason: "missing required signer keypair for compiled transaction",
			})?;
		let sig = key.sign(message);
		wire.extend_from_slice(&sig.to_bytes());
	}
	wire.extend_from_slice(message);
	finalize_wire_transaction(wire)
}

/// Build an unsigned legacy Solana transaction (with zeroed 64-byte signature
/// placeholders) suitable for multisig / Squads export.
///
/// # Errors
///
/// Returns [`AnchorError::InvalidTransaction`] or [`AnchorError::TransactionTooLarge`]
/// if validation or packet-size limits fail.
pub fn unsigned_legacy_transaction(
	message: &[u8],
	signature_count: usize,
) -> Result<Vec<u8>, AnchorError> {
	if message.first().copied().map(usize::from) != Some(signature_count) {
		return Err(AnchorError::InvalidTransaction {
			reason: "signature count does not match compiled message header",
		});
	}
	let mut wire = Vec::with_capacity(1 + signature_count * 64 + message.len());
	encode_compact_u16(signature_count, &mut wire)?;
	for _ in 0..signature_count {
		wire.extend_from_slice(&[0_u8; 64]);
	}
	wire.extend_from_slice(message);
	finalize_wire_transaction(wire)
}

fn finalize_wire_transaction(wire: Vec<u8>) -> Result<Vec<u8>, AnchorError> {
	if wire.len() > MAX_SOLANA_TX_BYTES {
		return Err(AnchorError::TransactionTooLarge { size: wire.len() });
	}
	validate_transaction_wire(&wire).map_err(|()| {
		AnchorError::InvalidTransaction {
			reason: "compiled transaction failed wire structure validation",
		}
	})?;
	Ok(wire)
}

/// Build a `ComputeBudget::SetComputeUnitPrice` instruction (`tag = 3`).
#[must_use]
pub fn build_compute_budget_price_ix(micro_lamports: u64) -> CompiledInstruction {
	let mut data = Vec::with_capacity(9);
	data.push(3);
	data.extend_from_slice(&micro_lamports.to_le_bytes());
	CompiledInstruction {
		program_id: Address::from_str_const(COMPUTE_BUDGET_PROGRAM_ID),
		accounts: Vec::new(),
		data,
	}
}

/// Build a `ComputeBudget::SetComputeUnitLimit` instruction (`tag = 2`).
#[must_use]
fn build_compute_budget_limit_ix(units: u32) -> CompiledInstruction {
	let mut data = Vec::with_capacity(5);
	data.push(2);
	data.extend_from_slice(&units.to_le_bytes());
	CompiledInstruction {
		program_id: Address::from_str_const(COMPUTE_BUDGET_PROGRAM_ID),
		accounts: Vec::new(),
		data,
	}
}

/// Build a `SystemProgram::Transfer` instruction (`tag = 2u32 LE`).
#[must_use]
pub fn build_system_transfer_ix(from: Address, to: Address, lamports: u64) -> CompiledInstruction {
	let mut data = Vec::with_capacity(12);
	data.extend_from_slice(&2_u32.to_le_bytes());
	data.extend_from_slice(&lamports.to_le_bytes());
	CompiledInstruction {
		program_id: Address::from_str_const(SYSTEM_PROGRAM_ID),
		accounts: vec![
			AccountMeta {
				pubkey: from,
				is_signer: true,
				is_writable: true,
			},
			AccountMeta {
				pubkey: to,
				is_signer: false,
				is_writable: true,
			},
		],
		data,
	}
}

/// Zlib-compress arbitrary bytes for Program Metadata Program storage.
#[must_use]
pub(crate) fn compress_zlib(bytes: &[u8]) -> Vec<u8> {
	let mut encoder = ZlibEncoder::new(Vec::new(), ZlibLevel::default());
	let _ = encoder.write_all(bytes);
	encoder.finish().unwrap_or_default()
}

/// Encode raw wire transaction bytes as base64 or base58.
#[must_use]
pub(crate) fn encode_wire_transaction(wire: &[u8], encoding: ExportEncoding) -> String {
	match encoding {
		ExportEncoding::Base64 => base64::engine::general_purpose::STANDARD.encode(wire),
		ExportEncoding::Base58 => bs58::encode(wire).into_string(),
	}
}

/// Serialize and zlib-compress an [`OnChainVerifyWitness`] for PMP storage.
#[must_use]
pub fn encode_pmp_witness(witness: &OnChainVerifyWitness) -> Vec<u8> {
	let json_bytes = serde_json::to_vec(witness).unwrap_or_default();
	compress_zlib(&json_bytes)
}

/// Serialize and zlib-compress an [`OnChainVerifyWitness`] after enforcing the
/// reader's [`MAX_WITNESS_DECOMPRESSED_BYTES`] cap so oversized witnesses fail
/// closed before submission or export.
fn encode_checked_pmp_witness(witness: &OnChainVerifyWitness) -> Result<Vec<u8>, AnchorError> {
	let json_bytes = serde_json::to_vec(witness).unwrap_or_default();
	if json_bytes.len() as u64 > MAX_WITNESS_DECOMPRESSED_BYTES {
		return Err(AnchorError::WitnessCodec {
			reason: format!(
				"witness JSON is {} bytes, exceeding the {MAX_WITNESS_DECOMPRESSED_BYTES}-byte \
				 limit",
				json_bytes.len()
			),
		});
	}
	Ok(compress_zlib(&json_bytes))
}

/// Decoded header and decompressed direct UTF-8 JSON bytes from any PMP
/// Metadata account (`discriminator == 2`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ParsedPmpMetadata {
	pub(crate) pda: Address,
	pub(crate) program: Address,
	pub(crate) authority: Option<Address>,
	pub(crate) canonical: bool,
	pub(crate) mutable: bool,
	pub(crate) data: Vec<u8>,
}

/// Parse and validate a raw Program Metadata Program account carrying direct
/// UTF-8 JSON under `expected_seed`, enforcing a `max_decompressed_bytes` cap.
pub(crate) fn parse_pmp_metadata_bytes(
	pda: Address,
	data: &[u8],
	expected_seed: &[u8; 16],
	max_decompressed_bytes: u64,
) -> Result<ParsedPmpMetadata, AnchorError> {
	if data.len() < PMP_HEADER_BYTES {
		return Err(AnchorError::InvalidPmpAccount {
			reason: "account data is shorter than 96-byte Program Metadata header",
		});
	}

	if data[0] != PMP_ACCOUNT_DISCRIMINATOR_METADATA {
		return Err(AnchorError::InvalidPmpAccount {
			reason: "unexpected Program Metadata account discriminator (expected 2)",
		});
	}

	let mut program_bytes = [0_u8; 32];
	program_bytes.copy_from_slice(&data[1..33]);
	let program = Address::new_from_array(program_bytes);

	let mut authority_bytes = [0_u8; 32];
	authority_bytes.copy_from_slice(&data[33..65]);
	let authority =
		(authority_bytes != [0_u8; 32]).then(|| Address::new_from_array(authority_bytes));

	let mutable = data[65] != 0;
	let canonical = data[66] != 0;

	if data[67..83] != *expected_seed {
		return Err(AnchorError::InvalidPmpAccount {
			reason: "Program Metadata seed does not match expected seed",
		});
	}

	if data[83] != PMP_ENCODING_UTF8
		|| data[85] != PMP_FORMAT_JSON
		|| data[86] != PMP_DATA_SOURCE_DIRECT
	{
		return Err(AnchorError::InvalidPmpAccount {
			reason: "Program Metadata account must be direct UTF-8 JSON",
		});
	}

	let compression = data[84];
	let data_length = u32::from_le_bytes([data[87], data[88], data[89], data[90]]) as usize;
	if data_length == 0 {
		return Err(AnchorError::InvalidPmpAccount {
			reason: "declared metadata payload length is zero",
		});
	}
	let raw_payload = data
		.get(PMP_HEADER_BYTES..)
		.and_then(|rest| rest.get(..data_length))
		.ok_or(AnchorError::InvalidPmpAccount {
			reason: "declared metadata payload length exceeds account data",
		})?;
	let payload = match compression {
		PMP_COMPRESSION_NONE => {
			if raw_payload.len() as u64 > max_decompressed_bytes {
				return Err(AnchorError::InvalidPmpAccount {
					reason: "metadata payload exceeds safety limit",
				});
			}
			raw_payload.to_vec()
		}
		PMP_COMPRESSION_ZLIB => decompress_bounded_zlib(raw_payload, max_decompressed_bytes)?,
		_ => {
			return Err(AnchorError::InvalidPmpAccount {
				reason: "unsupported compression codec (expected none or zlib)",
			});
		}
	};

	Ok(ParsedPmpMetadata {
		pda,
		program,
		authority,
		canonical,
		mutable,
		data: payload,
	})
}

/// Parse and validate a raw Program Metadata Program account carrying a
/// `pina-verify` witness payload.
///
/// Enforces the exact 96-byte PMP `Header` layout, seed equality, direct UTF-8
/// JSON format, and bounded zlib decompression (`64 KiB` cap).
///
/// # Errors
///
/// Returns [`AnchorError::InvalidPmpAccount`] or [`AnchorError::WitnessCodec`]
/// when the account header, compression, or JSON payload is malformed.
pub fn parse_pmp_witness_account(
	pda: Address,
	data: &[u8],
) -> Result<ParsedPmpWitness, AnchorError> {
	let parsed =
		parse_pmp_metadata_bytes(pda, data, &PINA_VERIFY_SEED, MAX_WITNESS_DECOMPRESSED_BYTES)?;
	let value: Value = crate::json_from_slice(&parsed.data).map_err(|error| {
		AnchorError::WitnessCodec {
			reason: error.to_string(),
		}
	})?;
	let witness = parse_on_chain_verify_witness(&value)?;
	let witness_program = parse_solana_address(&witness.program_id).map_err(|_| {
		AnchorError::InvalidPmpAccount {
			reason: "witness JSON programId is not a valid Solana address",
		}
	})?;
	if witness_program != parsed.program {
		return Err(AnchorError::InvalidPmpAccount {
			reason: "witness JSON programId does not match Program Metadata header program",
		});
	}

	Ok(ParsedPmpWitness {
		pda: parsed.pda,
		program: parsed.program,
		authority: parsed.authority,
		canonical: parsed.canonical,
		mutable: parsed.mutable,
		witness,
	})
}

fn parse_on_chain_verify_witness(value: &Value) -> Result<OnChainVerifyWitness, AnchorError> {
	let obj = value.as_object().ok_or_else(|| {
		AnchorError::WitnessCodec {
			reason: "witness JSON must be an object".to_owned(),
		}
	})?;
	let req_str = |key: &str| -> Result<String, AnchorError> {
		obj.get(key)
			.and_then(Value::as_str)
			.map(str::to_owned)
			.ok_or_else(|| {
				AnchorError::WitnessCodec {
					reason: format!("missing or invalid string field `{key}`"),
				}
			})
	};
	let opt_str = |key: &str| -> Result<Option<String>, AnchorError> {
		match obj.get(key) {
			None | Some(Value::Null) => Ok(None),
			Some(Value::String(s)) => Ok(Some(s.clone())),
			Some(_) => {
				Err(AnchorError::WitnessCodec {
					reason: format!("invalid string field `{key}`"),
				})
			}
		}
	};
	let features = obj
		.get("features")
		.and_then(Value::as_array)
		.ok_or_else(|| {
			AnchorError::WitnessCodec {
				reason: "missing or invalid array field `features`".to_owned(),
			}
		})?
		.iter()
		.map(|item| {
			item.as_str().map(str::to_owned).ok_or_else(|| {
				AnchorError::WitnessCodec {
					reason: "invalid string entry in `features`".to_owned(),
				}
			})
		})
		.collect::<Result<Vec<_>, _>>()?;
	let default_features = obj
		.get("defaultFeatures")
		.and_then(Value::as_bool)
		.ok_or_else(|| {
			AnchorError::WitnessCodec {
				reason: "missing or invalid boolean field `defaultFeatures`".to_owned(),
			}
		})?;
	let compact = match obj.get("compact") {
		None | Some(Value::Null) => false,
		Some(Value::Bool(flag)) => *flag,
		Some(_) => {
			return Err(AnchorError::WitnessCodec {
				reason: "invalid boolean field `compact`".to_owned(),
			});
		}
	};

	Ok(OnChainVerifyWitness {
		schema_version: req_str("schemaVersion")?,
		program_id: req_str("programId")?,
		executable_sha256: req_str("executableSha256")?,
		repository: req_str("repository")?,
		revision: req_str("revision")?,
		source_tree_sha256: opt_str("sourceTreeSha256")?,
		cargo_lock_sha256: req_str("cargoLockSha256")?,
		driver: req_str("driver")?,
		driver_version: opt_str("driverVersion")?,
		agave_version: opt_str("agaveVersion")?,
		platform_tools_version: opt_str("platformToolsVersion")?,
		platform_tools_sha256: opt_str("platformToolsSha256")?,
		sbpf_arch: req_str("sbpfArch")?,
		builder_image: opt_str("builderImage")?,
		library_name: req_str("libraryName")?,
		workspace_path: req_str("workspacePath")?,
		program_path: req_str("programPath")?,
		features,
		default_features,
		compact,
	})
}

fn decompress_bounded_zlib(
	compressed: &[u8],
	max_decompressed_bytes: u64,
) -> Result<Vec<u8>, AnchorError> {
	let mut decoder = ZlibDecoder::new(compressed);
	let mut out = Vec::new();
	decoder
		.by_ref()
		.take(max_decompressed_bytes.saturating_add(1))
		.read_to_end(&mut out)
		.map_err(|error| {
			AnchorError::WitnessCodec {
				reason: error.to_string(),
			}
		})?;
	if out.len() as u64 > max_decompressed_bytes {
		return Err(AnchorError::InvalidPmpAccount {
			reason: "decompressed payload exceeds safety limit",
		});
	}
	Ok(out)
}

/// Build a Program Metadata Program `Initialize` (tag `1`) or `SetData` (tag `3`)
/// instruction writing a direct zlib-compressed UTF-8 JSON `pina-verify` witness.
#[must_use]
pub fn build_pmp_write_ix(
	is_update: bool,
	metadata_pda: Address,
	authority: Address,
	program_id: Address,
	program_data: Option<Address>,
	compressed_payload: &[u8],
) -> CompiledInstruction {
	build_pmp_write_ix_with_seed(
		is_update,
		&PINA_VERIFY_SEED,
		metadata_pda,
		authority,
		program_id,
		program_data,
		None,
		compressed_payload,
	)
}

/// Build a Program Metadata Program `Initialize` (tag `1`) or `SetData` (tag `3`)
/// instruction for an arbitrary 16-byte `seed`, supporting both inline payloads
/// and buffer-backed updates (`buffer_account = Some(...)`, empty payload).
#[allow(clippy::too_many_arguments)]
#[must_use]
pub(crate) fn build_pmp_write_ix_with_seed(
	is_update: bool,
	seed: &[u8; 16],
	metadata_pda: Address,
	authority: Address,
	program_id: Address,
	program_data: Option<Address>,
	buffer_account: Option<Address>,
	compressed_payload: &[u8],
) -> CompiledInstruction {
	let pmp = pmp_program_id();
	let program_data_account = program_data.unwrap_or(pmp);

	if is_update {
		let mut data = Vec::with_capacity(5 + compressed_payload.len());
		data.push(PMP_IX_SET_DATA);
		data.push(PMP_ENCODING_UTF8);
		data.push(PMP_COMPRESSION_ZLIB);
		data.push(PMP_FORMAT_JSON);
		data.push(PMP_DATA_SOURCE_DIRECT);
		data.extend_from_slice(compressed_payload);
		CompiledInstruction {
			program_id: pmp,
			accounts: vec![
				AccountMeta {
					pubkey: metadata_pda,
					is_signer: false,
					is_writable: true,
				},
				AccountMeta {
					pubkey: authority,
					is_signer: true,
					is_writable: false,
				},
				// Buffer account or PMP program ID placeholder when passing inline data.
				AccountMeta {
					pubkey: buffer_account.unwrap_or(pmp),
					is_signer: false,
					is_writable: false,
				},
				AccountMeta {
					pubkey: program_id,
					is_signer: false,
					is_writable: false,
				},
				AccountMeta {
					pubkey: program_data_account,
					is_signer: false,
					is_writable: false,
				},
			],
			data,
		}
	} else {
		let mut data = Vec::with_capacity(21 + compressed_payload.len());
		data.push(PMP_IX_INITIALIZE);
		data.extend_from_slice(seed);
		data.push(PMP_ENCODING_UTF8);
		data.push(PMP_COMPRESSION_ZLIB);
		data.push(PMP_FORMAT_JSON);
		data.push(PMP_DATA_SOURCE_DIRECT);
		data.extend_from_slice(compressed_payload);
		CompiledInstruction {
			program_id: pmp,
			accounts: vec![
				AccountMeta {
					pubkey: metadata_pda,
					is_signer: false,
					is_writable: true,
				},
				AccountMeta {
					pubkey: authority,
					is_signer: true,
					is_writable: false,
				},
				AccountMeta {
					pubkey: program_id,
					is_signer: false,
					is_writable: false,
				},
				AccountMeta {
					pubkey: program_data_account,
					is_signer: false,
					is_writable: false,
				},
				AccountMeta {
					pubkey: Address::from_str_const(SYSTEM_PROGRAM_ID),
					is_signer: false,
					is_writable: false,
				},
			],
			data,
		}
	}
}

/// Build a Program Metadata Program `Allocate` (tag `7`) instruction creating a PDA buffer.
#[must_use]
pub(crate) fn build_pmp_allocate_ix(
	buffer: Address,
	authority: Address,
	program_id: Address,
	program_data: Option<Address>,
	seed: &[u8; 16],
) -> CompiledInstruction {
	let pmp = pmp_program_id();
	let mut data = Vec::with_capacity(17);
	data.push(PMP_IX_ALLOCATE);
	data.extend_from_slice(seed);
	CompiledInstruction {
		program_id: pmp,
		accounts: vec![
			AccountMeta {
				pubkey: buffer,
				is_signer: false,
				is_writable: true,
			},
			AccountMeta {
				pubkey: authority,
				is_signer: true,
				is_writable: false,
			},
			AccountMeta {
				pubkey: program_id,
				is_signer: false,
				is_writable: false,
			},
			AccountMeta {
				pubkey: program_data.unwrap_or(pmp),
				is_signer: false,
				is_writable: false,
			},
			AccountMeta {
				pubkey: Address::from_str_const(SYSTEM_PROGRAM_ID),
				is_signer: false,
				is_writable: false,
			},
		],
		data,
	}
}

/// Build a Program Metadata Program `Write` (tag `0`) instruction appending a chunk at `offset`.
#[must_use]
pub(crate) fn build_pmp_buffer_write_ix(
	buffer: Address,
	authority: Address,
	offset: u32,
	chunk: &[u8],
) -> CompiledInstruction {
	let pmp = pmp_program_id();
	let mut data = Vec::with_capacity(5 + chunk.len());
	data.push(PMP_IX_WRITE);
	data.extend_from_slice(&offset.to_le_bytes());
	data.extend_from_slice(chunk);
	CompiledInstruction {
		program_id: pmp,
		accounts: vec![
			AccountMeta {
				pubkey: buffer,
				is_signer: false,
				is_writable: true,
			},
			AccountMeta {
				pubkey: authority,
				is_signer: true,
				is_writable: false,
			},
			AccountMeta {
				pubkey: pmp,
				is_signer: false,
				is_writable: false,
			},
		],
		data,
	}
}

/// Build a Program Metadata Program `Extend` (tag `8`) instruction growing an account by `extra_length`.
#[must_use]
pub(crate) fn build_pmp_extend_ix(
	account: Address,
	authority: Address,
	program_id: Address,
	program_data: Option<Address>,
	extra_length: u16,
) -> CompiledInstruction {
	let pmp = pmp_program_id();
	let mut data = Vec::with_capacity(3);
	data.push(PMP_IX_EXTEND);
	data.extend_from_slice(&extra_length.to_le_bytes());
	CompiledInstruction {
		program_id: pmp,
		accounts: vec![
			AccountMeta {
				pubkey: account,
				is_signer: false,
				is_writable: true,
			},
			AccountMeta {
				pubkey: authority,
				is_signer: true,
				is_writable: false,
			},
			AccountMeta {
				pubkey: program_id,
				is_signer: false,
				is_writable: false,
			},
			AccountMeta {
				pubkey: program_data.unwrap_or(pmp),
				is_signer: false,
				is_writable: false,
			},
		],
		data,
	}
}

/// Build a Program Metadata Program `Close` (tag `6`) instruction reclaiming rent to `destination`.
#[must_use]
pub(crate) fn build_pmp_close_ix(
	account: Address,
	authority: Address,
	program_id: Address,
	program_data: Option<Address>,
	destination: Address,
) -> CompiledInstruction {
	let pmp = pmp_program_id();
	CompiledInstruction {
		program_id: pmp,
		accounts: vec![
			AccountMeta {
				pubkey: account,
				is_signer: false,
				is_writable: true,
			},
			AccountMeta {
				pubkey: authority,
				is_signer: true,
				is_writable: false,
			},
			AccountMeta {
				pubkey: program_id,
				is_signer: false,
				is_writable: false,
			},
			AccountMeta {
				pubkey: program_data.unwrap_or(pmp),
				is_signer: false,
				is_writable: false,
			},
			AccountMeta {
				pubkey: destination,
				is_signer: false,
				is_writable: true,
			},
		],
		data: vec![PMP_IX_CLOSE],
	}
}

/// Parameters for planning an inline or chunked Program Metadata Program write.
pub(crate) struct PmpWriteRequest<'a> {
	pub(crate) program_id: Address,
	pub(crate) program_data: Option<Address>,
	pub(crate) authority: Address,
	pub(crate) payer: Address,
	pub(crate) seed: [u8; 16],
	pub(crate) compressed_payload: &'a [u8],
	pub(crate) priority_fee: u64,
	pub(crate) blockhash: [u8; 32],
}

/// Ordered sequence of transactions that writes a PMP metadata payload on-chain.
pub(crate) struct PmpWritePlan {
	pub(crate) metadata_pda: Address,
	#[cfg_attr(not(test), allow(dead_code))]
	pub(crate) is_update: bool,
	pub(crate) transactions: Vec<Vec<CompiledInstruction>>,
}

/// Export unsigned verification anchor transaction(s) for a staged multisig/Squads
/// upgrade before the upgraded bytecode is live on-chain.
#[allow(clippy::too_many_arguments)]
pub(crate) fn export_unsigned_verify_txs_for_upgrade(
	target: &Cluster,
	program_id: Address,
	authority: Address,
	payer: Address,
	backend: AnchorBackend,
	witness: &OnChainVerifyWitness,
	priority_fee: u64,
	encoding: ExportEncoding,
	timeout: Duration,
) -> Result<(Address, Vec<String>), AnchorError> {
	let client = JsonRpc::new(target.rpc(), timeout, target.is_loopback());
	let blockhash = fetch_latest_blockhash(&client)?;

	match backend {
		AnchorBackend::Pmp => {
			let loader = Address::from_str_const(crate::solana_loader::BPF_LOADER_UPGRADEABLE);
			let (program_data, _) = Address::find_program_address(&[program_id.as_ref()], &loader);
			let compressed = encode_checked_pmp_witness(witness)?;
			let plan = plan_pmp_metadata_write(
				&client,
				&PmpWriteRequest {
					program_id,
					program_data: Some(program_data),
					authority,
					payer,
					seed: PINA_VERIFY_SEED,
					compressed_payload: &compressed,
					priority_fee,
					blockhash,
				},
			)?;
			let mut encoded = Vec::with_capacity(plan.transactions.len());
			for instructions in &plan.transactions {
				let (message, signers) = compile_legacy_message(&payer, blockhash, instructions)?;
				let wire = unsigned_legacy_transaction(&message, signers.len())?;
				encoded.push(encode_wire_transaction(&wire, encoding));
			}
			Ok((plan.metadata_pda, encoded))
		}
		AnchorBackend::OtterVerify => {
			if payer != authority {
				return Err(AnchorError::SeparatePayerUnsupported);
			}
			let (pda, _) = derive_otter_verify_pda(&program_id, &authority);
			let existing = fetch_optional_account(&client, &pda)?;
			let is_update = existing.is_some_and(|account| {
				account.owner == OTTER_VERIFY_PROGRAM_ID && !account.data.is_empty()
			});
			let mut ixs = Vec::with_capacity(2);
			if priority_fee > 0 {
				ixs.push(build_compute_budget_price_ix(priority_fee));
			}
			ixs.push(build_otter_verify_ix(
				is_update, pda, authority, program_id, witness, 0,
			));
			let (message, signers) = compile_legacy_message(&payer, blockhash, &ixs)?;
			let wire = unsigned_legacy_transaction(&message, signers.len())?;
			Ok((pda, vec![encode_wire_transaction(&wire, encoding)]))
		}
	}
}

/// Plan an inline (1-tx) or chunked buffer (multi-tx) Program Metadata Program
/// write for arbitrary zlib-compressed UTF-8 JSON payloads.
///
/// Uses deterministic non-canonical PDA buffers for large updates so both direct
/// signing and unsigned Squads/multisig export require zero ephemeral keypairs.
pub(crate) fn plan_pmp_metadata_write(
	client: &JsonRpc,
	req: &PmpWriteRequest<'_>,
) -> Result<PmpWritePlan, AnchorError> {
	let pda_authority = req.program_data.is_none().then_some(&req.authority);
	let (metadata_pda, _) = derive_pmp_pda_with_seed(&req.program_id, pda_authority, &req.seed);
	let existing = fetch_optional_account(client, &metadata_pda)?;
	let (existing_disc, existing_space, existing_lamports) = match existing.as_ref() {
		None => (None, 0, 0),
		Some(account) if account.owner == SYSTEM_PROGRAM_ID && account.data.is_empty() => {
			(None, 0, account.lamports)
		}
		Some(account)
			if account.owner == PMP_PROGRAM_ID
				&& account.data.first() == Some(&PMP_ACCOUNT_DISCRIMINATOR_BUFFER) =>
		{
			(
				Some(PMP_ACCOUNT_DISCRIMINATOR_BUFFER),
				account.data.len(),
				account.lamports,
			)
		}
		Some(account)
			if account.owner == PMP_PROGRAM_ID
				&& account.data.len() >= PMP_HEADER_BYTES
				&& account.data[0] == PMP_ACCOUNT_DISCRIMINATOR_METADATA =>
		{
			(
				Some(PMP_ACCOUNT_DISCRIMINATOR_METADATA),
				account.data.len(),
				account.lamports,
			)
		}
		Some(_) => {
			return Err(AnchorError::InvalidPmpAccount {
				reason: "target Program Metadata PDA has unexpected owner or uninitialized data",
			});
		}
	};

	let is_update = existing_disc == Some(PMP_ACCOUNT_DISCRIMINATOR_METADATA);
	let required_space = PMP_HEADER_BYTES + req.compressed_payload.len();
	let required_lamports = fetch_min_rent(client, required_space)?;
	let metadata_top_up = required_lamports.saturating_sub(existing_lamports);

	let wrap_priority = |mut ixs: Vec<CompiledInstruction>| -> Vec<CompiledInstruction> {
		if req.priority_fee > 0 {
			ixs.insert(0, build_compute_budget_price_ix(req.priority_fee));
		}
		ixs
	};

	// Fast path: inline single transaction when the payload fits inside Solana's
	// 1,232-byte legacy MTU (which is always well under the 10 KiB realloc limit).
	if existing_disc != Some(PMP_ACCOUNT_DISCRIMINATOR_BUFFER)
		&& req.compressed_payload.len() <= MAX_SOLANA_TX_BYTES
	{
		let mut inline_ixs = Vec::with_capacity(3);
		if metadata_top_up > 0 {
			inline_ixs.push(build_system_transfer_ix(
				req.payer,
				metadata_pda,
				metadata_top_up,
			));
		}
		inline_ixs.push(build_pmp_write_ix_with_seed(
			is_update,
			&req.seed,
			metadata_pda,
			req.authority,
			req.program_id,
			req.program_data,
			None,
			req.compressed_payload,
		));
		let inline_ixs = wrap_priority(inline_ixs);
		let (message, signers) = compile_legacy_message(&req.payer, req.blockhash, &inline_ixs)?;
		if 1 + signers.len() * 64 + message.len() <= MAX_SOLANA_TX_BYTES {
			return Ok(PmpWritePlan {
				metadata_pda,
				is_update,
				transactions: vec![inline_ixs],
			});
		}
	}

	let mut transactions = Vec::new();

	if is_update {
		// Chunked update via a deterministic non-canonical staging PDA buffer.
		let (staging_pda, _) =
			derive_pmp_pda_with_seed(&req.program_id, Some(&req.authority), &PMP_STAGING_SEED);
		let staging_existing = fetch_optional_account(client, &staging_pda)?;
		let (staging_allocated, staging_lamports) = match staging_existing.as_ref() {
			None => (false, 0),
			Some(account) if account.owner == SYSTEM_PROGRAM_ID && account.data.is_empty() => {
				(false, account.lamports)
			}
			Some(account)
				if account.owner == PMP_PROGRAM_ID
					&& account.data.first() == Some(&PMP_ACCOUNT_DISCRIMINATOR_BUFFER) =>
			{
				(true, account.lamports)
			}
			Some(_) => {
				return Err(AnchorError::InvalidPmpAccount {
					reason: "staging buffer PDA has unexpected owner or account type",
				});
			}
		};

		let staging_top_up = required_lamports.saturating_sub(staging_lamports);
		if !staging_allocated {
			let mut alloc_ixs = Vec::with_capacity(2);
			if staging_top_up > 0 {
				alloc_ixs.push(build_system_transfer_ix(
					req.payer,
					staging_pda,
					staging_top_up,
				));
			}
			alloc_ixs.push(build_pmp_allocate_ix(
				staging_pda,
				req.authority,
				req.program_id,
				None,
				&PMP_STAGING_SEED,
			));
			transactions.push(wrap_priority(alloc_ixs));
		} else if staging_top_up > 0 {
			transactions.push(wrap_priority(vec![build_system_transfer_ix(
				req.payer,
				staging_pda,
				staging_top_up,
			)]));
		}

		for (index, chunk) in req
			.compressed_payload
			.chunks(PMP_WRITE_CHUNK_BYTES)
			.enumerate()
		{
			let offset = (index * PMP_WRITE_CHUNK_BYTES) as u32;
			transactions.push(wrap_priority(vec![build_pmp_buffer_write_ix(
				staging_pda,
				req.authority,
				offset,
				chunk,
			)]));
		}

		let mut remaining_top_up = metadata_top_up;
		let extend_steps = required_space
			.saturating_sub(existing_space)
			.div_ceil(PMP_REALLOC_LIMIT)
			.saturating_sub(1);
		for step in 0..extend_steps {
			let delta = PMP_REALLOC_LIMIT as u16;
			let mut extend_ixs = Vec::with_capacity(3);
			if step > 0 {
				extend_ixs.push(build_compute_budget_limit_ix(
					200_000_u32.saturating_add(step as u32),
				));
			}
			if remaining_top_up > 0 {
				extend_ixs.push(build_system_transfer_ix(
					req.payer,
					metadata_pda,
					remaining_top_up,
				));
				remaining_top_up = 0;
			}
			extend_ixs.push(build_pmp_extend_ix(
				metadata_pda,
				req.authority,
				req.program_id,
				req.program_data,
				delta,
			));
			transactions.push(wrap_priority(extend_ixs));
		}

		let mut finish_ixs = Vec::with_capacity(3);
		if remaining_top_up > 0 {
			finish_ixs.push(build_system_transfer_ix(
				req.payer,
				metadata_pda,
				remaining_top_up,
			));
		}
		finish_ixs.push(build_pmp_write_ix_with_seed(
			true,
			&req.seed,
			metadata_pda,
			req.authority,
			req.program_id,
			req.program_data,
			Some(staging_pda),
			&[],
		));
		finish_ixs.push(build_pmp_close_ix(
			staging_pda,
			req.authority,
			req.program_id,
			None,
			req.payer,
		));
		transactions.push(wrap_priority(finish_ixs));
	} else {
		// Chunked create (or resuming a previously allocated PDA buffer).
		if existing_disc.is_none() {
			let mut alloc_ixs = Vec::with_capacity(2);
			if metadata_top_up > 0 {
				alloc_ixs.push(build_system_transfer_ix(
					req.payer,
					metadata_pda,
					metadata_top_up,
				));
			}
			alloc_ixs.push(build_pmp_allocate_ix(
				metadata_pda,
				req.authority,
				req.program_id,
				req.program_data,
				&req.seed,
			));
			transactions.push(wrap_priority(alloc_ixs));
		} else if metadata_top_up > 0 {
			transactions.push(wrap_priority(vec![build_system_transfer_ix(
				req.payer,
				metadata_pda,
				metadata_top_up,
			)]));
		}

		for (index, chunk) in req
			.compressed_payload
			.chunks(PMP_WRITE_CHUNK_BYTES)
			.enumerate()
		{
			let offset = (index * PMP_WRITE_CHUNK_BYTES) as u32;
			transactions.push(wrap_priority(vec![build_pmp_buffer_write_ix(
				metadata_pda,
				req.authority,
				offset,
				chunk,
			)]));
		}

		transactions.push(wrap_priority(vec![build_pmp_write_ix_with_seed(
			false,
			&req.seed,
			metadata_pda,
			req.authority,
			req.program_id,
			req.program_data,
			None,
			&[],
		)]));
	}

	Ok(PmpWritePlan {
		metadata_pda,
		is_update,
		transactions,
	})
}

/// Build an `otter-verify` Anchor `initialize` or `update` instruction.
#[must_use]
pub fn build_otter_verify_ix(
	is_update: bool,
	pda: Address,
	authority: Address,
	program_id: Address,
	witness: &OnChainVerifyWitness,
	deploy_slot: u64,
) -> CompiledInstruction {
	let disc = anchor_discriminator("global", if is_update { "update" } else { "initialize" });
	let args = otter_cli_args_from_witness(witness);
	let version = witness
		.agave_version
		.as_deref()
		.or(witness.driver_version.as_deref())
		.unwrap_or("0.5.2");

	let mut data = Vec::with_capacity(128);
	data.extend_from_slice(&disc);
	encode_borsh_string(version, &mut data);
	encode_borsh_string(&witness.repository, &mut data);
	encode_borsh_string(&witness.revision, &mut data);
	data.extend_from_slice(&(args.len() as u32).to_le_bytes());
	for arg in &args {
		encode_borsh_string(arg, &mut data);
	}
	data.extend_from_slice(&deploy_slot.to_le_bytes());

	CompiledInstruction {
		program_id: otter_verify_program_id(),
		accounts: vec![
			AccountMeta {
				pubkey: pda,
				is_signer: false,
				is_writable: true,
			},
			AccountMeta {
				pubkey: authority,
				is_signer: true,
				is_writable: true,
			},
			AccountMeta {
				pubkey: program_id,
				is_signer: false,
				is_writable: false,
			},
			AccountMeta {
				pubkey: Address::from_str_const(SYSTEM_PROGRAM_ID),
				is_signer: false,
				is_writable: false,
			},
		],
		data,
	}
}

/// Parse an on-chain `otter-verify` `BuildParams` Anchor account.
///
/// # Errors
///
/// Returns [`AnchorError::InvalidOtterAccount`] if the discriminator or Borsh
/// layout is truncated or invalid UTF-8.
pub fn parse_otter_verify_account(data: &[u8]) -> Result<OtterVerifyParams, AnchorError> {
	let expected_disc = anchor_discriminator("account", "BuildParams");
	if data.get(..8) != Some(expected_disc.as_slice()) {
		return Err(AnchorError::InvalidOtterAccount {
			reason: "missing or invalid otter-verify BuildParams discriminator",
		});
	}

	let mut offset = 8;
	let address = read_borsh_address(data, &mut offset)?;
	let signer = read_borsh_address(data, &mut offset)?;
	let version = read_borsh_string(data, &mut offset)?;
	let git_url = read_borsh_string(data, &mut offset)?;
	let commit = read_borsh_string(data, &mut offset)?;

	let args_len = read_borsh_u32(data, &mut offset)? as usize;
	if args_len > 256 {
		return Err(AnchorError::InvalidOtterAccount {
			reason: "args vector exceeds 256-entry safety cap",
		});
	}
	let mut args = Vec::with_capacity(args_len);
	for _ in 0..args_len {
		args.push(read_borsh_string(data, &mut offset)?);
	}

	let deploy_slot = read_borsh_u64(data, &mut offset)?;
	let bump = *data.get(offset).ok_or(AnchorError::InvalidOtterAccount {
		reason: "truncated bump byte",
	})?;

	Ok(OtterVerifyParams {
		address: address.to_string(),
		signer: signer.to_string(),
		version,
		git_url,
		commit,
		args,
		deploy_slot,
		bump,
	})
}

/// Construct an [`OnChainVerifyWitness`] from a validated local v1 or v2
/// [`VerifiedBuildRecord`].
///
/// # Errors
///
/// Returns [`AnchorError::Verify`] if the build record lacks public repository
/// or full 40-character Git revision provenance.
pub fn witness_from_build_record(
	program_id: &Address,
	record: &VerifiedBuildRecord,
) -> Result<OnChainVerifyWitness, AnchorError> {
	let (repository, revision) = match (record.repository(), record.revision()) {
		(Some(repo), Some(rev)) => (repo.to_owned(), rev.to_owned()),
		_ => return Err(VerifyError::MissingBuildProvenance.into()),
	};

	if let Some(v2) = record.v2() {
		Ok(OnChainVerifyWitness {
			schema_version: WITNESS_SCHEMA_VERSION.to_owned(),
			program_id: program_id.to_string(),
			executable_sha256: v2.executable_hash.clone(),
			repository,
			revision,
			source_tree_sha256: v2.source.source_tree_sha256.clone(),
			cargo_lock_sha256: v2.build.cargo_lock_sha256.clone(),
			driver: v2.toolchain.driver.clone(),
			driver_version: v2.toolchain.driver_version.clone(),
			agave_version: v2.toolchain.agave_version.clone(),
			platform_tools_version: v2.toolchain.platform_tools_version.clone(),
			platform_tools_sha256: v2.toolchain.platform_tools_sha256.clone(),
			sbpf_arch: v2.toolchain.sbpf_arch.clone(),
			builder_image: v2.toolchain.builder_image.clone(),
			library_name: v2.library_name.clone(),
			workspace_path: v2.build.workspace_path.clone(),
			program_path: v2.build.program_path.clone(),
			features: v2.build.features.clone(),
			default_features: v2.build.default_features,
			compact: v2.build.compact,
		})
	} else {
		Ok(OnChainVerifyWitness {
			schema_version: WITNESS_SCHEMA_VERSION.to_owned(),
			program_id: program_id.to_string(),
			executable_sha256: record.executable_hash().to_owned(),
			repository,
			revision,
			source_tree_sha256: None,
			cargo_lock_sha256: record.cargo_lock_sha256().to_owned(),
			driver: "solana-verify".to_owned(),
			driver_version: Some(record.solana_verify_version().to_owned()),
			agave_version: None,
			platform_tools_version: None,
			platform_tools_sha256: None,
			sbpf_arch: "v3".to_owned(),
			builder_image: None,
			library_name: record.library_name().to_owned(),
			workspace_path: record.workspace_path().to_owned(),
			program_path: record.program_path().to_owned(),
			features: record.features().to_vec(),
			default_features: record.default_features(),
			compact: false,
		})
	}
}

/// Fetch and parse a Program Metadata Program `pina-verify` witness account over
/// JSON-RPC, returning `Ok(None)` when the PDA does not exist on-chain.
///
/// # Errors
///
/// Returns [`AnchorError::Verify`], [`AnchorError::Rpc`], or
/// [`AnchorError::InvalidPmpAccount`] when the cluster URL is invalid, the RPC
/// request fails, or an existing account is malformed.
pub fn fetch_pmp_witness(
	cluster: &str,
	program_id: &Address,
	authority: Option<&Address>,
) -> Result<Option<ParsedPmpWitness>, AnchorError> {
	let target = Cluster::from_rpc_target(cluster)?;
	let client = JsonRpc::new(target.rpc(), DEFAULT_RPC_TIMEOUT, target.is_loopback());
	fetch_pmp_witness_with_client(&client, program_id, authority)
}

pub(crate) fn fetch_pmp_witness_with_client(
	client: &JsonRpc,
	program_id: &Address,
	authority: Option<&Address>,
) -> Result<Option<ParsedPmpWitness>, AnchorError> {
	let (pda, _) = derive_pmp_pda(program_id, authority);
	let Some(account) = fetch_optional_account(client, &pda)? else {
		return Ok(None);
	};
	if account.owner != PMP_PROGRAM_ID {
		return Err(AnchorError::InvalidPmpAccount {
			reason: "metadata PDA is not owned by the Program Metadata Program",
		});
	}
	parse_pmp_witness_account(pda, &account.data).map(Some)
}

/// Fetch and parse an `otter-verify` PDA over JSON-RPC, returning `Ok(None)`
/// when the account does not exist on-chain.
///
/// # Errors
///
/// Returns [`AnchorError::Verify`], [`AnchorError::Rpc`], or
/// [`AnchorError::InvalidOtterAccount`] on cluster, RPC, or account decoding
/// errors.
pub fn fetch_otter_verify_pda(
	cluster: &str,
	program_id: &Address,
	authority: &Address,
) -> Result<Option<OtterVerifyParams>, AnchorError> {
	let target = Cluster::from_rpc_target(cluster)?;
	let client = JsonRpc::new(target.rpc(), DEFAULT_RPC_TIMEOUT, target.is_loopback());
	fetch_otter_verify_pda_with_client(&client, program_id, authority)
}

pub(crate) fn fetch_otter_verify_pda_with_client(
	client: &JsonRpc,
	program_id: &Address,
	authority: &Address,
) -> Result<Option<OtterVerifyParams>, AnchorError> {
	let (pda, _) = derive_otter_verify_pda(program_id, authority);
	let Some(account) = fetch_optional_account(client, &pda)? else {
		return Ok(None);
	};
	if account.owner != OTTER_VERIFY_PROGRAM_ID {
		return Err(AnchorError::InvalidOtterAccount {
			reason: "account is not owned by otter-verify",
		});
	}
	parse_otter_verify_account(&account.data).map(Some)
}

/// Validated, frozen native verification anchoring plan ready for operator
/// confirmation and execution without re-reading build records or keypairs.
pub struct NativeRecordPlan {
	program_id: Address,
	cluster: Cluster,
	backend: AnchorBackend,
	canonical: bool,
	pda: Address,
	witness: OnChainVerifyWitness,
	signers: ResolvedSigners,
	priority_fee: u64,
	export_encoding: ExportEncoding,
	confirmed: bool,
}

impl NativeRecordPlan {
	/// Mark this plan as confirmed by the operator for transaction submission.
	pub fn confirm(&mut self) {
		self.confirmed = true;
	}

	/// Return whether this plan exports an unsigned transaction instead of submitting.
	#[must_use]
	pub const fn is_export(&self) -> bool {
		matches!(self.signers, ResolvedSigners::Export { .. })
	}

	/// Render the non-secret provenance and destination summary for operator review.
	#[must_use]
	pub fn render_plan_text(&self) -> String {
		use std::fmt::Write as _;

		let (authority, payer) = self.signers.addresses();
		let mut out = String::new();
		let _ = writeln!(out, "Verification record plan:");
		let _ = writeln!(out, "  Backend     {}", self.backend);
		let _ = writeln!(
			out,
			"  Canonical   {}",
			if self.canonical { "yes" } else { "no" }
		);
		let _ = writeln!(out, "  Cluster     {}", self.cluster.display_name());
		let _ = writeln!(out, "  Program     {}", self.program_id);
		let _ = writeln!(out, "  PDA         {}", self.pda);
		let _ = writeln!(out, "  Repository  {}", self.witness.repository);
		let _ = writeln!(out, "  Revision    {}", self.witness.revision);
		let _ = writeln!(out, "  Hash        {}", self.witness.executable_sha256);
		let _ = writeln!(out, "  Authority   {authority}");
		let _ = writeln!(out, "  Payer       {payer}");
		if self.priority_fee > 0 {
			let _ = writeln!(out, "  Priority    {} microlamports/CU", self.priority_fee);
		}
		out
	}
}

/// Validate inputs, read and freeze the build record and keypairs in memory,
/// and return a [`NativeRecordPlan`] ready for review and execution.
///
/// # Errors
///
/// Returns [`AnchorError`] if addresses, cluster safeguards, build record, or
/// signer files are invalid.
pub fn prepare_native_record(
	options: &NativeRecordOptions,
) -> Result<NativeRecordPlan, AnchorError> {
	let program_id = parse_solana_address(&options.program_id)?;
	let is_export = options.export_authority.is_some();

	if !is_export
		&& options.cluster.requires_mainnet_acknowledgement()
		&& !options.mainnet_acknowledged
	{
		return Err(AnchorError::Verify(
			VerifyError::MainnetAcknowledgementRequired,
		));
	}

	let record = read_record(&options.build_record)?;
	let witness = witness_from_build_record(&program_id, &record)?;
	let signers = resolve_signers(options)?;
	let (authority_addr, payer_addr) = signers.addresses();

	if options.backend == AnchorBackend::OtterVerify && payer_addr != authority_addr {
		return Err(AnchorError::SeparatePayerUnsupported);
	}

	let canonical = options.backend == AnchorBackend::Pmp && !options.non_canonical;
	let pda = match options.backend {
		AnchorBackend::Pmp => {
			derive_pmp_pda(
				&program_id,
				if canonical {
					None
				} else {
					Some(&authority_addr)
				},
			)
			.0
		}
		AnchorBackend::OtterVerify => derive_otter_verify_pda(&program_id, &authority_addr).0,
	};

	Ok(NativeRecordPlan {
		program_id,
		cluster: options.cluster.clone(),
		backend: options.backend,
		canonical,
		pda,
		witness,
		signers,
		priority_fee: options.priority_fee,
		export_encoding: options.export_encoding,
		confirmed: options.confirmed || is_export,
	})
}

/// Execute a previously validated [`NativeRecordPlan`].
///
/// # Errors
///
/// Returns [`AnchorError`] if confirmation was not recorded, if the local and
/// deployed executable hashes differ (`exit_code() == 2`), or if RPC/tx
/// execution fails.
pub fn execute_native_record(plan: &NativeRecordPlan) -> Result<NativeRecordOutcome, AnchorError> {
	execute_native_record_with_config(
		plan,
		DEFAULT_RPC_TIMEOUT,
		DEFAULT_CONFIRM_ATTEMPTS,
		DEFAULT_CONFIRM_POLL_INTERVAL,
	)
}

/// Anchor a verified build record on-chain (or export an unsigned transaction
/// for multisig/Squads execution) natively over JSON-RPC.
///
/// # Errors
///
/// Returns [`AnchorError`] on invalid inputs, unconfirmed/unacknowledged
/// submissions, local-vs-deployed hash mismatches (`exit_code() == 2`), or
/// RPC/transaction failures.
pub fn record_program_native(
	options: &NativeRecordOptions,
) -> Result<NativeRecordOutcome, AnchorError> {
	record_program_native_with_config(
		options,
		DEFAULT_RPC_TIMEOUT,
		DEFAULT_CONFIRM_ATTEMPTS,
		DEFAULT_CONFIRM_POLL_INTERVAL,
	)
}

pub(crate) fn record_program_native_with_config(
	options: &NativeRecordOptions,
	timeout: Duration,
	confirm_attempts: usize,
	confirm_interval: Duration,
) -> Result<NativeRecordOutcome, AnchorError> {
	let plan = prepare_native_record(options)?;
	execute_native_record_with_config(&plan, timeout, confirm_attempts, confirm_interval)
}

pub(crate) fn execute_native_record_with_config(
	plan: &NativeRecordPlan,
	timeout: Duration,
	confirm_attempts: usize,
	confirm_interval: Duration,
) -> Result<NativeRecordOutcome, AnchorError> {
	if !plan.confirmed {
		return Err(AnchorError::Verify(VerifyError::ConfirmationRequired));
	}

	let program_id = plan.program_id;
	let (authority_addr, payer_addr) = plan.signers.addresses();

	let client = JsonRpc::new(plan.cluster.rpc(), timeout, plan.cluster.is_loopback());
	let deployed = fetch_deployed_program(&client, &program_id, false).map_err(|error| {
		AnchorError::Rpc {
			method: "getAccountInfo",
			detail: error.to_string(),
		}
	})?;

	if plan.witness.executable_sha256 != deployed.executable_hash {
		return Err(AnchorError::HashMismatch {
			local: plan.witness.executable_sha256.clone(),
			deployed: deployed.executable_hash,
		});
	}

	let mut instructions: Vec<CompiledInstruction> = Vec::new();
	if plan.priority_fee > 0 {
		instructions.push(build_compute_budget_price_ix(plan.priority_fee));
	}

	let pda = plan.pda;
	let action = match plan.backend {
		AnchorBackend::Pmp => {
			let program_data = if plan.canonical {
				let pd = deployed
					.programdata_address
					.ok_or(AnchorError::CanonicalRequiresProgramData)?;
				Some(pd)
			} else {
				None
			};
			let existing = fetch_optional_account(&client, &pda)?;
			let is_update = match existing.as_ref() {
				None => false,
				Some(account) if account.owner == SYSTEM_PROGRAM_ID && account.data.is_empty() => {
					false
				}
				Some(account)
					if account.owner == PMP_PROGRAM_ID
						&& account.data.len() >= PMP_HEADER_BYTES =>
				{
					true
				}
				Some(_) => {
					return Err(AnchorError::InvalidPmpAccount {
						reason: "target Program Metadata PDA has unexpected owner or uninitialized \
						         data",
					});
				}
			};
			let compressed = encode_checked_pmp_witness(&plan.witness)?;
			let required_space = PMP_HEADER_BYTES + compressed.len();
			let required_lamports = fetch_min_rent(&client, required_space)?;
			let existing_lamports = existing.as_ref().map_or(0, |acc| acc.lamports);
			let top_up = required_lamports.saturating_sub(existing_lamports);
			if top_up > 0 {
				instructions.push(build_system_transfer_ix(payer_addr, pda, top_up));
			}
			instructions.push(build_pmp_write_ix(
				is_update,
				pda,
				authority_addr,
				program_id,
				program_data,
				&compressed,
			));
			if is_update { "update" } else { "initialize" }
		}
		AnchorBackend::OtterVerify => {
			let existing = fetch_optional_account(&client, &pda)?;
			let is_update = match existing.as_ref() {
				None => false,
				Some(account) if account.owner == SYSTEM_PROGRAM_ID && account.data.is_empty() => {
					false
				}
				Some(account)
					if account.owner == OTTER_VERIFY_PROGRAM_ID && !account.data.is_empty() =>
				{
					true
				}
				Some(_) => {
					return Err(AnchorError::InvalidOtterAccount {
						reason: "target otter-verify PDA has unexpected owner or uninitialized data",
					});
				}
			};
			let deploy_slot = deployed.deployed_slot.unwrap_or(0);
			instructions.push(build_otter_verify_ix(
				is_update,
				pda,
				authority_addr,
				program_id,
				&plan.witness,
				deploy_slot,
			));
			if is_update { "update" } else { "initialize" }
		}
	};

	let blockhash = fetch_latest_blockhash(&client)?;
	let (message, required_signers) =
		compile_legacy_message(&payer_addr, blockhash, &instructions)?;

	match &plan.signers {
		ResolvedSigners::Export { output, .. } => {
			let wire = unsigned_legacy_transaction(&message, required_signers.len())?;
			let encoded = encode_wire_transaction(&wire, plan.export_encoding);
			write_export(output, encoded.as_bytes())?;
			Ok(NativeRecordOutcome {
				backend: plan.backend.as_str().to_owned(),
				canonical: plan.canonical,
				action: format!("export-{action}"),
				cluster: plan.cluster.display_name().to_owned(),
				program_id: program_id.to_string(),
				pda_address: pda.to_string(),
				authority: authority_addr.to_string(),
				payer: payer_addr.to_string(),
				executable_hash: plan.witness.executable_sha256.clone(),
				deployed_slot: deployed.deployed_slot,
				signature: None,
				exported_path: Some(output.display().to_string()),
			})
		}
		ResolvedSigners::Sign { keys, .. } => {
			let (authority_key, payer_key) = &**keys;
			let mut signer_refs: Vec<(Address, &SigningKey)> = vec![(payer_addr, payer_key)];
			if authority_addr != payer_addr {
				signer_refs.push((authority_addr, authority_key));
			}
			let wire = sign_legacy_transaction(&message, &required_signers, &signer_refs)?;
			let signature =
				send_and_confirm_transaction(&client, &wire, confirm_attempts, confirm_interval)?;

			Ok(NativeRecordOutcome {
				backend: plan.backend.as_str().to_owned(),
				canonical: plan.canonical,
				action: action.to_owned(),
				cluster: plan.cluster.display_name().to_owned(),
				program_id: program_id.to_string(),
				pda_address: pda.to_string(),
				authority: authority_addr.to_string(),
				payer: payer_addr.to_string(),
				executable_hash: plan.witness.executable_sha256.clone(),
				deployed_slot: deployed.deployed_slot,
				signature: Some(signature),
				exported_path: None,
			})
		}
	}
}

/// Resolve and validate the remote verifier HTTP base URL for a cluster.
///
/// # Errors
///
/// Returns [`AnchorError::InvalidRemoteUrl`] if an explicit override URL is not
/// a credential-free HTTPS or loopback HTTP origin, or if no default remote
/// verifier exists for the selected cluster.
pub fn resolve_remote_verifier_url(
	cluster: &Cluster,
	override_url: Option<&str>,
) -> Result<String, AnchorError> {
	if let Some(raw) = override_url {
		if !raw.contains("://") {
			return Err(AnchorError::InvalidRemoteUrl {
				reason: "expected an explicit https:// or loopback http:// origin, not a cluster \
				         alias",
			});
		}
		let parsed = raw.parse::<Cluster>().map_err(|_| {
			AnchorError::InvalidRemoteUrl {
				reason: "expected a credential-free HTTPS or loopback HTTP origin without path, \
				         query, or fragment",
			}
		})?;
		return Ok(parsed.rpc().trim_end_matches('/').to_owned());
	}

	let base = match cluster.display_name() {
		"mainnet" => MAINNET_REMOTE_VERIFIER_URL,
		"devnet" => DEVNET_REMOTE_VERIFIER_URL,
		_ => {
			return Err(AnchorError::InvalidRemoteUrl {
				reason: "no default remote verifier exists for this cluster; pass `--remote-url`",
			});
		}
	};
	Ok(base.to_owned())
}

/// Submit an existing on-chain verification PDA to a remote verification API
/// (`POST /verify-with-signer`) natively over HTTP.
///
/// # Errors
///
/// Returns [`AnchorError`] for invalid addresses, unsafe URLs, or HTTP failures.
pub fn submit_remote_verification(
	cluster: &Cluster,
	remote_url: Option<&str>,
	program_id: &str,
	uploader: &str,
) -> Result<RemoteVerifySubmitResponse, AnchorError> {
	let program_id = parse_solana_address(program_id)?;
	let uploader = parse_solana_address(uploader)?;
	let base = resolve_remote_verifier_url(cluster, remote_url)?;
	let url = format!("{base}/verify-with-signer");
	let agent = build_http_agent(&base, DEFAULT_RPC_TIMEOUT);
	let payload = json!({
		"program_id": program_id.to_string(),
		"signer": uploader.to_string(),
	});
	let mut response = agent
		.post(&url)
		.header("content-type", "application/json")
		.send_json(&payload)
		.map_err(|error| {
			AnchorError::RemoteHttp {
				url: url.clone(),
				detail: error.to_string(),
			}
		})?;
	let status_code = response.status().as_u16();
	let text = read_bounded_http_body(&mut response, &url)?;
	let body: Value = serde_json::from_str(&text).unwrap_or(Value::String(text));

	if !(200..300).contains(&status_code) {
		return Err(AnchorError::RemoteHttp {
			url,
			detail: format!("HTTP {status_code}: {body}"),
		});
	}

	Ok(RemoteVerifySubmitResponse {
		remote_url: base,
		program_id: program_id.to_string(),
		uploader: uploader.to_string(),
		status_code,
		body,
	})
}

/// Query a remote verification API (`GET /status/{program_id}`) natively over HTTP.
///
/// # Errors
///
/// Returns [`AnchorError`] for invalid addresses, unsafe URLs, or HTTP failures.
pub fn fetch_remote_verification_status(
	cluster: &Cluster,
	remote_url: Option<&str>,
	program_id: &str,
) -> Result<RemoteVerifyStatusResponse, AnchorError> {
	let program_id = parse_solana_address(program_id)?;
	let base = resolve_remote_verifier_url(cluster, remote_url)?;
	let url = format!("{base}/status/{program_id}");
	let agent = build_http_agent(&base, DEFAULT_RPC_TIMEOUT);
	let mut response = agent.get(&url).call().map_err(|error| {
		AnchorError::RemoteHttp {
			url: url.clone(),
			detail: error.to_string(),
		}
	})?;
	let status_code = response.status().as_u16();
	let text = read_bounded_http_body(&mut response, &url)?;
	let raw: Value = serde_json::from_str(&text).map_err(|error| {
		AnchorError::RemoteHttp {
			url: url.clone(),
			detail: format!("invalid JSON response: {error}"),
		}
	})?;

	if !(200..300).contains(&status_code) {
		return Err(AnchorError::RemoteHttp {
			url,
			detail: format!("HTTP {status_code}: {raw}"),
		});
	}

	let is_verified = raw
		.get("is_verified")
		.and_then(Value::as_bool)
		.ok_or_else(|| {
			AnchorError::RemoteHttp {
				url,
				detail: "missing or non-boolean `is_verified` field in status response".to_owned(),
			}
		})?;

	Ok(RemoteVerifyStatusResponse {
		remote_url: base,
		program_id: program_id.to_string(),
		is_verified,
		message: raw
			.get("message")
			.and_then(Value::as_str)
			.map(str::to_owned),
		on_chain_hash: raw
			.get("on_chain_hash")
			.and_then(Value::as_str)
			.map(str::to_owned),
		executable_hash: raw
			.get("executable_hash")
			.and_then(Value::as_str)
			.map(str::to_owned),
		last_verified_at: raw
			.get("last_verified_at")
			.and_then(Value::as_str)
			.map(str::to_owned),
		repo_url: raw
			.get("repo_url")
			.and_then(Value::as_str)
			.map(str::to_owned),
		raw,
	})
}

/// Render a human-readable summary of [`NativeRecordOutcome`].
#[must_use]
pub fn render_native_record_text(outcome: &NativeRecordOutcome) -> String {
	use std::fmt::Write as _;

	let mut out = String::new();
	if let Some(path) = outcome.exported_path.as_deref() {
		let _ = writeln!(out, "Exported verification transaction to {path}");
	} else {
		let _ = writeln!(
			out,
			"Anchored on-chain verification record ({})",
			outcome.action
		);
	}
	let _ = writeln!(out, "  Backend     {}", outcome.backend);
	let _ = writeln!(
		out,
		"  Canonical   {}",
		if outcome.canonical { "yes" } else { "no" }
	);
	let _ = writeln!(out, "  Cluster     {}", outcome.cluster);
	let _ = writeln!(out, "  Program     {}", outcome.program_id);
	let _ = writeln!(out, "  PDA         {}", outcome.pda_address);
	let _ = writeln!(out, "  Authority   {}", outcome.authority);
	let _ = writeln!(out, "  Payer       {}", outcome.payer);
	let _ = writeln!(out, "  Hash        {}", outcome.executable_hash);
	if let Some(sig) = outcome.signature.as_deref() {
		let _ = writeln!(out, "  Signature   {sig}");
	}
	out
}

/// Render a human-readable summary of [`RemoteVerifySubmitResponse`].
#[must_use]
pub fn render_remote_submit_text(resp: &RemoteVerifySubmitResponse) -> String {
	use std::fmt::Write as _;

	let mut out = String::new();
	let status_label = resp
		.body
		.get("status")
		.and_then(Value::as_str)
		.unwrap_or("response");
	let _ = writeln!(out, "Remote verification job ({status_label})");
	let _ = writeln!(out, "  Verifier    {}", resp.remote_url);
	let _ = writeln!(out, "  Program     {}", resp.program_id);
	let _ = writeln!(out, "  Uploader    {}", resp.uploader);
	let _ = writeln!(out, "  HTTP        {}", resp.status_code);
	let _ = writeln!(out, "  Response    {}", resp.body);
	out
}

/// Render a human-readable summary of [`RemoteVerifyStatusResponse`].
#[must_use]
pub fn render_remote_status_text(resp: &RemoteVerifyStatusResponse) -> String {
	use std::fmt::Write as _;

	let mut out = String::new();
	let status_label = if resp.is_verified {
		"VERIFIED"
	} else {
		"NOT VERIFIED"
	};
	let _ = writeln!(out, "Remote verification status: {status_label}");
	let _ = writeln!(out, "  Verifier    {}", resp.remote_url);
	let _ = writeln!(out, "  Program     {}", resp.program_id);
	if let Some(msg) = resp.message.as_deref() {
		let _ = writeln!(out, "  Message     {msg}");
	}
	if let Some(hash) = resp.on_chain_hash.as_deref() {
		let _ = writeln!(out, "  On-chain    {hash}");
	}
	if let Some(hash) = resp.executable_hash.as_deref() {
		let _ = writeln!(out, "  Executable  {hash}");
	}
	if let Some(at) = resp.last_verified_at.as_deref() {
		let _ = writeln!(out, "  Verified at {at}");
	}
	if let Some(repo) = resp.repo_url.as_deref() {
		let _ = writeln!(out, "  Repository  {repo}");
	}
	out
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

fn pmp_program_id() -> Address {
	Address::from_str_const(PMP_PROGRAM_ID)
}

fn otter_verify_program_id() -> Address {
	Address::from_str_const(OTTER_VERIFY_PROGRAM_ID)
}

fn parse_solana_address(value: &str) -> Result<Address, AnchorError> {
	Address::from_str(value).map_err(|_| {
		AnchorError::InvalidAddress {
			value: value.to_owned(),
		}
	})
}

fn anchor_discriminator(namespace: &str, name: &str) -> [u8; 8] {
	let mut hasher = Sha256::new();
	hasher.update(namespace.as_bytes());
	hasher.update(b":");
	hasher.update(name.as_bytes());
	let digest = hasher.finalize();
	let mut out = [0_u8; 8];
	out.copy_from_slice(&digest[..8]);
	out
}

fn encode_borsh_string(value: &str, out: &mut Vec<u8>) {
	out.extend_from_slice(&(value.len() as u32).to_le_bytes());
	out.extend_from_slice(value.as_bytes());
}

fn read_borsh_address(data: &[u8], offset: &mut usize) -> Result<Address, AnchorError> {
	let slice = data.get(*offset..).and_then(|rest| rest.get(..32)).ok_or(
		AnchorError::InvalidOtterAccount {
			reason: "truncated address field",
		},
	)?;
	let mut bytes = [0_u8; 32];
	bytes.copy_from_slice(slice);
	*offset = offset.saturating_add(32);
	Ok(Address::new_from_array(bytes))
}

fn read_borsh_u32(data: &[u8], offset: &mut usize) -> Result<u32, AnchorError> {
	let slice = data.get(*offset..).and_then(|rest| rest.get(..4)).ok_or(
		AnchorError::InvalidOtterAccount {
			reason: "truncated u32 field",
		},
	)?;
	*offset = offset.saturating_add(4);
	Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_borsh_u64(data: &[u8], offset: &mut usize) -> Result<u64, AnchorError> {
	let slice = data.get(*offset..).and_then(|rest| rest.get(..8)).ok_or(
		AnchorError::InvalidOtterAccount {
			reason: "truncated u64 field",
		},
	)?;
	*offset = offset.saturating_add(8);
	Ok(u64::from_le_bytes([
		slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
	]))
}

fn read_borsh_string(data: &[u8], offset: &mut usize) -> Result<String, AnchorError> {
	let len = read_borsh_u32(data, offset)? as usize;
	let slice = data.get(*offset..).and_then(|rest| rest.get(..len)).ok_or(
		AnchorError::InvalidOtterAccount {
			reason: "truncated string field",
		},
	)?;
	*offset = offset.saturating_add(len);
	std::str::from_utf8(slice).map(str::to_owned).map_err(|_| {
		AnchorError::InvalidOtterAccount {
			reason: "invalid UTF-8 string field",
		}
	})
}

fn otter_cli_args_from_witness(witness: &OnChainVerifyWitness) -> Vec<String> {
	let mut args = vec![
		"--library-name".to_owned(),
		witness.library_name.clone(),
		format!("--cargo-build-sbf-args=--arch {}", witness.sbpf_arch),
	];
	if witness.workspace_path != "." {
		args.push("--mount-path".to_owned());
		args.push(witness.workspace_path.clone());
	}
	if !witness.features.is_empty() || !witness.default_features {
		args.push("--".to_owned());
		if !witness.default_features {
			args.push("--no-default-features".to_owned());
		}
		if !witness.features.is_empty() {
			args.push("--features".to_owned());
			args.push(witness.features.join(","));
		}
	}
	args
}

enum ResolvedSigners {
	Export {
		authority: Address,
		payer: Address,
		output: PathBuf,
	},
	Sign {
		authority: Address,
		payer: Address,
		keys: Box<(SigningKey, SigningKey)>,
	},
}

impl ResolvedSigners {
	const fn addresses(&self) -> (Address, Address) {
		match self {
			Self::Export {
				authority, payer, ..
			}
			| Self::Sign {
				authority, payer, ..
			} => (*authority, *payer),
		}
	}
}

fn resolve_signers(options: &NativeRecordOptions) -> Result<ResolvedSigners, AnchorError> {
	if let Some(export_auth) = options.export_authority.as_deref() {
		let output = options
			.export_output
			.clone()
			.ok_or(AnchorError::Verify(VerifyError::MissingExportOutput))?;
		let authority = if export_auth.is_empty() {
			let auth_path = options
				.authority
				.as_deref()
				.ok_or(AnchorError::Verify(VerifyError::MissingAuthority))?;
			read_signing_keypair(auth_path)?.0
		} else {
			if options.authority.is_some() {
				return Err(AnchorError::Verify(VerifyError::ConflictingAuthority));
			}
			parse_solana_address(export_auth)?
		};
		let payer = match options.payer.as_deref() {
			Some(payer_path) => read_signing_keypair(payer_path)?.0,
			None => authority,
		};
		return Ok(ResolvedSigners::Export {
			authority,
			payer,
			output,
		});
	}

	let auth_path = options
		.authority
		.as_deref()
		.ok_or(AnchorError::Verify(VerifyError::MissingAuthority))?;
	let (authority, authority_key) = read_signing_keypair(auth_path)?;
	let (payer, payer_key) = match options.payer.as_deref() {
		Some(payer_path) => read_signing_keypair(payer_path)?,
		None => (authority, authority_key.clone()),
	};

	Ok(ResolvedSigners::Sign {
		authority,
		payer,
		keys: Box::new((authority_key, payer_key)),
	})
}

pub(crate) fn fetch_optional_account(
	client: &JsonRpc,
	address: &Address,
) -> Result<Option<crate::rehearse::report::AccountImage>, AnchorError> {
	let result = client
		.call(
			"getAccountInfo",
			&json!([address.to_string(), { "encoding": "base64", "commitment": "confirmed" }]),
		)
		.map_err(|error| {
			AnchorError::Rpc {
				method: "getAccountInfo",
				detail: error.to_string(),
			}
		})?;
	parse_account_info(&result).map_err(|error| {
		AnchorError::Rpc {
			method: "getAccountInfo",
			detail: error.to_string(),
		}
	})
}

pub(crate) fn fetch_min_rent(client: &JsonRpc, data_len: usize) -> Result<u64, AnchorError> {
	let result = client
		.call("getMinimumBalanceForRentExemption", &json!([data_len]))
		.map_err(|error| {
			AnchorError::Rpc {
				method: "getMinimumBalanceForRentExemption",
				detail: error.to_string(),
			}
		})?;
	result.as_u64().ok_or_else(|| {
		AnchorError::Rpc {
			method: "getMinimumBalanceForRentExemption",
			detail: "RPC response is not a lamport integer".to_owned(),
		}
	})
}

pub(crate) fn fetch_latest_blockhash(client: &JsonRpc) -> Result<[u8; 32], AnchorError> {
	let result = client
		.call(
			"getLatestBlockhash",
			&json!([{ "commitment": "confirmed" }]),
		)
		.map_err(|error| {
			AnchorError::Rpc {
				method: "getLatestBlockhash",
				detail: error.to_string(),
			}
		})?;
	let hash_str = result["value"]["blockhash"].as_str().ok_or_else(|| {
		AnchorError::Rpc {
			method: "getLatestBlockhash",
			detail: "missing value.blockhash string".to_owned(),
		}
	})?;
	let decoded = bs58::decode(hash_str).into_vec().map_err(|error| {
		AnchorError::Rpc {
			method: "getLatestBlockhash",
			detail: format!("invalid base58 blockhash: {error}"),
		}
	})?;
	decoded.try_into().map_err(|_| {
		AnchorError::Rpc {
			method: "getLatestBlockhash",
			detail: "decoded blockhash is not 32 bytes".to_owned(),
		}
	})
}

pub(crate) fn send_and_confirm_transaction(
	client: &JsonRpc,
	wire: &[u8],
	max_attempts: usize,
	poll_interval: Duration,
) -> Result<String, AnchorError> {
	let encoded = base64::engine::general_purpose::STANDARD.encode(wire);
	let result = client
		.call(
			"sendTransaction",
			&json!([encoded, { "encoding": "base64", "preflightCommitment": "confirmed" }]),
		)
		.map_err(|error| {
			AnchorError::Rpc {
				method: "sendTransaction",
				detail: error.to_string(),
			}
		})?;
	let signature = result
		.as_str()
		.ok_or_else(|| {
			AnchorError::Rpc {
				method: "sendTransaction",
				detail: "missing transaction signature string".to_owned(),
			}
		})?
		.to_owned();

	let mut last_poll_error: Option<String> = None;
	for _ in 0..max_attempts {
		match client.call(
			"getSignatureStatuses",
			&json!([[&signature], { "searchTransactionHistory": true }]),
		) {
			Ok(statuses) => {
				last_poll_error = None;
				let entry = &statuses["value"][0];
				if !entry.is_null() {
					if let Some(err) = entry.get("err").filter(|v| !v.is_null()) {
						return Err(AnchorError::TransactionFailed {
							signature,
							detail: err.to_string(),
						});
					}
					let status = entry.get("confirmationStatus").and_then(Value::as_str);
					if matches!(status, Some("confirmed" | "finalized")) {
						return Ok(signature);
					}
				}
			}
			Err(error) => {
				last_poll_error = Some(error.to_string());
			}
		}
		std::thread::sleep(poll_interval);
	}

	if let Some(detail) = last_poll_error {
		return Err(AnchorError::ConfirmationUnknown { signature, detail });
	}

	Err(AnchorError::ConfirmationTimeout { signature })
}

fn build_http_agent(base_url: &str, timeout: Duration) -> ureq::Agent {
	let loopback = base_url
		.parse::<Cluster>()
		.is_ok_and(|cluster| cluster.is_loopback());
	let mut config = ureq::Agent::config_builder()
		.timeout_global(Some(timeout))
		.max_redirects(0)
		.http_status_as_error(false);
	if loopback {
		config = config.proxy(None);
	}
	config.build().new_agent()
}

fn read_bounded_http_body(
	response: &mut ureq::http::Response<ureq::Body>,
	url: &str,
) -> Result<String, AnchorError> {
	response
		.body_mut()
		.with_config()
		.limit(MAX_REMOTE_HTTP_BYTES)
		.read_to_string()
		.map_err(|error| {
			AnchorError::RemoteHttp {
				url: url.to_owned(),
				detail: error.to_string(),
			}
		})
}

#[cfg(test)]
mod tests {
	use std::fs;
	use std::io::BufRead as _;
	use std::io::BufReader;
	use std::net::TcpListener;
	use std::thread;

	use super::*;
	use crate::solana_loader::BPF_LOADER_UPGRADEABLE;
	use crate::solana_loader::executable_hash_bytes;

	fn sample_witness(program_id: &Address, hash: &str) -> OnChainVerifyWitness {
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
			platform_tools_sha256: Some("c".repeat(64)),
			sbpf_arch: "v3".to_owned(),
			builder_image: Some("ghcr.io/pina-rs/sbf-builder:v1.58-cbf4.6.0".to_owned()),
			library_name: "demo_prog".to_owned(),
			workspace_path: ".".to_owned(),
			program_path: "programs/demo".to_owned(),
			features: vec!["bpf-entrypoint".to_owned()],
			default_features: true,
			compact: false,
		}
	}

	fn make_pmp_account_bytes(
		program: &Address,
		authority: Option<&Address>,
		canonical: bool,
		mutable: bool,
		compression: u8,
		payload: &[u8],
	) -> Vec<u8> {
		let mut out = vec![0_u8; PMP_HEADER_BYTES + payload.len()];
		out[0] = PMP_ACCOUNT_DISCRIMINATOR_METADATA;
		out[1..33].copy_from_slice(program.as_ref());
		if let Some(auth) = authority {
			out[33..65].copy_from_slice(auth.as_ref());
		}
		out[65] = u8::from(mutable);
		out[66] = u8::from(canonical);
		out[67..83].copy_from_slice(&PINA_VERIFY_SEED);
		out[83] = PMP_ENCODING_UTF8;
		out[84] = compression;
		out[85] = PMP_FORMAT_JSON;
		out[86] = PMP_DATA_SOURCE_DIRECT;
		out[87..91].copy_from_slice(&(payload.len() as u32).to_le_bytes());
		out[PMP_HEADER_BYTES..].copy_from_slice(payload);
		out
	}

	fn make_valid_sbf_elf() -> Vec<u8> {
		let mut elf = vec![0_u8; 96];
		elf[0..4].copy_from_slice(b"\x7fELF");
		elf[4] = 2; // 64-bit
		elf[5] = 1; // little-endian
		elf[18..20].copy_from_slice(&263_u16.to_le_bytes()); // EM_SBF
		elf[48..52].copy_from_slice(&3_u32.to_le_bytes()); // SBPF v3
		elf[64] = 0x95; // non-zero payload
		elf
	}

	fn write_keypair_file(dir: &std::path::Path, name: &str, seed: u8) -> (PathBuf, Address) {
		let path = dir.join(name);
		let sk = SigningKey::from_bytes(&[seed; 32]);
		let pk = sk.verifying_key().to_bytes();
		let mut bytes = Vec::with_capacity(64);
		bytes.extend_from_slice(&sk.to_bytes());
		bytes.extend_from_slice(&pk);
		fs::write(&path, serde_json::to_vec(&bytes).unwrap()).unwrap();
		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt as _;
			fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
		}
		(path, Address::new_from_array(pk))
	}

	fn spawn_mock_http_server(
		responses: Vec<(u16, String)>,
	) -> (String, thread::JoinHandle<Vec<(String, String)>>) {
		let listener = TcpListener::bind("127.0.0.1:0").unwrap();
		listener.set_nonblocking(true).unwrap();
		let addr = listener.local_addr().unwrap();
		let handle = thread::spawn(move || {
			let mut requests = Vec::new();
			for (status, body) in responses {
				let deadline = std::time::Instant::now() + Duration::from_secs(3);
				let mut stream = loop {
					match listener.accept() {
						Ok((stream, _)) => {
							stream.set_nonblocking(false).unwrap();
							break stream;
						}
						Err(err) => {
							assert_eq!(err.kind(), std::io::ErrorKind::WouldBlock);
							assert!(
								std::time::Instant::now() < deadline,
								"mock HTTP server timed out waiting for expected request"
							);
							thread::sleep(Duration::from_millis(5));
						}
					}
				};
				let mut reader = BufReader::new(stream.try_clone().unwrap());
				let mut req_line = String::new();
				reader.read_line(&mut req_line).unwrap();
				let mut content_len = 0_usize;
				loop {
					let mut line = String::new();
					reader.read_line(&mut line).unwrap();
					if line == "\r\n" || line.is_empty() {
						break;
					}
					if let Some(rest) = line.to_ascii_lowercase().strip_prefix("content-length:") {
						content_len = rest.trim().parse().unwrap_or(0);
					}
				}
				let mut req_body = vec![0_u8; content_len];
				if content_len > 0 {
					reader.read_exact(&mut req_body).unwrap();
				}
				requests.push((
					req_line.trim().to_owned(),
					String::from_utf8_lossy(&req_body).into_owned(),
				));
				let reason = if status < 300 { "OK" } else { "Bad Request" };
				let reply = format!(
					"HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
					body.len()
				);
				stream.write_all(reply.as_bytes()).unwrap();
				stream.flush().unwrap();
			}
			requests
		});
		(format!("http://127.0.0.1:{}", addr.port()), handle)
	}

	#[test]
	fn pda_derivation_compact_u16_and_legacy_tx_compiler_work_end_to_end() {
		assert_eq!(AnchorBackend::from_str("pmp").unwrap(), AnchorBackend::Pmp);
		assert_eq!(
			AnchorBackend::from_str("otter-verify").unwrap(),
			AnchorBackend::OtterVerify
		);
		assert_eq!(AnchorBackend::Pmp.to_string(), "pmp");
		assert_eq!(AnchorBackend::OtterVerify.to_string(), "otter-verify");
		assert!(matches!(
			AnchorBackend::from_str("unknown"),
			Err(AnchorError::UnsupportedBackend { .. })
		));
		assert_eq!(
			AnchorError::HashMismatch {
				local: "a".to_owned(),
				deployed: "b".to_owned(),
			}
			.exit_code(),
			2
		);
		assert_eq!(AnchorError::SeparatePayerUnsupported.exit_code(), 1);
		assert_eq!(pmp_program_id().to_string(), PMP_PROGRAM_ID);
		assert_eq!(
			otter_verify_program_id().to_string(),
			OTTER_VERIFY_PROGRAM_ID
		);
		assert_eq!(
			anchor_discriminator("global", "initialize"),
			[175, 175, 109, 31, 13, 152, 155, 237]
		);

		let prog = Address::new_from_array([1_u8; 32]);
		let auth = Address::new_from_array([2_u8; 32]);
		let (canon_pda, _) = derive_pmp_pda(&prog, None);
		let (witness_pda, _) = derive_pmp_pda(&prog, Some(&auth));
		let (otter_pda, otter_bump) = derive_otter_verify_pda(&prog, &auth);
		let expected_otter = Address::find_program_address(
			&[b"otter_verify", auth.as_ref(), prog.as_ref()],
			&Address::from_str(OTTER_VERIFY_PROGRAM_ID).unwrap(),
		);
		assert_eq!((otter_pda, otter_bump), expected_otter);
		assert_ne!(canon_pda, witness_pda);
		assert_ne!(canon_pda, otter_pda);

		// compact-u16 1-byte, 2-byte, 3-byte, and overflow encodings.
		let cases: &[(usize, &[u8])] = &[
			(0, &[0x00]),
			(127, &[0x7f]),
			(128, &[0x80, 0x01]),
			(300, &[0xac, 0x02]),
			(16_383, &[0xff, 0x7f]),
			(16_384, &[0x80, 0x80, 0x01]),
			(40_000, &[0xc0, 0xb8, 0x02]),
			(65_535, &[0xff, 0xff, 0x03]),
		];
		let mut buf = Vec::new();
		for &(value, expected) in cases {
			buf.clear();
			encode_compact_u16(value, &mut buf).unwrap();
			assert_eq!(buf.as_slice(), expected, "compact-u16 for {value}");
		}
		assert!(matches!(
			encode_compact_u16(usize::from(u16::MAX) + 1, &mut buf),
			Err(AnchorError::InvalidTransaction { .. })
		));

		// Empty instructions -> InvalidTransaction.
		assert!(matches!(
			compile_legacy_message(&auth, [9_u8; 32], &[]),
			Err(AnchorError::InvalidTransaction { .. })
		));

		// Multi-signer legacy message + Ed25519 sign + unsigned export + wire validation.
		let payer_sk = SigningKey::from_bytes(&[11_u8; 32]);
		let payer_pk = Address::new_from_array(payer_sk.verifying_key().to_bytes());
		let auth_sk = SigningKey::from_bytes(&[22_u8; 32]);
		let auth_pk = Address::new_from_array(auth_sk.verifying_key().to_bytes());

		// Duplicate account appearing readonly non-signer in ix 0 and writable signer in ix 1
		// must upgrade to writable signer (OR merge, never AND).
		let merge_ixs = vec![
			CompiledInstruction {
				program_id: prog,
				accounts: vec![AccountMeta {
					pubkey: auth_pk,
					is_signer: false,
					is_writable: false,
				}],
				data: vec![1],
			},
			CompiledInstruction {
				program_id: prog,
				accounts: vec![AccountMeta {
					pubkey: auth_pk,
					is_signer: true,
					is_writable: true,
				}],
				data: vec![2],
			},
		];
		let (merge_msg, merge_signers) =
			compile_legacy_message(&payer_pk, [7_u8; 32], &merge_ixs).unwrap();
		assert_eq!(merge_signers, vec![payer_pk, auth_pk]);
		assert_eq!(merge_msg[0], 2); // 2 required signatures
		assert_eq!(merge_msg[1], 0); // both signers are writable!

		let witness = sample_witness(&prog, &"f".repeat(64));
		let compressed = encode_pmp_witness(&witness);
		let ixs = vec![
			build_compute_budget_price_ix(5_000),
			build_system_transfer_ix(payer_pk, canon_pda, 1_500_000),
			build_pmp_write_ix(
				false,
				canon_pda,
				auth_pk,
				prog,
				Some(Address::new_from_array([3_u8; 32])),
				&compressed,
			),
		];
		let (msg, req_signers) = compile_legacy_message(&payer_pk, [7_u8; 32], &ixs).unwrap();
		assert_eq!(req_signers, vec![payer_pk, auth_pk]);
		assert_eq!(msg[0], 2); // 2 required signatures
		assert_eq!(msg[1], 1); // auth_pk is readonly signed!

		let signed = sign_legacy_transaction(
			&msg,
			&req_signers,
			&[(payer_pk, &payer_sk), (auth_pk, &auth_sk)],
		)
		.unwrap();
		validate_transaction_wire(&signed).unwrap();

		let unsigned = unsigned_legacy_transaction(&msg, req_signers.len()).unwrap();
		validate_transaction_wire(&unsigned).unwrap();

		// Missing signer fails closed.
		assert!(matches!(
			sign_legacy_transaction(&msg, &req_signers, &[(payer_pk, &payer_sk)]),
			Err(AnchorError::InvalidTransaction { .. })
		));
		// Signer count mismatch against message header fails closed.
		assert!(matches!(
			sign_legacy_transaction(&msg, &[payer_pk], &[(payer_pk, &payer_sk)]),
			Err(AnchorError::InvalidTransaction { reason }) if reason.contains("header")
		));
		assert!(matches!(
			unsigned_legacy_transaction(&msg, 1),
			Err(AnchorError::InvalidTransaction { reason }) if reason.contains("header")
		));

		// Exact 255-account legacy message boundary succeeds; 256 fails.
		let make_accounts = |extra: usize| {
			let metas: Vec<AccountMeta> = (0..extra)
				.map(|idx| {
					let mut key = [0_u8; 32];
					key[0] = (idx & 0xff) as u8;
					key[1] = ((idx >> 8) & 0xff) as u8;
					key[2] = 9;
					AccountMeta {
						pubkey: Address::new_from_array(key),
						is_signer: false,
						is_writable: false,
					}
				})
				.collect();
			vec![CompiledInstruction {
				program_id: Address::new_from_array([77_u8; 32]),
				accounts: metas,
				data: vec![1],
			}]
		};
		// payer + program_id + 253 unique metas = 255 accounts (exact cap).
		assert!(compile_legacy_message(&payer_pk, [7_u8; 32], &make_accounts(253)).is_ok());
		// payer + program_id + 254 unique metas = 256 accounts (exceeds cap).
		assert!(matches!(
			compile_legacy_message(&payer_pk, [7_u8; 32], &make_accounts(254)),
			Err(AnchorError::InvalidTransaction { .. })
		));

		// Exact 1,232-byte valid wire succeeds; 1,233 bytes fails with TransactionTooLarge.
		let pad_ix = |data_len: usize| {
			vec![CompiledInstruction {
				program_id: Address::new_from_array([88_u8; 32]),
				accounts: Vec::new(),
				data: vec![0xaa; data_len],
			}]
		};
		let (base_msg, base_signers) =
			compile_legacy_message(&payer_pk, [7_u8; 32], &pad_ix(128)).unwrap();
		let base_wire = unsigned_legacy_transaction(&base_msg, base_signers.len()).unwrap();
		let exact_len = 128 + (MAX_SOLANA_TX_BYTES - base_wire.len());
		let (exact_msg, exact_signers) =
			compile_legacy_message(&payer_pk, [7_u8; 32], &pad_ix(exact_len)).unwrap();
		let exact_wire = unsigned_legacy_transaction(&exact_msg, exact_signers.len()).unwrap();
		assert_eq!(exact_wire.len(), MAX_SOLANA_TX_BYTES);
		assert!(matches!(
			finalize_wire_transaction(vec![0_u8; MAX_SOLANA_TX_BYTES + 1]),
			Err(AnchorError::TransactionTooLarge { .. })
		));
		// Invalid wire under 1,232 bytes fails with InvalidTransaction.
		assert!(matches!(
			finalize_wire_transaction(vec![0_u8; 10]),
			Err(AnchorError::InvalidTransaction { .. })
		));
	}

	#[test]
	fn pmp_and_otter_verify_codecs_roundtrip_and_reject_malformed_accounts() {
		let prog = Address::new_from_array([5_u8; 32]);
		let auth = Address::new_from_array([6_u8; 32]);
		let (pda, _) = derive_pmp_pda(&prog, None);
		let witness = sample_witness(&prog, &"e".repeat(64));
		let compressed = encode_pmp_witness(&witness);

		// Zlib-compressed canonical witness round-trip.
		let acc =
			make_pmp_account_bytes(&prog, None, true, true, PMP_COMPRESSION_ZLIB, &compressed);
		let parsed = parse_pmp_witness_account(pda, &acc).unwrap();
		assert_eq!(parsed.program, prog);
		assert_eq!(parsed.authority, None);
		assert!(parsed.canonical);
		assert!(parsed.mutable);
		assert_eq!(parsed.witness, witness);

		// Uncompressed non-canonical witness round-trip.
		let raw_json = serde_json::to_vec(&witness).unwrap();
		let acc_raw = make_pmp_account_bytes(
			&prog,
			Some(&auth),
			false,
			false,
			PMP_COMPRESSION_NONE,
			&raw_json,
		);
		let parsed_raw = parse_pmp_witness_account(pda, &acc_raw).unwrap();
		assert_eq!(parsed_raw.authority, Some(auth));
		assert!(!parsed_raw.canonical);
		assert!(!parsed_raw.mutable);
		assert_eq!(parsed_raw.witness, witness);

		// Reject witness JSON whose programId is invalid or disagrees with the PMP header.
		let mut bad_prog_witness = witness.clone();
		bad_prog_witness.program_id = "not-a-pubkey".to_owned();
		let bad_prog_acc = make_pmp_account_bytes(
			&prog,
			None,
			true,
			true,
			PMP_COMPRESSION_NONE,
			&serde_json::to_vec(&bad_prog_witness).unwrap(),
		);
		assert!(matches!(
			parse_pmp_witness_account(pda, &bad_prog_acc),
			Err(AnchorError::InvalidPmpAccount { reason }) if reason.contains("programId")
		));

		let mut wrong_prog_witness = witness.clone();
		wrong_prog_witness.program_id = auth.to_string();
		let wrong_prog_acc = make_pmp_account_bytes(
			&prog,
			None,
			true,
			true,
			PMP_COMPRESSION_NONE,
			&serde_json::to_vec(&wrong_prog_witness).unwrap(),
		);
		assert!(matches!(
			parse_pmp_witness_account(pda, &wrong_prog_acc),
			Err(AnchorError::InvalidPmpAccount { reason }) if reason.contains("header")
		));

		// Reject short (95 < 96), exact header with zero payload (96), wrong discriminator,
		// wrong seed, wrong encoding/format/data-source, unsupported compression,
		// zero/overflow length, invalid zlib, oversized decompressed payload, invalid JSON.
		assert!(matches!(
			parse_pmp_witness_account(pda, &[0_u8; PMP_HEADER_BYTES - 1]),
			Err(AnchorError::InvalidPmpAccount { reason }) if reason.contains("96-byte")
		));
		let empty_hdr = make_pmp_account_bytes(&prog, None, true, true, PMP_COMPRESSION_NONE, &[]);
		assert_eq!(empty_hdr.len(), PMP_HEADER_BYTES);
		assert!(matches!(
			parse_pmp_witness_account(pda, &empty_hdr),
			Err(AnchorError::InvalidPmpAccount { reason }) if reason.contains("zero")
		));
		let mut bad = acc.clone();
		bad[0] = 1;
		assert!(matches!(
			parse_pmp_witness_account(pda, &bad),
			Err(AnchorError::InvalidPmpAccount { .. })
		));
		let mut bad = acc.clone();
		bad[67] = b'x';
		assert!(matches!(
			parse_pmp_witness_account(pda, &bad),
			Err(AnchorError::InvalidPmpAccount { .. })
		));
		for offset in [83, 85, 86] {
			let mut bad = acc.clone();
			bad[offset] = 9;
			assert!(matches!(
				parse_pmp_witness_account(pda, &bad),
				Err(AnchorError::InvalidPmpAccount { .. })
			));
		}
		let mut bad = acc.clone();
		bad[84] = 9;
		assert!(matches!(
			parse_pmp_witness_account(pda, &bad),
			Err(AnchorError::InvalidPmpAccount { .. })
		));
		let mut bad = acc.clone();
		bad[87..91].copy_from_slice(&0_u32.to_le_bytes());
		assert!(matches!(
			parse_pmp_witness_account(pda, &bad),
			Err(AnchorError::InvalidPmpAccount { .. })
		));
		let mut bad = acc.clone();
		bad[87..91].copy_from_slice(&999_999_u32.to_le_bytes());
		assert!(matches!(
			parse_pmp_witness_account(pda, &bad),
			Err(AnchorError::InvalidPmpAccount { .. })
		));
		let bad_zlib =
			make_pmp_account_bytes(&prog, None, true, true, PMP_COMPRESSION_ZLIB, b"not-zlib");
		assert!(matches!(
			parse_pmp_witness_account(pda, &bad_zlib),
			Err(AnchorError::WitnessCodec { .. })
		));
		let bad_json =
			make_pmp_account_bytes(&prog, None, true, true, PMP_COMPRESSION_NONE, b"{bad");
		assert!(matches!(
			parse_pmp_witness_account(pda, &bad_json),
			Err(AnchorError::WitnessCodec { .. })
		));
		// Exact 64 KiB decompressed payload succeeds; 64 KiB + 1 fails zip-bomb cap.
		let mut exact_enc = ZlibEncoder::new(Vec::new(), ZlibLevel::fast());
		exact_enc
			.write_all(&vec![b'a'; MAX_WITNESS_DECOMPRESSED_BYTES as usize])
			.unwrap();
		let exact_zlib = exact_enc.finish().unwrap();
		assert_eq!(
			decompress_bounded_zlib(&exact_zlib, MAX_WITNESS_DECOMPRESSED_BYTES)
				.unwrap()
				.len(),
			MAX_WITNESS_DECOMPRESSED_BYTES as usize
		);
		let mut bomb_enc = ZlibEncoder::new(Vec::new(), ZlibLevel::fast());
		bomb_enc
			.write_all(&vec![b' '; (MAX_WITNESS_DECOMPRESSED_BYTES + 1) as usize])
			.unwrap();
		let bomb_bytes = bomb_enc.finish().unwrap();
		let bomb_acc =
			make_pmp_account_bytes(&prog, None, true, true, PMP_COMPRESSION_ZLIB, &bomb_bytes);
		assert!(matches!(
			parse_pmp_witness_account(pda, &bomb_acc),
			Err(AnchorError::InvalidPmpAccount { .. })
		));

		// PMP update (SetData) instruction encoding check.
		let set_data_ix = build_pmp_write_ix(true, pda, auth, prog, None, &compressed);
		assert_eq!(set_data_ix.data[0], PMP_IX_SET_DATA);
		assert_eq!(set_data_ix.accounts.len(), 5);
		assert_eq!(set_data_ix.accounts[2].pubkey, pmp_program_id());
		assert_eq!(set_data_ix.accounts[4].pubkey, pmp_program_id());

		// otter-verify instruction & BuildParams account codec round-trip.
		let mut w2 = witness;
		w2.workspace_path = "ws".to_owned();
		w2.default_features = false;
		let (otter_pda, bump) = derive_otter_verify_pda(&prog, &auth);
		let init_ix = build_otter_verify_ix(false, otter_pda, auth, prog, &w2, 42);
		let upd_ix = build_otter_verify_ix(true, otter_pda, auth, prog, &w2, 42);
		assert_eq!(
			&init_ix.data[..8],
			&anchor_discriminator("global", "initialize")
		);
		assert_eq!(&upd_ix.data[..8], &anchor_discriminator("global", "update"));

		let mut bp_data = Vec::new();
		bp_data.extend_from_slice(&anchor_discriminator("account", "BuildParams"));
		bp_data.extend_from_slice(prog.as_ref());
		bp_data.extend_from_slice(auth.as_ref());
		encode_borsh_string("4.4.2", &mut bp_data);
		encode_borsh_string(&w2.repository, &mut bp_data);
		encode_borsh_string(&w2.revision, &mut bp_data);
		bp_data.extend_from_slice(&2_u32.to_le_bytes());
		encode_borsh_string("--library-name", &mut bp_data);
		encode_borsh_string("demo_prog", &mut bp_data);
		bp_data.extend_from_slice(&42_u64.to_le_bytes());
		bp_data.push(bump);
		let parsed_otter = parse_otter_verify_account(&bp_data).unwrap();
		assert_eq!(parsed_otter.address, prog.to_string());
		assert_eq!(parsed_otter.signer, auth.to_string());
		assert_eq!(parsed_otter.version, "4.4.2");
		assert_eq!(parsed_otter.args, vec!["--library-name", "demo_prog"]);
		assert_eq!(parsed_otter.deploy_slot, 42);
		assert_eq!(parsed_otter.bump, bump);

		// Exact 256-arg otter-verify boundary succeeds; 257 fails.
		let make_otter_with_args = |count: u32| {
			let mut buf = Vec::new();
			buf.extend_from_slice(&anchor_discriminator("account", "BuildParams"));
			buf.extend_from_slice(prog.as_ref());
			buf.extend_from_slice(auth.as_ref());
			encode_borsh_string("4.4.2", &mut buf);
			encode_borsh_string(&w2.repository, &mut buf);
			encode_borsh_string(&w2.revision, &mut buf);
			buf.extend_from_slice(&count.to_le_bytes());
			for _ in 0..count {
				encode_borsh_string("a", &mut buf);
			}
			buf.extend_from_slice(&1_u64.to_le_bytes());
			buf.push(bump);
			buf
		};
		assert_eq!(
			parse_otter_verify_account(&make_otter_with_args(256))
				.unwrap()
				.args
				.len(),
			256
		);
		assert!(matches!(
			parse_otter_verify_account(&make_otter_with_args(257)),
			Err(AnchorError::InvalidOtterAccount { .. })
		));

		// Malformed otter-verify accounts rejected.
		assert!(matches!(
			parse_otter_verify_account(&[0_u8; 10]),
			Err(AnchorError::InvalidOtterAccount { .. })
		));
		let mut trunc = bp_data.clone();
		trunc.pop();
		assert!(matches!(
			parse_otter_verify_account(&trunc),
			Err(AnchorError::InvalidOtterAccount { .. })
		));
		let mut bad_utf8 = Vec::new();
		bad_utf8.extend_from_slice(&anchor_discriminator("account", "BuildParams"));
		bad_utf8.extend_from_slice(prog.as_ref());
		bad_utf8.extend_from_slice(auth.as_ref());
		bad_utf8.extend_from_slice(&2_u32.to_le_bytes());
		bad_utf8.extend_from_slice(&[0xff, 0xfe]);
		assert!(matches!(
			parse_otter_verify_account(&bad_utf8),
			Err(AnchorError::InvalidOtterAccount { .. })
		));
	}

	#[test]
	fn native_record_submits_exports_and_handles_pmp_and_otter_over_mock_rpc() {
		let dir = tempfile::tempdir().unwrap();
		let elf = make_valid_sbf_elf();
		let hash = executable_hash_bytes(&elf);
		let prog_id = Address::new_from_array([10_u8; 32]);
		let programdata_id = Address::new_from_array([20_u8; 32]);
		let (auth_path, auth_addr) = write_keypair_file(dir.path(), "auth.json", 11);
		let (payer_path, payer_addr) = write_keypair_file(dir.path(), "payer.json", 22);

		// Write a valid v2 build record + .so artifact.
		let record_path = dir.path().join(format!("demo_prog-{hash}.json"));
		let artifact_path = record_path.with_extension("so");
		fs::write(&artifact_path, &elf).unwrap();
		let v2_json = serde_json::json!({
			"$schema": crate::verify_schema::BUILD_RECORD_SCHEMA_URI,
			"schemaVersion": "2.0.0",
			"_type": crate::verify_builder::IN_TOTO_STATEMENT_TYPE,
			"subject": [{ "name": "demo_prog.so", "digest": { "sha256": hash } }],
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
			"packageName": "demo_prog",
			"libraryName": "demo_prog",
			"executableHash": hash,
			"build": {
				"mountPath": ".",
				"workspacePath": ".",
				"programPath": ".",
				"libraryName": "demo_prog",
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
			"reproduce": { "requiresPina": false, "steps": ["echo ok"] },
			"diagnostics": []
		});
		fs::write(&record_path, serde_json::to_vec_pretty(&v2_json).unwrap()).unwrap();

		// Build Program + ProgramData account images.
		let mut prog_data_acct = Vec::new();
		prog_data_acct.extend_from_slice(&2_u32.to_le_bytes()); // Program tag
		prog_data_acct.extend_from_slice(programdata_id.as_ref());
		let prog_b64 = base64::engine::general_purpose::STANDARD.encode(&prog_data_acct);

		let mut pd_bytes = Vec::new();
		pd_bytes.extend_from_slice(&3_u32.to_le_bytes()); // ProgramData tag
		pd_bytes.extend_from_slice(&777_u64.to_le_bytes()); // slot
		pd_bytes.push(1); // Some(authority)
		pd_bytes.extend_from_slice(auth_addr.as_ref());
		pd_bytes.extend_from_slice(&elf);
		let pd_b64 = base64::engine::general_purpose::STANDARD.encode(&pd_bytes);

		let prog_rpc = json!({
			"jsonrpc": "2.0", "id": 1,
			"result": { "context": { "slot": 100 }, "value": {
				"lamports": 1, "owner": BPF_LOADER_UPGRADEABLE,
				"executable": true, "rentEpoch": 0, "data": [prog_b64, "base64"]
			}}
		})
		.to_string();
		let pd_rpc = json!({
			"jsonrpc": "2.0", "id": 2,
			"result": { "context": { "slot": 100 }, "value": {
				"lamports": 1, "owner": BPF_LOADER_UPGRADEABLE,
				"executable": false, "rentEpoch": 0, "data": [pd_b64, "base64"]
			}}
		})
		.to_string();
		let null_acct = json!({
			"jsonrpc": "2.0", "id": 3,
			"result": { "context": { "slot": 100 }, "value": null }
		})
		.to_string();
		let rent_rpc = json!({ "jsonrpc": "2.0", "id": 4, "result": 2_500_000_u64 }).to_string();
		let bh_str = bs58::encode([42_u8; 32]).into_string();
		let bh_rpc = json!({
			"jsonrpc": "2.0", "id": 5,
			"result": { "context": { "slot": 100 }, "value": { "blockhash": bh_str, "lastValidBlockHeight": 999 } }
		})
		.to_string();
		let send_rpc = json!({ "jsonrpc": "2.0", "id": 6, "result": "5MockSig111111111111111111111111111111111111" }).to_string();
		let status_rpc = json!({
			"jsonrpc": "2.0", "id": 7,
			"result": { "context": { "slot": 101 }, "value": [{ "confirmationStatus": "confirmed", "err": null }] }
		})
		.to_string();

		// 1. Live PMP initialize with separate payer and priority fee!
		let (rpc_url, handle) = spawn_mock_http_server(vec![
			(200, prog_rpc.clone()),
			(200, pd_rpc.clone()),
			(200, null_acct.clone()),
			(200, rent_rpc.clone()),
			(200, bh_rpc.clone()),
			(200, send_rpc.clone()),
			(200, status_rpc.clone()),
		]);
		let outcome = record_program_native_with_config(
			&NativeRecordOptions {
				program_id: prog_id.to_string(),
				cluster: rpc_url.parse().unwrap(),
				build_record: record_path.clone(),
				authority: Some(auth_path.clone()),
				payer: Some(payer_path.clone()),
				export_authority: None,
				export_output: None,
				export_encoding: ExportEncoding::Base64,
				priority_fee: 10_000,
				non_canonical: false,
				backend: AnchorBackend::Pmp,
				confirmed: true,
				mainnet_acknowledged: false,
			},
			Duration::from_secs(5),
			2,
			Duration::from_millis(1),
		)
		.unwrap();
		let reqs = handle.join().unwrap();
		let rent_req: Value = serde_json::from_str(&reqs[3].1).unwrap();
		let expected_record = read_record(&record_path).unwrap();
		let expected_witness = witness_from_build_record(&prog_id, &expected_record).unwrap();
		let expected_space = PMP_HEADER_BYTES + encode_pmp_witness(&expected_witness).len();
		assert_eq!(rent_req["params"][0].as_u64(), Some(expected_space as u64));
		let send_req: Value = serde_json::from_str(&reqs[5].1).unwrap();
		let sent_wire = base64::engine::general_purpose::STANDARD
			.decode(send_req["params"][0].as_str().unwrap())
			.unwrap();
		// 3 instructions: ComputeBudget (priority_fee=10_000) + SystemTransfer (top_up>0) + PMP.
		assert_eq!(
			sent_wire[1
				+ 64 * usize::from(sent_wire[0])
				+ 3 + 1 + 32
				* usize::from(sent_wire[1 + 64 * usize::from(sent_wire[0]) + 3])
				+ 32],
			3
		);
		assert_eq!(outcome.backend, "pmp");
		assert!(outcome.canonical);
		assert_eq!(outcome.action, "initialize");
		assert_eq!(outcome.authority, auth_addr.to_string());
		assert_eq!(outcome.payer, payer_addr.to_string());
		assert_eq!(outcome.deployed_slot, Some(777));
		assert!(outcome.signature.is_some());
		let text = render_native_record_text(&outcome);
		assert!(text.contains("Anchored on-chain verification record"));
		assert!(text.contains("Signature"));

		// 2. Non-canonical PMP export (base64 + public export authority, zero secret needed).
		let export_out = dir.path().join("multisig.tx");
		let (rpc_url2, handle2) = spawn_mock_http_server(vec![
			(200, prog_rpc.clone()),
			(200, pd_rpc.clone()),
			(200, null_acct.clone()),
			(200, rent_rpc),
			(200, bh_rpc.clone()),
		]);
		let exported = record_program_native_with_config(
			&NativeRecordOptions {
				program_id: prog_id.to_string(),
				cluster: rpc_url2.parse().unwrap(),
				build_record: record_path.clone(),
				authority: None,
				payer: None,
				export_authority: Some(auth_addr.to_string()),
				export_output: Some(export_out.clone()),
				export_encoding: ExportEncoding::Base64,
				priority_fee: 0,
				non_canonical: true,
				backend: AnchorBackend::Pmp,
				confirmed: false,
				mainnet_acknowledged: false,
			},
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.unwrap();
		handle2.join().unwrap();
		assert!(!exported.canonical);
		assert_eq!(exported.action, "export-initialize");
		let exported_b64 = fs::read_to_string(&export_out).unwrap();
		let wire = base64::engine::general_purpose::STANDARD
			.decode(exported_b64.trim())
			.unwrap();
		validate_transaction_wire(&wire).unwrap();
		// 2 instructions: SystemTransfer (top_up>0) + PMP (no ComputeBudget when priority_fee == 0).
		let msg_off = 1 + 64 * usize::from(wire[0]);
		assert_eq!(
			wire[msg_off + 3 + 1 + 32 * usize::from(wire[msg_off + 3]) + 32],
			2
		);
		assert!(render_native_record_text(&exported).contains("Exported verification transaction"));

		// 3. Legacy otter-verify compat update + base58 export.
		let otter_out = dir.path().join("otter.tx");
		let existing_otter = json!({
			"jsonrpc": "2.0", "id": 3,
			"result": { "context": { "slot": 100 }, "value": {
				"lamports": 1_000_000, "owner": OTTER_VERIFY_PROGRAM_ID,
				"executable": false, "rentEpoch": 0,
				"data": [base64::engine::general_purpose::STANDARD.encode([1_u8; 16]), "base64"]
			}}
		})
		.to_string();
		let (rpc_url3, handle3) = spawn_mock_http_server(vec![
			(200, prog_rpc.clone()),
			(200, pd_rpc.clone()),
			(200, existing_otter),
			(200, bh_rpc.clone()),
		]);
		let otter_exp = record_program_native_with_config(
			&NativeRecordOptions {
				program_id: prog_id.to_string(),
				cluster: rpc_url3.parse().unwrap(),
				build_record: record_path.clone(),
				authority: Some(auth_path.clone()),
				payer: None,
				export_authority: Some(String::new()),
				export_output: Some(otter_out.clone()),
				export_encoding: ExportEncoding::Base58,
				priority_fee: 0,
				non_canonical: false,
				backend: AnchorBackend::OtterVerify,
				confirmed: false,
				mainnet_acknowledged: false,
			},
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.unwrap();
		handle3.join().unwrap();
		assert_eq!(otter_exp.backend, "otter-verify");
		assert_eq!(otter_exp.action, "export-update");
		let b58 = fs::read_to_string(&otter_out).unwrap();
		validate_transaction_wire(&bs58::decode(b58.trim()).into_vec().unwrap()).unwrap();

		// 3b. Prefunded System-owned empty PMP PDA selects Initialize and reduces top-up.
		let dusted_system_pda = json!({
			"jsonrpc": "2.0", "id": 3,
			"result": { "context": { "slot": 100 }, "value": {
				"lamports": 500_000, "owner": SYSTEM_PROGRAM_ID,
				"executable": false, "rentEpoch": 0, "data": ["", "base64"]
			}}
		})
		.to_string();
		let dusted_out = dir.path().join("dusted-pmp.tx");
		let (rpc_url_dust, handle_dust) = spawn_mock_http_server(vec![
			(200, prog_rpc.clone()),
			(200, pd_rpc.clone()),
			(200, dusted_system_pda.clone()),
			(
				200,
				json!({ "jsonrpc": "2.0", "id": 4, "result": 2_500_000_u64 }).to_string(),
			),
			(200, bh_rpc.clone()),
		]);
		let dusted_pmp = record_program_native_with_config(
			&NativeRecordOptions {
				program_id: prog_id.to_string(),
				cluster: rpc_url_dust.parse().unwrap(),
				build_record: record_path.clone(),
				authority: None,
				payer: None,
				export_authority: Some(auth_addr.to_string()),
				export_output: Some(dusted_out),
				export_encoding: ExportEncoding::Base64,
				priority_fee: 0,
				non_canonical: false,
				backend: AnchorBackend::Pmp,
				confirmed: false,
				mainnet_acknowledged: false,
			},
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.unwrap();
		handle_dust.join().unwrap();
		assert_eq!(dusted_pmp.action, "export-initialize");

		// 3c. Absent and prefunded System-owned empty Otter PDAs both select Initialize,
		//     while corrupted PMP / Otter PDA states fail closed.
		let empty_otter_out = dir.path().join("empty-otter.tx");
		let (rpc_url_empty_otter, handle_empty_otter) = spawn_mock_http_server(vec![
			(200, prog_rpc.clone()),
			(200, pd_rpc.clone()),
			(200, null_acct),
			(200, bh_rpc.clone()),
		]);
		let empty_otter = record_program_native_with_config(
			&NativeRecordOptions {
				program_id: prog_id.to_string(),
				cluster: rpc_url_empty_otter.parse().unwrap(),
				build_record: record_path.clone(),
				authority: None,
				payer: None,
				export_authority: Some(auth_addr.to_string()),
				export_output: Some(empty_otter_out),
				export_encoding: ExportEncoding::Base64,
				priority_fee: 0,
				non_canonical: false,
				backend: AnchorBackend::OtterVerify,
				confirmed: false,
				mainnet_acknowledged: false,
			},
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.unwrap();
		handle_empty_otter.join().unwrap();
		assert_eq!(empty_otter.action, "export-initialize");

		let dusted_otter_out = dir.path().join("dusted-otter.tx");
		let (rpc_url_dust_otter, handle_dust_otter) = spawn_mock_http_server(vec![
			(200, prog_rpc.clone()),
			(200, pd_rpc.clone()),
			(200, dusted_system_pda),
			(200, bh_rpc),
		]);
		let dusted_otter = record_program_native_with_config(
			&NativeRecordOptions {
				program_id: prog_id.to_string(),
				cluster: rpc_url_dust_otter.parse().unwrap(),
				build_record: record_path.clone(),
				authority: None,
				payer: None,
				export_authority: Some(auth_addr.to_string()),
				export_output: Some(dusted_otter_out),
				export_encoding: ExportEncoding::Base64,
				priority_fee: 0,
				non_canonical: false,
				backend: AnchorBackend::OtterVerify,
				confirmed: false,
				mainnet_acknowledged: false,
			},
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.unwrap();
		handle_dust_otter.join().unwrap();
		assert_eq!(dusted_otter.action, "export-initialize");

		let bad_pmp_state = json!({
			"jsonrpc": "2.0", "id": 3,
			"result": { "context": { "slot": 100 }, "value": {
				"lamports": 1_000_000, "owner": PMP_PROGRAM_ID,
				"executable": false, "rentEpoch": 0, "data": ["AAAA", "base64"]
			}}
		})
		.to_string();
		let bad_pmp_system_nonempty = json!({
			"jsonrpc": "2.0", "id": 3,
			"result": { "context": { "slot": 100 }, "value": {
				"lamports": 1_000_000, "owner": SYSTEM_PROGRAM_ID,
				"executable": false, "rentEpoch": 0,
				"data": [base64::engine::general_purpose::STANDARD.encode([1_u8; 100]), "base64"]
			}}
		})
		.to_string();
		let (rpc_url_bad_pmp, handle_bad_pmp) = spawn_mock_http_server(vec![
			(200, prog_rpc.clone()),
			(200, pd_rpc.clone()),
			(200, bad_pmp_state),
			(200, prog_rpc.clone()),
			(200, pd_rpc.clone()),
			(200, bad_pmp_system_nonempty),
		]);
		for _ in 0..2 {
			assert!(matches!(
				record_program_native_with_config(
					&NativeRecordOptions {
						program_id: prog_id.to_string(),
						cluster: rpc_url_bad_pmp.parse().unwrap(),
						build_record: record_path.clone(),
						authority: None,
						payer: None,
						export_authority: Some(auth_addr.to_string()),
						export_output: Some(dir.path().join("bad-pmp.tx")),
						export_encoding: ExportEncoding::Base64,
						priority_fee: 0,
						non_canonical: false,
						backend: AnchorBackend::Pmp,
						confirmed: false,
						mainnet_acknowledged: false,
					},
					Duration::from_secs(5),
					1,
					Duration::ZERO,
				),
				Err(AnchorError::InvalidPmpAccount { .. })
			));
		}
		handle_bad_pmp.join().unwrap();

		let bad_otter_state = json!({
			"jsonrpc": "2.0", "id": 3,
			"result": { "context": { "slot": 100 }, "value": {
				"lamports": 1_000_000, "owner": OTTER_VERIFY_PROGRAM_ID,
				"executable": false, "rentEpoch": 0, "data": ["", "base64"]
			}}
		})
		.to_string();
		let bad_otter_system_nonempty = json!({
			"jsonrpc": "2.0", "id": 3,
			"result": { "context": { "slot": 100 }, "value": {
				"lamports": 1_000_000, "owner": SYSTEM_PROGRAM_ID,
				"executable": false, "rentEpoch": 0,
				"data": [base64::engine::general_purpose::STANDARD.encode([2_u8; 16]), "base64"]
			}}
		})
		.to_string();
		let (rpc_url_bad_otter, handle_bad_otter) = spawn_mock_http_server(vec![
			(200, prog_rpc.clone()),
			(200, pd_rpc.clone()),
			(200, bad_otter_state),
			(200, prog_rpc.clone()),
			(200, pd_rpc),
			(200, bad_otter_system_nonempty),
		]);
		for _ in 0..2 {
			assert!(matches!(
				record_program_native_with_config(
					&NativeRecordOptions {
						program_id: prog_id.to_string(),
						cluster: rpc_url_bad_otter.parse().unwrap(),
						build_record: record_path.clone(),
						authority: None,
						payer: None,
						export_authority: Some(auth_addr.to_string()),
						export_output: Some(dir.path().join("bad-otter.tx")),
						export_encoding: ExportEncoding::Base64,
						priority_fee: 0,
						non_canonical: false,
						backend: AnchorBackend::OtterVerify,
						confirmed: false,
						mainnet_acknowledged: false,
					},
					Duration::from_secs(5),
					1,
					Duration::ZERO,
				),
				Err(AnchorError::InvalidOtterAccount { .. })
			));
		}
		handle_bad_otter.join().unwrap();

		// 3d. NativeRecordPlan renders non-secret review text and rejects execution before confirm.
		let mut plan = prepare_native_record(&NativeRecordOptions {
			program_id: prog_id.to_string(),
			cluster: "devnet".parse().unwrap(),
			build_record: record_path.clone(),
			authority: Some(auth_path.clone()),
			payer: Some(payer_path.clone()),
			export_authority: None,
			export_output: None,
			export_encoding: ExportEncoding::Base64,
			priority_fee: 5_000,
			non_canonical: false,
			backend: AnchorBackend::Pmp,
			confirmed: false,
			mainnet_acknowledged: false,
		})
		.unwrap();
		assert!(!plan.is_export());
		let plan_text = plan.render_plan_text();
		assert!(plan_text.contains("Verification record plan:"));
		assert!(plan_text.contains("Canonical   yes"));
		assert!(plan_text.contains(&auth_addr.to_string()));
		assert!(plan_text.contains(&payer_addr.to_string()));
		assert!(plan_text.contains("5000 microlamports/CU"));
		assert!(matches!(
			execute_native_record(&plan),
			Err(AnchorError::Verify(VerifyError::ConfirmationRequired))
		));
		plan.confirm();
		assert!(plan.confirmed);

		// Mainnet export succeeds without `--acknowledge-mainnet`; mainnet submit with
		// `--acknowledge-mainnet` also prepares cleanly.
		let mainnet_export_plan = prepare_native_record(&NativeRecordOptions {
			program_id: prog_id.to_string(),
			cluster: "mainnet".parse().unwrap(),
			build_record: record_path.clone(),
			authority: None,
			payer: None,
			export_authority: Some(auth_addr.to_string()),
			export_output: Some(dir.path().join("mainnet-exp.tx")),
			export_encoding: ExportEncoding::Base64,
			priority_fee: 0,
			non_canonical: false,
			backend: AnchorBackend::Pmp,
			confirmed: false,
			mainnet_acknowledged: false,
		})
		.unwrap();
		assert!(mainnet_export_plan.is_export());
		assert!(mainnet_export_plan.confirmed);

		let mainnet_ack_plan = prepare_native_record(&NativeRecordOptions {
			program_id: prog_id.to_string(),
			cluster: "mainnet".parse().unwrap(),
			build_record: record_path.clone(),
			authority: Some(auth_path.clone()),
			payer: None,
			export_authority: None,
			export_output: None,
			export_encoding: ExportEncoding::Base64,
			priority_fee: 0,
			non_canonical: true,
			backend: AnchorBackend::Pmp,
			confirmed: true,
			mainnet_acknowledged: true,
		})
		.unwrap();
		assert!(!mainnet_ack_plan.is_export());
		assert!(mainnet_ack_plan.confirmed);
		let non_canon_text = mainnet_ack_plan.render_plan_text();
		assert!(non_canon_text.contains("Canonical   no"));
		assert!(!non_canon_text.contains("Priority"));

		// 4. Hash mismatch returns HashMismatch (exit_code 2).
		let mut other_elf = elf;
		other_elf[64] = 0x99;
		let mut pd_diff = Vec::new();
		pd_diff.extend_from_slice(&3_u32.to_le_bytes());
		pd_diff.extend_from_slice(&777_u64.to_le_bytes());
		pd_diff.push(0);
		pd_diff.extend_from_slice(&[0_u8; 32]);
		pd_diff.extend_from_slice(&other_elf);
		let pd_diff_rpc = json!({
			"jsonrpc": "2.0", "id": 2,
			"result": { "context": { "slot": 100 }, "value": {
				"lamports": 1, "owner": BPF_LOADER_UPGRADEABLE,
				"executable": false, "rentEpoch": 0,
				"data": [base64::engine::general_purpose::STANDARD.encode(&pd_diff), "base64"]
			}}
		})
		.to_string();
		let (rpc_url4, handle4) = spawn_mock_http_server(vec![(200, prog_rpc), (200, pd_diff_rpc)]);
		let err = record_program_native_with_config(
			&NativeRecordOptions {
				program_id: prog_id.to_string(),
				cluster: rpc_url4.parse().unwrap(),
				build_record: record_path.clone(),
				authority: Some(auth_path.clone()),
				payer: None,
				export_authority: None,
				export_output: None,
				export_encoding: ExportEncoding::Base64,
				priority_fee: 0,
				non_canonical: false,
				backend: AnchorBackend::Pmp,
				confirmed: true,
				mainnet_acknowledged: false,
			},
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.unwrap_err();
		handle4.join().unwrap();
		assert!(matches!(err, AnchorError::HashMismatch { .. }));
		assert_eq!(err.exit_code(), 2);

		// 5. Confirmation, mainnet acknowledgement, and separate-payer-with-otter guards.
		assert!(matches!(
			record_program_native(&NativeRecordOptions {
				program_id: prog_id.to_string(),
				cluster: "devnet".parse().unwrap(),
				build_record: record_path.clone(),
				authority: Some(auth_path.clone()),
				payer: None,
				export_authority: None,
				export_output: None,
				export_encoding: ExportEncoding::Base64,
				priority_fee: 0,
				non_canonical: false,
				backend: AnchorBackend::Pmp,
				confirmed: false,
				mainnet_acknowledged: false,
			}),
			Err(AnchorError::Verify(VerifyError::ConfirmationRequired))
		));
		assert!(matches!(
			record_program_native(&NativeRecordOptions {
				program_id: prog_id.to_string(),
				cluster: "mainnet".parse().unwrap(),
				build_record: record_path.clone(),
				authority: Some(auth_path.clone()),
				payer: None,
				export_authority: None,
				export_output: None,
				export_encoding: ExportEncoding::Base64,
				priority_fee: 0,
				non_canonical: false,
				backend: AnchorBackend::Pmp,
				confirmed: true,
				mainnet_acknowledged: false,
			}),
			Err(AnchorError::Verify(
				VerifyError::MainnetAcknowledgementRequired
			))
		));
		assert!(matches!(
			record_program_native(&NativeRecordOptions {
				program_id: prog_id.to_string(),
				cluster: "devnet".parse().unwrap(),
				build_record: record_path,
				authority: Some(auth_path),
				payer: Some(payer_path),
				export_authority: None,
				export_output: None,
				export_encoding: ExportEncoding::Base64,
				priority_fee: 0,
				non_canonical: false,
				backend: AnchorBackend::OtterVerify,
				confirmed: true,
				mainnet_acknowledged: false,
			}),
			Err(AnchorError::SeparatePayerUnsupported)
		));
	}

	#[test]
	fn remote_http_submit_status_and_rpc_readers_work_against_mock_servers() {
		let prog = Address::new_from_array([33_u8; 32]);
		let uploader = Address::new_from_array([44_u8; 32]);

		// Remote URL resolution for mainnet, devnet, and explicit override.
		assert_eq!(
			resolve_remote_verifier_url(&"mainnet".parse().unwrap(), None).unwrap(),
			MAINNET_REMOTE_VERIFIER_URL
		);
		assert_eq!(
			resolve_remote_verifier_url(&"mainnet-beta".parse().unwrap(), None).unwrap(),
			MAINNET_REMOTE_VERIFIER_URL
		);
		assert_eq!(
			resolve_remote_verifier_url(&"devnet".parse().unwrap(), None).unwrap(),
			DEVNET_REMOTE_VERIFIER_URL
		);
		// Unsupported clusters fail closed unless `--remote-url` is supplied.
		assert!(matches!(
			resolve_remote_verifier_url(&"testnet".parse().unwrap(), None),
			Err(AnchorError::InvalidRemoteUrl { .. })
		));
		assert!(matches!(
			resolve_remote_verifier_url(&"localnet".parse().unwrap(), None),
			Err(AnchorError::InvalidRemoteUrl { .. })
		));
		// Bare cluster aliases in `--remote-url` are rejected.
		assert!(matches!(
			resolve_remote_verifier_url(&"mainnet".parse().unwrap(), Some("devnet")),
			Err(AnchorError::InvalidRemoteUrl { .. })
		));
		// Rejected URLs with credentials never echo secrets in the error message.
		let cred_err = resolve_remote_verifier_url(
			&"mainnet".parse().unwrap(),
			Some("https://user:topsecret-token@verify.example.com"),
		)
		.unwrap_err();
		assert!(matches!(cred_err, AnchorError::InvalidRemoteUrl { .. }));
		assert!(!cred_err.to_string().contains("topsecret-token"));
		assert!(matches!(
			resolve_remote_verifier_url(
				&"mainnet".parse().unwrap(),
				Some("http://insecure.example")
			),
			Err(AnchorError::InvalidRemoteUrl { .. })
		));

		// Mock remote submit + status (queued, failed duplicate, verified, unverified, missing bool, HTTP 500 error).
		let (http_url, handle) = spawn_mock_http_server(vec![
			(
				200,
				r#"{"request_id":"job-123","status":"queued"}"#.to_owned(),
			),
			(
				200,
				r#"{"request_id":"job-456","status":"failed"}"#.to_owned(),
			),
			(
				200,
				json!({
					"is_verified": true,
					"message": "On chain program verified",
					"on_chain_hash": "a".repeat(64),
					"executable_hash": "a".repeat(64),
					"last_verified_at": "2026-12-01T00:00:00Z",
					"repo_url": "https://github.com/pina-rs/pina"
				})
				.to_string(),
			),
			(200, r#"{"is_verified":false}"#.to_owned()),
			(200, r#"{}"#.to_owned()),
			(200, r#"{"is_verified":"true"}"#.to_owned()),
			(500, r#"{"error":"boom"}"#.to_owned()),
			(500, r#"{"error":"status boom"}"#.to_owned()),
		]);

		let devnet: Cluster = "devnet".parse().unwrap();
		let sub = submit_remote_verification(
			&devnet,
			Some(&http_url),
			&prog.to_string(),
			&uploader.to_string(),
		)
		.unwrap();
		assert_eq!(sub.status_code, 200);
		assert_eq!(sub.body["request_id"], "job-123");
		let sub_text = render_remote_submit_text(&sub);
		assert!(sub_text.contains("Remote verification job (queued)"));
		assert!(sub_text.contains("job-123"));

		let sub_failed = submit_remote_verification(
			&devnet,
			Some(&http_url),
			&prog.to_string(),
			&uploader.to_string(),
		)
		.unwrap();
		let failed_text = render_remote_submit_text(&sub_failed);
		assert!(failed_text.contains("Remote verification job (failed)"));
		assert!(!failed_text.contains("Submitted remote verification job"));

		let st =
			fetch_remote_verification_status(&devnet, Some(&http_url), &prog.to_string()).unwrap();
		assert!(st.is_verified);
		assert_eq!(st.message.as_deref(), Some("On chain program verified"));
		let st_text = render_remote_status_text(&st);
		assert!(st_text.contains("VERIFIED"));
		assert!(st_text.contains("On chain program verified"));

		let unv =
			fetch_remote_verification_status(&devnet, Some(&http_url), &prog.to_string()).unwrap();
		assert!(!unv.is_verified);
		assert!(render_remote_status_text(&unv).contains("NOT VERIFIED"));

		// Missing or non-boolean `is_verified` fails closed.
		assert!(matches!(
			fetch_remote_verification_status(&devnet, Some(&http_url), &prog.to_string()),
			Err(AnchorError::RemoteHttp { detail, .. }) if detail.contains("is_verified")
		));
		assert!(matches!(
			fetch_remote_verification_status(&devnet, Some(&http_url), &prog.to_string()),
			Err(AnchorError::RemoteHttp { detail, .. }) if detail.contains("is_verified")
		));

		assert!(matches!(
			submit_remote_verification(
				&devnet,
				Some(&http_url),
				&prog.to_string(),
				&uploader.to_string()
			),
			Err(AnchorError::RemoteHttp { .. })
		));
		assert!(matches!(
			fetch_remote_verification_status(&devnet, Some(&http_url), &prog.to_string()),
			Err(AnchorError::RemoteHttp { .. })
		));

		let reqs = handle.join().unwrap();
		assert!(reqs[0].0.starts_with("POST /verify-with-signer "));
		assert!(reqs[2].0.starts_with(&format!("GET /status/{prog} ")));

		// Test fetch_pmp_witness and fetch_otter_verify_pda readers over mock RPC.
		let witness = sample_witness(&prog, &"d".repeat(64));
		let compressed = encode_pmp_witness(&witness);
		let pmp_bytes =
			make_pmp_account_bytes(&prog, None, true, true, PMP_COMPRESSION_ZLIB, &compressed);
		let mut bp_data = Vec::new();
		bp_data.extend_from_slice(&anchor_discriminator("account", "BuildParams"));
		bp_data.extend_from_slice(prog.as_ref());
		bp_data.extend_from_slice(uploader.as_ref());
		encode_borsh_string("4.4.2", &mut bp_data);
		encode_borsh_string(&witness.repository, &mut bp_data);
		encode_borsh_string(&witness.revision, &mut bp_data);
		bp_data.extend_from_slice(&0_u32.to_le_bytes());
		bp_data.extend_from_slice(&55_u64.to_le_bytes());
		bp_data.push(254);

		let (rpc_url, rpc_handle) = spawn_mock_http_server(vec![
			(
				200,
				json!({
					"jsonrpc": "2.0", "id": 1,
					"result": { "context": { "slot": 1 }, "value": {
						"lamports": 100, "owner": PMP_PROGRAM_ID,
						"executable": false, "rentEpoch": 0,
						"data": [base64::engine::general_purpose::STANDARD.encode(&pmp_bytes), "base64"]
					}}
				})
				.to_string(),
			),
			(
				200,
				json!({ "jsonrpc": "2.0", "id": 2, "result": { "context": { "slot": 1 }, "value": null } })
					.to_string(),
			),
			(
				200,
				json!({
					"jsonrpc": "2.0", "id": 3,
					"result": { "context": { "slot": 1 }, "value": {
						"lamports": 100, "owner": OTTER_VERIFY_PROGRAM_ID,
						"executable": false, "rentEpoch": 0,
						"data": [base64::engine::general_purpose::STANDARD.encode(&bp_data), "base64"]
					}}
				})
				.to_string(),
			),
			(
				200,
				json!({ "jsonrpc": "2.0", "id": 4, "result": { "context": { "slot": 1 }, "value": null } })
					.to_string(),
			),
		]);
		let found_pmp = fetch_pmp_witness(&rpc_url, &prog, None).unwrap().unwrap();
		assert_eq!(found_pmp.witness, witness);
		assert!(
			fetch_pmp_witness(&rpc_url, &prog, Some(&uploader))
				.unwrap()
				.is_none()
		);
		let found_otter = fetch_otter_verify_pda(&rpc_url, &prog, &uploader)
			.unwrap()
			.unwrap();
		assert_eq!(found_otter.deploy_slot, 55);
		assert!(
			fetch_otter_verify_pda(&rpc_url, &prog, &uploader)
				.unwrap()
				.is_none()
		);
		rpc_handle.join().unwrap();
	}

	#[test]
	fn covers_all_rpc_http_and_validation_error_paths() {
		let tmp = tempfile::TempDir::new().unwrap();
		let (auth_path, auth_addr) = write_keypair_file(tmp.path(), "auth.json", 41);
		let (payer_path, payer_addr) = write_keypair_file(tmp.path(), "payer.json", 42);
		let prog = Address::new_from_array([9_u8; 32]);
		let pd_addr = Address::new_from_array([10_u8; 32]);
		let elf = make_valid_sbf_elf();
		let expected_hash = executable_hash_bytes(&elf);

		// 1. NativeRecordOptions::new defaults.
		let default_opts = NativeRecordOptions::new(
			prog.to_string(),
			Cluster::from_str("localnet").unwrap(),
			tmp.path().join("record.json"),
		);
		assert_eq!(default_opts.backend, AnchorBackend::Pmp);
		assert_eq!(default_opts.export_encoding, ExportEncoding::Base64);
		assert_eq!(default_opts.priority_fee, 0);
		assert!(!default_opts.non_canonical);
		assert!(!default_opts.confirmed);
		assert!(!default_opts.mainnet_acknowledged);
		assert!(default_opts.authority.is_none());
		assert!(default_opts.payer.is_none());

		// 2. compile_legacy_message > 255 unique accounts rejection.
		let mut many_accounts = Vec::with_capacity(260);
		for i in 0_u16..260 {
			let mut bytes = [0_u8; 32];
			bytes[0..2].copy_from_slice(&i.to_le_bytes());
			many_accounts.push(AccountMeta {
				pubkey: Address::new_from_array(bytes),
				is_signer: false,
				is_writable: false,
			});
		}
		let too_many_ix = CompiledInstruction {
			program_id: Address::from_str_const(SYSTEM_PROGRAM_ID),
			accounts: many_accounts,
			data: vec![],
		};
		assert!(matches!(
			compile_legacy_message(&payer_addr, [1_u8; 32], &[too_many_ix]),
			Err(AnchorError::InvalidTransaction { reason }) if reason.contains("255")
		));

		// 3. parse_otter_verify_account args_len > 256 cap + truncated Borsh readers.
		let mut bp_oversized = Vec::new();
		bp_oversized.extend_from_slice(&anchor_discriminator("account", "BuildParams"));
		bp_oversized.extend_from_slice(prog.as_ref());
		bp_oversized.extend_from_slice(auth_addr.as_ref());
		encode_borsh_string("0.5.2", &mut bp_oversized);
		encode_borsh_string("https://github.com/pina-rs/pina", &mut bp_oversized);
		encode_borsh_string(&"a".repeat(40), &mut bp_oversized);
		bp_oversized.extend_from_slice(&257_u32.to_le_bytes());
		assert!(matches!(
			parse_otter_verify_account(&bp_oversized),
			Err(AnchorError::InvalidOtterAccount { reason }) if reason.contains("256")
		));
		assert!(matches!(
			read_borsh_address(&[0_u8; 10], &mut 0),
			Err(AnchorError::InvalidOtterAccount { .. })
		));
		assert!(matches!(
			read_borsh_u32(&[0_u8; 2], &mut 0),
			Err(AnchorError::InvalidOtterAccount { .. })
		));
		assert!(matches!(
			read_borsh_u64(&[0_u8; 4], &mut 0),
			Err(AnchorError::InvalidOtterAccount { .. })
		));
		assert!(matches!(
			read_borsh_string(&[10, 0, 0, 0, b'a'], &mut 0),
			Err(AnchorError::InvalidOtterAccount { .. })
		));

		// 4. otter_cli_args_from_witness with default_features=true & empty features (no `--`),
		//    default_features=false & empty features, and features + non-default workspace path.
		let mut minimal_witness = sample_witness(&prog, &expected_hash);
		minimal_witness.features.clear();
		minimal_witness.default_features = true;
		minimal_witness.workspace_path = ".".to_owned();
		let min_args = otter_cli_args_from_witness(&minimal_witness);
		assert!(!min_args.iter().any(|a| a == "--"));
		assert!(!min_args.iter().any(|a| a == "--mount-path"));

		minimal_witness.default_features = false;
		let no_def_only = otter_cli_args_from_witness(&minimal_witness);
		assert!(no_def_only.contains(&"--no-default-features".to_owned()));
		assert!(!no_def_only.contains(&"--features".to_owned()));

		minimal_witness.workspace_path = "programs/sub".to_owned();
		minimal_witness.features = vec!["feat_a".to_owned(), "feat_b".to_owned()];
		let full_args = otter_cli_args_from_witness(&minimal_witness);
		assert!(full_args.contains(&"--mount-path".to_owned()));
		assert!(full_args.contains(&"--no-default-features".to_owned()));
		assert!(full_args.contains(&"feat_a,feat_b".to_owned()));

		// 5. parse_solana_address error path.
		assert!(matches!(
			parse_solana_address("not-a-valid-address"),
			Err(AnchorError::InvalidAddress { .. })
		));

		// 6. witness_from_build_record with legacy v1 record + missing repo/revision errors.
		let so_path = tmp.path().join(format!("demo-{expected_hash}.so"));
		fs::write(&so_path, &elf).unwrap();
		let v1_path = tmp.path().join(format!("demo-{expected_hash}.json"));
		let write_v1 = |repo: Option<&str>, rev: Option<&str>| {
			let v1 = json!({
				"schemaVersion": 1,
				"packageName": "demo",
				"libraryName": "demo",
				"executableHash": expected_hash,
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
					"repository": repo,
					"revision": rev,
					"dirty": false
				},
				"diagnostics": []
			});
			fs::write(&v1_path, serde_json::to_vec(&v1).unwrap()).unwrap();
			read_record(&v1_path).unwrap()
		};
		let missing_repo_rec = write_v1(None, Some(&"a".repeat(40)));
		assert!(matches!(
			witness_from_build_record(&prog, &missing_repo_rec),
			Err(AnchorError::Verify(VerifyError::MissingBuildProvenance))
		));
		let good_v1_rec = write_v1(
			Some("https://github.com/pina-rs/pina"),
			Some(&"a".repeat(40)),
		);
		let v1_witness = witness_from_build_record(&prog, &good_v1_rec).unwrap();
		assert_eq!(v1_witness.driver, "solana-verify");
		assert_eq!(v1_witness.driver_version.as_deref(), Some("0.5.2"));

		// 7. resolve_signers error & separate-payer export branches.
		let mut opts_missing_out = default_opts.clone();
		opts_missing_out.export_authority = Some(auth_addr.to_string());
		assert!(matches!(
			resolve_signers(&opts_missing_out),
			Err(AnchorError::Verify(VerifyError::MissingExportOutput))
		));

		let mut opts_conflict = default_opts.clone();
		opts_conflict.export_authority = Some(auth_addr.to_string());
		opts_conflict.export_output = Some(tmp.path().join("out.tx"));
		opts_conflict.authority = Some(auth_path.clone());
		assert!(matches!(
			resolve_signers(&opts_conflict),
			Err(AnchorError::Verify(VerifyError::ConflictingAuthority))
		));

		let mut opts_export_payer = default_opts.clone();
		opts_export_payer.export_authority = Some(auth_addr.to_string());
		opts_export_payer.export_output = Some(tmp.path().join("out.tx"));
		opts_export_payer.payer = Some(payer_path.clone());
		let resolved_exp = resolve_signers(&opts_export_payer).unwrap();
		assert_eq!(resolved_exp.addresses(), (auth_addr, payer_addr));

		// 8. build_http_agent non-loopback branch.
		let _https_agent = build_http_agent("https://verify.osec.io", Duration::from_secs(1));

		// 9. fetch_pmp_witness / fetch_otter_verify_pda wrong-owner rejections.
		let (wrong_owner_url, wrong_owner_handle) = spawn_mock_http_server(vec![
			(
				200,
				json!({
					"jsonrpc": "2.0",
					"id": 1,
					"result": { "context": { "slot": 1 }, "value": {
						"lamports": 1000,
						"owner": SYSTEM_PROGRAM_ID,
						"executable": false,
						"data": ["", "base64"]
					}}
				})
				.to_string(),
			),
			(
				200,
				json!({
					"jsonrpc": "2.0",
					"id": 2,
					"result": { "context": { "slot": 1 }, "value": {
						"lamports": 1000,
						"owner": SYSTEM_PROGRAM_ID,
						"executable": false,
						"data": ["", "base64"]
					}}
				})
				.to_string(),
			),
		]);
		assert!(matches!(
			fetch_pmp_witness(&wrong_owner_url, &prog, None),
			Err(AnchorError::InvalidPmpAccount { reason }) if reason.contains("Program Metadata")
		));
		assert!(matches!(
			fetch_otter_verify_pda(&wrong_owner_url, &prog, &auth_addr),
			Err(AnchorError::InvalidOtterAccount { reason }) if reason.contains("otter-verify")
		));
		wrong_owner_handle.join().unwrap();

		// 10. Closed-port transport errors across RPC + HTTP helpers and record_program_native.
		let closed_listener = TcpListener::bind("127.0.0.1:0").unwrap();
		let closed_port = closed_listener.local_addr().unwrap().port();
		drop(closed_listener);
		let closed_url = format!("http://127.0.0.1:{closed_port}");
		let closed_client = JsonRpc::new(&closed_url, Duration::from_millis(500), true);
		assert!(matches!(
			fetch_optional_account(&closed_client, &prog),
			Err(AnchorError::Rpc {
				method: "getAccountInfo",
				..
			})
		));
		assert!(matches!(
			fetch_min_rent(&closed_client, 100),
			Err(AnchorError::Rpc {
				method: "getMinimumBalanceForRentExemption",
				..
			})
		));
		assert!(matches!(
			fetch_latest_blockhash(&closed_client),
			Err(AnchorError::Rpc {
				method: "getLatestBlockhash",
				..
			})
		));
		assert!(matches!(
			send_and_confirm_transaction(&closed_client, &[0_u8; 4], 1, Duration::ZERO),
			Err(AnchorError::Rpc {
				method: "sendTransaction",
				..
			})
		));
		assert!(matches!(
			submit_remote_verification(
				&Cluster::from_str("mainnet").unwrap(),
				Some(&closed_url),
				&prog.to_string(),
				&auth_addr.to_string(),
			),
			Err(AnchorError::RemoteHttp { .. })
		));
		assert!(matches!(
			fetch_remote_verification_status(
				&Cluster::from_str("mainnet").unwrap(),
				Some(&closed_url),
				&prog.to_string(),
			),
			Err(AnchorError::RemoteHttp { .. })
		));

		let mut closed_rec_opts = NativeRecordOptions::new(
			prog.to_string(),
			Cluster::from_str(&closed_url).unwrap(),
			v1_path.clone(),
		);
		closed_rec_opts.authority = Some(auth_path.clone());
		closed_rec_opts.confirmed = true;
		assert!(matches!(
			record_program_native(&closed_rec_opts),
			Err(AnchorError::Rpc {
				method: "getAccountInfo",
				..
			})
		));

		// 11. Malformed RPC response payloads + tx failure / poll-sleep / timeout.
		let (bad_rpc_url, bad_rpc_handle) = spawn_mock_http_server(vec![
			// fetch_optional_account: invalid account payload shape
			(
				200,
				json!({"jsonrpc": "2.0", "id": 1, "result": {"context": {"slot": 1}, "value": {
					"owner": SYSTEM_PROGRAM_ID,
					"lamports": 1,
					"executable": false,
					"data": ["!!!not-base64!!!", "base64"]
				}}})
				.to_string(),
			),
			// fetch_min_rent: non-integer result
			(200, json!({"jsonrpc": "2.0", "id": 2, "result": "nan"}).to_string()),
			// fetch_latest_blockhash: missing value.blockhash
			(200, json!({"jsonrpc": "2.0", "id": 3, "result": {"value": {}}}).to_string()),
			// fetch_latest_blockhash: invalid base58
			(200, json!({"jsonrpc": "2.0", "id": 4, "result": {"value": {"blockhash": "0OIl"}}}).to_string()),
			// fetch_latest_blockhash: wrong decoded byte length (3 bytes)
			(200, json!({"jsonrpc": "2.0", "id": 5, "result": {"value": {"blockhash": bs58::encode([1_u8, 2, 3]).into_string()}}}).to_string()),
			// send_and_confirm: non-string signature
			(200, json!({"jsonrpc": "2.0", "id": 6, "result": 12345}).to_string()),
			// send_and_confirm: persistent getSignatureStatuses RPC error preserves signature
			(200, json!({"jsonrpc": "2.0", "id": 7, "result": "sigErrPoll"}).to_string()),
			(200, json!({"jsonrpc": "2.0", "id": 8, "error": {"code": -32000, "message": "poll fail"}}).to_string()),
			// send_and_confirm: transient poll error followed by confirmed succeeds
			(200, json!({"jsonrpc": "2.0", "id": 9, "result": "sigRetryOk"}).to_string()),
			(200, json!({"jsonrpc": "2.0", "id": 10, "error": {"code": -32000, "message": "transient"}}).to_string()),
			(200, json!({"jsonrpc": "2.0", "id": 11, "result": {"value": [{"err": null, "confirmationStatus": "confirmed"}]}}).to_string()),
			// send_and_confirm: on-chain transaction failure (`err != null`)
			(200, json!({"jsonrpc": "2.0", "id": 12, "result": "sigTxFail"}).to_string()),
			(200, json!({"jsonrpc": "2.0", "id": 13, "result": {"value": [{"err": {"InstructionError": [0, "Custom"]}}]}}).to_string()),
			// send_and_confirm: transient poll error then null then processed -> timeout
			(200, json!({"jsonrpc": "2.0", "id": 14, "result": "sigTimeout"}).to_string()),
			(200, json!({"jsonrpc": "2.0", "id": 15, "error": {"code": -32000, "message": "blip"}}).to_string()),
			(200, json!({"jsonrpc": "2.0", "id": 16, "result": {"value": [null]}}).to_string()),
			(200, json!({"jsonrpc": "2.0", "id": 17, "result": {"value": [{"err": null, "confirmationStatus": "processed"}]}}).to_string()),
		]);
		let bad_client = JsonRpc::new(&bad_rpc_url, Duration::from_secs(5), true);
		assert!(matches!(
			fetch_optional_account(&bad_client, &prog),
			Err(AnchorError::Rpc {
				method: "getAccountInfo",
				..
			})
		));
		assert!(matches!(
			fetch_min_rent(&bad_client, 100),
			Err(AnchorError::Rpc {
				method: "getMinimumBalanceForRentExemption",
				..
			})
		));
		for _ in 0..3 {
			assert!(matches!(
				fetch_latest_blockhash(&bad_client),
				Err(AnchorError::Rpc {
					method: "getLatestBlockhash",
					..
				})
			));
		}
		assert!(matches!(
			send_and_confirm_transaction(&bad_client, &[1_u8; 4], 1, Duration::ZERO),
			Err(AnchorError::Rpc {
				method: "sendTransaction",
				..
			})
		));
		assert!(matches!(
			send_and_confirm_transaction(&bad_client, &[1_u8; 4], 1, Duration::ZERO),
			Err(AnchorError::ConfirmationUnknown { signature, detail })
				if signature == "sigErrPoll" && detail.contains("poll fail")
		));
		assert_eq!(
			send_and_confirm_transaction(&bad_client, &[1_u8; 4], 2, Duration::ZERO).unwrap(),
			"sigRetryOk"
		);
		assert!(matches!(
			send_and_confirm_transaction(&bad_client, &[1_u8; 4], 1, Duration::ZERO),
			Err(AnchorError::TransactionFailed { signature, .. }) if signature == "sigTxFail"
		));
		assert!(matches!(
			send_and_confirm_transaction(&bad_client, &[1_u8; 4], 3, Duration::from_millis(1)),
			Err(AnchorError::ConfirmationTimeout { signature }) if signature == "sigTimeout"
		));
		bad_rpc_handle.join().unwrap();

		// 12. Remote status invalid JSON + oversized (> 1 MiB) body rejection.
		let oversized_body = "x".repeat((MAX_REMOTE_HTTP_BYTES as usize) + 64);
		let (bad_http_url, bad_http_handle) = spawn_mock_http_server(vec![
			(200, "not-valid-json".to_owned()),
			(200, oversized_body),
		]);
		assert!(matches!(
			fetch_remote_verification_status(
				&Cluster::from_str("mainnet").unwrap(),
				Some(&bad_http_url),
				&prog.to_string(),
			),
			Err(AnchorError::RemoteHttp { detail, .. }) if detail.contains("invalid JSON")
		));
		assert!(matches!(
			fetch_remote_verification_status(
				&Cluster::from_str("mainnet").unwrap(),
				Some(&bad_http_url),
				&prog.to_string(),
			),
			Err(AnchorError::RemoteHttp { .. })
		));
		bad_http_handle.join().unwrap();

		// 13. Pre-funded existing PMP PDA (`top_up == 0`) with same authority/payer (`authority == payer`).
		let mut prog_acc = vec![0_u8; 36];
		prog_acc[0..4].copy_from_slice(&2_u32.to_le_bytes());
		prog_acc[4..36].copy_from_slice(pd_addr.as_ref());
		let mut pd_acc = vec![0_u8; 45 + elf.len()];
		pd_acc[0..4].copy_from_slice(&3_u32.to_le_bytes());
		pd_acc[4..12].copy_from_slice(&99_u64.to_le_bytes());
		pd_acc[12] = 1;
		pd_acc[13..45].copy_from_slice(auth_addr.as_ref());
		pd_acc[45..].copy_from_slice(&elf);
		let existing_pmp = make_pmp_account_bytes(
			&prog,
			Some(&auth_addr),
			true,
			true,
			PMP_COMPRESSION_ZLIB,
			&encode_pmp_witness(&v1_witness),
		);
		let blockhash_b58 = bs58::encode([7_u8; 32]).into_string();
		let (prefund_url, prefund_handle) = spawn_mock_http_server(vec![
			(
				200,
				json!({"jsonrpc": "2.0", "id": 1, "result": {"context": {"slot": 1}, "value": {
					"lamports": 1_000_000,
					"owner": BPF_LOADER_UPGRADEABLE,
					"executable": true,
					"data": [base64::engine::general_purpose::STANDARD.encode(&prog_acc), "base64"]
				}}})
				.to_string(),
			),
			(
				200,
				json!({"jsonrpc": "2.0", "id": 2, "result": {"context": {"slot": 1}, "value": {
					"lamports": 5_000_000,
					"owner": BPF_LOADER_UPGRADEABLE,
					"executable": false,
					"data": [base64::engine::general_purpose::STANDARD.encode(&pd_acc), "base64"]
				}}})
				.to_string(),
			),
			// Existing PMP account already holds MORE lamports than required_lamports -> top_up == 0.
			(
				200,
				json!({"jsonrpc": "2.0", "id": 3, "result": {"context": {"slot": 1}, "value": {
					"lamports": 10_000_000,
					"owner": PMP_PROGRAM_ID,
					"executable": false,
					"data": [base64::engine::general_purpose::STANDARD.encode(&existing_pmp), "base64"]
				}}})
				.to_string(),
			),
			(200, json!({"jsonrpc": "2.0", "id": 4, "result": 2_000_000}).to_string()),
			(200, json!({"jsonrpc": "2.0", "id": 5, "result": {"value": {"blockhash": blockhash_b58}}}).to_string()),
			(200, json!({"jsonrpc": "2.0", "id": 6, "result": "sigPrefunded"}).to_string()),
			(200, json!({"jsonrpc": "2.0", "id": 7, "result": {"value": [{"err": null, "confirmationStatus": "finalized"}]}}).to_string()),
		]);
		let mut prefund_opts = NativeRecordOptions::new(
			prog.to_string(),
			Cluster::from_str(&prefund_url).unwrap(),
			v1_path,
		);
		prefund_opts.authority = Some(auth_path);
		prefund_opts.confirmed = true;
		let outcome = record_program_native_with_config(
			&prefund_opts,
			Duration::from_secs(5),
			1,
			Duration::ZERO,
		)
		.unwrap();
		assert_eq!(outcome.action, "update");
		assert_eq!(outcome.signature.as_deref(), Some("sigPrefunded"));
		assert_eq!(outcome.authority, outcome.payer);
		let prefund_reqs = prefund_handle.join().unwrap();
		let prefund_send: Value = serde_json::from_str(&prefund_reqs[5].1).unwrap();
		let prefund_wire = base64::engine::general_purpose::STANDARD
			.decode(prefund_send["params"][0].as_str().unwrap())
			.unwrap();
		// 1 instruction: PMP SetData only (no ComputeBudget and no SystemTransfer when top_up == 0).
		let prefund_msg_off = 1 + 64 * usize::from(prefund_wire[0]);
		assert_eq!(
			prefund_wire[prefund_msg_off
				+ 3 + 1 + 32 * usize::from(prefund_wire[prefund_msg_off + 3])
				+ 32],
			1
		);
	}

	#[test]
	fn pmp_metadata_parser_and_chunked_write_planner_cover_all_paths() {
		let prog = Address::new_from_array([7_u8; 32]);
		let program_data = Address::new_from_array([8_u8; 32]);
		let auth = Address::new_from_array([9_u8; 32]);
		let payer = Address::new_from_array([10_u8; 32]);
		let blockhash = [11_u8; 32];

		// 1. parse_pmp_metadata_bytes handles arbitrary seeds and uncompressed cap.
		let (idl_pda, _) = derive_pmp_pda_with_seed(&prog, None, &PMP_IDL_SEED);
		let raw_json = br#"{"ok":true}"#;
		let mut idl_acc = vec![0_u8; PMP_HEADER_BYTES + raw_json.len()];
		idl_acc[0] = PMP_ACCOUNT_DISCRIMINATOR_METADATA;
		idl_acc[1..33].copy_from_slice(prog.as_ref());
		idl_acc[65] = 1;
		idl_acc[66] = 1;
		idl_acc[67..83].copy_from_slice(&PMP_IDL_SEED);
		idl_acc[83] = PMP_ENCODING_UTF8;
		idl_acc[84] = PMP_COMPRESSION_NONE;
		idl_acc[85] = PMP_FORMAT_JSON;
		idl_acc[86] = PMP_DATA_SOURCE_DIRECT;
		idl_acc[87..91].copy_from_slice(&(raw_json.len() as u32).to_le_bytes());
		idl_acc[PMP_HEADER_BYTES..].copy_from_slice(raw_json);
		let parsed = parse_pmp_metadata_bytes(idl_pda, &idl_acc, &PMP_IDL_SEED, 32).unwrap();
		assert_eq!(parsed.data, raw_json);
		assert!(parsed.canonical && parsed.mutable);
		assert!(parse_pmp_metadata_bytes(idl_pda, &idl_acc, &PMP_IDL_SEED, 4).is_err());

		let acc_resp = |id: u64, value: Value| {
			(
				200,
				json!({"jsonrpc": "2.0", "id": id, "result": {"context": {"slot": 1}, "value": value}})
					.to_string(),
			)
		};
		let rent_resp = |id: u64, lamports: u64| {
			(
				200,
				json!({"jsonrpc": "2.0", "id": id, "result": lamports}).to_string(),
			)
		};
		let pmp_buf_val = |lamports: u64| {
			let mut buf = vec![0_u8; PMP_HEADER_BYTES];
			buf[0] = PMP_ACCOUNT_DISCRIMINATOR_BUFFER;
			json!({
				"lamports": lamports,
				"owner": PMP_PROGRAM_ID,
				"executable": false,
				"data": [base64::engine::general_purpose::STANDARD.encode(&buf), "base64"]
			})
		};
		let pmp_meta_val = |lamports: u64, len: usize| {
			let mut buf = vec![0_u8; len];
			buf[0] = PMP_ACCOUNT_DISCRIMINATOR_METADATA;
			json!({
				"lamports": lamports,
				"owner": PMP_PROGRAM_ID,
				"executable": false,
				"data": [base64::engine::general_purpose::STANDARD.encode(&buf), "base64"]
			})
		};
		let empty_sys_val = |lamports: u64| {
			json!({
				"lamports": lamports,
				"owner": SYSTEM_PROGRAM_ID,
				"executable": false,
				"data": ["", "base64"]
			})
		};

		// 2. Inline create (small payload) -> 1 transaction with priority + transfer + Initialize.
		let (url, handle) =
			spawn_mock_http_server(vec![acc_resp(1, empty_sys_val(100)), rent_resp(2, 500_000)]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		let small_payload = vec![0x78_u8; 64];
		let plan = plan_pmp_metadata_write(
			&client,
			&PmpWriteRequest {
				program_id: prog,
				program_data: Some(program_data),
				authority: auth,
				payer,
				seed: PMP_IDL_SEED,
				compressed_payload: &small_payload,
				priority_fee: 1_000,
				blockhash,
			},
		)
		.unwrap();
		handle.join().unwrap();
		assert_eq!(plan.metadata_pda, idl_pda);
		assert!(!plan.is_update);
		assert_eq!(plan.transactions.len(), 1);
		assert_eq!(plan.transactions[0].len(), 3);
		assert_eq!(plan.transactions[0][2].data[0], PMP_IX_INITIALIZE);

		// 3. Chunked create from scratch (1,700 bytes = 3 chunks of 800/800/100) ->
		//    Allocate + 3 Writes + Initialize = 5 transactions.
		let (url, handle) =
			spawn_mock_http_server(vec![acc_resp(1, Value::Null), rent_resp(2, 2_000_000)]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		let medium_payload = vec![0xAB_u8; 1_700];
		let plan = plan_pmp_metadata_write(
			&client,
			&PmpWriteRequest {
				program_id: prog,
				program_data: Some(program_data),
				authority: auth,
				payer,
				seed: PMP_IDL_SEED,
				compressed_payload: &medium_payload,
				priority_fee: 0,
				blockhash,
			},
		)
		.unwrap();
		handle.join().unwrap();
		assert!(!plan.is_update);
		assert_eq!(plan.transactions.len(), 5);
		assert_eq!(plan.transactions[0].len(), 2); // transfer + Allocate
		assert_eq!(plan.transactions[0][1].data[0], PMP_IX_ALLOCATE);
		assert_eq!(&plan.transactions[0][1].data[1..17], &PMP_IDL_SEED);
		// Verify Write offsets 0, 800, 1600.
		for (idx, expected_offset) in [0_u32, 800, 1600].into_iter().enumerate() {
			let ix = &plan.transactions[1 + idx][0];
			assert_eq!(ix.data[0], PMP_IX_WRITE);
			assert_eq!(&ix.data[1..5], &expected_offset.to_le_bytes());
		}
		assert_eq!(plan.transactions[4][0].data[0], PMP_IX_INITIALIZE);
		assert_eq!(plan.transactions[4][0].data.len(), 21); // header only, empty inline bytes

		// 4. Chunked create resuming an underfunded PMP Buffer PDA -> transfer + Writes + Initialize.
		let (url, handle) =
			spawn_mock_http_server(vec![acc_resp(1, pmp_buf_val(500)), rent_resp(2, 2_000_000)]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		let plan = plan_pmp_metadata_write(
			&client,
			&PmpWriteRequest {
				program_id: prog,
				program_data: Some(program_data),
				authority: auth,
				payer,
				seed: PMP_IDL_SEED,
				compressed_payload: &small_payload,
				priority_fee: 0,
				blockhash,
			},
		)
		.unwrap();
		handle.join().unwrap();
		assert_eq!(plan.transactions.len(), 3); // top-up transfer + 1 Write + Initialize
		assert_eq!(
			plan.transactions[0][0].program_id,
			Address::from_str_const(SYSTEM_PROGRAM_ID)
		);

		// 5. Chunked update growing metadata by > 2 * PMP_REALLOC_LIMIT (22,000 bytes) ->
		//    Allocate staging + 28 Writes + 2 Extends (10,240 each) + SetData&Close!
		let (url, handle) = spawn_mock_http_server(vec![
			acc_resp(1, pmp_meta_val(100_000, PMP_HEADER_BYTES + 100)),
			rent_resp(2, 5_000_000),
			acc_resp(3, Value::Null), // staging PDA does not exist yet
		]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		let huge_payload = vec![0xCD_u8; 22_000];
		let plan = plan_pmp_metadata_write(
			&client,
			&PmpWriteRequest {
				program_id: prog,
				program_data: Some(program_data),
				authority: auth,
				payer,
				seed: PMP_IDL_SEED,
				compressed_payload: &huge_payload,
				priority_fee: 500,
				blockhash,
			},
		)
		.unwrap();
		handle.join().unwrap();
		assert!(plan.is_update);
		// 1 alloc + 28 writes (22000/800 = 27.5 -> 28) + 2 extends + 1 finish = 32 txs
		assert_eq!(plan.transactions.len(), 32);
		// Extend txs at indices 29 and 30; first extend carries top-up, second carries a distinct ComputeBudgetLimit.
		assert_eq!(plan.transactions[29].len(), 3);
		assert_eq!(plan.transactions[29][2].data[0], PMP_IX_EXTEND);
		assert_eq!(
			&plan.transactions[29][2].data[1..3],
			&(PMP_REALLOC_LIMIT as u16).to_le_bytes()
		);
		assert_eq!(plan.transactions[30].len(), 3);
		assert_eq!(
			plan.transactions[30][1],
			build_compute_budget_limit_ix(200_001)
		);
		assert_eq!(plan.transactions[30][2].data[0], PMP_IX_EXTEND);
		// Final tx: ComputeBudget + SetData(buffer) + Close(staging -> payer).
		let finish = &plan.transactions[31];
		assert_eq!(finish.len(), 3);
		assert_eq!(finish[1].data[0], PMP_IX_SET_DATA);
		let (expected_staging, _) = derive_pmp_pda_with_seed(&prog, Some(&auth), &PMP_STAGING_SEED);
		assert_eq!(finish[1].accounts[2].pubkey, expected_staging);
		assert_eq!(finish[2].data, vec![PMP_IX_CLOSE]);
		assert_eq!(finish[2].accounts[4].pubkey, payer);

		// 6. Chunked update with resumed staging buffer + small growth (no Extend, top-up in finish tx).
		let (url, handle) = spawn_mock_http_server(vec![
			acc_resp(1, pmp_meta_val(100_000, PMP_HEADER_BYTES + 200)),
			rent_resp(2, 2_000_000),
			acc_resp(3, pmp_buf_val(50_000)),
		]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		let plan = plan_pmp_metadata_write(
			&client,
			&PmpWriteRequest {
				program_id: prog,
				program_data: Some(program_data),
				authority: auth,
				payer,
				seed: PMP_IDL_SEED,
				compressed_payload: &medium_payload,
				priority_fee: 0,
				blockhash,
			},
		)
		.unwrap();
		handle.join().unwrap();
		// 1 staging top-up + 3 writes + 1 finish (transfer + SetData + Close) = 5 txs.
		assert_eq!(plan.transactions.len(), 5);
		assert_eq!(plan.transactions[4].len(), 3);
		assert_eq!(plan.transactions[4][1].data[0], PMP_IX_SET_DATA);
		assert_eq!(plan.transactions[4][2].data, vec![PMP_IX_CLOSE]);

		// 7. Chunked update with empty system staging account & unexpected owner/type errors.
		let (url, handle) = spawn_mock_http_server(vec![
			acc_resp(1, pmp_meta_val(5_000_000, PMP_HEADER_BYTES + 200)),
			rent_resp(2, 2_000_000),
			acc_resp(3, empty_sys_val(5_000_000)),
		]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		let plan = plan_pmp_metadata_write(
			&client,
			&PmpWriteRequest {
				program_id: prog,
				program_data: Some(program_data),
				authority: auth,
				payer,
				seed: PMP_IDL_SEED,
				compressed_payload: &medium_payload,
				priority_fee: 0,
				blockhash,
			},
		)
		.unwrap();
		handle.join().unwrap();
		assert_eq!(plan.transactions[0].len(), 1); // Allocate only (pre-funded)
		assert_eq!(plan.transactions[4].len(), 2); // SetData + Close only (pre-funded)

		// Invalid target PDA owner.
		let (url, handle) = spawn_mock_http_server(vec![acc_resp(
			1,
			json!({"lamports": 1, "owner": OTTER_VERIFY_PROGRAM_ID, "executable": false, "data": ["AA==", "base64"]}),
		)]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		assert!(matches!(
			plan_pmp_metadata_write(
				&client,
				&PmpWriteRequest {
					program_id: prog,
					program_data: Some(program_data),
					authority: auth,
					payer,
					seed: PMP_IDL_SEED,
					compressed_payload: &small_payload,
					priority_fee: 0,
					blockhash,
				},
			),
			Err(AnchorError::InvalidPmpAccount { .. })
		));
		handle.join().unwrap();

		// Invalid staging PDA type (Metadata instead of Buffer).
		let (url, handle) = spawn_mock_http_server(vec![
			acc_resp(1, pmp_meta_val(5_000_000, PMP_HEADER_BYTES + 200)),
			rent_resp(2, 2_000_000),
			acc_resp(3, pmp_meta_val(5_000_000, PMP_HEADER_BYTES + 10)),
		]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		assert!(matches!(
			plan_pmp_metadata_write(
				&client,
				&PmpWriteRequest {
					program_id: prog,
					program_data: Some(program_data),
					authority: auth,
					payer,
					seed: PMP_IDL_SEED,
					compressed_payload: &medium_payload,
					priority_fee: 0,
					blockhash,
				},
			),
			Err(AnchorError::InvalidPmpAccount { .. })
		));
		handle.join().unwrap();

		// Verify every planned transaction compiles and passes wire validation.
		for txs in &plan.transactions {
			let (msg, signers) = compile_legacy_message(&payer, blockhash, txs).unwrap();
			let wire = unsigned_legacy_transaction(&msg, signers.len()).unwrap();
			assert!(wire.len() <= MAX_SOLANA_TX_BYTES);
		}
	}

	#[test]
	fn witness_parser_error_cases_and_otter_upgrade_export_coverage() {
		// Witness parser error branches.
		assert!(parse_on_chain_verify_witness(&json!(123)).is_err());
		assert!(parse_on_chain_verify_witness(&json!({})).is_err());
		assert!(
			parse_on_chain_verify_witness(&json!({"features": [], "defaultFeatures": true}))
				.is_err()
		);
		assert!(
			parse_on_chain_verify_witness(&json!({
				"features": "not-an-array",
				"defaultFeatures": true
			}))
			.is_err()
		);
		assert!(
			parse_on_chain_verify_witness(&json!({
				"features": [123],
				"defaultFeatures": true
			}))
			.is_err()
		);
		assert!(
			parse_on_chain_verify_witness(&json!({
				"features": [],
				"defaultFeatures": "yes"
			}))
			.is_err()
		);
		assert!(
			parse_on_chain_verify_witness(&json!({
				"features": [],
				"defaultFeatures": true,
				"compact": "yes"
			}))
			.is_err()
		);
		let parsed_compact = parse_on_chain_verify_witness(&json!({
			"schemaVersion": "1",
			"programId": "11111111111111111111111111111111",
			"executableSha256": "a".repeat(64),
			"repository": "https://example.com/repo",
			"revision": "b".repeat(40),
			"cargoLockSha256": "c".repeat(64),
			"driver": "cargo-build-sbf",
			"sbpfArch": "v3",
			"libraryName": "demo",
			"workspacePath": ".",
			"programPath": ".",
			"features": [],
			"defaultFeatures": true,
			"compact": true
		}))
		.unwrap();
		assert!(parsed_compact.compact);
		assert_eq!(
			serde_json::to_value(&parsed_compact).unwrap()["compact"],
			json!(true)
		);
		let mut non_compact = parsed_compact;
		non_compact.compact = false;
		assert!(
			serde_json::to_value(&non_compact)
				.unwrap()
				.get("compact")
				.is_none()
		);
		assert!(
			parse_on_chain_verify_witness(&json!({
				"schemaVersion": "1",
				"programId": "11111111111111111111111111111111",
				"executableSha256": "a".repeat(64),
				"repository": "https://example.com/repo",
				"revision": "b".repeat(40),
				"sourceTreeSha256": 42,
				"cargoLockSha256": "c".repeat(64),
				"driver": "cargo-build-sbf",
				"sbpfArch": "v3",
				"libraryName": "demo",
				"workspacePath": ".",
				"programPath": ".",
				"features": [],
				"defaultFeatures": true
			}))
			.is_err()
		);
		let parsed_minimal = parse_on_chain_verify_witness(&json!({
			"schemaVersion": "1",
			"programId": "11111111111111111111111111111111",
			"executableSha256": "a".repeat(64),
			"repository": "https://example.com/repo",
			"revision": "b".repeat(40),
			"sourceTreeSha256": Value::Null,
			"cargoLockSha256": "c".repeat(64),
			"driver": "cargo-build-sbf",
			"sbpfArch": "v3",
			"libraryName": "demo",
			"workspacePath": ".",
			"programPath": ".",
			"features": [],
			"defaultFeatures": true
		}))
		.unwrap();
		assert!(parsed_minimal.source_tree_sha256.is_none());
		assert!(parsed_minimal.builder_image.is_none());

		// export_unsigned_verify_txs_for_upgrade with OtterVerify: separate payer error + existing update account.
		let prog = Address::new_from_array([0x51u8; 32]);
		let auth = Address::new_from_array([0x52u8; 32]);
		let other_payer = Address::new_from_array([0x53u8; 32]);
		let blockhash = bs58::encode([0x54u8; 32]).into_string();
		let witness = sample_witness(&prog, &"a".repeat(64));

		let (url, handle) = spawn_mock_http_server(vec![(
			200,
			json!({"jsonrpc":"2.0","id":1,"result":{"value":{"blockhash":blockhash}}}).to_string(),
		)]);
		let cluster = Cluster::from_rpc_target(&url).unwrap();
		assert!(matches!(
			export_unsigned_verify_txs_for_upgrade(
				&cluster,
				prog,
				auth,
				other_payer,
				AnchorBackend::OtterVerify,
				&witness,
				0,
				ExportEncoding::Base64,
				Duration::from_secs(5),
			),
			Err(AnchorError::SeparatePayerUnsupported)
		));
		handle.join().unwrap();

		// Exact max_decompressed_bytes boundary for uncompressed PMP payload (kills > vs >=).
		let exact_limit_data = {
			let mut buf = vec![0u8; PMP_HEADER_BYTES + 16];
			buf[0] = PMP_ACCOUNT_DISCRIMINATOR_METADATA;
			buf[1..33].copy_from_slice(prog.as_ref());
			buf[65] = 1;
			buf[66] = 1;
			buf[67..83].copy_from_slice(&PMP_IDL_SEED);
			buf[83] = PMP_ENCODING_UTF8;
			buf[84] = PMP_COMPRESSION_NONE;
			buf[85] = PMP_FORMAT_JSON;
			buf[86] = PMP_DATA_SOURCE_DIRECT;
			buf[87..91].copy_from_slice(&16u32.to_le_bytes());
			buf[PMP_HEADER_BYTES..].copy_from_slice(b"{\"hello\":\"1234\"}");
			buf
		};
		let parsed_exact = parse_pmp_metadata_bytes(prog, &exact_limit_data, &PMP_IDL_SEED, 16)
			.expect("exact max_decompressed_bytes must succeed");
		assert_eq!(parsed_exact.data, b"{\"hello\":\"1234\"}");
		assert!(parse_pmp_metadata_bytes(prog, &exact_limit_data, &PMP_IDL_SEED, 15).is_err());

		let update_disc = anchor_discriminator("global", "update");
		let init_disc = anchor_discriminator("global", "initialize");
		let cb_prog = Address::from_str_const(COMPUTE_BUDGET_PROGRAM_ID);

		// OtterVerify update with priority_fee = 500 -> Update discriminator + ComputeBudget present.
		let existing_otter = base64::engine::general_purpose::STANDARD.encode([1u8; 16]);
		let (url, handle) = spawn_mock_http_server(vec![
			(
				200,
				json!({"jsonrpc":"2.0","id":1,"result":{"value":{"blockhash":blockhash}}})
					.to_string(),
			),
			(
				200,
				json!({
					"jsonrpc":"2.0","id":2,
					"result":{"context":{"slot":1},"value":{
						"lamports": 1_000_000,
						"owner": OTTER_VERIFY_PROGRAM_ID.to_string(),
						"data": [existing_otter, "base64"],
						"executable": false,
						"rentEpoch": 0
					}}
				})
				.to_string(),
			),
		]);
		let cluster = Cluster::from_rpc_target(&url).unwrap();
		let (_, txs) = export_unsigned_verify_txs_for_upgrade(
			&cluster,
			prog,
			auth,
			auth,
			AnchorBackend::OtterVerify,
			&witness,
			500,
			ExportEncoding::Base58,
			Duration::from_secs(5),
		)
		.unwrap();
		assert_eq!(txs.len(), 1);
		let raw_update_tx = bs58::decode(&txs[0]).into_vec().unwrap();
		assert!(raw_update_tx.windows(8).any(|w| w == update_disc));
		assert!(raw_update_tx.windows(32).any(|w| w == cb_prog.as_ref()));
		handle.join().unwrap();

		// OtterVerify with Otter-owned empty data AND foreign-owned non-empty data, priority_fee = 0
		// -> Initialize discriminator and NO ComputeBudget program.
		for (owner, data_b64) in [
			(OTTER_VERIFY_PROGRAM_ID, ""),
			(
				SYSTEM_PROGRAM_ID,
				&base64::engine::general_purpose::STANDARD.encode([1u8; 16]),
			),
		] {
			let (url, handle) = spawn_mock_http_server(vec![
				(
					200,
					json!({"jsonrpc":"2.0","id":1,"result":{"value":{"blockhash":blockhash}}})
						.to_string(),
				),
				(
					200,
					json!({
						"jsonrpc":"2.0","id":2,
						"result":{"context":{"slot":1},"value":{
							"lamports": 1_000_000,
							"owner": owner,
							"data": [data_b64, "base64"],
							"executable": false,
							"rentEpoch": 0
						}}
					})
					.to_string(),
				),
			]);
			let cluster = Cluster::from_rpc_target(&url).unwrap();
			let (_, txs) = export_unsigned_verify_txs_for_upgrade(
				&cluster,
				prog,
				auth,
				auth,
				AnchorBackend::OtterVerify,
				&witness,
				0,
				ExportEncoding::Base64,
				Duration::from_secs(5),
			)
			.unwrap();
			assert_eq!(txs.len(), 1);
			let raw_init_tx = base64::engine::general_purpose::STANDARD
				.decode(&txs[0])
				.unwrap();
			assert!(raw_init_tx.windows(8).any(|w| w == init_disc));
			assert!(!raw_init_tx.windows(32).any(|w| w == cb_prog.as_ref()));
			handle.join().unwrap();
		}

		// AnchorBackend::Pmp export returns canonical PDA and unsigned legacy wire tx.
		{
			let (url, handle) = spawn_mock_http_server(vec![
				(
					200,
					json!({"jsonrpc":"2.0","id":1,"result":{"value":{"blockhash":blockhash}}})
						.to_string(),
				),
				(
					200,
					json!({"jsonrpc":"2.0","id":2,"result":{"context":{"slot":1},"value":null}})
						.to_string(),
				),
				(
					200,
					json!({"jsonrpc":"2.0","id":3,"result":2_000_000}).to_string(),
				),
			]);
			let cluster = Cluster::from_rpc_target(&url).unwrap();
			let other_payer = Address::new_from_array([0x77u8; 32]);
			let (pda, txs) = export_unsigned_verify_txs_for_upgrade(
				&cluster,
				prog,
				auth,
				other_payer,
				AnchorBackend::Pmp,
				&witness,
				250,
				ExportEncoding::Base64,
				Duration::from_secs(5),
			)
			.unwrap();
			assert_eq!(pda, derive_pmp_pda(&prog, None).0);
			assert_eq!(txs.len(), 1);
			let raw_pmp_tx = base64::engine::general_purpose::STANDARD
				.decode(&txs[0])
				.unwrap();
			assert!(
				raw_pmp_tx
					.windows(32)
					.any(|w| w == pmp_program_id().as_ref())
			);
			assert!(raw_pmp_tx.windows(16).any(|w| w == PINA_VERIFY_SEED));
			assert!(raw_pmp_tx.windows(32).any(|w| w == cb_prog.as_ref()));
			handle.join().unwrap();
		}

		// Exercise chunked PMP create/update boundary checks, zero-top-up assertions, and invalid account guards.
		let program_data = Address::new_from_array([0x55u8; 32]);
		let acc_resp = |id: u64, val: Value| {
			(
				200,
				json!({"jsonrpc":"2.0","id":id,"result":{"context":{"slot":1},"value":val}})
					.to_string(),
			)
		};
		let rent_resp = |id: u64, lamports: u64| {
			(
				200,
				json!({"jsonrpc":"2.0","id":id,"result":lamports}).to_string(),
			)
		};
		let pmp_buf_val = |lamports: u64, len: usize| {
			let mut bytes = vec![0u8; len];
			bytes[0] = PMP_ACCOUNT_DISCRIMINATOR_BUFFER;
			json!({
				"lamports": lamports,
				"owner": PMP_PROGRAM_ID.to_string(),
				"data": [base64::engine::general_purpose::STANDARD.encode(&bytes), "base64"],
				"executable": false,
				"rentEpoch": 0
			})
		};
		let pmp_meta_val = |lamports: u64, len: usize| {
			let mut bytes = vec![0u8; len];
			bytes[0] = PMP_ACCOUNT_DISCRIMINATOR_METADATA;
			json!({
				"lamports": lamports,
				"owner": PMP_PROGRAM_ID.to_string(),
				"data": [base64::engine::general_purpose::STANDARD.encode(&bytes), "base64"],
				"executable": false,
				"rentEpoch": 0
			})
		};
		let foreign_owner = Address::new_from_array([0x77u8; 32]).to_string();

		// Invalid target PDA shapes (foreign empty, system non-empty, foreign metadata-sized, short PMP, bad disc PMP).
		let mut foreign_meta_bytes = vec![0u8; PMP_HEADER_BYTES + 10];
		foreign_meta_bytes[0] = PMP_ACCOUNT_DISCRIMINATOR_METADATA;
		let mut short_pmp_bytes = vec![0u8; 16];
		short_pmp_bytes[0] = PMP_ACCOUNT_DISCRIMINATOR_METADATA;
		let mut bad_disc_pmp_bytes = vec![0u8; PMP_HEADER_BYTES + 10];
		bad_disc_pmp_bytes[0] = 99;
		for bad_acc in [
			json!({"lamports": 1, "owner": foreign_owner, "data": ["", "base64"], "executable": false, "rentEpoch": 0}),
			json!({"lamports": 1, "owner": SYSTEM_PROGRAM_ID, "data": [base64::engine::general_purpose::STANDARD.encode([1u8]), "base64"], "executable": false, "rentEpoch": 0}),
			json!({"lamports": 1, "owner": foreign_owner, "data": [base64::engine::general_purpose::STANDARD.encode(&foreign_meta_bytes), "base64"], "executable": false, "rentEpoch": 0}),
			json!({"lamports": 1, "owner": PMP_PROGRAM_ID, "data": [base64::engine::general_purpose::STANDARD.encode(&short_pmp_bytes), "base64"], "executable": false, "rentEpoch": 0}),
			json!({"lamports": 1, "owner": PMP_PROGRAM_ID, "data": [base64::engine::general_purpose::STANDARD.encode(&bad_disc_pmp_bytes), "base64"], "executable": false, "rentEpoch": 0}),
		] {
			let (url, handle) = spawn_mock_http_server(vec![acc_resp(1, bad_acc)]);
			let client = JsonRpc::new(&url, Duration::from_secs(5), true);
			assert!(matches!(
				plan_pmp_metadata_write(
					&client,
					&PmpWriteRequest {
						program_id: prog,
						program_data: Some(program_data),
						authority: auth,
						payer: auth,
						seed: PMP_IDL_SEED,
						compressed_payload: &[7u8; 20],
						priority_fee: 0,
						blockhash: [0x54u8; 32],
					},
				),
				Err(AnchorError::InvalidPmpAccount { .. })
			));
			handle.join().unwrap();
		}

		// 1. Inline write with zero top-up -> 1 tx containing ONLY 1 ix (no 0-lamport Transfer).
		let (url, handle) = spawn_mock_http_server(vec![
			acc_resp(1, pmp_meta_val(9_000_000, PMP_HEADER_BYTES + 100)),
			rent_resp(2, 1_000_000),
		]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		let p = plan_pmp_metadata_write(
			&client,
			&PmpWriteRequest {
				program_id: prog,
				program_data: Some(program_data),
				authority: auth,
				payer: auth,
				seed: PMP_IDL_SEED,
				compressed_payload: &[7u8; 20],
				priority_fee: 0,
				blockhash: [0x54u8; 32],
			},
		)
		.unwrap();
		assert_eq!(p.transactions.len(), 1);
		assert_eq!(p.transactions[0].len(), 1);
		handle.join().unwrap();

		// 2. Exact 1,232 vs 1,233-byte MTU wire-size boundary with 2 signers (payer != authority)
		//    kills all arithmetic mutations in `1 + signers.len() * 64 + message.len() <= MAX_SOLANA_TX_BYTES`!
		let (meta_pda, _) = derive_pmp_pda_with_seed(&prog, None, &PMP_IDL_SEED);
		let probe_ix = build_pmp_write_ix_with_seed(
			false,
			&PMP_IDL_SEED,
			meta_pda,
			auth,
			prog,
			Some(program_data),
			None,
			&[9u8; 10],
		);
		let (probe_msg, probe_signers) =
			compile_legacy_message(&other_payer, [0x54u8; 32], &[probe_ix]).unwrap();
		assert_eq!(probe_signers.len(), 2);
		// Note compact-u16 length encoding grows by +1 byte once ix data len crosses 128!
		let exact_fit = MAX_SOLANA_TX_BYTES - (1 + 2 * 64 + probe_msg.len()) + 10 - 1;
		let test_ix = build_pmp_write_ix_with_seed(
			false,
			&PMP_IDL_SEED,
			meta_pda,
			auth,
			prog,
			Some(program_data),
			None,
			&vec![9u8; exact_fit],
		);
		let (m, s) = compile_legacy_message(&other_payer, [0x54u8; 32], &[test_ix]).unwrap();
		assert_eq!(1 + s.len() * 64 + m.len(), MAX_SOLANA_TX_BYTES);
		// Exact 1,232 bytes -> inline (1 tx).
		let fit_payload = vec![9u8; exact_fit];
		let (url, handle) = spawn_mock_http_server(vec![
			acc_resp(
				1,
				json!({"lamports": 9_000_000, "owner": SYSTEM_PROGRAM_ID, "data": ["", "base64"], "executable": false, "rentEpoch": 0}),
			),
			rent_resp(2, 1_000_000),
		]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		let p_fit = plan_pmp_metadata_write(
			&client,
			&PmpWriteRequest {
				program_id: prog,
				program_data: Some(program_data),
				authority: auth,
				payer: other_payer,
				seed: PMP_IDL_SEED,
				compressed_payload: &fit_payload,
				priority_fee: 0,
				blockhash: [0x54u8; 32],
			},
		)
		.unwrap();
		assert_eq!(p_fit.transactions.len(), 1);
		handle.join().unwrap();

		// 1,233 bytes -> chunked create with pre-funded System account (`metadata_top_up == 0` -> Allocate only, 1 ix!).
		let over_payload = vec![9u8; exact_fit + 1];
		let (url, handle) = spawn_mock_http_server(vec![
			acc_resp(
				1,
				json!({"lamports": 9_000_000, "owner": SYSTEM_PROGRAM_ID, "data": ["", "base64"], "executable": false, "rentEpoch": 0}),
			),
			rent_resp(2, 1_000_000),
		]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		let p_over = plan_pmp_metadata_write(
			&client,
			&PmpWriteRequest {
				program_id: prog,
				program_data: Some(program_data),
				authority: auth,
				payer: other_payer,
				seed: PMP_IDL_SEED,
				compressed_payload: &over_payload,
				priority_fee: 0,
				blockhash: [0x54u8; 32],
			},
		)
		.unwrap();
		assert!(p_over.transactions.len() > 1);
		assert_eq!(p_over.transactions[0].len(), 1);
		assert_eq!(p_over.transactions[0][0].data[0], PMP_IX_ALLOCATE);
		handle.join().unwrap();

		// 3. Invalid staging buffer accounts (foreign empty & system non-empty) rejected during chunked update.
		let multi_chunk_payload = vec![9u8; 1_700];
		for bad_staging in [
			json!({"lamports": 1, "owner": foreign_owner, "data": ["", "base64"], "executable": false, "rentEpoch": 0}),
			json!({"lamports": 1, "owner": SYSTEM_PROGRAM_ID, "data": [base64::engine::general_purpose::STANDARD.encode([1u8]), "base64"], "executable": false, "rentEpoch": 0}),
		] {
			let (url, handle) = spawn_mock_http_server(vec![
				acc_resp(1, pmp_meta_val(9_000_000, PMP_HEADER_BYTES + 200)),
				rent_resp(2, 1_000_000),
				acc_resp(3, bad_staging),
			]);
			let client = JsonRpc::new(&url, Duration::from_secs(5), true);
			assert!(matches!(
				plan_pmp_metadata_write(
					&client,
					&PmpWriteRequest {
						program_id: prog,
						program_data: Some(program_data),
						authority: auth,
						payer: auth,
						seed: PMP_IDL_SEED,
						compressed_payload: &multi_chunk_payload,
						priority_fee: 0,
						blockhash: [0x54u8; 32],
					},
				),
				Err(AnchorError::InvalidPmpAccount { .. })
			));
			handle.join().unwrap();
		}

		// 4. Chunked update with already-allocated, already-funded staging buffer (`staging_top_up == 0`)
		//    -> first tx is Write (offset 0), followed by offsets 800 & 1600, NO Transfer tx!
		let (url, handle) = spawn_mock_http_server(vec![
			acc_resp(1, pmp_meta_val(9_000_000, PMP_HEADER_BYTES + 200)),
			rent_resp(2, 1_000_000),
			acc_resp(3, pmp_buf_val(9_000_000, PMP_HEADER_BYTES + 10)),
		]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		let p = plan_pmp_metadata_write(
			&client,
			&PmpWriteRequest {
				program_id: prog,
				program_data: Some(program_data),
				authority: auth,
				payer: auth,
				seed: PMP_IDL_SEED,
				compressed_payload: &multi_chunk_payload,
				priority_fee: 0,
				blockhash: [0x54u8; 32],
			},
		)
		.unwrap();
		assert!(p.is_update);
		// 3 Write txs + 1 finish tx = 4 txs total (no Allocate, no Transfer).
		assert_eq!(p.transactions.len(), 4);
		let offsets: Vec<u32> = p.transactions[0..3]
			.iter()
			.map(|tx| {
				assert_eq!(tx[0].data[0], PMP_IX_WRITE);
				u32::from_le_bytes(tx[0].data[1..5].try_into().unwrap())
			})
			.collect();
		assert_eq!(offsets, vec![0, 800, 1_600]);
		handle.join().unwrap();

		// 5. Chunked update with pre-funded unallocated System staging account (`staging_top_up == 0`)
		//    -> first tx is Allocate ONLY (1 ix), plus exact PMP_REALLOC_LIMIT (0 extends) vs +1 (1 extend).
		let exact_realloc_payload = vec![5u8; PMP_REALLOC_LIMIT];
		let (url, handle) = spawn_mock_http_server(vec![
			acc_resp(1, pmp_meta_val(9_000_000, PMP_HEADER_BYTES)),
			rent_resp(2, 1_000_000),
			acc_resp(
				3,
				json!({"lamports": 9_000_000, "owner": SYSTEM_PROGRAM_ID, "data": ["", "base64"], "executable": false, "rentEpoch": 0}),
			),
		]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		let p_exact_realloc = plan_pmp_metadata_write(
			&client,
			&PmpWriteRequest {
				program_id: prog,
				program_data: Some(program_data),
				authority: auth,
				payer: auth,
				seed: PMP_IDL_SEED,
				compressed_payload: &exact_realloc_payload,
				priority_fee: 0,
				blockhash: [0x54u8; 32],
			},
		)
		.unwrap();
		assert_eq!(p_exact_realloc.transactions[0].len(), 1);
		assert_eq!(p_exact_realloc.transactions[0][0].data[0], PMP_IX_ALLOCATE);
		let extend_count = p_exact_realloc
			.transactions
			.iter()
			.filter(|tx| tx.iter().any(|ix| ix.data.first() == Some(&PMP_IX_EXTEND)))
			.count();
		assert_eq!(extend_count, 0);
		handle.join().unwrap();

		// Deficit == PMP_REALLOC_LIMIT + 1 -> exactly 1 Extend tx!
		let over_realloc_payload = vec![5u8; PMP_REALLOC_LIMIT + 1];
		let (url, handle) = spawn_mock_http_server(vec![
			acc_resp(1, pmp_meta_val(9_000_000, PMP_HEADER_BYTES)),
			rent_resp(2, 1_000_000),
			acc_resp(3, Value::Null),
		]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		let p_over_realloc = plan_pmp_metadata_write(
			&client,
			&PmpWriteRequest {
				program_id: prog,
				program_data: Some(program_data),
				authority: auth,
				payer: auth,
				seed: PMP_IDL_SEED,
				compressed_payload: &over_realloc_payload,
				priority_fee: 0,
				blockhash: [0x54u8; 32],
			},
		)
		.unwrap();
		// Unfunded staging -> Transfer + Allocate (2 ixs).
		assert_eq!(p_over_realloc.transactions[0].len(), 2);
		let extend_count = p_over_realloc
			.transactions
			.iter()
			.filter(|tx| tx.iter().any(|ix| ix.data.first() == Some(&PMP_IX_EXTEND)))
			.count();
		assert_eq!(extend_count, 1);
		handle.join().unwrap();

		// 6. Chunked create resuming already-allocated, already-funded buffer (`metadata_top_up == 0`)
		//    -> first tx is Write (NO Transfer tx) and offsets are [0, 800, 1600].
		let (url, handle) = spawn_mock_http_server(vec![
			acc_resp(1, pmp_buf_val(9_000_000, PMP_HEADER_BYTES + 10)),
			rent_resp(2, 1_000_000),
		]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		let p = plan_pmp_metadata_write(
			&client,
			&PmpWriteRequest {
				program_id: prog,
				program_data: Some(program_data),
				authority: auth,
				payer: auth,
				seed: PMP_IDL_SEED,
				compressed_payload: &multi_chunk_payload,
				priority_fee: 0,
				blockhash: [0x54u8; 32],
			},
		)
		.unwrap();
		assert!(!p.is_update);
		assert_eq!(p.transactions.len(), 4);
		assert_eq!(p.transactions[0][0].data[0], PMP_IX_WRITE);
		handle.join().unwrap();

		// 7. decompress_bounded_zlib handles u64::MAX without overflow.
		let ok_zlib = compress_zlib(b"ok");
		assert_eq!(decompress_bounded_zlib(&ok_zlib, u64::MAX).unwrap(), b"ok");

		// 8. encode_checked_pmp_witness enforces exact MAX_WITNESS_DECOMPRESSED_BYTES cap.
		let mut exact_witness = sample_witness(&prog, &"a".repeat(64));
		let base_len = serde_json::to_vec(&exact_witness).unwrap().len();
		let pad = (MAX_WITNESS_DECOMPRESSED_BYTES as usize) - base_len;
		exact_witness.repository.push_str(&"a".repeat(pad));
		assert_eq!(
			serde_json::to_vec(&exact_witness).unwrap().len() as u64,
			MAX_WITNESS_DECOMPRESSED_BYTES
		);
		let encoded_exact = encode_checked_pmp_witness(&exact_witness).unwrap();
		assert_eq!(
			decompress_bounded_zlib(&encoded_exact, MAX_WITNESS_DECOMPRESSED_BYTES)
				.unwrap()
				.len() as u64,
			MAX_WITNESS_DECOMPRESSED_BYTES
		);
		let mut oversized_witness = exact_witness;
		oversized_witness.repository.push('a');
		assert!(matches!(
			encode_checked_pmp_witness(&oversized_witness),
			Err(AnchorError::WitnessCodec { .. })
		));

		// 9. Multi-Extend update on an already-funded PDA produces pairwise-distinct
		//    legacy wire transactions via per-step ComputeBudget::SetComputeUnitLimit.
		let multi_extend_payload = vec![6u8; 10 + 3 * PMP_REALLOC_LIMIT + 1];
		let (url, handle) = spawn_mock_http_server(vec![
			acc_resp(1, pmp_meta_val(90_000_000, PMP_HEADER_BYTES + 10)),
			rent_resp(2, 1_000_000),
			acc_resp(3, pmp_buf_val(90_000_000, PMP_HEADER_BYTES + 10)),
		]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		let p_multi_extend = plan_pmp_metadata_write(
			&client,
			&PmpWriteRequest {
				program_id: prog,
				program_data: Some(program_data),
				authority: auth,
				payer: auth,
				seed: PMP_IDL_SEED,
				compressed_payload: &multi_extend_payload,
				priority_fee: 0,
				blockhash: [0x54u8; 32],
			},
		)
		.unwrap();
		let extend_txs: Vec<&Vec<CompiledInstruction>> = p_multi_extend
			.transactions
			.iter()
			.filter(|tx| tx.iter().any(|ix| ix.data.first() == Some(&PMP_IX_EXTEND)))
			.collect();
		assert_eq!(extend_txs.len(), 3);
		assert_eq!(extend_txs[0].len(), 1);
		assert_eq!(extend_txs[1].len(), 2);
		assert_eq!(extend_txs[1][0], build_compute_budget_limit_ix(200_001));
		assert_eq!(extend_txs[2].len(), 2);
		assert_eq!(extend_txs[2][0], build_compute_budget_limit_ix(200_002));
		let wire_extends: Vec<Vec<u8>> = extend_txs
			.iter()
			.map(|ixs| {
				let (msg, signers) = compile_legacy_message(&auth, [0x54u8; 32], ixs).unwrap();
				unsigned_legacy_transaction(&msg, signers.len()).unwrap()
			})
			.collect();
		assert_ne!(wire_extends[0], wire_extends[1]);
		assert_ne!(wire_extends[1], wire_extends[2]);
		assert_ne!(wire_extends[0], wire_extends[2]);
		handle.join().unwrap();
	}
}
