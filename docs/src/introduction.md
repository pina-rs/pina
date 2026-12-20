# Introduction

<p align="center">
	<img
		src="./assets/logo.svg"
		alt="Pina: a pineapple made from interlocking ribbons"
		width="140"
		height="140"
	>
</p>

Pina is a Solana program framework built on [`pinocchio`](https://github.com/anza-xyz/pinocchio). Programs written with it deploy with the smallest binaries of any Solana framework, spend compute like hand-written code, and evolve through managed ABI migrations. Every on-chain crate is `no_std` and allocation-free.

This book is the documentation home for the project. It explains the ideas behind the framework, walks through building and shipping a program, and records the trade-offs the codebase is built on. API reference lives on [docs.rs](https://docs.rs/pina/).

> Pina is unaudited and still hardening. Read the [security model](./security-model.md) and the [production-readiness gate](./production-readiness.md) before you deploy a program that holds value.

## Where to start

- **New to Pina?** Follow [Getting Started](./getting-started.md), then build [your first program](./tutorials/first-program.md) end to end.
- **Coming from Anchor?** [Migrating from Anchor](./tutorials/migrating-from-anchor.md) maps each Anchor concept to its Pina equivalent.
- **Evaluating frameworks?** The [framework comparison](./framework-comparison.md) measures size and compute units for the same programs written in five frameworks.
- **Shipping an upgrade?** [How ABI migrations flow](./migrations/flow.md) covers version envelopes, transitions, and the publication ledger.

## What this book covers

- **Start here:** the [project goals](./project-goals.md), toolchain setup, tutorials, and the annotated [examples](./examples.md).
- **Framework:** [core concepts](./core-concepts.md) (`#[account]`, `#[instruction]`, `#[derive(Accounts)]`, capability handles, discriminators, typestate Token-2022 policies, and validation chains), [declarative validation](./validation.md), [float and fixed-point fields](./floats.md), [crate features](./crates-and-features.md), and the [Codama workflow](./codama-workflow.md) for generated clients.
- **Tooling:** the complete [CLI reference](./cli/index.md), including automation-safe output contracts, and the packaged [agent skill](./agent-skill.md).
- **ABI migrations:** how on-chain account, instruction, and event schemas evolve safely through version envelopes, transition chains, and the `pina_abi` document contract.
- **Performance:** [compute-unit](./compute-unit-performance.md) and [program-size](./program-size.md) guidance, backed by the benchmarks in CI.
- **Security:** Pina's 4-tier [security model](./security-model.md) (compile-time capability types and typestates, scaffolded Clippy and `overflow-checks = true`, 7 compiler [security lints](./security-lints.md), and [formal verification](./provable-programs.md)) plus the [PinaPod safety boundary](./pinapod-safety-boundary.md).
- **Project:** [architecture decision records](./adrs/index.md), the [development workflow](./development-workflow.md), and [CI and releases](./ci-and-releases.md).
