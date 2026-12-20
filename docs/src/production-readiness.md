# Production Readiness

Pina supplies program-building primitives. It does not make an application safe merely because the application compiles, passes the framework tests, or follows an example. Before deploying a program that controls valuable assets, define its economic invariants, test them at the transaction boundary, and obtain an independent security review.

## What the examples prove

Examples have deliberately narrow scopes. They demonstrate framework APIs, account layouts, validation order, CPI construction, IDL extraction, or compatibility with an upstream test case. They are not audited applications.

In particular:

- `staking_rewards_program` proves pool and position account creation, authority checks, ATA validation, and checked bookkeeping. Deposit and withdraw move real stake through the pool's stake vault and credit the observed vault delta; claim releases real reward tokens from the reward vault under the `SetRewardIndex` reserve gate. It still defines no reward emission schedule and nothing refills the reward vault.
- `vesting_program` proves schedule-state creation, PDA and ATA validation, and claim/cancel bookkeeping. It reads the Clock sysvar, funds the vault atomically at initialization, releases vested tokens through PDA-signed transfers, and settles the vested-but-unclaimed entitlement to the beneficiary on cancellation. It has no amendment path.
- A passing native test does not prove that an SBF-backed test ran. Some example E2E tests report a skip when the required program binary has not been built.

Use these programs as focused implementation samples. Do not deploy them unchanged or treat their instruction names as evidence that the corresponding economic operation occurred.

## Application invariants

Write the invariants for each instruction before implementation. For an asset-bearing program, cover at least:

- the authority allowed to initiate the transition, encoded in `#[derive(Accounts)]` with `!Copy` capability handles (`ReadonlyAccount`, `WritableAccount`, `SignerAccount`, `WritableSignerAccount`, `ReadonlyAccounts`, `WritableAccounts`);
- the exact accounts, owners, mints, programs, canonical PDAs, and top-level `InstructionsView::try_from_account` companion-instruction checks accepted;
- the assets that must move and the balances that must be conserved (including post-CPI balance reloads for Token-2022 transfer-fee/hook accounting);
- the state values that may change, including their monotonicity and bounds;
- the allowed time window and the trusted time source;
- rounding, precision, overflow, and zero-value behavior (preserving `[profile.release] overflow-checks = true` and `clippy::arithmetic_side_effects = "deny"` unless every arithmetic site is audited);
- replay, duplicate-account aliasing (documenting any `#[pina(remaining, distinct = false)]` invariant with a compile-time-enforced `>= 5`-word doc comment), cancellation, pause, typed close (`close_account_typed` / `#[account(..., non_closable)]`), and migration behavior;
- crate-wide prefix-free account discriminator uniqueness (`assert_unique_account_discriminators!` whenever accounts span multiple modules or discriminator enums);
- Token and Token-2022 compatibility, explicitly scoped through `TokenProgramHandle` and typestate `UncheckedToken*Ref` extension policies (`assert_no_extensions`, `assert_ata_default_extensions`, `assert_extensions_allowed`, or `allow_any_extensions`).

Treat the on-chain account layout and instruction data as a protocol ABI. Plan migrations before changing either one.

## Verification gate

Before a public deployment:

1. Keep the Tier-2 scaffolded static checks (`clippy.toml` with `stack-size-threshold = 768` and 14 `disallowed-methods`, `[lints.clippy]`, and `[profile.release] overflow-checks = true`) active, and pass all 7 compiler security lints (`pina lint`), `pina locks --deny-hotspots`, and `pina migrations check` in CI.
2. Test every instruction against the built SBF artifact. Make missing artifacts fail the production CI job instead of skipping tests.
3. Add negative tests for every authority, owner, signer, writable, program-ID, mint, Token-2022 extension, PDA, and account-aliasing constraint.
4. Assert post-transaction token and lamport balances, not only program-owned bookkeeping fields.
5. Test transaction atomicity: every rejected CPI or late validation failure must leave balances and state unchanged.
6. Add boundary and property tests for arithmetic, time, capacity, and serialization rules.
7. Build reproducibly with `pina build --verify` (producing an in-toto v2 verifiable build record) and drive deployments through the 4-stage `pina release` lifecycle (`prepare` → `rehearse` → `ship` → `finalize`) backed by `[environments.<name>]` profiles and content-addressed release bundles, then verify live on-chain bytecode and attestations with `pina verify program`, `pina verify record`, and `pina verify check`.
8. Profile compute use on the SBF artifact (`pina profile`) with realistic account sizes and worst-case instruction inputs, and inspect migration costs with `pina migrations status`.
9. Review upgrade authority (such as Squads multisig `deploy_mode = "squads"`), emergency controls, monitoring, and incident response before mainnet deployment.
10. Commission an independent review of the application logic. Framework checks and repository CI are supporting evidence, not a substitute.

## Staking completion checklist

`staking_rewards_program` implements custody transfers between user accounts and the PDA-controlled stake and reward vaults, validates vault ownership, mint consistency, and canonical ATA derivation, credits the observed vault delta on deposit, enforces a reserve gate before every index increase, banks reward-debt settlement before every stake change, and distinguishes accrued, claimable, and paid rewards. A funded deployment still needs application-specific decisions and tests for:

- a time-based reward-emission and precision model, plus a way to fund the reward vault;
- pause, unpause, and administration: `PoolState.paused` is read by every value path but no instruction sets it, so the flag is inert as shipped;
- position closure and pool shutdown, including what happens to banked rewards;
- an authority succession policy: only the reward mint authority can initialize the singleton pool and becomes its permanent administrator; later mint-authority rotation or revocation does not change an existing pool's administrator;
- adversarial deposits, withdrawals, claims, duplicate accounts, and depleted reward vaults against the funded schedule.

## Vesting completion checklist

`vesting_program` validates the clock sysvar and implements a precise cliff/linear-unlock formula, funds the vault atomically during initialization with an observed-delta allocation, releases vested tokens through PDA-signed transfers, selects a cancellation policy that pays the beneficiary the vested-but-unclaimed entitlement, and rounds at schedule boundaries with double-claim protection. A funded deployment still needs application-specific decisions and tests for:

- schedule amendment or beneficiary changes, if the product requires them: the instruction set is `Initialize`, `Claim`, and `Cancel`;
- revocation policy beyond the linear curve, and whether the administrator may cancel after the schedule ends;
- recovery behavior when the beneficiary ATA cannot be created;
- adversarial claims before the cliff, after cancellation, at exact boundaries, and against substituted vaults or mints.

The [Security Model](./security-model.md) documents framework-level invariants, and the [Spec Cards](./specs/index.md) map each invariant to its enforcing tests, Kani proofs, lints, and trusted computing base. The [CI and Releases](./ci-and-releases.md) page describes the repository's verification layers; an application should adopt equivalent gates for its own program logic.
