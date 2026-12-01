#!/usr/bin/env node

// Builds the same four programs (hello, counter, vault, treasury) with five
// Solana frameworks and records what each one costs on-chain: deployed size in
// bytes, and the compute units the instruction actually consumes inside a
// Mollusk VM.
//
// The programs live in `benchmarks/framework-comparison/programs`. Each is a
// standalone crate so the foreign framework revisions it pins cannot leak into
// the published workspace lockfile.
//
// Usage:
//
//   node scripts/benchmark-frameworks.ts <repoRoot> <outputDir> [--update-doc]
//
// `--update-doc` rewrites the generated region of
// `docs/src/framework-comparison.md` and of `readme.md`, which is the single
// command that keeps the published tables current.

import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
	existsSync,
	mkdirSync,
	readFileSync,
	rmSync,
	writeFileSync,
} from "node:fs";
import { join, relative, resolve } from "node:path";

import { assertSbpfV3 } from "./sbpf-elf.ts";

/// The programs compared, in report order, spanning tiny (1 ix), small (2 ix),
/// medium (4 ix), and large (10 ix, 3 PDA types) program sizes.
const PROGRAMS = ["hello", "counter", "vault", "treasury"];

interface Framework {
	/// Directory name under `programs/<program>/`.
	directory: string;
	/// Name shown in the published tables.
	label: string;
	/// Version shown next to the label, so a published table always names the
	/// exact revision it measured.
	version: string;
	/// Package name, which is also the SBF artifact stem.
	crateName: string;
	/// Optional features for explicitly labelled benchmark variants.
	features?: string[];
	/// Instruction discriminator prefixes per instruction, as hex.
	data: Record<string, string>;
	/// Whether PDA-creating instructions read the bump from instruction data.
	initializeTakesBump?: boolean;
	/// Counter account layout, which the frameworks disagree about.
	counterAccount: AccountLayout;
	/// Vault state account size (for pre-fund rent verification).
	vaultAccountSize?: number;
}

/// Where the counter program keeps the bump and the count.
interface AccountLayout {
	size: number;
	discriminator: string;
	bumpOffset: number;
	countOffset: number;
}

/// Instruction discriminator Anchor derives for a handler: the first eight
/// bytes of `sha256("global:<handler_name>")`.
function anchorDiscriminator(handler: string): string {
	return createHash("sha256").update(`global:${handler}`).digest("hex").slice(
		0,
		16,
	);
}

/// Account discriminator Anchor derives for a type: the first eight bytes of
/// `sha256("account:<TypeName>")`.
function accountDiscriminator(name: string): string {
	return createHash("sha256").update(`account:${name}`).digest("hex").slice(
		0,
		16,
	);
}

/// Pina, Pinocchio and Quasar store the counter as `discriminator, bump, count`.
const BUMP_THEN_COUNT: AccountLayout = {
	size: 10,
	discriminator: "01",
	bumpOffset: 1,
	countOffset: 2,
};

/// Reads the workspace version every published `pina` crate inherits, so the
/// Pina row names the release it measured without a hand-maintained string.
function pinaVersion(root: string): string {
	const manifest = readFileSync(join(root, "Cargo.toml"), "utf8");
	const match = manifest.match(
		/^\[workspace\.package\][^\[]*?^version\s*=\s*"([^"]+)"/m,
	);
	if (!match) {
		fail("could not read workspace.package.version from Cargo.toml");
	}
	return match[1];
}

const NUMBERED_VAULT_DATA: Record<string, string> = {
	initialize: "00",
	deposit: "01",
	withdraw: "02",
	close: "03",
};

const ANCHOR_VAULT_DATA: Record<string, string> = {
	initialize: anchorDiscriminator("initialize"),
	deposit: anchorDiscriminator("deposit"),
	withdraw: anchorDiscriminator("withdraw"),
	close: anchorDiscriminator("close"),
};

const NUMBERED_TREASURY_DATA: Record<string, string> = {
	init_treasury: "00",
	set_guardian: "01",
	set_paused: "02",
	deposit: "03",
	add_member: "04",
	update_member: "05",
	remove_member: "06",
	create_proposal: "07",
	approve_proposal: "08",
	execute_proposal: "09",
};

const ANCHOR_TREASURY_DATA: Record<string, string> = {
	init_treasury: anchorDiscriminator("init_treasury"),
	set_guardian: anchorDiscriminator("set_guardian"),
	set_paused: anchorDiscriminator("set_paused"),
	deposit: anchorDiscriminator("deposit"),
	add_member: anchorDiscriminator("add_member"),
	update_member: anchorDiscriminator("update_member"),
	remove_member: anchorDiscriminator("remove_member"),
	create_proposal: anchorDiscriminator("create_proposal"),
	approve_proposal: anchorDiscriminator("approve_proposal"),
	execute_proposal: anchorDiscriminator("execute_proposal"),
};

