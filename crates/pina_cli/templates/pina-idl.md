# Pina IDL

## Source Shapes That Extract Cleanly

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

## Extractor Coverage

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

## Verification Contract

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

<!-- {=pinaIdlProgramMetadata} -->

## Canonical on-chain IDLs

`pina idl` provides explicit subcommands for local extraction and canonical on-chain IDL metadata:

```text
pina idl generate
pina idl fetch --cluster <CLUSTER> | --env <NAME> [--program-id <ADDRESS>]
pina idl diff --cluster <CLUSTER> | --env <NAME> [--program-id <ADDRESS>]
pina idl publish --cluster <CLUSTER> | --env <NAME> --authority <KEYPAIR> [--allow-mainnet]
```

Bare `pina idl [OPTIONS]` is equivalent to `pina idl generate [OPTIONS]`.

Publication uses the canonical `idl` seed with direct zlib-compressed UTF-8 JSON. Pina validates the complete Codama document and requires its `program.publicKey` to match the target. Network commands always require an explicit `--cluster` or `--env <NAME>`, and direct publication to mainnet or a custom remote RPC requires `--allow-mainnet`.

Fetch, diff, and publish run natively in Rust over JSON-RPC against Solana's Program Metadata Program (`ProgM6JCCvbYkfKqJYHePx4xxSUSqJp7rh8Lyv7nk7S`) with zero Node.js or `npx` dependency. Large IDLs are chunked automatically through a PDA staging buffer before writing the canonical metadata account.

Use export mode to inspect or multisig-sign every planned transaction without submitting:

```text
pina idl publish --cluster mainnet --authority ./authority.json --export
pina idl publish --env mainnet --file ./idl.json \
  --export <MULTISIG_AUTHORITY> --export-encoding base58 --output ./idl-plan.txt
```

The exported plan writes every planned unsigned transaction as a `[Transaction #N]` block. An export authority is a noop signer and does not require or accept a local authority or payer secret.

Fetch reads the on-chain Program Metadata account directly and locally performs bounded zlib, UTF-8, JSON, Codama-schema, and program-address validation. URL/external-account metadata and alternate encodings fail closed rather than causing an unexpected outbound request.

See the mdBook chapter [Generate and publish IDLs](https://pina.rs/cli/idl.html) for authority, rent, buffer, RPC, multisig, exit-status, and failure-recovery details.

<!-- {/pinaIdlProgramMetadata} -->

## Discriminator Layouts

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
