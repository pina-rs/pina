//! End-to-end integration tests for `pina release`, `--env` resolution,
//! `--buffer-only` publication tracking, and normalized `verify` / `deploy` flags.

use std::fs;
use std::io::BufRead as _;
use std::io::BufReader;
use std::io::Write as _;
use std::net::TcpListener;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::thread;

use base64::Engine as _;
use ed25519_dalek::SigningKey;
use serde_json::Value;
use serde_json::json;
use solana_address::Address;

const PROGRAM_ID: &str = "Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS";
const BPF_LOADER_UPGRADEABLE: &str = "BPFLoaderUpgradeab1e11111111111111111111111";

fn sample_sbf_elf(tag: u8) -> Vec<u8> {
	let mut elf = vec![0u8; 64];
	elf[0..4].copy_from_slice(b"\x7fELF");
	elf[4] = 2; // ELFCLASS64
	elf[5] = 1; // ELFDATA2LSB
	elf[18..20].copy_from_slice(&263_u16.to_le_bytes()); // EM_SBPF
	elf[63] = tag.max(1);
	elf
}

fn write_keypair(dir: &Path, name: &str, seed: [u8; 32]) -> (PathBuf, Address) {
	let key = SigningKey::from_bytes(&seed);
	let addr = Address::from(key.verifying_key().to_bytes());
	let path = dir.join(name);
	let bytes = key.to_keypair_bytes();
	fs::write(&path, serde_json::to_vec(bytes.as_slice()).expect("json")).expect("write keypair");
	#[cfg(unix)]
	{
		use std::os::unix::fs::PermissionsExt as _;
		fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("chmod keypair");
	}
	(path, addr)
}

fn sha256_hex(bytes: &[u8]) -> String {
	use sha2::Digest as _;
	let digest = sha2::Sha256::digest(bytes);
	let mut out = String::with_capacity(64);
	for b in digest {
		use std::fmt::Write as _;
		let _ = write!(out, "{b:02x}");
	}
	out
}

