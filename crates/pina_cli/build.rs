#![allow(missing_docs)]

use std::fs;
use std::io::Write as _;
use std::path::PathBuf;

use flate2::Compression;
use flate2::write::DeflateEncoder;

const BUNDLED_ASSETS: &[(&str, &str)] = &[
	("skill/SKILL.md", "skill_entry.md.deflate"),
	(
		"skill/references/cli-and-codegen.md",
		"skill_cli-and-codegen.md.deflate",
	),
	(
		"skill/references/migrations.md",
		"skill_migrations.md.deflate",
	),
	(
		"skill/references/program-authoring.md",
		"skill_program-authoring.md.deflate",
	),
	(
		"skill/references/project-setup.md",
		"skill_project-setup.md.deflate",
	),
	("skill/references/testing.md", "skill_testing.md.deflate"),
	("templates/pina-idl.md", "doc_pina-idl.md.deflate"),
	("templates/pina-overview.md", "doc_pina-overview.md.deflate"),
	(
		"templates/pina-validation.md",
		"doc_pina-validation.md.deflate",
	),
];

fn main() {
	let target = std::env::var("TARGET").unwrap_or_else(|error| {
		panic!("Cargo did not define TARGET for the build script: {error}")
	});
	println!("cargo:rustc-env=PINA_BUILD_TARGET={target}");

	let manifest_dir = PathBuf::from(
		std::env::var("CARGO_MANIFEST_DIR")
			.unwrap_or_else(|error| panic!("Cargo did not define CARGO_MANIFEST_DIR: {error}")),
	);
	let out_dir = PathBuf::from(
		std::env::var("OUT_DIR")
			.unwrap_or_else(|error| panic!("Cargo did not define OUT_DIR: {error}")),
	)
	.join("embedded");
	fs::create_dir_all(&out_dir)
		.unwrap_or_else(|error| panic!("failed to create {}: {error}", out_dir.display()));

	for (source_rel, output_name) in BUNDLED_ASSETS {
		println!("cargo:rerun-if-changed={source_rel}");
		let source_path = manifest_dir.join(source_rel);
		let source = fs::read_to_string(&source_path)
			.unwrap_or_else(|error| panic!("failed to read {}: {error}", source_path.display()));
		let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
		encoder
			.write_all(source.as_bytes())
			.unwrap_or_else(|error| panic!("failed to compress {source_rel}: {error}"));
		let compressed = encoder
			.finish()
			.unwrap_or_else(|error| panic!("failed to finish compressing {source_rel}: {error}"));
		let output_path = out_dir.join(output_name);
		fs::write(&output_path, compressed)
			.unwrap_or_else(|error| panic!("failed to write {}: {error}", output_path.display()));
	}
}
