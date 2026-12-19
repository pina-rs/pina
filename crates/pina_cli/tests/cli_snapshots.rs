use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use insta_cmd::assert_cmd_snapshot;
use tempfile::TempDir;

#[cfg(unix)]
mod support;

fn workspace_root() -> &'static Path {
	Path::new(env!("CARGO_MANIFEST_DIR"))
		.parent()
		.and_then(|path| path.parent())
		.unwrap_or_else(|| Path::new("."))
}

fn snapshot_temp_root() -> PathBuf {
	workspace_root()
		.join("target")
		.join("pina-cli-snapshot-temp")
}

fn reset_snapshot_dir(name: &str) -> PathBuf {
	// Keep snapshot scratch space inside the workspace so recorded argument
	// paths are the same relative form on every machine and CI runner; a
	// system temp directory leaks absolute, environment-specific paths into
	// the snapshots.
	let path = snapshot_temp_root().join(name);
	// A stale directory that cannot be removed would otherwise surface later as
	// a confusing "refusing to overwrite" failure in an unrelated assertion.
	match fs::remove_dir_all(&path) {
		Ok(()) => {}
		Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
		Err(error) => {
			panic!(
				"failed to clear snapshot temp directory {}: {error}",
				path.display()
			)
		}
	}
	fs::create_dir_all(&path).unwrap_or_else(|error| {
		panic!(
			"failed to create snapshot temp directory {}: {error}",
			path.display()
		)
	});
	path
}

/// Recursively copy a generated client tree into a fixture destination.
fn copy_tree(source: &Path, destination: &Path) -> std::io::Result<()> {
	fs::create_dir_all(destination)?;
	for entry in fs::read_dir(source)? {
		let entry = entry?;
		let target = destination.join(entry.file_name());
		if entry.file_type()?.is_dir() {
			copy_tree(&entry.path(), &target)?;
		} else {
			fs::copy(entry.path(), &target)?;
		}
	}
	Ok(())
}

fn workspace_relative(path: &Path) -> String {
	path.strip_prefix(workspace_root())
		.unwrap_or(path)
		.to_string_lossy()
		.replace('\\', "/")
}

fn create_fake_npx(temp_dir: &Path) -> String {
	#[cfg(unix)]
	{
		let path = temp_dir.join("fake-npx.sh");
		support::write_executable(&path, "#!/usr/bin/env bash\nset -euo pipefail\nexit 0\n")
			.unwrap();
		return workspace_relative(&path);
	}

	#[cfg(windows)]
	{
		let path = temp_dir.join("fake-npx.cmd");
		fs::write(&path, "@echo off\r\nexit /b 0\r\n").unwrap_or_else(|error| {
			panic!(
				"failed to write fake npx script {}: {error}",
				path.display()
			)
		});
		workspace_relative(&path)
	}
}

#[cfg(unix)]
fn create_executable(path: &Path, contents: &str) {
	support::write_executable(path, contents).unwrap();
}

/// A throwaway Pina project wired to fake `cargo` and `surfpool` scripts.
///
/// Workflow tests assert on the recorded command log rather than on snapshot
/// paths, so each fixture lives in its own uniquely named directory. Two test
/// runs in the same checkout (a pre-push hook next to an editor test runner,
/// for example) therefore never delete or overwrite each other's fixtures.
/// The directory is removed when `dir` is dropped.
#[cfg(unix)]
struct FakeWorkflowProject {
	dir: TempDir,
	project: PathBuf,
	manifest: PathBuf,
	target: PathBuf,
	log: PathBuf,
}

#[cfg(unix)]
fn create_fake_workflow_project(name: &str) -> FakeWorkflowProject {
	let root = snapshot_temp_root();
	fs::create_dir_all(&root)
		.unwrap_or_else(|error| panic!("failed to create {}: {error}", root.display()));
	let dir = tempfile::Builder::new()
		.prefix(&format!("{}-", name.replace(' ', "-")))
		.tempdir_in(&root)
		.unwrap_or_else(|error| panic!("failed to create the {name} fixture directory: {error}"));
	let project = dir.path().to_path_buf();
	let manifest = project.join("Cargo.toml");
	let target = project.join("target");
	let cargo = project.join("fake-cargo.sh");
	let log = project.join("commands.log");
	pina_cli::init_project(&project, "test_program", false)
		.unwrap_or_else(|error| panic!("failed to create fake Pina project: {error}"));
	// These snapshots exercise the Surfpool workflow wiring, so the fixture
	// keeps a minimal `pina.toml` and records no migration policy.
	fs::write(project.join("pina.toml"), "[project]\nprogram = \".\"\n")
		.unwrap_or_else(|error| panic!("failed to write the fixture config: {error}"));
	let cargo_toml = fs::read_to_string(&manifest)
		.unwrap_or_else(|error| panic!("failed to read {}: {error}", manifest.display()));
	fs::write(&manifest, format!("{cargo_toml}\n[workspace]\n"))
		.unwrap_or_else(|error| panic!("failed to isolate {}: {error}", manifest.display()));
	create_executable(
		&cargo,
		r#"#!/usr/bin/env bash
set -euo pipefail
printf 'cargo' >> "$PINA_FAKE_LOG"
printf ' %q' "$@" >> "$PINA_FAKE_LOG"
printf '\n' >> "$PINA_FAKE_LOG"
case "${1:-}" in
	metadata)
		exec cargo "$@"
		;;
	build-sbf)
		mkdir -p "$PINA_FAKE_TARGET/sbf-build"
		: > "$PINA_FAKE_TARGET/sbf-build/test_program.so"
		;;
	test)
		if [[ "${PINA_COMPATIBILITY:-}" == "1" ]]; then
			printf 'compatibility enabled\n' >> "$PINA_FAKE_LOG"
		fi
		if [[ " $* " == *" --lib "* ]]; then
			test -f "${PINA_SBF_ARTIFACT:?}"
			printf 'artifact %s\n' "$PINA_SBF_ARTIFACT" >> "$PINA_FAKE_LOG"
		fi
		# A recording run must measure the artifact it just built, under the
		# project's own program name.
		if [[ -n "${PINA_CU_RECORD_FILE:-}" ]]; then
			test -z "${PINA_CU_MANIFEST:-}"
			printf 'recording %s\n' "${PINA_CU_PROGRAM:?}" >> "$PINA_FAKE_LOG"
			printf '%s\n' "${PINA_FAKE_SAMPLES:-}" >> "$PINA_CU_RECORD_FILE"
		fi
		exit "${PINA_FAKE_TEST_STATUS:-0}"
		;;
	*) exit 91 ;;
