import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
	copyFileSync,
	existsSync,
	mkdirSync,
	mkdtempSync,
	readFileSync,
	rmSync,
	writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";

import { createManifest } from "../../scripts/release-assets.ts";

const MAIN = "a".repeat(40);
const RELEASE = "b".repeat(40);
const UNMERGED = "c".repeat(40);
const OLDER_RELEASE = "d".repeat(40);
const NEWER_MAIN = "e".repeat(40);
const NEWER_RELEASE = "f".repeat(40);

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
const RESOLVE_JOB_ID = 145207774219;
const RELEASE_TAG = "v0.26.0";
const ABI_TAG = "abi/v0.21.1";
const BUILD_TARGETS = Array.from(
	readFileSync(
		new URL("../workflows/build-release.yml", import.meta.url),
		"utf8",
	)
		.matchAll(/^[ \t]*- target: (\S+)$/gm),
	(match) => match[1],
);

type MockReleaseState =
	| { isDraft: boolean; assets: Array<Record<string, unknown>> }
	| "missing"
	| "error";

type GhCallRecord = {
	cmd: string;
	args?: string[];
	endpoint?: string;
	paginate?: boolean;
	slurp?: boolean;
	jqExpr?: string;
	tag?: string;
	notes?: string | null;
};

type MockBranchState =
	| { protected: boolean; commit: { sha: string } }
	| "error";

type ReleasePrStepOptions = {
	env?: NodeJS.ProcessEnv;
	workflowJson?: unknown;
	runJson?: unknown;
	jobPages?: Array<{
		jobs: Array<Record<string, unknown>>;
		total_count?: number;
	}>;
	jobPagesByAttempt?: Record<
		number,
		Array<{
			jobs: Array<Record<string, unknown>>;
			total_count?: number;
		}>
	>;
	rawJobPagesJson?: unknown;
	resolveJobLog?: string;
	resolveJobLogsByJobId?: Record<string, string>;
	resolveJobLogExitCode?: number;
	runWatchExitCode?: number;
	releaseRecordJson?: unknown;
	releaseRecordsByFrom?: Record<string, unknown>;
	publishReleasePlanJson?: unknown;
	tagCommits?: Record<string, string | string[]>;
	releasesByTag?: Record<string, MockReleaseState | MockReleaseState[]>;
	monochangeExitCode?: number;
	monochangeStderr?: string;
	gitAncestors?: string[];
	gitLogSubject?: string;
	gitLogBody?: string;
	compareStatusByBase?: Record<string, string>;
	liveMainBranch?: MockBranchState | MockBranchState[];
	gitFetchExitCode?: number;
};

function makeResolveJobLog(
	tag: string = RELEASE_TAG,
	sha: string = RELEASE,
) {
	return [
		`resolve release revision\tUNKNOWN STEP\t2026-12-04T16:52:04.5172686Z \x1b[36;1mecho "Releasing $RELEASE_TAG from $resolved_sha"\x1b[0m`,
		`resolve release revision\tUNKNOWN STEP\t2026-12-04T16:52:08.7917701Z Releasing ${tag} from ${sha}`,
	].join("\n") + "\n";
}

function makePublishReleasePlan() {
	return {
		issue_comments: [],
		releases: [
			{
				tag_name: ABI_TAG,
				name: "abi v0.21.1 (2026-12-04)",
				body: "Grouped release for `abi`.\n",
				draft: true,
				prerelease: false,
			},
			{
				tag_name: RELEASE_TAG,
				name: "v0.26.0 (2026-12-04)",
				body: "Grouped release for `core`.\n",
				draft: true,
				prerelease: false,
			},
		],
	};
}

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
				{ tag: true, tag_name: ABI_TAG },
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
	options: { attempt?: number; headSha?: string; resolveJobId?: unknown } = {},
): Array<Record<string, unknown>> {
	const attempt = options.attempt ?? 1;
	const headSha = options.headSha ?? MAIN;
	let nextId = 145207774200;
	const succeeded = (name: string, id?: unknown) => ({
		id: id === undefined ? nextId++ : id,
		name,
		status: "completed",
		conclusion: "success",
		run_attempt: attempt,
		head_sha: headSha,
	});
	const skipped = (name: string) => ({
		id: nextId++,
		name,
		status: "completed",
		conclusion: "skipped",
		run_attempt: attempt,
		head_sha: headSha,
	});

	return [
		succeeded("authorize / authorize"),
		succeeded(
			"resolve release revision",
			options.resolveJobId === undefined
				? RESOLVE_JOB_ID
				: options.resolveJobId,
		),
		...BUILD_TARGETS.map((target) =>
			succeeded(`preview_assets / build ${target}`)
		),
		skipped("upload_assets"),
		skipped("attest release assets"),
		skipped("publish packages and release"),
	];
}

