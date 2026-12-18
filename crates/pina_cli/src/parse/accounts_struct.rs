use syn::File;
use syn::Item;

use super::doc_comments::extract_docs;

/// A parsed `#[derive(Accounts)]` struct.
#[derive(Debug, Clone)]
pub struct AccountsStruct {
	pub name: String,
	pub fields: Vec<AccountsField>,
	pub docs: Vec<String>,
}

/// A single field inside an `#[derive(Accounts)]` struct.
#[expect(
	clippy::struct_excessive_bools,
	reason = "account field flags map directly to independent IDL account metadata properties"
)]
#[derive(Debug, Clone)]
pub struct AccountsField {
	pub name: String,
	pub docs: Vec<String>,
	pub is_mutable: bool,
	/// Whether the field's Rust type itself requires a signature (e.g.
	/// `SignerAccount<'a>` or `WritableSignerAccount<'a>`).
	pub is_signer: bool,
	/// Whether the field is wrapped in `Option<...>`, marking the account
	/// slot as optional in generated clients.
	pub is_optional: bool,
	/// Whether the field captures trailing `#[pina(remaining)]` accounts
	/// (which accept zero or more accounts via `remaining_accounts` rather
	/// than occupying a single required fixed account slot).
	pub is_remaining: bool,
	/// Canonical declarative account constraints used by the migration ABI.
	pub constraints: Vec<String>,
}

/// Extract all `#[derive(Accounts)]` structs from a file.
pub fn extract_accounts_structs(file: &File) -> Result<Vec<AccountsStruct>, syn::Error> {
	let mut result = Vec::new();

	for item in &file.items {
		let Item::Struct(item_struct) = item else {
			continue;
		};
		if !has_accounts_derive(&item_struct.attrs) {
			continue;
		}

		let crate_path = extract_crate_path(&item_struct.attrs);
		let fields = extract_account_fields(&item_struct.fields, &crate_path)?;
		let docs = extract_docs(&item_struct.attrs);

		result.push(AccountsStruct {
			name: item_struct.ident.to_string(),
			fields,
			docs,
		});
	}

	Ok(result)
}

fn extract_crate_path(attrs: &[syn::Attribute]) -> syn::Path {
	for attr in attrs {
		if !attr.path().is_ident("pina") {
			continue;
		}
		let mut found = None;
		let _ = attr.parse_nested_meta(|meta| {
			if meta.path.is_ident("crate") {
				let value = meta.value()?;
				found = Some(value.parse::<syn::Path>()?);
			}
			Ok(())
		});
		if let Some(path) = found {
			return path;
		}
	}

	syn::parse_quote!(pina)
}

pub(crate) fn has_accounts_derive(attrs: &[syn::Attribute]) -> bool {
	for attr in attrs {
		if !attr.path().is_ident("derive") {
			continue;
		}
		let Ok(meta_list) = attr.parse_args_with(
			syn::punctuated::Punctuated::<syn::Path, syn::Token![,]>::parse_terminated,
		) else {
			continue;
		};
		for path in &meta_list {
			if path.is_ident("Accounts") {
				return true;
			}
		}
	}
	false
}

fn extract_account_fields(
	fields: &syn::Fields,
	crate_path: &syn::Path,
) -> Result<Vec<AccountsField>, syn::Error> {
	let syn::Fields::Named(named) = fields else {
		return Ok(Vec::new());
	};

	named
		.named
		.iter()
		.map(|field| -> Result<AccountsField, syn::Error> {
			let name = field
				.ident
				.as_ref()
				.map_or_else(|| "unknown".to_owned(), ToString::to_string);
			let docs = extract_docs(&field.attrs);
			let (is_optional, is_mutable, is_signer) =
				if let Some((mutable, signer)) = type_is_optional_account(&field.ty, crate_path)? {
					(true, mutable, signer)
				} else {
					let (mutable, signer) = type_privileges(&field.ty, crate_path);
					(false, mutable, signer)
				};
			// Parse helper attributes here as well as during IR assembly so callers
			// of this parser receive the same precise diagnostics.
			let _ = super::validation::extract_attribute_properties(&field.attrs)?;
			let constraints = super::validation::canonical_account_constraints(&field.attrs)?;
			let is_remaining = constraints.iter().any(|c| c == "remaining")
				|| is_remaining_type(&field.ty, crate_path);

			Ok(AccountsField {
				name,
				docs,
				is_mutable,
				is_signer,
				is_optional,
				is_remaining,
				constraints,
			})
		})
		.collect()
}

