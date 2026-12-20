# `pina_lints`

<p align="center">
	<img
		src="https://raw.githubusercontent.com/pina-rs/pina/main/.github/assets/logo.png"
		alt="Pina: a pineapple made from interlocking ribbons"
		width="140"
	>
</p>

<!-- {=cratePinaLintsOverview} -->

`pina_lints` implements Pina's 7 compiler security lints (6 MIR dataflow lints and 1 HIR guard-binding lint) and the `pina_lint_driver` binary executed by `pina lint`. The driver links the catalog directly into one rustc wrapper to prove CFG- and dataflow-level invariants — borrow-guard leaks across CPIs, unused borrow-guard bindings, dynamic CPI target authentication, post-CPI balance reloads, bounded remaining accounts, canonical PDA bumps, and raw sysvar checks — complementing Pina's stable-Rust capability types and Clippy defaults.

<!-- {/cratePinaLintsOverview} -->

Each lint lives in its own module under `lints`, declares itself with `declare_late_lint!`, and registers centrally in `register_all_lints`. Six of the seven lints run on a shared `rustc_middle::mir` forward-dataflow engine (`lints::mir_analysis`) and one runs on HIR for machine-applicable autofixes; the crate ships the bundled `pina_lint_driver` binary executed as `RUSTC_WORKSPACE_WRAPPER`.

The lints complement Pina's stable-Rust capability handles, `clippy.toml` security defaults, tests, and audits; they do not prove that a program's economic design is safe.

<!-- {=crateReadmeBadgeRow:"pina_lints"} -->

<p align="center">
	<a href="https://crates.io/crates/pina_lints"><img alt="Crates.io" src="https://img.shields.io/badge/crates.io-pina__lints-orange?logo=rust&style=flat-square"></a>
	<a href="https://docs.rs/pina_lints/"><img alt="Docs.rs" src="https://img.shields.io/badge/docs.rs-pina__lints-1f425f?logo=docs.rs&style=flat-square"></a>
	<a href="https://github.com/pina-rs/pina/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/pina-rs/pina/ci.yml?label=CI&logo=githubactions&style=flat-square"></a>
	<a href="https://codecov.io/gh/pina-rs/pina"><img alt="Coverage" src="https://img.shields.io/codecov/c/github/pina-rs/pina?label=coverage&logo=codecov&style=flat-square"></a>
	<a href="https://opensource.org/license/apache-2.0"><img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-blue?logo=apache&style=flat-square"></a>
</p>

<!-- {/crateReadmeBadgeRow} -->

<!-- {=pinaLintsGuide} -->

## Installation and execution

Run the catalog shipped with your installed Pina CLI:

```bash
pina lint
# Apply machine-applicable suggestions, then inspect the diff.
pina lint --fix
# Print the contract, rationale, and blessing guidance for one lint.
pina lint --explain require_post_cpi_balance_reload
```

`pina lint` resolves a `pina_lint_driver` built for the project's active toolchain — bundled next to the CLI, cached from a previous run, or downloaded from the Pina release matching the CLI — then invokes Cargo with the driver as `RUSTC_WORKSPACE_WRAPPER`. Cargo calls the driver with the arguments it would have passed to `rustc`; the driver registers every lint compiled into this crate, and compilation continues normally. Cargo preserves and nests an existing `RUSTC_WRAPPER`, such as `sccache`, outside the lint driver. Because the lints are statically linked into the driver, no external lint tooling is downloaded or installed.

The driver reads four environment variables:

