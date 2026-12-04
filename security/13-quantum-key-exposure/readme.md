# 13: Quantum Key Exposure & Stateful Leaf Replay

<br>

## The Vulnerability

<br>

Migrating Solana programs toward post-quantum (PQ) cryptography introduces two failure modes that classical Ed25519 programs rarely encounter:

- **Stateful PQ leaf-counter reset via account closure.** Hash-based schemes such as Winternitz one-time signatures (OTS) and Merkle-tree XMSS are _stateful_: each leaf key may sign at most once, and on-chain verification relies on a strictly monotonic `next_used_leaf` counter stored inside the vault PDA. If the program allows closing that vault account to reclaim rent, an attacker (or compromised close authority) can close the PDA and re-initialize it at the exact same address with `next_used_leaf = 0` — replaying previously accepted signatures or inducing leaf reuse that leaks private key material.
- **Hardcoded Ed25519 / on-curve authority assumptions.** Checking `is_on_curve()` or `bytes_are_curve_point()` on an authority address, or hardcoding elliptic-curve precompile verification without a scheme tag, locks out off-curve PDA smart accounts, multisig governance vaults, and post-quantum smart wallets, and forces breaking account layouts during Solana's post-quantum transition.

## Insecure Example

<br>

See [`insecure/src/lib.rs`](insecure/src/lib.rs). The vault program:

1. Rejects any `close_authority` whose address is not on the Ed25519 curve (`bytes_are_curve_point`), blocking off-curve PDA governance authorities.
2. Verifies Winternitz signatures without checking the runtime call-stack height (`assert_top_level_instruction`).
3. Closes the vault account via `close_account_zeroed` **without** checking whether the vault's scheme is stateful (`assert_stateful_account_non_closable`). Closing a spent Winternitz or XMSS vault resets its PDA so a subsequent `Initialize` resets `next_used_leaf` back to `0`.

## Why This Is Dangerous

<br>

An attacker can:

- Close a spent Winternitz or XMSS vault PDA, re-initialize it at the same seeds (`next_used_leaf = 0`), and replay an already-observed leaf-0 signature to re-execute the vault action.
- Exploit off-curve incompatibility to force teams onto vulnerable single-key Ed25519 EOAs for upgrade or vault close authorities instead of off-curve PDA multisigs.

## Secure Example

<br>

See [`secure/src/lib.rs`](secure/src/lib.rs). The hardened vault enforces four post-quantum invariants:

1. **Scheme-agile authorization** — stores a versioned [`SignatureScheme`] byte alongside a domain-separated `identity_hash` (`assert_identity_commitment`) instead of hardcoding Ed25519 or checking curve membership.
2. **Top-level execution guard** — calls `assert_top_level_instruction()` before verifying authorization state.
3. **Monotonic leaf progression** — enforces `assert_monotonic_leaf(next_used_leaf, leaf, max_leaves)` so used or out-of-range leaves are rejected.
4. **Unconditional non-closable stateful accounts** — calls `assert_stateful_account_non_closable(scheme.is_stateful())` before `close_account_zeroed()`, guaranteeing that Winternitz and XMSS vaults can never be closed and recreated with a reset leaf counter, while stateless schemes (such as ML-DSA-44) remain closable by any signer (including an off-curve PDA authority).

## Pina API & Lint Reference

<br>

- `pina::quantum::SignatureScheme` — versioned wire enum distinguishing classical, stateful PQ (`is_stateful()`), and stateless PQ schemes
- `pina::quantum::assert_identity_commitment` — binds `(scheme, public_key)` to a 32-byte domain-separated SHA-256 hash
- `pina::quantum::assert_monotonic_leaf` — enforces strictly increasing leaf consumption within `max_leaves`
- `pina::quantum::assert_stateful_account_non_closable` — blocks rent reclamation on stateful PQ state accounts
- `pina::introspection::assert_top_level_instruction` — rejects nested and self-CPI frames via `sol_get_stack_height`
- Pina lints: `deny_closing_stateful_pq_account`, `warn_on_curve_signer_assumption`, `warn_unversioned_ec_signature_verify`, `require_stack_height_for_sysvar_auth`
