//! # pina
//!
//! <!-- {=cratePinaOverview|trim|linePrefix:"//! ":true} -->
//! `pina` is a `no_std`, allocation-free Solana smart contract framework built on `pinocchio` and `pinapod`. It provides discriminator-first zero-copy account, instruction, and event layouts, `!Copy` capability handles (`ReadonlyAccount`, `WritableAccount`, `SignerAccount`, `WritableSignerAccount`, `ReadonlyAccounts`, `WritableAccounts`), composable validation chains, borrow-guarded typed account loaders, default-zeroing `close_with_recipient` / `close_account_typed` helpers, typed CPI builders, framework-managed ABI migrations, top-level-by-default `InstructionsView` introspection, and opt-in typestate token (`TokenProgramHandle` + Token-2022 extension policies), validation, Ed25519, SHA-512, and post-quantum verification modules.<!-- {/cratePinaOverview} -->
//!
//! ## Crate features
//!
//! <!-- {=pinaFeatureFlags|linePrefix:"//! ":true} -->
//!
//!
//! | Feature                        | Default | Description                                                                          |
//! | ------------------------------ | ------- | ------------------------------------------------------------------------------------ |
//! | `derive`                       | Yes     | Enables proc macros (`#[pod]`, `#[account]`, `#[instruction]`, `#[event]`, `#[pda]`, etc.) |
//! | `logs`                         | Yes     | Enables static, allocation-free on-chain logging via `solana-program-log`            |
//! | `verbose-logs`                 | No      | Adds formatted diagnostics and `file:line:column` caller locations (implies `logs`)  |
//! | `alloc`                        | No      | Enables the heap allocator and `nostd_entrypoint_alloc!`                             |
//! | `compact`                      | No      | Enables compact schemas, checked loaders, and typed patch APIs (implies `derive`)    |
//! | `floats`                       | No      | Enables IEEE-754 `f32`/`f64` schema fields via `PodF32`/`PodF64` (implies `derive`)  |
//! | `fixed`                        | No      | Enables fixed-point `FixedI*`/`FixedU*` schema fields via `pina::fixed` (`derive`)   |
//! | `validation`                   | No      | Enables declarative, allocation-free `#[pina(validate(...))]` rules (`derive`)       |
//! | `token`                        | No      | Enables SPL Token, Token-2022, and Associated Token Account helpers                  |
//! | `memo`                         | No      | Enables SPL Memo program CPI helpers via `pina::memo`                                |
//! | `account-resize`               | No      | Enables account reallocation, compact resize builders, and the `Migrate` route       |
//! | `create-account-allow-prefund` | No      | Uses a single-CPI PDA creation sequence requiring SIMD-0312                          |
//! | `const-rent`                   | No      | Exposes `default_rent()` and `minimum_balance_const()` using fixed compile-time rent constants |
//! | `sha512`                       | No      | Enables native SHA-512 hashing via `pina::sha512` (`sol_sha512`, SIMD-0512)                    |
//! | `ed25519`                      | No      | Enables strict in-program Ed25519 verification via `pina::ed25519` (implies `sha512`)           |
//! | `quantum`                      | No      | Enables `pina::quantum` post-quantum identity, staging, and `Keccak-f[1600]`                   |
//! | `quantum-winternitz`           | No      | Enables `WinternitzVerifier` (DKKW25 one-time signatures, implies `quantum`)                   |
//! | `quantum-xmss`                 | No      | Enables `XmssVerifier` (256-leaf stateful XMSS signatures, implies `quantum`)                  |
//! | `quantum-falcon`               | No      | Enables `Falcon512Verifier` and `Falcon512PreparedVerifier` (implies `quantum`)                |
//! | `quantum-mldsa`                | No      | Enables `MlDsa44Verifier` and `MlDsa44PreparedVerifier` (implies `quantum`)                    |
//! <!-- {/pinaFeatureFlags} -->

#![no_std]
// Kani injects `feature(register_tool)` while compiling proof harnesses.
#![cfg_attr(kani, allow(unstable_features))]
// CU optimization for on-chain programs; inline_always ensures discriminator
// reads compile to a single load instruction in BPF bytecode.
#![allow(clippy::inline_always)]

