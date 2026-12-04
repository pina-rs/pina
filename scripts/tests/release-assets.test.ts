import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
	copyFileSync,
	existsSync,
	mkdirSync,
	mkdtempSync,
	readFileSync,
	rmSync,
	symlinkSync,
	writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import {
	createManifest,
	selectLatestFlag,
	sha256,
	verifyManifest,
} from "../release-assets.ts";

/** Exercise the real filesystem inventory and clean up even when verification fails. */
function fixture(t: test.TestContext) {
	const root = mkdtempSync(join(tmpdir(), "pina-release-assets-"));
	const assets = join(root, "sealed-release/assets");
	const manifest = join(root, "sealed-release/manifest.sha256");
	mkdirSync(assets, { recursive: true });
	writeFileSync(join(assets, "pina-linux-v1.tar.gz"), "built archive");
	writeFileSync(join(assets, "pina-driver.sha256"), "driver checksum");
	t.after(() => rmSync(root, { recursive: true, force: true }));

	return { root, assets, manifest };
}

test("seals and verifies the exact builder inventory deterministically", (t) => {
	const { assets, manifest } = fixture(t);
	const digest = createManifest(assets, manifest);
	assert.equal(digest, sha256(readFileSync(manifest)));
	assert.equal(
		readFileSync(manifest, "utf8").split("\n")[0].split("  ")[1],
		"pina-driver.sha256",
	);
	verifyManifest(assets, manifest, digest);
	assert.throws(() => createManifest(assets, manifest), /EEXIST/);
});

for (const mutation of ["replace", "missing", "extra", "manifest"]) {
	test(`rejects ${mutation} after attestation`, (t) => {
		const { assets, manifest } = fixture(t);
		const digest = createManifest(assets, manifest);

		switch (mutation) {
			case "replace":
				writeFileSync(
					join(assets, "pina-linux-v1.tar.gz"),
					"substituted archive",
				);
				break;
			case "missing":
				rmSync(join(assets, "pina-linux-v1.tar.gz"));
				break;
			case "extra":
				writeFileSync(join(assets, "pina-extra.zip"), "unattested");
				break;
			case "manifest":
				writeFileSync(manifest, "replacement inventory");
				break;
		}

		assert.throws(
			() => verifyManifest(assets, manifest, digest),
			/digest mismatch|sealed inventory/,
		);
	});
}

test("rejects an empty inventory, directories, symlinks, and unsafe names", (t) => {
	const { root, assets, manifest } = fixture(t);
	rmSync(assets, { recursive: true });
	mkdirSync(assets);
	assert.throws(() => createManifest(assets, manifest), /empty/);

	for (
		const name of [
			"pina-directory",
			"pina-link",
			"pina-bad\nname",
			"unexpected.zip",
		]
	) {
		const path = join(assets, name);

		if (name === "pina-directory") {
			mkdirSync(path);
		} else if (name === "pina-link") {
			symlinkSync(join(root, "outside"), path);
		} else {
			writeFileSync(path, "unexpected");
		}

		assert.throws(
			() => createManifest(assets, manifest),
			/Invalid release asset/,
		);
		rmSync(path, { recursive: true });
	}
});

test("publisher CLI stops on substitution or an untrusted manifest digest", (t) => {
	const { assets, manifest } = fixture(t);
	const script = new URL("../release-assets.ts", import.meta.url);
	const created = spawnSync(process.execPath, [
		script.pathname,
		"create",
		assets,
		manifest,
	], {
		encoding: "utf8",
	});
	assert.equal(created.status, 0, created.stderr);
	const digest = created.stdout.trim();

	for (const expected of [digest, "invalid", "0".repeat(64)]) {
		const verified = spawnSync(process.execPath, [
			script.pathname,
			"verify",
			assets,
			manifest,
			expected,
		]);
		assert.equal(verified.status, expected === digest ? 0 : 1);
	}

	writeFileSync(
		join(assets, "pina-linux-v1.tar.gz"),
		"substituted after attestation",
	);
	const replaced = spawnSync(process.execPath, [
		script.pathname,
		"verify",
		assets,
		manifest,
		digest,
	]);
	assert.equal(replaced.status, 1);
	assert.match(replaced.stderr.toString(), /sealed inventory/);
	const invalid = spawnSync(process.execPath, [script.pathname]);
	assert.equal(invalid.status, 1);
	assert.match(invalid.stderr.toString(), /Usage:/);
});

