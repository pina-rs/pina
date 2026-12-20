# Security and Code Constraints

## Workspace-wide constraints

- `unsafe_code` is denied
- `unstable_features` is denied
- `clippy::correctness` is denied
- `clippy::wildcard_dependencies` is denied

## Error handling

- Do not use `Result::expect`.
- If a hard failure is required, prefer `unwrap_or_else` with an explicit panic message.

## Solana safety expectations

- **Capability handles & aliasing**: Prefer `!Copy` capability handles (`ReadonlyAccount`, `WritableAccount`, `SignerAccount`, `WritableSignerAccount`, `ReadonlyAccounts`, `WritableAccounts`) in `#[derive(Accounts)]` so signer, writability, and duplicate-mutable invariants are enforced at parse time. When working with raw `AccountView` references, prefer chained assertions (`assert_signer`, `assert_writable`, `assert_owner`, `assert_program`, `assert_sysvar`) before state-dependent logic. Any `#[pina(remaining, distinct = false)]` field requires a compile-time `>= 5`-word doc comment explaining why duplicate writable accounts are safe.
- **SPL Token & Token-2022**: Verify executable token program accounts through `TokenProgramHandle` and declare an explicit extension policy (`.assert_no_extensions()?`, `.assert_ata_default_extensions()?`, `.assert_extensions_allowed(&[...])?`, or `.allow_any_extensions()`) on every `UncheckedToken*Ref` typestate guard before reading token state.
- **Instruction introspection**: Open the Instructions sysvar through `InstructionsView::try_from_account` or `InstructionsView::try_from_readonly` so top-level execution (`stack_height == 1`) is enforced by default and CPI callers cannot spoof companion instructions.
- **Safe account closure**: Close accounts with `close_with_recipient` (which zeroes account bytes in-place by default to prevent same-transaction revival) or `close_account_typed::<T>`. Mark permanent accounts `#[account(..., non_closable)]` (omitting `ClosableAccount`) so typed closure fails at compile time. Reserve `close_without_zeroing` for paths where revival safety is explicitly audited.
- **Discriminator uniqueness**: `#[account]` enforces same-module `(enum, variant)` uniqueness at compile time; use `assert_unique_account_discriminators!(...)` at crate root whenever accounts span multiple modules or discriminator enums.
- **Arithmetic & stack hygiene**: Scaffolded programs include `clippy.toml` (`stack-size-threshold = 768` and disallowed raw/unchecked methods), `[lints.clippy]` (`arithmetic_side_effects`, `large_stack_arrays`, `large_stack_frames`, `disallowed_methods` = `"deny"`), and `[profile.release] overflow-checks = true`, paired with Pina's 7 compiler security lints (`pina lint`). Use checked arithmetic on on-chain paths.
- **Runtime**: On-chain code must remain `no_std` compatible where applicable.
