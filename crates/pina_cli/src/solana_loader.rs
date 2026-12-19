//! Solana on-chain program loader parsing, ELF64 inspection, and executable hashing.
//!
//! Provides a single source of truth for reading deployed program and buffer
//! bytecode across BPF Loader v2, Upgradeable BPF Loader v3, and Loader v4,
//! and computing trailing-zero-stripped SHA-256 executable digests matching
//! Solana's canonical verifiable-build semantics.

use std::fmt;
use std::fs::File;
use std::io;
use std::io::Read;
use std::path::Path;

use serde::Serialize;
use serde_json::json;
use sha2::Digest as _;
use sha2::Sha256;
use solana_address::Address;

use crate::rehearse::rpc::JsonRpc;
use crate::rehearse::rpc::RpcError;
use crate::rehearse::rpc::parse_account_info;
use crate::rehearse::rpc::parse_accounts;

/// Legacy non-upgradeable BPF loader v2 program ID.
pub const BPF_LOADER_V2: &str = "BPFLoader2111111111111111111111111111111111";

/// Upgradeable BPF loader v3 program ID.
pub const BPF_LOADER_UPGRADEABLE: &str = "BPFLoaderUpgradeab1e11111111111111111111111";

/// Solana Loader v4 program ID.
pub const LOADER_V4: &str = "LoaderV411111111111111111111111111111111111";

/// Exact byte length of `UpgradeableLoaderState::Program`.
pub const PROGRAM_ACCOUNT_BYTES: usize = 36;

/// Header byte length before ELF payload in `UpgradeableLoaderState::ProgramData`.
pub const PROGRAMDATA_HEADER_BYTES: usize = 45;

/// Header byte length before ELF payload in `UpgradeableLoaderState::Buffer`.
pub const BUFFER_HEADER_BYTES: usize = 37;

/// Header byte length before ELF payload in `LoaderV4State` (`8 + 32 + 8`).
pub const LOADER_V4_HEADER_BYTES: usize = 48;

const ELF_HEADER_BYTES: usize = 64;
const ELF_MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];
const ELFCLASS64: u8 = 2;
const ELFDATA2LSB: u8 = 1;
const EM_BPF: u16 = 247;
const EM_SBF: u16 = 263;

const UPGRADEABLE_TAG_BUFFER: u32 = 1;
const UPGRADEABLE_TAG_PROGRAM: u32 = 2;
const UPGRADEABLE_TAG_PROGRAMDATA: u32 = 3;

const LOADER_V4_STATUS_RETRACTED: u64 = 0;
const LOADER_V4_STATUS_DEPLOYED: u64 = 1;
const LOADER_V4_STATUS_FINALIZED: u64 = 2;

/// On-chain Solana loader that owns an inspected program or buffer account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgramLoaderKind {
	/// Legacy immutable `BPFLoader211...` program.
	BpfLoaderV2,
	/// Upgradeable `BPFLoaderUpgradeab1e11...` program (Program + `ProgramData`).
	BpfLoaderUpgradeable,
	/// Pre-deploy `BPFLoaderUpgradeab1e11...` buffer account.
	BpfLoaderUpgradeableBuffer,
	/// `LoaderV411...` single-account program.
	LoaderV4,
}

impl ProgramLoaderKind {
	/// Stable snake-case label for terminal and JSON reports.
	#[must_use]
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::BpfLoaderV2 => "bpf_loader_v2",
			Self::BpfLoaderUpgradeable => "bpf_loader_upgradeable",
			Self::BpfLoaderUpgradeableBuffer => "bpf_loader_upgradeable_buffer",
			Self::LoaderV4 => "loader_v4",
		}
	}
}

impl fmt::Display for ProgramLoaderKind {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.as_str())
	}
}

/// Lifecycle status recorded in a Loader v4 account header.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LoaderV4Status {
	/// Account is retracted / staged and not currently executable.
	Retracted,
	/// Account is deployed and still upgradeable by its authority.
	Deployed,
	/// Account is permanently finalized (immutable).
	Finalized,
}

/// Basic ELF64 metadata extracted from an SBF/BPF program header without
/// allocating or parsing sections.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SbfElfInfo {
	/// Raw ELF byte length (including trailing zero padding, if present).
	pub size_bytes: usize,
	/// Byte length after removing trailing zero padding.
	pub trimmed_size_bytes: usize,
	/// SBPF architecture version read from ELF `e_flags` (`0`..=`3`).
	pub sbpf_version: u32,
	/// ELF `e_machine` identifier (`247` = BPF, `263` = SBF).
	pub machine: u16,
}

/// Decoded on-chain executable binary and loader metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeployedProgramBinary {
	/// Loader governing the account.
	pub loader: ProgramLoaderKind,
	/// `ProgramData` account address for Upgradeable BPF Loader v3 programs.
	pub programdata_address: Option<Address>,
	/// Slot at which the bytecode was last deployed (when tracked by the loader).
	pub deployed_slot: Option<u64>,
	/// Current upgrade or buffer authority, or `None` when immutable/frozen.
	pub upgrade_authority: Option<Address>,
	/// Whether the bytecode can still be replaced on-chain.
	pub mutable: bool,
	/// Lowercase hex SHA-256 of the executable with trailing zero bytes removed.
	pub executable_hash: String,
	/// Parsed SBF ELF64 header summary.
	pub elf: SbfElfInfo,
}

/// Failures produced while reading or parsing an on-chain program/buffer binary.
#[derive(Debug, thiserror::Error)]
pub enum LoaderError {
	#[error("RPC error during {method}: {source}")]
	Rpc {
		method: &'static str,
		source: RpcError,
	},

	#[error("account {address} was not found on-chain")]
	AccountNotFound { address: String },

	#[error("account {address} is owned by unsupported loader {owner}")]
	UnsupportedLoader { address: String, owner: String },

