//! <!-- {=cratePinaMacrosOverview|trim|linePrefix:"//! ":true} -->
//! `pina_macros` provides the procedural macros re-exported by `pina`: `#[discriminator]` (including `entrypoint` routing and auto-derived reserved `Migrate` dispatch), `#[pod]` (reusable fixed structs and unit enums within Pina's closed zero-copy grammar), `#[account]` (fixed and compact schemas, `migrations`, `non_closable`, and module-scoped discriminator uniqueness guards), `#[instruction]` (fixed and compact payloads, `migrations`), `#[event]` (`emit` helpers and versioned logs), `#[pda]` (seed builders and checked PDA loaders), `#[error]` (compile-time reserved-range enforcement), and `#[derive(Accounts)]` (capability handles plus alias-checked positional, optional, nested, and `remaining` account parsers with documented `distinct = false` opt-outs and optional `#[pina(validate(...))]` rules).<!-- {/cratePinaMacrosOverview} -->
//!
//! ## Macro index
//!
//! - [`macro@account`] defines fixed or compact account data (and optional `migrations`).
//! - [`macro@instruction`] defines fixed or compact instruction data (and optional `migrations`).
//! - [`macro@event`] defines event data.
//! - [`derive@Accounts`] parses instruction accounts into capability handles (or raw `AccountView` references), including optional, nested, and `remaining` fields.
//! - [`macro@pod`] defines reusable fixed structs and unit enums embeddable inside Pina schemas.
//! - [`macro@discriminator`] defines typed discriminator enums, optional `entrypoint` routing, and auto-derived chunkable `Migrate` dispatch.
//! - [`macro@pda`] defines typed PDA seeds and checked loaders.
//! - [`macro@error`] maps custom errors to Solana program errors with reserved-range checks.
//!
//! Enable the `validation` feature to use `#[pina(validate(...))]` with the
//! first four macros. The generated code is allocation-free syntactic sugar
//! over Pina's runtime validation traits; direct validation remains available.

use proc_macro::TokenStream;

mod account;
mod accounts;
// `darling` repeats the field name in the literal it generates for a
// `#[darling(multiple)]` field, and that lint lands on the field declaration
// here, where no field- or struct-level allow reaches it.
#[allow(clippy::redundant_field_names)]
mod args;
mod discriminator;
mod entrypoint;
mod error;
mod event;
mod instruction;
mod migration;
mod pda;
mod pod;
mod schema;
mod support;
// See the note on `mod args` above.
#[allow(clippy::redundant_field_names)]
mod validation;

/// Parses an account slice into a named-field struct.
///
/// Fields can be `!Copy` capability handles (`ReadonlyAccount<'a>`,
/// `WritableAccount<'a>`, `SignerAccount<'a>`, `WritableSignerAccount<'a>`,
/// and `Option<...>` of each handle) or raw shared/mutable `AccountView`
/// references, as well as nested `Accounts` structs. A final field annotated
/// with `#[pina(remaining)]` captures all trailing accounts as
/// `ReadonlyAccounts<'a>`, `WritableAccounts<'a>`, `&'a [AccountView]`, or
/// `&'a mut [AccountView]`. Mutable trailing-account addresses are distinct by
/// default. Use `#[pina(remaining, distinct = false)]` only when duplicate
/// addresses are an intentional part of the instruction contract — the macro
/// requires a field doc comment of at least 5 words explaining the safety
/// invariant at compile time.
///
/// With the `validation` feature, fields accept `signer`, `writable`,
/// `executable`, `address`, `addresses`, `owner`, `owners`, `program`,
/// `sysvar`, `empty`, `not_empty`, `data_len`, `distinct_from`, and `error`
/// inside `#[pina(validate(...))]`. Repeating `signer` on `SignerAccount` /
/// `WritableSignerAccount` or `writable` on `WritableAccount` /
/// `WritableSignerAccount` / `&mut AccountView` is a compile-time error. Add
/// `#[pina(validate(with = function))]` to the struct for a final cross-field
/// hook. Parsing calls the generated `PinaValidate` implementation
/// automatically.
///
/// # Example
///
/// ```ignore
/// #[derive(Accounts)]
/// struct InitializeAccounts<'a> {
///     payer: WritableSignerAccount<'a>,
///     state: WritableAccount<'a>,
///     #[pina(remaining)]
///     remaining: ReadonlyAccounts<'a>,
/// }
///
/// #[derive(Accounts)]
/// struct SettleAccounts<'a> {
///     authority: SignerAccount<'a>,
///     #[pina(remaining)]
///     positions: WritableAccounts<'a>,
/// }
///
/// #[derive(Accounts)]
/// struct WeightedAccounts<'a> {
///     /// Duplicate entries intentionally apply the same account's weight more than once.
///     #[pina(remaining, distinct = false)]
///     positions: WritableAccounts<'a>,
/// }
/// ```
#[proc_macro_derive(Accounts, attributes(pina))]
pub fn accounts_derive(input: TokenStream) -> TokenStream {
	accounts::expand(input.into()).into()
}

