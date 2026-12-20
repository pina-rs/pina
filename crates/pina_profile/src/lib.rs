//! <!-- {=cratePinaProfileOverview|trim|linePrefix:"//! ":true} -->
//! `pina_profile` provides static and trace-driven compute-unit profiling for compiled Solana SBF `.so` binaries: per-function static CU estimation from decoded SBF opcodes and syscalls, saved-baseline regression comparison (`pina profile compare`), DWARF line-table attribution from Mollusk register traces (`pina profile trace`), folded flamegraph stacks, and logical-PC exports for external sBPF bytecode verifiers.<!-- {/cratePinaProfileOverview} -->

#![allow(missing_docs)]
pub mod compare;
pub mod cost;
pub mod dwarf;
pub mod elf;
pub mod output;
pub mod sbf;
pub mod syscalls;
pub mod trace;
pub mod trace_output;
pub mod trace_report;

use std::path::Path;

pub use compare::Baseline;
pub use compare::BaselineDocument;
pub use compare::BaselineError;
pub use compare::ComparisonReport;
pub use compare::ComparisonStatus;
pub use compare::FunctionChange;
pub use compare::FunctionDelta;
pub use compare::ProgramTotals;
pub use compare::RegressionThreshold;
pub use compare::TotalsDelta;
pub use cost::DEFAULT_SBF_STACK_LIMIT;
pub use cost::DEFAULT_SBF_STACK_WARN_THRESHOLD;
pub use cost::FunctionProfile;
pub use cost::ProgramProfile;
pub use cost::check_stack_frames;
pub use output::OutputFormat;

/// Profile a compiled SBF program at the given path.
///
/// Returns a [`ProgramProfile`] containing per-function CU estimates,
/// stack-frame usage, and binary metadata.
///
/// A stripped artifact (such as `target/deploy/<lib>.so`) only exports
/// `entrypoint`, so its function names are recovered from the unstripped
/// `cargo build-sbf` intermediate when that file's `.text` is byte-identical;
/// see [`elf::unstripped_symbols`]. Otherwise the exported symbols are used.
///
/// # Errors
///
/// Returns a [`ProfileError`] if the file cannot be read, is not a valid ELF,
/// or contains no SBF text sections.
pub fn profile_program(path: &Path) -> Result<ProgramProfile, ProfileError> {
	let data = std::fs::read(path).map_err(|e| {
		ProfileError::Io {
			path: path.to_path_buf(),
			source: e,
		}
	})?;

	let mut elf_info = elf::parse_elf(&data, path)?;

	if elf_info.symbol_table == elf::SymbolTable::Dynamic
		&& let Some(symbols) = elf::unstripped_symbols(path, &elf_info)
	{
		elf_info.symbols = symbols;
		elf_info.symbol_table = elf::SymbolTable::Full;
	}

	Ok(build_program_profile(elf_info, data.len() as u64))
}

/// Profile a compiled SBF program from an in-memory ELF buffer.
///
/// Unlike [`profile_program`], this inspects `data` directly without reading
/// from disk or looking up an adjacent unstripped intermediate, ensuring callers
/// that already hashed or staged `data` inspect the exact same bytes.
///
/// # Errors
///
/// Returns a [`ProfileError`] if `data` is not a valid ELF or contains no SBF
/// text section.
pub fn profile_program_bytes(data: &[u8], path: &Path) -> Result<ProgramProfile, ProfileError> {
	let elf_info = elf::parse_elf(data, path)?;
	Ok(build_program_profile(elf_info, data.len() as u64))
}

fn build_program_profile(elf_info: elf::ElfInfo, binary_size: u64) -> ProgramProfile {
	let functions = sbf::analyze_functions(&elf_info);

	// Calculate totals
	let total_instructions = functions.iter().map(|f| f.instruction_count).sum();
	let total_syscalls = functions.iter().map(|f| f.syscall_count).sum();
	let total_cu = functions.iter().map(|f| f.estimated_cu).sum();
	let max_stack_bytes = functions.iter().map(|f| f.stack_bytes).max().unwrap_or(0);

	let mut profile = ProgramProfile {
		program_name: elf_info.program_name,
		binary_size,
		text_size: elf_info.text_size,
		total_instructions,
		total_syscalls,
		total_cu,
		max_stack_bytes,
		stack_overflow_functions: Vec::new(),
		functions,
	};
	profile.stack_overflow_functions = check_stack_frames(&profile, DEFAULT_SBF_STACK_LIMIT)
		.into_iter()
		.map(|function| function.name.clone())
		.collect();

	profile
}

