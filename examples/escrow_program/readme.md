# `escrow_program`

<br>

Token escrow program.

## What it covers

<br>

- Escrow lifecycle with `Make`, `Take`, and maker-authorized `Cancel` instructions.
- Vault PDA handling and seed validation.
- Token and Token-2022 program validation with ATA checks and the transfer flow.

`Make` and `Take` reject Token-2022 mint extensions. `Cancel` uses a permissive recovery path: it refunds token A without requiring the payment mint or enforcing the mint-extension restriction, and it accepts both the versioned `EscrowState` layout and a 122-byte unenveloped escrow layout for recovery. The canonical token program still enforces transfer and close rules. Before cancelling a vault with withheld transfer fees, clear them with Token-2022's permissionless `HarvestWithheldTokensToMint` instruction. Extensions requiring extra transfer accounts need a dedicated recovery flow; frozen accounts must be thawed by their freeze authority before cancellation.

## Run

<br>

```bash
cd examples/escrow_program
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
