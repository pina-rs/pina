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
use std::path::PathBuf;
use std::process::Child;
use std::process::Command;
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::Once;
use std::time::Duration;
use std::time::Instant;

use solana_hash::Hash;
use solana_keypair::Keypair;
use solana_pubkey::Pubkey;
use solana_rpc_client::rpc_client::RpcClient;
use solana_signer::Signer as _;
use tempfile::TempDir;

/// The pinned Surfpool CLI release version supported by `pina_test`.
pub const SURFPOOL_VERSION: &str = "1.8.0";

/// Feature gate ID for SIMD-0449 (direct account pointers in program input).
///
/// Surfpool's offline mode leaves this feature disabled by default through
/// v1.8.0, so `pina_test` activates it via `--feature` whenever the Surfpool
/// CLI supports that flag.
pub(crate) const SIMD_0449_FEATURE_ID: &str = "ptr9umikaeAS7ZBBp2fsfRhie16F1V2jCKA2y6gXNAK";

/// Feature-gate address for SIMD-0512 (`sol_sha512` syscall), active on Solana
/// mainnet since epoch 1103 and enabled explicitly on offline Surfpool
/// instances when `--feature` is available.
pub const SIMD_0512_SHA512_SYSCALL_FEATURE: &str = "s512oDwgx8hjMnaQjXfqqrZroVj4HvC6TkN3iSSWXCh";

/// Default SVM feature gates activated on every offline Surfpool instance.
const DEFAULT_SURFPOOL_FEATURES: &[&str] =
	&[SIMD_0449_FEATURE_ID, SIMD_0512_SHA512_SYSCALL_FEATURE];

/// Environment variable overriding the Surfpool CLI executable path.
pub const PINA_SURFPOOL_ENV: &str = "PINA_SURFPOOL";

/// Environment variable overriding Pina's managed Surfpool cache directory.
pub const PINA_SURFPOOL_CACHE_DIR: &str = "PINA_SURFPOOL_CACHE_DIR";

/// Default startup airdrop granted to the deterministic test payer (10 SOL),
/// matching `surfpool-sdk`'s default payer funding.
pub(crate) const TEST_PAYER_AIRDROP_LAMPORTS: u64 = 10_000_000_000;

/// How long a single startup readiness probe may wait for an RPC response.
const READY_PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// Delay between readiness probes while Surfpool initializes.
const READY_PROBE_INTERVAL: Duration = Duration::from_millis(50);

/// Maximum time to wait for a newly spawned Surfpool instance to answer RPC
/// requests and expose the pre-funded payer balance.
const READY_TIMEOUT: Duration = Duration::from_secs(15);

/// How long [`ManagedSurfnet::stop`] waits for RPC listeners to close.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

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

/// Emit the PATH-fallback warning at most once per test process.
static PATH_FALLBACK_WARNING: Once = Once::new();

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
	/// No Surfpool executable was found in `PINA_SURFPOOL`, Pina's managed
	/// cache, or `PATH`.
	#[error(
		"Surfpool CLI was not found in `{PINA_SURFPOOL_ENV}`, Pina's managed cache \
		 ({cache_path}), or `PATH`.\nRun `pina tools install surfpool` (or `pina tools install \
		 --all`) to install Surfpool v{SURFPOOL_VERSION} into Pina's managed cache, or set \
		 `{PINA_SURFPOOL_ENV}` to an existing binary."
	)]
	MissingSurfpool { cache_path: String },
	/// The configured `surfpool` CLI executable could not be found.
	#[error(
		"Surfpool CLI `{executable}` was not found; check `{PINA_SURFPOOL_ENV}` or run `pina \
		 tools install surfpool` (or `pina tools install --all`) to install Surfpool \
		 v{SURFPOOL_VERSION} into Pina's managed cache"
	)]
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
	/// Whether `surfpool start` accepts `--feature <FEATURE_PUBKEY>`.
	pub(crate) feature_flag: bool,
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
	pub(crate) features: &'a [&'a str],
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
	stopped: bool,
	wait_for_listeners_on_stop: bool,
}

