//! CU cost model and profile data structures.
//!
//! Solana's SBF runtime assigns deterministic CU costs to each instruction
//! class. This module defines the cost model and the profile output structs.
//!
//! ## Cost model
//!
//! The static profiler estimates compute unit (CU) costs by decoding each
//! 8-byte SBF instruction's opcode and assigning a cost based on the
//! instruction class:
//!
//! | Class | Opcodes | Cost |
//! |-------|---------|------|
//! | ALU (add, sub, mul, div, mod, xor, or, and, lsh, rsh, arsh, neg, le, be) | 0x04–0xDC | 1 CU |
//! | Memory load/store (ldxb, ldxh, ldxw, ldxdw, stb, sth, stw, stdw, stxb, stxh, stxw, stxdw) | 0x61–0x7B | 1 CU |
//! | Branch (ja, jeq, jgt, jge, jlt, jle, jne, jset, jsgt, jsge, jslt, jsle, call, exit) | 0x05–0x9D | 1 CU |
//! | Syscall (call imm with known syscall hash) | 0x85 | 100 CU |
//! | Load immediate (lddw — 16-byte wide load) | 0x18 | 1 CU |
//!
//! Syscalls are identified by opcode 0x85 (`BPF_CALL` with immediate operand).
//! The actual on-chain syscall cost varies (e.g. `sol_log` ~100 CU,
//! `sol_invoke_signed` ~thousands), but we use a flat 100 CU estimate since
//! static analysis cannot determine the exact syscall target without symbol
//! resolution of the immediate.
//!
//! ## Limitations
//!
//! - **Static analysis only** — does not account for runtime branching. The
//!   reported CU is the sum of all instructions, not the worst-case or
//!   average-case path.
//! - **Flat syscall cost** — all syscalls are estimated at 100 CU regardless
//!   of their actual on-chain cost.
//! - **No loop analysis** — loops are counted once; actual CU depends on
//!   iteration count at runtime.

use serde::Deserialize;
use serde::Serialize;

/// CU cost per regular instruction (ALU, memory, branch).
pub const CU_PER_INSTRUCTION: u64 = 1;

/// Estimated CU cost per syscall invocation.
///
/// The actual cost varies by syscall (`sol_log` ~100, `sol_invoke_signed`
/// ~thousands), but 100 CU is a reasonable baseline for static estimation.
pub const CU_PER_SYSCALL: u64 = 100;

/// SBF opcode for `call imm` (`BPF_JMP` | `BPF_CALL`).
///
/// When the source register is 0, this is a syscall (call to an external
/// function resolved by the runtime). When the source register is non-zero,
/// it's an internal function call.
pub const BPF_CALL_IMM: u8 = 0x85;

/// Base CU cost of `sol_sha256` and `sol_keccak256` per syscall invocation.
pub const CU_SOL_HASH_BASE: u64 = 85;

/// Base CU cost of `sol_keccak_p1600` (SIMD-0579) for a 12-round permutation.
pub const CU_SOL_KECCAK_P1600_12_ROUNDS: u64 = 70;

/// Base CU cost of `sol_keccak_p1600` (SIMD-0579) for a 24-round permutation.
pub const CU_SOL_KECCAK_P1600_24_ROUNDS: u64 = 130;

/// Estimate the CU cost of a single SBF instruction from its 8-byte encoding.
///
/// Returns [`CU_PER_SYSCALL`] for syscall instructions (opcode `0x85` with
/// `src_reg == 0`), and [`CU_PER_INSTRUCTION`] for all other instructions.
#[must_use]
pub fn estimate_instruction_cu(instruction_bytes: &[u8; 8]) -> u64 {
	let opcode = instruction_bytes[0];
	// src_reg is the high nibble of byte 1
	let src_reg = instruction_bytes[1] >> 4;

	if opcode == BPF_CALL_IMM && src_reg == 0 {
		return CU_PER_SYSCALL;
	}

	CU_PER_INSTRUCTION
}

