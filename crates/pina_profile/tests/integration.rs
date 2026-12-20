//! Integration tests for the `pina_profile` crate.
//!
//! These tests build minimal synthetic SBF ELF binaries using the `object`
//! crate's write module, write them to temp files, and exercise the full
//! `profile_program` pipeline end-to-end.

use std::io::Write;
use std::path::Path;

use object::Architecture;
use object::BinaryFormat;
use object::Endianness;
use object::SectionKind;
use object::SymbolFlags;
use object::SymbolKind;
use object::SymbolScope;
use object::write::Object;
use object::write::Symbol;
use object::write::SymbolSection;
use pina_profile::OutputFormat;

/// Build a minimal SBF ELF binary with a `.text` section and optional symbols.
fn build_sbf_elf(text_size: usize, symbols: &[(&str, u64, u64)]) -> Vec<u8> {
	let mut obj = Object::new(BinaryFormat::Elf, Architecture::Sbf, Endianness::Little);

	let section = obj.add_section(Vec::new(), b".text".to_vec(), SectionKind::Text);

	// Fill .text with NOP-like bytes (0x00 repeated).
	let text_data = vec![0u8; text_size];
	obj.set_section_data(section, text_data, 8);

	for &(name, offset, size) in symbols {
		let sym_id = obj.add_symbol(Symbol {
			name: name.as_bytes().to_vec(),
			value: offset,
			size,
			kind: SymbolKind::Text,
			scope: SymbolScope::Dynamic,
			weak: false,
			section: SymbolSection::Section(section),
			flags: SymbolFlags::None,
		});
		let _ = sym_id;
	}

	obj.write()
		.unwrap_or_else(|e| panic!("failed to write ELF: {e}"))
}

/// Write bytes to a temp file and return the path.
fn write_temp_elf(data: &[u8]) -> tempfile::NamedTempFile {
	let mut file = tempfile::Builder::new()
		.suffix(".so")
		.tempfile()
		.unwrap_or_else(|e| panic!("failed to create temp file: {e}"));
	file.write_all(data)
		.unwrap_or_else(|e| panic!("failed to write temp ELF: {e}"));
	file.flush()
		.unwrap_or_else(|e| panic!("failed to flush temp ELF: {e}"));
	file
}

// =========================================================================
// End-to-end profile_program tests
// =========================================================================

#[test]
fn profile_program_with_symbols() {
	let elf_data = build_sbf_elf(160, &[("entrypoint", 0, 80), ("helper", 80, 80)]);
	let file = write_temp_elf(&elf_data);

	let profile = pina_profile::profile_program(file.path())
		.unwrap_or_else(|e| panic!("profile failed: {e}"));

	assert_eq!(profile.text_size, 160);
	assert_eq!(profile.total_instructions, 20); // 160 / 8
	assert_eq!(profile.total_cu, 20);
	assert!(!profile.functions.is_empty());

	// Both symbols should be present.
	let names: Vec<&str> = profile.functions.iter().map(|f| f.name.as_str()).collect();
	assert!(
		names.contains(&"entrypoint"),
		"missing entrypoint: {names:?}"
	);
	assert!(names.contains(&"helper"), "missing helper: {names:?}");
}

#[test]
fn profile_program_no_symbols() {
	let elf_data = build_sbf_elf(80, &[]);
	let file = write_temp_elf(&elf_data);

	let profile = pina_profile::profile_program(file.path())
		.unwrap_or_else(|e| panic!("profile failed: {e}"));

	assert_eq!(profile.text_size, 80);
	assert_eq!(profile.total_instructions, 10);
	assert_eq!(profile.functions.len(), 1);
	assert_eq!(profile.functions[0].name, "<entire .text>");
}

#[test]
fn profile_program_rejects_nonexistent_file() {
	let result = pina_profile::profile_program(Path::new("/nonexistent/path.so"));
	assert!(result.is_err());
}

#[test]
fn profile_program_rejects_non_elf() {
	let mut file = tempfile::Builder::new()
		.suffix(".so")
		.tempfile()
		.unwrap_or_else(|e| panic!("failed to create temp file: {e}"));
	file.write_all(b"this is not an ELF file")
		.unwrap_or_else(|e| panic!("write failed: {e}"));
	file.flush().unwrap_or_else(|e| panic!("flush failed: {e}"));

	let result = pina_profile::profile_program(file.path());
	assert!(result.is_err());
}

// =========================================================================
// Stripped artifacts from `cargo build-sbf`
// =========================================================================

/// A stripped `--sbf-out-dir` copy and its unstripped linker output, built
/// from `examples/counter_program`. They share one byte-identical `.text`.
fn fixture(name: &str) -> std::path::PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR"))
		.join("tests/fixtures/trace")
		.join(name)
}

