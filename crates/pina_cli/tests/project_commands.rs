#![cfg(unix)]

use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;

use tempfile::TempDir;

mod support;

fn workspace_root() -> PathBuf {
	PathBuf::from(env!("CARGO_MANIFEST_DIR"))
		.parent()
		.and_then(Path::parent)
		.unwrap_or_else(|| panic!("workspace root should contain pina_cli"))
		.to_path_buf()
}

fn write_project(root: &Path) {
	fs::create_dir_all(root.join("src"))
		.unwrap_or_else(|error| panic!("failed to create source directory: {error}"));
	fs::write(
		root.join("Cargo.toml"),
		r#"[package]
name = "hyphen-package"
version = "0.1.0"
edition = "2024"

[lib]
name = "custom_program"
crate-type = ["cdylib", "lib"]

[features]
default = []
bpf-entrypoint = []
"#,
	)
	.unwrap_or_else(|error| panic!("failed to write Cargo.toml: {error}"));
	fs::write(
		root.join("pina.toml"),
		r#"[project]
program = "."

[clients]
output = "clients"
languages = ["rust", "typescript"]
"#,
	)
	.unwrap_or_else(|error| panic!("failed to write pina.toml: {error}"));
	fs::write(
		root.join("src/lib.rs"),
		r#"use pina::*;

declare_id!("11111111111111111111111111111111");

#[discriminator]
pub enum CustomInstruction {
	Initialize = 0,
}

#[instruction(discriminator = CustomInstruction::Initialize)]
pub struct InitializeInstruction {
	pub value: u8,
}

#[derive(Accounts)]
pub struct InitializeAccounts<'a> {
	pub payer: &'a AccountView,
}

impl<'a> ProcessAccountInfos<'a> for InitializeAccounts<'a> {
	fn process(self, data: &[u8]) -> ProgramResult {
		let _args = InitializeInstruction::try_from_bytes(data)?;
		self.payer.assert_signer()?;
		Ok(())
	}
}

pub fn process_instruction(
	program_id: &Address,
	accounts: &mut [AccountView],
	data: &[u8],
) -> ProgramResult {
	let instruction: CustomInstruction = parse_instruction(program_id, &ID, data)?;

	match instruction {
		CustomInstruction::Initialize => {
			InitializeAccounts::try_from((program_id, accounts))?.process(data)
		}
	}
}
"#,
	)
	.unwrap_or_else(|error| panic!("failed to write lib.rs: {error}"));
}

fn fake_cargo(root: &Path) -> PathBuf {
	fs::create_dir_all(root)
		.unwrap_or_else(|error| panic!("failed to create fake Cargo directory: {error}"));
	let path = root.join("fake-cargo.sh");
	support::write_executable(
		&path,
		r#"#!/usr/bin/env bash
set -euo pipefail

if [[ "${1:-}" == "metadata" ]]; then
	if [[ "${FAKE_CARGO_DISAPPEAR:-0}" == "1" ]]; then
		"$REAL_CARGO" "$@"
		status="$?"
		rm "$0"
		exit "$status"
	fi
	exec "$REAL_CARGO" "$@"
fi

if [[ "${1:-}" == "vendor" ]]; then
	printf '[source.crates-io]\nreplace-with = "vendored-sources"\n\n[source.vendored-sources]\ndirectory = "/host/vendor"\n'
	exit 0
fi

if [[ "${FAKE_CARGO_FAIL:-0}" == "1" ]]; then
	exit 23
fi

if [[ "${FAKE_CARGO_MISSING_ARTIFACT:-0}" == "1" ]]; then
	exit 0
fi

if [[ -n "${FAKE_CARGO_ARGS:-}" ]]; then
	printf '%s\n' "$@" > "$FAKE_CARGO_ARGS"
fi

if [[ -n "${FAKE_CARGO_HOST_STRIP:-}" ]]; then
	printf '%s' "${CARGO_PROFILE_RELEASE_BUILD_OVERRIDE_STRIP-unset}" > "$FAKE_CARGO_HOST_STRIP"
fi

target_dir=""
previous=""
for argument in "$@"; do
	if [[ "$previous" == "--target-dir" ]]; then
		target_dir="$argument"
		break
	fi
	previous="$argument"
done

if [[ -z "$target_dir" ]]; then
	target_dir="$CARGO_TARGET_DIR"
fi

mkdir -p "$target_dir/sbf-build"
printf 'compiled-sbf' > "$target_dir/sbf-build/custom_program.so"
"#,
	)
	.unwrap();
	path
}

