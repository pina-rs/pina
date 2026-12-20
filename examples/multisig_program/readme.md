# Multisig Program

An ambitious, production-shaped multisig wallet built with pina: permissioned members, threshold approvals, timelocked execution of arbitrary compiled messages, governed configuration, spending limits, and first-class migration support.

Initialize the global `ProgramConfig` before making a deployment immutable. `ConfigInitialize` requires the current upgrade authority to sign and the canonical upgradeable-loader-owned `ProgramData` account after the system program. Derive that PDA using the program ID's bytes as its sole seed under `BPFLoaderUpgradeab1e11111111111111111111111`.

That signer becomes the stored config authority; later deployment authority changes do not transfer an existing config. Upgrading an already initialized deployment does not repair a config previously captured by another signer.

## What it covers

- **Consensus core**: sorted member rosters with permission masks (initiate / vote / execute), draft → active → approved / rejected / cancelled → executed proposal lifecycle, and stale-proposal invalidation whenever the consensus parameters move.
- **Bitmask voting**: approvals and rejections are `u32` bitmasks over the sorted roster — constant-time word arithmetic instead of sorted `Vec<Pubkey>` churn, so voting never resizes a proposal account.
- **Unified proposals**: one account carries the vote state and the payload — either a compiled vault message (multi-instruction, classic account ordering, per-proposal ephemeral signers) or a typed config action stream.
- **Timelock and expiry**: execution waits out a configurable timelock anchored at approval, and proposals carry a configurable lifetime so stale consent cannot linger.
- **Vote revocation**: any approver may revoke; dropping below the threshold returns the proposal to active, and a fresh timelock applies after re-approval.
- **Config action streams**: one governed instruction executes add/remove member, threshold, timelock, TTL, rent collector, config authority, and spending-limit actions; controlled multisigs run the same stream directly through the config authority.
- **Spending limits**: per-member allowances with period resets, destination allow-lists, and SOL or SPL transfer paths signed by the vault PDA.
- **Off-chain Ed25519 batch approvals**: `ProposalApproveSigned` verifies up to 16 off-chain Ed25519 member approval signatures directly inside the program via `pina::ed25519` (SIMD-0512 `sol_sha512` + `sol_curve_multiscalar_mul`), so any gasless relayer can submit threshold consent in one Transaction V1 — even beyond Solana's 12-header-signer cap and legacy 1,232-byte packet ceiling.
- **Legacy import**: adopt an existing on-chain multisig account written in the classic Anchor layout (8-byte discriminator, inline member roster), parsed zero-copy and re-seeded into pina's compact state.
- **Migration envelope**: every account is versioned through `pina migrations`, with a checked-in manifest and publication ledger verified by `pina abi layout` and `pina migrations status`.

## Deliberately out of scope

- Address table lookups and transaction batching.
- Transaction buffers for messages larger than one transaction packet (vault messages are capped at 640 bytes).
- Token-2022 transfer paths and spl-associated-token account creation.
- Funds held by a legacy vault stay under the legacy program's control after an import.

### Governance constraints

`ConfigAuthorityExecute` refuses `AddSpendingLimit` actions: creating an allowance moves vault funds, which stays behind threshold and timelock even in controlled mode. Removing a member through governance removes their spending rights immediately, but a spending limit created before the removal stays on-chain until it is removed. Re-adding the member does not restore those rights: each limit records the membership generation it was granted at, so a member who joins later, including one who returns, can draw only on a new grant.

See [Production Readiness](../../docs/src/production-readiness.md) before adapting this example for an asset-bearing program.

## Run

```sh
pina test --unit   # unit tests
pina test          # unit + Surfpool end-to-end journeys (builds the SBF artifact)
pina build         # build the release SBF artifact and IDL
pina generate      # refresh the IDL and clients
```

Direct SBF build with Agave platform-tools:

```sh
cargo build-sbf --manifest-path Cargo.toml --arch v3 -- --features bpf-entrypoint
```
