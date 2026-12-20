# Security Model

Pina's safety posture is built around explicit validation and predictable state transitions.

The [Security Lints](./security-lints.md) page maps these invariants to the compile-time checks applied to every repository example and secure security fixture.

## Core invariants

- Type correctness: account bytes must match expected discriminator, migration envelope, and layout, and account discriminators must be unique and prefix-free at compile time (`#[account]` module-scoped slot guards plus `assert_unique_account_discriminators!`).
- Authority correctness: signer, writable, and owner checks must precede mutation — enforced at compile time by Pina's `!Copy` capability handles (`ReadonlyAccount`, `WritableAccount`, `SignerAccount`, `WritableSignerAccount`, `ReadonlyAccounts`, `WritableAccounts`), symmetric mutable-aliasing checks (requiring a doc comment of at least 5 words for `#[pina(remaining, distinct = false)]`), and top-level-by-default `InstructionsView::try_from_account`.
- PDA correctness: seed and bump checks must gate PDA-bound operations.
- Value correctness: arithmetic and balance mutations must be checked, backed by `overflow-checks = true` and `clippy::arithmetic_side_effects = "deny"` in `pina init` scaffolds.

See [ADR 0001](./adrs/0001-discriminator-first-layout.md), [ADR 0002](./adrs/0002-zero-copy-account-model.md), and [ADR 0003](./adrs/0003-guard-backed-typed-account-loaders.md) for the durable rationale behind these invariants, and [Spec Cards](./specs/index.md) ([Framework Invariants](./specs/framework-invariants.md)) for their machine-checked verification matrix and explicit TCB boundaries.

## Version-safe binary layout and compatibility

The discriminator-first model makes byte layout part of protocol compatibility. Treat every `#[account]` struct as ABI:

- Do not reorder fields.
- Do not change existing discriminator values.
- Do not alter field types in-place without migration.
- If a struct grows, treat it as a new versioned shape and migrate state explicitly.

<!-- {=pinaDiscriminatorVersionCompatibility} -->

## Discriminators and ABI migrations

| Change                                                            | Compatibility impact                                                                      |
| ----------------------------------------------------------------- | ----------------------------------------------------------------------------------------- |
| Add a new discriminator variant                                   | Backward-compatible; existing routes keep their identity                                  |
| Change an existing discriminator value                            | **Breaking** for every historical byte slice                                              |
| Change a migration-aware account or enveloped instruction payload | Compatible only when the checked-in history has an adjacent transition                    |
| Change a published versioned event schema                         | Compatible; a new version is appended and clients decode each version with its own schema |
| Change a published snapshot-only instruction payload              | **Breaking**; create a new instruction discriminator                                      |
| Append optional accounts to an instruction route                  | Compatible when the existing positional list remains an identical prefix                  |
| Reorder, remove, or escalate an instruction slot                  | **Breaking**; create a new instruction discriminator                                      |
| Change the migration version width after release                  | **Breaking** for every enveloped wire contract                                            |

Add `migrations` to an account, instruction, or event attribute to opt one contract into a framework-owned version field, or opt whole contract kinds in when you record the history:

```bash
pina migrations create --auto true # or --auto accounts,events,instructions
```

`--auto` accepts `true`, `false`, or a comma-separated list of `accounts`, `events`, and `instructions`. `pina migrations create` records the policy in `migrations/manifest.json`, its only home, and snapshots every contract of the listed kinds; a later run without the flag keeps the recorded policy. `pina.toml` holds no migration policy. `pina_macros` reads the policy directly from `migrations/manifest.json` and tracks the manifest via `include_bytes!`, so changing the policy or manifest re-expands every contract automatically during compilation, and a new struct fails the build with "run `pina migrations create`" until it has a snapshot. Add `migrations = false` to keep one contract out of an auto policy; removing an envelope the manifest already records is an error instead of a silent opt-out, because stripping an envelope is itself a wire-format change.

The policy gives accounts and events the version field. It records each instruction as a snapshot without one: the payload keeps its `[discriminator][payload]` wire format, and the build fails when the struct drifts from the snapshot. Add `migrations` to an `#[instruction]` to give that instruction the version field and adjacent transitions instead; the `#[discriminator(entrypoint)]` dispatcher then converts an older payload to the current layout before the handler runs.

