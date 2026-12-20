//! <!-- {=cratePinaAbiOverview|trim|linePrefix:"//! ":true} -->
//! `pina_abi` owns the versioned ABI document contract for Pina migrations: the checked-in `migrations/manifest.json` (including `definedTypes`), the append-only `migrations/publications.json` ledger (with deduplicated `frozen` pins, `environment`, and `bufferAddress` tracking), wire-type schema comparison, compile-time automatic transition planning, layout/offset inspection (`pina abi layout`), and deterministic Draft 2020-12 JSON Schema generation.<!-- {/cratePinaAbiOverview} -->
//!
//! The CLI and procedural macros share these types and canonicalization
//! routines so migration checks never depend on two subtly different
//! interpretations of the same Rust schema. This crate is host-only and is
//! never linked into Solana programs.
//!
//! # Versioning
//!
//! The ABI document carries an `abiVersion` that belongs to Pina itself and is
//! independent of every user contract's on-chain migration version. The value is
//! the `major.minor` committed in `ABI_VERSION`, pinned to this crate's own
//! release line: it advances with a breaking release of this crate and with
//! nothing else, so the document version moves if and only if the document
//! contract moved. See `docs/src/migrations/abi-versioning.md`.
//!
//! The ABI version also fixes the wire format every recorded schema is derived
//! under. Every version this crate reads implies [`SCHEMA_CODEC`], so no schema
//! stores it; a `PinaPod` release that changes wire bytes is a breaking release
//! of this crate, never a per-schema tag.

#![allow(missing_docs)]
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::PathBuf;

use quote::ToTokens as _;
use semver::Version;
use serde::Deserialize;
use serde::Deserializer;
use serde::Serialize;
use serde::Serializer;
use serde::ser::SerializeSeq as _;
use sha2::Digest as _;
use sha2::Sha256;

mod consts;
mod plan;
mod types;

pub use consts::SchemaConsts;
pub use consts::file_module_prefix;
pub use plan::AutomaticMovePlan;
pub use plan::CollapsedAutomaticPlan;
pub use plan::MoveOp;
pub use plan::collapse_automatic_chain;
pub use plan::plan_automatic_transition;
pub use types::DefinedTypeSchema;
pub use types::EnumRepr;
pub use types::EnumVariantSchema;
pub use types::FixedPointKind;
pub use types::WireType;
pub use types::defined_type_key;

/// Relative path of the checked-in migration database.
pub const MANIFEST_PATH: &str = "migrations/manifest.json";

/// Relative path of the append-only publication receipts.
pub const PUBLICATIONS_PATH: &str = "migrations/publications.json";

/// Largest caller-owned migration workspace generated on the SBF stack.
///
/// Matches `pina::MAX_MIGRATION_WORKSPACE`. Manual transitions whose source
/// layout fits within this budget receive typed zero-copy views over a
/// stack-copied source snapshot; larger accounts fall back to raw slice
/// rewrites so they never exceed the 4 KiB SBF stack frame.
pub const MAX_MIGRATION_WORKSPACE: usize = 1024;

/// The ABI document version this build writes and understands.
///
/// The value is a committed one-line file rather than a compile-time derivation
/// of `CARGO_PKG_VERSION`, so it can lead the crate during the window between a
/// shape-changing merge and the release bump that catches the crate up.
pub const ABI_VERSION: &str = include_str!("../ABI_VERSION").trim_ascii_end();

/// The JSON key carrying [`ABI_VERSION`] in both documents.
pub const ABI_VERSION_KEY: &str = "abiVersion";

/// The oldest ABI document version this build can still read.
///
/// Versions at or above this one are normalized through [`ABI_STEPS`]; nothing
/// below it has ever shipped.
pub const ABI_OLDEST_SUPPORTED: &str = "0.22";

/// Wire format every schema in a supported ABI document is derived under.
///
/// `PinaPod` 0.2 fixed and compact semantics, which every later `PinaPod`
/// release has preserved byte for byte. It is implied by the document's
/// `abiVersion` rather than stored per schema, and it stays in the schema hash
/// preimage so every published pin keeps its value. A `PinaPod` release that
/// changes wire bytes changes this constant through a breaking release of this
/// crate, and the converter for that release records the old format on every
/// historical schema it carries forward.
pub const SCHEMA_CODEC: &str = "pinaPodV2";

/// Parse a document version into a comparable semver value.
///
/// A `major.minor` document version is padded to `major.minor.0` so the
/// committed spelling stays two components while comparisons use the full
/// semver ordering.
pub fn parse_abi_version(value: &str) -> Result<Version, String> {
	let value = value.trim();
	// `semver` requires all three components, so pad the document's
	// `major.minor` spelling rather than rejecting the value the tool writes.
	let padded = match value.split('.').count() {
		2 => format!("{value}.0"),
		_ => value.to_owned(),
	};
	Version::parse(&padded).map_err(|error| format!("invalid ABI version `{value}`: {error}"))
}

/// Parse a document version, rejecting a patch component.
///
/// Document versions are `major.minor` only; a patch component would imply a
/// precision the release rule does not have.
pub fn parse_document_version(value: &str) -> Result<Version, String> {
	let version = parse_abi_version(value)?;
	if version.patch != 0 {
		return Err(format!(
			"ABI version `{value}` must be `major.minor`; a patch component is not meaningful"
		));
	}
	Ok(version)
}

/// The current document version, parsed.
pub fn current_abi_version() -> Version {
	parse_document_version(ABI_VERSION)
		.unwrap_or_else(|error| panic!("committed ABI_VERSION is invalid: {error}"))
}

/// Stable relative path for one adjacent Rust transition.
#[must_use]
pub fn transition_path(identity: &ContractIdentity, from: u32, to: u32) -> PathBuf {
	let contract = identity.key().replace(':', "_");
	PathBuf::from("migrations")
		.join("transitions")
		.join(contract)
		.join(format!("v{from}_to_v{to}.rs"))
}

/// SHA-256 encoded as lowercase hexadecimal.
#[must_use]
pub fn sha256_bytes(bytes: impl AsRef<[u8]>) -> String {
	hex(&Sha256::digest(bytes.as_ref()))
}

/// SHA-256 encoded as lowercase hexadecimal after normalizing CRLF line endings
/// to LF, matching Rust's source normalization across platforms.
#[must_use]
pub fn sha256_normalized_source(bytes: impl AsRef<[u8]>) -> String {
	let bytes = bytes.as_ref();
	let mut canonical = Vec::with_capacity(bytes.len());
	let mut iter = bytes.iter().copied().peekable();
	while let Some(byte) = iter.next() {
		if byte == b'\r' && iter.peek() == Some(&b'\n') {
			continue;
		}
		canonical.push(byte);
	}
	sha256_bytes(canonical)
}

/// Program-wide integer encoding for every migration version envelope.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum MigrationVersionType {
	/// One byte, supporting versions 0 through 255.
	#[default]
	U8,
	/// Two bytes, supporting versions 0 through 65,535.
	U16,
	/// Four bytes, supporting every `u32` version.
	U32,
}

impl MigrationVersionType {
	/// Stable configuration spelling.
	#[must_use]
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::U8 => "u8",
			Self::U16 => "u16",
			Self::U32 => "u32",
		}
	}

	/// Number of bytes in the on-chain envelope.
	#[must_use]
	pub const fn bytes(self) -> usize {
		match self {
			Self::U8 => 1,
			Self::U16 => 2,
			Self::U32 => 4,
		}
	}

	/// Largest version representable by this encoding.
	#[must_use]
	pub const fn max_version(self) -> u32 {
		match self {
			Self::U8 => u8::MAX as u32,
			Self::U16 => u16::MAX as u32,
			Self::U32 => u32::MAX,
		}
	}
}

impl std::fmt::Display for MigrationVersionType {
	fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		formatter.write_str(self.as_str())
	}
}

impl std::str::FromStr for MigrationVersionType {
	type Err = String;

	/// Parse the spelling the manifest records: `u8`, `u16`, or `u32`.
	fn from_str(value: &str) -> Result<Self, Self::Err> {
		[Self::U8, Self::U16, Self::U32]
			.into_iter()
			.find(|version_type| version_type.as_str() == value)
			.ok_or_else(|| {
				format!(
					"unsupported migration version type `{value}`; expected `u8`, `u16`, or \
					 `u32`"
				)
			})
	}
}

/// Kind of versioned data contract.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum ContractKind {
	/// Program-owned persisted account data.
	Account,
	/// Data bytes sent to one stable instruction process.
	Instruction,
	/// Immutable data emitted into transaction logs.
	Event,
}

impl ContractKind {
	/// Every kind in stable configuration order.
	pub const ALL: [Self; 3] = [Self::Account, Self::Instruction, Self::Event];

	/// Stable auto-policy spelling for this kind.
	///
	/// The configuration spelling is plural because one entry selects a whole
	/// contract kind, while the manifest keeps the singular [`Self::as_str`]
	/// identity spelling.
	#[must_use]
	pub const fn config_name(self) -> &'static str {
		match self {
			Self::Account => "accounts",
			Self::Instruction => "instructions",
			Self::Event => "events",
		}
	}

	/// Resolve one auto-policy entry.
	#[must_use]
	pub fn from_config_name(name: &str) -> Option<Self> {
		match name {
			"accounts" => Some(Self::Account),
			"instructions" => Some(Self::Instruction),
			"events" => Some(Self::Event),
			_ => None,
		}
	}

	/// Stable manifest spelling.
	#[must_use]
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::Account => "account",
			Self::Instruction => "instruction",
			Self::Event => "event",
		}
	}

	/// Resolve the singular manifest spelling produced by [`Self::as_str`].
	#[must_use]
	pub fn from_name(name: &str) -> Option<Self> {
		Self::ALL.into_iter().find(|kind| kind.as_str() == name)
	}
}

/// Valid auto-policy kind names, rendered for error messages.
pub const AUTO_KIND_NAMES: &str = "`accounts`, `events`, or `instructions`";

/// Program-wide opt-in policy that records whole contract kinds.
///
/// Accounts and events covered by the policy carry the version envelope.
/// Instructions covered by the policy are recorded without one: their single
/// snapshot gates wire-breaking changes, and an instruction carries the
/// envelope only when its declaration opts in with the `migrations` token.
///
/// The policy lives only in the migration manifest, the one source procedural
/// macros and the CLI consult; `pina migrations create --auto` changes it. It
/// serializes as a sorted array of the plural kind names that flag accepts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MigrationAuto {
	kinds: BTreeSet<ContractKind>,
}

impl MigrationAuto {
	/// An empty policy that leaves opting in to each declaration.
	#[must_use]
	pub fn none() -> Self {
		Self::default()
	}

	/// A policy that records accounts, instructions, and events.
	#[must_use]
	pub fn all() -> Self {
		Self {
			kinds: ContractKind::ALL.into_iter().collect(),
		}
	}

	/// Whether the policy records no kind.
	#[must_use]
	pub fn is_empty(&self) -> bool {
		self.kinds.is_empty()
	}

	/// Whether the policy records `kind`.
	#[must_use]
	pub fn contains(&self, kind: ContractKind) -> bool {
		self.kinds.contains(&kind)
	}

	/// Add `kind` to the policy, returning whether it was newly inserted.
	pub fn insert(&mut self, kind: ContractKind) -> bool {
		self.kinds.insert(kind)
	}

	/// Add `kind` to the policy without reporting duplicates.
	pub fn add(&mut self, kind: ContractKind) {
		self.kinds.insert(kind);
	}

	/// Every kind in the policy, in stable order.
	pub fn iter(&self) -> impl Iterator<Item = ContractKind> + '_ {
		self.kinds.iter().copied()
	}

	/// Kinds that this policy drops relative to `previous`.
	pub fn removed_since(&self, previous: &Self) -> Vec<ContractKind> {
		previous.kinds.difference(&self.kinds).copied().collect()
	}
}

impl std::fmt::Display for MigrationAuto {
	fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		let mut names = self.kinds.iter().map(|kind| kind.config_name());
		match names.next() {
			Some(first) => formatter.write_str(first)?,
			None => return formatter.write_str("none"),
		}
		for name in names {
			write!(formatter, ", {name}")?;
		}
		Ok(())
	}
}

impl std::str::FromStr for MigrationAuto {
	type Err = String;

	/// Parse a policy the way `pina migrations create --auto` spells it.
	///
	/// `true` (or `all`) selects every kind and `false` (or `none`) clears the
	/// policy. Anything else is a comma-separated list of kind names, so the
	/// [`Display`](std::fmt::Display) form reads back to the same policy.
	fn from_str(value: &str) -> Result<Self, Self::Err> {
		match value.trim() {
			"true" | "all" => return Ok(Self::all()),
			"false" | "none" => return Ok(Self::none()),
			_ => {}
		}
		let mut auto = Self::none();
		for name in value.split(',').map(str::trim) {
			let kind = ContractKind::from_config_name(name).ok_or_else(|| {
				format!(
					"unknown migration kind `{name}` in the auto policy; expected `true`, \
					 `false`, or a comma-separated list of {AUTO_KIND_NAMES}"
				)
			})?;
			if !auto.insert(kind) {
				return Err(format!(
					"duplicate migration kind `{name}` in the auto policy"
				));
			}
		}
		Ok(auto)
	}
}

impl Serialize for MigrationAuto {
	fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
	where
		S: Serializer,
	{
		let mut sequence = serializer.serialize_seq(Some(self.kinds.len()))?;
		for kind in &self.kinds {
			sequence.serialize_element(kind.config_name())?;
		}
		sequence.end()
	}
}

impl<'de> Deserialize<'de> for MigrationAuto {
	fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
	where
		D: Deserializer<'de>,
	{
		struct AutoVisitor;

		impl<'de> serde::de::Visitor<'de> for AutoVisitor {
			type Value = MigrationAuto;

			fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
				formatter.write_str("an array of migration kind names")
			}

			fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
			where
				A: serde::de::SeqAccess<'de>,
			{
				let mut auto = MigrationAuto::none();
				while let Some(name) = sequence.next_element::<String>()? {
					let kind = ContractKind::from_config_name(&name).ok_or_else(|| {
						serde::de::Error::custom(format!(
							"unknown migration kind `{name}` in auto policy; expected \
							 {AUTO_KIND_NAMES}"
						))
					})?;
					if !auto.insert(kind) {
						return Err(serde::de::Error::custom(format!(
							"duplicate migration kind `{name}` in auto policy"
						)));
					}
				}
				Ok(auto)
			}
		}

		deserializer.deserialize_seq(AutoVisitor)
	}
}

impl std::fmt::Display for ContractKind {
	fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		formatter.write_str(self.as_str())
	}
}

// `MigrationAuto` has hand-written serde impls, so its schema is hand-written
// too. The name list comes from `ContractKind::config_name`, the same source
// the deserializer resolves through `from_config_name`, so the schema can never
// accept a spelling the reader rejects.
#[cfg(feature = "schema")]
impl schemars::JsonSchema for MigrationAuto {
	fn schema_name() -> std::borrow::Cow<'static, str> {
		"MigrationAuto".into()
	}

	fn schema_id() -> std::borrow::Cow<'static, str> {
		"pina_abi::MigrationAuto".into()
	}

	fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
		let names = ContractKind::ALL
			.iter()
			.map(|kind| kind.config_name())
			.collect::<Vec<_>>();
		let items = serde_json::json!({ "enum": names });
		schemars::json_schema!({
			"type": "array",
			"description": "Contract kinds recorded without a per-item token, in stable order. Accounts and events are enveloped; instructions are recorded without an envelope unless they opt in.",
			"items": items,
			"uniqueItems": true,
		})
	}
}

/// Physical layout family used by a contract.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum LayoutKind {
	/// Fixed-size `PinaPod` layout.
	Fixed,
	/// Compact `PinaPod` account with a variable-length tail.
	Compact,
}

/// Frozen physical representation derived from Pina's closed schema grammar.
///
/// Every size and offset excludes the discriminator and migration-version
/// envelope. Generated program code adds that program-specific header before
/// asserting `PinaPod`'s compiled representation.
///
/// This descriptor is **derived, not stored**: a document records the field
/// schema, and [`DataSchema::physical`] recomputes the descriptor on load.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(
	tag = "kind",
	rename_all = "camelCase",
	rename_all_fields = "camelCase"
)]
pub enum PhysicalLayout {
	/// One exact payload with every field stored inline.
	Fixed {
		size: u64,
		fields: Vec<FixedFieldLayout>,
	},
	/// A fixed payload header followed by active bounded tails.
	Compact {
		header_size: u64,
		maximum_size: u64,
		tail_alignment: u64,
		fields: Vec<CompactFieldLayout>,
	},
}

/// Payload-relative location of one fixed field.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
#[serde(deny_unknown_fields)]
pub struct FixedFieldLayout {
	pub name: String,
	pub offset: u64,
	pub size: u64,
}

/// Payload-relative header location and optional tail metadata for one compact
/// field.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
#[serde(deny_unknown_fields)]
pub struct CompactFieldLayout {
	pub name: String,
	pub header_offset: u64,
	pub header_size: u64,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub tail: Option<CompactTailLayout>,
}

/// Dynamic compact-tail representation in declaration order.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
#[serde(deny_unknown_fields)]
pub struct CompactTailLayout {
	pub index: u32,
	pub kind: CompactTailKind,
	pub optional: bool,
	pub prefix_bytes: u8,
	pub capacity: u64,
	pub element_size: u64,
	pub maximum_bytes: u64,
}

/// Logical payload encoded by one compact tail.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum CompactTailKind {
	String,
	Vector,
}

/// Identity of a wire contract, independent of its Rust name.
///
/// A manifest stores an identity only as its [`Self::key`]: the key is the
/// identity, so a document cannot record one identity and file it under
/// another. [`Self::from_key`] is the only way a document produces one.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ContractIdentity {
	/// Contract namespace.
	pub kind: ContractKind,
	/// Width of the existing discriminator.
	pub discriminator_bytes: u8,
	/// Discriminator encoded little-endian using exactly `discriminator_bytes`.
	pub discriminator_hex: String,
}

impl ContractIdentity {
	/// Parse and validate a `kind:width:hex` history key.
	///
	/// The key is interpolated into transition paths, so every component is
	/// checked against the closed grammar before an identity exists: an unknown
	/// kind, an unsupported width, or non-canonical hex is rejected rather than
	/// normalized.
	pub fn from_key(key: &str) -> Result<Self, String> {
		let mut parts = key.split(':');
		let (Some(kind), Some(width), Some(hex), None) =
			(parts.next(), parts.next(), parts.next(), parts.next())
		else {
			return Err(format!(
				"contract key `{key}` must have the form `kind:width:hex`"
			));
		};
		let kind = ContractKind::from_name(kind)
			.ok_or_else(|| format!("contract key `{key}` names unknown kind `{kind}`"))?;
		// Only the canonical decimal spelling is accepted, so `01` or `+1`
		// cannot alias the width `1` under a second key.
		let discriminator_bytes = width
			.parse::<u8>()
			.ok()
			.filter(|bytes| bytes.to_string() == width)
			.ok_or_else(|| format!("contract key `{key}` has an invalid width `{width}`"))?;
		let identity = Self {
			kind,
			discriminator_bytes,
			discriminator_hex: hex.to_owned(),
		};
		identity.validate()?;
		Ok(identity)
	}

	/// Construct and validate one identity.
	pub fn try_new(
		kind: ContractKind,
		discriminator_bytes: usize,
		discriminator: u64,
	) -> Result<Self, String> {
		if !matches!(discriminator_bytes, 1 | 2 | 4 | 8) {
			return Err(format!(
				"discriminator width must be 1, 2, 4, or 8 bytes, got {discriminator_bytes}"
			));
		}

		let encoded = discriminator.to_le_bytes();
		let bytes = &encoded[..discriminator_bytes];
		if discriminator_bytes < encoded.len()
			&& encoded[discriminator_bytes..].iter().any(|byte| *byte != 0)
		{
			return Err(format!(
				"discriminator {discriminator} does not fit in {discriminator_bytes} bytes"
			));
		}

		Ok(Self {
			kind,
			discriminator_bytes: discriminator_bytes as u8,
			discriminator_hex: hex(bytes),
		})
	}

	/// Stable map key for checked-in history.
	#[must_use]
	pub fn key(&self) -> String {
		format!(
			"{}:{}:{}",
			self.kind, self.discriminator_bytes, self.discriminator_hex
		)
	}

	/// Validate a decoded identity against its own declared width.
	///
	/// The identity is interpolated into history keys and transition paths, so
	/// a decoded document must prove that `discriminator_hex` is canonical
	/// lowercase hexadecimal of exactly `discriminator_bytes` bytes from the
	/// supported width set. Without this check a tampered manifest can alias
	/// one on-chain discriminator under several keys or escape the migrations
	/// directory through the derived transition path.
	pub fn validate(&self) -> Result<(), String> {
		if !matches!(self.discriminator_bytes, 1 | 2 | 4 | 8) {
			return Err(format!(
				"identity `{}` declares unsupported discriminator width {}; expected 1, 2, 4, or 8",
				self.key(),
				self.discriminator_bytes
			));
		}

		let bytes = unhex(&self.discriminator_hex)?;
		if bytes.len() != usize::from(self.discriminator_bytes) {
			return Err(format!(
				"identity `{}` contains {} discriminator bytes, expected {}",
				self.key(),
				bytes.len(),
				self.discriminator_bytes
			));
		}

		if self.discriminator_hex != hex(&bytes) {
			return Err(format!(
				"identity `{}` must encode its discriminator as canonical lowercase hexadecimal",
				self.key()
			));
		}

		Ok(())
	}

	/// Decode the exact little-endian discriminator value.
	pub fn discriminator_value(&self) -> Result<u64, String> {
		let bytes = unhex(&self.discriminator_hex)?;
		if bytes.len() != usize::from(self.discriminator_bytes) {
			return Err(format!(
				"identity `{}` contains {} discriminator bytes, expected {}",
				self.key(),
				bytes.len(),
				self.discriminator_bytes
			));
		}
		let mut encoded = [0_u8; size_of::<u64>()];
		encoded[..bytes.len()].copy_from_slice(&bytes);
		Ok(u64::from_le_bytes(encoded))
	}
}

/// Canonical source schema for one version.
///
/// A version stores the facts a reader cannot recompute — the layout family and
/// the fields in physical order. The wire format they are derived under is
/// implied by the document's `abiVersion` ([`SCHEMA_CODEC`]), and the
/// byte-level descriptor is derived on load rather than stored, so a document
/// cannot disagree with its own derivation and a layout change is a deliberate,
/// visible version event instead of a silently reinterpreted cache.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
#[serde(deny_unknown_fields)]
pub struct DataSchema {
	/// Fixed or compact physical encoding.
	pub layout: LayoutKind,
	/// User fields in physical declaration order. Framework envelope fields are omitted.
	pub fields: Vec<FieldSchema>,
}

/// One canonicalized field entry inside [`SchemaHashPreimage`].
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CanonicalFieldPreimage<'a> {
	name: &'a str,
	rust_type: String,
}

/// Canonical preimage for one [`DefinedTypeSchema`] entry inside
/// [`SchemaHashPreimage`].
///
/// `Enum` serializes identically to [`DefinedTypeSchema::Enum`] so existing
/// hashes stay bit-for-bit unchanged; `Struct` normalizes every field type
/// through [`wire_type`] so equivalent spellings (`u64` vs `PodU64`) inside a
/// `#[pod]` struct hash identically.
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum CanonicalDefinedTypePreimage<'a> {
	Enum {
		repr: EnumRepr,
		variants: &'a [EnumVariantSchema],
	},
	Struct {
		fields: Vec<CanonicalFieldPreimage<'a>>,
	},
}

