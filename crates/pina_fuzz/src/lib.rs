//! <!-- {=cratePinaFuzzOverview|trim|linePrefix:"//! ":true} -->
//! `pina_fuzz` is the standalone `cargo-fuzz` harness workspace covering untrusted input decoding across Pina account deserialization (`account_deserialize`), instruction discriminator parsing (`parse_instruction`), and ABI migration decoding (`migration_decode`).<!-- {/cratePinaFuzzOverview} -->
//!
//! This crate is **not** a Cargo workspace member. The fuzz binaries live under
//! `fuzz/` (`crates/pina_fuzz/fuzz/Cargo.toml`) and depend on `pina` plus the
//! example `fuzz/` wrapper crates (`counter_program_fuzz`,
//! `role_registry_program_fuzz`, `migrations_program_fuzz`).

#![allow(clippy::all)]
