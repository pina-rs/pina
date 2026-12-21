/**
 * Language-neutral CLI model extracted from a Codama root node.
 *
 * Both the TypeScript and Dart emitters consume this shape so the mapping
 * rules (typed argument flags, account resolution, PDA derivation, fetch
 * commands) stay identical across languages.
 */

/** Maximum nesting depth when resolving definedTypeLinkNode graphs. */
const MAX_DEFINED_TYPE_DEPTH = 8;

export type ArgKind =
	| { kind: "number"; format: string }
	| { kind: "bool" }
	| { kind: "pubkey" }
	| { kind: "fixedBytes"; size: number }
	| { kind: "byteVec"; capacity: number }
	| { kind: "fixedString"; capacity: number }
	| { kind: "enum"; snake: string; camel: string; pascal: string }
	| { kind: "struct"; snake: string; camel: string; pascal: string }
	| { kind: "option"; item: ArgKind }
	| { kind: "fixedArray"; item: ArgKind; size: number }
	| { kind: "vec"; item: ArgKind; capacity: number };

export function argUsesTypesModule(kind: ArgKind): boolean {
	return (
		kind.kind === "enum" ||
		kind.kind === "struct" ||
		kind.kind === "option" ||
		kind.kind === "fixedArray" ||
		kind.kind === "vec"
	);
}

export interface DefinedEnumVariantModel {
	snake: string;
	camel: string;
	pascal: string;
	kebab: string;
	value: number;
}

export interface DefinedEnumModel {
	kind: "enum";
	snake: string;
	camel: string;
	pascal: string;
	variants: DefinedEnumVariantModel[];
}

export interface DefinedStructArgField {
	snake: string;
	camel: string;
	type: ArgKind;
}

export interface DefinedStructModel {
	kind: "struct";
	snake: string;
	camel: string;
	pascal: string;
	argFields: DefinedStructArgField[] | null;
	fetchFields: FieldModel[] | null;
}

export type DefinedTypeModel = DefinedEnumModel | DefinedStructModel;

export interface ArgModel {
	snake: string;
	camel: string;
	docs: string[];
	type: ArgKind;
}

export type SeedModel =
	| { seed: "utf8"; value: string }
	| { seed: "pubkey"; value: string }
	| { seed: "account"; account: string }
	| { seed: "arg"; arg: string; type: ArgKind };

export type Resolution =
	| { resolution: "constant"; address: string }
	| { resolution: "pda"; pascal: string; seeds: SeedModel[] }
	| { resolution: "payer" }
	| { resolution: "required" };

export interface AccountRefModel {
	snake: string;
	camel: string;
	docs: string[];
	isOptional: boolean;
	resolution: Resolution;
}

export interface InstructionModel {
	snake: string;
	camel: string;
	pascal: string;
	docs: string[];
	args: ArgModel[];
	accounts: AccountRefModel[];
	/** The generated client exposes an `…InstructionAsync` builder when any
	 * account default needs PDA resolution at send time. */
	hasAsyncBuilder: boolean;
	/** The instruction's name exactly as the IDL spells it, which the generated
	 * clients derive their compute unit constants from. Absent when the IDL
	 * records no compute unit budget for the instruction, so its command
	 * requests no limit. The CLI requests the limit the client exports and
	 * never recomputes a margin. */
	computeUnitLimitName?: string;
}

/** The instruction plugin carrying Pina's recorded compute unit budget. */
const COMPUTE_UNITS_PLUGIN = "pinaComputeUnits";

export type FieldKind =
	| { kind: "number" }
	| { kind: "bool" }
	| { kind: "pubkey" }
	| { kind: "string" }
	| { kind: "bytes" }
	| { kind: "vec" }
	| { kind: "option" }
	| { kind: "enum" }
	| { kind: "struct"; snake: string; pascal: string }
	| { kind: "itemList"; item: FieldKind }
	| { kind: "optionItem"; item: FieldKind };

export interface FieldModel {
	snake: string;
	camel: string;
	type: FieldKind;
}

export interface FetchSeedModel {
	snake: string;
	camel: string;
	type: ArgKind;
	constant: SeedModel | null;
}

export interface AccountModel {
	snake: string;
	camel: string;
	pascal: string;
	docs: string[];
	seeds: FetchSeedModel[] | null;
	fields: FieldModel[];
	/** Pascal name of the linked PDA node, e.g. `Counter` for `findCounterPda`. */
	pdaPascal: string | null;
}

