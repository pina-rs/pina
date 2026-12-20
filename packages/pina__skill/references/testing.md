# Testing and Verification

## The verification ladder

Choose the smallest verification layer that proves the behavior you changed, and stack higher layers for security-critical paths:

<!-- {=pinaVerificationLadder} -->

| Tier | Tool / mechanism                                         | What it establishes                                                                                                                                                                             | Runs in CI?                                                     |
| ---- | -------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------- |
| 1    | `PinaPod`, `#[account]`, & Tier-1 types                  | Valid layouts/UTF-8/tags/discriminators, `!Copy` capability handles, typestate Token-2022 policies, `ClosableAccount`/`non_closable`, `InstructionsView`, & discriminator uniqueness            | Every PR (`cargo test`)                                         |
| 2    | `#[pina(validate(...))]`, Clippy defaults, & `pina lint` | Decode-time preconditions, `clippy.toml` + `overflow-checks = true`, and 7 compiler lints (6 MIR + 1 HIR: CPI borrows, dynamic CPI targets, post-CPI reloads, remaining bounds, bumps, sysvars) | Every PR (`lint` & `security`)                                  |
| 3    | Spec Cards (`pina spec`)                                 | Explicit invariant IDs, exact byte offsets, TCB boundaries, and error rules                                                                                                                     | Generated via `pina spec`                                       |
| 4    | `proptest` & `pina_fuzz`                                 | Stateful transition sequences, conservation laws, parser crash resistance                                                                                                                       | Every PR (`coverage`)                                           |
| 5    | `Miri`                                                   | Absence of UB and aliasing violations on host-tested `unsafe` paths                                                                                                                             | Post-merge / `ci-full`                                          |
| 6    | `Kani`                                                   | Bit-precise exhaustive proofs of guards, checked math, and compact sizing                                                                                                                       | `kani-quick` on core PRs; `kani-compact` post-merge / `ci-full` |
| 7    | `Surfpool` & `mollusk-svm`                               | End-to-end runtime, rent, CPI, and transaction rollback on real sBPF v3                                                                                                                         | Every PR (`surfpool`)                                           |
| 8    | `qedsvm` (Lean 4) / Certora CVLR                         | Machine-checked theorems over the compiled sBPF v3 `.so` bytecode                                                                                                                               | Out-of-tree runner                                              |

<!-- {/pinaVerificationLadder} -->

Always test rejected and adversarial paths alongside happy paths: verify exact `ProgramError` codes and assert that failed instructions leave every account byte and lamport balance unchanged.

## Local test loops

For any project created with `pina init`:

```sh
cargo clippy --all-targets        # enforce scaffolded clippy.toml + [lints.clippy] defaults
pina lint                         # 7 compiler security lints (6 MIR + 1 HIR)
pina locks --deny-hotspots        # fail on unallowed write-lock hotspots
pina migrations check             # verify ABI manifest, transitions, and frozen pins
pina test --unit                  # fast native Rust / Mollusk tests (no SBF build)
pina test                         # builds SBPF v3 .so and runs isolated tests/surfpool
pina test --compatibility         # runs Surfpool suite against historical ABI fixtures
pina test --record-compute-units  # records compute-units.json for generated clients
```

Use `--filter <NAME>` with `pina test` or `pina test --unit` for focused runs. Never describe `pina test --unit` as an SBF or RPC test, and never treat a skipped SBF test as a pass when the `.so` artifact is missing.

- **Unit vs. integration test layout (`cdylib`-only scaffolds):** `pina init` places unit tests directly in `#[cfg(test)] mod tests` inside `src/lib.rs` (`cargo test --lib`) and keeps `tests/integration.rs` for integration and deploy-artifact tests (`cargo test --test integration`); `pina test --unit` runs both. When placing unit or Mollusk tests in a separate `tests/*.rs` file for a `cdylib`-only crate, include the program source with `#[path = "../src/lib.rs"] mod program;` rather than adding `lib` to `crate-type`.
- **Host `cargo clippy` and `clippy::large_stack_frames`:** `pina init` sets `large_stack_frames = "deny"` with `stack-size-threshold = 768` in `clippy.toml`. Pina's proc macros already scope `#[cfg_attr(not(target_arch = "bpf"), allow(clippy::large_stack_frames))]` on their generated sibling `impl`s so SBF builds and user handlers stay strictly checked. If a CPI-heavy user handler (or a multi-field/compact `pinapod` schema prior to `pinapod 0.4.13`) exceeds `768 B` in unoptimized host debug MIR, factor helper functions first or scope `#[cfg_attr(not(target_arch = "bpf"), allow(clippy::large_stack_frames))]` narrowly on that item while keeping `large_stack_arrays = "deny"` and SBF checks active.

