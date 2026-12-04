import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { describe, expect, it } from "vitest";

import { extractCliModel } from "../src/model.ts";

const here = dirname(fileURLToPath(import.meta.url));
const idls = join(here, "../../../codama/idls");

describe("extractCliModel", () => {
	it("maps the counter program to commands, flags, and fetch seeds", () => {
		const root = JSON.parse(
			readFileSync(join(idls, "counter_program.json"), "utf8"),
		);
		const model = extractCliModel(root);

		expect(model.programSnake).toBe("counter_program");
		expect(model.programKebab).toBe("counter-program");
		expect(model.instructions.map((instruction) => instruction.snake)).toEqual([
			"initialize",
			"increment",
		]);

		const initialize = model.instructions[0]!;
		expect(initialize.args.map((arg) => arg.snake)).toEqual(["bump"]);
		expect(initialize.accounts.map((account) => account.snake)).toEqual([
			"authority",
			"counter",
			"system_program",
		]);

		const counter = initialize.accounts[1]!;
		expect(counter.resolution).toEqual({
			resolution: "pda",
			pascal: "Counter",
			seeds: [{ seed: "account", account: "authority" }],
		});
		const system = initialize.accounts[2]!;
		expect(system.resolution).toEqual({
			resolution: "constant",
			address: "11111111111111111111111111111111",
		});

		expect(model.accounts).toHaveLength(1);
		expect(
			model.accounts[0]!.seeds?.filter((seed) => !seed.constant).map((seed) =>
				seed.snake
			),
		).toEqual(["authority"]);
	});

	it("names only instructions that carry a recorded compute unit budget", () => {
		const root = JSON.parse(
			readFileSync(join(idls, "counter_program.json"), "utf8"),
		);
		root.program.instructions[0].plugins = [
			{ kind: "pluginNode", name: "anchor" },
		];
		root.program.instructions[1].plugins = [
			{
				kind: "pluginNode",
				name: "pinaComputeUnits",
				payload: { measured: 379, limit: 800 },
			},
		];

		const model = extractCliModel(root);

		expect(model.instructions[0]).not.toHaveProperty("computeUnitLimitName");
		expect(model.instructions[1]?.computeUnitLimitName).toBe("increment");
	});

	it("rejects unsupported argument shapes", () => {
		expect(() =>
			extractCliModel({
				program: {
					name: "broken",
					publicKey: "11111111111111111111111111111111",
					version: "0.0.0",
					instructions: [
						{
							name: "go",
							arguments: [{ name: "amount", type: { kind: "amountTypeNode" } }],
						},
					],
				},
			})
		).toThrow(/not supported/);
	});

	it("carries the program docs through to the model", () => {
		const program = {
			name: "docs_program",
			publicKey: "11111111111111111111111111111111",
			version: "0.0.0",
			instructions: [],
		};
		const documented = extractCliModel({
			program: {
				...program,
				docs: ["Docs program description.", "", "Second paragraph."],
			},
		});
		expect(documented.docs).toEqual([
			"Docs program description.",
			"",
			"Second paragraph.",
		]);
		expect(documented.about).toBe("Docs program description");

		const undocumented = extractCliModel({ program });
		expect(undocumented.docs).toEqual([]);
		expect(undocumented.about).toBe("Command-line interface for docsProgram");
	});

	it("extracts compact instruction string and byte-vector arguments", () => {
		const model = extractCliModel({
			program: {
				name: "compact_ix_program",
				publicKey: "11111111111111111111111111111111",
				version: "0.0.0",
				instructions: [
					{
						name: "verifyPayload",
						arguments: [
							{
								name: "memo",
								type: {
									kind: "preOffsetTypeNode",
									offset: 0,
									strategy: "relative",
									type: {
										kind: "sizePrefixTypeNode",
										prefix: {
											kind: "numberTypeNode",
											format: "u8",
											endian: "le",
										},
										type: { kind: "stringTypeNode", encoding: "utf8" },
									},
								},
							},
							{
								name: "signature",
								type: {
									kind: "postOffsetTypeNode",
									offset: 0,
									strategy: "relative",
									type: {
										kind: "sizePrefixTypeNode",
										prefix: {
											kind: "numberTypeNode",
											format: "u16",
											endian: "le",
										},
										type: { kind: "bytesTypeNode" },
									},
								},
							},
							{
								name: "fixedPayload",
								type: {
									kind: "fixedSizeTypeNode",
									size: 66,
									type: {
										kind: "sizePrefixTypeNode",
										prefix: {
											kind: "numberTypeNode",
											format: "u16",
											endian: "le",
										},
										type: { kind: "bytesTypeNode" },
									},
								},
							},
						],
					},
				],
			},
		});

		expect(model.instructions[0]?.args.map((arg) => [arg.snake, arg.type.kind]))
			.toEqual([
				["memo", "fixedString"],
				["signature", "byteVec"],
				["fixed_payload", "byteVec"],
			]);
	});
});