	#[error("malformed on-chain loader account: {reason}")]
	InvalidAccountState { reason: &'static str },

	#[error("invalid SBF ELF binary: {reason}")]
	InvalidElf { reason: &'static str },
}

/// Inspect the 64-byte ELF64 header of an SBF/BPF executable.
///
/// # Errors
///
/// Returns [`LoaderError::InvalidElf`] when the slice is too short, lacks the
/// `\x7fELF` magic, is not 64-bit little-endian, or targets an unsupported
/// machine architecture.
pub fn inspect_sbf_elf(bytes: &[u8]) -> Result<SbfElfInfo, LoaderError> {
	let trimmed_size_bytes = trimmed_executable_len(bytes);

	if trimmed_size_bytes < ELF_HEADER_BYTES {
		return Err(LoaderError::InvalidElf {
			reason: "binary is shorter than a 64-byte ELF64 header",
		});
	}

	if bytes[0..4] != ELF_MAGIC {
		return Err(LoaderError::InvalidElf {
			reason: "missing ELF magic header",
		});
	}

	if bytes[4] != ELFCLASS64 || bytes[5] != ELFDATA2LSB {
		return Err(LoaderError::InvalidElf {
			reason: "expected 64-bit little-endian ELF",
		});
	}

	let machine = u16::from_le_bytes([bytes[18], bytes[19]]);

	if machine != EM_BPF && machine != EM_SBF {
		return Err(LoaderError::InvalidElf {
			reason: "ELF machine is neither BPF (247) nor SBF (263)",
		});
	}

	let sbpf_version = u32::from_le_bytes([bytes[48], bytes[49], bytes[50], bytes[51]]);

	Ok(SbfElfInfo {
		size_bytes: bytes.len(),
		trimmed_size_bytes,
		sbpf_version,
		machine,
	})
}

/// Parse an `UpgradeableLoaderState::Program` account into its `ProgramData` address.
pub fn parse_upgradeable_program_account(data: &[u8]) -> Result<Address, LoaderError> {
	if data.len() != PROGRAM_ACCOUNT_BYTES {
		return Err(LoaderError::InvalidAccountState {
			reason: "Program account must be exactly 36 bytes",
		});
	}

	let tag = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);

	if tag != UPGRADEABLE_TAG_PROGRAM {
		return Err(LoaderError::InvalidAccountState {
			reason: "expected UpgradeableLoaderState::Program discriminator (2)",
		});
	}

	let mut programdata = [0_u8; 32];
	programdata.copy_from_slice(&data[4..PROGRAM_ACCOUNT_BYTES]);

	Ok(Address::new_from_array(programdata))
}

/// Parse an `UpgradeableLoaderState::ProgramData` account into
/// `(deployed_slot, upgrade_authority, elf_bytes)`.
pub fn parse_upgradeable_programdata_account(
	data: &[u8],
) -> Result<(u64, Option<Address>, &[u8]), LoaderError> {
	if data.len() < PROGRAMDATA_HEADER_BYTES {
		return Err(LoaderError::InvalidAccountState {
			reason: "ProgramData account is shorter than 45-byte header",
		});
	}

	let tag = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);

	if tag != UPGRADEABLE_TAG_PROGRAMDATA {
		return Err(LoaderError::InvalidAccountState {
			reason: "expected UpgradeableLoaderState::ProgramData discriminator (3)",
		});
	}

	let slot = u64::from_le_bytes([
		data[4], data[5], data[6], data[7], data[8], data[9], data[10], data[11],
	]);
	let authority = parse_bincode_option_address(data[12], &data[13..PROGRAMDATA_HEADER_BYTES])?;

	Ok((slot, authority, &data[PROGRAMDATA_HEADER_BYTES..]))
}

/// Parse an `UpgradeableLoaderState::Buffer` account into `(authority, elf_bytes)`.
pub fn parse_upgradeable_buffer_account(
	data: &[u8],
) -> Result<(Option<Address>, &[u8]), LoaderError> {
	if data.len() < BUFFER_HEADER_BYTES {
		return Err(LoaderError::InvalidAccountState {
			reason: "Buffer account is shorter than 37-byte header",
		});
	}

	let tag = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);

	if tag != UPGRADEABLE_TAG_BUFFER {
		return Err(LoaderError::InvalidAccountState {
			reason: "expected UpgradeableLoaderState::Buffer discriminator (1)",
		});
	}

	let authority = parse_bincode_option_address(data[4], &data[5..BUFFER_HEADER_BYTES])?;

	Ok((authority, &data[BUFFER_HEADER_BYTES..]))
}

/// Decoded Loader v4 account fields: `(deployed_slot, authority, status, elf_bytes)`.
pub type ParsedLoaderV4<'a> = (u64, Option<Address>, LoaderV4Status, &'a [u8]);

/// Parse a `LoaderV4State` account into
/// `(deployed_slot, authority, status, elf_bytes)`.
///
/// When `status` is [`LoaderV4Status::Finalized`], the program is immutable and
/// `authority` is returned as `None`.
pub fn parse_loader_v4_account(data: &[u8]) -> Result<ParsedLoaderV4<'_>, LoaderError> {
	if data.len() < LOADER_V4_HEADER_BYTES {
		return Err(LoaderError::InvalidAccountState {
			reason: "LoaderV4 account is shorter than 48-byte header",
		});
	}

	let slot = u64::from_le_bytes([
		data[0], data[1], data[2], data[3], data[4], data[5], data[6], data[7],
	]);
	let mut key = [0_u8; 32];
	key.copy_from_slice(&data[8..40]);
	let raw_status = u64::from_le_bytes([
		data[40], data[41], data[42], data[43], data[44], data[45], data[46], data[47],
	]);
	let status = match raw_status {
		LOADER_V4_STATUS_RETRACTED => LoaderV4Status::Retracted,
		LOADER_V4_STATUS_DEPLOYED => LoaderV4Status::Deployed,
		LOADER_V4_STATUS_FINALIZED => LoaderV4Status::Finalized,
		_ => {
			return Err(LoaderError::InvalidAccountState {
				reason: "unknown LoaderV4 status value",
			});
		}
	};
	let authority = if status == LoaderV4Status::Finalized {
		None
	} else {
		Some(Address::new_from_array(key))
	};

	Ok((slot, authority, status, &data[LOADER_V4_HEADER_BYTES..]))
}

fn parse_bincode_option_address(tag: u8, bytes: &[u8]) -> Result<Option<Address>, LoaderError> {
	match tag {
		0 => Ok(None),
		1 => {
			let mut key = [0_u8; 32];
			key.copy_from_slice(bytes);
			Ok(Some(Address::new_from_array(key)))
		}
		_ => {
			Err(LoaderError::InvalidAccountState {
				reason: "invalid bincode Option tag in loader header",
			})
		}
	}
}