export interface ErrorModel {
	pascal: string;
	code: number;
	message: string;
}

export interface CliModel {
	programCamel: string;
	programSnake: string;
	programKebab: string;
	programAddress: string;
	programVersion: string;
	/** Full program documentation from the IDL, one line per entry. */
	docs: string[];
	about: string;
	instructions: InstructionModel[];
	accounts: AccountModel[];
	errors: ErrorModel[];
	definedTypes: DefinedTypeModel[];
	needsTypesModule: boolean;
}

// These names become bare identifiers in Dart and path components in both
// emitters. Reject unsafe input rather than silently renaming client symbols.
const reservedIdentifiers = new Set(
	("abstract arguments as assert async augment await base break case catch class const " +
		"continue covariant debugger default deferred delete do dynamic else enum " +
		"eval export extends extension external factory false final finally for function " +
		"get hide if implements import in infer instanceof interface is late let " +
		"library mixin native new null of on operator package part private protected public rethrow return sealed set " +
		"show static super switch sync this throw true try type typedef typeof " +
		"undefined var void when while with yield").split(" "),
);

/** Validate external names before deriving identifiers or file names. */
const toSnake = (value: string): string => {
	if (
		typeof value !== "string" ||
		!/^[a-zA-Z][a-zA-Z0-9]*(?:_[a-zA-Z0-9]+)*$/.test(value)
	) {
		throw new Error(`Invalid CLI identifier: ${JSON.stringify(value)}`);
	}

	const snake = value.replace(/([a-z0-9])([A-Z])/g, "$1_$2").toLowerCase();
	const camel = snake.replace(
		/_([a-z0-9])/g,
		(_, letter: string) => letter.toUpperCase(),
	);

	if (reservedIdentifiers.has(camel)) {
		throw new Error(`Reserved CLI identifier: ${JSON.stringify(value)}`);
	}

	return snake;
};

const toCamel = (value: string): string => {
	const snake = toSnake(value);
	return snake.replace(
		/_([a-z0-9])/g,
		(_, letter: string) => letter.toUpperCase(),
	);
};

const toPascal = (value: string): string => {
	const camel = toCamel(value);
	return camel.charAt(0).toUpperCase() + camel.slice(1);
};

const numberFormats = new Set([
	"u8",
	"i8",
	"u16",
	"i16",
	"u32",
	"i32",
	"u64",
	"i64",
]);

const enumReprFormats = new Set(["u8", "u16", "u32", "u64"]);

interface RawDefinedTypeNode {
	name: string;
	type: unknown;
}

const unwrapOffsets = (value: unknown): unknown => {
	const wrapped = value as { kind?: string; type?: unknown };
	if (
		wrapped?.kind === "preOffsetTypeNode" ||
		wrapped?.kind === "postOffsetTypeNode"
	) {
		return unwrapOffsets(wrapped.type);
	}
	return value;
};

class TypeResolver {
	private readonly source: RawDefinedTypeNode[];
	private readonly defined = new Map<string, DefinedTypeModel>();
	private readonly argDepths = new Map<string, number>();
	private readonly fieldDepths = new Map<string, number>();

	constructor(definedTypes: unknown[] = []) {
		this.source = definedTypes as RawDefinedTypeNode[];
	}

	toDefinedTypes(): DefinedTypeModel[] {
		return [...this.defined.entries()]
			.sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
			.map(([, model]) => model);
	}

	private lookupDefined(
		name: string,
		context: string,
		visiting: string[],
	): RawDefinedTypeNode {
		if (visiting.includes(name)) {
			throw new Error(
				`${context}: defined type \`${name}\` contains a cyclic reference`,
			);
		}
		if (visiting.length >= MAX_DEFINED_TYPE_DEPTH) {
			throw new Error(
				`${context}: defined type \`${name}\` exceeds the maximum nesting depth of ${MAX_DEFINED_TYPE_DEPTH}`,
			);
		}
		const found = this.source.find((candidate) => candidate.name === name);
		if (!found) {
			throw new Error(`${context}: links to missing defined type \`${name}\``);
		}
		return found;
	}

