//! Versioned JSON Schema registry and `SemVer` compatibility contract for
//! Pina's verification documents.
//!
//! Every verification artifact emitted by `pina verify` carries both a
//! permanent `$schema` URI and a strict `X.Y.Z` `SemVer` `schemaVersion`:
//!
//! - **Major bumps** are breaking; consumers MUST fail closed on an unknown
//!   major version.
//! - **Minor bumps** are strictly additive; consumers on the same major version
//!   safely ignore unknown fields while surfacing a compatibility notice when
//!   reading a document written by a newer minor release.
//! - **Patch bumps** refine documentation or validation descriptions without
//!   changing the wire shape.

use std::fmt;
use std::str::FromStr;

use semver::Version;
use serde::Deserialize;
use serde::Serialize;

/// Current `SemVer` version of the Multidimensional Trust Verdict document.
pub const VERDICT_SCHEMA_VERSION: &str = "1.0.0";
/// Permanent `$schema` URI for Multidimensional Trust Verdict v1.
pub const VERDICT_SCHEMA_URI: &str = "https://pina.rs/schemas/verify/v1/verdict.schema.json";

/// Current `SemVer` version of the in-toto v1 verified build record document.
pub const BUILD_RECORD_SCHEMA_VERSION: &str = "2.0.0";
/// Permanent `$schema` URI for Verified Build Record v2.
pub const BUILD_RECORD_SCHEMA_URI: &str =
	"https://pina.rs/schemas/verify/v2/build-record.schema.json";

/// Current `SemVer` version of the decoupled SBF toolchain catalog document.
pub const TOOLCHAIN_CATALOG_SCHEMA_VERSION: &str = "1.0.0";
/// Permanent `$schema` URI for Toolchain Catalog v1.
pub const TOOLCHAIN_CATALOG_SCHEMA_URI: &str =
	"https://pina.rs/schemas/verify/v1/toolchain-catalog.schema.json";

/// Current `SemVer` version of the static build-time attack surface audit document.
pub const BUILD_AUDIT_SCHEMA_VERSION: &str = "1.0.0";
/// Permanent `$schema` URI for Build-Time Audit v1.
pub const BUILD_AUDIT_SCHEMA_URI: &str =
	"https://pina.rs/schemas/verify/v1/build-audit.schema.json";

const VERDICT_SCHEMA_JSON: &str = include_str!("../schemas/verify/verdict.v1.schema.json");
const BUILD_RECORD_SCHEMA_JSON: &str =
	include_str!("../schemas/verify/build-record.v2.schema.json");
const TOOLCHAIN_CATALOG_SCHEMA_JSON: &str =
	include_str!("../schemas/verify/toolchain-catalog.v1.schema.json");
const BUILD_AUDIT_SCHEMA_JSON: &str = include_str!("../schemas/verify/build-audit.v1.schema.json");

/// Every versioned verification document published by Pina.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VerifySchemaKind {
	/// Multidimensional Trust Verdict emitted by `pina verify program --json`.
	Verdict,
	/// Verified build provenance receipt (in-toto v1) emitted by `pina build --verify`.
	BuildRecord,
	/// Decoupled SBF toolchain and `platform-tools` digest catalog.
	ToolchainCatalog,
	/// Zero-execution build-time attack surface report emitted by `pina verify audit-build --json`.
	BuildAudit,
}

