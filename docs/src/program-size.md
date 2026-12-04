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

**Check the entrypoint's stack frame after switching.** LTO inlines every instruction handler into the entrypoint, and the SBF runtime allows 4 KB of stack per frame. A program with enough handlers can exceed that, and the failure is quiet: `cargo-build-sbf` prints

```
Error: Function entrypoint overflows the maximum allowed frame space by accessing
an offset 1088 bytes greater than the maximum of 4096. Estimated function frame
size: 5184 bytes.
```

to stderr but still **exits 0 and writes the `.so`**, so a build that looks successful can produce a program that faults at runtime. A real case: a 55-instruction program at 446 KB built fine with `["cdylib", "lib"]`, and switching to `["cdylib"]` alone — before any version change — produced a 5,184-byte frame.

When this happens, either keep `["cdylib", "lib"]` and forgo LTO, or raise the limit with `cargo build-sbf --sbf-stack-size <BYTES>`. Raising it is a runtime-budget decision, not a free change, so treat it the way you would any other resource limit.

### 2. Diagnostics

Failure paths are the largest avoidable cost. `log!("address: {} …", addr)` and caller locations pull all of `core::fmt` into the binary, which is far more expensive than the message strings themselves.

| Build                                    | Hello world | Counter |
| ---------------------------------------- | ----------- | ------- |
| Formatted diagnostics (pre-0.17 default) | 8,680       | 37,472  |
| Static diagnostics, `logs` on (default)  | 4,800       | 12,392  |
| `verbose-logs` on                        | 6,840       | 24,504  |
| `logs` off entirely                      | 4,696       | 18,680  |

The default `logs` feature now logs a fixed message per failure and keeps the descriptive text. Formatted detail and `file:line:column` locations moved to the opt-in `verbose-logs` feature.

A fixed message is only logged when it tells a client something the error code does not. Five validations fail with a code that names exactly one check — `MissingRequiredSignature`, `InvalidAccountOwner`, `AccountAlreadyInitialized`, `UninitializedAccount`, and pina's `InvalidAccountSize` — so their messages are logged only with `verbose-logs`, alongside the account's address. Each such site cost about 150 bytes, because a logging branch cannot be merged with the other failures that return the same code. Messages that tell apart the causes of a shared code, such as the several reasons for `InvalidAccountData` or an account discriminator versus an instruction discriminator, are still logged by default.

```toml
[dependencies]
pina = { version = "0.17", features = ["logs", "derive"] }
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

### 3. The release profile

```toml
[profile.release]
opt-level = 3
lto = "fat"
codegen-units = 1
overflow-checks = false
```

`overflow-checks = false` lets arithmetic overflow wrap instead of panicking, which is why it is opt-in. Use `pina build --overflow-checks` when a program must fail loudly. `pina build --no-size-profile` skips every override.

An explicit `overflow-checks = true` in the workspace release profile outranks the size profile. Cargo profile environment variables beat `[profile.release]`, so without that precedence rule `pina build` would silently turn the manifest's opt-in into wrapping arithmetic. When the manifest opts in, `pina build` keeps the checks on, warns, and gives up only that part of the profile.

Deterministic verified builds (`pina build --verify`) never apply profile overrides. A verified artifact has to stay reproducible from its recorded Git revision, and an override that exists only on the command line cannot be reproduced by anyone rebuilding that revision. Declare the profile under `[profile.release]` in the workspace manifest — as `pina init` does — so the ordinary and verified backends agree. Pina warns when a requested size profile would make the two artifacts differ.

Every deploy path carries the profile: `pina build`, `pina test`, and `pina dev` all build through the default `Production` size profile, `pina init` writes the settings above into the generated workspace manifest, and the workspace's own example programs build with `--lto` through the `cargo build-<program>` aliases and the CU-measurement scripts. Raw `cargo build-sbf` without `--lto` remains the one way to build a `["cdylib"]`-only program 12-37% larger than every supported path.

### 4. Dependency features

Only enable what the program uses. `token`, `memo`, and `compact` each pull in their own dependencies. An unused dependency is removed entirely by the linker, so optional features save build time more than binary size — but a `token` program that also links `pinocchio-token-2022` pays for both.

## Measuring a program

```sh
pina build
wc -c target/deploy/my_program.so
pina profile target/deploy/my_program.so        # static CU estimates
pina profile target/deploy/my_program.so --json # machine-readable
```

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

!!! note "Why not `use my_program::*`" That requires an rlib, which costs 20-35% of deployed size. Including the source with `#[path = ...]` gives tests the real types without the rlib. The one trade-off: `#[path]` includes create a second copy that `cargo llvm-cov` reports as uncovered, so put behavioural tests in `src/lib.rs` where coverage is measured and use `#[path]` only where a test needs to drive the program's own types from another crate.

