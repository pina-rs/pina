---
pina_cli: minor
---

#### Add release verification primitives and slim CLI serde

- Add `pina_cli::migrations::finalize_pending_publication_for_target` so callers can promote a pending publication only when its cluster, RPC label, and environment match the target being finalized, and allow attaching a real `buffer_address` onto a matching `buffer_address = None` pending reservation.
- Add `pina_cli::deploy::buffer_authority_handoff_command` and an atomic finalized-commitment program loader helper for release verification.
- Add `to_json_pretty` helpers on `BuildTimeAuditReport`, `RehearsalReport`, `TrustVerdict`, `DeploymentPlan`, and `RehearsedDeploymentPlan`, and eliminate duplicate `FlatMapSerializer`, `CompactFormatter`, and `SliceRead` monomorphizations across `pina_cli`.
