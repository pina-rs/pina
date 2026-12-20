# Test a Program

`pina test` keeps two deliberately different feedback loops.

```bash
# Fast host tests, including Mollusk instruction tests.
pina test --unit

# Build the real SBF program and run the generated Surfpool test package.
pina test

# Select tests by name in either layer.
pina test --filter initialize
pina test --unit --filter rejects_wrong_owner

# Verify migration history and run historical compatibility cases.
pina test --compatibility

# Measure every instruction and record the result in compute-units.json.
pina test --record-compute-units
```

## Default SBF workflow

The default command:

1. discovers the program from `--project` or the current directory;
2. builds the release SBF artifact with `bpf-entrypoint` enabled using Agave's `cargo-build-sbf --arch v3` driver (or `bpfel-unknown-none` when `pina.toml` sets `sbpf-linker = true`);
3. fails if the expected `.so` or `tests/surfpool` package is missing;
4. publishes the artifact at `target/deploy/<library-name>.so`;
5. sets `PINA_SBF_ARTIFACT` and runs the ignored test in `tests/surfpool`.

Projects created by `pina init` put the host-only `pina_test` dependency in a dedicated Cargo package under `tests/surfpool`. Its standalone workspace boundary isolates the host RPC test client from the program's Mollusk dependencies and SBF build. `pina_test` drives the external `surfpool` CLI as a managed offline subprocess over JSON-RPC rather than linking `surfpool-sdk` or `litesvm`. Surfpool is resolved in order: `PINA_SURFPOOL`, Pina's managed per-user cache (populated explicitly with `pina tools install surfpool` or `pina tools install --all`), and finally `PATH` (with a warning directing you to install Pina's pinned version). The generated test starts an isolated offline Surfnet on dynamic loopback ports in a temporary directory, deploys the explicit `.so` at a non-system declared program address, submits and confirms the starter `Initialize` instruction, and calls `ProgramTest::stop` before returning. `OfflineSurfnet` also stops itself through `Drop` (and a Unix lifeline supervisor on crash/Ctrl-C) if an assertion panics. This avoids fixed ports, background daemon processes, leaked validator instances, Surfpool SDK dependency conflicts, and host dependencies entering the on-chain artifact.

See [`pina tools`](./tools.md), Surfpool's official [CLI reference](https://docs.surfpool.run/toolchain/cli), and Surfpool's [getting-started guide](https://docs.surfpool.run/toolchain/getting-started).

Pina's prebuilt CLI supports more operating systems and CPU targets than Surfpool currently publishes. On a machine where the `surfpool` CLI is unavailable, `pina test --unit` remains available; the SBF integration command fails with install instructions instead of silently skipping or auto-downloading it.

## Unit mode

`--unit` runs `cargo test` without building SBF or requiring Surfpool. Pina intentionally leaves Cargo attached to the terminal in both test modes so filters, output, and interrupts behave like direct Cargo use. Keep pure logic and serialization tests native, and use Mollusk for fast instruction-level VM tests. Surfpool adds a real RPC boundary; it does not replace those faster layers.

## Compatibility mode

`pina test --compatibility` verifies the checked-in ABI history and transition hashes before it runs the default SBF workflow. It sets `PINA_COMPATIBILITY=1` for the Surfpool package. Use `pina_test::compatibility_mode()` to enable large historical fixture matrices.

Compatibility mode runs the complete Surfpool suite. Do not use the signal to skip current-flow tests.

Build historical cases with `HistoricalAccount` and `HistoricalInstruction`. These types preserve golden bytes from a released version. `ProgramTest::install_historical_account` installs old account data directly. `ProgramTest::send_historical_instruction` submits the old payload and positional account metas to the latest SBF artifact.

For a rejected migration, call `ProgramTest::expect_historical_rejection_with_rollback`. The helper accepts only a program-execution failure. It then compares each protected account with its exact pre-transaction state.

## Recording compute units

Most transactions request the runtime's default compute unit limit, and priority fees are charged per requested unit, so they pay for units they never use. Your Surfpool suite already runs every instruction against the real program, so it can measure what each one costs.

`pina test --record-compute-units` runs the complete Surfpool suite exactly as `pina test` does. While it runs, `pina_test` simulates each single-instruction transaction that `ProgramTest::send`, `send_instruction`, `send_with_signers`, or `send_transaction` submits to the program. When the whole suite passes, Pina writes `compute-units.json` beside the program's `Cargo.toml`:

```json
{
	"schemaVersion": 1,
	"measurement": "surfpool-simulation-max",
	"artifactSha256": "cd4f4344ca04f181016a16b7694b3ef10a93703e7c259c0be852807df8033614",
	"instructions": {
		"increment": {
			"computeUnits": 379,
			"samples": 5
		},
		"initialize": {
			"computeUnits": 1704,
			"samples": 6
		}
	}
}
```

- Each instruction keeps the most compute units any **successful** sample consumed. A transaction that fails usually stops early, so failed samples never count.
- Samples are attributed by the program's full discriminator, whatever its width.
- An instruction no successful test sent is left out, and the command names it. Its clients keep requesting the runtime default until a test exercises it.
- `artifactSha256` identifies the SBF build the suite measured. `pina generate` warns when `target/deploy/<library-name>.so` is a different build, so you know to record again.

The suite runs unfiltered: `--record-compute-units` conflicts with `--unit` and `--filter`, because a partial run would drop the measurements of the tests it skipped. A failing suite writes nothing.

The recording build never reads the existing `compute-units.json`, because the run replaces it. After you rename or remove an instruction, record again: a plain `pina test`, `pina build`, or `pina idl` warns about the stale entry and ignores it, and `pina generate` refuses to run until it is gone.

Commit `compute-units.json` with the clients it produced. The file is deterministic, so recording again without changing the program produces no diff. `pina generate` turns each measurement into the limit the generated clients request; see [compute unit limits](./generate.md#compute-unit-limits).

## Options

| Option                   | Meaning                                                                        |
| ------------------------ | ------------------------------------------------------------------------------ |
| `-p, --project <DIR>`    | Project directory or a directory below it                                      |
| `--unit`                 | Run only native Rust and Mollusk tests                                         |
| `--compatibility`        | Enable historical fixtures in the complete SBF test suite                      |
| `-f, --filter <FILTER>`  | Pass a test-name filter to Cargo                                               |
| `--record-compute-units` | Measure every instruction in the complete suite and write `compute-units.json` |

Run `pina test --help` for the authoritative command contract.
