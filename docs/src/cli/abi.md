# Inspect ABI Schemas

`pina abi schema` prints the deterministic Draft 2020-12 JSON Schema for Pina's checked-in migration documents (`migrations/manifest.json` and `migrations/publications.json`).

## Usage

```bash
pina abi schema
pina abi schema --document manifest
pina abi schema --document publications
pina abi schema --document manifest --version 0.21
```

## Options

| Flag                      | Default    | Purpose                                                                                                |
| ------------------------- | ---------- | ------------------------------------------------------------------------------------------------------ |
| `--document <KIND>`       | `manifest` | Select `manifest` (`migrations/manifest.json`) or `publications` (`migrations/publications.json`).     |
| `--version <MAJOR.MINOR>` | Current    | Verify against the current `ABI_VERSION` this build writes; requesting any other version fails closed. |

## Output contract

- `stdout` receives only the stable, newline-terminated JSON Schema document, generated directly from the Rust types in `pina_abi` so the schema cannot drift from the code enforcing it.
- `stderr` receives errors (including the supported `ABI_VERSION` and `ABI_OLDEST_SUPPORTED` when an unsupported `--version` is requested).
- Exit code `0` on success, `1` on unknown document kind or unsupported version.

Redirect output directly to a file or pipe into any JSON Schema validator (Ajv, `jsonschema`, CI checks):

```bash
pina abi schema --document manifest > schemas/pina-manifest.schema.json
pina abi schema --document publications > schemas/pina-publications.schema.json
```

See [ABI Document Versioning](../migrations/abi-versioning.md) for the `abiVersion` compatibility contract.
