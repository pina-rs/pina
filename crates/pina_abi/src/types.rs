//! Unified closed wire-type grammar shared by `pina_abi`, `pina_macros`, and
//! `pina_cli`.
//!
//! Every consumer parses `PinaPod` schema types through [`WireType`] so fixed
//! sizing, compact tail layout, wire-equality comparison, Codama IDL mapping,
//! and historical migration codegen can never drift apart.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use serde::Deserialize;
use serde::Serialize;

use crate::FieldSchema;

/// Maximum nested generic depth accepted by the wire-type grammar.
///
/// Real schemas stay within a handful of levels; the bound keeps hostile type
/// strings in a decoded manifest from driving unbounded recursion.
pub const MAX_TYPE_NESTING_DEPTH: usize = 32;

/// Backing unsigned integer width of a `#[pod]` or `#[derive(PinaPod)]` enum.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum EnumRepr {
	/// `#[repr(u8)]` (1 byte).
	U8,
	/// `#[repr(u16)]` (2 bytes).
	U16,
	/// `#[repr(u32)]` (4 bytes).
	U32,
	/// `#[repr(u64)]` (8 bytes).
	U64,
}

impl EnumRepr {
	/// Storage width in bytes.
	#[must_use]
	pub const fn bytes(self) -> usize {
		match self {
			Self::U8 => 1,
			Self::U16 => 2,
			Self::U32 => 4,
			Self::U64 => 8,
		}
	}

	/// Resolve an integer representation from its byte width.
	#[must_use]
	pub const fn from_bytes(bytes: usize) -> Option<Self> {
		match bytes {
			1 => Some(Self::U8),
			2 => Some(Self::U16),
			4 => Some(Self::U32),
			8 => Some(Self::U64),
			_ => None,
		}
	}

	/// Largest discriminant representable by this width.
	#[must_use]
	pub const fn max_discriminant(self) -> u64 {
		match self {
			Self::U8 => u8::MAX as u64,
			Self::U16 => u16::MAX as u64,
			Self::U32 => u32::MAX as u64,
			Self::U64 => u64::MAX,
		}
	}
}

/// One unit variant of a `#[pod]` or `#[derive(PinaPod)]` enum in the ABI manifest.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
#[serde(deny_unknown_fields)]
pub struct EnumVariantSchema {
	/// Rust variant name.
	pub name: String,
	/// Explicit wire discriminant value.
	pub value: u64,
}

/// A named user-defined `PinaPod` type recorded in `manifest.definedTypes`.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum DefinedTypeSchema {
	/// Unit-only `#[pod]` or `#[derive(PinaPod)]` enum with explicit integer representation.
	Enum {
		/// Backing little-endian integer width.
		repr: EnumRepr,
		/// Exhaustive list of valid wire variants.
		variants: Vec<EnumVariantSchema>,
	},
	/// Reusable fixed-layout `#[pod]` struct with named fields in wire order.
	Struct {
		/// Named fields in physical declaration order.
		fields: Vec<FieldSchema>,
	},
}

#[derive(Clone, Copy)]
struct ResolvedLayout {
	size: usize,
	depth: usize,
	allows_zero: bool,
}

impl DefinedTypeSchema {
	/// Storage size in bytes, resolving nested user-defined types against `defined_types`.
	#[must_use]
	pub fn fixed_size(&self, defined_types: &BTreeMap<String, Self>) -> Option<usize> {
		self.resolve_layout(defined_types).map(|layout| layout.size)
	}

	/// Whether an all-zero byte slice of [`Self::fixed_size`] bytes is a valid
	/// wire representation of this type.
	#[must_use]
	pub fn allows_zero_bytes(&self, defined_types: &BTreeMap<String, Self>) -> bool {
		self.resolve_layout(defined_types)
			.is_some_and(|layout| layout.allows_zero)
	}

	fn resolve_layout(&self, defined_types: &BTreeMap<String, Self>) -> Option<ResolvedLayout> {
		let mut visiting = BTreeSet::new();
		let mut memo = BTreeMap::new();
		self.resolve_layout_inner(
			defined_types,
			&mut visiting,
			MAX_TYPE_NESTING_DEPTH,
			&mut memo,
		)
	}

