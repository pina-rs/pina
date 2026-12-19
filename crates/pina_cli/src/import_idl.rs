//! Fetching a foreign program's IDL and importing it as a CPI crate.
//!
//! Import is the supported entry point for calling someone else's program.
//! It resolves an IDL from a file, a URL, or a cluster's canonical program
//! metadata, renders a standalone Pina CPI crate, and records where the IDL
//! came from so a reviewer can tell what a committed crate was built against.
//!
//! The provenance block matters because a CPI crate is a copy of another
//! program's interface: without a recorded digest, a reviewed crate can be
//! regenerated from a different IDL without the change being visible.

use std::io::Read;
use std::path::Path;
use std::path::PathBuf;

use pina_cpi_renderer::RenderConfig;
use pina_cpi_renderer::RenderMode;
use pina_cpi_renderer::ScaffoldDependency;
use serde_json::Value;

use crate::error::CodamaError;
use crate::project::GenerationMode;

/// Largest IDL this command will read, in bytes.
///
/// Bounding the input keeps a hostile or accidental URL from exhausting memory
/// before the renderer ever sees the document.
const MAX_IDL_BYTES: u64 = 16 * 1024 * 1024;

/// Bound redirect loops and chains before importing an IDL.
const MAX_IDL_REDIRECTS: usize = 5;

/// Where an import's IDL came from.
#[derive(Clone, Debug)]
pub enum ImportSource {
	/// A file on disk.
	File(PathBuf),
	/// An HTTP(S) URL.
	Url(String),
	/// The canonical program metadata published for a cluster.
	Cluster { cluster: String, program_id: String },
}

impl ImportSource {
	/// A short, human-readable description for the provenance block.
	///
	/// URL credentials are redacted before the description is built: the same
	/// string is echoed to stdout and persisted into the generated README, so
	/// a pre-signed query parameter would otherwise leak into logs and
	/// version control on every import.
	fn describe(&self) -> String {
		match self {
			Self::File(path) => format!("file `{}`", path.display()),
			Self::Url(url) => format!("url `{}`", redact_url_credentials(url)),
			Self::Cluster {
				cluster,
				program_id,
			} => {
				format!(
					"canonical program metadata for `{program_id}` on `{}`",
					crate::idl_metadata::cluster_display(cluster)
				)
			}
		}
	}

	/// Resolves the `--idl` / `--url` / `--cluster` triangle into one source.
	///
	/// # Errors
	///
	/// Returns an error when more than one of `--idl` and `--url` is given.
	pub fn select(
		idl: Option<PathBuf>,
		url: Option<String>,
		cluster: &str,
		program_id: &str,
	) -> Result<Self, ImportError> {
		match (idl, url) {
			(Some(path), None) => Ok(Self::File(path)),
			(None, Some(url)) => Ok(Self::Url(url)),
			(None, None) => {
				Ok(Self::Cluster {
					cluster: cluster.to_string(),
					program_id: program_id.to_string(),
				})
			}
			(Some(_), Some(_)) => Err(ImportError::ConflictingSources),
		}
	}
}

/// Options for importing one foreign program.
#[derive(Clone, Debug)]
pub struct ImportOptions {
	pub name: String,
	pub program_id: String,
	pub source: ImportSource,
	pub output: PathBuf,
	pub mode: GenerationMode,
	pub npx: String,
	/// Skip instructions the renderer cannot express instead of failing the
	/// import.
	pub skip_unsupported_instructions: bool,
}

/// Errors raised while importing a foreign IDL.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
	#[error("`{name}` is not a usable crate name: {reason}")]
	InvalidName { name: String, reason: String },

	#[error("`{program_id}` is not a valid program address: {reason}")]
	InvalidProgramId { program_id: String, reason: String },

	#[error("could not read the IDL at {path}: {source}")]
	ReadIdl {
		path: PathBuf,
		source: std::io::Error,
	},

	#[error("the IDL exceeds the {MAX_IDL_BYTES}-byte safety limit")]
	IdlTooLarge,

	#[error("the IDL is not valid JSON: {source}")]
	InvalidJson { source: serde_json::Error },

	#[error("could not fetch the IDL: {reason}")]
	Fetch { reason: String },

	#[error("--idl and --url cannot be used together")]
	ConflictingSources,

	#[error(transparent)]
	UnsafeOutput(#[from] CodamaError),

	#[error("CPI crate rendering failed: {source}")]
	Render {
		source: pina_cpi_renderer::RenderError,
	},

	#[error("could not write `{path}`: {source}")]
	WriteFile {
		path: PathBuf,
		source: std::io::Error,
	},
}

/// One imported crate's outcome.
#[derive(Clone, Debug)]
pub struct ImportOutcome {
	/// Directory the crate was written to.
	pub crate_dir: PathBuf,
	/// Hex SHA-256 of the IDL the crate was rendered from.
	pub idl_sha256: String,
	/// Where the IDL came from.
	pub source: String,
	/// Whether the rendered crate differed from what was already on disk.
	pub changed: bool,
}

