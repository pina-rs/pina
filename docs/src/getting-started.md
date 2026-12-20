# Getting Started

## Build a program with the CLI

To write your own program you need the `pina` CLI and the external tools it drives, not this repository:

- [rustup](https://rustup.rs/): the scaffold's `rust-toolchain.toml` selects the pinned nightly.
- The [Agave CLI](https://docs.anza.xyz/cli/install) 4.4 or newer, which provides `cargo-build-sbf` for `pina build` and `solana` for `pina deploy` and `pina release`. Pina always passes `--arch v3`. Older `cargo-build-sbf` releases default to SBPF v0 unless they accept that flag.
- Node.js with `npx` when you generate TypeScript, Dart, or Solana Kit Rust (`rust-kit`) clients.
- The [Surfpool CLI](https://docs.surfpool.run/toolchain/cli) for `pina test`, `pina dev`, and `pina rehearse` (install Pina's pinned version explicitly into Pina's managed cache with `pina tools install surfpool`).

```bash
npm install --global @pina-rs/cli
pina tools install surfpool
pina init my_program
cd my_program
pina doctor               # checks every prerequisite above
pina keys new             # replace the shared placeholder program ID
pina migrations create --auto true  # track every contract; record the version-0 ABI baseline
pina lint                 # run Pina's 7 compiler security lints
pina build
pina test --unit
pina test
pina generate
```

Run `pina keys new` and `pina migrations create --auto true` before anything else. The migration policy lives in the manifest that command writes, not in `pina.toml`, so until it runs nothing is tracked and generated clients carry no version envelope; the baseline also records the program ID it belongs to. `pina init` also scaffolds `clippy.toml`, `[lints.clippy]`, and `[profile.release] overflow-checks = true` as part of Pina's security defaults; see the [`pina init` reference](./cli/init.md) for what the scaffold contains.

When you are ready to ship across devnet, staging, and mainnet, define named `[environments.<name>]` profiles in `pina.toml` and run the 4-stage [`pina release`](./cli/release.md) pipeline (`prepare`, `rehearse`, `ship`, `finalize`) instead of stitching `build`, `rehearse`, `deploy`, `verify`, and `idl publish` together by hand.

## Work on Pina itself

### Prerequisites

- Rust nightly toolchain from `rust-toolchain.toml`
- `devenv` (Nix-based environment)
- `gh` (for GitHub workflows)

### Setup

<!-- {=devEnvironmentSetupCommands} -->

```bash
devenv shell
install:all
```

<!-- {/devEnvironmentSetupCommands} -->

See `pina init --help` for options like `--path` and `--force`. The [CLI reference](./cli/index.md) documents every command, output contract, and automation workflow.

For agent-assisted project work, read or install the bundled [agent skill](./agent-skill.md) directly with `pina skill` (or install `@pina-rs/skill`).

pnpm is pinned by the root `package.json` `packageManager` field. `devenv shell` provides Node.js 24.

### Build and test

<!-- {=buildAndTestCommands} -->

```bash
cargo build --all-features
cargo test --workspace --all-features
```

<!-- {/buildAndTestCommands} -->

For a deterministic, air-gapped container build suitable for Solana's verified-build workflow, start Docker or Podman, commit the complete source tree, and run:

```bash
pina build --verify
```

This produces the canonical deploy artifact plus a content-addressed `build-record.v2` (in-toto v1) receipt pinned to exact `anza-xyz/platform-tools` digests — no external `solana-verify` binary is required. See [`pina build`](./cli/build.md#deterministic-verified-build-artifacts) and [`pina verify`](./cli/verify.md) for on-chain anchoring and multidimensional program verification.

### Common quality checks

<!-- {=commonQualityChecksCommands} -->

```bash
lint:clippy
lint:format
verify:docs
```

<!-- {/commonQualityChecksCommands} -->

### Generate a Codama IDL

```bash
pina idl --path ./examples/counter_program --output ./codama/idls/counter_program.json
```

See [Codama Workflow](./codama-workflow.md) for end-to-end generation and external-project usage.

Before adapting an example for a program that controls assets, work through the [Production Readiness](./production-readiness.md) gate. Examples demonstrate scoped framework behavior; they are not audited deployment templates.

### Build this documentation

<!-- {=docsBuildCommand} -->

```bash
docs:build
```

<!-- {/docsBuildCommand} -->

The generated site is written to `docs/book/`. Its root `index.html` is the pina.rs landing page, rendered from `docs/landing/`; the book itself starts at `introduction.html`.