/// Fetch and parse a deployed Solana program or pre-deploy buffer account over JSON-RPC.
///
/// Supports BPF Loader v2, Upgradeable BPF Loader v3 (Program + `ProgramData` and
/// Buffer accounts), and Loader v4.
///
/// # Errors
///
/// Returns [`LoaderError`] when RPC fails, the account is missing, its owner is
/// not a supported Solana loader, or the account/ELF payload is malformed.
pub fn fetch_deployed_program(
	client: &JsonRpc,
	address: &Address,
	expect_buffer: bool,
) -> Result<DeployedProgramBinary, LoaderError> {
	let address_str = address.to_string();
	let account = fetch_account_required(client, &address_str)?;

	if expect_buffer {
		if account.owner != BPF_LOADER_UPGRADEABLE {
			return Err(LoaderError::UnsupportedLoader {
				address: address_str,
				owner: account.owner,
			});
		}

		if account.executable {
			return Err(LoaderError::InvalidAccountState {
				reason: "buffer account must not be marked executable",
			});
		}

		let (authority, elf_bytes) = parse_upgradeable_buffer_account(&account.data)?;
		let elf = inspect_sbf_elf(elf_bytes)?;
		let executable_hash = executable_hash_bytes(elf_bytes);

		return Ok(DeployedProgramBinary {
			loader: ProgramLoaderKind::BpfLoaderUpgradeableBuffer,
			programdata_address: None,
			deployed_slot: None,
			upgrade_authority: authority,
			mutable: authority.is_some(),
			executable_hash,
			elf,
		});
	}

	if account.owner == BPF_LOADER_UPGRADEABLE {
		if !account.executable {
			return Err(LoaderError::InvalidAccountState {
				reason: "Upgradeable BPF program account is not executable (pass --buffer for a \
				         buffer account)",
			});
		}

		let programdata_address = parse_upgradeable_program_account(&account.data)?;
		let programdata_str = programdata_address.to_string();
		let programdata_account = fetch_account_required(client, &programdata_str)?;
		return parse_upgradeable_programdata_binary(
			programdata_address,
			&programdata_account,
			None,
		);
	}

	parse_non_upgradeable_program(&address_str, &account)
}

/// Fetch and parse a deployed Solana program from a single `finalized` bank.
///
/// For Upgradeable BPF Loader v3 programs, both the `Program` and canonical
/// `ProgramData` accounts are read atomically via `getMultipleAccounts` at
/// `finalized` commitment, matching [`crate::deploy::DeploymentPlan::verify_publication`].
///
/// # Errors
///
/// Returns [`LoaderError`] when RPC fails, the account is missing, its loader
/// state or bank slot is inconsistent, or the ELF payload is malformed.
#[cfg_attr(not(test), allow(dead_code))]
pub fn fetch_finalized_program(
	client: &JsonRpc,
	address: &Address,
) -> Result<DeployedProgramBinary, LoaderError> {
	let address_str = address.to_string();
	let loader = Address::from_str_const(BPF_LOADER_UPGRADEABLE);
	let (programdata_pda, _) = Address::find_program_address(&[address.as_ref()], &loader);
	let response = client
		.call(
			"getMultipleAccounts",
			&json!([
				[&address_str, programdata_pda.to_string()],
				{ "encoding": "base64", "commitment": "finalized" }
			]),
		)
		.map_err(|source| {
			LoaderError::Rpc {
				method: "getMultipleAccounts",
				source,
			}
		})?;
	let (slot, accounts) = parse_accounts(&response).map_err(|source| {
		LoaderError::Rpc {
			method: "getMultipleAccounts",
			source,
		}
	})?;
	let [Some(program_account), programdata_opt] = accounts.as_slice() else {
		return Err(LoaderError::AccountNotFound {
			address: address_str,
		});
	};

	if program_account.owner == BPF_LOADER_UPGRADEABLE {
		if !program_account.executable {
			return Err(LoaderError::InvalidAccountState {
				reason: "Upgradeable BPF program account is not executable",
			});
		}
		let programdata_address = parse_upgradeable_program_account(&program_account.data)?;
		let programdata_account = programdata_opt
			.as_ref()
			.filter(|_| programdata_address == programdata_pda)
			.ok_or_else(|| {
				LoaderError::AccountNotFound {
					address: programdata_address.to_string(),
				}
			})?;
		return parse_upgradeable_programdata_binary(
			programdata_address,
			programdata_account,
			Some(slot),
		);
	}

	let binary = parse_non_upgradeable_program(&address_str, program_account)?;
	if binary
		.deployed_slot
		.is_some_and(|deployed_slot| deployed_slot > slot)
	{
		return Err(LoaderError::InvalidAccountState {
			reason: "Program deployment slot is newer than finalized bank slot",
		});
	}
	Ok(binary)
}

fn parse_upgradeable_programdata_binary(
	programdata_address: Address,
	programdata_account: &crate::rehearse::report::AccountImage,
	finalized_slot: Option<u64>,
) -> Result<DeployedProgramBinary, LoaderError> {
	if programdata_account.owner != BPF_LOADER_UPGRADEABLE {
		return Err(LoaderError::UnsupportedLoader {
			address: programdata_address.to_string(),
			owner: programdata_account.owner.clone(),
		});
	}
	if programdata_account.executable {
		return Err(LoaderError::InvalidAccountState {
			reason: "ProgramData account must not be marked executable",
		});
	}
	let (deployed_slot, upgrade_authority, elf_bytes) =
		parse_upgradeable_programdata_account(&programdata_account.data)?;
	if finalized_slot.is_some_and(|slot| deployed_slot > slot) {
		return Err(LoaderError::InvalidAccountState {
			reason: "ProgramData deployment slot is newer than finalized bank slot",
		});
	}
	let elf = inspect_sbf_elf(elf_bytes)?;
	let executable_hash = executable_hash_bytes(elf_bytes);
	Ok(DeployedProgramBinary {
		loader: ProgramLoaderKind::BpfLoaderUpgradeable,
		programdata_address: Some(programdata_address),
		deployed_slot: Some(deployed_slot),
		upgrade_authority,
		mutable: upgrade_authority.is_some(),
		executable_hash,
		elf,
	})
}

