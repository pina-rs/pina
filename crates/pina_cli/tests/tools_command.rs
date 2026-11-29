#![allow(missing_docs)]

use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

#[cfg(unix)]
mod support;

fn write_fake_surfpool(path: &Path, version: &str) -> Result<(), Box<dyn std::error::Error>> {
	if let Some(parent) = path.parent() {
		fs::create_dir_all(parent)?;
	}
	#[cfg(unix)]
	{
		support::write_executable(
			path,
			&format!(
				"#!/bin/sh\nif [ \"${{1:-}}\" = \"--version\" ]; then\n  echo \"surfpool \
				 {version}\"\n  exit 0\nfi\nexit 0\n"
			),
		)?;
	}
	#[cfg(windows)]
	{
		fs::write(
			path,
			format!(
				"@echo off\r\nif \"%~1\"==\"--version\" (\r\n  echo surfpool {version}\r\n  exit \
				 /b 0\r\n)\r\nexit /b 0\r\n"
			),
		)?;
	}
	Ok(())
}

#[test]
fn tools_path_and_status_follow_env_managed_cache_then_path_precedence()
-> Result<(), Box<dyn std::error::Error>> {
	let temp = TempDir::new()?;
	let cache_root = temp.path().join("managed-cache");
	let managed_bin = pina_cli::tools::managed_surfpool_path(&cache_root);
	let path_dir = temp.path().join("path-bin");
	let path_bin = path_dir.join(pina_cli::tools::surfpool_binary_name());
	let env_bin = temp.path().join("override-surfpool");

	write_fake_surfpool(&managed_bin, "1.7.0")?;
	write_fake_surfpool(&path_bin, "1.6.0")?;
	write_fake_surfpool(&env_bin, "1.7.0")?;

	let path_env = std::env::join_paths([&path_dir])?;

	// 1. PINA_SURFPOOL takes precedence and emits no warning.
	let env_output = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["tools", "path", "surfpool"])
		.env("PINA_SURFPOOL", &env_bin)
		.env("PINA_SURFPOOL_CACHE_DIR", &cache_root)
		.env("PATH", &path_env)
		.output()?;
	assert!(env_output.status.success());
	assert_eq!(
		String::from_utf8_lossy(&env_output.stdout).trim(),
		env_bin.display().to_string()
	);
	assert!(
		env_output.stderr.is_empty(),
		"unexpected stderr: {}",
		String::from_utf8_lossy(&env_output.stderr)
	);

	// 2. Managed cache beats PATH and emits no warning.
	let cache_output = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["tools", "path", "surfpool"])
		.env_remove("PINA_SURFPOOL")
		.env("PINA_SURFPOOL_CACHE_DIR", &cache_root)
		.env("PATH", &path_env)
		.output()?;
	assert!(cache_output.status.success());
	assert_eq!(
		String::from_utf8_lossy(&cache_output.stdout).trim(),
		managed_bin.display().to_string()
	);
	assert!(cache_output.stderr.is_empty());

	// Status JSON reports installed=true and origin=managed-cache.
	let status_json = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["tools", "status", "--json"])
		.env_remove("PINA_SURFPOOL")
		.env("PINA_SURFPOOL_CACHE_DIR", &cache_root)
		.env("PATH", &path_env)
		.output()?;
	assert!(status_json.status.success());
	let parsed: serde_json::Value = serde_json::from_slice(&status_json.stdout)?;
	assert_eq!(parsed[0]["name"], "surfpool");
	assert_eq!(
		parsed[0]["pinnedVersion"],
		pina_cli::tools::SURFPOOL_VERSION
	);
	assert_eq!(parsed[0]["installed"], true);
	assert_eq!(parsed[0]["origin"], "managed-cache");

	// Human status also renders cleanly.
	let status_text = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["tools", "status"])
		.env_remove("PINA_SURFPOOL")
		.env("PINA_SURFPOOL_CACHE_DIR", &cache_root)
		.env("PATH", &path_env)
		.output()?;
	assert!(status_text.status.success());
	let status_stdout = String::from_utf8_lossy(&status_text.stdout);
	assert!(
		status_stdout.contains("Pina managed tools"),
		"{status_stdout}"
	);
	assert!(status_stdout.contains("managed cache"), "{status_stdout}");

	// 3. Removing the managed binary falls back to PATH and warns on stderr.
	fs::remove_file(&managed_bin)?;
	let path_output = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["tools", "path", "surfpool"])
		.env_remove("PINA_SURFPOOL")
		.env("PINA_SURFPOOL_CACHE_DIR", &cache_root)
		.env("PATH", &path_env)
		.output()?;
	assert!(path_output.status.success());
	assert_eq!(
		String::from_utf8_lossy(&path_output.stdout).trim(),
		path_bin.display().to_string()
	);
	let path_stderr = String::from_utf8_lossy(&path_output.stderr);
	assert!(path_stderr.contains("PATH"), "{path_stderr}");
	assert!(
		path_stderr.contains("pina tools install surfpool"),
		"{path_stderr}"
	);

	// 4. Absent everywhere exits 1 with explicit CLI install instructions.
	let empty_path = temp.path().join("empty-path");
	fs::create_dir_all(&empty_path)?;
	let empty_path_env = std::env::join_paths([&empty_path])?;
	let missing_output = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["tools", "path", "surfpool"])
		.env_remove("PINA_SURFPOOL")
		.env("PINA_SURFPOOL_CACHE_DIR", &cache_root)
		.env("PATH", &empty_path_env)
		.output()?;
	assert_eq!(missing_output.status.code(), Some(1));
	let missing_stderr = String::from_utf8_lossy(&missing_output.stderr);
	assert!(
		missing_stderr.contains("pina tools install surfpool"),
		"{missing_stderr}"
	);
	assert!(
		missing_stderr.contains("pina tools install --all"),
		"{missing_stderr}"
	);
	assert!(missing_stderr.contains("PINA_SURFPOOL"), "{missing_stderr}");

	Ok(())
}

