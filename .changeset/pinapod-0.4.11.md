---
# The workspace manifest and lock files the dependency bump edits release
# with the `core` group alongside `pina` itself, so the one entry covers both.
pina: fix
---

# Upgrade pinapod to 0.4.11

Bump the workspace `pinapod` dependency from 0.4.10 to 0.4.11 and refresh the root, `pina_fuzz`, `pina_fuzz/fuzz`, and framework-comparison lock files.

`validate_storage_len` now derives the compact tail length with wrapping arithmetic and rejects a layout whose `MAX_SIZE` is below its `MIN_SIZE` instead of subtracting past zero, so an adversarial or buggy layout reports `InvalidLength` rather than wrapping. The derive emits a single-pass `validate_with_len` (and a matching `preflight_lens` for patches) that returns the encoded length it validated, replacing the second header decode that `current_encoded_len` performed. The generated internal helper traits are named `__PinaPodRefInternal` and `__PinaPodPatchInternal`, so a schema field called `preflight_lens` or `validate_with_len` can no longer collide with them, and the unchecked writer constructor became `new_unchecked_with_len` so a writer cannot re-derive a length it was already given.

The hot validation, commit, and accessor methods are now `#[inline]`/`#[inline(always)]`, and commit copies staged edits with `copy_nonoverlapping` and zeroes only the retired tail. No wire format, feature set, or public Pina API changes: the only source-visible difference is the refreshed `tests/expand/pda.expanded.rs`, which shows the new generated shape. Generated validation does one pass instead of two, so CI's compute-unit benchmarks measure the actual cost of the release rather than reporting a stale baseline.
