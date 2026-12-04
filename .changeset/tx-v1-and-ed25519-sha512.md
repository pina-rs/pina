---
pina: feat
pina_test: feat
pina_cli: feat
---

# Add SIMD-0512 SHA-512, Ed25519, and CLI V1 Support

- Add opt-in `sha512` (SIMD-0512 `sol_sha512`) and strict `ed25519` (`sol_sha512` + `sol_curve_multiscalar_mul`) modules to `pina` with zero extra SBF dependencies and zero heap allocation.
- Activate SIMD-0512 (`s512oDwgx8hjMnaQjXfqqrZroVj4HvC6TkN3iSSWXCh`) by default in `pina_test`, `pina dev`, and `pina rehearse`, and add Transaction V1 (SIMD-0385) decoding and RPC support to `pina rehearse` and `pina explain`.
- Add off-chain Ed25519 batch approval instructions (`ProposalApproveSigned` in `multisig_program` and `ApproveDisclosureSigned` in `privacy_pool_program`) exercised over Transaction V1 against Surfpool 1.8.0.
