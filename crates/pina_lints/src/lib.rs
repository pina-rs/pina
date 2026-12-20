//! <!-- {=cratePinaLintsOverview|trim|linePrefix:"//! ":true} -->
//! `pina_lints` implements Pina's 7 compiler security lints (6 MIR dataflow lints and 1 HIR guard-binding lint) and the `pina_lint_driver` binary executed by `pina lint`. The driver links the catalog directly into one rustc wrapper to prove CFG- and dataflow-level invariants — borrow-guard leaks across CPIs, unused borrow-guard bindings, dynamic CPI target authentication, post-CPI balance reloads, bounded remaining accounts, canonical PDA bumps, and raw sysvar checks — complementing Pina's stable-Rust capability types and Clippy defaults.<!-- {/cratePinaLintsOverview} -->
//!
//! # Structure
//!
//! - Each lint lives in its own module under [`lints`], declares itself with
//!   [`declare_late_lint!`], and is registered centrally by
//!   [`register_all_lints`].
//! - Deep control-flow and dataflow lints share the MIR analysis engine in
//!   `lints::mir_analysis`.
//! - The bundled `pina_lint_driver` binary is a `rustc` wrapper that registers
//!   every lint statically without dynamic loading, so `pina lint` needs no
//!   external lint tooling.
//!
//! # Importing lints
//!
//! Every lint constant and pass is public:
//!
//! ```rust,ignore
//! use pina_lints::lints::require_program_check_before_cpi;
//! ```
//!
//! The full catalog is available through [`LINTS`] and [`LINT_NAMES`] for
//! tooling that validates lint names or default levels.
//!
//! # Configuration
//!
//! Lint levels are configured in the project's `pina.toml` under the `[lints]`
//! table. The Pina CLI reads that table and passes the result to
//! `pina_lint_driver` through `PINA_LINT_LEVELS`; the driver forwards the
//! levels to `rustc` as `--allow`, `--warn`, or `--deny` arguments.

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

mod diagnostics;
pub mod lints;
mod macros;
pub mod shared;

pub use paste;

/// Every lint in this crate, in catalog (alphabetical) order.
pub static LINTS: &[&rustc_lint::Lint] = &[
	lints::deny_account_borrows_across_cpi::DENY_ACCOUNT_BORROWS_ACROSS_CPI,
	lints::deny_unused_account_borrow_guards::DENY_UNUSED_ACCOUNT_BORROW_GUARDS,
	lints::require_bounded_remaining_accounts::REQUIRE_BOUNDED_REMAINING_ACCOUNTS,
	lints::require_canonical_bump_before_pda_write::REQUIRE_CANONICAL_BUMP_BEFORE_PDA_WRITE,
	lints::require_post_cpi_balance_reload::REQUIRE_POST_CPI_BALANCE_RELOAD,
	lints::require_program_check_before_cpi::REQUIRE_PROGRAM_CHECK_BEFORE_CPI,
	lints::require_sysvar_assert_before_sysvar_use::REQUIRE_SYSVAR_ASSERT_BEFORE_SYSVAR_USE,
];

/// Names of every lint in this crate, in catalog (alphabetical) order.
pub const LINT_NAMES: &[&str] = &[
	"deny_account_borrows_across_cpi",
	"deny_unused_account_borrow_guards",
	"require_bounded_remaining_accounts",
	"require_canonical_bump_before_pda_write",
	"require_post_cpi_balance_reload",
	"require_program_check_before_cpi",
	"require_sysvar_assert_before_sysvar_use",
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
/// This is the single entry point used by the bundled `pina_lint_driver`.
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
		_ => {}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn catalog_matches_lint_names_and_statics() {
		let entries: Vec<LintInfo> = catalog().collect();
		assert_eq!(entries.len(), LINT_NAMES.len());
		assert_eq!(entries.len(), LINTS.len());
		assert_eq!(entries.len(), 7);
		for ((entry, &expected_name), &lint) in entries.iter().zip(LINT_NAMES).zip(LINTS) {
			assert_eq!(entry.name, expected_name);
			assert_eq!(entry.default_level, lint.default_level.as_str());
			assert_eq!(entry.desc, lint.desc);
			assert!(!entry.desc.is_empty());
		}
	}
}
