# Agent Skill

Pina ships a complete, task-routed agent skill in two synchronized forms:

1. **Built directly into every `pina` CLI binary (`pina skill`)** — zero extra installation, guaranteed to match the CLI version in use, and readable offline even by agents without the skill preinstalled.
2. **Published on npm as `@pina-rs/skill`** — standalone non-destructive installer (`pina-skill`) for Codex, Claude Code, and other agent runtimes.

Both distributions carry byte-identical files verified by CI.

## Use from the `pina` CLI (recommended)

Any agent or developer with `pina` on `PATH` can list, read, or install the skill offline:

```sh
# List all six bundled skill topics
pina skill

# Print the entrypoint or any reference topic as raw Markdown
pina skill read pina
pina skill read project-setup
pina skill read program-authoring
pina skill read migrations
pina skill read cli-and-codegen
pina skill read testing

# Install the full skill directory into an agent runtime
pina skill install --dir ./.claude/skills/pina
pina skill install --dir ~/.codex/skills/pina
```

See the [`pina skill` CLI reference](./cli/skill.md) for full details, and [`pina docs`](./cli/docs.md) for bundled architecture, IDL, and validation reference topics.

## Install standalone via npm (`@pina-rs/skill`)

```sh
npm install --global @pina-rs/skill
pina-skill --install
```

The installer copies the skill to `$CODEX_HOME/skills/pina` when `CODEX_HOME` is set, otherwise `~/.codex/skills/pina`. It refuses to replace an existing directory, so local customizations are never silently overwritten.

Inspect the packaged source or manual installation steps with:

```sh
pina-skill --print-path
pina-skill --print-install
```

## What the skill covers

The skill documents every Pina capability, macro, feature flag, security lint, and CLI command in compact, task-routed Markdown so agents load only the file relevant to their task:

| Topic (`pina skill read <topic>`) | File path                         | Covers                                                                                                         |
| --------------------------------- | --------------------------------- | -------------------------------------------------------------------------------------------------------------- |
| `pina`                            | `SKILL.md`                        | Core invariants, offline CLI self-discovery, agent automation contract, and task routing                       |
| `project-setup`                   | `references/project-setup.md`     | `pina init`, `pina.toml` schema, all 20 feature flags, and the 6-macro entrypoint matrix                       |
| `program-authoring`               | `references/program-authoring.md` | Macros, Pod arithmetic, floats/fixed, compact schemas, validation, all 18 CPI builders, token/introspection/PQ |
| `migrations`                      | `references/migrations.md`        | Version envelopes, `pina migrations` loop, `Migrate` routes, client decoding, and `pina_abi` contracts         |
| `cli-and-codegen`                 | `references/cli-and-codegen.md`   | All 25 CLI commands, `--json` automation best practices, all 8 client targets, `import`, `verify`, `deploy`    |
| `testing`                         | `references/testing.md`           | Verification ladder, `pina_test::ProgramTest`, `pina_fuzz`, `pina lint`, `pina profile`, Kani, Miri, specs     |

For structured CLI automation guidance (`--json` envelopes, exit codes, stdin/stdout contracts, and safe non-interactive flags), also see [Automation and Agent Usage](./cli/automation.md).