mod cpi;
#[cfg(feature = "ed25519")]
pub mod ed25519;
#[cfg(all(feature = "ed25519", any(target_os = "solana", target_arch = "bpf")))]
mod ed25519_sbf;
// The `entry` functions are public so the entrypoint macros can reach them
// from the program crate; the module itself is not part of the API.
mod entry;
mod error;
mod event;
mod handles;
mod impls;
pub mod introspection;
mod migration;
mod pda;
#[cfg(any(target_os = "solana", target_arch = "bpf"))]
mod pda_sbf;
mod pod;
#[cfg(feature = "quantum")]
pub mod quantum;
#[cfg(feature = "sha512")]
pub mod sha512;
#[cfg(all(feature = "sha512", any(target_os = "solana", target_arch = "bpf")))]
mod sha512_sbf;
#[cfg(feature = "token")]
pub mod token;
#[cfg(feature = "token")]
pub mod token_2022;
mod traits;
pub mod transaction;
mod utils;
#[cfg(kani)]
mod verification;

#[doc(hidden)]
pub use entry::__dispatch_direct_table;
#[doc(hidden)]
pub use entry::__dispatch_entrypoint;
#[doc(hidden)]
pub use entry::__dispatch_entrypoint_direct;
#[doc(hidden)]
pub use entry::__dispatch_legacy_table;
#[doc(hidden)]
pub use entry::__dispatch_slice_table;
#[doc(hidden)]
pub use entry::__error_to_u64;
#[doc(hidden)]
pub use entry::__error_to_u64_for;
#[doc(hidden)]
pub use entry::__lookup_contiguous_route;
#[doc(hidden)]
pub use entry::__lookup_dense_route;
#[doc(hidden)]
pub use entry::__lookup_sparse_sorted_route;
#[doc(hidden)]
pub use entry::__lookup_sparse_unsorted_route;
#[doc(hidden)]
pub use entry::__process_entrypoint;
#[doc(hidden)]
pub use entry::__process_entrypoint_direct;
#[doc(hidden)]
pub use entry::__result_to_u64;
#[doc(hidden)]
pub use entry::__result_to_u64_outlined;
#[doc(hidden)]
pub use entry::__table_has_compact;
#[doc(hidden)]
pub use entry::__table_has_signer;
#[doc(hidden)]
pub use entry::__table_route_desc;
#[doc(hidden)]
pub use entry::DirectEntrypointInput;
#[doc(hidden)]
pub use entry::DirectMigrateInput;
#[doc(hidden)]
pub use entry::DirectRouteDesc;
#[doc(hidden)]
pub use entry::EntrypointInput;
#[doc(hidden)]
pub use entry::PrecheckedRouteAccounts;
#[doc(hidden)]
pub use entry::ROUTE_BOUNDED;
#[doc(hidden)]
pub use entry::ROUTE_EXACT;
#[doc(hidden)]
pub use entry::ROUTE_FLAG_COMPACT_ALIAS;
#[doc(hidden)]
pub use entry::ROUTE_FLAG_PRECHECK_MUT;
#[doc(hidden)]
pub use entry::ROUTE_FLAG_PRECHECK_SIGNER;
#[doc(hidden)]
pub use entry::ROUTE_FLAG_REM_DISTINCT;
#[doc(hidden)]
pub use entry::ROUTE_INVALID;
#[doc(hidden)]
pub use entry::ROUTE_NO_REMAINING_MUT;
#[doc(hidden)]
pub use entry::ROUTE_UNBOUNDED;
#[doc(hidden)]
pub use entry::ResolvedDirectInput;
#[doc(hidden)]
pub use entry::RouteAccounts;
#[doc(hidden)]
pub use entry::TableDispatchContext;
#[doc(hidden)]
pub use entry::TableRouteHandler;
#[doc(hidden)]
pub use impls::__is_same_account;
#[doc(hidden)]
pub use impls::__load_account_inlined;
#[doc(hidden)]
pub use impls::__load_account_mut_inlined;
#[doc(hidden)]
pub use impls::__load_pda_inlined;
#[doc(hidden)]
pub use impls::__load_pda_mut_inlined;
/// Re-export all proc macros from `pina_macros` when the `derive` feature is
/// enabled.
#[cfg(feature = "derive")]
pub use pina_macros::*;
/// Re-export of the [`pinapod`] crate for advanced direct use.
///
/// Pina's audited zero-copy contract is the closed field grammar enforced by
/// [`account`], [`instruction`], and [`macro@event`]. Direct `PinaPod` derives and
/// manual trait implementations are outside that contract and must uphold
/// `PinaPod`'s complete safety invariants themselves.
pub use pinapod;
/// Derives a validated zero-copy companion for a native schema.
pub use pinapod::PinaPod;
/// Zero-copy access for compact (variable-length) types.
#[cfg(feature = "compact")]
pub use pinapod::PinaPodCompact;
/// Error type for `PinaPod` validation failures.
pub use pinapod::PinaPodError;
/// Zero-copy access for fixed-size types.
pub use pinapod::PinaPodFixed;
/// Atomic update contract implemented by generated compact patches.
#[cfg(feature = "compact")]
pub use pinapod::PinaPodPatch;
/// Fixed-capacity UTF-8 string schema used by `PinaPod` derives.
pub use pinapod::String;
/// Bounded vector schema used by fixed and compact `PinaPod` derives.
pub use pinapod::Vec;
/// Marker trait for types that can be safely cast from any byte pattern.
pub use pinapod::ZcElem;
/// Maps a native Rust type to its pod (zero-copy) companion and byte size.
pub use pinapod::ZcField;
/// Validation trait for stored (pod) types.
pub use pinapod::ZcValidate;
/// Re-export of the [`fixed`] crate behind the `fixed` feature, forwarded
/// from `pinapod`'s own re-export.
///
/// Pina carries no `fixed` requirement of its own: the crate a fixed-point
/// schema names is always the one `pinapod` implements `ZcField` for, so
/// there is no second pin to keep in step with.
#[cfg(feature = "fixed")]
pub use pinapod::fixed;
/// Alignment-one storage for an IEEE-754 `f32` schema field.
///
/// A schema declares `f32`; Pina maps it to this pod so the field is stored
/// as its little-endian bit pattern, and the generated accessors still take
/// and return the native float.
#[cfg(feature = "floats")]
pub use pinapod::pod::PodF32;
/// Alignment-one storage for an IEEE-754 `f64` schema field.
///
/// A schema declares `f64`; Pina maps it to this pod so the field is stored
/// as its little-endian bit pattern, and the generated accessors still take
/// and return the native float.
#[cfg(feature = "floats")]
pub use pinapod::pod::PodF64;
/// Re-export of the [`pinocchio`] crate for low-level Solana program
/// primitives.
pub use pinocchio;
/// A Solana account as seen by the runtime during instruction execution.
pub use pinocchio::AccountView;
/// A 32-byte Solana public key / address.
pub use pinocchio::Address;
/// The result type returned by Solana program entrypoints and instruction
/// handlers.
pub use pinocchio::ProgramResult;
/// An immutable borrow guard for account-backed data.
pub use pinocchio::account::Ref;
/// A mutable borrow guard for account-backed data.
pub use pinocchio::account::RefMut;
/// Number of bytes in a Solana address (32).
pub use pinocchio::address::ADDRESS_BYTES;
/// Maximum length in bytes of a single PDA seed.
pub use pinocchio::address::MAX_SEED_LEN;
/// Maximum number of seeds allowed when deriving a PDA.
pub use pinocchio::address::MAX_SEEDS;
/// A single seed byte slice used in PDA signing.
pub use pinocchio::cpi::Seed;
/// A set of seeds that identifies a PDA signer for CPI calls.
pub use pinocchio::cpi::Signer;
/// The Solana program entrypoint attribute.
pub use pinocchio::entrypoint;
/// Error type returned by Solana programs.
pub use pinocchio::error::ProgramError;
/// An account reference passed as part of an instruction.
pub use pinocchio::instruction::InstructionAccount;
/// A view of a cross-program invocation instruction.
pub use pinocchio::instruction::InstructionView;
/// Macro for declaring a Solana program entrypoint.
pub use pinocchio::program_entrypoint;
/// Solana sysvar access utilities.
pub use pinocchio::sysvars;
/// Re-export of `pinocchio_associated_token_account` for ATA operations.
#[cfg(feature = "token")]
pub use pinocchio_associated_token_account as associated_token_account;
/// Re-export of `pinocchio_memo` for memo program helpers.
#[cfg(feature = "memo")]
pub use pinocchio_memo as memo;
/// Re-export of `pinocchio_system` for system program CPI helpers.
pub use pinocchio_system as system;
/// `PinaPod`'s alignment-one storage primitives (`PodBool`, `PodU16`,
/// `PodU64`, etc.). Prefer native field types in schemas; the `PinaPod`
/// derive selects these representation types for the generated `*Zc` view.
pub use pod::*;
/// Macro for creating a compile-time [`Address`] from a base-58 string
/// literal.
pub use solana_address::address;
/// Macro for declaring a program ID constant with associated `ID` and `id()`
/// items.
pub use solana_address::declare_id;
/// Re-export of `solana_program_log` for on-chain logging utilities.
#[cfg(feature = "logs")]
pub use solana_program_log;
/// A logger instance for formatting on-chain log messages.
#[cfg(feature = "logs")]
pub use solana_program_log::Logger;
/// Logs the current compute unit usage to the Solana runtime.
#[cfg(feature = "logs")]
pub use solana_program_log::log_cu_usage;

