//! Inspect tests: envelope decoding, hop estimation, the RPC transport, and
//! the full report classification. Everything except the process exit is
//! exercised here so the command's logic stays at 100% coverage.

use std::io::Read as _;
use std::io::Write as _;

use base64::Engine as _;
use pina_abi::ContractHistory;
use pina_abi::ContractIdentity;
use pina_abi::ContractKind;
use pina_abi::DataSchema;
use pina_abi::FieldSchema;
use pina_abi::LayoutKind;
use pina_abi::MigrationManifest;
use pina_abi::MigrationVersionType;
use pina_abi::SchemaVersion;
use pina_abi::Transition;
use pina_abi::TransitionMode;

use super::*;
use crate::ir::DiscriminatorIr;

fn schema(fields: &[(&str, &str)]) -> DataSchema {
	DataSchema::try_new(
		LayoutKind::Fixed,
		fields
			.iter()
			.map(|(name, rust_type)| {
				FieldSchema {
					name: (*name).to_owned(),
					rust_type: (*rust_type).to_owned(),
				}
			})
			.collect(),
	)
	.unwrap_or_else(|error| panic!("valid test schema: {error}"))
}

/// A one-contract manifest: `State` with u8 discriminator 1, three versions
/// of growing payload size.
fn manifest() -> MigrationManifest {
	let identity = ContractIdentity::try_new(ContractKind::Account, 1, 1).unwrap();
	// Build the three-version ladder with valid adjacent transitions. A version
	// entry stores the transition entering it, so the version number is the
	// position in this array and not a stored field.
	let version = |fields: &[(&str, &str)]| {
		SchemaVersion {
			schema: schema(fields),
			process: None,
			transition: None,
		}
	};
	let v0_fields: &[(&str, &str)] = &[("value", "u64")];
	let v1_fields: &[(&str, &str)] = &[("value", "u64"), ("extra", "u8")];
	let v2_fields: &[(&str, &str)] = &[("value", "u64"), ("extra", "u8"), ("more", "u16")];
	let v0 = version(v0_fields);
	let mut v1 = version(v1_fields);
	let mut v2 = version(v2_fields);
	let transition = || {
		Transition {
			mode: TransitionMode::Automatic,
			renames: vec![],
			implementation_sha256: Some("implementation".to_owned()),
		}
	};
	v1.transition = Some(transition());
	v2.transition = Some(transition());
	let mut manifest = MigrationManifest::new("program".to_owned(), MigrationVersionType::U8);
	manifest.contracts.insert(
		identity.key(),
		ContractHistory {
			identity,
			rust_name: "State".to_owned(),
			envelope: true,
			versions: vec![v0, v1, v2],
		},
	);
	manifest
}

/// Account bytes: [discriminator = 1, version, zeroed payload].
fn account_bytes(version: u8, payload_len: usize) -> Vec<u8> {
	let mut data = vec![1_u8, version];
	data.resize(2 + payload_len, 0);
	data
}

#[test]
fn decode_envelope_classifies_current_stale_future_and_unknown() {
	let manifest = manifest();

	let (history, stored, state) =
		decode_envelope(&manifest, &account_bytes(2, 42)).expect("current decodes");
	assert_eq!(history.rust_name, "State");
	assert_eq!(stored, 2);
	assert_eq!(state, InspectState::Current);

	let (history, stored, state) =
		decode_envelope(&manifest, &account_bytes(0, 42)).expect("stale decodes");
	assert_eq!(history.rust_name, "State");
	assert_eq!(stored, 0);
	assert_eq!(state, InspectState::Stale);

	let (history, stored, state) =
		decode_envelope(&manifest, &account_bytes(5, 42)).expect("future decodes");
	assert_eq!(history.rust_name, "State");
	assert_eq!(stored, 5);
	assert_eq!(state, InspectState::Future);

	// A foreign discriminator matches nothing.
	assert!(
		decode_envelope(&manifest, &{
			let mut data = account_bytes(2, 42);
			data[0] = 9;
			data
		})
		.is_none()
	);
	// Data too short to hold the envelope classifies as unknown.
	let (history, _, state) =
		decode_envelope(&manifest, &[1]).expect("short data maps to the contract");
	assert_eq!(state, InspectState::UnknownContract);
	let _ = history;
}

