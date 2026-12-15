import assert from "node:assert/strict";
import test from "node:test";

import {
	measureCpiBufferMetrics,
	measureJsBundleMetrics,
	runJsBenchmarks,
} from "../benchmark-js.ts";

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

test("benchmark-js executes runtime microbenchmarks cleanly", async () => {
	const report = await runJsBenchmarks(undefined, { quick: true });
	assert.equal(report.benchmarks.length, 7);
	for (const entry of report.benchmarks) {
		assert.ok(
			Number.isFinite(entry.nsPerOp) && entry.nsPerOp > 0,
			`invalid nsPerOp for ${entry.name}: ${entry.nsPerOp}`,
		);
	}
});
