# Migrations

ABI migration is opt-in and program-owned. Enveloped accounts migrate in-place inside the transaction that touches them, and enveloped instruction payloads are normalized before their handler runs. Snapshot-only instructions under `auto` keep `[discriminator][payload]` without a version byte, and events are versioned so clients decode each historical version with its own schema. Clients never migrate state themselves and never pass a schema version.

## Wire envelope

Every enveloped contract writes:

```text
[discriminator][schema version][payload]
```

| Kind                             | Envelope                        | History                                                 |
| -------------------------------- | ------------------------------- | ------------------------------------------------------- |
| Account (`migrations` or `auto`) | yes                             | every version, adjacent transitions                     |
| Instruction under `auto` only    | no — `[discriminator][payload]` | one snapshot, `"envelope": false`, no transitions       |
| Instruction with `migrations`    | yes                             | every version, adjacent transitions                     |
| Event (`migrations` or `auto`)   | yes                             | every version, each with its own schema, no transitions |

- The version sits immediately after the discriminator, is little-endian, and is injected by macros from `migrations/manifest.json` — application source never declares version numbers.
- Versions are tracked independently per contract starting at `0`.
- The version width is program-wide and recorded as `versionType` in `migrations/manifest.json`: `u8` (default and recommended — 255 versions per contract), `u16`, or `u32`. Set it with `pina migrations create --version-type <WIDTH>`. `u64` is rejected (discriminator width is a separate setting that does support `u64`).
- While nothing is published (no receipt and no pending deployment), `--version-type` updates the width in place. The first persistent publication freezes it permanently.

## Opting in

Per contract, add `migrations` (or `migrations = true`) to the schema attribute (`migrations = false` opts a contract out of an `auto` policy):

```rust
#[account(discriminator = AccountType::Profile, migrations)]
#[instruction(discriminator = Instruction::Update, migrations)]
#[event(discriminator = EventKind::Changed, migrations)]
```

`#[discriminator(entrypoint)]` automatically wires the self-describing, chunkable reserved `Migrate` instruction (`0xff` for `u8` discriminators, with optional trailing `max_steps: u8` byte) using the account contracts recorded in `migrations/manifest.json`. Callers may pass any mix and count of stale accounts in arbitrary order. Set `migrations_max_lamports` to cap payer-funded rent transfers (default is `0`):

```rust
#[discriminator(entrypoint)]
pub enum ProgramInstruction {
	// ...
}

// Optional lamport cap for payer-funded growth:
#[discriminator(entrypoint, migrations_max_lamports = 20_000)]
```

The reserved `Migrate` route requires the `account-resize` feature on `pina`. Only one discriminator enum per program may declare `entrypoint`.

To opt whole contract kinds in via `migrations/manifest.json`:

```sh
pina migrations create --auto true  # or --auto accounts,events,instructions | false
```

- `--auto` accepts `true` (`all`), `false` (`none`), or a comma-separated list of `accounts`, `events`, and `instructions`. Running `create` without `--auto` preserves the recorded policy.
- The policy and version width live exclusively in `migrations/manifest.json` (never in `pina.toml`). Pina's macros embed `include_bytes!(...migrations/manifest.json)` directly so Cargo tracks manifest changes automatically.
- Stripping an envelope recorded in the manifest (via `migrations = false` or dropping a kind from `--auto`) fails with `EnvelopeRemoval`: removing a wire envelope is a breaking wire change.

### Snapshot-only instructions (`auto` without `migrations`)

An instruction covered by `auto` without `#[instruction(..., migrations)]` keeps `[discriminator][payload]` (`"envelope": false`) with a single snapshot version:

- Before publication, `pina migrations create` replaces the snapshot in place.
- After publication, changing the payload fails with `PublishedPayloadChanged`: declare a new instruction discriminator instead. A published snapshot cannot gain an envelope (`EnvelopeAddition`).
- Appending optional accounts to a published instruction (snapshot or enveloped) extends its recorded process in place without consuming a version.

## The CLI loop

```sh
pina migrations create    # snapshot source changes and generate manual transitions
pina migrations check     # non-mutating build/CI drift gate
pina migrations status    # version, publication state, and static cost preview
pina migrations sync      # create -> build -> generate for unambiguous changes
pina migrations inspect <ADDRESS> [--url <RPC>] [--json]
pina migrations reconcile [--abandon]
pina abi layout [--json]  # print byte offsets, field ranges, and schema hashes
```

