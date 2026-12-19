//! Integration tests for native Rust `pina idl fetch/diff/publish`.

use std::fs;
use std::io::BufRead as _;
use std::io::BufReader;
use std::io::Write as _;
use std::net::TcpListener;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::str::FromStr as _;
use std::thread;

use base64::Engine as _;
use ed25519_dalek::SigningKey;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use pina_cli::verify_anchor::PMP_HEADER_BYTES;
use pina_cli::verify_anchor::PMP_IDL_SEED;
use pina_cli::verify_anchor::PMP_PROGRAM_ID;
use serde_json::Value;
use serde_json::json;
use solana_address::Address;

const PROGRAM_ID: &str = "Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS";
const BPF_LOADER_UPGRADEABLE: &str = "BPFLoaderUpgradeab1e11111111111111111111111";

fn workspace_root() -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR"))
		.parent()
		.and_then(Path::parent)
		.unwrap_or_else(|| Path::new("."))
		.to_path_buf()
}

fn fixture_idl() -> Value {
	let root = pina_cli::generate_idl(&workspace_root().join("examples/declare_id_program"), None)
		.unwrap_or_else(|error| panic!("fixture generation failed: {error}"));
	serde_json::to_value(root)
		.unwrap_or_else(|error| panic!("fixture serialization failed: {error}"))
}

fn write_idl(directory: &Path, value: &Value) -> PathBuf {
	let path = directory.join("idl.json");
	fs::write(
		&path,
		serde_json::to_vec_pretty(value)
			.unwrap_or_else(|error| panic!("fixture serialization failed: {error}")),
	)
	.unwrap_or_else(|error| panic!("fixture write failed: {error}"));
	path
}

fn pmp_idl_account_bytes(program_id: &str, value: &Value) -> Vec<u8> {
	let program = Address::from_str(program_id).expect("valid program id");
	let source = serde_json::to_vec(value).expect("serialize IDL");
	let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
	encoder.write_all(&source).expect("compress IDL");
	let compressed = encoder.finish().expect("finish compression");

	let mut out = vec![0u8; PMP_HEADER_BYTES + compressed.len()];
	out[0] = 2; // Metadata discriminator
	out[1..33].copy_from_slice(program.as_ref());
	out[65] = 1; // mutable
	out[66] = 1; // canonical
	out[67..83].copy_from_slice(&PMP_IDL_SEED);
	out[83] = 1; // UTF-8
	out[84] = 2; // Zlib
	out[85] = 1; // JSON
	out[86] = 0; // Direct
	out[87..91].copy_from_slice(&(compressed.len() as u32).to_le_bytes());
	out[PMP_HEADER_BYTES..].copy_from_slice(&compressed);
	out
}

fn account_response(id: u64, owner: &str, data: &[u8]) -> String {
	json!({
		"jsonrpc": "2.0",
		"id": id,
		"result": {
			"context": { "slot": 1 },
			"value": {
				"lamports": 1_000_000,
				"owner": owner,
				"executable": false,
				"data": [base64::engine::general_purpose::STANDARD.encode(data), "base64"]
			}
		}
	})
	.to_string()
}

