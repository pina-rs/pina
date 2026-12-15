---
pina_abi: fix
pina_profile: fix
pina_cli: fix
pina_lints: fix
---

Speed up profiling, ABI consts, CLI commands, and lints

- Replace linear syscall lookup, redundant ELF/DWARF reparses, and quadratic call-chain expansion in `pina_profile` with compile-time sorted lookup tables, single-pass ELF loading, binary-searched DWARF scopes/units, cached line tables, and borrowed trace aggregation.
- Lower `pina_abi` schema constant expressions into owned AST nodes once instead of stringifying and reparsing with `syn` on every fixpoint iteration.
- Avoid double project discovery and double Rust AST parsing in `pina idl` and `pina spec`, avoid re-reading transition files during migration verification, bypass Clap for `pina verify schema` and `pina verify toolchains`, and recognize all fresh-bump and rent-prefetched PDA creation builder methods.
- Cache per-body `FunctionFacts` and per-`DefId` path strings across late lint passes in `pina_lints`.
