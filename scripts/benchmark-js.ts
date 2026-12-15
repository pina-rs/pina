#!/usr/bin/env node

import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { performance } from "node:perf_hooks";
import { fileURLToPath, pathToFileURL } from "node:url";
import { gzipSync } from "node:zlib";

const REPO_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");

export interface JsBundleMetrics {
	clientCount: number;
	helperFileCount: number;
	helperRawBytes: number;
	helperGzipBytes: number;
	totalGeneratedRawBytes: number;
	totalGeneratedGzipBytes: number;
	maxHelperRawBytes: number;
	sideEffectsFalseCount: number;
	hoistedFetchAllCount: number;
	unhoistedFetchAllCount: number;
}

export interface CpiBufferMetrics {
	variableInstructionCount: number;
	maxDataLen: number;
	totalMaxDataLen: number;
	overStackLimit: Array<
		{ program: string; instruction: string; bytes: number }
	>;
}

export interface MicroBenchResult {
	name: string;
	iterations: number;
	nsPerOp: number;
}

export interface JsBenchmarkReport {
	bundle: JsBundleMetrics;
	cpi: CpiBufferMetrics;
	benchmarks: MicroBenchResult[];
}

function walkTsFiles(directory: string): string[] {
	const results: string[] = [];
	if (!existsSync(directory)) {
		return results;
	}
	for (const entry of readdirSync(directory, { withFileTypes: true })) {
		const fullPath = join(directory, entry.name);
		if (entry.isDirectory()) {
			results.push(...walkTsFiles(fullPath));
		} else if (entry.isFile() && entry.name.endsWith(".ts")) {
			results.push(fullPath);
		}
	}
	return results.sort();
}

export function measureJsBundleMetrics(repoRoot = REPO_ROOT): JsBundleMetrics {
	const jsRoot = join(repoRoot, "codama/clients/js");
	const programs = readdirSync(jsRoot, { withFileTypes: true })
		.filter((entry) => entry.isDirectory())
		.map((entry) => entry.name)
		.sort();

	let helperFileCount = 0;
	let helperRawBytes = 0;
	let helperGzipBytes = 0;
	let maxHelperRawBytes = 0;
	let totalGeneratedRawBytes = 0;
	let totalGeneratedGzipBytes = 0;
	let sideEffectsFalseCount = 0;
	let hoistedFetchAllCount = 0;
	let unhoistedFetchAllCount = 0;

	for (const program of programs) {
		const programDir = join(jsRoot, program);
		const manifestPath = join(programDir, "package.json");
		if (existsSync(manifestPath)) {
			const manifest = JSON.parse(readFileSync(manifestPath, "utf8")) as {
				type?: string;
				sideEffects?: boolean;
			};
			if (manifest.type === "module" && manifest.sideEffects === false) {
				sideEffectsFalseCount += 1;
			}
		}

		const generatedDir = join(programDir, "src/generated");
		const helperPath = join(generatedDir, "pinaPodCodecs.ts");
		if (existsSync(helperPath)) {
			const contents = readFileSync(helperPath);
			helperFileCount += 1;
			helperRawBytes += contents.byteLength;
			helperGzipBytes += gzipSync(contents, { level: 9 }).byteLength;
			maxHelperRawBytes = Math.max(maxHelperRawBytes, contents.byteLength);
		}

		for (const file of walkTsFiles(generatedDir)) {
			const contents = readFileSync(file);
			totalGeneratedRawBytes += contents.byteLength;
			totalGeneratedGzipBytes += gzipSync(contents, { level: 9 }).byteLength;
		}

		const accountsDir = join(generatedDir, "accounts");
		if (existsSync(accountsDir)) {
			for (const entry of readdirSync(accountsDir)) {
				if (!entry.endsWith(".ts") || entry === "index.ts") {
					continue;
				}
				const source = readFileSync(join(accountsDir, entry), "utf8");
				if (!source.includes("fetchAllMaybe")) {
					continue;
				}
				if (source.includes("decodeAccount(maybeAccount, decoder)")) {
					hoistedFetchAllCount += 1;
				} else {
					unhoistedFetchAllCount += 1;
				}
			}
		}
	}

	return {
		clientCount: programs.length,
		helperFileCount,
		helperRawBytes,
		helperGzipBytes,
		totalGeneratedRawBytes,
		totalGeneratedGzipBytes,
		maxHelperRawBytes,
		sideEffectsFalseCount,
		hoistedFetchAllCount,
		unhoistedFetchAllCount,
	};
}

