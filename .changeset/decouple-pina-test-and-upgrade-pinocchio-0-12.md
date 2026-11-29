---
pina_test: breaking
pina: breaking
pina_cli: feat
pina_skill: docs
---

# Decouple `pina_test` and upgrade Pinocchio to 0.12

Decouple `pina_test` from in-process `surfpool-sdk` / `litesvm` by driving the `surfpool` CLI as a subprocess over JSON-RPC, add explicit managed Surfpool installation via `pina tools`, and upgrade the Pinocchio crate suite to `0.12.0` (`pinocchio 0.12.0`, `pinocchio-system 0.7.1`, `pinocchio-token 0.8.0`, `pinocchio-token-2022 0.5.1`, `pinocchio-associated-token-account 0.5.0`, `pinocchio-memo 0.5.0`, unified `solana-address 2.9.1`).

## User impact

- **`pina_test`** no longer pulls `surfpool-sdk`, `surfpool-core`, or `litesvm` into Rust dependency graphs, unblocking `solana-address >= 2.9` and removing 10 transitive RUSTSEC advisories from `deny.toml`. Surfpool is resolved in order: `PINA_SURFPOOL`, Pina's managed per-user cache, then `PATH` (with a warning), and fails with CLI install instructions when absent everywhere.
- **`pina_cli`** adds `pina tools install [surfpool|--all]`, `pina tools status [--json]`, and `pina tools path surfpool` to explicitly download, SHA-256-verify, and install Surfpool `v1.7.0` into Pina's managed per-user cache (off `PATH`), and shares the 3-step Surfpool lookup across `pina dev`, `pina rehearse`, and `pina doctor`.
- **`pina`** re-exports `pinocchio 0.12.0` (`solana-account-view 3.0.0`, where `AccountView::owner()` returns `Address` by value; prefer `AccountView::owned_by(&owner)`). Token account and mint loaders backed by `pinocchio-token 0.8.0` and `pinocchio-token-2022 0.5.1` now consistently return `ProgramError::IncorrectProgramId` on wrong program owner.
- **Docs and skill references** document `pina tools install surfpool` and the Surfpool resolution order.
