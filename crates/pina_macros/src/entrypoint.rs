//! Entrypoint generation for `#[discriminator(entrypoint)]`.
//!
//! Turns the instruction discriminator enum into the program's entrypoint
//! without introducing a free function that could collide with other items:
//! every generated item is an associated item on the annotated enum, so the
//! entrypoint is always named `Enum::process_instruction`.

use darling::FromMeta;
use proc_macro2::Literal;
use quote::quote;
use quote::quote_spanned;
use syn::Expr;
use syn::Ident;
use syn::ItemEnum;
use syn::Path;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;

use crate::args::CapacityTestArg;
use crate::args::DiscriminatorArgs;
use crate::args::DispatchModeArg;
use crate::args::DispatchVariantArgs;
use crate::args::InlineArg;
use crate::args::Primitive;

/// Suffix appended to a variant name to find its accounts struct.
const ACCOUNTS_SUFFIX: &str = "Accounts";

/// Name of the crate-level marker that keeps the entrypoint unique.
///
/// The marker is a `#[macro_export]`-style item in the crate root namespace, so
/// two opt-ins collide even when they live in different modules. A plain
/// module-level `const` would only collide within one module and would let a
/// program declare two entrypoints.
const UNIQUENESS_MARKER: &str = "__pina_entrypoint_must_be_unique_per_program";

/// The most routes whose account walks the dispatch-first router inlines;
/// a program with more calls one shared copy of the walk from every route.
///
/// An inlined walk is faster: a fixed-length route unrolls it, and the shared
/// copy cost the example routes 10 to 40 compute units. Every route carries its
/// own inlined copy, though, 150 to 300 bytes on SBF, where the shared copy
/// costs about as much once. Measured on the example programs, routers with up
/// to two routes stay smaller than `nostd_entrypoint!` with inlined walks,
/// and routers with seven or more only with the shared one. The reserved
/// `Migrate` route follows its program's choice without counting toward it.
const INLINE_ACCOUNT_ROUTES: usize = 2;

/// The most routes whose `ProgramResult -> u64` error conversion the
/// dispatch-first router inlines per arm; larger routers share one cold
/// out-of-line converter across every route while still returning `0` directly
/// on `Ok(())`.
const INLINE_ERROR_ROUTES: usize = 4;

/// The most routes whose `process_instruction` matches the primitive
/// discriminator inline before switching to `parse_instruction`.
///
/// Keeping large routers (`> 8` routes, e.g. `multisig_program`) on
/// `parse_instruction` preserves SBF's 4,096-byte entrypoint stack frame.
const INLINE_PROCESS_ROUTES: usize = 8;

/// Route count above which `dispatch = "auto"` switches from inline match arms
/// to the `.rodata` table-driven dispatcher.
const TABLE_DISPATCH_ROUTES: usize = 20;

/// Maximum number of `#[pina(hot)]` inline fast-path variants permitted in
/// table-dispatch mode.
const MAX_HOT_ROUTES: usize = 4;

/// One resolved variant → accounts-struct route.
struct Route {
	/// The enum variant this route dispatches.
	variant: Ident,
	/// The accounts struct parsed for the variant.
	accounts: Path,
	/// Trailing segment of `accounts`, used in diagnostics and capacity tests.
	accounts_name: Ident,
	/// Concrete discriminant value when the variant uses an integer literal.
	discriminant_value: Option<u64>,
	/// Whether the variant carries `#[pina(hot)]` for an inline fast-path arm
	/// ahead of table-driven dispatch.
	hot: bool,
}

/// Extract a concrete `u64` literal value from a variant discriminant when it
/// is written as a plain (or parenthesized/grouped) integer literal.
fn literal_discriminant_value(expr: &Expr) -> Option<u64> {
	match expr {
		Expr::Lit(syn::ExprLit {
			lit: syn::Lit::Int(lit),
			..
		}) => lit.base10_parse::<u64>().ok(),
		Expr::Paren(paren) => literal_discriminant_value(&paren.expr),
		Expr::Group(group) => literal_discriminant_value(&group.expr),
		_ => None,
	}
}

/// Parse and validate all `#[pina(...)]` attributes on a discriminator enum
/// variant, returning the span of `#[pina(hot)]` if present.
fn parse_variant_pina_attr(variant: &syn::Variant) -> syn::Result<Option<proc_macro2::Span>> {
	let variant_name = &variant.ident;
	let mut hot_span = None;

	for attribute in &variant.attrs {
		if !attribute.path().is_ident("pina") {
			continue;
		}
		let metas =
			attribute.parse_args_with(Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated)?;
		if metas.is_empty() {
			return Err(syn::Error::new_spanned(
				attribute,
				format!(
					"empty `#[pina(...)]` attribute on variant `{variant_name}`; the only \
					 supported option is `hot`"
				),
			));
		}
		for meta in &metas {
			if let syn::Meta::Path(path) = meta
				&& path.is_ident("hot")
			{
				if hot_span.is_some() {
					return Err(syn::Error::new_spanned(
						meta,
						format!("duplicate `#[pina(hot)]` on variant `{variant_name}`"),
					));
				}
				hot_span = Some(attribute.span());
			} else {
				return Err(syn::Error::new_spanned(
					meta,
					format!(
						"unknown `#[pina(...)]` option on variant `{variant_name}`; the only \
						 supported option is `hot`"
					),
				));
			}
		}
	}

	Ok(hot_span)
}

/// Reject entrypoint-only per-variant `#[pina(...)]` attributes on
/// non-entrypoint discriminator enums.
pub(crate) fn reject_non_entrypoint_variant_attrs(item_enum: &ItemEnum) -> syn::Result<()> {
	for variant in &item_enum.variants {
		if let Some(span) = parse_variant_pina_attr(variant)? {
			return Err(syn::Error::new(
				span,
				"`#[pina(hot)]` only configures the generated entrypoint, but this discriminator \
				 is not marked `entrypoint`; add the `entrypoint` argument or remove \
				 `#[pina(hot)]`",
			));
		}
	}

	Ok(())
}

/// Resolve the routed variants, or report the first unusable one.
///
/// Every route is resolved before anything is emitted: a diagnostic naming the
/// offending variant is worth more than a partially expanded program.
fn resolve_routes(item_enum: &ItemEnum) -> syn::Result<Vec<Route>> {
	let mut routes = Vec::with_capacity(item_enum.variants.len());

	for variant in &item_enum.variants {
		let variant_name = variant.ident.clone();
		let discriminant_value = variant
			.discriminant
			.as_ref()
			.and_then(|(_, expr)| literal_discriminant_value(expr));
		let hot = parse_variant_pina_attr(variant)?.is_some();
		let mut declared_accounts = None;

		for attribute in &variant.attrs {
			if !attribute.path().is_ident("dispatch") {
				continue;
			}
			if declared_accounts.is_some() {
				return Err(syn::Error::new_spanned(
					attribute,
					format!("duplicate `#[dispatch(...)]` on variant `{variant_name}`"),
				));
			}

			let metas = attribute
				.parse_args_with(Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated)?;
			let parsed = DispatchVariantArgs::from_list(
				&metas
					.into_iter()
					.map(darling::ast::NestedMeta::Meta)
					.collect::<Vec<_>>(),
			)
			.map_err(|error| {
				let reason = crate::validation::darling_reason(&error);

				syn::Error::new_spanned(
					attribute,
					format!(
						"could not parse `#[dispatch(...)]` on variant `{variant_name}`: {reason} \
						 The only supported argument is `accounts = AccountsStruct`"
					),
				)
			})?;
			declared_accounts = parsed.accounts;
		}

		let (accounts, accounts_name) = if let Some(accounts) = declared_accounts {
			// Darling parses the value as a `syn::Path`, which always carries at
			// least one segment.
			let name = accounts
				.segments
				.last()
				.expect("darling parses `accounts` as a non-empty path")
				.ident
				.clone();

			(accounts, name)
		} else {
			// Carrying the variant's span makes a missing accounts struct report
			// `cannot find type \`FooAccounts\`` at the variant that needs it.
			let name = Ident::new(
				&format!("{variant_name}{ACCOUNTS_SUFFIX}"),
				variant_name.span(),
			);
			let path: Path = syn::parse_quote!(#name);

			(path, name)
		};

		routes.push(Route {
			variant: variant_name,
			accounts,
			accounts_name,
			discriminant_value,
			hot,
		});
	}

	if routes.is_empty() {
		return Err(syn::Error::new_spanned(
			&item_enum.ident,
			"an `entrypoint` discriminator requires at least one instruction variant",
		));
	}

	Ok(routes)
}

/// One dispatch arm: parse the variant's accounts and run its process.
///
/// A variant whose instruction the manifest records with a version envelope
/// is routed through that instruction's `process_versioned`, which normalizes
/// a historical payload first. Literal discriminants match directly at macro
/// expansion time so unrelated routes never instantiate another instruction's
/// `process_versioned`.
fn dispatch_arm(
	crate_path: &Path,
	enum_name: &Ident,
	route: &Route,
	enveloped: &[(u64, Ident)],
) -> proc_macro2::TokenStream {
	let Route {
		variant, accounts, ..
	} = route;
	let invoke = invoke_process(crate_path, enum_name, route, enveloped);

	quote_spanned! {variant.span()=>
		#enum_name::#variant => {
			// Trait-qualified so programs with explicit imports compile
			// without relying on `ProcessAccountInfos` being in scope.
			let __pina_accounts = <#accounts as ::core::convert::TryFrom<(
				& #crate_path::Address,
				&mut [#crate_path::AccountView],
			)>>::try_from((program_id, accounts))?;

			#invoke
		}
	}
}

/// Emit the `process` or `process_versioned` tail for `process_instruction`.
fn invoke_process(
	crate_path: &Path,
	enum_name: &Ident,
	route: &Route,
	enveloped: &[(u64, Ident)],
) -> proc_macro2::TokenStream {
	let Route {
		variant,
		accounts,
		discriminant_value,
		..
	} = route;

	if let Some(disc_val) = discriminant_value {
		if let Some((_, instruction)) = enveloped.iter().find(|(value, _)| *value == *disc_val) {
			return quote_spanned! {variant.span()=>
				#instruction::process_versioned(__pina_accounts, data)
			};
		}
		return quote_spanned! {variant.span()=>
			<#accounts as #crate_path::ProcessAccountInfos>::process(__pina_accounts, data)
		};
	}

	let checks = enveloped.iter().map(|(value, instruction)| {
		let value = Literal::u64_unsuffixed(*value);
		quote_spanned! {variant.span()=>
			if #enum_name::#variant as u64 == #value {
				return #instruction::process_versioned(__pina_accounts, data);
			}
		}
	});
	quote_spanned! {variant.span()=>
		#(#checks)*
		<#accounts as #crate_path::ProcessAccountInfos>::process(__pina_accounts, data)
	}
}

/// Emit the `process` or `process_versioned` tail for `__dispatch` (returning
/// `u64`).
fn invoke_dispatch_process(
	crate_path: &Path,
	enum_name: &Ident,
	route: &Route,
	enveloped: &[(u64, Ident)],
) -> proc_macro2::TokenStream {
	let Route {
		variant,
		accounts,
		discriminant_value,
		..
	} = route;

	if let Some(disc_val) = discriminant_value {
		if let Some((_, instruction)) = enveloped.iter().find(|(value, _)| *value == *disc_val) {
			return quote_spanned! {variant.span()=>
				#crate_path::__result_to_u64::<SHARED_ERROR>(
					#instruction::process_versioned(__pina_accounts, data),
				)
			};
		}
		return quote_spanned! {variant.span()=>
			#crate_path::__result_to_u64::<SHARED_ERROR>(
				<#accounts as #crate_path::ProcessAccountInfos>::process(__pina_accounts, data),
			)
		};
	}

	let checks = enveloped.iter().map(|(value, instruction)| {
		let value = Literal::u64_unsuffixed(*value);
		quote_spanned! {variant.span()=>
			if #enum_name::#variant as u64 == #value {
				return #crate_path::__result_to_u64::<SHARED_ERROR>(
					#instruction::process_versioned(__pina_accounts, data),
				);
			}
		}
	});
	quote_spanned! {variant.span()=>
		#(#checks)*
		#crate_path::__result_to_u64::<SHARED_ERROR>(
			<#accounts as #crate_path::ProcessAccountInfos>::process(__pina_accounts, data),
		)
	}
}

/// Everything the entrypoint expansion emits besides the enum itself.
#[derive(Debug)]
pub(crate) struct EntrypointExpansion {
	/// A crate-root marker keeping the entrypoint unique per program.
	pub(crate) uniqueness_marker: proc_macro2::TokenStream,
	/// The associated items placed inside `impl Enum { ... }`.
	pub(crate) implementation: proc_macro2::TokenStream,
}

/// Build the entrypoint for an `#[discriminator(entrypoint)]` enum.
#[cfg(test)]
pub(crate) fn expand(
	args: &DiscriminatorArgs,
	item_enum: &mut ItemEnum,
) -> syn::Result<EntrypointExpansion> {
	let has_envelope_gate =
		crate::migration::instruction_envelope_gate(&item_enum.ident)?.is_some();
	expand_with_envelope_gate(args, item_enum, has_envelope_gate)
}

/// Build the entrypoint for an `#[discriminator(entrypoint)]` enum with a
/// precomputed `has_envelope_gate` flag from `discriminator::expand`.
pub(crate) fn expand_with_envelope_gate(
	args: &DiscriminatorArgs,
	item_enum: &mut ItemEnum,
	has_envelope_gate: bool,
) -> syn::Result<EntrypointExpansion> {
	let enum_name = item_enum.ident.clone();
	let (migration_ladder, all_v0_migrations) = resolve_migration_ladder(args, &enum_name)?;
	let enveloped = crate::migration::manifest_enveloped_instructions(&enum_name)?;
	expand_with_resolved_migrations(
		args,
		item_enum,
		has_envelope_gate,
		&migration_ladder,
		all_v0_migrations,
		&enveloped,
	)
}

