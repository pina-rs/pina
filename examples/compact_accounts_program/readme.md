# compact_accounts_program

<br>

A focused reference for declaring, creating, loading, resizing, and generating clients for a Pina compact account.

## Layout

<br>

<!-- {=compactAccountQuickstart} -->

Compact mode stores a fixed header followed by one or more bounded tails. Enable `compact` for the schema and checked loaders. Enable `account-resize` to apply a patch and adjust rent in one operation:

```toml
[dependencies]
pina = { version = "0.27.0", features = ["compact", "account-resize"] }
```

The `compact` feature also enables `derive`. Declare fixed fields first, then the compact tails. `String<N>` uses a one-byte length prefix, and `Vec<T, N>` uses a two-byte length prefix. Use `PodString<N, PFX>` or `PodVec<T, N, PFX>` when the schema needs an explicit prefix width. `PFX` is a byte count and must be `1`, `2`, `4`, or `8`.

```rust
#[account(discriminator = AccountType, compact)]
pub struct Journal {
	pub bump: u8,
	pub authority: Address,
	pub revision: u32,
	pub featured_entry: Option<u64>,
	pub title: String<24>,
	pub entries: Vec<u64, 8>,
	pub markers: PodVec<u8, 8, 8>,
	pub note: Option<String<64>>,
}
```

The compact grammar accepts these tail forms:

- `String<N>`
- `Vec<T, N>` where `T` has a fixed PinaPod representation (including `#[pod]` structs and unit enums)
- `Option<T>` where `T` has a fixed PinaPod representation (including `#[pod]` structs and unit enums)
- `Option<String<N>>`
- `Option<Vec<T, N>>` where `T` has a fixed PinaPod representation (including `#[pod]` structs and unit enums)
- `Vec<String<M>, N>`

`Option<T>` for fixed `T` stays in the header (as do direct `#[pod]` structs, unit enums, and `[T; N]` arrays). The other forms use tail storage. On a generated `*Patch`, inline header setters accept native `#[pod]` values while compact `replace_<tail>` setters for `Vec<T, N>` take slices of `T`'s PinaPod storage representation (for example `&[PodU64]` for `Vec<u64, N>`, `&[u8]` for `Vec<u8, N>`, or `&[FeeTierZc::from(tier)]` for `#[pod]` types). A compact schema can contain several tails, but it cannot place a fixed field after the first tail. The macro rejects unsupported nesting and prints the accepted forms in its error.

`N` and `M` accept an integer literal or a `const` item, so a bound declared once is reused everywhere it appears. Fixed `[T; N]` fields and instruction arguments accept the same forms. A constant may be written in terms of other constants and may live in any module of the crate. Pina resolves it during expansion and records the number, so the generated constants, the ABI manifest, and the Codama IDL are identical to the literal spelling:

```rust
const MAX_MEMBERS: usize = 24;

#[account(discriminator = AccountType, compact)]
pub struct Roster {
	pub bump: u8,
	pub slots: [u8; MAX_MEMBERS],
	pub members: Vec<Address, MAX_MEMBERS>,
}
```

A capacity Pina cannot evaluate fails the build with a diagnostic naming the expression, rather than reaching the ABI layer as a name it cannot size. An associated constant such as `Bounds::MAX_MEMBERS` is not resolved: declare the bound as a `const` item at the crate root or in a module.

The macro generates `JournalHeader`, `JournalRef`, and `JournalPatch`. It also generates `HEADER_SIZE`, `MIN_SIZE`, `MAX_SIZE`, checked reads, initialization, projected-size calculation, and atomic updates. `MIN_SIZE` equals `HEADER_SIZE`. Tail prefixes live in the header except for a present `Option<String<N>>` or `Option<Vec<T, N>>`, whose payload retains its own prefix. Each active element of `Vec<String<M>, N>` occupies the fixed `String<M>` footprint, although each string keeps its own logical length.

Pina uses PinaPod for validated alignment-one storage. PinaPod initializes inactive collection capacity and validates each active nested value before Pina returns safe access.

When a compact account also declares `#[pda(..., bump = bump)]`, the macro generates two closure-scoped loaders that differ in how they treat the canonical bump. `Type::with_stored_bump_pda` derives one address from the stored bump, so it checks owner, compact data, and the stored-bump PDA address while one runtime borrow remains active. `Type::with_checked_pda` searches the seeds for the canonical bump instead, which additionally rejects an account at any other address and a stored bump that is not canonical. That search makes it the only compact loader that rejects a shadow account created at a noncanonical bump, and it costs more compute than the single derivation `with_stored_bump_pda` performs.

<!-- {/compactAccountQuickstart} -->

The example exercises multiple independent tails, an explicit prefix width, atomic growth and shrink, and validation in generated clients. Its tests compare exact account bytes and rent balances across both successful and rejected updates.

## Create with a patch

The compact create builders require the generated patch, including when the account starts with empty tails:

```rust
CreateCompactProgramAccountWithBump {
	account: self.journal,
	payer: self.authority,
	owner: &ID,
	seeds: &seeds.as_slices(),
	bump,
	patch: JournalPatch::new()
		.bump(bump)
		.authority(*self.authority.address())
		.revision(0),
	space: Journal::MIN_SIZE,
}
.invoke::<Journal>()?;
```

The patch supplies the initial fixed values and tails in one typed plan. Omitted fields use their zero, empty, or absent representation. Add tail replacements to the patch and increase `space` when the account must start with nonempty tails.

