---
pina_abi: feat
pina_cli: feat
---

# Add project environments and buffer publication tracking

- Add `[environments.<name>]` (`cluster`, `rpc_url_env`, `program_id`, `upgrade_authority`, `payer`, `deploy_mode`, `freeze_migrations`, `verifiable`, `publish_idl`, `anchor_verify`) and `[release]` sections to `pina.toml`.
- Add optional `environment` and `bufferAddress` fields to `pina_abi::PublicationReceipt` and `PendingPublication`, along with updated Draft 2020-12 JSON Schema fixtures.
- Extend `pina_cli::migrations` publication ledgers to support non-freezing environment publications and staged buffer finalization.
- Switch `pina.toml` and fast `Cargo.toml` manifest parsing to direct `toml::Value` traversal for smaller CLI binary size.
