---
pina_abi: breaking
pina_macros: feat
---

# Support `DefinedTypeSchema::Struct` in ABI manifests

- Add `DefinedTypeSchema::Struct` to `pina_abi` so reusable `#[pod]` structs are recorded in `manifest.definedTypes`, validated with cycle detection, nesting depth bounds, and memoized fixed-size calculation, and folded transitively into `DataSchema::sha256_with_defined` with canonical `wire_type` field normalization.
- Guard automatic zero-fill migration planning (`plan_automatic_transition` and `collapse_automatic_chain`) with `WireType::allows_zero_bytes` so adding a non-zero-based `#[pod]` enum directly, inside a `#[pod]` struct, or inside a non-empty array fails closed to a manual transition instead of zero-filling invalid account bytes.
- Regenerate Draft 2020-12 `manifest.schema.json` artifacts for `abiVersion` `"0.22"` and add migration macro expansion coverage for nested `#[pod]` structs and enums.
