# `pina_fuzz`

<p align="center">
	<img
		src="https://raw.githubusercontent.com/pina-rs/pina/main/.github/assets/logo.png"
		alt="Pina: a pineapple made from interlocking ribbons"
		width="140"
	>
</p>

<!-- {=cratePinaFuzzOverview} -->

`pina_fuzz` is the standalone `cargo-fuzz` harness workspace covering untrusted input decoding across Pina account deserialization (`account_deserialize`), instruction discriminator parsing (`parse_instruction`), and ABI migration decoding (`migration_decode`).

<!-- {/cratePinaFuzzOverview} -->

Targets security-critical deserialization and migration boundaries:

- **`account_deserialize`** — `PinaAccount::try_from_bytes` zero-copy account data validation.
- **`parse_instruction`** — instruction discriminator decoding with program-ID verification.
- **`migration_decode`** — generated fixed, compact, and instruction transitions over arbitrary historical bytes, plus current-only event decoding.

## Structure

```text
crates/pina_fuzz/
├── Cargo.toml                          # Marker library crate (excluded from workspace)
├── src/lib.rs                          # Crate documentation marker
└── fuzz/
    ├── Cargo.toml                      # Standalone cargo-fuzz crate depending on example fuzz wrappers
    ├── seed_corpus/                    # Inputs replayed before every CI fuzz run
    └── fuzz_targets/
        ├── account_deserialize.rs      # Fuzz PinaAccount validation
        ├── migration_decode.rs         # Fuzz every generated migration boundary
        └── parse_instruction.rs        # Fuzz parse_instruction
```

Because the example programs are `cdylib`-only, `fuzz/Cargo.toml` depends on the small `rlib` wrapper crates under `examples/*/fuzz/` (`counter_program_fuzz`, `role_registry_program_fuzz`, `migrations_program_fuzz`) so macro expansion runs inside each program's directory where `migrations/manifest.json` is discoverable.

## Running

Install `cargo-fuzz`:

```sh
cargo install cargo-fuzz
```

Run any target from `crates/pina_fuzz`:

```sh
cd crates/pina_fuzz
cargo fuzz run account_deserialize
cargo fuzz run parse_instruction
cargo fuzz run migration_decode
```

Replay the committed seed corpus and run all three targets with the same bounded smoke check used by CI:

```sh
devenv shell -- test:fuzz:smoke
```

CI gives each target 30 seconds of mutation time after replaying every committed seed (`PINA_FUZZ_SECONDS_PER_TARGET` adjusts local duration up to a 300-second cap). Generated corpus entries live under the ignored `fuzz/target/` directory; promote interesting inputs into `seed_corpus/<target>/` explicitly.

To reproduce a crash artifact:

```sh
cargo fuzz run account_deserialize <crash-file>
```

## Types under test

### Account deserialization (`account_deserialize`)

| Type             | Source                  | Size | Discriminator                             |
| ---------------- | ----------------------- | ---: | ----------------------------------------- |
| `CounterState`   | `counter_program`       | 11 B | `CounterAccountType::CounterState = 1`    |
| `RegistryConfig` | `role_registry_program` | 43 B | `RegistryAccountType::RegistryConfig = 1` |
| `RoleEntry`      | `role_registry_program` | 84 B | `RegistryAccountType::RoleEntry = 2`      |

### Instruction parsing (`parse_instruction`)

| Type                  | Source                  | Variants                                   |
| --------------------- | ----------------------- | ------------------------------------------ |
| `CounterInstruction`  | `counter_program`       | `Initialize = 0`, `Increment = 1`          |
| `RegistryInstruction` | `role_registry_program` | `Initialize = 0` through `RotateAdmin = 4` |

### Migration decoding (`migration_decode`)

| Type                | Source               | Boundary fuzzed                                         |
| ------------------- | -------------------- | ------------------------------------------------------- |
| `State`             | `migrations_program` | Fixed account multi-version migration                   |
| `ManualState`       | `migrations_program` | Manual-handler account migration                        |
| `CompactState`      | `migrations_program` | Compact account multi-version migration                 |
| `UpdateInstruction` | `migrations_program` | Versioned instruction normalization (`WORKING_SIZE`)    |
| `ValueChangedEvent` | `migrations_program` | Current-only event decoding (rejects stale/future data) |
