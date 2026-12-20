# Project Configuration

`pina.toml` is the project marker used by `pina build` and `pina generate`. Pina searches from the command's `--project` directory, or the current directory, through its ancestors and uses the nearest configuration file.

The complete schema is intentionally small. Every section is optional; an empty file uses every default, and unknown sections and fields are rejected so misspellings cannot silently change a build.

```toml
[project]
program = "." # directory containing the program Cargo.toml
# idl_dir = "target/idl"             # override where generated IDLs are written

# Optional named path anchors. Values may reference `{{root}}`.
[project.paths]
sdks = "{{root}}/sdks"

[clients]
output = "clients" # root directory for generated clients
languages = ["cpi", "rust", "typescript"]
mode = "auto" # destination lifecycle policy
scaffold = true # initialize missing manifests and entrypoints

[lints] # optional per-lint level overrides
deny_unused_account_borrow_guards = "deny"

[locks] # optional intentional write-lock hotspots for `pina locks`
allow = ["program_config"]

# Optional persisted disambiguation answers for `pina migrations create`.
[migrations.answers]
rename = ["value:points"]
assume_removed = []
manual = []

# Optional margin applied to recorded compute unit measurements.
[compute_units]
margin_percent = 20

# Optional decoupled SBF verified-build toolchain pins for `pina build --verify`.
[verify]
agave = "4.4.2"
driver = "cargo-build-sbf"
driver_version = "4.6.0"
platform_tools = "v1.58"
sbpf_arch = "v3"

# Optional target-specific overrides. Any of output, mode, and scaffold may be set.
[clients.cpi]
output = "onchain/cpi"
scaffold = false

[clients.dart]
mode = "update"

# Optional named deployment environments for `--env <NAME>`.
[environments.devnet]
cluster = "devnet"
upgrade_authority = "~/.config/solana/devnet-authority.json"
payer = "~/.config/solana/devnet-payer.json"
deploy_mode = "direct"
freeze_migrations = false
publish_idl = true

[environments.mainnet]
cluster = "mainnet"
rpc_env = "MAINNET_RPC_URL"
upgrade_authority = "<SQUADS_VAULT_PUBKEY>"
payer = "~/.config/solana/mainnet-payer.json"
deploy_mode = "squads"
freeze_migrations = true
verifiable = true
publish_idl = true
anchor_verify = ["pmp"]

# Optional project-wide defaults for `pina release`.
[release]
default_env = "devnet"
output_dir = "target/pina/releases"
require_migrations_check = true
require_locks = true
```

## Path fields and anchors

Configuration paths are resolved relative to the directory containing `pina.toml`. Paths may also climb out of the project directory with `..`, or anchor at the repository root with template anchors:

- `{{root}}` expands to the git repository root — the working-tree top level, discovered with `git rev-parse --show-toplevel`. Linked worktrees resolve to the worktree itself, so each worktree gets its own output locations. Without a git binary, Pina falls back to the nearest ancestor containing a `.git` entry (a directory for repositories, a file for worktrees). Using `{{root}}` outside a repository is an error.
- A declared anchor such as `{{ sdks }}` expands to the value of the `[project.paths]` entry of the same name. Entry values may only reference `{{root}}` — they cannot reference each other — which keeps resolution single-step and cycle-free. Anchor names must match `[A-Za-z_][A-Za-z0-9_-]*`; `root` is reserved. Whitespace inside the braces is allowed (`{{ sdks }}` and `{{sdks}}` are the same anchor).

The discovery directory for `{{root}}` is the `pina.toml` folder, so a config nested in `programs/my_program/` can still write clients to `{{root}}/clients`. Output validation uses the same repository boundary even when no anchor is used.

Validation rules for every configured path:

