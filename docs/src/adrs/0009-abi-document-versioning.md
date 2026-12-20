# ADR 0009: Version the ABI document on `pina_abi`'s own release line, store canonical facts, and publish generated schemas

- Status: Accepted
- Date: 2026-09-19
- Owners: Pina maintainers
- Related: [ADR 0007](./0007-first-class-versioned-abi.md), [ADR 0008](./0008-migration-ux-and-legacy-adoption.md), [ADR 0012](./0012-process-wire-facts.md), [ABI document versioning](../migrations/abi-versioning.md)

## Context

`migrations/manifest.json` and `migrations/publications.json` are checked-in JSON documents shared by `pina_abi`, `pina_macros`, `pina_cli`, and external tooling. They need a versioning and serialization contract that satisfies four requirements:

1. **The document version must name the exact `pina_abi` release contract.** An arbitrary integer counter unrelated to crate releases does not tell a reader which release wrote a document, while deriving a version from the ~25-crate `core` workspace version would move the ABI stamp on every unrelated CLI or renderer release. `pina_abi` must own its own release line.
2. **Forward-only document upgrades must be proved gapless against frozen artifacts.** Converters must run against real frozen fixtures captured at each breaking release, with CI proving every frozen fixture decodes cleanly to the current typed model.
3. **The document must store canonical source facts, not recomputed caches.** Recomputing byte layouts, offsets, hashes, and compatibility proofs on load keeps the documents compact, eliminates duplicate sources of truth, and keeps publication ledgers `O(versions)` instead of `O(deployments * versions)`.
4. **External tools must be able to validate documents without Rust.** Both documents need generated Draft 2020-12 JSON Schemas checked in, printable from the CLI, and hosted at permanent versioned URLs.

## Decision

`pina_abi` owns a dedicated single-member release group; `abiVersion` is a committed value pinned to `pina_abi`'s `major.minor` (`"0.22"` baseline, `ABI_OLDEST_SUPPORTED = "0.22"`); forward-only adjacent converters (including validating no-op edges) walk older documents to the current model; both documents store only canonical facts and derive everything else on load; and Draft 2020-12 JSON Schemas are generated directly from the Rust types and hosted permanently per version.

### `pina_abi` owns its release line

`pina_abi` lives outside `[group.core]` in its own single-member release group with its own changelog:

