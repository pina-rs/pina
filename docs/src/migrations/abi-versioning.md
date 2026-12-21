# ABI document versioning

Pina's ABI document is the checked-in `migrations/manifest.json` and the publication ledger at `migrations/publications.json`. Both carry an `abiVersion` that belongs to Pina itself and has nothing to do with any user contract's on-chain version.

This page covers how that version is chosen, how older documents are normalized, what the document stores versus derives, and how its JSON Schemas are generated and published. For the runtime decision tree that governs _on-chain_ migrations, read [How ABI migrations flow](./flow.md). For the decision record behind this design, read [ADR 0009](../adrs/0009-abi-document-versioning.md).

## Three version axes

A Pina program carries three unrelated kinds of version, and confusing them is the most common source of migration bugs.

| Axis                       | Example value                 | Who owns it                   | Changes when                                     |
| -------------------------- | ----------------------------- | ----------------------------- | ------------------------------------------------ |
| On-chain contract version  | `3` (integer in the envelope) | Pina, allocated by `create`   | an enveloped contract's published schema changes |
| ABI document `abiVersion`  | `"0.22"`                      | `pina_abi`'s own release line | a breaking `pina_abi` release — and nothing else |
| `pina_abi` package version | `0.22.0`                      | the release planner           | any `pina_abi` release, including patches        |

Only the first one is written into account bytes. An ABI document upgrade never consumes an on-chain migration version, and an on-chain migration never changes `abiVersion`.

`pina_abi` is not part of the `core` release group. It releases on its own single-member group, so a CLI fix or a renderer tweak in core moves nothing here, while any `pina_abi` release cascades into a core release because `pina_cli` and `pina_macros` consume it. The contract moves deliberately and consumers follow; core releases never move the contract.

## The version value

`abiVersion` is a committed value, one line of text in `crates/pina_abi/ABI_VERSION`, embedded with `include_str!`:

```rust,ignore
pub const ABI_VERSION: &str = include_str!("../ABI_VERSION").trim_ascii_end();
```

The file is pinned to `pina_abi`'s `major.minor` and is allowed to **lead** the crate. A shape-changing pull request advances the file while `Cargo.toml` still reads the old version — the pre-release window — and the release planner's bump catches the crate up. A compile-time derivation from `CARGO_PKG_VERSION` cannot express that pre-release lead state; [ADR 0009](../adrs/0009-abi-document-versioning.md) records the full reasoning.

### Pre-1.0 bump semantics

While the major is `0`, the release planner shifts bump severity: a `breaking` changeset advances the minor, a `feat` or `fix` advances only the patch. Since `abiVersion` keeps `major.minor`, only a `breaking` changeset moves it:

| changeset on `pina_abi` | crate version       | `abiVersion` |
| ----------------------- | ------------------- | ------------ |
| `breaking`              | `0.22.0` → `0.23.0` | `"0.23"`     |
| `feat`                  | `0.22.0` → `0.22.1` | `"0.22"`     |
| `fix`                   | `0.22.0` → `0.22.1` | `"0.22"`     |

The version moves if and only if the contract moved. This property is why `pina_abi` stays pre-1.0: at `1.0.0` the shift switches off, a `feat` would advance `major.minor` with no wire change, and `1.0.0` is not reachable through the planner anyway. Every `0.N` version also keeps a permanent schema URL under the publishing policy, and every ABI version is a real contract worth one.

## Reading a document

Every reader goes through the decode path rather than deserializing straight into the typed model:

1. parse the JSON value;
2. read `abiVersion` and reject a document stamped above the reader's own version, naming the supported version in the error;
3. apply each adjacent converter in order, from the document's version up to the current one;
4. deserialize into the current typed model;
5. validate every content-addressed invariant, re-deriving computed layout and hash fields.

Step 2 is a capability marker, not a compatibility promise, and behaves like `Cargo.lock`'s `version` field: a repository's documents are read by the same Pina the repository builds with, so the rejection only reaches a human who downgraded, and the remedy is one line — upgrade.

Conversions run in memory only. No command rewrites a checked-in document as a side effect of reading it.

## The converter contract

The reader carries an ordered table of adjacent converters — one edge per ABI version step — keyed by the version itself. There is no separate epoch table: the version advances exactly at contract changes, so it is the only axis. Both documents share one `abiVersion`, so each step carries a converter for each document, and `walk_document(AbiDocument::Manifest | AbiDocument::Publications, from, value)` applies the matching one and stamps the step's `to` version on the result:

```rust,ignore
pub const ABI_STEPS: &[AbiStep] = &[]; // future breaking pina_abi releases append adjacent edges here
```

Four rules make the chain trustworthy.

**Every step has an edge, including no-ops.** The version follows every breaking `pina_abi` release, but the document shape changes only some of those times. A breaking change with an unchanged document registers a validating no-op edge that decodes, validates, and returns the document unchanged, keeping every frozen version readable and the walk gapless.

