//! <!-- {=cratePinaCpiRendererOverview|trim|linePrefix:"//! ":true} -->
//! `pina_cpi_renderer` renders standalone, `no_std`, allocation-free Pina CPI client crates from Codama JSON IDLs. Each generated crate exposes typed account structs, instruction builders with `.invoke()` and `.invoke_signed()`, and checked account decoders so on-chain programs can compose without pulling in each other's full dependency graphs.<!-- {/cratePinaCpiRendererOverview} -->
//!
//! Point the renderer at a Codama root node — the output of `@codama/nodes-from-anchor`
//! for Anchor IDLs, or `pina generate` / `pina idl` for Pina programs.
//!
//! Program-ID placeholder optional accounts and runtime-selected signers are
//! represented directly in the generated API. The renderer refuses rather
//! than guess for omitted optional accounts, optional arguments,
//! omitted arguments outside the discriminator prefix, non-little-endian
//! numbers, and unsupported argument or discriminator types,
//! with errors naming the exact node.
//! Accounts the IDL derives from PDA seeds stay ordinary builder fields — at
//! CPI time the caller passes the derived account explicitly anyway, because
//! the runtime resolves CPI accounts against the executing program's own
//! account list.
//!
//! # Examples
//!
//! ```no_run
//! use std::path::Path;
//!
//! use pina_cpi_renderer::RenderConfig;
//! use pina_cpi_renderer::render_idl_file;
//!
//! render_idl_file(
//! 	Path::new("codama/idls/vesting_program.json"),
//! 	Path::new("clients/vesting_program_cpi"),
//! 	&RenderConfig::default(),
//! )
//! .unwrap_or_else(|error| panic!("render failed: {error}"));
//! ```

#![allow(missing_docs)]
use std::collections::BTreeMap;
use std::fs;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;

use cap_std::fs::Dir;
use codama_nodes::ProgramNode;
use codama_nodes::RootNode;
pub use error::RenderError;
pub use error::Result;
use render::accounts::plan_account;
use render::accounts::render_accounts_mod;
use render::accounts::render_planned_account;
use render::helpers::GENERATED_HEADER;
use render::helpers::canonical_pubkey;
use render::helpers::page;
use render::helpers::program_id_const_name;
use render::helpers::rust_string_literal;
use render::helpers::snake;
use render::instructions::render_instruction_page;
use render::instructions::render_instructions_mod;
use render::mods::render_programs_mod;
use render::mods::render_root_mod;
use render::scaffold::ensure_crate_scaffold;
use render::scaffold::open_crate_dir;
use render::scaffold::readme_changed;
use render::scaffold::write_files;
use render::scaffold::write_readme;
use render::types::render_type_page;
use render::types::render_types_mod;
use render::wire::TypeIndex;

mod error;
mod generation_manifest;
mod render;

#[cfg(test)]
mod __tests;

/// How the scaffolded crate's `pina` dependency is declared.
///
/// The two callers need different answers and only one can be right: a
/// workspace member inherits the workspace dependency, while a standalone
/// crate generated from a foreign IDL has no workspace to inherit from and
/// must pin a published version.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScaffoldDependency {
	/// `pina = { workspace = true }`, for crates inside this workspace.
	#[default]
	Workspace,
	/// `pina = { version = "<major.minor>", default-features = false }`,
	/// pinned to the renderer's own release line, for standalone crates.
	Published,
}

#[derive(Clone, Debug)]
pub struct RenderConfig {
	pub delete_folder_before_rendering: bool,
	pub generated_folder: PathBuf,
	/// Package name used for the generated CPI crate.
	///
	/// When set, the scaffold names the crate `<package_name>_cpi` for
	/// underscore-separated names and `<package_name>-cpi` for
	/// hyphen-separated names. When unset, the crate falls back to the
	/// snake-cased IDL program name plus `_cpi`.
	pub package_name: Option<String>,
	pub mode: RenderMode,
	pub scaffold: bool,
	/// How the scaffold declares its `pina` dependency.
	pub scaffold_dependency: ScaffoldDependency,
	/// Skip instructions this renderer cannot express instead of failing.
	///
	/// When false (the default), an unsupported instruction fails the whole
	/// render. When true, the instruction is left out of the generated crate
	/// and its name plus the reason are recorded in `instructions/mod.rs`, so
	/// a reviewer can see exactly what the client does not cover.
	pub skip_unsupported_instructions: bool,
}

