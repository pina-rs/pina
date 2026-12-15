import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import test from "node:test";

const root = resolve(import.meta.dirname, "../..");
const scriptPath = join(root, "scripts/build-surfpool-examples.sh");

function runManifestSupportsLto(manifestContent: string): number | null {
	const dir = mkdtempSync(join(tmpdir(), "pina-surfpool-lto-"));
	const manifest = join(dir, "Cargo.toml");
	writeFileSync(manifest, manifestContent, "utf8");

	const script = readFileSync(scriptPath, "utf8");
	const match = /manifest_supports_lto\(\) \{[\s\S]*?\n\}/.exec(script);
	assert.ok(
		match,
		"build-surfpool-examples.sh must define manifest_supports_lto",
	);

	const result = spawnSync(
		"bash",
		["-c", `${match[0]}\nmanifest_supports_lto "$1"`, "_", manifest],
		{ encoding: "utf8" },
	);
	return result.status;
}

test("build-surfpool-examples.sh enables --lto only for cdylib-only manifests and standalone builds", () => {
	assert.equal(
		runManifestSupportsLto('[lib]\ncrate-type = ["cdylib"]\n'),
		0,
	);
	assert.equal(
		runManifestSupportsLto('[lib]\ncrate-type = ["cdylib",] # comment\n'),
		0,
	);
	assert.equal(
		runManifestSupportsLto('[lib]\ncrate-type = ["cdylib", "lib"]\n'),
		1,
	);
	assert.equal(
		runManifestSupportsLto('[package]\nname = "no_lib"\n'),
		1,
	);

	const script = readFileSync(scriptPath, "utf8");
	assert.match(
		script,
		/if manifest_supports_lto "\$manifest"; then\n\t\tsbf_args\+=\(--lto\)/,
	);
	assert.match(script, /build_standalone\(\) \{[\s\S]*?--lto[\s\S]*?\n\}/);
});
