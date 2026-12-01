//! Register traces recorded by Mollusk's `register-tracing` feature.
//!
//! With `SBF_TRACE_DIR` set, `mollusk-svm` built with `register-tracing`
//! writes one set of files per top-level program invocation. Each set is named
//! by the first 16 hex digits of the SHA-256 of the register trace:
//!
//! | File                | Contents                                                     |
//! | ------------------- | ------------------------------------------------------------ |
//! | `<id>.regs`         | One `[u64; 12]` per executed instruction: `r0`–`r10`, then the program counter as an instruction index into `.text`. |
//! | `<id>.insns`        | The 8-byte relocated instruction at each traced program counter. |
//! | `<id>.program_id`   | The base58 program id.                                       |
//! | `<id>.exec.sha256`  | Lowercase hex SHA-256 of the ELF bytes the program was loaded from. |
//!
//! Every `.regs` entry is one executed SBF instruction and costs one compute
//! unit. Syscall charges are made separately by the runtime and are not part
//! of the trace. A CPI into another SBF program produces its own trace set.
//!
//! Mollusk writes the register words in host byte order. Every platform Pina
//! supports is little-endian, so they are decoded as little-endian.

use std::path::Path;
use std::path::PathBuf;

/// Number of registers Mollusk records per step: `r0`–`r10` plus the PC.
pub const REGISTERS_PER_STEP: usize = 12;

/// Index of the program counter within a recorded register set.
pub const PC_REGISTER: usize = 11;

/// Bytes per recorded register set.
pub const REGISTER_SET_BYTES: usize = REGISTERS_PER_STEP * 8;

/// Bytes per recorded SBF instruction.
pub const INSTRUCTION_BYTES: usize = 8;

/// SBF `lddw` opcode (`LD_DW_IMM`), which spans two 8-byte instruction slots.
const BPF_LD_DW_IMM: u8 = 0x18;

/// One executed SBF instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TraceStep {
	/// Registers before the instruction executed: `r0`–`r10`, then the PC.
	pub registers: [u64; REGISTERS_PER_STEP],
	/// The relocated instruction at the program counter.
	pub instruction: [u8; INSTRUCTION_BYTES],
}

impl TraceStep {
	/// The program counter, as an instruction index into `.text`.
	#[must_use]
	pub fn pc(&self) -> u64 {
		self.registers[PC_REGISTER]
	}
}

/// One top-level program invocation recorded by Mollusk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedTrace {
	/// The 16-hex-digit file stem Mollusk chose.
	pub id: String,
	/// The base58 program id, when recorded.
	pub program_id: Option<String>,
	/// SHA-256 of the loaded ELF, when Mollusk had the program bytes.
	pub executable_sha256: Option<String>,
	/// Executed instructions in order.
	pub steps: Vec<TraceStep>,
}

/// Failures reading recorded traces.
#[derive(Debug, thiserror::Error)]
pub enum TraceError {
	#[error("failed to read trace data at {path:?}: {source}")]
	Io {
		path: PathBuf,
		source: std::io::Error,
	},

	#[error("trace {path:?} is malformed: {message}")]
	Malformed { path: PathBuf, message: String },
}

/// Read every trace set in `directory`, ordered by id.
///
/// Tests run in parallel, so recording order is not reproducible; ordering by
/// id keeps the result identical for identical recordings.
///
/// # Errors
///
/// Returns [`TraceError::Io`] when the directory or a required file cannot be
/// read and [`TraceError::Malformed`] when a `.regs`/`.insns` pair is
/// truncated or inconsistent.
pub fn read_trace_dir(directory: &Path) -> Result<Vec<RecordedTrace>, TraceError> {
	let entries = std::fs::read_dir(directory)
		.and_then(|entries| {
			entries
				.map(|entry| entry.map(|entry| entry.path()))
				.collect::<Result<Vec<_>, _>>()
		})
		.map_err(|source| {
			TraceError::Io {
				path: directory.to_path_buf(),
				source,
			}
		})?;
	let mut sets: Vec<(String, PathBuf)> = entries
		.into_iter()
		.filter_map(|path| Some((trace_id(&path)?.to_owned(), path)))
		.collect();

	sets.sort();
	sets.into_iter()
		.map(|(id, regs_path)| read_trace_set(directory, id, &regs_path))
		.collect()
}

