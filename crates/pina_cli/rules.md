# Rules for Reliable IDL Generation

These rules describe the source shapes Pina's IDL extractor recognizes most reliably. If you stay inside them, `pina idl` and `pina generate` should produce stable, complete output.

## 1. Parser entrypoint and module graph

- Keep `declare_id!` in the crate once and only once.
- Pina starts parsing from `src/lib.rs` and recursively follows `mod` declarations.
- The parser does **not** require a single-file layout, but it only sees files that are reachable from this module graph.
- Any module names are fine (for example `accounts`, `instructions`, `state`, or custom names) as long as they are connected from `lib.rs`.
- Avoid placing IDL-relevant definitions behind `mod` paths the parser never visits.

## 2. Make instruction and account discriminators explicit

- Use `#[discriminator(entrypoint)]` on the instruction enum (and `#[discriminator]` on account and event enums).
- Give every variant an explicit integer value.
- Keep the variant names stable.
- Use `#[instruction(discriminator = Enum::Variant)]` on each instruction payload struct and `#[account(discriminator = ...)]` on account structs, preferring native scalar types (`u64`, `bool`, `Address`, `String<N>`, `Vec<T, N>`) in schema definitions.

This keeps the on-chain layout predictable and gives the extractor a clear path from source to IDL.

## 3. Keep dispatch canonical

- Prefer `#[discriminator(entrypoint)]` paired with `dispatch_entrypoint!(InstructionEnum)`, routing each variant `V` to `VAccounts` (or `#[dispatch(accounts = OtherAccounts)]`).
- When writing a custom `process_instruction`, prefer a single `match` over `parse_instruction(program_id, &ID, data)?` calling `SomeAccounts::try_from((program_id, accounts))?.process(data)`.
- Grouped `|` arms that share the same accounts type are supported.
- Accountless arms are supported when an instruction only parses payload bytes or returns `Ok(())`.
- Avoid hiding routing behind trait objects, closures, or helper layers so the IDL remains complete and inspectable.

<!-- {=pinaIdlDispatchSupport} -->

The extractor currently supports these dispatch shapes:

- Generated dispatch: an `#[discriminator(entrypoint)]` enum, whose variants route to `VariantAccounts` unless `#[dispatch(accounts = OtherAccounts)]` overrides them
- Canonical routed arms: `Variant => Accounts::try_from((program_id, accounts))?.process(data)`
- Grouped routed arms: `VariantA | VariantB => SharedAccounts::try_from((program_id, accounts))?.process(data)`
- Versioned routed arms: `Variant => Instruction::process_versioned(Accounts::try_from((program_id, accounts))?, data)`, the form a hand-written dispatcher uses for an instruction that keeps its migration envelope
- Accountless arms: `Variant => { let _ = Payload::try_from_bytes(data)?; Ok(()) }`
- Accountless entrypoint fallback: if a single `process_instruction` exists but has no recognizable dispatch map, Pina emits zero-account instruction nodes from the declared payload structs.

Keep in mind:

- Account metadata is inferred from the `Accounts::try_from((program_id, accounts))` conversion an arm performs. The conversion is read wherever the arm performs it, including when it is bound to a local first. An arm that converts into two different structs has no single account layout and is emitted without accounts.
- Signer and writable metadata is inferred automatically from Pina's capability handles (`SignerAccount`, `WritableAccount`, `WritableSignerAccount`, `WritableAccounts`, and their `Option<...>` forms), mutable `&'a mut AccountView` fields, and declarative `#[pina(validate(...))]` rules (`signer`, `writable`, plus known `address`, `program`, and `sysvar` constants) on `#[derive(Accounts)]` fields.
- The `process` body is read too: direct `assert_signer()`, `assert_writable()`, and `assert_address()` chains, the PDA validators and loaders `#[pda]` generates (`assert_seeds`, `assert_stored_bump`, `load_pda`, `load_checked_pda`, `with_stored_bump_pda`, `with_checked_pda`, and their mutable forms), PDA creation builders, and typed loads such as `as_account::<T>()` and `with_compact_account::<T, _>()`.
- A module-level helper function the `process` body passes an account field to is analysed as part of that body, up to four calls deep. Methods, associated functions, and helpers whose name is declared more than once are not followed.
- A field loaded as a `#[pda]` account type belongs to that PDA. Generated clients derive its default address only when the processor pins the address: it validates the account against its seeds, or every seed of the PDA is a constant. A field inferred as a PDA must resolve to a declared `#[pda]`; generation fails instead of emitting an incomplete link.
- If you hide routing or validation behind method calls or closures, instruction nodes may still exist, but account metadata becomes less complete.
- Multiple files containing `process_instruction` or an `#[discriminator(entrypoint)]` enum, malformed or unresolved `#[pda]` attributes, missing package names, and missing unconditional modules are rejected as ambiguous or incomplete inputs.