impl Default for RenderConfig {
	fn default() -> Self {
		Self {
			delete_folder_before_rendering: true,
			generated_folder: PathBuf::from("src/generated"),
			package_name: None,
			mode: RenderMode::Auto,
			scaffold: true,
			scaffold_dependency: ScaffoldDependency::default(),
			skip_unsupported_instructions: false,
		}
	}
}

/// Controls how a renderer treats the client destination.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RenderMode {
	/// Create an empty destination or update an existing client.
	#[default]
	Auto,
	/// Require an empty or nonexistent destination.
	Create,
	/// Require an existing, nonempty destination.
	Update,
	/// Remove the complete destination before rendering.
	Overwrite,
}

impl RenderMode {
	const fn as_str(self) -> &'static str {
		match self {
			Self::Auto => "automatically generate",
			Self::Create => "create",
			Self::Update => "update",
			Self::Overwrite => "overwrite",
		}
	}
}

pub fn read_root_node(path: &Path) -> Result<RootNode> {
	let idl = fs::read_to_string(path).map_err(|source| read_file_error(path, source))?;
	serde_json::from_str(&idl).map_err(|source| parse_idl_error(path, source))
}

pub fn render_idl_file(path: &Path, crate_dir: &Path, config: &RenderConfig) -> Result<()> {
	let root = read_root_node(path)?;
	render_root_node(&root, crate_dir, config)
}

pub fn render_root_node(root: &RootNode, crate_dir: &Path, config: &RenderConfig) -> Result<()> {
	render_root_node_inner(root, crate_dir, config, None).map(|_| ())
}

/// Renders a CPI crate and its provenance README through the same pinned directory.
///
/// Returns whether the README changed. An unchanged README is left untouched.
///
/// # Errors
///
/// Returns a render error for unsupported IDLs, unsafe output paths, or failed
/// filesystem operations. Existing README links and non-regular files are
/// refused; replacement never follows a README link.
pub fn render_root_node_with_readme(
	root: &RootNode,
	crate_dir: &Path,
	config: &RenderConfig,
	readme: &str,
) -> Result<bool> {
	render_root_node_inner(root, crate_dir, config, Some(readme))
}

fn render_root_node_inner(
	root: &RootNode,
	crate_dir: &Path,
	config: &RenderConfig,
	readme: Option<&str>,
) -> Result<bool> {
	validate_output_path_components(crate_dir)?;
	let mode = resolve_render_mode(crate_dir, config.mode)?;
	let manifest = generation_manifest::GenerationManifest::load(crate_dir);

	if mode == RenderMode::Overwrite {
		remove_tracked_crate(crate_dir, manifest.as_ref())?;
	}

	validate_generated_folder(&config.generated_folder)?;
	let files = render_program_to_files(root, config)?;
	validate_generated_sources(&files)?;
	let crate_handle = open_crate_dir(crate_dir)?;
	let changed = match readme {
		Some(readme) => readme_changed(&crate_handle, crate_dir, readme)?,
		None => false,
	};
	validate_generated_path(&crate_handle, crate_dir, &config.generated_folder)?;
	validate_existing_generated_dir(
		&crate_handle,
		crate_dir,
		&config.generated_folder,
		config.delete_folder_before_rendering,
	)?;

	let mut tracked = std::collections::BTreeSet::new();

	if config.scaffold {
		tracked.extend(ensure_crate_scaffold(
			&crate_handle,
			crate_dir,
			root.program.name.as_ref(),
			config.package_name.as_deref(),
			&config.generated_folder,
			config.scaffold_dependency,
		)?);

		// A scaffold file an earlier render created stays tracked when this
		// render leaves it alone.
		if let Some(previous) = &manifest {
			tracked.extend(
				[Path::new("src/lib.rs"), Path::new("Cargo.toml")]
					.into_iter()
					.filter(|path| previous.tracks_file(crate_dir, path))
					.map(Path::to_path_buf),
			);
		}
	}

	if config.delete_folder_before_rendering {
		match &manifest {
			// Only files the previous render recorded are removed, so a
			// file the developer dropped into the crate survives.
			Some(previous) => previous.remove_under(crate_dir, &config.generated_folder)?,
			// Trees older than tracked manifests keep the historical
			// whole-directory replacement so stale files do not linger.
			None => remove_generated_dir(&crate_handle, crate_dir, &config.generated_folder)?,
		}
	}

	write_files(&crate_handle, crate_dir, &config.generated_folder, &files)?;
	tracked.extend(
		files
			.keys()
			.map(|path| config.generated_folder.join(path))
			.collect::<Vec<_>>(),
	);

	generation_manifest::write(crate_dir, &tracked)?;

	if let Some(readme) = readme.filter(|_| changed) {
		write_readme(&crate_handle, crate_dir, readme)?;
	}

	Ok(changed)
}

