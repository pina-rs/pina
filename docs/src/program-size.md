# Program size

Deployed program size determines rent, and rent is paid in SOL. Across tiny (`hello`), small (`counter`), medium (`vault`), and large (`treasury`) fixtures, Pina's default builds are smaller than hand-written `pinocchio`, Quasar, Anchor v2, and Anchor v1.

## Framework comparison

Same toolchain for every row: `cargo-build-sbf --tools-version v1.58 --arch v3 --lto`, `sbpfv3-solana-solana` target, equivalent program semantics across four sizes — a single-instruction hello world, a 2-instruction PDA counter, a 4-instruction SOL vault, and a 10-instruction 3-PDA treasury.

| Framework                | Hello world |   Counter |     Vault |   Treasury |
| ------------------------ | ----------: | --------: | --------: | ---------: |
| **Pina**                 |   **1,560** | **5,384** | **9,360** | **23,400** |
| Pina (SIMD-0312)         |           — |     5,056 |     9,472 |     23,288 |
| Pinocchio (hand-written) |       3,160 |     6,504 |     9,408 |     24,096 |
| Quasar                   |       1,880 |    12,040 |    15,368 |     35,024 |
| Anchor v2 (`lang-v2`)    |       3,136 |     9,408 |    39,296 |     69,232 |
| Anchor v1                |      67,832 |   148,880 |   166,184 |    241,040 |

[Framework comparison](./framework-comparison.md) holds the generated version of this table — Pinocchio at 0.12.0, Anchor v1 at 1.2.2, Anchor v2 at 2.0.0-rc.4, Quasar at revision `5d6adbb` — together with the compute units each instruction consumes, and `benchmark:frameworks` rebuilds and rewrites it. The headline: a v1 Anchor program is an order of magnitude larger than any of the `no_std` frameworks, and Pina stays smaller than even hand-written Pinocchio from 1 instruction up through 10 instructions and 3 PDA namespaces.

Default Pina retains program-ID checks, exact account-count checks, writable and duplicate-mutable aliasing checks, pre-funded PDA creation support, and zeroed account closes, none of which the hand-written Pinocchio fixtures pay for. Enabling `create-account-allow-prefund` (the SIMD-0312 row) shrinks `counter` and `treasury` even further on clusters where SIMD-0312 is active. The generated comparison additionally shows an explicitly unchecked hello variant; it omits program-ID, signer, and payload-length checks and is not equivalent to the default validation policy.

## What determines the size

Four decisions account for nearly all of it. `pina build` applies the first three automatically.

### 1. Link-time optimization

`lto = "fat"` with `codegen-units = 1` is worth 20-35% on its own.