	private registerEnum(
		defined: RawDefinedTypeNode,
		enumNode: {
			size?: {
				kind?: string;
				format?: string;
				endian?: string;
				type?: unknown;
			};
			variants?: { kind?: string; name?: string; discriminator?: number }[];
		},
		context: string,
	): { snake: string; camel: string; pascal: string } {
		const snake = toSnake(defined.name);
		const camel = toCamel(defined.name);
		const pascal = toPascal(defined.name);

		const sizeNode = unwrapOffsets(enumNode.size) as {
			format?: string;
			endian?: string;
		} | undefined;
		const format = String(sizeNode?.format ?? "u8");
		if (sizeNode?.endian && sizeNode.endian !== "le") {
			throw new Error(
				`${context}: only little-endian enum sizes are supported`,
			);
		}
		if (!enumReprFormats.has(format)) {
			throw new Error(
				`${context}: enum size format \`${format}\` is not supported by CLI generation`,
			);
		}

		const rawVariants = enumNode.variants ?? [];
		if (rawVariants.length === 0) {
			throw new Error(
				`${context}: defined enum \`${pascal}\` must declare at least one unit variant`,
			);
		}

		const variants: DefinedEnumVariantModel[] = rawVariants.map(
			(variant, index) => {
				if (variant.kind !== "enumEmptyVariantTypeNode") {
					throw new Error(
						`${context}: defined enum \`${pascal}\` only supports unit variants`,
					);
				}
				const varName = String(variant.name);
				const varSnake = toSnake(varName);
				return {
					snake: varSnake,
					camel: toCamel(varName),
					pascal: toPascal(varName),
					kebab: varSnake.replace(/_/g, "-"),
					value: variant.discriminator ?? index,
				};
			},
		);

		if (!this.defined.has(snake)) {
			this.defined.set(snake, {
				kind: "enum",
				snake,
				camel,
				pascal,
				variants,
			});
		}
		return { snake, camel, pascal };
	}

	private resolveStructForArg(
		defined: RawDefinedTypeNode,
		structNode: { fields?: { name: string; type: unknown }[] },
		context: string,
		visiting: string[],
	): { snake: string; camel: string; pascal: string; depth: number } {
		const snake = toSnake(defined.name);
		const camel = toCamel(defined.name);
		const pascal = toPascal(defined.name);
		const cachedDepth = this.argDepths.get(snake);
		if (cachedDepth !== undefined) {
			if (visiting.length + cachedDepth > MAX_DEFINED_TYPE_DEPTH) {
				throw new Error(
					`${context}: defined type \`${defined.name}\` exceeds the maximum nesting depth of ${MAX_DEFINED_TYPE_DEPTH}`,
				);
			}
			return { snake, camel, pascal, depth: cachedDepth };
		}

		let maxDepth = 0;
		const argFields: DefinedStructArgField[] = (structNode.fields ?? []).map(
			(field) => {
				const fieldSnake = toSnake(field.name);
				const resolved = this.resolveArgKind(
					field.type,
					`defined struct \`${pascal}\` field \`${fieldSnake}\``,
					visiting,
				);
				maxDepth = Math.max(maxDepth, resolved.depth);
				return {
					snake: fieldSnake,
					camel: toCamel(field.name),
					type: resolved.kind,
				};
			},
		);

		const existing = this.defined.get(snake);
		if (existing?.kind === "struct") {
			existing.argFields = argFields;
		} else {
			this.defined.set(snake, {
				kind: "struct",
				snake,
				camel,
				pascal,
				argFields,
				fetchFields: null,
			});
		}
		this.argDepths.set(snake, maxDepth);
		return { snake, camel, pascal, depth: maxDepth };
	}

	private resolveStructForField(
		defined: RawDefinedTypeNode,
		structNode: { fields?: { name: string; type: unknown }[] },
		context: string,
		visiting: string[],
	): { snake: string; pascal: string; depth: number } {
		const snake = toSnake(defined.name);
		const camel = toCamel(defined.name);
		const pascal = toPascal(defined.name);
		const cachedDepth = this.fieldDepths.get(snake);
		if (cachedDepth !== undefined) {
			if (visiting.length + cachedDepth > MAX_DEFINED_TYPE_DEPTH) {
				throw new Error(
					`${context}: defined type \`${defined.name}\` exceeds the maximum nesting depth of ${MAX_DEFINED_TYPE_DEPTH}`,
				);
			}
			return { snake, pascal, depth: cachedDepth };
		}

		let maxDepth = 0;
		const fetchFields: FieldModel[] = (structNode.fields ?? []).map((field) => {
			const fieldSnake = toSnake(field.name);
			const resolved = this.resolveFieldKind(
				field.type,
				`defined struct \`${pascal}\` field \`${fieldSnake}\``,
				visiting,
			);
			maxDepth = Math.max(maxDepth, resolved.depth);
			return {
				snake: fieldSnake,
				camel: toCamel(field.name),
				type: resolved.kind,
			};
		});

		const existing = this.defined.get(snake);
		if (existing?.kind === "struct") {
			existing.fetchFields = fetchFields;
		} else {
			this.defined.set(snake, {
				kind: "struct",
				snake,
				camel,
				pascal,
				argFields: null,
				fetchFields,
			});
		}
		this.fieldDepths.set(snake, maxDepth);
		return { snake, pascal, depth: maxDepth };
	}