fn resolve_render_mode(crate_dir: &Path, requested: RenderMode) -> Result<RenderMode> {
	let metadata = match fs::symlink_metadata(crate_dir) {
		Ok(metadata) => Some(metadata),
		Err(source) if source.kind() == std::io::ErrorKind::NotFound => None,
		Err(source) => return Err(read_file_error(crate_dir, source)),
	};
	let is_empty = match metadata {
		None => true,
		Some(metadata) if metadata.file_type().is_symlink() => {
			return Err(RenderError::UnsafeOutputPath {
				path: crate_dir.to_path_buf(),
				reason: "client destinations cannot be symbolic links".to_string(),
			});
		}
		Some(metadata) if !metadata.is_dir() => {
			return Err(RenderError::UnsafeOutputPath {
				path: crate_dir.to_path_buf(),
				reason: "client destinations must be directories".to_string(),
			});
		}
		Some(_) => {
			fs::read_dir(crate_dir)
				.map_err(|source| read_file_error(crate_dir, source))?
				.next()
				.transpose()
				.map_err(|source| read_file_error(crate_dir, source))?
				.is_none()
		}
	};

	match (requested, is_empty) {
		(RenderMode::Auto, true) => Ok(RenderMode::Create),
		(RenderMode::Auto, false) => Ok(RenderMode::Update),
		(RenderMode::Create, false) => {
			Err(RenderError::InvalidGenerationState {
				path: crate_dir.to_path_buf(),
				mode: requested.as_str(),
				reason: "the destination is not empty",
			})
		}
		(RenderMode::Update, true) => {
			Err(RenderError::InvalidGenerationState {
				path: crate_dir.to_path_buf(),
				mode: requested.as_str(),
				reason: "the destination is empty or does not exist",
			})
		}
		(mode, _) => Ok(mode),
	}
}

/// Remove a crate directory's tracked files for `overwrite`.
///
/// A nonempty destination without a manifest predates tracked cleanup, and
/// removing it wholesale could delete files Pina never wrote, so the render
/// is refused with a remedy instead. The historical guards still apply even
/// though deletion is manifest-bounded: filesystem roots, the working
/// directory, repository trees, and symlinked components are refused.
fn remove_tracked_crate(
	crate_dir: &Path,
	manifest: Option<&generation_manifest::GenerationManifest>,
) -> Result<()> {
	if !crate_dir.exists() {
		return Ok(());
	}

	let Some(tracked) = manifest else {
		return Err(RenderError::InvalidGenerationState {
			path: crate_dir.to_path_buf(),
			mode: "overwrite",
			reason: "the destination predates tracked manifests; remove it by hand, or generate \
				once without `overwrite` to record its files",
		});
	};

	validate_output_path_components(crate_dir)?;

	let absolute =
		fs::canonicalize(crate_dir).map_err(|source| read_file_error(crate_dir, source))?;
	let current_dir =
		std::env::current_dir().map_err(|source| read_file_error(Path::new("."), source))?;
	let current =
		fs::canonicalize(&current_dir).map_err(|source| read_file_error(&current_dir, source))?;

	if absolute.parent().is_none()
		|| current.starts_with(&absolute)
		|| absolute.join(".git").exists()
	{
		return Err(RenderError::UnsafeOutputPath {
			path: absolute,
			reason: "refusing to overwrite a filesystem root or working tree".to_string(),
		});
	}

	validate_ambient_tree_has_no_symlinks(crate_dir)?;
	tracked.remove_under(crate_dir, Path::new(""))
}

