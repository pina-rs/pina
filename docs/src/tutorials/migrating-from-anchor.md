# Migrating from Anchor

This guide maps common Anchor patterns to their Pina equivalents. If you have an existing Anchor program and want to rewrite it with Pina for lower compute usage and smaller binaries, this is the reference to follow.

The repository includes several Anchor parity example programs (ports of Anchor's own test suite) that demonstrate direct parity with Anchor's behavior. These are referenced throughout this guide.

## A counter in both frameworks

The framework comparison includes complete [Anchor v1](https://github.com/pina-rs/pina/blob/main/benchmarks/framework-comparison/programs/counter/anchor_v1/src/lib.rs) and [Pina](https://github.com/pina-rs/pina/blob/main/benchmarks/framework-comparison/programs/counter/pina/src/lib.rs) counters. Both initialize a PDA derived from `b"counter"` and the authority, then increment a checked `u64`. Their account and instruction encodings differ, so this is a rewrite of the flow, not a drop-in upgrade for existing accounts or clients.

Anchor declares the signer, mutable account and PDA constraints on the accounts struct:

```rust,ignore
#[derive(Accounts)]
pub struct Increment<'info> {
	pub authority: Signer<'info>,
	#[account(mut, seeds = [b"counter", authority.key().as_ref()], bump)]
	pub counter: Account<'info, CounterState>,
}
```

The Pina version declares account privileges directly with capability handles and loads the PDA in the handler:

```rust,ignore
#[derive(Accounts, Debug)]
pub struct IncrementAccounts<'a> {
	pub authority: SignerAccount<'a>,
	pub counter: WritableAccount<'a>,
}

impl<'a> ProcessAccountInfos<'a> for IncrementAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = IncrementInstruction::try_from_bytes(data)?;
		let mut counter = CounterState::load_pda_mut(
			self.counter.into_unchecked_account_view_mut(),
			self.authority.address(),
			&ID,
		)?;
		let next = counter
			.count
			.get()
			.checked_add(1)
			.ok_or(ProgramError::ArithmeticOverflow)?;
		counter.count.set(next);
		Ok(())
	}
}
```

The Pina fixture declares the seeds and stored bump on `CounterState`. Its typed loader checks the account owner, type, and PDA before giving mutable access (and `#[pda]` also generates `load_checked_pda` / `load_checked_pda_mut` for canonical-bump verification when an untrusted caller selects the account). Initialization in the benchmark fixture uses `CreateProgramAccountWithUncheckedBump`, which validates the supplied bump's derivation without proving it canonical; a noncanonical bump creates a second address for the same seeds. That lets one authority create a second counter, which breaks the one-counter-per-authority model. It is also wrong when another program or an indexer derives the canonical address. When a seed namespace must map to exactly one address, use `CreateProgramAccount` with `invoke_with_bump` and store the bump it derives. Review the full fixtures for instruction definitions, initialization and dispatch.

## Program structure

### Anchor

```rust
use anchor_lang::prelude::*;

declare_id!("Fg6PaFpoGXk...");

#[program]
pub mod my_program {
	use super::*;

	pub fn initialize(ctx: Context<Initialize>) -> Result<()> {
		// ...
		Ok(())
	}
}

#[derive(Accounts)]
pub struct Initialize<'info> {
	#[account(mut)]
	pub user: Signer<'info>,
	#[account(init, payer = user, space = 8 + MyAccount::INIT_SPACE)]
	pub my_account: Account<'info, MyAccount>,
	pub system_program: Program<'info, System>,
}
```

### Pina

```rust
use pina::*;

declare_id!("Fg6PaFpoGXk...");

#[discriminator(entrypoint)]
pub enum MyInstruction {
	Initialize = 0,
}

#[instruction(discriminator = MyInstruction::Initialize)]
pub struct InitializeInstruction {}

#[derive(Accounts, Debug)]
pub struct InitializeAccounts<'a> {
	pub user: WritableSignerAccount<'a>,
	pub my_account: WritableAccount<'a>,
	pub system_program: ReadonlyAccount<'a>,
}

impl<'a> ProcessAccountInfos<'a> for InitializeAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _ = InitializeInstruction::try_from_bytes(data)?;
		self.my_account.assert_empty()?;
		self.system_program.assert_program(&system::ID)?;
		// ...
		Ok(())
	}
}
```

Key differences:

- **No `#[program]` module.** Pina uses explicit discriminator enums; `#[discriminator(entrypoint)]` + `dispatch_entrypoint!` generates the router, or you can write a manual `match`.
- **No `Context<T>`.** `#[derive(Accounts)]` maps the entrypoint accounts into zero-cost `!Copy` capability handles (`ReadonlyAccount`, `WritableAccount`, `SignerAccount`, `WritableSignerAccount`, `ReadonlyAccounts`, `WritableAccounts`), enforcing signer, writability, and symmetric duplicate-mutable checks at parse time, while the processor receives raw `data: &[u8]`.
- **Capability handles + explicit checks + optional declarative rules.** Account privileges live in the handle types (inferred directly into the Codama IDL), runtime checks use concise chained assertions in `process`, and field bounds or cross-field invariants can be declared with `#[pina(validate(...))]` (requires the `validation` feature).

## Account constraints to capability handles and validation chains

Anchor expresses constraints as attributes on account fields. Pina combines `!Copy` capability handles with explicit assertion chains, typed loaders, and optional `#[pina(validate(...))]` rules.

| Anchor attribute / type                                 | Pina equivalent                                                                                                                              |
| ------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- |
| `Signer<'info>`                                         | `SignerAccount<'a>` (or `WritableSignerAccount<'a>` when also `mut`), enforced at parse time                                                 |
| `#[account(mut)]`                                       | `WritableAccount<'a>` (or `WritableSignerAccount<'a>`), enforced at parse time with symmetric duplicate-mutable rejection                    |
| `Program<'info, T>`                                     | `ReadonlyAccount<'a>` + `account.assert_program(&program_id)?` (or `#[pina(validate(program = ...))]`)                                       |
| `Interface<'info, TokenInterface>` / `InterfaceAccount` | `TokenProgramHandle::verify_readonly(&self.token_program, &[token::ID, token_2022::ID])?` + `load_mint` / `load_account` + extension policy  |
| `#[account(owner = program)]`                           | `account.assert_owner(&program_id)?` or `#[pina(validate(owner = program_id))]`                                                              |
| `#[account(address = KEY)]`                             | `account.assert_address(&KEY)?` or `#[pina(validate(address = KEY))]`                                                                        |
| `#[account(seeds = [...], bump)]`                       | `#[pda(seeds = [...], bump = bump)]` with `Type::load_pda*` / `Type::load_checked_pda*` (or `account.assert_seeds_with_bump(seeds, &ID)?`)   |
| `#[account(init, ...)]`                                 | `account.assert_empty()?` then canonical `CreateProgramAccount { ... }.invoke::<MyData>()`                                                   |
| `#[account(close = recipient)]`                         | `account.close_account_typed::<MyData>(&ID, &mut recipient)?` (or `close_with_recipient`), zeroing data by default (`non_closable` opts out) |
| `#[account(constraint = expr)]`                         | `#[pina(validate(...))]` on schema/account fields or an explicit check inside `process`                                                      |
| `Account<'info, T>`                                     | `account.as_account::<T>(&owner)?` or `account.as_account_mut::<T>(&owner)?`                                                                 |
| `Sysvar<'info, Instructions>`                           | `InstructionsView::try_from_readonly(&self.instructions)?` (enforces top-level `stack_height == 1` by default)                               |

Pina's assertion methods preserve the receiver type, and typed loaders work directly on capability handles (take `mut self` in `process` when calling `&mut self` methods such as `as_account_mut` or `close_account_typed` on `WritableAccount` / `WritableSignerAccount`). Do not precede a typed loader with `assert_type`:

```rust
let mut counter = self.counter.as_account_mut::<CounterState>(&ID)?;
```

For a fixed account with a stored `#[pda(bump = ...)]`, prefer its generated `Type::load_pda` / `Type::load_pda_mut` (or `Type::load_checked_pda` / `Type::load_checked_pda_mut` when an untrusted caller selects the account), bridging capability handles with `.as_unchecked_account_view()` or `.into_unchecked_account_view_mut()`. Keep `assert_type` for the narrower case where the handler only validates an existing fixed account and never accesses typed fields.

See `examples/counter_program` for a complete PDA creation and validation example, and `examples/duplicate_mutable_accounts_program` for explicit duplicate-account safety checks.

## Account data: Borsh to Pod

### Anchor (Borsh)

```rust
#[account]
pub struct MyAccount {
	pub authority: Pubkey,
	pub value: u64,
	pub active: bool,
}
```

Anchor uses Borsh serialization by default. The `#[account]` macro adds an 8-byte discriminator (SHA-256 hash prefix) and derives `BorshSerialize`/`BorshDeserialize`.

### Pina (Pod / zero-copy)

```rust
#[account(discriminator = MyAccountType)]
pub struct MyAccount {
	pub authority: Address,
	pub value: u64,
	pub active: bool,
}
```

Pina uses PinaPod-validated zero-copy layouts. Fixed accounts reserve the full capacity of bounded collections, while compact accounts place supported collections in variable-length tails.

| Anchor type                | Pina schema type | Notes                                                                   |
| -------------------------- | ---------------- | ----------------------------------------------------------------------- |
| `Pubkey`                   | `Address`        | Both store 32 bytes                                                     |
| `u64`, `u32`, `u16`, `i64` | Same native type | PinaPod generates little-endian alignment-one storage                   |
| `bool`                     | `bool`           | PinaPod generates a checked one-byte representation                     |
| `String`                   | `String<N>`      | Choose a byte capacity; fixed accounts reserve all `N` bytes            |
| `Vec<T>`                   | `Vec<T, N>`      | Choose an element capacity; compact accounts store only active elements |
| `Option<T>`                | `Option<T>`      | `T` must have a supported fixed representation                          |

PinaPod's generated storage wrappers keep every field alignment one and provide recursive validation. Direct `Pod*` wrappers (`PodU64`, `PodBool`, etc.) also remain available and convert to and from native types with `From`:

```rust
// Creating Pod values
let value = PodU64::from(42);
let active = PodBool::from(true);

// Reading Pod values
let n: u64 = value.into();
let b: bool = active.into();
```

The `#[account]` macro's discriminator is a single `u8` (or configurable width) rather than Anchor's 8-byte hash. This saves 7 bytes per account.

## Discriminators

### Anchor

Anchor generates 8-byte discriminators from `sha256("account:<StructName>")` or `sha256("global:<method_name>")`. These are implicit -- you never write them manually.

### Pina

Pina uses explicit discriminator enums with numeric values:

```rust
#[discriminator]
pub enum MyInstruction {
	Initialize = 0,
	Update = 1,
}

#[discriminator]
pub enum MyAccountType {
	MyAccount = 1,
}
```

Each `#[instruction]` or `#[account]` macro references its discriminator enum and variant:

```rust
#[instruction(discriminator = MyInstruction::Initialize)]
pub struct InitializeInstruction {
	// ...
}

#[account(discriminator = MyAccountType)]
pub struct MyAccount {
	// ...
}
```

Benefits of explicit discriminators:

- Stable, human-readable values (not hash-dependent).
- Single byte by default (configurable to u16/u32/u64), saving space.
- Compile-time duplicate protection within each module and crate-wide via `assert_unique_account_discriminators!(...)`.
- No hidden behavior -- you control the exact values.

## Migrating existing Anchor 8-byte discriminator accounts

If you are migrating an existing Anchor program whose on-chain accounts carry Anchor's 8-byte SHA-256 discriminator prefix, there are two practical paths:

### 1) Read Anchor 8-byte layouts with an explicit adapter

Decode the Anchor byte layout explicitly with bounds-checked slice reads, then initialize Pina's discriminator-first `MyAccount` buffer through `MyAccount::initialize(...)` so Pina owns the auto-injected discriminator and field validation:

```rust
const ANCHOR_ACCOUNT_DISCRIMINATOR: [u8; 8] = [0; 8]; // Replace with sha256("account:MyAccount")[..8].
const ANCHOR_ACCOUNT_SIZE: usize = 8 + 32 + 8 + 1;

pub struct AnchorAccountV0 {
	pub authority: Address,
	pub value: u64,
	pub active: bool,
}

impl AnchorAccountV0 {
	pub fn from_bytes(data: &[u8]) -> Result<Self, ProgramError> {
		if data.len() != ANCHOR_ACCOUNT_SIZE || data[..8] != ANCHOR_ACCOUNT_DISCRIMINATOR {
			return Err(ProgramError::InvalidAccountData);
		}

		let authority_bytes: [u8; 32] = data[8..40]
			.try_into()
			.map_err(|_| ProgramError::InvalidAccountData)?;
		let value_bytes: [u8; 8] = data[40..48]
			.try_into()
			.map_err(|_| ProgramError::InvalidAccountData)?;
		let active = match data[48] {
			0 => false,
			1 => true,
			_ => return Err(ProgramError::InvalidAccountData),
		};

		Ok(Self {
			authority: Address::new_from_array(authority_bytes),
			value: u64::from_le_bytes(value_bytes),
			active,
		})
	}

	pub fn write_pina_account(&self, dst: &mut [u8]) -> ProgramResult {
		MyAccount::initialize(dst, |account| {
			account.authority = self.authority;
			account.value.set(self.value);
			account.active = PodBool::from(self.active);
			Ok(())
		})?;
		Ok(())
	}
}
```

### 2) Rewrite state in place (recommended for production)

For long-lived Anchor accounts, add a one-time conversion instruction that decodes Anchor's 8-byte header with the adapter above, resizes the account to `MyAccount::SIZE`, and initializes the Pina discriminator-first layout with `write_pina_account`. Once converted, every instruction uses one canonical Pina schema and Pina's managed ABI migration flow thereafter.

<!-- {=pinaDiscriminatorLayoutDecisionMatrix} -->

### Discriminator layout decision matrix

The discriminator strategy determines byte layout, parser guarantees, and cross-protocol compatibility.

| Goal                                                                                 | Recommended layout                                                                                                                             |
| ------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| Keep layout **minimal and zero-copy** while staying explicit                         | **Pina discriminator-first model**: discriminator bytes are the first field inside `#[account]`, `#[instruction]`, and `#[event]` structs.     |
| Preserve compatibility with existing Anchor-account payloads (SHA-256 hash prefixes) | **Anchor 8-byte prefix adapter**: custom raw wrapper types parse/write the existing 8-byte external prefix before converting to typed structs. |
| Minimize account size growth when you have many types                                | **Use `u8`** (default) discriminator width.                                                                                                    |
| You need more than 256 route variants                                                | **Use `u16` / `u32` / `u64`** by setting `#[discriminator(primitive = ...)]`.                                                                  |
| Avoid schema migrations across existing serialized data                              | Keep existing field order and discriminator values; only append fields.                                                                        |

### Raw discriminator width by use-case

| Width | Max variants               | Storage cost (bytes) | Recommended when                                              |
| ----- | -------------------------- | -------------------- | ------------------------------------------------------------- |
| `u8`  | 256                        | 1                    | Most programs and instructions                                |
| `u16` | 65,536                     | 2                    | Medium-large routing tables and explicit version partitioning |
| `u32` | 4,294,967,296              | 4                    | Very large enums, rarely needed                               |
| `u64` | 18,446,744,073,709,551,616 | 8                    | External 8-byte interoperability shims or reserved growth     |

- Discriminator width only affects the first field bytes.
- Widths above 8 are rejected at macro expansion time.
- Wider discriminators improve variant space, but increase CPI payload and account rent by the exact number of bytes.
- These widths describe discriminators only. The migration version envelope is a separate setting and accepts `u8`, `u16`, or `u32` — never `u64`.

<!-- {/pinaDiscriminatorLayoutDecisionMatrix} -->

<!-- {=pinaDiscriminatorVersionCompatibility} -->

## Discriminators and ABI migrations

| Change                                                            | Compatibility impact                                                                      |
| ----------------------------------------------------------------- | ----------------------------------------------------------------------------------------- |
| Add a new discriminator variant                                   | Backward-compatible; existing routes keep their identity                                  |
| Change an existing discriminator value                            | **Breaking** for every historical byte slice                                              |
| Change a migration-aware account or enveloped instruction payload | Compatible only when the checked-in history has an adjacent transition                    |
| Change a published versioned event schema                         | Compatible; a new version is appended and clients decode each version with its own schema |
| Change a published snapshot-only instruction payload              | **Breaking**; create a new instruction discriminator                                      |
| Append optional accounts to an instruction route                  | Compatible when the existing positional list remains an identical prefix                  |
| Reorder, remove, or escalate an instruction slot                  | **Breaking**; create a new instruction discriminator                                      |
| Change the migration version width after release                  | **Breaking** for every enveloped wire contract                                            |

Add `migrations` to an account, instruction, or event attribute to opt one contract into a framework-owned version field, or opt whole contract kinds in when you record the history:

```bash
pina migrations create --auto true # or --auto accounts,events,instructions
```

`--auto` accepts `true`, `false`, or a comma-separated list of `accounts`, `events`, and `instructions`. `pina migrations create` records the policy in `migrations/manifest.json`, its only home, and snapshots every contract of the listed kinds; a later run without the flag keeps the recorded policy. `pina.toml` holds no migration policy. `pina_macros` reads the policy directly from `migrations/manifest.json` and tracks the manifest via `include_bytes!`, so changing the policy or manifest re-expands every contract automatically during compilation, and a new struct fails the build with "run `pina migrations create`" until it has a snapshot. Add `migrations = false` to keep one contract out of an auto policy; removing an envelope the manifest already records is an error instead of a silent opt-out, because stripping an envelope is itself a wire-format change.

The policy gives accounts and events the version field. It records each instruction as a snapshot without one: the payload keeps its `[discriminator][payload]` wire format, and the build fails when the struct drifts from the snapshot. Add `migrations` to an `#[instruction]` to give that instruction the version field and adjacent transitions instead; the `#[discriminator(entrypoint)]` dispatcher then converts an older payload to the current layout before the handler runs.

Pina places the version field immediately after the discriminator. The accepted encodings are `u8`, `u16`, and `u32`; `u8` is the default and the recommended choice. Versions are tracked per contract, not per program: each account, instruction, and event owns an independent history that starts at version `0`, so `u8` gives every contract its own 255-version budget. Rewriting one contract 255 times is not a realistic outcome, and the narrower field costs one byte in every enveloped account. Choose a wider encoding with `pina migrations create --version-type u16` (or `u32`) before the first release only when you expect a single contract to exceed 255 versions. The width is program-wide, recorded as `versionType` in the manifest, and freezes at the first published release: after that the flag fails instead of widening it. Any other value, including `u64`, is rejected with an error naming the supported widths. Discriminator width is a separate setting, and that one does support `u64`.

Run `pina migrations create` before a release. Pina updates the replaceable draft when the current version is unpublished. After `pina deploy` or `pina release` records a non-local publication, the next schema change creates a new version, with an adjacent transition for an account or an enveloped instruction; the payload of a published snapshot-only instruction cannot change. Normal builds run `pina migrations check` and fail on drift, incomplete manual transitions, or changed published code.

An old instruction can omit only newly appended optional accounts. Pina does not synthesize signers, writable privileges, PDAs, or required accounts. Any change to an existing process slot requires a new discriminator.

Historical events are immutable, so Pina versions events instead of migrating them. The program emits only the current version. Generated clients decode each earlier version with its own schema, as a separate `<Event>V<n>` event, and a log record whose version no generated event describes fails instead of being misread.

<!-- {/pinaDiscriminatorVersionCompatibility} -->

## Errors

### Anchor

```rust
#[error_code]
pub enum MyError {
	#[msg("Value is too large")]
	ValueTooLarge,
}
```

Anchor assigns error codes starting at 6000 and provides `#[msg]` for error messages.

### Pina

```rust
#[error]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MyError {
	/// Value is too large.
	ValueTooLarge = 6000,
}
```

Pina's `#[error]` macro generates `From<MyError> for ProgramError` using `ProgramError::Custom(code)`. You choose the numeric code explicitly, and the doc comment becomes the error message in the generated Codama IDL. To return an error:

```rust
return Err(MyError::ValueTooLarge.into());
```

See `examples/custom_errors_program` for a complete parity port of Anchor's error handling, including guard helpers like `require_eq` and `require_gt`.

## Events

### Anchor

```rust
#[event]
pub struct MyEvent {
	pub data: u64,
	pub label: String,
}

emit!(MyEvent {
	data: 5,
	label: "hello".into()
});
```

### Pina

```rust
#[discriminator]
pub enum EventDiscriminator {
	MyEvent = 1,
}

#[event(discriminator = EventDiscriminator)]
#[derive(Debug)]
pub struct MyEvent {
	pub data: u64,
	pub label: [u8; 8],
}

// Emit the event to the `Program data:` transaction log.
MyEvent::emit(|event| {
	event.data.set(5);
	event.label = *b"hello\0\0\0";
	Ok(())
})?;
```

Pina events are native PinaPod schemas with explicit discriminators, like accounts and instructions. The macro generates a validated `MyEventZc` storage view plus an `emit` helper. `emit` builds the `[discriminator][payload]` record, with the schema version after the discriminator when the event opts into migrations, through the same validated path as `try_from_bytes` and writes it to the transaction log as a `Program data:` line — the record the generated Rust, TypeScript, and Dart decoders read. Pina does not expose an object-representation `to_bytes()` method; use `emit` so the framework owns and initializes the output buffer.

`emit` needs Pina's `logs` feature. Enable it in your program's manifest:

```toml
pina = { version = "...", features = ["logs", "derive"] }
```

See `examples/events_program` for the full parity port.

## CPI (Cross-Program Invocation)

### Anchor

```rust
let cpi_accounts = Transfer {
	from: ctx.accounts.from.to_account_info(),
	to: ctx.accounts.to.to_account_info(),
	authority: ctx.accounts.authority.to_account_info(),
};
let cpi_ctx = CpiContext::new(ctx.accounts.token_program.to_account_info(), cpi_accounts);
token::transfer(cpi_ctx, amount)?;
```

### Pina

```rust
use pina::token::TokenProgramHandle;

let token_program =
	TokenProgramHandle::verify_readonly(&self.token_program, &[token::ID, token_2022::ID])?;
let decimals = {
	let mint = token_program
		.load_mint(self.mint.as_unchecked_account_view())?
		.assert_no_extensions()?;
	mint.decimals()
};

token_program.transfer_checked(
	self.from.as_unchecked_account_view(),
	self.mint.as_unchecked_account_view(),
	self.to.as_unchecked_account_view(),
	self.authority.as_unchecked_account_view(),
	amount,
	decimals,
	&[],
)?;
```

`TokenProgramHandle` (enabled with `features = ["token"]`) verifies that the token program is executable and matches an allowed canonical token program (SPL Token, Token-2022, or both), requires explicit Token-2022 extension policies on `load_mint` / `load_account` / `load_associated_token_account`, and exposes scoped `transfer`, `transfer_checked`, `mint_to`, `burn`, and `close_account` helpers (passing `&signers` for PDA-authorized CPIs). No `CpiContext` wrapper is needed.

See [Token CPI Recipes](./token-cpi-recipes.md) and the [Token Escrow Tutorial](./token-escrow.md) for complete token CPI and ATA patterns.

## Account creation

### Anchor

```rust
#[account(init, payer = user, space = 8 + 32 + 8)]
pub my_account: Account<'info, MyData>,
```

### Pina

Lower-level creation builders accept `&mut AccountView` / `&AccountView`, so bridge from `WritableAccount<'a>` and `WritableSignerAccount<'a>` with `.into_unchecked_account_view_mut()` and `.as_unchecked_account_view()`:

```rust
// For PDA accounts:
CreateProgramAccount {
	account: self.my_account.into_unchecked_account_view_mut(),
	payer: self.payer.as_unchecked_account_view(),
	owner: &ID,
	seeds,
}
.invoke::<MyData>()?;

// For regular accounts:
CreateAccount {
	from: self.payer.as_unchecked_account_view(),
	to: self.my_account.as_unchecked_account_view(),
	space: MyData::SIZE as u64,
	owner: &ID,
}
.invoke()?;
```

Space is automatically computed from `MyData::SIZE` for the PDA builder. For `CreateAccount` you pass the size explicitly. In both cases, rent-exemption lamports are calculated and transferred automatically.

`CreateProgramAccount` derives the canonical bump itself. Use `CreateProgramAccountWithBump` only when the instruction intentionally supplies a bump; that explicit-bump variant verifies the supplied value is canonical before creating the account.

Use `invoke::<MyData>()` when the discriminator plus zeroed fields is already a valid complete value. Use `invoke_with` when creation must set fields before final PinaPod validation. If the payer also needs PDA signer seeds, use `invoke_signed_with::<MyData>(signers, initialize)`.

## Account closing

### Anchor

```rust
#[account(mut, close = payer)]
pub my_account: Account<'info, MyAccount>,
```

### Pina

```rust
// Inside `fn process(mut self, data: &[u8]) -> ProgramResult`:
self.my_account
	.close_account_typed::<MyAccount>(&ID, &mut self.payer)?;
```

Pina's close helpers (`close_account_typed::<T>`, `close_with_recipient`, and `CloseAccount`) verify program ownership, zero every account byte in-place by default to prevent same-transaction account revival, transfer all remaining lamports to the recipient, and close the account. Schemas marked `#[account(discriminator = ..., non_closable)]` do not implement `ClosableAccount` and are rejected by `close_account_typed::<T>` at compile time.

## Instruction introspection

When reading the `Instructions` sysvar (for companion Ed25519/Secp256r1 verifiers or sandwich guards), use `InstructionsView::try_from_readonly(&self.instructions)?` (or `InstructionsView::try_from_account` for `&AccountView`). Unlike Anchor's raw `Sysvar<'info, Instructions>` reads, `InstructionsView` asserts top-level transaction depth (`stack_height == 1`) by default so nested CPI or self-CPI frames cannot spoof companion instructions.

## `no_std` and the entrypoint

Anchor programs use `#[program]` which generates the entrypoint. Pina programs are `#![no_std]` and use a feature-gated entrypoint module. With `#[discriminator(entrypoint)]` on your instruction enum, `dispatch_entrypoint!` wires the entire router in one line:

```rust
#![no_std]

#[cfg(feature = "bpf-entrypoint")]
pub mod entrypoint {
	use super::*;

	dispatch_entrypoint!(MyInstruction);
}
```

For manual routing (or custom dispatch logic), use `nostd_entrypoint!(process_instruction)` with `parse_instruction`. The `bpf-entrypoint` feature gate keeps tests free of BPF entrypoint overhead, and both entrypoint macros install a minimal panic handler and a no-allocation stub.

## Testing

### Anchor

Anchor programs are typically tested with TypeScript/Mocha tests that run against a local validator via `anchor test`.

### Pina

Pina programs run fast host unit tests directly in Rust, instruction-level SVM tests with `mollusk-svm`, and compiled-SBF transaction suites with `pina_test` (Surfpool) — all orchestrated through `pina test`:

```rust
#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn discriminator_roundtrip() {
		assert!(MyInstruction::try_from(0u8).is_ok());
		assert!(MyInstruction::try_from(99u8).is_err());
	}
}
```

For unit-level Solana VM simulation, add `mollusk-svm` as a dev-dependency:

```toml
[dev-dependencies]
mollusk-svm = { workspace = true }
```

This gives you fast, deterministic tests without network I/O, and `pina_test` adds full transaction-level Surfpool tests against your compiled `.so`.

## Migration checklist

1. Replace `anchor_lang::prelude::*` with `use pina::*`.
2. Convert `#[account]` structs from Borsh to PinaPod schemas (native scalars, `Address`, fixed arrays, bounded `String<N>` / `Vec<T, N>`, or `Pod*` wrappers); mark permanent state `#[account(..., non_closable)]`.
3. Define explicit `#[discriminator]` enums for instructions and accounts, and use `assert_unique_account_discriminators!` across multi-module account schemas.
4. Replace `#[account(...)]` constraint attributes with capability handles (`ReadonlyAccount`, `WritableAccount`, `SignerAccount`, `WritableSignerAccount`, `ReadonlyAccounts`, `WritableAccounts`), validation chains in `process`, and optional `#[pina(validate(...))]` rules.
5. Replace `Context<T>` with `#[derive(Accounts)]` structs and `ProcessAccountInfos`.
6. Replace `CpiContext` / `TokenInterface` patterns with `TokenProgramHandle`, explicit Token-2022 extension policies, and Pina's typed CPI builders.
7. Replace `#[account(close = ...)]` with `close_account_typed::<T>(&ID, &mut recipient)` and raw `Instructions` sysvar loads with `InstructionsView::try_from_readonly`.
8. Replace `#[error_code]` with `#[error]` and explicit numeric codes.
9. Replace `#[event]` + `emit!` with `#[event]` + `MyEvent::emit(|event| ...)`.
10. Add `#![no_std]` and the `bpf-entrypoint` feature gate with `dispatch_entrypoint!` (or `nostd_entrypoint!`).
11. Run `pina lint` alongside `pina test` (Rust unit tests, `mollusk-svm`, and `pina_test` / Surfpool) and adopt `[environments.*]` + `pina release` for deployments.
