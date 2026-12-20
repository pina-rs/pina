//! Expansion for `#[pod]`.

use std::collections::BTreeSet;

use darling::FromMeta;
use darling::ast::NestedMeta;
use quote::format_ident;
use quote::quote;
use syn::Attribute;
use syn::Expr;
use syn::ExprLit;
use syn::Fields;
use syn::GenericArgument;
use syn::Item;
use syn::ItemEnum;
use syn::ItemStruct;
use syn::Lit;
use syn::Path;
use syn::PathArguments;
use syn::Token;
use syn::Type;
use syn::punctuated::Punctuated;

use crate::args::PodArgs;
use crate::schema;
use crate::support::add_derives;
use crate::validation;

pub(crate) fn expand(
	args: proc_macro2::TokenStream,
	input: proc_macro2::TokenStream,
) -> proc_macro2::TokenStream {
	expand_inner(args, input).unwrap_or_else(syn::Error::into_compile_error)
}

fn expand_inner(
	args: proc_macro2::TokenStream,
	input: proc_macro2::TokenStream,
) -> syn::Result<proc_macro2::TokenStream> {
	let nested_metas = NestedMeta::parse_meta_list(args)?;
	let args = PodArgs::from_list(&nested_metas).map_err(|error| {
		let reason = validation::darling_reason(&error);
		syn::Error::new(
			error.span(),
			format!(
				"invalid `#[pod(...)]` arguments: {reason} Supported arguments are `crate = \
				 path`. `#[pod]` types always use a fixed alignment-1 layout; apply `compact` on \
				 the enclosing `#[account]` or `#[instruction]` instead"
			),
		)
	})?;

	let item: Item = syn::parse2(input)?;
	match item {
		Item::Struct(item_struct) => expand_struct(&args.crate_path, item_struct),
		Item::Enum(item_enum) => expand_enum(&args.crate_path, item_enum),
		other => {
			Err(syn::Error::new_spanned(
				other,
				"`#[pod]` can only be applied to a named-field `struct` or a unit `enum`",
			))
		}
	}
}

fn reject_pina_attributes(attrs: &[Attribute]) -> syn::Result<()> {
	if let Some(attr) = attrs.iter().find(|attr| attr.path().is_ident("pina")) {
		return Err(syn::Error::new_spanned(
			attr,
			"`#[pina(...)]` attributes are not supported on `#[pod]` types; place application \
			 validation on the enclosing `#[account]`, `#[instruction]`, or `#[event]` instead",
		));
	}

	Ok(())
}

fn reject_cfg_attributes(attrs: &[Attribute]) -> syn::Result<()> {
	if let Some(attr) = attrs
		.iter()
		.find(|attr| attr.path().is_ident("cfg") || attr.path().is_ident("cfg_attr"))
	{
		return Err(syn::Error::new_spanned(
			attr,
			"conditional `#[cfg]` / `#[cfg_attr]` attributes are not supported on `#[pod]` \
			 struct fields or enum variants because wire layouts must be unconditional",
		));
	}

	Ok(())
}