fn parse_non_upgradeable_program(
	address_str: &str,
	account: &crate::rehearse::report::AccountImage,
) -> Result<DeployedProgramBinary, LoaderError> {
	match account.owner.as_str() {
		BPF_LOADER_V2 => {
			if !account.executable {
				return Err(LoaderError::InvalidAccountState {
					reason: "BPF Loader v2 program account is not executable",
				});
			}

			let elf = inspect_sbf_elf(&account.data)?;
			let executable_hash = executable_hash_bytes(&account.data);

			Ok(DeployedProgramBinary {
				loader: ProgramLoaderKind::BpfLoaderV2,
				programdata_address: None,
				deployed_slot: None,
				upgrade_authority: None,
				mutable: false,
				executable_hash,
				elf,
			})
		}
		LOADER_V4 => {
			let (deployed_slot, upgrade_authority, status, elf_bytes) =
				parse_loader_v4_account(&account.data)?;

			if status == LoaderV4Status::Retracted {
				return Err(LoaderError::InvalidAccountState {
					reason: "LoaderV4 program is retracted and not deployed",
				});
			}

			let elf = inspect_sbf_elf(elf_bytes)?;
			let executable_hash = executable_hash_bytes(elf_bytes);

			Ok(DeployedProgramBinary {
				loader: ProgramLoaderKind::LoaderV4,
				programdata_address: None,
				deployed_slot: Some(deployed_slot),
				upgrade_authority,
				mutable: status != LoaderV4Status::Finalized,
				executable_hash,
				elf,
			})
		}
		_ => {
			Err(LoaderError::UnsupportedLoader {
				address: address_str.to_owned(),
				owner: account.owner.clone(),
			})
		}
	}
}

fn fetch_account_required(
	client: &JsonRpc,
	address: &str,
) -> Result<crate::rehearse::report::AccountImage, LoaderError> {
	let response = client
		.call(
			"getAccountInfo",
			&json!([address, { "encoding": "base64", "commitment": "confirmed" }]),
		)
		.map_err(|source| {
			LoaderError::Rpc {
				method: "getAccountInfo",
				source,
			}
		})?;
	let account = parse_account_info(&response).map_err(|source| {
		LoaderError::Rpc {
			method: "getAccountInfo",
			source,
		}
	})?;

	account.ok_or_else(|| {
		LoaderError::AccountNotFound {
			address: address.to_owned(),
		}
	})
}

/// Length of an executable slice with trailing zero padding stripped.
#[must_use]
pub fn trimmed_executable_len(bytes: &[u8]) -> usize {
	bytes
		.iter()
		.rposition(|byte| *byte != 0)
		.map_or(0, |last| last + 1)
}

/// Lowercase hex SHA-256 digest of an executable slice with trailing zero bytes removed.
///
/// Matches Solana's canonical verifiable-build executable hashing semantics so a
/// zero-padded on-chain `ProgramData` / `Buffer` / `LoaderV4` account hashes the
/// same as the local `.so` artifact.
#[must_use]
pub fn executable_hash_bytes(bytes: &[u8]) -> String {
	let end = trimmed_executable_len(bytes);
	hex_encode(&Sha256::digest(&bytes[..end]))
}

/// Stream-hash a local `.so` file with trailing zero bytes removed.
///
/// # Errors
///
/// Propagates underlying filesystem read errors.
pub fn executable_hash_file(path: &Path) -> io::Result<String> {
	const HASH_CHUNK_BYTES: usize = 16_384;
	const ZERO_CHUNK: [u8; HASH_CHUNK_BYTES] = [0_u8; HASH_CHUNK_BYTES];

	let mut file = File::open(path)?;
	let mut hasher = Sha256::new();
	let mut buffer = [0_u8; HASH_CHUNK_BYTES];
	let mut pending_zeroes = 0_usize;

	loop {
		let read = file.read(&mut buffer)?;

		if read == 0 {
			break;
		}

		if let Some(last_nonzero) = buffer[..read].iter().rposition(|byte| *byte != 0) {
			while let Some(next_pending) = pending_zeroes.checked_sub(ZERO_CHUNK.len()) {
				hasher.update(ZERO_CHUNK);
				pending_zeroes = next_pending;
			}
			hasher.update(&ZERO_CHUNK[..pending_zeroes]);

			hasher.update(&buffer[..=last_nonzero]);
			pending_zeroes = read - last_nonzero - 1;
		} else {
			pending_zeroes = pending_zeroes.saturating_add(read);
		}
	}

	Ok(hex_encode(&hasher.finalize()))
}

/// Encode bytes as lowercase hexadecimal.
#[must_use]
pub fn hex_encode(bytes: &[u8]) -> String {
	const HEX: &[u8; 16] = b"0123456789abcdef";

	let mut out = String::with_capacity(bytes.len().saturating_mul(2));

	for &byte in bytes {
		out.push(HEX[usize::from(byte >> 4)] as char);
		out.push(HEX[usize::from(byte & 0x0f)] as char);
	}

	out
}

#[cfg(test)]
mod tests {
	use std::io::Write as _;
	use std::net::TcpListener;
	use std::thread;
	use std::time::Duration;

	use base64::Engine as _;

	use super::*;

	fn minimal_sbf_elf(sbpf_version: u32, machine: u16) -> Vec<u8> {
		let mut elf = vec![0_u8; 96];
		elf[0..4].copy_from_slice(&ELF_MAGIC);
		elf[4] = ELFCLASS64;
		elf[5] = ELFDATA2LSB;
		elf[18..20].copy_from_slice(&machine.to_le_bytes());
		elf[48..52].copy_from_slice(&sbpf_version.to_le_bytes());
		elf[95] = 0x95;
		elf
	}

	fn serve_rpc(responses: Vec<String>) -> (String, thread::JoinHandle<()>) {
		use std::io::BufRead as _;
		use std::io::BufReader;
		use std::net::Shutdown;

		let listener = TcpListener::bind("127.0.0.1:0").unwrap();
		let addr = listener.local_addr().unwrap();
		let handle = thread::spawn(move || {
			for body in responses {
				let (stream, _) = listener.accept().unwrap();
				let mut reader = BufReader::new(stream);
				let mut content_length = 0_usize;
				let mut line = String::new();
				while reader.read_line(&mut line).unwrap_or(0) > 0 {
					let trimmed = line.trim_end_matches(['\r', '\n']);
					if trimmed.is_empty() {
						break;
					}
					if let Some((key, value)) = trimmed.split_once(':')
						&& key.eq_ignore_ascii_case("content-length")
					{
						content_length = value.trim().parse().unwrap_or(0);
					}
					line.clear();
				}
				let mut req_body = vec![0_u8; content_length];
				let _ = reader.read_exact(&mut req_body);

				let mut stream = reader.into_inner();
				let reply = format!(
					"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
					 {}\r\nConnection: close\r\n\r\n{body}",
					body.len()
				);
				let _ = stream.write_all(reply.as_bytes());
				let _ = stream.flush();
				let _ = stream.shutdown(Shutdown::Write);
			}
		});

		(format!("http://{addr}"), handle)
	}

