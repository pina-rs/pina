# `prop_amm_program`

A Pina-native port of Anchor's `prop-amm` benchmark example.

## What it covers

- A minimal oracle account with explicit discriminator-first Pod layout.
- Non-PDA account initialization via `CreateAccount { ... }.invoke()`.
- Global update-authority checks modeled after Anchor `prop-amm` v2.
- Authority rotation validated against stored account state.
- Native unit tests plus Mollusk e2e coverage.
- A standalone generated CPI crate at `codama/clients/cpi/prop_amm_program`, consumed by `pina_bpf_program` for both signer and PDA-signed CPI paths.

## Important adaptation notes

This example is a semantic port, not a byte-for-byte benchmark clone. It keeps the implementation 100% safe Rust aligned with the workspace's `unsafe_code = "deny"` and `unstable_features = "deny"` constraints rather than porting handwritten assembly entrypoints.

## Run

```bash
cd examples/prop_amm_program
pina test --unit
pina test
pina build
pina generate
```
