use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::ExitStatus;
use std::process::Stdio;

use atomic_write_file::AtomicWriteFile;
use codama_nodes::RootNode;
use pina_cli_renderer::RenderConfig as CliRenderConfig;
use pina_cli_renderer::RenderMode as CliRenderMode;
use pina_cli_renderer::render_root_node as render_cli_root_node;
use pina_codama_renderer::RenderConfig;
use pina_codama_renderer::RenderMode as RustRenderMode;
use pina_codama_renderer::render_root_node;
use pina_cpi_renderer::RenderConfig as CpiRenderConfig;
use pina_cpi_renderer::RenderMode as CpiRenderMode;
use pina_cpi_renderer::ScaffoldDependency as CpiScaffoldDependency;
use pina_cpi_renderer::render_root_node as render_cpi_root_node;

use crate::compute_units::MeasurementUse;
use crate::compute_units::stale_measurement_warning;
use crate::dart_client::harden_generated_dart_clients;
use crate::dart_client::validate_dart_client_idls;
use crate::dart_client::write_dart_package_barrels;
use crate::error::CodamaError;
use crate::error::IdlError;
use crate::generate_idl_with;
use crate::generation_manifest::FileSnapshot;
use crate::generation_manifest::append_generated_paths;
use crate::js_client::harden_generated_clients;
use crate::npm_isolation::isolate_package_child;
use crate::project::ClientLanguage;
use crate::project::GenerationMode;
use crate::project::Project;

/// The `codama` core package installed for renderers that need only the
/// runtime. Pinned so an offline or sandboxed `npx`/`pnpm dlx` run resolves
/// the same tree as everyone else.
const CODAMA_PACKAGE: &str = "codama@1.11.0";
/// The `@codama/renderers-js` line whose scaffolded clients target
/// `@solana/kit` 8.
const RENDERERS_JS_PACKAGE: &str = "@codama/renderers-js@2.5.0";
/// The `codama-renderers-dart` line matching [`CODAMA_PACKAGE`].
const RENDERERS_DART_PACKAGE: &str = "codama-renderers-dart@0.5.6";
/// The Codama Rust Solana Kit renderer. Absolute pin, same style as the JS
/// renderer line above. Scaffolded crates depend on `solana_kit_core` 0.2.1.
const RENDERERS_RUST_SOLANA_KIT_PACKAGE: &str = "codama-renderers-rust-solana-kit@0.2.1";
/// The minimum `@solana/kit` major the generated TypeScript sources compile
/// against, matching the manifests [`RENDERERS_JS_PACKAGE`] scaffolds.
const MINIMUM_GENERATED_KIT_MAJOR: u16 = 8;
/// The minimum `solana_kit_core` minor the generated rust-kit sources compile
/// against, matching the manifests [`RENDERERS_RUST_SOLANA_KIT_PACKAGE`]
/// scaffolds.
const MINIMUM_GENERATED_KIT_RUST: (u16, u16) = (0, 2);

const CLIENT_RENDER_SCRIPT: &str = r#"
import {
	copyFileSync,
	existsSync,
	lstatSync,
	mkdirSync,
	mkdtempSync,
	readdirSync,
	readFileSync,
	realpathSync,
	rmSync,
	writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { basename, delimiter, dirname, join, relative, sep } from "node:path";
import { pathToFileURL } from "node:url";

// This script arrives on stdin, so bare imports resolve from the working
// directory. `npx -p` and `pnpm dlx` install the pinned packages into a cache
// whose `node_modules/.bin` they prepend to PATH instead, which is where a
// project without a local Codama install finds them.
async function loadPackage(name) {
	try {
		return await import(name);
	} catch (error) {
		if (error?.code !== "ERR_MODULE_NOT_FOUND") {
			throw error;
		}
	}
	for (const binDir of (process.env.PATH ?? "").split(delimiter)) {
		if (basename(binDir) !== ".bin" || basename(dirname(binDir)) !== "node_modules") {
			continue;
		}
		const packageDir = join(dirname(binDir), ...name.split("/"));
		const manifestPath = join(packageDir, "package.json");
		if (!existsSync(manifestPath)) {
			continue;
		}
		const manifest = JSON.parse(readFileSync(manifestPath, "utf8"));
		const entry = exportTarget(manifest.exports?.["."] ?? manifest.exports)
			?? manifest.module
			?? manifest.main
			?? "index.js";
		return await import(pathToFileURL(join(packageDir, entry)).href);
	}
	throw new Error(`cannot resolve the pinned package ${name}; run through npx or pnpm dlx, or install it locally`);
}

function exportTarget(target) {
	if (typeof target === "string") {
		return target;
	}
	if (Array.isArray(target)) {
		for (const candidate of target) {
			const resolved = exportTarget(candidate);
			if (resolved) {
				return resolved;
			}
		}
		return null;
	}
	if (target && typeof target === "object") {
		for (const condition of ["node", "import", "default"]) {
			if (condition in target) {
				const resolved = exportTarget(target[condition]);
				if (resolved) {
					return resolved;
				}
			}
		}
	}
	return null;
}

const { createFromJson, visit } = await loadPackage("codama");

const [renderer, outputRoot, clientRoot, requestedMode, scaffoldValue, ...idlPaths] = process.argv.slice(2);

if (!renderer || !outputRoot || !clientRoot || !requestedMode || !scaffoldValue) {
	throw new Error("missing renderer, output root, client root, mode, or scaffold argument");
}

const scaffold = scaffoldValue === "true";
const names = idlPaths.map((path) => basename(path, ".json")).sort();
// Stage under the resolved temporary directory. macOS hands out a `TMPDIR`
// beneath `/var`, a symbolic link to `/private/var`, and the rust-kit renderer
// refuses to write beneath any symlinked ancestor.
const stagingRoot = mkdtempSync(join(realpathSync(tmpdir()), "pina-clients-"));
const MANIFEST_FILE = ".pina-generated.json";
const manifests = new Map();

try {
	for (const idlPath of idlPaths.sort()) {
		const name = basename(idlPath, ".json");
		const json = sanitizeDocs(readFileSync(idlPath, "utf8"));

		if (renderer === "rust-kit") {
			// Feed sanitized plain JSON into the Kit visitor. Skip createFromJson:
			// it re-expands through whatever `codama` major npx resolved, and the
			// Kit engine only accepts the Codama 1.8 schema family. Prepare also
			// strips Pina account/event struct field defaults the engine rejects.
			const { renderVisitor } = await loadPackage("codama-renderers-rust-solana-kit");
			const root = prepareRustKitRoot(JSON.parse(json));
			visit(root, renderVisitor(join(stagingRoot, name, "src", "generated")));
			continue;
		}

		const codama = createFromJson(json);

		if (renderer === "typescript") {
			const { renderVisitor } = await loadPackage("@codama/renderers-js");
			await codama.accept(renderVisitor(join(stagingRoot, name), {
				formatCode: false,
				deleteFolderBeforeRendering: true,
			}));
			continue;
		}

		if (renderer === "dart") {
			const { renderVisitor } = await loadPackage("codama-renderers-dart");
			visit(codama.getRoot(), renderVisitor(join(stagingRoot, "lib", "src", "generated", name), {
				formatCode: false,
				deleteFolderBeforeRendering: true,
			}));
			continue;
		}

		if (renderer === "cli-ts") {
			const { renderVisitor } = await loadPackage("@pina-rs/codama-renderer-cli");
			const appDir = join(stagingRoot, name);
			const clientDir = join(clientRoot, name);
			const clientImportPath = `../../../../js/${name}/src/generated/index`;
			await codama.accept(renderVisitor(appDir, { language: "typescript", clientImportPath }));
			continue;
		}

		if (renderer === "cli-dart") {
			const { renderVisitor } = await loadPackage("@pina-rs/codama-renderer-cli");
			const clientPackage = dartPackageName(clientRoot);
			await codama.accept(
				renderVisitor(stagingRoot, {
					language: "dart",
					packageName: dartPackageName(outputRoot) === "pina_codama_clients"
						? "pina_cli_apps"
						: dartPackageName(outputRoot),
					clientBarrel: `package:${clientPackage}/${name}.dart`,
				}),
			);
			continue;
		}

		throw new Error(`unknown renderer: ${renderer}`);
	}

	if (renderer === "typescript") {
		for (const name of names) {
			publishTypescript(name);
		}
	} else if (renderer === "rust-kit") {
		for (const name of names) {
			publishRustKit(name);
		}
	} else if (renderer === "cli-ts") {
		for (const name of names) {
			if (requestedMode === "overwrite") {
				refuseUntrackedOverwrite(join(outputRoot, name));
			}
			publishDirectory(
				join(outputRoot, name),
				join(stagingRoot, name),
				join(outputRoot, name),
			);
		}
	} else if (renderer === "cli-dart") {
		publishDartCli();
	} else {
		publishDart();
	}

	writeManifests();
} finally {
	rmSync(stagingRoot, { force: true, recursive: true });
}

// Docs reach generated sources as comment text, which the upstream renderers
// do not escape. A `*/` would close a JSDoc block and a line terminator would
// end a `///` comment, turning the rest of the doc into live code, so every
// doc line is split on line terminators and has its comment closers defused.
function sanitizeDocs(json) {
	return JSON.stringify(JSON.parse(json), (key, value) => {
		if (key !== "docs" || !Array.isArray(value)) {
			return value;
		}
		return value.flatMap((line) =>
			typeof line === "string"
				? line.split(/\r\n|[\r\n\u2028\u2029]/u).map((part) => part.replaceAll("*/", "*\\/"))
				: [line]
		);
	});
}

// Cleanup is bounded by a tracked-files manifest (`.pina-generated.json`)
// at each published root: regeneration removes only the paths a previous run
// recorded, so files the developer added survive. Every mode refuses to
// replace a nonempty directory without a tracking manifest. A committed
// manifest is untrusted input: only plain relative entries are honored, and
// a path whose lookup finds a symbolic link is skipped rather than followed.
function loadTracked(root) {
	const manifestPath = join(root, MANIFEST_FILE);
	if (!existsSync(manifestPath)) {
		return null;
	}
	try {
		const parsed = JSON.parse(readFileSync(manifestPath, "utf8"));
		if (!Array.isArray(parsed?.paths)) {
			return null;
		}
		const tracked = new Set();
		for (const entry of parsed.paths) {
			if (typeof entry === "string" && isTrackedEntry(entry)) {
				tracked.add(entry);
			}
		}
		return tracked;
	} catch {
		return null;
	}
}

function isTrackedEntry(entry) {
	if (!entry || entry.startsWith("/") || entry.startsWith("\\")) {
		return false;
	}
	if (/^[A-Za-z]:[\\/]/.test(entry)) {
		return false;
	}
	// Renders record plain file paths, so `.` is never legitimate: on its own it
	// names the client root, which a removal would then take as a whole. A
	// manifest, this root's or a nested client's, is rewritten rather than
	// removed, so it is never a tracked entry either.
	return !entry.split(/[\\/]/).some((part) =>
		part === ".." || part === "." || part === "" || part === MANIFEST_FILE
	);
}

function record(root, path) {
	if (!manifests.has(root)) {
		manifests.set(root, new Set());
	}
	manifests.get(root).add(relative(root, path).split(sep).join("/"));
}

function writeManifests() {
	for (const [root, paths] of manifests) {
		// The record is cumulative: files an earlier run tracked but this
		// one did not rewrite (a scaffold manifest, another program's
		// entrypoints in a shared CLI package) stay tracked.
		const merged = new Set([...(loadTracked(root) ?? new Set()), ...paths]);
		mkdirSync(root, { recursive: true });
		writeFileSync(
			join(root, MANIFEST_FILE),
			`${JSON.stringify({ paths: [...merged].sort() }, null, 2)}\n`,
			"utf8",
		);
	}
}

function refuseUntrackedOverwrite(directory) {
	if (loadTracked(directory) !== null) {
		return;
	}
	if (!existsSync(directory) || readdirSync(directory).length === 0) {
		return;
	}
	throw new Error(
		`cannot overwrite ${directory}: it was not generated with tracked manifests; move it aside or choose an empty output directory`,
	);
}

// Remove every tracked entry under `scope` inside `root`, pruning
// directories the removals left empty. Returns whether a manifest existed.
function removeTrackedUnder(root, scope) {
	const tracked = loadTracked(root);
	if (tracked === null) {
		return false;
	}
	const prefix = relative(root, scope).split(sep).join("/");

	for (const entry of tracked) {
		if (prefix !== "" && !(entry === prefix || entry.startsWith(`${prefix}/`))) {
			continue;
		}
		const target = join(root, entry);
		let metadata;
		try {
			metadata = lstatSync(target);
		} catch {
			continue;
		}
		// Renders record files only. A directory here comes from a manifest
		// Pina did not write, and removing it would take the files a developer
		// keeps inside it.
		if (metadata.isSymbolicLink() || metadata.isDirectory()) {
			continue;
		}
		rmSync(target, { force: true });
		pruneEmptyParents(root, dirname(target));
	}

	return true;
}

function pruneEmptyParents(root, directory) {
	let current = directory;
	// The `root + sep` prefix keeps a sibling such as `${root}X` from
	// matching, so pruning can never climb past the manifest's own root.
	while (current.startsWith(`${root}${sep}`)) {
		try {
			if (readdirSync(current).length !== 0) {
				return;
			}
			rmSync(current);
		} catch {
			return;
		}
		current = dirname(current);
	}
}

function publishTypescript(name) {
	const destination = join(outputRoot, name);
	const staged = join(stagingRoot, name);
	const mode = resolveMode(destination);

	if (mode === "overwrite") {
		refuseUntrackedOverwrite(destination);
		removeTrackedUnder(destination, destination);
	}

	publishDirectory(
		destination,
		join(staged, "src", "generated"),
		join(destination, "src", "generated"),
	);

	const manifest = join(destination, "package.json");
	if (scaffold && !existsSync(manifest)) {
		mkdirSync(destination, { recursive: true });
		const pkg = JSON.parse(readFileSync(join(staged, "package.json"), "utf8"));
		pkg.type = "module";
		pkg.sideEffects = false;
		pkg.main = "./src/generated/index.ts";
		pkg.exports = {
			".": {
				types: "./src/generated/index.ts",
				default: "./src/generated/index.ts",
			},
			"./*": "./*",
		};
		writeFileSync(manifest, `${JSON.stringify(pkg, null, "\t")}\n`, "utf8");
		record(destination, manifest);
	}
}

function publishRustKit(name) {
	const destination = join(outputRoot, name);
	const staged = join(stagingRoot, name);
	const mode = resolveMode(destination);

	if (mode === "overwrite") {
		refuseUntrackedOverwrite(destination);
		removeTrackedUnder(destination, destination);
	}

	publishDirectory(
		destination,
		join(staged, "src", "generated"),
		join(destination, "src", "generated"),
	);

	if (!scaffold) {
		return;
	}

	// Each scaffold file is written only when it is missing, so recreating a
	// deleted manifest never replaces a crate root the developer has edited.
	const manifest = join(destination, "Cargo.toml");
	if (!existsSync(manifest)) {
		writeFileSync(manifest, rustKitManifest(name), "utf8");
		record(destination, manifest);
	}

	const lib = join(destination, "src", "lib.rs");
	if (!existsSync(lib)) {
		writeFileSync(lib, rustKitLib(), "utf8");
		record(destination, lib);
	}
}

function rustKitManifest(name) {
	const crateName = `${name.replaceAll("_", "-")}-kit-client`;
	return `[package]
name = "${crateName}"
version = "0.0.0"
edition = "2024"
publish = false

[features]
default = []
pda = ["solana_kit_core/crypto"]

[dependencies]
solana_kit_core = { version = "0.2.1", default-features = false }

[workspace]
`;
}

function rustKitLib() {
	return `#![no_std]

extern crate alloc;

pub mod generated;
pub use generated::*;
`;
}

// Strip Pina-only plugins and rewrite instruction discriminators into the
// field form the Kit engine's public Codama frontend accepts. Account and
// event discriminators that encode a numeric constant become base16 bytes.
// Struct field `defaultValue` / `defaultValueStrategy` (Pina omitted
// discriminators and migrationVersion) are dropped: the Kit engine rejects
// record field defaults without an explicit typed contract. Instruction
// argument defaults stay on `instructionArgumentNode`.
function prepareRustKitRoot(root) {
	if (root && typeof root === "object" && root.kind === "rootNode" && root.version !== "1.0.0") {
		root.version = "1.8.0";
	}
	return transformRustKitNode(root, "root");
}

function transformRustKitNode(node, ctx) {
	if (Array.isArray(node)) {
		return node
			.map((item) => transformRustKitNode(item, ctx))
			.filter((item) => item !== undefined);
	}
	if (!node || typeof node !== "object") {
		return node;
	}
	if (node.kind === "pluginNode") {
		return undefined;
	}
	const nextCtx = ["instructionNode", "accountNode", "eventNode"].includes(node.kind)
		? node.kind
		: ctx;
	const out = {};
	for (const [key, value] of Object.entries(node)) {
		if (key === "plugins") {
			continue;
		}
		if (
			node.kind === "structFieldTypeNode"
			&& (key === "defaultValue" || key === "defaultValueStrategy")
		) {
			continue;
		}
		if (key === "discriminators" && Array.isArray(value) && nextCtx === "instructionNode") {
			out[key] = value.map((discriminator) => {
				if (discriminator?.kind === "constantDiscriminatorNode") {
					return {
						kind: "fieldDiscriminatorNode",
						name: "discriminator",
						offset: discriminator.offset ?? 0,
					};
				}
				return transformRustKitNode(discriminator, nextCtx);
			});
			continue;
		}
		if (
			key === "discriminators"
			&& Array.isArray(value)
			&& (nextCtx === "accountNode" || nextCtx === "eventNode")
		) {
			out[key] = value.map((discriminator) =>
				convertNumericAccountDiscriminator(discriminator, nextCtx)
			);
			continue;
		}
		const transformed = transformRustKitNode(value, nextCtx);
		if (transformed !== undefined) {
			out[key] = transformed;
		}
	}
	return out;
}

function convertNumericAccountDiscriminator(discriminator, ctx) {
	const constant = discriminator?.constant;
	const type = constant?.type;
	if (
		discriminator?.kind === "constantDiscriminatorNode"
		&& constant?.kind === "constantValueNode"
		&& type?.kind === "numberTypeNode"
		&& constant.value?.kind === "numberValueNode"
	) {
		const width = { u8: 1, u16: 2, u32: 4 }[type.format];
		if (width) {
			const number = Number(constant.value.number);
			const bytes = Buffer.alloc(width);
			const bigEndian = type.endian === "be";
			if (width === 1) {
				bytes.writeUInt8(number);
			} else if (width === 2) {
				if (bigEndian) {
					bytes.writeUInt16BE(number);
				} else {
					bytes.writeUInt16LE(number);
				}
			} else if (bigEndian) {
				bytes.writeUInt32BE(number);
			} else {
				bytes.writeUInt32LE(number);
			}
			return {
				kind: "constantDiscriminatorNode",
				offset: discriminator.offset ?? 0,
				constant: {
					kind: "constantValueNode",
					type: { kind: "bytesTypeNode" },
					value: {
						kind: "bytesValueNode",
						data: bytes.toString("hex"),
						encoding: "base16",
					},
				},
			};
		}
	}
	return transformRustKitNode(discriminator, ctx);
}

function publishDart() {
	const mode = resolveMode(outputRoot);

	if (mode === "overwrite") {
		refuseUntrackedOverwrite(outputRoot);
		removeTrackedUnder(outputRoot, outputRoot);
	}

	for (const name of names) {
		publishDirectory(
			outputRoot,
			join(stagingRoot, "lib", "src", "generated", name),
			join(outputRoot, "lib", "src", "generated", name),
		);
	}

	const manifest = join(outputRoot, "pubspec.yaml");
	if (scaffold && !existsSync(manifest)) {
		mkdirSync(outputRoot, { recursive: true });
		writeFileSync(manifest, dartManifest(), "utf8");
		record(outputRoot, manifest);
	}
}

function publishDirectory(root, staged, destination) {
	if (!removeTrackedUnder(root, destination)
		&& existsSync(destination)
		&& readdirSync(destination).length !== 0) {
		throw new Error(
			`cannot replace ${destination}: it has no tracked manifest; move it aside or choose an empty output directory`,
		);
	}

	mkdirSync(destination, { recursive: true });
	copyTree(staged, destination, root);
}

function copyTree(staged, destination, root) {
	for (const entry of readdirSync(staged, { withFileTypes: true })) {
		const from = join(staged, entry.name);
		const to = join(destination, entry.name);
		if (entry.isDirectory()) {
			mkdirSync(to, { recursive: true });
			copyTree(from, to, root);
		} else if (entry.isFile()) {
			copyFileSync(from, to);
			record(root, to);
		}
	}
}

function publishDartCli() {
	// The package is shared by every program. Check the selected entrypoints
	// and shared helpers before changing any generated output.
	const filePaths = [
		...names.map((name) => join("bin", `${name}.dart`)),
		...["byte_args", "endpoint_guard", "compute_budget"].flatMap((shared) => [
			join("lib", "src", `${shared}.dart`),
			join("test", `${shared}_test.dart`),
		]),
	];
	const tracked = loadTracked(outputRoot);
	for (const path of filePaths) {
		const destination = join(outputRoot, path);
		if (lstatSync(destination, { throwIfNoEntry: false })
			&& !tracked?.has(path.split(sep).join("/"))) {
			throw new Error(
				`cannot replace untracked file ${destination}; move it aside or choose an empty output directory`,
			);
		}
	}

	for (const name of names) {
		publishDirectory(
			outputRoot,
			join(stagingRoot, "lib", "src", name),
			join(outputRoot, "lib", "src", name),
		);
	}
	for (const path of filePaths) {
		publishFile(
			outputRoot,
			join(stagingRoot, path),
			join(outputRoot, path),
		);
	}

	const manifest = join(outputRoot, "pubspec.yaml");
	if (scaffold && !existsSync(manifest)) {
		mkdirSync(outputRoot, { recursive: true });
		writeFileSync(manifest, dartCliManifest(), "utf8");
		record(outputRoot, manifest);
	}
}

function publishFile(root, staged, destination) {
	mkdirSync(dirname(destination), { recursive: true });
	copyFileSync(staged, destination);
	record(root, destination);
}

function dartCliManifest() {
	const packageName = names.length === 1 ? `${names[0]}_cli` : "pina_cli_apps";
	const clientPackage = dartPackageName(clientRoot);
	const clientPath = relative(outputRoot, clientRoot).split(sep).join("/");
	const executables = names.map((name) => `  ${name.replace(/_/g, "-")}: ${name}`).join("\n");
	return `name: ${packageName}
description: CLI applications generated by Pina from Codama IDLs.
publish_to: none

environment:
  sdk: ">=3.13.0 <4.0.0"

executables:
${executables}

dependencies:
  args: ^2.7.0
  ${clientPackage}:
    path: ${clientPath}
  solana_kit_accounts: ">=0.11.2 <1.0.0"
  solana_kit_address: ">=0.11.2 <1.0.0"
  solana_kit_keys: ">=0.11.2 <1.0.0"
  solana_kit_rpc: ">=0.11.2 <1.0.0"
  solana_kit_transaction_messages: ">=0.11.2 <1.0.0"
  solana_kit_transactions: ">=0.11.2 <1.0.0"

dev_dependencies:
  test: ^1.25.0
`;
}

function dartPackageName(root) {
	const manifest = join(root, "pubspec.yaml");
	if (!existsSync(manifest)) {
		return "pina_codama_clients";
	}
	const match = readFileSync(manifest, "utf8").match(/^name:\s*(\S+)/m);
	return match ? match[1] : "pina_codama_clients";
}

function resolveMode(destination) {
	const empty = !existsSync(destination) || readdirSync(destination).length === 0;

	if (requestedMode === "auto") {
		return empty ? "create" : "update";
	}

	if (requestedMode === "create" && !empty) {
		throw new Error(`cannot create generated client at nonempty destination: ${destination}`);
	}

	if (requestedMode === "update" && empty) {
		throw new Error(`cannot update missing or empty generated client: ${destination}`);
	}

	return requestedMode;
}

function dartManifest() {
	const packageName = names.length === 1
		? `${names[0]}_client`
		: "pina_clients";
	return `name: ${packageName}
description: Generated Dart and Flutter clients for Pina programs.
publish_to: none

environment:
  sdk: ">=3.13.0 <4.0.0"

dependencies:
  meta: ^1.16.0
  solana_kit_accounts: ">=0.11.2 <1.0.0"
  solana_kit_addresses: ">=0.11.2 <1.0.0"
  solana_kit_codecs_core: ">=0.11.2 <1.0.0"
  solana_kit_codecs_data_structures: ">=0.11.2 <1.0.0"
  solana_kit_codecs_numbers: ">=0.11.2 <1.0.0"
  solana_kit_codecs_strings: ">=0.11.2 <1.0.0"
  solana_kit_errors: ">=0.11.2 <1.0.0"
  solana_kit_instructions: ">=0.11.2 <1.0.0"
  solana_kit_rpc_types: ">=0.11.2 <1.0.0"
  solana_kit_transaction_messages: ">=0.11.2 <1.0.0"
`;
}
"#;

/// Options for project-aware client generation.
#[derive(Debug, Clone)]
pub struct ProjectGenerateOptions {
	pub project_dir: PathBuf,
	pub clients: Vec<ClientLanguage>,
	pub output: Option<PathBuf>,
	pub mode: Option<GenerationMode>,
	pub scaffold: Option<bool>,
	pub npx: String,
}

/// One generated client's resolved destination and lifecycle mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedClientTarget {
	pub language: ClientLanguage,
	pub path: PathBuf,
	pub mode: GenerationMode,
}

