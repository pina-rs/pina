# `pina build`

Build the current Pina program for SBF and refresh its Codama IDL.

## Synopsis

```text
pina build [OPTIONS]
```

| Input                           | Default             | Meaning                                                                                    |
| ------------------------------- | ------------------- | ------------------------------------------------------------------------------------------ |
| `-p, --project <DIR>`           | current directory   | Start directory for project discovery.                                                     |
| `--features <FEATURE>`          | none                | Extra Cargo features; repeat or separate by commas.                                        |
| `--no-default-features`         | off                 | Disable the program's default Cargo features.                                              |
| `--no-lto`                      | off                 | Skip the default fat-LTO link for the deployed program.                                    |
| `--no-size-profile`             | off                 | Skip the production release profile (`lto`, `codegen-units = 1`, `opt-level = 3`).         |
| `--overflow-checks`             | off                 | Keep arithmetic overflow checks enabled in the production profile.                         |
| `--verify`                      | off                 | Build deterministically in Pina's air-gapped hermetic SBF container.                       |
| `--platform-tools <VERSION>`    | from config/catalog | Override the `anza-xyz/platform-tools` release tag (for example `v1.58`).                  |
| `--agave <VERSION>`             | from config/catalog | Override the target Agave release version (for example `4.4.2`).                           |
| `--sbpf-arch <ARCH>`            | `v3`                | Override the target SBPF ISA version (`v0`, `v1`, `v2`, `v3`, or `v4`).                    |
| `--toolchain-catalog <FILE>`    | built-in catalog    | Supply a Day-0 `toolchain-catalog` JSON file for newer `platform-tools` releases.          |
| `--container-runtime <COMMAND>` | auto-detected       | Select `docker` or `podman` explicitly for native verified builds.                         |
| `--local-builder`               | off                 | Synthesize and cache the deterministic builder image locally instead of pulling from GHCR. |
| `--solana-verify [<COMMAND>]`   | off                 | Opt into the legacy `solana-verify` 0.5.2 wrapper instead of Pina's native builder.        |

`bpf-entrypoint` is always enabled and deduplicated from explicit features.

SBF compilation delegates to the Agave CLI's `cargo-build-sbf` driver, which owns the SBF toolchain (its own `rustc` and `sbf-linker` from `platform-tools`). The Agave CLI must therefore be installed and on `PATH` for ordinary local builds; a nightly toolchain with `rust-src` is no longer required.

