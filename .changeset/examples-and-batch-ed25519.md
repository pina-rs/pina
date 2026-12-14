---
pina: feat
---

# Add batch Ed25519 verification and optimize examples

- Add allocation-free same-message batch Ed25519 verification (`verify_batch_same_message`, `verify_batch_same_message_slices`, `is_valid_batch_same_message`, `is_valid_batch_same_message_slices`) to `pina::ed25519`, folding up to 16 signatures into a single `sol_curve_multiscalar_mul` syscall using deterministic 128-bit Fiat-Shamir weights.
- Wire batch Ed25519 verification and single-pass `Multisig` loading into `multisig_program::ProposalApproveSigned`, and replace remaining canonical `assert_seeds` searches with stored-bump `is_derived_address` checks.
- Replace canonical `assert_seeds` searches and duplicate account loads with stored-bump checks across `falcon_vault_program`, `quantum_vault_program`, and `privacy_pool_program`.
- Batch 2-output Merkle tree updates (`insert_two_leaves`) and remove redundant zero-fills, unused `alloc` feature, and SBF software `sha2` in `privacy_pool_program`.
- Vectorize `heap_alloc_program::fill_and_sum` with 8-byte SWAR lane accumulation.
- Add a host benchmark for 16-signature batch Ed25519 verification in `crates/pina/tests/benchmarks.rs`.
