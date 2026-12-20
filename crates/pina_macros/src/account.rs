//! Expansion for `#[account]`.

use darling::FromMeta;
use darling::ast::NestedMeta;
use quote::format_ident;
use quote::quote;
use syn::Fields;
use syn::ItemStruct;

use crate::args::AccountArgs;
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
	// Parse macro arguments
	let nested_metas = match NestedMeta::parse_meta_list(args) {
		Ok(value) => value,
		Err(e) => return e.into_compile_error(),
	};

	let args = match AccountArgs::from_list(&nested_metas) {
		Ok(v) => v,
		Err(error) => return validation::attribute_error(&error, "account"),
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
	let struct_visibility = item_struct.vis.clone();
	let zc_name = format_ident!("{}Zc", struct_name);
	let header_name = format_ident!("{}Header", struct_name);
	let ref_name = format_ident!("{}Ref", struct_name);
	let patch_name = format_ident!("{}Patch", struct_name);

	let AccountArgs {
		crate_path,
		discriminator,
		variant,
		compact,
		migrations,
		non_closable,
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
	let non_closable = non_closable.is_present();
	let migration = match crate::migration::expansion(
		&item_struct,
		pina_abi::ContractKind::Account,
		if compact {
			pina_abi::LayoutKind::Compact
		} else {
			pina_abi::LayoutKind::Fixed
		},
		migrations.map(crate::args::MigrationsArg::is_enabled),
	) {
		Ok(value) => value,
		Err(error) => return error.to_compile_error(),
	};
	let migration_bytes = migration
		.as_ref()
		.map_or(0, MigrationExpansion::version_bytes);
	#[cfg(not(feature = "compact"))]
	if compact {
		return syn::Error::new_spanned(
			&item_struct.ident,
			"compact account support requires enabling the `compact` feature",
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
		return syn::Error::new_spanned(item_struct, "Account structs must have named fields")
			.to_compile_error();
	};

	let discriminator_field = syn::parse_quote! {
		#[pinapod(skip_accessor, skip_patch)]
		discriminator: [u8; #discriminator::BYTES]
	};
	named_fields.named.insert(0, discriminator_field);
	if let Some(migration) = &migration {
		named_fields.named.insert(1, migration.field(true));
	}

	let error = quote!(#crate_path::ProgramError::InvalidAccountData);
	let view_helpers = if let Some(schema) = &compact_schema {
		generate_compact_view_helpers(
			&crate_path,
			&error,
			&ref_name,
			&patch_name,
			schema,
			has_validation,
			migration.as_ref(),
		)
	} else {
		generate_view_helpers(
			&crate_path,
			&error,
			true,
			has_validation,
			migration.as_ref(),
		)
	};
	let validation_type = if compact { &header_name } else { &zc_name };
	let validation_impl = generate_validation_impl(&crate_path, validation_type);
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
		&quote!(#crate_path::ProgramError::InvalidAccountData),
	);
	#[cfg(not(feature = "validation"))]
	let value_validation_impl = quote! {};
	#[cfg(feature = "validation")]
	let application_validation_hook = (!compact && has_validation).then(|| {
		quote! {
			fn validate_account_value(value: &Self::Zc) -> #crate_path::ProgramResult {
				<#zc_name as #crate_path::PinaValidate>::validate(value)
			}
		}
	});
	#[cfg(not(feature = "validation"))]
	let application_validation_hook: Option<proc_macro2::TokenStream> = None;
	// The compact validation hook must not depend on the `validation`
	// feature: it routes the generic validate path through the generated
	// reader, which enforces the migration version envelope.
	let compact_validation_hook = quote! {
		fn validate_account_data(data: &[u8]) -> Result<(), #crate_path::ProgramError> {
			Self::try_from_bytes(data).map(|_| ())
		}
	};
	let closable_impl = if non_closable {
		quote! { impl #crate_path::NonClosableAccount for #struct_name {} }
	} else if compact {
		quote! {
			impl #crate_path::ClosableAccount for #struct_name {
				#[inline(always)]
				fn matches_closable_data(data: &[u8]) -> bool {
					<Self as #crate_path::PinaCompactAccount>::validate_account_data(data).is_ok()
				}
			}
		}
	} else {
		quote! {
			impl #crate_path::ClosableAccount for #struct_name {
				#[inline(always)]
				fn matches_closable_data(data: &[u8]) -> bool {
					<Self as #crate_path::PinaAccount>::validate_account_data(data).is_ok()
				}
			}
		}
	};
	let discriminator_path_key = discriminator
		.segments
		.iter()
		.map(|segment| segment.ident.to_string())
		.collect::<Vec<_>>()
		.join("__");
	let discriminator_slot_const = (!discriminator_path_key.is_empty()).then(|| {
		let slot_ident = format_ident!(
			"__PINA_ACCOUNT_DISCRIMINATOR_SLOT_{}_{}",
			discriminator_path_key,
			variant
		);
		quote! {
			#[doc(hidden)]
			#[allow(dead_code, non_upper_case_globals)]
			const #slot_ident: () = ();
		}
	});
	let allow_large_stack = crate::support::host_allow_large_stack_frames();
	let account_impl = if compact {
		quote! {
			#allow_large_stack
			impl #crate_path::PinaCompactAccount for #struct_name {
				type Ref<'data> = #ref_name<'data>;
				type Patch<'patch> = #patch_name<'patch>;

				const __DERIVED_COMPACT_VALIDATE_SIZE: bool = true;

				fn try_from_bytes(
					data: &[u8],
				) -> Result<Self::Ref<'_>, #crate_path::ProgramError> {
					Self::try_from_bytes(data)
				}

				#compact_validation_hook

				fn updated_len(
					data: &[u8],
					patch: &Self::Patch<'_>,
				) -> Result<usize, #crate_path::ProgramError> {
					Self::updated_len(data, patch)
				}

				fn update(
					data: &mut [u8],
					patch: &Self::Patch<'_>,
				) -> Result<usize, #crate_path::ProgramError> {
					Self::update(data, patch)
				}

				fn initialize(
					data: &mut [u8],
					patch: &Self::Patch<'_>,
				) -> Result<usize, #crate_path::ProgramError> {
					Self::initialize(data, patch)
				}

				fn __try_update_or_len(
					data: &mut [u8],
					patch: &Self::Patch<'_>,
				) -> Result<Result<usize, usize>, #crate_path::ProgramError> {
					Self::__try_update_or_len(data, patch)
				}

				fn __initialize_zeroed(
					data: &mut [u8],
					patch: &Self::Patch<'_>,
				) -> Result<usize, #crate_path::ProgramError> {
					Self::__initialize_zeroed(data, patch)
				}
			}

			impl<'__pina_patch> #crate_path::PinaCompactPatch<#struct_name>
				for #patch_name<'__pina_patch>
			{
				#[inline(always)]
				fn as_pina_patch(
					&self,
				) -> &<#struct_name as #crate_path::PinaCompactAccount>::Patch<'_> {
					self
				}
			}

		}
	} else {
		let write_version = migration.as_ref().map(MigrationExpansion::write_zc_version);
		// Migration-aware fixed accounts override the envelope hook so the
		// generic read paths (`as_account`, `as_account_mut`, and every
		// `T: PinaAccount` caller) reject stale versions exactly like the
		// generated inherent readers do.
		let require_current_envelope =
			emit_require_current_envelope(&crate_path, migration.as_ref());
		quote! {
			#allow_large_stack
			impl #crate_path::PinaAccount for #struct_name {
				#application_validation_hook

				#require_current_envelope

				fn write_zc_discriminator(
					value: &mut <Self as #crate_path::PinaPodFixed>::Zc,
				) {
					<Self as #crate_path::HasDiscriminator>::write_discriminator(
						&mut value.discriminator,
					);
					#write_version
				}

				fn __initialize_zeroed<F>(
					data: &mut [u8],
					initialize: F,
				) -> Result<&mut <Self as #crate_path::PinaPodFixed>::Zc, #crate_path::ProgramError>
				where
					F: FnOnce(&mut <Self as #crate_path::PinaPodFixed>::Zc) -> Result<(), #crate_path::PinaPodError>,
				{
					#crate_path::__initialize_derived_zeroed::<Self, F>(data, initialize)
				}
			}
		}
	};
	let migration_impl = migration.as_ref().map(|migration| {
		migration.implementation(&crate_path, &struct_name, &discriminator, &variant)
	});
	let account_migration = match migration.as_ref() {
		Some(migration) => {
			match migration.account_implementation(&crate_path, &struct_name, &struct_visibility) {
				Ok(implementation) => implementation,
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

		impl #crate_path::__AccountDiscriminatorKey for #struct_name {
			const DISCRIMINATOR_WIDTH: usize =
				<#discriminator as #crate_path::IntoDiscriminator>::BYTES;
			const DISCRIMINATOR_LE: [u8; 8] = ((#discriminator::#variant) as u64).to_le_bytes();
		}

		#closable_impl

		#discriminator_slot_const

		#migration_impl

		#validation_impl
		#value_validation_impl

		#account_impl
		#account_migration
	};

	quote! {
		#item_struct
		#capacity_proofs
		#schema_proofs
		#implementations
	}
}

fn generate_validation_impl(
	crate_path: &syn::Path,
	validation_type: &syn::Ident,
) -> proc_macro2::TokenStream {
	#[cfg(feature = "verbose-logs")]
	let track_caller = quote!(#[track_caller]);
	#[cfg(not(feature = "verbose-logs"))]
	let track_caller = quote!();
	let allow_large_stack = crate::support::host_allow_large_stack_frames();

	quote! {
		#allow_large_stack
		impl #crate_path::AccountValidation for #validation_type {
			#track_caller
			fn assert<F>(&self, condition: F) -> Result<&Self, #crate_path::ProgramError>
			where
				F: Fn(&Self) -> bool,
			{
				if condition(self) {
					return Ok(self);
				}

				#crate_path::log!("Account is invalid");
				#crate_path::log_caller();

				Err(#crate_path::ProgramError::InvalidAccountData)
			}

			#track_caller
			fn assert_msg<F>(&self, condition: F, msg: &str) -> Result<&Self, #crate_path::ProgramError>
			where
				F: Fn(&Self) -> bool,
			{
				match #crate_path::assert(
					condition(self),
					#crate_path::ProgramError::InvalidAccountData,
					msg,
				) {
					Err(err) => Err(err),
					Ok(()) => Ok(self),
				}
			}

			#track_caller
			fn assert_mut<F>(&mut self, condition: F) -> Result<&mut Self, #crate_path::ProgramError>
			where
				F: Fn(&Self) -> bool,
			{
				if condition(self) {
					return Ok(self);
				}

				#crate_path::log!("Account is invalid");
				#crate_path::log_caller();

				Err(#crate_path::ProgramError::InvalidAccountData)
			}

			#track_caller
			fn assert_mut_msg<F>(
				&mut self,
				condition: F,
				msg: &str,
			) -> Result<&mut Self, #crate_path::ProgramError>
			where
				F: Fn(&Self) -> bool,
			{
				match #crate_path::assert(
					condition(self),
					#crate_path::ProgramError::InvalidAccountData,
					msg,
				) {
					Err(err) => Err(err),
					Ok(()) => Ok(self),
				}
			}
		}
	}
}

fn generate_compact_view_helpers(
	crate_path: &syn::Path,
	error: &proc_macro2::TokenStream,
	ref_name: &syn::Ident,
	patch_name: &syn::Ident,
	schema: &schema::CompactSchema,
	has_validation: bool,
	migration: Option<&MigrationExpansion>,
) -> proc_macro2::TokenStream {
	let require_current = migration.map(|_| MigrationExpansion::require_current(crate_path));
	let write_current = migration.map(|_| MigrationExpansion::write_current(crate_path));
	let run_validation = cfg!(feature = "validation") && has_validation;
	let read_value = if run_validation {
		quote! {
			let value = #ref_name::new(data).map_err(|_| #error)?;
			<#ref_name<'_> as #crate_path::PinaValidate>::validate(&value)?;

			Ok(value)
		}
	} else {
		quote! {
			#ref_name::new(data).map_err(|_| #error)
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
	let validate_updated = if run_validation {
		quote! {
			let value = #ref_name::new(&data[..encoded_len]).map_err(|_| #error)?;
			<#ref_name<'_> as #crate_path::PinaValidate>::validate(&value)?;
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
			/// Returns `InvalidAccountData` when any count exceeds its declared capacity or the
			/// byte-size calculation overflows.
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

	let validate_compact_header =
		if migration.is_some_and(MigrationExpansion::has_historical_versions) {
			quote! {
				if !<Self as #crate_path::HasDiscriminator>::matches_discriminator(data) {
					return Err(#error);
				}
				#require_current
				<Self as #crate_path::PinaPodCompact>::validate_storage_len(data.len())
					.map_err(|_| #error)?;
			}
		} else {
			quote! {
				<Self as #crate_path::PinaPodCompact>::validate_storage_len(data.len())
					.map_err(|_| #error)?;

				if !<Self as #crate_path::HasDiscriminator>::matches_discriminator(data) {
					return Err(#error);
				}
				#require_current
			}
		};

	quote! {
		/// The fixed header size, including the discriminator and tail length prefix.
		pub const HEADER_SIZE: usize = <Self as #crate_path::PinaPodCompact>::HEADER_SIZE;

		/// The minimum encoded and allocated size permitted by this compact schema.
		pub const MIN_SIZE: usize = <Self as #crate_path::PinaPodCompact>::MIN_SIZE;

		/// The maximum encoded size permitted by this compact schema.
		pub const MAX_SIZE: usize = <Self as #crate_path::PinaPodCompact>::MAX_SIZE;

		/// Byte granularity of valid compact account allocations.
		pub const TAIL_ALIGNMENT: usize = <Self as #crate_path::PinaPodCompact>::TAIL_ALIGNMENT;

		#(#capacity_constants)*
		#projected_bytes

		/// Validate and borrow a compact account view.
		pub fn try_from_bytes(data: &[u8]) -> Result<#ref_name<'_>, #crate_path::ProgramError> {
			#validate_compact_header

			#read_value
		}

		/// Calculate the encoded length after applying `patch` without changing `data`.
		pub fn updated_len(
			data: &[u8],
			patch: &#patch_name<'_>,
		) -> Result<usize, #crate_path::ProgramError> {
			#validate_compact_header

			patch.updated_len(data).map_err(|_| #error)
		}

		/// Apply `patch` to initialized compact account storage.
		///
		/// Structural patch failures are atomic. With the `validation` feature,
		/// application validation runs after the patch is written. Propagate an
		/// application-validation error so the Solana runtime rolls the instruction
		/// back instead of committing the rejected representation.
		pub fn update(
			data: &mut [u8],
			patch: &#patch_name<'_>,
		) -> Result<usize, #crate_path::ProgramError> {
			match Self::__try_update_or_len(data, patch)? {
				Ok(encoded_len) => Ok(encoded_len),
				Err(_) => Err(#error),
			}
		}

		#[doc(hidden)]
		pub fn __try_update_or_len(
			data: &mut [u8],
			patch: &#patch_name<'_>,
		) -> Result<Result<usize, usize>, #crate_path::ProgramError> {
			#validate_compact_header

			match patch.try_update_or_len(data).map_err(|_| #error)? {
				Ok(encoded_len) => {
					<Self as #crate_path::HasDiscriminator>::write_discriminator(data);
					#write_current
					#validate_updated

					Ok(Ok(encoded_len))
				}
				Err(required_len) => Ok(Err(required_len)),
			}
		}

		/// Initialize compact account storage from one complete patch.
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
			#write_current
			#validate_initialized

			Ok(encoded_len)
		}
	}
}

#[cfg(all(test, not(feature = "compact")))]
mod tests {
	use quote::quote;

	#[test]
	fn compact_accounts_require_the_feature() {
		let expanded = super::expand(
			quote!(discriminator = AccountType::State, compact),
			quote! {
				struct State {
					values: pina::Vec<u64, 4>,
				}
			},
		)
		.to_string();

		assert!(
			expanded.contains("compact account support requires enabling the `compact` feature")
		);
	}
}

#[cfg(all(test, feature = "compact", feature = "validation"))]
mod validation_gating_tests {
	use quote::quote;

	#[test]
	fn validation_hooks_and_revalidation_are_emitted_only_when_requested() {
		let fixed_plain = super::expand(
			quote!(discriminator = AccountType::Plain),
			quote! {
				struct Plain {
					amount: u64,
				}
			},
		)
		.to_string();
		assert!(fixed_plain.contains("__account_header_error"));
		assert!(!fixed_plain.contains("fn validate_account_value"));
		assert!(!fixed_plain.contains("PinaValidate > :: validate"));
		assert!(!fixed_plain.contains("__clear_zc"));

		let fixed_validated = super::expand(
			quote!(discriminator = AccountType::Validated),
			quote! {
				struct Validated {
					#[pina(validate(value >= 1))]
					amount: u64,
				}
			},
		)
		.to_string();
		assert!(fixed_validated.contains("fn validate_account_value"));
		assert!(fixed_validated.contains("PinaValidate > :: validate"));
		assert!(!fixed_validated.contains("__clear_zc"));

		let compact_plain = super::expand(
			quote!(discriminator = AccountType::CompactPlain, compact),
			quote! {
				struct CompactPlain {
					amount: u64,
					values: pina::Vec<u64, 4>,
				}
			},
		)
		.to_string();
		assert!(compact_plain.contains("PinaCompactAccount"));
		assert!(!compact_plain.contains("fn validate_account_value"));
		assert!(!compact_plain.contains("PinaValidate > :: validate"));

		let compact_validated = super::expand(
			quote!(discriminator = AccountType::CompactValidated, compact),
			quote! {
				struct CompactValidated {
					#[pina(validate(value >= 1))]
					amount: u64,
					values: pina::Vec<u64, 4>,
				}
			},
		)
		.to_string();
		assert!(compact_validated.contains("PinaCompactAccount"));
		assert!(!compact_validated.contains("fn validate_account_value"));
		assert!(compact_validated.contains("PinaValidate > :: validate"));
	}

	#[cfg(feature = "compact")]
	#[test]
	fn migrated_compact_view_helpers_check_stale_migration_version_before_size_error() {
		let item: syn::ItemStruct = syn::parse_quote! {
			struct CompactMigrated {
				amount: u64,
				values: pina::Vec<u64, 4>,
			}
		};
		let schema =
			pina_abi::data_schema(&item, pina_abi::LayoutKind::Compact).expect("compact schema");
		let identity = pina_abi::ContractIdentity::try_new(pina_abi::ContractKind::Account, 1, 1)
			.expect("identity");
		let crate_path: syn::Path = syn::parse_quote!(::pina);
		let discriminator: syn::Path = syn::parse_quote!(AccountType);
		let header_name = quote::format_ident!("CompactMigratedHeader");
		let error = quote!(#crate_path::ProgramError::InvalidAccountData);
		let ref_name = quote::format_ident!("CompactMigratedRef");
		let patch_name = quote::format_ident!("CompactMigratedPatch");

		// A v0-only contract has no historical versions, so it keeps the fast
		// size-first check with zero overhead.
		let mut v0_manifest =
			pina_abi::MigrationManifest::new("demo".to_owned(), pina_abi::MigrationVersionType::U8);
		v0_manifest.contracts.insert(
			identity.key(),
			pina_abi::ContractHistory {
				identity: identity.clone(),
				rust_name: "CompactMigrated".to_owned(),
				envelope: true,
				versions: vec![pina_abi::SchemaVersion {
					schema: schema.clone(),
					process: None,
					transition: None,
				}],
			},
		);
		let v0_migration = crate::migration::MigrationExpansion::load(
			&item,
			pina_abi::ContractKind::Account,
			pina_abi::LayoutKind::Compact,
			&v0_manifest,
			std::path::Path::new("."),
			"",
		)
		.expect("load v0 migration expansion");
		assert!(!v0_migration.has_historical_versions());
		let compact_schema = crate::schema::validate_compact_schema(
			&item,
			&crate_path,
			&discriminator,
			&header_name,
			v0_migration.version_bytes(),
		)
		.expect("compact schema");
		let v0_generated = super::generate_compact_view_helpers(
			&crate_path,
			&error,
			&ref_name,
			&patch_name,
			&compact_schema,
			false,
			Some(&v0_migration),
		)
		.to_string();
		let v0_len_pos = v0_generated
			.find("validate_storage_len")
			.expect("v0 validate_storage_len");
		let v0_ver_pos = v0_generated
			.find("require_current_migration_version")
			.expect("v0 require_current_migration_version");
		assert!(
			v0_len_pos < v0_ver_pos,
			"v0-only compact helper should keep size check before version check: {v0_generated}"
		);

		// A multi-version contract checks discriminator and migration version
		// once before checking storage length so resized stale accounts return
		// `MigrationRequired`.
		let unique = format!(
			"pina_account_view_helper_test_{}_{}",
			std::process::id(),
			std::time::SystemTime::now()
				.duration_since(std::time::UNIX_EPOCH)
				.map(|d| d.as_nanos())
				.unwrap_or(0)
		);
		let dir = std::env::temp_dir().join(unique);
		let transition_rel = pina_abi::transition_path(&identity, 0, 1);
		let transition_path = dir.join(&transition_rel);
		std::fs::create_dir_all(transition_path.parent().expect("parent")).expect("create dir");
		let transition_src = "pub(crate) fn migrate(_data: &mut [u8]) {}\n";
		std::fs::write(&transition_path, transition_src).expect("write transition");
		let transition_hash = pina_abi::sha256_normalized_source(transition_src.as_bytes());

		let mut v1_manifest =
			pina_abi::MigrationManifest::new("demo".to_owned(), pina_abi::MigrationVersionType::U8);
		v1_manifest.contracts.insert(
			identity.key(),
			pina_abi::ContractHistory {
				identity,
				rust_name: "CompactMigrated".to_owned(),
				envelope: true,
				versions: vec![
					pina_abi::SchemaVersion {
						schema: schema.clone(),
						process: None,
						transition: None,
					},
					pina_abi::SchemaVersion {
						schema,
						process: None,
						transition: Some(pina_abi::Transition {
							mode: pina_abi::TransitionMode::Manual,
							renames: Vec::new(),
							implementation_sha256: Some(transition_hash),
						}),
					},
				],
			},
		);
		let v1_migration = crate::migration::MigrationExpansion::load(
			&item,
			pina_abi::ContractKind::Account,
			pina_abi::LayoutKind::Compact,
			&v1_manifest,
			&dir,
			"",
		)
		.expect("load v1 migration expansion");
		let _ = std::fs::remove_dir_all(&dir);
		assert!(v1_migration.has_historical_versions());

		let generated = super::generate_compact_view_helpers(
			&crate_path,
			&error,
			&ref_name,
			&patch_name,
			&compact_schema,
			false,
			Some(&v1_migration),
		)
		.to_string();
		let ver_pos = generated
			.find("require_current_migration_version")
			.expect("v1 require_current_migration_version");
		let len_pos = generated
			.find("validate_storage_len")
			.expect("v1 validate_storage_len");
		assert!(
			ver_pos < len_pos,
			"expected version check before storage len check for migrated compact account: \
			 {generated}"
		);

		let fixed_generated = crate::support::generate_view_helpers(
			&crate_path,
			&error,
			true,
			false,
			Some(&v1_migration),
		)
		.to_string();
		let fixed_ver_pos = fixed_generated
			.find("require_current_migration_version")
			.expect("fixed require_current_migration_version");
		let fixed_size_pos = fixed_generated
			.find("InvalidAccountSize")
			.expect("fixed InvalidAccountSize");
		assert!(
			fixed_ver_pos < fixed_size_pos,
			"expected version check before InvalidAccountSize for migrated fixed account: \
			 {fixed_generated}"
		);
		assert_eq!(
			fixed_generated
				.matches("require_current_migration_version")
				.count(),
			1,
			"fixed view helper must not duplicate require_current_migration_version: \
			 {fixed_generated}"
		);

		let fixed_v0 = crate::support::generate_view_helpers(
			&crate_path,
			&error,
			true,
			false,
			Some(&v0_migration),
		)
		.to_string();
		assert!(
			!fixed_v0.contains("InvalidAccountSize"),
			"v0-only fixed account must not emit historical InvalidAccountSize split: {fixed_v0}"
		);

		let ix_v1 = crate::support::generate_view_helpers(
			&crate_path,
			&error,
			false,
			false,
			Some(&v1_migration),
		)
		.to_string();
		assert!(
			!ix_v1.contains("InvalidAccountSize"),
			"non-account instruction/event helper must never emit InvalidAccountSize: {ix_v1}"
		);

		assert!(super::emit_require_current_envelope(&crate_path, None).is_none());
		let v0_hook = super::emit_require_current_envelope(&crate_path, Some(&v0_migration))
			.expect("v0 envelope hook")
			.to_string();
		assert!(!v0_hook.contains("HAS_HISTORICAL_MIGRATIONS"));
		assert!(v0_hook.contains("require_current_migration_envelope"));

		let v1_hook = super::emit_require_current_envelope(&crate_path, Some(&v1_migration))
			.expect("v1 envelope hook")
			.to_string();
		assert!(v1_hook.contains("const HAS_HISTORICAL_MIGRATIONS : bool = true"));
		assert!(v1_hook.contains("require_current_migration_envelope"));
	}

	#[test]
	fn non_closable_and_unique_slot_traits_are_emitted() {
		let closable = super::expand(
			quote!(discriminator = AccountType::Vault),
			quote! {
				struct Vault {
					amount: u64,
				}
			},
		)
		.to_string();
		assert!(closable.contains(":: ClosableAccount"));
		assert!(closable.contains("matches_closable_data"));
		assert!(closable.contains("PinaAccount > :: validate_account_data"));
		assert!(!closable.contains(":: NonClosableAccount"));
		assert!(closable.contains("__PINA_ACCOUNT_DISCRIMINATOR_SLOT_AccountType_Vault"));
		assert!(closable.contains("__AccountDiscriminatorKey"));

		let closable_compact = super::expand(
			quote!(discriminator = external::AccountType::VaultCompact, compact),
			quote! {
				struct VaultCompact {
					label: pina::String<8>,
				}
			},
		)
		.to_string();
		assert!(closable_compact.contains(":: ClosableAccount"));
		assert!(closable_compact.contains("PinaCompactAccount > :: validate_account_data"));
		assert!(
			closable_compact
				.contains("__PINA_ACCOUNT_DISCRIMINATOR_SLOT_external__AccountType_VaultCompact")
		);

		let non_closable_fixed = super::expand(
			quote!(discriminator = AccountType::PqKey, non_closable),
			quote! {
				struct PqKey {
					leaf: u64,
				}
			},
		)
		.to_string();
		assert!(non_closable_fixed.contains(":: NonClosableAccount"));
		assert!(!non_closable_fixed.contains(":: ClosableAccount"));

		let non_closable_compact = super::expand(
			quote!(
				discriminator = AccountType::PqCompact,
				compact,
				non_closable
			),
			quote! {
				struct PqCompact {
					label: pina::String<8>,
				}
			},
		)
		.to_string();
		assert!(non_closable_compact.contains(":: NonClosableAccount"));
		assert!(!non_closable_compact.contains(":: ClosableAccount"));

		let unknown_arg = super::expand(
			quote!(discriminator = AccountType::Vault, bogus_flag),
			quote! {
				struct Vault {
					amount: u64,
				}
			},
		)
		.to_string();
		assert!(unknown_arg.contains("non_closable"));

		let left_slot = super::expand(
			quote!(discriminator = left::Kind::Slot),
			quote! {
				struct LeftState {
					value: u64,
				}
			},
		)
		.to_string();
		let right_slot = super::expand(
			quote!(discriminator = right::Kind::Slot),
			quote! {
				struct RightState {
					value: u64,
				}
			},
		)
		.to_string();
		assert!(left_slot.contains("__PINA_ACCOUNT_DISCRIMINATOR_SLOT_left__Kind_Slot"));
		assert!(right_slot.contains("__PINA_ACCOUNT_DISCRIMINATOR_SLOT_right__Kind_Slot"));
	}
}

fn emit_require_current_envelope(
	crate_path: &syn::Path,
	migration: Option<&MigrationExpansion>,
) -> Option<proc_macro2::TokenStream> {
	let migration = migration?;
	let require_current = MigrationExpansion::require_current(crate_path);
	let has_historical = migration.has_historical_versions().then(|| {
		quote!(
			const HAS_HISTORICAL_MIGRATIONS: bool = true;
		)
	});
	Some(quote! {
		#has_historical

		fn require_current_migration_envelope(data: &[u8]) -> #crate_path::ProgramResult {
			#require_current
			Ok(())
		}
	})
}
