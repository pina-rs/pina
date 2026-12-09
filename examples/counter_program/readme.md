# `counter_program`

<br>

PDA-backed counter program.

## What it covers

<br>

- PDA-seeded accounts with `#[account]` / `#[pda]`.
- Atomic fixed-account initialization with `CreateProgramAccountWithUncheckedBump::invoke_with`.
- Counter state mutation (`Initialize`, `Increment`).
- One-pass `CounterState::load_pda_mut` validation for the typed state, stored bump, and PDA address.

## Run

<br>

```bash
cd examples/counter_program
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