## Keeping size from regressing

`scripts/compare-compute-units.ts` records ELF size alongside compute units for every example program, and the benchmark report on each pull request includes a size column. Treat an increase the same way you treat a compute-unit increase: investigate it, or keep the pull request unmerged.

Every example program now builds as `["cdylib"]` only and is compiled with fat LTO everywhere it is built for deployment or measurement: the `cargo build-<program>` aliases carry `--lto`, and `scripts/build-runtime-compute-units.ts` derives the flag from each manifest through the example inventory's `ltoEligible` flag, so the PR benchmark measures the artifact users actually deploy. A program whose harness needs the crate as a library follows the same three steps: drop `"lib"` from `[lib] crate-type`, replace the `tests/surfpool` rlib dependency on the program with a `#[path = "../../../src/lib.rs"]` source include (mirroring the program's `pina` features in the test crate, and re-exporting `program::*` at the harness root when the program's submodules use `crate::` paths), and add `--lto` to the program's build alias.

Measured on the same commit, fat LTO compared with the plain `--features bpf-entrypoint` build. The first five were converted and measured first; the remaining twenty-two follow:

| Program                | Without LTO | With LTO | Δ size       |
| ---------------------- | ----------- | -------- | ------------ |
| escrow                 | 73,976      | 46,680   | −37%         |
| staking-rewards        | 87,264      | 59,280   | −32%         |
| vesting                | 57,632      | 46,856   | −19%         |
| multisig               | 195,752     | 166,792  | −15%         |
| hello-solana           | 5,656       | 4,712    | −17%         |
| counter                | 36,056      | 18,160   | −50%         |
| migrations             | 57,696      | 39,624   | −31%         |
| privacy-pool           | 165,064     | 130,512  | −21%         |
| profile                | 25,992      | 17,432   | −33%         |
| role-registry          | 32,768      | 22,784   | −31%         |
| validation             | 26,064      | 17,480   | −33%         |
| optional-accounts      | 24,768      | 15,824   | −36%         |
| todo                   | 22,536      | 13,856   | −39%         |
| account-realloc        | 29,720      | 20,848   | −30%         |
| compact-accounts       | 42,840      | 33,528   | −22%         |
| remaining ten programs |             |          | −7…−56% each |

Across the twenty-two programs converted in the second pass the aggregate is 551,208 → 397,912 bytes (−27.8%), with per-program cuts from −7.5% (custom-errors, already minimal) to −49.6% (counter) and −53.6% (float-accounts).

Runtime compute units were verified on escrow with Surfpool, three runs each, fully deterministic: Make 29,535 → 29,105 CU and Take 32,230 → 31,658 CU, and the framework-comparison fixtures re-measured byte- and CU-identical after the creation-builder dedup below (counter `initialize` 3,295 CU). Fat LTO does not trade compute units for size here; it removes them, because the single codegen unit lets inlining collapse cross-crate glue that the unoptimized link kept as call sequences. Every entrypoint frame stays within the 4 KB stack limit after the switch (deepest: vesting at 3,992; multisig reaches exactly 4,096 — no offset exceeds it, its manifest documents the re-check rule, and its full e2e + Surfpool suites pass against the LTO ELF).

