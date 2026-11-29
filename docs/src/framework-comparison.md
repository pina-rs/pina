# Framework comparison

Four programs spanning tiny to large complexity, built with five frameworks, measured two ways. Size decides what a deployment costs in rent; compute units decide how much of a transaction's budget the instruction spends. All four tables below are produced by one command:

```sh
devenv shell -- benchmark:frameworks
```

That command rebuilds every program and rewrites the generated region of this page and of the repository readme, so the published numbers cannot drift from the code that produced them.

## What is measured

Every program is a standalone crate under `benchmarks/framework-comparison/programs`. There are four of them, covering tiny, small, medium, and large program shapes:

- **Hello world (tiny, 1 ix)** — one instruction and one static log line. Framework rows check a signer, except the hand-written Pinocchio row and the explicitly unchecked Pina variant.
- **Counter (small, 2 ix)** — a PDA seeded by `b"counter" + authority`, a ten-byte account holding a discriminator, a bump, and a `u64` count, with `initialize` and `increment` instructions.
- **Vault (medium, 4 ix)** — a per-authority SOL vault PDA (`b"vault" + authority`) with `initialize`, `deposit` (System Program CPI transfer), `withdraw` (direct lamport debit), and `close` (account zeroing and full rent reclamation).
- **Treasury (large, 10 ix, 3 PDA types)** — a multi-member treasury with `TreasuryConfig`, `Member`, and `Proposal` PDAs covering `init_treasury`, `set_guardian`, `set_paused`, `deposit`, `add_member`, `update_member`, `remove_member`, `create_proposal`, `approve_proposal`, and `execute_proposal`.

Together these expose both fixed framework overhead (entrypoint, dispatch, error handling, rent/CPI helpers) and per-instruction scaling as a program grows to ten routes and multiple PDA namespaces.

Size is the deployed `.so` in bytes. Compute units are measured by executing each instruction in a Mollusk VM and reading the counter the runtime charged, so they include CPI costs the program triggers. A program that fails, overflows SBF's 4,096-byte stack frame, or does not leave the expected account state aborts the run rather than reporting a fast number for work it never did.

### Build configuration

The comparison is meant to show framework overhead, not build settings, so every row is built as favourably as possible and identically:

- `cargo build-sbf --tools-version v1.58 --lto` (`sbpf-solana-solana` target)
- `lto = "fat"`, `codegen-units = 1`, `opt-level = 3`, overflow checks off
- `crate-type = ["cdylib"]` only, which is what lets LTO apply at all

Each program uses its framework's recommended entrypoint. For Pina that is `dispatch_entrypoint!` over the `#[discriminator(entrypoint)]` router: it reads the instruction through the loader's instruction-data pointer, then walks only the accounts the routed instruction reads, rejecting extra trailing accounts and aliased mutable slots.

**The unchecked Pina hello is an explicit benchmark opt-in.** It enables the fixture's `benchmark-unchecked` feature, which selects `#[discriminator(entrypoint, skip_program_id_check)]` and omits the handler's signer and exact payload-length checks. It retains discriminator parsing and account-count checks. The default Pina row retains every check. These rows measure different validation policies; the unchecked row is not a claim of equivalent security to a framework that checks a signer.

See [Program size](./program-size.md) for why those settings matter and what each one is worth on its own.

## Results

<!-- BEGIN GENERATED: framework-comparison -->

### Hello world (tiny, 1 ix)

| Framework                | Version       | Size (bytes) | `hello` CU | vs Pinocchio size |
| ------------------------ | ------------- | -----------: | ---------: | ----------------: |
| Pina                     | 0.25.1        |        1,560 |        130 |              −51% |
| Pina (unchecked hello)   | 0.25.1        |        1,352 |        112 |              −57% |
| Pinocchio (hand-written) | 0.12.0        |        3,160 |        111 |               +0% |
| Quasar                   | rev `5d6adbb` |        1,880 |        119 |              −41% |
| Anchor v1                | 1.2.2         |       67,832 |        362 |            +2047% |
| Anchor v2 (`lang-v2`)    | 2.0.0-rc.4    |        3,136 |        158 |               −1% |

### Counter (small, 2 ix)

