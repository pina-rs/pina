//! SBF instruction stream analysis.
//!
//! Walks the `.text` section in 8-byte SBF instruction units, decodes each
//! opcode, and estimates per-function compute unit costs using the cost model
//! from [`crate::cost`].

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::collections::BinaryHeap;

use crate::cost::BPF_CALL_IMM;
use crate::cost::FunctionProfile;
use crate::cost::estimate_instruction_cu;
use crate::elf::ElfInfo;

/// Size of a single SBF instruction in bytes.
pub const SBF_INSTRUCTION_SIZE: u64 = 8;

/// SBF frame size baseline used for `SBPFv1`+ bottom-up stack slot offsets.
const SBPF_FRAME_BASE: i64 = 4096;

/// Abstract stack-pointer provenance for a single SBF register.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RegState {
	/// Register holds `entry_r10` directly (`entry_fp == true`) and/or a
	/// derived stack pointer at `entry_r10 + offset` for `offset` in
	/// `local = Some((min, max))`.
	///
	/// Keeping `entry_fp` separate from `local` preserves the distinction
	/// between caller/outgoing argument accesses (`[entry_r10 + off]` with
	/// `off >= 0`) and local frame accesses across forward CFG joins without
	/// suppressing genuine overflows through derived local pointers.
	Stack {
		entry_fp: bool,
		local: Option<(i64, i64)>,
	},
	/// Register has non-stack provenance or cyclic conflicting incoming offsets.
	Unknown,
}

impl RegState {
	const ENTRY_FP: Self = Self::Stack {
		entry_fp: true,
		local: None,
	};
}

type RegFile = [RegState; 11];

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

/// Mark the second 8-byte slot of every `LDDW` (`0x18`) instruction.
fn mark_lddw_tails(instructions: &[[u8; 8]]) -> Vec<bool> {
	let mut tails = vec![false; instructions.len()];
	let mut skip = false;
	for (insn, tail) in instructions.iter().zip(&mut tails) {
		if skip {
			*tail = true;
			skip = false;
		} else if insn[0] == 0x18 {
			skip = true;
		}
	}
	tails
}

/// Return the intra-function branch target index if `pc + 1 + delta` is in range.
fn relative_target(pc: usize, delta: isize, len: usize) -> Option<usize> {
	let target = (pc as isize).saturating_add(1).saturating_add(delta);
	let index = usize::try_from(target).ok()?;
	(index < len).then_some(index)
}

/// Return the convex hull of two optional derived stack-offset intervals.
fn union_local(a: Option<(i64, i64)>, b: Option<(i64, i64)>) -> Option<(i64, i64)> {
	match (a, b) {
		(None, other) | (other, None) => other,
		(Some((amin, amax)), Some((bmin, bmax))) => Some((amin.min(bmin), amax.max(bmax))),
	}
}

/// Merge one incoming register state into `cur`, returning `Some(next)` only
/// when `cur` strictly widens.
///
/// Forward edges (`allow_range_join == true`) merge distinct stack ranges into
/// their bounding interval `[min, max]` while keeping `entry_fp` provenance
/// separate; backward edges (`allow_range_join == false`) widen conflicting
/// stack states to [`RegState::Unknown`] to guarantee linear fixpoint
/// termination across loops.
fn merge_reg(cur: RegState, inc: RegState, allow_range_join: bool) -> Option<RegState> {
	let RegState::Stack {
		entry_fp: c_fp,
		local: c_local,
	} = cur
	else {
		return None;
	};
	match inc {
		RegState::Unknown => Some(RegState::Unknown),
		RegState::Stack {
			entry_fp: i_fp,
			local: i_local,
		} => {
			let next_fp = c_fp || i_fp;
			let next_local = union_local(c_local, i_local);
			if next_fp == c_fp && next_local == c_local {
				None
			} else if allow_range_join {
				Some(RegState::Stack {
					entry_fp: next_fp,
					local: next_local,
				})
			} else {
				Some(RegState::Unknown)
			}
		}
	}
}

/// Reusable scratch buffers for intra-function CFG stack-frame analysis.
///
/// Storing reached `(pc, RegFile)` pairs densely and indexing them via
/// `slot_of` keeps per-function work proportional to the instructions actually
/// reachable from `entry_pc` rather than the entire `.text` section.
struct StackWorkspace {
	slot_of: Vec<usize>,
	states: Vec<(usize, RegFile)>,
	worklist: BinaryHeap<Reverse<usize>>,
}

impl StackWorkspace {
	fn new(len: usize) -> Self {
		Self {
			slot_of: vec![usize::MAX; len],
			states: Vec::new(),
			worklist: BinaryHeap::new(),
		}
	}

	/// Merge `incoming` into `target`'s state along the CFG edge
	/// `from_pc -> target`, queueing `target` if it was newly reached or
	/// strictly widened.
	fn enqueue(&mut self, from_pc: usize, target: usize, incoming: &RegFile) {
		let slot = self.slot_of[target];
		if slot == usize::MAX {
			self.slot_of[target] = self.states.len();
			self.states.push((target, *incoming));
			self.worklist.push(Reverse(target));
			return;
		}
		let is_forward = matches!(target.cmp(&from_pc), std::cmp::Ordering::Greater);
		let mut changed = false;
		for (cur, &inc) in self.states[slot].1.iter_mut().zip(incoming) {
			if let Some(next) = merge_reg(*cur, inc, is_forward) {
				*cur = next;
				changed = true;
			}
		}
		if changed {
			self.worklist.push(Reverse(target));
		}
	}
}

/// Return `true` when `opcode` is a conditional 64-bit (`JMP`) or 32-bit
/// (`JMP32`) branch instruction.
const fn is_conditional_jump(opcode: u8) -> bool {
	matches!(
		opcode,
		0x15 | 0x16
			| 0x1d | 0x1e
			| 0x25 | 0x26
			| 0x2d | 0x2e
			| 0x35 | 0x36
			| 0x3d | 0x3e
			| 0x45 | 0x46
			| 0x4d | 0x4e
			| 0x55 | 0x56
			| 0x5d | 0x5e
			| 0x65 | 0x66
			| 0x6d | 0x6e
			| 0x75 | 0x76
			| 0x7d | 0x7e
			| 0xa5 | 0xa6
			| 0xad | 0xae
			| 0xb5 | 0xb6
			| 0xbd | 0xbe
			| 0xc5 | 0xc6
			| 0xcd | 0xce
			| 0xd5 | 0xd6
			| 0xdd | 0xde
	)
}

/// Record a stack-relative byte interval `[start, end)` into `(min_start, max_end)`.
fn record_access(min_start: &mut Option<i64>, max_end: &mut Option<i64>, start: i64, end: i64) {
	*min_start = Some(min_start.map_or(start, |current| current.min(start)));
	*max_end = Some(max_end.map_or(end, |current| current.max(end)));
}

/// Record local stack frame byte range accessed by a load or store at
/// `[base + off .. base + off + width)`.
///
/// Direct `entry_fp` accesses with `off >= 0` address caller/outgoing 6th+
/// stack arguments and are excluded, while derived `local` stack ranges always
/// contribute to the frame bounds (even when joined with `entry_fp`).
fn record_stack_memory_access(
	base: RegState,
	off: i16,
	width: i64,
	min_start: &mut Option<i64>,
	max_end: &mut Option<i64>,
) {
	let RegState::Stack { entry_fp, local } = base else {
		return;
	};
	let off = i64::from(off);
	if entry_fp && off.is_negative() {
		record_access(min_start, max_end, off, off.saturating_add(width));
	}
	if let Some((min, max)) = local {
		let access_start = min.saturating_add(off);
		let access_end = max.saturating_add(off).saturating_add(width);
		record_access(min_start, max_end, access_start, access_end);
	}
}