esac
"#,
	);
	FakeWorkflowProject {
		dir,
		project,
		manifest,
		target,
		log,
	}
}

#[test]
fn root_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.arg("--help");
	assert_cmd_snapshot!("root_help", command);
}

#[test]
fn explain_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["explain", "--help"]);
	assert_cmd_snapshot!("explain_help", command);
}

#[test]
fn build_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["build", "--help"]);
	assert_cmd_snapshot!("build_help", command);
}

#[test]
fn lint_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["lint", "--help"]);
	assert_cmd_snapshot!("lint_help", command);
}

#[test]
fn locks_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["locks", "--help"]);
	assert_cmd_snapshot!("locks_help", command);
}

#[test]
fn map_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["map", "--help"]);
	assert_cmd_snapshot!("map_help", command);
}

#[test]
fn spec_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["spec", "--help"]);
	assert_cmd_snapshot!("spec_help", command);
}

#[test]
fn generate_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["generate", "--help"]);
	assert_cmd_snapshot!("generate_help", command);
}

#[test]
fn cpi_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["cpi", "--help"]);
	assert_cmd_snapshot!("cpi_help", command);
}

#[test]
fn idl_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["idl", "--help"]);
	assert_cmd_snapshot!("idl_help", command);
}

#[test]
fn idl_generate_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["idl", "generate", "--help"]);
	assert_cmd_snapshot!("idl_generate_help", command);
}

#[test]
fn idl_fetch_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["idl", "fetch", "--help"]);
	assert_cmd_snapshot!("idl_fetch_help", command);
}

#[test]
fn idl_diff_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["idl", "diff", "--help"]);
	assert_cmd_snapshot!("idl_diff_help", command);
}

#[test]
fn idl_publish_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["idl", "publish", "--help"]);
	assert_cmd_snapshot!("idl_publish_help", command);
}

#[test]
fn docs_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["docs", "--help"]);
	assert_cmd_snapshot!("docs_help", command);
}

#[test]
fn docs_index_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.arg("docs");
	assert_cmd_snapshot!("docs_index", command);
}

#[test]
fn docs_unknown_topic_error_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["docs", "unknown-topic"]);
	assert_cmd_snapshot!("docs_unknown_topic_error", command);
}

#[test]
fn docs_reject_a_topic_that_is_not_a_file_name() {
	// `pina docs` joins the topic into `<topic>.t.md` under the templates
	// directory, so a topic carrying a parent reference could read outside it.
	// The command reduces the topic to its file name and refuses one that has
	// none, which is the `..` and root cases.
	for topic in ["..", "/"] {
		let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
		command.args(["docs", topic]);
		let output = command
			.output()
			.unwrap_or_else(|error| panic!("failed to run pina docs: {error}"));

		assert!(!output.status.success(), "`{topic}` must be refused");
		let stderr = String::from_utf8_lossy(&output.stderr);
		assert!(
			stderr.contains("is not a valid file name"),
			"`{topic}` must report the invalid name: {stderr}"
		);
	}
}

#[test]
fn docs_reduce_a_traversing_topic_to_its_file_name() {
	// The parent reference is stripped rather than followed, so the lookup
	// stays a direct child of the template directory and simply misses.
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["docs", "../secrets"]);
	let output = command
		.output()
		.unwrap_or_else(|error| panic!("failed to run pina docs: {error}"));

	assert!(!output.status.success());
	let stderr = String::from_utf8_lossy(&output.stderr);
	assert!(
		stderr.contains("Topic `secrets` not found"),
		"the parent reference must be stripped, not followed: {stderr}"
	);
	assert!(
		!stderr.contains("not a valid file name"),
		"a basenameable topic is not an invalid name: {stderr}"
	);
}

#[test]
fn docs_load_bundled_and_custom_topics() {
	for (topic, expected) in [
		("pina-idl", "Pina IDL"),
		("pina-overview", "Pina Overview"),
		("pina-validation", "Pina Validation"),
	] {
		let bundled = Command::new(env!("CARGO_BIN_EXE_pina"))
			.args(["docs", topic])
			.output()
			.unwrap_or_else(|error| panic!("failed to load bundled docs: {error}"));
		assert!(bundled.status.success());
		assert!(String::from_utf8_lossy(&bundled.stdout).contains(expected));
	}

	let templates = reset_snapshot_dir("custom_docs");
	fs::write(templates.join("local.t.md"), "# Local Pina docs\n")
		.unwrap_or_else(|error| panic!("failed to write custom docs: {error}"));
	let custom = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["docs", "local"])
		.env("PINA_TEMPLATES_DIR", &templates)
		.output()
		.unwrap_or_else(|error| panic!("failed to load custom docs: {error}"));
	assert!(custom.status.success());
	assert!(String::from_utf8_lossy(&custom.stdout).contains("Local Pina docs"));
}

