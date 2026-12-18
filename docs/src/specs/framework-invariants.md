# Framework Invariants

Spec cards for the core invariants defined in [Security Model](../security-model.md) and enforced across `crates/pina`.

---

## `SPEC-AUTH-01` — Account Guards Succeed If and Only If Their Predicate Holds

- **Code surface:** `AccountInfoValidation` in `crates/pina/src/impls.rs` (`assert_signer`, `assert_writable`, `assert_executable`, `assert_empty`, `assert_not_empty`, `assert_data_len`, `assert_address`, `assert_addresses`, `assert_owner`, `assert_owners`, `assert_program`, `assert_sysvar`).
- **Preconditions:** Valid `AccountView` pointing to a live `RuntimeAccount` header.
- **Guarantees:**
  - `assert_signer` returns `Ok` iff `account.is_signer()`, else `Err(MissingRequiredSignature)`.
  - `assert_writable` returns `Ok` iff `account.is_writable()`, else `Err(InvalidAccountData)`.
  - `assert_executable` returns `Ok` iff `account.executable()`, else `Err(InvalidAccountData)`.
  - `assert_empty` returns `Ok` iff `account.data_len() == 0`, else `Err(AccountAlreadyInitialized)`.
  - `assert_not_empty` returns `Ok` iff `account.data_len() != 0`, else `Err(UninitializedAccount)`.
  - `assert_data_len(len)` returns `Ok` iff `account.data_len() == len`, else `Err(InvalidAccountData)`.
  - `assert_address(a)` / `assert_addresses(list)` return `Ok` iff the account address matches, else `Err(InvalidAccountData)`.
  - `assert_owner(o)` / `assert_owners(list)` return `Ok` iff the account owner matches, else `Err(InvalidAccountOwner)`.
  - `assert_program(id)` returns `Ok` iff `address == id && executable`, else `Err(InvalidAccountData)`.
  - `assert_sysvar(id)` returns `Ok` iff `owner == SYSVAR_ID && address == id` (checking owner first).
  - No guard mutates lamports, owner, flags, or account data bytes.
- **Verification matrix:**
  - Kani: `quick_guard_*` iff harnesses in `crates/pina/src/verification/guards.rs`
  - Unit & adversarial tests: `crates/pina/tests/integration.rs`, `crates/pina/tests/adversarial_invariants.rs`
  - Security lints & types: `pina_lints` (`require_program_check_before_cpi`, `require_sysvar_assert_before_sysvar_use`) and `WritableAccount` capability handles
- **TCB / assumed:** Pinocchio `RuntimeAccount` header layout populated by the Solana loader.

---

## `SPEC-TYPE-01` — Typed Account Loaders Gate Every View on Owner, Size, Discriminator, Migration Envelope, and Content

- **Code surface:** `AsAccount::as_account`, `AsAccount::as_account_mut`, `AccountInfoValidation::assert_type`, `PinaAccount::try_from_bytes`, `PinaAccount::try_from_bytes_mut`, and `PinaValidate` in `crates/pina/src/impls.rs` and `crates/pina/src/traits.rs`.
- **Guarantees:**
  - `as_account::<T>(program_id)` and `as_account_mut::<T>(program_id)` check owner, exact fixed byte size (`size_of::<T::Zc>()`), borrow exclusivity, discriminator bytes, current migration envelope, `PinaPodFixed` structural validity, and (under `validation`) `PinaValidate::validate` before returning a guard-backed `Ref` / `RefMut`.
  - Any wrong length, wrong discriminator, invalid boolean/option/UTF-8/vector/enum payload, or violated `#[pina(validate(...))]` rule returns `Err(...)`.
  - A failed mutable borrow or failed validation leaves account bytes completely unchanged.
- **Verification matrix:**
  - Kani: `crates/pina/src/verification/zero_copy.rs`, `crates/pina/src/verification/compact.rs`, and `pinapod` Kani proofs
  - Miri: `crates/pina/tests/miri_loader_guards.rs`, `crates/pina/tests/schema_boundary.rs`
  - Fuzz: `crates/pina_fuzz/fuzz/fuzz_targets/account_deserialize.rs`
  - Security lints & compile-time checks: `deny_unused_account_borrow_guards`, `deny_account_borrows_across_cpi`, `UniqueAccountSlot` coherence check, `clippy::disallowed_methods` on `bytemuck::*`, and `pina_cli` cross-width discriminator collision checks