export function measureCpiBufferMetrics(
	repoRoot = REPO_ROOT,
): CpiBufferMetrics {
	const cpiRoot = join(repoRoot, "codama/clients/cpi");
	const programs = readdirSync(cpiRoot, { withFileTypes: true })
		.filter((entry) => entry.isDirectory())
		.map((entry) => entry.name)
		.sort();

	let variableInstructionCount = 0;
	let maxDataLen = 0;
	let totalMaxDataLen = 0;
	const overStackLimit: Array<{
		program: string;
		instruction: string;
		bytes: number;
	}> = [];

	for (const program of programs) {
		const ixDir = join(cpiRoot, program, "src/generated/instructions");
		if (!existsSync(ixDir)) {
			continue;
		}
		for (const entry of readdirSync(ixDir).sort()) {
			if (!entry.endsWith(".rs") || entry === "mod.rs") {
				continue;
			}
			const source = readFileSync(join(ixDir, entry), "utf8");
			const match = source.match(/pub const MAX_DATA_LEN: usize = (\d+);/u);
			if (!match) {
				continue;
			}
			const bytes = Number(match[1]);
			variableInstructionCount += 1;
			maxDataLen = Math.max(maxDataLen, bytes);
			totalMaxDataLen += bytes;
			if (bytes > 4096) {
				overStackLimit.push({ program, instruction: entry, bytes });
			}
		}
	}

	return {
		variableInstructionCount,
		maxDataLen,
		totalMaxDataLen,
		overStackLimit,
	};
}

export function encodeBase58(input: Uint8Array): string {
	const alphabet = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
	let value = 0n;
	for (const byte of input) {
		value = value * 256n + BigInt(byte);
	}
	let encoded = "";
	while (value > 0n) {
		encoded = alphabet[Number(value % 58n)]! + encoded;
		value /= 58n;
	}
	let leading = 0;
	while (leading < input.length && input[leading] === 0) {
		leading += 1;
	}
	return "1".repeat(leading) + encoded;
}

function bench(
	name: string,
	iterations: number,
	fn: () => void,
): MicroBenchResult {
	const warmup = Math.min(iterations, 200);
	for (let index = 0; index < warmup; index += 1) {
		fn();
	}
	const start = performance.now();
	for (let index = 0; index < iterations; index += 1) {
		fn();
	}
	const elapsedMs = performance.now() - start;
	return {
		name,
		iterations,
		nsPerOp: (elapsedMs * 1_000_000) / iterations,
	};
}

