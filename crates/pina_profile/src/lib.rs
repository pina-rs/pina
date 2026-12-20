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

	let functions = sbf::analyze_functions(&elf_info);

	// Calculate totals
	let total_instructions = functions.iter().map(|f| f.instruction_count).sum();
	let total_syscalls = functions.iter().map(|f| f.syscall_count).sum();
	let total_cu = functions.iter().map(|f| f.estimated_cu).sum();
	let max_stack_bytes = functions.iter().map(|f| f.stack_bytes).max().unwrap_or(0);

	let mut profile = ProgramProfile {
		program_name: elf_info.program_name,
		binary_size: data.len() as u64,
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

	Ok(profile)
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