function numberedDataFor(
	program: string,
	emptyHello = false,
): Record<string, string> {
	switch (program) {
		case "hello":
			return { hello: emptyHello ? "" : "00" };
		case "counter":
			return { initialize: "00", increment: "01" };
		case "vault":
			return NUMBERED_VAULT_DATA;
		case "treasury":
			return NUMBERED_TREASURY_DATA;
		default:
			fail(`unknown program ${program}`);
	}
}

function anchorDataFor(program: string): Record<string, string> {
	switch (program) {
		case "hello":
			return { hello: anchorDiscriminator("hello") };
		case "counter":
			return {
				initialize: anchorDiscriminator("initialize"),
				increment: anchorDiscriminator("increment"),
			};
		case "vault":
			return ANCHOR_VAULT_DATA;
		case "treasury":
			return ANCHOR_TREASURY_DATA;
		default:
			fail(`unknown program ${program}`);
	}
}

/// The framework list for one program. Pina, Pinocchio and Quasar number their
/// instructions from zero; Anchor hashes the handler name instead.
function frameworksFor(program: string, root: string): Framework[] {
	const hasSimd0312 = program === "counter" || program === "vault" ||
		program === "treasury";
	return [
		{
			directory: "pina",
			label: "Pina",
			version: pinaVersion(root),
			crateName: `${program}_pina`,
			// Pina and Pinocchio pass the bump in, so they skip the PDA search
			// the other two pay for during account creation.
			data: numberedDataFor(program),
			initializeTakesBump: true,
			counterAccount: BUMP_THEN_COUNT,
			vaultAccountSize: 50,
		},
		...(program === "hello"
			? [{
				directory: "pina",
				label: "Pina (unchecked hello)",
				version: pinaVersion(root),
				crateName: "hello_pina",
				features: ["benchmark-unchecked"],
				data: { hello: "00" },
				counterAccount: BUMP_THEN_COUNT,
			}]
			: []),
		...(hasSimd0312
			? [{
				directory: "pina",
				label: "Pina (SIMD-0312)",
				version: pinaVersion(root),
				crateName: `${program}_pina`,
				features: ["simd-0312"],
				data: numberedDataFor(program),
				initializeTakesBump: true,
				counterAccount: BUMP_THEN_COUNT,
				vaultAccountSize: 50,
			}]
			: []),
		{
			directory: "pinocchio",
			label: "Pinocchio (hand-written)",
			version: "0.12.0",
			crateName: `${program}_pinocchio`,
			data: numberedDataFor(program, true),
			initializeTakesBump: true,
			counterAccount: BUMP_THEN_COUNT,
			vaultAccountSize: 50,
		},
		{
			directory: "quasar",
			label: "Quasar",
			// Quasar publishes no versioned release: `quasar-lang` on crates.io
			// is a 0.0.0 placeholder, so the pinned revision is the version.
			version: "rev `5d6adbb`",
			crateName: `${program}_quasar`,
			data: numberedDataFor(program),
			counterAccount: BUMP_THEN_COUNT,
			vaultAccountSize: 50,
		},
		{
			directory: "anchor_v1",
			label: "Anchor v1",
			version: "1.2.2",
			crateName: `${program}_anchor_v1`,
			data: anchorDataFor(program),
			// Anchor prefixes an eight-byte discriminator and borsh-packs the
			// payload: 8 + u64 count + u8 bump = 17 bytes.
			counterAccount: {
				size: 17,
				discriminator: accountDiscriminator("CounterState"),
				bumpOffset: 16,
				countOffset: 8,
			},
			vaultAccountSize: 57,
		},
		{
			directory: "anchor_v2",
			label: "Anchor v2 (`lang-v2`)",
			// The fixture pins the published `2.0.0-rc.4` crate.
			version: "2.0.0-rc.4",
			crateName: `${program}_anchor_v2`,
			data: anchorDataFor(program),
			// Anchor prefixes an eight-byte discriminator and pads the payload
			// out to its alignment, so the account is 24 bytes rather than 10.
			counterAccount: {
				size: 24,
				discriminator: accountDiscriminator("CounterState"),
				bumpOffset: 16,
				countOffset: 8,
			},
			vaultAccountSize: 64,
		},
	];
}