	fn resolve_layout_inner<'a>(
		&self,
		defined_types: &'a BTreeMap<String, Self>,
		visiting: &mut BTreeSet<&'a str>,
		remaining_depth: usize,
		memo: &mut BTreeMap<&'a str, ResolvedLayout>,
	) -> Option<ResolvedLayout> {
		match self {
			Self::Enum { repr, variants } => {
				Some(ResolvedLayout {
					size: repr.bytes(),
					depth: 0,
					allows_zero: variants.iter().any(|variant| variant.value == 0),
				})
			}
			Self::Struct { fields } => {
				if fields.is_empty() {
					return None;
				}
				let mut total = 0_usize;
				let mut max_depth = 0_usize;
				let mut allows_zero = true;
				for field in fields {
					let wire = WireType::parse(&field.rust_type).ok()?;
					let layout =
						wire.resolve_layout_inner(defined_types, visiting, remaining_depth, memo)?;
					total = total.checked_add(layout.size)?;
					max_depth = max_depth.max(layout.depth);
					allows_zero &= layout.allows_zero;
				}
				Some(ResolvedLayout {
					size: total,
					depth: max_depth,
					allows_zero,
				})
			}
		}
	}

	/// Validate a standalone defined type without resolving external references.
	pub fn validate(&self, name: &str) -> Result<(), String> {
		self.validate_with_defined(name, &BTreeMap::new())
	}

	/// Validate identifiers, uniqueness, representation bounds, nested type
	/// references, acyclicity, and non-overflowing byte size.
	pub fn validate_with_defined(
		&self,
		name: &str,
		defined_types: &BTreeMap<String, Self>,
	) -> Result<(), String> {
		let mut visiting = BTreeSet::new();
		let mut validated = BTreeMap::new();
		self.validate_inner(
			name,
			defined_types,
			&mut visiting,
			MAX_TYPE_NESTING_DEPTH,
			&mut validated,
		)
		.map(|_| ())
	}

	fn validate_inner<'a>(
		&self,
		name: &'a str,
		defined_types: &'a BTreeMap<String, Self>,
		visiting: &mut BTreeSet<&'a str>,
		remaining_depth: usize,
		validated: &mut BTreeMap<&'a str, usize>,
	) -> Result<usize, String> {
		if name.starts_with("r#") || syn::parse_str::<syn::Ident>(name).is_err() {
			return Err(format!(
				"defined type `{name}` is not a valid plain Rust identifier"
			));
		}
		match self {
			Self::Enum { repr, variants } => {
				if variants.is_empty() {
					return Err(format!(
						"defined enum `{name}` must declare at least one variant"
					));
				}
				let mut names = BTreeSet::new();
				let mut values = BTreeSet::new();
				let max = repr.max_discriminant();
				for variant in variants {
					if variant.name.starts_with("r#")
						|| syn::parse_str::<syn::Ident>(&variant.name).is_err()
					{
						return Err(format!(
							"defined enum `{name}` variant `{}` is not a valid Rust identifier",
							variant.name
						));
					}
					if !names.insert(variant.name.as_str()) {
						return Err(format!(
							"defined enum `{name}` contains duplicate variant `{}`",
							variant.name
						));
					}
					if variant.value > max {
						return Err(format!(
							"defined enum `{name}` variant `{}` value {} exceeds {:?} maximum \
							 {max}",
							variant.name, variant.value, repr
						));
					}
					if !values.insert(variant.value) {
						return Err(format!(
							"defined enum `{name}` contains duplicate discriminant value {}",
							variant.value
						));
					}
				}
				validated.insert(name, 0);
				Ok(0)
			}
			Self::Struct { fields } => {
				if fields.is_empty() {
					return Err(format!(
						"defined struct `{name}` must declare at least one field"
					));
				}
				visiting.insert(name);
				let mut seen_fields = BTreeSet::new();
				let mut max_depth = 0_usize;
				for field in fields {
					if field.name.starts_with("r#")
						|| syn::parse_str::<syn::Ident>(&field.name).is_err()
					{
						visiting.remove(name);
						return Err(format!(
							"defined struct `{name}` field `{}` is not a valid Rust identifier",
							field.name
						));
					}
					if !seen_fields.insert(field.name.as_str()) {
						visiting.remove(name);
						return Err(format!(
							"defined struct `{name}` contains duplicate field `{}`",
							field.name
						));
					}
					let wire = WireType::parse(&field.rust_type).map_err(|error| {
						visiting.remove(name);
						format!(
							"defined struct `{name}` field `{}` has invalid ABI type `{}`: {error}",
							field.name, field.rust_type
						)
					})?;
					let mut refs = BTreeSet::new();
					wire.collect_defined_type_refs(&mut refs);
					for dep_key in refs {
						if visiting.contains(dep_key) {
							visiting.remove(name);
							return Err(format!(
								"defined struct `{name}` contains a cyclic reference through \
								 `{dep_key}`"
							));
						}
						let Some((stored_key, dep_schema)) = defined_types.get_key_value(dep_key)
						else {
							visiting.remove(name);
							return Err(format!(
								"defined struct `{name}` field `{}` references unknown defined \
								 type `{dep_key}`",
								field.name
							));
						};
						let Some(next_depth) = remaining_depth.checked_sub(1) else {
							visiting.remove(name);
							return Err(format!(
								"defined struct `{name}` exceeds maximum nesting depth of \
								 {MAX_TYPE_NESTING_DEPTH}"
							));
						};
						let dep_depth =
							if let Some(&cached_depth) = validated.get(stored_key.as_str()) {
								if cached_depth > next_depth {
									visiting.remove(name);
									return Err(format!(
										"defined struct `{name}` exceeds maximum nesting depth of \
									 {MAX_TYPE_NESTING_DEPTH}"
									));
								}
								cached_depth
							} else {
								dep_schema.validate_inner(
									stored_key.as_str(),
									defined_types,
									visiting,
									next_depth,
									validated,
								)?
							};
						max_depth = max_depth.max(dep_depth + 1);
					}
				}
				visiting.remove(name);
				if self.fixed_size(defined_types).is_none() {
					return Err(format!(
						"defined struct `{name}` fixed byte size overflowed"
					));
				}
				validated.insert(name, max_depth);
				Ok(max_depth)
			}
		}
	}
}

/// Fixed-point backing integer family from the `fixed` crate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FixedPointKind {
	I8,
	U8,
	I16,
	U16,
	I32,
	U32,
	I64,
	U64,
	I128,
	U128,
}

impl FixedPointKind {
	/// Parse a `Fixed*` schema type name.
	#[must_use]
	pub fn parse(name: &str) -> Option<Self> {
		match name {
			"FixedI8" => Some(Self::I8),
			"FixedU8" => Some(Self::U8),
			"FixedI16" => Some(Self::I16),
			"FixedU16" => Some(Self::U16),
			"FixedI32" => Some(Self::I32),
			"FixedU32" => Some(Self::U32),
			"FixedI64" => Some(Self::I64),
			"FixedU64" => Some(Self::U64),
			"FixedI128" => Some(Self::I128),
			"FixedU128" => Some(Self::U128),
			_ => None,
		}
	}

	/// Canonical Rust type name.
	#[must_use]
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::I8 => "FixedI8",
			Self::U8 => "FixedU8",
			Self::I16 => "FixedI16",
			Self::U16 => "FixedU16",
			Self::I32 => "FixedI32",
			Self::U32 => "FixedU32",
			Self::I64 => "FixedI64",
			Self::U64 => "FixedU64",
			Self::I128 => "FixedI128",
			Self::U128 => "FixedU128",
		}
	}

	/// Backing storage width in bytes.
	#[must_use]
	pub const fn bytes(self) -> usize {
		match self {
			Self::I8 | Self::U8 => 1,
			Self::I16 | Self::U16 => 2,
			Self::I32 | Self::U32 => 4,
			Self::I64 | Self::U64 => 8,
			Self::I128 | Self::U128 => 16,
		}
	}
}

/// Structured AST of Pina's closed `PinaPod` wire-type grammar.
///
/// Semantically identical Rust surface spellings (`u64` / `PodU64`,
/// `bool` / `PodBool`, `Address` / `Pubkey`, `Option<T>` / `PodOption<T>`,
/// `String<N[, P]>` / `PodString<N[, P]>`, `Vec<T, N[, P]>` /
/// `PodVec<T, N[, P]>`) parse to the same `WireType` value.
///
/// `Address` remains distinct from `[u8; 32]` so swapping a public-key field
/// with raw bytes triggers an ABI change instead of silently breaking generated
/// clients.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum WireType {
	U8,
	I8,
	U16,
	I16,
	U32,
	I32,
	U64,
	I64,
	U128,
	I128,
	F32,
	F64,
	Bool,
	/// 32-byte Solana public key (`Address` or `Pubkey`).
	Address,
	/// `fixed` crate scalar (`FixedU64<U16>`, etc.).
	FixedPoint {
		kind: FixedPointKind,
		frac: String,
	},
	/// Fixed-length array `[T; N]`.
	Array {
		element: Box<WireType>,
		len: usize,
	},
	/// 1-byte tagged option (`Option<T>` or `PodOption<T>`).
	Option(Box<WireType>),
	/// Length-prefixed bounded UTF-8 string (`String<N[, P]>` or `PodString<N[, P]>`).
	String {
		capacity: usize,
		prefix_bytes: usize,
	},
	/// Length-prefixed bounded vector (`Vec<T, N[, P]>` or `PodVec<T, N[, P]>`).
	Vec {
		element: Box<WireType>,
		capacity: usize,
		prefix_bytes: usize,
	},
	/// Named user-defined `PinaPod` type (resolved against `definedTypes`).
	Defined(String),
}

