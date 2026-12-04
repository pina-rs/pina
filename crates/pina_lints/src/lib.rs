//! Pina's official security lints.
//!
//! This crate is Pina's self-contained replacement for the Dylint lint setup:
//! every security, performance, and IDL lint that Pina ships lives here, is
//! importable from one place, and is registered by a single
//! [`register_all_lints`] entry point.
//!
//! # Structure
//!
//! The crate mirrors the Dylint library structure:
//!
//! - Each lint lives in its own module under [`lints`] and declares itself with
//!   the Dylint-style [`declare_late_lint!`] or [`declare_pre_expansion_lint!`]
//!   macros.
//! - Unlike Dylint, the lints are compiled into the crate instead of being
//!   distributed as separate cdylib packages. The crate still builds as a
//!   cdylib and exports the Dylint-compatible `register_lints` symbol, so any
//!   Dylint driver can load it as a single "pina" library.
//! - The bundled `pina_lint_driver` binary is a `rustc` wrapper that registers
//!   every lint in this crate without dynamic loading, so `pina lint` needs no
//!   external lint tooling.
//!
//! # Importing lints
//!
//! Every lint constant and pass is public:
//!
//! ```rust,ignore
//! use pina_lints::lints::require_consistent_token_program;
//! ```
//!
//! The full catalog is available through [`LINTS`] for tooling that wants to
//! validate lint names or default levels.
//!
//! # Configuration
//!
//! Lint levels are configured in the project's `pina.toml` under the `[lints]`
//! table. The Pina CLI reads that table and passes the result to
//! `pina_lint_driver` through the `PINA_LINT_LEVELS` environment variable; the
//! driver forwards the levels to `rustc` as `--allow`, `--warn`, or `--deny`
//! arguments.

// The lint passes and driver link against the Rust compiler's unstable
// `rustc_private` crates. Enabling that requires nightly features, so the
// workspace-wide `unstable_features = "deny"` lint is waived for this crate.
#![feature(rustc_private)]
#![feature(coverage_attribute)]
#![allow(unstable_features)]
#![allow(clippy::useless_attribute)]

// Linking against `librustc_driver` makes the Rust compiler crates resolved
// through the single driver dylib, which is how rustc_private consumers share
// one copy of the compiler state.
extern crate rustc_driver;
extern crate rustc_lint;
extern crate rustc_session;

pub(crate) mod collisions;
mod diagnostics;
pub mod lints;
mod macros;
pub mod shared;

pub use paste;

/// Version of the `pina_lints` driver/library protocol.
///
/// A driver refuses to load a library whose version differs from its own.
pub const PINA_LINTS_VERSION: &str = "1";

/// Dylint protocol version.
///
/// `dylint_version` is kept for compatibility so a Dylint driver can load this
/// crate's cdylib like any other Dylint library.
pub const DYLINT_VERSION: &str = "0.1.0";