fn program_and_programdata_responses() -> (String, String) {
	let pd = Address::new_from_array([55u8; 32]);
	let mut prog_data = vec![0u8; 36];
	prog_data[0..4].copy_from_slice(&2_u32.to_le_bytes());
	prog_data[4..36].copy_from_slice(pd.as_ref());
	let mut pd_bytes = vec![0u8; 45 + 64];
	pd_bytes[0..4].copy_from_slice(&3_u32.to_le_bytes());
	pd_bytes[4..12].copy_from_slice(&99_u64.to_le_bytes());
	pd_bytes[45..49].copy_from_slice(b"\x7fELF");
	pd_bytes[49] = 2;
	pd_bytes[50] = 1;
	pd_bytes[63..65].copy_from_slice(&263_u16.to_le_bytes());
	pd_bytes[45 + 63] = 1;
	(
		json!({
			"jsonrpc": "2.0",
			"id": 1,
			"result": {
				"context": { "slot": 1 },
				"value": {
					"lamports": 1_000_000,
					"owner": BPF_LOADER_UPGRADEABLE,
					"executable": true,
					"data": [base64::engine::general_purpose::STANDARD.encode(&prog_data), "base64"]
				}
			}
		})
		.to_string(),
		account_response(2, BPF_LOADER_UPGRADEABLE, &pd_bytes),
	)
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
	let url = format!("http://{addr}/v2/solana?api-key=secret-token");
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
				if let Some((key, val)) = trimmed.split_once(':')
					&& key.eq_ignore_ascii_case("content-length")
				{
					content_length = val.trim().parse().unwrap_or(0);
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

fn keypair(directory: &Path) -> PathBuf {
	let path = directory.join("authority.json");
	let bytes = SigningKey::from_bytes(&[41; 32]).to_keypair_bytes();
	fs::write(
		&path,
		serde_json::to_vec(bytes.as_slice())
			.unwrap_or_else(|error| panic!("keypair serialization failed: {error}")),
	)
	.unwrap_or_else(|error| panic!("keypair write failed: {error}"));
	#[cfg(unix)]
	{
		use std::os::unix::fs::PermissionsExt;
		let mut permissions = fs::metadata(&path)
			.unwrap_or_else(|error| panic!("keypair metadata failed: {error}"))
			.permissions();
		permissions.set_mode(0o600);
		fs::set_permissions(&path, permissions)
			.unwrap_or_else(|error| panic!("keypair permissions failed: {error}"));
	}
	path
}

#[test]
fn fetch_outputs_validated_json_natively_over_rpc_with_path_and_query() {
	let value = fixture_idl();
	let acc = pmp_idl_account_bytes(PROGRAM_ID, &value);
	let (rpc_url, server) = spawn_mock_rpc(vec![account_response(1, PMP_PROGRAM_ID, &acc)]);

	let output = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"idl",
			"fetch",
			"--cluster",
			&rpc_url,
			"--program-id",
			PROGRAM_ID,
			"--json",
		])
		.output()
		.unwrap_or_else(|error| panic!("fetch command failed to start: {error}"));

	assert!(
		output.status.success(),
		"{}",
		String::from_utf8_lossy(&output.stderr)
	);
	let requests = server.join().expect("join server");
	assert!(requests[0].0.contains("/v2/solana?api-key=secret-token"));
	let envelope: Value = serde_json::from_slice(&output.stdout)
		.unwrap_or_else(|error| panic!("fetch JSON failed: {error}"));
	assert_eq!(envelope["idl"], value);
	assert!(!String::from_utf8_lossy(&output.stdout).contains("secret-token"));
}

#[test]
fn fetch_supports_plain_stdout_atomic_output_and_project_inference() {
	let directory = tempfile::tempdir().expect("tempdir");
	let value = fixture_idl();
	let acc = pmp_idl_account_bytes(PROGRAM_ID, &value);
	let (rpc_url, server) = spawn_mock_rpc(vec![
		account_response(1, PMP_PROGRAM_ID, &acc),
		account_response(2, PMP_PROGRAM_ID, &acc),
		account_response(3, PMP_PROGRAM_ID, &acc),
	]);

	let plain = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"idl",
			"fetch",
			"--cluster",
			&rpc_url,
			"--program-id",
			PROGRAM_ID,
		])
		.output()
		.expect("plain fetch");
	assert!(plain.status.success());
	assert_eq!(
		serde_json::from_slice::<Value>(&plain.stdout).expect("parse plain"),
		value
	);

	let output_path = directory.path().join("nested/fetched.json");
	let written = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"idl",
			"fetch",
			"--cluster",
			&rpc_url,
			"--program-id",
			PROGRAM_ID,
			"--output",
			output_path.to_str().unwrap_or_default(),
		])
		.output()
		.expect("output fetch");
	assert!(written.status.success());
	assert_eq!(
		serde_json::from_slice::<Value>(&fs::read(&output_path).expect("read")).expect("parse"),
		value
	);

	let project = workspace_root().join("examples/declare_id_program");
	let inferred = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"idl",
			"fetch",
			"--cluster",
			&rpc_url,
			"--project",
			project.to_str().unwrap_or_default(),
		])
		.output()
		.expect("inferred fetch");
	assert!(
		inferred.status.success(),
		"{}",
		String::from_utf8_lossy(&inferred.stderr)
	);
	server.join().expect("join server");
}

