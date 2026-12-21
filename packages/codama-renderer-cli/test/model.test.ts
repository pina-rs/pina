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

	it("extracts defined enums, nested structs, options, arrays, and enforces cycle and depth limits", () => {
		const root = {
			program: {
				name: "pod_types_program",
				publicKey: "11111111111111111111111111111111",
				version: "0.0.0",
				definedTypes: [
					{
						name: "feeTier",
						type: {
							kind: "enumTypeNode",
							size: { kind: "numberTypeNode", format: "u8", endian: "le" },
							variants: [
								{ kind: "enumEmptyVariantTypeNode", name: "standard" },
								{
									kind: "enumEmptyVariantTypeNode",
									name: "vipTier",
									discriminator: 1,
								},
							],
						},
					},
					{
						name: "feeConfig",
						type: {
							kind: "structTypeNode",
							fields: [
								{
									name: "bps",
									type: { kind: "numberTypeNode", format: "u16", endian: "le" },
								},
								{
									name: "tier",
									type: {
										kind: "fixedSizeTypeNode",
										size: 1,
										type: { kind: "definedTypeLinkNode", name: "feeTier" },
									},
								},
							],
						},
					},
					{
						name: "marketPolicy",
						type: {
							kind: "structTypeNode",
							fields: [
								{
									name: "primary",
									type: { kind: "definedTypeLinkNode", name: "feeConfig" },
								},
								{
									name: "backup",
									type: {
										kind: "optionTypeNode",
										fixed: true,
										prefix: {
											kind: "numberTypeNode",
											format: "u8",
											endian: "le",
										},
										item: {
											kind: "fixedSizeTypeNode",
											size: 3,
											type: { kind: "definedTypeLinkNode", name: "feeConfig" },
										},
									},
								},
							],
						},
					},
				],
				instructions: [
					{
						name: "configure",
						arguments: [
							{
								name: "tier",
								type: { kind: "definedTypeLinkNode", name: "feeTier" },
							},
							{
								name: "policy",
								type: { kind: "definedTypeLinkNode", name: "marketPolicy" },
							},
							{
								name: "entries",
								type: {
									kind: "arrayTypeNode",
									item: {
										kind: "fixedSizeTypeNode",
										size: 3,
										type: { kind: "definedTypeLinkNode", name: "feeConfig" },
									},
									count: {
										kind: "prefixedCountNode",
										prefix: {
											kind: "numberTypeNode",
											format: "u16",
											endian: "le",
										},
									},
								},
							},
						],
					},
				],
				accounts: [
					{
						name: "policyAccount",
						data: {
							kind: "structTypeNode",
							fields: [
								{
									name: "policy",
									type: { kind: "definedTypeLinkNode", name: "marketPolicy" },
								},
								{
									name: "tiers",
									type: {
										kind: "arrayTypeNode",
										item: { kind: "definedTypeLinkNode", name: "feeTier" },
										count: { kind: "fixedCountNode", value: 2 },
									},
								},
							],
						},
					},
				],
			},
		};

		const model = extractCliModel(root);
		expect(model.needsTypesModule).toBe(true);
		expect(model.definedTypes.map((entry) => entry.snake)).toEqual([
			"fee_config",
			"fee_tier",
			"market_policy",
		]);
		expect(model.instructions[0]?.args.map((arg) => arg.type.kind)).toEqual([
			"enum",
			"struct",
			"vec",
		]);
		expect(model.accounts[0]?.fields.map((field) => field.type.kind)).toEqual([
			"struct",
			"itemList",
		]);

		// Missing link, cycle, and depth > 8 fail closed.
		expect(() =>
			extractCliModel({
				program: {
					name: "bad",
					publicKey: "11111111111111111111111111111111",
					version: "0.0.0",
					instructions: [
						{
							name: "go",
							arguments: [
								{
									name: "x",
									type: { kind: "definedTypeLinkNode", name: "missing" },
								},
							],
						},
					],
				},
			})
		).toThrow(/missing defined type/);

		expect(() =>
			extractCliModel({
				program: {
					name: "cyclic",
					publicKey: "11111111111111111111111111111111",
					version: "0.0.0",
					definedTypes: [
						{
							name: "loopType",
							type: {
								kind: "structTypeNode",
								fields: [
									{
										name: "next",
										type: { kind: "definedTypeLinkNode", name: "loopType" },
									},
								],
							},
						},
					],
					instructions: [
						{
							name: "go",
							arguments: [
								{
									name: "x",
									type: { kind: "definedTypeLinkNode", name: "loopType" },
								},
							],
						},
					],
				},
			})
		).toThrow(/cyclic reference/);

		const makeChain = (hops: number) => ({
			program: {
				name: "deep",
				publicKey: "11111111111111111111111111111111",
				version: "0.0.0",
				definedTypes: Array.from({ length: hops }, (_, index) => ({
					name: `node${index}`,
					type: {
						kind: "structTypeNode",
						fields: [
							{
								name: "inner",
								type: index + 1 === hops
									? { kind: "numberTypeNode", format: "u8", endian: "le" }
									: { kind: "definedTypeLinkNode", name: `node${index + 1}` },
							},
						],
					},
				})),
				instructions: [
					{
						name: "go",
						arguments: [
							{
								name: "root",
								type: { kind: "definedTypeLinkNode", name: "node0" },
							},
						],
					},
				],
			},
		});
		expect(() => extractCliModel(makeChain(8))).not.toThrow();
		expect(() => extractCliModel(makeChain(9))).toThrow(
			/maximum nesting depth of 8/,
		);
	});
});
