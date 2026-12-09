# sbpf-linker build path evaluation

Status: experimental opt-in on **sbpf-linker 0.2.3** (Agave `cargo build-sbf` remains the default). The workspace ships the pinned `sbpf-linker` 0.2.3 in `[workspace.metadata.bin]`, the `[target.bpfel-unknown-none]` rustflags in `.cargo/config.toml`, the `examples/upstream_bpf_program` showcase, and the `sbpf-linker = true` key in `pina.toml` that `pina init --sbpf-linker` records and `pina build` honors.

## Upstream Rust + sbpf-linker 0.2.3

The upstream path combines nightly Rust + LLVM 23 for `bpfel-unknown-none` with `sbpf-linker` 0.2.3 and **static syscalls**. The two `--cfg` flags in `.cargo/config.toml` switch Pinocchio's syscall externs to murmur3-hash immediates with no relocation tables. Every upstream artifact in the matrix below passes its full Surfpool suite plus Mollusk log-content verification.

With Agave's own rustc, swapping in `sbpf-linker` alone buys nothing — codegen is identical plus ~2.2 KB of unstripped `.symtab`/`.strtab` overhead. The interesting path is upstream nightly Rust + LLVM 23 for `bpfel-unknown-none`, which also emits the eBPF v3 JMP32/ALU32 forms SIMD-0377 legalized on Solana.

### Comparison matrix

Measured with `cargo build-sbf --lto` (platform-tools v1.54, rustc 1.89, LLVM 20) versus upstream nightly-2026-09-15 (LLVM 23.1) + `sbpf-linker` 0.2.3, no LTO. Runtime compute units come from Surfpool transaction simulation (max per instruction); static numbers come from `pina profile`.

**Runtime compute units** (parity — why the default stays `cargo build-sbf`):

| Program.instruction              |          build-sbf --lto |     upstream sbpf-linker |                   Δ |
| -------------------------------- | -----------------------: | -----------------------: | ------------------: |
| hello_solana.hello               |                      145 |                      150 |               +3.4% |
| upstream_bpf.hello               |                      144 |                      153 |               +6.3% |
| upstream_bpf.ping                |                      212 |                      195 |           **−8.0%** |
| counter.initialize               |                    1,704 |                    1,714 |               +0.6% |
| counter.increment                |                      379 |                      397 |               +4.7% |
| escrow.make / take / cancel      | 34,881 / 31,507 / 13,271 | 34,564 / 31,200 / 13,023 | −0.9 / −1.0 / −1.9% |
| staking_rewards (6 instructions) |           2,131 – 37,563 |               within ±2% |                 ≈0% |

**Binary size** (the upstream path's advantage on small-to-medium programs):

| Program         | build-sbf --lto | upstream sbpf-linker |    Δ |
| --------------- | --------------: | -------------------: | ---: |
| hello_solana    |           3,720 |                2,784 | −25% |
| upstream_bpf    |           5,496 |                4,176 | −24% |
| counter         |          12,984 |                8,944 | −31% |
| escrow          |          38,912 |               36,632 |  −6% |
| staking_rewards |          50,192 |               51,592 |  +3% |
| multisig        |         158,992 |     ✗ does not build |    — |

**Static text** (`pina profile`): hello 317 → 324 instructions, upstream_bpf 518 → 487, counter 1,334 → 1,067 (−20%). Note that the static profiler's syscall heuristic recognizes upstream static-syscall encodings but not relocation-based calls, so compare runtime CU rather than static CU across the two toolchains.

**Build speed and determinism** (counter, warm cache): `build-sbf --lto` 2.3 s vs upstream 1.0 s; upstream warm rebuilds are byte-identical. The first upstream build pays a one-time `-Z build-std=core,alloc` sysroot compile.

**Fat LTO** — disabled automatically by the upstream recipe:

- Runtime CU regresses sharply (`counter.increment` +77%, `escrow.take` +37%, `hello` +63%) despite smaller binaries.
- `u128` division becomes unresolvable because fat LTO internalizes `build-std`'s `__udivti3` definition, so `--export` has no archive member to pull (`staking_rewards_program` fails to link).
- The upstream build path therefore forces `CARGO_PROFILE_RELEASE_LTO=false` even over a scaffolded manifest that declares `lto = "fat"`.

### Caveats for the opt-in

1. **The static-syscall cfg flags are load-bearing.** Without `--cfg=target_os="solana"` and `--cfg=target_feature="static-syscalls"`, Pinocchio syscalls fall back to relocation-based resolution that `sbpf-linker` mishandles on `bpfel-unknown-none`. `.cargo/config.toml`, `pina init --sbpf-linker`, and config-driven `pina build` all carry them.
2. **`u128` division needs `--export` flags.** The first build fails with `Symbol __udivti3 is missing. Export it with the --export=__udivti3 flag.`; config-driven `pina build` retries automatically with the linker's suggestion (up to 8 symbols), whereas bare `cargo` builds must pass the flags manually.
3. **Not every program builds upstream.** `multisig_program` exceeds the 4 KiB stack ceiling under LLVM 23 codegen, and with an 8 KiB budget `sbpf-linker`'s assembler rejects opcode `0xd7` (eBPF v4 64-bit byte-swap).
4. **Do not add `solana-compiler-builtins`.** `sbpf-linker` 0.2.3 embeds its own builtins; adding the crate is redundant and collides with `build-std`'s compiler-builtins.
5. **The ELFs are section-less.** Static-syscall artifacts carry no section headers; `pina profile` handles this layout directly, and `llvm-objdump` disassembles them via `PT_LOAD` segments.
6. **`Sysvar::get` is not testable under Surfpool.** `sol_get_sysvar` is mainnet-valid but not implemented by Surfpool's LiteSVM runtime — `examples/upstream_bpf_program` reads the sysvar account instead.
7. **Windows.** `sbpf-linker` ships no Windows binaries.