	fn account_json(owner: &str, executable: bool, data: &[u8]) -> String {
		let encoded = base64::engine::general_purpose::STANDARD.encode(data);
		json!({
			"jsonrpc": "2.0",
			"id": 1,
			"result": {
				"context": { "slot": 99 },
				"value": {
					"lamports": 1_000_000,
					"owner": owner,
					"executable": executable,
					"rentEpoch": 0,
					"data": [encoded, "base64"]
				}
			}
		})
		.to_string()
	}

	#[test]
	fn inspect_sbf_elf_validates_header_and_flags() {
		let elf = minimal_sbf_elf(3, EM_SBF);
		let info = inspect_sbf_elf(&elf).unwrap();
		assert_eq!(
			info,
			SbfElfInfo {
				size_bytes: 96,
				trimmed_size_bytes: 96,
				sbpf_version: 3,
				machine: EM_SBF,
			}
		);

		let bpf_v0 = minimal_sbf_elf(0, EM_BPF);
		let info_v0 = inspect_sbf_elf(&bpf_v0).unwrap();
		assert_eq!(info_v0.sbpf_version, 0);
		assert_eq!(info_v0.machine, EM_BPF);

		assert!(inspect_sbf_elf(&[]).is_err());
		assert!(inspect_sbf_elf(&[0_u8; 63]).is_err());
		let mut exact_64 = minimal_sbf_elf(3, EM_SBF)[..64].to_vec();
		exact_64[63] = 1;
		assert_eq!(inspect_sbf_elf(&exact_64).unwrap().size_bytes, 64);

		let mut bad_magic = minimal_sbf_elf(3, EM_SBF);
		bad_magic[0] = 0;
		assert!(inspect_sbf_elf(&bad_magic).is_err());

		let mut bad_class = minimal_sbf_elf(3, EM_SBF);
		bad_class[4] = 1;
		assert!(inspect_sbf_elf(&bad_class).is_err());

		let mut bad_endian = minimal_sbf_elf(3, EM_SBF);
		bad_endian[5] = 2;
		assert!(inspect_sbf_elf(&bad_endian).is_err());

		let bad_machine = minimal_sbf_elf(3, 62);
		assert!(inspect_sbf_elf(&bad_machine).is_err());
	}

	#[test]
	fn parses_upgradeable_program_programdata_buffer_and_loader_v4() {
		let programdata_addr = Address::new_from_array([7_u8; 32]);
		let authority_addr = Address::new_from_array([9_u8; 32]);
		let elf = minimal_sbf_elf(3, EM_SBF);

		let mut program_bytes = Vec::new();
		program_bytes.extend_from_slice(&UPGRADEABLE_TAG_PROGRAM.to_le_bytes());
		program_bytes.extend_from_slice(programdata_addr.as_ref());
		assert_eq!(
			parse_upgradeable_program_account(&program_bytes).unwrap(),
			programdata_addr
		);
		assert!(parse_upgradeable_program_account(&[]).is_err());
		assert!(parse_upgradeable_program_account(&[0_u8; 35]).is_err());
		let mut wrong_tag = program_bytes.clone();
		wrong_tag[0] = 1;
		assert!(parse_upgradeable_program_account(&wrong_tag).is_err());

		let mut pd_bytes = Vec::new();
		pd_bytes.extend_from_slice(&UPGRADEABLE_TAG_PROGRAMDATA.to_le_bytes());
		pd_bytes.extend_from_slice(&42_u64.to_le_bytes());
		pd_bytes.push(1);
		pd_bytes.extend_from_slice(authority_addr.as_ref());
		assert_eq!(
			parse_upgradeable_programdata_account(&pd_bytes).unwrap().2,
			&[] as &[u8]
		);
		pd_bytes.extend_from_slice(&elf);
		let (slot, auth, payload) = parse_upgradeable_programdata_account(&pd_bytes).unwrap();
		assert_eq!(slot, 42);
		assert_eq!(auth, Some(authority_addr));
		assert_eq!(payload, elf.as_slice());

		let mut frozen_pd = pd_bytes.clone();
		frozen_pd[12] = 0;
		let (_, frozen_auth, _) = parse_upgradeable_programdata_account(&frozen_pd).unwrap();
		assert_eq!(frozen_auth, None);

		let mut bad_opt = pd_bytes.clone();
		bad_opt[12] = 2;
		assert!(parse_upgradeable_programdata_account(&bad_opt).is_err());
		assert!(parse_upgradeable_programdata_account(&[]).is_err());
		assert!(parse_upgradeable_programdata_account(&[0_u8; 44]).is_err());
		let mut bad_pd_tag = pd_bytes.clone();
		bad_pd_tag[0] = 2;
		assert!(parse_upgradeable_programdata_account(&bad_pd_tag).is_err());

		let mut buf_bytes = Vec::new();
		buf_bytes.extend_from_slice(&UPGRADEABLE_TAG_BUFFER.to_le_bytes());
		buf_bytes.push(1);
		buf_bytes.extend_from_slice(authority_addr.as_ref());
		assert_eq!(
			parse_upgradeable_buffer_account(&buf_bytes).unwrap().1,
			&[] as &[u8]
		);
		buf_bytes.extend_from_slice(&elf);
		let (buf_auth, buf_payload) = parse_upgradeable_buffer_account(&buf_bytes).unwrap();
		assert_eq!(buf_auth, Some(authority_addr));
		assert_eq!(buf_payload, elf.as_slice());
		assert!(parse_upgradeable_buffer_account(&[]).is_err());
		assert!(parse_upgradeable_buffer_account(&[0_u8; 36]).is_err());
		let mut bad_buf_tag = buf_bytes.clone();
		bad_buf_tag[0] = 3;
		assert!(parse_upgradeable_buffer_account(&bad_buf_tag).is_err());

		let mut v4_bytes = Vec::new();
		v4_bytes.extend_from_slice(&123_u64.to_le_bytes());
		v4_bytes.extend_from_slice(authority_addr.as_ref());
		v4_bytes.extend_from_slice(&LOADER_V4_STATUS_DEPLOYED.to_le_bytes());
		assert_eq!(parse_loader_v4_account(&v4_bytes).unwrap().3, &[] as &[u8]);
		v4_bytes.extend_from_slice(&elf);
		let (v4_slot, v4_auth, v4_status, v4_payload) = parse_loader_v4_account(&v4_bytes).unwrap();
		assert_eq!(v4_slot, 123);
		assert_eq!(v4_auth, Some(authority_addr));
		assert_eq!(v4_status, LoaderV4Status::Deployed);
		assert_eq!(v4_payload, elf.as_slice());

		let mut v4_final = v4_bytes.clone();
		v4_final[40..48].copy_from_slice(&LOADER_V4_STATUS_FINALIZED.to_le_bytes());
		let (_, final_auth, final_status, _) = parse_loader_v4_account(&v4_final).unwrap();
		assert_eq!(final_auth, None);
		assert_eq!(final_status, LoaderV4Status::Finalized);

		let mut v4_retracted = v4_bytes.clone();
		v4_retracted[40..48].copy_from_slice(&LOADER_V4_STATUS_RETRACTED.to_le_bytes());
		let (_, _, retracted_status, _) = parse_loader_v4_account(&v4_retracted).unwrap();
		assert_eq!(retracted_status, LoaderV4Status::Retracted);

		let mut v4_invalid = v4_bytes.clone();
		v4_invalid[40..48].copy_from_slice(&9_u64.to_le_bytes());
		assert!(parse_loader_v4_account(&v4_invalid).is_err());
		assert!(parse_loader_v4_account(&[]).is_err());
		assert!(parse_loader_v4_account(&[0_u8; 47]).is_err());
	}

