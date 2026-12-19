#![cfg(unix)]

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::process::Stdio;

use base64::Engine;
use ed25519_dalek::SigningKey;
use sha2::Digest;
use sha2::Sha256;
use tempfile::TempDir;

mod support;

const PROGRAM_ID: &str = "11111111111111111111111111111111";
const MATCHING_HASH: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn fake_verifier(temp: &TempDir) -> std::path::PathBuf {
	let path = temp.path().join("solana verify with spaces");
	let script = r#"#!/bin/sh
set -eu
if [ "${1:-}" = "--version" ]; then
  if IFS= read -r unexpected; then
    printf '%s\n' 'verifier consumed inherited stdin' >&2
    exit 91
  fi
  printf '%s\n' 'solana-verify 0.5.2'
  exit 0
fi
case " $* " in
  *" get-executable-hash "*)
    printf '%s\n' 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'
    ;;
  *" get-program-hash "*)
    printf '%s\n' "${PINA_FAKE_DEPLOYED_HASH:-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa}"
    ;;
  *" verify-from-repo "*)
    printf '%s\n' 'Program uploaded successfully.'
    ;;
  *" export-pda-tx "*)
    printf '%s\n' 'Building repository'
    printf '%s\n' "$PINA_FAKE_EXPORT_PAYLOAD"
    ;;
  *" remote submit-job "*)
    printf '%s\n' 'job submitted'
    ;;
  *" remote get-status "*)
    if [ "${PINA_FAKE_SIGNAL:-0}" = 1 ]; then
      kill -TERM $$
    fi
    printf '%s\n' 'verified'
    ;;
  *)
    printf '%s\n' 'unexpected fake invocation' >&2
    exit 9
    ;;
esac
"#;
	support::write_executable(&path, script).unwrap();
	path
}

fn create_record_and_keypair(temp: &TempDir) -> (std::path::PathBuf, std::path::PathBuf, String) {
	let bytes = vec![7_u8; 128];
	let hash = Sha256::digest(&bytes)
		.iter()
		.map(|byte| format!("{byte:02x}"))
		.collect::<String>();
	let record = temp.path().join(format!("fixture-{hash}.json"));
	let artifact = record.with_extension("so");
	let json = serde_json::json!({
		"schemaVersion": 1,
		"packageName": "fixture",
		"libraryName": "fixture",
		"executableHash": hash,
		"solanaVerifyVersion": "0.5.2",
		"build": {
			"mountPath": ".",
			"workspacePath": ".",
			"programPath": "programs/fixture",
			"libraryName": "fixture",
			"features": ["bpf-entrypoint"],
			"defaultFeatures": true,
			"cargoLockSha256": "a".repeat(64),
		},
		"source": {
			"repository": "https://github.com/pina-rs/pina",
			"revision": "0123456789abcdef0123456789abcdef01234567",
			"dirty": false,
		},
		"diagnostics": [],
	});
	fs::write(&artifact, bytes).unwrap();
	fs::write(&record, serde_json::to_vec_pretty(&json).unwrap()).unwrap();

	let keypair = temp.path().join("authority keypair.json");
	let signing_key = SigningKey::from_bytes(&[3_u8; 32]);
	let public = signing_key.verifying_key().to_bytes();
	let keypair_bytes = [signing_key.to_bytes().as_slice(), public.as_slice()].concat();
	fs::write(&keypair, serde_json::to_vec(&keypair_bytes).unwrap()).unwrap();
	fs::set_permissions(&keypair, fs::Permissions::from_mode(0o600)).unwrap();

	(record, keypair, hash)
}

fn run_check(verifier: &Path, program: &Path, deployed_hash: &str) -> std::process::Output {
	Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"--solana-verify",
			verifier.to_str().unwrap(),
			"check",
			"--program-id",
			PROGRAM_ID,
			"--cluster",
			"devnet",
			"--program",
			program.to_str().unwrap(),
		])
		.env("PINA_FAKE_DEPLOYED_HASH", deployed_hash)
		.output()
		.unwrap()
}

#[test]
fn check_uses_documented_zero_two_one_exit_codes() {
	let temp = TempDir::new().unwrap();
	let verifier = fake_verifier(&temp);
	let program = temp.path().join("program with spaces.so");
	fs::write(&program, b"program").unwrap();

	let matching = run_check(&verifier, &program, MATCHING_HASH);
	assert_eq!(matching.status.code(), Some(0));
	assert!(String::from_utf8_lossy(&matching.stdout).contains("matches"));

	let mismatch = run_check(&verifier, &program, &"b".repeat(64));
	assert_eq!(mismatch.status.code(), Some(2));
	assert!(String::from_utf8_lossy(&mismatch.stderr).contains("differ"));

	let malformed = run_check(&verifier, &program, "not-a-hash");
	assert_eq!(malformed.status.code(), Some(1));
	assert!(String::from_utf8_lossy(&malformed.stderr).contains("invalid executable hash"));
}

#[test]
fn verifier_children_never_inherit_operator_input() {
	let temp = TempDir::new().unwrap();
	let verifier = fake_verifier(&temp);
	let program = temp.path().join("program.so");
	fs::write(&program, b"program").unwrap();
	let mut child = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"--solana-verify",
			verifier.to_str().unwrap(),
			"check",
			"--program-id",
			PROGRAM_ID,
			"--cluster",
			"devnet",
			"--program",
			program.to_str().unwrap(),
		])
		.stdin(Stdio::piped())
		.stdout(Stdio::piped())
		.stderr(Stdio::piped())
		.spawn()
		.unwrap();
	child
		.stdin
		.take()
		.unwrap()
		.write_all(b"operator input must stay with Pina\n")
		.unwrap();
	let output = child.wait_with_output().unwrap();

	assert_eq!(output.status.code(), Some(0));
	assert!(!String::from_utf8_lossy(&output.stderr).contains("consumed inherited stdin"));
}

#[test]
fn non_interactive_record_refuses_before_spawning_verifier() {
	let temp = TempDir::new().unwrap();
	let verifier = temp.path().join("must not run");
	support::write_executable(
		&verifier,
		"#!/bin/sh\ntouch \"$PINA_SPAWN_MARKER\"\nexit 99\n",
	)
	.unwrap();
	let marker = temp.path().join("spawned");
	let output = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"--solana-verify",
			verifier.to_str().unwrap(),
			"record",
			"--program-id",
			PROGRAM_ID,
			"--cluster",
			"devnet",
			"--build-record",
			"missing.json",
			"--authority",
			"missing-keypair.json",
		])
		.env("PINA_SPAWN_MARKER", &marker)
		.stdin(Stdio::null())
		.output()
		.unwrap();

	assert_eq!(output.status.code(), Some(1));
	assert!(!marker.exists());
	assert!(String::from_utf8_lossy(&output.stderr).contains("requires confirmation"));
}

/// A structurally valid legacy transaction wire payload for export fixtures:
/// one 64-byte signature, a message header declaring one required signer, two
/// accounts, a blockhash, and one empty instruction.
fn valid_tx_wire(seed: u8) -> Vec<u8> {
	let mut bytes = Vec::new();
	bytes.push(1); // signature count (compact-u16, high bit clear)
	bytes.extend_from_slice(&[seed; 64]); // signature
	bytes.extend_from_slice(&[1, 0, 1]); // header: 1 required, 0 ro-signed, 1 ro-unsigned
	bytes.push(2); // two accounts
	bytes.extend_from_slice(&[seed; 64]); // two 32-byte account keys
	bytes.extend_from_slice(&[seed; 32]); // recent blockhash
	bytes.push(1); // one instruction
	bytes.push(1); // program id index
	bytes.push(0); // no accounts
	bytes.push(0); // no data
	bytes
}

