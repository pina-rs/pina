# `pina_test`

<p align="center">
	<img
		src="https://raw.githubusercontent.com/pina-rs/pina/main/.github/assets/logo.png"
		alt="Pina: a pineapple made from interlocking ribbons"
		width="140"
	>
</p>

<!-- {=cratePinaTestOverview} -->

`pina_test` is a Surfpool-backed integration test harness for Pina Solana programs. It manages isolated offline `OfflineSurfnet` instances on dynamic loopback ports, exposes `ProgramTest` with SIMD-0385 Transaction v1 defaults (plus `TransactionFormat::Legacy`), enables SIMD-0449 and SIMD-0512 features, records per-instruction compute units, and supports time travel and historical ABI migration fixture testing.

<!-- {/cratePinaTestOverview} -->

<!-- {=crateReadmeBadgeRow:"pina_test"} -->

<p align="center">
	<a href="https://crates.io/crates/pina_test"><img alt="Crates.io" src="https://img.shields.io/badge/crates.io-pina__test-orange?logo=rust&style=flat-square"></a>
	<a href="https://docs.rs/pina_test/"><img alt="Docs.rs" src="https://img.shields.io/badge/docs.rs-pina__test-1f425f?logo=docs.rs&style=flat-square"></a>
	<a href="https://github.com/pina-rs/pina/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/pina-rs/pina/ci.yml?label=CI&logo=githubactions&style=flat-square"></a>
	<a href="https://codecov.io/gh/pina-rs/pina"><img alt="Coverage" src="https://img.shields.io/codecov/c/github/pina-rs/pina?label=coverage&logo=codecov&style=flat-square"></a>
	<a href="https://opensource.org/license/apache-2.0"><img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-blue?logo=apache&style=flat-square"></a>
</p>

<!-- {/crateReadmeBadgeRow} -->

`ProgramTest` is the high-level fixture used by projects created with `pina init`. It reads the SBF artifact supplied by `pina test`, starts an isolated offline Surfpool CLI subprocess on dynamic loopback ports with upstream RPC access disabled, deploys the program at its declared address, and owns deterministic shutdown.

Tests can then focus on program behavior:

```rust,ignore
let program_id = Pubkey::new_from_array(ID.to_bytes());
let mut program = ProgramTest::start(program_id).await?;

// Fund a counter PDA authority before the first transaction.
program.fund(&user_pubkey, 1_000_000_000)?;

// Send instruction data and accounts (the counter was initialized in an
// earlier step); the payer signs and confirms.
program
	.send(&[INCREMENT_DISCRIMINATOR], vec![
		AccountMeta::new(authority.pubkey(), true),
		AccountMeta::new(counter_pda, false),
	])?;

let state = program.account(&counter_pda)?;
assert_eq!(state.count, 1);

program.stop()?;
```

The payer signs and submits by default; `send_with_signers` adds program-specific signers, and `TestError::operation` plus `TestError::message` make failure assertions readable without parsing display text. `OfflineSurfnet` remains available when a test needs to control deployment itself.

## Transaction V1, SIMD-0449, and SIMD-0512 defaults

`ProgramTest` and `OfflineSurfnet` default to `TransactionFormat::V1` (SIMD-0385) and enable SIMD-0449 and SIMD-0512 (`sol_sha512`, exported as `SIMD_0512_SHA512_SYSCALL_FEATURE`) on Surfpool 1.8.0+ so programs can submit 4,096-byte transactions with zero-overhead inline compute budgets and invoke `pina::sha512` / `pina::ed25519` out of the box.

`send_transaction`, `send_instructions_v1`, `send_instructions_with_format`, `simulate_transaction_logs`, `simulate_compute_units_with_format`, and `sign_transaction` accept an explicit `TransactionFormat` or `TransactionConfig` when a test wants a custom V1 budget or legacy compatibility:

```rust,ignore
use pina_test::{TransactionFormat, default_budget};

program
	.send_transaction(&[ProcessBatch as u8], accounts, &TransactionFormat::V1(default_budget()))?;
```

`TransactionFormat::V1` carries the compute unit limit and loaded accounts data size limit inside the message header (0 extra CU), raising the per-transaction limit from 1,232 to 4,096 bytes and dropping address lookup tables. `TransactionFormat::Legacy` keeps the original path for legacy wire compatibility tests. `default_budget` states the limits legacy transactions get, so a v1 transaction behaves like its legacy equivalent.

V1 submissions poll confirmation before the call returns and preserve structured `TransactionError` values on program failure.

## Measure compute units

`pina test --record-compute-units` sets `PINA_CU_RECORD_FILE` and `PINA_CU_PROGRAM`. While they are set, `send`, `send_instruction`, `send_with_signers`, and `send_transaction` simulate each single-instruction transaction addressed to the program before submitting it, and append one JSON line per sample: the program, the leading instruction-data bytes as `discriminatorBytes` (enough for a discriminator of any width), the compute units consumed, and whether the simulated transaction succeeded. Only successful samples become budgets, and the transaction is still submitted, so a test that expects a rejection sees the same error with or without recording.

To check a compute unit limit against the deployed program, measure a transaction and send it with an inline V1 config (0 CU overhead) or legacy compute budget instructions:

