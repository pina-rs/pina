---
pina_cli: minor
---

#### Add native on-chain verification anchoring and HTTP client

Replace external `solana-verify` delegation with native Rust on-chain verification anchoring for `pina verify record` (writing compact zlib-compressed `pina-verify` witnesses to Solana's Program Metadata Program with separate `--payer`, `--priority-fee`, `--non-canonical`, Squads `--export`, and `--compat otter-verify` support) and direct HTTP clients for `pina verify submit` and `pina verify status`.
