# Release a Program

`pina release` orchestrates the end-to-end 4-stage release lifecycle (`prepare` → `rehearse` → `ship` → `finalize`) backed by immutable, content-addressed release bundles and `[environments.<name>]` profiles in `pina.toml`.

```text
pina release prepare  [OPTIONS]
pina release rehearse [OPTIONS]
pina release ship     [OPTIONS]
pina release finalize [OPTIONS]
```

## Why release bundles exist

Every stage verifies the pinned prepare inputs inside `<output_dir>/<env>-<git-short>-<content-sha8>/` (default: `target/pina/releases/<env>-<git-short>-<content-sha8>/`), where `<content-sha8>` hashes all immutable prepare inputs so re-preparing identical inputs reuses the verified bundle without resetting lifecycle state, while changing any input writes a distinct bundle directory:

- **Pinned prepare inputs** (verified by SHA-256 against `release.json` on every stage):
  - `<library>-<elf-sha256>.so` — exact SBF binary (both raw file SHA-256 and Solana trailing-zero-stripped executable SHA-256 pinned)
  - `<library>-<elf-sha256>.json` — in-toto v2 verifiable build record (required when `verifiable = true` or `anchor_verify` is non-empty; directly consumable by `pina verify record`)
  - `idl.json` — canonical Codama IDL extracted at prepare time
  - `manifest.snapshot.json` — snapshot of `migrations/manifest.json` (when present)
  - `compute-units.json` — snapshot of recorded CU budgets (when present)
- **Manifest and later stage outputs**:
  - `release.json` — environment, cluster, program ID, git revision, deploy mode, migration freeze policy, expected input digests, and lifecycle progress (`stagedBuffer`, `deployed`, `idlPublished`, `verifyAnchored`, `finalized`)
  - `rehearsal.json` — Surfpool rehearsal report persisted by Stage 2
  - `squads-bundle.json` — complete multisig transaction package written by Stage 3 in `buffer` / `squads` modes

Modifying even a single byte of any pinned prepare input after `prepare` fails closed on `rehearse`, `ship`, and `finalize`.

## Stage 1: `pina release prepare`

Runs configured preflight checks (`migrations check` and `locks --deny-hotspots`), enforces that `declare_id!` matches `[environments.<name>].program_id`, builds the SBF binary (`pina build --verify` when `verifiable = true`, otherwise `pina build`), generates the canonical Codama IDL, and atomically publishes the verified content-addressed bundle:

```bash
BUNDLE=$(pina release prepare --env mainnet --json | jq -r .dir)
pina release prepare --env devnet --json
```

Pass `--program <SO>` (plus `--build-record <JSON>` when `verifiable = true`) to bundle an artifact built earlier in CI without rebuilding.

### `prepare` options

| Option                   | Default                 | Meaning                                                                             |
| ------------------------ | ----------------------- | ----------------------------------------------------------------------------------- |
| `-p, --project <DIR>`    | current directory       | Project directory for `pina.toml` or Cargo metadata discovery. Alias: `--path`.     |
| `--env <NAME>`           | `[release].default_env` | Named environment from `[environments.<name>]` in `pina.toml`.                      |
| `--program <PROGRAM.SO>` | build from source       | Existing SBF shared object to bundle instead of building.                           |
| `--build-record <FILE>`  | built with `--verify`   | Existing verified build record JSON matching `--program`.                           |
| `--skip-checks`          | off                     | Skip configured migration (`migrations check`) and write-lock (`locks`) preflights. |
| `--json`                 | off                     | Emit the prepared release bundle manifest as JSON.                                  |

## Stage 2: `pina release rehearse`

Verifies the release bundle and confirms the checkout declares the bundled program ID, replays recent cluster transactions (or explicit `--signature` transactions) against the bundle's exact `<library>-<elf-sha256>.so` on a private Surfpool fork, and writes `rehearsal.json` into the bundle directory:

```bash
pina release rehearse --env mainnet --bundle "$BUNDLE" --limit 50 --json
```

Always pass the exact `--bundle "$BUNDLE"` returned by `prepare` across subsequent stages; omitting `--bundle` independently selects the newest manifest for the environment, and `ship` does not automatically require or inspect `rehearsal.json`.

### `rehearse` options