**Forward only.** Writers always emit the current version, and a document that must reach an older tool is regenerated from source by that tool. A downgrade entry point does not exist, so no best-effort write can lose information.

**Never deleted.** Once an edge ships, it is part of published history. Fixing a defective converter means a new version, never editing the old one — the same immutability rule the on-chain migration system applies to its transitions.

**Gapless by construction and by test.** The table is an ordered walk over adjacent versions, and a test decodes every frozen fixture to the current model, so a missing or mis-wired edge is a CI failure rather than a runtime error on a user's machine.

## Stored versus derived

The ABI document stores canonical source facts and re-derives every layout, hash, and compatibility proof on load.

### Stored facts

| Document                          | Stored fields                                                                                                                                                                                                                                   |
| --------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `migrations/manifest.json`        | `abiVersion`, `programId`, `versionType`, `auto` policy, `definedTypes` (referenced `#[pod]` fixed structs and unit enums), and `contracts` keyed by `kind:width:hex`                                                                           |
| Per-contract history              | `rustName` (macro lookup), optional `"envelope": false` (on snapshot-only instructions), and ordered `versions`                                                                                                                                 |
| Per-version entry                 | `schema` (`layout` and `fields` preserving original `rustType` spellings), optional instruction `process` (`accounts` omitting false/empty defaults; optional `defaultValue` and `pda` client hints), and optional `transition`                 |
| Per-version `transition`          | `mode` (`automatic` or `manual`), optional `renames`, and `implementationSha256` (only for manual checked-in `.rs` files; omitted for compile-time synthesized automatic transitions and events)                                                |
| `migrations/publications.json`    | `abiVersion`, deduplicated top-level `frozen` pin table, append-only `receipts`, and optional recoverable `pending` record                                                                                                                      |
| `frozen` pins (`PublishedSchema`) | `schemaSha256`, optional instruction `processSha256` + `processAccounts` (wire-significant prefix slot count), and optional `transitionSha256` (manual `.rs` SHA-256 or canonical non-empty automatic `renames` SHA-256)                        |
| `receipts` (`PublicationReceipt`) | credential-free `rpcUrl`, `executableSha256`, `versions` (map from contract key to highest shipped `u32` version), optional `freezes: false` (omitted when `true`), optional `abandoned: true`, and optional `environment` (`[environments.*]`) |
| `pending` (`PendingPublication`)  | `cluster`, credential-free `rpcUrl`, `executableSha256`, `versions`, full in-flight `pins`, optional `freezes: false`, optional `bufferAddress` (for staged multisig/Squads buffers), and optional `environment`                                |

### Derived on load

| Derived fact                    | Where it comes from                                                                                            |
| ------------------------------- | -------------------------------------------------------------------------------------------------------------- |
| `ContractHistory.identity`      | parsed and validated (including path-traversal proofs) from the `contracts` map key `kind:width:hex`           |
| `DataSchema.codec`              | implied by `abiVersion` (`pina_abi::SCHEMA_CODEC`, `"pinaPodV2"`)                                              |
| `DataSchema.physical`           | derived from `layout`, `fields`, and `definedTypes` by the unified `WireType` grammar                          |
| `SchemaVersion.version`         | the version's zero-based position in the `versions` array                                                      |
| `SchemaVersion.schemaSha256`    | SHA-256 of `layout`, `fields`, transitively referenced `definedTypes`, and `SCHEMA_CODEC`                      |
| `SchemaVersion.processSha256`   | `ProcessContract::wire_sha256()` over wire-significant slot facts (`name`, `writable`, `signer`, `optional`)   |
| `Transition` endpoints & proofs | adjacency (`index - 1` → `index`), neighbouring hashes, `classify_process_transition`, and `AutomaticMovePlan` |
| `ProcessAccount` default flags  | an absent `writable`, `signer`, or `optional` reads as `false`; absent `defaultValue` or `pda` reads as none   |
| Receipt order & program ID      | receipt position in `receipts` and `programId` from the sibling `migrations/manifest.json`                     |

A field's `rustType` is stored as the source spelled it when the version was recorded. Drift is decided with `DataSchema::same_wire`, which compares the layout, the field names, and each type after `pina_abi::wire_type` collapses spellings that store the same bytes under the same reading (`PodU64` and `u64`, `Address` and `Pubkey`, `PodString<N>` and `String<N>`, `PodVec<T, N>` and `Vec<T, N>`, `PodOption<T>` and `Option<T>`), including recursively inside `#[pod]` structs. `Address` remains distinct from `[u8; 32]`. A later respelling therefore neither rewrites the recorded spelling nor changes a pinned hash.

