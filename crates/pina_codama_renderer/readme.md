# `pina_codama_renderer`

<p align="center">
	<img
		src="https://raw.githubusercontent.com/pina-rs/pina/main/.github/assets/logo.png"
		alt="Pina: a pineapple made from interlocking ribbons"
		width="140"
	>
</p>

<!-- {=cratePinaCodamaRendererOverview} -->

`pina_codama_renderer` renders off-chain Rust client crates from Codama JSON IDLs using Pina's discriminator-first, PinaPod-validated layouts for both fixed and compact accounts, versioned migration envelopes, PDA seed helpers, and recorded compute-unit limits.

<!-- {/cratePinaCodamaRendererOverview} -->

<!-- {=crateReadmeBadgeRow:"pina_codama_renderer"} -->

<p align="center">
	<a href="https://crates.io/crates/pina_codama_renderer"><img alt="Crates.io" src="https://img.shields.io/badge/crates.io-pina__codama__renderer-orange?logo=rust&style=flat-square"></a>
	<a href="https://docs.rs/pina_codama_renderer/"><img alt="Docs.rs" src="https://img.shields.io/badge/docs.rs-pina__codama__renderer-1f425f?logo=docs.rs&style=flat-square"></a>
	<a href="https://github.com/pina-rs/pina/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/pina-rs/pina/ci.yml?label=CI&logo=githubactions&style=flat-square"></a>
	<a href="https://codecov.io/gh/pina-rs/pina"><img alt="Coverage" src="https://img.shields.io/codecov/c/github/pina-rs/pina?label=coverage&logo=codecov&style=flat-square"></a>
	<a href="https://opensource.org/license/apache-2.0"><img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-blue?logo=apache&style=flat-square"></a>
</p>

<!-- {/crateReadmeBadgeRow} -->

## Usage

Most projects invoke this renderer through `pina generate --client rust`. You can also run the standalone binary against any Codama JSON IDL:

```bash
cargo run --manifest-path ./crates/pina_codama_renderer/Cargo.toml -- \
  --idl ./idls/my_program.json \
  --output ./clients/rust \
  --mode auto
```

`auto` creates an empty destination and otherwise updates only `src/generated`, preserving an existing `Cargo.toml` and `src/lib.rs`. Use `--mode create` or `--mode update` to require that lifecycle state, `--mode overwrite` for a complete clean regeneration, and `--no-scaffold` to emit generated sources without package files.

## What it generates

- Native account, instruction, event, and defined-type schemas deriving `pina::PinaPod`
- Discriminator-first generated storage views with recursive PinaPod validation
- Versioned migration envelopes, historical `<Event>V<n>` decoders, and `MigrateAccount` / `needs_migration` helpers
- Checked account initialization from caller-owned buffers
- Compact read views and generated patch types for supported bounded tails
- PDA seed helpers and recorded compute-unit budget constants (`<NAME>_COMPUTE_UNIT_LIMIT`)
- Type-safe instruction builders that own and consume their initialized wire buffers

## Constraints

The renderer supports fixed layouts plus Pina's bounded compact-account grammar. The following Codama patterns produce explicit errors:

- Unbounded strings, bytes, arrays, maps, and sets
- Dynamic nesting outside `Option<String<N>>`, `Option<Vec<T, N>>`, and `Vec<String<M>, N>`
- Big-endian numbers
- Non-UTF-8 constant byte seeds
