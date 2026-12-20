# `pina docs`

List or render reference topics in the terminal.

## Synopsis

```text
pina docs [TOPIC]
```

Run without a topic to list bundled topics:

```bash
pina docs
```

The binary currently bundles:

| Topic             | Contents                                                     |
| ----------------- | ------------------------------------------------------------ |
| `pina-idl`        | IDL extraction rules and supported Rust source shapes.       |
| `pina-overview`   | Framework concepts, crates, features, and workflows.         |
| `pina-validation` | Declarative rules, manual alternatives, and code generation. |

Render one with:

```bash
pina docs pina-idl
pina docs pina-overview
pina docs pina-validation
```

When stdout is a TTY, Markdown is rendered for the terminal; when stdout is piped or redirected, raw Markdown is printed.

Each bundled topic is an mdt consumer of the repository's `templates/*.t.md` providers, so `docs:check` fails when a topic and the template it mirrors disagree.

## Custom topics

Set `PINA_TEMPLATES_DIR` to a directory containing `<topic>.t.md` files:

```bash
PINA_TEMPLATES_DIR=./team-docs pina docs deployment
```

For that example, Pina reads `./team-docs/deployment.t.md`. A custom file takes precedence over a bundled topic with the same name. If no matching custom file exists, Pina falls back to the bundled topic.

Bare `pina docs` lists bundled topics only; it does not scan the custom directory. This keeps discovery deterministic even when the environment points at a large template tree.

## Failure modes

An unknown topic returns a non-zero exit code and prints the bundled topic index. If `PINA_TEMPLATES_DIR` resolves a topic to a file that cannot be read, the command reports that path and fails.

## Agent skill vs. terminal docs

`pina docs` renders human-oriented terminal text on a TTY (and raw Markdown when piped) for architecture overview, IDL rules, and declarative validation. When a coding agent needs unrendered Markdown covering every macro, feature flag, migration rule, CLI flag, and testing workflow, use [`pina skill`](./skill.md) (`pina skill` / `pina skill read <topic>`) instead — `pina skill read` always prints raw Markdown regardless of TTY.