/** Run the workflow's actual shell gates, replacing only the external GitHub service. */
function publisherFixture(t: test.TestContext) {
	const setup = fixture(t);
	const bin = join(setup.root, "bin");
	const calls = join(setup.root, "github-calls");
	const digest = createManifest(setup.assets, setup.manifest);
	mkdirSync(bin);
	// The release checkout can predate this helper; only the trusted tools
	// checkout supplies it to the publisher's actual shell gates.
	const tools = join(setup.root, ".release-tools/scripts");
	mkdirSync(tools, { recursive: true });
	copyFileSync(
		new URL("../release-assets.ts", import.meta.url),
		join(tools, "release-assets.ts"),
	);
	writeFileSync(
		join(bin, "gh"),
		`#!/usr/bin/env node
import { appendFileSync, cpSync, mkdirSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
const args = process.argv.slice(2);
const root = process.env.RUNNER_TEMP;
const failure = process.env.GH_FAILURE;
appendFileSync(process.env.GH_CALLS, args.join("\\t") + "\\n");
if (args[0] === "attestation") process.exit(failure === "attestation" ? 1 : 0);
if (args[0] === "api") {
  if (args.includes("--paginate") && args.includes("--slurp") && args.some((arg) => arg.endsWith("/releases?per_page=100"))) {
    if (failure === "releases-api") {
      process.stderr.write("HTTP 503: Service Unavailable\\n");
      process.exit(1);
    }
    console.log(process.env.RELEASES_PAGES ?? "[[]]");
    process.exit(0);
  }
  process.exit(1);
}
if (args[1] === "view") process.exit(failure === "existing" ? 1 : 0);
if (args[1] === "upload") {
  mkdirSync(join(root, "draft"));
  for (const name of readdirSync(join(root, "sealed-release/assets"))) {
    cpSync(join(root, "sealed-release/assets", name), join(root, "draft", name));
  }
  cpSync(join(root, "sealed-release/manifest.sha256"), join(root, "draft/manifest.sha256"));
}
if (args[1] === "download") {
  const directory = args[args.indexOf("--dir") + 1];
  for (const name of readdirSync(join(root, "draft"))) {
    cpSync(join(root, "draft", name), join(directory, name));
  }
  if (failure === "replace") writeFileSync(join(directory, "pina-linux-v1.tar.gz"), "substituted");
  if (failure === "extra") writeFileSync(join(directory, "pina-extra.zip"), "unexpected");
  if (failure === "missing") rmSync(join(directory, "pina-linux-v1.tar.gz"));
  if (failure === "manifest") writeFileSync(join(directory, "manifest.sha256"), "substituted");
}
`,
		{ mode: 0o755 },
	);

	return {
		...setup,
		run(
			name: string,
			failure = "",
			overrides: {
				releaseTag?: string;
				latestFlag?: string;
				releasesPages?: unknown;
			} = {},
		) {
			return spawnSync("bash", ["-c", workflowStep(name)], {
				cwd: setup.root,
				encoding: "utf8",
				env: {
					...process.env,
					PATH: `${bin}:${process.env.PATH}`,
					RUNNER_TEMP: setup.root,
					MANIFEST_SHA256: digest,
					GITHUB_REPOSITORY: "example/project",
					GITHUB_SHA: "a".repeat(40),
					WORKFLOW_SHA: "b".repeat(40),
					RELEASE_TAG: overrides.releaseTag ?? "v1.0.0",
					LATEST_FLAG: overrides.latestFlag ?? "--latest",
					RELEASES_PAGES: JSON.stringify(overrides.releasesPages ?? [[]]),
					GH_CALLS: calls,
					GH_FAILURE: failure,
				},
			});
		},
		calls() {
			return existsSync(calls) ? readFileSync(calls, "utf8") : "";
		},
	};
}

/** Extract a named multiline run block without maintaining a second copy of the gate. */
function workflowStep(name: string): string {
	const workflow = readFileSync(
		new URL("../../.github/workflows/publish.yml", import.meta.url),
		"utf8",
	);
	const step = workflow.split(`      - name: ${name}\n`)[1]?.split(
		"\n      - name:",
	)[0];
	assert.ok(step, `Missing workflow step: ${name}`);
	const body = step.split("        run: |\n")[1]?.split(
		/\n        [a-z-]+:/,
	)[0];
	assert.ok(body, `Missing shell script: ${name}`);

	return body.split("\n").map((line) => line.slice(10)).join("\n");
}