impl ManagedSurfnet {
	/// Start an offline Surfpool CLI subprocess pre-funded for `payer`.
	pub(crate) fn start_offline(payer: Keypair) -> Result<Self, StartupError> {
		let resolved = resolve_surfpool()?;
		maybe_warn_path_fallback(
			&PATH_FALLBACK_WARNING,
			&mut io::stderr(),
			resolved.origin,
			&resolved.executable,
		);
		let executable = resolve_relative_executable(
			&resolved.executable,
			std::env::current_dir().ok().as_deref(),
		);
		let capabilities = probe_capabilities(&executable)?;
		let _guard = STARTUP_LOCK
			.lock()
			.unwrap_or_else(std::sync::PoisonError::into_inner);
		let temp_dir = TempDir::new().map_err(StartupError::WorkDirectory)?;
		let directory = temp_dir.path().to_path_buf();
		let ports = SurfnetPorts::allocate().map_err(StartupError::PortAllocation)?;
		let genesis_hash = capabilities.genesis_hash.then(Hash::new_unique);
		let features = if capabilities.feature_flag {
			DEFAULT_SURFPOOL_FEATURES
		} else {
			&[]
		};
		let launch = SurfnetLaunch {
			executable: &executable,
			ports,
			payer_pubkey: payer.pubkey(),
			airdrop_lamports: TEST_PAYER_AIRDROP_LAMPORTS,
			genesis_hash,
			tpu_quic_port_ephemeral: capabilities.tpu_quic_port,
			features,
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
		let executable =
			resolve_relative_executable(launch.executable, std::env::current_dir().ok().as_deref());
		let log = launch.directory.join("surfpool.log");
		let stdout = File::create(&log).map_err(StartupError::WorkDirectory)?;
		let stderr = stdout.try_clone().map_err(StartupError::WorkDirectory)?;
		let child = supervised(&executable)
			.env_remove("SURFPOOL_NETWORK_HOST")
			.current_dir(launch.directory)
			.args(arguments(launch))
			.stdout(stdout)
			.stderr(stderr)
			.spawn()
			.map_err(|error| classify_spawn_error(&executable, error))?;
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
			stopped: false,
			wait_for_listeners_on_stop: true,
		};
		if let Err(error) = surfnet.wait_until_ready(
			launch.ports.rpc,
			launch.genesis_hash,
			launch.airdrop_lamports,
			launch.ready_timeout,
			&log,
		) {
			surfnet.wait_for_listeners_on_stop = false;
			let _ = surfnet.stop();
			return Err(error);
		}

		Ok(surfnet)
	}

	/// Loopback RPC URL for this instance.
	#[cfg(test)]
	pub(crate) fn rpc_url(&self) -> &str {
		&self.rpc_url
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
		if self.stopped {
			return Ok(());
		}

		if let Some(mut child) = self.child.take() {
			// On Unix, closing the lifeline pipe causes the supervisor to
			// `kill -KILL` Surfpool and exit only after reaping it.
			drop(child.stdin.take());

			#[cfg(not(unix))]
			let _ = child.kill();

			let _ = child.wait();
		}

		let result = if self.wait_for_listeners_on_stop {
			self.wait_for_listeners_closed(SHUTDOWN_TIMEOUT)
		} else {
			Ok(())
		};

		drop(self.temp_dir.take());
		self.stopped = true;
		result
	}

	fn wait_for_listeners_closed(&self, timeout: Duration) -> Result<(), String> {
		let deadline = Instant::now() + timeout;
		loop {
			if self.rpc_listeners_are_closed() {
				return Ok(());
			}

			if Instant::now() >= deadline {
				return Err(format!(
					"Surfpool listeners ({}, {}, {}) did not close within {timeout:?}",
					self.rpc_url, self.ws_url, self.studio_url,
				));
			}

			std::thread::sleep(SHUTDOWN_PROBE_INTERVAL);
		}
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

/// Where a resolved Surfpool executable came from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SurfpoolOrigin {
	/// Explicit `PINA_SURFPOOL` environment variable override.
	EnvOverride,
	/// Pina's managed per-user Surfpool cache directory.
	ManagedCache,
	/// Fallback executable discovered on `PATH`.
	Path,
}

/// A resolved Surfpool CLI executable and its discovery origin.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ResolvedSurfpool {
	pub(crate) executable: OsString,
	pub(crate) origin: SurfpoolOrigin,
}

/// Resolve the `surfpool` CLI executable using Pina's lookup precedence:
///
/// 1. `PINA_SURFPOOL` environment variable (takes precedence).
/// 2. Pina's managed per-user cache (`<cache>/pina/surfpool/<version>/surfpool`).
/// 3. `PATH` fallback (caller should warn the user).
pub(crate) fn resolve_surfpool() -> Result<ResolvedSurfpool, StartupError> {
	let env_override = std::env::var_os(PINA_SURFPOOL_ENV);
	let cache_root = surfpool_cache_root();
	let path_env = std::env::var_os("PATH");

	resolve_surfpool_from(
		env_override.as_deref(),
		cache_root.as_deref(),
		path_env.as_deref(),
	)
}