/// Outputs produced by project-aware client generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectGenerateOutput {
	pub package_name: String,
	pub idl: PathBuf,
	pub clients_dir: PathBuf,
	pub clients: Vec<ClientLanguage>,
	/// The resolved destination and mode of every generated client, in
	/// generation order.
	pub targets: Vec<GeneratedClientTarget>,
}

#[derive(Debug)]
struct GenerationPlan {
	programs: Vec<(String, PathBuf)>,
	override_idl_names: bool,
	/// Maps a program name to the package name its generated CPI crate
	/// should use. Unset entries fall back to the snake-cased IDL name.
	cpi_package_names: BTreeMap<String, String>,
	idls_dir: PathBuf,
	rust_out: PathBuf,
	rust_kit_out: PathBuf,
	cpi_out: PathBuf,
	typescript_out: PathBuf,
	dart_out: PathBuf,
	cli_rust_out: PathBuf,
	cli_ts_out: PathBuf,
	cli_dart_out: PathBuf,
	clients: BTreeSet<ClientLanguage>,
	generation: BTreeMap<ClientLanguage, GenerationSettings>,
	npx: String,
	/// The project directory the workspace root is discovered from. The
	/// discovery spawns `git`, so it runs lazily: a native-renderer run with
	/// `--output` never needs the boundary.
	project_root: PathBuf,
	/// The root configured outputs must stay within, and the boundary the
	/// renderer children's `PATH` is scrubbed against.
	workspace_root: std::cell::OnceCell<PathBuf>,
}

impl GenerationPlan {
	/// The workspace root, discovered on first use.
	fn workspace_root(&self) -> &Path {
		self.workspace_root
			.get_or_init(|| crate::project::generation_containment_root(&self.project_root))
	}
}

#[derive(Debug, Clone, Copy)]
struct GenerationSettings {
	mode: GenerationMode,
	scaffold: bool,
}

struct BoundedOutput {
	status: ExitStatus,
	stdout: Vec<u8>,
	stderr: Vec<u8>,
}

/// Generate selected clients for the project discovered from `project_dir`.
///
/// An empty `clients` override uses the languages configured in `pina.toml`.
/// The output override is resolved from the process working directory, matching
/// normal command-line path behavior.
///
/// Configured outputs must resolve inside the project's Git working tree; only
/// the `--output` flag
/// publishes elsewhere. `pina.toml` cannot select `overwrite`: destructive
/// regeneration is an operator decision, requested with `--mode overwrite`.
///
/// # Errors
///
/// Returns an error when project discovery, IDL generation, or a selected
/// renderer fails.
pub fn generate_project_clients(
	options: &ProjectGenerateOptions,
) -> Result<ProjectGenerateOutput, CodamaError> {
	let project = Project::discover(&options.project_dir).map_err(CodamaError::Project)?;
	warn_about_stale_compute_units(&project)?;
	let clients = if options.clients.is_empty() {
		project.clients.clone()
	} else {
		options.clients.clone()
	};
	let clients = expand_cli_clients(clients.into_iter().collect::<BTreeSet<_>>());
	let clients_dir = options
		.output
		.clone()
		.unwrap_or_else(|| project.clients_dir.clone());
	validate_render_target(&clients_dir)?;
	// A per-client output is joined onto the clients directory and may climb
	// back out of it with `..`, so every destination is resolved once, here,
	// and the plan, the report, and the containment check share the result.
	let mut outputs = BTreeMap::new();
	for (language, configured) in &project.client_generation {
		let joined = clients_dir.join(&configured.output);

		outputs.insert(*language, absolute_path(&joined)?);
	}
	let client_target = |language: ClientLanguage| outputs[&language].clone();
	let mut generation = BTreeMap::new();
	for (language, configured) in &project.client_generation {
		if clients.contains(language)
			&& options.mode.is_none()
			&& configured.mode == GenerationMode::Overwrite
		{
			return Err(CodamaError::ConfiguredOverwrite {
				language: language.as_str(),
			});
		}

		generation.insert(
			*language,
			GenerationSettings {
				mode: options.mode.unwrap_or(configured.mode),
				scaffold: options.scaffold.unwrap_or(configured.scaffold),
			},
		);
	}
	let mut targets = Vec::with_capacity(clients.len());
	for language in &clients {
		targets.push(GeneratedClientTarget {
			language: *language,
			path: client_target(*language),
			mode: generation[language].mode,
		});
	}
	let plan = GenerationPlan {
		programs: vec![(project.library_name.clone(), project.program_dir.clone())],
		override_idl_names: true,
		cpi_package_names: BTreeMap::from([(
			project.library_name.clone(),
			project.package_name.clone(),
		)]),
		idls_dir: project.idl_dir.clone(),
		rust_out: client_target(ClientLanguage::Rust),
		rust_kit_out: client_target(ClientLanguage::RustKit),
		cpi_out: client_target(ClientLanguage::Cpi),
		typescript_out: client_target(ClientLanguage::Typescript),
		dart_out: client_target(ClientLanguage::Dart),
		cli_rust_out: client_target(ClientLanguage::CliRust),
		cli_ts_out: client_target(ClientLanguage::CliTs),
		cli_dart_out: client_target(ClientLanguage::CliDart),
		clients: clients.clone(),
		generation,
		npx: options.npx.clone(),
		project_root: project.root.clone(),
		workspace_root: std::cell::OnceCell::new(),
	};

	if options.output.is_none() {
		// `workspace_root()` primes the plan's cache, so the renderer
		// children's `PATH` scrub reuses this discovery instead of
		// spawning `git` a second time.
		reject_outside_workspace(plan.workspace_root(), &targets)?;
	}

	let idl_paths = generate_plan(&plan)?;
	let idl = idl_paths
		.into_iter()
		.next()
		.ok_or_else(|| CodamaError::NoPrograms)?;

	Ok(ProjectGenerateOutput {
		package_name: project.package_name,
		idl,
		clients_dir,
		clients: clients.into_iter().collect(),
		targets,
	})
}

/// Refuse configured client outputs that resolve outside the workspace root.
///
/// `pina.toml` ships with the repository, so a configured escape would let a
/// malicious project write — and, with `overwrite`, delete — anywhere the
/// developer can write. The operator opts into an outside destination with
/// the `--output` flag, which skips this check.
fn reject_outside_workspace(
	workspace_root: &Path,
	targets: &[GeneratedClientTarget],
) -> Result<(), CodamaError> {
	for target in targets {
		crate::project::resolve_output_dir(workspace_root, "clients.output", &target.path)
			.map_err(|error| {
				CodamaError::UnsafeOutput {
					path: target.path.clone(),
					reason: format!(
						"{error}; pass `--output` to publish clients outside {}",
						workspace_root.display(),
					),
				}
			})?;
	}

	Ok(())
}