/// CPI helpers for account creation, PDA allocation, and account closure.
pub use crate::cpi::*;
/// Built-in framework error types.
pub use crate::error::*;
/// On-chain event emission to the transaction log.
pub use crate::event::*;
/// Zero-cost, `!Copy` account capability handles for compile-time privilege
/// enforcement.
pub use crate::handles::*;
/// Version envelopes and generated account-migration runtime contracts.
pub use crate::migration::*;
/// PDA (Program Derived Address) derivation and verification functions.
pub use crate::pda::*;
/// Core traits for account validation, deserialization, and instruction
/// processing.
pub use crate::traits::*;
/// Utility functions for instruction parsing, assertions, and token address
/// derivation.
pub use crate::utils::*;

/// Static replacement message for formatted diagnostics when `verbose-logs`
/// is disabled.
///
/// Keeps the failure path identical across feature sets without linking
/// `core::fmt`.
pub const DETAIL_POINTER_MESSAGE: &str =
	"pina: operation failed; enable the `verbose-logs` feature for details";

/// Whether formatted diagnostics are compiled in.
///
/// Exported macros read this constant instead of testing
/// `cfg(feature = "verbose-logs")` themselves, because a `cfg` written inside
/// an exported macro is evaluated against the *calling* crate's features. The
/// caller usually does not declare `verbose-logs`, which would make the
/// condition fail to compile rather than simply evaluate to `false`.
#[cfg(feature = "verbose-logs")]
pub const VERBOSE_LOGS_ENABLED: bool = true;

