# Summary

[Introduction](./introduction.md)

# Start here

- [Project Goals](./project-goals.md)
- [Getting Started](./getting-started.md)
- [Tutorials]()
  - [Your First Program](./tutorials/first-program.md)
  - [Compact Accounts](./tutorials/compact-accounts.md)
  - [Token CPI Recipes](./tutorials/token-cpi-recipes.md)
  - [Token Escrow Tutorial](./tutorials/token-escrow.md)
  - [Migrating from Anchor](./tutorials/migrating-from-anchor.md)
- [Examples](./examples.md)

# Framework

- [Core Concepts](./core-concepts.md)
- [Declarative Validation](./validation.md)
- [Float and Fixed-Point Fields](./floats.md)
- [Crates and Features](./crates-and-features.md)
- [Codama Workflow](./codama-workflow.md)

# Tooling

- [Pina CLI](./cli/index.md)
  - [Initialize a Program](./cli/init.md)
  - [Run Security Lints](./cli/lint.md)
  - [Report Write Locks](./cli/locks.md)
  - [Map a Program](./cli/map.md)
  - [Generate Formal Specs](./cli/spec.md)
  - [Build a Program](./cli/build.md)
  - [Manage ABI Migrations](./cli/migrations.md)
  - [Inspect ABI Schemas and Layouts](./cli/abi.md)
  - [Verify a Deployed Program](./cli/verify.md)
  - [Generate Clients](./cli/generate.md)
  - [Generate a CPI Crate](./cli/cpi.md)
  - [Import a Foreign Program](./cli/import.md)
  - [Project Configuration](./cli/configuration.md)
  - [Test a Program](./cli/test.md)
  - [Run a Development Surfnet](./cli/dev.md)
  - [Generate and Publish IDLs](./cli/idl.md)
  - [Read Terminal Docs](./cli/docs.md)
  - [Read or Install the Agent Skill](./cli/skill.md)
  - [Snapshot the CLI Surface](./cli/snapshot.md)
  - [Inspect Program Keys](./cli/keys.md)
  - [Diagnose a Project](./cli/doctor.md)
  - [Manage External Tools](./cli/tools.md)
  - [Explain a Failed Transaction](./cli/explain.md)
  - [Generate Shell Completions](./cli/completions.md)
  - [Profile an SBF Program](./cli/profile.md)
  - [Rehearse an Upgrade](./cli/rehearse.md)
  - [Deploy a Program](./cli/deploy.md)
  - [Release a Program](./cli/release.md)
  - [Automation and Agent Usage](./cli/automation.md)
- [Agent Skill](./agent-skill.md)

# ABI migrations

- [How ABI Migrations Flow](./migrations/flow.md)
- [ABI document versioning](./migrations/abi-versioning.md)

# Performance

- [Framework comparison](./framework-comparison.md)
- [Compute-unit performance](./compute-unit-performance.md)
- [Program size](./program-size.md)

# Security

- [Security Model](./security-model.md)
- [Provable Programs](./provable-programs.md)
- [Spec Cards](./specs/index.md)
  - [Framework Invariants](./specs/framework-invariants.md)
  - [Counter Program](./specs/counter-program.md)
  - [Transfer SOL Program](./specs/transfer-sol-program.md)
  - [Prop AMM Program](./specs/prop-amm-program.md)
  - [Escrow Program](./specs/escrow-program.md)
  - [Verified Build Specification (`pina-verify/v1`)](./specs/verify.md)
- [PinaPod Safety Boundary](./pinapod-safety-boundary.md)
- [Security Lints](./security-lints.md)
- [Lint Reference](./lint-reference.md)
- [Production Readiness](./production-readiness.md)

# Project

- [Architecture Decisions](./adrs/index.md)
  - [ADR 0001: Keep discriminator-first typed layouts](./adrs/0001-discriminator-first-layout.md)
  - [ADR 0002: Keep zero-copy behind explicit validation](./adrs/0002-zero-copy-account-model.md)
  - [ADR 0003: Typed account loaders must be guard-backed](./adrs/0003-guard-backed-typed-account-loaders.md)
  - [ADR 0004: Preserve the `no_std` and no-allocator boundary](./adrs/0004-no-std-and-no-allocator-boundary.md)
  - [ADR 0005: Keep token support optional and feature-gated](./adrs/0005-token-feature-boundaries.md)
  - [ADR 0006: Use layered verification in CI](./adrs/0006-verification-layers-in-ci.md)
  - [ADR 0007: Make ABI migrations first-class](./adrs/0007-first-class-versioned-abi.md)
  - [ADR 0008: Migration ergonomics, client-driven migration, and legacy adoption](./adrs/0008-migration-ux-and-legacy-adoption.md)
  - [ADR 0009: Version the ABI document on `pina_abi`'s own release line](./adrs/0009-abi-document-versioning.md)
  - [ADR 0010: Lean entrypoint strategy for deployed-size parity](./adrs/0010-lean-entrypoint-strategy.md)
  - [ADR 0011: Dispatch-first entrypoint on the instruction-data pointer](./adrs/0011-dispatch-first-entrypoint.md)
  - [ADR 0012: Judge instruction process compatibility on wire facts only](./adrs/0012-process-wire-facts.md)
- [Development Workflow](./development-workflow.md)
- [CI and Releases](./ci-and-releases.md)
