import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import {
	chmodSync,
	existsSync,
	mkdirSync,
	mkdtempSync,
	readdirSync,
	readFileSync,
	rmSync,
	writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, dirname, join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const REPO_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const SCRIPT_PATH = join(REPO_ROOT, "scripts/generate-pina-clients.sh");

function createFakeToolchain(
	root: string,
	fakePinaScript: string,
	options: { streamShortChunks?: boolean } = {},
): { binDir: string; invocationsLog: string } {
	const binDir = join(root, "bin");
	mkdirSync(binDir, { recursive: true });

	const invocationsLog = join(root, "pina-invocations.log");
	const fakePina = join(root, "fake-pina");
	writeFileSync(fakePina, fakePinaScript);
	chmodSync(fakePina, 0o755);

	const fakePnpm = join(binDir, "pnpm");
	writeFileSync(fakePnpm, "#!/usr/bin/env bash\nexit 0\n");
	chmodSync(fakePnpm, 0o755);

	const fakeCargo = join(binDir, "cargo");
	if (options.streamShortChunks) {
		// Emit 24 short (<8 KiB) JSON chunks totaling >96 KiB followed by a
		// 400 KiB burst containing the `pina` compiler-artifact line. On Node
		// 24.21.0..24.22.3 / 26.8.0..26.13.0 this reproduces the ReadFileUtf8
		// heap buffer overflow (exit 134) if stdin is read with
		// `fs.readFileSync(0, "utf8")` (nodejs/node#66341).
		writeFileSync(
			fakeCargo,
			`#!/usr/bin/env node
const padding = "x".repeat(3900);
const shortLine = JSON.stringify({
	reason: "compiler-artifact",
	target: { name: "dep" },
	executable: null,
	padding,
}) + "\\n";
const largeBurst =
	JSON.stringify({
		reason: "compiler-artifact",
		target: { name: "large_dep" },
		executable: null,
		padding: "y".repeat(400000),
	}) +
	"\\n" +
	JSON.stringify({
		reason: "compiler-artifact",
		target: { name: "pina" },
		executable: ${JSON.stringify(fakePina)},
	}) +
	"\\n";

let count = 0;
const timer = setInterval(() => {
	process.stdout.write(shortLine);
	count += 1;
	if (count === 24) {
		clearInterval(timer);
		process.stdout.write(largeBurst);
	}
}, 5);
`,
		);
	} else {
		writeFileSync(
			fakeCargo,
			`#!/usr/bin/env node
process.stdout.write(
	JSON.stringify({
		reason: "compiler-artifact",
		target: { name: "pina" },
		executable: ${JSON.stringify(fakePina)},
	}) + "\\n",
);
`,
		);
	}
	chmodSync(fakeCargo, 0o755);

	return { binDir, invocationsLog };
}

function listExamples(): string[] {
	return readdirSync(join(REPO_ROOT, "examples"), {
		withFileTypes: true,
	})
		.filter((entry) => entry.isDirectory())
		.map((entry) => entry.name)
		.sort();
}

test("generate-pina-clients.sh does not use readFileSync on stdin", () => {
	const executableLines = readFileSync(SCRIPT_PATH, "utf8")
		.split(/\r?\n/u)
		.filter((line) => !line.trimStart().startsWith("#"))
		.join("\n");
	assert.doesNotMatch(
		executableLines,
		/readFileSync\s*\(\s*(?:0|["']\/dev\/stdin["'])/u,
		"stdin must be streamed instead of read via fs.readFileSync(0, 'utf8') (nodejs/node#66341)",
	);
});

test("generate-pina-clients.sh parses cargo JSON over a pipe with >64 KiB of short reads and clamps MAX_JOBS", () => {
	const root = mkdtempSync(join(tmpdir(), "pina-generate-clients-test-"));
	try {
		const invocationsLog = join(root, "pina-invocations.log");
		const { binDir } = createFakeToolchain(
			root,
			`#!/usr/bin/env bash
set -euo pipefail
printf '%s\\n' "$*" >> ${JSON.stringify(invocationsLog)}
`,
			{ streamShortChunks: true },
		);

		const result = spawnSync("bash", [SCRIPT_PATH], {
			cwd: REPO_ROOT,
			encoding: "utf8",
			env: {
				...process.env,
				PATH: `${binDir}${delimiter}${process.env.PATH ?? ""}`,
				PINA_GENERATE_JOBS: "16",
			},
		});

		assert.equal(
			result.status,
			0,
			`expected exit 0, got status=${String(result.status)} signal=${
				String(result.signal)
			}\nstderr:\n${result.stderr}`,
		);

		const expectedExamples = listExamples();
		const invocations = readFileSync(invocationsLog, "utf8")
			.trim()
			.split("\n");
		assert.equal(invocations.length, expectedExamples.length * 2);

		const phase1 = invocations.slice(0, expectedExamples.length);
		const phase2 = invocations.slice(expectedExamples.length);
		const expectedPhase1 = expectedExamples.map(
			(example) =>
				`generate --project ${
					join(REPO_ROOT, "examples", example)
				} --npx node --client cpi --client rust --client typescript --client cli-rust --client cli-ts`,
		);
		const expectedPhase2 = expectedExamples.map(
			(example) =>
				`generate --project ${
					join(REPO_ROOT, "examples", example)
				} --npx node --client dart --client cli-dart`,
		);

		assert.deepEqual(phase1.toSorted(), expectedPhase1.toSorted());
		assert.deepEqual(phase2, expectedPhase2);
	} finally {
		rmSync(root, { force: true, recursive: true });
	}
});

test("generate-pina-clients.sh rejects non-positive-integer PINA_GENERATE_JOBS", () => {
	const root = mkdtempSync(
		join(tmpdir(), "pina-generate-clients-invalid-jobs-"),
	);
	try {
		const invocationsLog = join(root, "pina-invocations.log");
		const { binDir } = createFakeToolchain(
			root,
			`#!/usr/bin/env bash
set -euo pipefail
printf '%s\\n' "$*" >> ${JSON.stringify(invocationsLog)}
`,
		);

		for (const invalid of ["abc", "0", "-4"]) {
			const result = spawnSync("bash", [SCRIPT_PATH], {
				cwd: REPO_ROOT,
				encoding: "utf8",
				env: {
					...process.env,
					PATH: `${binDir}${delimiter}${process.env.PATH ?? ""}`,
					PINA_GENERATE_JOBS: invalid,
				},
			});
			assert.equal(result.status, 1, `expected exit 1 for ${invalid}`);
			assert.match(result.stderr, /Invalid PINA_GENERATE_JOBS/u);
			assert.equal(existsSync(invocationsLog), false);
		}
	} finally {
		rmSync(root, { force: true, recursive: true });
	}
});

test("generate-pina-clients.sh drains pending Phase 1 jobs, skips Dart, and exits 1 on failure in either wait path", () => {
	const expectedExamples = listExamples();
	const firstExample = expectedExamples[0]!;
	const lastExample = expectedExamples[expectedExamples.length - 1]!;

	for (const failingExample of [firstExample, lastExample]) {
		const root = mkdtempSync(join(tmpdir(), "pina-generate-clients-fail-"));
		try {
			const invocationsLog = join(root, "pina-invocations.log");
			const { binDir } = createFakeToolchain(
				root,
				`#!/usr/bin/env bash
set -euo pipefail
printf '%s\\n' "$*" >> ${JSON.stringify(invocationsLog)}
if [[ "$*" == *"/${failingExample} "* ]]; then
	exit 1
fi
`,
			);

			const result = spawnSync("bash", [SCRIPT_PATH], {
				cwd: REPO_ROOT,
				encoding: "utf8",
				env: {
					...process.env,
					PATH: `${binDir}${delimiter}${process.env.PATH ?? ""}`,
					PINA_GENERATE_JOBS: "4",
				},
			});

			assert.equal(
				result.status,
				1,
				`expected exit 1 when ${failingExample} fails`,
			);
			const invocations = readFileSync(invocationsLog, "utf8")
				.trim()
				.split("\n");
			assert.equal(
				invocations.length,
				expectedExamples.length,
				`all ${expectedExamples.length} Phase 1 jobs should drain and Dart Phase 2 must be skipped`,
			);
			assert.ok(
				invocations.every((line) => !line.includes("--client dart")),
				"Phase 2 Dart generation must not run after Phase 1 failure",
			);
		} finally {
			rmSync(root, { force: true, recursive: true });
		}
	}
});

test("generate-pina-clients.sh stops active Phase 1 children on SIGTERM and SIGINT", async () => {
	for (
		const [signal, expectedCode] of [
			["SIGTERM", 143],
			["SIGINT", 130],
		] as const
	) {
		const root = mkdtempSync(
			join(tmpdir(), `pina-generate-clients-${signal.toLowerCase()}-`),
		);
		let child: ReturnType<typeof spawn> | undefined;
		const pidFile = join(root, "child.pid");
		const stopChildTree = () => {
			if (existsSync(pidFile)) {
				const pids = readFileSync(pidFile, "utf8")
					.trim()
					.split("\n")
					.map((line) => Number(line))
					.filter((pid) => Number.isInteger(pid) && pid > 0);
				for (const pid of pids) {
					try {
						process.kill(pid, "SIGKILL");
					} catch {
						// Already exited.
					}
				}
			}
			if (child && child.exitCode === null && child.signalCode === null) {
				try {
					child.kill("SIGKILL");
				} catch {
					// Already exited.
				}
			}
		};

		try {
			const { binDir } = createFakeToolchain(
				root,
				`#!/usr/bin/env bash
set -euo pipefail
echo "$$" >> ${JSON.stringify(pidFile)}
sleep 30
`,
			);

			child = spawn("bash", [SCRIPT_PATH], {
				cwd: REPO_ROOT,
				env: {
					...process.env,
					PATH: `${binDir}${delimiter}${process.env.PATH ?? ""}`,
					PINA_GENERATE_JOBS: "2",
				},
				stdio: "pipe",
			});

			const exitPromise = new Promise<number | null>(
				(resolveExit, rejectExit) => {
					const timeout = setTimeout(() => {
						rejectExit(
							new Error(
								`timed out waiting for script exit after ${signal}`,
							),
						);
					}, 10_000);
					child!.once("exit", (code) => {
						clearTimeout(timeout);
						resolveExit(code);
					});
				},
			);

			const deadline = Date.now() + 10_000;
			while (!existsSync(pidFile) && Date.now() < deadline) {
				await new Promise((r) => setTimeout(r, 50));
			}
			assert.ok(
				existsSync(pidFile),
				`expected Phase 1 worker to start before ${signal}`,
			);
			child.kill(signal);

			const exitCode = await exitPromise;
			assert.equal(
				exitCode,
				expectedCode,
				`${signal} must exit with status ${expectedCode}`,
			);

			const pids = readFileSync(pidFile, "utf8")
				.trim()
				.split("\n")
				.map((line) => Number(line))
				.filter((pid) => Number.isInteger(pid) && pid > 0);
			assert.ok(pids.length > 0, "expected at least one recorded worker PID");
			for (const pid of pids) {
				let alive = true;
				try {
					process.kill(pid, 0);
				} catch {
					alive = false;
				}
				assert.equal(
					alive,
					false,
					`worker PID ${pid} should have exited before parent exit on ${signal}`,
				);
			}
		} finally {
			stopChildTree();
			if (child && child.exitCode === null && child.signalCode === null) {
				await new Promise<void>((resolveExit) => {
					const timeout = setTimeout(resolveExit, 2_000);
					child!.once("exit", () => {
						clearTimeout(timeout);
						resolveExit();
					});
				});
			}
			rmSync(root, { force: true, recursive: true });
		}
	}
});
