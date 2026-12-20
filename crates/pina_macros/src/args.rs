// Darling's derive expansions emit `continue` in generated code.
#![allow(clippy::needless_continue)]

use darling::FromDeriveInput;
use darling::FromField;
use darling::FromMeta;
use darling::ast::Data;
use darling::util::Flag;
use darling::util::Ignored;
use quote::ToTokens;
use syn::Expr;
use syn::Generics;
use syn::Ident;
use syn::Path;
use syn::Type;
use syn::ext::IdentExt;

/// The `migrations` argument on a schema attribute.
///
/// Only a bare `migrations` token or a boolean literal is accepted. Darling's
/// `bool` would also accept `migrations = "false"`, which the CLI scanner reads
/// as an unspecified declaration; keeping the attribute strict keeps both
/// readers in agreement about what the source says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MigrationsArg {
	/// A bare `migrations` token or `migrations = true`.
	Enabled,
	/// `migrations = false`.
	Disabled,
}

impl MigrationsArg {
	/// The explicit opt-in decision.
	#[must_use]
	pub(crate) const fn is_enabled(self) -> bool {
		matches!(self, Self::Enabled)
	}
}

impl FromMeta for MigrationsArg {
	fn from_word() -> darling::Result<Self> {
		Ok(Self::Enabled)
	}

	fn from_bool(value: bool) -> darling::Result<Self> {
		Ok(if value { Self::Enabled } else { Self::Disabled })
	}
}

/// Arguments for the `#[account(...)]` attribute macro.
#[derive(Debug, FromMeta)]
pub(crate) struct AccountArgs {
	/// Set the path to the crate
	#[darling(default = "default_crate_path", rename = "crate")]
	pub(crate) crate_path: Path,
	/// Set the discriminator enum for this account.
	pub(crate) discriminator: Path,
	/// Set the variant of the discriminator enum.
	pub(crate) variant: Option<Ident>,
	/// Use `PinaPod`'s compact, variable-length layout when the feature is enabled.
	#[darling(default)]
	pub(crate) compact: Flag,
	/// Opt this account into generated ABI history and on-demand migration.
	///
	/// A bare `migrations` or `migrations = true` opts in; `migrations = false`
	/// opts out and fails when the manifest already records the contract.
	#[darling(default)]
	pub(crate) migrations: Option<MigrationsArg>,
	/// Mark this account schema as non-closable (for example, stateful
	/// post-quantum leaf-counter accounts), omitting `ClosableAccount` and
	/// implementing `NonClosableAccount` instead.
	#[darling(default)]
	pub(crate) non_closable: Flag,
	/// Validate the generated account view after structural decoding.
	pub(crate) validate: Option<ValidationHook>,
}

/// Arguments for the `#[instruction(...)]` attribute macro.
#[derive(Debug, FromMeta)]
pub(crate) struct InstructionArgs {
	/// Set the path to the crate
	#[darling(default = "default_crate_path", rename = "crate")]
	pub(crate) crate_path: Path,
	/// Set the discriminator enum for this instruction.
	pub(crate) discriminator: Path,
	/// Set the variant of the discriminator enum.
	pub(crate) variant: Option<Ident>,
	/// Use `PinaPod`'s compact, variable-length layout when the feature is enabled.
	#[darling(default)]
	pub(crate) compact: Flag,
	/// Opt this instruction payload into generated ABI history.
	///
	/// A bare `migrations` or `migrations = true` opts in; `migrations = false`
	/// opts out and fails when the manifest already records the contract.
	#[darling(default)]
	pub(crate) migrations: Option<MigrationsArg>,
	/// Validate the generated instruction view after structural decoding.
	pub(crate) validate: Option<ValidationHook>,
}

/// Arguments for the `#[event(...)]` attribute macro.
#[derive(Debug, FromMeta)]
pub(crate) struct EventArgs {
	/// Set the path to the crate
	#[darling(default = "default_crate_path", rename = "crate")]
	pub(crate) crate_path: Path,
	/// Set the discriminator enum for this event.
	pub(crate) discriminator: Path,
	/// Set the variant of the discriminator enum.
	pub(crate) variant: Option<Ident>,
	/// Opt this event into generated historical decoding.
	///
	/// A bare `migrations` or `migrations = true` opts in; `migrations = false`
	/// opts out and fails when the manifest already records the contract.
	#[darling(default)]
	pub(crate) migrations: Option<MigrationsArg>,
	/// Validate the generated event view after structural decoding.
	pub(crate) validate: Option<ValidationHook>,
}

