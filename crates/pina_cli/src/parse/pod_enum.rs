use syn::File;
use syn::Item;

use super::doc_comments::extract_docs;
use crate::error::IdlError;
use crate::ir::PinaPodEnumIr;
use crate::ir::PinaPodEnumVariantIr;

/// Extract local `#[pod]` and `#[derive(PinaPod)]` unit enums whose layout can
/// be resolved without type checking.
pub fn extract_pinapod_enums(file: &File) -> Result<Vec<PinaPodEnumIr>, IdlError> {
	let mut result = Vec::new();
	extract_pinapod_enums_from_items(&file.items, &mut result)?;
	Ok(result)
}

fn extract_pinapod_enums_from_items(
	items: &[Item],
	result: &mut Vec<PinaPodEnumIr>,
) -> Result<(), IdlError> {
	for item in items {
		match item {
			Item::Mod(item_mod) => {
				if !is_cfg_test(&item_mod.attrs)
					&& let Some((_, inner_items)) = &item_mod.content
				{
					extract_pinapod_enums_from_items(inner_items, result)?;
				}
			}
			Item::Enum(item_enum) => {
				if is_cfg_test(&item_enum.attrs) {
					continue;
				}
				let is_pod_attr = has_pod_attribute(&item_enum.attrs);
				if !is_pod_attr && !derives_pinapod(&item_enum.attrs) {
					continue;
				}

				let name = item_enum.ident.to_string();
				let repr_size = match repr_size(&item_enum.attrs) {
					Some(size) => size,
					None if is_pod_attr => 1,
					None => {
						return Err(IdlError::Other(format!(
							"PinaPod enum `{name}` requires #[repr(u8)], #[repr(u16)], \
							 #[repr(u32)], or #[repr(u64)]"
						)));
					}
				};
				if item_enum.variants.is_empty() {
					return Err(IdlError::Other(format!(
						"PinaPod enum `{name}` must declare at least one unit variant"
					)));
				}
				let max_discriminant = max_discriminant_for_repr(repr_size);
				let mut variants = Vec::new();

				for (index, variant) in item_enum.variants.iter().enumerate() {
					if index > max_discriminant {
						return Err(IdlError::Other(format!(
							"PinaPod enum `{name}` has more variants than its repr can encode"
						)));
					}
					if !variant.fields.is_empty() {
						return Err(IdlError::Other(format!(
							"PinaPod enum `{name}` variant `{}` must be a unit variant",
							variant.ident
						)));
					}
					let value = variant
						.discriminant
						.as_ref()
						.and_then(|(_, expression)| literal_u32(expression))
						.ok_or_else(|| {
							IdlError::Other(format!(
								"PinaPod enum `{name}` variant `{}` requires an explicit literal \
								 discriminant representable by Codama",
								variant.ident
							))
						})?;
					if value != index as u32 {
						return Err(IdlError::Other(format!(
							"PinaPod enum `{name}` variant `{}` uses discriminant {value}; \
							 generated JavaScript clients currently require contiguous \
							 discriminants starting at zero",
							variant.ident
						)));
					}

					variants.push(PinaPodEnumVariantIr {
						name: variant.ident.to_string(),
						value,
					});
				}

				result.push(PinaPodEnumIr {
					name,
					repr_size,
					variants,
					docs: extract_docs(&item_enum.attrs),
				});
			}
			_ => {}
		}
	}

	Ok(())
}

pub(crate) fn has_pod_attribute(attrs: &[syn::Attribute]) -> bool {
	attrs.iter().any(|attribute| {
		let path = attribute.path();
		match path.segments.len() {
			1 => path.is_ident("pod"),
			2 => {
				let first = &path.segments[0].ident;
				let second = &path.segments[1].ident;
				(first == "pina" || first == "pina_macros") && second == "pod"
			}
			_ => false,
		}
	})
}

pub(crate) fn is_cfg_test(attrs: &[syn::Attribute]) -> bool {
	attrs.iter().any(|attribute| {
		attribute.path().is_ident("cfg")
			&& attribute
				.parse_args::<syn::Meta>()
				.is_ok_and(|meta| cfg_meta_is_test_only(&meta))
	})
}