/// Pure lookup helper for [`resolve_surfpool`] so precedence and error paths
/// can be unit tested without mutating process environment variables.
pub(crate) fn resolve_surfpool_from(
	env_override: Option<&OsStr>,
	cache_root: Option<&Path>,
	path_env: Option<&OsStr>,
) -> Result<ResolvedSurfpool, StartupError> {
	if let Some(executable) = env_override.filter(|value| !value.is_empty()) {
		return Ok(ResolvedSurfpool {
			executable: executable.to_os_string(),
			origin: SurfpoolOrigin::EnvOverride,
		});
	}

	let managed_path = cache_root.map(managed_surfpool_path);
	if let Some(path) = managed_path
		.as_ref()
		.filter(|path| is_executable_file(path))
	{
		return Ok(ResolvedSurfpool {
			executable: path.as_os_str().to_os_string(),
			origin: SurfpoolOrigin::ManagedCache,
		});
	}

	if let Some(path) = path_env.and_then(|value| find_in_path(value, surfpool_binary_name())) {
		return Ok(ResolvedSurfpool {
			executable: path.into_os_string(),
			origin: SurfpoolOrigin::Path,
		});
	}

	let cache_path = managed_path.map_or_else(
		|| "<no per-user cache directory on this platform>".to_owned(),
		|path| path.display().to_string(),
	);

	Err(StartupError::MissingSurfpool { cache_path })
}

/// Resolve an explicit relative executable path (such as `./tools/surfpool`)
/// against `cwd` before launching Surfpool inside a temporary working
/// directory, while preserving bare executable names for `PATH` lookup.
pub(crate) fn resolve_relative_executable(executable: &OsStr, cwd: Option<&Path>) -> OsString {
	let path = Path::new(executable);
	if path.components().count() > 1
		&& let Some(base) = cwd
	{
		return base.join(path).into_os_string();
	}

	executable.to_os_string()
}

fn classify_spawn_error(executable: &OsStr, error: io::Error) -> StartupError {
	if error.kind() == io::ErrorKind::NotFound {
		StartupError::MissingExecutable {
			executable: executable.to_string_lossy().into_owned(),
		}
	} else {
		StartupError::Spawn(error)
	}
}

/// Format the warning emitted when Surfpool is resolved from `PATH` instead of
/// `PINA_SURFPOOL` or Pina's managed cache.
pub(crate) fn path_fallback_warning(executable: &OsStr) -> String {
	format!(
		"warning: using Surfpool from PATH ({}) instead of Pina's managed Surfpool \
		 v{SURFPOOL_VERSION}.\nRun `pina tools install surfpool` (or `pina tools install --all`) \
		 to install the pinned version into Pina's managed cache, or set `{PINA_SURFPOOL_ENV}` to \
		 silence this warning.",
		executable.to_string_lossy()
	)
}

/// Emit the `PATH`-fallback warning at most once per `once` guard.
fn maybe_warn_path_fallback(
	once: &Once,
	writer: &mut impl io::Write,
	origin: SurfpoolOrigin,
	executable: &OsStr,
) {
	if origin == SurfpoolOrigin::Path {
		once.call_once(|| {
			let _ = writeln!(writer, "{}", path_fallback_warning(executable));
		});
	}
}

/// Return Pina's managed Surfpool cache root directory.
pub(crate) fn surfpool_cache_root() -> Option<PathBuf> {
	let env_override = std::env::var_os(PINA_SURFPOOL_CACHE_DIR);
	surfpool_cache_root_from(env_override.as_deref(), platform_cache_directory())
}

fn surfpool_cache_root_from(
	env_override: Option<&OsStr>,
	platform_cache: Option<PathBuf>,
) -> Option<PathBuf> {
	if let Some(directory) = env_override.filter(|value| !value.is_empty()) {
		return Some(PathBuf::from(directory));
	}

	platform_cache.map(|directory| directory.join("pina").join("surfpool"))
}

/// Return the managed Surfpool binary path under `cache_root`.
pub(crate) fn managed_surfpool_path(cache_root: &Path) -> PathBuf {
	cache_root
		.join(SURFPOOL_VERSION)
		.join(surfpool_binary_name())
}

/// Return the platform-specific Surfpool binary filename.
pub(crate) const fn surfpool_binary_name() -> &'static str {
	#[cfg(windows)]
	{
		"surfpool.exe"
	}

	#[cfg(not(windows))]
	{
		"surfpool"
	}
}

/// Search a `PATH`-formatted variable for an executable named `binary_name`.
pub(crate) fn find_in_path(path_env: &OsStr, binary_name: &str) -> Option<PathBuf> {
	for directory in std::env::split_paths(path_env) {
		if directory.as_os_str().is_empty() {
			continue;
		}
		let candidate = directory.join(binary_name);
		if is_executable_file(&candidate) {
			return Some(candidate);
		}
	}

	None
}

/// Return whether `path` is an executable regular file.
pub(crate) fn is_executable_file(path: &Path) -> bool {
	if !path.is_file() {
		return false;
	}

	#[cfg(unix)]
	{
		use std::os::unix::fs::PermissionsExt;

		std::fs::metadata(path).is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0)
	}

	#[cfg(not(unix))]
	{
		true
	}
}

