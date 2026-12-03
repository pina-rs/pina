//! Managed external tools installed into Pina's per-user cache (off `PATH`).
//!
//! Pina never silently downloads external binaries during `pina test`,
//! `pina dev`, `pina rehearse`, or `pina doctor`. Instead, users run
//! `pina tools install surfpool` (or `pina tools install` / `pina tools install --all`)
//! to fetch the exact pinned release supported by `pina_test`, verify its
//! SHA-256 digest against the hardcoded release manifest, and install it into
//! Pina's managed per-user cache directory.
//!
//! Resolution precedence for Surfpool (shared with `pina_test`):
//! 1. `PINA_SURFPOOL` environment variable override.
//! 2. Pina's managed cache (`<cache>/pina/surfpool/<version>/surfpool[.exe]`).
//! 3. `PATH` fallback (emits a warning directing the user to `pina tools install surfpool`).

use std::ffi::OsStr;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io;
use std::io::Read;
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;

use flate2::read::GzDecoder;
use serde::Serialize;
use serde::Serializer;
use sha2::Digest;
use sha2::Sha256;

/// Environment variable overriding the Surfpool CLI executable path.
pub const PINA_SURFPOOL_ENV: &str = "PINA_SURFPOOL";

/// Environment variable overriding Pina's managed Surfpool cache directory.
pub const PINA_SURFPOOL_CACHE_DIR: &str = "PINA_SURFPOOL_CACHE_DIR";

/// Pinned Surfpool CLI version supported by `pina_test` and `pina_cli`.
pub const SURFPOOL_VERSION: &str = "1.8.0";

/// GitHub release tag for [`SURFPOOL_VERSION`].
pub const SURFPOOL_RELEASE_TAG: &str = "v1.8.0";

const SURFPOOL_RELEASE_BASE_URL: &str =
	"https://github.com/solana-foundation/surfpool/releases/download/v1.8.0";

/// Maximum compressed Surfpool archive size accepted during download (128 MiB).
const MAX_ARCHIVE_BYTES: u64 = 128 * 1024 * 1024;

/// Maximum extracted Surfpool binary size accepted from the archive (256 MiB).
const MAX_BINARY_BYTES: usize = 256 * 1024 * 1024;

/// End-to-end HTTP download timeout for one managed tool archive.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);

/// TAR block size in bytes.
const TAR_BLOCK_SIZE: usize = 512;

/// Tools that `pina tools install` can manage in Pina's per-user cache.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ManagedTool {
	/// Surfpool local Solana validator / Surfnet CLI used by `pina_test`,
	/// `pina dev`, and `pina rehearse`.
	Surfpool,
}

impl ManagedTool {
	/// Every tool managed by `pina tools`.
	pub const ALL: &'static [Self] = &[Self::Surfpool];

	/// Canonical CLI name of the tool.
	#[must_use]
	pub const fn name(self) -> &'static str {
		match self {
			Self::Surfpool => "surfpool",
		}
	}

	/// Pinned version installed by `pina tools install`.
	#[must_use]
	pub const fn pinned_version(self) -> &'static str {
		match self {
			Self::Surfpool => SURFPOOL_VERSION,
		}
	}
}

impl fmt::Display for ManagedTool {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.name())
	}
}

/// Where an active tool executable was resolved from.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToolOrigin {
	/// Explicit environment variable override (`PINA_SURFPOOL`).
	EnvOverride,
	/// Pina's managed per-user cache directory.
	ManagedCache,
	/// System `PATH` fallback.
	Path,
}

impl ToolOrigin {
	/// Human-readable label for terminal output.
	#[must_use]
	pub const fn label(self) -> &'static str {
		match self {
			Self::EnvOverride => "env (PINA_SURFPOOL)",
			Self::ManagedCache => "managed cache",
			Self::Path => "PATH",
		}
	}
}

/// A resolved tool executable along with how Pina located it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedTool {
	/// Path or command name to execute.
	pub executable: OsString,
	/// Discovery origin used to resolve [`Self::executable`].
	pub origin: ToolOrigin,
}

/// Serialize an optional diagnostic path as UTF-8, replacing non-UTF-8 bytes
/// lossily so `pina tools status --json` never fails on non-UTF-8 Unix paths.
#[allow(clippy::ref_option)]
fn serialize_optional_path_lossy<S>(
	path: &Option<PathBuf>,
	serializer: S,
) -> Result<S::Ok, S::Error>
where
	S: Serializer,
{
	match path {
		Some(path) => serializer.serialize_str(&path.to_string_lossy()),
		None => serializer.serialize_none(),
	}
}

/// Diagnostic status of one managed tool reported by `pina tools status`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolStatus {
	/// Canonical tool name.
	pub name: &'static str,
	/// Pinned release version managed by Pina.
	pub pinned_version: &'static str,
	/// Path inside Pina's managed per-user cache, when a cache directory exists.
	///
	/// Serialized as UTF-8 (replacing any non-UTF-8 bytes with `U+FFFD`) in JSON output.
	#[serde(serialize_with = "serialize_optional_path_lossy")]
	pub managed_path: Option<PathBuf>,
	/// Whether the pinned binary is installed and executable in Pina's managed cache.
	pub installed: bool,
	/// Executable currently resolved by Pina's lookup precedence, if any.
	///
	/// Serialized as UTF-8 (replacing any non-UTF-8 bytes with `U+FFFD`) in JSON output.
	#[serde(serialize_with = "serialize_optional_path_lossy")]
	pub active_path: Option<PathBuf>,
	/// Resolution origin of [`Self::active_path`], if any.
	pub origin: Option<ToolOrigin>,
}

/// Whether `pina tools install` downloaded a fresh binary or reused the cache.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum InstallStatus {
	/// Downloaded, verified, extracted, and installed into Pina's managed cache.
	Installed,
	/// Already present and executable in Pina's managed cache (`--force` not set).
	AlreadyInstalled,
}

/// Result of installing one managed tool.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallOutcome {
	/// Installed tool.
	pub tool: ManagedTool,
	/// Pinned version of the installed tool.
	pub version: &'static str,
	/// Path inside Pina's managed cache.
	pub path: PathBuf,
	/// Whether a fresh download occurred or an existing cached binary was reused.
	pub status: InstallStatus,
}

/// Pinned release archive metadata for one host `(os, arch)` pair.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ReleaseAsset {
	/// Release asset filename (for example `surfpool-linux-x64.tar.gz`).
	pub(crate) asset_name: &'static str,
	/// Expected lowercase hex SHA-256 digest of the compressed `.tar.gz` archive.
	pub(crate) sha256: &'static str,
	/// Expected executable filename inside the archive.
	pub(crate) binary_name: &'static str,
}

/// Concrete download parameters passed to the verified installer.
#[derive(Clone, Debug, Eq, PartialEq)]
struct DownloadSpec<'a> {
	url: String,
	sha256: &'a str,
	binary_name: &'a str,
}

/// Archive bytes whose SHA-256 digest matched the pinned release manifest.
///
/// Only [`fetch_verified_archive`] constructs this type, so unverified bytes
/// cannot reach [`extract_binary_from_tar_gz`] or disk installation.
struct VerifiedArchive(Vec<u8>);