	#[test]
	fn executable_hash_strips_trailing_zeroes_identically_for_slices_and_files() {
		let dir = tempfile::tempdir().unwrap();
		let mut content = vec![0x7f, b'E', b'L', b'F'];
		content.extend_from_slice(&[0_u8; 40_000]);
		content.push(0x42);
		let mut padded = content.clone();
		padded.extend_from_slice(&[0_u8; 10_000]);

		let unpadded_path = dir.path().join("raw.so");
		let padded_path = dir.path().join("padded.so");
		std::fs::write(&unpadded_path, &content).unwrap();
		std::fs::write(&padded_path, &padded).unwrap();

		let from_raw = executable_hash_bytes(&content);
		let from_padded = executable_hash_bytes(&padded);
		let file_raw = executable_hash_file(&unpadded_path).unwrap();
		let file_padded = executable_hash_file(&padded_path).unwrap();

		assert_eq!(from_raw, from_padded);
		assert_eq!(from_raw, file_raw);
		assert_eq!(from_raw, file_padded);
		assert_eq!(from_raw.len(), 64);

		let all_zero_path = dir.path().join("zero.so");
		std::fs::write(&all_zero_path, [0_u8; 128]).unwrap();
		assert_eq!(
			executable_hash_file(&all_zero_path).unwrap(),
			executable_hash_bytes(&[])
		);
	}