/// Warn when `compute-units.json` was measured against a different build of
/// the program than the one `pina build` last published.
///
/// The limits still generate: a rebuild that changes nothing material keeps
/// them valid, and the margin absorbs small drift. The warning names the
/// command that measures the current build.
fn warn_about_stale_compute_units(project: &Project) -> Result<(), CodamaError> {
	let warning = stale_measurement_warning(&project.program_dir, &project.sbf_artifact())
		.map_err(|error| {
			CodamaError::GenerateIdl {
				example: project.library_name.clone(),
				path: project.program_dir.clone(),
				source: IdlError::Other(error.to_string()),
			}
		})?;

	if let Some(warning) = warning {
		eprintln!("warning: {warning}");
	}

	Ok(())
}

/// Add each selected CLI's base client and warn when several CLIs are picked.
/// Relative path from one directory to another, using only `..` and the
/// target's remaining components. Both inputs must be absolute or both
/// relative; the caller passes generation outputs, which share a root.
/// Whether rendering `crate_dir` will scaffold a new `Cargo.toml`.
fn scaffolds_manifest(crate_dir: &Path, scaffold: bool) -> bool {
	scaffold && !crate_dir.join("Cargo.toml").exists()
}

/// Make a freshly scaffolded client manifest buildable outside a workspace
/// that declares its inherited dependencies. Existing manifests are the
/// user's and stay untouched.
fn finish_client_manifest(crate_dir: &Path, scaffolded: bool) -> Result<(), CodamaError> {
	if !scaffolded || crate::client_manifest::inherits_workspace_dependencies(crate_dir) {
		return Ok(());
	}
	crate::client_manifest::make_manifest_standalone(crate_dir)
}

fn relative_dependency_path(from_dir: &Path, to_dir: &Path) -> String {
	let mut from = from_dir.components().peekable();
	let mut to = to_dir.components().peekable();
	while let (Some(left), Some(right)) = (from.peek(), to.peek()) {
		if left == right {
			from.next();
			to.next();
		} else {
			break;
		}
	}
	let mut parts: Vec<String> = Vec::new();
	for _ in from {
		parts.push("..".to_string());
	}
	for part in to {
		parts.push(part.as_os_str().to_string_lossy().into_owned());
	}
	if parts.is_empty() {
		parts.push(".".to_string());
	}
	parts.join("/")
}

fn expand_cli_clients(mut clients: BTreeSet<ClientLanguage>) -> BTreeSet<ClientLanguage> {
	let selected = [
		ClientLanguage::CliRust,
		ClientLanguage::CliTs,
		ClientLanguage::CliDart,
	]
	.into_iter()
	.filter(|language| clients.contains(language))
	.collect::<Vec<_>>();

	if selected.len() > 1 {
		let names = selected
			.iter()
			.map(|language| language.as_str())
			.collect::<Vec<_>>()
			.join(", ");
		eprintln!("warning: projects normally need one CLI; generating {names} anyway");
	}

	for language in selected {
		if let Some(base) = language.base_client() {
			clients.insert(base);
		}
	}
	clients
}

fn generate_plan(plan: &GenerationPlan) -> Result<Vec<PathBuf>, CodamaError> {
	let examples = plan
		.programs
		.iter()
		.map(|(name, _)| name.clone())
		.collect::<Vec<_>>();

	create_output_dir(&plan.idls_dir)?;

	for path in selected_output_dirs(plan) {
		validate_render_container(path)?;
	}

	let mut idl_paths = Vec::with_capacity(plan.programs.len());
	let mut idl_roots = Vec::with_capacity(plan.programs.len());
	for (example, program_path) in &plan.programs {
		let name_override = plan.override_idl_names.then_some(example.as_str());
		// Generated clients are committed, so a measurement for an undeclared
		// instruction fails here instead of silently losing its budget.
		let idl = generate_idl_with(program_path, name_override, MeasurementUse::Strict).map_err(
			|source| {
				CodamaError::GenerateIdl {
					example: example.clone(),
					path: program_path.clone(),
					source,
				}
			},
		)?;
		let idl_json = crate::serialize_codama_root_pretty(&idl).map_err(|source| {
			CodamaError::SerializeIdl {
				example: example.clone(),
				source,
			}
		})?;

		let idl_path = plan.idls_dir.join(format!("{example}.json"));
		write_idl_atomic(&idl_path, idl_json.as_bytes()).map_err(|source| {
			CodamaError::WriteIdl {
				path: idl_path.clone(),
				source,
			}
		})?;
		idl_paths.push(idl_path);
		idl_roots.push(idl);
	}

	if plan.clients.contains(&ClientLanguage::Rust) {
		let settings = plan.generation[&ClientLanguage::Rust];

		for (example, idl_root) in examples.iter().zip(idl_roots.iter()) {
			let crate_dir = plan.rust_out.join(example);
			validate_render_target(&crate_dir)?;
			let render_config = RenderConfig {
				mode: rust_render_mode(settings.mode),
				scaffold: settings.scaffold,
				..RenderConfig::default()
			};
			let scaffolds_manifest = scaffolds_manifest(&crate_dir, settings.scaffold);
			render_rust_client(idl_root, &crate_dir, &render_config)?;
			finish_client_manifest(&crate_dir, scaffolds_manifest)?;
		}
	}

	if plan.clients.contains(&ClientLanguage::Cpi) {
		let settings = plan.generation[&ClientLanguage::Cpi];

		for (example, idl_root) in examples.iter().zip(idl_roots.iter()) {
			let crate_dir = plan.cpi_out.join(example);
			validate_render_target(&crate_dir)?;
			let render_config = CpiRenderConfig {
				mode: cpi_render_mode(settings.mode),
				scaffold: settings.scaffold,
				package_name: plan.cpi_package_names.get(example).cloned(),
				// Generated example crates are workspace members, so they
				// inherit `pina` from the workspace like every other member.
				// Pinning a registry version here would add a second `pina`
				// to the graph and break `cargo kani -p pina`.
				scaffold_dependency: CpiScaffoldDependency::Workspace,
				..CpiRenderConfig::default()
			};
			let scaffolds_manifest = scaffolds_manifest(&crate_dir, settings.scaffold);
			render_cpi_client(idl_root, &crate_dir, &render_config)?;
			finish_client_manifest(&crate_dir, scaffolds_manifest)?;
		}
	}

	if plan.clients.contains(&ClientLanguage::Typescript) {
		let settings = plan.generation[&ClientLanguage::Typescript];

		for example in &examples {
			validate_generation_target(&plan.typescript_out.join(example), settings)?;
			verify_typescript_scaffold_kit_major(&plan.typescript_out.join(example), settings)?;
		}

		let roots = examples
			.iter()
			.map(|example| plan.typescript_out.join(example))
			.collect::<Vec<_>>();
		let snapshots = snapshot_client_trees(&roots, harden_javascript_error)?;
		run_client_generation(plan, ClientLanguage::Typescript, &idl_paths)?;
		harden_generated_clients(&plan.typescript_out, &examples, &idl_paths)?;
		record_added_files(&roots, snapshots, harden_javascript_error)?;
	}

	if plan.clients.contains(&ClientLanguage::RustKit) {
		let settings = plan.generation[&ClientLanguage::RustKit];

		for example in &examples {
			validate_generation_target(&plan.rust_kit_out.join(example), settings)?;
			verify_rust_kit_scaffold_kit_range(&plan.rust_kit_out.join(example), settings)?;
		}

		run_client_generation(plan, ClientLanguage::RustKit, &idl_paths)?;
	}

	if plan.clients.contains(&ClientLanguage::Dart) {
		let settings = plan.generation[&ClientLanguage::Dart];
		validate_generation_target(&plan.dart_out, settings)?;
		verify_dart_scaffold_kit_range(&plan.dart_out.join("pubspec.yaml"), settings)?;

		for example in &examples {
			validate_render_target(&plan.dart_out.join("lib/src/generated").join(example))?;
		}

		validate_dart_client_idls(&plan.dart_out, &examples, &idl_paths)?;
		let roots = std::slice::from_ref(&plan.dart_out);
		let snapshots = snapshot_client_trees(roots, dart_client_error)?;
		run_client_generation(plan, ClientLanguage::Dart, &idl_paths)?;
		harden_generated_dart_clients(&plan.dart_out, &examples, &idl_paths)?;
		write_dart_package_barrels(&plan.dart_out, &examples)?;
		record_added_files(roots, snapshots, dart_client_error)?;
	}

	if plan.clients.contains(&ClientLanguage::CliRust) {
		let settings = plan.generation[&ClientLanguage::CliRust];

		for (example, idl_root) in examples.iter().zip(idl_roots.iter()) {
			let crate_dir = plan.cli_rust_out.join(example);
			validate_generation_target(&crate_dir, settings)?;
			let client_dir = plan.rust_out.join(example);
			let client_path = relative_dependency_path(&crate_dir, &client_dir);
			let client_package = rust_client_package(&client_dir, example);
			let render_config = CliRenderConfig {
				mode: cli_render_mode(settings.mode),
				scaffold: settings.scaffold,
				client_package,
				client_path,
			};
			let scaffolds_manifest = scaffolds_manifest(&crate_dir, settings.scaffold);
			render_cli_root_node(idl_root, &crate_dir, &render_config).map_err(|source| {
				CodamaError::RenderCli {
					path: crate_dir.clone(),
					source,
				}
			})?;
			finish_client_manifest(&crate_dir, scaffolds_manifest)?;
		}
	}

	if plan.clients.contains(&ClientLanguage::CliTs) {
		let settings = plan.generation[&ClientLanguage::CliTs];

		for example in &examples {
			validate_generation_target(&plan.cli_ts_out.join(example), settings)?;
		}

		run_client_generation(plan, ClientLanguage::CliTs, &idl_paths)?;
	}

	if plan.clients.contains(&ClientLanguage::CliDart) {
		let settings = plan.generation[&ClientLanguage::CliDart];
		validate_generation_target(&plan.cli_dart_out, settings)?;
		verify_dart_scaffold_kit_range(&plan.cli_dart_out.join("pubspec.yaml"), settings)?;
		run_client_generation(plan, ClientLanguage::CliDart, &idl_paths)?;
	}

	Ok(idl_paths)
}

/// How a post-render step reports a client root it could not read or record.
type ClientRootError = fn(&Path, std::io::Error) -> CodamaError;

fn harden_javascript_error(path: &Path, source: std::io::Error) -> CodamaError {
	CodamaError::HardenJavaScript {
		path: path.to_path_buf(),
		source,
	}
}

fn dart_client_error(path: &Path, source: std::io::Error) -> CodamaError {
	CodamaError::DartClient {
		path: path.to_path_buf(),
		source: Box::new(source),
	}
}

/// Snapshot each client tree before a post-render step so the files the step
/// adds can be recorded in its manifest afterwards.
fn snapshot_client_trees(
	roots: &[PathBuf],
	error: ClientRootError,
) -> Result<Vec<FileSnapshot>, CodamaError> {
	let mut snapshots = Vec::with_capacity(roots.len());

	for root in roots {
		snapshots.push(FileSnapshot::take(root).map_err(|source| error(root, source))?);
	}

	Ok(snapshots)
}

/// Record the files post-render steps added in each client root's manifest.
fn record_added_files(
	roots: &[PathBuf],
	snapshots: Vec<FileSnapshot>,
	error: ClientRootError,
) -> Result<(), CodamaError> {
	for (root, snapshot) in roots.iter().zip(snapshots) {
		let added = snapshot
			.added_since(root)
			.map_err(|source| error(root, source))?;

		append_generated_paths(root, &added).map_err(|source| error(root, source))?;
	}

	Ok(())
}

/// Read the package name of a generated Rust client crate, falling back to
/// the kebab convention used by fresh scaffolds.
fn rust_client_package(client_dir: &Path, example: &str) -> String {
	let manifest = client_dir.join("Cargo.toml");
	if let Ok(contents) = std::fs::read_to_string(&manifest) {
		for line in contents.lines() {
			if let Some(name) = line.strip_prefix("name = ") {
				return name.trim_matches('"').to_string();
			}
		}
	}
	format!("{}-client", example.replace('_', "-"))
}

const fn cli_render_mode(mode: GenerationMode) -> CliRenderMode {
	match mode {
		GenerationMode::Auto => CliRenderMode::Auto,
		GenerationMode::Create => CliRenderMode::Create,
		GenerationMode::Update => CliRenderMode::Update,
		GenerationMode::Overwrite => CliRenderMode::Overwrite,
	}
}

/// Refuse to regenerate a TypeScript client whose scaffold still pins an
/// older `@solana/kit` major than the generated sources need.
///
/// Scaffolded manifests are intentionally never rewritten by generation, so
/// a manifest created by an older renderer keeps its original pin forever.
/// Rendering new sources against it leaves the client uncompilable with no
/// diagnostic naming the cause; failing here turns that silent drift into an
/// actionable error. See [`MINIMUM_GENERATED_KIT_MAJOR`].
fn verify_typescript_scaffold_kit_major(
	path: &Path,
	settings: GenerationSettings,
) -> Result<(), CodamaError> {
	if settings.mode == GenerationMode::Overwrite {
		// `overwrite` removes the scaffold and re-creates it with the
		// current renderer's ranges, so there is nothing to defend.
		return Ok(());
	}

	let manifest_path = path.join("package.json");
	let Ok(manifest) = std::fs::read_to_string(&manifest_path) else {
		// A missing or unreadable manifest is either a fresh target or a
		// custom `--no-scaffold` layout; neither has a pin to defend.
		return Ok(());
	};

	let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&manifest) else {
		return Ok(());
	};

	let range = ["peerDependencies", "dependencies"]
		.iter()
		.find_map(|section| {
			parsed
				.get(*section)
				.and_then(|section| section.get("@solana/kit"))
				.and_then(serde_json::Value::as_str)
		});

	let Some(range) = range else {
		return Ok(());
	};

	let floor = (MINIMUM_GENERATED_KIT_MAJOR, 0);
	if range_reaches_floor(range, floor) == Some(false) {
		return Err(CodamaError::StaleKitScaffold {
			path: manifest_path,
			ecosystem: "TypeScript",
			range: format!("`@solana/kit` {range}"),
			minimum: MINIMUM_GENERATED_KIT_MAJOR.to_string(),
		});
	}

	Ok(())
}

/// Decide whether an npm dependency range can resolve a version at or above
/// the generated floor.
///
/// Ranges arrive as comparator sets (`^8.3.0`, `>=8 <9`, `8.x`), unions of
/// them (`^8.3.0 || ^7.0.0`), or tags carrying no version (`workspace:*`).
/// What matters is whether the range can *reach* the floor: `>=7 <9` permits
/// 8.x and is accepted, `^7.0.0` stops at 7.x and is rejected, and a union is
/// accepted when any alternative reaches the floor because npm installs the
/// highest satisfying version.
fn range_reaches_floor(range: &str, floor: (u16, u16)) -> Option<bool> {
	let mut saw_version = false;

	for alternative in range.split("||") {
		match alternative_ceiling(alternative) {
			Some(Ceiling::Unbounded) => return Some(true),
			Some(Ceiling::Below(maximum)) => {
				saw_version = true;
				if maximum > floor {
					return Some(true);
				}
			}
			Some(Ceiling::AtMost(maximum)) => {
				saw_version = true;
				if maximum >= floor {
					return Some(true);
				}
			}
			None => {}
		}
	}

	if saw_version { Some(false) } else { None }
}

/// The highest version a comparator set can resolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ceiling {
	/// No upper bound at all (a bare lower bound such as `>=8`).
	Unbounded,
	/// Everything strictly below this version (`^7.0.0`, `<8`).
	Below((u16, u16)),
	/// Everything up to and including this version (`<=8`, `8.1.2`).
	AtMost((u16, u16)),
}

/// Combine the comparators of one union alternative into its ceiling.
fn alternative_ceiling(alternative: &str) -> Option<Ceiling> {
	let mut ceiling: Option<Ceiling> = None;

	for comparator in alternative.split_whitespace() {
		let Some(found) = comparator_ceiling(comparator) else {
			continue;
		};
		ceiling = Some(match ceiling {
			None => found,
			Some(current) => minimum_ceiling(current, found),
		});
	}

	ceiling
}

