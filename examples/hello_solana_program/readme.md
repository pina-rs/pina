# `hello_solana_program`

<br>

Minimal Pina program.

## What it covers

<br>

- Basic instruction discriminator and parsing flow.
- `#[derive(Accounts)]` for account extraction.
- Signer validation plus on-chain log output.

## Run

<br>

```bash
cd examples/hello_solana_program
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