/// Errors returned while resolving or installing Pina-managed tools.
#[derive(Debug, thiserror::Error)]
pub enum ToolError {
	/// Surfpool was not found in `PINA_SURFPOOL`, Pina's managed cache, or `PATH`.
	#[error(
		"Surfpool CLI was not found in `{PINA_SURFPOOL_ENV}`, Pina's managed cache \
		 ({cache_path}), or `PATH`.\nRun `pina tools install surfpool` (or `pina tools install \
		 --all`) to install Surfpool {SURFPOOL_RELEASE_TAG} into Pina's managed cache, or set \
		 `{PINA_SURFPOOL_ENV}` to an existing binary."
	)]
	MissingSurfpool { cache_path: String },

	/// No per-user cache directory is available on this platform.
	#[error(
		"Could not determine a per-user cache directory for `{tool}`. Set \
		 `{PINA_SURFPOOL_CACHE_DIR}` to choose a managed cache directory."
	)]
	NoCacheDirectory { tool: ManagedTool },

	/// Prebuilt binaries for this host OS/architecture are not published.
	#[error(
		"Pina does not publish a managed `{tool}` {version} binary for {os}/{arch}. Install \
		 `{tool}` manually and point `{PINA_SURFPOOL_ENV}` to it."
	)]
	UnsupportedPlatform {
		tool: ManagedTool,
		version: &'static str,
		os: String,
		arch: String,
	},

	/// Downloading the pinned release archive failed.
	#[error("Failed to download `{tool}` from {url}: {message}")]
	Download {
		tool: ManagedTool,
		url: String,
		message: String,
	},

	/// The downloaded archive's SHA-256 digest did not match the pinned digest.
	#[error(
		"Refusing to install `{tool}` from {url}: SHA-256 mismatch (expected {expected}, got \
		 {actual})"
	)]
	ChecksumMismatch {
		tool: ManagedTool,
		url: String,
		expected: String,
		actual: String,
	},

	/// The verified `.tar.gz` archive was malformed or missing the expected binary.
	#[error("Invalid `{tool}` archive from {url}: {message}")]
	InvalidArchive {
		tool: ManagedTool,
		url: String,
		message: String,
	},

	/// Writing or activating the extracted binary failed.
	#[error("Failed to install `{tool}` at {path}: {source}")]
	InstallIo {
		tool: ManagedTool,
		path: PathBuf,
		source: io::Error,
	},
}

/// Return the pinned Surfpool release asset for `(os, arch)`, if published.
#[must_use]
pub(crate) fn surfpool_asset_for(os: &str, arch: &str) -> Option<ReleaseAsset> {
	match (os, arch) {
		("linux", "x86_64") => {
			Some(ReleaseAsset {
				asset_name: "surfpool-linux-x64.tar.gz",
				sha256: "2431373caf9445f1e7fabfa4c1ab198381879124843d20678b16df77c2139f46",
				binary_name: "surfpool",
			})
		}
		("macos", "aarch64") => {
			Some(ReleaseAsset {
				asset_name: "surfpool-darwin-arm64.tar.gz",
				sha256: "c5d5ec8133f3f7446f643969a41d172b507140d0b496964269038d4bcf4108c3",
				binary_name: "surfpool",
			})
		}
		("macos", "x86_64") => {
			Some(ReleaseAsset {
				asset_name: "surfpool-darwin-x64.tar.gz",
				sha256: "a284b70d92e706cc190a60d7567d8c2f7d462cc01b0ec94902a99bf662dc71b2",
				binary_name: "surfpool",
			})
		}
		("windows", "x86_64") => {
			Some(ReleaseAsset {
				asset_name: "surfpool-windows-x64.tar.gz",
				sha256: "bf34d320c58cf0223afa1463bbdcd0a2ff474fa71eb208c088b0e146b0fc5536",
				binary_name: "surfpool.exe",
			})
		}
		_ => None,
	}
}

/// Return Pina's managed Surfpool cache root directory.
#[must_use]
pub fn surfpool_cache_root() -> Option<PathBuf> {
	let env_override = std::env::var_os(PINA_SURFPOOL_CACHE_DIR);
	surfpool_cache_root_from(
		env_override.as_deref(),
		crate::lint_toolchain::platform_cache_directory(),
	)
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

/// Return the managed Surfpool binary path inside `cache_root`.
#[must_use]
pub fn managed_surfpool_path(cache_root: &Path) -> PathBuf {
	cache_root
		.join(SURFPOOL_VERSION)
		.join(surfpool_binary_name())
}

/// Return the platform-specific Surfpool executable filename.
#[must_use]
pub const fn surfpool_binary_name() -> &'static str {
	#[cfg(windows)]
	{
		"surfpool.exe"
	}

	#[cfg(not(windows))]
	{
		"surfpool"
	}
}

/// Resolve Surfpool using Pina's lookup precedence:
///
/// 1. `PINA_SURFPOOL` environment variable override.
/// 2. Pina's managed per-user cache (`<cache>/pina/surfpool/<version>/surfpool[.exe]`).
/// 3. `PATH` fallback.
///
/// # Errors
///
/// Returns [`ToolError::MissingSurfpool`] with CLI install instructions when
/// Surfpool is absent from all three locations.
pub fn resolve_surfpool() -> Result<ResolvedTool, ToolError> {
	let env_override = std::env::var_os(PINA_SURFPOOL_ENV);
	let cache_root = surfpool_cache_root();
	let path_env = std::env::var_os("PATH");

	resolve_surfpool_from(
		env_override.as_deref(),
		cache_root.as_deref(),
		path_env.as_deref(),
	)
}

/// Resolve Surfpool and print a warning to stderr when falling back to `PATH`.
///
/// # Errors
///
/// Returns [`ToolError::MissingSurfpool`] when Surfpool is not installed.
pub fn resolve_surfpool_with_warning() -> Result<OsString, ToolError> {
	let resolved = resolve_surfpool()?;
	if resolved.origin == ToolOrigin::Path {
		eprintln!("{}", path_fallback_warning(&resolved.executable));
	}
	Ok(resolved.executable)
}

/// Resolve a relative filesystem candidate against the current working
/// directory so downstream commands that spawn Surfpool in a different
/// `--project` directory still launch the validated binary.
fn absolutize_path(path: PathBuf) -> PathBuf {
	absolutize_path_from(path, std::env::current_dir().ok().as_deref())
}

fn absolutize_path_from(path: PathBuf, cwd: Option<&Path>) -> PathBuf {
	if path.is_absolute() {
		return path;
	}

	match cwd {
		Some(base) => base.join(path),
		None => path,
	}
}

/// Pure lookup helper for [`resolve_surfpool`].
pub(crate) fn resolve_surfpool_from(
	env_override: Option<&OsStr>,
	cache_root: Option<&Path>,
	path_env: Option<&OsStr>,
) -> Result<ResolvedTool, ToolError> {
	if let Some(executable) = env_override.filter(|value| !value.is_empty()) {
		return Ok(ResolvedTool {
			executable: executable.to_os_string(),
			origin: ToolOrigin::EnvOverride,
		});
	}

	let managed_path = cache_root.map(managed_surfpool_path);
	if let Some(path) = managed_path
		.as_ref()
		.filter(|path| crate::lint_driver::is_executable(path))
	{
		return Ok(ResolvedTool {
			executable: absolutize_path(path.clone()).into_os_string(),
			origin: ToolOrigin::ManagedCache,
		});
	}

	if let Some(path) = path_env.and_then(|value| find_in_path(value, surfpool_binary_name())) {
		return Ok(ResolvedTool {
			executable: absolutize_path(path).into_os_string(),
			origin: ToolOrigin::Path,
		});
	}

	let cache_path = managed_path.map_or_else(
		|| "<no per-user cache directory on this platform>".to_owned(),
		|path| path.display().to_string(),
	);

	Err(ToolError::MissingSurfpool { cache_path })
}