/// The trace id of a `<id>.regs` path.
fn trace_id(path: &Path) -> Option<&str> {
	if path.extension()? != "regs" {
		return None;
	}

	path.file_stem()?.to_str()
}

fn read_trace_set(
	directory: &Path,
	id: String,
	regs_path: &Path,
) -> Result<RecordedTrace, TraceError> {
	let insns_path = directory.join(format!("{id}.insns"));
	let registers = read_required(regs_path)?;
	let instructions = read_required(&insns_path)?;
	let steps = parse_steps(&registers, &instructions).map_err(|message| {
		TraceError::Malformed {
			path: regs_path.to_path_buf(),
			message,
		}
	})?;

	Ok(RecordedTrace {
		program_id: read_optional(&directory.join(format!("{id}.program_id")))?,
		executable_sha256: read_optional(&directory.join(format!("{id}.exec.sha256")))?,
		id,
		steps,
	})
}

fn read_required(path: &Path) -> Result<Vec<u8>, TraceError> {
	std::fs::read(path).map_err(|source| {
		TraceError::Io {
			path: path.to_path_buf(),
			source,
		}
	})
}

/// Read a small text companion file, treating a missing file as absent.
fn read_optional(path: &Path) -> Result<Option<String>, TraceError> {
	match std::fs::read_to_string(path) {
		Ok(text) => Ok(Some(text.trim().to_owned())),
		Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(None),
		Err(source) => {
			Err(TraceError::Io {
				path: path.to_path_buf(),
				source,
			})
		}
	}
}

/// Decode a `.regs`/`.insns` pair into steps.
///
/// # Errors
///
/// Returns a description of the problem when either buffer has a partial
/// record or the two disagree on the number of executed instructions.
pub fn parse_steps(registers: &[u8], instructions: &[u8]) -> Result<Vec<TraceStep>, String> {
	let (register_sets, partial_set) = registers.as_chunks::<REGISTER_SET_BYTES>();
	let (instruction_words, partial_word) = instructions.as_chunks::<INSTRUCTION_BYTES>();

	if !partial_set.is_empty() {
		return Err(format!(
			"register data is {} bytes, not a multiple of {REGISTER_SET_BYTES}",
			registers.len()
		));
	}

	if !partial_word.is_empty() {
		return Err(format!(
			"instruction data is {} bytes, not a multiple of {INSTRUCTION_BYTES}",
			instructions.len()
		));
	}

	if register_sets.len() != instruction_words.len() {
		return Err(format!(
			"{} register sets but {} instructions",
			register_sets.len(),
			instruction_words.len()
		));
	}

	let steps = register_sets
		.iter()
		.zip(instruction_words)
		.map(|(register_set, instruction)| {
			let (words, _) = register_set.as_chunks::<8>();
			let mut registers = [0_u64; REGISTERS_PER_STEP];

			for (register, word) in registers.iter_mut().zip(words) {
				*register = u64::from_le_bytes(*word);
			}

			TraceStep {
				registers,
				instruction: *instruction,
			}
		})
		.collect();

	Ok(steps)
}

/// Mapping between raw 8-byte `.text` instruction slot indices (recorded in
/// Mollusk register traces) and logical instruction indices (where 16-byte
/// `lddw` instructions occupy one index instead of two slots).
///
/// External sBPF bytecode verifiers such as `qedsvm` index decoded
/// instructions logically, so raw slot PCs drift from logical PCs after any
/// two-slot `lddw` instruction (such as loading a 64-bit immediate program ID).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogicalPcMap {
	slot_to_logical: Vec<u64>,
	has_wide_instructions: bool,
}

impl LogicalPcMap {
	/// Build a slot-to-logical PC mapping from raw `.text` section bytes.
	#[must_use]
	pub fn from_text(text_bytes: &[u8]) -> Self {
		let (slots, _) = text_bytes.as_chunks::<INSTRUCTION_BYTES>();
		let mut slot_to_logical = Vec::with_capacity(slots.len());
		let mut has_wide_instructions = false;
		let mut logical = 0_u64;
		let mut continuation_of: Option<u64> = None;

		for (slot, raw) in slots.iter().enumerate() {
			if let Some(previous_logical) = continuation_of.take() {
				slot_to_logical.push(previous_logical);
				continue;
			}

			let current_logical = logical;
			slot_to_logical.push(current_logical);
			logical += 1;

			if raw[0] == BPF_LD_DW_IMM && slot + 1 < slots.len() {
				has_wide_instructions = true;
				continuation_of = Some(current_logical);
			}
		}

		Self {
			slot_to_logical,
			has_wide_instructions,
		}
	}