/// Bundled topics are mdt consumers of the repository's `templates/*.t.md`
/// providers. mdt ignores a provider block outside a `*.t.md` file, so a topic
/// that declares one is a hand-maintained copy `docs:check` cannot see.
#[test]
fn bundled_docs_consume_the_repository_templates() {
	for (topic, source) in [
		("pina-idl", include_str!("../templates/pina-idl.md")),
		(
			"pina-overview",
			include_str!("../templates/pina-overview.md"),
		),
		(
			"pina-validation",
			include_str!("../templates/pina-validation.md"),
		),
	] {
		assert!(
			source.contains("<!-- {="),
			"`{topic}` has no consumer block"
		);
		assert!(
			!source.contains("<!-- {@"),
			"`{topic}` declares a provider block"
		);
	}
}

#[test]
fn docs_report_custom_template_failures_and_attempted_paths() {
	let templates = reset_snapshot_dir("invalid_custom_docs");
	fs::write(templates.join("invalid.t.md"), [0xff])
		.unwrap_or_else(|error| panic!("failed to write invalid custom docs: {error}"));
	let invalid = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["docs", "invalid"])
		.env("PINA_TEMPLATES_DIR", &templates)
		.output()
		.unwrap_or_else(|error| panic!("failed to run invalid custom docs: {error}"));
	assert!(!invalid.status.success());
	assert!(String::from_utf8_lossy(&invalid.stderr).contains("Failed to read template"));

	let missing = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["docs", "missing"])
		.env("PINA_TEMPLATES_DIR", &templates)
		.output()
		.unwrap_or_else(|error| panic!("failed to run missing custom docs: {error}"));
	assert!(!missing.status.success());
	assert!(String::from_utf8_lossy(&missing.stderr).contains("Attempted template paths"));
}

#[test]
fn init_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["init", "--help"]);
	assert_cmd_snapshot!("init_help", command);
}

#[test]
fn keys_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["keys", "--help"]);
	assert_cmd_snapshot!("keys_help", command);
}

#[test]
fn keys_sync_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["keys", "sync", "--help"]);
	assert_cmd_snapshot!("keys_sync_help", command);
}

#[test]
fn keys_show_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["keys", "show", "--help"]);
	assert_cmd_snapshot!("keys_show_help", command);
}

#[test]
fn keys_new_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["keys", "new", "--help"]);
	assert_cmd_snapshot!("keys_new_help", command);
}

#[test]
fn doctor_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["doctor", "--help"]);
	assert_cmd_snapshot!("doctor_help", command);
}

#[test]
fn tools_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["tools", "--help"]);
	assert_cmd_snapshot!("tools_help", command);
}

#[test]
fn tools_install_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["tools", "install", "--help"]);
	assert_cmd_snapshot!("tools_install_help", command);
}

#[test]
fn tools_status_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["tools", "status", "--help"]);
	assert_cmd_snapshot!("tools_status_help", command);
}

#[test]
fn tools_path_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["tools", "path", "--help"]);
	assert_cmd_snapshot!("tools_path_help", command);
}

#[test]
fn completions_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["completions", "--help"]);
	assert_cmd_snapshot!("completions_help", command);
}

#[test]
fn bash_completions_are_written_to_stdout() {
	let output = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["completions", "bash"])
		.output()
		.unwrap_or_else(|error| panic!("failed to generate completions: {error}"));
	let stdout = String::from_utf8_lossy(&output.stdout);

	assert!(output.status.success());
	assert!(output.stderr.is_empty());
	assert!(stdout.contains("_pina"));
	assert!(stdout.contains("doctor"));
	assert!(stdout.contains("completions"));
}

#[test]
fn test_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["test", "--help"]);
	assert_cmd_snapshot!("test_help", command);
}

#[test]
fn dev_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["dev", "--help"]);
	assert_cmd_snapshot!("dev_help", command);
}

#[test]
fn profile_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["profile", "--help"]);
	assert_cmd_snapshot!("profile_help", command);
}

#[test]
fn profile_compare_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["profile", "compare", "--help"]);
	assert_cmd_snapshot!("profile_compare_help", command);
}

#[test]
fn profile_trace_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["profile", "trace", "--help"]);
	assert_cmd_snapshot!("profile_trace_help", command);
}

#[test]
fn verify_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["verify", "--help"]);
	assert_cmd_snapshot!("verify_help", command);
}

#[test]
fn verify_check_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["verify", "check", "--help"]);
	assert_cmd_snapshot!("verify_check_help", command);
}

#[test]
fn verify_program_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["verify", "program", "--help"]);
	assert_cmd_snapshot!("verify_program_help", command);
}

#[test]
fn verify_record_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["verify", "record", "--help"]);
	assert_cmd_snapshot!("verify_record_help", command);
}

#[test]
fn verify_submit_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["verify", "submit", "--help"]);
	assert_cmd_snapshot!("verify_submit_help", command);
}

#[test]
fn verify_status_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["verify", "status", "--help"]);
	assert_cmd_snapshot!("verify_status_help", command);
}

#[test]
fn verify_schema_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["verify", "schema", "--help"]);
	assert_cmd_snapshot!("verify_schema_help", command);
}

