# CLI, Code Generation, and Agent Automation

## Discover every command from the installed binary

The installed `pina` CLI is self-describing and authoritative. Always inspect `--help` before constructing flags:

```sh
pina --version
pina --help
pina init --help
pina lint --help
pina locks --help
pina map --help
pina spec --help
pina build --help
pina migrations --help
pina abi --help
pina generate --help
pina cpi --help
pina import --help
pina idl --help
pina idl generate --help
pina idl fetch --help
pina idl diff --help
pina idl publish --help
pina docs --help
pina skill --help
pina snapshot --help
pina keys --help
pina doctor --help
pina tools --help
pina explain --help
pina completions --help
pina test --help
pina dev --help
pina profile --help
pina profile compare --help
pina profile trace --help
pina rehearse --help
pina verify --help
pina deploy --help
pina release --help
```

### Offline self-discovery for agents without preinstalled skills

- `pina skill` — lists all 6 bundled skill topics embedded directly in the CLI binary.
- `pina skill read <topic>` — prints raw Markdown on stdout (no ANSI escape sequences) so any agent with shell access to `pina` can load the full Pina skill on demand.
- `pina skill install --dir <directory> [--force]` — installs the bundled skill tree safely (rejecting symlinks and non-regular files).
- `pina docs` / `pina docs <topic>` — renders bundled terminal documentation (`pina-overview`, `pina-idl`, `pina-validation`) or custom `<topic>.t.md` files from `PINA_TEMPLATES_DIR`.
- `pina snapshot [--view full|light|index] [--save]` — prints a normalized JSON snapshot of the complete CLI command and option tree.

## Agent automation and JSON contract best practices

When driving Pina from coding agents or CI scripts:

1. **Always prefer `--json` commands over scraping human output.** Commands with `--json` emit a single valid JSON document on stdout with zero ANSI styling and route all progress/diagnostics to stderr:
   - `pina doctor --json` — project discovery, tool availability, typed check IDs.
   - `pina keys show --json` — source `declare_id!` vs local keypair comparison.
   - `pina tools status --json` — managed tool resolution (`PINA_SURFPOOL`, managed cache, `PATH`).
   - `pina locks --json` / `pina map --json` — hotspots, conflict matrix, instruction/account metadata.
   - `pina spec --format json` — structured IR, byte offsets, PDA derivations, hotspots.
   - `pina migrations status --json` / `check --json` / `inspect <ADDR> --json` / `create --no-interactive --json` — schema state, cost preview, and structured disambiguation questions.
   - `pina abi layout --json` — computed byte offsets, field ranges, and `schemaSha256` for every tracked contract version.
   - `pina explain <SIG> --json` / `--transaction-file <FILE> --json` — ranked root-cause candidates (`confirmed`, `checked_against_current_state`, `possible`).
   - `pina profile --json` / `profile compare <BASE> --json` / `profile trace --json` — static estimates, CU diffs, and executed line-level traces.
   - `pina rehearse --env <NAME> --json` (or `--network <CLUSTER> --json`) — per-transaction `unchanged` / `cu_changed` / `state_changed` / `outcome_changed` / `skipped` diffs.
   - `pina verify check --json` / `verify audit-build --json` / `verify toolchains --json` / `verify program <ID> --json` — strict `SemVer` verification envelopes (`pina verify schema --list`).
   - `pina release prepare|rehearse|ship|finalize --env <NAME> --json` — content-addressed bundle metadata, rehearsal summary, governance bundle output, and finalization receipt status.
   - `pina deploy ... --dry-run --json` (and `--rehearse --dry-run --json`) — complete resolved plan without executing a child process.
2. **Gate on exit codes before parsing stdout:**
   - `0`: success (for `pina explain`, an explanation was produced even if the explained transaction succeeded; for `pina migrations inspect`, the account is current or unknown).
   - `1`: operational error (invalid args, RPC/IO failure, missing project/tool, unanswered `--no-interactive` migration question, or stale/future account on `pina migrations inspect`).
   - `2`: completed comparison detected a difference (`pina idl diff`, `pina verify check`, `pina verify program` bytecode mismatch, `pina profile compare` CU regression reaching both `--fail-cu` and `--fail-percent`, `pina rehearse` / `pina deploy --rehearse` behaviour change, `pina release finalize` on-chain SHA-256 mismatch). Never blindly retry exit `2` as a network flake.
   - `3`: verification incomplete (`pina rehearse` / `pina deploy --rehearse` compared zero transactions; `pina verify program` found no matching provenance). Never treat exit `3` as a pass.
