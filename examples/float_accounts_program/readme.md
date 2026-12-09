# `float_accounts_program`

Pina parity port of Anchor's float account-data patterns.

## What this demonstrates

- Float storage in account data via `u32`/`u64` bit-pattern fields with `to_bits`/`from_bits` conversion.
- Authority-gated updates.
- Account initialization and mutation flows.

## Differences from Anchor

- Float values are explicitly converted with `to_bits`/`from_bits` for `Pod` safety.
- Authority checks and update rules are explicit in `apply_update`.
- Account creation uses the explicit `CreateAccount` CPI builder plus type validation calls.

This example intentionally stays on raw `u32`/`u64` bit-pattern fields to mirror Anchor. New programs should enable `floats` for native `f32`/`f64` fields or `fixed` for deterministic fixed-point `FixedI*`/`FixedU*` fields; see the book's [Float and Fixed-Point Fields](../../docs/src/floats.md) page.

## Run

```bash
cd examples/float_accounts_program
pina test --unit
pina test
pina generate
```
