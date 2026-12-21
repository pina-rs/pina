# How a migration flows

This page is the map of the whole migration system: what happens when a developer changes a contract, what the program does at runtime, and exactly what is expected from clients. See [ADR 0007](../adrs/0007-first-class-versioned-abi.md) and [ADR 0008](../adrs/0008-migration-ux-and-legacy-adoption.md) for the architectural decisions behind the wire contract and migration ergonomics.

An interactive version of this page is at [flow-interactive.html](./flow-interactive.html).

## The one-paragraph answer

**Migration happens on-chain, inside the program, on demand.** A client never migrates account data and never needs to know a migration exists. An account carries a version envelope right after its discriminator, and the program migrates a stale account to its current representation inside the transaction that touches it. An instruction payload is recorded as a snapshot that fails the build on a wire-breaking change; only an instruction that opts in with `migrations` carries the envelope, and the generated dispatcher normalizes an older payload before the handler runs. An event is versioned, not migrated: the program emits only the current version, and generated clients decode each historical version with the schema that emitted it. Wherever an envelope exists, every client writes the version it was generated with. If the transaction fails, Solana rolls the migration back with everything else.

## What each contract kind carries

| Kind                                    | Wire format                         | Recorded history                                           | After publication, a schema change…                                                    |
| --------------------------------------- | ----------------------------------- | ---------------------------------------------------------- | -------------------------------------------------------------------------------------- |
| Account                                 | `[discriminator][version][payload]` | every version, joined by adjacent transitions              | appends a version; stale accounts migrate on-chain when touched                        |
| Instruction under `auto` only           | `[discriminator][payload]`          | one snapshot, recorded as `"envelope": false`              | is rejected; only appending optional accounts is allowed, in place                     |
| Instruction with the `migrations` token | `[discriminator][version][payload]` | every version, joined by adjacent transitions              | appends a version; the dispatcher normalizes older payloads before the handler runs    |
| Event with `migrations` or under `auto` | `[discriminator][version][payload]` | every version, each with its own schema and no transitions | appends a version; the program emits only the newest, and clients decode every version |

The manifest key `kind:width:hex` (for example `instruction:1:00`) is the contract's identity, and version numbers are positions in its `versions` array. [ABI document versioning](./abi-versioning.md) covers the `abiVersion` `"0.22"` document format itself.

## Development-time flow

### Opting in

One contract opts in with the `migrations` token; a whole program opts in with the `--auto` flag of `pina migrations create`:

```bash
pina migrations create --auto true # or --auto accounts,events,instructions, or a staged subset
```

`create` records the policy as `auto` in `migrations/manifest.json` and snapshots every contract of the listed kinds; a later run without the flag keeps it. The manifest is the only home of the policy and of the version width (`versionType`), so it stays the checked-in source of truth that macros consult (`pina.toml` holds neither). A declaration the manifest does not record yet fails the build with the `pina migrations create` remedy. Pina's procedural macros embed `migrations/manifest.json` directly through `include_bytes!`, so Cargo tracks manifest changes automatically and re-expands contracts whenever the manifest changes. Explicit `migrations = false` overrides the policy for one contract, and removing an envelope the manifest already records fails closed as a wire-format change, whether it comes from the token, from `--auto`, or from a hand edit of the manifest's `auto`.

The policy envelopes accounts and events. It records an instruction without an envelope unless the declaration opts in with `#[instruction(discriminator = X, migrations)]`.

```text
                 ┌──────────────────────────────┐
                 │ developer changes a struct,  │
                 │ instruction, or event        │
                 └──────────────┬───────────────┘
                                │
                                ▼
                 ┌──────────────────────────────┐
                 │ `pina build` / macro drift   │
                 │ gate fails:                  │
                 │ "run pina migrations create" │
                 └──────────────┬───────────────┘
                                │
                                ▼
                 ┌──────────────────────────────┐
        ┌────────│   `pina migrations create`   │─────────┐
        │        └──────────────┬───────────────┘         │
        │                       │                         │
        │ ambiguous change?     │ automatic fixed change  │ unpaired removal
        ▼                       ▼                         ▼
┌───────────────┐   ┌────────────────────────┐   ┌──────────────────┐
│ terminal:     │   │ recorded in manifest   │   │ fails with the   │
│ prompt per    │   │ only — synthesized     │   │ exact flag:      │
│ field         │   │ inline at compile time │   │ --assume-removed │
│               │   │ (zero .rs files)       │   └────────┬─────────┘
│ no terminal:  │   └───────────┬────────────┘            │
│ fails naming  │               │ type change / compact / │
│ --rename a:b  │               │ added instruction arg?  │
│ or            │               ▼                         │
│ --assume-     │   ┌────────────────────────┐            │
│  removed a    │   │ manual TODO stub in    │            │
└───────┬───────┘   │ migrations/transitions │            │
        │           │ (typed From/To/Writer) │            │
        │           │ fill body, re-run      │            │
        │           │ create to record hash  │            │
        │           └───────────┬────────────┘            │
        └─────────────┬─────────┴─────────────────────────┘
                      ▼
        ┌──────────────────────────────┐
        │ `pina migrations check`      │
        │ `pina migrations status`     │
        │ `pina abi layout`            │
        │ drift, hashes, pins, costs   │
        └──────────────┬───────────────┘
                       ▼
        ┌──────────────────────────────┐
        │ `pina build` (--verify)      │
        │ pina_macros embeds manifest  │
        │ via include_bytes!,          │
        │ synthesizes auto plans       │
        │ inline, includes manual .rs  │
        └──────────────┬───────────────┘
                       ▼
        ┌──────────────────────────────┐
        │ `pina release` / `pina deploy`│
        │ 1. prepare → rehearse → ship │
        │ 2. pending record written    │
        │    atomically (optional      │
        │    environment, bufferAddress│
        │    and freezes policy)       │
        │ 3. finalized receipt refs    │
        │    versions; deduplicated    │
        │    pins live once in frozen  │
        └──────────────┬───────────────┘
                       ▼
        ┌──────────────────────────────┐
        │ `pina generate`              │
        │ TypeScript, Rust, Dart, CPI  │
        │ clients embed the CURRENT    │
        │ version as an omitted        │
        │ constant — callers never     │
        │ pass a version               │
        └──────────────────────────────┘
```

