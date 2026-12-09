# `pina_cpi_renderer`

<p align="center">
	<img
		src="https://raw.githubusercontent.com/pina-rs/pina/main/.github/assets/logo.png"
		alt="Pina: a pineapple made from interlocking ribbons"
		width="140"
	>
</p>

<!-- {=cratePinaCpiRendererOverview} -->

`pina_cpi_renderer` renders standalone, `no_std`, allocation-free Pina CPI client crates from Codama JSON IDLs. Each generated crate exposes typed account structs, instruction builders with `.invoke()` and `.invoke_signed()`, and checked account decoders so on-chain programs can compose without pulling in each other's full dependency graphs.

<!-- {/cratePinaCpiRendererOverview} -->

<!-- {=crateReadmeBadgeRow:"pina_cpi_renderer"} -->

<p align="center">
	<a href="https://crates.io/crates/pina_cpi_renderer"><img alt="Crates.io" src="https://img.shields.io/badge/crates.io-pina__cpi__renderer-orange?logo=rust&style=flat-square"></a>
	<a href="https://docs.rs/pina_cpi_renderer/"><img alt="Docs.rs" src="https://img.shields.io/badge/docs.rs-pina__cpi__renderer-1f425f?logo=docs.rs&style=flat-square"></a>
	<a href="https://github.com/pina-rs/pina/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/pina-rs/pina/ci.yml?label=CI&logo=githubactions&style=flat-square"></a>
	<a href="https://codecov.io/gh/pina-rs/pina"><img alt="Coverage" src="https://img.shields.io/codecov/c/github/pina-rs/pina?label=coverage&logo=codecov&style=flat-square"></a>
	<a href="https://opensource.org/license/apache-2.0"><img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-blue?logo=apache&style=flat-square"></a>
</p>

<!-- {/crateReadmeBadgeRow} -->

## Usage

Most projects invoke this renderer through `pina cpi`, `pina import`, or `pina generate --client cpi`. You can also invoke the library directly from Rust:

```rust,no_run
use std::path::Path;

use pina_cpi_renderer::RenderConfig;
use pina_cpi_renderer::render_idl_file;

render_idl_file(
	Path::new("codama/idls/vesting_program.json"),
	Path::new("clients/vesting_program_cpi"),
	&RenderConfig::default(),
)?;
```

## What it generates

- `#![no_std]`, allocation-free CPI crate with zero dependency on the target program's source crate.
- One typed instruction builder struct per instruction with direct `&AccountView` references and Pina-native `.invoke()` and `.invoke_signed()` methods.
- Program-ID placeholder optional accounts and runtime-selected signers represented directly in the generated builder types.
- Fail-closed diagnostics naming the exact Codama node for unsupported patterns (omitted optional accounts, optional arguments, non-little-endian numbers, or unsupported discriminator types).
