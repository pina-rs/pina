//! Decoupled SBF verified-build toolchain catalog, version resolver, and
//! Day-0 deterministic builder Dockerfile synthesis.
//!
//! Unlike monolithic wrappers that freeze one Solana CLI release per Docker
//! image, Pina decouples:
//!
//! 1. The build **driver** (`cargo-build-sbf` or `sbpf-linker`),
//! 2. The SHA-256-verified **`anza-xyz/platform-tools`** archive (which supplies
//!    the Solana `rustc` + LLVM compiler), and
//! 3. The **target SBPF ISA version** (`v3` by default).
//!
//! Projects can pin any catalog version in `pina.toml` under `[verify]`, pass
//! a custom `--toolchain-catalog <FILE>` on Day 0 when a new `platform-tools`
//! release ships, or pin an explicit `platform_tools` + `platform_tools_sha256`
//! pair directly.

use std::fmt;
use std::fs;
use std::io::Read as _;
use std::path::Path;
use std::str::FromStr;

use serde::Deserialize;
use serde::Serialize;
use sha2::Digest as _;
use sha2::Sha256;

use crate::project::VerifyConfig;
use crate::solana_loader::hex_encode;
use crate::verify_schema::TOOLCHAIN_CATALOG_SCHEMA_URI;
use crate::verify_schema::TOOLCHAIN_CATALOG_SCHEMA_VERSION;
use crate::verify_schema::ToolchainStatus;
use crate::verify_schema::VerifySchemaError;
use crate::verify_schema::VerifySchemaKind;
use crate::verify_schema::validate_json_schema_header;

/// Default `anza-xyz/platform-tools` tag shipped in Pina's built-in catalog.
pub const DEFAULT_PLATFORM_TOOLS_VERSION: &str = "v1.58";
/// Default `cargo-build-sbf` crate version shipped in Pina's built-in catalog.
pub const DEFAULT_DRIVER_VERSION: &str = "4.6.0";
/// Default SBPF architecture version emitted by Pina verified builds.
pub const DEFAULT_SBPF_ARCH: &str = "v3";
/// Default Rust Docker builder stage used to compile `cargo-build-sbf`.
const DEFAULT_BUILDER_RUST_IMAGE: &str = "rust:1.100-slim-bookworm";
/// Default minimal Debian runtime image for hermetic SBF compilation.
const DEFAULT_RUNTIME_BASE_IMAGE: &str = "debian:bookworm-slim";
/// Maximum catalog file size accepted by `--toolchain-catalog` (1 MiB).
const MAX_CATALOG_BYTES: u64 = 1_048_576;

/// SBF compilation driver supported by Pina's native verified builder.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum VerifyDriver {
	/// Anza's decoupled `cargo-build-sbf` driver with pinned `platform-tools`.
	#[default]
	#[serde(rename = "cargo-build-sbf")]
	CargoBuildSbf,
	/// Upstream Rust nightly (`build-std`) + `sbpf-linker` driver.
	#[serde(rename = "sbpf-linker")]
	SbpfLinker,
}

impl VerifyDriver {
	/// Canonical machine-readable driver name.
	#[must_use]
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::CargoBuildSbf => "cargo-build-sbf",
			Self::SbpfLinker => "sbpf-linker",
		}
	}
}

impl fmt::Display for VerifyDriver {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.as_str())
	}
}

impl FromStr for VerifyDriver {
	type Err = ToolchainCatalogError;

	fn from_str(value: &str) -> Result<Self, Self::Err> {
		match value {
			"cargo-build-sbf" => Ok(Self::CargoBuildSbf),
			"sbpf-linker" => Ok(Self::SbpfLinker),
			_ => {
				Err(ToolchainCatalogError::UnsupportedDriver {
					driver: value.to_owned(),
				})
			}
		}
	}
}

/// One SHA-256-pinned `anza-xyz/platform-tools` release in the toolchain catalog.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformToolsEntry {
	pub version: String,
	pub rust_version: String,
	pub llvm_major: u32,
	pub linux_x86_64_url: String,
	pub linux_x86_64_sha256: String,
	pub supports_sbpf_v3: bool,
	pub builder_image: Option<String>,
}

/// Mapping from an Agave release to its recommended decoupled driver and
/// `platform-tools` archive.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgaveToolchainMapping {
	pub agave_version: String,
	pub driver_version: String,
	pub platform_tools_version: String,
}

/// Versioned SBF toolchain catalog (`toolchain-catalog.v1.schema.json`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolchainCatalog {
	#[serde(rename = "$schema")]
	pub schema: String,
	pub schema_version: String,
	pub default_platform_tools: String,
	pub default_driver_version: String,
	pub platform_tools: Vec<PlatformToolsEntry>,
	pub agave_map: Vec<AgaveToolchainMapping>,
}

/// Concrete toolchain inputs resolved for one hermetic verified build.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedToolchain {
	pub status: ToolchainStatus,
	pub driver: VerifyDriver,
	pub driver_version: String,
	pub agave_version: Option<String>,
	pub platform_tools_version: Option<String>,
	pub platform_tools_url: Option<String>,
	pub platform_tools_sha256: Option<String>,
	pub sbpf_arch: String,
	pub rust_version: Option<String>,
	pub builder_image: Option<String>,
}

/// Errors returned while loading, validating, or resolving SBF toolchains.
#[non_exhaustive]
#[derive(Debug, thiserror::Error)]
pub enum ToolchainCatalogError {
	#[error("failed to read toolchain catalog `{path}`: {source}")]
	ReadFile {
		path: String,
		source: std::io::Error,
	},