- **TCB / assumed:** Rust compiler + `pinapod` macro codegen; post-mutation application invariants remain the caller's responsibility until re-validated.

---

## `SPEC-PDA-01` — PDA Seed Bounds, Stored-Bump Verification, and Canonical Derivation

- **Code surface:** `create_program_address`, `try_find_program_address`, `is_derived_address`, and `hashes_to_program_address` in `crates/pina/src/pda.rs` and `crates/pina/src/pda_sbf.rs`.
- **Guarantees:**
  - Every seed-derivation path rejects `seeds.len() > MAX_SEEDS` (or `>= MAX_SEEDS` when appending a bump) and any seed with `seed.len() > MAX_SEED_LEN` before hashing. These checks enforce the Solana runtime's seed-count and per-seed length limits (preventing oversized `> 32`-byte seeds from hashing like multi-seed partitions), while preventing collisions between different valid `<= 32`-byte seed partitions requires fixed-length boundaries or unambiguous seed namespaces.
  - `is_derived_address` hashes the exact `[seeds..., bump, program_id, "ProgramDerivedAddress"]` preimage; when paired with a program-owned, validated account created via `invoke_signed`, an off-curve address is guaranteed by the runtime.
  - `load_checked_pda*` / `assert_canonical_bump` / `CreateProgramAccount` additionally search `255..=1` and check off-curve status so noncanonical shadow PDAs are rejected.
- **Verification matrix:**
  - Kani: `quick_pda_*` seed-limit harnesses in `crates/pina/src/verification/guards.rs`
  - Unit & adversarial tests: `crates/pina/tests/pda_functions.rs`, `crates/pina/tests/pda_macro.rs`, `crates/pina/tests/adversarial_pda_and_rent.rs`
  - Security lints & CLI validation: `require_canonical_bump_before_pda_write` and `pina_cli` IDL discriminator/seed validation
  - Surfpool runtime test: `examples/counter_program` on-curve bump rejection test
- **TCB / assumed:** SHA-256 collision resistance (`sol_sha256` / `solana-sha256-hasher`) and Ed25519 curve validation (`sol_curve_validate_point` / `is_on_curve_const`).

---

## `SPEC-VAL-01` — Direct Lamport Transfers Conserve Total Value Without Mutation on Failure

- **Code surface:** `LamportTransfer::send_owned`, `send_lamports_after_owner_check`, and `checked_send_balances` in `crates/pina/src/impls.rs`.
- **Guarantees:**
  - `send_owned(&program_id, amount, recipient)` routes directly through `checked_send_balances` (no separate test-only arithmetic path).
  - Succeeds **iff** `sender.owned_by(program_id)`, `sender.is_writable()`, `recipient.is_writable()`, `sender.address() != recipient.address()`, `sender.lamports() >= amount`, and `recipient.lamports().checked_add(amount).is_some()`.
  - On `Ok(())`:
    - `sender_after == sender_before - amount`
    - `recipient_after == recipient_before + amount`
    - `u128::from(sender_after) + u128::from(recipient_after) == u128::from(sender_before) + u128::from(recipient_before)`
  - On any `Err(_)`: both accounts retain their exact initial lamport balances.
- **Verification matrix:**
  - Kani: `quick_checked_send_conserves_lamports_or_rejects_without_a_result`, `quick_direct_self_transfer_is_rejected_without_mutation`, and `quick_send_owned_enforces_preconditions_and_conserves_lamports` in `crates/pina/src/verification.rs` and `crates/pina/src/verification/guards.rs`
  - Unit & adversarial tests: `crates/pina/tests/adversarial_invariants.rs`, `crates/pina/tests/integration.rs`
- **TCB / assumed:** Runtime deduplication guarantees two distinct `AccountView`s with equal addresses alias the same `RuntimeAccount` on SBF; host tests compare addresses directly.

---

## `SPEC-CLOSE-01` — Account Closure Conserves Lamports and Zeroes Data by Default

