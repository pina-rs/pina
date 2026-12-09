# @pina-rs/codama-renderer-cpi

<p align="center">
	<img
		src="https://raw.githubusercontent.com/pina-rs/pina/main/.github/assets/logo.png"
		alt="Pina: a pineapple made from interlocking ribbons"
		width="140"
	>
</p>

Codama visitor that renders a standalone, `no_std` Pina CPI crate from the pipeline's current `RootNode`.

<!-- {=npmReadmeBadgeRow:"@pina-rs/codama-renderer-cpi"} -->

<p align="center">
	<a href="https://www.npmjs.com/package/@pina-rs/codama-renderer-cpi"><img alt="npm" src="https://img.shields.io/npm/v/@pina-rs/codama-renderer-cpi?logo=npm&style=flat-square"></a>
	<a href="https://github.com/pina-rs/pina/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/pina-rs/pina/ci.yml?label=CI&logo=githubactions&style=flat-square"></a>
	<a href="https://opensource.org/license/apache-2.0"><img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-blue?logo=apache&style=flat-square"></a>
</p>

<!-- {/npmReadmeBadgeRow} -->

## Install

```sh
pnpm add @pina-rs/codama-renderer-cpi codama
```

Use it in `codama.json`. Codama accepts both Codama and Anchor IDLs and performs Anchor normalization before visitors run.

```json
{
	"idl": "./target/idl/counter.json",
	"scripts": {
		"cpi": {
			"from": "@pina-rs/codama-renderer-cpi",
			"args": ["./clients/counter-cpi"]
		}
	}
}
```

```sh
codama run cpi
```

The visitor uses the native Pina CLI bundled by `@pina-rs/cli` and sends the current pipeline root over standard input. The generated crate exposes typed account sets and instruction builders with `.invoke()` and `.invoke_signed()` methods backed by Pina's validated, allocator-free CPI context.

Pass visitor options from a programmatic Codama pipeline when you need explicit destination handling:

```ts
await codama.accept(renderVisitor("./clients/counter-cpi", {
	mode: "update",
	scaffold: false,
}));
```

`mode` accepts `auto` (the default), `create`, `update`, or `overwrite`. Updates replace only `src/generated` and preserve an existing `Cargo.toml` and `src/lib.rs`. `scaffold: false` generates only source files; `overwrite` removes the complete destination before rendering.
