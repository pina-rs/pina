# `pina_abi`

<p align="center">
	<img
		src="https://raw.githubusercontent.com/pina-rs/pina/main/.github/assets/logo.png"
		alt="Pina: a pineapple made from interlocking ribbons"
		width="140"
	>
</p>

<!-- {=cratePinaAbiOverview} -->

`pina_abi` owns the versioned ABI document contract for Pina migrations: the checked-in `migrations/manifest.json`, the append-only `migrations/publications.json` ledger, wire-type schema comparison, transition planning, and deterministic Draft 2020-12 JSON Schema generation.

<!-- {/cratePinaAbiOverview} -->

<!-- {=crateReadmeBadgeRow:"pina_abi"} -->

<p align="center">
	<a href="https://crates.io/crates/pina_abi"><img alt="Crates.io" src="https://img.shields.io/badge/crates.io-pina__abi-orange?logo=rust&style=flat-square"></a>
	<a href="https://docs.rs/pina_abi/"><img alt="Docs.rs" src="https://img.shields.io/badge/docs.rs-pina__abi-1f425f?logo=docs.rs&style=flat-square"></a>
	<a href="https://github.com/pina-rs/pina/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/pina-rs/pina/ci.yml?label=CI&logo=githubactions&style=flat-square"></a>
	<a href="https://codecov.io/gh/pina-rs/pina"><img alt="Coverage" src="https://img.shields.io/codecov/c/github/pina-rs/pina?label=coverage&logo=codecov&style=flat-square"></a>
	<a href="https://opensource.org/license/apache-2.0"><img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-blue?logo=apache&style=flat-square"></a>
</p>

<!-- {/crateReadmeBadgeRow} -->

## Role in the workspace

`pina_abi` is a host-side crate shared by `pina_cli` and `pina_macros` so migration planning, macro validation, and client generation agree on a single canonical representation of every versioned account, instruction, and event schema. It is never linked into on-chain SBF programs.

- **Checked-in manifest** (`migrations/manifest.json`): records every schema version, field layout, discriminator, and transition step.
- **Publication ledger** (`migrations/publications.json`): append-only cluster deployment receipts pinning published schema hashes.
- **Document versioning**: `abiVersion` tracks the `pina_abi` document contract independently from application contract versions, and implies `SCHEMA_CODEC` (the PinaPod wire encoding).
- **JSON Schema export**: `pina abi schema --document manifest|publications` emits Draft 2020-12 schemas directly from the Rust types.

See the [ABI Versioning](https://pina.rs/migrations/abi-versioning.html) and [Migration Flow](https://pina.rs/migrations/flow.html) guides for full details.