| Option                    | Default                 | Meaning                                                                                    |
| ------------------------- | ----------------------- | ------------------------------------------------------------------------------------------ |
| `-p, --project <DIR>`     | current directory       | Project directory for discovery. Alias: `--path`.                                          |
| `--env <NAME>`            | `[release].default_env` | Named environment from `[environments.<name>]` in `pina.toml`.                             |
| `--bundle <DIR>`          | latest for environment  | Release bundle directory to rehearse. Alias: `--release`.                                  |
| `--cluster <CLUSTER       | URL>`                   | from environment                                                                           | Override the environment's cluster or RPC URL. Alias: `--network`. |
| `--limit <N>`             | `25`                    | Number of recent transactions to replay (`1..=1000`). Conflicts with `--signature`.        |
| `--signature <SIGNATURE>` | recent transactions     | Replay this specific transaction instead of recent ones (repeatable; conflicts `--limit`). |
| `--allow-changes`         | off                     | Exit `0` even when replayed transactions change outcome or account state.                  |
| `--json`                  | off                     | Emit the rehearsal report as JSON.                                                         |

Exit codes match `pina rehearse`: `0` clean, `2` outcome or state change (`--allow-changes` accepts after review), `3` completed report with zero comparable transactions, `1` operational error (including an undeployed program) or tamper failure.

## Stage 3: `pina release ship`

Reads and verifies the release bundle, enforces `--allow-mainnet` for mainnet and custom remote RPC targets, confirms checkout migration state and `anchor_verify` prerequisites match the bundle, and branches on the environment's `deploy_mode`:

### Direct EOA mode (`deploy_mode = "direct"`)

1. Reserves a `PendingPublication` in `migrations/publications.json` when migration contracts exist (honoring `freeze_migrations` — `false` keeps devnet draft schemas editable).
2. Deploys the bundle's exact `.so` via `solana program deploy` (or `--remote-command`) and verifies finalized on-chain `Program` and `ProgramData` state before committing any receipt.
3. Commits the `PublicationReceipt` and records `deployed = true` in `release.json`.
4. Publishes `idl.json` on-chain via Pina's native Rust Program Metadata Program client when `publish_idl = true` (persisting `idlPublished = true`).
5. Anchors configured verification backends (`anchor_verify = ["pmp", "otter-verify"]`) on-chain (persisting each completed backend in `verifyAnchored`).
6. Marks `release.json` `finalized = true`. If step 4 or 5 fails after deployment succeeds, rerunning `pina release ship --env mainnet --bundle "$BUNDLE" --allow-mainnet` (with the matching target environment and acknowledgement) verifies the live finalized bytecode and resumes only the unfinished metadata steps without redeploying.

```bash
DEVNET_BUNDLE=$(pina release prepare --env devnet --json | jq -r .dir)
pina release ship --env devnet --bundle "$DEVNET_BUNDLE" --yes
```

### Buffer / Squads multisig mode (`deploy_mode = "buffer" | "squads"`)

1. When `--buffer <ADDRESS>` is provided, verifies on-chain that the account is a `BPFLoaderUpgradeable` buffer whose executable SHA-256 matches the bundle (and rejects immutable buffers). Otherwise, reserves the pending publication first and stages the bundle's `.so` via `solana program write-buffer` using `payer` (or `--payer`).
2. Writes (or attaches `bufferAddress` to) a `PendingPublication` in `migrations/publications.json` when migration contracts exist so `freeze_migrations = true` locks ABI history while governance votes. Rerunning with `--buffer <ACTUAL_BUFFER_PUBKEY>` after automatic staging attaches the real buffer address to the reservation and refreshes `squads-bundle.json` without staging a second buffer.
3. Exports `<bundle>/squads-bundle.json` containing:
   - `bufferAuthorityHandoff`: the `solana program set-buffer-authority` command transferring buffer authority from the staging payer to `upgrade_authority` (required before the governance upgrade executes; omitted only when a pre-staged `--buffer` is already owned by `upgrade_authority`);
   - `upgradeProposal`: the `BPFLoaderUpgradeable::Upgrade` proposal accounts and instruction data;
   - `verifyTransactions`: unsigned `pina-verify` (PMP) and/or `otter-verify` verification transactions for `anchor_verify`;
   - `idlTransactions`: unsigned chunked PMP IDL publication transactions when `publish_idl = true`.