impl VerifySchemaKind {
	/// All supported verification schema documents in canonical display order.
	pub const ALL: &'static [Self] = &[
		Self::Verdict,
		Self::BuildRecord,
		Self::ToolchainCatalog,
		Self::BuildAudit,
	];

	/// Canonical CLI identifier for this document kind.
	#[must_use]
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::Verdict => "verdict",
			Self::BuildRecord => "build-record",
			Self::ToolchainCatalog => "toolchain-catalog",
			Self::BuildAudit => "build-audit",
		}
	}

	/// Current `SemVer` schema version written by this build.
	#[must_use]
	pub const fn current_version(self) -> &'static str {
		match self {
			Self::Verdict => VERDICT_SCHEMA_VERSION,
			Self::BuildRecord => BUILD_RECORD_SCHEMA_VERSION,
			Self::ToolchainCatalog => TOOLCHAIN_CATALOG_SCHEMA_VERSION,
			Self::BuildAudit => BUILD_AUDIT_SCHEMA_VERSION,
		}
	}

	/// Current `SemVer` schema version as a parsed [`Version`].
	#[must_use]
	pub fn current_semver(self) -> Version {
		match self {
			Self::Verdict | Self::ToolchainCatalog | Self::BuildAudit => Version::new(1, 0, 0),
			Self::BuildRecord => Version::new(2, 0, 0),
		}
	}

	/// Supported major schema version enforced by fail-closed compatibility checks.
	#[must_use]
	pub const fn supported_major(self) -> u64 {
		match self {
			Self::Verdict | Self::ToolchainCatalog | Self::BuildAudit => 1,
			Self::BuildRecord => 2,
		}
	}

	/// Permanent `$schema` / `$id` URI for this document kind.
	#[must_use]
	pub const fn schema_uri(self) -> &'static str {
		match self {
			Self::Verdict => VERDICT_SCHEMA_URI,
			Self::BuildRecord => BUILD_RECORD_SCHEMA_URI,
			Self::ToolchainCatalog => TOOLCHAIN_CATALOG_SCHEMA_URI,
			Self::BuildAudit => BUILD_AUDIT_SCHEMA_URI,
		}
	}

	/// Embedded Draft 2020-12 JSON Schema text.
	#[must_use]
	pub const fn schema_json(self) -> &'static str {
		match self {
			Self::Verdict => VERDICT_SCHEMA_JSON,
			Self::BuildRecord => BUILD_RECORD_SCHEMA_JSON,
			Self::ToolchainCatalog => TOOLCHAIN_CATALOG_SCHEMA_JSON,
			Self::BuildAudit => BUILD_AUDIT_SCHEMA_JSON,
		}
	}

	/// Short one-line description shown by `pina verify schema --list`.
	#[must_use]
	pub const fn description(self) -> &'static str {
		match self {
			Self::Verdict => "Multidimensional Trust Verdict (`pina verify program --json`)",
			Self::BuildRecord => "Verified build provenance receipt (in-toto v1 Statement)",
			Self::ToolchainCatalog => "Pinned Agave / cargo-build-sbf / platform-tools catalog",
			Self::BuildAudit => {
				"Zero-execution build-time attack surface audit (`pina verify audit-build --json`)"
			}
		}
	}
}

impl fmt::Display for VerifySchemaKind {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(self.as_str())
	}
}

impl FromStr for VerifySchemaKind {
	type Err = VerifySchemaError;

	fn from_str(value: &str) -> Result<Self, Self::Err> {
		match value {
			"verdict" => Ok(Self::Verdict),
			"build-record" => Ok(Self::BuildRecord),
			"toolchain-catalog" => Ok(Self::ToolchainCatalog),
			"build-audit" => Ok(Self::BuildAudit),
			_ => {
				Err(VerifySchemaError::UnknownDocument {
					document: value.to_owned(),
				})
			}
		}
	}
}

/// Outcome of validating an observed `schemaVersion` against this CLI's
/// supported `SemVer` contract.
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SchemaCompatibility {
	/// Exact major.minor match with this build's schema.
	Exact(Version),
	/// Same major version, written by an older minor release (optional newer
	/// fields may be absent and default cleanly).
	OlderMinor { observed: Version, current: Version },
	/// Same major version, written by a newer additive minor release (unknown
	/// fields are tolerated, and callers may surface an informational notice).
	NewerMinor { observed: Version, current: Version },
}