/// Keep whichever of two ceilings is the tighter upper bound.
fn minimum_ceiling(left: Ceiling, right: Ceiling) -> Ceiling {
	match (left, right) {
		(Ceiling::Unbounded, other) | (other, Ceiling::Unbounded) => other,
		(Ceiling::Below(left), Ceiling::Below(right)) => Ceiling::Below(left.min(right)),
		(Ceiling::AtMost(left), Ceiling::AtMost(right)) => Ceiling::AtMost(left.min(right)),
		(Ceiling::Below(below), Ceiling::AtMost(at_most))
		| (Ceiling::AtMost(at_most), Ceiling::Below(below)) => {
			if below <= at_most {
				Ceiling::Below(below)
			} else {
				Ceiling::AtMost(at_most)
			}
		}
	}
}

/// The ceiling a single comparator imposes, or `None` when it carries no
/// readable version (`*`, `workspace:*`, `latest`).
fn comparator_ceiling(comparator: &str) -> Option<Ceiling> {
	let comparator = comparator.trim();
	if comparator.is_empty() || comparator.starts_with('*') || comparator.eq_ignore_ascii_case("x")
	{
		return None;
	}

	// A lower bound leaves the range open above.
	if comparator.starts_with('>') {
		version_pair(comparator)?;
		return Some(Ceiling::Unbounded);
	}

	if comparator.starts_with('<') {
		let version = version_pair(comparator)?;
		return Some(if comparator.starts_with("<=") {
			Ceiling::AtMost(version)
		} else {
			Ceiling::Below(version)
		});
	}

	if comparator.starts_with('^') {
		let (major, minor) = version_pair(comparator)?;
		// Caret allows changes that do not modify the leftmost non-zero digit.
		return Some(Ceiling::Below(if major > 0 {
			(major + 1, 0)
		} else {
			(0, minor + 1)
		}));
	}

	if comparator.starts_with('~') {
		let (major, minor) = version_pair(comparator)?;
		return Some(Ceiling::Below((major, minor + 1)));
	}

	// Wildcards and bare or exact versions.
	let raw = comparator.trim_start_matches(['=', 'v', ' ']);
	let segments: Vec<&str> = raw.split('.').collect();
	let wildcard = segments
		.iter()
		.position(|segment| segment.eq_ignore_ascii_case("x"));

	match (segments.len(), wildcard) {
		(_, Some(0)) => Some(Ceiling::Unbounded),
		(2.., Some(1)) => {
			let (major, _) = version_pair(raw)?;
			Some(Ceiling::Below((major + 1, 0)))
		}
		_ => Some(Ceiling::AtMost(version_pair(raw)?)),
	}
}

/// Read a leading `major.minor` pair, tolerating a missing or wildcard minor
/// (`>=8`, `8.x`) and any operator or sigil prefix.
///
/// A segment carrying digits that do not fit the field is unreadable rather
/// than zero, so callers leave it unpoliced.
fn version_pair(value: &str) -> Option<(u16, u16)> {
	let value = value.trim_start_matches(['^', '~', '=', 'v', '>', '<', ' ']);
	let mut parts = value.split('.');
	let major = parts
		.next()?
		.chars()
		.take_while(char::is_ascii_digit)
		.collect::<String>()
		.parse()
		.ok()?;
	let minor = match parts.next() {
		None => 0,
		Some(segment) => {
			let digits = segment
				.chars()
				.take_while(char::is_ascii_digit)
				.collect::<String>();
			if digits.is_empty() {
				0
			} else {
				digits.parse().ok()?
			}
		}
	};

	Some((major, minor))
}

fn verify_dart_scaffold_kit_range(
	pubspec_path: &Path,
	settings: GenerationSettings,
) -> Result<(), CodamaError> {
	if settings.mode == GenerationMode::Overwrite {
		return Ok(());
	}

	let Ok(pubspec) = std::fs::read_to_string(pubspec_path) else {
		// A missing or unreadable manifest is either a fresh target or a
		// custom `--no-scaffold` layout; neither has a pin to defend.
		return Ok(());
	};

	for (name, range) in dart_kit_ranges(&pubspec) {
		if range_reaches_floor(range, MINIMUM_GENERATED_KIT_DART) == Some(false) {
			return Err(CodamaError::StaleKitScaffold {
				path: pubspec_path.to_path_buf(),
				ecosystem: "Dart",
				range: format!("{name}: {range}"),
				minimum: format!(
					"{}.{}",
					MINIMUM_GENERATED_KIT_DART.0, MINIMUM_GENERATED_KIT_DART.1
				),
			});
		}
	}

	Ok(())
}

/// Collect every `solana_kit_*` dependency range from a pubspec, covering
/// both the inline (`solana_kit_addresses: ^0.8.0`) and the nested-mapping
/// (`solana_kit_addresses:` / `version: ^0.8.0`) declaration forms.
fn dart_kit_ranges(pubspec: &str) -> Vec<(&str, &str)> {
	let mut ranges = Vec::new();
	// The Kit package whose nested block the current line belongs to.
	let mut nested: Option<&str> = None;

	for line in pubspec.lines() {
		let indented = line.starts_with([' ', '\t']);
		let trimmed = line.trim();
		let Some((name, value)) = trimmed.split_once(':') else {
			continue;
		};
		let name = name.trim();
		let value = value.trim().trim_matches(['"', '\'']);

		if name.starts_with("solana_kit_") {
			if value.is_empty() {
				// A nested block; its `version:` line carries the range.
				nested = Some(name);
			} else {
				ranges.push((name, value));
				nested = None;
			}
			continue;
		}

		// Inside a Kit block, `version:` supplies the range.
		if indented
			&& name == "version"
			&& let Some(package) = nested.take()
		{
			ranges.push((package, value));
		}
	}

	ranges
}

/// The minimum Solana Kit Dart minor the generated Dart sources compile
/// against, matching the ranges the `dartManifest` scaffold writes (0.11.2+
/// provides SIMD-0385 Transaction v1 support).
const MINIMUM_GENERATED_KIT_DART: (u16, u16) = (0, 11);

/// Refuse to regenerate a rust-kit client whose scaffold still pins an older
/// `solana_kit_core` than the generated sources need.
fn verify_rust_kit_scaffold_kit_range(
	path: &Path,
	settings: GenerationSettings,
) -> Result<(), CodamaError> {
	if settings.mode == GenerationMode::Overwrite {
		return Ok(());
	}

	let manifest_path = path.join("Cargo.toml");
	let Ok(manifest) = std::fs::read_to_string(&manifest_path) else {
		return Ok(());
	};

	for (name, range) in rust_kit_core_ranges(&manifest) {
		if range_reaches_floor(range, MINIMUM_GENERATED_KIT_RUST) == Some(false) {
			return Err(CodamaError::StaleKitScaffold {
				path: manifest_path,
				ecosystem: "rust-kit",
				range: format!("{name} = {range}"),
				minimum: format!(
					"{}.{}",
					MINIMUM_GENERATED_KIT_RUST.0, MINIMUM_GENERATED_KIT_RUST.1
				),
			});
		}
	}

	Ok(())
}

/// Collect every `solana_kit_core` dependency range from a Cargo.toml, covering
/// the inline (`solana_kit_core = "0.2.1"`), inline-table
/// (`solana_kit_core = { version = "0.2.1", ... }`), and section-table
/// (`[dependencies.solana_kit_core]` / `[workspace.dependencies.solana_kit_core]`)
/// forms.
fn rust_kit_core_ranges(manifest: &str) -> Vec<(&str, &str)> {
	let mut ranges = Vec::new();
	let mut in_dependencies = false;
	let mut in_kit_table = false;

	for line in manifest.lines() {
		let trimmed = line.trim();
		if trimmed.starts_with('[') {
			in_kit_table = trimmed == "[dependencies.solana_kit_core]"
				|| trimmed == "[workspace.dependencies.solana_kit_core]";
			in_dependencies = !in_kit_table
				&& (trimmed == "[dependencies]"
					|| trimmed.starts_with("[dependencies.")
					|| trimmed == "[workspace.dependencies]");
			continue;
		}
		if in_kit_table {
			let Some((name, value)) = trimmed.split_once('=') else {
				continue;
			};
			if name.trim() != "version" {
				continue;
			}
			let version = value.trim().trim_matches(['"', '\'']);
			if !version.is_empty() {
				ranges.push(("solana_kit_core", version));
			}
			continue;
		}
		if !in_dependencies {
			continue;
		}
		let Some((name, value)) = trimmed.split_once('=') else {
			continue;
		};
		let name = name.trim();
		if name != "solana_kit_core" {
			continue;
		}
		let value = value.trim();
		if let Some(version) = value
			.strip_prefix('{')
			.and_then(|_| value.split("version").nth(1))
			.and_then(|rest| rest.split('=').nth(1))
			.and_then(|rest| {
				let rest = rest.trim_start();
				let quote = rest.chars().next()?;
				if quote != '"' && quote != '\'' {
					return None;
				}
				let body = rest.trim_start_matches(['"', '\'']);
				let end = body.find(['"', '\''])?;
				Some(&body[..end])
			}) {
			ranges.push((name, version));
		} else {
			let version = value.trim_matches(['"', '\'']);
			if !version.is_empty() && !version.starts_with('{') {
				ranges.push((name, version));
			}
		}
	}

	ranges
}

fn validate_generation_target(
	path: &Path,
	settings: GenerationSettings,
) -> Result<(), CodamaError> {
	validate_render_target(path)?;
	let empty = destination_is_empty(path)?;

	if settings.mode == GenerationMode::Create && !empty {
		return Err(CodamaError::InvalidGenerationState {
			path: path.to_path_buf(),
			mode: "create",
			reason: "the destination is not empty",
		});
	}

	if settings.mode == GenerationMode::Update && empty {
		return Err(CodamaError::InvalidGenerationState {
			path: path.to_path_buf(),
			mode: "update",
			reason: "the destination is empty or does not exist",
		});
	}

	if settings.mode != GenerationMode::Overwrite {
		return Ok(());
	}

	let absolute = if path.exists() {
		std::fs::canonicalize(path).map_err(|source| create_dir_error(path, source))?
	} else {
		std::path::absolute(path).map_err(|source| create_dir_error(path, source))?
	};
	let current_dir =
		std::env::current_dir().map_err(|source| create_dir_error(Path::new("."), source))?;
	let current = std::fs::canonicalize(&current_dir)
		.map_err(|source| create_dir_error(&current_dir, source))?;

	if current.starts_with(&absolute) || absolute.join(".git").exists() {
		return Err(CodamaError::UnsafeOutput {
			path: absolute,
			reason: "refusing to overwrite a working tree".to_owned(),
		});
	}

	Ok(())
}

fn destination_is_empty(path: &Path) -> Result<bool, CodamaError> {
	let metadata = match std::fs::symlink_metadata(path) {
		Ok(metadata) => metadata,
		Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(true),
		Err(source) => return Err(create_dir_error(path, source)),
	};

	if !metadata.is_dir() {
		return Ok(false);
	}

	std::fs::read_dir(path)
		.map_err(|source| create_dir_error(path, source))?
		.next()
		.transpose()
		.map(|entry| entry.is_none())
		.map_err(|source| create_dir_error(path, source))
}

const fn rust_render_mode(mode: GenerationMode) -> RustRenderMode {
	match mode {
		GenerationMode::Auto => RustRenderMode::Auto,
		GenerationMode::Create => RustRenderMode::Create,
		GenerationMode::Update => RustRenderMode::Update,
		GenerationMode::Overwrite => RustRenderMode::Overwrite,
	}
}

const fn cpi_render_mode(mode: GenerationMode) -> CpiRenderMode {
	match mode {
		GenerationMode::Auto => CpiRenderMode::Auto,
		GenerationMode::Create => CpiRenderMode::Create,
		GenerationMode::Update => CpiRenderMode::Update,
		GenerationMode::Overwrite => CpiRenderMode::Overwrite,
	}
}

fn create_output_dir(path: &Path) -> Result<(), CodamaError> {
	std::fs::create_dir_all(path).map_err(|source| {
		CodamaError::CreateDir {
			path: path.to_path_buf(),
			source,
		}
	})
}

fn render_rust_client(
	root: &RootNode,
	crate_dir: &Path,
	config: &RenderConfig,
) -> Result<(), CodamaError> {
	render_root_node(root, crate_dir, config).map_err(|source| {
		CodamaError::RenderRust {
			path: crate_dir.to_path_buf(),
			source,
		}
	})
}

fn render_cpi_client(
	root: &RootNode,
	crate_dir: &Path,
	config: &CpiRenderConfig,
) -> Result<(), CodamaError> {
	render_cpi_root_node(root, crate_dir, config)
		.map_err(|source| cpi_render_error(crate_dir, source))
}

fn cpi_render_error(path: &Path, source: pina_cpi_renderer::RenderError) -> CodamaError {
	CodamaError::RenderCpi {
		path: path.to_path_buf(),
		source,
	}
}

pub(crate) fn validate_render_target(path: &Path) -> Result<(), CodamaError> {
	validate_render_target_with_depth(path, true)
}

fn validate_render_container(path: &Path) -> Result<(), CodamaError> {
	validate_render_target_with_depth(path, false)
}

fn validate_render_target_with_depth(path: &Path, walk_children: bool) -> Result<(), CodamaError> {
	let absolute = std::path::absolute(path).map_err(|source| create_dir_error(path, source))?;
	let has_link = crate::path_security::has_untrusted_link_component(&absolute)
		.map_err(|source| create_dir_error(path, source))?;

	if absolute.parent().is_none() {
		return Err(CodamaError::UnsafeOutput {
			path: absolute,
			reason: "filesystem roots cannot be generation targets".to_owned(),
		});
	}

	if has_link {
		return Err(CodamaError::UnsafeOutput {
			path: absolute,
			reason: "generation output paths cannot traverse symbolic links".to_owned(),
		});
	}

	validate_existing_render_tree(path, &absolute, walk_children)
}

fn validate_existing_render_tree(
	root: &Path,
	path: &Path,
	walk_children: bool,
) -> Result<(), CodamaError> {
	let metadata = match std::fs::symlink_metadata(path) {
		Ok(metadata) => metadata,
		Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(()),
		Err(source) => return Err(create_dir_error(path, source)),
	};

	if is_link_like(&metadata) {
		return Err(unsafe_output_link(root, path));
	}

	if !metadata.is_dir() {
		return Err(CodamaError::UnsafeOutput {
			path: root.to_path_buf(),
			reason: "generation output targets must be directories".to_owned(),
		});
	}

	if !walk_children {
		return Ok(());
	}

	for entry in walkdir::WalkDir::new(path).follow_links(false).min_depth(1) {
		let entry =
			entry.map_err(|source| create_dir_error(path, std::io::Error::other(source)))?;
		let metadata = std::fs::symlink_metadata(entry.path())
			.map_err(|source| create_dir_error(entry.path(), source))?;
		if is_link_like(&metadata) {
			return Err(unsafe_output_link(root, entry.path()));
		}
	}

	Ok(())
}

fn unsafe_output_link(root: &Path, link: &Path) -> CodamaError {
	CodamaError::UnsafeOutput {
		path: root.to_path_buf(),
		reason: format!(
			"generation output trees cannot contain symbolic link {}",
			link.display()
		),
	}
}

fn create_dir_error(path: &Path, source: std::io::Error) -> CodamaError {
	CodamaError::CreateDir {
		path: path.to_path_buf(),
		source,
	}
}

fn is_link_like(metadata: &std::fs::Metadata) -> bool {
	#[cfg(windows)]
	{
		use std::os::windows::fs::MetadataExt;

		metadata.file_type().is_symlink()
			|| has_windows_reparse_attribute(metadata.file_attributes())
	}

	#[cfg(not(windows))]
	metadata.file_type().is_symlink()
}

#[cfg(windows)]
const fn has_windows_reparse_attribute(attributes: u32) -> bool {
	const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

	attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

fn write_idl_atomic(path: &Path, contents: &[u8]) -> std::io::Result<()> {
	use std::io::Write;

	if std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())
		&& std::fs::read(path).ok().as_deref() == Some(contents)
	{
		return Ok(());
	}

	let mut file = AtomicWriteFile::open(path)?;
	file.write_all(contents)?;
	file.commit()
}