	#[error("toolchain catalog `{path}` exceeds the 1 MiB safety limit")]
	TooLarge { path: String },

	#[error("failed to parse toolchain catalog `{path}`: {source}")]
	ParseJson {
		path: String,
		source: serde_json::Error,
	},

	#[error(transparent)]
	Schema(#[from] VerifySchemaError),

	#[error("invalid toolchain catalog: {reason}")]
	InvalidCatalog { reason: String },

	#[error(
		"unsupported verified-build driver `{driver}`; expected `cargo-build-sbf` or `sbpf-linker`"
	)]
	UnsupportedDriver { driver: String },

	#[error("unsupported SBPF architecture `{arch}`; expected `v0`, `v1`, `v2`, `v3`, or `v4`")]
	UnsupportedSbpfArch { arch: String },

	#[error(
		"invalid `platform_tools` version `{version}`; expected `vMAJOR.MINOR` (for example `v1.58`)"
	)]
	InvalidPlatformToolsVersion { version: String },

	#[error("invalid SHA-256 digest `{digest}`; expected 64 lowercase hexadecimal characters")]
	InvalidSha256 { digest: String },

	#[error("invalid version selector `{value}`; expected ASCII digits, dots, and hyphens")]
	InvalidVersionToken { value: String },

	#[error(
		"unknown Agave version `{version}` in toolchain catalog; pass `--toolchain-catalog` or pin \
		 `platform_tools` and `platform_tools_sha256` under `[verify]` in `pina.toml`"
	)]
	UnknownAgaveVersion { version: String },

	#[error(
		"unknown `platform-tools` version `{version}` in toolchain catalog; pass \
		 `--toolchain-catalog` or pin `platform_tools_sha256` under `[verify]` in `pina.toml`"
	)]
	UnknownPlatformToolsVersion { version: String },

	#[error(
		"`platform_tools_sha256` in `[verify]` does not match catalog digest for `{version}` \
		 (expected `{expected}`, got `{observed}`)"
	)]
	DigestMismatch {
		version: String,
		expected: String,
		observed: String,
	},

	#[error("failed to parse workspace manifest for toolchain metadata: {reason}")]
	ParseWorkspaceManifest { reason: String },
}

/// Return Pina's built-in decoupled SBF toolchain catalog with SHA-256-verified
/// `anza-xyz/platform-tools` archives (`v1.53` through `v1.58`).
#[must_use]
pub fn builtin_toolchain_catalog() -> ToolchainCatalog {
	ToolchainCatalog {
		schema: TOOLCHAIN_CATALOG_SCHEMA_URI.to_owned(),
		schema_version: TOOLCHAIN_CATALOG_SCHEMA_VERSION.to_owned(),
		default_platform_tools: DEFAULT_PLATFORM_TOOLS_VERSION.to_owned(),
		default_driver_version: DEFAULT_DRIVER_VERSION.to_owned(),
		platform_tools: vec![
			platform_tools_entry(
				"v1.53",
				"1.89.0",
				20,
				"876b5c294a38d41d40bed4592911091e92cc3f399dd17a0f9cac87b1df9ab120",
				"4.2.0",
			),
			platform_tools_entry(
				"v1.54",
				"1.89.0",
				20,
				"fcc41631c7f77561bf5412218bf297501dccf0305ea280f338f0ace2aab9f31e",
				"4.2.0",
			),
			platform_tools_entry(
				"v1.55",
				"1.89.0",
				20,
				"47933078bef90feeed58e322943c6e70e5d7c4df6db0e90859f52512c8ccadab",
				"4.2.0",
			),
			platform_tools_entry(
				"v1.56",
				"1.89.0",
				20,
				"afdad6e0672942b00d69fc51ebde0d182c9b9ed21e078357fcedb50f921dae2d",
				"4.2.0",
			),
			platform_tools_entry(
				"v1.57",
				"1.95.0",
				22,
				"b0f7af104adf726fff2a6a09ea2eb2f2d2965c92295f4d7388c08d140e0c2b00",
				"4.5.0",
			),
			platform_tools_entry(
				"v1.58",
				"1.95.0",
				22,
				"7b82eb420b5aebd1e5590db0ae25c523eca06724d4238ae02139690535636c37",
				"4.6.0",
			),
		],
		agave_map: vec![
			AgaveToolchainMapping {
				agave_version: "4.2.0".to_owned(),
				driver_version: "4.2.0".to_owned(),
				platform_tools_version: "v1.56".to_owned(),
			},
			AgaveToolchainMapping {
				agave_version: "4.3.0".to_owned(),
				driver_version: "4.3.0".to_owned(),
				platform_tools_version: "v1.57".to_owned(),
			},
			AgaveToolchainMapping {
				agave_version: "4.4.0".to_owned(),
				driver_version: "4.4.0".to_owned(),
				platform_tools_version: "v1.57".to_owned(),
			},
			AgaveToolchainMapping {
				agave_version: "4.4.1".to_owned(),
				driver_version: "4.5.0".to_owned(),
				platform_tools_version: "v1.57".to_owned(),
			},
			AgaveToolchainMapping {
				agave_version: "4.4.2".to_owned(),
				driver_version: "4.6.0".to_owned(),
				platform_tools_version: "v1.58".to_owned(),
			},
		],
	}
}

