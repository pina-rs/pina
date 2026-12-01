<h1 align="center">pina</h1>

<p align="center">
	<a href="./.github/assets/README.md">
		<img
			src="./.github/assets/logo.png"
			alt="Pina: a pineapple made from interlocking ribbons"
			width="200"
		>
	</a>
</p>

<br>

<p align="center">
	<strong>Pina</strong> is a Solana program framework built on
	<a href="https://github.com/anza-xyz/pinocchio">pinocchio</a>: programs deploy with the
	<em>smallest binaries</em> of any Solana framework, spend compute like <em>hand-written</em>
	code, and evolve through the only <em>managed ABI migrations</em> in the ecosystem.
</p>

<br>

<p align="center">
	<a href="#why-pina"><strong>Why Pina?</strong></a> ·
	<a href="#how-pina-compares"><strong>Comparison</strong></a> ·
	<a href="#getting-started"><strong>Getting Started</strong></a> ·
	<a href="https://pina.rs/"><strong>Docs</strong></a> ·
	<a href="#examples"><strong>Examples</strong></a> ·
	<a href="#contributing"><strong>Contributing</strong></a>
</p>

<br>

<!-- {=crateReadmeBadgeRow:"pina"} -->

<p align="center">
	<a href="https://crates.io/crates/pina"><img alt="Crates.io" src="https://img.shields.io/badge/crates.io-pina-orange?logo=rust&style=flat-square"></a>
	<a href="https://docs.rs/pina/"><img alt="Docs.rs" src="https://img.shields.io/badge/docs.rs-pina-1f425f?logo=docs.rs&style=flat-square"></a>
	<a href="https://github.com/pina-rs/pina/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/pina-rs/pina/ci.yml?label=CI&logo=githubactions&style=flat-square"></a>
	<a href="https://codecov.io/gh/pina-rs/pina"><img alt="Coverage" src="https://img.shields.io/codecov/c/github/pina-rs/pina?label=coverage&logo=codecov&style=flat-square"></a>
	<a href="https://opensource.org/license/apache-2.0"><img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-blue?logo=apache&style=flat-square"></a>
</p>

<!-- {/crateReadmeBadgeRow} -->

## Why Pina?

> ⚠️ **Pina is currently unaudited and still hardening.** See [SECURITY.md](./SECURITY.md) for the current readiness statement, supported versions, and private vulnerability reporting instructions.

<br>

<!-- {=pinaFeatureHighlights} -->

- **Smallest binaries, lowest framework overhead**: built on `pinocchio` instead of `solana-program`, so the framework's dispatch and validation cost a few bytes and a few compute units, not thousands of CU per instruction.
- **`no_std` and allocation-free**: every on-chain crate compiles to the `bpfel-unknown-none` SBF target with no heap and no allocator.
- **Framework-managed ABI migrations**: version envelopes, generated transitions, and a publication ledger evolve account and instruction schemas without breaking deployed programs — the only Solana framework that ships this.
- **Validated zero-copy deserialization**: PinaPod validates account data before Pina returns an in-place view, with no heap allocation.
- **Discriminator-first layouts**: every account, instruction, and event type carries a typed discriminator as its first field, one byte by default.
- **Declarative validation**: chain assertions on `AccountView` references, or compile `#[pina(validate(...))]` rules into allocation-free checks.
- **Proc-macro sugar**: `#[account]`, `#[instruction]`, `#[event]`, `#[error]`, `#[discriminator]`, and `#[derive(Accounts)]` eliminate boilerplate.
- **CPI helpers**: PDA account creation, lamport transfers, and token operations as documented instruction structs.

<!-- {/pinaFeatureHighlights} -->

