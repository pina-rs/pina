//! Expansion for `#[pda]`.

use quote::format_ident;
use quote::quote;
use syn::Fields;
use syn::ItemStruct;
use syn::Type;

use crate::args::PdaArgs;
use crate::args::PdaSeedArg;

/// Split a doc string into individual `#[doc]` attributes.
///
/// A single multi-line `#[doc]` string would expand to a `/** */` block comment.
/// Emitting one attribute per line keeps generated docs in the `///` style used
/// by the rest of the generated API.
fn doc_attributes(text: &str) -> Vec<proc_macro2::TokenStream> {
	text.lines()
		.map(|line| {
			let line = format!(" {line}");
			quote!(#[doc = #line])
		})
		.collect()
}

pub(crate) fn expand(
	args: proc_macro2::TokenStream,
	input: proc_macro2::TokenStream,
) -> proc_macro2::TokenStream {
	// Parse macro arguments
	let args = match syn::parse2::<PdaArgs>(args) {
		Ok(v) => v,
		Err(e) => return e.to_compile_error(),
	};

	// Parse input struct
	let item_struct: ItemStruct = match syn::parse2(input) {
		Ok(v) => v,
		Err(e) => return e.to_compile_error(),
	};

	// Extract configuration
	let struct_name = &item_struct.ident;
	let crate_path = &args.crate_path;
	let seeds_name = format_ident!("{}Seeds", struct_name);
	let seeds_with_bump_name = format_ident!("{}SeedsWithBump", struct_name);
	let has_account_representation = item_struct
		.attrs
		.iter()
		.any(|attr| attr.path().is_ident("account") || attr.path().is_ident("pinapod"));
	let is_compact = item_struct.attrs.iter().any(|attr| {
		if !attr.path().is_ident("account") && !attr.path().is_ident("pinapod") {
			return false;
		}
		attr.parse_args_with(
			syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
		)
		.is_ok_and(|items| items.iter().any(|item| item.path().is_ident("compact")))
	});

	// Validate the struct has named fields
	let named_fields = match &item_struct.fields {
		Fields::Named(named) => &named.named,
		_ => {
			return syn::Error::new_spanned(
				item_struct,
				"`#[pda]` can only be applied to structs with named fields",
			)
			.to_compile_error();
		}
	};

	// Validate the bump field exists and is a `u8`
	if let Some(bump_field) = &args.bump {
		let field = named_fields
			.iter()
			.find(|f| f.ident.as_ref() == Some(bump_field));
		let Some(field) = field else {
			return syn::Error::new_spanned(
				bump_field,
				format!("`bump` field `{bump_field}` was not found on `{struct_name}`"),
			)
			.to_compile_error();
		};

		let is_u8 = matches!(
			&field.ty,
			Type::Path(type_path) if type_path.path.is_ident("u8")
		);
		if !is_u8 {
			return syn::Error::new_spanned(
				&field.ty,
				format!("`bump` field `{bump_field}` must have type `u8`"),
			)
			.to_compile_error();
		}
	}

	// Build the seed struct fields, constructor params, and slice expressions
	let mut seed_fields = Vec::new();
	let mut seed_field_docs = Vec::new();
	let mut find_seed_params = Vec::new();
	let mut constructor_seed_params = Vec::new();
	let mut seed_param_names = Vec::new();
	let mut seed_field_inits = Vec::new();
	let mut seed_slice_exprs = Vec::new();
	let mut seed_slice_exprs_with_bump = Vec::new();
	let mut has_borrowed_seed = false;

	for seed in &args.seeds {
		match seed {
			PdaSeedArg::Constant(value) => {
				let lit = syn::LitByteStr::new(value, proc_macro2::Span::call_site());
				// Constants enter the ordered slice lists at their declared
				// position: the derived address must match the declaration
				// order the IDL publishes, so clients derive the same address.
				seed_slice_exprs.push(quote!(#lit));
				seed_slice_exprs_with_bump.push(quote!(#lit));
			}
			PdaSeedArg::ConstantRef(path) => {
				seed_slice_exprs.push(quote!(#path));
				seed_slice_exprs_with_bump.push(quote!(#path));
			}
			PdaSeedArg::Variable { name, ty } => {
				has_borrowed_seed |= ty.borrows();
				let field_type = ty.field_type(crate_path);
				let param_type = ty.param_type(crate_path);
				let param_type_lt = ty.param_type_lt(crate_path);
				let stored_field = ty.stored_field(name);
				let slice_expr = ty.slice_expr(name);
				let slice_expr_with_bump = ty.slice_expr_inner(name);
				let doc = format!("The `{name}` seed.");

				seed_fields.push(quote!(pub #name: #field_type));
				seed_field_docs.push(quote!(#[doc = #doc]));
				find_seed_params.push(quote!(#name: #param_type));
				constructor_seed_params.push(quote!(#name: #param_type_lt));
				seed_param_names.push(name.clone());
				seed_field_inits.push(stored_field);
				seed_slice_exprs.push(slice_expr);
				seed_slice_exprs_with_bump.push(slice_expr_with_bump);
			}
		}
	}

	let seed_count = args.seeds.len();
	let seed_count_with_bump = seed_count + 1;
	let lifetime_marker =
		(!has_borrowed_seed).then(|| quote!(_marker: ::core::marker::PhantomData<&'a ()>,));
	let lifetime_marker_init =
		(!has_borrowed_seed).then(|| quote!(_marker: ::core::marker::PhantomData,));
	let seeds_doc = format!("The PDA seeds for `{struct_name}`.");
	let seeds_with_bump_doc =
		format!("The PDA seeds for `{struct_name}`, including the bump seed.");

	// Every generated `Address` is qualified with `#crate_path`, so the
	// declaration's own `Address` spelling is otherwise unused. This proof binds
	// it: the bare `Address` resolves to whatever the caller's scope imports, and
	// it must be the crate's `Address` for the proof to type-check. A user type
	// named `Address` in scope therefore fails here, naming the shadowing type,
	// instead of silently changing a generated signature.
	//
	// The seed grammar accepts only the bare ident `Address` (see
	// `parse_seed_type`), so the spelling is known without storing it.
	//
	// Emitted only when a seed is an `Address`: a declaration without one never
	// names the type, so it must not require it in scope.
	let address_identity_proof = has_borrowed_seed.then(|| {
		quote! {
			const _: fn(Address) -> #crate_path::Address = |value| value;
		}
	});

	// The `seeds()` constructor params (with a shared lifetime) and the
	// `try_find_pda`/`find_pda`/`assert_seeds` params.
	//
	// `program_id` is qualified like every other generated `Address`: a bare
	// `Address` would resolve to whatever the user's own scope imports.
	let find_params = {
		let mut params = find_seed_params.clone();
		params.push(quote!(program_id: &#crate_path::Address));
		params
	};

	let load_bump = args.bump.as_ref().map(|bump_field| {
		if is_compact {
			quote! {
				#crate_path::AsCompactAccount::with_compact_account::<Self, _>(
					account,
					program_id,
					|state| Ok(state.#bump_field),
				)?
			}
		} else {
			quote!(#crate_path::AsAccount::as_account::<Self>(account, program_id)?.#bump_field)
		}
	});

	// The `assert_seeds` method (only when a bump field is declared)
	let assert_seeds = args.bump.as_ref().map(|bump_field| {
		// The private binding must not capture a seed argument named `bump`.
		let bump_ident = format_ident!("bump", span = proc_macro2::Span::mixed_site());
		let doc = format!(
			"Assert that `account` is the PDA for the given seeds, using the stored \
			 `{bump_field}` field."
		);
		quote! {
			#[doc = #doc]
			pub fn assert_seeds(
				account: &#crate_path::AccountView,
				#(#find_seed_params,)*
				program_id: &#crate_path::Address,
			) -> ::core::result::Result<(), #crate_path::ProgramError> {
				let #bump_ident = #load_bump;
				let seeds = Self::seeds(#(#seed_param_names,)*).with_bump(#bump_ident);
				<&#crate_path::AccountView as #crate_path::AccountInfoValidation>::assert_seeds_with_bump(
					account,
					&seeds.as_slices(),
					program_id,
				)
				.map(|_| ())
			}
		}
	});

	let assert_stored_bump = args.bump.as_ref().map(|bump_field| {
		let doc = format!(
			"Assert that `account` is the PDA for the given seeds and that `stored_bump` \
			 equals its declared `{bump_field}` field.\n\nParses the account to validate its \
			 owner, type, and stored bump before checking the address. A mismatch returns \
			 `ProgramError::InvalidSeeds`, even if the supplied bump derives the account's \
			 address. Release any mutable account-data borrow before calling this method. \
			 Use [`Self::assert_seeds`] when no supplied bump needs comparison. \
			 This checks the stored bump, not its canonicality; canonical creation or a \
			 checked PDA loader must establish namespace uniqueness."
		);
		quote! {
			#[doc = #doc]
			pub fn assert_stored_bump(
				account: &#crate_path::AccountView,
				stored_bump: u8,
				#(#find_seed_params,)*
				program_id: &#crate_path::Address,
			) -> ::core::result::Result<(), #crate_path::ProgramError> {
				if stored_bump != #load_bump {
					return Err(#crate_path::ProgramError::InvalidSeeds);
				}

				let seeds = Self::seeds(#(#seed_param_names,)*).with_bump(stored_bump);
				<&#crate_path::AccountView as #crate_path::AccountInfoValidation>::assert_seeds_with_bump(
					account,
					&seeds.as_slices(),
					program_id,
				)
				.map(|_| ())
			}
		}
	});
	let load_pda = args.bump.as_ref().and_then(|bump_field| {
		(has_account_representation && !is_compact).then(|| {
			let load_doc = format!(
				"Load and validate `{struct_name}` and its stored-bump PDA address in one \
				 pass.\n\nRe-derives the address from the stored `{bump_field}` with `sha256` and \
				 compares it, without the ed25519 curve check `create_program_address` adds: the program \
				 created the account through `invoke_signed`, which only signs for an off-curve \
				 address. See `pina::is_derived_address`."
			);
			let load_mut_doc = format!(
				"Mutably load and validate `{struct_name}` and its stored-bump PDA address in one \
				 pass.\n\nRe-derives the address from the stored `{bump_field}` with `sha256` and \
				 compares it, without the ed25519 curve check `create_program_address` adds: the program \
				 created the account through `invoke_signed`, which only signs for an off-curve \
				 address. See `pina::is_derived_address`."
			);
			let checked_doc = format!(
				"Load and validate `{struct_name}`, its canonical PDA address, and its stored \
				 `{bump_field}` in one pass.\n\nSearches the seeds for the canonical bump and \
				 rejects both an account at any other address and a stored `{bump_field}` that is \
				 not that canonical bump. This is the fixed-account counterpart of \
				 `with_checked_pda`, and the only fixed-account loader that rejects a shadow \
				 account created at a noncanonical bump. The search costs more compute than the \
				 single derivation `load_pda` performs.\n\nUse this method when an untrusted \
				 caller chooses which account the handler loads, or when the program must be \
				 certain that exactly one address exists for the seeds."
			);
			let checked_mut_doc = format!(
				"Mutably load and validate `{struct_name}`, its canonical PDA address, and its \
				 stored `{bump_field}` in one pass.\n\nSearches the seeds for the canonical bump \
				 and rejects both an account at any other address and a stored `{bump_field}` \
				 that is not that canonical bump. This is the fixed-account counterpart of \
				 `with_checked_pda`, and the only fixed-account loader that rejects a shadow \
				 account created at a noncanonical bump. The search costs more compute than the \
				 single derivation `load_pda_mut` performs.\n\nUse this method when an untrusted \
				 caller chooses which account the handler loads, or when the program must be \
				 certain that exactly one address exists for the seeds."
			);
			quote! {
				#[doc = #load_doc]
				#[inline(always)]
				pub fn load_pda<'account>(
					account: &'account #crate_path::AccountView,
					#(#find_seed_params,)*
					program_id: &#crate_path::Address,
				) -> ::core::result::Result<
					#crate_path::Ref<'account, <Self as #crate_path::PinaPodFixed>::Zc>,
					#crate_path::ProgramError,
				> {
					let account_view = *account;
					let state = #crate_path::__load_account_inlined::<Self>(account, program_id)?;
					if !#crate_path::is_derived_address(
						account_view.address(),
						&Self::seeds(#(#seed_param_names,)*).as_slices(),
						state.#bump_field,
						program_id,
					) {
						return Err(#crate_path::ProgramError::InvalidSeeds);
					}

					Ok(state)
				}

				#[doc = #load_mut_doc]
				#[inline(always)]
				pub fn load_pda_mut<'account>(
					account: &'account mut #crate_path::AccountView,
					#(#find_seed_params,)*
					program_id: &#crate_path::Address,
				) -> ::core::result::Result<
					#crate_path::RefMut<'account, <Self as #crate_path::PinaPodFixed>::Zc>,
					#crate_path::ProgramError,
				> {
					let account_view = *account;
					let state =
						#crate_path::__load_account_mut_inlined::<Self>(account, program_id)?;
					if !#crate_path::is_derived_address(
						account_view.address(),
						&Self::seeds(#(#seed_param_names,)*).as_slices(),
						state.#bump_field,
						program_id,
					) {
						return Err(#crate_path::ProgramError::InvalidSeeds);
					}

					Ok(state)
				}

				#[doc = #checked_doc]
				#[inline(always)]
				pub fn load_checked_pda<'account>(
					account: &'account #crate_path::AccountView,
					#(#find_seed_params,)*
					program_id: &#crate_path::Address,
				) -> ::core::result::Result<
					#crate_path::Ref<'account, <Self as #crate_path::PinaPodFixed>::Zc>,
					#crate_path::ProgramError,
				> {
					let account_view = *account;
					let state = #crate_path::AsAccount::as_account::<Self>(account, program_id)?;
					let seeds = Self::seeds(#(#seed_param_names,)*);
					let Some((expected_address, canonical_bump)) = #crate_path::try_find_program_address(
						&seeds.as_slices(),
						program_id,
					) else {
						return Err(#crate_path::ProgramError::InvalidSeeds);
					};
					if account_view.address() != &expected_address || state.#bump_field != canonical_bump {
						return Err(#crate_path::ProgramError::InvalidSeeds);
					}

					Ok(state)
				}

				#[doc = #checked_mut_doc]
				#[inline(always)]
				pub fn load_checked_pda_mut<'account>(
					account: &'account mut #crate_path::AccountView,
					#(#find_seed_params,)*
					program_id: &#crate_path::Address,
				) -> ::core::result::Result<
					#crate_path::RefMut<'account, <Self as #crate_path::PinaPodFixed>::Zc>,
					#crate_path::ProgramError,
				> {
					let account_view = *account;
					let state = #crate_path::AsAccount::as_account_mut::<Self>(account, program_id)?;
					let seeds = Self::seeds(#(#seed_param_names,)*);
					let Some((expected_address, canonical_bump)) = #crate_path::try_find_program_address(
						&seeds.as_slices(),
						program_id,
					) else {
						return Err(#crate_path::ProgramError::InvalidSeeds);
					};
					if account_view.address() != &expected_address || state.#bump_field != canonical_bump {
						return Err(#crate_path::ProgramError::InvalidSeeds);
					}

					Ok(state)
				}
			}
		})
	});
	// `with_stored_bump_pda` derives one address from the stored bump.
	// `with_checked_pda` keeps the canonical search, and is the only compact
	// loader that rejects a shadow account created at a noncanonical bump.
	let compact_pda_loaders = args.bump.as_ref().and_then(|bump_field| {
		(has_account_representation && is_compact).then(|| {
			let with_doc = format!(
				"Load and validate `{struct_name}`, its stored-bump PDA address, and its compact \
				 representation for the duration of `use_account`.\n\nDerives the address once \
				 from the account's own `{bump_field}` field and rejects a mismatch, so only the \
				 address that field derives is loadable. This is a single `sha256` derivation \
				 without the curve check, not a canonical bump search; see \
				 `pina::is_derived_address`.\n\nCanonicality is the creation builder's proof. \
				 `CreateCompactProgramAccount` and `CreateCompactProgramAccountWithBump` both \
				 reject a noncanonical bump, so a compact PDA this program created stores the \
				 canonical one. That makes this method safe when the address is already \
				 established -- a per-signer namespace whose handlers require that \
				 signer.\n\nPrefer `with_checked_pda` when an untrusted caller chooses which \
				 account the handler loads. This method accepts any address the stored bump \
				 derives, including a shadow account created at a noncanonical bump, so it cannot \
				 on its own prove the namespace is unique."
			);
			let checked_doc = format!(
				"Load and validate `{struct_name}`, its canonical stored bump, and its PDA \
				 address for the duration of `use_account`.\n\nSearches the seeds for the \
				 canonical bump and rejects both an account at any other address and a stored \
				 `{bump_field}` that is not that canonical bump. This is the only compact loader \
				 that rejects a shadow account created at a noncanonical bump. The search costs \
				 more compute than the single derivation `with_stored_bump_pda` \
				 performs.\n\nUse this method when an untrusted caller chooses which account the \
				 handler loads, or when the program must be certain that exactly one address \
				 exists for the seeds."
			);
			let with_doc_attributes = doc_attributes(&with_doc);
			let checked_doc_attributes = doc_attributes(&checked_doc);
			quote! {
				#(#with_doc_attributes)*
				#[inline(always)]
				pub fn with_stored_bump_pda<R>(
					account: &#crate_path::AccountView,
					#(#find_seed_params,)*
					program_id: &#crate_path::Address,
					use_account: impl FnOnce(
						<Self as #crate_path::PinaCompactAccount>::Ref<'_>,
					) -> ::core::result::Result<R, #crate_path::ProgramError>,
				) -> ::core::result::Result<R, #crate_path::ProgramError> {
					let account_view = *account;

					#crate_path::AsCompactAccount::with_compact_account::<Self, _>(
						account,
						program_id,
						|state| {
							if !#crate_path::is_derived_address(
								account_view.address(),
								&Self::seeds(#(#seed_param_names,)*).as_slices(),
								state.#bump_field,
								program_id,
							) {
								return Err(#crate_path::ProgramError::InvalidSeeds);
							}

							use_account(state)
						},
					)
				}

				#(#checked_doc_attributes)*
				#[inline(always)]
				pub fn with_checked_pda<R>(
					account: &#crate_path::AccountView,
					#(#find_seed_params,)*
					program_id: &#crate_path::Address,
					use_account: impl FnOnce(
						<Self as #crate_path::PinaCompactAccount>::Ref<'_>,
					) -> ::core::result::Result<R, #crate_path::ProgramError>,
				) -> ::core::result::Result<R, #crate_path::ProgramError> {
					let account_address = *account.address();

					#crate_path::AsCompactAccount::with_compact_account::<Self, _>(
						account,
						program_id,
						|state| {
							let seeds = Self::seeds(#(#seed_param_names,)*);
							let Some((expected_address, canonical_bump)) = #crate_path::try_find_program_address(
								&seeds.as_slices(),
								program_id,
							) else {
								return Err(#crate_path::ProgramError::InvalidSeeds);
							};

							if account_address != expected_address || state.#bump_field != canonical_bump {
								return Err(#crate_path::ProgramError::InvalidSeeds);
							}

							use_account(state)
						},
					)
				}
			}
		})
	});

	let all_constant_seeds = !args
		.seeds
		.iter()
		.any(|seed| matches!(seed, PdaSeedArg::Variable { .. }));
	let const_pda_helpers = all_constant_seeds.then(|| {
		quote! {
			/// Derive this singleton PDA and canonical bump at compile time.
			///
			/// Prefer this in `const` items so programs with all-constant seeds pay
			/// 0 compute units for PDA derivation at runtime.
			pub const fn try_find_pda_const(
				program_id: &#crate_path::Address,
			) -> ::core::option::Option<(#crate_path::Address, u8)> {
				#crate_path::try_find_program_address_const(&[#(#seed_slice_exprs,)*], program_id)
			}

			/// Derive this singleton PDA and canonical bump at compile time,
			/// panicking during compilation if no valid PDA exists.
			pub const fn find_pda_const(
				program_id: &#crate_path::Address,
			) -> (#crate_path::Address, u8) {
				#crate_path::find_program_address_const(&[#(#seed_slice_exprs,)*], program_id)
			}
		}
	});

	let generated = quote! {
		#[doc = #seeds_doc]
		#[derive(Clone, Copy)]
		pub struct #seeds_name<'a> {
			#(#seed_field_docs)*
			#(#seed_fields,)*
			#lifetime_marker
		}

		#[doc = #seeds_with_bump_doc]
		pub struct #seeds_with_bump_name<'a> {
			inner: #seeds_name<'a>,
			_bump: [u8; 1],
		}

		impl #struct_name {
			/// Build the PDA seeds for this account.
			pub fn seeds<'a>(#(#constructor_seed_params,)*) -> #seeds_name<'a> {
				#seeds_name {
					#(#seed_field_inits,)*
					#lifetime_marker_init
				}
			}

			/// Find the canonical PDA for this account and its bump seed.
			pub fn try_find_pda(#(#find_params,)*) -> ::core::option::Option<(#crate_path::Address, u8)> {
				let seeds = Self::seeds(#(#seed_param_names,)*);
				#crate_path::try_find_program_address(&seeds.as_slices(), program_id)
			}

			/// Find the canonical PDA for this account and its bump seed.
			///
			/// # Panics
			///
			/// Panics if no valid PDA exists for the given seeds.
			pub fn find_pda(#(#find_params,)*) -> (#crate_path::Address, u8) {
				Self::try_find_pda(#(#seed_param_names,)* program_id)
					.unwrap_or_else(|| panic!("could not find program address from seeds"))
			}

			#const_pda_helpers
			#assert_seeds
			#assert_stored_bump
			#load_pda
			#compact_pda_loaders
		}

		impl<'a> #seeds_name<'a> {
			/// The seeds as byte slices, without the bump seed.
			pub fn as_slices(&self) -> [&[u8]; #seed_count] {
				[#(#seed_slice_exprs,)*]
			}

			/// Append the bump seed to the seeds.
			pub fn with_bump(&self, bump: u8) -> #seeds_with_bump_name<'a> {
				#seeds_with_bump_name {
					inner: *self,
					_bump: [bump],
				}
			}
		}

		impl<'a> #seeds_with_bump_name<'a> {
			/// The seeds as byte slices, including the bump seed.
			pub fn as_slices(&self) -> [&[u8]; #seed_count_with_bump] {
				[#(#seed_slice_exprs_with_bump,)* &self._bump]
			}

			/// The seeds as Pinocchio CPI seed values, including the bump seed.
			pub fn as_seed_array(&self) -> [#crate_path::Seed<'_>; #seed_count_with_bump] {
				self.as_slices().map(#crate_path::Seed::from)
			}

			/// The seeds as an owned PDA signer helper.
			pub fn to_signer(&self) -> #crate_path::PdaSigner<'_, #seed_count_with_bump> {
				#crate_path::PdaSigner::from_seed_array(self.as_seed_array())
			}
		}
	};

	// `CreateCompactProgramAccountWithBump` reads the stored bump back out of
	// the committed data so it can reject a patch that stores a different one.
	// Only a compact account has the compact creation builder and the loader
	// pair the check protects.
	let stored_bump_impl = match (args.bump.as_ref(), is_compact) {
		(Some(bump_field), true) => {
			// The encoded header is the discriminator, the migration version,
			// the inline fields in declaration order, then the tail length
			// prefixes. The account macro rejects any inline field after a
			// dynamic one, so every field declared before the bump — an inline
			// `u8` — is inline, and each one's header footprint is exactly its
			// pod type, the same mapping the compact derive stores. The sum
			// therefore folds to the bump field's byte offset at compile time.
			let offset_sum = named_fields
				.iter()
				.take_while(|field| field.ident.as_ref() != Some(bump_field))
				.map(|field| {
					let ty = &field.ty;
					quote! {
						+ ::core::mem::size_of::<<#ty as #crate_path::ZcField>::Pod>()
					}
				});
			Some(quote! {
				impl #crate_path::PinaCompactStoredBump for #struct_name {
					fn stored_bump(
						data: &[u8],
					) -> ::core::result::Result<u8, #crate_path::ProgramError> {
						const OFFSET: usize = 0 #(#offset_sum)*;
						// A single byte load rather than a validation pass:
						// creation compares the byte the patch just wrote, it
						// does not need the layout re-proven.
						data.get(OFFSET)
							.copied()
							.ok_or(#crate_path::ProgramError::InvalidAccountData)
					}
				}
			})
		}
		_ => None,
	};

	quote! {
		#item_struct
		#address_identity_proof
		#generated
		#stored_bump_impl
	}
}

#[cfg(test)]
mod tests {
	use quote::quote;

	use super::expand;

	#[test]
	fn expand_emits_seed_helpers_and_derived_address_checks() {
		let expanded = expand(
			quote!(seeds = [b"counter", owner: Address], bump = bump),
			quote!(
				pub struct CounterState {
					pub owner: Address,
					pub bump: u8,
				}
			),
		)
		.to_string();

		assert!(expanded.contains("CounterStateSeeds"), "{expanded}");
		assert!(expanded.contains("assert_seeds_with_bump"), "{expanded}");
		assert!(expanded.contains("try_find_program_address"), "{expanded}");
	}
}