fn platform_tools_entry(
	version: &str,
	rust_version: &str,
	llvm_major: u32,
	sha256: &str,
	driver_tag: &str,
) -> PlatformToolsEntry {
	PlatformToolsEntry {
		version: version.to_owned(),
		rust_version: rust_version.to_owned(),
		llvm_major,
		linux_x86_64_url: format!(
			"https://github.com/anza-xyz/platform-tools/releases/download/{version}/platform-tools-linux-x86_64.tar.bz2"
		),
		linux_x86_64_sha256: sha256.to_owned(),
		supports_sbpf_v3: true,
		builder_image: Some(format!(
			"ghcr.io/pina-rs/sbf-builder:{version}-cbf{driver_tag}"
		)),
	}
}

/// Load Pina's built-in toolchain catalog or an operator-supplied JSON catalog
/// override validated fail-closed against `toolchain-catalog` v1.
///
/// # Errors
///
/// Returns [`ToolchainCatalogError`] when the override file cannot be read,
/// exceeds 1 MiB, fails `SemVer` schema validation, or contains malformed URLs
/// or SHA-256 digests.
pub fn load_toolchain_catalog(
	override_path: Option<&Path>,
) -> Result<ToolchainCatalog, ToolchainCatalogError> {
	let Some(path) = override_path else {
		return Ok(builtin_toolchain_catalog());
	};

	let bytes = read_bounded_catalog_bytes(path).map_err(|source| {
		ToolchainCatalogError::ReadFile {
			path: path.display().to_string(),
			source,
		}
	})?;
	if bytes.len() as u64 > MAX_CATALOG_BYTES {
		return Err(ToolchainCatalogError::TooLarge {
			path: path.display().to_string(),
		});
	}

	let raw_value: serde_json::Value =
		serde_json::from_slice(&bytes).map_err(|source| parse_catalog_json_err(path, source))?;
	validate_json_schema_header(VerifySchemaKind::ToolchainCatalog, &raw_value)?;

	let catalog: ToolchainCatalog =
		serde_json::from_slice(&bytes).map_err(|source| parse_catalog_json_err(path, source))?;
	validate_catalog(&catalog)?;
	Ok(catalog)
}

fn read_bounded_catalog_bytes(path: &Path) -> std::io::Result<Vec<u8>> {
	let file = fs::File::open(path)?;
	let mut bytes = Vec::new();
	file.take(MAX_CATALOG_BYTES + 1).read_to_end(&mut bytes)?;
	Ok(bytes)
}

fn parse_catalog_json_err(path: &Path, source: serde_json::Error) -> ToolchainCatalogError {
	ToolchainCatalogError::ParseJson {
		path: path.display().to_string(),
		source,
	}
}

fn validate_catalog(catalog: &ToolchainCatalog) -> Result<(), ToolchainCatalogError> {
	if catalog.platform_tools.is_empty() {
		return Err(ToolchainCatalogError::InvalidCatalog {
			reason: "platformTools must contain at least one entry".to_owned(),
		});
	}

	validate_platform_tools_tag(&catalog.default_platform_tools)?;
	validate_version_token(&catalog.default_driver_version)?;

	for entry in &catalog.platform_tools {
		validate_platform_tools_tag(&entry.version)?;
		validate_version_token(&entry.rust_version)?;
		validate_sha256_lower(&entry.linux_x86_64_sha256)?;
		if !entry.linux_x86_64_url.starts_with("https://") {
			return Err(ToolchainCatalogError::InvalidCatalog {
				reason: format!("platformTools `{}` URL must use https://", entry.version),
			});
		}
	}

	if !catalog
		.platform_tools
		.iter()
		.any(|entry| entry.version == catalog.default_platform_tools)
	{
		return Err(ToolchainCatalogError::InvalidCatalog {
			reason: format!(
				"defaultPlatformTools `{}` is missing from platformTools",
				catalog.default_platform_tools
			),
		});
	}

	for mapping in &catalog.agave_map {
		validate_version_token(&mapping.agave_version)?;
		validate_version_token(&mapping.driver_version)?;
		validate_platform_tools_tag(&mapping.platform_tools_version)?;
	}

	Ok(())
}