/// Format the stderr warning emitted when Pina falls back to `surfpool` on `PATH`.
#[must_use]
pub fn path_fallback_warning(executable: &OsStr) -> String {
	format!(
		"warning: using Surfpool from PATH ({}) instead of Pina's managed Surfpool \
		 {SURFPOOL_RELEASE_TAG}.\nRun `pina tools install surfpool` (or `pina tools install \
		 --all`) to install the pinned version into Pina's managed cache, or set \
		 `{PINA_SURFPOOL_ENV}` to silence this warning.",
		executable.to_string_lossy()
	)
}

/// Inspect the status of every managed tool without performing network calls.
#[must_use]
pub fn managed_tool_statuses() -> Vec<ToolStatus> {
	let env_override = std::env::var_os(PINA_SURFPOOL_ENV);
	let cache_root = surfpool_cache_root();
	let path_env = std::env::var_os("PATH");

	vec![surfpool_status_from(
		env_override.as_deref(),
		cache_root.as_deref(),
		path_env.as_deref(),
	)]
}

/// Build the [`ToolStatus`] for Surfpool from explicit inputs.
pub(crate) fn surfpool_status_from(
	env_override: Option<&OsStr>,
	cache_root: Option<&Path>,
	path_env: Option<&OsStr>,
) -> ToolStatus {
	let managed_path = cache_root.map(managed_surfpool_path);
	let installed = managed_path
		.as_ref()
		.is_some_and(|path| crate::lint_driver::is_executable(path));
	let resolved = resolve_surfpool_from(env_override, cache_root, path_env).ok();

	ToolStatus {
		name: ManagedTool::Surfpool.name(),
		pinned_version: ManagedTool::Surfpool.pinned_version(),
		managed_path,
		installed,
		active_path: resolved
			.as_ref()
			.map(|tool| PathBuf::from(&tool.executable)),
		origin: resolved.map(|tool| tool.origin),
	}
}

/// Resolve the active executable path for `tool`.
///
/// # Errors
///
/// Returns [`ToolError`] when the tool is not installed in any checked location.
pub fn resolve_tool(tool: ManagedTool) -> Result<ResolvedTool, ToolError> {
	match tool {
		ManagedTool::Surfpool => resolve_surfpool(),
	}
}

/// Install the requested managed `tools` into Pina's per-user cache.
///
/// Passing an empty slice installs [`ManagedTool::ALL`]. Duplicate entries are
/// deduplicated while preserving order.
///
/// # Errors
///
/// Returns [`ToolError`] if the cache directory cannot be determined, the host
/// platform has no published binary, download/checksum verification fails, or
/// installation fails.
pub fn install_tools(tools: &[ManagedTool], force: bool) -> Result<Vec<InstallOutcome>, ToolError> {
	let selected = select_tools(tools);
	let mut outcomes = Vec::with_capacity(selected.len());
	for tool in selected {
		outcomes.push(install_tool(tool, force)?);
	}
	Ok(outcomes)
}

/// Resolve the deduplicated list of tools to install (`empty` -> all tools).
pub(crate) fn select_tools(tools: &[ManagedTool]) -> Vec<ManagedTool> {
	if tools.is_empty() {
		return ManagedTool::ALL.to_vec();
	}

	let mut selected = Vec::with_capacity(tools.len());
	for &tool in tools {
		if !selected.contains(&tool) {
			selected.push(tool);
		}
	}
	selected
}

/// Install one managed tool into Pina's per-user cache.
///
/// # Errors
///
/// Returns [`ToolError`] when download, verification, extraction, or writing fails.
pub fn install_tool(tool: ManagedTool, force: bool) -> Result<InstallOutcome, ToolError> {
	match tool {
		ManagedTool::Surfpool => install_surfpool(force),
	}
}

fn surfpool_install_plan(
	cache_root: Option<&Path>,
	os: &str,
	arch: &str,
) -> Result<(PathBuf, DownloadSpec<'static>), ToolError> {
	let cache_root = cache_root.ok_or(ToolError::NoCacheDirectory {
		tool: ManagedTool::Surfpool,
	})?;
	let asset = surfpool_asset_for(os, arch).ok_or_else(|| {
		ToolError::UnsupportedPlatform {
			tool: ManagedTool::Surfpool,
			version: SURFPOOL_VERSION,
			os: os.to_owned(),
			arch: arch.to_owned(),
		}
	})?;
	let destination = managed_surfpool_path(cache_root);
	let spec = DownloadSpec {
		url: format!("{SURFPOOL_RELEASE_BASE_URL}/{}", asset.asset_name),
		sha256: asset.sha256,
		binary_name: asset.binary_name,
	};

	Ok((destination, spec))
}

fn install_surfpool(force: bool) -> Result<InstallOutcome, ToolError> {
	let cache_root = surfpool_cache_root();
	let (destination, spec) = surfpool_install_plan(
		cache_root.as_deref(),
		std::env::consts::OS,
		std::env::consts::ARCH,
	)?;

	install_surfpool_with(
		&destination,
		&spec,
		force,
		MAX_ARCHIVE_BYTES,
		MAX_BINARY_BYTES,
	)
}

fn install_surfpool_with(
	destination: &Path,
	spec: &DownloadSpec<'_>,
	force: bool,
	max_archive_bytes: u64,
	max_binary_bytes: usize,
) -> Result<InstallOutcome, ToolError> {
	if !force && crate::lint_driver::is_executable(destination) {
		return Ok(InstallOutcome {
			tool: ManagedTool::Surfpool,
			version: SURFPOOL_VERSION,
			path: destination.to_path_buf(),
			status: InstallStatus::AlreadyInstalled,
		});
	}

	let archive = fetch_verified_archive(spec, max_archive_bytes)?;
	let binary =
		extract_binary_from_tar_gz(&archive, &spec.url, spec.binary_name, max_binary_bytes)?;
	write_binary_atomically(destination, &binary)?;

	Ok(InstallOutcome {
		tool: ManagedTool::Surfpool,
		version: SURFPOOL_VERSION,
		path: destination.to_path_buf(),
		status: InstallStatus::Installed,
	})
}

fn fetch_verified_archive(
	spec: &DownloadSpec<'_>,
	max_archive_bytes: u64,
) -> Result<VerifiedArchive, ToolError> {
	let agent = ureq::Agent::config_builder()
		.timeout_global(Some(DOWNLOAD_TIMEOUT))
		.build()
		.new_agent();

	let mut response = agent.get(&spec.url).call().map_err(|error| {
		ToolError::Download {
			tool: ManagedTool::Surfpool,
			url: spec.url.clone(),
			message: error.to_string(),
		}
	})?;

	let bytes = read_bounded_archive(
		response.body_mut().as_reader(),
		&spec.url,
		max_archive_bytes,
	)?;

	let actual = sha256_hex(&bytes);
	if actual != spec.sha256 {
		return Err(ToolError::ChecksumMismatch {
			tool: ManagedTool::Surfpool,
			url: spec.url.clone(),
			expected: spec.sha256.to_owned(),
			actual,
		});
	}

	Ok(VerifiedArchive(bytes))
}