The concrete `Journal` example has a 60-byte header (including the 1-byte discriminator and 1-byte migration version) containing a `PodOption<PodU64>`, the length metadata for four dynamic fields, and an optional-note tag. Its exact encoded size is `60 + title_len + 8 × entry_count + marker_count + note_size`, where `note_size` is zero when absent and `1 + note_len` when present. Valid sizes range from 60 through 221 bytes. The marker tail uses an explicit eight-byte length prefix, exercising wide-prefix client generation with a small declared capacity. Initialization fills both vectors with their index, resize changes vector lengths, rename grows or shrinks the string with exact rent adjustment, and write sets the optional featured entry without reallocating.

## Size rules

<br>

<!-- {=compactAccountSizeRules} -->

Use the generated patch API to calculate account size. Manual arithmetic duplicates the generated header, option, and element-footprint rules:

```rust
let patch = JournalPatch::new()
	.revision(next_revision)
	.replace_entries(&entries)
	.note(Some("Updated"));

let target_size = Journal::updated_len(current_data, &patch)?;
```

`MIN_SIZE` and `HEADER_SIZE` are the smallest valid allocation. `MAX_SIZE` is the largest. The exact encoded length depends on the active values:

- `String<N>` contributes its UTF-8 byte length.
- `Vec<T, N>` contributes `len * size_of::<T::Pod>()`.
- An absent dynamic `Option` contributes no tail bytes.
- A present dynamic `Option` contributes its prefix and active payload.
- `Vec<String<M>, N>` contributes `len * size_of::<PodString<M>>()`. Each element has a fixed footprint.

`PinaCompactAccount::validate_size` rejects a buffer outside `MIN_SIZE..=MAX_SIZE`. Checked loading also validates every length, option tag, active element, and UTF-8 sequence. A `JournalRef` reports `encoded_len()`, `storage_len()`, and `spare_capacity()` without exposing mutable length metadata.

<!-- {/compactAccountSizeRules} -->

## Atomic updates

<br>

<!-- {=compactAccountResizeOrdering} -->

Apply all compact changes through one patch:

```rust
UpdateResizableAccount {
	account: self.journal,
	rent_account: self.authority,
	program_id: &ID,
	patch: JournalPatch::new()
		.revision(next_revision)
		.replace_entries(&entries)
		.note(Some("Updated")),
}
.invoke::<Journal>()?;
```

`UpdateResizableAccount` preflights the patch's structural representation and calculates the final encoded length before it changes the account. It grows the allocation before applying a longer representation. For a shorter representation, it applies the patch before shrinking the allocation. If the allocation stays the same size, the builder skips the resize. It adjusts the rent balance through `rent_account` and clears bytes removed by the patch. A structural or size preflight failure leaves account data and lamports unchanged.

With the `validation` feature, Pina checks application rules on the completed compact representation after applying the patch. Always propagate an update error with `?`; Solana transaction rollback is what restores the previous bytes and any rent moved earlier in the instruction.

Use `invoke_signed::<Journal>(signers)` when `rent_account` is a PDA that must sign the system transfer used for growth. The patch and resize ordering stay the same.

The `rent_account` field has the same meaning across `UpdateResizableAccount`, `ReallocAccount`, `ReallocAccountZeroed`, and `ReallocCompactAccount`: it funds growth and receives a shrink refund. The lower-level builders take an explicit `target_size`; the high-level builder derives it from the patch.

The generated patch owns the update plan, so callers do not coordinate `set_*`, `commit`, and `ReallocCompactAccount`. Use `Journal::with_stored_bump_pda` to read a stored-bump compact PDA without a separate `assert_compact_type` or `assert_seeds` pass, and end the closure before invoking `UpdateResizableAccount`. `ReadonlyAccount` and `WritableAccount` expose `with_compact_account` and `update_compact_account` directly; when passing capability handles to `UpdateResizableAccount`, `ReallocCompactAccount`, or `Type::with_*_pda`, bridge explicitly with `.into_unchecked_account_view_mut()` or `.as_unchecked_account_view()`.

<!-- {/compactAccountResizeOrdering} -->

## Covered use cases

<br>

<!-- {=compactAccountUseCaseChecklist} -->

- Supply the required generated `patch` to every compact create builder, including `JournalPatch::new()` for an all-zero, empty-tail default.
- Create empty compact state with `space: T::MIN_SIZE`; allocate enough space for any nonempty values included in the initial patch.
- Read an ordinary compact account through `with_compact_account::<T, _>`.
- Read a stored-bump compact PDA through its generated `Type::with_stored_bump_pda` helper, or `Type::with_checked_pda` when an untrusted caller chooses which account the handler loads.
- Replace fixed fields and several tails in one generated patch.
- Grow or shrink up to `T::MAX_SIZE` through `UpdateResizableAccount`.
- Treat `rent_account` as both the growth funder and the shrink refund recipient.
- Reject unsupported nesting at compile time and reject corrupt prefixes, tags, UTF-8, and elements at load time.
- Enforce signer and writable privileges with capability handles (`SignerAccount`, `WritableAccount`, `WritableSignerAccount`) or explicit assertions, and keep stored-authority checks explicit. `Type::with_stored_bump_pda` covers owner, layout, and stored-bump PDA address validation; `Type::with_checked_pda` adds the canonical bump search.
- Regenerate the IDL and clients after a compact schema changes. Do not edit generated clients by hand.

<!-- {/compactAccountUseCaseChecklist} -->

The native tests cover the four-tail size formula, `PodOption` and UTF-8 string round trips, all invalid buffer shapes, empty/partial/full codecs, every instruction codec, revision overflow, and authority-bound PDA derivation. The Surfpool suite deploys the SBF artifact and verifies exact lengths and rent-exempt balances across string and vector creation, growth, same-size updates, shrinkage, and clearing, plus rollback for bounds and authorization failures.

## Run

<br>

```sh
cd examples/compact_accounts_program
pina test --unit
pina test
pina generate
```
