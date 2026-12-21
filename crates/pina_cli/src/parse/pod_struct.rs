use syn::Fields;
use syn::File;
use syn::Item;

use super::account_state::extract_named_fields;
use super::doc_comments::extract_docs;
use super::pod_enum::has_pod_attribute;
use super::pod_enum::is_cfg_test;
use crate::error::IdlError;
use crate::ir::PinaPodStructIr;

/// Extract local `#[pod]` fixed-layout structs whose layout can be resolved
/// without type checking.
pub fn extract_pinapod_structs(file: &File) -> Result<Vec<PinaPodStructIr>, IdlError> {
	let mut result = Vec::new();
	extract_pinapod_structs_from_items(&file.items, &mut result)?;
	Ok(result)
}

fn extract_pinapod_structs_from_items(
	items: &[Item],
	result: &mut Vec<PinaPodStructIr>,
) -> Result<(), IdlError> {
	for item in items {
		match item {
			Item::Mod(item_mod) => {
				if !is_cfg_test(&item_mod.attrs)
					&& let Some((_, inner_items)) = &item_mod.content
				{
					extract_pinapod_structs_from_items(inner_items, result)?;
				}
			}
			Item::Struct(item_struct) => {
				if is_cfg_test(&item_struct.attrs) || !has_pod_attribute(&item_struct.attrs) {
					continue;
				}
				let name = item_struct.ident.to_string();
				if !matches!(item_struct.fields, Fields::Named(_)) {
					return Err(IdlError::Other(format!(
						"`#[pod]` struct `{name}` must have named fields"
					)));
				}
				let fields = extract_named_fields(&item_struct.fields);
				if fields.is_empty() {
					return Err(IdlError::Other(format!(
						"`#[pod]` struct `{name}` must declare at least one field"
					)));
				}
				result.push(PinaPodStructIr {
					name,
					fields,
					docs: extract_docs(&item_struct.attrs),
				});
			}
			_ => {}
		}
	}

	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn extracts_pod_structs_from_root_and_inline_modules() {
		let file = syn::parse_file(
			r#"
				/// Fee schedule tier.
				#[pod]
				pub struct FeeTier {
					/// Maker fee in basis points.
					pub maker_bps: u16,
					pub active: bool,
				}

				pub mod nested {
					#[pina::pod(crate = ::pina)]
					pub struct OuterCfg {
						pub default_tier: super::FeeTier,
					}
				}

				#[cfg(not(test))]
				#[pod]
				pub struct EnvConfig {
					pub value: u8,
				}

				#[cfg(test)]
				#[pod]
				pub struct EnvConfig {
					pub value: u16,
				}

				#[cfg(any(test, feature = "production"))]
				#[pod]
				pub struct DualMode {
					pub enabled: bool,
				}

				#[cfg(all(test, feature = "extra"))]
				mod nested_tests {
					#[pod]
					struct InvalidFixture();
				}

				#[cfg(any(test, all(test, unix)))]
				mod all_test_branches {
					#[pod]
					struct EmptyInvalid {}
				}

				#[cfg(test)]
				mod tests {
					#[pod]
					struct IgnoredStruct {
						x: u8,
					}
				}

				#[other::pod]
				pub struct ForeignPod {
					pub x: u8,
				}

				pub struct PlainHelper {
					pub x: u8,
				}
			"#,
		)
		.expect("parse failed");

		let structs = extract_pinapod_structs(&file).expect("extract structs");
		assert_eq!(structs.len(), 4);
		assert_eq!(structs[0].name, "FeeTier");
		assert_eq!(structs[0].docs, vec!["Fee schedule tier."]);
		assert_eq!(structs[0].fields.len(), 2);
		assert_eq!(structs[0].fields[0].name, "maker_bps");
		assert_eq!(structs[0].fields[0].rust_type, "u16");
		assert_eq!(structs[1].name, "OuterCfg");
		assert_eq!(structs[1].fields[0].rust_type, "FeeTier");
		assert_eq!(structs[2].name, "EnvConfig");
		assert_eq!(structs[2].fields[0].rust_type, "u8");
		assert_eq!(structs[3].name, "DualMode");
	}

	#[test]
	fn rejects_empty_and_tuple_pod_structs() {
		let tuple_file = syn::parse_file("#[pod] pub struct TuplePod(u64);").unwrap();
		assert!(
			extract_pinapod_structs(&tuple_file)
				.unwrap_err()
				.to_string()
				.contains("must have named fields")
		);

		let empty_file = syn::parse_file("#[pod] pub struct EmptyPod {}").unwrap();
		assert!(
			extract_pinapod_structs(&empty_file)
				.unwrap_err()
				.to_string()
				.contains("at least one field")
		);
	}
}