fn read_bounded_archive(
	reader: impl Read,
	url: &str,
	max_archive_bytes: u64,
) -> Result<Vec<u8>, ToolError> {
	let mut limited = reader.take(max_archive_bytes + 1);
	let mut bytes = Vec::new();
	Read::read_to_end(&mut limited, &mut bytes).map_err(|error| {
		ToolError::Download {
			tool: ManagedTool::Surfpool,
			url: url.to_owned(),
			message: error.to_string(),
		}
	})?;

	if bytes.len() as u64 > max_archive_bytes {
		return Err(ToolError::Download {
			tool: ManagedTool::Surfpool,
			url: url.to_owned(),
			message: format!("download exceeded the {max_archive_bytes}-byte safety limit"),
		});
	}

	Ok(bytes)
}

fn extract_binary_from_tar_gz(
	archive: &VerifiedArchive,
	url: &str,
	expected_name: &str,
	max_binary_bytes: usize,
) -> Result<Vec<u8>, ToolError> {
	let mut decoder = GzDecoder::new(archive.0.as_slice());
	let mut header = [0_u8; TAR_BLOCK_SIZE];

	loop {
		let read = read_tar_block(&mut decoder, &mut header).map_err(|error| {
			ToolError::InvalidArchive {
				tool: ManagedTool::Surfpool,
				url: url.to_owned(),
				message: format!("failed to read tar header: {error}"),
			}
		})?;
		if read == 0 || header.iter().all(|&byte| byte == 0) {
			break;
		}
		if read < TAR_BLOCK_SIZE {
			return Err(ToolError::InvalidArchive {
				tool: ManagedTool::Surfpool,
				url: url.to_owned(),
				message: "truncated tar header block".to_owned(),
			});
		}

		verify_tar_header_checksum(&header, url)?;
		let entry_path = parse_tar_entry_path(&header, url)?;
		let size = parse_tar_octal(&header[124..136], url, "entry size")?;
		let typeflag = header[156];
		let padded = tar_padded_size(size, url)?;

		if is_safe_target_match(&entry_path, expected_name, url)? {
			if typeflag != b'0' && typeflag != b'\0' {
				return Err(ToolError::InvalidArchive {
					tool: ManagedTool::Surfpool,
					url: url.to_owned(),
					message: format!("archive entry `{entry_path}` is not a regular file"),
				});
			}
			let size_usize = usize::try_from(size)
				.ok()
				.filter(|&len| len <= max_binary_bytes)
				.ok_or_else(|| {
					ToolError::InvalidArchive {
						tool: ManagedTool::Surfpool,
						url: url.to_owned(),
						message: format!(
							"extracted binary `{expected_name}` ({size} bytes) exceeds the \
							 {max_binary_bytes}-byte safety limit"
						),
					}
				})?;
			let mut binary = vec![0_u8; size_usize];
			decoder.read_exact(&mut binary).map_err(|error| {
				ToolError::InvalidArchive {
					tool: ManagedTool::Surfpool,
					url: url.to_owned(),
					message: format!("truncated archive entry `{expected_name}`: {error}"),
				}
			})?;
			return Ok(binary);
		}

		// Skip non-matching entries (for example PAX metadata headers or auxiliary docs).
		let mut skipped = (&mut decoder).take(padded);
		let copied = io::copy(&mut skipped, &mut io::sink()).map_err(|error| {
			ToolError::InvalidArchive {
				tool: ManagedTool::Surfpool,
				url: url.to_owned(),
				message: format!("failed to skip archive entry `{entry_path}`: {error}"),
			}
		})?;
		if copied != padded {
			return Err(ToolError::InvalidArchive {
				tool: ManagedTool::Surfpool,
				url: url.to_owned(),
				message: format!("truncated archive entry `{entry_path}`"),
			});
		}
	}

	Err(ToolError::InvalidArchive {
		tool: ManagedTool::Surfpool,
		url: url.to_owned(),
		message: format!("archive does not contain `{expected_name}`"),
	})
}

fn read_tar_block(reader: &mut impl Read, block: &mut [u8; TAR_BLOCK_SIZE]) -> io::Result<usize> {
	let mut total = 0;
	while total < TAR_BLOCK_SIZE {
		match reader.read(&mut block[total..])? {
			0 => break,
			read => total += read,
		}
	}
	Ok(total)
}

fn verify_tar_header_checksum(header: &[u8; TAR_BLOCK_SIZE], url: &str) -> Result<(), ToolError> {
	let expected = parse_tar_octal(&header[148..156], url, "header checksum")?;
	let computed: u64 = header
		.iter()
		.enumerate()
		.map(|(index, &byte)| {
			if (148..156).contains(&index) {
				u64::from(b' ')
			} else {
				u64::from(byte)
			}
		})
		.sum();

	if computed != expected {
		return Err(ToolError::InvalidArchive {
			tool: ManagedTool::Surfpool,
			url: url.to_owned(),
			message: format!("invalid tar header checksum (expected {expected}, got {computed})"),
		});
	}

	Ok(())
}

fn parse_tar_octal(field: &[u8], url: &str, label: &str) -> Result<u64, ToolError> {
	let trimmed = std::str::from_utf8(field)
		.map_err(|error| {
			ToolError::InvalidArchive {
				tool: ManagedTool::Surfpool,
				url: url.to_owned(),
				message: format!("non-UTF-8 tar {label}: {error}"),
			}
		})?
		.trim_matches(['\0', ' ']);

	if trimmed.is_empty() {
		return Ok(0);
	}

	u64::from_str_radix(trimmed, 8).map_err(|error| {
		ToolError::InvalidArchive {
			tool: ManagedTool::Surfpool,
			url: url.to_owned(),
			message: format!("invalid octal tar {label} `{trimmed}`: {error}"),
		}
	})
}

fn parse_tar_entry_path(header: &[u8; TAR_BLOCK_SIZE], url: &str) -> Result<String, ToolError> {
	let name = parse_nul_terminated_utf8(&header[0..100], url, "entry name")?;
	let prefix = parse_nul_terminated_utf8(&header[345..500], url, "entry prefix")?;

	if prefix.is_empty() {
		Ok(name.to_owned())
	} else {
		Ok(format!("{prefix}/{name}"))
	}
}

fn parse_nul_terminated_utf8<'a>(
	bytes: &'a [u8],
	url: &str,
	label: &str,
) -> Result<&'a str, ToolError> {
	let end = bytes
		.iter()
		.position(|&byte| byte == 0)
		.unwrap_or(bytes.len());
	std::str::from_utf8(&bytes[..end]).map_err(|error| {
		ToolError::InvalidArchive {
			tool: ManagedTool::Surfpool,
			url: url.to_owned(),
			message: format!("non-UTF-8 tar {label}: {error}"),
		}
	})
}

fn tar_padded_size(size: u64, url: &str) -> Result<u64, ToolError> {
	let block = TAR_BLOCK_SIZE as u64;
	let remainder = size % block;
	if remainder == 0 {
		return Ok(size);
	}
	size.checked_add(block - remainder).ok_or_else(|| {
		ToolError::InvalidArchive {
			tool: ManagedTool::Surfpool,
			url: url.to_owned(),
			message: "tar entry size overflowed".to_owned(),
		}
	})
}