Pina places the version field immediately after the discriminator. The accepted encodings are `u8`, `u16`, and `u32`; `u8` is the default and the recommended choice. Versions are tracked per contract, not per program: each account, instruction, and event owns an independent history that starts at version `0`, so `u8` gives every contract its own 255-version budget. Rewriting one contract 255 times is not a realistic outcome, and the narrower field costs one byte in every enveloped account. Choose a wider encoding with `pina migrations create --version-type u16` (or `u32`) before the first release only when you expect a single contract to exceed 255 versions. The width is program-wide, recorded as `versionType` in the manifest, and freezes at the first published release: after that the flag fails instead of widening it. Any other value, including `u64`, is rejected with an error naming the supported widths. Discriminator width is a separate setting, and that one does support `u64`.

Run `pina migrations create` before a release. Pina updates the replaceable draft when the current version is unpublished. After `pina deploy` or `pina release` records a non-local publication, the next schema change creates a new version, with an adjacent transition for an account or an enveloped instruction; the payload of a published snapshot-only instruction cannot change. Normal builds run `pina migrations check` and fail on drift, incomplete manual transitions, or changed published code.

An old instruction can omit only newly appended optional accounts. Pina does not synthesize signers, writable privileges, PDAs, or required accounts. Any change to an existing process slot requires a new discriminator.

Historical events are immutable, so Pina versions events instead of migrating them. The program emits only the current version. Generated clients decode each earlier version with its own schema, as a separate `<Event>V<n>` event, and a log record whose version no generated event describes fails instead of being misread.

<!-- {/pinaDiscriminatorVersionCompatibility} -->

## High-priority guardrails

- **Compile-time discriminator uniqueness (stable Rust).** Every `#[account]` emits a module-scoped duplicate-item guard (`const __PINA_ACCOUNT_DISCRIMINATOR_SLOT_<DiscPath>_<Variant>: () = ();`) so two accounts in the same module cannot share a discriminator variant. Whenever a program defines accounts across multiple modules or multiple `#[discriminator]` enums (including mixed widths), invoke `pina::assert_unique_account_discriminators!(AccountA, AccountB, ...)` at program root to prove prefix-free uniqueness at compile time with zero runtime cost.
- **Symmetric mutable-aliasing checks and `distinct = false` rationale.** `#[derive(Accounts)]` rejects duplicate writable addresses across `&'a mut AccountView`, `WritableAccount<'a>`, `WritableSignerAccount<'a>`, and mutable remaining slices (`WritableAccounts<'a>` / `&'a mut [AccountView]`) regardless of field order. Opting out with `#[pina(remaining, distinct = false)]` fails to compile unless the field carries a doc comment of at least 5 words explaining the invariant that makes duplicate writable addresses safe.
- **Tier-2 Clippy and release-profile defaults.** `pina init` scaffolds `[profile.release] overflow-checks = true`, `[lints.clippy]` (`arithmetic_side_effects`, `large_stack_arrays`, `large_stack_frames`, and `disallowed_methods` set to `"deny"`), and `clippy.toml` (`stack-size-threshold = 768` plus 14 `disallowed-methods` blocking raw `bytemuck::*` casts, `is_on_curve` / `bytes_are_curve_point` signer checks, and unchecked sysvar constructors). Pair these with `pina lint`'s 7 compiler security lints (6 MIR dataflow + 1 HIR) and checked arithmetic (`checked_add`, `checked_sub`) for all balance-affecting values.
- **Token and lamport conservation.** Scope SPL Token / Token-2022 loads and CPIs through `TokenProgramHandle` and typestate `UncheckedToken*Ref` extension policies, ensure all token account types used by helper traits implement `AccountValidation`, and keep close/transfer helpers conservation-safe (no temporary double-crediting).

## Closing accounts safely

<!-- {=pinaCloseAccountGuidance} -->

Closing accounts safely:

