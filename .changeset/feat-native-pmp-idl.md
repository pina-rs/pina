---
pina_cli: breaking
---

# Native Rust PMP IDL client and environment CLI flags

- Replace the Node.js/`npx` `@solana-program/program-metadata` subprocess dependency in `pina idl fetch/diff/publish` (removing `--npx`) with Pina's native Rust Program Metadata Program client over JSON-RPC, supporting chunked staging-PDA writes, `--allow-mainnet`, and authenticated HTTPS RPC URLs.
- Wire `--env <NAME>` across `pina deploy`, `pina rehearse`, `pina verify`, and `pina idl`, add `pina deploy --build --verify`, track `PendingPublication` on `pina deploy --buffer-only`, and normalize `--allow-mainnet`, `--authority`, `--project`, and `--cluster` flag aliases.
- Switch client manifest TOML loading to direct `toml::Value` lookup and box large `Commands` variants to reduce CLI binary size.
