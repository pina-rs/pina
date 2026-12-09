# `todo_program`

<br>

PDA-backed todo state program.

## What it covers

<br>

- Creating todo state accounts (`Initialize`).
- Toggling completion state (`ToggleCompleted`).
- Updating fixed-size digest data (`UpdateDigest`).

## Run

<br>

```bash
cd examples/todo_program
pina test --unit
pina test
pina generate
```

## Optional SBF build

```bash
pina build
# Or directly with Agave platform-tools:
cargo build-sbf --manifest-path Cargo.toml --arch v3 -- --features bpf-entrypoint
```
