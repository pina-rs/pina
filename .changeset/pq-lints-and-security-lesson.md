---
pina_lints: minor
pina_cli: minor
---

Add `deny_closing_stateful_pq_account` and `warn_unversioned_ec_signature_verify` post-quantum security lints, extend `require_stack_height_for_sysvar_auth` to cover the new `pina::introspection` inspection and exclusion-hashing helpers, and add Security Lesson 13 (`security/13-quantum-key-exposure/`) covering stateful PQ leaf replay and off-curve authority readiness.
