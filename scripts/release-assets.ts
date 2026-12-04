import { createHash } from "node:crypto";
import { lstatSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

/** Hash release bytes, including the inventory passed between privileged jobs. */
export function sha256(bytes: Uint8Array): string {
	return createHash("sha256").update(bytes).digest("hex");
}

/** Inventory only regular files with portable, unambiguous release asset names. */
function assetNames(directory: string): string[] {
	const names = readdirSync(directory).sort();

	if (names.length === 0) {
		throw new Error("Release asset inventory is empty");
	}

	for (const name of names) {
		if (
			!/^pina-[A-Za-z0-9._-]+$/.test(name) ||
			!lstatSync(join(directory, name)).isFile()
		) {
			throw new Error(`Invalid release asset: ${name}`);
		}
	}

	return names;
}

/** Seal the complete builder output, with the manifest stored outside the asset directory. */
export function createManifest(directory: string, manifest: string): string {
	const contents = assetNames(directory).map((name) =>
		`${sha256(readFileSync(join(directory, name)))}  ${name}\n`
	).join("");
	writeFileSync(manifest, contents, { flag: "wx" });

	return sha256(Buffer.from(contents));
}

/** Reject replaced inventories, altered bytes, missing assets, and unexpected files. */
export function verifyManifest(
	directory: string,
	manifest: string,
	expectedDigest: string,
): void {
	const bytes = readFileSync(manifest);

	if (
		!/^[a-f0-9]{64}$/.test(expectedDigest) || sha256(bytes) !== expectedDigest
	) {
		throw new Error("Release manifest digest mismatch");
	}

	const contents = assetNames(directory).map((name) =>
		`${sha256(readFileSync(join(directory, name)))}  ${name}\n`
	).join("");

	if (contents !== bytes.toString("utf8")) {
		throw new Error("Release assets differ from the sealed inventory");
	}
}

const SEMVER_RE =
	/^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:-((?:[0-9]*[A-Za-z-][0-9A-Za-z-]*|0|[1-9][0-9]*)(?:\.(?:[0-9]*[A-Za-z-][0-9A-Za-z-]*|0|[1-9][0-9]*))*))?(?:\+([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?$/;
const NUMERIC_RE = /^(0|[1-9][0-9]*)$/;

type ParsedSemVer = {
	core: readonly [bigint, bigint, bigint];
	pre: readonly string[];
};

function parseSemVerTag(tag: string): ParsedSemVer | null {
	const match = SEMVER_RE.exec(tag);
	if (!match) return null;
	return {
		core: [BigInt(match[1]), BigInt(match[2]), BigInt(match[3])],
		pre: match[4] ? match[4].split(".") : [],
	};
}

function compareSemVer(a: ParsedSemVer, b: ParsedSemVer): number {
	for (let i = 0; i < 3; i += 1) {
		if (a.core[i] !== b.core[i]) return a.core[i] < b.core[i] ? -1 : 1;
	}
	if (a.pre.length === 0 && b.pre.length === 0) return 0;
	if (a.pre.length === 0) return 1;
	if (b.pre.length === 0) return -1;
	const len = Math.min(a.pre.length, b.pre.length);
	for (let i = 0; i < len; i += 1) {
		const x = a.pre[i];
		const y = b.pre[i];
		if (x === y) continue;
		const xn = NUMERIC_RE.test(x);
		const yn = NUMERIC_RE.test(y);
		if (xn && yn) {
			const bx = BigInt(x);
			const by = BigInt(y);
			return bx < by ? -1 : bx > by ? 1 : 0;
		}
		if (xn) return -1;
		if (yn) return 1;
		return x < y ? -1 : 1;
	}
	if (a.pre.length !== b.pre.length) {
		return a.pre.length < b.pre.length ? -1 : 1;
	}
	return 0;
}

/**
 * Decide `--latest` vs `--latest=false` for a primary `v*` release using strict
 * SemVer 2.0.0 with `BigInt` precedence over slurped `releases?per_page=100` pages.
 */
export function selectLatestFlag(
	releaseTag: string,
	releasesPages: unknown,
): "--latest" | "--latest=false" {
	const release = parseSemVerTag(releaseTag);
	if (!release) {
		throw new Error(`Invalid SemVer 2.0.0 release tag: ${releaseTag}`);
	}
	if (
		!Array.isArray(releasesPages) ||
		releasesPages.length === 0 ||
		!releasesPages.every((page) => Array.isArray(page))
	) {
		throw new Error(
			"Expected slurped releases response to be a non-empty array of arrays.",
		);
	}

	let hasNewer = false;
	for (const page of releasesPages as unknown[][]) {
		for (const entry of page) {
			if (entry === null || typeof entry !== "object" || Array.isArray(entry)) {
				throw new Error("Expected each release entry to be an object.");
			}
			const record = entry as Record<string, unknown>;
			if (
				typeof record.draft !== "boolean" ||
				typeof record.prerelease !== "boolean"
			) {
				throw new Error(
					"Expected release entry to have boolean draft and prerelease fields.",
				);
			}
			if (record.draft === false && record.prerelease === false) {
				if (typeof record.tag_name !== "string") {
					throw new Error(
						"Expected published release entry to have a string tag_name.",
					);
				}
				if (!record.tag_name.startsWith("v")) continue;
				const existing = parseSemVerTag(record.tag_name);
				if (!existing) {
					throw new Error(
						`Invalid SemVer 2.0.0 published primary release tag: ${record.tag_name}`,
					);
				}
				if (compareSemVer(existing, release) > 0) {
					hasNewer = true;
				}
			}
		}
	}

	return hasNewer ? "--latest=false" : "--latest";
}

/** Expose the same inventory and release-precedence checks to attestation and publication jobs. */
function main(): void {
	const [command, arg1, arg2, arg3] = process.argv.slice(2);

	if (command === "create" && arg1 && arg2 && !arg3) {
		process.stdout.write(`${createManifest(arg1, arg2)}\n`);
		return;
	}

	if (command === "verify" && arg1 && arg2 && arg3) {
		verifyManifest(arg1, arg2, arg3);
		return;
	}

	if (command === "latest-flag" && arg1 && !arg2 && !arg3) {
		const pages: unknown = JSON.parse(readFileSync(0, "utf8"));
		process.stdout.write(`${selectLatestFlag(arg1, pages)}\n`);
		return;
	}

	throw new Error(
		"Usage: release-assets.ts create|verify ASSET_DIR MANIFEST [EXPECTED_SHA256] | latest-flag RELEASE_TAG",
	);
}

if (
	process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
	main();
}