fn validate_output_path_components(path: &Path) -> Result<()> {
	let absolute = std::path::absolute(path).map_err(|source| read_file_error(path, source))?;
	let mut current = PathBuf::new();
	let mut depth = 0_usize;

	for component in absolute.components() {
		current.push(component);

		if matches!(component, Component::Prefix(_) | Component::RootDir) {
			continue;
		}

		depth += 1;

		let metadata = match fs::symlink_metadata(&current) {
			Ok(metadata) => metadata,
			Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(()),
			Err(source) => return Err(read_file_error(&current, source)),
		};

		if is_untrusted_link(&metadata, depth == 1) {
			return Err(RenderError::UnsafeOutputPath {
				path: path.to_path_buf(),
				reason: format!(
					"client destinations cannot traverse symbolic link {}",
					current.display()
				),
			});
		}
	}

	Ok(())
}

fn is_link_like(metadata: &fs::Metadata) -> bool {
	#[cfg(windows)]
	{
		use std::os::windows::fs::MetadataExt;

		const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

		metadata.file_type().is_symlink()
			|| metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
	}

	#[cfg(not(windows))]
	metadata.file_type().is_symlink()
}

/// Return whether a link-like path component could redirect a write.
///
/// Every symbolic link and reparse point is untrusted except a system alias: a
/// root-owned link directly below the filesystem root, such as macOS's `/var`
/// and `/tmp` or a merged-`/usr` system's `/bin`. Only root can create or
/// replace an entry there, and no repository or project tree occupies that
/// depth, so the exception cannot admit a project's own links even when the
/// renderer runs as root. Windows reparse points are always untrusted because
/// their owner is not available through the portable metadata API.
fn is_untrusted_link(metadata: &fs::Metadata, top_level: bool) -> bool {
	is_link_like(metadata) && !(top_level && is_owned_by_root(metadata))
}

#[cfg(unix)]
fn is_owned_by_root(metadata: &fs::Metadata) -> bool {
	use std::os::unix::fs::MetadataExt as _;

	metadata.uid() == 0
}

#[cfg(not(unix))]
fn is_owned_by_root(_metadata: &fs::Metadata) -> bool {
	false
}

fn validate_ambient_tree_has_no_symlinks(path: &Path) -> Result<()> {
	for entry in fs::read_dir(path).map_err(|source| read_file_error(path, source))? {
		let entry = entry.map_err(|source| read_file_error(path, source))?;
		let entry_path = entry.path();
		let file_type = entry
			.file_type()
			.map_err(|source| read_file_error(&entry_path, source))?;

		if file_type.is_symlink() {
			return Err(RenderError::UnsafeOutputPath {
				path: entry_path,
				reason: "client destinations cannot contain symbolic links".to_string(),
			});
		}

		if file_type.is_dir() {
			validate_ambient_tree_has_no_symlinks(&entry_path)?;
		}
	}

	Ok(())
}

pub fn render_program(
	program: &ProgramNode,
	crate_dir: &Path,
	config: &RenderConfig,
) -> Result<()> {
	let root = RootNode::new(program.clone());
	render_root_node(&root, crate_dir, config)
}

