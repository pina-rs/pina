# ADR 0007: Make ABI migrations first-class

- Status: Accepted
- Date: 2026-09-09
- Owners: Pina maintainers
- Related: [ADR 0001](./0001-discriminator-first-layout.md), [ADR 0002](./0002-zero-copy-account-model.md), [ADR 0003](./0003-guard-backed-typed-account-loaders.md), [ADR 0004](./0004-no-std-and-no-allocator-boundary.md), [ADR 0008](./0008-migration-ux-and-legacy-adoption.md), [ADR 0009](./0009-abi-document-versioning.md), [ADR 0012](./0012-process-wire-facts.md)

## Context

Solana programs cannot rewrite every program-owned account during deployment. Account data is loaded only when a transaction names its address, and every transaction has account, privilege, compute, size-growth, and fee constraints. A schema upgrade must therefore remain able to read old bytes and migrate each account on demand.

Account bytes are only one part of the compatibility contract. An old client also sends an old instruction payload for a specific process and positional account list. Events written by earlier executables remain in immutable transaction logs.

The developer model is declarative:

```rust,ignore
#[account(discriminator = AccountType::Profile, migrations)]
pub struct Profile {
	pub authority: Address,
	pub score: u64,
}
```

A program that wants whole contract kinds covered without repeating per-item annotations records its policy once in `migrations/manifest.json` via `pina migrations create --auto true` (or a staged subset such as `--auto accounts,events`) and `--version-type u8`.

The developer declares which contracts are migration-aware, but never chooses or maintains version integers. The current Rust source describes the desired state. Pina owns version allocation, ABI snapshots, compile-time synthesized structural transitions, drift checks, and historical dispatch. A developer supplies code only when a schema diff cannot determine the intended value.

## Decision

Pina treats migrations as a versioned ABI system, backed by a checked-in ABI manifest (`migrations/manifest.json`) and an append-only publication ledger (`migrations/publications.json`). Pina migrates stored account data, enveloped instruction payload data, and the generated instruction process contract when it can prove that an old positional account list remains a valid request.

The process compatibility proof is deliberately narrow. Existing account slots must remain an identical positional prefix on the wire (`name`, `writable`, `signer`, `optional`; client hints `defaultValue` and `pda` are ignored per [ADR 0012](./0012-process-wire-facts.md)), and newly appended slots must all be optional. An old request then represents the appended suffix as absent. Reordering, insertion into the middle, removal, renaming, privilege or signer changes, and newly required accounts are genuinely breaking under the same discriminator. The developer creates a new instruction discriminator for those changes. Pina may add new formally specified proofs later, but it will not expose compatibility policy switches.

### Version envelope

Every enveloped wire contract — accounts, events, and instructions opted in with `#[instruction(..., migrations)]` — uses this envelope:

```text
[existing discriminator][schema version][payload]
```

The discriminator remains at offset zero. The version is little-endian and is hidden from generated accessors and patches. Version zero is the first representation.

The version width is program-wide and recorded as `versionType` in `migrations/manifest.json`. Pina accepts `u8` (the default), `u16`, and `u32` — never `u64` — and does not accept per-account or per-instruction overrides. `pina migrations create --version-type <u8|u16|u32>` may rewrite the width while no freezing receipt or pending record exists; the first freezing publication permanently locks the width, byte order, and header offset for that program identity.

Each account, instruction contract, and event owns an independent history starting at version `0`:

- **Accounts** carry the envelope and join consecutive published versions with adjacent transitions; stale accounts migrate on-chain when touched.
- **Instructions under `auto` alone** keep their plain `[discriminator][payload]` wire format and are recorded as a single snapshot with `"envelope": false`. Once published, their payload is frozen (`PublishedPayloadChanged`) and they cannot gain an envelope (`EnvelopeAddition`); appending trailing optional accounts extends the process contract in place without consuming a version.
- **Instructions with `#[instruction(..., migrations)]`** carry the envelope `[discriminator][version][payload]` and adjacent transitions; `#[discriminator(entrypoint)]` routes historical payloads through generated `process_versioned` normalization before invoking `ProcessAccountInfos::process_from_version(self, data, source_version)` (which defaults to `process(data)`).
- **Events** carry the envelope `[discriminator][version][payload]` and are versioned rather than migrated.

### Auto opt-in policy and single source of truth

`pina migrations create --auto <POLICY>` opts whole contract kinds in without per-item annotations. The vocabulary is `true`, `false`, or a comma-separated subset of `accounts`, `events`, and `instructions` (`true` covers all three). Accounts and events receive the version envelope; instructions receive a snapshot without an envelope unless individually annotated with `migrations`.