	private linkArgKind(
		name: string,
		context: string,
		visiting: string[],
	): { kind: ArgKind; depth: number } {
		const defined = this.lookupDefined(name, context, visiting);
		visiting.push(defined.name);
		try {
			const inner = unwrapOffsets(defined.type) as {
				kind?: string;
				size?: {
					kind?: string;
					format?: string;
					endian?: string;
					type?: unknown;
				};
				variants?: { kind?: string; name?: string; discriminator?: number }[];
				fields?: { name: string; type: unknown }[];
			};
			if (inner?.kind === "enumTypeNode") {
				const names = this.registerEnum(defined, inner, context);
				return { kind: { kind: "enum", ...names }, depth: 1 };
			}
			if (inner?.kind === "structTypeNode") {
				const { snake, camel, pascal, depth } = this.resolveStructForArg(
					defined,
					inner,
					context,
					visiting,
				);
				return {
					kind: { kind: "struct", snake, camel, pascal },
					depth: 1 + depth,
				};
			}
			const resolved = this.resolveArgKind(defined.type, context, visiting);
			return { kind: resolved.kind, depth: 1 + resolved.depth };
		} finally {
			visiting.pop();
		}
	}

	private arrayArgKind(
		array: {
			item?: unknown;
			count?: { kind?: string; value?: number };
		},
		capacity: number,
		context: string,
		visiting: string[],
	): { kind: ArgKind; depth: number } {
		const item = unwrapOffsets(array.item) as {
			kind?: string;
			format?: string;
			endian?: string;
		};
		if (item?.kind === "numberTypeNode" && item.format === "u8") {
			if (item.endian && item.endian !== "le") {
				throw new Error(`${context}: only little-endian numbers are supported`);
			}
			if (array.count?.kind === "fixedCountNode") {
				return {
					kind: { kind: "fixedBytes", size: Number(array.count.value) },
					depth: 0,
				};
			}
			if (array.count?.kind === "prefixedCountNode") {
				return { kind: { kind: "byteVec", capacity }, depth: 0 };
			}
			throw new Error(
				`${context}: only fixed or prefixed arrays are supported`,
			);
		}

		const resolvedItem = this.resolveArgKind(array.item, context, visiting);
		if (array.count?.kind === "fixedCountNode") {
			return {
				kind: {
					kind: "fixedArray",
					item: resolvedItem.kind,
					size: Number(array.count.value),
				},
				depth: resolvedItem.depth,
			};
		}
		if (array.count?.kind === "prefixedCountNode") {
			return {
				kind: { kind: "vec", item: resolvedItem.kind, capacity },
				depth: resolvedItem.depth,
			};
		}
		throw new Error(`${context}: only fixed or prefixed arrays are supported`);
	}

	argKind(type: unknown, context: string, visiting: string[] = []): ArgKind {
		return this.resolveArgKind(type, context, visiting).kind;
	}

