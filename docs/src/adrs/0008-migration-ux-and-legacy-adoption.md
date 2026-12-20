# ADR 0008: Migration ergonomics and client-driven migration

- Status: Accepted
- Date: 2026-09-10
- Owners: Pina maintainers
- Related: [ADR 0007](./0007-first-class-versioned-abi.md), [How ABI migrations flow](../migrations/flow.md)

## Context

[ADR 0007](./0007-first-class-versioned-abi.md) established the versioned ABI, on-demand account migration, and the publication ledger. Turning migrations on via `pina migrations create --auto true` gives a program automatic drift gating, replaceable drafts, and pinned release history, while keeping inline migration atomic inside the touching transaction.

Two ergonomics gaps had to be solved to match the mental model — "turn migrations on, then stop thinking about them":

1. **Stale accounts whose business instruction carries no payer — or that sit more than `MAX_INLINE_STEPS` behind — need a framework-owned migration route.** Requiring every business instruction to thread a `migration_payer` slot pollutes instruction account lists, and inline ladders capped at `MAX_INLINE_STEPS = 8` must not strand older accounts.
2. **Clients and operators need built-in migration visibility and composition.** Clients need per-account envelope checks and a self-describing `Migrate` composer without hand-building account metas, and operators need pre-deploy rent/CU cost previews, live RPC inspection, and reproducible disambiguation answers in CI.

## Decision

### Reserved chunkable `Migrate` instruction

Pina reserves one instruction discriminator per program — the all-ones value of the program's instruction discriminator width (`0xff`, `0xffff`, `0xffff_ffff`, or `0xffff_ffff_ffff_ffff`) — for a framework-generated `Migrate` instruction. `#[discriminator]` rejects any user variant that claims the reserved value at compile time.

`#[discriminator(entrypoint)]` auto-wires the reserved route directly from `migrations/manifest.json` with no manual match arm required (optional `migrations_max_lamports = <CAP>` raises the total lamport cap above the default of zero). Its wire contract is:

- **Instruction data:** `[reserved discriminator]` or `[reserved discriminator, max_steps: u8]` (`1..=255`).
- **Accounts:** `[payer, systemProgram, ...accounts]`, where slot 0 is a writable payer (or the program address when no step needs funding), slot 1 is the System Program, and every trailing slot is a program-owned, self-describing migratable account in any order (including repeated instances of the same account type, with program-address placeholders skipped).

`MigrateContext::for_each_account` validates ownership, rejects duplicated account slots and payer aliasing, dispatches every trailing account by its leading discriminator, and executes each slot through `MigrateAccount::invoke_chunked` / `invoke_signed_chunked` (which returns `AccountMigrationOutcome::PartiallyMigrated` when advancing an intermediate chunk). Callers with ladders longer than `MAX_INLINE_STEPS` confirm each chunk in its own transaction until the account reaches the current version; when a single chunk completes the ladder, callers can prepend `[Migrate { payer, accounts }, ...real instructions]` in one transaction so the real instruction observes current data or the entire transaction rolls back.

### Generated client helpers

Generated TypeScript, Dart, and Rust clients emit:

- `<Account>MIGRATION_VERSION` — the schema version the client was generated from;
- `<account>NeedsMigration(bytes)` — a lightweight envelope check returning `true` only when the bytes carry this account's discriminator and a version older than the client's schema;
- a self-describing, chunkable `Migrate` composer (`getMigrateInstruction` in TypeScript and Dart, `Migrate::new().instruction()` in Rust) defaulting `systemProgram`, accepting arbitrary `accounts`, and accepting optional `maxSteps`.

A higher-level `migrateIfNeeded` RPC convenience wrapper that fetches accounts, checks envelopes, and submits `Migrate` chunks automatically remains tracked in [#339](https://github.com/pina-rs/pina/issues/339).

### Operator inspection, cost preview, and persisted answers

- **`pina migrations status`** derives a pre-deploy rent and static SBF CU cost preview (reusing `pina_profile`) per contract, per instruction, and for the most expensive touching transaction so teams can size `max_lamports` and chunk budgets before deploying.
- **`pina migrations inspect <ADDRESS>`** queries a live account over RPC and reports its stored version, pending steps, and estimated rent deficit.
- **`[migrations.answers]` in `pina.toml`** persists rename and removal disambiguation answers so CI and fresh checkouts replay decisions deterministically without repeating flags.

For programs migrating external 8-byte-prefix accounts (such as Anchor accounts) onto Pina's discriminator-first model, use an explicit typed adapter and bridge instruction as documented in [Migrating from Anchor](../tutorials/migrating-from-anchor.md) rather than ambiguous runtime layout guessing.

## Security consequences

- The reserved discriminator removes one value from every program's instruction space; `#[discriminator]` enforces the reservation at compile time.
- `Migrate` mutates only program-owned accounts, validates ownership and writability before reading bytes, rejects duplicate slots and payer aliasing, enforces the compile-time `migrations_max_lamports` cap across the entire invocation, and aborts on any framework invariant failure after the first mutation so partial state can never commit.
- Client `needsMigration` checks are advisory; the on-chain boundary re-validates every discriminator, version, and layout so a stale or malicious client can never downgrade data or skip a step.
- Chunked `Migrate` returns success after committing a validated intermediate version; clients must confirm partial chunks in separate transactions before submitting business instructions so a still-stale business rejection does not roll back completed chunk progress.

## Consequences

- Business instructions no longer need a `migration_payer` slot to handle account growth.
- Arbitrarily long migration ladders advance safely across transactions via `max_steps` chunking without stranding accounts.
- TypeScript, Dart, and Rust clients construct `Migrate` instructions and detect stale accounts without hand-assembled account metas.
- Pre-deploy rent/CU cost previews, live account inspection, and persisted CI answers ship directly in `pina_cli`.