fn expand_with_resolved_migrations(
	args: &DiscriminatorArgs,
	item_enum: &mut ItemEnum,
	has_envelope_gate: bool,
	migration_ladder: &[proc_macro2::TokenStream],
	all_v0_migrations: bool,
	enveloped: &[(u64, Ident)],
) -> syn::Result<EntrypointExpansion> {
	let crate_path = &args.crate_path;
	let enum_name = item_enum.ident.clone();
	let program_id = args
		.program_id
		.clone()
		.unwrap_or_else(|| syn::parse_quote!(ID));
	// Keep the parser's discriminator length checks and error mapping. Passing
	// the same address makes only its program-ID comparison unconditional.
	let checked_program_id = if args.skip_program_id_check.is_present() {
		quote!(program_id)
	} else {
		quote!(& #program_id)
	};

	let routes = resolve_routes(item_enum)?;
	let shared_walk = routes.len() > INLINE_ACCOUNT_ROUTES;
	let shared_error = routes.len() > INLINE_ERROR_ROUTES;
	let error_to_u64 = quote!(#crate_path::__error_to_u64);

	// The per-variant attributes belong to this macro's grammar, not to the
	// enum's own API, so they must not survive into the emitted enum.
	for variant in &mut item_enum.variants {
		variant.attrs.retain(|attribute| {
			!attribute.path().is_ident("dispatch") && !attribute.path().is_ident("pina")
		});
	}

	let use_table_dispatch = match args.dispatch.unwrap_or(DispatchModeArg::Auto) {
		DispatchModeArg::Auto => routes.len() > TABLE_DISPATCH_ROUTES,
		DispatchModeArg::Inline => false,
		DispatchModeArg::Table => true,
	};
	if use_table_dispatch {
		let hot_routes: Vec<&Route> = routes.iter().filter(|route| route.hot).collect();
		if hot_routes.len() > MAX_HOT_ROUTES {
			let fifth = hot_routes[MAX_HOT_ROUTES];
			return Err(syn::Error::new_spanned(
				&fifth.variant,
				format!(
					"at most {MAX_HOT_ROUTES} variants may be marked `#[pina(hot)]` in table \
					 dispatch mode (found {}); remove `#[pina(hot)]` from cold routes or set \
					 `dispatch = \"inline\"`",
					hot_routes.len()
				),
			));
		}
	}

	let primitive = &args.primitive;

	let primitive_disc_consts = routes
		.iter()
		.enumerate()
		.map(|(index, route)| {
			let const_ident = quote::format_ident!("__PINA_DISC_{index}");
			let variant = &route.variant;
			quote_spanned! {variant.span()=>
				const #const_ident: #primitive = #enum_name::#variant as #primitive;
			}
		})
		.collect::<Vec<_>>();

	let use_parse_instruction = if use_table_dispatch {
		has_envelope_gate
	} else {
		has_envelope_gate || routes.len() > INLINE_PROCESS_ROUTES
	};

	// The generated arms and bounds both name the accounts type. Building those
	// tokens with the variant's span keeps a missing accounts struct pointing at
	// the variant the caller wrote, instead of at the attribute.
	let dispatch_arms = routes.iter().enumerate().map(|(index, route)| {
		let arm = dispatch_arm(crate_path, &enum_name, route, enveloped);
		if use_parse_instruction {
			arm
		} else {
			let const_ident = quote::format_ident!("__PINA_DISC_{index}");
			let Route {
				variant, accounts, ..
			} = route;
			let invoke = invoke_process(crate_path, &enum_name, route, enveloped);
			quote_spanned! {variant.span()=>
				#const_ident => {
					let __pina_accounts = <#accounts as ::core::convert::TryFrom<(
						& #crate_path::Address,
						&mut [#crate_path::AccountView],
					)>>::try_from((program_id, accounts))?;

					#invoke
				}
			}
		}
	});

	let dispatch_route_body = |route: &Route, direct: bool| {
		let Route {
			variant, accounts, ..
		} = route;
		let invoke = invoke_dispatch_process(crate_path, &enum_name, route, enveloped);
		let prechecked_gate = if direct {
			quote!(MODE == #crate_path::ROUTE_EXACT)
		} else {
			quote!(SHARED_WALK && MODE == #crate_path::ROUTE_EXACT)
		};
		let parse_accounts_block = if direct {
			quote! {
				const NEEDS_DUP_CHECK: bool =
					<#accounts as #crate_path::TryFromAccountInfos>::__USES_DERIVED_ROUTE
						&& {
							const fn __pina_needs_dup_check<'a, T>() -> bool
							where
								T: #crate_path::ParseAccounts<'a>,
							{
								let layout = <T as #crate_path::ParseAccounts<'a>>::ALIAS_LAYOUT;
								!layout.static_layout || layout.needs_alias_check()
							}
							__pina_needs_dup_check::<'static, #accounts>()
						};

				let mut __pina_single =
					::core::mem::MaybeUninit::<#crate_path::AccountView>::uninit();
				let __pina_accounts = if const { USE_PRECHECKED } {
					let route = match input.parse_exact_route_with_mut::<
						SLOTS,
						SHARED_WALK,
						MUT_MASK,
					>(&mut __pina_single)
					{
						::core::result::Result::Ok(route) => route,
						::core::result::Result::Err(status) => return status,
					};
					match <#accounts as #crate_path::TryFromAccountInfos>::__try_from_prechecked_route(
						program_id,
						route,
					) {
						::core::result::Result::Ok(accounts) => accounts,
						::core::result::Result::Err(err) => return #error_to_u64(err),
					}
				} else {
					let route = match input
						.parse_route::<SLOTS, MODE, NEEDS_DUP_CHECK, SHARED_WALK>()
					{
						::core::result::Result::Ok(route) => route,
						::core::result::Result::Err(err) => return #error_to_u64(err),
					};
					let parsed = if const {
						<#accounts as #crate_path::TryFromAccountInfos>::__USES_DERIVED_ROUTE
					} {
						<#accounts as #crate_path::TryFromAccountInfos>::try_from_route(
							program_id,
							route,
						)
					} else {
						<#accounts as ::core::convert::TryFrom<(
							&#crate_path::Address,
							&mut [#crate_path::AccountView],
						)>>::try_from((program_id, route.into_accounts()))
					};
					match parsed {
						::core::result::Result::Ok(accounts) => accounts,
						::core::result::Result::Err(err) => return #error_to_u64(err),
					}
				};
			}
		} else {
			quote! {
				let mut slots = [const {
					::core::mem::MaybeUninit::<#crate_path::AccountView>::uninit()
				}; SLOTS];
				let __pina_accounts = if const { USE_PRECHECKED } {
					let route = match input
						.parse_exact_route_with_mut::<SLOTS, SHARED_WALK, MUT_MASK>(&mut slots)
					{
						::core::result::Result::Ok(route) => route,
						::core::result::Result::Err(status) => return status,
					};
					match <#accounts as #crate_path::TryFromAccountInfos>::__try_from_prechecked_route(
						program_id,
						route,
					) {
						::core::result::Result::Ok(accounts) => accounts,
						::core::result::Result::Err(err) => return #error_to_u64(err),
					}
				} else {
					let route = match input.parse_route::<SLOTS, MODE, SHARED_WALK>(&mut slots) {
						::core::result::Result::Ok(route) => route,
						::core::result::Result::Err(err) => return #error_to_u64(err),
					};
					let parsed = if const {
						<#accounts as #crate_path::TryFromAccountInfos>::__USES_DERIVED_ROUTE
					} {
						<#accounts as #crate_path::TryFromAccountInfos>::try_from_route(
							program_id,
							route,
						)
					} else {
						<#accounts as ::core::convert::TryFrom<(
							&#crate_path::Address,
							&mut [#crate_path::AccountView],
						)>>::try_from((program_id, route.into_accounts()))
					};
					match parsed {
						::core::result::Result::Ok(accounts) => accounts,
						::core::result::Result::Err(err) => return #error_to_u64(err),
					}
				};
			}
		};

		quote_spanned! {variant.span()=>
			const LIMIT: usize = {
				const fn __pina_account_limit<'a, T>() -> usize
				where
					T: #crate_path::ParseAccounts<'a>,
				{
					<T as #crate_path::ParseAccounts<'a>>::ACCOUNT_LIMIT
				}
				__pina_account_limit::<'static, #accounts>()
			};
			const MINIMUM: usize = {
				const fn __pina_account_minimum<'a, T>() -> usize
				where
					T: #crate_path::ParseAccounts<'a>,
				{
					<T as #crate_path::ParseAccounts<'a>>::ACCOUNT_MINIMUM
				}
				__pina_account_minimum::<'static, #accounts>()
			};
			const SLOTS: usize = if LIMIT <= #crate_path::pinocchio::MAX_TX_ACCOUNTS {
				LIMIT
			} else {
				#enum_name::ENTRYPOINT_ACCOUNT_CAPACITY
			};
			const MODE: u8 = if LIMIT > #crate_path::pinocchio::MAX_TX_ACCOUNTS {
				#crate_path::ROUTE_UNBOUNDED
			} else if MINIMUM == LIMIT {
				#crate_path::ROUTE_EXACT
			} else {
				#crate_path::ROUTE_BOUNDED
			};

			const USE_PRECHECKED: bool = #prechecked_gate
				&& SLOTS <= 64
				&& <#accounts as #crate_path::TryFromAccountInfos>::__USES_DERIVED_ROUTE
				&& {
					const fn __pina_simple_mut_64<'a, T>() -> bool
					where
						T: #crate_path::ParseAccounts<'a>,
					{
						let layout = <T as #crate_path::ParseAccounts<'a>>::ALIAS_LAYOUT;
						layout.static_layout && layout.is_simple_mut_64()
					}
					__pina_simple_mut_64::<'static, #accounts>()
				};
			const MUT_MASK: u64 = if USE_PRECHECKED {
				const fn __pina_mut_mask<'a, T>() -> u64
				where
					T: #crate_path::ParseAccounts<'a>,
				{
					<T as #crate_path::ParseAccounts<'a>>::ALIAS_LAYOUT.mut_mask[0]
				}
				__pina_mut_mask::<'static, #accounts>()
			} else {
				0
			};

			#parse_accounts_block

			#invoke
		}
	};

	let build_dispatch_arms = |direct: bool| {
		routes
			.iter()
			.enumerate()
			.map(|(index, route)| {
				let variant = &route.variant;
				let body = dispatch_route_body(route, direct);
				let pattern = if has_envelope_gate {
					quote!(#enum_name::#variant)
				} else {
					let const_ident = quote::format_ident!("__PINA_DISC_{index}");
					quote!(#const_ident)
				};

				quote_spanned! {variant.span()=>
					#pattern => {
						#body
					}
				}
			})
			.collect::<Vec<_>>()
	};

	// The dispatch-first arms parse each route's accounts straight from the
	// loader's input: at most the struct's `ACCOUNT_LIMIT`, or every account up to
	// the entrypoint capacity for a parser with no limit. `SLOTS` keeps the
	// unused branch's array type valid when the limit is unbounded.
	let dispatch_first_arms = build_dispatch_arms(false);
	let dispatch_direct_arms = build_dispatch_arms(true);

	let route_bound = |route: &Route| {
		let accounts = &route.accounts;

		quote_spanned! {accounts.span()=>
			{
				const fn __pina_account_bound<'a, T>() -> usize
				where
					T: #crate_path::ParseAccounts<'a>,
				{
					<T as #crate_path::ParseAccounts<'a>>::ACCOUNT_BOUND
				}
				__pina_account_bound::<'static, #accounts>()
			}
		}
	};
	let bound_values = routes.iter().map(route_bound).collect::<Vec<_>>();
	let bound_count = Literal::usize_unsuffixed(bound_values.len());

	// The entrypoint array must hold every account a route could accept, which
	// is the parser's limit, not its declared bound: a `remaining` slice counts
	// one declared slot but consumes every account left.
	let route_limit = |route: &Route| {
		let accounts = &route.accounts;

		quote_spanned! {accounts.span()=>
			{
				const fn __pina_account_limit<'a, T>() -> usize
				where
					T: #crate_path::ParseAccounts<'a>,
				{
					<T as #crate_path::ParseAccounts<'a>>::ACCOUNT_LIMIT
				}
				__pina_account_limit::<'static, #accounts>()
			}
		}
	};
	let limit_values = routes.iter().map(route_limit).collect::<Vec<_>>();

	let maximum_accounts = if let Some(expression) = &args.maximum_accounts {
		quote!(#expression)
	} else {
		quote!(#crate_path::pinocchio::MAX_TX_ACCOUNTS)
	};

	// The hand-written dispatchers this replaces are all inlined, but the two
	// spellings are not equivalent at the codegen level: a program measured with
	// `#[inline]` grew by 240 bytes once the generated dispatcher was inlined
	// unconditionally. Callers keep the spelling their program was measured with.
	let inline_attribute: syn::Attribute = match args.inline.unwrap_or(InlineArg::Always) {
		InlineArg::Always => syn::parse_quote!(#[inline(always)]),
		InlineArg::Hint => syn::parse_quote!(#[inline]),
	};

	let capacity_test = args
		.capacity_test
		.unwrap_or(CapacityTestArg::Enabled)
		.is_enabled()
		.then(|| {
			let assertions = routes.iter().map(|route| {
				let name = route.accounts_name.to_string();
				let bound = route_bound(route);
				let limit = route_limit(route);

				quote! {
					const _: () = assert!(
						#bound <= #enum_name::MAX_INSTRUCTION_ACCOUNTS
							|| #bound == ::core::primitive::usize::MAX,
						concat!(
							"MAX_INSTRUCTION_ACCOUNTS must cover `",
							#name,
							"`; the constant is derived from every declared instruction's \
							 ACCOUNT_BOUND, so a smaller value means a route was missed",
						),
					);
					const _: () = assert!(
						#limit < #enum_name::ENTRYPOINT_ACCOUNT_CAPACITY
							|| #enum_name::ENTRYPOINT_ACCOUNT_CAPACITY
								== #crate_path::pinocchio::MAX_TX_ACCOUNTS,
						concat!(
							"ENTRYPOINT_ACCOUNT_CAPACITY must leave a spare slot past every account `",
							#name,
							"` can accept, or `finish_exact` cannot see an extra trailing account",
						),
					);
				}
			});

			quote! {
				#[cfg(test)]
				const _: () = {
					// The entrypoint's account array is what the cap protects, so the
					// assertions below compare declared slots against the same
					// element type the runtime writes into it.
					const ELEMENT: usize = ::core::mem::size_of::<#crate_path::AccountView>();
					const _: () = assert!(ELEMENT > 0, "AccountView must occupy stack");
					const _: () = assert!(
						#enum_name::MAX_INSTRUCTION_ACCOUNTS
							<= #crate_path::pinocchio::MAX_TX_ACCOUNTS,
						"MAX_INSTRUCTION_ACCOUNTS must not exceed the entrypoint's account array",
					);
					const _: () = assert!(
						#enum_name::ENTRYPOINT_ACCOUNT_CAPACITY
							<= #crate_path::pinocchio::MAX_TX_ACCOUNTS,
						"ENTRYPOINT_ACCOUNT_CAPACITY must not exceed the transaction's account limit",
					);

					#(#assertions)*
				};
			}
		});

	let migration_route = migrate_route_for_args(
		args,
		migration_ladder,
		all_v0_migrations,
		use_parse_instruction,
		has_envelope_gate,
	);
	let migrate_helper = migration_route.as_ref().map(|route| &route.helper);
	let migrate_prelude = migration_route.as_ref().map(|route| &route.prelude);
	let migrate_dispatch_prelude = migration_route
		.as_ref()
		.map(|route| &route.dispatch_prelude);
	let migrate_dispatch_direct_prelude = migration_route
		.as_ref()
		.map(|route| &route.dispatch_direct_prelude);
	let has_migrate_route = migration_route.is_some();
	let capacity_values = capacity_values(&limit_values, has_migrate_route, &args.crate_path);
	let capacity_count = Literal::usize_unsuffixed(capacity_values.len());

	// `macro_export` lifts the name into the crate root regardless of the module
	// the enum lives in, so a second opt-in anywhere in the crate collides on it.
	let entrypoint_docs = format!(
		"Dispatches one instruction to its accounts struct.\n\nPass this to `nostd_entrypoint!` \
		 as `nostd_entrypoint!({enum_name}::process_instruction, \
		 {enum_name}::ENTRYPOINT_ACCOUNT_CAPACITY)`. Program-specific behavior beyond routing \
		 belongs in each accounts struct's `ProcessAccountInfos::process`."
	);

	let uniqueness_marker = {
		let marker = Ident::new(UNIQUENESS_MARKER, enum_name.span());
		let manifest_dep = crate::migration::manifest_dependency_tokens_for(
			crate::migration::discover_program_dir(),
		);

		quote! {
			#manifest_dep

			#[doc(hidden)]
			#[macro_export]
			macro_rules! #marker {
				() => {};
			}
		}
	};

	let program_id_check = if args.skip_program_id_check.is_present() {
		quote! {}
	} else {
		quote! {
			if #crate_path::pinocchio::hint::unlikely(program_id.ne(&#program_id)) {
				return ::core::result::Result::Err(#crate_path::ProgramError::IncorrectProgramId);
			}
		}
	};
	let program_id_check_dispatch = if args.skip_program_id_check.is_present() {
		quote! {}
	} else {
		quote! {
			if #crate_path::pinocchio::hint::unlikely(program_id.ne(&#program_id)) {
				return #crate_path::__error_to_u64(#crate_path::ProgramError::IncorrectProgramId);
			}
		}
	};

	let (
		process_body,
		dispatch_body,
		dispatch_direct_body,
		table_lookup_helper,
		emit_shared_consts,
	) = if use_table_dispatch {
		let cold_routes: Vec<&Route> = routes.iter().filter(|route| !route.hot).collect();
		let hot_indices: Vec<usize> = routes
			.iter()
			.enumerate()
			.filter_map(|(index, route)| route.hot.then_some(index))
			.collect();
		let has_cold_routes = !cold_routes.is_empty();
		let table_lookup_helper =
			build_table_lookup_helper(crate_path, &enum_name, *primitive, &cold_routes, enveloped);

		let hot_disc_consts: Vec<proc_macro2::TokenStream> = hot_indices
			.iter()
			.map(|&index| primitive_disc_consts[index].clone())
			.collect();
		let hot_process_arms: Vec<proc_macro2::TokenStream> = hot_indices
			.iter()
			.map(|&index| {
				let route = &routes[index];
				if has_envelope_gate {
					dispatch_arm(crate_path, &enum_name, route, enveloped)
				} else {
					let const_ident = quote::format_ident!("__PINA_DISC_{index}");
					let Route {
						variant, accounts, ..
					} = route;
					let invoke = invoke_process(crate_path, &enum_name, route, enveloped);
					quote_spanned! {variant.span()=>
						#const_ident => {
							let __pina_accounts = <#accounts as ::core::convert::TryFrom<(
								& #crate_path::Address,
								&mut [#crate_path::AccountView],
							)>>::try_from((program_id, accounts))?;

							#invoke
						}
					}
				}
			})
			.collect();
		let hot_legacy_arms: Vec<proc_macro2::TokenStream> = hot_indices
			.iter()
			.map(|&index| dispatch_first_arms[index].clone())
			.collect();
		let hot_direct_arms: Vec<proc_macro2::TokenStream> = hot_indices
			.iter()
			.map(|&index| dispatch_direct_arms[index].clone())
			.collect();

		let table_process_body = build_table_process_body(
			crate_path,
			&enum_name,
			*primitive,
			&checked_program_id,
			&program_id_check,
			has_envelope_gate,
			has_cold_routes,
			&hot_disc_consts,
			&hot_process_arms,
			migrate_prelude,
		);
		let table_legacy_body = build_table_dispatch_body(
			crate_path,
			&enum_name,
			*primitive,
			&checked_program_id,
			&program_id_check_dispatch,
			has_envelope_gate,
			has_cold_routes,
			&hot_disc_consts,
			&hot_legacy_arms,
			migrate_dispatch_prelude,
			&quote! {
				#crate_path::__dispatch_legacy_table::<
					{ Self::ENTRYPOINT_ACCOUNT_CAPACITY },
					{ Self::__PINA_TABLE_HAS_COMPACT },
					{ Self::__PINA_TABLE_HAS_SIGNER },
				>(
					input,
					program_id,
					data,
					__pina_desc,
				)
			},
		);
		let table_direct_body = build_table_dispatch_body(
			crate_path,
			&enum_name,
			*primitive,
			&checked_program_id,
			&program_id_check_dispatch,
			has_envelope_gate,
			has_cold_routes,
			&hot_disc_consts,
			&hot_direct_arms,
			migrate_dispatch_direct_prelude,
			&quote! {
				#crate_path::__dispatch_direct_table::<
					{ Self::__PINA_TABLE_HAS_COMPACT },
					{ Self::__PINA_TABLE_HAS_SIGNER },
				>(
					input.into_migrate_input(),
					__pina_desc,
				)
			},
		);

		let emit_shared_consts = !hot_indices.is_empty() || has_migrate_route;
		(
			table_process_body,
			table_legacy_body,
			table_direct_body,
			table_lookup_helper,
			emit_shared_consts,
		)
	} else {
		let process_body = if use_parse_instruction {
			if let Some(migrate_fallback) = migrate_prelude {
				quote! {
					#program_id_check
					let instruction: #enum_name = match <#enum_name as #crate_path::IntoDiscriminator>::discriminator_from_bytes(data) {
						::core::result::Result::Ok(instruction) => instruction,
						::core::result::Result::Err(err) => {
							return #migrate_fallback;
						}
					};

					match instruction {
						#(#dispatch_arms),*
					}
				}
			} else {
				quote! {
					let instruction: #enum_name =
						#crate_path::parse_instruction(program_id, #checked_program_id, data)?;

					match instruction {
						#(#dispatch_arms),*
					}
				}
			}
		} else {
			let fallback_arm = match migrate_prelude {
				Some(migrate_fallback) => quote!(#migrate_fallback),
				None => {
					quote! {
						#crate_path::__log_remap_custom_error(
							#crate_path::PinaProgramError::InvalidDiscriminator as u32,
						);
						::core::result::Result::Err(#crate_path::ProgramError::InvalidInstructionData)
					}
				}
			};
			quote! {
				#program_id_check
				let __pina_disc =
					<#primitive as #crate_path::IntoDiscriminator>::discriminator_from_bytes(data)?;
				#(#primitive_disc_consts)*
				match __pina_disc {
					#(#dispatch_arms),*
					_ => {
						#fallback_arm
					}
				}
			}
		};
		let build_dispatch_body =
			|arms: &[proc_macro2::TokenStream],
			 resolve_before_match: bool,
			 migrate_fallback: Option<&proc_macro2::TokenStream>| {
				let resolve_input =
					resolve_before_match.then(|| quote!(let input = input.resolve();));
				if has_envelope_gate {
					if let Some(migrate_fallback) = migrate_fallback {
						quote! {
							#program_id_check_dispatch
							let instruction: #enum_name = match <#enum_name as #crate_path::IntoDiscriminator>::discriminator_from_bytes(data) {
								::core::result::Result::Ok(instruction) => instruction,
								::core::result::Result::Err(err) => {
									return #migrate_fallback;
								}
							};
							#resolve_input
							match instruction {
								#(#arms),*
							}
						}
					} else {
						quote! {
							let instruction: #enum_name = match #crate_path::parse_instruction(
								program_id,
								#checked_program_id,
								data,
							) {
								::core::result::Result::Ok(instruction) => instruction,
								::core::result::Result::Err(err) => return #error_to_u64(err),
							};
							#resolve_input
							match instruction {
								#(#arms),*
							}
						}
					}
				} else {
					let fallback_arm = match migrate_fallback {
						Some(migrate_fallback) => quote!(#migrate_fallback),
						None => {
							quote! {
								#crate_path::__log_remap_custom_error(
									#crate_path::PinaProgramError::InvalidDiscriminator as u32,
								);
								#crate_path::__error_to_u64(#crate_path::ProgramError::InvalidInstructionData)
							}
						}
					};
					quote! {
						#program_id_check_dispatch
						let __pina_disc = match <#primitive as #crate_path::IntoDiscriminator>::discriminator_from_bytes(data) {
							::core::result::Result::Ok(disc) => disc,
							::core::result::Result::Err(err) => return #error_to_u64(err),
						};
						#resolve_input
						#(#primitive_disc_consts)*
						match __pina_disc {
							#(#arms),*
							_ => {
								#fallback_arm
							}
						}
					}
				}
			};
		let dispatch_body =
			build_dispatch_body(&dispatch_first_arms, false, migrate_dispatch_prelude);
		let dispatch_direct_body = build_dispatch_body(
			&dispatch_direct_arms,
			shared_walk,
			migrate_dispatch_direct_prelude,
		);
		(
			process_body,
			dispatch_body,
			dispatch_direct_body,
			quote! {},
			true,
		)
	};

	let shared_consts = emit_shared_consts.then(|| {
		quote! {
			const SHARED_WALK: bool = #shared_walk;
			const SHARED_ERROR: bool = #shared_error;
		}
	});

	let allow_large_stack = crate::support::host_allow_large_stack_frames();
	let implementation = quote! {
		#allow_large_stack
		impl #enum_name {
			/// Upper bound on the accounts this program reads in one instruction.
			///
			/// Derived from every instruction's declared `ACCOUNT_BOUND` and
			/// saturated at the entrypoint's account array, so a variant that
			/// declares an unbounded trailing slice cannot inflate the cap.
			///
			/// This is the count a program declares, not a security boundary. Passing
			/// it to `nostd_entrypoint_legacy!` would size the runtime's account array to
			/// exactly the widest instruction, and the loader *skips* any account
			/// beyond that array instead of failing, so `finish_exact` would no longer
			/// see — or reject — an extra trailing account. Pass
			/// [`Self::ENTRYPOINT_ACCOUNT_CAPACITY`] to bound the legacy array safely.
			pub const MAX_INSTRUCTION_ACCOUNTS: usize = {
				const fn maximum(values: [usize; #bound_count]) -> usize {
					let mut index = 0;
					let mut highest = 0;
					while index < values.len() {
						if values[index] > highest {
							highest = values[index];
						}
						index += 1;
					}
					highest
				}
				const fn clamp(value: usize, limit: usize) -> usize {
					if value > limit { limit } else { value }
				}

				clamp(maximum([#(#bound_values),*]), #maximum_accounts)
			};

			/// The account-array size to pass to `nostd_entrypoint_legacy!` as its
			/// second argument: one slot more than any route can accept, or the
			/// transaction maximum when a route accepts any number of accounts.
			///
			/// Each route contributes its accounts struct's `ACCOUNT_LIMIT`, not its
			/// declared `ACCOUNT_BOUND`: a `#[pina(remaining)]` slice, directly or in
			/// a nested account group, and a hand-written parser that declares no
			/// limit all make it the transaction maximum, so such a route sees every
			/// account it is sent.
			///
			/// Pinocchio's legacy deserializer walks accounts five at a time, so an
			/// array of five or fewer slots drops that loop and shrinks the deployed
			/// program. A larger bounded array keeps the loop and adds one that
			/// skips accounts past the array, so it grows the program; measure
			/// before passing a capacity above five.
			///
			/// The loader skips accounts beyond the legacy entrypoint's array rather
			/// than rejecting them, and the spare slot is what keeps a smaller array
			/// safe: every instruction whose accounts struct ends with
			/// `finish_exact` still sees the first extra account and rejects it
			/// with `TooManyAccountKeys`, exactly as it would with the full array.
			/// Accounts past the spare slot are never
			/// materialized, so the one observable difference is precedence: a
			/// writable account whose duplicate sits past the spare slot fails with
			/// `TooManyAccountKeys` instead of `DuplicateMutableAccount`.
			///
			/// A program with a hand-written router, or one that reads accounts
			/// outside its routed accounts structs, must size its array itself.
			pub const ENTRYPOINT_ACCOUNT_CAPACITY: usize = {
				const fn maximum(values: [usize; #capacity_count]) -> usize {
					let mut index = 0;
					let mut highest = 0;
					while index < values.len() {
						if values[index] > highest {
							highest = values[index];
						}
						index += 1;
					}
					highest
				}

				let highest = maximum([#(#capacity_values),*]);
				if highest >= #crate_path::pinocchio::MAX_TX_ACCOUNTS {
					#crate_path::pinocchio::MAX_TX_ACCOUNTS
				} else {
					highest + 1
				}
			};

			#[doc = #entrypoint_docs]
			#inline_attribute
			pub fn process_instruction(
				program_id: & #crate_path::Address,
				accounts: &mut [#crate_path::AccountView],
				data: &[u8],
			) -> #crate_path::ProgramResult {
				#process_body
			}

			/// The legacy dispatch-first router behind
			/// `dispatch_entrypoint_legacy!`: validates the configured program
			/// ID policy and discriminator, then parses only the routed
			/// struct's accounts from the loader's input.
			#[doc(hidden)]
			#inline_attribute
			pub fn __dispatch(
				input: #crate_path::EntrypointInput,
				program_id: & #crate_path::Address,
				data: &[u8],
			) -> u64 {
				#shared_consts

				#dispatch_body
			}

			/// The SIMD-0449 dispatch-first router behind
			/// `dispatch_entrypoint!`: validates the configured program ID
			/// policy and discriminator, then slices the routed struct's
			/// accounts directly from the loader's account-pointer table.
			#[doc(hidden)]
			#inline_attribute
			pub fn __dispatch_direct<'a>(
				input: #crate_path::DirectEntrypointInput<'a>,
				program_id: &'a #crate_path::Address,
				data: &'a [u8],
			) -> u64 {
				#shared_consts

				#dispatch_direct_body
			}

			#table_lookup_helper
			#migrate_helper
		}

		#capacity_test
	};

	Ok(EntrypointExpansion {
		uniqueness_marker,
		implementation,
	})
}

/// Emit the `.rodata` `DirectRouteDesc` table, non-generic 5-register route
/// thunks, and `Self::__lookup_table_route` shared across all three entrypoints.
fn build_table_lookup_helper(
	crate_path: &Path,
	enum_name: &Ident,
	primitive: Primitive,
	cold_routes: &[&Route],
	enveloped: &[(u64, Ident)],
) -> proc_macro2::TokenStream {
	if cold_routes.is_empty() {
		return quote! {};
	}

	let build_thunks_and_descs = |ordered: &[&Route]| {
		let mut thunk_fns = Vec::with_capacity(ordered.len());
		let mut route_descs = Vec::with_capacity(ordered.len());
		for (index, route) in ordered.iter().enumerate() {
			let thunk_ident = quote::format_ident!("__pina_route_{index}");
			let Route {
				variant, accounts, ..
			} = route;
			let invoke = invoke_process(crate_path, enum_name, route, enveloped);
			thunk_fns.push(quote_spanned! {variant.span()=>
				fn #thunk_ident<'a>(ctx: &mut #crate_path::TableDispatchContext<'a>) -> u64 {
					#[inline(always)]
					fn __run<'a>(
						ctx: &mut #crate_path::TableDispatchContext<'a>,
					) -> #crate_path::ProgramResult {
						let (__pina_accounts, data): (#accounts, &'a [u8]) =
							#crate_path::__parse_table_route::<
								_,
								{ #enum_name::ENTRYPOINT_ACCOUNT_CAPACITY },
							>(ctx)?;
						#invoke
					}
					#crate_path::__result_to_u64_outlined(__run(ctx))
				}
			});
			route_descs.push(quote_spanned! {variant.span()=>
				__pina_route_desc::<'static, #accounts>(#thunk_ident)
			});
		}
		(thunk_fns, route_descs)
	};

	let all_literal_values: Option<Vec<(u64, &Route)>> = cold_routes
		.iter()
		.map(|route| route.discriminant_value.map(|val| (val, *route)))
		.collect();

	let desc_helper = quote! {
		const fn __pina_route_desc<'a, T>(
			handler: #crate_path::TableRouteHandler,
		) -> #crate_path::DirectRouteDesc
		where
			T: #crate_path::ParseAccounts<'a> + #crate_path::TryFromAccountInfos<'a>,
		{
			#crate_path::__table_route_desc::<'a, T>(
				handler,
				#enum_name::ENTRYPOINT_ACCOUNT_CAPACITY,
			)
		}
	};

	let cold_count = Literal::usize_unsuffixed(cold_routes.len());
	let table_flag_descs = cold_routes
		.iter()
		.map(|route| {
			let Route {
				variant, accounts, ..
			} = route;
			quote_spanned! {variant.span()=>
				__pina_flag_desc::<'static, #accounts>()
			}
		})
		.collect::<Vec<_>>();

	let lookup_body = if let Some(mut literal_entries) = all_literal_values {
		let mut unique_check = std::collections::BTreeSet::new();
		let all_unique = literal_entries
			.iter()
			.all(|(val, _)| unique_check.insert(*val));
		let min_val = literal_entries
			.iter()
			.map(|(val, _)| *val)
			.min()
			.unwrap_or(0);
		let max_val = literal_entries
			.iter()
			.map(|(val, _)| *val)
			.max()
			.unwrap_or(0);
		let span = max_val - min_val;

		if all_unique && span <= 255 && (span as usize) + 1 == cold_routes.len() {
			literal_entries.sort_by_key(|(val, _)| *val);
			let sorted_routes: Vec<&Route> =
				literal_entries.iter().map(|(_, route)| *route).collect();
			let (thunk_fns, route_descs) = build_thunks_and_descs(&sorted_routes);
			let base_lit = Literal::u64_unsuffixed(min_val);

			quote! {
				#desc_helper
				#(#thunk_fns)*
				static __PINA_ROUTES: [#crate_path::DirectRouteDesc; #cold_count] = [
					#(#route_descs),*
				];
				#crate_path::__lookup_contiguous_route(disc, #base_lit, &__PINA_ROUTES)
			}
		} else if all_unique
			&& u8::try_from(cold_routes.len()).is_ok()
			&& span <= 255
			&& (span as usize) < 2 * cold_routes.len()
		{
			let (thunk_fns, route_descs) = build_thunks_and_descs(cold_routes);
			let table_len = (span as usize) + 1;
			let mut index_table = vec![u8::MAX; table_len];
			for (route_idx, (disc_val, _)) in literal_entries.iter().enumerate() {
				index_table[(disc_val - min_val) as usize] = route_idx as u8;
			}
			let index_lits = index_table
				.into_iter()
				.map(Literal::u8_unsuffixed)
				.collect::<Vec<_>>();
			let index_len = Literal::usize_unsuffixed(index_lits.len());
			let base_lit = Literal::u64_unsuffixed(min_val);

			quote! {
				#desc_helper
				#(#thunk_fns)*
				static __PINA_ROUTES: [#crate_path::DirectRouteDesc; #cold_count] = [
					#(#route_descs),*
				];
				static __PINA_INDEX: [u8; #index_len] = [#(#index_lits),*];
				#crate_path::__lookup_dense_route(disc, #base_lit, &__PINA_INDEX, &__PINA_ROUTES)
			}
		} else {
			literal_entries.sort_by_key(|(val, _)| *val);
			let sorted_routes: Vec<&Route> =
				literal_entries.iter().map(|(_, route)| *route).collect();
			let (thunk_fns, route_descs) = build_thunks_and_descs(&sorted_routes);
			let disc_lits = literal_entries
				.iter()
				.map(|(val, _)| Literal::u64_unsuffixed(*val))
				.collect::<Vec<_>>();

			quote! {
				#desc_helper
				#(#thunk_fns)*
				static __PINA_DISCS: [u64; #cold_count] = [#(#disc_lits),*];
				static __PINA_ROUTES: [#crate_path::DirectRouteDesc; #cold_count] = [
					#(#route_descs),*
				];
				#crate_path::__lookup_sparse_sorted_route(disc, &__PINA_DISCS, &__PINA_ROUTES)
			}
		}
	} else {
		let (thunk_fns, route_descs) = build_thunks_and_descs(cold_routes);
		let disc_exprs = cold_routes
			.iter()
			.map(|route| {
				let variant = &route.variant;
				quote_spanned! {variant.span()=>
					#enum_name::#variant as #primitive as u64
				}
			})
			.collect::<Vec<_>>();

		quote! {
			#desc_helper
			#(#thunk_fns)*
			static __PINA_DISCS: [u64; #cold_count] = [#(#disc_exprs),*];
			static __PINA_ROUTES: [#crate_path::DirectRouteDesc; #cold_count] = [
				#(#route_descs),*
			];
			#crate_path::__lookup_sparse_unsorted_route(disc, &__PINA_DISCS, &__PINA_ROUTES)
		}
	};

	quote! {
		#[doc(hidden)]
		const __PINA_TABLE_HAS_COMPACT: bool = {
			fn __noop<'a>(_: &mut #crate_path::TableDispatchContext<'a>) -> u64 {
				0
			}
			const fn __pina_flag_desc<'a, T>() -> #crate_path::DirectRouteDesc
			where
				T: #crate_path::ParseAccounts<'a> + #crate_path::TryFromAccountInfos<'a>,
			{
				#crate_path::__table_route_desc::<'a, T>(
					__noop,
					#enum_name::ENTRYPOINT_ACCOUNT_CAPACITY,
				)
			}
			#crate_path::__table_has_compact(&[#(#table_flag_descs),*])
		};

		#[doc(hidden)]
		const __PINA_TABLE_HAS_SIGNER: bool = {
			fn __noop<'a>(_: &mut #crate_path::TableDispatchContext<'a>) -> u64 {
				0
			}
			const fn __pina_flag_desc<'a, T>() -> #crate_path::DirectRouteDesc
			where
				T: #crate_path::ParseAccounts<'a> + #crate_path::TryFromAccountInfos<'a>,
			{
				#crate_path::__table_route_desc::<'a, T>(
					__noop,
					#enum_name::ENTRYPOINT_ACCOUNT_CAPACITY,
				)
			}
			#crate_path::__table_has_signer(&[#(#table_flag_descs),*])
		};

		#[doc(hidden)]
		#[inline(always)]
		fn __lookup_table_route(
			disc: u64,
		) -> ::core::option::Option<&'static #crate_path::DirectRouteDesc> {
			#lookup_body
		}
	}
}