	private resolveArgKind(
		type: unknown,
		context: string,
		visiting: string[],
	): { kind: ArgKind; depth: number } {
		const node = unwrapOffsets(type) as {
			kind?: string;
			name?: string;
			format?: string;
			endian?: string;
			size?: number;
			type?: unknown;
			item?: unknown;
			count?: { kind?: string; value?: number };
		};
		switch (node?.kind) {
			case "numberTypeNode": {
				if (node.endian && node.endian !== "le") {
					throw new Error(
						`${context}: only little-endian numbers are supported`,
					);
				}
				if (!numberFormats.has(String(node.format))) {
					throw new Error(
						`${context}: number format \`${node.format}\` is not supported by CLI generation`,
					);
				}
				return {
					kind: { kind: "number", format: String(node.format) },
					depth: 0,
				};
			}
			case "booleanTypeNode":
				return { kind: { kind: "bool" }, depth: 0 };
			case "publicKeyTypeNode":
				return { kind: { kind: "pubkey" }, depth: 0 };
			case "sizePrefixTypeNode": {
				const prefixed = node.type as { kind?: string };
				if (prefixed?.kind === "stringTypeNode") {
					return { kind: { kind: "fixedString", capacity: 0 }, depth: 0 };
				}
				if (prefixed?.kind === "bytesTypeNode") {
					return { kind: { kind: "byteVec", capacity: 0 }, depth: 0 };
				}
				throw new Error(
					`${context}: only UTF-8 size-prefixed strings or bytes are supported`,
				);
			}
			case "arrayTypeNode":
				return this.arrayArgKind(node, 0, context, visiting);
			case "optionTypeNode": {
				const inner = this.resolveArgKind(node.item, context, visiting);
				return {
					kind: { kind: "option", item: inner.kind },
					depth: inner.depth,
				};
			}
			case "definedTypeLinkNode":
				return this.linkArgKind(String(node.name), context, visiting);
			case "fixedSizeTypeNode": {
				const inner = unwrapOffsets(node.type) as {
					kind?: string;
					name?: string;
					type?: unknown;
					item?: unknown;
					count?: { kind?: string; value?: number };
				};
				if (inner?.kind === "bytesTypeNode") {
					return {
						kind: { kind: "fixedBytes", size: Number(node.size) },
						depth: 0,
					};
				}
				if (inner?.kind === "sizePrefixTypeNode") {
					const prefixed = inner.type as { kind?: string };
					if (prefixed?.kind === "stringTypeNode") {
						return {
							kind: { kind: "fixedString", capacity: Number(node.size) },
							depth: 0,
						};
					}
					if (prefixed?.kind === "bytesTypeNode") {
						return {
							kind: { kind: "byteVec", capacity: Number(node.size) },
							depth: 0,
						};
					}
					throw new Error(
						`${context}: only UTF-8 size-prefixed strings or bytes are supported`,
					);
				}
				if (inner?.kind === "arrayTypeNode") {
					return this.arrayArgKind(inner, Number(node.size), context, visiting);
				}
				if (inner?.kind === "definedTypeLinkNode") {
					return this.linkArgKind(String(inner.name), context, visiting);
				}
				throw new Error(
					`${context}: fixed-size bytes, strings, arrays, or defined types are supported`,
				);
			}
			default:
				throw new Error(
					`${context}: type \`${
						node?.kind ?? "unknown"
					}\` is not supported by CLI generation`,
				);
		}
	}

	private linkFieldKind(
		name: string,
		context: string,
		visiting: string[],
	): { kind: FieldKind; depth: number } {
		const defined = this.lookupDefined(name, context, visiting);
		visiting.push(defined.name);
		try {
			const inner = unwrapOffsets(defined.type) as {
				kind?: string;
				size?: {
					kind?: string;
					format?: string;
					endian?: string;
					type?: unknown;
				};
				variants?: { kind?: string; name?: string; discriminator?: number }[];
				fields?: { name: string; type: unknown }[];
			};
			if (inner?.kind === "enumTypeNode") {
				this.registerEnum(defined, inner, context);
				return { kind: { kind: "enum" }, depth: 1 };
			}
			if (inner?.kind === "structTypeNode") {
				const { snake, pascal, depth } = this.resolveStructForField(
					defined,
					inner,
					context,
					visiting,
				);
				return { kind: { kind: "struct", snake, pascal }, depth: 1 + depth };
			}
			const resolved = this.resolveFieldKind(defined.type, context, visiting);
			return { kind: resolved.kind, depth: 1 + resolved.depth };
		} finally {
			visiting.pop();
		}
	}

	private arrayFieldKind(
		array: { item?: unknown; count?: { kind?: string } },
		context: string,
		visiting: string[],
	): { kind: FieldKind; depth: number } {
		if (
			array.count?.kind &&
			array.count.kind !== "fixedCountNode" &&
			array.count.kind !== "prefixedCountNode"
		) {
			throw new Error(
				`${context}: only fixed or prefixed arrays are supported`,
			);
		}
		const item = unwrapOffsets(array.item) as {
			kind?: string;
			format?: string;
			endian?: string;
		};
		if (item?.kind === "numberTypeNode") {
			this.resolveArgKind(item, context, visiting);
			return { kind: { kind: "vec" }, depth: 0 };
		}
		const resolved = this.resolveFieldKind(array.item, context, visiting);
		return {
			kind: { kind: "itemList", item: resolved.kind },
			depth: resolved.depth,
		};
	}

