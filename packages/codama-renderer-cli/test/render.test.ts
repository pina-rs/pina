import {
	mkdirSync,
	mkdtempSync,
	readdirSync,
	readFileSync,
	rmSync,
	writeFileSync,
} from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

import { afterAll, describe, expect, it } from "vitest";

import { renderDart } from "../src/dart.ts";
import { extractCliModel } from "../src/model.ts";
import { renderTypeScript } from "../src/typescript.ts";

const here = dirname(fileURLToPath(import.meta.url));
const idls = join(here, "../../../codama/idls");
const tempRoots: string[] = [];

function renderCounterProgram(): Map<string, string> {
	const root = JSON.parse(
		readFileSync(join(idls, "counter_program.json"), "utf8"),
	);
	return renderTypeScript(extractCliModel(root), {
		clientImportPath: "../../../js/counter_program/src/generated/index",
	});
}

afterAll(() => {
	for (const root of tempRoots) {
		rmSync(root, { recursive: true, force: true });
	}
});

describe("renderTypeScript", () => {
	it("keeps replacement patterns in an IDL address inside its string literal", () => {
		const model = extractCliModel(
			JSON.parse(readFileSync(join(idls, "counter_program.json"), "utf8")),
		);
		model.programAddress = "$&$`$'";
		const files = renderTypeScript(model, { clientImportPath: "../client" });

		expect(files.get("src/context.ts")).toContain(
			JSON.stringify(model.programAddress),
		);
	});

	it("emits a runnable commander app importing the generated client", () => {
		const files = renderCounterProgram();

		const names = [...files.keys()].sort();
		expect(names).toEqual([
			"README.md",
			"package.json",
			"src/bytes.ts",
			"src/client.ts",
			"src/commands/increment.ts",
			"src/commands/initialize.ts",
			"src/context.ts",
			"src/endpoint.ts",
			"src/fetch.ts",
			"src/main.ts",
			"tsconfig.json",
		]);

		const initialize = files.get("src/commands/initialize.ts")!;
		expect(initialize).toContain("getInitializeInstructionAsync");
		expect(initialize).toContain('.requiredOption("--bump <bump>"');
		expect(initialize).toContain("context.payer");

		const main = files.get("src/main.ts")!;
		expect(main).toContain("program.addCommand(initializeCommand);");
		expect(main).toContain("program.addCommand(fetchCommand);");
		// The program's own documentation becomes the app's description.
		const model = extractCliModel(
			JSON.parse(readFileSync(join(idls, "counter_program.json"), "utf8")),
		);
		expect(model.docs.length).toBeGreaterThan(0);
		expect(main).toContain(
			`.description(${JSON.stringify(model.docs.join("\n"))})`,
		);

		const client = files.get("src/client.ts")!;
		expect(client).toContain(
			'from "../../../js/counter_program/src/generated/index"',
		);
	});

	it("declares every external import in package.json", () => {
		const files = renderCounterProgram();
		const manifest = JSON.parse(files.get("package.json")!) as {
			dependencies: Record<string, string>;
			devDependencies: Record<string, string>;
		};
		expect(manifest.dependencies["@cliffy/command"]).toBeUndefined();
		expect(manifest.dependencies.commander).toBeDefined();

		const declared = new Set([
			...Object.keys(manifest.dependencies),
			...Object.keys(manifest.devDependencies),
		]);
		const imported = new Set<string>();
		for (const [name, source] of files) {
			if (name === "package.json") continue;
			for (
				const match of source.matchAll(/(?:from|import)\s+["']([^"']+)["']/g)
			) {
				const specifier = match[1];
				if (specifier.startsWith(".") || specifier.startsWith("node:")) {
					continue;
				}
				const scope = specifier.startsWith("@")
					? specifier.split("/").slice(0, 2).join("/")
					: specifier.split("/")[0];
				imported.add(scope);
			}
		}
		for (const scope of imported) {
			expect(declared.has(scope), `undeclared import: ${scope}`).toBe(true);
		}
	});

	it("decodes @file, base64:, hex:, 0x, and base58 byte payloads", async () => {
		const files = renderCounterProgram();
		const tempRoot = mkdtempSync(join(here, ".tmp-bytes-"));
		tempRoots.push(tempRoot);
		mkdirSync(join(tempRoot, "src"), { recursive: true });
		writeFileSync(
			join(tempRoot, "src", "bytes.ts"),
			files.get("src/bytes.ts")!,
		);
		const module = await import(
			pathToFileURL(join(tempRoot, "src", "bytes.ts")).href
		);

		const payload = Uint8Array.from(
			{ length: 2420 },
			(_, index) => index & 0xff,
		);
		const hex = Buffer.from(payload).toString("hex");
		const b64 = Buffer.from(payload).toString("base64");
		const base58Alphabet =
			"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
		const encodeBase58 = (input: Uint8Array): string => {
			let value = 0n;
			for (const byte of input) {
				value = value * 256n + BigInt(byte);
			}
			let encoded = "";
			while (value > 0n) {
				encoded = base58Alphabet[Number(value % 58n)]! + encoded;
				value /= 58n;
			}
			let leading = 0;
			while (leading < input.length && input[leading] === 0) {
				leading += 1;
			}
			return "1".repeat(leading) + encoded;
		};
		const b58 = encodeBase58(payload);
		const filePath = join(tempRoot, "sig.bin");
		writeFileSync(filePath, payload);

		expect(module.decodeBytesArg("--sig", `@${filePath}`)).toEqual(payload);
		expect(module.decodeBytesArg("--sig", `base64:${b64}`)).toEqual(payload);
		expect(module.decodeBytesArg("--sig", "base64:")).toEqual(
			new Uint8Array(0),
		);
		expect(module.decodeBytesArg("--sig", "base64:Zg==")).toEqual(
			new TextEncoder().encode("f"),
		);
		expect(module.decodeBytesArg("--sig", "base64:Zm8=")).toEqual(
			new TextEncoder().encode("fo"),
		);
		expect(module.decodeBytesArg("--sig", "base64:Zm9v")).toEqual(
			new TextEncoder().encode("foo"),
		);
		expect(module.decodeBytesArg("--sig", `hex:${hex}`)).toEqual(payload);
		expect(module.decodeBytesArg("--sig", `0x${hex}`)).toEqual(payload);
		expect(module.decodeBytesArg("--sig", "hex:")).toEqual(new Uint8Array(0));
		expect(module.decodeBytesArg("--sig", "")).toEqual(new Uint8Array(0));
		expect(module.decodeBytesArg("--sig", "11")).toEqual(
			new Uint8Array([0, 0]),
		);
		expect(module.decodeBytesArg("--sig", "2NEpo7TZRRrLZSi2U")).toEqual(
			new TextEncoder().encode("Hello World!"),
		);
		expect(module.decodeBytesArg("--sig", b58)).toEqual(payload);

		const oversizedPath = join(tempRoot, "big.bin");
		writeFileSync(
			oversizedPath,
			new Uint8Array(module.MAX_BYTE_ARG_FILE_BYTES + 1),
		);
		for (
			const bad of [
				"@",
				"@/nonexistent/pina/path/does_not_exist.bin",
				`@${oversizedPath}`,
				"hex:abc",
				"0xzz",
				"base64:abc",
				"base64:@@@@",
				"base64:Zh==",
				"base64:Zm9=",
				"0OIl",
				"11\u00e9",
			]
		) {
			expect(() => module.decodeBytesArg("--sig", bad), bad).toThrow();
		}
	});

	it("treats only exact loopback hosts as local for plaintext http", async () => {
		const files = renderCounterProgram();
		const tempRoot = mkdtempSync(join(here, ".tmp-render-"));
		tempRoots.push(tempRoot);
		mkdirSync(join(tempRoot, "src"), { recursive: true });
		writeFileSync(
			join(tempRoot, "src", "endpoint.ts"),
			files.get("src/endpoint.ts")!,
		);
		const module = await import(
			pathToFileURL(join(tempRoot, "src", "endpoint.ts")).href
		);

		for (
			const endpoint of [
				"https://rpc.example.com",
				"http://localhost",
				"http://localhost:8899",
				"http://127.0.0.1:8899",
				"http://[::1]:8899",
			]
		) {
			expect(module.endpointIsSecure(endpoint), endpoint).toBe(true);
		}
		for (
			const endpoint of [
				"http://localhost.evil.com",
				"http://127.0.0.1.evil.com",
				"http://127.0.0.1@evil.com",
				"http://user:password@localhost",
				"http://evil.com",
				"http://example.com/localhost",
				"http://192.168.0.10",
				"ftp://localhost",
			]
		) {
			expect(module.endpointIsSecure(endpoint), endpoint).toBe(false);
		}
	});

	it("requests the client's recorded limit only for measured instructions", () => {
		const root = JSON.parse(
			readFileSync(join(idls, "counter_program.json"), "utf8"),
		) as {
			program: { instructions: { name: string; plugins?: unknown[] }[] };
		};
		for (const instruction of root.program.instructions) {
			instruction.plugins = instruction.name === "increment"
				? [{
					kind: "pluginNode",
					name: "pinaComputeUnits",
					payload: { measured: 379, limit: 800 },
				}]
				: [];
		}
		const files = renderTypeScript(extractCliModel(root as never), {
			clientImportPath: "../../../js/counter_program/src/generated/index",
		});

		const increment = files.get("src/commands/increment.ts")!;
		expect(increment).toContain(
			'import { getIncrementInstructionAsync, INCREMENT_COMPUTE_UNIT_LIMIT } from "../client";',
		);
		expect(increment).toContain(
			"await context.send(instruction, INCREMENT_COMPUTE_UNIT_LIMIT);",
		);

		const initialize = files.get("src/commands/initialize.ts")!;
		expect(initialize).not.toContain("COMPUTE_UNIT_LIMIT");
		expect(initialize).toContain("await context.send(instruction);");

		const context = files.get("src/context.ts")!;
		expect(context).toContain('"--compute-unit-limit <units>"');
		expect(context).toContain('"--tx-version <version>"');
		expect(context).toContain("createTransactionMessage({ version: 1 })");
		expect(context).toContain("setTransactionMessageConfig");
		expect(context).toContain("setTransactionMessageComputeUnitLimit");
		expect(files.get("README.md")!).toContain("--compute-unit-limit");
		expect(files.get("README.md")!).toContain("--tx-version");
	});

	it("names the client constant in the client's constant case", () => {
		const root = JSON.parse(
			readFileSync(join(idls, "counter_program.json"), "utf8"),
		) as {
			program: { instructions: { name: string; plugins?: unknown[] }[] };
		};
		root.program.instructions = root.program.instructions
			.filter((instruction) => instruction.name === "increment")
			.map((instruction) => ({
				...instruction,
				name: "incrementV2",
				plugins: [{ kind: "pluginNode", name: "pinaComputeUnits" }],
			}));
		const files = renderTypeScript(extractCliModel(root as never), {
			clientImportPath: "../../../js/counter_program/src/generated/index",
		});

		expect(files.get("src/commands/increment_v2.ts")!).toContain(
			"INCREMENT_V2_COMPUTE_UNIT_LIMIT",
		);
	});

	it("wires ownership and validation into the emitted runtime", () => {
		const files = renderCounterProgram();
		const fetch = files.get("src/fetch.ts")!;
		expect(fetch).toContain(
			"account.programAddress !== context.programAddress",
		);
		expect(fetch).toContain("import { CliContext, CliError,");

		const context = files.get("src/context.ts")!;
		expect(context).toContain("endpointIsSecure");
		expect(context).toContain('pubkey("--program-id", options.programId)');
	});
});

