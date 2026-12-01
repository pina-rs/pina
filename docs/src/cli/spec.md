# `pina spec`

Generate formal specification cards and verifier skeletons directly from a Pina program's parsed source IR, migration envelopes, and static write-lock report.

```text
pina spec [OPTIONS]
```

```bash
pina spec
pina spec --project ./examples/counter_program
pina spec --format kani --instruction increment
pina spec --format qedoverlay --output ./proofs/prop_amm.qedoverlay.toml
pina spec --format cvlr --output ./certora/spec.rs
pina spec --format json
```

`pina spec` reads the program's `#[account]`, `#[pda]`, `#[instruction]`, `#[derive(Accounts)]`, and `#[error]` declarations together with `migrations/manifest.json` and [`pina locks`](./locks.md) write-lock contention analysis. It computes exact byte offsets for every PinaPod account field (including discriminator and migration-version envelope widths) and emits reviewable starting artifacts for Pina's [Provable Programs](../provable-programs.md) workflow.

## Output formats

Select the output format with `--format <FORMAT>` (default: `markdown`):

| Format       | Purpose                                                                                             |
| ------------ | --------------------------------------------------------------------------------------------------- |
| `markdown`   | Human-readable [Spec Cards](../specs/index.md) with byte layouts, constraints, conflicts, and TCB   |
| `kani`       | `#[cfg(kani)]` iff entrypoint-guard harnesses and a negative-test checklist per instruction         |
| `qedoverlay` | `qedsvm` v0.11.0 `.qedoverlay.toml` scaffold plus account field offset hints for bytecode lifting   |
| `cvlr`       | Certora Solana Prover CVLR `#[rule]` skeletons (out-of-tree GPLv3 verifier; never vendored in Pina) |
| `json`       | Stable, versioned (`schemaVersion: 1`) machine-readable `ProgramSpec` document                      |

Use `--instruction <NAME>` (matched in any case style, such as `direct_transfer` or `DirectTransfer`) to focus the rendered specification on a single instruction.

## Explicit `TODO(human)` invariants

`pina spec` extracts **structural** facts from the program source — account discriminators, migration envelope widths, exact PinaPod field offsets and sizes, PDA seed formulas, signer/writable/optional flags, declarative `#[pina(validate(...))]` rules, custom error codes, and write-lock hotspots.

It deliberately **never guesses economic policy**. Conservation laws, fee caps, authorization semantics, and state-machine invariants are emitted as explicit `TODO(human)` markers so engineers and auditors fill in the intended business logic rather than validating a tautology.

## Output and safety

- When `--output <FILE>` is omitted, the rendered specification is printed directly to `stdout` and `stderr` stays empty on success, so pipelines such as `pina spec --format json | jq .` work cleanly.
- When `--output <FILE>` is passed, `pina spec` creates missing parent directories, refuses any destination path traversing a symbolic link or reparse point, writes the file atomically, prints progress to `stderr`, and prints only the written path to `stdout`.
- Operational errors (missing project, unparseable source, unknown `--instruction`, symlinked or unwritable `--output`) exit with status `1`. Invalid CLI flags exit with status `2`.

## Agent JSON

```bash
pina spec --project ./examples/counter_program --format json | jq '{schemaVersion, program, accounts: [.accounts[].name], instructions: [.instructions[].name]}'
```

The JSON document (`schemaVersion: 1`) contains:

- `program` and `publicKey`
- `accounts`: each `#[account]` type's `name`, `discriminator`, `discriminatorBytes`, `migrationVersionBytes`, `compact`, `pda`, `totalSize`, `docs`, and `fields` (`name`, `type`, `offset`, `size`, `docs`)
- `pdas`: each `#[pda]` derivation's `name` and `seeds`
- `instructions`: each instruction's `specId`, `name`, `rustName`, `discriminator`, `discriminatorBytes`, `migrationVersionBytes`, `docs`, `accounts` (with `index`, `name`, `writable`, `signer`, `optional`, `isPda`, `pda`, `fixedAddress`, `constraints`, `docs`), `arguments` (with exact wire `offset` and `size`), and `conflicts`
- `errors`: each `#[error]` variant's `name`, `code`, and `docs`
- `hotspots`: every fixed-address write-lock hotspot reported by `pina locks`
