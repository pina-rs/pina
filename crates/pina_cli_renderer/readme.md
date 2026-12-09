# `pina_cli_renderer`

<p align="center">
	<img
		src="https://raw.githubusercontent.com/pina-rs/pina/main/.github/assets/logo.png"
		alt="Pina: a pineapple made from interlocking ribbons"
		width="140"
	>
</p>

<!-- {=cratePinaCliRendererOverview} -->

`pina_cli_renderer` renders standalone clap-based Rust CLI applications from Codama JSON IDLs. Each generated binary exposes typed subcommands for every instruction (including automatic PDA derivation and computed CU budgets), `fetch` commands for every account type, Transaction v1 submission by default, and structured byte-input loaders (`@file`, `base64:`, `hex:` / `0x`, base58).

<!-- {/cratePinaCliRendererOverview} -->

<!-- {=crateReadmeBadgeRow:"pina_cli_renderer"} -->

<p align="center">
	<a href="https://crates.io/crates/pina_cli_renderer"><img alt="Crates.io" src="https://img.shields.io/badge/crates.io-pina__cli__renderer-orange?logo=rust&style=flat-square"></a>
	<a href="https://docs.rs/pina_cli_renderer/"><img alt="Docs.rs" src="https://img.shields.io/badge/docs.rs-pina__cli__renderer-1f425f?logo=docs.rs&style=flat-square"></a>
	<a href="https://github.com/pina-rs/pina/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/pina-rs/pina/ci.yml?label=CI&logo=githubactions&style=flat-square"></a>
	<a href="https://codecov.io/gh/pina-rs/pina"><img alt="Coverage" src="https://img.shields.io/codecov/c/github/pina-rs/pina?label=coverage&logo=codecov&style=flat-square"></a>
	<a href="https://opensource.org/license/apache-2.0"><img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-blue?logo=apache&style=flat-square"></a>
</p>

<!-- {/crateReadmeBadgeRow} -->

## Usage

Most projects invoke this renderer through `pina generate --client rust --client cli-rust`. You can also run it directly against any Codama JSON IDL:

```bash
cargo run --manifest-path ./crates/pina_cli_renderer/Cargo.toml -- \
  --idl ./codama/idls/counter_program.json \
  --output ./clients/cli-rust \
  --client-package counter_program_client \
  --client-path ../rust \
  --mode auto
```

## What it generates

- One `clap` subcommand per program instruction, with typed flags for every instruction argument and automatic PDA derivation for defaulted accounts.
- A `fetch` subcommand per program account type, decoding PinaPod-validated state via the paired Rust client crate.
- Transaction v1 submission by default (with `--legacy` fallback), `--simulate` / `--dry-run`, `--compute-unit-limit` overrides over recorded IDL CU budgets, and structured byte loaders (`@file`, `base64:`, `hex:` / `0x`, base58).
- Safe regeneration guarded by `.pina-generated` markers (`auto`, `create`, `update`, `overwrite`).