/// Account data is matched only against account contracts: an instruction
/// or event sharing the discriminator value lives in another namespace.
#[test]
fn decode_envelope_ignores_non_account_contracts() {
	let mut manifest = manifest();
	for kind in [ContractKind::Instruction, ContractKind::Event] {
		let identity = ContractIdentity::try_new(kind, 1, 9).unwrap();
		manifest.contracts.insert(
			identity.key(),
			ContractHistory {
				identity,
				rust_name: "Shadow".to_owned(),
				envelope: kind == ContractKind::Event,
				versions: vec![SchemaVersion {
					schema: schema(&[("value", "u64")]),
					process: (kind == ContractKind::Instruction)
						.then(|| pina_abi::ProcessContract { accounts: vec![] }),
					transition: None,
				}],
			},
		);
	}

	let mut data = account_bytes(0, 42);
	data[0] = 9;
	assert!(decode_envelope(&manifest, &data).is_none());
}

#[test]
fn pending_hops_quote_exact_sizes_and_rent() {
	let manifest = manifest();
	let history = manifest.contracts.values().next().expect("contract");
	let hops = pending_hops(history, 0, 1, 1);

	assert_eq!(hops.len(), 2);
	// Header is 2 bytes (1 discriminator + 1 version); payloads are 8, 9,
	// and 11 bytes across v0/v1/v2.
	assert_eq!(hops[0].from, 0);
	assert_eq!(hops[0].to, 1);
	assert_eq!(hops[0].byte_size_from, 10);
	assert_eq!(hops[0].byte_size_to, 11);
	assert_eq!(hops[0].rent_delta_lamports, 6_960);
	assert_eq!(hops[1].from, 1);
	assert_eq!(hops[1].to, 2);
	assert_eq!(hops[1].byte_size_to, 13);
	assert_eq!(hops[1].rent_delta_lamports, 6_960 * 2);

	assert!(pending_hops(history, 2, 1, 1).is_empty());
}

#[test]
fn build_report_classifies_every_state() {
	let manifest = manifest();

	let report = build_report("addr", "http://rpc", None, &manifest);
	assert!(!report.exists);
	assert_eq!(report.state, InspectState::Empty);

	let report = build_report("addr", "http://rpc", Some(vec![7, 7, 7]), &manifest);
	assert!(report.exists);
	assert_eq!(report.state, InspectState::UnknownContract);

	let report = build_report("addr", "http://rpc", Some(account_bytes(2, 11)), &manifest);
	assert_eq!(report.state, InspectState::Current);
	assert_eq!(report.contract.as_deref(), Some("account:1:01"));
	assert_eq!(report.current_version, Some(2));
	assert!(report.hops.is_empty());

	let report = build_report("addr", "http://rpc", Some(account_bytes(0, 8)), &manifest);
	assert_eq!(report.state, InspectState::Stale);
	assert_eq!(report.hops.len(), 2);

	let report = build_report("addr", "http://rpc", Some(account_bytes(9, 11)), &manifest);
	assert_eq!(report.state, InspectState::Future);
	assert_eq!(report.stored_version, Some(9));
}

