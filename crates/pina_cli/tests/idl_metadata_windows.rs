//! Windows integration test for native Rust `pina idl fetch`.
#![cfg(windows)]

use std::io::BufRead as _;
use std::io::BufReader;
use std::io::Write as _;
use std::net::TcpListener;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::str::FromStr as _;

use base64::Engine as _;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use pina_cli::verify_anchor::PMP_HEADER_BYTES;
use pina_cli::verify_anchor::PMP_IDL_SEED;
use pina_cli::verify_anchor::PMP_PROGRAM_ID;
use serde_json::json;
use solana_address::Address;

const PROGRAM_ID: &str = "Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS";

fn workspace_root() -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR"))
		.parent()
		.and_then(Path::parent)
		.unwrap_or_else(|| Path::new("."))
		.to_path_buf()
}

#[test]
fn native_fetch_works_on_windows_without_npx() {
	let root = pina_cli::generate_idl(&workspace_root().join("examples/declare_id_program"), None)
		.unwrap_or_else(|error| panic!("fixture generation failed: {error}"));
	let source = serde_json::to_vec(&root).expect("serialize");
	let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
	encoder.write_all(&source).expect("compress");
	let compressed = encoder.finish().expect("finish");

	let program = Address::from_str(PROGRAM_ID).expect("program id");
	let mut acc = vec![0u8; PMP_HEADER_BYTES + compressed.len()];
	acc[0] = 2;
	acc[1..33].copy_from_slice(program.as_ref());
	acc[65] = 1;
	acc[66] = 1;
	acc[67..83].copy_from_slice(&PMP_IDL_SEED);
	acc[83] = 1;
	acc[84] = 2;
	acc[85] = 1;
	acc[86] = 0;
	acc[87..91].copy_from_slice(&(compressed.len() as u32).to_le_bytes());
	acc[PMP_HEADER_BYTES..].copy_from_slice(&compressed);

	let body = json!({
		"jsonrpc": "2.0",
		"id": 1,
		"result": {
			"context": { "slot": 1 },
			"value": {
				"lamports": 1_000_000,
				"owner": PMP_PROGRAM_ID,
				"executable": false,
				"data": [base64::engine::general_purpose::STANDARD.encode(&acc), "base64"]
			}
		}
	})
	.to_string();

	let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
	let url = format!("http://{}", listener.local_addr().expect("addr"));
	let server = std::thread::spawn(move || {
		let (mut stream, _) = listener.accept().expect("accept");
		let mut reader = BufReader::new(stream.try_clone().expect("clone"));
		let mut line = String::new();
		loop {
			line.clear();
			let _ = reader.read_line(&mut line);
			if line.trim().is_empty() {
				break;
			}
		}
		let reply = format!(
			"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
			 {}\r\nConnection: close\r\n\r\n{body}",
			body.len()
		);
		stream.write_all(reply.as_bytes()).expect("write");
	});

	let output = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args([
			"idl",
			"fetch",
			"--cluster",
			&url,
			"--program-id",
			PROGRAM_ID,
		])
		.output()
		.unwrap_or_else(|error| panic!("fetch failed to start: {error}"));
	server.join().expect("join");
	assert!(
		output.status.success(),
		"{}",
		String::from_utf8_lossy(&output.stderr)
	);
}