/// Defines a typed discriminator enum.
///
/// Every variant must have an explicit value. The storage primitive defaults
/// to `u8` and can be set to `u16`, `u32`, or `u64`.
///
/// # Entrypoints
///
/// Add `entrypoint` to generate the program entrypoint as associated items on
/// the enum, so the routing has one discoverable name:
///
/// ```ignore
/// #[discriminator(entrypoint)]
/// pub enum CounterInstruction {
///     Initialize = 0,
///     Increment = 1,
/// }
///
/// dispatch_entrypoint!(CounterInstruction);
/// ```
///
/// The macro emits `CounterInstruction::process_instruction` and
/// `CounterInstruction::MAX_INSTRUCTION_ACCOUNTS` inside an inherent `impl`, so
/// nothing is added to the surrounding module and custom entrypoint behavior
/// can stay wherever the program already puts it. Variant `Foo` routes to
/// `FooAccounts`, overridable per variant with
/// `#[dispatch(accounts = BarAccounts)]`.
///
/// It also emits the routers behind `dispatch_entrypoint!(CounterInstruction)`
/// and `dispatch_entrypoint_legacy!(CounterInstruction)`, which read the
/// instruction before any account and then parse only the accounts the routed
/// struct reads. `dispatch_entrypoint!` requires SIMD-0449
/// (`ptr9umikaeAS7ZBBp2fsfRhie16F1V2jCKA2y6gXNAK`) and slices the runtime's
/// direct account-pointer table without walking records or reserving a stack
/// array. For runtimes without SIMD-0449, `dispatch_entrypoint_legacy!` walks
/// serialized records into a stack array; programs with many routes may also
/// compare against `nostd_entrypoint!` (or `nostd_entrypoint_legacy!`).
///
/// When `migrations/manifest.json` records migratable accounts,
/// `#[discriminator(entrypoint)]` automatically derives the self-describing,
/// chunkable reserved `Migrate` route (`Self::process_migrate`), accepting
/// `[payer, systemProgram, ...accounts]` in any order (repeating any migratable
/// account type) under one shared lamport budget, with an optional trailing
/// `max_steps: u8` byte in instruction data.
///
/// At most one enum in a program may opt in: a module-level marker collides if
/// a second one does. Only the instruction enum needs the flag; account-type
/// and event discriminators leave it off.
///
/// Arguments accepted alongside `entrypoint`:
///
/// - `crate = path` — the Pina crate path. Defaults to `::pina`.
/// - `program_id = EXPR` — the checked program id. Defaults to `ID`.
/// - `skip_program_id_check` — explicitly omit the declared program ID comparison
///   in both instruction routers. This permits execution under a different
///   program address, including benchmark deployments. Instruction decoding,
///   account validation, and signer checks still run, and account parsers
///   continue receiving the runtime program ID.
///   The reserved migration helper keeps its independent program ID check.
///   Omit this flag to retain the default deployment identity check.
/// - `maximum_accounts = EXPR` — the saturation cap for
///   `MAX_INSTRUCTION_ACCOUNTS`. Defaults to `pinocchio::MAX_TX_ACCOUNTS`.
/// - `capacity_test` / `capacity_test = false` — emit or suppress the
///   self-verifying assertions. Emitted by default.
/// - `migrations(Account, ...)` — optional explicit allowlist restricting which
///   migratable account contracts `Self::process_migrate` dispatches. Omit this
///   argument to auto-derive the full set from `migrations/manifest.json` and
///   dispatch every passed account by discriminator.
/// - `migrations_max_lamports = EXPR` — the lamport budget shared by every
///   migrated account in one `Migrate` call. Defaults to zero, so payer funding
///   requires an explicit budget.
/// - `inline = "hint"` — emit `#[inline]` instead of the default
///   `#[inline(always)]` on the generated entrypoint. The two spellings differ
///   at the codegen level, so match whichever the program was measured with.
///
/// # Example
///
/// ```ignore
/// #[discriminator]
/// enum Instruction {
///     Initialize = 0,
///     Update = 1,
/// }
/// ```
#[proc_macro_attribute]
pub fn discriminator(args: TokenStream, input: TokenStream) -> TokenStream {
	discriminator::expand(args.into(), input.into()).into()
}

