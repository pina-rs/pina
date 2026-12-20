//! Output formatting for profile results.

use std::io::Write;

use crate::cost::DEFAULT_SBF_STACK_LIMIT;
use crate::cost::ProgramProfile;
use crate::cost::check_stack_frames;

/// Output format selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
	/// Human-readable text summary.
	Text,
	/// Machine-readable JSON.
	Json,
}

/// Write the profile in the requested format using [`DEFAULT_SBF_STACK_LIMIT`].
///
/// # Errors
///
/// Returns an IO error if writing fails, or a serialization error if JSON
/// formatting fails.
pub fn write_profile(
	profile: &ProgramProfile,
	format: OutputFormat,
	writer: &mut dyn Write,
) -> Result<(), OutputError> {
	write_profile_with_stack_limit(profile, format, DEFAULT_SBF_STACK_LIMIT, writer)
}

/// Write the profile in the requested format using a custom per-function stack
/// frame `stack_limit` in bytes for text warnings and overflow summaries.
///
/// # Errors
///
/// Returns an IO error if writing fails, or a serialization error if JSON
/// formatting fails.
pub fn write_profile_with_stack_limit(
	profile: &ProgramProfile,
	format: OutputFormat,
	stack_limit: u64,
	writer: &mut dyn Write,
) -> Result<(), OutputError> {
	match format {
		OutputFormat::Text => write_text(profile, stack_limit, writer),
		OutputFormat::Json => write_json(profile, writer),
	}
}

fn write_text(
	profile: &ProgramProfile,
	stack_limit: u64,
	w: &mut dyn Write,
) -> Result<(), OutputError> {
	use std::fmt::Write as _;

	let warn_threshold = stack_limit.saturating_mul(3) / 4;
	let mut out = String::new();
	let _ = writeln!(out, "Program: {}", profile.program_name);
	let _ = writeln!(out, "Binary size: {} bytes", profile.binary_size);
	let _ = writeln!(out, "Text section: {} bytes", profile.text_size);
	let _ = writeln!(out, "Total instructions: {}", profile.total_instructions);
	let _ = writeln!(out, "Total syscalls: {}", profile.total_syscalls);
	let _ = writeln!(out, "Total estimated CU: {}", profile.total_cu);
	let _ = writeln!(
		out,
		"Max stack frame: {} / {} bytes",
		profile.max_stack_bytes, stack_limit
	);
	out.push('\n');

	if profile.functions.is_empty() {
		let _ = writeln!(out, "No functions found.");
		w.write_all(out.as_bytes())?;
		return Ok(());
	}

	// Column header.
	let _ = writeln!(
		out,
		"{:<50} {:>10} {:>8} {:>10} {:>10}",
		"Function", "Instrs", "Syscall", "Est. CU", "Stack"
	);
	let _ = writeln!(out, "{}", "-".repeat(92));

	let mut near_limit = Vec::new();
	for func in &profile.functions {
		let stack_cell = format!("{} B", func.stack_bytes);
		let marker = if func.stack_bytes > stack_limit {
			" [OVERFLOW]"
		} else if warn_threshold > 0 && func.stack_bytes >= warn_threshold {
			near_limit.push(func);
			" [WARN]"
		} else {
			""
		};
		let _ = writeln!(
			out,
			"{:<50} {:>10} {:>8} {:>10} {:>10}{marker}",
			truncate_name(&func.name, 50),
			func.instruction_count,
			func.syscall_count,
			func.estimated_cu,
			stack_cell,
		);
	}

	let overflows = check_stack_frames(profile, stack_limit);
	if !overflows.is_empty() {
		out.push('\n');
		let _ = writeln!(
			out,
			"WARNING: {} function(s) exceed the {stack_limit}-byte SBF stack frame limit:",
			overflows.len()
		);
		for func in overflows {
			let _ = writeln!(
				out,
				"  - {} ({} bytes; +{} bytes over limit)",
				func.name,
				func.stack_bytes,
				func.stack_bytes - stack_limit
			);
		}
	}

	if !near_limit.is_empty() {
		out.push('\n');
		let _ = writeln!(
			out,
			"Note: {} function(s) use >= {warn_threshold} bytes (>= 75% of the {stack_limit}-byte \
			 SBF stack frame limit):",
			near_limit.len()
		);
		for func in near_limit {
			let _ = writeln!(out, "  - {} ({} bytes)", func.name, func.stack_bytes);
		}
	}

	w.write_all(out.as_bytes())?;
	Ok(())
}

