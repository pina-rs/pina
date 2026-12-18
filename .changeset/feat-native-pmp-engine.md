---
pina_cli: feat
---

# Add native Rust chunked PMP engine and paid-RPC support

- Add arbitrary-seed Program Metadata Program (PMP) PDA derivation, bounded zlib/raw metadata decoding, and chunked staging-PDA write planning (`Allocate`, chunked `Write`, `Extend`, `Close`) in `pina_cli::verify_anchor`.
- Add `export_unsigned_verify_txs_for_upgrade` for Squads and multisig verification transaction export across PMP and OtterVerify backends.
- Add `Cluster::from_rpc_target` supporting authenticated `https://` RPC endpoints with credential-redacting URL display.