#[test]
fn semantic_diff_has_distinct_equal_and_different_statuses() {
	let directory = tempfile::tempdir().expect("tempdir");
	let value = fixture_idl();
	let local = write_idl(directory.path(), &value);
	let mut changed = value.clone();
	changed["program"]["version"] = Value::String("99.0.0".to_owned());

	let (rpc_url, server) = spawn_mock_rpc(vec![
		account_response(
			1,
			PMP_PROGRAM_ID,
			&pmp_idl_account_bytes(PROGRAM_ID, &value),
		),
		account_response(
			2,
			PMP_PROGRAM_ID,
			&pmp_idl_account_bytes(PROGRAM_ID, &changed),
		),
	]);

	let equal = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"idl",
			"diff",
			"--cluster",
			&rpc_url,
			"--program-id",
			PROGRAM_ID,
			"--file",
			local.to_str().unwrap_or_default(),
		])
		.output()
		.expect("equal diff");
	assert_eq!(equal.status.code(), Some(0));

	let different = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"idl",
			"diff",
			"--cluster",
			&rpc_url,
			"--program-id",
			PROGRAM_ID,
			"--file",
			local.to_str().unwrap_or_default(),
			"--json",
		])
		.output()
		.expect("different diff");
	assert_eq!(different.status.code(), Some(2));
	let report: Value = serde_json::from_slice(&different.stdout).expect("diff JSON");
	assert_eq!(report["equal"], false);
	server.join().expect("join server");
}