3. **Always run non-interactively in automation** (`--no-interactive` on `migrations create`/`sync`, `--dry-run --json` before `deploy`, never passing `--yes` or `--allow-mainnet` until the plan has been inspected and explicitly approved).
4. **Keep authenticated RPC URLs in `[environments.<name>].rpc_env`, never in Git or CLI flags.** Native in-process JSON-RPC operations (`pina verify check/record/program`, `pina idl fetch/diff/publish`, `pina release finalize`, pre-staged `--buffer` checks) accept HTTPS API-key paths/queries via `rpc_env` and redact them to origin in logs and receipts; child-process operations (`deploy`, `dev`, `rehearse`, `explain`, direct/buffer `release ship`, and `verify submit/status --remote-url`) require credential-free origin-only URLs because the endpoint appears in child-process arguments.

## Daily project workflow

Project-aware commands discover the nearest ancestor `pina.toml` (or unambiguous Cargo package) from `--project` (default `.`). `pina idl` reads `--path` directly without ancestor discovery.

```sh
cargo clippy --all-targets  # enforce scaffolded clippy.toml + [lints.clippy] defaults
pina lint                   # 7 compiler security lints (--fix only when edits are authorized)
pina locks                  # write-lock hotspots and conflict matrix (--deny-hotspots for CI)
pina abi layout             # print byte offsets, field ranges, and schema hashes
pina build                  # SBPF v3 .so -> <target>/deploy/<lib>.so and IDL -> <target>/idl/<lib>.json
pina test --unit            # fast native Rust / Mollusk tests
pina test                   # SBF build + isolated Surfpool tests
pina generate               # refresh IDL and render configured clients
```

`pina build` passes `--arch v3` to Agave `cargo-build-sbf` (with fat LTO on `cdylib`-only crates), warns on unresolved dynamic `sol_*` relocations under SBPF v3, and honors `[project].sbpf-linker = true` when opting into nightly `sbpf-linker`. Pass program features with `--features <A,B>` and `--no-default-features`.

Use `pina lint --explain <LINT>` to read the complete reference and remediation for any of the 7 compiler security lints (6 MIR + 1 HIR).

## Client, CPI, and CLI generation

`pina generate` renders all targets configured in `pina.toml` (`[clients].languages`), or overrides them per run with repeatable `--client`:

| Target       | Default Output (`clients/<target>/<program_name>`)                                    | Requires Node? |
| ------------ | ------------------------------------------------------------------------------------- | -------------- |
| `cpi`        | Standalone `no_std` Pina CPI crate (`clients/cpi/<program>`)                          | No             |
| `rust`       | PinaPod / Agave-instruction Rust client (`clients/rust/<program>`)                    | No             |
| `rust-kit`   | Opt-in Solana Kit Rust client (`codama-renderers-rust-solana-kit`, `solana_kit_core`) | Yes (`npx`)    |
| `typescript` | `@solana/kit` TypeScript client (`clients/typescript/<program>`)                      | Yes (`npx`)    |
| `dart`       | Dart / Flutter Solana Kit client (`clients/dart`)                                     | Yes (`npx`)    |
| `cli-rust`   | Clap-based Rust CLI app (`clients/cli-rust/<program>`, implies `rust`)                | No             |
| `cli-ts`     | Commander-based TypeScript CLI app (`clients/cli-ts/<program>`, implies `typescript`) | Yes (`npx`)    |
| `cli-dart`   | `args`-based Dart CLI app (`clients/cli-dart`, implies `dart`)                        | Yes (`npx`)    |

