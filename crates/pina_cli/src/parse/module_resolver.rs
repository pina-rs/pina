//! Module resolution for multi-file Pina programs.
//!
//! Follows `mod` declarations from `src/lib.rs` to discover all source files
//! in a program crate, parsing each into a `syn::File`.

use std::path::Path;
use std::path::PathBuf;

use crate::error::IdlError;

/// A resolved source file with its parsed AST.
pub struct ResolvedFile {
	/// Path to the source file (relative or absolute).
	pub path: PathBuf,
	/// Parsed AST.
	pub file: syn::File,
}

impl std::fmt::Debug for ResolvedFile {
	fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		formatter
			.debug_struct("ResolvedFile")
			.field("path", &self.path)
			.field("items", &self.file.items.len())
			.finish()
	}
}

#[derive(Debug)]
struct PendingModule {
	path: PathBuf,
	child_base_dir: PathBuf,
	module_prefix: String,
}

/// Resolve all source files in a crate starting from `lib.rs`.
///
/// Follows sibling modules for each discovery depth deterministically to
/// discover nested `mod` declarations. Each file is read once, and I/O or
/// parse failures are surfaced as `IdlError`s.
pub fn resolve_crate(src_dir: &Path, lib_path: &Path) -> Result<Vec<ResolvedFile>, IdlError> {
	let source = std::fs::read_to_string(lib_path).map_err(|e| IdlError::io(lib_path, e))?;
	let file = syn::parse_file(&source).map_err(|e| IdlError::parse(lib_path, &e))?;

	let mut seen = vec![lib_path.to_path_buf()];
	let mut files = vec![ResolvedFile {
		path: lib_path.to_path_buf(),
		file,
	}];
	let mut module_prefixes = vec![String::new()];
	let mut pending = discover_module_paths(src_dir, "", &files[0].file, &mut seen)?;

	while !pending.is_empty() {
		let mut next_pending = Vec::new();

		for module in pending {
			let source =
				std::fs::read_to_string(&module.path).map_err(|e| IdlError::io(&module.path, e))?;
			let file = syn::parse_file(&source).map_err(|e| IdlError::parse(&module.path, &e))?;
			next_pending.extend(discover_module_paths(
				&module.child_base_dir,
				&module.module_prefix,
				&file,
				&mut seen,
			)?);
			files.push(ResolvedFile {
				path: module.path,
				file,
			});
			module_prefixes.push(module.module_prefix);
		}

		pending = next_pending;
	}

	// A schema capacity may be a named `const` rather than a literal. The CLI
	// reads the same source the macros expand, so the constants are resolved
	// here, once, and every extractor downstream sees the numbers it already
	// understands.
	let consts = pina_abi::SchemaConsts::from_module_files(
		&files
			.iter()
			.zip(&module_prefixes)
			.map(|(resolved, prefix)| (prefix.as_str(), &resolved.file))
			.collect::<Vec<_>>(),
	);
	for (resolved, prefix) in files.iter_mut().zip(&module_prefixes) {
		consts.normalize_file_in_module(&mut resolved.file, prefix);
	}

	Ok(files)
}

/// Discover file-based `mod` declarations in a parsed file.
fn discover_module_paths(
	base_dir: &Path,
	parent_prefix: &str,
	file: &syn::File,
	seen: &mut Vec<PathBuf>,
) -> Result<Vec<PendingModule>, IdlError> {
	let mut modules = Vec::new();

	for item in &file.items {
		let syn::Item::Mod(item_mod) = item else {
			continue;
		};

		// Inline modules are already in the parent file's AST.
		if item_mod.content.is_some() || super::pod_enum::is_cfg_test(&item_mod.attrs) {
			continue;
		}

		let mod_name = item_mod.ident.to_string();
		let explicit_path = module_path_attribute(item_mod)?;
		let candidates = explicit_path.as_ref().map_or_else(
			|| {
				vec![
					base_dir.join(format!("{mod_name}.rs")),
					base_dir.join(&mod_name).join("mod.rs"),
				]
			},
			|path| vec![base_dir.join(path)],
		);

		let existing_candidates = candidates
			.iter()
			.filter(|path| path.is_file())
			.collect::<Vec<_>>();
		let Some(mod_path) = existing_candidates.first().copied() else {
			if is_cfg_gated(item_mod) {
				continue;
			}

			let missing_path = candidates
				.first()
				.cloned()
				.unwrap_or_else(|| base_dir.join(format!("{mod_name}.rs")));
			return Err(IdlError::io(
				missing_path,
				std::io::Error::new(
					std::io::ErrorKind::NotFound,
					format!("module `{mod_name}` has no source file"),
				),
			));
		};
		if explicit_path.is_none() && existing_candidates.len() > 1 {
			return Err(IdlError::Other(format!(
				"Module `{mod_name}` is ambiguous; both {} and {} exist",
				existing_candidates[0].display(),
				existing_candidates[1].display(),
			)));
		}

		if seen.contains(mod_path) {
			continue;
		}

		seen.push(mod_path.clone());

		let child_base_dir = if mod_path.file_name().is_some_and(|name| name == "mod.rs") {
			mod_path.parent().unwrap_or(base_dir).to_path_buf()
		} else {
			mod_path.with_extension("")
		};

		modules.push(PendingModule {
			path: mod_path.clone(),
			child_base_dir,
			module_prefix: format!("{parent_prefix}{mod_name}::"),
		});
	}

	Ok(modules)
}