fn cfg_meta_is_test_only(meta: &syn::Meta) -> bool {
	match meta {
		syn::Meta::Path(path) => path.is_ident("test"),
		syn::Meta::List(list) if list.path.is_ident("all") => {
			list.parse_args_with(
				syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
			)
			.is_ok_and(|nested| nested.iter().any(cfg_meta_is_test_only))
		}
		syn::Meta::List(list) if list.path.is_ident("any") => {
			list.parse_args_with(
				syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
			)
			.is_ok_and(|nested| !nested.is_empty() && nested.iter().all(cfg_meta_is_test_only))
		}
		_ => false,
	}
}

fn derives_pinapod(attrs: &[syn::Attribute]) -> bool {
	attrs.iter().any(|attribute| {
		if !attribute.path().is_ident("derive") {
			return false;
		}

		let mut found = false;
		let _ = attribute.parse_nested_meta(|meta| {
			if meta
				.path
				.segments
				.last()
				.is_some_and(|segment| segment.ident == "PinaPod")
			{
				found = true;
			}
			Ok(())
		});
		found
	})
}

fn repr_size(attrs: &[syn::Attribute]) -> Option<usize> {
	for attribute in attrs {
		if !attribute.path().is_ident("repr") {
			continue;
		}

		let mut size = None;
		let _ = attribute.parse_nested_meta(|meta| {
			size = if meta.path.is_ident("u8") {
				Some(1)
			} else if meta.path.is_ident("u16") {
				Some(2)
			} else if meta.path.is_ident("u32") {
				Some(4)
			} else if meta.path.is_ident("u64") {
				Some(8)
			} else {
				size
			};
			Ok(())
		});
		if size.is_some() {
			return size;
		}
	}

	None
}

const fn max_discriminant_for_repr(repr_size: usize) -> usize {
	match repr_size {
		1 => u8::MAX as usize,
		2 => u16::MAX as usize,
		_ => u32::MAX as usize,
	}
}