/// Lay out `<target>/deploy/counter_program.so` and, optionally, an
/// intermediate under `<target>/sbpf-solana-solana/release/`.
fn cargo_target_with(intermediate: Option<&[u8]>) -> (tempfile::TempDir, std::path::PathBuf) {
	let target = tempfile::tempdir().unwrap_or_else(|e| panic!("temp dir failed: {e}"));
	let deploy = target.path().join("deploy/counter_program.so");
	std::fs::create_dir_all(deploy.parent().unwrap_or(target.path()))
		.unwrap_or_else(|e| panic!("create deploy dir failed: {e}"));
	std::fs::copy(fixture("counter_program.so"), &deploy)
		.unwrap_or_else(|e| panic!("copy stripped fixture failed: {e}"));

	if let Some(bytes) = intermediate {
		let release = target.path().join("sbpf-solana-solana/release");
		std::fs::create_dir_all(&release)
			.unwrap_or_else(|e| panic!("create release dir failed: {e}"));
		std::fs::write(release.join("counter_program.so"), bytes)
			.unwrap_or_else(|e| panic!("write intermediate failed: {e}"));
	}

	(target, deploy)
}

fn function_names(profile: &pina_profile::ProgramProfile) -> Vec<&str> {
	profile.functions.iter().map(|f| f.name.as_str()).collect()
}

#[test]
fn stripped_artifact_borrows_demangled_symbols_from_the_unstripped_build() {
	let unstripped = std::fs::read(fixture("counter_program.so.debug"))
		.unwrap_or_else(|e| panic!("read unstripped fixture failed: {e}"));
	let (_target, deploy) = cargo_target_with(Some(&unstripped));

	let profile =
		pina_profile::profile_program(&deploy).unwrap_or_else(|e| panic!("profile failed: {e}"));
	let names = function_names(&profile);

	assert!(names.contains(&"entrypoint"), "{names:?}");
	// `address_matches` is inlined by the v3 LTO build. A function that remains
	// a separate symbol proves the unstripped `.symtab` was used.
	assert!(names.contains(&"pina::cpi::invoke_system_cpi"), "{names:?}");
	assert!(
		names.iter().all(|name| !name.starts_with("_ZN")),
		"{names:?}"
	);
	assert_eq!(profile.program_name, "counter_program");
	assert_eq!(
		profile
			.functions
			.iter()
			.map(|f| f.instruction_count)
			.sum::<u64>(),
		profile.total_instructions
	);
}

#[test]
fn stripped_artifact_without_an_intermediate_uses_exported_symbols() {
	let (_target, deploy) = cargo_target_with(None);

	let profile =
		pina_profile::profile_program(&deploy).unwrap_or_else(|e| panic!("profile failed: {e}"));
	let names = function_names(&profile);

	// The v3 stripped copy has an empty dynamic symbol table, so there is no
	// exported `entrypoint` to name and the whole `.text` is one function.
	assert_eq!(names, ["<entire .text>"]);
}

#[test]
fn intermediate_at_the_same_address_with_different_text_is_skipped() {
	use object::Object as _;
	use object::ObjectSection as _;

	let mut intermediate = std::fs::read(fixture("counter_program.so.debug"))
		.unwrap_or_else(|error| panic!("read unstripped fixture: {error}"));
	let object = object::File::parse(intermediate.as_slice())
		.unwrap_or_else(|error| panic!("parse unstripped fixture: {error}"));
	let (text_offset, _) = object
		.section_by_name(".text")
		.and_then(|section| section.file_range())
		.unwrap_or_else(|| panic!("unstripped fixture must have .text bytes"));

	// Keep the section address and symbol table while changing the instructions.
	intermediate[text_offset as usize] ^= 1;
	let (_target, deploy) = cargo_target_with(Some(&intermediate));
	let profile = pina_profile::profile_program(&deploy)
		.unwrap_or_else(|error| panic!("profile failed: {error}"));
	let names = function_names(&profile);

	assert_eq!(names, ["<entire .text>"]);
}

#[test]
fn intermediate_with_different_text_is_never_used_for_symbols() {
	let unrelated = build_sbf_elf(160, &[("unrelated_function", 0, 160)]);
	let (_target, deploy) = cargo_target_with(Some(&unrelated));

	let profile =
		pina_profile::profile_program(&deploy).unwrap_or_else(|e| panic!("profile failed: {e}"));
	let names = function_names(&profile);

	assert_eq!(names, ["<entire .text>"]);
}

#[test]
fn unreadable_intermediate_is_skipped() {
	let (_target, deploy) = cargo_target_with(Some(b"not an elf"));

	let profile =
		pina_profile::profile_program(&deploy).unwrap_or_else(|e| panic!("profile failed: {e}"));

	assert_eq!(function_names(&profile), ["<entire .text>"]);
}

