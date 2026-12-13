---
pina: fix
pina_macros: fix
---

# Optimize SBF dispatch, loaders, and PDA checks

- Emit balanced unsigned binary-split dispatch trees for dense zero-based instruction discriminators (`4..=8` routes) in `#[discriminator(entrypoint)]`, eliminating dead leaf branches and hoisted error paths while preserving jump-table codegen for larger routers.
- Fuse PDA verification and account loading via `__load_pda_inlined` / `__load_pda_mut_inlined`, route `close_with_recipient` and `close_account_zeroed` through a shared post-check helper, optimize Token-2022 owner checks and account loaders, and deduplicate ATA state validation.
- Add `sbf_verify_pda_prefix8_addr_u64` for `[prefix8, addr, u64_le]` PDA verification and fully unroll `keccak_p1600` to reduce SBF compute units and binary size.