A crate that declares `crate-type = ["cdylib", "lib"]` cannot be linked with LTO: rustc rejects `-C lto` when one invocation also emits an rlib, and the SBF toolchain silently drops the profile setting. Programs are therefore `crate-type = ["cdylib"]` only. See [Testing](#testing-a-cdylib-program) for how tests still reach the real code.

**Check the entrypoint's stack frame after switching.** LTO inlines every instruction handler into the entrypoint, and the SBF runtime allows 4 KB of stack per frame. Raw `cargo-build-sbf` fails quietly when a frame overflows — it prints

```
Error: Function entrypoint overflows the maximum allowed frame space by accessing
an offset 1088 bytes greater than the maximum of 4096. Estimated function frame
size: 5184 bytes.
```

to stderr but still **exits 0 and writes the `.so`**, so a raw build that looks successful can produce a program that faults at runtime. A real case: a 55-instruction program at 446 KB built fine with `["cdylib", "lib"]`, and switching to `["cdylib"]` alone — before any version change — produced a 5,184-byte frame.

`pina build`, `pina build --verify`, and `pina release prepare` enforce a **belt-and-suspenders 4 KiB stack guard** so silent overflows never slip through:

1. **Live LLVM `stderr` interception** streams compiler diagnostics live while watching for LLVM's silent overflow message and failing the build with actionable remediation.
2. **Post-build static ELF stack inspection** runs `pina_profile`'s CFG-safe `SBPFv3`/`SBPFv0` register tracker over the built `.so` (catching cached incremental builds where LLVM does not re-emit `stderr`), warning on any function at or above 75% of the limit (`3,072` bytes by default) and failing hard above `4,096` bytes.

To shrink an overflowing frame, use `#[discriminator(entrypoint, dispatch = "table")]`, mark large handlers `#[inline(never)]`, or enable `pina/outlined-spines` (`pina build --outlined-spines` or `[build] outlined-spines = true` in `pina.toml`).

- **Project-wide limit (`pina build`, `pina test`, `pina dev`, `pina rehearse`, and `pina release prepare`)**: configure `[build] max-stack-bytes = <BYTES>` in `pina.toml`.
- **Per-invocation overrides (`pina build` and `pina build --verify`)**: pass `--stack-limit <BYTES>` to override the budget temporarily or `--allow-stack-overflow` to downgrade failures to warnings when testing a custom runtime stack budget.
- **Release preflight bypass (`pina release prepare`)**: pass `--skip-checks` to bypass release preflight checks (migrations, write-lock hotspots, and the stack-frame gate).

### 2. Diagnostics

Failure paths are the largest avoidable cost. `log!("address: {} …", addr)` and caller locations pull all of `core::fmt` into the binary, which is far more expensive than the message strings themselves.

The default `logs` feature logs a fixed static message per failure and keeps descriptive text without linking `core::fmt`. Formatted detail and `file:line:column` locations live behind the opt-in `verbose-logs` feature, and disabling `logs` removes framework failure logs completely.

A fixed message is only logged when it tells a client something the error code does not. Five validations fail with a code that names exactly one check — `MissingRequiredSignature`, `InvalidAccountOwner`, `AccountAlreadyInitialized`, `UninitializedAccount`, and Pina's `InvalidAccountSize` — so their messages are logged only with `verbose-logs`, alongside the account's address. Each such site costs roughly 150 bytes because a logging branch cannot merge with other failures returning the same code. Messages that distinguish causes of a shared code, such as the several reasons for `InvalidAccountData` or an account discriminator versus an instruction discriminator, are logged by default.

```toml
[dependencies]
pina = { version = "...", features = ["logs", "derive"] }
```

Add `verbose-logs` while debugging:

```sh
pina build --features verbose-logs
```

Programs can also choose their own detail level per call:

```rust
use pina::*;

// A fixed message in every configuration.
log!("initialized");

// A formatted message. Only this call site pays for `core::fmt`.
log_verbose!("initialized counter {} for {}", index, authority.address());
```

The `log!` format arm collapses to the static [`DETAIL_POINTER_MESSAGE`] when `verbose-logs` is off, so the same source compiles to a small binary in production and detailed logs in development.

### 3. The release profile and `--profile compact`

`pina init` scaffolds `[profile.release]` for small, safe binaries by default:

```toml
[profile.release]
opt-level = 3
lto = "fat"
codegen-units = 1
panic = "abort"
strip = true
overflow-checks = true
```

`overflow-checks = true` traps on arithmetic overflow instead of wrapping silently, pairing with `clippy::arithmetic_side_effects = "deny"` in the scaffolded `[lints.clippy]` table.

> [!WARNING]
> **Avoid `opt-level = "s"` and `opt-level = "z"` on SBF.** On LLVM's SBF backend, `"s"` and `"z"` disable optimizations that eliminate redundant loads and branches and empirically **regress** deployed `.so` binary size compared to `opt-level = 3`. `pina build` detects `opt-level = "s"` / `"z"` in `[profile.release]` and emits an explicit warning recommending `opt-level = 3` paired with `--profile compact`.

For the smallest SBF binaries without sacrificing `opt-level = 3`, opt into the **compact** profile via `pina build --profile compact` or `[build]` in `pina.toml`:

```toml
[build]
profile = "compact"
outlined-spines = true
max-stack-bytes = 4096
```

`--profile compact` keeps `opt-level = 3`, fat LTO, `codegen-units = 1`, and `panic = "abort"`, and appends the empirically SBF-proven LLVM outlining and linker ICF flags to `RUSTFLAGS`:

```
-C passes=mergefunc -C passes=iroutliner -C llvm-args=--inline-threshold=50 -C llvm-args=--inlinehint-threshold=50 -C llvm-args=--unroll-threshold=0 -C link-arg=--icf=all
```

Passing `--outlined-spines` (or setting `[build] outlined-spines = true`) additionally appends `<pina>/outlined-spines` to Cargo features when the crate depends on `pina`. Pina's native hermetic builder (`pina build --verify`) and `pina release prepare` forward the compact flags deterministically inside the container, record `build.compact = true` structurally in the v2 build record and on-chain witness (so `pina verify program` rebuilds with the same compact flags), and embed the matching flags in the reproduction steps.

An explicit `overflow-checks = true` in the workspace release profile outranks `pina build`'s `Production` size profile. Cargo profile environment variables beat `[profile.release]`, so without that precedence rule `pina build` would silently turn the manifest's safety setting into wrapping arithmetic. When the manifest sets `overflow-checks = true`, `pina build` keeps the checks on, prints a warning, and applies the rest of the size profile (`opt-level = 3`, `lto = "fat"`, `codegen-units = 1`). Performance-critical crates that audit every arithmetic site with `checked_*` can explicitly set `overflow-checks = false` (or remove `overflow-checks = true`) in `[profile.release]` to reclaim the size win — which is also what the cross-framework benchmark suite in [Framework comparison](./framework-comparison.md) configures identically across every framework for apples-to-apples measurements. Pass `pina build --overflow-checks` to keep checks on even when the manifest omits them, or `pina build --no-size-profile` to skip every override.

Deterministic verified builds (`pina build --verify`) never apply manifest-level profile overrides silently. A verified artifact has to stay reproducible from its recorded Git revision, so declare `[profile.release]` (`opt-level = 3`, `lto = "fat"`, `codegen-units = 1`, and `panic = "abort"` for compact builds) in the workspace manifest so the ordinary and verified backends agree. Pina warns when a requested size profile would make the two artifacts differ.

Every deploy path carries the profile: `pina build`, `pina test`, and `pina dev` all build through the default `Production` size profile (respecting `[profile.release] overflow-checks = true` when declared), `pina init` writes the safe release profile above into the generated workspace manifest, and the workspace's own example programs build with `--lto` through the `cargo build-<program>` aliases and the CU-measurement scripts. Raw `cargo build-sbf` without `--lto` remains the one way to build a `["cdylib"]`-only program 12-37% larger than every supported path.

### 4. Dependency features

Only enable what the program uses. `token`, `memo`, and `compact` each pull in their own dependencies. An unused dependency is removed entirely by the linker, so optional features save build time more than binary size — but a `token` program that also links `pinocchio-token-2022` pays for both.

## Measuring a program

```sh
pina build
wc -c target/deploy/my_program.so
pina profile target/deploy/my_program.so                                # static CU + stack frame estimates
pina profile target/deploy/my_program.so --json                         # machine-readable (includes stack_bytes & max_stack_bytes)
pina profile target/deploy/my_program.so --stack-limit 4096 --deny-stack-overflow # CI gate (exits 2 on overflow)
```

`pina profile` reports per-function static stack frame usage in its `Stack` column alongside a `Max stack frame` summary, highlights functions using at least 75% of the limit (`3,072` bytes by default) with `[WARN]`, and flags functions above the limit with `[OVERFLOW]`. Passing `--deny-stack-overflow` exits with status `2` when any function exceeds `--stack-limit`.

Rent follows the ELF size directly: Loader v3 stores the raw ELF in the program data account, and rent is charged per byte. Shrinking a program by 10 KB saves roughly 0.07 SOL in one-time deployment rent.

## Testing a cdylib program

Cargo cannot link a `cdylib` into an integration test, and a separate test crate cannot depend on it either. Three patterns cover every test you need without giving up LTO.

**Unit tests live in `src/lib.rs`.** This is the coverage path: the tests compile from the same source that ships, so `cargo llvm-cov` measures real code. `#[cfg(test)] mod tests` is included in the `pina init` template.

```rust
// src/lib.rs
#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn decodes_initialized_instruction() {
		let mut data = [0u8; InitializeInstruction::SIZE];
		InitializeInstruction::initialize(&mut data, |args| {
			args.value = 7;
			Ok(())
		})
		.expect("initialize instruction storage");

		let decoded =
			InitializeInstruction::try_from_bytes(&data).expect("decode initialized instruction");
		assert_eq!(decoded.value, 7);
	}
}
```

```sh
cargo test --lib
cargo llvm-cov --lib --summary-only
```

**On-chain tests include the program source.** `tests/surfpool` is its own crate, so it can add `pina` as a dependency and pull in `src/lib.rs` directly. The instruction encoders and program ID it uses are the real ones.

```rust
// tests/surfpool/src/lib.rs
#[path = "../../../src/lib.rs"]
mod program;

use program::ID;
use program::InitializeInstruction;
```

**Integration tests keep artifact-level assertions.** `tests/integration.rs` cannot reference program types, so keep it to things that only need the build output.

> [!NOTE]
> **Why not `use my_program::*`?** Linking a crate as an rlib disables fat LTO and costs 20-35% of deployed size. Including the source with `#[path = ...]` gives tests the real types without an rlib. The one trade-off: `#[path]` includes create a second copy that `cargo llvm-cov` reports as uncovered, so put behavioral tests in `src/lib.rs` where coverage is measured and use `#[path]` only where a test needs to drive the program's own types from another crate.

## Keeping size from regressing

`scripts/compare-compute-units.ts` records ELF size alongside compute units for every example program, and the benchmark report on each pull request includes a size column. Treat an increase the same way you treat a compute-unit increase: investigate it, or keep the pull request unmerged.

Every example program builds as `crate-type = ["cdylib"]` only and compiles with fat LTO everywhere it is built for deployment or measurement: `cargo build-<program>` aliases carry `--lto`, and `scripts/build-runtime-compute-units.ts` derives the flag from each manifest so CI measures the artifact users actually deploy. Across the workspace examples, fat LTO cuts deployed size by 15-50% (for example, `escrow_program` −37%, `staking_rewards_program` −32%, `counter_program` −50%) while also lowering runtime compute units because single-CGU inlining collapses cross-crate glue. Keep an eye on the 4 KB SBF stack frame ceiling whenever a program has many instructions.

The PDA-creation builders share one allocation spine (`CompactCreationTarget::allocate_zeroed`, `PdaCreationTarget::allocate`), so a program that creates several account types pays the seed marshalling, signer assembly, and rent computation once instead of once per generic instantiation — `multisig_program` saves 5,252 bytes this way. Each spine keeps the shape that measures best: the compact-creation spine stays a real outlined call to collapse multiple instantiations, while the PDA-creation spine is `#[inline(always)]` so single-instantiation programs avoid call-boundary CU overhead.

## Dispatch before parsing accounts

`dispatch_entrypoint!` replaces `nostd_entrypoint!` for a program routed by `#[discriminator(entrypoint)]`. Because [SIMD-0321](https://github.com/solana-foundation/solana-improvement-documents/blob/main/proposals/0321-vm-r2-instruction-data-pointer.md) passes the entrypoint a pointer to the instruction data, the router reads the discriminator before touching accounts and validates only the accounts the routed struct reads:

```rust,ignore
dispatch_entrypoint!(CounterInstruction);
```

`#[derive(Accounts)]` declares two counts for this: `ACCOUNT_LIMIT`, the most accounts the struct reads, and `ACCOUNT_MINIMUM`, the fewest it accepts. The router picks each route's check from them at compile time:

- **Exact**, when the two are equal: the route parses a fixed-length array, so the struct's own length checks fold away, and any other count fails before the struct runs, with the error its parser would return.
- **Bounded**, when trailing optional fields may be absent: the check rejects more than `ACCOUNT_LIMIT` accounts, and the struct reports a missing required one.
- **Leading**, for a struct with a `#[pina(remaining)]` slice, a hand-written parser, or the reserved `Migrate` route: the route accepts trailing accounts up to runtime capacity.

Every check the routed struct and handler make runs in order, with program-ID and discriminator checks first. Account counts take precedence over per-account checks: an instruction with more accounts than its struct reads fails with `TooManyAccountKeys`, and one with fewer than a fixed-length struct reads fails with `NotEnoughAccountKeys`.

A small router inlines each route's account validation; a router with more than two routes shares one out-of-line validator (the reserved `Migrate` route follows that choice without counting toward it) to keep large routers compact. On a program with many routes (such as a 20-route multisig), measure both `dispatch_entrypoint!` and `nostd_entrypoint!` because per-route fixed-length parsers can occasionally outweigh the shared deserializer savings.

## Direct account pointers (SIMD-0449)

[SIMD-0449](https://github.com/solana-foundation/solana-improvement-documents/blob/main/proposals/0449-direct-account-pointers-in-program-input.md) (feature gate `ptr9umikaeAS7ZBBp2fsfRhie16F1V2jCKA2y6gXNAK`) appends an 8-byte-aligned array of account pointers after the 32-byte program ID in the entrypoint input buffer. All three default Pina entrypoint macros slice that pointer table directly instead of walking serialized account records into a stack array:

```rust,ignore
dispatch_entrypoint!(CounterInstruction);
// or, without a generated router:
nostd_entrypoint!(process_instruction);
nostd_entrypoint_alloc!(process_instruction);
```

Programs that must deploy to pre-SIMD-0449 runtimes can opt into the legacy record-walking fallbacks:

```rust,ignore
dispatch_entrypoint_legacy!(CounterInstruction);
nostd_entrypoint_legacy!(process_instruction);
nostd_entrypoint_alloc_legacy!(process_instruction);
```

Because there is no entrypoint account array on the default SIMD-0449 path, `nostd_entrypoint!` and `nostd_entrypoint_alloc!` need no `MAX_ACCOUNTS` capacity argument (a two-argument form is accepted for compatibility and ignored) and free up to 2,040 bytes of entrypoint stack frame (`255 × 8` bytes). On programs without the `account-resize` feature, the entrypoint touches zero per-account metadata before dispatching. With `account-resize` enabled, it copies each account's initial data length into `RuntimeAccount::padding` so `AccountView::resize` can track growth.

Single-account `dispatch_entrypoint!` routes read the lone account directly at `r1 + 8` without computing the trailing pointer-table offset, zero-account routes skip pointer resolution completely, and exact routes with up to four accounts fuse `RuntimeAccount::padding` initialization with writability and pointer-monotonicity checks so small routes stay fast while larger routers share a single out-of-line validator. Programs that do not resize accounts should disable the `account-resize` feature to remove the `padding` initialization loop completely.

> [!IMPORTANT]
> **Runtime requirement:** Default `nostd_entrypoint!`, `nostd_entrypoint_alloc!`, and `dispatch_entrypoint!` require both SIMD-0321 and SIMD-0449 (`ptr9umikaeAS7ZBBp2fsfRhie16F1V2jCKA2y6gXNAK`). SIMD-0449 is active on mainnet-beta (epoch 1102+), devnet (epoch 1099+), testnet (epoch 981+), and Mollusk 0.16.4+. Surfpool 1.8.0 offline mode disables SIMD-0449 by default and requires `--feature ptr9umikaeAS7ZBBp2fsfRhie16F1V2jCKA2y6gXNAK` (`pina_test` and `pina dev` pass it automatically); invoking a default SIMD-0449 binary on a runtime without SIMD-0449 faults reading past the program ID. Use `*_legacy!` when targeting older runtimes.

## Bound the legacy entrypoint account array

`nostd_entrypoint_legacy!` (and `nostd_entrypoint_alloc_legacy!`) accepts a second argument: the size of the account array the legacy record-walking entrypoint deserializes into (default: `pinocchio::MAX_TX_ACCOUNTS`, 255). (The default SIMD-0449 `nostd_entrypoint!` allocates no stack array, so this trade-off applies only to the legacy fallback.) Pinocchio's legacy deserializer walks accounts five at a time and then copies the remaining one to four through an unrolled match. With five or fewer slots, the five-account loop disappears from the binary; with more slots the loop stays and a bounded array adds a skip loop, growing the program instead.

The loader skips accounts beyond the array rather than rejecting them. An array sized to exactly the widest instruction therefore hides an extra trailing account from `finish_exact`. The safe bound is one slot larger so the first extra account stays visible and triggers `TooManyAccountKeys`.

`#[discriminator(entrypoint)]` computes that safe bound as `ENTRYPOINT_ACCOUNT_CAPACITY`: one more than the most accounts any route accepts (or 255 when any route accepts unbounded trailing accounts via `#[pina(remaining)]`). Pass it as the second argument when using `nostd_entrypoint_legacy!` and the capacity is five or less:

```rust,ignore
nostd_entrypoint_legacy!(
	CounterInstruction::process_instruction,
	CounterInstruction::ENTRYPOINT_ACCOUNT_CAPACITY
);
```

A smaller array also shrinks the legacy entrypoint's stack frame by eight bytes per slot removed, which helps programs near the 4 KB frame limit.

## Prefer exclusive slice bounds in seed and signer assembly

Every `[..=len]` slice over a seed or signer array monomorphizes its own ~216-byte `RangeInclusive<usize>::index` copy plus panic plumbing; the equivalent exclusive `[..len + 1]` inlines to a few instructions. Pina's PDA-creation CPI spine uses exclusive bounds (each guarded by the `len < MAX` check), and program code should follow the same pattern: exclusive ranges over arrays whose filled prefix is `len + 1`.

## Size arrays that escape to syscalls by what the syscall reads

A stack array passed to a syscall keeps every store to it, because LLVM cannot see that the runtime reads only a prefix. Safe Rust initializes every slot, so a `[Seed; 16]` carrying two seeds and a bump still writes all sixteen slots. Pina's PDA-creation spine sizes derivation and signer arrays to the smallest of 4, 8, or 16 slots that holds the seeds plus the bump, and skips the signer array when there are no extra signers. Apply the same principle in program code: when a fixed-capacity array only passes a prefix to a syscall, size it to the prefix the call uses.

[`DETAIL_POINTER_MESSAGE`]: https://docs.rs/pina/latest/pina/constant.DETAIL_POINTER_MESSAGE.html

## Convert entrypoint errors where they are returned

The entrypoint turns a `ProgramError` into the `u64` status the runtime reads. Pinocchio's `program_entrypoint!` does this in an `#[inline(never)]` function — an 864-byte comparison tree over every `ProgramError` variant. Pina's entrypoint macros convert errors inline so constant error returns fold directly into their status code at the return site, emitting the comparison tree only for errors LLVM cannot see through (such as CPI results).

## Create an account with one call, funded or not

The optional `create-account-allow-prefund` Cargo feature uses SIMD-0312's `CreateAccountAllowPrefund` for both fresh and pre-funded targets. It transfers the rent deficit, allocates, and assigns in one call, omitting the funding account when the target already covers its rent. The runtime must have SIMD-0312 activated when this feature is enabled. Default builds retain the zero-lamport `CreateAccount` branch and the transfer/allocate/assign fallback for pre-funded targets.

`invoke_fresh_with` and `invoke_signed_fresh_with` are the smaller opt-in path: they require a zero-lamport target, reject existing state, and emit only the original `CreateAccount` instruction. Anyone can send a lamport to a deterministic PDA and block initialization through this path; use it only when that griefing vector is acceptable or the caller already proved the target fresh.

## Keep a shared check's error at its call site

An out-of-line function returning `ProgramResult` hands its result back through memory, hiding the error variant from the entrypoint's inline status conversion. Pina's shared address checks put the 32-byte comparison and failure log in an out-of-line `bool`-returning helper while keeping the `ProgramResult` wrapper `#[inline(always)]`, so every call site returns `InvalidAccountData` as a constant while sharing one copy of the comparison. On SBF each out-of-line call also costs a 16-byte relocation next to its 8-byte instruction, so apply this pattern when multiple call sites share the same check.
