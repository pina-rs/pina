# `pina verify`

Build, anchor, audit, and independently verify deployed Solana programs natively — without requiring external `solana-verify` binaries or Node.js.

Every subcommand runs natively over JSON-RPC, HTTP, and Docker/Podman by default. Operators who want to use the optional external `solana-verify` 0.5.2 backend can pass `pina verify --solana-verify <COMMAND> ...`.

See the open, Pina-independent [Verified Build Specification (`pina-verify/v1`)](../specs/verify.md) for wire formats, schema versioning rules, and how independent agents or auditors can verify any program without installing Pina.

## End-to-end workflow

1. **Audit compile-time attack surface** (zero code execution):

   ```bash
   pina verify audit-build
   ```

2. **Build deterministically** inside Pina's air-gapped container:

   ```bash
   pina build --verify
   ```

3. **Compare the local `.so` with a deployed program or pre-deploy buffer**:

   ```bash
   pina verify check --program-id <ADDRESS> --cluster mainnet
   pina verify check --buffer <BUFFER_ADDRESS> --cluster mainnet --json
   ```

4. **Anchor the verification witness on-chain** (or export an unsigned Squads/multisig transaction):

   ```bash
   pina verify record \
     --program-id <ADDRESS> \
     --cluster mainnet \
     --build-record ./target/pina/verifiable/my_program-<HASH>.json \
     --authority ./upgrade-authority.json \
     --payer ./fee-payer.json \
     --priority-fee 10000 \
     --allow-mainnet
   ```

5. **Independently verify any deployed program or buffer** and emit a Multidimensional Trust Verdict (plus optional SLSA v1.0 VSA):

   ```bash
   pina verify program <PROGRAM_ID> --cluster mainnet --json
   ```

## `pina verify program` (Multidimensional Trust Verdict)

Evaluate any deployed program (or pre-deploy buffer) across **six independent security dimensions** instead of a single binary pass/fail flag (`pina verify program` takes `<PROGRAM_ID>` or `--buffer <ADDRESS>` with `--cluster <CLUSTER|URL>`, defaulting to `mainnet`; it does not accept `--env`):

1. **Bytecode**: loader type (BPF Loader v2, Upgradeable BPF Loader v3, Buffer, Loader v4), SBPF ISA version, trailing-zero-stripped SHA-256 digest, and deployed slot.
2. **Authority**: mutable vs. immutable upgrade authority, or third-party authority state.
3. **Provenance**: on-chain Program Metadata Program (`pina-verify`) canonical witness, optional third-party `--witness <PUBKEY>` PDAs, optional `otter-verify` PDA compatibility lookup, and/or external `--attestation <FILE>` (`build-record` v2 or v1).
4. **Toolchain**: pinned `anza-xyz/platform-tools` tag and SHA-256, driver version, Agave release, and catalog recognition (including Day-0 `--toolchain-catalog`).
5. **Build-time audit**: compile-time attack surface (`build.rs` scripts, `proc-macro` crates, non-registry/git/path dependencies, `[patch]` overrides).
6. **Reproducibility**: hermetic air-gapped container rebuild verdict (`verified`, `mismatch`, `unverified`, or `skipped`) plus Pina-free reproduction steps (`requiresPina: false`).

```bash
# Auto mode: discover provenance on-chain and rebuild hermetically when possible
pina verify program <PROGRAM_ID> --cluster mainnet

# Inspect mode: read-only on-chain + witness inspection without Docker
pina verify program <PROGRAM_ID> --cluster mainnet --mode inspect --json

# Pre-deploy buffer check against a local or CI build-record v2 attestation
pina verify program --buffer <BUFFER_ADDRESS> --cluster mainnet \
  --attestation ./target/pina/verifiable/my_program-<HASH>.json --json

# Emit and Ed25519 DSSE-sign an SLSA v1.0 Verification Summary Attestation
pina verify program <PROGRAM_ID> --cluster mainnet \
  --witness <AUDITOR_PUBKEY> \
  --emit-vsa ./verdict.vsa.json \
  --sign-vsa ./verifier-keypair.json \
  --json
```

| Mode          | Behavior                                                                           |
| ------------- | ---------------------------------------------------------------------------------- |
| `auto`        | Discover on-chain/external provenance, rebuild hermetically when available.        |
| `rebuild`     | Require a full hermetic rebuild; fails closed if provenance or runtime is missing. |
| `attestation` | Verify on-chain/external provenance and digests without executing a rebuild.       |
| `inspect`     | Read-only bytecode, authority, and witness inspection (never exits `3`).           |

