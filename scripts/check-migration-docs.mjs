#!/usr/bin/env node
// Parity check between the two migration documentation pages.
//
// `docs/src/migrations/flow-interactive.html` restates the migration system
// in prose that must track `docs/src/migrations/flow.md` and the shipped
// implementation. This script asserts the shared facts so either page
// drifting fails the docs gate with a readable message.

import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(
	path.dirname(fileURLToPath(import.meta.url)),
	"..",
);
const flow = readFileSync(
	path.join(root, "docs/src/migrations/flow.md"),
	"utf8",
);
const interactive = readFileSync(
	path.join(root, "docs/src/migrations/flow-interactive.html"),
	"utf8",
);

// Canonical implementation facts. Update these together with the code and
// both pages; a mismatch means the docs are behind the implementation.
const CANONICAL_FACTS = [
	{
		name: "supported migration version widths",
		fragments: ["u8", "u16", "u32"],
	},
	{
		name: "clients with migration envelope enforcement",
		fragments: ["TypeScript", "Dart", "Rust"],
	},
	{
		name: "reserved Migrate instruction discriminator width route",
		fragments: ["0xff", "MigrateContext", "max_steps", "maxSteps"],
	},
	{
		name: "inline migration step bound and chunked execution",
		fragments: [
			"MAX_INLINE_STEPS",
			"invoke_chunked",
			"PartiallyMigrated",
		],
	},
	{
		name: "lamports per byte rent figure",
		fragments: ["6,960"],
	},
	{
		name: "on-demand account migration executor",
		fragments: ["MigrateAccount"],
	},
	{
		name: "generated client needsMigration helpers",
		fragments: ["needsMigration", "getMigrateInstruction"],
	},
	{
		name: "read-only versioned account view",
		fragments: [
			"with_versioned_account",
			"try_from_bytes_versioned",
			"Versioned",
		],
	},
	{
		name: "compile-time synthesized automatic transitions",
		fragments: ["AutomaticMovePlan", "include_bytes!"],
	},
	{
		name: "typed manual transitions and workspace bound",
		fragments: [
			"CompactMigrationWriter",
			"ToPatch",
			"target_size",
			"MAX_MIGRATION_WORKSPACE",
		],
	},
	{
		name: "ABI 0.22 deduplicated publication ledger and release tooling",
		fragments: [
			"0.22",
			"processSha256",
			"processAccounts",
			"transitionSha256",
			"bufferAddress",
			"pina release",
			"pina abi layout",
			"pina migrations inspect",
			"pina migrations sync",
		],
	},
	{
		name: "capability handles in SweepAccounts example",
		fragments: [
			"WritableSignerAccount",
			"ReadonlyAccount",
			"WritableAccount",
		],
	},
];

// Stale claims that must never reappear on either page.
const FORBIDDEN_FRAGMENTS = [
	{
		name: "removed build.rs scaffolding",
		fragment: "rerun-if-changed=migrations/manifest.json",
	},
	{
		name: "false Address == [u8; 32] wire equivalence",
		fragment: "Address` as `[u8; 32]",
	},
	{
		name: "contradictory Migrate step-limit claim",
		fragment: "enforces the same step limit",
	},
	{
		name: "false manual field reordering claim",
		fragment: "reordering fields, or moving",
	},
	{
		name: "already-shipped cost preview listed as planned",
		fragment: "Planned follow-ups (ADR 0008)",
	},
];

const failures = [];
for (const fact of CANONICAL_FACTS) {
	for (
		const page of [
			["flow.md", flow],
			["flow-interactive.html", interactive],
		]
	) {
		const [name, source] = page;
		for (const fragment of fact.fragments) {
			if (!source.includes(fragment)) {
				failures.push(
					`${name} is missing the shared fact "${fact.name}" (expected text: ${fragment})`,
				);
			}
		}
	}
}

for (const forbidden of FORBIDDEN_FRAGMENTS) {
	for (
		const page of [
			["flow.md", flow],
			["flow-interactive.html", interactive],
		]
	) {
		const [name, source] = page;
		if (source.includes(forbidden.fragment)) {
			failures.push(
				`${name} contains forbidden stale text "${forbidden.name}" (${forbidden.fragment})`,
			);
		}
	}
}

// Cross-page consistency: both pages must describe the same version-width
// list. The flow page's encoding line and the interactive page's fact table
// must mention exactly the supported widths and nothing narrower or wider.
const widths = ["u64", "u32", "u16", "u8"];
const flowWidths = widths.filter((width) => flow.includes(width));
const interactiveWidths = widths.filter((width) => interactive.includes(width));
if (
	JSON.stringify(flowWidths) !== JSON.stringify(interactiveWidths)
) {
	failures.push(
		`version width mentions differ: flow.md lists [${
			flowWidths.join(", ")
		}] but flow-interactive.html lists [${interactiveWidths.join(", ")}]`,
	);
}

if (failures.length > 0) {
	console.error("migration docs parity check failed:");
	for (const failure of failures) {
		console.error(`  - ${failure}`);
	}
	process.exit(1);
}
console.log("migration docs parity check passed.");