#[test]
fn record_export_submit_and_status_use_the_real_process_adapter() {
	let temp = TempDir::new().unwrap();
	let verifier = fake_verifier(&temp);
	let (record, keypair, hash) = create_record_and_keypair(&temp);
	let common = ["verify", "--solana-verify", verifier.to_str().unwrap()];
	let recorded = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(common)
		.args([
			"record",
			"--program-id",
			PROGRAM_ID,
			"--cluster",
			"devnet",
			"--build-record",
			record.to_str().unwrap(),
			"--authority",
			keypair.to_str().unwrap(),
			"--yes",
		])
		.env("PINA_FAKE_DEPLOYED_HASH", &hash)
		.output()
		.unwrap();
	assert_eq!(recorded.status.code(), Some(0));
	assert!(String::from_utf8_lossy(&recorded.stdout).contains("uploaded successfully"));

	let exported_path = temp.path().join("export\n\u{1b}[31m.tx");
	let payload = base64::engine::general_purpose::STANDARD.encode(valid_tx_wire(9));
	let exported = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(common)
		.args([
			"record",
			"--program-id",
			PROGRAM_ID,
			"--cluster",
			"mainnet-beta",
			"--build-record",
			record.to_str().unwrap(),
			"--export",
			"SysvarRent111111111111111111111111111111111",
			"--output",
			exported_path.to_str().unwrap(),
			"--export-encoding",
			"base64",
		])
		.env("PINA_FAKE_DEPLOYED_HASH", &hash)
		.env("PINA_FAKE_EXPORT_PAYLOAD", &payload)
		.output()
		.unwrap();
	assert_eq!(exported.status.code(), Some(0));
	assert_eq!(fs::read_to_string(&exported_path).unwrap(), payload);
	let summary = String::from_utf8_lossy(&exported.stdout);
	assert!(summary.contains("export\\n\\u{1b}[31m.tx"));
	assert!(!summary.contains("export\n\u{1b}[31m.tx"));

	for (command, expected) in [("submit", "job submitted"), ("status", "verified")] {
		let mut process = Command::new(env!("CARGO_BIN_EXE_pina"));
		process
			.args(common)
			.arg(command)
			.args(["--program-id", PROGRAM_ID]);
		if command == "submit" {
			process.args(["--uploader", "SysvarRent111111111111111111111111111111111"]);
		}
		let output = process.output().unwrap();
		assert_eq!(output.status.code(), Some(0));
		assert!(String::from_utf8_lossy(&output.stdout).contains(expected));
	}
}

#[test]
fn missing_and_signaled_verifier_processes_are_errors() {
	let temp = TempDir::new().unwrap();
	let missing = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"--solana-verify",
			temp.path().join("missing").to_str().unwrap(),
			"status",
			"--program-id",
			PROGRAM_ID,
		])
		.output()
		.unwrap();
	assert_eq!(missing.status.code(), Some(1));
	assert!(String::from_utf8_lossy(&missing.stderr).contains("could not run"));

	let verifier = fake_verifier(&temp);
	let signaled = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"--solana-verify",
			verifier.to_str().unwrap(),
			"status",
			"--program-id",
			PROGRAM_ID,
		])
		.env("PINA_FAKE_SIGNAL", "1")
		.output()
		.unwrap();
	assert_eq!(signaled.status.code(), Some(1));
	assert!(String::from_utf8_lossy(&signaled.stderr).contains("signal"));
}

// ---------------------------------------------------------------------------
// Audit regressions (2026-09-22 deep audit, re-verified 2026-09-23)
//
// These tests assert the *secure* behavior from the audit report. They fail
// on the current tree because the finding is still live, and must pass once
// the corresponding fix lands. Run with:
//   cargo test -p pina_cli --test verification_command -- --ignored audit_sec_
// ---------------------------------------------------------------------------

/// SEC-18: the exported verification transaction is accepted by encoding and
/// length alone. Any base64/base58 line of at least 64 bytes is persisted
/// verbatim, without deserializing a Solana transaction or checking the
/// program, instruction, accounts, or absence of extra instructions. A
/// payload of repeated arbitrary bytes is not a transaction and must be
/// refused.
///
/// Fixed behavior: 128 repeated `0x09` bytes decode cleanly from base64 but
/// are not a structurally valid Solana transaction, so the export is refused
/// before anything is written.
#[test]
fn audit_sec_18_an_arbitrary_byte_payload_is_not_a_verification_transaction() {
	let temp = TempDir::new().unwrap();
	let verifier = fake_verifier(&temp);
	let (record, keypair, hash) = create_record_and_keypair(&temp);
	let exported_path = temp.path().join("audit-export.tx");
	let payload = base64::engine::general_purpose::STANDARD.encode([9_u8; 128]);

	let exported = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["verify", "--solana-verify", verifier.to_str().unwrap()])
		.args([
			"record",
			"--program-id",
			PROGRAM_ID,
			"--cluster",
			"mainnet-beta",
			"--build-record",
			record.to_str().unwrap(),
			"--export",
			"SysvarRent111111111111111111111111111111111",
			"--output",
			exported_path.to_str().unwrap(),
			"--export-encoding",
			"base64",
		])
		.env("PINA_FAKE_DEPLOYED_HASH", &hash)
		.env("PINA_FAKE_EXPORT_PAYLOAD", &payload)
		.output()
		.unwrap();

	assert_ne!(
		exported.status.code(),
		Some(0),
		"SEC-18: repeated arbitrary bytes were accepted as a verification transaction"
	);
	let stderr = String::from_utf8_lossy(&exported.stderr);
	assert!(
		stderr.to_lowercase().contains("transaction") || stderr.to_lowercase().contains("decode"),
		"the rejection must name the unparseable transaction, got: {stderr}"
	);
}

fn minimal_sbf_elf(sbpf_version: u32, payload: &[u8]) -> Vec<u8> {
	let mut bytes = vec![0u8; 64];
	bytes[0..4].copy_from_slice(b"\x7fELF");
	bytes[4] = 2; // ELFCLASS64
	bytes[5] = 1; // ELFDATA2LSB
	bytes[6] = 1; // EV_CURRENT
	bytes[18..20].copy_from_slice(&263u16.to_le_bytes()); // EM_SBPF
	bytes[48..52].copy_from_slice(&sbpf_version.to_le_bytes());
	bytes.extend_from_slice(payload);
	bytes
}

fn spawn_mock_rpc(accounts: std::collections::HashMap<String, (String, bool, Vec<u8>)>) -> String {
	use std::io::BufRead;
	use std::io::BufReader;
	use std::io::Read;
	use std::net::TcpListener;

	let listener = TcpListener::bind("127.0.0.1:0").unwrap();
	let port = listener.local_addr().unwrap().port();

	std::thread::spawn(move || {
		for stream in listener.incoming().flatten() {
			let mut reader = BufReader::new(stream);
			let mut content_length = 0usize;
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

			let mut body = vec![0u8; content_length];
			if reader.read_exact(&mut body).is_err() {
				continue;
			}
			let req: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
			let id = req["id"].clone();
			let pubkey = req["params"][0].as_str().unwrap_or_default();
			let value = if let Some((owner, executable, data)) = accounts.get(pubkey) {
				let encoded = base64::engine::general_purpose::STANDARD.encode(data);
				serde_json::json!({
					"data": [encoded, "base64"],
					"executable": executable,
					"lamports": 1_000_000,
					"owner": owner,
					"rentEpoch": 0,
					"space": data.len(),
				})
			} else {
				serde_json::Value::Null
			};
			let response_json = serde_json::json!({
				"jsonrpc": "2.0",
				"id": id,
				"result": {
					"context": { "slot": 100 },
					"value": value,
				}
			})
			.to_string();
			let http = format!(
				"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
				 {}\r\nConnection: close\r\n\r\n{}",
				response_json.len(),
				response_json
			);
			let mut stream = reader.into_inner();
			let _ = stream.write_all(http.as_bytes());
			let _ = stream.flush();
			let _ = stream.shutdown(std::net::Shutdown::Write);
		}
	});

	format!("http://127.0.0.1:{port}")
}