/// Imports a foreign program's IDL as a standalone CPI crate.
///
/// # Errors
///
/// Returns an error when the name or program ID is unusable, the IDL cannot be
/// fetched or parsed, or the crate cannot be rendered or written.
pub fn import_idl(options: &ImportOptions) -> Result<ImportOutcome, ImportError> {
	validate_name(&options.name)?;
	let program_id = validate_program_id(&options.program_id)?;
	let idl_bytes = fetch_idl(&options.source)?;
	let digest = sha256_hex(&idl_bytes);

	let crate_dir = options.output.join(&options.name);
	crate::codama::validate_render_target(&crate_dir)?;
	let normalized = normalize_to_codama(&idl_bytes, &options.npx)?;
	let root = apply_program_id(&normalized, &program_id)?;

	let config = RenderConfig {
		mode: render_mode(options.mode),
		package_name: Some(options.name.clone()),
		skip_unsupported_instructions: options.skip_unsupported_instructions,
		// Imported foreign programs live in the caller's own project, which
		// has no `pina` workspace entry to inherit, so the scaffold pins the
		// published release line instead.
		scaffold_dependency: ScaffoldDependency::Published,
		..RenderConfig::default()
	};

	let provenance = Provenance {
		name: &options.name,
		program_id: &program_id,
		source: options.source.describe(),
		sha256: &digest,
	};
	let changed = pina_cpi_renderer::render_root_node_with_readme(
		&root,
		&crate_dir,
		&config,
		&provenance.render(),
	)
	.map_err(|source| ImportError::Render { source })?;

	Ok(ImportOutcome {
		crate_dir,
		idl_sha256: digest,
		source: options.source.describe(),
		changed,
	})
}

/// Facts recorded in a generated crate's README.
struct Provenance<'a> {
	name: &'a str,
	program_id: &'a str,
	source: String,
	sha256: &'a str,
}

impl Provenance<'_> {
	fn render(&self) -> String {
		format!(
			"# {name}_cpi\n\nGenerated CPI client for `{program_id}`.\n\nThis crate was produced \
			 by `pina import`. Do not edit it by hand: re-run the\nimport instead so the \
			 provenance below stays accurate.\n\n<!-- pina-import-provenance:start -->\n## \
			 Provenance\n\n| Field | Value |\n| --- | --- |\n| Program ID | `{program_id}` |\n| \
			 IDL source | {source} |\n| IDL SHA-256 | `{sha256}` |\n| Generator | \
			 `pina_cpi_renderer` {version} |\n\nA CPI crate is a copy of another program's \
			 interface, so this digest is the\ncontract a reviewer checks: the same digest means \
			 the same bytes were rendered.\n<!-- pina-import-provenance:end -->\n",
			name = self.name,
			program_id = self.program_id,
			source = self.source,
			sha256 = self.sha256,
			version = env!("CARGO_PKG_VERSION"),
		)
	}
}

/// The `RenderMode` a generation mode maps to.
const fn render_mode(mode: GenerationMode) -> RenderMode {
	match mode {
		GenerationMode::Auto => RenderMode::Auto,
		GenerationMode::Create => RenderMode::Create,
		GenerationMode::Update => RenderMode::Update,
		GenerationMode::Overwrite => RenderMode::Overwrite,
	}
}

/// Rejects a name that cannot become a directory and crate name.
fn validate_name(name: &str) -> Result<(), ImportError> {
	let invalid = name.is_empty()
		|| name.starts_with('.')
		|| !name
			.chars()
			.all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'));

	if invalid {
		return Err(ImportError::InvalidName {
			name: name.to_string(),
			reason: "use ASCII letters, digits, `-`, or `_`, and do not start with `.`".to_string(),
		});
	}

	Ok(())
}

/// Canonicalises a program address, returning the base58 form.
fn validate_program_id(program_id: &str) -> Result<String, ImportError> {
	use std::str::FromStr;

	solana_address::Address::from_str(program_id)
		.map(|address| address.to_string())
		.map_err(|error| {
			ImportError::InvalidProgramId {
				program_id: program_id.to_string(),
				reason: error.to_string(),
			}
		})
}

/// Reads the IDL bytes from whichever source the caller selected.
fn fetch_idl(source: &ImportSource) -> Result<Vec<u8>, ImportError> {
	match source {
		ImportSource::File(path) => read_bounded(path),
		ImportSource::Url(url) => fetch_url(url),
		ImportSource::Cluster {
			cluster,
			program_id,
		} => fetch_cluster(cluster, program_id),
	}
}

fn read_bounded(path: &Path) -> Result<Vec<u8>, ImportError> {
	let file = std::fs::File::open(path).map_err(|source| {
		ImportError::ReadIdl {
			path: path.to_path_buf(),
			source,
		}
	})?;

	read_bounded_reader(file)
}

fn read_bounded_reader(mut reader: impl Read) -> Result<Vec<u8>, ImportError> {
	let mut bytes = Vec::new();
	reader
		.by_ref()
		.take(MAX_IDL_BYTES + 1)
		.read_to_end(&mut bytes)
		.map_err(|source| {
			ImportError::ReadIdl {
				path: PathBuf::from("<input>"),
				source,
			}
		})?;

	if bytes.len() as u64 > MAX_IDL_BYTES {
		return Err(ImportError::IdlTooLarge);
	}

	Ok(bytes)
}

