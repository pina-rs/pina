# @pina-rs/skill

<p align="center">
	<img
		src="https://raw.githubusercontent.com/pina-rs/pina/main/.github/assets/logo.png"
		alt="Pina: a pineapple made from interlocking ribbons"
		width="140"
	>
</p>

Agent guidance for creating, auditing, and maintaining Pina Solana programs.

<!-- {=npmReadmeBadgeRow:"@pina-rs/skill"} -->

<p align="center">
	<a href="https://www.npmjs.com/package/@pina-rs/skill"><img alt="npm" src="https://img.shields.io/npm/v/@pina-rs/skill?logo=npm&style=flat-square"></a>
	<a href="https://github.com/pina-rs/pina/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/pina-rs/pina/ci.yml?label=CI&logo=githubactions&style=flat-square"></a>
	<a href="https://opensource.org/license/apache-2.0"><img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-blue?logo=apache&style=flat-square"></a>
</p>

<!-- {/npmReadmeBadgeRow} -->

The skill covers project setup, discriminator-first data layouts, account validation, PDA design, schema migrations and versioned wire formats, IDL and client generation, SBF profiling, agent JSON automation, and proportionate verification. Its instructions preserve `no_std` compatibility and treat the checked-in project configuration as authoritative.

## Use directly from `pina` CLI (no separate install)

Every `pina` CLI binary embeds the exact same skill files offline:

```sh
pina skill                                   # list all 6 bundled topics
pina skill read pina                         # print SKILL.md as raw Markdown
pina skill read program-authoring            # read a specific reference file
pina skill install --dir ./.claude/skills/pina
```

## Install standalone via npm

```sh
npm install --global @pina-rs/skill
pina-skill --install
```

The default destination is `$CODEX_HOME/skills/pina` when `CODEX_HOME` is set, otherwise `~/.codex/skills/pina`. Installation refuses to replace an existing skill directory.

Inspect the source path or print manual installation instructions with:

```sh
pina-skill --print-path
pina-skill --print-install
```

At runtime, agents begin with [SKILL.md](./SKILL.md) and load a focused file under [references](./references) only when the task needs it.
