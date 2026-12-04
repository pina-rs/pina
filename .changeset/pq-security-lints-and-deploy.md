---
pina: minor
pina_cli: minor
pina_lints: minor
pina_profile: minor
---

# Add stack-height guards, PDA deploy, and PQ lints

Prepare Pina's runtime introspection, profiler, deployment workflow, and static analysis for post-quantum smart accounts and larger cryptographic primitives:

- **`pina`**: Add `TRANSACTION_LEVEL_STACK_HEIGHT`, `get_stack_height()`, `is_top_level_instruction()`, `assert_top_level_instruction()`, and `assert_preceding_instruction_program_id()` to guard Instructions-sysvar authorization against CPI spoofing.
- **`pina_profile`**: Register `sol_keccak_p1600` (SIMD-0579) in `KNOWN_SYSCALLS` and add `known_syscall_base_cu()` modeling hash and Keccak-p1600 syscall base CU costs.
- **`pina_cli`**: Support bare base58 public key upgrade authorities (such as off-curve PDA multisigs) with `--buffer-only` staging (`solana program write-buffer` + `set-buffer-authority` handoff) and warn on mainnet/unknown targets when the upgrade authority is an on-curve Ed25519 key.
- **`pina_lints` & `pina_cli` catalog**: Add `require_stack_height_for_sysvar_auth`, `warn_large_zc_stack_copy`, and `warn_on_curve_signer_assumption` with UI tests and synchronized lint catalog/reference entries.