impl<'a> CanonicalDefinedTypePreimage<'a> {
	fn from_defined(defined: &'a DefinedTypeSchema) -> Self {
		match defined {
			DefinedTypeSchema::Enum { repr, variants } => {
				Self::Enum {
					repr: *repr,
					variants: variants.as_slice(),
				}
			}
			DefinedTypeSchema::Struct { fields } => {
				Self::Struct {
					fields: fields
						.iter()
						.map(|field| {
							CanonicalFieldPreimage {
								name: field.name.as_str(),
								rust_type: wire_type(&field.rust_type),
							}
						})
						.collect(),
				}
			}
		}
	}
}

/// The exact bytes a schema hash covers.
///
/// The hash canonicalizes every field type through [`wire_type`] so equivalent
/// surface spellings (`PodU64` vs `u64`, `PodBool` vs `bool`, `Address` vs
/// `Pubkey`) hash identically, includes any transitively referenced
/// [`DefinedTypeSchema`] definitions so enum discriminant or nested struct
/// changes alter the hash, and includes [`SCHEMA_CODEC`].
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SchemaHashPreimage<'a> {
	layout: LayoutKind,
	fields: Vec<CanonicalFieldPreimage<'a>>,
	#[serde(skip_serializing_if = "BTreeMap::is_empty")]
	defined_types: BTreeMap<&'a str, CanonicalDefinedTypePreimage<'a>>,
	codec: &'static str,
}

impl DataSchema {
	/// Whether two schemas store the same bytes under the same reading: the
	/// same layout, and the same fields in order with names equal and types
	/// equal after [`wire_type`].
	///
	/// Drift is decided with this rather than `==`, so respelling `PodU64` as
	/// `u64` neither consumes a version nor fails a build.
	#[must_use]
	pub fn same_wire(&self, other: &Self) -> bool {
		self.layout == other.layout
			&& self.fields.len() == other.fields.len()
			&& self.fields.iter().zip(&other.fields).all(|(left, right)| {
				left.name == right.name && wire_type(&left.rust_type) == wire_type(&right.rust_type)
			})
	}

	/// Construct a schema without user-defined types, deriving its physical descriptor.
	pub fn try_new(layout: LayoutKind, fields: Vec<FieldSchema>) -> Result<Self, String> {
		Self::try_new_with_defined(layout, fields, &BTreeMap::new())
	}

	/// Construct a schema using `defined_types` to resolve named `PinaPod` types.
	pub fn try_new_with_defined(
		layout: LayoutKind,
		fields: Vec<FieldSchema>,
		defined_types: &BTreeMap<String, DefinedTypeSchema>,
	) -> Result<Self, String> {
		let schema = Self { layout, fields };
		schema.physical_with_defined(defined_types)?;
		Ok(schema)
	}

	/// Verify that the schema is well formed under Pina's closed grammar.
	pub fn validate(&self) -> Result<(), String> {
		self.validate_with_defined(&BTreeMap::new())
	}

	/// Verify that the schema is well formed, resolving named types against `defined_types`.
	pub fn validate_with_defined(
		&self,
		defined_types: &BTreeMap<String, DefinedTypeSchema>,
	) -> Result<(), String> {
		let mut seen = BTreeSet::new();
		for field in &self.fields {
			if !seen.insert(field.name.as_str()) {
				return Err(format!(
					"duplicate field name `{}` in schema; field names must be unique within a \
					 version for rename matching and client byte mapping",
					field.name
				));
			}
		}
		self.physical_with_defined(defined_types).map(|_| ())
	}

	/// Derive the complete payload-relative physical descriptor without user-defined types.
	pub fn physical(&self) -> Result<PhysicalLayout, String> {
		self.physical_with_defined(&BTreeMap::new())
	}

	/// Derive the complete payload-relative physical descriptor using `defined_types`.
	pub fn physical_with_defined(
		&self,
		defined_types: &BTreeMap<String, DefinedTypeSchema>,
	) -> Result<PhysicalLayout, String> {
		physical_layout_with_defined(self.layout, &self.fields, defined_types)
	}

	/// SHA-256 of the canonical wire schema under [`SCHEMA_CODEC`].
	#[must_use]
	pub fn sha256(&self) -> String {
		self.sha256_with_defined(&BTreeMap::new())
	}

	/// SHA-256 of the canonical wire schema under [`SCHEMA_CODEC`], including
	/// every transitively referenced [`DefinedTypeSchema`] from `defined_types`.
	#[must_use]
	pub fn sha256_with_defined(
		&self,
		defined_types: &BTreeMap<String, DefinedTypeSchema>,
	) -> String {
		let mut referenced_keys = BTreeSet::new();
		for field in &self.fields {
			if let Ok(parsed) = WireType::parse(&field.rust_type) {
				parsed.collect_defined_type_refs_transitive(defined_types, &mut referenced_keys);
			}
		}
		let mut used_defined = BTreeMap::new();
		for key in referenced_keys {
			if let Some((stored_key, definition)) = defined_types.get_key_value(key) {
				used_defined.insert(
					stored_key.as_str(),
					CanonicalDefinedTypePreimage::from_defined(definition),
				);
			}
		}
		let canonical_fields = self
			.fields
			.iter()
			.map(|field| {
				CanonicalFieldPreimage {
					name: field.name.as_str(),
					rust_type: wire_type(&field.rust_type),
				}
			})
			.collect();
		hash_json(&SchemaHashPreimage {
			layout: self.layout,
			fields: canonical_fields,
			defined_types: used_defined,
			codec: SCHEMA_CODEC,
		})
	}

	/// Worst-case payload size, excluding discriminator and version.
	#[must_use]
	pub fn maximum_payload_size(&self) -> Option<usize> {
		self.maximum_payload_size_with_defined(&BTreeMap::new())
	}

	/// Worst-case payload size using `defined_types`, excluding discriminator and version.
	#[must_use]
	pub fn maximum_payload_size_with_defined(
		&self,
		defined_types: &BTreeMap<String, DefinedTypeSchema>,
	) -> Option<usize> {
		match self.physical_with_defined(defined_types).ok()? {
			PhysicalLayout::Fixed { size, .. } => usize::try_from(size).ok(),
			PhysicalLayout::Compact { maximum_size, .. } => usize::try_from(maximum_size).ok(),
		}
	}

	/// Exact payload size for a fixed schema, excluding discriminator and version.
	#[must_use]
	pub fn fixed_payload_size(&self) -> Option<usize> {
		self.fixed_payload_size_with_defined(&BTreeMap::new())
	}

	/// Exact payload size for a fixed schema using `defined_types`, excluding discriminator and version.
	#[must_use]
	pub fn fixed_payload_size_with_defined(
		&self,
		defined_types: &BTreeMap<String, DefinedTypeSchema>,
	) -> Option<usize> {
		match self.physical_with_defined(defined_types).ok()? {
			PhysicalLayout::Fixed { size, .. } => usize::try_from(size).ok(),
			PhysicalLayout::Compact { .. } => None,
		}
	}

	/// Return fixed payload offsets in declaration order.
	#[must_use]
	pub fn fixed_field_offsets(&self) -> Option<BTreeMap<String, (usize, usize)>> {
		self.fixed_field_offsets_with_defined(&BTreeMap::new())
	}

	/// Return fixed payload offsets in declaration order using `defined_types`.
	#[must_use]
	pub fn fixed_field_offsets_with_defined(
		&self,
		defined_types: &BTreeMap<String, DefinedTypeSchema>,
	) -> Option<BTreeMap<String, (usize, usize)>> {
		let PhysicalLayout::Fixed { fields, .. } =
			self.physical_with_defined(defined_types).ok()?
		else {
			return None;
		};
		fields
			.iter()
			.map(|field| {
				Some((
					field.name.clone(),
					(
						usize::try_from(field.offset).ok()?,
						usize::try_from(field.size).ok()?,
					),
				))
			})
			.collect()
	}
}

/// One named ABI field.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
#[serde(deny_unknown_fields)]
pub struct FieldSchema {
	/// Wire-significant field name used by automatic transition matching.
	pub name: String,
	/// Canonical closed-grammar type spelling.
	pub rust_type: String,
}

/// Stable instruction account and authorization contract.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
#[serde(deny_unknown_fields)]
pub struct ProcessContract {
	/// Positional account slots in transaction order.
	pub accounts: Vec<ProcessAccount>,
}

/// Wire-significant account slot projection hashed by [`ProcessContract::wire_sha256`].
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WireProcessAccountPreimage<'a> {
	name: &'a str,
	#[serde(skip_serializing_if = "std::ops::Not::not")]
	writable: bool,
	#[serde(skip_serializing_if = "std::ops::Not::not")]
	signer: bool,
	#[serde(skip_serializing_if = "std::ops::Not::not")]
	optional: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WireProcessPreimage<'a> {
	accounts: Vec<WireProcessAccountPreimage<'a>>,
}

impl ProcessContract {
	/// SHA-256 of the wire-significant attributes of the first `len` account
	/// slots (`name`, `writable`, `signer`, `optional`), ignoring
	/// client-generation hints (`default_value` and `pda`).
	///
	/// Returns `None` when `len > self.accounts.len()`.
	#[must_use]
	pub fn wire_prefix_sha256(&self, len: usize) -> Option<String> {
		let prefix = self.accounts.get(..len)?;
		let accounts = prefix
			.iter()
			.map(|account| {
				WireProcessAccountPreimage {
					name: account.name.as_str(),
					writable: account.writable,
					signer: account.signer,
					optional: account.optional,
				}
			})
			.collect();
		Some(hash_json(&WireProcessPreimage { accounts }))
	}

	/// SHA-256 of the wire-significant account slots (`name`, `writable`,
	/// `signer`, `optional`), ignoring client-generation hints (`default_value`
	/// and `pda`).
	///
	/// Two processes with [`Self::same_wire`] always share the same wire hash.
	#[must_use]
	pub fn wire_sha256(&self) -> String {
		self.wire_prefix_sha256(self.accounts.len())
			.expect("full account slice is always in bounds")
	}

	/// Whether `other` accepts exactly the same account lists: the same slots
	/// in the same order, each with the same wire facts.
	///
	/// Client hints (`default_value` and `pda`) are ignored; see
	/// [`ProcessAccount::same_wire`].
	#[must_use]
	pub fn same_wire(&self, other: &Self) -> bool {
		self.accounts.len() == other.accounts.len() && wire_prefix(&self.accounts, &other.accounts)
	}
}

/// Whether `prefix` matches the leading slots of `accounts` on the wire.
fn wire_prefix(prefix: &[ProcessAccount], accounts: &[ProcessAccount]) -> bool {
	prefix.len() <= accounts.len()
		&& prefix
			.iter()
			.zip(accounts)
			.all(|(expected, actual)| expected.same_wire(actual))
}

/// Prove the account-list relationship supported by Pina's default process
/// compatibility policy.
///
/// Existing slots must keep their wire facts and positions. A destination may
/// append optional slots because an old request can represent each appended
/// value as absent. Every other wire change fails closed. A slot whose client
/// hints alone changed is unchanged on the wire, so it never blocks a version.
pub fn classify_process_transition(
	source: &ProcessContract,
	destination: &ProcessContract,
) -> Result<ProcessTransition, String> {
	let source_accounts = u32::try_from(source.accounts.len())
		.map_err(|_| "source process has too many account slots".to_owned())?;
	let destination_accounts = u32::try_from(destination.accounts.len())
		.map_err(|_| "destination process has too many account slots".to_owned())?;

	if source.same_wire(destination) {
		return Ok(ProcessTransition {
			kind: ProcessTransitionKind::Unchanged,
			source_accounts,
			destination_accounts,
		});
	}
	if wire_prefix(&source.accounts, &destination.accounts)
		&& destination.accounts[source.accounts.len()..]
			.iter()
			.all(|account| account.optional)
	{
		return Ok(ProcessTransition {
			kind: ProcessTransitionKind::AppendOptional,
			source_accounts,
			destination_accounts,
		});
	}

	Err(
		"existing instruction account slots changed, or a newly appended slot is required"
			.to_owned(),
	)
}

/// One positional account in an instruction process.
///
/// Only wire facts are recorded: the fields here decide whether old bytes and
/// old account lists still parse. Declarative validation rules are program
/// semantics, not wire format, and live in the IDL that clients generate from;
/// recording them here made a validation-only change look like a wire break.
///
/// A field left at its default (read-only, not a signer, required, no known
/// address, no PDA) is not written, so a slot records only what sets it apart.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
#[serde(deny_unknown_fields)]
pub struct ProcessAccount {
	/// Stable semantic slot name. Renaming a slot is currently breaking.
	pub name: String,
	/// Privilege expected by the current process. Omitted when read-only.
	#[serde(default, skip_serializing_if = "std::ops::Not::not")]
	pub writable: bool,
	/// Signature expected by the current process. Omitted when not a signer.
	#[serde(default, skip_serializing_if = "std::ops::Not::not")]
	pub signer: bool,
	/// Whether an absent value is representable by this process. Omitted when
	/// the slot is required.
	#[serde(default, skip_serializing_if = "std::ops::Not::not")]
	pub optional: bool,
	/// Known address emitted by generated clients, when one exists.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub default_value: Option<String>,
	/// Stable Pina PDA identity, when the slot is a generated PDA.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub pda: Option<String>,
}

impl ProcessAccount {
	/// Whether `other` is the same slot on the wire: the same name, privileges,
	/// and optionality.
	///
	/// These four facts decide whether an old account list still parses, and
	/// they alone decide process compatibility. `default_value` and `pda` are
	/// client-generation hints: the snapshot records what generated clients
	/// filled in, but a client that passes the address itself sends the same
	/// account list, so a hint-only difference is never a wire change.
	#[must_use]
	pub fn same_wire(&self, other: &Self) -> bool {
		self.name == other.name
			&& self.writable == other.writable
			&& self.signer == other.signer
			&& self.optional == other.optional
	}
}

/// Account-list compatibility proved for an adjacent instruction version.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum ProcessTransitionKind {
	/// Every slot keeps its wire facts and position. Client hints may differ.
	Unchanged,
	/// The destination appends only optional slots to the source prefix.
	AppendOptional,
}

/// Proof describing how two adjacent instruction account ABIs relate.
///
/// This is re-derived by [`classify_process_transition`] on load rather than
/// stored, so a document cannot claim a compatibility relationship its own
/// account lists do not prove.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
#[serde(deny_unknown_fields)]
pub struct ProcessTransition {
	pub kind: ProcessTransitionKind,
	pub source_accounts: u32,
	pub destination_accounts: u32,
}

/// How an adjacent transition is implemented.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum TransitionMode {
	/// Pina synthesizes the complete conversion at compile time with no checked-in Rust file.
	Automatic,
	/// The developer owns the checked-in typed transition function body.
	Manual,
}

/// One field rename carried by an adjacent transition.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
#[serde(deny_unknown_fields)]
pub struct RenameMapping {
	/// Field name in the source schema whose bytes move to `to`.
	pub from: String,
	/// Field name in the destination schema receiving those bytes.
	pub to: String,
}

/// Description of an adjacent schema conversion.
///
/// A transition sits on version `index` and describes the step from `index - 1`.
/// Automatic transitions are synthesized directly from the manifest at compile
/// time and carry no checked-in Rust file (`implementation_sha256` is omitted).
/// Manual transitions own a checked-in Rust file whose normalized content hash
/// is pinned in `implementation_sha256`.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
#[serde(deny_unknown_fields)]
pub struct Transition {
	pub mode: TransitionMode,
	/// Disambiguated field renames answered through `pina migrations create`.
	/// Renames record source intent so repeated runs stay stable and the
	/// synthesized transition moves bytes instead of dropping them.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub renames: Vec<RenameMapping>,
	/// SHA-256 of the manual Rust transition file. Always omitted for automatic
	/// transitions because automatic transitions are synthesized at compile time.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub implementation_sha256: Option<String>,
}

/// One immutable schema version in a contract history.
///
/// The version number is this entry's position in the history, so it is not
/// stored. Schema and process hashes are computed from the decoded content, so
/// they are not stored either; publication receipts compute their pins from the
/// same functions when a deployment is recorded.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
#[serde(deny_unknown_fields)]
pub struct SchemaVersion {
	pub schema: DataSchema,
	/// Instruction account ABI for this version. Absent for accounts and events.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub process: Option<ProcessContract>,
	/// The conversion from the previous version. Present on every later version
	/// of a migrated contract; absent on version zero, on every event version
	/// (events are decoded per version, never converted), and on an instruction
	/// recorded without an envelope.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub transition: Option<Transition>,
}

impl SchemaVersion {
	/// SHA-256 of this version's canonical wire schema representation.
	#[must_use]
	pub fn schema_sha256(&self) -> String {
		self.schema.sha256()
	}

	/// SHA-256 of this version's canonical wire schema representation, including
	/// any referenced [`DefinedTypeSchema`] definitions.
	#[must_use]
	pub fn schema_sha256_with_defined(
		&self,
		defined_types: &BTreeMap<String, DefinedTypeSchema>,
	) -> String {
		self.schema.sha256_with_defined(defined_types)
	}

	/// SHA-256 of this version's wire-significant instruction process, when it has one.
	#[must_use]
	pub fn process_wire_sha256(&self) -> Option<String> {
		self.process.as_ref().map(ProcessContract::wire_sha256)
	}
}

/// Complete history for one discriminator identity.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
#[serde(deny_unknown_fields)]
pub struct ContractHistory {
	/// Identity parsed from this history's `contracts` key.
	///
	/// Never stored: the key already is the identity. A manifest's contracts
	/// deserializer fills it from the key, and a history deserialized on its
	/// own carries an invalid placeholder that fails validation.
	#[serde(skip, default = "ContractIdentity::placeholder")]
	pub identity: ContractIdentity,
	/// Current Rust source name. It is not part of stable identity.
	pub rust_name: String,
	/// Whether the version envelope follows the discriminator on the wire.
	///
	/// Accounts and events are always enveloped. An instruction is recorded
	/// without one unless its declaration opts in with the `migrations` token:
	/// its single snapshot then gates wire-breaking changes, and it carries no
	/// version byte and no transitions.
	#[serde(default = "envelope_default", skip_serializing_if = "is_enveloped")]
	pub envelope: bool,
	pub versions: Vec<SchemaVersion>,
}

const fn envelope_default() -> bool {
	true
}

#[allow(
	clippy::trivially_copy_pass_by_ref,
	reason = "serde's `skip_serializing_if` passes the field by reference"
)]
const fn is_enveloped(envelope: &bool) -> bool {
	*envelope
}

impl ContractIdentity {
	/// An identity no key can produce, held by a history until its key is read.
	fn placeholder() -> Self {
		Self {
			kind: ContractKind::Account,
			discriminator_bytes: 0,
			discriminator_hex: String::new(),
		}
	}
}

impl ContractHistory {
	/// Current schema version number: the last entry's index.
	#[must_use]
	pub fn current_version(&self) -> Option<u32> {
		self.versions
			.len()
			.checked_sub(1)
			.and_then(|index| u32::try_from(index).ok())
	}

	/// Current schema version.
	#[must_use]
	pub fn current(&self) -> Option<&SchemaVersion> {
		self.versions.last()
	}

	/// Resolve a version number to the entry at that position.
	#[must_use]
	pub fn version(&self, number: u32) -> Option<&SchemaVersion> {
		usize::try_from(number)
			.ok()
			.and_then(|index| self.versions.get(index))
	}

	/// The transition entering version `number`.
	#[must_use]
	pub fn transition_into(&self, number: u32) -> Option<&Transition> {
		self.version(number)?.transition.as_ref()
	}

	/// Re-derive the process proof for the transition entering `number`.
	///
	/// Versions are contiguous, so a recorded entering transition guarantees
	/// both neighbours exist; a history without a proof for this step simply
	/// yields [`None`].
	pub fn process_transition_into(
		&self,
		number: u32,
	) -> Result<Option<ProcessTransition>, String> {
		let Some(current) = self.version(number) else {
			return Ok(None);
		};
		let Some(previous) = number
			.checked_sub(1)
			.and_then(|previous| self.version(previous))
		else {
			return Ok(None);
		};
		if current.transition.is_none() {
			return Ok(None);
		}
		match (previous.process.as_ref(), current.process.as_ref()) {
			(Some(source), Some(destination)) => {
				classify_process_transition(source, destination).map(Some)
			}
			_ => Ok(None),
		}
	}

	/// Validate ordering, hashes, transitions, and adjacent process proofs
	/// without user-defined types.
	pub fn validate(&self, version_type: MigrationVersionType) -> Result<(), String> {
		self.validate_with_defined(version_type, &BTreeMap::new())
	}

