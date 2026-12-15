import assert from "node:assert/strict";
import {
	existsSync,
	mkdirSync,
	mkdtempSync,
	readFileSync,
	writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import test from "node:test";
import vm from "node:vm";

import {
	buildLanding,
	parseBenchmarks,
	parseCapabilities,
	renderBenchmarks,
	renderLanding,
	renderStats,
	workspaceVersion,
} from "../docs/build-landing.ts";

const root = resolve(import.meta.dirname, "../..");
const read = (path: string) => readFileSync(join(root, path), "utf8");

const comparison = `# Framework comparison

<!-- BEGIN GENERATED: framework-comparison -->

### Hello world

| Framework | Version | Size (bytes) | \`hello\` CU | vs Pinocchio size |
| --- | --- | ---: | ---: | ---: |
| Pina | 1.0.0 | 1,000 | 100 | −50% |
| Pinocchio (hand-written) | 0.11.2 | 2,000 | 90 | +0% |
| Anchor v1 | 1.2.1 | 50,000 | 400 | +2400% |

### Counter

| Framework | Version | Size (bytes) | \`initialize\` CU | \`increment\` CU | vs Pinocchio size |
| --- | --- | ---: | ---: | ---: | ---: |
| Pina | 1.0.0 | 5,000 | 1,500 | 300 | +0% |
| Pinocchio (hand-written) | 0.11.2 | 5,000 | 1,400 | 1,500 | +0% |
| Anchor v1 | 1.2.1 | 100,000 | 12,000 | 9,000 | +1900% |

<!-- END GENERATED: framework-comparison -->
`;

const readme = `### Capabilities

| Capability | Pina | Anchor v1 |
| --- | --- | --- |
| **Version compared** | v<!-- generated -->1.0.0<!-- end --> | 1.2.1 |
| \`no_std\` runtime | ✅ allocation-free | ❌ std + heap |
| Zero-copy | ✅ | 🟡 opt-in \`AccountLoader\` |
`;

test("benchmarks parse from the generated comparison tables", () => {
	const benchmarks = parseBenchmarks(comparison);
	assert.deepEqual(benchmarks.hello[0], {
		framework: "Pina",
		version: "1.0.0",
		bytes: 1000,
		cu: { hello: 100 },
	});
	assert.deepEqual(benchmarks.counter[2].cu, {
		initialize: 12000,
		increment: 9000,
	});
});

test("benchmarks without their generated markers are rejected", () => {
	assert.throws(
		() => parseBenchmarks("### Hello world\n"),
		/generated region markers/,
	);
});

test("benchmarks without a Pina row are rejected", () => {
	assert.throws(
		() => parseBenchmarks(comparison.replace(/^\| Pina \|.*\n/gm, "")),
		/no Pina measurement/,
	);
});

test("capabilities keep statuses, notes, and the compared versions", () => {
	const matrix = parseCapabilities(readme);
	assert.deepEqual(matrix.frameworks, ["Pina", "Anchor v1"]);
	assert.deepEqual(matrix.versions, ["v1.0.0", "1.2.1"]);
	assert.equal(matrix.rows[0].name, "<code>no_std</code> runtime");
	assert.deepEqual(matrix.rows[0].cells, [
		{ status: "yes", note: "allocation-free" },
		{ status: "no", note: "std + heap" },
	]);
	assert.deepEqual(matrix.rows[1].cells[1], {
		status: "partial",
		note: "opt-in <code>AccountLoader</code>",
	});
});

test("capability cells without a status mark are rejected", () => {
	assert.throws(
		() => parseCapabilities(readme.replace("❌ std + heap", "Planned")),
		/"`no_std` runtime" has a cell without a status mark: "Planned"/,
	);
});

test("the workspace version comes from [workspace.package]", () => {
	const manifest = `[package]
version = "0.0.0"

[workspace.package]
version = "1.2.3"
`;
	assert.equal(workspaceVersion(manifest), "1.2.3");
	assert.throws(() => workspaceVersion('[package]\nversion = "1"\n'));
});

test("stat tiles are computed from the measurements", () => {
	const stats = renderStats(parseBenchmarks(comparison));
	assert.match(stats, /1,000<span class="stat-unit">bytes/);
	assert.match(stats, /50% smaller than hand-written Pinocchio/);
	assert.match(stats, /50×/);
	assert.match(stats, /30× less compute than Anchor v1/);
});

test("an outlier bar is drawn past an axis break", () => {
	const html = renderBenchmarks(parseBenchmarks(comparison));
	assert.match(html, /class="bar is-broken"/);
	assert.match(html, /50× Pina/);
});

test("unknown template values and blocks fail the render", () => {
	const sources = { manifest: read("Cargo.toml"), comparison, readme };
	assert.throws(
		() => renderLanding("{{missing}}", sources),
		/unknown landing value/,
	);
	assert.throws(
		() => renderLanding("<!-- pina:missing -->", sources),
		/unknown landing block/,
	);
});

test("the committed landing page renders from the repository's sources", () => {
	const book = mkdtempSync(join(tmpdir(), "pina-landing-"));
	assert.throws(() => buildLanding(book), /does not look like a built book/);

	writeFileSync(join(book, "introduction.html"), "");
	mkdirSync(join(book, "landing"));
	buildLanding(book);

	const html = readFileSync(join(book, "index.html"), "utf8");
	assert.doesNotMatch(html, /\{\{|<!-- pina:/);
	assert.match(html, new RegExp(`v${workspaceVersion(read("Cargo.toml"))}`));
	assert.match(html, /class="matrix"/);
	assert.match(html, /Pina \(unchecked hello\)/);
	assert.match(html, /id="tab-vault-size"/);
	assert.match(html, /id="tab-treasury-size"/);
	assert.match(html, /id="tab-treasury-execute"/);
	assert.match(
		html,
		/Unchecked Pina hello omits the program ID, signer, and exact payload-length checks/,
	);
	assert.ok(
		readFileSync(join(book, "landing/fonts/inter-latin-wght-normal.woff2"))
			.length > 0,
	);
});

test("buildLanding copies fallback fonts individually when only one face is shared", () => {
	const book = mkdtempSync(join(tmpdir(), "pina-landing-partial-fonts-"));
	writeFileSync(join(book, "introduction.html"), "");
	mkdirSync(join(book, "fonts"));
	writeFileSync(
		join(book, "fonts/inter-latin-wght-normal-12345678.woff2"),
		"shared-inter",
	);

	buildLanding(book);

	const html = readFileSync(join(book, "index.html"), "utf8");
	assert.match(html, /fonts\/inter-latin-wght-normal-12345678\.woff2/);
	assert.match(html, /landing\/fonts\/fraunces-latin-opsz-italic\.woff2/);
	assert.equal(
		existsSync(join(book, "landing/fonts/inter-latin-wght-normal.woff2")),
		false,
	);
	assert.equal(
		existsSync(join(book, "landing/fonts/fraunces-latin-opsz-italic.woff2")),
		true,
	);
	assert.equal(
		existsSync(join(book, "landing/fonts/fraunces-latin-opsz-normal.woff2")),
		true,
	);
});

test("buildLanding shares mdBook content-hashed SVG and PNG favicons", () => {
	const book = mkdtempSync(join(tmpdir(), "pina-landing-favicons-"));
	writeFileSync(join(book, "introduction.html"), "");
	writeFileSync(join(book, "favicon-12345678.svg"), "<svg/>");
	writeFileSync(join(book, "favicon-abcdef01.png"), "png");

	buildLanding(book);

	const html = readFileSync(join(book, "index.html"), "utf8");
	assert.match(html, /href="favicon-12345678\.svg"/);
	assert.match(html, /href="favicon-abcdef01\.png"/);
	assert.equal(existsSync(join(book, "landing/favicon.svg")), false);
});

test("landing assets stay within size and preload budgets", () => {
	const ogBytes = readFileSync(join(root, "docs/landing/og.png")).length;
	assert.ok(
		ogBytes <= 80_000,
		`docs/landing/og.png regressed to ${ogBytes} bytes (budget <= 80,000 bytes)`,
	);

	const landingCss = read("docs/landing/landing.css");
	assert.match(landingCss, /--bg:\s*light-dark\(/);
	assert.doesNotMatch(landingCss, /:root\[data-theme="dark"\]\s*\{[^}]*--bg:/);

	const book = mkdtempSync(join(tmpdir(), "pina-landing-budget-"));
	writeFileSync(join(book, "introduction.html"), "");
	buildLanding(book);

	const html = readFileSync(join(book, "index.html"), "utf8");
	const htmlBytes = Buffer.byteLength(html, "utf8");
	assert.ok(
		htmlBytes <= 100_000,
		`built landing index.html regressed to ${htmlBytes} bytes (budget <= 100,000 bytes)`,
	);

	const fontPreloads = html.match(/<link rel="preload"[^>]*as="font"[^>]*>/g) ??
		[];
	assert.equal(
		fontPreloads.length,
		2,
		`expected 2 critical font preloads (Inter + Fraunces normal), found ${fontPreloads.length}`,
	);
});

test("landing.js runs rAF reveal callbacks and prefetches only eligible internal links", () => {
	const landingJs = read("docs/landing/landing.js");

	const makeClassList = (initial: string[] = []) => {
		const set = new Set(initial);
		return {
			add: (...names: string[]) => names.forEach((n) => set.add(n)),
			remove: (...names: string[]) => names.forEach((n) => set.delete(n)),
			contains: (name: string) => set.has(name),
			toggle: (name: string, force?: boolean) => {
				const on = force === undefined ? !set.has(name) : Boolean(force);
				if (on) {
					set.add(name);
				} else {
					set.delete(name);
				}
				return on;
			},
		};
	};

	const runLanding = (
		connection?: { saveData?: boolean; effectiveType?: string },
	) => {
		const rafQueue: Array<() => void> = [];
		const docListeners = new Map<string, Array<(event: unknown) => void>>();
		const headLinks: Array<Record<string, string>> = [];
		const observers: Array<{
			cb: (
				entries: Array<{ isIntersecting: boolean; target: unknown }>,
			) => void;
			observed: unknown[];
			unobserved: unknown[];
		}> = [];

		const bars = { classList: makeClassList(["bars"]) };
		const visiblePanel = {
			querySelector: (sel: string) => (sel === ".bars" ? bars : null),
		};
		const chartTarget = {
			classList: makeClassList(["chart"]),
			getBoundingClientRect: () => ({ top: 1200 }),
			querySelector: (sel: string) =>
				sel === ".chart-panel:not([hidden])" ? visiblePanel : null,
		};
		const aboveFoldCard = {
			classList: makeClassList(["card"]),
			getBoundingClientRect: () => ({ top: 100 }),
			querySelector: () => null,
		};
		const nav = {
			offsetHeight: 64,
			classList: makeClassList(),
		};
		const hero = { classList: makeClassList(["hero"]) };
		const rootEl = {
			classList: makeClassList(["no-js"]),
			dataset: {} as Record<string, string>,
		};

		class FakeIntersectionObserver {
			cb: (
				entries: Array<{ isIntersecting: boolean; target: unknown }>,
			) => void;
			observed: unknown[] = [];
			unobserved: unknown[] = [];
			constructor(
				cb: (
					entries: Array<{ isIntersecting: boolean; target: unknown }>,
				) => void,
			) {
				this.cb = cb;
				observers.push(this);
			}
			observe(target: unknown) {
				this.observed.push(target);
			}
			unobserve(target: unknown) {
				this.unobserved.push(target);
			}
		}

		const documentStub = {
			documentElement: rootEl,
			activeElement: null,
			head: {
				appendChild: (node: Record<string, string>) => {
					headLinks.push(node);
					return node;
				},
			},
			createElement: (tag: string) => ({ tagName: tag.toUpperCase() }),
			getElementById: () => null,
			querySelector: (sel: string) => {
				if (sel === "[data-nav]") {
					return nav;
				}
				if (sel === ".hero") {
					return hero;
				}
				return null;
			},
			querySelectorAll: (sel: string) => {
				if (sel.includes(".chart")) {
					return [aboveFoldCard, chartTarget];
				}
				return [];
			},
			addEventListener: (type: string, fn: (event: unknown) => void) => {
				const list = docListeners.get(type) ?? [];
				list.push(fn);
				docListeners.set(type, list);
			},
		};

		const sandbox: Record<string, unknown> = {
			document: documentStub,
			location: {
				origin: "https://pina.rs",
				href: "https://pina.rs/index.html",
			},
			navigator: { connection },
			localStorage: { setItem: () => {} },
			IntersectionObserver: FakeIntersectionObserver,
			requestAnimationFrame: (cb: () => void) => {
				rafQueue.push(cb);
				return rafQueue.length;
			},
			setTimeout: () => 0,
			matchMedia: () => ({ matches: false }),
			innerHeight: 800,
		};
		sandbox.window = sandbox;

		vm.runInNewContext(landingJs, sandbox);

		return {
			rafQueue,
			docListeners,
			headLinks,
			observers,
			bars,
			chartTarget,
			aboveFoldCard,
			nav,
			rootEl,
		};
	};

	const makeLink = (opts: {
		href: string;
		origin?: string;
		target?: string;
		download?: boolean;
	}) => {
		const link = {
			href: opts.href,
			origin: opts.origin ?? new URL(opts.href).origin,
			target: opts.target ?? "",
			hasAttribute: (name: string) =>
				name === "download" && Boolean(opts.download),
			closest: (sel: string) => (sel === "a[href]" ? link : null),
		};
		return link;
	};

	// 1. Default connection: execute deferred scroll-reveal rAF, chart reveal -> reveal-bars rAF,
	//    and pointerover prefetch filtering.
	const env = runLanding({ saveData: false, effectiveType: "4g" });
	assert.equal(env.rafQueue.length, 1);
	env.rafQueue.shift()!();
	assert.equal(env.rootEl.classList.contains("reveal-ready"), true);
	assert.equal(env.aboveFoldCard.classList.contains("is-in"), true);
	assert.equal(env.chartTarget.classList.contains("is-in"), false);
	assert.equal(env.observers.length, 2);

	// Nav observer toggles `is-page` when hero leaves viewport.
	env.observers[0].cb([{ isIntersecting: false, target: {} }]);
	assert.equal(env.nav.classList.contains("is-page"), true);

	// Chart observer triggers replayBars -> queues second rAF that adds `reveal-bars`.
	env.observers[1].cb([{ isIntersecting: true, target: env.chartTarget }]);
	assert.equal(env.chartTarget.classList.contains("is-in"), true);
	assert.equal(env.bars.classList.contains("reveal-bars"), false);
	assert.equal(env.rafQueue.length, 1);
	env.rafQueue.shift()!();
	assert.equal(env.bars.classList.contains("reveal-bars"), true);

	const pointerHandlers = env.docListeners.get("pointerover") ?? [];
	assert.equal(pointerHandlers.length, 1);
	const dispatchOver = (target: unknown) => {
		for (const fn of pointerHandlers) {
			fn({ target });
		}
	};

	// Eligible internal .html link adds exactly one prefetch hint (deduped on repeat hover).
	dispatchOver(makeLink({ href: "https://pina.rs/introduction.html#top" }));
	dispatchOver(makeLink({ href: "https://pina.rs/introduction.html#section" }));
	assert.equal(env.headLinks.length, 1);
	assert.equal(env.headLinks[0].rel, "prefetch");
	assert.equal(env.headLinks[0].as, "document");
	assert.equal(env.headLinks[0].href, "https://pina.rs/introduction.html");

	// Excluded links add zero hints: external, download, new-tab, non-.html, current page.
	dispatchOver(makeLink({ href: "https://example.com/guide.html" }));
	dispatchOver(
		makeLink({ href: "https://pina.rs/book.html", download: true }),
	);
	dispatchOver(
		makeLink({ href: "https://pina.rs/other.html", target: "_blank" }),
	);
	dispatchOver(makeLink({ href: "https://pina.rs/spec.pdf" }));
	dispatchOver(makeLink({ href: "https://pina.rs/index.html#hero" }));
	assert.equal(env.headLinks.length, 1);

	// 2. Data-saver and 2G connections skip prefetch registration entirely.
	const saveDataEnv = runLanding({ saveData: true, effectiveType: "4g" });
	assert.equal((saveDataEnv.docListeners.get("pointerover") ?? []).length, 0);

	const slowEnv = runLanding({ saveData: false, effectiveType: "slow-2g" });
	assert.equal((slowEnv.docListeners.get("pointerover") ?? []).length, 0);
});
