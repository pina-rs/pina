import assert from "node:assert/strict";
import test from "node:test";

import type { Surfnet, SurfnetConfig } from "@solana/surfpool";

import { isTransientPortBindError, startSurfnetWithRetry } from "./surfnet.ts";

const TEST_CONFIG: SurfnetConfig = {
	offline: true,
	blockProductionMode: "transaction",
};

const FAKE_SURFNET = { instanceId: "fake-surfnet" } as unknown as Surfnet;

test("isTransientPortBindError matches OS port-collision diagnostics only", () => {
	assert.equal(
		isTransientPortBindError(
			new Error(
				'surfnet aborted: Failed to start WebSocket RPC server: Io(Os { code: 98, kind: AddrInUse, message: "Address already in use" })',
			),
		),
		true,
	);
	assert.equal(
		isTransientPortBindError(
			Object.assign(new Error("bind failed"), { code: "EADDRINUSE" }),
		),
		true,
	);
	assert.equal(
		isTransientPortBindError(
			new Error("wrapper failure", {
				cause: new Error("Only one usage of each socket address is permitted"),
			}),
		),
		true,
	);
	assert.equal(isTransientPortBindError("Address already in use"), true);

	assert.equal(
		isTransientPortBindError(
			new Error("surfnet aborted: unknown feature gate"),
		),
		false,
	);
	assert.equal(isTransientPortBindError(null), false);
	assert.equal(isTransientPortBindError(undefined), false);
	assert.equal(isTransientPortBindError(42), false);
});

test("startSurfnetWithRetry succeeds immediately without sleeping", async () => {
	const sleeps: number[] = [];
	let attempts = 0;

	const surfnet = await startSurfnetWithRetry(TEST_CONFIG, {
		start: () => {
			attempts += 1;
			return FAKE_SURFNET;
		},
		sleep: async (ms) => {
			sleeps.push(ms);
		},
	});

	assert.equal(surfnet, FAKE_SURFNET);
	assert.equal(attempts, 1);
	assert.deepEqual(sleeps, []);
});

test("startSurfnetWithRetry retries transient AddrInUse with capped exponential backoff", async () => {
	const sleeps: number[] = [];
	let attempts = 0;

	const surfnet = await startSurfnetWithRetry(TEST_CONFIG, {
		maxAttempts: 7,
		baseDelayMs: 100,
		maxDelayMs: 500,
		start: () => {
			attempts += 1;
			if (attempts < 6) {
				throw new Error(
					'surfnet aborted: Failed to start WebSocket RPC server: Io(Os { code: 98, kind: AddrInUse, message: "Address already in use" })',
				);
			}
			return FAKE_SURFNET;
		},
		sleep: async (ms) => {
			sleeps.push(ms);
		},
	});

	assert.equal(surfnet, FAKE_SURFNET);
	assert.equal(attempts, 6);
	assert.deepEqual(sleeps, [100, 200, 400, 500, 500]);
});

test("startSurfnetWithRetry does not retry non-port errors", async () => {
	const sleeps: number[] = [];
	let attempts = 0;
	const fatal = new Error("surfnet aborted: invalid feature flag");

	await assert.rejects(
		() =>
			startSurfnetWithRetry(TEST_CONFIG, {
				start: () => {
					attempts += 1;
					throw fatal;
				},
				sleep: async (ms) => {
					sleeps.push(ms);
				},
			}),
		(error) => error === fatal,
	);

	assert.equal(attempts, 1);
	assert.deepEqual(sleeps, []);
});

test("startSurfnetWithRetry rethrows after exhausting maxAttempts", async () => {
	const sleeps: number[] = [];
	let attempts = 0;

	await assert.rejects(
		() =>
			startSurfnetWithRetry(TEST_CONFIG, {
				maxAttempts: 3,
				baseDelayMs: 50,
				maxDelayMs: 500,
				start: () => {
					attempts += 1;
					throw new Error(
						`attempt ${attempts}: Io(Os { code: 98, kind: AddrInUse, message: "Address already in use" })`,
					);
				},
				sleep: async (ms) => {
					sleeps.push(ms);
				},
			}),
		/attempt 3:.*AddrInUse/,
	);

	assert.equal(attempts, 3);
	assert.deepEqual(sleeps, [50, 100]);
});

test("startSurfnetWithRetry validates maxAttempts", async () => {
	for (const invalid of [0, -1, 1.5, Number.NaN]) {
		await assert.rejects(
			() =>
				startSurfnetWithRetry(TEST_CONFIG, {
					maxAttempts: invalid,
					start: () => FAKE_SURFNET,
				}),
			RangeError,
		);
	}
});
