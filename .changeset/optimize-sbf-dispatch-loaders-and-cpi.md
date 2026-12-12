---
pina: fix
pina_macros: fix
---

# Optimize SBF dispatch, loaders, and CPI helpers

- Emit balanced unsigned binary-split dispatch trees for dense zero-based instruction discriminators (`N >= 4`) in `#[discriminator(entrypoint)]`, eliminating dead leaf branches and hoisted error paths.
- Fuse PDA verification and account loading via `__load_pda_inlined` / `__load_pda_mut_inlined`, route `close_with_recipient` and `close_account_zeroed` through a shared post-check helper using `sol_memset_` directly on SBF, inline `assert_owner` / Token-2022 loaders, and deduplicate ATA state checks.
- Share `invoke_system_cpi` / `invoke_system_create_account` / `invoke_system_transfer` across system CPI builders and split `validate_exact_direct_cold_fallback` out of the direct entrypoint hot path while propagating prechecked writability and discriminator assumptions.
- Add specialized SBF SHA-256 PDA verification helpers (`sbf_sha256_verify_3_inline`, `sbf_verify_pda_prefix8_addr_u64`) and fully unroll `keccak_p1600`.