#[test]
fn native_check_verifies_programs_buffers_json_and_legacy_conflict() {
	let temp = TempDir::new().unwrap();
	let elf = minimal_sbf_elf(3, b"pina-native-verify-payload");
	let mut padded_elf = elf.clone();
	padded_elf.extend_from_slice(&[0u8; 64]);

	let local_match = temp.path().join("match.so");
	let local_mismatch = temp.path().join("mismatch.so");
	let local_bad = temp.path().join("bad.so");
	fs::write(&local_match, &elf).unwrap();
	fs::write(&local_mismatch, minimal_sbf_elf(3, b"different-payload")).unwrap();
	fs::write(&local_bad, b"not-an-elf").unwrap();

	let program_addr = "SysvarC1ock11111111111111111111111111111111";
	let programdata_addr = "SysvarRent111111111111111111111111111111111";
	let buffer_addr = "SysvarS1otHashes111111111111111111111111111";
	let authority_bytes = [7u8; 32];
	let programdata_bytes = bs58::decode(programdata_addr).into_vec().unwrap();

	let mut program_account = Vec::with_capacity(36);
	program_account.extend_from_slice(&2u32.to_le_bytes());
	program_account.extend_from_slice(&programdata_bytes);

	let mut programdata_account = Vec::with_capacity(45 + padded_elf.len());
	programdata_account.extend_from_slice(&3u32.to_le_bytes());
	programdata_account.extend_from_slice(&999u64.to_le_bytes());
	programdata_account.push(1);
	programdata_account.extend_from_slice(&authority_bytes);
	programdata_account.extend_from_slice(&padded_elf);

	let mut buffer_account = Vec::with_capacity(37 + padded_elf.len());
	buffer_account.extend_from_slice(&1u32.to_le_bytes());
	buffer_account.push(1);
	buffer_account.extend_from_slice(&authority_bytes);
	buffer_account.extend_from_slice(&padded_elf);

	let loader = "BPFLoaderUpgradeab1e11111111111111111111111".to_owned();
	let mut accounts = std::collections::HashMap::new();
	accounts.insert(
		program_addr.to_owned(),
		(loader.clone(), true, program_account),
	);
	accounts.insert(
		programdata_addr.to_owned(),
		(loader.clone(), false, programdata_account),
	);
	accounts.insert(buffer_addr.to_owned(), (loader, false, buffer_account));

	let rpc_url = spawn_mock_rpc(accounts);

	let matched = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"check",
			"--program-id",
			program_addr,
			"--cluster",
			&rpc_url,
			"--program",
			local_match.to_str().unwrap(),
		])
		.output()
		.unwrap();
	assert_eq!(matched.status.code(), Some(0));
	let stdout = String::from_utf8_lossy(&matched.stdout);
	assert!(stdout.contains("Program executable matches"), "{stdout}");
	assert!(stdout.contains("SBPF      v3"), "{stdout}");
	assert!(stdout.contains("Slot      999"), "{stdout}");

	let matched_json = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"check",
			"--program-id",
			program_addr,
			"--cluster",
			&rpc_url,
			"--program",
			local_match.to_str().unwrap(),
			"--json",
		])
		.output()
		.unwrap();
	assert_eq!(matched_json.status.code(), Some(0));
	let parsed: serde_json::Value = serde_json::from_slice(&matched_json.stdout).unwrap();
	assert_eq!(parsed["schemaVersion"], "1.0.0");
	assert_eq!(parsed["matched"], true);
	assert_eq!(parsed["loader"], "bpf_loader_upgradeable");
	assert_eq!(parsed["deployedSlot"], 999);

	let mismatch_text = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"check",
			"--program-id",
			program_addr,
			"--cluster",
			&rpc_url,
			"--program",
			local_mismatch.to_str().unwrap(),
		])
		.output()
		.unwrap();
	assert_eq!(mismatch_text.status.code(), Some(2));
	assert!(String::from_utf8_lossy(&mismatch_text.stderr).contains("Program executables differ"));

	let mismatch_json = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"check",
			"--program-id",
			program_addr,
			"--cluster",
			&rpc_url,
			"--program",
			local_mismatch.to_str().unwrap(),
			"--json",
		])
		.output()
		.unwrap();
	assert_eq!(mismatch_json.status.code(), Some(2));
	let parsed_mismatch: serde_json::Value = serde_json::from_slice(&mismatch_json.stdout).unwrap();
	assert_eq!(parsed_mismatch["matched"], false);

	let buffer_match = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"check",
			"--buffer",
			buffer_addr,
			"--cluster",
			&rpc_url,
			"--program",
			local_match.to_str().unwrap(),
		])
		.output()
		.unwrap();
	assert_eq!(buffer_match.status.code(), Some(0));
	assert!(String::from_utf8_lossy(&buffer_match.stdout).contains("Buffer executable matches"));

	let bad_elf = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"check",
			"--program-id",
			program_addr,
			"--cluster",
			&rpc_url,
			"--program",
			local_bad.to_str().unwrap(),
		])
		.output()
		.unwrap();
	assert_eq!(bad_elf.status.code(), Some(1));
	assert!(String::from_utf8_lossy(&bad_elf.stderr).contains("invalid local SBF executable"));

	// Send a truncated-body probe to confirm the mock server recovers and serves subsequent requests.
	let endpoint = rpc_url.trim_start_matches("http://");
	let mut truncated = std::net::TcpStream::connect(endpoint).unwrap();
	truncated
		.write_all(b"POST / HTTP/1.1\r\nHost: localhost\r\nContent-Length: 50\r\n\r\nshort")
		.unwrap();
	drop(truncated);

	let missing_addr = solana_address::Address::new_from_array([99_u8; 32]).to_string();
	let missing_account = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"check",
			"--program-id",
			&missing_addr,
			"--cluster",
			&rpc_url,
			"--program",
			local_match.to_str().unwrap(),
		])
		.output()
		.unwrap();
	assert_eq!(missing_account.status.code(), Some(1));
	assert!(String::from_utf8_lossy(&missing_account.stderr).contains("not found"));

	let verifier = fake_verifier(&temp);
	let legacy_conflict = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"--solana-verify",
			verifier.to_str().unwrap(),
			"check",
			"--program-id",
			program_addr,
			"--cluster",
			&rpc_url,
			"--program",
			local_match.to_str().unwrap(),
			"--json",
		])
		.output()
		.unwrap();
	assert_eq!(legacy_conflict.status.code(), Some(1));
	assert!(
		String::from_utf8_lossy(&legacy_conflict.stderr)
			.contains("--buffer and --json require Pina's native verifier")
	);
}

