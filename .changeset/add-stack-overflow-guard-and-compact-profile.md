---
pina_profile: feat
pina_cli: feat
---

# Add 4 KiB stack-overflow guard and compact build profile

- Add a CFG-safe `SBPFv3`/`SBPFv0` static stack-frame analyzer to `pina_profile`, exposing `ElfInfo::sbpf_version`, `FunctionProfile::stack_bytes`, `ProgramProfile::max_stack_bytes`, `ProgramProfile::stack_overflow_functions`, `DEFAULT_SBF_STACK_LIMIT` (4096), `DEFAULT_SBF_STACK_WARN_THRESHOLD` (3072), and `check_stack_frames`, plus stack-column and threshold warnings in `pina profile` text output (with full backward compatibility for saved JSON baselines).
- Add belt-and-suspenders 4 KiB stack-frame protection across `pina build`, `pina build --verify`, and `pina release prepare`: live LLVM `stderr` interception for silent exit-0 frame overflows plus post-build static ELF inspection (warning at >= 75%, failing hard above the limit unless `--allow-stack-overflow` or `--stack-limit <BYTES>` is passed).
- Add `SizeProfile::Compact` (`pina build --profile compact` and `[build] profile = "compact"` in `pina.toml`) pairing `opt-level = 3`, fat LTO, `codegen-units = 1`, `panic = "abort"`, and SBF-proven LLVM outlining/ICF flags (`mergefunc`, `iroutliner`, `--inline-threshold=50`, `--inlinehint-threshold=50`, `--unroll-threshold=0`, `--icf=all`), plus `--outlined-spines` (`[build] outlined-spines = true`) and deterministic container forwarding under `--verify`.
- Warn explicitly when `[profile.release]` declares `opt-level = "s"` or `"z"` (which regress SBF binary size on LLVM's SBF backend) and add `--stack-limit <BYTES>` and `--deny-stack-overflow` (exit code `2`) to `pina profile`.