#[test]
fn publish_export_direct_env_and_safety_gates_work_natively() {
	let directory = tempfile::tempdir().expect("tempdir");
	let local = write_idl(directory.path(), &fixture_idl());
	let authority = keypair(directory.path());
	let blockhash_b58 = bs58::encode([7u8; 32]).into_string();

	// 1. Export with explicit multisig authority prints framed unsigned transactions.
	let (p1, p2) = program_and_programdata_responses();
	let (rpc_url, server) = spawn_mock_rpc(vec![
		p1,
		p2,
		json!({"jsonrpc":"2.0","id":3,"result":{"value":{"blockhash":blockhash_b58}}}).to_string(),
		json!({"jsonrpc":"2.0","id":4,"result":{"context":{"slot":1},"value":null}}).to_string(),
		json!({"jsonrpc":"2.0","id":5,"result":1_500_000}).to_string(),
	]);
	let exported = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"idl",
			"publish",
			"--cluster",
			&rpc_url,
			"--program-id",
			PROGRAM_ID,
			"--file",
			local.to_str().unwrap_or_default(),
			"--export",
			PMP_PROGRAM_ID,
		])
		.output()
		.expect("export publish");
	assert!(
		exported.status.success(),
		"{}",
		String::from_utf8_lossy(&exported.stderr)
	);
	let stdout = String::from_utf8_lossy(&exported.stdout);
	assert!(stdout.contains("Exporting 1 transactions:"));
	assert!(stdout.contains("[Transaction #1]"));
	server.join().expect("join export server");

	// 2. Bare --export with local authority writes base58 output atomically.
	let (p1, p2) = program_and_programdata_responses();
	let (rpc_url, server) = spawn_mock_rpc(vec![
		p1,
		p2,
		json!({"jsonrpc":"2.0","id":3,"result":{"value":{"blockhash":blockhash_b58}}}).to_string(),
		json!({"jsonrpc":"2.0","id":4,"result":{"context":{"slot":1},"value":null}}).to_string(),
		json!({"jsonrpc":"2.0","id":5,"result":1_500_000}).to_string(),
	]);
	let export_path = directory.path().join("plans/all.txt");
	let local_export = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"idl",
			"publish",
			"--cluster",
			&rpc_url,
			"--file",
			local.to_str().unwrap_or_default(),
			"--authority",
			authority.to_str().unwrap_or_default(),
			"--export",
			"--export-encoding",
			"base58",
			"--output",
			export_path.to_str().unwrap_or_default(),
		])
		.output()
		.expect("bare export");
	assert!(
		local_export.status.success(),
		"{}",
		String::from_utf8_lossy(&local_export.stderr)
	);
	assert!(local_export.stdout.is_empty());
	assert!(
		fs::read_to_string(&export_path)
			.expect("read export")
			.contains("[Transaction #1]")
	);
	server.join().expect("join bare export server");

	// 3. Direct publish requires confirmation (--yes) and --allow-mainnet on mainnet.
	let no_confirm = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"idl",
			"publish",
			"--cluster",
			"mainnet",
			"--file",
			local.to_str().unwrap_or_default(),
			"--authority",
			authority.to_str().unwrap_or_default(),
		])
		.output()
		.expect("no confirm");
	assert_eq!(no_confirm.status.code(), Some(1));
	assert!(String::from_utf8_lossy(&no_confirm.stderr).contains("requires confirmation"));

	let no_mainnet_ack = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"idl",
			"publish",
			"--cluster",
			"mainnet",
			"--file",
			local.to_str().unwrap_or_default(),
			"--authority",
			authority.to_str().unwrap_or_default(),
			"--yes",
		])
		.output()
		.expect("no mainnet ack");
	assert_eq!(no_mainnet_ack.status.code(), Some(1));
	assert!(String::from_utf8_lossy(&no_mainnet_ack.stderr).contains("--allow-mainnet"));

	// 4. Confirmed direct publish submits & confirms natively and redacts secret RPC query!
	let (p1, p2) = program_and_programdata_responses();
	let (rpc_url, server) = spawn_mock_rpc(vec![
		p1,
		p2,
		json!({"jsonrpc":"2.0","id":3,"result":{"value":{"blockhash":blockhash_b58}}}).to_string(),
		json!({"jsonrpc":"2.0","id":4,"result":{"context":{"slot":1},"value":null}}).to_string(),
		json!({"jsonrpc":"2.0","id":5,"result":1_500_000}).to_string(),
		json!({"jsonrpc":"2.0","id":6,"result":"sigIdlPublish"}).to_string(),
		json!({"jsonrpc":"2.0","id":7,"result":{"value":[{"err":null,"confirmationStatus":"confirmed"}]}}).to_string(),
	]);
	let published = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"idl",
			"publish",
			"--cluster",
			&rpc_url,
			"--file",
			local.to_str().unwrap_or_default(),
			"--authority",
			authority.to_str().unwrap_or_default(),
			"--yes",
			"--json",
		])
		.output()
		.expect("direct publish");
	assert!(
		published.status.success(),
		"{}",
		String::from_utf8_lossy(&published.stderr)
	);
	let result: Value = serde_json::from_slice(&published.stdout).expect("publish json");
	assert_eq!(result["status"], "published");
	assert!(
		!result["cluster"]
			.as_str()
			.unwrap_or_default()
			.contains("secret-token")
	);
	server.join().expect("join publish server");

	// 5. Incompatible signer combinations fail cleanly before RPC.
	for extra in [
		vec![
			"--export",
			PMP_PROGRAM_ID,
			"--authority",
			authority.to_str().unwrap_or_default(),
		],
		vec![
			"--export",
			PMP_PROGRAM_ID,
			"--authority",
			authority.to_str().unwrap_or_default(),
			"--payer",
			authority.to_str().unwrap_or_default(),
		],
		vec!["--export"],
		Vec::new(),
	] {
		let mut args = vec![
			"idl",
			"publish",
			"--cluster",
			"devnet",
			"--file",
			local.to_str().unwrap_or_default(),
		];
		args.extend(extra);
		let out = Command::new(env!("CARGO_BIN_EXE_pina"))
			.args(args)
			.output()
			.expect("invalid publish");
		assert_eq!(out.status.code(), Some(1));
	}

	// 6. Named --env resolves rpc_env, program_id, and multisig authority from pina.toml!
	let env_project = directory.path().join("env_proj");
	fs::create_dir_all(env_project.join("src")).expect("mkdir");
	fs::write(
		env_project.join("Cargo.toml"),
		"[package]\nname = \"env_idl_prog\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
	)
	.expect("write Cargo.toml");
	fs::write(env_project.join("src/lib.rs"), "").expect("write lib.rs");
	fs::write(
		env_project.join("pina.toml"),
		format!(
			"[environments.staging]\nrpc_env = \"PINA_TEST_IDL_RPC\"\nprogram_id = \
			 \"{PROGRAM_ID}\"\nupgrade_authority = \"{PMP_PROGRAM_ID}\"\n"
		),
	)
	.expect("write pina.toml");

	let (p1, p2) = program_and_programdata_responses();
	let (env_rpc_url, server) = spawn_mock_rpc(vec![
		p1,
		p2,
		json!({"jsonrpc":"2.0","id":3,"result":{"value":{"blockhash":blockhash_b58}}}).to_string(),
		json!({"jsonrpc":"2.0","id":4,"result":{"context":{"slot":1},"value":null}}).to_string(),
		json!({"jsonrpc":"2.0","id":5,"result":1_500_000}).to_string(),
	]);
	let env_export = Command::new(env!("CARGO_BIN_EXE_pina"))
		.env("PINA_TEST_IDL_RPC", &env_rpc_url)
		.args([
			"idl",
			"publish",
			"--env",
			"staging",
			"--project",
			env_project.to_str().unwrap_or_default(),
			"--file",
			local.to_str().unwrap_or_default(),
			"--export",
		])
		.output()
		.expect("env export");
	assert!(
		env_export.status.success(),
		"{}",
		String::from_utf8_lossy(&env_export.stderr)
	);
	assert!(String::from_utf8_lossy(&env_export.stdout).contains("[Transaction #1]"));
	server.join().expect("join env export server");

	// 7. Keypair-based --env resolves keypair authority + payer for direct publish, `--export`,
	//    explicit `--export <PUBKEY>` (does not inject env authority/payer), `--cluster` override,
	//    and surfaces unknown env / unset rpc_env errors cleanly.
	let payer_path = directory.path().join("env-payer.json");
	let payer_bytes = SigningKey::from_bytes(&[42; 32]).to_keypair_bytes();
	fs::write(
		&payer_path,
		serde_json::to_vec(payer_bytes.as_slice()).expect("serialize payer"),
	)
	.expect("write payer");
	#[cfg(unix)]
	{
		use std::os::unix::fs::PermissionsExt as _;
		let mut perms = fs::metadata(&payer_path).expect("meta").permissions();
		perms.set_mode(0o600);
		fs::set_permissions(&payer_path, perms).expect("chmod");
	}
	fs::write(
		env_project.join("pina.toml"),
		format!(
			"[environments.staging]\nrpc_env = \"PINA_TEST_IDL_RPC\"\nprogram_id = \
			 \"{PROGRAM_ID}\"\nupgrade_authority = \"{PMP_PROGRAM_ID}\"\n\n\
			 [environments.local_kp]\nrpc_env = \"PINA_TEST_IDL_KP_RPC\"\nprogram_id = \
			 \"{PROGRAM_ID}\"\nupgrade_authority = \"{}\"\npayer = \"{}\"\n",
			authority.display().to_string().replace('\\', "\\\\"),
			payer_path.display().to_string().replace('\\', "\\\\")
		),
	)
	.expect("rewrite pina.toml");

	// 7a. Keypair env + `--export` (ExportArg::Local) loads keypair authority + payer.
	let (p1, p2) = program_and_programdata_responses();
	let (kp_export_url, server) = spawn_mock_rpc(vec![
		p1,
		p2,
		json!({"jsonrpc":"2.0","id":3,"result":{"value":{"blockhash":blockhash_b58}}}).to_string(),
		json!({"jsonrpc":"2.0","id":4,"result":{"context":{"slot":1},"value":null}}).to_string(),
		json!({"jsonrpc":"2.0","id":5,"result":1_500_000}).to_string(),
	]);
	let kp_export = Command::new(env!("CARGO_BIN_EXE_pina"))
		.env("PINA_TEST_IDL_KP_RPC", &kp_export_url)
		.args([
			"idl",
			"publish",
			"--env",
			"local_kp",
			"--project",
			env_project.to_str().unwrap_or_default(),
			"--file",
			local.to_str().unwrap_or_default(),
			"--export",
		])
		.output()
		.expect("kp env export");
	assert!(
		kp_export.status.success(),
		"{}",
		String::from_utf8_lossy(&kp_export.stderr)
	);
	assert!(String::from_utf8_lossy(&kp_export.stdout).contains("[Transaction #1]"));
	server.join().expect("join kp export server");

	// 7b. Keypair env + explicit `--export <PUBKEY>` does NOT inject env authority or payer.
	let (p1, p2) = program_and_programdata_responses();
	let (kp_explicit_url, server) = spawn_mock_rpc(vec![
		p1,
		p2,
		json!({"jsonrpc":"2.0","id":3,"result":{"value":{"blockhash":blockhash_b58}}}).to_string(),
		json!({"jsonrpc":"2.0","id":4,"result":{"context":{"slot":1},"value":null}}).to_string(),
		json!({"jsonrpc":"2.0","id":5,"result":1_500_000}).to_string(),
	]);
	let kp_explicit = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"idl",
			"publish",
			"--env",
			"local_kp",
			"--cluster",
			&kp_explicit_url,
			"--project",
			env_project.to_str().unwrap_or_default(),
			"--file",
			local.to_str().unwrap_or_default(),
			"--export",
			PMP_PROGRAM_ID,
		])
		.output()
		.expect("kp explicit export");
	assert!(
		kp_explicit.status.success(),
		"{}",
		String::from_utf8_lossy(&kp_explicit.stderr)
	);
	server.join().expect("join kp explicit server");

	// 7c. Keypair env + direct publish (export is None) uses env authority + payer and submits.
	let sig = bs58::encode([0x88u8; 64]).into_string();
	let (p1, p2) = program_and_programdata_responses();
	let (kp_direct_url, server) = spawn_mock_rpc(vec![
		p1,
		p2,
		json!({"jsonrpc":"2.0","id":3,"result":{"value":{"blockhash":blockhash_b58}}}).to_string(),
		json!({"jsonrpc":"2.0","id":4,"result":{"context":{"slot":1},"value":null}}).to_string(),
		json!({"jsonrpc":"2.0","id":5,"result":1_500_000}).to_string(),
		json!({"jsonrpc":"2.0","id":6,"result":sig}).to_string(),
		json!({"jsonrpc":"2.0","id":7,"result":{"value":[{"confirmationStatus":"confirmed","err":null}]}})
			.to_string(),
	]);
	let kp_direct = Command::new(env!("CARGO_BIN_EXE_pina"))
		.env("PINA_TEST_IDL_KP_RPC", &kp_direct_url)
		.args([
			"idl",
			"publish",
			"--env",
			"local_kp",
			"--project",
			env_project.to_str().unwrap_or_default(),
			"--file",
			local.to_str().unwrap_or_default(),
			"--yes",
		])
		.output()
		.expect("kp direct publish");
	assert!(
		kp_direct.status.success(),
		"{}",
		String::from_utf8_lossy(&kp_direct.stderr)
	);
	server.join().expect("join kp direct server");

	// 7d. Unknown --env and unset rpc_env fail cleanly with exit 1.
	let bad_env = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"idl",
			"fetch",
			"--env",
			"missing_env",
			"--project",
			env_project.to_str().unwrap_or_default(),
		])
		.output()
		.expect("bad env");
	assert_eq!(bad_env.status.code(), Some(1));

	let missing_rpc = Command::new(env!("CARGO_BIN_EXE_pina"))
		.env_remove("PINA_TEST_IDL_KP_RPC")
		.args([
			"idl",
			"fetch",
			"--env",
			"local_kp",
			"--project",
			env_project.to_str().unwrap_or_default(),
		])
		.output()
		.expect("missing rpc env");
	assert_eq!(missing_rpc.status.code(), Some(1));
}
