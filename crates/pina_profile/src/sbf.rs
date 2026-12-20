//! SBF instruction stream analysis.
//!
//! Walks the `.text` section in 8-byte SBF instruction units, decodes each
//! opcode, and estimates per-function compute unit costs using the cost model
//! from [`crate::cost`].

use std::cmp::Reverse;

use crate::cost::BPF_CALL_IMM;
use crate::cost::FunctionProfile;
use crate::cost::estimate_instruction_cu;
use crate::elf::ElfInfo;

/// Size of a single SBF instruction in bytes.
pub const SBF_INSTRUCTION_SIZE: u64 = 8;

/// SBF frame size baseline used for `SBPFv1`+ bottom-up stack slot offsets.
const SBPF_FRAME_BASE: i64 = 4096;

/// Estimate CU and count syscalls for a byte range within the `.text` section.
///
/// Returns `(instruction_count, syscall_count, estimated_cu)`.
fn estimate_range(text_bytes: &[u8], start: u64, size: u64) -> (u64, u64, u64) {
	let end = start.saturating_add(size).min(text_bytes.len() as u64);
	let start = start.min(end);
	let (instructions, _) =
		text_bytes[start as usize..end as usize].as_chunks::<{ SBF_INSTRUCTION_SIZE as usize }>();
	let mut syscall_count = 0;
	let mut estimated_cu = 0;

	for bytes in instructions {
		estimated_cu += estimate_instruction_cu(bytes);

		if bytes[0] == BPF_CALL_IMM && (bytes[1] >> 4) == 0 {
			syscall_count += 1;
		}
	}

	(instructions.len() as u64, syscall_count, estimated_cu)
}

/// Return the memory access width in bytes for an SBF `LDX`/`ST`/`STX` opcode.
const fn memory_access_width(opcode: u8) -> i64 {
	match opcode {
		0x71..=0x73 => 1,
		0x69..=0x6b => 2,
		0x61..=0x63 => 4,
		_ => 8,
	}
}

/// Return whether an SBF instruction opcode writes its destination register.
const fn writes_dst(opcode: u8) -> bool {
	matches!(opcode & 0x07, 0x00 | 0x01 | 0x04 | 0x07)
}

/// Collect intra-function jump target indices (CFG join points) in one pass.
fn collect_join_points(instructions: &[[u8; 8]]) -> Vec<bool> {
	let mut join_points = vec![false; instructions.len()];
	let mut i = 0;

	while i < instructions.len() {
		let insn = &instructions[i];
		let opcode = insn[0];

		if opcode == 0x18 {
			i += 2;
			continue;
		}

		let op_class = opcode & 0x07;
		let high_nibble = opcode & 0xf0;
		if (op_class == 0x05 || op_class == 0x06) && high_nibble != 0x80 && high_nibble != 0x90 {
			let off = i16::from_le_bytes([insn[2], insn[3]]) as isize;
			let target = (i as isize).saturating_add(1).saturating_add(off);
			if let Ok(index) = usize::try_from(target)
				&& index < join_points.len()
			{
				join_points[index] = true;
			}
		}

		i += 1;
	}

	join_points
}

/// Record a stack-relative byte interval `[start, end)` into `(min_start, max_end)`.
fn record_access(min_start: &mut Option<i64>, max_end: &mut Option<i64>, start: i64, end: i64) {
	*min_start = Some(min_start.map_or(start, |current| current.min(start)));
	*max_end = Some(max_end.map_or(end, |current| current.max(end)));
}

