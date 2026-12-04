---
pina: minor
---

Add zero-copy Instructions-sysvar inspection helpers (`with_instruction_at`, `with_preceding_instruction`, `get_instruction_program_id`, `get_preceding_instruction_program_id`) and single-syscall SHA-256 exclusion-hashing helpers (`hash_bytes_excluding`, `hash_instructions_sysvar_excluding`, `hash_instructions_sysvar_excluding_ix_data`, `hash_instructions_sysvar_excluding_current_ix_data`) to `pina::introspection` for companion precompile checks and transaction-wide post-quantum digest binding.
