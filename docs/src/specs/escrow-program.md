# Escrow Program Spec Card

Spec card for [`examples/escrow_program`](https://github.com/pina-rs/pina/tree/main/examples/escrow_program).

- **Program ID:** `4ibrEMW5F6hKnkW4jVedswYv6H6VtwPN6ar6dvXDN1nT`
- **Entrypoint:** `dispatch_entrypoint!(EscrowInstruction)` (`#[discriminator(entrypoint)]`)
- **Accepted token programs:** `token::ID` and `token_2022::ID` (with **no** Token-2022 extensions permitted on either mint).
- **PDA seeds (`EscrowState`):** `[b"escrow", maker.as_ref(), seed.to_le_bytes().as_ref()]`, stored bump in `EscrowState.bump`.

---

## `SPEC-ESCROW-01` — `Make` (`discriminator = 1`)

- **Preconditions:**
  - `args.amount_a > 0 && args.amount_b > 0` (else `EscrowError::EmptyOffer`).
  - `token_program` is `token::ID` or `token_2022::ID`; `associated_token_program == associated_token_account::ID`; `system_program == system::ID`.
  - `maker.is_signer() && maker.is_writable()`.
  - `mint_a` and `mint_b` are valid mints for `token_program` with `assert_no_extensions()`.
  - `maker_ata_a` is the canonical ATA for `(maker, mint_a, token_program)`.
  - `vault` is either empty and writable (created via ATA CPI) or a pre-created canonical ATA for `(escrow, mint_a, token_program)` with `amount == 0` and `delegate == None` (griefing tolerance).
  - `escrow` is empty and writable, and `(b"escrow", maker, seed, args.bump)` derives `escrow.address()` off-curve via `invoke_signed`.
- **Postconditions on `Ok(())`:**
  - `escrow` stores `maker`, `mint_a`, `mint_b`, `amount_b`, `seed`, `bump`, and `amount_a` set to the **observed vault balance delta** (`vault_after - vault_before > 0`) after the `TransferChecked` CPI — never trusting the requested argument alone.
  - `vault` is owned by `token_program` with authority `escrow` and holds at least `escrow.amount_a`.

---

## `SPEC-ESCROW-02` — `Take` (`discriminator = 2`)

- **Preconditions:**
  - `taker.is_signer() && taker.is_writable()`.
  - `escrow` passes `EscrowState::load_pda_mut` (owner `ID`, exact size, discriminator, stored-bump PDA derivation matching `maker` and `seed`).
  - `maker`, `mint_a`, `mint_b`, `vault`, `maker_ata_b`, and `taker_ata_a` / `taker_ata_b` match the addresses and mints recorded in `EscrowState` (no substitution).
- **Postconditions on `Ok(())`:**
  - `taker` transfers `escrow.amount_b` of `mint_b` to `maker_ata_b`.
  - `escrow` PDA signs release of the full current `vault` balance (`vault.amount()`) of `mint_a` to `taker_ata_a`.
  - `vault` token account is closed with rent returned to `maker`.
  - `escrow` state account is zeroed and closed (`close_account_zeroed`) with rent returned to `maker`, preventing replay or resurrection.

---

## `SPEC-ESCROW-03` — `Cancel` (`discriminator = 3`)

- **Preconditions:**
  - `maker.is_signer() && maker.is_writable()`.
  - `escrow` passes `EscrowState::load_pda_mut` matching `maker` and `seed`.
  - `vault` and `maker_ata_a` match `escrow`'s `mint_a` and `token_program`.
- **Postconditions on `Ok(())`:**
  - `escrow` PDA signs return of the full vault balance of `mint_a` back to `maker_ata_a`.
  - `vault` is closed with rent returned to `maker`.
  - `escrow` state account is zeroed and closed (`close_account_zeroed`) with rent returned to `maker`.

---

## Verification Matrix & TCB

| Target                                                              | Layer                                                                                |
| ------------------------------------------------------------------- | ------------------------------------------------------------------------------------ |
| Zero-copy loading, PDA derivation, close zeroing                    | `pina` Kani proofs (`SPEC-TYPE-01`, `SPEC-CLOSE-01`)                                 |
| Token-2022 extension policy (`assert_no_extensions`), close zeroing | Tier-1 compile-time typestate loaders (`UncheckedToken*Ref`) & default-zeroing close |
| Post-CPI balance reload, borrow guards across CPI, CPI auth         | `pina lint` (`security:pina-lint`, 7 compiler security lints)                        |
| End-to-end `Make`/`Take`/`Cancel` & adversarial                     | `examples/escrow_program` unit, SBF E2E, Surfpool tests                              |

- **TCB / non-goals:** Relies on SPL Token / Token-2022 (`assert_no_extensions()` explicitly excludes fee/hook extensions), Associated Token Account Program, and System Program CPIs. CPI callees are outside source-level proof boundaries.