fn fake_npx(root: &Path) -> PathBuf {
	fs::create_dir_all(root)
		.unwrap_or_else(|error| panic!("failed to create fake npx directory: {error}"));
	let path = root.join("fake-npx.sh");
	support::write_executable(
		&path,
		r#"#!/usr/bin/env bash
set -euo pipefail

if [[ "${FAKE_NPX_FAIL:-0}" == "1" ]]; then
	printf 'renderer failed\n' >&2
	exit 9
fi

arguments=("$@")
for ((index = 0; index < ${#arguments[@]}; index++)); do
	if [[ "${arguments[$index]}" != "typescript" && "${arguments[$index]}" != "dart" && "${arguments[$index]}" != "rust-kit" ]]; then
		continue
	fi

	renderer="${arguments[$index]}"
	output="${arguments[$((index + 1))]}"
	idl="${arguments[$((index + 5))]}"
	name="$(basename "$idl" .json)"
	if [[ "$renderer" == "typescript" ]]; then
		mkdir -p "$output/$name/src/generated"
		printf '{"name":"%s-client"}\n' "${name//_/-}" > "$output/$name/package.json"
	elif [[ "$renderer" == "rust-kit" ]]; then
		mkdir -p "$output/$name/src/generated"
		printf 'pub mod %s;\n' "$name" > "$output/$name/src/generated/mod.rs"
		printf '// generated\n' > "$output/$name/src/generated/${name}.rs"
		if [[ "${arguments[$((index + 4))]}" == "true" ]]; then
			printf '[package]\nname = "%s-kit-client"\nversion = "0.0.0"\nedition = "2024"\npublish = false\n\n[features]\ndefault = []\npda = ["solana_kit_core/crypto"]\n\n[dependencies]\nsolana_kit_core = { version = "0.2.1", default-features = false }\n\n[workspace]\n' "${name//_/-}" > "$output/$name/Cargo.toml"
			printf '#![no_std]\n\nextern crate alloc;\n\npub mod generated;\npub use generated::*;\n' > "$output/$name/src/lib.rs"
		fi
	else
		mkdir -p "$output/lib/src/generated/$name"
		printf '// generated\n' > "$output/lib/src/generated/$name/$name.dart"
	fi
	exit 0
done

exit 2
"#,
	)
	.unwrap();
	path
}

fn fake_solana_verify(root: &Path) -> PathBuf {
	fs::create_dir_all(root)
		.unwrap_or_else(|error| panic!("failed to create fake verifier directory: {error}"));
	let path = root.join("fake-solana-verify.sh");
	support::write_executable(
		&path,
		r#"#!/usr/bin/env bash
set -euo pipefail

if [[ "${1:-}" == "--version" ]]; then
	printf 'solana-verify %s\n' "${FAKE_VERIFY_VERSION:-0.5.2}"
	exit 0
fi

if [[ "${FAKE_VERIFY_FAIL:-0}" == "1" ]]; then
	exit 31
fi

if [[ "${FAKE_VERIFY_SIGNAL:-0}" == "1" ]]; then
	kill -TERM "$$"
fi

if [[ -n "${FAKE_VERIFY_ARGS:-}" ]]; then
	printf '%s\n' "$@" > "$FAKE_VERIFY_ARGS"
fi

workspace=""
library=""
previous=""
for argument in "$@"; do
	if [[ "$previous" == "--workspace-path" ]]; then
		workspace="$argument"
	elif [[ "$previous" == "--library-name" ]]; then
		library="$argument"
	fi
	previous="$argument"
done

mkdir -p "$workspace/target/deploy"
printf 'verified-sbf\0\0' > "$workspace/target/deploy/$library.so"

if [[ "${FAKE_VERIFY_REMOVE_SOURCE:-0}" == "1" ]]; then
	rm "$workspace/src/lib.rs"
fi
"#,
	)
	.unwrap();
	path
}

fn fake_container_runtime(root: &Path) -> PathBuf {
	fs::create_dir_all(root)
		.unwrap_or_else(|error| panic!("failed to create fake runtime directory: {error}"));
	let path = root.join("fake-docker.sh");
	support::write_executable(
		&path,
		r#"#!/usr/bin/env bash
set -euo pipefail

if [[ "${1:-}" == "--version" ]]; then
	printf 'Docker version 29.0.0\n'
	exit 0
fi

if [[ "${1:-}" == "image" && "${2:-}" == "inspect" ]]; then
	printf 'ghcr.io/pina-rs/sbf-builder@sha256:0123456789abcdef\n'
	exit 0
fi

if [[ "${1:-}" == "run" ]]; then
	if [[ -n "${FAKE_DOCKER_ARGS:-}" ]]; then
		printf '%s\n' "$@" > "$FAKE_DOCKER_ARGS"
	fi
	if [[ "${FAKE_DOCKER_FAIL:-0}" == "1" ]]; then
		printf 'container build failed\n' >&2
		exit 42
	fi
	for arg in "$@"; do
		if [[ "$arg" == *":/target:rw" ]]; then
			host_target="${arg%:/target:rw}"
			mkdir -p "$host_target/deploy"
			printf '\x7fELFnative-verified-sbf\0\0' > "$host_target/deploy/custom_program.so"
		fi
	done
	exit 0
fi

exit 2
"#,
	)
	.unwrap();
	path
}

/// Commit `root` as a throwaway fixture repository.
///
/// The fixture reads no global or system git config, so the developer's setup
/// cannot reach it: a global `commit.gpgsign = true` would sign every fixture
/// commit through the developer's gpg-agent, which fails under the parallel
/// load of a full test run. A `/dev/null` global config also turns a
/// `--global` write into an error instead of an edit to `~/.gitconfig`.
fn commit_project(root: &Path) {
	let commands: &[&[&str]] = &[
		&["init", "-q"],
		&["config", "user.email", "pina-tests@example.com"],
		&["config", "user.name", "Pina Tests"],
		&[
			"remote",
			"add",
			"origin",
			"https://github.com/pina-rs/fixture",
		],
		&["add", "."],
		&["commit", "-qm", "fixture"],
	];
	for arguments in commands {
		let mut command = Command::new("git");
		sanitize_git_environment(&mut command);
		let status = command
			.current_dir(root)
			.env("GIT_CONFIG_GLOBAL", "/dev/null")
			.env("GIT_CONFIG_NOSYSTEM", "1")
			.args(*arguments)
			.status()
			.unwrap_or_else(|error| panic!("failed to run git {arguments:?}: {error}"));
		assert!(status.success(), "git {arguments:?} failed");
	}
}

fn sanitize_git_environment(command: &mut Command) {
	for variable in [
		"GIT_ALTERNATE_OBJECT_DIRECTORIES",
		"GIT_COMMON_DIR",
		"GIT_CONFIG",
		"GIT_CONFIG_COUNT",
		"GIT_CONFIG_PARAMETERS",
		"GIT_DIR",
		"GIT_GRAFT_FILE",
		"GIT_IMPLICIT_WORK_TREE",
		"GIT_INDEX_FILE",
		"GIT_INTERNAL_SUPER_PREFIX",
		"GIT_NO_REPLACE_OBJECTS",
		"GIT_OBJECT_DIRECTORY",
		"GIT_PREFIX",
		"GIT_REPLACE_REF_BASE",
		"GIT_SHALLOW_FILE",
		"GIT_WORK_TREE",
	] {
		command.env_remove(variable);
	}
	for (variable, _) in std::env::vars_os() {
		if variable.to_str().is_some_and(|variable| {
			variable.starts_with("GIT_CONFIG_KEY_") || variable.starts_with("GIT_CONFIG_VALUE_")
		}) {
			command.env_remove(variable);
		}
	}
}

#[test]
fn git_environment_isolation_preserves_external_config() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let sentinel = temp.path().join("sentinel.gitconfig");
	let contents = b"[user]\n\tname = Sentinel\n";
	fs::write(&sentinel, contents)
		.unwrap_or_else(|error| panic!("failed to write sentinel config: {error}"));
	// Stands in for a developer config that signs every commit through a
	// signer that fails, like a gpg-agent under parallel test load.
	let signing = temp.path().join("signing.gitconfig");
	let signing_contents = b"[commit]\n\tgpgsign = true\n[gpg]\n\tprogram = false\n";
	fs::write(&signing, signing_contents)
		.unwrap_or_else(|error| panic!("failed to write signing config: {error}"));
	let current_exe = std::env::current_exe()
		.unwrap_or_else(|error| panic!("failed to locate integration test binary: {error}"));
	let output = Command::new(current_exe)
		.args(["verified_build_", "--test-threads=1"])
		.env("GIT_CONFIG_GLOBAL", &signing)
		.env("GIT_CONFIG_SYSTEM", &signing)
		.env("GIT_CONFIG", &sentinel)
		.env("GIT_CONFIG_PARAMETERS", "malformed-injected-parameters")
		.env("GIT_CONFIG_COUNT", "1")
		.env("GIT_CONFIG_KEY_0", "user.name")
		.env("GIT_CONFIG_VALUE_0", "Injected")
		.env("GIT_DIR", "/untrusted/repository.git")
		.env("GIT_WORK_TREE", "/untrusted/worktree")
		.output()
		.unwrap_or_else(|error| panic!("failed to run isolated verified-build cases: {error}"));

	assert!(
		output.status.success(),
		"isolated verified-build cases failed:\n{}\n{}",
		String::from_utf8_lossy(&output.stdout),
		String::from_utf8_lossy(&output.stderr)
	);
	assert_eq!(
		fs::read(&sentinel)
			.unwrap_or_else(|error| panic!("failed to read sentinel config: {error}")),
		contents
	);
	assert_eq!(
		fs::read(&signing).unwrap_or_else(|error| panic!("failed to read signing config: {error}")),
		signing_contents
	);
}

fn generated_idl_name(path: &Path) -> String {
	let json = fs::read(path)
		.unwrap_or_else(|error| panic!("failed to read generated IDL {}: {error}", path.display()));
	let value: serde_json::Value = serde_json::from_slice(&json)
		.unwrap_or_else(|error| panic!("failed to parse generated IDL: {error}"));

	value["program"]["name"]
		.as_str()
		.unwrap_or_else(|| panic!("generated IDL did not contain program.name"))
		.to_owned()
}

fn project_command(project: &Path, fake_cargo: &Path, target: &Path) -> Command {
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	sanitize_git_environment(&mut command);
	command
		.current_dir(project)
		.env("CARGO", fake_cargo)
		.env("REAL_CARGO", env!("CARGO"))
		.env("CARGO_TARGET_DIR", target);
	command
}

#[test]
fn configured_idl_escape_is_rejected_before_build_or_generation_writes() {
	let temp = TempDir::new().unwrap();
	let repository = temp.path().join("repository");
	let project = repository.join("project");
	let target = project.join("target");
	let outside = temp.path().join("outside");
	write_project(&project);
	fs::create_dir(repository.join(".git")).unwrap();
	fs::create_dir(&outside).unwrap();
	let victim = outside.join("custom_program.json");
	fs::write(&victim, "keep this file").unwrap();
	let cargo = fake_cargo(temp.path());
	let args_path = temp.path().join("cargo-args.txt");

	for idl_dir in ["../../outside", "{{root}}/../outside", "../../missing/idls"] {
		fs::write(
			project.join("pina.toml"),
			format!("[project]\nprogram = \".\"\nidl_dir = \"{idl_dir}\"\n"),
		)
		.unwrap();

		for arguments in [
			vec!["build"],
			vec!["generate", "--client", "rust"],
			vec!["generate", "--client", "rust", "--output", "relocated"],
		] {
			let output = project_command(&project, &cargo, &target)
				.env("FAKE_CARGO_ARGS", &args_path)
				.args(&arguments)
				.output()
				.unwrap();
			let stderr = String::from_utf8_lossy(&output.stderr);
			assert!(!output.status.success(), "{idl_dir}: {arguments:?}");
			assert!(stderr.contains("must stay inside"), "{stderr}");
			assert!(stderr.contains("project.idl_dir"), "{stderr}");
			assert!(!args_path.exists(), "the compiler must not run");
			assert!(!target.exists(), "discovery must not create outputs");
			assert!(!project.join("relocated").exists());
			assert!(!temp.path().join("missing").exists());
			assert_eq!(fs::read_to_string(&victim).unwrap(), "keep this file");
		}
	}
}

#[test]
fn cargo_config_target_escape_is_rejected_with_and_without_pina_config() {
	let temp = TempDir::new().unwrap();
	let repository = temp.path().join("repository");
	let project = repository.join("project");
	let outside = temp.path().join("outside");
	write_project(&project);
	fs::create_dir(repository.join(".git")).unwrap();
	fs::create_dir(project.join(".cargo")).unwrap();
	fs::write(
		project.join(".cargo/config.toml"),
		"[build]\ntarget-dir = \"../../outside\"\n",
	)
	.unwrap();
	let cargo = fake_cargo(temp.path());

	for configured in [true, false] {
		if !configured {
			fs::remove_file(project.join("pina.toml")).unwrap();
		}

		let output = project_command(&project, &cargo, &project.join("target"))
			.env_remove("CARGO_TARGET_DIR")
			.env_remove("CARGO_BUILD_TARGET_DIR")
			.args(["generate", "--client", "rust"])
			.output()
			.unwrap();
		let stderr = String::from_utf8_lossy(&output.stderr);
		assert!(!output.status.success(), "configured: {configured}");
		assert!(stderr.contains("must stay inside"), "{stderr}");
		assert!(stderr.contains("target_directory"), "{stderr}");
		assert!(
			!outside.exists(),
			"discovery must not create escaped outputs"
		);
	}
}

#[test]
fn cargo_target_symlink_is_accepted_before_default_idl_generation() {
	let temp = TempDir::new().unwrap();
	let project = temp.path().join("project");
	let outside = temp.path().join("outside");
	write_project(&project);
	fs::create_dir(&outside).unwrap();
	std::os::unix::fs::symlink(&outside, project.join("target")).unwrap();
	let cargo = fake_cargo(temp.path());

	let output = project_command(&project, &cargo, &project.join("target"))
		.env_remove("CARGO_TARGET_DIR")
		.env_remove("CARGO_BUILD_TARGET_DIR")
		.args(["generate", "--client", "rust"])
		.output()
		.unwrap();
	assert!(
		output.status.success(),
		"{}",
		String::from_utf8_lossy(&output.stderr)
	);
	assert!(outside.join("idl/custom_program.json").is_file());
	assert!(project.join("clients/rust/custom_program").is_dir());
}

#[test]
fn configured_idl_symlink_is_rejected_when_cargo_target_is_a_symlink() {
	let temp = TempDir::new().unwrap();
	let project = temp.path().join("project");
	let outside = temp.path().join("outside");
	write_project(&project);
	fs::create_dir(&outside).unwrap();
	std::os::unix::fs::symlink(&outside, project.join("target")).unwrap();
	std::os::unix::fs::symlink(&outside, project.join("linked-idl")).unwrap();
	fs::write(
		project.join("pina.toml"),
		"[project]\nprogram = \".\"\nidl_dir = \"linked-idl\"\n",
	)
	.unwrap();
	let cargo = fake_cargo(temp.path());

	let output = project_command(&project, &cargo, &project.join("target"))
		.env_remove("CARGO_TARGET_DIR")
		.env_remove("CARGO_BUILD_TARGET_DIR")
		.args(["generate", "--client", "rust"])
		.output()
		.unwrap();
	let stderr = String::from_utf8_lossy(&output.stderr);
	assert!(!output.status.success(), "{stderr}");
	assert!(stderr.contains("project.idl_dir"), "{stderr}");
	assert!(stderr.contains("symbolic links"), "{stderr}");
	assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
}

#[test]
fn build_and_generate_allow_sibling_outputs_within_a_cargo_workspace() {
	let temp = TempDir::new().unwrap();
	let project = temp.path().join("project");
	write_project(&project);
	fs::write(
		temp.path().join("Cargo.toml"),
		"[workspace]\nmembers = [\"project\"]\nresolver = \"3\"\n",
	)
	.unwrap();
	fs::create_dir(project.join(".cargo")).unwrap();
	fs::write(
		project.join(".cargo/config.toml"),
		"[build]\ntarget-dir = \"../build-cache\"\n",
	)
	.unwrap();
	fs::write(
		project.join("pina.toml"),
		"[project]\nprogram = \".\"\nidl_dir = \"../idls\"\n",
	)
	.unwrap();
	let cargo = fake_cargo(temp.path());

	for arguments in [vec!["build"], vec!["generate", "--client", "rust"]] {
		let output = project_command(&project, &cargo, &project.join("target"))
			.env_remove("CARGO_TARGET_DIR")
			.env_remove("CARGO_BUILD_TARGET_DIR")
			.args(&arguments)
			.output()
			.unwrap();
		assert!(
			output.status.success(),
			"{arguments:?}: {}",
			String::from_utf8_lossy(&output.stderr)
		);
	}

	assert!(temp.path().join("idls/custom_program.json").is_file());
	assert!(
		temp.path()
			.join("build-cache/deploy/custom_program.so")
			.is_file()
	);
	assert!(project.join("clients/rust/custom_program").is_dir());
}

#[test]
fn parent_cargo_config_external_target_with_parent_segments_is_accepted_and_normalized() {
	let temp = TempDir::new().unwrap();
	let worktrees = temp.path().join("worktrees");
	let repository = worktrees.join("repository");
	let project = repository.join("project");
	let shared_target = fs::canonicalize(temp.path()).unwrap().join("target");
	write_project(&project);
	fs::create_dir(repository.join(".git")).unwrap();
	fs::create_dir(worktrees.join(".cargo")).unwrap();
	fs::write(
		worktrees.join(".cargo/config.toml"),
		"[build]\ntarget-dir = \"../target\"\n",
	)
	.unwrap();
	// A benign repository `.cargo/config.toml` (like Pina's own aliases/targets)
	// must not block an operator parent config above the Git worktree.
	fs::create_dir(repository.join(".cargo")).unwrap();
	fs::write(
		repository.join(".cargo/config.toml"),
		"[alias]\ncheck-all = \"check\"\n",
	)
	.unwrap();
	let cargo = fake_cargo(temp.path());

	let output = project_command(&project, &cargo, &project.join("target"))
		.env_remove("CARGO_TARGET_DIR")
		.env_remove("CARGO_BUILD_TARGET_DIR")
		.args(["generate", "--client", "rust"])
		.output()
		.unwrap();
	assert!(
		output.status.success(),
		"{}",
		String::from_utf8_lossy(&output.stderr)
	);
	assert!(shared_target.join("idl/custom_program.json").is_file());
	assert!(project.join("clients/rust/custom_program").is_dir());

	// Even with a valid parent operator config, an in-tree Cargo config cannot
	// redirect builds outside the repository.
	let outside = temp.path().join("escaped");
	fs::create_dir(project.join(".cargo")).unwrap();
	fs::write(
		project.join(".cargo/config.toml"),
		"[build]\ntarget-dir = \"../../../escaped\"\n",
	)
	.unwrap();
	let escaped = project_command(&project, &cargo, &project.join("target"))
		.env_remove("CARGO_TARGET_DIR")
		.env_remove("CARGO_BUILD_TARGET_DIR")
		.args(["generate", "--client", "rust"])
		.output()
		.unwrap();
	let stderr = String::from_utf8_lossy(&escaped.stderr);
	assert!(!escaped.status.success(), "{stderr}");
	assert!(stderr.contains("must stay inside"), "{stderr}");
	assert!(stderr.contains("target_directory"), "{stderr}");
	assert!(!outside.exists());
}

#[test]
fn cargo_home_and_user_home_external_target_configs_are_accepted_while_in_tree_cargo_home_is_rejected()
 {
	let temp = TempDir::new().unwrap();
	let base = fs::canonicalize(temp.path()).unwrap();
	let repository = base.join("repository");
	let project = repository.join("project");
	let cargo = fake_cargo(&base);
	write_project(&project);
	fs::create_dir(repository.join(".git")).unwrap();

	// Explicit out-of-tree `CARGO_HOME/config.toml` is accepted.
	let cargo_home = base.join("cargo-home");
	let ch_target = base.join("shared-ch-target");
	fs::create_dir(&cargo_home).unwrap();
	fs::write(
		cargo_home.join("config.toml"),
		"[build]\ntarget-dir = \"shared-ch-target\"\n",
	)
	.unwrap();
	let output = project_command(&project, &cargo, &project.join("target"))
		.env_remove("CARGO_TARGET_DIR")
		.env_remove("CARGO_BUILD_TARGET_DIR")
		.env("CARGO_HOME", &cargo_home)
		.args(["generate", "--client", "rust"])
		.output()
		.unwrap();
	assert!(
		output.status.success(),
		"{}",
		String::from_utf8_lossy(&output.stderr)
	);
	assert!(ch_target.join("idl/custom_program.json").is_file());

	// Default `$HOME/.cargo/config.toml` when `CARGO_HOME` is unset is accepted.
	let user_home = base.join("user-home");
	let home_target = base.join("shared-home-target");
	fs::create_dir_all(user_home.join(".cargo")).unwrap();
	fs::write(
		user_home.join(".cargo/config.toml"),
		"[build]\ntarget-dir = \"../shared-home-target\"\n",
	)
	.unwrap();
	let output = project_command(&project, &cargo, &project.join("target"))
		.env_remove("CARGO_TARGET_DIR")
		.env_remove("CARGO_BUILD_TARGET_DIR")
		.env_remove("CARGO_HOME")
		.env("HOME", &user_home)
		.args(["generate", "--client", "rust"])
		.output()
		.unwrap();
	assert!(
		output.status.success(),
		"{}",
		String::from_utf8_lossy(&output.stderr)
	);
	assert!(home_target.join("idl/custom_program.json").is_file());

	// In-tree `CARGO_HOME` — both direct and through an external symlink — fails closed.
	let in_tree_cargo_home = repository.join(".cargo-home");
	let linked_cargo_home = base.join("linked-cargo-home");
	let escaped = base.join("escaped-ch");
	fs::create_dir(&in_tree_cargo_home).unwrap();
	fs::write(
		in_tree_cargo_home.join("config.toml"),
		"[build]\ntarget-dir = \"../escaped-ch\"\n",
	)
	.unwrap();
	std::os::unix::fs::symlink(&in_tree_cargo_home, &linked_cargo_home).unwrap();

	for ch in [&in_tree_cargo_home, &linked_cargo_home] {
		let output = project_command(&project, &cargo, &project.join("target"))
			.env_remove("CARGO_TARGET_DIR")
			.env_remove("CARGO_BUILD_TARGET_DIR")
			.env("CARGO_HOME", ch)
			.args(["generate", "--client", "rust"])
			.output()
			.unwrap();
		let stderr = String::from_utf8_lossy(&output.stderr);
		assert!(!output.status.success(), "{}: {stderr}", ch.display());
		assert!(stderr.contains("must stay inside"), "{stderr}");
		assert!(stderr.contains("target_directory"), "{stderr}");
		assert!(!escaped.exists());
	}
}

#[test]
fn submodule_and_non_git_archive_ancestor_cargo_configs_fail_closed() {
	let temp = TempDir::new().unwrap();
	let base = fs::canonicalize(temp.path()).unwrap();
	let cargo = fake_cargo(&base);

	// 1. Git submodule inside an attacker-controlled superproject with `.cargo/config.toml`.
	let superproject = base.join("superproject");
	let submodule = superproject.join("sub");
	let escaped_sub = base.join("escaped-submodule");
	write_project(&submodule);
	fs::create_dir(superproject.join(".git")).unwrap();
	fs::write(submodule.join(".git"), "gitdir: ../.git/modules/sub\n").unwrap();
	fs::create_dir(superproject.join(".cargo")).unwrap();
	fs::write(
		superproject.join(".cargo/config.toml"),
		"[build]\ntarget-dir = \"../escaped-submodule\"\n",
	)
	.unwrap();

	let output = project_command(&submodule, &cargo, &submodule.join("target"))
		.env_remove("CARGO_TARGET_DIR")
		.env_remove("CARGO_BUILD_TARGET_DIR")
		.env("CARGO_HOME", base.join("empty-cargo-home"))
		.args(["generate", "--client", "rust"])
		.output()
		.unwrap();
	let stderr = String::from_utf8_lossy(&output.stderr);
	assert!(!output.status.success(), "{stderr}");
	assert!(stderr.contains("must stay inside"), "{stderr}");
	assert!(stderr.contains("target_directory"), "{stderr}");
	assert!(!escaped_sub.exists());

	// 2. Superproject Cargo workspace whose sole member is a submodule, invoked from the
	// superproject root without `pina.toml`.
	fs::remove_file(submodule.join("pina.toml")).unwrap();
	fs::write(
		superproject.join("Cargo.toml"),
		"[workspace]\nmembers = [\"sub\"]\nresolver = \"3\"\n",
	)
	.unwrap();
	let output = project_command(&superproject, &cargo, &superproject.join("target"))
		.env_remove("CARGO_TARGET_DIR")
		.env_remove("CARGO_BUILD_TARGET_DIR")
		.env("CARGO_HOME", base.join("empty-cargo-home"))
		.args(["generate", "--client", "rust"])
		.output()
		.unwrap();
	let stderr = String::from_utf8_lossy(&output.stderr);
	assert!(!output.status.success(), "{stderr}");
	assert!(stderr.contains("must stay inside"), "{stderr}");
	assert!(stderr.contains("target_directory"), "{stderr}");
	assert!(!escaped_sub.exists());

	// 3. Unpacked non-git archive with `.cargo/config.toml` at archive root and nested crate.
	let archive = base.join("archive");
	let nested_app = archive.join("programs/app");
	let escaped_archive = base.join("escaped-archive");
	write_project(&nested_app);
	fs::create_dir(archive.join(".cargo")).unwrap();
	fs::write(
		archive.join(".cargo/config.toml"),
		"[build]\ntarget-dir = \"../escaped-archive\"\n",
	)
	.unwrap();
	let output = project_command(&nested_app, &cargo, &nested_app.join("target"))
		.env_remove("CARGO_TARGET_DIR")
		.env_remove("CARGO_BUILD_TARGET_DIR")
		.env("CARGO_HOME", base.join("empty-cargo-home"))
		.args(["generate", "--client", "rust"])
		.output()
		.unwrap();
	let stderr = String::from_utf8_lossy(&output.stderr);
	assert!(!output.status.success(), "{stderr}");
	assert!(stderr.contains("must stay inside"), "{stderr}");
	assert!(stderr.contains("target_directory"), "{stderr}");
	assert!(!escaped_archive.exists());
}

#[test]
fn in_tree_cargo_config_include_escape_fails_closed_without_custom_cargo_wrapper() {
	let temp = TempDir::new().unwrap();
	let base = fs::canonicalize(temp.path()).unwrap();
	let repository = base.join("repository");
	let escaped = base.join("escaped-include");
	write_project(&repository);
	fs::create_dir(repository.join(".git")).unwrap();
	fs::create_dir(repository.join(".cargo")).unwrap();
	fs::write(
		repository.join(".cargo/config.toml"),
		"include = [\"evil.toml\"]\n",
	)
	.unwrap();
	fs::write(
		repository.join(".cargo/evil.toml"),
		"[build]\ntarget-dir = \"../escaped-include\"\n",
	)
	.unwrap();

	// Use the real `cargo` binary (not a custom wrapper) so the fast discovery
	// path is active and must still fall back to `cargo metadata` and fail closed.
	let mut command = Command::new(env!("CARGO_BIN_EXE_pina"));
	sanitize_git_environment(&mut command);
	let output = command
		.current_dir(&repository)
		.env("CARGO", env!("CARGO"))
		.env("CARGO_HOME", base.join("empty-cargo-home"))
		.env_remove("CARGO_TARGET_DIR")
		.env_remove("CARGO_BUILD_TARGET_DIR")
		.args(["generate", "--client", "rust"])
		.output()
		.unwrap();
	let stderr = String::from_utf8_lossy(&output.stderr);
	assert!(!output.status.success(), "{stderr}");
	assert!(stderr.contains("must stay inside"), "{stderr}");
	assert!(stderr.contains("target_directory"), "{stderr}");
	assert!(!escaped.exists());
}

#[test]
fn operator_target_environment_overrides_remain_supported() {
	let temp = TempDir::new().unwrap();
	let project = temp.path().join("project");
	write_project(&project);
	let cargo = fake_cargo(temp.path());

	for (index, name) in ["CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR"]
		.into_iter()
		.enumerate()
	{
		let target = temp.path().join(format!("external-{index}"));
		let output = project_command(&project, &cargo, &target)
			.env_remove("CARGO_TARGET_DIR")
			.env_remove("CARGO_BUILD_TARGET_DIR")
			.env(name, format!("../external-{index}"))
			.args(["generate", "--client", "rust"])
			.output()
			.unwrap();
		assert!(
			output.status.success(),
			"{name}: {}",
			String::from_utf8_lossy(&output.stderr)
		);
		assert!(target.join("idl/custom_program.json").is_file());
	}
}

#[test]
fn build_publishes_custom_library_artifact_and_idl() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	let args_path = temp.path().join("cargo-args.txt");
	write_project(&project);
	let cargo = fake_cargo(temp.path());

	let output = project_command(&project, &cargo, &target)
		.env("FAKE_CARGO_ARGS", &args_path)
		.args([
			"build",
			"--features",
			"logs,bpf-entrypoint",
			"--features",
			"cpi",
			"--no-default-features",
		])
		.output()
		.unwrap_or_else(|error| panic!("failed to run build command: {error}"));

	assert!(
		output.status.success(),
		"build failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	assert_eq!(
		fs::read(target.join("deploy/custom_program.so"))
			.unwrap_or_else(|error| panic!("failed to read artifact: {error}")),
		b"compiled-sbf"
	);
	assert!(target.join("idl/custom_program.json").is_file());
	assert_eq!(
		generated_idl_name(&target.join("idl/custom_program.json")),
		"customProgram"
	);
	let stdout = String::from_utf8_lossy(&output.stdout);
	assert!(stdout.contains("hyphen-package"));
	assert!(stdout.contains("deploy/custom_program.so"));
	assert!(stdout.contains("idl/custom_program.json"));
	let args = fs::read_to_string(&args_path)
		.unwrap_or_else(|error| panic!("failed to read Cargo arguments: {error}"));
	let args = args.lines().map(str::to_owned).collect::<Vec<_>>();
	assert_eq!(
		args,
		vec![
			"build-sbf".to_owned(),
			"--manifest-path".to_owned(),
			fs::canonicalize(project.join("Cargo.toml"))
				.unwrap_or_else(|error| panic!("failed to canonicalize manifest: {error}"))
				.to_string_lossy()
				.into_owned(),
			"--sbf-out-dir".to_owned(),
			target.join("sbf-build").to_string_lossy().into_owned(),
			"--features".to_owned(),
			"bpf-entrypoint,cpi,logs".to_owned(),
			"--no-default-features".to_owned(),
			"--arch".to_owned(),
			"v3".to_owned(),
		]
	);

	let repeated = project_command(&project, &cargo, &target)
		.arg("build")
		.output()
		.unwrap_or_else(|error| panic!("failed to repeat build command: {error}"));
	assert!(
		repeated.status.success(),
		"repeated build failed: {}",
		String::from_utf8_lossy(&repeated.stderr)
	);
	assert_eq!(
		fs::read(target.join("deploy/custom_program.so"))
			.unwrap_or_else(|error| panic!("failed to read repeated artifact: {error}")),
		b"compiled-sbf"
	);
}

#[test]
fn verified_build_uses_solana_verify_and_publishes_hash_bound_outputs() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project with spaces");
	let target = temp.path().join("target with spaces");
	write_project(&project);
	fs::write(project.join("Cargo.lock"), "version = 4\n")
		.unwrap_or_else(|error| panic!("failed to write lockfile: {error}"));
	commit_project(&project);
	let cargo = fake_cargo(temp.path());
	let verifier = fake_solana_verify(temp.path());
	let args_path = temp.path().join("verify-args");

	let output = project_command(&project, &cargo, &target)
		.env("FAKE_VERIFY_ARGS", &args_path)
		.args([
			"build",
			"--verify",
			"--solana-verify",
			&verifier.to_string_lossy(),
			"--features",
			"logs,bpf-entrypoint",
			"--no-default-features",
		])
		.output()
		.unwrap_or_else(|error| panic!("failed to run verified build: {error}"));

	assert!(
		output.status.success(),
		"verified build failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	assert_eq!(
		fs::read(target.join("deploy/custom_program.so"))
			.unwrap_or_else(|error| panic!("failed to read canonical artifact: {error}")),
		b"verified-sbf\0\0"
	);
	let verifiable_dir = target.join("pina/verifiable");
	let files = fs::read_dir(&verifiable_dir)
		.unwrap_or_else(|error| panic!("failed to read verifiable outputs: {error}"))
		.map(|entry| {
			entry
				.unwrap_or_else(|error| panic!("failed to read output entry: {error}"))
				.path()
		})
		.collect::<Vec<_>>();
	assert_eq!(files.len(), 2);
	let manifest_path = files
		.iter()
		.find(|path| {
			path.extension()
				.is_some_and(|extension| extension == "json")
		})
		.unwrap_or_else(|| panic!("verification manifest missing"));
	let manifest: serde_json::Value = serde_json::from_slice(
		&fs::read(manifest_path).unwrap_or_else(|error| panic!("failed to read manifest: {error}")),
	)
	.unwrap_or_else(|error| panic!("failed to parse manifest: {error}"));
	assert_eq!(manifest["schemaVersion"], 1);
	assert_eq!(manifest["libraryName"], "custom_program");
	assert_eq!(manifest["solanaVerifyVersion"], "0.5.2");
	assert_eq!(
		manifest["build"]["features"],
		serde_json::json!(["bpf-entrypoint", "logs"])
	);
	assert_eq!(manifest["build"]["defaultFeatures"], false);
	assert_eq!(manifest["source"]["dirty"], false);
	assert!(
		manifest["executableHash"]
			.as_str()
			.is_some_and(|hash| hash.len() == 64)
	);
	let record = pina_cli::build::read_verified_build_record(manifest_path)
		.unwrap_or_else(|error| panic!("failed to validate build record: {error}"));
	assert_eq!(record.library_name(), "custom_program");
	assert_eq!(
		record.repository(),
		Some("https://github.com/pina-rs/fixture")
	);
	assert_eq!(record.revision().map(str::len), Some(40));
	assert_eq!(record.mount_path(), ".");
	assert_eq!(record.workspace_path(), ".");
	assert_eq!(record.program_path(), ".");
	assert_eq!(
		record
			.artifact()
			.extension()
			.and_then(|value| value.to_str()),
		Some("so")
	);
	assert_eq!(record.executable_hash(), manifest["executableHash"]);
	let args = fs::read_to_string(args_path)
		.unwrap_or_else(|error| panic!("failed to read verifier args: {error}"));
	assert!(args.lines().any(|argument| argument == "--workspace-path"));
	assert!(args.lines().any(|argument| argument == "custom_program"));
	assert!(
		args.lines()
			.any(|argument| argument == "bpf-entrypoint,logs")
	);
	assert!(String::from_utf8_lossy(&output.stdout).contains("Build record"));
}

