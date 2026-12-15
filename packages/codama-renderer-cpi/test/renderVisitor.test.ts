import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import type { RootNode } from "codama";
import { visit } from "codama";
import { describe, expect, it } from "vitest";

import {
	renderRoot,
	renderRootWithCommands,
	renderVisitor,
	resolveDefaultPinaCommands,
} from "../src/index.js";

const root = {
	kind: "rootNode",
	standard: "codama",
	version: "1.8.0",
	program: {
		kind: "programNode",
		name: "counter",
		publicKey: "11111111111111111111111111111111",
		version: "0.0.0",
		accounts: [],
		instructions: [],
		definedTypes: [],
		pdas: [],
		errors: [],
	},
	additionalPrograms: [],
} as unknown as RootNode;

function fixtureScript(contents: string): string {
	const directory = mkdtempSync(join(tmpdir(), "pina-cpi-visitor-"));
	const script = join(directory, "renderer.mjs");
	writeFileSync(script, contents);
	return script;
}

describe("renderVisitor", () => {
	it("passes the current root to the Pina CLI stdin pipeline", () => {
		const output = mkdtempSync(join(tmpdir(), "pina-cpi-output-"));
		const script = fixtureScript(`
			import { mkdirSync, writeFileSync } from "node:fs";
			import { join } from "node:path";
			let input = "";
			for await (const chunk of process.stdin) input += chunk;
			const args = process.argv.slice(2);
			if (
				args[0] !== "cpi" ||
				args[1] !== "--stdin" ||
				args[2] !== "--output" ||
				args[4] !== "--mode" ||
				args[5] !== "overwrite" ||
				args[6] !== "--no-scaffold"
			) process.exit(9);
			mkdirSync(args[3], { recursive: true });
			writeFileSync(join(args[3], "root.json"), input);
		`);

		visit(
			root,
			renderVisitor(output, {
				mode: "overwrite",
				pinaCommand: [process.execPath, script],
				scaffold: false,
			}),
		);

		expect(JSON.parse(readFileSync(join(output, "root.json"), "utf8"))).toEqual(
			root,
		);
	});

	it("reports process launch and renderer failures", () => {
		expect(() =>
			renderRoot(root, "unused", {
				pinaCommand: [join(tmpdir(), "missing-pina-command")],
			})
		).toThrow("Failed to run the Pina CPI renderer");

		const script = fixtureScript(`
			process.stdout.write("fallback output");
			process.stderr.write("bad\\ninput");
			process.exit(7);
		`);
		expect(() =>
			renderRoot(root, "unused", {
				pinaCommand: [process.execPath, script],
			})
		).toThrow("status 7: bad\\ninput");
	});

	it("uses stdout and unknown status fallbacks in diagnostics", () => {
		const stdoutScript = fixtureScript(`
			process.stdout.write("stdout only");
			process.exit(4);
		`);
		expect(() =>
			renderRoot(root, "unused", {
				pinaCommand: [process.execPath, stdoutScript],
			})
		).toThrow("status 4: stdout only");

		const signalScript = fixtureScript(`process.kill(process.pid, "SIGTERM");`);
		expect(() =>
			renderRoot(root, "unused", {
				pinaCommand: [process.execPath, signalScript],
			})
		).toThrow("status unknown");
	});

	it("resolves the bundled Pina CLI by default", () => {
		expect(() => renderRoot(root, "unused")).toThrow("Pina CPI renderer");
	});

	it("prefers direct native binaries over spawning the Node launcher", () => {
		expect(
			resolveDefaultPinaCommands("/fake/pina.cjs", {
				getCandidatePackages: () => [
					"@pina-rs/cli-linux-x64-gnu",
					"@pina-rs/cli-linux-x64-musl",
				],
				resolveBinary: (pkg) =>
					pkg === "@pina-rs/cli-linux-x64-gnu" ? "/bin/pina-gnu" : null,
			}),
		).toEqual([["/bin/pina-gnu"]]);

		expect(
			resolveDefaultPinaCommands("/fake/pina.cjs", {
				getCandidatePackages: () => ["@pina-rs/cli-linux-x64-gnu"],
				resolveBinary: () => null,
			}),
		).toEqual([[process.execPath, "/fake/pina.cjs"]]);
	});

	it("retries fallback candidates on spawn error, 126, and 127, and stops on ordinary nonzero exits", () => {
		const writerScript = fixtureScript(`
			import { mkdirSync, writeFileSync } from "node:fs";
			import { join } from "node:path";
			let input = "";
			for await (const chunk of process.stdin) input += chunk;
			const args = process.argv.slice(2);
			mkdirSync(args[3], { recursive: true });
			writeFileSync(join(args[3], "args.json"), JSON.stringify(args));
			writeFileSync(join(args[3], "root.json"), input);
		`);

		for (
			const firstCommand of [
				[join(tmpdir(), "missing-pina-candidate")] as const,
				[process.execPath, fixtureScript("process.exit(126);")] as const,
				[process.execPath, fixtureScript("process.exit(127);")] as const,
			]
		) {
			const output = mkdtempSync(join(tmpdir(), "pina-cpi-retry-"));
			renderRootWithCommands(
				root,
				output,
				[firstCommand, [process.execPath, writerScript]],
				{ mode: "overwrite", scaffold: false },
			);
			expect(JSON.parse(readFileSync(join(output, "root.json"), "utf8")))
				.toEqual(
					root,
				);
			expect(JSON.parse(readFileSync(join(output, "args.json"), "utf8")))
				.toEqual([
					"cpi",
					"--stdin",
					"--output",
					output,
					"--mode",
					"overwrite",
					"--no-scaffold",
				]);
		}

		const markerOutput = mkdtempSync(join(tmpdir(), "pina-cpi-no-retry-"));
		const failScript = fixtureScript(`
			process.stderr.write("ordinary failure");
			process.exit(7);
		`);
		const sentinelScript = fixtureScript(`
			import { writeFileSync } from "node:fs";
			import { join } from "node:path";
			writeFileSync(join(${JSON.stringify(markerOutput)}, "called"), "yes");
		`);
		expect(() =>
			renderRootWithCommands(root, markerOutput, [
				[process.execPath, failScript],
				[process.execPath, sentinelScript],
			])
		).toThrow("status 7: ordinary failure");
		expect(() => readFileSync(join(markerOutput, "called"))).toThrow();
		expect(() => renderRootWithCommands(root, markerOutput, [])).toThrow(
			"At least one Pina CLI command is required.",
		);
	});
});