#[test]
fn verify_schema_prints_lists_and_enforces_exact_versions() {
	let listed = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["verify", "schema", "--list"])
		.output()
		.unwrap();
	assert_eq!(listed.status.code(), Some(0));
	let list_stdout = String::from_utf8_lossy(&listed.stdout);
	assert!(list_stdout.contains("verdict"));
	assert!(list_stdout.contains("build-record"));
	assert!(list_stdout.contains("toolchain-catalog"));
	assert!(list_stdout.contains("build-audit"));

	let verdict = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["verify", "schema", "verdict", "--version", "1.0.0"])
		.output()
		.unwrap();
	assert_eq!(verdict.status.code(), Some(0));
	let parsed: serde_json::Value = serde_json::from_slice(&verdict.stdout).unwrap();
	assert_eq!(
		parsed["$id"],
		"https://pina.rs/schemas/verify/v1/verdict.schema.json"
	);

	let unsupported_major = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["verify", "schema", "verdict", "--version", "2.0.0"])
		.output()
		.unwrap();
	assert_eq!(unsupported_major.status.code(), Some(1));
	assert!(String::from_utf8_lossy(&unsupported_major.stderr).contains("unsupported"));

	let unknown_doc = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["verify", "schema", "nonexistent"])
		.output()
		.unwrap();
	assert_eq!(unknown_doc.status.code(), Some(1));
	assert!(String::from_utf8_lossy(&unknown_doc.stderr).contains("unknown verification schema"));
}

#[test]
fn verify_audit_build_reports_text_json_and_errors() {
	let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
		.parent()
		.unwrap()
		.parent()
		.unwrap();
	let counter_dir = workspace_root.join("examples/counter_program");

	let text_out = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"audit-build",
			"--project",
			counter_dir.to_str().unwrap(),
		])
		.output()
		.unwrap();
	assert_eq!(text_out.status.code(), Some(0));
	let stdout = String::from_utf8_lossy(&text_out.stdout);
	assert!(stdout.contains("Build-time attack surface audit: counter_program"));
	assert!(stdout.contains("pina_macros"));

	let json_out = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"audit-build",
			"--project",
			counter_dir.to_str().unwrap(),
			"--json",
		])
		.output()
		.unwrap();
	assert_eq!(json_out.status.code(), Some(0));
	let report: serde_json::Value = serde_json::from_slice(&json_out.stdout).unwrap();
	assert_eq!(
		report["$schema"],
		"https://pina.rs/schemas/verify/v1/build-audit.schema.json"
	);
	assert_eq!(report["schemaVersion"], "1.0.0");
	assert_eq!(report["packageName"], "counter_program");

	let missing = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"audit-build",
			"--project",
			"/nonexistent/pina/dir",
		])
		.output()
		.unwrap();
	assert_eq!(missing.status.code(), Some(1));
	assert!(String::from_utf8_lossy(&missing.stderr).contains("Error"));
}

#[test]
fn verify_toolchains_renders_text_json_and_validates_custom_catalog() {
	let text_out = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["verify", "toolchains"])
		.output()
		.unwrap();
	assert_eq!(text_out.status.code(), Some(0));
	let text = String::from_utf8_lossy(&text_out.stdout);
	assert!(text.contains("Pina SBF Verified Toolchain Catalog (schema v1.0.0)"));
	assert!(text.contains("v1.58"));
	assert!(text.contains("agave 4.4.2"));

	let json_out = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["verify", "toolchains", "--json"])
		.output()
		.unwrap();
	assert_eq!(json_out.status.code(), Some(0));
	let catalog: serde_json::Value = serde_json::from_slice(&json_out.stdout).unwrap();
	assert_eq!(
		catalog["$schema"],
		"https://pina.rs/schemas/verify/v1/toolchain-catalog.schema.json"
	);
	assert_eq!(catalog["schemaVersion"], "1.0.0");
	assert_eq!(catalog["defaultPlatformTools"], "v1.58");

	let temp = TempDir::new().unwrap();
	let custom = temp.path().join("custom.json");
	fs::write(&custom, &json_out.stdout).unwrap();
	let custom_out = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"toolchains",
			"--catalog",
			custom.to_str().unwrap(),
			"--json",
		])
		.output()
		.unwrap();
	assert_eq!(custom_out.status.code(), Some(0));

	let bad = temp.path().join("bad.json");
	fs::write(&bad, r#"{"schemaVersion":"2.0.0"}"#).unwrap();
	let bad_out = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["verify", "toolchains", "--catalog", bad.to_str().unwrap()])
		.output()
		.unwrap();
	assert_eq!(bad_out.status.code(), Some(1));
	assert!(String::from_utf8_lossy(&bad_out.stderr).contains("Error"));
}

