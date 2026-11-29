---
pina: fix
pina_macros: fix
---

# Optimize SBF entrypoint, PDA, and CPI codegen and refresh framework benchmarks

- Optimize `pina` and `pina_macros` SBF codegen across all program sizes without weakening default security checks:
  - Return `u64` SVM status codes directly from `#[discriminator(entrypoint)]` routers (`DispatchReturn`, `__result_to_u64`, `__error_to_u64`, and `program_error_to_u64_outlined`) with inline constant-folded error codes for `<= 4`-route programs and a single cold shared converter for larger routers.
  - Peel slot 0 in `walk_accounts`, replace variable-offset duplicate slot lookups at indices 1 and 2 with constant-offset reads so LLVM promotes small account arrays to registers without stack spills, and return `account.owned_by(owner)` directly in `owner_matches` when `verbose-logs` is off.
  - Skip the redundant pre-CPI `sol_sha256` syscall during `create_program_account` when the SVM runtime enforces off-curve PDA derivation (`!account.is_signer()` and no extra signers) while falling back to pre-CPI `is_derived_address` whenever `account.is_signer()` is true so attacker-signed keypairs are rejected with `ProgramError::InvalidSeeds` and pre-signed test fixtures remain compatible.
  - Tighten `invoke_system_cpi` to a register-only 5-argument ABI, simplify SIMD-0312 (`CreateAccountAllowPrefund`) funding checks, inline builtin `ProgramError` encoding, and specialize compact SBF PDA prefix verification.
- Expand the framework comparison benchmark suite to 4 program sizes (`hello`, `counter`, `vault`, `treasury`) across 5 frameworks (Pina, Pinocchio `0.12.0`, Quasar `5d6adbb`, Anchor v2 `2.0.0-rc.4`, Anchor v1 `1.2.2`) and refresh the published comparison tables and size documentation.