/// A type-level `validate(with = path)` hook.
#[derive(Debug, FromMeta)]
#[cfg_attr(not(feature = "validation"), allow(dead_code))]
pub(crate) struct ValidationHook {
	/// Function called after generated field checks.
	pub(crate) with: Path,
}

/// Arguments for the `#[error(...)]` attribute macro.
#[derive(Debug, FromMeta)]
pub(crate) struct ErrorArgs {
	/// Set the path to the crate
	#[darling(default = "default_crate_path", rename = "crate")]
	pub(crate) crate_path: Path,
	/// Set whether the error enum is in it's final form.
	#[darling(rename = "final")]
	pub(crate) is_final: Flag,
}

/// Arguments for the `#[pod]` attribute macro.
#[derive(Debug, FromMeta)]
pub(crate) struct PodArgs {
	/// Set the path to the crate.
	#[darling(default = "default_crate_path", rename = "crate")]
	pub(crate) crate_path: Path,
}

/// Arguments for the `#[pda(...)]` attribute macro.
///
/// The seed list is capped at [`SeedType::MAX_SEEDS_BEFORE_BUMP`] entries. The
/// cap holds whether or not `bump` is declared: a declaration without a stored
/// bump still derives through `try_find_pda`/`find_pda`, which append the
/// canonical bump before calling the runtime.
#[derive(Debug)]
pub(crate) struct PdaArgs {
	/// Set the path to the crate
	pub(crate) crate_path: Path,
	/// The typed PDA seed list.
	pub(crate) seeds: Vec<PdaSeedArg>,
	/// The name of the field that stores the PDA bump seed.
	pub(crate) bump: Option<Ident>,
}

/// A single element of a `#[pda(seeds = [...])]` list.
#[derive(Debug)]
pub(crate) enum PdaSeedArg {
	/// A byte-string literal seed (e.g. `b"counter"`).
	Constant(Vec<u8>),
	/// A reference to a `const &[u8]` seed (e.g. `SEED_COUNTER`).
	ConstantRef(Path),
	/// A typed dynamic seed (e.g. `authority: Address`).
	Variable { name: Ident, ty: SeedType },
}

/// The supported typed PDA seed parameter types.
#[derive(Debug, Clone, Copy)]
pub(crate) enum SeedType {
	Address,
	U8,
	U16,
	U32,
	U64,
	Bytes(usize),
}

impl SeedType {
	/// The maximum number of seeds in one derivation, including the bump.
	///
	/// This mirrors `pinocchio::address::MAX_SEEDS`, the runtime's own cap: a
	/// derivation that presents more seeds than this is rejected.
	pub(crate) const MAX_SEEDS: usize = 16;
	/// The maximum number of declared seeds before the bump is appended.
	///
	/// Every generated derivation path appends a bump seed: `try_find_pda` and
	/// `find_pda` search for the canonical one, `with_bump` supplies the stored
	/// or explicit one, and the account loaders derive from a stored bump. A
	/// declaration of [`Self::MAX_SEEDS`] seeds therefore produces a derivation
	/// one seed over the runtime limit, which can never succeed; pina's
	/// `combine_seeds_with_bump` rejects it before any syscall is made.
	/// Reserving the bump here turns that unreachable runtime state into a
	/// compile error.
	pub(crate) const MAX_SEEDS_BEFORE_BUMP: usize = Self::MAX_SEEDS - 1;
	/// The maximum byte length of a single seed.
	pub(crate) const MAX_SEED_LEN: usize = 32;

	/// Whether the generated seed field borrows data for its lifetime.
	pub(crate) const fn borrows(self) -> bool {
		matches!(self, Self::Address)
	}

