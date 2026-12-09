---
name: pina
description: Create, audit, verify, and maintain no_std Solana programs built with Pina and pinocchio. Use for Pina project setup, program identity, account and instruction authoring, PDA validation, declarative validation, token/Token-2022 CPIs, Ed25519 and post-quantum verification, ABI schema migrations, security linting, write-lock analysis, formal specs, IDL and multi-language client/CLI generation, SBF CU profiling, live-traffic upgrade rehearsal, verified builds, and testing.
---

# Pina

Build Pina programs that are small, explicit, and safe at every account and wire boundary. Preserve the project's chosen layout and task commands unless the user asks for a redesign.

## Establish the local contract

Before changing code:

1. Read the nearest `AGENTS.md`, `pina.toml`, `Cargo.toml`, `.cargo/config.toml`, and project documentation.
2. Inspect the installed CLI directly with `pina --help` and `pina <command> --help`; treat the binary's `--help` output as authoritative over remembered flags.
3. Identify the program crate, its `pina` version and enabled feature flags, its entrypoint feature (`bpf-entrypoint`), and its test harness (`pina test --unit` / `pina test` / `mollusk-svm` / `pina_test`).
4. Treat generated IDLs (`target/idl/*.json` or `codama/idls/*.json`) and generated clients/CLIs as derived artifacts. Regenerate them with `pina generate` (or the repository's documented script) rather than editing generated files by hand.

When no project exists yet, read [references/project-setup.md](references/project-setup.md). For an existing program, load only the reference topic matching the task.

This entire skill ships inside the `pina` binary itself:

- `pina skill` lists all bundled skill topics.
- `pina skill read <topic>` prints any topic as raw Markdown on stdout (no ANSI formatting), so agents without a preinstalled skill package still get full guidance.
- `pina skill install --dir <directory>` installs the skill into an agent runtime's skills directory (e.g. `~/.claude/skills/pina`, `~/.codex/skills/pina`, or `./.agents/skills/pina`).
- `pina docs` / `pina docs <topic>` renders bundled framework, IDL, and validation reference material for terminal inspection.

## Non-negotiable program invariants

- Preserve `#![no_std]` compatibility for on-chain code. Keep host-only tooling, allocators, and test dependencies outside the on-chain runtime path unless the program explicitly opts into the `alloc` feature and `nostd_entrypoint_alloc!`.
- Never introduce `unsafe` code or unstable features in program crates.
- Validate account identity, signer status, writability, ownership, and data layout before casts, mutation, lamport transfers, resize operations, or CPI.
- Use explicit discriminator values (`u8`–`u64`) and type-specific PDA seed namespaces. Prefer canonical bump derivation (`CreateProgramAccount`, `load_checked_pda*`, `with_checked_pda`) whenever an untrusted caller selects the account.
- Construct account-management operations and generated CPIs as documented instruction structs, then call `.invoke()` or `.invoke_signed(signers)`.
- Keep instruction dispatch deterministic and extractor-friendly: prefer `#[discriminator(entrypoint)]` + `dispatch_entrypoint!(Instruction)`, or parse once with `parse_instruction` and match explicitly to `Accounts::try_from((program_id, accounts))?.process(data)`.
- Maintain discriminator-first layouts expected by Pina and PinaPod. Use bounded `String<N>`, `Vec<T, N>`, `Option<T>`, and fixed arrays `[T; N]` — never heap-backed standard-library collections in wire schemas. Use `#[account(compact)]` and `#[instruction(..., compact)]` only within Pina's documented compact grammar.
- Pod integer types (`PodU16`–`PodU128`, `PodI16`–`PodI128`) do not implement `+`, `-`, `*`, or `/`. Decode with `.get()`, encode with `.set()`, and pick explicit overflow behavior with `checked_*`, `wrapping_*`, or `saturating_*`.
- Preserve error codes (`< 0xFFFF_0000`; Pina reserves `0xFFFF_0000..=0xFFFF_FFFF`) and wire formats unless the user explicitly approves a breaking change. Published ABI migration history is immutable: never edit a released schema, transition file, or recorded hash; fix defects with a new version.
- After changing a migration-aware account, instruction payload, or event, run `pina migrations create`, resolve every `TODO(pina-manual-migration)` stub, regenerate clients, and finish with `pina migrations check`. Never hand-edit `migrations/manifest.json`, `migrations/publications.json`, `tests/abi_layout.rs`, or generated transitions.
- Never delete `migrations/` or clear receipt pins to silence a failure. Treat `vN_to_vM.rs.stale` files (port hand-written logic to new offsets by hand), empty receipt pin lists (restore `migrations/publications.json` from VCS), and `ProgramIdentityChanged` on published history (restore `declare_id!`) as stop signs.
- Never trust generated client decoders for account ownership or application-rule enforcement: check account owners before trusting decoded state, attribute events strictly through `parse<Program>EventsFromLogs` over complete transaction logs, and validate application invariants at the consumer boundary.
- Keep programs and deployments post-quantum ready: default clients and `pina_test` to SIMD-0385 Transaction v1, never assume `is_signer` accounts are on-curve Ed25519 keys, pair every `Instructions`-sysvar authorization check with `pina::introspection::assert_top_level_instruction()`, never close stateful Winternitz/XMSS accounts, and govern mainnet upgrades via an off-curve PDA multisig (`pina deploy --buffer-only`) or make deployments immutable (`pina deploy --immutable`).

## Workflow

1. Inspect the smallest relevant surface (`pina doctor --json`, `Cargo.toml`, `pina.toml`) and state the compatibility boundary: wire format, account layout, program ID, generated IDL, or CLI output. On a fresh `pina init` project, run `pina keys new` and `pina migrations create --auto true` before building or generating clients.
2. Make the narrowest idiomatic change. Reuse Pina's validation chains, declarative `#[pina(validate(...))]` rules, typed loaders (`load_pda*`, `as_account*`, `as_token_*`), and CPI builders instead of duplicating checks.
3. Add or update regression tests (including rejected/adversarial paths verifying zero state/lamport mutation on error) at the smallest effective verification tier.
4. Run `pina lint`, `pina build`, `pina test --unit`, and `pina test` (plus `pina migrations check` for migration-aware programs and `pina locks --deny-hotspots` when modifying account structures).
5. Regenerate the IDL and clients with `pina generate` whenever the public program surface changes, and review the full generated diff before finishing.

## Task routing

- **Project creation, `pina.toml`, feature flags, entrypoint selection, workspace layout**: read [references/project-setup.md](references/project-setup.md).
- **Accounts, instructions, discriminators, PDAs, Pod types, floats/fixed-point, compact layouts, declarative/manual validation, events, Token/Token-2022/Memo CPI, introspection, Ed25519, SHA-512, post-quantum (`pina::quantum`), resize, and close**: read [references/program-authoring.md](references/program-authoring.md).
- **ABI version envelopes, `--auto` policy, `--version-type`, `pina migrations` workflows, generated vs manual transitions, cost previews, budget limits, and publication state**: read [references/migrations.md](references/migrations.md).
- **CLI discovery, agent `--json` automation contracts, `pina lint`, `pina locks`/`map`, `pina spec`, `pina explain`, `pina keys`, `pina doctor`, `pina tools`, `pina idl` & `pina generate` (all 8 client/CLI targets), `pina cpi`/`import`, CU recording & profiling (`pina profile compare`/`trace`/`--export-pcs`), `pina rehearse`, `pina verify`, and safe `pina deploy`**: read [references/cli-and-codegen.md](references/cli-and-codegen.md).
- **Unit tests, `proptest`, `pina_fuzz`, Mollusk, `pina_test`/Surfpool, Kani, Miri, bytecode proofs (`qedsvm`/CVLR), generated-artifact parity, and release checks**: read [references/testing.md](references/testing.md).

Load only the reference file(s) needed for the current task.