Once a version appears in a freezing receipt or pending record (honoring `[environments.<name>].freeze_migrations`, where `freezes: false` lets ephemeral devnet/staging deployments stay editable) it is frozen: `create` appends the next version instead of rewriting it, and any edit to a pinned schema, instruction process prefix (`processSha256` / `processAccounts`), or transition pin (`transitionSha256`) fails every later check. A snapshot-only instruction has no next version, so its published payload is fixed.

`migrations/publications.json` stores full `PublishedSchema` pins once per contract version in its top-level `frozen` map (`schemaSha256`, instruction `processSha256` + `processAccounts`, and `transitionSha256` hashing either a manual `.rs` file or canonical non-empty automatic `renames`). Each `PublicationReceipt` references only version numbers (`versions`) alongside `rpcUrl`, `executableSha256`, optional `freezes: false`, optional `abandoned: true`, and optional `environment`. An in-flight `PendingPublication` adds `cluster`, `pins`, and optional `bufferAddress` for staged Squads/multisig upgrades finalized with `pina release finalize`.

Drift is decided by what a field stores, not by how its type is spelled. `pina_abi::wire_type` collapses spellings that store the same bytes under the same reading — `PodU64` and `u64`, `PodBool` and `bool`, `Address` and `Pubkey`, `PodString<N>` and `String<N>`, `PodVec<T, N>` and `Vec<T, N>`, `PodOption<T>` and `Option<T>` — so respelling them consumes no version, fails no build, and leaves recorded spellings and pinned hashes unchanged. `Address` stays **distinct** from `[u8; 32]` so swapping a public key with raw bytes is caught as a breaking ABI change instead of silently breaking generated clients. Types that only share a width, such as `u64` and `i64`, are likewise a real change that needs a manual transition.

### Automatic versus manual transitions

**Automatic fixed-layout transitions produce zero checked-in `.rs` files.** Appending fields, removing fields (`--assume-removed`), renaming fields (`--rename`), growing fixed buffers, and **reordering fixed fields** (including unequal-width swaps and multi-cycles) are recorded purely in `migrations/manifest.json` with `"mode": "automatic"` and no `implementationSha256`. At compile time, `pina_macros` runs `pina_abi::plan::AutomaticMovePlan` to synthesize the byte rewrite inline with:

- self-copy elimination (stationary fields emit zero operations),
- cycle-decomposed `copy_within` moves plus a minimal stack scratch buffer bounded by `MAX_MIGRATION_WORKSPACE` (1,024 bytes),
- adjacent zero-fill coalescing, and
- consecutive automatic hop collapsing (`v_k -> ... -> v_m` folded into one direct move plan).

**Manual transitions** are generated only when no unambiguous automatic byte rewrite exists — type changes (such as `u8` → `u16` or `Address` ↔ `[u8; 32]`), compact-layout transitions (Fixed → Compact, Compact → Fixed, Compact → Compact), or adding an argument to an enveloped instruction. `pina migrations create` scaffolds a single checked-in file at `migrations/transitions/<kind>_<width>_<hex>/vN_to_vM.rs` marked with `TODO(pina-manual-migration)`, which blocks builds and `pina migrations check` until you implement the body and re-run `create` to record its `implementationSha256`.

For every account whose source maximum size is `<= MAX_MIGRATION_WORKSPACE` (1,024 bytes), `pina migrations create` scaffolds a **typed** transition so you convert generated `From` / `To` views rather than raw byte offsets:

- **Fixed → Fixed:** `pub(crate) fn migrate(from: &From, to: &mut To)`
- **Compact → Fixed:** `pub(crate) fn migrate(from: &From<'_>, to: &mut To)`
- **Fixed → Compact:** `pub(crate) fn target_size(from: &From) -> Option<usize>` and `pub(crate) fn migrate(from: &From, to: &mut Writer<'_>)`
- **Compact → Compact:** `pub(crate) fn target_size(from: &From<'_>) -> Option<usize>` and `pub(crate) fn migrate(from: &From<'_>, to: &mut Writer<'_>)`

For compact destinations, `Writer<'_>` is `pina::CompactMigrationWriter<'_, To>`, whose `.write(ToPatch::new()...)` initializes the destination through the generated `ToPatch`, restores the discriminator bytes, and zeroes any trailing slack bytes. For enveloped instructions, manual transitions use `pub(crate) fn migrate(from: &From, to: &mut To) -> bool`, returning `false` to reject unsupported historical requests. Accounts whose source maximum size exceeds `MAX_MIGRATION_WORKSPACE` (1,024 bytes) fall back to raw `&mut [u8]` slice stubs (`SOURCE_SIZE` / `DESTINATION_SIZE` / `WORKING_SIZE` or `target_size` / `working_size`, plus `migrate(data: &mut [u8])`).

### Instructions: a snapshot unless they opt in