- Modes: `auto` (default: initialize empty target, update renderer-owned dirs afterwards), `create`, `update`, and CLI-only `--mode overwrite` (bounded by `.pina-generated.json` tracked-file manifests). Pass `--no-scaffold` for renderer-owned source files only.
- Generated Rust, TypeScript, and Dart clients and CLIs default to **SIMD-0385 Transaction v1** (4,096-byte wire budget with inline compute budget; `--tx-version v0|legacy` / `--legacy` available). Generated CLIs accept `@<path>`, `base64:<val>`, `hex:<val>` / `0x<val>`, and base58 for `[u8; N]` byte arrays and `Vec<u8, N>` arguments, accept variant names (`snake_case`, `kebab-case`, `PascalCase`) or numeric discriminants for `#[pod]` unit enums, and accept strict JSON objects, JSON arrays, or `null` for `#[pod]` structs, `Option<T>`, and non-byte `[T; N]` / `Vec<T, N>` arguments.
- To generate a standalone CPI crate from any external Codama or Anchor IDL:
  ```sh
  pina cpi --idl ./idl.json --output ./clients/program-cpi
  cat ./idl.json | pina cpi --stdin --output ./clients/program-cpi
  ```
- To adopt a foreign deployed program's IDL as a provenance-stamped CPI crate (recording IDL SHA-256, source, and generator version in its `README.md`):
  ```sh
  pina import switchboard --program-id <PUBKEY> --idl ./on_demand.json
  pina import metaplex --program-id <PUBKEY> --url https://example.com/idl.json
  pina import squads --program-id <PUBKEY> --cluster mainnet-beta
  ```

### Compute unit budgets

Record real per-instruction compute units from passing Surfpool simulations and embed them into generated clients:

```sh
pina test --record-compute-units
pina generate
```

`compute-units.json` stores max observed CU per instruction plus the `.so` SHA-256. `pina idl` attaches `pinaComputeUnits` (`limit = round_up_to_100(measured × (100 + margin_percent) / 100) + 300`, default `margin_percent = 20`). Rust emits `<NAME>_MEASURED_COMPUTE_UNITS`, `<NAME>_COMPUTE_UNIT_LIMIT`, and `set_compute_unit_limit_instruction`; TypeScript and Dart emit the same constants plus `get<Program>ComputeUnitLimit(instructions)`; generated CLIs apply limits automatically (`--compute-unit-limit` overrides, `--simulate` reports consumption).

## Write-lock contention, maps, and formal specs

- `pina locks [--json|--deny-hotspots]`: classifies accounts as fixed, keyed, or caller-chosen, highlights constant-seed PDA write-lock hotspots that serialize traffic, and prints the instruction conflict matrix (`●` always, `◐` may, `·` none). Allow intentional singletons in `[locks].allow`.
- `pina map [--output <FILE>|--json]`: renders a self-contained offline HTML visualization (stdout is only the written path so `open "$(pina map)"` works); agents should consume `pina map --json`.
- `pina spec [--format markdown|kani|qedoverlay|cvlr|json] [--instruction <NAME>] [--output <FILE>]`: emits Spec Cards with exact PinaPod byte offsets (including discriminators and migration envelopes), PDA derivations, lock hotspots, and `TODO(human)` economic invariant markers, plus verifier skeletons for Kani, `qedsvm` v0.11.0, and out-of-tree Certora CVLR.

## Diagnostics, keys, tools, and failed-transaction explanation

- `pina doctor --json`: validates project discovery, `declare_id!`, toolchain versions, lint driver, Surfpool, and client renderer prerequisites.
- `pina keys show --json` / `pina keys sync [--keypair <PATH>]` / `pina keys new [--force]`: inspects or explicitly updates `declare_id!`. Never print keypair bytes or pass `--force` unless rotating identity intentionally.
- `pina tools install [surfpool|--all] [--force]` / `pina tools status [--json]` / `pina tools path surfpool`: manages SHA-256-verified external binaries in Pina's per-user cache (`PINA_SURFPOOL_CACHE_DIR`).
- `pina explain <SIGNATURE> [--network localnet|devnet|testnet|mainnet|--rpc-url <URL>] [--json]` or `pina explain --transaction-file ./failed.json --json`: maps bare on-chain error codes back to exact `#[derive(Accounts)]` fields and rules (`path:line`) with ranked `confidence` (`confirmed`, `checked_against_current_state`, `possible`). Default network is `localnet`.