<!-- {/pinaIdlDispatchSupport} -->

## 4. Declare privileges with capability handles, validation attributes, or direct `assert_*()` chains

The extractor infers signer, writable, remaining, and default-account metadata from three idiomatic forms:

1. **Capability handles in `#[derive(Accounts)]` (preferred):**
   - `ReadonlyAccount<'a>` / `Option<ReadonlyAccount<'a>>` → read-only
   - `WritableAccount<'a>` / `Option<WritableAccount<'a>>` → `writable`
   - `SignerAccount<'a>` / `Option<SignerAccount<'a>>` → `signer`
   - `WritableSignerAccount<'a>` / `Option<WritableSignerAccount<'a>>` → `writable` + `signer`
   - `ReadonlyAccounts<'a>` / `WritableAccounts<'a>` on `#[pina(remaining)]` → trailing accounts
2. **Declarative `#[pina(validate(...))]` rules** (`program = ...`, `sysvar = ...`, `address = ...`, plus `signer`/`writable` when using raw `&'a AccountView` fields; do not repeat `signer` on signer handles or `writable` on writable handles).
3. **Direct `self.field.assert_*()` chains** in `ProcessAccountInfos::process` (and module-level helper functions up to four calls deep):

```rust
self.authority.assert_signer()?;
self.sample.assert_writable()?;
self.system_program.assert_program(&system::ID)?;
self.escrow.assert_seeds_with_bump(seeds, &ID)?;
```

Recognized assertions include `assert_signer`, `assert_writable`, `assert_seeds`, `assert_seeds_with_bump`, `assert_canonical_bump`, `assert_address`, `assert_program`, and `assert_sysvar`.

### Best practice

- Prefer capability handles for signer/writable privileges and `#[pina(validate(program = ..., sysvar = ...))]` for fixed program/sysvar accounts.
- Keep imperative assertions directly on the account field (or inside simple module-level helpers) rather than opaque trait objects or closures.

## 5. Declare PDAs with `#[pda]`

Declare PDA seed formulas directly on the `#[account]` struct with `#[pda(seeds = [...], bump = ...)]`:

```rust
const VAULT_SEED: &[u8] = b"vault";

#[account(discriminator = ProgramAccount::Vault)]
#[pda(seeds = [VAULT_SEED, authority: Address], bump = bump)]
pub struct Vault {
	pub authority: Address,
	pub balance: u64,
	pub bump: u8,
}
```

- `#[pda]` generates `seeds(...)`, `find_pda` / `try_find_pda`, `assert_seeds`, `assert_stored_bump`, fixed loaders (`load_pda`, `load_pda_mut`, `load_checked_pda`, `load_checked_pda_mut`), and compact loaders (`with_stored_bump_pda`, `with_checked_pda`).
- The IDL extractor links any account field validated or loaded via those helpers (or created through `CreateProgramAccount*` / `CreateCompactProgramAccount*`) directly to the declared `#[pda]` node.
- Byte-string seed constants and `macro_rules!` names containing `seeds` (e.g. `escrow_seeds!`) also remain supported when manual seed assembly is needed.

## 6. Use known program and sysvar ID paths for default-account inference

