# @pina-rs/codama-renderer-cli

<p align="center">
	<img
		src="https://raw.githubusercontent.com/pina-rs/pina/main/.github/assets/logo.png"
		alt="Pina: a pineapple made from interlocking ribbons"
		width="140"
	>
</p>

Codama visitors that render TypeScript (`commander`) and Dart (`args`) command-line applications from program IDLs.

<!-- {=npmReadmeBadgeRow:"@pina-rs/codama-renderer-cli"} -->

<p align="center">
	<a href="https://www.npmjs.com/package/@pina-rs/codama-renderer-cli"><img alt="npm" src="https://img.shields.io/npm/v/@pina-rs/codama-renderer-cli?logo=npm&style=flat-square"></a>
	<a href="https://github.com/pina-rs/pina/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/pina-rs/pina/ci.yml?label=CI&logo=githubactions&style=flat-square"></a>
	<a href="https://opensource.org/license/apache-2.0"><img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-blue?logo=apache&style=flat-square"></a>
</p>

<!-- {/npmReadmeBadgeRow} -->

IDL names used by the CLI must start with an ASCII letter and contain only ASCII letters, digits, and single underscores between nonempty segments. TypeScript and Dart reserved identifiers are rejected. Names are checked before deleting or writing output; unsafe names are never silently renamed. Rendering also rejects destinations outside the package and symbolic links within the output path.

## TypeScript (commander)

`renderVisitor` consumes a normalized Codama root node and emits a complete Node CLI package: one commander subcommand per instruction with typed flags, automatic PDA derivation through the generated `@solana/kit` client, a `fetch` command per state account, and shared RPC / keypair / send / simulate plumbing with https-only endpoint enforcement.

```ts
import { renderVisitor } from "@pina-rs/codama-renderer-cli";
import { createFromJson } from "codama";

const codama = createFromJson(readFileSync("counter_program.json", "utf8"));
await codama.accept(
	renderVisitor("./generated/counter-cli", {
		clientImportPath: "../client/src/generated/index",
	}),
);
```

Run the result with `npx tsx src/main.ts --help`.

Dart (`args`) support renders `args`-package CLIs; the Rust (`clap`) renderer lives in the `pina_cli_renderer` crate of the Pina workspace.