```rust,ignore
let measured = program.simulate_compute_units_with_format(
	&[increment.clone()],
	&[],
	&TransactionFormat::V1(default_budget()),
)?;

let config = default_budget().with_compute_unit_limit(u32::try_from(measured)?);
program.send_instructions_v1(&[increment], &[], config)?;
```

`simulate_compute_units_with_format` returns exactly what the transaction consumed, which is the smallest V1 inline limit it succeeds with. `send_instructions_v1` submits several instructions in one Transaction V1 with an inline budget and records nothing, because its consumption is not one instruction's. `send_instructions` keeps legacy multi-instruction submission where each `SetComputeUnitLimit` or `SetComputeUnitPrice` instruction consumes 150 compute units itself.

## Test historical compatibility

Run `pina test --compatibility` to verify the checked-in migration history and run the complete Surfpool suite against the latest SBF artifact. `compatibility_mode()` returns `true` during that run. Use the signal to add expensive historical matrices without skipping current-flow tests.

Build fixtures from checked-in golden bytes. Do not encode them with the current generated type.

```rust,ignore
let old_state = HistoricalAccount::new(
	0,
	state_address,
	program.program_id(),
	include_bytes!("fixtures/state-v0.bin").to_vec(),
);
program.install_historical_account(&old_state)?;

let old_update = HistoricalInstruction::new(
	0,
	include_bytes!("fixtures/update-v0.bin").to_vec(),
	vec![AccountMeta::new(authority.pubkey(), true)],
);
program.send_historical_instruction(&old_update, &[&authority])?;

let old_event = HistoricalEvent::new(
	0,
	include_bytes!("fixtures/value-changed-v0.bin").to_vec(),
);
// Decode with the generated client event for the version that emitted it.
let event = ValueChangedEventV0::from_bytes(old_event.data())?;
assert_eq!(event.value.get(), 42);
// The current event refuses the record instead of misreading it.
assert!(matches!(
	ValueChangedEvent::try_from_bytes(old_event.data()),
	Err(ValueChangedEventVersionError::Stale { stored: 0 })
));
```

`HistoricalInstruction` preserves the old positional account list. An old request can therefore omit an optional suffix that the current process added. `HistoricalAccount` installs the complete old account state, including the discriminator and migration version.

`HistoricalEvent` preserves immutable log bytes. Events are versioned, not migrated: nothing converts an old record to the current schema, so decode each fixture with the generated client event for the version that emitted it. An earlier version is generated as its own event, `<Event>V<n>`, and the current event's `try_from_bytes` rejects the record as stale.

For rejection tests, protect every account that the migration can touch:

```rust,ignore
program.expect_historical_rejection_with_rollback(
	&malformed_update,
	&[state_address, treasury_address],
	&[&authority],
)?;
```

The assertion accepts only an error from program execution. Signing and RPC failures do not satisfy it. After rejection, the assertion compares the protected accounts byte-for-byte, including lamports, ownership, the executable flag, and the rent epoch.

Generated programs keep `pina_test` in a dedicated `tests/surfpool` Cargo package with its own workspace boundary. Native tests therefore do not resolve, compile, or link the RPC client stack, and SBF builds cannot enable the host dependency.

This crate is for host tests only. Do not enable it in an SBF build.

`pina_test` lives in Pina's main Cargo workspace and drives the external `surfpool` CLI over JSON-RPC rather than linking `surfpool-sdk` or `litesvm`. That keeps downstream test packages completely decoupled from Surfpool's internal SVM dependency graph and lets the workspace upgrade `pinocchio` and Solana interface crates independently.

When a test starts `OfflineSurfnet`, `pina_test` resolves the `surfpool` CLI explicitly (without auto-downloading) in order:

1. `PINA_SURFPOOL` environment variable override.
2. Pina's managed per-user cache (`$PINA_SURFPOOL_CACHE_DIR/1.8.0/surfpool[.exe]` or `<platform_cache_dir>/pina/surfpool/1.8.0/surfpool[.exe]`), installed with `pina tools install surfpool` (or `pina tools install --all`).
3. `PATH` fallback, which emits a stderr warning recommending `pina tools install surfpool`.

See [security.md](security.md) for the offline-only trust boundary, dependency audit exceptions, and package-specific license policy.

## Runtime behavior

`OfflineSurfnet` launches `surfpool start --offline --no-tui --no-studio --no-deploy --block-production-mode transaction` in a private temporary directory with freshly allocated loopback ports and an in-memory database, so blocks are produced only when transactions arrive and tests that assert on slots see only the slots their own transactions produce. On Unix, a small `/bin/sh` lifeline supervisor owns the child process so even `SIGKILL` or Ctrl-C terminates Surfpool without leaking bound ports.

Because loopback ports are allocated by binding `127.0.0.1:0` and dropping the listeners before Surfpool rebinds them, a parallel start can occasionally lose a port (`AddrInUse` or a mismatched per-instance `--genesis-hash`). `OfflineSurfnet::start` serializes startup handshakes within a process and retries once on a port-allocation error, detected port conflict, or early exit before readiness, printing the first failure to stderr. Missing executables, readiness timeouts, a second failure, and anything after startup, such as deployment or transactions, are never retried.