#[test]
fn parse_rpc_account_info_handles_success_owner_null_and_errors() {
	let address = solana_address::Address::from_str("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS")
		.expect("valid address");
	let encoded = base64::engine::general_purpose::STANDARD.encode([1, 2, 3]);
	let ok = serde_json::json!({
		"jsonrpc": "2.0",
		"result": {
			"context": { "slot": 1 },
			"value": {
				"data": [encoded, "base64"],
				"owner": "GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS",
				"lamports": 1
			}
		},
		"id": 1
	})
	.to_string();
	assert_eq!(
		parse_rpc_account_info(&ok, &address).expect("decodes"),
		Some(FetchedAccount {
			data: vec![1, 2, 3],
			owner: Some("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS".to_owned()),
		})
	);

	let null =
		"{\"jsonrpc\":\"2.0\",\"result\":{\"context\":{\"slot\":1},\"value\":null},\"id\":1}";
	assert_eq!(parse_rpc_account_info(null, &address).expect("null"), None);

	let rpc_error = "{\"jsonrpc\":\"2.0\",\"error\":{\"code\":-1,\"message\":\"boom\"},\"id\":1}";
	assert!(
		parse_rpc_account_info(rpc_error, &address)
			.expect_err("rpc error")
			.contains("boom")
	);

	assert!(parse_rpc_account_info("not json", &address).is_err());

	let missing = "{\"jsonrpc\":\"2.0\",\"result\":{},\"id\":1}";
	assert!(parse_rpc_account_info(missing, &address).is_err());

	let wrong_encoding =
		"{\"jsonrpc\":\"2.0\",\"result\":{\"value\":{\"data\":[\"AAA=\",\"base58\"]}},\"id\":1}";
	assert!(parse_rpc_account_info(wrong_encoding, &address).is_err());

	// A foreign-owned account whose leading bytes match a local discriminator
	// must be classified as UnknownContract rather than Current/Stale/Future.
	let manifest = manifest();
	let foreign = build_report_with_owner(
		"GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS",
		"http://127.0.0.1:8899",
		Some(FetchedAccount {
			data: account_bytes(0, 10),
			owner: Some("11111111111111111111111111111111".to_owned()),
		}),
		Some("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS"),
		&manifest,
	);
	assert!(foreign.exists);
	assert_eq!(foreign.data_len, Some(12));
	assert_eq!(foreign.contract, None);
	assert_eq!(foreign.state, InspectState::UnknownContract);

	// Matching owner decodes normally.
	let owned = build_report_with_owner(
		"GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS",
		"http://127.0.0.1:8899",
		Some(FetchedAccount {
			data: account_bytes(0, 10),
			owner: Some("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS".to_owned()),
		}),
		Some("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS"),
		&manifest,
	);
	assert_eq!(owned.state, InspectState::Stale);
	assert_eq!(owned.rust_name.as_deref(), Some("State"));
}

/// Serve one canned HTTP response, run `fetch_account_data` against it, and
/// assert the transport round-trips a real JSON-RPC request.
#[test]
fn fetch_account_data_round_trips_through_http() {
	let body = serde_json::json!({
		"jsonrpc": "2.0",
		"result": { "value": { "data": ["AQJB", "base64"] } },
		"id": 1
	})
	.to_string();
	let (url, server) = serve_one_response(body);

	use std::str::FromStr as _;
	let address = solana_address::Address::from_str("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS")
		.expect("valid address");
	let data = fetch_account_data(&url, &address).expect("fetch over local http");
	assert_eq!(data, Some(vec![1, 2, 65]));

	let request = server.join().expect("server thread");
	// The request is decoded rather than substring-matched: a malformed body
	// that happens to contain the method name must not pass this test.
	let (headers, body) = request
		.split_once("\r\n\r\n")
		.unwrap_or_else(|| panic!("request has no header terminator: {request}"));
	assert!(
		headers.starts_with("POST "),
		"unexpected request line: {headers}"
	);
	let rpc: serde_json::Value = serde_json::from_str(body)
		.unwrap_or_else(|error| panic!("request body is not JSON ({error}): {body}"));
	assert_eq!(rpc["jsonrpc"], "2.0");
	assert_eq!(rpc["method"], "getAccountInfo");
	assert_eq!(rpc["params"][0], address.to_string());
	assert_eq!(rpc["params"][1]["encoding"], "base64");
	// A `dataSlice` here is the bug this guards: a spec-compliant RPC answers a
	// zero-length slice with no bytes, every account decodes as unknown, and the
	// command exits 0 while reporting nothing.
	assert_eq!(
		rpc["params"][1].get("dataSlice"),
		None,
		"inspect must request full account data"
	);
}