| Rule                 | Behavior                                                                                                                                                                                                                                                                               |
| -------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Non-empty            | An empty or whitespace-only path is rejected.                                                                                                                                                                                                                                          |
| Relative or anchored | Literal absolute paths (`/tmp/clients`, `C:\tmp`) are rejected; write `{{root}}/...` instead so the anchor is explicit.                                                                                                                                                                |
| `..` traversal       | Allowed within the repository for configured outputs. Input paths such as `project.program` may leave the repository. Traversing above the filesystem root is rejected.                                                                                                                |
| Symbolic links       | Existing components beneath the trusted base (the project directory or the repository root for anchored paths) may not be symbolic links. Generation-time checks still refuse destinations that are themselves links, link-like targets, filesystem roots, or a git working-tree root. |

Command-line path overrides follow normal shell behavior instead: `pina generate --output <DIR>` resolves a relative directory from the caller's current working directory, and `..` is accepted. Standard Cargo variables remain supported. In particular, a relative `CARGO_TARGET_DIR` or `CARGO_BUILD_TARGET_DIR` is resolved by Cargo metadata and passed to the compiler as an explicit absolute target directory.

Configured IDL and Cargo target directories must stay inside the Git worktree, or the Cargo workspace outside a repository. Pina checks these destinations during discovery, before creating output directories. Cargo's own target directory may be a symbolic link — shared build caches redirect `target/` this way, and Pina accepts it — but a path `pina.toml` configures still may not traverse one. Set `CARGO_TARGET_DIR` or `CARGO_BUILD_TARGET_DIR` in the invoking environment, or configure `build.target-dir` in an operator Cargo config outside the repository (such as an ancestor `.cargo/config.toml` strictly above the outermost Git repository or an out-of-tree `$CARGO_HOME/config.toml`), to use an external build directory; the default IDL directory follows that override, while repository-local Cargo configuration inside the tree (including enclosing superprojects, workspaces, `include` directives, and in-tree `$CARGO_HOME` paths) still cannot escape it. An explicit `project.idl_dir` must still stay inside the repository. The `generate --output` flag relocates clients only and does not authorize an external IDL directory.

## `[project]` fields

| Field                  | Required | Default                    | Meaning                                                                                                                                                   |
| ---------------------- | -------- | -------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `project.program`      | no       | `.`                        | Directory containing the program `Cargo.toml`. May contain `..` or anchors. The directory must contain a Cargo package with a library (or cdylib) target. |
| `project.idl_dir`      | no       | Cargo target directory/idl | Override for generated IDL files. `pina build` writes `<idl_dir>/<library-name>.json`.                                                                    |
| `project.sbpf_linker`  | no       | `false`                    | Experimental: compile SBF artifacts with nightly Rust + `sbpf-linker` (`bpfel-unknown-none`) instead of `cargo-build-sbf`. Alias: `sbpf-linker`.          |
| `project.paths.<name>` | no       | —                          | Declares a named path anchor usable as `{{ name }}` in any path field. Values may reference `{{root}}`.                                                   |

## `[clients]` fields

| Field               | Required | Default              | Meaning                                                                                                                                                                                                                                                               |
| ------------------- | -------- | -------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `clients.output`    | no       | `clients`            | Root directory for generated client ecosystems. Resolved relative to the `pina.toml` directory, and every configured output must resolve inside the project's Git worktree; pass `--output` on the command line to publish outside it.                                |
| `clients.languages` | no       | `rust`, `typescript` | Which ecosystems to generate: any of `cpi`, `rust`, `rust-kit`, `typescript`, `dart`, `cli-rust`, `cli-ts`, and `cli-dart`. `rust-kit` is opt-in (not in the default `pina init` list) and emits off-chain Solana Kit clients via `codama-renderers-rust-solana-kit`. |
| `clients.mode`      | no       | `auto`               | Default destination policy for every selected client; see the mode table below.                                                                                                                                                                                       |
| `clients.scaffold`  | no       | `true`               | Whether missing package-level files (manifests, entrypoints) are initialized around the generated sources.                                                                                                                                                            |