/// Defines discriminator-first fixed or compact account data.
///
/// The macro validates Pina's closed schema grammar, derives the `PinaPod`
/// companion, and generates checked `initialize` and `try_from_bytes`
/// helpers. Add `compact` to permit a suffix of bounded `String<N>` and
/// `Vec<T, N>` fields whose active contents, rather than their full capacities,
/// occupy account data. Compact accounts require the `compact` crate feature.
///
/// Accounts implement `ClosableAccount` by default so callers can close them
/// via `close_account_typed::<T>`. Add `non_closable` to omit
/// `ClosableAccount` and implement `NonClosableAccount` instead, rejecting
/// typed closing at compile time (for example, on permanent stateful
/// post-quantum key accounts).
///
/// Each `#[account]` emits a module-scoped compile-time uniqueness guard for
/// its `(discriminator_enum, variant)` pair. Use
/// `pina::assert_unique_account_discriminators!(...)` at crate root whenever a
/// program defines accounts across multiple modules or discriminator enums.
///
/// With the `validation` feature, schema fields accept comparisons over the
/// field's `value` and its `len`, so the annotation reads as the check it
/// generates: `#[pina(validate(value >= 1 && value <= 10, len <= 64))]`. Add
/// `error = ERROR` to override `ProgramError::InvalidAccountData`, or add
/// `validate(with = function)` to the outer macro for a final application
/// hook. Generated read and initialize helpers validate automatically; the
/// zero-copy view also implements `PinaValidate` for explicit checks.
///
/// # Example
///
/// ```ignore
/// #[account(discriminator = AccountType::Counter)]
/// struct Counter {
///     authority: Address,
///     value: u64,
/// }
///
/// #[account(discriminator = AccountType::History, compact)]
/// struct History {
///     authority: Address,
///     featured: Option<u64>,
///     title: String<32>,
///     values: Vec<u64, 64>,
///     tags: Vec<u8, 128>,
/// }
/// ```
#[proc_macro_attribute]
pub fn account(args: TokenStream, input: TokenStream) -> TokenStream {
	account::expand(args.into(), input.into()).into()
}

/// Defines typed PDA seeds for an account struct.
///
/// `seeds` accepts byte-string constants and typed dynamic seeds. An optional
/// `bump` field enables generated stored-bump verification. Fixed `#[account]`
/// schemas with a stored bump receive `load_pda` and `load_pda_mut`. Compact
/// schemas receive `with_stored_bump_pda` and `with_checked_pda` instead because their
/// generated views borrow variable-length data. Each helper validates the
/// account representation and PDA address in one pass; `with_checked_pda`
/// additionally searches for the canonical bump and so rejects an account that
/// a noncanonical bump derives.
///
/// # Example
///
/// ```ignore
/// #[pda(seeds = [b"counter", authority: Address], bump = bump)]
/// struct Counter {
///     authority: Address,
///     bump: u8,
/// }
/// ```
#[proc_macro_attribute]
pub fn pda(args: TokenStream, input: TokenStream) -> TokenStream {
	pda::expand(args.into(), input.into()).into()
}

/// Defines discriminator-first fixed or compact instruction data.
///
/// Generated helpers enforce exact length, discriminator, and `PinaPod` field
/// validation at the instruction boundary. Add `compact` (requiring the
/// `compact` crate feature) to allow a trailing suffix of bounded `String<N>`
/// and `Vec<T, N>` fields encoded at their active lengths rather than full
/// capacities.
///
/// Enable `validation` for field-level comparisons over the field's `value`
/// and its `len`, plus an `error = ERROR` override. A `validate(with =
/// function)` macro argument adds cross-field validation. Generated helpers
/// return `ProgramError::InvalidInstructionData` by default and call
/// validation automatically after structural decoding.
///
/// Under an auto policy that covers instructions, the payload is
/// recorded in the migration manifest without a version envelope, and the
/// build fails when it drifts from that snapshot. Add `migrations` to opt one
/// instruction into full migrations instead: a version envelope, adjacent
/// transitions, and an `#[discriminator(entrypoint)]` dispatcher that
/// normalizes historical payloads before calling
/// `ProcessAccountInfos::process_from_version`.
///
/// # Example
///
/// ```ignore
/// #[instruction(discriminator = Instruction::Initialize)]
/// struct InitializeInstruction {
///     bump: u8,
/// }
///
/// #[instruction(discriminator = Instruction::SetLabel, compact)]
/// struct SetLabelInstruction {
///     label: String<32>,
/// }
/// ```
#[proc_macro_attribute]
pub fn instruction(args: TokenStream, input: TokenStream) -> TokenStream {
	instruction::expand(args.into(), input.into()).into()
}