	fieldKind(
		type: unknown,
		context: string,
		visiting: string[] = [],
	): FieldKind {
		return this.resolveFieldKind(type, context, visiting).kind;
	}

	private resolveFieldKind(
		type: unknown,
		context: string,
		visiting: string[],
	): { kind: FieldKind; depth: number } {
		const node = unwrapOffsets(type) as {
			kind?: string;
			name?: string;
			type?: unknown;
			item?: unknown;
			count?: { kind?: string };
			fixed?: boolean;
		};
		switch (node?.kind) {
			case "numberTypeNode":
				this.resolveArgKind(node, context, visiting);
				return { kind: { kind: "number" }, depth: 0 };
			case "booleanTypeNode":
				return { kind: { kind: "bool" }, depth: 0 };
			case "publicKeyTypeNode":
				return { kind: { kind: "pubkey" }, depth: 0 };
			case "bytesTypeNode":
				return { kind: { kind: "bytes" }, depth: 0 };
			case "definedTypeLinkNode":
				return this.linkFieldKind(String(node.name), context, visiting);
			case "fixedSizeTypeNode": {
				const inner = unwrapOffsets(node.type) as {
					kind?: string;
					name?: string;
					type?: unknown;
					item?: unknown;
					count?: { kind?: string };
				};
				if (inner?.kind === "bytesTypeNode") {
					return { kind: { kind: "bytes" }, depth: 0 };
				}
				if (inner?.kind === "sizePrefixTypeNode") {
					const prefixed = inner.type as { kind?: string };
					if (prefixed?.kind === "stringTypeNode") {
						return { kind: { kind: "string" }, depth: 0 };
					}
					if (prefixed?.kind === "bytesTypeNode") {
						return { kind: { kind: "bytes" }, depth: 0 };
					}
					throw new Error(
						`${context}: only UTF-8 size-prefixed strings or bytes are supported`,
					);
				}
				if (inner?.kind === "arrayTypeNode") {
					return this.arrayFieldKind(inner, context, visiting);
				}
				if (inner?.kind === "definedTypeLinkNode") {
					return this.linkFieldKind(String(inner.name), context, visiting);
				}
				throw new Error(`${context}: unsupported fixed-size field`);
			}
			case "sizePrefixTypeNode": {
				const prefixed = node.type as { kind?: string };
				if (prefixed?.kind === "stringTypeNode") {
					return { kind: { kind: "string" }, depth: 0 };
				}
				if (prefixed?.kind === "bytesTypeNode") {
					return { kind: { kind: "bytes" }, depth: 0 };
				}
				throw new Error(
					`${context}: only UTF-8 size-prefixed strings or bytes are supported`,
				);
			}
			case "optionTypeNode": {
				const item = unwrapOffsets(node.item) as {
					kind?: string;
					type?: unknown;
				};
				if (item?.kind === "numberTypeNode") {
					this.resolveArgKind(item, context, visiting);
					return { kind: { kind: "option" }, depth: 0 };
				}
				if (item?.kind === "sizePrefixTypeNode") {
					const prefixed = item.type as { kind?: string };
					if (prefixed?.kind === "stringTypeNode") {
						return { kind: { kind: "string" }, depth: 0 };
					}
				}
				const inner = this.resolveFieldKind(node.item, context, visiting);
				return {
					kind: { kind: "optionItem", item: inner.kind },
					depth: inner.depth,
				};
			}
			case "arrayTypeNode":
				return this.arrayFieldKind(node, context, visiting);
			default:
				throw new Error(
					`${context}: type \`${
						node?.kind ?? "unknown"
					}\` is not supported by CLI generation`,
				);
		}
	}
}

function isOmitted(field: { defaultValueStrategy?: string }): boolean {
	return field.defaultValueStrategy === "omitted";
}

