# `pina_sdk_ids`

<p align="center">
	<img
		src="https://raw.githubusercontent.com/pina-rs/pina/main/.github/assets/logo.png"
		alt="Pina: a pineapple made from interlocking ribbons"
		width="140"
	>
</p>

<!-- {=cratePinaSdkIdsOverview} -->

`pina_sdk_ids` is a `no_std` crate exporting well-known Solana program and sysvar addresses as typed `Address` constants so programs never hardcode base58 literals in validation chains or CPI calls.

<!-- {/cratePinaSdkIdsOverview} -->

Each module exposes a single `ID` constant declared via `solana_address::declare_id!`.

<!-- {=crateReadmeBadgeRow:"pina_sdk_ids"} -->

<p align="center">
	<a href="https://crates.io/crates/pina_sdk_ids"><img alt="Crates.io" src="https://img.shields.io/badge/crates.io-pina__sdk__ids-orange?logo=rust&style=flat-square"></a>
	<a href="https://docs.rs/pina_sdk_ids/"><img alt="Docs.rs" src="https://img.shields.io/badge/docs.rs-pina__sdk__ids-1f425f?logo=docs.rs&style=flat-square"></a>
	<a href="https://github.com/pina-rs/pina/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/pina-rs/pina/ci.yml?label=CI&logo=githubactions&style=flat-square"></a>
	<a href="https://codecov.io/gh/pina-rs/pina"><img alt="Coverage" src="https://img.shields.io/codecov/c/github/pina-rs/pina?label=coverage&logo=codecov&style=flat-square"></a>
	<a href="https://opensource.org/license/apache-2.0"><img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-blue?logo=apache&style=flat-square"></a>
</p>

<!-- {/crateReadmeBadgeRow} -->

## Installation

```bash
cargo add pina_sdk_ids
```

## Usage

```rust
use pina_sdk_ids::system_program;
use pina_sdk_ids::sysvar;

self.system_program.assert_program(&system_program::ID)?;
self.clock.assert_sysvar(&sysvar::clock::ID)?;
self.ed25519_program.assert_address(&pina_sdk_ids::ed25519_program::ID)?;
```

## Included IDs

- Core programs: `system_program`, `stake`, `vote`, `config`, `feature`, `bpf_loader`, `bpf_loader_deprecated`, `bpf_loader_upgradeable`, `loader_v4`.
- Signature verification programs: `ed25519_program`, `secp256k1_program`, `secp256r1_program`.
- Sysvars: `sysvar::clock`, `sysvar::rent`, `sysvar::instructions`, `sysvar::slot_hashes`, `sysvar::stake_history`, and more.
- Utility addresses: `incinerator`, `compute_budget`, `address_lookup_table`, and ZK proof programs.

`pina_sdk_ids` is `#![no_std]` and safe for on-chain program crates.
