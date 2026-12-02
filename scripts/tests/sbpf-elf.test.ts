import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import {
	assertSbpfV0,
	assertSbpfV3,
	assertSbpfV3InDirectory,
	readElfFlags,
	SBPF_V0_FLAGS,
	SBPF_V3_FLAGS,
} from "../sbpf-elf.ts";

function elf(flags: number): Buffer {
	const bytes = Buffer.alloc(64);
	bytes[0] = 0x7f;
	bytes[1] = 0x45;
	bytes[2] = 0x4c;
	bytes[3] = 0x46;
	bytes[4] = 2;
	bytes[5] = 1;
	bytes.writeUInt32LE(flags, 48);
	return bytes;
}

test("readElfFlags reads a little-endian ELF64 e_flags field", () => {
	assert.equal(readElfFlags(elf(SBPF_V3_FLAGS)), SBPF_V3_FLAGS);
	assert.equal(readElfFlags(elf(0)), 0);
	assert.throws(() => readElfFlags(Buffer.from("not elf")), /not an ELF file/);
	const short = Buffer.alloc(16);
	short[0] = 0x7f;
	short[1] = 0x45;
	short[2] = 0x4c;
	short[3] = 0x46;
	assert.throws(() => readElfFlags(short), /truncated/);
	assert.throws(() => readElfFlags(Buffer.alloc(3)), /truncated/);
	const classMismatch = elf(3);
	classMismatch[4] = 1;
	assert.throws(() => readElfFlags(classMismatch), /unsupported ELF class/);
});

test("assertSbpfV0 accepts only e_flags 0x0", () => {
	const directory = mkdtempSync(join(tmpdir(), "sbpf-v0-"));
	const program = join(directory, "escrow_program.so");
	writeFileSync(program, elf(SBPF_V0_FLAGS));
	assert.doesNotThrow(() => assertSbpfV0(program));

	const v3 = join(directory, "v3.so");
	writeFileSync(v3, elf(SBPF_V3_FLAGS));
	assert.throws(() => assertSbpfV0(v3), /e_flags is 0x3, expected 0x0/);
});

test("assertSbpfV3 accepts only e_flags 0x3", () => {
	const directory = mkdtempSync(join(tmpdir(), "sbpf-v3-"));
	const program = join(directory, "counter_program.so");
	writeFileSync(program, elf(SBPF_V3_FLAGS));
	assert.doesNotThrow(() => assertSbpfV3(program));
	assert.deepEqual(assertSbpfV3InDirectory(directory), ["counter_program.so"]);

	const stale = join(directory, "legacy.so");
	writeFileSync(stale, elf(0));
	assert.throws(() => assertSbpfV3(stale), /e_flags is 0x0, expected 0x3/);
	assert.throws(() => assertSbpfV3InDirectory(directory), /legacy\.so/);
});

test("sbpf-elf CLI requires a program path", () => {
	const script = join(
		dirname(fileURLToPath(import.meta.url)),
		"../sbpf-elf.ts",
	);
	const result = spawnSync(
		process.execPath,
		["--experimental-strip-types", script],
		{ encoding: "utf8" },
	);

	assert.equal(result.status, 1);
	assert.match(result.stderr ?? "", /Usage: sbpf-elf\.ts <program\.so>/);
});
