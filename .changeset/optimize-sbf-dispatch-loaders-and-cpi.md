---
pina: fix
pina_macros: fix
---

# Optimize SBF PDA loaders, token loaders, and Keccak

- Fuse stored-bump PDA verification and account loading via `__load_pda_inlined` / `__load_pda_mut_inlined`, preserving verified owner, size, and writability assumptions across `is_derived_address`.
- Optimize Token-2022 mint/account loaders and outline cold ATA mismatch logging.
- Unroll `keccak_p1600` to reduce SBF compute units and binary size across post-quantum programs.