/// Return the known runtime base CU cost for a named Solana syscall.
///
/// Syscalls without a specialized model fall back to [`CU_PER_SYSCALL`].
#[must_use]
pub fn known_syscall_base_cu(syscall_name: &str) -> u64 {
	match syscall_name {
		"sol_sha256" | "sol_keccak256" | "sol_blake3" => CU_SOL_HASH_BASE,
		"sol_keccak_p1600" => CU_SOL_KECCAK_P1600_24_ROUNDS,
		_ => CU_PER_SYSCALL,
	}
}

/// Default per-function SBF stack frame limit in bytes (4 KiB).
pub const DEFAULT_SBF_STACK_LIMIT: u64 = 4096;

/// Default stack frame warning threshold in bytes (75% of [`DEFAULT_SBF_STACK_LIMIT`]).
pub const DEFAULT_SBF_STACK_WARN_THRESHOLD: u64 = 3072;

/// Per-function CU profile.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FunctionProfile {
	/// Function name (symbol name or `<unknown+offset>`).
	pub name: String,
	/// Byte offset of the function within the `.text` section.
	pub offset: u64,
	/// Size of the function in bytes.
	pub size: u64,
	/// Number of SBF instructions in the function.
	pub instruction_count: u64,
	/// Number of syscall instructions detected.
	pub syscall_count: u64,
	/// Estimated CU cost (sum of per-instruction costs).
	pub estimated_cu: u64,
	/// Estimated peak SBF stack frame usage in bytes.
	#[serde(default)]
	pub stack_bytes: u64,
}

/// Complete profile for a program binary.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProgramProfile {
	/// Program name (derived from the ELF filename).
	pub program_name: String,
	/// Total binary size in bytes.
	pub binary_size: u64,
	/// Size of the `.text` section(s) in bytes.
	pub text_size: u64,
	/// Total SBF instruction count across all functions.
	pub total_instructions: u64,
	/// Total syscall count across all functions.
	pub total_syscalls: u64,
	/// Total estimated CU across all functions.
	pub total_cu: u64,
	/// Maximum estimated stack frame size in bytes across all functions.
	#[serde(default)]
	pub max_stack_bytes: u64,
	/// Names of functions whose estimated stack frame exceeds the default 4 KiB SBF limit.
	#[serde(default)]
	pub stack_overflow_functions: Vec<String>,
	/// Per-function profiles, sorted by estimated CU (descending).
	pub functions: Vec<FunctionProfile>,
}

