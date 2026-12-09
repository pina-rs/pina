# `transfer_sol_program`

Two SOL transfer patterns: CPI and direct lamport mutation.

## What it covers

- CPI transfer through the system program (`CpiTransfer`).
- Direct lamport mutation for program-owned accounts (`DirectTransfer`).
- Custom error handling for insufficient funds.

## Run

```bash
cd examples/transfer_sol_program
pina test --unit
pina test
pina build
pina generate
```