fn expand_struct(
	crate_path: &Path,
	mut item_struct: ItemStruct,
) -> syn::Result<proc_macro2::TokenStream> {
	reject_pina_attributes(&item_struct.attrs)?;
	if let Fields::Named(fields) = &item_struct.fields {
		for field in &fields.named {
			reject_pina_attributes(&field.attrs)?;
			reject_cfg_attributes(&field.attrs)?;
		}
	}

	let capacity_proofs = schema::resolve_capacities(&mut item_struct);
	let struct_name = item_struct.ident.clone();
	let zc_name = format_ident!("{}Zc", struct_name);
	let schema_proofs = schema::validate_pod_struct_schema(&item_struct, crate_path, &zc_name)?;

	let derives = [
		syn::parse_quote!(::core::clone::Clone),
		syn::parse_quote!(::core::marker::Copy),
		syn::parse_quote!(::core::fmt::Debug),
		syn::parse_quote!(::core::cmp::PartialEq),
		syn::parse_quote!(#crate_path::pinapod::PinaPod),
	];
	add_derives(&mut item_struct.attrs, &derives)?;
	item_struct
		.attrs
		.push(syn::parse_quote!(#[pinapod(crate = #crate_path::pinapod)]));

	let from_fields: Vec<proc_macro2::TokenStream> = item_struct
		.fields
		.iter()
		.filter_map(|field| {
			let ident = field.ident.as_ref()?;
			let expr = native_to_pod_expr(&quote!(__pina_value.#ident), &field.ty, crate_path);
			Some(quote!(#ident: #expr))
		})
		.collect();

	let allow_large_stack = crate::support::host_allow_large_stack_frames();

	Ok(quote! {
		#item_struct

		#capacity_proofs
		#schema_proofs

		#allow_large_stack
		impl ::core::convert::From<#struct_name> for #zc_name {
			#[inline(always)]
			fn from(__pina_value: #struct_name) -> Self {
				Self {
					#(#from_fields,)*
				}
			}
		}

		impl #crate_path::__PinaPodType for #struct_name {}
	})
}

/// Convert a native field expression into its stored zero-copy pod expression.
///
/// Handles recursive `[T; N]`, `Option<T>`, and `Fixed*<Frac>` values so
/// `From<MyPodStruct> for MyPodStructZc` works uniformly across every type in
/// Pina's closed fixed grammar.
fn native_to_pod_expr(
	expr: &proc_macro2::TokenStream,
	ty: &Type,
	crate_path: &Path,
) -> proc_macro2::TokenStream {
	if let Type::Array(array) = ty {
		let inner = native_to_pod_expr(&quote!(__pina_elem), &array.elem, crate_path);
		return quote!((#expr).map(|__pina_elem| #inner));
	}
	if let Type::Path(type_path) = ty
		&& let Some(segment) = type_path.path.segments.last()
	{
		let name = segment.ident.to_string();
		if name == "Option"
			&& let PathArguments::AngleBracketed(arguments) = &segment.arguments
			&& let Some(GenericArgument::Type(inner_ty)) = arguments.args.first()
		{
			let inner = native_to_pod_expr(&quote!(__pina_some), inner_ty, crate_path);
			return quote! {
				match #expr {
					::core::option::Option::Some(__pina_some) => {
						#crate_path::PodOption::some(#inner)
					}
					::core::option::Option::None => #crate_path::PodOption::none(),
				}
			};
		}
		if schema::fixed_point_pod_name(&name).is_some() {
			return quote!(::core::convert::From::from((#expr).to_bits()));
		}
	}

	quote!(::core::convert::From::from(#expr))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PodEnumRepr {
	U8,
	U16,
	U32,
	U64,
}

impl PodEnumRepr {
	const fn bytes(self) -> usize {
		match self {
			Self::U8 => 1,
			Self::U16 => 2,
			Self::U32 => 4,
			Self::U64 => 8,
		}
	}

	const fn max_value(self) -> u64 {
		match self {
			Self::U8 => u8::MAX as u64,
			Self::U16 => u16::MAX as u64,
			Self::U32 => u32::MAX as u64,
			Self::U64 => u64::MAX,
		}
	}

	const fn name(self) -> &'static str {
		match self {
			Self::U8 => "u8",
			Self::U16 => "u16",
			Self::U32 => "u32",
			Self::U64 => "u64",
		}
	}
}

fn parse_enum_repr(attrs: &[Attribute]) -> syn::Result<Option<PodEnumRepr>> {
	let mut found = None;

	for attr in attrs.iter().filter(|attr| attr.path().is_ident("repr")) {
		if found.is_some() {
			return Err(syn::Error::new_spanned(
				attr,
				"`#[pod]` enums accept at most one `#[repr(u8 | u16 | u32 | u64)]` attribute",
			));
		}

		let mut repr = None;
		let mut count = 0usize;
		attr.parse_nested_meta(|meta| {
			count += 1;
			repr = if meta.path.is_ident("u8") {
				Some(PodEnumRepr::U8)
			} else if meta.path.is_ident("u16") {
				Some(PodEnumRepr::U16)
			} else if meta.path.is_ident("u32") {
				Some(PodEnumRepr::U32)
			} else if meta.path.is_ident("u64") {
				Some(PodEnumRepr::U64)
			} else {
				None
			};
			Ok(())
		})?;

		if count != 1 || repr.is_none() {
			return Err(syn::Error::new_spanned(
				attr,
				"`#[pod]` enums require an unsigned integer representation (`#[repr(u8)]`, \
				 `#[repr(u16)]`, `#[repr(u32)]`, or `#[repr(u64)]`); omit `#[repr(...)]` to \
				 default to `u8`",
			));
		}
		found = repr;
	}

	Ok(found)
}

fn validate_enum_container(item: &ItemEnum) -> syn::Result<()> {
	if !item.generics.params.is_empty() || item.generics.where_clause.is_some() {
		return Err(syn::Error::new_spanned(
			&item.generics,
			"`#[pod]` enums cannot be generic",
		));
	}

	if item
		.attrs
		.iter()
		.any(|attr| attr.path().is_ident("pinapod"))
	{
		return Err(syn::Error::new_spanned(
			item,
			"`#[pinapod(...)]` cannot override a `#[pod]` enum layout",
		));
	}

	reject_pina_attributes(&item.attrs)?;

	for attribute in item
		.attrs
		.iter()
		.filter(|attribute| attribute.path().is_ident("derive"))
	{
		let derives = attribute.parse_args_with(Punctuated::<Path, Token![,]>::parse_terminated)?;
		if let Some(derive) = derives.iter().find(|derive| {
			derive
				.segments
				.last()
				.is_some_and(|segment| segment.ident == "PinaPod")
		}) {
			return Err(syn::Error::new_spanned(
				derive,
				"Pina owns the `PinaPod` derive for `#[pod]` enums; remove the manual derive",
			));
		}
	}

	Ok(())
}

fn expand_enum(
	crate_path: &Path,
	mut item_enum: ItemEnum,
) -> syn::Result<proc_macro2::TokenStream> {
	validate_enum_container(&item_enum)?;

	let parsed_repr = parse_enum_repr(&item_enum.attrs)?;
	let repr = parsed_repr.unwrap_or(PodEnumRepr::U8);
	if parsed_repr.is_none() {
		item_enum.attrs.push(syn::parse_quote!(#[repr(u8)]));
	}

	if item_enum.variants.is_empty() {
		return Err(syn::Error::new_spanned(
			&item_enum,
			"`#[pod]` enums must declare at least one unit variant",
		));
	}

	let max_discriminant = repr.max_value();
	let mut seen_discriminants = BTreeSet::new();

	for variant in &item_enum.variants {
		reject_pina_attributes(&variant.attrs)?;
		reject_cfg_attributes(&variant.attrs)?;
		if variant
			.attrs
			.iter()
			.any(|attr| attr.path().is_ident("pinapod"))
		{
			return Err(syn::Error::new_spanned(
				variant,
				"`#[pinapod(...)]` attributes are not supported on `#[pod]` enum variants",
			));
		}
		if !matches!(variant.fields, Fields::Unit) {
			return Err(syn::Error::new_spanned(
				variant,
				"`#[pod]` enums only support unit variants with explicit integer discriminants; \
				 for payload-bearing state machines, pair a `#[pod]` status enum with `#[pod]` \
				 structs or separate `#[account]` discriminators",
			));
		}

		let Some((_, discriminant_expr)) = &variant.discriminant else {
			return Err(syn::Error::new_spanned(
				variant,
				format!(
					"`#[pod]` enum variant `{}` must declare an explicit integer discriminant \
					 (for example, `{} = 0`)",
					variant.ident, variant.ident
				),
			));
		};
		let Expr::Lit(ExprLit {
			lit: Lit::Int(literal),
			..
		}) = discriminant_expr
		else {
			return Err(syn::Error::new_spanned(
				discriminant_expr,
				"`#[pod]` enum discriminants must be non-negative integer literals",
			));
		};
		let value = literal.base10_parse::<u64>().map_err(|_| {
			syn::Error::new_spanned(
				literal,
				"`#[pod]` enum discriminant must fit in an unsigned integer",
			)
		})?;
		if value > max_discriminant {
			return Err(syn::Error::new_spanned(
				literal,
				format!(
					"`#[pod]` enum discriminant {value} exceeds `#[repr({})]` maximum \
					 ({max_discriminant})",
					repr.name()
				),
			));
		}
		if !seen_discriminants.insert(value) {
			return Err(syn::Error::new_spanned(
				literal,
				format!("duplicate `#[pod]` enum discriminant {value}"),
			));
		}
	}

	let derives = [
		syn::parse_quote!(::core::clone::Clone),
		syn::parse_quote!(::core::marker::Copy),
		syn::parse_quote!(::core::fmt::Debug),
		syn::parse_quote!(::core::cmp::PartialEq),
		syn::parse_quote!(::core::cmp::Eq),
		syn::parse_quote!(#crate_path::pinapod::PinaPod),
	];
	add_derives(&mut item_enum.attrs, &derives)?;
	item_enum
		.attrs
		.push(syn::parse_quote!(#[pinapod(crate = #crate_path::pinapod)]));

	let enum_name = item_enum.ident.clone();
	let zc_name = format_ident!("{}Zc", enum_name);
	let repr_bytes = repr.bytes();

	Ok(quote! {
		#item_enum

		const _: fn() = || {
			fn assert_storage<T: #crate_path::ZcElem>() {}

			assert_storage::<#zc_name>();
		};

		const _: () = {
			::core::assert!(::core::mem::align_of::<#zc_name>() == 1);
			::core::assert!(::core::mem::size_of::<#zc_name>() == #repr_bytes);
		};

		impl #crate_path::__PinaPodType for #enum_name {}
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	fn expand_str(args: proc_macro2::TokenStream, input: proc_macro2::TokenStream) -> String {
		expand(args, input).to_string()
	}

	#[test]
	fn expands_pod_struct_with_from_zc_and_marker_trait() {
		let expanded = expand_str(
			quote!(crate = my_pina),
			quote! {
				pub struct FeeConfig {
					pub maker_bps: u16,
					pub price: FixedU64<U16>,
					pub maybe_price: Option<FixedU64<U16>>,
					pub tiers: [u64; 2],
					pub side: OrderSide,
				}
			},
		);

		assert!(
			!expanded.contains("compile_error"),
			"unexpected error: {expanded}"
		);
		assert!(expanded.contains("impl :: core :: convert :: From < FeeConfig > for FeeConfigZc"));
		assert!(expanded.contains("impl my_pina :: __PinaPodType for FeeConfig"));
		assert!(expanded.contains("to_bits"));
		assert!(expanded.contains("PodOption :: some"));
		assert!(expanded.contains(". map (| __pina_elem |"));
		assert!(expanded.contains("assert_pod_type :: < OrderSide >"));
	}

	#[test]
	fn expands_pod_enums_across_all_unsigned_reprs() {
		let default_repr = expand_str(
			quote!(),
			quote! {
				pub enum OrderSide {
					Bid = 0,
					Ask = 1,
				}
			},
		);
		assert!(default_repr.contains("# [repr (u8)]"));
		assert!(default_repr.contains("size_of :: < OrderSideZc > () == 1usize"));
		assert!(default_repr.contains("impl :: pina :: __PinaPodType for OrderSide"));

		for (repr, bytes) in [
			(quote!(u8), "1usize"),
			(quote!(u16), "2usize"),
			(quote!(u32), "4usize"),
			(quote!(u64), "8usize"),
		] {
			let expanded = expand_str(
				quote!(),
				quote! {
					#[repr(#repr)]
					pub enum Status {
						Ready = 0,
						Done = 1,
					}
				},
			);
			assert!(
				expanded.contains(&format!("size_of :: < StatusZc > () == {bytes}")),
				"expected size {bytes}: {expanded}"
			);
		}
	}

	#[test]
	fn rejects_invalid_pod_args_and_items() {
		let bad_meta = expand_str(
			quote!(===),
			quote!(
				pub struct A {
					pub x: u8,
				}
			),
		);
		assert!(bad_meta.contains("compile_error"));

		let compact_arg = expand_str(
			quote!(compact),
			quote!(
				pub struct A {
					pub x: u8,
				}
			),
		);
		assert!(compact_arg.contains("apply `compact` on the enclosing"));

		let invalid_item_tokens = expand_str(quote!(), quote!(struct));
		assert!(invalid_item_tokens.contains("compile_error"));

		let wrong_item = expand_str(
			quote!(),
			quote!(
				fn helper() {}
			),
		);
		assert!(wrong_item.contains("named-field `struct` or a unit `enum`"));
	}

	#[test]
	fn rejects_invalid_pod_structs() {
		let empty = expand_str(
			quote!(),
			quote!(
				pub struct Empty {}
			),
		);
		assert!(empty.contains("must declare at least one field"));

		let tuple = expand_str(
			quote!(),
			quote!(
				pub struct Tuple(u8);
			),
		);
		assert!(tuple.contains("must have named fields"));

		let struct_pina_attr = expand_str(
			quote!(),
			quote! {
				#[pina(validate(with = check))]
				pub struct Bad {
					pub x: u8,
				}
			},
		);
		assert!(struct_pina_attr.contains("`#[pina(...)]` attributes are not supported"));

		let field_pina_attr = expand_str(
			quote!(),
			quote! {
				pub struct Bad {
					#[pina(validate(value >= 1))]
					pub x: u8,
				}
			},
		);
		assert!(field_pina_attr.contains("`#[pina(...)]` attributes are not supported"));
	}

	#[test]
	fn rejects_invalid_pod_enums() {
		let cases: &[(&str, proc_macro2::TokenStream)] = &[
			(
				"cannot be generic",
				quote!(
					pub enum Gen<T> {
						A = 0,
					}
				),
			),
			(
				"cannot override a `#[pod]` enum layout",
				quote!(
					#[pinapod(compact)]
					pub enum Bad {
						A = 0,
					}
				),
			),
			(
				"remove the manual derive",
				quote!(
					#[derive(PinaPod)]
					pub enum Bad {
						A = 0,
					}
				),
			),
			(
				"at most one",
				quote!(
					#[repr(u8)]
					#[repr(u16)]
					pub enum Bad {
						A = 0,
					}
				),
			),
			(
				"require an unsigned integer representation",
				quote!(
					#[repr(C)]
					pub enum Bad {
						A = 0,
					}
				),
			),
			(
				"require an unsigned integer representation",
				quote!(
					#[repr(u8, C)]
					pub enum Bad {
						A = 0,
					}
				),
			),
			(
				"at least one unit variant",
				quote!(
					pub enum Empty {}
				),
			),
			(
				"`#[pina(...)]` attributes are not supported",
				quote!(
					pub enum Bad {
						#[pina(foo)]
						A = 0,
					}
				),
			),
			(
				"`#[pinapod(...)]` attributes are not supported",
				quote!(
					pub enum Bad {
						#[pinapod(compact)]
						A = 0,
					}
				),
			),
			(
				"only support unit variants",
				quote!(
					pub enum Data {
						Active(u64) = 0,
					}
				),
			),
			(
				"must declare an explicit integer discriminant",
				quote!(
					pub enum Missing {
						A,
					}
				),
			),
			(
				"non-negative integer literals",
				quote!(
					pub enum Neg {
						A = -1,
					}
				),
			),
			(
				"must fit in an unsigned integer",
				quote!(
					pub enum Huge {
						A = 999999999999999999999999999999,
					}
				),
			),
			(
				"exceeds `#[repr(u8)]` maximum (255)",
				quote!(
					#[repr(u8)]
					pub enum TooBig {
						A = 256,
					}
				),
			),
			(
				"exceeds `#[repr(u16)]` maximum (65535)",
				quote!(
					#[repr(u16)]
					pub enum TooBig16 {
						A = 65536,
					}
				),
			),
			(
				"exceeds `#[repr(u32)]` maximum (4294967295)",
				quote!(
					#[repr(u32)]
					pub enum TooBig32 {
						A = 4294967296,
					}
				),
			),
			(
				"duplicate `#[pod]` enum discriminant 1",
				quote!(
					pub enum Dup {
						A = 1,
						B = 1,
					}
				),
			),
		];

		for (expected, input) in cases {
			let expanded = expand_str(quote!(), input.clone());
			assert!(
				expanded.contains(expected),
				"expected `{expected}` in: {expanded}"
			);
		}
		assert_eq!(PodEnumRepr::U64.name(), "u64");
		assert_eq!(PodEnumRepr::U64.max_value(), u64::MAX);

		let extra_derive = expand_str(
			quote!(),
			quote! {
				#[derive(Clone)]
				pub enum ExtraDerive {
					A = 0,
				}
			},
		);
		assert!(
			!extra_derive.contains("compile_error"),
			"non-PinaPod derive should be allowed: {extra_derive}"
		);

		let fallback_expr = native_to_pod_expr(
			&quote!(value),
			&syn::parse_quote!((u8,)),
			&syn::parse_quote!(::pina),
		);
		assert_eq!(
			fallback_expr.to_string(),
			":: core :: convert :: From :: from (value)"
		);
	}

	#[test]
	fn accepts_exact_max_enum_discriminants_and_rejects_cfg_on_members() {
		let max_cases: &[proc_macro2::TokenStream] = &[
			quote!(
				#[repr(u8)]
				pub enum Max8 {
					Max = 255,
				}
			),
			quote!(
				#[repr(u16)]
				pub enum Max16 {
					Max = 65535,
				}
			),
			quote!(
				#[repr(u32)]
				pub enum Max32 {
					Max = 4294967295,
				}
			),
			quote!(
				#[repr(u64)]
				pub enum Max64 {
					Max = 18446744073709551615,
				}
			),
		];
		for input in max_cases {
			let expanded = expand_str(quote!(), input.clone());
			assert!(
				!expanded.contains("compile_error"),
				"exact max discriminant must be accepted: {expanded}"
			);
		}

		let cfg_cases: &[proc_macro2::TokenStream] = &[
			quote! {
				pub struct CfgField {
					#[cfg(feature = "extra")]
					pub x: u8,
				}
			},
			quote! {
				pub struct CfgAttrField {
					#[cfg_attr(test, allow(dead_code))]
					pub x: u8,
				}
			},
			quote! {
				pub enum CfgVariant {
					#[cfg(feature = "extra")]
					A = 0,
				}
			},
			quote! {
				pub enum CfgAttrVariant {
					#[cfg_attr(test, allow(dead_code))]
					A = 0,
				}
			},
		];
		for input in cfg_cases {
			let expanded = expand_str(quote!(), input.clone());
			assert!(
				expanded.contains("wire layouts must be unconditional"),
				"expected cfg rejection in: {expanded}"
			);
		}
	}
}