/// See [`VERBOSE_LOGS_ENABLED`] for why this is a constant.
#[cfg(not(feature = "verbose-logs"))]
pub const VERBOSE_LOGS_ENABLED: bool = false;

/// Declares the legacy record-walking `entrypoint` symbol for
/// [`nostd_entrypoint_legacy!`] and [`nostd_entrypoint_alloc_legacy!`]. Not
/// part of the API.
#[doc(hidden)]
#[macro_export]
macro_rules! __program_entrypoint {
	($process_instruction:expr, $maximum:expr) => {
		/// Program entrypoint.
		#[unsafe(no_mangle)]
		pub unsafe extern "C" fn entrypoint(input: *mut u8) -> u64 {
			// SAFETY: the SVM loader calls `entrypoint` with its program input
			// buffer, which stays valid for the whole instruction. The capacity is
			// braced so a path such as `Enum::ENTRYPOINT_ACCOUNT_CAPACITY` is a
			// valid const generic argument.
			unsafe { $crate::__process_entrypoint::<{ $maximum }>(input, $process_instruction) }
		}
	};
}

/// Declares the SIMD-0449 direct-pointer `entrypoint` symbol for
/// [`nostd_entrypoint!`] and [`nostd_entrypoint_alloc!`]. Not part of the API.
#[doc(hidden)]
#[macro_export]
macro_rules! __program_entrypoint_direct {
	($process_instruction:expr) => {
		/// Program entrypoint.
		#[unsafe(no_mangle)]
		pub unsafe extern "C" fn entrypoint(input: *mut u8, instruction_data: *mut u8) -> u64 {
			// SAFETY: the SVM loader calls `entrypoint` with its program input
			// buffer (`r1`) and, since SIMD-0321 + SIMD-0449, the instruction
			// data pointer (`r2`) followed by the program ID and the aligned
			// account-pointer slice, all valid for the whole instruction.
			unsafe {
				$crate::__process_entrypoint_direct(input, instruction_data, $process_instruction)
			}
		}
	};
}