fn is_cfg_gated(item_mod: &syn::ItemMod) -> bool {
	item_mod
		.attrs
		.iter()
		.any(|attr| attr.path().is_ident("cfg"))
}

fn module_path_attribute(item_mod: &syn::ItemMod) -> Result<Option<PathBuf>, IdlError> {
	let Some(attr) = item_mod
		.attrs
		.iter()
		.find(|attr| attr.path().is_ident("path"))
	else {
		return Ok(None);
	};

	let syn::Meta::NameValue(name_value) = &attr.meta else {
		return Err(IdlError::Other(format!(
			"Module `{}` has an invalid `#[path]` attribute",
			item_mod.ident
		)));
	};
	let syn::Expr::Lit(syn::ExprLit {
		lit: syn::Lit::Str(path),
		..
	}) = &name_value.value
	else {
		return Err(IdlError::Other(format!(
			"Module `{}` has a non-string `#[path]` attribute",
			item_mod.ident
		)));
	};

	Ok(Some(PathBuf::from(path.value())))
}

#[cfg(test)]
mod tests {
	use std::fs;

	use super::*;

	#[test]
	fn resolves_single_file_crate() {
		let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("tempdir: {e}"));
		let src = dir.path().join("src");
		fs::create_dir_all(&src).unwrap_or_else(|e| panic!("mkdir: {e}"));
		fs::write(src.join("lib.rs"), "pub fn hello() {}").unwrap_or_else(|e| panic!("write: {e}"));