	/// Validate ordering, hashes, transitions, and adjacent process proofs,
	/// resolving user-defined types against `defined_types`.
	pub fn validate_with_defined(
		&self,
		version_type: MigrationVersionType,
		defined_types: &BTreeMap<String, DefinedTypeSchema>,
	) -> Result<(), String> {
		if self.versions.is_empty() {
			return Err(format!(
				"contract `{}` has no versions",
				self.identity.key()
			));
		}
		self.identity.validate().map_err(|reason| {
			format!(
				"contract `{}` has an invalid identity: {reason}",
				self.identity.key()
			)
		})?;
		// The macro expansion interpolates `rust_name` with `syn::Ident::new`,
		// which panics on anything but a plain identifier, so validation must
		// reject a hostile manifest here with a typed error instead.
		if self.rust_name.starts_with("r#") {
			return Err(format!(
				"contract `{}` has a raw identifier rustName `{}`; expected a plain Rust \
				 identifier",
				self.identity.key(),
				self.rust_name
			));
		}
		if syn::parse_str::<syn::Ident>(&self.rust_name).is_err() {
			return Err(format!(
				"contract `{}` has a non-identifier rustName `{}`; expected a Rust identifier",
				self.identity.key(),
				self.rust_name
			));
		}
		if !self.envelope {
			if self.identity.kind != ContractKind::Instruction {
				return Err(format!(
					"{} contract `{}` cannot omit the version envelope; only an instruction may",
					self.identity.kind,
					self.identity.key()
				));
			}
			// Nothing on the wire names a version, so a second one could never
			// be selected: the snapshot is replaced in place or the change needs
			// a new discriminator.
			if self.versions.len() != 1 {
				return Err(format!(
					"instruction contract `{}` has no version envelope, so it must record exactly \
					 one version, found {}",
					self.identity.key(),
					self.versions.len()
				));
			}
		}
		let migrated = self.is_migrated();
		for (index, version) in self.versions.iter().enumerate() {
			let number = u32::try_from(index).map_err(|_| {
				format!(
					"contract `{}` has more versions than u32 can index",
					self.identity.key()
				)
			})?;
			if number > version_type.max_version() {
				return Err(format!(
					"contract `{}` version {number} exceeds configured {version_type}",
					self.identity.key()
				));
			}
			version
				.schema
				.validate_with_defined(defined_types)
				.map_err(|reason| {
					format!(
						"contract `{}` version {number} has an invalid data schema: {reason}",
						self.identity.key()
					)
				})?;
			match self.identity.kind {
				ContractKind::Instruction => {
					if self.envelope && version.schema.layout != LayoutKind::Fixed {
						return Err(format!(
							"instruction contract `{}` version {number} must use a fixed layout",
							self.identity.key()
						));
					}
					if version.process.is_none() {
						return Err(format!(
							"instruction contract `{}` version {number} is missing its process \
							 contract",
							self.identity.key()
						));
					}
				}
				ContractKind::Account | ContractKind::Event => {
					if self.identity.kind == ContractKind::Event
						&& version.schema.layout != LayoutKind::Fixed
					{
						return Err(format!(
							"event contract `{}` version {number} must use a fixed layout",
							self.identity.key()
						));
					}
					if version.process.is_some() {
						return Err(format!(
							"{} contract `{}` version {number} cannot contain an instruction \
							 process",
							self.identity.kind,
							self.identity.key()
						));
					}
				}
			}
			if number > 0 && self.identity.kind == ContractKind::Instruction {
				let source = self.versions[index - 1]
					.process
					.as_ref()
					.expect("validated above: instruction source process");
				let destination = version
					.process
					.as_ref()
					.expect("validated above: instruction destination process");
				classify_process_transition(source, destination).map_err(|reason| {
					format!(
						"instruction contract `{}` version {number} process is breaking: {reason}",
						self.identity.key()
					)
				})?;
			}
			match (number, &version.transition) {
				(0, None) => {}
				(0, Some(_)) => {
					return Err(format!(
						"contract `{}` version zero cannot have a transition",
						self.identity.key()
					));
				}
				(_, None) if migrated => {
					return Err(format!(
						"contract `{}` version {number} has no adjacent transition",
						self.identity.key()
					));
				}
				(_, None) => {}
				(_, Some(_)) if !migrated => {
					// Only reachable for events: an unenveloped instruction has
					// exactly one version. Old event bytes are decoded with their
					// own schema, so a conversion would describe nothing.
					return Err(format!(
						"event contract `{}` version {number} cannot have a transition; events are \
						 decoded per version, never converted",
						self.identity.key()
					));
				}
				(_, Some(transition)) => {
					let previous = &self.versions[index - 1];
					let previous_fields = previous
						.schema
						.fields
						.iter()
						.map(|field| field.name.as_str())
						.collect::<BTreeSet<_>>();
					let destination_fields = version
						.schema
						.fields
						.iter()
						.map(|field| field.name.as_str())
						.collect::<BTreeSet<_>>();
					for rename in &transition.renames {
						if !previous_fields.contains(rename.from.as_str()) {
							return Err(format!(
								"contract `{}` version {number} renames unknown source field `{}`",
								self.identity.key(),
								rename.from
							));
						}
						if !destination_fields.contains(rename.to.as_str()) {
							return Err(format!(
								"contract `{}` version {number} renames into unknown destination \
								 field `{}`",
								self.identity.key(),
								rename.to
							));
						}
					}
					match transition.mode {
						TransitionMode::Automatic => {
							if transition.implementation_sha256.is_some() {
								return Err(format!(
									"contract `{}` version {number} automatic transition must not \
									 record an implementationSha256; automatic transitions are \
									 synthesized at compile time",
									self.identity.key()
								));
							}
							let dropped: BTreeSet<String> = previous
								.schema
								.fields
								.iter()
								.map(|field| field.name.clone())
								.collect();
							if plan_automatic_transition(
								&previous.schema,
								&version.schema,
								&transition.renames,
								&dropped,
								defined_types,
							)
							.is_none()
							{
								return Err(format!(
									"contract `{}` version {number} automatic transition cannot \
									 be synthesized from its neighbouring schemas",
									self.identity.key()
								));
							}
						}
						TransitionMode::Manual => {
							if let Some(hash) = &transition.implementation_sha256
								&& !is_sha256(hash)
							{
								return Err(format!(
									"contract `{}` version {number} manual transition has an \
									 invalid implementationSha256",
									self.identity.key()
								));
							}
						}
					}
				}
			}
		}

		Ok(())
	}

	/// Whether adjacent versions are joined by recorded transitions.
	///
	/// Enveloped accounts and instructions are converted forward one step at a
	/// time. Events are decoded with each version's own schema, and an
	/// instruction without an envelope has a single version.
	#[must_use]
	pub fn is_migrated(&self) -> bool {
		self.envelope && self.identity.kind != ContractKind::Event
	}
}

/// Checked-in source of truth for every migration-aware data contract.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
#[serde(deny_unknown_fields)]
pub struct MigrationManifest {
	/// The ABI document version that wrote this manifest.
	pub abi_version: String,
	pub program_id: String,
	pub version_type: MigrationVersionType,
	/// Kinds whose declarations are recorded without a per-item token.
	#[serde(default, skip_serializing_if = "MigrationAuto::is_empty")]
	pub auto: MigrationAuto,
	/// User-defined `PinaPod` types (such as unit enums) referenced by contract
	/// schemas.
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	pub defined_types: BTreeMap<String, DefinedTypeSchema>,
	/// Every recorded history, keyed by its identity's [`ContractIdentity::key`].
	#[serde(deserialize_with = "deserialize_contracts")]
	#[cfg_attr(
		feature = "schema",
		schemars(extend("propertyNames" = {
			"pattern": "^(account|instruction|event):(1|2|4|8):([0-9a-f]{2})+$"
		}))
	)]
	pub contracts: BTreeMap<String, ContractHistory>,
}

/// Read the contract map, deriving each history's identity from its key.
///
/// A key that does not parse is a decode error, so no history ever holds the
/// placeholder identity after a manifest is read.
fn deserialize_contracts<'de, D>(
	deserializer: D,
) -> Result<BTreeMap<String, ContractHistory>, D::Error>
where
	D: Deserializer<'de>,
{
	let mut contracts = BTreeMap::<String, ContractHistory>::deserialize(deserializer)?;
	for (key, history) in &mut contracts {
		history.identity = ContractIdentity::from_key(key).map_err(serde::de::Error::custom)?;
	}
	Ok(contracts)
}

impl MigrationManifest {
	/// Construct an empty history for one program identity.
	#[must_use]
	pub fn new(program_id: String, version_type: MigrationVersionType) -> Self {
		Self {
			abi_version: ABI_VERSION.to_owned(),
			program_id,
			version_type,
			auto: MigrationAuto::none(),
			defined_types: BTreeMap::new(),
			contracts: BTreeMap::new(),
		}
	}

	/// Validate all content-addressed invariants.
	pub fn validate(&self) -> Result<(), String> {
		validate_document_version("migration manifest", &self.abi_version)?;
		self.validate_contracts()
	}

	/// Validate every defined type and contract independently of the document version.
	pub fn validate_contracts(&self) -> Result<(), String> {
		for (name, defined) in &self.defined_types {
			defined.validate_with_defined(name, &self.defined_types)?;
		}
		for (key, history) in &self.contracts {
			if *key != history.identity.key() {
				return Err(format!(
					"migration manifest key `{key}` does not match identity `{}`",
					history.identity.key()
				));
			}
			history.validate_with_defined(self.version_type, &self.defined_types)?;
		}
		Ok(())
	}

	/// Content hash embedded into build and publication records.
	#[must_use]
	pub fn sha256(&self) -> String {
		hash_json(self)
	}

	/// Locate the latest source binding used by a procedural macro.
	pub fn contract_for_source(
		&self,
		kind: ContractKind,
		rust_name: &str,
	) -> Result<&ContractHistory, String> {
		let mut matches = self
			.contracts
			.values()
			.filter(|history| history.identity.kind == kind && history.rust_name == rust_name);
		let found = matches.next().ok_or_else(|| {
			format!(
				"{kind} `{rust_name}` is opted into migrations but has no snapshot; run `pina \
				 migrations create`"
			)
		})?;
		if matches.next().is_some() {
			return Err(format!(
				"migration history contains multiple {kind} contracts bound to `{rust_name}`"
			));
		}
		Ok(found)
	}
}

/// Reject a document version the running build cannot read.
pub fn validate_document_version(kind: &str, version: &str) -> Result<(), String> {
	let found = parse_document_version(version)?;
	let supported = current_abi_version();
	if found > supported {
		return Err(format!(
			"{kind} records ABI version {found}, but this Pina build supports {supported}; \
			 upgrade Pina to read it"
		));
	}
	Ok(())
}

/// A document converter between two adjacent ABI versions.
pub type AbiConverter = fn(serde_json::Value) -> Result<serde_json::Value, String>;

/// One adjacent converter: normalize a document from `from` into `to`.
///
/// The table is ordered oldest-first and is walked forward one step at a time.
/// Edges are never deleted once shipped; fixing a defective converter means a
/// new version, never editing published history. Each step converts both
/// documents, because both carry the same `abiVersion`; the walk stamps `to`
/// on the result, so a converter only reshapes the body.
pub struct AbiStep {
	/// The version this step converts away from.
	pub from: &'static str,
	/// The version this step produces.
	pub to: &'static str,
	/// Convert a manifest body between the two versions.
	pub manifest: AbiConverter,
	/// Convert a publication ledger body between the two versions.
	pub publications: AbiConverter,
}

impl AbiStep {
	/// The converter this step applies to `document`.
	#[must_use]
	pub const fn converter(&self, document: AbiDocument) -> AbiConverter {
		match document {
			AbiDocument::Manifest => self.manifest,
			AbiDocument::Publications => self.publications,
		}
	}
}

/// Every adjacent ABI document step, oldest first.
///
/// A step exists only between two *distinct* delivered shapes. The
/// `abi_version_guards` tests require each step to advance the version and to
/// continue from the previous one, so the walk can never reach a version it
/// cannot traverse.
pub const ABI_STEPS: &[AbiStep] = &[];

/// A step that validates the document and returns it unchanged.
///
/// Used when the ABI version advanced for a reason that did not change the
/// document shape. The step still exists so the walk never has to special-case
/// a version it cannot traverse.
pub fn identity_step(value: serde_json::Value) -> Result<serde_json::Value, String> {
	Ok(value)
}

/// Normalize a decoded document body to the current ABI version.
///
/// The caller supplies the document's own version and the value as decoded; the
/// returned value is ready for the current typed model.
pub fn walk_document(
	document: AbiDocument,
	from: &str,
	value: serde_json::Value,
) -> Result<serde_json::Value, String> {
	walk_document_to(
		document,
		from,
		value,
		ABI_STEPS,
		ABI_OLDEST_SUPPORTED,
		ABI_VERSION,
	)
}

/// Normalize a document body toward an explicit target version and step table.
///
/// Split out with the versions injectable so the guards can prove how the walk
/// behaves when the table has a hole — a state the shipped table must never
/// reach, and one that cannot be constructed against a single shipped version.
fn walk_document_to(
	document: AbiDocument,
	from: &str,
	mut value: serde_json::Value,
	steps: &[AbiStep],
	oldest_version: &str,
	target_version: &str,
) -> Result<serde_json::Value, String> {
	let kind = document.label();
	let start = parse_document_version(from)?;
	let oldest = parse_document_version(oldest_version)?;
	let current = parse_document_version(target_version)?;
	if start > current {
		return Err(format!(
			"{kind} records ABI version {start}, but this Pina build supports {current}; upgrade \
			 Pina to read it"
		));
	}
	if start < oldest {
		return Err(format!(
			"{kind} records ABI version {start}, which predates the oldest supported version \
			 {oldest}; regenerate it with `pina migrations create`"
		));
	}
	if start == current {
		return Ok(value);
	}

	let mut position = start;
	for step in steps {
		let step_from = parse_document_version(step.from)?;
		let step_to = parse_document_version(step.to)?;
		if position == step_from {
			value = (step.converter(document))(value)
				.map_err(|reason| format!("{kind} {} cannot be upgraded: {reason}", step.from))?;
			let Some(object) = value.as_object_mut() else {
				return Err(format!(
					"{kind} {} upgrade did not produce a JSON object",
					step.from
				));
			};
			object.insert(ABI_VERSION_KEY.to_owned(), serde_json::Value::from(step.to));
			position = step_to;
			if position >= current {
				return Ok(value);
			}
		}
	}

	if position != current {
		return Err(format!(
			"{kind} cannot be read: no ABI converter reaches version {position}"
		));
	}
	Ok(value)
}

/// Read the `abiVersion` key from a decoded document body.
fn document_abi_version(kind: &str, value: &serde_json::Value) -> Result<String, String> {
	value
		.as_object()
		.and_then(|object| object.get(ABI_VERSION_KEY))
		.and_then(serde_json::Value::as_str)
		.map(str::to_owned)
		.ok_or_else(|| format!("{kind} is missing a string `{ABI_VERSION_KEY}` field"))
}

/// Decode any supported Pina ABI manifest document into the current model.
pub fn decode_manifest(source: &[u8]) -> Result<MigrationManifest, String> {
	let value: serde_json::Value = serde_json::from_slice(source)
		.map_err(|error| format!("invalid migration manifest JSON: {error}"))?;
	let version = document_abi_version("migration manifest", &value)?;
	let normalized = walk_document(AbiDocument::Manifest, &version, value)?;
	let manifest: MigrationManifest = serde_json::from_value(normalized)
		.map_err(|error| format!("invalid migration manifest {version}: {error}"))?;
	manifest.validate()?;
	Ok(manifest)
}

/// Decode and validate the publication ledger.
pub fn decode_publication_ledger(source: &[u8]) -> Result<PublicationLedger, String> {
	let value: serde_json::Value = serde_json::from_slice(source)
		.map_err(|error| format!("invalid publication ledger JSON: {error}"))?;
	let version = document_abi_version("publication ledger", &value)?;
	let normalized = walk_document(AbiDocument::Publications, &version, value)?;
	let ledger: PublicationLedger = serde_json::from_value(normalized)
		.map_err(|error| format!("invalid publication ledger {version}: {error}"))?;
	ledger.validate()?;
	Ok(ledger)
}

/// Encode one validated current manifest as canonical JSON.
pub fn encode_manifest(manifest: &MigrationManifest) -> Result<Vec<u8>, String> {
	manifest.validate()?;
	serde_json::to_vec_pretty(manifest)
		.map_err(|error| format!("could not encode migration manifest: {error}"))
}

/// Encode one validated current ledger as canonical JSON.
pub fn encode_publication_ledger(ledger: &PublicationLedger) -> Result<Vec<u8>, String> {
	ledger.validate()?;
	serde_json::to_vec_pretty(ledger)
		.map_err(|error| format!("could not encode publication ledger: {error}"))
}

const fn freezes_default() -> bool {
	true
}

#[allow(
	clippy::trivially_copy_pass_by_ref,
	reason = "serde's `skip_serializing_if` passes the field by reference"
)]
const fn is_freezing(freezes: &bool) -> bool {
	*freezes
}

/// One published schema pinned in [`PublicationLedger::frozen`].
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
#[serde(deny_unknown_fields)]
pub struct PublishedSchema {
	/// Content hash of the published canonical wire schema.
	pub schema_sha256: String,
	/// Content hash of the published wire-significant instruction process prefix,
	/// when the contract is an instruction.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub process_sha256: Option<String>,
	/// Number of leading instruction process account slots covered by
	/// `process_sha256`. Appending trailing optional accounts in place keeps the
	/// published prefix valid while locking every published slot.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub process_accounts: Option<u32>,
	/// Hash of the transition entering this schema: the manual transition Rust
	/// implementation SHA-256 for manual transitions, or the canonical rename
	/// map SHA-256 for automatic transitions with explicit renames. Omitted for
	/// version zero, events, and rename-free automatic transitions.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub transition_sha256: Option<String>,
}

impl PublishedSchema {
	/// Build the immutable pin for one manifest [`SchemaVersion`].
	///
	/// Schema hashes fold in any referenced `defined_types`; instruction
	/// process hashes cover only wire-significant account attributes;
	/// `transition_sha256` pins manual Rust files or non-empty automatic
	/// rename mappings without locking in synthesized codegen.
	#[must_use]
	pub fn from_version(
		version: &SchemaVersion,
		defined_types: &BTreeMap<String, DefinedTypeSchema>,
	) -> Self {
		let transition_sha256 = version.transition.as_ref().and_then(|transition| {
			match transition.mode {
				TransitionMode::Manual => transition.implementation_sha256.clone(),
				TransitionMode::Automatic => {
					if transition.renames.is_empty() {
						None
					} else {
						let mut canonical: Vec<(&str, &str)> = transition
							.renames
							.iter()
							.map(|rename| (rename.from.as_str(), rename.to.as_str()))
							.collect();
						canonical.sort_unstable();
						Some(hash_json(&canonical))
					}
				}
			}
		});
		let (process_sha256, process_accounts) = match version.process.as_ref() {
			Some(process) => {
				(
					Some(process.wire_sha256()),
					Some(process.accounts.len() as u32),
				)
			}
			None => (None, None),
		};
		Self {
			schema_sha256: version.schema.sha256_with_defined(defined_types),
			process_sha256,
			process_accounts,
			transition_sha256,
		}
	}

	/// Whether a manifest [`ProcessContract`] satisfies this pin.
	///
	/// Every account slot present at publication time must remain identical on
	/// the wire, and any slots appended afterwards must all be `optional`.
	#[must_use]
	pub fn matches_process(&self, process: Option<&ProcessContract>) -> bool {
		match (
			self.process_sha256.as_deref(),
			self.process_accounts,
			process,
		) {
			(None, None, None) => true,
			(Some(pinned_hash), Some(pinned_count), Some(process)) => {
				let count = pinned_count as usize;
				process.wire_prefix_sha256(count).as_deref() == Some(pinned_hash)
					&& process.accounts[count..].iter().all(|slot| slot.optional)
			}
			_ => false,
		}
	}

	/// Whether `self` is a compatible re-publication of an already frozen pin
	/// `previous` (identical schema and transition, and either identical process
	/// or a longer process prefix verified against the manifest).
	#[must_use]
	pub fn is_compatible_extension_of(&self, previous: &Self) -> bool {
		if self.schema_sha256 != previous.schema_sha256
			|| self.transition_sha256 != previous.transition_sha256
		{
			return false;
		}
		if self.process_sha256 == previous.process_sha256
			&& self.process_accounts == previous.process_accounts
		{
			return true;
		}
		matches!(
			(previous.process_accounts, self.process_accounts),
			(Some(prev_count), Some(next_count)) if next_count > prev_count
		)
	}
}

/// One deployment receipt recorded in `migrations/publications.json`.
///
/// Receipts reference contract version numbers rather than duplicating the
/// complete schema hash history on every deployment. Full schema, process, and
/// manual transition pins live once in [`PublicationLedger::frozen`].
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
#[serde(deny_unknown_fields)]
pub struct PublicationReceipt {
	/// Credential-free RPC endpoint used by the deployment plan.
	pub rpc_url: String,
	/// SHA-256 of the deployed program executable.
	pub executable_sha256: String,
	/// Highest contract version shipped by this deployment.
	pub versions: BTreeMap<String, u32>,
	/// Whether this deployment permanently freezes the shipped versions.
	/// Defaults to `true` (omitted when `true`); set to `false` for ephemeral
	/// devnet/staging deployments that should not freeze history.
	#[serde(default = "freezes_default", skip_serializing_if = "is_freezing")]
	pub freezes: bool,
	/// Marks a receipt created by reconciling an ambiguous deployment as
	/// abandoned. Freezing receipts keep their versions frozen because the
	/// deployment may still have gone live.
	#[serde(default, skip_serializing_if = "std::ops::Not::not")]
	pub abandoned: bool,
	/// Optional named environment from `pina.toml` (`[environments.<name>]`).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub environment: Option<String>,
}

/// Recoverable record written before a deployment starts.
///
/// A freezing pending record means the named versions may already be live. Pina
/// freezes them until the exact deployment is completed into a receipt and its
/// `pins` are merged into [`PublicationLedger::frozen`].
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
#[serde(deny_unknown_fields)]
pub struct PendingPublication {
	/// Cluster label used to reconcile the in-flight deployment.
	pub cluster: String,
	/// Credential-free RPC endpoint used by the deployment plan.
	pub rpc_url: String,
	/// SHA-256 of the program executable the deployment ships.
	pub executable_sha256: String,
	/// Highest contract version the in-flight deployment may make live.
	pub versions: BTreeMap<String, u32>,
	/// Full version pins (`0..=version`) for every contract this in-flight
	/// deployment freezes. Empty when `freezes` is `false`.
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	pub pins: BTreeMap<String, Vec<PublishedSchema>>,
	/// Whether this deployment freezes history once live (defaults to `true`).
	#[serde(default = "freezes_default", skip_serializing_if = "is_freezing")]
	pub freezes: bool,
	/// Optional staged program buffer address for multisig/Squads upgrades
	/// awaiting governance execution and `pina release finalize`.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub buffer_address: Option<String>,
	/// Optional named environment from `pina.toml` (`[environments.<name>]`).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub environment: Option<String>,
}

/// Local record of the versions that have been deployed.
///
/// Schema, process, and manual transition pins are stored once per contract in
/// [`Self::frozen`] (indexed by version number `0..=highest_frozen`), keeping
/// ledger size `O(versions)` instead of `O(deployments * versions)`.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
#[serde(deny_unknown_fields)]
pub struct PublicationLedger {
	/// The ABI document version that wrote this ledger.
	pub abi_version: String,
	/// Deduplicated per-contract frozen pins in version order.
	#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
	pub frozen: BTreeMap<String, Vec<PublishedSchema>>,
	pub receipts: Vec<PublicationReceipt>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub pending: Option<PendingPublication>,
}

impl Default for PublicationLedger {
	fn default() -> Self {
		Self {
			abi_version: ABI_VERSION.to_owned(),
			frozen: BTreeMap::new(),
			receipts: Vec::new(),
			pending: None,
		}
	}
}

impl PublicationLedger {
	/// Return whether a contract version has ever been published by a freezing receipt.
	#[must_use]
	pub fn ever_published(&self, contract: &str, version: u32) -> bool {
		self.receipts.iter().any(|receipt| {
			receipt.freezes
				&& receipt
					.versions
					.get(contract)
					.is_some_and(|published| version <= *published)
		})
	}

	/// Return whether a freezing receipt or freezing pending deployment freezes `version`.
	#[must_use]
	pub fn version_is_frozen(&self, contract: &str, version: u32) -> bool {
		self.ever_published(contract, version)
			|| self.pending.as_ref().is_some_and(|pending| {
				pending.freezes
					&& pending
						.versions
						.get(contract)
						.is_some_and(|published| version <= *published)
			})
	}

	/// Return the frozen pin for `(contract, version)`, checking both
	/// completed freezing receipts (`frozen`) and an active freezing `pending`
	/// record.
	#[must_use]
	pub fn frozen_pin(&self, contract: &str, version: u32) -> Option<&PublishedSchema> {
		let index = usize::try_from(version).ok()?;
		if let Some(pin) = self.frozen.get(contract).and_then(|pins| pins.get(index)) {
			return Some(pin);
		}
		self.pending
			.as_ref()
			.filter(|pending| pending.freezes)
			.and_then(|pending| pending.pins.get(contract))
			.and_then(|pins| pins.get(index))
	}

	/// Return the highest frozen version for `contract` across freezing
	/// receipts and any active freezing pending record.
	#[must_use]
	pub fn highest_frozen_version(&self, contract: &str) -> Option<u32> {
		let committed = self
			.frozen
			.get(contract)
			.and_then(|pins| pins.len().checked_sub(1))
			.and_then(|idx| u32::try_from(idx).ok());
		let pending = self
			.pending
			.as_ref()
			.filter(|pending| pending.freezes)
			.and_then(|pending| pending.versions.get(contract).copied());
		match (committed, pending) {
			(Some(a), Some(b)) => Some(a.max(b)),
			(Some(a), None) => Some(a),
			(None, Some(b)) => Some(b),
			(None, None) => None,
		}
	}