function seedModel(
	seed: unknown,
	resolved: string[],
	args: ArgModel[],
	context: string,
): SeedModel {
	const node = seed as {
		name?: string;
		value?: {
			kind?: string;
			name?: string;
			string?: string;
			publicKey?: string;
		};
	};
	const value = node.value;
	if (!value) {
		throw new Error(`${context}: PDA seed \`${node.name}\` has no value`);
	}
	switch (value.kind) {
		case "accountValueNode": {
			const account = toSnake(String(value.name));
			if (!resolved.includes(account)) {
				throw new Error(
					`${context}: PDA seed \`${node.name}\` depends on account \`${account}\`, which must be declared first`,
				);
			}
			return { seed: "account", account };
		}
		case "argumentValueNode": {
			const arg = toSnake(String(value.name));
			const match = args.find((candidate) => candidate.snake === arg);
			if (
				!match || (match.type.kind !== "pubkey" && match.type.kind !== "number")
			) {
				throw new Error(
					`${context}: PDA seed \`${node.name}\` must reference a pubkey or number argument`,
				);
			}
			return { seed: "arg", arg, type: match.type };
		}
		case "stringValueNode":
			return { seed: "utf8", value: String(value.string) };
		case "publicKeyValueNode":
			return { seed: "pubkey", value: String(value.publicKey) };
		case "numberValueNode":
			return {
				seed: "utf8",
				value: String((value as { number?: number }).number),
			};
		default:
			throw new Error(
				`${context}: PDA seed \`${node.name}\` uses an unsupported \`${value.kind}\` value`,
			);
	}
}

function fetchSeeds(
	pda: { seeds?: unknown[] },
	context: string,
	resolver: TypeResolver,
): FetchSeedModel[] {
	return (pda.seeds ?? []).flatMap((seed): FetchSeedModel[] => {
		const node = seed as {
			kind?: string;
			name?: string;
			type?: unknown;
			value?: {
				kind?: string;
				string?: string;
				publicKey?: string;
				number?: number;
			};
		};
		if (node.kind === "constantPdaSeedNode") {
			const value = node.value;
			if (value?.kind === "stringValueNode") {
				return [{
					snake: "",
					camel: "",
					type: { kind: "pubkey" },
					constant: { seed: "utf8", value: String(value.string) },
				}];
			}
			if (value?.kind === "publicKeyValueNode") {
				return [{
					snake: "",
					camel: "",
					type: { kind: "pubkey" },
					constant: { seed: "pubkey", value: String(value.publicKey) },
				}];
			}
			if (value?.kind === "numberValueNode") {
				return [{
					snake: "",
					camel: "",
					type: { kind: "number", format: "u64" },
					constant: { seed: "utf8", value: String(value.number) },
				}];
			}
			throw new Error(`${context}: unsupported constant PDA seed`);
		}
		if (node.kind === "variablePdaSeedNode") {
			const seedName = String(node.name);
			return [{
				snake: toSnake(seedName),
				camel: toCamel(seedName),
				type: fetchSeedKind(
					resolver.argKind(node.type, context),
					context,
					seedName,
				),
				constant: null,
			}];
		}
		throw new Error(`${context}: unsupported PDA seed node`);
	});
}

function fetchSeedKind(kind: ArgKind, context: string, name: string): ArgKind {
	if (argUsesTypesModule(kind)) {
		throw new Error(
			`${context}: PDA seed \`${name}\` must be a pubkey or number value`,
		);
	}
	return kind;
}

