import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

const workflow = readFileSync(
	new URL("../workflows/mutants-scheduled.yml", import.meta.url),
	"utf8",
);
const shards = Number(workflow.match(/MUTANTS_SHARDS: "(\d+)"/)?.[1]);
const lanes = (workflow.match(/lane: \[([^\]]+)\]/)?.[1] ?? "")
	.split(",")
	.map((value) => Number(value.trim()));
assert.ok(Number.isInteger(shards) && shards > 0, "MUTANTS_SHARDS");
assert.ok(lanes.length > 0 && lanes.every(Number.isInteger), "matrix lanes");

const selector = workflow
	.split("- name: choose the shard\n")[1]
	?.match(/run: \|\n((?: {10}.*\n|\n)+)/)?.[1];
assert.ok(selector, "choose the shard script");
const temp = mkdtempSync(join(tmpdir(), "pina-mutants-scheduled-"));
const outputPath = join(temp, "output");
process.on("exit", () => rmSync(temp, { recursive: true, force: true }));
const script = `set -euo pipefail
gh() {
  if [ "\${MOCK_GH_FAIL:-0}" = 1 ]; then
    return 1
  fi
  printf '%s\\n' "\${MOCK_CREATED_AT-}"
}
${selector.replace(/^ {10}/gm, "")}`;

type Options = {
	createdAt?: string;
	firstShard?: string;
	ghFail?: boolean;
	lane?: number;
	shards?: number;
	attempt?: string;
};

function runSelector(options: Options = {}) {
	writeFileSync(outputPath, "");
	const result = spawnSync(
		"bash",
		["--noprofile", "--norc", "-euo", "pipefail", "-c", script],
		{
			encoding: "utf8",
			env: {
				HOME: process.env.HOME ?? temp,
				PATH: process.env.PATH,
				GITHUB_OUTPUT: outputPath,
				GITHUB_STEP_SUMMARY: "/dev/null",
				GITHUB_REPOSITORY: "pina-rs/pina",
				GITHUB_RUN_ID: "424242",
				GITHUB_RUN_ATTEMPT: options.attempt ?? "1",
				MOCK_CREATED_AT: options.createdAt ?? "",
				MOCK_GH_FAIL: options.ghFail ? "1" : "0",
				MUTANTS_SHARDS: String(options.shards ?? shards),
				LANES: String(lanes.length),
				LANE: String(options.lane ?? lanes[0]),
				REQUESTED_FIRST_SHARD: options.firstShard ?? "",
			},
		},
	);
	const output = readFileSync(outputPath, "utf8");
	const match = output.match(/^shard=(\d+)\/(\d+)$/m);
	return {
		status: result.status,
		stdout: result.stdout + output,
		stderr: result.stderr,
		shard: Number(match?.[1] ?? NaN),
		total: Number(match?.[2] ?? NaN),
	};
}

function shardFor(options: Options = {}): number {
	const result = runSelector(options);
	assert.equal(result.status, 0, result.stderr + result.stdout);
	assert.equal(result.total, options.shards ?? shards);
	assert.ok(Number.isInteger(result.shard));
	return result.shard;
}

const allLanes = (createdAt: string, attempt = "1") =>
	lanes.map((lane) => shardFor({ createdAt, lane, attempt }));

test("default rotation pins created_at across attempts and week/year boundaries", () => {
	const monday = "2025-12-29T02:00:00Z";
	const thursday = "2026-01-01T02:00:00Z";
	const mon = allLanes(monday);
	assert.deepEqual(allLanes(monday, "2"), mon);
	assert.deepEqual(allLanes("2025-12-30T23:59:59Z"), mon);
	const thu = allLanes(thursday);
	assert.deepEqual(allLanes("2026-01-02T23:59:59Z"), thu);
	assert.deepEqual(
		mon.map((shard) => (shard + lanes.length) % shards),
		thu,
	);
	const nextMonday = allLanes("2026-01-05T02:00:00Z");
	assert.deepEqual(
		thu.map((shard) => (shard + lanes.length) % shards),
		nextMonday,
	);
	const yearEnd = allLanes("2026-12-31T23:59:59Z");
	const newYear = allLanes("2027-01-01T00:00:00Z");
	assert.deepEqual(newYear, yearEnd);
	assert.deepEqual(
		yearEnd.map((shard) => (shard + lanes.length) % shards),
		allLanes("2027-01-04T02:00:00Z"),
	);

	for (
		const [createdAt, weekday] of [
			[monday, 1],
			["2025-12-30T23:59:59Z", 2],
			[thursday, 4],
			["2026-01-02T23:59:59Z", 5],
			["2026-12-31T23:59:59Z", 4],
			["2027-01-01T00:00:00Z", 5],
			["2027-01-04T02:00:00Z", 1],
		] as const
	) {
		assert.equal(new Date(createdAt).getUTCDay(), weekday, createdAt);
	}
});

test("explicit first_shard works without metadata lookup", () => {
	for (const first of [0, Math.floor(shards / 2), shards - 1]) {
		const selected = lanes.map((lane) =>
			shardFor({ firstShard: String(first), lane, ghFail: true })
		);
		assert.deepEqual(
			selected,
			lanes.map((lane) => (first + lane) % shards),
		);
	}
	const invalid = runSelector({ firstShard: String(shards), ghFail: true });
	assert.notEqual(invalid.status, 0);
	assert.doesNotMatch(invalid.stdout, /^shard=/m);
});

test("default selection fails closed without usable metadata", () => {
	for (
		const options of [
			{ ghFail: true },
			{ createdAt: "invalid" },
			{ createdAt: "" },
		]
	) {
		const result = runSelector(options);
		assert.notEqual(result.status, 0);
		assert.doesNotMatch(result.stdout, /^shard=/m);
	}
});

test("MUTANTS_SHARDS must be a multiple of the matrix width", () => {
	const badShards = shards + 1;
	assert.notEqual(badShards % lanes.length, 0);
	for (
		const options of [
			{ shards: badShards, createdAt: "2026-01-01T02:00:00Z" },
			{ shards: badShards, firstShard: "0", ghFail: true },
		]
	) {
		const result = runSelector(options);
		assert.notEqual(result.status, 0);
		assert.match(
			result.stdout + result.stderr,
			/multiple of the matrix size/,
		);
	}
});

test("one full rotation cycle covers every shard exactly once", () => {
	const dates: string[] = [];
	for (
		let ms = Date.UTC(2024, 11, 23, 2);
		dates.length < shards / lanes.length;
		ms += 86_400_000
	) {
		const date = new Date(ms);
		const weekday = date.getUTCDay();
		if (weekday === 1 || weekday === 4) {
			dates.push(date.toISOString().replace(/\.\d{3}Z$/u, "Z"));
		}
	}
	assert.ok(dates.some((date) => date.startsWith("2025-01-")));
	const counts = new Array<number>(shards).fill(0);
	for (const [index, createdAt] of dates.entries()) {
		for (const lane of lanes) {
			const shard = shardFor({
				createdAt,
				lane,
				attempt: String((index % 2) + 1),
			});
			counts[shard]++;
		}
	}
	assert.deepEqual(counts, new Array<number>(shards).fill(1));
});
