# Examples

The `examples/` workspace members demonstrate focused usage patterns. They are not audited applications or deployment templates:

- `hello_solana_program`: minimal program structure and instruction dispatch.
- `counter_program`: PDA creation, mutation, and account validation.
- `todo_program`: PDA-backed state with boolean + digest updates.
- `transfer_sol_program`: lamport transfers and account checks.
- `escrow_program`: richer multi-account flow and token-oriented logic.
- `vesting_program`: schedule-state and vault-ATA scaffold; it does not enforce time-based vesting or transfer tokens.
- `role_registry_program`: role-based configuration and registry PDAs with admin rotation.
- `staking_rewards_program`: staking account and bookkeeping scaffold; deposit, withdraw, and claim do not transfer tokens.
- `profile_program`: user profile registry with fully initialized bounded UTF-8 and tag fields plus checked semantic accessors.
- `pina_bpf_program`: minimal pina-native BPF hello world with nightly `build-std=core,alloc`.
- `prop_amm_program`: Pina-native semantic port of Anchor `anchor-next` benchmark `prop-amm`, focused on authority-controlled oracle updates without the upstream asm fast path.
- `declare_id_program`: first Anchor test parity port, focused on program-id mismatch checks.
- `declare_program`: Anchor `declare-program` parity for external-program ID checks.
- `duplicate_mutable_accounts_program`: explicit duplicate mutable account validation pattern.
- `custom_errors_program`: Anchor-style custom error code and guard helper parity.
- `events_program`: event schema parity through deterministic serialization checks.
- `float_accounts_program`: float data account create/update flow with authority validation.
- `system_accounts_program`: system-program owner validation parity.
- `sysvar_checks_program`: clock/rent/stake-history sysvar validation parity.
- `account_realloc_program`: authority-bound PDA realloc lifecycle, growth limits, and duplicate-target safety checks.
- `compact_accounts_program`: generated compact patches across create, grow, same-size update, shrink, clear, rent adjustment, and rejected boundary cases.
- `compact_instructions_program`: compact instruction data (`#[instruction(..., compact)]`) paired with a compact PDA account over Transaction v1, transmitting only active bytes with zero trailing padding.
- `optional_accounts_program`: optional-account slots with explicit presence handling and count tracking.
- `heap_alloc_program`: opt-in heap allocation through `nostd_entrypoint_alloc!`, with the bump allocator, heap-frame sizing, and allocation-failure behavior.
- `validation_program`: end-to-end declarative validation for instructions, instruction accounts, stored account state, and events.
- `multisig_program`: production-shaped multisig consensus — bitmask voting, timelocked vault execution of compiled messages, governed config action streams, spending limits, legacy-account import, and the migration envelope.
- `quantum_vault_program`: opt-in `pina::quantum` showcase verifying Winternitz OTS, stateful 256-leaf XMSS (monotonic leaf tracking, non-closable vaults), and stateless FIPS 204 ML-DSA-44 with `> 10 KiB` staged prepared-key PDAs over Transaction v1.
- `falcon_vault_program`: opt-in `pina::quantum` (`quantum-falcon`) showcase verifying 666-byte compact Falcon-512 signatures against a single-allocation 8-byte-aligned 1,024-byte NTT prepared key, including single-syscall Instructions-sysvar SHA-256 exclusion hashing (`hash_instructions_sysvar_excluding_current_ix_data`) and proof-scheme agility rotation over Transaction v1.
- `upstream_bpf_program`: upstream-toolchain showcase — the same program built with nightly Rust and the pinned `sbpf-linker` for `bpfel-unknown-none` with static syscalls; see the [sbpf-linker evaluation](../sbpf-linker-evaluation.md) for the measured caveats and the toolchain comparison matrix.

Use examples as references for the specific framework behavior each one demonstrates. Do not infer unimplemented economic behavior from an instruction name. Read [Production Readiness](./production-readiness.md) before adapting an example for an asset-bearing program.

Anchor test-suite parity progress is tracked in [Anchor Test Porting](../anchor-test-porting.md).

Every example directory includes a local `readme.md` with purpose, coverage, limitations, and run commands. Some E2E suites skip when their SBF binary is missing; production CI should build the artifact first and treat a missing artifact as a failure.

When adding new examples:

- Keep instruction/account discriminator handling explicit.
- Use checked arithmetic in state transitions.
- Include unit tests and clear doc comments for every instruction path.
