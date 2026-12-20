# `duplicate_mutable_accounts_program`

<br>

Pina parity port of Anchor's duplicate mutable account checks.

## What this demonstrates

<br>

- Detecting duplicate mutable accounts.
- Returning deterministic custom error codes.
- Allowing duplicate readonly accounts where appropriate.

## Differences From Anchor

<br>

- `#[derive(Accounts)]` automatically rejects duplicate addresses across `&'a mut AccountView` and `WritableAccount<'a>` fields (returning `PinaProgramError::DuplicateMutableAccount`). This example uses shared `&'a AccountView` fields with explicit `assert_writable()` and `ensure_distinct` checks so it can return a custom `#[error]` code and contrast allowed vs disallowed paths side by side.
- Validation is coded per instruction path so allowed/disallowed cases are clear.
- Error mapping uses `#[error]` enums and explicit `ProgramError::Custom` values.

## Run

<br>

```bash
cd examples/duplicate_mutable_accounts_program
pina test --unit
pina test
pina generate
```
