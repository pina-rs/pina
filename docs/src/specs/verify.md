# Verified Builds Specification (`pina-verify/v1`)

This specification defines Pina's open, tool-independent protocol for building, anchoring, and verifying Solana SBF programs. Every format below is documented so any independent auditor, explorer, wallet, or AI agent can reproduce and verify a deployed program **without installing or trusting Pina** (`requiresPina: false`).

## 1. Executable Digest Semantics

All bytecode comparisons strip trailing zero bytes (`0x00`) from the SBF ELF64 payload before computing SHA-256, matching Solana's canonical deployed-program hashing rules across:

- **BPF Loader v2** (`BPFLoader2111111111111111111111111111111111`): entire account data is ELF64 bytecode.
- **Upgradeable BPF Loader v3** (`BPFLoaderUpgradeab1e11111111111111111111111`):
  - `Program` account (`36` bytes): `u32(2)` + `32`-byte `ProgramData` pubkey.
  - `ProgramData` account (`>= 45` bytes): `u32(3)` + `u64` deployed slot + `Option<Pubkey>` (`1` + `32` bytes) upgrade authority + ELF64 bytecode at offset `45`.
  - `Buffer` account (`>= 37` bytes): `u32(1)` + `Option<Pubkey>` (`1` + `32` bytes) buffer authority + ELF64 bytecode at offset `37`.
- **Loader v4** (`LoaderV411111111111111111111111111111111111`):
  - `48`-byte header (`u64` slot + `32`-byte authority + `u64` status: `0` retracted, `1` deployed, `2` finalized) + ELF64 bytecode at offset `48`.

Reference one-liner (zero Pina dependency):

```bash
python3 -c 'import hashlib, pathlib; print(hashlib.sha256(pathlib.Path("program.so").read_bytes().rstrip(b"\x00")).hexdigest())'
```

## 2. Strict `SemVer` Schema Versioning Contract

Every machine-readable JSON document emitted by `pina verify` carries both a permanent `$schema` URI and a strict `MAJOR.MINOR.PATCH` `schemaVersion` (no leading zeroes, pre-release labels, or build metadata):

| Document            | Current `schemaVersion` | Permanent `$schema` URI                                           | Command                          |
| ------------------- | ----------------------- | ----------------------------------------------------------------- | -------------------------------- |
| `verdict`           | `1.0.0`                 | `https://pina.rs/schemas/verify/v1/verdict.schema.json`           | `pina verify program --json`     |
| `build-record`      | `2.0.0`                 | `https://pina.rs/schemas/verify/v2/build-record.schema.json`      | `pina build --verify`            |
| `toolchain-catalog` | `1.0.0`                 | `https://pina.rs/schemas/verify/v1/toolchain-catalog.schema.json` | `pina verify toolchains --json`  |
| `build-audit`       | `1.0.0`                 | `https://pina.rs/schemas/verify/v1/build-audit.schema.json`       | `pina verify audit-build --json` |

Compatibility rules enforced by every Pina reader and required of third-party verifiers:

1. **Major version mismatch (fail-closed)**: consumers MUST refuse to parse any document whose `schemaVersion` major component differs from the supported major version.
2. **Minor version bumps (strictly additive)**: new fields are optional; consumers on the same major version ignore unknown keys (`additionalProperties: true`).
3. **Patch version bumps**: documentation or constraint clarifications only; wire format unchanged.

Inspect embedded Draft 2020-12 JSON Schemas offline with `pina verify schema --list` or `pina verify schema <DOCUMENT> --version <X.Y.Z>`.

## 3. Decoupled SBF Toolchain & Air-Gapped Build Protocol

Instead of freezing one monolithic Solana CLI image, Pina decouples three independent pins:

1. **Build driver**: `cargo-build-sbf` (pinned crate version) or `sbpf-linker` (upstream Rust nightly + `-Z build-std=core`).
2. **`anza-xyz/platform-tools` archive**: exact release tag (e.g. `v1.58`) verified by SHA-256 before extraction.
3. **Target SBPF ISA**: `v3` by default (`--arch v3`).

Hermetic builds execute in two strict phases:

1. **Host preparation (network allowed)**:
   - Export an immutable snapshot of Git-tracked files (`git read-tree` + `git checkout-index` + byte-for-byte `git cat-file` verification) and compute `sourceTreeSha256`.
   - Run the zero-execution static build-time audit (`cargo metadata` only — never compiles `build.rs` or proc-macros).
   - Populate a content-addressed `cargo vendor --locked` cache keyed by `cargoLockSha256`.
2. **Air-gapped compilation (zero network)**:
   - Mount `/work:ro`, `/vendor:ro`, `/vendor-config:ro`, and `/target:rw`.
   - Execute with `--platform=linux/amd64`, `--network=none`, `--read-only`, `--cap-drop=ALL`, `--security-opt=no-new-privileges`, `SOURCE_DATE_EPOCH=0`, `CARGO_INCREMENTAL=0`, `TZ=UTC`, `LC_ALL=C`, and `--remap-path-prefix`.
   - Emit an in-toto v1 Statement (`build-record.v2.schema.json`) containing Pina-free reproduction steps.

## 4. On-Chain Anchor Protocol (Program Metadata Program)

Pina anchors compact verification witnesses on Solana's canonical **Program Metadata Program** (`ProgM6JCCvbYkfKqJYHePx4xxSUSqJp7rh8Lyv7nk7S`):