| Framework                | Version       | Size (bytes) | `initialize` CU | `increment` CU | vs Pinocchio size |
| ------------------------ | ------------- | -----------: | --------------: | -------------: | ----------------: |
| Pina                     | 0.25.1        |        5,456 |           1,496 |            352 |              −16% |
| Pina (SIMD-0312)         | 0.25.1        |        4,856 |           1,485 |            352 |              −25% |
| Pinocchio (hand-written) | 0.12.0        |        6,504 |           1,489 |          1,719 |               +0% |
| Quasar                   | rev `5d6adbb` |       12,040 |           3,471 |            338 |              +85% |
| Anchor v1                | 1.2.2         |      148,880 |          12,601 |          2,814 |            +2189% |
| Anchor v2 (`lang-v2`)    | 2.0.0-rc.4    |        9,408 |           3,557 |            640 |              +45% |

### Vault (medium, 4 ix)

| Framework                | Version       | Size (bytes) | `initialize` CU | `deposit` CU | `withdraw` CU | `close` CU | vs Pinocchio size |
| ------------------------ | ------------- | -----------: | --------------: | -----------: | ------------: | ---------: | ----------------: |
| Pina                     | 0.25.1        |        9,016 |           1,411 |        1,485 |           312 |        338 |               −4% |
| Pina (SIMD-0312)         | 0.25.1        |        8,928 |           1,396 |        1,478 |           312 |        338 |               −5% |
| Pinocchio (hand-written) | 0.12.0        |        9,408 |           1,393 |        2,837 |         1,656 |      1,675 |               +0% |
| Quasar                   | rev `5d6adbb` |       15,368 |           2,101 |        1,443 |           285 |        254 |              +63% |
| Anchor v1                | 1.2.2         |      166,184 |           6,682 |        4,569 |         2,989 |      2,796 |            +1666% |
| Anchor v2 (`lang-v2`)    | 2.0.0-rc.4    |       39,296 |           2,176 |        2,342 |           588 |        577 |             +318% |

### Treasury (large, 10 ix, 3 PDA types)

| Framework                | Version       | Size (bytes) | `init_treasury` CU | `set_guardian` CU | `set_paused` CU | `deposit` CU | `add_member` CU | `update_member` CU | `remove_member` CU | `create_proposal` CU | `approve_proposal` CU | `execute_proposal` CU | vs Pinocchio size |
| ------------------------ | ------------- | -----------: | -----------------: | ----------------: | --------------: | -----------: | --------------: | -----------------: | -----------------: | -------------------: | --------------------: | --------------------: | ----------------: |
| Pina                     | 0.25.1        |       22,528 |              1,421 |               274 |              90 |        1,285 |           1,681 |                537 |                629 |                1,785 |                   608 |                   676 |               −7% |
| Pina (SIMD-0312)         | 0.25.1        |       23,240 |              1,410 |               274 |              90 |        1,278 |           1,669 |                538 |                628 |                1,772 |                   608 |                   676 |               −4% |
| Pinocchio (hand-written) | 0.12.0        |       24,096 |              1,437 |             1,677 |              87 |        1,259 |           3,090 |              3,349 |              3,353 |                3,150 |                 3,378 |                 3,440 |               +0% |
| Quasar                   | rev `5d6adbb` |       35,024 |              1,838 |               263 |              65 |        1,217 |           2,820 |                537 |                584 |                2,575 |                   621 |                   683 |              +45% |
| Anchor v1                | 1.2.2         |      241,040 |              5,517 |             3,169 |           1,567 |        3,177 |          11,549 |              5,095 |              5,808 |               10,590 |                 5,586 |                 7,414 |             +900% |
| Anchor v2 (`lang-v2`)    | 2.0.0-rc.4    |       69,232 |              1,937 |               612 |             147 |        1,912 |           3,200 |              1,188 |              1,224 |                3,002 |                 1,306 |                 1,374 |             +187% |

<!-- END GENERATED: framework-comparison -->

## Reading the numbers

**The account layouts are not identical in every row.** Pina, Pinocchio, and Quasar store compact 1-byte-discriminator layouts (for example, 10 bytes for `CounterState` and 50 bytes for `VaultState`). Anchor v1 prefixes an eight-byte discriminator and borsh-packs the payload (17 bytes for `CounterState`, 57 bytes for `VaultState`); Anchor v2 prefixes the same eight bytes and pads to alignment (24 bytes for `CounterState`, 64 bytes for `VaultState`). That is inherent to each framework's account model rather than a tuning choice.

