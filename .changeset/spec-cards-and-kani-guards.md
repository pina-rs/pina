---
pina: fix
---

# Unify transfer math with Kani proofs and add Spec Cards

Route `LamportTransfer::send_owned` (`send_lamports_after_owner_check`) directly through `checked_send_balances` so the Kani-proved balance arithmetic is the exact code compiled on-chain instead of a test/kani-only duplicate.

Add structured Spec Cards under `docs/src/specs/` for core framework invariants and the `counter_program`, `transfer_sol_program`, and `escrow_program` examples, update ADR 0006 to codify Kani, fuzzing, mutation testing, Spec Cards, and bytecode verification layers, and expand `test:kani:quick` (with `token` and `validation` features enabled) to prove if-and-only-if predicates for every `AccountInfoValidation` guard, full `send_owned` / `close_with_recipient` / `close_account_zeroed` conservation and zeroing, `token::verified` reconciliation, PDA seed limits, and declarative `#[pina(validate(...))]` rules.