The PDA-creation builders share one allocation spine (`CompactCreationTarget::allocate_zeroed`, `PdaCreationTarget::allocate`), so a program that creates several account types pays the seed marshalling, signer assembly, and rent computation once instead of once per generic instantiation — the multisig example keeps 5,252 bytes this way. Each spine keeps the shape its users measured best with: the compact-creation spine stays a real outlined call, which is what collapses multisig's three instantiations into one shared function, while the PDA-creation spine is `#[inline(always)]`, because a single-instantiation program has no duplicate to collapse and pays only the call boundary — outlining it measured +80 CU on the counter fixture's `initialize`.

## Dispatch before parsing accounts

`dispatch_entrypoint!` replaces `nostd_entrypoint!` for a program routed by `#[discriminator(entrypoint)]`. Since [SIMD-0321](https://github.com/solana-foundation/solana-improvement-documents/blob/main/proposals/0321-vm-r2-instruction-data-pointer.md), active on every public cluster, the loader passes the entrypoint a pointer to the instruction data, so the router can read the discriminator before it touches an account. It then walks only the accounts the routed struct reads, instead of walking every account through pinocchio's deserializer first:

```rust,ignore
dispatch_entrypoint!(CounterInstruction);
```

`#[derive(Accounts)]` declares two counts for this: `ACCOUNT_LIMIT`, the most accounts the struct reads, and `ACCOUNT_MINIMUM`, the fewest it accepts. The router picks each route's walk from them at compile time:

- **Exact**, when the two are equal: the route parses a fixed-length array, so the struct's own length checks fold away, and any other count fails before the struct runs, with the error its parser would return.
- **Bounded**, when trailing optional fields may be absent: the walk rejects more than `ACCOUNT_LIMIT` accounts, and the struct reports a missing required one.
- **Leading**, for a struct with a `#[pina(remaining)]` slice, a hand-written parser, or the reserved `Migrate` route: the walk reads up to `ENTRYPOINT_ACCOUNT_CAPACITY` accounts and ignores the rest, which is what `nostd_entrypoint!` hands those routes.

Every check the routed struct and handler make still runs, and the program-ID and discriminator checks still come first. Account counts now take precedence over per-account checks: an instruction with more accounts than its struct reads fails with `TooManyAccountKeys`, and one with fewer than a fixed-length struct reads fails with `NotEnoughAccountKeys`, where the struct's parser could report an earlier field's failure first.

The walk is fastest inlined: a route with a fixed account count unrolls it and folds the checks its positions make impossible. Every route then carries its own copy, though, so a router with more than two routes calls one shared copy instead; the reserved `Migrate` route follows that choice without counting toward it. The shared copy costs 10 to 40 compute units per instruction and keeps large routers from growing.

| Program                    | `nostd_entrypoint!` | `dispatch_entrypoint!` | Change |
| -------------------------- | ------------------: | ---------------------: | -----: |
| hello comparison fixture   |               1,984 |                  1,616 |   −368 |
| counter comparison fixture |               8,424 |                  7,592 |   −832 |
| `counter_program`          |              13,192 |                 12,984 |   −208 |
| `migrations_program`       |              39,512 |                 37,952 | −1,560 |
| `escrow_program`           |              41,912 |                 38,912 | −3,000 |
| `staking_rewards_program`  |              52,504 |                 50,192 | −2,312 |

The first two routes' walks are inlined; `escrow_program` and `staking_rewards_program`, with seven and eight routes, share one. On the fixtures, `hello` fell from 146 to 136 compute units and the counter's `increment` from 378 to 360.

A large router can still come out larger, because every route parses its own fixed-length struct where the old router's identical parsing code merged. `multisig_program`, with twenty routes, measured 1,448 bytes larger, so it keeps `nostd_entrypoint!`. Measure both entrypoints on a program with many routes before switching.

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

Because there is no entrypoint account array on the default SIMD-0449 path, `nostd_entrypoint!` and `nostd_entrypoint_alloc!` need no `MAX_ACCOUNTS` capacity argument (a two-argument form is still accepted for source compatibility and ignored) and free up to 2,040 bytes of entrypoint stack frame (`255 × 8` bytes). On programs without the `account-resize` feature, the entrypoint touches zero per-account metadata before dispatching. With `account-resize` enabled, it still copies each account's initial data length into `RuntimeAccount::padding` so `AccountView::resize` can track growth.

Measured on SBPF v3 with fat LTO (Mollusk 0.16.4 for fixtures, Surfpool 1.8.0 for workspace examples):

| Program                       | `account-resize` | Legacy entrypoint | Default SIMD-0449 | Δ size | Runtime CU delta |
| ----------------------------- | ---------------- | ----------------: | ----------------: | -----: | ---------------: |
| hello fixture (`dispatch`)    | off              |             1,560 |               912 |   −648 |                0 |
| counter fixture (`dispatch`)  | off              |             5,384 |             4,256 | −1,128 |        −4 to −12 |
| vault fixture (`dispatch`)    | off              |             9,360 |             7,864 | −1,496 |        −3 to −12 |
| treasury fixture (`dispatch`) | off              |            23,400 |            22,312 | −1,088 |        0 to −106 |
| `hello_solana_program`        | on               |             2,416 |               936 | −1,480 |              −10 |
| `counter_program`             | on               |             7,704 |             7,488 |   −216 |         −2 to −6 |
| `migrations_program`          | on               |            34,440 |            33,768 |   −672 |       −15 to −44 |
| `escrow_program`              | on               |            34,688 |            34,672 |    −16 |       −16 to −29 |
| `staking_rewards_program`     | on               |            45,056 |            45,056 |      0 |       −12 to −36 |
| `privacy_pool_program`        | on               |           104,376 |           101,888 | −2,488 |        −2 to −29 |
| `multisig_program`            | on               |           140,056 |           137,688 | −2,368 |       −11 to −68 |

Single-account `dispatch_entrypoint!` routes read the lone account directly at `r1 + 8` without computing the trailing pointer-table offset, zero-account routes skip pointer resolution completely, and exact routes with up to four accounts fuse `RuntimeAccount::padding` initialization with writability and pointer-monotonicity checks so small routes stay fast while larger routers share a single out-of-line validator. Programs that enable `account-resize` without resizing any account (like `escrow_program`) still pay the `padding` initialization loop; disabling `account-resize` removes it completely.

> **Runtime requirement:** Default `nostd_entrypoint!`, `nostd_entrypoint_alloc!`, and `dispatch_entrypoint!` require both SIMD-0321 and SIMD-0449 (`ptr9umikaeAS7ZBBp2fsfRhie16F1V2jCKA2y6gXNAK`). SIMD-0449 is active on mainnet-beta (since epoch 1102), devnet (epoch 1099), testnet (epoch 981), and Mollusk 0.16.4+. Surfpool 1.8.0 offline mode disables SIMD-0449 by default and requires `--feature ptr9umikaeAS7ZBBp2fsfRhie16F1V2jCKA2y6gXNAK` (`pina_test` and `pina dev` pass it automatically); running a default SIMD-0449 binary on a runtime without SIMD-0449 faults reading past the program ID. Use `*_legacy!` when targeting older runtimes.

## Bound the legacy entrypoint account array

`nostd_entrypoint_legacy!` (and `nostd_entrypoint_alloc_legacy!`) accepts a second argument: the size of the account array the legacy record-walking entrypoint deserializes into (the default is `pinocchio::MAX_TX_ACCOUNTS`, 255). (The default SIMD-0449 `nostd_entrypoint!` allocates no stack array, so this trade-off applies only to the legacy fallback.) Pinocchio's legacy deserializer walks accounts five at a time and then copies the remaining one to four through an unrolled match. With five or fewer slots, the five-account loop can never run, so it disappears from the program. With more slots the loop stays, and a bounded array adds a second loop that skips accounts past the array, so the program grows instead.

The loader does not reject accounts beyond the array; it skips them. An array sized to exactly the widest instruction therefore hides an extra trailing account from `finish_exact`, and an over-supplied instruction that pina would otherwise reject with `TooManyAccountKeys` runs instead. The safe bound is one slot larger: the spare slot keeps the first extra account visible, so every instruction whose accounts struct ends with `finish_exact` still rejects it, however many extras follow.

`#[discriminator(entrypoint)]` computes that bound as `ENTRYPOINT_ACCOUNT_CAPACITY`: one more than the most accounts any route accepts, which is each accounts struct's `ACCOUNT_LIMIT` and the reserved `Migrate` route's slot count. A route that accepts any number of accounts makes it the full 255: a struct with a `#[pina(remaining)]` slice, directly or through a nested account group, and a hand-written parser that declares no limit. The declared `ACCOUNT_BOUND`, which counts a trailing slice as one slot, is not a limit, so the capacity never uses it. Pass the capacity as the second argument when using `nostd_entrypoint_legacy!` and the capacity is five or less:

```rust,ignore
nostd_entrypoint_legacy!(
	CounterInstruction::process_instruction,
	CounterInstruction::ENTRYPOINT_ACCOUNT_CAPACITY
);
```

| Program                            | Capacity | Default array | Bounded array | Δ size |
| ---------------------------------- | -------: | ------------: | ------------: | -----: |
| hello fixture                      |        2 |         4,680 |         2,944 | −1,736 |
| counter fixture                    |        4 |        10,456 |         9,416 | −1,040 |
| `examples/counter_program`         |        4 |        16,096 |        14,896 | −1,200 |
| `examples/migrations_program`      |      > 5 |        39,624 |        39,808 |   +184 |
| `examples/escrow_program`          |      > 5 |        44,712 |        45,104 |   +392 |
| `examples/staking_rewards_program` |      > 5 |        57,456 |        57,920 |   +464 |

The bounded walk also costs a few compute units, because the deserializer caps the account count and checks for accounts to skip: +1 on the hello fixture's `hello`, +1 on the counter fixture's `initialize`, and +4 on its `increment`. A smaller array does shrink the entrypoint's stack frame by eight bytes per slot removed, which matters for a program close to the 4 KB frame limit even when it costs size.

Accounts past the spare slot are never materialized, so the one observable difference from the full array is error precedence: a writable account whose duplicate sits past the spare slot fails with `TooManyAccountKeys` rather than `DuplicateMutableAccount`. Both reject the instruction. A program with a hand-written router, or one that reads accounts outside its routed accounts structs, must size its array itself by the same rule — its widest instruction plus one — and must keep the default when any instruction accepts unbounded trailing accounts.

## Prefer exclusive slice bounds in seed and signer assembly

Every `[..=len]` slice over a seed or signer array monomorphizes its own 216-byte `RangeInclusive<usize>::index` copy plus panic plumbing; the equivalent exclusive `[..len + 1]` inlines to a few instructions. Pina's PDA-creation CPI spine carried three of them — the derivation-seed slice, the combined-seed signer slice, and the signer-list slice — so every program that creates a PDA paid ~1.3 KB of deployed size for them. They now use exclusive bounds (each guarded by the `len < MAX` check that already ran), which measured −1,320 bytes and −92 compute units on the counter fixture's `initialize` with byte-identical behavior. Generated code and user code should follow the same shape: exclusive ranges over arrays whose filled prefix is `len + 1`.

## Size arrays that escape to syscalls by what the syscall reads

A stack array passed to a syscall keeps every store to it, because LLVM cannot see that the runtime reads only a prefix. Safe Rust initializes every slot, so a `[Seed; MAX_SEEDS]` that carries two seeds and a bump still costs sixteen slot writes. Pina's PDA-creation spine used to build three such 16-slot arrays per created account. It now sizes the derivation and signer seeds to the smallest of 4, 8, or 16 slots that holds the seeds plus the bump, and skips the signer array entirely when there are no extra signers. Because every `#[pda]` seed array has a compile-time length, only one size survives inlining. On the counter fixture that measured −944 bytes and −124 compute units on `initialize`. The same applies to program code: when a fixed-capacity array only exists to hand a prefix to a syscall, size it by the prefix the call actually uses.

[`DETAIL_POINTER_MESSAGE`]: https://docs.rs/pina/latest/pina/constant.DETAIL_POINTER_MESSAGE.html

## Convert entrypoint errors where they are returned

The entrypoint turns a `ProgramError` into the `u64` status the runtime reads. Pinocchio's `program_entrypoint!` does this in an `#[inline(never)]` function, an 864-byte comparison tree over every `ProgramError` variant that every program carries, even one whose errors are all constants. `nostd_entrypoint!` declares its own entrypoint instead: it deserializes accounts through the same pinocchio function and converts the error inline, so an error returned by value folds to its status code where it is returned. The comparison tree is only emitted for errors the compiler cannot see through, such as one returned by an outlined helper or a CPI. That measured −856 bytes on the hello fixture, which drops the tree entirely, and −1,048 on `escrow_program`, at no compute-unit cost.

## Create an account with one call, funded or not

The optional `create-account-allow-prefund` Cargo feature uses SIMD-0312's `CreateAccountAllowPrefund` for both fresh and pre-funded targets. It transfers the rent deficit, allocates, and assigns in one call, omitting the funding account when the target already covers its rent. The runtime must have SIMD-0312 activated when this feature is enabled. Default builds retain the zero-lamport `CreateAccount` branch and the transfer/allocate/assign fallback for pre-funded targets. On the counter fixture, the optional path measures 4,856 bytes and 1,485 CU on `initialize`, compared with the default's 5,456 bytes and 1,496 CU — smaller and faster on single-creation programs when SIMD-0312 is available. Quasar and both Anchor lines also support pre-funded targets; the hand-written Pinocchio fixture does not.

`invoke_fresh_with` and `invoke_signed_fresh_with` are the smaller opt-in path: they require a zero-lamport target, reject existing state, and emit only the original `CreateAccount` instruction. Anyone can send a lamport to a deterministic PDA and block initialization through this path. Use it when that griefing vector is acceptable or the caller already proved the target fresh; keep the permissive methods when the address must still initialize after a transfer.

## Keep a shared check's error at its call site

An out-of-line function that returns `ProgramResult` hands its result back through memory, so its caller cannot see which error it carries, and neither can the entrypoint's inline conversion. `assert_address` was the common case: LLVM kept `validate_address` out of line because the program and sysvar checks call it too. The address comparison and its failure log now live in one out-of-line helper that returns `bool`, while `validate_address` and `assert_address` are always inlined, so every call site returns `InvalidAccountData` as a constant and keeps a single copy of the comparison. Across the examples this measured smaller for 14 programs (−8 to −664 bytes), unchanged for 12, and +184 bytes for `privacy_pool_program`, where LLVM's inlining choices leave six more out-of-line call sites (+88 bytes of code, +96 of relocations). The counter fixture fell 80 bytes to 8,632.

Inlining the whole check instead, comparison and log at every call site, measured −248 bytes on the counter fixture but grew programs with many address checks by up to 624 bytes. On the SBF target each call to an out-of-line function also costs a 16-byte relocation next to its 8-byte instruction, so a helper pays for itself only when enough call sites share it. Program code can use the same shape: give a check that many call sites share an out-of-line part that returns `bool`, and build the error where it is returned.