The resolved policy (`auto`) and `versionType` live solely in `migrations/manifest.json` (`pina.toml` holds neither). Procedural macros embed `migrations/manifest.json` directly via `include_bytes!`, so Cargo tracks manifest changes automatically and re-expands contracts whenever the manifest changes. A declaration without a recorded snapshot fails the build with the `pina migrations create` remedy.

Per-item `migrations = false` overrides the `auto` policy for one contract. Removing an envelope from a contract the manifest already records fails closed rather than silently opting out — whether via `migrations = false`, dropping a kind from `--auto`, or hand-editing `migrations/manifest.json`. Before publication, `pina migrations create` can deliberately record the contract as a snapshot again; after publication it fails with `EnvelopeRemoval`.

### Equivalent wire spellings

Drift is decided by what a field stores, not by how its Rust type is spelled. `pina_abi::wire_type` parses Pina's closed `PinaPod` schema grammar into a canonical `WireType` AST that collapses spellings with identical bytes and semantics (`PodU64` ↔ `u64`, `PodBool` ↔ `bool`, `Address` ↔ `Pubkey`, `PodString<N>` ↔ `String<N>`, `PodVec<T, N>` ↔ `Vec<T, N>`, `PodOption<T>` ↔ `Option<T>`). `Address` remains **distinct from `[u8; 32]`** so swapping a public key with raw bytes triggers an ABI change instead of silently breaking generated clients. Types that only share a width, such as `u64` and `i64`, likewise require a manual transition. `DataSchema::same_wire` compares layouts, field names, and `WireType` values, so respelling an equivalent type consumes no version and never rewrites recorded spellings or pinned hashes.

### Current IDL and ABI history

The public Codama IDL describes the current program contract:

- For each enveloped account or instruction, it emits `migrationVersion` as an omitted constant discriminator immediately after the ordinary discriminator. Generated clients write the current version automatically without exposing it to callers. A snapshot-only instruction has no `migrationVersion` field.
- For versioned events, the IDL lists every earlier version as its own event node (`<Event>V<n>`) with its own schema and codec alongside the current event.
- Historical account and instruction schemas and all transition logic stay outside the IDL; the IDL is not the migration database.

The checked-in `migrations/manifest.json` (`abiVersion` `"0.22"`) stores canonical source facts — `programId`, `versionType`, `auto`, referenced `#[derive(PinaPod)]` unit enums (`definedTypes`), and per-contract histories keyed by stable identity `kind:width:hex` (independent of Rust type renames) — and derives physical byte layouts, offsets, sizes, hashes, and compatibility proofs on load via the unified `WireType` grammar. [ADR 0009](./0009-abi-document-versioning.md) governs ABI document versioning, forward-only converters, frozen fixtures, and generated Draft 2020-12 JSON Schemas.

### Drafts and publication ledger

Local iteration has one replaceable draft head per changed contract. `pina migrations create` updates an unpublished draft in place without consuming a version; once the current head appears in a freezing publication, the next schema change appends a new version.

`pina build` never mutates migration history. It fails on ABI drift, unfinished `TODO(pina-manual-migration)` transitions, tampered published schemas/processes/transitions, or version exhaustion.

`migrations/publications.json` stores deduplicated content pins once per contract version in its top-level `frozen` table (`PublishedSchema`), keeping ledger size `O(versions)` instead of `O(deployments * versions)`. Each `PublishedSchema` pins:

- `schemaSha256` (over `layout`, `fields`, referenced `definedTypes`, and `SCHEMA_CODEC`);
- `processSha256` (`ProcessContract::wire_sha256()`, ignoring `defaultValue`/`pda` hints) and `processAccounts` (wire-significant prefix slot count) for instructions;
- `transitionSha256` (the manual transition `.rs` SHA-256 or canonical non-empty automatic `renames` SHA-256; omitted for version zero, events, and rename-free automatic transitions).

Before a deployment starts, `pina release ship` (or `pina deploy`) atomically records a `PendingPublication` carrying `cluster`, credential-free `rpcUrl`, `executableSha256`, `versions`, in-flight `pins`, optional `freezes: false` (honoring `[environments.<name>].freeze_migrations` so ephemeral devnet/staging deployments stay editable), optional `environment`, and optional `bufferAddress` for staged Squads/multisig upgrades. Once finalized on-chain (`pina release finalize` or direct deploy completion), Pina merges any freezing pins into `frozen` and appends an immutable `PublicationReceipt` referencing only `versions` alongside `rpcUrl`, `executableSha256`, optional `freezes: false`, optional `abandoned: true`, and optional `environment`. Loopback local deployments do not record publication state unless `--record-publication` is passed.

