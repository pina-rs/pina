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

<p align="center">
	<strong>Solana programs without the framework tax.</strong><br>
	Built on <a href="https://github.com/anza-xyz/pinocchio">pinocchio</a>: the <em>smallest binaries</em> of any Solana framework, <em>hand-written</em> compute costs, validated zero-copy accounts, and the only <em>managed ABI migrations</em> in the ecosystem.
</p>

<p align="center">
	<a href="#why-pina"><strong>Why Pina?</strong></a> ·
	<a href="#at-a-glance"><strong>At a Glance</strong></a> ·
	<a href="#how-pina-compares"><strong>Comparison</strong></a> ·
	<a href="#getting-started"><strong>Getting Started</strong></a> ·
	<a href="https://pina.rs/"><strong>Docs</strong></a> ·
	<a href="#examples"><strong>Examples</strong></a>
</p>

<!-- {=crateReadmeBadgeRow:"pina"} -->

<p align="center">
	<a href="https://crates.io/crates/pina"><img alt="Crates.io" src="https://img.shields.io/badge/crates.io-pina-orange?logo=rust&style=flat-square"></a>
	<a href="https://docs.rs/pina/"><img alt="Docs.rs" src="https://img.shields.io/badge/docs.rs-pina-1f425f?logo=docs.rs&style=flat-square"></a>
	<a href="https://github.com/pina-rs/pina/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/pina-rs/pina/ci.yml?label=CI&logo=githubactions&style=flat-square"></a>
	<a href="https://codecov.io/gh/pina-rs/pina"><img alt="Coverage" src="https://img.shields.io/codecov/c/github/pina-rs/pina?label=coverage&logo=codecov&style=flat-square"></a>
	<a href="https://opensource.org/license/apache-2.0"><img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-blue?logo=apache&style=flat-square"></a>
</p>

<!-- {/crateReadmeBadgeRow} -->

> [!WARNING]
> **Pina is currently unaudited and still hardening.** See [SECURITY.md](./SECURITY.md) for the current readiness statement, supported versions, and private vulnerability reporting instructions.

## Why Pina?

<!-- {=pinaFeatureHighlights} -->

- **Smallest binaries, hand-written compute**: built directly on `pinocchio` with dispatch-first SIMD-0449 entrypoints (`dispatch_entrypoint!`), producing smaller `.so` binaries than hand-written Pinocchio while retaining full safety checks.
- **`no_std` and allocation-free**: every on-chain crate compiles for Solana SBF targets with zero heap allocations and no allocator (with opt-in `alloc` only when explicitly requested).
- **Type-enforced capability handles & safe defaults**: `!Copy` capability handles (`ReadonlyAccount`, `WritableAccount`, `SignerAccount`, `WritableSignerAccount`, `ReadonlyAccounts`, `WritableAccounts`) enforce privilege invariants at compile time with zero CU cost, paired with default-zeroing `close_with_recipient`/`close_account_typed`, typestate `TokenProgramHandle` + `UncheckedToken*Ref` Token-2022 extension policies, and top-level-by-default `InstructionsView`.
- **Framework-managed ABI migrations**: version envelopes, synthesized transitions, cost previews, and a publication ledger evolve account, instruction, and event schemas without breaking deployed programs or clients.
- **Validated zero-copy accounts**: PinaPod validates every discriminator, boolean, UTF-8 string, prefix, and nested field before Pina exposes a borrow-guarded in-place view — for both fixed and variable-length compact schemas.
- **One-byte discriminators & declarative validation**: explicit `u8`–`u64` discriminators, composable validation chains, and opt-in allocation-free `#[pina(validate(...))]` rules.
- **Full-lifecycle CLI & 7 compiler security lints**: scaffold (`clippy.toml` + `overflow-checks = true`), lint (`pina lint` — 6 MIR + 1 HIR lints), detect write-lock hotspots (`pina locks` / `pina map`), generate formal specs (`pina spec`), profile per-line CU (`pina profile trace`), rehearse upgrades against live traffic (`pina rehearse`), verify deployments (`pina verify`), and ship 4-stage releases (`pina release`) from one binary.
- **Multi-language clients & post-quantum crypto**: generate Rust, Solana Kit (`rust-kit`), TypeScript, Dart, CPI crates, and full CLIs from source; opt into in-program Ed25519 (`pina::ed25519`), native SHA-512 (`pina::sha512`), and post-quantum verifiers (`pina::quantum`).

<!-- {/pinaFeatureHighlights} -->