/** Build the mocked gh, git, monochange, and sleep environment shared by release-pr.yml tests. */
function createReleasePrMockHarness(options: ReleasePrStepOptions = {}) {
	const root = mkdtempSync(join(tmpdir(), "pina-release-pr-step-"));
	const fixturesDir = join(root, "fixtures");
	const writeFixture = (name: string, value: unknown) => {
		const filePath = join(root, name);
		writeFileSync(filePath, JSON.stringify(value));
		return filePath;
	};

	const normalizeJobPages = (
		pages: Array<{
			jobs: Array<Record<string, unknown>>;
			total_count?: number;
		}>,
	) => {
		const computedTotal = pages.reduce(
			(sum, page) => sum + page.jobs.length,
			0,
		);
		return pages.map((page) => ({
			total_count: page.total_count ?? computedTotal,
			jobs: page.jobs,
		}));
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
		options.rawJobPagesJson !== undefined
			? options.rawJobPagesJson
			: normalizeJobPages(options.jobPages ?? [{ jobs: makeDryRunJobs() }]),
	);
	const jobPagesByAttemptFixture = writeFixture(
		"job-pages-by-attempt.json",
		Object.fromEntries(
			Object.entries(options.jobPagesByAttempt ?? {}).map((
				[attempt, pages],
			) => [
				attempt,
				normalizeJobPages(pages),
			]),
		),
	);
	const resolveJobLogFixture = join(root, "resolve-job.log");
	writeFileSync(
		resolveJobLogFixture,
		options.resolveJobLog ??
			makeResolveJobLog(
				options.env?.RELEASE_TAG ?? RELEASE_TAG,
				options.env?.RELEASE_SHA ?? RELEASE,
			),
	);
	const resolveJobLogsByIdFixture = writeFixture(
		"resolve-job-logs-by-id.json",
		options.resolveJobLogsByJobId ?? {},
	);
	const releaseRecordFixture = writeFixture(
		"release-record.json",
		options.releaseRecordJson ?? makeReleaseRecord(),
	);
	const releaseRecordsByFromFixture = writeFixture(
		"release-records-by-from.json",
		options.releaseRecordsByFrom ?? {},
	);
	const publishReleasePlanFixture = writeFixture(
		"publish-release-plan.json",
		options.publishReleasePlanJson ?? makePublishReleasePlan(),
	);
	const tagCommitsFixture = writeFixture(
		"tag-commits.json",
		options.tagCommits ?? {
			[ABI_TAG]: options.env?.RELEASE_SHA ?? RELEASE,
			[RELEASE_TAG]: options.env?.RELEASE_SHA ?? RELEASE,
		},
	);
	const tagCommitCountersFixture = writeFixture("tag-commit-counters.json", {});
	const releasesFixture = writeFixture(
		"releases.json",
		options.releasesByTag ?? {},
	);
	const releaseViewCountersFixture = writeFixture(
		"release-view-counters.json",
		{},
	);
	const dispatchedRunsFixture = writeFixture("dispatched-runs.json", []);
	const compareStatusFixture = writeFixture(
		"compare-status.json",
		options.compareStatusByBase ?? {},
	);
	const gitAncestorsFixture = writeFixture(
		"git-ancestors.json",
		options.gitAncestors ?? [MAIN, RELEASE],
	);
	const liveMainBranchFixture = writeFixture(
		"live-main-branch.json",
		options.liveMainBranch ?? { protected: true, commit: { sha: MAIN } },
	);
	const liveMainCounterFixture = writeFixture("live-main-counter.json", {
		count: 0,
	});

	const mockGh = `#!${process.execPath}
import { appendFileSync, readFileSync, writeFileSync } from "node:fs";
const args = process.argv.slice(2);
const recordGh = (entry) => {
  appendFileSync(process.env.GH_LOG, JSON.stringify(entry) + "\\n");
};

if (args[0] === "auth" && args[1] === "setup-git") {
  recordGh({ cmd: "auth setup-git", args: args.slice(2) });
  process.exit(0);
} else if (args[0] === "api") {
  let endpoint = "";
  let jqExpr = "";
  let paginate = false;
  let slurp = false;
  for (let i = 1; i < args.length; i += 1) {
    const arg = args[i];
    if (arg === "--paginate") {
      paginate = true;
      continue;
    }
    if (arg === "--slurp") {
      slurp = true;
      continue;
    }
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
  recordGh({ cmd: "api", endpoint, paginate, slurp, jqExpr });
  if (process.env.API_FAILURE === "true") process.exit(1);

  if (endpoint === "repos/pina-rs/pina/branches/main") {
    const rawBranch = JSON.parse(readFileSync(process.env.LIVE_MAIN_BRANCH_FIXTURE, "utf8"));
    const counter = JSON.parse(readFileSync(process.env.LIVE_MAIN_COUNTER_FIXTURE, "utf8"));
    const idx = counter.count ?? 0;
    counter.count = idx + 1;
    writeFileSync(process.env.LIVE_MAIN_COUNTER_FIXTURE, JSON.stringify(counter));
    const branch = Array.isArray(rawBranch)
      ? rawBranch[Math.min(idx, rawBranch.length - 1)]
      : rawBranch;
    if (branch === "error") {
      process.stderr.write("HTTP 503: Service Unavailable\\n");
      process.exit(1);
    }
    if (jqExpr === "select(.protected == true) | .commit.sha") {
      if (branch?.protected === true && typeof branch?.commit?.sha === "string") {
        console.log(branch.commit.sha);
      }
    } else {
      console.log(JSON.stringify(branch));
    }
  } else if (endpoint.includes("/compare/")) {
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
  } else if (/^repos\\/pina-rs\\/pina\\/actions\\/runs\\/([0-9]+)\\/attempts\\/([0-9]+)\\/jobs(\\?.*)?$/.test(endpoint)) {
    const match = /^repos\\/pina-rs\\/pina\\/actions\\/runs\\/([0-9]+)\\/attempts\\/([0-9]+)\\/jobs(\\?.*)?$/.exec(endpoint);
    const requestedRunId = match[1];
    const requestedAttempt = match[2];
    const run = JSON.parse(readFileSync(process.env.RUN_FIXTURE, "utf8"));
    if (requestedRunId !== String(run.id)) {
      throw new Error("Expected run " + run.id + " jobs endpoint, got " + endpoint);
    }
    const jobPagesByAttempt = JSON.parse(readFileSync(process.env.JOB_PAGES_BY_ATTEMPT_FIXTURE, "utf8"));
    let pages;
    if (Object.keys(jobPagesByAttempt).length > 0) {
      if (!(requestedAttempt in jobPagesByAttempt)) {
        throw new Error("Unexpected attempt " + requestedAttempt + " queried in " + endpoint);
      }
      pages = jobPagesByAttempt[requestedAttempt];
    } else {
      if (requestedAttempt !== String(run.run_attempt)) {
        throw new Error("Expected attempt " + run.run_attempt + " jobs endpoint, got attempt " + requestedAttempt);
      }
      pages = JSON.parse(readFileSync(process.env.JOB_PAGES_FIXTURE, "utf8"));
    }

    if (!paginate) {
      const firstPage = Array.isArray(pages) ? (pages[0] ?? { total_count: 0, jobs: [] }) : pages;
      console.log(JSON.stringify(firstPage));
    } else if (slurp) {
      console.log(JSON.stringify(pages));
    } else if (Array.isArray(pages)) {
      for (const page of pages) {
        console.log(JSON.stringify(page));
      }
    } else {
      console.log(JSON.stringify(pages));
    }
  } else if (endpoint.startsWith("repos/pina-rs/pina/commits/refs/tags/")) {
    const tag = endpoint.slice("repos/pina-rs/pina/commits/refs/tags/".length);
    const map = JSON.parse(readFileSync(process.env.TAG_COMMITS_FIXTURE, "utf8"));
    const counters = JSON.parse(readFileSync(process.env.TAG_COMMIT_COUNTERS_FIXTURE, "utf8"));
    const count = counters[tag] ?? 0;
    counters[tag] = count + 1;
    writeFileSync(process.env.TAG_COMMIT_COUNTERS_FIXTURE, JSON.stringify(counters));
    const entry = map[tag];
    const resolved = Array.isArray(entry)
      ? entry[Math.min(count, entry.length - 1)]
      : entry;
    if (!resolved || resolved === "404") {
      process.stderr.write("HTTP 422: No commit found for SHA\\n");
      process.exit(1);
    }
    console.log(jqExpr === ".sha" ? resolved : JSON.stringify({ sha: resolved }));
  } else {
    throw new Error("Unexpected API request: " + endpoint);
  }
} else if (args[0] === "run" && args[1] === "list") {
  recordGh({ cmd: "run list", args: args.slice(2) });
  if (process.env.API_FAILURE === "true") process.exit(1);
  process.stdout.write(readFileSync(process.env.DISPATCHED_RUNS_FIXTURE, "utf8"));
} else if (args[0] === "run" && args[1] === "watch") {
  recordGh({ cmd: "run watch", args: args.slice(2) });
  if (process.env.API_FAILURE === "true") process.exit(1);
  const watchExit = Number(process.env.RUN_WATCH_EXIT_CODE ?? "0");
  if (watchExit !== 0 && args.includes("--exit-status")) {
    process.stderr.write("dry run failed\\n");
    process.exit(watchExit);
  }
} else if (args[0] === "run" && args[1] === "view") {
  recordGh({ cmd: "run view", args: args.slice(2) });
  if (process.env.API_FAILURE === "true") process.exit(1);
  const exitCode = Number(process.env.RESOLVE_JOB_LOG_EXIT_CODE ?? "0");
  if (exitCode !== 0) {
    process.stderr.write("failed to fetch job log\\n");
    process.exit(exitCode);
  }
  const jobIdx = args.indexOf("--job");
  const requestedJobId = jobIdx !== -1 ? args[jobIdx + 1] : undefined;
  if (!requestedJobId || !/^[1-9][0-9]*$/.test(requestedJobId)) {
    process.stderr.write("missing or invalid --job argument\\n");
    process.exit(1);
  }
  const logsById = JSON.parse(readFileSync(process.env.RESOLVE_JOB_LOGS_BY_ID_FIXTURE, "utf8"));
  if (requestedJobId in logsById) {
    process.stdout.write(logsById[requestedJobId]);
  } else {
    const run = JSON.parse(readFileSync(process.env.RUN_FIXTURE, "utf8"));
    const jobPagesByAttempt = JSON.parse(readFileSync(process.env.JOB_PAGES_BY_ATTEMPT_FIXTURE, "utf8"));
    const activePages = Object.keys(jobPagesByAttempt).length > 0
      ? (jobPagesByAttempt[String(run.run_attempt)] ?? [])
      : JSON.parse(readFileSync(process.env.JOB_PAGES_FIXTURE, "utf8"));
    const allJobs = Array.isArray(activePages)
      ? activePages.flatMap((page) => (Array.isArray(page?.jobs) ? page.jobs : []))
      : [];
    const resolveJob = allJobs.find((job) => job?.name === "resolve release revision");
    if (resolveJob && String(resolveJob.id) === requestedJobId) {
      process.stdout.write(readFileSync(process.env.RESOLVE_JOB_LOG_FIXTURE, "utf8"));
    } else {
      process.stdout.write("other job\\tUNKNOWN STEP\\t2026-12-04T16:52:08.0000000Z decoy log for non-resolver job " + requestedJobId + "\\n");
    }
  }
} else if (args[0] === "release" && args[1] === "view") {
  const tag = args[2];
  recordGh({ cmd: "release view", tag, args: args.slice(2) });
  if (process.env.API_FAILURE === "true") process.exit(1);
  const releases = JSON.parse(readFileSync(process.env.RELEASES_FIXTURE, "utf8"));
  const counters = JSON.parse(readFileSync(process.env.RELEASE_VIEW_COUNTERS_FIXTURE, "utf8"));
  const count = counters[tag] ?? 0;
  counters[tag] = count + 1;
  writeFileSync(process.env.RELEASE_VIEW_COUNTERS_FIXTURE, JSON.stringify(counters));
  const entry = releases[tag] ?? "missing";
  const state = Array.isArray(entry)
    ? entry[Math.min(count, entry.length - 1)]
    : entry;
  if (state === "missing") {
    process.stderr.write("release not found\\n");
    process.exit(1);
  }
  if (state === "error") {
    process.stderr.write("HTTP 500: internal server error\\n");
    process.exit(1);
  }
  console.log(JSON.stringify(state));
} else if (args[0] === "release" && args[1] === "create") {
  let notes = null;
  const notesIdx = args.indexOf("--notes-file");
  if (notesIdx !== -1 && args[notesIdx + 1]) {
    notes = readFileSync(args[notesIdx + 1], "utf8");
  }
  const tag = args[2];
  const releases = JSON.parse(readFileSync(process.env.RELEASES_FIXTURE, "utf8"));
  releases[tag] = { isDraft: true, assets: [] };
  writeFileSync(process.env.RELEASES_FIXTURE, JSON.stringify(releases));
  recordGh({ cmd: "release create", args: args.slice(2), notes });
} else if (args[0] === "release" && args[1] === "edit") {
  recordGh({ cmd: "release edit", args: args.slice(2) });
} else if (args[0] === "workflow" && args[1] === "run") {
  recordGh({ cmd: "workflow run", args: args.slice(2) });
  const fields = {};
  for (let i = 2; i < args.length; i += 1) {
    if ((args[i] === "-f" || args[i] === "--field") && args[i + 1]) {
      const pair = args[i + 1];
      const eq = pair.indexOf("=");
      if (eq !== -1) {
        fields[pair.slice(0, eq)] = pair.slice(eq + 1);
      }
      i += 1;
    }
  }
  if (fields.dry_run === "true" && fields.tag && fields.checkout_ref) {
    const runs = JSON.parse(readFileSync(process.env.DISPATCHED_RUNS_FIXTURE, "utf8"));
    runs.push({
      databaseId: 90000000000 + runs.length + 1,
      createdAt: "2026-12-04T18:30:00Z",
      displayTitle: "publish " + fields.tag + " @ " + fields.checkout_ref + " (dry-run=true)",
    });
    writeFileSync(process.env.DISPATCHED_RUNS_FIXTURE, JSON.stringify(runs));
  }
} else {
  throw new Error("Unexpected gh command: " + args.join(" "));
}
`;

	const mockGit = `#!${process.execPath}
import { appendFileSync, readFileSync } from "node:fs";
const args = process.argv.slice(2);
appendFileSync(process.env.GIT_LOG, JSON.stringify(args) + "\\n");
if (args[0] === "config") {
  process.exit(0);
}
if (args[0] === "fetch") {
  const exitCode = Number(process.env.GIT_FETCH_EXIT_CODE ?? "0");
  if (exitCode !== 0) {
    process.stderr.write("fatal: fetch failed\\n");
  }
  process.exit(exitCode);
}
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
import { appendFileSync, readFileSync, writeFileSync } from "node:fs";
const args = process.argv.slice(2);
appendFileSync(process.env.MONOCHANGE_LOG, JSON.stringify(args) + "\\n");
const exitCode = Number(process.env.MONOCHANGE_EXIT_CODE ?? "0");
if (exitCode !== 0) {
  if (process.env.MONOCHANGE_STDERR) {
    process.stderr.write(process.env.MONOCHANGE_STDERR + "\\n");
  }
  process.exit(exitCode);
}
const getFlag = (name) => {
  for (let i = 0; i < args.length; i += 1) {
    if (args[i] === name) return args[i + 1];
    if (args[i]?.startsWith(name + "=")) return args[i].slice(name.length + 1);
  }
  return undefined;
};
if (args.includes("publish-release")) {
  if (args.includes("--dry-run")) {
    process.stdout.write(readFileSync(process.env.PUBLISH_RELEASE_PLAN_FIXTURE, "utf8"));
  } else {
    throw new Error("Non-dry-run monochange publish-release must not be invoked");
  }
} else if (args.includes("tag-release")) {
  const fromRef = getFlag("--from");
  if (fromRef) {
    const tagCommits = JSON.parse(readFileSync(process.env.TAG_COMMITS_FIXTURE, "utf8"));
    for (const tag of ["${ABI_TAG}", "${RELEASE_TAG}"]) {
      if (!(tag in tagCommits)) {
        tagCommits[tag] = fromRef;
      }
    }
    writeFileSync(process.env.TAG_COMMITS_FIXTURE, JSON.stringify(tagCommits));
  }
  process.stdout.write(JSON.stringify({ tagged: true, from: fromRef }) + "\\n");
} else if (args.includes("comment-released-issues")) {
  process.stdout.write(JSON.stringify({ commented: true, fromRef: getFlag("--from-ref") }) + "\\n");
} else {
  const fromRef = getFlag("--from");
  const jqExpr = getFlag("--jq");
  const recordsByFrom = JSON.parse(readFileSync(process.env.RELEASE_RECORDS_BY_FROM_FIXTURE, "utf8"));
  const record = (fromRef && fromRef in recordsByFrom)
    ? recordsByFrom[fromRef]
    : JSON.parse(readFileSync(process.env.RELEASE_RECORD_FIXTURE, "utf8"));
  if (record === "error") {
    process.stderr.write("failed to read release record for " + fromRef + "\\n");
    process.exit(1);
  }
  if (jqExpr !== undefined) {
    if (jqExpr !== ".record_commit") {
      throw new Error("Unexpected monochange --jq expression: " + jqExpr);
    }
    if (typeof record?.record_commit === "string") {
      process.stdout.write(record.record_commit + "\\n");
    }
  } else {
    process.stdout.write(JSON.stringify(record));
  }
}
`;

	const mockSleep = `#!/bin/sh
exit 0
`;

	writeFileSync(join(root, "gh"), mockGh, { mode: 0o755 });
	writeFileSync(join(root, "git"), mockGit, { mode: 0o755 });
	writeFileSync(join(root, "monochange"), mockMonochange, { mode: 0o755 });
	writeFileSync(join(root, "sleep"), mockSleep, { mode: 0o755 });
	writeFileSync(join(root, "output"), "");
	writeFileSync(join(root, "calls"), "");
	writeFileSync(join(root, "gh-calls"), "");
	writeFileSync(join(root, "git-calls"), "");
	writeFileSync(join(root, "monochange-calls"), "");

	const baseEnv: NodeJS.ProcessEnv = {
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
		GH_LOG: join(root, "gh-calls"),
		GIT_LOG: join(root, "git-calls"),
		MONOCHANGE_LOG: join(root, "monochange-calls"),
		LIVE_MAIN_BRANCH_FIXTURE: liveMainBranchFixture,
		LIVE_MAIN_COUNTER_FIXTURE: liveMainCounterFixture,
		GIT_FETCH_EXIT_CODE: String(options.gitFetchExitCode ?? 0),
		WORKFLOW_FIXTURE: workflowFixture,
		RUN_FIXTURE: runFixture,
		JOB_PAGES_FIXTURE: jobPagesFixture,
		JOB_PAGES_BY_ATTEMPT_FIXTURE: jobPagesByAttemptFixture,
		RESOLVE_JOB_LOG_FIXTURE: resolveJobLogFixture,
		RESOLVE_JOB_LOGS_BY_ID_FIXTURE: resolveJobLogsByIdFixture,
		RESOLVE_JOB_LOG_EXIT_CODE: String(options.resolveJobLogExitCode ?? 0),
		RUN_WATCH_EXIT_CODE: String(options.runWatchExitCode ?? 0),
		RELEASE_RECORD_FIXTURE: releaseRecordFixture,
		RELEASE_RECORDS_BY_FROM_FIXTURE: releaseRecordsByFromFixture,
		PUBLISH_RELEASE_PLAN_FIXTURE: publishReleasePlanFixture,
		TAG_COMMITS_FIXTURE: tagCommitsFixture,
		TAG_COMMIT_COUNTERS_FIXTURE: tagCommitCountersFixture,
		RELEASES_FIXTURE: releasesFixture,
		RELEASE_VIEW_COUNTERS_FIXTURE: releaseViewCountersFixture,
		DISPATCHED_RUNS_FIXTURE: dispatchedRunsFixture,
		COMPARE_STATUS_FIXTURE: compareStatusFixture,
		GIT_ANCESTORS_FIXTURE: gitAncestorsFixture,
		GIT_LOG_SUBJECT: options.gitLogSubject ?? "feat: normal commit",
		GIT_LOG_BODY: options.gitLogBody ?? "feat: normal commit",
		MONOCHANGE_EXIT_CODE: String(options.monochangeExitCode ?? 0),
		MONOCHANGE_STDERR: options.monochangeStderr ?? "",
	};

	const readJsonLines = (filePath: string) =>
		readFileSync(filePath, "utf8")
			.split("\n")
			.filter((line) => line.length > 0)
			.map((line) => JSON.parse(line) as GhCallRecord);

	return {
		root,
		baseEnv,
		readState: () => ({
			output: readFileSync(join(root, "output"), "utf8"),
			calls: readFileSync(join(root, "calls"), "utf8"),
			ghCalls: readJsonLines(join(root, "gh-calls")),
			gitCalls: readFileSync(join(root, "git-calls"), "utf8")
				.split("\n")
				.filter((line) => line.length > 0)
				.map((line) => JSON.parse(line) as string[]),
			monochangeCalls: readFileSync(join(root, "monochange-calls"), "utf8")
				.split("\n")
				.filter((line) => line.length > 0)
				.map((line) => JSON.parse(line) as string[]),
		}),
		cleanup: () => rmSync(root, { recursive: true, force: true }),
	};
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

	const harness = createReleasePrMockHarness(options);
	try {
		const result = spawnSync("bash", [
			"-euo",
			"pipefail",
			"-c",
			script.replace(/^ {10}/gm, ""),
		], {
			cwd: REPO_ROOT,
			encoding: "utf8",
			env: harness.baseEnv,
		});

		return {
			...result,
			...harness.readState(),
		};
	} finally {
		harness.cleanup();
	}
}