/// Errors produced when resolving or validating verification schema versions.
#[non_exhaustive]
#[derive(Debug, Eq, PartialEq, thiserror::Error)]
pub enum VerifySchemaError {
	#[error(
		"unknown verification schema `{document}`; expected `verdict`, `build-record`, \
		 `toolchain-catalog`, or `build-audit`"
	)]
	UnknownDocument { document: String },

	#[error(
		"invalid schema version `{raw}`; expected strict `MAJOR.MINOR.PATCH` without pre-release \
		 or build metadata"
	)]
	InvalidVersion { raw: String },

	#[error(
		"unsupported `{kind}` schema major version {observed} (this Pina build supports major \
		 version {supported_major}.x only; refusing to parse fail-closed)"
	)]
	UnsupportedMajor {
		kind: VerifySchemaKind,
		observed: Version,
		supported_major: u64,
	},

	#[error(
		"`{kind}` schema version {requested} cannot be printed by this build, which ships \
		 {current}"
	)]
	VersionNotShipped {
		kind: VerifySchemaKind,
		requested: Version,
		current: Version,
	},

	#[error("missing string `schemaVersion` field in `{kind}` document")]
	MissingSchemaVersion { kind: VerifySchemaKind },

	#[error("`$schema` URI `{observed}` does not match expected `{kind}` schema `{expected}`")]
	MismatchedSchemaUri {
		kind: VerifySchemaKind,
		observed: String,
		expected: &'static str,
	},
}

/// Parse a strict `MAJOR.MINOR.PATCH` `SemVer` version (rejecting pre-release
/// and build metadata so security verdicts never carry ambiguous versions).
///
/// # Errors
///
/// Returns [`VerifySchemaError::InvalidVersion`] if `raw` is not a strict
/// three-component `SemVer` string.
pub fn parse_strict_semver(raw: &str) -> Result<Version, VerifySchemaError> {
	let parsed = Version::parse(raw).map_err(|_| {
		VerifySchemaError::InvalidVersion {
			raw: raw.to_owned(),
		}
	})?;

	if !parsed.pre.is_empty() || !parsed.build.is_empty() {
		return Err(VerifySchemaError::InvalidVersion {
			raw: raw.to_owned(),
		});
	}

	Ok(parsed)
}

/// Evaluate `SemVer` compatibility of an observed `schemaVersion` for `kind`.
///
/// Enforces fail-closed major version matching and additive minor compatibility.
///
/// # Errors
///
/// Returns [`VerifySchemaError::InvalidVersion`] for malformed version strings
/// or [`VerifySchemaError::UnsupportedMajor`] when the major version differs.
pub fn check_schema_compatibility(
	kind: VerifySchemaKind,
	observed_raw: &str,
) -> Result<SchemaCompatibility, VerifySchemaError> {
	let observed = parse_strict_semver(observed_raw)?;
	compare_schema_versions(kind, observed, kind.current_semver())
}

pub(crate) fn compare_schema_versions(
	kind: VerifySchemaKind,
	observed: Version,
	current: Version,
) -> Result<SchemaCompatibility, VerifySchemaError> {
	if observed.major != current.major {
		return Err(VerifySchemaError::UnsupportedMajor {
			kind,
			observed,
			supported_major: current.major,
		});
	}

	match observed.minor.cmp(&current.minor) {
		std::cmp::Ordering::Less => Ok(SchemaCompatibility::OlderMinor { observed, current }),
		std::cmp::Ordering::Equal => Ok(SchemaCompatibility::Exact(observed)),
		std::cmp::Ordering::Greater => Ok(SchemaCompatibility::NewerMinor { observed, current }),
	}
}

/// Validate the `$schema` and `schemaVersion` header fields of a JSON document
/// before deserializing it.
///
/// # Errors
///
/// Returns [`VerifySchemaError`] when `schemaVersion` is absent/invalid/unsupported
/// or when `$schema` is present and names a different schema URI.
pub fn validate_json_schema_header(
	kind: VerifySchemaKind,
	document: &serde_json::Value,
) -> Result<SchemaCompatibility, VerifySchemaError> {
	if let Some(uri) = document.get("$schema").and_then(serde_json::Value::as_str)
		&& uri != kind.schema_uri()
	{
		return Err(VerifySchemaError::MismatchedSchemaUri {
			kind,
			observed: uri.to_owned(),
			expected: kind.schema_uri(),
		});
	}

	let raw_version = document
		.get("schemaVersion")
		.and_then(serde_json::Value::as_str)
		.ok_or(VerifySchemaError::MissingSchemaVersion { kind })?;

	check_schema_compatibility(kind, raw_version)
}