	/// Build a slot-to-logical PC mapping from a compiled SBF ELF binary.
	///
	/// # Errors
	///
	/// Returns [`crate::ProfileError`] when `path` cannot be read or parsed as
	/// an SBF ELF with a `.text` section.
	pub fn from_elf(path: &Path) -> Result<Self, crate::ProfileError> {
		let bytes = std::fs::read(path).map_err(|source| {
			crate::ProfileError::Io {
				path: path.to_path_buf(),
				source,
			}
		})?;
		let elf_info = crate::elf::parse_elf(&bytes, path)?;

		Ok(Self::from_text(&elf_info.text_bytes))
	}

	/// Convert a raw 8-byte instruction slot index into its logical index.
	#[must_use]
	pub fn slot_to_logical(&self, slot: u64) -> Option<u64> {
		usize::try_from(slot)
			.ok()
			.and_then(|index| self.slot_to_logical.get(index).copied())
	}

	/// Whether `.text` contained any two-slot `lddw` (`0x18`) instructions.
	#[must_use]
	pub fn has_wide_instructions(&self) -> bool {
		self.has_wide_instructions
	}
}

/// Convert a recorded trace's slot PCs into logical instruction indices.
///
/// # Errors
///
/// Returns [`TraceError::Malformed`] when any step records a PC outside the
/// binary's `.text` section.
pub fn logical_pcs(
	trace: &RecordedTrace,
	pc_map: &LogicalPcMap,
	binary_path: &Path,
) -> Result<Vec<u64>, TraceError> {
	trace
		.steps
		.iter()
		.enumerate()
		.map(|(step_index, step)| {
			let slot = step.pc();
			pc_map.slot_to_logical(slot).ok_or_else(|| {
				TraceError::Malformed {
					path: binary_path.to_path_buf(),
					message: format!(
						"trace {} step {step_index} recorded PC {slot} outside .text",
						trace.id
					),
				}
			})
		})
		.collect()
}

/// Format logical program counters as a `.pcs` trace file: optional `#`-prefixed
/// metadata comment lines followed by one decimal PC per line.
///
/// Blank lines and `#`-prefixed comments are skipped by external bytecode
/// verifiers such as `qedrecover` and `qedlift`.
#[must_use]
pub fn format_pcs(pcs: &[u64], comments: &[&str]) -> String {
	use std::fmt::Write as _;

	let mut output = String::with_capacity(pcs.len() * 6 + comments.len() * 48);

	for comment in comments {
		let sanitized = comment.replace(['\r', '\n'], " ");
		let _ = writeln!(output, "# {sanitized}");
	}

	for pc in pcs {
		let _ = writeln!(output, "{pc}");
	}

	output
}

#[cfg(test)]
mod tests {
	use super::*;

	fn ok<T, E: std::fmt::Display>(result: Result<T, E>, what: &str) -> T {
		result.unwrap_or_else(|error| panic!("{what}: {error}"))
	}

	fn some<T>(option: Option<T>, what: &str) -> T {
		option.unwrap_or_else(|| panic!("{what}"))
	}

	fn encode(steps: &[([u64; REGISTERS_PER_STEP], [u8; 8])]) -> (Vec<u8>, Vec<u8>) {
		let mut registers = Vec::new();
		let mut instructions = Vec::new();

		for (step_registers, instruction) in steps {
			for register in step_registers {
				registers.extend_from_slice(&register.to_le_bytes());
			}
			instructions.extend_from_slice(instruction);
		}

		(registers, instructions)
	}

	fn registers_with_pc(pc: u64) -> [u64; REGISTERS_PER_STEP] {
		let mut registers = [0; REGISTERS_PER_STEP];
		registers[1] = 0x4_0000_0000;
		registers[PC_REGISTER] = pc;
		registers
	}

