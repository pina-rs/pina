# Prop AMM Program Spec Card

Spec card for [`examples/prop_amm_program`](https://github.com/pina-rs/pina/tree/main/examples/prop_amm_program).

- **Program ID:** `55555555555555555555555555555555555555555555`
- **Entrypoint:** `nostd_entrypoint!(process_instruction)` with `parse_instruction::<PropAmmInstruction>`
- **Custom errors:**
  - `PropAmmError::UnauthorizedUpdateAuthority = 0` (`ProgramError::Custom(0)`)
  - `PropAmmError::UnauthorizedOracleAuthority = 1` (`ProgramError::Custom(1)`)
- **Account layout (`OracleState`, 42 bytes fixed):**

| Offset | Size | Field           | Encoding / constraint                        |
| -----: | ---: | --------------- | -------------------------------------------- |
|      0 |    1 | `discriminator` | `u8` (`PropAmmAccountType::OracleState = 1`) |
|      1 |    1 | `version`       | `u8` (migration envelope version `0`)        |
|      2 |   32 | `authority`     | `Address` (32-byte Pubkey)                   |
|     34 |    8 | `price`         | Little-endian `u64` (`PodU64`)               |

---

## `SPEC-PROPAMM-01` — `Initialize` (`discriminator = 0`)

- **Accounts:** 0. `payer` (`&AccountView`, writable signer)
  1. `oracle` (`&mut AccountView`, writable signer, must be empty)
  2. `system_program` (`&AccountView`, must equal `system::ID`)
- **Instruction data:** `[0u8]` (exact 1 byte).
- **Preconditions:**
  - `program_id == &ID`.
  - `payer.is_signer() && payer.is_writable()`.
  - `oracle.is_signer() && oracle.is_data_empty()`.
  - `system_program.address() == &system::ID`.
- **Postconditions on `Ok(())`:**
  - `oracle` is owned by `ID`, allocated to `OracleState::SIZE` (`42` bytes), and initialized with `discriminator = 1`, `version = 0`, `authority = *payer.address()`, and `price = 0`.
- **Failure behavior:** Any violated check returns an error and rolls back account creation.

---

## `SPEC-PROPAMM-02` — `Update` (`discriminator = 1`)

- **Accounts:** 0. `oracle` (`&mut AccountView`, writable, owned by `ID`)
  1. `authority` (`&AccountView`, required signer)
- **Instruction data:** `[1u8, new_price: u64 (LE)]` (exact 9 bytes).
- **Preconditions:**
  - `program_id == &ID`.
  - Exact account count (`2`).
  - `authority.is_signer()`.
  - `oracle` is writable, owned by `ID`, has exact length `42`, `discriminator == 1`, and `version == 0`.
  - `*authority.address() == oracle.authority`.
- **Postconditions on `Ok(())`:**
  - `oracle.price_after == args.new_price`.
  - `oracle.discriminator`, `oracle.version`, and `oracle.authority` are unchanged.
  - Lamports of both accounts are unchanged.
- **Failure behavior:**
  - Missing signature -> `MissingRequiredSignature`.
  - Wrong owner / length / discriminator -> `InvalidAccountOwner` / `InvalidAccountSize` / `InvalidDiscriminator`.
  - Signer key mismatch -> `PropAmmError::UnauthorizedUpdateAuthority` (`Custom(0)`), leaving `oracle.price` unchanged.

---

## `SPEC-PROPAMM-03` — `RotateAuthority` (`discriminator = 2`)

- **Accounts:** 0. `oracle` (`&mut AccountView`, writable, owned by `ID`)
  1. `authority` (`&AccountView`, required signer)
- **Instruction data:** `[2u8, new_authority: Address (32 bytes)]` (exact 33 bytes).
- **Preconditions:**
  - Same account and ownership checks as `SPEC-PROPAMM-02`, plus `*authority.address() == oracle.authority`.
- **Postconditions on `Ok(())`:**
  - `oracle.authority_after == args.new_authority`.
  - `oracle.price`, `oracle.discriminator`, and `oracle.version` are unchanged.
- **Failure behavior:**
  - Signer key mismatch -> `PropAmmError::UnauthorizedOracleAuthority` (`Custom(1)`), leaving `oracle` unchanged.

---

## Verification Matrix & TCB

| Target                                             | Layer                                                                                                                                                                                                                                                                                                                                           |
| -------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Account parsing, authorization & negative paths    | `examples/prop_amm_program/tests/e2e.rs` (Mollusk) & `tests/surfpool`                                                                                                                                                                                                                                                                           |
| Security lints                                     | `pina lint` (`security:pina-lint`)                                                                                                                                                                                                                                                                                                              |
| Compiled sBPF v3 `Update` happy path (`93` CU)     | External `qedsvm` v0.11.0 (`qedrecover` -> `qedmeta.toml` + `qedlift` + Lean 4): `PropAmmProgramUpdate_lifted_spec` (`CU 92 <= 120`, 0 `sorry`, standard axioms `[propext, Classical.choice, Quot.sound]`, proves `oracle.price` at account-data offset `34` / header+data offset `122` equals `new_price` while preserving `oracle.authority`) |
| Compiled sBPF v3 `RotateAuthority` path (`100` CU) | External `qedsvm` v0.11.0 (`qedlift` + Lean 4 via `pina profile trace --export-pcs`): `PinaPropAmmRotateHappy_lifted_spec` (0 `sorry`, standard axioms `[propext, Classical.choice, Quot.sound]`)                                                                                                                                               |

- **Reproducing the bytecode proofs:** Run `QEDSVM_DIR=/path/to/qedsvm node scripts/verify-bytecode-proofs.ts --target prop_amm` (and `--target prop_amm_rotate`).
- **TCB / non-goals:** The `qedsvm` proofs are path-scoped to the traced sBPF v3 execution paths of `Update` and `RotateAuthority` (no syscalls or CPIs on either path). They trust the Lean 4 kernel, `qedsvm`'s sBPF semantics and `native_decide` decode pins, and Solana's runtime input serialization and signer/writable authentication. `Initialize` invokes a System Program CPI and is covered by Mollusk/Surfpool integration tests rather than a bytecode proof.