/// Estimate peak stack frame usage in bytes for a single function's byte range.
///
/// Uses a CFG-safe linear tracker over registers `r0..=r10` relative to entry
/// `r10`, resetting `r0..=r9` at intra-function branch targets and `r0..=r5`
/// across call instructions (`0x85`/`0x8d`), while skipping the second 8-byte
/// slot of `0x18` (`LDDW`).
///
/// Handles both `SBPFv1`–v4 (`sbpf_version >= 1`, bottom-up from `r10 - 4096`),
/// `SBPFv0` (`sbpf_version == 0`, top-down from `r10`), and dynamic frame
/// adjustments via `add64`/`sub64 r10, imm`.
#[must_use]
pub fn estimate_stack_bytes(text_bytes: &[u8], start: u64, size: u64, sbpf_version: u32) -> u64 {
	let end = start.saturating_add(size).min(text_bytes.len() as u64);
	let start = start.min(end);
	let (instructions, _) =
		text_bytes[start as usize..end as usize].as_chunks::<{ SBF_INSTRUCTION_SIZE as usize }>();

	if instructions.is_empty() {
		return 0;
	}

	let join_points = collect_join_points(instructions);
	let mut regs: [Option<i64>; 11] = [None; 11];
	regs[10] = Some(0);

	let mut min_start: Option<i64> = None;
	let mut max_end: Option<i64> = None;
	let mut max_dynamic_frame: u64 = 0;

	let mut i = 0;
	while i < instructions.len() {
		if join_points[i] {
			regs[..10].fill(None);
		}

		let insn = &instructions[i];
		let opcode = insn[0];
		let dst = usize::from(insn[1] & 0x0f);
		let src = usize::from(insn[1] >> 4);
		let off = i16::from_le_bytes([insn[2], insn[3]]);
		let imm = i32::from_le_bytes([insn[4], insn[5], insn[6], insn[7]]);

		if opcode == 0x18 {
			if dst < 10 {
				regs[dst] = None;
			}
			i += 2;
			continue;
		}

		match opcode {
			// mov64 dst, src
			0xbf => {
				if dst < 10 && src <= 10 {
					regs[dst] = regs[src];
				}
			}
			// add64 dst, imm / sub64 dst, imm
			0x07 | 0x17 => {
				let delta = if opcode == 0x07 {
					i64::from(imm)
				} else {
					i64::from(imm).saturating_neg()
				};
				if dst == 10 {
					let next = regs[10].unwrap_or(0).saturating_add(delta);
					regs[10] = Some(next);
					if next < 0 {
						max_dynamic_frame = max_dynamic_frame.max(next.unsigned_abs());
					}
				} else if dst < 10
					&& let Some(base) = regs[dst]
				{
					let next = base.saturating_add(delta);
					regs[dst] = Some(next);
					if next < 0 {
						record_access(&mut min_start, &mut max_end, next, next);
					}
				}
			}
			// LDX: dst = *(size *)(src + off)
			0x61 | 0x69 | 0x71 | 0x79 => {
				let width = memory_access_width(opcode);
				if src <= 10
					&& let Some(base) = regs[src]
				{
					// Callee reads of 6th+ stack-passed arguments live at `[r10 + off]`
					// with `off >= 0` in the caller's frame and are not part of this frame.
					let is_caller_arg = src == 10 && base == 0 && off >= 0;
					if !is_caller_arg {
						let access_start = base.saturating_add(i64::from(off));
						let access_end = access_start.saturating_add(width);
						record_access(&mut min_start, &mut max_end, access_start, access_end);
					}
				}
				if dst < 10 {
					regs[dst] = None;
				}
			}
			// ST / STX: *(size *)(dst + off) = imm / src
			0x62 | 0x6a | 0x72 | 0x7a | 0x63 | 0x6b | 0x73 | 0x7b => {
				let width = memory_access_width(opcode);
				if dst <= 10
					&& let Some(base) = regs[dst]
				{
					// Outgoing 6th+ stack-passed arguments written at `[r10 + off]`
					// with `off >= 0` occupy the callee's argument area, not this frame.
					let is_outgoing_arg = dst == 10 && base == 0 && off >= 0;
					if !is_outgoing_arg {
						let access_start = base.saturating_add(i64::from(off));
						let access_end = access_start.saturating_add(width);
						record_access(&mut min_start, &mut max_end, access_start, access_end);
					}
				}
			}
			// CALL / CALLX: clobbers caller-saved registers r0..=r5.
			0x85 | 0x8d => {
				regs[..=5].fill(None);
			}
			_ => {
				if writes_dst(opcode) && dst < 10 {
					regs[dst] = None;
				}
			}
		}

		i += 1;
	}

	if max_dynamic_frame > 0 {
		let deepest = min_start.filter(|&m| m < 0).map_or(0, i64::unsigned_abs);
		return max_dynamic_frame.max(deepest);
	}

	let (Some(min_start), Some(max_end)) = (min_start, max_end) else {
		return 0;
	};

	if sbpf_version >= 1 {
		let bottom_up = max_end
			.saturating_add(SBPF_FRAME_BASE)
			.max(0)
			.cast_unsigned();
		let below = if min_start < -SBPF_FRAME_BASE {
			min_start.unsigned_abs()
		} else {
			0
		};
		bottom_up.max(below)
	} else {
		min_start.saturating_neg().max(0).cast_unsigned()
	}
}

