---
pina: none
---

# Add entrypoint Kani proofs and stateful property tests

Add LEMMA-style `entrypoint_checks` Kani harnesses in `crates/pina/src/verification/entrypoint.rs` proving end-to-end instruction dispatch, account validation, checked state updates, lamport conservation, and zeroed close across symbolic inputs.

Add stateful property-based tests in `crates/pina/tests/prop_stateful.rs` covering multi-step lamport transfer/close sequences, `token::verified` reconciliation, and declarative validation lifecycles. Verification-only; no runtime behavior or version bump.