- `close_with_recipient(&ID, recipient)` (and `CloseAccount` / `CloseAccountZeroed` / `close_account_zeroed`) verifies that `ID` owns the account, zeroes the account data bytes in-place, transfers all remaining lamports to `recipient`, and closes the account handle.
- Prefer `close_account_typed::<T>(&ID, recipient)` when closing a known Pina schema: it additionally checks the discriminator on-chain and enforces `T: ClosableAccount` at compile time, rejecting `#[account(..., non_closable)]` schemas before compilation succeeds.
- Raw `AccountView::close_without_zeroing(&ID, recipient)` and the inherent `AccountView::close()` skip data zeroing. Neither is exposed on `WritableAccount` / `WritableSignerAccount`. `close_with_recipient` and `close_account_zeroed` zero the data first. The `account-resize` feature only affects realloc helpers; it does not change close semantics.

<!-- {/pinaCloseAccountGuidance} -->

## Best practices

<!-- {=pinaSecurityBestPractices} -->

- **Use Pina's `!Copy` capability handles (`ReadonlyAccount`, `WritableAccount`, `SignerAccount`, `WritableSignerAccount`, `ReadonlyAccounts`, `WritableAccounts`)** in `#[derive(Accounts)]` so read-only, writable, and signer privileges are enforced at compile time with zero CU overhead
- **Always call `assert_signer()`** (or use `SignerAccount` / `WritableSignerAccount`) before trusting authority accounts
- **Use `TokenProgramHandle` and Pina's typestate token loaders** (`UncheckedTokenMintRef`, `UncheckedTokenAccountRef`, `UncheckedToken2022MintRef`, `UncheckedToken2022AccountRef`) so every Token-2022 load declares an explicit extension policy (`assert_no_extensions()`, `assert_ata_default_extensions()`, `assert_extensions_allowed(&[...])`, or `allow_any_extensions()`) before inspecting fields
- **Use `as_associated_token_account()`** (or `TokenProgramHandle::load_associated_token_account`) when reading a canonical ATA because it validates the runtime owner, derived address, stored current authority, and stored mint together; enforce state, delegate, close-authority, and extension policy on the returned unchecked view
- **Skip `assert_associated_token_address()` when the same account feeds an `associated_token_account::instructions::Create` or `CreateIdempotent` CPI**, because that program derives the identical seeds and returns `InvalidSeeds` on a mismatch; reserve the assertion for validation-only paths that never reach an ATA instruction
- **Create accounts through the typed creation builders**, which reject targets whose storage is not zeroed with `AccountAlreadyInitialized`
- **Use `invoke_with` or `invoke_signed_with`** when fixed-account creation must establish nonzero values before final PinaPod validation
- **Use `invoke_with_bump` or `invoke_signed_with_bump` when the account stores its own bump**, and store the bump they pass to the initializer; a stored bump that does not derive the account's address makes every later `load_pda` fail with `InvalidSeeds`
- **Use generated `load_pda` or `load_pda_mut`** when a fixed stored-bump PDA handler needs a typed guard, so recursive content and the PDA address are validated once
- **Use generated `with_stored_bump_pda`** when a compact stored-bump PDA handler needs a compact view and the address is already established, so the layout and stored-bump PDA address are validated during the same borrow
- **Use generated `load_checked_pda` / `load_checked_pda_mut` instead of `load_pda*`, or `with_checked_pda` instead of `with_stored_bump_pda`,** when an untrusted caller chooses which account the handler loads; they search for the canonical bump and reject any shadow account created at a noncanonical bump
- **Validate dynamic program accounts** with Pina's `assert_program()` before explicitly unverified CPI invocations; static and self-verifying CPI APIs need no redundant assertion
- **Use `as_account::<T>()` or `as_account_mut::<T>()`** when a handler needs fixed-account fields; these guard-backed loaders check the owner, discriminator, exact size, and nested values
- **Reserve `assert_type::<T>()` for validation-only paths** that do not need typed fields, and never treat it as proof for a later raw cast
- **Use `send_owned(&ID, amount, recipient)`** for direct lamport debits; it verifies that the program owns the sender before mutation
- **Close accounts with `close_with_recipient(&ID, recipient)` or `close_account_typed::<T>(&ID, recipient)`** — both zero account data bytes before transferring lamports and closing, and `close_account_typed` statically rejects `#[account(..., non_closable)]` schemas at compile time
- **Use `pina::introspection::InstructionsView::try_from_account` / `try_from_readonly`** for `Instructions`-sysvar authorization checks — it enforces `assert_top_level_instruction()` automatically so nested CPIs cannot spoof companion instructions
- **Use `CreateProgramAccount` or `CreateCompactProgramAccount` for canonical PDA creation**; their explicit-bump variants also reject noncanonical bumps without separate seed assertions
- **Reserve `CreateProgramAccountWithUncheckedBump` for seed namespaces that already bind uniqueness**; it checks the supplied bump derives the account's address but does not prove it canonical
- **Keep `assert_seeds()` / `assert_canonical_bump()` for validation-only paths** that are not immediately followed by a checked creation builder
- **Give each account type its own seed namespace** so PDAs cannot collide across account types
- **Mark stateful post-quantum accounts (Winternitz/XMSS) with `#[account(..., non_closable)]`**: enforce monotonicity with `assert_monotonic_leaf`, omit `ClosableAccount` at compile time, and guard against replay with `assert_stateful_account_non_closable`