		let files =
			resolve_crate(&src, &src.join("lib.rs")).unwrap_or_else(|e| panic!("resolve: {e}"));
		assert_eq!(files.len(), 1);
	}

	#[test]
	fn resolves_child_module_file() {
		let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("tempdir: {e}"));
		let src = dir.path().join("src");
		fs::create_dir_all(&src).unwrap_or_else(|e| panic!("mkdir: {e}"));
		fs::write(src.join("lib.rs"), "mod state;\npub fn hello() {}")
			.unwrap_or_else(|e| panic!("write: {e}"));
		fs::write(src.join("state.rs"), "pub struct MyState {}")
			.unwrap_or_else(|e| panic!("write: {e}"));

		let files =
			resolve_crate(&src, &src.join("lib.rs")).unwrap_or_else(|e| panic!("resolve: {e}"));
		assert_eq!(files.len(), 2);
		assert!(files.iter().any(|f| f.path.ends_with("state.rs")));
	}

	#[test]
	fn resolves_mod_rs_style() {
		let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("tempdir: {e}"));
		let src = dir.path().join("src");
		let instructions_dir = src.join("instructions");
		fs::create_dir_all(&instructions_dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
		fs::write(src.join("lib.rs"), "mod instructions;\npub fn hello() {}")
			.unwrap_or_else(|e| panic!("write: {e}"));
		fs::write(
			instructions_dir.join("mod.rs"),
			"pub struct MyInstruction {}",
		)
		.unwrap_or_else(|e| panic!("write: {e}"));

		let files =
			resolve_crate(&src, &src.join("lib.rs")).unwrap_or_else(|e| panic!("resolve: {e}"));
		assert_eq!(files.len(), 2);
		assert!(files.iter().any(|f| f.path.ends_with("mod.rs")));
	}

	#[test]
	fn rejects_ambiguous_implicit_module_files() {
		let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("tempdir: {e}"));
		let src = dir.path().join("src");
		let state_dir = src.join("state");
		fs::create_dir_all(&state_dir).unwrap_or_else(|e| panic!("mkdir: {e}"));
		fs::write(src.join("lib.rs"), "mod state;").unwrap_or_else(|e| panic!("write: {e}"));
		fs::write(src.join("state.rs"), "pub struct FlatState;")
			.unwrap_or_else(|e| panic!("write: {e}"));
		fs::write(state_dir.join("mod.rs"), "pub struct NestedState;")
			.unwrap_or_else(|e| panic!("write: {e}"));

		let error = resolve_crate(&src, &src.join("lib.rs"))
			.expect_err("ambiguous implicit module files must fail");
		let message = error.to_string().replace('\\', "/");
		assert!(message.contains("Module `state` is ambiguous"));
		assert!(message.contains("state.rs"));
		assert!(message.contains("state/mod.rs"));
	}

	#[test]
	fn rejects_missing_unconditional_modules() {
		let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("tempdir: {e}"));
		let src = dir.path().join("src");
		fs::create_dir_all(&src).unwrap_or_else(|e| panic!("mkdir: {e}"));
		// References a module that doesn't exist on disk.
		fs::write(src.join("lib.rs"), "mod nonexistent;\npub fn hello() {}")
			.unwrap_or_else(|e| panic!("write: {e}"));

		let error = resolve_crate(&src, &src.join("lib.rs"))
			.expect_err("missing unconditional modules must fail");
		assert!(matches!(error, IdlError::Io { .. }));
		assert!(error.to_string().contains("nonexistent.rs"));
	}

	#[test]
	fn skips_missing_cfg_gated_modules() {
		let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("tempdir: {e}"));
		let src = dir.path().join("src");
		fs::create_dir_all(&src).unwrap_or_else(|e| panic!("mkdir: {e}"));
		fs::write(
			src.join("lib.rs"),
			"#[cfg(feature = \"client\")]\nmod client;\n\
			 #[cfg(test)]\nmod tests;\n\
			 mod types;\n\
			 pub fn hello() {}",
		)
		.unwrap_or_else(|e| panic!("write: {e}"));
		assert!(fs::write(src.join("tests.rs"), "#[pod]\npub struct Dup { pub x: u8 }").is_ok());
		assert!(
			fs::write(
				src.join("types.rs"),
				"#[pod]\npub struct Dup { pub x: u16 }"
			)
			.is_ok()
		);

		let files =
			resolve_crate(&src, &src.join("lib.rs")).unwrap_or_else(|e| panic!("resolve: {e}"));
		assert_eq!(files.len(), 2);
		assert!(
			files
				.iter()
				.all(|resolved| !resolved.path.ends_with("tests.rs")),
			"#[cfg(test)] external modules must be skipped"
		);
		assert!(
			files
				.iter()
				.any(|resolved| resolved.path.ends_with("types.rs")),
			"production external modules must still be resolved"
		);
	}

	#[test]
	fn resolves_explicit_path_module() {
		let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("tempdir: {e}"));
		let src = dir.path().join("src");
		let generated = src.join("generated");
		fs::create_dir_all(&generated).unwrap_or_else(|e| panic!("mkdir: {e}"));
		fs::write(
			src.join("lib.rs"),
			"#[path = \"generated/state.rs\"]\nmod state;",
		)
		.unwrap_or_else(|e| panic!("write: {e}"));
		fs::write(generated.join("state.rs"), "pub struct State;")
			.unwrap_or_else(|e| panic!("write: {e}"));

		let files =
			resolve_crate(&src, &src.join("lib.rs")).unwrap_or_else(|e| panic!("resolve: {e}"));
		assert_eq!(files.len(), 2);
		assert!(
			files
				.iter()
				.any(|file| file.path.ends_with("generated/state.rs"))
		);
	}

	#[test]
	fn rejects_malformed_path_attribute() {
		let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("tempdir: {e}"));
		let src = dir.path().join("src");
		fs::create_dir_all(&src).unwrap_or_else(|e| panic!("mkdir: {e}"));
		fs::write(src.join("lib.rs"), "#[path(\"state.rs\")] mod state;")
			.unwrap_or_else(|e| panic!("write: {e}"));

		let error = resolve_crate(&src, &src.join("lib.rs"))
			.expect_err("malformed path attributes must fail");
		assert!(error.to_string().contains("invalid `#[path]`"));
	}

	#[test]
	fn rejects_non_string_path_attribute() {
		let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("tempdir: {e}"));
		let src = dir.path().join("src");
		fs::create_dir_all(&src).unwrap_or_else(|e| panic!("mkdir: {e}"));
		fs::write(src.join("lib.rs"), "#[path = 7] mod state;")
			.unwrap_or_else(|e| panic!("write: {e}"));

		let error = resolve_crate(&src, &src.join("lib.rs"))
			.expect_err("non-string path attributes must fail");
		assert!(error.to_string().contains("non-string `#[path]`"));
	}

	#[test]
	fn rejects_malformed_path_attribute_in_child_module() {
		let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("tempdir: {e}"));
		let src = dir.path().join("src");
		fs::create_dir_all(&src).unwrap_or_else(|e| panic!("mkdir: {e}"));
		fs::write(src.join("lib.rs"), "mod state;").unwrap_or_else(|e| panic!("write: {e}"));
		fs::write(src.join("state.rs"), "#[path(\"nested.rs\")] mod nested;")
			.unwrap_or_else(|e| panic!("write: {e}"));

		let error = resolve_crate(&src, &src.join("lib.rs"))
			.expect_err("malformed nested path attributes must fail");
		assert!(error.to_string().contains("invalid `#[path]`"));
	}

	#[test]
	fn skips_inline_modules() {
		let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("tempdir: {e}"));
		let src = dir.path().join("src");
		fs::create_dir_all(&src).unwrap_or_else(|e| panic!("mkdir: {e}"));
		fs::write(
			src.join("lib.rs"),
			"mod inline { pub fn foo() {} }\npub fn hello() {}",
		)
		.unwrap_or_else(|e| panic!("write: {e}"));

		let files =
			resolve_crate(&src, &src.join("lib.rs")).unwrap_or_else(|e| panic!("resolve: {e}"));
		assert_eq!(files.len(), 1); // Only lib.rs, inline module is part of it.
	}

	/// Render the first resolved struct's fields, for capacity assertions.
	fn fields_of(files: &[ResolvedFile]) -> String {
		files[0]
			.file
			.items
			.iter()
			.find_map(|item| {
				match item {
					syn::Item::Struct(item) => {
						Some(quote::ToTokens::to_token_stream(&item.fields).to_string())
					}
					_ => None,
				}
			})
			.expect("the test source declares a struct")
	}

	#[test]
	fn resolves_named_capacities_to_their_values() {
		let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("tempdir: {e}"));
		let src = dir.path().join("src");
		fs::create_dir_all(&src).unwrap_or_else(|e| panic!("mkdir: {e}"));
		let source = "const MAX_MEMBERS: usize = 24;\n\npub struct Roster {\n\tpub bump: \
		              u8,\n\tpub members: Vec<Address, MAX_MEMBERS>,\n\tpub width: [u8; \
		              MAX_MEMBERS],\n}";
		fs::write(src.join("lib.rs"), source).unwrap_or_else(|e| panic!("write: {e}"));

		let files =
			resolve_crate(&src, &src.join("lib.rs")).unwrap_or_else(|e| panic!("resolve: {e}"));
		let fields = fields_of(&files);

		assert!(
			!fields.contains("MAX_MEMBERS"),
			"every capacity should resolve to its value: {fields}"
		);
		assert!(
			fields.contains("24"),
			"the resolved capacity should appear: {fields}"
		);
		assert!(
			fields.contains("Address"),
			"the element type must survive: {fields}"
		);
	}

	#[test]
	fn leaves_an_unknown_capacity_for_the_grammar_to_reject() {
		let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("tempdir: {e}"));
		let src = dir.path().join("src");
		fs::create_dir_all(&src).unwrap_or_else(|e| panic!("mkdir: {e}"));
		let source =
			"pub struct Roster {\n\tpub bump: u8,\n\tpub members: Vec<Address, MISSING>,\n}";
		fs::write(src.join("lib.rs"), source).unwrap_or_else(|e| panic!("write: {e}"));

		let files =
			resolve_crate(&src, &src.join("lib.rs")).unwrap_or_else(|e| panic!("resolve: {e}"));
		let fields = fields_of(&files);

		assert!(
			fields.contains("MISSING"),
			"an unresolvable capacity must stay for the grammar to name: {fields}"
		);
	}

	#[test]
	fn resolved_file_debug_formats_path_and_item_count() {
		let file = syn::parse_str::<syn::File>("pub struct Counter;").expect("parse");
		let resolved = ResolvedFile {
			path: PathBuf::from("src/lib.rs"),
			file,
		};
		let formatted = format!("{resolved:?}");

		assert!(formatted.contains("ResolvedFile"));
		assert!(formatted.contains("src/lib.rs"));
		assert!(formatted.contains("items: 1"));
	}

	#[test]
	fn resolves_same_named_constants_in_separate_module_files() {
		let dir = tempfile::tempdir().expect("tempdir");
		let src = dir.path().join("src");
		fs::create_dir_all(&src).expect("mkdir");
		fs::write(
			src.join("lib.rs"),
			"mod alpha;\nmod beta;\npub struct Split {\n\tpub a: [u8; alpha::MAX],\n\tpub b: [u8; beta::MAX],\n}\n",
		)
		.expect("write lib.rs");
		fs::write(src.join("alpha.rs"), "pub const MAX: usize = 4;\n").expect("write alpha.rs");
		fs::write(src.join("beta.rs"), "pub const MAX: usize = 8;\n").expect("write beta.rs");

		let files = resolve_crate(&src, &src.join("lib.rs")).expect("resolve crate");
		let fields = fields_of(&files);
		assert!(
			fields.contains("[u8 ; 4]"),
			"expected alpha::MAX=4: {fields}"
		);
		assert!(
			fields.contains("[u8 ; 8]"),
			"expected beta::MAX=8: {fields}"
		);
	}
}
