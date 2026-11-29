//! Managed offline Surfpool subprocess owned by [`crate::OfflineSurfnet`].
//!
//! Running the `surfpool` CLI as an external process keeps `pina_test` (and
//! every downstream `tests/surfpool` package) completely decoupled from
//! `surfpool-sdk`, `litesvm`, and `solana-runtime`.
//!
//! Each instance runs in a private temporary directory, binds only freshly
//! allocated loopback ports, and stops deterministically on [`ManagedSurfnet::stop`]
//! or [`Drop`]. On Unix, a small `/bin/sh` lifeline supervisor watches a pipe
//! held only by the test process so even `SIGKILL` or Ctrl-C terminates the
//! `surfpool` child without leaking bound ports.

use std::ffi::OsStr;
use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::io::Read as _;
use std::io::Seek as _;
use std::io::SeekFrom;
use std::net::SocketAddr;
use std::net::TcpListener;
use std::net::TcpStream;
use std::path::Path;
use std::process::Child;
use std::process::Command;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

use solana_hash::Hash;
use solana_keypair::Keypair;
use solana_pubkey::Pubkey;
use solana_rpc_client::rpc_client::RpcClient;
use solana_signer::Signer as _;
use tempfile::TempDir;

/// Default startup airdrop granted to the deterministic test payer (10 SOL),
/// matching `surfpool-sdk`'s default payer funding.
pub(crate) const TEST_PAYER_AIRDROP_LAMPORTS: u64 = 10_000_000_000;

/// How long a single startup readiness probe may wait for an RPC response.
const READY_PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// Delay between readiness probes while Surfpool initializes.
const READY_PROBE_INTERVAL: Duration = Duration::from_millis(50);

/// Maximum time to wait for a newly spawned Surfpool instance to answer RPC
/// requests and expose the pre-funded payer balance.
const READY_TIMEOUT: Duration = Duration::from_secs(30);

/// How long [`ManagedSurfnet::stop`] waits for RPC listeners to close.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(30);

/// Delay between listener probes while a stopped Surfpool drains.
const SHUTDOWN_PROBE_INTERVAL: Duration = Duration::from_millis(50);

/// How long a single listener probe waits for a TCP connection attempt.
const SHUTDOWN_PROBE_TIMEOUT: Duration = Duration::from_millis(250);

/// Bytes read from the end of Surfpool's log for a diagnostic message.
const LOG_TAIL_BYTES: u64 = 4096;

/// Lines kept from the end of Surfpool's log for a diagnostic message.
const LOG_TAIL_LINES: usize = 20;

/// Serialize port allocation and startup handshakes within one process so
/// parallel test threads never race on ephemeral ports between listener drop
/// and Surfpool bind.
static STARTUP_LOCK: Mutex<()> = Mutex::new(());

/// The Unix supervisor, run as `sh -c SUPERVISOR <surfpool> <arguments>...`.
///
/// An asynchronous list in a non-interactive shell reads `/dev/null` unless
/// redirected, so the watcher reads the lifeline through a duplicate of the
/// supervisor's standard input. The supervisor exits with Surfpool's status,
/// so a Surfpool that fails to start is noticed immediately.
#[cfg(unix)]
const SUPERVISOR: &str = r#"trap '' INT HUP TERM
exec 3<&0
"$0" "$@" </dev/null 3<&- &
surfpool=$!
(read -r lifeline <&3; kill -KILL "$surfpool" 2>/dev/null) &
watcher=$!
wait "$surfpool"
status=$?
kill -KILL "$watcher" 2>/dev/null
exit "$status""#;