fn is_safe_target_match(
	entry_path: &str,
	expected_name: &str,
	url: &str,
) -> Result<bool, ToolError> {
	if entry_path.starts_with('/')
		|| entry_path.starts_with('\\')
		|| entry_path.split(['/', '\\']).any(|segment| segment == "..")
	{
		return Err(ToolError::InvalidArchive {
			tool: ManagedTool::Surfpool,
			url: url.to_owned(),
			message: format!("archive contains unsafe path `{entry_path}`"),
		});
	}

	let normalized = entry_path.strip_prefix("./").unwrap_or(entry_path);
	Ok(normalized == expected_name)
}

static STAGING_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_staging_path(directory: &Path) -> PathBuf {
	let sequence = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
	directory.join(format!(
		".{}.{}.{sequence}.staging",
		surfpool_binary_name(),
		std::process::id()
	))
}

fn write_binary_atomically(destination: &Path, binary: &[u8]) -> Result<(), ToolError> {
	let directory = destination.parent().ok_or_else(|| {
		ToolError::InstallIo {
			tool: ManagedTool::Surfpool,
			path: destination.to_path_buf(),
			source: io::Error::other("destination has no parent directory"),
		}
	})?;
	fs::create_dir_all(directory).map_err(|source| {
		ToolError::InstallIo {
			tool: ManagedTool::Surfpool,
			path: directory.to_path_buf(),
			source,
		}
	})?;

	let staging = unique_staging_path(directory);
	write_binary_with_staging(destination, &staging, binary)
}

fn write_binary_with_staging(
	destination: &Path,
	staging: &Path,
	binary: &[u8],
) -> Result<(), ToolError> {
	fs::write(staging, binary).map_err(|source| {
		ToolError::InstallIo {
			tool: ManagedTool::Surfpool,
			path: staging.to_path_buf(),
			source,
		}
	})?;
	set_executable(staging)?;
	fs::rename(staging, destination).map_err(|source| {
		let _ = fs::remove_file(staging);
		ToolError::InstallIo {
			tool: ManagedTool::Surfpool,
			path: destination.to_path_buf(),
			source,
		}
	})
}

#[cfg(unix)]
fn set_executable(path: &Path) -> Result<(), ToolError> {
	use std::os::unix::fs::PermissionsExt;

	fs::set_permissions(path, fs::Permissions::from_mode(0o755)).map_err(|source| {
		ToolError::InstallIo {
			tool: ManagedTool::Surfpool,
			path: path.to_path_buf(),
			source,
		}
	})
}

#[cfg(not(unix))]
fn set_executable(_path: &Path) -> Result<(), ToolError> {
	Ok(())
}

fn find_in_path(path_env: &OsStr, binary_name: &str) -> Option<PathBuf> {
	for directory in std::env::split_paths(path_env) {
		if directory.as_os_str().is_empty() {
			continue;
		}
		let candidate = directory.join(binary_name);
		if crate::lint_driver::is_executable(&candidate) {
			return Some(candidate);
		}
	}

	None
}

fn sha256_hex(bytes: &[u8]) -> String {
	use core::fmt::Write;

	let digest = Sha256::digest(bytes);
	let mut hex = String::with_capacity(digest.len() * 2);
	for byte in digest {
		let _ = write!(hex, "{byte:02x}");
	}
	hex
}

#[cfg(test)]
mod tests {
	use std::io::Write;
	use std::net::TcpListener;
	use std::thread;

	use flate2::Compression;
	use flate2::write::GzEncoder;

	use super::*;

	fn build_tar_header(
		name: &str,
		prefix: &str,
		size: usize,
		typeflag: u8,
	) -> [u8; TAR_BLOCK_SIZE] {
		let mut header = [0_u8; TAR_BLOCK_SIZE];
		header[..name.len()].copy_from_slice(name.as_bytes());
		header[100..108].copy_from_slice(b"0000755\0");
		header[108..116].copy_from_slice(b"0000000\0");
		header[116..124].copy_from_slice(b"0000000\0");
		let size_octal = format!("{size:011o}\0");
		header[124..136].copy_from_slice(size_octal.as_bytes());
		header[136..148].copy_from_slice(b"00000000000\0");
		header[148..156].copy_from_slice(b"        ");
		header[156] = typeflag;
		header[257..263].copy_from_slice(b"ustar\0");
		header[263..265].copy_from_slice(b"00");
		header[345..345 + prefix.len()].copy_from_slice(prefix.as_bytes());

		let checksum: u64 = header.iter().map(|&byte| u64::from(byte)).sum();
		let checksum_str = format!("{checksum:06o}\0 ");
		header[148..156].copy_from_slice(checksum_str.as_bytes());
		header
	}

	fn build_tar_gz(entries: &[(&str, &str, u8, &[u8])]) -> io::Result<Vec<u8>> {
		let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
		for &(name, prefix, typeflag, data) in entries {
			let header = build_tar_header(name, prefix, data.len(), typeflag);
			encoder.write_all(&header)?;
			encoder.write_all(data)?;
			let rem = data.len() % TAR_BLOCK_SIZE;
			if rem != 0 {
				let padding = vec![0_u8; TAR_BLOCK_SIZE - rem];
				encoder.write_all(&padding)?;
			}
		}
		encoder.write_all(&[0_u8; TAR_BLOCK_SIZE * 2])?;
		encoder.finish()
	}

	struct TestServer {
		address: std::net::SocketAddr,
		handle: Option<thread::JoinHandle<io::Result<()>>>,
	}

	impl Drop for TestServer {
		fn drop(&mut self) {
			let _ = std::net::TcpStream::connect(self.address);
			let _ = self.handle.take().map(thread::JoinHandle::join);
		}
	}

	fn serve_once(status: &str, body: Vec<u8>) -> io::Result<(String, TestServer)> {
		let listener = TcpListener::bind("127.0.0.1:0")?;
		let address = listener.local_addr()?;
		let status = status.to_owned();
		let handle = thread::spawn(move || -> io::Result<()> {
			let (mut stream, _) = listener.accept()?;
			let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
			let mut request = [0_u8; 1024];
			let _ = stream.read(&mut request);
			let header = format!(
				"HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
				body.len()
			);
			let _ = stream.write_all(header.as_bytes());
			let _ = stream.write_all(&body);
			let _ = stream.flush();
			Ok(())
		});
		Ok((
			format!("http://{address}/surfpool.tar.gz"),
			TestServer {
				address,
				handle: Some(handle),
			},
		))
	}

	fn write_exec(
		dir: &Path,
		name: &str,
		bytes: &[u8],
	) -> Result<PathBuf, Box<dyn std::error::Error>> {
		fs::create_dir_all(dir)?;
		let path = dir.join(name);
		fs::write(&path, bytes)?;
		set_executable(&path)?;
		Ok(path)
	}

	#[test]
	fn managed_tool_metadata_and_selection_deduplicate() {
		assert_eq!(MAX_ARCHIVE_BYTES, 134_217_728);
		assert_eq!(MAX_BINARY_BYTES, 268_435_456);
		assert_eq!(
			sha256_hex(b""),
			"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
		);
		assert_eq!(
			sha256_hex(b"abc"),
			"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
		);

		assert_eq!(ManagedTool::Surfpool.name(), "surfpool");
		assert_eq!(ManagedTool::Surfpool.pinned_version(), SURFPOOL_VERSION);
		assert_eq!(ManagedTool::Surfpool.to_string(), "surfpool");
		assert_eq!(ToolOrigin::EnvOverride.label(), "env (PINA_SURFPOOL)");
		assert_eq!(ToolOrigin::ManagedCache.label(), "managed cache");
		assert_eq!(ToolOrigin::Path.label(), "PATH");

		assert_eq!(select_tools(&[]), vec![ManagedTool::Surfpool]);
		assert_eq!(
			select_tools(&[ManagedTool::Surfpool, ManagedTool::Surfpool]),
			vec![ManagedTool::Surfpool]
		);
	}

