#!/usr/bin/env node
/**
 * Validate and export Pina's built-in SBF verified-build toolchain catalog
 * (`crates/pina_cli/src/verify_toolchains.rs`) for CI builder workflows and
 * Day-0 catalog checks.
 *
 * Usage:
 *   node scripts/verify-toolchains.ts --check
 *   node scripts/verify-toolchains.ts --matrix
 */

import { readFileSync } from "node:fs";
import { resolve } from "node:path";

interface ToolchainMatrixEntry {
	platformToolsVersion: string;
	rustVersion: string;
	llvmMajor: number;
	platformToolsSha256: string;
	driverVersion: string;
	imageTag: string;
	platformToolsUrl: string;
}

const ROOT = resolve(import.meta.dirname, "..");
const TOOLCHAINS_RS = resolve(ROOT, "crates/pina_cli/src/verify_toolchains.rs");
const CATALOG_SCHEMA = resolve(
	ROOT,
	"crates/pina_cli/schemas/verify/toolchain-catalog.v1.schema.json",
);
const DOCKERFILE = resolve(ROOT, "docker/sbf-builder/Dockerfile");

const ENTRY_PATTERN =
	/platform_tools_entry\(\s*"(v\d+\.\d+)",\s*"(\d+\.\d+\.\d+)",\s*(\d+),\s*"([0-9a-f]{64})",\s*"(\d+\.\d+\.\d+)",\s*\)/g;

function parseBuiltinEntries(source: string): ToolchainMatrixEntry[] {
	const entries: ToolchainMatrixEntry[] = [];
	for (const match of source.matchAll(ENTRY_PATTERN)) {
		const [, version, rustVersion, llvmRaw, sha256, driverVersion] = match;
		entries.push({
			platformToolsVersion: version,
			rustVersion,
			llvmMajor: Number.parseInt(llvmRaw, 10),
			platformToolsSha256: sha256,
			driverVersion,
			imageTag: `${version}-cbf${driverVersion}`,
			platformToolsUrl:
				`https://github.com/anza-xyz/platform-tools/releases/download/${version}/platform-tools-linux-x86_64.tar.bz2`,
		});
	}
	return entries;
}

function main(): void {
	const mode = process.argv[2] ?? "--check";
	const rsSource = readFileSync(TOOLCHAINS_RS, "utf8");
	const entries = parseBuiltinEntries(rsSource);

	if (entries.length === 0) {
		throw new Error(
			`No platform_tools_entry records found in ${TOOLCHAINS_RS}`,
		);
	}

	const defaultMatch = rsSource.match(
		/pub const DEFAULT_PLATFORM_TOOLS_VERSION: &str = "(v\d+\.\d+)";/,
	);
	const defaultDriverMatch = rsSource.match(
		/pub const DEFAULT_DRIVER_VERSION: &str = "(\d+\.\d+\.\d+)";/,
	);
	if (!defaultMatch || !defaultDriverMatch) {
		throw new Error(
			"Could not locate default toolchain constants in verify_toolchains.rs",
		);
	}
	const defaultTools = defaultMatch[1];
	const defaultDriver = defaultDriverMatch[1];
	const defaultEntry = entries.find((e) =>
		e.platformToolsVersion === defaultTools
	);
	if (!defaultEntry) {
		throw new Error(
			`Default platform-tools ${defaultTools} missing from catalog entries`,
		);
	}
	if (defaultEntry.driverVersion !== defaultDriver) {
		throw new Error(
			`Default driver version mismatch: constant=${defaultDriver}, entry=${defaultEntry.driverVersion}`,
		);
	}

	const schema = JSON.parse(readFileSync(CATALOG_SCHEMA, "utf8")) as {
		$id?: string;
		properties?: { schemaVersion?: { pattern?: string } };
	};
	if (
		schema.$id !==
			"https://pina.rs/schemas/verify/v1/toolchain-catalog.schema.json"
	) {
		throw new Error(
			`Unexpected toolchain catalog schema $id: ${String(schema.$id)}`,
		);
	}

	const dockerfile = readFileSync(DOCKERFILE, "utf8");
	if (
		!dockerfile.includes(
			`ARG PLATFORM_TOOLS_VERSION=${defaultEntry.platformToolsVersion}`,
		) ||
		!dockerfile.includes(
			`ARG PLATFORM_TOOLS_SHA256=${defaultEntry.platformToolsSha256}`,
		) ||
		!dockerfile.includes(`ARG DRIVER_VERSION=${defaultEntry.driverVersion}`)
	) {
		throw new Error(
			`docker/sbf-builder/Dockerfile defaults are out of sync with verify_toolchains.rs (${defaultEntry.platformToolsVersion}, ${defaultEntry.driverVersion}, ${defaultEntry.platformToolsSha256})`,
		);
	}

	const seen = new Set<string>();
	for (const entry of entries) {
		if (seen.has(entry.platformToolsVersion)) {
			throw new Error(
				`Duplicate platform-tools version: ${entry.platformToolsVersion}`,
			);
		}
		seen.add(entry.platformToolsVersion);
	}

	if (mode === "--matrix") {
		process.stdout.write(`${JSON.stringify({ include: entries })}\n`);
		return;
	}

	if (mode === "--check") {
		process.stdout.write(
			`Verified ${entries.length} SBF toolchain entries (default: ${defaultEntry.imageTag})\n`,
		);
		return;
	}

	throw new Error(`Unknown flag: ${mode}; expected --check or --matrix`);
}

main();
