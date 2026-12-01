# Counter Program Spec Card

Spec card for [`examples/counter_program`](https://github.com/pina-rs/pina/tree/main/examples/counter_program).

- **Program ID:** `GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS`
- **Entrypoint:** `dispatch_entrypoint!(CounterInstruction)` (`#[discriminator(entrypoint)]`)
- **Account layout (`CounterState`, 11 bytes fixed):**

| Offset | Size | Field           | Encoding / constraint                         |
| -----: | ---: | --------------- | --------------------------------------------- |
|      0 |    1 | `discriminator` | `u8` (`CounterAccountType::CounterState = 1`) |
|      1 |    1 | `version`       | `u8` (migration envelope version `0`)         |
|      2 |    1 | `bump`          | `u8` (stored PDA bump seed)                   |
|      3 |    8 | `count`         | Little-endian `u64`                           |

- **PDA seeds:** `[b"counter", authority.as_ref()]`, stored bump at byte offset `2`.

---

## `SPEC-COUNTER-01` — `Initialize` (`discriminator = 0`)

- **Accounts:** 0. `authority` (`&AccountView`, required signer, payer)
  1. `counter` (`&mut AccountView`, writable, must be empty)
  2. `system_program` (`&AccountView`, must equal `system::ID`)
- **Instruction data:** `[0u8, bump: u8]` (exact 2 bytes).
- **Preconditions:**
  - `program_id == &ID`.
  - Exact account count (`3`); no trailing accounts and no aliased mutable slots.
  - `authority.is_signer()`, `counter.is_data_empty()`, `system_program.address() == &system::ID`.
  - `(b"counter", authority, bump)` derives `counter.address()` off the Ed25519 curve (enforced by `invoke_signed` during PDA creation).
- **Postconditions on `Ok(())`:**
  - `counter` is owned by `ID`, allocated to `CounterState::SIZE` (`11` bytes), initialized with `discriminator = 1`, `version = 0`, `bump = args.bump`, and `count = 0`.
  - Pre-funded target lamports are tolerated without allowing re-initialization of non-empty data.
- **Failure behavior:** Any violated precondition returns an error and Solana rolls back account creation and lamport funding.

---

## `SPEC-COUNTER-02` — `Increment` (`discriminator = 1`)

- **Accounts:** 0. `authority` (`&AccountView`, required signer)
  1. `counter` (`&mut AccountView`, writable, owned by `ID`)
- **Instruction data:** `[1u8]` (exact 1 byte).
- **Preconditions:**
  - `program_id == &ID`.
  - Exact account count (`2`).
  - `authority.is_signer()`.
  - `counter` is owned by `ID`, has exact length `11`, `discriminator == 1`, `version == 0`, and `is_derived_address(counter.address(), &[b"counter", authority], counter.bump, &ID)` holds.
  - `counter.count < u64::MAX`.
- **Postconditions on `Ok(())`:**
  - `counter.count_after == counter.count_before + 1` (checked addition; no wraparound).
  - `counter.discriminator`, `counter.version`, and `counter.bump` are unchanged.
  - Lamports of both accounts are unchanged.
- **Failure behavior:**
  - Missing signature -> `MissingRequiredSignature`.
  - Wrong owner -> `InvalidAccountOwner`.
  - Wrong length / discriminator / seeds -> `InvalidAccountSize` / `InvalidDiscriminator` / `InvalidSeeds`.
  - `count == u64::MAX` -> `ArithmeticOverflow`, with `counter` bytes unchanged.

---

## Verification Matrix & TCB

| Target                                    | Layer                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| ----------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Account count, program ID, dispatch       | `dispatch_entrypoint!` + Miri (`dispatch_entrypoint`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| Guard & checked-add invariants            | `pina` Kani proofs + `counter_program` tests                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| On-curve bump rejection & pre-funded init | `examples/counter_program/tests/surfpool`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| Security lints                            | `pina lint` (`security:pina-lint`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| Compiled sBPF v3 `Increment` success path | Logical `.pcs` trace exported via `pina profile trace --export-pcs` (with `lddw` slot-to-logical PC remapping); `qedsvm` v0.11.0 decodes all 758 sBPF v3 instructions and walks `Increment` up to `sol_sha256` (`n_vals = 3` in `load_pda_mut`), where `qedsvm` v0.11.0 currently models only single-slice (`n_vals = 1`) SHA-256 calls. End-to-end Lean 4 bytecode proofs are verified on [`transfer_sol_program`](./transfer-sol-program.md) and [`prop_amm_program`](./prop-amm-program.md) while multi-slice `sol_sha256` support matures upstream. |

- **TCB / non-goals:** `Initialize` uses `CreateProgramAccountWithUncheckedBump` intentionally because the PDA is bound to the signing `authority` (a noncanonical bump only creates a second counter under the signer's own namespace). Do not copy that choice to shared or third-party-chosen PDAs without canonical bump enforcement (`CreateProgramAccount` / `load_checked_pda`).