fn literal_u32(expression: &syn::Expr) -> Option<u32> {
	let syn::Expr::Lit(syn::ExprLit {
		lit: syn::Lit::Int(literal),
		..
	}) = expression
	else {
		return None;
	};

	literal.base10_parse().ok()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn extracts_local_pinapod_enum() {
		let file = syn::parse_file(
			r#"
				/// A color stored on chain.
				#[derive(Clone, pina::PinaPod)]
				#[repr(u16)]
				enum Color {
					/// Red.
					Red = 0,
					Blue = 1,
				}
			"#,
		)
		.unwrap_or_else(|error| panic!("parse failed: {error}"));

		let enums = extract_pinapod_enums(&file).unwrap_or_else(|error| panic!("{error}"));
		assert_eq!(enums.len(), 1);
		assert_eq!(enums[0].name, "Color");
		assert_eq!(enums[0].repr_size, 2);
		assert_eq!(enums[0].variants[1].value, 1);
		assert_eq!(enums[0].docs, vec!["A color stored on chain."]);
	}

	#[test]
	fn extracts_pod_attr_enums_with_default_u8_repr_and_inline_modules() {
		let file = syn::parse_file(
			r#"
				/// Default u8 pod enum.
				#[pod]
				pub enum OrderSide {
					Bid = 0,
					Ask = 1,
				}

				pub mod types {
					#[pina::pod]
					#[repr(u32)]
					pub enum MarketPhase {
						Init = 0,
						Live = 1,
					}
				}

				#[cfg(not(test))]
				#[pod]
				pub enum EnvTier {
					Prod = 0,
				}

				#[cfg(test)]
				#[pod]
				pub enum EnvTier {
					TestOnly = 0,
				}

				#[cfg(all(test))]
				mod nested_test_mod {
					#[pod]
					pub enum InvalidTestEnum {}
				}

				#[cfg(any())]
				#[pod]
				pub enum EmptyAnyEnum {
					Only = 0,
				}

				#[cfg(test)]
				mod tests {
					#[pod]
					enum IgnoredTestEnum {
						Only = 0,
					}
				}
			"#,
		)
		.expect("parse failed");

		let enums = extract_pinapod_enums(&file).expect("extract enums");
		assert_eq!(enums.len(), 4);
		assert_eq!(enums[0].name, "OrderSide");
		assert_eq!(enums[0].repr_size, 1);
		assert_eq!(enums[1].name, "MarketPhase");
		assert_eq!(enums[1].repr_size, 4);
		assert_eq!(enums[2].name, "EnvTier");
		assert_eq!(enums[2].variants[0].name, "Prod");
		assert_eq!(enums[3].name, "EmptyAnyEnum");

		let empty_file = syn::parse_file("#[pod] pub enum Empty {}").expect("parse empty");
		assert!(
			extract_pinapod_enums(&empty_file)
				.unwrap_err()
				.to_string()
				.contains("at least one unit variant")
		);

		let missing_repr =
			syn::parse_file("#[derive(PinaPod)] pub enum MissingRepr { A = 0 }").expect("parse");
		assert!(
			extract_pinapod_enums(&missing_repr)
				.unwrap_err()
				.to_string()
				.contains("requires #[repr(u8)]")
		);

		let non_unit = syn::parse_file("#[pod] pub enum NonUnit { A(u8) = 0 }").expect("parse");
		assert!(
			extract_pinapod_enums(&non_unit)
				.unwrap_err()
				.to_string()
				.contains("must be a unit variant")
		);

		let max_u8_variants = (0..=255usize)
			.map(|index| format!("V{index} = {index}"))
			.collect::<Vec<_>>()
			.join(", ");
		let max_u8_file = syn::parse_file(&format!(
			"#[pina_macros::pod] pub enum MaxU8 {{ {max_u8_variants} }}\n\
			 #[other::pod] pub enum ForeignTwo {{ A = 0 }}\n\
			 #[a::b::pod] pub enum ForeignThree {{ A = 0 }}\n\
			 #[pod] #[repr(u16)] pub enum Wide16 {{ A = 0 }}\n\
			 #[pod] #[repr(u64)] pub enum Wide64 {{ A = 0 }}"
		))
		.expect("parse max u8");
		let parsed_max = extract_pinapod_enums(&max_u8_file).expect("256 u8 variants must pass");
		assert_eq!(parsed_max.len(), 3);
		assert_eq!(parsed_max[0].variants.len(), 256);
		assert_eq!(parsed_max[1].repr_size, 2);
		assert_eq!(parsed_max[2].repr_size, 8);

		assert_eq!(max_discriminant_for_repr(1), usize::from(u8::MAX));
		assert_eq!(max_discriminant_for_repr(2), usize::from(u16::MAX));
		assert_eq!(max_discriminant_for_repr(4), u32::MAX as usize);

		let too_many_variants = (0..=256usize)
			.map(|index| format!("V{index} = {index}"))
			.collect::<Vec<_>>()
			.join(", ");
		let overflow_file = syn::parse_file(&format!(
			"#[pod] pub enum TooMany {{ {too_many_variants} }}"
		))
		.expect("parse too many");
		assert!(
			extract_pinapod_enums(&overflow_file)
				.unwrap_err()
				.to_string()
				.contains("more variants than its repr")
		);
	}

	#[test]
	fn rejects_non_literal_discriminants() {
		let file = syn::parse_file(
			r#"
				#[derive(PinaPod)]
				#[repr(u8)]
				enum Color { Red = VALUE }
			"#,
		)
		.unwrap_or_else(|error| panic!("parse failed: {error}"));

		let error = extract_pinapod_enums(&file).expect_err("expression must fail closed");
		assert!(error.to_string().contains("explicit literal"));
	}

	#[test]
	fn rejects_sparse_discriminants_until_js_preserves_them() {
		let file = syn::parse_file(
			r#"
				#[derive(PinaPod)]
				#[repr(u8)]
				enum Color { Red = 0, Blue = 7 }
			"#,
		)
		.unwrap_or_else(|error| panic!("parse failed: {error}"));

		let error = extract_pinapod_enums(&file).expect_err("sparse enum must fail closed");
		assert!(error.to_string().contains("contiguous discriminants"));
	}
}
