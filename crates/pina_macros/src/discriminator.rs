//! Expansion for `#[discriminator]`.

use darling::FromMeta;
use darling::ast::NestedMeta;
use heck::ToShoutySnakeCase;
use quote::format_ident;
use quote::quote;
use syn::Attribute;
use syn::ItemEnum;

use crate::args::DiscriminatorArgs;
use crate::support::add_derives;

pub(crate) fn expand(
	args: proc_macro2::TokenStream,
	input: proc_macro2::TokenStream,
) -> proc_macro2::TokenStream {
	expand_with_resolver(args, input, crate::migration::instruction_envelope_gate)
}

fn expand_with_resolver(
	args: proc_macro2::TokenStream,
	input: proc_macro2::TokenStream,
	resolve_envelope_gate: impl FnOnce(
		&syn::Ident,
	)
		-> syn::Result<Option<crate::migration::InstructionEnvelopeGate>>,
) -> proc_macro2::TokenStream {
	let item_enum: ItemEnum = match syn::parse2(input) {
		Ok(v) => v,
		Err(e) => return e.to_compile_error(),
	};

	// A program whose manifest records enveloped instruction contracts pins
	// its instruction space to the versions the deployed program knows, so a
	// zero-field instruction is version-gated exactly like one with a payload.
	let envelope_gate = match resolve_envelope_gate(&item_enum.ident) {
		Ok(value) => value,
		Err(error) => return error.to_compile_error(),
	};

	expand_with_envelope_gate(args, item_enum, envelope_gate.as_ref())
}

