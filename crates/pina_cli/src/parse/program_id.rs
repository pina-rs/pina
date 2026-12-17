use solana_address::Address;
use syn::File;
use syn::Item;

use crate::error::IdlError;

/// Extract the first canonical address from top-level `declare_id!("...")` invocations.
///
/// Returns `None` when no declaration exists or any matching declaration is invalid.
pub fn extract_program_id(file: &File) -> Option<String> {
	try_extract_program_id(file).ok().flatten()
}

/// Extract the first canonical address while validating every matching declaration.
///
/// # Errors
///
/// Returns an error when any declaration is not a single string literal whose
/// value is a 32-byte Solana address encoded in Base58.
pub(crate) fn try_extract_program_id(file: &File) -> Result<Option<String>, IdlError> {
	let mut program_id = None;

	for item in &file.items {
		if let Item::Macro(item_macro) = item
			&& path_ends_with(&item_macro.mac.path, "declare_id")
		{
			let literal =
				syn::parse2::<syn::LitStr>(item_macro.mac.tokens.clone()).map_err(|error| {
					IdlError::Other(format!(
						"declare_id! requires a single string literal: {error}"
					))
				})?;
			// Solana's --program-id also accepts keypair paths; only addresses may reach the IDL.
			let address = literal.value().parse::<Address>().map_err(|error| {
				IdlError::Other(format!(
					"declare_id! requires a base58-encoded 32-byte Solana address: {error}"
				))
			})?;

			program_id.get_or_insert_with(|| address.to_string());
		}
	}

	Ok(program_id)
}

/// Extract a single unconditional `declare_id!` address across `files`.
///
/// Returns `None` when no `declare_id!` exists, when any `declare_id!` is
/// gated behind `#[cfg(...)]` (so static source parsing cannot know which
/// feature set is active), or when multiple distinct addresses are declared.
pub(crate) fn extract_unambiguous_program_id_from_files(files: &[&File]) -> Option<String> {
	let mut found: Option<String> = None;

	for file in files {
		for item in &file.items {
			let Item::Macro(item_macro) = item else {
				continue;
			};
			if !path_ends_with(&item_macro.mac.path, "declare_id") {
				continue;
			}
			if item_macro
				.attrs
				.iter()
				.any(|attr| attr.path().is_ident("cfg"))
			{
				return None;
			}
			let literal = syn::parse2::<syn::LitStr>(item_macro.mac.tokens.clone()).ok()?;
			let address = literal.value().parse::<Address>().ok()?.to_string();
			match &found {
				Some(existing) if existing != &address => return None,
				None => found = Some(address),
				_ => {}
			}
		}
	}

	found
}

fn path_ends_with(path: &syn::Path, ident: &str) -> bool {
	path.segments.last().is_some_and(|seg| seg.ident == ident)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn extracts_program_id() {
		let source = r#"declare_id!("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS");"#;
		let file = syn::parse_file(source).unwrap_or_else(|e| panic!("parse failed: {e}"));
		assert_eq!(
			extract_program_id(&file),
			Some("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS".into())
		);
	}

	#[test]
	fn returns_none_when_missing() {
		let source = "pub fn foo() {}";
		let file = syn::parse_file(source).unwrap_or_else(|e| panic!("parse failed: {e}"));
		assert_eq!(extract_program_id(&file), None);
	}

	#[test]
	fn preserves_the_first_address_after_validating_later_declarations() {
		let file = syn::parse_file(
			r#"
				declare_id!("11111111111111111111111111111111");
				declare_id!("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS");
			"#,
		)
		.unwrap();
		assert_eq!(
			try_extract_program_id(&file).unwrap().as_deref(),
			Some("11111111111111111111111111111111")
		);
	}

	#[test]
	fn rejects_invalid_declarations_after_a_valid_address() {
		for later in [r#"declare_id!("payer.json");"#, "declare_id!(PROGRAM_ID);"] {
			let file = syn::parse_file(&format!(
				r#"declare_id!("11111111111111111111111111111111"); {later}"#
			))
			.unwrap();
			let error = try_extract_program_id(&file).unwrap_err().to_string();
			assert!(error.contains("declare_id! requires"), "{error}");
			assert_eq!(extract_program_id(&file), None);
		}
	}

	#[test]
	fn accepts_rust_string_literals_and_canonicalizes_the_address() {
		for source in [
			r#"pina::declare_id!(r"11111111111111111111111111111111");"#,
			r#"declare_id!("\x311111111111111111111111111111111");"#,
		] {
			let file = syn::parse_file(source).unwrap();
			assert_eq!(
				extract_program_id(&file).as_deref(),
				Some("11111111111111111111111111111111")
			);
		}
	}

	#[test]
	fn rejects_paths_invalid_base58_and_wrong_address_lengths() {
		for value in [
			"keys/other-program.json",
			"/tmp/program.json",
			"../program.json",
			"",
			"0OIl",
			"1111111111111111111111111111111",
			"111111111111111111111111111111111",
			"111111111111111111111111111111111111111111111111",
		] {
			let file = syn::parse_file(&format!("declare_id!({value:?});")).unwrap();
			assert_eq!(extract_program_id(&file), None);
			let error = try_extract_program_id(&file).unwrap_err().to_string();
			assert!(
				error.contains("base58-encoded 32-byte Solana address"),
				"{error}"
			);
		}
	}

	#[test]
	fn rejects_nonliteral_and_extra_macro_arguments() {
		for source in [
			"declare_id!(PROGRAM_ID);",
			"declare_id!(123);",
			"declare_id!();",
			r#"declare_id!("11111111111111111111111111111111", "extra");"#,
		] {
			let file = syn::parse_file(source).unwrap();
			assert_eq!(extract_program_id(&file), None);
			let error = try_extract_program_id(&file).unwrap_err().to_string();
			assert!(error.contains("single string literal"), "{error}");
		}
	}

	#[test]
	fn unambiguous_program_id_rejects_cfg_gated_and_distinct_declarations() {
		let unconditional = syn::parse_file(
			r#"
			pub fn helper() {}
			other_macro!();
			declare_id!("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS");
			"#,
		)
		.expect("parse unconditional");
		let duplicate_same =
			syn::parse_file(r#"declare_id!("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS");"#)
				.expect("parse duplicate");
		assert_eq!(
			extract_unambiguous_program_id_from_files(&[&unconditional, &duplicate_same])
				.as_deref(),
			Some("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS")
		);

		let cfg_gated = syn::parse_file(
			r#"
			#[cfg(feature = "mainnet")]
			declare_id!("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS");
			#[cfg(not(feature = "mainnet"))]
			declare_id!("11111111111111111111111111111111");
			"#,
		)
		.expect("parse cfg_gated");
		assert_eq!(
			extract_unambiguous_program_id_from_files(&[&cfg_gated]),
			None
		);

		let distinct = syn::parse_file(
			r#"
			declare_id!("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS");
			declare_id!("11111111111111111111111111111111");
			"#,
		)
		.expect("parse distinct");
		assert_eq!(
			extract_unambiguous_program_id_from_files(&[&distinct]),
			None
		);
	}
}
