# Provable Programs

Pina is designed so you can layer formal verification onto real `no_std` Solana programs without rewriting your codebase in an experimental language or sacrificing binary size and compute-unit discipline.

Rather than promising a single "prove my whole program" button, Pina treats its existing surface — `PinaPod` layouts, `!Copy` capability handles, typestate Token-2022 extension policies, `#[pina(validate(...))]` rules, scaffolded Clippy + `overflow-checks = true` defaults, Codama IDLs, `pina lint` (7 compiler security lints), `pina locks`, `pina profile trace`, and `pina spec` — as the structured boundary you specify and verify against.

## The verification ladder

Adopt layers from the bottom up. Each tier catches a different class of defect and shrinks what higher tiers have to assume:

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

See [Spec Cards](./specs/index.md) and [ADR 0006: Use layered verification in CI](./adrs/0006-verification-layers-in-ci.md) for how each tier is gated and why external provers stay out-of-tree.

## Step 1: Generate Spec Cards and verifier skeletons

Start every security-critical program by generating a baseline Spec Card and verifier skeletons from the parsed program source:

```bash
# Human-readable Spec Card with exact byte offsets and write-lock hotspots
pina spec --project ./examples/counter_program --output ./docs/spec.md

# Kani iff entrypoint-guard harness skeleton for one instruction
pina spec --project ./examples/counter_program --format kani --instruction increment

# qedsvm v0.11.0 overlay scaffold with account field offsets
pina spec --project ./examples/prop_amm_program --format qedoverlay --instruction update

# Certora Solana Prover CVLR rule skeleton (external GPLv3 tool)
pina spec --project ./examples/transfer_sol_program --format cvlr

# Machine-readable JSON for custom tooling or agents
pina spec --project ./examples/counter_program --format json
```

Fill in every `TODO(human)` economic invariant — conservation of value, authority rotation rules, fee bounds, and state-machine monotonicity — before writing proofs. See [`pina spec`](./cli/spec.md) and the worked [Spec Cards](./specs/index.md) for `counter_program`, `transfer_sol_program`, `prop_amm_program`, and `escrow_program`.

## Step 2: Prove guards and arithmetic with Kani

Pina ships bit-precise Kani proof harnesses under `crates/pina/src/verification/` (`guards.rs`, `entrypoint.rs`, `zero_copy.rs`, and `compact.rs`) covering:

