---
pina: feat
pina_test: feat
pina_cli: feat
pina_cli_renderer: feat
pina_codama_renderer_cli: feat
---

# Adopt Transaction V1, Surfpool 1.8.0, and Ed25519

- Add opt-in `sha512` (SIMD-0512 `sol_sha512`) and strict `ed25519` (`sol_sha512` + `sol_curve_multiscalar_mul`) modules to `pina` with zero extra SBF dependencies and zero heap allocation.
- Upgrade pinned Surfpool to `v1.8.0`, activate SIMD-0512 (`s512oDwgx8hjMnaQjXfqqrZroVj4HvC6TkN3iSSWXCh`) by default in `pina_test`, and switch `pina_test`, `pina_cli` (`rehearse` and `explain`), and generated Rust and TypeScript CLI clients to Transaction V1 (SIMD-0385).
- Add off-chain Ed25519 batch approval instructions (`ProposalApproveSigned` in `multisig_program` and `ApproveDisclosureSigned` in `privacy_pool_program`) exercised over Transaction V1 against Surfpool 1.8.0.