The extractor recognizes canonical default public keys in `#[pina(validate(program = ..., sysvar = ..., address = ...))]` and `assert_program` / `assert_sysvar` / `assert_address` calls for all 4 standard program IDs and all 12 Solana sysvar IDs:

- **Programs**: `system::ID`, `token::ID`, `token_2022::ID`, `associated_token_account::ID`
- **Sysvars**: `instructions::ID`, `clock::ID`, `epoch_rewards::ID`, `epoch_schedule::ID`, `fees::ID`, `last_restart_slot::ID`, `recent_blockhashes::ID`, `rent::ID`, `rewards::ID`, `slot_hashes::ID`, `slot_history::ID`, `stake_history::ID`

If you use a different address source, the IDL will not infer a default value unless the path resolves to one of these recognized constants.

## 7. Keep the source readable enough for humans and the parser

The parser is heuristic-based, not a full compiler. It is strongest when your source reads like the following:

- capability handles (`SignerAccount`, `WritableAccount`, `WritableSignerAccount`, `ReadonlyAccount`) and declarative `#[pina(validate(...))]` rules
- explicit discriminators and `#[discriminator(entrypoint)]` + `dispatch_entrypoint!`
- `#[pda(seeds = [...], bump = ...)]` declarations with byte-string seed constants
- native scalar types (`u64`, `bool`, `Address`, `String<N>`, `Vec<T, N>`) in schemas
- ordinary Rust modules connected from `src/lib.rs`

It is weaker when you rely on:

- deep helper indirection
- runtime seed construction
- dynamic dispatch
- inferred discriminators
- clever but opaque validation paths

## 8. Treat the IDL contract as a tested API

Whenever you add or change a pattern that should be extracted:

- add or update a fixture under `crates/pina_cli/tests/fixtures/`
- add or update a snapshot under `crates/pina_cli/tests/snapshots/`
- run `test:idl`
- verify that regeneration is still deterministic

If the IDL should _not_ infer something, add a negative test so the behavior is explicit.

<!-- {=pinaIdlVerificationContract} -->

`test:idl` treats the generated IDL as an API contract. It checks that:

- every example regenerates deterministically into `codama/idls` and the `codama/clients` tree with `pina generate`
- generated JSON passes Codama's JS validator
- generated JS clients typecheck
- generated Rust, CPI, and Rust CLI clients compile, and the Rust CLI crates pass their tests
- generated Dart clients resolve with the lockfile, format cleanly, pass static analysis, and pass codec contract tests
- for every example, generated instruction/account/error counts match the source declarations:
  - `#[instruction]`
  - `#[account]`
  - `#[error]`

That last count-parity check is important because it catches silent extraction regressions where a program still produces valid JSON, but one or more instruction surfaces disappear.

<!-- {/pinaIdlVerificationContract} -->

## 9. Recommended checklist for new programs

Before merging a new example or major parser change, check:

- `declare_id!` appears once.
- Instruction and account discriminators are explicit (`#[discriminator(entrypoint)]` + `dispatch_entrypoint!` preferred).
- Accounts use capability handles (`SignerAccount`, `WritableAccount`, `WritableSignerAccount`, `ReadonlyAccount`, `ReadonlyAccounts`, `WritableAccounts`), declarative `#[pina(validate(...))]` rules, or direct `self.field.assert_*()` chains.
- PDAs are declared with `#[pda(seeds = [...], bump = ...)]` using byte-string seed constants.
- Schemas use native scalar types (`u64`, `bool`, `Address`, `String<N>`, `Vec<T, N>`).
- Multi-file structure resolves cleanly from `src/lib.rs`.
- `test:idl` passes with no diff.

## Canonical source-shape examples

The following snippets show the source shapes the extractor handles most reliably.

<!-- {=pinaIdlCanonicalExamples} -->

### Multi-file layout

```rust
// src/lib.rs
use pina::*;

mod accounts;
mod instructions;
mod pda;
mod state;

declare_id!("Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS");
```

### Canonical dispatch