	/// Validate every frozen pin list, receipt, and pending record.
	pub fn validate(&self) -> Result<(), String> {
		validate_document_version("publication ledger", &self.abi_version)?;
		for (contract, pins) in &self.frozen {
			validate_contract_key("frozen table", contract)?;
			validate_published_pins("frozen table", contract, pins)?;
		}
		let mut max_frozen_by_receipts = BTreeMap::<String, u32>::new();
		for (index, receipt) in self.receipts.iter().enumerate() {
			let label = format!("publication receipt {index}");
			validate_publication_envelope(
				&label,
				&receipt.rpc_url,
				&receipt.executable_sha256,
				&receipt.versions,
			)?;
			validate_optional_label(&label, "environment", receipt.environment.as_deref())?;
			if !receipt.freezes {
				continue;
			}
			for (contract, &version) in &receipt.versions {
				let Some(pins) = self.frozen.get(contract) else {
					return Err(format!(
						"{label} freezes `{contract}` version {version}, which is missing from \
						 `frozen`"
					));
				};
				let required_len = u64::from(version) + 1;
				if (pins.len() as u64) < required_len {
					return Err(format!(
						"{label} freezes `{contract}` version {version}, but `frozen` only pins \
						 {} version(s)",
						pins.len()
					));
				}
				if max_frozen_by_receipts
					.get(contract)
					.is_some_and(|previous| version < *previous)
				{
					return Err(format!(
						"{label} regresses `{contract}` to version {version}"
					));
				}
				max_frozen_by_receipts.insert(contract.clone(), version);
			}
		}
		for (contract, pins) in &self.frozen {
			let expected_len = max_frozen_by_receipts
				.get(contract)
				.map(|v| u64::from(*v) + 1);
			if expected_len != Some(pins.len() as u64) {
				return Err(format!(
					"frozen pins for `{contract}` do not match the highest freezing receipt \
					 version"
				));
			}
		}
		if let Some(pending) = &self.pending {
			validate_publication_envelope(
				"pending publication",
				&pending.rpc_url,
				&pending.executable_sha256,
				&pending.versions,
			)?;
			validate_optional_label(
				"pending publication",
				"bufferAddress",
				pending.buffer_address.as_deref(),
			)?;
			validate_optional_label(
				"pending publication",
				"environment",
				pending.environment.as_deref(),
			)?;
			if !pending.freezes {
				if !pending.pins.is_empty() {
					return Err("non-freezing pending publication must not carry `pins`".to_owned());
				}
				return Ok(());
			}
			for contract in pending.pins.keys() {
				if !pending.versions.contains_key(contract) {
					return Err(format!(
						"pending publication pins `{contract}`, which is absent from `versions`"
					));
				}
			}
			for (contract, &version) in &pending.versions {
				let Some(pins) = pending.pins.get(contract) else {
					return Err(format!(
						"pending publication freezes `{contract}` version {version} without `pins`"
					));
				};
				validate_published_pins("pending publication", contract, pins)?;
				let expected_len = u64::from(version) + 1;
				if (pins.len() as u64) != expected_len {
					return Err(format!(
						"pending publication pins {} version(s) for `{contract}`, expected \
						 {expected_len}",
						pins.len()
					));
				}
				if max_frozen_by_receipts
					.get(contract)
					.is_some_and(|previous| version < *previous)
				{
					return Err(format!(
						"pending publication regresses `{contract}` to version {version}"
					));
				}
				if let Some(existing) = self.frozen.get(contract)
					&& !pins
						.iter()
						.zip(existing.iter())
						.all(|(next, prev)| next.is_compatible_extension_of(prev))
				{
					return Err(format!(
						"pending publication pins for `{contract}` contradict already frozen pins"
					));
				}
			}
		}
		Ok(())
	}
}

fn validate_optional_label(source: &str, field: &str, value: Option<&str>) -> Result<(), String> {
	if let Some(text) = value
		&& (text.is_empty() || text.chars().any(char::is_control))
	{
		return Err(format!("{source} contains an invalid `{field}` value"));
	}
	Ok(())
}

fn validate_contract_key(source: &str, contract: &str) -> Result<(), String> {
	if contract.is_empty() || contract.chars().any(char::is_control) {
		return Err(format!("{source} contains an invalid contract identity"));
	}
	Ok(())
}

fn validate_publication_envelope(
	source: &str,
	rpc_url: &str,
	executable_sha256: &str,
	versions: &BTreeMap<String, u32>,
) -> Result<(), String> {
	if !is_sha256(executable_sha256) {
		return Err(format!("{source} contains an invalid executable hash"));
	}
	if rpc_url.is_empty() || rpc_url.chars().any(char::is_control) {
		return Err(format!("{source} contains an invalid RPC URL"));
	}
	if versions.is_empty() {
		return Err(format!("{source} names no contracts"));
	}
	for contract in versions.keys() {
		validate_contract_key(source, contract)?;
	}
	Ok(())
}

fn validate_published_pins(
	source: &str,
	contract: &str,
	pins: &[PublishedSchema],
) -> Result<(), String> {
	if pins.is_empty() {
		return Err(format!(
			"{source} pins no versions for `{contract}`; restore migrations/publications.json \
			 from version control"
		));
	}
	for (index, pin) in pins.iter().enumerate() {
		if !is_sha256(&pin.schema_sha256) {
			return Err(format!(
				"{source} pins an invalid schema hash for `{contract}` version {index}"
			));
		}
		if pin.process_sha256.is_some() != pin.process_accounts.is_some() {
			return Err(format!(
				"{source} must specify both `processSha256` and `processAccounts` together for \
				 `{contract}` version {index}"
			));
		}
		if let Some(process) = &pin.process_sha256
			&& !is_sha256(process)
		{
			return Err(format!(
				"{source} pins an invalid process hash for `{contract}` version {index}"
			));
		}
		if let Some(transition) = &pin.transition_sha256
			&& !is_sha256(transition)
		{
			return Err(format!(
				"{source} pins an invalid transition hash for `{contract}` version {index}"
			));
		}
	}
	if pins
		.first()
		.is_some_and(|pin| pin.transition_sha256.is_some())
	{
		return Err(format!(
			"{source} pins a transition entering version zero of `{contract}`"
		));
	}
	Ok(())
}

fn is_sha256(value: &str) -> bool {
	value.len() == 64
		&& value
			.bytes()
			.all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
}

/// Convert a closed-grammar Rust type into a stable source spelling.
#[must_use]
pub fn canonical_type(ty: &syn::Type) -> String {
	match ty {
		syn::Type::Path(path) => {
			path.path.segments.last().map_or_else(
				|| "unknown".to_owned(),
				|segment| {
					let mut rendered = segment.ident.to_string();
					if let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments {
						let inner = arguments
							.args
							.iter()
							.map(canonical_generic_argument)
							.collect::<Vec<_>>()
							.join(", ");
						rendered = format!("{rendered}<{inner}>");
					}
					rendered
				},
			)
		}
		syn::Type::Array(array) => {
			format!(
				"[{}; {}]",
				canonical_type(&array.elem),
				canonical_const(&array.len)
			)
		}
		other => other.to_token_stream().to_string().replace(' ', ""),
	}
}

/// Canonical wire spelling of one closed-grammar type.
///
/// Semantically identical surface spellings (`PodU64` / `u64`, `PodBool` /
/// `bool`, `Address` / `Pubkey`, `PodOption<T>` / `Option<T>`,
/// `PodString<N[, P]>` / `String<N[, P]>`, `PodVec<T, N[, P]>` /
/// `Vec<T, N[, P]>`) collapse to one canonical string via [`WireType`].
/// `Address` stays distinct from `[u8; 32]` so swapping a public key with raw
/// bytes triggers a wire change instead of silently breaking generated clients.
#[must_use]
pub fn wire_type(ty: &str) -> String {
	let trimmed = ty.trim();
	WireType::parse(trimmed).map_or_else(
		|_| trimmed.to_owned(),
		|parsed| parsed.canonical_wire_string(),
	)
}

/// Exact storage size for Pina's closed fixed-layout type grammar without
/// user-defined types.
#[must_use]
pub fn fixed_type_size(ty: &str) -> Option<usize> {
	fixed_type_size_with_defined(ty, &BTreeMap::new())
}

/// Exact storage size for Pina's closed fixed-layout type grammar, resolving
/// named `PinaPod` types against `defined_types`.
#[must_use]
pub fn fixed_type_size_with_defined(
	ty: &str,
	defined_types: &BTreeMap<String, DefinedTypeSchema>,
) -> Option<usize> {
	WireType::parse(ty).ok()?.fixed_size(defined_types)
}

fn physical_layout_with_defined(
	layout: LayoutKind,
	fields: &[FieldSchema],
	defined_types: &BTreeMap<String, DefinedTypeSchema>,
) -> Result<PhysicalLayout, String> {
	match layout {
		LayoutKind::Fixed => {
			let mut offset = 0_usize;
			let mut physical_fields = Vec::with_capacity(fields.len());
			for field in fields {
				let size = fixed_type_size_with_defined(&field.rust_type, defined_types)
					.ok_or_else(|| {
						format!(
							"field `{}` uses unsupported fixed ABI type `{}`",
							field.name, field.rust_type
						)
					})?;
				physical_fields.push(FixedFieldLayout {
					name: field.name.clone(),
					offset: u64::try_from(offset)
						.map_err(|_| "fixed field offset exceeds u64".to_owned())?,
					size: u64::try_from(size)
						.map_err(|_| "fixed field size exceeds u64".to_owned())?,
				});
				offset = offset
					.checked_add(size)
					.ok_or_else(|| "fixed payload size overflowed".to_owned())?;
			}
			Ok(PhysicalLayout::Fixed {
				size: u64::try_from(offset)
					.map_err(|_| "fixed payload size exceeds u64".to_owned())?,
				fields: physical_fields,
			})
		}
		LayoutKind::Compact => compact_physical_layout_with_defined(fields, defined_types),
	}
}

#[derive(Clone, Copy)]
struct ParsedCompactTail {
	kind: CompactTailKind,
	optional: bool,
	prefix_bytes: usize,
	capacity: usize,
	element_size: usize,
}

fn compact_physical_layout_with_defined(
	fields: &[FieldSchema],
	defined_types: &BTreeMap<String, DefinedTypeSchema>,
) -> Result<PhysicalLayout, String> {
	let mut header_size = 0_usize;
	let mut maximum_tail_size = 0_usize;
	let mut tail_alignment = 0_usize;
	let mut tail_index = 0_u32;
	let mut seen_tail = false;
	let mut physical_fields = Vec::with_capacity(fields.len());

	for field in fields {
		let header_offset = header_size;
		let Some(tail) = parse_compact_tail(&field.rust_type, defined_types)? else {
			if seen_tail {
				return Err(format!(
					"compact inline field `{}` cannot follow a dynamic tail",
					field.name
				));
			}
			let size =
				fixed_type_size_with_defined(&field.rust_type, defined_types).ok_or_else(|| {
					format!(
						"field `{}` uses unsupported compact inline ABI type `{}`",
						field.name, field.rust_type
					)
				})?;
			header_size = header_size
				.checked_add(size)
				.ok_or_else(|| "compact header size overflowed".to_owned())?;
			physical_fields.push(CompactFieldLayout {
				name: field.name.clone(),
				header_offset: u64::try_from(header_offset)
					.map_err(|_| "compact header offset exceeds u64".to_owned())?,
				header_size: u64::try_from(size)
					.map_err(|_| "compact header field size exceeds u64".to_owned())?,
				tail: None,
			});
			continue;
		};

		seen_tail = true;
		let header_field_size = if tail.optional { 1 } else { tail.prefix_bytes };
		header_size = header_size
			.checked_add(header_field_size)
			.ok_or_else(|| "compact header size overflowed".to_owned())?;
		let payload_size = tail
			.capacity
			.checked_mul(tail.element_size)
			.ok_or_else(|| "compact tail capacity overflowed".to_owned())?;
		let maximum_bytes = if tail.optional {
			tail.prefix_bytes
				.checked_add(payload_size)
				.ok_or_else(|| "optional compact tail size overflowed".to_owned())?
		} else {
			payload_size
		};
		maximum_tail_size = maximum_tail_size
			.checked_add(maximum_bytes)
			.ok_or_else(|| "compact maximum size overflowed".to_owned())?;
		let field_alignment = if tail.optional {
			greatest_common_divisor(tail.prefix_bytes, tail.element_size)
		} else {
			tail.element_size
		};
		tail_alignment = greatest_common_divisor(tail_alignment, field_alignment);
		physical_fields.push(CompactFieldLayout {
			name: field.name.clone(),
			header_offset: u64::try_from(header_offset)
				.map_err(|_| "compact header offset exceeds u64".to_owned())?,
			header_size: u64::try_from(header_field_size)
				.map_err(|_| "compact header field size exceeds u64".to_owned())?,
			tail: Some(CompactTailLayout {
				index: tail_index,
				kind: tail.kind,
				optional: tail.optional,
				prefix_bytes: u8::try_from(tail.prefix_bytes)
					.map_err(|_| "compact prefix width exceeds u8".to_owned())?,
				capacity: u64::try_from(tail.capacity)
					.map_err(|_| "compact capacity exceeds u64".to_owned())?,
				element_size: u64::try_from(tail.element_size)
					.map_err(|_| "compact element size exceeds u64".to_owned())?,
				maximum_bytes: u64::try_from(maximum_bytes)
					.map_err(|_| "compact tail size exceeds u64".to_owned())?,
			}),
		});
		tail_index = tail_index
			.checked_add(1)
			.ok_or_else(|| "compact tail count exceeds u32".to_owned())?;
	}

	if !seen_tail {
		return Err("compact schemas require at least one dynamic tail".to_owned());
	}
	let maximum_size = header_size
		.checked_add(maximum_tail_size)
		.ok_or_else(|| "compact maximum size overflowed".to_owned())?;
	Ok(PhysicalLayout::Compact {
		header_size: u64::try_from(header_size)
			.map_err(|_| "compact header size exceeds u64".to_owned())?,
		maximum_size: u64::try_from(maximum_size)
			.map_err(|_| "compact maximum size exceeds u64".to_owned())?,
		tail_alignment: u64::try_from(tail_alignment)
			.map_err(|_| "compact tail alignment exceeds u64".to_owned())?,
		fields: physical_fields,
	})
}

fn parse_compact_tail(
	ty: &str,
	defined_types: &BTreeMap<String, DefinedTypeSchema>,
) -> Result<Option<ParsedCompactTail>, String> {
	let parsed = WireType::parse(ty)?;
	let (optional, inner) = match parsed {
		WireType::Option(inner) => (true, *inner),
		other => (false, other),
	};
	match inner {
		WireType::String {
			capacity,
			prefix_bytes,
		} => {
			Ok(Some(ParsedCompactTail {
				kind: CompactTailKind::String,
				optional,
				prefix_bytes,
				capacity,
				element_size: 1,
			}))
		}
		WireType::Vec {
			element,
			capacity,
			prefix_bytes,
		} => {
			let is_string = matches!(*element, WireType::String { .. });
			if optional && is_string {
				return Err(format!(
					"optional compact vectors cannot contain string elements in `{ty}`"
				));
			}
			if !is_string && element.contains_dynamic_compact() {
				return Err(format!(
					"compact vector element `{}` contains a nested dynamic type",
					element.canonical_wire_string()
				));
			}
			let element_size = element.fixed_size(defined_types).ok_or_else(|| {
				format!(
					"unsupported compact vector element `{}`",
					element.canonical_wire_string()
				)
			})?;
			Ok(Some(ParsedCompactTail {
				kind: CompactTailKind::Vector,
				optional,
				prefix_bytes,
				capacity,
				element_size,
			}))
		}
		other if optional && other.contains_dynamic_compact() => {
			Err(format!("nested dynamic compact type `{ty}` is unsupported"))
		}
		_ => Ok(None),
	}
}

const fn greatest_common_divisor(mut left: usize, mut right: usize) -> usize {
	while right != 0 {
		let remainder = left % right;
		left = right;
		right = remainder;
	}
	left
}

/// Build the data-only schema seen by an attribute macro before envelope fields
/// are injected, without user-defined types.
pub fn data_schema(item: &syn::ItemStruct, layout: LayoutKind) -> Result<DataSchema, String> {
	data_schema_with_defined(item, layout, &BTreeMap::new())
}

/// Build the data-only schema seen by an attribute macro before envelope fields
/// are injected, resolving user-defined `PinaPod` types against `defined_types`.
pub fn data_schema_with_defined(
	item: &syn::ItemStruct,
	layout: LayoutKind,
	defined_types: &BTreeMap<String, DefinedTypeSchema>,
) -> Result<DataSchema, String> {
	let syn::Fields::Named(fields) = &item.fields else {
		return Err(format!("{} must have named fields", item.ident));
	};
	let fields = fields
		.named
		.iter()
		.map(|field| {
			let name = field
				.ident
				.as_ref()
				.ok_or_else(|| format!("{} contains an unnamed field", item.ident))?
				.to_string();
			Ok(FieldSchema {
				name,
				rust_type: canonical_type(&field.ty),
			})
		})
		.collect::<Result<Vec<_>, String>>()?;

	DataSchema::try_new_with_defined(layout, fields, defined_types)
}

fn canonical_generic_argument(argument: &syn::GenericArgument) -> String {
	match argument {
		syn::GenericArgument::Type(ty) => canonical_type(ty),
		syn::GenericArgument::Const(expression) => canonical_const(expression),
		syn::GenericArgument::Lifetime(lifetime) => lifetime.ident.to_string(),
		other => other.to_token_stream().to_string().replace(' ', ""),
	}
}

fn canonical_const(expression: &syn::Expr) -> String {
	match expression {
		syn::Expr::Lit(syn::ExprLit {
			lit: syn::Lit::Int(value),
			..
		}) => value.base10_digits().to_owned(),
		other => other.to_token_stream().to_string().replace(' ', ""),
	}
}

fn hash_json(value: &impl Serialize) -> String {
	let encoded = serde_json::to_vec(value)
		.unwrap_or_else(|error| panic!("serializing Pina ABI model failed: {error}"));
	sha256_bytes(encoded)
}

fn hex(bytes: &[u8]) -> String {
	const DIGITS: &[u8; 16] = b"0123456789abcdef";
	let mut output = String::with_capacity(bytes.len() * 2);
	for byte in bytes {
		output.push(char::from(DIGITS[usize::from(byte >> 4)]));
		output.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
	}
	output
}

fn unhex(value: &str) -> Result<Vec<u8>, String> {
	if !value.len().is_multiple_of(2) {
		return Err(format!("hex value `{value}` has an odd number of digits"));
	}
	value
		.as_bytes()
		.as_chunks::<2>()
		.0
		.iter()
		.map(|pair| {
			let high = hex_digit(pair[0]).ok_or_else(|| format!("invalid hex value `{value}`"))?;
			let low = hex_digit(pair[1]).ok_or_else(|| format!("invalid hex value `{value}`"))?;
			Ok((high << 4) | low)
		})
		.collect()
}

const fn hex_digit(byte: u8) -> Option<u8> {
	match byte {
		b'0'..=b'9' => Some(byte - b'0'),
		b'a'..=b'f' => Some(byte - b'a' + 10),
		b'A'..=b'F' => Some(byte - b'A' + 10),
		_ => None,
	}
}

/// Which ABI document a schema or fixture describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AbiDocument {
	/// `migrations/manifest.json`.
	Manifest,
	/// `migrations/publications.json`.
	Publications,
}

impl AbiDocument {
	/// Every document kind.
	pub const ALL: [Self; 2] = [Self::Manifest, Self::Publications];

	/// Stable file name for this document's schema artifact.
	#[must_use]
	pub const fn schema_file_name(self) -> &'static str {
		match self {
			Self::Manifest => "manifest.schema.json",
			Self::Publications => "publications.schema.json",
		}
	}

	/// Stable `--document` spelling.
	#[must_use]
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::Manifest => "manifest",
			Self::Publications => "publications",
		}
	}

	/// Human-readable name used in diagnostics.
	#[must_use]
	pub const fn label(self) -> &'static str {
		match self {
			Self::Manifest => "migration manifest",
			Self::Publications => "publication ledger",
		}
	}

	/// Parse the `--document` spelling.
	#[must_use]
	pub fn parse(value: &str) -> Option<Self> {
		match value {
			"manifest" => Some(Self::Manifest),
			"publications" => Some(Self::Publications),
			_ => None,
		}
	}
}

/// Generate the JSON Schema for one ABI document.
#[cfg(feature = "schema")]
pub fn document_schema(kind: AbiDocument) -> serde_json::Value {
	match kind {
		AbiDocument::Manifest => serde_json::to_value(schemars::schema_for!(MigrationManifest)),
		AbiDocument::Publications => serde_json::to_value(schemars::schema_for!(PublicationLedger)),
	}
	.unwrap_or_else(|error| panic!("serializing Pina ABI schema failed: {error}"))
}

/// Permanent versioned URL for one document's schema.
#[must_use]
pub fn schema_url(kind: AbiDocument, version: &str) -> String {
	format!(
		"https://pina-rs.github.io/pina/abi/schemas/{version}/{}",
		kind.schema_file_name()
	)
}

/// Render one document's schema as canonical pretty-printed JSON with `$id`.
#[cfg(feature = "schema")]
pub fn render_document_schema(kind: AbiDocument) -> Result<String, String> {
	let mut schema = document_schema(kind);
	if let Some(object) = schema.as_object_mut() {
		object.insert(
			"$id".to_owned(),
			serde_json::Value::from(schema_url(kind, ABI_VERSION)),
		);
	}
	let mut encoded = serde_json::to_string_pretty(&schema)
		.map_err(|error| format!("could not encode ABI schema: {error}"))?;
	encoded.push('\n');
	Ok(encoded)
}