fn write_build_record_v2(dir: &Path, elf: &[u8]) -> (PathBuf, PathBuf, String) {
	let elf_sha256 = sha256_hex(elf);
	let elf_path = dir.join(format!("rel_e2e-{elf_sha256}.so"));
	let path = dir.join(format!("rel_e2e-{elf_sha256}.json"));
	fs::write(&elf_path, elf).expect("write elf");
	let doc = json!({
		"$schema": pina_cli::verify_schema::BUILD_RECORD_SCHEMA_URI,
		"schemaVersion": "2.0.0",
		"_type": pina_cli::verify_builder::IN_TOTO_STATEMENT_TYPE,
		"subject": [{"name": "rel_e2e.so", "digest": {"sha256": elf_sha256}}],
		"predicateType": pina_cli::verify_builder::PINA_SBF_PREDICATE_TYPE,
		"predicate": {
			"buildType": pina_cli::verify_builder::PINA_SBF_BUILD_TYPE,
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
		"packageName": "rel_e2e",
		"libraryName": "rel_e2e",
		"executableHash": elf_sha256,
		"build": {
			"mountPath": ".",
			"workspacePath": ".",
			"programPath": ".",
			"libraryName": "rel_e2e",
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
	fs::write(
		&path,
		serde_json::to_vec_pretty(&doc).expect("serialize record"),
	)
	.expect("write record");
	(elf_path, path, elf_sha256)
}

fn make_e2e_project(dir: &Path, auth: &str, payer: &str) -> PathBuf {
	let proj = dir.join("proj");
	fs::create_dir_all(proj.join("src")).expect("mkdir src");
	fs::write(
		proj.join("Cargo.toml"),
		"[package]\nname = \"rel_e2e\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
	)
	.expect("write Cargo.toml");
	fs::write(
		proj.join("src/lib.rs"),
		format!(
			"use pina::*;\ndeclare_id!(\"{PROGRAM_ID}\");\n#[discriminator]\nenum Kind {{ State = \
			 1 }}\n#[account(discriminator = Kind::State, migrations)]\nstruct State {{ value: \
			 u64 }}\n"
		),
	)
	.expect("write lib.rs");
	let auth = auth.replace('\\', "\\\\");
	let payer = payer.replace('\\', "\\\\");
	fs::write(
		proj.join("pina.toml"),
		format!(
			"[release]\ndefault_env = \"devnet\"\n\n[environments.devnet]\ncluster = \
			 \"devnet\"\nprogram_id = \"{PROGRAM_ID}\"\nupgrade_authority = \"{auth}\"\npayer = \
			 \"{payer}\"\nfreeze_migrations = false\nverifiable = false\npublish_idl = \
			 false\n\n[environments.mainnet]\ncluster = \"mainnet\"\nprogram_id = \
			 \"{PROGRAM_ID}\"\nupgrade_authority = \"{auth}\"\npayer = \"{payer}\"\ndeploy_mode = \
			 \"squads\"\nfreeze_migrations = true\nverifiable = true\npublish_idl = \
			 true\nanchor_verify = [\"pmp\", \"otter-verify\"]\n"
		),
	)
	.expect("write pina.toml");
	pina_cli::migrations::create_migrations(&proj).expect("init migrations");
	proj
}

struct MockRpcHandle {
	stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
	handle: Option<thread::JoinHandle<()>>,
}

impl MockRpcHandle {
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
	let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock rpc");
	listener.set_nonblocking(true).expect("nonblocking");
	let url = format!(
		"http://{}/v2/rpc?api-key=secret-key",
		listener.local_addr().expect("addr")
	);
	let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
	let stop_thread = std::sync::Arc::clone(&stop);
	let handle = thread::spawn(move || {
		let mut served = 0usize;
		while !stop_thread.load(std::sync::atomic::Ordering::Relaxed) && served < responses.len() {
			let Ok((mut stream, _)) = listener.accept() else {
				thread::sleep(std::time::Duration::from_millis(1));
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
			std::io::Read::read_exact(&mut reader, &mut req_body).expect("read body");
			let reply = format!(
				"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
				 {}\r\nConnection: close\r\n\r\n{body}",
				body.len()
			);
			stream.write_all(reply.as_bytes()).expect("write reply");
		}
	});
	(
		url,
		MockRpcHandle {
			stop,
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
) -> (Value, Value) {
	let pd = canonical_programdata(program_id);
	let mut prog_data = vec![0u8; 36];
	prog_data[0..4].copy_from_slice(&2_u32.to_le_bytes());
	prog_data[4..36].copy_from_slice(pd.as_ref());
	let mut pd_bytes = vec![0u8; 45 + elf.len()];
	pd_bytes[0..4].copy_from_slice(&3_u32.to_le_bytes());
	pd_bytes[4..12].copy_from_slice(&42_u64.to_le_bytes());
	if let Some(auth) = authority {
		pd_bytes[12] = 1;
		pd_bytes[13..45].copy_from_slice(auth.as_ref());
	}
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

fn program_and_programdata_resps(elf: &[u8]) -> (String, String) {
	let pid: Address = PROGRAM_ID.parse().expect("program id");
	let (p, pd) = program_and_programdata_accounts(&pid, None, elf);
	(
		json!({"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":p}}).to_string(),
		json!({"jsonrpc":"2.0","id":2,"result":{"context":{"slot":1},"value":pd}}).to_string(),
	)
}

fn spawn_e2e_mock_rpc(
	program_id: Address,
	program_authority: Option<Address>,
	initial_elf: Option<Vec<u8>>,
	buffer: Option<(Address, Option<Address>, Vec<u8>)>,
	url_suffix: &str,
) -> (
	String,
	std::sync::Arc<std::sync::Mutex<Option<Vec<u8>>>>,
	MockRpcHandle,
) {
	let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock rpc");
	listener.set_nonblocking(true).expect("nonblocking");
	let url = format!(
		"http://{}{url_suffix}",
		listener.local_addr().expect("addr")
	);
	let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
	let stop_thread = std::sync::Arc::clone(&stop);
	let elf_cell = std::sync::Arc::new(std::sync::Mutex::new(initial_elf));
	let elf_thread = std::sync::Arc::clone(&elf_cell);
	let handle = thread::spawn(move || {
		let prog_str = program_id.to_string();
		let pd_str = canonical_programdata(&program_id).to_string();
		let blockhash_b58 = bs58::encode([7u8; 32]).into_string();
		while !stop_thread.load(std::sync::atomic::Ordering::Relaxed) {
			let Ok((mut stream, _)) = listener.accept() else {
				thread::sleep(std::time::Duration::from_millis(1));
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
			if std::io::Read::read_exact(&mut reader, &mut req_body).is_err() {
				continue;
			}
			let req: Value = serde_json::from_slice(&req_body).unwrap_or_else(|_| json!({}));
			let method = req["method"].as_str().unwrap_or("");
			let id = req.get("id").cloned().unwrap_or_else(|| json!(1));
			let current_elf = elf_thread.lock().expect("lock elf").clone();
			let body = match method {
				"getGenesisHash" => {
					json!({"jsonrpc":"2.0","id":id,"result":"11111111111111111111111111111111"})
				}
				"getVersion" => json!({"jsonrpc":"2.0","id":id,"result":{"solana-core":"2.2.0"}}),
				"getLatestBlockhash" => {
					json!({"jsonrpc":"2.0","id":id,"result":{"value":{"blockhash":blockhash_b58}}})
				}
				"getMinimumBalanceForRentExemption" => {
					json!({"jsonrpc":"2.0","id":id,"result":1_500_000})
				}
				"getMultipleAccounts" => {
					let keys = req["params"][0].as_array().cloned().unwrap_or_default();
					let vals: Vec<Value> = if let Some(elf) = &current_elf {
						let (p_val, pd_val) =
							program_and_programdata_accounts(&program_id, program_authority, elf);
						keys.iter()
							.map(|k| {
								match k.as_str() {
									Some(s) if s == prog_str => p_val.clone(),
									Some(s) if s == pd_str => pd_val.clone(),
									_ => Value::Null,
								}
							})
							.collect()
					} else {
						vec![Value::Null; keys.len()]
					};
					json!({"jsonrpc":"2.0","id":id,"result":{"context":{"slot":100},"value":vals}})
				}
				"getAccountInfo" => {
					let key = req["params"][0].as_str().unwrap_or("");
					let val = if let Some((buf_addr, buf_auth, buf_elf)) = &buffer
						&& key == buf_addr.to_string()
					{
						let mut buf_bytes = vec![0u8; 37 + buf_elf.len()];
						buf_bytes[0..4].copy_from_slice(&1_u32.to_le_bytes());
						if let Some(auth) = buf_auth {
							buf_bytes[4] = 1;
							buf_bytes[5..37].copy_from_slice(auth.as_ref());
						}
						buf_bytes[37..].copy_from_slice(buf_elf);
						json!({
							"lamports": 5_000_000,
							"owner": BPF_LOADER_UPGRADEABLE,
							"executable": false,
							"data": [base64::engine::general_purpose::STANDARD.encode(&buf_bytes), "base64"]
						})
					} else if let Some(elf) = &current_elf {
						let (p_val, pd_val) =
							program_and_programdata_accounts(&program_id, program_authority, elf);
						if key == prog_str {
							p_val
						} else if key == pd_str {
							pd_val
						} else {
							Value::Null
						}
					} else {
						Value::Null
					};
					json!({"jsonrpc":"2.0","id":id,"result":{"context":{"slot":100},"value":val}})
				}
				_ => json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"unknown"}}),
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
		elf_cell,
		MockRpcHandle {
			stop,
			handle: Some(handle),
		},
	)
}

#[test]
fn release_cli_mainnet_squads_lifecycle_tamper_check_and_verify_env_work() {
	let temp = tempfile::tempdir().expect("tempdir");
	let (auth_path, auth_addr) = write_keypair(temp.path(), "auth.json", [1u8; 32]);
	let (payer_path, payer_addr) = write_keypair(temp.path(), "payer.json", [2u8; 32]);
	let proj = make_e2e_project(
		temp.path(),
		&auth_path.display().to_string(),
		&payer_path.display().to_string(),
	);
	let elf = sample_sbf_elf(0x42);
	let (elf_path, record_path, elf_sha) = write_build_record_v2(temp.path(), &elf);
	let program_addr: Address = PROGRAM_ID.parse().expect("program id");

	// 1) `pina release prepare --env mainnet --json`
	let prepare = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"release",
			"prepare",
			"--project",
			&proj.display().to_string(),
			"--env",
			"mainnet",
			"--program",
			&elf_path.display().to_string(),
			"--build-record",
			&record_path.display().to_string(),
			"--json",
		])
		.output()
		.expect("run release prepare");
	assert!(
		prepare.status.success(),
		"prepare failed: {}",
		String::from_utf8_lossy(&prepare.stderr)
	);
	let bundle_json: Value = serde_json::from_slice(&prepare.stdout).expect("parse prepare json");
	assert_eq!(bundle_json["manifest"]["environment"], "mainnet");
	assert_eq!(bundle_json["manifest"]["elfSha256"], elf_sha);
	let bundle_dir = PathBuf::from(bundle_json["dir"].as_str().expect("bundle dir"));

	// 2) Tampering with the bundle artifact must fail closed on `pina release finalize`!
	let bundled_so = bundle_dir.join(format!("rel_e2e-{elf_sha}.so"));
	let orig_so = fs::read(&bundled_so).expect("read bundled so");
	let mut tampered = orig_so.clone();
	tampered[63] ^= 0xff;
	fs::write(&bundled_so, &tampered).expect("write tampered");
	let tampered_out = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"release",
			"finalize",
			"--project",
			&proj.display().to_string(),
			"--env",
			"mainnet",
			"--bundle",
			&bundle_dir.display().to_string(),
		])
		.output()
		.expect("run tampered finalize");
	assert_eq!(tampered_out.status.code(), Some(1));
	assert!(
		String::from_utf8_lossy(&tampered_out.stderr).contains("integrity check failed"),
		"stderr: {}",
		String::from_utf8_lossy(&tampered_out.stderr)
	);
	fs::write(&bundled_so, &orig_so).expect("restore bundled so");

	// 3) `pina release ship --env mainnet --buffer <ADDR> --cluster <mock_rpc> --json`
	let buffer_key = Address::new_from_array([77u8; 32]);
	let buffer_addr = buffer_key.to_string();
	let wrong_elf = sample_sbf_elf(0x99);
	let (rpc_url, elf_cell, server) = spawn_e2e_mock_rpc(
		program_addr,
		Some(auth_addr),
		Some(wrong_elf),
		Some((buffer_key, Some(payer_addr), elf.clone())),
		"/v2/secret-path?api-key=secret-key",
	);
	let ship = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"release",
			"ship",
			"--project",
			&proj.display().to_string(),
			"--env",
			"mainnet",
			"--bundle",
			&bundle_dir.display().to_string(),
			"--cluster",
			&rpc_url,
			"--authority",
			&auth_addr.to_string(),
			"--buffer",
			&buffer_addr,
			"--yes",
			"--allow-mainnet",
			"--json",
		])
		.output()
		.expect("run release ship");
	assert!(
		ship.status.success(),
		"ship failed: {}",
		String::from_utf8_lossy(&ship.stderr)
	);
	let ship_json: Value = serde_json::from_slice(&ship.stdout).expect("parse ship json");
	assert_eq!(ship_json["deployMode"], "squads");
	assert_eq!(ship_json["publicationRecorded"], true);
	assert_eq!(ship_json["publicationFrozen"], true);
	assert_eq!(ship_json["finalized"], false);
	assert_eq!(ship_json["stagedBuffer"], buffer_addr);

	let ledger_raw =
		fs::read_to_string(proj.join("migrations/publications.json")).expect("read ledger");
	assert!(
		!ledger_raw.contains("secret-path") && !ledger_raw.contains("secret-key"),
		"ledger must never persist secret RPC paths or query keys: {ledger_raw}"
	);
	let ledger: pina_abi::PublicationLedger =
		serde_json::from_str(&ledger_raw).expect("parse ledger");
	let pending = ledger.pending.as_ref().expect("pending publication");
	assert_eq!(pending.environment.as_deref(), Some("mainnet"));
	assert_eq!(
		pending.buffer_address.as_deref(),
		Some(buffer_addr.as_str())
	);
	assert!(pending.freezes);

	// 4) `pina release finalize` returns exit code 2 when on-chain bytecode differs.
	let mismatch = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"release",
			"finalize",
			"--project",
			&proj.display().to_string(),
			"--env",
			"mainnet",
			"--bundle",
			&bundle_dir.display().to_string(),
			"--cluster",
			&rpc_url,
		])
		.output()
		.expect("run finalize mismatch");
	assert_eq!(
		mismatch.status.code(),
		Some(2),
		"mismatch stderr: {}",
		String::from_utf8_lossy(&mismatch.stderr)
	);

	// 5) `pina release finalize` succeeds once finalized on-chain bytecode matches!
	*elf_cell.lock().expect("lock elf") = Some(elf);
	let finalize = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"release",
			"finalize",
			"--project",
			&proj.display().to_string(),
			"--env",
			"mainnet",
			"--bundle",
			&bundle_dir.display().to_string(),
			"--cluster",
			&rpc_url,
			"--json",
		])
		.output()
		.expect("run finalize match");
	assert!(
		finalize.status.success(),
		"finalize failed: {}",
		String::from_utf8_lossy(&finalize.stderr)
	);
	let fin_json: Value = serde_json::from_slice(&finalize.stdout).expect("parse finalize json");
	assert_eq!(fin_json["receiptCommitted"], true);
	assert_eq!(fin_json["frozen"], true);
	assert_eq!(fin_json["finalized"], true);

	let ledger_after: pina_abi::PublicationLedger = serde_json::from_slice(
		&fs::read(proj.join("migrations/publications.json")).expect("read ledger after"),
	)
	.expect("parse ledger after");
	assert!(ledger_after.pending.is_none());
	assert_eq!(ledger_after.receipts.len(), 1);
	assert_eq!(
		ledger_after.receipts[0].environment.as_deref(),
		Some("mainnet")
	);
	assert!(ledger_after.receipts[0].freezes);

	// 6) `pina verify check --env mainnet --cluster <api-key-rpc>` resolves program_id from pina.toml!
	let check = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"check",
			"--project",
			&proj.display().to_string(),
			"--env",
			"mainnet",
			"--program",
			&bundled_so.display().to_string(),
			"--cluster",
			&rpc_url,
			"--json",
		])
		.output()
		.expect("run verify check --env");
	assert!(
		check.status.success(),
		"verify check --env failed: {}",
		String::from_utf8_lossy(&check.stderr)
	);
	let check_json: Value = serde_json::from_slice(&check.stdout).expect("parse check json");
	assert_eq!(check_json["matched"], true);
	assert_eq!(check_json["target"], PROGRAM_ID);

	// 7) `pina verify record --env mainnet --export <AUTH> --allow-mainnet` alias works!
	let export_out = temp.path().join("verify-export.txt");
	let rec = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"record",
			"--project",
			&proj.display().to_string(),
			"--env",
			"mainnet",
			"--cluster",
			&rpc_url,
			"--build-record",
			&record_path.display().to_string(),
			"--export",
			&auth_addr.to_string(),
			"--output",
			&export_out.display().to_string(),
			"--allow-mainnet",
			"--json",
		])
		.output()
		.expect("run verify record --env");
	assert!(
		rec.status.success(),
		"verify record --env failed: {}",
		String::from_utf8_lossy(&rec.stderr)
	);
	server.join().expect("join e2e rpc server");
	assert!(export_out.is_file());
}