Macros stay minimal, the IDL is inferred from the validation code you already write (`payer.assert_signer()?` becomes a `signer` constraint in the generated IDL), and one language runs end to end: on-chain Rust, and generated Rust, TypeScript, or Dart clients. The [project goals](https://pina.rs/project-goals.html) describe the philosophy in full.

## How Pina compares

<br>

### Capabilities

<br>

| Capability                       | Pina                                                                                          | Anchor v1                        | Anchor v2 (`lang-v2`)      | Quasar                    |
| -------------------------------- | --------------------------------------------------------------------------------------------- | -------------------------------- | -------------------------- | ------------------------- |
| **Version compared**             | v<!-- {~pinaVersion:"{{ cargo.workspace.package.version }}"} -->0.25.1<!-- {/pinaVersion} --> | 1.2.2                            | 2.0.0-rc.4                 | rev `5d6adbb`             |
| IDL generated from source        | ✅                                                                                            | ✅                               | ✅                         | ✅                        |
| Declarative account validation   | ✅                                                                                            | ✅                               | ✅                         | ✅                        |
| Typed generated clients          | ✅ Rust · JS/TS · Dart · CPI crates                                                           | ✅ TS · Rust CPI                 | 🟡 Rust · TS (alpha)       | ✅ Rust · JS · Solana Kit |
| `no_std` on-chain runtime        | ✅ allocation-free                                                                            | ❌ std + heap                    | 🟡 allocator by default    | ✅ zero-allocation        |
| Validated zero-copy accounts     | ✅ validated views                                                                            | 🟡 opt-in `AccountLoader`        | ✅ Pod accounts by default | ✅ pointer-cast views     |
| One-byte discriminators          | ✅ default (`u8`–`u64`)                                                                       | ❌ 8-byte hash                   | 🟡 opt-in                  | ✅                        |
| Managed ABI migrations           | ✅ version envelopes · transitions · publication ledger                                       | ❌ off-chain migrate script only | ❌                         | ❌                        |
| Versioned events                 | ✅ every released schema decodable by clients                                                 | ❌                               | ❌                         | ❌                        |
| Security lints on program source | ✅ `pina lint`                                                                                | ❌                               | ❌                         | ❌                        |
| CU profiler                      | ✅ static `.so` analysis                                                                      | 🟡 trace flamegraphs only        | 🟡 shares the Anchor CLI   | ✅ static + flamegraph    |
| Upgrade rehearsal before deploy  | ✅ `pina deploy --rehearse`                                                                   | ❌                               | ❌                         | ❌                        |

✅ first-class · 🟡 partial · ❌ not available.

Anchor v1 is the current stable line and Anchor v2 its pre-release rewrite; both share one CLI. Quasar publishes no versioned crates, so its pinned revision is the version. The Pina version follows this repository and refreshes on every release. Update the Anchor and Quasar cells here when bumping the fixtures under [`benchmarks/framework-comparison/`](./benchmarks/framework-comparison/).

### On-chain cost

<br>

Four programs spanning tiny (`hello`), small (`counter`), medium (`vault`), and large (`treasury`) complexity written in each framework, built with `cargo build-sbf --tools-version v1.58 --arch v3 --lto` under one release profile, and executed in a Mollusk VM. Default Pina produces the smallest `.so` across all four program sizes — smaller even than hand-written Pinocchio (`0.12.0`) — while keeping full program-ID, exact account-count, duplicate-mutable aliasing, pre-funded PDA, and zeroed-close checks. Regenerate with `devenv shell -- benchmark:frameworks`; the full methodology and caveats live in [the framework comparison](https://pina.rs/framework-comparison.html).

<!-- BEGIN GENERATED: readme-framework-comparison -->

#### Hello world (tiny, 1 ix)

| Framework                | Version       | Size (bytes) | `hello` CU | vs Pinocchio size |
| ------------------------ | ------------- | -----------: | ---------: | ----------------: |
| Pina                     | 0.25.1        |        1,560 |        130 |              −51% |
| Pina (unchecked hello)   | 0.25.1        |        1,352 |        112 |              −57% |
| Pinocchio (hand-written) | 0.12.0        |        3,160 |        111 |               +0% |
| Quasar                   | rev `5d6adbb` |        1,880 |        119 |              −41% |
| Anchor v1                | 1.2.2         |       67,832 |        362 |            +2047% |
| Anchor v2 (`lang-v2`)    | 2.0.0-rc.4    |        3,136 |        158 |               −1% |

#### Counter (small, 2 ix)

| Framework                | Version       | Size (bytes) | `initialize` CU | `increment` CU | vs Pinocchio size |
| ------------------------ | ------------- | -----------: | --------------: | -------------: | ----------------: |
| Pina                     | 0.25.1        |        5,384 |           1,496 |            346 |              −17% |
| Pina (SIMD-0312)         | 0.25.1        |        5,056 |           1,505 |            346 |              −22% |
| Pinocchio (hand-written) | 0.12.0        |        6,504 |           1,489 |          1,719 |               +0% |
| Quasar                   | rev `5d6adbb` |       12,040 |           3,471 |            338 |              +85% |
| Anchor v1                | 1.2.2         |      148,880 |          12,601 |          2,814 |            +2189% |
| Anchor v2 (`lang-v2`)    | 2.0.0-rc.4    |        9,408 |           3,557 |            640 |              +45% |

#### Vault (medium, 4 ix)

| Framework                | Version       | Size (bytes) | `initialize` CU | `deposit` CU | `withdraw` CU | `close` CU | vs Pinocchio size |
| ------------------------ | ------------- | -----------: | --------------: | -----------: | ------------: | ---------: | ----------------: |
| Pina                     | 0.25.1        |        9,360 |           1,411 |        1,482 |           304 |        329 |               −1% |
| Pina (SIMD-0312)         | 0.25.1        |        9,472 |           1,419 |        1,475 |           304 |        329 |               +1% |
| Pinocchio (hand-written) | 0.12.0        |        9,408 |           1,393 |        2,837 |         1,656 |      1,675 |               +0% |
| Quasar                   | rev `5d6adbb` |       15,368 |           2,101 |        1,443 |           285 |        254 |              +63% |
| Anchor v1                | 1.2.2         |      166,184 |           6,682 |        4,569 |         2,989 |      2,796 |            +1666% |
| Anchor v2 (`lang-v2`)    | 2.0.0-rc.4    |       39,296 |           2,176 |        2,342 |           588 |        577 |             +318% |

#### Treasury (large, 10 ix, 3 PDA types)

| Framework                | Version       | Size (bytes) | `init_treasury` CU | `set_guardian` CU | `set_paused` CU | `deposit` CU | `add_member` CU | `update_member` CU | `remove_member` CU | `create_proposal` CU | `approve_proposal` CU | `execute_proposal` CU | vs Pinocchio size |
| ------------------------ | ------------- | -----------: | -----------------: | ----------------: | --------------: | -----------: | --------------: | -----------------: | -----------------: | -------------------: | --------------------: | --------------------: | ----------------: |
| Pina                     | 0.25.1        |       23,400 |              1,423 |               275 |              89 |        1,282 |           1,752 |                538 |                620 |                1,864 |                   614 |                   739 |               −3% |
| Pina (SIMD-0312)         | 0.25.1        |       23,288 |              1,431 |               275 |              89 |        1,275 |           1,761 |                538 |                620 |                1,873 |                   614 |                   739 |               −3% |
| Pinocchio (hand-written) | 0.12.0        |       24,096 |              1,437 |             1,677 |              87 |        1,259 |           3,090 |              3,349 |              3,353 |                3,150 |                 3,378 |                 3,440 |               +0% |
| Quasar                   | rev `5d6adbb` |       35,024 |              1,838 |               263 |              65 |        1,217 |           2,820 |                537 |                584 |                2,575 |                   621 |                   683 |              +45% |
| Anchor v1                | 1.2.2         |      241,040 |              5,517 |             3,169 |           1,567 |        3,177 |          11,549 |              5,095 |              5,808 |               10,590 |                 5,586 |                 7,414 |             +900% |
| Anchor v2 (`lang-v2`)    | 2.0.0-rc.4    |       69,232 |              1,937 |               612 |             147 |        1,912 |           3,200 |              1,188 |              1,224 |                3,002 |                 1,306 |                 1,374 |             +187% |

<!-- END GENERATED: readme-framework-comparison -->

The unchecked hello is a benchmark opt-in that omits program-ID, signer, and exact payload-length checks. The SIMD-0312 rows enable `create-account-allow-prefund`, requiring that runtime feature on the target cluster. Default builds retain every check and the legacy pre-funded creation fallback. See the [comparison methodology](./docs/src/framework-comparison.md) for validation and account-layout differences.

## Getting started

<br>

<!-- {=pinaInstallation} -->

```sh
cargo add pina
```

To enable SPL token support:

```sh
cargo add pina --features token
```

<!-- {/pinaInstallation} -->

Install the prebuilt CLI from npm on macOS, Linux, Windows, or FreeBSD:

```sh
npm install --global @pina-rs/cli
pina --help
```

The Rust-native installation remains available with `cargo install pina_cli`. Agent tooling can install the bundled project skill separately:

```sh
npm install --global @pina-rs/skill
pina-skill --install
```

Scaffold a program and run it through its first build:

```sh
pina init my_program
cd my_program
pina build
cargo test
```

- [Getting started](https://pina.rs/getting-started.html) — toolchain setup and project layout.
- [Your first program](https://pina.rs/tutorials/first-program.html) — accounts, instructions, and dispatch, end to end.
- [Migrating from Anchor](https://pina.rs/tutorials/migrating-from-anchor.html) — a side-by-side mapping of Anchor concepts.
- [Crate features](https://pina.rs/crates-and-features.html) — `compact`, `validation`, `token`, `account-resize`, and the logging toggles.

## Documentation

<br>

The [book](https://pina.rs/introduction.html) is the documentation home; API docs are on [docs.rs](https://docs.rs/pina/). Frequently used pages:

- [Framework comparison](https://pina.rs/framework-comparison.html) — how the tables above are measured.
- [How ABI migrations flow](https://pina.rs/migrations/flow.html) — version envelopes, transitions, and the publication ledger.
- [Core concepts](https://pina.rs/core-concepts.html) — accounts, instructions, discriminators, and validation chains.
- [Security model](https://pina.rs/security-model.html) and the [security guide](./security/readme.md) — vulnerable and secure patterns for all 11 common Solana attack categories.
- [Pina CLI reference](https://pina.rs/cli/index.html) — every command, including `pina lint`, `pina profile`, `pina dev`, and `pina deploy --rehearse`.
- [Codama workflow](https://pina.rs/codama-workflow.html) — IDL extraction and client generation for Rust, JS/TS, and Dart.
- [sbpf-linker evaluation](./docs/sbpf-linker-evaluation.md) — the experimental upstream toolchain that builds smaller binaries without `cargo build-sbf`, with the measured trade-offs.

## Examples

<br>

| Example                                                         | Description                                                                            |
| --------------------------------------------------------------- | -------------------------------------------------------------------------------------- |
| [`counter_program`](examples/counter_program)                   | PDA state management with initialize and increment                                     |
| [`escrow_program`](examples/escrow_program)                     | Full token escrow with SPL token operations                                            |
| [`multisig_program`](examples/multisig_program)                 | Production-shaped multisig: bitmask votes, timelocked vault execution, spending limits |
| [`account_realloc_program`](examples/account_realloc_program)   | Dynamic compact account lifecycle with typed, rent-adjusted patches                    |
| [`compact_accounts_program`](examples/compact_accounts_program) | Atomic compact patches, rent adjustment, and generated clients                         |
| [`transfer_sol_program`](examples/transfer_sol_program)         | CPI and direct lamport transfers                                                       |
| [`events_program`](examples/events_program)                     | Deterministic event serialization                                                      |
| [`upstream_bpf_program`](examples/upstream_bpf_program)         | Upstream-toolchain showcase: the same program built with the pinned `sbpf-linker`      |
| [`hello_solana_program`](examples/hello_solana_program)         | Minimal program — entrypoint, accounts, logging                                        |

Twenty-eight examples live in [`examples/`](./examples); the annotated list is in [the docs](https://pina.rs/examples.html). The Anchor parity ports (`declare-id`, `declare-program`, duplicate-mutable-account checks, sysvar checks, custom errors, …) keep behaviour comparable while you migrate.

## Workspace packages

<br>

<!-- {=pinaWorkspacePackages} -->

| Package                 | Path                          | Description                                                                   |
| ----------------------- | ----------------------------- | ----------------------------------------------------------------------------- |
| `pina`                  | `crates/pina`                 | Core framework: traits, account loaders, CPI helpers, and Pod types.          |
| `pina_macros`           | `crates/pina_macros`          | Proc macros: `#[account]`, `#[instruction]`, `#[event]`, and others.          |
| `pina_cli`              | `crates/pina_cli`             | CLI for building, testing, inspecting, and generating Pina program artifacts. |
| `pina_codama_renderer`  | `crates/pina_codama_renderer` | Repository-local Codama Rust renderer for Pina-style clients.                 |
| `pina_cpi_renderer`     | `crates/pina_cpi_renderer`    | Standalone Codama renderer generating Pina CPI client crates.                 |
| `pina_lints`            | `crates/pina_lints`           | Pina security lints and the driver behind `pina lint`.                        |
| `pina_test`             | `crates/pina_test`            | Surfpool-backed program test harness.                                         |
| `pina_profile`          | `crates/pina_profile`         | Static and trace-driven CU profiler for SBF programs.                         |
| `pina_sdk_ids`          | `crates/pina_sdk_ids`         | Typed constants for well-known Solana program/sysvar IDs.                     |
| `@pina-rs/codama-nodes` | `packages/nodes-from-pina`    | Pina IDL conversion and normalization for Codama root nodes.                  |
| `@pina-rs/cli`          | `packages/pina__cli`          | npm launcher for the prebuilt platform-specific CLI packages.                 |
| `@pina-rs/skill`        | `packages/pina__skill`        | Agent guidance and a non-destructive local skill installer.                   |

<!-- {/pinaWorkspacePackages} -->

## Security

<br>

Pina validates account identity, signer status, writability, ownership, and data shape before any cast, mutation, or CPI, and its [security lints](./crates/pina_lints/readme.md) catch common Solana mistakes at compile time:

```sh
pina lint
```

See [SECURITY.md](./SECURITY.md) for the readiness statement and private vulnerability reporting, the [security model](https://pina.rs/security-model.html) for the guarantees Pina does and does not make, and the [security guide](./security/readme.md) for worked vulnerable/secure pairs across all 11 common Solana attack categories.

## Contributing

<br>

Contributions are welcome! Please open an issue or pull request on [GitHub](https://github.com/pina-rs/pina). Read the [development workflow](https://pina.rs/development-workflow.html) first — this repository reproduces every CI job locally before pushing.

## License

<br>

Licensed under the [Apache License, Version 2.0](https://www.apache.org/licenses/LICENSE-2.0).