- `create` writes `migrations/manifest.json`, `migrations/publications.json`, and `migrations/transitions/<contract>/vN_to_vM.rs` **only for manual transitions**. Automatic transitions (including field additions, removals, renames, swaps, and reorderings) are synthesized inline at compile time by `pina_macros` with zero generated `.rs` files. Pina's macros also emit `ABI_VERSION`, `SCHEMA_SHA256`, and compile-time layout size checks directly on every tracked struct.
- `check` verifies source schemas (including transitively referenced `#[pod]` structs and unit enums in `definedTypes`), manual transition hashes, unresolved `TODO(pina-manual-migration)` stubs, and published immutability in `publications.json`'s deduplicated `frozen` table. Drift compares wire representations via `pina_abi::WireType`, so equivalent spellings (`PodU64` vs `u64`, `Address` vs `Pubkey`, `PodString<N>` vs `String<N>`, `PodVec<T, N>` vs `Vec<T, N>`) do not trigger spurious versions, while `Address` remains distinct from `[u8; 32]`.
- `status` runs all `check` gates, prints `versionsRemaining`, and appends a static cost preview (day-one growth, worst-case inline ladder rent and static CU estimates, and `max_lamports` / `MAX_INLINE_STEPS` guidance).
- `inspect` reads an on-chain account over JSON-RPC, compares its stored version with the manifest, prints pending adjacent hops and approximate rent delta, and exits `0` when current/unknown, `1` when stale or from the future, and `2` on error.
- `reconcile --abandon` converts an ambiguous pending deployment (when a deploy process started and failed before completion) into an abandoned receipt whose pinned versions stay frozen.
- `pina abi schema --document manifest|publications` prints the Draft 2020-12 JSON Schema for the current `abiVersion`, and `pina abi layout` inspects every tracked contract version's physical byte ranges and `schemaSha256`.

### Disambiguating field changes

When a field disappears while a same-typed field appears, `create` fails closed with the exact flags:

```sh
pina migrations create --rename value:points    # preserve stored bytes
pina migrations create --assume-removed value   # discard stored bytes; new field starts zeroed
pina migrations create --manual value           # write a manual conversion for an added field
```

Persist answers for CI in `pina.toml` under `[migrations.answers]` (`rename`, `assume_removed`, `manual`). Under `--json`, `--no-interactive`, or a non-TTY environment, unanswered questions fail with exit code `1` and print `{"error": "...", "questions": [{"contract", "from", "to", "rust_type"}]}` on stdout.

### First-time envelope acknowledgement

When `create` is about to add a version envelope to an already-published contract, it fails closed with `EnvelopeAcknowledgementRequired` until confirmed explicitly:

```sh
pina migrations create --envelope-ack
```

Only pass `--envelope-ack` when the wire-format envelope addition is deliberate.

## Manifest and publication ledger

- `migrations/manifest.json` and `migrations/publications.json` carry a document-level `abiVersion` string (`"0.22"`) independent of on-chain contract versions. A document whose `abiVersion` is older than `"0.22"` or newer than the running CLI fails closed.
- `publications.json` stores immutable pins once per contract in its top-level `frozen` table (`schemaSha256`, instruction `processSha256` + `processAccounts`, and `transitionSha256` for manual transitions or renamed automatic hops). Each `receipt` records `rpcUrl`, `executableSha256`, `versions` (highest version number `u32` per contract), `freezes` (defaults to `true`; `false` for ephemeral deployments), `abandoned`, and optional `environment`. An in-flight `pending` publication record carries `cluster`, `rpcUrl`, `executableSha256`, `versions`, `pins`, `freezes`, optional `bufferAddress` (for staged multisig/Squads buffers awaiting `pina release finalize`), and optional `environment`. Never hand-edit or blank `frozen` pin lists; restore from version control if corrupted.
- Before any publication, `pina migrations create` rebinds the manifest to a new `declare_id!`. After publication, changing `declare_id!` fails with `ProgramIdentityChanged`.
- Removing a contract from source fails with `ContractRemoved`. Before any deployment, deleting `migrations/` and re-running `create` with the same `--auto` and `--version-type` re-baselines cleanly; after publication, retire contracts with a successor discriminator instead.

### Evolving `#[pod]` defined types

