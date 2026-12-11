//! `pina spec` command-line behavior across all output formats, filters, and error paths.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::process::Output;

fn workspace_root() -> &'static Path {
	Path::new(env!("CARGO_MANIFEST_DIR"))
		.parent()
		.and_then(Path::parent)
		.unwrap_or(Path::new("."))
}

fn pina(args: &[&str]) -> Output {
	Command::new(env!("CARGO_BIN_EXE_pina"))
		.current_dir(workspace_root())
		.args(args)
		.output()
		.expect("run pina binary")
}

fn stdout(output: &Output) -> String {
	String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
	String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn emits_markdown_by_default_and_supports_all_five_formats() {
	let markdown = pina(&["spec", "--project", "examples/counter_program"]);
	assert!(markdown.status.success(), "{}", stderr(&markdown));
	assert!(markdown.stderr.is_empty());
	let md_text = stdout(&markdown);
	assert!(md_text.contains("# `counter_program` Spec Card"));
	assert!(md_text.contains("CounterState"));
	assert!(md_text.contains("TODO(human)"));

	let kani = pina(&[
		"spec",
		"--project",
		"examples/counter_program",
		"--format",
		"kani",
		"--instruction",
		"increment",
	]);
	assert!(kani.status.success(), "{}", stderr(&kani));
	let kani_text = stdout(&kani);
	assert!(kani_text.contains("#[kani::proof]"));
	assert!(kani_text.contains("fn verify_increment_entrypoint_guards()"));
	assert!(!kani_text.contains("fn verify_initialize_entrypoint_guards()"));

	let overlay = pina(&[
		"spec",
		"--project",
		"examples/prop_amm_program",
		"--format",
		"qedoverlay",
		"--instruction",
		"Update",
	]);
	assert!(overlay.status.success(), "{}", stderr(&overlay));
	let overlay_text = stdout(&overlay);
	assert!(overlay_text.contains("[[instruction]]"));
	assert!(overlay_text.contains("account `oracleState`"));
	assert!(overlay_text.contains("offset=34 size=8 name=price"));

	let cvlr = pina(&[
		"spec",
		"--project",
		"examples/transfer_sol_program",
		"--format",
		"cvlr",
	]);
	assert!(cvlr.status.success(), "{}", stderr(&cvlr));
	let cvlr_text = stdout(&cvlr);
	assert!(cvlr_text.contains("#[rule]"));
	assert!(cvlr_text.contains("rule_direct_transfer_invariants"));
	assert!(cvlr_text.contains("GPLv3"));

	let json = pina(&[
		"spec",
		"--project",
		"examples/migrations_program",
		"--format",
		"json",
	]);
	assert!(json.status.success(), "{}", stderr(&json));
	let parsed: serde_json::Value =
		serde_json::from_slice(&json.stdout).expect("spec --format json stdout must be JSON");
	assert_eq!(parsed["schemaVersion"], 1);
	assert_eq!(parsed["program"], "migrations_program");
	assert!(
		parsed["accounts"]
			.as_array()
			.expect("accounts array")
			.iter()
			.any(|account| account["migrationVersionBytes"].as_u64().unwrap_or(0) > 0)
	);
}

#[test]
fn writes_output_file_atomically_and_reports_errors() {
	let temp = tempfile::tempdir().expect("create temp dir");
	let output_path = temp.path().join("nested/counter-spec.md");
	let output_str = output_path.to_str().expect("utf-8 output path");

	let written = pina(&[
		"spec",
		"--project",
		"examples/counter_program",
		"--output",
		output_str,
	]);
	assert!(written.status.success(), "{}", stderr(&written));
	assert_eq!(stdout(&written).trim(), output_str);
	assert!(stderr(&written).contains("Wrote the specification for counter_program"));
	let contents = fs::read_to_string(&output_path).expect("read written spec file");
	assert!(contents.contains("# `counter_program` Spec Card"));

	// Writing to a bare filename (empty parent path) skips create_dir_all cleanly.
	let counter_abs = workspace_root().join("examples/counter_program");
	let bare = Command::new(env!("CARGO_BIN_EXE_pina"))
		.current_dir(temp.path())
		.args([
			"spec",
			"--project",
			counter_abs.to_str().expect("utf-8 counter path"),
			"--output",
			"bare.md",
		])
		.output()
		.expect("run pina with bare output filename");
	assert!(bare.status.success(), "{}", stderr(&bare));
	assert_eq!(stdout(&bare).trim(), "bare.md");
	assert!(temp.path().join("bare.md").is_file());

	let unknown_ix = pina(&[
		"spec",
		"--project",
		"examples/counter_program",
		"--instruction",
		"nonexistent_instruction",
	]);
	assert_eq!(unknown_ix.status.code(), Some(1));
	assert!(unknown_ix.stdout.is_empty());
	assert!(stderr(&unknown_ix).contains("no instruction is named"));

	let missing_project = pina(&["spec", "--project", "target/definitely-missing-program"]);
	assert_eq!(missing_project.status.code(), Some(1));
	assert!(missing_project.stdout.is_empty());

	let blocked = pina(&[
		"spec",
		"--project",
		"examples/counter_program",
		"--output",
		"Cargo.toml/spec.md",
	]);
	assert_eq!(blocked.status.code(), Some(1));
	assert!(blocked.stdout.is_empty());
}

#[cfg(unix)]
#[test]
fn refuses_symlink_output_without_modifying_target() {
	use std::os::unix::fs::symlink;

	let temp = tempfile::tempdir().expect("create temp dir");
	let victim = temp.path().join("victim.txt");
	let link = temp.path().join("spec-link.md");
	fs::write(&victim, b"do not touch").expect("write victim sentinel");
	symlink(&victim, &link).expect("create symlink");

	let output = pina(&[
		"spec",
		"--project",
		"examples/counter_program",
		"--output",
		link.to_str().expect("utf-8 link path"),
	]);
	assert_eq!(output.status.code(), Some(1));
	assert!(output.stdout.is_empty());
	assert!(stderr(&output).contains("symbolic link or reparse point"));
	assert_eq!(fs::read(&victim).expect("read victim"), b"do not touch");
}

#[cfg(target_os = "linux")]
#[test]
fn preserves_non_utf8_output_path_bytes_on_stdout() {
	// APFS and HFS+ require UTF-8 file names and reject this one with EILSEQ,
	// so the scenario only exists on a filesystem that accepts arbitrary bytes.
	use std::ffi::OsStr;
	use std::os::unix::ffi::OsStrExt;

	let temp = tempfile::tempdir().expect("create temp dir");
	let counter_abs = workspace_root().join("examples/counter_program");
	let raw_name = b"spec-\xff.md";
	let output_name = OsStr::from_bytes(raw_name);

	let output = Command::new(env!("CARGO_BIN_EXE_pina"))
		.current_dir(temp.path())
		.arg("spec")
		.arg("--project")
		.arg(&counter_abs)
		.arg("--output")
		.arg(output_name)
		.output()
		.expect("run pina with non-utf8 output path");

	assert!(output.status.success(), "{}", stderr(&output));
	let mut expected_stdout = raw_name.to_vec();
	expected_stdout.push(b'\n');
	assert_eq!(output.stdout, expected_stdout);
	let written_path = temp.path().join(output_name);
	assert!(written_path.is_file());
	let contents = fs::read_to_string(&written_path).expect("read written spec file");
	assert!(contents.contains("# `counter_program` Spec Card"));
}
