# `falcon_vault_program`

Post-quantum Falcon-512 (FN-DSA) prepared-key vault and proof-scheme agility showcase built with Pina's opt-in `quantum-falcon`, `compact`, and `introspection` modules over SIMD-0385 Transaction v1 (`4,096 B`):

- **Single-allocation 8-byte-aligned Falcon-512 prepared key**: Prepares an 897-byte wire public key into a 1,024-byte NTT `Falcon512PreparedPubkey` stored directly inside the 1,136-byte `Vault` PDA at an 8-byte-aligned offset (`<= 10 KiB`, no multi-step staging required) and borrows it zero-copy via `Falcon512PreparedVerifier`.
- **Compact instructions (`#[instruction(..., compact)]`)**: Transmits 897-byte public keys and 666-byte Falcon-512 signatures as variable-length byte buffers (`Uint8Array` / `Uint8List` / `Vec<u8>`) with zero trailing padding.
- **Instructions-sysvar SHA-256 exclusion hashing**: `AuthorizeIntrospected` guards against self-CPI via `assert_top_level_instruction()` and computes the transaction digest in a single `sol_sha256` syscall via `hash_instructions_sysvar_excluding_current_ix_data`, excluding the compact signature span.
- **Cryptographic proof-scheme agility**: `RotateProofScheme` allows the vault authority (EOA or off-curve PDA) to rotate `proof_scheme` (`Groth16Bn254` -> `HashStark` -> `LatticeZk`) without migrating the vault PDA or key identity.
- **Stateless vault closure**: `CloseVault` validates `assert_stateful_account_non_closable` (allowing closure for stateless Falcon-512) and reclaims rent.

## Run tests

```sh
pina test --project examples/falcon_vault_program
```