/// Sets up a `no_std` Solana program entrypoint using SIMD-0449 direct account
/// pointers.
///
/// This macro wires up the BPF entrypoint, disables the default allocator, and
/// installs a minimal panic handler. The entrypoint receives the `r2`
/// instruction-data pointer (SIMD-0321) and builds `&mut [AccountView]`
/// directly from the runtime's trailing account-pointer table (SIMD-0449)
/// without walking account records or reserving a stack array, converting any
/// returned `ProgramError` to its status code compactly inline. The entry
/// function receives:
///
/// ```ignore
/// fn process_instruction(
///     program_id: &Address,
///     accounts: &mut [AccountView],
///     data: &[u8],
/// ) -> ProgramResult
/// ```
///
/// Usage:
///
/// ```ignore
/// nostd_entrypoint!(process_instruction);
/// ```
///
/// A two-argument form `nostd_entrypoint!(process_instruction, MAX_ACCOUNTS)`
/// is accepted for source compatibility with pre-SIMD-0449 code, but the bound
/// is ignored because no stack array is allocated.
///
/// The allocator is denied rather than merely unused, so code that reaches for
/// `alloc` still links but aborts at runtime the moment it allocates. Programs
/// that need the heap opt in with the `alloc` feature and use
/// [`nostd_entrypoint_alloc!`], which is identical apart from the global
/// allocator it installs.
///
/// # Runtime requirement
///
/// Requires **SIMD-0321** and **SIMD-0449**
/// (`ptr9umikaeAS7ZBBp2fsfRhie16F1V2jCKA2y6gXNAK`) to be active on the target
/// runtime (active on Solana mainnet-beta since epoch 1102, devnet since epoch
/// 1099, testnet since epoch 981, Mollusk 0.16.4+, and Surfpool when started
/// with `--feature ptr9umikaeAS7ZBBp2fsfRhie16F1V2jCKA2y6gXNAK`, which
/// `pina_test` and `pina dev` enable automatically). Programs that must deploy
/// to older clusters without SIMD-0449 can opt into the legacy record-walking
/// fallback [`nostd_entrypoint_legacy!`].
#[macro_export]
macro_rules! nostd_entrypoint {
	($process_instruction:expr) => {
		$crate::__program_entrypoint_direct!($process_instruction);
		$crate::pinocchio::no_allocator!();
		$crate::pinocchio::nostd_panic_handler!();
	};
	($process_instruction:expr, $maximum:expr) => {
		const _: usize = $maximum;
		$crate::nostd_entrypoint!($process_instruction);
	};
}

/// Legacy pre-SIMD-0449 fallback for [`nostd_entrypoint!`].
///
/// Deserializes accounts by walking the loader's serialized account records
/// into a stack-allocated `[MaybeUninit<AccountView>; MAX_ACCOUNTS]` array,
/// requiring neither SIMD-0321 nor SIMD-0449. Prefer [`nostd_entrypoint!`]
/// unless deploying to a validator or cluster where SIMD-0449
/// (`ptr9umikaeAS7ZBBp2fsfRhie16F1V2jCKA2y6gXNAK`) is not active.
///
/// An optional second argument sizes the entrypoint's account array
/// (defaults to `pinocchio::MAX_TX_ACCOUNTS`). The loader skips accounts beyond
/// the array instead of rejecting them, so a smaller array hides extra
/// accounts from `finish_exact` unless it keeps a spare slot. Programs routed
/// by `#[discriminator(entrypoint)]` get that bound, spare slot included, as
/// the generated `ENTRYPOINT_ACCOUNT_CAPACITY`:
///
/// ```ignore
/// nostd_entrypoint_legacy!(
///     CounterInstruction::process_instruction,
///     CounterInstruction::ENTRYPOINT_ACCOUNT_CAPACITY
/// );
/// ```
#[macro_export]
macro_rules! nostd_entrypoint_legacy {
	($process_instruction:expr) => {
		$crate::nostd_entrypoint_legacy!($process_instruction, $crate::pinocchio::MAX_TX_ACCOUNTS);
	};
	($process_instruction:expr, $maximum:expr) => {
		$crate::__program_entrypoint!($process_instruction, $maximum);
		$crate::pinocchio::no_allocator!();
		$crate::pinocchio::nostd_panic_handler!();
	};
}

/// Sets up a `no_std` dispatch-first Solana program entrypoint using SIMD-0449
/// direct account pointers.
///
/// Takes the `#[discriminator(entrypoint)]` enum that routes the program. The
/// entrypoint reads the instruction data through the `r2` pointer (SIMD-0321),
/// validates the program ID and discriminator before touching accounts, then
/// slices the routed struct's accounts directly from the runtime's trailing
/// account-pointer table (SIMD-0449) with zero stack array and zero record
/// walking. Duplicate-account safety is proved in linear time via strict
/// pointer-address monotonicity with an exact pairwise fallback.
///
/// ```ignore
/// dispatch_entrypoint!(CounterInstruction);
/// ```
///
/// Every check the routed accounts struct and handler make still runs. Account
/// counts take precedence over per-account checks, where [`nostd_entrypoint!`]
/// can report an earlier field's failure first: an instruction with more
/// accounts than its struct reads fails with `TooManyAccountKeys`, and one with
/// fewer than a fixed-length struct reads fails with `NotEnoughAccountKeys`.
///
/// # Runtime requirement
///
/// Requires **SIMD-0321** and **SIMD-0449**
/// (`ptr9umikaeAS7ZBBp2fsfRhie16F1V2jCKA2y6gXNAK`) to be active on the target
/// runtime. Programs targeting clusters without SIMD-0449 can use the legacy
/// record-walking fallback [`dispatch_entrypoint_legacy!`]. Like
/// [`nostd_entrypoint!`], this denies the allocator and installs a minimal
/// panic handler.
#[macro_export]
macro_rules! dispatch_entrypoint {
	($instruction:ty) => {
		/// Program entrypoint.
		#[unsafe(no_mangle)]
		pub unsafe extern "C" fn entrypoint(input: *mut u8, instruction_data: *mut u8) -> u64 {
			// SAFETY: the SVM loader calls `entrypoint` with its program input
			// buffer (`r1`) and, since SIMD-0321 + SIMD-0449, the instruction
			// data pointer (`r2`) followed by the program ID and the aligned
			// account-pointer slice, all valid for the whole instruction.
			unsafe {
				$crate::__dispatch_entrypoint_direct(
					input,
					instruction_data,
					<$instruction>::__dispatch_direct,
				)
			}
		}
		$crate::pinocchio::no_allocator!();
		$crate::pinocchio::nostd_panic_handler!();
	};
}

