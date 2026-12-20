# Pina CLI

The `pina` command scaffolds programs, audits security invariants, manages ABI migrations, extracts Codama IDLs, renders clients and CLIs, profiles compiled SBF binaries, rehearses upgrades against live traffic, and plans explicit deployments. It is designed for both interactive development and offline, scriptable agent discovery.

## Install

Install the prebuilt npm package. It selects the native binary for the current operating system, CPU, and Linux C library:

```bash
npm install --global @pina-rs/cli
pina --version
```

Or install from crates.io with Rust:

```bash
cargo install pina_cli
pina --version
```

Inside this repository, enter the development shell and use the `pina` shortcut:

```bash
devenv shell
pina --help
```

The shortcut runs `cargo run -p pina_cli -- ...` against the checked-out source.

## Command map

| Command                                | Purpose                                                                 | Primary output                                |
| -------------------------------------- | ----------------------------------------------------------------------- | --------------------------------------------- |
| [`pina init`](./init.md)               | Create a project-aware program scaffold                                 | Files plus next steps                         |
| [`pina lint`](./lint.md)               | Run the 7-rule compiler security lint catalog via `pina_lint_driver`    | Compiler diagnostics and optional fixes       |
| [`pina locks`](./locks.md)             | Report write-lock hotspots and conflicting instructions                 | Text or JSON                                  |
| [`pina map`](./map.md)                 | Chart instructions, account locks, and conflicts                        | Self-contained HTML or JSON                   |
| [`pina spec`](./spec.md)               | Generate formal Spec Cards and verifier skeletons                       | Markdown, Kani, qedoverlay, CVLR, or JSON     |
| [`pina build`](./build.md)             | Build SBF, optionally with air-gapped verifiable container builds       | SBF, IDL, and optional build-record files     |
| [`pina migrations`](./migrations.md)   | Track schema versions, transitions, and cluster publication receipts    | Manifest, transition files, text, or JSON     |
| [`pina abi`](./abi.md)                 | Print ABI JSON Schemas and computed contract byte layouts               | JSON Schema, layout table, or JSON            |
| [`pina verify`](./verify.md)           | Compare deployments, audit build graphs, and anchor verified provenance | Status, JSON, or transaction                  |
| [`pina generate`](./generate.md)       | Generate IDLs and Rust, Solana Kit, CPI, TS, Dart, and CLI clients      | Generated client directories                  |
| [`pina cpi`](./cpi.md)                 | Generate a standalone `no_std` Pina CPI crate from an IDL               | Rust crate                                    |
| [`pina import`](./import.md)           | Import a foreign program's IDL as a CPI crate with provenance           | Rust crate with provenance                    |
| [`pina test`](./test.md)               | Run native/Mollusk or SBF/Surfpool tests and record CU budgets          | Test runner output and `compute-units.json`   |
| [`pina dev`](./dev.md)                 | Start an offline Surfpool watch/redeploy loop                           | Surfpool UI and logs                          |
| [`pina idl`](./idl.md)                 | Generate, fetch, diff, and publish canonical Codama IDLs                | JSON or transaction plan                      |
| [`pina docs`](./docs.md)               | List or render bundled terminal reference docs                          | Terminal text                                 |
| [`pina skill`](./skill.md)             | List, read (raw Markdown), or install the bundled Pina agent skill      | Raw Markdown or installed skill directory     |
| [`pina snapshot`](./snapshot.md)       | Print or save a normalized JSON snapshot of the CLI surface             | JSON or `.monochange/cli-snapshots/pina.json` |
| [`pina keys`](./keys.md)               | Inspect or explicitly change program identity                           | Text or JSON                                  |
| [`pina doctor`](./doctor.md)           | Diagnose project and toolchain readiness                                | Text or JSON                                  |
| [`pina tools`](./tools.md)             | Install and inspect Pina-managed external tools                         | Text, JSON, or resolved path                  |
| [`pina explain`](./explain.md)         | Explain which account check failed in a transaction                     | Text or JSON                                  |
| [`pina completions`](./completions.md) | Generate a shell completion script                                      | Shell script                                  |
| [`pina profile`](./profile.md)         | Estimate SBF CU statically, compare baselines, or trace per line        | Text, JSON, folded stacks, HTML, or PCs       |
| [`pina rehearse`](./rehearse.md)       | Replay real traffic against an upgrade before shipping it               | Text or JSON                                  |
| [`pina deploy`](./deploy.md)           | Plan, rehearse, buffer, or execute an explicit cluster deployment       | Plan or JSON                                  |
| [`pina release`](./release.md)         | Orchestrate 4-stage content-addressed program releases                  | Release bundle, Squads bundle, or JSON        |

## Discover the interface

The help tree is intentionally self-describing, and every binary embeds the complete agent skill and reference docs:

```bash
pina --help
pina skill                     # list all 6 bundled agent skill topics
pina skill read pina           # read SKILL.md as raw Markdown offline
pina docs                      # list bundled terminal reference topics
pina <command> --help          # inspect inputs, outputs, exit codes, and --json
pina verify --help             # inspect all verification subcommands
pina migrations --help         # inspect all migration subcommands
pina release --help            # inspect the 4-stage release lifecycle
pina abi --help                # inspect ABI schema and layout subcommands
```

Long help includes the input contract, output behavior, defaults, and copyable examples.

## Streams and exit codes