/// Emit `process_instruction`'s body in table-dispatch mode (reusing the same
/// `.rodata` table and thunks via `__dispatch_slice_table`).
#[allow(clippy::too_many_arguments)]
fn build_table_process_body(
	crate_path: &Path,
	enum_name: &Ident,
	primitive: Primitive,
	checked_program_id: &proc_macro2::TokenStream,
	program_id_check: &proc_macro2::TokenStream,
	has_envelope_gate: bool,
	has_cold_routes: bool,
	hot_disc_consts: &[proc_macro2::TokenStream],
	hot_arms: &[proc_macro2::TokenStream],
	migrate_fallback: Option<&proc_macro2::TokenStream>,
) -> proc_macro2::TokenStream {
	let invalid_err = quote! {
		#crate_path::__log_remap_custom_error(
			#crate_path::PinaProgramError::InvalidDiscriminator as u32,
		);
		::core::result::Result::Err(#crate_path::ProgramError::InvalidInstructionData)
	};
	let fallback_arm = match migrate_fallback {
		Some(fallback) => quote!(#fallback),
		None => invalid_err.clone(),
	};
	let table_call = quote! {
		if let ::core::option::Option::Some(__pina_desc) =
			Self::__lookup_table_route(::core::primitive::u64::from(__pina_disc))
		{
			return #crate_path::__dispatch_slice_table::<
				{ Self::__PINA_TABLE_HAS_COMPACT },
				{ Self::__PINA_TABLE_HAS_SIGNER },
			>(program_id, accounts, data, __pina_desc);
		}
	};

	if has_envelope_gate {
		let decode = if let Some(fallback) = migrate_fallback {
			quote! {
				#program_id_check
				let instruction: #enum_name = match <#enum_name as #crate_path::IntoDiscriminator>::discriminator_from_bytes(data) {
					::core::result::Result::Ok(instruction) => instruction,
					::core::result::Result::Err(err) => {
						return #fallback;
					}
				};
			}
		} else {
			quote! {
				let instruction: #enum_name =
					#crate_path::parse_instruction(program_id, #checked_program_id, data)?;
			}
		};
		if hot_arms.is_empty() {
			quote! {
				#decode
				let __pina_disc: #primitive = instruction as #primitive;
				#table_call
				#invalid_err
			}
		} else if !has_cold_routes {
			quote! {
				#decode
				match instruction {
					#(#hot_arms),*
				}
			}
		} else {
			quote! {
				#decode
				match instruction {
					#(#hot_arms),*
					_ => {
						let __pina_disc: #primitive = instruction as #primitive;
						#table_call
						#invalid_err
					}
				}
			}
		}
	} else {
		let cold_fallback = if has_cold_routes {
			quote! {
				#table_call
				#fallback_arm
			}
		} else {
			fallback_arm
		};
		if hot_arms.is_empty() {
			quote! {
				#program_id_check
				let __pina_disc =
					<#primitive as #crate_path::IntoDiscriminator>::discriminator_from_bytes(data)?;
				#cold_fallback
			}
		} else {
			quote! {
				#program_id_check
				let __pina_disc =
					<#primitive as #crate_path::IntoDiscriminator>::discriminator_from_bytes(data)?;
				#(#hot_disc_consts)*
				match __pina_disc {
					#(#hot_arms),*
					_ => {
						#cold_fallback
					}
				}
			}
		}
	}
}