/// Renders a program into an in-memory file map without touching disk.
pub fn render_program_to_files(
	root: &RootNode,
	config: &RenderConfig,
) -> Result<BTreeMap<PathBuf, String>> {
	let program = &root.program;
	let mut files = BTreeMap::new();
	let mut program_constants = Vec::new();
	for program in std::iter::once(program).chain(root.additional_programs.iter()) {
		let docs = program.docs.iter().cloned().collect::<Vec<_>>().join("\n");
		let public_key = canonical_pubkey(&program.public_key, "program node")?;
		program_constants.push((
			program_id_const_name(program.name.as_ref()),
			rust_string_literal(&public_key),
			docs,
		));
	}

	files.insert(
		PathBuf::from("programs.rs"),
		page(&render_programs_mod(program, &program_constants)),
	);

	// Instruction arguments register the `definedTypes` they reference, so
	// instructions render before the type pages that back them.
	let mut types = TypeIndex::new(&program.defined_types);
	let mut instruction_pages = Vec::new();
	let mut skipped_instructions = Vec::new();
	for instruction in &program.instructions {
		match render_instruction_page(instruction, &mut types) {
			Ok(page) => instruction_pages.push((snake(instruction.name.as_ref()), page)),
			Err(error) if config.skip_unsupported_instructions => {
				skipped_instructions
					.push((instruction.name.as_ref().to_string(), error.to_string()));
			}
			Err(error) => return Err(error),
		}
	}

	// Accounts render after instructions so argument planning has already
	// registered every `definedTypes` name the module needs.
	let mut account_names = Vec::new();
	let mut account_pages = Vec::new();
	for account in &program.accounts {
		let planned = plan_account(account, &mut types)?;
		account_names.push(planned.module.clone());
		account_pages.push((planned.module.clone(), render_planned_account(&planned)));
	}

	let named = types.named().to_vec();
	files.insert(
		PathBuf::from("mod.rs"),
		page(&render_root_mod(
			program,
			!named.is_empty(),
			!account_names.is_empty(),
		)),
	);

	if !program.instructions.is_empty() {
		files.insert(
			PathBuf::from("instructions/mod.rs"),
			page(&render_instructions_mod(
				&instruction_pages
					.iter()
					.map(|(name, _)| name.clone())
					.collect::<Vec<_>>(),
				&skipped_instructions,
			)),
		);

		for (name, content) in &instruction_pages {
			files.insert(
				PathBuf::from(format!("instructions/{name}.rs")),
				page(content),
			);
		}
	}

	if !account_names.is_empty() {
		files.insert(
			PathBuf::from("accounts/mod.rs"),
			page(&render_accounts_mod(&account_names)),
		);
		for (module, content) in &account_pages {
			files.insert(
				PathBuf::from(format!("accounts/{module}.rs")),
				page(content),
			);
		}
	}

	if !named.is_empty() {
		files.insert(
			PathBuf::from("types/mod.rs"),
			page(&render_types_mod(&named)),
		);
		// Only types some instruction or account actually uses get a page, and
		// pages follow the IDL's own `definedTypes` order.
		for defined_type in &program.defined_types {
			if !named.iter().any(|name| name == defined_type.name.as_ref()) {
				continue;
			}
			files.insert(
				PathBuf::from(format!("types/{}.rs", snake(defined_type.name.as_ref()))),
				page(&render_type_page(defined_type, &mut types)?),
			);
		}
	}

	Ok(files)
}

fn validate_generated_folder(generated_folder: &Path) -> Result<()> {
	let mut component_count = 0usize;
	for component in generated_folder.components() {
		component_count += 1;
		if !matches!(component, Component::Normal(_)) {
			return Err(RenderError::UnsafeOutputPath {
				path: generated_folder.to_path_buf(),
				reason: "expected a non-empty relative path without `.` or `..` components"
					.to_string(),
			});
		}
	}

	if component_count < 2 || !generated_folder.starts_with("src") {
		return Err(RenderError::UnsafeOutputPath {
			path: generated_folder.to_path_buf(),
			reason: "expected a non-empty relative path below `src`".to_string(),
		});
	}

	Ok(())
}

fn validate_generated_path(
	crate_dir: &Dir,
	crate_path: &Path,
	generated_folder: &Path,
) -> Result<()> {
	let mut current = PathBuf::new();
	for component in generated_folder.components() {
		current.push(component.as_os_str());
		let metadata = match crate_dir.symlink_metadata(&current) {
			Ok(metadata) => metadata,
			Err(source) if source.kind() == std::io::ErrorKind::NotFound => continue,
			Err(source) => return Err(read_file_error(&crate_path.join(&current), source)),
		};
		if metadata.file_type().is_symlink() {
			return Err(RenderError::UnsafeOutputPath {
				path: crate_path.join(&current),
				reason: "the generated output path must not traverse symlinks".to_string(),
			});
		}
	}

	Ok(())
}

