---
pina: fix
pina_abi: fix
pina_cli: fix
pina_lints: fix
pina_macros: fix
---

# Fix P0 ABI, migration, CLI, and lint bugs

- Zero-fill newly grown bytes in `apply_first_effect` when pre-funded accounts resize on step 1, eliminating potential realloc residue.
- Move the stale instruction migration workspace array into a `#[cold] #[inline(never)]` helper so current-version instructions allocate zero stack workspace on the hot path.
- Eliminate redundant destination validation passes per migration step by committing the version byte before running a single validation pass.
- Report `PinaProgramError::MigrationRequired` (instead of `InvalidAccountSize` or `InvalidAccountData`) when loading stale resized fixed or compact migrated accounts, with zero overhead for non-migrated accounts.
- Gate `InstructionEnvelopeGate` strictly on `#[discriminator(entrypoint)]` enums, reject trailing garbage bytes on current zero-field instructions, and eliminate $O(R \times E)$ `process_versioned` monomorphization in `#[discriminator(entrypoint)]`.
- Share CRLF-normalized transition source hashing (`pina_abi::sha256_normalized_source`) between `pina_cli` and `pina_macros`, preserve module-qualified user types in historical ABI rendering, and remove redundant `manifest.validate()` calls.
- Make `SchemaConsts` track file-based module paths, ignore `#[cfg(test)]` items/modules, keep qualified lookups resolvable on bare-name collisions, and replace the immortal `OnceLock` proc-macro cache with an mtime-checked `Mutex` cache.
- Detect mixed-width byte-prefix discriminator collisions in both `pina_cli` and `pina_lints`.
- Compare canonical wire types on `--rename`, include presence bytes in optional compact tail offset comments, accept legacy `pina migrations make` automatic headers, verify on-chain account `owner` in `pina migrations inspect`, resolve instruction account slots via `ProgramIr` in `pina migrations status` cost previews, align `build_reproduce_instructions` to `VerifyDriver`, fix `pina lint` `--features bpf-entrypoint` / `--locked` handling and concurrent staging filenames, and match exact path segments in `pina_lints::shared::should_skip_def_path`.