<!-- {/pinaSecurityBestPractices} -->

## Stored-bump PDA verification

`load_pda`, `load_pda_mut`, and `with_stored_bump_pda` re-derive the account's address from the bump stored in its data with `sha256` (`pina::is_derived_address`) instead of the `sol_create_program_address` syscall, which saves about 1,350 compute units per load. The syscall adds one check the hash does not: that the result lies off the ed25519 curve. That check is redundant for any account these loaders accept.

- **Checks run in order.** Each loader first requires the program to own the account and its data to pass the type's discriminator and layout checks, so the program itself initialized the account.
- **Only a valid program address can get that far.** The program can only create an account at a seed-derived address through `invoke_signed`, and the runtime signs only for an off-curve address. Pina's creation builders cannot adopt an account someone else assigned to the program, because the system program's `allocate` and `assign` refuse an account the system program does not own. So the stored bump already derived a valid program address.
- **The skipped check adds nothing here.** The only address it would additionally reject is an on-curve address equal to the hash, for which no one can derive a private key.
- **Seed lengths are still checked.** `sha256` concatenates the seeds, so a 33-byte seed hashes exactly like a 32-byte seed followed by a 1-byte one, which can be a valid program address. `create_program_address` rejects any seed longer than `MAX_SEED_LEN`, and `is_derived_address` does the same before hashing. A seed of constant or fixed-size length, which every generated loader passes, folds the check away.

The PDA creation builders check the target address the same way before the create-account CPI. There the runtime performs the curve check itself: the allocation signs for the address through `invoke_signed` with the same seeds and bump, and the runtime refuses to sign for an on-curve address, failing the instruction with "Could not create program address with signer seeds". `counter_program`'s Surfpool suite proves it with a bump whose derived address is on the curve: the program's check accepts that address, the runtime rejects the signature, and no account is created. The builders still reject a seed longer than `MAX_SEED_LEN` themselves, with `InvalidSeeds`, as they did when they called `create_program_address`.

The runtime's on-curve rejection aborts execution during signer derivation. It does not return `Err(ProgramError::InvalidSeeds)` to a Rust caller that catches creation errors. This changes error recoverability for `CreateProgramAccountWithUncheckedBump` and `AllocateAccountWithNonCanonicalBump`; it does not let an invalid PDA be created. Instructions that need to recover from an invalid bump must call `create_program_address` with the seeds including the bump before invoking the builder. That optional preflight returns a catchable error and adds a curve check. Instructions that propagate creation failures can keep the cheaper default path. Canonical creation builders already prove a valid bump before CPI.

Keep `create_program_address` (through `assert_seeds_with_bump`) for a bump a caller supplies when no `invoke_signed` follows, and the canonical loaders and builders (`load_checked_pda`, `load_checked_pda_mut`, `with_checked_pda`, `CreateProgramAccount`) when the bump must be the highest valid one. Both still check the curve.

## Dispatch-first account parsing