#[cfg(unix)]
#[test]
fn release_devnet_and_deploy_env_buffer_only_record_publications() {
	let temp = tempfile::tempdir().expect("tempdir");
	let (auth_path, auth_addr) = write_keypair(temp.path(), "auth.json", [11u8; 32]);
	let (payer_path, _) = write_keypair(temp.path(), "payer.json", [12u8; 32]);
	let proj = make_e2e_project(
		temp.path(),
		&auth_path.display().to_string(),
		&payer_path.display().to_string(),
	);
	let elf = sample_sbf_elf(0x55);
	let elf_path = temp.path().join("devnet.so");
	fs::write(&elf_path, &elf).expect("write devnet elf");
	let program_addr: Address = PROGRAM_ID.parse().expect("program id");

	// 1) Devnet release prepare & direct ship with live finalized verification + --json child stdout redirected to stderr!
	let prep = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"release",
			"prepare",
			"--project",
			&proj.display().to_string(),
			"--program",
			&elf_path.display().to_string(),
		])
		.output()
		.expect("run devnet prepare");
	assert!(
		prep.status.success(),
		"devnet prepare failed: {}",
		String::from_utf8_lossy(&prep.stderr)
	);
	assert!(String::from_utf8_lossy(&prep.stdout).contains("Environment  devnet"));

	// Child exits 0 without deploying on-chain -> direct ship must fail closed (unverified publication)!
	let (rpc_url, elf_cell, server) = spawn_e2e_mock_rpc(
		program_addr,
		Some(auth_addr),
		None,
		None,
		"/v2/secret-direct-path",
	);
	let unverified = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"release",
			"ship",
			"--project",
			&proj.display().to_string(),
			"--cluster",
			&rpc_url,
			"--upgrade-only",
			"--yes",
			"--record-publication",
			"--remote-command",
			"true",
		])
		.output()
		.expect("run unverified devnet ship");
	assert_eq!(unverified.status.code(), Some(1));
	assert!(
		String::from_utf8_lossy(&unverified.stderr).contains("missing"),
		"stderr: {}",
		String::from_utf8_lossy(&unverified.stderr)
	);

	// Once live finalized ProgramData matches, `--json` routes child stdout ("child-noise") to stderr
	// so stdout stays one clean JSON document, AND publications.json redacts `/v2/secret-direct-path`!
	*elf_cell.lock().expect("lock elf") = Some(elf);
	let ship = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"release",
			"ship",
			"--project",
			&proj.display().to_string(),
			"--cluster",
			&rpc_url,
			"--upgrade-only",
			"--yes",
			"--record-publication",
			"--json",
			"--remote-command",
			"echo child-noise",
		])
		.output()
		.expect("run devnet ship --json");
	server.join().expect("join devnet server");
	assert!(
		ship.status.success(),
		"devnet ship failed: {}",
		String::from_utf8_lossy(&ship.stderr)
	);
	let ship_json: Value =
		serde_json::from_slice(&ship.stdout).expect("stdout must be clean single JSON document");
	assert_eq!(ship_json["deployMode"], "direct");
	assert_eq!(ship_json["publicationRecorded"], true);
	assert_eq!(ship_json["finalized"], true);
	assert!(
		String::from_utf8_lossy(&ship.stderr).contains("child-noise"),
		"child stdout must be redirected to stderr in --json mode"
	);
	let ledger_raw =
		fs::read_to_string(proj.join("migrations/publications.json")).expect("read devnet ledger");
	assert!(
		!ledger_raw.contains("secret-direct-path"),
		"direct ship ledger must not store secret RPC paths: {ledger_raw}"
	);
	let ledger: pina_abi::PublicationLedger =
		serde_json::from_str(&ledger_raw).expect("parse devnet ledger");
	assert_eq!(ledger.receipts.len(), 1);
	assert_eq!(ledger.receipts[0].environment.as_deref(), Some("devnet"));
	assert!(!ledger.receipts[0].freezes);

	// 2) `pina deploy --env devnet --buffer-only` records PendingPublication on remote targets!
	let deploy = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"deploy",
			"--project",
			&proj.display().to_string(),
			"--env",
			"devnet",
			"--program",
			&elf_path.display().to_string(),
			"--upgrade-only",
			"--buffer-only",
			"--yes",
			"--remote-command",
			"true",
		])
		.output()
		.expect("run deploy --env --buffer-only");
	assert!(
		deploy.status.success(),
		"deploy failed: {}",
		String::from_utf8_lossy(&deploy.stderr)
	);
	let stderr = String::from_utf8_lossy(&deploy.stderr);
	assert!(
		stderr.contains("Pending migration publication recorded for staged buffer"),
		"stderr: {stderr}"
	);
	let ledger_buf: pina_abi::PublicationLedger = serde_json::from_slice(
		&fs::read(proj.join("migrations/publications.json")).expect("read buf ledger"),
	)
	.expect("parse buf ledger");
	let pending_buf = ledger_buf
		.pending
		.as_ref()
		.expect("buffer pending publication");
	assert_eq!(pending_buf.environment.as_deref(), Some("devnet"));
	assert!(!pending_buf.freezes);
}

