use codama_nodes::ProgramNode;

use super::helpers::canonical_pubkey;
use super::helpers::program_id_const_name;
use crate::error::Result;

pub(crate) fn render_root_mod(
	program: &ProgramNode,
	has_public_types: bool,
	has_compute_budget: bool,
) -> String {
	let mut lines = Vec::new();

	if !program.accounts.is_empty() {
		lines.push("pub mod accounts;".to_string());
	}
	if has_compute_budget {
		lines.push("pub mod compute_budget;".to_string());
	}
	if !program.errors.is_empty() {
		lines.push("pub mod errors;".to_string());
	}
	if !program.events.is_empty() {
		lines.push("pub mod events;".to_string());
	}
	if !program.instructions.is_empty() {
		lines.push("pub mod instructions;".to_string());
	}
	lines.push("pub mod programs;".to_string());
	if has_public_types {
		lines.push("pub mod types;".to_string());
	}
	lines.push(String::new());
	if has_compute_budget {
		lines.push("pub use compute_budget::V1TransactionBudget;".to_string());
		lines.push("pub use compute_budget::set_compute_unit_limit_instruction;".to_string());
		lines.push("pub use compute_budget::v1_transaction_budget;".to_string());
	}
	lines.push("#[allow(unused_imports)]".to_string());
	lines.push("pub(crate) use programs::*;".to_string());

	lines.join("\n")
}

/// The compute budget helper for clients whose instructions carry recorded
/// compute unit limits.
///
/// The program id is spelled out rather than imported so generated clients
/// need no dependency beyond the ones every client already has.
pub(crate) fn render_compute_budget_mod() -> String {
	r#"use solana_pubkey::Pubkey;
use solana_pubkey::pubkey;

/// The Compute Budget program, which sets a legacy/v0 transaction's compute
/// unit limit.
///
/// Note: on SIMD-0385 Transaction v1, `ComputeBudget` instructions are 150-CU
/// no-ops; use [`v1_transaction_budget`] to populate `TransactionConfig`
/// inline instead.
pub const COMPUTE_BUDGET_PROGRAM_ID: Pubkey =
	pubkey!("ComputeBudget111111111111111111111111111111");

/// Compute unit limit matching the runtime's default allowance for a single
/// instruction.
pub const DEFAULT_V1_COMPUTE_UNIT_LIMIT: u32 = 200_000;

/// Loaded accounts data size limit (64 MiB) matching the runtime's legacy
/// default. Transaction v1 requires setting this explicitly because unset v1
/// limits default to zero.
pub const DEFAULT_V1_LOADED_ACCOUNTS_DATA_SIZE_LIMIT: u32 = 64 * 1024 * 1024;

/// `SetComputeUnitLimit`'s instruction tag in the Compute Budget program.
const SET_COMPUTE_UNIT_LIMIT_TAG: u8 = 2;

/// Inline resource limits for a SIMD-0385 Transaction v1 message.
///
/// Pass these fields into `solana_message::v1::TransactionConfig` when
/// compiling v1 transactions (which carry up to 4,096 bytes and replace
/// `ComputeBudget` instructions with inline message fields).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct V1TransactionBudget {
	/// Maximum compute units the transaction may consume.
	pub compute_unit_limit: u32,
	/// Maximum total loaded account data size in bytes (defaults to 64 MiB).
	pub loaded_accounts_data_size_limit: u32,
	/// Optional requested heap frame size in bytes.
	pub heap_size: Option<u32>,
	/// Optional total priority fee in lamports.
	pub priority_fee: Option<u64>,
}

/// Build an inline [`V1TransactionBudget`] for a Transaction v1 carrying this
/// program's instructions with the sum of their `*_COMPUTE_UNIT_LIMIT`
/// constants.
///
/// Sets `loaded_accounts_data_size_limit` to
/// [`DEFAULT_V1_LOADED_ACCOUNTS_DATA_SIZE_LIMIT`] (64 MiB) so v1 transactions
/// do not fail with `MaxLoadedAccountsDataSizeExceeded`.
#[must_use]
pub const fn v1_transaction_budget(units: u32) -> V1TransactionBudget {
	V1TransactionBudget {
		compute_unit_limit: units,
		loaded_accounts_data_size_limit: DEFAULT_V1_LOADED_ACCOUNTS_DATA_SIZE_LIMIT,
		heap_size: None,
		priority_fee: None,
	}
}

/// Build the Compute Budget program's `SetComputeUnitLimit(units)` instruction
/// for legacy and v0 transactions.
///
/// For Transaction v1 (`SIMD-0385`), prefer [`v1_transaction_budget`] because
/// `ComputeBudget` instructions are no-ops on v1.
///
/// Add it to a legacy/v0 transaction carrying this program's instructions with
/// the sum of their `*_COMPUTE_UNIT_LIMIT` constants. The transaction then
/// requests, and pays priority fees for, the compute units its recorded
/// measurements justify instead of the runtime's default allowance. The sum is
/// conservative: every constant carries its own margin and the compute budget
/// instructions' cost. Instructions for other programs need budgets of their
/// own on top.
#[must_use]
pub fn set_compute_unit_limit_instruction(units: u32) -> solana_instruction::Instruction {
	let mut data = Vec::with_capacity(5);
	data.push(SET_COMPUTE_UNIT_LIMIT_TAG);
	data.extend_from_slice(&units.to_le_bytes());

	solana_instruction::Instruction {
		program_id: COMPUTE_BUDGET_PROGRAM_ID,
		accounts: Vec::new(),
		data,
	}
}"#
	.to_string()
}

pub(crate) fn render_programs_mod(programs: &[&ProgramNode]) -> Result<String> {
	let mut lines = Vec::new();
	lines.push("use solana_pubkey::{pubkey, Pubkey};".to_string());
	lines.push(String::new());

	for program in programs {
		let program_name = program.name.as_ref();
		let public_key = canonical_pubkey(
			&program.public_key,
			&format!("program `{program_name}` public key"),
		)?;
		lines.push(format!(
			"pub const {}: Pubkey = pubkey!(\"{}\");",
			program_id_const_name(program_name),
			public_key
		));
	}

	Ok(lines.join("\n"))
}
