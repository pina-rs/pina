import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
	existsSync,
	mkdtempSync,
	readFileSync,
	rmSync,
	writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

const MAIN = "a".repeat(40);
const RELEASE = "b".repeat(40);
const UNMERGED = "c".repeat(40);

/** Run the actual checkout-free workflow scripts with only GitHub's API replaced. */
function runStep(
	workflow: string,
	step: string,
	env: NodeJS.ProcessEnv = {},
) {
	const source = readFileSync(
		new URL(`../workflows/${workflow}.yml`, import.meta.url),
		"utf8",
	);
	const section = source.split(`- name: ${step}\n`)[1];
	assert.ok(section, `Missing workflow step: ${step}`);
	const script = section.match(/run: \|\n((?: {10}.*\n|\n)+)/)?.[1];
	assert.ok(script, `Missing shell script: ${step}`);
	const root = mkdtempSync(join(tmpdir(), "pina-workflow-provenance-"));
	const api = `#!${process.execPath}
import { appendFileSync } from "node:fs";
const endpoint = process.argv[3];
appendFileSync(process.env.API_LOG, endpoint + "\\n");
if (process.env.API_FAILURE === "true") process.exit(1);
if (endpoint.endsWith("/branches/main")) {
  if (process.env.UNPROTECTED !== "true") console.log(process.env.MAIN_SHA);
} else if (endpoint.includes("/compare/")) {
  const [base, head] = endpoint.split("/compare/")[1].split("...");
  if (head !== process.env.MAIN_SHA) throw new Error("Comparison must pin main");
  console.log(base === head ? "identical" : base === "${RELEASE}" ? "ahead" : process.env.UNMERGED_STATUS || "behind");
} else if (endpoint.includes("/commits/")) {
  const ref = endpoint.split("/commits/")[1];
  if (ref === "refs/tags/v1.0.0" && process.env.MISSING_TAG === "true") process.exit(1);
  console.log(JSON.stringify({ sha: ref === "refs/tags/v1.0.0" ? process.env.TAG_SHA : process.env.REQUESTED_SHA }));
} else {
  throw new Error("Unexpected API request: " + endpoint);
}
`;

	try {
		writeFileSync(join(root, "gh"), api, { mode: 0o755 });
		writeFileSync(join(root, "output"), "");
		writeFileSync(join(root, "calls"), "");
		const result = spawnSync("bash", [
			"-euo",
			"pipefail",
			"-c",
			script.replace(/^ {10}/gm, ""),
		], {
			encoding: "utf8",
			env: {
				...process.env,
				PATH: `${root}:${process.env.PATH}`,
				GITHUB_REPOSITORY: "pina-rs/pina",
				GITHUB_SERVER_URL: "https://github.com",
				GITHUB_RUN_ID: "123",
				GITHUB_RUN_ATTEMPT: "2",
				GITHUB_EVENT_NAME: "workflow_dispatch",
				GITHUB_REPOSITORY_ID: "123456",
				GITHUB_REPOSITORY_OWNER_ID: "654321",
				GITHUB_REF: "refs/heads/main",
				GITHUB_SHA: MAIN,
				WORKFLOW_SHA: MAIN,
				WORKFLOW_REF:
					"pina-rs/pina/.github/workflows/release-pr.yml@refs/heads/main",
				MAIN_SHA: MAIN,
				APPROVED_MAIN_SHA: MAIN,
				RELEASE_TAG: "v1.0.0",
				DRY_RUN: "false",
				TAG_SHA: RELEASE,
				REQUESTED_SHA: RELEASE,
				REQUESTED_REF: RELEASE,
				...env,
				RUNNER_TEMP: root,
				GITHUB_OUTPUT: join(root, "output"),
				API_LOG: join(root, "calls"),
			},
		});

		return {
			...result,
			output: readFileSync(join(root, "output"), "utf8"),
			calls: readFileSync(join(root, "calls"), "utf8"),
			predicate: existsSync(join(root, "release-provenance.json"))
				? readFileSync(join(root, "release-provenance.json"), "utf8")
				: undefined,
		};
	} finally {
		rmSync(root, { recursive: true, force: true });
	}
}

/** Authorize the workflow and event independently before any checkout. */
function authorize(env: NodeJS.ProcessEnv = {}) {
	return runStep(
		"authorize-main",
		"authorize workflow and event revisions",
		env,
	);
}

test("authorizes main and propagates its immutable SHA", () => {
	const result = authorize();
	assert.equal(result.status, 0, result.stderr);
	assert.equal(result.output, `sha=${MAIN}\nmain_sha=${MAIN}\n`);
});

test("rejects a manual branch or tag dispatch before making API requests", () => {
	for (const ref of ["refs/heads/unmerged", "refs/tags/v1.0.0"]) {
		const result = authorize({ GITHUB_REF: ref });
		assert.equal(result.status, 1, result.stderr);
		assert.equal(result.calls, "");
		assert.equal(result.output, "");
	}
});

test("accepts release tags already merged into main, even after main advances", () => {
	for (const event of ["release", "push"]) {
		const result = authorize({
			GITHUB_EVENT_NAME: event,
			GITHUB_REF: "refs/tags/v1.0.0",
			GITHUB_SHA: RELEASE,
			WORKFLOW_SHA: RELEASE,
			WORKFLOW_REF:
				"pina-rs/pina/.github/workflows/publish.yml@refs/tags/v1.0.0",
		});
		assert.equal(result.status, 0, result.stderr);
		assert.equal(result.output, `sha=${RELEASE}\nmain_sha=${MAIN}\n`);
	}
});

