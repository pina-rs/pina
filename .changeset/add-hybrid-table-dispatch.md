---
pina: feat
pina_macros: feat
pina_cli: patch
---

# Add hybrid table-driven instruction dispatch

- Add `dispatch = "auto" | "inline" | "table"` to `#[discriminator(entrypoint, ...)]` (default `"auto"`, switching from inline match arms to `.rodata` table-driven dispatch above 20 routes while keeping `<= 20`-route programs byte-identical), and accept `dispatch` in `pina_cli`'s discriminator parser for IDL generation and `pina build`.
- Add per-variant `#[pina(hot)]` (up to 4 hot variants in table mode) to emit direct inline fast-path arms ahead of table lookup, with compile-time validation on duplicates, unknown options, non-entrypoint enums, and `> 4` hot variants.
- Extend `__AliasLayout` with `signer_mask` for `SignerAccount` / `WritableSignerAccount` capability handles (including nested `#[derive(Accounts)]` shifting, excluding `#[pina(validate(signer))]` to preserve custom errors) and add `AccountsCursor::from_table_prechecked` to eliminate redundant writability and signer checks inside table thunks.
- Share one 32-byte `.rodata` `DirectRouteDesc` table (contiguous/dense `O(1)`, sparse sorted `O(log N)`, and sparse unsorted `O(N)` across `u8`/`u16`/`u32`/`u64`) and sealed `TableDispatchContext` thunks across `dispatch_entrypoint!`, `dispatch_entrypoint_legacy!`, and `nostd_entrypoint!`.