impl WireType {
	/// Parse a canonicalized schema type string into a structured [`WireType`].
	///
	/// Accepts both native (`u64`, `bool`, `Address`, `Pubkey`, `Option<T>`,
	/// `String<N[, P]>`, `Vec<T, N[, P]>`) and `Pod*` (`PodU64`, `PodBool`,
	/// `PodOption<T>`, `PodString<N[, P]>`, `PodVec<T, N[, P]>`) spellings.
	pub fn parse(ty: &str) -> Result<Self, String> {
		parse_wire_type(ty.trim(), MAX_TYPE_NESTING_DEPTH)
	}

	/// Canonical wire string for hashing and equality comparison.
	///
	/// Distinct `WireType` values always format to distinct strings, and
	/// wire-equivalent surface spellings format identically.
	#[must_use]
	pub fn canonical_wire_string(&self) -> String {
		match self {
			Self::U8 => "u8".to_owned(),
			Self::I8 => "i8".to_owned(),
			Self::U16 => "u16".to_owned(),
			Self::I16 => "i16".to_owned(),
			Self::U32 => "u32".to_owned(),
			Self::I32 => "i32".to_owned(),
			Self::U64 => "u64".to_owned(),
			Self::I64 => "i64".to_owned(),
			Self::U128 => "u128".to_owned(),
			Self::I128 => "i128".to_owned(),
			Self::F32 => "f32".to_owned(),
			Self::F64 => "f64".to_owned(),
			Self::Bool => "bool".to_owned(),
			Self::Address => "Address".to_owned(),
			Self::FixedPoint { kind, frac } => format!("{}<{frac}>", kind.as_str()),
			Self::Array { element, len } => {
				format!("[{}; {len}]", element.canonical_wire_string())
			}
			Self::Option(inner) => format!("Option<{}>", inner.canonical_wire_string()),
			Self::String {
				capacity,
				prefix_bytes: 1,
			} => format!("String<{capacity}>"),
			Self::String {
				capacity,
				prefix_bytes,
			} => format!("String<{capacity}, {prefix_bytes}>"),
			Self::Vec {
				element,
				capacity,
				prefix_bytes: 2,
			} => format!("Vec<{}, {capacity}>", element.canonical_wire_string()),
			Self::Vec {
				element,
				capacity,
				prefix_bytes,
			} => {
				format!(
					"Vec<{}, {capacity}, {prefix_bytes}>",
					element.canonical_wire_string()
				)
			}
			Self::Defined(name) => defined_type_key(name).to_owned(),
		}
	}

	/// Exact storage size in fixed layout (or inline header of compact layout).
	///
	/// Resolves [`WireType::Defined`] entries against `defined_types` with cycle
	/// detection, nesting depth bounds, and memoization.
	#[must_use]
	pub fn fixed_size(&self, defined_types: &BTreeMap<String, DefinedTypeSchema>) -> Option<usize> {
		self.resolve_layout(defined_types).map(|layout| layout.size)
	}

	/// Whether an all-zero byte slice of [`Self::fixed_size`] bytes is a valid
	/// wire representation of this type.
	///
	/// Automatic migrations only zero-fill newly added fields when this returns
	/// `true`. Types containing a non-zero-based `#[pod]` enum directly or
	/// inside a struct or non-empty array return `false` so migrations fail
	/// closed to a manual initializer instead of writing invalid account bytes.
	/// `Option<T>`, `String<N>`, `Vec<T, N>`, and `[T; 0]` accept all-zero
	/// bytes (tag `0 == None` or length `0 == empty`) once their layout is
	/// proven finite and well-defined.
	#[must_use]
	pub fn allows_zero_bytes(&self, defined_types: &BTreeMap<String, DefinedTypeSchema>) -> bool {
		self.resolve_layout(defined_types)
			.is_some_and(|layout| layout.allows_zero)
	}

	fn resolve_layout(
		&self,
		defined_types: &BTreeMap<String, DefinedTypeSchema>,
	) -> Option<ResolvedLayout> {
		let mut visiting = BTreeSet::new();
		let mut memo = BTreeMap::new();
		self.resolve_layout_inner(
			defined_types,
			&mut visiting,
			MAX_TYPE_NESTING_DEPTH,
			&mut memo,
		)
	}

