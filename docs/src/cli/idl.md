# Generate and publish IDLs

`pina idl` owns the complete IDL lifecycle without adding another top-level command: generate a Codama document, compare it with canonical Program Metadata, fetch it, or publish an update.

## Synopsis

```text
pina idl [OPTIONS]
pina idl generate [OPTIONS]
pina idl fetch (--cluster <CLUSTER> | --env <NAME>) [OPTIONS]
pina idl diff (--cluster <CLUSTER> | --env <NAME>) [OPTIONS]
pina idl publish (--cluster <CLUSTER> | --env <NAME>) [OPTIONS]
```

Bare `pina idl [OPTIONS]` is shorthand for `pina idl generate [OPTIONS]`.

## Generate a local IDL

| Option                | Default            | Meaning                                                 |
| --------------------- | ------------------ | ------------------------------------------------------- |
| `-p, --path <DIR>`    | `.`                | Program crate containing `Cargo.toml` and `src/lib.rs`. |
| `-o, --output <FILE>` | stdout             | Write JSON to a file.                                   |
| `-n, --name <NAME>`   | Cargo package name | Override the emitted program name.                      |
| `--compact`           | off                | Emit one-line JSON instead of pretty-printed JSON.      |

## Output contract

Without `--output`, stdout contains JSON and nothing else. Progress and extraction counts go to stderr, so redirection is safe:

```bash
pina idl --path ./programs/counter_program > ./counter_program.json
jq . ./counter_program.json
```

With `--output`, the JSON is written to that file and stdout is unused:

```bash
mkdir -p ./idls
pina idl \
  --path ./programs/counter_program \
  --output ./idls/counter_program.json
```

The output file is replaced if it exists. Its parent directory must already exist.

## What the extractor reads

The extractor starts at `src/lib.rs` and follows Rust `mod` declarations, including `#[path = "..."]` modules. Missing unconditional module files are errors. Missing modules behind `#[cfg(...)]` are treated as inactive because their configuration may not apply to the IDL build. It derives the public IDL from source shapes rather than requiring a separate schema file.

It recognizes:

- `#[instruction]` payload structs and discriminator values;
- `#[account]` state layouts;
- `#[error]` enums;
- `#[pda]` typed seed declarations;
- `#[derive(Accounts)]` account order, mutability, and capability handles (`ReadonlyAccount`, `WritableAccount`, `SignerAccount`, `WritableSignerAccount`, `Option<...>`, `ReadonlyAccounts`, `WritableAccounts`);
- declarative `#[pina(validate(...))]` rules and direct validation chains for signer, writable, address, owner, and PDA metadata;
- `#[discriminator(entrypoint)]` generated dispatch as well as canonical and grouped instruction dispatch arms.