An instruction covered by `auto` keeps its plain wire format, `[discriminator][payload]`, and the manifest records exactly one version of it with `"envelope": false`. The snapshot is a gate, not a history:

- The proc macro compares the struct with the snapshot and fails the build when they drift.
- While nothing is published, `pina migrations create` replaces the snapshot with the current struct.
- Once published, a payload change fails with `PublishedPayloadChanged`, because no byte tells the program which layout a client sent. Declare a new discriminator for the new payload, or restore the published fields.
- Appending optional accounts to a published snapshot is allowed: `create` extends its process contract in place without consuming a version, and older clients simply omit the new slots.
- A published snapshot cannot gain an envelope (`EnvelopeAddition`), because existing clients send no version byte. Declare a new discriminator for the migration-aware instruction.
- An instruction that stops asking to be recorded (`migrations = false`, or an `auto` policy that no longer covers instructions) leaves a stale snapshot behind. `pina migrations check` fails with `StaleSnapshot` and `create` releases it; nothing on the wire changes.

An instruction that must keep accepting older payloads under one discriminator opts into full migrations with `#[instruction(discriminator = X, migrations)]`. It carries the envelope `[discriminator][version][payload]`. `create` never zero-fills an added instruction argument, because the handler could not tell that default from a value a client sent: a transition that adds an argument or changes a field's type scaffolds a typed manual transition at `migrations/transitions/instruction_<width>_<hex>/vN_to_vN+1.rs` (`pub(crate) fn migrate(from: &From, to: &mut To) -> bool`). A transition that only moves, reorders, or drops bytes stays automatic and is synthesized inline at compile time with no `.rs` file.

An envelope is part of the wire format, so it can change only before publication. When the source stops asking for an envelope the manifest records, the macro fails the build: "removing an envelope is a wire-format change that `pina migrations create` must record deliberately". Before publication, `pina migrations create` then records the instruction as a snapshot again; after publication it fails with `EnvelopeRemoval`. An explicit `migrations = false` on an enveloped contract is always rejected.

### Events: versioned, not migrated