	fn resolve_layout_inner<'a>(
		&self,
		defined_types: &'a BTreeMap<String, DefinedTypeSchema>,
		visiting: &mut BTreeSet<&'a str>,
		remaining_depth: usize,
		memo: &mut BTreeMap<&'a str, ResolvedLayout>,
	) -> Option<ResolvedLayout> {
		let leaf = |size| {
			Some(ResolvedLayout {
				size,
				depth: 0,
				allows_zero: true,
			})
		};
		match self {
			Self::U8 | Self::I8 | Self::Bool => leaf(1),
			Self::U16 | Self::I16 => leaf(2),
			Self::U32 | Self::I32 | Self::F32 => leaf(4),
			Self::U64 | Self::I64 | Self::F64 => leaf(8),
			Self::U128 | Self::I128 => leaf(16),
			Self::Address => leaf(32),
			Self::FixedPoint { kind, .. } => leaf(kind.bytes()),
			Self::Array { element, len } => {
				let inner =
					element.resolve_layout_inner(defined_types, visiting, remaining_depth, memo)?;
				Some(ResolvedLayout {
					size: inner.size.checked_mul(*len)?,
					depth: inner.depth,
					allows_zero: *len == 0 || inner.allows_zero,
				})
			}
			Self::Option(inner) => {
				let inner =
					inner.resolve_layout_inner(defined_types, visiting, remaining_depth, memo)?;
				Some(ResolvedLayout {
					size: inner.size.checked_add(1)?,
					depth: inner.depth,
					allows_zero: true,
				})
			}
			Self::String {
				capacity,
				prefix_bytes,
			} => {
				validate_compact_prefix(*capacity, *prefix_bytes).ok()?;
				leaf(capacity.checked_add(*prefix_bytes)?)
			}
			Self::Vec {
				element,
				capacity,
				prefix_bytes,
			} => {
				validate_compact_prefix(*capacity, *prefix_bytes).ok()?;
				let inner =
					element.resolve_layout_inner(defined_types, visiting, remaining_depth, memo)?;
				Some(ResolvedLayout {
					size: inner
						.size
						.checked_mul(*capacity)?
						.checked_add(*prefix_bytes)?,
					depth: inner.depth,
					allows_zero: true,
				})
			}
			Self::Defined(name) => {
				let (stored_key, schema) = defined_types.get_key_value(defined_type_key(name))?;
				let stored_key = stored_key.as_str();
				let child_budget = remaining_depth.checked_sub(1)?;
				if let Some(&cached) = memo.get(stored_key) {
					if cached.depth > child_budget {
						return None;
					}
					return Some(ResolvedLayout {
						size: cached.size,
						depth: cached.depth + 1,
						allows_zero: cached.allows_zero,
					});
				}
				if !visiting.insert(stored_key) {
					return None;
				}
				let resolved =
					schema.resolve_layout_inner(defined_types, visiting, child_budget, memo);
				visiting.remove(stored_key);
				let resolved = resolved?;
				memo.insert(stored_key, resolved);
				Some(ResolvedLayout {
					size: resolved.size,
					depth: resolved.depth + 1,
					allows_zero: resolved.allows_zero,
				})
			}
		}
	}

	/// Whether this type contains a dynamic compact collection (`String` or `Vec`).
	#[must_use]
	pub fn contains_dynamic_compact(&self) -> bool {
		match self {
			Self::String { .. } | Self::Vec { .. } => true,
			Self::Option(inner) => inner.contains_dynamic_compact(),
			Self::Array { element, .. } => element.contains_dynamic_compact(),
			_ => false,
		}
	}

	/// Collect every named `Defined` type key referenced directly by this type.
	pub fn collect_defined_type_refs<'a>(&'a self, out: &mut BTreeSet<&'a str>) {
		match self {
			Self::Defined(name) => {
				out.insert(defined_type_key(name));
			}
			Self::Array { element, .. } | Self::Vec { element, .. } => {
				element.collect_defined_type_refs(out);
			}
			Self::Option(inner) => inner.collect_defined_type_refs(out),
			_ => {}
		}
	}

	/// Collect every named `Defined` type key transitively reachable from this
	/// type through `defined_types`.
	pub fn collect_defined_type_refs_transitive<'a>(
		&self,
		defined_types: &'a BTreeMap<String, DefinedTypeSchema>,
		out: &mut BTreeSet<&'a str>,
	) {
		let mut pending = Vec::new();
		let mut direct = BTreeSet::new();
		self.collect_defined_type_refs(&mut direct);
		for key in direct {
			if let Some((stored_key, _)) = defined_types.get_key_value(key)
				&& out.insert(stored_key.as_str())
			{
				pending.push(stored_key.as_str());
			}
		}
		while let Some(key) = pending.pop() {
			let Some(DefinedTypeSchema::Struct { fields }) = defined_types.get(key) else {
				continue;
			};
			for field in fields {
				let Ok(parsed) = Self::parse(&field.rust_type) else {
					continue;
				};
				let mut nested = BTreeSet::new();
				parsed.collect_defined_type_refs(&mut nested);
				for nested_key in nested {
					if let Some((stored_key, _)) = defined_types.get_key_value(nested_key)
						&& out.insert(stored_key.as_str())
					{
						pending.push(stored_key.as_str());
					}
				}
			}
		}
	}
}

/// Terminal type identifier used as the lookup key in `manifest.definedTypes`.
///
/// A module-qualified Rust path such as `types::OrderStatus` maps to
/// `"OrderStatus"`.
#[must_use]
pub fn defined_type_key(name: &str) -> &str {
	name.rsplit("::").next().unwrap_or(name)
}

/// Validate that `prefix_bytes` is in `{1, 2, 4, 8}` and can represent `capacity`.
pub(crate) fn validate_compact_prefix(capacity: usize, prefix_bytes: usize) -> Result<(), String> {
	let fits = match prefix_bytes {
		1 => u8::try_from(capacity).is_ok(),
		2 => u16::try_from(capacity).is_ok(),
		4 => u32::try_from(capacity).is_ok(),
		8 => true,
		_ => return Err(format!("invalid compact prefix width {prefix_bytes}")),
	};
	if !fits {
		return Err(format!(
			"compact capacity {capacity} cannot be represented by a {prefix_bytes}-byte prefix"
		));
	}
	Ok(())
}

pub(crate) fn parse_compact_prefix(value: &str) -> Result<usize, String> {
	let prefix = value
		.parse::<usize>()
		.map_err(|_| format!("invalid compact prefix width `{value}`"))?;
	if !matches!(prefix, 1 | 2 | 4 | 8) {
		return Err(format!(
			"compact prefix width must be 1, 2, 4, or 8 bytes, got {prefix}"
		));
	}
	Ok(prefix)
}

pub(crate) fn parse_array(ty: &str) -> Option<(&str, usize)> {
	let inner = ty.strip_prefix('[')?.strip_suffix(']')?;
	let (element, length) = inner.rsplit_once(';')?;
	Some((element.trim(), length.trim().parse().ok()?))
}

pub(crate) fn parse_generic(ty: &str) -> Option<(&str, Vec<&str>)> {
	let open = ty.find('<')?;
	let close = ty.rfind('>')?;
	if close + 1 != ty.len() {
		return None;
	}
	let mut arguments = Vec::new();
	let mut depth = 0_usize;
	let mut start = open + 1;
	for (relative, character) in ty[open + 1..close].char_indices() {
		let index = open + 1 + relative;
		match character {
			'<' | '[' | '(' => depth = depth.checked_add(1)?,
			'>' | ']' | ')' => depth = depth.checked_sub(1)?,
			',' if depth == 0 => {
				arguments.push(ty[start..index].trim());
				start = index + 1;
			}
			_ => {}
		}
	}
	if depth != 0 {
		return None;
	}
	arguments.push(ty[start..close].trim());
	if arguments.iter().any(|argument| argument.is_empty()) {
		return None;
	}
	Some((ty[..open].trim(), arguments))
}

fn parse_nested_wire_type(inner: &str, remaining_depth: usize) -> Result<WireType, String> {
	let Some(next_depth) = remaining_depth.checked_sub(1) else {
		return Err(format!(
			"type `{inner}` exceeds maximum nesting depth of {MAX_TYPE_NESTING_DEPTH}"
		));
	};
	parse_wire_type(inner, next_depth)
}