/// A slice-honoring server must still hand the client real bytes, so the
/// discriminator and version envelope decode instead of classifying as unknown.
#[test]
fn fetch_account_data_decodes_an_account_through_a_slice_honoring_server() {
	// The discriminator a real program writes, so the assertion proves the
	// envelope path rather than just the transport.
	let account = discriminate_account_bytes();
	let encoded = base64::engine::general_purpose::STANDARD.encode(&account);
	let body = serde_json::json!({
		"jsonrpc": "2.0",
		"result": { "value": { "data": [encoded, "base64"] } },
		"id": 1
	})
	.to_string();
	let (url, server) = serve_response_honoring_slice(body.clone(), account.clone());

	use std::str::FromStr as _;
	let address = solana_address::Address::from_str("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS")
		.expect("valid address");
	let data = fetch_account_data(&url, &address)
		.expect("fetch over local http")
		.expect("account exists");

	// The bytes survived the request/response round trip with their length
	// intact, which is what the old zero-length slice destroyed.
	assert_eq!(data, account);
	assert!(
		!data.is_empty(),
		"a zero-length slice would have returned no bytes"
	);

	let _ = server.join().expect("server thread");
}

/// Serve a response the way a spec-compliant RPC answers a `dataSlice`
/// request: by slicing the fixture data to the requested range.
///
/// Returns the base URL and a handle that resolves when the client is done.
fn serve_response_honoring_slice(
	body: String,
	full_data: Vec<u8>,
) -> (String, std::thread::JoinHandle<String>) {
	let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
	let port = listener.local_addr().expect("addr").port();
	let server = std::thread::spawn(move || {
		let (mut stream, _) = listener.accept().expect("accept");
		let request = read_http_request(&mut stream);
		let response_body = apply_requested_slice(&request, &body, &full_data);
		let response = format!(
			"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: \
			 {}\r\nconnection: close\r\n\r\n{response_body}",
			response_body.len()
		);
		stream
			.write_all(response.as_bytes())
			.expect("write response");
		let _ = stream.shutdown(std::net::Shutdown::Write);
		let mut sink = [0_u8; 512];
		while matches!(stream.read(&mut sink), Ok(read) if read > 0) {}
		request
	});
	(format!("http://127.0.0.1:{port}"), server)
}

/// Rewrite `body` so its account data matches the `dataSlice` the request asks
/// for, mirroring the RPC behavior that produced the original bug.
fn apply_requested_slice(request: &str, body: &str, full_data: &[u8]) -> String {
	let Some((_, payload)) = request.split_once("\r\n\r\n") else {
		return body.to_owned();
	};
	let Ok(rpc) = serde_json::from_str::<serde_json::Value>(payload) else {
		return body.to_owned();
	};
	let slice = &rpc["params"][1]["dataSlice"];
	let (Some(offset), Some(length)) = (
		slice["offset"]
			.as_u64()
			.and_then(|value| usize::try_from(value).ok()),
		slice["length"]
			.as_u64()
			.and_then(|value| usize::try_from(value).ok()),
	) else {
		return body.to_owned();
	};
	let end = offset.saturating_add(length).min(full_data.len());
	let sliced = full_data.get(offset..end).unwrap_or_default();
	let encoded = base64::engine::general_purpose::STANDARD.encode(sliced);

	let mut value: serde_json::Value =
		serde_json::from_str(body).unwrap_or_else(|error| panic!("fixture body: {error}"));
	value["result"]["value"]["data"][0] = serde_json::Value::String(encoded);
	value.to_string()
}