/// Profile an uncovered range if it contains at least one complete instruction.
fn unknown_profile(
	text_bytes: &[u8],
	start: u64,
	end: u64,
	sbpf_version: u32,
) -> Option<FunctionProfile> {
	let size = end.checked_sub(start)?;
	let (instruction_count, syscall_count, estimated_cu) = estimate_range(text_bytes, start, size);

	if instruction_count == 0 {
		return None;
	}

	let stack_bytes = estimate_stack_bytes(text_bytes, start, size, sbpf_version);

	Some(FunctionProfile {
		name: format!("<unknown+0x{start:x}>"),
		offset: start,
		size,
		instruction_count,
		syscall_count,
		estimated_cu,
		stack_bytes,
	})
}

/// Analyze the `.text` section and produce per-function profiles.
///
/// Uses the symbol table to attribute instructions to named functions.
/// Instructions not covered by any symbol are grouped under
/// `<unknown+offset>`. Each instruction is decoded to estimate CU costs
/// using the opcode-aware cost model and per-function stack frame usage.
pub fn analyze_functions(elf: &ElfInfo) -> Vec<FunctionProfile> {
	let text_len = elf.text_bytes.len() as u64;

	// Handle empty text section
	if text_len == 0 {
		return vec![];
	}

	// No symbols: report entire text as a single function
	if elf.symbols.is_empty() {
		let (instruction_count, syscall_count, estimated_cu) =
			estimate_range(&elf.text_bytes, 0, text_len);
		let stack_bytes = estimate_stack_bytes(&elf.text_bytes, 0, text_len, elf.sbpf_version);
		return vec![FunctionProfile {
			name: "<entire .text>".to_owned(),
			offset: 0,
			size: text_len,
			instruction_count,
			syscall_count,
			estimated_cu,
			stack_bytes,
		}];
	}

	let mut functions = Vec::new();
	let mut covered_up_to: u64 = 0;

	// Process each symbol in address order
	for (i, sym) in elf.symbols.iter().enumerate() {
		let sym_offset = sym.address.saturating_sub(elf.text_vaddr);

		functions.extend(unknown_profile(
			&elf.text_bytes,
			covered_up_to,
			sym_offset,
			elf.sbpf_version,
		));

		// Determine function size.
		let func_size = if sym.size > 0 {
			sym.size
		} else {
			let next_offset = elf
				.symbols
				.get(i + 1)
				.map_or(text_len, |s| s.address.saturating_sub(elf.text_vaddr));
			next_offset.saturating_sub(sym_offset)
		};

		// Clamp to uncovered region to avoid double-counting.
		let func_end = sym_offset.saturating_add(func_size).min(text_len);
		let func_start = sym_offset.max(covered_up_to);
		if func_start >= func_end {
			continue;
		}
		let clamped_size = func_end - func_start;

		let (ic, sc, cu) = estimate_range(&elf.text_bytes, func_start, clamped_size);
		let stack_bytes =
			estimate_stack_bytes(&elf.text_bytes, func_start, clamped_size, elf.sbpf_version);

		functions.push(FunctionProfile {
			name: sym.name.clone(),
			offset: func_start,
			size: clamped_size,
			instruction_count: ic,
			syscall_count: sc,
			estimated_cu: cu,
			stack_bytes,
		});

		covered_up_to = func_end;
	}

	functions.extend(unknown_profile(
		&elf.text_bytes,
		covered_up_to,
		text_len,
		elf.sbpf_version,
	));

	// Sort by estimated CU (highest first)
	functions.sort_by_key(|f| Reverse(f.estimated_cu));

	functions
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::cost::CU_PER_INSTRUCTION;
	use crate::cost::CU_PER_SYSCALL;
	use crate::elf::ElfInfo;
	use crate::elf::Symbol;

	fn make_elf(text_bytes: Vec<u8>, symbols: Vec<Symbol>) -> ElfInfo {
		let text_size = text_bytes.len() as u64;
		ElfInfo {
			program_name: "test".to_owned(),
			text_bytes,
			text_vaddr: 0x1000,
			text_size,
			symbols,
			symbol_table: crate::elf::SymbolTable::Full,
			sbpf_version: 0,
		}
	}

	/// Build a .text section with `n` NOP-like instructions (opcode 0x07 =
	/// ADD64 imm).
	fn nop_text(n: usize) -> Vec<u8> {
		let mut bytes = Vec::with_capacity(n * 8);
		for _ in 0..n {
			bytes.extend_from_slice(&[0x07, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00]);
		}
		bytes
	}

	/// Build a .text section with `n_regular` regular instructions followed by
	/// `n_syscalls` syscall instructions.
	fn mixed_text(n_regular: usize, n_syscalls: usize) -> Vec<u8> {
		let mut bytes = Vec::with_capacity((n_regular + n_syscalls) * 8);
		for _ in 0..n_regular {
			bytes.extend_from_slice(&[0x07, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00]);
		}
		for _ in 0..n_syscalls {
			// syscall: opcode 0x85, src_reg=0
			bytes.extend_from_slice(&[0x85, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00]);
		}
		bytes
	}

	#[test]
	fn empty_text_section() {
		let elf = make_elf(vec![], vec![]);
		let result = analyze_functions(&elf);
		assert!(result.is_empty());
	}

	#[test]
	fn no_symbols_reports_entire_text() {
		let elf = make_elf(nop_text(10), vec![]);
		let result = analyze_functions(&elf);
		assert_eq!(result.len(), 1);
		assert_eq!(result[0].name, "<entire .text>");
		assert_eq!(result[0].instruction_count, 10);
		assert_eq!(result[0].estimated_cu, 10);
		assert_eq!(result[0].syscall_count, 0);
	}

	#[test]
	fn syscalls_increase_cu_estimate_but_internal_calls_do_not() {
		let mut text = mixed_text(5, 3);
		// An immediate call with source register 1 targets another function.
		text.extend_from_slice(&[0x85, 0x10, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00]);
		let elf = make_elf(text, vec![]);

		let result = analyze_functions(&elf);
		assert_eq!(result[0].instruction_count, 9);
		assert_eq!(result[0].syscall_count, 3);
		assert_eq!(
			result[0].estimated_cu,
			6 * CU_PER_INSTRUCTION + 3 * CU_PER_SYSCALL
		);
	}

	#[test]
	fn estimates_only_instructions_inside_a_nonzero_range() {
		let text = mixed_text(3, 1);

		assert_eq!(estimate_range(&text, 8, 16), (2, 0, 2 * CU_PER_INSTRUCTION));
	}

	#[test]
	fn estimates_complete_instructions_from_an_unaligned_offset() {
		let mut text = vec![0];
		text.extend(mixed_text(1, 1));

		assert_eq!(estimate_range(&text, 1, 15), (1, 0, CU_PER_INSTRUCTION));
		assert_eq!(
			estimate_range(&text, 1, u64::MAX),
			(2, 1, CU_PER_INSTRUCTION + CU_PER_SYSCALL)
		);
		assert_eq!(estimate_range(&text, u64::MAX, 1), (0, 0, 0));
	}

	#[test]
	fn single_symbol_covers_entire_text() {
		let elf = make_elf(
			nop_text(10),
			vec![Symbol {
				name: "entrypoint".to_owned(),
				address: 0x1000,
				size: 80,
			}],
		);
		let result = analyze_functions(&elf);
		assert_eq!(result.len(), 1);
		assert_eq!(result[0].name, "entrypoint");
		assert_eq!(result[0].instruction_count, 10);
	}

	#[test]
	fn multiple_symbols_partitioned() {
		let elf = make_elf(
			nop_text(20),
			vec![
				Symbol {
					name: "func_a".to_owned(),
					address: 0x1000,
					size: 80,
				},
				Symbol {
					name: "func_b".to_owned(),
					address: 0x1050,
					size: 80,
				},
			],
		);
		let result = analyze_functions(&elf);
		assert_eq!(result.len(), 2);
		let names: Vec<&str> = result.iter().map(|f| f.name.as_str()).collect();
		assert!(names.contains(&"func_a"));
		assert!(names.contains(&"func_b"));
	}

	#[test]
	fn gap_between_symbols_reported_as_unknown() {
		let elf = make_elf(
			nop_text(30),
			vec![
				Symbol {
					name: "func_a".to_owned(),
					address: 0x1000,
					size: 80,
				},
				Symbol {
					name: "func_b".to_owned(),
					address: 0x10A0,
					size: 80,
				},
			],
		);
		let result = analyze_functions(&elf);
		assert_eq!(result.len(), 3);
		let gap = result
			.iter()
			.find(|f| f.name == "<unknown+0x50>")
			.expect("gap between the two functions");
		assert_eq!((gap.offset, gap.size, gap.instruction_count), (80, 80, 10));
	}

	#[test]
	fn zero_size_symbol_inferred_from_next() {
		let elf = make_elf(
			nop_text(20),
			vec![
				Symbol {
					name: "func_a".to_owned(),
					address: 0x1000,
					size: 0,
				},
				Symbol {
					name: "func_b".to_owned(),
					address: 0x1050,
					size: 0,
				},
			],
		);
		let result = analyze_functions(&elf);
		let spans: Vec<_> = result
			.iter()
			.map(|f| (f.name.as_str(), f.offset, f.size, f.instruction_count))
			.collect();
		assert_eq!(spans, [("func_a", 0, 80, 10), ("func_b", 80, 80, 10)]);
	}

	#[test]
	fn trailing_bytes_after_last_symbol() {
		let elf = make_elf(
			nop_text(20),
			vec![Symbol {
				name: "func_a".to_owned(),
				address: 0x1000,
				size: 80,
			}],
		);
		let result = analyze_functions(&elf);
		assert_eq!(result.len(), 2);
		let trailing = result
			.iter()
			.find(|f| f.name == "<unknown+0x50>")
			.expect("instructions after the last function");
		assert_eq!(
			(trailing.offset, trailing.size, trailing.instruction_count),
			(80, 80, 10)
		);
	}

	#[test]
	fn gaps_and_tails_shorter_than_an_instruction_are_omitted() {
		let mut text = nop_text(3);
		text.extend_from_slice(&[0; 5]);
		let elf = make_elf(
			text,
			vec![
				Symbol {
					name: "first".to_owned(),
					address: 0x1000,
					size: 13,
				},
				Symbol {
					name: "second".to_owned(),
					address: 0x1010,
					size: 8,
				},
			],
		);

		let result = analyze_functions(&elf);
		let names: Vec<_> = result.iter().map(|f| f.name.as_str()).collect();
		assert_eq!(names, ["first", "second"]);
	}

	#[test]
	fn results_sorted_by_cu_descending() {
		// func with syscalls should have higher CU than func without
		let mut text = nop_text(5); // func_small: 5 regular
		text.extend_from_slice(&mixed_text(2, 3).as_slice()); // func_large: 2 regular + 3 syscalls
		let elf = make_elf(
			text,
			vec![
				Symbol {
					name: "small".to_owned(),
					address: 0x1000,
					size: 40, // 5 instructions
				},
				Symbol {
					name: "large".to_owned(),
					address: 0x1028,
					size: 40, // 5 instructions but with syscalls
				},
			],
		);
		let result = analyze_functions(&elf);
		assert!(result[0].estimated_cu >= result[1].estimated_cu);
		assert_eq!(result[0].name, "large");
	}

	#[test]
	fn non_aligned_text_ignores_partial_instruction() {
		// 13 bytes = 1 full instruction + 5 leftover
		let mut text = vec![0x07, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00];
		text.extend_from_slice(&[0x00; 5]);
		let elf = make_elf(text, vec![]);
		let result = analyze_functions(&elf);
		assert_eq!(result[0].instruction_count, 1);
	}

	#[test]
	fn overlapping_symbols_not_double_counted() {
		let elf = make_elf(
			nop_text(15),
			vec![
				Symbol {
					name: "func_a".to_owned(),
					address: 0x1000,
					size: 80,
				},
				Symbol {
					name: "func_b".to_owned(),
					address: 0x1028,
					size: 80,
				},
			],
		);
		let result = analyze_functions(&elf);
		let spans: Vec<_> = result
			.iter()
			.map(|f| (f.name.as_str(), f.offset, f.size, f.instruction_count))
			.collect();
		assert_eq!(spans, [("func_a", 0, 80, 10), ("func_b", 80, 40, 5)]);
	}

	#[test]
	fn nested_symbol_skipped() {
		let elf = make_elf(
			nop_text(20),
			vec![
				Symbol {
					name: "func_a".to_owned(),
					address: 0x1000,
					size: 160,
				},
				Symbol {
					name: "func_b".to_owned(),
					address: 0x1010,
					size: 16,
				},
			],
		);
		let result = analyze_functions(&elf);
		let total: u64 = result.iter().map(|f| f.instruction_count).sum();
		assert_eq!(total, 20);
	}

	#[test]
	fn per_function_syscall_attribution() {
		// func_a: 5 regular, func_b: 2 regular + 3 syscalls
		let mut text = nop_text(5);
		text.extend(mixed_text(2, 3));
		let elf = make_elf(
			text,
			vec![
				Symbol {
					name: "func_a".to_owned(),
					address: 0x1000,
					size: 40,
				},
				Symbol {
					name: "func_b".to_owned(),
					address: 0x1028,
					size: 40,
				},
			],
		);
		let result = analyze_functions(&elf);
		let func_a = result
			.iter()
			.find(|f| f.name == "func_a")
			.unwrap_or_else(|| panic!("test data should contain 'func_a'"));
		let func_b = result
			.iter()
			.find(|f| f.name == "func_b")
			.unwrap_or_else(|| panic!("test data should contain 'func_b'"));

		assert_eq!(func_a.syscall_count, 0);
		assert_eq!(func_a.estimated_cu, 5);

		assert_eq!(func_b.syscall_count, 3);
		assert_eq!(func_b.estimated_cu, 2 + 3 * CU_PER_SYSCALL);
	}

	fn insn(opcode: u8, dst: u8, src: u8, off: i16, imm: i32) -> [u8; 8] {
		let mut bytes = [0u8; 8];
		bytes[0] = opcode;
		bytes[1] = (dst & 0x0f) | ((src & 0x0f) << 4);
		bytes[2..4].copy_from_slice(&off.to_le_bytes());
		bytes[4..8].copy_from_slice(&imm.to_le_bytes());
		bytes
	}

	fn encode(insns: &[[u8; 8]]) -> Vec<u8> {
		insns.iter().flat_map(|i| i.iter().copied()).collect()
	}

	#[test]
	fn stack_bytes_empty_and_no_stack_ops_return_zero() {
		assert_eq!(estimate_stack_bytes(&[], 0, 0, 3), 0);
		let text = encode(&[
			insn(0xb7, 0, 0, 0, 0), // mov64 r0, 0
			insn(0x95, 0, 0, 0, 0), // exit
		]);
		assert_eq!(estimate_stack_bytes(&text, 0, text.len() as u64, 0), 0);
		assert_eq!(estimate_stack_bytes(&text, 0, text.len() as u64, 3), 0);
	}

	#[test]
	fn stack_bytes_v0_top_down_tracks_all_widths_and_pointer_derivation() {
		let text = encode(&[
			// STXDW [r10 - 16], r1 -> [-16, -8)
			insn(0x7b, 10, 1, -16, 0),
			// STXW [r10 - 20], r1 -> [-20, -16)
			insn(0x63, 10, 1, -20, 0),
			// STH [r10 - 22], 1 -> [-22, -20)
			insn(0x6a, 10, 0, -22, 1),
			// STB [r10 - 23], 1 -> [-23, -22)
			insn(0x72, 10, 0, -23, 1),
			// LDXB r2, [r10 - 32] -> [-32, -31), clears r2
			insn(0x71, 2, 10, -32, 0),
			// LDXH r3, [r10 - 40] -> [-40, -38)
			insn(0x69, 3, 10, -40, 0),
			// LDXW r4, [r10 - 48] -> [-48, -44)
			insn(0x61, 4, 10, -48, 0),
			// LDXDW r5, [r10 - 64] -> [-64, -56)
			insn(0x79, 5, 10, -64, 0),
			// Caller-arg load [r10 + 0] should be ignored
			insn(0x79, 2, 10, 0, 0),
			// Pointer passed to call: mov64 r1, r10; sub64 r1, 4096
			insn(0xbf, 1, 10, 0, 0),
			insn(0x17, 1, 0, 0, 4096),
			insn(0x85, 0, 0, 0, 1),
			insn(0x95, 0, 0, 0, 0),
		]);
		assert_eq!(estimate_stack_bytes(&text, 0, text.len() as u64, 0), 4096);
	}

	#[test]
	fn stack_bytes_v3_bottom_up_and_overflow_detection() {
		// Normal v3 frame accessing [-4096, -3960) + 1-byte store at -3960 -> 137 bytes
		let normal = encode(&[
			insn(0x7b, 10, 1, -4096, 0),
			insn(0x73, 10, 2, -3960, 0),
			insn(0x95, 0, 0, 0, 0),
		]);
		assert_eq!(
			estimate_stack_bytes(&normal, 0, normal.len() as u64, 3),
			137
		);

		// Overflow via offset below -4096 (e.g. mov r1, r10; add r1, -5184)
		let below_overflow = encode(&[
			insn(0xbf, 1, 10, 0, 0),
			insn(0x07, 1, 0, 0, -5184),
			insn(0x7b, 1, 2, 0, 0),
			insn(0x95, 0, 0, 0, 0),
		]);
		assert_eq!(
			estimate_stack_bytes(&below_overflow, 0, below_overflow.len() as u64, 3),
			5184
		);

		// Overflow via derived pointer past r10 (r1 = r10 - 4096; stxdw [r1 + 5176], r2 -> end = +1088 -> 5184 B)
		let above_overflow = encode(&[
			insn(0xbf, 1, 10, 0, 0),
			insn(0x07, 1, 0, 0, -4096),
			insn(0x7b, 1, 2, 5176, 0),
			insn(0x95, 0, 0, 0, 0),
		]);
		assert_eq!(
			estimate_stack_bytes(&above_overflow, 0, above_overflow.len() as u64, 3),
			5184
		);
	}

	#[test]
	fn stack_bytes_tracks_dynamic_r10_adjustments() {
		let add_frame = encode(&[
			insn(0x07, 10, 0, 0, -512), // add64 r10, -512
			insn(0x7b, 10, 1, 0, 0),    // stxdw [r10 + 0], r1 -> -512..-504
			insn(0x07, 10, 0, 0, 512),  // epilogue restore
			insn(0x95, 0, 0, 0, 0),
		]);
		assert_eq!(
			estimate_stack_bytes(&add_frame, 0, add_frame.len() as u64, 3),
			512
		);

		let sub_frame = encode(&[
			insn(0x17, 10, 0, 0, 1024), // sub64 r10, 1024
			insn(0x7b, 10, 1, -8, 0),   // access slightly below dynamic frame -> 1032
			insn(0x95, 0, 0, 0, 0),
		]);
		assert_eq!(
			estimate_stack_bytes(&sub_frame, 0, sub_frame.len() as u64, 3),
			1032
		);
	}

	#[test]
	fn stack_bytes_resets_at_join_points_skips_lddw_and_clobbers_on_calls() {
		let text = encode(&[
			// 0: mov r6, r10 (callee-saved)
			insn(0xbf, 6, 10, 0, 0),
			// 1: mov r1, r10 (caller-saved)
			insn(0xbf, 1, 10, 0, 0),
			// 2: callx (0x8d) clobbers r0..=r5, preserves r6..=r9
			insn(0x8d, 0, 0, 0, 0),
			// 3: stxdw [r1 - 5000], r0 -> r1 was clobbered, must NOT count!
			insn(0x7b, 1, 0, -5000, 0),
			// 4: stxdw [r6 - 64], r0 -> r6 survived call, counts [-64, -56)
			insn(0x7b, 6, 0, -64, 0),
			// 5..6: LDDW r6, <imm64> whose 2nd slot looks like `stxdw [r10 - 5000], r0`!
			insn(0x18, 6, 0, 0, 0),
			insn(0x7b, 10, 0, -5000, 0),
			// 7: stxdw [r6 - 5000], r0 -> r6 was overwritten by LDDW, must NOT count!
			insn(0x7b, 6, 0, -5000, 0),
			// 8: mov r7, r10
			insn(0xbf, 7, 10, 0, 0),
			// 9: alu64 xor r7, r7 (0xaf) overwrites r7 -> clears tracking
			insn(0xaf, 7, 7, 0, 0),
			// 10: stxdw [r7 - 5000], r0 -> must NOT count!
			insn(0x7b, 7, 0, -5000, 0),
			// 11: mov r8, r10; add r8, +16 (non-negative offset does not record frame access)
			insn(0xbf, 8, 10, 0, 0),
			insn(0x07, 8, 0, 0, 16),
			// 13: mov r10, r1 (dst == 10 ignored), lddw r10 (dst == 10 ignored), ldx r10 (dst == 10)
			insn(0xbf, 10, 1, 0, 0),
			insn(0x18, 10, 0, 0, 0),
			insn(0x00, 0, 0, 0, 0),
			insn(0x79, 10, 10, 0, 0),
			// 17: out-of-bounds jump ignored
			insn(0x05, 0, 0, 100, 0),
			// 18: jeq r1, 0, +1 -> jumps to index 20 (join point)
			insn(0x15, 1, 0, 1, 0),
			// 19: ja +0 -> jumps to index 20 as well
			insn(0x05, 0, 0, 0, 0),
			// 20 (join point): r0..=r9 reset! stxdw [r8 - 5000], r0 must NOT count!
			insn(0x7b, 8, 0, -5000, 0),
			// 21: exit
			insn(0x95, 0, 0, 0, 0),
		]);
		assert_eq!(estimate_stack_bytes(&text, 0, text.len() as u64, 0), 64);
	}

	#[test]
	fn stack_bytes_ignores_outgoing_stack_argument_stores() {
		let text = encode(&[
			// Local SBPFv3 bottom-up slot at [r10 - 4096 .. r10 - 4088) -> 8 bytes.
			insn(0x7b, 10, 1, -4096, 0),
			// Outgoing 6th & 7th stack-passed arguments to callee at [r10 + 0], [r10 + 8].
			insn(0x7a, 10, 0, 0, 16),
			insn(0x7b, 10, 2, 8, 0),
			insn(0x95, 0, 0, 0, 0),
		]);
		assert_eq!(estimate_stack_bytes(&text, 0, text.len() as u64, 3), 8);
		assert_eq!(estimate_stack_bytes(&text, 0, text.len() as u64, 0), 4096);
	}
}