The wire codec is implied by `abiVersion` rather than stored per schema, and is included in the schema hash preimage. `schemaSha256` hashes `layout`, `fields`, any transitively referenced `definedTypes` (`#[pod]` structs and unit enums), and `"codec": "pinaPodV2"` in that order. A `PinaPod` release that changes wire bytes changes `SCHEMA_CODEC` through a breaking `pina_abi` release, and the converter for that release records the old format on every historical schema it carries forward.

Because `deny_unknown_fields` applies, any field change is a breaking change for older readers, and every document change therefore advances the ABI version through a `breaking` changeset. The converse does not hold — a breaking crate change with an unchanged document is the no-op edge above.

## The frozen fixture matrix

```text
crates/pina_abi/fixtures/0.22/manifest.json
crates/pina_abi/fixtures/0.22/publications.json
crates/pina_abi/fixtures/0.22/manifest.schema.json
crates/pina_abi/fixtures/0.22/publications.schema.json
crates/pina_abi/fixtures/current/…
```

- A `<version>/` directory is frozen when that release ships and is never regenerated. They are the only artifacts that record what an older release actually wrote; a fixture regenerated from current code would encode today's shape under yesterday's version and prove nothing.
- `current/` is regenerated by the schema and fixture task whenever the model changes.
- Fixtures are generated deterministically from fixed seeds so the frozen bytes are reproducible on every machine rather than hand-maintained.
- The fixtures prove the shape changed; the committed value only names it. The **fixture-drift guard** pairs the two: regenerating `current/` must reproduce the frozen bytes unless `ABI_VERSION` advanced. A serialization change without a version change fails CI; a version change with unchanged bytes is the deliberate no-op edge, which registers a new frozen directory with identical bytes.
- A test decodes every frozen fixture through the current reader and asserts it reaches the current model — the **gapless-walk guard**.
- The **not-lag guard** asserts the committed value never lags the crate's `major.minor`, and the **ahead-requires-changeset guard** asserts that a value ahead of the crate — the pre-release window — has an active `pina_abi` changeset behind it. Any other ahead state fails.

## JSON Schemas and layout inspection

The document types derive `schemars::JsonSchema`, so the schema is generated from the same types that serialize and deserialize the document — `deny_unknown_fields` becomes `additionalProperties: false`, and the schema can never drift from the code that enforces it.

- Canonical artifacts are checked in at `crates/pina_abi/schemas/manifest.schema.json` and `publications.schema.json`, regenerated and drift-checked in CI the way Codama IDL fixtures are.
- Each version's schema is frozen inside its fixture directory, so the schema for any historical shape stays printable.
- Every version's schema is hosted at a permanent URL under this book: `https://pina-rs.github.io/pina/abi/schemas/<version>/manifest.schema.json`, with `$id` set to that URL. Every `0.N` version keeps its URL permanently.
- `pina abi schema [--document manifest|publications] [--version <major.minor>]` prints the JSON Schema for the current `ABI_VERSION` with stable output (passing any other `--version` fails closed and points to the frozen fixture directory), so editors, CI jobs, and non-Rust toolchains can validate a document without trusting the bytes.
- `pina abi layout [--json]` derives and prints exact byte offsets, fixed sizes, and compact layout descriptors for every versioned contract in `migrations/manifest.json` using the unified `WireType` grammar.

```sh
pina abi schema --document manifest > manifest.schema.json
pina abi layout --json
```

## What this does not cover

This mechanism governs the **document**. It is not the on-chain migration system:

- it does not read or write account bytes;
- it does not allocate or consume a contract version;
- a broken converter cannot corrupt an account, because no account data passes through it.

The publication ledger records per-version content pins in `frozen` (`schemaSha256`, instruction `processSha256`/`processAccounts`, and `transitionSha256`) rather than hashing the manifest file as a whole, so adding new versions or updating client-only hints never invalidates earlier receipts while every published contract stays pinned and verified. [ADR 0009](../adrs/0009-abi-document-versioning.md) records the decision.

The on-chain rules — envelopes, adjacent transitions, rent, the publication ledger, and the four scenarios — are in [How ABI migrations flow](./flow.md).

## Checklist for an ABI-affecting release

1. Change the document shape, or the `pina_abi` contract. `deny_unknown_fields` means every document change is breaking; there are no additive-only changes.
2. Advance `crates/pina_abi/ABI_VERSION` to the next minor. The value leads the crate until the release bump catches up.
3. Add the adjacent converter edge — a real one when the bytes changed, a validating no-op when they did not.
4. Add the `breaking` changeset on `pina_abi`. The ahead-requires-changeset guard fails without it.
5. Regenerate the canonical schemas and the `current/` fixtures, freeze the outgoing version's fixture directory, and copy the new version's schemas into the hosted location.
6. Run `pina migrations sync` so every checked-in example is rewritten at the current version, and confirm the `current/` fixtures changed — or, for a no-op edge, did not.
7. Run `pina migrations check` and the `pina_abi` suite. The not-lag, ahead-requires-changeset, fixture-drift, and gapless-walk tests are the four gates that must pass.