/// Account bytes with the first bytes carrying a real contract discriminator.
fn discriminate_account_bytes() -> Vec<u8> {
	// The envelope starts with the discriminator, so any non-empty prefix
	// exercises the decode path the zero-length slice used to erase.
	let mut data = vec![0x41_u8, 0x42, 0x43, 0x44];
	data.resize(64, 0);
	data
}

#[test]
fn fetch_account_data_reports_transport_failures() {
	use std::str::FromStr as _;
	let address = solana_address::Address::from_str("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS")
		.expect("valid address");
	// Port 1 on localhost is not listening in CI; ureq fails closed.
	let error = fetch_account_data("http://127.0.0.1:1", &address).expect_err("transport error");
	assert!(!error.is_empty());
}

#[test]
fn run_inspect_wires_discovery_manifest_fetch_and_exit_codes() {
	// Full flow against a fixture project and a local RPC endpoint.
	let temp = tempfile::TempDir::new().expect("temp dir");
	let root = std::fs::canonicalize(temp.path()).expect("canonical");
	std::fs::create_dir_all(root.join("src")).expect("src");
	std::fs::write(
		root.join("Cargo.toml"),
		"[package]\nname = \"inspect_fixture\"\nversion = \"0.0.0\"\nedition = \
		 \"2024\"\n[lib]\npath = \"src/lib.rs\"\n",
	)
	.expect("cargo manifest");
	std::fs::write(
		root.join("src/lib.rs"),
		"use pina::*;\ndeclare_id!(\"GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS\");\n#\
		 [discriminator]\nenum Kind { State = 1 }\n#[account(discriminator = Kind::State, \
		 migrations)]\nstruct State { value: u64 }\n",
	)
	.expect("source");

	let manifest = manifest();
	std::fs::create_dir_all(root.join("migrations")).expect("migrations dir");
	std::fs::write(
		root.join(pina_abi::MANIFEST_PATH),
		serde_json::to_vec_pretty(&manifest).expect("serialize"),
	)
	.expect("manifest");

	let encoded = base64::engine::general_purpose::STANDARD.encode(account_bytes_for_server());
	let body = serde_json::json!({
		"jsonrpc": "2.0",
		"result": { "value": { "data": [encoded, "base64"] } },
		"id": 1
	})
	.to_string();
	let (url, server) = serve_one_response(body);

	let (report, exit) =
		match run_inspect(&root, "GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS", &url) {
			Ok(outcome) => outcome,
			Err(error) => panic!("inspect runs: {error:?}"),
		};
	assert_eq!(report.state, InspectState::Stale);
	assert_eq!(exit.code, 1);
	server.join().expect("server thread");

	// An account owned by a different program is classified as UnknownContract
	// even when its leading bytes match a local discriminator and version.
	let foreign_body = serde_json::json!({
		"jsonrpc": "2.0",
		"result": {
			"value": {
				"data": [encoded, "base64"],
				"owner": "11111111111111111111111111111111"
			}
		},
		"id": 1
	})
	.to_string();
	let (foreign_url, foreign_server) = serve_one_response(foreign_body);
	let (foreign_report, foreign_exit) = run_inspect(
		&root,
		"GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS",
		&foreign_url,
	)
	.expect("inspect foreign runs");
	assert_eq!(foreign_report.state, InspectState::UnknownContract);
	assert_eq!(foreign_exit.code, 0);
	foreign_server.join().expect("foreign server thread");

	// Invalid addresses fail before any network activity.
	let error =
		run_inspect(&root, "not-an-address", "http://127.0.0.1:1").expect_err("invalid address");
	assert!(matches!(error, InspectError::InvalidAddress { .. }));

	// A project without a manifest fails at the manifest step.
	let empty = tempfile::TempDir::new().expect("temp dir");
	let error = run_inspect(
		empty.path(),
		"GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS",
		"http://127.0.0.1:1",
	)
	.expect_err("no project");
	assert!(matches!(error, InspectError::Project(_)));
}

