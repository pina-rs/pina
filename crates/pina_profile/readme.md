# `pina_profile`

<p align="center">
	<img
		src="https://raw.githubusercontent.com/pina-rs/pina/main/.github/assets/logo.png"
		alt="Pina: a pineapple made from interlocking ribbons"
		width="140"
	>
</p>

<!-- {=cratePinaProfileOverview} -->

`pina_profile` provides static and trace-driven compute-unit profiling for compiled Solana SBF `.so` binaries: per-function static CU estimation from decoded SBF opcodes and syscalls, saved-baseline regression comparison (`pina profile compare`), DWARF line-table attribution from Mollusk register traces (`pina profile trace`), folded flamegraph stacks, and logical-PC exports for external sBPF bytecode verifiers.

<!-- {/cratePinaProfileOverview} -->

<!-- {=crateReadmeBadgeRow:"pina_profile"} -->

<p align="center">
	<a href="https://crates.io/crates/pina_profile"><img alt="Crates.io" src="https://img.shields.io/badge/crates.io-pina__profile-orange?logo=rust&style=flat-square"></a>
	<a href="https://docs.rs/pina_profile/"><img alt="Docs.rs" src="https://img.shields.io/badge/docs.rs-pina__profile-1f425f?logo=docs.rs&style=flat-square"></a>
	<a href="https://github.com/pina-rs/pina/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/pina-rs/pina/ci.yml?label=CI&logo=githubactions&style=flat-square"></a>
	<a href="https://codecov.io/gh/pina-rs/pina"><img alt="Coverage" src="https://img.shields.io/codecov/c/github/pina-rs/pina?label=coverage&logo=codecov&style=flat-square"></a>
	<a href="https://opensource.org/license/apache-2.0"><img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-blue?logo=apache&style=flat-square"></a>
</p>

<!-- {/crateReadmeBadgeRow} -->

## Usage

```sh
# Static SBF bytecode analysis
pina profile target/deploy/my_program.so
pina profile target/deploy/my_program.so --json
pina profile target/deploy/my_program.so --output report.json

# Saved-baseline regression comparison
pina profile compare target/deploy/my_program.so --baseline ./cu-baseline.json

# DWARF line-table + Mollusk register-trace profiling
pina profile trace
pina profile trace --filter increment --instruction increment
pina profile trace --folded > stacks.folded
pina profile trace --export-pcs ./target/pina/trace/pcs
```

## Static profiling and baseline comparison

Solana's SBF instruction set has deterministic per-opcode CU costs. The static profiler:

1. Parses the ELF binary to extract `.text` sections.
2. Decodes each 8-byte SBF instruction's opcode.
3. Estimates CU cost using an opcode-aware cost model (1 CU per regular ALU/memory/branch instruction, 100 CU per syscall).
4. Outputs per-function breakdowns in text or JSON, or compares against a saved `Baseline` document via `pina profile compare` with configurable regression thresholds.

Function names are demangled without the legacy `::h<hash>` suffix so symbols stay stable across rebuilds. For stripped deploy artifacts (`target/deploy/<lib>.so`), `pina_profile` recovers full symbols from the unstripped intermediate under `<target>/sbpfv3-solana-solana/release/` (or `sbpf-solana-solana` / `sbf-solana-solana`) whenever `.text` is byte-identical.

## Trace-driven profiles and verifier exports

`pina profile trace` executes the dynamic half of this crate. Mollusk's `register-tracing` feature records one register snapshot per executed SBF instruction (1 CU each):

- `trace` reads the `.regs` / `.insns` files Mollusk writes to `SBF_TRACE_DIR`.
- `dwarf` maps program counters to demangled functions, inlined frames, and source lines via DWARF line tables.
- `trace_report` reconstructs call stacks from `call`/`callx`/`exit`, resolves murmur3 syscall keys (`syscalls`), reads instruction discriminators via SIMD-0321 `r2`, and aggregates executed instructions by line, function, and stack.
- `trace_output` renders text, versioned JSON, folded flamegraph stacks (`--folded`), self-contained interactive HTML icicle reports, and logical-PC exports (`--export-pcs`) for external sBPF bytecode verifiers.

Runtime syscall charges are reported as invocation counts at their call sites rather than added to the executed instruction total.

## Static profile limitations

- **Static analysis only** — does not model runtime branching or loop counts (use `pina profile trace` for dynamic execution).
- **Flat syscall estimate** — estimates 100 CU per static syscall regardless of actual runtime cost.
- **Best-effort symbol recovery** — a stripped binary without its unstripped intermediate reports only exported `.dynsym` entries.
