# `staking_rewards_program`

<br>

Staking pools with check-pointed reward accrual and reward release.

> **Review before deploying:** rewards accrue and release correctly, but the example still omits the emission policy a specific product needs (funding schedules, solvency guarantees, and shutdown rules). See the production-readiness checklist below.

## What it covers

<br>

- Pool initialization with stake and reward vault ATAs, authorized by the reward mint authority.
- Per-user position PDAs keyed by pool + owner.
- Deposit, withdraw, and claim validation and bookkeeping flows.
- Stake custody: `Deposit` transfers the deposited stake tokens into the pool's stake vault and `Withdraw` transfers the principal back out, so the vault balance always equals the pool's `total_staked`.
- Reward accrual through a monotone pool `reward_index` (rewards per staked token, scaled by `REWARD_INDEX_SCALE`) with a per-position `reward_debt` checkpoint. `SetRewardIndex` is the authority's drip and may only raise the index; deposit and withdraw bank the position's accrued rewards before the stake changes, so a new deposit cannot claim rewards earned before it arrived.
- Reward release: `Claim` transfers the accrued amount out of the pool's reward vault, signed by the pool PDA.

The `tests/surfpool` suite funds both vaults through real mints and asserts the balances around every step, including that a deposit from a wallet without stake tokens is refused, that the stake vault balance tracks `total_staked` through deposits and withdrawals, that a second claim without a new drip is refused, and that a regressed reward index is rejected. It reports a skip when the SBF binary is missing, so build the binary first when using this suite as a deployment gate.

## Deliberately out of scope

- Reward funding schedules, emissions curves, and solvency guarantees: the authority decides when and by how much the index moves, and a claim fails if the reward vault cannot cover it.
- Pause administration, position closure, pool shutdown, and recovery policy.

## Pool creation authority

Each `(stake_mint, reward_mint)` pair has one canonical pool. `InitializePool` requires the current reward mint authority to sign as `admin` and fund initialization. A stake mint authority or unrelated signer cannot reserve that address. A reward mint whose mint authority has been revoked cannot initialize a new pool.

The initializer remains the pool administrator and controls `SetRewardIndex`; later changes to the reward mint authority do not transfer that role. These rules apply to both SPL Token and extension-free Token-2022 mints. Pool addresses, account layouts, and instruction bytes remain unchanged.

See the book's [Production Readiness](../../docs/src/production-readiness.md) checklist for the invariants and adversarial tests a real staking program needs.

## Run

<br>

```bash
cd examples/staking_rewards_program
pina test --unit
pina test
pina generate
```

The first command still runs useful native tests when the SBF artifact is absent; read its output and do not mistake a skipped E2E path for an executed program test.

## Optional SBF build

```bash
pina build
# Or directly with Agave platform-tools:
cargo build-sbf --manifest-path Cargo.toml --arch v3 -- --features bpf-entrypoint
```