test("publisher verifies every asset and the manifest with the expected signer", (t) => {
	const fixture = publisherFixture(t);
	const result = fixture.run("verify sealed release before packaging");
	assert.equal(result.status, 0, result.stderr);
	assert.equal(
		fixture.calls().split("\n").filter((line) =>
			line.startsWith("attestation\tverify")
		).length,
		3,
	);
	assert.match(
		fixture.calls(),
		/--signer-workflow\texample\/project\/\.github\/workflows\/publish.yml/,
	);
	assert.match(
		fixture.calls(),
		/--signer-digest\tb{40}\t--deny-self-hosted-runners/,
	);
});

test("publisher refuses substituted local bytes before calling GitHub", (t) => {
	const fixture = publisherFixture(t);
	writeFileSync(join(fixture.assets, "pina-linux-v1.tar.gz"), "substituted");
	const result = fixture.run("verify sealed release before packaging");
	assert.equal(result.status, 1);
	assert.equal(fixture.calls(), "");
});

for (const failure of ["attestation", "existing"]) {
	test(`publisher fails closed on ${failure} before packaging`, (t) => {
		const fixture = publisherFixture(t);
		const result = fixture.run(
			"verify sealed release before packaging",
			failure,
		);
		assert.equal(result.status, 1);
		assert.doesNotMatch(fixture.calls(), /release\t(upload|edit)/);
	});
}

for (
	const failure of [
		"",
		"replace",
		"missing",
		"extra",
		"manifest",
		"existing",
		"releases-api",
	]
) {
	test(`release promotion ${failure ? `rejects ${failure}` : "accepts the sealed inventory"}`, (t) => {
		const fixture = publisherFixture(t);
		const result = fixture.run("publish draft release", failure);
		assert.equal(result.status, failure ? 1 : 0, result.stderr);
		assert.equal(fixture.calls().includes("release\tedit"), failure === "");
		assert.doesNotMatch(fixture.calls(), /--clobber/);
	});
}

test("selectLatestFlag and latest-flag CLI enforce strict BigInt SemVer 2.0.0 precedence", () => {
	const published = (tagName: string) => ({
		draft: false,
		prerelease: false,
		tag_name: tagName,
	});
	assert.equal(selectLatestFlag("v1.0.0", [[]]), "--latest");
	assert.equal(
		selectLatestFlag("v1.0.0", [[
			published("abi/v99.0.0"),
			{ draft: true, prerelease: false, tag_name: "v99.0.0" },
			{ draft: false, prerelease: true, tag_name: "v99.0.0-rc.1" },
			published("v0.9.0"),
		]]),
		"--latest",
	);
	assert.equal(
		selectLatestFlag("v1.9007199254740992.0", [[
			published("v1.9007199254740993.0"),
		]]),
		"--latest=false",
	);
	assert.equal(
		selectLatestFlag("v1.0.0-rc.9007199254740992", [[
			published("v1.0.0-rc.9007199254740993"),
		]]),
		"--latest=false",
	);
	assert.throws(() => selectLatestFlag("v1", [[]]), /Invalid SemVer/);
	assert.throws(
		() => selectLatestFlag("v1.0.0", []),
		/non-empty array of arrays/,
	);
	assert.throws(
		() => selectLatestFlag("v1.0.0", [[published("vnot-semver")]]),
		/Invalid SemVer/,
	);

	const script = new URL("../release-assets.ts", import.meta.url);
	const cliResult = spawnSync(
		process.execPath,
		[script.pathname, "latest-flag", "v1.0.0"],
		{
			input: JSON.stringify([[published("v1.1.0")]]),
			encoding: "utf8",
		},
	);
	assert.equal(cliResult.status, 0, cliResult.stderr);
	assert.equal(cliResult.stdout.trim(), "--latest=false");
});

test("release promotion rechecks live releases before edit and demotes if an external newer release landed", (t) => {
	const fixture = publisherFixture(t);
	const result = fixture.run("publish draft release", "", {
		releaseTag: "v1.0.0",
		latestFlag: "--latest",
		releasesPages: [[{
			draft: false,
			prerelease: false,
			tag_name: "v1.1.0",
		}]],
	});
	assert.equal(result.status, 0, result.stderr);
	assert.match(
		fixture.calls(),
		/release\tedit\tv1\.0\.0\t--draft=false\t--latest=false\t--repo\texample\/project/,
	);
});