/// Checked-in Draft 2020-12 JSON Schema for the current ABI version of `kind`.
///
/// Verified byte-for-byte against [`render_document_schema`] in tests, allowing
/// consumers like `pina_cli` to serve the exact schema without compiling
/// `schemars` into their release binary.
#[must_use]
pub const fn embedded_document_schema(kind: AbiDocument) -> &'static str {
	match kind {
		AbiDocument::Manifest => include_str!("../schemas/manifest.schema.json"),
		AbiDocument::Publications => include_str!("../schemas/publications.schema.json"),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn process_account(name: &str, optional: bool) -> ProcessAccount {
		ProcessAccount {
			name: name.to_owned(),
			writable: false,
			signer: false,
			optional,
			default_value: None,
			pda: None,
		}
	}

	fn process(accounts: Vec<ProcessAccount>) -> ProcessContract {
		ProcessContract { accounts }
	}

	fn version(schema: DataSchema, process: Option<ProcessContract>) -> SchemaVersion {
		SchemaVersion {
			schema,
			process,
			transition: None,
		}
	}

	fn fixed_schema(fields: &[(&str, &str)]) -> DataSchema {
		DataSchema::try_new(
			LayoutKind::Fixed,
			fields
				.iter()
				.map(|(name, ty)| {
					FieldSchema {
						name: (*name).to_owned(),
						rust_type: (*ty).to_owned(),
					}
				})
				.collect(),
		)
		.unwrap_or_else(|error| panic!("schema: {error}"))
	}

	fn account_manifest(schema: DataSchema) -> MigrationManifest {
		let identity = ContractIdentity::try_new(ContractKind::Account, 1, 0xAB)
			.unwrap_or_else(|error| panic!("identity: {error}"));
		let key = identity.key();
		let mut manifest = MigrationManifest::new("program".to_owned(), MigrationVersionType::U8);
		manifest.contracts.insert(
			key,
			ContractHistory {
				identity,
				rust_name: "Profile".to_owned(),
				envelope: true,
				versions: vec![version(schema, None)],
			},
		);
		manifest
	}

	#[test]
	fn identity_uses_exact_little_endian_discriminator() {
		let identity = ContractIdentity::try_new(ContractKind::Account, 2, 0x1234)
			.unwrap_or_else(|error| panic!("identity: {error}"));

		assert_eq!(identity.discriminator_hex, "3412");
		assert_eq!(identity.key(), "account:2:3412");
	}

	#[test]
	fn source_schema_is_stable_across_type_qualification() {
		let first: syn::ItemStruct = syn::parse_quote! {
			struct State { owner: pina::Address, values: pina::Vec<u64, 16> }
		};
		let second: syn::ItemStruct = syn::parse_quote! {
			struct State { owner: Address, values: Vec<u64, 16> }
		};

		assert_eq!(
			data_schema(&first, LayoutKind::Fixed),
			data_schema(&second, LayoutKind::Fixed)
		);
	}

	#[test]
	fn physical_layout_freezes_compact_headers_tails_and_alignment() {
		let item: syn::ItemStruct = syn::parse_quote! {
			struct Profile {
				authority: Address,
				name: String<8>,
				tags: Option<PodVec<u16, 3, 1>>,
			}
		};
		let schema = data_schema(&item, LayoutKind::Compact)
			.unwrap_or_else(|error| panic!("compact schema: {error}"));

		assert_eq!(
			schema.physical(),
			Ok(PhysicalLayout::Compact {
				header_size: 34,
				maximum_size: 49,
				tail_alignment: 1,
				fields: vec![
					CompactFieldLayout {
						name: "authority".to_owned(),
						header_offset: 0,
						header_size: 32,
						tail: None,
					},
					CompactFieldLayout {
						name: "name".to_owned(),
						header_offset: 32,
						header_size: 1,
						tail: Some(CompactTailLayout {
							index: 0,
							kind: CompactTailKind::String,
							optional: false,
							prefix_bytes: 1,
							capacity: 8,
							element_size: 1,
							maximum_bytes: 8,
						}),
					},
					CompactFieldLayout {
						name: "tags".to_owned(),
						header_offset: 33,
						header_size: 1,
						tail: Some(CompactTailLayout {
							index: 1,
							kind: CompactTailKind::Vector,
							optional: true,
							prefix_bytes: 1,
							capacity: 3,
							element_size: 2,
							maximum_bytes: 7,
						}),
					},
				],
			})
		);
	}

	#[test]
	fn physical_layout_rejects_shapes_the_compact_macro_cannot_generate() {
		let nested_vector: syn::ItemStruct = syn::parse_quote! {
			struct Invalid { values: Vec<Vec<u16, 2>, 3> }
		};
		let optional_strings: syn::ItemStruct = syn::parse_quote! {
			struct Invalid { values: Option<Vec<String<4>, 3>> }
		};
		let nested_option: syn::ItemStruct = syn::parse_quote! {
			struct Invalid { values: Option<Option<String<4>>> }
		};
		let restricted_element_array: syn::ItemStruct = syn::parse_quote! {
			struct Invalid { values: [char; 2], name: String<4> }
		};

		for item in [
			nested_vector,
			optional_strings,
			nested_option,
			restricted_element_array,
		] {
			assert!(data_schema(&item, LayoutKind::Compact).is_err());
		}

		let invalid_prefix: syn::ItemStruct = syn::parse_quote! {
			struct Invalid { value: PodString<4, 3> }
		};
		let overflowing_capacity: syn::ItemStruct = syn::parse_quote! {
			struct Invalid { value: String<256> }
		};
		let unsupported_primitive: syn::ItemStruct = syn::parse_quote! {
			struct Invalid { value: usize }
		};
		for item in [invalid_prefix, overflowing_capacity, unsupported_primitive] {
			assert!(data_schema(&item, LayoutKind::Fixed).is_err());
		}
	}

	#[test]
	fn process_compatibility_accepts_only_an_unchanged_prefix_and_optional_suffix() {
		let original = process(vec![process_account("authority", false)]);
		let unchanged = classify_process_transition(&original, &original).unwrap();
		assert_eq!(unchanged.kind, ProcessTransitionKind::Unchanged);

		let appended = process(vec![
			process_account("authority", false),
			process_account("referrer", true),
		]);
		let proof = classify_process_transition(&original, &appended).unwrap();
		assert_eq!(proof.kind, ProcessTransitionKind::AppendOptional);
		assert_eq!(proof.source_accounts, 1);
		assert_eq!(proof.destination_accounts, 2);

		let required = process(vec![
			process_account("authority", false),
			process_account("treasury", false),
		]);
		assert!(classify_process_transition(&original, &required).is_err());

		let mut escalated = original.clone();
		escalated.accounts[0].signer = true;
		assert!(classify_process_transition(&original, &escalated).is_err());

		let inserted = process(vec![
			process_account("referrer", true),
			process_account("authority", false),
		]);
		assert!(classify_process_transition(&original, &inserted).is_err());
	}

	#[test]
	fn process_compatibility_ignores_client_hints() {
		let original = process(vec![
			process_account("authority", false),
			process_account("config", false),
		]);
		let mut hinted = original.clone();
		hinted.accounts[0].default_value = Some("11111111111111111111111111111111".to_owned());
		hinted.accounts[1].pda = Some("config".to_owned());

		// Client hints change the recorded document equality, not its wire hash.
		assert_ne!(hinted, original);
		assert_eq!(hinted.wire_sha256(), original.wire_sha256());
		assert!(hinted.same_wire(&original));
		for (source, destination) in [(&original, &hinted), (&hinted, &original)] {
			let proof = classify_process_transition(source, destination).unwrap();
			assert_eq!(proof.kind, ProcessTransitionKind::Unchanged);
		}

		let mut appended = hinted.clone();
		appended.accounts.push(process_account("referrer", true));
		let proof = classify_process_transition(&original, &appended).unwrap();
		assert_eq!(proof.kind, ProcessTransitionKind::AppendOptional);

		// Every wire fact still breaks compatibility, hints or not.
		let wire_changes: [fn(&mut ProcessAccount); 4] = [
			|account| account.name = "admin".to_owned(),
			|account| account.writable = true,
			|account| account.signer = true,
			|account| account.optional = true,
		];
		for change in wire_changes {
			let mut changed = hinted.clone();
			change(&mut changed.accounts[0]);
			assert!(!changed.same_wire(&original));
			assert_ne!(changed.wire_sha256(), original.wire_sha256());
			assert!(classify_process_transition(&original, &changed).is_err());
		}

		let mut reordered = hinted.clone();
		reordered.accounts.reverse();
		assert!(!reordered.same_wire(&original));
		assert!(classify_process_transition(&original, &reordered).is_err());

		let mut shortened = hinted;
		shortened.accounts.pop();
		assert!(!shortened.same_wire(&original));
		assert!(classify_process_transition(&original, &shortened).is_err());
	}

	#[test]
	fn auto_policy_serializes_the_config_spelling_and_rejects_unknown_kinds() {
		let mut auto = MigrationAuto::none();
		auto.add(ContractKind::Event);
		auto.add(ContractKind::Account);

		let encoded = serde_json::to_string(&auto).unwrap();
		// BTreeSet iteration keeps the recorded policy in stable kind order.
		assert_eq!(encoded, r#"["accounts","events"]"#);
		assert_eq!(
			serde_json::from_str::<MigrationAuto>(&encoded).unwrap(),
			auto
		);
		assert_eq!(auto.to_string(), "accounts, events");
		assert!(MigrationAuto::all().contains(ContractKind::Instruction));
		assert!(MigrationAuto::none().is_empty());
		// `removed_since` reports the kinds the later policy dropped.
		assert_eq!(
			auto.removed_since(&MigrationAuto::all()),
			vec![ContractKind::Instruction]
		);
		assert!(MigrationAuto::all().removed_since(&auto).is_empty());

		let unknown = serde_json::from_str::<MigrationAuto>(r#"["states"]"#).unwrap_err();
		assert!(
			unknown
				.to_string()
				.contains("unknown migration kind `states`")
		);
		let duplicate =
			serde_json::from_str::<MigrationAuto>(r#"["accounts","accounts"]"#).unwrap_err();
		assert!(duplicate.to_string().contains("duplicate migration kind"));

		for kind in ContractKind::ALL {
			assert_eq!(
				ContractKind::from_config_name(kind.config_name()),
				Some(kind)
			);
			// The manifest keeps the singular identity spelling.
			assert_ne!(kind.config_name(), kind.as_str());
		}
		assert_eq!(ContractKind::from_config_name("account"), None);
	}

	#[test]
	fn manifest_round_trips_and_stores_no_derivations() {
		let manifest = account_manifest(fixed_schema(&[("value", "u64")]));

		let encoded = encode_manifest(&manifest).unwrap_or_else(|error| panic!("encode: {error}"));
		let text = String::from_utf8(encoded.clone()).unwrap();

		// The stored document keeps facts only.
		assert!(text.contains("\"abiVersion\""));
		assert!(!text.contains("physical"));
		assert!(!text.contains("schemaSha256"));
		assert!(!text.contains("processSha256"));
		// The wire format is implied by `abiVersion`, the identity is the key,
		// an enveloped history does not spell out its default, and version
		// zero has no transition to record.
		assert!(!text.contains("codec"));
		assert!(!text.contains("identity"));
		assert!(!text.contains("envelope"));
		assert!(!text.contains("transition"));
		assert_eq!(
			decode_manifest(&encoded).unwrap_or_else(|error| panic!("decode: {error}")),
			manifest
		);
	}

	#[test]
	fn manifest_version_zero_cannot_carry_a_transition() {
		let mut manifest = account_manifest(fixed_schema(&[("value", "u64")]));
		let key = manifest.contracts.keys().next().cloned().unwrap();
		let history = manifest.contracts.get_mut(&key).unwrap();
		history.versions[0].transition = Some(Transition {
			mode: TransitionMode::Automatic,
			renames: Vec::new(),
			implementation_sha256: None,
		});

		assert!(
			manifest
				.validate()
				.unwrap_err()
				.contains("version zero cannot have a transition")
		);
	}

	#[test]
	fn manifest_requires_a_transition_for_every_later_version() {
		let schema = fixed_schema(&[("value", "u64")]);
		let identity = ContractIdentity::try_new(ContractKind::Account, 1, 0xAB).unwrap();
		let key = identity.key();
		let manifest = MigrationManifest {
			abi_version: ABI_VERSION.to_owned(),
			program_id: "program".to_owned(),
			version_type: MigrationVersionType::U8,
			auto: MigrationAuto::none(),
			defined_types: BTreeMap::new(),
			contracts: BTreeMap::from([(
				key,
				ContractHistory {
					identity,
					rust_name: "Profile".to_owned(),
					envelope: true,
					versions: vec![version(schema.clone(), None), version(schema, None)],
				},
			)]),
		};

		assert!(
			manifest
				.validate()
				.unwrap_err()
				.contains("has no adjacent transition")
		);
	}

	#[test]
	fn version_numbers_are_positions_and_hashes_are_derived() {
		let schema = fixed_schema(&[("value", "u64")]);
		let history = ContractHistory {
			identity: ContractIdentity::try_new(ContractKind::Account, 1, 0xAB).unwrap(),
			rust_name: "Profile".to_owned(),
			envelope: true,
			versions: vec![version(schema.clone(), None)],
		};

		assert_eq!(history.current_version(), Some(0));
		assert_eq!(
			history.version(0).map(SchemaVersion::schema_sha256),
			Some(schema.sha256())
		);
		assert_eq!(history.version(1), None);
		assert_eq!(history.current(), history.version(0));
	}

	#[test]
	fn instruction_and_event_histories_reject_compact_layouts() {
		let item: syn::ItemStruct = syn::parse_quote! {
			struct Payload { name: String<8> }
		};
		let schema = data_schema(&item, LayoutKind::Compact)
			.unwrap_or_else(|error| panic!("compact schema: {error}"));

		for kind in [ContractKind::Instruction, ContractKind::Event] {
			let identity = ContractIdentity::try_new(kind, 1, 1)
				.unwrap_or_else(|error| panic!("identity: {error}"));
			let mut entry = version(schema.clone(), None);
			if kind == ContractKind::Instruction {
				entry.process = Some(process(vec![process_account("authority", false)]));
			}
			let history = ContractHistory {
				identity,
				rust_name: "Payload".to_owned(),
				envelope: true,
				versions: vec![entry],
			};

			assert!(
				history.validate(MigrationVersionType::U8).is_err(),
				"{kind} contracts must use fixed layouts"
			);
		}
	}

	#[test]
	fn instruction_versions_require_a_process_contract() {
		let history = ContractHistory {
			identity: ContractIdentity::try_new(ContractKind::Instruction, 1, 1).unwrap(),
			rust_name: "Transfer".to_owned(),
			envelope: true,
			versions: vec![version(fixed_schema(&[("amount", "u64")]), None)],
		};

		assert!(
			history
				.validate(MigrationVersionType::U8)
				.unwrap_err()
				.contains("is missing its process contract")
		);
	}

	/// Re-file the manifest's only contract under `key` and try to decode it.
	fn decode_with_key(key: &str) -> Result<MigrationManifest, String> {
		let mut value =
			serde_json::to_value(account_manifest(fixed_schema(&[("value", "u64")]))).unwrap();
		let contracts = value
			.get_mut("contracts")
			.and_then(|contracts| contracts.as_object_mut())
			.unwrap();
		let (_, history) = contracts.remove_entry("account:1:ab").unwrap();
		contracts.insert(key.to_owned(), history);
		decode_manifest(&serde_json::to_vec(&value).unwrap())
	}

	#[test]
	fn manifest_rejects_path_traversal_in_contract_keys() {
		// The key is interpolated into
		// `migrations/transitions/account_1_ab/../../../evil/v0_to_v1.rs`, so a
		// tampered key would otherwise give the manifest a file-write primitive
		// outside the migrations directory.
		let error = decode_with_key("account:1:ab/../../../evil").unwrap_err();
		assert!(error.contains("invalid hex value"), "{error}");
	}

	#[test]
	fn manifest_rejects_noncanonical_contract_keys() {
		for key in [
			"account:1:AB",
			"account:01:ab",
			"account:+1:ab",
			"accounts:1:ab",
			"account:1",
			"account:1:ab:extra",
		] {
			assert!(decode_with_key(key).is_err(), "`{key}` must be rejected");
		}
	}

	#[test]
	fn manifest_rejects_contract_key_width_mismatches() {
		for key in [
			"account:1:a",
			"account:2:ab",
			"account:0:",
			"account:3:abcdef",
		] {
			assert!(decode_with_key(key).is_err(), "`{key}` must be rejected");
		}
	}

	#[test]
	fn contract_keys_round_trip_through_identities() {
		for (kind, bytes, value) in [
			(ContractKind::Account, 1, 0x02),
			(ContractKind::Instruction, 2, 0x1234),
			(ContractKind::Event, 8, u64::MAX),
		] {
			let identity = ContractIdentity::try_new(kind, bytes, value).unwrap();
			assert_eq!(
				ContractIdentity::from_key(&identity.key()),
				Ok(identity.clone())
			);
			assert_eq!(identity.discriminator_value(), Ok(value));
		}
		for kind in ContractKind::ALL {
			assert_eq!(ContractKind::from_name(kind.as_str()), Some(kind));
		}
		assert_eq!(ContractKind::from_name("accounts"), None);
	}

	#[test]
	fn a_decoded_manifest_derives_every_identity_from_its_key() {
		let manifest = account_manifest(fixed_schema(&[("value", "u64")]));
		let encoded = encode_manifest(&manifest).unwrap();
		let text = String::from_utf8(encoded.clone()).unwrap();

		// The identity is stored once, as the key.
		assert!(!text.contains("identity"));
		assert!(!text.contains("discriminatorHex"));
		let decoded = decode_manifest(&encoded).unwrap();
		assert_eq!(
			decoded.contracts["account:1:ab"].identity,
			ContractIdentity::try_new(ContractKind::Account, 1, 0xAB).unwrap()
		);

		// A history read on its own has no key, so it holds a placeholder that
		// can never validate.
		let history = serde_json::to_value(&manifest.contracts["account:1:ab"]).unwrap();
		let orphan: ContractHistory = serde_json::from_value(history).unwrap();
		assert!(orphan.validate(MigrationVersionType::U8).is_err());
	}

	#[test]
	fn transition_validates_renames_against_neighbouring_fields() {
		let schema = fixed_schema(&[("value", "u64")]);
		let identity = ContractIdentity::try_new(ContractKind::Account, 1, 0xAB).unwrap();
		let key = identity.key();
		let mut second = version(schema.clone(), None);
		second.transition = Some(Transition {
			mode: TransitionMode::Automatic,
			renames: vec![RenameMapping {
				from: "missing".to_owned(),
				to: "value".to_owned(),
			}],
			implementation_sha256: None,
		});
		let manifest = MigrationManifest {
			abi_version: ABI_VERSION.to_owned(),
			program_id: "program".to_owned(),
			version_type: MigrationVersionType::U8,
			auto: MigrationAuto::none(),
			defined_types: BTreeMap::new(),
			contracts: BTreeMap::from([(
				key,
				ContractHistory {
					identity,
					rust_name: "Profile".to_owned(),
					envelope: true,
					versions: vec![version(schema, None), second],
				},
			)]),
		};

		assert!(
			manifest
				.validate()
				.unwrap_err()
				.contains("renames unknown source field")
		);
	}

	#[test]
	fn instruction_process_transition_rejects_a_breaking_change() {
		let schema = fixed_schema(&[("amount", "u64")]);
		let identity = ContractIdentity::try_new(ContractKind::Instruction, 1, 4).unwrap();
		let key = identity.key();
		let original = process(vec![process_account("authority", false)]);
		let changed = process(vec![
			process_account("treasury", false),
			process_account("authority", false),
		]);
		let mut second = version(schema.clone(), Some(changed.clone()));
		second.transition = Some(Transition {
			mode: TransitionMode::Automatic,
			renames: Vec::new(),
			implementation_sha256: None,
		});
		let manifest = MigrationManifest {
			abi_version: ABI_VERSION.to_owned(),
			program_id: "program".to_owned(),
			version_type: MigrationVersionType::U8,
			auto: MigrationAuto::none(),
			defined_types: BTreeMap::new(),
			contracts: BTreeMap::from([(
				key,
				ContractHistory {
					identity,
					rust_name: "Transfer".to_owned(),
					envelope: true,
					versions: vec![version(schema, Some(original)), second],
				},
			)]),
		};

		assert!(
			manifest
				.validate()
				.unwrap_err()
				.contains("process is breaking")
		);
	}

	#[test]
	fn process_proof_is_derived_for_an_appended_optional_slot() {
		let schema = fixed_schema(&[("amount", "u64")]);
		let original = process(vec![process_account("authority", false)]);
		let appended = process(vec![
			process_account("authority", false),
			process_account("referrer", true),
		]);
		let mut second = version(schema.clone(), Some(appended));
		second.transition = Some(Transition {
			mode: TransitionMode::Automatic,
			renames: Vec::new(),
			implementation_sha256: None,
		});
		let history = ContractHistory {
			identity: ContractIdentity::try_new(ContractKind::Instruction, 1, 4).unwrap(),
			rust_name: "Transfer".to_owned(),
			envelope: true,
			versions: vec![version(schema, Some(original)), second],
		};

		assert_eq!(history.validate(MigrationVersionType::U8), Ok(()));
		let proof = history
			.process_transition_into(1)
			.unwrap_or_else(|error| panic!("proof: {error}"))
			.unwrap_or_else(|| panic!("proof must exist"));
		assert_eq!(proof.kind, ProcessTransitionKind::AppendOptional);
		assert_eq!(proof.source_accounts, 1);
		assert_eq!(proof.destination_accounts, 2);
	}

	fn pins(count: usize) -> Vec<PublishedSchema> {
		(0..count)
			.map(|version| {
				PublishedSchema {
					schema_sha256: "c".repeat(64),
					process_sha256: None,
					process_accounts: None,
					transition_sha256: (version > 0).then(|| "d".repeat(64)),
				}
			})
			.collect()
	}

	fn receipt(executable: char, published_version: u32) -> PublicationReceipt {
		PublicationReceipt {
			rpc_url: "https://api.devnet.solana.com".to_owned(),
			executable_sha256: executable.to_string().repeat(64),
			freezes: true,
			versions: BTreeMap::from([("account:1:00".to_owned(), published_version)]),
			abandoned: false,
			environment: None,
		}
	}

	#[test]
	fn wire_types_collapse_only_true_respellings() {
		for (spelling, wire) in [
			("PodU64", "u64"),
			(" PodBool ", "bool"),
			("PodI16", "i16"),
			("PodU16", "u16"),
			("PodU32", "u32"),
			("PodI32", "i32"),
			("PodI64", "i64"),
			("PodU128", "u128"),
			("PodI128", "i128"),
			("Address", "Address"),
			("Pubkey", "Address"),
			("[PodU64; 4]", "[u64; 4]"),
			("[Pubkey; 2]", "[Address; 2]"),
			("Option<PodU32>", "Option<u32>"),
			("PodOption<PodU32>", "Option<u32>"),
			("PodString<32>", "String<32>"),
			("PodString<32, 1>", "String<32>"),
			("PodString<300, 2>", "String<300, 2>"),
			("PodVec<PodU16, 8>", "Vec<u16, 8>"),
			("PodVec<u8, 512, 2>", "Vec<u8, 512>"),
			("PodVec<Pubkey, 4, 1>", "Vec<Address, 4, 1>"),
			("FixedU64<U16>", "FixedU64<U16>"),
			("f64", "f64"),
			("Unknown", "Unknown"),
		] {
			assert_eq!(wire_type(spelling), wire, "{spelling}");
		}
		// Different readings of the same width never collapse.
		assert_ne!(wire_type("u64"), wire_type("i64"));
		assert_ne!(wire_type("u32"), wire_type("f32"));
		// `Address` remains distinct from raw `[u8; 32]` so client semantics cannot silently drift.
		assert_ne!(wire_type("Address"), wire_type("[u8; 32]"));
		// Hostile nesting stops at the depth bound instead of recursing on.
		let deep = format!("{}u8{}", "Option<".repeat(40), ">".repeat(40));
		assert_eq!(wire_type(&deep), deep);

		let schema = |fields: &[(&str, &str)]| fixed_schema(fields);
		let recorded = schema(&[("owner", "Address"), ("value", "u64")]);
		assert!(recorded.same_wire(&schema(&[("owner", "Pubkey"), ("value", "PodU64")])));
		assert!(!recorded.same_wire(&schema(&[("owner", "[u8; 32]"), ("value", "PodU64")])));
		assert!(!recorded.same_wire(&schema(&[("owner", "Address"), ("value", "i64")])));
		assert!(!recorded.same_wire(&schema(&[("owner", "Address"), ("amount", "u64")])));
		assert!(!recorded.same_wire(&schema(&[("owner", "Address")])));
		let compact = DataSchema {
			layout: LayoutKind::Compact,
			fields: recorded.fields.clone(),
		};
		assert!(!recorded.same_wire(&compact));
	}

	#[test]
	fn publication_ledger_rejects_pre_0_22_ledgers_and_non_freezing_does_not_freeze() {
		let old_ledger = serde_json::json!({
			"abiVersion": "0.21",
			"receipts": [],
		});
		let error =
			decode_publication_ledger(&serde_json::to_vec(&old_ledger).unwrap()).unwrap_err();
		assert!(error.contains("predates"), "{error}");

		// A non-freezing receipt (e.g. devnet/localnet) does not require `frozen`
		// pins and does not freeze versions.
		let mut devnet = receipt('a', 0);
		devnet.freezes = false;
		let ledger = PublicationLedger {
			abi_version: ABI_VERSION.to_owned(),
			frozen: BTreeMap::new(),
			receipts: vec![devnet],
			pending: Some(PendingPublication {
				cluster: "localnet".to_owned(),
				rpc_url: "http://127.0.0.1:8899".to_owned(),
				executable_sha256: "b".repeat(64),
				freezes: false,
				versions: BTreeMap::from([("account:1:00".to_owned(), 1)]),
				pins: BTreeMap::new(),
				buffer_address: None,
				environment: Some("devnet".to_owned()),
			}),
		};
		assert_eq!(ledger.validate(), Ok(()));
		assert!(!ledger.ever_published("account:1:00", 0));
		assert!(!ledger.version_is_frozen("account:1:00", 0));
		assert_eq!(ledger.frozen_pin("account:1:00", 0), None);
		assert_eq!(ledger.highest_frozen_version("account:1:00"), None);

		// A non-freezing pending publication must not carry `pins`.
		let mut bad_pending = ledger;
		bad_pending
			.pending
			.as_mut()
			.unwrap()
			.pins
			.insert("account:1:00".to_owned(), pins(2));
		assert!(
			bad_pending
				.validate()
				.unwrap_err()
				.contains("must not carry `pins`")
		);
	}

	/// The `create` flags parse exactly the spellings the manifest displays.
	#[test]
	fn policies_parse_the_spellings_they_display() {
		for version_type in [
			MigrationVersionType::U8,
			MigrationVersionType::U16,
			MigrationVersionType::U32,
		] {
			assert_eq!(version_type.to_string().parse(), Ok(version_type));
		}
		let error = "u64".parse::<MigrationVersionType>().unwrap_err();
		assert!(error.contains("`u8`, `u16`, or `u32`"), "{error}");

		for text in ["true", "all"] {
			assert_eq!(text.parse(), Ok(MigrationAuto::all()));
		}
		for text in ["false", "none", " none "] {
			assert_eq!(text.parse(), Ok(MigrationAuto::none()));
		}
		let staged = "accounts, events".parse::<MigrationAuto>();
		let staged = staged.unwrap_or_else(|error| panic!("staged policy: {error}"));
		assert!(staged.contains(ContractKind::Account) && staged.contains(ContractKind::Event));
		assert!(!staged.contains(ContractKind::Instruction));
		assert_eq!(staged.to_string().parse(), Ok(staged));

		let unknown = "accounts,states".parse::<MigrationAuto>().unwrap_err();
		assert!(
			unknown.contains("unknown migration kind `states`"),
			"{unknown}"
		);
		let duplicate = "events,events".parse::<MigrationAuto>().unwrap_err();
		assert!(
			duplicate.contains("duplicate migration kind"),
			"{duplicate}"
		);
	}

	#[test]
	fn publication_ledger_tracks_published_versions() {
		let ledger = PublicationLedger {
			abi_version: ABI_VERSION.to_owned(),
			frozen: BTreeMap::from([("account:1:00".to_owned(), pins(2))]),
			receipts: vec![receipt('a', 0), receipt('b', 1)],
			pending: None,
		};

		assert_eq!(ledger.validate(), Ok(()));
		assert!(ledger.ever_published("account:1:00", 0));
		assert!(ledger.ever_published("account:1:00", 1));
		assert!(!ledger.ever_published("account:1:00", 2));
		assert!(!ledger.ever_published("account:1:01", 0));
		assert_eq!(ledger.receipts[1].versions["account:1:00"], 1);
		assert_eq!(ledger.highest_frozen_version("account:1:00"), Some(1));
		assert!(ledger.frozen_pin("account:1:00", 1).is_some());
		assert!(ledger.frozen_pin("account:1:00", 2).is_none());

		let mut pending = ledger.clone();
		pending.pending = Some(PendingPublication {
			cluster: "mainnet-beta".to_owned(),
			rpc_url: "https://api.mainnet-beta.solana.com".to_owned(),
			executable_sha256: "e".repeat(64),
			freezes: true,
			versions: BTreeMap::from([("account:1:00".to_owned(), 2)]),
			pins: BTreeMap::from([("account:1:00".to_owned(), pins(3))]),
			buffer_address: Some("Buf1111111111111111111111111111111111111111".to_owned()),
			environment: Some("mainnet".to_owned()),
		});
		assert_eq!(pending.validate(), Ok(()));
		assert!(pending.version_is_frozen("account:1:00", 2));
		assert!(!pending.version_is_frozen("account:1:00", 3));
		assert!(!pending.ever_published("account:1:00", 2));
		assert_eq!(pending.highest_frozen_version("account:1:00"), Some(2));
		assert!(pending.frozen_pin("account:1:00", 2).is_some());
	}

	#[test]
	fn publication_ledger_rejects_version_regression() {
		let ledger = PublicationLedger {
			abi_version: ABI_VERSION.to_owned(),
			frozen: BTreeMap::from([("account:1:00".to_owned(), pins(2))]),
			receipts: vec![receipt('a', 1), receipt('b', 0)],
			pending: None,
		};

		assert!(ledger.validate().unwrap_err().contains("regresses"));
	}

	#[test]
	fn publication_records_must_be_well_formed() {
		let expect = |frozen: BTreeMap<String, Vec<PublishedSchema>>,
		              receipt: PublicationReceipt,
		              expected: &str| {
			let ledger = PublicationLedger {
				abi_version: ABI_VERSION.to_owned(),
				frozen,
				receipts: vec![receipt],
				pending: None,
			};
			let error = ledger.validate().unwrap_err();
			assert!(
				error.contains(expected),
				"expected `{expected}`, got: {error}"
			);
		};
		let one_frozen = || BTreeMap::from([("account:1:00".to_owned(), pins(1))]);

		let mut bad_executable = receipt('a', 0);
		bad_executable.executable_sha256 = "not a hash".to_owned();
		expect(one_frozen(), bad_executable, "invalid executable hash");

		let mut bad_rpc = receipt('a', 0);
		bad_rpc.rpc_url = "https://rpc\n".to_owned();
		expect(one_frozen(), bad_rpc, "invalid RPC URL");

		let mut empty = receipt('a', 0);
		empty.versions.clear();
		expect(BTreeMap::new(), empty, "names no contracts");

		let mut bad_key = receipt('a', 0);
		bad_key.versions = BTreeMap::from([(String::new(), 0)]);
		expect(BTreeMap::new(), bad_key, "invalid contract identity");

		expect(
			BTreeMap::from([("account:1:00".to_owned(), pins(0))]),
			receipt('a', 0),
			"pins no versions for `account:1:00`",
		);

		expect(BTreeMap::new(), receipt('a', 0), "is missing from `frozen`");

		expect(
			one_frozen(),
			receipt('a', 1),
			"but `frozen` only pins 1 version(s)",
		);

		expect(
			BTreeMap::from([("account:1:00".to_owned(), pins(2))]),
			receipt('a', 0),
			"do not match the highest freezing receipt version",
		);

		let mut bad_schema = pins(1);
		bad_schema[0].schema_sha256 = "x".to_owned();
		expect(
			BTreeMap::from([("account:1:00".to_owned(), bad_schema)]),
			receipt('a', 0),
			"invalid schema hash",
		);

		let mut unpaired_process = pins(1);
		unpaired_process[0].process_sha256 = Some("b".repeat(64));
		expect(
			BTreeMap::from([("account:1:00".to_owned(), unpaired_process)]),
			receipt('a', 0),
			"must specify both `processSha256` and `processAccounts`",
		);

		let mut bad_process = pins(1);
		bad_process[0].process_sha256 = Some("x".to_owned());
		bad_process[0].process_accounts = Some(1);
		expect(
			BTreeMap::from([("account:1:00".to_owned(), bad_process)]),
			receipt('a', 0),
			"invalid process hash",
		);

		let base_process = ProcessContract {
			accounts: vec![ProcessAccount {
				name: "authority".to_owned(),
				writable: false,
				signer: true,
				optional: false,
				default_value: None,
				pda: None,
			}],
		};
		let mut extended_process = base_process.clone();
		extended_process.accounts.push(ProcessAccount {
			name: "referrer".to_owned(),
			writable: false,
			signer: false,
			optional: true,
			default_value: None,
			pda: None,
		});
		let mut bad_required = base_process.clone();
		bad_required.accounts.push(ProcessAccount {
			name: "extra".to_owned(),
			writable: false,
			signer: false,
			optional: false,
			default_value: None,
			pda: None,
		});
		let base_pin = PublishedSchema {
			schema_sha256: "c".repeat(64),
			process_sha256: Some(base_process.wire_sha256()),
			process_accounts: Some(1),
			transition_sha256: None,
		};
		let extended_pin = PublishedSchema {
			schema_sha256: "c".repeat(64),
			process_sha256: Some(extended_process.wire_sha256()),
			process_accounts: Some(2),
			transition_sha256: None,
		};
		assert!(base_pin.matches_process(Some(&base_process)));
		assert!(base_pin.matches_process(Some(&extended_process)));
		assert!(!base_pin.matches_process(Some(&bad_required)));
		assert!(!base_pin.matches_process(None));
		assert!(extended_pin.is_compatible_extension_of(&base_pin));
		assert!(!base_pin.is_compatible_extension_of(&extended_pin));
		assert!(pins(1)[0].matches_process(None));
		assert!(!pins(1)[0].matches_process(Some(&base_process)));

		let mut bad_transition = pins(2);
		bad_transition[1].transition_sha256 = Some("x".to_owned());
		expect(
			BTreeMap::from([("account:1:00".to_owned(), bad_transition)]),
			receipt('a', 1),
			"invalid transition hash",
		);

		let mut entering_zero = pins(1);
		entering_zero[0].transition_sha256 = Some("d".repeat(64));
		expect(
			BTreeMap::from([("account:1:00".to_owned(), entering_zero)]),
			receipt('a', 0),
			"entering version zero",
		);

		// Pending publication validation checks.
		let ledger = PublicationLedger {
			abi_version: ABI_VERSION.to_owned(),
			frozen: BTreeMap::new(),
			receipts: Vec::new(),
			pending: Some(PendingPublication {
				cluster: "devnet".to_owned(),
				rpc_url: String::new(),
				executable_sha256: "a".repeat(64),
				freezes: true,
				versions: BTreeMap::from([("account:1:00".to_owned(), 0)]),
				pins: BTreeMap::from([("account:1:00".to_owned(), pins(1))]),
				buffer_address: None,
				environment: None,
			}),
		};
		assert!(
			ledger
				.validate()
				.unwrap_err()
				.contains("pending publication contains an invalid RPC URL")
		);

		let mut bad_env_receipt = receipt('a', 0);
		bad_env_receipt.environment = Some(String::new());
		expect(one_frozen(), bad_env_receipt, "invalid `environment` value");

		let mut ctrl_env_receipt = receipt('a', 0);
		ctrl_env_receipt.environment = Some("main\nnet".to_owned());
		expect(
			one_frozen(),
			ctrl_env_receipt,
			"invalid `environment` value",
		);

		// Pending freezing publication without matching pins or contradicting frozen pins fails.
		let missing_pins = PublicationLedger {
			abi_version: ABI_VERSION.to_owned(),
			frozen: BTreeMap::new(),
			receipts: Vec::new(),
			pending: Some(PendingPublication {
				cluster: "mainnet-beta".to_owned(),
				rpc_url: "https://api.mainnet-beta.solana.com".to_owned(),
				executable_sha256: "a".repeat(64),
				freezes: true,
				versions: BTreeMap::from([("account:1:00".to_owned(), 0)]),
				pins: BTreeMap::new(),
				buffer_address: None,
				environment: None,
			}),
		};
		assert!(
			missing_pins
				.validate()
				.unwrap_err()
				.contains("without `pins`")
		);

		let mut bad_buffer = missing_pins.clone();
		bad_buffer.pending.as_mut().unwrap().buffer_address = Some(String::new());
		assert!(
			bad_buffer
				.validate()
				.unwrap_err()
				.contains("invalid `bufferAddress` value")
		);

		let mut bad_pending_env = missing_pins;
		bad_pending_env.pending.as_mut().unwrap().environment = Some("bad\x00env".to_owned());
		assert!(
			bad_pending_env
				.validate()
				.unwrap_err()
				.contains("invalid `environment` value")
		);

		let mut contradicting_pins = pins(2);
		contradicting_pins[0].schema_sha256 = "f".repeat(64);
		let contradicting = PublicationLedger {
			abi_version: ABI_VERSION.to_owned(),
			frozen: one_frozen(),
			receipts: vec![receipt('a', 0)],
			pending: Some(PendingPublication {
				cluster: "mainnet-beta".to_owned(),
				rpc_url: "https://api.mainnet-beta.solana.com".to_owned(),
				executable_sha256: "e".repeat(64),
				freezes: true,
				versions: BTreeMap::from([("account:1:00".to_owned(), 1)]),
				pins: BTreeMap::from([("account:1:00".to_owned(), contradicting_pins)]),
				buffer_address: None,
				environment: None,
			}),
		};
		assert!(
			contradicting
				.validate()
				.unwrap_err()
				.contains("contradict already frozen pins")
		);
	}

	#[test]
	fn document_decoder_rejects_missing_and_future_versions() {
		assert!(
			decode_manifest(br#"{"contracts":{}}"#)
				.unwrap_err()
				.contains("abiVersion")
		);
		let future = r#"{"abiVersion":"9.9","programId":"p","versionType":"u8","contracts":{}}"#;
		assert!(
			decode_manifest(future.as_bytes())
				.unwrap_err()
				.contains("supports")
		);
	}

	#[test]
	fn current_manifest_rejects_unknown_fields() {
		let mut value =
			serde_json::to_value(account_manifest(fixed_schema(&[("value", "u64")]))).unwrap();
		value
			.as_object_mut()
			.unwrap()
			.insert("injected".to_owned(), serde_json::Value::Bool(true));

		assert!(decode_manifest(&serde_json::to_vec(&value).unwrap()).is_err());
	}

	#[test]
	fn document_version_accepts_minor_and_rejects_patch() {
		assert!(parse_document_version("0.20").is_ok());
		assert!(parse_document_version("0.20.0").is_ok());
		assert!(parse_document_version("0.20.1").is_err());
		assert!(parse_document_version("not-a-version").is_err());
		assert_eq!(current_abi_version().major, 0);
	}

	#[test]
	fn walk_rejects_a_document_from_the_future() {
		let value =
			serde_json::to_value(account_manifest(fixed_schema(&[("value", "u64")]))).unwrap();

		let error = walk_document(AbiDocument::Manifest, "99.0", value).unwrap_err();
		assert!(error.contains("upgrade Pina"));
	}

	#[test]
	fn walk_is_identity_at_the_current_version() {
		let manifest = account_manifest(fixed_schema(&[("value", "u64")]));
		let value = serde_json::to_value(&manifest).unwrap();

		let walked = walk_document(AbiDocument::Manifest, ABI_VERSION, value.clone())
			.unwrap_or_else(|error| panic!("walk: {error}"));
		assert_eq!(walked, value);
	}

	#[test]
	fn walk_cannot_reach_a_version_below_the_baseline() {
		let value = serde_json::Value::Object(serde_json::Map::new());
		let error = walk_document(AbiDocument::Manifest, "0.1", value).unwrap_err();
		assert!(error.contains("predates the oldest supported version"));
	}

	#[test]
	fn deep_type_strings_are_bounded() {
		let mut deep = String::from("u64");
		for _ in 0..128 {
			deep = format!("Option<{deep}>");
		}

		assert!(
			fixed_type_size(&deep).is_none(),
			"deeply nested type strings must be rejected"
		);
		assert_eq!(fixed_type_size("u64"), Some(8));
		assert_eq!(fixed_type_size("Option<u64>"), Some(9));
	}

	#[test]
	fn float_types_size_by_backing_width() {
		assert_eq!(fixed_type_size("f32"), Some(4));
		assert_eq!(fixed_type_size("f64"), Some(8));
		assert_eq!(fixed_type_size("Vec<f32, 4>"), Some(18));
		assert_eq!(fixed_type_size("Option<f64>"), Some(9));
	}

	#[test]
	fn typed_arrays_size_by_element_composition() {
		assert_eq!(fixed_type_size("[u8; 32]"), Some(32));
		assert_eq!(fixed_type_size("[u64; 8]"), Some(64));
		assert_eq!(fixed_type_size("[PodU64; 4]"), Some(32));
		assert_eq!(fixed_type_size("[[u8; 4]; 2]"), Some(8));
		assert_eq!(fixed_type_size("Option<[u64; 2]>"), Some(17));
		assert_eq!(fixed_type_size("[Address; 2]"), Some(64));
		assert_eq!(fixed_type_size("[char; 4]"), None);
		assert_eq!(fixed_type_size("[u64; N]"), None);
	}

	#[test]
	fn fixed_point_types_size_by_backing_width() {
		assert_eq!(fixed_type_size("FixedI8<U1>"), Some(1));
		assert_eq!(fixed_type_size("FixedU8<U7>"), Some(1));
		assert_eq!(fixed_type_size("FixedI16<U9>"), Some(2));
		assert_eq!(fixed_type_size("FixedU16<U2>"), Some(2));
		assert_eq!(fixed_type_size("FixedI32<U24>"), Some(4));
		assert_eq!(fixed_type_size("FixedU32<U1>"), Some(4));
		assert_eq!(fixed_type_size("FixedI64<U48>"), Some(8));
		assert_eq!(fixed_type_size("FixedU64<U16>"), Some(8));
		assert_eq!(fixed_type_size("FixedI128<U96>"), Some(16));
		assert_eq!(fixed_type_size("FixedU128<U127>"), Some(16));

		// Fixed-point values compose with the bounded collections.
		assert_eq!(fixed_type_size("Option<FixedU64<U16>>"), Some(9));
		assert_eq!(fixed_type_size("Vec<FixedU64<U16>, 4>"), Some(34));
		assert_eq!(fixed_type_size("Vec<FixedU64<U16>, 4, 2>"), Some(34));
		assert_eq!(fixed_type_size("Vec<FixedU64<U16>, 4, 1>"), Some(33));
	}

	#[test]
	fn fixed_point_types_reject_invalid_arity() {
		assert_eq!(fixed_type_size("FixedU64"), None);
		assert_eq!(fixed_type_size("FixedU64<U16, U32>"), None);
		assert_eq!(fixed_type_size("FixedU256<U16>"), None);
		assert_eq!(fixed_type_size("Vec<FixedU64<U16>, 4, 3>"), None);
		assert_eq!(fixed_type_size("Vec<FixedU64<U16>, 4, 2, 1>"), None);
	}

	#[cfg(feature = "schema")]
	#[test]
	fn document_schemas_cover_both_documents_and_name_themselves() {
		for kind in AbiDocument::ALL {
			let schema = document_schema(kind);
			assert!(schema.is_object(), "{kind:?} must produce an object schema");
			let rendered =
				render_document_schema(kind).unwrap_or_else(|error| panic!("render: {error}"));
			assert!(rendered.contains(&schema_url(kind, ABI_VERSION)));
			assert!(rendered.ends_with('\n'));
			assert_eq!(AbiDocument::parse(kind.as_str()), Some(kind));
			assert!(rendered.contains(kind.schema_file_name()));
		}
		assert_eq!(AbiDocument::parse("other"), None);
	}

	/// The committed value must not lag the crate's `major.minor`, and a value
	/// ahead of it is only legitimate while a changeset will catch the crate up.
	///
	/// This is the pre-release window: a shape-changing pull request advances
	/// `ABI_VERSION` while `Cargo.toml` still names the released version, and the
	/// `pina_abi` changeset carries the crate to meet it at release time. Any
	/// other ahead state means the value was advanced with nothing to release it.
	#[test]
	fn abi_version_does_not_lag_the_crate_and_ahead_requires_a_changeset() {
		let crate_version = Version::parse(env!("CARGO_PKG_VERSION"))
			.unwrap_or_else(|error| panic!("crate version: {error}"));
		let committed = current_abi_version();
		let crate_minor = (crate_version.major, crate_version.minor);
		let committed_minor = (committed.major, committed.minor);

		assert!(
			committed_minor >= crate_minor,
			"ABI_VERSION {committed} lags the crate's major.minor {crate_version}"
		);

		if committed_minor > crate_minor {
			let changeset_dir =
				std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.changeset");
			let declares_pina_abi = std::fs::read_dir(&changeset_dir)
				.map(|entries| {
					entries.filter_map(Result::ok).any(|entry| {
						let path = entry.path();
						if path.extension().is_none_or(|extension| extension != "md") {
							return false;
						}
						std::fs::read_to_string(&path).is_ok_and(|body| body.contains("pina_abi:"))
					})
				})
				.unwrap_or(false);
			assert!(
				declares_pina_abi,
				"ABI_VERSION {committed} leads the crate at {crate_version}; an active \
				 `.changeset/*.md` entry for `pina_abi` must carry the crate to meet it"
			);
		}
	}

	/// The converter table must be gapless: every step advances the version,
	/// each continues from the previous one, and the chain reaches the current
	/// version whenever a step exists at all.
	#[test]
	fn converter_chain_is_gapless_and_reaches_current() {
		let current = current_abi_version();
		let oldest =
			parse_document_version(ABI_OLDEST_SUPPORTED).unwrap_or_else(|error| panic!("{error}"));
		assert!(
			oldest <= current,
			"the baseline cannot postdate the current version"
		);

		let mut position = None::<Version>;
		for step in ABI_STEPS {
			let from =
				parse_document_version(step.from).unwrap_or_else(|error| panic!("step: {error}"));
			let to =
				parse_document_version(step.to).unwrap_or_else(|error| panic!("step: {error}"));
			assert!(from < to, "step {from} -> {to} must advance the version");
			match &position {
				None => {
					assert_eq!(
						from, oldest,
						"the first step must start at the oldest supported version"
					)
				}
				Some(expected) => {
					assert_eq!(
						&from, expected,
						"step {from} -> {to} must continue from the previous step"
					)
				}
			}
			position = Some(to);
		}

		match position {
			// No shape change has shipped since the reset baseline, so there is
			// nothing to walk and the reader accepts exactly the current version.
			None => assert_eq!(current, oldest),
			Some(last) => assert_eq!(last, current, "the chain must reach the current version"),
		}
	}

	/// Encoding a validated document must round-trip through the reader, so the
	/// bytes `pina migrations create` writes are exactly what a later build reads.
	#[test]
	fn both_documents_encode_and_decode_through_the_same_model() {
		let manifest = account_manifest(fixed_schema(&[("value", "u64")]));
		let manifest_bytes =
			encode_manifest(&manifest).unwrap_or_else(|error| panic!("encode manifest: {error}"));
		assert_eq!(
			decode_manifest(&manifest_bytes).unwrap_or_else(|error| panic!("decode: {error}")),
			manifest
		);

		let ledger = PublicationLedger {
			abi_version: ABI_VERSION.to_owned(),
			frozen: BTreeMap::from([("account:1:00".to_owned(), pins(2))]),
			receipts: vec![receipt('a', 1)],
			pending: None,
		};
		let ledger_bytes = encode_publication_ledger(&ledger)
			.unwrap_or_else(|error| panic!("encode ledger: {error}"));
		assert_eq!(
			decode_publication_ledger(&ledger_bytes)
				.unwrap_or_else(|error| panic!("decode: {error}")),
			ledger
		);

		// Receipts record only contract -> highest version numbers while pins
		// live once in the top-level `frozen` table.
		let value = serde_json::from_slice::<serde_json::Value>(&ledger_bytes);
		let value = value.unwrap_or_else(|error| panic!("ledger JSON: {error}"));
		assert_eq!(value["receipts"][0]["versions"]["account:1:00"], 1);
		assert_eq!(
			value["frozen"]["account:1:00"].as_array().map(Vec::len),
			Some(2)
		);
		assert_eq!(ledger.frozen["account:1:00"].len(), 2);
	}

	/// An invalid document is refused at encode time, not written and then
	/// rejected by the next reader.
	#[test]
	fn encoding_rejects_an_invalid_document() {
		let mut manifest = account_manifest(fixed_schema(&[("value", "u64")]));
		manifest.abi_version = "9.9".to_owned();
		assert!(encode_manifest(&manifest).unwrap_err().contains("supports"));

		let mut ledger = PublicationLedger::default();
		ledger.abi_version = "9.9".to_owned();
		assert!(
			encode_publication_ledger(&ledger)
				.unwrap_err()
				.contains("supports")
		);
	}

	/// The baseline is enforced by the walk rather than by the version check:
	/// `validate_document_version` rejects only the future, so a reader
	/// normalizes what it can and names the remedy for what it cannot.
	#[test]
	fn a_document_below_the_baseline_names_the_remedy() {
		assert!(
			validate_document_version("migration manifest", ABI_OLDEST_SUPPORTED).is_ok(),
			"the oldest supported version must pass the version check"
		);
		assert!(
			validate_document_version("migration manifest", ABI_VERSION).is_ok(),
			"the current version must pass the version check"
		);

		let value = serde_json::Value::Object(serde_json::Map::new());
		let walked = walk_document(AbiDocument::Manifest, "0.1", value).unwrap_err();
		assert!(walked.contains("regenerate it with `pina migrations create`"));
	}

	/// A real converter step advances the walk and rewrites the document.
	///
	/// The shipped table is empty at the reset baseline, so this exercises the
	/// machinery a later version will rely on: a step is applied only for the
	/// version it starts at, and the walk stops as soon as it reaches the
	/// target instead of running the remaining steps.
	#[test]
	fn the_walk_applies_each_step_once_and_stops_at_the_target() {
		fn rename_from_v1(value: serde_json::Value) -> Result<serde_json::Value, String> {
			let mut object = value
				.as_object()
				.cloned()
				.ok_or_else(|| "expected an object".to_owned())?;
			object.insert("seenV1".to_owned(), serde_json::Value::Bool(true));
			Ok(serde_json::Value::Object(object))
		}

		fn rename_from_v2(value: serde_json::Value) -> Result<serde_json::Value, String> {
			let mut object = value
				.as_object()
				.cloned()
				.ok_or_else(|| "expected an object".to_owned())?;
			object.insert("seenV2".to_owned(), serde_json::Value::Bool(true));
			Ok(serde_json::Value::Object(object))
		}

		let steps = [
			AbiStep {
				from: "0.20",
				to: "0.21",
				manifest: rename_from_v1,
				publications: identity_step,
			},
			AbiStep {
				from: "0.21",
				to: "0.22",
				manifest: rename_from_v2,
				publications: identity_step,
			},
		];

		// Reading 0.20 toward 0.22 applies both steps in order.
		let walked = walk_document_to(
			AbiDocument::Manifest,
			"0.20",
			serde_json::json!({"abiVersion": "0.20"}),
			&steps,
			"0.20",
			"0.22",
		)
		.unwrap_or_else(|error| panic!("walk: {error}"));
		assert_eq!(walked["seenV1"], serde_json::Value::Bool(true));
		assert_eq!(walked["seenV2"], serde_json::Value::Bool(true));

		// Reading 0.21 toward 0.22 skips the step it already passed.
		let walked = walk_document_to(
			AbiDocument::Manifest,
			"0.21",
			serde_json::json!({"abiVersion": "0.21"}),
			&steps,
			"0.21",
			"0.22",
		)
		.unwrap_or_else(|error| panic!("walk: {error}"));
		assert!(
			walked.get("seenV1").is_none(),
			"0.20's step must not re-run"
		);
		assert_eq!(walked["seenV2"], serde_json::Value::Bool(true));

		// A step that fails surfaces the converter's own error.
		fn failing(_: serde_json::Value) -> Result<serde_json::Value, String> {
			Err("converter refused the document".to_owned())
		}
		let failing_steps = [AbiStep {
			from: "0.20",
			to: "0.22",
			manifest: failing,
			publications: identity_step,
		}];
		let error = walk_document_to(
			AbiDocument::Manifest,
			"0.20",
			serde_json::json!({}),
			&failing_steps,
			"0.20",
			"0.22",
		)
		.unwrap_err();
		assert!(error.contains("converter refused the document"));

		// A converter must hand back a document object to stamp the version on.
		fn scalar(_: serde_json::Value) -> Result<serde_json::Value, String> {
			Ok(serde_json::Value::Null)
		}
		let scalar_steps = [AbiStep {
			from: "0.20",
			to: "0.22",
			manifest: scalar,
			publications: identity_step,
		}];
		let error = walk_document_to(
			AbiDocument::Manifest,
			"0.20",
			serde_json::json!({}),
			&scalar_steps,
			"0.20",
			"0.22",
		)
		.unwrap_err();
		assert!(error.contains("did not produce a JSON object"), "{error}");
	}

	/// An identity step returns the document unchanged, so a version that
	/// advanced without a shape change still traverses the walk.
	#[test]
	fn an_identity_step_preserves_the_document() {
		let value = serde_json::json!({"abiVersion": "0.20", "programId": "p"});
		assert_eq!(
			identity_step(value.clone()).unwrap_or_else(|error| panic!("{error}")),
			value
		);
		assert!(ABI_OLDEST_SUPPORTED <= ABI_VERSION);
	}

	#[test]
	fn derived_hashes_and_process_lookups_cover_an_instruction_history() {
		let schema = fixed_schema(&[("amount", "u64")]);
		let original = process(vec![process_account("authority", false)]);
		let appended = process(vec![
			process_account("authority", false),
			process_account("referrer", true),
		]);
		let mut second = version(schema.clone(), Some(appended.clone()));
		second.transition = Some(Transition {
			mode: TransitionMode::Automatic,
			renames: Vec::new(),
			implementation_sha256: None,
		});
		let history = ContractHistory {
			identity: ContractIdentity::try_new(ContractKind::Instruction, 1, 4).unwrap(),
			rust_name: "Transfer".to_owned(),
			envelope: true,
			versions: vec![version(schema, Some(original.clone())), second],
		};

		// The derived accessors must agree with the values they replace.
		assert_eq!(
			history
				.version(0)
				.and_then(SchemaVersion::process_wire_sha256),
			Some(original.wire_sha256())
		);
		assert_eq!(
			history
				.version(1)
				.and_then(SchemaVersion::process_wire_sha256)
				.as_deref(),
			Some(appended.wire_sha256().as_str())
		);

		// Version zero has no entering transition, so no proof exists.
		assert_eq!(
			history
				.process_transition_into(0)
				.unwrap_or_else(|error| panic!("{error}")),
			None
		);
		// A version with no recorded transition also has no proof.
		assert_eq!(
			history
				.process_transition_into(9)
				.unwrap_or_else(|error| panic!("{error}")),
			None
		);
		// An account history carries no process, so the proof is absent.
		let account = ContractHistory {
			identity: ContractIdentity::try_new(ContractKind::Account, 1, 1).unwrap(),
			rust_name: "State".to_owned(),
			envelope: true,
			versions: vec![version(fixed_schema(&[("value", "u64")]), None)],
		};
		assert_eq!(
			account
				.process_transition_into(0)
				.unwrap_or_else(|error| panic!("{error}")),
			None
		);
	}

	#[test]
	fn validation_reports_every_structural_violation() {
		let schema = fixed_schema(&[("value", "u64")]);

		// A history with no versions cannot describe a contract.
		let empty = ContractHistory {
			identity: ContractIdentity::try_new(ContractKind::Account, 1, 1).unwrap(),
			rust_name: "State".to_owned(),
			envelope: true,
			versions: Vec::new(),
		};
		assert!(
			empty
				.validate(MigrationVersionType::U8)
				.unwrap_err()
				.contains("has no versions")
		);

		// An identity whose hex is not canonical is rejected on its own terms.
		// Mutating it inside a manifest cannot reach this path, because the
		// manifest key is derived from the identity and would mismatch first.
		let mut identity = ContractIdentity::try_new(ContractKind::Account, 1, 0xAB).unwrap();
		identity.discriminator_hex = "ZZ".to_owned();
		assert!(
			identity
				.validate()
				.unwrap_err()
				.contains("invalid hex value")
		);
		identity.discriminator_hex = "AB".to_owned();
		assert!(
			identity
				.validate()
				.unwrap_err()
				.contains("canonical lowercase hexadecimal")
		);

		// A version beyond the configured width cannot be encoded.
		let narrow = ContractHistory {
			identity: ContractIdentity::try_new(ContractKind::Account, 1, 1).unwrap(),
			rust_name: "State".to_owned(),
			envelope: true,
			versions: vec![version(schema.clone(), None)],
		};
		let mut many = narrow.clone();
		for _ in 0..=u32::from(u8::MAX) {
			let mut next = version(schema.clone(), None);
			next.transition = Some(Transition {
				mode: TransitionMode::Automatic,
				renames: Vec::new(),
				implementation_sha256: None,
			});
			many.versions.push(next);
		}
		assert!(
			many.validate(MigrationVersionType::U8)
				.unwrap_err()
				.contains("exceeds configured")
		);
	}

	#[test]
	fn manifest_contract_keys_must_match_their_identity() {
		let mut manifest = account_manifest(fixed_schema(&[("value", "u64")]));
		let (key, history) = manifest
			.contracts
			.iter()
			.next()
			.map(|(key, history)| (key.clone(), history.clone()))
			.unwrap();
		manifest.contracts.remove(&key);
		manifest
			.contracts
			.insert("account:1:ff".to_owned(), history);

		assert!(
			manifest
				.validate()
				.unwrap_err()
				.contains("does not match identity")
		);
	}

	#[test]
	fn events_reject_a_process_and_accounts_reject_a_compact_instruction() {
		// An event that carries an instruction process is malformed.
		let schema = fixed_schema(&[("value", "u64")]);
		let mut entry = version(
			schema.clone(),
			Some(process(vec![process_account("a", false)])),
		);
		entry.transition = Some(Transition {
			mode: TransitionMode::Automatic,
			renames: Vec::new(),
			implementation_sha256: None,
		});
		let event = ContractHistory {
			identity: ContractIdentity::try_new(ContractKind::Event, 1, 1).unwrap(),
			rust_name: "Changed".to_owned(),
			envelope: true,
			versions: vec![entry],
		};
		assert!(
			event
				.validate(MigrationVersionType::U8)
				.unwrap_err()
				.contains("cannot contain an instruction process")
		);

		// An instruction with a compact schema is rejected too.
		let compact = DataSchema::try_new(
			LayoutKind::Compact,
			vec![FieldSchema {
				name: "name".to_owned(),
				rust_type: "String<8>".to_owned(),
			}],
		)
		.unwrap();
		let instruction = ContractHistory {
			identity: ContractIdentity::try_new(ContractKind::Instruction, 1, 1).unwrap(),
			rust_name: "Send".to_owned(),
			envelope: true,
			versions: vec![version(
				compact.clone(),
				Some(process(vec![process_account("a", false)])),
			)],
		};
		assert!(
			instruction
				.validate(MigrationVersionType::U8)
				.unwrap_err()
				.contains("must use a fixed layout")
		);

		// A non-enveloped snapshot instruction may use a compact layout.
		let snapshot_compact_instruction = ContractHistory {
			identity: ContractIdentity::try_new(ContractKind::Instruction, 1, 2).unwrap(),
			rust_name: "PostMemo".to_owned(),
			envelope: false,
			versions: vec![version(
				compact,
				Some(process(vec![process_account("a", false)])),
			)],
		};
		assert!(
			snapshot_compact_instruction
				.validate(MigrationVersionType::U8)
				.is_ok()
		);
	}

	#[test]
	fn a_rename_into_an_unknown_destination_field_is_rejected() {
		let schema = fixed_schema(&[("value", "u64")]);
		let mut second = version(schema.clone(), None);
		second.transition = Some(Transition {
			mode: TransitionMode::Automatic,
			renames: vec![RenameMapping {
				from: "value".to_owned(),
				to: "absent".to_owned(),
			}],
			implementation_sha256: None,
		});
		let manifest = MigrationManifest {
			abi_version: ABI_VERSION.to_owned(),
			program_id: "program".to_owned(),
			version_type: MigrationVersionType::U8,
			auto: MigrationAuto::none(),
			defined_types: BTreeMap::new(),
			contracts: BTreeMap::from([(
				ContractIdentity::try_new(ContractKind::Account, 1, 0xAB)
					.unwrap()
					.key(),
				ContractHistory {
					identity: ContractIdentity::try_new(ContractKind::Account, 1, 0xAB).unwrap(),
					rust_name: "Profile".to_owned(),
					envelope: true,
					versions: vec![version(schema, None), second],
				},
			)]),
		};

		assert!(
			manifest
				.validate()
				.unwrap_err()
				.contains("renames into unknown destination field")
		);
	}

	/// Every frozen fixture must decode into the current model.
	///
	/// This is the gapless-walk guard: a document an older release wrote is
	/// walked forward through the step table, so a missing or mis-wired
	/// converter is a test failure rather than a user's runtime error.
	#[test]
	fn every_frozen_fixture_decodes_to_the_current_model() {
		let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
		let mut walked = 0;

		for entry in
			std::fs::read_dir(&root).unwrap_or_else(|error| panic!("fixtures directory: {error}"))
		{
			let directory = entry
				.unwrap_or_else(|error| panic!("fixture entry: {error}"))
				.path();
			if !directory.is_dir() {
				continue;
			}

			let manifest_path = directory.join("manifest.json");
			let bytes = std::fs::read(&manifest_path)
				.unwrap_or_else(|error| panic!("{}: {error}", manifest_path.display()));
			let manifest = decode_manifest(&bytes)
				.unwrap_or_else(|error| panic!("{}: {error}", manifest_path.display()));
			// The fixture must land on the current version, not merely decode.
			assert_eq!(
				manifest.abi_version,
				ABI_VERSION,
				"{} decoded to {}",
				manifest_path.display(),
				manifest.abi_version
			);

			let ledger_path = directory.join("publications.json");
			let bytes = std::fs::read(&ledger_path)
				.unwrap_or_else(|error| panic!("{}: {error}", ledger_path.display()));
			decode_publication_ledger(&bytes)
				.unwrap_or_else(|error| panic!("{}: {error}", ledger_path.display()));

			walked += 1;
		}

		assert!(walked > 0, "the fixture matrix must not be empty");
	}

	/// A frozen fixture's schema must match the schema generated for the version
	/// the fixture records, so a historical shape stays printable.
	#[test]
	fn frozen_fixture_schemas_match_their_recorded_version() {
		let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
		for entry in
			std::fs::read_dir(&root).unwrap_or_else(|error| panic!("fixtures directory: {error}"))
		{
			let directory = entry
				.unwrap_or_else(|error| panic!("fixture entry: {error}"))
				.path();
			if !directory.is_dir() {
				continue;
			}
			let manifest_path = directory.join("manifest.json");
			let bytes = std::fs::read(&manifest_path)
				.unwrap_or_else(|error| panic!("{}: {error}", manifest_path.display()));
			let value = serde_json::from_slice::<serde_json::Value>(&bytes);
			let value =
				value.unwrap_or_else(|error| panic!("{}: {error}", manifest_path.display()));
			let recorded = document_abi_version("migration manifest", &value)
				.unwrap_or_else(|error| panic!("{}: {error}", manifest_path.display()));
			// Only the current version's shape is representable by these types;
			// an older fixture keeps its own frozen schema alongside it. The
			// recorded version decides, because decoding walks every fixture to
			// the current version.
			#[cfg(feature = "schema")]
			if recorded == ABI_VERSION {
				for kind in AbiDocument::ALL {
					let schema_path = directory.join(kind.schema_file_name());
					let frozen = std::fs::read_to_string(&schema_path)
						.unwrap_or_else(|error| panic!("{}: {error}", schema_path.display()));
					let generated = render_document_schema(kind)
						.unwrap_or_else(|error| panic!("render: {error}"));
					assert_eq!(embedded_document_schema(kind), generated);
					assert_eq!(
						frozen,
						generated,
						"{} is stale; regenerate it with `pina abi schema --document {}`",
						schema_path.display(),
						kind.as_str()
					);
				}
			}
		}
	}

	/// The `auto` schema must accept exactly the kind names the reader accepts.
	///
	/// A consumer validating against the published schema would otherwise admit
	/// a document this build rejects, which is worse than no schema at all.
	#[cfg(feature = "schema")]
	#[test]
	fn auto_schema_enumerates_the_kinds_the_reader_accepts() {
		let schema = document_schema(AbiDocument::Manifest);
		let names = schema["$defs"]["MigrationAuto"]["items"]["enum"]
			.as_array()
			.unwrap_or_else(|| panic!("`auto` items must enumerate the valid kinds"))
			.iter()
			.map(|name| {
				name.as_str()
					.unwrap_or_else(|| panic!("kind names must be strings"))
					.to_owned()
			})
			.collect::<Vec<_>>();

		// Every advertised name is accepted, and every accepted name is
		// advertised: the two directions are proved against the same reader.
		let mut expected = ContractKind::ALL
			.iter()
			.map(|kind| kind.config_name().to_owned())
			.collect::<Vec<_>>();
		expected.sort();
		let mut advertised = names.clone();
		advertised.sort();
		assert_eq!(advertised, expected);

		for name in &names {
			let encoded = serde_json::to_string(&vec![name]).unwrap();
			assert!(
				serde_json::from_str::<MigrationAuto>(&encoded).is_ok(),
				"the schema advertises `{name}`, which the reader must accept"
			);
		}

		// A spelling the reader rejects must not be advertised, and a document
		// using one must still fail to decode.
		assert!(
			!names.iter().any(|name| name == "states"),
			"`states` is not a kind name and must not appear in the schema"
		);
		let unknown = r#"{"abiVersion":"0.22","programId":"p","versionType":"u8","auto":["states"],"contracts":{}}"#;
		assert!(decode_manifest(unknown.as_bytes()).is_err());
	}

	/// The checked-in schema artifact must equal what this build generates, so
	/// the published schema cannot drift from the types that enforce it.
	#[cfg(feature = "schema")]
	#[test]
	fn checked_in_schema_artifacts_match_the_generated_schema() {
		for (kind, checked_in) in [
			(
				AbiDocument::Manifest,
				include_str!("../schemas/manifest.schema.json"),
			),
			(
				AbiDocument::Publications,
				include_str!("../schemas/publications.schema.json"),
			),
		] {
			let generated =
				render_document_schema(kind).unwrap_or_else(|error| panic!("render: {error}"));
			assert_eq!(
				generated,
				checked_in,
				"{} is stale; regenerate it with `pina abi schema --document {}`",
				kind.schema_file_name(),
				kind.as_str()
			);
		}
	}

	/// The schema's own `required` list must name exactly the keys a document of
	/// that shape carries, so a consumer validating against it accepts what the
	/// tool writes and rejects a document missing a field.
	#[cfg(feature = "schema")]
	#[test]
	fn schema_required_fields_match_a_written_document() {
		let manifest = account_manifest(fixed_schema(&[("value", "u64")]));
		let document = serde_json::to_value(&manifest).unwrap();
		let schema = document_schema(AbiDocument::Manifest);

		let required = schema["required"]
			.as_array()
			.unwrap_or_else(|| panic!("manifest schema must declare required fields"));
		let mut required = required
			.iter()
			.map(|value| {
				value
					.as_str()
					.unwrap_or_else(|| panic!("required entries must be strings"))
					.to_owned()
			})
			.collect::<Vec<_>>();
		required.sort();

		let mut present = document
			.as_object()
			.unwrap_or_else(|| panic!("a document is an object"))
			.keys()
			.cloned()
			.collect::<Vec<_>>();
		// `auto` and `definedTypes` are skipped when empty, so they are optional.
		present.retain(|key| key != "auto" && key != "definedTypes");
		present.sort();

		assert_eq!(required, present);
		assert_eq!(
			schema["additionalProperties"],
			serde_json::Value::Bool(false),
			"the schema must forbid unknown fields to match `deny_unknown_fields`"
		);
	}

	/// A document stamped with a version the table cannot reach must fail
	/// closed rather than deserialize into the wrong shape.
	#[test]
	fn a_hole_in_the_step_table_leaves_the_walk_unreachable() {
		// Manufacture the state a dropped converter would leave behind: a step
		// table whose oldest entry is newer than the version being read. The
		// walk must report the hole instead of claiming it normalized the
		// document.
		let steps = [AbiStep {
			from: "0.30",
			to: "0.99",
			manifest: identity_step,
			publications: identity_step,
		}];
		let value = serde_json::Value::Object(serde_json::Map::new());
		let error = walk_document_to(AbiDocument::Manifest, "0.20", value, &steps, "0.20", "0.99")
			.unwrap_err();
		assert!(
			error.contains("no ABI converter reaches"),
			"a holed table must fail closed, got: {error}"
		);
	}

	/// A hostile manifest must fail `validate` with a typed error instead of
	/// panicking inside the macro that interpolates `rustName` with
	/// `syn::Ident::new`.
	#[test]
	fn a_non_identifier_rust_name_fails_validation_with_a_typed_error() {
		for hostile in ["not an ident", "", "1abc", "r#type", "type-2"] {
			let manifest = {
				let mut manifest = account_manifest(fixed_schema(&[("count", "u64")]));
				let history = manifest.contracts.values_mut().next().unwrap();
				history.rust_name = hostile.to_owned();
				manifest
			};
			let history = manifest.contracts.values().next().unwrap();
			let error = history
				.validate(MigrationVersionType::U8)
				.expect_err("hostile rustName must be rejected");
			assert!(
				error.contains("rustName"),
				"error must name the offending rustName, got: {error}"
			);
		}
	}

	#[test]
	fn a_plain_identifier_rust_name_passes_validation() {
		let manifest = account_manifest(fixed_schema(&[("count", "u64")]));
		let history = manifest.contracts.values().next().unwrap();
		history
			.validate(MigrationVersionType::U8)
			.unwrap_or_else(|error| panic!("plain identifier must validate: {error}"));
	}

	/// Duplicate field names are grammar-valid but break rename matching and
	/// client byte mapping, so validation must reject them per version.
	#[test]
	fn duplicate_field_names_fail_schema_validation() {
		let schema = fixed_schema(&[("amount", "u64"), ("amount", "u64")]);
		let error = schema.validate().expect_err("duplicates must be rejected");
		assert!(
			error.contains("duplicate field name `amount`"),
			"error must name the duplicated field, got: {error}"
		);
	}

	#[test]
	fn distinct_field_names_pass_schema_validation() {
		fixed_schema(&[("authority", "Address"), ("amount", "u64")])
			.validate()
			.unwrap_or_else(|error| panic!("distinct fields must validate: {error}"));
	}

	/// Schema hashing canonicalizes wire-equivalent surface spellings (`u64` /
	/// `PodU64`, `Address` / `Pubkey`, `Option<T>` / `PodOption<T>`), keeps
	/// `Address` distinct from `[u8; 32]`, and folds referenced `definedTypes`
	/// definitions into the hash preimage.
	#[test]
	fn schema_hashes_canonicalize_wire_spellings_and_include_defined_types() {
		let native = fixed_schema(&[
			("authority", "Address"),
			("value", "u64"),
			("maybe", "Option<u32>"),
		]);
		let pod_spelled = fixed_schema(&[
			("authority", "Pubkey"),
			("value", "PodU64"),
			("maybe", "PodOption<PodU32>"),
		]);
		let raw_bytes = fixed_schema(&[
			("authority", "[u8; 32]"),
			("value", "u64"),
			("maybe", "Option<u32>"),
		]);
		assert_eq!(native.sha256(), pod_spelled.sha256());
		assert_ne!(native.sha256(), raw_bytes.sha256());
		assert_eq!(SCHEMA_CODEC, "pinaPodV2");

		// Defined enum variants enter the hash preimage so editing an enum
		// variant invalidates the schema pin.
		let enum_schema = DataSchema {
			layout: LayoutKind::Fixed,
			fields: vec![FieldSchema {
				name: "status".to_owned(),
				rust_type: "OrderStatus".to_owned(),
			}],
		};
		let mut defined_a = BTreeMap::new();
		defined_a.insert(
			"OrderStatus".to_owned(),
			DefinedTypeSchema::Enum {
				repr: EnumRepr::U8,
				variants: vec![
					EnumVariantSchema {
						name: "Open".to_owned(),
						value: 0,
					},
					EnumVariantSchema {
						name: "Filled".to_owned(),
						value: 1,
					},
				],
			},
		);
		let mut defined_b = defined_a.clone();
		defined_b.insert(
			"OrderStatus".to_owned(),
			DefinedTypeSchema::Enum {
				repr: EnumRepr::U8,
				variants: vec![
					EnumVariantSchema {
						name: "Open".to_owned(),
						value: 0,
					},
					EnumVariantSchema {
						name: "Closed".to_owned(),
						value: 1,
					},
				],
			},
		);
		assert_ne!(
			enum_schema.sha256_with_defined(&defined_a),
			enum_schema.sha256_with_defined(&defined_b)
		);

		// Nested DefinedTypeSchema::Struct hashing is canonical (u64 == PodU64) and
		// transitive (changing an inner enum changes the outer schema hash).
		let outer_schema = DataSchema {
			layout: LayoutKind::Fixed,
			fields: vec![FieldSchema {
				name: "cfg".to_owned(),
				rust_type: "OuterCfg".to_owned(),
			}],
		};
		let mut struct_a = defined_a.clone();
		struct_a.insert(
			"InnerCfg".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![
					FieldSchema {
						name: "fee".to_owned(),
						rust_type: "u64".to_owned(),
					},
					FieldSchema {
						name: "status".to_owned(),
						rust_type: "OrderStatus".to_owned(),
					},
				],
			},
		);
		struct_a.insert(
			"OuterCfg".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![FieldSchema {
					name: "inner".to_owned(),
					rust_type: "InnerCfg".to_owned(),
				}],
			},
		);

		let mut struct_respelt = struct_a.clone();
		struct_respelt.insert(
			"InnerCfg".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![
					FieldSchema {
						name: "fee".to_owned(),
						rust_type: "PodU64".to_owned(),
					},
					FieldSchema {
						name: "status".to_owned(),
						rust_type: "types::OrderStatus".to_owned(),
					},
				],
			},
		);
		assert_eq!(
			outer_schema.sha256_with_defined(&struct_a),
			outer_schema.sha256_with_defined(&struct_respelt)
		);

		let mut struct_inner_changed = struct_a.clone();
		struct_inner_changed.insert("OrderStatus".to_owned(), defined_b["OrderStatus"].clone());
		assert_ne!(
			outer_schema.sha256_with_defined(&struct_a),
			outer_schema.sha256_with_defined(&struct_inner_changed)
		);

		// Manifest validation validates nested defined structs and rejects cycles.
		let mut manifest = MigrationManifest::new(
			"Program11111111111111111111111111111111111".to_owned(),
			MigrationVersionType::U8,
		);
		manifest.defined_types = struct_a.clone();
		assert_eq!(manifest.validate(), Ok(()));
		let encoded = serde_json::to_vec(&manifest).unwrap();
		let decoded = decode_manifest(&encoded).unwrap();
		assert_eq!(decoded.defined_types, struct_a);

		manifest.defined_types.insert(
			"CycleA".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![FieldSchema {
					name: "b".to_owned(),
					rust_type: "CycleA".to_owned(),
				}],
			},
		);
		assert!(
			manifest
				.validate()
				.unwrap_err()
				.contains("cyclic reference")
		);
	}

	fn transition(mode: TransitionMode) -> Transition {
		Transition {
			mode,
			renames: Vec::new(),
			implementation_sha256: None,
		}
	}

	fn history(
		kind: ContractKind,
		envelope: bool,
		versions: Vec<SchemaVersion>,
	) -> ContractHistory {
		ContractHistory {
			identity: ContractIdentity::try_new(kind, 1, 7).unwrap(),
			rust_name: "Contract".to_owned(),
			envelope,
			versions,
		}
	}

	#[test]
	fn only_an_instruction_may_omit_the_envelope() {
		let schema = fixed_schema(&[("value", "u64")]);
		for kind in [ContractKind::Account, ContractKind::Event] {
			let error = history(kind, false, vec![version(schema.clone(), None)])
				.validate(MigrationVersionType::U8)
				.unwrap_err();
			assert!(
				error.contains("cannot omit the version envelope"),
				"{error}"
			);
		}

		let accounts = process(vec![process_account("authority", false)]);
		let unenveloped = history(
			ContractKind::Instruction,
			false,
			vec![version(schema.clone(), Some(accounts.clone()))],
		);
		assert_eq!(unenveloped.validate(MigrationVersionType::U8), Ok(()));
		assert!(!unenveloped.is_migrated());

		// With no version on the wire, a second version could never be chosen.
		let mut second = version(schema.clone(), Some(accounts.clone()));
		second.transition = Some(transition(TransitionMode::Automatic));
		let two = history(
			ContractKind::Instruction,
			false,
			vec![version(schema, Some(accounts)), second],
		);
		let error = two.validate(MigrationVersionType::U8).unwrap_err();
		assert!(error.contains("must record exactly one version"), "{error}");
	}

	#[test]
	fn an_unenveloped_instruction_serializes_its_envelope_flag() {
		let accounts = process(vec![process_account("authority", false)]);
		let mut manifest = MigrationManifest::new("program".to_owned(), MigrationVersionType::U8);
		let identity = ContractIdentity::try_new(ContractKind::Instruction, 1, 3).unwrap();
		manifest.contracts.insert(
			identity.key(),
			ContractHistory {
				identity,
				rust_name: "Transfer".to_owned(),
				envelope: false,
				versions: vec![version(fixed_schema(&[("amount", "u64")]), Some(accounts))],
			},
		);

		let encoded = encode_manifest(&manifest).unwrap();
		let text = String::from_utf8(encoded.clone()).unwrap();
		assert!(text.contains("\"envelope\": false"), "{text}");
		assert_eq!(decode_manifest(&encoded).unwrap(), manifest);
	}

	#[test]
	fn events_are_versioned_without_transitions() {
		let first = fixed_schema(&[("value", "u64")]);
		let second = fixed_schema(&[("value", "u64"), ("memo", "u16")]);
		let event = history(
			ContractKind::Event,
			true,
			vec![version(first.clone(), None), version(second.clone(), None)],
		);
		assert_eq!(event.validate(MigrationVersionType::U8), Ok(()));
		assert!(!event.is_migrated());

		let mut converted = version(second, None);
		converted.transition = Some(transition(TransitionMode::Automatic));
		let error = history(
			ContractKind::Event,
			true,
			vec![version(first.clone(), None), converted],
		)
		.validate(MigrationVersionType::U8)
		.unwrap_err();
		assert!(error.contains("events are decoded per version"), "{error}");

		// An account still needs a transition for every later version.
		let account = history(
			ContractKind::Account,
			true,
			vec![version(first.clone(), None), version(first, None)],
		);
		assert!(account.is_migrated());
		assert!(
			account
				.validate(MigrationVersionType::U8)
				.unwrap_err()
				.contains("has no adjacent transition")
		);
	}

	#[test]
	fn automatic_transitions_forbid_implementation_sha256_and_validate_move_plan() {
		let v0 = fixed_schema(&[("value", "u64")]);
		let v1 = fixed_schema(&[("value", "u64"), ("extra", "u16")]);
		let mut with_hash = version(v1.clone(), None);
		with_hash.transition = Some(Transition {
			mode: TransitionMode::Automatic,
			renames: Vec::new(),
			implementation_sha256: Some("a".repeat(64)),
		});
		let err = history(
			ContractKind::Account,
			true,
			vec![version(v0.clone(), None), with_hash],
		)
		.validate(MigrationVersionType::U8)
		.unwrap_err();
		assert!(
			err.contains("must not record an implementationSha256"),
			"{err}"
		);

		// Changing a field type cannot be expressed as Automatic.
		let mut type_change = version(fixed_schema(&[("value", "u32")]), None);
		type_change.transition = Some(transition(TransitionMode::Automatic));
		let err = history(
			ContractKind::Account,
			true,
			vec![version(v0, None), type_change],
		)
		.validate(MigrationVersionType::U8)
		.unwrap_err();
		assert!(
			err.contains("cannot be synthesized from its neighbouring schemas"),
			"{err}"
		);
	}

	/// The frozen 0.22 fixture matches `current` and older ABI documents fail closed.
	#[test]
	fn the_0_22_fixtures_match_current_and_reject_predating_versions() {
		let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
		let read = |version: &str, file: &str| {
			let path = root.join(version).join(file);
			std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
		};

		for file in [
			"manifest.json",
			"publications.json",
			"manifest.schema.json",
			"publications.schema.json",
		] {
			assert_eq!(
				read("0.22", file),
				read("current", file),
				"current/{file} must match the 0.22 fixture"
			);
		}

		for old in ["0.20", "0.21"] {
			let doc = format!(
				r#"{{"abiVersion":"{old}","programId":"p","versionType":"u8","contracts":{{}}}}"#
			);
			let err = decode_manifest(doc.as_bytes()).unwrap_err();
			assert!(err.contains("predates"), "{old}: {err}");
		}
	}

	#[test]
	fn sha256_normalized_source_normalizes_crlf_only() {
		let lf = b"fn migrate(data: &mut [u8]) {\n\tlet _ = data;\n}\n";
		let crlf = b"fn migrate(data: &mut [u8]) {\r\n\tlet _ = data;\r\n}\r\n";
		let bare_cr = b"fn migrate() {}\r";

		assert_eq!(sha256_normalized_source(lf), sha256_bytes(lf));
		assert_eq!(sha256_normalized_source(crlf), sha256_bytes(lf));
		assert_eq!(sha256_normalized_source(bare_cr), sha256_bytes(bare_cr));
	}

	#[test]
	fn published_schema_from_version_pins_schema_process_and_transitions() {
		let defined = BTreeMap::new();
		let schema = fixed_schema(&[("value", "u64")]);
		let proc_contract = process(vec![process_account("authority", true)]);

		// Version zero: schema + process, no transition hash.
		let v0 = version(schema.clone(), Some(proc_contract.clone()));
		let pin_v0 = PublishedSchema::from_version(&v0, &defined);
		assert_eq!(pin_v0.schema_sha256, schema.sha256());
		assert_eq!(pin_v0.process_sha256, Some(proc_contract.wire_sha256()));
		assert_eq!(pin_v0.transition_sha256, None);

		// Rename-free automatic transition: omits transition hash.
		let mut v_auto = version(schema.clone(), None);
		v_auto.transition = Some(transition(TransitionMode::Automatic));
		let pin_auto = PublishedSchema::from_version(&v_auto, &defined);
		assert_eq!(pin_auto.process_sha256, None);
		assert_eq!(pin_auto.transition_sha256, None);

		// Automatic transition with explicit renames: pins canonical sorted renames.
		let mut v_renamed_a = version(schema.clone(), None);
		v_renamed_a.transition = Some(Transition {
			mode: TransitionMode::Automatic,
			renames: vec![
				RenameMapping {
					from: "b".to_owned(),
					to: "y".to_owned(),
				},
				RenameMapping {
					from: "a".to_owned(),
					to: "x".to_owned(),
				},
			],
			implementation_sha256: None,
		});
		let mut v_renamed_b = version(schema.clone(), None);
		v_renamed_b.transition = Some(Transition {
			mode: TransitionMode::Automatic,
			renames: vec![
				RenameMapping {
					from: "a".to_owned(),
					to: "x".to_owned(),
				},
				RenameMapping {
					from: "b".to_owned(),
					to: "y".to_owned(),
				},
			],
			implementation_sha256: None,
		});
		let pin_renamed_a = PublishedSchema::from_version(&v_renamed_a, &defined);
		let pin_renamed_b = PublishedSchema::from_version(&v_renamed_b, &defined);
		assert!(pin_renamed_a.transition_sha256.is_some());
		assert_eq!(
			pin_renamed_a.transition_sha256,
			pin_renamed_b.transition_sha256
		);

		// Manual transition: pins implementationSha256.
		let mut v_manual = version(schema, None);
		v_manual.transition = Some(Transition {
			mode: TransitionMode::Manual,
			renames: Vec::new(),
			implementation_sha256: Some("f".repeat(64)),
		});
		let pin_manual = PublishedSchema::from_version(&v_manual, &defined);
		assert_eq!(pin_manual.transition_sha256, Some("f".repeat(64)));
	}

	#[test]
	fn abi_helpers_and_validation_edge_cases_are_enforced() {
		let defined = BTreeMap::from([(
			"Status".to_owned(),
			DefinedTypeSchema::Enum {
				repr: EnumRepr::U8,
				variants: vec![EnumVariantSchema {
					name: "Active".to_owned(),
					value: 0,
				}],
			},
		)]);

		// DataSchema convenience helpers + unknown defined type / unparseable type in sha256.
		let fixed = fixed_schema(&[("value", "u64"), ("flag", "bool")]);
		assert_eq!(fixed.maximum_payload_size(), Some(9));
		assert_eq!(fixed.fixed_payload_size(), Some(9));
		let offsets = fixed.fixed_field_offsets().expect("fixed offsets");
		assert_eq!(offsets.get("value"), Some(&(0, 8)));
		assert_eq!(offsets.get("flag"), Some(&(8, 1)));

		let v0_ver = version(fixed.clone(), None);
		assert_eq!(v0_ver.schema_sha256_with_defined(&defined), fixed.sha256());

		let unknown_ref = DataSchema {
			layout: LayoutKind::Fixed,
			fields: vec![
				FieldSchema {
					name: "bad".to_owned(),
					rust_type: "usize".to_owned(),
				},
				FieldSchema {
					name: "missing".to_owned(),
					rust_type: "MissingType".to_owned(),
				},
			],
		};
		assert_eq!(unknown_ref.sha256_with_defined(&defined).len(), 64);

		// Compact layouts reject unknown defined types in inline fields and Vec elements.
		let bad_compact_inline = DataSchema {
			layout: LayoutKind::Compact,
			fields: vec![
				FieldSchema {
					name: "status".to_owned(),
					rust_type: "MissingType".to_owned(),
				},
				FieldSchema {
					name: "name".to_owned(),
					rust_type: "String<8>".to_owned(),
				},
			],
		};
		assert!(bad_compact_inline.physical_with_defined(&defined).is_err());

		let bad_compact_vec = DataSchema {
			layout: LayoutKind::Compact,
			fields: vec![FieldSchema {
				name: "items".to_owned(),
				rust_type: "Vec<MissingType, 4>".to_owned(),
			}],
		};
		assert!(bad_compact_vec.physical_with_defined(&defined).is_err());

		// ContractHistory validation: invalid schema, automatic rename + drop, and bad manual sha256.
		let identity = ContractIdentity::from_key("account:1:01").unwrap();
		let bad_schema_history = ContractHistory {
			identity: identity.clone(),
			rust_name: "State".to_owned(),
			envelope: true,
			versions: vec![version(
				DataSchema {
					layout: LayoutKind::Fixed,
					fields: vec![FieldSchema {
						name: "x".to_owned(),
						rust_type: "usize".to_owned(),
					}],
				},
				None,
			)],
		};
		assert!(
			bad_schema_history
				.validate_with_defined(MigrationVersionType::U8, &defined)
				.is_err()
		);

		let rename_and_drop_history = ContractHistory {
			identity: identity.clone(),
			rust_name: "State".to_owned(),
			envelope: true,
			versions: vec![
				version(fixed_schema(&[("a", "u64"), ("dropped", "u8")]), None),
				SchemaVersion {
					schema: fixed_schema(&[("a_new", "u64")]),
					process: None,
					transition: Some(Transition {
						mode: TransitionMode::Automatic,
						renames: vec![RenameMapping {
							from: "a".to_owned(),
							to: "a_new".to_owned(),
						}],
						implementation_sha256: None,
					}),
				},
			],
		};
		assert!(
			rename_and_drop_history
				.validate_with_defined(MigrationVersionType::U8, &defined)
				.is_ok()
		);

		let bad_manual_sha_history = ContractHistory {
			identity: identity.clone(),
			rust_name: "State".to_owned(),
			envelope: true,
			versions: vec![
				version(fixed.clone(), None),
				SchemaVersion {
					schema: fixed.clone(),
					process: None,
					transition: Some(Transition {
						mode: TransitionMode::Manual,
						renames: Vec::new(),
						implementation_sha256: Some("not-a-sha".to_owned()),
					}),
				},
			],
		};
		assert!(
			bad_manual_sha_history
				.validate_with_defined(MigrationVersionType::U8, &defined)
				.is_err()
		);

		// MigrationManifest validates defined_types.
		let mut manifest = MigrationManifest::new(
			"11111111111111111111111111111111".to_owned(),
			MigrationVersionType::U8,
		);
		manifest.defined_types = defined.clone();
		assert!(manifest.validate().is_ok());

		// PublicationLedger::frozen_version with pending-only contract + pending validation errors.
		let key = identity.key();
		let pin0 = PublishedSchema::from_version(&v0_ver, &defined);
		let mut ledger = PublicationLedger::default();
		ledger.pending = Some(PendingPublication {
			cluster: "mainnet".to_owned(),
			rpc_url: "https://api.mainnet-beta.solana.com".to_owned(),
			executable_sha256: "a".repeat(64),
			freezes: true,
			versions: BTreeMap::from([(key.clone(), 0)]),
			pins: BTreeMap::from([(key.clone(), vec![pin0.clone()])]),
			buffer_address: None,
			environment: None,
		});
		assert_eq!(ledger.highest_frozen_version(&key), Some(0));
		assert!(ledger.validate().is_ok());

		// Pending pin for contract absent from versions.
		let mut extra_pin = ledger.clone();
		extra_pin
			.pending
			.as_mut()
			.unwrap()
			.pins
			.insert("account:1:02".to_owned(), vec![pin0.clone()]);
		assert!(extra_pin.validate().is_err());

		// Pending pin count mismatch.
		let mut wrong_len = ledger.clone();
		wrong_len
			.pending
			.as_mut()
			.unwrap()
			.versions
			.insert(key.clone(), 1);
		assert!(wrong_len.validate().is_err());

		// Pending regresses below highest freezing receipt.
		let mut regressed = PublicationLedger::default();
		regressed
			.frozen
			.insert(key.clone(), vec![pin0.clone(), pin0.clone()]);
		regressed.receipts.push(PublicationReceipt {
			rpc_url: "https://api.mainnet-beta.solana.com".to_owned(),
			executable_sha256: "b".repeat(64),
			freezes: true,
			abandoned: false,
			environment: None,
			versions: BTreeMap::from([(key.clone(), 1)]),
		});
		regressed.pending = Some(PendingPublication {
			cluster: "mainnet".to_owned(),
			rpc_url: "https://api.mainnet-beta.solana.com".to_owned(),
			executable_sha256: "c".repeat(64),
			freezes: true,
			versions: BTreeMap::from([(key.clone(), 0)]),
			pins: BTreeMap::from([(key.clone(), vec![pin0.clone()])]),
			buffer_address: None,
			environment: None,
		});
		assert!(regressed.validate().is_err());

		// 1. Non-freezing receipt and pending publication preserve `"freezes": false` across JSON round-trip.
		let mut non_freezing = PublicationLedger::default();
		non_freezing.receipts.push(PublicationReceipt {
			rpc_url: "https://api.devnet.solana.com".to_owned(),
			executable_sha256: "d".repeat(64),
			freezes: false,
			abandoned: false,
			environment: Some("devnet".to_owned()),
			versions: BTreeMap::from([(key.clone(), 0)]),
		});
		let non_freezing_bytes =
			encode_publication_ledger(&non_freezing).expect("encode non-freezing");
		let non_freezing_json =
			std::str::from_utf8(&non_freezing_bytes).expect("utf8 non-freezing");
		assert!(non_freezing_json.contains("\"freezes\": false"));
		assert!(non_freezing_json.contains("\"environment\": \"devnet\""));
		let decoded_non_freezing =
			decode_publication_ledger(&non_freezing_bytes).expect("decode non-freezing");
		assert!(!decoded_non_freezing.receipts[0].freezes);
		assert_eq!(
			decoded_non_freezing.receipts[0].environment.as_deref(),
			Some("devnet")
		);

		// 2. `is_compatible_extension_of` rejects same process account count with different process hash.
		let mut proc_pin_a = pin0.clone();
		proc_pin_a.process_sha256 = Some("a".repeat(64));
		proc_pin_a.process_accounts = Some(2);
		let mut proc_pin_b = proc_pin_a.clone();
		proc_pin_b.process_sha256 = Some("b".repeat(64));
		assert!(proc_pin_a.is_compatible_extension_of(&proc_pin_a));
		assert!(!proc_pin_b.is_compatible_extension_of(&proc_pin_a));

		// 3. Repeated freezing receipt and freezing pending publication at the exact same version are valid.
		let mut same_ver = PublicationLedger::default();
		same_ver.frozen.insert(key.clone(), vec![pin0.clone()]);
		same_ver.receipts.push(PublicationReceipt {
			rpc_url: "https://api.mainnet-beta.solana.com".to_owned(),
			executable_sha256: "a".repeat(64),
			freezes: true,
			abandoned: false,
			environment: None,
			versions: BTreeMap::from([(key.clone(), 0)]),
		});
		same_ver.receipts.push(PublicationReceipt {
			rpc_url: "https://api.mainnet-beta.solana.com".to_owned(),
			executable_sha256: "b".repeat(64),
			freezes: true,
			abandoned: false,
			environment: None,
			versions: BTreeMap::from([(key.clone(), 0)]),
		});
		same_ver.pending = Some(PendingPublication {
			cluster: "mainnet".to_owned(),
			rpc_url: "https://api.mainnet-beta.solana.com".to_owned(),
			executable_sha256: "c".repeat(64),
			freezes: true,
			versions: BTreeMap::from([(key.clone(), 0)]),
			pins: BTreeMap::from([(key, vec![pin0])]),
			buffer_address: None,
			environment: None,
		});
		assert!(same_ver.validate().is_ok());

		// 4. Compact schema allows fixed `PodOption<PodU64>` header field and rejects nested dynamic `Option<Option<String<8>>>` with exact error.
		let compact_with_fixed_opt = DataSchema::try_new(
			LayoutKind::Compact,
			vec![
				FieldSchema {
					name: "opt_header".to_owned(),
					rust_type: "PodOption<PodU64>".to_owned(),
				},
				FieldSchema {
					name: "label".to_owned(),
					rust_type: "String<8>".to_owned(),
				},
			],
		);
		assert!(compact_with_fixed_opt.is_ok());

		let nested_dynamic_err = DataSchema::try_new(
			LayoutKind::Compact,
			vec![FieldSchema {
				name: "bad".to_owned(),
				rust_type: "Option<Option<String<8>>>".to_owned(),
			}],
		)
		.expect_err("nested dynamic compact must fail");
		assert!(
			nested_dynamic_err.contains("nested dynamic compact"),
			"unexpected error: {nested_dynamic_err}"
		);
	}
}
