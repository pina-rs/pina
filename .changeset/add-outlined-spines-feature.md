---
pina: feat
pina_macros: patch
---

# Add opt-in outlined-spines feature for SBF size

- Add the opt-in `outlined-spines` Cargo feature on `pina` (disabled by default, with zero binary or CU impact when off) and add `build:pina:outlined-spines-only` to the `devenv.nix` feature matrix.
- Erase const seed-capacity and generic `<P, T, F>` parameters in `cpi.rs` (`allocate_account_outlined`, `allocate_and_initialize_outlined`, `CompactInitOps`, `CompactUpdateOps`, `realloc_compact_account_outlined`, `invoke_cpi_handles_outlined`, and outlined system/realloc helpers).
- Add non-generic `#[inline(never)]` account-loader, lamport-transfer, and account-closure spines in `impls.rs` (`borrow_account_bytes_outlined`, `borrow_account_bytes_mut_outlined`, `borrow_owned_bytes_outlined`, `update_compact_bytes_outlined`, `close_with_recipient_outlined`, `close_account_typed_outlined`, `send_owned_outlined`, and `invalid_fixed_account_size_outlined`).
- Route SBF `is_derived_address` through one shared `is_derived_address_outlined` kernel and outline `sbf_derive_ata_raw` when `outlined-spines` is enabled.
- Delegate `#[pda]`'s `load_checked_pda`, `load_checked_pda_mut`, `with_stored_bump_pda`, and `with_checked_pda` to `#[doc(hidden)]` helpers in `pina` without emitting consumer `#[cfg]` tokens.