pub(crate) fn expand_with_envelope_gate(
	args: proc_macro2::TokenStream,
	mut item_enum: ItemEnum,
	envelope_gate: Option<&crate::migration::InstructionEnvelopeGate>,
) -> proc_macro2::TokenStream {
	let nested_metas = match NestedMeta::parse_meta_list(args) {
		Ok(value) => value,
		Err(e) => return e.into_compile_error(),
	};

	let args = match DiscriminatorArgs::from_list(&nested_metas) {
		Ok(v) => v,
		Err(error) => {
			let reason = crate::validation::darling_reason(&error);

			return syn::Error::new(
				error.span(),
				format!(
					"could not parse the `#[discriminator(...)]` input: {reason} Supported \
					 arguments are `primitive = u8 | u16 | u32 | u64`, `crate = path`, `final`, \
					 `entrypoint`, `migrations(Account, ...)`, `migrations_max_lamports = EXPR`, \
					 `capacity_test`, `maximum_accounts = EXPR`, `program_id = EXPR`, \
					 `skip_program_id_check`, and `inline \
					 = \"always\" | \"hint\"`"
				),
			)
			.to_compile_error();
		}
	};

	let enum_name = item_enum.ident.clone();

	let DiscriminatorArgs {
		primitive,
		crate_path,
		is_final,
		entrypoint,
		..
	} = &args;

	// Add #[repr(primitive)]
	let repr_attr: Attribute = syn::parse_quote!(#[repr(#primitive)]);
	item_enum.attrs.push(repr_attr);

	// Add #[non_exhaustive] if not final
	if !is_final.is_present() {
		let non_exhaustive_attr: Attribute = syn::parse_quote!(#[non_exhaustive]);
		item_enum.attrs.push(non_exhaustive_attr);
	}

	// The entrypoint is generated before the enum is finalized so its
	// diagnostics point at the enum and its variants.
	let entrypoint_expansion = if entrypoint.is_present() {
		match crate::entrypoint::expand_with_envelope_gate(
			&args,
			&mut item_enum,
			envelope_gate.is_some(),
		) {
			Ok(value) => Some(value),
			Err(error) => return error.to_compile_error(),
		}
	} else {
		// These arguments only shape the entrypoint, so silently ignoring them
		// would let a migration ladder compile without ever generating
		// `process_migrate`, or a capacity test that never runs.
		let dangling = [
			("migrations", args.migrations.is_some()),
			(
				"migrations_max_lamports",
				args.migrations_max_lamports.is_some(),
			),
			("capacity_test", args.capacity_test.is_some()),
			("maximum_accounts", args.maximum_accounts.is_some()),
			("program_id", args.program_id.is_some()),
			(
				"skip_program_id_check",
				args.skip_program_id_check.is_present(),
			),
			("inline", args.inline.is_some()),
		]
		.into_iter()
		.find_map(|(name, present)| present.then_some(name));

		if let Some(name) = dangling {
			return syn::Error::new_spanned(
				&item_enum,
				format!(
					"`{name}` only configures the generated entrypoint, but this discriminator is \
					 not marked `entrypoint`; add the `entrypoint` argument or remove `{name}`"
				),
			)
			.to_compile_error();
		}

		None
	};

	let derives = [
		syn::parse_quote!(::core::clone::Clone),
		syn::parse_quote!(::core::marker::Copy),
		syn::parse_quote!(::core::cmp::PartialEq),
		syn::parse_quote!(::core::cmp::Eq),
	];

	if let Err(error) = add_derives(&mut item_enum.attrs, &derives) {
		return error.to_compile_error();
	}

	let primitive_size = primitive.byte_size().to_string();
	let primitive_width_assertion = quote! {
		const _: () = {
			::core::assert!(
				::core::mem::size_of::<#primitive>()
					<= #crate_path::MAX_DISCRIMINATOR_SPACE,
				concat!(
					"A discriminator with primitive `",
					stringify!(#primitive),
					"` (",
					#primitive_size,
					" bytes) exceeds `MAX_DISCRIMINATOR_SPACE` and cannot be safely used for zero-copy layouts. Supported primitives: `u8`, `u16`, `u32`, `u64`."
				)
			);
		};
	};
	let mut consts = Vec::new();
	let mut match_arms = Vec::new();
	let mut option_match_arms = Vec::new();
	let mut reserved_assertions = Vec::new();
	for variant in &item_enum.variants {
		if let Some((_, discriminant)) = &variant.discriminant {
			let variant_name = &variant.ident;
			let const_ident =
				format_ident!("__{}", variant_name.to_string().to_shouty_snake_case());

			consts.push(quote! {
				const #const_ident: #primitive = #discriminant;
			});

			// The all-ones discriminator belongs to the framework's reserved
			// `Migrate` instruction. Const evaluation catches every spelling
			// of the value, not just the literal.
			reserved_assertions.push(quote! {
				const _: () = {
					::core::assert!(
						#const_ident != !0,
						concat!(
							"discriminator value for `",
							stringify!(#variant_name),
							"` is the all-ones value reserved by Pina for the framework `Migrate` \
							 instruction; choose another value"
						)
					);
				};
			});

			match_arms.push(quote! {
				#const_ident => ::core::result::Result::Ok(Self::#variant_name),
			});
			option_match_arms.push(quote! {
				#const_ident => ::core::option::Option::Some(Self::#variant_name),
			});
		} else {
			return syn::Error::new_spanned(
				variant,
				"Enum variant for discriminator must have an explicit value.",
			)
			.to_compile_error();
		}
	}

	let into_discriminator = if let Some(gate) = envelope_gate {
		gate.implementation(crate_path, &enum_name, primitive)
	} else {
		quote! {
			const _: () = assert!(
				::core::mem::size_of::<#enum_name>() == ::core::mem::size_of::<#primitive>(),
				concat!(
					"The size of the enum `",
					stringify!(#enum_name),
					"` must match the size of its primitive representation `",
					stringify!(#primitive),
					"`."
				),
			);

			impl #crate_path::IntoDiscriminator for #enum_name {
				#[inline(always)]
				fn discriminator_from_bytes(
					bytes: &[u8],
				) -> ::core::result::Result<Self, #crate_path::ProgramError> {
					<#primitive as #crate_path::IntoDiscriminator>::discriminator_from_bytes(bytes)
						.and_then(|primitive| Self::try_from(primitive))
				}

				#[inline(always)]
				fn __parse_for_instruction(
					bytes: &[u8],
				) -> ::core::result::Result<Self, #crate_path::ProgramError> {
					#![allow(non_upper_case_globals)]
					#(#consts)*
					let primitive =
						<#primitive as #crate_path::IntoDiscriminator>::discriminator_from_bytes(bytes)?;
					let parsed = match primitive {
						#(#option_match_arms)*
						#[allow(unreachable_patterns)]
						_ => ::core::option::Option::None,
					};
					match parsed {
						::core::option::Option::Some(discriminator) => {
							::core::result::Result::Ok(discriminator)
						}
						::core::option::Option::None => {
							#crate_path::__log_remap_custom_error(
								#crate_path::PinaProgramError::InvalidDiscriminator as u32,
							);
							::core::result::Result::Err(
								#crate_path::ProgramError::InvalidInstructionData,
							)
						}
					}
				}

				#[inline(always)]
				fn write_discriminator(&self, bytes: &mut [u8]) {
					(*self as #primitive).write_discriminator(bytes);
				}

				#[inline(always)]
				fn try_write_discriminator(
					&self,
					bytes: &mut [u8],
				) -> ::core::result::Result<(), #crate_path::ProgramError> {
					(*self as #primitive).try_write_discriminator(bytes)
				}

				#[inline(always)]
				fn matches_discriminator(&self, bytes: &[u8]) -> bool {
					(*self as #primitive).matches_discriminator(bytes)
				}
			}
		}
	};

	let implementations = quote! {
		#primitive_width_assertion

		impl ::core::convert::From<#enum_name> for #primitive {
			#[inline]
			fn from(enum_value: #enum_name) -> Self {
				enum_value as Self
			}
		}

		impl ::core::convert::TryFrom<#primitive> for #enum_name {
			type Error = #crate_path::ProgramError;

			#[inline]
			fn try_from(number: #primitive) -> ::core::result::Result<Self, #crate_path::ProgramError> {
				#![allow(non_upper_case_globals)]
				#(#consts)*
				#(#reserved_assertions)*
				#[deny(unreachable_patterns)]
				match number {
					#(#match_arms)*
					#[allow(unreachable_patterns)]
					_ => ::core::result::Result::Err(#crate_path::PinaProgramError::InvalidDiscriminator.into()),
				}
			}
		}

		#into_discriminator
	};

	let (uniqueness_marker, entrypoint_impl) = match entrypoint_expansion {
		Some(expansion) => (expansion.uniqueness_marker, expansion.implementation),
		None => (quote! {}, quote! {}),
	};

	quote! {
		#uniqueness_marker
		#item_enum
		#implementations
		#entrypoint_impl
	}
}

#[cfg(test)]
mod tests {
	use proc_macro2::TokenStream;

	fn expand_with(args: TokenStream, item: TokenStream) -> String {
		crate::discriminator::expand(args, item).to_string()
	}

	/// Collapse whitespace so assertions match a token stream's normalized
	/// spacing rather than its pretty-printed form.
	fn squeezed(tokens: &str) -> String {
		tokens.split_whitespace().collect()
	}

	#[test]
	fn unknown_arguments_document_the_program_id_optout() {
		let expanded = expand_with(
			quote::quote!(unknown_option),
			quote::quote!(
				pub enum Instruction {
					Run = 0,
				}
			),
		);
		assert!(expanded.contains("could not parse"));
		assert!(expanded.contains("skip_program_id_check"));
	}

	#[test]
	fn entrypoint_only_arguments_require_the_entrypoint_flag() {
		// Silently ignoring these would let a ladder compile without generating
		// `process_migrate`.
		for (args, name) in [
			(quote::quote!(migrations(State)), "migrations"),
			(
				quote::quote!(migrations_max_lamports = 20_000),
				"migrations_max_lamports",
			),
			(quote::quote!(capacity_test = false), "capacity_test"),
			(quote::quote!(maximum_accounts = 8), "maximum_accounts"),
			(quote::quote!(program_id = ID), "program_id"),
			(
				quote::quote!(skip_program_id_check),
				"skip_program_id_check",
			),
			(quote::quote!(inline = "hint"), "inline"),
		] {
			let expanded = expand_with(
				args,
				quote::quote!(
					pub enum Instruction {
						Run = 0,
					}
				),
			);

			assert!(
				expanded.contains("is not marked `entrypoint`"),
				"`{name}` must require the flag; got: {expanded}"
			);
			assert!(expanded.contains(name), "the message must name `{name}`");
		}
	}

	#[test]
	fn the_entrypoint_flag_permits_its_own_arguments() {
		let expanded = expand_with(
			quote::quote!(entrypoint, capacity_test = false),
			quote::quote!(
				pub enum Instruction {
					Run = 0,
				}
			),
		);

		assert!(!expanded.contains("is not marked `entrypoint`"));
	}

	#[test]
	fn the_uniqueness_marker_lifts_to_the_crate_root() {
		// `macro_export` puts the name in the crate root, so two opt-ins collide
		// even when they live in different modules.
		let expanded = squeezed(&expand_with(
			quote::quote!(entrypoint),
			quote::quote!(
				pub enum Instruction {
					Run = 0,
				}
			),
		));

		assert!(expanded.contains("#[macro_export]"), "marker: {expanded}");
		assert!(expanded.contains("__pina_entrypoint_must_be_unique_per_program"));
	}

	#[test]
	fn expand_reports_non_enum_and_envelope_gate_errors() {
		let non_enum = expand_with(
			quote::quote!(),
			quote::quote!(
				pub struct NotAnEnum;
			),
		);
		assert!(non_enum.contains("compile_error"), "got: {non_enum}");

		let gate_err = super::expand_with_resolver(
			quote::quote!(),
			quote::quote!(
				pub enum Instruction {
					Run = 0,
				}
			),
			|ident| Err(syn::Error::new_spanned(ident, "broken manifest")),
		)
		.to_string();
		assert!(gate_err.contains("broken manifest"), "got: {gate_err}");
	}
}