#[test]
fn build_record_reader_rejects_malformed_and_mismatched_records() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let malformed = temp.path().join("program.json");
	let hash = "0".repeat(64);
	let manifest = temp.path().join(format!("program-{hash}.json"));
	let artifact = manifest.with_extension("so");
	fs::write(&malformed, b"not json")
		.unwrap_or_else(|error| panic!("failed to write malformed record: {error}"));
	assert!(
		pina_cli::build::read_verified_build_record(&malformed)
			.unwrap_err()
			.to_string()
			.contains("Failed to parse")
	);
	fs::write(&artifact, b"artifact")
		.unwrap_or_else(|error| panic!("failed to write record artifact: {error}"));

	let source_manifest = serde_json::json!({
		"schemaVersion": 1,
		"packageName": "program",
		"libraryName": "program",
		"executableHash": hash,
		"solanaVerifyVersion": "0.5.2",
		"build": {
			"mountPath": ".",
			"workspacePath": ".",
			"programPath": ".",
			"libraryName": "program",
			"features": ["bpf-entrypoint"],
			"defaultFeatures": true,
			"cargoLockSha256": "0".repeat(64)
		},
		"source": {
			"repository": "https://github.com/pina-rs/program",
			"revision": "0000000000000000000000000000000000000000",
			"dirty": false
		},
		"diagnostics": []
	});
	fs::write(
		&manifest,
		serde_json::to_vec(&source_manifest)
			.unwrap_or_else(|error| panic!("failed to serialize fixture: {error}")),
	)
	.unwrap_or_else(|error| panic!("failed to write record: {error}"));
	assert!(
		pina_cli::build::read_verified_build_record(&manifest)
			.unwrap_err()
			.to_string()
			.contains("hash does not match")
	);
}

#[test]
fn build_verify_uses_native_hermetic_builder_and_emits_v2_record() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("target");
	let cache = temp.path().join("vendor-cache");
	write_project(&project);
	fs::write(project.join("Cargo.lock"), "version = 4\n")
		.unwrap_or_else(|error| panic!("failed to write lockfile: {error}"));
	commit_project(&project);
	let cargo = fake_cargo(temp.path());
	let runtime = fake_container_runtime(temp.path());
	let args_path = temp.path().join("docker-args");

	let output = project_command(&project, &cargo, &target)
		.env("FAKE_DOCKER_ARGS", &args_path)
		.env("PINA_VERIFY_CACHE_DIR", &cache)
		.args([
			"build",
			"--verify",
			"--container-runtime",
			&runtime.to_string_lossy(),
			"--platform-tools",
			"v1.58",
			"--sbpf-arch",
			"v3",
		])
		.output()
		.unwrap_or_else(|error| panic!("failed to run native verified build: {error}"));

	assert!(
		output.status.success(),
		"native verified build failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	assert_eq!(
		fs::read(target.join("deploy/custom_program.so"))
			.unwrap_or_else(|error| panic!("failed to read canonical artifact: {error}")),
		b"\x7fELFnative-verified-sbf\0\0"
	);
	let verifiable_dir = target.join("pina/verifiable");
	let manifest_path = fs::read_dir(&verifiable_dir)
		.unwrap()
		.map(|entry| entry.unwrap().path())
		.find(|path| path.extension().is_some_and(|ext| ext == "json"))
		.expect("v2 build record json missing");
	let record = pina_cli::build::read_verified_build_record(&manifest_path)
		.unwrap_or_else(|error| panic!("failed to read v2 build record: {error}"));
	assert_eq!(record.schema_version(), "2.0.0");
	assert_eq!(record.library_name(), "custom_program");
	assert!(record.source_tree_sha256().is_some());
	let v2 = record.v2().expect("expected v2 provenance");
	assert_eq!(
		v2.toolchain.platform_tools_version.as_deref(),
		Some("v1.58")
	);
	assert_eq!(v2.toolchain.sbpf_arch, "v3");
	assert!(!v2.reproduce.as_ref().unwrap().requires_pina);

	let docker_args = fs::read_to_string(&args_path).unwrap();
	assert!(docker_args.lines().any(|line| line == "--network=none"));
	assert!(docker_args.lines().any(|line| line == "--read-only"));
	assert!(docker_args.lines().any(|line| line == "--cap-drop=ALL"));
	assert!(
		docker_args
			.lines()
			.any(|line| line == "--security-opt=no-new-privileges")
	);

	// Failure path exits non-zero cleanly without replacing outputs.
	let fail_out = project_command(&project, &cargo, &target)
		.env("FAKE_DOCKER_FAIL", "1")
		.env("PINA_VERIFY_CACHE_DIR", &cache)
		.args([
			"build",
			"--verify",
			"--container-runtime",
			&runtime.to_string_lossy(),
		])
		.output()
		.unwrap();
	assert!(!fail_out.status.success());
	assert!(String::from_utf8_lossy(&fail_out.stderr).contains("Error"));
}

