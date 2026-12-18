//! Pina's lint catalog.
//!
//! Every lint is public and importable:
//!
//! ```rust,ignore
//! use pina_lints::lints::require_program_check_before_cpi::{
//!     REQUIRE_PROGRAM_CHECK_BEFORE_CPI, RequireProgramCheckBeforeCpi,
//! };
//! ```
//!
//! The lints are registered together by [`crate::register_all_lints`].

pub mod deny_account_borrows_across_cpi;
pub mod deny_unused_account_borrow_guards;
pub(crate) mod mir_analysis;
pub mod require_bounded_remaining_accounts;
pub mod require_canonical_bump_before_pda_write;
pub mod require_post_cpi_balance_reload;
pub mod require_program_check_before_cpi;
pub mod require_sysvar_assert_before_sysvar_use;