#[test]
fn native_record_submit_and_status_cli_work_without_solana_verify() {
	use std::io::BufRead as _;
	use std::io::BufReader;
	use std::io::Read as _;
	use std::net::TcpListener;
	use std::thread;

	fn spawn_mock(responses: Vec<(u16, String)>) -> (String, thread::JoinHandle<()>) {
		let listener = TcpListener::bind("127.0.0.1:0").unwrap();
		listener.set_nonblocking(true).unwrap();
		let port = listener.local_addr().unwrap().port();
		let handle = thread::spawn(move || {
			for (status, body) in responses {
				let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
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
								"mock HTTP server timed out waiting for request"
							);
							thread::sleep(std::time::Duration::from_millis(5));
						}
					}
				};
				let mut reader = BufReader::new(stream.try_clone().unwrap());
				let mut line = String::new();
				reader.read_line(&mut line).unwrap();
				let mut cl = 0_usize;
				loop {
					line.clear();
					reader.read_line(&mut line).unwrap();
					if line == "\r\n" || line.is_empty() {
						break;
					}
					if let Some(rest) = line.to_ascii_lowercase().strip_prefix("content-length:") {
						cl = rest.trim().parse().unwrap_or(0);
					}
				}
				if cl > 0 {
					let mut req = vec![0_u8; cl];
					reader.read_exact(&mut req).unwrap();
				}
				let reason = if status < 300 { "OK" } else { "Error" };
				let reply = format!(
					"HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
					body.len()
				);
				stream.write_all(reply.as_bytes()).unwrap();
				stream.flush().unwrap();
			}
		});
		(format!("http://127.0.0.1:{port}"), handle)
	}

	let temp = TempDir::new().unwrap();
	let mut elf = vec![0_u8; 96];
	elf[0..4].copy_from_slice(b"\x7fELF");
	elf[4] = 2;
	elf[5] = 1;
	elf[18..20].copy_from_slice(&263_u16.to_le_bytes());
	elf[48..52].copy_from_slice(&3_u32.to_le_bytes());
	elf[64] = 0x77;
	let hash = Sha256::digest(&elf[..65])
		.iter()
		.map(|b| format!("{b:02x}"))
		.collect::<String>();

	let record_path = temp.path().join(format!("fixture-{hash}.json"));
	fs::write(record_path.with_extension("so"), &elf).unwrap();
	let record_json = serde_json::json!({
		"schemaVersion": 1,
		"packageName": "fixture",
		"libraryName": "fixture",
		"executableHash": hash,
		"solanaVerifyVersion": "0.5.2",
		"build": {
			"mountPath": ".",
			"workspacePath": ".",
			"programPath": "programs/fixture",
			"libraryName": "fixture",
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
	fs::write(&record_path, serde_json::to_vec(&record_json).unwrap()).unwrap();

	let sk = SigningKey::from_bytes(&[9_u8; 32]);
	let pk = sk.verifying_key().to_bytes();
	let kp_path = temp.path().join("auth.json");
	fs::write(
		&kp_path,
		serde_json::to_vec(&[sk.to_bytes().as_slice(), pk.as_slice()].concat()).unwrap(),
	)
	.unwrap();
	fs::set_permissions(&kp_path, fs::Permissions::from_mode(0o600)).unwrap();
	let auth_str = bs58::encode(&pk).into_string();

	let prog_id = bs58::encode([7_u8; 32]).into_string();
	let pd_bytes = [2_u32.to_le_bytes().as_slice(), &[8_u8; 32]].concat();
	let mut pd_data = Vec::new();
	pd_data.extend_from_slice(&3_u32.to_le_bytes());
	pd_data.extend_from_slice(&123_u64.to_le_bytes());
	pd_data.push(1);
	pd_data.extend_from_slice(&pk);
	pd_data.extend_from_slice(&elf);
	let prog_rpc = serde_json::json!({
		"jsonrpc": "2.0", "id": 1,
		"result": { "context": { "slot": 1 }, "value": {
			"lamports": 1, "owner": "BPFLoaderUpgradeab1e11111111111111111111111",
			"executable": true, "rentEpoch": 0,
			"data": [base64::engine::general_purpose::STANDARD.encode(&pd_bytes), "base64"]
		}}
	})
	.to_string();
	let pd_rpc = serde_json::json!({
		"jsonrpc": "2.0", "id": 2,
		"result": { "context": { "slot": 1 }, "value": {
			"lamports": 1, "owner": "BPFLoaderUpgradeab1e11111111111111111111111",
			"executable": false, "rentEpoch": 0,
			"data": [base64::engine::general_purpose::STANDARD.encode(&pd_data), "base64"]
		}}
	})
	.to_string();
	let null_rpc =
		serde_json::json!({ "jsonrpc": "2.0", "id": 3, "result": { "context": { "slot": 1 }, "value": null } })
			.to_string();
	let rent_rpc =
		serde_json::json!({ "jsonrpc": "2.0", "id": 4, "result": 2_000_000_u64 }).to_string();
	let bh_rpc = serde_json::json!({
		"jsonrpc": "2.0", "id": 5,
		"result": { "context": { "slot": 1 }, "value": { "blockhash": bs58::encode([5_u8; 32]).into_string(), "lastValidBlockHeight": 10 } }
	})
	.to_string();

	// 1. Native PMP --export --json + text mode with --export-encoding base58.
	let tx_out_1 = temp.path().join("tx1.b64");
	let tx_out_2 = temp.path().join("tx2.b58");
	let (rpc_url, handle) = spawn_mock(vec![
		(200, prog_rpc.clone()),
		(200, pd_rpc.clone()),
		(200, null_rpc.clone()),
		(200, rent_rpc.clone()),
		(200, bh_rpc.clone()),
		(200, prog_rpc),
		(200, pd_rpc),
		(200, null_rpc),
		(200, rent_rpc),
		(200, bh_rpc),
	]);
	let exp_json = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"record",
			"--program-id",
			&prog_id,
			"--cluster",
			&rpc_url,
			"--build-record",
			record_path.to_str().unwrap(),
			"--export",
			&auth_str,
			"--output",
			tx_out_1.to_str().unwrap(),
			"--json",
		])
		.output()
		.unwrap();
	assert_eq!(
		exp_json.status.code(),
		Some(0),
		"stderr: {}",
		String::from_utf8_lossy(&exp_json.stderr)
	);
	let parsed: serde_json::Value = serde_json::from_slice(&exp_json.stdout).unwrap();
	assert_eq!(parsed["backend"], "pmp");
	assert_eq!(parsed["canonical"], true);
	assert!(tx_out_1.is_file());

	let exp_text = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"record",
			"--program-id",
			&prog_id,
			"--cluster",
			&rpc_url,
			"--build-record",
			record_path.to_str().unwrap(),
			"--authority",
			kp_path.to_str().unwrap(),
			"--compat",
			"pmp",
			"--non-canonical",
			"--export",
			"--output",
			tx_out_2.to_str().unwrap(),
			"--export-encoding",
			"base58",
		])
		.output()
		.unwrap();
	assert_eq!(exp_text.status.code(), Some(0));
	assert!(
		String::from_utf8_lossy(&exp_text.stdout).contains("Exported verification transaction")
	);
	handle.join().unwrap();

	// 2. Native record errors: bad cluster, bad compat, non-interactive missing --yes.
	let bad_compat = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"record",
			"--program-id",
			&prog_id,
			"--cluster",
			"devnet",
			"--build-record",
			record_path.to_str().unwrap(),
			"--authority",
			kp_path.to_str().unwrap(),
			"--compat",
			"invalid",
			"--yes",
		])
		.output()
		.unwrap();
	assert_eq!(bad_compat.status.code(), Some(1));
	assert!(String::from_utf8_lossy(&bad_compat.stderr).contains("unsupported anchor backend"));

	let bad_cluster = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"record",
			"--program-id",
			&prog_id,
			"--cluster",
			"ftp://bad",
			"--build-record",
			record_path.to_str().unwrap(),
			"--authority",
			kp_path.to_str().unwrap(),
			"--yes",
		])
		.output()
		.unwrap();
	assert_eq!(bad_cluster.status.code(), Some(1));

	let no_yes = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"record",
			"--program-id",
			&prog_id,
			"--cluster",
			"devnet",
			"--build-record",
			record_path.to_str().unwrap(),
			"--authority",
			kp_path.to_str().unwrap(),
		])
		.stdin(Stdio::null())
		.output()
		.unwrap();
	assert_eq!(no_yes.status.code(), Some(1));
	assert!(String::from_utf8_lossy(&no_yes.stderr).contains("requires confirmation"));

	// 3. Native submit & status HTTP (text, JSON, and error paths).
	let (api_url, api_handle) = spawn_mock(vec![
		(200, r#"{"request_id":"req-1"}"#.to_owned()),
		(200, r#"{"request_id":"req-2"}"#.to_owned()),
		(500, r#"{"error":"submit failed"}"#.to_owned()),
		(200, r#"{"is_verified":true,"message":"ok"}"#.to_owned()),
		(
			200,
			r#"{"is_verified":false,"message":"pending"}"#.to_owned(),
		),
		(500, r#"{"error":"status failed"}"#.to_owned()),
	]);
	let sub_text = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"submit",
			"--program-id",
			&prog_id,
			"--uploader",
			&auth_str,
			"--remote-url",
			&api_url,
		])
		.output()
		.unwrap();
	assert_eq!(sub_text.status.code(), Some(0));
	assert!(String::from_utf8_lossy(&sub_text.stdout).contains("req-1"));

	let sub_json = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"submit",
			"--program-id",
			&prog_id,
			"--uploader",
			&auth_str,
			"--remote-url",
			&api_url,
			"--json",
		])
		.output()
		.unwrap();
	assert_eq!(sub_json.status.code(), Some(0));
	let sub_val: serde_json::Value = serde_json::from_slice(&sub_json.stdout).unwrap();
	assert_eq!(sub_val["body"]["request_id"], "req-2");

	let sub_err = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"submit",
			"--program-id",
			&prog_id,
			"--uploader",
			&auth_str,
			"--remote-url",
			&api_url,
		])
		.output()
		.unwrap();
	assert_eq!(sub_err.status.code(), Some(1));

	let sub_bad_cluster = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"submit",
			"--program-id",
			&prog_id,
			"--uploader",
			&auth_str,
			"--cluster",
			"ftp://bad",
		])
		.output()
		.unwrap();
	assert_eq!(sub_bad_cluster.status.code(), Some(1));

	let st_text = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"status",
			"--program-id",
			&prog_id,
			"--remote-url",
			&api_url,
		])
		.output()
		.unwrap();
	assert_eq!(st_text.status.code(), Some(0));
	assert!(String::from_utf8_lossy(&st_text.stdout).contains("VERIFIED"));

	let st_json = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"status",
			"--program-id",
			&prog_id,
			"--remote-url",
			&api_url,
			"--json",
		])
		.output()
		.unwrap();
	assert_eq!(st_json.status.code(), Some(0));
	let st_val: serde_json::Value = serde_json::from_slice(&st_json.stdout).unwrap();
	assert_eq!(st_val["isVerified"], false);

	let st_err = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"status",
			"--program-id",
			&prog_id,
			"--remote-url",
			&api_url,
		])
		.output()
		.unwrap();
	assert_eq!(st_err.status.code(), Some(1));

	let st_bad_cluster = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"status",
			"--program-id",
			&prog_id,
			"--cluster",
			"ftp://bad",
		])
		.output()
		.unwrap();
	assert_eq!(st_bad_cluster.status.code(), Some(1));

	let native_rec_err = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"record",
			"--program-id",
			"not-a-valid-program-id",
			"--cluster",
			"localnet",
			"--build-record",
			record_path.to_str().unwrap(),
			"--authority",
			kp_path.to_str().unwrap(),
			"--yes",
		])
		.output()
		.unwrap();
	assert_eq!(native_rec_err.status.code(), Some(1));

	// Valid plan that fails during `execute_native_record` (unreachable loopback RPC).
	let closed_listener = TcpListener::bind("127.0.0.1:0").unwrap();
	let closed_port = closed_listener.local_addr().unwrap().port();
	drop(closed_listener);
	let native_exec_err = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"record",
			"--program-id",
			&prog_id,
			"--cluster",
			&format!("http://127.0.0.1:{closed_port}"),
			"--build-record",
			record_path.to_str().unwrap(),
			"--authority",
			kp_path.to_str().unwrap(),
			"--yes",
		])
		.output()
		.unwrap();
	assert_eq!(native_exec_err.status.code(), Some(1));

	let legacy_record_native_flag = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"--solana-verify",
			"solana-verify-definitely-missing-binary",
			"record",
			"--program-id",
			&prog_id,
			"--cluster",
			"devnet",
			"--build-record",
			record_path.to_str().unwrap(),
			"--authority",
			kp_path.to_str().unwrap(),
			"--non-canonical",
			"--yes",
		])
		.output()
		.unwrap();
	assert_eq!(legacy_record_native_flag.status.code(), Some(1));
	assert!(
		String::from_utf8_lossy(&legacy_record_native_flag.stderr)
			.contains("require Pina's native verifier")
	);

	let legacy_submit_devnet = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"--solana-verify",
			"solana-verify-definitely-missing-binary",
			"submit",
			"--program-id",
			&prog_id,
			"--uploader",
			&prog_id,
			"--cluster",
			"devnet",
		])
		.output()
		.unwrap();
	assert_eq!(legacy_submit_devnet.status.code(), Some(1));
	assert!(
		String::from_utf8_lossy(&legacy_submit_devnet.stderr)
			.contains("require Pina's native verifier")
	);

	let legacy_status_json = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"--solana-verify",
			"solana-verify-definitely-missing-binary",
			"status",
			"--program-id",
			&prog_id,
			"--json",
		])
		.output()
		.unwrap();
	assert_eq!(legacy_status_json.status.code(), Some(1));
	assert!(
		String::from_utf8_lossy(&legacy_status_json.stderr)
			.contains("require Pina's native verifier")
	);

	let legacy_submit_err = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"--solana-verify",
			"solana-verify-definitely-missing-binary",
			"submit",
			"--program-id",
			&prog_id,
			"--uploader",
			&prog_id,
		])
		.output()
		.unwrap();
	assert_eq!(legacy_submit_err.status.code(), Some(1));

	api_handle.join().unwrap();
}