/// Defines discriminator-first, fixed-size event data.
///
/// Event payloads use the same checked schema and byte-view helpers as
/// instruction payloads.
///
/// Enable `validation` for field-level comparisons over the field's `value`
/// and its `len`, an `error = ERROR` override, and a type-level
/// `validate(with = function)` hook. Event views implement `PinaValidate` and
/// generated read/initialize helpers validate automatically.
///
/// Add `migrations` to put the version envelope after the discriminator.
/// Events are versioned, not migrated: the program only emits the current
/// version, and generated clients decode every historical version recorded in
/// the migration manifest with that version's own schema.
///
/// # Example
///
/// ```ignore
/// #[event(discriminator = EventType::Initialized)]
/// struct InitializedEvent {
///     authority: Address,
/// }
/// ```
#[proc_macro_attribute]
pub fn event(args: TokenStream, input: TokenStream) -> TokenStream {
	event::expand(args.into(), input.into()).into()
}

/// Maps a custom error enum to `ProgramError::Custom`.
///
/// The enum uses `repr(u32)` and is non-exhaustive unless the `final`
/// argument is present.
///
/// # Reserved codes
///
/// <!-- {=pinaReservedErrorRange|trim|linePrefix:"/// ":true} -->
/// Pina reserves the custom error codes `0xFFFF_0000..=0xFFFF_FFFF` for its framework errors (`PinaProgramError`), so a client can always tell a program's own error from a framework one. Every `#[error]` variant must use a discriminant below `0xFFFF_0000` (`pina::RESERVED_ERROR_CODE_START`). The macro checks each explicit and implicit discriminant at compile time and rejects a variant in the reserved range; the check emits no code, so it costs no compute units and does not change program size.<!-- {/pinaReservedErrorRange} -->
///
/// # Example
///
/// ```ignore
/// #[error]
/// enum ProgramError {
///     InvalidAuthority = 6000,
/// }
/// ```
#[proc_macro_attribute]
pub fn error(args: TokenStream, input: TokenStream) -> TokenStream {
	error::expand(args.into(), input.into()).into()
}

/// Defines a reusable, fixed-size `PinaPod` struct or unit enum that can be
/// embedded inside `#[account]`, `#[instruction]`, `#[event]`, or other
/// `#[pod]` schemas.
///
/// `#[pod]` enforces Pina's closed zero-copy grammar, resolves crate-local
/// `const` capacities, generates the alignment-1 zero-copy companion (`*Zc`),
/// and marks the type as audited for nesting inside Pina schemas.
///
/// For named-field structs, `#[pod]` also generates `From<T> for TZc`, so
/// native struct values work directly with `.into()` and compact patch
/// builders (including `Option<T>` and `[T; N]`).
///
/// For unit enums, every variant must carry an explicit non-negative integer
/// discriminant. `#[repr(...)]` defaults to `u8` and may be set to `u8`,
/// `u16`, `u32`, or `u64`. Use contiguous zero-based discriminants (`0, 1, 2,
/// ...`) when generating JavaScript Codama clients.
///
/// # Example
///
/// ```ignore
/// #[pod]
/// pub enum OrderSide {
///     Bid = 0,
///     Ask = 1,
/// }
///
/// #[pod]
/// pub struct FeeConfig {
///     pub maker_bps: u16,
///     pub taker_bps: u16,
///     pub side: OrderSide,
/// }
///
/// #[account(discriminator = AccountType::Market)]
/// pub struct Market {
///     pub authority: Address,
///     pub fees: FeeConfig,
/// }
/// ```
#[proc_macro_attribute]
pub fn pod(args: TokenStream, input: TokenStream) -> TokenStream {
	pod::expand(args.into(), input.into()).into()
}