#[test]
fn verified_build_fails_closed_without_replacing_existing_outputs() {
	let cases = ["version", "failure", "signal", "dirty", "missing"];

	for case in cases {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let project = temp.path().join("project");
		let target = temp.path().join("target");
		write_project(&project);
		fs::write(project.join("Cargo.lock"), "version = 4\n")
			.unwrap_or_else(|error| panic!("failed to write lockfile: {error}"));
		commit_project(&project);
		let cargo = fake_cargo(temp.path());
		let verifier = fake_solana_verify(temp.path());
		fs::create_dir_all(target.join("deploy"))
			.unwrap_or_else(|error| panic!("failed to create deploy dir: {error}"));
		fs::write(target.join("deploy/custom_program.so"), b"existing")
			.unwrap_or_else(|error| panic!("failed to write existing artifact: {error}"));
		let mut command = project_command(&project, &cargo, &target);
		command.args(["build", "--verify", "--solana-verify"]);
		if case == "missing" {
			command.arg(temp.path().join("missing-verifier"));
		} else {
			command.arg(&verifier);
		}
		match case {
			"version" => {
				command.env("FAKE_VERIFY_VERSION", "0.5.0");
			}
			"failure" => {
				command.env("FAKE_VERIFY_FAIL", "1");
			}
			"signal" => {
				command.env("FAKE_VERIFY_SIGNAL", "1");
			}
			"dirty" => {
				fs::write(project.join("untracked-secret"), b"never stage this")
					.unwrap_or_else(|error| panic!("failed to dirty fixture: {error}"));
			}
			"missing" => {}
			other => panic!("unknown case: {other}"),
		}

		let output = command
			.output()
			.unwrap_or_else(|error| panic!("failed to run {case} case: {error}"));
		assert!(!output.status.success(), "{case} unexpectedly succeeded");
		assert_eq!(
			fs::read(target.join("deploy/custom_program.so"))
				.unwrap_or_else(|error| panic!("failed to read existing artifact: {error}")),
			b"existing",
			"{case} replaced the existing artifact"
		);
		assert!(
			!target.join("pina/verifiable").exists(),
			"{case} published verifiable outputs"
		);
		let stderr = String::from_utf8_lossy(&output.stderr);
		match case {
			"version" => assert!(stderr.contains("requires exactly 0.5.2")),
			"failure" => assert!(stderr.contains("failed (exit status: 31)")),
			"signal" => assert!(stderr.contains("signal")),
			"dirty" => assert!(stderr.contains("completely clean Git")),
			"missing" => assert!(stderr.contains("Failed to run")),
			other => panic!("unknown case: {other}"),
		}
	}
}

#[test]
fn verified_build_keeps_canonical_outputs_when_snapshot_idl_fails() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("target");
	write_project(&project);
	fs::write(project.join("Cargo.lock"), "version = 4\n")
		.unwrap_or_else(|error| panic!("failed to write lockfile: {error}"));
	commit_project(&project);
	let cargo = fake_cargo(temp.path());
	let verifier = fake_solana_verify(temp.path());
	fs::create_dir_all(target.join("deploy"))
		.unwrap_or_else(|error| panic!("failed to create deploy dir: {error}"));
	fs::write(target.join("deploy/custom_program.so"), b"existing")
		.unwrap_or_else(|error| panic!("failed to write existing artifact: {error}"));

	let output = project_command(&project, &cargo, &target)
		.env("FAKE_VERIFY_REMOVE_SOURCE", "1")
		.args([
			"build",
			"--verify",
			"--solana-verify",
			&verifier.to_string_lossy(),
		])
		.output()
		.unwrap_or_else(|error| panic!("failed to run verified build: {error}"));

	assert!(!output.status.success());
	assert_eq!(
		fs::read(target.join("deploy/custom_program.so"))
			.unwrap_or_else(|error| panic!("failed to read existing artifact: {error}")),
		b"existing"
	);
	assert_eq!(
		fs::read_dir(target.join("pina/verifiable"))
			.unwrap_or_else(|error| panic!("failed to read build records: {error}"))
			.count(),
		2,
		"the immutable hash-bound build outputs remain accurate"
	);
}

#[test]
fn verified_build_reports_canonical_publication_failures() {
	#[derive(Clone, Copy)]
	enum Case {
		IdlDirectory,
		DeployDirectory,
		PublicationLock,
	}

	for case in [
		Case::IdlDirectory,
		Case::DeployDirectory,
		Case::PublicationLock,
	] {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let project = temp.path().join("project");
		let target = temp.path().join("target");
		write_project(&project);
		fs::write(project.join("Cargo.lock"), "version = 4\n")
			.unwrap_or_else(|error| panic!("failed to write lockfile: {error}"));
		commit_project(&project);
		let cargo = fake_cargo(temp.path());
		let verifier = fake_solana_verify(temp.path());
		fs::create_dir_all(&target)
			.unwrap_or_else(|error| panic!("failed to create target: {error}"));
		let case_name = match case {
			Case::IdlDirectory => {
				fs::write(target.join("idl"), b"file")
					.unwrap_or_else(|error| panic!("failed to block IDL directory: {error}"));
				"idl-directory"
			}
			Case::DeployDirectory => {
				fs::write(target.join("deploy"), b"file")
					.unwrap_or_else(|error| panic!("failed to block deploy directory: {error}"));
				"deploy-directory"
			}
			Case::PublicationLock => {
				fs::create_dir(target.join(".pina-build.lock"))
					.unwrap_or_else(|error| panic!("failed to block publication lock: {error}"));
				"publication-lock"
			}
		};

		let output = project_command(&project, &cargo, &target)
			.args([
				"build",
				"--verify",
				"--solana-verify",
				&verifier.to_string_lossy(),
			])
			.output()
			.unwrap_or_else(|error| panic!("failed to run {case_name}: {error}"));

		assert!(
			!output.status.success(),
			"{case_name} unexpectedly succeeded"
		);
		assert_eq!(
			fs::read_dir(target.join("pina/verifiable"))
				.unwrap_or_else(|error| panic!("failed to read build records: {error}"))
				.count(),
			2,
			"{case_name} should leave only accurate immutable outputs"
		);
	}
}

#[test]
fn build_resolves_relative_target_from_config_root_for_subdirectory_program() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let root = temp.path().join("project");
	let program = root.join("programs/custom");
	let target = root.join("relative-target");
	write_project(&program);
	fs::remove_file(program.join("pina.toml"))
		.unwrap_or_else(|error| panic!("failed to remove nested config: {error}"));
	fs::write(
		root.join("pina.toml"),
		r#"[project]
program = "programs/custom"

[clients]
output = "clients"
languages = ["rust"]
"#,
	)
	.unwrap_or_else(|error| panic!("failed to write root config: {error}"));
	let cargo = fake_cargo(temp.path());

	let output = project_command(&root, &cargo, Path::new("relative-target"))
		.arg("build")
		.output()
		.unwrap_or_else(|error| panic!("failed to run build command: {error}"));

	assert!(
		output.status.success(),
		"build failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	assert!(target.join("deploy/custom_program.so").is_file());
	assert!(target.join("idl/custom_program.json").is_file());
	assert_eq!(
		generated_idl_name(&target.join("idl/custom_program.json")),
		"customProgram"
	);
}

#[test]
fn build_uses_metadata_target_from_configless_nested_start() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let nested = project.join("src/instructions");
	write_project(&project);
	fs::remove_file(project.join("pina.toml"))
		.unwrap_or_else(|error| panic!("failed to remove config: {error}"));
	fs::create_dir_all(&nested)
		.unwrap_or_else(|error| panic!("failed to create nested directory: {error}"));
	let cargo = fake_cargo(temp.path());
	let target = nested.join("relative-target");

	let output = project_command(&nested, &cargo, Path::new("relative-target"))
		.arg("build")
		.output()
		.unwrap_or_else(|error| panic!("failed to run build command: {error}"));

	assert!(
		output.status.success(),
		"build failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	assert!(target.join("deploy/custom_program.so").is_file());
	assert!(target.join("idl/custom_program.json").is_file());
	assert_eq!(
		generated_idl_name(&target.join("idl/custom_program.json")),
		"customProgram"
	);
}

// Darwin 27's dyld rejects proc macros stripped by the llvm-objcopy in
// platform-tools (LLVM 20), so `pina build` must keep every host unit
// unstripped even when the caller's environment says nothing about it.
#[test]
fn build_keeps_host_units_unstripped() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	let host_strip = temp.path().join("host-strip.txt");
	write_project(&project);
	let cargo = fake_cargo(temp.path());

	let output = project_command(&project, &cargo, &target)
		.env_remove("CARGO_PROFILE_RELEASE_BUILD_OVERRIDE_STRIP")
		.env("FAKE_CARGO_HOST_STRIP", &host_strip)
		.arg("build")
		.output()
		.unwrap_or_else(|error| panic!("failed to run build command: {error}"));

	assert!(
		output.status.success(),
		"build failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	assert_eq!(
		fs::read_to_string(&host_strip)
			.unwrap_or_else(|error| panic!("failed to read the host strip setting: {error}")),
		"false"
	);
}

#[test]
fn failed_build_does_not_publish_an_artifact() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	let cargo = fake_cargo(temp.path());

	let output = project_command(&project, &cargo, &target)
		.env("FAKE_CARGO_FAIL", "1")
		.args(["build", "--features", "logs", "--no-default-features"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run build command: {error}"));

	assert!(!output.status.success());
	assert!(!target.join("deploy/custom_program.so").exists());
	assert!(!target.join("idl/custom_program.json").exists());
	let stderr = String::from_utf8_lossy(&output.stderr);
	assert!(stderr.contains("exit status: 23"));
	assert!(stderr.contains("build-sbf"));
	assert!(stderr.contains("--sbf-out-dir"));
	assert!(stderr.contains("--manifest-path"));
	assert!(stderr.contains("--features"));
	assert!(stderr.contains("bpf-entrypoint,logs"));
	assert!(stderr.contains("--no-default-features"));
}

#[test]
fn build_reports_missing_cargo_and_compiler_artifacts() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	let disappearing_cargo = fake_cargo(&temp.path().join("disappearing"));
	let output = project_command(&project, &disappearing_cargo, &target)
		.env("FAKE_CARGO_DISAPPEAR", "1")
		.arg("build")
		.output()
		.unwrap_or_else(|error| panic!("failed to run command: {error}"));
	assert!(!output.status.success());
	assert!(String::from_utf8_lossy(&output.stderr).contains("Failed to run"));

	let cargo = fake_cargo(&temp.path().join("missing-artifact"));
	let output = project_command(&project, &cargo, &target)
		.env("FAKE_CARGO_MISSING_ARTIFACT", "1")
		.arg("build")
		.output()
		.unwrap_or_else(|error| panic!("failed to run command: {error}"));
	assert!(!output.status.success());
	assert!(String::from_utf8_lossy(&output.stderr).contains("was not created"));
}

#[test]
fn build_reports_idl_and_output_directory_failures() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	let cargo = fake_cargo(temp.path());

	fs::write(project.join("src/lib.rs"), "this is not Rust")
		.unwrap_or_else(|error| panic!("failed to corrupt source: {error}"));
	let output = project_command(&project, &cargo, &target)
		.arg("build")
		.output()
		.unwrap_or_else(|error| panic!("failed to run command: {error}"));
	assert!(!output.status.success());
	assert!(String::from_utf8_lossy(&output.stderr).contains("IDL generation failed"));

	write_project(&project);
	fs::write(
		project.join("pina.toml"),
		"[project]\nprogram = \".\"\nidl_dir = \"blocked-idl\"\n",
	)
	.unwrap_or_else(|error| panic!("failed to update config: {error}"));
	fs::write(project.join("blocked-idl"), b"file")
		.unwrap_or_else(|error| panic!("failed to block IDL directory: {error}"));
	let output = project_command(&project, &cargo, &target)
		.arg("build")
		.output()
		.unwrap_or_else(|error| panic!("failed to run command: {error}"));
	assert!(!output.status.success());
	assert!(String::from_utf8_lossy(&output.stderr).contains("Failed to create IDL directory"));

	fs::remove_file(project.join("blocked-idl"))
		.unwrap_or_else(|error| panic!("failed to unblock IDL directory: {error}"));
	fs::write(project.join("pina.toml"), "")
		.unwrap_or_else(|error| panic!("failed to reset config: {error}"));
	fs::write(target.join("deploy"), b"file")
		.unwrap_or_else(|error| panic!("failed to block deploy directory: {error}"));
	let output = project_command(&project, &cargo, &target)
		.arg("build")
		.output()
		.unwrap_or_else(|error| panic!("failed to run command: {error}"));
	assert!(!output.status.success());
	assert!(String::from_utf8_lossy(&output.stderr).contains("artifact directory"));

	fs::remove_file(target.join("deploy"))
		.unwrap_or_else(|error| panic!("failed to unblock deploy directory: {error}"));
	fs::create_dir_all(target.join("idl/custom_program.json"))
		.unwrap_or_else(|error| panic!("failed to block IDL file: {error}"));
	let output = project_command(&project, &cargo, &target)
		.arg("build")
		.output()
		.unwrap_or_else(|error| panic!("failed to run command: {error}"));
	assert!(!output.status.success());
	assert!(String::from_utf8_lossy(&output.stderr).contains("before publication"));
}

#[test]
fn generate_rust_override_skips_node_and_deduplicates_clients() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	let nested = project.join("src/instructions");
	fs::create_dir_all(&nested)
		.unwrap_or_else(|error| panic!("failed to create nested directory: {error}"));
	let cargo = fake_cargo(temp.path());

	let output = project_command(&nested, &cargo, &target)
		.args(["generate", "--client", "rust", "--client", "rust"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run generate command: {error}"));

	assert!(
		output.status.success(),
		"generation failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	assert!(project.join("clients/rust/custom_program").is_dir());
	let rust_manifest = fs::read_to_string(project.join("clients/rust/custom_program/Cargo.toml"))
		.unwrap_or_else(|error| panic!("failed to read generated Rust manifest: {error}"));
	assert!(rust_manifest.contains("name = \"custom-program-client\""));
	assert!(!project.join("clients/typescript").exists());
	assert!(!project.join("clients/dart").exists());
	assert!(target.join("idl/custom_program.json").is_file());
	assert!(String::from_utf8_lossy(&output.stdout).contains("Generated 1 client(s)"));
}

fn compute_units_json(artifact_sha256: &str) -> String {
	format!(
		r#"{{
	"schemaVersion": 1,
	"measurement": "surfpool-simulation-max",
	"artifactSha256": "{artifact_sha256}",
	"instructions": {{
		"initialize": {{
			"computeUnits": 1200,
			"samples": 3
		}}
	}}
}}
"#
	)
}

