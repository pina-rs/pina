import assert from "node:assert/strict";

import {
	type AccountRole,
	type AccountSignerMeta,
	address,
	createNoopSigner,
	type ReadonlyAccount,
	type WritableAccount,
	type WritableSignerAccount,
} from "@solana/kit";
import {
	getMigrateInstruction,
	type MigrateInput,
} from "./instructions/migrate.js";
import { MIGRATIONS_PROGRAM_PROGRAM_ADDRESS as PROGRAM } from "./programs/index.js";

const PAYER_ADDRESS = "9xQeWvG816bUx9EPjHmaT23yvVM2ZWbrrpZb9PusVFin";
const SYSTEM_ADDRESS = "11111111111111111111111111111111";
const STATE_ADDRESS = "So11111111111111111111111111111111111111112";
const MANUAL = address("MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr");
const COMPACT = address("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");

const payer = createNoopSigner(address(PAYER_ADDRESS));
const system = address(SYSTEM_ADDRESS);
const state = address(STATE_ADDRESS);
const readonly = 0 satisfies AccountRole;
const writable = 1 satisfies AccountRole;
const writableSigner = 3 satisfies AccountRole;

const funded = getMigrateInstruction({
	payer,
	systemProgram: system,
	accounts: [state, MANUAL, COMPACT],
});
const [payerMeta, systemMeta, ...migratableMetas] = funded
	.accounts satisfies readonly [
		& WritableSignerAccount<typeof PAYER_ADDRESS>
		& AccountSignerMeta<typeof PAYER_ADDRESS>,
		ReadonlyAccount<typeof SYSTEM_ADDRESS>,
		...readonly WritableAccount<string>[],
	];
assert.equal(payerMeta.signer, payer);
assert.equal(systemMeta.address, system);
assert.equal(migratableMetas[0]?.address, state);
assert.equal(funded.programAddress, PROGRAM);
assert.deepEqual(funded.data, Uint8Array.of(255));
assert.deepEqual(funded.accounts.map(({ address, role }) => [address, role]), [
	[payer.address, writableSigner],
	[system, readonly],
	[state, writable],
	[MANUAL, writable],
	[COMPACT, writable],
]);

// Arbitrary order and explicit chunk cap (`maxSteps`) produce no placeholder gaps.
const chunked = getMigrateInstruction(
	{ accounts: [COMPACT, MANUAL], maxSteps: 2 },
	{ programAddress: payer.address },
);
assert.equal(chunked.programAddress, payer.address);
assert.deepEqual(chunked.data, Uint8Array.of(255, 2));
assert.deepEqual(chunked.accounts.map(({ address, role }) => [address, role]), [
	[payer.address, readonly],
	[system, readonly],
	[COMPACT, writable],
	[MANUAL, writable],
]);

// Invalid `maxSteps` values fail closed on the client before sending.
for (const invalid of [0, 256, -1, 1.5, Number.NaN]) {
	assert.throws(
		() => getMigrateInstruction({ accounts: [state], maxSteps: invalid }),
		RangeError,
	);
}

const omitted = getMigrateInstruction({} satisfies MigrateInput);
assert.deepEqual(omitted.data, Uint8Array.of(255));
assert.deepEqual(omitted.accounts.map(({ address, role }) => [address, role]), [
	[PROGRAM, readonly],
	[system, readonly],
]);