fn selected_output_dirs(plan: &GenerationPlan) -> Vec<&Path> {
	let mut paths = Vec::with_capacity(plan.clients.len());

	if plan.clients.contains(&ClientLanguage::Rust) {
		paths.push(plan.rust_out.as_path());
	}

	if plan.clients.contains(&ClientLanguage::RustKit) {
		paths.push(plan.rust_kit_out.as_path());
	}

	if plan.clients.contains(&ClientLanguage::Cpi) {
		paths.push(plan.cpi_out.as_path());
	}

	if plan.clients.contains(&ClientLanguage::Typescript) {
		paths.push(plan.typescript_out.as_path());
	}

	if plan.clients.contains(&ClientLanguage::Dart) {
		paths.push(plan.dart_out.as_path());
	}

	if plan.clients.contains(&ClientLanguage::CliRust) {
		paths.push(plan.cli_rust_out.as_path());
	}

	if plan.clients.contains(&ClientLanguage::CliTs) {
		paths.push(plan.cli_ts_out.as_path());
	}

	if plan.clients.contains(&ClientLanguage::CliDart) {
		paths.push(plan.cli_dart_out.as_path());
	}

	paths
}

fn run_client_generation(
	plan: &GenerationPlan,
	renderer: ClientLanguage,
	idl_paths: &[PathBuf],
) -> Result<(), CodamaError> {
	if idl_paths.is_empty() {
		return Err(CodamaError::NoPrograms);
	}

	let output = if Path::new(&plan.npx).file_stem() == Some(OsStr::new("node")) {
		run_client_generation_with_node(plan, renderer, idl_paths, OsStr::new(&plan.npx))?
	} else {
		match run_client_generation_with_npx(plan, renderer, idl_paths) {
			Ok(output) => output,
			Err(CodamaError::RunCommand {
				ref source,
				ref cmd,
			}) if source.kind() == std::io::ErrorKind::NotFound && *cmd == "npx" => {
				run_client_generation_with_pnpm(plan, renderer, idl_paths)?
			}
			Err(source) => return Err(source),
		}
	};

	if output.status.success() {
		return Ok(());
	}

	let cmd = if plan.npx == "npx" {
		"npx (or fallback pnpm dlx)".to_string()
	} else {
		plan.npx.clone()
	};

	Err(command_error(cmd, &output))
}

fn command_error(cmd: String, output: &BoundedOutput) -> CodamaError {
	let stderr = diagnostic_text(&output.stderr);
	let stdout = diagnostic_text(&output.stdout);
	let details = if !stderr.is_empty() {
		format!(": {stderr}")
	} else if !stdout.is_empty() {
		format!(": {stdout}")
	} else if output.status.code().is_none() {
		format!(": {}", output.status)
	} else {
		String::new()
	};

	CodamaError::CommandFailed {
		cmd,
		status: output.status.code().unwrap_or(-1),
		details,
	}
}

fn diagnostic_text(bytes: &[u8]) -> String {
	String::from_utf8_lossy(bytes)
		.trim()
		.chars()
		.fold(String::new(), |mut output, character| {
			if character.is_control() {
				output.extend(character.escape_default());
			} else {
				output.push(character);
			}

			output
		})
}

/// Absolutize a path against the process working directory and resolve its
/// `..` components, without touching the filesystem.
///
/// The npx and pnpm children run from an isolated temporary directory, so a
/// relative renderer output, client root, or IDL path would resolve against
/// that directory instead of the project the paths were computed from.
///
/// The containment check compares components, so `..` has to be resolved
/// before it runs: left as written, `clients/../../outside` still starts with
/// the worktree it leaves. Symbolic links cannot make the resolved spelling
/// lie, because configured paths and render targets refuse them.
fn absolute_path(path: &Path) -> Result<PathBuf, CodamaError> {
	let absolute = std::path::absolute(path).map_err(|source| create_dir_error(path, source))?;
	let mut resolved = PathBuf::new();

	for component in absolute.components() {
		match component {
			// `..` at the root stays at the root, as the filesystem resolves it.
			Component::ParentDir => {
				resolved.pop();
			}
			other => resolved.push(other),
		}
	}

	Ok(resolved)
}

/// Label an I/O failure with the command that hit it.
fn run_error(cmd: &str) -> impl Fn(std::io::Error) -> CodamaError + '_ {
	move |source| {
		CodamaError::RunCommand {
			cmd: cmd.to_string(),
			source,
		}
	}
}

/// Run the render script through a package runner that fetches the pinned
/// packages, from a directory where no project package can shadow them.
fn run_isolated_renderer(
	mut command: Command,
	plan: &GenerationPlan,
	cmd: &str,
) -> Result<BoundedOutput, CodamaError> {
	let root = plan.workspace_root();
	let script = Some(CLIENT_RENDER_SCRIPT.as_bytes());
	// The isolated directory must outlive the child.
	let isolated = isolate_package_child(&mut command, root).map_err(run_error(cmd))?;
	let output = run_bounded(&mut command, script).map_err(run_error(cmd))?;
	drop(isolated);

	Ok(output)
}

fn run_client_generation_with_npx(
	plan: &GenerationPlan,
	renderer: ClientLanguage,
	idl_paths: &[PathBuf],
) -> Result<BoundedOutput, CodamaError> {
	let mut command = Command::new(&plan.npx);

	command.arg("-y").arg("-p").arg(CODAMA_PACKAGE);
	add_npx_renderer_package(&mut command, renderer);
	command
		.arg("node")
		.arg("--input-type=module")
		.arg("-")
		.arg(renderer.as_str())
		.arg(absolute_path(renderer_output(plan, renderer))?)
		.arg(absolute_path(client_root(plan, renderer))?);
	add_generation_arguments(&mut command, plan.generation[&renderer]);

	for idl_path in idl_paths {
		command.arg(absolute_path(idl_path)?);
	}

	run_isolated_renderer(command, plan, &plan.npx)
}

fn run_client_generation_with_pnpm(
	plan: &GenerationPlan,
	renderer: ClientLanguage,
	idl_paths: &[PathBuf],
) -> Result<BoundedOutput, CodamaError> {
	let mut command = Command::new("pnpm");
	command.arg("dlx").arg("--package").arg(CODAMA_PACKAGE);
	add_pnpm_renderer_package(&mut command, renderer);
	command
		.arg("node")
		.arg("--input-type=module")
		.arg("-")
		.arg(renderer.as_str())
		.arg(absolute_path(renderer_output(plan, renderer))?)
		.arg(absolute_path(client_root(plan, renderer))?);
	add_generation_arguments(&mut command, plan.generation[&renderer]);

	for idl_path in idl_paths {
		command.arg(absolute_path(idl_path)?);
	}

	run_isolated_renderer(command, plan, "pnpm")
}

/// Run the render script through a Node executable the operator selected.
///
/// This is the documented project-package mode: the child keeps the project
/// working directory and `PATH` so the script resolves packages from the
/// project on purpose, which is why it skips
/// [`crate::npm_isolation::isolate_package_child`].
fn run_client_generation_with_node(
	plan: &GenerationPlan,
	renderer: ClientLanguage,
	idl_paths: &[PathBuf],
	node: &OsStr,
) -> Result<BoundedOutput, CodamaError> {
	let mut command = Command::new(node);
	command
		.arg("--input-type=module")
		.arg("-")
		.arg(renderer.as_str())
		.arg(absolute_path(renderer_output(plan, renderer))?)
		.arg(absolute_path(client_root(plan, renderer))?);
	add_generation_arguments(&mut command, plan.generation[&renderer]);

	for idl_path in idl_paths {
		command.arg(absolute_path(idl_path)?);
	}

	run_bounded(&mut command, Some(CLIENT_RENDER_SCRIPT.as_bytes())).map_err(run_error("node"))
}

fn add_generation_arguments(command: &mut Command, settings: GenerationSettings) {
	command
		.arg(settings.mode.as_str())
		.arg(if settings.scaffold { "true" } else { "false" });
}

fn run_bounded(command: &mut Command, input: Option<&[u8]>) -> std::io::Result<BoundedOutput> {
	use std::io::Write;

	let mut child = command
		.stdin(if input.is_some() {
			Stdio::piped()
		} else {
			Stdio::null()
		})
		.stdout(Stdio::piped())
		.stderr(Stdio::piped())
		.spawn()?;
	let stdout = child
		.stdout
		.take()
		.ok_or_else(|| std::io::Error::other("renderer stdout pipe was not created"))?;
	let stderr = child
		.stderr
		.take()
		.ok_or_else(|| std::io::Error::other("renderer stderr pipe was not created"))?;

	let stdin = if input.is_some() {
		Some(
			child
				.stdin
				.take()
				.ok_or_else(|| std::io::Error::other("renderer stdin pipe was not created"))?,
		)
	} else {
		None
	};

	std::thread::scope(|scope| {
		let stdin = stdin.zip(input).map(|(mut stdin, input)| {
			scope.spawn(move || allow_closed_stdin(stdin.write_all(input)))
		});
		let stdout = scope.spawn(|| read_tail(stdout));
		let stderr = scope.spawn(|| read_tail(stderr));
		let status = child.wait()?;
		if let Some(stdin) = stdin {
			join_writer(stdin)?;
		}
		let stdout = join_reader(stdout)?;
		let stderr = join_reader(stderr)?;

		Ok(BoundedOutput {
			status,
			stdout,
			stderr,
		})
	})
}

fn allow_closed_stdin(result: std::io::Result<()>) -> std::io::Result<()> {
	match result {
		Ok(()) => Ok(()),
		Err(source) if source.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
		Err(source) => Err(source),
	}
}

fn join_writer(
	handle: std::thread::ScopedJoinHandle<'_, std::io::Result<()>>,
) -> std::io::Result<()> {
	handle
		.join()
		.map_err(|_| std::io::Error::other("renderer input writer panicked"))?
}

fn read_tail(reader: impl std::io::Read) -> std::io::Result<Vec<u8>> {
	const MAX_CAPTURE_BYTES: usize = 16 * 1024;

	let mut reader = std::io::BufReader::new(reader);
	let mut chunk = [0u8; 4096];
	let mut captured = Vec::with_capacity(MAX_CAPTURE_BYTES);

	loop {
		let read = std::io::Read::read(&mut reader, &mut chunk)?;

		if read == 0 {
			return Ok(captured);
		}

		captured.extend_from_slice(&chunk[..read]);

		if captured.len() > MAX_CAPTURE_BYTES {
			let overflow = captured.len() - MAX_CAPTURE_BYTES;
			captured.drain(..overflow);
		}
	}
}

fn join_reader(
	handle: std::thread::ScopedJoinHandle<'_, std::io::Result<Vec<u8>>>,
) -> std::io::Result<Vec<u8>> {
	handle
		.join()
		.map_err(|_| std::io::Error::other("renderer output reader panicked"))?
}

/// The generated-client root a CLI renderer resolves its imports against.
fn client_root(plan: &GenerationPlan, renderer: ClientLanguage) -> &Path {
	match renderer {
		ClientLanguage::CliTs | ClientLanguage::Typescript => &plan.typescript_out,
		ClientLanguage::CliDart | ClientLanguage::Dart => &plan.dart_out,
		ClientLanguage::RustKit => &plan.rust_kit_out,
		ClientLanguage::Cpi | ClientLanguage::Rust | ClientLanguage::CliRust => &plan.cpi_out,
	}
}

fn renderer_output(plan: &GenerationPlan, renderer: ClientLanguage) -> &Path {
	match renderer {
		ClientLanguage::Cpi => &plan.cpi_out,
		ClientLanguage::Typescript => &plan.typescript_out,
		ClientLanguage::Dart => &plan.dart_out,
		ClientLanguage::Rust => &plan.rust_out,
		ClientLanguage::RustKit => &plan.rust_kit_out,
		ClientLanguage::CliTs => &plan.cli_ts_out,
		ClientLanguage::CliDart => &plan.cli_dart_out,
		ClientLanguage::CliRust => &plan.cli_rust_out,
	}
}

fn add_npx_renderer_package(command: &mut Command, renderer: ClientLanguage) {
	command.arg("-p");

	match renderer {
		ClientLanguage::Cpi | ClientLanguage::Rust | ClientLanguage::CliRust => {
			command.arg(CODAMA_PACKAGE)
		}
		ClientLanguage::Typescript => command.arg(RENDERERS_JS_PACKAGE),
		ClientLanguage::Dart => command.arg(RENDERERS_DART_PACKAGE),
		ClientLanguage::RustKit => command.arg(RENDERERS_RUST_SOLANA_KIT_PACKAGE),
		ClientLanguage::CliTs | ClientLanguage::CliDart => command.arg(renderer_cli_package()),
	};
}

fn add_pnpm_renderer_package(command: &mut Command, renderer: ClientLanguage) {
	command.arg("--package");

	match renderer {
		ClientLanguage::Cpi | ClientLanguage::Rust | ClientLanguage::CliRust => {
			command.arg(CODAMA_PACKAGE)
		}
		ClientLanguage::Typescript => command.arg(RENDERERS_JS_PACKAGE),
		ClientLanguage::Dart => command.arg(RENDERERS_DART_PACKAGE),
		ClientLanguage::RustKit => command.arg(RENDERERS_RUST_SOLANA_KIT_PACKAGE),
		ClientLanguage::CliTs | ClientLanguage::CliDart => command.arg(renderer_cli_package()),
	};
}

/// `@pina-rs/codama-renderer-cli` is released in lockstep with this crate, so
/// the install spec has to track the crate version instead of a fixed pin.
fn renderer_cli_package() -> String {
	format!("@pina-rs/codama-renderer-cli@{}", env!("CARGO_PKG_VERSION"))
}

#[cfg(test)]
mod tests {
	use std::collections::BTreeSet;
	use std::io::Cursor;
	use std::process::Command;

	use super::*;

	#[test]
	fn relative_dependency_path_walks_out_of_the_cli_tree() {
		// The CLI crate sits three levels below the clients root; the
		// dependency on the sibling rust client must climb exactly that far.
		let path = relative_dependency_path(
			&Path::new("codama/clients/cli/rust/example"),
			&Path::new("codama/clients/rust/example"),
		);
		assert_eq!(path, "../../../rust/example");
	}

	#[test]
	fn relative_dependency_path_siblings_and_identity() {
		// Only "out" is shared, so all three remaining components climb.
		let path = relative_dependency_path(
			&Path::new("out/cli/rust/example"),
			&Path::new("out/rust/example"),
		);
		assert_eq!(path, "../../../rust/example");

		// A from-dir that already prefixes the target only descends.
		let nested = relative_dependency_path(
			&Path::new("codama/clients"),
			&Path::new("codama/clients/rust/example"),
		);
		assert_eq!(nested, "rust/example");

		// Shared roots with no remainder fall back to an explicit ".".
		assert_eq!(
			relative_dependency_path(&Path::new("a/b"), &Path::new("a/b")),
			"."
		);
	}

	fn output(status: ExitStatus, stdout: &[u8], stderr: &[u8]) -> BoundedOutput {
		BoundedOutput {
			status,
			stdout: stdout.to_vec(),
			stderr: stderr.to_vec(),
		}
	}

	fn default_generation_settings() -> BTreeMap<ClientLanguage, GenerationSettings> {
		[
			ClientLanguage::Cpi,
			ClientLanguage::Rust,
			ClientLanguage::RustKit,
			ClientLanguage::Typescript,
			ClientLanguage::Dart,
			ClientLanguage::CliRust,
			ClientLanguage::CliTs,
			ClientLanguage::CliDart,
		]
		.into_iter()
		.map(|language| {
			(
				language,
				GenerationSettings {
					mode: GenerationMode::Auto,
					scaffold: true,
				},
			)
		})
		.collect()
	}

	fn empty_plan(npx: impl Into<String>) -> GenerationPlan {
		GenerationPlan {
			programs: Vec::new(),
			override_idl_names: false,
			cpi_package_names: BTreeMap::new(),
			idls_dir: PathBuf::from("idl"),
			rust_out: PathBuf::from("rust"),
			rust_kit_out: PathBuf::from("rust-kit"),
			cpi_out: PathBuf::from("cpi"),
			typescript_out: PathBuf::from("typescript"),
			dart_out: PathBuf::from("dart"),
			cli_rust_out: PathBuf::from("cli-rust"),
			cli_ts_out: PathBuf::from("cli-ts"),
			cli_dart_out: PathBuf::from("cli-dart"),
			clients: BTreeSet::new(),
			generation: default_generation_settings(),
			npx: npx.into(),
			project_root: PathBuf::from("workspace"),
			workspace_root: std::cell::OnceCell::new(),
		}
	}