```bash
pina release ship --env mainnet --bundle "$BUNDLE" --buffer <BUFFER_ADDRESS> --allow-mainnet --yes --json
```

### `ship` options

| Option                           | Default                                       | Meaning                                                                                                                      |
| -------------------------------- | --------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| `-p, --project <DIR>`            | current directory                             | Project directory for discovery. Alias: `--path`.                                                                            |
| `--env <NAME>`                   | `[release].default_env`                       | Named environment from `[environments.<name>]` in `pina.toml`.                                                               |
| `--bundle <DIR>`                 | latest for environment                        | Release bundle directory to ship. Alias: `--release`.                                                                        |
| `--cluster <CLUSTER              | URL>`                                         | from environment                                                                                                             | Override the environment's cluster or RPC URL. Alias: `--network`. |
| `--authority <KEYPAIR            | PUBKEY>`                                      | from environment                                                                                                             | Override upgrade authority keypair path or bare base58 multisig address. Alias: `--upgrade-authority`. |
| `--payer <KEYPAIR>`              | from environment (`authority` in direct mode) | Override fee-payer keypair path.                                                                                             |
| `--program-keypair <KEYPAIR>`    | conventional deploy keypair                   | Keypair whose public key is the deployed program address (first deployment only).                                            |
| `--upgrade-only`                 | off                                           | Upgrade the program already deployed at `declare_id!` without reading a program keypair. Conflicts with `--program-keypair`. |
| `--buffer <ADDRESS>`             | stage new buffer                              | Pre-staged program buffer address (for `buffer` / `squads` deploy modes).                                                    |
| `--priority-fee <MICROLAMPORTS>` | `0`                                           | Priority fee in microlamports per compute unit for PMP verify and IDL transactions.                                          |
| `--export-encoding <base64       | base58>`                                      | `base64`                                                                                                                     | Encoding for exported unsigned Squads/multisig transactions. |
| `--yes`                          | off                                           | Skip interactive confirmation prompts.                                                                                       |
| `--allow-mainnet`                | off                                           | Acknowledge shipping to mainnet or a custom remote RPC. Alias: `--acknowledge-mainnet`.                                      |
| `--record-publication`           | off                                           | Record migration publications even on local targets.                                                                         |
| `--remote-command <COMMAND>`     | `solana program deploy` / `write-buffer`      | Custom deployment command replacing Solana CLI execution.                                                                    |
| `--json`                         | off                                           | Emit the ship outcome as JSON.                                                                                               |

## Stage 4: `pina release finalize`

After a Squads or governance multisig executes the upgrade on-chain, `finalize` verifies the bundle, reads the `Program` and `ProgramData` accounts atomically from a single `finalized` bank over JSON-RPC, confirms the trailing-zero-stripped executable SHA-256 matches `release.json`, promotes any matching target-bound `PendingPublication` into an immutable `PublicationReceipt` when present, and marks `release.json` `finalized = true`:

```bash
pina release finalize --env mainnet --bundle "$BUNDLE" --allow-mainnet --json
```

### `finalize` options

| Option                | Default                 | Meaning                                                                                        |
| --------------------- | ----------------------- | ---------------------------------------------------------------------------------------------- |
| `-p, --project <DIR>` | current directory       | Project directory for discovery. Alias: `--path`.                                              |
| `--env <NAME>`        | `[release].default_env` | Named environment from `[environments.<name>]` in `pina.toml`.                                 |
| `--bundle <DIR>`      | latest for environment  | Release bundle directory to finalize. Alias: `--release`.                                      |
| `--cluster <CLUSTER   | URL>`                   | from environment                                                                               | Override the environment's cluster or RPC URL. Alias: `--network`. |
| `--allow-mainnet`     | off                     | Acknowledge finalizing against mainnet or a custom remote RPC. Alias: `--acknowledge-mainnet`. |
| `--json`              | off                     | Emit the finalize outcome as JSON.                                                             |

| Exit code | Meaning                                                                                                                                              |
| --------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| `0`       | Live finalized on-chain bytecode matches the bundle (any matching pending publication was promoted; check `receiptCommitted` in `--json` to confirm) |
| `2`       | Live finalized on-chain bytecode hash does not match the release bundle (no receipt or bundle state is written)                                      |
| `1`       | Bundle tamper, missing `--allow-mainnet`, RPC error, or pending publication mismatch                                                                 |