#[test]
fn tools_install_reuses_existing_managed_cache_for_default_all_and_named_forms()
-> Result<(), Box<dyn std::error::Error>> {
	let temp = TempDir::new()?;
	let cache_root = temp.path().join("managed-cache");
	let managed_bin = pina_cli::tools::managed_surfpool_path(&cache_root);
	write_fake_surfpool(&managed_bin, "1.7.0")?;

	for args in [
		&["tools", "install"][..],
		&["tools", "install", "--all"][..],
		&["tools", "install", "surfpool"][..],
	] {
		let output = Command::new(env!("CARGO_BIN_EXE_pina"))
			.args(args)
			.env("PINA_SURFPOOL_CACHE_DIR", &cache_root)
			.output()?;
		assert!(
			output.status.success(),
			"`pina {}` failed: {}",
			args.join(" "),
			String::from_utf8_lossy(&output.stderr)
		);
		let stdout = String::from_utf8_lossy(&output.stdout);
		assert!(stdout.contains("already installed"), "{stdout}");
		assert!(stdout.contains("surfpool"), "{stdout}");
	}

	// `--all` conflicts with naming a specific tool.
	let conflict = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["tools", "install", "--all", "surfpool"])
		.env("PINA_SURFPOOL_CACHE_DIR", &cache_root)
		.output()?;
	assert!(!conflict.status.success());

	Ok(())
}

