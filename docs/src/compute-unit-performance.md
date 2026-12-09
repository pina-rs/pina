# Compute-unit performance

Pina tracks four performance signals on every pull request:

- **Instruction compute units**: the ignored Surfpool suite records exact runtime compute units for every exercised example instruction against copied base and head ELFs. Focused Mollusk fixtures cover security-sensitive behavior changes that need exact outcome checks.
- **Static whole-program profiles and binary sizes**: `pina profile` records static CU estimates, deployed ELF size, `.text` size, and syscall counts for every top-level example program with a `bpf-entrypoint` feature.
- **CLI timings**: Hyperfine compares representative base and head CLI commands (`scripts/benchmark-cli.ts`).
- **Host benchmarks**: `crates/pina/tests/benchmarks.rs` compares medians for performance-sensitive host operations.

The comparison uses `base - head`. A positive score is an improvement because the head consumes fewer compute units or bytes. A negative score is a regression.

The jobs run in parallel and update one sticky pull-request comment. Each section keeps its summary visible and collapses the full table in a details block. CLI and host timings are advisory because hosted-runner timing is noisy; instruction CU and binary size enforce the configured policy.

## Measuring your own program

Measure static whole-program cost and section sizes from any compiled SBF binary, or trace exact per-line compute units from a Mollusk suite:

```sh
pina profile target/deploy/my_program.so
pina profile target/deploy/my_program.so --json
pina profile trace --project .
```

See [`pina profile`](./cli/profile.md) for flamegraph output, `--export-pcs` trace export, and JSON output fields, and [Framework comparison](./framework-comparison.md) for cross-framework size and CU measurements across tiny (`hello`), small (`counter`), medium (`vault`), and large (`treasury`) programs.

## Pull request policy

Instruction cases with the same result fail on every unapproved increase. A reviewed redesign can add an exception to `runtimeCuApprovals`, recording the full PR `baseRevision`, measured `base`, approved maximum `head`, and a `reason`. It applies only to that base commit and measured value, then expires when the base changes. Binary growth is independently gated through `binarySizeApprovals`; a CU exception does not permit size growth. See [CI and releases](./ci-and-releases.md) for the exception format.

When base and head have different success outcomes, the report labels the case as a behavior change rather than comparing unlike execution paths as a speedup or regression. Security-sensitive cases also declare their required head outcome in `runtimeExpectedOutcomes`, so an accidental rejection-to-success change fails CI.

Static profiles warn when both the absolute and percentage warning thresholds are reached, and fail when both failure thresholds are reached. Smaller static increases stay visible as regressions. Programs and instructions are discovered automatically from the head checkout: head-only items create new baselines, while missing head measurements fail CI.

A Surfpool batch that exits nonzero fails the head measurement, with one exception: when every test binary in the batch printed `test result: ok` and every instruction case the batch owns has at least one sample, the exit came from the Surfpool runtime shutting down after the measurements landed. The report records that batch under `incompleteTeardowns` and lists it as a tolerated teardown exit instead of failing. A failed test, a binary that died before its summary, or a case without samples still fails.

The workflow uploads the reports, manifests, copied ELF files, and SHA-256 hashes as CI artifacts. This provenance prevents a successful report from silently describing a stale or different binary.

## Run the comparison locally

Run the complete base-versus-head comparison from the repository root:

```sh
devenv shell -- report:cu:compare:main
```

Run only the current all-example static profile set:

```sh
devenv shell -- profile:cu:tracked
```

Reports are written under `target/cu/`. The Markdown report is intended for review; the JSON report is the machine-readable source for later analysis.
