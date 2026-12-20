# `pina_cli`

<p align="center">
	<img
		src="https://raw.githubusercontent.com/pina-rs/pina/main/.github/assets/logo.png"
		alt="Pina: a pineapple made from interlocking ribbons"
		width="140"
	>
</p>

<!-- {=cratePinaCliOverview} -->

`pina_cli` is the developer CLI (`pina`) and embeddable library for Pina Solana programs. It discovers projects from `pina.toml` or Cargo metadata and drives security-hardened scaffolding (`clippy.toml`, `[lints.clippy]`, `overflow-checks = true`), compiler security linting, write-lock analysis, interactive lock maps, formal Spec Card generation, SBPF v3 and air-gapped verifiable builds, ABI migration and layout inspection workflows (`pina migrations`, `pina abi`), Codama IDL extraction and native Rust on-chain publication, multi-language client and CLI generation, static and trace-driven CU profiling, live-traffic upgrade rehearsal, environment-aware deployment and 4-stage release orchestration (`pina deploy`, `pina release`), and bundled offline agent skills and terminal docs.

<!-- {/cratePinaCliOverview} -->

The binary name is `pina`. The complete command reference is published in the [Pina CLI book](https://pina.rs/cli/index.html), and every command supports `--help` plus offline agent documentation via `pina skill` and `pina docs`.

<!-- {=crateReadmeBadgeRow:"pina_cli"} -->

<p align="center">
	<a href="https://crates.io/crates/pina_cli"><img alt="Crates.io" src="https://img.shields.io/badge/crates.io-pina__cli-orange?logo=rust&style=flat-square"></a>
	<a href="https://docs.rs/pina_cli/"><img alt="Docs.rs" src="https://img.shields.io/badge/docs.rs-pina__cli-1f425f?logo=docs.rs&style=flat-square"></a>
	<a href="https://github.com/pina-rs/pina/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/pina-rs/pina/ci.yml?label=CI&logo=githubactions&style=flat-square"></a>
	<a href="https://codecov.io/gh/pina-rs/pina"><img alt="Coverage" src="https://img.shields.io/codecov/c/github/pina-rs/pina?label=coverage&logo=codecov&style=flat-square"></a>
	<a href="https://opensource.org/license/apache-2.0"><img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-blue?logo=apache&style=flat-square"></a>
</p>

<!-- {/crateReadmeBadgeRow} -->

## Installation

```bash
npm install --global @pina-rs/cli
pina --help
```

Or install through Cargo:

```bash
cargo install pina_cli
```

Or run from source in this repository:

```bash
cargo run -p pina_cli -- --help
```

## Command overview

<!-- {=pinaCliCommands} -->

- `pina init <name>`: scaffold a `no_std` Pina program with tests, `pina.toml`, toolchain pin, `clippy.toml`, `[lints.clippy]` security defaults, and `overflow-checks = true`
- `pina lint [--fix|--explain <LINT>]`: run Pina's 7 compiler security lints (6 MIR + 1 HIR) on program source
- `pina locks [--json|--deny-hotspots]`: detect write-lock hotspots and instruction conflicts
- `pina map [--output <FILE>|--json]`: render an interactive HTML (or JSON) lock and conflict map
- `pina spec [--format markdown|kani|qedoverlay|cvlr|json]`: generate Spec Cards and formal verifier skeletons
- `pina build [--verify]`: build an SBPF v3 `.so` (or air-gapped verifiable build) and refresh the Codama IDL
- `pina migrations [sync|create|check|status|inspect|reconcile]`: manage ABI version envelopes, transitions, and ledgers
- `pina abi [schema --document manifest|publications | layout [--json]]`: print JSON Schemas for Pina ABI documents or inspect computed byte layouts, field offsets, sizes, and hashes
- `pina generate [--client ...]`: generate CPI, Rust, Solana Kit (`rust-kit`), TypeScript, Dart, and CLI clients
- `pina cpi --idl <FILE> --output <DIR>`: generate a standalone `no_std` Pina CPI crate from a Codama or Anchor IDL
- `pina import <name> --program-id <PUBKEY>`: import a foreign program's IDL as a provenance-stamped CPI crate
- `pina idl [generate | fetch|diff|publish --cluster <CLUSTER>|--env <NAME>]`: extract local Codama IDLs or fetch/diff/publish canonical on-chain IDLs natively in Rust
- `pina docs [topic]`: list or render bundled terminal reference documentation
- `pina skill [read|install]`: read raw Markdown agent-skill topics or install the bundled skill locally
- `pina snapshot [--view full|light|index] [--save]`: capture a normalized JSON snapshot of the CLI surface
- `pina keys [show|sync|new]`: inspect, synchronize, or generate program keypair identity
- `pina doctor [--json]`: diagnose project configuration and toolchain prerequisites
- `pina tools [install|status|path]`: install and inspect Pina-managed external binaries (such as Surfpool)
- `pina explain <SIGNATURE> | --transaction-file <PATH>`: diagnose which account check failed in a transaction
- `pina completions <shell>`: generate shell completion scripts for bash, zsh, fish, PowerShell, or Elvish
- `pina test [--unit|--compatibility|--record-compute-units]`: run native/Mollusk or SBF/Surfpool tests and record CU budgets
- `pina dev [--yes] [--network ...]`: run a persistent offline-by-default Surfpool watch/redeploy loop
- `pina profile [path.so | compare <BASELINE> | trace]`: statically estimate CU, diff baselines, or trace per-line CU
- `pina rehearse --network <CLUSTER>|--env <NAME>`: replay live cluster traffic against a candidate upgrade on a local Surfpool fork
- `pina verify [check|record|submit|status [--env <NAME>] | program|audit-build|toolchains|schema]`: verify deployed bytecode, audit build surfaces, and emit SLSA VSAs
- `pina deploy --cluster <CLUSTER>|--env <NAME>`: plan, rehearse (`--rehearse`), build verifiably (`--build --verify`), stage (`--buffer-only`), or execute an explicit deployment
- `pina release [prepare|rehearse|ship|finalize] [--env <NAME>]`: orchestrate 4-stage content-addressed releases with `[environments]` profiles

<!-- {/pinaCliCommands} -->

## Common workflows

### Scaffold, lint, build, and test

```bash
pina init counter_program
cd counter_program
pina lint
pina build
pina test --unit
pina test --record-compute-units
```

`pina lint` resolves the matching `pina_lint_driver` binary (bundled, cached, or downloaded — or built locally with `--build-driver`) and runs all 7 compiler security lints via `RUSTC_WORKSPACE_WRAPPER`, honoring `[lints]` in `pina.toml`.

`pina build` builds the SBF artifact (`target/deploy/<program>.so`) and Codama IDL (`target/idl/<program>.json`). Pass `--verify` for an air-gapped verifiable container build with an in-toto attestation record.

`pina test --record-compute-units` runs the Surfpool suite and writes `compute-units.json` beside `Cargo.toml` so `pina generate` embeds evidence-based compute-unit budgets into every generated client and CLI.

### Lock contention, topology maps, and formal specs

```bash
pina locks --deny-hotspots
open "$(pina map)"
pina spec --format markdown
pina spec --format kani
```

`pina locks` detects serialized write-lock hotspots and prints the instruction conflict matrix; `pina map` renders an interactive, self-contained HTML explorer; `pina spec` emits Spec Cards plus Kani, `qedsvm`, and CVLR verification scaffolds (`--format markdown|kani|qedoverlay|cvlr|json`).

### Schema migrations and ABI contracts

```bash
pina migrations sync
pina migrations status
pina abi layout
pina abi schema --document manifest
```

`pina migrations` manages `migrations/manifest.json` and `migrations/publications.json` for versioned on-chain accounts, instructions, and events; `pina abi layout` prints exact computed byte offsets, sizes, and SHA-256 hashes for every tracked contract; `pina abi schema` emits Draft 2020-12 JSON Schemas directly from `pina_abi`.

### Generate clients, CPI crates, and CLIs

```bash
pina generate --client rust --client typescript
pina generate --client rust --client cli-rust
pina cpi --idl ./idl.json --output ./clients/program-cpi
pina import switchboard --program-id SBondMDrcV3K4kxZR1HNVT7osZxAHVHgYXL5Ze1oMUv --idl ./idl.json
```

`pina generate` supports `rust`, `rust-kit`, `typescript`, `dart`, `cpi`, `cli-rust`, `cli-ts`, and `cli-dart` with `auto`/`create`/`update`/`overwrite` lifecycle modes. `rust`, `cpi`, and `cli-rust` require no Node.js runtime.

### Profile, explain, rehearse, verify, deploy, and release

```bash
pina profile target/deploy/my_program.so --json
pina profile trace --filter increment --instruction increment
pina explain <SIGNATURE> --network devnet --json
pina rehearse --env devnet
pina verify check --env devnet
pina deploy --env devnet --build --dry-run --json
pina release prepare --env mainnet --json
```

### Offline agent skill and terminal docs

```bash
pina skill
pina skill read pina
pina skill install --dir ./.claude/skills/pina
pina docs
pina docs pina-overview
```

Every `pina` binary embeds the complete Pina agent skill (`pina`, `project-setup`, `program-authoring`, `migrations`, `cli-and-codegen`, `testing`) and reference topics (`pina-overview`, `pina-idl`, `pina-validation`) so coding agents can operate offline even without `@pina-rs/skill` installed.

## Library API

`pina_cli` can also be embedded directly:

```rust
use std::path::Path;

let root = pina_cli::generate_idl(Path::new("./examples/counter_program"), None)?;
println!("{}", serde_json::to_string_pretty(&root)?);
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Parser expectations

The IDL parser supports multi-file programs. It follows `mod` declarations and explicit `#[path = "..."]` modules from `src/lib.rs` to discover accounts, instructions, and discriminators across all reachable source files. Missing unconditional modules are errors; missing `#[cfg(...)]` modules are treated as inactive.

<!-- {=pinaIdlDispatchSupport} -->

The extractor currently supports these dispatch shapes:

- Generated dispatch: an `#[discriminator(entrypoint)]` enum, whose variants route to `VariantAccounts` unless `#[dispatch(accounts = OtherAccounts)]` overrides them
- Canonical routed arms: `Variant => Accounts::try_from((program_id, accounts))?.process(data)`
- Grouped routed arms: `VariantA | VariantB => SharedAccounts::try_from((program_id, accounts))?.process(data)`
- Versioned routed arms: `Variant => Instruction::process_versioned(Accounts::try_from((program_id, accounts))?, data)`, the form a hand-written dispatcher uses for an instruction that keeps its migration envelope
- Accountless arms: `Variant => { let _ = Payload::try_from_bytes(data)?; Ok(()) }`
- Accountless entrypoint fallback: if a single `process_instruction` exists but has no recognizable dispatch map, Pina emits zero-account instruction nodes from the declared payload structs.

Keep in mind:

- Account metadata is inferred from the `Accounts::try_from((program_id, accounts))` conversion an arm performs. The conversion is read wherever the arm performs it, including when it is bound to a local first. An arm that converts into two different structs has no single account layout and is emitted without accounts.
- Signer and writable metadata is inferred automatically from Pina's capability handles (`SignerAccount`, `WritableAccount`, `WritableSignerAccount`, `WritableAccounts`, and their `Option<...>` forms), mutable `&'a mut AccountView` fields, and declarative `#[pina(validate(...))]` rules (`signer`, `writable`, plus known `address`, `program`, and `sysvar` constants) on `#[derive(Accounts)]` fields.
- The `process` body is read too: direct `assert_signer()`, `assert_writable()`, and `assert_address()` chains, the PDA validators and loaders `#[pda]` generates (`assert_seeds`, `assert_stored_bump`, `load_pda`, `load_checked_pda`, `with_stored_bump_pda`, `with_checked_pda`, and their mutable forms), PDA creation builders, and typed loads such as `as_account::<T>()` and `with_compact_account::<T, _>()`.
- A module-level helper function the `process` body passes an account field to is analysed as part of that body, up to four calls deep. Methods, associated functions, and helpers whose name is declared more than once are not followed.
- A field loaded as a `#[pda]` account type belongs to that PDA. Generated clients derive its default address only when the processor pins the address: it validates the account against its seeds, or every seed of the PDA is a constant. A field inferred as a PDA must resolve to a declared `#[pda]`; generation fails instead of emitting an incomplete link.
- If you hide routing or validation behind method calls or closures, instruction nodes may still exist, but account metadata becomes less complete.
- Multiple files containing `process_instruction` or an `#[discriminator(entrypoint)]` enum, malformed or unresolved `#[pda]` attributes, missing package names, and missing unconditional modules are rejected as ambiguous or incomplete inputs.

<!-- {/pinaIdlDispatchSupport} -->

<!-- {=pinaIdlVerificationContract} -->

`test:idl` treats the generated IDL as an API contract. It checks that:

- every example regenerates deterministically into `codama/idls` and the `codama/clients` tree with `pina generate`
- generated JSON passes Codama's JS validator
- generated JS clients typecheck
- generated Rust, CPI, and Rust CLI clients compile, and the Rust CLI crates pass their tests
- generated Dart clients resolve with the lockfile, format cleanly, pass static analysis, and pass codec contract tests
- for every example, generated instruction/account/error counts match the source declarations:
  - `#[instruction]`
  - `#[account]`
  - `#[error]`

That last count-parity check is important because it catches silent extraction regressions where a program still produces valid JSON, but one or more instruction surfaces disappear.

<!-- {/pinaIdlVerificationContract} -->

<!-- {=pinaIdlProgramMetadata} -->

## Canonical on-chain IDLs

`pina idl` provides explicit subcommands for local extraction and canonical on-chain IDL metadata:

```text
pina idl generate
pina idl fetch --cluster <CLUSTER> | --env <NAME> [--program-id <ADDRESS>]
pina idl diff --cluster <CLUSTER> | --env <NAME> [--program-id <ADDRESS>]
pina idl publish --cluster <CLUSTER> | --env <NAME> --authority <KEYPAIR> [--allow-mainnet]
```

Bare `pina idl [OPTIONS]` is equivalent to `pina idl generate [OPTIONS]`.

Publication uses the canonical `idl` seed with direct zlib-compressed UTF-8 JSON. Pina validates the complete Codama document and requires its `program.publicKey` to match the target. Network commands always require an explicit `--cluster` or `--env <NAME>`, and direct publication to mainnet or a custom remote RPC requires `--allow-mainnet`.

Fetch, diff, and publish run natively in Rust over JSON-RPC against Solana's Program Metadata Program (`ProgM6JCCvbYkfKqJYHePx4xxSUSqJp7rh8Lyv7nk7S`) with zero Node.js or `npx` dependency. Large IDLs are chunked automatically through a PDA staging buffer before writing the canonical metadata account.

Use export mode to inspect or multisig-sign every planned transaction without submitting:

```text
pina idl publish --cluster mainnet --authority ./authority.json --export
pina idl publish --env mainnet --file ./idl.json \
  --export <MULTISIG_AUTHORITY> --export-encoding base58 --output ./idl-plan.txt
```

The exported plan writes every planned unsigned transaction as a `[Transaction #N]` block. An export authority is a noop signer and does not require or accept a local authority or payer secret.

Fetch reads the on-chain Program Metadata account directly and locally performs bounded zlib, UTF-8, JSON, Codama-schema, and program-address validation. URL/external-account metadata and alternate encodings fail closed rather than causing an unexpected outbound request.

See the mdBook chapter [Generate and publish IDLs](https://pina.rs/cli/idl.html) for authority, rent, buffer, RPC, multisig, exit-status, and failure-recovery details.

<!-- {/pinaIdlProgramMetadata} -->

For complete IDL extraction rules, see [`crates/pina_cli/rules.md`](./rules.md) and the [CLI Reference](https://pina.rs/cli/index.html).