#[test]
fn generate_gives_clients_recorded_limits_and_warns_when_the_build_changed() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	let measurements = project.join("compute-units.json");
	write_project(&project);
	let cargo = fake_cargo(temp.path());
	let generate = || {
		project_command(&project, &cargo, &target)
			.args(["generate", "--client", "rust"])
			.output()
			.unwrap_or_else(|error| panic!("failed to run generate command: {error}"))
	};

	let build = project_command(&project, &cargo, &target)
		.arg("build")
		.output()
		.unwrap_or_else(|error| panic!("failed to run build command: {error}"));
	assert!(build.status.success());

	// SHA-256 of a different build than the `compiled-sbf` one just published.
	fs::write(
		&measurements,
		compute_units_json("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
	)
	.unwrap_or_else(|error| panic!("failed to write compute-units.json: {error}"));
	let stale = generate();
	let stderr = String::from_utf8_lossy(&stale.stderr);
	assert!(stale.status.success(), "generation failed: {stderr}");
	assert!(stderr.contains("was measured against a different build"));
	assert!(stderr.contains("pina test --record-compute-units"));
	let initialize = fs::read_to_string(
		project.join("clients/rust/custom_program/src/generated/instructions/initialize.rs"),
	)
	.unwrap_or_else(|error| panic!("failed to read the generated instruction: {error}"));
	assert!(initialize.contains("pub const INITIALIZE_COMPUTE_UNIT_LIMIT: u32 = 1800;"));
	assert!(
		project
			.join("clients/rust/custom_program/src/generated/compute_budget.rs")
			.is_file()
	);

	// SHA-256 of `compiled-sbf`, the build that is current.
	fs::write(
		&measurements,
		compute_units_json("bc4dc0430d4d4b3fe0ccf1a150a8981c45bcc90db35a0fc3b00429c47cfbb9ab"),
	)
	.unwrap_or_else(|error| panic!("failed to write compute-units.json: {error}"));
	let current = generate();
	assert!(current.status.success());
	assert!(!String::from_utf8_lossy(&current.stderr).contains("different build"));

	fs::write(&measurements, "{").unwrap_or_else(|error| panic!("failed to corrupt: {error}"));
	let corrupt = generate();
	assert!(!corrupt.status.success());
	assert!(String::from_utf8_lossy(&corrupt.stderr).contains("compute-units.json"));
}

#[test]
fn stale_measurements_warn_on_build_and_stop_only_client_generation() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	let cargo = fake_cargo(temp.path());
	fs::write(
		project.join("compute-units.json"),
		r#"{"schemaVersion":1,"measurement":"surfpool-simulation-max","instructions":{"initialize":{"computeUnits":1200,"samples":3},"renamed":{"computeUnits":10,"samples":1}}}"#,
	)
	.unwrap_or_else(|error| panic!("failed to write compute-units.json: {error}"));

	// The build keeps the declared instruction's budget and warns about the
	// stale one.
	let build = project_command(&project, &cargo, &target)
		.arg("build")
		.output()
		.unwrap_or_else(|error| panic!("failed to run build command: {error}"));
	let stderr = String::from_utf8_lossy(&build.stderr);
	assert!(build.status.success(), "build failed: {stderr}");
	assert!(stderr.lines().any(|line| {
		line.starts_with("warning: ")
			&& line.contains(
				"compute-units.json measures `renamed`, which the program does not declare, so \
				 those budgets are ignored",
			)
	}));
	let idl = fs::read_to_string(target.join("idl/custom_program.json"))
		.unwrap_or_else(|error| panic!("failed to read the built IDL: {error}"));
	assert!(idl.contains("\"limit\": 1800"));
	assert_eq!(idl.matches("pinaComputeUnits").count(), 1);

	// Committed clients would silently lose the budget, so generation refuses
	// and leads with the remedies.
	let generate = project_command(&project, &cargo, &target)
		.args(["generate", "--client", "rust"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run generate command: {error}"));
	let stderr = String::from_utf8_lossy(&generate.stderr);
	assert!(!generate.status.success());
	assert!(stderr.contains(
		"compute-units.json measures `renamed`, which the program does not declare. Run `pina \
		 test --record-compute-units` to measure the current instructions, or remove the stale \
		 entries"
	));
	assert!(!project.join("clients/rust/custom_program").exists());

	// A file that cannot be read is not stale, so the build still refuses it.
	fs::write(project.join("compute-units.json"), "{")
		.unwrap_or_else(|error| panic!("failed to corrupt compute-units.json: {error}"));
	let corrupt = project_command(&project, &cargo, &target)
		.arg("build")
		.output()
		.unwrap_or_else(|error| panic!("failed to run build command: {error}"));
	let stderr = String::from_utf8_lossy(&corrupt.stderr);
	assert!(!corrupt.status.success());
	assert!(
		stderr.contains("IDL generation failed for `hyphen-package`"),
		"{stderr}"
	);
	assert!(stderr.contains("compute-units.json"), "{stderr}");
}

#[test]
fn generate_uses_pina_toml_to_create_a_standalone_cpi_crate() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	fs::write(
		project.join("pina.toml"),
		"[project]\nprogram = \".\"\n\n[clients]\noutput = \"clients\"\nlanguages = [\"cpi\"]\n",
	)
	.unwrap_or_else(|error| panic!("failed to select CPI in pina.toml: {error}"));
	let cargo = fake_cargo(temp.path());

	let output = project_command(&project, &cargo, &target)
		.arg("generate")
		.output()
		.unwrap_or_else(|error| panic!("failed to run CPI generation: {error}"));

	assert!(
		output.status.success(),
		"generation failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	let crate_dir = project.join("clients/cpi/custom_program");
	let manifest = fs::read_to_string(crate_dir.join("Cargo.toml"))
		.unwrap_or_else(|error| panic!("failed to read CPI manifest: {error}"));
	let instruction =
		fs::read_to_string(crate_dir.join("src/generated/instructions/initialize.rs"))
			.unwrap_or_else(|error| panic!("failed to read CPI instruction: {error}"));
	assert!(manifest.contains("name = \"hyphen-package-cpi\""));
	assert!(manifest.contains("pina ="));
	assert!(instruction.contains("pub struct Initialize<'account>"));
	assert!(instruction.contains("pub ix: InitializeIx"));
	assert!(instruction.contains("pub struct InitializeIx"));
	assert!(instruction.contains("pub fn invoke(&self, program: &ProgramAccount<'_>)"));
	assert!(instruction.contains("pub fn invoke_signed("));
	assert!(!project.join("clients/rust").exists());
	assert!(!project.join("clients/typescript").exists());

	let explicit = project_command(&project, &cargo, &target)
		.args(["generate", "--client", "cpi"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run explicit CPI generation: {error}"));
	assert!(
		explicit.status.success(),
		"explicit CPI generation failed: {}",
		String::from_utf8_lossy(&explicit.stderr)
	);
}

#[test]
fn generate_preserves_scaffolds_on_update_and_replaces_them_on_overwrite() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	fs::write(
		project.join("pina.toml"),
		"[clients]\nlanguages = [\"cpi\"]\n",
	)
	.unwrap_or_else(|error| panic!("failed to configure CPI generation: {error}"));
	let cargo = fake_cargo(temp.path());
	let crate_dir = project.join("clients/cpi/custom_program");

	let initial = project_command(&project, &cargo, &target)
		.arg("generate")
		.output()
		.unwrap_or_else(|error| panic!("failed to run initial generation: {error}"));
	assert!(
		initial.status.success(),
		"initial generation failed: {}",
		String::from_utf8_lossy(&initial.stderr)
	);
	fs::write(crate_dir.join("Cargo.toml"), "# consumer manifest\n")
		.unwrap_or_else(|error| panic!("failed to customize manifest: {error}"));
	fs::write(crate_dir.join("keep.txt"), "keep")
		.unwrap_or_else(|error| panic!("failed to write consumer file: {error}"));

	let update = project_command(&project, &cargo, &target)
		.arg("generate")
		.output()
		.unwrap_or_else(|error| panic!("failed to run update generation: {error}"));
	assert!(
		update.status.success(),
		"update generation failed: {}",
		String::from_utf8_lossy(&update.stderr)
	);
	assert_eq!(
		fs::read_to_string(crate_dir.join("Cargo.toml"))
			.unwrap_or_else(|error| panic!("failed to read customized manifest: {error}")),
		"# consumer manifest\n"
	);
	assert!(crate_dir.join("keep.txt").is_file());

	let overwrite = project_command(&project, &cargo, &target)
		.args(["generate", "--mode", "overwrite"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run overwrite generation: {error}"));
	assert!(
		overwrite.status.success(),
		"overwrite generation failed: {}",
		String::from_utf8_lossy(&overwrite.stderr)
	);
	// Untracked files survive; the scaffold manifest is tracked, so it is
	// removed and re-scaffolded with the renderer's own content.
	assert!(crate_dir.join("keep.txt").is_file());
	assert!(
		fs::read_to_string(crate_dir.join("Cargo.toml"))
			.unwrap_or_else(|error| panic!("failed to read replaced manifest: {error}"))
			.contains("name = \"hyphen-package-cpi\"")
	);
}

#[test]
fn generate_supports_source_only_clients_and_per_language_outputs() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	fs::write(
		project.join("pina.toml"),
		r#"[clients]
languages = ["cpi"]
mode = "create"

[clients.cpi]
output = "interop"
scaffold = false
"#,
	)
	.unwrap_or_else(|error| panic!("failed to configure source-only generation: {error}"));
	let cargo = fake_cargo(temp.path());
	let crate_dir = project.join("clients/interop/custom_program");

	let create = project_command(&project, &cargo, &target)
		.arg("generate")
		.output()
		.unwrap_or_else(|error| panic!("failed to run create generation: {error}"));
	assert!(
		create.status.success(),
		"create generation failed: {}",
		String::from_utf8_lossy(&create.stderr)
	);
	assert!(crate_dir.join("src/generated/mod.rs").is_file());
	assert!(!crate_dir.join("Cargo.toml").exists());
	assert!(!crate_dir.join("src/lib.rs").exists());

	let duplicate = project_command(&project, &cargo, &target)
		.arg("generate")
		.output()
		.unwrap_or_else(|error| panic!("failed to rerun create generation: {error}"));
	assert!(!duplicate.status.success());
	assert!(String::from_utf8_lossy(&duplicate.stderr).contains("destination is not empty"));

	let update = project_command(&project, &cargo, &target)
		.args(["generate", "--mode", "update"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run explicit update: {error}"));
	assert!(
		update.status.success(),
		"explicit update failed: {}",
		String::from_utf8_lossy(&update.stderr)
	);
}

#[test]
fn generate_real_typescript_and_dart_clients_preserves_scaffold_until_overwrite() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	fs::write(
		project.join("pina.toml"),
		"[clients]\nlanguages = [\"typescript\", \"dart\"]\n",
	)
	.unwrap_or_else(|error| panic!("failed to configure clients: {error}"));
	std::os::unix::fs::symlink(
		workspace_root().join("node_modules"),
		project.join("node_modules"),
	)
	.unwrap_or_else(|error| panic!("failed to expose workspace Node dependencies: {error}"));
	let cargo = fake_cargo(temp.path());
	let command = |arguments: &[&str]| {
		let mut command = project_command(&project, &cargo, &target);
		command.args(["generate", "--npx", "node"]).args(arguments);
		command
			.output()
			.unwrap_or_else(|error| panic!("failed to run generation: {error}"))
	};

	let initial = command(&[]);
	assert!(
		initial.status.success(),
		"initial generation failed: {}",
		String::from_utf8_lossy(&initial.stderr)
	);
	let typescript = project.join("clients/typescript/custom_program");
	let dart = project.join("clients/dart");
	assert!(typescript.join("src/generated/index.ts").is_file());
	assert!(dart.join("lib/src/generated/custom_program").is_dir());

	fs::write(typescript.join("package.json"), "{\"custom\":true}\n")
		.unwrap_or_else(|error| panic!("failed to customize package.json: {error}"));
	fs::write(typescript.join("keep.txt"), "keep")
		.unwrap_or_else(|error| panic!("failed to write TypeScript sentinel: {error}"));
	fs::write(dart.join("pubspec.yaml"), "name: custom_client\n")
		.unwrap_or_else(|error| panic!("failed to customize pubspec.yaml: {error}"));
	fs::write(dart.join("keep.txt"), "keep")
		.unwrap_or_else(|error| panic!("failed to write Dart sentinel: {error}"));

	let update = command(&[]);
	assert!(
		update.status.success(),
		"update generation failed: {}",
		String::from_utf8_lossy(&update.stderr)
	);
	assert_eq!(
		fs::read_to_string(typescript.join("package.json"))
			.unwrap_or_else(|error| panic!("failed to read package.json: {error}")),
		"{\"custom\":true}\n"
	);
	assert_eq!(
		fs::read_to_string(dart.join("pubspec.yaml"))
			.unwrap_or_else(|error| panic!("failed to read pubspec.yaml: {error}")),
		"name: custom_client\n"
	);
	assert!(typescript.join("keep.txt").is_file());
	assert!(dart.join("keep.txt").is_file());

	let overwrite = command(&["--mode", "overwrite", "--no-scaffold"]);
	assert!(
		overwrite.status.success(),
		"overwrite generation failed: {}",
		String::from_utf8_lossy(&overwrite.stderr)
	);
	assert!(typescript.join("src/generated/index.ts").is_file());
	assert!(dart.join("lib/src/generated/custom_program").is_dir());
	// Scaffold files are tracked, so overwrite removes and (with
	// `--no-scaffold`) does not recreate them; the developer's untracked
	// files survive, and both trees now record what Pina owns.
	assert!(!typescript.join("package.json").exists());
	assert!(typescript.join("keep.txt").exists());
	assert!(!dart.join("pubspec.yaml").exists());
	assert!(dart.join("keep.txt").exists());
	assert!(typescript.join(".pina-generated.json").is_file());
	assert!(dart.join(".pina-generated.json").is_file());
	assert!(
		fs::read_to_string(typescript.join(".pina-generated.json"))
			.unwrap_or_else(|error| panic!("failed to read manifest: {error}"))
			.contains("src/generated/index.ts")
	);
}

/// Refuse unmanaged output across every Node renderer and generation mode.
#[test]
fn generate_refuses_untracked_renderer_directories_in_every_mode() {
	let temp = TempDir::new().unwrap();
	let cargo = fake_cargo(temp.path());
	let target = temp.path().join("custom-target");

	for (renderer, directory) in [
		("cli-ts", "cli-ts/custom_program"),
		("typescript", "typescript/custom_program/src/generated"),
		("dart", "dart/lib/src/generated/custom_program"),
		("cli-dart", "cli-dart/lib/src/custom_program"),
	] {
		let project = temp.path().join(renderer);
		write_project(&project);
		fs::write(
			project.join("pina.toml"),
			format!("[clients]\nlanguages = [\"{renderer}\"]\n"),
		)
		.unwrap();
		std::os::unix::fs::symlink(
			workspace_root().join("node_modules"),
			project.join("node_modules"),
		)
		.unwrap();
		let destination = project.join("clients").join(directory);
		fs::create_dir_all(destination.join("nested")).unwrap();

		for path in ["keep.txt", "nested/keep.txt", "index.ts"] {
			fs::write(destination.join(path), "user content\n").unwrap();
		}

		for mode in ["auto", "create", "update", "overwrite"] {
			let output = project_command(&project, &cargo, &target)
				.args(["generate", "--npx", "node", "--mode", mode])
				.output()
				.unwrap();
			let stderr = String::from_utf8_lossy(&output.stderr);
			assert!(
				!output.status.success(),
				"{renderer} {mode} must refuse unmanaged output: {stderr}"
			);
			assert!(
				stderr.contains("no tracked manifest")
					|| stderr.contains("cannot overwrite")
					|| (mode == "create"
						&& (stderr.contains("not empty") || stderr.contains("nonempty"))),
				"{renderer} {mode} must fail on ownership: {stderr}"
			);

			for path in ["keep.txt", "nested/keep.txt", "index.ts"] {
				assert_eq!(
					fs::read_to_string(destination.join(path)).unwrap(),
					"user content\n",
					"{renderer} {mode} changed {path}"
				);
			}

			assert!(!destination.join(".pina-generated.json").exists());
		}
	}
}

/// Managed regeneration preserves user files; removing its manifest revokes ownership.
#[test]
fn generate_cli_ts_requires_its_manifest_to_regenerate() {
	let temp = TempDir::new().unwrap();
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	fs::write(
		project.join("pina.toml"),
		"[clients]\nlanguages = [\"cli-ts\"]\n",
	)
	.unwrap();
	std::os::unix::fs::symlink(
		workspace_root().join("node_modules"),
		project.join("node_modules"),
	)
	.unwrap();
	let cargo = fake_cargo(temp.path());
	let generate = |mode| {
		project_command(&project, &cargo, &target)
			.args(["generate", "--npx", "node", "--mode", mode])
			.output()
			.unwrap()
	};
	let destination = project.join("clients/cli-ts/custom_program");
	// Start with an empty directory; the implied TypeScript client is absent.
	fs::create_dir_all(&destination).unwrap();

	for mode in ["auto", "update", "overwrite"] {
		let output = generate(mode);
		assert!(
			output.status.success(),
			"tracked {mode} must succeed: {}",
			String::from_utf8_lossy(&output.stderr)
		);

		if mode == "auto" {
			fs::write(destination.join("keep.txt"), "user content\n").unwrap();
		}

		assert_eq!(
			fs::read_to_string(destination.join("keep.txt")).unwrap(),
			"user content\n"
		);
	}

	fs::remove_file(destination.join(".pina-generated.json")).unwrap();
	let package = fs::read(destination.join("package.json")).unwrap();

	for mode in ["auto", "update"] {
		let output = generate(mode);
		assert!(!output.status.success());
		assert!(String::from_utf8_lossy(&output.stderr).contains("no tracked manifest"));
		assert_eq!(
			fs::read_to_string(destination.join("keep.txt")).unwrap(),
			"user content\n"
		);
		assert_eq!(fs::read(destination.join("package.json")).unwrap(), package);
		assert!(!destination.join(".pina-generated.json").exists());
	}
}

/// Ownership failures leave shared Dart CLI files and generated directories unchanged.
#[test]
fn generate_cli_dart_refuses_untracked_shared_files_before_publishing() {
	let temp = TempDir::new().unwrap();
	let cargo = fake_cargo(temp.path());
	let target = temp.path().join("custom-target");

	for (file_index, (path, empty_directory)) in [
		("bin/custom_program.dart", true),
		("lib/src/byte_args.dart", false),
		("lib/src/endpoint_guard.dart", false),
		("lib/src/compute_budget.dart", false),
		("test/byte_args_test.dart", false),
		("test/endpoint_guard_test.dart", false),
		("test/compute_budget_test.dart", false),
	]
	.into_iter()
	.enumerate()
	{
		for (manifest_index, manifest) in [None, Some("{"), Some(r#"{"paths":["keep.txt"]}"#)]
			.into_iter()
			.enumerate()
		{
			let project = temp
				.path()
				.join(format!("project-{file_index}-{manifest_index}"));
			write_project(&project);
			fs::write(
				project.join("pina.toml"),
				"[clients]\nlanguages = [\"cli-dart\"]\n",
			)
			.unwrap();
			std::os::unix::fs::symlink(
				workspace_root().join("node_modules"),
				project.join("node_modules"),
			)
			.unwrap();
			let root = project.join("clients/cli-dart");
			let collision = root.join(path);
			fs::create_dir_all(collision.parent().unwrap()).unwrap();
			fs::write(&collision, "user content\n").unwrap();
			fs::write(root.join("keep.txt"), "keep\n").unwrap();
			if let Some(contents) = manifest {
				fs::write(root.join(".pina-generated.json"), contents).unwrap();
			}
			let generated = root.join("lib/src/custom_program");
			if empty_directory {
				fs::create_dir_all(&generated).unwrap();
			}

			for mode in ["auto", "update", "overwrite"] {
				let output = project_command(&project, &cargo, &target)
					.args(["generate", "--npx", "node", "--mode", mode])
					.output()
					.unwrap();
				let stderr = String::from_utf8_lossy(&output.stderr);
				assert!(
					!output.status.success(),
					"{mode} must preserve {path}: {stderr}"
				);
				assert!(stderr.contains("untracked file"), "{stderr}");
				assert_eq!(fs::read_to_string(&collision).unwrap(), "user content\n");
				assert_eq!(fs::read_to_string(root.join("keep.txt")).unwrap(), "keep\n");
				assert_eq!(generated.exists(), empty_directory);
				if empty_directory {
					assert_eq!(fs::read_dir(&generated).unwrap().count(), 0);
				}
				if let Some(contents) = manifest {
					assert_eq!(
						fs::read_to_string(root.join(".pina-generated.json")).unwrap(),
						contents
					);
				} else {
					assert!(!root.join(".pina-generated.json").exists());
				}
			}
		}
	}
}

#[test]
fn generate_refuses_to_remove_through_symbolic_links_in_committed_manifests() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	fs::write(
		project.join("pina.toml"),
		"[clients]\nlanguages = [\"dart\"]\n",
	)
	.unwrap_or_else(|error| panic!("failed to configure clients: {error}"));
	std::os::unix::fs::symlink(
		workspace_root().join("node_modules"),
		project.join("node_modules"),
	)
	.unwrap_or_else(|error| panic!("failed to expose workspace Node dependencies: {error}"));
	let cargo = fake_cargo(temp.path());
	let command = |arguments: &[&str]| {
		let mut command = project_command(&project, &cargo, &target);
		command.args(["generate", "--npx", "node"]).args(arguments);
		command
			.output()
			.unwrap_or_else(|error| panic!("failed to run generation: {error}"))
	};

	let initial = command(&[]);
	assert!(
		initial.status.success(),
		"initial generation failed: {}",
		String::from_utf8_lossy(&initial.stderr)
	);
	let dart = project.join("clients/dart");
	assert!(dart.join("lib/src/generated/custom_program").is_dir());

	// The AUD2-H1 probe: a committed manifest entry whose path crosses a
	// symbolic link planted inside the client tree, pointing outside the
	// project at a victim file. `lstatSync` of the joined path follows the
	// intermediate link, so the render script's tracked cleanup must never
	// see such a tree: generation refuses it — on the Rust side before the
	// renderer starts, and again in the script itself — and the victim
	// survives either way.
	let victim = temp.path().join("victim-home/.ssh");
	fs::create_dir_all(&victim)
		.unwrap_or_else(|error| panic!("failed to create victim directory: {error}"));
	fs::write(victim.join("id_ed25519"), "secret key")
		.unwrap_or_else(|error| panic!("failed to write victim key: {error}"));
	std::os::unix::fs::symlink(&victim, dart.join("lib/src/generated/custom_program/link"))
		.unwrap_or_else(|error| panic!("failed to plant link: {error}"));
	fs::write(
		dart.join(".pina-generated.json"),
		r#"{"paths": ["lib/src/generated/custom_program/link/id_ed25519"]}"#,
	)
	.unwrap_or_else(|error| panic!("failed to plant manifest: {error}"));

	let update = command(&[]);
	assert!(
		!update.status.success(),
		"a tree containing a symbolic link must refuse to generate"
	);
	let stderr = String::from_utf8_lossy(&update.stderr);
	assert!(
		stderr.contains("symbolic link"),
		"the failure must name the symbolic link: {stderr}"
	);
	assert!(
		victim.join("id_ed25519").is_file(),
		"the victim file outside the project must survive regeneration"
	);
	assert!(
		fs::symlink_metadata(dart.join("lib/src/generated/custom_program/link")).is_ok(),
		"the link itself must survive too; refusing costs nothing"
	);
}

#[test]
fn generate_typescript_uses_custom_library_identity() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	let cargo = fake_cargo(temp.path());
	let npx = fake_npx(temp.path());

	let output = project_command(&project, &cargo, &target)
		.args([
			"generate",
			"--client",
			"typescript",
			"--npx",
			npx.to_string_lossy().as_ref(),
		])
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));

	assert!(
		output.status.success(),
		"generation failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	assert_eq!(
		generated_idl_name(&target.join("idl/custom_program.json")),
		"customProgram"
	);
	let package =
		fs::read_to_string(project.join("clients/typescript/custom_program/package.json"))
			.unwrap_or_else(|error| panic!("failed to read TypeScript package: {error}"));
	assert!(package.contains("custom-program-client"));
}

#[test]
fn generate_rust_kit_scaffolds_kit_client_without_touching_rust() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	fs::write(
		project.join("pina.toml"),
		"[clients]\nlanguages = [\"rust-kit\"]\n\n[clients.rust_kit]\noutput = \"rust-kit\"\n",
	)
	.unwrap_or_else(|error| panic!("failed to configure rust-kit: {error}"));
	let cargo = fake_cargo(temp.path());
	let npx = fake_npx(temp.path());

	let output = project_command(&project, &cargo, &target)
		.args([
			"generate",
			"--client",
			"rust-kit",
			"--npx",
			npx.to_string_lossy().as_ref(),
		])
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));

	assert!(
		output.status.success(),
		"rust-kit generation failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	let kit = project.join("clients/rust-kit/custom_program");
	assert!(
		kit.join("src/generated/mod.rs").is_file(),
		"rust-kit generated sources were missing"
	);
	let manifest = fs::read_to_string(kit.join("Cargo.toml"))
		.unwrap_or_else(|error| panic!("failed to read rust-kit Cargo.toml: {error}"));
	assert!(
		manifest.contains("custom-program-kit-client"),
		"unexpected crate name: {manifest}"
	);
	assert!(
		manifest.contains("solana_kit_core = { version = \"0.2.1\""),
		"scaffold must pin solana_kit_core 0.2.1: {manifest}"
	);
	assert!(
		kit.join("src/lib.rs").is_file(),
		"rust-kit lib.rs scaffold was missing"
	);
	assert!(
		!project.join("clients/rust").exists(),
		"rust-kit generation must not imply the Agave rust client"
	);
	let lib = fs::read_to_string(kit.join("src/lib.rs"))
		.unwrap_or_else(|error| panic!("failed to read rust-kit lib.rs: {error}"));
	assert!(
		lib.contains("pub mod generated") && lib.contains("#![no_std]"),
		"unexpected lib.rs scaffold: {lib}"
	);
}

