#!/usr/bin/env node

// Read the SBPF version from an ELF `e_flags` field.
//
// `cargo-build-sbf --arch v3` records SBPF v3 as `e_flags == 0x3`. SIMD-0500
// rejects deploys of v0, v1, and v2 programs once it is active, so every build
// this repository produces is checked against that flag.
//
//   node --experimental-strip-types scripts/sbpf-elf.ts path/to/program.so

import { readdirSync, readFileSync } from "node:fs";
import { basename, join } from "node:path";
import { pathToFileURL } from "node:url";

export const SBPF_V0_FLAGS = 0x0;
export const SBPF_V3_FLAGS = 0x3;

const ELF_MAGIC = [0x7f, 0x45, 0x4c, 0x46];
const ELF_CLASS_64 = 2;
const ELF_DATA_LE = 1;
const ELF64_FLAGS_OFFSET = 48;

export function readElfFlags(bytes: Uint8Array): number {
	if (bytes.length < ELF_MAGIC.length) {
		throw new Error("ELF header is truncated");
	}

	for (let index = 0; index < ELF_MAGIC.length; index += 1) {
		if (bytes[index] !== ELF_MAGIC[index]) {
			throw new Error("not an ELF file");
		}
	}

	if (bytes.length < ELF64_FLAGS_OFFSET + 4) {
		throw new Error("ELF header is truncated");
	}

	if (bytes[4] !== ELF_CLASS_64 || bytes[5] !== ELF_DATA_LE) {
		throw new Error(
			`unsupported ELF class ${bytes[4]} endian ${
				bytes[5]
			}; expected ELF64 little-endian`,
		);
	}

	return (
		(bytes[ELF64_FLAGS_OFFSET] ?? 0) |
		((bytes[ELF64_FLAGS_OFFSET + 1] ?? 0) << 8) |
		((bytes[ELF64_FLAGS_OFFSET + 2] ?? 0) << 16) |
		((bytes[ELF64_FLAGS_OFFSET + 3] ?? 0) << 24)
	);
}

function assertSbpfFlags(file: string, expected: number, label: string): void {
	const flags = readElfFlags(readFileSync(file));

	if (flags !== expected) {
		const actual = `0x${flags.toString(16)}`;
		const wanted = `0x${expected.toString(16)}`;
		throw new Error(
			`${file} ELF e_flags is ${actual}, expected ${wanted} (${label})`,
		);
	}
}

export function assertSbpfV0(file: string): void {
	assertSbpfFlags(file, SBPF_V0_FLAGS, "SBPF v0");
}

export function assertSbpfV3(file: string): void {
	assertSbpfFlags(file, SBPF_V3_FLAGS, "SBPF v3");
}

export function assertSbpfV3InDirectory(directory: string): string[] {
	const files = readdirSync(directory)
		.filter((name) => name.endsWith(".so"))
		.sort();

	if (files.length === 0) {
		throw new Error(`no SBF artifacts in ${directory}`);
	}

	for (const name of files) {
		assertSbpfV3(join(directory, name));
	}

	return files;
}

function isDirectRun(): boolean {
	const entry = process.argv[1];

	if (entry === undefined) {
		return false;
	}

	return import.meta.url === pathToFileURL(entry).href;
}

if (isDirectRun()) {
	const files = process.argv.slice(2);

	if (files.length === 0) {
		process.stderr.write(
			`Usage: ${
				basename(process.argv[1] ?? "sbpf-elf.ts")
			} <program.so> [...]\n`,
		);
		process.exitCode = 1;
	} else {
		try {
			for (const file of files) {
				assertSbpfV3(file);
			}
		} catch (error: unknown) {
			const message = error instanceof Error ? error.message : String(error);
			process.stderr.write(`${message}\n`);
			process.exitCode = 1;
		}
	}
}