fn fetch_url(url: &str) -> Result<Vec<u8>, ImportError> {
	// Every error path below reports the redacted form: an invalid URL can
	// still carry credentials in its userinfo, and the error reaches stderr.
	let redacted_for_errors = redact_url_credentials(url);
	let parsed = url::Url::parse(url).map_err(|error| {
		ImportError::Fetch {
			reason: format!("`{redacted_for_errors}` is not a valid URL: {error}"),
		}
	})?;

	if !matches!(parsed.scheme(), "http" | "https") {
		return Err(ImportError::Fetch {
			reason: format!(
				"`{redacted_for_errors}` uses the unsupported scheme `{}`; only http and https \
				 are accepted",
				parsed.scheme()
			),
		});
	}

	// The fetched IDL becomes generated code, so the transport must be
	// authenticated against tampering; plain HTTP is only for loopback
	// development against a local server.
	let loopback = parsed
		.host_str()
		.is_some_and(|host| host == "localhost" || host == "127.0.0.1" || host == "[::1]");
	if parsed.scheme() == "http" && !loopback {
		return Err(ImportError::Fetch {
			reason: format!(
				"`{redacted_for_errors}` uses plain HTTP; only HTTPS may fetch IDLs from remote \
				 hosts (use `https`, or `http` against localhost for development)"
			),
		});
	}

	let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
	let mut current = parsed;
	let mut redirects = 0;

	loop {
		// Automatic redirects would bypass the authorization of the starting
		// URL. Check each target before issuing another request instead.
		let response = ureq::get(current.as_str())
			.config()
			.max_redirects(0)
			.timeout_global(Some(
				deadline.saturating_duration_since(std::time::Instant::now()),
			))
			.build()
			.call()
			.map_err(|error| {
				ImportError::Fetch {
					reason: error.to_string(),
				}
			})?;

		if !response.status().is_redirection() {
			return read_bounded_reader(response.into_body().into_reader());
		}

		if redirects == MAX_IDL_REDIRECTS {
			return Err(ImportError::Fetch {
				reason: format!("the IDL URL exceeds the {MAX_IDL_REDIRECTS}-redirect limit"),
			});
		}

		let location = response
			.headers()
			.get("location")
			.and_then(|value| value.to_str().ok())
			.ok_or_else(|| {
				ImportError::Fetch {
					reason: "the IDL redirect is missing a valid Location header".to_string(),
				}
			})?;
		current = resolve_idl_redirect(&current, location)?;
		redirects += 1;
	}
}

/// Authorizes a redirect without exposing its potentially secret URL in errors.
fn resolve_idl_redirect(current: &url::Url, location: &str) -> Result<url::Url, ImportError> {
	let next = current.join(location).map_err(|_| {
		ImportError::Fetch {
			reason: "the IDL redirect has an invalid Location URL".to_string(),
		}
	})?;

	// Keeping the original origin preserves both HTTPS and the loopback-only
	// HTTP exception without letting a remote server select another network.
	if next.origin() != current.origin() || !next.username().is_empty() || next.password().is_some()
	{
		return Err(ImportError::Fetch {
			reason:
				"IDL redirects must stay on the original origin (scheme, host, and port) and must \
			         not include credentials; pass a trusted destination URL explicitly"
					.to_string(),
		});
	}

	Ok(next)
}

fn fetch_cluster(cluster: &str, program_id: &str) -> Result<Vec<u8>, ImportError> {
	let client = crate::idl_metadata::ClientOptions {
		cluster: cluster.to_string(),
	};
	let value = crate::idl_metadata::fetch_idl(&client, program_id).map_err(|error| {
		ImportError::Fetch {
			reason: error.to_string(),
		}
	})?;

	serde_json::to_vec(&value).map_err(|source| ImportError::InvalidJson { source })
}

/// Builds the read error for the converter's scratch directory.
///
/// The scratch directory is freshly created, so its reads only fail when the
/// environment is broken; the constructor exists to keep that mapping out of
/// the happy path.
fn scratch_read_error(source: std::io::Error) -> ImportError {
	ImportError::ReadIdl {
		path: PathBuf::from("<temp>"),
		source,
	}
}

/// Builds the write error for the converter's scratch copy of the IDL.
fn scratch_write_error(path: PathBuf) -> impl FnOnce(std::io::Error) -> ImportError {
	move |source| ImportError::WriteFile { path, source }
}

/// Normalizes any accepted IDL into a Codama root node.
///
/// A Codama document passes through untouched; anything else is treated as an
/// Anchor IDL and converted with the pinned converter, matching `pina cpi`.
fn normalize_to_codama(bytes: &[u8], npx: &str) -> Result<Value, ImportError> {
	let value: Value =
		crate::json_from_slice(bytes).map_err(|source| ImportError::InvalidJson { source })?;

	let parsed_codama =
		std::str::from_utf8(bytes).is_ok_and(|text| crate::parse_codama_root(text).is_ok());

	if parsed_codama || value.get("standard").and_then(Value::as_str) == Some("codama") {
		return Ok(value);
	}

	// Write the raw IDL to a scratch file for the converter, which reads a path.
	let temp = tempfile::tempdir().map_err(scratch_read_error)?;
	let idl_path = temp.path().join("idl.json");
	std::fs::write(&idl_path, bytes).map_err(scratch_write_error(idl_path.clone()))?;

	// The converter runs from the isolated `npx` environment via the same
	// pipeline as `pina cpi`, so a project-local `node_modules` copy of the
	// converter can never be executed instead of the pinned one.
	let root = crate::cpi::normalize_idl(bytes, &idl_path, npx).map_err(|error| {
		ImportError::Fetch {
			reason: error.to_string(),
		}
	})?;

	crate::codama_root_to_value(&root).map_err(|source| ImportError::InvalidJson { source })
}

/// Overrides a converted root's program ID with the address the caller passed.
fn apply_program_id(root: &Value, program_id: &str) -> Result<codama_nodes::RootNode, ImportError> {
	let mut root = root.clone();
	let Some(program) = root.get_mut("program").and_then(Value::as_object_mut) else {
		return Err(ImportError::Fetch {
			reason: "the IDL has no `program` node to bind the program ID to".to_string(),
		});
	};
	program.insert(
		"publicKey".to_string(),
		Value::String(program_id.to_string()),
	);

	let serialized =
		serde_json::to_string(&root).map_err(|source| ImportError::InvalidJson { source })?;
	crate::parse_codama_root(&serialized).map_err(|source| ImportError::InvalidJson { source })
}