	/// Write a scaffold manifest under `dir`, creating the directory first.
	///
	/// Both writes stay single-expression so the panic closures share an
	/// executed line with their call.
	fn write_manifest(dir: &Path, name: &str, contents: String) {
		std::fs::create_dir_all(dir).unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let path = dir.join(name);
		let written = std::fs::write(path, contents);
		written.unwrap_or_else(|error| panic!("failed to write manifest: {error}"));
	}

	#[test]
	fn configured_outputs_outside_the_workspace_are_refused_per_language() {
		// The worktree root Git reports is absolute, drive included on Windows,
		// and each target is absolutized the same way.
		let workspace = absolute_path(Path::new("/work/repo")).unwrap_or_else(|e| panic!("{e}"));
		let target = |path: PathBuf| {
			GeneratedClientTarget {
				language: ClientLanguage::Typescript,
				path,
				mode: GenerationMode::Auto,
			}
		};
		let inside = [target(workspace.join("clients/typescript"))];
		let outside = [target(workspace.with_file_name("other").join("typescript"))];

		reject_outside_workspace(&workspace, &inside).unwrap_or_else(|e| panic!("inside: {e}"));
		let error = reject_outside_workspace(&workspace, &outside)
			.expect_err("a target outside the workspace must be refused");
		assert!(matches!(error, CodamaError::UnsafeOutput { ref reason, .. }
				if reason.contains("Git worktree") && reason.contains("--output")));
	}

	#[test]
	fn paths_are_absolutized_against_the_working_directory() {
		let current = std::env::current_dir().unwrap_or_else(|error| panic!("{error}"));
		let relative = Path::new("codama/clients/typescript");

		let resolved = absolute_path(relative).unwrap_or_else(|error| panic!("{error}"));

		assert_eq!(resolved, current.join(relative));
		// A path that climbs out of a directory resolves to where it lands, so
		// a containment check sees the destination and not the detour.
		assert_eq!(
			absolute_path(&current.join("clients/../../outside")).unwrap_or_else(|e| panic!("{e}")),
			current.with_file_name("outside")
		);
		// An empty path names nothing to resolve.
		assert!(matches!(
			absolute_path(Path::new("")),
			Err(CodamaError::CreateDir { .. })
		));
	}

	fn snapshots(roots: &[PathBuf]) -> Vec<FileSnapshot> {
		snapshot_client_trees(roots, dart_client_error).unwrap_or_else(|e| panic!("{e}"))
	}

	#[test]
	fn post_render_additions_are_recorded_in_each_client_manifest() {
		let temp = tempfile::TempDir::new().unwrap_or_else(|error| panic!("{error}"));
		let roots = [temp.path().join("client")];
		let manifest = roots[0].join(".pina-generated.json");

		let before = snapshots(&roots);
		std::fs::create_dir_all(&roots[0]).unwrap_or_else(|error| panic!("{error}"));
		std::fs::write(roots[0].join("helpers.ts"), "").unwrap_or_else(|error| panic!("{error}"));
		record_added_files(&roots, before, dart_client_error).unwrap_or_else(|e| panic!("{e}"));

		let recorded = std::fs::read_to_string(&manifest).unwrap_or_else(|error| panic!("{error}"));
		assert!(
			recorded.contains("\"helpers.ts\""),
			"unexpected record: {recorded}"
		);
	}

	#[test]
	fn unreadable_client_roots_fail_as_the_step_that_needed_them() {
		let temp = tempfile::TempDir::new().unwrap_or_else(|error| panic!("{error}"));
		// A regular file where a client root belongs cannot be listed.
		let roots = [temp.path().join("client")];
		std::fs::write(&roots[0], "").unwrap_or_else(|error| panic!("{error}"));

		let javascript = snapshot_client_trees(&roots, harden_javascript_error);
		let dart = snapshot_client_trees(&roots, dart_client_error);

		assert!(matches!(
			javascript,
			Err(CodamaError::HardenJavaScript { .. })
		));
		assert!(matches!(dart, Err(CodamaError::DartClient { .. })));
	}

	#[test]
	fn additions_that_cannot_be_listed_or_recorded_fail_generation() {
		let temp = tempfile::TempDir::new().unwrap_or_else(|error| panic!("{error}"));
		let vanished = [temp.path().join("vanished")];
		let blocked = [temp.path().join("blocked")];
		// A directory where the manifest file belongs makes the record fail.
		let blocker = blocked[0].join(".pina-generated.json");
		std::fs::create_dir_all(&blocker).unwrap_or_else(|error| panic!("{error}"));

		// The first root never appears, so its additions cannot be listed.
		let unlisted = record_added_files(&vanished, snapshots(&vanished), dart_client_error);
		let unrecorded = record_added_files(&blocked, snapshots(&blocked), dart_client_error);

		assert!(matches!(unlisted, Err(CodamaError::DartClient { .. })));
		assert!(matches!(unrecorded, Err(CodamaError::DartClient { .. })));
	}

	fn write_kit_manifest(dir: &Path, kit_range: &str) {
		write_manifest(
			dir,
			"package.json",
			format!(r#"{{"peerDependencies": {{"@solana/kit": "{kit_range}"}}}}"#),
		);
	}

	#[test]
	fn stale_kit_scaffold_fails_with_the_manifest_range_named() {
		let temp =
			tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let client = temp.path().join("counter_program");
		write_kit_manifest(&client, "^7.0.0");

		let error = verify_typescript_scaffold_kit_major(
			&client,
			GenerationSettings {
				mode: GenerationMode::Auto,
				scaffold: true,
			},
		)
		.expect_err("a Kit 7 scaffold must block regeneration");

		assert!(
			matches!(
				error,
				CodamaError::StaleKitScaffold {
					ref range,
					ecosystem: "TypeScript",
					ref minimum,
					..
				} if range == "`@solana/kit` ^7.0.0" && minimum == "8"
			),
			"unexpected error: {error}"
		);
		assert!(
			error
				.to_string()
				.contains("never rewrites an existing scaffold"),
			"the error must explain why the manifest is not updated: {error}"
		);
	}

	#[test]
	fn fresh_and_current_kit_scaffolds_pass_the_guard() {
		let temp =
			tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let settings = GenerationSettings {
			mode: GenerationMode::Auto,
			scaffold: true,
		};

		// A missing manifest is a fresh scaffold or a `--no-scaffold` target.
		assert!(
			verify_typescript_scaffold_kit_major(&temp.path().join("missing"), settings).is_ok(),
			"missing manifest must pass"
		);

		let current = temp.path().join("current");
		write_kit_manifest(&current, "^8.3.0");
		assert!(
			verify_typescript_scaffold_kit_major(&current, settings).is_ok(),
			"current manifest must pass"
		);

		// A user-raised pin is respected, never rewritten or rejected.
		let raised = temp.path().join("raised");
		write_kit_manifest(&raised, "^9.0.0");
		assert!(
			verify_typescript_scaffold_kit_major(&raised, settings).is_ok(),
			"raised manifest must pass"
		);

		// A dependency-section pin is checked too.
		let dependency = temp.path().join("dependency");
		write_manifest(
			&dependency,
			"package.json",
			r#"{"dependencies": {"@solana/kit": "^7.2.0"}}"#.to_owned(),
		);
		assert!(matches!(
			verify_typescript_scaffold_kit_major(&dependency, settings),
			Err(CodamaError::StaleKitScaffold { .. })
		));
	}

	#[test]
	fn unreadable_and_rangeless_kit_pins_are_not_policed() {
		let temp =
			tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let settings = GenerationSettings {
			mode: GenerationMode::Auto,
			scaffold: true,
		};

		// Directory names must stay legal on every platform CI tests; `*`
		// is a valid macOS filename but not a Windows one.
		for (name, range) in [("workspace_star", "workspace:*"), ("star", "*")] {
			let client = temp.path().join(name);
			write_kit_manifest(&client, range);
			assert!(
				verify_typescript_scaffold_kit_major(&client, settings).is_ok(),
				"range {range} must pass"
			);
		}

		// A scaffold that does not pin `@solana/kit` at all has nothing to
		// police, even though the manifest itself parses.
		let kit_less = temp.path().join("kit_less");
		write_manifest(
			&kit_less,
			"package.json",
			r#"{"name": "js-client"}"#.to_owned(),
		);
		assert!(
			verify_typescript_scaffold_kit_major(&kit_less, settings).is_ok(),
			"kit-less manifest must pass"
		);

		let malformed = temp.path().join("malformed");
		write_manifest(&malformed, "package.json", "not json".to_owned());
		assert!(
			verify_typescript_scaffold_kit_major(&malformed, settings).is_ok(),
			"malformed manifest must pass"
		);
	}

	#[test]
	fn overwrite_mode_skips_the_kit_scaffold_guard() {
		let temp =
			tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let client = temp.path().join("counter_program");
		write_kit_manifest(&client, "^6.10.0");

		assert!(
			verify_typescript_scaffold_kit_major(
				&client,
				GenerationSettings {
					mode: GenerationMode::Overwrite,
					scaffold: true,
				},
			)
			.is_ok(),
			"overwrite must skip the guard"
		);
	}

	/// Write a pubspec that declares a Kit package in the nested form, which
	/// carries its range on a separate `version:` line.
	fn write_nested_pubspec(dir: &Path, range: &str) {
		write_manifest(
			dir,
			"pubspec.yaml",
			format!(
				"name: example_client\ndependencies:\n  solana_kit_accounts:\n    hosted: https://example.invalid\n    version: {range}\n"
			),
		);
	}

	fn write_dart_pubspec(dir: &Path, kit_line: &str) {
		write_manifest(
			dir,
			"pubspec.yaml",
			format!("name: example_client\ndependencies:\n  meta: ^1.16.0\n{kit_line}\n"),
		);
	}

	#[test]
	fn stale_dart_kit_scaffold_fails_with_the_pubspec_range_named() {
		let temp =
			tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let client = temp.path().join("dart");
		write_dart_pubspec(&client, "  solana_kit_accounts: ^0.8.0");

		let error = verify_dart_scaffold_kit_range(
			&client.join("pubspec.yaml"),
			GenerationSettings {
				mode: GenerationMode::Auto,
				scaffold: true,
			},
		)
		.expect_err("a Kit Dart 0.8 scaffold must block regeneration");

		assert!(
			matches!(
				error,
				CodamaError::StaleKitScaffold {
					ecosystem: "Dart",
					ref range,
					ref minimum,
					..
				} if range == "solana_kit_accounts: ^0.8.0" && minimum == "0.11"
			),
			"unexpected error: {error}"
		);
		assert!(
			error.to_string().contains("Dart"),
			"the error must name the ecosystem: {error}"
		);
	}

	#[test]
	fn current_dart_kit_ranges_pass_the_guard() {
		let temp =
			tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let settings = GenerationSettings {
			mode: GenerationMode::Auto,
			scaffold: true,
		};

		// A missing pubspec is a fresh target or a `--no-scaffold` layout.
		assert!(
			verify_dart_scaffold_kit_range(&temp.path().join("missing/pubspec.yaml"), settings)
				.is_ok(),
			"missing pubspec must pass"
		);

		let client = temp.path().join("dart");
		write_dart_pubspec(&client, "  solana_kit_accounts: \">=0.11.2 <1.0.0\"");
		assert!(
			verify_dart_scaffold_kit_range(&client.join("pubspec.yaml"), settings).is_ok(),
			"current pubspec must pass"
		);

		// A user-raised floor is respected, never rewritten or rejected.
		let raised = temp.path().join("raised_dart");
		write_dart_pubspec(&raised, "  solana_kit_accounts: \">=0.12.0 <1.0.0\"");
		assert!(
			verify_dart_scaffold_kit_range(&raised.join("pubspec.yaml"), settings).is_ok(),
			"raised pubspec must pass"
		);
	}

	#[test]
	fn rangeless_and_overwrite_dart_scaffolds_are_not_policed() {
		let temp =
			tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let settings = GenerationSettings {
			mode: GenerationMode::Auto,
			scaffold: true,
		};

		for (name, kit_line) in [
			("any", "  solana_kit_accounts: any"),
			("star", "  solana_kit_accounts: ^1.0.0"),
		] {
			let client = temp.path().join(name);
			write_dart_pubspec(&client, kit_line);
			assert!(
				verify_dart_scaffold_kit_range(&client.join("pubspec.yaml"), settings).is_ok(),
				"{kit_line} must pass"
			);
		}

		let client = temp.path().join("no_kit");
		write_dart_pubspec(&client, "  args: ^2.7.0");
		assert!(
			verify_dart_scaffold_kit_range(&client.join("pubspec.yaml"), settings).is_ok(),
			"kit-less pubspec must pass"
		);

		let overwrite = GenerationSettings {
			mode: GenerationMode::Overwrite,
			scaffold: true,
		};
		let client = temp.path().join("overwrite");
		write_dart_pubspec(&client, "  solana_kit_accounts: ^0.8.0");
		assert!(
			verify_dart_scaffold_kit_range(&client.join("pubspec.yaml"), overwrite).is_ok(),
			"overwrite must skip the guard"
		);
	}

	fn write_rust_kit_manifest(dir: &Path, range: &str) {
		write_manifest(
			dir,
			"Cargo.toml",
			format!(
				"[package]\nname = \"example-kit-client\"\nversion = \"0.0.0\"\nedition = \
				 \"2024\"\n\n[dependencies]\nsolana_kit_core = {{ version = \"{range}\", \
				 default-features = false }}\n"
			),
		);
	}

	#[test]
	fn rust_kit_scaffold_guard_rejects_stale_solana_kit_core_pins() {
		let temp =
			tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let settings = GenerationSettings {
			mode: GenerationMode::Auto,
			scaffold: true,
		};
		let client = temp.path().join("counter_program");
		write_rust_kit_manifest(&client, "0.1.1");

		let error = verify_rust_kit_scaffold_kit_range(&client, settings)
			.expect_err("a Kit 0.1 scaffold must block regeneration");
		assert!(
			matches!(
				error,
				CodamaError::StaleKitScaffold {
					ecosystem: "rust-kit",
					ref range,
					ref minimum,
					..
				} if range.contains("solana_kit_core") && minimum == "0.2"
			),
			"unexpected error: {error}"
		);

		let current = temp.path().join("current");
		write_rust_kit_manifest(&current, "0.2.1");
		assert!(
			verify_rust_kit_scaffold_kit_range(&current, settings).is_ok(),
			"current rust-kit scaffold must pass"
		);

		let inline = temp.path().join("inline");
		write_manifest(
			&inline,
			"Cargo.toml",
			"[dependencies]\nsolana_kit_core = \"0.1.0\"\n".to_owned(),
		);
		assert!(matches!(
			verify_rust_kit_scaffold_kit_range(&inline, settings),
			Err(CodamaError::StaleKitScaffold { .. })
		));

		let missing = temp.path().join("missing");
		assert!(
			verify_rust_kit_scaffold_kit_range(&missing, settings).is_ok(),
			"missing rust-kit manifest must pass"
		);

		let overwrite = GenerationSettings {
			mode: GenerationMode::Overwrite,
			scaffold: true,
		};
		assert!(
			verify_rust_kit_scaffold_kit_range(&client, overwrite).is_ok(),
			"overwrite must skip the rust-kit guard"
		);

		assert_eq!(
			rust_kit_core_ranges(
				"[dependencies]\nsolana_kit_core = { version = \"^0.2.1\", default-features = false }\n"
			),
			vec![("solana_kit_core", "^0.2.1")]
		);
		assert_eq!(
			rust_kit_core_ranges("[dependencies]\nsolana_kit_core = \"0.2.1\"\n"),
			vec![("solana_kit_core", "0.2.1")]
		);
		assert_eq!(
			rust_kit_core_ranges(
				"[workspace.dependencies]\nsolana_kit_core = { version = '0.2.1' }\n"
			),
			vec![("solana_kit_core", "0.2.1")]
		);
		assert!(rust_kit_core_ranges("[package]\nname = \"x\"\n").is_empty());
		assert!(
			rust_kit_core_ranges(
				"[dependencies]\nsolana_kit_core = { path = \"../core\", default-features = false }\n"
			)
			.is_empty(),
			"path-only deps carry no version to police"
		);
		assert!(
			rust_kit_core_ranges(
				"[dependencies]\n# comment\nother_crate = \"1\"\nnot_kv\nsolana_kit_core = { version = bare }\n"
			)
			.is_empty(),
			"non-kit keys, bare versions, and non-assignments are ignored"
		);
		assert!(
			rust_kit_core_ranges("[dependencies.foo]\nbar = \"1\"\nsolana_kit_core = \"0.2.1\"\n")
				== vec![("solana_kit_core", "0.2.1")],
			"dotted dependency sections still scan following key/value lines"
		);
		assert_eq!(
			rust_kit_core_ranges(
				"[dependencies.solana_kit_core]\ndefault-features = false\nnot_kv\nversion = \"0.1.1\"\n"
			),
			vec![("solana_kit_core", "0.1.1")],
			"section-table form must read the version key"
		);
		assert_eq!(
			rust_kit_core_ranges("[workspace.dependencies.solana_kit_core]\nversion = '0.1.1'\n"),
			vec![("solana_kit_core", "0.1.1")],
			"workspace section-table form must read the version key"
		);
		assert!(
			rust_kit_core_ranges("[dependencies.solana_kit_core]\nversion = \"\"\n").is_empty(),
			"empty section-table versions are ignored"
		);
	}

	#[test]
	fn ranges_are_judged_by_what_they_can_resolve() {
		let kit_floor = (MINIMUM_GENERATED_KIT_MAJOR, 0);

		// Ceilings that stop below the floor.
		for rejected in ["^7.0.0", " ~6.10.0 ", ">=7 <8", "7.x"] {
			assert_eq!(
				range_reaches_floor(rejected, kit_floor),
				Some(false),
				"{rejected} must be rejected"
			);
		}

		// Ceilings that can reach it, including unions and bounded ranges.
		for accepted in [
			"^8.3.0",
			">=8",
			"8.x",
			"^8.3.0 || ^7.0.0",
			">=7 <9",
			">7.0.0",
		] {
			assert_eq!(
				range_reaches_floor(accepted, kit_floor),
				Some(true),
				"{accepted} must be accepted"
			);
		}

		// Ranges carrying no version are never policed.
		for unknown in ["workspace:*", "*", "latest", ""] {
			assert_eq!(
				range_reaches_floor(unknown, kit_floor),
				None,
				"{unknown} must be unjudged"
			);
		}
	}

	#[test]
	fn every_ceiling_shape_is_combined_by_its_tightest_bound() {
		let floor = (8, 0);

		// Upper bounds combine: the tighter of two ceilings wins. Each of
		// these windows spans 8.0 except the empty one.
		assert_eq!(range_reaches_floor(">=8 <=8", floor), Some(true));
		assert_eq!(range_reaches_floor("<9 <8.5", floor), Some(true));
		assert_eq!(range_reaches_floor(">=8 <8.5", floor), Some(true));
		assert_eq!(range_reaches_floor(">=8 <=7.9", floor), Some(false));

		// Exclusive upper bounds sit just below the version they name, so
		// `<=8` reaches the 8.0 floor while `<8` does not.
		assert_eq!(range_reaches_floor("<=8", floor), Some(true));
		assert_eq!(range_reaches_floor("<8", floor), Some(false));

		// Wildcards: `*` and `x` prove nothing, `x` as the major spans every
		// version, a wildcard minor spans its major, and a bare exact version
		// caps at itself.
		assert_eq!(range_reaches_floor("x", floor), None);
		assert_eq!(range_reaches_floor("x.1", floor), Some(true));
		assert_eq!(range_reaches_floor("8.x", floor), Some(true));
		assert_eq!(range_reaches_floor("7.x", floor), Some(false));
		assert_eq!(range_reaches_floor("8.1.2", floor), Some(true));
		assert_eq!(range_reaches_floor("~8.1", floor), Some(true));

		// Two inclusive caps: the lower one wins, in both orderings.
		assert_eq!(range_reaches_floor("<=9 <=8.5", floor), Some(true));
		assert_eq!(range_reaches_floor("<=8.5 <=7.5", floor), Some(false));

		// An inclusive cap tighter than an exclusive one wins, and the
		// reverse combination keeps the exclusive bound.
		assert_eq!(range_reaches_floor("<9 <=8.5", floor), Some(true));
		assert_eq!(range_reaches_floor("<7 <=8", floor), Some(false));
	}

	#[test]
	fn dart_ceilings_below_the_kit_floor_are_rejected() {
		let floor = MINIMUM_GENERATED_KIT_DART;

		// A capped range that excludes every release at the floor, even
		// though its own bound sits just below it.
		assert_eq!(range_reaches_floor(">0.10.0 <0.11.0", floor), Some(false));
		assert_eq!(range_reaches_floor("^0.10.0", floor), Some(false));

		// Ranges that reach the floor, and rangeless constraints.
		assert_eq!(range_reaches_floor(">=0.11.2 <1.0.0", floor), Some(true));
		assert_eq!(range_reaches_floor(">0.10.0", floor), Some(true));
		assert_eq!(range_reaches_floor("any", floor), None);
	}
	#[test]
	fn nested_pubspec_kit_dependencies_are_read_from_their_version_field() {
		let temp =
			tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let client = temp.path().join("dart");
		write_nested_pubspec(&client, "^0.8.0");

		let settings = GenerationSettings {
			mode: GenerationMode::Auto,
			scaffold: true,
		};
		assert!(
			matches!(
				verify_dart_scaffold_kit_range(&client.join("pubspec.yaml"), settings),
				Err(CodamaError::StaleKitScaffold { .. })
			),
			"a nested Kit 0.8 dependency must block regeneration"
		);

		// The same shape on the current range passes.
		write_nested_pubspec(&client, "\">=0.11.2 <1.0.0\"");
		assert!(
			verify_dart_scaffold_kit_range(&client.join("pubspec.yaml"), settings).is_ok(),
			"a nested current dependency must pass"
		);
	}

	#[test]
	fn generated_dart_sdk_floor_matches_the_kit_requirement() {
		// Solana Kit Dart 0.10 requires Dart ^3.13.0, so neither generated
		// manifest may advertise an older SDK. Both templates embed the same
		// SDK floor, which the render script carries as a literal.
		let floors = CLIENT_RENDER_SCRIPT
			.match_indices("sdk: \">=3.13.0 <4.0.0\"")
			.count();

		assert_eq!(
			floors, 2,
			"the Dart client and Dart CLI scaffolds must both floor their SDK at 3.13"
		);
	}

	#[test]
	fn quoted_dart_ranges_are_stripped_before_parsing() {
		let temp =
			tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let client = temp.path().join("dart");
		write_dart_pubspec(&client, "  solana_kit_accounts: '^0.8.0'");

		assert!(matches!(
			verify_dart_scaffold_kit_range(
				&client.join("pubspec.yaml"),
				GenerationSettings {
					mode: GenerationMode::Auto,
					scaffold: true,
				},
			),
			Err(CodamaError::StaleKitScaffold { .. })
		));
	}

	#[cfg(unix)]
	fn exit_status(code: i32) -> ExitStatus {
		use std::os::unix::process::ExitStatusExt;

		ExitStatus::from_raw(code << 8)
	}

	#[cfg(windows)]
	fn exit_status(code: i32) -> ExitStatus {
		use std::os::windows::process::ExitStatusExt;

		ExitStatus::from_raw(code as u32)
	}

	#[test]
	fn command_failure_prefers_stderr_then_stdout() {
		let stderr = command_error(
			"renderer".to_owned(),
			&output(exit_status(2), b"stdout", b"stderr"),
		)
		.to_string();
		let stdout = command_error(
			"renderer".to_owned(),
			&output(exit_status(3), b"stdout", b""),
		)
		.to_string();
		let empty =
			command_error("renderer".to_owned(), &output(exit_status(4), b"", b"")).to_string();

		assert!(stderr.contains("stderr"));
		assert!(!stderr.contains("stdout"));
		assert!(stdout.contains("stdout"));
		assert!(empty.contains("status 4"));
	}

	#[test]
	fn command_failure_escapes_untrusted_terminal_controls() {
		let error = command_error(
			"renderer".to_owned(),
			&output(exit_status(2), b"", b"first\n\t\x1b[31msecond\xff\r\n"),
		)
		.to_string();

		assert!(error.contains("first\\n\\t\\u{1b}[31msecond�"));
		assert!(!error.chars().any(char::is_control));
	}

	#[test]
	fn bounded_reader_keeps_only_the_tail() {
		let bytes = vec![b'a'; 20 * 1024];
		let captured = read_tail(Cursor::new(bytes))
			.unwrap_or_else(|error| panic!("failed to capture output: {error}"));

		assert_eq!(captured.len(), 16 * 1024);
		assert!(captured.iter().all(|byte| *byte == b'a'));
	}

	#[test]
	fn bounded_runner_captures_stdout_and_stderr() {
		#[cfg(windows)]
		let mut command = {
			let mut command = Command::new("cmd");
			command.args(["/C", "echo stdout & echo stderr 1>&2 & exit /B 7"]);
			command
		};
		#[cfg(not(windows))]
		let mut command = {
			let mut command = Command::new("sh");
			command.args(["-c", "printf stdout; printf stderr >&2; exit 7"]);
			command
		};
		let captured = run_bounded(&mut command, None)
			.unwrap_or_else(|error| panic!("failed to run command: {error}"));

		assert_eq!(captured.status.code(), Some(7));
		assert_eq!(captured.stdout.trim_ascii_end(), b"stdout");
		assert!(String::from_utf8_lossy(&captured.stderr).contains("stderr"));
	}

	#[cfg(unix)]
	#[test]
	fn bounded_runner_preserves_failure_when_the_child_closes_stdin() {
		let mut command = Command::new("sh");
		command.args(["-c", "printf 'renderer failed' >&2; exit 9"]);
		let input = vec![b'x'; 1024 * 1024];
		let captured = run_bounded(&mut command, Some(&input))
			.unwrap_or_else(|error| panic!("failed to run command: {error}"));

		assert_eq!(captured.status.code(), Some(9));
		assert!(String::from_utf8_lossy(&captured.stderr).contains("renderer failed"));
	}

	#[test]
	fn stdin_writer_only_ignores_a_closed_child_pipe() {
		assert!(allow_closed_stdin(Ok(())).is_ok());
		assert!(
			allow_closed_stdin(Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe))).is_ok()
		);