`<target>` in the per-client table below is one of the language names, using `snake_case` for hyphenated targets (`[clients.rust_kit]`, `[clients.cli_rust]`, `[clients.cli_ts]`, `[clients.cli_dart]`). Dart is the Dart and Flutter target; there is no separate Flutter generator.

| Field                       | Required | Default            | Meaning                                                                                                             |
| --------------------------- | -------- | ------------------ | ------------------------------------------------------------------------------------------------------------------- |
| `clients.<target>.output`   | no       | target name        | Destination beneath `clients.output`. Anchored values may reach anywhere inside the Git worktree, never outside it. |
| `clients.<target>.mode`     | no       | `clients.mode`     | Destination policy for one target.                                                                                  |
| `clients.<target>.scaffold` | no       | `clients.scaffold` | Scaffold policy for one target.                                                                                     |

Selecting a CLI target implies its base client (`cli-rust` ⇒ `rust`, `cli-ts` ⇒ `typescript`, `cli-dart` ⇒ `dart`), and projects normally pick one CLI; selecting several prints a warning. CLI apps render into `clients/cli-rust`, `clients/cli-ts`, and `clients/cli-dart` respectively — the Dart CLIs share one package at `cli-dart` with a `bin/<library-name>.dart` executable per program. Override hyphenated targets under their `snake_case` tables (`[clients.rust_kit]`, `[clients.cli_rust]`, `[clients.cli_ts]`, `[clients.cli_dart]`).

Override the selection for one run with repeatable `--client cpi`, `--client rust`, `--client rust-kit`, `--client typescript`, `--client dart`, `--client cli-rust`, `--client cli-ts`, or `--client cli-dart` flags. `rust` and `rust-kit` coexist: the former is the PinaPod / Agave-instruction wire client; the latter is the portable Solana Kit client. There is no `cli-rust-kit`.

## `[lints]` fields

| Field               | Required | Default        | Meaning                                                                                                                                                                    |
| ------------------- | -------- | -------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `lints.<lint-name>` | no       | built-in level | Per-lint override: `allow`, `warn`, or `deny`. Names are validated against the bundled lint catalog; see [Run Security Lints](./lint.md) for the full lint-level workflow. |

## `[locks]` fields

| Field         | Required | Default | Meaning                                                                                                                                                                                                                                                                                                                               |
| ------------- | -------- | ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `locks.allow` | no       | `[]`    | Hotspots the program keeps on purpose, by account name, such as an admin configuration only admin instructions write. `pina locks` still reports them, marked allowed, and `--deny-hotspots` ignores them. Every entry must name a current hotspot; an entry that names none fails the command. See [Report Write Locks](./locks.md). |

## `[migrations.answers]` fields

These answers are replayed by `pina migrations create` so fresh clones and CI repeat a decision made once. See [the migration flow](../migrations/flow.md) for the on-chain behavior; this section covers only the configuration.

| Field                               | Required | Default | Meaning                                                                                                                                                                                                                |
| ----------------------------------- | -------- | ------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `migrations.answers.rename`         | no       | `[]`    | Persisted rename answers in `from:to` form (for example `"value:points"`). `pina migrations create` consults them before prompting; command-line flags override them per field, and a contradicting flag fails closed. |
| `migrations.answers.assume_removed` | no       | `[]`    | Persisted data-dropping acknowledgements, replayed the same way.                                                                                                                                                       |
| `migrations.answers.manual`         | no       | `[]`    | Persisted `--manual` answers: added fields whose conversion is written by hand rather than generated.                                                                                                                  |

