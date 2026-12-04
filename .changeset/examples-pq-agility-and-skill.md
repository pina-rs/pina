---
pina: patch
pina_cli: patch
pina_skill: patch
---

Silence `unused_variables` in `pina::quantum::verify_by_scheme` when `--no-default-features --features quantum` is built without verifier sub-features, add `examples/falcon_vault_program` showcasing single-allocation Falcon-512 prepared keys, `hash_instructions_sysvar_excluding_current_ix_data`, and proof-scheme agility over Transaction v1, add off-curve PDA-signer and `ProtectedAccount` self-CPI coverage in `examples/multisig_program`'s Surfpool suite, and refresh `packages/pina__skill` and `crates/pina_cli/skill` for all post-quantum CLI, codegen, introspection, and lint features.
