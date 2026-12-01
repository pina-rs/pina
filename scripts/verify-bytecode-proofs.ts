#!/usr/bin/env node

// Reproducible sBPF v3 bytecode verification runner for Pina example programs
// using an external (out-of-tree) `qedsvm` checkout (MIT).
//
//   QEDSVM_DIR=/path/to/qedsvm node scripts/verify-bytecode-proofs.ts
//   node scripts/verify-bytecode-proofs.ts --qedsvm-dir /path/to/qedsvm --target transfer_sol --json
//
// Workflow per target:
//   1. Runs `pina profile trace --project <example> --export-pcs <dir>` to build
//      the sBPF v3 program, execute its Mollusk `register-tracing` tests, and
//      export logical-PC `.pcs` traces + `manifest.json`.
//   2. Optionally runs `qedrecover` when an overlay applies (`prop_amm_program::update`),
//      emitting a `qedmeta.toml` sidecar directly from Pina's Codama IDL + `.so`.
//   3. Runs `qedlift` on the compiled sBPF v3 `.so`, Codama IDL, and exported
//      happy-path `.pcs` trace to emit a Lean 4 Hoare-triple module.
//   4. Type-checks the generated Lean 4 module with `lake env lean`, verifies
//      zero `sorry` declarations, and checks `#print axioms` to confirm the
//      lifted Hoare triple (and any balance-correctness corollary) depend only
//      on standard Lean 4 kernel axioms (`propext`, `Classical.choice`,
//      `Quot.sound`).
//
// External checkers are never vendored into Pina crates (see ADR 0006).

import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
	existsSync,
	mkdtempSync,
	readFileSync,
	rmSync,
	writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const WORKSPACE = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const STANDARD_AXIOMS = new Set(["propext", "Classical.choice", "Quot.sound"]);

interface TargetSpec {
	readonly id: string;
	readonly projectDir: string;
	readonly programName: string;
	readonly idlPath: string;
	readonly instruction: string;
	readonly pcsFileName: string;
	readonly moduleName: string;
	readonly overlay?: {
		readonly idlInstructionName: string;
		readonly refines: string;
		readonly cuBudget: number;
		readonly accountLayouts?: Readonly<Record<string, string>>;
	};
}

interface PcsManifest {
	readonly schemaVersion: number;
	readonly program: string;
	readonly executableSha256: string;
	readonly remappedWideInstructions: boolean;
	readonly traces: readonly {
		readonly name: string;
		readonly instruction: string | null;
		readonly file: string;
		readonly steps: number;
	}[];
}

interface VerificationResult {
	readonly target: string;
	readonly program: string;
	readonly instruction: string;
	readonly executableSha256: string;
	readonly tracedSteps: number;
	readonly qedrecoverUsed: boolean;
	readonly theorems: Readonly<Record<string, readonly string[]>>;
}

const TARGETS: readonly TargetSpec[] = [
	{
		id: "transfer_sol",
		projectDir: "examples/transfer_sol_program",
		programName: "transfer_sol_program",
		idlPath: "codama/idls/transfer_sol_program.json",
		instruction: "direct_transfer",
		pcsFileName: "transfer_sol_program_direct_transfer.pcs",
		moduleName: "PinaTransferSolDirectHappy",
	},
	{
		id: "prop_amm",
		projectDir: "examples/prop_amm_program",
		programName: "prop_amm_program",
		idlPath: "codama/idls/prop_amm_program.json",
		instruction: "update",
		pcsFileName: "prop_amm_program_update.pcs",
		moduleName: "PinaPropAmmUpdateHappy",
		overlay: {
			idlInstructionName: "update",
			refines: "Pina.propAmmUpdate",
			cuBudget: 120,
			accountLayouts: { oracle: "oracleState" },
		},
	},
	{
		id: "prop_amm_rotate",
		projectDir: "examples/prop_amm_program",
		programName: "prop_amm_program",
		idlPath: "codama/idls/prop_amm_program.json",
		instruction: "rotate_authority",
		pcsFileName: "prop_amm_program_rotate_authority.pcs",
		moduleName: "PinaPropAmmRotateHappy",
	},
];