| Command          | stdout                                         | stderr                                                  |
| ---------------- | ---------------------------------------------- | ------------------------------------------------------- |
| `idl`            | JSON (`generate`/`fetch`) or diff/plan summary | Progress, extraction counts, errors                     |
| `docs`           | Topic index or rendered Markdown               | Errors                                                  |
| `skill`          | Topic index, raw Markdown, or install summary  | Errors                                                  |
| `snapshot`       | Normalized CLI surface JSON                    | Errors                                                  |
| `init`           | Created path and next steps                    | Errors                                                  |
| `lint`           | Completion summary or `--explain` reference    | Cargo progress and lint diagnostics                     |
| `locks`          | Lock report or JSON                            | Errors and denied hotspots                              |
| `map`            | Written HTML path, or JSON                     | Progress and errors                                     |
| `spec`           | Rendered spec, or written path                 | Progress (with `--output`) and errors                   |
| `build`          | Published artifact summary                     | Cargo output and errors                                 |
| `migrations`     | Migration summary, status, inspect, or JSON    | Prompts, progress, and errors                           |
| `abi`            | Draft 2020-12 JSON Schema, layout table, JSON  | Errors                                                  |
| `verify`         | Verification result, JSON, or exported plan    | Mismatch diagnostics, progress, and errors              |
| `generate`       | IDL and client summary                         | Renderer output and errors                              |
| `cpi` / `import` | Generated crate summary                        | Conversion and renderer errors                          |
| `test`           | Child test-runner output                       | Build output and errors                                 |
| `dev`            | Surfpool UI and logs                           | Build output and errors                                 |
| `keys`           | Identity report or change summary              | Errors                                                  |
| `doctor`         | Diagnostic report                              | Errors                                                  |
| `tools`          | Install summary, status, or path               | PATH fallback warnings and errors                       |
| `explain`        | Explanation report                             | Errors                                                  |
| `completions`    | Completion script                              | Errors                                                  |
| `profile`        | Report when `--output` is omitted              | Errors; `trace` adds build and test output and warnings |
| `rehearse`       | Rehearsal report (text or JSON)                | Progress and errors                                     |
| `deploy`         | Plan, rehearsal, and completion                | Confirmation, progress, errors                          |
| `release`        | Release bundle, rehearsal, ship, or finalize   | Progress, confirmation, and errors                      |

Exit code conventions:

- `0`: command succeeded (and any comparison matched with no regressions or drift).
- `1`: operational error (I/O, RPC failure, invalid configuration, build/test failure).
- `2`: completed comparison detected a difference or regression — hash mismatch in `verify check` / `verify record` / `verify program` / `release finalize`, IDL divergence in `idl diff`, CU regression in `profile compare`, or behavior change in `rehearse` / `release rehearse` / `deploy --rehearse`.
- `3`: inconclusive comparison — `verify program` found no matching provenance (`unverified`), `rehearse` / `release rehearse` / `deploy --rehearse` completed with zero comparable transactions, or `deploy --rehearse` targeted a first deployment (an undeployed `release rehearse` exits `1`).
- Invalid command-line syntax is rejected by Clap with a non-zero usage error before execution begins.

For reliable automation, capture stdout only when the command documents it as machine-readable. See [Automation and Agent Usage](./automation.md) for a complete agent discovery and scripting protocol.

## Path behavior

Relative paths are resolved from the process working directory. Project-aware commands discover the nearest `pina.toml` or unambiguous Cargo package and use Cargo metadata for the library source and target directory. Output commands create their documented output directories where applicable, but `pina idl --output` expects the parent directory to exist. Identity replacement requires `pina keys new --force`; profile reports are published atomically and cannot alias the input binary.

## Environment

Project-aware commands read `pina.toml` and respect standard Cargo variables such as `CARGO_TARGET_DIR` and `CARGO`. The CLI also reads these Pina-specific environment variables:

| Variable                  | Used by                                                        | Meaning                                                                    |
| ------------------------- | -------------------------------------------------------------- | -------------------------------------------------------------------------- |
| `PINA_TEMPLATES_DIR`      | `pina docs`                                                    | Directory containing custom `<topic>.t.md` files                           |
| `PINA_SURFPOOL`           | `pina test`, `pina dev`, `pina rehearse`, `pina doctor/tools`  | Surfpool executable override (checked before managed cache and `PATH`)     |
| `PINA_SURFPOOL_CACHE_DIR` | `pina tools`, `pina test`, `pina dev`, `pina rehearse`, doctor | Managed cache root for pinned Surfpool binaries installed by `pina tools`  |
| `PINA_LINT_NO_DEPS`       | `pina_lint_driver` (`pina lint`)                               | Restrict security linting to workspace crates (skip dependency crates)     |
| `PINA_LINT_LEVELS`        | `pina_lint_driver` (`pina lint`)                               | Forwarded `[lints]` table overrides from `pina.toml`                       |
| `PINA_LINT_ONLY`          | `pina_lint_driver`                                             | Restrict a direct driver invocation to a single lint                       |
| `PINA_LINT_LIST`          | `pina_lint_driver`                                             | Print the compiled lint catalog instead of compiling                       |
| `PINA_CU_RECORD_FILE`     | `pina test --record-compute-units` / `pina_test`               | JSONL file path where `pina_test` appends simulated instruction CU samples |
| `PINA_CU_PROGRAM`         | `pina test --record-compute-units` / `pina_test`               | Program name tagged onto recorded compute-unit samples                     |

No configuration file is required for an unambiguous Cargo package. `pina init` creates a small `pina.toml` so every tool and agent discovers the same program and client choices.

Coding agents can read the bundled skill offline with `pina skill read pina` or install it via [`pina skill install`](./skill.md) / [`@pina-rs/skill`](../agent-skill.md).
