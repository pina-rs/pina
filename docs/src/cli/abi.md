# Inspect ABI Schemas and Layouts

`pina abi` inspects Pina's ABI documents (`migrations/manifest.json` and `migrations/publications.json`).

## `pina abi schema`

Prints the deterministic Draft 2020-12 JSON Schema for Pina's checked-in migration documents.

### Usage

```bash
pina abi schema
pina abi schema --document manifest
pina abi schema --document publications
pina abi schema --document manifest --version 0.22
```

### Options

| Flag                      | Default    | Purpose                                                                                                |
| ------------------------- | ---------- | ------------------------------------------------------------------------------------------------------ |
| `--document <KIND>`       | `manifest` | Select `manifest` (`migrations/manifest.json`) or `publications` (`migrations/publications.json`).     |
| `--version <MAJOR.MINOR>` | Current    | Verify against the current `ABI_VERSION` this build writes; requesting any other version fails closed. |

### Output contract

- `stdout` receives only the stable, newline-terminated JSON Schema document, generated directly from the Rust types in `pina_abi` so the schema cannot drift from the code enforcing it.
- `stderr` receives errors (including the supported `ABI_VERSION` and `ABI_OLDEST_SUPPORTED` when an unsupported `--version` is requested).
- Exit code `0` on success, `1` on unknown document kind or unsupported version.

Redirect output directly to a file or pipe into any JSON Schema validator (Ajv, `jsonschema`, CI checks):

```bash
pina abi schema --document manifest > schemas/pina-manifest.schema.json
pina abi schema --document publications > schemas/pina-publications.schema.json
```

## `pina abi layout`

Prints every tracked contract version's physical byte layout, field byte ranges, compact tail descriptors, and `schemaSha256` directly from `migrations/manifest.json`.

### Usage

```bash
pina abi layout
pina abi layout --project ./programs/counter_program
pina abi layout --json
```

### Options

| Flag                  | Default           | Purpose                                                                 |
| --------------------- | ----------------- | ----------------------------------------------------------------------- |
| `-p, --project <DIR>` | current directory | Directory inside the project used to locate `migrations/manifest.json`. |
| `--json`              | off               | Emit the computed layout report as a machine-readable JSON document.    |

### Output contract

- `stdout` receives an aligned text layout table by default, or with `--json` a camelCase JSON document containing `abiVersion`, `programId`, `versionType`, and `contracts[]` (each with `identity`, `kind`, `rustName`, `envelope`, `discriminatorBytes`, `versionBytes`, and `versions[]` holding `version`, `layout`, `schemaSha256`, `headerBytes`, optional `fixedTotalBytes`, `maxTotalBytes`, and `fields[]` with `name`, `rustType`, `offset`, `size`, and optional `tail`).
- `stderr` receives project-discovery or manifest-loading errors.
- Exit code `0` on success, `1` when the project or `migrations/manifest.json` cannot be loaded or validated.

Compile-time layout size checks and `ABI_VERSION` / `SCHEMA_SHA256` constants are emitted directly by Pina's macros on every tracked struct, and `pina abi layout` provides on-demand human and JSON inspection of the manifest's computed layouts.

See [ABI Document Versioning](../migrations/abi-versioning.md) for the `abiVersion` compatibility contract.