function runCommand(
	program: string,
	args: readonly string[],
	cwd: string,
	env?: NodeJS.ProcessEnv,
): { stdout: string; stderr: string } {
	const result = spawnSync(program, args, {
		cwd,
		encoding: "utf8",
		env: env ?? process.env,
		maxBuffer: 64 * 1024 * 1024,
	});

	if (result.error !== undefined) {
		throw result.error;
	}

	if (result.status !== 0) {
		const detail = [result.stdout, result.stderr]
			.filter((chunk) => chunk.trim().length > 0)
			.join("\n");
		throw new Error(
			`${program} ${args.join(" ")} exited with ${result.status}\n${detail}`,
		);
	}

	return {
		stdout: result.stdout ?? "",
		stderr: result.stderr ?? "",
	};
}

/**
 * Work around qedsvm v0.11.0 printing negative signed i64 immediates in `.lddw`
 * decode pins while `SVM.SBPF.Decode.decodeInsn` produces unsigned u64 values
 * in `[0, 2^64)`.
 */
function normalizeNegativeLddwImmediates(source: string): string {
	const mask64 = (1n << 64n) - 1n;
	const pattern = /((?:\.lddw|\blddw_spec)\s+\.\w+\s+)\((-\d+)\)/g;

	return source.replace(
		pattern,
		(_whole, prefix: string, negative: string) =>
			`${prefix}(${(BigInt(negative) & mask64).toString()})`,
	);
}