	#[test]
	fn fetch_deployed_program_supports_all_loaders_buffers_and_errors() {
		let program_addr = Address::new_from_array([1_u8; 32]);
		let programdata_addr = Address::new_from_array([2_u8; 32]);
		let authority_addr = Address::new_from_array([3_u8; 32]);
		let elf = minimal_sbf_elf(3, EM_SBF);
		let mut padded_elf = elf.clone();
		padded_elf.extend_from_slice(&[0_u8; 64]);
		let expected_hash = executable_hash_bytes(&elf);

		// 1. Upgradeable BPF Loader v3
		let mut prog_data = Vec::new();
		prog_data.extend_from_slice(&UPGRADEABLE_TAG_PROGRAM.to_le_bytes());
		prog_data.extend_from_slice(programdata_addr.as_ref());

		let mut pd_data = Vec::new();
		pd_data.extend_from_slice(&UPGRADEABLE_TAG_PROGRAMDATA.to_le_bytes());
		pd_data.extend_from_slice(&777_u64.to_le_bytes());
		pd_data.push(1);
		pd_data.extend_from_slice(authority_addr.as_ref());
		pd_data.extend_from_slice(&padded_elf);

		let (url, handle) = serve_rpc(vec![
			account_json(BPF_LOADER_UPGRADEABLE, true, &prog_data),
			account_json(BPF_LOADER_UPGRADEABLE, false, &pd_data),
		]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		let deployed = fetch_deployed_program(&client, &program_addr, false).unwrap();
		handle.join().unwrap();
		assert_eq!(deployed.loader, ProgramLoaderKind::BpfLoaderUpgradeable);
		assert_eq!(deployed.loader.to_string(), "bpf_loader_upgradeable");
		assert_eq!(deployed.programdata_address, Some(programdata_addr));
		assert_eq!(deployed.deployed_slot, Some(777));
		assert_eq!(deployed.upgrade_authority, Some(authority_addr));
		assert!(deployed.mutable);
		assert_eq!(deployed.executable_hash, expected_hash);
		assert_eq!(deployed.elf.sbpf_version, 3);

		// 2. Buffer account
		let mut buf_data = Vec::new();
		buf_data.extend_from_slice(&UPGRADEABLE_TAG_BUFFER.to_le_bytes());
		buf_data.push(1);
		buf_data.extend_from_slice(authority_addr.as_ref());
		buf_data.extend_from_slice(&padded_elf);
		let (url, handle) = serve_rpc(vec![account_json(BPF_LOADER_UPGRADEABLE, false, &buf_data)]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		let buf = fetch_deployed_program(&client, &program_addr, true).unwrap();
		handle.join().unwrap();
		assert_eq!(buf.loader, ProgramLoaderKind::BpfLoaderUpgradeableBuffer);
		assert_eq!(buf.loader.to_string(), "bpf_loader_upgradeable_buffer");
		assert_eq!(buf.executable_hash, expected_hash);
		assert_eq!(buf.upgrade_authority, Some(authority_addr));
		assert!(buf.mutable);

		// 3. BPF Loader v2
		let (url, handle) = serve_rpc(vec![account_json(BPF_LOADER_V2, true, &padded_elf)]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		let v2 = fetch_deployed_program(&client, &program_addr, false).unwrap();
		handle.join().unwrap();
		assert_eq!(v2.loader, ProgramLoaderKind::BpfLoaderV2);
		assert_eq!(v2.loader.to_string(), "bpf_loader_v2");
		assert!(!v2.mutable);
		assert_eq!(v2.upgrade_authority, None);
		assert_eq!(v2.executable_hash, expected_hash);

		// 4. Loader v4 (deployed)
		let mut v4_data = Vec::new();
		v4_data.extend_from_slice(&999_u64.to_le_bytes());
		v4_data.extend_from_slice(authority_addr.as_ref());
		v4_data.extend_from_slice(&LOADER_V4_STATUS_DEPLOYED.to_le_bytes());
		v4_data.extend_from_slice(&padded_elf);
		let (url, handle) = serve_rpc(vec![account_json(LOADER_V4, true, &v4_data)]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		let v4 = fetch_deployed_program(&client, &program_addr, false).unwrap();
		handle.join().unwrap();
		assert_eq!(v4.loader, ProgramLoaderKind::LoaderV4);
		assert_eq!(v4.loader.to_string(), "loader_v4");
		assert_eq!(v4.deployed_slot, Some(999));
		assert!(v4.mutable);
		assert_eq!(v4.executable_hash, expected_hash);

		// 5. Error paths: missing account, wrong loader, non-executable, retracted v4, executable buffer, bad programdata owner/executable
		let null_resp =
			json!({"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":null}})
				.to_string();
		let (url, handle) = serve_rpc(vec![null_resp]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		assert!(matches!(
			fetch_deployed_program(&client, &program_addr, false),
			Err(LoaderError::AccountNotFound { .. })
		));
		handle.join().unwrap_or_else(|_| panic!("server panicked"));

		let (url, handle) = serve_rpc(vec![account_json(
			"11111111111111111111111111111111",
			true,
			&elf,
		)]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		assert!(matches!(
			fetch_deployed_program(&client, &program_addr, false),
			Err(LoaderError::UnsupportedLoader { .. })
		));
		handle.join().unwrap_or_else(|_| panic!("server panicked"));

		let (url, handle) = serve_rpc(vec![account_json(BPF_LOADER_V2, false, &elf)]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		assert!(matches!(
			fetch_deployed_program(&client, &program_addr, false),
			Err(LoaderError::InvalidAccountState { .. })
		));
		handle.join().unwrap_or_else(|_| panic!("server panicked"));

		let (url, handle) = serve_rpc(vec![account_json(
			BPF_LOADER_UPGRADEABLE,
			false,
			&prog_data,
		)]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		assert!(matches!(
			fetch_deployed_program(&client, &program_addr, false),
			Err(LoaderError::InvalidAccountState { .. })
		));
		handle.join().unwrap_or_else(|_| panic!("server panicked"));

		let (url, handle) = serve_rpc(vec![account_json(BPF_LOADER_V2, false, &buf_data)]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		assert!(matches!(
			fetch_deployed_program(&client, &program_addr, true),
			Err(LoaderError::UnsupportedLoader { .. })
		));
		handle.join().unwrap_or_else(|_| panic!("server panicked"));

		let (url, handle) = serve_rpc(vec![account_json(BPF_LOADER_UPGRADEABLE, true, &buf_data)]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		assert!(matches!(
			fetch_deployed_program(&client, &program_addr, true),
			Err(LoaderError::InvalidAccountState { .. })
		));
		handle.join().unwrap_or_else(|_| panic!("server panicked"));

		let mut v4_retracted = v4_data.clone();
		v4_retracted[40..48].copy_from_slice(&LOADER_V4_STATUS_RETRACTED.to_le_bytes());
		let (url, handle) = serve_rpc(vec![account_json(LOADER_V4, false, &v4_retracted)]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		assert!(matches!(
			fetch_deployed_program(&client, &program_addr, false),
			Err(LoaderError::InvalidAccountState { .. })
		));
		handle.join().unwrap_or_else(|_| panic!("server panicked"));

		let (url, handle) = serve_rpc(vec![
			account_json(BPF_LOADER_UPGRADEABLE, true, &prog_data),
			account_json(BPF_LOADER_V2, false, &pd_data),
		]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		assert!(matches!(
			fetch_deployed_program(&client, &program_addr, false),
			Err(LoaderError::UnsupportedLoader { .. })
		));
		handle.join().unwrap_or_else(|_| panic!("server panicked"));

		let (url, handle) = serve_rpc(vec![
			account_json(BPF_LOADER_UPGRADEABLE, true, &prog_data),
			account_json(BPF_LOADER_UPGRADEABLE, true, &pd_data),
		]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		assert!(matches!(
			fetch_deployed_program(&client, &program_addr, false),
			Err(LoaderError::InvalidAccountState { .. })
		));
		handle.join().unwrap_or_else(|_| panic!("server panicked"));

		// Malformed RPC response & unreachable RPC
		let (url, handle) = serve_rpc(vec![
			"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"value\":{\"lamports\":1}}}".to_owned(),
		]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		assert!(matches!(
			fetch_deployed_program(&client, &program_addr, false),
			Err(LoaderError::Rpc { .. })
		));
		handle.join().unwrap_or_else(|_| panic!("server panicked"));

		let closed_client = JsonRpc::new("http://127.0.0.1:1", Duration::from_millis(200), true);
		assert!(matches!(
			fetch_deployed_program(&closed_client, &program_addr, false),
			Err(LoaderError::Rpc { .. })
		));
	}

	#[test]
	fn fetch_finalized_program_handles_upgradeable_non_upgradeable_and_errors() {
		let elf = minimal_sbf_elf(3, EM_SBF);
		let expected_hash = executable_hash_bytes(&elf);
		let program_addr = Address::new_from_array([0x41; 32]);
		let loader = Address::from_str_const(BPF_LOADER_UPGRADEABLE);
		let (pd_addr, _) = Address::find_program_address(&[program_addr.as_ref()], &loader);
		let auth_addr = Address::new_from_array([0x42; 32]);

		let mut prog_data = vec![0_u8; 36];
		prog_data[0..4].copy_from_slice(&2_u32.to_le_bytes());
		prog_data[4..36].copy_from_slice(pd_addr.as_ref());

		let make_pd = |slot: u64| {
			let mut pd_data = vec![0_u8; 45 + elf.len()];
			pd_data[0..4].copy_from_slice(&3_u32.to_le_bytes());
			pd_data[4..12].copy_from_slice(&slot.to_le_bytes());
			pd_data[12] = 1;
			pd_data[13..45].copy_from_slice(auth_addr.as_ref());
			pd_data[45..].copy_from_slice(&elf);
			pd_data
		};
		let multi_json = |slot: u64, values: serde_json::Value| {
			json!({"jsonrpc":"2.0","id":1,"result":{"context":{"slot":slot},"value":values}})
				.to_string()
		};
		let acct = |owner: &str, executable: bool, data: &[u8]| {
			json!({
				"lamports": 1_000_000,
				"owner": owner,
				"executable": executable,
				"data": [base64::engine::general_purpose::STANDARD.encode(data), "base64"]
			})
		};

		// 1) Valid finalized Upgradeable program (deployed_slot <= bank slot).
		let pd_ok = make_pd(50);
		let (url, handle) = serve_rpc(vec![multi_json(
			50,
			json!([
				acct(BPF_LOADER_UPGRADEABLE, true, &prog_data),
				acct(BPF_LOADER_UPGRADEABLE, false, &pd_ok)
			]),
		)]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		let bin = fetch_finalized_program(&client, &program_addr).expect("finalized upgradeable");
		assert_eq!(bin.loader, ProgramLoaderKind::BpfLoaderUpgradeable);
		assert_eq!(bin.programdata_address, Some(pd_addr));
		assert_eq!(bin.deployed_slot, Some(50));
		assert_eq!(bin.executable_hash, expected_hash);
		handle.join().unwrap_or_else(|_| panic!("server panicked"));

		// 2) Deployed slot newer than finalized bank slot fails closed!
		let pd_future = make_pd(51);
		let (url, handle) = serve_rpc(vec![multi_json(
			50,
			json!([
				acct(BPF_LOADER_UPGRADEABLE, true, &prog_data),
				acct(BPF_LOADER_UPGRADEABLE, false, &pd_future)
			]),
		)]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		assert!(matches!(
			fetch_finalized_program(&client, &program_addr),
			Err(LoaderError::InvalidAccountState { .. })
		));
		handle.join().unwrap_or_else(|_| panic!("server panicked"));

		// 3) Missing program account, non-executable upgradeable program, missing ProgramData, and mismatched ProgramData address.
		let (url, handle) = serve_rpc(vec![multi_json(50, json!([null, null]))]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		assert!(matches!(
			fetch_finalized_program(&client, &program_addr),
			Err(LoaderError::AccountNotFound { .. })
		));
		handle.join().unwrap_or_else(|_| panic!("server panicked"));

		let (url, handle) = serve_rpc(vec![multi_json(
			50,
			json!([acct(BPF_LOADER_UPGRADEABLE, false, &prog_data), null]),
		)]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		assert!(matches!(
			fetch_finalized_program(&client, &program_addr),
			Err(LoaderError::InvalidAccountState { .. })
		));
		handle.join().unwrap_or_else(|_| panic!("server panicked"));

		let (url, handle) = serve_rpc(vec![multi_json(
			50,
			json!([acct(BPF_LOADER_UPGRADEABLE, true, &prog_data), null]),
		)]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		assert!(matches!(
			fetch_finalized_program(&client, &program_addr),
			Err(LoaderError::AccountNotFound { .. })
		));
		handle.join().unwrap_or_else(|_| panic!("server panicked"));

		let mut wrong_pd_prog = prog_data.clone();
		wrong_pd_prog[4..36].copy_from_slice(&[0xee; 32]);
		let (url, handle) = serve_rpc(vec![multi_json(
			50,
			json!([
				acct(BPF_LOADER_UPGRADEABLE, true, &wrong_pd_prog),
				acct(BPF_LOADER_UPGRADEABLE, false, &pd_ok)
			]),
		)]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		assert!(matches!(
			fetch_finalized_program(&client, &program_addr),
			Err(LoaderError::AccountNotFound { .. })
		));
		handle.join().unwrap_or_else(|_| panic!("server panicked"));

		// 4) Non-upgradeable BPF Loader v2 program fallback at finalized commitment.
		let (url, handle) = serve_rpc(vec![multi_json(
			50,
			json!([acct(BPF_LOADER_V2, true, &elf), null]),
		)]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		let v2_bin = fetch_finalized_program(&client, &program_addr).expect("finalized v2");
		assert_eq!(v2_bin.loader, ProgramLoaderKind::BpfLoaderV2);
		assert_eq!(v2_bin.deployed_slot, None);
		assert_eq!(v2_bin.executable_hash, expected_hash);
		handle.join().unwrap_or_else(|_| panic!("server panicked"));

		// 4b) LoaderV4 finalized bank slot consistency: < slot and == slot pass, > slot fails closed.
		let make_v4 = |deployed_slot: u64| {
			let mut v4 = Vec::new();
			v4.extend_from_slice(&deployed_slot.to_le_bytes());
			v4.extend_from_slice(&[0xbb; 32]);
			v4.extend_from_slice(&LOADER_V4_STATUS_DEPLOYED.to_le_bytes());
			v4.extend_from_slice(&elf);
			v4
		};
		for valid_slot in [49_u64, 50_u64] {
			let v4_data = make_v4(valid_slot);
			let (url, handle) = serve_rpc(vec![multi_json(
				50,
				json!([acct(LOADER_V4, true, &v4_data), null]),
			)]);
			let client = JsonRpc::new(&url, Duration::from_secs(5), true);
			let v4_bin =
				fetch_finalized_program(&client, &program_addr).expect("finalized v4 valid slot");
			assert_eq!(v4_bin.loader, ProgramLoaderKind::LoaderV4);
			assert_eq!(v4_bin.deployed_slot, Some(valid_slot));
			assert_eq!(v4_bin.executable_hash, expected_hash);
			handle.join().unwrap_or_else(|_| panic!("server panicked"));
		}
		let v4_future = make_v4(51);
		let (url, handle) = serve_rpc(vec![multi_json(
			50,
			json!([acct(LOADER_V4, true, &v4_future), null]),
		)]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		assert!(matches!(
			fetch_finalized_program(&client, &program_addr),
			Err(LoaderError::InvalidAccountState { .. })
		));
		handle.join().unwrap_or_else(|_| panic!("server panicked"));

		// 5) Malformed getMultipleAccounts response & unreachable RPC.
		let (url, handle) = serve_rpc(vec![
			"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}".to_owned(),
		]);
		let client = JsonRpc::new(&url, Duration::from_secs(5), true);
		assert!(matches!(
			fetch_finalized_program(&client, &program_addr),
			Err(LoaderError::Rpc { .. })
		));
		handle.join().unwrap_or_else(|_| panic!("server panicked"));

		let closed_client = JsonRpc::new("http://127.0.0.1:1", Duration::from_millis(200), true);
		assert!(matches!(
			fetch_finalized_program(&closed_client, &program_addr),
			Err(LoaderError::Rpc { .. })
		));
	}
}