```rust
#[discriminator(entrypoint)]
pub enum MyInstruction {
	Initialize = 0,
	Update = 1,
}

#[cfg(feature = "bpf-entrypoint")]
pub mod entrypoint {
	use super::*;

	dispatch_entrypoint!(MyInstruction);
}
```

When writing a manual entrypoint with `nostd_entrypoint!(process_instruction)`, prefer one routed arm per variant:

```rust
let ix: MyInstruction = parse_instruction(program_id, &ID, data)?;

match ix {
	MyInstruction::Initialize => {
		InitializeAccounts::try_from((program_id, accounts))?.process(data)
	}
	MyInstruction::Update => {
		UpdateAccounts::try_from((program_id, accounts))?.process(data)
	}
}
```

### Grouped dispatch with shared accounts

```rust
match ix {
	MyInstruction::Initialize => InitializeAccounts::try_from((program_id, accounts))?.process(data),
	MyInstruction::Toggle | MyInstruction::Update => {
		UpdateAccounts::try_from((program_id, accounts))?.process(data)
	}
}
```

### Accountless dispatch

```rust
match ix {
	MyInstruction::Ping => {
		let _ = PingInstruction::try_from_bytes(data)?;
		Ok(())
	}
	MyInstruction::Initialize => InitializeAccounts::try_from((program_id, accounts))?.process(data),
}
```

### Capability handles and validation chains

```rust
#[derive(Accounts)]
pub struct InitializeAccounts<'a> {
	pub authority: SignerAccount<'a>,
	pub state: WritableAccount<'a>,
	pub system_program: ReadonlyAccount<'a>,
	pub token_program: ReadonlyAccount<'a>,
	pub ata_program: ReadonlyAccount<'a>,
}

impl<'a> ProcessAccountInfos<'a> for InitializeAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let args = InitializeInstruction::try_from_bytes(data)?;
		let seeds = my_seeds!(self.authority.address().as_ref(), args.bump);

		self.system_program.assert_address(&system::ID)?;
		self.token_program.assert_address(&token::ID)?;
		self.ata_program
			.assert_address(&associated_token_account::ID)?;
		self.state
			.assert_empty()?
			.assert_seeds_with_bump(seeds, &ID)?;

		Ok(())
	}
}
```

Client-visible account constraints can also be declared directly on the fields alongside capability handles (adding `signer` to a signer handle or `writable` to a writable handle is a compile-time error because the handle type already enforces it):

```rust
#[derive(Accounts)]
pub struct InitializeAccounts<'a> {
	pub authority: SignerAccount<'a>,

	#[pina(validate(empty))]
	pub state: WritableAccount<'a>,

	#[pina(validate(program = system::ID))]
	pub system_program: ReadonlyAccount<'a>,
}
```

Value bounds, owners, data lengths, relationships, and custom hooks remain runtime-only because Codama does not represent them as instruction account metadata.

### PDA seed helpers

```rust
const SEED_MY: &[u8] = b"my";

#[macro_export]
macro_rules! my_seeds {
	($authority:expr) => {
		&[SEED_MY, $authority]
	};
	($authority:expr, $bump:expr) => {
		&[SEED_MY, $authority, &[$bump]]
	};
}
```

### Discriminators and account layouts

```rust
#[discriminator(entrypoint)]
pub enum MyInstruction {
	Initialize = 0,
	Update = 1,
}

#[discriminator]
pub enum MyAccountType {
	MyState = 1,
}

#[instruction(discriminator = MyInstruction::Initialize)]
pub struct InitializeInstruction {
	pub bump: u8,
}

#[instruction(discriminator = MyInstruction::Update)]
pub struct UpdateInstruction {
	pub value: u64,
}

#[account(discriminator = MyAccountType)]
pub struct MyState {
	pub bump: u8,
	pub value: u64,
}
```

<!-- {/pinaIdlCanonicalExamples} -->

## Bottom line

Treat source structure as part of the IDL contract: keep `declare_id!`, explicit discriminators, capability handles, `#[pda]` declarations, and canonical dispatch reachable from `src/lib.rs`, and verify every change with `test:idl`.
