//! Expansion for `#[instruction]`.

use darling::FromMeta;
use darling::ast::NestedMeta;
use quote::format_ident;
use quote::quote;
use syn::Fields;
use syn::ItemStruct;

use crate::args::InstructionArgs;
use crate::migration::MigrationExpansion;
use crate::schema;
use crate::support::add_derives;
use crate::support::generate_view_helpers;
use crate::support::resolve_discriminator_variant;
use crate::validation;
#[cfg(feature = "validation")]
use crate::validation::ValueTarget;

pub(crate) fn expand(
	args: proc_macro2::TokenStream,
	input: proc_macro2::TokenStream,
) -> proc_macro2::TokenStream {
	expand_with_resolver(args, input, crate::migration::instruction_expansion)
}

fn expand_with_resolver(
	args: proc_macro2::TokenStream,
	input: proc_macro2::TokenStream,
	resolve_migration: impl FnOnce(
		&ItemStruct,
		pina_abi::LayoutKind,
		Option<bool>,
	) -> syn::Result<crate::migration::InstructionMigration>,
) -> proc_macro2::TokenStream {
	// Parse macro arguments
	let nested_metas = match NestedMeta::parse_meta_list(args) {
		Ok(value) => value,
		Err(e) => return e.into_compile_error(),
	};

	let args = match InstructionArgs::from_list(&nested_metas) {
		Ok(v) => v,
		Err(error) => return validation::attribute_error(&error, "instruction"),
	};

	// Parse input struct
	let mut item_struct: ItemStruct = match syn::parse2(input) {
		Ok(v) => v,
		Err(e) => return e.to_compile_error(),
	};
	let schema_validations = match validation::take_value_validations(&mut item_struct) {
		Ok(value) => value,
		Err(error) => return error.to_compile_error(),
	};
	let capacity_proofs = schema::resolve_capacities(&mut item_struct);

	// Extract configuration
	let struct_name = item_struct.ident.clone();
	let zc_name = format_ident!("{}Zc", struct_name);
	let header_name = format_ident!("{}Header", struct_name);
	let ref_name = format_ident!("{}Ref", struct_name);
	let patch_name = format_ident!("{}Patch", struct_name);

	let InstructionArgs {
		crate_path,
		discriminator,
		variant,
		compact,
		migrations,
		validate,
	} = args;
	let has_validation =
		validation::validation_requested(&schema_validations.fields, validate.as_ref());
	#[cfg(not(feature = "validation"))]
	if has_validation {
		return validation::feature_error(&item_struct);
	}
	let (discriminator, variant) =
		match resolve_discriminator_variant(&discriminator, variant, &struct_name) {
			Ok(v) => v,
			Err(e) => return e.to_compile_error(),
		};
	let compact = compact.is_present();
	let (migration, snapshot) = match resolve_migration(
		&item_struct,
		if compact {
			pina_abi::LayoutKind::Compact
		} else {
			pina_abi::LayoutKind::Fixed
		},
		migrations.map(crate::args::MigrationsArg::is_enabled),
	) {
		Ok(crate::migration::InstructionMigration::None) => (None, None),
		Ok(crate::migration::InstructionMigration::Snapshot(snapshot)) => (None, Some(snapshot)),
		Ok(crate::migration::InstructionMigration::Envelope(migration)) => (Some(*migration), None),
		Err(error) => return error.to_compile_error(),
	};
	let migration_bytes = migration
		.as_ref()
		.map_or(0, MigrationExpansion::version_bytes);
	#[cfg(not(feature = "compact"))]
	if compact {
		return syn::Error::new_spanned(
			&item_struct.ident,
			"compact instruction support requires enabling the `compact` feature",
		)
		.to_compile_error();
	}
	let (schema_proofs, compact_schema) = if compact {
		match schema::validate_compact_schema(
			&item_struct,
			&crate_path,
			&discriminator,
			&header_name,
			migration_bytes,
		) {
			Ok(schema) => (schema.proofs.clone(), Some(schema)),
			Err(error) => return error.to_compile_error(),
		}
	} else {
		match schema::validate_fixed_schema(
			&item_struct,
			&crate_path,
			&discriminator,
			&zc_name,
			migration_bytes,
		) {
			Ok(proofs) => (proofs, None),
			Err(error) => return error.to_compile_error(),
		}
	};

	let derives = [syn::parse_quote!(#crate_path::pinapod::PinaPod)];

	if let Err(error) = add_derives(&mut item_struct.attrs, &derives) {
		return error.to_compile_error();
	}
	item_struct
		.attrs
		.push(syn::parse_quote!(#[pinapod(crate = #crate_path::pinapod, no_inherent)]));
	if compact {
		item_struct
			.attrs
			.push(syn::parse_quote!(#[pinapod(compact)]));
	}

	// Add discriminator field
	let Fields::Named(named_fields) = &mut item_struct.fields else {
		return syn::Error::new_spanned(item_struct, "Instruction structs must have named fields")
			.to_compile_error();
	};

	let discriminator_field = if compact {
		syn::parse_quote! {
			#[pinapod(skip_accessor, skip_patch)]
			discriminator: [u8; #discriminator::BYTES]
		}
	} else {
		syn::parse_quote! {
			#[pinapod(skip_accessor)]
			discriminator: [u8; #discriminator::BYTES]
		}
	};
	named_fields.named.insert(0, discriminator_field);
	if let Some(migration) = &migration {
		named_fields.named.insert(1, migration.field(false));
	}

	let error = quote!(#crate_path::ProgramError::InvalidInstructionData);
	let view_helpers = if let Some(schema) = &compact_schema {
		generate_compact_instruction_helpers(
			&crate_path,
			&error,
			&ref_name,
			&patch_name,
			schema,
			has_validation,
		)
	} else {
		generate_view_helpers(
			&crate_path,
			&error,
			false,
			has_validation,
			migration.as_ref(),
		)
	};
	#[cfg(feature = "validation")]
	let value_validation_impl = validation::generate_value_validation(
		&crate_path,
		compact_schema.as_ref().map_or_else(
			|| ValueTarget::Fixed(&zc_name),
			|schema| {
				ValueTarget::Compact {
					target: &ref_name,
					tails: &schema.tails,
				}
			},
		),
		&schema_validations.fields,
		validate.as_ref(),
		&quote!(#crate_path::ProgramError::InvalidInstructionData),
	);
	#[cfg(not(feature = "validation"))]
	let value_validation_impl = quote! {};

	let allow_large_stack = crate::support::host_allow_large_stack_frames();
	let compact_instruction_impl = compact.then(|| {
		quote! {
			#allow_large_stack
			impl #crate_path::PinaCompactInstruction for #struct_name {
				type Ref<'data> = #ref_name<'data>;
				type Patch<'patch> = #patch_name<'patch>;

				fn try_from_bytes(
					data: &[u8],
				) -> Result<Self::Ref<'_>, #crate_path::ProgramError> {
					Self::try_from_bytes(data)
				}

				fn initialize(
					data: &mut [u8],
					patch: &Self::Patch<'_>,
				) -> Result<usize, #crate_path::ProgramError> {
					Self::initialize(data, patch)
				}
			}
		}
	});

	let migration_impl = migration.as_ref().map(|migration| {
		migration.implementation(&crate_path, &struct_name, &discriminator, &variant)
	});
	let snapshot_impl = snapshot.as_ref().map(|snapshot| {
		snapshot.implementation(&crate_path, &struct_name, &discriminator, &variant)
	});
	let instruction_migration_impl = match migration.as_ref() {
		Some(migration) => {
			match migration.instruction_implementation(&crate_path, &struct_name) {
				Ok(value) => Some(value),
				Err(error) => return error.to_compile_error(),
			}
		}
		None => None,
	};
	let implementations = quote! {
		#allow_large_stack
		impl #struct_name {
			#view_helpers
		}

		impl #crate_path::HasDiscriminator for #struct_name {
			type Type = #discriminator;

			const VALUE: Self::Type = #discriminator::#variant;
		}

		#compact_instruction_impl
		#migration_impl
		#snapshot_impl
		#instruction_migration_impl

		#value_validation_impl
	};

	quote! {
		#item_struct
		#capacity_proofs
		#schema_proofs
		#implementations
	}
}

fn generate_compact_instruction_helpers(
	crate_path: &syn::Path,
	error: &proc_macro2::TokenStream,
	ref_name: &syn::Ident,
	patch_name: &syn::Ident,
	schema: &schema::CompactSchema,
	has_validation: bool,
) -> proc_macro2::TokenStream {
	let run_validation = cfg!(feature = "validation") && has_validation;
	let read_value = if run_validation {
		quote! {
			let value = #ref_name::new(data).map_err(|_| #error)?;
			if value.encoded_len() != data.len() {
				return Err(#error);
			}
			<#ref_name<'_> as #crate_path::PinaValidate>::validate(&value)?;

			Ok(value)
		}
	} else {
		quote! {
			let value = #ref_name::new(data).map_err(|_| #error)?;
			if value.encoded_len() != data.len() {
				return Err(#error);
			}

			Ok(value)
		}
	};
	let validate_initialized = if run_validation {
		quote! {
			let value = #ref_name::new(&data[..encoded_len]).map_err(|_| #error)?;
			if let Err(error) = <#ref_name<'_> as #crate_path::PinaValidate>::validate(&value) {
				data.fill(0);
				return Err(error);
			}
		}
	} else {
		quote! {}
	};
	let capacity_constants = schema.tails.iter().map(|tail| {
		let name = format_ident!("{}_CAPACITY", tail.name.to_string().to_uppercase());
		let field_name = tail.name.to_string();
		let capacity = &tail.capacity;
		let documentation = format!("Maximum element count for the `{field_name}` compact tail.");

		quote! {
			#[doc = #documentation]
			pub const #name: usize = #capacity;
		}
	});
	let projected_bytes = if schema.tails.iter().any(|tail| tail.optional) {
		quote!()
	} else {
		let count_arguments: Vec<_> = schema
			.tails
			.iter()
			.map(|tail| format_ident!("{}_count", tail.name))
			.collect();
		let capacity_checks = schema
			.tails
			.iter()
			.zip(&count_arguments)
			.map(|(tail, count)| {
				let capacity = format_ident!("{}_CAPACITY", tail.name.to_string().to_uppercase());

				quote! {
					if #count > Self::#capacity {
						return Err(#error);
					}
				}
			});
		let size_additions = schema
			.tails
			.iter()
			.zip(&count_arguments)
			.map(|(tail, count)| {
				let pod = &tail.pod;

				quote! {
					let tail_size = #count
						.checked_mul(::core::mem::size_of::<#pod>())
						.ok_or(#error)?;
					let size = size.checked_add(tail_size).ok_or(#error)?;
				}
			});

		quote! {
			/// Calculate the exact encoded size for the requested compact tail counts.
			///
			/// Count arguments follow the compact tails' declaration order.
			///
			/// # Errors
			///
			/// Returns `InvalidInstructionData` when any count exceeds its declared capacity or
			/// the byte-size calculation overflows.
			pub fn projected_bytes(
				#(#count_arguments: usize),*
			) -> Result<usize, #crate_path::ProgramError> {
				#(#capacity_checks)*

				let size = Self::HEADER_SIZE;
				#(#size_additions)*

				Ok(size)
			}
		}
	};

	quote! {
		/// The fixed header size, including the discriminator and tail length prefixes.
		pub const HEADER_SIZE: usize = <Self as #crate_path::PinaPodCompact>::HEADER_SIZE;

		/// The minimum encoded size permitted by this compact instruction schema.
		pub const MIN_SIZE: usize = <Self as #crate_path::PinaPodCompact>::MIN_SIZE;

		/// The maximum encoded size permitted by this compact instruction schema.
		pub const MAX_SIZE: usize = <Self as #crate_path::PinaPodCompact>::MAX_SIZE;

		/// Byte granularity of valid compact instruction payloads.
		pub const TAIL_ALIGNMENT: usize = <Self as #crate_path::PinaPodCompact>::TAIL_ALIGNMENT;

		#(#capacity_constants)*
		#projected_bytes

		/// Validate and borrow a compact instruction view.
		pub fn try_from_bytes(data: &[u8]) -> Result<#ref_name<'_>, #crate_path::ProgramError> {
			<Self as #crate_path::PinaPodCompact>::validate_storage_len(data.len())
				.map_err(|_| #error)?;

			if !<Self as #crate_path::HasDiscriminator>::matches_discriminator(data) {
				return Err(#error);
			}

			#read_value
		}

		/// Initialize compact instruction bytes from one complete patch.
		pub fn initialize(
			data: &mut [u8],
			patch: &#patch_name<'_>,
		) -> Result<usize, #crate_path::ProgramError> {
			data.fill(0);
			Self::__initialize_zeroed(data, patch)
		}

		#[doc(hidden)]
		pub fn __initialize_zeroed(
			data: &mut [u8],
			patch: &#patch_name<'_>,
		) -> Result<usize, #crate_path::ProgramError> {
			let encoded_len = patch.initialize_zeroed(data).map_err(|_| #error)?;
			<Self as #crate_path::HasDiscriminator>::write_discriminator(data);
			#validate_initialized

			Ok(encoded_len)
		}
	}
}

#[cfg(test)]
mod tests {
	use quote::quote;

	#[cfg(not(feature = "compact"))]
	#[test]
	fn compact_instructions_require_the_feature() {
		let expanded = super::expand(
			quote!(discriminator = InstructionType::Verify, compact),
			quote! {
				struct Verify {
					signature: pina::Vec<u8, 64>,
				}
			},
		)
		.to_string();

		assert!(
			expanded
				.contains("compact instruction support requires enabling the `compact` feature")
		);
	}

	#[cfg(feature = "compact")]
	#[test]
	fn compact_instructions_expand_required_optional_and_invalid_schemas() {
		let required = super::expand(
			quote!(discriminator = InstructionType::PostMemo, compact),
			quote! {
				struct PostMemo {
					nonce: u64,
					memo: pina::String<64>,
				}
			},
		)
		.to_string();
		assert!(required.contains("PinaCompactInstruction"));
		assert!(required.contains("fn projected_bytes"));
		assert!(required.contains("MEMO_CAPACITY"));
		assert!(required.contains("skip_patch"));
		assert!(required.contains("pinapod (compact)"));
		assert!(!required.contains("PinaValidate > :: validate"));

		#[cfg(feature = "validation")]
		{
			let validated = super::expand(
				quote!(discriminator = InstructionType::PostValidatedMemo, compact),
				quote! {
					struct PostValidatedMemo {
						#[pina(validate(value >= 1))]
						nonce: u64,
						memo: pina::String<64>,
					}
				},
			)
			.to_string();
			assert!(validated.contains("PinaValidate > :: validate"));

			let fixed_plain = super::expand(
				quote!(discriminator = InstructionType::FixedPlain),
				quote! {
					struct FixedPlain {
						nonce: u64,
					}
				},
			)
			.to_string();
			assert!(fixed_plain.contains("pub fn try_from_bytes"));
			assert!(!fixed_plain.contains("PinaValidate > :: validate"));
		}

		let optional = super::expand(
			quote!(discriminator = InstructionType::UpdateBio, compact),
			quote! {
				struct UpdateBio {
					bio: Option<pina::String<64>>,
				}
			},
		)
		.to_string();
		assert!(optional.contains("PinaCompactInstruction"));
		assert!(
			!optional.contains("fn projected_bytes"),
			"optional compact tails omit projected_bytes"
		);

		let missing_tail = super::expand(
			quote!(discriminator = InstructionType::Empty, compact),
			quote! {
				struct Empty {
					nonce: u64,
				}
			},
		)
		.to_string();
		assert!(missing_tail.contains("compile_error"));
	}

	#[test]
	fn instruction_expansion_supports_snapshot_and_envelope_migrations() {
		let snapshot_tokens = super::expand_with_resolver(
			quote!(discriminator = InstructionType::UpdateIx),
			quote! {
				struct UpdateIx {
					value: u64,
				}
			},
			|item, layout, _| {
				let schema = pina_abi::data_schema(item, layout).expect("schema");
				Ok(crate::migration::InstructionMigration::Snapshot(
					crate::migration::SnapshotExpansion {
						discriminator_bytes: 1,
						discriminator_value: 0,
						schema,
						defined_types: std::collections::BTreeMap::new(),
						manifest_prefix: String::new(),
					},
				))
			},
		)
		.to_string();
		assert!(snapshot_tokens.contains("ABI_VERSION"));
		assert!(snapshot_tokens.contains("SCHEMA_SHA256"));

		let envelope_tokens = super::expand_with_resolver(
			quote!(discriminator = InstructionType::UpdateIx, migrations),
			quote! {
				struct UpdateIx {
					value: u64,
				}
			},
			|item, layout, _| {
				let schema = pina_abi::data_schema(item, layout).expect("schema");
				let history = pina_abi::ContractHistory {
					identity: pina_abi::ContractIdentity::from_key("instruction:1:00")
						.expect("valid key"),
					rust_name: "UpdateIx".to_owned(),
					envelope: true,
					versions: vec![pina_abi::SchemaVersion {
						schema,
						process: None,
						transition: None,
					}],
				};
				Ok(crate::migration::InstructionMigration::Envelope(Box::new(
					crate::migration::MigrationExpansion {
						current_version: 0,
						version_type: pina_abi::MigrationVersionType::U8,
						discriminator_bytes: 1,
						discriminator_value: 0,
						history,
						defined_types: std::collections::BTreeMap::new(),
						manifest_prefix: String::new(),
					},
				)))
			},
		)
		.to_string();
		assert!(envelope_tokens.contains("migration_version"));
		assert!(envelope_tokens.contains("HasMigrationVersion"));
	}
}
