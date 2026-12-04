---
pina_cli: minor
---

#### Add native on-chain verification anchoring and HTTP client

Make native Rust on-chain verification anchoring and direct HTTP remote verification the default for `pina verify record` (writing compact zlib-compressed `pina-verify` witnesses to Solana's Program Metadata Program with separate `--payer`, `--priority-fee`, `--non-canonical`, Squads `--export`, and `--compat otter-verify` support), `pina verify submit`, and `pina verify status`. Operators can still opt into the legacy external `solana-verify` 0.5.2 workflow with `--solana-verify <COMMAND>`.
