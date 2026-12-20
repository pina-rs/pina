# Lint reference

Every lint Pina ships, with the contract it enforces, why violating it is a vulnerability, and how to bless an intentional exception.

`pina lint --explain <LINT>` prints the same entry for one lint without leaving the terminal.

## How to read this page

A lint is a claim about your program, and a finding is the compiler telling you it could not prove that claim. Two things follow from that:

- **Fix the finding, do not silence it.** Every entry names the API or restructure that satisfies the contract. That is the intended resolution.
- **Blessing is a documented decision, not a suppression.** Where an entry describes an `#[allow]`, it is scoped to the smallest item and the entry says what to write in the comment. A crate-wide `allow` in `pina.toml` removes the signal for everyone, including the next person who adds a genuine violation to the same module.

### Configuring levels

Default levels are set per lint. Override them in the `[lints]` table of `pina.toml`:

```toml
[lints]
# Raise a warn-by-default lint to a hard error.
deny_unused_account_borrow_guards = "deny"
# Accept a documented, deliberate exception at crate scope.
require_bounded_remaining_accounts = "allow"
```

Prefer an item-scoped `#[allow]` over a crate-scoped `allow`, with a comment naming the invariant that makes the exemption safe.

## Default levels

A `deny` lint is a security property: the build fails, and there is no supported way to ship without addressing it. A `warn` lint is heuristically detected or advisory, so a false positive is expected occasionally and the blessing guidance is what matters.

