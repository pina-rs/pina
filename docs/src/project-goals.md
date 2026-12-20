# Project Goals

Pina's codebase optimizes for the following goals.

## 1. Performance and low compute units

- Prefer `pinocchio` primitives over heavier Solana SDK surfaces.
- Minimize instruction overhead by using zero-copy layouts and typed discriminators.
- Keep runtime checks explicit but lightweight.

## 2. `no_std`-first smart contract ergonomics

- Keep crates deployable to Solana SBF targets.
- Avoid patterns that introduce allocator/runtime assumptions.
- Gate entrypoint-specific behavior behind features.

## 3. Safety for account handling and state transitions

- Compile-time privilege and identity guarantees through `!Copy` capability handles (`ReadonlyAccount`, `WritableAccount`, `SignerAccount`, `WritableSignerAccount`, `ReadonlyAccounts`, `WritableAccounts`), symmetric duplicate-mutable aliasing checks, and compile-time discriminator uniqueness (`assert_unique_account_discriminators!`).
- Typestate Token-2022 extension policies (`TokenProgramHandle`, `UncheckedToken*Ref`), default-zeroing account close helpers with `ClosableAccount` / `#[account(..., non_closable)]`, and top-level-by-default instruction introspection (`InstructionsView`).
- A 4-tier security architecture pairing those compile-time types with scaffolded `clippy.toml` / `[lints.clippy]` / `overflow-checks = true` defaults, Pina's 7 compiler security lints (`pina lint`), and Kani/fuzzing verification.
- Explicit validation chains, checked arithmetic, and observed-delta token reconciliation.

## 4. Macro-powered developer experience

- Reduce boilerplate with `#[discriminator(entrypoint)]`, `dispatch_entrypoint!`, `#[account]`, `#[instruction]`, `#[event]`, `#[pda]`, `#[error]`, and `#[derive(Accounts)]`.
- Keep generated behavior predictable, documented, and tested.

## 5. Maintainability and release quality

- Reproducible dev environments (`devenv` + pinned tooling).
- CI coverage for linting, tests, and builds.
- Changelog-driven release discipline via changesets.
