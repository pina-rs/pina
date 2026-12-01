---
pina_profile: minor
pina_cli: minor
---

# Export logical PC traces for sBPF bytecode verifiers

- Add `LogicalPcMap`, `logical_pcs`, and `format_pcs` to `pina_profile::trace` to convert raw Mollusk 8-byte slot PCs into logical instruction indices (collapsing two-slot `lddw` instructions) and emit `.pcs` trace files.
- Add `--export-pcs <DIR>` to `pina profile trace`, writing `<program>_<path>.pcs` files and a versioned `manifest.json` compatible with external sBPF v3 bytecode verifiers such as `qedsvm`.
- Add `scripts/verify-bytecode-proofs.ts`, Mollusk register-tracing tests for `transfer_sol_program`, and Spec Card documentation for verified Lean 4 sBPF v3 bytecode proofs on `transfer_sol_program::DirectTransfer` and `prop_amm_program::{Update, RotateAuthority}`.
