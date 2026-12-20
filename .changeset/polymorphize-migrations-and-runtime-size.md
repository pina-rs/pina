---
pina: feat
pina_macros: feat
---

# Polymorphize migrations and lift v0-only out of resize

- Replace per-account generic migration executor instantiations with a zero-`unsafe`, callback-inverted `MigrateVtable` shared across both the reserved `Migrate` instruction (`process_migrate`) and inline `MigrateAccount::invoke*` calls.
- Emit a zero-resize v0-only migration verifier (`__validate_migrate_request_v0`) when every migratable account is at version `0`, preserving the `Migrate` wire and client contract while dead-code-eliminating `Rent::get`, `SystemTransfer`, `AccountView::resize`, and the multi-step executor, and lifting v0-only programs out of the `account-resize` feature requirement.
- Deduplicate the SBF ATA derivation kernel (`sbf_derive_ata_raw`) and extract a non-generic Token-2022 extension allowlist check (`extensions_in_allowlist`).
