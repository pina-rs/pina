---
pina_cli: minor
pina_codama_renderer: patch
pina_cpi_renderer: patch
---

#### Add native RPC verify check and shrink CLI binary

- Route `pina verify check` natively over JSON-RPC without requiring an external `solana-verify` binary, supporting BPF Loader v2, Upgradeable BPF Loader v3 (`Program`/`ProgramData` and pre-deploy `--buffer` accounts), Loader v4, SBPF ELF64 inspection, and structured `--json` output (keeping `--solana-verify` as an explicit legacy escape hatch).
- Adopt Solana's canonical `mainnet` cluster name and `https://api.mainnet.solana.com` endpoint across `pina_cli` while continuing to accept `mainnet-beta` as a backwards-compatible alias.
- Shrink the `pina` CLI release binary by over 1.5 MiB (-7.2% unstripped / -6.3% stripped) by replacing heavy `comfy-table`, `termimad`, `http`, and `solana-pubkey` dependencies in the CLI/renderers with lightweight helpers and eliminating duplicate Codama `RootNode` serde monomorphizations.