- `manifest.definedTypes` stores every `#[pod]` struct and unit enum transitively referenced by tracked versions; unreferenced `#[pod]` helpers are omitted.
- **Unpublished drafts**: editing a `#[pod]` type updates the draft cleanly on the next `pina migrations create`.
- **Published history is immutable**: once any contract version referencing `<Name>` is published (frozen in `publications.json`), editing `<Name>` in place fails closed in `pina migrations create`. Instead, keep `<Name>` unchanged and introduce a new `#[pod]` type (e.g. `<Name>V2`):
  - For **migratable accounts** and **migratable (`migrations`) instructions**, update the contract field to `<Name>V2`; `create` retains `<Name>` in `manifest.definedTypes` for historical versions and scaffolds a manual transition.
  - For **published events**, update the field to `<Name>V2`; `create` appends a new event version with no transition file.
  - For **published snapshot instructions** (no version envelope), switching a field to `<Name>V2` fails with `PublishedPayloadChanged`; declare a new discriminator instead.
- **Automatic zero-fill safety (fixed layouts only)**: adding a `#[pod]` struct/enum field to an eligible fixed-layout account synthesizes an automatic zero-fill transition only when the added field's complete storage representation allows all-zero bytes (for example, 0-based unit enums and `Option<NonZeroEnum>` zero-fill safely, whereas direct non-zero enums or non-empty arrays of them require a manual transition). Compact accounts always generate a manual transition.

## Synthesized vs. manual transitions

`pina_macros` synthesizes automatic fixed-layout transitions inline directly from `migrations/manifest.json` — covering field copies, shifts, zero-filled account additions, swaps, and field reorderings via a dependency-graph move planner, and collapsing consecutive automatic hops into a single step. Added instruction arguments, type changes (including switching `<Name>` to `<Name>V2`), added fields whose storage representation is not zero-safe (such as direct non-zero `#[pod]` enums or non-empty arrays of them), compact layouts, oversized swap cycles, and `--manual` answers generate a manual stub containing `TODO(pina-manual-migration)`.

If a draft's destination layout changes after you finish a manual body, `create` moves the previous body to `vN_to_vM.rs.stale` and writes a fresh stub for the new offsets. Port your logic carefully to the new layout and delete the `.stale` file — never copy the stale file back verbatim.

### Transition ABI

When the source representation fits within `MAX_MIGRATION_WORKSPACE` (1,024 bytes), manual transitions receive typed source and destination handles injected into the transition module (`From`, `To`, and for compact destinations `ToPatch<'_>` and `Writer<'_>`):

```rust
// Fixed -> Fixed account transition
pub(crate) fn migrate(from: &From, to: &mut To) {
	to.authority = from.authority;
	to.amount.set(u16::from(from.amount));
}

// Compact destination transition
pub(crate) fn target_size(from: &From<'_>) -> Option<usize> {
	To::projected_bytes(from.name().len(), 0).ok()
}

pub(crate) fn migrate(from: &From<'_>, to: &mut Writer<'_>) {
	let _ = to.write(ToPatch::new().name(from.name()).replace_tags(&[]));
}
```

- Manual account `migrate` returns `()` and must initialize every active destination field. Manual instruction `migrate(from: &From, to: &mut To) -> bool` returns `false` to reject in scratch space before dispatch.
- Transition files expand inside a nested macro module where `From` and `To` are injected in scope; reference nested `#[pod]` types with `crate::<Name>` / `crate::<Name>Zc` (and helpers like `pina::PodOption::some(...)` / `pina::PodOption::none()`). Use `pina abi layout --json` to inspect computed `schemaSha256` digests.
- The framework preserves discriminator and version envelope bytes automatically.
- Accounts whose maximum source size exceeds `MAX_MIGRATION_WORKSPACE` (1,024 bytes) fall back to raw in-place `migrate(data: &mut [u8])` (and `target_size(data: &[u8])` / `working_size(data: &[u8], target_size: usize)` for compact layouts) to stay within the SBF stack budget.
- After filling a manual transition, re-run `pina migrations create` so the manifest records the implementation's SHA-256 hash.

## Runtime behavior and budgets

- The current-version hot path is a single envelope comparison against a compile-time constant.
- Stale accounts fail current-only loaders (`as_account*`, `load_pda*`) with `MigrationRequired`. Migrate inline with `MigrateAccount` (or prepend the reserved `Migrate` instruction from the client). When migrating from a `WritableAccount` capability handle, bind `.into_unchecked_account_view_mut()` once so you can reuse the `&mut AccountView` for the typed load afterwards:

```rust
let state_view = self.state.into_unchecked_account_view_mut();
let payer = self.payer.as_ref().map(|p| p.as_unchecked_account_view());

MigrateAccount {
	account: state_view,
	payer,
	program_id: &ID,
	max_lamports: Some(MAX_INLINE_MIGRATION_LAMPORTS),
}
.invoke::<State>()?;

let mut state = state_view.as_account_mut::<State>(&ID)?;
```