/// Render the embedded JSON Schema for `document`, optionally verifying that
/// `requested_version` matches the exact version shipped by this build.
///
/// # Errors
///
/// Returns [`VerifySchemaError`] for unknown document names, invalid versions,
/// unsupported major versions, or unshipped minor/patch versions.
pub fn render_verify_schema(
	document: &str,
	requested_version: Option<&str>,
) -> Result<&'static str, VerifySchemaError> {
	let kind = VerifySchemaKind::from_str(document)?;

	if let Some(version_str) = requested_version {
		let requested = parse_strict_semver(version_str)?;
		let current = kind.current_semver();

		if requested.major != current.major {
			return Err(VerifySchemaError::UnsupportedMajor {
				kind,
				observed: requested,
				supported_major: current.major,
			});
		}

		if requested != current {
			return Err(VerifySchemaError::VersionNotShipped {
				kind,
				requested,
				current,
			});
		}
	}

	Ok(kind.schema_json())
}

/// Render a human-readable catalog of every verification schema shipped in this
/// build and its `SemVer` evolution policy.
#[must_use]
pub fn render_schema_list() -> String {
	use std::fmt::Write as _;

	let mut out = String::from("Verification JSON Schemas (Draft 2020-12):\n");

	for &kind in VerifySchemaKind::ALL {
		let _ = writeln!(
			out,
			"  {:<18} v{:<7} {}",
			kind.as_str(),
			kind.current_version(),
			kind.description()
		);
		let _ = writeln!(out, "                     {}", kind.schema_uri());
	}

	out.push_str(
		"\nSchema compatibility policy:\n  Major bumps are breaking (consumers fail closed on \
		 unknown major versions).\n  Minor bumps are strictly additive (unknown fields are safely \
		 ignored).\n  Run `pina verify schema <DOCUMENT>` to print a schema to stdout.\n",
	);
	out
}

// ---------------------------------------------------------------------------
// Versioned Multidimensional Trust Verdict v1 data model
// ---------------------------------------------------------------------------

/// Top-level Multidimensional Trust Verdict (`verdict.v1.schema.json`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustVerdict {
	/// Permanent JSON Schema URI for this verdict major version.
	#[serde(rename = "$schema")]
	pub schema: String,
	/// Strict `SemVer` version (`1.0.0`).
	pub schema_version: String,
	/// Overall aggregate verification outcome.
	pub overall: VerdictOverall,
	/// Verification mode executed (`auto`, `rebuild`, `attestation`, `inspect`).
	pub mode: VerdictMode,
	/// Credential-free cluster label (`mainnet`, `devnet`, `testnet`, `localnet`, or origin).
	pub cluster: String,
	/// On-chain target metadata.
	pub target: VerdictTarget,
	/// Six orthogonal security dimensions evaluated independently.
	pub dimensions: VerdictDimensions,
	/// Pina-independent reproduction instructions for third-party auditors and agents.
	pub independent_reproduction: IndependentReproduction,
	/// Actionable diagnostic messages and warnings.
	pub diagnostics: Vec<String>,
}

impl TrustVerdict {
	/// Render this trust verdict as pretty-printed JSON.
	#[inline(never)]
	pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
		serde_json::to_string_pretty(self)
	}
}

/// Aggregate verdict outcome across all six dimensions.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerdictOverall {
	Verified,
	PartiallyVerified,
	Unverified,
	Mismatch,
	Error,
}

/// Verification execution mode recorded in a [`TrustVerdict`].
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerdictMode {
	Auto,
	Rebuild,
	Attestation,
	Inspect,
}