/// Program ids, matching `declare_id!` in the fixture sources.
const PROGRAM_IDS: Record<string, string> = {
	hello: "DCF5KBmtQ9ryDC7mQezKLwuJHem6coVUCmKkw37M9J4A",
	counter: "GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS",
	vault: "9TRo8vkiNyEFLdtMo8QfCAExaXbBkw7nWssUPFFhKT1G",
	treasury: "8VWGXJZJJy9gRVtkNc8AfbwHwXkoAUbuaGeohRZC9SjC",
};

/// Log line each program must emit, proving it ran its own code rather than
/// returning early with a success code.
const EXPECTED_LOGS: Record<string, string> = {
	hello: "Hello, Solana!",
	counter: "Counter incremented",
};

interface MeasuredInstruction {
	name: string;
	compute_units: number;
	ok: boolean;
}

interface Measurement {
	program: string;
	framework: string;
	version: string;
	/// Deployed program size in bytes.
	bytes: number;
	instructions: MeasuredInstruction[];
}

function command(
	file: string,
	args: string[],
	options: { cwd?: string; env?: NodeJS.ProcessEnv } = {},
): { ok: boolean; stdout: string; stderr: string } {
	const result = spawnSync(file, args, {
		cwd: options.cwd,
		env: options.env ? { ...process.env, ...options.env } : process.env,
		encoding: "utf8",
		maxBuffer: 64 * 1024 * 1024,
	});
	return {
		ok: result.status === 0,
		stdout: result.stdout ?? "",
		stderr: result.stderr ?? "",
	};
}

/// Builds the host-side verifier once per run.
function buildVerifier(root: string, outputDir: string): string {
	const result = command(
		"cargo",
		[
			"build",
			"--release",
			"--locked",
			"--manifest-path",
			join(root, "benchmarks/framework-comparison/verifier/Cargo.toml"),
			"--target-dir",
			join(outputDir, "verifier-target"),
		],
		{ cwd: root },
	);
	if (!result.ok) {
		fail(`verifier build failed:\n${result.stderr}`);
	}
	return join(outputDir, "verifier-target/release/framework-verifier");
}

/// The production profile every framework is built with, so the comparison
/// measures framework overhead rather than build settings.
const RELEASE_PROFILE = {
	CARGO_PROFILE_RELEASE_LTO: "fat",
	CARGO_PROFILE_RELEASE_CODEGEN_UNITS: "1",
	CARGO_PROFILE_RELEASE_OPT_LEVEL: "3",
	CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS: "false",
};

function buildProgram(
	root: string,
	framework: Framework,
	program: string,
	outputDir: string,
): string {
	const outDir = join(
		outputDir,
		"programs",
		program,
		framework.directory,
		framework.features?.join("-") ?? "default",
	);
	mkdirSync(outDir, { recursive: true });

	const toolsVersion = process.env.SBF_TOOLS_VERSION ?? "v1.58";
	const result = command(
		"cargo",
		[
			"build-sbf",
			"--tools-version",
			toolsVersion,
			"--arch",
			"v3",
			"--lto",
			...(framework.features
				? ["--features", framework.features.join(",")]
				: []),
			"--manifest-path",
			join(
				root,
				`benchmarks/framework-comparison/programs/${program}/${framework.directory}/Cargo.toml`,
			),
			"--sbf-out-dir",
			outDir,
			// `cargo build-sbf` has no `--locked` of its own; the trailing
			// arguments are forwarded to its inner `cargo build`.
			"--",
			"--locked",
		],
		{ cwd: root, env: RELEASE_PROFILE },
	);
	if (!result.ok) {
		fail(`${program}/${framework.directory} build failed:\n${result.stderr}`);
	}
	if (result.stderr.includes("overflows the maximum allowed frame space")) {
		fail(
			`${program}/${framework.directory} exceeded SBF 4096-byte stack frame:\n${result.stderr}`,
		);
	}

	const artifact = join(outDir, `${framework.crateName}.so`);
	if (!existsSync(artifact)) {
		fail(
			`${program}/${framework.directory} produced no artifact at ${artifact}`,
		);
	}
	assertSbpfV3(artifact);
	return artifact;
}