- **Code surface:** `CloseAccountWithRecipient::close_with_recipient`, `CloseAccountWithRecipient::close_account_zeroed`, `CloseAccountWithRecipient::close_without_zeroing`, `checked_close_recipient_balance`, and `checked_close_balance` in `crates/pina/src/impls.rs`.
- **Guarantees:**
  - Both helpers succeed **iff** `account.is_writable()`, `account.owned_by(program_id)`, `recipient.is_writable()`, `account.address() != recipient.address()`, `recipient.lamports().checked_add(account.lamports()).is_some()`, and `account` has no active borrow preventing closure.
  - On `Ok(())`:
    - `account.lamports() == 0`
    - `account.data_len() == 0`
    - `u128::from(recipient_after) == u128::from(account_before) + u128::from(recipient_before)`
    - For `close_with_recipient` and `close_account_zeroed`, every byte of the source account's data buffer is overwritten with `0` before the account handle is closed.
  - On any `Err(_)`: neither lamport balance nor data bytes are modified.
- **Verification matrix:**
  - Kani: `quick_checked_close_conserves_lamports_or_rejects_overflow`, `quick_close_to_self_is_rejected_without_mutation`, `quick_close_with_recipient_enforces_preconditions_and_conserves_lamports`, and `quick_close_account_zeroed_enforces_preconditions_conserves_lamports_and_zeroes_data`
  - Unit & adversarial tests: `crates/pina/tests/adversarial_invariants.rs`, `crates/pina/tests/integration.rs`
  - Compile-time guarantees: `close_with_recipient` zeroes by default; `NonClosableAccount` prevents closing stateful PQ accounts; `WritableAccount` enforces writability
- **TCB / assumed:** Pinocchio `AccountView::close()` zeroing runtime metadata (lamports, data length, owner reassignment to System Program).

---

## `SPEC-TOKEN-01` — Post-CPI Token Balance Reconciliation: Exact Debits and Bounded Credits

- **Code surface:** `pina::token::verified::reconcile_debit` and `pina::token::verified::reconcile_credit_at_most` in `crates/pina/src/token.rs`.
- **Guarantees:**
  - `reconcile_debit(before, after, amount)` enforces exact source debits: it returns `Ok(())` **iff** `amount > 0 && before >= after && (before - after) == amount`, rejecting zero moves, balance increases, shortfalls, and surpluses with `Err(PinaProgramError::UnverifiedTransfer)`.
  - `reconcile_credit_at_most(before, after, amount)` enforces bounded destination credits (accommodating Token-2022 transfer fees/hooks): it returns `Ok(())` **iff** `amount > 0 && after > before && (after - before) <= amount`, accepting any positive credit up to `amount` while rejecting zero moves, debits, and excess credits with `Err(PinaProgramError::UnverifiedTransfer)`.
- **Verification matrix:**
  - Kani: `quick_reconcile_debit_iff_exact_nonzero_debit` and `quick_reconcile_credit_at_most_iff_bounded_nonzero_credit` in `crates/pina/src/verification/guards.rs`
  - Unit tests: `crates/pina/tests/verified_transfer.rs`
  - Security lint: `require_post_cpi_balance_reload`
- **TCB / assumed:** Caller reads `before` immediately before the CPI and reloads `after` from the validated token account immediately after the CPI.

---

## `SPEC-ABI-01` — Discriminator and Migration-Envelope Classification

- **Code surface:** `IntoDiscriminator`, `HasDiscriminator`, `HasMigrationVersion`, `MigrationVersion`, and `StoredVersion` in `crates/pina/src/traits.rs` and `crates/pina/src/migration.rs`.
- **Guarantees:**
  - Every `u8`/`u16`/`u32`/`u64` discriminator round-trips little-endian bytes, rejects every slice shorter than `Self::BYTES` with `InvalidInstructionData`, and `matches_discriminator` agrees with `discriminator_from_bytes == Ok(self)`.
  - `inspect_migration_version` classifies stored version bytes strictly according to numeric order (`Less => Stale`, `Equal => Current`, `Greater => Future`).
- **Verification matrix:**
  - Kani: `quick_discriminator_*` and `quick_migration_*` in `crates/pina/src/verification.rs`
  - Property & fuzz tests: `crates/pina/tests/fuzz_discriminator.rs`, `crates/pina_fuzz/fuzz/fuzz_targets/parse_instruction.rs`, `crates/pina_fuzz/fuzz/fuzz_targets/migration_decode.rs`
  - CLI gate: `pina migrations check`
- **TCB / assumed:** Checked-in `migrations/manifest.json` accurately records published wire formats.