/// On-chain account target summary inside a [`TrustVerdict`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerdictTarget {
	pub address: String,
	pub is_buffer: bool,
	pub loader: String,
	pub programdata_address: Option<String>,
	pub deployed_slot: Option<u64>,
}

/// The six independent trust dimensions reported in a [`TrustVerdict`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerdictDimensions {
	pub bytecode: BytecodeDimension,
	pub authority: AuthorityDimension,
	pub provenance: ProvenanceDimension,
	pub toolchain: ToolchainDimension,
	pub build_surface: BuildSurfaceDimension,
	pub reproducibility: ReproducibilityDimension,
}

/// Dimension 1: On-chain vs rebuilt / attested bytecode digest comparison.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BytecodeDimension {
	pub status: BytecodeStatus,
	pub on_chain_sha256: String,
	pub rebuilt_sha256: Option<String>,
	pub attested_sha256: Option<String>,
	pub size_bytes: usize,
	pub trimmed_size_bytes: usize,
	pub sbpf_version: u32,
}

/// Bytecode comparison outcome.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BytecodeStatus {
	Match,
	Mismatch,
	Unverified,
}

/// Dimension 2: Upgrade authority and mutability posture.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthorityDimension {
	pub status: AuthorityStatus,
	pub mutable: bool,
	pub upgrade_authority: Option<String>,
}

/// Program upgradeability posture.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthorityStatus {
	Immutable,
	Upgradeable,
	Retracted,
}

/// Dimension 3: On-chain or external source provenance and third-party witnesses.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvenanceDimension {
	pub status: ProvenanceStatus,
	pub source: ProvenanceSource,
	pub pda_address: Option<String>,
	pub uploader: Option<String>,
	pub repository: Option<String>,
	pub revision: Option<String>,
	pub source_tree_sha256: Option<String>,
	pub cargo_lock_sha256: Option<String>,
	pub witness_count: usize,
	pub witnesses: Vec<WitnessEntry>,
}

/// Provenance verification level.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProvenanceStatus {
	CanonicalOnchain,
	WitnessOnchain,
	CompatOtterVerify,
	ExternalBundle,
	None,
}

/// Concrete origin of the verification provenance record.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProvenanceSource {
	PmpCanonical,
	PmpWitness,
	OtterVerify,
	AttestationBundle,
	None,
}

/// One independent non-canonical witness attestation discovered on-chain.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WitnessEntry {
	pub authority: String,
	pub pda_address: String,
	pub executable_sha256: String,
	pub matches_on_chain: bool,
}

/// Dimension 4: Decoupled SBF compiler, driver, and `platform-tools` pin status.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolchainDimension {
	pub status: ToolchainStatus,
	pub driver: String,
	pub driver_version: Option<String>,
	pub agave_version: Option<String>,
	pub platform_tools_version: Option<String>,
	pub platform_tools_sha256: Option<String>,
	pub sbpf_arch: Option<String>,
	pub rust_version: Option<String>,
	pub builder_image: Option<String>,
}

/// Toolchain trust classification.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolchainStatus {
	CatalogPinned,
	CustomDigest,
	Unverified,
}

/// Dimension 5: Static build-time attack surface summary.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildSurfaceDimension {
	pub status: BuildSurfaceStatus,
	pub build_script_count: usize,
	pub proc_macro_count: usize,
	pub non_registry_dependency_count: usize,
	pub patch_count: usize,
	pub summary: Option<String>,
}

/// Static build-time risk classification.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildSurfaceStatus {
	Clean,
	ReviewRecommended,
	ElevatedRisk,
	Unavailable,
}

/// Dimension 6: Hermetic container rebuild evidence.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReproducibilityDimension {
	pub status: ReproducibilityStatus,
	pub hermetic_network_isolated: bool,
	pub container_runtime: Option<String>,
	pub rebuild_duration_ms: Option<u64>,
}

/// Reproducibility classification.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReproducibilityStatus {
	RebuiltBitExact,
	AttestedOnly,
	NotRebuilt,
	Mismatch,
}

