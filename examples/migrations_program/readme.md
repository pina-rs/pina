# `migrations_program`

End-to-end reference for Pina's framework-managed ABI migrations across fixed accounts, compact accounts, manual-handler migrations, versioned instructions, and versioned events.

## What this demonstrates

- **Auto-derived, self-describing `Migrate` route**: `#[discriminator(entrypoint, migrations_max_lamports = MAX_INLINE_MIGRATION_LAMPORTS)]` derives the reserved `0xff` migration instruction directly from `migrations/manifest.json` and dispatches any combination and count of `State`, `ManualState`, and `CompactState` accounts by discriminator under one shared per-instruction lamport budget (with optional trailing `max_steps: u8` chunking).
- **Fixed account migrations (`State`)**: automatic schema evolution checked against `migrations/manifest.json` and `migrations/publications.json`.
- **Compact account migrations (`CompactState`)**: variable-size header + tail transitions (`String<4>`, `Vec<u16, 2>`).
- **Manual-handler migrations (`ManualState`)**: custom transformation logic across multi-step growth (`u8` -> `u16` -> compact `String<5>`).
- **Versioned instructions (`UpdateInstruction`)**: `#[instruction(..., migrations)]` normalizes historical client payloads before the handler runs (`RelayInstruction` demonstrates opting out with `migrations = false`).
- **Versioned events (`ValueChangedEvent`)**: programs emit and decode only the current event schema while generated clients decode historical `<Event>V<n>` records.
- **Compatibility testing and fuzzing**: historical golden-byte fixtures under `tests/surfpool` plus a `fuzz/` wrapper crate consumed by `crates/pina_fuzz` (`migration_decode`).

## Run

```bash
cd examples/migrations_program
pina migrations status
pina test --unit
pina test --compatibility
pina generate
```
