# Your First Program

This tutorial walks through building a minimal Solana program from scratch using Pina. By the end you will have a working on-chain program that logs a greeting, complete with tests.

## Prerequisites

- A working development environment (see [Getting Started](../getting-started.md)).
- Basic familiarity with Rust and the Solana account model.

## Project setup

The quickest start is `pina init hello_solana_program`, which writes everything below plus `clippy.toml`, `[lints.clippy]`, `[profile.release] overflow-checks = true`, tests, a pinned toolchain, and client configuration. To see each piece, create the crate by hand instead:

```toml
# Cargo.toml
[package]
name = "hello_solana_program"
version = "0.0.0"
edition = "2024"

[lib]
crate-type = ["cdylib"]

[features]
default = []
verbose-logs = ["pina/verbose-logs"]
bpf-entrypoint = []

[dependencies]
pina = { version = "...", features = ["logs", "derive"] }

[profile.release]
opt-level = 3
lto = "fat"
codegen-units = 1
panic = "abort"
strip = true
overflow-checks = true
```

The `cdylib` crate type is required for building a shared library that the Solana runtime can load. Keep it the only crate type: adding `lib` makes rustc reject link-time optimization for the program, which costs 20-35% of the deployed size. Tests reach the source through a `#[path = "../src/lib.rs"]` module instead of linking the crate.

The `bpf-entrypoint` feature gates the on-chain entrypoint so that test builds do not pull in BPF-specific machinery, and `verbose-logs` stays off by default so production deploys never link `core::fmt`.

## Step 1: Declare a program ID

Every Solana program has a unique address. `declare_id!` parses a base58 string into a constant `ID` of type `Address`:

```rust
#![no_std]

use pina::*;

declare_id!("DCF5KBmtQ9ryDC7mQezKLwuJHem6coVUCmKkw37M9J4A");
```

The `#![no_std]` attribute is required for on-chain programs. Pina is designed to work without the standard library so the resulting binary stays small and does not depend on a heap allocator.

For native (non-BPF) builds outside of tests you need a small shim to provide the standard library:

```rust
#[cfg(all(
	not(any(target_os = "solana", target_arch = "bpf")),
	not(feature = "bpf-entrypoint"),
	not(test)
))]
extern crate std;
```

## Step 2: Define an instruction discriminator

Pina programs use discriminator enums to identify instruction variants. Adding `entrypoint` to `#[discriminator(entrypoint)]` generates `TryFrom<u8>`, `IntoDiscriminator`, and the dispatch router that maps each variant `<Variant>` to `<Variant>Accounts` (overrideable with `#[dispatch(accounts = ...)]`):

```rust
#[discriminator(entrypoint)]
pub enum HelloInstruction {
	Hello = 0,
}
```

The numeric value (`0`) becomes the first byte of the serialized instruction data. Clients send this byte so the program knows which handler to invoke.

## Step 3: Define instruction data

The `#[instruction]` macro creates a native PinaPod schema whose first field is an auto-injected discriminator byte. Tests initialize caller-owned zeroed storage and configure the generated `HelloInstructionDataZc` view:

```rust
#[instruction(discriminator = HelloInstruction::Hello)]
pub struct HelloInstructionData {}
```

This instruction has no extra payload -- it only needs the discriminator byte to be identified.

## Step 4: Define an accounts struct with capability handles

`#[derive(Accounts)]` maps positional accounts from the transaction into named fields using Pina's zero-cost, `!Copy` capability handles:

```rust
#[derive(Accounts, Debug)]
pub struct HelloAccounts<'a> {
	pub user: SignerAccount<'a>,
}
```

Declaring `user` as `SignerAccount<'a>` enforces `is_signer()` automatically at parse time, prevents accidentally mutating a read-only account, and tells `pina idl` that `user` is a signer in generated clients. If a transaction supplies fewer accounts than the struct declares, parsing fails with `ProgramError::NotEnoughAccountKeys`; if `user` did not sign, parsing fails with `ProgramError::MissingRequiredSignature`.

## Step 5: Implement the processor

The `ProcessAccountInfos` trait defines the `process` method that contains your instruction logic:

```rust
impl<'a> ProcessAccountInfos<'a> for HelloAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = HelloInstructionData::try_from_bytes(data)?;
		log!("Hello, Solana!");
		Ok(())
	}
}
```

`try_from_bytes` validates that the raw instruction data is the exact expected size and layout. Because `self.user` is already a verified `SignerAccount<'a>`, no manual `assert_signer()` call is needed inside `process`.