/// Standalone commands allowing any independent agent or auditor to verify the
/// program without installing or trusting Pina.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndependentReproduction {
	pub requires_pina: bool,
	pub steps: Vec<String>,
	pub docker_command: Option<String>,
	pub verify_hash_command: Option<String>,
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn embedded_schemas_are_valid_draft_2020_12_json_with_matching_metadata() {
		for &kind in VerifySchemaKind::ALL {
			let raw = kind.schema_json();
			assert!(raw.ends_with('\n'), "{kind} schema must end with newline");
			let parsed: serde_json::Value = serde_json::from_str(raw).unwrap();
			assert_eq!(
				parsed["$schema"],
				"https://json-schema.org/draft/2020-12/schema"
			);
			assert_eq!(parsed["$id"], kind.schema_uri());
			assert_eq!(parsed["properties"]["$schema"]["const"], kind.schema_uri());
			assert_eq!(kind.current_semver().to_string(), kind.current_version());
			assert_eq!(kind.current_semver().major, kind.supported_major());
			assert_eq!(VerifySchemaKind::from_str(kind.as_str()).unwrap(), kind);
			assert_eq!(kind.to_string(), kind.as_str());
			let expected_desc = match kind {
				VerifySchemaKind::Verdict => "Multidimensional Trust Verdict",
				VerifySchemaKind::BuildRecord => "in-toto v1 Statement",
				VerifySchemaKind::ToolchainCatalog => "platform-tools catalog",
				VerifySchemaKind::BuildAudit => "build-time attack surface",
			};
			assert!(kind.description().contains(expected_desc));
			assert_eq!(
				render_verify_schema(kind.as_str(), None).unwrap(),
				kind.schema_json()
			);
			assert_eq!(
				render_verify_schema(kind.as_str(), Some(kind.current_version())).unwrap(),
				kind.schema_json()
			);
		}
	}

	#[test]
	fn semver_compatibility_is_fail_closed_on_major_and_additive_on_minor() {
		assert_eq!(
			check_schema_compatibility(VerifySchemaKind::Verdict, "1.0.0").unwrap(),
			SchemaCompatibility::Exact(Version::new(1, 0, 0))
		);
		assert_eq!(
			check_schema_compatibility(VerifySchemaKind::Verdict, "1.0.4").unwrap(),
			SchemaCompatibility::Exact(Version::new(1, 0, 4))
		);
		assert_eq!(
			check_schema_compatibility(VerifySchemaKind::Verdict, "1.2.0").unwrap(),
			SchemaCompatibility::NewerMinor {
				observed: Version::new(1, 2, 0),
				current: Version::new(1, 0, 0),
			}
		);
		assert_eq!(
			compare_schema_versions(
				VerifySchemaKind::Verdict,
				Version::new(1, 0, 0),
				Version::new(1, 2, 0),
			)
			.unwrap(),
			SchemaCompatibility::OlderMinor {
				observed: Version::new(1, 0, 0),
				current: Version::new(1, 2, 0),
			}
		);
		assert_eq!(
			check_schema_compatibility(VerifySchemaKind::BuildRecord, "2.0.0").unwrap(),
			SchemaCompatibility::Exact(Version::new(2, 0, 0))
		);
		assert!(matches!(
			check_schema_compatibility(VerifySchemaKind::Verdict, "2.0.0"),
			Err(VerifySchemaError::UnsupportedMajor {
				kind: VerifySchemaKind::Verdict,
				supported_major: 1,
				..
			})
		));
		assert!(matches!(
			check_schema_compatibility(VerifySchemaKind::BuildRecord, "1.0.0"),
			Err(VerifySchemaError::UnsupportedMajor {
				kind: VerifySchemaKind::BuildRecord,
				supported_major: 2,
				..
			})
		));
		for invalid in [
			"1.0",
			"v1.0.0",
			"1.0.0-alpha.1",
			"1.0.0+build",
			"not-semver",
		] {
			assert!(matches!(
				parse_strict_semver(invalid),
				Err(VerifySchemaError::InvalidVersion { .. })
			));
		}
	}

	#[test]
	fn older_minor_compatibility_and_schema_rendering_errors_are_checked() {
		// Validate `validate_json_schema_header` happy & error paths.
		let valid = serde_json::json!({
			"$schema": VERDICT_SCHEMA_URI,
			"schemaVersion": "1.0.0",
		});
		assert_eq!(
			validate_json_schema_header(VerifySchemaKind::Verdict, &valid).unwrap(),
			SchemaCompatibility::Exact(Version::new(1, 0, 0))
		);

		let without_uri = serde_json::json!({
			"schemaVersion": "1.0.0",
		});
		assert_eq!(
			validate_json_schema_header(VerifySchemaKind::Verdict, &without_uri).unwrap(),
			SchemaCompatibility::Exact(Version::new(1, 0, 0))
		);

		let additive = serde_json::json!({
			"$schema": VERDICT_SCHEMA_URI,
			"schemaVersion": "1.3.0",
			"futureOptionalField": true,
		});
		assert!(matches!(
			validate_json_schema_header(VerifySchemaKind::Verdict, &additive).unwrap(),
			SchemaCompatibility::NewerMinor { .. }
		));

		let wrong_uri = serde_json::json!({
			"$schema": BUILD_AUDIT_SCHEMA_URI,
			"schemaVersion": "1.0.0",
		});
		assert!(matches!(
			validate_json_schema_header(VerifySchemaKind::Verdict, &wrong_uri),
			Err(VerifySchemaError::MismatchedSchemaUri { .. })
		));

		let missing_version = serde_json::json!({ "$schema": VERDICT_SCHEMA_URI });
		assert!(matches!(
			validate_json_schema_header(VerifySchemaKind::Verdict, &missing_version),
			Err(VerifySchemaError::MissingSchemaVersion { .. })
		));

		let non_string_version = serde_json::json!({ "schemaVersion": 1 });
		assert!(matches!(
			validate_json_schema_header(VerifySchemaKind::Verdict, &non_string_version),
			Err(VerifySchemaError::MissingSchemaVersion { .. })
		));

		assert!(matches!(
			render_verify_schema("nonexistent", None),
			Err(VerifySchemaError::UnknownDocument { .. })
		));
		assert!(matches!(
			render_verify_schema("verdict", Some("2.0.0")),
			Err(VerifySchemaError::UnsupportedMajor { .. })
		));
		assert!(matches!(
			render_verify_schema("verdict", Some("1.1.0")),
			Err(VerifySchemaError::VersionNotShipped { .. })
		));
		assert!(matches!(
			render_verify_schema("verdict", Some("1.0.1")),
			Err(VerifySchemaError::VersionNotShipped { .. })
		));
		assert!(matches!(
			render_verify_schema("verdict", Some("bad")),
			Err(VerifySchemaError::InvalidVersion { .. })
		));

		let list = render_schema_list();
		assert!(list.contains("verdict"));
		assert!(list.contains("build-record"));
		assert!(list.contains("toolchain-catalog"));
		assert!(list.contains("build-audit"));
		assert!(list.contains("v1.0.0"));
		assert!(list.contains("v2.0.0"));
		assert!(list.contains(VERDICT_SCHEMA_URI));
		assert!(list.contains(BUILD_RECORD_SCHEMA_URI));
		assert!(list.contains(TOOLCHAIN_CATALOG_SCHEMA_URI));
		assert!(list.contains(BUILD_AUDIT_SCHEMA_URI));
		assert!(list.contains("Major bumps are breaking"));
	}

	#[test]
	fn trust_verdict_serializes_with_all_v1_schema_required_fields() {
		let verdict = TrustVerdict {
			schema: VERDICT_SCHEMA_URI.to_owned(),
			schema_version: VERDICT_SCHEMA_VERSION.to_owned(),
			overall: VerdictOverall::Verified,
			mode: VerdictMode::Rebuild,
			cluster: "mainnet".to_owned(),
			target: VerdictTarget {
				address: "11111111111111111111111111111111".to_owned(),
				is_buffer: false,
				loader: "bpf_loader_upgradeable".to_owned(),
				programdata_address: Some("SysvarRent111111111111111111111111111111111".to_owned()),
				deployed_slot: Some(123_456),
			},
			dimensions: VerdictDimensions {
				bytecode: BytecodeDimension {
					status: BytecodeStatus::Match,
					on_chain_sha256: "a".repeat(64),
					rebuilt_sha256: Some("a".repeat(64)),
					attested_sha256: Some("a".repeat(64)),
					size_bytes: 1024,
					trimmed_size_bytes: 900,
					sbpf_version: 3,
				},
				authority: AuthorityDimension {
					status: AuthorityStatus::Immutable,
					mutable: false,
					upgrade_authority: None,
				},
				provenance: ProvenanceDimension {
					status: ProvenanceStatus::CanonicalOnchain,
					source: ProvenanceSource::PmpCanonical,
					pda_address: Some("SysvarC1ock11111111111111111111111111111111".to_owned()),
					uploader: Some("SysvarS1otHashes111111111111111111111111111".to_owned()),
					repository: Some("https://github.com/pina-rs/pina".to_owned()),
					revision: Some("0123456789abcdef0123456789abcdef01234567".to_owned()),
					source_tree_sha256: Some("b".repeat(64)),
					cargo_lock_sha256: Some("c".repeat(64)),
					witness_count: 1,
					witnesses: vec![WitnessEntry {
						authority: "SysvarS1otHashes111111111111111111111111111".to_owned(),
						pda_address: "SysvarC1ock11111111111111111111111111111111".to_owned(),
						executable_sha256: "a".repeat(64),
						matches_on_chain: true,
					}],
				},
				toolchain: ToolchainDimension {
					status: ToolchainStatus::CatalogPinned,
					driver: "cargo-build-sbf".to_owned(),
					driver_version: Some("4.6.0".to_owned()),
					agave_version: Some("4.4.2".to_owned()),
					platform_tools_version: Some("v1.58".to_owned()),
					platform_tools_sha256: Some("d".repeat(64)),
					sbpf_arch: Some("v3".to_owned()),
					rust_version: Some("1.95.0".to_owned()),
					builder_image: Some("ghcr.io/pina-rs/sbf-builder:v1.58".to_owned()),
				},
				build_surface: BuildSurfaceDimension {
					status: BuildSurfaceStatus::Clean,
					build_script_count: 0,
					proc_macro_count: 1,
					non_registry_dependency_count: 0,
					patch_count: 0,
					summary: Some("clean".to_owned()),
				},
				reproducibility: ReproducibilityDimension {
					status: ReproducibilityStatus::RebuiltBitExact,
					hermetic_network_isolated: true,
					container_runtime: Some("docker".to_owned()),
					rebuild_duration_ms: Some(12_345),
				},
			},
			independent_reproduction: IndependentReproduction {
				requires_pina: false,
				steps: vec!["git clone ...".to_owned()],
				docker_command: Some("docker run ...".to_owned()),
				verify_hash_command: Some("sha256sum ...".to_owned()),
			},
			diagnostics: Vec::new(),
		};

		let json_value = serde_json::to_value(&verdict).unwrap();
		let pretty = verdict.to_json_pretty().unwrap();
		assert_eq!(
			serde_json::from_str::<serde_json::Value>(&pretty).unwrap(),
			json_value
		);
		assert_eq!(
			validate_json_schema_header(VerifySchemaKind::Verdict, &json_value).unwrap(),
			SchemaCompatibility::Exact(Version::new(1, 0, 0))
		);

		let schema: serde_json::Value = serde_json::from_str(VERDICT_SCHEMA_JSON).unwrap();
		for required_key in schema["required"].as_array().unwrap() {
			let key = required_key.as_str().unwrap();
			assert!(json_value.get(key).is_some(), "missing required key {key}");
		}

		let round_tripped: TrustVerdict = serde_json::from_value(json_value).unwrap();
		assert_eq!(round_tripped, verdict);
	}
}
