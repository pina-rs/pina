---
pina: feat
pina_macros: feat
---

# Add `#[pod]` for reusable nested structs and unit enums

- Add the `#[pod]` attribute macro in `pina_macros` (re-exported by `pina`) for defining reusable alignment-1 fixed structs and explicit-discriminant unit enums (`#[repr(u8 | u16 | u32 | u64)]`, defaulting to `u8`) that embed directly inside `#[account]`, `#[instruction]`, `#[event]`, and other `#[pod]` structs.
- Generate `From<T> for TZc` on `#[pod]` structs so native struct values compose ergonomics-first with `.into()`, `PodVec::try_push`, and compact `*Patch` builders (`Option<T>` and `[T; N]` included) under `#![forbid(unsafe_code)]`.
- Enforce compile-time auditing via `#[doc(hidden)] pina::__PinaPodType` so raw `#[derive(PinaPod)]` items, manual `ZcField` implementations (including inside `Vec<T, N>`), and nested `#[account]` structs remain rejected with an actionable diagnostic pointing to `#[pod]`.