| Exit code | Meaning                                                                        |
| --------- | ------------------------------------------------------------------------------ |
| `0`       | `verified`, `partially_verified`, or `inspect` mode without bytecode mismatch. |
| `2`       | Bytecode mismatch — rebuilt or attested executable hash differs from on-chain. |
| `3`       | `unverified` — no matching provenance found (non-inspect modes).               |
| `1`       | Operational, RPC, validation, or forced-rebuild error.                         |

Every `--json` verdict conforms to `verdict.v1.schema.json` (`schemaVersion: "1.0.0"`).

## `pina verify check` (Native Bytecode Comparison)

Compare a local `.so` executable against a deployed program or Upgradeable BPF Loader buffer natively over JSON-RPC:

```bash
pina verify check --program-id <ADDRESS> --cluster devnet
pina verify check --env mainnet --program ./target/deploy/my_program.so
pina verify check --buffer <BUFFER_ADDRESS> --cluster mainnet --json
```

Pina natively decodes BPF Loader v2, Upgradeable BPF Loader v3 (`Program` → `ProgramData`), pre-deploy `Buffer` accounts, and Loader v4 accounts, parses the ELF header (including SBPF ISA version), and compares trailing-zero-stripped SHA-256 hashes. Native JSON-RPC commands also accept authenticated HTTPS RPC URLs (such as Helius, Alchemy, QuickNode, or Triton) while redacting paths/queries to origin-only in output.

| Exit code | Meaning                                                     |
| --------- | ----------------------------------------------------------- |
| `0`       | The local and deployed executable hashes match.             |
| `2`       | The comparison completed, but the executable hashes differ. |
| `1`       | Validation, ELF parsing, or RPC access failed.              |

`check` is read-only.

## `pina verify record` (Native On-Chain Anchoring & Multisig Export)

Anchor a `pina build --verify` receipt on-chain without `solana-verify` or Node.js. By default, Pina writes a compact, zlib-compressed UTF-8 JSON `pina-verify` witness to Solana's **Program Metadata Program** (`ProgM6JCCvbYkfKqJYHePx4xxSUSqJp7rh8Lyv7nk7S`):

```bash
# Canonical witness resolved from [environments.mainnet] in pina.toml
pina verify record \
  --env mainnet \
  --build-record ./target/pina/verifiable/my_program-<HASH>.json \
  --priority-fee 10000 \
  --yes \
  --allow-mainnet

# Third-party auditor / non-canonical witness PDA ([program, authority, "pina-verify"])
pina verify record \
  --program-id <ADDRESS> \
  --cluster devnet \
  --build-record ./target/pina/verifiable/my_program-<HASH>.json \
  --authority ./auditor.json \
  --non-canonical \
  --yes

# Optional otter-verify PDA compatibility (required for OtterSec's default remote verifier)
pina verify record \
  --program-id <ADDRESS> \
  --cluster mainnet \
  --build-record ./target/pina/verifiable/my_program-<HASH>.json \
  --authority ./upgrade-authority.json \
  --compat otter-verify \
  --yes \
  --allow-mainnet
```

Before submitting or exporting, Pina:

1. Reads and freezes the build record and keypairs in memory, verifying the local artifact's executable hash matches the deployed on-chain program (exiting `2` on mismatch).
2. In interactive mode, displays the complete non-secret plan (backend, canonical flag, cluster, program ID, target PDA, repository, commit, hash, authority, payer, and priority fee) and requires typing `record`. Automation must pass `--yes`.
3. Requires `--allow-mainnet` (alias: `--acknowledge-mainnet`) for submissions to `mainnet` or unknown remote RPC origins (`--yes` does not imply it). Exports never submit and require neither flag.
4. Prefunds any rent-exemption gap cleanly (accounting for already-prefunded System-owned PDAs) and rejects unexpected account owners or corrupted metadata states fail-closed.
5. Compiles a bounded legacy Solana transaction (≤ 1,232 bytes), signs locally with Ed25519, and preserves the transaction signature if confirmation polling encounters transient RPC errors.

### Export for a multisig (Squads)

```bash
pina verify record \
  --program-id <ADDRESS> \
  --cluster mainnet \
  --build-record ./target/pina/verifiable/my_program-<HASH>.json \
  --export <MULTISIG_ADDRESS> \
  --output ./verification.tx \
  --export-encoding base64
```

