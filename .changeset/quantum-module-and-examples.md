---
pina: minor
pina_cli: patch
pina_skill: minor
---

# Add opt-in quantum primitives and PQ vault example

Add strictly opt-in post-quantum primitives behind feature flags with zero overhead for non-quantum builds, plus flagship examples and updated documentation:

- **`pina`**: Add opt-in `pina::quantum` module behind the `quantum` feature and verifier sub-features (`quantum-winternitz`, `quantum-xmss`, `quantum-falcon`, `quantum-mldsa`) covering domain-separated identity commitments (`SignatureScheme`, `hash_identity`, `assert_identity_commitment`, `domain_digest`), `> 10 KiB` staged account allocation/growth (`CreateStagedProgramAccount`, `GrowStagedProgramAccount`, `aligned_subslice`/`aligned_subslice_mut`, `assert_staged_ready`), stateful OTS/XMSS monotonic leaf & non-closable guards, and `keccak_p1600`/`keccak_f1600`.
- **`examples/quantum_vault_program`**: Showcase Winternitz OTS, stateful 256-leaf XMSS, and stateless FIPS 204 ML-DSA-44 with staged `> 20 KiB` prepared verifying keys over Transaction v1, with generated clients and live Surfpool tests.
- **`examples/privacy_pool_program`**: Add host-only (`prover` feature) hybrid X25519 + NIST FIPS 203 ML-KEM-768 note encryption with zero SBF binary impact.
- **`pina_skill` & `pina_cli` docs**: Document Transaction v1 defaults, compact instructions, opt-in `quantum` features, and PDA upgrade authority / `--buffer-only` deployment workflows.