## IDL extraction and canonical on-chain IDLs

```sh
pina idl --path ./programs/counter --output ./idls/counter.json
pina idl --path ./programs/counter --compact | jq -e '.program'
pina idl fetch --env devnet --output ./idl.json
pina idl diff --env devnet --file ./idl.json   # 0 equal, 2 diff, 1 error
pina idl publish --env devnet --file ./idl.json --yes
pina idl publish --env mainnet --file ./idl.json --export <MULTISIG> --output ./idl-plan.txt
```

`pina idl` also extracts reusable `#[pod]` structs and 0-based contiguous `#[pod]` unit enums into Codama `definedTypes`, computing exact fixed and compact header offsets across Rust, CPI, TypeScript, Dart, and CLI renderers (as well as `pina spec` and `pina rehearse`). Note that CPI crates (`--client cpi`) encode nested `#[pod]` structs and `Option<T>` fields in instructions, while CPI account parsers currently emit decoders only for accounts whose nested structs avoid `Option<T>`.

`idl fetch`, `idl diff`, and `idl publish` run natively in Rust over JSON-RPC against Solana's Program Metadata Program (`idl` seed, zlib-compressed UTF-8 JSON, chunked staging PDA for large IDLs) with zero Node.js/`npx` dependency and full support for authenticated HTTPS RPC URLs (origin-redacted in logs). Mainnet submissions require `--allow-mainnet`. Preserve complete `[Transaction #N]` export blocks for multisig signing.

## Using generated clients safely

Generated clients decode wire bytes; they do **not** establish account ownership or enforce application rules:

- **Verify account ownership** before trusting decoded account bytes (or derive PDAs via `fetch<Account>FromSeeds`; on-chain, call `assert_owner(&callee::ID)` before parsing with a CPI crate).
- **Attribute events strictly via `parse<Program>EventsFromLogs(logs, programAddress?)`** over complete, ordered transaction logs (it tracks `Program <addr> invoke [n]` / `success` frames; any CPI callee can forge a `Program data:` line, so per-event `parse<Event>FromLog` helpers do not attribute origin, and `Log truncated` transactions must be treated as incomplete).
- **Validate domain rules at the consumer boundary**: TypeScript and Dart decoders accept trailing bytes and do not run `#[pina(validate(...))]` rules.
- **Check migration helpers**: generated clients expose `<Account>MIGRATION_VERSION`, `<account>NeedsMigration(bytes)` (Rust `state_needs_migration`), the reserved `Migrate` instruction composer (`getMigrateInstruction` / `Migrate::new()`), and per-version `<Event>V<n>` decoders.

## Static and trace-driven SBF profiling

```sh
pina profile                                            # static estimate on discovered .so
pina profile ./target/deploy/my_program.so --json -o ./baseline.json
pina profile compare ./baseline.json --fail-cu 100 --fail-percent 5 --json
pina profile trace --instruction increment              # DWARF + Mollusk per-line CU + HTML
pina profile trace --folded > stacks.folded             # speedscope / inferno / flamegraph.pl
pina profile trace --export-pcs ./target/pcs            # logical PC traces for qedsvm
```

`pina profile trace` requires `mollusk-svm` with `features = ["register-tracing"]` and programs loaded by name via `SBF_OUT_DIR`. Regular SBF instructions cost 1 CU; syscalls (including `sol_keccak_p1600`) are listed separately. `--trace-dir <DIR>` re-analyzes saved traces without rebuilding.

## Verified builds and multidimensional program verification