/// Failures while launching and waiting for an isolated Surfpool subprocess.
#[derive(Debug, thiserror::Error)]
pub(crate) enum StartupError {
	/// Ephemeral loopback port allocation failed before spawning Surfpool.
	#[error("allocate loopback ports: {0}")]
	PortAllocation(io::Error),
	/// Private scratch directory or log file setup failed.
	#[error("prepare Surfpool work directory: {0}")]
	WorkDirectory(io::Error),
	/// The `surfpool` CLI executable could not be found.
	#[error("Surfpool CLI `{executable}` was not found; install Surfpool or set PINA_SURFPOOL")]
	MissingExecutable { executable: String },
	/// Spawning or polling the Surfpool process failed.
	#[error("spawn Surfpool CLI: {0}")]
	Spawn(io::Error),
	/// Surfpool exited before its RPC server became ready.
	#[error("Surfpool exited before becoming ready ({status}):\n{log}")]
	Exited { status: String, log: String },
	/// Another Surfpool instance claimed the chosen loopback RPC port.
	#[error("Surfpool RPC port {port} was claimed by another instance")]
	PortConflict { port: u16 },
	/// Surfpool did not answer RPC readiness checks within the deadline.
	#[error("Surfpool did not become ready within {timeout:?}:\n{log}")]
	NotReady { timeout: Duration, log: String },
}

/// Optional CLI flags probed from `surfpool start --help`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct SurfpoolCapabilities {
	/// Whether `surfpool start` accepts `--genesis-hash <HASH>` (Surfpool 1.7+).
	pub(crate) genesis_hash: bool,
	/// Whether `surfpool start` accepts `--tpu-quic-port <PORT>` (Surfpool 1.8+).
	pub(crate) tpu_quic_port: bool,
}

/// Loopback ports allocated for one isolated Surfpool instance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct SurfnetPorts {
	pub(crate) rpc: u16,
	pub(crate) ws: u16,
	pub(crate) studio: u16,
}

impl SurfnetPorts {
	/// Ask the OS for three distinct free loopback ports.
	///
	/// All three listeners are held together so the ports cannot collide with
	/// one another, then dropped right before Surfpool binds them.
	pub(crate) fn allocate() -> io::Result<Self> {
		let listeners = [
			TcpListener::bind("127.0.0.1:0")?,
			TcpListener::bind("127.0.0.1:0")?,
			TcpListener::bind("127.0.0.1:0")?,
		];
		let port = |index: usize| listeners[index].local_addr().map(|address| address.port());

		Ok(Self {
			rpc: port(0)?,
			ws: port(1)?,
			studio: port(2)?,
		})
	}
}

/// Parameters for launching one offline Surfpool subprocess.
pub(crate) struct SurfnetLaunch<'a> {
	pub(crate) executable: &'a OsStr,
	pub(crate) ports: SurfnetPorts,
	pub(crate) payer_pubkey: Pubkey,
	pub(crate) airdrop_lamports: u64,
	pub(crate) genesis_hash: Option<Hash>,
	pub(crate) tpu_quic_port_ephemeral: bool,
	pub(crate) directory: &'a Path,
	pub(crate) ready_timeout: Duration,
}

/// Running offline Surfpool subprocess and its owned endpoints.
pub(crate) struct ManagedSurfnet {
	child: Option<Child>,
	rpc_url: String,
	ws_url: String,
	studio_url: String,
	payer: Keypair,
	temp_dir: Option<TempDir>,
}

impl Drop for ManagedSurfnet {
	fn drop(&mut self) {
		let _ = self.stop();
	}
}

impl ManagedSurfnet {
	/// Start an offline Surfpool CLI subprocess pre-funded for `payer`.
	pub(crate) fn start_offline(payer: Keypair) -> Result<Self, StartupError> {
		let executable = surfpool_executable();
		let capabilities = probe_capabilities(&executable)?;
		let _guard = STARTUP_LOCK
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		let temp_dir = TempDir::new().map_err(StartupError::WorkDirectory)?;
		let directory = temp_dir.path().to_path_buf();
		let ports = SurfnetPorts::allocate().map_err(StartupError::PortAllocation)?;
		let genesis_hash = capabilities.genesis_hash.then(Hash::new_unique);
		let launch = SurfnetLaunch {
			executable: &executable,
			ports,
			payer_pubkey: payer.pubkey(),
			airdrop_lamports: TEST_PAYER_AIRDROP_LAMPORTS,
			genesis_hash,
			tpu_quic_port_ephemeral: capabilities.tpu_quic_port,
			directory: &directory,
			ready_timeout: READY_TIMEOUT,
		};

		Self::spawn_and_wait(&launch, payer, Some(temp_dir))
	}