	#[test]
	fn surfpool_release_manifest_maps_supported_platforms_and_rejects_unknown() {
		assert_eq!(
			surfpool_asset_for("linux", "x86_64").map(|a| (a.asset_name, a.binary_name)),
			Some(("surfpool-linux-x64.tar.gz", "surfpool"))
		);
		assert_eq!(
			surfpool_asset_for("macos", "aarch64").map(|a| (a.asset_name, a.binary_name)),
			Some(("surfpool-darwin-arm64.tar.gz", "surfpool"))
		);
		assert_eq!(
			surfpool_asset_for("macos", "x86_64").map(|a| (a.asset_name, a.binary_name)),
			Some(("surfpool-darwin-x64.tar.gz", "surfpool"))
		);
		assert_eq!(
			surfpool_asset_for("windows", "x86_64").map(|a| (a.asset_name, a.binary_name)),
			Some(("surfpool-windows-x64.tar.gz", "surfpool.exe"))
		);
		assert_eq!(surfpool_asset_for("freebsd", "riscv64"), None);
	}

	#[test]
	fn resolves_surfpool_with_env_managed_cache_then_path_precedence()
	-> Result<(), Box<dyn std::error::Error>> {
		let temp = tempfile::tempdir()?;
		let cache_root = temp.path().join("cache");
		let managed = write_exec(
			&cache_root.join(SURFPOOL_VERSION),
			surfpool_binary_name(),
			b"#!/bin/sh\necho managed\n",
		)?;
		let path_dir = temp.path().join("bin");
		let path_bin = write_exec(&path_dir, surfpool_binary_name(), b"#!/bin/sh\necho path\n")?;
		let path_env = std::env::join_paths([Path::new(""), &path_dir])?;

		// 1. PINA_SURFPOOL takes precedence.
		let env_resolved = resolve_surfpool_from(
			Some(OsStr::new("/override/surfpool")),
			Some(&cache_root),
			Some(&path_env),
		)?;
		assert_eq!(
			env_resolved,
			ResolvedTool {
				executable: OsString::from("/override/surfpool"),
				origin: ToolOrigin::EnvOverride,
			}
		);

		// 2. Managed cache beats PATH when PINA_SURFPOOL is empty or unset.
		let cache_resolved =
			resolve_surfpool_from(Some(OsStr::new("")), Some(&cache_root), Some(&path_env))?;
		assert_eq!(
			cache_resolved,
			ResolvedTool {
				executable: managed.clone().into_os_string(),
				origin: ToolOrigin::ManagedCache,
			}
		);
		let cache_status = surfpool_status_from(None, Some(&cache_root), Some(&path_env));
		assert!(cache_status.installed);
		assert_eq!(cache_status.origin, Some(ToolOrigin::ManagedCache));
		assert_eq!(cache_status.active_path, Some(managed.clone()));

		// 3. Removing managed binary falls back to PATH and produces a clear warning.
		fs::remove_file(&managed)?;
		let path_resolved = resolve_surfpool_from(None, Some(&cache_root), Some(&path_env))?;
		assert_eq!(
			path_resolved,
			ResolvedTool {
				executable: path_bin.clone().into_os_string(),
				origin: ToolOrigin::Path,
			}
		);
		let warning = path_fallback_warning(&path_resolved.executable);
		assert!(warning.contains("PATH"), "{warning}");
		assert!(warning.contains("pina tools install surfpool"), "{warning}");
		assert!(warning.contains(SURFPOOL_RELEASE_TAG), "{warning}");
		let path_status = surfpool_status_from(None, Some(&cache_root), Some(&path_env));
		assert!(!path_status.installed);
		assert_eq!(path_status.origin, Some(ToolOrigin::Path));

		// 4. Absent everywhere reports MissingSurfpool with install instructions.
		let empty_path = std::env::join_paths([temp.path().join("missing-bin")])?;
		let missing = resolve_surfpool_from(None, Some(&cache_root), Some(&empty_path))
			.expect_err("missing everywhere");
		let message = missing.to_string();
		assert!(message.contains("pina tools install surfpool"), "{message}");
		assert!(message.contains("pina tools install --all"), "{message}");
		assert!(
			message.contains(&managed.display().to_string()),
			"{message}"
		);

		// 5. Missing cache root also formats cleanly.
		let no_cache = resolve_surfpool_from(None, None, None).expect_err("no cache");
		assert!(no_cache.to_string().contains("no per-user cache directory"));
		let empty_status = surfpool_status_from(None, None, None);
		assert!(!empty_status.installed);
		assert_eq!(empty_status.origin, None);

		// 6. Relative path absolutization handles both present and missing cwd.
		assert_eq!(
			absolutize_path_from(PathBuf::from("/abs/surfpool"), Some(Path::new("/base"))),
			PathBuf::from("/abs/surfpool")
		);
		assert_eq!(
			absolutize_path_from(PathBuf::from("rel/surfpool"), Some(Path::new("/base"))),
			PathBuf::from("/base/rel/surfpool")
		);
		assert_eq!(
			absolutize_path_from(PathBuf::from("rel/surfpool"), None),
			PathBuf::from("rel/surfpool")
		);

		// 7. ToolStatus JSON serialization preserves UTF-8 strings, nulls, and non-UTF-8 Unix paths.
		let utf8_json = serde_json::to_value(&cache_status)?;
		assert_eq!(
			utf8_json["managedPath"],
			serde_json::Value::String(managed.to_string_lossy().into_owned())
		);
		assert_eq!(
			utf8_json["activePath"],
			serde_json::Value::String(managed.to_string_lossy().into_owned())
		);
		let none_json = serde_json::to_value(&empty_status)?;
		assert_eq!(none_json["managedPath"], serde_json::Value::Null);
		assert_eq!(none_json["activePath"], serde_json::Value::Null);

		#[cfg(unix)]
		{
			use std::os::unix::ffi::OsStringExt;

			let non_utf8 =
				PathBuf::from(OsString::from_vec(vec![b'/', b't', b'm', b'p', b'/', 0xff]));
			let status = ToolStatus {
				name: "surfpool",
				pinned_version: SURFPOOL_VERSION,
				managed_path: Some(non_utf8.clone()),
				installed: false,
				active_path: Some(non_utf8),
				origin: Some(ToolOrigin::EnvOverride),
			};
			let serialized = serde_json::to_value(&status)?;
			assert_eq!(serialized["managedPath"], "/tmp/\u{fffd}");
			assert_eq!(serialized["activePath"], "/tmp/\u{fffd}");
		}

		Ok(())
	}