// =========================================================================
// Output format tests (end-to-end through write_profile)
// =========================================================================

#[test]
fn text_output_end_to_end() {
	let elf_data = build_sbf_elf(80, &[("my_func", 0, 80)]);
	let file = write_temp_elf(&elf_data);

	let profile = pina_profile::profile_program(file.path())
		.unwrap_or_else(|e| panic!("profile failed: {e}"));

	let mut buf = Vec::new();
	pina_profile::output::write_profile(&profile, OutputFormat::Text, &mut buf)
		.unwrap_or_else(|e| panic!("write failed: {e}"));

	let output = String::from_utf8(buf).unwrap_or_else(|e| panic!("non-UTF8 output: {e}"));
	assert!(
		output.contains("my_func"),
		"output should contain function name"
	);
	assert!(
		output.contains("Total estimated CU"),
		"output should contain CU summary"
	);
}

#[test]
fn json_output_end_to_end() {
	let elf_data = build_sbf_elf(80, &[("my_func", 0, 80)]);
	let file = write_temp_elf(&elf_data);

	let profile = pina_profile::profile_program(file.path())
		.unwrap_or_else(|e| panic!("profile failed: {e}"));

	let mut buf = Vec::new();
	pina_profile::output::write_profile(&profile, OutputFormat::Json, &mut buf)
		.unwrap_or_else(|e| panic!("write failed: {e}"));

	let output = String::from_utf8(buf).unwrap_or_else(|e| panic!("non-UTF8 output: {e}"));
	let parsed: serde_json::Value =
		serde_json::from_str(&output).unwrap_or_else(|e| panic!("invalid JSON: {e}"));

	assert_eq!(parsed["text_size"], 80);
	assert_eq!(parsed["total_instructions"], 10);
	assert!(parsed["functions"].is_array());
	assert!(parsed["functions"][0]["name"].as_str().is_some());
	assert_eq!(parsed["max_stack_bytes"], 0);
	assert!(parsed["stack_overflow_functions"].as_array().is_some());
}

#[test]
fn counter_program_debug_fixture_reports_empirical_sbpf_v3_stack_frames() {
	let profile = pina_profile::profile_program(&fixture("counter_program.so.debug"))
		.unwrap_or_else(|e| panic!("profile debug fixture failed: {e}"));

	let stack_of = |name: &str| {
		profile
			.functions
			.iter()
			.find(|f| f.name == name)
			.map(|f| f.stack_bytes)
	};

	assert_eq!(stack_of("entrypoint"), Some(137));
	assert_eq!(stack_of("pina::cpi::invoke_system_cpi"), Some(178));
	// 4-byte SystemInstruction::Assign tag at [r10 - 4096] + 32-byte owner
	// pubkey written through `r1 = r10 - 4092; stxdw [r1 + 24]`.
	assert_eq!(stack_of("pina::cpi::create_prefunded_account"), Some(36));
	assert_eq!(
		stack_of("pina::pda_sbf::sbf_verify_pda_short_prefix_addr"),
		Some(120)
	);
	assert_eq!(stack_of("pina::impls::log_not_writable"), Some(0));
	assert_eq!(profile.max_stack_bytes, 178);
	assert!(profile.stack_overflow_functions.is_empty());
}

#[test]
fn profile_program_records_overflowing_functions() {
	let mut obj = Object::new(BinaryFormat::Elf, Architecture::Sbf, Endianness::Little);
	let section = obj.add_section(Vec::new(), b".text".to_vec(), SectionKind::Text);
	// SBPFv0 (e_flags = 0): stxdw [r10 - 5184], r1; exit
	let mut text = Vec::new();
	let off: i16 = -5184;
	text.extend_from_slice(&[
		0x7b,
		0x1a,
		off.to_le_bytes()[0],
		off.to_le_bytes()[1],
		0,
		0,
		0,
		0,
	]);
	text.extend_from_slice(&[0x95, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
	obj.set_section_data(section, text, 8);
	obj.add_symbol(Symbol {
		name: b"overflow_fn".to_vec(),
		value: 0,
		size: 16,
		kind: SymbolKind::Text,
		scope: SymbolScope::Dynamic,
		weak: false,
		section: SymbolSection::Section(section),
		flags: SymbolFlags::None,
	});
	let bytes = obj
		.write()
		.unwrap_or_else(|error| panic!("write overflowing ELF failed: {error}"));
	let file = write_temp_elf(&bytes);

	let profile = pina_profile::profile_program(file.path())
		.unwrap_or_else(|error| panic!("profile overflowing ELF failed: {error}"));
	assert_eq!(profile.max_stack_bytes, 5184);
	assert_eq!(profile.stack_overflow_functions, vec!["overflow_fn"]);
}