	/// Spawn Surfpool from an explicit launch configuration and wait until ready.
	pub(crate) fn spawn_and_wait(
		launch: &SurfnetLaunch<'_>,
		payer: Keypair,
		temp_dir: Option<TempDir>,
	) -> Result<Self, StartupError> {
		let log = launch.directory.join("surfpool.log");
		let stdout = File::create(&log).map_err(StartupError::WorkDirectory)?;
		let stderr = stdout.try_clone().map_err(StartupError::WorkDirectory)?;
		let child = supervised(launch.executable)
			.current_dir(launch.directory)
			.args(arguments(launch))
			.stdout(stdout)
			.stderr(stderr)
			.spawn()
			.map_err(|error| {
				if error.kind() == io::ErrorKind::NotFound {
					StartupError::MissingExecutable {
						executable: launch.executable.to_string_lossy().into_owned(),
					}
				} else {
					StartupError::Spawn(error)
				}
			})?;
		let rpc_url = format!("http://127.0.0.1:{}", launch.ports.rpc);
		let ws_url = format!("ws://127.0.0.1:{}", launch.ports.ws);
		let studio_url = format!("http://127.0.0.1:{}", launch.ports.studio);
		let mut surfnet = Self {
			child: Some(child),
			rpc_url,
			ws_url,
			studio_url,
			payer,
			temp_dir,
		};
		surfnet.wait_until_ready(
			launch.ports.rpc,
			launch.genesis_hash,
			launch.airdrop_lamports,
			launch.ready_timeout,
			&log,
		)?;

		Ok(surfnet)
	}

	/// Create a fresh RPC client pointed at this instance's loopback endpoint.
	pub(crate) fn rpc_client(&self) -> RpcClient {
		RpcClient::new(&self.rpc_url)
	}

	/// The pre-funded transaction payer keypair.
	pub(crate) const fn payer(&self) -> &Keypair {
		&self.payer
	}

	/// Stop the child process, wait for all listeners to close, and delete the
	/// scratch directory. Safe to call multiple times.
	pub(crate) fn stop(&mut self) -> Result<(), String> {
		if let Some(mut child) = self.child.take() {
			// On Unix, closing the lifeline pipe causes the supervisor to
			// `kill -KILL` Surfpool and exit only after reaping it.
			drop(child.stdin.take());

			#[cfg(not(unix))]
			let _ = child.kill();

			let _ = child.wait();
		}

		let deadline = Instant::now() + SHUTDOWN_TIMEOUT;
		let result = loop {
			if self.rpc_listeners_are_closed() {
				break Ok(());
			}

			if Instant::now() >= deadline {
				break Err(format!(
					"Surfpool listeners ({}, {}, {}) did not close within {SHUTDOWN_TIMEOUT:?}",
					self.rpc_url, self.ws_url, self.studio_url,
				));
			}

			std::thread::sleep(SHUTDOWN_PROBE_INTERVAL);
		};

		drop(self.temp_dir.take());
		result
	}

	fn rpc_listeners_are_closed(&self) -> bool {
		[
			self.rpc_url.as_str(),
			self.ws_url.as_str(),
			self.studio_url.as_str(),
		]
		.into_iter()
		.all(rpc_listener_is_closed)
	}

	fn wait_until_ready(
		&mut self,
		rpc_port: u16,
		expected_genesis: Option<Hash>,
		airdrop_lamports: u64,
		timeout: Duration,
		log: &Path,
	) -> Result<(), StartupError> {
		let probe = RpcClient::new_with_timeout(self.rpc_url.clone(), READY_PROBE_TIMEOUT);
		let payer_pubkey = self.payer.pubkey();
		let deadline = Instant::now() + timeout;

		loop {
			self.ensure_child_alive(log)?;

			let identity_ready = match expected_genesis {
				Some(expected) => {
					match probe.get_genesis_hash() {
						Ok(actual) if actual == expected => true,
						Ok(_) => return Err(StartupError::PortConflict { port: rpc_port }),
						Err(_) => false,
					}
				}
				None => probe.get_health().is_ok(),
			};

			if identity_ready {
				let funded = airdrop_lamports == 0
					|| probe
						.get_balance(&payer_pubkey)
						.is_ok_and(|balance| balance >= airdrop_lamports);
				if funded {
					self.ensure_child_alive(log)?;
					return Ok(());
				}
			}

			if Instant::now() >= deadline {
				return Err(StartupError::NotReady {
					timeout,
					log: log_tail(log),
				});
			}

			std::thread::sleep(READY_PROBE_INTERVAL);
		}
	}