/// Return the per-user cache directory for the current platform, matching
/// `pina_cli`'s managed cache layout.
fn platform_cache_directory() -> Option<PathBuf> {
	let local_app_data = std::env::var_os("LOCALAPPDATA");
	let xdg_cache_home = std::env::var_os("XDG_CACHE_HOME");
	let home = std::env::var_os("HOME");

	platform_cache_directory_for(
		std::env::consts::OS,
		local_app_data.as_deref(),
		xdg_cache_home.as_deref(),
		home.as_deref(),
	)
}

fn platform_cache_directory_for(
	os: &str,
	local_app_data: Option<&OsStr>,
	xdg_cache_home: Option<&OsStr>,
	home: Option<&OsStr>,
) -> Option<PathBuf> {
	match os {
		"windows" => {
			local_app_data
				.filter(|value| !value.is_empty())
				.map(PathBuf::from)
		}
		"macos" => {
			home.filter(|value| !value.is_empty())
				.map(|home| PathBuf::from(home).join("Library").join("Caches"))
		}
		_ => {
			if let Some(directory) = xdg_cache_home.filter(|value| !value.is_empty()) {
				return Some(PathBuf::from(directory));
			}

			home.filter(|value| !value.is_empty())
				.map(|home| PathBuf::from(home).join(".cache"))
		}
	}
}

/// Probe `surfpool start --help` to detect optional CLI flags and verify that
/// the executable exists.
pub(crate) fn probe_capabilities(executable: &OsStr) -> Result<SurfpoolCapabilities, StartupError> {
	let output = Command::new(executable)
		.args(["start", "--help"])
		.stdin(Stdio::null())
		.output()
		.map_err(|error| classify_spawn_error(executable, error))?;
	let stdout = String::from_utf8_lossy(&output.stdout);
	let stderr = String::from_utf8_lossy(&output.stderr);

	Ok(parse_capabilities(&stdout, &stderr))
}

/// Parse optional CLI flags from `surfpool start --help` output.
pub(crate) fn parse_capabilities(stdout: &str, stderr: &str) -> SurfpoolCapabilities {
	let has_flag = |flag: &str| has_cli_flag(stdout, flag) || has_cli_flag(stderr, flag);

	SurfpoolCapabilities {
		genesis_hash: has_flag("--genesis-hash"),
		tpu_quic_port: has_flag("--tpu-quic-port"),
		feature_flag: has_flag("--feature"),
	}
}

/// Return whether `flag` appears as a standalone CLI flag token in `text`.
fn has_cli_flag(text: &str, flag: &str) -> bool {
	text.match_indices(flag).any(|(start, _)| {
		let before_ok = text[..start]
			.chars()
			.next_back()
			.is_none_or(|character| character.is_whitespace() || character == ',');
		let after_ok = text[start + flag.len()..]
			.chars()
			.next()
			.is_none_or(|character| character.is_whitespace() || character == '=');
		before_ok && after_ok
	})
}

/// Build `surfpool start` arguments for a quiet, offline, transaction-mode
/// test instance.
///
/// - `--offline`: never contacts a remote RPC datasource.
/// - `--no-tui`, `--no-studio`, `--no-deploy`, `--disable-instruction-profiling`:
///   keeps the process headless, fast, and independent of any local `txtx.yml`.
/// - `--block-production-mode transaction`: produces blocks only when
///   transactions arrive, avoiding timer-driven slot drift in timing tests.
/// - `--studio-port`: allocated even with `--no-studio` because Surfpool 1.6+
///   still binds the studio listener.
/// - `--db :memory:`: avoids writing persistent SQLite files to disk.
/// - `--feature`: activates required mainnet feature gates (such as SIMD-0449
///   direct account pointers and SIMD-0512 `sol_sha512`) not yet included in
///   `LiteSVM`'s baked-in feature set.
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

	for feature in launch.features {
		arguments.push(OsString::from("--feature"));
		arguments.push(OsString::from(feature));
	}

	arguments.push(OsString::from("--log-path"));
	arguments.push(launch.directory.join("logs").into_os_string());
	arguments
}