Transaction logs are immutable, so an event is never converted. An event with `migrations`, or covered by `auto`, carries the envelope `[discriminator][version][payload]`. The program emits only the current version. Changing a published event's schema appends a version with its own schema and writes no transition file; there is no `migrations/transitions/event_*` directory. Generated clients decode each version with that version's schema, as described in [Generated client helpers](#generated-client-helpers).

### Reusable `#[pod]` types

Any `#[pod]` struct or unit enum referenced (directly or transitively) by a tracked account, instruction, or event is recorded in `manifest.definedTypes` and included in that contract version's `schemaSha256`. Unreferenced `#[pod]` helper types are omitted.

- **Adding a `#[pod]` field to an account**: for an eligible fixed-layout transition, `pina migrations create` synthesizes an automatic zero-fill transition when the added field's complete storage representation allows all-zero bytes (for example, 0-based unit enums and `Option<NonZeroEnum>` zero-fill safely, whereas direct non-zero `#[pod]` unit enums or non-empty arrays of them require a manual transition). Compact accounts always receive a manual transition.
- **Evolving a published `#[pod]` type**: once any contract version referencing a `#[pod]` type is published, that `#[pod]` definition is **immutable**. Editing a published `#[pod]` struct or enum in place fails closed during `pina migrations create` (because mutating it would alter historical versions that share its name). Keep `<Name>` unchanged and introduce a new `#[pod]` type (such as `<Name>V2`): for migratable accounts and migratable (`migrations`) instructions, switch the contract field to `<Name>V2` and Pina retains `<Name>` in `manifest.definedTypes` for historical versions while scaffolding a manual transition; for published events, switching the field appends a new version without a transition file; for published snapshot instructions (which carry no version envelope), changing the payload fails with `PublishedPayloadChanged` and requires a new discriminator.

### Persisted answers

Disambiguation answers do not have to travel as flags every run. A `[migrations.answers]` table in `pina.toml` persists them for the whole checkout:

```toml
[migrations.answers]
rename = ["value:points"]
assume_removed = []
```

`create` consults the table before prompting, command-line flags override it per field, and a flag that contradicts a persisted rename (for example `--assume-removed value` when the file renames `value`) fails closed. Fresh clones and CI therefore replay an answer made locally without anyone re-deriving flag lists, and `--json` failures print a machine-actionable envelope carrying the message plus the exact outstanding questions.

## Runtime flow inside the program

This is the generated dispatcher's decision tree for one invocation of an instruction that opts into migrations. An instruction recorded as a snapshot has no version to inspect: the dispatcher parses its payload directly, and only the account branch applies.

```text
                transaction arrives
                        │
                        ▼
        ┌───────────────────────────────┐
        │ read discriminator, dispatch   │
        │ to the instruction             │
        └───────────────┬───────────────┘
                        ▼
        ┌───────────────────────────────┐
        │ inspect instruction version    │
        │ (one read after the disc)      │
        └───────┬───────────┬───────────┘
        current │    stale   │   future/corrupt
                ▼           ▼               ▼
      ┌──────────────┐ ┌──────────────────┐ ┌────────────────┐
      │ validate &   │ │ normalize:       │ │ reject now —   │
      │ run handler  │ │ zero workspace,  │ │ no trial       │
      │ (hot path:   │ │ walk adjacent    │ │ decoding       │
      │ no history   │ │ payload steps,   │ └────────────────┘
      │ scans)       │ │ validate each,   │
      └──────┬───────┘ │ commit current   │
             │         │ version marker    │
             │         └────────┬─────────┘
             │                  ▼
             │    ┌───────────────────────────────┐
             │    │ for each migratable account   │
             │    │ the route touches:            │
             │    │                               │
             │    │  version == current?          │
             │    │    yes → validate, done       │
             │    │    no  → PLAN                 │
             │    │      (validate exact source   │
             │    │       shape, owned detached   │
             │    │       state, no borrows)      │
             │    │          │                    │
             │    │          ▼                    │
             │    │    need growth & rent?        │
             │    │      yes → explicit capped    │
             │    │      payer transfers deficit  │
             │    │          │                    │
             │    │          ▼                    │
             │    │    RESIZE → APPLY (infallible)│
             │    │    → VALIDATE destination     │
             │    │    → WRITE version → re-      │
             │    │    VALIDATE                   │
             │    │          │                    │
             │    │          ▼                    │
             │    │    next adjacent version      │
             │    │    until current              │
             │    └──────────────┬────────────────┘
             │                   │
             └────────┬──────────┘
                      ▼
        ┌───────────────────────────────┐
        │ run current handler with      │
        │ current types only            │
        └───────────────────────────────┘

The version envelope supports `u8`, `u16`, and `u32` encodings (program-wide, `u8` by default) — never `u64`.

  failure BEFORE first mutation  → ordinary ProgramError
  failure AFTER first mutation   → instruction ABORTS (never a
                                   catchable error) so the transaction
                                   rolls back every resize, transfer,
                                   and byte write together
```

Accounts in one instruction migrate independently — a mixed set (`Profile@v0`, `Journal@v1`, …) each climb their own ladder atomically within the same invocation.

The payload normalization is generated, not written in the handler. `#[discriminator(entrypoint)]` routes every instruction the manifest records with an envelope through that instruction's generated `process_versioned`, which converts a historical payload into the current layout and then calls `ProcessAccountInfos::process_from_version(self, data, source_version)`. The default implementation forwards to `process(data)`, so a handler reads `data` as the current layout. Override `process_from_version` only when the handler must tell a field a transition filled in from one the client sent. A program with a hand-written dispatcher calls `<Instruction>::process_versioned(parsed_accounts, data)` itself, and `pina::normalize_instruction_data` returns a `NormalizedInstruction` (`as_bytes()`, `source_version()`, `was_migrated()`) for manual use.

## What is expected from each side

|                     | Client (generated)                                                   | Program (generated + handler)                                                                                                   |
| ------------------- | -------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| Version envelope    | writes its frozen version automatically; caller never sees it        | reads it before any payload decode                                                                                              |
| Account data        | never migrates, never rewrites; **refuses to decode** other versions | migrates on demand, on-chain, in-transaction                                                                                    |
| Instruction payload | encodes args in its version's shape                                  | normalizes stale payloads of an instruction that opts into migrations; a snapshot-only payload never changes once published     |
| Events              | decodes each record with the schema of the version that emitted it   | emits only the current version                                                                                                  |
| Rent for growth     | supplies an explicit payer account when the instruction declares one | transfers only the deficit, capped, never refunds                                                                               |
| Old clients         | keep sending their old bytes unchanged                               | are the reason the whole system exists                                                                                          |
| Breaking cases      | —                                                                    | fail closed: unknown/future versions, privilege changes, unprovable process changes are rejected or require a new discriminator |

## Paying for growth

Migration that only moves bytes is free beyond compute. Migration that makes an account **bigger** must also make it rent-exempt at its new size, and that lamports transfer happens inside the touching transaction:

- the program transfers only the **deficit** (rent-exempt minimum at the new size minus what the account already holds), never more;
- the payer is the instruction's declared migration payer — a transaction signer, or one of the program's own PDAs signing through `invoke_signed`;
- the transfer is capped by the `max_lamports` budget the program passes to the executor. An undersized budget fails the whole transaction with `MigrationLamportBudgetExceeded` — nothing is half-migrated — but the account also stays stale until the budget is raised, so size it deliberately. The error names the budget to raise, and `pina migrations create` quotes the same deficit figure before you deploy.

A planning figure for that budget: rent exemption costs about **6,960 lamports per byte** (3,480 lamports per byte-year at the two-year exemption threshold), so growing an account by _N_ bytes needs roughly `N × 6,960` lamports of head room on top of what the account already holds. `pina migrations create` prints a warning with the exact growth and estimate whenever a transition grows an account or keeps a compact (capacity-driven) layout, and `pina migrations status` combines those rent figures with static SBF compute-unit estimates from `pina profile` into a pre-deploy cost preview per contract, per instruction, and for the program's most expensive touching transaction.

The executor keeps the workspace, realloc-growth, and lamport budgets as separate codes, so each failure names one fix:

| Failure condition                                                                                | Code                             | Remedy                                                                                                                                                                              |
| ------------------------------------------------------------------------------------------------ | -------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| The stale account is more than `MAX_INLINE_STEPS` versions behind (or `max_steps == 0`)          | `MigrationUnavailable`           | Advance the account across multiple transactions with the chunkable reserved `Migrate` instruction (`max_steps: u8`) or `MigrateAccount::invoke_chunked` / `invoke_signed_chunked`. |
| The normalization workspace cannot hold the generated transition                                 | `MigrationWorkspaceExceeded`     | Keep the generated workspace at or below `MAX_MIGRATION_WORKSPACE` (1,024 bytes).                                                                                                   |
| One instruction would grow the account by more than `MAX_PERMITTED_DATA_INCREASE` (10,240 bytes) | `MigrationAccountGrowthExceeded` | Publish intermediate versions so each transition migrates in a separate transaction; no budget raises this.                                                                         |
| The rent deficit exceeds the program's `max_lamports` budget                                     | `MigrationLamportBudgetExceeded` | Raise the program's `max_lamports` constant to cover the quoted deficit.                                                                                                            |

The growth check covers the whole supported ladder, not one hop: the executor captures the account size before the first step, so a v0 account walking two individually sub-limit transitions can still cross `MAX_PERMITTED_DATA_INCREASE` in one instruction. `pina migrations create` warns on that cumulative worst case, and publishing an intermediate version only resets the cap when it migrates in its own transaction.

Two consequences follow from the payer model:

1. **An old client cannot fund growth.** A client generated before the instruction gained its optional `migrationPayer` slot submits without a payer; if the account it touches now needs rent, that transaction fails with `MigrationRequired`. The fix is a current client or the reserved `Migrate` instruction — by design, rent is never taken from an account the client did not offer.
2. **The compute bill lands on the touching transaction.** A stale account pays its ladder's compute cost inside whichever transaction finds it, and `MAX_INLINE_STEPS` (at most 8 adjacent transitions) bounds how many steps an inline `MigrateAccount::invoke` call may execute in one instruction. Accounts further behind than that fail inline with `MigrationUnavailable` rather than silently burning the budget; instead of stranding, callers advance them cleanly across multiple transactions using the chunkable reserved `Migrate` instruction (passing an optional trailing `max_steps: u8`) or `MigrateAccount::invoke_chunked` / `invoke_signed_chunked` (which returns `AccountMigrationOutcome::PartiallyMigrated` after committing each validated intermediate version).

### The reserved Migrate instruction

Pina reserves the all-ones value of every instruction discriminator width (`0xff`, `0xffff`, `0xffff_ffff`, `0xffff_ffff_ffff_ffff`) for a framework migration instruction; `#[discriminator]` rejects user variants that claim it at compile time. A program with migratable accounts wires the reserved route before parsing its own instruction enum:

```rust,ignore
if is_migrate_instruction(data) {
    return process_migrate(program_id, accounts, data);
}
```

The trigger must match the program's own discriminator width. `is_migrate_instruction` tests one byte, so a program whose instruction enum uses `primitive = u16` (or `u32`, or `u64`) matches with `is_migrate_instruction_u16` (or `_u32`, `_u64`) instead — the one-byte helper never matches a two-byte `0xffff`, which would leave the reserved path unreachable. Generated entrypoints select the matching helper from the enum's `primitive`, so `#[discriminator(entrypoint)]` needs no hand-written guard at all.

Its account layout is `[payer, systemProgram, ...accounts]`. Slot 0 is a writable payer funding every rent deficit (or the program address when the invocation needs no funding), slot 1 is the system program the rent transfers invoke, and every trailing slot is a program-owned, self-describing migratable account in **any order**, including repeated instances of the same account type. An optional trailing `max_steps: u8` byte (`1..=255`) in instruction data caps how many adjacent versions each account advances in one transaction, letting arbitrarily long ladders advance cleanly across multiple transactions.

**The ladder is derived, not declared.** `#[discriminator(entrypoint)]` wires the route on its own: every enveloped account contract recorded in `migrations/manifest.json` is matched by discriminator at runtime. Declaring a contract list is optional and only needed when restricting which contracts the reserved route accepts:

The route calls the resize executor, so a program that serves migrations needs `pina`'s `account-resize` feature. `pina init` scaffolds it; the generated code names it when it is missing.

```rust,ignore
#[discriminator(entrypoint)]
pub enum Instruction { /* … */ }

// Optional lamport cap for payer-funded growth:
#[discriminator(
	entrypoint,
	migrations_max_lamports = MAX_INLINE_MIGRATION_LAMPORTS,
)]
```

`migrations_max_lamports` is optional and defaults to zero. Declare an explicit cap to permit payer-funded growth; without one, only migrations needing no payer transfer can run. The cap covers the total lamports the reserved instruction may transfer across all passed accounts. Allocation growth limits do not bound an existing account's rent deficit, so even a small increase can require substantial funding. `MigrateAccount` and `MigrateContext` also treat `max_lamports: None` as zero. Any slot holding the program address is skipped as an omitted placeholder, so a client sends only the accounts it needs. `MigrateContext` validates ownership, rejects duplicated account slots and payer aliasing, dispatches every account by discriminator through `for_each_account`, and runs each slot through the same `MigrateAccount` executor — the same step, growth, and lamport caps as the inline path (or the caller-provided `max_steps` cap when chunking).

That makes the client flow explicit: when an account is stale and the business instruction cannot carry a payer, send `Migrate` until the account reaches the current version. If a single chunk (defaulting to at most `MAX_INLINE_STEPS = 8` steps, or `maxSteps` when specified) finishes the ladder, you can prepend `[Migrate { payer, accounts }, …real instructions]` in the same transaction — the payer authorizes exactly the migration cost, and the real instruction observes current data or the whole transaction fails. When an account is further behind than one chunk can advance, submit the partial chunks in their own transactions first and confirm each before refetching; putting a business instruction in the same transaction as an unfinished chunk would reject the still-stale account and roll back that chunk's progress.

### Reading without migrating

Migration is a mutation, and the runtime forbids writes and resizes on a read-only account. A program that only reads a stale account therefore has no migration path in that instruction. Generated account code offers a read-only alternative: `<Account>::with_versioned_account(account, program_id, callback)` checks the runtime account owner, validates the exact representation named by the version envelope, and holds an immutable borrow through the callback. It never rewrites, resizes, or clears anything, and it never requires a writable borrow; foreign owners, foreign discriminators, unknown versions, future versions, and malformed lengths all fail closed.

The generated `<Account>Versioned` enum has one variant per historical version plus `Current`, so the caller must handle every stored representation:

```rust,ignore
State::with_versioned_account(account, &ID, |state| match state {
    StateVersioned::V0(view) => read_v0(view),
    StateVersioned::V1(view) => read_v1(view),
    StateVersioned::Current(view) => read_current(view),
})?;
```

Pass the trusted program ID that owns the account. Check any required account address, PDA derivation, or authority relationship separately before trusting its fields: ownership alone does not identify a particular account.

`<Account>::try_from_bytes_versioned(bytes)` remains available for byte decoding. It cannot authenticate the source of those bytes. When using it with an `AccountView`, call `account.assert_owner(&ID)?` before `account.try_borrow()?`, and validate the required address or PDA. A matching discriminator and version do not prove ownership. Prefer `with_versioned_account` for on-chain reads so ownership validation and borrowing stay together.

**This is a deliberate trade-off, not a replacement for migration.** A program that reads historical layouts must handle two (or more) representations in its business logic, which is exactly the branching the migration system exists to remove. Treat the view as the complement for read-heavy accounts whose one-time writable touch is genuinely hard to schedule; the reserved `Migrate` instruction remains the primary fix. The accessor is generated only for accounts declared with `migrations`.

### Generated client helpers

Generated clients turn that flow into a one-call routine. Next to each migratable account module the TypeScript, Dart, and Rust clients emit:

- a `<Account>MIGRATION_VERSION` constant — the schema version the client was generated from;
- the generic `needsMigration` envelope check is that per-account helper (`stateNeedsMigration` for a `State` account, and so on);
- `<account>NeedsMigration(bytes)` — a cheap envelope check that returns true only when the bytes name this account's discriminator and a version older than the client's schema. Future versions and foreign discriminators return false; the decoder explains those when the account is decoded.

The clients also emit a self-describing, chunkable `Migrate` instruction composer (TypeScript `getMigrateInstruction`, Dart `getMigrateInstruction`, Rust `Migrate::new().instruction()`). In the `Migrate` composer, the payer and system program slots are always sent, `systemProgram` defaults to the system program because the program rejects anything else in slot 1, `accounts` accepts any mix and count of stale accounts in arbitrary order, and optional `maxSteps` (`1..=255`) caps steps per transaction. Because a chunked `Migrate` returns success after advancing up to its step cap (even when more versions remain), confirm each chunk and refetch until `needsMigration` is false before decoding or retrying:

```ts
let account = await fetchEncodedAccount(rpc, address);
while (account.exists && stateNeedsMigration(account.data)) {
	// `getMigrateInstruction` returns a complete instruction; add it to a
	// transaction message like any other. Pass `maxSteps` to chunk long ladders.
	await sendAndConfirm(getMigrateInstruction({ accounts: [address], payer }));
	account = await fetchEncodedAccount(rpc, address);
}
// now decode `state` and send the real instruction
```

`migrateIfNeeded` — fetching, checking, and migrating in one call over an RPC handle — is designed in [ADR 0008](../adrs/0008-migration-ux-and-legacy-adoption.md).

Versioned **events** are decoded, never converted. The IDL lists each earlier version of an event as its own event node named `<Event>V<n>` (for example `ValueChangedEventV0`), with that version's schema and codec, next to the current event. The program-level log parser (`parse<Program>EventsFromLogs` in TypeScript and Dart) dispatches each record by discriminator and version to the matching event and throws on a version no generated event describes — for example `event "valueChangedEvent" log carries migration version 2, which this client cannot decode; regenerate it`. A decoded record carries that version's own fields: nothing is projected into the current shape or zero-filled. In Rust, each version's `try_from_bytes` tells a stale record from a future one and names the event generated for the other version. The parser also attributes each line to the program that emitted it by following the transaction's `invoke`/`success` frames, so pass it a transaction's complete, ordered logs. Clients render these decoders from the IDL alone; the migration manifest is read only when the IDL is generated.

## The sweep instruction

A typed reader refuses a stale account: `as_account`, `as_account_mut`, and `validate_account_data` all inspect the version envelope and return `MigrationRequired` for anything older than the program's current schema. The refusal happens wherever the handler loads the account, and it does not care whether the account was passed writable or read-only. Migration itself does care: `MigrateAccount` asserts writability and program ownership before it inspects a single byte, because the executor may rewrite, resize, and fund the account. An instruction that treats a migratable account as read-only therefore has no way to bring it current, and keeps failing until some other transaction migrates the account once. The **sweep instruction** is that other transaction: one instruction whose only job is putting migratable accounts in a writable position and running the executor on each.

### The instruction

Write one sweep per program with its own discriminator. Every migratable account appears as an optional, writable view, the payer funding growth appears once, and the system program the rent transfers invoke is declared:

```rust,ignore
#[discriminator]
pub enum SwapInstruction {
	Swap = 0,
	SweepAccounts = 1,
}

#[derive(Accounts)]
pub struct SweepAccounts<'a> {
	/// Writable signer funding every rent deficit, usually the fee payer.
	pub payer: Option<WritableSignerAccount<'a>>,
	/// The system program every growth transfer invokes.
	pub system_program: ReadonlyAccount<'a>,
	/// Every migratable account this program owns, writable and optional.
	pub state: Option<WritableAccount<'a>>,
	pub profile: Option<WritableAccount<'a>>,
	pub vault: Option<WritableAccount<'a>>,
}

impl<'a> ProcessAccountInfos<'a> for SweepAccounts<'a> {
	fn process(self, _data: &[u8]) -> ProgramResult {
		let SweepAccounts {
			payer,
			system_program,
			state,
			profile,
			vault,
		} = self;
		system_program.assert_program(&system::ID)?;
		let payer = payer
			.as_ref()
			.map(|account| account.as_unchecked_account_view());

		if let Some(state) = state {
			MigrateAccount {
				account: state.into_unchecked_account_view_mut(),
				payer,
				program_id: &ID,
				max_lamports: Some(MAX_MIGRATION_LAMPORTS),
			}
			.invoke::<State>()?;
		}
		// The same call for profile and vault: one independent invoke each.

		Ok(())
	}
}
```

The handler is a straight line of independent calls. Each `invoke::<T>()` is complete on its own: it validates the account, plans the adjacent transitions, and commits the current version. An absent account arrives as `None` and the call is skipped, so nothing is validated, charged, or written for it. A missing middle slot still needs the program-address filler the account parser expects; trailing absent slots can be omitted.

The payer must be writable and a transaction signer, or a PDA signing through `invoke_signed`. `max_lamports` caps what one call may transfer from it, so a sweep pays at most the sum of its calls' caps — set each one deliberately.

### The client sends it first

Prepend the sweep, then send the real instruction in the same transaction:

```text
[sweep(state, profile, payer), swap(...)]
```

First, not last: instructions run in order and any failure aborts the whole transaction. The real instruction loads the stale account and fails with `MigrationRequired`, so a sweep placed after it never runs. The sweep can carry every account the transaction might touch; the real instruction then observes current bytes, or the whole transaction — migrations included — rolls back. A sweep sent alone, with no business instruction, is a maintenance transaction that pre-migrates accounts ahead of future use. That standalone form is the only trailing sweep worth sending.

### What happens per account

| Account state    | What the sweep call does                                                                                                                                               |
| ---------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Absent           | Skipped by the handler; nothing is validated, charged, or written                                                                                                      |
| Already current  | Ownership, writability, and discriminator checks, a version-envelope inspection and current-layout validation; no writes, no rent, no CPI — safe to send speculatively |
| Stale, same size | Planned from the exact historical layout, rewritten in place, destination validated, current version committed                                                         |
| Stale, growing   | The payer transfers only the rent deficit for the size the step needs, capped by `max_lamports`; the account is resized, rewritten, and the version committed          |
| Stale, shrinking | Rewritten and shrunk; every lamport stays in the account, there is no refund today                                                                                     |
| Any step fails   | The instruction fails and the transaction rolls back, including sweeps that already completed in the same instruction                                                  |

The failures are sharp and in front of the first mutation:

- a growing step with no payer fails with `MigrationRequired`; a deficit above `max_lamports` fails with `MigrationLamportBudgetExceeded` — the account stays stale, nothing is half-migrated;
- a read-only or foreign-owned account fails the writability or ownership assertion before the version is even read, and a wrong discriminator fails with `InvalidAccountData`;
- a version newer than the program's current schema fails with `InvalidMigrationVersion` instead of guessing at the layout.

### Why it is safe to expose

Every account is owner-checked and writability-checked before anything is inspected. Transition planning validates the exact historical shape and accepts only adjacent steps the published history proves; the destination representation is validated before the current version marker is committed, and an invariant failure after the first byte or lamport moves aborts the instruction instead of returning an error the caller could catch. The payer can only add lamports — the deficit, never more than `max_lamports` — and shrinking never moves lamports at all. Because each caller supplies the payer it wants to charge, a sweep cannot spend an account its sender did not offer: nobody can be made to fund someone else's migration.

### Forward compatibility

The reserved `Migrate` instruction above is the framework-owned instance of this pattern. `MigrateContext` runs the same `[payer, systemProgram, …accounts]` layout through the same `MigrateAccount` executor, skipping program-address placeholders and dispatching each remaining account by discriminator via `for_each_account` (with optional `max_steps` chunking), so it is also a self-describing sweep. Note that a chunked `Migrate` returns success after advancing up to its step cap (even when more versions remain), so callers must confirm each chunk and refetch until the account is current before submitting a business instruction (a business instruction that rejects a still-stale account in the same transaction also rolls back the preceding chunk). Generated clients emit a `Migrate` composer and the per-account `needsMigration` checks, so the standard sweep needs no hand-composed metas; the one-call `migrateIfNeeded` wrapper is tracked in #339. A hand-written sweep stays compatible with that route because it drives the same executor and produces exactly the same account state. Prefer it when the handler needs policy the generated route does not carry — extra gates, per-account caps, or a different payer rule — and prefer the reserved instruction when it does not.

## The four scenarios

### 1. Current client → current program (the hot path)

```text
client encodes v_N payload ──► program sees version == current
                                   │
                                   ▼
                          validate current shape
                                   │
                                   ▼
                          handler runs — zero
                          migration work done
```

For an enveloped contract, one version comparison is the entire overhead. A snapshot-only instruction has no version to compare.

### 2. Old client → updated program (the migration path)

```text
old client encodes v_0 payload
        │
        ▼
program sees 0 < current ──► stale
        │
        ▼
normalize payload: v_0 → v_1 → … → v_N
(zeroed workspace, each step validated,
 current marker committed last)
        │
        ▼
migrate every stale account the route touches
(plan → fund → resize → apply → validate → commit,
 one adjacent step at a time)
        │
        ▼
current authorization + business logic run
with current types
        │
        ▼
success: one transaction did everything
failure anywhere: everything rolls back
```

The old client cannot tell that anything happened. This is the property the whole design protects: **backwards compatibility is the default, and the program owns it.**

The payload step runs only for an instruction that opts into migrations. A snapshot-only instruction cannot change its payload after publication, so an old client's request is already in the current layout and only the account steps apply.

### 3. Old client → rolled-back program (the honest limit)

Rolling back the _binary_ to a previous executable does not roll back accounts. Accounts written by version N carry `N`; a program compiled when `current == N-1` sees those as **future** versions and rejects them without trial decoding. The supported rollback is redeploying an executable built from the current manifest history (an old _binary_ with the current _ABI_), which keeps every live account readable. This is a deliberate security stance, not an implementation gap: silently guessing at newer layouts would let a rolled-back program misinterpret post-rollback data.

### 4. Where the migration lives: program or client?

**Implemented: the program.** Inline, on-demand, per-account — the transaction that touches a stale account performs its migration before the handler runs, funded by the payer that transaction already declared.

**Implemented: the reserved prefix and client helpers.** A program auto-wires the reserved chunkable `Migrate` instruction (see [The reserved Migrate instruction](#the-reserved-migrate-instruction)), and generated TypeScript, Dart, and Rust clients already emit per-account `<account>NeedsMigration(bytes)` checks and the `getMigrateInstruction` / `Migrate::new().instruction()` composer so callers can migrate stale accounts (chunked across transactions when needed, or prepended as `[Migrate { payer, accounts }, …real instructions]` when one chunk finishes the ladder) without adding a `migration_payer` slot to every business instruction. A higher-level `migrateIfNeeded` RPC convenience wrapper that fetches, checks, and submits `Migrate` automatically remains tracked in [#339](https://github.com/pina-rs/pina/issues/339).

## Version exhaustion

Run out of versions and nothing can fix it afterwards. Two facts decide how much this matters.

**Versions are counted per contract, not per program.** Every account, instruction, and event owns an independent history that starts at `0`, keyed by its own discriminator in `migrations/manifest.json`. A snapshot-only instruction never consumes a version. A program can hold one account at version `3` and another still at `0`; they do not share a counter, and exhausting one says nothing about the rest. So the budget is "255 versions of _this one contract_", not "255 versions of the program".

**The width is program-wide and freezes at the first freezing publication.** `pina migrations create --version-type` records one width for every contract as `versionType` in the manifest, and a later run without the flag keeps it. Before the first freezing release the width is still yours to choose: `pina migrations create --version-type u16` rewrites it in place, because every history is still a single draft. Once a freezing receipt or pending record exists the width is frozen, and the flag fails with "Migration version encoding is frozen as u8 because a deployment published it, so it cannot become u16". After the first freezing release there is no widening path.

That combination makes `u8` the right default. 255 versions of a single account type is not a realistic lifetime for a program that migrates sensibly, and it costs one byte per enveloped account; `u16` costs two and is worth choosing up front only if you expect a single contract to exceed 255 revisions.

`pina migrations status` reports the remaining budget per contract together with pre-deploy rent and static SBF compute-unit cost previews so drift toward the ceiling or budget caps is visible before release:

```text
account State v3 (published, 252 version(s) remaining)
instruction InitializeInstruction (published, snapshot without envelope)
```

For day-to-day maintenance and release operations, Pina also ships:

- `pina migrations inspect <ADDRESS>` — reads a live account over RPC and reports its stored version, pending transition count, and estimated rent deficit;
- `pina migrations sync` — rewrites checked-in migration documents at the current `abiVersion` (`"0.22"`);
- `pina abi layout [--json]` — prints derived byte offsets, fixed sizes, and compact layout descriptors from `migrations/manifest.json`;
- `pina release prepare|rehearse|ship|finalize --env <NAME>` — drives the 4-stage release pipeline using `[environments.<name>]` profiles (`freeze_migrations`, `deploy_mode`, `bufferAddress`, and `environment` metadata in `migrations/publications.json`).

### When a contract does reach its ceiling

`pina migrations create` fails closed with `VersionExhausted` rather than wrapping. There is no silent reuse of version numbers, and the on-chain side rejects out-of-range versions via `try_from_u32` instead of truncating, so a wrapped version can never be written or misread.

The remedy is a **successor contract**, not a larger counter:

1. Declare a new discriminator variant for the successor account and give it a fresh version-0 history. It is a new contract identity, so it gets its own full budget.
2. Add a bridge instruction that loads the exhausted account through the current loaders and writes the successor account, then closes or drains the old one.
3. Migrate accounts lazily: the bridge runs once per account, driven by a client sweep, the same way the reserved `Migrate` route works.

Old history cannot be pruned to make room. A program cannot enumerate its own accounts — Solana offers no such primitive — so retiring history requires an external proof that every account of that type has been converted. Plan the successor before the ceiling, because the bridge needs the old layout to still be readable by the binary you ship.

## Seeing it live

The whole of this page runs for real in the ten-deployment walkthrough:

```bash
pnpm walkthrough:migrations            # full run, ~3 minutes
pnpm walkthrough:migrations -- --from-step 6 --to-step 8 --keep
```

It scaffolds a program, evolves it through ten published generations (add field, rename through the question flow, type change via a typed manual transition, compact growth, payload growth, appended optional accounts, event growth, acknowledged removal, full-ladder replay), deploys each one to an isolated Surfpool network, regenerates every client each time, and proves that step-1 clients keep submitting successfully against the step-9 program with their data preserved.