	#[test]
	fn parse_steps_decodes_registers_and_instructions() {
		let exit = [0x95, 0, 0, 0, 0, 0, 0, 0];
		let (registers, instructions) = encode(&[(registers_with_pc(7), exit)]);
		let steps = ok(
			parse_steps(&registers, &instructions),
			"valid trace rejected",
		);

		assert_eq!(steps.len(), 1);
		assert_eq!(steps[0].pc(), 7);
		assert_eq!(steps[0].registers[1], 0x4_0000_0000);
		assert_eq!(steps[0].instruction, exit);
	}

	#[test]
	fn parse_steps_rejects_truncated_and_inconsistent_data() {
		let (registers, instructions) = encode(&[(registers_with_pc(0), [0x95; 8])]);

		let truncated_registers = parse_steps(&registers[..95], &instructions)
			.expect_err("partial register set must be rejected");
		assert!(truncated_registers.contains("not a multiple of 96"));

		let truncated_instructions = parse_steps(&registers, &instructions[..7])
			.expect_err("partial instruction must be rejected");
		assert!(truncated_instructions.contains("not a multiple of 8"));

		let mismatched = parse_steps(&registers, &[instructions.clone(), instructions].concat())
			.expect_err("count mismatch must be rejected");
		assert_eq!(mismatched, "1 register sets but 2 instructions");
	}

	#[test]
	fn read_trace_dir_reads_sets_with_optional_companions() {
		let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("temp dir: {error}"));
		let (registers, instructions) = encode(&[(registers_with_pc(3), [0x95; 8])]);
		let write = |name: &str, bytes: &[u8]| {
			ok(std::fs::write(directory.path().join(name), bytes), name);
		};
		write("00000000000000aa.regs", &registers);
		write("00000000000000aa.insns", &instructions);
		write("00000000000000aa.program_id", b"Program1111\n");
		write("00000000000000aa.exec.sha256", b"abc123");
		write("00000000000000bb.regs", &registers);
		write("00000000000000bb.insns", &instructions);
		write("program_ids.map", b"ignored");

		let traces = ok(read_trace_dir(directory.path()), "read traces");
		let find = |id: &str| traces.iter().find(|trace| trace.id == id);
		let with_companions = some(find("00000000000000aa"), "trace aa missing");
		let without_companions = some(find("00000000000000bb"), "trace bb missing");