type ParsedWorkflowStep = {
	name: string;
	id?: string;
	ifExpr?: string;
	env: Record<string, string>;
	run?: string;
};

/** Extract the real tag job step definitions from .github/workflows/release-pr.yml. */
function parseReleasePrTagSteps(): ParsedWorkflowStep[] {
	const source = readFileSync(
		new URL("../workflows/release-pr.yml", import.meta.url),
		"utf8",
	);
	const tagJob = source.split("\n  tag:\n")[1];
	assert.ok(tagJob, "Missing tag job in release-pr.yml");
	const stepsBlock = tagJob.split("\n    steps:\n")[1];
	assert.ok(stepsBlock, "Missing steps in tag job");

	return stepsBlock
		.split(/(?=^ {6}- name: )/m)
		.filter((chunk) => chunk.startsWith("      - name: "))
		.map((rawChunk) => {
			const chunk = rawChunk.endsWith("\n") ? rawChunk : `${rawChunk}\n`;
			const name = chunk.match(/^ {6}- name: (.+)$/m)?.[1];
			assert.ok(name, "Missing step name");
			const id = chunk.match(/^ {8}id: (.+)$/m)?.[1];
			const ifExpr = chunk.match(/^ {8}if: (.+)$/m)?.[1];
			const env: Record<string, string> = {};
			const envBlock = chunk.match(
				/^ {8}env:\n((?: {10}.*\n|\n)+?)(?=^ {8}[a-z-]+:|\n*$)/m,
			)?.[1];
			if (envBlock) {
				for (const line of envBlock.split("\n")) {
					const trimmed = line.trim();
					if (!trimmed || trimmed.startsWith("#")) continue;
					const match = /^([A-Z0-9_]+):\s*(.+)$/.exec(trimmed);
					assert.ok(match, `Unexpected env line in ${name}: ${line}`);
					env[match[1]] = match[2];
				}
			}
			let run: string | undefined;
			const blockRun = chunk.match(/^ {8}run: \|\n((?: {10}.*\n|\n)+)/m)?.[1];
			if (blockRun) {
				run = blockRun.replace(/^ {10}/gm, "");
			} else {
				const inlineRun = chunk.match(/^ {8}run: ([^\n]+)$/m)?.[1];
				if (inlineRun && inlineRun !== "|") {
					run = inlineRun;
				}
			}
			return { name, id, ifExpr, env, run };
		});
}