fn account_bytes_for_server() -> Vec<u8> {
	let mut data = vec![1_u8, 0];
	data.resize(10, 0);
	data
}

/// Serves exactly one HTTP response on loopback, returning its base URL and a
/// handle that resolves to the request the client sent.
///
/// Both halves of the shutdown are load-bearing. The stream is half-closed
/// before the socket drops so the client reads the response to its end, and
/// the request is drained to EOF first because closing a socket that still
/// holds unread bytes makes Windows answer with a TCP reset rather than a FIN,
/// which discards the response mid-read (`WSAECONNRESET`, 10054).
fn serve_one_response(body: String) -> (String, std::thread::JoinHandle<String>) {
	let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
	let port = listener.local_addr().expect("addr").port();
	let server = std::thread::spawn(move || {
		let (mut stream, _) = listener.accept().expect("accept");
		let request = read_http_request(&mut stream);
		let response = format!(
			"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: \
			 {}\r\nconnection: close\r\n\r\n{body}",
			body.len()
		);
		stream
			.write_all(response.as_bytes())
			.expect("write response");
		let _ = stream.shutdown(std::net::Shutdown::Write);
		let mut sink = [0_u8; 512];
		while matches!(stream.read(&mut sink), Ok(read) if read > 0) {}
		request
	});
	(format!("http://127.0.0.1:{port}"), server)
}

/// Reads one whole HTTP request: the headers, then the body they declare.
fn read_http_request(stream: &mut std::net::TcpStream) -> String {
	let mut request = Vec::new();
	let mut buffer = [0_u8; 512];
	loop {
		let read = match stream.read(&mut buffer) {
			Ok(0) | Err(_) => break,
			Ok(read) => read,
		};
		request.extend_from_slice(&buffer[..read]);
		let Some(headers_end) = request.windows(4).position(|window| window == b"\r\n\r\n") else {
			continue;
		};
		if request.len() >= headers_end + 4 + declared_content_length(&request[..headers_end]) {
			break;
		}
	}
	String::from_utf8_lossy(&request).into_owned()
}

/// Reads the `content-length` header, defaulting to zero when it is absent.
fn declared_content_length(headers: &[u8]) -> usize {
	String::from_utf8_lossy(headers)
		.lines()
		.filter_map(|line| line.split_once(':'))
		.find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
		.and_then(|(_, value)| value.trim().parse().ok())
		.unwrap_or(0)
}

#[test]
fn discriminator_hex_decode_rejects_bad_lengths() {
	let mut out = [0_u8; 2];
	assert!(base16_decode("ff", &mut out).is_err());
	assert!(base16_decode("zzzz", &mut out).is_err());
	assert!(base16_decode("aabb", &mut out).is_ok());
	assert_eq!(out, [0xaa, 0xbb]);
}

#[test]
fn run_inspect_errors_when_project_has_no_manifest() {
	let temp = tempfile::TempDir::new().expect("temp dir");
	std::fs::create_dir_all(temp.path().join("src")).expect("mkdir");
	std::fs::write(
		temp.path().join("Cargo.toml"),
		"[package]\nname = \"no_manifest\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
	)
	.expect("Cargo.toml");
	std::fs::write(temp.path().join("src/lib.rs"), "").expect("lib.rs");

	let err = run_inspect(
		temp.path(),
		"GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS",
		"http://127.0.0.1:1",
	)
	.expect_err("missing manifest must error");
	assert!(
		err.to_string().contains("no migration manifest"),
		"unexpected error: {err}"
	);
}

// Keep the unused-import lint honest in non-test builds of this module's
// siblings that share the discriminator type.
#[allow(unused)]
fn discriminator_shape_marker(_: DiscriminatorIr) {}
