import { setTimeout as delay } from "node:timers/promises";

import { Surfnet, type SurfnetConfig } from "@solana/surfpool";

export const DEFAULT_SURFNET_START_ATTEMPTS = 8;
export const DEFAULT_SURFNET_RETRY_DELAY_MS = 100;
export const MAX_SURFNET_RETRY_DELAY_MS = 1_000;

const TRANSIENT_PORT_BIND_PATTERNS = [
	/\bAddrInUse\b/i,
	/\bEADDRINUSE\b/i,
	/address already in use/i,
	/only one usage of each socket address/i,
];

export interface StartSurfnetRetryOptions {
	maxAttempts?: number;
	baseDelayMs?: number;
	maxDelayMs?: number;
	start?: (config: SurfnetConfig) => Surfnet;
	sleep?: (ms: number) => Promise<void>;
}

function collectErrorMessages(error: unknown): string[] {
	const messages: string[] = [];
	const seen = new Set<unknown>();
	let current: unknown = error;

	while (current !== undefined && current !== null && !seen.has(current)) {
		seen.add(current);
		if (typeof current === "string") {
			messages.push(current);
			break;
		}
		if (typeof current === "object") {
			const record = current as {
				message?: unknown;
				code?: unknown;
				cause?: unknown;
			};
			if (typeof record.message === "string") {
				messages.push(record.message);
			}
			if (typeof record.code === "string") {
				messages.push(record.code);
			}
			current = record.cause;
			continue;
		}
		messages.push(String(current));
		break;
	}

	return messages;
}

/**
 * Returns `true` when `error` reflects an OS ephemeral-port bind collision
 * (`AddrInUse` / `EADDRINUSE`), which can occur transiently in `@solana/surfpool`
 * when dynamically allocated HTTP/WebSocket RPC ports collide during rapid
 * sequential `Surfnet.startWithConfig` / `stop` cycles.
 */
export function isTransientPortBindError(error: unknown): boolean {
	return collectErrorMessages(error).some((message) =>
		TRANSIENT_PORT_BIND_PATTERNS.some((pattern) => pattern.test(message))
	);
}

/**
 * Starts a Surfnet instance with bounded exponential backoff when transient
 * ephemeral-port `AddrInUse` collisions occur during RPC/WebSocket server bind.
 */
export async function startSurfnetWithRetry(
	config: SurfnetConfig,
	options: StartSurfnetRetryOptions = {},
): Promise<Surfnet> {
	const maxAttempts = options.maxAttempts ?? DEFAULT_SURFNET_START_ATTEMPTS;
	const baseDelayMs = options.baseDelayMs ?? DEFAULT_SURFNET_RETRY_DELAY_MS;
	const maxDelayMs = options.maxDelayMs ?? MAX_SURFNET_RETRY_DELAY_MS;
	const start = options.start ??
		((cfg: SurfnetConfig) => Surfnet.startWithConfig(cfg));
	const sleep = options.sleep ?? (async (ms: number) => {
		await delay(ms);
	});

	if (!Number.isInteger(maxAttempts) || maxAttempts < 1) {
		throw new RangeError(
			`maxAttempts must be a positive integer, got ${maxAttempts}`,
		);
	}

	for (let attempt = 1; attempt <= maxAttempts; attempt += 1) {
		try {
			return start(config);
		} catch (error) {
			if (!isTransientPortBindError(error) || attempt === maxAttempts) {
				throw error;
			}
			const backoffMs = Math.min(
				maxDelayMs,
				baseDelayMs * (2 ** (attempt - 1)),
			);
			await sleep(backoffMs);
		}
	}

	/* c8 ignore next */
	throw new Error("unreachable");
}