	/// The Rust type used for the constructor parameter.
	///
	/// `crate_path` qualifies the `Address` spelling. A bare `Address` would
	/// resolve to whatever the user's own scope happens to import, so a struct
	/// or type named `Address` in the program crate would silently change the
	/// generated signature.
	pub(crate) fn param_type(self, crate_path: &Path) -> Type {
		match self {
			SeedType::Address => syn::parse_quote!(&#crate_path::Address),
			SeedType::U8 => syn::parse_quote!(u8),
			SeedType::U16 => syn::parse_quote!(u16),
			SeedType::U32 => syn::parse_quote!(u32),
			SeedType::U64 => syn::parse_quote!(u64),
			SeedType::Bytes(len) => syn::parse_quote!([u8; #len]),
		}
	}

	/// The constructor parameter type with an explicit lifetime, used by the
	/// `seeds()` method so multiple `&#crate_path::Address` parameters can
	/// share one lifetime.
	pub(crate) fn param_type_lt(self, crate_path: &Path) -> Type {
		match self {
			SeedType::Address => syn::parse_quote!(&'a #crate_path::Address),
			_ => self.param_type(crate_path),
		}
	}

	/// The field type stored in the generated seeds struct.
	pub(crate) fn field_type(self, crate_path: &Path) -> Type {
		match self {
			SeedType::Address => syn::parse_quote!(&'a #crate_path::Address),
			SeedType::U8 => syn::parse_quote!([u8; 1]),
			SeedType::U16 => syn::parse_quote!([u8; 2]),
			SeedType::U32 => syn::parse_quote!([u8; 4]),
			SeedType::U64 => syn::parse_quote!([u8; 8]),
			SeedType::Bytes(len) => syn::parse_quote!([u8; #len]),
		}
	}

	/// The field initializer that stores a constructor parameter in the
	/// generated seeds struct.
	///
	/// A seed stored unchanged uses the field shorthand so the generated
	/// literal never repeats the field name.
	pub(crate) fn stored_field(&self, param: &Ident) -> proc_macro2::TokenStream {
		match self {
			SeedType::Address | SeedType::Bytes(_) => quote::quote!(#param),
			SeedType::U8 => quote::quote!(#param: [#param]),
			SeedType::U16 | SeedType::U32 | SeedType::U64 => {
				quote::quote!(#param: #param.to_le_bytes())
			}
		}
	}

	/// The expression that turns a struct field into a seed byte slice.
	pub(crate) fn slice_expr(self, field: &Ident) -> proc_macro2::TokenStream {
		match self {
			SeedType::Address => quote::quote!(self.#field.as_ref()),
			SeedType::U8 | SeedType::U16 | SeedType::U32 | SeedType::U64 | SeedType::Bytes(_) => {
				quote::quote!(&self.#field)
			}
		}
	}

	/// The expression that turns a field of the inner seeds struct into a
	/// seed byte slice (used by the `SeedsWithBump` wrapper).
	pub(crate) fn slice_expr_inner(self, field: &Ident) -> proc_macro2::TokenStream {
		match self {
			SeedType::Address => quote::quote!(self.inner.#field.as_ref()),
			SeedType::U8 | SeedType::U16 | SeedType::U32 | SeedType::U64 | SeedType::Bytes(_) => {
				quote::quote!(&self.inner.#field)
			}
		}
	}
}

impl syn::parse::Parse for PdaArgs {
	fn parse(input: syn::parse::ParseStream) -> syn::Result<Self> {
		let mut crate_path = default_crate_path();
		let mut seeds = None;
		let mut bump = None;

		while !input.is_empty() {
			let key: Ident = input.call(Ident::parse_any)?;
			input.parse::<syn::Token![=]>()?;

			if key == "seeds" {
				if seeds.is_some() {
					return Err(syn::Error::new(key.span(), "duplicate `seeds` argument"));
				}
				seeds = Some(parse_seed_list(input)?);
			} else if key == "bump" {
				if bump.is_some() {
					return Err(syn::Error::new(key.span(), "duplicate `bump` argument"));
				}
				bump = Some(input.parse()?);
			} else if key == "crate" {
				crate_path = input.parse()?;
			} else {
				return Err(syn::Error::new(
					key.span(),
					format!(
						"unknown `#[pda]` argument `{key}`; expected `seeds`, `bump`, or `crate`"
					),
				));
			}

			if input.is_empty() {
				break;
			}
			input.parse::<syn::Token![,]>()?;
		}

		let seeds = seeds.ok_or_else(|| {
			syn::Error::new(
				input.span(),
				"`seeds` is required (e.g. `seeds = [b\"counter\", authority: Address]`)",
			)
		})?;

		Ok(Self {
			crate_path,
			seeds,
			bump,
		})
	}
}

/// Parse a `[b"literal", name: Type, ...]` seed list.
///
/// The list is parsed from raw tokens because `name: Type` type ascriptions
/// are not valid Rust expressions.
fn parse_seed_list(input: syn::parse::ParseStream) -> syn::Result<Vec<PdaSeedArg>> {
	let content;
	let bracket = syn::bracketed!(content in input);

	let mut seeds = Vec::new();
	while !content.is_empty() {
		if content.peek(syn::LitByteStr) {
			let lit: syn::LitByteStr = content.parse()?;
			let value = lit.value();
			if value.len() > SeedType::MAX_SEED_LEN {
				return Err(syn::Error::new_spanned(
					&lit,
					format!(
						"seed literal is {} bytes, exceeds the maximum of {}",
						value.len(),
						SeedType::MAX_SEED_LEN
					),
				));
			}
			seeds.push(PdaSeedArg::Constant(value));
		} else if content.peek2(syn::Token![:]) && !content.peek3(syn::Token![:]) {
			let name: Ident = content.parse()?;
			content.parse::<syn::Token![:]>()?;
			let ty: Type = content.parse()?;
			let ty = parse_seed_type(&ty)?;
			seeds.push(PdaSeedArg::Variable { name, ty });
		} else {
			// A path to a `const &[u8]` seed (e.g. `SEED_COUNTER`).
			let path: Path = content.parse()?;
			seeds.push(PdaSeedArg::ConstantRef(path));
		}

		if content.is_empty() {
			break;
		}
		content.parse::<syn::Token![,]>()?;
	}

	if seeds.len() > SeedType::MAX_SEEDS_BEFORE_BUMP {
		return Err(syn::Error::new(
			bracket.span.join(),
			format!(
				"PDA seed list has {} seeds; the maximum is {} before the bump seed, because \
				 every generated derivation appends one for a total of {}",
				seeds.len(),
				SeedType::MAX_SEEDS_BEFORE_BUMP,
				SeedType::MAX_SEEDS
			),
		));
	}

	Ok(seeds)
}

/// Parse a typed seed parameter type.
fn parse_seed_type(ty: &Type) -> syn::Result<SeedType> {
	let error = |span: &dyn ToTokens| {
		syn::Error::new_spanned(
			span,
			"unsupported seed type; expected `Address`, `u8`, `u16`, `u32`, `u64`, or `[u8; N]`",
		)
	};

	match ty {
		Type::Path(type_path) => {
			let Some(ident) = type_path.path.get_ident() else {
				return Err(error(ty));
			};
			match ident.to_string().as_str() {
				"Address" => Ok(SeedType::Address),
				"u8" => Ok(SeedType::U8),
				"u16" => Ok(SeedType::U16),
				"u32" => Ok(SeedType::U32),
				"u64" => Ok(SeedType::U64),
				_ => Err(error(ident)),
			}
		}
		Type::Array(array) => {
			let Type::Path(item_path) = &*array.elem else {
				return Err(error(ty));
			};
			let Some(ident) = item_path.path.get_ident() else {
				return Err(error(ty));
			};
			if ident != "u8" {
				return Err(error(ty));
			}
			let Expr::Lit(lit) = &array.len else {
				return Err(error(ty));
			};
			let syn::Lit::Int(int) = &lit.lit else {
				return Err(error(ty));
			};
			let len = int.base10_parse::<usize>().map_err(|e| {
				syn::Error::new_spanned(ty, format!("invalid seed array length: {e}"))
			})?;
			if len == 0 || len > SeedType::MAX_SEED_LEN {
				return Err(syn::Error::new_spanned(
					ty,
					format!(
						"seed array length must be between 1 and {}",
						SeedType::MAX_SEED_LEN
					),
				));
			}
			Ok(SeedType::Bytes(len))
		}
		_ => Err(error(ty)),
	}
}

fn default_crate_path() -> Path {
	syn::parse_str("::pina")
		.unwrap_or_else(|e| panic!("internal error: failed to parse default crate path: {e}"))
}

/// The `capacity_test` argument on the entrypoint declaration.
///
/// Only a bare token or a boolean literal is accepted, matching the strictness
/// of [`MigrationsArg`] so the attribute grammar has one boolean convention.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CapacityTestArg {
	/// A bare `capacity_test` token or `capacity_test = true`.
	Enabled,
	/// `capacity_test = false`.
	Disabled,
}

impl CapacityTestArg {
	/// The explicit opt-in decision.
	#[must_use]
	pub(crate) const fn is_enabled(self) -> bool {
		matches!(self, Self::Enabled)
	}
}

impl FromMeta for CapacityTestArg {
	fn from_word() -> darling::Result<Self> {
		Ok(Self::Enabled)
	}

	fn from_bool(value: bool) -> darling::Result<Self> {
		Ok(if value { Self::Enabled } else { Self::Disabled })
	}
}

/// Arguments for a per-variant `#[dispatch(...)]` override.
#[derive(Debug, FromMeta)]
pub(crate) struct DispatchVariantArgs {
	/// Route this variant through a different accounts struct.
	pub(crate) accounts: Option<Path>,
}

/// The `inline` argument on an entrypoint declaration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InlineArg {
	/// `#[inline(always)]`.
	Always,
	/// `#[inline]`.
	Hint,
}

impl FromMeta for InlineArg {
	fn from_word() -> darling::Result<Self> {
		Ok(Self::Always)
	}

	fn from_string(value: &str) -> darling::Result<Self> {
		match value {
			"always" => Ok(Self::Always),
			"hint" => Ok(Self::Hint),
			other => Err(darling::Error::unknown_value(other)),
		}
	}

	fn from_bool(value: bool) -> darling::Result<Self> {
		Ok(if value { Self::Always } else { Self::Hint })
	}
}

/// The `dispatch` strategy argument on an entrypoint declaration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DispatchModeArg {
	/// Emit inline dispatch arms for `<= 12` routes and `.rodata` table-driven
	/// dispatch for `> 12` routes (default).
	#[default]
	Auto,
	/// Always emit inline match dispatch arms regardless of route count.
	Inline,
	/// Always emit `.rodata` table-driven dispatch regardless of route count.
	Table,
}

impl FromMeta for DispatchModeArg {
	fn from_string(value: &str) -> darling::Result<Self> {
		match value {
			"auto" => Ok(Self::Auto),
			"inline" => Ok(Self::Inline),
			"table" => Ok(Self::Table),
			other => Err(darling::Error::unknown_value(other)),
		}
	}
}

/// Arguments for the `#[discriminator(...)]` attribute macro.
#[derive(Debug, FromMeta)]
pub(crate) struct DiscriminatorArgs {
	/// Set the primitive type that this enum discriminator will use. Can be one
	/// of:
	/// - `u8` (default)
	/// - `u16`
	/// - `u32`
	/// - `u64`
	#[darling(default = "Primitive::default")]
	pub(crate) primitive: Primitive,
	/// Set the path to the crate
	#[darling(default = "default_crate_path", rename = "crate")]
	pub(crate) crate_path: Path,
	/// Set whether the error enum is in it's final form.
	#[darling(rename = "final")]
	pub(crate) is_final: Flag,
	/// Generate the program entrypoint as associated items on this enum.
	///
	/// A bare `entrypoint` token opts in. At most one enum per crate may carry
	/// it, because a program has one entrypoint.
	#[darling(default)]
	pub(crate) entrypoint: Flag,
	/// Route the reserved `Migrate` instruction over these migratable
	/// contracts, emitted as `Self::process_migrate`.
	///
	/// The list is the reserved instruction's slot order: the first entry is
	/// slot 2, the next slot 3, and so on. Slot order is wire format that the
	/// manifest cannot express, so it is declared here rather than inferred.
	#[darling(default)]
	pub(crate) migrations: Option<Vec<Path>>,
	/// Lamport budget shared by every slot of the reserved `Migrate`
	/// instruction.
	///
	/// Required alongside `migrations`, because the cap is program policy and a
	/// default would silently misprice rent transfers.
	#[darling(default)]
	pub(crate) migrations_max_lamports: Option<Expr>,
	/// Emit the compile-time capacity assertions for
	/// `MAX_INSTRUCTION_ACCOUNTS`.
	///
	/// A bare `capacity_test` or `capacity_test = true` emits them;
	/// `capacity_test = false` suppresses them.
	#[darling(default, rename = "capacity_test")]
	pub(crate) capacity_test: Option<CapacityTestArg>,
	/// Set the account cap that `MAX_INSTRUCTION_ACCOUNTS` saturates at.
	///
	/// Defaults to the entrypoint's account array, `pinocchio::MAX_TX_ACCOUNTS`.
	#[darling(default)]
	pub(crate) maximum_accounts: Option<Expr>,
	/// Set the program id the entrypoint compares against.
	///
	/// Defaults to `ID` from the crate's `declare_id!`.
	#[darling(default)]
	pub(crate) program_id: Option<Expr>,
	/// Omit the declared program ID check in the instruction routers.
	#[darling(default)]
	pub(crate) skip_program_id_check: Flag,
	/// Set the inline attribute on the generated entrypoint.
	///
	/// Defaults to `always`. The two spellings are not interchangeable at the
	/// codegen level: a program measured with `#[inline]` can grow when the
	/// generated dispatcher is inlined unconditionally, and one measured with
	/// `#[inline(always)]` can grow with the weaker hint. Match whichever the
	/// program was measured with.
	#[darling(default, rename = "inline")]
	pub(crate) inline: Option<InlineArg>,
	/// Set the instruction dispatch strategy on the generated entrypoint.
	///
	/// Accepts `"auto"` (default: inline up to 20 routes, table-driven above
	/// 20), `"inline"`, or `"table"`.
	#[darling(default, rename = "dispatch")]
	pub(crate) dispatch: Option<DispatchModeArg>,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) enum Primitive {
	#[default]
	U8,
	U16,
	U32,
	U64,
}

// This allows the enum to be used in a `quote!` macro.
impl ToTokens for Primitive {
	fn to_tokens(&self, tokens: &mut proc_macro2::TokenStream) {
		let ty = match self {
			Primitive::U8 => quote::quote!(u8),
			Primitive::U16 => quote::quote!(u16),
			Primitive::U32 => quote::quote!(u32),
			Primitive::U64 => quote::quote!(u64),
		};

		tokens.extend(ty);
	}
}

impl Primitive {
	/// The byte width of the primitive, used to produce a concrete error
	/// message if it ever exceeds `MAX_DISCRIMINATOR_SPACE`.
	pub(crate) fn byte_size(self) -> usize {
		match self {
			Primitive::U8 => 1,
			Primitive::U16 => 2,
			Primitive::U32 => 4,
			Primitive::U64 => 8,
		}
	}
}

impl FromMeta for Primitive {
	fn from_expr(expr: &Expr) -> darling::Result<Self> {
		let error = darling::Error::unsupported_format(
			"Expected a primitive type path. Must be one of: `u8`, `u16`, `u32`, `u64`.",
		)
		.with_span(expr);
		match expr {
			Expr::Path(path) => {
				let Some(ident) = path.path.get_ident() else {
					return Err(error);
				};

				let ident_str = ident.to_string();
				match ident_str.as_str() {
					"u8" => Ok(Primitive::U8),
					"u16" => Ok(Primitive::U16),
					"u32" => Ok(Primitive::U32),
					"u64" => Ok(Primitive::U64),
					"u128" => {
						Err(darling::Error::custom(
							"A discriminator with primitive `u128` (16 bytes) exceeds \
							 `MAX_DISCRIMINATOR_SPACE` and cannot be safely used for zero-copy \
							 layouts. Supported primitives: `u8`, `u16`, `u32`, `u64`.",
						)
						.with_span(&ident))
					}
					_ => {
						Err(darling::Error::custom(
							"Unsupported primitive type. Must be one of: `u8`, `u16`, `u32`, \
							 `u64`.",
						)
						.with_span(&ident))
					}
				}
			}
			Expr::Group(group) => Self::from_expr(&group.expr),
			_ => Err(error),
		}
	}
}

/// Parsed input for `#[derive(Accounts)]`.
#[derive(Debug, FromDeriveInput)]
#[darling(attributes(pina), supports(struct_named))]
pub(crate) struct AccountsInput {
	pub(crate) ident: Ident,
	pub(crate) generics: Generics,
	pub(crate) data: Data<Ignored, AccountsField>,
	#[darling(default = "default_crate_path", rename = "crate")]
	pub(crate) crate_path: Path,
	pub(crate) validate: Option<ValidationHook>,
}

#[derive(Debug, FromField)]
#[darling(attributes(pina), forward_attrs(doc))]
pub(crate) struct AccountsField {
	pub(crate) ident: Option<Ident>,
	pub(crate) ty: Type,
	pub(crate) attrs: Vec<syn::Attribute>,
	#[darling(default)]
	pub(crate) remaining: Flag,
	#[darling(default)]
	pub(crate) distinct: Option<bool>,
	#[darling(default)]
	pub(crate) unique: Flag,
	#[darling(multiple)]
	pub(crate) validate: Vec<AccountsValidation>,
}

/// One `#[pina(validate(...))]` group on an `Accounts` field.
#[derive(Debug, FromMeta)]
#[cfg_attr(not(feature = "validation"), allow(dead_code))]
pub(crate) struct AccountsValidation {
	#[darling(default)]
	pub(crate) signer: Flag,
	#[darling(default)]
	pub(crate) writable: Flag,
	#[darling(default)]
	pub(crate) executable: Flag,
	pub(crate) address: Option<Expr>,
	pub(crate) addresses: Option<Expr>,
	pub(crate) owner: Option<Expr>,
	pub(crate) owners: Option<Expr>,
	pub(crate) program: Option<Expr>,
	pub(crate) sysvar: Option<Expr>,
	#[darling(default)]
	pub(crate) empty: Flag,
	#[darling(default)]
	pub(crate) not_empty: Flag,
	pub(crate) data_len: Option<Expr>,
	pub(crate) distinct_from: Option<Ident>,
	pub(crate) error: Option<Expr>,
}

#[cfg(test)]
mod tests {
	use super::*;

	fn account_meta(source: &str) -> AccountArgs {
		let meta: syn::Meta =
			syn::parse_str(source).unwrap_or_else(|error| panic!("parse account meta: {error}"));
		AccountArgs::from_meta(&meta).unwrap_or_else(|error| panic!("account args: {error}"))
	}

	fn instruction_meta(source: &str) -> InstructionArgs {
		let meta: syn::Meta = syn::parse_str(source)
			.unwrap_or_else(|error| panic!("parse instruction meta: {error}"));
		InstructionArgs::from_meta(&meta)
			.unwrap_or_else(|error| panic!("instruction args: {error}"))
	}

	fn event_meta(source: &str) -> EventArgs {
		let meta: syn::Meta =
			syn::parse_str(source).unwrap_or_else(|error| panic!("parse event meta: {error}"));
		EventArgs::from_meta(&meta).unwrap_or_else(|error| panic!("event args: {error}"))
	}

	#[test]
	fn bare_migrations_token_still_opts_in() {
		// The documented per-item spelling predates `migrations = true`, so the
		// bare token must keep resolving to an explicit opt-in.
		assert_eq!(
			account_meta("account(discriminator = Kind::State, migrations)").migrations,
			Some(MigrationsArg::Enabled)
		);
		assert_eq!(
			instruction_meta("instruction(discriminator = Kind::Update, migrations)").migrations,
			Some(MigrationsArg::Enabled)
		);
		assert_eq!(
			event_meta("event(discriminator = Kind::Changed, migrations)").migrations,
			Some(MigrationsArg::Enabled)
		);
	}

	#[test]
	fn migrations_boolean_literals_and_absence_are_distinct() {
		assert_eq!(
			account_meta("account(discriminator = Kind::State, migrations = true)").migrations,
			Some(MigrationsArg::Enabled)
		);
		assert_eq!(
			account_meta("account(discriminator = Kind::State, migrations = false)").migrations,
			Some(MigrationsArg::Disabled)
		);
		assert_eq!(
			account_meta("account(discriminator = Kind::State)").migrations,
			None
		);
	}

	#[test]
	fn migrations_rejects_string_spellings_the_scanner_cannot_see() {
		// `darling`'s `bool` also accepts `"true"`/`"false"`, but the CLI scanner
		// only reads boolean literals. Accepting the string here would let the
		// macro and `pina migrations create` disagree about the same declaration.
		let meta: syn::Meta =
			syn::parse_str(r#"account(discriminator = Kind::State, migrations = "false")"#)
				.unwrap_or_else(|error| panic!("parse account meta: {error}"));
		let error = AccountArgs::from_meta(&meta).expect_err("string booleans must not parse");
		assert!(
			error.to_string().contains("migrations"),
			"unexpected message: {error}"
		);
	}

	fn pda_args(source: &str) -> syn::Result<PdaArgs> {
		syn::parse_str::<PdaArgs>(source)
	}

	/// One declaration with `count` byte-string seeds and an optional bump.
	fn pda_source(count: usize, bump: bool) -> String {
		let seeds = (0..count)
			.map(|i| format!(r#"b"seed{i}""#))
			.collect::<Vec<_>>()
			.join(", ");
		if bump {
			format!("seeds = [{seeds}], bump = bump")
		} else {
			format!("seeds = [{seeds}]")
		}
	}

	#[test]
	fn pda_accepts_the_maximum_seed_count_before_the_bump() {
		let args = pda_args(&pda_source(15, true))
			.unwrap_or_else(|error| panic!("15 seeds with a bump must parse: {error}"));
		assert_eq!(args.seeds.len(), 15);

		// The cap is width-independent: a bump-free declaration still appends a
		// bump through `try_find_pda`, so it is capped identically.
		let args = pda_args(&pda_source(15, false))
			.unwrap_or_else(|error| panic!("15 seeds without a bump must parse: {error}"));
		assert_eq!(args.seeds.len(), 15);
	}

	#[test]
	fn pda_rejects_seeds_that_leave_no_room_for_the_bump() {
		// The runtime accepts at most `MAX_SEEDS` (16) seeds in one derivation
		// (`create_program_address` rejects `seeds.len() > MAX_SEEDS`), and pina's
		// signing helper rejects 16 seeds before the bump is appended. Sixteen
		// declared seeds become seventeen once the bump is added, so the derived
		// address can never be produced or validated. Compiling the declaration
		// would ship a PDA that no instruction can load.
		for bump in [true, false] {
			let error =
				pda_args(&pda_source(16, bump)).expect_err("16 seeds must not parse, bump or not");
			let message = error.to_string();
			assert!(
				message.contains("16 seeds") && message.contains("15") && message.contains("16"),
				"error must name the count and both limits: {message}"
			);
		}
	}

	#[test]
	fn dispatch_mode_arg_parses_valid_modes_and_rejects_unknown_values() {
		assert_eq!(DispatchModeArg::default(), DispatchModeArg::Auto);
		assert_eq!(
			DispatchModeArg::from_string("auto").unwrap(),
			DispatchModeArg::Auto
		);
		assert_eq!(
			DispatchModeArg::from_string("inline").unwrap(),
			DispatchModeArg::Inline
		);
		assert_eq!(
			DispatchModeArg::from_string("table").unwrap(),
			DispatchModeArg::Table
		);
		assert!(DispatchModeArg::from_string("hybrid").is_err());

		let meta: syn::Meta =
			syn::parse_str(r#"discriminator(entrypoint, dispatch = "table")"#).unwrap();
		let parsed = DiscriminatorArgs::from_meta(&meta).unwrap();
		assert_eq!(parsed.dispatch, Some(DispatchModeArg::Table));

		let bad_meta: syn::Meta =
			syn::parse_str("discriminator(entrypoint, dispatch = true)").unwrap();
		assert!(DiscriminatorArgs::from_meta(&bad_meta).is_err());
	}
}
