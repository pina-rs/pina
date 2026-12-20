---
pina: patch
pina_abi: patch
pina_cli: patch
pina_cli_npm: patch
pina_lints: patch
pina_macros: patch
pina_skill: patch
---

# Revamp docs, skills, CLI help, and pina init scaffold

- Upgrade `pina init` to scaffold `#[discriminator(entrypoint)]`, `dispatch_entrypoint!`, `SignerAccount<'a>`, `solana = "4.4.2"`, and updated `clippy.toml` sysvar guidance.
- Refresh all mdBook guides, tutorials, CLI docs, CLI help snapshots, `mdt` templates, landing page, READMEs, crate rustdocs, and bundled agent skills (`packages/pina__skill` / `crates/pina_cli/skill`) to teach capability handles, typestate Token-2022 extension policies, default-zeroing typed account close, top-level-by-default `InstructionsView`, 7 MIR/HIR compiler security lints + `clippy.toml` defaults, ABI `0.22` synthesized transitions, native Rust PMP `pina idl`, and the 4-stage `pina release` workflow as a clean v1 baseline.
- Refresh `evals/pina-skill/` fixtures and scenarios for ABI `0.22` and current CLI behavior.