- checked lamport transfer conservation (`checked_send_balances`, matching the production `send_owned` path),
- zeroed-close lamport preservation (`checked_close_balances`),
- PDA canonical-bump and seed-length invariants (`validate_pda_seeds`),
- LEMMA-style `iff` entrypoint-guard and precondition models (proving the guard layer accepts an invocation if and only if every required signer, writable, owner, length, and discriminator predicate holds; post-guard failure conditions such as `checked_send_balances`'s `InsufficientFunds` and `ArithmeticOverflow` are proved separately), and
- bounded compact-layout sizing and state-machine invariants.

Run the Kani suites locally inside the Kani profile (`test:kani:quick` also runs on every core pull request in CI, while `test:kani:compact` runs post-merge and in `ci-full`):

```bash
devenv --profile kani shell -- test:kani:quick
devenv --profile kani shell -- test:kani:compact
```

Pair Kani with stateful `proptest` suites (such as `crates/pina/tests/prop_stateful.rs` and `crates/pina/tests/prop_utils.rs`) that exercise arbitrary multi-instruction sequences and verify that rejected operations leave every account byte and lamport balance untouched.

## Step 3: Prove compiled sBPF v3 bytecode with `qedsvm` (Lean 4)

Source-level proofs reason about Rust MIR and therefore trust `rustc`, LLVM's sBPF backend, and the linker. To close that gap on critical paths, Pina exports logical-PC traces straight from `mollusk-svm` register tracing for [`qedsvm`](https://github.com/hargup/qedsvm) (MIT), which lifts compiled sBPF v3 `.so` instructions into Lean 4 Hoare triples and checks them with the Lean 4 kernel:

```bash
# 1. Build sBPF v3, run Mollusk register-tracing tests, and export logical .pcs files
pina profile trace --project ./examples/transfer_sol_program --export-pcs ./target/pcs

# 2. Run the reproducible out-of-tree Lean 4 bytecode verification script
QEDSVM_DIR=/path/to/qedsvm node scripts/verify-bytecode-proofs.ts --json
```

Why logical PCs matter: even on sBPF v3 (`e_flags = 0x3`), LLVM emits 16-byte two-slot `lddw` (`0x18`) instructions for 64-bit immediates (such as 8-byte program-ID chunks). Mollusk records raw 8-byte slot PCs, whereas `qedsvm` indexes decoded instructions logically. `pina profile trace --export-pcs` maps every traced slot through `pina_profile::trace::LogicalPcMap` so PCs never drift after an `lddw`.

The repository's reproducible runner verifies three concrete sBPF v3 paths with `0 sorry` and only standard Lean 4 kernel axioms (`propext`, `Classical.choice`, `Quot.sound`):

- `transfer_sol_program::DirectTransfer` — `PinaTransferSolDirectHappy_lifted_spec` and `PinaTransferSolDirectHappy_balance_correct` (exact `sender.lamports - amount` and `recipient.lamports + amount` with `r0 = 0`),
- `prop_amm_program::Update` — `PropAmmProgramUpdate_lifted_spec` (via `qedrecover` `qedmeta.toml`, proving `oracle.price` at data offset `34` equals `new_price` while preserving `oracle.authority` within `CU 92 <= 120`), and
- `prop_amm_program::RotateAuthority` — `PinaPropAmmRotateHappy_lifted_spec`.

Known `qedsvm` v0.11.0 limits (documented transparently in each [Spec Card](./specs/index.md)):

- `sol_sha256` with `n_vals > 1` (used by `load_pda_mut` in `counter_program::Increment`) is not yet modeled in `qedsvm` v0.11.0.
- `qedsvm` proofs are **path-scoped** to the traced execution paths; pair them with Kani, `proptest`, and Surfpool negative tests for rejection-path coverage.

## Out-of-tree source and bytecode provers

Because Pina is **Apache-2.0**, external verification tools with copyleft licenses or heavy toolchains are never vendored into Pina workspace crates:

- **Certora Solana Prover (CVLR, GPLv3):** Use `pina spec --format cvlr` to scaffold rule files in a separate verification repository or out-of-tree directory and invoke `certoraSolanaProver` against your compiled sBPF `.so`.
- **Rust-to-Lean source provers (e.g., Harmonic Aristotle / Charon + Aeneas workflows):** Target pure `no_std` core helpers (such as `checked_send_balances`, `checked_close_balances`, or protocol pricing math) extracted from your instruction handlers. Source provers still assume `rustc`/LLVM codegen and syscall semantics, so pair them with Surfpool tests or bytecode proofs for the deployed `.so`.
- **Runtime specifications (e.g., `asymmetric-research/lean-svm`, AGPL-3.0):** Never vendor AGPL runtime models into Apache-2.0 Pina crates.

## Why Pina stays in `no_std` Rust instead of rewriting in `lean-svm`

Anatoly Yakovenko's [`aeyakovenko/lean-svm`](https://github.com/aeyakovenko/lean-svm) (Apache-2.0) demonstrates compiling Lean directly to sBPF v3 ELFs, and its small example binaries are compact. However, Pina intentionally remains a `no_std` Rust framework and uses Lean 4 for **out-of-tree bytecode verification** rather than as its implementation compiler:

1. **Unaudited research compiler:** `aeyakovenko/lean-svm` is explicitly an unaudited personal research project, and independent analyses (such as LEMMA) have documented silent miscompilations where the emitted sBPF differs from the Lean semantics.
2. **Mixed compute-unit results:** On the author's own published examples, compiled Lean programs are often slightly higher in compute units than a tight `no_std` Rust baseline on Counter and Vault workloads, so rewriting Pina's runtime in Lean does not offer an across-the-board CU win.
3. **Apples-to-apples benchmark hygiene:** Pina's [Framework Comparison](./framework-comparison.md) compares identical programs in the same Mollusk harness; numbers from experimental compilers on different workloads are never mixed into it.

## Trusted computing base and audit boundary

No automated proof layer replaces an independent security audit:

- **Kani** proves properties over Rust MIR with bounded inputs and host account stubs; it assumes the Solana runtime, CPI callees, and `rustc`/LLVM codegen.
- **`qedsvm` / Certora** remove `rustc`/LLVM from the TCB for the proved sBPF v3 binary, but still trust their sBPF ISA/syscall model, their lifting/SMT/Lean kernel, and the accuracy of the human-written specification.
- **`pina spec`** automates layout offsets, account slots, PDA seeds, and lock hotspots; humans remain responsible for stating and auditing protocol economics.
