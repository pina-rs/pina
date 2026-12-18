---
pina_lints: breaking
pina_cli: feat
pina_skill: patch
---

# Shared MIR lint engine and stable Clippy security defaults

- Rebuild `pina_lints` on one shared `rustc_middle::mir` forward-dataflow engine (`lints::mir_analysis`) powering all 6 CFG/dataflow security lints (`deny_account_borrows_across_cpi`, `require_bounded_remaining_accounts`, `require_canonical_bump_before_pda_write`, `require_post_cpi_balance_reload`, `require_program_check_before_cpi`, and `require_sysvar_assert_before_sysvar_use`), alongside the HIR autofix lint `deny_unused_account_borrow_guards`.
- Fix systemic lint engine blind spots and bugs: remove function-name filtering (`process`/`instruction`) so helper functions are linted everywhere, narrow `should_skip_def_path` strictly to exact `tests` module segments (never skipping `snapshots`, `fuzz`, or `benchmarks`), cover `invoke_*_with_unverified_program` and free-function `pinocchio::cpi::invoke*` under live `RefMut` guards, eliminate `if`/`else` dual-drop false positives, enforce canonical-bump dominance across branches and reassignments, and delete dead Dylint `#[unsafe(no_mangle)]` FFI exports.
- Retire the 20 nightly lints now superseded by Pina's stable-Rust capability handles and macros, standard Clippy + `clippy.toml` defaults, and `pina_cli` structural IDL checks, cutting `pina_lints` from 27 lints to 7 focused compiler-grade rules.
- Scaffold `clippy.toml` (`stack-size-threshold = 768` and `disallowed-methods` for raw `bytemuck::*`, `is_on_curve`, and unchecked sysvar constructors), `[lints.clippy]` (`arithmetic_side_effects`, `large_stack_arrays`, `large_stack_frames`, `disallowed_methods` = `"deny"`), and `overflow-checks = true` in `pina init`.
