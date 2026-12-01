# Transfer SOL Program Spec Card

Spec card for [`examples/transfer_sol_program`](https://github.com/pina-rs/pina/tree/main/examples/transfer_sol_program).

- **Program ID:** `BuXKn8EiVMKF8zYThuea3xhLq3jUHTTwDDLfCoehq7WG`
- **Entrypoint:** `nostd_entrypoint!(process_instruction)` with `parse_instruction::<TransferInstruction>`
- **Custom error:** `TransferError::InsufficientFunds = 0` (`ProgramError::Custom(0)`)

---

## `SPEC-XFER-01` — `CpiTransfer` (`discriminator = 0`)

- **Accounts:** 0. `sender` (`&mut AccountView`, writable signer)
  1. `recipient` (`&mut AccountView`, writable)
  2. `system_program` (`&AccountView`, must equal `system::ID`)
- **Instruction data:** `[0u8, amount: u64 (LE)]` (exact 9 bytes).
- **Preconditions:**
  - `program_id == &ID`.
  - `sender.is_writable() && sender.is_signer()`.
  - `recipient.is_writable()`.
  - `system_program.address() == &system::ID`.
  - `sender.lamports() >= amount`.
- **Postconditions on `Ok(())`:**
  - System Program CPI `Transfer { from: sender, to: recipient, lamports: amount }` succeeded.
  - When `sender != recipient`, `sender_after == sender_before - amount`, `recipient_after == recipient_before + amount`, and `u128::from(sender_after) + u128::from(recipient_after) == u128::from(sender_before) + u128::from(recipient_before)`.
- **Failure behavior:**
  - Missing signature -> `MissingRequiredSignature`.
  - Wrong system program -> `InvalidAccountData`.
  - `sender.lamports() < amount` -> `TransferError::InsufficientFunds`.
  - No state mutation occurs before CPI failure.

---

## `SPEC-XFER-02` — `DirectTransfer` (`discriminator = 1`)

- **Accounts:** 0. `sender` (`&mut AccountView`, writable signer, owned by `ID`)
  1. `recipient` (`&mut AccountView`, writable, distinct from `sender`)
- **Instruction data:** `[1u8, amount: u64 (LE)]` (exact 9 bytes).
- **Preconditions:**
  - `program_id == &ID`.
  - `sender.is_writable() && sender.is_signer() && sender.owned_by(&ID)`.
  - `recipient.is_writable()`.
  - `sender.address() != recipient.address()`.
  - `sender.lamports() >= amount`.
  - `recipient.lamports().checked_add(amount).is_some()`.
- **Postconditions on `Ok(())`:**
  - `sender_after == sender_before - amount`.
  - `recipient_after == recipient_before + amount`.
  - Total lamports are strictly conserved: `u128::from(sender_after) + u128::from(recipient_after) == u128::from(sender_before) + u128::from(recipient_before)`.
  - Account data of both accounts is unchanged.
- **Failure behavior:**
  - Missing signature -> `MissingRequiredSignature`.
  - `sender.lamports() < amount` -> `TransferError::InsufficientFunds`.
  - Wrong owner -> `InvalidAccountOwner`.
  - Self-transfer (`sender == recipient`) -> `InvalidArgument`.
  - Recipient overflow -> `ArithmeticOverflow`.
  - On every error, both accounts retain their initial lamport balances.

---

## Verification Matrix & TCB

| Target                                 | Layer                                                                                                                                                                                                                                                                                                                                                                                          |
| -------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `send_owned` / `checked_send_balances` | `pina` Kani proofs (`SPEC-VAL-01`)                                                                                                                                                                                                                                                                                                                                                             |
| Instruction parsing & error behavior   | `examples/transfer_sol_program` unit, Mollusk (`tests/mollusk.rs`), & Surfpool tests                                                                                                                                                                                                                                                                                                           |
| Security lints                         | `pina lint` (`security:pina-lint`)                                                                                                                                                                                                                                                                                                                                                             |
| Compiled sBPF v3 `DirectTransfer` path | External `qedsvm` v0.11.0 (`pina profile trace --export-pcs` + `qedlift` + Lean 4): `PinaTransferSolDirectHappy_lifted_spec` and `PinaTransferSolDirectHappy_balance_correct` (`89` executed instructions + `sol_log_`, `189` CU, 0 `sorry`, standard axioms `[propext, Classical.choice, Quot.sound]`, proving exact `sender.lamports - amount`, `recipient.lamports + amount`, and `r0 = 0`) |

- **Reproducing the bytecode proof:** Run `QEDSVM_DIR=/path/to/qedsvm node scripts/verify-bytecode-proofs.ts --target transfer_sol`.
- **TCB / non-goals:** `CpiTransfer` trusts the SVM runtime and the Solana System Program (`11111111111111111111111111111111`) for CPI balance updates. `DirectTransfer` performs no CPI and depends on the SVM runtime (authenticated `is_signer`, `is_writable`, and `owner` metadata, account deduplication, and sBPF instruction execution), Pinocchio's `AccountView` lamport accessors, and the compiled sBPF v3 instructions. Its `qedsvm` proof is path-scoped to the traced 89-instruction success path (`sol_log_` modeled as non-mutating) and trusts the Lean 4 kernel, `qedsvm`'s sBPF semantics, and `native_decide` decode pins over `.text` bytes.