/// Return all functions in `profile` whose estimated stack frame exceeds `limit`,
/// sorted by `stack_bytes` descending then `name` ascending.
#[must_use]
pub fn check_stack_frames(profile: &ProgramProfile, limit: u64) -> Vec<&FunctionProfile> {
	let mut overflowing: Vec<&FunctionProfile> = profile
		.functions
		.iter()
		.filter(|function| function.stack_bytes > limit)
		.collect();
	overflowing.sort_by(|a, b| {
		b.stack_bytes
			.cmp(&a.stack_bytes)
			.then_with(|| a.name.cmp(&b.name))
	});
	overflowing
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn regular_instruction_costs_one_cu() {
		// ADD64 imm: opcode 0x07
		let add = [0x07, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00];
		assert_eq!(estimate_instruction_cu(&add), CU_PER_INSTRUCTION);
	}

	#[test]
	fn syscall_costs_syscall_cu() {
		// CALL imm with src_reg=0: opcode 0x85, byte1 high nibble = 0
		let syscall = [0x85, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00];
		assert_eq!(estimate_instruction_cu(&syscall), CU_PER_SYSCALL);
	}

	#[test]
	fn internal_call_costs_one_cu() {
		// CALL imm with src_reg=1 (internal function call, not syscall)
		let internal_call = [0x85, 0x10, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00];
		assert_eq!(estimate_instruction_cu(&internal_call), CU_PER_INSTRUCTION);
	}

	#[test]
	fn exit_instruction_costs_one_cu() {
		// EXIT: opcode 0x95
		let exit = [0x95, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
		assert_eq!(estimate_instruction_cu(&exit), CU_PER_INSTRUCTION);
	}

	#[test]
	fn memory_load_costs_one_cu() {
		// LDXDW: opcode 0x79
		let load = [0x79, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
		assert_eq!(estimate_instruction_cu(&load), CU_PER_INSTRUCTION);
	}

	#[test]
	fn branch_costs_one_cu() {
		// JEQ imm: opcode 0x15
		let branch = [0x15, 0x00, 0x02, 0x00, 0x05, 0x00, 0x00, 0x00];
		assert_eq!(estimate_instruction_cu(&branch), CU_PER_INSTRUCTION);
	}

	#[test]
	fn known_syscall_base_cu_models_hash_and_keccak_p1600_syscalls() {
		assert_eq!(known_syscall_base_cu("sol_sha256"), CU_SOL_HASH_BASE);
		assert_eq!(known_syscall_base_cu("sol_keccak256"), CU_SOL_HASH_BASE);
		assert_eq!(known_syscall_base_cu("sol_blake3"), CU_SOL_HASH_BASE);
		assert_eq!(
			known_syscall_base_cu("sol_keccak_p1600"),
			CU_SOL_KECCAK_P1600_24_ROUNDS
		);
		assert_eq!(known_syscall_base_cu("sol_log_"), CU_PER_SYSCALL);
		assert_eq!(CU_SOL_KECCAK_P1600_12_ROUNDS, 70);
	}

	#[test]
	fn check_stack_frames_filters_and_sorts_overflowing_functions() {
		let profile = ProgramProfile {
			program_name: "demo".to_owned(),
			binary_size: 100,
			text_size: 80,
			total_instructions: 10,
			total_syscalls: 0,
			total_cu: 10,
			max_stack_bytes: 5184,
			stack_overflow_functions: vec!["big".to_owned(), "also_big".to_owned()],
			functions: vec![
				FunctionProfile {
					name: "safe".to_owned(),
					offset: 0,
					size: 16,
					instruction_count: 2,
					syscall_count: 0,
					estimated_cu: 2,
					stack_bytes: DEFAULT_SBF_STACK_LIMIT,
				},
				FunctionProfile {
					name: "z_tie".to_owned(),
					offset: 16,
					size: 16,
					instruction_count: 2,
					syscall_count: 0,
					estimated_cu: 2,
					stack_bytes: 4200,
				},
				FunctionProfile {
					name: "a_tie".to_owned(),
					offset: 32,
					size: 16,
					instruction_count: 2,
					syscall_count: 0,
					estimated_cu: 2,
					stack_bytes: 4200,
				},
				FunctionProfile {
					name: "huge".to_owned(),
					offset: 48,
					size: 16,
					instruction_count: 2,
					syscall_count: 0,
					estimated_cu: 2,
					stack_bytes: 5184,
				},
			],
		};

		let overflows = check_stack_frames(&profile, DEFAULT_SBF_STACK_LIMIT);
		let summary: Vec<(&str, u64)> = overflows
			.into_iter()
			.map(|function| (function.name.as_str(), function.stack_bytes))
			.collect();
		assert_eq!(
			summary,
			vec![("huge", 5184), ("a_tie", 4200), ("z_tie", 4200)]
		);
		assert_eq!(DEFAULT_SBF_STACK_WARN_THRESHOLD, 3072);
	}

	#[test]
	fn legacy_profile_json_without_stack_fields_deserializes_with_defaults() {
		let legacy = r#"{
			"program_name": "legacy",
			"binary_size": 512,
			"text_size": 256,
			"total_instructions": 32,
			"total_syscalls": 0,
			"total_cu": 32,
			"functions": [
				{
					"name": "entrypoint",
					"offset": 0,
					"size": 256,
					"instruction_count": 32,
					"syscall_count": 0,
					"estimated_cu": 32
				}
			]
		}"#;
		let profile: ProgramProfile =
			serde_json::from_str(legacy).expect("legacy baseline JSON should deserialize");
		assert_eq!(profile.max_stack_bytes, 0);
		assert_eq!(profile.stack_overflow_functions, Vec::<String>::new());
		assert_eq!(profile.functions[0].stack_bytes, 0);
	}
}
