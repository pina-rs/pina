# Spec Cards

A **Spec Card** turns prose from Pina's [Security Model](../security-model.md) and [Production Readiness](../production-readiness.md) guide into explicit, reviewable invariants tied directly to the verification layers that enforce them. Generate a starting Spec Card or verifier skeleton for any Pina program with [`pina spec`](../cli/spec.md), and see [Provable Programs](../provable-programs.md) for the end-to-end verification workflow.

Every Spec Card states:

1. **Invariant ID & statement** — preconditions, postconditions, conservation laws, and exact error behavior.
2. **Code surface** — the exact framework helper or instruction handler constrained by the invariant. Never claim a proof about a helper that the deployed entrypoint never calls.
3. **Verification matrix** — which layers enforce the invariant (`type/macro`, `pina lint`, `Miri`, `proptest` / `pina_fuzz`, `Kani`, `Surfpool`, or sBPF v3 bytecode proofs via `qedsvm` / Certora).
4. **Trusted computing base (TCB) & non-goals** — what remains assumed and outside the claim.

## Pina's verification ladder

| Layer                                      | What it catches                                                                                                                                                                                                                  | Scope & limits                                                                    |
| ------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------- |
| `PinaPod`, `#[account]`, & Tier-1 types    | Invalid booleans, UTF-8, option tags, discriminators, lengths; privilege/aliasing violations via capability handles, Token-2022 extension policies, zeroed/non-closable closes, `InstructionsView`, and discriminator collisions | Compile-time & decode-boundary invariants; does not express economic policy       |
| `#[pina(validate(...))]`                   | Out-of-range numeric/length values and cross-field rules at decode                                                                                                                                                               | Runs at decode/init/update boundaries; post-mutation checks remain explicit       |
| Clippy (`clippy.toml`) & `overflow-checks` | Unchecked arithmetic, oversized SBF stack frames (`stack-size-threshold = 768`), raw `bytemuck::*` casts, `is_on_curve` signer checks, unchecked sysvars                                                                         | Stable-Rust scaffolded defaults; enforces safe primitives, not protocol logic     |
| `pina lint` (7 compiler lints)             | Borrow guards across CPI, unused borrow guards, unbounded remaining-account loops, canonical PDA bump dominance, post-CPI balance reloads, dynamic CPI target checks, raw sysvar asserts                                         | CFG/dataflow proofs over MIR (6 lints) and HIR (1 lint); not economic invariants  |
| `Miri`                                     | Undefined behavior, aliasing, alignment violations in `unsafe` paths                                                                                                                                                             | Host execution on tested inputs; does not execute Solana syscalls                 |
| `proptest` & `pina_fuzz`                   | Edge-case parser crashes, round-trip drift, stateful sequence bugs                                                                                                                                                               | Randomized sampling; cannot guarantee absence of unreached counterexamples        |
| `Kani`                                     | Exhaustive bit-precise proofs over guards, arithmetic, bounded states                                                                                                                                                            | Bounded model checking; assumes host account stubs and does not model SVM runtime |
| `Surfpool` / `mollusk-svm`                 | End-to-end runtime, rent, CPI, and transaction rollback behavior                                                                                                                                                                 | Finite test scenarios on the real sBPF v3 binary                                  |
| sBPF v3 bytecode proofs                    | Machine-checked theorems over the compiled `.so` instructions                                                                                                                                                                    | Path- or rule-scoped; trusts the verifier's ISA/syscall model and kernel          |

## Explicit scope, TCB, and non-goals

Keep these boundaries explicit on every program built with Pina:

- **Proofs do not replace an independent security audit.** A machine-checked proof (`0 sorry`, `0 custom axioms`, or a passing Kani harness) only holds for the exact property stated under its model.
- **Bytecode proofs are path- or rule-scoped.** Tools such as `qedsvm` and Certora Solana Prover verify selected paths or rules on compiled sBPF v3 ELF files; they do not automatically verify an entire arbitrary control-flow graph.
- **Source-level provers assume the runtime and compiler.** Tools such as Kani and Harmonic Aristotle reason about Rust source/MIR with assumed syscall contracts and do not verify CPI callees.
- **License boundaries stay clean.** Pina is Apache-2.0. External verification tools under copyleft licences (such as AGPL-3.0 runtime models or GPLv3 provers) are never vendored into Pina workspace crates; they run only as out-of-tree external checkers.
- **Benchmarks stay apples-to-apples.** Pina's [Framework Comparison](../framework-comparison.md) measures identical programs across frameworks in the same Mollusk harness; numbers from unrelated experimental compilers (such as `lean-svm`'s example table) are never mixed into it.

## Available Spec Cards

- [Framework Invariants](./framework-invariants.md) — core guarantees in `crates/pina`
- [Counter Program](./counter-program.md) — `examples/counter_program` (`Initialize`, `Increment`)
- [Transfer SOL Program](./transfer-sol-program.md) — `examples/transfer_sol_program` (`CpiTransfer`, `DirectTransfer`)
- [Prop AMM Program](./prop-amm-program.md) — `examples/prop_amm_program` (`Initialize`, `Update`, `RotateAuthority`)
- [Escrow Program](./escrow-program.md) — `examples/escrow_program` (`Make`, `Take`, `Cancel`)
- [Verified Build Specification (`pina-verify/v1`)](./verify.md) — open, Pina-independent verified-build, schema, on-chain anchoring, and trust-verdict specification
