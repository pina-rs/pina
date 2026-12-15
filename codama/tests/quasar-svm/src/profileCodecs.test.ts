import { getU16Decoder, isNone, isSome } from "@solana/kit";
import { describe, expect, test } from "vitest";

import {
	getAddTagInstructionDataEncoder,
	getInitializeInstructionDataDecoder,
	getInitializeInstructionDataEncoder,
	getProfileStateDecoder,
	getProfileStateEncoder,
} from "../../../clients/js/profile_program/src";
import { getPinaPodOptionTagDecoder } from "../../../clients/js/profile_program/src/generated/pinaPodCodecs";

describe("profile generated codecs", () => {
	test("instruction encoders start the payload right after the discriminator", () => {
		const initialize = getInitializeInstructionDataEncoder().encode({
			bump: 42,
			name: "A",
			bio: "hello",
		});
		const addTag = getAddTagInstructionDataEncoder().encode({ tag: 10 });

		// ABI 0.21 records these instructions as snapshots, so no migration
		// version byte sits between the discriminator and the payload.
		expect(initialize).toHaveLength(164);
		expect(Array.from(initialize.slice(0, 4))).toEqual([0, 42, 1, 65]);
		expect(addTag).toHaveLength(9);
		expect(Array.from(addTag.slice(0, 2))).toEqual([2, 10]);
	});

	test("account decoder consumes the migration envelope before state", () => {
		const data = new Uint8Array(241);
		data[0] = 1;
		data[2] = 42;
		data[3] = 1;
		data[4] = "A".charCodeAt(0);
		data[240] = 1;

		const state = getProfileStateDecoder().decode(data);

		expect(state.discriminator).toBe(1);
		expect(state.bump).toBe(42);
		expect(state.name).toBe("A");
		expect(state.bio).toBe("");
		expect(state.tags).toEqual([]);
		expect(isNone(state.favoriteTag)).toBe(true);
		expect(state.active).toBe(true);
	});

	test("semantic decoders reject bounded lengths beyond capacity", () => {
		const invalidName = new Uint8Array(241);
		invalidName[0] = 1;
		invalidName[3] = 33;

		const invalidTags = new Uint8Array(241);
		invalidTags[0] = 1;
		invalidTags[165] = 9;

		expect(() => getProfileStateDecoder().decode(invalidName)).toThrow();
		expect(() => getProfileStateDecoder().decode(invalidTags)).toThrow();
	});

	test("semantic encoders reject values beyond capacity", () => {
		const base = {
			bump: 7,
			name: "",
			bio: "",
			tags: [] as bigint[],
			favoriteTag: null,
			active: true,
		};

		expect(() =>
			getProfileStateEncoder().encode({ ...base, name: "x".repeat(33) })
		).toThrow();
		expect(() =>
			getProfileStateEncoder().encode({
				...base,
				tags: Array.from({ length: 9 }, (_, index) => BigInt(index)),
			})
		).toThrow();
	});

	test("decoders reject the wrong discriminator and non-canonical booleans", () => {
		const wrongInstruction = new Uint8Array(165);
		wrongInstruction[0] = 1;
		expect(() => getInitializeInstructionDataDecoder().decode(wrongInstruction))
			.toThrow(/invalid discriminator/);

		const account = emptyProfileAccount();
		account[240] = 2;
		expect(() => getProfileStateDecoder().decode(account)).toThrow(
			/invalid PinaPod boolean/,
		);
	});

	test("option codecs preserve values and reject non-canonical tags", () => {
		const encoded = getProfileStateEncoder().encode({
			bump: 7,
			name: "",
			bio: "",
			tags: [],
			favoriteTag: 42n,
			active: true,
		});
		expect(Array.from(encoded.slice(231, 240))).toEqual([
			1,
			42,
			0,
			0,
			0,
			0,
			0,
			0,
			0,
		]);
		const decoded = getProfileStateDecoder().decode(encoded);
		expect(isSome(decoded.favoriteTag)).toBe(true);
		if (isSome(decoded.favoriteTag)) {
			expect(decoded.favoriteTag.value).toBe(42n);
		}

		const invalid = emptyProfileAccount();
		invalid[231] = 2;
		expect(() => getProfileStateDecoder().decode(invalid)).toThrow(
			/invalid PinaPod option tag/,
		);

		const inactivePayload = emptyProfileAccount();
		inactivePayload.fill(0xff, 232, 240);
		expect(
			isNone(getProfileStateDecoder().decode(inactivePayload).favoriteTag),
		).toBe(true);
	});

	test("wide option tags accept only zero and one", () => {
		const decoder = getPinaPodOptionTagDecoder(getU16Decoder());
		expect(decoder.decode(Uint8Array.of(0, 0))).toBe(0);
		expect(decoder.decode(Uint8Array.of(1, 0))).toBe(1);
		expect(() => decoder.decode(Uint8Array.of(2, 0))).toThrow(
			/invalid PinaPod option tag/,
		);
		expect(() => decoder.decode(Uint8Array.of(0, 1))).toThrow(
			/invalid PinaPod option tag/,
		);
	});

	test("bounded text validation is strict UTF-8 and preserves embedded NULs", () => {
		const account = emptyProfileAccount();
		account.set([3, 65, 0, 66], 3);
		expect(getProfileStateDecoder().decode(account).name).toBe("A\0B");

		account.set([1, 0xff, 0, 0], 3);
		expect(() => getProfileStateDecoder().decode(account)).toThrow();
	});

	test("tree-shakes unused PinaPod helpers out of pinaPodCodecs", async () => {
		const helpers = await import(
			"../../../clients/js/profile_program/src/generated/pinaPodCodecs"
		);
		expect("getPinaPodOptionTagDecoder" in helpers).toBe(true);
		expect("getPinaPodEnumDecoder" in helpers).toBe(false);
		expect("getPinaPodBoundedArrayEncoder" in helpers).toBe(false);
	});
});

function emptyProfileAccount(): Uint8Array {
	const account = new Uint8Array(241);
	account[0] = 1;
	return account;
}