Read [Codama Workflow](../codama-workflow.md#extractor-coverage) for supported dispatch shapes and source-authoring rules.

## Program naming

By default, the Codama program name comes from `package.name` in the target `Cargo.toml`. `--name` changes the emitted name without changing the Rust package or source tree:

```bash
pina idl -p ./programs/counter_program --name counter_v2
```

## Failure modes

The command exits unsuccessfully when the path is not a readable program crate, `[package].name` is absent, modules cannot be resolved, more than one source file defines `process_instruction`, declarations conflict, PDA attributes or validation links cannot be resolved, a supported schema cannot be represented safely, or JSON/output-file writing fails. Diagnostics include source or path context where available. These checks are fail-closed: the CLI does not silently omit malformed PDA metadata or choose one of several entrypoint dispatch sources.

For complete client generation, continue with [`pina generate`](./generate.md).

## Canonical Program Metadata

Pina publishes an IDL to Solana's [Program Metadata program](https://github.com/solana-program/program-metadata) with these fixed semantics:

- seed: `idl`;
- account type: canonical metadata;
- authority: the deployed program's upgrade authority;
- source: direct, inline account data;
- encoding: UTF-8;
- compression: zlib;
- format: JSON.

The canonical PDA is derived from the program address and the fixed `idl` seed. This gives each program one authoritative IDL. Pina executes every fetch, diff, chunked write, and multisig transaction export natively in Rust over JSON-RPC — zero Node.js, npm, or `npx` runtime is required.

### Native chunking and staging

- Small compressed IDLs write in a single legacy transaction (inline `Write`).
- Large first-time publications stream chunked `Write` / `Extend` transactions directly to the canonical PDA (`[program, "idl"]` or `[program, authority, "idl"]`) and finish with `Initialize`.
- Large updates stage bytes in an authority-scoped deterministic staging PDA (`[program, authority, "pina-staging\0\0\0\0"]`) via `Write` / `Extend`, atomically swap the canonical metadata via `SetData`, and reclaim rent via `Close`, so zero ephemeral buffer keypairs are needed and multi-transaction Squads exports remain completely deterministic.

## Clusters, environments, and RPC safety

Every network operation accepts `--cluster <CLUSTER|URL>` or `--env <NAME>` (resolving `[environments.<name>]` from `pina.toml`). Accepted aliases are `mainnet` (`mainnet-beta`), `devnet`, `testnet`, `localnet`, and `localhost`.

Because `pina idl` talks to RPC endpoints directly in-process (never passing URLs to child-process `argv`), HTTPS RPC URLs with API-key paths or query parameters (such as Helius, Alchemy, QuickNode, or Triton) are supported. URL userinfo and fragments are still rejected, remote plaintext HTTP is rejected (loopback HTTP is accepted for local testing), and logs/plans redact URLs to their scheme + origin only.

## Fetch

```bash
pina idl fetch \
  --cluster mainnet \
  --program-id <PROGRAM_ADDRESS> \
  --output ./target/fetched/program.json
pina idl fetch --env mainnet --output ./target/fetched/program.json
```

`--program-id` may be omitted inside a discoverable Pina project or when `--env` sets `program_id`.

Fetch is deliberately fail-closed. Pina reads the canonical Program Metadata PDA over JSON-RPC, validates its 96-byte header, and locally applies a bounded zlib decode (capped at 16 MiB), UTF-8/JSON parsing, complete Codama root-node deserialization, and target-program comparison. It does not follow URL or external-account metadata. `--output` is written atomically; without it, stdout is the IDL JSON. `--json` wraps the document in a versioned result envelope for agents.

## Semantic diff

```bash
pina idl diff --env devnet

pina idl diff \
  --cluster mainnet \
  --program-id <PROGRAM_ADDRESS> \
  --file ./target/idl/program.json \
  --json
```

The comparison parses both documents as JSON. Object key order and whitespace do not matter; array order does. Exit statuses are:

| Status | Meaning                                                   |
| ------ | --------------------------------------------------------- |
| `0`    | Local and canonical on-chain IDLs are semantically equal. |
| `1`    | Discovery, validation, RPC, or decoding error.            |
| `2`    | Both IDLs are valid, but their semantic values differ.    |

## Publish directly

```bash
pina idl publish \
  --cluster devnet \
  --authority ~/.config/solana/upgrade-authority.json

pina idl publish --env mainnet --allow-mainnet --yes
```

Pina generates the project IDL unless `--file` is supplied. If `--program-id` is also supplied, it must equal `program.publicKey` inside that complete Codama document. Keypair files are validated in memory (4 KiB cap, owner-only `0600` permissions on Unix, Ed25519 keypair integrity) and never printed.

`--payer <KEYPAIR>` separates transaction fees and metadata-account rent from the upgrade authority. On the command line, `--payer` requires `--authority`; when targeting an environment with `--env`, configure `payer` under `[environments.<name>]` in `pina.toml` or pass both `--authority` and `--payer`. `--priority-fee <MICROLAMPORTS>` defaults to `100000`.

Interactive publication prints the cluster, program, and local IDL source, then requires the exact word `publish`. In CI, pass `--yes`. Mainnet and custom remote RPC submissions additionally require `--allow-mainnet`. Export mode never submits and requires neither flag.

## Export for review or a multisig

Export every planned transaction without submitting anything:

```bash
pina idl publish \
  --env mainnet \
  --export <MULTISIG_AUTHORITY> \
  --export-encoding base64 \
  --output ./idl-plan.txt
```

An exported authority is a noop signer used only to plan the transaction messages. Preserve every `[Transaction #N]` block in order when importing into Squads or another multisig. Default encoding is `base64` (`base58` is also supported).

Exported transactions contain a recent blockhash. If approval takes too long, regenerate the export; do not submit a partially approved subset from an old plan.

## Failure recovery

- **The authority is rejected:** verify the deployed program is upgradeable and the supplied signer is its current upgrade authority. Pina never falls back to non-canonical metadata.
- **The process stops during a multi-transaction write:** rerun `pina idl diff` first. If it differs, rerun the same publish command. The native planner inspects the existing PDA and staging PDA state to resume or finalize cleanly.
- **An exported blockhash expires:** discard the complete export and regenerate it.
- **Fetch reports unsupported content:** the canonical account is not direct zlib/UTF-8 JSON. Pina will not follow its URL or external account.
- **IDL program mismatch:** regenerate from the correct program or pass the correct target. Never publish by editing only `program.publicKey` to bypass the check.