fn last_type_ident(ty: &syn::Type) -> Option<&syn::Ident> {
	let syn::Type::Path(type_path) = ty else {
		return None;
	};

	type_path.path.segments.last().map(|segment| &segment.ident)
}

fn matches_crate_prefix(prefix: &[&syn::Ident], crate_path: &syn::Path) -> bool {
	let configured: Vec<&syn::Ident> = crate_path
		.segments
		.iter()
		.map(|segment| &segment.ident)
		.collect();
	prefix == configured.as_slice() || matches!(prefix, [root] if *root == "pina")
}

/// Return the terminal identifier only when `ty` refers to an unqualified type,
/// a `pina::` / `pina::handles::` path, or the configured `#[pina(crate = ...)]`
/// prefix (with or without `::handles`). Qualified user types such as
/// `child::SignerAccount<'a>` return `None` so nested `ParseAccounts` groups
/// with colliding names are not misclassified as built-in capability handles.
fn pina_handle_ident<'a>(ty: &'a syn::Type, crate_path: &syn::Path) -> Option<&'a syn::Ident> {
	let syn::Type::Path(type_path) = ty else {
		return None;
	};
	if type_path.qself.is_some() {
		return None;
	}
	let segments: Vec<&syn::Ident> = type_path
		.path
		.segments
		.iter()
		.map(|segment| &segment.ident)
		.collect();
	let (&ident, prefix) = segments.split_last()?;

	if prefix.is_empty() || matches_crate_prefix(prefix, crate_path) {
		return Some(ident);
	}
	if let Some((&module, crate_prefix)) = prefix.split_last()
		&& module == "handles"
		&& matches_crate_prefix(crate_prefix, crate_path)
	{
		return Some(ident);
	}
	None
}

/// Return `true` when `ty` is a remaining-accounts slice or handle type
/// (`&[AccountView]`, `&mut [AccountView]`, `ReadonlyAccounts`, `WritableAccounts`).
fn is_remaining_type(ty: &syn::Type, crate_path: &syn::Path) -> bool {
	if let syn::Type::Reference(reference) = ty {
		return matches!(reference.elem.as_ref(), syn::Type::Slice(_));
	}

	matches!(
		pina_handle_ident(ty, crate_path)
			.map(ToString::to_string)
			.as_deref(),
		Some("ReadonlyAccounts" | "WritableAccounts")
	)
}

/// Classify a non-optional account type's `(is_mutable, is_signer)` flags.
fn type_privileges(ty: &syn::Type, crate_path: &syn::Path) -> (bool, bool) {
	if let syn::Type::Reference(reference) = ty {
		return (reference.mutability.is_some(), false);
	}

	match pina_handle_ident(ty, crate_path)
		.map(ToString::to_string)
		.as_deref()
	{
		Some("WritableAccount" | "WritableAccounts") => (true, false),
		Some("SignerAccount") => (false, true),
		Some("WritableSignerAccount") => (true, true),
		_ => (false, false),
	}
}

/// Classify an inner `Option<...>` account type's `(is_mutable, is_signer)`.
fn optional_inner_privileges(inner: &syn::Type, crate_path: &syn::Path) -> Option<(bool, bool)> {
	if let syn::Type::Reference(reference) = inner {
		if last_type_ident(&reference.elem).is_some_and(|ident| ident == "AccountView") {
			return Some((reference.mutability.is_some(), false));
		}
		return None;
	}

	match pina_handle_ident(inner, crate_path)
		.map(ToString::to_string)
		.as_deref()
	{
		Some("ReadonlyAccount") => Some((false, false)),
		Some("WritableAccount") => Some((true, false)),
		Some("SignerAccount") => Some((false, true)),
		Some("WritableSignerAccount") => Some((true, true)),
		_ => None,
	}
}

