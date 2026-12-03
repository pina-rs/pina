---
pina_cli: minor
pina_cli_renderer: minor
pina_codama_renderer: minor
pina_codama_renderer_cli: minor
pina_test: minor
---

# Default generated clients, CLIs, and `pina_test` to Transaction v1

Adopt SIMD-0385 Transaction v1 (4,096-byte packet envelope with inline transaction config headers) as the default across the client, CLI, and test ecosystem:

- **`pina_test`**: Default `ProgramTest` to `TransactionFormat::V1` (`V1TransactionBudget::default()`), adding `with_transaction_format`, `send_instructions_v1`, and `simulate_instructions` while keeping legacy fallback available.
- **`pina_cli`**: Validate SIMD-0385 Transaction v1 wire headers (`0x81`, 4,096 B cap, config mask, packed instruction headers) in `verification.rs` and emit `get<Program>V1TransactionConfig` plus Transaction v1 budget constants in generated TypeScript `computeUnits.ts`.
- **`pina_codama_renderer`**: Emit `DEFAULT_V1_COMPUTE_UNIT_LIMIT`, `DEFAULT_V1_LOADED_ACCOUNTS_DATA_SIZE_LIMIT`, `V1TransactionBudget`, and `v1_transaction_budget` in generated Rust client root modules.
- **`pina_cli_renderer`**: Default generated Rust CLIs to Transaction v1 (`--tx-version v1|legacy`) with a zero-extra-dependency v1 wire encoder and inline compute budget configuration.
- **`@pina-rs/codama-renderer-cli`**: Default generated TypeScript CLIs to Transaction v1 (`version: 1`, `setTransactionMessageConfig`, `--tx-version v1|v0`, `@solana/kit ^8.6.0`).
