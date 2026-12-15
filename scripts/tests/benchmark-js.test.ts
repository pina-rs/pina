import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import {
	encodeBase58,
	measureCpiBufferMetrics,
	measureJsBundleMetrics,
	runJsBenchmarks,
} from "../benchmark-js.ts";

const REPO_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const SCRIPT_PATH = join(REPO_ROOT, "scripts/benchmark-js.ts");

function decodeBase58(input: string): Uint8Array {
	const alphabet = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
	let value = 0n;
	for (const char of input) {
		const digit = alphabet.indexOf(char);
		assert.notEqual(digit, -1, `unexpected base58 character: ${char}`);
		value = value * 58n + BigInt(digit);
	}
	const bytes: number[] = [];
	while (value > 0n) {
		bytes.push(Number(value & 0xffn));
		value >>= 8n;
	}
	bytes.reverse();
	let leading = 0;
	while (leading < input.length && input[leading] === "1") {
		leading += 1;
	}
	return Uint8Array.from([...new Array<number>(leading).fill(0), ...bytes]);
}

test("encodeBase58 preserves leading zero bytes and round-trips", () => {
	const payload = Uint8Array.from([0, 0, 1, 2, 3, 255]);
	const encoded = encodeBase58(payload);
	assert.ok(encoded.startsWith("11"), `expected leading 1s, got ${encoded}`);
	assert.deepEqual(decodeBase58(encoded), payload);
});

test("generated JS clients stay tree-shaken, ESM sideEffects-free, and hoist batch decoders", () => {
	const metrics = measureJsBundleMetrics();

	assert.ok(metrics.clientCount >= 31, "expected at least 31 JS clients");
	assert.equal(
		metrics.sideEffectsFalseCount,
		metrics.clientCount,
		"every JS client package.json must declare type: module and sideEffects: false",
	);
	assert.equal(
		metrics.unhoistedFetchAllCount,
		0,
		"every fetchAllMaybe account helper must hoist its decoder out of Array.map",
	);
	assert.ok(
		metrics.hoistedFetchAllCount > 0,
		"expected at least one hoisted fetchAllMaybe account helper",
	);
	// Before tree-shaking, 31 monolithic copies of pinaPodCodecs.ts totaled
	// 250,480 B (8,080 B each). Lock in the >55% reduction with headroom for
	// future examples.
	assert.ok(
		metrics.helperRawBytes <= 115_000,
		`pinaPodCodecs.ts total regressed to ${metrics.helperRawBytes} B (budget <= 115,000 B)`,
	);
});

test("generated CPI variable-width instructions stay within Solana SBF 4 KiB stack bounds", () => {
	const metrics = measureCpiBufferMetrics();

	assert.ok(
		metrics.variableInstructionCount >= 9,
		"expected variable-width CPI instructions to be measured",
	);
	assert.deepEqual(
		metrics.overStackLimit,
		[],
		`CPI MAX_DATA_LEN exceeded 4096 B SBF stack limit: ${
			JSON.stringify(metrics.overStackLimit)
		}`,
	);
	assert.ok(
		metrics.maxDataLen <= 4096,
		`max CPI MAX_DATA_LEN regressed to ${metrics.maxDataLen} B`,
	);
});

test("benchmark-js reports unhoisted decoders, missing sideEffects, and oversized CPI buffers on synthetic trees", () => {
	const root = mkdtempSync(join(tmpdir(), "pina-benchmark-js-test-"));
	try {
		const jsAccounts = join(
			root,
			"codama/clients/js/sample_program/src/generated/accounts",
		);
		mkdirSync(jsAccounts, { recursive: true });
		writeFileSync(
			join(root, "codama/clients/js/sample_program/package.json"),
			JSON.stringify({ name: "sample", type: "commonjs" }),
		);
		writeFileSync(
			join(jsAccounts, "item.ts"),
			"export const fetchAllMaybeItem = () => maybeAccounts.map((maybeAccount) => decodeItem(maybeAccount));\n",
		);

		const bundle = measureJsBundleMetrics(root);
		assert.equal(bundle.clientCount, 1);
		assert.equal(bundle.sideEffectsFalseCount, 0);
		assert.equal(bundle.hoistedFetchAllCount, 0);
		assert.equal(bundle.unhoistedFetchAllCount, 1);

		const cpiInstructions = join(
			root,
			"codama/clients/cpi/sample_program/src/generated/instructions",
		);
		mkdirSync(cpiInstructions, { recursive: true });
		writeFileSync(
			join(cpiInstructions, "huge.rs"),
			"pub const MAX_DATA_LEN: usize = 65587;\n",
		);

		const cpi = measureCpiBufferMetrics(root);
		assert.equal(cpi.variableInstructionCount, 1);
		assert.equal(cpi.maxDataLen, 65_587);
		assert.deepEqual(cpi.overStackLimit, [
			{
				bytes: 65_587,
				instruction: "huge.rs",
				program: "sample_program",
			},
		]);
	} finally {
		rmSync(root, { force: true, recursive: true });
	}
});

test("benchmark-js executes runtime microbenchmarks and both CLI output formats", async () => {
	const report = await runJsBenchmarks(undefined, { quick: true });
	assert.equal(report.benchmarks.length, 7);
	for (const entry of report.benchmarks) {
		assert.ok(
			Number.isFinite(entry.nsPerOp) && entry.nsPerOp > 0,
			`invalid nsPerOp for ${entry.name}: ${entry.nsPerOp}`,
		);
	}

	const textRun = spawnSync(
		process.execPath,
		["--experimental-strip-types", SCRIPT_PATH, "--quick"],
		{ cwd: REPO_ROOT, encoding: "utf8" },
	);
	assert.equal(textRun.status, 0, textRun.stderr);
	assert.match(textRun.stdout, /=== Generated JS Bundle Metrics ===/u);
	assert.match(textRun.stdout, /=== Generated CPI Stack Buffer Metrics ===/u);
	assert.match(textRun.stdout, /=== JS Runtime Microbenchmarks ===/u);

	const jsonRun = spawnSync(
		process.execPath,
		["--experimental-strip-types", SCRIPT_PATH, "--quick", "--json"],
		{ cwd: REPO_ROOT, encoding: "utf8" },
	);
	assert.equal(jsonRun.status, 0, jsonRun.stderr);
	const parsed = JSON.parse(jsonRun.stdout) as {
		benchmarks: unknown[];
		bundle: { clientCount: number };
		cpi: { overStackLimit: unknown[] };
	};
	assert.ok(parsed.bundle.clientCount >= 31);
	assert.deepEqual(parsed.cpi.overStackLimit, []);
	assert.equal(parsed.benchmarks.length, 7);
});
