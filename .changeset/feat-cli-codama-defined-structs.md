---
pina_cli: breaking
pina_codama_renderer: feat
pina_cpi_renderer: fix
---

# Support `#[pod]` structs and enums in CLI and renderers

- Extract `#[pod]` structs (`ProgramIr::pinapod_structs`) and `#[pod]` unit enums (defaulting `#[repr(u8)]` when omitted) across top-level and inline non-`#[cfg(test)]` modules, validating uniqueness, enum/struct name disjointness, and acyclic defined-type graphs.
- Lower `#[pod]` structs to Codama `definedTypeNode` structs (`StructTypeNode`), fix compact inline header offset computation for `#[pod]` structs and unit enums via `pina_abi::fixed_type_size_with_defined`, and wrap `TypeNode::Link` items inside fixed arrays `[T; N]` with `FixedSizeTypeNode` so container sizing works across all renderers.
- Derive `Clone, Copy, Debug, PartialEq, pina::PinaPod` on rendered defined structs in `pina_codama_renderer`, and fix `pina_cpi_renderer` `plan_fixed_size` to preserve `definedTypeLinkNode` Rust type names when a struct or enum link is wrapped in `FixedSizeTypeNode`.
- Propagate `#[pod]` structs through `pina spec` layout offsets, `pina rehearse` account catalogs, and `pina migrations` transitive defined-type retention and fail-closed frozen defined-type mutation checks (guiding authors to introduce a new `#[pod]` type such as `<Name>V2` rather than mutating published types in place).
- Extend Dart client hardening (`PinaPodStructLayout`, `PinaPodArrayLayout`, and `types/*.dart` hardening) and Dart event decoder generation (`../types/*.dart` imports and sizes) for `#[pod]` structs and enums while keeping existing generated clients without composite layouts unchanged.
