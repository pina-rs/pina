# `pina deploy`

`pina deploy` resolves and validates a Pina program deployment, displays the complete operation, and delegates the write to the Solana CLI. It never inherits a cluster from Solana configuration.

```text
pina deploy [OPTIONS] --env <NAME>
pina deploy [OPTIONS] --upgrade-authority <KEYPAIR|PUBKEY> --payer <KEYPAIR> \
  --cluster <CLUSTER|URL>
```

Run `pina deploy --help` for the authoritative option list.

## Rehearse first

Before upgrading a program that already has users, pass `--rehearse`. After printing the plan and before the confirmation prompt, Pina replays the target cluster's recent transactions against the deployed program and the planned artifact on a private Surfpool fork, exactly as [`pina rehearse`](./rehearse.md) does, and prints the rehearsal report below the plan:

```bash
pina deploy --build --rehearse --cluster devnet \
  --upgrade-authority ./keys/devnet-authority.json \
  --payer ./keys/devnet-payer.json
```

Nothing is sent while the rehearsal runs, and its result decides whether anything is sent at all:

| Rehearsal result                                                           | `pina deploy`                                                                                 |
| -------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------- |
| At least one transaction compared, no outcome or state changed             | Continues to confirmation and deployment. Compute-unit changes are informational.             |
| A transaction's outcome or written account state changed                   | Stops with exit code `2`. `--allow-rehearsal-changes` deploys once you have reviewed them.    |
| No transaction could be compared                                           | Stops with exit code `3`, even with `--allow-rehearsal-changes`. Nothing was verified.        |
| The program is not deployed on the target yet                              | Stops with exit code `3` before Surfpool starts. Deploy a first version without `--rehearse`. |
| The rehearsal cannot run: Surfpool missing or too old, an RPC failure, ... | Stops with exit code `1`.                                                                     |

A rehearsal also proves the runtime loads the new ELF, so an upgrade the cluster would reject fails before anything is sent.

The rehearsal replays the cluster the deployment writes to. A named cluster rehearses against its public endpoint (`localnet` is `http://127.0.0.1:8899`). A custom URL is rehearsed through the same endpoint, after the URL checks `pina rehearse --rpc-url` applies, and the report names it by its origin only. `--rehearse-limit <N>` replays the N most recent transactions, from 1 to 1000 (default 25). `--rehearse-limit` and `--allow-rehearsal-changes` require `--rehearse`.