	fn ensure_child_alive(&mut self, log: &Path) -> Result<(), StartupError> {
		let Some(child) = self.child.as_mut() else {
			return Ok(());
		};

		if let Some(status) = child.try_wait().map_err(StartupError::Spawn)? {
			self.child = None;
			return Err(StartupError::Exited {
				status: status.to_string(),
				log: log_tail(log),
			});
		}

		Ok(())
	}
}

/// Whether a failed Surfpool startup is worth one more attempt with fresh ports.
///
/// Only failures that leave no live instance behind and can stem from a
/// loopback port race qualify: an ephemeral port-allocation error, a detected
/// RPC port conflict, or an early child exit before readiness (such as
/// `AddrInUse` on the WebSocket or Studio port). Missing executables, scratch
/// directory failures, spawn errors, and readiness timeouts are never retried.
pub(crate) const fn is_retryable_startup_failure(error: &StartupError) -> bool {
	matches!(
		error,
		StartupError::PortAllocation(_)
			| StartupError::PortConflict { .. }
			| StartupError::Exited { .. }
	)
}

/// Resolve the `surfpool` CLI executable from `PINA_SURFPOOL` or `PATH`.
pub(crate) fn surfpool_executable() -> OsString {
	match std::env::var_os("PINA_SURFPOOL") {
		Some(value) if !value.is_empty() => value,
		_ => OsString::from("surfpool"),
	}
}

/// Probe `surfpool start --help` to detect optional CLI flags and verify that
/// the executable exists.
pub(crate) fn probe_capabilities(executable: &OsStr) -> Result<SurfpoolCapabilities, StartupError> {
	let output = Command::new(executable)
		.args(["start", "--help"])
		.stdin(Stdio::null())
		.output()
		.map_err(|error| {
			if error.kind() == io::ErrorKind::NotFound {
				StartupError::MissingExecutable {
					executable: executable.to_string_lossy().into_owned(),
				}
			} else {
				StartupError::Spawn(error)
			}
		})?;
	let stdout = String::from_utf8_lossy(&output.stdout);
	let stderr = String::from_utf8_lossy(&output.stderr);

	Ok(parse_capabilities(&stdout, &stderr))
}

/// Parse optional CLI flags from `surfpool start --help` output.
pub(crate) fn parse_capabilities(stdout: &str, stderr: &str) -> SurfpoolCapabilities {
	let has_flag = |flag: &str| stdout.contains(flag) || stderr.contains(flag);

	SurfpoolCapabilities {
		genesis_hash: has_flag("--genesis-hash"),
		tpu_quic_port: has_flag("--tpu-quic-port"),
	}
}

