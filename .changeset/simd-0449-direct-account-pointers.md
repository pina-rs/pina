---
pina: feat
pina_macros: feat
pina_cli: feat
pina_test: feat
---

# Adopt SIMD-0449 direct pointers and Surfpool v1.8.0

Switch Pina's default entrypoint macros (`nostd_entrypoint!`, `nostd_entrypoint_alloc!`, and `dispatch_entrypoint!`) to consume the SIMD-0321 `r2` instruction-data pointer and the SIMD-0449 trailing account-pointer table (`ptr9umikaeAS7ZBBp2fsfRhie16F1V2jCKA2y6gXNAK`), eliminating serialized account-record walking and stack account arrays across all examples and newly initialized projects, while providing legacy fallbacks (`nostd_entrypoint_legacy!`, `nostd_entrypoint_alloc_legacy!`, and `dispatch_entrypoint_legacy!`) for pre-SIMD-0449 runtimes.

- `nostd_entrypoint!` and `nostd_entrypoint_alloc!` slice `&mut [AccountView]` directly from the aligned pointer table after `program_id` (peeling the common 1–2 account `RuntimeAccount::padding` initialization when `account-resize` is enabled, and keeping the 2-argument `(process, max)` form accepted for source compatibility), freeing up to 2,040 bytes of SBF stack space compared with the legacy 255-slot array.
- `#[discriminator(entrypoint)]` generates `__dispatch_direct` backing `dispatch_entrypoint!`, with specialized `SLOTS == 0` / `SLOTS == 1` fast paths, hoisted `ResolvedDirectInput` for multi-route routers, fused inline resize + writability/monotonicity validation for `SLOTS <= 4` (or `!account-resize`), and `scan_direct_dup_flags` separating read-only duplicates from writable duplicates so omitted optional-account sentinels stay on the linear fast path while preserving exact writability-before-duplicate and account-count error precedence.
- Add `nostd_entrypoint_legacy!`, `nostd_entrypoint_alloc_legacy!`, and `dispatch_entrypoint_legacy!` preserving the pre-SIMD-0449 record-walking entrypoints for programs targeting runtimes where SIMD-0449 is inactive.
- Update Surfpool to `v1.8.0` across `devenv.lock`, `pina_test`, `pina_cli`, CI tool installation, and Surfpool test harnesses, automatically enabling `--feature ptr9umikaeAS7ZBBp2fsfRhie16F1V2jCKA2y6gXNAK` across Surfpool runs (`pina_test`, `pina dev`, `pina rehearse`, and JS/TS Surfpool suites) and configuring ephemeral `--tpu-quic-port 0` on Surfpool 1.8+ forks.
- Add unit, property, 3-way adversarial aliasing parity, Miri Tree Borrows, Kani bit-precise equivalence proofs, and Mollusk SBPF v3 integration tests covering all six default and legacy entrypoint macros.
