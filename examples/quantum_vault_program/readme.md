# `quantum_vault_program`

Post-quantum smart-account vault showcasing Pina's opt-in `quantum` feature set, `#[instruction(..., compact)]`, staged `>10 KiB` account growth, and Transaction v1 (`SIMD-0385`, 4,096 B) end-to-end on Solana:

- **Hashed post-quantum identity PDAs**: Derives stable 32-byte PDA seeds from `hash_identity(scheme, public_key)` (`[b"pq-vault", &[scheme], &identity_hash]`), supporting arbitrarily large PQ keys without cross-scheme collisions.
- **Winternitz OTS (`quantum-winternitz`)**: Verifies 849-byte DKKW25 target-sum Winternitz signatures over compact instructions and enforces one-time spend.
- **256-leaf XMSS (`quantum-xmss`)**: Verifies 1,037-byte stateful XMSS signatures with monotonic leaf progression (`assert_monotonic_leaf`) and blocks close-and-recreate attacks (`assert_stateful_account_non_closable`).
- **Staged ML-DSA-44 prepared key (`quantum-mldsa`)**: Allocates and grows a `>20 KiB` 4-byte-aligned `PreparedVerifyingKey` PDA across 3 `<= 10 KiB` instructions in a single Transaction v1, runs `prepare_into` in place directly in account memory (zero stack copies), and verifies 2,420-byte FIPS 204 ML-DSA-44 signatures on-chain.
- **CPI spoofing defense**: Every authorization handler calls `assert_top_level_instruction()` (`sol_get_stack_height`).