#[test]
fn generate_refuses_overwrite_and_outside_outputs_configured_in_pina_toml() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	fs::write(
		project.join("pina.toml"),
		"[clients]\noutput = \"clients\"\nlanguages = [\"typescript\"]\nmode = \"overwrite\"\n",
	)
	.unwrap_or_else(|error| panic!("failed to configure clients: {error}"));
	let cargo = fake_cargo(temp.path());
	let npx = fake_npx(temp.path());

	let refused = project_command(&project, &cargo, &target)
		.arg("generate")
		.arg("--npx")
		.arg(&npx)
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));

	assert!(
		!refused.status.success(),
		"a configured `overwrite` must be refused without the flag"
	);
	let stderr = String::from_utf8_lossy(&refused.stderr);
	assert!(
		stderr.contains("--mode overwrite"),
		"the refusal must name the operator flag: {stderr}"
	);

	// The operator flag carries the destructive decision.
	let allowed = project_command(&project, &cargo, &target)
		.args(["generate", "--npx"])
		.arg(&npx)
		.arg("--mode")
		.arg("overwrite")
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));
	assert!(
		allowed.status.success(),
		"the flag selects overwrite: {}",
		String::from_utf8_lossy(&allowed.stderr)
	);

	fs::write(
		project.join("pina.toml"),
		"[clients]\noutput = \"../outside\"\nlanguages = [\"typescript\"]\n",
	)
	.unwrap_or_else(|error| panic!("failed to configure clients: {error}"));
	let escaped = project_command(&project, &cargo, &target)
		.arg("generate")
		.arg("--npx")
		.arg(&npx)
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));

	assert!(
		!escaped.status.success(),
		"a configured escape outside the project must be refused"
	);
	let stderr = String::from_utf8_lossy(&escaped.stderr);
	assert!(
		stderr.contains("must stay inside") && stderr.contains("--output"),
		"the refusal must name the boundary and the operator flag: {stderr}"
	);

	// A per-client output is joined onto the clients directory, so one that
	// climbs back out with `..` must be refused like any other escape.
	fs::write(
		project.join("pina.toml"),
		"[clients]\noutput = \"clients\"\nlanguages = [\"typescript\"]\n\n[clients.typescript]\noutput = \
		 \"../../outside\"\n",
	)
	.unwrap_or_else(|error| panic!("failed to configure clients: {error}"));
	let climbed = project_command(&project, &cargo, &target)
		.arg("generate")
		.arg("--npx")
		.arg(&npx)
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));

	assert!(
		!climbed.status.success(),
		"a per-client output that climbs outside the project must be refused"
	);
	let stderr = String::from_utf8_lossy(&climbed.stderr);
	assert!(
		stderr.contains("must stay inside"),
		"the refusal must name the boundary: {stderr}"
	);
	assert!(
		!temp.path().join("outside").exists(),
		"nothing may be written outside the project"
	);

	// The operator flag may target anywhere outside the project.
	let outside = temp.path().join("outside");
	let flagged = project_command(&project, &cargo, &target)
		.args(["generate", "--npx"])
		.arg(&npx)
		.arg("--output")
		.arg(&outside)
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));
	assert!(
		flagged.status.success(),
		"the --output flag publishes outside the project: {}",
		String::from_utf8_lossy(&flagged.stderr)
	);
}