/// Apply one SBF instruction's abstract register transfer to `regs`.
///
/// When `effects` is `Some((min_start, max_end, max_dynamic_frame))`, also
/// records dynamic `r10` allocations, derived negative stack pointers, and
/// stack-relative loads/stores using the converged incoming register state.
fn transfer_instruction(
	insn: [u8; 8],
	regs: &mut RegFile,
	mut effects: Option<(&mut Option<i64>, &mut Option<i64>, &mut u64)>,
) {
	let opcode = insn[0];
	let dst = usize::from(insn[1] & 0x0f);
	let src = usize::from(insn[1] >> 4);
	let off = i16::from_le_bytes([insn[2], insn[3]]);
	let imm = i32::from_le_bytes([insn[4], insn[5], insn[6], insn[7]]);

	if opcode == 0x18 {
		if dst < 10 {
			regs[dst] = RegState::Unknown;
		}
		return;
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
			if let Some(slot) = regs.get_mut(dst)
				&& let RegState::Stack { entry_fp, local } = *slot
			{
				let (next_entry_fp, next_local) = if delta == 0 {
					(entry_fp, local)
				} else {
					let shifted = union_local(
						local.map(|(min, max)| {
							(min.saturating_add(delta), max.saturating_add(delta))
						}),
						entry_fp.then_some((delta, delta)),
					);
					if shifted == Some((0, 0)) {
						(true, None)
					} else {
						(false, shifted)
					}
				};
				*slot = RegState::Stack {
					entry_fp: next_entry_fp,
					local: next_local,
				};
				if let Some((next_min, next_max)) = next_local
					&& next_min.is_negative()
				{
					if dst == 10 {
						if let Some((_, _, max_dynamic_frame)) = effects.as_mut() {
							**max_dynamic_frame =
								(**max_dynamic_frame).max(next_min.unsigned_abs());
						}
					} else if let Some((min_start, max_end, _)) = effects.as_mut() {
						let end = if next_max.is_negative() {
							next_max
						} else {
							next_min
						};
						record_access(min_start, max_end, next_min, end);
					}
				}
			}
		}
		// LDX: dst = *(size *)(src + off)
		0x61 | 0x69 | 0x71 | 0x79 => {
			let width = memory_access_width(opcode);
			if src <= 10
				&& let Some((min_start, max_end, _)) = effects.as_mut()
			{
				record_stack_memory_access(regs[src], off, width, min_start, max_end);
			}
			if dst < 10 {
				regs[dst] = RegState::Unknown;
			}
		}
		// ST / STX: *(size *)(dst + off) = imm / src
		0x62 | 0x6a | 0x72 | 0x7a | 0x63 | 0x6b | 0x73 | 0x7b => {
			let width = memory_access_width(opcode);
			if dst <= 10
				&& let Some((min_start, max_end, _)) = effects.as_mut()
			{
				record_stack_memory_access(regs[dst], off, width, min_start, max_end);
			}
		}
		// CALL / CALLX: clobbers caller-saved registers r0..=r5.
		0x85 | 0x8d => {
			regs[..=5].fill(RegState::Unknown);
		}
		_ => {
			if writes_dst(opcode) && dst < 10 {
				regs[dst] = RegState::Unknown;
			}
		}
	}
}