Every Pina SBF build passes `--arch v3` by default. `cargo-build-sbf` 4.4 and newer (Agave 4.4+) default to SBPF v3, whereas 4.3 and older silently emit SBPF v0. Once [SIMD-0500](https://solana.com/upgrades/sbpfv3-programs) is active, the network rejects new deploys and upgrades of v0, v1, and v2 programs. Install `cargo-build-sbf` 4.4 or newer. A driver older than 4.4 still works when `cargo-build-sbf --help` accepts `--arch v3`; `pina doctor` warns in that case and fails when the flag is missing. Platform-tools v1.53 or newer can emit v3.

## Outputs

Pina uses Cargo metadata, including `CARGO_TARGET_DIR`, to derive stable output paths:

```text
<cargo-target>/deploy/<library-name>.so
<cargo-target>/idl/<library-name>.json
```

The library target name is authoritative. It may differ from the package name when `[lib].name` is set.

Cargo output is streamed to the terminal. Pina stages both outputs first and atomically replaces each destination file. A project-scoped advisory lock prevents concurrent builds from interleaving different IDL and SBF versions. If the second replacement fails, Pina attempts to restore the previous IDL. A failed Cargo build does not publish either output; the two separate files do not form a crash-atomic filesystem transaction.

```bash
pina build
pina build --features logs --no-default-features
pina build --project ./programs/counter
```

## Deterministic verified-build artifacts

`pina build --verify` runs Pina's **native two-phase hermetic container builder** (supporting both Docker and Podman). It does not query a cluster, compare an on-chain program, upload verification metadata, or require `solana-verify`.

### Why Pina decouples `platform-tools` from Agave releases

The actual Rust compiler (`rustc`) and LLVM backend that compile Solana programs live in `anza-xyz/platform-tools`, not in the monolithic Agave validator release. Pinning a `platform-tools` archive SHA-256 alongside a thin `cargo-build-sbf` driver version lets Pina support Day-0 Agave and `platform-tools` releases without waiting for upstream third-party Docker image maps.

Inspect the built-in catalog at any time:

```bash
pina verify toolchains
```

Pin a toolchain in `pina.toml` under `[verify]`, in `[workspace.metadata.solana]`, or via CLI flags:

```toml
[verify]
agave = "4.4.2"
driver = "cargo-build-sbf"
driver_version = "4.6.0"
platform_tools = "v1.58"
sbpf_arch = "v3"
```

For a brand-new `platform-tools` release before Pina updates its built-in catalog, provide `verify.platform_tools_sha256` in `pina.toml` or pass `--toolchain-catalog ./custom-toolchains.json` alongside `--local-builder`.

### Two-phase air-gapped execution

1. **Clean Git snapshot**: Pina copies only files tracked in the Git index into a private temporary snapshot. Staged, unstaged, and untracked files cause the build to fail. Ignored files (`.env`, keypairs, `node_modules`, `.devenv`, ordinary `target/`) are never mounted into the container. Tracked symbolic links and Git submodules are rejected.
2. **Pre-build static surface audit**: Before compiling, Pina inspects the resolved Cargo dependency graph without executing any build scripts or proc-macros (`pina verify audit-build`) and embeds the audit summary in the build record.
3. **Phase 1 (dependency vendor cache)**: Dependencies declared in the tracked `Cargo.lock` are vendored into a content-addressed cache keyed by `SHA-256(Cargo.lock)`.
4. **Phase 2 (air-gapped container compilation)**: The container compiles with `--network=none`, `--read-only`, `--cap-drop=ALL`, `--security-opt=no-new-privileges`, fixed mount path `/work`, `SOURCE_DATE_EPOCH=0`, `CARGO_INCREMENTAL=0`, `--offline --locked`, and path-remapping `--remap-path-prefix` flags so output bytes are independent of host paths, timestamps, and network state.

```bash
pina build --verify
pina build --verify --platform-tools v1.58 --sbpf-arch v3
pina build --verify --features logs --no-default-features
pina build --verify --local-builder
```

### Build outputs and `build-record.v2` (in-toto v1)

The deterministic build publishes the same canonical deployment paths as an ordinary build:

```text
<cargo-target>/deploy/<library-name>.so
<cargo-target>/idl/<library-name>.json
```

It also writes a content-addressed `.so` copy and a **versioned `build-record.v2` (in-toto v1 Statement)** JSON receipt:

```text
<cargo-target>/pina/verifiable/<library-name>-<executable-hash>.so
<cargo-target>/pina/verifiable/<library-name>-<executable-hash>.json
```

The executable hash removes trailing zero padding before SHA-256, matching on-chain program data semantics. Every v2 build record carries a permanent `$schema` URI, a strict `SemVer` `schemaVersion` (`"2.0.0"`), the `in-toto` v1 `subject` digest, source repository, full commit SHA, deterministic `sourceTreeSha256`, `cargoLockSha256`, pinned `platform-tools` tag and SHA-256, `driver` and `driverVersion`, `sbpfArch`, `buildTimeAudit`, and Pina-free `reproduce` instructions (`requiresPina: false`).

Pina atomically replaces each destination file. The content-addressed artifact and build record are written before the canonical artifact and IDL. Consumers must always recompute the executable hash before trusting a record, and publication workflows must independently confirm that the recorded revision is reachable from the public remote.

### Release profile reproducibility

A verified build does not apply Pina's implicit CLI size profile. Because anyone reproducing a program rebuilds from the committed Git revision, compiler profile settings must live in `[profile.release]` in the workspace manifest (the layout `pina init` generates) so local and verified builds compile identically. When a requested size profile would make the two artifacts differ, `pina build --verify` warns and names the missing setting.

### Legacy `solana-verify` escape hatch

Operators who explicitly need the legacy `solana-verify` 0.5.2 workflow can opt in with `--solana-verify`:

```bash
pina build --verify --solana-verify
pina build --verify --solana-verify /path/to/solana-verify
```

In legacy mode, Pina requires the exact version string `solana-verify 0.5.2`, a clean Git worktree with `[workspace.metadata.cli] solana = "4.3.0"` in the Git root `Cargo.toml`, and a running Docker daemon on Linux or macOS, and emits a v1 build record.

Project discovery uses the nearest ancestor `pina.toml`. Existing projects without that file fall back to Cargo metadata; an ambiguous workspace root fails with the candidate package names instead of guessing.

See [Project Configuration](./configuration.md) for the complete `pina.toml` schema, [`pina verify`](./verify.md) for on-chain anchoring and multidimensional verification, and the [Verified Build Specification (`pina-verify/v1`)](../specs/verify.md) for the open protocol contract.