/// Emit `__dispatch` or `__dispatch_direct`'s body in table-dispatch mode.
#[allow(clippy::too_many_arguments)]
fn build_table_dispatch_body(
	crate_path: &Path,
	enum_name: &Ident,
	primitive: Primitive,
	checked_program_id: &proc_macro2::TokenStream,
	program_id_check_dispatch: &proc_macro2::TokenStream,
	has_envelope_gate: bool,
	has_cold_routes: bool,
	hot_disc_consts: &[proc_macro2::TokenStream],
	hot_arms: &[proc_macro2::TokenStream],
	migrate_fallback: Option<&proc_macro2::TokenStream>,
	dispatch_table_call: &proc_macro2::TokenStream,
) -> proc_macro2::TokenStream {
	let invalid_status = quote! {
		#crate_path::__log_remap_custom_error(
			#crate_path::PinaProgramError::InvalidDiscriminator as u32,
		);
		#crate_path::__error_to_u64_for::<true>(#crate_path::ProgramError::InvalidInstructionData)
	};
	let fallback_arm = match migrate_fallback {
		Some(fallback) => quote!(#fallback),
		None => invalid_status.clone(),
	};
	let table_call = quote! {
		if let ::core::option::Option::Some(__pina_desc) =
			Self::__lookup_table_route(::core::primitive::u64::from(__pina_disc))
		{
			return #dispatch_table_call;
		}
	};

	if has_envelope_gate {
		let decode = if let Some(fallback) = migrate_fallback {
			quote! {
				#program_id_check_dispatch
				let instruction: #enum_name = match <#enum_name as #crate_path::IntoDiscriminator>::discriminator_from_bytes(data) {
					::core::result::Result::Ok(instruction) => instruction,
					::core::result::Result::Err(err) => {
						return #fallback;
					}
				};
			}
		} else {
			quote! {
				let instruction: #enum_name = match #crate_path::parse_instruction(
					program_id,
					#checked_program_id,
					data,
				) {
					::core::result::Result::Ok(instruction) => instruction,
					::core::result::Result::Err(err) => {
						return #crate_path::__error_to_u64_for::<true>(err);
					}
				};
			}
		};
		if hot_arms.is_empty() {
			quote! {
				#decode
				let __pina_disc: #primitive = instruction as #primitive;
				#table_call
				#invalid_status
			}
		} else if !has_cold_routes {
			quote! {
				#decode
				match instruction {
					#(#hot_arms),*
				}
			}
		} else {
			quote! {
				#decode
				match instruction {
					#(#hot_arms),*
					_ => {
						let __pina_disc: #primitive = instruction as #primitive;
						#table_call
						#invalid_status
					}
				}
			}
		}
	} else {
		let cold_fallback = if has_cold_routes {
			quote! {
				#table_call
				#fallback_arm
			}
		} else {
			fallback_arm
		};
		if hot_arms.is_empty() {
			quote! {
				#program_id_check_dispatch
				let __pina_disc = match <#primitive as #crate_path::IntoDiscriminator>::discriminator_from_bytes(data) {
					::core::result::Result::Ok(disc) => disc,
					::core::result::Result::Err(err) => {
						return #crate_path::__error_to_u64_for::<true>(err);
					}
				};
				#cold_fallback
			}
		} else {
			quote! {
				#program_id_check_dispatch
				let __pina_disc = match <#primitive as #crate_path::IntoDiscriminator>::discriminator_from_bytes(data) {
					::core::result::Result::Ok(disc) => disc,
					::core::result::Result::Err(err) => {
						return #crate_path::__error_to_u64_for::<true>(err);
					}
				};
				#(#hot_disc_consts)*
				match __pina_disc {
					#(#hot_arms),*
					_ => {
						#cold_fallback
					}
				}
			}
		}
	}
}

