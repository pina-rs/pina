---
pina_cli: minor
---

#### Add versioned verification schemas and build-time audit

Add `pina verify schema` with embedded Draft 2020-12 JSON Schemas and strict `SemVer` fail-closed major compatibility for `verdict` (`1.0.0`), `build-record` (`2.0.0`), `toolchain-catalog` (`1.0.0`), and `build-audit` (`1.0.0`). Add `pina verify audit-build` to statically inventory `build.rs` scripts (with SHA-256 digests), `proc-macro` crates, non-registry dependencies, and workspace `[patch]` overrides without executing any build code.