Export never submits and requires no private key when a public authority address is passed after `--export`. The validated base64 (default) or base58 transaction wire payload is written atomically to `--output`.

## `pina verify submit` and `pina verify status` (Direct HTTP Remote Verifier)

Interact directly with a remote verification API over HTTP without spawning `solana-verify`:

```bash
pina verify submit --program-id <ADDRESS> --uploader <ADDRESS>
pina verify submit --env mainnet --uploader <ADDRESS> --json
pina verify submit --program-id <ADDRESS> --uploader <ADDRESS> --cluster devnet --json
pina verify status --program-id <ADDRESS>
pina verify status --env devnet --json
pina verify status --program-id <ADDRESS> --cluster devnet --json
```

Default endpoints are `https://verify.osec.io` (`mainnet`) and `https://verify-devnet.osec.io` (`devnet`). OtterSec's default endpoints look up an `otter-verify` PDA, so programs submitted there must first be recorded with `pina verify record --compat otter-verify`. Custom endpoints may be supplied via `--remote-url <URL>` (credential-free HTTPS or loopback HTTP origin). Unsupported clusters (`testnet`, `localnet`, or custom RPC URLs) fail closed unless `--remote-url` is provided. `uploader` is the public address that created the on-chain record, not a keypair. `status` is read-only.

## `pina verify audit-build` (Zero-Execution Supply-Chain Audit)

Inspect the compile-time attack surface of a program without compiling or executing any `build.rs` scripts or `proc-macro` crates:

```bash
pina verify audit-build
pina verify audit-build --project ./programs/my_program --json
```

Reports every `build.rs` script (with SHA-256 hashes), `proc-macro` dependency, git/path/external-registry dependency, and workspace `[patch]` override across normal and build dependencies (`dev-dependencies` are excluded). Emits `build-audit.v1` JSON (`schemaVersion: "1.0.0"`).

## `pina verify toolchains` (Decoupled SBF Toolchain Catalog)

List Pina's pinned `anza-xyz/platform-tools` archives and Agave `cargo-build-sbf` mappings, or validate an operator-supplied Day-0 catalog file:

```bash
pina verify toolchains
pina verify toolchains --json
pina verify toolchains --catalog ./custom-toolchains.json --json
```

## `pina verify schema` (Strict `SemVer` JSON Schemas)

Every verification JSON document emitted by Pina carries both a permanent `$schema` URI and a strict `MAJOR.MINOR.PATCH` `schemaVersion`. Major version bumps are breaking (consumers fail closed); minor version bumps are strictly additive.

```bash
pina verify schema --list
pina verify schema verdict
pina verify schema verdict --version 1.0.0
pina verify schema build-record --version 2.0.0
pina verify schema toolchain-catalog
pina verify schema build-audit
```

## Cluster aliases, RPC safety, and optional external backend

- **Canonical cluster aliases**: `mainnet` (`mainnet-beta` is accepted as an alias), `devnet`, `testnet`, and `localnet` (`localhost`). `program`, `submit`, and `status` default to `mainnet` when omitted; `check` and `record` always require `--cluster` or `--env`.
- **Custom RPC and remote-verifier URLs**: Native JSON-RPC commands (`verify check`, `verify record`, `verify program`) accept HTTPS RPC URLs (including API-key paths and query parameters, preferring `[environments.<name>].rpc_env`) and loopback HTTP (`127.0.0.1`, `[::1]`, `localhost`), rejecting userinfo and fragments while redacting logs and reports to origin-only. `--remote-url` on `verify submit`/`status` and optional `--solana-verify` mode enforce origin-only HTTPS (or loopback HTTP) URLs with no path, query, userinfo, or fragment. Rejected URLs are never echoed in error output so accidental credentials are never leaked into logs.
- **Keypair safety**: Authority and fee-payer keypair files must be private regular files (not symbolic links, bounded to 4 KiB, `0600` on Unix) whose Ed25519 public half cryptographically matches their secret half. Keypair bytes are frozen in memory before confirmation and never printed or passed in process arguments.
- **Optional `solana-verify` backend**: Pass `pina verify --solana-verify <COMMAND> ...` to delegate `check`, `record`, `submit`, or `status` to an external `solana-verify 0.5.2` executable. Native-only options (`--buffer`, `--payer`, `--priority-fee`, `--non-canonical`, `--compat`, `--remote-url`, `--cluster` other than `mainnet` on `submit`/`status`, and `--json`) are rejected fail-closed in `--solana-verify` mode rather than silently ignored.