**Anchor v1's size is its dependency stack, not its logic.** The v1 line builds on `solana-program` with std, a heap, and borsh, so even a one-instruction hello world carries tens of kilobytes of runtime the SBF deployer uploads and rents. That is the cost the `no_std` frameworks in the other rows exist to avoid.

**Quasar omits several checks that Pina enforces by default.** Inspecting the compiled SBF binaries shows that Quasar omits the `program_id == &ID` comparison (~16 CU per instruction), accepts trailing extra accounts instead of enforcing exact account counts (`TooManyAccountKeys`), performs unchecked lamport addition on `close` without zeroing account data bytes or rejecting `vault == recipient`, and does not maintain runtime `Ref`/`RefMut` borrow tracking. Even while paying for all of those checks, Pina produces 17–55% smaller binaries (up to 60% with SIMD-0312) and lower total workflow CU on `counter`, `vault`, and `treasury` — and beats Quasar outright on `treasury`'s `approve_proposal`, `execute_proposal`, `add_member`, `create_proposal`, and `init_treasury` instructions.

**Pina and Pinocchio receive PDA bumps as instruction arguments**; Quasar and both Anchor lines derive bumps on-chain during creation. On reads and updates, Pina verifies stored bumps via coalesced `sol_sha256` (`is_derived_address`), avoiding the ~1,500 CU `sol_create_program_address` syscall that the hand-written Pinocchio fixtures invoke.

**The Pinocchio row is a hand-written baseline.** Its hello only logs: it does not validate a signer, program ID, or instruction discriminator. Its `counter`, `vault`, and `treasury` fixtures use raw `CreateAccount` without pre-funded PDA griefing protection, omit `program_id == &ID` checks, and omit duplicate-mutable account checks. Default Pina retains every one of those checks while compiling to smaller `.so` binaries than Pinocchio across all four program sizes.

**Pina's account creation supports pre-funded targets.** The fixtures use `CreateProgramAccountWithUncheckedBump`. On Solana SBF when no extra signers are passed and the target account is not already a transaction signer, the runtime's `sol_invoke_signed_c` verifies off-curve PDA derivation for the target signer under the executing program ID, and the subsequent discriminator write enforces `owner == executing_program_id`, avoiding a redundant pre-CPI `sol_sha256` syscall. When `self.account.is_signer()` is already true (for example an external keypair signer or re-entrant CPI), execution falls back to pre-CPI `sol_sha256` PDA verification so non-PDA signers are still rejected with `InvalidSeeds`. The default row uses the legacy `CreateAccount` + pre-funded fallback sequence. The separately labelled SIMD-0312 row enables the optional `create-account-allow-prefund` Cargo feature: one `CreateAccountAllowPrefund` CPI transfers the rent deficit, allocates, and assigns. That option requires SIMD-0312 on the deployment cluster. Quasar and both Anchor lines also support pre-funded targets; the hand-written Pinocchio fixtures do not. The verifier exercises both Pina modes on `counter` and `vault` with one lamport, exact rent, and surplus rent, checking the owner, size, state, and exact funding balances.

`invoke_fresh_with` is the smaller opt-in path for a program that rejects a pre-funded target: it uses the original `CreateAccount` instruction. A third party sending a lamport to a deterministic PDA before initialization can block that path. Use it only where that griefing vector is acceptable or the caller already proved the target fresh.

The distinction between the canonical and unchecked builders is the other thing to keep in mind. The canonical builder proves the supplied bump is the highest valid one, so a seed namespace maps to exactly one address; the unchecked builder proves only that the supplied bump derives the account's address, which is about 9,200 CU cheaper per creation. A non-canonical bump creates a second valid address that canonical derivation will not find — harmless for a per-authority counter, wrong for a vault that another program derives by seed alone. Every PDA-creating example in this repository that supplies a bump uses the unchecked builder.

## Reproducing

```sh
devenv shell -- benchmark:frameworks
```

The command needs the Agave SBF toolchain (for `cargo build-sbf`) and network access on the first run, because the Quasar and Anchor programs depend on pinned revisions or versions of their upstream releases. The Anchor v1 fixtures pin the latest stable `anchor-lang` and the v2 fixture pins the published pre-release crate; Quasar pins a revision because it publishes no versioned crates. Every fixture is a standalone crate so those dependencies never enter the workspace lockfile.

Regenerating rewrites the tables in whatever alignment the script emits, so follow it with `fix:format` to restore dprint's column alignment.
