//! Project-aware execution of Pina's official security lints.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;

use crate::lint_driver::DriverError;
use crate::lint_driver::DriverOptions;
use crate::lint_driver::DriverOrigin;
use crate::lint_driver::driver_build_identity;
use crate::lint_driver::driver_library_environment;
use crate::lint_driver::format_lint_levels;
use crate::lint_driver::prepare_driver;
use crate::project::Project;
use crate::project::ProjectError;

/// Options for running Pina's official security lints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LintOptions {
	/// Directory inside the project to discover.
	pub project: PathBuf,

	/// Apply machine-applicable suggestions emitted by the lint set.
	pub fix: bool,

	/// Build the driver from source with the active toolchain instead of
	/// accepting a cached, bundled, or downloaded driver.
	pub build_driver: bool,
}

/// The project linted by [`lint_project`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LintOutput {
	/// Cargo package checked by the lint driver.
	pub package_name: String,

	/// Whether automatic fixes were requested.
	pub fix: bool,

	/// How the lint driver was obtained.
	pub driver_origin: DriverOrigin,
}

/// Errors produced while preparing or running Pina's security lints.
#[derive(Debug, thiserror::Error)]
pub enum LintError {
	#[error(transparent)]
	Project(#[from] ProjectError),

	#[error(transparent)]
	Driver(#[from] DriverError),

	#[error("Could not run Pina's security lints: {source}")]
	RunCargo { source: std::io::Error },

	#[error("Pina's security lints failed with status {status}")]
	LintFailed { status: String },
}

/// Discover a Pina project and run this CLI release's official lint set.
///
/// The lints are compiled into the `pina_lints` crate and statically linked
/// into the `pina_lint_driver` binary. The CLI resolves a driver built for the
/// project's *active* toolchain (see [`crate::lint_driver`]), then runs `cargo
/// check` — or `cargo fix` with `--fix` — with the driver as
/// `RUSTC_WORKSPACE_WRAPPER`. Level overrides from the project's `pina.toml`
/// `[lints]` table are forwarded through `PINA_LINT_LEVELS`. Cargo command-line
/// configuration pins these levels and disables driver test/catalog modes,
/// taking precedence over inherited and project-forced environment values.
///
/// # Errors
///
/// Returns an error when project discovery fails, no lint driver can be
/// obtained for the active toolchain, or cargo reports a lint or compilation
/// failure.
pub fn lint_project(options: &LintOptions) -> Result<LintOutput, LintError> {
	let project = Project::discover(&options.project)?;
	let driver = prepare_driver(
		&project.root,
		DriverOptions {
			build_driver: options.build_driver,
			// A lint run may fetch the driver published for this CLI release;
			// only `pina doctor` reports state without changing it.
			allow_download: true,
		},
	)?;
	let driver_build =
		driver_build_identity(&driver.path).map_err(|source| LintError::RunCargo { source })?;
	let manifest = project.program_dir.join("Cargo.toml");

	let levels = project
		.lint_levels
		.iter()
		.map(|(name, level)| (name.as_str(), level.as_str()))
		.collect::<Vec<_>>();

	// Some environments (devenv's rust integration) export `CARGO` as an
	// empty string; treat that like an unset variable rather than spawning a
	// nameless executable.
	let cargo = std::env::var_os("CARGO")
		.filter(|cargo| !cargo.is_empty())
		.unwrap_or_else(|| OsString::from("cargo"));
	let mut command = Command::new(&cargo);
	command
		.current_dir(&project.root)
		.env("RUSTC_WORKSPACE_WRAPPER", &driver.path)
		.env("PINA_LINT_DRIVER_BUILD", driver_build)
		.env("PINA_LINT_NO_DEPS", "1");
	// The driver loads `librustc_driver` through the rpath baked in at build
	// time; cargo and every wrapper it spawns also need the sysroot's library
	// directory on the search path for toolchains whose rpath went stale.
	for (name, value) in driver_library_environment(&driver.sysroot) {
		command.env(name, value);
	}
	command.args(lint_cargo_args(&project, &manifest, options.fix));

	// Cargo's project [env] entries with force=true override parent environment
	// values. Command-line config wins over those entries, including relative
	// path expansion, so a project cannot select the driver's test/catalog modes
	// or replace the levels validated from pina.toml.
	for (name, value) in [
		("PINA_LINT_LIST", "0".to_owned()),
		("PINA_LINT_ONLY", String::new()),
		("PINA_LINT_LEVELS", format_lint_levels(levels)),
	] {
		command.env(name, &value);
		command.args([
			"--config".to_owned(),
			format!("env.{name}.value={}", crate::format_toml_string(&value)),
			"--config".to_owned(),
			format!("env.{name}.force=true"),
			"--config".to_owned(),
			format!("env.{name}.relative=false"),
		]);
	}

	let status = command
		.status()
		.map_err(|source| LintError::RunCargo { source })?;

	if !status.success() {
		return Err(LintError::LintFailed {
			status: status.to_string(),
		});
	}

	Ok(LintOutput {
		package_name: project.package_name,
		fix: options.fix,
		driver_origin: driver.origin,
	})
}

/// Build the `cargo` subcommand arguments for `lint_project`.
fn lint_cargo_args(project: &Project, manifest: &std::path::Path, fix: bool) -> Vec<OsString> {
	let mut args = Vec::new();
	if fix {
		args.extend([
			OsString::from("fix"),
			OsString::from("--allow-dirty"),
			OsString::from("--allow-staged"),
			OsString::from("--allow-no-vcs"),
		]);
	} else {
		args.push(OsString::from("check"));
	}
	if has_cargo_lock(project) {
		args.push(OsString::from("--locked"));
	}
	args.push(OsString::from("--manifest-path"));
	args.push(manifest.as_os_str().to_os_string());
	args.push(OsString::from("--package"));
	args.push(OsString::from(&project.package_name));
	if manifest_has_feature(manifest, "bpf-entrypoint") {
		args.push(OsString::from("--features"));
		args.push(OsString::from("bpf-entrypoint"));
	}
	args
}

/// Whether `project` (or an ancestor workspace directory) has a `Cargo.lock`
/// file that `--locked` can verify.
fn has_cargo_lock(project: &Project) -> bool {
	[project.program_dir.as_path(), project.root.as_path()]
		.into_iter()
		.flat_map(std::path::Path::ancestors)
		.any(|dir| dir.join("Cargo.lock").is_file())
}

/// Whether the Cargo manifest at `manifest_path` declares `feature` in its
/// `[features]` table.
fn manifest_has_feature(manifest_path: &std::path::Path, feature: &str) -> bool {
	let Ok(contents) = std::fs::read_to_string(manifest_path) else {
		return false;
	};
	let Ok(parsed) = crate::parse_toml_value(&contents) else {
		return false;
	};
	parsed
		.get("features")
		.and_then(toml::Value::as_table)
		.is_some_and(|features| features.contains_key(feature))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn lint_options_record_the_requested_driver_build() {
		let options = LintOptions {
			project: PathBuf::from("."),
			fix: false,
			build_driver: true,
		};

		assert!(options.build_driver);
		assert!(!options.fix);
	}

	#[test]
	fn lint_output_carries_the_driver_origin() {
		let output = LintOutput {
			package_name: "counter".to_owned(),
			fix: true,
			driver_origin: DriverOrigin::Cache,
		};

		assert_eq!(output.package_name, "counter");
		assert!(output.fix);
		assert_eq!(output.driver_origin.as_str(), "cached");
	}

	#[test]
	fn manifest_has_feature_detects_declared_features_only() {
		let temp = tempfile::TempDir::new().expect("temp dir");
		let missing = temp.path().join("missing.toml");
		assert!(!manifest_has_feature(&missing, "bpf-entrypoint"));

		let broken = temp.path().join("broken.toml");
		std::fs::write(&broken, "[features\n").expect("write broken");
		assert!(!manifest_has_feature(&broken, "bpf-entrypoint"));

		let manifest = temp.path().join("Cargo.toml");
		std::fs::write(
			&manifest,
			"[package]\nname = \"demo\"\nversion = \"0.1.0\"\n[features]\nbpf-entrypoint = []\n",
		)
		.expect("write manifest");
		assert!(manifest_has_feature(&manifest, "bpf-entrypoint"));
		assert!(!manifest_has_feature(&manifest, "other-feature"));
	}

	#[test]
	fn lint_cargo_args_gates_locked_and_bpf_entrypoint_feature() {
		let temp = tempfile::TempDir::new().expect("temp dir");
		let workspace = temp.path().join("ws");
		let member = workspace.join("programs/demo");
		std::fs::create_dir_all(member.join("src")).expect("mkdir");
		let manifest = member.join("Cargo.toml");
		std::fs::write(
			&manifest,
			"[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
		)
		.expect("cargo toml");
		std::fs::write(member.join("src/lib.rs"), "").expect("lib.rs");

		let project = Project::discover(&member).expect("discover");
		let args = lint_cargo_args(&project, &manifest, false);
		assert_eq!(
			args,
			vec![
				OsString::from("check"),
				OsString::from("--manifest-path"),
				manifest.as_os_str().to_os_string(),
				OsString::from("--package"),
				OsString::from("demo"),
			]
		);

		std::fs::write(workspace.join("Cargo.lock"), "# lock\n").expect("write ancestor lock");
		std::fs::write(
			&manifest,
			"[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[features]\nbpf-entrypoint = []\n",
		)
		.expect("cargo toml with feature");
		let args = lint_cargo_args(&project, &manifest, true);
		assert_eq!(
			args,
			vec![
				OsString::from("fix"),
				OsString::from("--allow-dirty"),
				OsString::from("--allow-staged"),
				OsString::from("--allow-no-vcs"),
				OsString::from("--locked"),
				OsString::from("--manifest-path"),
				manifest.as_os_str().to_os_string(),
				OsString::from("--package"),
				OsString::from("demo"),
				OsString::from("--features"),
				OsString::from("bpf-entrypoint"),
			]
		);

		std::fs::remove_file(workspace.join("Cargo.lock")).expect("remove ancestor lock");
		std::fs::write(member.join("Cargo.lock"), "# lock\n").expect("write local lock");
		assert!(has_cargo_lock(&project));
	}
}