The checked-in publication ledger relies on version control to remain append-only and is reviewable release evidence, not an independent on-chain attestation (which `pina verify record` and `pina release ship` anchor separately).

### Generated data compatibility boundary

The generated dispatcher owns historical instruction payload compatibility for enveloped instructions:

1. Read the instruction discriminator and request version.
2. On the current-version hot path, compare one version integer against a constant and run current validation and handler directly (zero history scans, zero copies).
3. On a stale instruction version, normalize the payload in a zeroed stack workspace (`<= MAX_MIGRATION_WORKSPACE`, 1,024 bytes) one adjacent step at a time, validating each intermediate layout and committing the current version marker last.
4. For each stale migratable account touched by the route, run the two-phase account migration executor (plan → fund rent deficit if growing → resize → apply → validate destination → commit version).
5. Invoke `ProcessAccountInfos::process_from_version(self, data, source_version)` (defaulting to `process(data)`), running current authorization and business invariants over current types only.

Historical instruction versions are attacker-selected input, so normalization never preserves obsolete weak authorization.

### Automatic synthesis and typed manual transitions

Each generated adjacent account migration uses two phases through `MigratableAccount`:

- **Planning** validates the exact source schema and returns owned, detached state plus that step's target and working lengths without retaining account-data borrows, allowing borrows to drop before funding, resize, mutation, or CPI.
- **Applying** a preflighted plan is infallible; the executor validates the destination representation before writing the adjacent version marker.

**Automatic fixed-layout transitions are synthesized inline at compile time.** Appending fields, removing confirmed fields (`--assume-removed`), renaming fields (`--rename`), growing fixed buffers, and reordering fixed fields (including unequal-width swaps and multi-cycles) require **zero checked-in `.rs` files**. Both `pina_cli` and `pina_macros` run `pina_abi::plan::AutomaticMovePlan`, which performs self-copy elimination, cycle-decomposed `copy_within` moves plus a minimal stack scratch buffer (`<= MAX_MIGRATION_WORKSPACE`), adjacent zero-fill coalescing, and consecutive automatic hop collapsing.

**Manual transitions** are scaffolded at `migrations/transitions/<kind>_<width>_<hex>/vN_to_vM.rs` only for type changes (including `Address` ↔ `[u8; 32]`), compact-layout transitions (Fixed → Compact, Compact → Fixed, Compact → Compact), or enveloped instructions that add an argument. Accounts whose source max size is `<= MAX_MIGRATION_WORKSPACE` (1,024 bytes) receive typed stubs:

- Fixed → Fixed: `pub(crate) fn migrate(from: &From, to: &mut To)`
- Compact → Fixed: `pub(crate) fn migrate(from: &From<'_>, to: &mut To)`
- Fixed → Compact / Compact → Compact: `pub(crate) fn target_size(from: &From<'_>) -> Option<usize>` and `pub(crate) fn migrate(from: &From<'_>, to: &mut Writer<'_>)` (where `Writer<'_>` is `pina::CompactMigrationWriter<'_, To>`, initialized via `ToPatch`)
- Enveloped instructions: `pub(crate) fn migrate(from: &From, to: &mut To) -> bool`

Accounts whose source max size exceeds `MAX_MIGRATION_WORKSPACE` (1,024 bytes) fall back to raw `&mut [u8]` slice stubs (`SOURCE_SIZE`/`DESTINATION_SIZE`/`WORKING_SIZE` or `target_size`/`working_size`). Builds remain blocked while any `TODO(pina-manual-migration)` marker remains.

The executor enforces a one-way mutation boundary: ownership, writability, historical decoding, step limits, size arithmetic, rent, funding authorization, and borrow checks return ordinary `ProgramError` values before the first mutation. Once a funding CPI, resize, or byte rewrite succeeds, any later framework invariant failure aborts the instruction so application code cannot swallow the error and commit partially rewritten state.

The default migration path retains every surplus lamport on shrink (never refunding automatically). Growth transfers only the exact rent deficit from an explicitly declared writable signer or PDA signer, capped by `max_lamports` (defaulting to zero unless explicitly configured). Target and payer must not alias.

### Inline and chunked execution

An ordinary instruction either completes all required inline migrations (up to `MAX_INLINE_STEPS = 8`) and its business handler atomically, or returns an error rolling everything back.

