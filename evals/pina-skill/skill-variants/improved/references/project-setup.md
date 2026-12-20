# Project Setup

## Prefer the CLI scaffold

Start every new program with `pina init` so the crate type, pinned Rust toolchain, `pina.toml`, `clippy.toml`, `[lints.clippy]`, release profile, tests, and feature flags stay aligned:

```sh
pina init counter_program
cd counter_program
pina doctor                         # verify rustup, Agave cargo-build-sbf 4.4+, Surfpool, Node
pina keys new                       # replace the placeholder declare_id!
pina migrations create --auto true  # enable ABI tracking and record version 0
cargo clippy --all-targets          # enforce clippy.toml + [lints.clippy] security defaults
pina lint                           # run Pina's 7 compiler security lints
pina build                          # compile SBPF v3 .so and refresh Codama IDL
pina test --unit                    # fast native Rust tests
pina test                           # SBF integration tests on isolated Surfpool
pina generate                       # generate configured clients / CPI / CLIs
```

What `pina init` scaffolds for defense-in-depth on stable Rust:

- `clippy.toml` with `stack-size-threshold = 768` (well below Solana's 4 KiB SBF stack frame limit) and 14 `disallowed-methods` blocking raw `bytemuck::*` casts, `is_on_curve` / `bytes_are_curve_point` checks, and unchecked sysvar constructors (`Clock::from_bytes`, `Rent::from_bytes`, `Instructions::new_unchecked`, `SlotHashes::new_unchecked`).
- `[lints.clippy]` in `Cargo.toml` setting `arithmetic_side_effects`, `large_stack_arrays`, `large_stack_frames`, and `disallowed_methods` to `"deny"`.
- `[profile.release]` with `overflow-checks = true`, `opt-level = 3`, `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, and `strip = true`.
- `pina` features `["account-resize", "logs", "derive"]`, plus `verbose-logs = ["pina/verbose-logs"]` and `bpf-entrypoint = []`.

**Host `cargo clippy` and `large_stack_frames`:** because host `cargo clippy` runs unoptimized, macro-generated sibling `impl`s on `#[discriminator(entrypoint)]` and `#[account]` (when migrations are enabled) as well as CPI-heavy handlers can exceed `stack-size-threshold = 768` in debug MIR even when the optimized SBF release frame is small. Keep `large_stack_arrays = "deny"` active and SBF builds checked by factoring heavy handler helpers and scoping a host-only allowance in `src/lib.rs`:

```rust
#![cfg_attr(
	not(any(target_os = "solana", target_arch = "bpf")),
	allow(clippy::large_stack_frames)
)]
```

The initialization order matters:

1. Every scaffold starts with the shared placeholder address `Fg6PaFpoGXkYsidMpWxTWqkZkkM8NufCHCX9ddLKBqd7`, which `pina doctor` flags. Run `pina keys new` to generate a local keypair and synchronize `declare_id!`, or `pina keys sync --keypair <path>` for an existing keypair.
2. `pina init` leaves `migrations/` uncreated until the program identity is chosen. The migration policy lives exclusively in `migrations/manifest.json` (never in `pina.toml`). Run `pina migrations create --auto true` after `pina keys new` and before generating clients anyone keeps; pass `--version-type u16` (or `u32`) on that first run only if a single contract could exceed 255 versions.
3. Back up `target/deploy/<library-name>-keypair.json` outside the repository before the first deployment; `cargo clean` deletes `target/`.

Package names must start with an ASCII letter or `_`, contain only ASCII letters, digits, `_`, and `-`, stay within 64 characters, and not be a Rust keyword. Use `pina init --sbpf-linker` to opt into the experimental nightly `sbpf-linker` (`bpfel-unknown-none`) build path (`sbpf-linker = true` under `[project]`).

`pina init` preserves existing files unless `--force` is passed. Never pass `--force` blindly: it also resets `src/lib.rs` back to the placeholder `declare_id!`. Inside an existing Cargo workspace, `pina init` leaves `[workspace]` omitted and prints the enclosing manifest to update.

## External toolchain prerequisites

- **Agave CLI 4.4+**: provides `cargo-build-sbf` (invoked with `--arch v3` by `pina build`) and `solana` (invoked by `pina deploy`).
- **Surfpool**: required by `pina test`, `pina dev`, and `pina rehearse`. Install Pina's SHA-256-verified pinned binary into Pina's per-user cache with `pina tools install surfpool` (or `pina tools install --all`). Resolution order is `PINA_SURFPOOL`, Pina's managed cache, then `PATH` (with a warning). Pina never auto-downloads Surfpool during tests.
- **Lint driver**: `pina lint` resolves a `pina_lint_driver` matching the project's pinned nightly toolchain (from `rust-toolchain.toml`). Use `pina lint --build-driver` (requires `rustc-dev` and `rust-src`) if using a custom nightly without a published driver.
- **Node.js + `npx`**: required only when generating `typescript`, `dart`, `rust-kit`, `cli-ts`, or `cli-dart` clients, or when normalizing raw Anchor IDLs via `pina cpi` / `pina import`. Pure `rust`, `cpi`, `cli-rust` generation, and all `pina idl` / `pina verify` / `pina release` on-chain operations run natively in Rust with zero Node.js dependency.
- **Docker or Podman**: required only for air-gapped verifiable builds (`pina build --verify`) and hermetic rebuild verification (`pina verify program --mode rebuild`).

## Complete `pina.toml` configuration

Every section is optional; unknown keys fail closed. Path fields support `{{root}}` (Git repository top-level) and custom anchors from `[project.paths]`. Configured output paths must stay inside the Git worktree and cannot traverse symlinks.

```toml
[project]
program = "."
# idl_dir = "target/idl"
# sbpf-linker = true

[project.paths]
sdks = "{{root}}/sdks"

[clients]
output = "clients"
languages = [
	"cpi",
	"rust",
	"typescript",
] # also rust-kit, dart, cli-rust, cli-ts, cli-dart
mode = "auto" # auto | create | update (overwrite is CLI-only via --mode overwrite)
scaffold = true

[clients.cpi]
output = "onchain/cpi"

# Hyphenated client targets use snake_case table names:
# [clients.rust_kit]
# [clients.cli_rust]
# [clients.cli_ts]
# [clients.cli_dart]

[lints]
deny_unused_account_borrow_guards = "deny"

[locks]
allow = ["program_config"]

[migrations.answers]
rename = ["value:points"]
assume_removed = []
manual = []

[compute_units]
margin_percent = 20

[verify]
agave = "4.4.2"
driver = "cargo-build-sbf"
driver_version = "4.6.0"
platform_tools = "v1.58"
sbpf_arch = "v3"
# platform_tools_sha256 = "<hex>"
# rust_version = "<ver>"
# builder_image = "<oci-ref@sha256:...>"

[release]
default_env = "devnet"
# output_dir = "target/pina/releases"
require_migrations_check = true
require_locks = true

[environments.devnet]
cluster = "devnet"
program_id = "<DEVNET_PROGRAM_ID>"
upgrade_authority = "~/.config/solana/devnet.json"
payer = "~/.config/solana/devnet.json"
deploy_mode = "direct" # direct | buffer | squads
freeze_migrations = false

[environments.mainnet]
cluster = "mainnet"
rpc_env = "MAINNET_RPC_URL"
program_id = "<MAINNET_PROGRAM_ID>"
upgrade_authority = "<SQUADS_VAULT_PUBKEY>"
payer = "~/.config/solana/payer.json"
deploy_mode = "squads"
freeze_migrations = true
verifiable = true
publish_idl = true
anchor_verify = ["pmp", "otter-verify"]
```

- Every client target supports per-target `output`, `mode`, and `scaffold` overrides under snake_case table names: `[clients.cpi]`, `[clients.rust]`, `[clients.rust_kit]`, `[clients.typescript]`, `[clients.dart]`, `[clients.cli_rust]`, `[clients.cli_ts]`, and `[clients.cli_dart]`.
- `pina.toml` holds no migration policy (`auto` and `versionType` live solely in `migrations/manifest.json`; placing them in `pina.toml` fails as an unknown field). `[migrations.answers]` replays rename/removal/manual decisions deterministically in CI.
- Named `[environments.<name>]` profiles are shared across `pina release`, `pina deploy`, `pina rehearse`, `pina idl` (`fetch`/`diff`/`publish`), and `pina verify` (`check`/`record`/`submit`/`status`; `pina verify program` takes `--cluster` directly). `[release].default_env` supplies a default only for `pina release`.
- `freeze_migrations` defaults to `false` on `devnet`, `testnet`, and `localnet`, and `true` on `mainnet` and custom remote endpoints.
- In direct mode, `pina release ship` defaults `payer` to `upgrade_authority` when omitted, whereas `pina deploy --env` requires `payer` (or `--payer`) explicitly.
- Use `rpc_env` to keep authenticated RPC URLs out of Git: native in-process JSON-RPC operations (`pina verify check/record/program`, `pina idl fetch/diff/publish`, `pina release finalize`, pre-staged `--buffer` checks) accept HTTPS API-key paths/queries via `rpc_env` and redact them to origin in logs and receipts; child-process operations (`rehearse`, `deploy`, `dev`, `explain`, direct/buffer `release ship`, and `verify submit/status --remote-url`) require a credential-free origin-only endpoint.

## Feature flags

<!-- {=pinaFeatureFlags} -->

| Feature                        | Default | Description                                                                                    |
| ------------------------------ | ------- | ---------------------------------------------------------------------------------------------- |
| `derive`                       | Yes     | Enables proc macros (`#[pod]`, `#[account]`, `#[instruction]`, `#[event]`, `#[pda]`, etc.)     |
| `logs`                         | Yes     | Enables static, allocation-free on-chain logging via `solana-program-log`                      |
| `verbose-logs`                 | No      | Adds formatted diagnostics and `file:line:column` caller locations (implies `logs`)            |
| `alloc`                        | No      | Enables the heap allocator and `nostd_entrypoint_alloc!`                                       |
| `compact`                      | No      | Enables compact schemas, checked loaders, and typed patch APIs (implies `derive`)              |
| `floats`                       | No      | Enables IEEE-754 `f32`/`f64` schema fields via `PodF32`/`PodF64` (implies `derive`)            |
| `fixed`                        | No      | Enables fixed-point `FixedI*`/`FixedU*` schema fields via `pina::fixed` (`derive`)             |
| `validation`                   | No      | Enables declarative, allocation-free `#[pina(validate(...))]` rules (`derive`)                 |
| `token`                        | No      | Enables SPL Token, Token-2022, and Associated Token Account helpers                            |
| `memo`                         | No      | Enables SPL Memo program CPI helpers via `pina::memo`                                          |
| `account-resize`               | No      | Enables account reallocation, compact resize builders, and the `Migrate` route                 |
| `create-account-allow-prefund` | No      | Uses a single-CPI PDA creation sequence requiring SIMD-0312                                    |
| `const-rent`                   | No      | Exposes `default_rent()` and `minimum_balance_const()` using fixed compile-time rent constants |
| `sha512`                       | No      | Enables native SHA-512 hashing via `pina::sha512` (`sol_sha512`, SIMD-0512)                    |
| `ed25519`                      | No      | Enables strict in-program Ed25519 verification via `pina::ed25519` (implies `sha512`)          |
| `quantum`                      | No      | Enables `pina::quantum` post-quantum identity, staging, and `Keccak-f[1600]`                   |
| `quantum-winternitz`           | No      | Enables `WinternitzVerifier` (DKKW25 one-time signatures, implies `quantum`)                   |
| `quantum-xmss`                 | No      | Enables `XmssVerifier` (256-leaf stateful XMSS signatures, implies `quantum`)                  |
| `quantum-falcon`               | No      | Enables `Falcon512Verifier` and `Falcon512PreparedVerifier` (implies `quantum`)                |
| `quantum-mldsa`                | No      | Enables `MlDsa44Verifier` and `MlDsa44PreparedVerifier` (implies `quantum`)                    |

<!-- {/pinaFeatureFlags} -->

Feature discipline:

- Keep `crate-type = ["cdylib"]` only on deployable program crates so `pina build` can enable fat LTO (adding `lib` disables LTO and costs 20–35% binary size). `pina init` places unit tests directly in `#[cfg(test)] mod tests` inside `src/lib.rs` (`cargo test --lib`) and keeps `tests/integration.rs` for integration and deploy-artifact tests (`cargo test --test integration`); use `#[path = "../src/lib.rs"]` whenever you place unit or Mollusk tests in a separate `tests/*.rs` file for a `cdylib`-only crate.
- Keep `verbose-logs` off for production deploys (`core::fmt` adds ~2–12 KB).
- Enable `token`, `memo`, `floats`, `fixed`, `sha512`, `ed25519`, `quantum*`, and `alloc` only when the program actually uses them so unused binaries pay zero size or CU cost.

## Entrypoints and `no_std` boundaries

Keep on-chain logic strictly `#![no_std]` and gate the BPF entrypoint behind `#[cfg(feature = "bpf-entrypoint")]`:

**Preferred (dispatch-first, leanest binaries and CU):**

```rust
#![no_std]

use pina::*;

declare_id!("...");

#[discriminator(entrypoint)]
pub enum ProgramInstruction {
	Initialize = 0,
	Update = 1,
}

#[cfg(feature = "bpf-entrypoint")]
pub mod entrypoint {
	use super::*;

	dispatch_entrypoint!(ProgramInstruction);
}
```

`#[discriminator(entrypoint)]` routes each variant `V` to `VAccounts` (overridable with `#[dispatch(accounts = OtherAccounts)]`), automatically wires the reserved `Migrate` instruction when `migrations/manifest.json` tracks enveloped accounts, and pairs with `dispatch_entrypoint!` to validate the program ID and discriminator before slicing only the accounts that route declares (using SIMD-0449 direct account pointers).

**Manual dispatch (when custom routing is required):**

```rust
#[cfg(feature = "bpf-entrypoint")]
pub mod entrypoint {
	use super::*;

	nostd_entrypoint!(process_instruction);

	pub fn process_instruction(
		program_id: &Address,
		accounts: &mut [AccountView],
		data: &[u8],
	) -> ProgramResult {
		let instruction: ProgramInstruction = parse_instruction(program_id, &ID, data)?;

		match instruction {
			ProgramInstruction::Initialize => {
				InitializeAccounts::try_from((program_id, accounts))?.process(data)
			}
		}
	}
}
```

Entrypoint macro matrix:

| Macro                            | Heap (`alloc`) | Runtime target requirement | When to use                                       |
| -------------------------------- | -------------- | -------------------------- | ------------------------------------------------- |
| `dispatch_entrypoint!`           | No             | SIMD-0321 + SIMD-0449      | Default for `#[discriminator(entrypoint)]`        |
| `nostd_entrypoint!`              | No             | SIMD-0449                  | Default for hand-written `process_instruction`    |
| `nostd_entrypoint_alloc!`        | Yes (`alloc`)  | SIMD-0449                  | Programs that require `Box`/`Vec` on-chain        |
| `dispatch_entrypoint_legacy!`    | No             | SIMD-0321 only             | Targets without SIMD-0449 direct account pointers |
| `nostd_entrypoint_legacy!`       | No             | Pre-SIMD-0321/0449         | Pre-SIMD-0321/0449 Solana runtime compatibility   |
| `nostd_entrypoint_alloc_legacy!` | Yes (`alloc`)  | Pre-SIMD-0321/0449         | Pre-SIMD-0321/0449 runtimes with heap allocation  |

A host `cdylib` build (outside BPF and `test`) may require `std` for unwinding; add this shim only when needed:

```rust
#[cfg(all(
	not(any(target_os = "solana", target_arch = "bpf")),
	not(feature = "bpf-entrypoint"),
	not(test)
))]
extern crate std;
```

## Expected crate boundaries

- On-chain state, validation, and handlers in a `#![no_std]` library/cdylib.
- SBF entrypoint isolated behind `bpf-entrypoint`.
- Fast unit tests in `#[cfg(test)] mod tests` inside `src/lib.rs` (`cargo test --lib`), integration/artifact checks in `tests/integration.rs` (`cargo test --test integration`), and optional separate Mollusk tests in `tests/*.rs` via `#[path = "../src/lib.rs"]` (all compiled without `bpf-entrypoint`).
- Isolated Surfpool RPC integration tests in `tests/surfpool/` (separate Cargo package).
- Generated IDLs, CPI crates, clients, and CLIs kept outside hand-written source directories.
