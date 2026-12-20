# Read or Install the Agent Skill

`pina skill` exposes the complete Pina agent skill directly from every `pina` binary. Coding agents that have `pina` on `PATH` can discover, read, or install the entire skill offline without npm or network access.

## Usage

```bash
# List every bundled skill topic
pina skill

# Print raw Markdown for a single topic on stdout
pina skill read pina
pina skill read project-setup
pina skill read program-authoring
pina skill read migrations
pina skill read cli-and-codegen
pina skill read testing

# Install the complete skill directory into an agent runtime
pina skill install --dir ./.claude/skills/pina
pina skill install --dir ~/.codex/skills/pina
pina skill install --dir ~/.claude/skills/pina --force
```

## Bundled topics

| Topic               | Purpose                                                                                                      |
| ------------------- | ------------------------------------------------------------------------------------------------------------ |
| `pina`              | Core framework invariants, offline CLI self-discovery, agent automation contract, and task routing           |
| `project-setup`     | `pina init`, `pina.toml`, all 20 `pina` feature flags, and the 6-macro entrypoint matrix                     |
| `program-authoring` | Macros, Pod arithmetic, floats/fixed, compact schemas, validation, CPI builders, token, PQ, sysvars          |
| `migrations`        | Version envelopes, `pina migrations` workflows, reserved `Migrate` routes, and `pina_abi`                    |
| `cli-and-codegen`   | All 27 CLI commands, `--json` automation best practices, all 8 client targets, `verify`, `deploy`, `release` |
| `testing`           | Verification ladder, `pina_test::ProgramTest`, `pina_fuzz`, `pina lint`, `pina profile`, Kani                |

## Subcommands

### `pina skill` (no subcommand)

Prints the bundled topic index and usage hint to `stdout`.

### `pina skill read <TOPIC>`

Writes the raw Markdown of `<TOPIC>` directly to `stdout` with no terminal formatting or ANSI escapes, suitable for direct consumption by coding agents. Exits `1` if `<TOPIC>` is unknown and lists valid topic names on `stderr`.

### `pina skill install --dir <DIR> [--force]`

Writes `SKILL.md` and all `references/*.md` files into `<DIR>` (typically `<agent-skills-root>/pina`). Refuses to overwrite an existing skill directory unless `--force` is passed.

See also [Agent Skill](../agent-skill.md), [Read Terminal Docs](./docs.md), and [Automation and Agent Usage](./automation.md).
