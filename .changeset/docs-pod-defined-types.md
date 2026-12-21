---
pina: docs
pina_cli: docs
pina_macros: docs
pina_skill: docs
---

# Document `#[pod]` structs, unit enums, and migration rules

- Document reusable `#[pod]` fixed structs and unit enums across the framework book (`core-concepts.md`, `pinapod-safety-boundary.md`, `security-model.md`, `migrations/flow.md`, `migrations/abi-versioning.md`, `cli/migrations.md`), `mdt` templates, crate readmes, and the bundled `pina` agent skill.
- Cover fixed/compact view and `*Patch` usage (`&[TypeZc]` slices for compact `Vec<T, N>` tails), contiguous 0-based enum discriminants for Codama clients, generated CLI enum/JSON flags, published `#[pod]` immutability (`<Name>V2` evolution), and why compact tagged-union enums are intentionally omitted.
