import { spawnSync } from "node:child_process";
import { createRequire } from "node:module";

import type { RootNode, Visitor } from "codama";
import { rootNodeVisitor } from "codama";

const MAX_OUTPUT_BYTES = 16 * 1024;

export interface RenderOptions {
	/** Override the Pina command and any arguments placed before `cpi`. */
	pinaCommand?: readonly [string, ...string[]];
	/** Control whether the destination is created, updated, or replaced. */
	mode?: "auto" | "create" | "update" | "overwrite";
	/** Create Cargo.toml and src/lib.rs when they are missing. */
	scaffold?: boolean;
}

/** Creates a Codama visitor that renders a standalone, `no_std` Pina CPI crate. */
export function renderVisitor(
	outputDir: string,
	options: RenderOptions = {},
): Visitor<void, "rootNode"> {
	return rootNodeVisitor((root: RootNode) => {
		renderRoot(root, outputDir, options);
	});
}

interface PinaLauncherModule {
	getCandidatePackages?: () => readonly string[];
	resolveBinary?: (packageName: string) => string | null;
	shouldTryNextPackage?: (result: {
		error?: Error;
		status: number | null;
	}) => boolean;
}

let cachedDefaultCommands:
	| readonly (readonly [string, ...string[]])[]
	| undefined;

/** Renders one normalized Codama root through the native Pina renderer. */
export function renderRoot(
	root: RootNode,
	outputDir: string,
	options: RenderOptions = {},
): void {
	const commands = options.pinaCommand
		? [options.pinaCommand]
		: defaultPinaCommands();
	renderRootWithCommands(root, outputDir, commands, options);
}

/**
 * Executes `cpi` across an ordered list of candidate Pina commands, retrying
 * only on spawn failure or exit codes 126/127.
 */
export function renderRootWithCommands(
	root: RootNode,
	outputDir: string,
	commands: readonly (readonly [string, ...string[]])[],
	options: Omit<RenderOptions, "pinaCommand"> = {},
): void {
	if (commands.length === 0) {
		throw new Error("At least one Pina CLI command is required.");
	}
	const tailArgs = [
		"cpi",
		"--stdin",
		"--output",
		outputDir,
		"--mode",
		options.mode ?? "auto",
	];
	if (options.scaffold === false) {
		tailArgs.push("--no-scaffold");
	}
	const serializedRoot = JSON.stringify(root);

	for (let index = 0; index < commands.length; index += 1) {
		const [command, ...prefixArgs] = commands[index]!;
		const result = spawnSync(
			command,
			[...prefixArgs, ...tailArgs],
			{
				encoding: "utf8",
				input: serializedRoot,
				maxBuffer: MAX_OUTPUT_BYTES,
				windowsHide: true,
			},
		);

		const canFallback = index + 1 < commands.length &&
			(result.error !== undefined ||
				result.status === 126 ||
				result.status === 127);
		if (canFallback) {
			continue;
		}

		if (result.error) {
			throw new Error(
				`Failed to run the Pina CPI renderer: ${result.error.message}`,
				{
					cause: result.error,
				},
			);
		}

		if (result.status !== 0) {
			const detail = diagnosticText(result.stderr) ||
				diagnosticText(result.stdout);
			const suffix = detail ? `: ${detail}` : "";
			throw new Error(
				`Pina CPI renderer exited with status ${
					result.status ?? "unknown"
				}${suffix}`,
			);
		}

		return;
	}
}

/**
 * Resolves the native Pina binary command(s) directly from `@pina-rs/cli` so
 * rendering does not pay for an intermediate Node.js launcher process.
 */
export function resolveDefaultPinaCommands(
	launcherPath?: string,
	launcherModule?: PinaLauncherModule,
): readonly (readonly [string, ...string[]])[] {
	const require = createRequire(import.meta.url);
	const resolvedLauncher = launcherPath ??
		require.resolve("@pina-rs/cli/bin/pina.cjs");
	const launcher = launcherModule ??
		(require(resolvedLauncher) as PinaLauncherModule);
	const resolved: (readonly [string, ...string[]])[] = [];
	for (const packageName of launcher.getCandidatePackages?.() ?? []) {
		const binaryPath = launcher.resolveBinary?.(packageName);
		if (binaryPath) {
			resolved.push([binaryPath]);
		}
	}
	if (resolved.length > 0) {
		return resolved;
	}
	return [[process.execPath, resolvedLauncher]];
}

function defaultPinaCommands(): readonly (readonly [string, ...string[]])[] {
	cachedDefaultCommands ??= resolveDefaultPinaCommands();
	return cachedDefaultCommands;
}

function diagnosticText(value: string | null): string {
	return (value ?? "")
		.slice(-MAX_OUTPUT_BYTES)
		.trim()
		.replaceAll(
			/[\u0000-\u001f\u007f]/g,
			(character) => JSON.stringify(character).slice(1, -1),
		);
}

export default renderVisitor;
