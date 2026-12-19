---
pina_cli: feat
pina_skill: patch
---

# Add content-addressed 4-stage pina release CLI workflow

- Add the 4-stage content-addressed `pina release` lifecycle (`prepare`, `rehearse`, `ship`, `finalize`) pinning `<library>-<elf-sha256>.so`, `<library>-<elf-sha256>.json`, `idl.json`, `manifest.snapshot.json`, and `compute-units.json` by SHA-256, with fail-closed tamper detection, `squads-bundle.json` multisig export, and on-chain `ProgramData` hash verification before committing frozen receipts.
- Deduplicate `syn::visit::Visit` AST traversal (`SharedAstVisitor`) and JSON value parsers for verified build records, build-time audits, and explained transactions to keep CLI binary size down.
- Document `[environments.<name>]`, `[release]`, `pina release`, and updated `pina deploy` options across the mdBook guide, CLI help snapshots, and bundled Pina agent skills.