		assert_eq!(traces.len(), 2);
		assert_eq!(with_companions.program_id.as_deref(), Some("Program1111"));
		assert_eq!(with_companions.executable_sha256.as_deref(), Some("abc123"));
		assert_eq!(with_companions.steps[0].pc(), 3);
		assert_eq!(without_companions.program_id, None);
		assert_eq!(without_companions.executable_sha256, None);
	}

	#[test]
	fn read_trace_dir_reports_missing_and_malformed_files() {
		let missing_directory = read_trace_dir(Path::new("/nonexistent/pina-trace"))
			.expect_err("missing directory must fail");
		assert!(matches!(missing_directory, TraceError::Io { .. }));

		let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("temp dir: {error}"));
		let regs = directory.path().join("0000000000000001.regs");
		ok(std::fs::write(regs, [0_u8; 96]), "write regs");
		let missing_instructions =
			read_trace_dir(directory.path()).expect_err("missing .insns must fail");
		assert!(
			missing_instructions.to_string().contains(".insns"),
			"{missing_instructions}"
		);

		let insns = directory.path().join("0000000000000001.insns");
		ok(std::fs::write(insns, [0_u8; 3]), "write insns");
		let malformed = read_trace_dir(directory.path()).expect_err("truncated .insns must fail");
		assert!(
			matches!(malformed, TraceError::Malformed { .. }),
			"{malformed}"
		);
	}

	#[test]
	fn read_optional_reports_unreadable_companions() {
		let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("temp dir: {error}"));
		// A directory where a companion file is expected cannot be read as text.
		let error = read_optional(directory.path()).expect_err("directory read must fail");

		assert!(matches!(error, TraceError::Io { .. }));
	}

	#[test]
	fn logical_pc_map_tracks_single_and_wide_instructions() {
		let nop = [0xb7, 0, 0, 0, 0, 0, 0, 0];
		let lddw_lo = [BPF_LD_DW_IMM, 1, 0, 0, 1, 0, 0, 0];
		let lddw_hi = [0, 0, 0, 0, 2, 0, 0, 0];
		let exit = [0x95, 0, 0, 0, 0, 0, 0, 0];

		let narrow_text = [nop, exit].concat();
		let narrow_map = LogicalPcMap::from_text(&narrow_text);
		assert!(!narrow_map.has_wide_instructions());
		assert_eq!(narrow_map.slot_to_logical(0), Some(0));
		assert_eq!(narrow_map.slot_to_logical(1), Some(1));
		assert_eq!(narrow_map.slot_to_logical(2), None);

		// Slot 0 = nop (logical 0), slots 1..=2 = lddw (logical 1), slot 3 = exit (logical 2).
		let wide_text = [nop, lddw_lo, lddw_hi, exit].concat();
		let wide_map = LogicalPcMap::from_text(&wide_text);
		assert!(wide_map.has_wide_instructions());
		assert_eq!(wide_map.slot_to_logical(0), Some(0));
		assert_eq!(wide_map.slot_to_logical(1), Some(1));
		assert_eq!(wide_map.slot_to_logical(2), Some(1));
		assert_eq!(wide_map.slot_to_logical(3), Some(2));
		assert_eq!(wide_map.slot_to_logical(4), None);

		// A trailing lone lddw slot does not panic or read out of bounds.
		let trailing_lddw = LogicalPcMap::from_text(&lddw_lo);
		assert!(!trailing_lddw.has_wide_instructions());
		assert_eq!(trailing_lddw.slot_to_logical(0), Some(0));
	}

	#[test]
	fn logical_pc_map_from_elf_handles_valid_and_invalid_inputs() {
		let fixture =
			Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/trace/counter_program.so");
		let map = ok(LogicalPcMap::from_elf(&fixture), "parse fixture ELF");
		assert!(map.has_wide_instructions());
		assert_eq!(map.slot_to_logical(0), Some(0));
		assert_eq!(map.slot_to_logical(3), Some(3));
		assert_eq!(map.slot_to_logical(4), Some(3));
		assert_eq!(map.slot_to_logical(5), Some(4));

		let missing = LogicalPcMap::from_elf(Path::new("/nonexistent/program.so"))
			.expect_err("missing ELF must fail");
		assert!(matches!(missing, crate::ProfileError::Io { .. }));
	}

	#[test]
	fn logical_pcs_maps_steps_and_rejects_out_of_bounds_pc() {
		let nop = [0xb7, 0, 0, 0, 0, 0, 0, 0];
		let lddw_lo = [BPF_LD_DW_IMM, 1, 0, 0, 1, 0, 0, 0];
		let lddw_hi = [0, 0, 0, 0, 2, 0, 0, 0];
		let exit = [0x95, 0, 0, 0, 0, 0, 0, 0];
		let map = LogicalPcMap::from_text(&[nop, lddw_lo, lddw_hi, exit].concat());

		let trace = RecordedTrace {
			id: "00000000000000aa".to_owned(),
			program_id: None,
			executable_sha256: None,
			steps: vec![
				TraceStep {
					registers: registers_with_pc(0),
					instruction: nop,
				},
				TraceStep {
					registers: registers_with_pc(1),
					instruction: lddw_lo,
				},
				TraceStep {
					registers: registers_with_pc(3),
					instruction: exit,
				},
			],
		};

		let mapped = ok(
			logical_pcs(&trace, &map, Path::new("demo.so")),
			"valid trace must map",
		);
		assert_eq!(mapped, vec![0, 1, 2]);

		let oob_trace = RecordedTrace {
			steps: vec![TraceStep {
				registers: registers_with_pc(99),
				instruction: exit,
			}],
			..trace
		};
		let error = logical_pcs(&oob_trace, &map, Path::new("demo.so"))
			.expect_err("out-of-bounds PC must fail");
		assert!(
			matches!(error, TraceError::Malformed { .. })
				&& error.to_string().contains("PC 99 outside .text"),
			"{error}"
		);
	}

	#[test]
	fn format_pcs_renders_comments_and_decimal_pcs() {
		let rendered = format_pcs(&[0, 1, 42], &["program: counter", "note:\nwith\rnewline"]);
		assert_eq!(
			rendered,
			"# program: counter\n# note: with newline\n0\n1\n42\n"
		);
		assert_eq!(format_pcs(&[7], &[]), "7\n");
	}
}
