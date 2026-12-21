# Examples

The 32 `examples/` workspace members demonstrate focused framework patterns. They are reference implementations for specific capabilities, not audited production deployment templates:

- `hello_solana_program`: minimal program structure and instruction dispatch.
- `counter_program`: PDA creation, mutation, `#[discriminator(entrypoint)]`, `dispatch_entrypoint!`, and account validation.
- `todo_program`: fixed-size PDA-backed state with boolean and digest updates.
- `transfer_sol_program`: system-program CPI transfers and direct program-owned lamport transfers.
- `escrow_program`: multi-account token escrow with `Make`, `Take`, and `Cancel`, observed-delta Token-2022 accounting, and PDA vault closing.
- `vesting_program`: time-based cliff and linear token vesting reading the `Clock` sysvar, atomic vault funding on initialization, PDA-signed claims, and vested-entitlement settlement on cancellation.
- `role_registry_program`: role-based configuration and registry PDAs with admin rotation.
- `staking_rewards_program`: staking pool and position bookkeeping with real stake/reward vault transfers, observed-delta deposit accounting, and `SetRewardIndex` reserve gating.
- `profile_program`: fixed-capacity user profile registry with bounded UTF-8 strings, `Vec<u64, 8>`, and `Option<u64>`.
- `pod_types_program`: reusable `#[pod]` structs and unit enums shared across fixed PDAs (`Option<T>`, `[T; N]`, nested `#[pod]` structs), compact PDAs (`String<N>` and `Vec<T, N>` tails resized via `UpdateResizableAccount`), fixed and compact instructions, events, and all generated client/CLI families.
- `pina_bpf_program`: minimal BPF entrypoint consuming a standalone generated CPI crate (`prop_amm_program_cpi`).
- `prop_amm_program`: Pina-native semantic port of Anchor's `prop-amm` benchmark focused on authority-controlled oracle updates in safe Rust.
- `declare_id_program`: program-ID verification and mismatch checks.
- `declare_program`: external-program ID validation parity.
- `duplicate_mutable_accounts_program`: duplicate mutable account rejection and distinct-slot validation.
- `custom_errors_program`: `#[error]` custom error codes, reserved-range enforcement, and guard helpers.
- `events_program`: deterministic `#[event]` serialization, `emit_event`, and `validation` event rules.
- `float_accounts_program`: bit-pattern float storage with authority validation (Anchor parity).
- `system_accounts_program`: system-program owner validation parity.
- `sysvar_checks_program`: `Clock`, `Rent`, and `StakeHistory` sysvar validation.
- `account_realloc_program`: authority-bound PDA realloc lifecycle, growth limits, and duplicate-target safety checks.
- `compact_accounts_program`: generated compact patches across create, grow, same-size update, shrink, clear, rent adjustment, and rejected boundary cases.
- `compact_instructions_program`: compact instruction data (`#[instruction(..., compact)]`) paired with a compact PDA account over Transaction v1, transmitting only active bytes with zero trailing padding.
- `optional_accounts_program`: optional-account slots (`Option<&AccountView>` / `Option<&mut AccountView>`) with explicit presence handling and count tracking.
- `heap_alloc_program`: opt-in heap allocation through `nostd_entrypoint_alloc!`, bump-allocator sizing, and allocation-failure behavior.
- `validation_program`: end-to-end declarative `#[pina(validate(...))]` rules across instructions, accounts, stored state, and events.
- `migrations_program`: complete ABI migration showcase covering fixed accounts, compact accounts, manual-handler multi-step growth, versioned instructions, versioned events, reserved `Migrate` routing, and historical compatibility tests.
- `multisig_program`: production-shaped multisig consensus — bitmask voting, timelocked vault execution of compiled messages, governed config action streams, spending limits, off-chain Ed25519 batch approvals via `pina::ed25519`, legacy-account import, and ABI migrations.
- `privacy_pool_program`: multi-asset UTXO shielded pool with per-nullifier PDAs, depth-16 frontier Poseidon Merkle tree, 192-byte compressed Groth16 proofs, SPL/Token-2022 escrows, off-chain Ed25519 custodian quorum, and tiered publicly-logged disclosure.
- `quantum_vault_program`: opt-in `pina::quantum` showcase verifying Winternitz OTS, stateful 256-leaf XMSS (monotonic leaf tracking, non-closable vaults), and stateless FIPS 204 ML-DSA-44 with `> 10 KiB` staged prepared-key PDAs over Transaction v1.
- `falcon_vault_program`: opt-in `pina::quantum` (`quantum-falcon`) showcase verifying 666-byte compact Falcon-512 signatures against a single-allocation 8-byte-aligned 1,024-byte NTT prepared key, including single-syscall Instructions-sysvar SHA-256 exclusion hashing and scheme-agility rotation over Transaction v1.
- `upstream_bpf_program`: opt-in upstream-toolchain showcase built with nightly Rust and `sbpf-linker` for `bpfel-unknown-none` with static syscalls; see [`docs/sbpf-linker-evaluation.md`](https://github.com/pina-rs/pina/blob/main/docs/sbpf-linker-evaluation.md) for measured trade-offs.

Use examples as references for the specific framework behavior each one demonstrates. Do not infer unimplemented economic behavior from an instruction name. Read [Production Readiness](./production-readiness.md) before adapting an example for an asset-bearing program.

Every example directory includes a local `readme.md` with purpose, coverage, limitations, and run commands.

When adding new examples:

- Keep instruction and account discriminator handling explicit.
- Use checked arithmetic in state transitions.
- Include unit tests, Surfpool integration tests (exercising every instruction deterministically), and clear doc comments for every instruction path.