function measure(
	verifier: string,
	artifact: string,
	program: string,
	framework: Framework,
): Measurement {
	const args = [
		"--so",
		artifact,
		"--program-id",
		PROGRAM_IDS[program],
		"--case",
		program,
	];
	if (program === "hello") {
		// The multi-instruction cases are proven by the account state they leave
		// behind, so the log assertion applies only to the single-instruction
		// program.
		args.push("--expect-log", EXPECTED_LOGS[program]);
		args.push("--hello-data", framework.data.hello);
	} else if (program === "counter") {
		if (framework.directory === "pina") {
			// Prove all funding cases in both allocation modes without adding
			// setup work to the measured initialize instruction.
			args.push("--verify-prefund");
		}
		args.push("--initialize-data", framework.data.initialize);
		args.push("--increment-data", framework.data.increment);
		if (framework.initializeTakesBump) {
			args.push("--initialize-takes-bump");
		}
		const layout = framework.counterAccount;
		args.push("--account-size", String(layout.size));
		args.push("--account-discriminator", layout.discriminator);
		args.push("--bump-offset", String(layout.bumpOffset));
		args.push("--count-offset", String(layout.countOffset));
	} else {
		if (program === "vault" && framework.directory === "pina") {
			args.push("--verify-prefund");
			args.push("--account-size", String(framework.vaultAccountSize ?? 50));
		}
		if (framework.initializeTakesBump) {
			args.push("--initialize-takes-bump");
		}
		for (const [name, hex] of Object.entries(framework.data)) {
			args.push("--ix", `${name}=${hex}`);
		}
	}

	const result = command(verifier, args);
	if (!result.ok) {
		fail(
			`${program}/${framework.directory} measurement failed:\n${result.stderr}`,
		);
	}
	const parsed = JSON.parse(result.stdout.trim()) as {
		bytes: number;
		instructions: MeasuredInstruction[];
	};
	return {
		program,
		framework: framework.label,
		version: framework.version,
		bytes: parsed.bytes,
		instructions: parsed.instructions,
	};
}

function fail(message: string): never {
	process.stderr.write(`benchmark-frameworks: ${message}\n`);
	process.exit(1);
}

const INSTRUCTION_NAMES: Record<string, string[]> = {
	hello: ["hello"],
	counter: ["initialize", "increment"],
	vault: ["initialize", "deposit", "withdraw", "close"],
	treasury: [
		"init_treasury",
		"set_guardian",
		"set_paused",
		"deposit",
		"add_member",
		"update_member",
		"remove_member",
		"create_proposal",
		"approve_proposal",
		"execute_proposal",
	],
};

const PROGRAM_TITLES: Record<string, string> = {
	hello: "Hello world (tiny, 1 ix)",
	counter: "Counter (small, 2 ix)",
	vault: "Vault (medium, 4 ix)",
	treasury: "Treasury (large, 10 ix, 3 PDA types)",
};

/// Renders the generated tables. Kept in this file so the published numbers
/// and the way they were produced cannot drift apart. `heading` is the markup
/// level for the per-program titles, because the readme nests the tables one
/// level deeper than the docs page.
function renderMarkdown(
	measurements: Measurement[],
	heading: "###" | "####" = "###",
): string {
	const sections: string[] = [];
	for (const program of PROGRAMS) {
		const rows = measurements.filter((entry) => entry.program === program);
		if (rows.length === 0) {
			continue;
		}
		const floor = rows.find((entry) => entry.framework.startsWith("Pinocchio"));
		const instructions = INSTRUCTION_NAMES[program];

		const header = [
			"| Framework | Version | Size (bytes) | " +
			instructions.map((name) => `\`${name}\` CU`).join(" | ") +
			" | vs Pinocchio size |",
			"| --- | --- | ---: | " + instructions.map(() => "---:").join(" | ") +
			" | ---: |",
		];
		const body = rows.map((entry) => {
			const cu = instructions.map((name) => {
				const instruction = entry.instructions.find((step) =>
					step.name === name
				);
				return instruction ? formatNumber(instruction.compute_units) : "—";
			});
			const ratio = floor ? `${formatDelta(entry.bytes, floor.bytes)}` : "—";
			return `| ${entry.framework} | ${entry.version} | ${
				formatNumber(entry.bytes)
			} | ${cu.join(" | ")} | ${ratio} |`;
		});

		const title = PROGRAM_TITLES[program] ?? program;
		sections.push([`${heading} ${title}`, "", ...header, ...body].join("\n"));
	}
	return sections.join("\n\n");
}

function formatNumber(value: number): string {
	return value.toLocaleString("en-US");
}

/// Signed percentage difference from the hand-written floor.
function formatDelta(value: number, floor: number): string {
	const percent = ((value - floor) / floor) * 100;
	const sign = percent >= 0 ? "+" : "−";
	return `${sign}${Math.abs(percent).toFixed(0)}%`;
}

const BEGIN_MARKER = "<!-- BEGIN GENERATED: framework-comparison -->";
const END_MARKER = "<!-- END GENERATED: framework-comparison -->";