```sh
pina verify audit-build --json                          # zero-execution build.rs / proc-macro audit
pina verify toolchains --json                           # built-in or Day-0 --catalog pins
pina verify schema --list                               # verdict, build-record, toolchain-catalog, build-audit
pina build --verify                                     # air-gapped container build + in-toto v2 receipt
pina verify check --env devnet --json                   # or --program-id / --buffer
pina verify record --env mainnet \
  --build-record ./target/pina/verifiable/<prog>-<hash>.json \
  --export <SQUADS_VAULT_PUBKEY> --output ./verify.tx \
  --priority-fee 10000 --allow-mainnet
pina verify program <ADDR> --cluster mainnet --emit-vsa ./verdict.vsa.json --sign-vsa ./signer.json --json
pina verify submit --env mainnet --uploader <PUBKEY> --json
pina verify status --env mainnet --json
```

- `pina build --verify` requires Docker or Podman, a tracked `Cargo.lock`, and a clean Git worktree; emits a content-addressed `.so` and `build-record.v2` (in-toto v1) with Pina-free reproduction commands (`requiresPina: false`).
- `pina verify check` compares local `.so` against deployed programs (BPF Loader v2, Upgradeable v3, Loader v4) or pre-deploy buffers natively over JSON-RPC. Both `check` and `record` require `--cluster` or `--env`.
- `pina verify record` writes a compact zlib-compressed `pina-verify` witness to Solana's Program Metadata Program (supporting `--non-canonical`, `--compat otter-verify`, and `--export [AUTHORITY] --output <FILE>` for Squads/multisigs). Mainnet submissions require `--allow-mainnet` (alias: `--acknowledge-mainnet`).
- `pina verify program` takes `--cluster` directly (default `mainnet`; does not accept `--env`), scores 6 independent dimensions (bytecode, authority, provenance, toolchain, build audit, hermetic rebuild), and can emit Ed25519 DSSE-signed SLSA v1.0 VSAs. `submit` and `status` default to `mainnet` and also accept `--env`.

## Unified 4-stage releases, rehearsal, and deployment

```sh
BUNDLE=$(pina release prepare --env mainnet --json | jq -r .dir)  # preflight + build/verify + IDL -> content-addressed bundle
pina release rehearse --env mainnet --bundle "$BUNDLE" --limit 50 --json  # replay live traffic against bundle's exact .so
pina release ship --env mainnet --bundle "$BUNDLE" --buffer <ADDR> --yes --allow-mainnet --json
pina release finalize --env mainnet --bundle "$BUNDLE" --allow-mainnet --json
pina rehearse --env devnet --build --limit 50 --json
pina build --verify
pina deploy --env devnet --program ./target/pina/verifiable/<prog>-<hash>.so --rehearse --dry-run --json
```

- `pina release` pins `<lib>-<elf-sha256>.so` and `idl.json` (plus optional `<lib>-<elf-sha256>.json`, `manifest.snapshot.json`, and `compute-units.json` when present) by SHA-256 inside `target/pina/releases/<env>-<git-short>-<content-sha8>/` so every stage fails closed on tampering. Pass the exact `--bundle "$BUNDLE"` returned by `prepare` across stages (`ship` does not enforce rehearsal automatically).
- In `direct` mode, `pina release ship` defaults `payer` to `upgrade_authority` when omitted. In `buffer`/`squads` mode, `pina release ship` verifies pre-staged `--buffer` bytecode on-chain (or stages a buffer after reserving any pending publication), records `PendingPublication` (including `bufferAddress` and `environment`) when migration contracts exist (freezing ABI history when `freeze_migrations = true`), and writes `squads-bundle.json` (including `bufferAuthorityHandoff`, `upgradeProposal`, `verifyTransactions`, and `idlTransactions`); `pina release finalize` verifies finalized on-chain `ProgramData` SHA-256 (exits `2` on mismatch) and promotes any matching pending publication (`receiptCommitted` in `--json`).
- `pina deploy` accepts `--env <NAME>` (requires `payer` or `--payer` explicitly; `[environments.<name>].verifiable = true` auto-enables `--verify` with `--build`), `--build --verify`, `--authority` (alias for `--upgrade-authority`), and records `PendingPublication` on non-local `--buffer-only` deploys (or local with `--record-publication`) when migration contracts exist.
- `pina dev [--yes] [--network devnet|testnet|mainnet|--rpc-url <URL>]` runs an offline-by-default persistent Surfpool watch/redeploy loop.