/// Legacy pre-SIMD-0449 fallback for [`dispatch_entrypoint!`].
///
/// Reads the instruction data via SIMD-0321 (`r2`), validates the program ID
/// and discriminator first, and walks only the routed struct's serialized
/// account records into a stack array without relying on SIMD-0449's trailing
/// pointer table. Prefer [`dispatch_entrypoint!`] unless targeting a runtime
/// where SIMD-0449 (`ptr9umikaeAS7ZBBp2fsfRhie16F1V2jCKA2y6gXNAK`) is inactive.
///
/// ```ignore
/// dispatch_entrypoint_legacy!(CounterInstruction);
/// ```
#[macro_export]
macro_rules! dispatch_entrypoint_legacy {
	($instruction:ty) => {
		/// Program entrypoint.
		#[unsafe(no_mangle)]
		pub unsafe extern "C" fn entrypoint(input: *mut u8, instruction_data: *const u8) -> u64 {
			// SAFETY: the SVM loader calls `entrypoint` with its program input
			// buffer and, since SIMD-0321, the instruction data pointer, both
			// valid for the whole instruction.
			unsafe {
				$crate::__dispatch_entrypoint(input, instruction_data, <$instruction>::__dispatch)
			}
		}
		$crate::pinocchio::no_allocator!();
		$crate::pinocchio::nostd_panic_handler!();
	};
}

/// Sets up a `no_std` Solana program entrypoint with a heap allocator using
/// SIMD-0449 direct account pointers.
///
/// This is [`nostd_entrypoint!`] with one difference: it installs
/// `pinocchio::default_allocator!` — a `BumpAllocator` over the runtime's heap
/// region — instead of `no_allocator!`, so `Box`, `Vec`, and the rest of
/// `alloc` work. Everything else is unchanged, and the entry function keeps
/// the same signature:
///
/// ```ignore
/// fn process_instruction(
///     program_id: &Address,
///     accounts: &mut [AccountView],
///     data: &[u8],
/// ) -> ProgramResult
/// ```
///
/// Requires Pina's `alloc` feature, which forwards `alloc` to pinocchio and is
/// off by default; without it the macro fails to compile with a symbol naming
/// the feature to enable. Opt in only when the program needs the heap:
/// [`nostd_entrypoint!`] is the default for every other program. A
/// heap-allocating crate enables the feature and declares the standard
/// allocator itself:
///
/// ```ignore
/// extern crate alloc;
///
/// use alloc::boxed::Box;
///
/// nostd_entrypoint_alloc!(process_instruction);
/// ```
///
/// A two-argument form `nostd_entrypoint_alloc!(process_instruction, MAX)` is
/// accepted for source compatibility; the bound is unused because no stack
/// array is allocated. Programs targeting pre-SIMD-0449 runtimes can use
/// [`nostd_entrypoint_alloc_legacy!`].
///
/// # Costs of opting in
///
/// These are the failure modes that `no_allocator!` makes impossible, and they
/// are the reason this is opt-in rather than the default:
///
/// | Cost | Detail |
/// | --- | --- |
/// | Heap budget | The runtime grants a 32 KiB region by default, charged at 0 CU. A program that needs more requires the caller to send `ComputeBudgetInstruction::request_heap_frame`: the request must be a multiple of 1024 and at most 256 KiB, and each additional 32 KiB page costs 8 CU (`DEFAULT_HEAP_COST`). The allocator keeps its current position in the first word of that region, so the usable bytes are the granted frame minus one `usize`; a program that requests a frame sized for exactly its payload still aborts. |
/// | Monotonic allocator | `BumpAllocator` only moves a pointer forward. Its `dealloc` is a no-op, so memory is never reclaimed within a transaction and a loop that allocates grows the heap for the whole instruction. |
/// | Allocation failure aborts | An exhausted heap returns a null pointer, which `alloc` turns into an abort — not a `ProgramError`. Size the request against the worst case; there is no recoverable out-of-memory path. |
/// | Client-side dependency | A program that needs more than 32 KiB shifts a runtime requirement onto every caller. Only the transaction that sends the heap-frame request gets the larger region, so a caller that forgets it fails at runtime while the same instruction succeeds elsewhere. |
/// | Transaction-scoped | The heap is not persistent storage: nothing a program allocates is visible to another transaction, so anything that must outlive the instruction belongs in account data. |
///
/// The heap is a transaction-scoped arena, not a general-purpose allocator:
/// prefer the zero-copy account types for anything stored in an account and
/// reserve the heap for transient work that outgrows the stack.
#[macro_export]
macro_rules! nostd_entrypoint_alloc {
	($process_instruction:expr) => {
		// The allocator macro only exists when pinocchio's `alloc` feature is
		// on, which the Pina `alloc` feature forwards. Referencing the marker
		// first makes a missing feature an unresolved symbol that names the
		// remedy, instead of an error about `default_allocator!`.
		const _: () = $crate::ALLOC_FEATURE_REQUIRED_FOR_HEAP_ENTRYPOINT;
		$crate::__program_entrypoint_direct!($process_instruction);
		$crate::pinocchio::default_allocator!();
		$crate::pinocchio::nostd_panic_handler!();
	};
	($process_instruction:expr, $maximum:expr) => {
		const _: usize = $maximum;
		$crate::nostd_entrypoint_alloc!($process_instruction);
	};
}