describe("renderDart", () => {
	it("defaults generated Dart CLIs to Transaction v1 with --tx-version fallback", () => {
		const root = JSON.parse(
			readFileSync(join(idls, "counter_program.json"), "utf8"),
		);
		const files = renderDart(extractCliModel(root), {
			packageName: "pina_cli_apps",
			clientBarrel: "package:pina_codama_clients/counter_program.dart",
		});

		const budget = files.get("lib/src/compute_budget.dart")!;
		expect(budget).toContain(
			"TransactionVersion version = TransactionVersion.v1",
		);
		expect(budget).toContain("setTransactionMessageConfig");
		expect(budget).toContain("V1TransactionConfig");
		expect(budget).toContain("parseTransactionVersion");

		const context = files.get("lib/src/counter_program/context.dart")!;
		expect(context).toContain("final TransactionVersion txVersion;");
		expect(context).toContain(
			"SendTransactionConfig(encoding: WireTransactionEncoding.base64)",
		);
		expect(context).toContain(
			"txVersion == TransactionVersion.v1 ? defaultV1ComputeUnitLimit : null",
		);

		const main = files.get("lib/src/counter_program/main.dart")!;
		expect(main).toContain("'tx-version'");
		expect(main).toContain("defaultsTo: 'v1'");
		expect(files.has("lib/src/counter_program/types.dart")).toBe(false);
	});

	it("renders defined enums, nested structs, options, and typed arrays in TypeScript and Dart CLIs", () => {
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
									name: "cap",
									type: { kind: "numberTypeNode", format: "u64", endian: "le" },
								},
								{
									name: "authority",
									type: { kind: "publicKeyTypeNode" },
								},
								{
									name: "tier",
									type: { kind: "definedTypeLinkNode", name: "feeTier" },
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
								name: "fee",
								type: { kind: "definedTypeLinkNode", name: "feeConfig" },
							},
							{
								name: "fallback",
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
										size: 43,
										type: { kind: "definedTypeLinkNode", name: "feeConfig" },
									},
								},
							},
							{
								name: "pair",
								type: {
									kind: "arrayTypeNode",
									item: { kind: "definedTypeLinkNode", name: "feeConfig" },
									count: { kind: "fixedCountNode", value: 2 },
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
									name: "tier",
									type: { kind: "definedTypeLinkNode", name: "feeTier" },
								},
								{
									name: "fee",
									type: { kind: "definedTypeLinkNode", name: "feeConfig" },
								},
								{
									name: "fallback",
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
											size: 43,
											type: { kind: "definedTypeLinkNode", name: "feeConfig" },
										},
									},
								},
							],
						},
					},
				],
			},
		};

		const model = extractCliModel(root);
		const tsFiles = renderTypeScript(model, {
			clientImportPath: "../../../js/pod_types_program/src/generated/index",
		});
		const tsTypes = tsFiles.get("src/types.ts")!;
		expect(tsTypes).toContain('import * as clientTypes from "./client";');
		expect(tsTypes).toContain("export function parseDefinedStrFeeTier(");
		expect(tsTypes).toContain("export function parseDefinedJsonFeeTier(");
		expect(tsTypes).toContain('case "vip-tier":');
		expect(tsTypes).toContain("return clientTypes.FeeTier.VipTier;");
		expect(tsTypes).toContain("export function parseDefinedStrFeeConfig(");
		expect(tsTypes).toContain("export function parseDefinedJsonFeeConfig(");
		expect(tsTypes).toContain("Object.hasOwn(record, snake)");
		expect(tsTypes).toContain("Object.hasOwn(record, camel)");
		expect(tsTypes).toContain("export function parseJsonOption<T>(");
		expect(tsTypes).toContain("export function formatJsonValue(");
		expect(tsTypes).toContain("u128:");
		expect(tsFiles.get("src/commands/configure.ts")!).toContain(
			'import * as types from "../types";',
		);
		expect(tsFiles.get("src/fetch.ts")!).toContain(
			'import { formatJsonValue } from "./types";',
		);

		const dartFiles = renderDart(model, {
			packageName: "pina_cli_apps",
			clientBarrel: "package:pina_codama_clients/pod_types_program.dart",
		});
		const dartTypes = dartFiles.get("lib/src/pod_types_program/types.dart")!;
		expect(dartTypes).toContain(
			"import 'package:pina_codama_clients/pod_types_program.dart' as client_types;",
		);
		expect(dartTypes).toContain(
			"client_types.FeeTier parseDefinedStrFeeTier(",
		);
		expect(dartTypes).toContain(
			"client_types.FeeTier parseDefinedJsonFeeTier(",
		);
		expect(dartTypes).toContain("return client_types.FeeTier.vipTier;");
		expect(dartTypes).toContain(
			"client_types.FeeConfig parseDefinedStrFeeConfig(",
		);
		expect(dartTypes).toContain(
			"client_types.FeeConfig parseDefinedJsonFeeConfig(",
		);
		expect(dartTypes).toContain(
			"encodeDefinedFeeConfigJson(client_types.FeeConfig value)",
		);
		expect(dartTypes).toContain("Object? encodeJsonOption<T>(");
		expect(dartTypes).toContain("'u128':");
		expect(dartTypes).toContain(
			"import 'package:solana_kit_address/solana_kit_address.dart';",
		);
		expect(
			dartFiles.get("lib/src/pod_types_program/commands/configure.dart")!,
		).toContain("import '../types.dart';");
		expect(
			dartFiles.get("lib/src/pod_types_program/commands/fetch.dart")!,
		).toContain("encodeDefinedFeeConfigJson(account.data.fee)");
		expect(
			dartFiles.get("lib/src/pod_types_program/commands/fetch.dart")!,
		).toContain("encodeJsonOption(account.data.fallback");

		// Defined types named `json`, `address`, `number`, `foo`, and `fooValue` never collide
		// with runtime imports, globals, or each other; boolean alias args and account-only
		// `[bool; 2]` also render cleanly.
		const edgeModel = extractCliModel({
			program: {
				name: "edge_program",
				publicKey: "11111111111111111111111111111111",
				version: "0.0.0",
				definedTypes: [
					{
						name: "json",
						type: {
							kind: "structTypeNode",
							fields: [
								{
									name: "code",
									type: { kind: "numberTypeNode", format: "u8", endian: "le" },
								},
							],
						},
					},
					{
						name: "address",
						type: {
							kind: "enumTypeNode",
							size: { kind: "numberTypeNode", format: "u8", endian: "le" },
							variants: [{ kind: "enumEmptyVariantTypeNode", name: "primary" }],
						},
					},
					{
						name: "number",
						type: {
							kind: "enumTypeNode",
							size: { kind: "numberTypeNode", format: "u8", endian: "le" },
							variants: [{ kind: "enumEmptyVariantTypeNode", name: "zero" }],
						},
					},
					{
						name: "foo",
						type: {
							kind: "enumTypeNode",
							size: { kind: "numberTypeNode", format: "u8", endian: "le" },
							variants: [{ kind: "enumEmptyVariantTypeNode", name: "a" }],
						},
					},
					{
						name: "fooValue",
						type: {
							kind: "enumTypeNode",
							size: { kind: "numberTypeNode", format: "u8", endian: "le" },
							variants: [{ kind: "enumEmptyVariantTypeNode", name: "b" }],
						},
					},
					{
						name: "flagAlias",
						type: { kind: "booleanTypeNode" },
					},
				],
				instructions: [
					{
						name: "setFlags",
						arguments: [
							{
								name: "payload",
								type: { kind: "definedTypeLinkNode", name: "json" },
							},
							{
								name: "addrKind",
								type: { kind: "definedTypeLinkNode", name: "address" },
							},
							{
								name: "numKind",
								type: { kind: "definedTypeLinkNode", name: "number" },
							},
							{
								name: "foo",
								type: { kind: "definedTypeLinkNode", name: "foo" },
							},
							{
								name: "fooValue",
								type: { kind: "definedTypeLinkNode", name: "fooValue" },
							},
							{
								name: "enabled",
								type: { kind: "definedTypeLinkNode", name: "flagAlias" },
							},
						],
					},
				],
			},
		});
		const edgeTs = renderTypeScript(edgeModel, {
			clientImportPath: "../../../js/edge_program/src/generated/index",
		});
		const edgeTsTypes = edgeTs.get("src/types.ts")!;
		expect(edgeTsTypes).toContain('import * as clientTypes from "./client";');
		expect(edgeTsTypes).not.toContain("import { Address");
		expect(edgeTsTypes).toContain("export function parseDefinedStrJson(");
		expect(edgeTsTypes).toContain("export function parseDefinedJsonJson(");
		expect(edgeTsTypes).toContain("export function parseDefinedStrFoo(");
		expect(edgeTsTypes).toContain("export function parseDefinedJsonFoo(");
		expect(edgeTsTypes).toContain("export function parseDefinedStrFooValue(");
		expect(edgeTsTypes).toContain("export function parseDefinedJsonFooValue(");
		expect(edgeTsTypes).toContain("export function parseJson(");
		const setFlagsTs = edgeTs.get("src/commands/set_flags.ts")!;
		expect(setFlagsTs).toContain("CliError");
		expect(setFlagsTs).toContain('normalized === "false"');
		expect(setFlagsTs).toContain("types.parseDefinedStrJson(");
		expect(setFlagsTs).toContain("types.parseDefinedStrFoo(");
		expect(setFlagsTs).toContain("types.parseDefinedStrFooValue(");

		const edgeDart = renderDart(edgeModel, {
			packageName: "pina_cli_apps",
			clientBarrel: "package:pina_codama_clients/edge_program.dart",
		});
		const edgeDartTypes = edgeDart.get("lib/src/edge_program/types.dart")!;
		expect(edgeDartTypes).toContain(
			"client_types.Json parseDefinedStrJson(",
		);
		expect(edgeDartTypes).toContain(
			"client_types.Foo parseDefinedStrFoo(",
		);
		expect(edgeDartTypes).toContain(
			"client_types.Foo parseDefinedJsonFoo(",
		);
		expect(edgeDartTypes).toContain(
			"client_types.FooValue parseDefinedStrFooValue(",
		);
		expect(edgeDartTypes).toContain(
			"client_types.FooValue parseDefinedJsonFooValue(",
		);
		expect(edgeDartTypes).toContain("Object? parseJson(");

		const boolListModel = extractCliModel({
			program: {
				name: "bool_list_program",
				publicKey: "11111111111111111111111111111111",
				version: "0.0.0",
				accounts: [
					{
						name: "flags",
						data: {
							kind: "structTypeNode",
							fields: [
								{
									name: "bits",
									type: {
										kind: "arrayTypeNode",
										item: { kind: "booleanTypeNode" },
										count: { kind: "fixedCountNode", value: 2 },
									},
								},
							],
						},
					},
				],
			},
		});
		const boolListDart = renderDart(boolListModel, {
			packageName: "pina_cli_apps",
			clientBarrel: "package:pina_codama_clients/bool_list_program.dart",
		});
		expect(boolListDart.has("lib/src/bool_list_program/types.dart")).toBe(true);
	});
});