/** Run the real tag job step sequence end-to-end, evaluating if: conditions and wiring step outputs. */
function runReleasePrTagJob(
	options: ReleasePrStepOptions & {
		dryRunId: string;
		headSha?: string;
		releaseSha?: string;
	},
) {
	const headSha = options.headSha ?? MAIN;
	const releaseSha = options.releaseSha ?? RELEASE;
	const steps = parseReleasePrTagSteps();
	const harness = createReleasePrMockHarness({
		...options,
		tagCommits: options.tagCommits ?? {},
		releasesByTag: options.releasesByTag ?? {
			[ABI_TAG]: "missing",
			[RELEASE_TAG]: "missing",
		},
		env: {
			GITHUB_SHA: headSha,
			AUTHORIZED_SHA: headSha,
			APPROVED_MAIN_SHA: headSha,
			RELEASE_SHA: releaseSha,
			...options.env,
		},
	});

	const stepOutputs: Record<string, Record<string, string>> = {};
	const executedSteps: string[] = [];
	const skippedSteps: string[] = [];
	let failedStep: string | undefined;
	let status = 0;
	let stderr = "";

	const resolveExpr = (raw: string): string =>
		raw.replace(/\$\{\{\s*([^}]+?)\s*\}\}/g, (_, expr: string) => {
			if (expr === "github.event_name") return "workflow_dispatch";
			if (
				expr === "github.token" ||
				expr === "secrets.GITHUB_TOKEN" ||
				expr === "secrets.RELEASE_TOKEN"
			) {
				return "mock-token";
			}
			if (expr === "inputs.dry_run_id") return options.dryRunId;
			if (expr === "needs.authorize.outputs.sha") return headSha;
			if (expr === "needs.authorize.outputs.main_sha") return headSha;
			if (expr === "needs.create.outputs.release_sha") return releaseSha;
			const stepOut = /^steps\.([a-zA-Z0-9_-]+)\.outputs\.([a-zA-Z0-9_-]+)$/
				.exec(expr);
			if (stepOut) {
				return stepOutputs[stepOut[1]]?.[stepOut[2]] ?? "";
			}
			throw new Error(
				`Unsupported workflow expression in test runner: ${expr}`,
			);
		});

	const shouldRun = (ifExpr?: string): boolean => {
		if (!ifExpr) return true;
		if (ifExpr === "inputs.dry_run_id != ''") return options.dryRunId !== "";
		if (ifExpr === "inputs.dry_run_id == ''") return options.dryRunId === "";
		throw new Error(
			`Unsupported step if: expression in test runner: ${ifExpr}`,
		);
	};

	try {
		for (const step of steps) {
			if (!step.run) continue;
			if (!shouldRun(step.ifExpr)) {
				skippedSteps.push(step.name);
				continue;
			}
			executedSteps.push(step.name);
			const stepOutputFile = join(
				harness.root,
				`output-${executedSteps.length}`,
			);
			writeFileSync(stepOutputFile, "");
			const stepEnv: NodeJS.ProcessEnv = {
				...harness.baseEnv,
				GITHUB_OUTPUT: stepOutputFile,
			};
			// Clear step-scoped env keys unless explicitly declared on this step so
			// missing env wiring cannot accidentally leak from defaults.
			delete stepEnv.RELEASE_SHA;
			delete stepEnv.RELEASE_TAG;
			delete stepEnv.DRY_RUN_ID;
			delete stepEnv.APPROVED_MAIN_SHA;
			delete stepEnv.EVENT_NAME;
			for (const [key, value] of Object.entries(step.env)) {
				stepEnv[key] = resolveExpr(value);
			}
			// Mock gh compare checks APPROVED_MAIN_SHA from process.env; keep it
			// available to the mock harness only via a separate env var if needed,
			// while every step that calls compare declares APPROVED_MAIN_SHA itself.
			const res = spawnSync("bash", ["-euo", "pipefail", "-c", step.run], {
				cwd: REPO_ROOT,
				encoding: "utf8",
				env: stepEnv,
			});
			if (res.status !== 0) {
				status = res.status ?? 1;
				failedStep = step.name;
				stderr = res.stderr;
				break;
			}
			if (step.id) {
				const outputs: Record<string, string> = {};
				for (const line of readFileSync(stepOutputFile, "utf8").split("\n")) {
					const eq = line.indexOf("=");
					if (eq !== -1) {
						outputs[line.slice(0, eq)] = line.slice(eq + 1);
					}
				}
				stepOutputs[step.id] = outputs;
			}
		}

		return {
			status,
			stderr,
			failedStep,
			executedSteps,
			skippedSteps,
			stepOutputs,
			...harness.readState(),
		};
	} finally {
		harness.cleanup();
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

test("release-pr enforces mutual exclusion on dry-run steps and threads RELEASE_SHA across tag steps", () => {
	const source = readFileSync(
		new URL("../workflows/release-pr.yml", import.meta.url),
		"utf8",
	);
	const createJob = source.split("\n  create:\n")[1]?.split("\n  tag:\n")[0];
	const tagJob = source.split("\n  tag:\n")[1];
	assert.ok(createJob, "Missing create job");
	assert.ok(tagJob, "Missing tag job");

	assert.match(
		createJob,
		/release_sha: \$\{\{ steps\.release_record\.outputs\.release_sha \}\}/,
	);

	const getTagStep = (name: string) => {
		const section = tagJob
			.split(`      - name: ${name}\n`)[1]
			?.split("\n      - name: ")[0];
		assert.ok(section, `Missing tag job step: ${name}`);
		return section;
	};

	const verifyCommitStep = getTagStep("verify release commit");
	assert.match(verifyCommitStep, /^ {8}id: release_target$/m);
	assert.match(
		verifyCommitStep,
		/RELEASE_SHA: \$\{\{ needs\.create\.outputs\.release_sha \}\}/,
	);
	assert.match(
		verifyCommitStep,
		/APPROVED_MAIN_SHA: \$\{\{ needs\.authorize\.outputs\.main_sha \}\}/,
	);

	const verifyDryRunStep = getTagStep("verify existing publish dry run");
	assert.match(verifyDryRunStep, /^ {8}if: inputs\.dry_run_id != ''$/m);
	assert.match(
		verifyDryRunStep,
		/RELEASE_SHA: \$\{\{ steps\.release_target\.outputs\.sha \}\}/,
	);
	assert.match(
		verifyDryRunStep,
		/RELEASE_TAG: \$\{\{ steps\.release_target\.outputs\.tag \}\}/,
	);

	const dispatchDryRunStep = getTagStep(
		"dispatch publish dry run for the release tree",
	);
	assert.match(dispatchDryRunStep, /^ {8}if: inputs\.dry_run_id == ''$/m);
	assert.match(
		dispatchDryRunStep,
		/RELEASE_SHA: \$\{\{ steps\.release_target\.outputs\.sha \}\}/,
	);
	assert.match(
		dispatchDryRunStep,
		/RELEASE_TAG: \$\{\{ steps\.release_target\.outputs\.tag \}\}/,
	);

	for (
		const downstreamStep of [
			"create release tags",
			"create draft releases",
			"dispatch release publishing",
			"comment on released issues",
		]
	) {
		const section = getTagStep(downstreamStep);
		assert.match(
			section,
			/RELEASE_SHA: \$\{\{ steps\.release_target\.outputs\.sha \}\}/,
			`${downstreamStep} must receive RELEASE_SHA from steps.release_target.outputs.sha`,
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

test("detect current release commit and verify release commit reject superseded release commits on main", () => {
	const supersededBaseOptions: ReleasePrStepOptions = {
		gitAncestors: [MAIN, RELEASE, OLDER_RELEASE],
		compareStatusByBase: { [OLDER_RELEASE]: "ahead" },
		releaseRecordsByFrom: {
			[OLDER_RELEASE]: makeReleaseRecord({
				resolved_commit: OLDER_RELEASE,
				record_commit: OLDER_RELEASE,
				distance: 0,
			}),
			[MAIN]: makeReleaseRecord({
				resolved_commit: MAIN,
				record_commit: RELEASE,
				distance: 1,
			}),
		},
	};

	const detectSupersededDispatch = runReleasePrStep(
		"detect current release commit",
		{
			...supersededBaseOptions,
			env: {
				EVENT_NAME: "workflow_dispatch",
				AUTHORIZED_SHA: MAIN,
				APPROVED_MAIN_SHA: MAIN,
				INPUT_RELEASE_SHA: OLDER_RELEASE,
				INPUT_DRY_RUN_ID: DRY_RUN_ID,
			},
		},
	);
	assert.equal(detectSupersededDispatch.status, 1);
	assert.equal(detectSupersededDispatch.output, "");
	assert.match(detectSupersededDispatch.stderr, /superseded release/);

	const detectSupersededPush = runReleasePrStep(
		"detect current release commit",
		{
			...supersededBaseOptions,
			env: {
				EVENT_NAME: "push",
				AUTHORIZED_SHA: OLDER_RELEASE,
				APPROVED_MAIN_SHA: MAIN,
			},
		},
	);
	assert.equal(detectSupersededPush.status, 1);
	assert.equal(detectSupersededPush.output, "");

	const verifySuperseded = runReleasePrStep("verify release commit", {
		...supersededBaseOptions,
		env: {
			RELEASE_SHA: OLDER_RELEASE,
			APPROVED_MAIN_SHA: MAIN,
		},
	});
	assert.equal(verifySuperseded.status, 1);
	assert.equal(verifySuperseded.output, "");
	assert.match(verifySuperseded.stderr, /superseded release/);

	// Failing to resolve latest release record on APPROVED_MAIN_SHA must also fail closed.
	for (
		const mainRecord of ["error", { record_commit: "not-a-sha" }]
	) {
		const detectFailure = runReleasePrStep("detect current release commit", {
			env: {
				EVENT_NAME: "workflow_dispatch",
				AUTHORIZED_SHA: MAIN,
				APPROVED_MAIN_SHA: MAIN,
				INPUT_RELEASE_SHA: RELEASE,
			},
			releaseRecordsByFrom: {
				[RELEASE]: makeReleaseRecord({
					resolved_commit: RELEASE,
					record_commit: RELEASE,
					distance: 0,
				}),
				[MAIN]: mainRecord,
			},
		});
		assert.equal(detectFailure.status, 1);
		assert.equal(detectFailure.output, "");

		const verifyFailure = runReleasePrStep("verify release commit", {
			env: {
				RELEASE_SHA: RELEASE,
				APPROVED_MAIN_SHA: MAIN,
			},
			releaseRecordsByFrom: {
				[RELEASE]: makeReleaseRecord({
					resolved_commit: RELEASE,
					record_commit: RELEASE,
					distance: 0,
				}),
				[MAIN]: mainRecord,
			},
		});
		assert.equal(verifyFailure.status, 1);
		assert.equal(verifyFailure.output, "");
	}
});

test("verify existing publish dry run accepts valid completed runs on attempt 1 and rerun attempt 2", () => {
	for (const attempt of [1, 2]) {
		const jobs = makeDryRunJobs({ attempt, headSha: RELEASE });
		const mid = Math.floor(jobs.length / 2);
		const failedAttempt1Jobs = makeDryRunJobs({
			attempt: 1,
			headSha: RELEASE,
		}).map((job, idx) => (idx === 2 ? { ...job, conclusion: "failure" } : job));
		const result = runReleasePrStep("verify existing publish dry run", {
			runJson: makeDryRunMetadata({
				head_sha: RELEASE,
				run_attempt: attempt,
			}),
			jobPagesByAttempt: attempt === 2
				? {
					1: [{ jobs: failedAttempt1Jobs }],
					2: [{ jobs: jobs.slice(0, mid) }, { jobs: jobs.slice(mid) }],
				}
				: {
					1: [{ jobs: jobs.slice(0, mid) }, { jobs: jobs.slice(mid) }],
				},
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
		assert.ok(
			result.ghCalls.some((call) =>
				call.cmd === "api" &&
				call.endpoint ===
					`repos/pina-rs/pina/actions/runs/${DRY_RUN_ID}/attempts/${attempt}/jobs?per_page=100` &&
				call.paginate === true &&
				call.slurp === true
			),
			`expected attempt ${attempt} jobs query to pass --paginate --slurp against /attempts/${attempt}/jobs`,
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

test("verify existing publish dry run validates the exact resolved SHA emitted by resolve release revision", () => {
	// Raw log lines with CRLF and no tab prefixes must also parse cleanly.
	const rawLogValid = runReleasePrStep("verify existing publish dry run", {
		resolveJobLog:
			`2026-12-04T16:52:04.5172686Z \x1b[36;1mecho "Releasing $RELEASE_TAG from $resolved_sha"\x1b[0m\r\n` +
			`2026-12-04T16:52:08.7917701Z Releasing ${RELEASE_TAG} from ${RELEASE}\r\n`,
	});
	assert.equal(rawLogValid.status, 0, rawLogValid.stderr);
	assert.ok(
		rawLogValid.ghCalls.some((call) => {
			if (call.cmd !== "run view" || !Array.isArray(call.args)) return false;
			const jobIdx = call.args.indexOf("--job");
			return (
				jobIdx !== -1 &&
				call.args[jobIdx + 1] === String(RESOLVE_JOB_ID) &&
				call.args.includes("--log")
			);
		}),
		"expected gh run view to pass --job <resolve_job_id> --log",
	);

	// Verify --job dynamically selects the actual "resolve release revision" job
	// ID from the jobs list rather than a hardcoded ID or decoy sibling job.
	const customResolveJobId = 987654321001;
	const decoySiblingJobId = RESOLVE_JOB_ID;
	const customJobs = makeDryRunJobs({ resolveJobId: customResolveJobId }).map(
		(job) =>
			job.name === "authorize / authorize"
				? { ...job, id: decoySiblingJobId }
				: job,
	);
	const customIdValid = runReleasePrStep("verify existing publish dry run", {
		jobPages: [{ jobs: customJobs }],
		resolveJobLogsByJobId: {
			[String(customResolveJobId)]: makeResolveJobLog(RELEASE_TAG, RELEASE),
			[String(decoySiblingJobId)]: makeResolveJobLog(RELEASE_TAG, MAIN),
		},
	});
	assert.equal(customIdValid.status, 0, customIdValid.stderr);
	assert.ok(
		customIdValid.ghCalls.some((call) => {
			if (call.cmd !== "run view" || !Array.isArray(call.args)) return false;
			const jobIdx = call.args.indexOf("--job");
			return (
				jobIdx !== -1 &&
				call.args[jobIdx + 1] === String(customResolveJobId) &&
				call.args.includes("--log")
			);
		}),
		"expected gh run view to pass the dynamic resolver --job ID",
	);

	// If the valid log only lives on a non-resolver job ID, verification fails.
	const nonResolverLogOnly = runReleasePrStep(
		"verify existing publish dry run",
		{
			jobPages: [{ jobs: customJobs }],
			resolveJobLogsByJobId: {
				[String(customResolveJobId)]:
					"resolve release revision\tUNKNOWN STEP\t2026-12-04T16:52:08Z no release line\n",
				[String(decoySiblingJobId)]: makeResolveJobLog(RELEASE_TAG, RELEASE),
			},
		},
	);
	assert.equal(
		nonResolverLogOnly.status,
		1,
		"expected failure when valid Releasing line is only on a non-resolver job ID",
	);

	const cases: Array<[string, ReleasePrStepOptions]> = [
		[
			"resolver logged a different SHA",
			{ resolveJobLog: makeResolveJobLog(RELEASE_TAG, MAIN) },
		],
		[
			"resolver logged a different tag",
			{ resolveJobLog: makeResolveJobLog("v0.25.0", RELEASE) },
		],
		[
			"resolver log missing Releasing line",
			{
				resolveJobLog:
					`resolve release revision\tUNKNOWN STEP\t2026-12-04T16:52:04.5172686Z \x1b[36;1mecho "Releasing $RELEASE_TAG from $resolved_sha"\x1b[0m\n`,
			},
		],
		[
			"resolver log contains duplicate Releasing lines",
			{
				resolveJobLog: makeResolveJobLog(RELEASE_TAG, RELEASE) +
					`resolve release revision\tUNKNOWN STEP\t2026-12-04T16:52:09.0000000Z Releasing ${RELEASE_TAG} from ${RELEASE}\n`,
			},
		],
		[
			"resolver log contains conflicting second Releasing line",
			{
				resolveJobLog: makeResolveJobLog(RELEASE_TAG, RELEASE) +
					`resolve release revision\tUNKNOWN STEP\t2026-12-04T16:52:09.0000000Z Releasing ${RELEASE_TAG} from ${MAIN}\n`,
			},
		],
		[
			"resolver job ID missing or non-positive",
			{
				jobPages: [{ jobs: makeDryRunJobs({ resolveJobId: 0 }) }],
			},
		],
		[
			"gh run view log fetch fails",
			{ resolveJobLogExitCode: 1 },
		],
	];

	for (const [label, opts] of cases) {
		const result = runReleasePrStep("verify existing publish dry run", opts);
		assert.equal(result.status, 1, `expected failure for ${label}`);
	}
});

test("verify existing publish dry run validates slurped pagination shape and reconciles total_count", () => {
	const jobs = makeDryRunJobs();
	const mid = Math.floor(jobs.length / 2);

	const validMultiPage = runReleasePrStep("verify existing publish dry run", {
		rawJobPagesJson: [
			{ total_count: jobs.length, jobs: jobs.slice(0, mid) },
			{ total_count: jobs.length, jobs: jobs.slice(mid) },
		],
	});
	assert.equal(validMultiPage.status, 0, validMultiPage.stderr);

	const invalidCases: Array<[string, ReleasePrStepOptions]> = [
		[
			"non-array .jobs object",
			{
				rawJobPagesJson: [{ total_count: 1, jobs: { unexpected: true } }],
			},
		],
		[
			"total_count higher than flattened jobs length",
			{
				rawJobPagesJson: [{ total_count: jobs.length + 1, jobs }],
			},
		],
		[
			"total_count lower than flattened jobs length",
			{
				rawJobPagesJson: [{ total_count: jobs.length - 1, jobs }],
			},
		],
		[
			"disagreeing total_count across pages",
			{
				rawJobPagesJson: [
					{ total_count: jobs.length, jobs: jobs.slice(0, mid) },
					{ total_count: jobs.length + 1, jobs: jobs.slice(mid) },
				],
			},
		],
		[
			"missing total_count",
			{
				rawJobPagesJson: [{ jobs }],
			},
		],
		[
			"empty pages array",
			{
				rawJobPagesJson: [],
			},
		],
		[
			"non-array slurped response",
			{
				rawJobPagesJson: { total_count: jobs.length, jobs },
			},
		],
	];

	for (const [label, opts] of invalidCases) {
		const result = runReleasePrStep("verify existing publish dry run", opts);
		assert.equal(result.status, 1, `expected failure for ${label}`);
	}
});

test("create draft releases verifies remote tag commits and handles clean runs and retries safely", () => {
	// Clean first run: all releases missing -> still renders via --dry-run and uses
	// create-only `gh release create --draft` (never non-dry-run monochange publish-release).
	const cleanRun = runReleasePrStep("create draft releases", {
		releasesByTag: {
			[ABI_TAG]: "missing",
			[RELEASE_TAG]: "missing",
		},
		tagCommits: {
			// Verify propagation retry on the first tag before succeeding.
			[ABI_TAG]: ["404", RELEASE],
			[RELEASE_TAG]: RELEASE,
		},
	});
	assert.equal(cleanRun.status, 0, cleanRun.stderr);
	assert.equal(
		cleanRun.monochangeCalls.some((args) =>
			args.includes("publish-release") && !args.includes("--dry-run")
		),
		false,
		"clean run must never invoke non-dry-run monochange publish-release",
	);
	assert.ok(
		cleanRun.monochangeCalls.some((args) =>
			args.includes("publish-release") &&
			args.includes("--draft") &&
			args.includes("--dry-run")
		),
		"clean run must render draft metadata locally via --dry-run",
	);
	const cleanCreated = cleanRun.ghCalls.filter((call) =>
		call.cmd === "release create"
	);
	assert.equal(cleanCreated.length, 2);
	assert.deepEqual(cleanCreated[0]?.args?.slice(0, 8), [
		ABI_TAG,
		"--repo",
		"pina-rs/pina",
		"--draft",
		"--target",
		RELEASE,
		"--title",
		"abi v0.21.1 (2026-12-04)",
	]);
	assert.equal(cleanCreated[0]?.notes, "Grouped release for `abi`.\n");
	assert.deepEqual(cleanCreated[1]?.args?.slice(0, 8), [
		RELEASE_TAG,
		"--repo",
		"pina-rs/pina",
		"--draft",
		"--target",
		RELEASE,
		"--title",
		"v0.26.0 (2026-12-04)",
	]);
	assert.equal(cleanCreated[1]?.notes, "Grouped release for `core`.\n");

	// Partial retry: abi/* already published, v* missing -> NEVER invokes non-dry-run
	// monochange publish-release; renders via --dry-run and creates only missing v* draft.
	const partialRetry = runReleasePrStep("create draft releases", {
		releasesByTag: {
			[ABI_TAG]: { isDraft: false, assets: [] },
			[RELEASE_TAG]: "missing",
		},
	});
	assert.equal(partialRetry.status, 0, partialRetry.stderr);
	assert.equal(
		partialRetry.monochangeCalls.some((args) =>
			args.includes("publish-release") && !args.includes("--dry-run")
		),
		false,
		"partial retry must never invoke non-dry-run monochange publish-release",
	);
	assert.ok(
		partialRetry.monochangeCalls.some((args) =>
			args.includes("publish-release") && args.includes("--dry-run")
		),
		"partial retry should render titles/bodies with --dry-run",
	);
	const created = partialRetry.ghCalls.filter((call) =>
		call.cmd === "release create"
	);
	assert.equal(created.length, 1);
	assert.deepEqual(created[0]?.args?.slice(0, 8), [
		RELEASE_TAG,
		"--repo",
		"pina-rs/pina",
		"--draft",
		"--target",
		RELEASE,
		"--title",
		"v0.26.0 (2026-12-04)",
	]);
	assert.equal(created[0]?.notes, "Grouped release for `core`.\n");

	// All tags already exist (published abi/* + empty v* draft) -> skips creating drafts.
	const allExisting = runReleasePrStep("create draft releases", {
		releasesByTag: {
			[ABI_TAG]: { isDraft: false, assets: [] },
			[RELEASE_TAG]: { isDraft: true, assets: [] },
		},
	});
	assert.equal(allExisting.status, 0, allExisting.stderr);
	assert.equal(
		allExisting.monochangeCalls.some((args) =>
			args.includes("publish-release")
		),
		false,
	);
	assert.equal(
		allExisting.ghCalls.filter((call) => call.cmd === "release create").length,
		0,
	);

	// Prerelease dry-run plan entry -> passes --prerelease ONLY for entries with prerelease: true.
	const prereleasePlan = {
		issue_comments: [],
		releases: [
			{
				tag_name: ABI_TAG,
				name: "abi v0.21.1 (2026-12-04)",
				body: "Grouped release for `abi`.\n",
				draft: true,
				prerelease: false,
			},
			{
				tag_name: RELEASE_TAG,
				name: "v0.26.0 (2026-12-04)",
				body: "Prerelease notes.\n",
				draft: true,
				prerelease: true,
			},
		],
	};
	const prereleaseRun = runReleasePrStep("create draft releases", {
		releasesByTag: {
			[ABI_TAG]: "missing",
			[RELEASE_TAG]: "missing",
		},
		publishReleasePlanJson: prereleasePlan,
	});
	assert.equal(prereleaseRun.status, 0, prereleaseRun.stderr);
	const prereleaseCreated = prereleaseRun.ghCalls.filter((call) =>
		call.cmd === "release create"
	);
	assert.equal(prereleaseCreated.length, 2);
	assert.equal(
		prereleaseCreated[0]?.args?.includes("--prerelease"),
		false,
		"non-prerelease entry must not pass --prerelease",
	);
	assert.equal(
		prereleaseCreated[1]?.args?.includes("--prerelease"),
		true,
		"prerelease: true entry must pass --prerelease to gh release create",
	);

	// Failure modes: non-empty primary draft, non-empty abi draft, moved remote tag, unexpected release view error.
	const failureCases: Array<[string, ReleasePrStepOptions]> = [
		[
			"non-empty partial primary draft",
			{
				releasesByTag: {
					[ABI_TAG]: { isDraft: false, assets: [] },
					[RELEASE_TAG]: { isDraft: true, assets: [{ name: "pina.tar.gz" }] },
				},
			},
		],
		[
			"non-empty abi draft",
			{
				releasesByTag: {
					[ABI_TAG]: { isDraft: true, assets: [{ name: "unexpected.bin" }] },
					[RELEASE_TAG]: "missing",
				},
			},
		],
		[
			"remote primary tag moved to wrong SHA",
			{
				releasesByTag: {
					[ABI_TAG]: "missing",
					[RELEASE_TAG]: "missing",
				},
				tagCommits: {
					[ABI_TAG]: RELEASE,
					[RELEASE_TAG]: MAIN,
				},
			},
		],
		[
			"remote abi tag moved to wrong SHA for published release",
			{
				releasesByTag: {
					[ABI_TAG]: { isDraft: false, assets: [] },
					[RELEASE_TAG]: { isDraft: true, assets: [] },
				},
				tagCommits: {
					[ABI_TAG]: MAIN,
					[RELEASE_TAG]: RELEASE,
				},
			},
		],
		[
			"unexpected gh release view API error",
			{
				releasesByTag: {
					[ABI_TAG]: "error",
					[RELEASE_TAG]: "missing",
				},
			},
		],
	];

	for (const [label, opts] of failureCases) {
		const result = runReleasePrStep("create draft releases", opts);
		assert.equal(result.status, 1, `expected failure for ${label}`);
		assert.equal(
			result.ghCalls.filter((call) => call.cmd === "release create").length,
			0,
			`must not create releases on failure (${label})`,
		);
		assert.equal(
			result.monochangeCalls.some((args) =>
				args.includes("publish-release") && !args.includes("--dry-run")
			),
			false,
			`must not run monochange publish-release on failure (${label})`,
		);
	}
});

test("dispatch release publishing verifies remote tag commits, skips published releases, and rejects partial drafts", () => {
	// Clean dispatch: both releases are empty drafts -> edits abi/* and dispatches publish.yml for v*.
	const cleanDispatch = runReleasePrStep("dispatch release publishing", {
		releasesByTag: {
			[ABI_TAG]: { isDraft: true, assets: [] },
			[RELEASE_TAG]: { isDraft: true, assets: [] },
		},
	});
	assert.equal(cleanDispatch.status, 0, cleanDispatch.stderr);
	const edits = cleanDispatch.ghCalls.filter((call) =>
		call.cmd === "release edit"
	);
	const dispatches = cleanDispatch.ghCalls.filter((call) =>
		call.cmd === "workflow run"
	);
	assert.equal(edits.length, 1);
	assert.deepEqual(edits[0]?.args, [
		ABI_TAG,
		"--draft=false",
		"--latest=false",
		"--repo",
		"pina-rs/pina",
	]);
	assert.equal(dispatches.length, 1);
	assert.deepEqual(dispatches[0]?.args, [
		"publish.yml",
		"--repo",
		"pina-rs/pina",
		"--ref",
		"main",
		"--field",
		`tag=${RELEASE_TAG}`,
		"--field",
		`checkout_ref=${RELEASE}`,
	]);

	// Retry with already-published abi/* and existing empty v* draft -> skips abi/* edit, dispatches v*.
	const retryDispatch = runReleasePrStep("dispatch release publishing", {
		releasesByTag: {
			[ABI_TAG]: { isDraft: false, assets: [] },
			[RELEASE_TAG]: { isDraft: true, assets: [] },
		},
	});
	assert.equal(retryDispatch.status, 0, retryDispatch.stderr);
	assert.equal(
		retryDispatch.ghCalls.filter((call) => call.cmd === "release edit").length,
		0,
		"already-published abi/* release must not be edited again",
	);
	assert.equal(
		retryDispatch.ghCalls.filter((call) => call.cmd === "workflow run").length,
		1,
		"empty v* draft must still be dispatched",
	);

	// Retry where both releases are already published -> skips edit and workflow dispatch.
	const allPublishedDispatch = runReleasePrStep("dispatch release publishing", {
		releasesByTag: {
			[ABI_TAG]: { isDraft: false, assets: [] },
			[RELEASE_TAG]: { isDraft: false, assets: [{ name: "pina.tar.gz" }] },
		},
	});
	assert.equal(allPublishedDispatch.status, 0, allPublishedDispatch.stderr);
	assert.equal(
		allPublishedDispatch.ghCalls.filter((call) => call.cmd === "release edit")
			.length,
		0,
	);
	assert.equal(
		allPublishedDispatch.ghCalls.filter((call) => call.cmd === "workflow run")
			.length,
		0,
	);

	// Failure modes: non-empty v* draft, non-empty abi/v* draft, moved tag before pre-flight, tag moved right before dispatch, missing release.
	const failureCases: Array<[string, ReleasePrStepOptions]> = [
		[
			"non-empty primary draft",
			{
				releasesByTag: {
					[ABI_TAG]: { isDraft: true, assets: [] },
					[RELEASE_TAG]: { isDraft: true, assets: [{ name: "pina.tar.gz" }] },
				},
			},
		],
		[
			"non-empty abi draft",
			{
				releasesByTag: {
					[ABI_TAG]: { isDraft: true, assets: [{ name: "unexpected.bin" }] },
					[RELEASE_TAG]: { isDraft: true, assets: [] },
				},
			},
		],
		[
			"remote primary tag moved to wrong SHA",
			{
				releasesByTag: {
					[ABI_TAG]: { isDraft: true, assets: [] },
					[RELEASE_TAG]: { isDraft: true, assets: [] },
				},
				tagCommits: {
					[ABI_TAG]: RELEASE,
					[RELEASE_TAG]: MAIN,
				},
			},
		],
		[
			"remote abi tag moved right before promotion",
			{
				releasesByTag: {
					[ABI_TAG]: { isDraft: true, assets: [] },
					[RELEASE_TAG]: { isDraft: true, assets: [] },
				},
				tagCommits: {
					[ABI_TAG]: [RELEASE, MAIN],
					[RELEASE_TAG]: RELEASE,
				},
			},
		],
		[
			"remote primary tag moved right before publish.yml dispatch",
			{
				releasesByTag: {
					[ABI_TAG]: { isDraft: false, assets: [] },
					[RELEASE_TAG]: { isDraft: true, assets: [] },
				},
				tagCommits: {
					[ABI_TAG]: RELEASE,
					[RELEASE_TAG]: [RELEASE, MAIN],
				},
			},
		],
		[
			"missing release before dispatch",
			{
				releasesByTag: {
					[ABI_TAG]: { isDraft: true, assets: [] },
					[RELEASE_TAG]: "missing",
				},
			},
		],
		[
			"ABI draft gains an asset after preflight before gh release edit",
			{
				releasesByTag: {
					[ABI_TAG]: [
						{ isDraft: true, assets: [] },
						{ isDraft: true, assets: [{ name: "tampered.bin" }] },
					],
					[RELEASE_TAG]: { isDraft: true, assets: [] },
				},
			},
		],
	];

	for (const [label, opts] of failureCases) {
		const result = runReleasePrStep("dispatch release publishing", opts);
		assert.equal(result.status, 1, `expected failure for ${label}`);
		assert.equal(
			result.ghCalls.filter((call) => call.cmd === "release edit").length,
			0,
			`must not edit releases on failure (${label})`,
		);
		assert.equal(
			result.ghCalls.filter((call) => call.cmd === "workflow run").length,
			0,
			`must not dispatch publish.yml on failure (${label})`,
		);
	}

	// ABI draft becomes already-published between preflight and promotion ->
	// skips `gh release edit` for ABI and still dispatches `publish.yml` for v*.
	const abiPublishedAfterPreflight = runReleasePrStep(
		"dispatch release publishing",
		{
			releasesByTag: {
				[ABI_TAG]: [
					{ isDraft: true, assets: [] },
					{ isDraft: false, assets: [] },
				],
				[RELEASE_TAG]: { isDraft: true, assets: [] },
			},
		},
	);
	assert.equal(
		abiPublishedAfterPreflight.status,
		0,
		abiPublishedAfterPreflight.stderr,
	);
	assert.equal(
		abiPublishedAfterPreflight.ghCalls.filter((call) =>
			call.cmd === "release edit"
		).length,
		0,
		"ABI release published after preflight must not be edited",
	);
	assert.equal(
		abiPublishedAfterPreflight.ghCalls.filter((call) =>
			call.cmd === "workflow run"
		).length,
		1,
		"primary v* draft must still be dispatched when ABI was already published",
	);
});

test("publish job serializes across tags with queue: max and computes latest flag before writes", () => {
	const publish = readFileSync(
		new URL("../workflows/publish.yml", import.meta.url),
		"utf8",
	);
	assert.match(
		publish,
		/^concurrency:\n {2}group: \$\{\{ github\.workflow \}\}-\$\{\{ inputs\.tag \|\| github\.ref_name \}\}\n(?:\s+#.*\n)* {2}cancel-in-progress: false$/m,
		"top-level workflow concurrency must remain per-tag with cancel-in-progress: false",
	);
	const publishJob = publish.split("\n  publish:\n")[1];
	assert.ok(publishJob, "Missing publish job");
	assert.match(
		publishJob,
		/^ {4}concurrency:\n {6}group: \$\{\{ github\.workflow \}\}-publish\n {6}cancel-in-progress: false\n {6}queue: max$/m,
		"publish job must serialize across tags with cancel-in-progress: false and queue: max",
	);

	const verifyIdx = publishJob.indexOf(
		"      - name: verify sealed release before packaging\n",
	);
	const latestIdx = publishJob.indexOf(
		"      - name: determine release latest flag\n",
	);
	const prepareIdx = publishJob.indexOf(
		"      - name: prepare npm packages\n",
	);
	const publishPkgsIdx = publishJob.indexOf(
		"      - name: publish packages with monochange\n",
	);
	const publishDraftIdx = publishJob.indexOf(
		"      - name: publish draft release\n",
	);
	assert.ok(verifyIdx !== -1, "Missing verify sealed release before packaging");
	assert.ok(latestIdx !== -1, "Missing determine release latest flag");
	assert.ok(prepareIdx !== -1, "Missing prepare npm packages");
	assert.ok(publishPkgsIdx !== -1, "Missing publish packages with monochange");
	assert.ok(publishDraftIdx !== -1, "Missing publish draft release");
	assert.ok(
		verifyIdx < latestIdx &&
			latestIdx < prepareIdx &&
			prepareIdx < publishPkgsIdx &&
			publishPkgsIdx < publishDraftIdx,
		"determine release latest flag must run after verify sealed release before packaging and before packaging, registry publish, and draft promotion",
	);

	const latestStep = publishJob
		.slice(latestIdx)
		.split("\n      - name: ")[0];
	assert.match(latestStep, /^ {8}id: release_latest$/m);
	assert.match(
		latestStep,
		/node \.release-tools\/scripts\/release-assets\.ts latest-flag "\$RELEASE_TAG"/,
		"determine release latest flag must invoke shared release-assets.ts latest-flag helper",
	);

	const publishDraftStep = publishJob.slice(publishDraftIdx);
	assert.match(
		publishDraftStep,
		/LATEST_FLAG: \$\{\{ steps\.release_latest\.outputs\.flag \}\}/,
		"publish draft release must receive LATEST_FLAG from steps.release_latest.outputs.flag",
	);
	assert.match(
		publishDraftStep,
		/node \.release-tools\/scripts\/release-assets\.ts latest-flag "\$RELEASE_TAG"/,
		"publish draft release must recheck live releases via shared release-assets.ts latest-flag helper",
	);
});

test("create release tags re-verifies live protected main supersession with bounded re-read before pushing tags", () => {
	// 1. Stable live main -> succeeds on attempt 1 (read + confirm).
	const valid = runReleasePrStep("create release tags", {
		env: { RELEASE_SHA: RELEASE },
		liveMainBranch: { protected: true, commit: { sha: NEWER_MAIN } },
		releaseRecordsByFrom: {
			[NEWER_MAIN]: makeReleaseRecord({
				resolved_commit: NEWER_MAIN,
				record_commit: RELEASE,
				distance: 2,
			}),
		},
	});
	assert.equal(valid.status, 0, valid.stderr);
	assert.equal(
		valid.ghCalls.filter((call) =>
			call.cmd === "api" &&
			call.endpoint === "repos/pina-rs/pina/branches/main" &&
			call.jqExpr === "select(.protected == true) | .commit.sha"
		).length,
		2,
		"create release tags must read and re-confirm live protected main",
	);
	assert.ok(
		valid.gitCalls.some((args) =>
			args[0] === "fetch" &&
			args[1] === "--no-tags" &&
			args[2] === "origin" &&
			args[3] === NEWER_MAIN
		),
		"create release tags must fetch live_main_sha before reading its release record",
	);
	assert.ok(
		valid.monochangeCalls.some((args) =>
			args.includes("release-record") &&
			args.includes(NEWER_MAIN) &&
			args.includes(".record_commit")
		),
		"create release tags must check release-record from live_main_sha",
	);
	assert.ok(
		valid.monochangeCalls.some((args) =>
			args.includes("tag-release") &&
			args.includes(RELEASE) &&
			args.includes("--push=true")
		),
		"create release tags must run monochange step tag-release after verification passes",
	);

	// 2. Ordinary non-release advancement between read and re-read -> retries
	// and succeeds once main stabilizes with record_commit == RELEASE.
	const nonReleaseAdvance = runReleasePrStep("create release tags", {
		env: { RELEASE_SHA: RELEASE },
		liveMainBranch: [
			{ protected: true, commit: { sha: MAIN } },
			{ protected: true, commit: { sha: NEWER_MAIN } },
			{ protected: true, commit: { sha: NEWER_MAIN } },
			{ protected: true, commit: { sha: NEWER_MAIN } },
		],
		releaseRecordsByFrom: {
			[MAIN]: makeReleaseRecord({
				resolved_commit: MAIN,
				record_commit: RELEASE,
				distance: 1,
			}),
			[NEWER_MAIN]: makeReleaseRecord({
				resolved_commit: NEWER_MAIN,
				record_commit: RELEASE,
				distance: 2,
			}),
		},
	});
	assert.equal(nonReleaseAdvance.status, 0, nonReleaseAdvance.stderr);
	assert.ok(
		nonReleaseAdvance.monochangeCalls.some((args) =>
			args.includes("tag-release") && args.includes(RELEASE)
		),
		"ordinary non-release advancement on main should succeed on retry",
	);

	// Failure cases must fail closed and NEVER invoke monochange tag-release.
	const movingMainShas = [
		"1".repeat(40),
		"2".repeat(40),
		"3".repeat(40),
		"4".repeat(40),
		"5".repeat(40),
		"6".repeat(40),
	];
	const failureCases: Array<[string, ReleasePrStepOptions]> = [
		[
			"newer release landed on live main after authorization",
			{
				env: { RELEASE_SHA: RELEASE },
				liveMainBranch: { protected: true, commit: { sha: NEWER_MAIN } },
				releaseRecordsByFrom: {
					[NEWER_MAIN]: makeReleaseRecord({
						resolved_commit: NEWER_MAIN,
						record_commit: NEWER_RELEASE,
						distance: 0,
					}),
				},
			},
		],
		[
			"newer release landed on live main between read and re-read",
			{
				env: { RELEASE_SHA: RELEASE },
				liveMainBranch: [
					{ protected: true, commit: { sha: MAIN } },
					{ protected: true, commit: { sha: NEWER_MAIN } },
					{ protected: true, commit: { sha: NEWER_MAIN } },
				],
				releaseRecordsByFrom: {
					[MAIN]: makeReleaseRecord({
						resolved_commit: MAIN,
						record_commit: RELEASE,
						distance: 1,
					}),
					[NEWER_MAIN]: makeReleaseRecord({
						resolved_commit: NEWER_MAIN,
						record_commit: NEWER_RELEASE,
						distance: 0,
					}),
				},
			},
		],
		[
			"live main kept moving across all 3 bounded re-read attempts",
			{
				env: { RELEASE_SHA: RELEASE },
				liveMainBranch: movingMainShas.map((sha) => ({
					protected: true,
					commit: { sha },
				})),
				releaseRecordsByFrom: Object.fromEntries(
					movingMainShas.map((sha) => [
						sha,
						makeReleaseRecord({
							resolved_commit: sha,
							record_commit: RELEASE,
							distance: 1,
						}),
					]),
				),
			},
		],
		[
			"live main branch is unprotected",
			{
				env: { RELEASE_SHA: RELEASE },
				liveMainBranch: { protected: false, commit: { sha: NEWER_MAIN } },
			},
		],
		[
			"live main branch returned non-SHA",
			{
				env: { RELEASE_SHA: RELEASE },
				liveMainBranch: { protected: true, commit: { sha: "not-a-sha" } },
			},
		],
		[
			"GitHub API failure querying live main",
			{
				env: { RELEASE_SHA: RELEASE },
				liveMainBranch: "error",
			},
		],
		[
			"git fetch failure for live main SHA",
			{
				env: { RELEASE_SHA: RELEASE },
				liveMainBranch: { protected: true, commit: { sha: NEWER_MAIN } },
				gitFetchExitCode: 1,
			},
		],
		[
			"monochange release-record failure on live main",
			{
				env: { RELEASE_SHA: RELEASE },
				liveMainBranch: { protected: true, commit: { sha: NEWER_MAIN } },
				releaseRecordsByFrom: {
					[NEWER_MAIN]: "error",
				},
			},
		],
		[
			"monochange release-record returns invalid SHA on live main",
			{
				env: { RELEASE_SHA: RELEASE },
				liveMainBranch: { protected: true, commit: { sha: NEWER_MAIN } },
				releaseRecordsByFrom: {
					[NEWER_MAIN]: { record_commit: "invalid-sha" },
				},
			},
		],
		[
			"invalid RELEASE_SHA",
			{
				env: { RELEASE_SHA: "not-a-sha" },
			},
		],
	];

	for (const [label, opts] of failureCases) {
		const result = runReleasePrStep("create release tags", opts);
		assert.equal(result.status, 1, `expected failure for ${label}`);
		assert.equal(
			result.monochangeCalls.some((args) => args.includes("tag-release")),
			false,
			`must not run tag-release on failure (${label})`,
		);
	}
});

/** Run the actual `determine release latest flag` step from publish.yml with mocked GitHub API. */
function runDetermineReleaseLatestFlagStep(options: {
	releaseTag: string;
	releasesPages?: unknown;
	apiFailure?: boolean;
}) {
	const source = readFileSync(
		new URL("../workflows/publish.yml", import.meta.url),
		"utf8",
	);
	const section = source
		.split("      - name: determine release latest flag\n")[1]
		?.split("\n      - name: ")[0];
	assert.ok(section, "Missing workflow step: determine release latest flag");
	const body = section.split("        run: |\n")[1]?.split(
		/\n        [a-z-]+:/,
	)[0];
	assert.ok(body, "Missing shell script: determine release latest flag");
	const script = body.split("\n").map((line) => line.slice(10)).join("\n");

	const root = mkdtempSync(join(tmpdir(), "pina-determine-latest-flag-"));
	const bin = join(root, "bin");
	const tools = join(root, ".release-tools/scripts");
	const ghLog = join(root, "gh-calls");
	const outputFile = join(root, "output");
	const releasesPagesFixture = join(root, "releases-pages.json");
	mkdirSync(bin, { recursive: true });
	mkdirSync(tools, { recursive: true });
	copyFileSync(
		new URL("../../scripts/release-assets.ts", import.meta.url),
		join(tools, "release-assets.ts"),
	);
	writeFileSync(ghLog, "");
	writeFileSync(outputFile, "");
	writeFileSync(
		releasesPagesFixture,
		JSON.stringify(options.releasesPages ?? [[]]),
	);

	const mockGh = `#!${process.execPath}
import { appendFileSync, readFileSync } from "node:fs";
const args = process.argv.slice(2);
appendFileSync(process.env.GH_LOG, JSON.stringify(args) + "\\n");
if (args[0] === "api") {
  let endpoint = "";
  let paginate = false;
  let slurp = false;
  for (let i = 1; i < args.length; i += 1) {
    const arg = args[i];
    if (arg === "--paginate") {
      paginate = true;
      continue;
    }
    if (arg === "--slurp") {
      slurp = true;
      continue;
    }
    if (!arg.startsWith("-") && !endpoint) {
      endpoint = arg;
    }
  }
  if (endpoint === "repos/pina-rs/pina/releases?per_page=100") {
    if (!paginate || !slurp) {
      throw new Error("Expected --paginate --slurp on releases endpoint");
    }
    if (process.env.API_FAILURE === "true") {
      process.stderr.write("HTTP 503: Service Unavailable\\n");
      process.exit(1);
    }
    process.stdout.write(readFileSync(process.env.RELEASES_PAGES_FIXTURE, "utf8"));
    process.exit(0);
  }
  throw new Error("Unexpected api endpoint: " + endpoint);
}
throw new Error("Unexpected gh command: " + args.join(" "));
`;

	try {
		writeFileSync(join(bin, "gh"), mockGh, { mode: 0o755 });
		const result = spawnSync("bash", ["-euo", "pipefail", "-c", script], {
			cwd: root,
			encoding: "utf8",
			env: {
				...process.env,
				PATH: `${bin}:${process.env.PATH}`,
				GITHUB_REPOSITORY: "pina-rs/pina",
				GITHUB_OUTPUT: outputFile,
				RELEASE_TAG: options.releaseTag,
				RELEASES_PAGES_FIXTURE: releasesPagesFixture,
				API_FAILURE: options.apiFailure ? "true" : "false",
				GH_LOG: ghLog,
			},
		});
		const ghCalls = readFileSync(ghLog, "utf8")
			.split("\n")
			.filter((line) => line.length > 0)
			.map((line) => JSON.parse(line) as string[]);
		return {
			...result,
			output: readFileSync(outputFile, "utf8"),
			ghCalls,
		};
	} finally {
		rmSync(root, { recursive: true, force: true });
	}
}

/** Run the actual `publish draft release` step from publish.yml with mocked GitHub CLI. */
function runPublishDraftReleaseStep(options: {
	releaseTag: string;
	latestFlag?: string;
	releasesPages?: unknown;
	apiFailure?: boolean;
}) {
	const source = readFileSync(
		new URL("../workflows/publish.yml", import.meta.url),
		"utf8",
	);
	const section = source.split("      - name: publish draft release\n")[1];
	assert.ok(section, "Missing workflow step: publish draft release");
	const body = section.split("        run: |\n")[1]?.split(
		/\n        [a-z-]+:/,
	)[0];
	assert.ok(body, "Missing shell script: publish draft release");
	const script = body.split("\n").map((line) => line.slice(10)).join("\n");

	const root = mkdtempSync(join(tmpdir(), "pina-publish-draft-release-"));
	const bin = join(root, "bin");
	const assets = join(root, "sealed-release/assets");
	const manifest = join(root, "sealed-release/manifest.sha256");
	const tools = join(root, ".release-tools/scripts");
	const ghLog = join(root, "gh-calls");
	const releasesPagesFixture = join(root, "releases-pages.json");
	mkdirSync(bin, { recursive: true });
	mkdirSync(assets, { recursive: true });
	mkdirSync(tools, { recursive: true });
	writeFileSync(join(assets, "pina-linux-v1.tar.gz"), "built archive");
	const digest = createManifest(assets, manifest);
	copyFileSync(
		new URL("../../scripts/release-assets.ts", import.meta.url),
		join(tools, "release-assets.ts"),
	);
	writeFileSync(ghLog, "");
	writeFileSync(
		releasesPagesFixture,
		JSON.stringify(options.releasesPages ?? [[]]),
	);

	const mockGh = `#!${process.execPath}
import { appendFileSync, cpSync, mkdirSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
const args = process.argv.slice(2);
const root = process.env.RUNNER_TEMP;
appendFileSync(process.env.GH_LOG, JSON.stringify(args) + "\\n");
if (args[0] === "api") {
  let endpoint = "";
  let paginate = false;
  let slurp = false;
  for (let i = 1; i < args.length; i += 1) {
    const arg = args[i];
    if (arg === "--paginate") {
      paginate = true;
      continue;
    }
    if (arg === "--slurp") {
      slurp = true;
      continue;
    }
    if (!arg.startsWith("-") && !endpoint) {
      endpoint = arg;
    }
  }
  if (endpoint === "repos/pina-rs/pina/releases?per_page=100") {
    if (!paginate || !slurp) {
      throw new Error("Expected --paginate --slurp on releases endpoint");
    }
    if (process.env.API_FAILURE === "true") {
      process.stderr.write("HTTP 503: Service Unavailable\\n");
      process.exit(1);
    }
    process.stdout.write(readFileSync(process.env.RELEASES_PAGES_FIXTURE, "utf8"));
    process.exit(0);
  }
  throw new Error("Unexpected api endpoint: " + endpoint);
}
if (args[0] === "release" && args[1] === "view") {
  process.exit(0);
}
if (args[0] === "release" && args[1] === "upload") {
  mkdirSync(join(root, "draft"), { recursive: true });
  for (const name of readdirSync(join(root, "sealed-release/assets"))) {
    cpSync(join(root, "sealed-release/assets", name), join(root, "draft", name));
  }
  cpSync(join(root, "sealed-release/manifest.sha256"), join(root, "draft/manifest.sha256"));
  process.exit(0);
}
if (args[0] === "release" && args[1] === "download") {
  const dir = args[args.indexOf("--dir") + 1];
  for (const name of readdirSync(join(root, "draft"))) {
    cpSync(join(root, "draft", name), join(dir, name));
  }
  process.exit(0);
}
if (args[0] === "release" && args[1] === "edit") {
  process.exit(0);
}
throw new Error("Unexpected gh command: " + args.join(" "));
`;

	try {
		writeFileSync(join(bin, "gh"), mockGh, { mode: 0o755 });
		const env: NodeJS.ProcessEnv = {
			...process.env,
			PATH: `${bin}:${process.env.PATH}`,
			RUNNER_TEMP: root,
			MANIFEST_SHA256: digest,
			GITHUB_REPOSITORY: "pina-rs/pina",
			RELEASE_TAG: options.releaseTag,
			RELEASES_PAGES_FIXTURE: releasesPagesFixture,
			API_FAILURE: options.apiFailure ? "true" : "false",
			GH_LOG: ghLog,
		};
		if (options.latestFlag !== undefined) {
			env.LATEST_FLAG = options.latestFlag;
		} else {
			delete env.LATEST_FLAG;
		}
		const result = spawnSync("bash", ["-euo", "pipefail", "-c", script], {
			cwd: root,
			encoding: "utf8",
			env,
		});
		const ghCalls = readFileSync(ghLog, "utf8")
			.split("\n")
			.filter((line) => line.length > 0)
			.map((line) => JSON.parse(line) as string[]);
		return { ...result, ghCalls };
	} finally {
		rmSync(root, { recursive: true, force: true });
	}
}

test("determine release latest flag uses paginated primary release lookup with BigInt SemVer 2.0.0", () => {
	const published = (tagName: string) => ({
		draft: false,
		prerelease: false,
		tag_name: tagName,
	});
	const draft = (tagName: string | null) => ({
		draft: true,
		prerelease: false,
		tag_name: tagName,
	});
	const prerelease = (tagName: string) => ({
		draft: false,
		prerelease: true,
		tag_name: tagName,
	});

	const cases: Array<{
		label: string;
		releaseTag: string;
		releasesPages: unknown;
		expectedLatestFlag: "--latest" | "--latest=false";
	}> = [
		{
			label: "empty paginated releases [[]]",
			releaseTag: "v0.26.0",
			releasesPages: [[]],
			expectedLatestFlag: "--latest",
		},
		{
			label:
				"ignores abi/v*, draft (including null tag), and prerelease entries when none are newer published primary releases",
			releaseTag: "v0.26.0",
			releasesPages: [
				[
					published("abi/v99.0.0"),
					draft("v99.0.0"),
					draft(null),
					prerelease("v99.0.0-rc.1"),
					published("v0.25.0"),
				],
			],
			expectedLatestFlag: "--latest",
		},
		{
			label:
				"ignores abi/v*, draft, and prerelease entries while still detecting a strictly newer published primary v* release on a later page",
			releaseTag: "v0.26.0",
			releasesPages: [
				[
					published("abi/v99.0.0"),
					draft("v99.0.0"),
					prerelease("v99.0.0-rc.1"),
					published("v0.25.0"),
				],
				[
					published("v0.27.0"),
				],
			],
			expectedLatestFlag: "--latest=false",
		},
		{
			label: "release newer than existing primary across multi-digit minor",
			releaseTag: "v0.10.0",
			releasesPages: [[published("v0.9.0")]],
			expectedLatestFlag: "--latest",
		},
		{
			label: "release equal to existing primary (build metadata ignored)",
			releaseTag: "v0.26.0+build.1",
			releasesPages: [[published("v0.26.0+build.99")]],
			expectedLatestFlag: "--latest",
		},
		{
			label: "strictly newer patch already published",
			releaseTag: "v0.26.0",
			releasesPages: [[published("v0.26.1")]],
			expectedLatestFlag: "--latest=false",
		},
		{
			label: "strictly newer major already published",
			releaseTag: "v0.26.0",
			releasesPages: [[published("v1.0.0")]],
			expectedLatestFlag: "--latest=false",
		},
		{
			label: "strictly newer multi-digit minor already published",
			releaseTag: "v0.9.0",
			releasesPages: [[published("v0.10.0")]],
			expectedLatestFlag: "--latest=false",
		},
		{
			label: "stable release strictly newer than prerelease of same version",
			releaseTag: "v0.26.0-rc.1",
			releasesPages: [[published("v0.26.0")]],
			expectedLatestFlag: "--latest=false",
		},
		{
			label:
				"BigInt core precision detects strictly newer minor above MAX_SAFE_INTEGER",
			releaseTag: "v1.9007199254740992.0",
			releasesPages: [[published("v1.9007199254740993.0")]],
			expectedLatestFlag: "--latest=false",
		},
		{
			label:
				"BigInt core precision promotes when release is newer above MAX_SAFE_INTEGER",
			releaseTag: "v1.9007199254740993.0",
			releasesPages: [[published("v1.9007199254740992.0")]],
			expectedLatestFlag: "--latest",
		},
		{
			label:
				"BigInt numeric prerelease identifier detects strictly newer prerelease above MAX_SAFE_INTEGER",
			releaseTag: "v1.0.0-rc.9007199254740992",
			releasesPages: [[published("v1.0.0-rc.9007199254740993")]],
			expectedLatestFlag: "--latest=false",
		},
		{
			label:
				"BigInt numeric prerelease identifier promotes when release is newer above MAX_SAFE_INTEGER",
			releaseTag: "v1.0.0-rc.9007199254740993",
			releasesPages: [[published("v1.0.0-rc.9007199254740992")]],
			expectedLatestFlag: "--latest",
		},
		{
			label:
				"SemVer §11 numeric prerelease has lower precedence than alphanumeric",
			releaseTag: "v1.0.0-1",
			releasesPages: [[published("v1.0.0-alpha")]],
			expectedLatestFlag: "--latest=false",
		},
		{
			label:
				"SemVer §11 alphanumeric prerelease has higher precedence than numeric",
			releaseTag: "v1.0.0-alpha",
			releasesPages: [[published("v1.0.0-1")]],
			expectedLatestFlag: "--latest",
		},
		{
			label:
				"SemVer §11 lexical ASCII ordering for alphanumeric prerelease identifiers",
			releaseTag: "v1.0.0-A",
			releasesPages: [[published("v1.0.0-a")]],
			expectedLatestFlag: "--latest=false",
		},
		{
			label:
				"SemVer §11 longer prerelease identifier list has higher precedence than shorter prefix",
			releaseTag: "v1.0.0-alpha",
			releasesPages: [[published("v1.0.0-alpha.1")]],
			expectedLatestFlag: "--latest=false",
		},
		{
			label: "SemVer §11 longer prerelease promotes over shorter prefix",
			releaseTag: "v1.0.0-alpha.1",
			releasesPages: [[published("v1.0.0-alpha")]],
			expectedLatestFlag: "--latest",
		},
	];

	for (const tc of cases) {
		const result = runDetermineReleaseLatestFlagStep({
			releaseTag: tc.releaseTag,
			releasesPages: tc.releasesPages,
		});
		assert.equal(result.status, 0, `${tc.label}: ${result.stderr}`);
		assert.ok(
			result.ghCalls.some((args) =>
				args[0] === "api" &&
				args.includes("--paginate") &&
				args.includes("--slurp") &&
				args.includes("repos/pina-rs/pina/releases?per_page=100")
			),
			`expected paginated slurped releases lookup for ${tc.label}`,
		);
		assert.equal(
			result.output,
			`flag=${tc.expectedLatestFlag}\n`,
			`unexpected GITHUB_OUTPUT for ${tc.label}`,
		);
	}

	// Fail-closed error cases: must exit non-zero and emit no output.
	const failureCases: Array<{
		label: string;
		releaseTag: string;
		releasesPages?: unknown;
		apiFailure?: boolean;
	}> = [
		{
			label: "HTTP 503 API failure from releases?per_page=100",
			releaseTag: "v0.26.0",
			apiFailure: true,
		},
		{
			label: "invalid RELEASE_TAG with leading zero",
			releaseTag: "v01.0.0",
			releasesPages: [[]],
		},
		{
			label: "invalid RELEASE_TAG with leading zero numeric prerelease",
			releaseTag: "v1.0.0-01",
			releasesPages: [[]],
		},
		{
			label: "non-v* RELEASE_TAG",
			releaseTag: "abi/v0.21.1",
			releasesPages: [[]],
		},
		{
			label: "empty outer slurped array",
			releaseTag: "v0.26.0",
			releasesPages: [],
		},
		{
			label: "non-array slurped payload",
			releaseTag: "v0.26.0",
			releasesPages: { releases: [] },
		},
		{
			label: "non-array page element",
			releaseTag: "v0.26.0",
			releasesPages: [{}],
		},
		{
			label: "non-object release entry",
			releaseTag: "v0.26.0",
			releasesPages: [[null]],
		},
		{
			label: "non-boolean draft flag",
			releaseTag: "v0.26.0",
			releasesPages: [[{
				draft: "false",
				prerelease: false,
				tag_name: "v0.25.0",
			}]],
		},
		{
			label: "non-string published tag_name",
			releaseTag: "v0.26.0",
			releasesPages: [[{ draft: false, prerelease: false, tag_name: null }]],
		},
		{
			label: "unparseable published primary v* release tag",
			releaseTag: "v0.26.0",
			releasesPages: [[published("v0.27.0"), published("vnot-semver")]],
		},
		{
			label:
				"published primary v* tag with invalid leading-zero numeric prerelease",
			releaseTag: "v0.26.0",
			releasesPages: [[published("v0.27.0-01")]],
		},
	];

	for (const tc of failureCases) {
		const result = runDetermineReleaseLatestFlagStep({
			releaseTag: tc.releaseTag,
			releasesPages: tc.releasesPages,
			apiFailure: tc.apiFailure,
		});
		assert.notEqual(result.status, 0, `expected failure for ${tc.label}`);
		assert.equal(
			result.output,
			"",
			`must not write GITHUB_OUTPUT on failure (${tc.label})`,
		);
	}
});

test("publish draft release validates LATEST_FLAG, rechecks live releases before edit, and fails closed on errors", () => {
	const cases: Array<{
		label: string;
		latestFlag: string;
		releasesPages: unknown;
		expectedFinalFlag: "--latest" | "--latest=false";
	}> = [
		{
			label: "preflight --latest stays --latest when no newer release landed",
			latestFlag: "--latest",
			releasesPages: [[]],
			expectedFinalFlag: "--latest",
		},
		{
			label: "preflight --latest=false stays --latest=false",
			latestFlag: "--latest=false",
			releasesPages: [[]],
			expectedFinalFlag: "--latest=false",
		},
		{
			label:
				"external newer primary release published before edit demotes preflight --latest to --latest=false",
			latestFlag: "--latest",
			releasesPages: [[{
				draft: false,
				prerelease: false,
				tag_name: "v0.27.0",
			}]],
			expectedFinalFlag: "--latest=false",
		},
	];

	for (const tc of cases) {
		const result = runPublishDraftReleaseStep({
			releaseTag: "v0.26.0",
			latestFlag: tc.latestFlag,
			releasesPages: tc.releasesPages,
		});
		assert.equal(result.status, 0, `${tc.label}: ${result.stderr}`);
		assert.ok(
			result.ghCalls.some((args) =>
				args[0] === "api" &&
				args.includes("--paginate") &&
				args.includes("--slurp") &&
				args.includes("repos/pina-rs/pina/releases?per_page=100")
			),
			`expected pre-edit paginated releases recheck (${tc.label})`,
		);
		const editCall = result.ghCalls.find((args) =>
			args[0] === "release" && args[1] === "edit"
		);
		assert.deepEqual(editCall, [
			"release",
			"edit",
			"v0.26.0",
			"--draft=false",
			tc.expectedFinalFlag,
			"--repo",
			"pina-rs/pina",
		]);
	}

	// Transient 5xx during pre-edit recheck must fail closed before gh release edit.
	const recheckFailure = runPublishDraftReleaseStep({
		releaseTag: "v0.26.0",
		latestFlag: "--latest",
		apiFailure: true,
	});
	assert.notEqual(recheckFailure.status, 0, "expected 5xx recheck failure");
	assert.equal(
		recheckFailure.ghCalls.some((args) =>
			args[0] === "release" && args[1] === "edit"
		),
		false,
		"must not call gh release edit when pre-edit recheck fails",
	);

	const invalidFlags: Array<[string, string | undefined]> = [
		["unset LATEST_FLAG", undefined],
		["empty LATEST_FLAG", ""],
		["unexpected boolean value", "--latest=true"],
		["unrelated flag", "--prerelease"],
		["extra injected argument", "--latest --prerelease"],
	];

	for (const [label, latestFlag] of invalidFlags) {
		const result = runPublishDraftReleaseStep({
			releaseTag: "v0.26.0",
			latestFlag,
		});
		assert.notEqual(result.status, 0, `expected failure for ${label}`);
		assert.equal(
			result.ghCalls.length,
			0,
			`must fail closed before any gh release mutation (${label})`,
		);
	}
});

test("release-pr tag job exercises dry-run selection and verified release_sha handoff end-to-end when release_sha != HEAD", () => {
	assert.notEqual(RELEASE, MAIN, "test requires verified release_sha != HEAD");

	const attempt1FailedJobs = makeDryRunJobs({ attempt: 1, headSha: RELEASE })
		.map((job, idx) => (idx === 2 ? { ...job, conclusion: "failure" } : job));
	const attempt2Jobs = makeDryRunJobs({ attempt: 2, headSha: RELEASE });
	const baseOptions: ReleasePrStepOptions = {
		liveMainBranch: { protected: true, commit: { sha: MAIN } },
		releaseRecordsByFrom: {
			[RELEASE]: makeReleaseRecord({
				resolved_commit: RELEASE,
				record_commit: RELEASE,
				distance: 0,
			}),
			[MAIN]: makeReleaseRecord({
				resolved_commit: MAIN,
				record_commit: RELEASE,
				distance: 1,
			}),
		},
		runJson: makeDryRunMetadata({ head_sha: RELEASE, run_attempt: 2 }),
		jobPagesByAttempt: {
			1: [{ jobs: attempt1FailedJobs }],
			2: [{ jobs: attempt2Jobs }],
		},
	};

	const cases: Array<{
		label: string;
		dryRunId: string;
		resolveJobLog?: string;
		runWatchExitCode?: number;
		expectSuccess: boolean;
		expectedFailedStep?: string;
		expectFreshPreview: boolean;
	}> = [
		{
			label:
				"absent dry_run_id dispatches one fresh preview and hands off verified RELEASE_SHA",
			dryRunId: "",
			expectSuccess: true,
			expectFreshPreview: true,
		},
		{
			label:
				"absent dry_run_id with failing fresh preview halts via gh run watch --exit-status with 0 downstream writes",
			dryRunId: "",
			runWatchExitCode: 1,
			expectSuccess: false,
			expectedFailedStep: "dispatch publish dry run for the release tree",
			expectFreshPreview: true,
		},
		{
			label:
				"valid dry_run_id skips fresh preview and hands off verified RELEASE_SHA",
			dryRunId: DRY_RUN_ID,
			resolveJobLog: makeResolveJobLog(RELEASE_TAG, RELEASE),
			expectSuccess: true,
			expectFreshPreview: false,
		},
		{
			label:
				"rejected dry_run_id fails closed before any preview dispatch or write step",
			dryRunId: DRY_RUN_ID,
			resolveJobLog: makeResolveJobLog(RELEASE_TAG, MAIN),
			expectSuccess: false,
			expectedFailedStep: "verify existing publish dry run",
			expectFreshPreview: false,
		},
	];

	for (const tc of cases) {
		const result = runReleasePrTagJob({
			...baseOptions,
			dryRunId: tc.dryRunId,
			headSha: MAIN,
			releaseSha: RELEASE,
			resolveJobLog: tc.resolveJobLog,
			runWatchExitCode: tc.runWatchExitCode,
		});

		const previewDispatches = result.ghCalls.filter((call) =>
			call.cmd === "workflow run" &&
			Array.isArray(call.args) &&
			call.args.includes("dry_run=true")
		);
		const realDispatches = result.ghCalls.filter((call) =>
			call.cmd === "workflow run" &&
			Array.isArray(call.args) &&
			!call.args.includes("dry_run=true")
		);
		const runWatches = result.ghCalls.filter((call) =>
			call.cmd === "run watch"
		);
		const releaseCreates = result.ghCalls.filter((call) =>
			call.cmd === "release create"
		);
		const releaseEdits = result.ghCalls.filter((call) =>
			call.cmd === "release edit"
		);
		const tagReleaseCalls = result.monochangeCalls.filter((args) =>
			args.includes("tag-release")
		);
		const commentCalls = result.monochangeCalls.filter((args) =>
			args.includes("comment-released-issues")
		);

		if (!tc.expectSuccess) {
			assert.notEqual(result.status, 0, `${tc.label}: expected failure`);
			assert.equal(result.failedStep, tc.expectedFailedStep);
			if (tc.expectFreshPreview) {
				assert.equal(previewDispatches.length, 1, `${tc.label}: 1 preview`);
				assert.equal(runWatches.length, 1, `${tc.label}: 1 run watch`);
				assert.ok(
					runWatches[0]?.args?.includes("--exit-status"),
					`${tc.label}: gh run watch must pass --exit-status`,
				);
			} else {
				assert.ok(
					!result.executedSteps.includes(
						"dispatch publish dry run for the release tree",
					),
					`${tc.label}: must not reach dispatch preview step`,
				);
				assert.equal(previewDispatches.length, 0, `${tc.label}: 0 previews`);
				assert.equal(runWatches.length, 0, `${tc.label}: 0 run watches`);
			}
			assert.equal(realDispatches.length, 0, `${tc.label}: 0 real dispatches`);
			assert.equal(tagReleaseCalls.length, 0, `${tc.label}: 0 tag-release`);
			assert.equal(releaseCreates.length, 0, `${tc.label}: 0 release create`);
			assert.equal(releaseEdits.length, 0, `${tc.label}: 0 release edit`);
			assert.equal(commentCalls.length, 0, `${tc.label}: 0 issue comments`);
			continue;
		}

		assert.equal(result.status, 0, `${tc.label}: ${result.stderr}`);
		assert.deepEqual(result.stepOutputs.release_target, {
			sha: RELEASE,
			tag: RELEASE_TAG,
		});

		if (tc.expectFreshPreview) {
			assert.ok(
				result.skippedSteps.includes("verify existing publish dry run"),
				`${tc.label}: verify existing publish dry run must be skipped`,
			);
			assert.ok(
				result.executedSteps.includes(
					"dispatch publish dry run for the release tree",
				),
				`${tc.label}: dispatch publish dry run must run`,
			);
			assert.equal(previewDispatches.length, 1, `${tc.label}: 1 preview`);
			assert.deepEqual(previewDispatches[0]?.args, [
				"publish.yml",
				"--repo",
				"pina-rs/pina",
				"--ref",
				"main",
				"-f",
				`tag=${RELEASE_TAG}`,
				"-f",
				`checkout_ref=${RELEASE}`,
				"-f",
				"dry_run=true",
			]);
			assert.equal(runWatches.length, 1, `${tc.label}: gh run watch must run`);
			assert.ok(
				runWatches[0]?.args?.includes("--exit-status"),
				`${tc.label}: gh run watch must pass --exit-status`,
			);
		} else {
			assert.ok(
				result.executedSteps.includes("verify existing publish dry run"),
				`${tc.label}: verify existing publish dry run must run`,
			);
			assert.ok(
				result.skippedSteps.includes(
					"dispatch publish dry run for the release tree",
				),
				`${tc.label}: dispatch publish dry run must be skipped`,
			);
			assert.equal(previewDispatches.length, 0, `${tc.label}: 0 previews`);
			assert.equal(runWatches.length, 0, `${tc.label}: 0 run watches`);
		}

		// Every downstream write command must carry verified RELEASE (never HEAD/MAIN).
		assert.equal(tagReleaseCalls.length, 1, `${tc.label}: 1 tag-release`);
		assert.deepEqual(tagReleaseCalls[0], [
			"--log-level=debug",
			"step",
			"tag-release",
			"--from",
			RELEASE,
			"--push=true",
			"--format",
			"json",
		]);

		assert.equal(releaseCreates.length, 2, `${tc.label}: 2 draft creates`);
		for (const [idx, expectedTag] of [ABI_TAG, RELEASE_TAG].entries()) {
			const args = releaseCreates[idx]?.args ?? [];
			assert.equal(args[0], expectedTag);
			assert.ok(args.includes("--draft"));
			assert.equal(args[args.indexOf("--target") + 1], RELEASE);
			assert.ok(!args.includes(MAIN) && !args.includes("HEAD"));
		}

		assert.equal(releaseEdits.length, 1, `${tc.label}: 1 abi edit`);
		assert.deepEqual(releaseEdits[0]?.args, [
			ABI_TAG,
			"--draft=false",
			"--latest=false",
			"--repo",
			"pina-rs/pina",
		]);

		assert.equal(realDispatches.length, 1, `${tc.label}: 1 real dispatch`);
		assert.deepEqual(realDispatches[0]?.args, [
			"publish.yml",
			"--repo",
			"pina-rs/pina",
			"--ref",
			"main",
			"--field",
			`tag=${RELEASE_TAG}`,
			"--field",
			`checkout_ref=${RELEASE}`,
		]);

		assert.equal(commentCalls.length, 1, `${tc.label}: 1 issue comment call`);
		assert.deepEqual(commentCalls[0], [
			"--log-level=debug",
			"step",
			"comment-released-issues",
			`--from-ref=${RELEASE}`,
			"--auto-close-issues",
		]);

		// Belt-and-suspenders check: no downstream write command passed MAIN or HEAD.
		for (
			const args of [
				...previewDispatches.map((c) => c.args ?? []),
				...realDispatches.map((c) => c.args ?? []),
				...releaseCreates.map((c) => c.args ?? []),
				...tagReleaseCalls,
				...commentCalls,
			]
		) {
			assert.ok(
				!args.some((arg) => arg.includes(MAIN) || arg.includes("HEAD")),
				`${tc.label}: downstream command must never pass HEAD/MAIN: ${
					JSON.stringify(args)
				}`,
			);
		}
	}
});