fn write_json(profile: &ProgramProfile, w: &mut dyn Write) -> Result<(), OutputError> {
	let json = serde_json::to_string_pretty(profile).map_err(OutputError::Json)?;
	write!(w, "{json}")?;
	Ok(())
}

/// Truncate a function name to fit in a column, adding `..` if needed.
pub fn truncate_name(name: &str, max_len: usize) -> String {
	if name.len() <= max_len {
		return name.to_owned();
	}

	if max_len <= 2 {
		return name.chars().take(max_len).collect();
	}

	let truncated: String = name.chars().take(max_len - 2).collect();
	format!("{truncated}..")
}

/// Errors during output formatting.
#[derive(Debug, thiserror::Error)]
pub enum OutputError {
	#[error("IO error: {0}")]
	Io(#[from] std::io::Error),

	#[error("JSON serialization error: {0}")]
	Json(serde_json::Error),
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::cost::FunctionProfile;

	fn sample_profile() -> ProgramProfile {
		ProgramProfile {
			program_name: "my_program".to_owned(),
			binary_size: 1024,
			text_size: 800,
			total_instructions: 100,
			total_syscalls: 2,
			total_cu: 298,
			max_stack_bytes: 256,
			stack_overflow_functions: Vec::new(),
			functions: vec![
				FunctionProfile {
					name: "process_instruction".to_owned(),
					offset: 0,
					size: 640,
					instruction_count: 80,
					syscall_count: 2,
					estimated_cu: 278,
					stack_bytes: 256,
				},
				FunctionProfile {
					name: "helper".to_owned(),
					offset: 640,
					size: 160,
					instruction_count: 20,
					syscall_count: 0,
					estimated_cu: 20,
					stack_bytes: 32,
				},
			],
		}
	}

	#[test]
	fn text_output_contains_program_name() {
		let profile = sample_profile();
		let mut buf = Vec::new();
		write_profile(&profile, OutputFormat::Text, &mut buf)
			.unwrap_or_else(|e| panic!("write_profile Text failed: {e}"));
		let output =
			String::from_utf8(buf).unwrap_or_else(|e| panic!("output is not valid UTF-8: {e}"));
		assert!(output.contains("my_program"));
		assert!(output.contains("1024"));
		assert!(output.contains("process_instruction"));
		assert!(output.contains("helper"));
		assert!(output.contains("Stack"));
		assert!(output.contains("256 B"));
	}

	#[test]
	fn text_output_shows_totals() {
		let profile = sample_profile();
		let mut buf = Vec::new();
		write_profile(&profile, OutputFormat::Text, &mut buf)
			.unwrap_or_else(|e| panic!("write_profile Text failed: {e}"));
		let output =
			String::from_utf8(buf).unwrap_or_else(|e| panic!("output is not valid UTF-8: {e}"));
		assert!(output.contains("Total instructions: 100"));
		assert!(output.contains("Total syscalls: 2"));
		assert!(output.contains("Total estimated CU: 298"));
		assert!(output.contains("Max stack frame: 256 / 4096 bytes"));
	}

	#[test]
	fn text_output_warns_near_limit_and_overflow_functions() {
		let profile = ProgramProfile {
			program_name: "heavy".to_owned(),
			binary_size: 2048,
			text_size: 1024,
			total_instructions: 128,
			total_syscalls: 1,
			total_cu: 227,
			max_stack_bytes: 5184,
			stack_overflow_functions: vec!["entrypoint".to_owned()],
			functions: vec![
				FunctionProfile {
					name: "entrypoint".to_owned(),
					offset: 0,
					size: 512,
					instruction_count: 64,
					syscall_count: 1,
					estimated_cu: 163,
					stack_bytes: 5184,
				},
				FunctionProfile {
					name: "near_limit_fn".to_owned(),
					offset: 512,
					size: 512,
					instruction_count: 64,
					syscall_count: 0,
					estimated_cu: 64,
					stack_bytes: 3200,
				},
			],
		};
		let mut buf = Vec::new();
		write_profile(&profile, OutputFormat::Text, &mut buf).expect("write_profile Text failed");
		let output = String::from_utf8(buf).expect("output is not valid UTF-8");
		assert!(output.contains("[OVERFLOW]"), "{output}");
		assert!(output.contains("[WARN]"), "{output}");
		assert!(
			output.contains("WARNING: 1 function(s) exceed the 4096-byte SBF stack frame limit"),
			"{output}"
		);
		assert!(
			output.contains("entrypoint (5184 bytes; +1088 bytes over limit)"),
			"{output}"
		);
		assert!(output.contains("near_limit_fn (3200 bytes)"), "{output}");
	}

	#[test]
	fn json_output_is_valid() {
		let profile = sample_profile();
		let mut buf = Vec::new();
		write_profile(&profile, OutputFormat::Json, &mut buf)
			.unwrap_or_else(|e| panic!("write_profile Json failed: {e}"));
		let output =
			String::from_utf8(buf).unwrap_or_else(|e| panic!("output is not valid UTF-8: {e}"));
		let parsed: serde_json::Value =
			serde_json::from_str(&output).unwrap_or_else(|e| panic!("Invalid JSON: {e}"));
		assert_eq!(parsed["program_name"], "my_program");
		assert_eq!(parsed["total_cu"], 298);
		assert_eq!(parsed["max_stack_bytes"], 256);
		assert!(parsed["stack_overflow_functions"].is_array());
		assert!(parsed["functions"].is_array());
	}

	#[test]
	fn empty_functions_handled() {
		let profile = ProgramProfile {
			program_name: "empty".to_owned(),
			binary_size: 0,
			text_size: 0,
			total_instructions: 0,
			total_syscalls: 0,
			total_cu: 0,
			max_stack_bytes: 0,
			stack_overflow_functions: Vec::new(),
			functions: vec![],
		};
		let mut buf = Vec::new();
		write_profile(&profile, OutputFormat::Text, &mut buf)
			.unwrap_or_else(|e| panic!("write_profile Text failed: {e}"));
		let output =
			String::from_utf8(buf).unwrap_or_else(|e| panic!("output is not valid UTF-8: {e}"));
		assert!(output.contains("No functions found."));
	}

	#[test]
	fn truncate_name_short() {
		assert_eq!(truncate_name("hello", 50), "hello");
	}

	#[test]
	fn truncate_name_exact() {
		let name = "a".repeat(50);
		assert_eq!(truncate_name(&name, 50), name);
	}

	#[test]
	fn truncate_name_long() {
		let name = "a".repeat(60);
		let result = truncate_name(&name, 50);
		assert_eq!(result.len(), 50);
		assert!(result.ends_with(".."));
	}

	#[test]
	fn json_contains_all_fields() {
		let profile = sample_profile();
		let mut buf = Vec::new();
		write_profile(&profile, OutputFormat::Json, &mut buf)
			.unwrap_or_else(|e| panic!("write_profile Json failed: {e}"));
		let output =
			String::from_utf8(buf).unwrap_or_else(|e| panic!("output is not valid UTF-8: {e}"));
		let parsed: serde_json::Value =
			serde_json::from_str(&output).unwrap_or_else(|e| panic!("JSON parsing failed: {e}"));
		assert!(parsed["binary_size"].is_number());
		assert!(parsed["text_size"].is_number());
		assert!(parsed["total_instructions"].is_number());
		assert!(parsed["max_stack_bytes"].is_number());

		let func = &parsed["functions"][0];
		assert!(func["name"].is_string());
		assert!(func["offset"].is_number());
		assert!(func["size"].is_number());
		assert!(func["instruction_count"].is_number());
		assert!(func["estimated_cu"].is_number());
		assert_eq!(func["stack_bytes"], 256);
	}

	#[test]
	fn text_output_handles_exact_stack_limit_and_zero_limit_boundaries() {
		let mut profile = sample_profile();
		profile.functions[0].stack_bytes = 4096;
		profile.functions[1].stack_bytes = 3071;
		profile.max_stack_bytes = 4096;

		let mut buf = Vec::new();
		write_profile_with_stack_limit(&profile, OutputFormat::Text, 4096, &mut buf)
			.expect("write_profile_with_stack_limit failed");
		let output = String::from_utf8(buf).expect("valid UTF-8");
		assert!(output.contains("4096 B [WARN]"), "{output}");
		assert!(!output.contains("[OVERFLOW]"), "{output}");
		assert!(!output.contains("3071 B [WARN]"), "{output}");

		// When stack_limit == 0 (warn_threshold == 0), a 0-byte function must not emit [WARN].
		profile.functions[0].stack_bytes = 0;
		profile.functions[1].stack_bytes = 0;
		profile.max_stack_bytes = 0;
		let mut zero_buf = Vec::new();
		write_profile_with_stack_limit(&profile, OutputFormat::Text, 0, &mut zero_buf)
			.expect("write_profile_with_stack_limit(0) failed");
		let zero_out = String::from_utf8(zero_buf).expect("valid UTF-8");
		assert!(!zero_out.contains("[WARN]"), "{zero_out}");
		assert!(!zero_out.contains("[OVERFLOW]"), "{zero_out}");
	}
}