#[test]
fn verify_audit_build_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["verify", "audit-build", "--help"]);
	assert_cmd_snapshot!("verify_audit_build_help", command);
}

#[test]
fn rehearse_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["rehearse", "--help"]);
	assert_cmd_snapshot!("rehearse_help", command);
}

#[test]
fn deploy_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["deploy", "--help"]);
	assert_cmd_snapshot!("deploy_help", command);
}

#[test]
fn release_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["release", "--help"]);
	assert_cmd_snapshot!("release_help", command);
}

#[test]
fn release_prepare_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["release", "prepare", "--help"]);
	assert_cmd_snapshot!("release_prepare_help", command);
}

#[test]
fn release_rehearse_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["release", "rehearse", "--help"]);
	assert_cmd_snapshot!("release_rehearse_help", command);
}

#[test]
fn release_ship_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["release", "ship", "--help"]);
	assert_cmd_snapshot!("release_ship_help", command);
}

#[test]
fn release_finalize_help_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["release", "finalize", "--help"]);
	assert_cmd_snapshot!("release_finalize_help", command);
}

#[test]
fn idl_stdout_is_machine_readable_json() {
	let output = Command::new(env!("CARGO_BIN_EXE_pina"))
		.current_dir(workspace_root())
		.args(["idl", "--path", "examples/declare_id_program", "--compact"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run pina idl: {error}"));

	assert!(output.status.success());
	serde_json::from_slice::<serde_json::Value>(&output.stdout)
		.unwrap_or_else(|error| panic!("IDL stdout was not valid JSON: {error}"));
	assert!(String::from_utf8_lossy(&output.stderr).contains("IDL generation complete"));
}

#[test]
fn idl_output_file_is_machine_readable_json() {
	let temp_dir = reset_snapshot_dir("idl_output_file");
	let output_path = temp_dir.join("declare_id_program.json");
	let output = Command::new(env!("CARGO_BIN_EXE_pina"))
		.current_dir(workspace_root())
		.args([
			"idl",
			"--path",
			"examples/declare_id_program",
			"--output",
			&workspace_relative(&output_path),
		])
		.output()
		.unwrap_or_else(|error| panic!("failed to run pina idl: {error}"));

	assert!(output.status.success());
	assert!(output.stdout.is_empty());
	let json = fs::read(&output_path).unwrap_or_else(|error| {
		panic!(
			"failed to read generated IDL {}: {error}",
			output_path.display()
		)
	});
	serde_json::from_slice::<serde_json::Value>(&json)
		.unwrap_or_else(|error| panic!("generated IDL was not valid JSON: {error}"));
	assert!(String::from_utf8_lossy(&output.stderr).contains("Wrote"));
}

#[test]
fn idl_reports_generation_and_output_write_failures() {
	let generation = Command::new(env!("CARGO_BIN_EXE_pina"))
		.current_dir(workspace_root())
		.args(["idl", "--path", "target/definitely-missing-program"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run invalid IDL generation: {error}"));
	assert!(!generation.status.success());
	assert!(String::from_utf8_lossy(&generation.stderr).contains("Error"));

	let output_dir = reset_snapshot_dir("idl_output_write_failure");
	let write = Command::new(env!("CARGO_BIN_EXE_pina"))
		.current_dir(workspace_root())
		.args([
			"idl",
			"--path",
			"examples/declare_id_program",
			"--output",
			&workspace_relative(&output_dir),
		])
		.output()
		.unwrap_or_else(|error| panic!("failed to run IDL output failure: {error}"));
	assert!(!write.status.success());
	assert!(String::from_utf8_lossy(&write.stderr).contains("Failed to write"));
}

#[test]
fn idl_legacy_pretty_flag_remains_accepted() {
	let output = Command::new(env!("CARGO_BIN_EXE_pina"))
		.current_dir(workspace_root())
		.args(["idl", "--path", "examples/declare_id_program", "--pretty"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run pina idl: {error}"));

	assert!(output.status.success());
	serde_json::from_slice::<serde_json::Value>(&output.stdout)
		.unwrap_or_else(|error| panic!("IDL stdout was not valid JSON: {error}"));
}

#[test]
fn explicit_idl_generate_matches_bare_idl() {
	let bare = Command::new(env!("CARGO_BIN_EXE_pina"))
		.current_dir(workspace_root())
		.args(["idl", "--path", "examples/declare_id_program", "--compact"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run bare pina idl: {error}"));
	let explicit = Command::new(env!("CARGO_BIN_EXE_pina"))
		.current_dir(workspace_root())
		.args([
			"idl",
			"generate",
			"--path",
			"examples/declare_id_program",
			"--compact",
		])
		.output()
		.unwrap_or_else(|error| panic!("failed to run pina idl generate: {error}"));

	assert!(bare.status.success());
	assert!(explicit.status.success());
	assert_eq!(bare.stdout, explicit.stdout);
}

#[test]
fn idl_success_output_snapshot() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command
		.current_dir(workspace_root())
		.args(["idl", "--path", "examples/declare_id_program"]);
	assert_cmd_snapshot!("idl_success_output", command);
}

#[cfg(unix)]
#[test]
fn unit_test_mode_never_builds_or_starts_surfpool() {
	let FakeWorkflowProject {
		dir: _dir,
		project,
		manifest,
		target,
		log,
	} = create_fake_workflow_project("unit workflow");
	let output = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["test", "--project"])
		.arg(&project)
		.arg("--unit")
		.arg("--filter")
		.arg("authority")
		.env("CARGO", project.join("fake-cargo.sh"))
		.env("CARGO_TARGET_DIR", &target)
		.env("PINA_SURFPOOL", project.join("missing-surfpool"))
		.env("PINA_FAKE_LOG", &log)
		.env("PINA_FAKE_MANIFEST", &manifest)
		.env("PINA_FAKE_TARGET", &target)
		.env("PINA_COMPATIBILITY", "1")
		.output()
		.unwrap_or_else(|error| panic!("failed to run pina test --unit: {error}"));

	assert!(output.status.success());
	let commands = fs::read_to_string(&log)
		.unwrap_or_else(|error| panic!("failed to read {}: {error}", log.display()));
	assert!(commands.contains("cargo metadata"));
	assert!(commands.contains("cargo test"));
	assert!(commands.contains("authority"));
	assert!(!commands.contains("cargo build"));
	assert!(!commands.contains("compatibility enabled"));
}

#[cfg(unix)]
#[test]
fn surfpool_test_mode_builds_and_requires_the_real_artifact() {
	let FakeWorkflowProject {
		dir: _dir,
		project,
		manifest,
		target,
		log,
	} = create_fake_workflow_project("test workflow");
	let output = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["test", "--project"])
		.arg(&project)
		.arg("--filter")
		.arg("deploys")
		.env("CARGO", project.join("fake-cargo.sh"))
		.env("CARGO_TARGET_DIR", &target)
		.env("PINA_FAKE_LOG", &log)
		.env("PINA_FAKE_MANIFEST", &manifest)
		.env("PINA_FAKE_TARGET", &target)
		.output()
		.unwrap_or_else(|error| panic!("failed to run pina test: {error}"));

	assert!(output.status.success());
	let artifact = target.join("deploy/test_program.so");
	assert!(artifact.is_file());
	let commands = fs::read_to_string(&log)
		.unwrap_or_else(|error| panic!("failed to read {}: {error}", log.display()));
	let build_position = commands
		.find("cargo build")
		.unwrap_or_else(|| panic!("missing build command in {commands}"));
	let test_position = commands
		.find("cargo test")
		.unwrap_or_else(|| panic!("missing test command in {commands}"));
	assert!(build_position < test_position);
	assert!(commands.contains("tests/surfpool/Cargo.toml --lib deploys -- --ignored --nocapture"));
	assert!(commands.contains(&format!("artifact {}", artifact.display())));
	assert!(!commands.contains("compatibility enabled"));
}

#[cfg(unix)]
#[test]
fn compatibility_mode_runs_the_complete_surfpool_suite_with_fixture_signal() {
	let FakeWorkflowProject {
		dir: _dir,
		project,
		manifest,
		target,
		log,
	} = create_fake_workflow_project("compatibility workflow");
	let output = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["test", "--project"])
		.arg(&project)
		.arg("--compatibility")
		.env("CARGO", project.join("fake-cargo.sh"))
		.env("CARGO_TARGET_DIR", &target)
		.env("PINA_FAKE_LOG", &log)
		.env("PINA_FAKE_MANIFEST", &manifest)
		.env("PINA_FAKE_TARGET", &target)
		.output()
		.unwrap_or_else(|error| panic!("failed to run pina test --compatibility: {error}"));

	assert!(output.status.success());
	let commands = fs::read_to_string(&log)
		.unwrap_or_else(|error| panic!("failed to read {}: {error}", log.display()));
	assert!(commands.contains("cargo build-sbf"));
	assert!(commands.contains("cargo test"));
	assert!(commands.contains(" -- --ignored --nocapture"));
	assert!(commands.contains("compatibility enabled"));
}

#[cfg(unix)]
fn record_compute_units(project: &FakeWorkflowProject, samples: &[&str]) -> Command {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command
		.args(["test", "--record-compute-units", "--project"])
		.arg(&project.project)
		.env("CARGO", project.project.join("fake-cargo.sh"))
		.env("CARGO_TARGET_DIR", &project.target)
		.env("PINA_FAKE_LOG", &project.log)
		.env("PINA_FAKE_MANIFEST", &project.manifest)
		.env("PINA_FAKE_TARGET", &project.target)
		.env("PINA_FAKE_SAMPLES", samples.join("\n"))
		// A benchmark manifest left in the environment must not redirect the
		// recording to another artifact.
		.env("PINA_CU_MANIFEST", "/benchmark/manifest.json");
	command
}

#[cfg(unix)]
fn sample(prefix: &str, compute_units: u64, success: bool) -> String {
	format!(
		r#"{{"program":"test_program","discriminator":0,"discriminatorBytes":"{prefix}","computeUnits":{compute_units},"success":{success}}}"#
	)
}

#[cfg(unix)]
#[test]
fn recording_compute_units_writes_the_maximum_successful_sample_per_instruction() {
	let project = create_fake_workflow_project("record compute units");
	let samples = [
		sample("0001", 900, true),
		sample("0002", 1_200, true),
		sample("0003", 5_000, false),
		sample("07", 300, true),
	];
	let output = record_compute_units(
		&project,
		&samples.iter().map(String::as_str).collect::<Vec<_>>(),
	)
	.output()
	.unwrap_or_else(|error| panic!("failed to run pina test --record-compute-units: {error}"));
	let stdout = String::from_utf8_lossy(&output.stdout);
	let stderr = String::from_utf8_lossy(&output.stderr);

	assert!(
		output.status.success(),
		"recording failed: {stdout}\n{stderr}"
	);
	assert!(stdout.contains("Recorded compute units for 1 instruction(s)"));
	assert!(stdout.contains("Skipped 1 sample(s) from transactions that failed"));
	assert!(stdout.contains("pina generate"));
	assert!(stderr.contains("match no instruction discriminator: `07`"));

	let commands = fs::read_to_string(&project.log)
		.unwrap_or_else(|error| panic!("failed to read {}: {error}", project.log.display()));
	assert!(commands.contains("cargo build-sbf"));
	assert!(commands.contains("tests/surfpool/Cargo.toml --lib -- --ignored --nocapture"));
	assert!(commands.contains("recording test_program"));

	let recorded = fs::read_to_string(project.project.join("compute-units.json"))
		.unwrap_or_else(|error| panic!("failed to read compute-units.json: {error}"));
	assert_eq!(
		recorded,
		"{\n\t\"schemaVersion\": 1,\n\t\"measurement\": \"surfpool-simulation-max\",\n\t\"artifactSha256\": \"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\",\n\t\"instructions\": {\n\t\t\"initialize\": {\n\t\t\t\"computeUnits\": 1200,\n\t\t\t\"samples\": 2\n\t\t}\n\t}\n}\n"
	);

	// The IDL now carries the limit: 1,200 × 1.2 = 1,440 → 1,500, plus 300.
	let idl = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["idl", "--compact", "--path"])
		.arg(&project.project)
		.output()
		.unwrap_or_else(|error| panic!("failed to run pina idl: {error}"));
	assert!(idl.status.success());
	assert!(String::from_utf8_lossy(&idl.stdout).contains(
		r#""plugins":[{"kind":"pluginNode","name":"pinaComputeUnits","payload":{"limit":1800,"measured":1200}}]"#
	));

	// A run that sends nothing names what it could not measure, and a failing
	// suite writes nothing.
	let unmeasured = record_compute_units(&project, &[])
		.output()
		.unwrap_or_else(|error| panic!("failed to rerun the recording: {error}"));
	assert!(unmeasured.status.success());
	assert!(
		String::from_utf8_lossy(&unmeasured.stderr)
			.contains("no successful Surfpool test sent `initialize`")
	);
	assert!(!String::from_utf8_lossy(&unmeasured.stdout).contains("Skipped"));

	let before = fs::read(project.project.join("compute-units.json"))
		.unwrap_or_else(|error| panic!("failed to read compute-units.json: {error}"));
	let failed = record_compute_units(&project, &[&sample("0001", 900, true)])
		.env("PINA_FAKE_TEST_STATUS", "7")
		.output()
		.unwrap_or_else(|error| panic!("failed to run the failing recording: {error}"));
	assert_eq!(failed.status.code(), Some(7));
	assert!(String::from_utf8_lossy(&failed.stderr).contains("exited unsuccessfully"));
	assert_eq!(
		fs::read(project.project.join("compute-units.json"))
			.unwrap_or_else(|error| panic!("failed to read compute-units.json: {error}")),
		before
	);

	// A measurement for an instruction the program no longer declares is
	// ignored with a warning by the IDL and by a plain test run.
	let stale_warning = "measures `renamed`, which the program does not declare, so those budgets \
	                     are ignored";
	fs::write(
		project.project.join("compute-units.json"),
		r#"{"schemaVersion":1,"measurement":"surfpool-simulation-max","instructions":{"initialize":{"computeUnits":1200,"samples":2},"renamed":{"computeUnits":10,"samples":1}}}"#,
	)
	.unwrap_or_else(|error| panic!("failed to write compute-units.json: {error}"));
	let renamed = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["idl", "--compact", "--path"])
		.arg(&project.project)
		.output()
		.unwrap_or_else(|error| panic!("failed to run pina idl: {error}"));
	let stderr = String::from_utf8_lossy(&renamed.stderr);
	assert!(renamed.status.success(), "pina idl failed: {stderr}");
	assert!(stderr.contains(stale_warning));
	assert!(
		String::from_utf8_lossy(&renamed.stdout)
			.contains(r#""payload":{"limit":1800,"measured":1200}"#)
	);

	let tested = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["test", "--project"])
		.arg(&project.project)
		.env("CARGO", project.project.join("fake-cargo.sh"))
		.env("CARGO_TARGET_DIR", &project.target)
		.env("PINA_FAKE_LOG", &project.log)
		.env("PINA_FAKE_MANIFEST", &project.manifest)
		.env("PINA_FAKE_TARGET", &project.target)
		.output()
		.unwrap_or_else(|error| panic!("failed to run pina test: {error}"));
	let stderr = String::from_utf8_lossy(&tested.stderr);
	assert!(tested.status.success(), "pina test failed: {stderr}");
	assert!(stderr.contains(stale_warning));

	// Recording never reads the file it replaces, so the stale entry cannot
	// stop the run that removes it.
	let rerecorded = record_compute_units(&project, &[&sample("0001", 900, true)])
		.output()
		.unwrap_or_else(|error| panic!("failed to record over stale measurements: {error}"));
	let stderr = String::from_utf8_lossy(&rerecorded.stderr);
	assert!(rerecorded.status.success(), "recording failed: {stderr}");
	assert!(!stderr.contains("renamed"));
	let recorded = fs::read_to_string(project.project.join("compute-units.json"))
		.unwrap_or_else(|error| panic!("failed to read compute-units.json: {error}"));
	assert!(!recorded.contains("renamed"));
	assert!(recorded.contains("\"computeUnits\": 900"));

	// Not even a file that cannot be parsed stops it.
	fs::write(project.project.join("compute-units.json"), "{")
		.unwrap_or_else(|error| panic!("failed to corrupt compute-units.json: {error}"));
	let repaired = record_compute_units(&project, &[&sample("0001", 900, true)])
		.output()
		.unwrap_or_else(|error| panic!("failed to record over a corrupt file: {error}"));
	assert!(
		repaired.status.success(),
		"recording failed: {}",
		String::from_utf8_lossy(&repaired.stderr)
	);
	assert_eq!(
		fs::read_to_string(project.project.join("compute-units.json"))
			.unwrap_or_else(|error| panic!("failed to read compute-units.json: {error}")),
		recorded
	);
}

#[test]
fn recording_compute_units_refuses_partial_suites() {
	for conflicting in [["--unit"].as_slice(), ["--filter", "initialize"].as_slice()] {
		let output = Command::new(env!("CARGO_BIN_EXE_pina"))
			.args(["test", "--record-compute-units"])
			.args(conflicting)
			.output()
			.unwrap_or_else(|error| panic!("failed to run conflicting flags: {error}"));

		assert_eq!(output.status.code(), Some(2), "{conflicting:?}");
		assert!(String::from_utf8_lossy(&output.stderr).contains("cannot be used with"));
	}
}

#[cfg(unix)]
#[test]
fn dev_delegates_offline_watch_to_surfpool() {
	let FakeWorkflowProject {
		dir: _dir,
		project,
		manifest,
		target,
		log,
	} = create_fake_workflow_project("dev workflow");
	let surfpool = project.join("fake-surfpool.sh");
	create_executable(
		&surfpool,
		r#"#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "--version" ]]; then
	echo "surfpool 1.5.0"
	exit 0
fi
printf 'surfpool' >> "$PINA_FAKE_LOG"
printf ' %q' "$@" >> "$PINA_FAKE_LOG"
printf '\n' >> "$PINA_FAKE_LOG"
"#,
	);
	let output = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["dev", "--yes", "--project"])
		.arg(&project)
		.env("CARGO", project.join("fake-cargo.sh"))
		.env("CARGO_TARGET_DIR", &target)
		.env("PINA_SURFPOOL", &surfpool)
		.env("PINA_FAKE_LOG", &log)
		.env("PINA_FAKE_MANIFEST", &manifest)
		.env("PINA_FAKE_TARGET", &target)
		.output()
		.unwrap_or_else(|error| panic!("failed to run pina dev: {error}"));

	assert!(
		output.status.success(),
		"pina dev failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	assert!(target.join("deploy/test_program.so").is_file());
	let commands = fs::read_to_string(&log)
		.unwrap_or_else(|error| panic!("failed to read {}: {error}", log.display()));
	assert!(commands.contains("cargo build"));
	assert!(commands.contains("surfpool start --watch --artifacts-path"));
	assert!(commands.contains("--offline"));
}

#[cfg(unix)]
#[test]
fn dev_forwards_explicit_upstream_selection() {
	let FakeWorkflowProject {
		dir: _dir,
		project,
		manifest,
		target,
		log,
	} = create_fake_workflow_project("dev upstream workflow");
	let surfpool = project.join("fake-surfpool.sh");
	create_executable(
		&surfpool,
		r#"#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "--version" ]]; then
	echo "surfpool 1.5.0"
	exit 0
fi
printf 'surfpool' >> "$PINA_FAKE_LOG"
printf ' %q' "$@" >> "$PINA_FAKE_LOG"
printf '\n' >> "$PINA_FAKE_LOG"
"#,
	);

	for cluster in ["mainnet", "devnet", "testnet"] {
		let status = Command::new(env!("CARGO_BIN_EXE_pina"))
			.args(["dev", "--yes", "--project"])
			.arg(&project)
			.args(["--network", cluster])
			.env("CARGO", project.join("fake-cargo.sh"))
			.env("CARGO_TARGET_DIR", &target)
			.env("PINA_SURFPOOL", &surfpool)
			.env("PINA_FAKE_LOG", &log)
			.env("PINA_FAKE_MANIFEST", &manifest)
			.env("PINA_FAKE_TARGET", &target)
			.status()
			.unwrap_or_else(|error| panic!("failed to run pina dev for {cluster}: {error}"));
		assert!(status.success());
	}

	let status = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["dev", "--yes", "--project"])
		.arg(&project)
		.args(["--rpc-url", "http://127.0.0.1:8899"])
		.env("CARGO", project.join("fake-cargo.sh"))
		.env("CARGO_TARGET_DIR", &target)
		.env("PINA_SURFPOOL", &surfpool)
		.env("PINA_FAKE_LOG", &log)
		.env("PINA_FAKE_MANIFEST", &manifest)
		.env("PINA_FAKE_TARGET", &target)
		.status()
		.unwrap_or_else(|error| panic!("failed to run pina dev with RPC URL: {error}"));
	assert!(status.success());

	let commands = fs::read_to_string(&log)
		.unwrap_or_else(|error| panic!("failed to read {}: {error}", log.display()));
	for cluster in ["mainnet", "devnet", "testnet"] {
		assert!(commands.contains(&format!("--network {cluster}")));
	}
	assert!(commands.contains("--rpc-url http://127.0.0.1:8899"));
	assert!(!commands.contains("--daemon"));
}

#[cfg(unix)]
#[test]
fn dev_rejects_unsafe_rpc_urls_before_running_project_commands() {
	let FakeWorkflowProject {
		dir: _dir,
		project,
		manifest,
		target,
		log,
	} = create_fake_workflow_project("unsafe RPC workflow");
	let secret = "private-rpc-credential";
	let endpoint = format!("https://agent:{secret}@rpc.example/?token={secret}#fragment");
	let output = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["dev", "--yes", "--project"])
		.arg(&project)
		.args(["--rpc-url", &endpoint])
		.env("CARGO", project.join("fake-cargo.sh"))
		.env("CARGO_TARGET_DIR", &target)
		.env("PINA_SURFPOOL", project.join("surfpool-that-must-not-run"))
		.env("PINA_FAKE_LOG", &log)
		.env("PINA_FAKE_MANIFEST", &manifest)
		.env("PINA_FAKE_TARGET", &target)
		.output()
		.expect("run pina dev with an unsafe RPC URL");
	let stderr = String::from_utf8_lossy(&output.stderr);

	assert_eq!(output.status.code(), Some(1));
	assert!(stderr.contains("unsafe Surfpool RPC URL"));
	assert!(!stderr.contains(secret));
	assert!(!log.exists(), "project and Surfpool commands must not run");
	assert!(
		!target.exists(),
		"an invalid endpoint must not trigger a build"
	);
}