- `PINA_LINT_NO_DEPS`: skip dependency crates.
- `PINA_LINT_LEVELS`: forward configured lint levels to `rustc` (see [Configuring lint levels](#configuring-lint-levels)).
- `PINA_LINT_ONLY`: restrict linting to a single lint.
- `PINA_LINT_LIST`: print the lint catalog instead of compiling.

`PINA_LINT_NO_DEPS`, `PINA_LINT_LEVELS`, and `PINA_LINT_ONLY` are recorded in dep-info, so changing them invalidates Cargo's cached check results.

`pina_lints` itself is nightly-only because the lint passes and driver link against the Rust compiler's unstable `rustc_private` crates (`rustc_middle::mir` and `rustc_hir`). Because those crates are not ABI-compatible across nightlies, a driver loads only against the exact compiler revision it was built with, so `pina lint` negotiates a driver for whatever toolchain the project activates rather than requiring one pinned nightly. Pass `pina lint --build-driver` to build the driver locally from crates.io for a nightly without a prebuilt driver. Run `pina doctor` to inspect the active toolchain, the resolved driver, and the remedy when none resolved.

Pina contributors run the in-workspace driver when changing a lint:

```sh
devenv shell -- security:pina-lint
```

`security:pina-lint` builds the workspace's `pina_lint_driver` binary and runs Cargo with `RUSTC_WORKSPACE_WRAPPER` pointing at it, discovering every package under `examples/` and every `security/*/secure` fixture, then checks each one in the driver's no-deps mode with `--locked`. Insecure fixtures are intentionally excluded because they preserve examples of unsafe patterns.

Both gates pin `PINA_LINT_LIST=0`, `PINA_LINT_ONLY=""`, and the effective `PINA_LINT_LEVELS` through Cargo command-line configuration. Cargo's project `[env]` entries can override a parent environment with `force=true`, so setting these variables in the parent process alone does not protect a custom gate. Custom Cargo invocations must also set `env.<name>.value`, `env.<name>.force=true`, and `env.<name>.relative=false` with `--config` for each of these three controls. Direct driver invocations retain catalog and single-lint modes for tooling and UI tests.

## 4-tier security enforcement

Pina enforces security invariants at the earliest layer that can prove them soundly:

1. **Tier 1 — Type system & proc macros (stable Rust, 0 CU):** `!Copy` capability handles (`ReadonlyAccount`, `WritableAccount`, `SignerAccount`, `WritableSignerAccount`, `ReadonlyAccounts`, `WritableAccounts`), safe-by-default zeroing `close_with_recipient` / `close_account_typed`, typestate `TokenProgramHandle` + `UncheckedTokenMintRef` / `UncheckedTokenAccountRef` / `UncheckedToken2022MintRef` / `UncheckedToken2022AccountRef` Token-2022 extension policies, `#[account]` module-scoped discriminator guards paired with `assert_unique_account_discriminators!` for cross-module and cross-width uniqueness, `InstructionsView::try_from_account` / `try_from_readonly` top-level enforcement, `#[account(..., non_closable)]` for stateful accounts, and compile-time `#[pina(remaining, distinct = false)]` doc-comment checks (at least 5 words on mutable remaining slices).
2. **Tier 2 — Standard Clippy & `no_std` (stable Rust, scaffolded by `pina init`):** `#![no_std]` without `alloc`, `overflow-checks = true` in `[profile.release]`, `clippy::arithmetic_side_effects`, `clippy::large_stack_arrays` / `clippy::large_stack_frames` (`stack-size-threshold = 768`), and `clippy::disallowed_methods` in `clippy.toml` blocking raw `bytemuck::*`, `is_on_curve`, and unchecked sysvar constructors across every function including helpers.
3. **Tier 3 — `pina_cli` IDL & ABI validation:** Structural `declare_id!`, canonical entrypoint dispatch, explicit discriminators, and cross-width byte-prefix discriminator collision checks.
4. **Tier 4 — `pina_lints` compiler lints (6 MIR + 1 HIR):** Control-flow-sensitive, alias-aware `rustc_middle::mir` dataflow proofs (plus one HIR guard-binding lint) for invariants that require full CFG, dominance, and drop-liveness analysis across every function (including helpers and closures).

Note on Tier 2 `clippy::large_stack_frames`: `pina init` sets `stack-size-threshold = 768` in `clippy.toml` alongside `large_stack_frames = "deny"` and `large_stack_arrays = "deny"`. Because host `cargo clippy` runs unoptimized, macro-generated `#[discriminator(entrypoint)]` and `#[account]` impls (especially with migrations or CPI-heavy handlers) can exceed 768 bytes in debug MIR even when the optimized SBF release frame fits well within Solana's 4,096-byte budget. When host-only debug MIR triggers false positives on generated impls, add `#![cfg_attr(not(any(target_os = "solana", target_arch = "bpf")), allow(clippy::large_stack_frames))]` to `src/lib.rs` while keeping `large_stack_arrays = "deny"` strictly enforced everywhere and `large_stack_frames = "deny"` active on SBF targets.

## Importing the lints

Every lint constant and pass is public:

```rust,ignore
use pina_lints::lints::require_program_check_before_cpi::REQUIRE_PROGRAM_CHECK_BEFORE_CPI;
use pina_lints::lints::require_program_check_before_cpi::RequireProgramCheckBeforeCpi;
```

Tooling that needs to validate lint names or enumerate the catalog can read `pina_lints::LINT_NAMES`, which lists every lint in the crate in catalog (alphabetical) order.

## Configuring lint levels

Lint levels are configured in the project's `pina.toml` under the `[lints]` table. Each entry maps a lint name to `allow`, `warn`, or `deny`; lints that are not listed use their built-in default level (the "Level" column in the catalog below). The Pina CLI reads the table and passes the result to `pina_lint_driver` through the `PINA_LINT_LEVELS` environment variable; the driver forwards each level to `rustc` as an `--allow`, `--warn`, or `--deny` argument.

```toml
[lints]
deny_unused_account_borrow_guards = "deny"
require_bounded_remaining_accounts = "allow"
```

Deny-level security lints should not be disabled at crate scope; see the [suppression policy](#suppression-policy) below.

## Complete lint catalog

| Lint                                      | Level | Engine | Primary invariant                                  |
| ----------------------------------------- | ----- | ------ | -------------------------------------------------- |
| `deny_account_borrows_across_cpi`         | deny  | MIR    | Mutable data guards end before any CPI             |
| `deny_unused_account_borrow_guards`       | warn  | HIR    | Unread borrow guards are discarded immediately     |
| `require_bounded_remaining_accounts`      | deny  | MIR    | Caller-controlled account loops have a const bound |
| `require_canonical_bump_before_pda_write` | deny  | MIR    | PDA namespaces prove canonical bump on every path  |
| `require_post_cpi_balance_reload`         | deny  | MIR    | Token CPI destinations are reloaded after the CPI  |
| `require_program_check_before_cpi`        | deny  | MIR    | Dynamic CPI targets are authenticated on all paths |
| `require_sysvar_assert_before_sysvar_use` | deny  | MIR    | Raw sysvar accounts are asserted before reading    |

## Security and correctness reference

### `deny_account_borrows_across_cpi`

Runs a MIR forward may-live dataflow analysis over `RefMut` account-data borrow guards across every function, closure, and helper. Detects any CPI call — `.invoke()`, `.invoke_signed()`, `.invoke_with_program()`, `.invoke_signed_with_program()`, `.invoke_with_unverified_program()`, `.invoke_signed_with_unverified_program()`, or free-function `pinocchio::cpi::invoke*` — reachable while a mutable account-data borrow guard may still be live.

```rust
let amount = {
	let state = vault.as_account_mut::<Vault>(&ID)?;
	state.amount
};
transfer.invoke()?;
```

Because the analysis uses rustc's drop-elaborated MIR CFG, guards dropped in both arms of an `if`/`else` are known dead after the merge, while `mem::forget` and shadowed `drop()` functions keep the borrow live.

### `deny_unused_account_borrow_guards`

Warns when a borrow guard returned by `try_borrow()`, `try_borrow_mut()`, `as_account()`, `as_account_mut()`, or `try_borrow_data*()` is bound to an unused local without being read or dropped. Offers machine-applicable autofixes via `pina lint --fix`.

```rust
let _ = account.try_borrow()?;
```

### `require_bounded_remaining_accounts`

Runs a MIR forward dataflow analysis over remaining-account slices, capability handles (`ReadonlyAccounts`, `WritableAccounts`), cursors, and iterators (`remaining_accounts`, `remaining()`, `take_remaining()`, `take_remaining_readonly()`, `remaining_mut_distinct()`, `remaining_writable_distinct()`, and `AccountsCursor`). Requires every loop or iterator consumer over caller-controlled remaining accounts to be bounded by a compile-time constant `.take(MAX)` or a dominating constant-bound length check (`remaining.len() <= MAX`).

```rust
const MAX_REMAINING: usize = 8;
if remaining.len() > MAX_REMAINING {
	return Err(ProgramError::InvalidArgument);
}
for account in remaining {
	// ...
}
```

### `require_canonical_bump_before_pda_write`

Runs MIR must-analysis dominance checks across every function (including helper functions) to verify that `assert_canonical_bump()` succeeded on every continuing path — and was not invalidated by reassignment or mutable borrow — before `assert_seeds_with_bump()` is called on the same account.

```rust
let bump = vault.assert_canonical_bump(&[b"vault", owner.address().as_ref()], &ID)?;
vault.assert_seeds_with_bump(&[b"vault", owner.address().as_ref(), &[bump]], &ID)?;
```

`CreateProgramAccount`, `CreateProgramAccountWithBump`, generated `assert_seeds()`, and `assert_stored_bump()` validate canonicality or stored bumps internally and require no separate assertion.

### `require_post_cpi_balance_reload`

Runs two-stage MIR dataflow analysis (account-identity propagation + snapshot/reload value classification) across every function. After a value-moving token CPI (`Transfer`, `TransferChecked`, `MintTo`, `MintToChecked`), a balance snapshot read before the CPI may only be compared against a post-CPI reload or constant, subtracted from a reload to compute a delta (`after.checked_sub(before)`), or added to such a delta. Custody-named destinations (`vault`, `custody`, `reserve`, `pool`) must additionally be read before and after every transfer with no intervening CPI.

```rust
let token = TokenProgramHandle::verify_any(token_program)?;
let before = vault
	.as_token_account_for_program(token.program_id())?
	.allow_any_extensions()
	.amount();
TransferChecked::new(source, mint, vault, owner, amount, decimals)
	.invoke_with_program(token.program_id())?;
let after = vault
	.as_token_account_for_program(token.program_id())?
	.allow_any_extensions()
	.amount();
let received = after
	.checked_sub(before)
	.ok_or(ProgramError::ArithmeticOverflow)?;
```

Static `.invoke()` / `.invoke_signed()` calls on legacy SPL `pinocchio_token` builders are exempt because SPL Token cannot charge transfer fees.

### `require_program_check_before_cpi`

Runs MIR must-analysis dominance checks to detect `invoke_with_unverified_program()` and `invoke_signed_with_unverified_program()` calls without a preceding `assert_program()`, `assert_address()`, or `assert_addresses()` proof on the exact target account against a compile-time immutable `Freeze` constant or static.

```rust
token_program.assert_program(&token::ID)?;
transfer.invoke_with_unverified_program(token_program.address())?;
```

Taking either unverified CPI method as a function value is denied directly so the exact dynamic target argument remains visible to the analyzer. Prefer `.invoke_with_program()` / `.invoke_signed_with_program()` or typed `TokenProgramHandle` when possible.

### `require_sysvar_assert_before_sysvar_use`

Runs MIR must-analysis dominance checks across every function, closure, coroutine, and helper to verify that raw sysvar account reads are preceded by `assert_sysvar()` with the matching canonical `pina_sdk_ids::sysvar::<name>::ID` (from the separate `pina_sdk_ids` crate, which is not re-exported by `pina`) on every continuing path. Known unchecked typed sysvar constructors (`Clock::from_bytes`, `Rent::from_bytes`, `Instructions::new_unchecked`, `SlotHashes::new_unchecked`) are rejected wherever they are called or taken as function values.

```rust
// Preferred: checked loaders re-exported directly by `pina` (no `pina_sdk_ids` dependency required).
let clock = pina::sysvars::clock::Clock::from_account_view(clock_account)?;
let slot = clock.slot;
```

Prefer the checked loaders re-exported directly by `pina` — `pina::sysvars::clock::Clock::from_account_view()`, `pina::sysvars::rent::Rent::from_account_view()`, `pina::sysvars::slot_hashes::SlotHashes::from_account_view()`, and `pina::introspection::InstructionsView::try_from_account()` — wherever available. When reading raw sysvar account bytes directly, add `pina_sdk_ids` to `Cargo.toml` and call `assert_sysvar(&pina_sdk_ids::sysvar::<name>::ID)?` before reading.

## Suppression policy

Prefer making validation and bounds explicit instead of suppressing a finding. When a false positive cannot be expressed more clearly, scope `#[allow(...)]` to the smallest item and add a doc comment explaining the invariant. Deny-level security lints should not be disabled at crate or workspace scope.

## Testing

UI fixtures live under `tests/ui/<lint>/`. Each fixture is compiled with the bundled `pina_lint_driver` — the lints are statically linked into the driver — and the emitted diagnostics are compared with the committed `.stderr` file next to the fixture. `PINA_LINT_ONLY` restricts the driver to the lint under test so each fixture exercises one lint in isolation.

Fixtures support two directives:

- `// aux-build: <name>.rs` — compile `auxiliary/<name>.rs` first and pass it to the fixture through `--extern`. The auxiliary source chooses its own crate type through `#![crate_type]` (for example proc-macro fixtures); sources without an inner attribute fall back to a plain library.
- `// normalize-stderr-test: "<regex>" -> "<replacement>"` — rewrite the actual stderr before comparing it with the expectation. Paths under the fixture directory are replaced with `$DIR` first, mirroring the convention of the Rust repository's UI tests.

To update a `.stderr` expectation, run the test, copy the saved actual stderr over the `.stderr` file, and re-run. On a mismatch the harness saves the actual stderr to a `pina-lints-ui` directory under the system temp directory and prints the saved path in its failure report.

<!-- {/pinaLintsGuide} -->
