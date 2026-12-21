# Workspace Architecture

## Main crates and packages

- `crates/pina` — core framework: traits, capability handles, account loaders, CPI helpers, Pod types, `declare_id!`, `dispatch_entrypoint!` / `nostd_entrypoint!`
- `crates/pina_abi` — versioned ABI manifest, schema, and migration contract types (`group.abi`)
- `crates/pina_macros` — proc macros: `#[pod]`, `#[account]`, `#[instruction]`, `#[event]`, `#[error]`, `#[discriminator]`, `#[pda]`, `#[derive(Accounts)]`
- `crates/pina_sdk_ids` — typed Solana program and sysvar IDs
- `crates/pina_cli` — CLI for building, testing, linting, profiling, rehearsing, migrating, verifying, releasing, and generating Pina program artifacts
- `crates/pina_codama_renderer` — Codama Rust client renderer (classic SDK and Solana Kit)
- `crates/pina_cpi_renderer` — standalone Codama renderer for on-chain CPI client crates
- `crates/pina_cli_renderer` — standalone Codama renderer for end-user program CLIs
- `crates/pina_lints` — 7 Pina compiler security lints (6 MIR + 1 HIR) plus the nightly lint driver behind `pina lint`
- `crates/pina_test` — published Surfpool-backed program test harness
- `crates/pina_profile` — static and trace-driven CU profiler for SBF programs
- `crates/pina_fuzz` — fuzz harness crate (workspace-internal, not published)
- `packages/nodes-from-pina` — `@pina-rs/codama-nodes` Pina IDL-to-Codama converter
- `packages/codama-renderer-cpi` — `@pina-rs/codama-renderer-cpi` Codama visitor for Pina CPI crates
- `packages/codama-renderer-cli` — `@pina-rs/codama-renderer-cli` Codama visitor for Pina program CLIs
- `packages/pina__cli` — `@pina-rs/cli` npm launcher for prebuilt CLI binaries
- `packages/pina__skill` — `@pina-rs/skill` agent skill package and installer

There are 32 example programs under `examples/` and 14 vulnerable/secure fixture pairs under `security/`.

## Core patterns

### Entrypoint pattern

Prefer `#[discriminator(entrypoint)]` + `dispatch_entrypoint!` for automatic dispatch-first routing, or `nostd_entrypoint!` for custom routers:

```rust
#[cfg(feature = "bpf-entrypoint")]
pub mod entrypoint {
	use super::*;

	dispatch_entrypoint!(MyInstruction);
}
```

### Discriminator system

- Every account, instruction, and event type has a discriminator as its first field.
- `#[discriminator]` generates fixed-width byte conversions for the enum.
- `#[account]`, `#[instruction]`, and `#[event]` inject discriminator fields, derive native PinaPod storage views, and generate checked initialization and loading helpers.

### Account validation

Prefer zero-cost `!Copy` capability handles in `#[derive(Accounts)]` (`ReadonlyAccount<'a>`, `WritableAccount<'a>`, `SignerAccount<'a>`, `WritableSignerAccount<'a>`, plus `ReadonlyAccounts<'a>` / `WritableAccounts<'a>` for `#[pina(remaining)]`) so signer, writability, and duplicate-mutable invariants are enforced at parse time and preserved in the Rust type system. Use `.as_unchecked_account_view()` or `.into_unchecked_account_view_mut()` when bridging into CPI or PDA helpers that take raw `AccountView` references.

When working directly with `AccountView` references, prefer chained validation:

```rust
account.assert_signer()?.assert_writable()?.assert_owner(&program_id)?
```

These methods return the same reference type they receive, so mutable validation chains stay mutable.

### Schema fields and Pod types

In `#[account]`, `#[instruction]`, `#[event]`, and `#[pod]` structs, declare fields with native Rust scalars (`bool`, `u8`–`u128`, `i8`–`i128`, `Address`), reusable `#[pod]` structs and unit enums, fixed arrays, bounded `String<N>` and `Vec<T, N>`, and fixed `Option<T>`. Pina's macros generate validated, alignment-one `PinaPod` companion views (`*Zc`) automatically.

For low-level `#[repr(C)]` structs implementing PinaPod's `ZcElem` and `ZcValidate` contracts (or when inspecting generated `*Zc` fields directly), Pina re-exports alignment-safe wrappers at the crate root:

- `PodBool`
- `PodU16`, `PodU32`, `PodU64`, `PodU128`
- `PodI16`, `PodI32`, `PodI64`, `PodI128`
- `PodString<N, PFX>` and `PodVec<T, N, PFX>` (when explicit `1`, `2`, `4`, or `8` byte prefix widths are needed)