## Step 6: Wire up the entrypoint

The entrypoint module is gated behind `bpf-entrypoint` so it only compiles for on-chain builds. Because `HelloInstruction` carries `#[discriminator(entrypoint)]`, the entire entrypoint is one macro call:

```rust
#[cfg(feature = "bpf-entrypoint")]
pub mod entrypoint {
	use super::*;

	dispatch_entrypoint!(HelloInstruction);
}
```

`dispatch_entrypoint!` wires up a dispatch-first BPF entrypoint (reading instruction data via SIMD-0321 and slicing routed accounts directly via SIMD-0449), disables the heap allocator, and installs a minimal panic handler. It validates the program ID and discriminator before touching accounts, cutting both deployed binary size and compute units.

> [!TIP]
> When a program needs custom pre-dispatch logic or manual routing, omit `entrypoint` from `#[discriminator]` and use `nostd_entrypoint!(process_instruction)` with `parse_instruction` instead (see `examples/hello_solana_program/src/lib.rs`).

## The complete program

Putting it all together:

```rust
#![allow(clippy::inline_always)]
#![no_std]

#[cfg(all(
	not(any(target_os = "solana", target_arch = "bpf")),
	not(feature = "bpf-entrypoint"),
	not(test)
))]
extern crate std;

use pina::*;

declare_id!("DCF5KBmtQ9ryDC7mQezKLwuJHem6coVUCmKkw37M9J4A");

#[discriminator(entrypoint)]
pub enum HelloInstruction {
	Hello = 0,
}

#[instruction(discriminator = HelloInstruction::Hello)]
pub struct HelloInstructionData {}

#[derive(Accounts, Debug)]
pub struct HelloAccounts<'a> {
	pub user: SignerAccount<'a>,
}

impl<'a> ProcessAccountInfos<'a> for HelloAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = HelloInstructionData::try_from_bytes(data)?;
		log!("Hello, Solana!");
		Ok(())
	}
}

#[cfg(feature = "bpf-entrypoint")]
pub mod entrypoint {
	use super::*;

	dispatch_entrypoint!(HelloInstruction);
}
```

## Linting and building for SBF

Run Pina's 7 compiler security lints and compile the program for the Solana SBF target with the Agave CLI's `cargo-build-sbf` 4.4 or newer, which provides the SBF toolchain and linker. The `--arch v3` flag requests SBPF v3 even when an older driver would default to v0:

```bash
pina lint
pina build
# or, without the IDL refresh:
cargo build-sbf --arch v3 --sbf-out-dir target/deploy -F bpf-entrypoint --lto
```

`pina build` also enables fat LTO for a `cdylib`-only crate and writes the program's IDL next to the artifact.

## Writing tests

Tests run against the native Rust library (without `bpf-entrypoint`). You can verify discriminator values, instruction serialization, and program ID validity without needing a full Solana validator:

```rust
#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn discriminator_hello_value() {
		assert_eq!(HelloInstruction::Hello as u8, 0);
	}

	#[test]
	fn discriminator_roundtrip() {
		let parsed = HelloInstruction::try_from(0u8);
		assert!(parsed.is_ok());
	}

	#[test]
	fn discriminator_invalid_byte_fails() {
		let result = HelloInstruction::try_from(99u8);
		assert!(result.is_err());
	}

	#[test]
	fn instruction_data_has_discriminator() {
		assert!(HelloInstructionData::matches_discriminator(&[0u8]));
		assert!(!HelloInstructionData::matches_discriminator(&[1u8]));
	}

	#[test]
	fn program_id_is_valid() {
		assert_ne!(ID, Address::default());
	}
}
```

Run both host unit tests and compiled-SBF runtime tests with `pina test`. For unit-level Solana VM simulation, use `mollusk-svm`; for transaction-level integration tests against the compiled `.so`, use `pina_test` (Surfpool).

## Next steps

- Add on-chain state with `#[account]` and `WritableAccount<'a>` / `WritableSignerAccount<'a>` -- see the `counter_program` example.
- Add more instruction variants to your `#[discriminator(entrypoint)]` enum and pair each with its own `#[derive(Accounts)]` struct.
- Add PDA-based accounts with `#[pda]` and canonical `CreateProgramAccount`; use `invoke_with_bump` when the account stores its bump.
- Follow the [Token Escrow Tutorial](./token-escrow.md) for a production-shaped exercise with capability handles, `TokenProgramHandle`, typestate Token-2022 policies, and CPI, then apply the [Production Readiness](../production-readiness.md) gate before deployment.
