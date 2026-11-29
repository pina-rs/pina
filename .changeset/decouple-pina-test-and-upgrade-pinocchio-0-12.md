---
pina_test: breaking
pina: breaking
pina_cli: docs
pina_skill: docs
---

# Decouple `pina_test` from `litesvm` and upgrade Pinocchio to 0.12

Decouple `pina_test` from in-process `surfpool-sdk` / `litesvm` by driving the `surfpool` CLI as a subprocess over JSON-RPC, and upgrade the Pinocchio crate suite to `0.12.0` (`pinocchio 0.12.0`, `pinocchio-system 0.7.1`, `pinocchio-token 0.8.0`, `pinocchio-token-2022 0.5.1`, `pinocchio-associated-token-account 0.5.0`, `pinocchio-memo 0.5.0`, unified `solana-address 2.9.1`).

## User impact

- **`pina_test`** no longer pulls `surfpool-sdk`, `surfpool-core`, or `litesvm` into Rust dependency graphs, unblocking `solana-address >= 2.9` and removing 10 transitive RUSTSEC advisories from `deny.toml`. Running `pina_test` now requires the `surfpool` CLI binary on `PATH` (or via `SURFPOOL_BIN`).
- **`pina`** re-exports `pinocchio 0.12.0` (`solana-account-view 3.0.0`, where `AccountView::owner()` returns `Address` by value; prefer `AccountView::owned_by(&owner)`). Token account and mint loaders backed by `pinocchio-token 0.8.0` and `pinocchio-token-2022 0.5.1` now consistently return `ProgramError::IncorrectProgramId` on wrong program owner.
- **Docs and skill references** document the `surfpool` CLI prerequisite for `pina_test`.
