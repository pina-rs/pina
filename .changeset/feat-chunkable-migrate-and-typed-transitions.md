---
pina: breaking
pina_abi: breaking
pina_cli: breaking
pina_codama_renderer: breaking
pina_macros: breaking
pina_skill: patch
---

# Self-describing chunkable Migrate and typed transitions

- Replace fixed positional `Migrate` slots with a self-describing, chunkable `Migrate` instruction (`[payer, systemProgram, ...accounts]` in any order with arbitrary repeated account instances and an optional trailing `max_steps: u8` byte `1..=255`).
- Add `MigrateAccount::invoke_chunked` / `invoke_signed_chunked`, `AccountMigrationOutcome::PartiallyMigrated`, `parse_migrate_max_steps`, `MigrateContext::with_max_steps` / `for_each_account`, and `MigrateSlot::with_data` / `migrate`, removing `MigrateContext::run_optional`.
- Route the reserved `Migrate` instruction from the cold fallback/error arm of generated entrypoints and move the stale migration ladder into a single cold out-of-line helper so normal business instructions pay zero `Migrate` check overhead.
- Upgrade manual migration transitions (`<= MAX_MIGRATION_WORKSPACE` = 1,024 bytes) to typed `From` / `To` / `ToPatch<'_>` / `CompactMigrationWriter` (`Writer<'_>`) handles with automatic discriminator preservation, while keeping a raw `data: &mut [u8]` fallback for accounts above 1,024 bytes.
- Update generated TypeScript (`getMigrateInstruction`), Dart (`getMigrateInstruction`), and Rust (`Migrate`) clients to accept `accounts` and optional `maxSteps` / `max_steps`.