/// Legacy pre-SIMD-0449 fallback for [`nostd_entrypoint_alloc!`].
///
/// Combines [`nostd_entrypoint_legacy!`] with `pinocchio::default_allocator!`
/// (requiring Pina's `alloc` feature) for runtimes where SIMD-0449
/// (`ptr9umikaeAS7ZBBp2fsfRhie16F1V2jCKA2y6gXNAK`) is inactive.
///
/// ```ignore
/// nostd_entrypoint_alloc_legacy!(process_instruction);
/// ```
#[macro_export]
macro_rules! nostd_entrypoint_alloc_legacy {
	($process_instruction:expr) => {
		$crate::nostd_entrypoint_alloc_legacy!(
			$process_instruction,
			$crate::pinocchio::MAX_TX_ACCOUNTS
		);
	};
	($process_instruction:expr, $maximum:expr) => {
		const _: () = $crate::ALLOC_FEATURE_REQUIRED_FOR_HEAP_ENTRYPOINT;
		$crate::__program_entrypoint!($process_instruction, $maximum);
		$crate::pinocchio::default_allocator!();
		$crate::pinocchio::nostd_panic_handler!();
	};
}

/// Capability marker for [`nostd_entrypoint_alloc!`].
///
/// Deliberately named after the remedy: the macro emits a reference to it, so
/// a program that calls the macro without enabling the `alloc` feature fails
/// to resolve a symbol that spells out the feature to enable. The macro cannot
/// work without pinocchio's allocator, and the feature is the only switch for
/// it, so this constant is the macro's compile-time dependency declaration.
#[cfg(feature = "alloc")]
pub const ALLOC_FEATURE_REQUIRED_FOR_HEAP_ENTRYPOINT: () = ();

/// Logs a failure message with optional formatted detail.
///
/// The static `message` is always logged. The formatted `detail` is logged
/// only with the `verbose-logs` feature, so the default build keeps a
/// descriptive failure trail without linking `core::fmt`.
///
/// ```ignore
/// log_failure!("address is missing a required signature", "address: {}", addr);
/// ```
///
/// When the `logs` feature is disabled this is a no-op.
#[cfg(all(feature = "logs", feature = "verbose-logs"))]
#[macro_export]
macro_rules! log_failure {
	($message:literal) => {{
		$crate::solana_program_log::logger::log_message($message.as_bytes());
	}};
	($message:literal, $($arg:tt)*) => {{
		$crate::solana_program_log::logger::log_message($message.as_bytes());
		$crate::solana_program_log::log!($($arg)*);
	}};
}