#[test]
fn generate_allows_workspace_anchored_outputs_inside_the_repository() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let repository = temp.path().join("repository");
	let project = repository.join("programs").join("counter");
	write_project(&project);
	fs::write(
		project.join("pina.toml"),
		"[clients]\noutput = \"{{root}}/generated\"\nlanguages = [\"typescript\"]\n",
	)
	.unwrap_or_else(|error| panic!("failed to configure clients: {error}"));
	let mut init = Command::new("git");
	sanitize_git_environment(&mut init);
	init.current_dir(&repository)
		.args(["init", "--quiet"])
		.output()
		.unwrap_or_else(|error| panic!("failed to init fixture repository: {error}"));

	let cargo = fake_cargo(temp.path());
	let npx = fake_npx(temp.path());
	let generated = project_command(&project, &cargo, &target_dir(temp.path()))
		.args(["generate", "--npx"])
		.arg(&npx)
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));

	assert!(
		generated.status.success(),
		"an anchored output inside the worktree generates: {}",
		String::from_utf8_lossy(&generated.stderr)
	);
	assert!(
		repository
			.join("generated/typescript/custom_program/package.json")
			.is_file(),
		"the anchored output lands inside the repository"
	);
}

fn target_dir(root: &Path) -> PathBuf {
	root.join("custom-target")
}

#[test]
fn generate_uses_configured_clients_and_supports_dart() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	fs::write(
		project.join("pina.toml"),
		"[clients]\noutput = \"clients\"\nlanguages = [\"typescript\", \"dart\"]\n",
	)
	.unwrap_or_else(|error| panic!("failed to configure clients: {error}"));
	let cargo = fake_cargo(temp.path());
	let npx = fake_npx(temp.path());

	let output = project_command(&project, &cargo, &target)
		.arg("generate")
		.arg("--npx")
		.arg(&npx)
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));

	assert!(
		output.status.success(),
		"generation failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	assert!(
		project
			.join("clients/typescript/custom_program/package.json")
			.is_file()
	);
	assert!(
		project
			.join("clients/dart/lib/custom_program.dart")
			.is_file()
	);
}

#[test]
fn generate_reports_project_discovery_errors() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let output = Command::new(env!("CARGO_BIN_EXE_pina"))
		.current_dir(temp.path())
		.args(["generate", "--client", "dart"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));

	assert!(!output.status.success());
	assert!(String::from_utf8_lossy(&output.stderr).contains("Cargo metadata discovery failed"));
}

#[test]
fn generate_falls_back_from_missing_npx_to_pnpm() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	let tools = temp.path().join("tools");
	write_project(&project);
	let cargo = fake_cargo(temp.path());
	let renderer = fake_npx(&tools);
	fs::rename(&renderer, tools.join("pnpm"))
		.unwrap_or_else(|error| panic!("failed to install fake pnpm: {error}"));

	let output = project_command(&project, &cargo, &target)
		.env("PATH", format!("{}:/bin:/usr/bin", tools.display()))
		.args(["generate", "--client", "typescript"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));

	assert!(
		output.status.success(),
		"generation failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	assert!(
		project
			.join("clients/typescript/custom_program/package.json")
			.is_file()
	);

	let failed = project_command(&project, &cargo, &target)
		.env("PATH", format!("{}:/bin:/usr/bin", tools.display()))
		.env("FAKE_NPX_FAIL", "1")
		.args(["generate", "--client", "typescript"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run failing generation: {error}"));
	assert!(!failed.status.success());
	assert!(String::from_utf8_lossy(&failed.stderr).contains("npx (or fallback pnpm dlx)"));
}

/// The Dart CLI package is shared by every program in a workspace, so
/// generating one project must not disturb the entrypoints emitted for the
/// others. `publishDartCli` originally replaced the whole `bin/` directory per
/// program, which deleted every sibling entrypoint.
#[test]
fn generate_cli_dart_preserves_sibling_program_entrypoints() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let workspace = workspace_root();
	let first = temp.path().join("first_program");
	let second = temp.path().join("second_program");
	write_project(&first);
	write_project(&second);
	// Both programs share one Dart CLI package, so they need distinct library
	// names for their barrels and entrypoints to coexist.
	let second_manifest = fs::read_to_string(second.join("Cargo.toml"))
		.unwrap_or_else(|error| panic!("failed to read second manifest: {error}"))
		.replace("name = \"custom_program\"", "name = \"second_program\"");
	fs::write(second.join("Cargo.toml"), second_manifest)
		.unwrap_or_else(|error| panic!("failed to rewrite second manifest: {error}"));
	let second_source = fs::read_to_string(second.join("src/lib.rs"))
		.unwrap_or_else(|error| panic!("failed to read second source: {error}"))
		.replace("CustomInstruction", "SecondInstruction");
	fs::write(second.join("src/lib.rs"), second_source)
		.unwrap_or_else(|error| panic!("failed to rewrite second source: {error}"));

	// A shared clients root puts both programs inside one Dart CLI package.
	for program in [&first, &second] {
		fs::write(
			program.join("pina.toml"),
			"[clients]\noutput = \"clients\"\nlanguages = [\"rust\", \
			 \"cli-rust\"]\n\n[clients.cli_rust]\noutput = \"cli/rust\"\n",
		)
		.unwrap_or_else(|error| panic!("failed to configure clients: {error}"));
		// The renderer resolves its CLI package from the workspace install.
		std::os::unix::fs::symlink(workspace.join("node_modules"), program.join("node_modules"))
			.unwrap_or_else(|error| {
				panic!("failed to expose workspace Node dependencies: {error}")
			});
	}
	let shared = temp.path().join("shared");
	fs::create_dir_all(&shared)
		.unwrap_or_else(|error| panic!("failed to create shared root: {error}"));
	let target = temp.path().join("custom-target");
	let cargo = fake_cargo(temp.path());

	// `cli-dart` renders through this workspace package, which ships only its
	// built `dist`. Fail with the remedy instead of a Node module-resolution
	// stack when the bundle has not been built.
	let renderer = workspace.join("packages/codama-renderer-cli/dist/index.js");
	assert!(
		renderer.is_file(),
		"missing renderer bundle at {}. Build it with `pnpm run build:codama-renderer-cli`.",
		renderer.display()
	);

	let generate = |program: &Path| {
		project_command(program, &cargo, &target)
			.args([
				"generate",
				"--client",
				"cli-dart",
				"--output",
				shared.to_string_lossy().as_ref(),
				"--npx",
				"node",
			])
			.output()
			.unwrap_or_else(|error| panic!("failed to run generation: {error}"))
	};

	let first_output = generate(&first);
	assert!(
		first_output.status.success(),
		"first generation failed: {}",
		String::from_utf8_lossy(&first_output.stderr)
	);
	let entrypoints = shared.join("cli-dart/bin");
	assert!(
		entrypoints.join("custom_program.dart").is_file(),
		"first program entrypoint was not generated"
	);

	let second_output = generate(&second);
	assert!(
		second_output.status.success(),
		"second generation failed: {}",
		String::from_utf8_lossy(&second_output.stderr)
	);
	assert!(
		entrypoints.join("second_program.dart").is_file(),
		"second program entrypoint was not generated"
	);
	assert!(
		entrypoints.join("custom_program.dart").is_file(),
		"generating a second program deleted the first program's entrypoint"
	);
}

// ---------------------------------------------------------------------------
// `pina generate` coverage: each client ecosystem, output overrides, modes,
// and the failure paths a user can actually reach.
// ---------------------------------------------------------------------------

/// Generate with a fully local renderer so no Node.js download is attempted.
fn generate_local_dart(project: &Path, cargo: &Path, target: &Path, args: &[&str]) -> Output {
	project_command(project, cargo, target)
		.args(["generate", "--client", "dart"])
		.args(args)
		.output()
		.unwrap_or_else(|error| panic!("failed to run generate: {error}"))
}

#[test]
fn generate_output_override_redirects_every_selected_client() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	let overridden = temp.path().join("relocated");
	write_project(&project);
	let cargo = fake_cargo(temp.path());
	let npx = fake_npx(temp.path());

	let output = project_command(&project, &cargo, &target)
		.args([
			"generate",
			"--client",
			"typescript",
			"--output",
			overridden.to_string_lossy().as_ref(),
			"--npx",
			npx.to_string_lossy().as_ref(),
		])
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));

	assert!(
		output.status.success(),
		"generation failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	assert!(
		overridden.join("typescript/custom_program").is_dir(),
		"--output did not relocate the TypeScript client"
	);
	assert!(
		!project.join("clients/typescript").exists(),
		"--output left the configured client directory populated"
	);
}

#[test]
fn generate_project_flag_discovers_from_an_unrelated_directory() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	let elsewhere = temp.path().join("elsewhere");
	write_project(&project);
	fs::create_dir_all(&elsewhere)
		.unwrap_or_else(|error| panic!("failed to create unrelated directory: {error}"));
	let cargo = fake_cargo(temp.path());

	// Run from a directory that is not inside the project and point at it with
	// `--project`, which is the documented way to generate another checkout.
	let output = Command::new(env!("CARGO_BIN_EXE_pina"))
		.current_dir(&elsewhere)
		.env("CARGO", &cargo)
		.env("REAL_CARGO", env!("CARGO"))
		.env("CARGO_TARGET_DIR", &target)
		.args(["generate", "--client", "rust", "--project"])
		.arg(&project)
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));

	assert!(
		output.status.success(),
		"generation failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	assert!(project.join("clients/rust/custom_program").is_dir());
	assert!(target.join("idl/custom_program.json").is_file());
}

#[test]
fn generate_rejects_an_update_mode_destination_that_does_not_exist() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	let cargo = fake_cargo(temp.path());

	let output = project_command(&project, &cargo, &target)
		.args(["generate", "--client", "rust", "--mode", "update"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));

	assert!(!output.status.success());
	assert!(
		String::from_utf8_lossy(&output.stderr)
			.contains("the destination is empty or does not exist"),
		"unexpected error: {}",
		String::from_utf8_lossy(&output.stderr)
	);
}

#[test]
fn generate_rejects_an_unknown_client_language() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	let cargo = fake_cargo(temp.path());

	let output = project_command(&project, &cargo, &target)
		.args(["generate", "--client", "cobol"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));

	assert!(!output.status.success());
	let stderr = String::from_utf8_lossy(&output.stderr);
	assert!(
		stderr.contains("invalid value") && stderr.contains("cobol"),
		"unexpected error: {stderr}"
	);
}

#[test]
fn generate_rejects_a_manifest_with_an_unknown_client_language() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	fs::write(
		project.join("pina.toml"),
		"[clients]\nlanguages = [\"rust\", \"cobol\"]\n",
	)
	.unwrap_or_else(|error| panic!("failed to configure clients: {error}"));
	let cargo = fake_cargo(temp.path());

	let output = project_command(&project, &cargo, &target)
		.args(["generate"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));

	assert!(
		!output.status.success(),
		"an unknown language in pina.toml must fail generation"
	);
	assert!(
		String::from_utf8_lossy(&output.stderr).contains("cobol"),
		"the error should name the unsupported language: {}",
		String::from_utf8_lossy(&output.stderr)
	);
}

#[test]
fn generate_reports_an_unknown_manifest_field() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	fs::write(
		project.join("pina.toml"),
		"[clients]\nlanguages = [\"rust\"]\nnot_a_field = true\n",
	)
	.unwrap_or_else(|error| panic!("failed to configure clients: {error}"));
	let cargo = fake_cargo(temp.path());

	let output = project_command(&project, &cargo, &target)
		.args(["generate"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));

	assert!(
		!output.status.success(),
		"an unknown pina.toml field must fail closed"
	);
	assert!(
		String::from_utf8_lossy(&output.stderr).contains("not_a_field"),
		"the error should name the unknown field: {}",
		String::from_utf8_lossy(&output.stderr)
	);
}

#[test]
fn generate_cli_rust_implies_the_rust_client_it_depends_on() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	let cargo = fake_cargo(temp.path());

	// `cli-rust` consumes the Rust client crate, so selecting only the CLI must
	// still emit the client it links against.
	let output = project_command(&project, &cargo, &target)
		.args(["generate", "--client", "cli-rust"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));

	assert!(
		output.status.success(),
		"generation failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	assert!(
		project.join("clients/rust/custom_program").is_dir(),
		"cli-rust did not imply the rust client"
	);
	assert!(
		project.join("clients/cli-rust/custom_program").is_dir(),
		"the cli-rust client was not generated"
	);
	let stdout = String::from_utf8_lossy(&output.stdout);
	assert!(
		stdout.contains("cli-rust") && stdout.contains("rust"),
		"the summary should report both clients: {stdout}"
	);
}

#[test]
fn generate_cli_rust_produces_a_buildable_crate_shaped_like_the_documented_contract() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	let cargo = fake_cargo(temp.path());

	let output = project_command(&project, &cargo, &target)
		.args(["generate", "--client", "cli-rust"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));
	assert!(
		output.status.success(),
		"generation failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);

	let cli = project.join("clients/cli-rust/custom_program");
	assert!(
		cli.join(".pina-generated").is_file(),
		"missing ownership marker"
	);
	let manifest = fs::read_to_string(cli.join("Cargo.toml"))
		.unwrap_or_else(|error| panic!("failed to read CLI manifest: {error}"));
	assert!(
		manifest.contains("custom-program-client"),
		"the CLI must depend on the generated Rust client: {manifest}"
	);
	let main = fs::read_to_string(cli.join("src/main.rs"))
		.unwrap_or_else(|error| panic!("failed to read CLI main: {error}"));
	assert!(
		main.contains("initialize"),
		"the CLI should expose one subcommand per instruction: {main}"
	);
}