- **Chunked migration across arbitrarily long ladders**: `MigrateAccount::invoke` / `invoke_signed` migrate all the way to `CURRENT_VERSION` in one call and return `MigrationUnavailable` when an account is more than `MAX_INLINE_STEPS` (8) versions behind. Use `MigrateAccount::invoke_chunked::<State>(max_steps)` or `invoke_signed_chunked::<State>(signers, max_steps)` (or the reserved `Migrate` instruction with a trailing `max_steps: u8` byte) to advance in bounded chunks across transactions. Both return `AccountMigrationOutcome<V>`:
  - `AccountMigrationOutcome::AlreadyCurrent { version }`
  - `AccountMigrationOutcome::Migrated { from, to, steps }`
  - `AccountMigrationOutcome::PartiallyMigrated { from, to, current, steps }` — committed at a validated intermediate version `to`; invoke again to finish reaching `current`.
- Size `max_lamports` for the **full multi-step ladder** a day-one account climbs (~6,960 lamports per grown byte; read exact totals from `pina migrations status`), not just one step. `max_lamports: None` treats the cap as `0`.
- For read-only accounts that cannot be migrated inline, either send `[Migrate(...), real_instruction(...)]` in one transaction or inspect historical layouts safely with `State::with_versioned_account(account.as_unchecked_account_view(), &ID, |view| ...)` (which verifies account ownership before borrowing and passes a generated `StateVersioned<'_>` enum; use `State::try_from_bytes_versioned(bytes)` only when decoding raw bytes off-chain or after explicitly validating ownership).
- For native unit tests exercising a single-step `v0 -> v1` transition on a byte buffer (without Surfpool): call `let plan = <Account>::plan_migration(&buf)?;`, read `plan.to_version()`, `plan.target_size()`, and `plan.working_size()`, resize `buf` to `working_size`, call `<Account>::apply_migration(plan.into_payload(), &mut buf)` (infallible), truncate `buf` to `target_size`, write `<Account>::write_current_migration_version(&mut buf)?`, validate `<Account>::validate_migration_destination(to_version, &buf)?`, and assert `<Account>::try_from_bytes(&buf)?`.
- Enveloped instructions routed via `#[discriminator(entrypoint)]` normalize into scratch space and invoke `ProcessAccountInfos::process_from_version(self, data, source_version)` (defaulting to `process(data)`). Hand-written dispatchers call `<Instruction>::process_versioned(accounts, data)`.
- Instruction processes remain compatible only when existing positional slots stay identical on the wire and new slots are appended at the end as `Option<...>`.

| Error                            | Raised when                                                                                            | Remedy                                                                                                      |
| -------------------------------- | ------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------- |
| `MigrationRequired`              | A stale account is loaded without migrating first                                                      | Migrate inline via `MigrateAccount` or prepend the reserved `Migrate` instruction                           |
| `InvalidMigrationVersion`        | Stored version is unknown or newer than the deployed program                                           | Upgrade the program or reject corrupt/future inputs                                                         |
| `MigrationUnavailable`           | `MigrateAccount::invoke` exceeds `MAX_INLINE_STEPS` (8), `max_steps == 0`, or compact sizing is `None` | Use `MigrateAccount::invoke_chunked` / `invoke_signed_chunked` or chunked `Migrate`, and return `Some(...)` |
| `MigrationWorkspaceExceeded`     | `WORKING_SIZE` exceeds `MAX_MIGRATION_WORKSPACE` (1,024 bytes) or caller scratch is short              | Keep transitions within the workspace cap                                                                   |
| `MigrationAccountGrowthExceeded` | Single step grows past `MAX_PERMITTED_DATA_INCREASE` (10,240 bytes)                                    | Split large growth across intermediate versions / separate transactions                                     |
| `MigrationLamportBudgetExceeded` | Cumulative rent deficit exceeds `max_lamports` / `migrations_max_lamports`                             | Raise `max_lamports` to cover the worst-case ladder reported by `pina migrations status`                    |

## Version exhaustion and limits

- Reaching a contract's version ceiling (`255` for `u8`) fails closed with `VersionExhausted`. Introduce a successor contract under a new discriminator and bridge state lazily.
- Shrinking an account never refunds lamports during migration; surplus bytes stay allocated.
- Rolling back a deployed binary does not roll back accounts written at a newer version (they become future versions rejected by the older binary).