When an account is read-only in a business instruction, needs a payer the historical request did not carry, or is more than `MAX_INLINE_STEPS` versions behind, callers use the chunkable reserved `Migrate` instruction (with optional trailing `max_steps: u8`) or `MigrateAccount::invoke_chunked` / `invoke_signed_chunked` (returning `AccountMigrationOutcome::PartiallyMigrated` after committing each validated intermediate version). See [ADR 0008](./0008-migration-ux-and-legacy-adoption.md).

### Process compatibility

Pina snapshots each instruction's positional account list as a `ProcessContract`. The compatibility proof accepts only two relationships on the wire:

1. the process account list is identical on the wire (`ProcessContract::same_wire`); or
2. the destination retains the complete source list as an identical wire prefix and appends only optional slots.

Appending optional slots extends a published version in place without consuming a version; every other process change (reordering, middle insertion, removal, slot renaming, signer/writable changes, or new required slots) fails closed and requires a new instruction discriminator.

### CPI and mixed versions

Each program migrates only accounts it owns. Before a CPI, the caller migrates its own stale accounts and drops all typed borrow guards. After a CPI that received writable accounts, the caller reloads those accounts before further use. When a current account interacts with a stale account in the same instruction, the stale account migrates before current typed views are constructed.

### Events

Events are versioned, never migrated on-chain. The program emits only the current version. Changing a published event appends a version with its own schema and writes no transition file (`migrations/transitions/event_*` does not exist). Generated clients decode each historical version with its own `<Event>V<n>` schema and fail closed via `parse<Program>EventsFromLogs` on any unrecognized version.

### Compatibility verification

`pina_test`, property tests, Miri, Kani, Mollusk, Surfpool, and the ten-deployment migration walkthrough (`pnpm walkthrough:migrations`) exercise:

- fixed, compact, fixed-to-compact, growth, shrink, reordering, and unchanged-size transitions;
- current no-op, future-version rejection, truncation, malformed lengths, and maximum capacities;
- rent deficit, surplus retention, unauthorized funding, aliasing, chunked `max_steps` ladders, and arithmetic overflow;
- historical instruction payload replay and appended optional account suffixes;
- rollback after failures injected at each migration phase;
- versioned event decoding and tampered manifests/transitions/ledgers.

## Security consequences

Migration expands the program's input surface to every supported historical layout. Generated code rejects unknown and future versions without fallback, validates exact historical layouts before reading fields, uses checked length arithmetic, and validates the complete destination representation before writing the new version marker.

Published transition code and pins are immutable along with their source and destination schemas. Editing a live transition could let two accounts reach the same destination version under different semantics; a defect is repaired with a new version.

Account history cannot be pruned safely without an external proof that no historical account remains on-chain, because Solana programs cannot enumerate their own accounts. An upgrade authority can bypass Pina and deploy arbitrary bytecode, so publication ledger guarantees end at the program's upgrade governance boundary.

## Consequences

- Developers manage desired schemas and rare semantic transitions, not version integers or boilerplate transition files.
- Version bytes add permanent storage and request overhead only to enveloped contracts (never to snapshot-only instructions).
- Compile-time synthesized automatic plans keep checked-in diffs minimal and fold consecutive automatic hops.
- The runtime stays `no_std` and allocator-free.
- PinaPod remains responsible for byte-layout validity; Pina owns versioning, rent, dispatch, publication, and compatibility policy.
- Appended optional process accounts share a discriminator; all other process changes use a new discriminator.

## Rejected alternatives

### Version fields written by developers

This duplicates state already known by the migration history and permits source constants to drift from deployed bytes.

### Per-contract version widths

This saves at most a few bytes while making generic inspection, generated dispatch, configuration, and publication harder to reason about. A program-global width is a simpler permanent contract.

### Loader-only migration

A loader cannot adapt historical instruction payloads. It may also retain a borrow when resize or CPI needs exclusive access.

### Configurable account-list adapters

User-selected compatibility modes make the authorization boundary depend on configuration and make two Pina programs interpret the same diff differently. Pina instead ships a small set of versioned, tested proofs.

### Client-only migration

This does not support old clients or on-chain CPI callers and lets a program receive stale accounts without a safe transition path.

### Migration policy in PinaPod

PinaPod describes and validates physical representations. Solana ownership, privileges, rent, deployment receipts, and instruction dispatch belong in Pina.

### Automatic downgrade

Downgrade expands the attack surface and can discard information. Rollback must deploy an executable that still understands the latest published ABI rather than rewriting accounts to an older schema.