/// The command that runs Surfpool, under the lifeline supervisor on Unix.
fn supervised(executable: &OsStr) -> Command {
	#[cfg(unix)]
	{
		let mut command = Command::new("/bin/sh");
		command
			.arg("-c")
			.arg(SUPERVISOR)
			.arg(executable)
			.stdin(Stdio::piped());
		command
	}

	#[cfg(not(unix))]
	{
		let mut command = Command::new(executable);
		command.stdin(Stdio::null());
		command
	}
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
	file.take(LOG_TAIL_BYTES).read_to_end(&mut bytes)?;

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

#[cfg(test)]
mod tests {
	use std::io::Write as _;
	use std::sync::Arc;
	use std::sync::atomic::AtomicBool;
	use std::sync::atomic::AtomicUsize;
	use std::sync::atomic::Ordering;

	use super::*;

	fn fake_rpc_server(
		genesis_hash: Hash,
		balances: Vec<Option<u64>>,
	) -> (u16, Arc<AtomicBool>, std::thread::JoinHandle<()>) {
		let listener = TcpListener::bind("127.0.0.1:0")
			.unwrap_or_else(|error| panic!("bind mock rpc: {error}"));
		let port = listener
			.local_addr()
			.unwrap_or_else(|error| panic!("mock rpc addr: {error}"))
			.port();
		let stop = Arc::new(AtomicBool::new(false));
		let stop_flag = Arc::clone(&stop);
		let balance_calls = AtomicUsize::new(0);
		let handle = std::thread::spawn(move || {
			while !stop_flag.load(Ordering::Relaxed) {
				let Ok((mut stream, _)) = listener.accept() else {
					break;
				};
				if stop_flag.load(Ordering::Relaxed) {
					break;
				}
				let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
				let mut buffer = [0_u8; 4096];
				let read = stream.read(&mut buffer).unwrap_or(0);
				let request = String::from_utf8_lossy(&buffer[..read]);
				let body = if request.contains("getGenesisHash") {
					serde_json::json!({
						"jsonrpc": "2.0",
						"result": genesis_hash.to_string(),
						"id": 1
					})
					.to_string()
				} else if request.contains("getHealth") {
					serde_json::json!({
						"jsonrpc": "2.0",
						"result": "ok",
						"id": 1
					})
					.to_string()
				} else if request.contains("getBalance") {
					let index = balance_calls.fetch_add(1, Ordering::Relaxed);
					let entry = balances
						.get(index)
						.copied()
						.or_else(|| balances.last().copied())
						.flatten();
					match entry {
						Some(lamports) => {
							serde_json::json!({
								"jsonrpc": "2.0",
								"result": {
									"context": { "slot": 1 },
									"value": lamports
								},
								"id": 1
							})
							.to_string()
						}
						None => {
							serde_json::json!({
								"jsonrpc": "2.0",
								"error": { "code": -32000, "message": "balance unavailable" },
								"id": 1
							})
							.to_string()
						}
					}
				} else {
					serde_json::json!({
						"jsonrpc": "2.0",
						"error": { "code": -32601, "message": "method not found" },
						"id": 1
					})
					.to_string()
				};
				let response = format!(
					"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
					 {}\r\nConnection: close\r\n\r\n{body}",
					body.len()
				);
				let _ = stream.write_all(response.as_bytes());
				let _ = stream.flush();
			}
		});
		(port, stop, handle)
	}

	fn stop_fake_server(port: u16, stop: &AtomicBool, handle: std::thread::JoinHandle<()>) {
		stop.store(true, Ordering::Relaxed);
		let _ = TcpStream::connect(("127.0.0.1", port));
		let _ = handle.join();
	}

	#[test]
	fn spawn_errors_relative_paths_and_path_warning_are_handled() {
		assert!(matches!(
			classify_spawn_error(
				OsStr::new("missing-bin"),
				io::Error::new(io::ErrorKind::NotFound, "not found")
			),
			StartupError::MissingExecutable { executable } if executable == "missing-bin"
		));
		assert!(matches!(
			classify_spawn_error(
				OsStr::new("denied-bin"),
				io::Error::new(io::ErrorKind::PermissionDenied, "denied")
			),
			StartupError::Spawn(_)
		));

		assert_eq!(
			resolve_relative_executable(OsStr::new("surfpool"), Some(Path::new("/work"))),
			OsString::from("surfpool")
		);
		assert_eq!(
			resolve_relative_executable(OsStr::new("./bin/surfpool"), Some(Path::new("/work"))),
			OsString::from("/work/./bin/surfpool")
		);
		assert_eq!(
			resolve_relative_executable(OsStr::new("/abs/surfpool"), Some(Path::new("/work"))),
			OsString::from("/abs/surfpool")
		);
		assert_eq!(
			resolve_relative_executable(OsStr::new("./bin/surfpool"), None),
			OsString::from("./bin/surfpool")
		);

		let once = Once::new();
		let mut buffer = Vec::new();
		maybe_warn_path_fallback(
			&once,
			&mut buffer,
			SurfpoolOrigin::EnvOverride,
			OsStr::new("/custom/surfpool"),
		);
		maybe_warn_path_fallback(
			&once,
			&mut buffer,
			SurfpoolOrigin::ManagedCache,
			OsStr::new("/cache/surfpool"),
		);
		assert_eq!(buffer, Vec::<u8>::new());

		maybe_warn_path_fallback(
			&once,
			&mut buffer,
			SurfpoolOrigin::Path,
			OsStr::new("/usr/bin/surfpool"),
		);
		let first_len = buffer.len();
		assert!(String::from_utf8_lossy(&buffer).contains("warning: using Surfpool from PATH"));

		maybe_warn_path_fallback(
			&once,
			&mut buffer,
			SurfpoolOrigin::Path,
			OsStr::new("/usr/bin/surfpool"),
		);
		assert_eq!(buffer.len(), first_len, "PATH warning must emit once");
	}

	#[test]
	fn cache_root_platform_dirs_and_executable_checks_work() {
		assert_eq!(
			surfpool_cache_root_from(Some(OsStr::new("/custom")), None),
			Some(PathBuf::from("/custom"))
		);
		assert_eq!(
			surfpool_cache_root_from(Some(OsStr::new("")), Some(PathBuf::from("/base"))),
			Some(PathBuf::from("/base/pina/surfpool"))
		);
		assert_eq!(surfpool_cache_root_from(None, None), None);
		assert!(
			surfpool_cache_root().is_some_and(|root| !root.as_os_str().is_empty()),
			"active host environment should expose a non-empty Surfpool cache root"
		);

		assert_eq!(
			platform_cache_directory_for(
				"windows",
				Some(OsStr::new("C:\\Users\\dev\\AppData\\Local")),
				None,
				None,
			),
			Some(PathBuf::from("C:\\Users\\dev\\AppData\\Local"))
		);
		assert_eq!(
			platform_cache_directory_for("windows", Some(OsStr::new("")), None, None),
			None
		);
		assert_eq!(
			platform_cache_directory_for("macos", None, None, Some(OsStr::new("/Users/dev"))),
			Some(PathBuf::from("/Users/dev/Library/Caches"))
		);
		assert_eq!(
			platform_cache_directory_for("macos", None, None, Some(OsStr::new(""))),
			None
		);
		assert_eq!(
			platform_cache_directory_for(
				"linux",
				None,
				Some(OsStr::new("/xdg-cache")),
				Some(OsStr::new("/home/dev")),
			),
			Some(PathBuf::from("/xdg-cache"))
		);
		assert_eq!(
			platform_cache_directory_for(
				"linux",
				None,
				Some(OsStr::new("")),
				Some(OsStr::new("/home/dev")),
			),
			Some(PathBuf::from("/home/dev/.cache"))
		);
		assert_eq!(
			platform_cache_directory_for("linux", None, None, Some(OsStr::new(""))),
			None
		);
		assert!(
			platform_cache_directory().is_some_and(|dir| !dir.as_os_str().is_empty()),
			"active host environment should resolve a non-empty platform cache directory"
		);

		let temp = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
		assert!(!is_executable_file(&temp.path().join("missing")));
		assert!(!is_executable_file(temp.path()));

		let file_path = temp.path().join("tool");
		std::fs::write(&file_path, b"#!/bin/sh\n")
			.unwrap_or_else(|error| panic!("write file: {error}"));

		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt;

			std::fs::set_permissions(&file_path, std::fs::Permissions::from_mode(0o644))
				.unwrap_or_else(|error| panic!("chmod 644: {error}"));
			assert!(!is_executable_file(&file_path));

			std::fs::set_permissions(&file_path, std::fs::Permissions::from_mode(0o755))
				.unwrap_or_else(|error| panic!("chmod 755: {error}"));
			assert!(is_executable_file(&file_path));
		}
	}

	#[test]
	fn log_tail_read_tail_and_clean_log_line_handle_ansi_controls_and_caps() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
		let missing = temp.path().join("missing.log");
		assert_eq!(log_tail(&missing), "(Surfpool wrote no readable log)");
		assert!(read_tail(&missing).is_err());

		assert_eq!(clean_log_line("plain [ok]"), "plain [ok]");
		assert_eq!(clean_log_line("\u{1b}[31merr\u{1b}[0m"), "err");
		assert_eq!(clean_log_line("\u{1b}x\t\r"), "\\u{1b}x\\t\\r");

		let log_path = temp.path().join("surfpool.log");
		let lines = (0..25)
			.map(|index| format!("\u{1b}[32mline-{index}\u{1b}[0m"))
			.collect::<Vec<_>>()
			.join("\n");
		std::fs::write(&log_path, &lines).unwrap_or_else(|error| panic!("write log: {error}"));
		let tail = log_tail(&log_path);
		assert!(!tail.contains("line-4"), "{tail}");
		assert!(tail.contains("line-5"), "{tail}");
		assert!(tail.contains("line-24"), "{tail}");

		let tail_bytes = usize::try_from(LOG_TAIL_BYTES)
			.unwrap_or_else(|error| panic!("convert tail limit: {error}"));
		let big_path = temp.path().join("big.log");
		let big = format!("{}END", "a".repeat(tail_bytes + 500));
		std::fs::write(&big_path, &big).unwrap_or_else(|error| panic!("write big log: {error}"));
		let tailed = read_tail(&big_path).unwrap_or_else(|error| panic!("read tail: {error}"));
		assert_eq!(tailed.len(), tail_bytes);
		assert!(tailed.ends_with("END"));
	}

	#[test]
	fn listener_close_probes_and_wait_timeout_behave_accurately() {
		assert!(!rpc_listener_is_closed("not-a-url"));
		assert!(!rpc_listener_is_closed("http://not-an-ip:8899"));

		let listener = TcpListener::bind("127.0.0.1:0")
			.unwrap_or_else(|error| panic!("bind test listener: {error}"));
		let port = listener
			.local_addr()
			.unwrap_or_else(|error| panic!("listener addr: {error}"))
			.port();
		let url = format!("http://127.0.0.1:{port}");
		assert!(!rpc_listener_is_closed(&url));

		let free_ports = SurfnetPorts::allocate().unwrap_or_else(|error| panic!("ports: {error}"));
		let surfnet = ManagedSurfnet {
			child: None,
			rpc_url: url.clone(),
			ws_url: format!("ws://127.0.0.1:{}", free_ports.ws),
			studio_url: format!("http://127.0.0.1:{}", free_ports.studio),
			payer: Keypair::new(),
			temp_dir: None,
			stopped: false,
			wait_for_listeners_on_stop: true,
		};

		// Active listener times out when it never closes.
		let err = surfnet
			.wait_for_listeners_closed(Duration::from_millis(80))
			.expect_err("open listener must time out");
		assert!(err.contains("did not close"), "{err}");

		// Closing the listener shortly after waiting starts succeeds within deadline.
		let closer = std::thread::spawn(move || {
			std::thread::sleep(Duration::from_millis(30));
			drop(listener);
		});
		assert!(
			surfnet
				.wait_for_listeners_closed(Duration::from_millis(500))
				.is_ok()
		);
		let _ = closer.join();
		assert!(rpc_listener_is_closed(&url));
	}

	#[cfg(unix)]
	fn write_test_script(dir: &Path, name: &str, body: &str) -> PathBuf {
		use std::os::unix::fs::PermissionsExt;

		let path = dir.join(name);
		std::fs::write(&path, body).unwrap_or_else(|error| panic!("write script: {error}"));
		std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
			.unwrap_or_else(|error| panic!("chmod script: {error}"));
		path
	}

	#[cfg(unix)]
	#[test]
	fn spawn_and_wait_reports_early_exit_and_genesis_conflict() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
		let exit_script = write_test_script(
			temp.path(),
			"exit.sh",
			"#!/bin/sh\necho early-boom\nexit 7\n",
		);
		let sleep_script = write_test_script(temp.path(), "sleep.sh", "#!/bin/sh\nsleep 10\n");

		// 1. Child exiting before readiness reports StartupError::Exited with log tail.
		let ports = SurfnetPorts::allocate().unwrap_or_else(|error| panic!("ports: {error}"));
		let launch = SurfnetLaunch {
			executable: exit_script.as_os_str(),
			ports,
			payer_pubkey: Pubkey::new_unique(),
			airdrop_lamports: 100,
			genesis_hash: Some(Hash::new_unique()),
			tpu_quic_port_ephemeral: false,
			features: &[],
			directory: temp.path(),
			ready_timeout: Duration::from_secs(2),
		};
		let exited = ManagedSurfnet::spawn_and_wait(&launch, Keypair::new(), None)
			.err()
			.unwrap_or_else(|| panic!("early exit must fail"));
		assert!(
			matches!(&exited, StartupError::Exited { log, .. } if log.contains("early-boom")),
			"unexpected error: {exited}"
		);

		// 2. Wrong genesis hash reports StartupError::PortConflict and does not block on cleanup.
		let expected_genesis = Hash::new_unique();
		let wrong_genesis = Hash::new_unique();
		let (rpc_port, stop_flag, server) = fake_rpc_server(wrong_genesis, vec![Some(100)]);
		let ws_and_studio =
			SurfnetPorts::allocate().unwrap_or_else(|error| panic!("ports: {error}"));
		let conflict_launch = SurfnetLaunch {
			executable: sleep_script.as_os_str(),
			ports: SurfnetPorts {
				rpc: rpc_port,
				ws: ws_and_studio.ws,
				studio: ws_and_studio.studio,
			},
			payer_pubkey: Pubkey::new_unique(),
			airdrop_lamports: 100,
			genesis_hash: Some(expected_genesis),
			tpu_quic_port_ephemeral: false,
			features: &[],
			directory: temp.path(),
			ready_timeout: Duration::from_secs(2),
		};
		let started = Instant::now();
		let conflict = ManagedSurfnet::spawn_and_wait(&conflict_launch, Keypair::new(), None)
			.err()
			.unwrap_or_else(|| panic!("wrong genesis must fail"));
		assert!(matches!(conflict, StartupError::PortConflict { port } if port == rpc_port));
		assert!(
			started.elapsed() < Duration::from_secs(3),
			"PortConflict cleanup must not wait for foreign listener"
		);
		stop_fake_server(rpc_port, &stop_flag, server);
	}

	#[cfg(unix)]
	#[test]
	fn spawn_and_wait_enforces_airdrop_funding() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("tempdir: {error}"));
		let sleep_script = write_test_script(temp.path(), "sleep.sh", "#!/bin/sh\nsleep 10\n");
		let expected_genesis = Hash::new_unique();
		let ws_and_studio =
			SurfnetPorts::allocate().unwrap_or_else(|error| panic!("ports: {error}"));

		// 1. Matching genesis waits until balance >= airdrop_lamports.
		let (rpc_port, stop_flag, server) =
			fake_rpc_server(expected_genesis, vec![Some(50), Some(100)]);
		let ok_launch = SurfnetLaunch {
			executable: sleep_script.as_os_str(),
			ports: SurfnetPorts {
				rpc: rpc_port,
				ws: ws_and_studio.ws,
				studio: ws_and_studio.studio,
			},
			payer_pubkey: Pubkey::new_unique(),
			airdrop_lamports: 100,
			genesis_hash: Some(expected_genesis),
			tpu_quic_port_ephemeral: false,
			features: &[],
			directory: temp.path(),
			ready_timeout: Duration::from_secs(2),
		};
		let mut funded = ManagedSurfnet::spawn_and_wait(&ok_launch, Keypair::new(), None)
			.unwrap_or_else(|error| panic!("matching genesis + balance must succeed: {error}"));
		stop_fake_server(rpc_port, &stop_flag, server);
		assert!(funded.stop().is_ok());

		// 2. Zero airdrop skips balance check even when getBalance returns an error.
		let (rpc_port, stop_flag, server) = fake_rpc_server(expected_genesis, vec![None]);
		let zero_launch = SurfnetLaunch {
			executable: sleep_script.as_os_str(),
			ports: SurfnetPorts {
				rpc: rpc_port,
				ws: ws_and_studio.ws,
				studio: ws_and_studio.studio,
			},
			payer_pubkey: Pubkey::new_unique(),
			airdrop_lamports: 0,
			genesis_hash: Some(expected_genesis),
			tpu_quic_port_ephemeral: false,
			features: &[],
			directory: temp.path(),
			ready_timeout: Duration::from_secs(2),
		};
		let mut zero_airdrop = ManagedSurfnet::spawn_and_wait(&zero_launch, Keypair::new(), None)
			.unwrap_or_else(|error| panic!("zero airdrop must succeed: {error}"));
		stop_fake_server(rpc_port, &stop_flag, server);
		assert!(zero_airdrop.stop().is_ok());

		// 3. Insufficient balance times out with StartupError::NotReady.
		let (rpc_port, stop_flag, server) = fake_rpc_server(expected_genesis, vec![Some(50)]);
		let underfunded_launch = SurfnetLaunch {
			executable: sleep_script.as_os_str(),
			ports: SurfnetPorts {
				rpc: rpc_port,
				ws: ws_and_studio.ws,
				studio: ws_and_studio.studio,
			},
			payer_pubkey: Pubkey::new_unique(),
			airdrop_lamports: 100,
			genesis_hash: Some(expected_genesis),
			tpu_quic_port_ephemeral: false,
			features: &[],
			directory: temp.path(),
			ready_timeout: Duration::from_millis(120),
		};
		let not_ready = ManagedSurfnet::spawn_and_wait(&underfunded_launch, Keypair::new(), None)
			.err()
			.unwrap_or_else(|| panic!("underfunded instance must time out"));
		assert!(matches!(not_ready, StartupError::NotReady { .. }));
		stop_fake_server(rpc_port, &stop_flag, server);
	}

	#[test]
	fn parse_capabilities_checks_flag_token_boundaries() {
		let comma_delimited = parse_capabilities("  -f,--feature <FEATURE>", "");
		assert!(comma_delimited.feature_flag);

		let whitespace_delimited = parse_capabilities("  --feature=foo", "");
		assert!(whitespace_delimited.feature_flag);

		let prefixed_token = parse_capabilities("  x--feature <FEATURE>", "");
		assert!(!prefixed_token.feature_flag);

		let suffixed_token = parse_capabilities("  --feature-extra", "");
		assert!(!suffixed_token.feature_flag);
	}
}