/// Detect `Option<&AccountView>`, `Option<&mut AccountView>`, and `Option`
/// capability handle fields and report `(is_mutable, is_signer)`.
fn type_is_optional_account(
	ty: &syn::Type,
	crate_path: &syn::Path,
) -> Result<Option<(bool, bool)>, syn::Error> {
	let syn::Type::Path(type_path) = ty else {
		return Ok(None);
	};

	let Some(segment) = type_path.path.segments.last() else {
		return Ok(None);
	};
	if segment.ident != "Option" {
		return Ok(None);
	}

	let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments else {
		return Err(syn::Error::new_spanned(
			ty,
			"`Option` account fields require explicit type arguments, e.g. `Option<&AccountView>`",
		));
	};

	let [syn::GenericArgument::Type(inner)] = arguments.args.iter().collect::<Vec<_>>().as_slice()
	else {
		return Err(syn::Error::new_spanned(
			ty,
			"only `Option<&AccountView>`, `Option<&mut AccountView>`, and `Option` capability \
			 handle fields are supported",
		));
	};

	optional_inner_privileges(inner, crate_path)
		.map(Some)
		.ok_or_else(|| {
			syn::Error::new_spanned(
				ty,
				"only `Option<&AccountView>`, `Option<&mut AccountView>`, and `Option` capability \
			 handle fields are supported",
			)
		})
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn extracts_accounts_struct() {
		let source = r#"
			#[derive(Accounts, Debug)]
			pub struct InitializeAccounts<'a> {
				/// The authority.
				pub authority: &'a AccountView,
				/// The counter PDA.
				pub counter: &'a AccountView,
				/// System program.
				pub system_program: &'a AccountView,
			}
		"#;
		let file = syn::parse_file(source).unwrap_or_else(|e| panic!("parse failed: {e}"));
		let structs = extract_accounts_structs(&file).expect("valid accounts struct");
		assert_eq!(structs.len(), 1);
		assert_eq!(structs[0].name, "InitializeAccounts");
		assert_eq!(structs[0].fields.len(), 3);
		assert_eq!(structs[0].fields[0].name, "authority");
		assert_eq!(structs[0].fields[1].name, "counter");
		assert_eq!(structs[0].fields[2].name, "system_program");
		assert!(structs[0].fields.iter().all(|field| !field.is_mutable));
	}

	#[test]
	fn extracts_mutable_account_fields() {
		let source = r#"
			#[derive(Accounts, Debug)]
			pub struct UpdateAccounts<'a> {
				pub authority: &'a AccountView,
				pub state: &'a mut AccountView,
				#[pina(remaining)]
				pub remaining: &'a mut [AccountView],
			}
		"#;
		let file = syn::parse_file(source).unwrap_or_else(|e| panic!("parse failed: {e}"));
		let structs = extract_accounts_structs(&file).expect("valid accounts struct");

		assert_eq!(structs.len(), 1);
		assert_eq!(structs[0].fields.len(), 3);
		assert!(!structs[0].fields[0].is_mutable);
		assert!(structs[0].fields[1].is_mutable);
		assert!(structs[0].fields[2].is_mutable);
	}

	#[test]
	fn extracts_optional_account_fields() {
		let source = r#"
			#[derive(Accounts, Debug)]
			pub struct MakeAccounts<'a> {
				pub maker: &'a mut AccountView,
				pub escrow: Option<&'a mut AccountView>,
				pub witness: Option<&'a AccountView>,
				pub system_program: &'a AccountView,
			}
		"#;
		let file = syn::parse_file(source).unwrap_or_else(|e| panic!("parse failed: {e}"));
		let structs = extract_accounts_structs(&file).expect("valid accounts struct");

		assert_eq!(structs.len(), 1);
		let fields = &structs[0].fields;
		assert_eq!(fields.len(), 4);

		assert!(!fields[0].is_optional && fields[0].is_mutable);
		assert!(fields[1].is_optional && fields[1].is_mutable);
		assert!(fields[2].is_optional && !fields[2].is_mutable);
		assert!(!fields[3].is_optional && !fields[3].is_mutable);
	}

	#[test]
	fn rejects_invalid_optional_account_fields() {
		for ty in [
			"Option",
			"Option<'a>",
			"Option<u64>",
			"Option<&u64>",
			"Option<&mut u64>",
			"Option<&[AccountView]>",
		] {
			let source = format!(
				r#"
					#[derive(Accounts, Debug)]
					pub struct WeirdAccounts<'a> {{
						pub maker: &'a AccountView,
						pub invalid: {ty},
					}}
				"#
			);
			let file = syn::parse_file(&source).unwrap_or_else(|e| panic!("parse failed: {e}"));
			let error = extract_accounts_structs(&file)
				.expect_err("invalid optional account field must fail IDL extraction");
			assert!(error.to_string().contains("Option<&AccountView>"));
		}
	}

	#[test]
	fn handles_non_named_structs_and_non_option_paths() {
		let file = syn::parse_file(
			r#"
				#[derive(Accounts)]
				struct TupleAccounts(&'static AccountView);
				#[derive(Accounts)]
				struct UnitAccounts;
			"#,
		)
		.expect("valid Rust syntax");
		let structs = extract_accounts_structs(&file).expect("non-named structs are tolerated");
		assert_eq!(structs.len(), 2);
		assert!(structs.iter().all(|item| item.fields.is_empty()));

		let default_crate: syn::Path = syn::parse_quote!(pina);
		let non_option = syn::parse_quote!(u64);
		assert_eq!(
			type_is_optional_account(&non_option, &default_crate).unwrap(),
			None
		);

		let empty_path = syn::Type::Path(syn::TypePath {
			attrs: Vec::new(),
			qself: None,
			path: syn::Path {
				leading_colon: None,
				segments: syn::punctuated::Punctuated::new(),
			},
		});
		assert_eq!(
			type_is_optional_account(&empty_path, &default_crate).unwrap(),
			None
		);
	}

	#[test]
	fn accepts_qualified_optional_account_view() {
		let source = r#"
			#[derive(Accounts, Debug)]
			pub struct QualifiedAccounts<'a> {
				pub account: Option<&'a pina::AccountView>,
			}
		"#;
		let file = syn::parse_file(source).unwrap_or_else(|e| panic!("parse failed: {e}"));
		let structs = extract_accounts_structs(&file).expect("qualified AccountView");
		assert!(structs[0].fields[0].is_optional);
		assert!(!structs[0].fields[0].is_mutable);
	}

	#[test]
	fn rejects_misspelled_validation_rules_with_available_options() {
		let source = r#"
			#[derive(Accounts)]
			struct ValidateAccounts<'a> {
				#[pina(validate(singner))]
				authority: &'a AccountView,
			}
		"#;
		let file = syn::parse_file(source).expect("valid Rust");
		let error = extract_accounts_structs(&file).expect_err("misspelled rule must fail");
		let message = error.to_string();

		assert!(message.contains("unknown account validation rule"));
		assert!(message.contains("`signer`"));
		assert!(message.contains("`distinct_from`"));
	}

	#[test]
	fn extracts_capability_handles_optional_handles_and_remaining_handles() {
		let source = r#"
			#[derive(Accounts, Debug)]
			pub struct HandleAccounts<'a> {
				pub payer: WritableSignerAccount<'a>,
				pub authority: pina::SignerAccount<'a>,
				pub state: WritableAccount<'a>,
				pub config: ReadonlyAccount<'a>,
				pub opt_ws: Option<WritableSignerAccount<'a>>,
				pub opt_s: Option<SignerAccount<'a>>,
				pub opt_w: Option<WritableAccount<'a>>,
				pub opt_r: Option<ReadonlyAccount<'a>>,
				#[pina(remaining)]
				pub extra: WritableAccounts<'a>,
			}
		"#;
		let file = syn::parse_file(source).expect("valid Rust");
		let structs = extract_accounts_structs(&file).expect("extract handle structs");
		assert_eq!(structs.len(), 1);
		let fields = &structs[0].fields;
		assert_eq!(fields.len(), 9);

		// payer: WritableSignerAccount
		assert!(fields[0].is_mutable && fields[0].is_signer && !fields[0].is_optional);
		// authority: SignerAccount
		assert!(!fields[1].is_mutable && fields[1].is_signer && !fields[1].is_optional);
		// state: WritableAccount
		assert!(fields[2].is_mutable && !fields[2].is_signer && !fields[2].is_optional);
		// config: ReadonlyAccount
		assert!(!fields[3].is_mutable && !fields[3].is_signer && !fields[3].is_optional);
		// opt_ws: Option<WritableSignerAccount>
		assert!(fields[4].is_mutable && fields[4].is_signer && fields[4].is_optional);
		// opt_s: Option<SignerAccount>
		assert!(!fields[5].is_mutable && fields[5].is_signer && fields[5].is_optional);
		// opt_w: Option<WritableAccount>
		assert!(fields[6].is_mutable && !fields[6].is_signer && fields[6].is_optional);
		// opt_r: Option<ReadonlyAccount>
		assert!(!fields[7].is_mutable && !fields[7].is_signer && fields[7].is_optional);
		// extra: WritableAccounts (remaining)
		assert!(
			fields[8].is_mutable
				&& !fields[8].is_signer
				&& !fields[8].is_optional
				&& fields[8].is_remaining
		);
		assert!(!fields[0].is_remaining);

		let ro_rem_source = r#"
			#[derive(Accounts)]
			pub struct ReadonlyRem<'a> {
				pub handles_signer: pina::handles::SignerAccount<'a>,
				pub extra: pina::handles::ReadonlyAccounts<'a>,
				pub raw_slice: &'a [AccountView],
				pub nested: child::SignerAccount<'a>,
				pub qself_nested: <Foo as Bar>::WritableSignerAccount,
			}
		"#;
		let ro_file = syn::parse_file(ro_rem_source).expect("valid Rust");
		let ro_structs = extract_accounts_structs(&ro_file).expect("extract ro remaining");
		let ro_fields = &ro_structs[0].fields;
		assert!(!ro_fields[0].is_mutable && ro_fields[0].is_signer && !ro_fields[0].is_remaining);
		assert!(!ro_fields[1].is_mutable && !ro_fields[1].is_signer && ro_fields[1].is_remaining);
		assert!(!ro_fields[2].is_mutable && !ro_fields[2].is_signer && ro_fields[2].is_remaining);
		// Qualified nested group `child::SignerAccount` must NOT be classified as a built-in signer handle.
		assert!(!ro_fields[3].is_mutable && !ro_fields[3].is_signer && !ro_fields[3].is_remaining);
		assert!(!ro_fields[4].is_mutable && !ro_fields[4].is_signer && !ro_fields[4].is_remaining);
		let default_crate: syn::Path = syn::parse_quote!(pina);
		let custom_crate: syn::Path = syn::parse_quote!(framework);
		assert!(pina_handle_ident(&syn::parse_quote!((u8, u8)), &default_crate).is_none());
		assert!(
			pina_handle_ident(
				&syn::parse_quote!(pina::other::SignerAccount<'a>),
				&default_crate
			)
			.is_none()
		);
		assert!(
			pina_handle_ident(
				&syn::parse_quote!(other::handles::SignerAccount<'a>),
				&default_crate
			)
			.is_none()
		);
		assert_eq!(
			pina_handle_ident(
				&syn::parse_quote!(pina::handles::ReadonlyAccounts<'a>),
				&default_crate
			)
			.map(ToString::to_string)
			.as_deref(),
			Some("ReadonlyAccounts")
		);

		let custom_crate_source = r#"
			#[derive(Accounts)]
			#[pina(crate = framework)]
			pub struct CustomCrateAccounts<'a> {
				pub signer: framework::SignerAccount<'a>,
				pub extra: framework::handles::WritableAccounts<'a>,
				pub nested: child::SignerAccount<'a>,
			}
		"#;
		let custom_file = syn::parse_file(custom_crate_source).expect("valid Rust");
		let custom_structs =
			extract_accounts_structs(&custom_file).expect("extract custom crate structs");
		let custom_fields = &custom_structs[0].fields;
		assert!(
			!custom_fields[0].is_mutable
				&& custom_fields[0].is_signer
				&& !custom_fields[0].is_remaining
		);
		assert!(
			custom_fields[1].is_mutable
				&& !custom_fields[1].is_signer
				&& custom_fields[1].is_remaining
		);
		assert!(
			!custom_fields[2].is_mutable
				&& !custom_fields[2].is_signer
				&& !custom_fields[2].is_remaining
		);
		assert!(
			pina_handle_ident(
				&syn::parse_quote!(framework::other::SignerAccount<'a>),
				&custom_crate
			)
			.is_none()
		);
	}
}