/** Extract the CLI model from a Codama root node. */
export function extractCliModel(root: {
	program: {
		name: string;
		publicKey: string;
		version: string;
		docs?: string[];
		instructions?: unknown[];
		accounts?: unknown[];
		pdas?: { name: string; seeds?: unknown[] }[];
		errors?: unknown[];
		definedTypes?: unknown[];
	};
}): CliModel {
	const program = root.program;
	const programSnake = toSnake(program.name);
	const programCamel = toCamel(program.name);
	const firstDoc = (program.docs ?? []).find((line) => line.trim().length > 0);
	const resolver = new TypeResolver(program.definedTypes);

	const instructions: InstructionModel[] = (program.instructions ?? []).map(
		(raw) => {
			const node = raw as {
				name: string;
				docs?: string[];
				arguments?: {
					name: string;
					docs?: string[];
					type: unknown;
					defaultValueStrategy?: string;
				}[];
				accounts?: {
					name: string;
					docs?: string[];
					isSigner?: string | boolean;
					isOptional?: boolean;
					defaultValue?: {
						kind: string;
						publicKey?: string;
						pda?: { kind: string; name?: string };
						seeds?: unknown[];
					};
				}[];
				plugins?: { name: string }[];
			};
			const context = `instruction \`${node.name}\``;
			const args = (node.arguments ?? [])
				.filter((argument) => !isOmitted(argument))
				.map((argument) => ({
					snake: toSnake(argument.name),
					camel: toCamel(argument.name),
					docs: argument.docs ?? [],
					type: resolver.argKind(
						argument.type,
						`${context} argument \`${argument.name}\``,
					),
				}));

			const resolved: string[] = [];
			const accounts = (node.accounts ?? []).map((account) => {
				const snake = toSnake(account.name);
				const defaultValue = account.defaultValue;
				let resolution: Resolution;
				if (defaultValue?.kind === "publicKeyValueNode") {
					resolution = {
						resolution: "constant",
						address: String(defaultValue.publicKey),
					};
				} else if (defaultValue?.kind === "payerValueNode") {
					resolution = { resolution: "payer" };
				} else if (defaultValue?.kind === "pdaValueNode") {
					const seeds = (defaultValue.seeds ?? []).map((seed) =>
						seedModel(
							seed,
							resolved,
							args,
							`${context} account \`${account.name}\``,
						)
					);
					const pdaName = defaultValue.pda?.name ?? account.name;
					resolution = {
						resolution: "pda",
						pascal: toPascal(String(pdaName)),
						seeds,
					};
				} else if (defaultValue) {
					throw new Error(
						`${context}: account \`${account.name}\` uses an unsupported \`${defaultValue.kind}\` default`,
					);
				} else if (account.isSigner === true || account.isSigner === "either") {
					resolution = { resolution: "payer" };
				} else {
					resolution = { resolution: "required" };
				}
				resolved.push(snake);
				return {
					snake,
					camel: toCamel(account.name),
					docs: account.docs ?? [],
					isOptional: account.isOptional ?? false,
					resolution,
				};
			});

			const measured = (node.plugins ?? []).some(
				(plugin) => plugin.name === COMPUTE_UNITS_PLUGIN,
			);

			return {
				snake: toSnake(node.name),
				camel: toCamel(node.name),
				pascal: toPascal(node.name),
				docs: node.docs ?? [],
				args,
				accounts,
				hasAsyncBuilder: accounts.some(
					(account) => account.resolution.resolution === "pda",
				),
				...(measured ? { computeUnitLimitName: node.name } : {}),
			};
		},
	);

	const accounts: AccountModel[] = (program.accounts ?? []).map((raw) => {
		const node = raw as {
			name: string;
			docs?: string[];
			data?: {
				kind: string;
				fields?: {
					name: string;
					type: unknown;
					defaultValueStrategy?: string;
				}[];
			};
			pda?: { kind: string; name: string } | null;
		};
		const pascal = toPascal(node.name);
		const context = `account \`${pascal}\``;
		const pdaName = node.pda?.name;
		const pda = (program.pdas ?? []).find((candidate) =>
			candidate.name === pdaName
		) ?? null;
		return {
			snake: toSnake(node.name),
			camel: toCamel(node.name),
			pascal,
			docs: node.docs ?? [],
			seeds: pda ? fetchSeeds(pda, context, resolver) : null,
			pdaPascal: pdaName ? toPascal(pdaName) : null,
			fields: (node.data?.fields ?? [])
				.filter((field) => !isOmitted(field))
				.map((field) => ({
					snake: toSnake(field.name),
					camel: toCamel(field.name),
					type: resolver.fieldKind(
						field.type,
						`${context} field \`${field.name}\``,
					),
				})),
		};
	});

	const errors: ErrorModel[] = (program.errors ?? []).map((raw) => {
		const node = raw as { name: string; code: number; message?: string };
		return {
			pascal: toPascal(node.name),
			code: Number(node.code),
			message: node.message ?? "",
		};
	});

	const definedTypes = resolver.toDefinedTypes();
	const needsTypesModule = definedTypes.length > 0 ||
		instructions.some((instruction) =>
			instruction.args.some((arg) => argUsesTypesModule(arg.type))
		) ||
		accounts.some((account) =>
			account.fields.some((field) =>
				field.type.kind === "enum" ||
				field.type.kind === "struct" ||
				field.type.kind === "itemList" ||
				field.type.kind === "optionItem"
			)
		);

	return {
		programCamel,
		programSnake,
		programKebab: programSnake.replace(/_/g, "-"),
		programAddress: program.publicKey,
		programVersion: program.version,
		docs: program.docs ?? [],
		about: firstDoc?.replace(/\.$/, "") ??
			`Command-line interface for ${programCamel}`,
		instructions,
		accounts,
		errors,
		definedTypes,
		needsTypesModule,
	};
}