test("rejects unmerged and diverged workflow or checkout revisions", () => {
	for (const field of ["GITHUB_SHA", "WORKFLOW_SHA"]) {
		for (const status of ["behind", "diverged", "unknown"]) {
			const result = authorize({ [field]: UNMERGED, UNMERGED_STATUS: status });
			assert.equal(result.status, 1, result.stderr);
			assert.equal(result.output, "");
		}
	}
});

test("fails closed on API errors, unprotected main, invalid SHAs, or unrelated workflows", () => {
	for (
		const env of [
			{ API_FAILURE: "true" },
			{ UNPROTECTED: "true" },
			{ GITHUB_SHA: "main" },
			{ WORKFLOW_SHA: "bad\nsha" },
			{ MAIN_SHA: "" },
			{ GITHUB_REPOSITORY: "other/repository" },
			{
				WORKFLOW_REF:
					"other/repository/.github/workflows/publish.yml@refs/heads/main",
			},
			{ GITHUB_EVENT_NAME: "pull_request" },
		]
	) {
		const result = authorize(env);
		assert.equal(result.status, 1, result.stderr);
		assert.equal(result.output, "");
	}
});

test("publishing requires a tagged commit already merged into main", () => {
	for (const sha of [MAIN, RELEASE, UNMERGED]) {
		const result = runStep(
			"publish",
			"resolve tag and checkout ref to one commit",
			{
				TAG_SHA: sha,
				REQUESTED_SHA: sha,
			},
		);
		assert.equal(result.status, sha === UNMERGED ? 1 : 0, result.stderr);
		assert.equal(result.output, sha === UNMERGED ? "" : `sha=${sha}\n`);
	}
});

test("publishing rejects a mismatching tag and cannot bypass ancestry on API failure", () => {
	for (
		const env of [{ TAG_SHA: MAIN }, { API_FAILURE: "true" }, {
			MISSING_TAG: "true",
		}]
	) {
		const result = runStep(
			"publish",
			"resolve tag and checkout ref to one commit",
			env,
		);
		assert.equal(result.status, 1, result.stderr);
		assert.equal(result.output, "");
	}
});