	#[test]
	fn installs_verifies_and_reuses_cached_surfpool_archive()
	-> Result<(), Box<dyn std::error::Error>> {
		let temp = tempfile::tempdir()?;
		let destination = managed_surfpool_path(temp.path());
		let payload = b"#!/bin/sh\necho surfpool 1.8.0\n";
		let archive = build_tar_gz(&[
			("README.md", "docs", b'0', b"readme"),
			("surfpool", "", b'0', payload),
		])?;
		let digest = sha256_hex(&archive);
		let (url, server) = serve_once("200 OK", archive)?;
		let spec = DownloadSpec {
			url,
			sha256: &digest,
			binary_name: "surfpool",
		};

		let outcome = install_surfpool_with(&destination, &spec, false, 1024 * 1024, 1024 * 1024)?;
		assert_eq!(outcome.status, InstallStatus::Installed);
		drop(server);
		assert_eq!(outcome.path, destination);
		assert_eq!(fs::read(&destination)?, payload);
		assert!(crate::lint_driver::is_executable(&destination));

		// Without --force, an already-installed binary is reused without hitting the network.
		let offline_spec = DownloadSpec {
			url: "http://127.0.0.1:1/unreachable.tar.gz".to_owned(),
			sha256: &digest,
			binary_name: "surfpool",
		};
		let cached =
			install_surfpool_with(&destination, &offline_spec, false, 1024 * 1024, 1024 * 1024)?;
		assert_eq!(cached.status, InstallStatus::AlreadyInstalled);

		// With --force, a fresh archive replaces the existing binary.
		let updated_payload = b"#!/bin/sh\necho surfpool 1.8.0-reinstalled\n";
		let updated_archive = build_tar_gz(&[("./surfpool", "", b'\0', updated_payload)])?;
		let updated_digest = sha256_hex(&updated_archive);
		let (url2, server2) = serve_once("200 OK", updated_archive)?;
		let spec2 = DownloadSpec {
			url: url2,
			sha256: &updated_digest,
			binary_name: "surfpool",
		};
		let forced = install_surfpool_with(&destination, &spec2, true, 1024 * 1024, 1024 * 1024)?;
		assert_eq!(forced.status, InstallStatus::Installed);
		drop(server2);
		assert_eq!(fs::read(&destination)?, updated_payload);

		Ok(())
	}

	#[test]
	fn rejects_http_errors_oversized_downloads_and_checksum_mismatches()
	-> Result<(), Box<dyn std::error::Error>> {
		let temp = tempfile::tempdir()?;
		let destination = managed_surfpool_path(temp.path());

		// Exact archive limit succeeds.
		let exact = read_bounded_archive(
			io::Cursor::new(vec![b'a'; 16]),
			"https://example.invalid",
			16,
		)?;
		assert_eq!(exact.len(), 16);

		// HTTP 404.
		let (url404, s404) = serve_once("404 Not Found", b"not found".to_vec())?;
		let spec404 = DownloadSpec {
			url: url404,
			sha256: &"0".repeat(64),
			binary_name: "surfpool",
		};
		let err404 = install_surfpool_with(&destination, &spec404, true, 1024, 1024)
			.expect_err("404 must fail");
		drop(s404);
		assert!(matches!(err404, ToolError::Download { .. }), "{err404}");

		// Download over safety cap.
		let (url_big, s_big) = serve_once("200 OK", vec![b'x'; 64])?;
		let spec_big = DownloadSpec {
			url: url_big,
			sha256: &"0".repeat(64),
			binary_name: "surfpool",
		};
		let err_big = install_surfpool_with(&destination, &spec_big, true, 16, 1024)
			.expect_err("oversize archive must fail");
		drop(s_big);
		assert!(err_big.to_string().contains("safety limit"), "{err_big}");

		// SHA-256 mismatch.
		let (url_bad, s_bad) = serve_once("200 OK", b"tampered".to_vec())?;
		let spec_bad = DownloadSpec {
			url: url_bad,
			sha256: &"f".repeat(64),
			binary_name: "surfpool",
		};
		let err_bad = install_surfpool_with(&destination, &spec_bad, true, 1024, 1024)
			.expect_err("checksum mismatch must fail");
		drop(s_bad);
		assert!(
			matches!(err_bad, ToolError::ChecksumMismatch { .. }),
			"{err_bad}"
		);
		assert!(!destination.exists());

		Ok(())
	}