/// Resolve the exact hermetic SBF toolchain for a project from `[verify]` in
/// `pina.toml`, workspace `Cargo.toml` metadata (`[workspace.metadata.solana]`
/// and `[workspace.metadata.cli]`), and the active [`ToolchainCatalog`].
///
/// # Errors
///
/// Returns [`ToolchainCatalogError`] when any requested driver, arch, version,
/// or digest is invalid or absent from the catalog without an explicit digest.
pub fn resolve_toolchain(
	catalog: &ToolchainCatalog,
	config: &VerifyConfig,
	workspace_manifest_toml: &str,
) -> Result<ResolvedToolchain, ToolchainCatalogError> {
	let driver = match config.driver.as_deref() {
		Some(raw) => VerifyDriver::from_str(raw)?,
		None => VerifyDriver::CargoBuildSbf,
	};
	let sbpf_arch = config.sbpf_arch.as_deref().unwrap_or(DEFAULT_SBPF_ARCH);
	validate_sbpf_arch(sbpf_arch)?;

	if driver == VerifyDriver::SbpfLinker {
		let driver_version = config
			.driver_version
			.clone()
			.unwrap_or_else(|| "0.2.3".to_owned());
		validate_version_token(&driver_version)?;
		let rust_version = config
			.rust_version
			.clone()
			.unwrap_or_else(|| "nightly-2026-09-15".to_owned());
		validate_version_token(&rust_version)?;
		return Ok(ResolvedToolchain {
			status: ToolchainStatus::CatalogPinned,
			driver,
			driver_version,
			agave_version: None,
			platform_tools_version: None,
			platform_tools_url: None,
			platform_tools_sha256: None,
			sbpf_arch: sbpf_arch.to_owned(),
			rust_version: Some(rust_version),
			builder_image: config.builder_image.clone(),
		});
	}

	let (ws_tools_version, ws_agave_version) =
		parse_workspace_toolchain_metadata(workspace_manifest_toml)?;

	let requested_agave = config.agave.as_deref().or(ws_agave_version.as_deref());
	let agave_mapping = if let Some(agave_ver) = requested_agave {
		validate_version_token(agave_ver)?;
		let found = catalog
			.agave_map
			.iter()
			.find(|entry| entry.agave_version == agave_ver);
		if config.agave.is_some() && found.is_none() {
			return Err(ToolchainCatalogError::UnknownAgaveVersion {
				version: agave_ver.to_owned(),
			});
		}
		found
	} else {
		None
	};

	let platform_tools_version = config
		.platform_tools
		.as_deref()
		.or(ws_tools_version.as_deref())
		.or_else(|| agave_mapping.map(|m| m.platform_tools_version.as_str()))
		.unwrap_or(catalog.default_platform_tools.as_str());
	validate_platform_tools_tag(platform_tools_version)?;

	let driver_version = config
		.driver_version
		.as_deref()
		.or_else(|| agave_mapping.map(|m| m.driver_version.as_str()))
		.unwrap_or(catalog.default_driver_version.as_str());
	validate_version_token(driver_version)?;

	if let Some(custom_sha) = config.platform_tools_sha256.as_deref() {
		validate_sha256_lower(custom_sha)?;
	}

	let catalog_entry = catalog
		.platform_tools
		.iter()
		.find(|entry| entry.version == platform_tools_version);

	let (status, url, sha256, rust_version, default_image) = if let Some(entry) = catalog_entry {
		if let Some(expected_override) = config.platform_tools_sha256.as_deref()
			&& expected_override != entry.linux_x86_64_sha256
		{
			return Err(ToolchainCatalogError::DigestMismatch {
				version: entry.version.clone(),
				expected: entry.linux_x86_64_sha256.clone(),
				observed: expected_override.to_owned(),
			});
		}
		(
			ToolchainStatus::CatalogPinned,
			entry.linux_x86_64_url.clone(),
			entry.linux_x86_64_sha256.clone(),
			config
				.rust_version
				.clone()
				.unwrap_or_else(|| entry.rust_version.clone()),
			entry.builder_image.clone(),
		)
	} else {
		let Some(custom_sha) = config.platform_tools_sha256.as_deref() else {
			return Err(ToolchainCatalogError::UnknownPlatformToolsVersion {
				version: platform_tools_version.to_owned(),
			});
		};
		let url = format!(
			"https://github.com/anza-xyz/platform-tools/releases/download/{platform_tools_version}/platform-tools-linux-x86_64.tar.bz2"
		);
		let rust_version = config
			.rust_version
			.clone()
			.unwrap_or_else(|| "custom".to_owned());
		(
			ToolchainStatus::CustomDigest,
			url,
			custom_sha.to_owned(),
			rust_version,
			None,
		)
	};

	Ok(ResolvedToolchain {
		status,
		driver,
		driver_version: driver_version.to_owned(),
		agave_version: agave_mapping.map(|m| m.agave_version.clone()),
		platform_tools_version: Some(platform_tools_version.to_owned()),
		platform_tools_url: Some(url),
		platform_tools_sha256: Some(sha256),
		sbpf_arch: sbpf_arch.to_owned(),
		rust_version: Some(rust_version),
		builder_image: config.builder_image.clone().or(default_image),
	})
}

fn parse_workspace_toolchain_metadata(
	manifest_toml: &str,
) -> Result<(Option<String>, Option<String>), ToolchainCatalogError> {
	let parsed: toml::Value = toml::from_str(manifest_toml).map_err(|error| {
		ToolchainCatalogError::ParseWorkspaceManifest {
			reason: error.to_string(),
		}
	})?;

	let ws_meta = parsed.get("workspace").and_then(|ws| ws.get("metadata"));
	let tools_version = ws_meta
		.and_then(|meta| meta.get("solana"))
		.and_then(|solana| solana.get("tools-version"))
		.and_then(toml::Value::as_str)
		.map(str::to_owned);
	let agave_version = ws_meta
		.and_then(|meta| meta.get("cli"))
		.and_then(|cli| cli.get("solana"))
		.and_then(toml::Value::as_str)
		.map(str::to_owned);

	Ok((tools_version, agave_version))
}

fn validate_sbpf_arch(arch: &str) -> Result<(), ToolchainCatalogError> {
	if matches!(arch, "v0" | "v1" | "v2" | "v3" | "v4") {
		return Ok(());
	}
	Err(ToolchainCatalogError::UnsupportedSbpfArch {
		arch: arch.to_owned(),
	})
}