fn validate_generated_sources(files: &BTreeMap<PathBuf, String>) -> Result<()> {
	for (path, source) in files {
		syn::parse_file(source).map_err(|error| {
			RenderError::InvalidGeneratedSource {
				path: path.clone(),
				reason: error.to_string(),
				// The rejected text is kept so a renderer bug is diagnosable
				// from the error alone.
				rejected: Some(source.clone()),
			}
		})?;
	}

	Ok(())
}

fn validate_existing_generated_dir(
	crate_dir: &Dir,
	crate_path: &Path,
	path: &Path,
	require_managed: bool,
) -> Result<()> {
	let display_path = crate_path.join(path);
	let metadata = match crate_dir.symlink_metadata(path) {
		Ok(metadata) => metadata,
		Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(()),
		Err(source) => return Err(read_file_error(&display_path, source)),
	};
	if !metadata.is_dir() {
		return Err(RenderError::UnsafeOutputPath {
			path: display_path,
			reason: "generated output path exists but is not a directory".to_string(),
		});
	}

	validate_tree_has_no_symlinks(crate_dir, crate_path, path)?;

	if require_managed {
		let mut entries = crate_dir
			.read_dir(path)
			.map_err(|source| read_file_error(&display_path, source))?;
		if entries
			.next()
			.transpose()
			.map_err(|source| read_file_error(&display_path, source))?
			.is_some()
		{
			let marker_path = path.join("mod.rs");
			let marker_is_file = crate_dir
				.symlink_metadata(&marker_path)
				.is_ok_and(|metadata| metadata.is_file());
			if !marker_is_file {
				return Err(RenderError::UnsafeOutputPath {
					path: display_path.clone(),
					reason: "refusing to delete a directory not created by this renderer"
						.to_string(),
				});
			}
			let marker = crate_dir
				.read_to_string(&marker_path)
				.map_err(|source| read_file_error(&crate_path.join(&marker_path), source))?;
			if !marker.starts_with(GENERATED_HEADER) {
				return Err(RenderError::UnsafeOutputPath {
					path: display_path,
					reason: "refusing to delete a directory not created by this renderer"
						.to_string(),
				});
			}
		}
	}

	Ok(())
}

fn validate_tree_has_no_symlinks(crate_dir: &Dir, crate_path: &Path, path: &Path) -> Result<()> {
	let display_path = crate_path.join(path);
	for entry in crate_dir
		.read_dir(path)
		.map_err(|source| read_file_error(&display_path, source))?
	{
		let entry = entry.map_err(|source| read_file_error(&display_path, source))?;
		let entry_path = path.join(entry.file_name());
		let entry_display_path = crate_path.join(&entry_path);
		let metadata = crate_dir
			.symlink_metadata(&entry_path)
			.map_err(|source| read_file_error(&entry_display_path, source))?;
		if metadata.file_type().is_symlink() {
			return Err(RenderError::UnsafeOutputPath {
				path: entry_display_path,
				reason: "the generated output directory must not contain symlinks".to_string(),
			});
		}
		if metadata.is_dir() {
			validate_tree_has_no_symlinks(crate_dir, crate_path, &entry_path)?;
		}
	}

	Ok(())
}

fn remove_generated_dir(crate_dir: &Dir, crate_path: &Path, path: &Path) -> Result<()> {
	match crate_dir.symlink_metadata(path) {
		Ok(_) => {
			crate_dir
				.remove_dir_all(path)
				.map_err(|source| write_file_error(&crate_path.join(path), source))
		}
		Err(source) => missing_generated_dir(&crate_path.join(path), source),
	}
}

fn missing_generated_dir(path: &Path, source: std::io::Error) -> Result<()> {
	if source.kind() == std::io::ErrorKind::NotFound {
		Ok(())
	} else {
		Err(read_file_error(path, source))
	}
}

fn read_file_error(path: &Path, source: std::io::Error) -> RenderError {
	RenderError::ReadFile {
		path: path.to_path_buf(),
		source,
	}
}

fn write_file_error(path: &Path, source: std::io::Error) -> RenderError {
	RenderError::WriteFile {
		path: path.to_path_buf(),
		source,
	}
}

fn parse_idl_error(path: &Path, source: serde_json::Error) -> RenderError {
	RenderError::ParseIdl {
		path: path.to_path_buf(),
		source,
	}
}