#[test]
fn cli_env_and_error_paths_across_deploy_verify_idl_and_release() {
	let temp = tempfile::tempdir().expect("tempdir");
	let (payer_kp, _) = write_keypair(temp.path(), "payer.json", [0x31; 32]);
	let (auth_kp, _) = write_keypair(temp.path(), "auth.json", [0x32; 32]);
	let elf = sample_sbf_elf(0x33);
	let (elf_path, record_path, exec_hash) = write_build_record_v2(temp.path(), &elf);

	let proj = make_e2e_project(
		temp.path(),
		&auth_kp.display().to_string(),
		&payer_kp.display().to_string(),
	);
	let pina_toml = format!(
		r#"[environments.no_auth]
cluster = "devnet"
payer = "{payer}"

[environments.no_payer]
cluster = "devnet"
upgrade_authority = "{auth}"

[environments.buf_env]
cluster = "localnet"
program_id = "{PROGRAM_ID}"
upgrade_authority = "{auth}"
payer = "{payer}"
deploy_mode = "buffer"

[environments.no_pid]
cluster = "devnet"

[environments.no_cluster]
program_id = "{PROGRAM_ID}"

[environments.devnet]
cluster = "devnet"
program_id = "{PROGRAM_ID}"
upgrade_authority = "{auth}"
payer = "{payer}"
deploy_mode = "squads"
verifiable = false
freeze_migrations = false
publish_idl = false
"#,
		payer = payer_kp.display().to_string().replace('\\', "\\\\"),
		auth = auth_kp.display().to_string().replace('\\', "\\\\"),
	);
	fs::write(proj.join("pina.toml"), &pina_toml).expect("write pina.toml");
	let blockhash_b58 = bs58::encode([0x34u8; 32]).into_string();

	// 1) `pina deploy --env` missing upgrade_authority / missing payer / deploy_mode = "buffer".
	for env_name in ["no_auth", "no_payer"] {
		let out = Command::new(env!("CARGO_BIN_EXE_pina"))
			.args([
				"deploy",
				"--project",
				&proj.display().to_string(),
				"--env",
				env_name,
				"--program",
				&elf_path.display().to_string(),
				"--dry-run",
			])
			.output()
			.expect("run deploy missing env field");
		assert!(!out.status.success(), "{env_name} should fail");
	}
	let dry_buf = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"deploy",
			"--project",
			&proj.display().to_string(),
			"--env",
			"buf_env",
			"--program",
			&elf_path.display().to_string(),
			"--upgrade-only",
			"--dry-run",
		])
		.output()
		.expect("run deploy buf_env");
	assert!(
		dry_buf.status.success(),
		"buf_env dry-run failed: {}",
		String::from_utf8_lossy(&dry_buf.stderr)
	);

	// 2) `pina deploy --build --verify` fails fast on invalid non-git workspace without docker.
	let bad_build_verify = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"deploy",
			"--project",
			&proj.display().to_string(),
			"--cluster",
			"localnet",
			"--upgrade-authority",
			&auth_kp.display().to_string(),
			"--payer",
			&payer_kp.display().to_string(),
			"--build",
			"--verify",
			"--yes",
		])
		.output()
		.expect("run deploy --build --verify");
	assert!(!bad_build_verify.status.success());

	// 3) `pina verify check` error paths (invalid cluster + missing local executable).
	let bad_cluster_check = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"check",
			"--program-id",
			PROGRAM_ID,
			"--cluster",
			"ftp://bad",
		])
		.output()
		.expect("run verify check bad cluster");
	assert!(!bad_cluster_check.status.success());

	let missing_so_check = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"check",
			"--program-id",
			PROGRAM_ID,
			"--cluster",
			"localnet",
			"--program",
			&temp.path().join("does_not_exist.so").display().to_string(),
		])
		.output()
		.expect("run verify check missing so");
	assert!(!missing_so_check.status.success());

	// 4) `pina verify record --env devnet` (loads authority + payer from env) + `submit`/`status --env`.
	let (r1, r2) = program_and_programdata_resps(&elf);
	let (rec_rpc, server) = spawn_mock_rpc(vec![
		r1,
		r2,
		json!({"jsonrpc":"2.0","id":3,"result":{"context":{"slot":1},"value":null}}).to_string(),
		json!({"jsonrpc":"2.0","id":4,"result":1_500_000}).to_string(),
		json!({"jsonrpc":"2.0","id":5,"result":{"value":{"blockhash":blockhash_b58}}}).to_string(),
		json!({"jsonrpc":"2.0","id":6,"result":"5igRecordEnv"}).to_string(),
		json!({"jsonrpc":"2.0","id":7,"result":{"value":[{"err":null,"confirmationStatus":"confirmed"}]}}).to_string(),
	]);
	let rec_env = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"record",
			"--project",
			&proj.display().to_string(),
			"--env",
			"devnet",
			"--cluster",
			&rec_rpc,
			"--build-record",
			&record_path.display().to_string(),
			"--yes",
			"--json",
		])
		.output()
		.expect("run verify record --env");
	assert!(
		rec_env.status.success(),
		"verify record --env failed: {}",
		String::from_utf8_lossy(&rec_env.stderr)
	);
	server.join().expect("join rec server");

	let (verifier_url, server) = spawn_mock_rpc(vec![
		json!({"status": "submitted", "request_id": "req-1"}).to_string(),
		json!({"is_verified": true, "on_chain_hash": exec_hash}).to_string(),
	]);
	let verifier_origin = verifier_url.split("/v2").next().expect("origin");
	let submit_env = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"submit",
			"--project",
			&proj.display().to_string(),
			"--env",
			"devnet",
			"--uploader",
			PROGRAM_ID,
			"--remote-url",
			verifier_origin,
			"--json",
		])
		.output()
		.expect("run verify submit --env");
	assert!(
		submit_env.status.success(),
		"verify submit --env failed: {}",
		String::from_utf8_lossy(&submit_env.stderr)
	);
	let status_env = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"status",
			"--project",
			&proj.display().to_string(),
			"--env",
			"devnet",
			"--remote-url",
			verifier_origin,
			"--json",
		])
		.output()
		.expect("run verify status --env");
	assert!(
		status_env.status.success(),
		"verify status --env failed: {}",
		String::from_utf8_lossy(&status_env.stderr)
	);
	server.join().expect("join verifier server");

	let missing_pid = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"status",
			"--project",
			&proj.display().to_string(),
			"--env",
			"no_pid",
		])
		.output()
		.expect("run verify status missing pid");
	assert!(!missing_pid.status.success());

	// 5) `pina idl publish --env devnet --cluster <mock> --yes` (covers keypair authority/payer + explicit cluster)
	//    and `pina idl fetch --env missing` / `no_cluster`.
	let (i1, i2) = program_and_programdata_resps(&elf);
	let (idl_rpc, server) = spawn_mock_rpc(vec![
		i1,
		i2,
		json!({"jsonrpc":"2.0","id":3,"result":{"value":{"blockhash":blockhash_b58}}}).to_string(),
		json!({"jsonrpc":"2.0","id":4,"result":{"context":{"slot":1},"value":null}}).to_string(),
		json!({"jsonrpc":"2.0","id":5,"result":1_500_000}).to_string(),
		json!({"jsonrpc":"2.0","id":6,"result":"5igIdlEnv"}).to_string(),
		json!({"jsonrpc":"2.0","id":7,"result":{"value":[{"err":null,"confirmationStatus":"confirmed"}]}}).to_string(),
	]);
	let idl_pub = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"idl",
			"publish",
			"--project",
			&proj.display().to_string(),
			"--env",
			"devnet",
			"--cluster",
			&idl_rpc,
			"--yes",
		])
		.output()
		.expect("run idl publish --env");
	assert!(
		idl_pub.status.success(),
		"idl publish --env failed: {}",
		String::from_utf8_lossy(&idl_pub.stderr)
	);
	server.join().expect("join idl server");

	for bad_env in ["missing_env", "no_cluster"] {
		let bad_idl = Command::new(env!("CARGO_BIN_EXE_pina"))
			.args([
				"idl",
				"fetch",
				"--project",
				&proj.display().to_string(),
				"--env",
				bad_env,
			])
			.output()
			.expect("run idl fetch bad env");
		assert!(!bad_idl.status.success(), "{bad_env} should fail");
	}

	// 6) `pina release` error paths + `release rehearse` error + `release ship --export-encoding base58`.
	for sub in ["prepare", "rehearse", "ship"] {
		let bad = Command::new(env!("CARGO_BIN_EXE_pina"))
			.args([
				"release",
				sub,
				"--project",
				&proj.display().to_string(),
				"--env",
				"missing_env",
			])
			.output()
			.expect("run release bad env");
		assert!(
			!bad.status.success(),
			"release {sub} missing_env should fail"
		);
	}

	let prep = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"release",
			"prepare",
			"--project",
			&proj.display().to_string(),
			"--env",
			"devnet",
			"--program",
			&elf_path.display().to_string(),
			"--skip-checks",
		])
		.output()
		.expect("prepare devnet squads");
	assert!(prep.status.success());

	let program_addr: Address = PROGRAM_ID.parse().expect("program id");
	let buf_key = Address::new_from_array([0x44; 32]);
	let buf_addr = buf_key.to_string();
	let (_, auth_addr_for_buf) = write_keypair(temp.path(), "auth_copy.json", [0x32; 32]);
	let (b58_rpc, _, b58_server) = spawn_e2e_mock_rpc(
		program_addr,
		Some(auth_addr_for_buf),
		Some(elf.clone()),
		Some((buf_key, Some(auth_addr_for_buf), elf)),
		"/rpc",
	);
	let ship_b58 = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"release",
			"ship",
			"--project",
			&proj.display().to_string(),
			"--env",
			"devnet",
			"--cluster",
			&b58_rpc,
			"--buffer",
			&buf_addr,
			"--export-encoding",
			"base58",
			"--yes",
		])
		.output()
		.expect("ship base58");
	b58_server.join().expect("join b58 server");
	assert!(
		ship_b58.status.success(),
		"ship base58 failed: {}",
		String::from_utf8_lossy(&ship_b58.stderr)
	);
	assert!(String::from_utf8_lossy(&ship_b58.stdout).contains("Release shipped"));

	// Exercise StderrCommandRunner with empty child stdout (`true` / `exit /b 0`) and child spawn error!
	let _ = fs::remove_file(proj.join("migrations/publications.json"));
	let noop_cmd = if cfg!(windows) { "exit /b 0" } else { "true" };
	let ship_quiet_json = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"release",
			"ship",
			"--project",
			&proj.display().to_string(),
			"--env",
			"devnet",
			"--yes",
			"--json",
			"--remote-command",
			noop_cmd,
		])
		.output()
		.expect("ship quiet json");
	assert!(
		ship_quiet_json.status.success(),
		"ship quiet json failed: {}",
		String::from_utf8_lossy(&ship_quiet_json.stderr)
	);
	let quiet_doc: Value = serde_json::from_slice(&ship_quiet_json.stdout).expect("quiet json");
	assert_eq!(quiet_doc["deployMode"], "squads");

	let _ = fs::remove_file(proj.join("migrations/publications.json"));
	let empty_path = temp.path().join("empty-path");
	fs::create_dir_all(&empty_path).expect("empty path dir");
	let ship_missing_bin = Command::new(env!("CARGO_BIN_EXE_pina"))
		.env("PATH", &empty_path)
		.args([
			"release",
			"ship",
			"--project",
			&proj.display().to_string(),
			"--env",
			"devnet",
			"--yes",
			"--json",
		])
		.output()
		.expect("ship missing bin json");
	assert!(!ship_missing_bin.status.success());

	// 7) `pina verify check --solana-verify` with query-bearing URL passes resolve_cluster_or_env
	//    and hits legacy Cluster::from_str rejection at run_verify_check.
	let bad_legacy_cluster = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"verify",
			"--solana-verify",
			"/bin/true",
			"check",
			"--program-id",
			PROGRAM_ID,
			"--cluster",
			"http://127.0.0.1:8899/v2/rpc?api-key=secret",
		])
		.output()
		.expect("run legacy verify check bad cluster");
	assert!(!bad_legacy_cluster.status.success());
}