/// Every lint in this crate, in catalog (alphabetical) order.
pub static LINTS: &[&rustc_lint::Lint] = &[
	lints::deny_account_borrows_across_cpi::DENY_ACCOUNT_BORROWS_ACROSS_CPI,
	lints::deny_closing_stateful_pq_account::DENY_CLOSING_STATEFUL_PQ_ACCOUNT,
	lints::deny_colliding_account_discriminators::DENY_COLLIDING_ACCOUNT_DISCRIMINATORS,
	lints::deny_heap_allocations_in_onchain_instruction_handlers::DENY_HEAP_ALLOCATIONS_IN_ONCHAIN_INSTRUCTION_HANDLERS,
	lints::deny_readonly_account_copy_escalation::DENY_READONLY_ACCOUNT_COPY_ESCALATION,
	lints::deny_unchecked_remaining_mut::DENY_UNCHECKED_REMAINING_MUT,
	lints::deny_unused_account_borrow_guards::DENY_UNUSED_ACCOUNT_BORROW_GUARDS,
	lints::require_bounded_remaining_accounts::REQUIRE_BOUNDED_REMAINING_ACCOUNTS,
	lints::require_canonical_bump_before_pda_write::REQUIRE_CANONICAL_BUMP_BEFORE_PDA_WRITE,
	lints::require_canonical_instruction_dispatch_for_idl::REQUIRE_CANONICAL_INSTRUCTION_DISPATCH_FOR_IDL,
	lints::require_checked_asset_arithmetic::REQUIRE_CHECKED_ASSET_ARITHMETIC,
	lints::require_consistent_token_program::REQUIRE_CONSISTENT_TOKEN_PROGRAM,
	lints::require_explicit_discriminators_and_seed_namespaces::REQUIRE_EXPLICIT_DISCRIMINATORS_AND_SEED_NAMESPACES,
	lints::require_explicit_token_2022_extension_policy::REQUIRE_EXPLICIT_TOKEN_2022_EXTENSION_POLICY,
	lints::require_guarded_full_balance_drain::REQUIRE_GUARDED_FULL_BALANCE_DRAIN,
	lints::require_idl_root_to_define_one_program_id::REQUIRE_IDL_ROOT_TO_DEFINE_ONE_PROGRAM_ID,
	lints::require_post_cpi_balance_reload::REQUIRE_POST_CPI_BALANCE_RELOAD,
	lints::require_program_check_before_cpi::REQUIRE_PROGRAM_CHECK_BEFORE_CPI,
	lints::require_reason_for_duplicate_remaining_accounts::REQUIRE_REASON_FOR_DUPLICATE_REMAINING_ACCOUNTS,
	lints::require_stack_height_for_sysvar_auth::REQUIRE_STACK_HEIGHT_FOR_SYSVAR_AUTH,
	lints::require_sysvar_assert_before_sysvar_use::REQUIRE_SYSVAR_ASSERT_BEFORE_SYSVAR_USE,
	lints::require_type_assert_before_zero_copy_cast::REQUIRE_TYPE_ASSERT_BEFORE_ZERO_COPY_CAST,
	lints::require_writable_before_account_resize::REQUIRE_WRITABLE_BEFORE_ACCOUNT_RESIZE,
	lints::require_zeroed_before_close::REQUIRE_ZEROED_BEFORE_CLOSE,
	lints::warn_large_zc_stack_copy::WARN_LARGE_ZC_STACK_COPY,
	lints::warn_on_curve_signer_assumption::WARN_ON_CURVE_SIGNER_ASSUMPTION,
	lints::warn_unversioned_ec_signature_verify::WARN_UNVERSIONED_EC_SIGNATURE_VERIFY,
];

/// Names of every lint in this crate, in catalog (alphabetical) order.
pub const LINT_NAMES: &[&str] = &[
	"deny_account_borrows_across_cpi",
	"deny_closing_stateful_pq_account",
	"deny_colliding_account_discriminators",
	"deny_heap_allocations_in_onchain_instruction_handlers",
	"deny_readonly_account_copy_escalation",
	"deny_unchecked_remaining_mut",
	"deny_unused_account_borrow_guards",
	"require_bounded_remaining_accounts",
	"require_canonical_bump_before_pda_write",
	"require_canonical_instruction_dispatch_for_idl",
	"require_checked_asset_arithmetic",
	"require_consistent_token_program",
	"require_explicit_discriminators_and_seed_namespaces",
	"require_explicit_token_2022_extension_policy",
	"require_guarded_full_balance_drain",
	"require_idl_root_to_define_one_program_id",
	"require_post_cpi_balance_reload",
	"require_program_check_before_cpi",
	"require_reason_for_duplicate_remaining_accounts",
	"require_stack_height_for_sysvar_auth",
	"require_sysvar_assert_before_sysvar_use",
	"require_type_assert_before_zero_copy_cast",
	"require_writable_before_account_resize",
	"require_zeroed_before_close",
	"warn_large_zc_stack_copy",
	"warn_on_curve_signer_assumption",
	"warn_unversioned_ec_signature_verify",
];

/// A catalog entry described with plain Rust types.
///
/// Unlike [`LINTS`], this type is usable without `rustc_private`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LintInfo {
	/// The lint's registered name.
	pub name: &'static str,
	/// The lint's default level.
	pub default_level: &'static str,
	/// The lint's description.
	pub desc: &'static str,
}