		let error = allow_closed_stdin(Err(std::io::Error::from(
			std::io::ErrorKind::PermissionDenied,
		)))
		.expect_err("unrelated stdin errors must be preserved");
		assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
	}

	#[test]
	fn selected_output_directories_follow_requested_clients() {
		let plan = GenerationPlan {
			programs: Vec::new(),
			override_idl_names: false,
			cpi_package_names: BTreeMap::new(),
			idls_dir: PathBuf::from("idl"),
			rust_out: PathBuf::from("rust"),
			rust_kit_out: PathBuf::from("rust-kit"),
			cpi_out: PathBuf::from("cpi"),
			typescript_out: PathBuf::from("typescript"),
			dart_out: PathBuf::from("dart"),
			cli_rust_out: PathBuf::from("cli-rust"),
			cli_ts_out: PathBuf::from("cli-ts"),
			cli_dart_out: PathBuf::from("cli-dart"),
			clients: [
				ClientLanguage::Cpi,
				ClientLanguage::Rust,
				ClientLanguage::RustKit,
				ClientLanguage::Typescript,
				ClientLanguage::Dart,
			]
			.into_iter()
			.collect(),
			generation: default_generation_settings(),
			npx: "npx".to_owned(),
			project_root: PathBuf::from("workspace"),
			workspace_root: std::cell::OnceCell::new(),
		};

		assert_eq!(
			selected_output_dirs(&plan),
			vec![
				Path::new("rust"),
				Path::new("rust-kit"),
				Path::new("cpi"),
				Path::new("typescript"),
				Path::new("dart")
			]
		);
		assert_eq!(
			renderer_output(&plan, ClientLanguage::Cpi),
			Path::new("cpi")
		);
		assert_eq!(
			renderer_output(&plan, ClientLanguage::RustKit),
			Path::new("rust-kit")
		);
		assert_eq!(
			renderer_output(&plan, ClientLanguage::Rust),
			Path::new("rust")
		);
	}

	#[cfg(unix)]
	#[test]
	fn client_runner_reports_spawn_and_renderer_failures() {
		let missing = empty_plan("definitely-missing-pina-renderer-command");
		let idls = [PathBuf::from("program.json")];
		assert!(matches!(
			run_client_generation(&missing, ClientLanguage::Typescript, &idls),
			Err(CodamaError::RunCommand { .. })
		));

		let temp =
			tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let script = temp.path().join("node");
		crate::test_support::write_executable(
			&script,
			"#!/bin/sh\nprintf 'renderer failed' >&2\nexit 9\n",
		)
		.unwrap();
		let failing = empty_plan(script.to_string_lossy());
		let error = run_client_generation(&failing, ClientLanguage::Dart, &idls)
			.expect_err("renderer failure should be reported");

		assert!(error.to_string().contains("renderer failed"));
		let node_output = run_client_generation_with_node(
			&failing,
			ClientLanguage::Typescript,
			&idls,
			script.as_os_str(),
		)
		.unwrap_or_else(|error| panic!("failed to run fake node: {error}"));
		assert_eq!(node_output.status.code(), Some(9));
		assert!(matches!(
			run_client_generation_with_node(
				&failing,
				ClientLanguage::Typescript,
				&idls,
				OsStr::new("definitely-missing-node"),
			),
			Err(CodamaError::RunCommand { .. })
		));
	}

	/// The exact packages are pinned here so a toolchain bump that changes
	/// which `@solana/kit` major fresh scaffolds receive cannot land
	/// silently.
	#[test]
	fn pinned_codama_packages_target_the_kit_8_line() {
		assert_eq!(CODAMA_PACKAGE, "codama@1.11.0");
		assert_eq!(RENDERERS_JS_PACKAGE, "@codama/renderers-js@2.5.0");
		assert_eq!(RENDERERS_DART_PACKAGE, "codama-renderers-dart@0.5.6");
		assert_eq!(
			RENDERERS_RUST_SOLANA_KIT_PACKAGE,
			"codama-renderers-rust-solana-kit@0.2.1"
		);
		assert_eq!(MINIMUM_GENERATED_KIT_RUST, (0, 2));
	}

	#[test]
	fn rust_kit_prepare_strips_struct_field_defaults_before_create_from_json() {
		let rust_kit = CLIENT_RENDER_SCRIPT
			.find("if (renderer === \"rust-kit\")")
			.expect("rust-kit branch");
		let create_from_json = CLIENT_RENDER_SCRIPT
			.find("const codama = createFromJson(json);")
			.expect("createFromJson for other renderers");
		assert!(
			rust_kit < create_from_json,
			"rust-kit must prepare plain JSON without createFromJson expansion"
		);
		assert!(
			CLIENT_RENDER_SCRIPT.contains("structFieldTypeNode")
				&& CLIENT_RENDER_SCRIPT.contains("defaultValueStrategy"),
			"prepare must drop Pina struct field defaults the Kit engine rejects"
		);
		assert!(
			CLIENT_RENDER_SCRIPT.contains("type.endian === \"be\""),
			"account discriminator rewrite must honor big-endian number types"
		);
	}

	#[test]
	fn rust_kit_client_root_points_at_the_kit_output() {
		let plan = GenerationPlan {
			programs: Vec::new(),
			override_idl_names: false,
			cpi_package_names: BTreeMap::new(),
			idls_dir: PathBuf::from("idl"),
			rust_out: PathBuf::from("rust"),
			rust_kit_out: PathBuf::from("rust-kit"),
			cpi_out: PathBuf::from("cpi"),
			typescript_out: PathBuf::from("typescript"),
			dart_out: PathBuf::from("dart"),
			cli_rust_out: PathBuf::from("cli-rust"),
			cli_ts_out: PathBuf::from("cli-ts"),
			cli_dart_out: PathBuf::from("cli-dart"),
			clients: BTreeSet::from([ClientLanguage::RustKit]),
			generation: default_generation_settings(),
			npx: "npx".to_owned(),
			project_root: PathBuf::from("workspace"),
			workspace_root: std::cell::OnceCell::new(),
		};
		assert_eq!(
			client_root(&plan, ClientLanguage::RustKit),
			Path::new("rust-kit")
		);
		assert_eq!(client_root(&plan, ClientLanguage::Rust), Path::new("cpi"));
	}

	#[test]
	fn renderer_command_helpers_cover_each_language() {
		let renderer_cli = renderer_cli_package();
		for (language, package) in [
			(ClientLanguage::Cpi, CODAMA_PACKAGE),
			(ClientLanguage::Rust, CODAMA_PACKAGE),
			(ClientLanguage::CliRust, CODAMA_PACKAGE),
			(ClientLanguage::Typescript, RENDERERS_JS_PACKAGE),
			(ClientLanguage::Dart, RENDERERS_DART_PACKAGE),
			(ClientLanguage::RustKit, RENDERERS_RUST_SOLANA_KIT_PACKAGE),
			(ClientLanguage::CliTs, renderer_cli.as_str()),
			(ClientLanguage::CliDart, renderer_cli.as_str()),
		] {
			let mut npx = Command::new("npx");
			add_npx_renderer_package(&mut npx, language);
			assert_eq!(
				npx.get_args().collect::<Vec<_>>(),
				[OsStr::new("-p"), OsStr::new(package)],
			);

			let mut pnpm = Command::new("pnpm");
			add_pnpm_renderer_package(&mut pnpm, language);
			assert_eq!(
				pnpm.get_args().collect::<Vec<_>>(),
				[OsStr::new("--package"), OsStr::new(package)],
			);
		}
	}

	#[test]
	fn renderer_cli_package_tracks_the_published_npm_version() {
		let manifest: serde_json::Value = serde_json::from_str(include_str!(
			"../../../packages/codama-renderer-cli/package.json"
		))
		.expect("renderer package manifest is valid JSON");
		let published = manifest["version"]
			.as_str()
			.expect("renderer package manifest declares a version");

		assert_eq!(
			renderer_cli_package(),
			format!("@pina-rs/codama-renderer-cli@{published}")
		);
	}

	#[test]
	fn renderer_rejects_an_empty_idl_set_without_spawning() {
		assert!(matches!(
			run_client_generation(
				&empty_plan("definitely-missing-pina-renderer-command"),
				ClientLanguage::Typescript,
				&[],
			),
			Err(CodamaError::NoPrograms)
		));
	}

	#[test]
	fn cpi_renderer_failures_preserve_the_output_path() {
		let temp =
			tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let output = temp.path().join("blocked-cpi");
		std::fs::write(&output, b"not a directory").expect("failed to write blocking file");
		let root = RootNode::new(codama_nodes::ProgramNode::default());
		let error = render_cpi_client(&root, &output, &CpiRenderConfig::default())
			.expect_err("blocked output directory should fail");

		assert!(matches!(error, CodamaError::RenderCpi { path, .. } if path == output));
	}

	#[test]
	fn create_directory_error_preserves_the_target() {
		let error = create_dir_error(Path::new("clients"), std::io::Error::other("failure"));

		assert!(matches!(error, CodamaError::CreateDir { .. }));
		let temp =
			tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let file = temp.path().join("file");
		std::fs::write(&file, b"blocked")
			.unwrap_or_else(|error| panic!("failed to create blocking file: {error}"));
		assert!(matches!(
			create_output_dir(&file),
			Err(CodamaError::CreateDir { .. })
		));
	}

	#[test]
	fn generation_target_modes_enforce_destination_state_and_renderer_mapping() {
		let temp =
			tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let nonempty = temp.path().join("nonempty");
		std::fs::create_dir_all(&nonempty)
			.unwrap_or_else(|error| panic!("failed to create destination: {error}"));
		std::fs::write(nonempty.join("keep"), "keep")
			.unwrap_or_else(|error| panic!("failed to populate destination: {error}"));
		assert!(matches!(
			validate_generation_target(
				&nonempty,
				GenerationSettings {
					mode: GenerationMode::Create,
					scaffold: true,
				},
			),
			Err(CodamaError::InvalidGenerationState { .. })
		));

		let empty = temp.path().join("empty");
		std::fs::create_dir_all(&empty)
			.unwrap_or_else(|error| panic!("failed to create empty destination: {error}"));
		assert!(matches!(
			validate_generation_target(
				&empty,
				GenerationSettings {
					mode: GenerationMode::Update,
					scaffold: true,
				},
			),
			Err(CodamaError::InvalidGenerationState { .. })
		));

		let missing = temp.path().join("missing");
		validate_generation_target(
			&missing,
			GenerationSettings {
				mode: GenerationMode::Overwrite,
				scaffold: false,
			},
		)
		.unwrap_or_else(|error| panic!("missing overwrite target should be safe: {error}"));

		let git_tree = temp.path().join("git-tree");
		std::fs::create_dir_all(git_tree.join(".git"))
			.unwrap_or_else(|error| panic!("failed to create Git marker: {error}"));
		assert!(matches!(
			validate_generation_target(
				&git_tree,
				GenerationSettings {
					mode: GenerationMode::Overwrite,
					scaffold: true,
				},
			),
			Err(CodamaError::UnsafeOutput { .. })
		));

		let file = temp.path().join("file");
		std::fs::write(&file, "file")
			.unwrap_or_else(|error| panic!("failed to create file fixture: {error}"));
		assert!(
			!destination_is_empty(&file)
				.unwrap_or_else(|error| panic!("file state should be observable: {error}"))
		);

		for (mode, rust, cpi) in [
			(
				GenerationMode::Auto,
				RustRenderMode::Auto,
				CpiRenderMode::Auto,
			),
			(
				GenerationMode::Create,
				RustRenderMode::Create,
				CpiRenderMode::Create,
			),
			(
				GenerationMode::Update,
				RustRenderMode::Update,
				CpiRenderMode::Update,
			),
			(
				GenerationMode::Overwrite,
				RustRenderMode::Overwrite,
				CpiRenderMode::Overwrite,
			),
		] {
			assert_eq!(rust_render_mode(mode), rust);
			assert_eq!(cpi_render_mode(mode), cpi);
		}
	}

	#[cfg(unix)]
	#[test]
	fn generation_plan_reports_javascript_hardening_failures() {
		let temp =
			tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let temp_root = std::fs::canonicalize(temp.path())
			.unwrap_or_else(|error| panic!("failed to canonicalize temp dir: {error}"));
		// A fake `node` that succeeds without rendering anything, so the plan
		// reaches client hardening with no generated tree to walk.
		let node = temp_root.join("node");
		crate::test_support::write_executable(&node, "#!/bin/sh\nexit 0\n").unwrap();

		let program =
			Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/hello_solana_program");
		let mut plan = empty_plan(node.to_string_lossy().into_owned());
		plan.idls_dir = temp_root.join("idls");
		plan.typescript_out = temp_root.join("typescript");
		plan.programs = vec![("hello_solana_program".to_owned(), program)];
		plan.clients.insert(ClientLanguage::Typescript);

		let error = generate_plan(&plan)
			.expect_err("missing generated client trees must fail JavaScript hardening");
		assert!(
			matches!(error, CodamaError::HardenJavaScript { .. }),
			"unexpected error: {error}"
		);
	}

	#[test]
	fn generation_plan_renders_cli_rust_clients_from_fresh_idls() {
		let temp =
			tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let temp_root = std::fs::canonicalize(temp.path())
			.unwrap_or_else(|error| panic!("failed to canonicalize temp dir: {error}"));
		let program =
			Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/hello_solana_program");
		let mut plan = empty_plan("npx");
		plan.idls_dir = temp_root.join("idls");
		plan.rust_out = temp_root.join("rust");
		plan.cli_rust_out = temp_root.join("cli-rust");
		plan.programs = vec![("hello_solana_program".to_owned(), program)];
		plan.clients.insert(ClientLanguage::CliRust);

		let idl_paths =
			generate_plan(&plan).unwrap_or_else(|error| panic!("generation failed: {error}"));
		assert_eq!(
			idl_paths,
			vec![plan.idls_dir.join("hello_solana_program.json")]
		);

		// The scaffolded manifest pins the relative rust-client path, proving
		// the CliRust loop rendered with the conventional `../../rust` target.
		let manifest = std::fs::read_to_string(
			plan.cli_rust_out
				.join("hello_solana_program")
				.join("Cargo.toml"),
		)
		.unwrap_or_else(|error| panic!("scaffolded manifest: {error}"));
		assert!(
			manifest.contains(
				"hello-solana-program-client = { path = \"../../rust/hello_solana_program\" }",
			),
			"unexpected manifest:\n{manifest}"
		);
	}

	#[cfg(unix)]
	#[test]
	fn destination_state_reports_unreadable_paths() {
		use std::os::unix::fs::PermissionsExt;

		let temp =
			tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let blocked = temp.path().join("blocked");
		std::fs::create_dir_all(&blocked)
			.unwrap_or_else(|error| panic!("failed to create blocked parent: {error}"));
		std::fs::set_permissions(&blocked, std::fs::Permissions::from_mode(0o000))
			.unwrap_or_else(|error| panic!("failed to block parent: {error}"));
		let result = destination_is_empty(&blocked.join("child"));
		std::fs::set_permissions(&blocked, std::fs::Permissions::from_mode(0o700))
			.unwrap_or_else(|error| panic!("failed to restore parent: {error}"));

		assert!(matches!(result, Err(CodamaError::CreateDir { .. })));
	}

	#[test]
	fn generation_plan_reports_directory_and_idl_failures() {
		let temp =
			tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let temp_root = std::fs::canonicalize(temp.path())
			.unwrap_or_else(|error| panic!("failed to canonicalize temp dir: {error}"));
		let blocked_idls = temp_root.join("blocked-idls");
		std::fs::write(&blocked_idls, b"file")
			.unwrap_or_else(|error| panic!("failed to block IDL directory: {error}"));
		let mut plan = empty_plan("npx");
		plan.idls_dir = blocked_idls;
		let error = generate_plan(&plan).expect_err("blocked Rust output should fail");
		assert!(
			matches!(error, CodamaError::CreateDir { .. }),
			"unexpected error: {error}"
		);

		plan.idls_dir = temp_root.join("idls");
		plan.rust_out = temp_root.join("blocked-rust");
		plan.clients.insert(ClientLanguage::Rust);
		std::fs::write(&plan.rust_out, b"file")
			.unwrap_or_else(|error| panic!("failed to block Rust directory: {error}"));
		let error = generate_plan(&plan).expect_err("blocked Rust output should fail");
		assert!(
			matches!(error, CodamaError::UnsafeOutput { .. }),
			"unexpected error: {error}"
		);

		plan.clients.clear();
		plan.programs = vec![("missing".to_owned(), temp_root.join("missing-program"))];
		assert!(matches!(
			generate_plan(&plan),
			Err(CodamaError::GenerateIdl { .. })
		));
	}

	#[test]
	fn generation_plan_reports_idl_write_and_rust_render_failures() {
		let temp =
			tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let temp_root = std::fs::canonicalize(temp.path())
			.unwrap_or_else(|error| panic!("failed to canonicalize temp dir: {error}"));
		let program =
			Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/hello_solana_program");
		let mut plan = empty_plan("npx");
		plan.idls_dir = temp_root.join("idls");
		plan.programs = vec![("hello_solana_program".to_owned(), program)];
		std::fs::create_dir_all(plan.idls_dir.join("hello_solana_program.json"))
			.unwrap_or_else(|error| panic!("failed to block IDL output: {error}"));
		assert!(matches!(
			generate_plan(&plan),
			Err(CodamaError::WriteIdl { .. })
		));

		std::fs::remove_dir_all(&plan.idls_dir)
			.unwrap_or_else(|error| panic!("failed to clear IDL output: {error}"));
		let blocked_rust = temp_root.join("blocked-rust");
		std::fs::write(&blocked_rust, b"not a dir").expect("failed to write blocking file");
		let root = RootNode::new(codama_nodes::ProgramNode::default());
		assert!(matches!(
			render_rust_client(&root, &blocked_rust, &RenderConfig::default()),
			Err(CodamaError::RenderRust { .. })
		));

		let idl_file = temp_root.join("unchanged.json");
		write_idl_atomic(&idl_file, b"{\"kind\":\"rootNode\"}").expect("initial write failed");
		write_idl_atomic(&idl_file, b"{\"kind\":\"rootNode\"}").expect("unchanged rewrite failed");
		write_idl_atomic(&idl_file, b"{\"kind\":\"updated\"}").expect("changed rewrite failed");
		assert_eq!(
			std::fs::read(&idl_file).expect("read failed"),
			b"{\"kind\":\"updated\"}"
		);
	}

	#[cfg(unix)]
	#[test]
	fn command_failure_preserves_signal_status() {
		use std::os::unix::process::ExitStatusExt;

		let output = BoundedOutput {
			status: ExitStatus::from_raw(15),
			stdout: Vec::new(),
			stderr: Vec::new(),
		};
		let error = command_error("renderer".to_owned(), &output);
		let message = error.to_string();

		assert!(message.contains("signal"));
		assert!(message.contains("15"));
		assert!(message.contains("-1"));
	}

	#[cfg(unix)]
	#[test]
	fn render_target_rejects_a_symlinked_prefix_and_target() {
		use std::os::unix::fs::symlink;

		let temp =
			tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let temp_root =
			std::fs::canonicalize(temp.path()).expect("temporary directory should resolve");
		let real = temp_root.join("real");
		let link = temp_root.join("link");
		std::fs::create_dir_all(&real)
			.unwrap_or_else(|error| panic!("failed to create real dir: {error}"));
		symlink(&real, &link).unwrap_or_else(|error| panic!("failed to create symlink: {error}"));

		let prefix_error = validate_render_target(&link.join("generated"))
			.expect_err("symlinked prefixes should be rejected");
		let error = validate_render_target(&link).expect_err("symlink target should be rejected");

		assert!(prefix_error.to_string().contains("symbolic link"));
		assert!(error.to_string().contains("symbolic link"));
	}

	#[cfg(unix)]
	#[test]
	fn render_target_rejects_a_symlink_inside_the_output_tree() {
		use std::os::unix::fs::symlink;

		let temp =
			tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let temp_root =
			std::fs::canonicalize(temp.path()).expect("temporary directory should resolve");
		let output = temp_root.join("clients");
		let external = temp_root.join("external");
		std::fs::create_dir_all(&output)
			.unwrap_or_else(|error| panic!("failed to create output dir: {error}"));
		std::fs::create_dir_all(&external)
			.unwrap_or_else(|error| panic!("failed to create external dir: {error}"));
		symlink(&external, output.join("escape"))
			.unwrap_or_else(|error| panic!("failed to create symlink: {error}"));

		let error = validate_render_target(&output)
			.expect_err("a link inside the deletion boundary should be rejected");
		assert!(error.to_string().contains("escape"));
		assert!(
			validate_render_container(&output).is_ok(),
			"container validation must not walk sibling entries"
		);

		let blocking_file = temp_root.join("blocked");
		std::fs::write(&blocking_file, b"file").expect("blocking file should write");
		assert!(matches!(
			validate_render_container(&blocking_file),
			Err(CodamaError::UnsafeOutput { .. })
		));
	}

	#[test]
	fn render_target_rejects_filesystem_root() {
		#[cfg(windows)]
		let root = Path::new(r"C:\");
		#[cfg(not(windows))]
		let root = Path::new("/");
		let error = validate_render_target(root).expect_err("filesystem root should be rejected");

		assert!(error.to_string().contains("filesystem roots"));
	}

	#[test]
	fn render_target_reports_inspection_errors() {
		let temp =
			tempfile::TempDir::new().unwrap_or_else(|error| panic!("temp dir failed: {error}"));
		let invalid = temp.path().join("x".repeat(32 * 1024));
		assert!(matches!(
			validate_render_target(&invalid),
			Err(CodamaError::CreateDir { .. })
		));
	}

	#[cfg(windows)]
	#[test]
	fn windows_reparse_point_flag_is_detected() {
		assert!(has_windows_reparse_attribute(0x0400));
		assert!(has_windows_reparse_attribute(0x0410));
		assert!(!has_windows_reparse_attribute(0x0010));
	}
}