Macros stay minimal and predictable. The Codama IDL is inferred directly from the capability handles and validation code you already write (`SignerAccount<'a>` becomes a `signer` constraint, `WritableAccount<'a>` becomes `writable`, and `assert_signer()` or `#[pina(validate(...))]` work the same way), and one source of truth drives on-chain Rust plus generated Rust, Solana Kit, TypeScript, Dart, CPI, and CLI clients. Read the [project goals](https://pina.rs/project-goals.html) for the full design philosophy.

## At a glance

A complete `no_std` PDA counter with dispatch-first routing, `!Copy` capability handles, validated zero-copy storage, and checked arithmetic — compiling to ~5.4 KB on SBF and spending 346 CU per increment:

```rust
#![no_std]
use pina::*;

declare_id!("GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS");
const SEED_COUNTER: &[u8] = b"counter";

#[discriminator(entrypoint)]
pub enum CounterInstruction {
	Initialize = 0,
	Increment = 1,
}

#[discriminator]
pub enum CounterAccountType {
	CounterState = 1,
}

#[account(discriminator = CounterAccountType)]
#[pda(seeds = [SEED_COUNTER, authority: Address], bump = bump)]
pub struct CounterState {
	pub bump: u8,
	pub count: u64,
}

#[instruction(discriminator = CounterInstruction::Increment)]
pub struct IncrementInstruction {}

#[derive(Accounts, Debug)]
pub struct IncrementAccounts<'a> {
	pub authority: SignerAccount<'a>,
	pub counter: WritableAccount<'a>,
}

impl<'a> ProcessAccountInfos<'a> for IncrementAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = IncrementInstruction::try_from_bytes(data)?;

		let mut counter = CounterState::load_pda_mut(
			self.counter.into_unchecked_account_view_mut(),
			self.authority.address(),
			&ID,
		)?;
		let next = counter
			.count
			.get()
			.checked_add(1)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		counter.count.set(next);
		Ok(())
	}
}

#[cfg(feature = "bpf-entrypoint")]
pub mod entrypoint {
	use super::*;
	dispatch_entrypoint!(CounterInstruction);
}
```

## How Pina compares

### Capabilities

| Capability                          | Pina                                                                                          | Anchor v1                        | Anchor v2 (`lang-v2`)      | Quasar                    |
| ----------------------------------- | --------------------------------------------------------------------------------------------- | -------------------------------- | -------------------------- | ------------------------- |
| **Version compared**                | v<!-- {~pinaVersion:"{{ cargo.workspace.package.version }}"} -->0.27.0<!-- {/pinaVersion} --> | 1.2.2                            | 2.0.0-rc.4                 | rev `5d6adbb`             |
| IDL generated from source           | ✅                                                                                            | ✅                               | ✅                         | ✅                        |
| Declarative account validation      | ✅ `!Copy` capability handles · `#[pina(validate(...))]`                                      | ✅                               | ✅                         | ✅                        |
| Token-2022 extension policies       | ✅ typestate guards · `TokenProgramHandle`                                                    | ❌                               | ❌                         | ❌                        |
| Typed generated clients             | ✅ Rust · Solana Kit · JS/TS · Dart · CPI · CLI                                               | ✅ TS · Rust CPI                 | 🟡 Rust · TS (alpha)       | ✅ Rust · JS · Solana Kit |
| `no_std` on-chain runtime           | ✅ allocation-free                                                                            | ❌ std + heap                    | 🟡 allocator by default    | ✅ zero-allocation        |
| Validated zero-copy accounts        | ✅ validated views                                                                            | 🟡 opt-in `AccountLoader`        | ✅ Pod accounts by default | ✅ pointer-cast views     |
| One-byte discriminators             | ✅ default (`u8`–`u64`)                                                                       | ❌ 8-byte hash                   | 🟡 opt-in                  | ✅                        |
| Managed ABI migrations              | ✅ version envelopes · transitions · publication ledger                                       | ❌ off-chain migrate script only | ❌                         | ❌                        |
| Versioned events                    | ✅ every released schema decodable by clients                                                 | ❌                               | ❌                         | ❌                        |
| Security lints on program source    | ✅ `pina lint` (7 compiler lints + `clippy.toml` defaults)                                    | ❌                               | ❌                         | ❌                        |
| CU profiler                         | ✅ static `.so` + Mollusk trace flamegraphs                                                   | 🟡 trace flamegraphs only        | 🟡 shares the Anchor CLI   | ✅ static + flamegraph    |
| Staged releases & upgrade rehearsal | ✅ `pina release` · `[environments.*]` · `pina rehearse`                                      | ❌                               | ❌                         | ❌                        |
| Built-in agent skill & `--json`     | ✅ `pina skill` · `@pina-rs/skill` · `--json`                                                 | ❌                               | ❌                         | ❌                        |

✅ first-class · 🟡 partial · ❌ not available.

Anchor v1 is the current stable line and Anchor v2 its pre-release rewrite; both share one CLI. Quasar publishes no versioned crates, so its pinned revision is the version. The Pina version follows this repository and refreshes on every release. Update the Anchor and Quasar cells here when bumping the fixtures under [`benchmarks/framework-comparison/`](./benchmarks/framework-comparison/).

### On-chain cost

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

The unchecked hello is a benchmark opt-in that omits program-ID, signer, and exact payload-length checks. The SIMD-0312 rows enable `create-account-allow-prefund`, requiring that runtime feature on the target cluster. Default builds retain every check and the pre-SIMD-0312 pre-funded creation fallback. See the [comparison methodology](./docs/src/framework-comparison.md) for validation and account-layout differences.

## Getting started

<!-- {=pinaInstallation} -->

```sh
cargo add pina
```

To enable SPL Token / Token-2022 support:

```sh
cargo add pina --features token
```

<!-- {/pinaInstallation} -->

Install the prebuilt CLI from npm on macOS, Linux, Windows, or FreeBSD (or from source with `cargo install pina_cli`):

```sh
npm install --global @pina-rs/cli
pina --help
```

Scaffold a program, build it for SBF, and run its host and Surfpool suites:

```sh
pina init my_program
cd my_program
pina build
pina test
```

### Coding agents and built-in skill docs

Every `pina` binary bundles the complete Pina agent skill offline — so an agent with CLI access has everything it needs even without installing a separate skill package:

```sh
pina skill                               # list all 6 bundled topics
pina skill read pina                     # print the skill entrypoint & routing guide
pina skill read cli-and-codegen          # print a specific reference topic
pina skill install --dir ./.claude/skills/pina  # install into an agent runtime
```

To install the skill directly into Claude Code, Codex, Cursor, Windsurf, or another agent harness, use `@pina-rs/skill`:

```sh
npm install --global @pina-rs/skill
pina-skill --install
```

## Documentation

The [Pina Book](https://pina.rs/introduction.html) is the documentation home; Rust API docs live on [docs.rs](https://docs.rs/pina/).

- [Getting started](https://pina.rs/getting-started.html) — toolchain setup, project layout, and first build.
- [Your first program](https://pina.rs/tutorials/first-program.html) — accounts, instructions, and dispatch, end to end.
- [Core concepts](https://pina.rs/core-concepts.html) — accounts, instructions, discriminators, PDAs, and validation chains.
- [How ABI migrations flow](https://pina.rs/migrations/flow.html) — version envelopes, transitions, and the publication ledger.
- [Pina CLI reference](https://pina.rs/cli/index.html) — all 27 commands (`lint`, `profile`, `rehearse`, `release`, `explain`, `spec`, `verify`, `skill`, and more).
- [Codama workflow](https://pina.rs/codama-workflow.html) — IDL extraction and client generation for Rust, Solana Kit, JS/TS, Dart, CPI crates, and CLIs.
- [Security model](https://pina.rs/security-model.html), [security lints](https://pina.rs/security-lints.html), and the [security guide](./security/readme.md) — vulnerable and secure patterns for all 14 Solana attack categories.
- [Provable programs](https://pina.rs/provable-programs.html) — Spec Cards, Kani harnesses, Miri, and sBPF v3 bytecode proofs.
- [Migrating from Anchor](https://pina.rs/tutorials/migrating-from-anchor.html) — side-by-side mapping of Anchor concepts to Pina.
- [sbpf-linker evaluation](./docs/sbpf-linker-evaluation.md) — experimental upstream Rust + `sbpf-linker` build path and measured trade-offs.

## Examples

| Example                                                         | Description                                                                            |
| --------------------------------------------------------------- | -------------------------------------------------------------------------------------- |
| [`counter_program`](examples/counter_program)                   | PDA state management with initialize, increment, and `dispatch_entrypoint!`            |
| [`escrow_program`](examples/escrow_program)                     | Full token escrow (Make, Take, Cancel) with SPL Token / Token-2022 CPIs                |
| [`migrations_program`](examples/migrations_program)             | Managed ABI migrations with version envelopes, transitions, and publication ledger     |
| [`multisig_program`](examples/multisig_program)                 | Production-shaped multisig: bitmask votes, timelocked vault execution, spending limits |
| [`compact_accounts_program`](examples/compact_accounts_program) | Variable-length compact accounts with atomic patches, rent adjustment, and clients     |
| [`account_realloc_program`](examples/account_realloc_program)   | Dynamic compact account lifecycle with typed, rent-adjusted resize                     |
| [`transfer_sol_program`](examples/transfer_sol_program)         | System CPI and direct lamport transfers with bytecode proof coverage                   |
| [`events_program`](examples/events_program)                     | Validated `Program data:` event emission and deterministic layouts                     |
| [`upstream_bpf_program`](examples/upstream_bpf_program)         | Experimental upstream Rust + `sbpf-linker` showcase                                    |
| [`hello_solana_program`](examples/hello_solana_program)         | Minimal program — entrypoint, accounts, signer check, and logging                      |

Thirty-one examples live in [`examples/`](./examples); the complete annotated index is in [the docs](https://pina.rs/examples.html).

## Workspace packages

<!-- {=pinaWorkspacePackages} -->

| Package                        | Path                           | Description                                                                              |
| ------------------------------ | ------------------------------ | ---------------------------------------------------------------------------------------- |
| `pina`                         | `crates/pina`                  | Core `no_std` framework: traits, account loaders, CPI builders, Pod types, crypto.       |
| `pina_macros`                  | `crates/pina_macros`           | Proc macros: `#[account]`, `#[instruction]`, `#[event]`, `#[pda]`, `#[error]`, etc.      |
| `pina_abi`                     | `crates/pina_abi`              | Versioned ABI manifest, publication ledger, transition planner, and JSON Schemas.        |
| `pina_cli`                     | `crates/pina_cli`              | CLI for scaffolding, linting, building, testing, profiling, rehearsing, and deploying.   |
| `pina_codama_renderer`         | `crates/pina_codama_renderer`  | Codama Rust client renderer matching Pina's discriminator-first PinaPod layouts.         |
| `pina_cpi_renderer`            | `crates/pina_cpi_renderer`     | Standalone Codama renderer generating `no_std` Pina CPI client crates.                   |
| `pina_cli_renderer`            | `crates/pina_cli_renderer`     | Codama renderer generating clap-based Rust CLI applications from program IDLs.           |
| `pina_lints`                   | `crates/pina_lints`            | 7 MIR/HIR Solana security lints and the rustc driver behind `pina lint`.                 |
| `pina_test`                    | `crates/pina_test`             | Surfpool-backed program test harness with Transaction v1 and historical fixture helpers. |
| `pina_profile`                 | `crates/pina_profile`          | Static `.so` CU estimator, baseline differ, and DWARF/Mollusk trace-driven CU profiler.  |
| `pina_sdk_ids`                 | `crates/pina_sdk_ids`          | `no_std` typed constants for well-known Solana program and sysvar IDs.                   |
| `pina_fuzz`                    | `crates/pina_fuzz`             | Standalone `cargo-fuzz` harness over account, instruction, and migration decoders.       |
| `@pina-rs/cli`                 | `packages/pina__cli`           | npm launcher for the prebuilt platform-specific `pina` CLI binaries.                     |
| `@pina-rs/skill`               | `packages/pina__skill`         | Agent guidance package and non-destructive local skill installer.                        |
| `@pina-rs/codama-nodes`        | `packages/nodes-from-pina`     | Pina IDL normalization into Codama `RootNode`s.                                          |
| `@pina-rs/codama-renderer-cli` | `packages/codama-renderer-cli` | Codama visitors generating TypeScript (commander) and Dart (`args`) CLI applications.    |
| `@pina-rs/codama-renderer-cpi` | `packages/codama-renderer-cpi` | Codama visitor generating standalone `no_std` Pina CPI crates in JS/TS pipelines.        |

<!-- {/pinaWorkspacePackages} -->

## Security

Pina encodes account privileges, Token-2022 extension policies, top-level introspection, and closability in the type system, validates account ownership and data shape before any cast, mutation, or CPI, and runs 7 [compiler security lints](./crates/pina_lints/readme.md) (paired with scaffolded `clippy.toml` and `overflow-checks = true` defaults) to catch subtle Solana bugs at compile time:

```sh
pina lint
```

See [SECURITY.md](./SECURITY.md) for the readiness statement and private vulnerability reporting, the [security model](https://pina.rs/security-model.html) for the guarantees Pina does and does not make, and the [security guide](./security/readme.md) for worked vulnerable/secure pairs across all 14 Solana attack categories.

## Contributing

Contributions are welcome! Open an issue or pull request on [GitHub](https://github.com/pina-rs/pina). Read the [development workflow](https://pina.rs/development-workflow.html) first — this repository reproduces every CI job locally before pushing.

## License

Licensed under the [Apache License, Version 2.0](https://www.apache.org/licenses/LICENSE-2.0).