`dispatch_entrypoint!` reads the instruction data through the pointer the loader passes since SIMD-0321, validates the program ID and discriminator before touching accounts, and slices accounts directly from the aligned account-pointer table the runtime appends after the 32-byte program ID ([SIMD-0449](https://github.com/solana-foundation/solana-improvement-documents/blob/main/proposals/0449-direct-account-pointers-in-program-input.md), feature gate `ptr9umikaeAS7ZBBp2fsfRhie16F1V2jCKA2y6gXNAK`). `nostd_entrypoint!` and `nostd_entrypoint_alloc!` use the same SIMD-0449 direct-pointer path, while `dispatch_entrypoint_legacy!`, `nostd_entrypoint_legacy!`, and `nostd_entrypoint_alloc_legacy!` preserve the pre-SIMD-0449 record-walking implementation for older runtimes.

### SIMD-0449 direct account pointers (default)

- **The raw input stays inside pina.** The entrypoint wraps `(input, program_id_ptr)` in `DirectEntrypointInput` (and `ResolvedDirectInput` for multi-route routers), which only pina can create and whose parse methods consume it by value, so generated routers contain no `unsafe` code and cannot re-slice the input twice.
- **No runtime layout invariant is assumed for alias soundness.** Without a record walk there is no duplicate-marker byte witness. Instead, `dispatch_entrypoint!` proves pairwise distinctness directly on the pointer slice:
  - Fixed-count simple-mutable routes (`K = MUT_MASK.count_ones()`) specialize by `K`: `K == 0` checks count only, `K == 1` checks writability, `K == 2` checks both writability flags and `a != b`, `K == 3` / `K == 4` check writability plus `K - 1` strict pointer-address inequalities (`p[0] < p[1] < ...`), and `K >= 5` (or large multi-route routers) runs one shared linear `O(K)` writability-and-monotonicity loop.
  - Bounded, unbounded, `#[pina(unique)]`, and dynamic routes scan pointer monotonicity against a running maximum in `O(N)`, distinguishing read-only duplicates (`DUP_ANY_MASK`, such as repeated omitted optional-account `program_id` sentinels) from writable duplicates (`DUP_ANY_MASK | DUP_WRITABLE_MASK`).
  - Because strict `<` on `usize` is irreflexive and transitive, strictly ascending pointer addresses mathematically imply every pair is distinct, and whenever a slot's pointer is `<= max_seen` while writable (or any duplicate is seen on a `#[pina(unique)]` route), the flag bit triggers the exact pairwise validator (`validate_mut_aliasing_64` or `run_static_alias_check`), preserving exact writability-before-duplicate error precedence and accepting valid non-ascending host fixtures.
- **Exact parity and formal verification.** The `adversarial_aliasing` suite enforces three-way parity across default `dispatch_entrypoint!`, legacy `dispatch_entrypoint_legacy!`, and `nostd_entrypoint!` on all 29 adversarial aliasing routes; Kani bit-precisely proves equivalence between the pointer-monotonicity prechecks (including `scan_direct_dup_flags` read-only vs writable duplicate separation) and `validate_mut_aliasing_64`; Miri verifies the pointer-table slicing and provenance under `-Zmiri-tree-borrows -Zmiri-symbolic-alignment-check`; and a Mollusk SBPF v3 integration test executes compiled binaries for all six entrypoint macros end to end.
- **Error precedence is preserved.** `dispatch_entrypoint!` validates program ID and discriminator before slicing accounts, and enforces `NotEnoughAccountKeys` / `TooManyAccountKeys` before per-account checks, matching `dispatch_entrypoint_legacy!`.
- **Runtime requirement.** Default `nostd_entrypoint!`, `nostd_entrypoint_alloc!`, and `dispatch_entrypoint!` require both SIMD-0321 and SIMD-0449 (`ptr9umikaeAS7ZBBp2fsfRhie16F1V2jCKA2y6gXNAK`). Active on Solana mainnet-beta (since epoch 1102, slot `476064000`), devnet (epoch 1099), testnet (epoch 981), and Mollusk 0.16.4+. Surfpool 1.8.0 offline mode disables SIMD-0449 by default and requires `--feature ptr9umikaeAS7ZBBp2fsfRhie16F1V2jCKA2y6gXNAK` (`pina_test` and `pina dev` pass it automatically); invoking a default SIMD-0449 binary on a runtime without SIMD-0449 faults reading past the program ID.

### Legacy record-walking fallbacks (`*_legacy!`)

`dispatch_entrypoint_legacy!`, `nostd_entrypoint_legacy!`, and `nostd_entrypoint_alloc_legacy!` walk the loader's serialized account records into a stack array without reading SIMD-0449's trailing pointer table:

- **The raw input stays inside pina.** `dispatch_entrypoint_legacy!` wraps it in `EntrypointInput`, which only pina can create and whose parse methods take it by value, so generated routers contain no `unsafe` code and cannot walk the input twice (a second walk after a handler resized an account would read the changed data length and step outside the records).
- **The walk matches pinocchio's.** A property test in `pina::entry` serializes random account layouts, including duplicates and varied data lengths, and requires the walk to find the same views as `pinocchio::entrypoint::deserialize` and to leave the input byte for byte as it does. The unit and property tests also run under Miri.
- **It rejects a duplicate marker the runtime never writes.** A marker that does not name an earlier slot fails with `InvalidAccountData` instead of copying an uninitialized view.
- **`dispatch_entrypoint_legacy!` still needs SIMD-0321.** Without SIMD-0321 the second entrypoint argument is undefined; programs targeting pre-SIMD-0321 runtimes can use `nostd_entrypoint_legacy!` or `nostd_entrypoint_alloc_legacy!`.

## Content validation with PinaPod

Pina's zero-copy account model is built on PinaPod. Its generated storage view makes validation load-bearing: `PinaAccount::try_from_bytes` and `as_account` reject noncanonical booleans, invalid UTF-8, overlength vector prefixes, invalid option tags, invalid active nested values, and invalid enum discriminants before returning a reference.

The `#[account]` macro uses the native struct only as a schema and derives `PinaPod`. For `Account`, PinaPod generates `AccountZc`; loaders return that companion, not a reference to the native schema. `PinaAccount::validate_account_data` checks the discriminator, exact size, and every fixed field. Compact loaders also check every tail offset and active length.

### Reusable `#[pod]` structs and unit enums

Reusable fixed structs and unit enums annotated with `#[pod]` belong to Pina's audited closed grammar. `#[pod]` validates every field against the fixed grammar, derives `PinaPod` to generate an alignment-one `*Zc` companion whose validator checks every nested field and enum discriminant before returning safe access, and marks the type for enclosing `#[account]`, `#[instruction]`, and `#[event]` schemas without requiring `unsafe` code. Arbitrary custom types and hand-written `ZcField` implementations that do not go through `#[pod]` are still rejected at compile time.

### Inactive capacity

PinaPod initializes the full capacity of fixed strings, vectors, and options. Shortening or clearing a value also zeroes the removed payload, so stale application data does not remain in inactive capacity. Pina still exposes validated field accessors rather than a byte slice over an in-memory schema or storage view.

Compact patches clear bytes removed by a tail replacement. Typed creation and update builders accept the account's exact generated patch through `PinaCompactPatch`; an unrelated `PinaPodPatch` implementation cannot bypass that boundary. `UpdateResizableAccount` preflights the structural patch and target size before moving rent or changing account bytes. A failed preflight leaves both data and lamports unchanged. With the `validation` feature, application rules run on the completed representation after the patch is written. Propagate every update error so Solana rolls back the bytes and any earlier rent movement.

## Testing and release strategy

- Unit tests for negative validation cases.
- Regression tests for every previously fixed bug class.
- Integration tests for cross-account invariants where mutation order matters.
- Static gates: keep the scaffolded `clippy.toml` (`stack-size-threshold = 768`, 14 disallowed methods), `[lints.clippy]`, and `[profile.release] overflow-checks = true` enabled, and pass `pina lint` (7 compiler security lints), `pina locks --deny-hotspots`, and `pina migrations check`.
- Release verification: build reproducibly with `pina build --verify`, orchestrate cluster upgrades through the 4-stage `pina release` pipeline (`prepare` → `rehearse` → `ship` → `finalize`) using `[environments.<name>]`, and verify deployed bytecode with `pina verify program` / `pina verify record`.

These framework guarantees do not validate an application's economic design. Use the [Production Readiness](./production-readiness.md) gate before deploying an asset-bearing program.
