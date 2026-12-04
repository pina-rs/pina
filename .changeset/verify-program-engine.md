---
pina_cli: minor
---

#### Add multidimensional `pina verify program` engine

Add `pina verify program` to independently evaluate bytecode, upgrade authority, on-chain and external provenance, decoupled toolchain pins, static build-time attack surface, and hermetic reproducibility. Emits strict `SemVer` `verdict.v1` JSON with Pina-free reproduction steps and optional Ed25519 DSSE-signed SLSA v1.0 Verification Summary Attestations (`--emit-vsa` / `--sign-vsa`).