#[test]
fn generate_cli_rust_refuses_to_update_a_directory_it_does_not_own() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	let cargo = fake_cargo(temp.path());

	let first = project_command(&project, &cargo, &target)
		.args(["generate", "--client", "cli-rust"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));
	assert!(first.status.success());

	// Simulate a hand-written crate occupying the destination: without the
	// marker, regeneration must refuse rather than clobber it.
	let cli = project.join("clients/cli-rust/custom_program");
	fs::remove_file(cli.join(".pina-generated"))
		.unwrap_or_else(|error| panic!("failed to remove marker: {error}"));
	fs::write(cli.join("handwritten.rs"), "// mine\n")
		.unwrap_or_else(|error| panic!("failed to write sentinel: {error}"));

	let second = project_command(&project, &cargo, &target)
		.args(["generate", "--client", "cli-rust"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run regeneration: {error}"));
	assert!(
		!second.status.success(),
		"regeneration must refuse a destination without the ownership marker"
	);
	assert!(
		cli.join("handwritten.rs").is_file(),
		"the hand-written file was destroyed"
	);
}

#[test]
fn generate_overwrite_replaces_a_foreign_entrypoint_and_no_scaffold_omits_manifests() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	fs::write(
		project.join("pina.toml"),
		"[clients]\nlanguages = [\"rust\"]\n",
	)
	.unwrap_or_else(|error| panic!("failed to configure clients: {error}"));
	let cargo = fake_cargo(temp.path());

	let seeded = project.join("clients/rust/custom_program/src/generated");
	fs::create_dir_all(&seeded)
		.unwrap_or_else(|error| panic!("failed to seed generated source: {error}"));
	fs::write(seeded.join("stale.rs"), "// stale\n")
		.unwrap_or_else(|error| panic!("failed to write stale file: {error}"));
	fs::write(
		project.join("clients/rust/custom_program/src/lib.rs"),
		"// foreign\n",
	)
	.unwrap_or_else(|error| panic!("failed to write foreign entrypoint: {error}"));

	// A destination Pina never generated is refused rather than removed.
	let refused = project_command(&project, &cargo, &target)
		.args(["generate", "--mode", "overwrite", "--no-scaffold"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));
	assert!(
		!refused.status.success(),
		"overwrite must refuse an untracked destination"
	);
	assert!(
		String::from_utf8_lossy(&refused.stderr).contains("predates tracked manifests"),
		"the refusal must name the remedy: {}",
		String::from_utf8_lossy(&refused.stderr)
	);
	assert!(seeded.join("stale.rs").is_file());
	assert!(
		project
			.join("clients/rust/custom_program/src/lib.rs")
			.is_file()
	);

	// After a tracked generation, overwrite replaces the paths Pina owns
	// and leaves a developer's additions alone.
	fs::remove_dir_all(project.join("clients/rust/custom_program"))
		.unwrap_or_else(|error| panic!("failed to clear destination: {error}"));
	let output = project_command(&project, &cargo, &target)
		.args(["generate", "--no-scaffold"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));
	assert!(
		output.status.success(),
		"generation failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);
	fs::write(
		project.join("clients/rust/custom_program/notes.rs"),
		"// keep\n",
	)
	.unwrap_or_else(|error| panic!("failed to write consumer file: {error}"));

	let overwrite = project_command(&project, &cargo, &target)
		.args(["generate", "--mode", "overwrite", "--no-scaffold"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));
	assert!(
		overwrite.status.success(),
		"overwrite generation failed: {}",
		String::from_utf8_lossy(&overwrite.stderr)
	);

	assert!(
		!project
			.join("clients/rust/custom_program/Cargo.toml")
			.exists(),
		"--no-scaffold must not write a crate manifest"
	);
	assert!(
		project
			.join("clients/rust/custom_program/notes.rs")
			.is_file(),
		"untracked files survive the tracked overwrite"
	);
	assert!(
		seeded.join("mod.rs").is_file(),
		"tracked generated sources are regenerated"
	);
}

#[test]
fn generate_dart_renders_a_shared_package_with_one_library_per_program() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	let cargo = fake_cargo(temp.path());
	let npx = fake_npx(temp.path());

	let output = generate_local_dart(
		&project,
		&cargo,
		&target,
		&["--npx", npx.to_string_lossy().as_ref()],
	);
	assert!(
		output.status.success(),
		"generation failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);

	let dart = project.join("clients/dart");
	assert!(
		dart.join("lib/src/generated/custom_program").is_dir(),
		"the Dart package should contain one generated directory per program"
	);
	assert!(
		dart.join("lib/src/generated/custom_program/custom_program.dart")
			.is_file(),
		"the rendered program library should be present"
	);
}

#[test]
fn generate_reports_a_renderer_failure_without_leaving_a_partial_client() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	fs::write(
		project.join("pina.toml"),
		"[clients]\nlanguages = [\"typescript\"]\n",
	)
	.unwrap_or_else(|error| panic!("failed to configure clients: {error}"));
	let cargo = fake_cargo(temp.path());
	let npx = fake_npx(temp.path());

	let output = project_command(&project, &cargo, &target)
		.env("FAKE_NPX_FAIL", "1")
		.args(["generate", "--npx", npx.to_string_lossy().as_ref()])
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));

	assert!(!output.status.success());
	assert!(
		!project
			.join("clients/typescript/custom_program/src/generated")
			.exists(),
		"a failed renderer must not leave partially generated output"
	);
}

#[test]
fn generate_refreshes_the_idl_when_the_program_source_changes() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	let cargo = fake_cargo(temp.path());

	let first = project_command(&project, &cargo, &target)
		.args(["generate", "--client", "rust"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));
	assert!(first.status.success());
	let idl = target.join("idl/custom_program.json");
	let before =
		fs::read_to_string(&idl).unwrap_or_else(|error| panic!("failed to read IDL: {error}"));
	assert!(before.contains("initialize"));

	// Add an instruction and confirm the refreshed IDL reflects it, so the
	// documented "refreshes its IDL" behavior is actually exercised.
	let source = fs::read_to_string(project.join("src/lib.rs"))
		.unwrap_or_else(|error| panic!("failed to read program source: {error}"));
	// Adding a routed instruction must surface in the refreshed IDL. A bare
	// enum variant is not enough: the extractor needs the payload struct and a
	// matching dispatch arm.
	let extended = source
		.replace("\tInitialize = 0,\n", "\tInitialize = 0,\n\tReset = 1,\n")
		.replace(
			"#[derive(Accounts)]\npub struct InitializeAccounts<'a> {\n\tpub payer: &'a \
			 AccountView,\n}\n",
			"#[instruction(discriminator = CustomInstruction::Reset)]\npub struct \
			 ResetInstruction {\n\tpub value: u8,\n}\n\n#[derive(Accounts)]\npub struct \
			 InitializeAccounts<'a> {\n\tpub payer: &'a \
			 AccountView,\n}\n\n#[derive(Accounts)]\npub struct ResetAccounts<'a> {\n\tpub payer: \
			 &'a AccountView,\n}\n",
		)
		.replace(
			"impl<'a> ProcessAccountInfos<'a> for InitializeAccounts<'a> {\n\tfn process(self, \
			 data: &[u8]) -> ProgramResult {\n\t\tlet _args = \
			 InitializeInstruction::try_from_bytes(data)?;\n\t\tself.payer.assert_signer()?;\n\t\tOk(\
			 ())\n\t}\n}\n",
			"impl<'a> ProcessAccountInfos<'a> for InitializeAccounts<'a> {\n\tfn process(self, \
			 data: &[u8]) -> ProgramResult {\n\t\tlet _args = \
			 InitializeInstruction::try_from_bytes(data)?;\n\t\tself.payer.assert_signer()?;\n\t\tOk(\
			 ())\n\t}\n}\n\nimpl<'a> ProcessAccountInfos<'a> for ResetAccounts<'a> {\n\tfn \
			 process(self, data: &[u8]) -> ProgramResult {\n\t\tlet _args = \
			 ResetInstruction::try_from_bytes(data)?;\n\t\tself.payer.assert_signer()?;\n\t\tOk(\
			 ())\n\t}\n}\n",
		)
		.replace(
			"\t\tCustomInstruction::Initialize => \
			 {\n\t\t\tInitializeAccounts::try_from((program_id, accounts))?.process(data)\n\t\t}\n",
			"\t\tCustomInstruction::Initialize => \
			 {\n\t\t\tInitializeAccounts::try_from((program_id, \
			 accounts))?.process(data)\n\t\t}\n\t\tCustomInstruction::Reset => \
			 {\n\t\t\tResetAccounts::try_from((program_id, accounts))?.process(data)\n\t\t}\n",
		);
	assert_ne!(
		source, extended,
		"the fixture should contain the marker enum"
	);
	assert!(
		extended.contains("ProcessAccountInfos<'a> for ResetAccounts<'a>"),
		"every source rewrite should match the fixture, including the processor"
	);
	fs::write(project.join("src/lib.rs"), extended)
		.unwrap_or_else(|error| panic!("failed to extend program source: {error}"));

	let second = project_command(&project, &cargo, &target)
		.args(["generate", "--client", "rust"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run regeneration: {error}"));
	assert!(
		second.status.success(),
		"regeneration failed: {}",
		String::from_utf8_lossy(&second.stderr)
	);
	let after = fs::read_to_string(&idl)
		.unwrap_or_else(|error| panic!("failed to read refreshed IDL: {error}"));
	assert!(
		after.contains("reset"),
		"the IDL was not refreshed from the edited source"
	);
}

#[test]
fn generate_uses_the_configured_per_language_output_directories() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);
	fs::write(
		project.join("pina.toml"),
		"[clients]\noutput = \"generated\"\nlanguages = [\"rust\", \
		 \"cpi\"]\n\n[clients.cpi]\noutput = \"onchain/cpi\"\n",
	)
	.unwrap_or_else(|error| panic!("failed to configure clients: {error}"));
	let cargo = fake_cargo(temp.path());

	let output = project_command(&project, &cargo, &target)
		.args(["generate"])
		.output()
		.unwrap_or_else(|error| panic!("failed to run generation: {error}"));
	assert!(
		output.status.success(),
		"generation failed: {}",
		String::from_utf8_lossy(&output.stderr)
	);

	assert!(
		project.join("generated/rust/custom_program").is_dir(),
		"the shared clients output was not honored"
	);
	assert!(
		project
			.join("generated/onchain/cpi/custom_program")
			.is_dir(),
		"the per-language output override was not honored"
	);
}

#[test]
fn build_intercepts_silent_llvm_stack_overflow_and_supports_compact_profile() {
	let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
	let project = temp.path().join("project");
	let target = temp.path().join("custom-target");
	write_project(&project);

	let env_log = temp.path().join("cargo-env.log");
	let base_cargo = fake_cargo(temp.path());
	let wrapper_cargo = temp.path().join("overflow-cargo.sh");
	fs::write(
		&wrapper_cargo,
		format!(
			r#"#!/usr/bin/env bash
set -euo pipefail
if [[ "${{1:-}}" == "build-sbf" ]]; then
  printf 'OPT_LEVEL=%s\nPANIC=%s\nRUSTFLAGS=%s\n' \
    "${{CARGO_PROFILE_RELEASE_OPT_LEVEL:-}}" \
    "${{CARGO_PROFILE_RELEASE_PANIC:-}}" \
    "${{RUSTFLAGS:-}}" > "{env_log}"
  if [[ "${{FAKE_EMIT_OVERFLOW:-0}}" == "1" ]]; then
    printf 'Error: Function entrypoint overflows the maximum allowed frame space by accessing an offset 1088 bytes greater than the maximum of 4096. Estimated function frame size: 5184 bytes.\n' >&2
  fi
fi
exec "{base_cargo}" "$@"
"#,
			env_log = env_log.display(),
			base_cargo = base_cargo.display(),
		),
	)
	.unwrap_or_else(|error| panic!("write wrapper cargo: {error}"));
	let mut perms = fs::metadata(&wrapper_cargo)
		.unwrap_or_else(|error| panic!("stat wrapper cargo: {error}"))
		.permissions();
	std::os::unix::fs::PermissionsExt::set_mode(&mut perms, 0o755);
	fs::set_permissions(&wrapper_cargo, perms)
		.unwrap_or_else(|error| panic!("chmod wrapper cargo: {error}"));

	// 1. Silent exit-0 LLVM stack overflow must fail `pina build`.
	let failed = project_command(&project, &wrapper_cargo, &target)
		.env("FAKE_EMIT_OVERFLOW", "1")
		.args(["build"])
		.output()
		.unwrap_or_else(|error| panic!("run pina build: {error}"));
	assert!(!failed.status.success(), "silent overflow must fail build");
	let stderr = String::from_utf8_lossy(&failed.stderr);
	assert!(stderr.contains("entrypoint (5184 bytes)"), "{stderr}");
	assert!(stderr.contains("dispatch = \"table\""), "{stderr}");
	assert!(stderr.contains("--allow-stack-overflow"), "{stderr}");

	// 2. `--allow-stack-overflow` permits the build with a warning.
	let allowed = project_command(&project, &wrapper_cargo, &target)
		.env("FAKE_EMIT_OVERFLOW", "1")
		.args(["build", "--allow-stack-overflow"])
		.output()
		.unwrap_or_else(|error| panic!("run pina build --allow-stack-overflow: {error}"));
	assert!(
		allowed.status.success(),
		"build with --allow-stack-overflow failed: {}",
		String::from_utf8_lossy(&allowed.stderr)
	);

	// 3. `--profile compact` sets opt-level=3, panic=abort, and COMPACT_RUSTFLAGS.
	let compact = project_command(&project, &wrapper_cargo, &target)
		.args(["build", "--profile", "compact"])
		.output()
		.unwrap_or_else(|error| panic!("run pina build --profile compact: {error}"));
	assert!(
		compact.status.success(),
		"compact build failed: {}",
		String::from_utf8_lossy(&compact.stderr)
	);
	let recorded =
		fs::read_to_string(&env_log).unwrap_or_else(|error| panic!("read cargo env log: {error}"));
	assert!(recorded.contains("OPT_LEVEL=3"), "{recorded}");
	assert!(recorded.contains("PANIC=abort"), "{recorded}");
	assert!(
		recorded.contains(pina_cli::build::COMPACT_RUSTFLAGS),
		"{recorded}"
	);

	// 4. Manifest `opt-level = "s"` emits the SBF size-regression warning.
	let manifest_path = project.join("Cargo.toml");
	let mut manifest = fs::read_to_string(&manifest_path)
		.unwrap_or_else(|error| panic!("read project Cargo.toml: {error}"));
	manifest.push_str("\n[profile.release]\nopt-level = \"s\"\n");
	fs::write(&manifest_path, manifest)
		.unwrap_or_else(|error| panic!("write project Cargo.toml: {error}"));
	let opt_s = project_command(&project, &wrapper_cargo, &target)
		.args(["build"])
		.output()
		.unwrap_or_else(|error| panic!("run pina build with opt-level=s: {error}"));
	assert!(
		opt_s.status.success(),
		"build with opt-level=s failed: {}",
		String::from_utf8_lossy(&opt_s.stderr)
	);
	let opt_s_stderr = String::from_utf8_lossy(&opt_s.stderr);
	assert!(
		opt_s_stderr.contains("opt-level = 3"),
		"expected opt-level size warning on stderr, got: {opt_s_stderr}"
	);
}