For standalone Cargo checks (or multi-crate workspaces):

```sh
cargo build --all-features
cargo test --workspace --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

In the Pina repository itself, run commands inside `devenv shell` and format with `fix:format` or `dprint fmt` (never `rustfmt` directly).

If a command fails unexpectedly, run `pina doctor --json` first to separate missing toolchain prerequisites (Agave `cargo-build-sbf`, Surfpool via `pina tools install surfpool`, lint driver, Node/npx) from code defects.

## Writing Surfpool integration tests with `pina_test`

`pina_test` drives an isolated offline Surfpool instance (`OfflineSurfnet`, pinned `SURFPOOL_VERSION = "1.8.0"`) on dynamic loopback ports with deterministic teardown and SIMD-0449 + SIMD-0512 enabled by default:

- Start a harness with `ProgramTest::start(...)` (or `start_with_artifact`) and tear down cleanly with `.stop()`.
- Send transactions with `send`, `send_instruction`, `send_with_signers`, `send_instructions`, or `send_transaction` — these default to **SIMD-0385 Transaction v1** (`TransactionFormat::V1`) and automatically feed `pina test --record-compute-units` when `--record-compute-units` runs. Use `with_transaction_format(TransactionFormat::Legacy)` or `send_instructions_with_format` to test legacy wire compatibility.
- Keep test fixtures deterministic: use fixed `Keypair::new_from_array` seeds and stable addresses so recorded compute units and benchmarks stay reproducible.
- Exercise time-dependent logic with `time_travel_to_slot` / `time_travel_to_timestamp_millis`.
- Exercise ABI migrations with `install_historical_account`, `send_historical_instruction`, `snapshot_accounts`, `assert_accounts_match`, and `expect_historical_rejection_with_rollback`.
- Assert error codes with `assert_custom_error` and inspect logs or CU with `simulate_logs` / `simulate_compute_units`.

## SBF builds and CU regression checks

```sh
pina build
readelf -h target/deploy/<program>.so | grep Flags  # confirm Flags: 0x3 (SBPF v3)
pina profile --json -o baseline.json
# ... after changes and rebuild ...
pina profile compare baseline.json --fail-cu 100 --fail-percent 5
pina profile trace --instruction <name>
```

`pina build` invokes Agave `cargo-build-sbf --arch v3` with `bpf-entrypoint` (and `--lto` for `cdylib`-only crates), then refreshes the Codama IDL. Do not substitute a bare `--target bpfel-unknown-none` command unless the project explicitly opts into `sbpf-linker = true`.

## Fuzzing, Kani, Miri, and bytecode proofs

- **Fuzzing (`crates/pina_fuzz`)**: standalone `cargo-fuzz` workspace targeting `account_deserialize`, `parse_instruction`, and `migration_decode` over arbitrary untrusted byte slices.
- **Kani**: scaffold guard harnesses with `pina spec --format kani --instruction <name>`. In the Pina repository, run `devenv --profile kani shell -- test:kani:quick` and `test:kani:compact`.
- **Miri**: verifies host-testable pointer/aliasing paths without UB (`cargo miri test` where supported).
- **sBPF v3 bytecode proofs (`qedsvm` / Certora CVLR)**: export logical-PC traces via `pina profile trace --export-pcs <DIR>` and scaffold overlays via `pina spec --format qedoverlay` (or `--format cvlr` for out-of-tree Certora CVLR). Keep GPLv3/AGPL provers out-of-tree and state the trusted computing base honestly — no proof replaces an independent audit.

## Generated-artifact parity

After any change to a program's public surface (`#[account]`, `#[instruction]`, `#[event]`, `#[error]`, `#[pda]`, or `#[derive(Accounts)]`):

1. Regenerate the IDL and every configured client (`pina generate`).
2. Validate the Codama JSON and count parity (instructions, accounts, errors).
3. Compile and type-check every generated client (Rust, CPI, `rust-kit`, TypeScript, Dart, and CLIs).
4. Review the complete diff for unintended wire or API drift.

## Pre-handoff checklist

- Run `pina lint`, `pina locks`, `pina migrations check`, `pina verify audit-build`, and the repository's documented lint/format/docs/test suites.
- Ensure every added or modified Rust line is executed by a test (Pina enforces 100% patch coverage on pull requests).
- Add a changeset file under `.changeset/` when changing publishable crates or packages; never edit `CHANGELOG.md` / `changelog.md` directly and never publish or tag without explicit user approval.