fn validate_platform_tools_tag(version: &str) -> Result<(), ToolchainCatalogError> {
	let valid = version.strip_prefix('v').is_some_and(|rest| {
		let mut parts = rest.split('.');
		let major = parts
			.next()
			.is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
		let minor = parts
			.next()
			.is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
		let patch_ok = match parts.next() {
			None => true,
			Some(p) => !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()),
		};
		major && minor && patch_ok && parts.next().is_none()
	});

	if valid {
		return Ok(());
	}

	Err(ToolchainCatalogError::InvalidPlatformToolsVersion {
		version: version.to_owned(),
	})
}

fn validate_sha256_lower(digest: &str) -> Result<(), ToolchainCatalogError> {
	if digest.len() == 64
		&& digest
			.bytes()
			.all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
	{
		return Ok(());
	}
	Err(ToolchainCatalogError::InvalidSha256 {
		digest: digest.to_owned(),
	})
}

fn validate_version_token(value: &str) -> Result<(), ToolchainCatalogError> {
	if !value.is_empty()
		&& value.len() <= 64
		&& value
			.bytes()
			.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
	{
		return Ok(());
	}
	Err(ToolchainCatalogError::InvalidVersionToken {
		value: value.to_owned(),
	})
}

/// Synthesize a deterministic, multi-stage, non-root `Dockerfile` for any
/// [`ResolvedToolchain`].
///
/// This enables Day-0 hermetic builds for brand-new `platform-tools` or
/// `cargo-build-sbf` releases without waiting for a prebuilt GHCR image.
#[must_use]
pub fn synthesize_builder_dockerfile(toolchain: &ResolvedToolchain) -> String {
	match toolchain.driver {
		VerifyDriver::CargoBuildSbf => {
			let tools_ver = toolchain
				.platform_tools_version
				.as_deref()
				.unwrap_or(DEFAULT_PLATFORM_TOOLS_VERSION);
			let tools_url = toolchain.platform_tools_url.as_deref().unwrap_or("");
			let tools_sha = toolchain.platform_tools_sha256.as_deref().unwrap_or("");
			let driver_ver = &toolchain.driver_version;
			format!(
				r#"# Synthesized by Pina — deterministic hermetic SBF builder ({tools_ver}, cargo-build-sbf {driver_ver})
FROM {DEFAULT_BUILDER_RUST_IMAGE} AS driver-builder
RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates pkg-config libssl-dev \
    && rm -rf /var/lib/apt/lists/* \
    && cargo install --locked cargo-build-sbf --version "{driver_ver}" --root /out

FROM {DEFAULT_RUNTIME_BASE_IMAGE} AS tools-fetcher
RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates curl bzip2 \
    && rm -rf /var/lib/apt/lists/* \
    && mkdir -p "/opt/solana/platform-tools/{tools_ver}/platform-tools" \
    && curl -fsSL "{tools_url}" -o /tmp/platform-tools.tar.bz2 \
    && echo "{tools_sha}  /tmp/platform-tools.tar.bz2" | sha256sum -c - \
    && tar -xjf /tmp/platform-tools.tar.bz2 -C "/opt/solana/platform-tools/{tools_ver}/platform-tools" \
    && rm -f /tmp/platform-tools.tar.bz2 \
    && chmod -R a+rX /opt/solana

FROM {DEFAULT_RUNTIME_BASE_IMAGE}
RUN apt-get update && apt-get install -y --no-install-recommends \
        gcc libc6-dev libssl3 \
    && rm -rf /var/lib/apt/lists/* \
    && useradd -m -u 1000 -s /bin/sh builder

COPY --from=driver-builder /out/bin/cargo-build-sbf /usr/local/bin/cargo-build-sbf
COPY --from=tools-fetcher /opt/solana /opt/solana

ENV SOLANA_PLATFORM_TOOLS_DIR="/opt/solana/platform-tools" \
    PATH="/opt/solana/platform-tools/{tools_ver}/platform-tools/rust/bin:/opt/solana/platform-tools/{tools_ver}/platform-tools/llvm/bin:/usr/local/bin:/usr/bin:/bin" \
    RUSTC="/opt/solana/platform-tools/{tools_ver}/platform-tools/rust/bin/rustc" \
    CARGO="/opt/solana/platform-tools/{tools_ver}/platform-tools/rust/bin/cargo" \
    SOURCE_DATE_EPOCH="0" \
    CARGO_INCREMENTAL="0" \
    TZ="UTC" \
    LC_ALL="C"

USER builder
WORKDIR /work
"#
			)
		}
		VerifyDriver::SbpfLinker => {
			let driver_ver = &toolchain.driver_version;
			let rust_ver = toolchain
				.rust_version
				.as_deref()
				.unwrap_or("nightly-2026-09-15");
			format!(
				r#"# Synthesized by Pina — deterministic hermetic sbpf-linker builder ({rust_ver}, sbpf-linker {driver_ver})
FROM {DEFAULT_BUILDER_RUST_IMAGE} AS linker-builder
RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates pkg-config libssl-dev llvm-dev libclang-dev clang cmake \
    && rm -rf /var/lib/apt/lists/* \
    && cargo install --locked sbpf-linker --version "{driver_ver}" --root /out

FROM {DEFAULT_RUNTIME_BASE_IMAGE}
RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates curl gcc libc6-dev libssl3 \
    && rm -rf /var/lib/apt/lists/* \
    && curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain "{rust_ver}" --component rust-src \
    && useradd -m -u 1000 -s /bin/sh builder \
    && chmod -R a+rX /root/.rustup /root/.cargo

COPY --from=linker-builder /out/bin/sbpf-linker /usr/local/bin/sbpf-linker

ENV RUSTUP_HOME="/root/.rustup" \
    CARGO_HOME="/tmp/cargo" \
    PATH="/root/.cargo/bin:/usr/local/bin:/usr/bin:/bin" \
    SOURCE_DATE_EPOCH="0" \
    CARGO_INCREMENTAL="0" \
    TZ="UTC" \
    LC_ALL="C"

USER builder
WORKDIR /work
"#
			)
		}
	}
}

/// Derive a stable, content-addressed local OCI image tag from a synthesized
/// Dockerfile so repeated verified builds reuse the cached local image.
#[must_use]
pub fn local_builder_image_tag(dockerfile: &str) -> String {
	let digest = hex_encode(&Sha256::digest(dockerfile.as_bytes()));
	format!("pina-sbf-builder:local-{}", &digest[..16])
}

/// Format a [`ToolchainCatalog`] for human-readable terminal output
/// (`pina verify toolchains`).
#[must_use]
pub fn render_toolchain_catalog_text(catalog: &ToolchainCatalog) -> String {
	use std::fmt::Write as _;

	let mut out = String::new();
	let _ = writeln!(
		out,
		"Pina SBF Verified Toolchain Catalog (schema v{})",
		catalog.schema_version
	);
	let _ = writeln!(
		out,
		"  Default platform-tools: {} (cargo-build-sbf {})",
		catalog.default_platform_tools, catalog.default_driver_version
	);
	out.push_str("\nPinned anza-xyz/platform-tools archives (linux-x86_64):\n");
	for entry in &catalog.platform_tools {
		let sbpf = if entry.supports_sbpf_v3 { "v3" } else { "v0" };
		let _ = writeln!(
			out,
			"  {:<6} rust {:<7} llvm {:<2} sbpf {}  sha256:{}",
			entry.version,
			entry.rust_version,
			entry.llvm_major,
			sbpf,
			&entry.linux_x86_64_sha256[..16]
		);
	}

	if !catalog.agave_map.is_empty() {
		out.push_str("\nAgave release mappings:\n");
		for mapping in &catalog.agave_map {
			let _ = writeln!(
				out,
				"  agave {:<7} -> cargo-build-sbf {:<6} + platform-tools {}",
				mapping.agave_version, mapping.driver_version, mapping.platform_tools_version
			);
		}
	}

	out
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn builtin_catalog_is_valid_and_matches_v1_schema() {
		let catalog = builtin_toolchain_catalog();
		validate_catalog(&catalog).unwrap();
		assert_eq!(
			catalog.default_platform_tools,
			DEFAULT_PLATFORM_TOOLS_VERSION
		);
		assert_eq!(catalog.default_driver_version, DEFAULT_DRIVER_VERSION);
		assert!(catalog.platform_tools.len() >= 6);
		assert!(catalog.agave_map.len() >= 5);

		let val = serde_json::to_value(&catalog).unwrap();
		validate_json_schema_header(VerifySchemaKind::ToolchainCatalog, &val).unwrap();

		let text = render_toolchain_catalog_text(&catalog);
		assert!(text.contains("Pina SBF Verified Toolchain Catalog (schema v1.0.0)"));
		assert!(text.contains("v1.58"));
		assert!(text.contains("1.95.0"));
		assert!(text.contains("agave 4.4.2"));
		assert!(text.contains("sbpf v3"));

		// Also cover supports_sbpf_v3 == false formatting branch and empty agave_map.
		let mut v0_catalog = catalog.clone();
		v0_catalog.platform_tools[0].supports_sbpf_v3 = false;
		v0_catalog.agave_map.clear();
		let v0_text = render_toolchain_catalog_text(&v0_catalog);
		assert!(v0_text.contains("sbpf v0"));
		assert!(!v0_text.contains("Agave release mappings:"));
	}

	#[test]
	fn resolves_defaults_workspace_metadata_pina_toml_custom_digests_and_sbpf_linker() {
		let catalog = builtin_toolchain_catalog();

		// 1. Built-in default
		let default_res = resolve_toolchain(&catalog, &VerifyConfig::default(), "").unwrap();
		assert_eq!(default_res.status, ToolchainStatus::CatalogPinned);
		assert_eq!(default_res.driver, VerifyDriver::CargoBuildSbf);
		assert_eq!(default_res.driver.to_string(), "cargo-build-sbf");
		assert_eq!(default_res.driver_version, "4.6.0");
		assert_eq!(default_res.platform_tools_version.as_deref(), Some("v1.58"));
		assert_eq!(default_res.sbpf_arch, "v3");
		assert_eq!(default_res.rust_version.as_deref(), Some("1.95.0"));

		// 2. Fallback to [workspace.metadata.cli] solana = "4.3.0"
		let ws_cli = resolve_toolchain(
			&catalog,
			&VerifyConfig::default(),
			"[workspace.metadata.cli]\nsolana = \"4.3.0\"\n",
		)
		.unwrap();
		assert_eq!(ws_cli.agave_version.as_deref(), Some("4.3.0"));
		assert_eq!(ws_cli.driver_version, "4.3.0");
		assert_eq!(ws_cli.platform_tools_version.as_deref(), Some("v1.57"));

		// Unknown workspace CLI agave version falls back gracefully to default instead of blocking.
		let ws_unknown_cli = resolve_toolchain(
			&catalog,
			&VerifyConfig::default(),
			"[workspace.metadata.cli]\nsolana = \"3.0.0\"\n",
		)
		.unwrap();
		assert_eq!(
			ws_unknown_cli.platform_tools_version.as_deref(),
			Some("v1.58")
		);

		// 3. [workspace.metadata.solana] tools-version takes precedence over cli agave map.
		let ws_tools = resolve_toolchain(
			&catalog,
			&VerifyConfig::default(),
			"[workspace.metadata.solana]\ntools-version = \"v1.54\"\n[workspace.metadata.cli]\nsolana = \"4.3.0\"\n",
		)
		.unwrap();
		assert_eq!(ws_tools.platform_tools_version.as_deref(), Some("v1.54"));
		assert_eq!(ws_tools.rust_version.as_deref(), Some("1.89.0"));

		// 4. Explicit [verify] agave = "4.4.2" + matching SHA-256 override.
		let explicit_cfg = VerifyConfig {
			agave: Some("4.4.2".to_owned()),
			platform_tools_sha256: Some(
				"7b82eb420b5aebd1e5590db0ae25c523eca06724d4238ae02139690535636c37".to_owned(),
			),
			sbpf_arch: Some("v3".to_owned()),
			..VerifyConfig::default()
		};
		let resolved_explicit = resolve_toolchain(&catalog, &explicit_cfg, "").unwrap();
		assert_eq!(resolved_explicit.agave_version.as_deref(), Some("4.4.2"));
		assert_eq!(resolved_explicit.status, ToolchainStatus::CatalogPinned);

		// 5. Day-0 custom platform-tools + explicit SHA-256 digest (not in built-in catalog yet).
		let day0_sha = "1".repeat(64);
		let day0_cfg = VerifyConfig {
			platform_tools: Some("v1.99".to_owned()),
			platform_tools_sha256: Some(day0_sha.clone()),
			..VerifyConfig::default()
		};
		let day0 = resolve_toolchain(&catalog, &day0_cfg, "").unwrap();
		assert_eq!(day0.status, ToolchainStatus::CustomDigest);
		assert_eq!(day0.platform_tools_version.as_deref(), Some("v1.99"));
		assert_eq!(
			day0.platform_tools_sha256.as_deref(),
			Some(day0_sha.as_str())
		);
		assert!(
			day0.platform_tools_url
				.as_deref()
				.unwrap()
				.contains("v1.99")
		);

		// 6. sbpf-linker driver path.
		let linker_cfg = VerifyConfig {
			driver: Some("sbpf-linker".to_owned()),
			sbpf_arch: Some("v3".to_owned()),
			..VerifyConfig::default()
		};
		let linker = resolve_toolchain(&catalog, &linker_cfg, "").unwrap();
		assert_eq!(linker.driver, VerifyDriver::SbpfLinker);
		assert_eq!(linker.driver.to_string(), "sbpf-linker");
		assert_eq!(linker.driver_version, "0.2.3");
		assert!(linker.platform_tools_version.is_none());

		// 7. Dockerfile synthesis and deterministic local image tag for both drivers.
		let sbf_df = synthesize_builder_dockerfile(&default_res);
		assert!(sbf_df.contains("cargo install --locked cargo-build-sbf --version \"4.6.0\""));
		assert!(sbf_df.contains("sha256sum -c -"));
		assert!(sbf_df.contains("SOLANA_PLATFORM_TOOLS_DIR=\"/opt/solana/platform-tools\""));
		assert!(sbf_df.contains("USER builder"));
		let tag1 = local_builder_image_tag(&sbf_df);
		let tag2 = local_builder_image_tag(&sbf_df);
		assert_eq!(tag1, tag2);
		assert!(tag1.starts_with("pina-sbf-builder:local-"));
		assert_eq!(tag1.len(), "pina-sbf-builder:local-".len() + 16);

		let linker_df = synthesize_builder_dockerfile(&linker);
		assert!(linker_df.contains("cargo install --locked sbpf-linker --version \"0.2.3\""));
		assert!(linker_df.contains("nightly-2026-09-15"));
		assert_ne!(local_builder_image_tag(&linker_df), tag1);
	}

	#[test]
	fn rejects_invalid_catalog_files_versions_digests_and_drivers() {
		let dir = tempfile::tempdir().unwrap();
		let catalog = builtin_toolchain_catalog();

		// Load built-in when override is None.
		assert_eq!(load_toolchain_catalog(None).unwrap(), catalog);

		// Valid override file succeeds.
		let valid_path = dir.path().join("catalog.json");
		fs::write(&valid_path, serde_json::to_vec_pretty(&catalog).unwrap()).unwrap();
		assert_eq!(load_toolchain_catalog(Some(&valid_path)).unwrap(), catalog);

		// Missing file -> ReadFile.
		assert!(matches!(
			load_toolchain_catalog(Some(&dir.path().join("missing.json"))),
			Err(ToolchainCatalogError::ReadFile { .. })
		));

		// Exact MAX_CATALOG_BYTES boundary succeeds; MAX_CATALOG_BYTES + 1 fails with TooLarge.
		let exact_path = dir.path().join("exact.json");
		let mut exact_bytes = serde_json::to_vec(&catalog).unwrap();
		exact_bytes.resize(MAX_CATALOG_BYTES as usize, b' ');
		fs::write(&exact_path, &exact_bytes).unwrap();
		assert_eq!(load_toolchain_catalog(Some(&exact_path)).unwrap(), catalog);

		let big_path = dir.path().join("big.json");
		fs::write(&big_path, vec![b' '; (MAX_CATALOG_BYTES + 1) as usize]).unwrap();
		assert!(matches!(
			load_toolchain_catalog(Some(&big_path)),
			Err(ToolchainCatalogError::TooLarge { .. })
		));

		// Invalid JSON -> ParseJson.
		let bad_json = dir.path().join("bad.json");
		fs::write(&bad_json, "{not json").unwrap();
		assert!(matches!(
			load_toolchain_catalog(Some(&bad_json)),
			Err(ToolchainCatalogError::ParseJson { .. })
		));

		// Valid SemVer header but missing catalog fields -> ParseJson.
		let incomplete_json = dir.path().join("incomplete.json");
		fs::write(&incomplete_json, r#"{"schemaVersion":"1.0.0"}"#).unwrap();
		assert!(matches!(
			load_toolchain_catalog(Some(&incomplete_json)),
			Err(ToolchainCatalogError::ParseJson { .. })
		));

		assert_eq!(
			VerifyDriver::from_str("cargo-build-sbf").unwrap(),
			VerifyDriver::CargoBuildSbf
		);

		// Unsupported major schemaVersion -> Schema(UnsupportedMajor).
		let mut wrong_major = serde_json::to_value(&catalog).unwrap();
		wrong_major["schemaVersion"] = serde_json::json!("2.0.0");
		let major_path = dir.path().join("major2.json");
		fs::write(&major_path, serde_json::to_vec(&wrong_major).unwrap()).unwrap();
		assert!(matches!(
			load_toolchain_catalog(Some(&major_path)),
			Err(ToolchainCatalogError::Schema(
				VerifySchemaError::UnsupportedMajor { .. }
			))
		));

		// Catalog validation edge cases: empty platformTools, http URL, missing default.
		let mut empty_cat = catalog.clone();
		empty_cat.platform_tools.clear();
		assert!(matches!(
			validate_catalog(&empty_cat),
			Err(ToolchainCatalogError::InvalidCatalog { .. })
		));

		let mut http_cat = catalog.clone();
		http_cat.platform_tools[0].linux_x86_64_url =
			"http://insecure.example/t.tar.bz2".to_owned();
		assert!(matches!(
			validate_catalog(&http_cat),
			Err(ToolchainCatalogError::InvalidCatalog { .. })
		));

		let mut missing_default = catalog.clone();
		missing_default.default_platform_tools = "v1.99".to_owned();
		assert!(matches!(
			validate_catalog(&missing_default),
			Err(ToolchainCatalogError::InvalidCatalog { .. })
		));

		// Invalid driver, arch, version tags, SHA-256, unknown agave, unknown tools, digest mismatch, bad TOML.
		assert!(matches!(
			VerifyDriver::from_str("cargo-build-bpf"),
			Err(ToolchainCatalogError::UnsupportedDriver { .. })
		));
		assert!(matches!(
			resolve_toolchain(
				&catalog,
				&VerifyConfig {
					sbpf_arch: Some("v9".to_owned()),
					..VerifyConfig::default()
				},
				""
			),
			Err(ToolchainCatalogError::UnsupportedSbpfArch { .. })
		));
		assert!(matches!(
			resolve_toolchain(
				&catalog,
				&VerifyConfig {
					agave: Some("9.9.9".to_owned()),
					..VerifyConfig::default()
				},
				""
			),
			Err(ToolchainCatalogError::UnknownAgaveVersion { .. })
		));
		assert!(matches!(
			resolve_toolchain(
				&catalog,
				&VerifyConfig {
					platform_tools: Some("v1.99".to_owned()),
					..VerifyConfig::default()
				},
				""
			),
			Err(ToolchainCatalogError::UnknownPlatformToolsVersion { .. })
		));
		assert!(matches!(
			resolve_toolchain(
				&catalog,
				&VerifyConfig {
					platform_tools: Some("v1.58".to_owned()),
					platform_tools_sha256: Some("0".repeat(64)),
					..VerifyConfig::default()
				},
				""
			),
			Err(ToolchainCatalogError::DigestMismatch { .. })
		));
		assert!(matches!(
			resolve_toolchain(&catalog, &VerifyConfig::default(), "bad = [toml"),
			Err(ToolchainCatalogError::ParseWorkspaceManifest { .. })
		));

		// Version/tag/sha validators boundary checks.
		assert!(validate_platform_tools_tag("v1.58.1").is_ok());
		for bad_tag in [
			"1.58",
			"v1",
			"v1.",
			"v.58",
			"va.58",
			"v1.a",
			"v1.58.",
			"v1.58.x",
			"v1.58.1.2",
		] {
			assert!(matches!(
				validate_platform_tools_tag(bad_tag),
				Err(ToolchainCatalogError::InvalidPlatformToolsVersion { .. })
			));
		}
		assert!(validate_sha256_lower(&"0123456789abcdef".repeat(4)).is_ok());
		for bad_sha in ["abc", &"A".repeat(64), &"g".repeat(64)] {
			assert!(matches!(
				validate_sha256_lower(bad_sha),
				Err(ToolchainCatalogError::InvalidSha256 { .. })
			));
		}
		assert!(validate_version_token(&"a".repeat(64)).is_ok());
		for bad_tok in ["", &"a".repeat(65), "4.6.0;rm -rf /"] {
			assert!(matches!(
				validate_version_token(bad_tok),
				Err(ToolchainCatalogError::InvalidVersionToken { .. })
			));
		}
	}
}