test("pre-tag previews can resolve unmerged commits without authorizing a real publish", () => {
	const result = runStep(
		"publish",
		"resolve tag and checkout ref to one commit",
		{
			DRY_RUN: "true",
			MISSING_TAG: "true",
			REQUESTED_SHA: UNMERGED,
		},
	);
	assert.equal(result.status, 0, result.stderr);
	assert.equal(result.output, `sha=${UNMERGED}\n`);
	assert.doesNotMatch(result.calls, /\/compare\//);
});

test("provenance identifies the release source separately from the workflow commit", () => {
	for (const event of ["workflow_dispatch", "push"]) {
		const runnerEnvironment = event === "push"
			? "self-hosted"
			: "github-hosted";
		const ref = event === "push" ? "refs/tags/v1.0.0" : "refs/heads/main";
		const workflowSha = event === "push" ? RELEASE : MAIN;
		const workflowRef = `pina-rs/pina/.github/workflows/publish.yml@${ref}`;
		const inputs = event === "push" ? null : {
			tag: "v1.0.0",
			checkout_ref: 'release/"quoted"',
		};
		const result = runStep("publish", "record release source provenance", {
			GITHUB_EVENT_NAME: event,
			GITHUB_REF: ref,
			WORKFLOW_REF: workflowRef,
			WORKFLOW_SHA: workflowSha,
			SOURCE_SHA: RELEASE,
			DISPATCH_INPUTS: JSON.stringify(inputs),
			RUNNER_ENVIRONMENT: runnerEnvironment,
		});
		assert.equal(result.status, 0, result.stderr);
		assert.ok(result.predicate);
		const predicate: unknown = JSON.parse(result.predicate);
		assert.deepEqual(predicate, {
			buildDefinition: {
				buildType: "https://actions.github.io/buildtypes/workflow/v1",
				externalParameters: {
					workflow: {
						repository: "https://github.com/pina-rs/pina",
						ref,
						path: ".github/workflows/publish.yml",
					},
					...(inputs === null ? {} : { inputs }),
				},
				internalParameters: {
					github: {
						event_name: event,
						repository_id: "123456",
						repository_owner_id: "654321",
						runner_environment: runnerEnvironment,
					},
				},
				resolvedDependencies: [{
					name: "workflow",
					uri: `git+https://github.com/pina-rs/pina@${ref}`,
					digest: { gitCommit: workflowSha },
				}, {
					name: "release-source",
					uri: "git+https://github.com/pina-rs/pina@refs/tags/v1.0.0",
					digest: { gitCommit: RELEASE },
				}],
			},
			runDetails: {
				builder: { id: `https://github.com/${workflowRef}` },
				metadata: {
					invocationId:
						"https://github.com/pina-rs/pina/actions/runs/123/attempts/2",
				},
			},
		});
	}
});

test("builders have only read access and all entry points depend on authorization", () => {
	const publish = readFileSync(
		new URL("../workflows/publish.yml", import.meta.url),
		"utf8",
	);
	const preview = publish.split("  preview_assets:\n")[1]?.split(
		"  upload_assets:\n",
	)[0];
	assert.ok(preview);
	assert.match(preview, /cache-mode: read/);
	assert.match(preview, /permissions:\n {6}contents: read\n {4}uses:/);
	assert.match(
		preview,
		/sha: \$\{\{ needs\.resolve_revision\.outputs\.sha \}\}/,
	);
	const builder = readFileSync(
		new URL("../workflows/build-release.yml", import.meta.url),
		"utf8",
	);
	assert.match(
		builder,
		/^permissions:\n {2}contents: read\n/m,
		"The builder must cap the caller's token at read access",
	);
	assert.doesNotMatch(
		builder,
		/contents: write|id-token: write|gh release upload/,
	);
	assert.match(builder, /ref: \$\{\{ inputs\.sha \}\}/);
	assert.match(builder, /dry-run: true/);
	assert.match(
		publish,
		/predicate-path: \$\{\{ runner\.temp \}\}\/release-provenance\.json/,
	);

	for (const workflow of ["release-pr", "docs-pages"]) {
		const source = readFileSync(
			new URL(`../workflows/${workflow}.yml`, import.meta.url),
			"utf8",
		);
		assert.match(
			source,
			/authorize:\n {4}uses: \$\/\.github\/workflows\/authorize-main\.yml/,
		);
		const checkouts = source.matchAll(
			/uses: actions\/checkout@[^\n]+\n {8}with:\n([^]*?)(?=\n\n)/g,
		);
		let count = 0;

		for (const checkout of checkouts) {
			assert.match(
				checkout[1] ?? "",
				/ref: \$\{\{ needs\.authorize\.outputs\.sha \}\}/,
			);
			count += 1;
		}

		assert.equal(count, workflow === "release-pr" ? 2 : 1);
	}
});

test("release dispatches start as the release-token actor", () => {
	const source = readFileSync(
		new URL("../workflows/release-pr.yml", import.meta.url),
		"utf8",
	);

	// A workflow_dispatch made with the job token starts as `startup_failure`
	// under the github-actions bot actor, so every publish dispatch must bind
	// the release token instead.
	for (
		const step of [
			"dispatch publish dry run",
			"dispatch publish dry run for the release tree",
			"dispatch release publishing",
		]
	) {
		const section = source
			.split(`- name: ${step}\n`)[1]
			?.split("\n      - name: ")[0];
		assert.ok(section, `Missing workflow step: ${step}`);
		assert.match(
			section,
			/GH_TOKEN: \$\{\{ secrets\.RELEASE_TOKEN \}\}/,
			`${step} must dispatch as the release token`,
		);
		assert.doesNotMatch(
			section,
			/GH_TOKEN: \$\{\{ secrets\.GITHUB_TOKEN \}\}/,
			`${step} must not dispatch as the job token`,
		);
	}
});

const REPO_ROOT = new URL("../..", import.meta.url);
const WORKFLOW_ID = 334927128;
const DRY_RUN_ID = "47380694045";
const RELEASE_TAG = "v0.26.0";
const BUILD_TARGETS = Array.from(
	readFileSync(
		new URL("../workflows/build-release.yml", import.meta.url),
		"utf8",
	)
		.matchAll(/^[ \t]*- target: (\S+)$/gm),
	(match) => match[1],
);

type ReleasePrStepOptions = {
	env?: NodeJS.ProcessEnv;
	workflowJson?: unknown;
	runJson?: unknown;
	jobPages?: Array<{ jobs: Array<Record<string, unknown>> }>;
	releaseRecordJson?: unknown;
	monochangeExitCode?: number;
	monochangeStderr?: string;
	gitAncestors?: string[];
	gitLogSubject?: string;
	gitLogBody?: string;
	compareStatusByBase?: Record<string, string>;
};

function makeReleaseRecord(
	overrides: Partial<{
		resolved_commit: string;
		record_commit: string;
		distance: number;
		release_targets: Array<{ tag: boolean; tag_name: string }>;
	}> = {},
) {
	return {
		resolved_commit: overrides.resolved_commit ?? RELEASE,
		record_commit: overrides.record_commit ?? RELEASE,
		distance: overrides.distance ?? 0,
		record: {
			release_targets: overrides.release_targets ?? [
				{ tag: true, tag_name: "abi/v0.21.1" },
				{ tag: true, tag_name: RELEASE_TAG },
			],
		},
	};
}

function makeWorkflowMetadata(overrides: Record<string, unknown> = {}) {
	return {
		id: WORKFLOW_ID,
		name: "publish",
		path: ".github/workflows/publish.yml",
		state: "active",
		...overrides,
	};
}

function makeDryRunMetadata(overrides: Record<string, unknown> = {}) {
	const title = `publish ${RELEASE_TAG} @ ${RELEASE} (dry-run=true)`;
	const headSha = typeof overrides.head_sha === "string"
		? overrides.head_sha
		: MAIN;
	return {
		id: Number(DRY_RUN_ID),
		workflow_id: WORKFLOW_ID,
		path: ".github/workflows/publish.yml",
		name: title,
		display_title: title,
		event: "workflow_dispatch",
		head_branch: "main",
		head_sha: headSha,
		status: "completed",
		conclusion: "success",
		run_attempt: 1,
		repository: { full_name: "pina-rs/pina" },
		head_repository: { full_name: "pina-rs/pina" },
		referenced_workflows: [
			{
				path: `pina-rs/pina/.github/workflows/build-release.yml@${headSha}`,
				ref: "refs/heads/main",
				sha: headSha,
			},
			{
				path: `pina-rs/pina/.github/workflows/authorize-main.yml@${headSha}`,
				ref: "refs/heads/main",
				sha: headSha,
			},
		],
		...overrides,
	};
}

function makeDryRunJobs(
	options: { attempt?: number; headSha?: string } = {},
): Array<Record<string, unknown>> {
	const attempt = options.attempt ?? 1;
	const headSha = options.headSha ?? MAIN;
	const succeeded = (name: string) => ({
		name,
		status: "completed",
		conclusion: "success",
		run_attempt: attempt,
		head_sha: headSha,
	});
	const skipped = (name: string) => ({
		name,
		status: "completed",
		conclusion: "skipped",
		run_attempt: attempt,
		head_sha: headSha,
	});

	return [
		succeeded("authorize / authorize"),
		succeeded("resolve release revision"),
		...BUILD_TARGETS.map((target) =>
			succeeded(`preview_assets / build ${target}`)
		),
		skipped("upload_assets"),
		skipped("attest release assets"),
		skipped("publish packages and release"),
	];
}

/** Run an actual shell step from release-pr.yml with mocked gh, git, and monochange. */
function runReleasePrStep(
	step: string,
	options: ReleasePrStepOptions = {},
) {
	const source = readFileSync(
		new URL("../workflows/release-pr.yml", import.meta.url),
		"utf8",
	);
	const section = source.split(`- name: ${step}\n`)[1];
	assert.ok(section, `Missing workflow step: ${step}`);
	const script = section.match(/run: \|\n((?: {10}.*\n|\n)+)/)?.[1];
	assert.ok(script, `Missing shell script: ${step}`);

	const root = mkdtempSync(join(tmpdir(), "pina-release-pr-step-"));
	const fixturesDir = join(root, "fixtures");
	const writeFixture = (name: string, value: unknown) => {
		const filePath = join(root, name);
		writeFileSync(filePath, JSON.stringify(value));
		return filePath;
	};

	const workflowFixture = writeFixture(
		"workflow.json",
		options.workflowJson ?? makeWorkflowMetadata(),
	);
	const runFixture = writeFixture(
		"run.json",
		options.runJson ?? makeDryRunMetadata(),
	);
	const jobPagesFixture = writeFixture(
		"job-pages.json",
		options.jobPages ?? [{ jobs: makeDryRunJobs() }],
	);
	const releaseRecordFixture = writeFixture(
		"release-record.json",
		options.releaseRecordJson ?? makeReleaseRecord(),
	);
	const compareStatusFixture = writeFixture(
		"compare-status.json",
		options.compareStatusByBase ?? {},
	);
	const gitAncestorsFixture = writeFixture(
		"git-ancestors.json",
		options.gitAncestors ?? [MAIN, RELEASE],
	);

	const mockGh = `#!${process.execPath}
import { appendFileSync, readFileSync } from "node:fs";
const args = process.argv.slice(2);
if (args[0] !== "api") {
  throw new Error("Unexpected gh command: " + args.join(" "));
}
let endpoint = "";
let jqExpr = "";
for (let i = 1; i < args.length; i += 1) {
  const arg = args[i];
  if (arg === "--paginate") continue;
  if (arg === "--jq") {
    jqExpr = args[i + 1] ?? "";
    i += 1;
    continue;
  }
  if (!arg.startsWith("-") && !endpoint) {
    endpoint = arg;
  }
}
appendFileSync(process.env.API_LOG, endpoint + "\\n");
if (process.env.API_FAILURE === "true") process.exit(1);

if (endpoint.includes("/compare/")) {
  const [base, head] = endpoint.split("/compare/")[1].split("...");
  if (head !== process.env.APPROVED_MAIN_SHA) {
    throw new Error("Comparison must pin APPROVED_MAIN_SHA");
  }
  const overrides = JSON.parse(readFileSync(process.env.COMPARE_STATUS_FIXTURE, "utf8"));
  const status = overrides[base]
    ?? (base === head ? "identical" : base === "${RELEASE}" ? "ahead" : process.env.UNMERGED_STATUS || "behind");
  console.log(jqExpr === ".status" ? status : JSON.stringify({ status }));
} else if (endpoint === "repos/pina-rs/pina/actions/workflows/publish.yml") {
  console.log(readFileSync(process.env.WORKFLOW_FIXTURE, "utf8"));
} else if (/^repos\\/pina-rs\\/pina\\/actions\\/runs\\/[0-9]+$/.test(endpoint)) {
  console.log(readFileSync(process.env.RUN_FIXTURE, "utf8"));
} else if (/^repos\\/pina-rs\\/pina\\/actions\\/runs\\/[0-9]+\\/attempts\\/[0-9]+\\/jobs(\\?.*)?$/.test(endpoint)) {
  const pages = JSON.parse(readFileSync(process.env.JOB_PAGES_FIXTURE, "utf8"));
  if (jqExpr === ".jobs[]") {
    for (const page of pages) {
      for (const job of page.jobs ?? []) {
        console.log(JSON.stringify(job));
      }
    }
  } else {
    console.log(JSON.stringify(pages[0] ?? { jobs: [] }));
  }
} else {
  throw new Error("Unexpected API request: " + endpoint);
}
`;

	const mockGit = `#!${process.execPath}
import { readFileSync } from "node:fs";
const args = process.argv.slice(2);
if (args[0] === "merge-base" && args[1] === "--is-ancestor") {
  const [ancestor, descendant] = [args[2], args[3]];
  const allowed = JSON.parse(readFileSync(process.env.GIT_ANCESTORS_FIXTURE, "utf8"));
  if (descendant === process.env.APPROVED_MAIN_SHA && allowed.includes(ancestor)) {
    process.exit(0);
  }
  process.exit(1);
}
if (args[0] === "log" && args[1] === "-1") {
  if (args[2] === "--pretty=%s") {
    console.log(process.env.GIT_LOG_SUBJECT ?? "feat: normal commit");
    process.exit(0);
  }
  if (args[2] === "--pretty=%B") {
    console.log(process.env.GIT_LOG_BODY ?? "feat: normal commit");
    process.exit(0);
  }
}
throw new Error("Unexpected git command: " + args.join(" "));
`;

	const mockMonochange = `#!${process.execPath}
import { readFileSync } from "node:fs";
const exitCode = Number(process.env.MONOCHANGE_EXIT_CODE ?? "0");
if (exitCode !== 0) {
  if (process.env.MONOCHANGE_STDERR) {
    process.stderr.write(process.env.MONOCHANGE_STDERR + "\\n");
  }
  process.exit(exitCode);
}
process.stdout.write(readFileSync(process.env.RELEASE_RECORD_FIXTURE, "utf8"));
`;

	try {
		writeFileSync(join(root, "gh"), mockGh, { mode: 0o755 });
		writeFileSync(join(root, "git"), mockGit, { mode: 0o755 });
		writeFileSync(join(root, "monochange"), mockMonochange, { mode: 0o755 });
		writeFileSync(join(root, "output"), "");
		writeFileSync(join(root, "calls"), "");

		const result = spawnSync("bash", [
			"-euo",
			"pipefail",
			"-c",
			script.replace(/^ {10}/gm, ""),
		], {
			cwd: REPO_ROOT,
			encoding: "utf8",
			env: {
				...process.env,
				PATH: `${root}:${process.env.PATH}`,
				GITHUB_REPOSITORY: "pina-rs/pina",
				EVENT_NAME: "workflow_dispatch",
				AUTHORIZED_SHA: MAIN,
				APPROVED_MAIN_SHA: MAIN,
				INPUT_RELEASE_SHA: "",
				INPUT_DRY_RUN_ID: "",
				RELEASE_SHA: RELEASE,
				RELEASE_TAG,
				DRY_RUN_ID,
				...options.env,
				RUNNER_TEMP: fixturesDir,
				GITHUB_OUTPUT: join(root, "output"),
				API_LOG: join(root, "calls"),
				WORKFLOW_FIXTURE: workflowFixture,
				RUN_FIXTURE: runFixture,
				JOB_PAGES_FIXTURE: jobPagesFixture,
				RELEASE_RECORD_FIXTURE: releaseRecordFixture,
				COMPARE_STATUS_FIXTURE: compareStatusFixture,
				GIT_ANCESTORS_FIXTURE: gitAncestorsFixture,
				GIT_LOG_SUBJECT: options.gitLogSubject ?? "feat: normal commit",
				GIT_LOG_BODY: options.gitLogBody ?? "feat: normal commit",
				MONOCHANGE_EXIT_CODE: String(options.monochangeExitCode ?? 0),
				MONOCHANGE_STDERR: options.monochangeStderr ?? "",
			},
		});

		return {
			...result,
			output: readFileSync(join(root, "output"), "utf8"),
			calls: readFileSync(join(root, "calls"), "utf8"),
		};
	} finally {
		rmSync(root, { recursive: true, force: true });
	}
}

test("build-release matrix exposes all 9 release targets and release-pr avoids shell input interpolation", () => {
	assert.equal(BUILD_TARGETS.length, 9);
	const source = readFileSync(
		new URL("../workflows/release-pr.yml", import.meta.url),
		"utf8",
	);
	for (const match of source.matchAll(/run: \|\n((?: {10}.*\n|\n)+)/g)) {
		assert.doesNotMatch(
			match[1] ?? "",
			/\$\{\{\s*inputs\./,
			"workflow_dispatch inputs must be bound via env, never interpolated into run blocks",
		);
	}
});

test("detect current release commit resumes an ancestor release commit on protected main", () => {
	const result = runReleasePrStep("detect current release commit", {
		env: {
			EVENT_NAME: "workflow_dispatch",
			AUTHORIZED_SHA: MAIN,
			APPROVED_MAIN_SHA: MAIN,
			INPUT_RELEASE_SHA: RELEASE,
			INPUT_DRY_RUN_ID: DRY_RUN_ID,
		},
		releaseRecordJson: makeReleaseRecord({
			resolved_commit: RELEASE,
			record_commit: RELEASE,
			distance: 0,
		}),
	});
	assert.equal(result.status, 0, result.stderr);
	assert.equal(
		result.output,
		`is_release_commit=true\nrelease_sha=${RELEASE}\n`,
	);
	assert.match(result.calls, new RegExp(`/compare/${RELEASE}\\.\\.\\.${MAIN}`));
});

test("detect current release commit preserves normal push behavior and fails closed on unreadable release commits", () => {
	const nonRelease = runReleasePrStep("detect current release commit", {
		env: {
			EVENT_NAME: "push",
			AUTHORIZED_SHA: MAIN,
			APPROVED_MAIN_SHA: MAIN,
		},
		releaseRecordJson: makeReleaseRecord({
			resolved_commit: MAIN,
			record_commit: RELEASE,
			distance: 1,
		}),
	});
	assert.equal(nonRelease.status, 0, nonRelease.stderr);
	assert.equal(nonRelease.output, "is_release_commit=false\nrelease_sha=\n");

	const exactHead = runReleasePrStep("detect current release commit", {
		env: {
			EVENT_NAME: "push",
			AUTHORIZED_SHA: MAIN,
			APPROVED_MAIN_SHA: MAIN,
		},
		releaseRecordJson: makeReleaseRecord({
			resolved_commit: MAIN,
			record_commit: MAIN,
			distance: 0,
		}),
	});
	assert.equal(exactHead.status, 0, exactHead.stderr);
	assert.equal(
		exactHead.output,
		`is_release_commit=true\nrelease_sha=${MAIN}\n`,
	);

	const brokenRelease = runReleasePrStep("detect current release commit", {
		env: {
			EVENT_NAME: "push",
			AUTHORIZED_SHA: MAIN,
			APPROVED_MAIN_SHA: MAIN,
		},
		monochangeExitCode: 1,
		monochangeStderr: "malformed record",
		gitLogSubject: "chore(release): prepare release",
		gitLogBody: "<!-- monochange:release-record:start -->",
	});
	assert.equal(brokenRelease.status, 1, brokenRelease.stderr);
	assert.equal(brokenRelease.output, "");
});

test("detect current release commit rejects unmerged, invalid, non-release, or non-dispatch resume inputs", () => {
	const cases: Array<[string, ReleasePrStepOptions]> = [
		[
			"unmerged release_sha (behind)",
			{
				env: { INPUT_RELEASE_SHA: UNMERGED, UNMERGED_STATUS: "behind" },
				releaseRecordJson: makeReleaseRecord({
					resolved_commit: UNMERGED,
					record_commit: UNMERGED,
				}),
			},
		],
		[
			"unmerged release_sha (diverged)",
			{
				env: { INPUT_RELEASE_SHA: UNMERGED, UNMERGED_STATUS: "diverged" },
				releaseRecordJson: makeReleaseRecord({
					resolved_commit: UNMERGED,
					record_commit: UNMERGED,
				}),
			},
		],
		[
			"release_sha failing local git ancestor check",
			{
				env: { INPUT_RELEASE_SHA: RELEASE },
				gitAncestors: [MAIN],
			},
		],
		[
			"invalid release_sha format",
			{ env: { INPUT_RELEASE_SHA: "HEAD" } },
		],
		[
			"uppercase release_sha",
			{ env: { INPUT_RELEASE_SHA: "B".repeat(40) } },
		],
		[
			"non-positive dry_run_id",
			{ env: { INPUT_DRY_RUN_ID: "0" } },
		],
		[
			"non-numeric dry_run_id",
			{ env: { INPUT_DRY_RUN_ID: "47380694045abc" } },
		],
		[
			"release_sha on push event",
			{ env: { EVENT_NAME: "push", INPUT_RELEASE_SHA: RELEASE } },
		],
		[
			"dry_run_id on push event",
			{ env: { EVENT_NAME: "push", INPUT_DRY_RUN_ID: DRY_RUN_ID } },
		],
		[
			"release_sha pointing to non-release commit (distance > 0)",
			{
				env: { INPUT_RELEASE_SHA: RELEASE },
				releaseRecordJson: makeReleaseRecord({
					resolved_commit: RELEASE,
					record_commit: "d".repeat(40),
					distance: 2,
				}),
			},
		],
		[
			"release_sha with no taggable targets",
			{
				env: { INPUT_RELEASE_SHA: RELEASE },
				releaseRecordJson: makeReleaseRecord({
					resolved_commit: RELEASE,
					record_commit: RELEASE,
					distance: 0,
					release_targets: [{ tag: false, tag_name: RELEASE_TAG }],
				}),
			},
		],
		[
			"dry_run_id on non-release HEAD commit",
			{
				env: { INPUT_DRY_RUN_ID: DRY_RUN_ID },
				releaseRecordJson: makeReleaseRecord({
					resolved_commit: MAIN,
					record_commit: RELEASE,
					distance: 1,
				}),
			},
		],
		[
			"dry_run_id when monochange cannot read release record",
			{
				env: { INPUT_DRY_RUN_ID: DRY_RUN_ID },
				monochangeExitCode: 1,
				monochangeStderr: "no release record found",
			},
		],
		[
			"invalid AUTHORIZED_SHA",
			{ env: { AUTHORIZED_SHA: "main" } },
		],
	];

	for (const [label, opts] of cases) {
		const result = runReleasePrStep("detect current release commit", opts);
		assert.equal(result.status, 1, `expected failure for ${label}`);
		assert.equal(result.output, "", `expected empty output for ${label}`);
	}
});

test("verify release commit validates ancestry, exact record, and primary v* tag", () => {
	const valid = runReleasePrStep("verify release commit", {
		env: { RELEASE_SHA: RELEASE, APPROVED_MAIN_SHA: MAIN },
		releaseRecordJson: makeReleaseRecord({
			resolved_commit: RELEASE,
			record_commit: RELEASE,
			distance: 0,
		}),
	});
	assert.equal(valid.status, 0, valid.stderr);
	assert.equal(valid.output, `sha=${RELEASE}\ntag=${RELEASE_TAG}\n`);

	const invalidCases: Array<[string, ReleasePrStepOptions]> = [
		["invalid SHA", { env: { RELEASE_SHA: "not-a-sha" } }],
		["unmerged SHA", { env: { RELEASE_SHA: UNMERGED } }],
		["local git non-ancestor", { gitAncestors: [MAIN] }],
		[
			"distance > 0",
			{ releaseRecordJson: makeReleaseRecord({ distance: 1 }) },
		],
		[
			"mismatched record_commit",
			{ releaseRecordJson: makeReleaseRecord({ record_commit: MAIN }) },
		],
		[
			"only abi/v* target without v* tag",
			{
				releaseRecordJson: makeReleaseRecord({
					release_targets: [{ tag: true, tag_name: "abi/v0.21.1" }],
				}),
			},
		],
	];

	for (const [label, opts] of invalidCases) {
		const result = runReleasePrStep("verify release commit", opts);
		assert.equal(result.status, 1, `expected failure for ${label}`);
		assert.equal(result.output, "", `expected empty output for ${label}`);
	}
});

test("verify existing publish dry run accepts valid completed runs on attempt 1 and rerun attempt 2", () => {
	for (const attempt of [1, 2]) {
		const jobs = makeDryRunJobs({ attempt, headSha: RELEASE });
		const mid = Math.floor(jobs.length / 2);
		const result = runReleasePrStep("verify existing publish dry run", {
			runJson: makeDryRunMetadata({
				head_sha: RELEASE,
				run_attempt: attempt,
			}),
			jobPages: [
				{ jobs: jobs.slice(0, mid) },
				{ jobs: jobs.slice(mid) },
			],
		});
		assert.equal(
			result.status,
			0,
			`expected attempt ${attempt} to pass: ${result.stderr}`,
		);
		assert.match(
			result.stdout,
			new RegExp(
				`Verified completed publish dry run ${DRY_RUN_ID} \\(attempt ${attempt}\\)`,
			),
		);
	}
});

test("verify existing publish dry run fails closed on workflow, provenance, title, status, matrix, and privilege violations", () => {
	const cases: Array<[string, ReleasePrStepOptions]> = [
		[
			"non-workflow_dispatch event",
			{ env: { EVENT_NAME: "push" } },
		],
		[
			"wrong workflow_id",
			{ runJson: makeDryRunMetadata({ workflow_id: 999999 }) },
		],
		[
			"inactive publish.yml workflow",
			{ workflowJson: makeWorkflowMetadata({ state: "disabled_manually" }) },
		],
		[
			"wrong workflow path on workflow metadata",
			{
				workflowJson: makeWorkflowMetadata({
					path: ".github/workflows/other.yml",
				}),
			},
		],
		[
			"wrong workflow path on run",
			{ runJson: makeDryRunMetadata({ path: ".github/workflows/other.yml" }) },
		],
		[
			"fork head_repository",
			{
				runJson: makeDryRunMetadata({
					head_repository: { full_name: "attacker/pina" },
				}),
			},
		],
		[
			"wrong repository",
			{
				runJson: makeDryRunMetadata({
					repository: { full_name: "attacker/pina" },
				}),
			},
		],
		[
			"non-main head_branch",
			{ runJson: makeDryRunMetadata({ head_branch: "release-branch" }) },
		],
		[
			"non-workflow_dispatch run event",
			{ runJson: makeDryRunMetadata({ event: "push" }) },
		],
		[
			"unmerged run_head_sha",
			{
				runJson: makeDryRunMetadata({ head_sha: UNMERGED }),
				jobPages: [{ jobs: makeDryRunJobs({ headSha: UNMERGED }) }],
			},
		],
		[
			"missing referenced_workflows",
			{ runJson: makeDryRunMetadata({ referenced_workflows: [] }) },
		],
		[
			"referenced_workflows with wrong ref",
			{
				runJson: makeDryRunMetadata({
					referenced_workflows: [
						{
							path: `pina-rs/pina/.github/workflows/build-release.yml@${MAIN}`,
							ref: "refs/heads/other",
							sha: MAIN,
						},
						{
							path: `pina-rs/pina/.github/workflows/authorize-main.yml@${MAIN}`,
							ref: "refs/heads/main",
							sha: MAIN,
						},
					],
				}),
			},
		],
		[
			"referenced_workflows with tampered sha",
			{
				runJson: makeDryRunMetadata({
					referenced_workflows: [
						{
							path:
								`pina-rs/pina/.github/workflows/build-release.yml@${UNMERGED}`,
							ref: "refs/heads/main",
							sha: UNMERGED,
						},
						{
							path: `pina-rs/pina/.github/workflows/authorize-main.yml@${MAIN}`,
							ref: "refs/heads/main",
							sha: MAIN,
						},
					],
				}),
			},
		],
		[
			"referenced_workflows missing authorize-main.yml",
			{
				runJson: makeDryRunMetadata({
					referenced_workflows: [
						{
							path: `pina-rs/pina/.github/workflows/build-release.yml@${MAIN}`,
							ref: "refs/heads/main",
							sha: MAIN,
						},
					],
				}),
			},
		],
		[
			"referenced_workflows missing build-release.yml",
			{
				runJson: makeDryRunMetadata({
					referenced_workflows: [
						{
							path: `pina-rs/pina/.github/workflows/authorize-main.yml@${MAIN}`,
							ref: "refs/heads/main",
							sha: MAIN,
						},
					],
				}),
			},
		],
		[
			"referenced_workflows containing external repository workflow",
			{
				runJson: makeDryRunMetadata({
					referenced_workflows: [
						{
							path: `pina-rs/pina/.github/workflows/build-release.yml@${MAIN}`,
							ref: "refs/heads/main",
							sha: MAIN,
						},
						{
							path: `pina-rs/pina/.github/workflows/authorize-main.yml@${MAIN}`,
							ref: "refs/heads/main",
							sha: MAIN,
						},
						{
							path: `attacker/pina/.github/workflows/evil.yml@${MAIN}`,
							ref: "refs/heads/main",
							sha: MAIN,
						},
					],
				}),
			},
		],
		[
			"wrong display_title (wrong tag)",
			{
				runJson: makeDryRunMetadata({
					name: `publish v0.25.0 @ ${RELEASE} (dry-run=true)`,
					display_title: `publish v0.25.0 @ ${RELEASE} (dry-run=true)`,
				}),
			},
		],
		[
			"wrong display_title (wrong SHA)",
			{
				runJson: makeDryRunMetadata({
					name: `publish ${RELEASE_TAG} @ ${MAIN} (dry-run=true)`,
					display_title: `publish ${RELEASE_TAG} @ ${MAIN} (dry-run=true)`,
				}),
			},
		],
		[
			"wrong display_title (dry-run=false)",
			{
				runJson: makeDryRunMetadata({
					name: `publish ${RELEASE_TAG} @ ${RELEASE} (dry-run=false)`,
					display_title: `publish ${RELEASE_TAG} @ ${RELEASE} (dry-run=false)`,
				}),
			},
		],
		[
			"mismatched name vs display_title",
			{
				runJson: makeDryRunMetadata({
					name: "publish",
				}),
			},
		],
		[
			"incomplete run",
			{
				runJson: makeDryRunMetadata({
					status: "in_progress",
					conclusion: null,
				}),
			},
		],
		[
			"failed run",
			{ runJson: makeDryRunMetadata({ conclusion: "failure" }) },
		],
		[
			"cancelled run",
			{ runJson: makeDryRunMetadata({ conclusion: "cancelled" }) },
		],
		[
			"missing one target from the 9-target matrix",
			{
				jobPages: [{
					jobs: makeDryRunJobs().filter(
						(job) => job.name !== `preview_assets / build ${BUILD_TARGETS[0]}`,
					),
				}],
			},
		],
		[
			"cancelled target job",
			{
				jobPages: [{
					jobs: makeDryRunJobs().map((job) =>
						job.name === `preview_assets / build ${BUILD_TARGETS[0]}`
							? { ...job, conclusion: "cancelled" }
							: job
					),
				}],
			},
		],
		[
			"incomplete target job",
			{
				jobPages: [{
					jobs: makeDryRunJobs().map((job) =>
						job.name === `preview_assets / build ${BUILD_TARGETS[0]}`
							? { ...job, status: "in_progress" }
							: job
					),
				}],
			},
		],
		[
			"mismatched run_attempt on a job",
			{
				runJson: makeDryRunMetadata({ run_attempt: 2 }),
				jobPages: [{
					jobs: makeDryRunJobs({ attempt: 2 }).map((job, idx) =>
						idx === 0 ? { ...job, run_attempt: 1 } : job
					),
				}],
			},
		],
		[
			"mismatched head_sha on a job",
			{
				jobPages: [{
					jobs: makeDryRunJobs().map((job, idx) =>
						idx === 0 ? { ...job, head_sha: UNMERGED } : job
					),
				}],
			},
		],
		[
			"unexpected extra succeeded job",
			{
				jobPages: [{
					jobs: [
						...makeDryRunJobs(),
						{
							name: "unexpected job",
							status: "completed",
							conclusion: "success",
							run_attempt: 1,
							head_sha: MAIN,
						},
					],
				}],
			},
		],
		...[
			"upload_assets",
			"attest release assets",
			"publish packages and release",
		].map((privilegedJob): [string, ReleasePrStepOptions] => [
			`privileged job ${privilegedJob} not skipped`,
			{
				jobPages: [{
					jobs: makeDryRunJobs().map((job) =>
						job.name === privilegedJob ? { ...job, conclusion: "success" } : job
					),
				}],
			},
		]),
		[
			"API failure",
			{ env: { API_FAILURE: "true" } },
		],
	];

	for (const [label, opts] of cases) {
		const result = runReleasePrStep("verify existing publish dry run", opts);
		assert.equal(result.status, 1, `expected failure for ${label}`);
	}
});