| Lint                                                                                | Default |
| ----------------------------------------------------------------------------------- | ------- |
| [deny_account_borrows_across_cpi](#deny_account_borrows_across_cpi)                 | `deny`  |
| [deny_unused_account_borrow_guards](#deny_unused_account_borrow_guards)             | `warn`  |
| [require_bounded_remaining_accounts](#require_bounded_remaining_accounts)           | `deny`  |
| [require_canonical_bump_before_pda_write](#require_canonical_bump_before_pda_write) | `deny`  |
| [require_post_cpi_balance_reload](#require_post_cpi_balance_reload)                 | `deny`  |
| [require_program_check_before_cpi](#require_program_check_before_cpi)               | `deny`  |
| [require_sysvar_assert_before_sysvar_use](#require_sysvar_assert_before_sysvar_use) | `deny`  |

## deny_account_borrows_across_cpi

Default level: `deny`

**Contract.** Drop every mutable account-data borrow before invoking another program (including `invoke`, `invoke_signed`, `invoke_with_program`, `invoke_signed_with_program`, `invoke_with_unverified_program`, `invoke_signed_with_unverified_program`, and free-function `pinocchio::cpi::invoke*` calls).

**Why this matters.** The invoked program may need the same account. Holding a `RefMut` across the CPI makes the invocation fail at runtime and hides the re-entrancy boundary the borrow was documenting.

**Blessing an exception.** Call `drop(guard)` before the CPI, or narrow the borrow so it ends before the invocation. Prefer restructuring over an `#[allow]`: the attribute silences the check without ending the borrow, so the runtime failure returns.

## deny_unused_account_borrow_guards

Default level: `warn`

**Contract.** Read or discard an account borrow guard immediately instead of binding it to a local.

**Why this matters.** The guard keeps the account-data borrow alive until the end of the enclosing scope. Binding and never reading it holds the borrow open for nothing and turns a later borrow of the same data into a runtime panic.

**Blessing an exception.** Bind the guard as `_guard` if the borrow must outlive the statement, or call `drop(guard)` where it should end. Both state the intent; an `#[allow]` does not, and the borrow outlives the attribute either way.

## require_bounded_remaining_accounts

Default level: `deny`

**Contract.** Bound every loop over remaining accounts with a constant `.take(MAX)` or a dominating constant-bound length check.

**Why this matters.** The caller controls how many accounts arrive. Linear per-account work over an unbounded count turns into compute exhaustion, which is a denial of service against the instruction.

**Blessing an exception.** Define the maximum as a `const MAX: usize` and apply it with `.take(MAX)`, or reject oversized input first with a constant-bound length check. A caller-derived bound does not satisfy the contract: the lint requires a constant so the worst-case cost is auditable from the source.

## require_canonical_bump_before_pda_write

Default level: `deny`

**Contract.** Prove a PDA bump is canonical with `assert_canonical_bump()` on every continuing path before accepting a PDA through `assert_seeds_with_bump()`. Generated `assert_seeds()` and `assert_stored_bump()` validate the account and read its declared bump field at runtime; their guarantee does not depend on lint-inferred provenance.

**Why this matters.** A program-derived address has one canonical bump. Accepting any valid bump lets one seed namespace resolve to several addresses, breaking the uniqueness the seeds were chosen to provide. Stored-bump validation proves the address matches the account's own bump; canonical creation or a checked PDA loader must establish namespace uniqueness.

**Blessing an exception.** `CreateProgramAccount` and `CreateProgramAccountWithBump` validate canonicality internally and need no assertion. Where several addresses per namespace are genuinely intended, use `CreateProgramAccountWithUncheckedBump` for typed creation or `AllocateAccountWithNonCanonicalBump` for raw allocation. `assert_stored_bump()` checks its supplied bump against the account's declared bump field at runtime and needs no lint allowance.

## require_post_cpi_balance_reload

Default level: `deny`

**Contract.** After a value-moving token CPI (`Transfer`, `TransferChecked`, `MintTo`, `MintToChecked`) into any account, a balance snapshot taken before the CPI, or a value computed from one, may only be compared with a post-CPI reload or a constant, subtracted from a reload to form a delta (`after.checked_sub(before)`), or added to such a delta. A custody-named transfer destination (`vault`, `custody`, `reserve`, or `pool`) must also be read both before and after every transfer, with no other CPI in between.

**Why this matters.** Token-2022 transfer fees can make the amount received differ from the amount requested, so a balance read before the CPI no longer describes the account after it. Accounting from the requested amount or a pre-CPI snapshot rather than the observed balance delta credits the protocol with tokens it never received.

**Blessing an exception.** Reload the destination with `amount()` after the CPI and account from the delta `after.checked_sub(before)`, or verify the arrival with `if after != expected`. Comparing the snapshot against a constant (`if prior == 0`) records a fact about the earlier state and is accepted as is. A static `invoke()` called on a builder bound to the legacy `pinocchio_token` program is exempt because that program cannot charge a fee; any other exception needs a narrowly scoped `#[allow]` with the reason the snapshot is still correct. When the account comes from a `&mut self` accessor, bind it once and use that binding for the reads and the transfer: a read through a `let` binding and a transfer into a separate inline call are not matched. Give each result of a hand-written cursor its own binding name: rebinding `let acct = cursor.take()?;` under the same name is treated as one account.

## require_program_check_before_cpi

Default level: `deny`

**Contract.** Validate a dynamic CPI target with `assert_address()`, `assert_addresses()`, or `assert_program()` against a compile-time program ID before invoking it.

**Why this matters.** A dynamic program argument controls the CPI target. Without verifying that exact argument, an attacker substitutes a malicious program. An instruction argument is not a trusted expected ID — comparing two attacker-controlled values proves consistency, not authenticity — and success-side adapters such as `map()` can replace the validated binding before execution continues.

**Blessing an exception.** Call `assert_address()`, `assert_addresses()`, or `assert_program()` against a compile-time ID on every continuing path before the invocation and do not discard the result. There is no sound way to bless an unverified dynamic CPI target: the check is the entire security property. Use a hardcoded program ID type when the target is in fact fixed.

## require_sysvar_assert_before_sysvar_use

Default level: `deny`

**Contract.** Call `assert_sysvar()` on an account before reading it as a sysvar.

**Why this matters.** A sysvar account is a specific address. Reading an account that merely has a sysvar-shaped layout without checking its address lets an attacker substitute data of their choosing for the clock, rent, or another sysvar.

**Blessing an exception.** Assert the sysvar kind on the account. The assertion derives the expected address from the canonical sysvar ID, so it is strictly stronger than comparing an ID supplied by the caller; prefer it over an `#[allow]` even where the surrounding code looks sufficient.