- `crates/pina_abi/Cargo.toml` carries its own explicit semver version instead of `{ workspace = true }`;
- the root workspace dependency pin (`Cargo.toml`'s `pina_abi = { path = "crates/pina_abi", version = "…" }`) updates in lockstep through `versioned_files`;
- `pina_cli` and `pina_macros` consume `pina_abi`, so a `pina_abi` release cascades into a core release while core releases never move `pina_abi` or `abiVersion`.

### A committed `abiVersion`, not a build-time derivation

Both `migrations/manifest.json` and `migrations/publications.json` carry one shared string field:

```json
{
	"abiVersion": "0.22",
	"programId": "...",
	"versionType": "u8"
}
```

The value lives in a one-line committed file, `crates/pina_abi/ABI_VERSION`, embedded via `include_str!`:

```rust,ignore
pub const ABI_VERSION: &str = include_str!("../ABI_VERSION").trim_ascii_end();
pub const ABI_OLDEST_SUPPORTED: &str = "0.22";
```

`ABI_VERSION` is pinned to `pina_abi`'s `major.minor` and is allowed to **lead** `Cargo.toml` during a pre-release window: a shape-changing PR advances `ABI_VERSION` while `Cargo.toml` still holds the previous release version, and the release planner's bump catches `Cargo.toml` up. A build-time derivation from `CARGO_PKG_VERSION` cannot express that pre-release lead state and would stamp new shapes with yesterday's version until release.

An older reader rejects any document stamped above its own `ABI_VERSION`, failing closed with the supported version named in the error — matching `Cargo.lock`'s `version` contract.

### Pre-1.0 bump semantics: `abiVersion` moves if and only if the contract moved

While the major version is `0`, the release planner shifts bump severity (`breaking`/`major` → minor, `feat`/`fix` → patch). Combined with `pina_abi`'s independent release group:

| changeset on `pina_abi` | at `0.22.0` | `abiVersion` | at `1.0.0` | `abiVersion` |
| ----------------------- | ----------- | ------------ | ---------- | ------------ |
| `breaking`              | `0.23.0`    | `"0.23"` ✓   | `2.0.0`    | `"2.0"` ✓    |
| `feat`                  | `0.22.1`    | `"0.22"` ✓   | `1.1.0`    | `"1.1"` ✗    |
| `fix`                   | `0.22.1`    | `"0.22"` ✓   | `1.0.1`    | `"1.0"` ✓    |

Pre-1.0, only a `breaking` changeset advances `major.minor`, so `abiVersion` advances if and only if the `pina_abi` contract changed. Staying `0.x` also ensures every ABI version receives a permanent hosted schema URL under `abi/schemas/<version>/`.

### Forward-only adjacent converter contract

Readers walk an ordered table of adjacent converters (`pub const ABI_STEPS: &[AbiStep] = &[];` at the `"0.22"` baseline, with future breaking `pina_abi` releases appending adjacent edges). Each `AbiStep` carries a converter for both `AbiDocument::Manifest` and `AbiDocument::Publications`:

1. Parse JSON and read `abiVersion`, rejecting versions newer than `ABI_VERSION` or older than `ABI_OLDEST_SUPPORTED`.
2. Walk adjacent edges in memory via `walk_document` up to `ABI_VERSION` (never rewriting checked-in files on read).
3. Deserialize into the current typed model (`#[serde(deny_unknown_fields)]`).
4. Validate all content-addressed invariants and re-derive computed layouts, hashes, and proofs.

When a breaking `pina_abi` release leaves the JSON shape unchanged, it registers a **validating no-op edge** so the converter chain stays gapless. Edges are forward-only and immutable once shipped; writers always emit the current `ABI_VERSION`, and downgrade paths do not exist.

### Four CI guards

1. **Not-lag guard:** `ABI_VERSION` must never lag `pina_abi`'s `major.minor`.
2. **Ahead-requires-changeset guard:** an `ABI_VERSION` ahead of `Cargo.toml` (the pre-release window) must have an active `pina_abi` changeset backing it.
3. **Fixture-drift guard:** regenerating `crates/pina_abi/fixtures/current/` must reproduce the frozen bytes of `crates/pina_abi/fixtures/<ABI_VERSION>/` (starting with `fixtures/0.22/`) unless `ABI_VERSION` advanced.
4. **Gapless-walk guard:** every frozen fixture directory under `crates/pina_abi/fixtures/` must decode cleanly through `decode_manifest` and `decode_publication_ledger` to the current model.

### Canonical stored shape (`0.22`)

Both documents store only facts that cannot be derived and re-derive everything else on load:

- **`migrations/manifest.json`**:
  - `abiVersion`, `programId`, `versionType`, `auto` policy, `definedTypes` (referenced `#[derive(PinaPod)]` unit enums), and `contracts` keyed by `kind:width:hex` (parsed and path-traversal-validated into `ContractHistory.identity` on load).
  - Per-contract `rustName`, optional `"envelope": false` (on snapshot-only instructions), and ordered `versions` (version index = array position).
  - Per-version `schema` (`layout` and `fields` preserving original `rustType`; `DataSchema.codec` is implied by `abiVersion` via `pina_abi::SCHEMA_CODEC` and folded into `schemaSha256`; `DataSchema.physical` is derived on load via `WireType`), optional instruction `process` (`accounts` omitting false/empty defaults; optional `defaultValue` and `pda` client hints ignored by wire equality and hashing), and optional `transition` (`mode`, optional `renames`, and `implementationSha256` only for manual checked-in `.rs` files — omitted for compile-time synthesized automatic transitions and events).
- **`migrations/publications.json`**:
  - `abiVersion`, deduplicated top-level `frozen` pin table (`BTreeMap<String, Vec<PublishedSchema>>`), append-only `receipts`, and optional recoverable `pending` record.
  - Each `PublishedSchema` pins `schemaSha256`, optional instruction `processSha256` (`ProcessContract::wire_sha256()`) + `processAccounts` (prefix slot count), and optional `transitionSha256` (manual `.rs` SHA-256 or canonical non-empty automatic `renames` SHA-256).
  - Each `PublicationReceipt` stores credential-free `rpcUrl`, `executableSha256`, `versions` (highest shipped `u32` version per contract), optional `freezes: false` (omitted when `true`), optional `abandoned: true`, and optional `environment`.
  - `PendingPublication` stores `cluster`, credential-free `rpcUrl`, `executableSha256`, `versions`, in-flight `pins`, optional `freezes: false`, optional `bufferAddress` (for staged Squads/multisig buffers), and optional `environment`.

Because `deny_unknown_fields` applies to every document struct, any schema change is breaking for older readers and advances `ABI_VERSION` through a `breaking` changeset.

### Generated JSON Schemas and layout inspection

Document types derive `schemars::JsonSchema`, so `deny_unknown_fields` emits `additionalProperties: false` directly from Rust:

- canonical schemas live at `crates/pina_abi/schemas/{manifest,publications}.schema.json` and are drift-checked in CI;
- each version's schema is frozen alongside its fixtures under `crates/pina_abi/fixtures/<version>/` and hosted permanently at `https://pina-rs.github.io/pina/abi/schemas/<version>/{manifest,publications}.schema.json` (`$id` set to that URL);
- `pina abi schema [--document manifest|publications] [--version <major.minor>]` prints the schema for the current `ABI_VERSION`;
- `pina abi layout [--json]` derives and prints exact byte offsets, fixed sizes, and compact layout descriptors from `migrations/manifest.json`.

## Consequences

Benefits:

- `abiVersion` names a real `pina_abi` contract release and moves if and only if the contract moved;
- the committed value can lead `Cargo.toml` during pre-release windows without stamping new shapes with an older version;
- core releases never churn `abiVersion` or checked-in migration documents;
- deduplicated `frozen` pins keep `publications.json` linear in contract versions rather than deployments;
- every breaking change passes four automated CI guards (not-lag, ahead-requires-changeset, fixture-drift, gapless-walk);
- external tools in any language can validate manifests and ledgers against permanent Draft 2020-12 JSON Schemas.

Costs:

- `pina_abi` maintains both crate semver and `ABI_VERSION`, kept synchronized by the not-lag and ahead-requires-changeset guards;
- a `pina_abi` release cascades into a core release so `pina_cli` and `pina_macros` stay aligned;
- a breaking crate change with an unchanged JSON shape must still register a validating no-op converter edge and frozen fixture directory;
- `schemars` is a direct dependency of `pina_abi` under the `schema` feature.

## Alternatives considered

### Unbounded integer format counter

An arbitrary integer counter does not tie documents to a `pina_abi` release and can drift for non-breaking reasons.

### Derive `abiVersion` from `CARGO_PKG_VERSION` at build time

Build-time derivation cannot represent the pre-release lead window where a shape-changing PR advances `ABI_VERSION` before the release planner bumps `Cargo.toml`, and couples document stamps to non-ABI crate bumps.

### Keep `pina_abi` in `group.core`

Pinning `abiVersion` to `pina_abi`'s version is meaningless while `pina_abi` bumps on every unrelated CLI or renderer release.

### Jump to `1.0.0`

Post-1.0 semver turns `feat` into a minor bump, advancing `major.minor` (and `abiVersion`) on additive Rust API changes with no document change.

### Store recomputed physical descriptors and duplicate per-receipt pins

Storing derived byte offsets and repeating full hash histories in every receipt inflates checked-in files and duplicates invariants that load-time validation already computes and verifies.

### Support document downgrades

Writers always emit the current `ABI_VERSION`; a document needed by an older toolchain is regenerated from source by that tool. Forward-only conversion halves the converter surface that must remain correct forever.