fn parse_wire_type(ty: &str, remaining_depth: usize) -> Result<WireType, String> {
	if ty.is_empty() {
		return Err("empty type name".to_owned());
	}

	match ty {
		"u8" => return Ok(WireType::U8),
		"i8" => return Ok(WireType::I8),
		"u16" => return Ok(WireType::U16),
		"i16" => return Ok(WireType::I16),
		"u32" => return Ok(WireType::U32),
		"i32" => return Ok(WireType::I32),
		"u64" => return Ok(WireType::U64),
		"i64" => return Ok(WireType::I64),
		"u128" => return Ok(WireType::U128),
		"i128" => return Ok(WireType::I128),
		"f32" => return Ok(WireType::F32),
		"f64" => return Ok(WireType::F64),
		"bool" => return Ok(WireType::Bool),
		_ => {}
	}
	if is_valid_type_path(ty) {
		match defined_type_key(ty) {
			"PodU16" => return Ok(WireType::U16),
			"PodI16" => return Ok(WireType::I16),
			"PodU32" => return Ok(WireType::U32),
			"PodI32" => return Ok(WireType::I32),
			"PodU64" => return Ok(WireType::U64),
			"PodI64" => return Ok(WireType::I64),
			"PodU128" => return Ok(WireType::U128),
			"PodI128" => return Ok(WireType::I128),
			"PodBool" => return Ok(WireType::Bool),
			"Address" | "Pubkey" => return Ok(WireType::Address),
			_ => {}
		}
	}

	if ty.starts_with('[') {
		let Some((element, len)) = parse_array(ty) else {
			return Err(format!("invalid array type `{ty}`"));
		};
		let element = parse_nested_wire_type(element, remaining_depth)?;
		return Ok(WireType::Array {
			element: Box::new(element),
			len,
		});
	}

	if let Some((name, arguments)) = parse_generic(ty) {
		let terminal = defined_type_key(name);
		match terminal {
			"Option" | "PodOption" => {
				let [inner] = arguments.as_slice() else {
					return Err(format!(
						"invalid `{name}` type `{ty}`: expected 1 type argument"
					));
				};
				return Ok(WireType::Option(Box::new(parse_nested_wire_type(
					inner,
					remaining_depth,
				)?)));
			}
			"String" | "PodString" => {
				let capacity = arguments[0]
					.parse::<usize>()
					.map_err(|_| format!("invalid `{name}` capacity in `{ty}`"))?;
				let prefix_bytes = match &arguments[1..] {
					[] => 1,
					[prefix] => parse_compact_prefix(prefix)?,
					_ => return Err(format!("invalid `{name}` type `{ty}`")),
				};
				validate_compact_prefix(capacity, prefix_bytes)?;
				return Ok(WireType::String {
					capacity,
					prefix_bytes,
				});
			}
			"Vec" | "PodVec" => {
				let [element, capacity, rest @ ..] = arguments.as_slice() else {
					return Err(format!("invalid `{name}` type `{ty}`"));
				};
				let element = parse_nested_wire_type(element, remaining_depth)?;
				let capacity = capacity
					.parse::<usize>()
					.map_err(|_| format!("invalid `{name}` capacity in `{ty}`"))?;
				let prefix_bytes = match rest {
					[] => 2,
					[prefix] => parse_compact_prefix(prefix)?,
					_ => return Err(format!("invalid `{name}` type `{ty}`")),
				};
				validate_compact_prefix(capacity, prefix_bytes)?;
				return Ok(WireType::Vec {
					element: Box::new(element),
					capacity,
					prefix_bytes,
				});
			}
			other => {
				if let Some(kind) = FixedPointKind::parse(other) {
					let [frac] = arguments.as_slice() else {
						return Err(format!(
							"`{ty}` requires exactly one fractional-bits parameter, for example \
							 `{other}<U16>`"
						));
					};
					return Ok(WireType::FixedPoint {
						kind,
						frac: (*frac).to_owned(),
					});
				}
				return Err(format!("unsupported generic ABI type `{ty}`"));
			}
		}
	}

	// Reject bare reserved container names without generic arguments and
	// platform-dependent/unsupported Rust primitives.
	if matches!(
		ty,
		"usize"
			| "isize" | "char"
			| "str" | "Option"
			| "PodOption"
			| "String"
			| "PodString"
			| "Vec" | "PodVec"
			| "FixedI8"
			| "FixedU8"
			| "FixedI16"
			| "FixedU16"
			| "FixedI32"
			| "FixedU32"
			| "FixedI64"
			| "FixedU64"
			| "FixedI128"
			| "FixedU128"
	) {
		return Err(format!("unsupported ABI type `{ty}`"));
	}

	// Otherwise a plain or module-qualified identifier naming a user-defined
	// `PinaPod` type (e.g. `OrderStatus` or `types::OrderStatus`).
	if is_valid_type_path(ty) {
		return Ok(WireType::Defined(ty.to_owned()));
	}

	Err(format!("unsupported ABI type `{ty}`"))
}