#[cfg(unix)]
#[test]
fn release_prepare_auto_builds_devnet_and_verified_mainnet_bundles() {
	use std::os::unix::fs::PermissionsExt as _;

	let temp = tempfile::tempdir().expect("tempdir");
	let (auth_kp, _) = write_keypair(temp.path(), "auth.json", [0x51; 32]);
	let (payer_kp, _) = write_keypair(temp.path(), "payer.json", [0x52; 32]);
	let proj = make_e2e_project(
		temp.path(),
		&auth_kp.display().to_string(),
		&payer_kp.display().to_string(),
	);
	fs::write(proj.join("Cargo.lock"), "version = 4\n").expect("write Cargo.lock");
	// Initialize throwaway git repo so native verifiable build can snapshot tracked sources.
	for args in [
		&["init", "-q"][..],
		&["config", "user.name", "Test"][..],
		&["config", "user.email", "test@example.com"][..],
		&["config", "commit.gpgsign", "false"][..],
		&["add", "."][..],
		&["commit", "-q", "-m", "init"][..],
	] {
		let st = Command::new("git")
			.current_dir(&proj)
			.args(args)
			.status()
			.expect("run git");
		assert!(st.success(), "git {args:?} failed");
	}

	let bin_dir = temp.path().join("bin");
	fs::create_dir_all(&bin_dir).expect("mkdir bin");
	let target_dir = temp.path().join("target");
	let cache_dir = temp.path().join("cache");

	let dev_sbf_fixture = temp.path().join("devnet-fixture.so");
	let ver_sbf_fixture = temp.path().join("verified-fixture.so");
	fs::write(&dev_sbf_fixture, sample_sbf_elf(0x61)).expect("write devnet sbf fixture");
	fs::write(&ver_sbf_fixture, sample_sbf_elf(0x62)).expect("write verified sbf fixture");

	let fake_cargo = bin_dir.join("fake-cargo");
	fs::write(
		&fake_cargo,
		r#"#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "metadata" ]]; then
	exec "$REAL_CARGO" "$@"
fi
if [[ "${1:-}" == "vendor" ]]; then
	printf '[source.crates-io]\nreplace-with = "vendored-sources"\n\n[source.vendored-sources]\ndirectory = "/host/vendor"\n'
	exit 0
fi
printf 'NOISY_DEVNET_BUILD_STDOUT\n'
target_dir="$CARGO_TARGET_DIR"
prev=""
for arg in "$@"; do
	if [[ "$prev" == "--target-dir" ]]; then
		target_dir="$arg"
		break
	fi
	prev="$arg"
done
mkdir -p "$target_dir/sbf-build"
cp "$FAKE_DEVNET_SBF" "$target_dir/sbf-build/rel_e2e.so"
"#,
	)
	.expect("write fake cargo");
	fs::set_permissions(&fake_cargo, fs::Permissions::from_mode(0o755)).expect("chmod cargo");

	let fake_docker = bin_dir.join("docker");
	fs::write(
		&fake_docker,
		r#"#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "--version" ]]; then
	printf 'Docker version 29.0.0\n'
	exit 0
fi
if [[ "${1:-}" == "image" && "${2:-}" == "inspect" ]]; then
	printf 'ghcr.io/pina-rs/sbf-builder@sha256:0123456789abcdef\n'
	exit 0
fi
if [[ "${1:-}" == "run" ]]; then
	printf 'NOISY_DOCKER_BUILD_STDOUT\n'
	for arg in "$@"; do
		if [[ "$arg" == *":/target:rw" ]]; then
			host_target="${arg%:/target:rw}"
			mkdir -p "$host_target/deploy"
			cp "$FAKE_VERIFIED_SBF" "$host_target/deploy/rel_e2e.so"
		fi
	done
	exit 0
fi
exit 2
"#,
	)
	.expect("write fake docker");
	fs::set_permissions(&fake_docker, fs::Permissions::from_mode(0o755)).expect("chmod docker");

	let real_cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
	let orig_path = std::env::var("PATH").unwrap_or_default();
	let path_env = format!("{}:{orig_path}", bin_dir.display());

	// 1) Non-verifiable devnet auto-build (`pina release prepare --env devnet --json` without `--program`).
	let dev_prep = Command::new(env!("CARGO_BIN_EXE_pina"))
		.env("CARGO", &fake_cargo)
		.env("REAL_CARGO", &real_cargo)
		.env("CARGO_TARGET_DIR", &target_dir)
		.env("FAKE_DEVNET_SBF", &dev_sbf_fixture)
		.env("PATH", &path_env)
		.args([
			"release",
			"prepare",
			"--project",
			&proj.display().to_string(),
			"--env",
			"devnet",
			"--skip-checks",
			"--json",
		])
		.output()
		.expect("run devnet auto-build release prepare");
	assert!(
		dev_prep.status.success(),
		"devnet auto-build prepare failed: {}",
		String::from_utf8_lossy(&dev_prep.stderr)
	);
	let dev_json: Value = serde_json::from_slice(&dev_prep.stdout)
		.expect("devnet prepare --json must emit pure JSON");
	assert!(dev_json["dir"].is_string());
	assert!(
		String::from_utf8_lossy(&dev_prep.stderr).contains("NOISY_DEVNET_BUILD_STDOUT"),
		"noisy build stdout must be routed to stderr in JSON mode"
	);

	// 2) Verifiable mainnet auto-build (`pina release prepare --env mainnet --json` without `--program`).
	let main_prep = Command::new(env!("CARGO_BIN_EXE_pina"))
		.env("CARGO", &fake_cargo)
		.env("REAL_CARGO", &real_cargo)
		.env("CARGO_TARGET_DIR", &target_dir)
		.env("PINA_VERIFY_CACHE_DIR", &cache_dir)
		.env("FAKE_VERIFIED_SBF", &ver_sbf_fixture)
		.env("PATH", &path_env)
		.args([
			"release",
			"prepare",
			"--project",
			&proj.display().to_string(),
			"--env",
			"mainnet",
			"--skip-checks",
			"--json",
		])
		.output()
		.expect("run mainnet verifiable auto-build release prepare");
	assert!(
		main_prep.status.success(),
		"mainnet verifiable auto-build prepare failed: {}",
		String::from_utf8_lossy(&main_prep.stderr)
	);
	let main_json: Value = serde_json::from_slice(&main_prep.stdout)
		.expect("mainnet prepare --json must emit pure JSON");
	assert!(main_json["manifest"]["buildRecordSha256"].is_string());
	assert!(
		String::from_utf8_lossy(&main_prep.stderr).contains("NOISY_DOCKER_BUILD_STDOUT"),
		"noisy verifiable builder stdout must be routed to stderr in JSON mode"
	);

	// 3) `pina deploy --env devnet --build --verify --upgrade-only --yes` succeeds using native hermetic build.
	let fake_solana = bin_dir.join("solana");
	fs::write(&fake_solana, "#!/usr/bin/env bash\nexit 0\n").expect("write fake solana");
	fs::set_permissions(&fake_solana, fs::Permissions::from_mode(0o755)).expect("chmod solana");
	let deploy_bv = Command::new(env!("CARGO_BIN_EXE_pina"))
		.env("CARGO", &fake_cargo)
		.env("REAL_CARGO", &real_cargo)
		.env("CARGO_TARGET_DIR", &target_dir)
		.env("PINA_VERIFY_CACHE_DIR", &cache_dir)
		.env("FAKE_VERIFIED_SBF", &ver_sbf_fixture)
		.env("PATH", &path_env)
		.args([
			"deploy",
			"--project",
			&proj.display().to_string(),
			"--env",
			"devnet",
			"--build",
			"--verify",
			"--buffer-only",
			"--upgrade-only",
			"--yes",
		])
		.output()
		.expect("run deploy --build --verify");
	assert!(
		deploy_bv.status.success(),
		"deploy --build --verify failed: {}",
		String::from_utf8_lossy(&deploy_bv.stderr)
	);
}
