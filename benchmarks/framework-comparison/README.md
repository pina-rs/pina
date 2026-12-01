# Framework comparison

Builds the same four programs — a tiny `hello`, a small PDA `counter`, a medium 4-instruction SOL `vault`, and a large 10-instruction 3-PDA `treasury` — with Pina, hand-written Pinocchio (`0.12.0`), Quasar (`rev 5d6adbb`), Anchor v1 (`1.2.2`), and Anchor v2 (`2.0.0-rc.4`), then records what each costs on-chain: deployed size in bytes and the compute units every instruction actually consumes.

The published tables live in [docs/src/framework-comparison.md](../../docs/src/framework-comparison.md) and in the readme's generated region. Regenerate both with one command:

```sh
devenv shell -- benchmark:frameworks
```

## Layout

- `programs/<program>/<framework>/` — one standalone crate per row of the table. Each declares its own `[workspace]` so the foreign framework revisions they pin stay out of the root workspace lockfile.
- `verifier/` — a host-side Mollusk harness that loads a compiled `.so`, runs the full instruction flow, and reports the charged compute units. It also proves every state transition worked, so a fast number from a program that errors out can never be recorded as a result.

`scripts/benchmark-frameworks.ts` drives both: it builds every fixture with `cargo build-sbf --tools-version v1.58 --arch v3 --lto` under one shared release profile, fails if any program overflows SBF's 4,096-byte stack frame, runs the verifier, and rewrites the generated regions of the docs page and the readme. Both cargo invocations pass `--locked`, which pins dependency resolution to the committed lockfiles; the toolchain and build environment can still differ between machines.

## Adding a framework or a program

1. Add the crate under `programs/<program>/<framework>/`, with its own `[workspace]` and a pinned dependency revision.
2. Add an entry to `frameworksFor()` in `scripts/benchmark-frameworks.ts`: the directory, the label and version shown in the table, the artifact stem, and the instruction data each instruction expects.

Instruction data is per framework because the frameworks disagree about how to name instructions. Pina, Pinocchio, and Quasar number them from zero; Anchor hashes the handler name into an eight-byte discriminator. Two details are worth knowing before editing those entries:

- **The bump.** The Pina and Pinocchio programs read PDA bumps from instruction data, so the verifier appends them. Quasar and Anchor derive their own bumps from the declared seeds, so they must not receive them.
- **The log line.** The verifier asserts that `hello` logged `"Hello, Solana!"`, which stops a hello world that returns early from being measured as a valid result. Multi-instruction cases (`counter`, `vault`, `treasury`) are proven by the account state and lamport balances they leave behind.

## Why the numbers are comparable

Every row is built with the same toolchain, the same target, and the same release profile, and every instruction is measured in the same VM. The remaining differences are documented on the docs page — chiefly Anchor's eight-byte account discriminator, which makes its accounts larger, and the security checks Pina enforces by default that hand-written Pinocchio and Quasar omit.

Pina's `counter`, `vault`, and `treasury` fixtures call `CreateProgramAccountWithUncheckedBump::invoke_with`, the permissive path, because Quasar and both Anchor fixtures can be handed a pre-funded target. The default row uses the legacy creation sequence. The separately labelled SIMD-0312 row enables `create-account-allow-prefund`, which uses one `CreateAccountAllowPrefund` CPI and requires that runtime feature on the deployment cluster. The verifier checks one-lamport, fully funded, and overfunded targets on both `counter` and `vault` in both modes with exact funding and state assertions. Pinocchio's hand-written fixtures cannot handle a pre-funded target.

The default Pina hello retains program-ID, signer, exact account-count, and payload-length checks. A separate **Pina (unchecked hello)** row enables the fixture-only `benchmark-unchecked` feature: it uses the explicit `skip_program_id_check` router option and omits the handler's signer and payload-length checks. It still parses the discriminator and checks account counts. This reduced-check measurement has a different validation policy from the default row. The hand-written Pinocchio hello only logs and performs none of those application checks.
