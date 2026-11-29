# Security boundaries

`pina_test` is a host-only integration-test utility. Its supported path starts an isolated `OfflineSurfnet` subprocess via the external `surfpool` CLI (`--offline --host 127.0.0.1 --no-tui --no-studio --no-deploy --db :memory:` in a private temporary directory), deploys a local SBF artifact, and sends transactions only to the loopback JSON-RPC endpoint allocated for that instance. It must not be linked into an SBF program or used to connect to an upstream network.

Because `pina_test` drives the `surfpool` CLI over JSON-RPC instead of linking `surfpool-sdk`, `litesvm`, or `solana-runtime`, the transitive advisories previously pulled in by the embedded Surfpool/LiteSVM stack are gone from `pina_test` and the workspace (`RUSTSEC-2020-0016`, `RUSTSEC-2021-0139`, `RUSTSEC-2022-0093`, `RUSTSEC-2024-0344`, `RUSTSEC-2024-0375`, `RUSTSEC-2024-0384`, `RUSTSEC-2024-0421`, `RUSTSEC-2024-0449`, `RUSTSEC-2026-0543`, and `RUSTSEC-2026-0592`).

The remaining host/test unmaintained-crate notices (`bincode` via `solana-rpc-client` and `mollusk-svm`, plus `derivative`, `libsecp256k1`, `paste`, `tracing-subscriber`, and `crypto-bigint` elsewhere in the workspace's host test/prover crates) are recorded per-ID in `deny.toml`, which is the repository's single advisory policy. `security:deny` sets `unused-ignored-advisory = "deny"`, so an exception that stops matching the graph fails the gate instead of lingering.

The workspace license policy additionally permits 0BSD, CC0-1.0, and CDLA-Permissive-2.0. These are permissive licenses used by Agave/TLS transitive dependencies; they are not broad unknown license exceptions.