/// Logs the static failure message when `logs` is enabled without
/// `verbose-logs`, evaluating any formatted detail arguments without linking
/// `core::fmt`.
#[cfg(all(feature = "logs", not(feature = "verbose-logs")))]
#[macro_export]
macro_rules! log_failure {
	($message:literal) => {{
		$crate::solana_program_log::logger::log_message($message.as_bytes());
	}};
	($message:literal, $($arg:tt)*) => {{
		$crate::solana_program_log::logger::log_message($message.as_bytes());
		let _ = ($($arg)*);
	}};
}

/// No-op variant of [`log_failure!`] when `logs` is disabled.
///
/// Arguments are still evaluated so call sites keep identical semantics.
#[cfg(not(feature = "logs"))]
#[macro_export]
macro_rules! log_failure {
	($($arg:tt)*) => {{
		let _ = ($($arg)*);
	}};
}

/// Logs a message to the Solana runtime.
///
/// Supports two forms:
/// - `log!("simple string literal")` — works in all crates
/// - `log!("format: {}", value)` — format-arg form, requires `verbose-logs`
///
/// # Limitations
///
/// The format-arg form (`log!("format: {}", value)`) only works inside pina
/// and crates that depend on `solana-program-log` directly, because the
/// proc macro generates absolute paths to `solana_program_log::log!`.
/// Crates that only re-export pina without their own `solana-program-log`
/// dependency will fail to resolve the macro path for the format arm.
///
/// Without the `verbose-logs` feature the format-arg form logs a static
/// message instead. Formatting pulls in `core::fmt`, which is the largest
/// avoidable contributor to deployed program size; use [`log_verbose!`] for
/// messages that are worth that cost in production builds.
///
/// When the `logs` feature is disabled this is a no-op that compiles to
/// nothing.
#[cfg(feature = "logs")]
#[macro_export]
macro_rules! log {
	($msg:literal) => {
		$crate::solana_program_log::logger::log_message($msg.as_bytes())
	};
	// Without `verbose-logs` the format arm logs a static message so
	// `core::fmt` is not linked. Arguments are still evaluated so call sites
	// keep identical semantics and bindings stay used in every feature
	// configuration.
	($($arg:tt)*) => {{
		if $crate::VERBOSE_LOGS_ENABLED {
			$crate::solana_program_log::log!($($arg)*);
		} else {
			let _ = ($($arg)*);
			$crate::solana_program_log::logger::log_message(
				$crate::DETAIL_POINTER_MESSAGE.as_bytes(),
			);
		}
	}};
}

/// Logs a formatted message. Always formats, even without `verbose-logs`.
///
/// Use for developer-facing messages that are worth linking `core::fmt`.
/// Prefer [`log!`] on failure paths inside deployed programs.
///
/// [`crate::assert`] is the one framework failure path that does *not*
/// use this macro in default builds: it writes its raw message straight to
/// the log instead of building a formatted one, so a program that only calls
/// `assert` keeps its failure diagnostics on the cheaper path.
#[cfg(feature = "verbose-logs")]
#[macro_export]
macro_rules! log_verbose {
	($($arg:tt)*) => {
		$crate::solana_program_log::log!($($arg)*);
	};
}

/// Logs a formatted message even when `verbose-logs` is disabled.
///
/// The contract is "always formats", so this arm deliberately keeps the
/// formatted log rather than becoming a no-op: a call site that chose
/// [`log_verbose!`] over [`log!`] wants the message in every build and pays
/// for `core::fmt` in every build. Arguments are evaluated either way so call
/// sites keep identical semantics.
///
/// When the `logs` feature is off there is no logger to write to, and the
/// macro becomes a no-op that still evaluates its arguments.
#[cfg(all(not(feature = "verbose-logs"), feature = "logs"))]
#[macro_export]
macro_rules! log_verbose {
	($($arg:tt)*) => {
		$crate::solana_program_log::log!($($arg)*);
	};
}

/// No-op variant used when logging is compiled out entirely.
#[cfg(not(feature = "logs"))]
#[macro_export]
macro_rules! log_verbose {
	($($arg:tt)*) => {{
		let _ = ($($arg)*);
	}};
}

/// No-op variant used when logging is compiled out entirely.
#[cfg(not(feature = "logs"))]
#[macro_export]
macro_rules! log {
	($($arg:tt)*) => {{
		let _ = ($($arg)*);
	}};
}

/// Re-exports commonly used traits and helpers for instruction modules.
///
/// `use pina::prelude::*;` is the recommended import style inside on-chain
/// modules that want validation traits without long import lists.
pub mod prelude {
	#[cfg(feature = "logs")]
	pub use solana_program_log::Logger;

	pub use crate::traits::*;
}
