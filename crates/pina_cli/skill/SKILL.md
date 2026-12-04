---
name: pina
description: Create, audit, and maintain no_std Solana programs built with Pina and pinocchio. Use for Pina project setup, program identity, account and instruction authoring, PDA validation, schema migrations and wire-format compatibility, diagnostics, IDL or client generation, SBF profiling, tests, and project upgrades.
---

# Pina

Build Pina programs that are small, explicit, and safe at the account boundary. Preserve the project's chosen structure and commands unless the user asks for a redesign.

## Establish the local contract

Before changing code:

1. Read the nearest `AGENTS.md`, `Cargo.toml`, `.cargo/config.toml`, and project documentation.
2. Inspect the installed interface with `pina --help` and `pina <command> --help`; do not rely on remembered flags.
3. Identify the program crate, its `pina` version and features, its entrypoint feature, and its existing test harness.
4. Treat generated IDLs and clients as derived files. Find the repository's generation command before editing them.

When no project exists, read [references/project-setup.md](references/project-setup.md). For an existing program, select only the reference that matches the task.

This guidance also travels inside the toolkit itself: `pina skill read <topic>` prints any of these documents as raw Markdown (`pina skill` lists them), and `pina skill install --dir <directory>` writes the whole skill into an agent runtime's skill directory. Point a teammate or a fresh machine at that instead of copying files by hand.

## Non-negotiable program invariants

- Preserve `no_std` compatibility for on-chain code. Keep host-only tooling and test dependencies outside the program runtime path.
- Do not introduce `unsafe` code or unstable features.
- Validate account identity, signer status, writability, ownership, and data shape before casts, mutation, lamport transfers, resize operations, or CPI.
- Use explicit discriminator values and type-specific PDA seed namespaces. Prefer canonical bump validation.
- Construct account-management operations and generated CPIs as documented instruction structs, then call `.invoke()` or `.invoke_signed(signers)`. Do not recreate the removed free-function helper API.
- Keep instruction dispatch deterministic: parse once, match explicitly, then construct and validate the accounts type for that instruction.
- Maintain discriminator-first layouts expected by Pina and PinaPod. Use bounded `String<N>` and `Vec<T, N>` schema types, not heap-backed standard-library collections. Use `#[account(compact)]` and `#[instruction(..., compact)]` only for Pina's documented compact grammar.
- Preserve error values and wire formats unless the user explicitly accepts a compatibility change. Published migration history is immutable: never edit a released schema, transition file, or recorded hash, and fix a defect with a new version.
- After changing a migration-aware account, instruction payload, or event, run `pina migrations create` and resolve every generated `TODO(pina-manual-migration)` transition before building. An unfinished transition or a drifted schema blocks the build.
- Finish every migration-aware change with `pina migrations check` and report its result. It is the only command that catches the drift gates a build does not, including a stale generated `tests/abi_layout.rs`. Never describe migration work as complete on the strength of a passing build alone.
- Never strip a version envelope the manifest records (including via `migrations = false` on a recorded contract) and never hand-edit `migrations/manifest.json`, `migrations/publications.json`, `tests/abi_layout.rs`, or generated transition files. Regenerate clients after `create` so the manifest and the generated clients stay in sync.
- The migration policy and version width live only in `migrations/manifest.json`; set them with `pina migrations create --auto <POLICY>` and `--version-type <WIDTH>`, never in `pina.toml`, which refuses the retired `[migrations].auto` and `[migrations].version_type` keys. Under an `auto` policy, an instruction is a snapshot without a version byte. Once published, its payload is fixed: a new payload needs a new discriminator (`PublishedPayloadChanged`), and a published instruction can neither gain nor lose the `migrations` envelope (`EnvelopeAddition`, `EnvelopeRemoval`). Events are versioned, never converted.
- Treat these as stop signs, not obstacles to clear: a `vN_to_vM.rs.stale` file (a hand-written body for an older draft layout, to be ported by hand, never copied back), a ledger entry that "pins no versions" (restore `migrations/publications.json` from version control), an ABI `0.20` ledger that names versions without pinning them (verify the manifest against version control before `pina migrations reconcile --pin-legacy`), and `ProgramIdentityChanged` on a published history (restore the original `declare_id!`). Never delete `migrations/` or blank receipt history to make a check pass.
- Generated clients decode bytes; they do not prove where the bytes came from. Code built on them must check account owners, attribute events through `parse<Program>EventsFromLogs` over complete transaction logs, and validate values it relies on. See [references/cli-and-codegen.md](references/cli-and-codegen.md#using-generated-clients-safely).
- Keep programs and deployments post-quantum ready: default clients and tests to SIMD-0385 Transaction v1, never assume `is_signer` accounts are on-curve Ed25519 keys, pair every Instructions-sysvar authorization check with `pina::introspection::assert_top_level_instruction()`, never close stateful Winternitz/XMSS accounts, and govern mainnet upgrades through an off-curve PDA multisig (`pina deploy --buffer-only`) or make deployments immutable (`pina deploy --immutable`).

Read [references/program-authoring.md](references/program-authoring.md) before changing macros, account layouts, validation chains, PDAs, CPIs, or close/reallocation logic.

## Workflow

1. Inspect the smallest relevant surface and state the compatibility boundary: wire format, account layout, program ID, generated IDL, or CLI output. On a fresh `pina init` project, run `pina keys new` and then `pina migrations create --auto true` before building or generating anything.
2. Make the narrowest idiomatic change. Reuse Pina validation and loader APIs instead of duplicating parsing or ownership checks.
3. Add or update a regression test at the layer where the behavior is observable.
4. Run focused tests first, then the repository's documented format, lint, build, and test commands. For a standalone project without task aliases, use Cargo commands from [references/testing.md](references/testing.md).
5. Regenerate the IDL and clients when the public program surface changes. Review the diff before accepting generated output.

## Task routing

- Project creation, dependency features, entrypoint wiring, or workspace layout: read [references/project-setup.md](references/project-setup.md).
- Accounts, instructions, discriminators, PDAs, declarative `#[pina(validate(...))]` rules, manual validation, CPI, resize, or close behavior: read [references/program-authoring.md](references/program-authoring.md).
- Version envelopes, the `--auto` policy and version width, `pina migrations` create/check/status workflows, publication state, budget failures, or legacy adoption: read [references/migrations.md](references/migrations.md).
- CLI discovery, project diagnostics, program keys, IDL extraction, Codama client generation, formal spec scaffolding (`pina spec`), terminal docs, completions, or profiling (`pina profile trace --export-pcs`): read [references/cli-and-codegen.md](references/cli-and-codegen.md).
- Unit, Mollusk, SBF, Kani, proptest, bytecode-proof (`qedsvm`), generated-artifact, or release checks: read [references/testing.md](references/testing.md).

Do not load every reference for routine edits.