/// Analyze a single function starting at `entry_pc` via two-phase forward CFG
/// dataflow.
///
/// Phase 1 propagates register provenance (`Stack { entry_fp, local }` /
/// `Unknown`) along actual control-flow edges in ascending PC order until
/// fixpoint, joining forward merges into offset intervals while keeping
/// `entry_fp` distinct from derived local offsets, widening cyclic back-edge
/// conflicts to `Unknown`, and halting at `EXIT` (`0x95`).
///
/// Phase 2 evaluates every reachable instruction once with its converged
/// incoming state so mutually exclusive branches never sum dynamic `r10`
/// allocations while shared post-join allocations preserve peak reachable depth.
fn estimate_function_stack_bytes(
	instructions: &[[u8; 8]],
	entry_pc: usize,
	sbpf_version: u32,
	workspace: &mut StackWorkspace,
	visited: Option<&mut [bool]>,
) -> u64 {
	let len = instructions.len();
	if entry_pc >= len {
		return 0;
	}

	let mut entry_state = [RegState::Unknown; 11];
	entry_state[10] = RegState::ENTRY_FP;
	workspace.slot_of[entry_pc] = 0;
	workspace.states.push((entry_pc, entry_state));
	workspace.worklist.push(Reverse(entry_pc));

	while let Some(Reverse(pc)) = workspace.worklist.pop() {
		let slot = workspace.slot_of[pc];
		let mut out = workspace.states[slot].1;
		let insn = instructions[pc];
		let opcode = insn[0];
		transfer_instruction(insn, &mut out, None);

		// LDDW consumes two 8-byte slots.
		if opcode == 0x18 {
			let next_pc = pc + 2;
			if next_pc < len {
				workspace.enqueue(pc, next_pc, &out);
			}
			continue;
		}

		// EXIT terminates this function without falling through.
		if opcode == 0x95 {
			continue;
		}

		// Unconditional jump (`JA`): transfer only to the jump target.
		if opcode == 0x05 {
			let off = i16::from_le_bytes([insn[2], insn[3]]) as isize;
			if let Some(target) = relative_target(pc, off, len) {
				workspace.enqueue(pc, target, &out);
			}
			continue;
		}

		// Conditional JMP / JMP32: transfer to both branch target and fallthrough.
		if is_conditional_jump(opcode) {
			let off = i16::from_le_bytes([insn[2], insn[3]]) as isize;
			if let Some(target) = relative_target(pc, off, len) {
				workspace.enqueue(pc, target, &out);
			}
		}

		let next_pc = pc + 1;
		if next_pc < len {
			workspace.enqueue(pc, next_pc, &out);
		}
	}

	let mut min_start: Option<i64> = None;
	let mut max_end: Option<i64> = None;
	let mut max_dynamic_frame: u64 = 0;

	let mut visited = visited;
	for (pc, mut regs) in workspace.states.drain(..) {
		workspace.slot_of[pc] = usize::MAX;
		if let Some(flags) = visited.as_deref_mut() {
			flags[pc] = true;
		}
		transfer_instruction(
			instructions[pc],
			&mut regs,
			Some((&mut min_start, &mut max_end, &mut max_dynamic_frame)),
		);
	}

	if max_dynamic_frame > 0 {
		let deepest = min_start
			.filter(|m| m.is_negative())
			.map_or(0, i64::unsigned_abs);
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

/// Estimate peak stack frame usage across a range that may contain multiple
/// unnamed functions (e.g., symbol-less `.text` or an uncovered symbol gap).
///
/// Recovers independent function entries from `entry_byte_offset`, internal
/// PC-relative `CALL` (`0x85`, `src == 1`) targets, range start `0`, and
/// unvisited instructions immediately following `EXIT` (`0x95`), analyzing each
/// entry with an isolated initial register state so one function's register
/// provenance never leaks into another.
fn estimate_multi_function_stack_bytes(
	text_bytes: &[u8],
	start: u64,
	size: u64,
	sbpf_version: u32,
	entry_byte_offset: Option<u64>,
) -> u64 {
	let end = start.saturating_add(size).min(text_bytes.len() as u64);
	let start = start.min(end);
	let (instructions, _) =
		text_bytes[start as usize..end as usize].as_chunks::<{ SBF_INSTRUCTION_SIZE as usize }>();
	if instructions.is_empty() {
		return 0;
	}

	let lddw_tails = mark_lddw_tails(instructions);
	let mut entries = BTreeSet::new();
	entries.insert(0usize);

	if let Some(byte_off) = entry_byte_offset
		&& byte_off.is_multiple_of(SBF_INSTRUCTION_SIZE)
	{
		let idx = (byte_off / SBF_INSTRUCTION_SIZE) as usize;
		if lddw_tails.get(idx) == Some(&false) {
			entries.insert(idx);
		}
	}

	for (pc, insn) in instructions.iter().enumerate() {
		if lddw_tails[pc] {
			continue;
		}
		// Internal PC-relative call: opcode 0x85 with src == 1.
		if insn[0] == BPF_CALL_IMM && (insn[1] >> 4) == 1 {
			let imm = i32::from_le_bytes([insn[4], insn[5], insn[6], insn[7]]) as isize;
			if let Some(target) = relative_target(pc, imm, instructions.len())
				&& !lddw_tails[target]
			{
				entries.insert(target);
			}
		}
	}

	let mut workspace = StackWorkspace::new(instructions.len());
	let mut visited = vec![false; instructions.len()];
	let mut peak_stack = 0u64;

	for entry in entries {
		peak_stack = peak_stack.max(estimate_function_stack_bytes(
			instructions,
			entry,
			sbpf_version,
			&mut workspace,
			Some(&mut visited),
		));
	}

	// Recover any remaining isolated functions that sit immediately after an
	// `EXIT` instruction (e.g., indirectly called or unreferenced helpers).
	for (prev_pc, (prev_insn, &prev_is_tail)) in instructions.iter().zip(&lddw_tails).enumerate() {
		let entry = prev_pc + 1;
		if !prev_is_tail && prev_insn[0] == 0x95 && visited.get(entry) == Some(&false) {
			peak_stack = peak_stack.max(estimate_function_stack_bytes(
				instructions,
				entry,
				sbpf_version,
				&mut workspace,
				Some(&mut visited),
			));
		}
	}

	peak_stack
}

/// Estimate peak stack frame usage in bytes for a single function's byte range.
///
/// Uses a two-phase forward CFG dataflow tracker over registers `r0..=r10`
/// relative to entry `r10`: merges incoming register states at join points
/// (preserving agreed offsets and widening conflicts), halts propagation at
/// `EXIT` (`0x95`), resets caller-saved `r0..=r5` across call instructions
/// (`0x85`/`0x8d`), and skips the second 8-byte slot of `0x18` (`LDDW`).
///
/// Handles both `SBPFv1`–v4 (`sbpf_version >= 1`, bottom-up from `r10 - 4096`),
/// `SBPFv0` (`sbpf_version == 0`, top-down from `r10`), and per-path dynamic
/// frame adjustments via `add64`/`sub64 r10, imm`.
#[must_use]
pub fn estimate_stack_bytes(text_bytes: &[u8], start: u64, size: u64, sbpf_version: u32) -> u64 {
	let end = start.saturating_add(size).min(text_bytes.len() as u64);
	let start = start.min(end);
	let (instructions, _) =
		text_bytes[start as usize..end as usize].as_chunks::<{ SBF_INSTRUCTION_SIZE as usize }>();

	let mut workspace = StackWorkspace::new(instructions.len());
	estimate_function_stack_bytes(instructions, 0, sbpf_version, &mut workspace, None)
}

/// Profile an uncovered range if it contains at least one complete instruction.
fn unknown_profile(
	text_bytes: &[u8],
	start: u64,
	end: u64,
	sbpf_version: u32,
	entry_byte_offset: Option<u64>,
) -> Option<FunctionProfile> {
	let size = end.checked_sub(start)?;
	let (instruction_count, syscall_count, estimated_cu) = estimate_range(text_bytes, start, size);

	if instruction_count == 0 {
		return None;
	}

	let relative_entry = entry_byte_offset.and_then(|off| off.checked_sub(start));
	let stack_bytes =
		estimate_multi_function_stack_bytes(text_bytes, start, size, sbpf_version, relative_entry);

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

	let entry_offset = elf.entry_vaddr.checked_sub(elf.text_vaddr);

	// No symbols: report entire text as a single profile entry, while isolating
	// individual functions across `EXIT`, `e_entry`, and internal `CALL` targets
	// when estimating peak stack frame usage.
	if elf.symbols.is_empty() {
		let (instruction_count, syscall_count, estimated_cu) =
			estimate_range(&elf.text_bytes, 0, text_len);
		let stack_bytes = estimate_multi_function_stack_bytes(
			&elf.text_bytes,
			0,
			text_len,
			elf.sbpf_version,
			entry_offset,
		);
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
			entry_offset,
		));

		// Determine function size. A zero-sized symbol (common in stripped ELFs
		// that export only `entrypoint`) spans up to the next symbol or end of
		// `.text` and may encompass multiple internal helper functions.
		let inferred_range = sym.size == 0;
		let func_size = if inferred_range {
			let next_offset = elf
				.symbols
				.get(i + 1)
				.map_or(text_len, |s| s.address.saturating_sub(elf.text_vaddr));
			next_offset.saturating_sub(sym_offset)
		} else {
			sym.size
		};

		// Clamp to uncovered region to avoid double-counting.
		let func_end = sym_offset.saturating_add(func_size).min(text_len);
		let func_start = sym_offset.max(covered_up_to);
		if func_start >= func_end {
			continue;
		}
		let clamped_size = func_end - func_start;

		let (ic, sc, cu) = estimate_range(&elf.text_bytes, func_start, clamped_size);
		let stack_bytes = if inferred_range {
			estimate_multi_function_stack_bytes(
				&elf.text_bytes,
				func_start,
				clamped_size,
				elf.sbpf_version,
				entry_offset.and_then(|off| off.checked_sub(func_start)),
			)
		} else {
			estimate_stack_bytes(&elf.text_bytes, func_start, clamped_size, elf.sbpf_version)
		};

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
		entry_offset,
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
			entry_vaddr: 0x1000,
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
			// 17: conditional out-of-bounds jump ignored (falls through to 18)
			insn(0x15, 1, 0, 100, 0),
			// 18: jeq r1, 0, +1 -> jumps to index 20 with r8 = r10 + 16
			insn(0x15, 1, 0, 1, 0),
			// 19: mov r8, r1 (r1 is Unknown -> conflicts with r10 + 16 at join 20)
			insn(0xbf, 8, 1, 0, 0),
			// 20 (conflicting join): r8 widens to Unknown, stxdw [r8 - 5000] must NOT count!
			insn(0x7b, 8, 0, -5000, 0),
			// 21: exit
			insn(0x95, 0, 0, 0, 0),
		]);
		assert_eq!(estimate_stack_bytes(&text, 0, text.len() as u64, 0), 64);
	}

	#[test]
	fn stack_bytes_preserves_agreed_provenance_across_jumps_and_merges() {
		// Unconditional jump (`ja +0`) preserves r1 = r10 provenance.
		let after_ja = encode(&[
			insn(0xbf, 1, 10, 0, 0),    // mov64 r1, r10
			insn(0x05, 0, 0, 0, 0),     // ja +0 (to index 2)
			insn(0x7b, 1, 0, -5184, 0), // stxdw [r1 - 5184], r0
			insn(0x95, 0, 0, 0, 0),     // exit
		]);
		assert_eq!(
			estimate_stack_bytes(&after_ja, 0, after_ja.len() as u64, 0),
			5184
		);

		// Two branches arriving at a join with the same offset preserve provenance.
		let agreeing_join = encode(&[
			insn(0x15, 2, 0, 2, 0),     // 0: jeq r2, 0, +2 -> 3
			insn(0xbf, 1, 10, 0, 0),    // 1: mov64 r1, r10
			insn(0x05, 0, 0, 1, 0),     // 2: ja +1 -> 4
			insn(0xbf, 1, 10, 0, 0),    // 3: mov64 r1, r10
			insn(0x7b, 1, 0, -5184, 0), // 4: stxdw [r1 - 5184], r0
			insn(0x95, 0, 0, 0, 0),     // 5: exit
		]);
		assert_eq!(
			estimate_stack_bytes(&agreeing_join, 0, agreeing_join.len() as u64, 0),
			5184
		);
	}

	#[test]
	fn stack_bytes_does_not_sum_exclusive_dynamic_r10_branches() {
		// Each branch independently allocates 3072 bytes and shares a common epilogue.
		let exclusive_same = encode(&[
			insn(0x15, 2, 0, 2, 0),      // 0: jeq r2, 0, +2 -> 3
			insn(0x07, 10, 0, 0, -3072), // 1: add64 r10, -3072
			insn(0x05, 0, 0, 1, 0),      // 2: ja +1 -> 4
			insn(0x07, 10, 0, 0, -3072), // 3: add64 r10, -3072
			insn(0x7b, 10, 0, 0, 0),     // 4: stxdw [r10 + 0], r0
			insn(0x07, 10, 0, 0, 3072),  // 5: add64 r10, +3072
			insn(0x95, 0, 0, 0, 0),      // 6: exit
		]);
		assert_eq!(
			estimate_stack_bytes(&exclusive_same, 0, exclusive_same.len() as u64, 1),
			3072
		);

		// Asymmetric exclusive branches (-3072 vs -1024) widen r10 at join without summing.
		let exclusive_diff = encode(&[
			insn(0x15, 2, 0, 2, 0),      // 0: jeq r2, 0, +2 -> 3
			insn(0x07, 10, 0, 0, -3072), // 1: add64 r10, -3072
			insn(0x05, 0, 0, 1, 0),      // 2: ja +1 -> 4
			insn(0x07, 10, 0, 0, -1024), // 3: add64 r10, -1024
			insn(0x7b, 10, 0, 0, 0),     // 4: stxdw [r10 + 0], r0 (r10 widened to Unknown)
			insn(0x95, 0, 0, 0, 0),      // 5: exit
		]);
		assert_eq!(
			estimate_stack_bytes(&exclusive_diff, 0, exclusive_diff.len() as u64, 3),
			3072
		);

		// Loop adjusting r10 converges via lattice widening instead of looping forever.
		let loop_dynamic = encode(&[
			insn(0x07, 10, 0, 0, -64), // 0: add64 r10, -64
			insn(0x15, 2, 0, -2, 0),   // 1: jeq r2, 0, -2 -> back to 0
			insn(0x95, 0, 0, 0, 0),    // 2: exit
		]);
		assert_eq!(
			estimate_stack_bytes(&loop_dynamic, 0, loop_dynamic.len() as u64, 3),
			0
		);
	}

	#[test]
	fn symbol_less_analysis_isolates_functions_across_exit_and_calls() {
		// Function A (indices 0..=3): v3 local 8-byte store via r1 = r10 - 4096, exits.
		// Function B (indices 4..=8, e_entry): saves input r1 in r6, calls A, restores r1,
		// loads [r1 + 5000] (input pointer, NOT A's stack pointer!), exits.
		// Function C (indices 9..=10, unreferenced post-EXIT function): uses 16-byte local slot.
		let text = encode(&[
			// A (0..=3)
			insn(0xbf, 1, 10, 0, 0),    // 0: mov64 r1, r10
			insn(0x07, 1, 0, 0, -4096), // 1: add64 r1, -4096
			insn(0x7b, 1, 0, 0, 0),     // 2: stxdw [r1 + 0], r0 -> 8 bytes
			insn(0x95, 0, 0, 0, 0),     // 3: exit
			// B (4..=8), e_entry at 0x1000 + 32
			insn(0xbf, 6, 1, 0, 0),    // 4: mov64 r6, r1 (input pointer)
			insn(0x85, 0, 1, 0, -6),   // 5: call pc + 1 - 6 = 0 (Function A)
			insn(0xbf, 1, 6, 0, 0),    // 6: mov64 r1, r6
			insn(0x79, 0, 1, 5000, 0), // 7: ldxdw r0, [r1 + 5000] (must NOT use A's r1!)
			insn(0x95, 0, 0, 0, 0),    // 8: exit
			// C (9..=10), discovered post-EXIT
			insn(0x7b, 10, 0, -4088, 0), // 9: stxdw [r10 - 4088], r0 -> 16 bytes
			insn(0x95, 0, 0, 0, 0),      // 10: exit
		]);
		// Test A + B only first (indices 0..9): must report 8 bytes, not 5008.
		let ab_bytes = text[..9 * 8].to_vec();
		let mut elf_ab = make_elf(ab_bytes, vec![]);
		elf_ab.sbpf_version = 3;
		elf_ab.entry_vaddr = elf_ab.text_vaddr + 4 * 8;
		let result_ab = analyze_functions(&elf_ab);
		assert_eq!(result_ab.len(), 1);
		assert_eq!(result_ab[0].name, "<entire .text>");
		assert_eq!(result_ab[0].stack_bytes, 8);

		// Test A + B + post-EXIT C (including LDDW in A/B/C coverage): reports max(8, 0, 16) = 16.
		let mut elf_abc = make_elf(text, vec![]);
		elf_abc.sbpf_version = 3;
		elf_abc.entry_vaddr = elf_abc.text_vaddr + 4 * 8;
		let result_abc = analyze_functions(&elf_abc);
		assert_eq!(result_abc[0].stack_bytes, 16);

		// Non-aligned short text (< 8 bytes) returns 0 stack bytes without panicking.
		let short_elf = make_elf(vec![0u8; 5], vec![]);
		let short_result = analyze_functions(&short_elf);
		assert_eq!(short_result[0].stack_bytes, 0);

		// Symbol-less text containing an LDDW followed by an internal call skips LDDW tail.
		let lddw_and_call = encode(&[
			insn(0x18, 1, 0, 0, 0), // 0: LDDW r1
			insn(0x85, 0, 1, 0, 1), // 1: LDDW tail (must be skipped!)
			insn(0x95, 0, 0, 0, 0), // 2: exit
		]);
		let elf_lddw = make_elf(lddw_and_call, vec![]);
		assert_eq!(analyze_functions(&elf_lddw)[0].stack_bytes, 0);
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

	#[test]
	fn stack_bytes_distinguishes_access_widths_ldx_and_non_writing_opcodes() {
		// Each SBF access width (1, 2, 4, 8 bytes) directly determines v3 bottom-up size.
		let width_1 = encode(&[insn(0x72, 10, 0, -4096, 1), insn(0x95, 0, 0, 0, 0)]);
		let width_2 = encode(&[insn(0x6a, 10, 0, -4096, 1), insn(0x95, 0, 0, 0, 0)]);
		let width_4 = encode(&[insn(0x62, 10, 0, -4096, 1), insn(0x95, 0, 0, 0, 0)]);
		let width_8 = encode(&[insn(0x7a, 10, 0, -4096, 1), insn(0x95, 0, 0, 0, 0)]);
		assert_eq!(estimate_stack_bytes(&width_1, 0, 16, 3), 1);
		assert_eq!(estimate_stack_bytes(&width_2, 0, 16, 3), 2);
		assert_eq!(estimate_stack_bytes(&width_4, 0, 16, 3), 4);
		assert_eq!(estimate_stack_bytes(&width_8, 0, 16, 3), 8);

		// Non-destination-writing opcodes (conditional jump on r6) preserve r6 provenance.
		let non_writing = encode(&[
			insn(0xbf, 6, 10, 0, 0),   // mov64 r6, r10
			insn(0x15, 6, 0, 0, 0),    // jeq r6, 0, +0 (must NOT clobber r6)
			insn(0x7b, 6, 0, -128, 0), // stxdw [r6 - 128], r0
			insn(0x95, 0, 0, 0, 0),
		]);
		assert_eq!(
			estimate_stack_bytes(&non_writing, 0, non_writing.len() as u64, 0),
			128
		);

		// Writing dst == 10 via mov, lddw, ldx, or alu does NOT corrupt r10 provenance.
		let r10_preserved = encode(&[
			insn(0xbf, 10, 1, 0, 0),   // mov64 r10, r1 (ignored)
			insn(0x18, 10, 0, 0, 0),   // lddw r10 (ignored)
			insn(0x00, 0, 0, 0, 0),    // lddw tail
			insn(0x79, 10, 10, -8, 0), // ldxdw r10, [r10 - 8] (must not clear r10)
			insn(0xaf, 10, 10, 0, 0),  // xor64 r10, r10 (ignored)
			insn(0x7b, 10, 0, -96, 0), /* stxdw [r10 - 96], r0 -> relies on r10 still being Offset(0) */
			insn(0x95, 0, 0, 0, 0),
		]);
		assert_eq!(
			estimate_stack_bytes(&r10_preserved, 0, r10_preserved.len() as u64, 0),
			96
		);

		// LDX alone establishes stack size, clobbers dst < 10, and skips only caller args
		// (`src == 10 && base == 0 && off >= 0`).
		let ldx_only_and_clobber = encode(&[
			insn(0xbf, 6, 10, 0, 0),    // mov64 r6, r10
			insn(0x79, 6, 10, -256, 0), // ldxdw r6, [r10 - 256] -> records 256 & clobbers r6
			insn(0x7b, 6, 0, -5000, 0), // stxdw [r6 - 5000], r0 -> r6 was clobbered
			insn(0x95, 0, 0, 0, 0),
		]);
		assert_eq!(
			estimate_stack_bytes(
				&ldx_only_and_clobber,
				0,
				ldx_only_and_clobber.len() as u64,
				0
			),
			256
		);

		// v3 caller-arg load `[r10 + 0]` is ignored, whereas derived pointer `[r1 + 0]` and
		// dynamically adjusted `[r10 + 0]` are counted.
		let caller_arg_v3 = encode(&[
			insn(0x79, 1, 10, 0, 0),     // caller arg at [r10 + 0] (ignored)
			insn(0x7b, 10, 2, -4096, 0), // local 8-byte slot
			insn(0x95, 0, 0, 0, 0),
		]);
		assert_eq!(
			estimate_stack_bytes(&caller_arg_v3, 0, caller_arg_v3.len() as u64, 3),
			8
		);

		let derived_zero_off_ldx_v3 = encode(&[
			insn(0xbf, 1, 10, 0, 0),
			insn(0x07, 1, 0, 0, -4096),
			insn(0x79, 2, 1, 0, 0), // src == 1 != 10, off == 0 -> counts 8 bytes
			insn(0x95, 0, 0, 0, 0),
		]);
		assert_eq!(
			estimate_stack_bytes(
				&derived_zero_off_ldx_v3,
				0,
				derived_zero_off_ldx_v3.len() as u64,
				3,
			),
			8
		);

		let dynamic_base_zero_off_ldx = encode(&[
			insn(0x07, 10, 0, 0, -64), // base == -64 != 0
			insn(0x79, 2, 10, 0, 0),   // reads [r10 + 0] inside dynamic frame
			insn(0x95, 0, 0, 0, 0),
		]);
		assert_eq!(
			estimate_stack_bytes(
				&dynamic_base_zero_off_ldx,
				0,
				dynamic_base_zero_off_ldx.len() as u64,
				3,
			),
			64
		);

		// Adding 0 to a derived pointer (`next == 0`) must NOT record a v3 bottom-up access.
		let add_zero_v3 = encode(&[
			insn(0xbf, 1, 10, 0, 0),
			insn(0x07, 1, 0, 0, 0),
			insn(0x95, 0, 0, 0, 0),
		]);
		assert_eq!(
			estimate_stack_bytes(&add_zero_v3, 0, add_zero_v3.len() as u64, 3),
			0
		);

		// Copied entry frame pointer (`mov64 r1, r10; ldxdw r2, [r1 + 0]` and
		// `stxdw [r1 + 8], r2`) accesses the caller/outgoing argument area and
		// reports 0 local stack bytes on SBPFv3.
		let copied_fp_arg_access_v3 = encode(&[
			insn(0xbf, 1, 10, 0, 0),
			insn(0x79, 2, 1, 0, 0),
			insn(0x7b, 1, 2, 8, 0),
			insn(0x95, 0, 0, 0, 0),
		]);
		assert_eq!(
			estimate_stack_bytes(
				&copied_fp_arg_access_v3,
				0,
				copied_fp_arg_access_v3.len() as u64,
				3,
			),
			0
		);
	}

	#[test]
	fn cfg_edge_cases_and_multi_function_entry_discovery() {
		// Helper for raw 8-byte instruction encoding.
		let insn = |op: u8, dst: u8, src: u8, off: i16, imm: i32| -> [u8; 8] {
			let mut b = [0u8; 8];
			b[0] = op;
			b[1] = (src << 4) | (dst & 0x0f);
			b[2..4].copy_from_slice(&off.to_le_bytes());
			b[4..8].copy_from_slice(&imm.to_le_bytes());
			b
		};
		let encode = |insns: &[[u8; 8]]| -> Vec<u8> {
			let mut out = Vec::with_capacity(insns.len() * 8);
			for i in insns {
				out.extend_from_slice(i);
			}
			out
		};

		// Negative target index returns None instead of wrapping.
		assert_eq!(relative_target(0, -2, 4), None);

		// Jump targeting `index == len` (off = 0 at last instruction) must not panic,
		// and LDDW at pc = 0 must skip its tail slot and advance to pc = 2.
		let lddw_and_eof_jump = encode(&[
			insn(0x18, 1, 0, 0, 0),     // pc 0: LDDW r1, ...
			insn(0x7b, 10, 2, -512, 0), // pc 1: LDDW tail (must NOT execute)
			insn(0x7b, 10, 2, -16, 0),  // pc 2: *(u64*)(r10 - 16) = r2 -> 16 bytes
			insn(0x05, 0, 0, 0, 0),     // pc 3: JA +0 -> targets index == len (4)
		]);
		assert_eq!(
			estimate_stack_bytes(&lddw_and_eof_jump, 0, lddw_and_eof_jump.len() as u64, 0),
			16
		);

		// LDDW at the very end (`pc + 2 == len`) terminates cleanly without panic.
		let trailing_lddw = encode(&[insn(0x18, 1, 0, 0, 0), insn(0x00, 0, 0, 0, 0)]);
		assert_eq!(
			estimate_stack_bytes(&trailing_lddw, 0, trailing_lddw.len() as u64, 0),
			0
		);

		// Non-branch ST instruction with positive `off = +1` before EXIT must NOT
		// jump over EXIT into unreachable dead code (`r10 -= 256`).
		let non_branch_positive_off = encode(&[
			insn(0xbf, 1, 10, 0, 0),
			insn(0x17, 1, 0, 0, 16), // r1 = r10 - 16
			insn(0x72, 1, 0, 1, 0),  // ST *(u8*)(r1 + 1) = 0 (off = +1, NOT a jump!)
			insn(0x95, 0, 0, 0, 0),  // EXIT
			insn(0x17, 10, 0, 0, 256),
			insn(0x95, 0, 0, 0, 0),
		]);
		assert_eq!(
			estimate_stack_bytes(
				&non_branch_positive_off,
				0,
				non_branch_positive_off.len() as u64,
				0,
			),
			16
		);

		// 32-bit conditional jump (`JEQ32`, 0x16) reaches the branch target.
		let jmp32_branch = encode(&[
			insn(0x16, 1, 0, 1, 0), // pc 0: if r1 == 0 goto pc 2
			insn(0x95, 0, 0, 0, 0), // pc 1: EXIT
			insn(0x17, 10, 0, 0, 128),
			insn(0x95, 0, 0, 0, 0),
		]);
		assert_eq!(
			estimate_stack_bytes(&jmp32_branch, 0, jmp32_branch.len() as u64, 0),
			128
		);

		// `entry_byte_offset` discovers a non-zero entry not preceded by EXIT,
		// while rejecting an offset pointing at an LDDW tail.
		let entry_offset_text = encode(&[
			insn(0x05, 0, 0, 4, 0),      // pc 0: JA +4 -> pc 5 (EXIT)
			insn(0x18, 1, 0, 0, 0),      // pc 1: dead LDDW
			insn(0x7b, 10, 2, -2048, 0), // pc 2: LDDW tail trap (byte offset 16)
			insn(0xbf, 0, 0, 0, 0),      // pc 3: NOP (not EXIT!)
			insn(0x7b, 10, 2, -512, 0),  // pc 4: entry at byte offset 32 (512 bytes)
			insn(0x95, 0, 0, 0, 0),      // pc 5: EXIT
		]);
		assert_eq!(
			estimate_multi_function_stack_bytes(
				&entry_offset_text,
				0,
				entry_offset_text.len() as u64,
				0,
				Some(32),
			),
			512
		);
		assert_eq!(
			estimate_multi_function_stack_bytes(
				&entry_offset_text,
				0,
				entry_offset_text.len() as u64,
				0,
				Some(16),
			),
			0
		);

		// Internal PC-relative CALL (`0x85`, `src == 1`) discovers target `pc = 5`
		// (preceded by `JA`, not `EXIT`), while syscall CALL (`src == 0`), non-CALL
		// instructions with `src == 1`, and internal CALLs targeting an LDDW tail
		// are ignored.
		let call_layout = encode(&[
			insn(0x85, 0, 1, 0, 4),      // pc 0: internal CALL +4 -> pc 5 (256 bytes)
			insn(0x85, 0, 0, 0, 8),      // pc 1: syscall CALL +8 -> trap pc 10 if src==1 broken
			insn(0xbf, 0, 1, 0, 7),      // pc 2: mov64 src=1, imm=7 -> trap pc 10 if op broken
			insn(0x85, 0, 1, 0, 4),      // pc 3: internal CALL +4 -> pc 8 (LDDW tail trap)
			insn(0x05, 0, 0, 6, 0),      // pc 4: JA +6 -> pc 11 (EXIT), so pc 5 is NOT after EXIT
			insn(0x7b, 10, 2, -256, 0),  // pc 5: callee (256 bytes)
			insn(0x05, 0, 0, 4, 0),      // pc 6: JA +4 -> pc 11 (EXIT), so pc 7 is NOT after EXIT
			insn(0x18, 1, 0, 0, 0),      // pc 7: dead LDDW
			insn(0x7b, 10, 2, -2048, 0), // pc 8: LDDW tail trap
			insn(0xbf, 0, 0, 0, 0),      // pc 9: NOP
			insn(0x7b, 10, 2, -2048, 0), // pc 10: unreachable trap
			insn(0x95, 0, 0, 0, 0),      // pc 11: EXIT
		]);
		assert_eq!(
			estimate_multi_function_stack_bytes(&call_layout, 0, call_layout.len() as u64, 0, None),
			256
		);

		// Post-EXIT recovery:
		// 1) `pc = 0` is EXIT -> discovers unreferenced helper at `pc = 1` (384 bytes).
		let post_exit_at_zero = encode(&[
			insn(0x95, 0, 0, 0, 0),     // pc 0: EXIT
			insn(0x7b, 10, 2, -384, 0), // pc 1: 384 bytes
			insn(0x95, 0, 0, 0, 0),     // pc 2: EXIT
		]);
		assert_eq!(
			estimate_multi_function_stack_bytes(
				&post_exit_at_zero,
				0,
				post_exit_at_zero.len() as u64,
				0,
				None,
			),
			384
		);

		// 2) An LDDW tail whose first byte happens to be `0x95` must NOT trigger
		// post-EXIT recovery on the following unreachable instruction.
		let fake_exit_in_lddw_tail = encode(&[
			insn(0x05, 0, 0, 3, 0),      // pc 0: JA +3 -> pc 4
			insn(0x18, 1, 0, 0, 0),      // pc 1: dead LDDW
			insn(0x95, 0, 0, 0, 0),      // pc 2: LDDW tail starting with 0x95!
			insn(0x7b, 10, 2, -2048, 0), // pc 3: unreachable trap
			insn(0x7b, 10, 2, -32, 0),   // pc 4: real function (32 bytes)
			insn(0x95, 0, 0, 0, 0),      // pc 5: EXIT
		]);
		assert_eq!(
			estimate_multi_function_stack_bytes(
				&fake_exit_in_lddw_tail,
				0,
				fake_exit_in_lddw_tail.len() as u64,
				0,
				None,
			),
			32
		);

		// 3) An already-visited instruction immediately after an EXIT must NOT be
		// re-entered with fresh `r10 = 0` (which would inflate 8 bytes to 520).
		let visited_after_exit = encode(&[
			insn(0x07, 10, 0, 0, 512),  // pc 0: r10 += 512
			insn(0x05, 0, 0, 1, 0),     // pc 1: JA +1 -> pc 3
			insn(0x95, 0, 0, 0, 0),     // pc 2: EXIT
			insn(0x7b, 10, 2, -520, 0), // pc 3: visited with r10=+512 -> -8 (8 bytes)
			insn(0x95, 0, 0, 0, 0),     // pc 4: EXIT
		]);
		assert_eq!(
			estimate_multi_function_stack_bytes(
				&visited_after_exit,
				0,
				visited_after_exit.len() as u64,
				0,
				None,
			),
			8
		);
	}

	#[test]
	fn stack_range_joins_back_edges_and_inferred_symbol_helpers() {
		let insn = |op: u8, dst: u8, src: u8, off: i16, imm: i32| -> [u8; 8] {
			let mut b = [0u8; 8];
			b[0] = op;
			b[1] = (src << 4) | (dst & 0x0f);
			b[2..4].copy_from_slice(&off.to_le_bytes());
			b[4..8].copy_from_slice(&imm.to_le_bytes());
			b
		};
		let encode = |insns: &[[u8; 8]]| -> Vec<u8> {
			let mut out = Vec::with_capacity(insns.len() * 8);
			for i in insns {
				out.extend_from_slice(i);
			}
			out
		};

		// Direct unit coverage of `merge_reg` lattice transitions.
		let local = |offset: i64| {
			RegState::Stack {
				entry_fp: false,
				local: Some((offset, offset)),
			}
		};
		assert_eq!(merge_reg(RegState::Unknown, RegState::ENTRY_FP, true), None);
		assert_eq!(
			merge_reg(RegState::ENTRY_FP, RegState::Unknown, true),
			Some(RegState::Unknown)
		);
		assert_eq!(merge_reg(local(-64), local(-64), false), None);
		assert_eq!(
			merge_reg(
				RegState::Stack {
					entry_fp: false,
					local: Some((-3072, -1024)),
				},
				local(-2048),
				false,
			),
			None
		);
		assert_eq!(
			merge_reg(local(-1024), local(-3072), true),
			Some(RegState::Stack {
				entry_fp: false,
				local: Some((-3072, -1024)),
			})
		);
		assert_eq!(
			merge_reg(local(-3072), local(-1024), true),
			Some(RegState::Stack {
				entry_fp: false,
				local: Some((-3072, -1024)),
			})
		);
		assert_eq!(
			merge_reg(RegState::ENTRY_FP, local(-4096), true),
			Some(RegState::Stack {
				entry_fp: true,
				local: Some((-4096, -4096)),
			})
		);
		assert_eq!(
			merge_reg(local(-4096), RegState::ENTRY_FP, true),
			Some(RegState::Stack {
				entry_fp: true,
				local: Some((-4096, -4096)),
			})
		);
		assert_eq!(
			merge_reg(local(-4096), RegState::ENTRY_FP, false),
			Some(RegState::Unknown)
		);
		assert_eq!(
			merge_reg(local(-16), local(-64), false),
			Some(RegState::Unknown)
		);

		// Forward diamond: branches allocate 3072 and 1024 bytes, then after joining
		// both allocate another 2048 bytes and store through r10 -> 5120 bytes
		// (not 3072 and not 3072 + 1024 + 2048 = 6144).
		let diamond_join_v1 = encode(&[
			insn(0x15, 1, 0, 2, 0),     // pc 0: if r1 == 0 goto pc 3
			insn(0x17, 10, 0, 0, 3072), // pc 1: r10 -= 3072
			insn(0x05, 0, 0, 1, 0),     // pc 2: JA +1 -> pc 4 (join)
			insn(0x17, 10, 0, 0, 1024), // pc 3: r10 -= 1024
			insn(0x17, 10, 0, 0, 2048), // pc 4: r10 -= 2048 -> [-5120, -3072]
			insn(0x7b, 10, 2, 0, 0),    // pc 5: *(u64*)(r10 + 0) = r2
			insn(0x95, 0, 0, 0, 0),     // pc 6: EXIT
		]);
		assert_eq!(
			estimate_stack_bytes(&diamond_join_v1, 0, diamond_join_v1.len() as u64, 1),
			5120
		);

		// SBPFv3 join of entry_r10 (outgoing/caller arg) and derived local pointer
		// (`r10 - 4096`) must report 8 bytes, not 4104, for both stores and loads.
		let joined_arg_and_local_store_v3 = encode(&[
			insn(0xbf, 1, 10, 0, 0),   // pc 0: r1 = r10
			insn(0x15, 2, 0, 1, 0),    // pc 1: if r2 == 0 goto pc 3
			insn(0x17, 1, 0, 0, 4096), // pc 2: r1 -= 4096
			insn(0x7b, 1, 0, 0, 0),    // pc 3: stxdw [r1 + 0], r0
			insn(0x95, 0, 0, 0, 0),    // pc 4: EXIT
		]);
		assert_eq!(
			estimate_stack_bytes(
				&joined_arg_and_local_store_v3,
				0,
				joined_arg_and_local_store_v3.len() as u64,
				3,
			),
			8
		);

		let joined_arg_and_local_load_v3 = encode(&[
			insn(0xbf, 1, 10, 0, 0),   // pc 0: r1 = r10
			insn(0x15, 2, 0, 1, 0),    // pc 1: if r2 == 0 goto pc 3
			insn(0x17, 1, 0, 0, 4096), // pc 2: r1 -= 4096
			insn(0x79, 0, 1, 0, 0),    // pc 3: ldxdw r0, [r1 + 0]
			insn(0x95, 0, 0, 0, 0),    // pc 4: EXIT
		]);
		assert_eq!(
			estimate_stack_bytes(
				&joined_arg_and_local_load_v3,
				0,
				joined_arg_and_local_load_v3.len() as u64,
				3,
			),
			8
		);

		// Genuine overflow through the derived local alternative at a join is
		// still reported (4104 bytes) rather than suppressed by the entry_fp branch.
		let joined_genuine_overflow_v3 = encode(&[
			insn(0xbf, 1, 10, 0, 0),   // pc 0: r1 = r10
			insn(0x15, 2, 0, 1, 0),    // pc 1: if r2 == 0 goto pc 3
			insn(0x17, 1, 0, 0, 4096), // pc 2: r1 -= 4096
			insn(0x7b, 1, 0, 4096, 0), // pc 3: stxdw [r1 + 4096], r0 -> local [0, 8) -> 4104
			insn(0x95, 0, 0, 0, 0),    // pc 4: EXIT
		]);
		assert_eq!(
			estimate_stack_bytes(
				&joined_genuine_overflow_v3,
				0,
				joined_genuine_overflow_v3.len() as u64,
				3,
			),
			4104
		);

		// Restoring a derived pointer back to exact offset 0 re-establishes
		// `entry_fp` so a subsequent `[r1 + 0]` outgoing-arg write does not
		// report a false 4104-byte SBPFv3 overflow.
		let restored_fp_v3 = encode(&[
			insn(0xbf, 1, 10, 0, 0),   // pc 0: r1 = r10
			insn(0x17, 1, 0, 0, 4096), // pc 1: r1 -= 4096 (local access at -4096)
			insn(0x07, 1, 0, 0, 4096), // pc 2: r1 += 4096 -> back to entry_fp
			insn(0x7b, 1, 0, 0, 0),    // pc 3: outgoing arg write at [entry_r10 + 0]
			insn(0x95, 0, 0, 0, 0),    // pc 4: EXIT
		]);
		assert_eq!(
			estimate_stack_bytes(&restored_fp_v3, 0, restored_fp_v3.len() as u64, 3),
			0
		);

		// Shifting a joined `{ entry_fp, local: -32 }` pointer by `+16` produces a
		// derived range `[-16, +16]` (`next_min < 0`, `next_max >= 0`) and records
		// the negative side (`-16` -> 16 bytes on SBPFv0).
		let straddling_derived = encode(&[
			insn(0xbf, 1, 10, 0, 0), // pc 0: r1 = r10 (entry_fp)
			insn(0x15, 2, 0, 1, 0),  // pc 1: if r2 == 0 goto pc 3
			insn(0x17, 1, 0, 0, 32), // pc 2: r1 -= 32
			insn(0x07, 1, 0, 0, 16), // pc 3: r1 += 16 -> local [-16, +16]
			insn(0x95, 0, 0, 0, 0),  // pc 4: EXIT
		]);
		assert_eq!(
			estimate_stack_bytes(&straddling_derived, 0, straddling_derived.len() as u64, 0),
			32
		);
		assert_eq!(
			estimate_stack_bytes(&straddling_derived, 0, straddling_derived.len() as u64, 3),
			4080
		);

		// Derived pointer joining two negative offsets [-4096, -4000] then adding 0
		// preserves `next_max = -4000` for SBPFv3 bottom-up accounting (96 bytes).
		let negative_joined_derived_v3 = encode(&[
			insn(0xbf, 1, 10, 0, 0),   // pc 0: r1 = r10
			insn(0x15, 2, 0, 2, 0),    // pc 1: if r2 == 0 goto pc 4
			insn(0x17, 1, 0, 0, 4096), // pc 2: r1 -= 4096
			insn(0x05, 0, 0, 1, 0),    // pc 3: JA +1 -> pc 5
			insn(0x17, 1, 0, 0, 4000), // pc 4: r1 -= 4000
			insn(0x07, 1, 0, 0, 0),    // pc 5: r1 += 0 -> [-4096, -4000]
			insn(0x95, 0, 0, 0, 0),    // pc 6: EXIT
		]);
		assert_eq!(
			estimate_stack_bytes(
				&negative_joined_derived_v3,
				0,
				negative_joined_derived_v3.len() as u64,
				3,
			),
			96
		);

		// Back-edge loop: unchanged `r10` stays exact `[0, 0]` after the loop
		// (recording 64 bytes), while a conflicting back-edge `r1` widens to `Unknown`
		// rather than keeping an unsound interval across the loop header.
		let back_edge_loop = encode(&[
			insn(0xbf, 1, 10, 0, 0),   // pc 0: r1 = r10 (0)
			insn(0x17, 1, 0, 0, 16),   // pc 1: r1 = -16
			insn(0x15, 0, 0, 3, 0),    // pc 2 (loop header): if r0 == 0 goto pc 6
			insn(0xbf, 1, 10, 0, 0),   // pc 3: r1 = r10
			insn(0x17, 1, 0, 0, 64),   // pc 4: r1 = -64
			insn(0x05, 0, 0, -4, 0),   // pc 5: JA -4 -> pc 2 (back-edge: r1 conflicts!)
			insn(0x7b, 1, 2, -100, 0), // pc 6: r1 is Unknown after back-edge conflict (0)
			insn(0x7b, 10, 2, -64, 0), // pc 7: r10 stayed [0, 0] -> 64 bytes
			insn(0x95, 0, 0, 0, 0),    // pc 8: EXIT
		]);
		assert_eq!(
			estimate_stack_bytes(&back_edge_loop, 0, back_edge_loop.len() as u64, 0),
			64
		);

		// Conditional back-edge (`JNE`) with conflicting `r1` also widens to `Unknown`.
		let cond_back_edge_loop = encode(&[
			insn(0xbf, 1, 10, 0, 0),   // pc 0: r1 = r10
			insn(0x17, 1, 0, 0, 16),   // pc 1: r1 = -16
			insn(0x15, 0, 0, 3, 0),    // pc 2: if r0 == 0 goto pc 6
			insn(0xbf, 1, 10, 0, 0),   // pc 3: r1 = r10
			insn(0x17, 1, 0, 0, 64),   // pc 4: r1 = -64
			insn(0x55, 0, 0, -4, 0),   // pc 5: if r0 != 0 goto pc 2 (conditional back-edge!)
			insn(0x7b, 1, 2, -100, 0), // pc 6: r1 is Unknown -> 0
			insn(0x7b, 10, 2, -64, 0), // pc 7: r10 stayed [0, 0] -> 64 bytes
			insn(0x95, 0, 0, 0, 0),    // pc 8: EXIT
		]);
		assert_eq!(
			estimate_stack_bytes(&cond_back_edge_loop, 0, cond_back_edge_loop.len() as u64, 0),
			64
		);

		// Zero-sized `entrypoint` inferred range discovers internal helper called
		// across `EXIT` (5184 bytes), while an explicitly sized symbol ignores
		// unreachable dead instructions after its `EXIT`.
		let stripped_with_helper = encode(&[
			insn(0x85, 0, 1, 0, 1),      // pc 0: internal CALL +1 -> pc 2 (helper)
			insn(0x95, 0, 0, 0, 0),      // pc 1: EXIT
			insn(0x7b, 10, 0, -5184, 0), // pc 2: helper overflowing 5184 bytes
			insn(0x95, 0, 0, 0, 0),      // pc 3: EXIT
		]);
		let inferred_elf = ElfInfo {
			program_name: "stripped".to_owned(),
			text_bytes: stripped_with_helper.clone(),
			text_vaddr: 0x1000,
			text_size: stripped_with_helper.len() as u64,
			entry_vaddr: 0x1000,
			sbpf_version: 0,
			symbols: vec![Symbol {
				name: "entrypoint".to_owned(),
				address: 0x1000,
				size: 0,
			}],
			symbol_table: crate::elf::SymbolTable::Dynamic,
		};
		let inferred_funcs = analyze_functions(&inferred_elf);
		assert_eq!(inferred_funcs.len(), 1);
		assert_eq!(inferred_funcs[0].stack_bytes, 5184);

		let sized_with_dead_tail = encode(&[
			insn(0x95, 0, 0, 0, 0),      // pc 0: EXIT
			insn(0x7b, 10, 0, -2048, 0), // pc 1: dead unreachable tail inside sized symbol
		]);
		let sized_elf = ElfInfo {
			program_name: "sized".to_owned(),
			text_bytes: sized_with_dead_tail.clone(),
			text_vaddr: 0x1000,
			text_size: sized_with_dead_tail.len() as u64,
			entry_vaddr: 0x1000,
			sbpf_version: 0,
			symbols: vec![Symbol {
				name: "sized_fn".to_owned(),
				address: 0x1000,
				size: sized_with_dead_tail.len() as u64,
			}],
			symbol_table: crate::elf::SymbolTable::Full,
		};
		let sized_funcs = analyze_functions(&sized_elf);
		assert_eq!(sized_funcs.len(), 1);
		assert_eq!(sized_funcs[0].stack_bytes, 0);
	}
}