export async function runJsBenchmarks(
	repoRoot = REPO_ROOT,
	options: { quick?: boolean } = {},
): Promise<JsBenchmarkReport> {
	const bundle = measureJsBundleMetrics(repoRoot);
	const cpi = measureCpiBufferMetrics(repoRoot);
	const scale = options.quick ? 0.05 : 1;
	const iters = (count: number): number =>
		Math.max(1, Math.round(count * scale));

	const bytesModuleUrl = pathToFileURL(
		join(repoRoot, "codama/clients/cli/ts/counter_program/src/bytes.ts"),
	).href;
	const bytesModule = (await import(bytesModuleUrl)) as {
		decodeBase58: (flag: string, value: string) => Uint8Array;
		decodeBytesArg: (flag: string, value: string) => Uint8Array;
	};

	const sig32 = Uint8Array.from(
		{ length: 32 },
		(_, index) => (index * 7 + 1) & 0xff,
	);
	const sig2420 = Uint8Array.from(
		{ length: 2420 },
		(_, index) => (index * 31 + 13) & 0xff,
	);
	const b58_32 = encodeBase58(sig32);
	const b58_2420 = encodeBase58(sig2420);
	const b64_2420 = `base64:${Buffer.from(sig2420).toString("base64")}`;
	const hex_2420 = `hex:${Buffer.from(sig2420).toString("hex")}`;

	const profileHelpersUrl = pathToFileURL(
		join(
			repoRoot,
			"codama/clients/js/profile_program/src/generated/pinaPodCodecs.ts",
		),
	).href;
	const profileHelpers = (await import(profileHelpersUrl)) as {
		getPinaPodDiscriminatorDecoder: (
			expected: number | bigint,
			decoder: unknown,
		) => { decode: (bytes: Uint8Array) => number };
		getPinaPodOptionTagDecoder: (
			decoder: unknown,
		) => { decode: (bytes: Uint8Array) => number };
		getPinaPodStringDecoder: (
			prefixDecoder: unknown,
			size: number,
		) => { decode: (bytes: Uint8Array) => string };
	};
	const kit = (await import("@solana/kit")) as {
		getU8Decoder: () => unknown;
	};
	const discDecoder = profileHelpers.getPinaPodDiscriminatorDecoder(
		1,
		kit.getU8Decoder(),
	);
	const optionTagDecoder = profileHelpers.getPinaPodOptionTagDecoder(
		kit.getU8Decoder(),
	);
	const stringDecoder = profileHelpers.getPinaPodStringDecoder(
		kit.getU8Decoder(),
		33,
	);
	const discBuf = Uint8Array.of(1);
	const optBuf = Uint8Array.of(1);
	const strBuf = new Uint8Array(33);
	strBuf[0] = 11;
	strBuf.set(new TextEncoder().encode("hello world"), 1);

	const benchmarks: MicroBenchResult[] = [
		bench("CLI decodeBase58 (32 B address)", iters(10_000), () => {
			bytesModule.decodeBase58("--key", b58_32);
		}),
		bench("CLI decodeBase58 (2420 B ML-DSA-44 sig)", iters(100), () => {
			bytesModule.decodeBase58("--sig", b58_2420);
		}),
		bench("CLI decodeBase64 (2420 B canonical sig)", iters(10_000), () => {
			bytesModule.decodeBytesArg("--sig", b64_2420);
		}),
		bench("CLI decodeHex (2420 B sig)", iters(5_000), () => {
			bytesModule.decodeBytesArg("--sig", hex_2420);
		}),
		bench("JS getPinaPodDiscriminatorDecoder (u8)", iters(50_000), () => {
			discDecoder.decode(discBuf);
		}),
		bench("JS getPinaPodOptionTagDecoder (u8)", iters(50_000), () => {
			optionTagDecoder.decode(optBuf);
		}),
		bench("JS getPinaPodStringDecoder (32 B UTF-8)", iters(20_000), () => {
			stringDecoder.decode(strBuf);
		}),
	];

	return { bundle, cpi, benchmarks };
}

if (
	process.argv[1] !== undefined &&
	statSync(process.argv[1]).ino ===
		statSync(fileURLToPath(import.meta.url)).ino
) {
	const report = await runJsBenchmarks(undefined, {
		quick: process.argv.includes("--quick"),
	});
	if (process.argv.includes("--json")) {
		console.log(JSON.stringify(report, null, 2));
	} else {
		console.log("=== Generated JS Bundle Metrics ===");
		console.log(
			`pinaPodCodecs.ts across ${report.bundle.helperFileCount}/${report.bundle.clientCount} clients: ${report.bundle.helperRawBytes} B raw / ${report.bundle.helperGzipBytes} B gzip (max ${report.bundle.maxHelperRawBytes} B)`,
		);
		console.log(
			`All generated TS: ${report.bundle.totalGeneratedRawBytes} B raw / ${report.bundle.totalGeneratedGzipBytes} B gzip`,
		);
		console.log(
			`ESM sideEffects:false manifests: ${report.bundle.sideEffectsFalseCount}/${report.bundle.clientCount}`,
		);
		console.log(
			`Hoisted fetchAllMaybe decoders: ${report.bundle.hoistedFetchAllCount} (unhoisted: ${report.bundle.unhoistedFetchAllCount})`,
		);
		console.log("\n=== Generated CPI Stack Buffer Metrics ===");
		console.log(
			`Variable instructions: ${report.cpi.variableInstructionCount}, max MAX_DATA_LEN: ${report.cpi.maxDataLen} B, total: ${report.cpi.totalMaxDataLen} B, >4096 B: ${report.cpi.overStackLimit.length}`,
		);
		console.log("\n=== JS Runtime Microbenchmarks ===");
		for (const item of report.benchmarks) {
			console.log(
				`- ${item.name}: ${
					item.nsPerOp.toFixed(1)
				} ns/op (${item.iterations} iters)`,
			);
		}
	}
}