- **Seed**: `"pina-verify"` padded with trailing zero bytes to 16 bytes (`[b'p', b'i', b'n', b'a', b'-', b'v', b'e', b'r', b'i', b'f', b'y', 0, 0, 0, 0, 0]`).
- **Canonical PDA** (upgrade authority): `find_program_address(&[program_id, seed], &PMP_PROGRAM_ID)`.
- **Non-canonical witness PDA** (independent auditor / third-party verifier): `find_program_address(&[program_id, authority, seed], &PMP_PROGRAM_ID)`.
- **Header layout (`96` bytes)**:
  - `[0]`: discriminator `2` (`AccountDiscriminator::Metadata`)
  - `[1..33]`: `program` pubkey
  - `[33..65]`: `authority` pubkey (all-zero when frozen/immutable)
  - `[65]`: `mutable` flag (`0` or `1`)
  - `[66]`: `canonical` flag (`0` or `1`)
  - `[67..83]`: 16-byte seed (`pina-verify\0\0\0\0\0`)
  - `[83]`: encoding `1` (UTF-8)
  - `[84]`: compression `0` (none) or `2` (zlib, bounded to 64 KiB decompressed)
  - `[85]`: format `1` (JSON)
  - `[86]`: data source `0` (direct)
  - `[87..91]`: little-endian `u32` payload byte length
  - `[91..96]`: reserved padding
  - `[96..]`: UTF-8 JSON (or zlib-compressed UTF-8 JSON) `OnChainVerifyWitness` (`schemaVersion: "1.0.0"`).

Legacy **`otter-verify`** PDAs (`verifycLy8mB96wd9wqq3WDXQwM4oU6r42Th37Db9fC`, seeds `["otter_verify", authority, program_id]`) remain supported for both reading (fallback in `pina verify program`) and writing (`pina verify record --compat otter-verify`).

## 5. Multidimensional Trust Verdict (6 Orthogonal Dimensions)

`pina verify program` never collapses security into a single ambiguous boolean. Every verdict (`verdict.v1.schema.json`) reports six independent dimensions:

1. **`bytecode`**: `match` | `mismatch` | `unverified` (on-chain, rebuilt, and attested SHA-256 digests + ELF64 SBPF version).
2. **`authority`**: `immutable` | `upgradeable` | `retracted` (mutability posture and current upgrade authority).
3. **`provenance`**: `canonical_onchain` | `witness_onchain` | `compat_otter_verify` | `external_bundle` | `none` (plus all queried third-party witnesses).
4. **`toolchain`**: `catalog_pinned` | `custom_digest` | `unverified` (driver, Agave release, `platform-tools` version + SHA-256, Rust version, SBPF arch, OCI builder image).
5. **`buildSurface`**: `clean` | `review_recommended` | `elevated_risk` | `unavailable` (`build.rs` count, `proc-macro` count, non-registry dependencies, workspace `[patch]` count).
6. **`reproducibility`**: `rebuilt_bit_exact` | `attested_only` | `not_rebuilt` | `mismatch` (whether an air-gapped `--network=none` container rebuild reproduced the exact on-chain bytes).

Exit codes: `0` (`verified`, `partially_verified`, or `inspect` without mismatch), `2` (`mismatch`), `3` (`unverified` in non-inspect modes), `1` (operational/RPC/validation error).

## 6. SLSA v1.0 DSSE Verification Summary Attestations (VSA)

Passing `--emit-vsa <FILE>` writes an in-toto v1 Statement with `predicateType: "https://slsa.dev/verification_summary/v1"` embedding the full `TrustVerdict`. Passing `--sign-vsa <KEYPAIR>` wraps that Statement in a standard DSSE envelope (`payloadType: "application/vnd.in-toto+json"`) signed with Ed25519 over the canonical DSSE Pre-Authentication Encoding:

```text
PAE(payloadType, payload) = "DSSEv1 " + len(payloadType) + " " + payloadType + " " + len(payload) + " " + payload
```

Any verifier with an Ed25519 library (e.g. `ed25519-dalek`, `@noble/ed25519`, or `PyNaCl`) can validate `signatures[0].sig` against the base58 Solana public key in `signatures[0].keyid` without Pina.

## 7. Independent Audit Protocol for LLMs and External Agents

An external agent or auditor verifying a program **without trusting Pina** should:

1. **Read on-chain bytecode directly over JSON-RPC** (`getAccountInfo` on the program + `ProgramData` account, stripping the 45-byte header and trailing `0x00` bytes) and compute `onChainSha256`.
2. **Read on-chain provenance directly** from the Program Metadata Program canonical PDA (`[program_id, "pina-verify\0\0\0\0\0"]`), decompress the bounded zlib payload, and record `repository`, `revision`, `cargoLockSha256`, `platformToolsVersion`, `platformToolsSha256`, and `builderImage`.
3. **Inspect the build-time attack surface before executing any compiler** (`cargo metadata` on the checked-out commit — inspect every `build.rs` and `proc-macro` crate and verify `Cargo.lock` matches `cargoLockSha256`).
4. **Reproduce the build air-gapped** using `independentReproduction.steps` (or building `docker/sbf-builder/Dockerfile` locally with the pinned `PLATFORM_TOOLS_SHA256`) with `--network=none --read-only --cap-drop=ALL`.
5. **Compare the trailing-zero-stripped SHA-256** of the rebuilt `.so` against `onChainSha256` from step 1, and separately report upgradeability (`authority.mutable`) and build-surface risk.