/// Errors produced during profiling.
///
/// New variants can be added in a minor release, so a `match` needs a
/// wildcard arm.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ProfileError {
	#[error("IO error at {path}: {source}")]
	Io {
		path: std::path::PathBuf,
		source: std::io::Error,
	},

	#[error("Failed to parse ELF at {path}: {message}")]
	Elf {
		path: std::path::PathBuf,
		message: String,
	},

	#[error("No SBF text section found in {path}")]
	NoTextSection { path: std::path::PathBuf },

	#[error(
		"{debug:?} is not the unstripped build of {executable:?}: their .text sections differ; \
		 rebuild both together"
	)]
	DebugBuildMismatch {
		executable: std::path::PathBuf,
		debug: std::path::PathBuf,
	},
}

#[cfg(test)]
mod tests {
	use std::path::Path;

	use super::*;

	#[test]
	fn profile_program_bytes_parses_in_memory_elf() {
		let mut elf = vec![0u8; 64 + 56 + 16];
		elf[0..4].copy_from_slice(b"\x7fELF");
		elf[4] = 2; // ELFCLASS64
		elf[5] = 1; // ELFDATA2LSB
		elf[6] = 1; // EV_CURRENT
		elf[16..18].copy_from_slice(&3u16.to_le_bytes()); // ET_DYN
		elf[18..20].copy_from_slice(&263u16.to_le_bytes()); // EM_SBPF
		elf[20..24].copy_from_slice(&1u32.to_le_bytes());
		elf[24..32].copy_from_slice(&0x1000u64.to_le_bytes()); // e_entry
		elf[32..40].copy_from_slice(&64u64.to_le_bytes()); // e_phoff
		elf[48..52].copy_from_slice(&3u32.to_le_bytes()); // e_flags = SBPF v3
		elf[52..54].copy_from_slice(&64u16.to_le_bytes()); // e_ehsize
		elf[54..56].copy_from_slice(&56u16.to_le_bytes()); // e_phentsize
		elf[56..58].copy_from_slice(&1u16.to_le_bytes()); // e_phnum

		// PT_LOAD (RX) containing 2 instructions: stxdw [r10 - 4096], r0; exit
		let p = 64;
		elf[p..p + 4].copy_from_slice(&1u32.to_le_bytes()); // PT_LOAD
		elf[p + 4..p + 8].copy_from_slice(&5u32.to_le_bytes()); // PF_R | PF_X
		elf[p + 8..p + 16].copy_from_slice(&120u64.to_le_bytes()); // p_offset
		elf[p + 16..p + 24].copy_from_slice(&0x1000u64.to_le_bytes()); // p_vaddr
		elf[p + 24..p + 32].copy_from_slice(&0x1000u64.to_le_bytes()); // p_paddr
		elf[p + 32..p + 40].copy_from_slice(&16u64.to_le_bytes()); // p_filesz
		elf[p + 40..p + 48].copy_from_slice(&16u64.to_le_bytes()); // p_memsz
		elf[p + 48..p + 56].copy_from_slice(&8u64.to_le_bytes()); // p_align

		// stxdw [r10 - 4096], r0
		let mut st = [0u8; 8];
		st[0] = 0x7b;
		st[1] = 10;
		st[2..4].copy_from_slice(&(-4096i16).to_le_bytes());
		elf[120..128].copy_from_slice(&st);
		// exit
		elf[128] = 0x95;

		let profile =
			profile_program_bytes(&elf, Path::new("snapshot.so")).expect("parse in-memory ELF");
		assert_eq!(profile.program_name, "snapshot");
		assert_eq!(profile.binary_size, elf.len() as u64);
		assert_eq!(profile.max_stack_bytes, 8);
		assert!(profile.stack_overflow_functions.is_empty());
	}
}