#[test]
fn verify_program_cli_emits_verdict_vsa_and_documented_exit_codes() {
	use std::io::BufRead as _;
	use std::io::BufReader;
	use std::io::Read as _;
	use std::net::TcpListener;
	use std::thread;

	fn spawn_rpc(responses: Vec<String>) -> (String, thread::JoinHandle<()>) {
		let listener = TcpListener::bind("127.0.0.1:0").unwrap();
		listener.set_nonblocking(true).unwrap();
		let port = listener.local_addr().unwrap().port();
		let handle = thread::spawn(move || {
			for body in responses {
				let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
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
								"mock RPC timed out waiting for request"
							);
							thread::sleep(std::time::Duration::from_millis(5));
						}
					}
				};
				let mut reader = BufReader::new(stream.try_clone().unwrap());
				let mut line = String::new();
				reader.read_line(&mut line).unwrap();
				let mut cl = 0_usize;
				loop {
					line.clear();
					reader.read_line(&mut line).unwrap();
					if line == "\r\n" || line.is_empty() {
						break;
					}
					if let Some(rest) = line.to_ascii_lowercase().strip_prefix("content-length:") {
						cl = rest.trim().parse().unwrap_or(0);
					}
				}
				if cl > 0 {
					let mut req = vec![0_u8; cl];
					reader.read_exact(&mut req).unwrap();
				}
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

	let temp = TempDir::new().unwrap();
	let mut elf = vec![0_u8; 96];
	elf[0..4].copy_from_slice(b"\x7fELF");
	elf[4] = 2;
	elf[5] = 1;
	elf[18..20].copy_from_slice(&263_u16.to_le_bytes());
	elf[48..52].copy_from_slice(&3_u32.to_le_bytes());
	elf[64] = 0x51;
	let hash = Sha256::digest(&elf[..65])
		.iter()
		.map(|b| format!("{b:02x}"))
		.collect::<String>();

	let prog_id = bs58::encode([15_u8; 32]).into_string();
	let buf_id = bs58::encode([16_u8; 32]).into_string();

	let v2_prog_rpc = serde_json::json!({
		"jsonrpc": "2.0", "id": 1,
		"result": { "context": { "slot": 1 }, "value": {
			"lamports": 1, "owner": "BPFLoader2111111111111111111111111111111111",
			"executable": true, "rentEpoch": 0,
			"data": [base64::engine::general_purpose::STANDARD.encode(&elf), "base64"]
		}}
	})
	.to_string();
	let mut buf_data = vec![0_u8; 37 + elf.len()];
	buf_data[0..4].copy_from_slice(&1_u32.to_le_bytes()); // UpgradeableLoaderState::Buffer
	buf_data[4] = 0; // immutable buffer (no authority)
	buf_data[37..].copy_from_slice(&elf);
	let buf_rpc = serde_json::json!({
		"jsonrpc": "2.0", "id": 1,
		"result": { "context": { "slot": 1 }, "value": {
			"lamports": 1, "owner": "BPFLoaderUpgradeab1e11111111111111111111111",
			"executable": false, "rentEpoch": 0,
			"data": [base64::engine::general_purpose::STANDARD.encode(&buf_data), "base64"]
		}}
	})
	.to_string();
	let null_rpc = serde_json::json!({
		"jsonrpc": "2.0", "id": 2,
		"result": { "context": { "slot": 1 }, "value": null }
	})
	.to_string();

	let make_att = |name: &str, attested_hash: &str| {
		let path = temp.path().join(name);
		let doc = serde_json::json!({
			"$schema": "https://pina.rs/schemas/verify/v2/build-record.schema.json",
			"schemaVersion": "2.0.0",
			"_type": "https://in-toto.io/Statement/v1",
			"subject": [{ "name": "demo.so", "digest": { "sha256": attested_hash } }],
			"predicateType": "https://pina.rs/provenance/solana-sbf/v1",
			"predicate": {
				"buildType": "https://pina.rs/build-types/solana-sbf/v1",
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
			"executableHash": attested_hash,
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
		});
		fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
		path
	};
	let matching_att = make_att("match.json", &hash);
	let mismatch_att = make_att("mismatch.json", &"f".repeat(64));

	let sk = SigningKey::from_bytes(&[12_u8; 32]);
	let pk = sk.verifying_key().to_bytes();
	let kp_path = temp.path().join("vsa-signer.json");
	let kp_bytes = [sk.to_bytes().as_slice(), pk.as_slice()].concat();
	fs::write(&kp_path, serde_json::to_vec(&kp_bytes).unwrap()).unwrap();
	fs::set_permissions(&kp_path, fs::Permissions::from_mode(0o600)).unwrap();

	let (rpc_url, handle) = spawn_rpc(vec![
		// 1. JSON attestation match -> exit 0
		v2_prog_rpc.clone(),
		null_rpc.clone(),
		// 2. Text inspect mode -> exit 0
		v2_prog_rpc.clone(),
		null_rpc.clone(),
		// 3. Buffer target unverified -> exit 3
		buf_rpc,
		null_rpc.clone(),
		// 4. Attestation mismatch + signed VSA -> exit 2
		v2_prog_rpc,
		null_rpc,
	]);

	// 1. JSON mode, matching attestation -> exit 0
	let out_json = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"program",
			&prog_id,
			"--cluster",
			&rpc_url,
			"--mode",
			"attestation",
			"--attestation",
			matching_att.to_str().unwrap(),
			"--json",
		])
		.output()
		.unwrap();
	assert_eq!(
		out_json.status.code(),
		Some(0),
		"stderr: {}",
		String::from_utf8_lossy(&out_json.stderr)
	);
	let verdict_val: serde_json::Value = serde_json::from_slice(&out_json.stdout).unwrap();
	assert_eq!(verdict_val["schemaVersion"], "1.0.0");
	assert_eq!(verdict_val["overall"], "partially_verified");
	assert_eq!(
		verdict_val["independentReproduction"]["requiresPina"],
		false
	);

	// 2. Text mode, inspect -> exit 0
	let out_text = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"program",
			&prog_id,
			"--cluster",
			&rpc_url,
			"--mode",
			"inspect",
		])
		.output()
		.unwrap();
	assert_eq!(out_text.status.code(), Some(0));
	assert!(String::from_utf8_lossy(&out_text.stdout).contains("Trust Verdict: UNVERIFIED"));

	// 3. Buffer target with no provenance -> exit 3
	let out_buf = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"program",
			"--buffer",
			&buf_id,
			"--cluster",
			&rpc_url,
			"--mode",
			"attestation",
		])
		.output()
		.unwrap();
	assert_eq!(out_buf.status.code(), Some(3));
	assert!(String::from_utf8_lossy(&out_buf.stdout).contains("Buffer"));

	// 4. Mismatching attestation + DSSE-signed VSA -> exit 2
	let vsa_path = temp.path().join("signed.vsa.json");
	let out_mismatch = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"program",
			&prog_id,
			"--cluster",
			&rpc_url,
			"--mode",
			"attestation",
			"--attestation",
			mismatch_att.to_str().unwrap(),
			"--emit-vsa",
			vsa_path.to_str().unwrap(),
			"--sign-vsa",
			kp_path.to_str().unwrap(),
			"--json",
		])
		.output()
		.unwrap();
	assert_eq!(out_mismatch.status.code(), Some(2));
	let vsa_val: serde_json::Value =
		serde_json::from_str(&fs::read_to_string(&vsa_path).unwrap()).unwrap();
	assert_eq!(vsa_val["payloadType"], "application/vnd.in-toto+json");

	// 5. Invalid mode & invalid cluster & invalid program address -> exit 1
	for args in [
		vec![
			"verify",
			"program",
			&prog_id,
			"--cluster",
			"mainnet",
			"--mode",
			"bogus",
		],
		vec!["verify", "program", &prog_id, "--cluster", "ftp://bad"],
		vec![
			"verify",
			"program",
			"bad-address",
			"--cluster",
			"mainnet",
			"--mode",
			"inspect",
		],
	] {
		let err_out = Command::new(env!("CARGO_BIN_EXE_pina"))
			.args(args)
			.output()
			.unwrap();
		assert_eq!(err_out.status.code(), Some(1));
	}

	handle.join().unwrap();
}