fn is_valid_type_path(ty: &str) -> bool {
	ty.split("::").all(|segment| {
		!segment.is_empty()
			&& !segment.starts_with("r#")
			&& syn::parse_str::<syn::Ident>(segment).is_ok()
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn enum_repr_and_defined_type_schema_validate_all_bounds() {
		for (repr, bytes, max) in [
			(EnumRepr::U8, 1, u64::from(u8::MAX)),
			(EnumRepr::U16, 2, u64::from(u16::MAX)),
			(EnumRepr::U32, 4, u64::from(u32::MAX)),
			(EnumRepr::U64, 8, u64::MAX),
		] {
			assert_eq!(repr.bytes(), bytes);
			assert_eq!(EnumRepr::from_bytes(bytes), Some(repr));
			assert_eq!(repr.max_discriminant(), max);
		}
		assert_eq!(EnumRepr::from_bytes(3), None);

		let valid = DefinedTypeSchema::Enum {
			repr: EnumRepr::U8,
			variants: vec![
				EnumVariantSchema {
					name: "Active".to_owned(),
					value: 0,
				},
				EnumVariantSchema {
					name: "Paused".to_owned(),
					value: 255,
				},
			],
		};
		assert_eq!(valid.fixed_size(&BTreeMap::new()), Some(1));
		assert_eq!(valid.validate("Status"), Ok(()));
		assert!(valid.validate("r#type").is_err());
		assert!(valid.validate("1Bad").is_err());

		let empty = DefinedTypeSchema::Enum {
			repr: EnumRepr::U8,
			variants: Vec::new(),
		};
		assert!(
			empty
				.validate("Status")
				.unwrap_err()
				.contains("at least one")
		);

		let dup_name = DefinedTypeSchema::Enum {
			repr: EnumRepr::U8,
			variants: vec![
				EnumVariantSchema {
					name: "A".to_owned(),
					value: 0,
				},
				EnumVariantSchema {
					name: "A".to_owned(),
					value: 1,
				},
			],
		};
		assert!(
			dup_name
				.validate("Status")
				.unwrap_err()
				.contains("duplicate variant")
		);

		let dup_val = DefinedTypeSchema::Enum {
			repr: EnumRepr::U8,
			variants: vec![
				EnumVariantSchema {
					name: "A".to_owned(),
					value: 0,
				},
				EnumVariantSchema {
					name: "B".to_owned(),
					value: 0,
				},
			],
		};
		assert!(
			dup_val
				.validate("Status")
				.unwrap_err()
				.contains("duplicate discriminant")
		);

		let overflow = DefinedTypeSchema::Enum {
			repr: EnumRepr::U8,
			variants: vec![EnumVariantSchema {
				name: "Big".to_owned(),
				value: 256,
			}],
		};
		assert!(overflow.validate("Status").unwrap_err().contains("exceeds"));

		let bad_variant = DefinedTypeSchema::Enum {
			repr: EnumRepr::U8,
			variants: vec![EnumVariantSchema {
				name: "r#match".to_owned(),
				value: 0,
			}],
		};
		assert!(
			bad_variant
				.validate("Status")
				.unwrap_err()
				.contains("not a valid Rust identifier")
		);
	}

	#[test]
	fn defined_struct_validation_sizing_zero_bytes_and_transitive_refs() {
		fn field(name: &str, rust_type: &str) -> FieldSchema {
			FieldSchema {
				name: name.to_owned(),
				rust_type: rust_type.to_owned(),
			}
		}

		let mut defined = BTreeMap::new();
		defined.insert(
			"OrderSide".to_owned(),
			DefinedTypeSchema::Enum {
				repr: EnumRepr::U8,
				variants: vec![
					EnumVariantSchema {
						name: "Bid".to_owned(),
						value: 0,
					},
					EnumVariantSchema {
						name: "Ask".to_owned(),
						value: 1,
					},
				],
			},
		);
		defined.insert(
			"NonZeroTier".to_owned(),
			DefinedTypeSchema::Enum {
				repr: EnumRepr::U16,
				variants: vec![EnumVariantSchema {
					name: "Bronze".to_owned(),
					value: 1,
				}],
			},
		);
		defined.insert(
			"FeeTier".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![
					field("bps", "u16"),
					field("side", "OrderSide"),
					field("label", "String<8>"),
				],
			},
		);
		defined.insert(
			"FeeSchedule".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![
					field("primary", "FeeTier"),
					field("secondary", "FeeTier"),
					field("optional_tier", "Option<NonZeroTier>"),
				],
			},
		);
		defined.insert(
			"StrictSchedule".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![field("tier", "NonZeroTier")],
			},
		);

		assert_eq!(defined["FeeTier"].fixed_size(&defined), Some(12));
		assert_eq!(
			defined["FeeSchedule"].fixed_size(&defined),
			Some(12 + 12 + 3)
		);
		assert_eq!(
			defined["FeeSchedule"].validate_with_defined("FeeSchedule", &defined),
			Ok(())
		);
		assert!(defined["FeeSchedule"].allows_zero_bytes(&defined));
		assert!(!defined["StrictSchedule"].allows_zero_bytes(&defined));
		assert!(
			WireType::parse("FeeSchedule")
				.unwrap()
				.allows_zero_bytes(&defined)
		);
		assert!(
			!WireType::parse("StrictSchedule")
				.unwrap()
				.allows_zero_bytes(&defined)
		);
		assert!(
			!WireType::parse("UnknownType")
				.unwrap()
				.allows_zero_bytes(&defined)
		);
		assert!(
			WireType::parse("[StrictSchedule; 0]")
				.unwrap()
				.allows_zero_bytes(&defined)
		);
		assert!(
			!WireType::parse("[StrictSchedule; 2]")
				.unwrap()
				.allows_zero_bytes(&defined)
		);

		// Transitive refs pull in FeeSchedule -> FeeTier -> OrderSide and NonZeroTier.
		let mut transitive = BTreeSet::new();
		WireType::parse("Option<[FeeSchedule; 2]>")
			.unwrap()
			.collect_defined_type_refs_transitive(&defined, &mut transitive);
		assert_eq!(
			transitive,
			BTreeSet::from(["FeeSchedule", "FeeTier", "OrderSide", "NonZeroTier"])
		);

		// Struct validation error paths.
		let empty_struct = DefinedTypeSchema::Struct { fields: Vec::new() };
		assert!(empty_struct.fixed_size(&defined).is_none());
		assert!(!empty_struct.allows_zero_bytes(&defined));
		assert!(
			empty_struct
				.validate("Empty")
				.unwrap_err()
				.contains("at least one field")
		);

		let bad_field_name = DefinedTypeSchema::Struct {
			fields: vec![field("r#match", "u8")],
		};
		assert!(
			bad_field_name
				.validate("Bad")
				.unwrap_err()
				.contains("not a valid Rust identifier")
		);

		let dup_field = DefinedTypeSchema::Struct {
			fields: vec![field("x", "u8"), field("x", "u16")],
		};
		assert!(
			dup_field
				.validate("Dup")
				.unwrap_err()
				.contains("duplicate field")
		);

		let bad_field_type = DefinedTypeSchema::Struct {
			fields: vec![field("x", "usize")],
		};
		assert!(
			bad_field_type
				.validate("BadTy")
				.unwrap_err()
				.contains("invalid ABI type")
		);

		let unknown_ref = DefinedTypeSchema::Struct {
			fields: vec![field("x", "MissingType")],
		};
		assert!(
			unknown_ref
				.validate_with_defined("HasMissing", &defined)
				.unwrap_err()
				.contains("unknown defined type")
		);

		// Cycle detection in validation, fixed_size, allows_zero_bytes, and transitive refs.
		let mut cyclic = BTreeMap::new();
		cyclic.insert(
			"NodeA".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![field("b", "NodeB")],
			},
		);
		cyclic.insert(
			"NodeB".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![field("a", "NodeA")],
			},
		);
		assert!(
			cyclic["NodeA"]
				.validate_with_defined("NodeA", &cyclic)
				.unwrap_err()
				.contains("cyclic reference")
		);
		assert!(
			WireType::parse("NodeA")
				.unwrap()
				.fixed_size(&cyclic)
				.is_none()
		);
		assert!(!WireType::parse("NodeA").unwrap().allows_zero_bytes(&cyclic));
		let mut cyclic_refs = BTreeSet::new();
		WireType::parse("NodeA")
			.unwrap()
			.collect_defined_type_refs_transitive(&cyclic, &mut cyclic_refs);
		assert_eq!(cyclic_refs, BTreeSet::from(["NodeA", "NodeB"]));

		// Malformed field inside struct is skipped gracefully during transitive ref walk.
		let mut broken_field = BTreeMap::new();
		broken_field.insert(
			"Broken".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![field("bad", "usize")],
			},
		);
		let mut broken_refs = BTreeSet::new();
		WireType::parse("Broken")
			.unwrap()
			.collect_defined_type_refs_transitive(&broken_field, &mut broken_refs);
		assert_eq!(broken_refs, BTreeSet::from(["Broken"]));

		// Size overflow in defined struct is rejected.
		let huge = DefinedTypeSchema::Struct {
			fields: vec![
				field("a", &format!("[u64; {}]", usize::MAX / 8)),
				field("b", "u64"),
			],
		};
		assert!(
			huge.validate("Huge")
				.unwrap_err()
				.contains("fixed byte size overflowed")
		);

		// Nesting depth exceeding MAX_TYPE_NESTING_DEPTH is rejected.
		let mut deep = BTreeMap::new();
		deep.insert(
			"L0".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![field("v", "u8")],
			},
		);
		for i in 1..=(MAX_TYPE_NESTING_DEPTH + 1) {
			deep.insert(
				format!("L{i}"),
				DefinedTypeSchema::Struct {
					fields: vec![field("inner", &format!("L{}", i - 1))],
				},
			);
		}
		let top = format!("L{}", MAX_TYPE_NESTING_DEPTH + 1);
		assert!(
			deep[&top]
				.validate_with_defined(&top, &deep)
				.unwrap_err()
				.contains("maximum nesting depth")
		);

		// Diamond DAG exercises memoization across both fixed_size and allows_zero_bytes.
		let mut diamond = BTreeMap::new();
		diamond.insert(
			"D0".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![field("v", "u8")],
			},
		);
		for i in 1..=20 {
			diamond.insert(
				format!("D{i}"),
				DefinedTypeSchema::Struct {
					fields: vec![
						field("left", &format!("D{}", i - 1)),
						field("right", &format!("D{}", i - 1)),
					],
				},
			);
		}
		assert_eq!(
			WireType::parse("D20").unwrap().fixed_size(&diamond),
			Some(1usize << 20)
		);
		assert!(WireType::parse("D20").unwrap().allows_zero_bytes(&diamond));

		// Indirect cycle through Option/array containers is rejected cleanly.
		let mut indirect_cycle = BTreeMap::new();
		indirect_cycle.insert(
			"CycleOptA".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![field("next", "Option<CycleOptB>")],
			},
		);
		indirect_cycle.insert(
			"CycleOptB".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![field("back", "[CycleOptA; 2]")],
			},
		);
		assert!(
			indirect_cycle["CycleOptA"]
				.validate_with_defined("CycleOptA", &indirect_cycle)
				.unwrap_err()
				.contains("cyclic")
		);
		assert!(
			WireType::parse("CycleOptA")
				.unwrap()
				.fixed_size(&indirect_cycle)
				.is_none()
		);
		assert!(
			!WireType::parse("CycleOptA")
				.unwrap()
				.allows_zero_bytes(&indirect_cycle)
		);

		// Cache hits must still enforce MAX_TYPE_NESTING_DEPTH regardless of field order:
		// warming `L1` first must not let `deep: L32` bypass the nesting bound.
		let mut warmed = deep.clone();
		warmed.insert(
			"RootOver".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![
					field("warm", "L1"),
					field("deep", &format!("L{MAX_TYPE_NESTING_DEPTH}")),
				],
			},
		);
		warmed.insert(
			"RootOverRev".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![
					field("deep", &format!("L{MAX_TYPE_NESTING_DEPTH}")),
					field("warm", "L1"),
				],
			},
		);
		warmed.insert(
			"RootExact".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![
					field("warm", "L1"),
					field("deep", &format!("L{}", MAX_TYPE_NESTING_DEPTH - 1)),
				],
			},
		);
		warmed.insert(
			"RootExactRev".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![
					field("deep", &format!("L{}", MAX_TYPE_NESTING_DEPTH - 1)),
					field("warm", "L1"),
				],
			},
		);
		warmed.insert(
			"RootOverWithMid".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![
					field("warm1", "L1"),
					field("warm2", "L2"),
					field("deep", &format!("L{MAX_TYPE_NESTING_DEPTH}")),
				],
			},
		);
		warmed.insert(
			"RootOverArr".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![
					field("warm", "L1"),
					field("deep", &format!("[L{MAX_TYPE_NESTING_DEPTH}; 1]")),
				],
			},
		);
		warmed.insert(
			"RootExactWithMid".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![
					field("warm1", "L1"),
					field("warm2", "L2"),
					field("deep", &format!("L{}", MAX_TYPE_NESTING_DEPTH - 1)),
				],
			},
		);
		for over in ["RootOver", "RootOverRev", "RootOverWithMid", "RootOverArr"] {
			assert!(
				warmed[over]
					.validate_with_defined(over, &warmed)
					.unwrap_err()
					.contains("maximum nesting depth"),
				"{over} must be rejected regardless of field order"
			);
			assert!(
				warmed[over].fixed_size(&warmed).is_none(),
				"{over} fixed_size must reject over-depth cached reuse"
			);
			assert!(
				!warmed[over].allows_zero_bytes(&warmed),
				"{over} allows_zero_bytes must reject over-depth cached reuse"
			);
		}
		for (ok, expected_size) in [
			("RootExact", 2),
			("RootExactRev", 2),
			("RootExactWithMid", 3),
		] {
			assert_eq!(warmed[ok].validate_with_defined(ok, &warmed), Ok(()));
			assert_eq!(warmed[ok].fixed_size(&warmed), Some(expected_size));
			assert!(warmed[ok].allows_zero_bytes(&warmed));
		}

		// Enum leaves contribute depth 0: a MAX_TYPE_NESTING_DEPTH chain ending
		// at a warmed enum passes while one hop deeper fails.
		let mut enum_chain = BTreeMap::new();
		enum_chain.insert(
			"E0".to_owned(),
			DefinedTypeSchema::Enum {
				repr: EnumRepr::U8,
				variants: vec![EnumVariantSchema {
					name: "Active".to_owned(),
					value: 0,
				}],
			},
		);
		for level in 1..=MAX_TYPE_NESTING_DEPTH {
			enum_chain.insert(
				format!("E{level}"),
				DefinedTypeSchema::Struct {
					fields: vec![field("inner", &format!("E{}", level - 1))],
				},
			);
		}
		enum_chain.insert(
			"RootEnumExact".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![
					field("warm", "E0"),
					field("deep", &format!("E{}", MAX_TYPE_NESTING_DEPTH - 1)),
				],
			},
		);
		enum_chain.insert(
			"RootEnumOver".to_owned(),
			DefinedTypeSchema::Struct {
				fields: vec![
					field("warm", "E0"),
					field("deep", &format!("E{MAX_TYPE_NESTING_DEPTH}")),
				],
			},
		);
		assert_eq!(
			enum_chain["RootEnumExact"].validate_with_defined("RootEnumExact", &enum_chain),
			Ok(())
		);
		assert_eq!(enum_chain["RootEnumExact"].fixed_size(&enum_chain), Some(2));
		assert!(enum_chain["RootEnumExact"].allows_zero_bytes(&enum_chain));
		assert!(
			enum_chain["RootEnumOver"]
				.validate_with_defined("RootEnumOver", &enum_chain)
				.unwrap_err()
				.contains("maximum nesting depth")
		);
		assert!(enum_chain["RootEnumOver"].fixed_size(&enum_chain).is_none());
		assert!(!enum_chain["RootEnumOver"].allows_zero_bytes(&enum_chain));
	}

	#[test]
	fn wire_type_parses_canonicalizes_sizes_and_rejects_unsupported_spellings() {
		let mut defined = BTreeMap::new();
		defined.insert(
			"OrderStatus".to_owned(),
			DefinedTypeSchema::Enum {
				repr: EnumRepr::U16,
				variants: vec![EnumVariantSchema {
					name: "Open".to_owned(),
					value: 0,
				}],
			},
		);

		assert_eq!(WireType::parse("Pubkey").unwrap(), WireType::Address);
		assert_eq!(WireType::parse("pina::Address").unwrap(), WireType::Address);
		assert_eq!(WireType::parse("PodU64").unwrap(), WireType::U64);
		assert_eq!(WireType::parse("PodBool").unwrap(), WireType::Bool);
		assert_eq!(
			WireType::parse("pina::PodOption<PodU32>").unwrap(),
			WireType::Option(Box::new(WireType::U32))
		);
		assert_eq!(
			WireType::parse("String<32>")
				.unwrap()
				.canonical_wire_string(),
			"String<32>"
		);
		assert_eq!(
			WireType::parse("PodString<300, 2>")
				.unwrap()
				.canonical_wire_string(),
			"String<300, 2>"
		);
		assert_eq!(
			WireType::parse("Vec<Pubkey, 4, 1>")
				.unwrap()
				.canonical_wire_string(),
			"Vec<Address, 4, 1>"
		);
		assert_eq!(
			WireType::parse("types::OrderStatus")
				.unwrap()
				.fixed_size(&defined),
			Some(2)
		);
		assert_eq!(
			WireType::parse("types::OrderStatus")
				.unwrap()
				.canonical_wire_string(),
			"OrderStatus"
		);

		let complex = WireType::parse("Option<[Vec<types::OrderStatus, 4>; 2]>").unwrap();
		assert!(complex.contains_dynamic_compact());
		assert_eq!(complex.fixed_size(&defined), Some(1 + 2 * (2 + 4 * 2)));
		let mut refs = BTreeSet::new();
		complex.collect_defined_type_refs(&mut refs);
		assert_eq!(refs, BTreeSet::from(["OrderStatus"]));
		assert!(!WireType::U64.contains_dynamic_compact());

		for (fixed_name, expected) in [
			("FixedI8", FixedPointKind::I8),
			("FixedU8", FixedPointKind::U8),
			("FixedI16", FixedPointKind::I16),
			("FixedU16", FixedPointKind::U16),
			("FixedI32", FixedPointKind::I32),
			("FixedU32", FixedPointKind::U32),
			("FixedI64", FixedPointKind::I64),
			("FixedU64", FixedPointKind::U64),
			("FixedI128", FixedPointKind::I128),
			("FixedU128", FixedPointKind::U128),
		] {
			assert_eq!(expected.as_str(), fixed_name);
			let parsed = WireType::parse(&format!("{fixed_name}<U4>")).unwrap();
			assert_eq!(parsed.canonical_wire_string(), format!("{fixed_name}<U4>"));
		}
		for (prim, expected_size) in [
			("i8", 1),
			("i16", 2),
			("i32", 4),
			("u128", 16),
			("i128", 16),
		] {
			let parsed = WireType::parse(prim).unwrap();
			assert_eq!(parsed.canonical_wire_string(), prim);
			assert_eq!(parsed.fixed_size(&defined), Some(expected_size));
		}
		assert_eq!(
			WireType::parse("String<16, 4>")
				.unwrap()
				.fixed_size(&defined),
			Some(20)
		);
		assert_eq!(
			WireType::parse("String<16, 8>")
				.unwrap()
				.fixed_size(&defined),
			Some(24)
		);

		for bad in [
			"",
			"usize",
			"isize",
			"char",
			"str",
			"Option",
			"String",
			"Vec",
			"FixedU64",
			"String<300, 1>",
			"String<8, 3>",
			"String<bad>",
			"String<8, 1, 2>",
			"Vec<u8>",
			"Vec<u8, bad>",
			"Vec<u8, 8, 3>",
			"Vec<u8, 8, 1, 2>",
			"Option<u8, u16>",
			"Option<u8>trailing",
			"Option<<u8>",
			"Option<>",
			"Unknown<u8>",
			"[u8; N]",
			"1Invalid",
		] {
			assert!(WireType::parse(bad).is_err(), "`{bad}` must be rejected");
		}
		assert!(validate_compact_prefix(256, 1).is_err());
		assert!(validate_compact_prefix(10, 3).is_err());
		assert_eq!(validate_compact_prefix(10, 4), Ok(()));
		assert_eq!(validate_compact_prefix(10, 8), Ok(()));
		assert_eq!(parse_compact_prefix("1"), Ok(1));
		assert_eq!(parse_compact_prefix("8"), Ok(8));
		assert!(parse_compact_prefix("3").is_err());
		assert!(parse_compact_prefix("abc").is_err());
		assert_eq!(defined_type_key("a::b::Status"), "Status");

		// Exact nesting boundary: MAX_TYPE_NESTING_DEPTH succeeds, +1 fails.
		let mut at_limit = "u8".to_owned();
		for _ in 0..MAX_TYPE_NESTING_DEPTH {
			at_limit = format!("Option<{at_limit}>");
		}
		assert!(WireType::parse(&at_limit).is_ok());
		let over_limit = format!("Option<{at_limit}>");
		assert!(WireType::parse(&over_limit).is_err());
	}
}