	#[test]
	fn rejects_corrupt_traversal_symlink_missing_and_oversized_tar_archives()
	-> Result<(), Box<dyn std::error::Error>> {
		let url = "https://example.invalid/surfpool.tar.gz";

		// Corrupt gzip stream.
		let corrupt = extract_binary_from_tar_gz(
			&VerifiedArchive(b"not gzip".to_vec()),
			url,
			"surfpool",
			1024,
		)
		.expect_err("corrupt gzip");
		assert!(corrupt.to_string().contains("failed to read tar header"));

		// Truncated header block.
		let mut gz = GzEncoder::new(Vec::new(), Compression::default());
		gz.write_all(&[1_u8; 100])?;
		let short_archive = VerifiedArchive(gz.finish()?);
		let short_err = extract_binary_from_tar_gz(&short_archive, url, "surfpool", 1024)
			.expect_err("truncated header");
		assert!(short_err.to_string().contains("truncated tar header"));

		// Invalid tar header checksum.
		let mut bad_header = build_tar_header("surfpool", "", 4, b'0');
		bad_header[0] ^= 0xff;
		let mut gz = GzEncoder::new(Vec::new(), Compression::default());
		gz.write_all(&bad_header)?;
		let bad_sum_err =
			extract_binary_from_tar_gz(&VerifiedArchive(gz.finish()?), url, "surfpool", 1024)
				.expect_err("bad checksum");
		assert!(
			bad_sum_err
				.to_string()
				.contains("invalid tar header checksum")
		);

		// Path traversal and rooted paths (Unix and Windows separators).
		for unsafe_path in ["../surfpool", "/surfpool", "\\surfpool"] {
			let archive = VerifiedArchive(build_tar_gz(&[(unsafe_path, "", b'0', b"evil")])?);
			let err = extract_binary_from_tar_gz(&archive, url, "surfpool", 1024)
				.expect_err("unsafe path must be rejected");
			assert!(
				err.to_string().contains("unsafe path"),
				"{unsafe_path}: {err}"
			);
		}

		// Non-regular entry matching target name (symlink).
		let symlink = VerifiedArchive(build_tar_gz(&[("surfpool", "", b'2', b"")])?);
		let sym_err =
			extract_binary_from_tar_gz(&symlink, url, "surfpool", 1024).expect_err("symlink");
		assert!(sym_err.to_string().contains("not a regular file"));

		// Extracted binary over size cap.
		let oversized = VerifiedArchive(build_tar_gz(&[("surfpool", "", b'0', &[0_u8; 64])])?);
		let over_err =
			extract_binary_from_tar_gz(&oversized, url, "surfpool", 16).expect_err("oversize");
		assert!(over_err.to_string().contains("safety limit"));

		// Truncated payload for matching entry.
		let mut gz = GzEncoder::new(Vec::new(), Compression::default());
		gz.write_all(&build_tar_header("surfpool", "", 64, b'0'))?;
		gz.write_all(b"short")?;
		let trunc_match =
			extract_binary_from_tar_gz(&VerifiedArchive(gz.finish()?), url, "surfpool", 1024)
				.expect_err("truncated match");
		assert!(trunc_match.to_string().contains("truncated archive entry"));

		// Truncated payload for skipped non-matching entry.
		let mut gz = GzEncoder::new(Vec::new(), Compression::default());
		gz.write_all(&build_tar_header("other", "", 512, b'0'))?;
		gz.write_all(b"short")?;
		let trunc_skip =
			extract_binary_from_tar_gz(&VerifiedArchive(gz.finish()?), url, "surfpool", 1024)
				.expect_err("truncated skip");
		assert!(trunc_skip.to_string().contains("truncated archive entry"));

		// Missing target binary.
		let missing = VerifiedArchive(build_tar_gz(&[("README.md", "", b'0', b"hi")])?);
		let miss_err =
			extract_binary_from_tar_gz(&missing, url, "surfpool", 1024).expect_err("missing");
		assert!(miss_err.to_string().contains("does not contain `surfpool`"));

		// Octal/UTF-8 parsing edge cases & overflow.
		assert_eq!(parse_tar_octal(b"\0\0  ", url, "size")?, 0);
		assert!(parse_tar_octal(&[0xff], url, "size").is_err());
		assert!(parse_tar_octal(b"999", url, "size").is_err());
		assert!(parse_nul_terminated_utf8(&[0xff], url, "name").is_err());
		assert_eq!(tar_padded_size(512, url)?, 512);
		assert_eq!(tar_padded_size(1, url)?, 512);
		assert!(tar_padded_size(u64::MAX, url).is_err());

		// `read_tar_block` stops as soon as TAR_BLOCK_SIZE is filled without requesting 0 bytes.
		struct ChunkedReader<'a> {
			chunks: std::collections::VecDeque<&'a [u8]>,
		}
		impl Read for ChunkedReader<'_> {
			fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
				assert!(!buf.is_empty(), "read_tar_block must not issue empty reads");
				let Some(chunk) = self.chunks.pop_front() else {
					return Ok(0);
				};
				let count = buf.len().min(chunk.len());
				buf[..count].copy_from_slice(&chunk[..count]);
				Ok(count)
			}
		}
		let first = [b'a'; 200];
		let second = [b'b'; 312];
		let mut chunked = ChunkedReader {
			chunks: std::collections::VecDeque::from([first.as_slice(), second.as_slice()]),
		};
		let mut block = [0_u8; TAR_BLOCK_SIZE];
		assert_eq!(read_tar_block(&mut chunked, &mut block)?, TAR_BLOCK_SIZE);
		assert_eq!(&block[..200], &first);
		assert_eq!(&block[200..], &second);
		assert_eq!(read_tar_block(&mut chunked, &mut block)?, 0);

		Ok(())
	}

	#[test]
	fn atomic_install_reports_parent_and_io_errors() -> Result<(), Box<dyn std::error::Error>> {
		let no_parent = write_binary_atomically(Path::new("/"), b"bin").expect_err("no parent");
		assert!(matches!(no_parent, ToolError::InstallIo { .. }));

		let temp = tempfile::tempdir()?;
		assert_ne!(
			unique_staging_path(temp.path()),
			unique_staging_path(temp.path())
		);

		let blocking_file = temp.path().join("not-a-dir");
		fs::write(&blocking_file, b"x")?;
		let blocked = write_binary_atomically(&blocking_file.join("surfpool"), b"bin")
			.expect_err("blocked parent");
		assert!(matches!(blocked, ToolError::InstallIo { .. }));

		// Destination is an existing directory so rename fails and staging is cleaned up.
		let dir_dest = temp.path().join("dest-dir");
		fs::create_dir_all(&dir_dest)?;
		let rename_err = write_binary_atomically(&dir_dest, b"bin").expect_err("rename onto dir");
		assert!(matches!(rename_err, ToolError::InstallIo { .. }));
		let leftover_staging = fs::read_dir(temp.path())?
			.filter_map(Result::ok)
			.any(|entry| entry.file_name().to_string_lossy().ends_with(".staging"));
		assert!(
			!leftover_staging,
			"staging file must be removed after failed rename"
		);

		// Staging path is an existing directory so writing the staging file fails.
		let staging_dir = temp.path().join("staging-blocked");
		fs::create_dir_all(&staging_dir)?;
		let write_err =
			write_binary_with_staging(&temp.path().join("surfpool"), &staging_dir, b"bin")
				.expect_err("write staging onto dir");
		assert!(matches!(write_err, ToolError::InstallIo { .. }));

		#[cfg(unix)]
		{
			let chmod_err =
				set_executable(&temp.path().join("missing-chmod-target")).expect_err("chmod fail");
			assert!(matches!(chmod_err, ToolError::InstallIo { .. }));
		}

		Ok(())
	}

	#[test]
	fn cache_root_install_plan_and_reader_edge_cases_are_covered()
	-> Result<(), Box<dyn std::error::Error>> {
		assert_eq!(
			surfpool_cache_root_from(Some(OsStr::new("/custom/cache")), None),
			Some(PathBuf::from("/custom/cache"))
		);
		assert_eq!(
			surfpool_cache_root_from(Some(OsStr::new("")), Some(PathBuf::from("/xdg"))),
			Some(PathBuf::from("/xdg/pina/surfpool"))
		);
		assert_eq!(surfpool_cache_root_from(None, None), None);

		assert!(matches!(
			surfpool_install_plan(None, "linux", "x86_64"),
			Err(ToolError::NoCacheDirectory {
				tool: ManagedTool::Surfpool
			})
		));
		assert!(matches!(
			surfpool_install_plan(Some(Path::new("/cache")), "freebsd", "riscv64"),
			Err(ToolError::UnsupportedPlatform { .. })
		));
		let (dest, spec) = surfpool_install_plan(Some(Path::new("/cache")), "linux", "x86_64")?;
		assert_eq!(dest, managed_surfpool_path(Path::new("/cache")));
		assert!(spec.url.ends_with("/surfpool-linux-x64.tar.gz"));

		struct FailingReader;
		impl Read for FailingReader {
			fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
				Err(io::Error::other("simulated read error"))
			}
		}
		let read_err = read_bounded_archive(FailingReader, "https://example.invalid/a.tar.gz", 128)
			.expect_err("failing reader");
		assert!(matches!(read_err, ToolError::Download { .. }));

		// Empty gzip stream hits EOF (`read == 0`) before any header block.
		let empty_gz = GzEncoder::new(Vec::new(), Compression::default()).finish()?;
		let empty_err = extract_binary_from_tar_gz(
			&VerifiedArchive(empty_gz),
			"https://example.invalid/empty.tar.gz",
			"surfpool",
			1024,
		)
		.expect_err("empty archive");
		assert!(
			empty_err
				.to_string()
				.contains("does not contain `surfpool`")
		);

		// Uncompressed gzip stream truncated mid-body lets header parsing succeed,
		// then triggers an `io::copy` read failure while skipping the entry.
		let mut raw_gz = GzEncoder::new(Vec::new(), Compression::none());
		raw_gz.write_all(&build_tar_header("other", "", 8192, b'0'))?;
		raw_gz.write_all(&[b'a'; 8192])?;
		let mut truncated_gz = raw_gz.finish()?;
		truncated_gz.truncate(1024);
		let skip_io_err = extract_binary_from_tar_gz(
			&VerifiedArchive(truncated_gz),
			"https://example.invalid/corrupt-skip.tar.gz",
			"surfpool",
			1024,
		)
		.expect_err("corrupt skip");
		assert!(
			skip_io_err
				.to_string()
				.contains("failed to skip archive entry"),
			"{skip_io_err}"
		);

		Ok(())
	}
}
