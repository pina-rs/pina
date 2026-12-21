---
pina_cli: docs
pina_cli_renderer: fix
pina_codama_renderer: fix
pina_cpi_renderer: fix
pina_skill: docs
---

# Add `pod_types_program` example and renderer Clippy fixes

- Add the `examples/pod_types_program` workspace example demonstrating reusable `#[pod]` structs and unit enums across fixed PDAs (`Option<T>`, `[T; N]`, nested `#[pod]` structs), compact PDAs (`String<N>` and `Vec<T, N>` tails resized via `UpdateResizableAccount`), fixed and compact instructions, events, ABI migrations, deterministic Surfpool tests, and all 7 generated client/CLI families.
- Fix `pina_codama_renderer` to emit `.map(::core::convert::Into::into)` instead of a redundant closure on direct fixed-array `From<T> for TZc` conversions.
- Fix `pina_cpi_renderer` to gate `use pina::Address;` on actual usage in generated `types/` modules and rebind planned `self_value` placeholders cleanly without redundant parenthesized borrows, dereferences, or slicing.
- Fix `pina_cli_renderer` to drop the duplicate `#![allow(dead_code)]` in `types.rs`, pass `crate::types::defined_*_json` function items directly to `.map(...)`, and bind `&str` flag labels cleanly without `&format!(...)` inside `format!`.
- Reference `examples/pod_types_program` and clarify `#[pod]` / migration testing ergonomics in the framework docs and bundled Pina agent skill.