function parseTheoremNames(leanSource: string): {
	namespace: string;
	theorems: string[];
} {
	const namespaceMatch = /^namespace\s+(\S+)/m.exec(leanSource);
	if (namespaceMatch === null || namespaceMatch[1] === undefined) {
		throw new Error("could not find Lean namespace in lifted output");
	}

	const theorems: string[] = [];
	const theoremPattern = /^theorem\s+([A-Za-z_][A-Za-z0-9_]*)\s*[:(\[{]/gm;
	for (const match of leanSource.matchAll(theoremPattern)) {
		const name = match[1];
		if (name !== undefined) {
			theorems.push(name);
		}
	}

	if (theorems.length === 0) {
		throw new Error("no theorem declarations found in lifted Lean output");
	}

	return { namespace: namespaceMatch[1], theorems };
}

function parseAxiomReport(
	leanOutput: string,
	namespace: string,
	theorems: readonly string[],
): Record<string, string[]> {
	if (leanOutput.includes("declaration uses 'sorry'")) {
		throw new Error(`Lean kernel reported 'sorry':\n${leanOutput}`);
	}

	const axiomsByTheorem: Record<string, string[]> = {};
	const blockPattern = /'([^']+)' depends on axioms: \[([^\]]*)\]/g;

	for (const match of leanOutput.matchAll(blockPattern)) {
		const fullName = match[1];
		const rawList = match[2];
		if (fullName === undefined || rawList === undefined) {
			continue;
		}
		const shortName = fullName.startsWith(`${namespace}.`)
			? fullName.slice(namespace.length + 1)
			: fullName;
		const axioms = rawList
			.split(",")
			.map((item) => item.trim())
			.filter((item) => item.length > 0);
		axiomsByTheorem[shortName] = axioms;
	}

	for (const theorem of theorems) {
		const axioms = axiomsByTheorem[theorem];
		if (axioms === undefined) {
			throw new Error(`missing #print axioms entry for ${theorem}`);
		}

		// Decode pins intentionally use `native_decide` to check `.text` hex decoding;
		// every lifted Hoare triple and semantic corollary must use only standard axioms.
		const allowNativeDecide = theorem.endsWith("_decode_pins");
		for (const axiom of axioms) {
			if (STANDARD_AXIOMS.has(axiom)) {
				continue;
			}
			if (allowNativeDecide && axiom.includes("._native.native_decide.")) {
				continue;
			}
			throw new Error(
				`theorem ${theorem} depends on unexpected axiom: ${axiom}`,
			);
		}
	}

	return axiomsByTheorem;
}

function buildOverlayToml(target: TargetSpec): string {
	const overlay = target.overlay;
	if (overlay === undefined) {
		throw new Error(`target ${target.id} has no overlay specification`);
	}

	const lines = [
		"schema_version = 1",
		`idl = "${join(WORKSPACE, target.idlPath)}"`,
		"",
		"[[instruction]]",
		`name = "${overlay.idlInstructionName}"`,
		`refines = "${overlay.refines}"`,
		`cu_budget = ${overlay.cuBudget}`,
	];

	if (overlay.accountLayouts !== undefined) {
		lines.push("", "[instruction.account_layouts]");
		for (const [role, layout] of Object.entries(overlay.accountLayouts)) {
			lines.push(`${role} = "${layout}"`);
		}
	}

	lines.push("");
	return lines.join("\n");
}

function parseCliArgs(argv: readonly string[]): {
	qedsvmDir: string;
	targetFilter: string;
	json: boolean;
} {
	let qedsvmDir = process.env["QEDSVM_DIR"] ?? "";
	let targetFilter = "all";
	let json = false;

	for (let i = 0; i < argv.length; i += 1) {
		const arg = argv[i];
		if (arg === "--qedsvm-dir") {
			const next = argv[i + 1];
			if (next === undefined) {
				throw new Error("--qedsvm-dir requires a directory path");
			}
			qedsvmDir = next;
			i += 1;
		} else if (arg === "--target") {
			const next = argv[i + 1];
			if (next === undefined) {
				throw new Error("--target requires a target id (or 'all')");
			}
			targetFilter = next;
			i += 1;
		} else if (arg === "--json") {
			json = true;
		} else if (arg === "--help" || arg === "-h") {
			const ids = TARGETS.map((target) => target.id).join(", ");
			process.stdout.write(
				`Usage: node scripts/verify-bytecode-proofs.ts --qedsvm-dir <DIR> [--target all|${ids}] [--json]\n`,
			);
			process.exit(0);
		} else {
			throw new Error(`unknown argument: ${arg}`);
		}
	}

	if (qedsvmDir.length === 0) {
		throw new Error(
			"missing qedsvm checkout: pass --qedsvm-dir <PATH> or set QEDSVM_DIR",
		);
	}

	return { qedsvmDir: resolve(qedsvmDir), targetFilter, json };
}

function verifyTarget(
	target: TargetSpec,
	qedsvmDir: string,
	targetDir: string,
	workDir: string,
): VerificationResult {
	const qedliftBin = join(qedsvmDir, "qedsvm-rs/target/release/qedlift");
	const qedrecoverBin = join(qedsvmDir, "qedsvm-rs/target/release/qedrecover");
	const pcsDir = join(workDir, `pcs_${target.id}`);

	const traceRun = runCommand(
		"cargo",
		[
			"run",
			"--quiet",
			"--locked",
			"-p",
			"pina_cli",
			"--",
			"profile",
			"trace",
			"--project",
			target.projectDir,
			"--instruction",
			target.instruction,
			"--json",
			"--export-pcs",
			pcsDir,
		],
		WORKSPACE,
	);

	const traceJson = JSON.parse(traceRun.stdout) as {
		readonly warnings?: readonly string[];
	};
	const divergenceWarnings = (traceJson.warnings ?? []).filter((warning) =>
		warning.includes("debug information changed code generation")
	);

	const manifest = JSON.parse(
		readFileSync(join(pcsDir, "manifest.json"), "utf8"),
	) as PcsManifest;
	const traceEntry = manifest.traces.find(
		(entry) => entry.file === target.pcsFileName,
	);
	if (traceEntry === undefined) {
		throw new Error(
			`expected ${target.pcsFileName} in ${pcsDir}/manifest.json`,
		);
	}

	const releaseSo = join(
		targetDir,
		"pina/trace/release",
		`${target.programName}.so`,
	);
	const tracedSo = join(
		targetDir,
		"pina/trace/build",
		`${target.programName}.so`,
	);
	if (existsSync(releaseSo) && divergenceWarnings.length > 0) {
		throw new Error(
			`refusing to lift ${releaseSo} with traced PCs because .text diverged from the traced build:\n${
				divergenceWarnings.join("\n")
			}`,
		);
	}
	const soPath = existsSync(releaseSo) ? releaseSo : tracedSo;
	const liftedSha256 = createHash("sha256")
		.update(readFileSync(soPath))
		.digest("hex");
	if (soPath === tracedSo && liftedSha256 !== manifest.executableSha256) {
		throw new Error(
			`traced executable hash mismatch for ${soPath}: manifest recorded ${manifest.executableSha256}, actual is ${liftedSha256}`,
		);
	}
	const idlPath = join(WORKSPACE, target.idlPath);
	const pcsPath = join(pcsDir, target.pcsFileName);
	const liftedPath = join(workDir, `${target.moduleName}.lean`);

	const liftArgs = [
		"--so",
		soPath,
		"--idl",
		idlPath,
		"--trace",
		pcsPath,
		"--module",
		target.moduleName,
		"--output",
		liftedPath,
	];

	let qedrecoverUsed = false;
	if (target.overlay !== undefined) {
		const overlayPath = join(workDir, `${target.id}.qedoverlay.toml`);
		const qedmetaPath = join(workDir, `${target.id}.qedmeta.toml`);
		writeFileSync(overlayPath, buildOverlayToml(target), "utf8");
		runCommand(
			qedrecoverBin,
			[
				"--so",
				soPath,
				"--overlay",
				overlayPath,
				"--trace",
				pcsPath,
				"--qedmeta-out",
				qedmetaPath,
			],
			qedsvmDir,
		);
		liftArgs.push("--qedmeta", qedmetaPath);
		qedrecoverUsed = true;
	}

	runCommand(qedliftBin, liftArgs, qedsvmDir);

	const rawLean = readFileSync(liftedPath, "utf8");
	const normalized = normalizeNegativeLddwImmediates(rawLean);
	const { namespace, theorems } = parseTheoremNames(normalized);
	const axiomLines = theorems.map((name) =>
		`#print axioms ${namespace}.${name}`
	);
	const checkedPath = join(workDir, `${target.moduleName}_checked.lean`);
	writeFileSync(
		checkedPath,
		`${normalized}\n${axiomLines.join("\n")}\n`,
		"utf8",
	);

	const elanBin = join(process.env["HOME"] ?? "", ".elan/bin");
	const leanEnv: NodeJS.ProcessEnv = {
		...process.env,
		PATH: existsSync(elanBin)
			? `${elanBin}:${process.env["PATH"] ?? ""}`
			: process.env["PATH"],
	};
	const { stdout, stderr } = runCommand(
		"lake",
		["env", "lean", checkedPath],
		qedsvmDir,
		leanEnv,
	);
	const combinedOutput = `${stdout}\n${stderr}`;
	const theoremAxioms = parseAxiomReport(combinedOutput, namespace, theorems);

	return {
		target: target.id,
		program: target.programName,
		instruction: target.instruction,
		executableSha256: liftedSha256,
		tracedSteps: traceEntry.steps,
		qedrecoverUsed,
		theorems: theoremAxioms,
	};
}

function main(): void {
	const { qedsvmDir, targetFilter, json } = parseCliArgs(process.argv.slice(2));

	for (
		const required of [
			join(qedsvmDir, "qedsvm-rs/target/release/qedlift"),
			join(qedsvmDir, "qedsvm-rs/target/release/qedrecover"),
			join(qedsvmDir, ".lake"),
		]
	) {
		if (!existsSync(required)) {
			throw new Error(
				`missing built qedsvm artifact at ${required}; build qedsvm first (lake build SVM && cargo build --release --manifest-path qedsvm-rs/Cargo.toml --features qedrecover --bin qedlift --bin qedrecover)`,
			);
		}
	}

	const selected = targetFilter === "all"
		? TARGETS
		: TARGETS.filter((target) => target.id === targetFilter);
	if (selected.length === 0) {
		throw new Error(`unknown target: ${targetFilter}`);
	}

	const metadata = JSON.parse(
		runCommand(
			"cargo",
			["metadata", "--format-version", "1", "--no-deps"],
			WORKSPACE,
		).stdout,
	) as { target_directory: string };

	const workDir = mkdtempSync(join(tmpdir(), "pina-qedsvm-"));
	try {
		const results = selected.map((target) =>
			verifyTarget(target, qedsvmDir, metadata.target_directory, workDir)
		);

		if (json) {
			process.stdout.write(`${JSON.stringify(results, null, 2)}\n`);
		} else {
			for (const result of results) {
				const theoremSummary = Object.keys(result.theorems).join(", ");
				process.stdout.write(
					`[PASS] ${result.program}::${result.instruction} (${result.tracedSteps} steps, qedrecover=${result.qedrecoverUsed}) -> ${theoremSummary}\n`,
				);
			}
		}
	} finally {
		rmSync(workDir, { recursive: true, force: true });
	}
}

main();
