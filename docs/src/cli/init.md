# `pina init`

Create a standalone Pina program scaffold.

## Synopsis

```text
pina init [OPTIONS] <NAME>
```

| Input              | Default    | Meaning                                                                                                               |
| ------------------ | ---------- | --------------------------------------------------------------------------------------------------------------------- |
| `NAME`             | required   | Rust package name. 1-64 ASCII letters, numbers, `-`, and `_`, starting with a letter or `_`, and not a Rust keyword.  |
| `-p, --path <DIR>` | `./<name>` | Destination directory.                                                                                                |
| `--force`          | off        | Overwrite scaffold-owned files that already exist.                                                                    |
| `--sbpf-linker`    | off        | Experimental: scaffold for upstream nightly Rust + `sbpf-linker` (`bpfel-unknown-none`) and set `sbpf-linker = true`. |

## Example

```bash
pina init counter_program
pina init counter_program --path ./programs/counter_program
```

The command creates:

```text
counter_program/
├── .cargo/
│   └── config.toml
├── src/
│   ├── entrypoint.rs
│   └── lib.rs
├── tests/
│   ├── integration.rs
│   └── surfpool/
│       ├── src/
│       │   └── lib.rs
│       └── Cargo.toml
├── .gitignore
├── Cargo.toml
├── clippy.toml
├── pina.toml
├── README.md
└── rust-toolchain.toml
```

The scaffold includes:

- a `no_std` program library and feature-gated SBF entrypoint wired with `#[discriminator(entrypoint)]` and `dispatch_entrypoint!(...)`;
- a typed instruction discriminator and starter instruction;
- an `InitializeAccounts<'a>` struct using `SignerAccount<'a>` so signer verification is enforced at parse time;
- `clippy.toml` (`stack-size-threshold = 768` and 14 `disallowed-methods` rules blocking raw `bytemuck` casts, Ed25519 curve-membership signer checks, and unchecked sysvar constructors) paired with `[lints.clippy]` in `Cargo.toml` (`arithmetic_side_effects`, `large_stack_arrays`, `large_stack_frames`, and `disallowed_methods` all set to `"deny"`);
- a production `[profile.release]` with `overflow-checks = true` alongside `opt-level = 3`, `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, and `strip = true`, plus `[package.metadata.cli] solana = "4.4.2"`;
- a `cargo build-program` alias for the Agave `cargo build-sbf` driver (`--arch v3`);
- a pinned nightly Rust toolchain with the `rust-src` and `clippy` components, matching the nightly Pina publishes prebuilt lint drivers for;
- no migration manifest yet — once `pina migrations create` writes `migrations/manifest.json`, Pina's macros track it directly via `include_bytes!`;
- no source-installed lint tooling; `pina lint` resolves a prebuilt `pina_lint_driver` for the project's active toolchain, and `pina lint --build-driver` compiles one when no prebuilt driver matches;
- host-side discriminator, codec, and program-ID unit tests directly in `#[cfg(test)] mod tests` inside `src/lib.rs` (`cargo test --lib`), with `tests/integration.rs` reserved for integration and deploy-artifact checks (`cargo test --test integration`); when putting unit tests in a separate `tests/*.rs` file for a `cdylib`-only crate, include the source with `#[path = "../src/lib.rs"]` (as `tests/surfpool/src/lib.rs` does with `#[path = "../../../src/lib.rs"]`);
- a `pina` dependency with the `account-resize`, `logs`, and `derive` features (no Mollusk; add it when you need VM-level unit tests);
- a dedicated host-only test package with `pina` and `pina_test` dependencies for the isolated Surfpool test;
- project-local discovery and client-generation settings in `pina.toml`.

> **Host `cargo clippy` and `clippy::large_stack_frames`:** `pina init` enables `large_stack_frames = "deny"` with `stack-size-threshold = 768` in `clippy.toml`. Because host `cargo clippy` runs unoptimized, macro-generated sibling `impl`s on `#[discriminator(entrypoint)]` and `#[account]` (with migrations enabled) as well as CPI-heavy handlers can exceed `768 B` in debug MIR even when the optimized SBF release frame is small. Keep `large_stack_arrays = "deny"` active and SBF builds checked by factoring heavy handler helpers and adding a host-only crate attribute to `src/lib.rs`:
>
> ```rust
> #![cfg_attr(
> 	not(any(target_os = "solana", target_arch = "bpf")),
> 	allow(clippy::large_stack_frames)
> )]
> ```

Every scaffold starts with the same non-system placeholder address, which nobody holds the keypair for, so it can be neither deployed nor safely snapshotted; `pina doctor` warns while it is in place. Run `pina keys new` to give the program its own identity, then `pina migrations create --auto true` to track every contract and record the version-0 baseline. Until that run, nothing is tracked: the program builds and its clients generate without a version envelope, so record the baseline before you generate clients you intend to keep.

Versions are counted per contract, so the default `u8` width gives each account, instruction, and event 255 versions. Add `--version-type u16` (or `u32`) to that first run only if one contract may need more: the width can change while nothing is published, and freezes at the first deployment.

SBF builds use the Agave CLI's `cargo-build-sbf` and always request SBPF v3 (`--arch v3`), so install cargo-build-sbf 4.4 or newer (Agave 4.4+) before the first `pina build`. The generated `cargo build-program` alias passes the same flag. Client generation for TypeScript, Solana Kit (`rust-kit`), and Dart needs Node.js with `npx`.

The scaffold declares no `[workspace]`. When the destination is inside an existing Cargo workspace, `pina init` prints the enclosing manifest: add the program to that workspace's `members`, and declare the dependencies generated Rust clients inherit in its `[workspace.dependencies]`.

## Existing destinations

Without `--force`, Pina checks every scaffold-owned destination before writing anything. If one already exists, the command exits without modifying the scaffold.

`--force` overwrites only the known scaffold files listed above. It does not delete unrelated files in the destination directory, but it does rewrite `src/lib.rs`, including resetting `declare_id!` to the placeholder.

## Next steps

The command prints the next steps for the generated package:

```bash
cd ./counter_program
pina keys new
pina migrations create --auto true  # track every contract; record version 0
cargo clippy --all-targets
pina lint
pina build
pina test --unit
pina test
pina dev --yes
pina generate
pina release prepare --env <env>
```

`pina keys new` writes the program keypair to `target/deploy/<name>-keypair.json`. The scaffold's `.gitignore` excludes `target/`, and `cargo clean` deletes it, so back the keypair up before deploying.

Use `pina init --help` for the authoritative command-line surface.

See [Project Configuration](./configuration.md) for every generated `pina.toml` field. The scaffold writes no `[migrations]` table: the policy belongs to the manifest `pina migrations create` writes.
