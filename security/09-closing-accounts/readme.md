# 09: Closing Accounts

<br>

## The Vulnerability

<br>

Closing a Solana account requires more than just zeroing its lamport balance. If the account data isn't zeroed and the account isn't properly closed, a within-transaction attacker can revive the account by adding lamports back before the runtime garbage-collects it. The stale data remains intact and can be reused.

## Insecure Example

<br>

See [`insecure/src/lib.rs`](insecure/src/lib.rs). The program transfers lamports to the recipient but doesn't zero the account data or properly close the account. The account can be revived within the same transaction.

## Why This Is Dangerous

<br>

An attacker can:

- Revive a "closed" account and reuse its stale data
- Claim rewards or perform actions that should only happen once
- Bypass close guards by restoring lamports before the runtime GC pass

## Secure Example

<br>

See [`secure/src/lib.rs`](secure/src/lib.rs). The program invalidates the account bytes before closing so a revived account cannot reuse stale state in the same transaction.

## Closing guidance

<br>

<!-- {=pinaCloseAccountGuidance} -->

Closing accounts safely:

- `close_with_recipient(&ID, recipient)` (and `CloseAccount` / `CloseAccountZeroed` / `close_account_zeroed`) verifies that `ID` owns the account, zeroes the account data bytes in-place, transfers all remaining lamports to `recipient`, and closes the account handle.
- Prefer `close_account_typed::<T>(&ID, recipient)` when closing a known Pina schema: it additionally checks the discriminator on-chain and enforces `T: ClosableAccount` at compile time, rejecting `#[account(..., non_closable)]` schemas before compilation succeeds.
- Raw `AccountView::close_without_zeroing(&ID, recipient)` and the inherent `AccountView::close()` skip data zeroing. Neither is exposed on `WritableAccount` / `WritableSignerAccount`. `close_with_recipient` and `close_account_zeroed` zero the data first. The `account-resize` feature only affects realloc helpers; it does not change close semantics.

<!-- {/pinaCloseAccountGuidance} -->

## Pina API Reference

<br>

- `CloseAccountWithRecipient::close_with_recipient(&ID, recipient)` — verify ownership and close after you have already invalidated any sensitive or authority-bearing state
- `CloseAccountWithRecipient::close_account_zeroed(&ID, recipient)` — verify ownership, zero the current raw account bytes, then close and return rent to the recipient
- `account.try_borrow_mut()?.fill(0);` — explicit raw-data invalidation before `close_with_recipient(&ID, recipient)` when you need custom close sequencing