/// Iterate the lint catalog with plain Rust types, in catalog order.
#[must_use = "iterate the catalog to inspect the registered lints"]
pub fn catalog() -> impl Iterator<Item = LintInfo> {
	LINT_NAMES.iter().zip(LINTS).map(|(name, lint)| {
		LintInfo {
			name,
			default_level: lint.default_level.as_str(),
			desc: lint.desc,
		}
	})
}

/// Register every Pina lint with the given lint store.
///
/// This is the single entry point used by the bundled `pina_lint_driver` and by
/// the Dylint-compatible [`register_lints`] symbol.
pub fn register_all_lints(_sess: &rustc_session::Session, lint_store: &mut rustc_lint::LintStore) {
	for name in LINT_NAMES {
		register_one_lint(name, lint_store);
	}
}

/// Register the named subset of Pina lints with the given lint store.
///
/// Unknown names are ignored; callers that need validation should check the
/// names against [`LINT_NAMES`] first. The bundled driver uses this to lint
/// with a single lint when `PINA_LINT_ONLY` is set.
pub fn register_selected_lints(
	_sess: &rustc_session::Session,
	lint_store: &mut rustc_lint::LintStore,
	names: &[&str],
) {
	for name in names {
		register_one_lint(name, lint_store);
	}
}

/// Register one lint and its pass; unknown names are ignored.
fn register_one_lint(name: &str, lint_store: &mut rustc_lint::LintStore) {
	match name {
		"deny_account_borrows_across_cpi" => {
			lint_store.register_lints(&[
				lints::deny_account_borrows_across_cpi::DENY_ACCOUNT_BORROWS_ACROSS_CPI,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(lints::deny_account_borrows_across_cpi::DenyAccountBorrowsAcrossCpi)
			}));
		}
		"deny_closing_stateful_pq_account" => {
			lint_store.register_lints(&[
				lints::deny_closing_stateful_pq_account::DENY_CLOSING_STATEFUL_PQ_ACCOUNT,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(
					lints::deny_closing_stateful_pq_account::DenyClosingStatefulPqAccount::default(
					),
				)
			}));
		}
		"deny_colliding_account_discriminators" => {
			lint_store.register_lints(&[
				lints::deny_colliding_account_discriminators::DENY_COLLIDING_ACCOUNT_DISCRIMINATORS,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(
					lints::deny_colliding_account_discriminators::DenyCollidingAccountDiscriminators::default(),
				)
			}));
		}
		"deny_heap_allocations_in_onchain_instruction_handlers" => {
			lint_store.register_lints(&[
				lints::deny_heap_allocations_in_onchain_instruction_handlers::DENY_HEAP_ALLOCATIONS_IN_ONCHAIN_INSTRUCTION_HANDLERS,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(
					lints::deny_heap_allocations_in_onchain_instruction_handlers::DenyHeapAllocationsInOnchainInstructionHandlers,
				)
			}));
		}
		"deny_readonly_account_copy_escalation" => {
			lint_store.register_lints(&[
				lints::deny_readonly_account_copy_escalation::DENY_READONLY_ACCOUNT_COPY_ESCALATION,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(
					lints::deny_readonly_account_copy_escalation::DenyReadonlyAccountCopyEscalation,
				)
			}));
		}
		"deny_unchecked_remaining_mut" => {
			lint_store.register_lints(&[
				lints::deny_unchecked_remaining_mut::DENY_UNCHECKED_REMAINING_MUT,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(lints::deny_unchecked_remaining_mut::DenyUncheckedRemainingMut)
			}));
		}
		"deny_unused_account_borrow_guards" => {
			lint_store.register_lints(&[
				lints::deny_unused_account_borrow_guards::DENY_UNUSED_ACCOUNT_BORROW_GUARDS,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(lints::deny_unused_account_borrow_guards::DenyUnusedAccountBorrowGuards)
			}));
		}
		"require_bounded_remaining_accounts" => {
			lint_store.register_lints(&[
				lints::require_bounded_remaining_accounts::REQUIRE_BOUNDED_REMAINING_ACCOUNTS,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(lints::require_bounded_remaining_accounts::RequireBoundedRemainingAccounts)
			}));
		}
		"require_canonical_bump_before_pda_write" => {
			lint_store.register_lints(&[
				lints::require_canonical_bump_before_pda_write::REQUIRE_CANONICAL_BUMP_BEFORE_PDA_WRITE,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(
					lints::require_canonical_bump_before_pda_write::RequireCanonicalBumpBeforePdaWrite,
				)
			}));
		}
		"require_canonical_instruction_dispatch_for_idl" => {
			lint_store.register_lints(&[
				lints::require_canonical_instruction_dispatch_for_idl::REQUIRE_CANONICAL_INSTRUCTION_DISPATCH_FOR_IDL,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(
					lints::require_canonical_instruction_dispatch_for_idl::RequireCanonicalInstructionDispatchForIdl,
				)
			}));
		}
		"require_checked_asset_arithmetic" => {
			lint_store.register_lints(&[
				lints::require_checked_asset_arithmetic::REQUIRE_CHECKED_ASSET_ARITHMETIC,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(lints::require_checked_asset_arithmetic::RequireCheckedAssetArithmetic)
			}));
		}
		"require_consistent_token_program" => {
			lint_store.register_lints(&[
				lints::require_consistent_token_program::REQUIRE_CONSISTENT_TOKEN_PROGRAM,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(lints::require_consistent_token_program::RequireConsistentTokenProgram)
			}));
		}
		"require_explicit_discriminators_and_seed_namespaces" => {
			lint_store.register_lints(&[
				lints::require_explicit_discriminators_and_seed_namespaces::REQUIRE_EXPLICIT_DISCRIMINATORS_AND_SEED_NAMESPACES,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(
					lints::require_explicit_discriminators_and_seed_namespaces::RequireExplicitDiscriminatorsAndSeedNamespaces,
				)
			}));
		}
		"require_explicit_token_2022_extension_policy" => {
			lint_store.register_lints(&[
				lints::require_explicit_token_2022_extension_policy::REQUIRE_EXPLICIT_TOKEN_2022_EXTENSION_POLICY,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(
					lints::require_explicit_token_2022_extension_policy::RequireExplicitToken2022ExtensionPolicy,
				)
			}));
		}
		"require_guarded_full_balance_drain" => {
			lint_store.register_lints(&[
				lints::require_guarded_full_balance_drain::REQUIRE_GUARDED_FULL_BALANCE_DRAIN,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(lints::require_guarded_full_balance_drain::RequireGuardedFullBalanceDrain)
			}));
		}
		"require_idl_root_to_define_one_program_id" => {
			lint_store.register_lints(&[
				lints::require_idl_root_to_define_one_program_id::REQUIRE_IDL_ROOT_TO_DEFINE_ONE_PROGRAM_ID,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(
					lints::require_idl_root_to_define_one_program_id::RequireIdlRootToDefineOneProgramId,
				)
			}));
		}
		"require_post_cpi_balance_reload" => {
			lint_store.register_lints(&[
				lints::require_post_cpi_balance_reload::REQUIRE_POST_CPI_BALANCE_RELOAD,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(lints::require_post_cpi_balance_reload::RequirePostCpiBalanceReload)
			}));
		}
		"require_program_check_before_cpi" => {
			lint_store.register_lints(&[
				lints::require_program_check_before_cpi::REQUIRE_PROGRAM_CHECK_BEFORE_CPI,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(lints::require_program_check_before_cpi::RequireProgramCheckBeforeCpi)
			}));
		}
		"require_reason_for_duplicate_remaining_accounts" => {
			lint_store.register_lints(&[
				lints::require_reason_for_duplicate_remaining_accounts::REQUIRE_REASON_FOR_DUPLICATE_REMAINING_ACCOUNTS,
			]);
			lint_store.register_pre_expansion_lint_pass(Box::new(|| {
				Box::new(
					lints::require_reason_for_duplicate_remaining_accounts::RequireReasonForDuplicateRemainingAccounts,
				)
			}));
		}
		"require_stack_height_for_sysvar_auth" => {
			lint_store.register_lints(&[
				lints::require_stack_height_for_sysvar_auth::REQUIRE_STACK_HEIGHT_FOR_SYSVAR_AUTH,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(
					lints::require_stack_height_for_sysvar_auth::RequireStackHeightForSysvarAuth,
				)
			}));
		}
		"require_sysvar_assert_before_sysvar_use" => {
			lint_store.register_lints(&[
				lints::require_sysvar_assert_before_sysvar_use::REQUIRE_SYSVAR_ASSERT_BEFORE_SYSVAR_USE,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(
					lints::require_sysvar_assert_before_sysvar_use::RequireSysvarAssertBeforeSysvarUse,
				)
			}));
		}
		"require_type_assert_before_zero_copy_cast" => {
			lint_store.register_lints(&[
				lints::require_type_assert_before_zero_copy_cast::REQUIRE_TYPE_ASSERT_BEFORE_ZERO_COPY_CAST,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(
					lints::require_type_assert_before_zero_copy_cast::RequireTypeAssertBeforeZeroCopyCast,
				)
			}));
		}
		"require_writable_before_account_resize" => {
			lint_store.register_lints(&[
				lints::require_writable_before_account_resize::REQUIRE_WRITABLE_BEFORE_ACCOUNT_RESIZE,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(
					lints::require_writable_before_account_resize::RequireWritableBeforeAccountResize,
				)
			}));
		}
		"require_zeroed_before_close" => {
			lint_store
				.register_lints(&[lints::require_zeroed_before_close::REQUIRE_ZEROED_BEFORE_CLOSE]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(lints::require_zeroed_before_close::RequireZeroedBeforeClose)
			}));
		}
		"warn_large_zc_stack_copy" => {
			lint_store.register_lints(&[lints::warn_large_zc_stack_copy::WARN_LARGE_ZC_STACK_COPY]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(lints::warn_large_zc_stack_copy::WarnLargeZcStackCopy)
			}));
		}
		"warn_on_curve_signer_assumption" => {
			lint_store.register_lints(&[
				lints::warn_on_curve_signer_assumption::WARN_ON_CURVE_SIGNER_ASSUMPTION,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(lints::warn_on_curve_signer_assumption::WarnOnCurveSignerAssumption)
			}));
		}
		"warn_unversioned_ec_signature_verify" => {
			lint_store.register_lints(&[
				lints::warn_unversioned_ec_signature_verify::WARN_UNVERSIONED_EC_SIGNATURE_VERIFY,
			]);
			lint_store.register_late_lint_pass(Box::new(|_| {
				Box::new(
					lints::warn_unversioned_ec_signature_verify::WarnUnversionedEcSignatureVerify,
				)
			}));
		}
		_ => {}
	}
}

/// Dylint-compatible registration symbol.
///
/// A Dylint driver (or any other driver that understands Dylint libraries)
/// loads the cdylib built from this crate and calls this symbol. The bundled
/// `pina_lint_driver` instead calls [`register_all_lints`] directly.
#[unsafe(no_mangle)]
pub fn register_lints(sess: &rustc_session::Session, lint_store: &mut rustc_lint::LintStore) {
	register_all_lints(sess, lint_store);
}

/// Protocol version symbol checked by `pina_lint_driver` and compatible tools.
#[unsafe(no_mangle)]
pub extern "C" fn pina_lints_version() -> *mut std::os::raw::c_char {
	std::ffi::CString::new(PINA_LINTS_VERSION)
		.unwrap_or_else(|error| panic!("protocol version contains no interior NUL bytes: {error}"))
		.into_raw()
}

/// Dylint protocol version symbol kept for Dylint driver compatibility.
#[unsafe(no_mangle)]
pub extern "C" fn dylint_version() -> *mut std::os::raw::c_char {
	std::ffi::CString::new(DYLINT_VERSION)
		.unwrap_or_else(|error| panic!("protocol version contains no interior NUL bytes: {error}"))
		.into_raw()
}
