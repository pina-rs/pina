---
pina_cli: minor
pina_profile: minor
---

Add governance `BPFLoaderUpgradeable::Upgrade` proposal payload output (`upgrade_proposal`) to `pina deploy --buffer-only`, add `pina deploy --immutable` (`--final` authority revocation with publication verification), surface on-curve Ed25519 upgrade-authority and Ed25519-PoKoS seedless/MPC custody advisories in `pina verify` and `pina deploy`, and add post-build and `pina doctor` ELF inspection warning on unresolved dynamic `sol_*` syscall relocations under SBPF v3 (SIMD-0178).
