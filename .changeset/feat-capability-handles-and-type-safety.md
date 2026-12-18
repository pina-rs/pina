---
pina: breaking
pina_cli: feat
pina_lints: fix
pina_macros: breaking
pina_skill: patch
---

# Capability handles, typestate token policies, and safety

- Add zero-cost, `#[repr(transparent)]`, `!Copy` capability handles (`ReadonlyAccount`, `WritableAccount`, `SignerAccount`, `WritableSignerAccount`, `ReadonlyAccounts`, `WritableAccounts`) with full `#[derive(Accounts)]`, `AccountsCursor`, `AccountInfoValidation`, `AsTokenAccount`, and Codama IDL signer/writable inference support.
- Make `CloseAccountWithRecipient::close_with_recipient` (and `CloseAccount`) zero account data bytes before closing by default, keeping an explicit raw `AccountView::close_without_zeroing` escape hatch, and add `ClosableAccount` / `NonClosableAccount` (`#[account(..., non_closable)]`) with compile-time-checked `close_account_typed<T: ClosableAccount>`.
- Add `TokenProgramHandle` and typestate `UncheckedTokenMintRef`, `UncheckedTokenAccountRef`, `UncheckedToken2022MintRef`, and `UncheckedToken2022AccountRef` (with `ATA_DEFAULT_EXTENSIONS`), requiring every Token-2022 load to declare an explicit extension policy (`assert_no_extensions`, `assert_ata_default_extensions`, `assert_extensions_allowed`, or `allow_any_extensions`) before reading fields.
- Seal `AccountsCursor::remaining_mut()` behind macro-only `__remaining_mut_unchecked()` / `__remaining_writable_unchecked()` and enforce the 5-word doc-comment rationale on `#[pina(remaining, distinct = false)]` directly inside `#[derive(Accounts)]`.
- Enforce account discriminator uniqueness on stable Rust via coherence (`__UniqueAccountSlot<__DiscSlot<WIDTH, VALUE>>`) emitted by `#[account]`.
- Add top-level-by-default `pina::introspection::InstructionsView` (`try_from_account` / `try_from_readonly` automatically enforce `assert_top_level_instruction()`, with explicit `*_allowing_cpi` opt-ins).
