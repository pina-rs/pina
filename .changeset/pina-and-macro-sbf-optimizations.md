---
pina: feat
pina_macros: fix
---

# Optimize pina and pina_macros SBF codegen

- Add shared `#[doc(hidden)]` runtime helpers (`__account_header_error`, `__is_same_account`, and `__with_current_instruction_data`) in `pina` and route generated macro code through them to deduplicate cold error stubs, use single-register pointer equality for `distinct_from` on SBF, and keep current-version instruction migration free of stack workspace zero-fills.
- Remove `core::fmt::Debug` formatting from SBF `abort_after_mutation` panics in `pina::migration` to avoid pulling `ProgramError` formatting machinery into SBF binaries.
- Route `#[pda]` `assert_seeds` and `assert_stored_bump` through `pina::is_derived_address` so stored-bump validation skips the redundant ed25519 curve check.
- Skip no-op `PinaValidate::validate` calls and redundant compact post-write re-parses when a schema declares no application validation rules, and mark declarative comparison and `distinct_from` error paths cold with `pinocchio::hint::cold_path()`.
- Add focused host benchmarks for validation-free compact instruction initialization and current-version migration dispatch in `crates/pina/tests/benchmarks.rs`.