const README_BEGIN_MARKER =
	"<!-- BEGIN GENERATED: readme-framework-comparison -->";
const README_END_MARKER = "<!-- END GENERATED: readme-framework-comparison -->";

/// Replaces the generated region between `beginMarker` and `endMarker` in the
/// file at `path`, leaving the surrounding hand-written content alone.
function replaceGeneratedRegion(
	path: string,
	beginMarker: string,
	endMarker: string,
	markdown: string,
): void {
	if (!existsSync(path)) {
		fail(`generated table target is missing: ${path}`);
	}
	const current = readFileSync(path, "utf8");
	const begin = current.indexOf(beginMarker);
	const end = current.indexOf(endMarker);
	if (begin === -1 || end === -1 || end < begin) {
		fail(
			`${relative(rootCache, path)} is missing its generated region markers`,
		);
	}
	const next = current.slice(0, begin + beginMarker.length) +
		`\n\n${markdown}\n\n` +
		current.slice(end);
	if (next !== current) {
		writeFileSync(path, next);
	}
}

/// Set once in `main`, so `replaceGeneratedRegion` can report repo-relative
/// paths without threading the root through every call.
let rootCache = "";

function updateDoc(root: string, markdown: string): void {
	replaceGeneratedRegion(
		join(root, "docs/src/framework-comparison.md"),
		BEGIN_MARKER,
		END_MARKER,
		markdown,
	);
}

/// The readme carries the same tables, so a reader comparing frameworks never
/// has to leave the front page to see the numbers.
function updateReadme(root: string, markdown: string): void {
	replaceGeneratedRegion(
		join(root, "readme.md"),
		README_BEGIN_MARKER,
		README_END_MARKER,
		markdown,
	);
}

function main(): void {
	const argv = process.argv.slice(2);
	const positional: string[] = [];
	let updateDocFlag = false;
	let onlyPrograms: Set<string> | null = null;
	let onlyFrameworks: Set<string> | null = null;
	for (let i = 0; i < argv.length; i += 1) {
		const arg = argv[i];
		if (arg === "--update-doc") {
			updateDocFlag = true;
		} else if (arg === "--only") {
			const value = argv[++i];
			if (!value) {
				fail("--only needs a comma-separated list of programs");
			}
			onlyPrograms = new Set(value.split(",").filter(Boolean));
		} else if (arg === "--frameworks") {
			const value = argv[++i];
			if (!value) {
				fail("--frameworks needs a comma-separated list of framework dirs");
			}
			onlyFrameworks = new Set(value.split(",").filter(Boolean));
		} else {
			positional.push(arg);
		}
	}
	if (updateDocFlag && (onlyPrograms !== null || onlyFrameworks !== null)) {
		fail(
			"--update-doc cannot be combined with --only or --frameworks; run an unfiltered benchmark to publish docs",
		);
	}
	const [rootArgument, outputArgument] = positional;
	if (!rootArgument || !outputArgument) {
		fail(
			"usage: benchmark-frameworks.ts <repoRoot> <outputDir> [--update-doc] [--only p1,p2] [--frameworks f1,f2]",
		);
	}
	const root = resolve(rootArgument);
	const outputDir = resolve(outputArgument);
	rootCache = root;
	// Only the measured artifacts are cleared. The verifier's cargo target
	// directory survives, so a repeat run reuses the dependency build instead
	// of recompiling mollusk-svm and its tree from scratch every time.
	if (!onlyPrograms && !onlyFrameworks) {
		rmSync(join(outputDir, "programs"), { recursive: true, force: true });
	}
	mkdirSync(outputDir, { recursive: true });

	const verifier = buildVerifier(root, outputDir);

	const measurements: Measurement[] = [];
	for (const program of PROGRAMS) {
		if (onlyPrograms && !onlyPrograms.has(program)) {
			continue;
		}
		for (const framework of frameworksFor(program, root)) {
			if (onlyFrameworks && !onlyFrameworks.has(framework.directory)) {
				continue;
			}
			process.stdout.write(`measuring ${program}/${framework.directory}\n`);
			const artifact = buildProgram(root, framework, program, outputDir);
			measurements.push(measure(verifier, artifact, program, framework));
		}
	}

	writeFileSync(
		join(outputDir, "framework-comparison.json"),
		`${JSON.stringify({ measurements }, null, "\t")}\n`,
	);

	const markdown = renderMarkdown(measurements);
	if (updateDocFlag) {
		updateDoc(root, markdown);
		updateReadme(root, renderMarkdown(measurements, "####"));
	}
	process.stdout.write(`${markdown}\n`);
}

main();