The rehearsed bytes are the deployed bytes. Pina reads the planned artifact once, checks it against the SHA-256 fingerprint the plan pinned, and rehearses that copy; with `--build`, that is the artifact the build just produced. It also refuses a project whose `declare_id!` no longer matches the planned program ID. The deployment later checks its private snapshot against the same fingerprint (see [Build and external requirements](#build-and-external-requirements)), so an artifact replaced during or after the rehearsal stops the deployment instead of reaching the cluster.

With `--dry-run`, a rehearsal reports what the deployment would do and exits with the same codes, so CI can gate an upgrade without deploying it. With `--dry-run --json`, the plan object gains a `rehearsal` key holding the complete [`pina rehearse --json` report](./rehearse.md#json-report). Rehearsal progress goes to stderr in every mode. A rehearsal stopped by a first deployment or an operational error prints no report, and with `--json` no document.

## Safe planning

Review a deployment without building or invoking the Solana CLI. A dry run contacts an RPC endpoint only to identify a loopback target (see [Targets and confirmation](#targets-and-confirmation)) and when `--rehearse` replays its traffic:

```bash
pina deploy \
  --project ./programs/counter_program \
  --cluster devnet \
  --upgrade-authority ./keys/devnet-authority.json \
  --payer ./keys/devnet-payer.json \
  --dry-run
```

Or target a named environment from `[environments.<name>]` in `pina.toml`:

```bash
pina deploy --env devnet --dry-run
pina deploy --env devnet --build --yes
```

Use `--dry-run --json` for agents and CI. The plan includes the canonical project, artifact, program keypair, declared program ID, upgrade authority, fee payer, cluster, complete RPC endpoint, acknowledgement policy, and ordered command argument vector. Custom URL hosts and paths are intentionally preserved, so they must not contain secrets.

Dry runs perform no build or deployment. Consequently, `--dry-run` conflicts with `--build`, `--yes`, and `--allow-mainnet`.

## Input resolution

`--project` accepts a project directory or any directory below it. Pina uses the same project discovery as `pina build`: the nearest ancestor `pina.toml`, then unambiguous Cargo metadata as a fallback. The library target name and Cargo metadata target directory resolve:

- `<cargo-target>/deploy/<lib-name>.so`
- `<cargo-target>/deploy/<lib-name>-keypair.json`

Use `--program` or `--program-keypair` to override either conventional path. `--program` conflicts with `--build`. Every resolved file is canonicalized and must be a regular file. Keypair files cannot exceed 4 KiB and must contain a valid 64-byte Solana JSON keypair. On Unix, Pina rejects keypairs with any group or world permission bits; `chmod 600 <keypair>` is the recommended mode. Pina cannot inspect equivalent Windows ACL policy, so Windows operators must restrict keypair access with the operating system's ACL tooling. The program keypair address must match the program's `declare_id!`; deploy never generates or silently replaces an identity.

## Upgrades without the program keypair

`--upgrade-only` upgrades the program already deployed at the declared program ID and never reads a program keypair. Pina passes the bare address to `solana program deploy --program-id`, which can upgrade with it but cannot create a program, so a first deployment still needs the program keypair and fails in the Solana CLI without one. The plan reports `"program_keypair": null` and the human plan shows `Program keypair: none (upgrade by declared program ID)`. The flag conflicts with `--program-keypair`.

Use it in automation. A program keypair controls its address on every cluster, so a continuous-deployment job that upgrades devnet with `--upgrade-only` and a dedicated upgrade authority never holds the key that could claim the same address on mainnet:

```bash
pina deploy --build --upgrade-only --cluster devnet --yes \
  --upgrade-authority ./keys/ci-authority.json \
  --payer ./keys/ci-payer.json
```

`--upgrade-authority` (alias: `--authority`) accepts either a local keypair path or a base58 public key (such as an off-curve PDA multisig or governance vault), and `--payer` is always explicit (or supplied via `[environments.<name>].payer` with `--env <NAME>` — unlike `pina release ship` direct mode, `pina deploy --env` requires `payer` or `--payer` and does not fall back to `upgrade_authority`). Passing `--build --verify` runs Pina's hermetic `pina build --verify` pipeline before planning; when `--env <NAME>` selects an environment with `verifiable = true`, `--build` enables `--verify` automatically:

```bash
pina deploy --build --verify --cluster devnet \
  --payer ./keys/devnet-payer.json \
  --authority ./keys/devnet-authority.json
```

Pina does not inherit wallet paths from Solana configuration. The fee payer is also passed to `solana program deploy` as `--keypair`, the default signer the Solana CLI otherwise reads from its configuration, so a deployment behaves the same on a machine, such as a CI runner, that has no Solana configuration.

### Buffer staging and immutability

- `--buffer-only` writes the compiled artifact into a program buffer (`solana program write-buffer`) instead of invoking `solana program deploy` directly. Use this when `--upgrade-authority` is an off-curve PDA multisig or governance vault that executes the final upgrade instruction separately. When the project has migration contracts, non-local targets (or local targets with `--record-publication`) record a `PendingPublication` in `migrations/publications.json`: for release-managed environments, run `pina release finalize --env <ENV> --bundle <BUNDLE>` (adding `--allow-mainnet` for mainnet or custom remote RPC targets) after governance executes the upgrade to verify the live `ProgramData` bytecode and promote the pending record into a `PublicationReceipt` (named-cluster `--env` reservations written by `pina deploy --buffer-only` use the same canonical cluster and RPC target key); for standalone buffer deployments without a release bundle, first verify the live bytecode on-chain (for example with `pina verify check`), inspect the pending reservation with `pina migrations reconcile`, and clear it with `pina migrations reconcile --abandon` before starting a deployment with a different artifact (note that `--abandon` converts the pending reservation into an abandoned receipt — which still freezes its pinned versions when `freezes` is set because the local ledger cannot prove the remote outcome — whereas `pina release finalize` verifies live `ProgramData` on-chain and commits a non-abandoned `PublicationReceipt`).
- `--immutable` permanently revokes the upgrade authority (`solana program set-upgrade-authority --final`) immediately after deployment so the program can never be upgraded again. Conflicts with `--buffer-only` and `--remote-command`.

## Targets and confirmation

One explicit target is required (either `--env <NAME>` or `--cluster <CLUSTER|URL>`):

- `--env <NAME>` (loads `cluster` / `rpc_env`, `upgrade_authority`, `payer`, `deploy_mode`, `verifiable`, and `freeze_migrations` from `[environments.<name>]` in `pina.toml`)
- `--cluster localnet`
- `--cluster devnet`
- `--cluster testnet`
- `--cluster mainnet` (`mainnet-beta` is accepted as an alias)
- `--cluster <HTTP(S)-URL>`

Custom endpoints reject URL user information, query parameters, and fragments. The Solana CLI accepts its RPC endpoint through `--url`, so every accepted host and path is visible in the dry-run plan, confirmation, and operating-system process listings. Pina cannot distinguish a provider token embedded in a path from a legitimate endpoint path. Never put a secret anywhere in a custom URL; prefer a named cluster when possible.

Local endpoints execute after displaying the plan. Every other endpoint prompts the operator to type `deploy`. Non-interactive deployment to it fails before starting a child process unless `--yes` is supplied. Named mainnet, every custom remote endpoint, and a loopback endpoint Pina cannot identify additionally require `--allow-mainnet`, because Pina cannot prove which Solana cluster they serve. The flag is rejected for every other target.

A loopback endpoint is `localnet` or a URL whose parsed host is a loopback address (`localhost`, `127.0.0.0/8`, or `[::1]`), so spellings such as `localhost.example.com`, `127.0.0.1.nip.io`, or `http://127.0.0.1@example.com` are classified as remote or rejected. A loopback port is not proof of a local cluster, because an SSH tunnel or proxy can forward it to a live one. So before planning, Pina asks a loopback endpoint for its genesis hash (`getGenesisHash`) and version (`getVersion`), and the answer decides its safeguards:

- An endpoint that reports the devnet, testnet, or mainnet genesis hash gets that cluster's safeguards, and the plan warns that it is not a local validator.
- Surfpool reports the genesis hash of the cluster it forks, but it runs every transaction locally. Its `getVersion` answer carries a `surfnet-version`, so a Surfpool endpoint is local whatever genesis hash it reports.
- Any other genesis hash, such as the one `solana-test-validator` creates, belongs to a local validator.
- An endpoint that does not answer both requests, or answers with an invalid hash, is treated as an unknown cluster that may be mainnet, and the plan says why. Start the validator before deploying to it.

The plan pins any genesis hash and Surfpool answer it received. A rehearsal or a confirmation prompt can take minutes, so when the initial probe obtained an identity, Pina asks again right before it reserves publication and starts the deploy program, stopping if the genesis hash or Surfpool answer changed. (If the initial probe failed to obtain an identity, the endpoint already requires confirmation and `--allow-mainnet`, and Pina does not recheck before launch.) Publication verification asks once more before and after it reads the deployed accounts. The probe catches a forwarded port, not a hostile endpoint: whatever listens on the port can answer anything.

## Build and external requirements

Pina validates and redacts the explicit target before project discovery or any build begins. `--build` then invokes the same in-process project build workflow as `pina build` (or `pina build --verify` when `--verify` is passed or `[environments.<name>].verifiable = true`) before Pina resolves and displays the final deployment plan. It does not search `PATH` for another Pina executable. A failed build stops immediately.

After confirmation, Pina copies the artifact and every keypair into a private, owner-only temporary directory (`pina-deploy-*`, mode `0700`, keypairs `0600`), revalidates the copies against the declared program ID and the SHA-256 fingerprints taken at planning time, and hands the child those copies rather than the original paths. A file replaced after the plan was displayed is therefore detected, and one replaced after the final check cannot reach the child. The displayed plan shows the paths you passed; the child's argument vector names the snapshot copies.

Without `--remote-command`, deployment requires the external `solana` executable from Agave on `PATH`; a custom deploy command does not. Pina runs every modeled command from the resolved project root, passes an argument vector directly rather than a shell command string, and closes the child's standard input after Pina handles confirmation. The npm-distributed Pina binary supports platforms on which Agave may not be available, so verify the local Agave installation before depending on deployment automation.

## Custom deploy commands

`--remote-command <COMMAND>` replaces `solana program deploy` with `sh -c <COMMAND>` (`cmd /C <COMMAND>` on Windows), for platforms that deploy through their own tooling. Every other safeguard still applies: target policy, confirmation, snapshot validation, and publication receipts. The deployment facts reach the command only as environment variables, never interpolated into the command string:

| Variable                        | Value                                                                 |
| ------------------------------- | --------------------------------------------------------------------- |
| `PINA_DEPLOY_RPC_URL`           | the normalized RPC URL                                                |
| `PINA_DEPLOY_CLUSTER`           | the named cluster or `custom`                                         |
| `PINA_DEPLOY_PROGRAM`           | the snapshot copy of the SBF artifact                                 |
| `PINA_DEPLOY_PROGRAM_ID`        | the declared program ID                                               |
| `PINA_DEPLOY_PROGRAM_KEYPAIR`   | the snapshot copy of the program keypair; unset with `--upgrade-only` |
| `PINA_DEPLOY_UPGRADE_AUTHORITY` | the snapshot copy of the upgrade authority                            |
| `PINA_DEPLOY_PAYER`             | the snapshot copy of the fee payer                                    |

Quote the variables inside the command (`"$PINA_DEPLOY_PAYER"`), and treat an exit status of zero as the command's claim that the deployment succeeded: Pina records the publication receipt on that claim alone.

## Migration publication receipts

For a program with checked-in migrations, a deployment to any target that is not identified as local records a publication in `migrations/publications.json`. When `--env <NAME>` is used, `[environments.<name>].freeze_migrations` governs whether that publication freezes the shipped ABI versions (`false` by default on `localnet`/`devnet`/`testnet` so draft devnet schemas remain editable, and `true` otherwise); without `--env`, every non-local target freezes its shipped versions. Before starting the deploy program, Pina writes a pending record to `migrations/publications.json`; after the program succeeds, it appends that record as a receipt pinning the schema of every version it shipped. Once a version is frozen by a receipt, `pina migrations create` advances that contract to a new version instead of rewriting it. `--record-publication` opts a local deployment into the same lifecycle, which is how a Surfpool run exercises it.

If the deploy program starts and then fails, the pending record stays, because the program may already be live. Rerunning the exact same deployment reconciles it, and `pina migrations reconcile` explains the state. If the deploy program never started, for example because `solana` is not installed, Pina discards the pending record it just wrote and says so, because nothing can have reached the cluster. A pending record left by an earlier attempt is never discarded this way.

## Output contract

Without `--json`, stdout contains the plan, the rehearsal report with `--rehearse`, and completion status. Diagnostics, confirmation, and child failures use stderr. `--dry-run --json` emits one JSON object to stdout and no progress text. The full accepted RPC host and path appear in both formats and in the Solana argument plan. Missing files, malformed keypairs, program-ID mismatches, ambiguous projects, invalid RPC URLs, rejected confirmations, missing executables, signaled children, and non-zero child exits all fail closed.
