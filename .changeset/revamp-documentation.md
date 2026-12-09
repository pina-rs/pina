---
pina: docs
pina_abi: docs
pina_cli: docs
pina_cli_renderer: docs
pina_codama_renderer: docs
pina_cpi_renderer: docs
pina_lints: docs
pina_macros: docs
pina_profile: docs
pina_sdk_ids: docs
pina_test: docs
pina_codama_renderer_cli: docs
pina_codama_renderer_cpi: docs
pina_cli_npm: docs
pina_skill: docs
---

# Revamp documentation, MDT templates, skill, and website

- Consolidate crate READMEs, module docs, CLI bundled docs, lint reference, and book chapters onto single-source MDT templates (`templates/crates.t.md`, `templates/lints.t.md`, `templates/pina-overview.t.md`).
- Refresh `@pina-rs/skill` and `pina skill` topics (`SKILL.md` and all five references) plus `pina --help` so coding agents have complete coverage with or without the standalone skill package.
- Remove version-to-version upgrade prose and historical scratch docs; align tutorials, examples, security guide, root `readme.md`, and `pina.rs` landing/book pages with the current codebase.
- Refresh yanked and advisory-flagged lockfile entries (`serde` 1.0.230, `ark-crypto-primitives` 0.5.1, `rustix` 1.1.6).