The migration policy is not configured here. The version envelope width and the `auto` policy live only in `migrations/manifest.json`, the one source macros read, and `pina migrations create --version-type` and `--auto` record them there; see [Manage ABI migrations](./migrations.md#opt-whole-kinds-in).

Hand-editing the manifest, `migrations/publications.json`, or generated transition files is never allowed. Individual contracts can still opt out of a recorded policy with an explicit `migrations = false` attribute.

## `[compute_units]` fields

These settings turn the measurements `pina test --record-compute-units` writes to `compute-units.json` into the compute unit limits generated clients request. See [compute unit limits](./generate.md#compute-unit-limits) for the formula and what each client receives.

| Field                          | Required | Default | Meaning                                                                                                                                                                                                                                            |
| ------------------------------ | -------- | ------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `compute_units.margin_percent` | no       | `20`    | Percentage added to each measurement before it is rounded up to a hundred and the compute budget instructions' 300 units are added. Raise it when real inputs cost more than the recorded test fixtures. `margin-percent` is accepted as an alias. |

The margin applies at generation time, so changing it and running `pina generate` updates every limit without recording again.

## `[verify]` fields

These settings pin the decoupled SBF toolchain used by `pina build --verify` without waiting for a new Pina release or an external `solana-verify` image map. Every field is optional; omitted fields fall back to `[workspace.metadata.solana]`, `[workspace.metadata.cli]`, and Pina's built-in SBF toolchain catalog (inspect with `pina verify toolchains`). Both `snake_case` and `kebab-case` aliases are accepted.

| Field                          | Required | Default                 | Meaning                                                                                                                                                   |
| ------------------------------ | -------- | ----------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `verify.agave`                 | no       | latest catalog entry    | Target Agave release version (for example `"4.4.2"`).                                                                                                     |
| `verify.driver`                | no       | `"cargo-build-sbf"`     | SBF compilation driver: `"cargo-build-sbf"` or `"sbpf-linker"`.                                                                                           |
| `verify.driver_version`        | no       | matched from catalog    | Exact driver crate version (for example `"4.6.0"`). Alias: `driver-version`.                                                                              |
| `verify.platform_tools`        | no       | matched from catalog    | Exact `anza-xyz/platform-tools` release tag (for example `"v1.58"`). Alias: `platform-tools`.                                                             |
| `verify.platform_tools_sha256` | no       | matched from catalog    | Explicit 64-hex SHA-256 digest for a Day-0 `platform-tools-linux-x86_64.tar.bz2` archive not yet in the built-in catalog. Alias: `platform-tools-sha256`. |
| `verify.sbpf_arch`             | no       | `"v3"`                  | Target SBPF ISA version: `"v0"`, `"v1"`, `"v2"`, `"v3"`, or `"v4"`. Alias: `sbpf-arch`.                                                                   |
| `verify.rust_version`          | no       | matched from catalog    | Rust compiler version pinned for `sbpf-linker` or audit metadata. Alias: `rust-version`.                                                                  |
| `verify.builder_image`         | no       | catalog `ghcr.io` image | Optional prebuilt OCI builder image reference (preferably digest-pinned with `@sha256:...`). Alias: `builder-image`.                                      |

Command-line overrides on `pina build --verify` (`--platform-tools`, `--agave`, `--sbpf-arch`, `--toolchain-catalog`, `--container-runtime`, `--local-builder`) override `[verify]` for a single invocation. See [`pina build`](./build.md#deterministic-verified-build-artifacts) and [`pina verify`](./verify.md) for the complete verification workflow.

## `[environments.<name>]` fields

Declare named deployment environments (such as `devnet`, `staging`, `mainnet`) once in `pina.toml` and pass `--env <NAME>` to `pina release`, `pina deploy`, `pina rehearse`, `pina verify` (`check`, `record`, `submit`, and `status`; `pina verify program` does not accept `--env`), and `pina idl` (`fetch`, `diff`, and `publish`).

| Field               | Required | Default                                                                                 | Meaning                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| ------------------- | -------- | --------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `cluster`           | no       | —                                                                                       | Named cluster (`localnet`, `devnet`, `testnet`, `mainnet`) or RPC URL.                                                                                                                                                                                                                                                                                                                                                                       |
| `rpc_env`           | no       | —                                                                                       | Environment variable holding an HTTPS RPC URL; takes precedence over `cluster` when set so URLs stay out of Git. Native JSON-RPC commands (`verify`, `idl`, `release finalize`, pre-staged `--buffer` checks) accept query-key URLs; child-process stages (`rehearse`, direct `ship`, automatic buffer staging) reject query parameters and require a credential-free endpoint (do not embed secrets in URL paths for child-process stages). |
| `program_id`        | no       | declared ID                                                                             | Expected Solana program ID; `pina release prepare` fails closed if `declare_id!` differs.                                                                                                                                                                                                                                                                                                                                                    |
| `upgrade_authority` | no       | —                                                                                       | Keypair path (`~/` supported) or bare base58 multisig/Squads PDA address.                                                                                                                                                                                                                                                                                                                                                                    |
| `payer`             | no       | `upgrade_authority` in `pina release ship` direct mode; required in `pina deploy --env` | Fee-payer keypair path (`~/` supported). `pina deploy --env` always requires `payer` (or `--payer`) explicitly. In `pina release ship`, direct mode falls back to `upgrade_authority`, automatic `buffer`/`squads` staging requires `payer` (or `--payer`), and pre-staged `--buffer` runs do not pay to stage a buffer.                                                                                                                     |
| `deploy_mode`       | no       | `"direct"`                                                                              | `"direct"` (EOA `solana program deploy`), `"buffer"` (`write-buffer` + unsigned Squads export), or `"squads"` (same buffer + full Squads transaction bundle export).                                                                                                                                                                                                                                                                         |
| `freeze_migrations` | no       | based on `cluster` (`false` on local/devnet/testnet, `true` otherwise)                  | Whether shipping freezes ABI versions in `migrations/publications.json`. Derived from the configured `cluster` field; set explicitly when `rpc_env` overrides the effective target.                                                                                                                                                                                                                                                          |
| `verifiable`        | no       | `false`                                                                                 | Require `pina build --verify` (or explicit `--build-record`) when preparing releases or deploying with `--build`.                                                                                                                                                                                                                                                                                                                            |
| `publish_idl`       | no       | `false`                                                                                 | Publish `idl.json` to Solana's Program Metadata Program (or export unsigned transactions in `buffer`/`squads` modes).                                                                                                                                                                                                                                                                                                                        |
| `anchor_verify`     | no       | `[]`                                                                                    | Verification backends to anchor (`"pmp"`, `"otter-verify"`).                                                                                                                                                                                                                                                                                                                                                                                 |

## `[release]` fields

Controls project-wide defaults for [`pina release`](./release.md):

| Field                      | Required | Default                | Meaning                                                                               |
| -------------------------- | -------- | ---------------------- | ------------------------------------------------------------------------------------- |
| `default_env`              | no       | —                      | Environment used when `--env` is omitted from `pina release` (release commands only). |
| `output_dir`               | no       | `target/pina/releases` | Directory where content-addressed `<env>-<git-short>-<content-sha8>/` bundles live.   |
| `require_migrations_check` | no       | `true`                 | Run `pina migrations check` during `pina release prepare`.                            |
| `require_locks`            | no       | `true`                 | Run `pina locks --deny-hotspots` during `pina release prepare`.                       |

## Generation modes

Generation defaults to `mode = "auto"`: it initializes an empty target, then updates only renderer-owned source directories on later runs. Use `mode = "create"` or `mode = "update"` to enforce the expected state. The CLI equivalents are `--mode` and `--no-scaffold`.

| Mode        | Empty or missing destination | Existing nonempty destination                         |
| ----------- | ---------------------------- | ----------------------------------------------------- |
| `auto`      | Initial generation           | Update generated source                               |
| `create`    | Initial generation           | Fail                                                  |
| `update`    | Fail                         | Update generated source                               |
| `overwrite` | Initial generation           | Remove the recorded Pina-owned files, then regenerate |

`overwrite` is an operator decision, not a configuration value: `pina.toml` cannot select it, and requesting destructive regeneration takes `--mode overwrite` on the command line. A `pina.toml` ships with the repository, so it is not trusted to authorize removing directories.

Deletion is bounded by a tracked-files record (`.pina-generated.json`) written at each client root: regeneration and `overwrite` remove only the paths a previous Pina run recorded, so files you added to a generated tree survive, and a directory Pina never generated is refused instead of removed. A destination without a tracked manifest is refused by `overwrite` with a remedy in the error; remove it by hand once, or generate without `overwrite` once to record its files. Pina still refuses filesystem roots, git working-tree roots, symbolic-link targets, and output trees containing symbolic links.

## Package resolution for renderers

The default `--npx npx` runner resolves the pinned renderer packages through the `npx`/`pnpm dlx` cache, from an isolated working directory with project-local entries removed from `PATH`: a committed `node_modules` in the project can neither shadow the pinned packages nor execute during generation. Passing a Node executable explicitly (`--npx node`, or a path to one) is the project-package mode — the documented way to resolve renderers from the project's own install on purpose, which is also what keeps generation offline.

## What generation owns versus what it scaffolds

Every client target separates two kinds of files, and knowing the split tells you what is safe to customize:

- **Renderer-owned files** are rewritten on every generation and must never be hand-edited. Update mode replaces only these.
- **Scaffolded files** are created once, only when missing, and are yours afterwards. Later runs never rewrite them, so manifests can be renamed, repackaged, or extended freely after the first generation.

| Target       | Renderer-owned (every run)                                          | Scaffolded once (only when missing)                                                                                  |
| ------------ | ------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------- |
| `rust`       | `src/generated/**` — a `mod.rs`-rooted module tree                  | `Cargo.toml`, `src/lib.rs` (the two-line shim `pub mod generated; pub use generated::*;`)                            |
| `rust-kit`   | `src/generated/**` — flat Kit modules plus `mod.rs`                 | `Cargo.toml` (crates.io `solana_kit_core`), `src/lib.rs` (`#![no_std]` + `pub mod generated; pub use generated::*;`) |
| `cpi`        | `src/generated/**`                                                  | `Cargo.toml`, `src/lib.rs` — the crate name honors the program's Cargo package name                                  |
| `typescript` | `src/generated/**`                                                  | `package.json`                                                                                                       |
| `dart`       | `lib/src/generated/<program>/**` plus the generated library barrels | `pubspec.yaml`                                                                                                       |
| `cli-rust`   | Application sources (`src/**`) and a `.pina-generated` marker       | `Cargo.toml`, `README.md`                                                                                            |
| `cli-ts`     | The complete application, including `package.json`                  | — (everything is renderer-owned)                                                                                     |
| `cli-dart`   | Application sources (`lib/src/<program>/**`, `bin/**`, guard files) | `pubspec.yaml`                                                                                                       |

Set `scaffold = false` to generate only renderer-owned files and never create package-level files — the "files, not the package" mode for embedding generated sources into a crate or package you own. Note that the Rust `src/generated` tree references `crate::<PROGRAM>_PROGRAM_ID` (the upper-snake library name), which the default `lib.rs` shim satisfies by glob re-exporting `generated::*`; an embedded tree needs an equivalent re-export at its host crate root.

An update owns only renderer-owned paths. The Rust and CPI renderers refuse to replace a `src/generated` tree whose `mod.rs` lacks Pina's autogenerated header, and `cli-rust` update refuses a crate without its `.pina-generated` marker, so trees written by hand are never overwritten.

Names are read back from scaffolded manifests on later runs: the Rust CLI derives its dependency path from the crate name in the existing `Cargo.toml`, and the Dart CLI derives its package import from the `name:` in the existing `pubspec.yaml`. Renaming a client in its manifest after first generation is therefore supported and respected.

Because a scaffolded `package.json` is never rewritten, its `@solana/kit` range stays wherever the first generation left it even as the generated sources around it move forward with the renderer toolchain. The same applies to a scaffolded Dart `pubspec.yaml` and its Solana Kit Dart ranges, and to a scaffolded rust-kit `Cargo.toml` and its `solana_kit_core` pin. Hand-editing those ranges is the supported way to move a client between Kit versions: later runs respect whatever is written.

Generation refuses to update a client only when the existing manifest provably cannot resolve the Kit version the generated sources compile against — `@solana/kit` for TypeScript, the `solana_kit_*` packages for Dart, and `solana_kit_core` for rust-kit, in either the inline or the nested `version:` declaration form. It judges a range by what it can resolve rather than by its first number, so a bounded range like `>=7 <9` or a union like `^8.3.0 || ^7.0.0` passes because npm installs the newer version, while `^7.0.0` fails. The error names the manifest and the range to raise, and `overwrite` mode is the explicit way to start the scaffold over on the current ranges.

## Example configurations

Defaults only — generates Rust and TypeScript clients into `./clients` next to the program:

```toml
# pina.toml
```

A program publishing an SDK in every language, with clients at the top of the repository rather than inside the program directory:

```toml
[project]
program = "programs/lootbox"

[clients]
output = "{{root}}/clients"
languages = ["cpi", "rust", "typescript", "dart"]

[clients.cpi]
output = "{{root}}/crates/lootbox-cpi"
```

The same layout expressed once through named anchors, useful when several fields share a prefix:

```toml
[project]
program = "programs/lootbox"

[project.paths]
clients = "{{root}}/clients"

[clients]
output = "{{ clients }}"
languages = ["rust", "typescript"]

[clients.rust]
output = "{{ clients }}/rust"
```

Source-only generation beside an existing SDK crate — no manifest is created or touched, so the handwritten SDK keeps full ownership of its `Cargo.toml` and entrypoint. The `<program>` directory level is always present, so embed the tree from the SDK's `lib.rs` with a `#[path = "lootbox_program/src/generated/mod.rs"] pub mod generated;` declaration and re-export it:

```toml
[project]
program = "programs/lootbox"

[clients]
output = "{{root}}/sdks/rust"
languages = ["rust"]
scaffold = false

[clients.rust]
output = "."
```

This renders only `sdks/rust/lootbox_program/src/generated/**`; the SDK crate's manifest must also declare the generated dependencies (Pina scaffolds them into a fresh `Cargo.toml` when `scaffold = true`, so generate once with scaffolding to copy the pin list).

A CLI-first project that also keeps the CPI crate for other programs to compose with:

```toml
[project]
program = "."

[clients]
output = "clients"
languages = ["cpi", "rust", "cli-rust"]
mode = "auto"

[clients.cli_rust]
scaffold = false
```

A migration-aware program with persisted answers and lint strictness raised for unused account borrow guards. Its policy, for example `pina migrations create --auto accounts,events --version-type u16`, is recorded in `migrations/manifest.json` rather than here:

```toml
[project]
program = "."

[migrations.answers]
rename = ["value:points"]
assume_removed = []

[lints]
deny_unused_account_borrow_guards = "deny"
```

## Command-line overrides

`pina generate` accepts `--output <DIR>` (replaces `clients.output`, resolved from the current working directory), repeatable `--client <LANGUAGE>`, `--mode <MODE>`, and `--no-scaffold`. Per-run flags override the file for that invocation only; the committed configuration remains the source of record for teammates and CI.

Pina can also discover an existing, unambiguous Cargo package without `pina.toml`: defaults apply and clients land in `<package>/clients`. Add the file when a workspace contains multiple programs or when a team wants reproducible client selections.