#[test]
fn verify_subcommands_resolve_project_environments() {
	let temp = TempDir::new().unwrap();
	let project = temp.path().join("env_verify");
	fs::create_dir_all(project.join("src")).unwrap();
	fs::write(
		project.join("Cargo.toml"),
		"[package]\nname = \"env_verify\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
	)
	.unwrap();
	fs::write(project.join("src/lib.rs"), "").unwrap();

	let auth_kp = temp.path().join("auth.json");
	let auth_key = SigningKey::from_bytes(&[61; 32]);
	let auth_pubkey =
		solana_address::Address::from(auth_key.verifying_key().to_bytes()).to_string();
	fs::write(
		&auth_kp,
		serde_json::to_vec(auth_key.to_keypair_bytes().as_slice()).unwrap(),
	)
	.unwrap();
	let mut perms = fs::metadata(&auth_kp).unwrap().permissions();
	perms.set_mode(0o600);
	fs::set_permissions(&auth_kp, perms).unwrap();

	let payer_kp = temp.path().join("payer.json");
	let payer_key = SigningKey::from_bytes(&[62; 32]);
	fs::write(
		&payer_kp,
		serde_json::to_vec(payer_key.to_keypair_bytes().as_slice()).unwrap(),
	)
	.unwrap();
	let mut perms = fs::metadata(&payer_kp).unwrap().permissions();
	perms.set_mode(0o600);
	fs::set_permissions(&payer_kp, perms).unwrap();

	let prog_so = project.join("target/deploy/env_verify.so");
	fs::create_dir_all(prog_so.parent().unwrap()).unwrap();
	fs::write(&prog_so, b"fake-sbf").unwrap();

	let (build_record, ..) = create_record_and_keypair(&temp);

	let fake_ver = fake_verifier(&temp);

	// 1. Environment with invalid cluster tests error propagation in both legacy and native `verify check`.
	fs::write(
		project.join("pina.toml"),
		format!(
			"[project]\nprogram = \".\"\n\n\
			 [environments.bad]\ncluster = \"ftp://invalid\"\nprogram_id = \"{PROGRAM_ID}\"\n\n\
			 [environments.staging]\ncluster = \"devnet\"\nprogram_id = \"{PROGRAM_ID}\"\n\
			 upgrade_authority = \"{}\"\npayer = \"{}\"\n\n\
			 [environments.multisig]\ncluster = \"devnet\"\nprogram_id = \"{PROGRAM_ID}\"\n\
			 upgrade_authority = \"{auth_pubkey}\"\n\n\
			 [environments.rpc_only]\nrpc_env = \"PINA_TEST_VERIFY_RPC\"\nprogram_id = \
			 \"{PROGRAM_ID}\"\n",
			auth_kp.display().to_string().replace('\\', "\\\\"),
			payer_kp.display().to_string().replace('\\', "\\\\"),
		),
	)
	.unwrap();

	let bad_legacy = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"--solana-verify",
			fake_ver.to_str().unwrap(),
			"check",
			"--project",
			project.to_str().unwrap(),
			"--env",
			"bad",
		])
		.output()
		.unwrap();
	assert_eq!(bad_legacy.status.code(), Some(1));

	let bad_native = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"check",
			"--project",
			project.to_str().unwrap(),
			"--env",
			"bad",
		])
		.output()
		.unwrap();
	assert_eq!(bad_native.status.code(), Some(1));

	// 2. `verify check --env staging` with legacy verifier resolves cluster + program_id from pina.toml.
	let ok_check = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"--solana-verify",
			fake_ver.to_str().unwrap(),
			"check",
			"--project",
			project.to_str().unwrap(),
			"--env",
			"staging",
			"--program",
			prog_so.to_str().unwrap(),
		])
		.output()
		.unwrap();
	assert_eq!(
		ok_check.status.code(),
		Some(0),
		"stderr: {}",
		String::from_utf8_lossy(&ok_check.stderr)
	);

	// 3. `verify record --env staging`:
	//    a) explicit `--export <PUBKEY>` MUST NOT inject env authority/payer (so native record
	//       does not reject `--authority`/`--payer` alongside explicit `--export <PUBKEY>`, and
	//       fails at the unreachable loopback RPC rather than flag validation!).
	let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
	let closed_url = format!("http://{}", closed.local_addr().unwrap());
	drop(closed);

	let rec_explicit = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"record",
			"--project",
			project.to_str().unwrap(),
			"--env",
			"staging",
			"--cluster",
			&closed_url,
			"--build-record",
			build_record.to_str().unwrap(),
			"--export",
			&auth_pubkey,
			"--output",
			temp.path().join("out-explicit.tx").to_str().unwrap(),
		])
		.output()
		.unwrap();
	assert_eq!(rec_explicit.status.code(), Some(1));
	let explicit_err = String::from_utf8_lossy(&rec_explicit.stderr);
	assert!(
		!explicit_err.contains("cannot be used with")
			&& !explicit_err.contains("--authority")
			&& !explicit_err.contains("--payer"),
		"explicit export should not inject env authority/payer; stderr: {explicit_err}"
	);

	//    b) implicit `--export` (empty value) DOES inject env authority + payer!
	//       With `--compat otter-verify`, separate payer != authority triggers SeparatePayerUnsupported
	//       ONLY when BOTH env authority and env payer were injected!
	let rec_implicit = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"record",
			"--project",
			project.to_str().unwrap(),
			"--env",
			"staging",
			"--cluster",
			&closed_url,
			"--build-record",
			build_record.to_str().unwrap(),
			"--compat",
			"otter-verify",
			"--export",
			"",
			"--output",
			temp.path().join("out-implicit.tx").to_str().unwrap(),
		])
		.output()
		.unwrap();
	assert_eq!(rec_implicit.status.code(), Some(1));
	let implicit_err = String::from_utf8_lossy(&rec_implicit.stderr);
	assert!(
		implicit_err.contains("separate") || implicit_err.contains("payer"),
		"implicit export must inject both env authority and env payer; stderr: {implicit_err}"
	);

	// 4. `verify status --env staging` and `verify submit --env staging` resolve env program_id & cluster.
	let st_env = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"status",
			"--project",
			project.to_str().unwrap(),
			"--env",
			"staging",
			"--remote-url",
			&closed_url,
		])
		.output()
		.unwrap();
	assert_eq!(st_env.status.code(), Some(1));
	assert!(
		!String::from_utf8_lossy(&st_env.stderr).contains("--program-id"),
		"stderr: {}",
		String::from_utf8_lossy(&st_env.stderr)
	);

	let sub_env = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"submit",
			"--project",
			project.to_str().unwrap(),
			"--env",
			"staging",
			"--remote-url",
			&closed_url,
			"--uploader",
			&auth_pubkey,
		])
		.output()
		.unwrap();
	assert_eq!(sub_env.status.code(), Some(1));
	assert!(
		!String::from_utf8_lossy(&sub_env.stderr).contains("--program-id"),
		"stderr: {}",
		String::from_utf8_lossy(&sub_env.stderr)
	);

	// 5. Bare `--export` with a pubkey `upgrade_authority` normalizes to export authority
	//    instead of attempting to open the pubkey as a local keypair file.
	let rec_multisig = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"record",
			"--project",
			project.to_str().unwrap(),
			"--env",
			"multisig",
			"--cluster",
			&closed_url,
			"--build-record",
			build_record.to_str().unwrap(),
			"--export",
			"",
			"--output",
			temp.path().join("out-multisig.tx").to_str().unwrap(),
		])
		.output()
		.unwrap();
	assert_eq!(rec_multisig.status.code(), Some(1));
	let multisig_err = String::from_utf8_lossy(&rec_multisig.stderr);
	assert!(
		!multisig_err.contains("keypair") && !multisig_err.contains("No such file"),
		"pubkey env authority should normalize to export authority; stderr: {multisig_err}"
	);

	// 6. `--env rpc_only` (no named `cluster`) fails closed on remote verifier queries
	//    instead of silently defaulting to mainnet.
	let rpc_only_status = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"status",
			"--project",
			project.to_str().unwrap(),
			"--env",
			"rpc_only",
		])
		.output()
		.unwrap();
	assert_eq!(rpc_only_status.status.code(), Some(1));
	let rpc_only_err = String::from_utf8_lossy(&rpc_only_status.stderr);
	assert!(
		rpc_only_err.contains("does not set a named `cluster`"),
		"expected fail-closed cluster error; stderr: {rpc_only_err}"
	);

	// 7. Legacy `--solana-verify` does not inject the environment's `payer` (so
	//    `validate_legacy_record_flags` does not reject it), while an explicit
	//    CLI `--payer` is still rejected.
	let missing_bin = temp.path().join("missing-solana-verify");
	let legacy_env = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"--solana-verify",
			missing_bin.to_str().unwrap(),
			"record",
			"--project",
			project.to_str().unwrap(),
			"--env",
			"staging",
			"--cluster",
			"mainnet",
			"--build-record",
			build_record.to_str().unwrap(),
			"--yes",
			"--allow-mainnet",
		])
		.output()
		.unwrap();
	assert_eq!(legacy_env.status.code(), Some(1));
	let legacy_env_err = String::from_utf8_lossy(&legacy_env.stderr);
	assert!(
		!legacy_env_err.contains("require Pina's native verifier"),
		"env payer must not be injected into legacy --solana-verify; stderr: {legacy_env_err}"
	);

	let legacy_explicit_payer = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"--solana-verify",
			missing_bin.to_str().unwrap(),
			"record",
			"--project",
			project.to_str().unwrap(),
			"--env",
			"staging",
			"--cluster",
			"mainnet",
			"--build-record",
			build_record.to_str().unwrap(),
			"--payer",
			payer_kp.to_str().unwrap(),
			"--yes",
			"--allow-mainnet",
		])
		.output()
		.unwrap();
	assert_eq!(legacy_explicit_payer.status.code(), Some(1));
	let legacy_explicit_err = String::from_utf8_lossy(&legacy_explicit_payer.stderr);
	assert!(
		legacy_explicit_err.contains("require Pina's native verifier"),
		"explicit CLI --payer must still be rejected in legacy mode; stderr: {legacy_explicit_err}"
	);
}