/// The account counts `ENTRYPOINT_ACCOUNT_CAPACITY` must exceed: every
/// route's `ACCOUNT_LIMIT`, then the reserved `Migrate` route's slots when
/// the program has one.
///
/// The reserved route reads its slots straight from the account slice, treats
/// a missing slot as omitted, and fails on an account past its last slot, so its
/// slot count is a limit like any route's.
fn capacity_values(
	limit_values: &[proc_macro2::TokenStream],
	has_migrate_route: bool,
	crate_path: &Path,
) -> Vec<proc_macro2::TokenStream> {
	limit_values
		.iter()
		.cloned()
		.chain(has_migrate_route.then(|| quote!(#crate_path::pinocchio::MAX_TX_ACCOUNTS)))
		.collect()
}

/// The reserved `Migrate` route of a program with migratable accounts.
struct MigrateRoute {
	/// The `process_migrate` and cold fallback helper associated functions.
	helper: proc_macro2::TokenStream,
	/// The cold fallback call expression for `process_instruction`.
	prelude: proc_macro2::TokenStream,
	/// The cold fallback call expression for `__dispatch`.
	dispatch_prelude: proc_macro2::TokenStream,
	/// The cold fallback call expression for `__dispatch_direct`.
	dispatch_direct_prelude: proc_macro2::TokenStream,
}

/// Router-shape flags controlling the signatures of the cold `Migrate` fallback
/// helpers emitted alongside `process_migrate`.
#[derive(Clone, Copy)]
struct MigrateRouterShape {
	use_parse_instruction: bool,
	has_envelope_gate: bool,
}

/// Resolve the optional reserved-`Migrate` contract ladder and whether every
/// contract in it is at version `0`.
///
/// The ladder is derived from the checked-in manifest: every enveloped account
/// contract becomes an optional reserved-instruction slot, in the manifest's
/// identity-sorted order — the same order generated clients compose. Returns
/// an empty vector when the program has no manifest or no migratable accounts.
fn resolve_migration_ladder(
	args: &DiscriminatorArgs,
	enum_name: &Ident,
) -> syn::Result<(Vec<proc_macro2::TokenStream>, bool)> {
	resolve_migration_ladder_with(
		args,
		enum_name,
		crate::migration::verify_migration_contracts,
		crate::migration::manifest_account_ladder,
	)
}

fn resolve_migration_ladder_with(
	args: &DiscriminatorArgs,
	enum_name: &Ident,
	verify: impl FnOnce(&Ident, &[Path]) -> syn::Result<bool>,
	derive: impl FnOnce(&Ident) -> syn::Result<(Vec<Ident>, bool)>,
) -> syn::Result<(Vec<proc_macro2::TokenStream>, bool)> {
	let declared_ladder = &args.migrations;

	// An explicit list overrides the derived ladder: it is the only way to
	// expose several accounts of the same contract in one sweep, because the
	// manifest records contracts, not account instances. Without a list, the
	// ladder is derived from the manifest — one slot per enveloped account
	// contract, in the identity-sorted order generated clients compose.
	let (ladder, all_v0): (Vec<proc_macro2::TokenStream>, bool) =
		if let Some(ladder) = declared_ladder {
			if ladder.is_empty() {
				return Err(syn::Error::new_spanned(
					enum_name,
					"`migrations(...)` must name at least one migratable contract",
				));
			}
			// A named contract without a checked-in history would fail later as
			// an unsatisfied trait bound; report the remedy here instead.
			let all_v0 = verify(enum_name, ladder)?;
			let tokens = ladder
				.iter()
				.map(::quote::ToTokens::to_token_stream)
				.collect();
			(tokens, all_v0)
		} else {
			let (idents, all_v0) = derive(enum_name)?;
			let tokens = idents
				.into_iter()
				.map(|ident| ::quote::ToTokens::to_token_stream(&ident))
				.collect();
			(tokens, all_v0)
		};

	Ok((ladder, all_v0))
}

fn migrate_route_for_args(
	args: &DiscriminatorArgs,
	ladder: &[proc_macro2::TokenStream],
	all_v0: bool,
	use_parse_instruction: bool,
	has_envelope_gate: bool,
) -> Option<MigrateRoute> {
	if ladder.is_empty() {
		return None;
	}

	let program_id = args
		.program_id
		.clone()
		.unwrap_or_else(|| syn::parse_quote!(ID));
	Some(migrate_emission(
		&args.crate_path,
		args.primitive,
		ladder,
		all_v0,
		args.migrations_max_lamports.as_ref(),
		&program_id,
		args.skip_program_id_check.is_present(),
		MigrateRouterShape {
			use_parse_instruction,
			has_envelope_gate,
		},
	))
}

/// Emit the reserved-`Migrate` helper and the cold fallback calls for a
/// validated ladder.
///
/// `max_lamports` caps the route's payer transfers; omission defaults to zero.
/// When `all_v0` is `true`, emits the zero-resize v0-only table verifier so
/// `Rent::get`, `SystemTransfer`, `AccountView::resize`, and the step executor
/// are dead-code-eliminated and `account-resize` is not required.
///
/// Split from [`resolve_migration_ladder`] so the emitted shape is
/// unit-testable without a manifest on disk.
#[allow(clippy::too_many_arguments)]
fn migrate_emission(
	crate_path: &Path,
	primitive: Primitive,
	ladder: &[proc_macro2::TokenStream],
	all_v0: bool,
	max_lamports: Option<&Expr>,
	program_id: &Expr,
	skip_program_id_check: bool,
	shape: MigrateRouterShape,
) -> MigrateRoute {
	let budget = max_lamports.map_or_else(
		|| quote!(::core::option::Option::Some(0)),
		|expr| quote!(::core::option::Option::Some(#expr)),
	);

	// Deduplicate repeated contract entries in an explicit `migrations(...)`
	// list: self-describing dispatch handles arbitrary counts of any account
	// type, so each contract only needs one table entry.
	let mut seen = std::collections::BTreeSet::new();
	let mut unique_ladder = Vec::with_capacity(ladder.len());
	for account in ladder {
		let key: String = account.to_string().split_whitespace().collect();
		if seen.insert(key) {
			unique_ladder.push(account);
		}
	}

	// The reserved value is the all-ones value of the instruction
	// discriminator's own width, so the guard must test the same width. A
	// one-byte check against a `u16` enum's `0xffff` never matches, which would
	// make the reserved path unreachable.
	let (is_migrate_instruction, disc_bytes) = match primitive {
		Primitive::U8 => (quote!(is_migrate_instruction), 1_usize),
		Primitive::U16 => (quote!(is_migrate_instruction_u16), 2_usize),
		Primitive::U32 => (quote!(is_migrate_instruction_u32), 4_usize),
		Primitive::U64 => (quote!(is_migrate_instruction_u64), 8_usize),
	};
	let disc_bytes = Literal::usize_unsuffixed(disc_bytes);
	let (
		expected_program_id_arg,
		fallback_program_id_param,
		fallback_program_id_arg,
		fallback_program_id_ref,
	) = if skip_program_id_check {
		(
			quote!(::core::option::Option::None),
			quote!(program_id: & #crate_path::Address,),
			quote!(program_id,),
			quote!(program_id),
		)
	} else {
		// When the router already verified `program_id == &#program_id`, avoid
		// passing `program_id` into the cold fallback so LLVM can kill the
		// `program_id` register before entering the hot discriminator switch.
		(
			quote!(::core::option::Option::Some(&#program_id)),
			quote! {},
			quote! {},
			quote!(&#program_id),
		)
	};

	let process_migrate_body = if all_v0 {
		let arms = unique_ladder.iter().map(|account| {
			quote! {
				if <#account as #crate_path::HasDiscriminator>::matches_discriminator(&bytes) {
					<#account as #crate_path::MigratableAccount>::validate_current_migration(&bytes)?;
					continue;
				}
			}
		});
		quote! {
			let _: ::core::option::Option<u64> = #budget;
			let migratable = #crate_path::__validate_migrate_request_v0(
				program_id,
				#expected_program_id_arg,
				accounts,
				data,
				#disc_bytes,
			)?;
			for account in migratable {
				if account.address() == program_id {
					continue;
				}
				let bytes = account.try_borrow()?;
				#(#arms)*
				return ::core::result::Result::Err(
					#crate_path::PinaProgramError::InvalidDiscriminator.into(),
				);
			}
			::core::result::Result::Ok(())
		}
	} else {
		quote! {
			// Multi-version migrations call the `account-resize` executor, so
			// assert the feature is on. The constant is named after the remedy,
			// which makes an unresolved symbol say what to enable instead of
			// reporting a bare `MigrateVtable` lookup failure.
			const _: () = #crate_path::ACCOUNT_RESIZE_FEATURE_REQUIRED_FOR_MIGRATE_ROUTE;

			static VTABLES: &[#crate_path::MigrateVtable] = &[
				#(#crate_path::__migrate_vtable_for_const::<#unique_ladder>(
					<#unique_ladder as #crate_path::HasDiscriminator>::VALUE as u64,
					<#unique_ladder as #crate_path::HasMigrationVersion>::CURRENT_VERSION as u32,
				),)*
			];
			#crate_path::__dispatch_migrate_table(
				program_id,
				#expected_program_id_arg,
				accounts,
				data,
				#disc_bytes,
				#budget,
				VTABLES,
			)
		}
	};

	let process_fallback_helper = if shape.use_parse_instruction {
		quote! {
			#[doc(hidden)]
			#[cold]
			#[inline(never)]
			fn __process_migrate_fallback(
				#fallback_program_id_param
				accounts: &mut [#crate_path::AccountView],
				data: &[u8],
				err: #crate_path::ProgramError,
			) -> #crate_path::ProgramResult {
				if #crate_path::#is_migrate_instruction(data) {
					return Self::process_migrate(#fallback_program_id_ref, accounts, data);
				}
				::core::result::Result::Err(match err {
					#crate_path::ProgramError::Custom(code) => {
						#crate_path::__log_remap_custom_error(code);
						#crate_path::ProgramError::InvalidInstructionData
					}
					other => other,
				})
			}
		}
	} else {
		quote! {
			#[doc(hidden)]
			#[cold]
			#[inline(never)]
			fn __process_migrate_fallback(
				#fallback_program_id_param
				accounts: &mut [#crate_path::AccountView],
				data: &[u8],
			) -> #crate_path::ProgramResult {
				if #crate_path::#is_migrate_instruction(data) {
					return Self::process_migrate(#fallback_program_id_ref, accounts, data);
				}
				#crate_path::__log_remap_custom_error(
					#crate_path::PinaProgramError::InvalidDiscriminator as u32,
				);
				::core::result::Result::Err(#crate_path::ProgramError::InvalidInstructionData)
			}
		}
	};

	let (dispatch_err_param, dispatch_non_migrate_err) = if shape.has_envelope_gate {
		(
			quote!(, err: #crate_path::ProgramError),
			quote! {
				let err = match err {
					#crate_path::ProgramError::Custom(code) => {
						#crate_path::__log_remap_custom_error(code);
						#crate_path::ProgramError::InvalidInstructionData
					}
					other => other,
				};
				#crate_path::__error_to_u64(err)
			},
		)
	} else {
		(
			quote! {},
			quote! {
				#crate_path::__log_remap_custom_error(
					#crate_path::PinaProgramError::InvalidDiscriminator as u32,
				);
				#crate_path::__error_to_u64(#crate_path::ProgramError::InvalidInstructionData)
			},
		)
	};

	let helper = quote! {
		/// Routes the self-describing, chunkable reserved framework `Migrate`
		/// instruction.
		///
		/// Accounts are `[payer, systemProgram, ...accounts]`, where `accounts`
		/// may appear in any order and repeat any migratable account type under
		/// one shared lamport budget. Any slot holding the program address is
		/// skipped as an omitted placeholder. An optional trailing `max_steps:
		/// u8` byte in `data` caps how many adjacent versions each account
		/// advances in this transaction.
		///
		/// # Errors
		///
		/// Returns `IncorrectProgramId` when `program_id` is not this program
		/// (unless `skip_program_id_check` is set), `InvalidInstructionData`
		/// when the optional `max_steps` suffix is zero or malformed,
		/// `InvalidDiscriminator` when a non-placeholder account does not match
		/// any migratable account type, and inherits `MigrateContext`'s layout
		/// validation and each account's migration failures.
		#[cold]
		#[inline(never)]
		pub fn process_migrate(
			program_id: & #crate_path::Address,
			accounts: &mut [#crate_path::AccountView],
			data: &[u8],
		) -> #crate_path::ProgramResult {
			#process_migrate_body
		}

		#process_fallback_helper

		#[doc(hidden)]
		#[cold]
		#[inline(never)]
		fn __dispatch_migrate<const SHARED_WALK: bool, const SHARED_ERROR: bool>(
			input: #crate_path::EntrypointInput,
			#fallback_program_id_param
			data: &[u8]
			#dispatch_err_param
		) -> u64 {
			if #crate_path::#is_migrate_instruction(data) {
				let mut slots = [const {
					::core::mem::MaybeUninit::<#crate_path::AccountView>::uninit()
				}; #crate_path::pinocchio::MAX_TX_ACCOUNTS];
				let accounts = match input
					.parse_leading::<{ #crate_path::pinocchio::MAX_TX_ACCOUNTS }, SHARED_WALK>(&mut slots)
				{
					::core::result::Result::Ok(accounts) => accounts,
					::core::result::Result::Err(err) => {
						return #crate_path::__error_to_u64(err);
					}
				};
				return #crate_path::__result_to_u64::<SHARED_ERROR>(Self::process_migrate(
					#fallback_program_id_ref,
					accounts,
					data,
				));
			}
			#dispatch_non_migrate_err
		}

		#[doc(hidden)]
		#[cold]
		#[inline(never)]
		fn __dispatch_migrate_direct<'a, const SHARED_WALK: bool, const SHARED_ERROR: bool>(
			input: #crate_path::DirectMigrateInput<'a>
			#dispatch_err_param
		) -> u64 {
			if #crate_path::#is_migrate_instruction(input.data()) {
				let (program_id, accounts, data) = input
					.into_parts::<{ #crate_path::pinocchio::MAX_TX_ACCOUNTS }, SHARED_WALK>();
				return #crate_path::__result_to_u64::<SHARED_ERROR>(Self::process_migrate(
					program_id,
					accounts,
					data,
				));
			}
			#dispatch_non_migrate_err
		}
	};

	// Outlining the entire `is_migrate_instruction` check and `parse_leading`
	// fallback behind a `#[cold] #[inline(never)]` call prevents LLVM from
	// folding the reserved discriminator (`0xff` / `0xffff` / ...) into the hot
	// switch table or inflating register pressure on normal instruction paths.
	let prelude = if shape.use_parse_instruction {
		quote!(Self::__process_migrate_fallback(#fallback_program_id_arg accounts, data, err))
	} else {
		quote!(Self::__process_migrate_fallback(#fallback_program_id_arg accounts, data))
	};

	let dispatch_err_arg = if shape.has_envelope_gate {
		quote!(, err)
	} else {
		quote! {}
	};

	let dispatch_prelude = quote! {
		Self::__dispatch_migrate::<SHARED_WALK, SHARED_ERROR>(
			input,
			#fallback_program_id_arg
			data
			#dispatch_err_arg
		)
	};

	let dispatch_direct_prelude = quote! {
		Self::__dispatch_migrate_direct::<SHARED_WALK, SHARED_ERROR>(
			input.into_migrate_input()
			#dispatch_err_arg
		)
	};

	MigrateRoute {
		helper,
		prelude,
		dispatch_prelude,
		dispatch_direct_prelude,
	}
}

#[cfg(test)]
mod tests {
	use darling::ast::NestedMeta;
	use proc_macro2::TokenStream;
	use quote::ToTokens;

	use super::*;
	use crate::args::DiscriminatorArgs;

	fn args(tokens: TokenStream) -> DiscriminatorArgs {
		let nested = NestedMeta::parse_meta_list(tokens)
			.unwrap_or_else(|error| panic!("test args: {error}"));
		DiscriminatorArgs::from_list(&nested)
			.unwrap_or_else(|error| panic!("test discriminator args: {error}"))
	}

	/// Collapse whitespace so assertions match a token stream's normalized
	/// spacing rather than its pretty-printed form.
	fn squeezed(tokens: &str) -> String {
		tokens.split_whitespace().collect()
	}

	fn enum_of(tokens: TokenStream) -> ItemEnum {
		syn::parse2(tokens).unwrap_or_else(|error| panic!("test enum: {error}"))
	}

	fn expand_with(args_tokens: TokenStream, enum_tokens: TokenStream) -> String {
		let args = args(args_tokens);
		let mut item_enum = enum_of(enum_tokens);
		let expansion = expand(&args, &mut item_enum)
			.unwrap_or_else(|error| panic!("entrypoint expansion: {error}"));

		squeezed(&expansion.implementation.to_string())
	}

	#[test]
	fn program_id_check_is_explicitly_optional_in_all_routers() {
		let item = quote! {
			pub enum Instruction {
				Run = 0,
			}
		};
		let checked = expand_with(quote!(entrypoint, program_id = CUSTOM_ID), item.clone());
		assert_eq!(checked.matches("program_id.ne(&CUSTOM_ID)").count(), 3);
		assert!(checked.contains("pubfn__dispatch_direct<'a>("));
		let unchecked = expand_with(quote!(entrypoint, skip_program_id_check), item);
		assert!(!unchecked.contains("program_id.ne("));
		assert!(!unchecked.contains("IncorrectProgramId"));
	}

	#[test]
	fn entrypoint_is_an_associated_item_on_the_enum() {
		let expanded = expand_with(
			quote!(entrypoint),
			quote! {
				#[discriminator]
				pub enum CounterInstruction {
					Initialize = 0,
					Increment = 1,
				}
			},
		);

		// Everything is generated inside one inherent impl.
		assert!(expanded.contains("implCounterInstruction{"));
		assert!(expanded.contains("pubconstMAX_INSTRUCTION_ACCOUNTS:usize"));
		assert!(expanded.contains("pubfnprocess_instruction("));
		// No free function is emitted, so nothing can collide with the caller's items.
		assert!(!expanded.contains("}pubfnprocess_instruction"));
		assert!(expanded.contains("CounterInstruction::Initialize"));
		assert!(expanded.contains("InitializeAccounts"));
		assert!(expanded.contains("IncrementAccounts"));
		assert!(expanded.contains("#[inline(always)]"));
	}

	/// A variant whose instruction the manifest records with an envelope is
	/// normalized through `process_versioned`; every other route is unchanged.
	#[test]
	fn enveloped_instructions_dispatch_through_their_versioned_process() {
		let crate_path: Path = syn::parse_quote!(::pina);
		let enum_name: Ident = syn::parse_quote!(MigrationInstruction);
		let enveloped = [(0, syn::parse_quote!(UpdateInstruction))];

		// Literal discriminant matching an enveloped instruction emits a direct
		// call without referencing any unrelated `process_versioned` or dead
		// `process` fallthrough.
		let literal_enveloped = Route {
			variant: syn::parse_quote!(Update),
			accounts: syn::parse_quote!(UpdateAccounts),
			accounts_name: syn::parse_quote!(UpdateAccounts),
			discriminant_value: Some(0),
			hot: false,
		};
		let direct = squeezed(
			&dispatch_arm(&crate_path, &enum_name, &literal_enveloped, &enveloped).to_string(),
		);
		assert!(
			direct.contains("UpdateInstruction::process_versioned(__pina_accounts,data)"),
			"direct: {direct}"
		);
		assert!(
			!direct.contains("ProcessAccountInfos>::process"),
			"direct must not emit unreachable fallback: {direct}"
		);
		let direct_dispatch = squeezed(
			&invoke_dispatch_process(&crate_path, &enum_name, &literal_enveloped, &enveloped)
				.to_string(),
		);
		assert!(
			direct_dispatch.contains(
				"::pina::__result_to_u64::<SHARED_ERROR>(UpdateInstruction::process_versioned(__pina_accounts,data),)"
			),
			"direct_dispatch: {direct_dispatch}"
		);

		// Literal discriminant for a non-enveloped route emits zero
		// `process_versioned` calls, avoiding O(R * E) monomorphization.
		let literal_plain = Route {
			variant: syn::parse_quote!(Other),
			accounts: syn::parse_quote!(OtherAccounts),
			accounts_name: syn::parse_quote!(OtherAccounts),
			discriminant_value: Some(1),
			hot: false,
		};
		let plain_arm = squeezed(
			&dispatch_arm(&crate_path, &enum_name, &literal_plain, &enveloped).to_string(),
		);
		assert!(
			!plain_arm.contains("process_versioned"),
			"non-enveloped literal route must not reference process_versioned: {plain_arm}"
		);
		assert!(plain_arm.contains("ProcessAccountInfos>::process(__pina_accounts,data)"));
		let plain_dispatch = squeezed(
			&invoke_dispatch_process(&crate_path, &enum_name, &literal_plain, &enveloped)
				.to_string(),
		);
		assert!(
			!plain_dispatch.contains("process_versioned"),
			"non-enveloped literal dispatch must not reference process_versioned: {plain_dispatch}"
		);

		// Non-literal const discriminant falls back to constant-folded guards.
		let non_literal = Route {
			variant: syn::parse_quote!(Update),
			accounts: syn::parse_quote!(UpdateAccounts),
			accounts_name: syn::parse_quote!(UpdateAccounts),
			discriminant_value: None,
			hot: false,
		};
		let routed =
			squeezed(&dispatch_arm(&crate_path, &enum_name, &non_literal, &enveloped).to_string());
		assert!(
			routed.contains("ifMigrationInstruction::Updateasu64==0{"),
			"routed: {routed}"
		);
		assert!(
			routed.contains("returnUpdateInstruction::process_versioned(__pina_accounts,data);"),
			"routed: {routed}"
		);
		assert!(routed.contains("ProcessAccountInfos>::process(__pina_accounts,data)"));

		let dispatch_versioned = squeezed(
			&invoke_dispatch_process(&crate_path, &enum_name, &non_literal, &enveloped).to_string(),
		);
		assert!(
			dispatch_versioned.contains("ifMigrationInstruction::Updateasu64==0{"),
			"dispatch_versioned: {dispatch_versioned}"
		);
		assert!(
			dispatch_versioned.contains(
				"return::pina::__result_to_u64::<SHARED_ERROR>(UpdateInstruction::process_versioned(__pina_accounts,data),);"
			),
			"dispatch_versioned: {dispatch_versioned}"
		);

		// Literal discriminant parser handles literals, parens, groups, and rejects paths.
		assert_eq!(literal_discriminant_value(&syn::parse_quote!(42)), Some(42));
		assert_eq!(literal_discriminant_value(&syn::parse_quote!((7))), Some(7));
		let grouped = Expr::Group(syn::ExprGroup {
			attrs: Vec::new(),
			group_token: syn::token::Group::default(),
			expr: Box::new(syn::parse_quote!(9)),
		});
		assert_eq!(literal_discriminant_value(&grouped), Some(9));
		assert_eq!(
			literal_discriminant_value(&syn::parse_quote!(CONST_ID)),
			None
		);
	}

	#[test]
	fn dispatch_override_routes_the_named_struct() {
		let expanded = expand_with(
			quote!(entrypoint),
			quote! {
				pub enum Mixed {
					Default = 0,
					#[dispatch(accounts = CustomAccounts)]
					Overridden = 1,
				}
			},
		);

		assert!(expanded.contains("DefaultAccounts"));
		assert!(expanded.contains("CustomAccounts"));
	}

	#[test]
	fn the_enum_keeps_its_dispatch_attributes_stripped() {
		let args = args(quote!(entrypoint));
		let mut item_enum = enum_of(quote! {
			pub enum Mixed {
				#[dispatch(accounts = CustomAccounts)]
				Run = 0,
			}
		});
		expand(&args, &mut item_enum).unwrap_or_else(|error| panic!("expansion: {error}"));

		let rendered = item_enum.to_token_stream().to_string();

		assert!(!rendered.contains("#[dispatch("), "rendered: {rendered}");
	}

	#[test]
	fn capacity_test_can_be_suppressed() {
		let expanded = expand_with(
			quote!(entrypoint, capacity_test = false),
			quote! {
				pub enum CounterInstruction {
					Initialize = 0,
				}
			},
		);

		assert!(expanded.contains("pubconstMAX_INSTRUCTION_ACCOUNTS:usize"));
		assert!(!expanded.contains("#[cfg(test)]"));
	}

	#[test]
	fn inline_hint_is_honoured() {
		let expanded = expand_with(
			quote!(entrypoint, inline = "hint"),
			quote! {
				pub enum CounterInstruction {
					Initialize = 0,
				}
			},
		);

		assert!(expanded.contains("#[inline]"));
		assert!(!expanded.contains("#[inline(always)]"));
	}

	#[test]
	fn empty_enum_is_rejected() {
		let args = args(quote!(entrypoint));
		let mut item_enum = enum_of(quote!(
			pub enum Empty {}
		));
		let error = expand(&args, &mut item_enum).unwrap_err();

		assert!(
			error
				.to_string()
				.contains("at least one instruction variant")
		);
	}

	#[test]
	fn duplicate_variant_attribute_is_rejected() {
		let args = args(quote!(entrypoint));
		let mut item_enum = enum_of(quote! {
			pub enum Mixed {
				#[dispatch(accounts = OneAccounts)]
				#[dispatch(accounts = TwoAccounts)]
				Run = 0,
			}
		});
		let error = expand(&args, &mut item_enum).unwrap_err();

		assert!(
			error
				.to_string()
				.contains("duplicate `#[dispatch(...)]` on variant `Run`")
		);
	}

	#[test]
	fn budget_without_explicit_ladder_compiles_without_routing() {
		// No manifest in the unit-test environment, so the derived ladder is
		// empty and the migration endpoint is simply not generated.
		let args = args(quote!(entrypoint, migrations_max_lamports = 20_000));
		let mut item_enum = enum_of(quote!(
			pub enum Instruction {
				Run = 0,
			}
		));
		let expanded = expand(&args, &mut item_enum).unwrap();
		let implementation = squeezed(&expanded.implementation.to_string());

		assert!(!implementation.contains("process_migrate"));
		assert!(!implementation.contains("is_migrate_instruction"));
	}

	#[test]
	fn empty_ladder_is_rejected() {
		let args = args(quote!(
			entrypoint,
			migrations(),
			migrations_max_lamports = 20_000
		));
		let mut item_enum = enum_of(quote!(
			pub enum Instruction {
				Run = 0,
			}
		));
		let error = expand(&args, &mut item_enum).unwrap_err();

		assert!(
			error
				.to_string()
				.contains("at least one migratable contract")
		);
	}

	#[test]
	fn an_explicit_ladder_without_a_budget_still_requires_a_manifest() {
		// Dropping the budget made it optional, not the history: naming
		// contracts still demands a checked-in snapshot. The unit-test
		// environment sits in a crate with no manifest anywhere above it, so
		// `discover_program_dir` finds nothing and the ladder reports the
		// unlocatable-manifest error rather than the missing-file remedy a
		// real program directory would produce.
		let args = args(quote!(entrypoint, migrations(State)));
		let mut item_enum = enum_of(quote!(
			pub enum Instruction {
				Run = 0,
			}
		));
		let error = expand(&args, &mut item_enum).unwrap_err();

		assert!(
			error
				.to_string()
				.contains("could not locate Cargo manifest for migration-aware dispatch"),
			"unexpected message: {error}"
		);
	}

	#[test]
	fn migration_emission_wires_the_declared_slot_order() {
		let crate_path: Path = syn::parse_quote!(::pina);
		let budget: Expr = syn::parse_quote!(BUDGET);
		let program_id: Expr = syn::parse_quote!(ID);
		let ladder = [
			ladder_of("State"),
			ladder_of("ManualState"),
			ladder_of("CompactState"),
			ladder_of("State"),
		]
		.map(|path| ::quote::ToTokens::to_token_stream(&path));
		let default_shape = MigrateRouterShape {
			use_parse_instruction: false,
			has_envelope_gate: false,
		};
		let MigrateRoute {
			helper,
			prelude,
			dispatch_prelude,
			dispatch_direct_prelude,
		} = migrate_emission(
			&crate_path,
			Primitive::U8,
			&ladder,
			false,
			Some(&budget),
			&program_id,
			false,
			default_shape,
		);
		let helper = squeezed(&helper.to_string());
		let prelude = squeezed(&prelude.to_string());

		assert!(helper.contains("pubfnprocess_migrate("));
		// The multi-version route depends on the `account-resize` executor,
		// and the constant it references is named after the feature so a
		// missing one is self-describing.
		assert!(
			helper.contains("ACCOUNT_RESIZE_FEATURE_REQUIRED_FOR_MIGRATE_ROUTE"),
			"the route must declare its `account-resize` dependency: {helper}"
		);
		// Multi-version dispatch routes through the non-generic MigrateVtable
		// loop with deduplicated `.rodata` static entries and passes the declared budget through.
		assert!(helper.contains("::pina::__dispatch_migrate_table("));
		assert!(helper.contains("::core::option::Option::Some(&ID)"));
		assert!(helper.contains("::core::option::Option::Some(BUDGET)"));
		assert!(helper.contains("staticVTABLES:&[::pina::MigrateVtable]=&["));
		assert_eq!(
			helper
				.matches("::pina::__migrate_vtable_for_const::<State>(")
				.count(),
			1
		);
		assert!(helper.contains("::pina::__migrate_vtable_for_const::<ManualState>("));
		assert!(helper.contains("::pina::__migrate_vtable_for_const::<CompactState>("));
		// Cold fallback helpers keep `is_migrate_instruction` and `parse_leading`
		// out of the hot discriminator switches.
		assert!(helper.contains("fn__process_migrate_fallback("));
		assert!(helper.contains("fn__dispatch_migrate<"));
		assert!(helper.contains("fn__dispatch_migrate_direct<"));
		assert!(helper.contains("::pina::is_migrate_instruction(data)"));
		assert!(helper.contains("::pina::is_migrate_instruction(input.data())"));
		assert!(helper.contains(
			"input.parse_leading::<{::pina::pinocchio::MAX_TX_ACCOUNTS},SHARED_WALK>(&mutslots)"
		));
		assert!(
			helper
				.contains("input.into_parts::<{::pina::pinocchio::MAX_TX_ACCOUNTS},SHARED_WALK>()")
		);
		assert!(helper.contains("input:::pina::DirectMigrateInput<'a>"));
		// Each router delegates its fallback arm to a single cold helper call
		// without keeping extra registers live across the hot switch.
		assert_eq!(prelude, "Self::__process_migrate_fallback(accounts,data)");
		let dispatch_prelude = squeezed(&dispatch_prelude.to_string());
		assert_eq!(
			dispatch_prelude,
			"Self::__dispatch_migrate::<SHARED_WALK,SHARED_ERROR>(input,data)"
		);
		let dispatch_direct_prelude = squeezed(&dispatch_direct_prelude.to_string());
		assert_eq!(
			dispatch_direct_prelude,
			"Self::__dispatch_migrate_direct::<SHARED_WALK,SHARED_ERROR>(input.into_migrate_input())"
		);
		assert!(helper.contains("Self::process_migrate(&ID,accounts,data)"));

		// v0-only ladders emit the zero-resize verifier table without the
		// `account-resize` feature gate.
		let v0_only = migrate_emission(
			&crate_path,
			Primitive::U8,
			&ladder,
			true,
			Some(&budget),
			&program_id,
			false,
			default_shape,
		);
		let v0_helper = squeezed(&v0_only.helper.to_string());
		assert!(!v0_helper.contains("ACCOUNT_RESIZE_FEATURE_REQUIRED_FOR_MIGRATE_ROUTE"));
		assert!(
			v0_helper.contains("let_:::core::option::Option<u64>=::core::option::Option::Some(")
		);
		assert!(v0_helper.contains("::pina::__validate_migrate_request_v0("));
		assert_eq!(
			v0_helper
				.matches("<Stateas::pina::MigratableAccount>::validate_current_migration(&bytes)")
				.count(),
			1
		);
		assert!(v0_helper.contains(
			"<ManualStateas::pina::MigratableAccount>::validate_current_migration(&bytes)"
		));
		assert!(v0_helper.contains(
			"<CompactStateas::pina::MigratableAccount>::validate_current_migration(&bytes)"
		));

		// `skip_program_id_check` suppresses the program ID comparison in
		// `process_migrate` and forwards the runtime `program_id` into legacy fallbacks.
		let skipped = migrate_emission(
			&crate_path,
			Primitive::U8,
			&ladder,
			false,
			Some(&budget),
			&program_id,
			true,
			default_shape,
		);
		let skipped_helper = squeezed(&skipped.helper.to_string());
		assert!(skipped_helper.contains("::core::option::Option::None"));
		assert_eq!(
			squeezed(&skipped.prelude.to_string()),
			"Self::__process_migrate_fallback(program_id,accounts,data)"
		);
		assert_eq!(
			squeezed(&skipped.dispatch_direct_prelude.to_string()),
			"Self::__dispatch_migrate_direct::<SHARED_WALK,SHARED_ERROR>(input.into_migrate_input())"
		);
		assert!(skipped_helper.contains("Self::process_migrate(program_id,accounts,data)"));
	}

	#[test]
	fn migration_emission_matches_the_guard_to_the_discriminator_width() {
		// The reserved value is the all-ones value of the enum's own width, so a
		// one-byte guard on a `u16` program never matches and the reserved path
		// is unreachable. Each width must select the helper that tests it.
		let crate_path: Path = syn::parse_quote!(::pina);
		let budget: Expr = syn::parse_quote!(BUDGET);
		let program_id: Expr = syn::parse_quote!(ID);
		let ladder = [ladder_of("State")].map(|path| ::quote::ToTokens::to_token_stream(&path));
		let default_shape = MigrateRouterShape {
			use_parse_instruction: false,
			has_envelope_gate: false,
		};

		for (primitive, expected, expected_disc_bytes) in [
			(Primitive::U8, "::pina::is_migrate_instruction(data)", "1"),
			(
				Primitive::U16,
				"::pina::is_migrate_instruction_u16(data)",
				"2",
			),
			(
				Primitive::U32,
				"::pina::is_migrate_instruction_u32(data)",
				"4",
			),
			(
				Primitive::U64,
				"::pina::is_migrate_instruction_u64(data)",
				"8",
			),
		] {
			let MigrateRoute { helper, .. } = migrate_emission(
				&crate_path,
				primitive,
				&ladder,
				false,
				Some(&budget),
				&program_id,
				false,
				default_shape,
			);
			let helper = squeezed(&helper.to_string());

			assert!(
				helper.contains(expected),
				"`{primitive:?}` must guard with `{expected}`; got: {helper}"
			);
			assert!(
				helper.contains(&format!(",data,{expected_disc_bytes},")),
				"`{primitive:?}` must pass disc_bytes={expected_disc_bytes}; got: {helper}"
			);
			// Exact spelling only: the wider helper names contain the one-byte
			// name as a prefix, so a substring check would pass on the wrong one.
			if !matches!(primitive, Primitive::U8) {
				assert!(
					!helper.contains("is_migrate_instruction("),
					"`{primitive:?}` must use its own width's helper: {helper}"
				);
			}
		}
	}

	#[test]
	fn migration_emission_without_a_budget_disallows_payer_transfers() {
		let crate_path: Path = syn::parse_quote!(::pina);
		let program_id: Expr = syn::parse_quote!(ID);
		let ladder = [ladder_of("State")].map(|path| ::quote::ToTokens::to_token_stream(&path));
		let MigrateRoute { helper, .. } = migrate_emission(
			&crate_path,
			Primitive::U8,
			&ladder,
			false,
			None,
			&program_id,
			false,
			MigrateRouterShape {
				use_parse_instruction: false,
				has_envelope_gate: false,
			},
		);
		let helper = squeezed(&helper.to_string());

		// The ladder still routes, but payer funding requires an explicit budget.
		assert!(
			helper.contains(",1,::core::option::Option::Some(0),VTABLES,)"),
			"helper: {helper}"
		);
		assert!(helper.contains("::pina::__migrate_vtable_for_const::<State>("));
	}

	#[test]
	fn entrypoint_documentation_names_the_enum() {
		// `Self::` is not valid where `nostd_entrypoint!` is invoked at module
		// scope, so the generated guidance must spell out the enum.
		let expanded = expand_with(
			quote!(entrypoint),
			quote!(
				pub enum CounterInstruction {
					Run = 0,
				}
			),
		);

		assert!(
			expanded.contains(
				"nostd_entrypoint!(CounterInstruction::process_instruction,\
				 CounterInstruction::ENTRYPOINT_ACCOUNT_CAPACITY)"
			),
			"the doc must name the enum; got: {expanded}"
		);
		assert!(!expanded.contains("nostd_entrypoint!(Self::process_instruction"));
	}

	#[test]
	fn entrypoint_account_capacity_is_generated_with_its_spare_slot_guard() {
		let expanded = expand_with(
			quote!(entrypoint),
			quote!(
				pub enum CounterInstruction {
					Run = 0,
				}
			),
		);

		assert!(
			expanded.contains("pubconstENTRYPOINT_ACCOUNT_CAPACITY:usize"),
			"expanded: {expanded}"
		);
		assert!(
			expanded.contains("ENTRYPOINT_ACCOUNT_CAPACITYmustleaveaspareslotpast"),
			"the capacity test must guard the spare slot; got: {expanded}"
		);
		assert!(
			expanded.contains("highest+1"),
			"the capacity must add the spare slot; got: {expanded}"
		);
	}

	/// The capacity folds each route's limit, not its declared bound, which
	/// counts a `remaining` slice as a single slot.
	#[test]
	fn entrypoint_account_capacity_folds_route_limits() {
		let expanded = expand_with(
			quote!(entrypoint),
			quote!(
				pub enum CounterInstruction {
					Run = 0,
				}
			),
		);
		let capacity = expanded
			.split("pubconstENTRYPOINT_ACCOUNT_CAPACITY:usize")
			.nth(1)
			.and_then(|rest| rest.split("pubfnprocess_instruction").next())
			.expect("the capacity must be generated");

		assert!(capacity.contains("ACCOUNT_LIMIT"), "capacity: {capacity}");
		assert!(!capacity.contains("ACCOUNT_BOUND"), "capacity: {capacity}");
	}

	/// Every routed enum also gets the dispatch-first router, which picks each
	/// route's account walk from the struct's declared limit and minimum.
	#[test]
	fn dispatch_first_router_is_generated_for_every_route() {
		let expanded = expand_with(
			quote!(entrypoint),
			quote!(
				pub enum CounterInstruction {
					Run = 0,
				}
			),
		);

		assert!(
			expanded.contains("pubfn__dispatch(input:::pina::EntrypointInput,"),
			"expanded: {expanded}"
		);
		assert!(
			expanded.contains("<Tas::pina::ParseAccounts<'a>>::ACCOUNT_LIMIT"),
			"the route must read the struct's limit; got: {expanded}"
		);
		assert!(
			expanded.contains("<Tas::pina::ParseAccounts<'a>>::ACCOUNT_MINIMUM"),
			"the route must read the struct's minimum; got: {expanded}"
		);
		assert!(
			expanded.contains("input.parse_route::<SLOTS,MODE,SHARED_WALK>(&mutslots)"),
			"the route must parse through the input token; got: {expanded}"
		);
		assert!(
			expanded.contains("__result_to_u64::<SHARED_ERROR>("),
			"the route must convert ProcessAccountInfos::process via __result_to_u64; got: {expanded}"
		);
	}

	/// Up to `INLINE_ACCOUNT_ROUTES` routes inline their walks; one more shares
	/// a single copy. Up to `INLINE_ERROR_ROUTES` routes inline error
	/// conversion; larger routers share one cold helper.
	#[test]
	fn router_shares_the_account_walk_past_the_inline_limit() {
		let two = expand_with(
			quote!(entrypoint),
			quote!(
				pub enum CounterInstruction {
					Initialize = 0,
					Increment = 1,
				}
			),
		);
		assert!(
			two.contains("constSHARED_WALK:bool=false;"),
			"expanded: {two}"
		);
		assert!(
			two.contains("constSHARED_ERROR:bool=false;"),
			"expanded: {two}"
		);

		let three = expand_with(
			quote!(entrypoint),
			quote!(
				pub enum CounterInstruction {
					Initialize = 0,
					Increment = 1,
					Close = 2,
				}
			),
		);
		assert!(
			three.contains("constSHARED_WALK:bool=true;"),
			"expanded: {three}"
		);
		assert!(
			three.contains("constSHARED_ERROR:bool=false;"),
			"expanded: {three}"
		);

		let four = expand_with(
			quote!(entrypoint),
			quote!(
				pub enum FourInstruction {
					A = 0,
					B = 1,
					C = 2,
					D = 3,
				}
			),
		);
		assert!(
			four.contains("constSHARED_ERROR:bool=false;"),
			"expanded: {four}"
		);

		let five = expand_with(
			quote!(entrypoint),
			quote!(
				pub enum BigInstruction {
					A = 0,
					B = 1,
					C = 2,
					D = 3,
					E = 4,
				}
			),
		);
		assert!(
			five.contains("constSHARED_ERROR:bool=true;"),
			"expanded: {five}"
		);

		let eight = expand_with(
			quote!(entrypoint),
			quote!(
				pub enum EightInstruction {
					A = 0,
					B = 1,
					C = 2,
					D = 3,
					E = 4,
					F = 5,
					G = 6,
					H = 7,
				}
			),
		);
		assert!(
			eight.contains("discriminator_from_bytes(data)?"),
			"expanded: {eight}"
		);
		assert!(!eight.contains("parse_instruction("), "expanded: {eight}");

		let nine = expand_with(
			quote!(entrypoint),
			quote!(
				pub enum NineInstruction {
					A = 0,
					B = 1,
					C = 2,
					D = 3,
					E = 4,
					F = 5,
					G = 6,
					H = 7,
					I = 8,
				}
			),
		);
		assert!(nine.contains("parse_instruction("), "expanded: {nine}");
		assert!(
			!nine.contains("discriminator_from_bytes(data)?"),
			"expanded: {nine}"
		);

		let gate_args = args(quote!(entrypoint));
		let mut gate_enum = enum_of(quote!(
			pub enum GatedInstruction {
				Run = 0,
			}
		));
		let gated = expand_with_envelope_gate(&gate_args, &mut gate_enum, true)
			.map(|expansion| squeezed(&expansion.implementation.to_string()));
		assert!(
			gated.as_ref().is_ok_and(|tokens| {
				tokens.contains("parse_instruction(")
					&& !tokens.contains("discriminator_from_bytes(data)?")
			}),
			"expanded: {gated:?}"
		);
	}

	#[test]
	fn capacity_values_append_the_migrate_route_slots() {
		let crate_path: Path = syn::parse_quote!(::pina);
		let bounds = vec![quote!(3), quote!(2)];

		let without = capacity_values(&bounds, false, &crate_path)
			.iter()
			.map(ToString::to_string)
			.collect::<Vec<_>>();
		assert_eq!(without, ["3", "2"]);

		let with = capacity_values(&bounds, true, &crate_path)
			.iter()
			.map(|tokens| squeezed(&tokens.to_string()))
			.collect::<Vec<_>>();
		assert_eq!(with, ["3", "2", "::pina::pinocchio::MAX_TX_ACCOUNTS"]);
	}

	#[test]
	fn ladder_resolved_under_this_crate_reports_the_missing_manifest() {
		// The unit-test environment has no manifest in this crate or any
		// ancestor, so `discover_program_dir` finds nothing and the ladder
		// reports the unlocatable-manifest error — the same failure a program
		// whose manifest was deleted entirely would see.
		let args = args(quote!(
			entrypoint,
			migrations(State),
			migrations_max_lamports = 20_000
		));
		let mut item_enum = enum_of(quote!(
			pub enum Instruction {
				Run = 0,
			}
		));
		let error = expand(&args, &mut item_enum).unwrap_err();

		let message = error.to_string();
		assert!(
			message.contains("could not locate Cargo manifest for migration-aware dispatch"),
			"message: {message}"
		);
	}

	#[test]
	fn the_uniqueness_marker_lifts_to_the_crate_root() {
		// `macro_export` puts the name in the crate root namespace, so two
		// opt-ins collide even when they live in different modules.
		let args = args(quote!(entrypoint));
		let mut item_enum = enum_of(quote!(
			pub enum Instruction {
				Run = 0,
			}
		));
		let expansion =
			expand(&args, &mut item_enum).unwrap_or_else(|error| panic!("expansion: {error}"));
		let marker = squeezed(&expansion.uniqueness_marker.to_string());

		assert!(marker.contains("#[macro_export]"), "marker: {marker}");
		assert!(marker.contains("__pina_entrypoint_must_be_unique_per_program"));
	}

	#[test]
	fn capacity_flag_round_trips() {
		let enabled = CapacityTestArg::from_word().unwrap_or_else(|error| panic!("word: {error}"));
		assert!(enabled.is_enabled());

		let disabled =
			CapacityTestArg::from_bool(false).unwrap_or_else(|error| panic!("bool: {error}"));
		assert!(!disabled.is_enabled());
	}

	#[test]
	fn literal_discriminant_value_handles_literals_parens_groups_and_paths() {
		assert_eq!(literal_discriminant_value(&syn::parse_quote!(7)), Some(7));
		assert_eq!(literal_discriminant_value(&syn::parse_quote!((9))), Some(9));
		let grouped = Expr::Group(syn::ExprGroup {
			attrs: Vec::new(),
			group_token: syn::token::Group::default(),
			expr: Box::new(syn::parse_quote!(11)),
		});
		assert_eq!(literal_discriminant_value(&grouped), Some(11));
		assert_eq!(
			literal_discriminant_value(&syn::parse_quote!(CONST_ID)),
			None
		);
	}

	#[test]
	fn migrate_fallback_lives_on_cold_error_arm() {
		let ladder = vec![quote!(State)];
		let default_args = args(quote!(entrypoint));
		assert!(migrate_route_for_args(&default_args, &[], false, false, false).is_none());

		let skip_args = args(quote!(entrypoint, skip_program_id_check));
		let skip_route = migrate_route_for_args(&skip_args, &ladder, false, false, false)
			.expect("non-empty ladder emits migrate route");
		assert!(squeezed(&skip_route.helper.to_string()).contains("::core::option::Option::None"));

		for (has_envelope_gate, multi_route) in [(false, false), (false, true), (true, true)] {
			let parsed_args = args(quote!(entrypoint));
			let mut item_enum = if multi_route {
				enum_of(quote!(
					pub enum Instruction {
						One = 0,
						Two = 1,
						Three = 2,
					}
				))
			} else {
				enum_of(quote!(
					pub enum Instruction {
						Run = 0,
					}
				))
			};
			let expansion = expand_with_resolved_migrations(
				&parsed_args,
				&mut item_enum,
				has_envelope_gate,
				&ladder,
				false,
				&[],
			)
			.expect("expansion failed");
			let rendered = squeezed(&expansion.implementation.to_string());
			assert!(
				rendered.contains("is_migrate_instruction(data)"),
				"missing migrate guard: {rendered}"
			);
			assert!(
				rendered.contains("process_migrate(&ID,accounts,data)"),
				"missing process_migrate call: {rendered}"
			);
			assert!(
				rendered.contains("fn__process_migrate_fallback("),
				"missing process migrate fallback helper: {rendered}"
			);
			assert!(
				rendered.contains("fn__dispatch_migrate_direct<"),
				"missing direct migrate fallback helper: {rendered}"
			);
			assert!(
				rendered.contains("input:::pina::DirectMigrateInput<'a>"),
				"expected DirectMigrateInput parameter: {rendered}"
			);
			assert_eq!(
				rendered.contains("Self::__process_migrate_fallback(accounts,data,err)"),
				has_envelope_gate,
				"unexpected process fallback call: {rendered}"
			);
			assert_eq!(
				rendered.contains(
					"Self::__dispatch_migrate_direct::<SHARED_WALK,SHARED_ERROR>(input.into_migrate_input(),err)"
				),
				has_envelope_gate,
				"unexpected direct dispatch fallback call: {rendered}"
			);
			if has_envelope_gate {
				assert!(
					rendered.contains("discriminator_from_bytes(data){::core::result::Result::Ok"),
					"envelope-gated router should route Migrate from Err arm: {rendered}"
				);
				assert!(
					rendered.contains("__log_remap_custom_error(code)"),
					"envelope-gated router should preserve custom error remapping: {rendered}"
				);
			}
		}
	}

	#[test]
	fn resolve_migration_ladder_returns_all_v0_for_explicit_and_derived_ladders() {
		let enum_ident: Ident = syn::parse_quote!(Instruction);
		let verify = |_ident: &Ident, ladder: &[Path]| {
			assert_eq!(ladder.len(), 2);
			Ok(true)
		};
		let derive = |_ident: &Ident| Ok((vec![syn::parse_quote!(State)], false));

		let explicit_args = args(quote!(entrypoint, migrations(State, Vault)));
		let (explicit_tokens, explicit_all_v0) =
			resolve_migration_ladder_with(&explicit_args, &enum_ident, verify, derive)
				.expect("explicit ladder succeeds");
		assert_eq!(explicit_tokens.len(), 2);
		assert!(explicit_all_v0);

		let derived_args = args(quote!(entrypoint));
		let (derived_tokens, derived_all_v0) =
			resolve_migration_ladder_with(&derived_args, &enum_ident, verify, derive)
				.expect("derived ladder succeeds");
		assert_eq!(derived_tokens.len(), 1);
		assert!(!derived_all_v0);
	}

	fn ladder_of(name: &str) -> Path {
		syn::parse_str(name).unwrap_or_else(|error| panic!("test ladder path: {error}"))
	}

	fn make_enum_with_routes(count: usize, hot_count: usize, step: u64) -> ItemEnum {
		let variants = (0..count).map(|i| {
			let ident = quote::format_ident!("Route{i}");
			let disc = Literal::u64_unsuffixed(i as u64 * step);
			if i < hot_count {
				quote!(#[pina(hot)] #ident = #disc)
			} else {
				quote!(#ident = #disc)
			}
		});
		enum_of(quote! {
			pub enum ManyInstruction {
				#(#variants),*
			}
		})
	}

	#[test]
	fn auto_dispatch_threshold_20_stays_inline_and_21_switches_to_dense_table() {
		let args_auto = args(quote!(entrypoint, capacity_test = false));

		let mut enum_20 = make_enum_with_routes(20, 1, 1);
		let exp_20 = expand(&args_auto, &mut enum_20).expect("20 routes must expand");
		let s20 = squeezed(&exp_20.implementation.to_string());
		assert!(
			!s20.contains("__lookup_table_route"),
			"20 routes must stay inline"
		);
		// `#[pina(hot)]` must be stripped even in inline mode.
		assert!(
			enum_20
				.variants
				.iter()
				.all(|v| !v.attrs.iter().any(|a| a.path().is_ident("pina")))
		);

		let mut enum_21 = make_enum_with_routes(21, 2, 1);
		let exp_21 = expand(&args_auto, &mut enum_21).expect("21 routes must expand");
		let s21 = squeezed(&exp_21.implementation.to_string());
		assert!(s21.contains("fn__lookup_table_route("));
		// Cold routes 2..=20 are contiguous -> `__lookup_contiguous_route`.
		assert!(s21.contains("__lookup_contiguous_route("));
		assert!(s21.contains("__dispatch_direct_table::"));
		assert!(s21.contains("__dispatch_legacy_table::"));
		assert!(s21.contains("__dispatch_slice_table::"));
		assert!(
			enum_21
				.variants
				.iter()
				.all(|v| !v.attrs.iter().any(|a| a.path().is_ident("pina")))
		);

		// A gap inside a dense span with a non-zero base (`10, 12, 13`) emits
		// `__lookup_dense_route` with `__PINA_INDEX` indexed by `disc - min_val`.
		let args_table = args(quote!(
			entrypoint,
			dispatch = "table",
			capacity_test = false
		));
		let mut gapped = enum_of(quote! {
			pub enum GappedDense {
				First = 10,
				Second = 12,
				Third = 13,
			}
		});
		let s_gapped = squeezed(
			&expand(&args_table, &mut gapped)
				.unwrap()
				.implementation
				.to_string(),
		);
		assert!(s_gapped.contains("__lookup_dense_route(disc,10,"));
		assert!(s_gapped.contains("static__PINA_INDEX:[u8;4]=[0,255,1,2];"));

		// Boundary of dense vs sparse-sorted (`span < 2 * len`):
		// - `len = 3, span = 5` (`10, 11, 15`): `5 < 2 * 3` (true) vs `5 < 2 + 3` (false) -> dense.
		// - `len = 3, span = 6` (`10, 11, 16`): `6 < 2 * 3` (false) vs `6 <= 6` / `||` -> sparse sorted.
		let mut dense_boundary = enum_of(quote! {
			pub enum DenseBoundary {
				First = 10,
				Second = 11,
				Third = 15,
			}
		});
		let s_dense_boundary = squeezed(
			&expand(&args_table, &mut dense_boundary)
				.unwrap()
				.implementation
				.to_string(),
		);
		assert!(s_dense_boundary.contains("__lookup_dense_route("));

		let mut sparse_boundary = enum_of(quote! {
			pub enum SparseBoundary {
				First = 10,
				Second = 11,
				Third = 16,
			}
		});
		let s_sparse_boundary = squeezed(
			&expand(&args_table, &mut sparse_boundary)
				.unwrap()
				.implementation
				.to_string(),
		);
		assert!(s_sparse_boundary.contains("__lookup_sparse_sorted_route("));

		// Non-macro variant attributes survive while `#[dispatch]` and `#[pina]` are stripped.
		let mut attr_enum = enum_of(quote! {
			pub enum AttrRetention {
				#[doc = "kept variant doc"]
				#[dispatch(accounts = CustomRoute)]
				#[pina(hot)]
				Alpha = 0,
				Beta = 1,
			}
		});
		expand(&args_table, &mut attr_enum).expect("attr retention enum must expand");
		let alpha_attrs = &attr_enum.variants[0].attrs;
		assert!(alpha_attrs.iter().any(|a| a.path().is_ident("doc")));
		assert!(!alpha_attrs.iter().any(|a| a.path().is_ident("dispatch")));
		assert!(!alpha_attrs.iter().any(|a| a.path().is_ident("pina")));

		// Explicit `dispatch = "inline"` overrides threshold on 21 routes.
		let args_inline = args(quote!(
			entrypoint,
			dispatch = "inline",
			capacity_test = false
		));
		let mut enum_21_inline = make_enum_with_routes(21, 0, 1);
		let exp_21_inline =
			expand(&args_inline, &mut enum_21_inline).expect("21 inline routes must expand");
		assert!(
			!squeezed(&exp_21_inline.implementation.to_string()).contains("__lookup_table_route")
		);
	}

	#[test]
	fn table_dispatch_emits_sparse_sorted_and_sparse_unsorted_across_widths() {
		// Sparse sorted (span > 255) on u16/u32/u64.
		for primitive in [quote!(u16), quote!(u32), quote!(u64)] {
			let a = args(quote!(
				entrypoint,
				primitive = #primitive,
				dispatch = "table",
				capacity_test = false
			));
			let mut e = enum_of(quote! {
				pub enum SparseLit {
					First = 500,
					Second = 10,
					Third = 1000,
				}
			});
			let expanded = squeezed(&expand(&a, &mut e).unwrap().implementation.to_string());
			assert!(
				expanded.contains("__lookup_sparse_sorted_route("),
				"expected sparse sorted for {primitive}: {expanded}"
			);
			assert!(expanded.contains("static__PINA_DISCS:[u64;3]=[10,500,1000];"));
		}

		// Sparse unsorted (non-literal const expression).
		let a = args(quote!(
			entrypoint,
			primitive = u8,
			dispatch = "table",
			capacity_test = false
		));
		let mut e = enum_of(quote! {
			pub enum ConstDisc {
				Alpha = CONST_A,
				Beta = 2,
			}
		});
		let expanded = squeezed(&expand(&a, &mut e).unwrap().implementation.to_string());
		assert!(
			expanded.contains("__lookup_sparse_unsorted_route("),
			"expected sparse unsorted: {expanded}"
		);
		assert!(expanded.contains("ConstDisc::Alphaasu8asu64"));
	}

	#[test]
	fn table_dispatch_handles_hot_limits_all_hot_envelope_gate_and_migrations() {
		// Exactly `MAX_HOT_ROUTES` (4) hot routes in table mode succeeds, while 5 fails.
		let a_table = args(quote!(
			entrypoint,
			dispatch = "table",
			capacity_test = false
		));
		let mut four_hot = make_enum_with_routes(6, 4, 1);
		assert!(expand(&a_table, &mut four_hot).is_ok());

		let mut too_many = make_enum_with_routes(6, 5, 1);
		let err = expand(&a_table, &mut too_many).unwrap_err();
		assert!(err.to_string().contains("at most 4 variants"));

		// Duplicate #[pina(hot)] fails.
		let mut dup_hot = enum_of(quote! {
			pub enum DupHot {
				#[pina(hot)]
				#[pina(hot)]
				Run = 0,
			}
		});
		assert!(
			expand(&a_table, &mut dup_hot)
				.unwrap_err()
				.to_string()
				.contains("duplicate `#[pina(hot)]`")
		);

		// Empty #[pina()] fails.
		let mut empty_pina = enum_of(quote! {
			pub enum EmptyPina {
				#[pina()]
				Run = 0,
			}
		});
		assert!(
			expand(&a_table, &mut empty_pina)
				.unwrap_err()
				.to_string()
				.contains("empty `#[pina(...)]`")
		);

		// Unknown #[pina(foo)] fails.
		let mut unknown_pina = enum_of(quote! {
			pub enum UnknownPina {
				#[pina(cold)]
				Run = 0,
			}
		});
		assert!(
			expand(&a_table, &mut unknown_pina)
				.unwrap_err()
				.to_string()
				.contains("unknown `#[pina(...)]`")
		);

		// All variants hot in table mode omits __lookup_table_route cleanly.
		let mut all_hot = make_enum_with_routes(2, 2, 1);
		let exp_all_hot = squeezed(
			&expand(&a_table, &mut all_hot)
				.unwrap()
				.implementation
				.to_string(),
		);
		assert!(!exp_all_hot.contains("fn__lookup_table_route("));

		// Envelope gate + migrations + hot/cold/all-hot combinations in table mode.
		let ladder = vec![quote!(State)];
		let enveloped = [(0_u64, syn::parse_quote!(Route0Instruction))];
		let a_mig = args(quote!(
			entrypoint,
			dispatch = "table",
			inline = "hint",
			skip_program_id_check,
			capacity_test = false
		));

		// (has_envelope_gate, hot_count, with_migrations)
		for (gate, hot_count, with_mig) in [
			(true, 0, false),
			(true, 1, false),
			(true, 2, false),
			(true, 0, true),
			(true, 1, true),
			(false, 0, true),
			(false, 1, true),
		] {
			let mut e = make_enum_with_routes(2, hot_count, 1);
			let migs = if with_mig { ladder.as_slice() } else { &[] };
			let exp = expand_with_resolved_migrations(&a_mig, &mut e, gate, migs, true, &enveloped)
				.unwrap();
			let rendered = squeezed(&exp.implementation.to_string());
			assert!(rendered.contains("pubfn__dispatch_direct<'a>("));
			assert_eq!(
				rendered.contains("constSHARED_WALK:bool="),
				hot_count > 0 || with_mig,
				"shared consts mismatch for (gate={gate}, hot={hot_count}, mig={with_mig}): {rendered}"
			);
			let has_cold = hot_count < 2;
			assert_eq!(
				rendered.contains("__dispatch_slice_table::"),
				has_cold,
				"process table dispatch mismatch for (gate={gate}, hot={hot_count}, mig={with_mig}): {rendered}"
			);
			assert_eq!(
				rendered.contains("__dispatch_direct_table::"),
				has_cold,
				"direct table dispatch mismatch for (gate={gate}, hot={hot_count}, mig={with_mig}): {rendered}"
			);
		}
	}
}