#[cfg(unix)]
#[test]
fn workflow_errors_are_actionable_and_preserve_exit_status() {
	let empty = tempfile::tempdir().expect("create empty temporary directory");
	let missing = empty.path().join("absent");
	let test_output = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["test", "--project"])
		.arg(&missing)
		.output()
		.expect("run failing test workflow");
	assert_eq!(test_output.status.code(), Some(1));
	assert!(String::from_utf8_lossy(&test_output.stderr).contains("Could not inspect"));

	let FakeWorkflowProject {
		dir: _dir,
		project,
		manifest,
		target,
		log,
	} = create_fake_workflow_project("failed dev workflow");
	let missing_runbook = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["dev", "--project"])
		.arg(&project)
		.env("CARGO", project.join("fake-cargo.sh"))
		.env("CARGO_TARGET_DIR", &target)
		.env("PINA_FAKE_LOG", &log)
		.env("PINA_FAKE_MANIFEST", &manifest)
		.env("PINA_FAKE_TARGET", &target)
		.output()
		.unwrap_or_else(|error| panic!("failed to run missing-runbook workflow: {error}"));
	assert_eq!(missing_runbook.status.code(), Some(1));
	assert!(String::from_utf8_lossy(&missing_runbook.stderr).contains("run `pina dev --yes` once"));

	let surfpool = executable_script_with_exit(&project, 37);
	let dev_output = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["dev", "--yes", "--project"])
		.arg(&project)
		.env("CARGO", project.join("fake-cargo.sh"))
		.env("CARGO_TARGET_DIR", &target)
		.env("PINA_SURFPOOL", surfpool)
		.env("PINA_FAKE_LOG", &log)
		.env("PINA_FAKE_MANIFEST", &manifest)
		.env("PINA_FAKE_TARGET", &target)
		.output()
		.expect("run failing development workflow");
	assert_eq!(dev_output.status.code(), Some(37));
}