/// Build `surfpool start` arguments for a quiet, offline, transaction-mode
/// test instance.
///
/// - `--offline`: never contacts a remote RPC datasource.
/// - `--no-tui`, `--no-studio`, `--no-deploy`, `--disable-instruction-profiling`:
///   keeps the process headless, fast, and independent of any local `txtx.yml`.
/// - `--block-production-mode transaction`: produces blocks only when
///   transactions arrive, avoiding timer-driven slot drift in timing tests.
/// - `--studio-port`: allocated even with `--no-studio` because Surfpool 1.6
///   and 1.7 still bind the studio listener.
/// - `--db :memory:`: avoids writing persistent SQLite files to disk.
pub(crate) fn arguments(launch: &SurfnetLaunch<'_>) -> Vec<OsString> {
	let mut arguments: Vec<OsString> = [
		"start",
		"--offline",
		"--host",
		"127.0.0.1",
		"--no-tui",
		"--no-studio",
		"--no-deploy",
		"--disable-instruction-profiling",
		"--block-production-mode",
		"transaction",
		"--slot-time",
		"1",
		"--db",
		":memory:",
	]
	.into_iter()
	.map(OsString::from)
	.collect();

	arguments.push(OsString::from("--airdrop"));
	arguments.push(OsString::from(launch.payer_pubkey.to_string()));
	arguments.push(OsString::from("--airdrop-amount"));
	arguments.push(OsString::from(launch.airdrop_lamports.to_string()));

	for (flag, port) in [
		("--port", launch.ports.rpc),
		("--ws-port", launch.ports.ws),
		("--studio-port", launch.ports.studio),
	] {
		arguments.push(OsString::from(flag));
		arguments.push(OsString::from(port.to_string()));
	}

	if launch.tpu_quic_port_ephemeral {
		arguments.push(OsString::from("--tpu-quic-port"));
		arguments.push(OsString::from("0"));
	}

	if let Some(genesis_hash) = launch.genesis_hash {
		arguments.push(OsString::from("--genesis-hash"));
		arguments.push(OsString::from(genesis_hash.to_string()));
	}

	arguments.push(OsString::from("--log-path"));
	arguments.push(launch.directory.join("logs").into_os_string());
	arguments
}

/// The command that runs Surfpool, under the lifeline supervisor on Unix.
#[cfg(unix)]
fn supervised(executable: &OsStr) -> Command {
	let mut command = Command::new("/bin/sh");
	command
		.arg("-c")
		.arg(SUPERVISOR)
		.arg(executable)
		.stdin(Stdio::piped());
	command
}

#[cfg(not(unix))]
fn supervised(executable: &OsStr) -> Command {
	let mut command = Command::new(executable);
	command.stdin(Stdio::null());
	command
}

/// Return whether the listener behind a `scheme://host:port` URL is gone.
///
/// A refused connection proves the port stopped accepting connections. Parsing
/// failures and timeouts stay pessimistic so `stop` keeps waiting.
pub(crate) fn rpc_listener_is_closed(url: &str) -> bool {
	let Some(address) = url
		.rsplit_once("://")
		.and_then(|(_, address)| address.parse::<SocketAddr>().ok())
	else {
		return false;
	};

	match TcpStream::connect_timeout(&address, SHUTDOWN_PROBE_TIMEOUT) {
		Ok(_) => false,
		Err(error) => error.kind() == io::ErrorKind::ConnectionRefused,
	}
}

/// Read the last lines of Surfpool's log, stripped of ANSI escape codes, for
/// diagnostics when startup fails.
fn log_tail(path: &Path) -> String {
	let Ok(text) = read_tail(path) else {
		return "(Surfpool wrote no readable log)".to_owned();
	};
	let lines = text.lines().map(clean_log_line).collect::<Vec<_>>();

	lines[lines.len().saturating_sub(LOG_TAIL_LINES)..].join("\n")
}

fn read_tail(path: &Path) -> io::Result<String> {
	let mut file = File::open(path)?;
	let length = file.metadata()?.len();
	file.seek(SeekFrom::Start(length.saturating_sub(LOG_TAIL_BYTES)))?;
	let mut bytes = Vec::new();
	file.read_to_end(&mut bytes)?;

	Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Drop ANSI CSI escape sequences and escape control characters so a log line
/// stays readable in test output.
fn clean_log_line(line: &str) -> String {
	let mut cleaned = String::with_capacity(line.len());
	let mut characters = line.chars().peekable();

	while let Some(character) = characters.next() {
		if character == '\u{1b}' && characters.peek() == Some(&'[') {
			characters.next();
			for terminator in characters.by_ref() {
				if ('\u{40}'..='\u{7e}').contains(&terminator) {
					break;
				}
			}
			continue;
		}

		if character.is_control() {
			for escaped in character.escape_default() {
				cleaned.push(escaped);
			}
		} else {
			cleaned.push(character);
		}
	}

	cleaned
}