#[cfg(unix)]
#[test]
fn dev_and_doctor_use_managed_cache_warn_on_path_and_never_auto_download()
-> Result<(), Box<dyn std::error::Error>> {
	let temp = TempDir::new()?;
	let project = temp.path().join("demo_program");
	pina_cli::init_project(&project, "demo_program", false)?;
	fs::write(project.join("pina.toml"), "[project]\nprogram = \".\"\n")?;
	let manifest_path = project.join("Cargo.toml");
	let cargo_toml = fs::read_to_string(&manifest_path)?;
	fs::write(&manifest_path, format!("{cargo_toml}\n[workspace]\n"))?;

	let cache_root = temp.path().join("managed-cache");
	let managed_bin = pina_cli::tools::managed_surfpool_path(&cache_root);
	let path_dir = temp.path().join("path-bin");
	let path_bin = path_dir.join("surfpool");
	let empty_path = temp.path().join("empty-path");
	fs::create_dir_all(&empty_path)?;

	// Missing everywhere: `pina dev --yes` fails with install instructions and does not populate cache.
	let missing_dev = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["dev", "--yes", "--project"])
		.arg(&project)
		.env_remove("PINA_SURFPOOL")
		.env("PINA_SURFPOOL_CACHE_DIR", &cache_root)
		.env("PATH", &empty_path)
		.output()?;
	assert_eq!(missing_dev.status.code(), Some(1));
	let missing_stderr = String::from_utf8_lossy(&missing_dev.stderr);
	assert!(
		missing_stderr.contains("pina tools install surfpool"),
		"{missing_stderr}"
	);
	assert!(
		!managed_bin.exists(),
		"pina dev must never auto-download surfpool"
	);

	// Doctor with missing Surfpool warns and recommends `pina tools install surfpool` without downloading.
	let doctor_missing = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["doctor", "--json", "--path"])
		.arg(&project)
		.env_remove("PINA_SURFPOOL")
		.env("PINA_SURFPOOL_CACHE_DIR", &cache_root)
		.env("PATH", &empty_path)
		.output()?;
	let doctor_json: serde_json::Value = serde_json::from_slice(&doctor_missing.stdout)?;
	let surfpool_check = doctor_json["checks"]
		.as_array()
		.and_then(|checks| checks.iter().find(|check| check["id"] == "tool.surfpool"))
		.ok_or_else(|| std::io::Error::other("missing tool.surfpool check"))?;
	assert_eq!(surfpool_check["status"], "warn");
	assert!(
		surfpool_check["message"]
			.as_str()
			.is_some_and(|message| message.contains("pina tools install surfpool"))
	);
	assert!(doctor_missing.stderr.is_empty());
	assert!(!managed_bin.exists());

	// Doctor with Surfpool on PATH only warns about PATH fallback without printing to stderr.
	write_fake_surfpool(&path_bin, "1.7.0")?;
	let doctor_path = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["doctor", "--json", "--path"])
		.arg(&project)
		.env_remove("PINA_SURFPOOL")
		.env("PINA_SURFPOOL_CACHE_DIR", &cache_root)
		.env("PATH", &path_dir)
		.output()?;
	let doctor_path_json: serde_json::Value = serde_json::from_slice(&doctor_path.stdout)?;
	let surfpool_path_check = doctor_path_json["checks"]
		.as_array()
		.and_then(|checks| checks.iter().find(|check| check["id"] == "tool.surfpool"))
		.ok_or_else(|| std::io::Error::other("missing tool.surfpool check"))?;
	assert_eq!(surfpool_path_check["status"], "warn");
	assert!(
		surfpool_path_check["message"]
			.as_str()
			.is_some_and(|message| message.contains("PATH"))
	);
	assert!(doctor_path.stderr.is_empty());

	// Doctor with managed cache passes.
	write_fake_surfpool(&managed_bin, "1.7.0")?;
	let doctor_managed = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["doctor", "--json", "--path"])
		.arg(&project)
		.env_remove("PINA_SURFPOOL")
		.env("PINA_SURFPOOL_CACHE_DIR", &cache_root)
		.env("PATH", &empty_path)
		.output()?;
	let doctor_managed_json: serde_json::Value = serde_json::from_slice(&doctor_managed.stdout)?;
	let surfpool_managed_check = doctor_managed_json["checks"]
		.as_array()
		.and_then(|checks| checks.iter().find(|check| check["id"] == "tool.surfpool"))
		.ok_or_else(|| std::io::Error::other("missing tool.surfpool check"))?;
	assert_eq!(surfpool_managed_check["status"], "pass");
	assert!(
		surfpool_managed_check["message"]
			.as_str()
			.is_some_and(|message| message.contains("managed cache"))
	);

	// `pina rehearse` also reports install instructions when Surfpool is absent everywhere.
	fs::remove_file(&managed_bin)?;
	let missing_rehearse = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["rehearse", "--network", "devnet", "--project"])
		.arg(&project)
		.env_remove("PINA_SURFPOOL")
		.env("PINA_SURFPOOL_CACHE_DIR", &cache_root)
		.env("PATH", &empty_path)
		.output()?;
	assert_eq!(missing_rehearse.status.code(), Some(1));
	assert!(
		String::from_utf8_lossy(&missing_rehearse.stderr).contains("pina tools install surfpool")
	);

	// `pina dev` also warns on stderr when falling back to PATH (before failing on missing cargo/build).
	let path_dev = Command::new(env!("CARGO_BIN_EXE_pina"))
		.args(["dev", "--yes", "--project"])
		.arg(&project)
		.env_remove("PINA_SURFPOOL")
		.env("PINA_SURFPOOL_CACHE_DIR", &cache_root)
		.env("PATH", &path_dir)
		.output()?;
	let path_dev_stderr = String::from_utf8_lossy(&path_dev.stderr);
	assert!(path_dev_stderr.contains("PATH"), "{path_dev_stderr}");
	assert!(
		path_dev_stderr.contains("pina tools install surfpool"),
		"{path_dev_stderr}"
	);

	Ok(())
}