#[cfg(unix)]
fn executable_script_with_exit(project: &Path, exit_code: u8) -> PathBuf {
	let path = project.join("failed-surfpool.sh");
	create_executable(&path, &format!("#!/bin/sh\nexit {exit_code}\n"));
	path
}

#[test]
fn snapshot_command_prints_the_cli_surface() {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command.args(["snapshot", "--view", "index"]);
	let output = command.output().expect("run pina snapshot");
	let stdout = String::from_utf8_lossy(&output.stdout);

	assert!(
		output.status.success(),
		"stderr: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	// The document release automation diffs must name the tool and carry the
	// command surface; capture the rest as a snapshot so a surface change is
	// visible in review rather than silent.
	assert!(stdout.contains("\"name\": \"pina\""), "{stdout}");
	assert!(stdout.contains("\"commands\""), "{stdout}");
}

#[test]
fn snapshot_save_writes_the_baseline_next_to_the_checkout() {
	let project = TempDir::new().expect("temp dir");
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command
		.current_dir(project.path())
		.args(["snapshot", "--view", "index", "--save"]);
	let output = command.output().expect("run pina snapshot --save");

	assert!(
		output.status.success(),
		"stderr: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	let baseline = project.path().join(".monochange/cli-snapshots/pina.json");
	assert!(
		baseline.is_file(),
		"the baseline must be written: {}",
		baseline.display()
	);
	let written = fs::read_to_string(&baseline).expect("read baseline");
	assert!(written.contains("\"name\": \"pina\""), "{written}");
}

#[test]
fn snapshot_save_reports_an_unwritable_baseline() {
	let project = TempDir::new().expect("temp dir");
	// A regular file where `.monochange` must be makes the save fail, so the
	// command must report the failure and exit non-zero rather than passing.
	fs::write(project.path().join(".monochange"), b"file").expect("write blocking file");

	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command
		.current_dir(project.path())
		.args(["snapshot", "view", "--save"]);
	let output = command.output().expect("run pina snapshot --save");

	// `view` is not a subcommand or flag, so clap rejects it before the save.
	assert!(!output.status.success());
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	command
		.current_dir(project.path())
		.args(["snapshot", "--save"]);
	let output = command.output().expect("run pina snapshot --save");
	assert_eq!(
		output.status.code(),
		Some(1),
		"stderr: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	let stderr = String::from_utf8_lossy(&output.stderr);
	assert!(
		stderr.contains("failed to create") || stderr.contains("failed to write"),
		"{stderr}"
	);
}