/// Strips the query and fragment from a URL for display and persistence.
///
/// The full URL — credentials included — still reaches the HTTP request; only
/// the copy a human reads is redacted, and the content digest remains the
/// durable provenance.
fn redact_url_credentials(url: &str) -> String {
	let Ok(mut parsed) = url::Url::parse(url) else {
		return "<unparseable url redacted>".to_owned();
	};
	// Userinfo, query, and fragment all carry credentials or tracking state;
	// only the scheme/host/path are safe to echo or persist.
	let _ = parsed.set_username("");
	let _ = parsed.set_password(None);
	parsed.set_query(None);
	parsed.set_fragment(None);
	parsed.to_string()
}

/// Hex-encoded SHA-256 of `bytes`.
fn sha256_hex(bytes: &[u8]) -> String {
	use sha2::Digest;

	let digest = sha2::Sha256::digest(bytes);

	digest.iter().fold(String::new(), |mut hex, byte| {
		use std::fmt::Write as _;
		let _ = write!(hex, "{byte:02x}");
		hex
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	fn fixture_path() -> PathBuf {
		Path::new(env!("CARGO_MANIFEST_DIR"))
			.parent()
			.and_then(Path::parent)
			.expect("the CLI manifest lives inside the workspace")
			.join("crates/pina_cpi_renderer/fixtures/switchboard_on_demand.json")
	}

	fn options(output: PathBuf, source: ImportSource) -> ImportOptions {
		ImportOptions {
			name: "switchboard".to_string(),
			program_id: "SBondMDrcV3K4kxZR1HNVT7osZxAHVHgYXL5Ze1oMUv".to_string(),
			source,
			output,
			mode: GenerationMode::Auto,
			npx: "must-not-run".to_string(),
			skip_unsupported_instructions: false,
		}
	}

	#[test]
	fn rejects_names_that_cannot_become_crates() {
		for name in ["", ".hidden", "has space", "slash/ed", "dot.ted"] {
			let error = validate_name(name).expect_err("unsafe names must be rejected");
			assert!(error.to_string().contains("not a usable crate name"));
		}

		for name in ["switchboard", "metaplex-token-metadata", "squads_v4"] {
			assert!(validate_name(name).is_ok(), "`{name}` should be allowed");
		}
	}

	#[test]
	fn canonicalises_and_rejects_program_ids() {
		assert_eq!(
			validate_program_id("SBondMDrcV3K4kxZR1HNVT7osZxAHVHgYXL5Ze1oMUv")
				.expect("valid key rejected"),
			"SBondMDrcV3K4kxZR1HNVT7osZxAHVHgYXL5Ze1oMUv"
		);
		assert!(validate_program_id("not-a-key").is_err());
		assert!(validate_program_id("").is_err());
	}

	#[test]
	fn hashes_the_exact_idl_bytes() {
		// The digest is the provenance contract, so it must be stable and
		// whitespace-sensitive.
		assert_eq!(
			sha256_hex(b""),
			"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
		);
		assert_ne!(sha256_hex(b"{}"), sha256_hex(b"{ }"));
	}

	#[test]
	fn rejects_non_http_url_sources() {
		for url in ["file:///etc/passwd", "ftp://example.com/idl.json"] {
			let error = fetch_url(url).expect_err("non-http schemes must be rejected");
			assert!(error.to_string().contains("only http and https"));
		}
		assert!(fetch_url("not a url").is_err());
	}

	#[test]
	fn imports_a_file_idl_with_provenance() {
		let temp = tempfile::TempDir::new().expect("temp");
		let outcome = import_idl(&options(
			temp.path().to_path_buf(),
			ImportSource::File(fixture_path()),
		))
		.expect("import should succeed");

		assert!(outcome.changed);
		assert_eq!(outcome.idl_sha256.len(), 64);
		assert!(outcome.crate_dir.join("src/generated/mod.rs").is_file());
		assert!(
			outcome
				.crate_dir
				.join("src/generated/accounts/randomness_account_data.rs")
				.is_file()
		);

		let readme = std::fs::read_to_string(outcome.crate_dir.join("README.md")).expect("readme");
		assert!(readme.contains(&outcome.idl_sha256));
		assert!(readme.contains("SBondMDrcV3K4kxZR1HNVT7osZxAHVHgYXL5Ze1oMUv"));
		assert!(readme.contains("pina-import-provenance:start"));
	}

	#[test]
	fn re_importing_an_unchanged_idl_reports_no_change() {
		let temp = tempfile::TempDir::new().expect("temp");
		let options = options(
			temp.path().to_path_buf(),
			ImportSource::File(fixture_path()),
		);

		let first = import_idl(&options).expect("first");
		assert!(first.changed);
		let readme_path = first.crate_dir.join("README.md");
		let modified = std::fs::metadata(&readme_path).unwrap().modified().unwrap();

		let second = import_idl(&options).expect("second");
		assert!(
			!second.changed,
			"an unchanged IDL must not rewrite the crate"
		);
		assert_eq!(first.idl_sha256, second.idl_sha256);
		assert_eq!(
			std::fs::metadata(readme_path).unwrap().modified().unwrap(),
			modified
		);
	}

	#[test]
	fn binds_the_caller_program_id_into_the_crate() {
		let temp = tempfile::TempDir::new().expect("temp");
		let mut options = options(
			temp.path().to_path_buf(),
			ImportSource::File(fixture_path()),
		);
		// A devnet deployment of the same interface, as the issue's lootbox
		// integration distinguishes mainnet from devnet.
		options.program_id = "Aio4gaXjXzJNVLtzwtNVmSqGKpANtXhybbkhtAC94ji2".to_string();

		let outcome = import_idl(&options).expect("import");
		let programs = std::fs::read_to_string(outcome.crate_dir.join("src/generated/programs.rs"))
			.expect("programs");

		assert!(programs.contains("Aio4gaXjXzJNVLtzwtNVmSqGKpANtXhybbkhtAC94ji2"));
		assert!(!programs.contains("SBondMDrcV3K4kxZR1HNVT7osZxAHVHgYXL5Ze1oMUv"));
	}

	#[test]
	fn reports_render_failures_from_the_renderer() {
		let temp = tempfile::TempDir::new().expect("temp");
		let crate_dir = temp.path().join("switchboard");
		std::fs::create_dir_all(crate_dir.join("README.md")).expect("readme directory");

		let error = import_idl(&options(
			temp.path().to_path_buf(),
			ImportSource::File(fixture_path()),
		))
		.err()
		.expect("an unusable output path must fail the render");
		assert!(matches!(error, ImportError::Render { .. }));
		assert!(!crate_dir.join("src").exists());
	}

	#[cfg(any(unix, windows))]
	#[test]
	fn rejects_provenance_links_before_rendering_in_every_mode() {
		#[cfg(unix)]
		use std::os::unix::fs::symlink;
		#[cfg(windows)]
		use std::os::windows::fs::symlink_file as symlink;

		for mode in [
			GenerationMode::Auto,
			GenerationMode::Update,
			GenerationMode::Create,
			GenerationMode::Overwrite,
		] {
			for dangling in [false, true] {
				let temp = tempfile::TempDir::new().expect("temp");
				let crate_dir = temp.path().join("switchboard");
				let sentinel = temp.path().join("external.md");
				std::fs::create_dir(&crate_dir).expect("crate directory");

				if !dangling {
					std::fs::write(&sentinel, "external sentinel").expect("sentinel");
				}

				symlink(&sentinel, crate_dir.join("README.md")).expect("readme link");
				let mut options = options(
					temp.path().to_path_buf(),
					ImportSource::File(fixture_path()),
				);
				options.mode = mode;
				assert!(matches!(
					import_idl(&options),
					Err(ImportError::UnsafeOutput(_))
				));
				assert!(
					std::fs::symlink_metadata(crate_dir.join("README.md"))
						.expect("link")
						.file_type()
						.is_symlink()
				);
				assert!(!crate_dir.join("src").exists());

				if dangling {
					assert!(!sentinel.exists());
				} else {
					assert_eq!(
						std::fs::read_to_string(&sentinel).expect("sentinel"),
						"external sentinel"
					);
				}
			}
		}
	}

	#[cfg(any(unix, windows))]
	#[test]
	fn rejects_symlinked_import_ancestors() {
		#[cfg(unix)]
		use std::os::unix::fs::symlink;
		#[cfg(windows)]
		use std::os::windows::fs::symlink_dir as symlink;

		let temp = tempfile::TempDir::new().expect("temp");
		let outside = temp.path().join("outside");
		let output = temp.path().join("output");
		std::fs::create_dir(&outside).expect("outside");
		std::fs::write(outside.join("sentinel"), "unchanged").expect("sentinel");
		symlink(&outside, &output).expect("output link");

		let error = import_idl(&options(output, ImportSource::File(fixture_path())))
			.expect_err("linked ancestor");
		assert!(matches!(error, ImportError::UnsafeOutput(_)));
		assert_eq!(std::fs::read_dir(outside).expect("outside").count(), 1);
	}
}

#[cfg(test)]
mod coverage {
	use super::*;

	#[test]
	fn describes_every_source_shape() {
		assert!(
			ImportSource::File(PathBuf::from("./x.json"))
				.describe()
				.contains("file")
		);
		assert!(
			ImportSource::Url("https://example.com/x.json".to_string())
				.describe()
				.contains("url")
		);
		assert!(
			ImportSource::Cluster {
				cluster: "mainnet-beta".to_string(),
				program_id: "SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf".to_string(),
			}
			.describe()
			.contains("canonical program metadata")
		);
		let redacted = ImportSource::Cluster {
			cluster: "https://mainnet.helius-rpc.com/?api-key=secret-token".to_string(),
			program_id: "SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf".to_string(),
		}
		.describe();
		assert!(redacted.contains("https://mainnet.helius-rpc.com"));
		assert!(!redacted.contains("secret-token"));
	}

	#[test]
	fn converts_every_generation_mode() {
		use pina_cpi_renderer::RenderMode;
		use pina_cpi_renderer::ScaffoldDependency;

		assert!(matches!(
			render_mode(GenerationMode::Auto),
			RenderMode::Auto
		));
		assert!(matches!(
			render_mode(GenerationMode::Create),
			RenderMode::Create
		));
		assert!(matches!(
			render_mode(GenerationMode::Update),
			RenderMode::Update
		));
		assert!(matches!(
			render_mode(GenerationMode::Overwrite),
			RenderMode::Overwrite
		));
	}

	#[test]
	fn rejects_readers_over_the_size_limit() {
		let oversized = std::io::Cursor::new(vec![0u8; MAX_IDL_BYTES as usize + 1]);
		let error = read_bounded_reader(oversized).expect_err("oversize input must be rejected");
		assert!(error.to_string().contains("safety limit"));

		let exact = std::io::Cursor::new(vec![0u8; MAX_IDL_BYTES as usize]);
		assert!(read_bounded_reader(exact).is_ok());
	}

	#[test]
	fn reports_unreadable_idl_files() {
		let error = read_bounded(Path::new("./definitely-missing.json"))
			.expect_err("missing files must be rejected");
		assert!(error.to_string().contains("could not read the IDL"));
	}

	#[test]
	fn passes_codama_roots_through_untouched() {
		let root = serde_json::json!({
			"kind": "rootNode",
			"standard": "codama",
			"version": "1.0.0",
			"program": {
				"kind": "programNode",
				"name": "counter",
				"publicKey": "GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS",
				"version": "0.0.0"
			}
		});
		let bytes = serde_json::to_vec(&root).expect("json");
		let normalized = normalize_to_codama(&bytes, "must-not-run").expect("passthrough");
		assert!(normalized.get("program").is_some());
	}

	#[test]
	fn applies_the_caller_program_id_over_the_idl_value() {
		let root = serde_json::json!({
			"kind": "rootNode",
			"standard": "codama",
			"version": "1.0.0",
			"program": {
				"kind": "programNode",
				"name": "counter",
				"publicKey": "GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS",
				"version": "0.0.0"
			}
		});
		let applied = apply_program_id(&root, "11111111111111111111111111111111").expect("apply");
		let key = applied.program.public_key.as_str();
		assert_eq!(key, "11111111111111111111111111111111");

		let missing = serde_json::json!({ "kind": "rootNode" });
		let error = apply_program_id(&missing, "GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS")
			.expect_err("a root without a program must be rejected");
		assert!(error.to_string().contains("no `program` node"));
	}

	#[test]
	fn rejects_clusters_that_are_not_rpc_targets() {
		let error = fetch_cluster("not-an-rpc", "GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS")
			.expect_err("invalid clusters must be rejected");
		assert!(error.to_string().contains("could not fetch") || error.to_string().contains("RPC"));
	}

	#[test]
	fn fetch_errors_name_connection_failures() {
		// Port 1 on loopback is closed, so the request fails without network.
		let error = fetch_url("http://127.0.0.1:1/x.json").expect_err("closed ports must fail");
		assert!(error.to_string().contains("could not fetch"));
	}

	#[test]
	fn rejects_plain_http_from_remote_hosts() {
		// The fetched IDL becomes generated code, so a remote fetch over plain
		// HTTP is rejected before any connection is made.
		let error = fetch_url("http://example.com/idl.json")
			.err()
			.expect("plain HTTP from a remote host must be rejected");
		assert!(error.to_string().contains("plain HTTP"));
	}

	#[test]
	fn routes_fetching_through_the_selected_source() {
		let error = fetch_idl(&ImportSource::Url("http://127.0.0.1:1/x.json".to_string()))
			.expect_err("closed ports must fail");
		assert!(error.to_string().contains("could not fetch"));

		let error = fetch_idl(&ImportSource::Cluster {
			cluster: "localnet".to_string(),
			program_id: "not-a-key".to_string(),
		})
		.expect_err("unusable program ids must fail before any RPC runs");
		assert!(error.to_string().contains("could not fetch"));
	}

	#[test]
	fn rejects_redirects_to_nonloopback_http_before_connecting() {
		let (result, requests) = fetch_http_responses(|port, _, _| {
			format!(
				"HTTP/1.1 302 Found\r\nLocation: http://0.0.0.0:{port}/idl.json\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
			)
		});
		assert!(result.is_err(), "redirect bypass returned {result:?}");
		assert_eq!(
			requests, 1,
			"the forbidden destination must receive no request"
		);
	}

	/// Serves real HTTP responses and counts every connection until the fetch ends.
	fn fetch_http_responses(
		response: impl Fn(u16, usize, &str) -> String + Send + 'static,
	) -> (Result<Vec<u8>, ImportError>, usize) {
		let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
		let port = listener.local_addr().unwrap().port();
		let (stop, stopped) = std::sync::mpsc::channel();
		listener.set_nonblocking(true).unwrap();
		let server = std::thread::spawn(move || {
			let mut requests = 0;

			while matches!(
				stopped.try_recv(),
				Err(std::sync::mpsc::TryRecvError::Empty)
			) {
				let (mut stream, _) = match listener.accept() {
					Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
						std::thread::sleep(std::time::Duration::from_millis(1));
						continue;
					}
					connection => connection.unwrap(),
				};
				stream.set_nonblocking(false).unwrap();
				stream
					.set_read_timeout(Some(std::time::Duration::from_secs(2)))
					.unwrap();
				let mut reader = std::io::BufReader::new(&stream);
				let mut line = String::new();

				loop {
					use std::io::BufRead as _;
					let read = reader.read_line(&mut line).unwrap();

					if read == 0 || line.ends_with("\r\n\r\n") {
						break;
					}
				}

				let response = response(port, requests, &line);
				use std::io::Write as _;
				stream.write_all(response.as_bytes()).unwrap();
				requests += 1;
			}

			requests
		});

		let result = fetch_url(&format!("http://127.0.0.1:{port}/start"));
		stop.send(()).unwrap();
		let requests = server.join().unwrap();

		(result, requests)
	}

	#[test]
	fn follows_same_origin_redirects_including_relative_locations() {
		let (result, requests) = fetch_http_responses(|port, request, head| {
			let statuses = [301, 302, 303, 307, 308];
			let target = match request {
				0 => "/start",
				1 | 3 => "/idl.json",
				2 => "/idl.json?next=2",
				4 => "/idl.json?next=3",
				_ => "/idl.json?next=4",
			};
			assert!(
				head.starts_with(&format!("GET {target} HTTP/1.1\r\n")),
				"{head}"
			);

			if let Some(status) = statuses.get(request) {
				let location = match request {
					0 => "../idl.json".to_string(),
					1 => "?next=2".to_string(),
					2 => format!("//127.0.0.1:{port}/idl.json"),
					_ => format!("http://127.0.0.1:{port}/idl.json?next={request}"),
				};

				return format!(
					"HTTP/1.1 {status} Redirect\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
				);
			}

			"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".to_string()
		});
		assert_eq!(
			result.unwrap_or_else(|error| panic!("fetch: {error}")),
			b"{}"
		);
		assert_eq!(requests, MAX_IDL_REDIRECTS + 1);
	}

	#[test]
	fn validates_later_redirect_hops_before_connecting() {
		let (result, requests) = fetch_http_responses(|port, request, _| {
			let location = if request == 0 {
				"/next".to_string()
			} else {
				format!("http://0.0.0.0:{port}/idl.json")
			};

			format!(
				"HTTP/1.1 307 Redirect\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
			)
		});
		assert!(result.is_err());
		assert_eq!(requests, 2);
	}

	#[test]
	fn rejects_redirect_loops_and_excessive_chains() {
		for cycle in [true, false] {
			let (result, requests) = fetch_http_responses(move |_, request, _| {
				let next = if cycle { 0 } else { request + 1 };

				format!(
					"HTTP/1.1 302 Redirect\r\nLocation: /idl/{next}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
				)
			});
			let error = result.unwrap_err();
			assert!(error.to_string().contains("5-redirect limit"));
			assert_eq!(requests, MAX_IDL_REDIRECTS + 1);
		}
	}

	#[test]
	fn rejects_missing_and_malformed_redirect_locations() {
		for header in [
			"",
			"Location: /idl/é\r\n",
			"Location: http://[invalid/?secret=hidden\r\n",
		] {
			let (result, requests) = fetch_http_responses(move |_, _, _| {
				format!(
					"HTTP/1.1 302 Redirect\r\n{header}Content-Length: 0\r\nConnection: close\r\n\r\n"
				)
			});
			let error = result.unwrap_err();
			assert!(error.to_string().contains("Location"));
			assert!(!error.to_string().contains("hidden"));
			assert_eq!(requests, 1);
		}
	}

	#[test]
	fn rejects_redirect_origin_changes_and_credentials() {
		for (source, location) in [
			("https://example.com/idl", "http://example.com/idl"),
			("https://example.com/idl", "https://127.0.0.1/idl"),
			("https://example.com/idl", "https://localhost/idl"),
			("https://example.com/idl", "https://[::1]/idl"),
			("https://example.com/idl", "https://10.0.0.1/idl"),
			("https://example.com/idl", "https://192.168.1.1/idl"),
			("https://example.com/idl", "https://169.254.169.254/idl"),
			("https://example.com/idl", "//other.example/idl"),
			("https://example.com/idl", "https://example.com:444/idl"),
			(
				"https://example.com/idl",
				"https://user:hidden@example.com/idl?secret=hidden",
			),
			("https://example.com/idl", "https://:hidden@example.com/idl"),
			("http://localhost/idl", "https://example.com/idl"),
			("http://localhost/idl", "http://127.0.0.1/idl"),
			("https://127.0.0.1/idl", "https://example.com/idl"),
			("https://example.com/idl", "file:///idl.json"),
		] {
			let current = url::Url::parse(source).unwrap_or_else(|error| panic!("source: {error}"));
			let error = resolve_idl_redirect(&current, location).unwrap_err();
			assert!(error.to_string().contains("original origin"));
			assert!(!error.to_string().contains("hidden"));
		}
	}

	#[test]
	fn reads_idl_bodies_from_http_sources() {
		let body = r#"{"kind":"rootNode","standard":"codama"}"#;
		let (result, requests) = fetch_http_responses(move |_, _, _| {
			format!(
				"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
				body.len()
			)
		});
		assert_eq!(result.unwrap(), body.as_bytes());
		assert_eq!(requests, 1);
	}

	#[test]
	fn reports_io_failures_from_idl_readers() {
		struct Broken;

		impl std::io::Read for Broken {
			fn read(&mut self, _buffer: &mut [u8]) -> std::io::Result<usize> {
				Err(std::io::Error::other("cable unplugged"))
			}
		}

		let error = read_bounded_reader(Broken)
			.err()
			.expect("io failures must surface");
		assert!(error.to_string().contains("could not read the IDL"));
	}

	#[test]
	fn passes_loose_codama_documents_through() {
		// The document carries the Codama standard marker even though it is too
		// loose to parse as a root node, so no converter runs.
		let bytes = br#"{"kind":"rootNode","standard":"codama"}"#;
		let normalized = normalize_to_codama(bytes, "must-not-run").expect("passthrough");
		assert_eq!(
			normalized.get("standard").and_then(Value::as_str),
			Some("codama")
		);
	}

	#[test]
	fn selects_exactly_one_idl_source() {
		let file = ImportSource::select(
			Some(PathBuf::from("./counter.json")),
			None,
			"mainnet-beta",
			"GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS",
		)
		.expect("a file source is enough");
		assert!(matches!(file, ImportSource::File(_)));

		let url = ImportSource::select(
			None,
			Some("https://example.com/counter.json".to_string()),
			"mainnet-beta",
			"GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS",
		)
		.expect("a url source is enough");
		assert!(matches!(url, ImportSource::Url(_)));

		let cluster = ImportSource::select(
			None,
			None,
			"mainnet-beta",
			"GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS",
		)
		.expect("without either, the cluster metadata is the source");
		assert!(matches!(cluster, ImportSource::Cluster { .. }));

		let error = ImportSource::select(
			Some(PathBuf::from("./counter.json")),
			Some("https://example.com/counter.json".to_string()),
			"mainnet-beta",
			"GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS",
		)
		.err()
		.expect("naming two sources must be rejected");
		assert!(error.to_string().contains("cannot be used together"));
	}

	#[test]
	fn describes_scratch_errors_with_their_context() {
		let read = scratch_read_error(std::io::Error::other("broken"));
		assert!(read.to_string().contains("<temp>"));

		let write = scratch_write_error(PathBuf::from("/tmp/scratch/idl.json"))(
			std::io::Error::other("full"),
		);
		assert!(write.to_string().contains("idl.json"));
	}

	/// Writes an executable stand-in for `npx` that ignores its arguments and
	/// prints `output`.
	#[cfg(unix)]
	fn fake_executable(dir: &Path, name: &str, output: &str) -> PathBuf {
		fake_script(dir, name, &["printf '", output, "'"].concat())
	}

	/// Writes an executable stand-in for `npx` running an arbitrary shell body.
	#[cfg(unix)]
	fn fake_script(dir: &Path, name: &str, body: &str) -> PathBuf {
		let path = dir.join(name);
		crate::test_support::write_executable(&path, &format!("#!/bin/sh\n{body}\n")).unwrap();
		path
	}

	fn codama_root_json() -> String {
		serde_json::json!({
			"kind": "rootNode",
			"standard": "codama",
			"version": "1.0.0",
			"program": {
				"kind": "programNode",
				"name": "counter",
				"publicKey": "GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS",
				"version": "0.0.0"
			}
		})
		.to_string()
	}

	#[cfg(unix)]
	#[test]
	fn converts_anchor_idls_with_the_configured_converter() {
		let anchor_idl = br#"{"name":"counter","version":"0.1.0","instructions":[]}"#;
		let temp = tempfile::TempDir::new().expect("temp");
		// The `node` file stem takes the direct-node invocation path; any other
		// name goes through `npx -y -p <package> node`.
		let npx = fake_executable(temp.path(), "node", &codama_root_json());
		let normalized =
			normalize_to_codama(anchor_idl, &npx.to_string_lossy()).expect("conversion");
		assert!(normalized.get("program").is_some());

		let temp = tempfile::TempDir::new().expect("temp");
		let npx = fake_executable(temp.path(), "fake-npx", &codama_root_json());
		let normalized =
			normalize_to_codama(anchor_idl, &npx.to_string_lossy()).expect("conversion");
		assert!(normalized.get("program").is_some());
	}

	#[cfg(unix)]
	#[test]
	fn reports_anchor_converter_failures() {
		let anchor_idl = br#"{"name":"counter","version":"0.1.0","instructions":[]}"#;
		let temp = tempfile::TempDir::new().expect("temp");
		let npx = fake_script(
			temp.path(),
			"fake-npx",
			"echo 'converter exploded' >&2; exit 3",
		);

		let error = normalize_to_codama(anchor_idl, &npx.to_string_lossy())
			.err()
			.expect("a failing converter must be reported");
		assert!(error.to_string().contains("failed with status 3"));
		assert!(error.to_string().contains("converter exploded"));

		// A converter that exits successfully without a Codama root is a parse
		// failure.
		let npx = fake_script(temp.path(), "fake-npx-quiet", "printf 'not json at all'");
		let error = normalize_to_codama(anchor_idl, &npx.to_string_lossy())
			.err()
			.expect("non-JSON converter output must be reported");
		assert!(error.to_string().contains("invalid Codama root"));
	}

	#[test]
	fn reports_missing_converters() {
		let anchor_idl = br#"{"name":"counter","version":"0.1.0","instructions":[]}"#;
		let error = normalize_to_codama(anchor_idl, "./definitely-not-installed")
			.err()
			.expect("a missing converter must be reported");
		assert!(error.to_string().contains("Failed to run"));
	}

	#[test]
	fn fetches_cluster_idls_natively_over_json_rpc() {
		use std::io::BufRead as _;
		use std::io::BufReader;
		use std::io::Write as _;
		use std::net::TcpListener;
		use std::str::FromStr as _;

		use base64::Engine as _;

		let program_id = "GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS";
		let prog_addr = solana_address::Address::from_str(program_id).expect("address");
		let root = codama_root_json();
		let compressed = crate::verify_anchor::compress_zlib(root.as_bytes());
		let mut acc = vec![0u8; crate::verify_anchor::PMP_HEADER_BYTES + compressed.len()];
		acc[0] = 2;
		acc[1..33].copy_from_slice(prog_addr.as_ref());
		acc[65] = 1;
		acc[66] = 1;
		acc[67..83].copy_from_slice(&crate::verify_anchor::PMP_IDL_SEED);
		acc[83] = 1;
		acc[84] = 2;
		acc[85] = 1;
		acc[86] = 0;
		acc[87..91].copy_from_slice(&(compressed.len() as u32).to_le_bytes());
		acc[crate::verify_anchor::PMP_HEADER_BYTES..].copy_from_slice(&compressed);

		let body = serde_json::json!({
			"jsonrpc": "2.0",
			"id": 1,
			"result": {
				"context": { "slot": 1 },
				"value": {
					"lamports": 1_000_000,
					"owner": crate::verify_anchor::PMP_PROGRAM_ID,
					"executable": false,
					"data": [base64::engine::general_purpose::STANDARD.encode(&acc), "base64"]
				}
			}
		})
		.to_string();

		let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
		let url = format!("http://{}", listener.local_addr().expect("addr"));
		let server = std::thread::spawn(move || {
			let (mut stream, _) = listener.accept().expect("accept");
			let mut reader = BufReader::new(stream.try_clone().expect("clone"));
			let mut line = String::new();
			loop {
				line.clear();
				let _ = reader.read_line(&mut line);
				if line.trim().is_empty() {
					break;
				}
			}
			let reply = format!(
				"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \
				 {}\r\nConnection: close\r\n\r\n{body}",
				body.len()
			);
			stream.write_all(reply.as_bytes()).expect("write");
		});

		let bytes = fetch_idl(&ImportSource::Cluster {
			cluster: url,
			program_id: program_id.to_owned(),
		})
		.expect("native PMP RPC fetch succeeds");
		let value = serde_json::from_slice::<Value>(&bytes).expect("json");
		assert_eq!(value.get("kind").and_then(Value::as_str), Some("rootNode"));
		server.join().expect("join server");
	}
}
