# Manage External Tools

`pina tools` explicitly installs and inspects external binaries managed inside Pina's per-user cache, outside `PATH`.

```bash
# Install every tool managed by Pina (currently Surfpool v1.8.0).
pina tools install
pina tools install --all

# Install a specific tool into Pina's managed cache.
pina tools install surfpool

# Re-download and verify an already-installed managed binary.
pina tools install surfpool --force

# Inspect installation status and active resolution without downloading.
pina tools status
pina tools status --json

# Print the resolved executable path for scripts.
pina tools path surfpool
```

## Explicit-only installation

Pina never silently downloads Surfpool during `pina test`, `pina dev`, `pina rehearse`, `pina doctor`, or `pina_test`. Run `pina tools install surfpool` (or `pina tools install` / `pina tools install --all`) to download the pinned release supported by `pina_test`, verify its SHA-256 checksum against Pina's release manifest, extract the binary with strict archive validation, and place it atomically into Pina's managed per-user cache.

## Resolution order

Whenever `pina_test`, `pina dev`, `pina rehearse`, `pina doctor`, or `pina tools path surfpool` resolves Surfpool, Pina checks in order:

1. `PINA_SURFPOOL` environment variable override (silent).
2. Pina's managed per-user cache (`$PINA_SURFPOOL_CACHE_DIR/1.8.0/surfpool[.exe]`, or `<platform_cache_dir>/pina/surfpool/1.8.0/surfpool[.exe]`, silent).
3. `PATH` fallback — Pina emits a warning on stderr recommending `pina tools install surfpool` (or `PINA_SURFPOOL` to silence the warning).

If Surfpool is absent from all three locations, Pina fails with instructions to run `pina tools install surfpool` (or `pina tools install --all`) or set `PINA_SURFPOOL`.

## Cache directory

By default, Pina stores managed Surfpool binaries under:

- Linux: `${XDG_CACHE_HOME:-~/.cache}/pina/surfpool/<version>/surfpool`
- macOS: `~/Library/Caches/pina/surfpool/<version>/surfpool`
- Windows: `%LOCALAPPDATA%\pina\surfpool\<version>\surfpool.exe`

Set `PINA_SURFPOOL_CACHE_DIR` to override that root directory.

## Subcommands

| Subcommand                  | Purpose                                                               |
| --------------------------- | --------------------------------------------------------------------- |
| `pina tools install [TOOL]` | Download, verify, and install managed tools (`--all` and `--force`)   |
| `pina tools status`         | Inspect managed cache and active resolution (`--json` for automation) |
| `pina tools path <TOOL>`    | Print the resolved executable path to stdout                          |

Run `pina tools --help` for the authoritative command contract.
