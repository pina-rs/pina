//! Command-line interface definition and user-facing help.

use std::ffi::OsString;
use std::path::PathBuf;

use clap::ArgGroup;
use clap::Parser;
use clap::Subcommand;
use clap::ValueEnum;
use clap_complete::Shell;
use pina_cli::GenerationMode;

/// Build, inspect, and generate artifacts for Pina Solana programs.
#[derive(Parser, Debug)]
#[command(
	name = "pina",
	bin_name = "pina",
	version,
	about = "Build, test, inspect, and generate artifacts for Pina Solana programs",
	long_about = "Build, test, inspect, and generate artifacts for Pina Solana programs.\n\nUse \
	              'pina init' to start a program, 'pina lint' for the 7-rule compiler security lint \
	              set, 'pina locks' and 'pina map' to inspect account locking and program topology, \
	              'pina spec' to scaffold formal-verification specs (Kani, qedsvm, CVLR), 'pina \
	              migrations' and 'pina abi' for versioned on-chain account migrations, 'pina \
	              build' for SBF binaries and IDLs, 'pina test' for SBF integration, 'pina test \
	              --unit' for the fast native/Mollusk loop, 'pina dev' for a persistent Surfpool \
	              network, 'pina generate' for typed clients (Rust, Solana Kit, TypeScript, Dart, \
	              CPI crates, CLIs), 'pina rehearse' to replay real traffic against an upgrade, \
	              'pina deploy' for explicit cluster deployment, 'pina release' for 4-stage \
	              content-addressed releases, and 'pina verify' for deployed-program verification. \
	              Use 'pina cpi' for standalone CPI crates, 'pina import' to adopt another \
	              program's IDL, 'pina profile' for static and DWARF trace CU profiling, 'pina \
	              explain' to decode errors, 'pina doctor' for agent-readable diagnostics, 'pina \
	              tools' for managed tools such as Surfpool, 'pina keys' for program identity, \
	              'pina skill' and 'pina docs' for offline agent and reference docs, 'pina \
	              snapshot' for CLI surface contracts, and 'pina completions' for shell \
	              integration.",
	next_line_help = true,
	arg_required_else_help = true,
	after_help = "Examples:\n  pina init counter_program\n  cd counter_program && pina build\n  \
	              pina lint\n  pina tools install surfpool\n  pina test\n  pina test --unit\n  \
	              pina dev --yes\n  pina generate --client rust --client typescript\n  pina \
	              migrations sync\n  pina doctor --json\n  pina keys\n  pina cpi --idl ./idl.json \
	              --output ./clients/program-cpi\n  pina import switchboard --program-id \
	              SBondMDrcV3K4kxZR1HNVT7osZxAHVHgYXL5Ze1oMUv --idl ./idl.json\n  pina idl --path \
	              ./programs/counter_program --output ./idls/counter_program.json\n  pina profile \
	              ./target/deploy/counter_program.so --json\n  pina rehearse --network devnet\n  \
	              pina deploy --cluster localnet --payer ~/.config/solana/id.json \
	              --upgrade-authority ~/.config/solana/id.json --dry-run\n  pina release prepare \
	              --env mainnet --json\n\nAgent discovery:\n  \
	              Run 'pina skill' to list all bundled agent skill topics (pina, project-setup, \
	              program-authoring, migrations, cli-and-codegen, testing).\n  Run 'pina skill \
	              read <topic>' to print raw Markdown for any topic offline, or 'pina skill \
	              install --dir <directory>' to install the full skill.\n  Run 'pina docs' to \
	              list bundled architecture, IDL, and validation reference topics.\n  Run 'pina \
	              <command> --help' for inputs, outputs, exit codes, and '--json' support.\n  For \
	              deployment verification, run 'pina verify --help' and inspect the selected leaf \
	              command."
)]
pub(crate) struct Cli {
	#[command(subcommand)]
	pub(crate) command: Commands,
}

/// Operations supported by the Pina toolchain.
#[derive(Subcommand, Debug)]
pub(crate) enum Commands {
	/// Build the current Pina program for SBF and generate its IDL.
	///
	/// Discovers the nearest pina.toml or Cargo package, runs the release SBF
	/// build, publishes the program at target/deploy/<program>.so, and writes the
	/// Codama IDL to target/idl/<program>.json. With --verify, Pina performs a
	/// native air-gapped container build against pinned `anza-xyz/platform-tools`
	/// digests and writes a content-addressed in-toto v1 / v2 build record.
	#[command(
		after_help = "Examples:\n  pina build\n  pina build --verify\n  pina build --verify \
		              --platform-tools v1.58 --sbpf-arch v3\n  pina build --verify --features logs \
		              --no-default-features\n  pina build --verify --solana-verify\n  pina build \
		              --project ./programs/counter\n\nVerified builds:\n  --verify runs Pina's \
		              native two-phase hermetic container build (Docker or Podman) with \
		              --network=none, --read-only, and SHA-256-pinned platform-tools, emitting a \
		              v2 in-toto build record. Pass --solana-verify to use the optional external \
		              solana-verify 0.5.2 backend instead. This creates a deterministic build; it \
		              does not compare with an on-chain program.\n\nProject discovery:\n  Pina \
		              searches from --project (or the current directory) toward the filesystem \
		              root for pina.toml. Existing Cargo projects without pina.toml are \
		              discovered with cargo metadata. CARGO_TARGET_DIR is respected."
	)]
	Build(Box<BuildArgs>),

	/// Run Pina's official security lints against the current program.
	///
	/// Discovers the nearest pina.toml or Cargo package, resolves a
	/// `pina_lint_driver` built for the project's active toolchain, and runs
	/// cargo check with the driver as `RUSTC_WORKSPACE_WRAPPER`. Lint levels
	/// configured in the [lints] table of pina.toml are honored. Use --fix to apply
	/// machine-applicable suggestions; review every resulting source change.
	#[command(
		after_help = "Examples:\n  pina lint\n  pina lint --fix\n  pina lint --project \
		              ./programs/counter\n  pina lint --explain require_program_check_before_cpi\n  \
		              pina lint --build-driver\n\nTooling:\n  A lint driver only loads against \
		              the exact compiler revision it was built with, so `pina lint` resolves one \
		              for the toolchain the project activates: the bundled driver when it \
		              matches, a driver cached for that revision, or a download from this CLI's \
		              release. A toolchain Pina publishes no driver for can be linted with \
		              --build-driver, which compiles the driver from the matching pina_lints \
		              release using the active toolchain, and `pina doctor` reports the resolved \
		              driver and the remedy when none is available. --fix applies only \
		              machine-applicable suggestions and allows Cargo to edit dirty, staged, or \
		              not-yet-versioned working trees; inspect the diff before committing."
	)]
	Lint {
		/// Directory inside the project to discover. Defaults to the current directory.
		#[arg(
			short,
			long,
			default_value = ".",
			hide_default_value = true,
			value_name = "DIR"
		)]
		project: PathBuf,

		/// Apply machine-applicable lint suggestions to the working tree.
		#[arg(long)]
		fix: bool,

		/// Build the lint driver from source with the active toolchain.
		///
		/// Use this on a toolchain Pina publishes no prebuilt driver for. The
		/// build compiles the `pina_lints` release matching this CLI, so it needs
		/// the `rustc-dev` and `rust-src` components of the active toolchain.
		#[arg(long)]
		build_driver: bool,

		/// Print the full reference for one lint and exit without linting.
		///
		/// Accepts the lint name, with or without the `pina::` prefix. The same
		/// reference is available for every lint under `docs/src/lint-reference.md`.
		#[arg(long, value_name = "LINT")]
		explain: Option<String>,
	},

	/// Report which instructions can never run in parallel.
	///
	/// Solana runs two transactions in parallel only when neither write-locks
	/// an account the other locks. Pina reads the program source, sorts every
	/// instruction account into fixed, keyed, and caller-chosen addresses, and
	/// reports hotspots: fixed accounts, such as a PDA whose seeds are all
	/// constants, that serialize every instruction writing them.
	#[command(
		after_help = "Examples:\n  pina locks\n  pina locks --json\n  pina locks --project \
		              ./programs/privacy_pool\n  pina locks --deny-hotspots\n\nAccepting a \
		              hotspot:\n  List intentional hotspots by account name in `[locks] allow` in \
		              pina.toml. Allowed hotspots are still reported; an entry that names no \
		              hotspot is an error.\n\nExit status:\n  1 when --deny-hotspots finds a \
		              hotspot that is not allowed, or when the analysis fails."
	)]
	Locks {
		/// Directory inside the project to discover. Defaults to the current directory.
		#[arg(
			short,
			long,
			default_value = ".",
			hide_default_value = true,
			value_name = "DIR"
		)]
		project: PathBuf,

		/// Emit a stable machine-readable JSON document.
		#[arg(long)]
		json: bool,

		/// Exit with status 1 when a hotspot is not listed in `[locks] allow`.
		#[arg(long)]
		deny_hotspots: bool,
	},

	/// Render an interactive map of the program's instructions and account locks.
	///
	/// Writes one self-contained HTML file, with no network access, that charts
	/// which accounts every instruction writes and reads, the hotspots `pina
	/// locks` reports, and the instructions that block each other. Select an
	/// instruction or an account for its docs, constraints, PDA derivation, and
	/// conflicts.
	#[command(
		after_help = "Examples:\n  pina map\n  open \"$(pina map)\"\n  pina map --project \
		              ./programs/privacy_pool\n  pina map --output ./docs/program-map.html\n  pina \
		              map --json\n\nOutput:\n  The HTML file is written to <target>/pina/map.html \
		              unless --output names another path. stdout carries only the written path, so \
		              the command composes with `open` and `xdg-open`; progress goes to stderr. \
		              --json prints the map's data instead: the `pina locks --json` document plus \
		              instructionDetails and accountTypes."
	)]
	Map {
		/// Directory inside the project to discover. Defaults to the current directory.
		#[arg(
			short,
			long,
			default_value = ".",
			hide_default_value = true,
			value_name = "DIR"
		)]
		project: PathBuf,

		/// Write the HTML map to FILE instead of `<target>/pina/map.html`.
		#[arg(short, long, value_name = "FILE", conflicts_with = "json")]
		output: Option<PathBuf>,

		/// Print the map's data as a stable machine-readable JSON document instead of writing HTML.
		#[arg(long)]
		json: bool,
	},

	/// Generate formal specification cards and verifier skeletons from the current program.
	///
	/// Parses the program's accounts, PDAs, instructions, errors, migration
	/// envelopes, and static write-lock report into reviewable verification
	/// artifacts: Markdown Spec Cards (`markdown`), Rust `#[cfg(kani)]` guard
	/// harnesses (`kani`), `qedsvm` v0.11.0 `.qedoverlay.toml` scaffolds
	/// (`qedoverlay`), Certora CVLR rule skeletons (`cvlr`), or versioned JSON
	/// (`json`). Economic invariants remain explicit `TODO(human)` markers.
	#[command(
		after_help = "Examples:\n  pina spec\n  pina spec --project ./examples/counter_program\n  \
		              pina spec --format kani --instruction increment\n  pina spec --format \
		              qedoverlay --output ./proofs/program.qedoverlay.toml\n  pina spec --format \
		              cvlr --output ./certora/spec.rs\n  pina spec --format json\n\nOutput:\n  \
		              Writes to stdout unless --output names a destination file. When --output is \
		              supplied, stdout carries only the written path and progress goes to stderr."
	)]
	Spec {
		/// Directory inside the project to discover. Defaults to the current directory.
		#[arg(
			short,
			long,
			default_value = ".",
			hide_default_value = true,
			value_name = "DIR"
		)]
		project: PathBuf,

		/// Specification output format.
		#[arg(long, value_enum, default_value = "markdown", value_name = "FORMAT")]
		format: SpecFormatArg,

		/// Restrict output to a single instruction (any case style).
		#[arg(long, value_name = "NAME")]
		instruction: Option<String>,

		/// Write the rendered specification atomically to FILE instead of stdout.
		#[arg(short, long, value_name = "FILE")]
		output: Option<PathBuf>,
	},

	/// Create and verify checked-in ABI migrations.
	///
	/// `create` snapshots the current desired schema. It rewrites an unpublished
	/// draft in place and advances only after that version has been published.
	/// `check` is the non-mutating build/CI gate. `status` reports the same checks.
	Migrations {
		#[command(subcommand)]
		command: Box<MigrationCommands>,
	},

	/// Inspect the Pina ABI document contract and computed layouts.
	///
	/// `schema` prints the JSON Schema of a document version, so editors, CI
	/// jobs, and non-Rust toolchains can validate a checked-in manifest or
	/// publication ledger without trusting its bytes. `layout` prints the
	/// computed byte layout, field offsets, sizes, and SHA-256 hashes for every
	/// contract recorded in `migrations/manifest.json`.
	Abi {
		#[command(subcommand)]
		command: AbiCommands,
	},

	/// Generate configured clients for the current Pina program.
	///
	/// Discovers the project, refreshes its IDL, and generates only the selected
	/// client ecosystems. Repeat --client to override pina.toml. CPI (`cpi`),
	/// Rust (`rust`), and Rust CLI (`cli-rust`) generation do not invoke Node.js.
	#[command(
		after_help = "Examples:\n  pina generate\n  pina generate --client rust\n  pina generate \
		              --client typescript --client dart\n  pina generate --project \
		              ./programs/counter --output ./generated\n  pina generate --mode update \
		              --no-scaffold\n\nConfiguration:\n  [clients]\n  output = \"clients\"\n  \
		              languages = [\"cpi\", \"rust\", \"cli-rust\"]\n  mode = \"auto\"\n  \
		              scaffold = true\n\n  [clients.cpi]\n  output = \"onchain/cpi\"\n\n  \
		              [clients.cli_rust]\n  output = \"clients/rust-cli\""
	)]
	Generate {
		/// Directory inside the project to discover. Defaults to the current directory.
		#[arg(
			short,
			long,
			default_value = ".",
			hide_default_value = true,
			value_name = "DIR"
		)]
		project: PathBuf,

		/// Client ecosystem to generate. Repeat to override pina.toml.
		#[arg(long = "client", value_enum, value_name = "LANGUAGE")]
		clients: Vec<ClientArg>,

		/// Override the configured client output directory. Configured
		/// outputs stay inside the Git worktree; only this flag publishes
		/// outside it.
		#[arg(short, long, value_name = "DIR")]
		output: Option<PathBuf>,

		/// Override how existing client destinations are handled. Selecting
		/// `overwrite` is an operator decision: pina.toml cannot request it.
		#[arg(long, value_enum, value_name = "MODE")]
		mode: Option<GenerationMode>,

		/// Generate source files without package manifests or crate entrypoints.
		#[arg(long)]
		no_scaffold: bool,

		/// Executable used to invoke TypeScript, Dart, or rust-kit renderers.
		/// Defaults to npx, which resolves the pinned packages isolated from
		/// the project; pass a Node executable to resolve packages from the
		/// project on purpose.
		#[arg(
			long,
			default_value = "npx",
			hide_default_value = true,
			value_name = "COMMAND"
		)]
		npx: String,
	},

	/// Generate a standalone Pina CPI crate from a Codama or Anchor IDL.
	///
	/// Codama IDLs are rendered natively. Anchor IDLs are normalized through
	/// Codama before the same Pina renderer runs. Use --stdin when a Codama
	/// visitor needs to pass its current, potentially transformed root node.
	#[command(
		after_help = "Examples:\n  pina cpi --idl ./target/idl/counter.json --output \
		              ./clients/counter-cpi\n  pina cpi --idl ./target/idl/anchor.json --output \
		              ./clients/anchor-cpi\n  cat ./idl.json | pina cpi --stdin --output \
		              ./clients/program-cpi\n\nAnchor IDLs:\n  Raw Anchor IDLs require Node.js. \
		              Pina invokes @codama/nodes-from-anchor through npx. Codama root-node IDLs \
		              do not invoke Node.js."
	)]
	Cpi {
		/// Codama or Anchor IDL file to render.
		#[arg(long, value_name = "FILE", required_unless_present = "stdin")]
		idl: Option<PathBuf>,

		/// Read a normalized Codama root-node IDL from standard input.
		#[arg(long, conflicts_with = "idl")]
		stdin: bool,

		/// Directory to create as the standalone CPI crate.
		#[arg(short, long, value_name = "DIR")]
		output: PathBuf,

		/// How to handle an existing output directory.
		#[arg(long, value_enum, default_value = "auto", value_name = "MODE")]
		mode: GenerationMode,

		/// Generate source files without Cargo.toml or src/lib.rs.
		#[arg(long)]
		no_scaffold: bool,

		/// Executable used to normalize Anchor IDLs. Defaults to npx.
		#[arg(
			long,
			default_value = "npx",
			hide_default_value = true,
			value_name = "COMMAND"
		)]
		npx: String,
		/// Skip instructions the renderer cannot express instead of failing
		/// the render; skipped instructions are listed in the generated
		/// `instructions/mod.rs`.
		#[arg(long, default_value_t = false)]
		skip_unsupported_instructions: bool,
	},

	/// Import a foreign program's IDL as a supported CPI crate.
	///
	/// Fetches the IDL from a file, a URL, or the program's on-chain canonical
	/// metadata, renders a standalone Pina CPI crate, and stamps the generated
	/// README with provenance: the IDL's SHA-256, where it came from, and the
	/// generator version. Re-running against an unchanged IDL is a no-op, and
	/// running it against a changed one rewrites the crate and updates the
	/// provenance block.
	#[command(after_help = "Examples:\n  pina import switchboard --program-id \
		              SBondMDrcV3K4kxZR1HNVT7osZxAHVHgYXL5Ze1oMUv --idl \
		              ./idls/on_demand.json\n  pina import metaplex --program-id \
		              metaqbxxUerdq28cj1RbAWkYQm3ybzjb6a8bt518x1s --url \
		              https://example.com/token_metadata.json\n  pina import squads \
		              --program-id SQDS4ep65T869zMMBKyuUq6aD6EgTu8psMjkvj52pCf --cluster \
		              mainnet-beta\n\nProvenance:\n  The generated README records the IDL \
		              SHA-256, the source it came from, and the generator version, so a \
		              reviewer can tell what a committed CPI crate was built from.")]
	Import {
		/// Name for the imported crate, used as `clients/cpi/<name>`.
		#[arg(value_name = "NAME")]
		name: String,

		/// Program ID the CPI crate targets.
		#[arg(long, value_name = "PUBKEY")]
		program_id: String,

		/// Read the IDL from a local file.
		#[arg(long, value_name = "FILE", conflicts_with_all = ["url", "cluster"])]
		idl: Option<PathBuf>,

		/// Fetch the IDL from an HTTP(S) URL.
		#[arg(long, value_name = "URL", conflicts_with = "cluster")]
		url: Option<String>,

		/// Fetch the IDL from a cluster's canonical program metadata.
		#[arg(long, value_name = "CLUSTER", default_value = "mainnet-beta")]
		cluster: String,

		/// Directory to write the crate into. Defaults to `clients/cpi`.
		#[arg(long, value_name = "DIR")]
		output: Option<PathBuf>,

		/// How to handle an existing output directory.
		#[arg(long, value_enum, default_value = "auto", value_name = "MODE")]
		mode: GenerationMode,

		/// Executable used to normalize Anchor IDLs. Defaults to npx.
		#[arg(
			long,
			default_value = "npx",
			hide_default_value = true,
			value_name = "COMMAND"
		)]
		npx: String,
		/// Skip instructions the renderer cannot express instead of failing
		/// the render; skipped instructions are listed in the generated
		/// `instructions/mod.rs`.
		#[arg(long, default_value_t = false)]
		skip_unsupported_instructions: bool,
	},

	/// Generate, inspect, and publish canonical Codama IDLs.
	///
	/// Bare invocation parses PATH and emits a Codama root-node JSON document.
	/// `fetch`, `diff`, and `publish` manage canonical `idl` metadata for a
	/// deployed program natively in Rust over JSON-RPC with zero Node.js or
	/// `npx` dependency.
	#[command(after_help = "Examples:\n  pina idl\n  pina idl --path \
	                        ./programs/counter_program\n  pina idl -p ./programs/counter_program \
	                        -o ./idls/counter_program.json\n  pina idl -p \
	                        ./programs/counter_program --compact\n  pina idl fetch --env mainnet \
	                        --output ./idl.json\n  pina idl diff --env devnet\n  pina idl publish \
	                        --env devnet --yes")]
	Idl {
		/// IDL generation and canonical on-chain publication operation.
		#[command(subcommand)]
		command: Option<Box<IdlCommands>>,

		/// IDL generation options used when no subcommand is supplied.
		#[command(flatten)]
		generate: Box<IdlGenerateArgs>,
	},

	/// Read bundled Pina reference documentation in the terminal.
	///
	/// Run without TOPIC to list every bundled topic. Set `PINA_TEMPLATES_DIR`
	/// to a directory containing `<topic>.t.md` files to override or add topics.
	#[command(
		after_help = "Examples:\n  pina docs\n  pina docs pina-overview\n  pina docs pina-idl\n  \
		              pina docs pina-validation\n  PINA_TEMPLATES_DIR=./templates pina docs \
		              team-conventions"
	)]
	Docs {
		/// Topic to render. Omit to list bundled topics.
		#[arg(value_name = "TOPIC")]
		topic: Option<String>,
	},

	/// Read or install the bundled Pina agent skill.
	///
	/// The skill ships inside this binary: `pina skill read` prints a topic as
	/// raw Markdown for an agent to consume, and `pina skill install --dir`
	/// writes the whole skill into an agent runtime's skill directory. Bare
	/// `pina skill` lists what is bundled.
	#[command(
		after_help = "Examples:\n  pina skill\n  pina skill read pina\n  pina skill read \
		              migrations\n  pina skill install --dir ./.claude/skills/pina\n  pina skill \
		              install --dir ~/.claude/skills/pina --force"
	)]
	Skill {
		/// What to do with the bundled skill.
		#[command(subcommand)]
		command: Option<SkillCommands>,
	},

	/// Print a normalized JSON snapshot of the CLI surface.
	///
	/// Release automation diffs the snapshot against the committed baseline at
	/// `.monochange/cli-snapshots/pina.json` to classify changes to the
	/// command surface, so a removed flag or a narrowed value set is reported
	/// as a compatibility break instead of an unknown package change. Capture a
	/// fresh baseline with `--save`.
	#[command(
		after_help = "Examples:\n  pina snapshot\n  pina snapshot --view index\n  pina snapshot \
		              --save"
	)]
	Snapshot {
		/// Snapshot detail: `full` keeps every description, `light` drops them,
		/// and `index` keeps only the command and option skeleton.
		#[arg(long, value_enum, default_value = "full", value_name = "VIEW")]
		view: SnapshotViewArg,

		/// Write the capture to `.monochange/cli-snapshots/pina.json` instead of
		/// printing it.
		#[arg(long)]
		save: bool,
	},

	/// Initialize a new Pina program project.
	///
	/// Creates a buildable program scaffold with Pina dependencies, source
	/// layout, a starter instruction, and security defaults (`clippy.toml`,
	/// `[lints.clippy]`, and `[profile.release] overflow-checks = true`).
	/// Existing scaffold files are preserved unless --force is supplied.
	#[command(
		after_help = "Examples:\n  pina init counter_program\n  pina init counter_program --path \
		              ./programs/counter_program\n  pina init counter_program --path \
		              ./programs/counter_program --force"
	)]
	Init {
		/// Rust package name for the new program, for example `counter_program`.
		#[arg(value_name = "NAME")]
		name: String,

		/// Target directory. Defaults to `./<name>`.
		#[arg(short, long, value_name = "DIR")]
		path: Option<PathBuf>,

		/// Overwrite scaffold files that already exist.
		#[arg(long)]
		force: bool,

		/// Experimental: scaffold for the upstream sbpf-linker toolchain.
		///
		/// Records `sbpf-linker = true` under `[project]` in pina.toml, so
		/// every `pina build` compiles for bpfel-unknown-none with the pinned
		/// nightly Rust and the sbpf-linker binary instead of cargo-build-sbf;
		/// remove the key to revert. The scaffold also carries the static
		/// syscall rustflags and a build-program alias for bare cargo builds.
		/// The pinned toolchain ships rust-src for build-std; install
		/// sbpf-linker separately. The build runs without LTO by design; see
		/// docs/sbpf-linker-evaluation.md for the measured caveats.
		#[arg(long)]
		sbpf_linker: bool,
	},

	/// Inspect or synchronize the current program's identity.
	///
	/// Run without a subcommand to compare the source `declare_id!` with the
	/// conventional local keypair. `pina keys sync` explicitly updates only that
	/// string literal after validating an unambiguous declaration and keypair.
	#[command(
		after_help = "Examples:\n  pina keys\n  pina keys show --json\n  pina keys --path \
		              ./programs/counter\n  pina keys sync\n  pina keys sync --keypair \
		              ./keys/counter-keypair.json\n  pina keys new\n  pina keys new --force"
	)]
	Keys {
		/// Inspect or synchronize a specific program crate. Defaults to the nearest project.
		#[arg(
			short,
			long,
			global = true,
			default_value = ".",
			hide_default_value = true,
			value_name = "DIR"
		)]
		path: PathBuf,

		/// Use KEYPAIR instead of `target/deploy/<program>-keypair.json`.
		#[arg(long, global = true, value_name = "KEYPAIR")]
		keypair: Option<PathBuf>,

		/// Emit a stable machine-readable JSON document.
		#[arg(long, global = true)]
		json: bool,

		#[command(subcommand)]
		command: Option<KeysCommands>,
	},

	/// Diagnose the current project and development toolchain.
	///
	/// Checks project discovery, source identity, conventional artifact paths,
	/// and relevant Rust, Solana, Surfpool, and configured client tools. Missing
	/// required prerequisites or a project produce an unsuccessful exit.
	#[command(
		after_help = "Examples:\n  pina doctor\n  pina doctor --json\n  pina doctor --path \
		              ./programs/counter\n\nAgent use:\n  `pina doctor --json` emits \
		              schemaVersion, status, project, tools, checks, and findings without color \
		              or progress output."
	)]
	Doctor {
		/// Diagnose the nearest program package at or above DIR.
		#[arg(
			short,
			long,
			default_value = ".",
			hide_default_value = true,
			value_name = "DIR"
		)]
		path: PathBuf,

		/// Emit a stable machine-readable JSON document.
		#[arg(long)]
		json: bool,
	},

	/// Install and inspect external tools managed in Pina's per-user cache.
	///
	/// Managed binaries are stored outside `PATH` and downloaded only when you
	/// run `pina tools install`. Pina resolves Surfpool in order:
	/// `PINA_SURFPOOL`, Pina's managed cache, then `PATH` (with a warning).
	#[command(
		after_help = "Examples:\n  pina tools install\n  pina tools install --all\n  pina tools \
		              install surfpool\n  pina tools install surfpool --force\n  pina tools \
		              status\n  pina tools status --json\n  pina tools path surfpool"
	)]
	Tools {
		/// Managed tool operation to perform.
		#[command(subcommand)]
		command: ToolsCommands,
	},

	/// Explain why a transaction to the current program failed.
	///
	/// Reconstructs which `#[derive(Accounts)]` field and which rule most likely
	/// failed from the transaction (its account flags, error, and logs) and the
	/// program source, with `path:line` locations. The diagnosis runs off-chain,
	/// so programs keep their bare error codes and pay no size or compute units
	/// for it. A produced explanation exits 0, including for a transaction that
	/// succeeded; a fetch, file, or project failure exits 1.
	#[command(
		after_help = "Examples:\n  pina explain <SIGNATURE>\n  pina explain <SIGNATURE> --network \
		              devnet\n  pina explain <SIGNATURE> --rpc-url http://127.0.0.1:8899 --json\n  \
		              pina explain --transaction-file ./failed.json\n  pina explain \
		              --transaction-file ./failed.json --network devnet --project \
		              ./programs/counter\n\nConfidence:\n  confirmed: provable from the transaction \
		              alone (signer and writable flags, account counts, duplicate keys, known \
		              addresses).\n  checked_against_current_state: fails against account state \
		              read after the transaction; the state may have changed since.\n  possible: \
		              can return this error but needs runtime values (PDA seeds, argument rules, \
		              custom expressions).\n\nInputs:\n  A signature is fetched with getTransaction \
		              at confirmed commitment. --transaction-file reads a saved getTransaction \
		              result or full JSON-RPC response and works offline; add --network or \
		              --rpc-url to also check rules against current account state.\n\nNetwork \
		              safety:\n  The default network is localnet. Pina never queries mainnet unless \
		              --network mainnet or --rpc-url names it. RPC URLs with credentials, query \
		              parameters, or fragments are rejected, plaintext http is accepted only for \
		              a loopback host, redirects are not followed, and no request is retried.",
		group(ArgGroup::new("transaction").required(true).args(["signature", "transaction_file"]))
	)]
	Explain {
		/// Signature of the transaction to explain.
		#[arg(value_name = "SIGNATURE")]
		signature: Option<String>,

		/// Read a saved getTransaction result or JSON-RPC response instead of fetching.
		#[arg(long, value_name = "PATH")]
		transaction_file: Option<PathBuf>,

		/// Cluster to query. Defaults to localnet when fetching a signature.
		#[arg(
			long,
			value_enum,
			conflicts_with = "rpc_url",
			hide_possible_values = true,
			value_name = "localnet|devnet|testnet|mainnet"
		)]
		network: Option<pina_cli::explain::Network>,

		/// Credential-free HTTP(S) JSON-RPC URL to query instead of a named network.
		#[arg(long, value_name = "URL")]
		rpc_url: Option<String>,

		/// Directory inside the program project. Defaults to the current directory.
		#[arg(
			short,
			long,
			default_value = ".",
			hide_default_value = true,
			value_name = "DIR"
		)]
		project: PathBuf,

		/// Emit a stable machine-readable JSON document.
		#[arg(long)]
		json: bool,
	},

	/// Generate shell completion scripts.
	///
	/// Writes the selected completion script to stdout so it can be redirected,
	/// sourced, or installed by a package manager without temporary files.
	#[command(after_help = "Examples:\n  pina completions bash > \
	                        ~/.local/share/bash-completion/completions/pina\n  pina completions \
	                        zsh > ~/.zfunc/_pina\n  pina completions fish > \
	                        ~/.config/fish/completions/pina.fish")]
	Completions {
		/// Shell whose completion script should be generated.
		#[arg(value_enum, value_name = "SHELL")]
		shell: Shell,
	},

	/// Test a Pina program with fast native tests or an isolated Surfpool instance.
	///
	/// The default workflow builds the actual SBF shared object, verifies that it
	/// exists, and runs the project's isolated `tests/surfpool` test package. That
	/// package owns an embedded Surfpool instance, so parallel runs use separate
	/// ports and teardown remains deterministic. Use --unit for native Rust and
	/// Mollusk tests only. Use --record-compute-units to measure every
	/// instruction for the compute unit limits generated clients request.
	#[command(
		after_help = "Examples:\n  pina test\n  pina test --filter initialize\n  pina test \
		              --unit\n  pina test --compatibility\n  pina test --record-compute-units\n  \
		              pina test --unit --filter rejects_wrong_owner\n\nTest layers:\n  --unit \
		              keeps the fast native/Mollusk loop and does not build SBF.\n  The default \
		              builds SBF and runs the ignored test in the isolated `tests/surfpool` \
		              package.\n\nCompute units:\n  --record-compute-units runs the complete \
		              Surfpool suite and writes compute-units.json beside Cargo.toml: the most \
		              compute units each instruction consumed in a successful simulation. `pina \
		              generate` turns each measurement into the limit clients request, adding \
		              [compute_units] margin_percent (default 20) and the compute budget \
		              instructions' cost. Commit the file with the clients it produced.\n\nSafety:\n  \
		              Embedded Surfpool tests allocate isolated ports and must stop their \
		              instance before returning. Surfpool resolves from `PINA_SURFPOOL`, Pina's \
		              managed cache (`pina tools install surfpool`), or `PATH`. Missing SBF \
		              artifacts and incomplete Surfpool test packages are hard failures."
	)]
	Test {
		/// Project directory or a directory below it. Defaults to the current directory.
		#[arg(
			short,
			long,
			default_value = ".",
			hide_default_value = true,
			value_name = "DIR"
		)]
		project: PathBuf,

		/// Run native Rust and Mollusk tests without building SBF or starting Surfpool.
		#[arg(long)]
		unit: bool,

		/// Verify migration history, then expose historical fixtures to the complete Surfpool suite.
		#[arg(long, conflicts_with = "unit")]
		compatibility: bool,

		/// Run only tests whose names contain FILTER.
		#[arg(short, long, value_name = "FILTER")]
		filter: Option<String>,

		/// Measure every instruction in the complete Surfpool suite and write compute-units.json.
		#[arg(long, conflicts_with_all = ["unit", "filter"])]
		record_compute_units: bool,
	},

	/// Start a persistent Surfpool development network with SBF watch and redeploy.
	///
	/// Builds the current SBF artifact once, then delegates the persistent process,
	/// file watching, and redeployment to `surfpool start --watch`. The network is
	/// offline by default; opt into an upstream cluster or RPC URL explicitly.
	#[command(
		after_help = "Examples:\n  pina dev --yes  # first run: allow txtx.yml creation\n  pina \
		              dev\n  pina dev --network devnet\n  pina dev \
		              --rpc-url https://api.mainnet-beta.solana.com\n\nBehavior:\n  Pina builds \
		              the SBF artifact, then runs Surfpool in the foreground with --watch. Build \
		              again in another terminal to trigger redeployment. Surfpool resolves from \
		              `PINA_SURFPOOL`, Pina's managed cache (`pina tools install surfpool`), or \
		              `PATH`, and inherits terminal input, output, and errors; Ctrl-C is handled by \
		              that foreground process.\n\nRunbook safety:\n  Surfpool can create or \
		              update txtx.yml. Pina refuses a missing runbook unless --yes explicitly \
		              authorizes first-run changes. Commit and review txtx.yml before subsequent \
		              runs.\n\nNetwork safety:\n  The default is --offline. Pina never opts into \
		              Surfpool's upstream mainnet datasource implicitly."
	)]
	Dev {
		/// Project directory or a directory below it. Defaults to the current directory.
		#[arg(
			short,
			long,
			default_value = ".",
			hide_default_value = true,
			value_name = "DIR"
		)]
		project: PathBuf,

		/// Fork from mainnet, devnet, or testnet instead of using the offline default.
		#[arg(
			long,
			value_enum,
			conflicts_with = "rpc_url",
			hide_possible_values = true,
			value_name = "CLUSTER"
		)]
		network: Option<SurfpoolCluster>,

		/// Fork from a credential-free HTTP(S) RPC URL with a host.
		///
		/// User information, query parameters, fragments, and control characters are rejected.
		/// Surfpool receives the URL in its child-process arguments, so never put a secret anywhere
		/// in the URL, including its host or path. Prefer `--network` when possible.
		#[arg(long, conflicts_with = "network", value_name = "URL")]
		rpc_url: Option<String>,

		/// Allow Surfpool to create or update txtx.yml without prompting.
		#[arg(long)]
		yes: bool,
	},

	/// Profile compute-unit costs in a compiled SBF program.
	///
	/// Performs static analysis of an SBF shared object. Text is written to
	/// stdout by default. Use --json for machine-readable output and --output
	/// to write either format to a file. Use `pina profile compare` to diff a
	/// saved baseline report against the current artifact, and `pina profile
	/// trace` to measure executed compute units line by line from the
	/// project's Mollusk tests.
	#[command(
		after_help = "Examples:\n  pina profile\n  pina profile --json\n  pina profile --project \
		              ./programs/counter_program\n  pina profile \
		              ./target/deploy/counter_program.so --json\n  pina profile \
		              ./target/deploy/counter_program.so --json -o ./profile.json\n  pina profile \
		              compare ./profile.json\n  pina profile compare ./profile.json \
		              ./target/deploy/counter_program.so --json\n  pina profile compare \
		              ./profile.json --fail-cu 100 --fail-percent 5\n  pina profile trace \
		              --instruction increment\n\nBaselines:\n  compare \
		              accepts any report written by `pina profile --json`, including the \
		              versioned baseline document. The exit status is 2 when the total CU \
		              regression reaches both --fail-cu and --fail-percent, so local runs mirror \
		              the CI compute-unit gate."
	)]
	Profile {
		/// Compiled SBF shared object. Omit to discover the current project's artifact.
		#[arg(value_name = "PROGRAM.SO")]
		path: Option<PathBuf>,

		/// Project used for artifact discovery when PROGRAM.SO is omitted.
		#[arg(
			long,
			default_value = ".",
			hide_default_value = true,
			value_name = "DIR"
		)]
		project: PathBuf,

		/// Emit machine-readable JSON instead of the text report.
		#[arg(long)]
		json: bool,

		/// Write the report to FILE instead of stdout.
		#[arg(short, long, value_name = "FILE")]
		output: Option<PathBuf>,

		/// Per-function SBF stack frame limit in bytes for warnings and overflow checks.
		#[arg(long, default_value_t = pina_profile::DEFAULT_SBF_STACK_LIMIT, value_name = "BYTES")]
		stack_limit: u64,

		/// Exit with status 2 when any function exceeds `--stack-limit`.
		#[arg(long)]
		deny_stack_overflow: bool,

		/// Compare against a saved baseline, or trace executed compute units.
		#[command(subcommand)]
		command: Option<ProfileCommands>,
	},

	/// Replay a program's recent transactions against an upgrade before shipping it.
	///
	/// Fetches the program's most recent transactions (or the ones named with
	/// --signature) from the cluster, read-only, and starts a private Surfpool
	/// forked from the same RPC endpoint. Each signed transaction is profiled
	/// against the deployed program, then again after the candidate is installed
	/// in the program's own program data, on one frozen snapshot of every account
	/// the transactions touch. Every difference in outcome, written account
	/// state, and compute units is reported. Nothing is sent to the cluster and
	/// no project file is written.
	#[command(after_help = r"Examples:
  pina rehearse --env devnet
  pina rehearse --network devnet
  pina rehearse --network mainnet --build --limit 100
  pina rehearse --rpc-url http://127.0.0.1:8899 --program ./target/deploy/my_program.so
  pina rehearse --network devnet --signature <SIGNATURE> --signature <SIGNATURE>
  pina rehearse --network devnet --json > rehearsal.json

Results:
  unchanged        identical outcome, account state, and compute units
  cu_changed       identical outcome and state; compute units differ (informational)
  state_changed    both runs succeed but leave an account different
  outcome_changed  success and failure swapped, or the error changed
  skipped          not compared, for example a transaction that fails identically in
                   both runs because the state it needed has moved on

Exit status:
  0 when transactions were compared and none changed outcome or state; compute-unit
    changes alone pass.
  2 when behaviour changed, unless --allow-changes accepts it.
  3 when no transaction could be compared, so nothing was verified.
  1 for operational errors, including any failed RPC request; stdout is then empty.

Requirements:
  Surfpool 1.6 or newer via PINA_SURFPOOL, Pina's managed cache (`pina tools install
  surfpool`), or PATH. The deployed program must use the upgradeable loader, as
  `solana program deploy` and `pina deploy` do.

Network safety:
  Pina never sends a transaction. A custom URL must be HTTP(S) without user information,
  queries, or fragments. Surfpool receives it as an argument, so never put a secret
  anywhere in it. Reports show only the URL's origin.")]
	Rehearse(Box<RehearseArgs>),

	/// Verify deployed programs, audit build surfaces, and publish source-build records.
	///
	/// `program` evaluates a deployed program or buffer across six trust
	/// dimensions and emits a Multidimensional Trust Verdict (optionally with an
	/// SLSA VSA). `check` compares local SBF executables against deployed
	/// programs or pre-deploy buffers natively over JSON-RPC. `record` anchors
	/// on-chain verification metadata; `submit` and `status` query a remote
	/// verifier API; `audit-build` inventories compile-time attack surfaces
	/// without executing code; `toolchains` inspects pinned platform-tools;
	/// `schema` prints versioned verification JSON Schemas.
	#[command(after_help = r#"Examples:
  pina verify program <PROGRAM_ID> --cluster devnet --json
  pina verify check --program-id <ADDRESS> --cluster devnet
  pina verify check --buffer <BUFFER_ADDRESS> --cluster mainnet --json
  pina verify record --program-id <ADDRESS> --cluster devnet \
    --build-record ./target/pina/verifiable/my_program-<HASH>.json \
    --authority ./authority.json --yes
  pina verify submit --program-id <ADDRESS> --uploader <ADDRESS>
  pina verify status --program-id <ADDRESS>
  pina verify audit-build --json
  pina verify toolchains
  pina verify schema --list"#)]
	Verify {
		#[command(subcommand)]
		command: Box<VerifyCommands>,

		/// Optional external `solana-verify` 0.5.2 backend executable. Pina never installs it.
		#[arg(long, value_name = "COMMAND")]
		solana_verify: Option<OsString>,
	},

	/// Deploy a compiled Pina program through the Solana CLI.
	///
	/// Resolves the program artifact from a Cargo program crate or an explicit
	/// --program path, validates every keypair, prints the complete plan,
	/// and invokes `solana program deploy`. A cluster or RPC URL is always
	/// required (explicitly or via `--env`). Remote writes require confirmation
	/// or --yes; mainnet also requires --allow-mainnet. Custom remote URLs
	/// require the same acknowledgement because their cluster identity cannot be
	/// proven. A loopback endpoint, localnet included, is asked for its genesis
	/// hash and is local only when it identifies as a local validator or Surfpool.
	#[command(after_help = r"Examples:
  pina deploy --cluster localnet \
    --payer ~/.config/solana/id.json \
    --upgrade-authority ~/.config/solana/id.json
  pina deploy --env devnet --build --yes
  pina deploy --build --verify --cluster devnet \
    --payer ./keys/devnet-payer.json \
    --authority ./keys/devnet-authority.json
  pina deploy --program ./artifacts/my_program.so \
    --program-keypair ./keys/my_program.json \
    --cluster http://127.0.0.1:8899 \
    --payer ./keys/local-payer.json \
    --upgrade-authority ./keys/local-authority.json --dry-run --json
  pina deploy --build --rehearse --cluster devnet \
    --payer ./keys/devnet-payer.json \
    --upgrade-authority ./keys/devnet-authority.json
  pina deploy --build --upgrade-only --cluster devnet --yes \
    --payer ./keys/ci-payer.json \
    --upgrade-authority ./keys/ci-authority.json

Safety:
  No cluster is selected by default. --cluster accepts a named cluster or explicit RPC URL;
  --env loads cluster, authority, payer, deploy mode, and migration freeze policy from pina.toml.
  Custom URL user information, queries, and fragments are rejected. Accepted hosts and paths
  remain visible in plans and process listings, so never put a secret anywhere in the URL.
  Prefer a named cluster when possible.
  Remote deployment prompts for the word deploy; use --yes only in reviewed automation.
  Mainnet and custom remote deployment additionally require --allow-mainnet.
  A loopback endpoint may forward to a live cluster, so Pina asks it for its genesis hash and
  version: a public cluster's hash gets that cluster's safeguards, except Surfpool forks which
  stay local even when reporting a public cluster's hash, and an endpoint that does not answer
  needs --allow-mainnet. When the initial probe obtained an identity, Pina rechecks it just
  before launch and stops if the answer changed.
  --dry-run never builds or deploys and --json is available only with --dry-run.
  --upgrade-only upgrades the program already deployed at the declared program ID and never
  reads a program keypair, so automation need not hold the key that owns the address on
  other clusters. A first deployment still needs the program keypair.

Rehearsal:
  --rehearse replays the target cluster's recent transactions against the exact artifact the
  plan pins, on a private Surfpool fork, after the plan is printed and before the approval
  prompt. Nothing is sent while it runs. A behaviour change stops the deployment with exit
  code 2 unless --allow-rehearsal-changes accepts it; a rehearsal that compares nothing, or a
  first deployment, stops it with exit code 3; a rehearsal that cannot run exits 1.
  With --dry-run it reports what a deployment would do and exits with the same codes, and
  with --json the plan gains a `rehearsal` key holding the `pina rehearse --json` report.")]
	Deploy(Box<DeployArgs>),

	/// Orchestrate a content-addressed 4-stage program release (`prepare`, `rehearse`, `ship`, `finalize`).
	///
	/// Produces an immutable release bundle binding `<library>-<elf-sha256>.so`,
	/// `idl.json`, `<library>-<elf-sha256>.json`, `manifest.snapshot.json`, and
	/// `compute-units.json` by SHA-256 so every stage operates on the exact same
	/// verified artifact.
	#[command(after_help = r#"Examples:
  BUNDLE=$(pina release prepare --env mainnet --json | jq -r .dir)
  pina release rehearse --env mainnet --bundle "$BUNDLE"
  pina release ship --env mainnet --bundle "$BUNDLE" --allow-mainnet --yes
  pina release finalize --env mainnet --bundle "$BUNDLE" --allow-mainnet"#)]
	Release {
		#[command(subcommand)]
		command: Box<ReleaseCommands>,
	},
}

/// Arguments for `pina build`.
#[derive(clap::Args, Debug)]
#[allow(clippy::struct_excessive_bools)]
pub(crate) struct BuildArgs {
	/// Directory inside the project to discover. Defaults to the current directory.
	#[arg(
		short,
		long,
		default_value = ".",
		hide_default_value = true,
		value_name = "DIR"
	)]
	pub(crate) project: PathBuf,

	/// Program features to enable in addition to bpf-entrypoint. Repeat or use commas.
	#[arg(long, value_delimiter = ',', value_name = "FEATURE")]
	pub(crate) features: Vec<String>,

	/// Disable the program crate's default features for the SBF build.
	#[arg(long)]
	pub(crate) no_default_features: bool,

	/// Size optimization profile to apply (`production`, `compact`, or `none`).
	///
	/// `compact` keeps `opt-level = 3` (never `"s"` or `"z"`), enables fat LTO,
	/// `codegen-units = 1`, and `panic = "abort"`, and passes SBF-proven LLVM
	/// outlining and linker ICF flags. Overrides `[build] profile` in `pina.toml`.
	#[arg(
		long,
		value_enum,
		value_name = "PROFILE",
		conflicts_with = "no_size_profile"
	)]
	pub(crate) profile: Option<BuildProfileArg>,

	/// Enable `<pina>/outlined-spines` when the program crate depends on `pina`.
	#[arg(long)]
	pub(crate) outlined_spines: bool,

	/// Maximum allowed per-function SBF stack frame size in bytes (default: 4096).
	#[arg(long, value_name = "BYTES")]
	pub(crate) stack_limit: Option<u64>,

	/// Warn instead of failing when a function exceeds the SBF stack frame limit.
	#[arg(long)]
	pub(crate) allow_stack_overflow: bool,

	/// Skip the default fat-LTO link for the deployed program.
	#[arg(long)]
	pub(crate) no_lto: bool,

	/// Skip the production release profile (LTO, codegen-units=1, opt-level=3).
	#[arg(long)]
	pub(crate) no_size_profile: bool,

	/// Keep arithmetic overflow checks enabled in the production profile.
	///
	/// By default `pina build` disables them so overflow wraps instead of
	/// panicking, unless the workspace manifest sets
	/// `overflow-checks = true`, which the profile respects. Pass this flag
	/// when a program must fail loudly on overflow. It costs a small amount
	/// of size.
	#[arg(long)]
	pub(crate) overflow_checks: bool,

	/// Build deterministically in Pina's air-gapped hermetic SBF container.
	///
	/// The size profile is not applied to a verified build: the artifact has
	/// to stay reproducible from its recorded Git revision, so the profile
	/// must be declared under `[profile.release]` in the workspace manifest.
	#[arg(long)]
	pub(crate) verify: bool,

	/// Use the optional external `solana-verify` 0.5.2 backend instead of Pina's native builder.
	#[arg(
		long,
		num_args = 0..=1,
		default_missing_value = "solana-verify",
		requires = "verify",
		value_name = "COMMAND"
	)]
	pub(crate) solana_verify: Option<OsString>,

	/// Custom `toolchain-catalog` JSON file for Day-0 `platform-tools` releases.
	#[arg(
		long,
		requires = "verify",
		conflicts_with = "solana_verify",
		value_name = "FILE"
	)]
	pub(crate) toolchain_catalog: Option<PathBuf>,

	/// Override `anza-xyz/platform-tools` version tag (for example `v1.58`).
	#[arg(
		long,
		requires = "verify",
		conflicts_with = "solana_verify",
		value_name = "VERSION"
	)]
	pub(crate) platform_tools: Option<String>,

	/// Override target Agave release version (for example `4.4.2`).
	#[arg(
		long,
		requires = "verify",
		conflicts_with = "solana_verify",
		value_name = "VERSION"
	)]
	pub(crate) agave: Option<String>,

	/// Override target SBPF ISA version (`v0`, `v1`, `v2`, `v3`, or `v4`).
	#[arg(
		long,
		requires = "verify",
		conflicts_with = "solana_verify",
		value_name = "ARCH"
	)]
	pub(crate) sbpf_arch: Option<String>,

	/// Container runtime binary (`docker` or `podman`) for native verified builds.
	#[arg(
		long,
		requires = "verify",
		conflicts_with = "solana_verify",
		value_name = "COMMAND"
	)]
	pub(crate) container_runtime: Option<OsString>,

	/// Synthesize and cache the deterministic builder image locally instead of pulling.
	#[arg(long, requires = "verify", conflicts_with = "solana_verify")]
	pub(crate) local_builder: bool,
}

/// Release size profile selectable via `pina build --profile <PROFILE>`.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BuildProfileArg {
	/// Default production SBF profile (`opt-level = 3`, fat LTO, `codegen-units = 1`).
	Production,
	/// Compact SBF size profile (`opt-level = 3`, fat LTO, `panic = "abort"`, LLVM outlining & ICF).
	Compact,
	/// Leave `[profile.release]` untouched without CLI overrides.
	None,
}

/// Arguments for `pina rehearse`.
#[derive(clap::Args, Debug)]
pub(crate) struct RehearseArgs {
	/// Directory used for pina.toml or Cargo metadata project discovery.
	#[arg(
		short,
		long,
		alias = "path",
		default_value = ".",
		hide_default_value = true,
		value_name = "DIR"
	)]
	pub(crate) project: PathBuf,

	/// Named environment from `[environments.<name>]` in `pina.toml`.
	#[arg(long, value_name = "NAME")]
	pub(crate) env: Option<String>,

	/// Rehearse against mainnet, devnet, or testnet.
	#[arg(
		long,
		alias = "cluster",
		value_enum,
		conflicts_with = "rpc_url",
		required_unless_present_any = ["rpc_url", "env"],
		hide_possible_values = true,
		value_name = "CLUSTER"
	)]
	pub(crate) network: Option<SurfpoolCluster>,

	/// Rehearse against a credential-free HTTP(S) RPC URL with a host.
	///
	/// User information, query parameters, fragments, and control characters are rejected.
	/// Surfpool receives the URL in its arguments, so never put a secret anywhere in it.
	#[arg(long, conflicts_with = "network", value_name = "URL")]
	pub(crate) rpc_url: Option<String>,

	/// Candidate SBF shared object. Defaults to target/deploy/<program>.so.
	#[arg(long, value_name = "PROGRAM.SO", conflicts_with = "build")]
	pub(crate) program: Option<PathBuf>,

	/// Run Pina's project-aware SBF build first and rehearse its artifact.
	#[arg(long)]
	pub(crate) build: bool,

	/// Number of recent transactions to replay, from 1 to 1000.
	#[arg(
		long,
		default_value_t = 25,
		value_parser = clap::value_parser!(u16).range(1..=1000),
		value_name = "N"
	)]
	pub(crate) limit: u16,

	/// Rehearse this transaction instead of the most recent ones. Repeat for more.
	#[arg(long = "signature", value_name = "SIGNATURE", conflicts_with = "limit")]
	pub(crate) signatures: Vec<String>,

	/// Emit the stable JSON report (schemaVersion 1) instead of text.
	#[arg(long)]
	pub(crate) json: bool,

	/// Exit 0 even when transactions change outcome or state.
	#[arg(long)]
	pub(crate) allow_changes: bool,
}

/// Arguments for `pina deploy`.
#[derive(clap::Args, Debug)]
#[allow(clippy::struct_excessive_bools)]
pub(crate) struct DeployArgs {
	/// Directory used for pina.toml or Cargo metadata project discovery.
	#[arg(
		short,
		long,
		alias = "path",
		default_value = ".",
		hide_default_value = true,
		value_name = "DIR"
	)]
	pub(crate) project: PathBuf,

	/// Named environment from `[environments.<name>]` in `pina.toml`.
	#[arg(long, value_name = "NAME")]
	pub(crate) env: Option<String>,

	/// Existing SBF shared object. Conflicts with --build.
	#[arg(long, value_name = "PROGRAM.SO", conflicts_with = "build")]
	pub(crate) program: Option<PathBuf>,

	/// Run Pina's project-aware SBF build before final deployment planning.
	#[arg(long, conflicts_with = "dry_run")]
	pub(crate) build: bool,

	/// Build hermetically via `pina build --verify` when `--build` is set.
	#[arg(long, requires = "build")]
	pub(crate) verify: bool,

	/// Keypair whose public key is the deployed program address.
	#[arg(long, value_name = "KEYPAIR")]
	pub(crate) program_keypair: Option<PathBuf>,

	/// Upgrade the program already deployed at the declared program ID
	/// without reading a program keypair.
	#[arg(long, conflicts_with = "program_keypair")]
	pub(crate) upgrade_only: bool,

	/// Keypair file or base58 public key (such as an off-curve PDA multisig
	/// or governance authority) authorized to upgrade the deployed program.
	#[arg(
		long,
		alias = "authority",
		required_unless_present = "env",
		value_name = "KEYPAIR|PUBKEY"
	)]
	pub(crate) upgrade_authority: Option<String>,

	/// Stage the compiled artifact in a program buffer (`solana program write-buffer`)
	/// instead of calling `solana program deploy`. Use this when the upgrade
	/// authority is an off-curve PDA multisig or governance vault. Records a
	/// pending migration publication with the staged buffer address when the
	/// environment freezes migrations.
	#[arg(long)]
	pub(crate) buffer_only: bool,

	/// Permanently revoke the upgrade authority (`solana program set-upgrade-authority --final`)
	/// immediately after deployment so the program becomes immutable.
	#[arg(long, conflicts_with_all = ["buffer_only", "remote_command"])]
	pub(crate) immutable: bool,

	/// Keypair that pays the deployment transaction fees.
	#[arg(long, required_unless_present = "env", value_name = "KEYPAIR")]
	pub(crate) payer: Option<PathBuf>,

	/// Named cluster or explicit HTTP(S) RPC URL. No target is selected by default.
	#[arg(long, required_unless_present = "env", value_name = "CLUSTER|URL")]
	pub(crate) cluster: Option<String>,

	/// Print the resolved deployment plan without building or deploying.
	#[arg(long, conflicts_with = "yes")]
	pub(crate) dry_run: bool,

	/// Emit the dry-run plan as JSON. Requires --dry-run.
	#[arg(long, requires = "dry_run")]
	pub(crate) json: bool,

	/// Skip the remote deployment confirmation prompt.
	#[arg(long)]
	pub(crate) yes: bool,

	/// Acknowledge that mainnet-beta, a custom remote endpoint, or a loopback
	/// endpoint that reports mainnet-beta or cannot be identified can affect
	/// real assets.
	#[arg(long, alias = "acknowledge-mainnet", conflicts_with = "dry_run")]
	pub(crate) allow_mainnet: bool,

	/// Record migration publication receipts even for local targets.
	/// Useful for exercising the full publication lifecycle against a
	/// local network such as Surfpool.
	#[arg(long)]
	pub(crate) record_publication: bool,

	/// Run this command instead of `solana program deploy`. The deployment
	/// facts are exported as `PINA_DEPLOY_RPC_URL`, `PINA_DEPLOY_PROGRAM`,
	/// `PINA_DEPLOY_PROGRAM_ID`, `PINA_DEPLOY_PROGRAM_KEYPAIR` (absent with
	/// --upgrade-only), `PINA_DEPLOY_UPGRADE_AUTHORITY`, `PINA_DEPLOY_PAYER`,
	/// and `PINA_DEPLOY_CLUSTER` environment variables.
	#[arg(long, value_name = "COMMAND")]
	pub(crate) remote_command: Option<String>,

	/// Rehearse the upgrade against the target cluster's recent traffic first.
	///
	/// Runs before the approval prompt on the exact artifact this plan pins,
	/// with `pina rehearse`'s classification. Requires Surfpool 1.6 or newer.
	#[arg(long)]
	pub(crate) rehearse: bool,

	/// Recent transactions the rehearsal replays, from 1 to 1000 [default: 25].
	#[arg(
		long,
		requires = "rehearse",
		value_parser = clap::value_parser!(u16).range(1..=1000),
		value_name = "N"
	)]
	pub(crate) rehearse_limit: Option<u16>,

	/// Deploy even though the rehearsal found behaviour changes you have reviewed.
	///
	/// It never accepts a rehearsal that compared nothing.
	#[arg(long, requires = "rehearse")]
	pub(crate) allow_rehearsal_changes: bool,
}

/// Shared bundle and environment targeting flags for `pina release` stages 2-4.
#[derive(clap::Args, Debug)]
pub(crate) struct ReleaseTargetArgs {
	/// Directory used for pina.toml or Cargo metadata project discovery.
	#[arg(
		short,
		long,
		alias = "path",
		default_value = ".",
		hide_default_value = true,
		value_name = "DIR"
	)]
	pub(crate) project: PathBuf,

	/// Named environment from `[environments.<name>]` in `pina.toml`. Defaults to `[release].default_env`.
	#[arg(long, value_name = "NAME")]
	pub(crate) env: Option<String>,

	/// Release bundle directory. Defaults to the latest bundle for the environment.
	#[arg(long, alias = "release", value_name = "DIR")]
	pub(crate) bundle: Option<PathBuf>,

	/// Override the environment's cluster or RPC URL.
	#[arg(long, alias = "network", value_name = "CLUSTER|URL")]
	pub(crate) cluster: Option<String>,
}

/// 4-stage content-addressed release lifecycle.
#[derive(Subcommand, Debug)]
pub(crate) enum ReleaseCommands {
	/// Stage 1: run preflight checks, build, generate IDL, and assemble an immutable release bundle.
	Prepare {
		/// Directory used for pina.toml or Cargo metadata project discovery.
		#[arg(
			short,
			long,
			alias = "path",
			default_value = ".",
			hide_default_value = true,
			value_name = "DIR"
		)]
		project: PathBuf,

		/// Named environment from `[environments.<name>]` in `pina.toml`. Defaults to `[release].default_env`.
		#[arg(long, value_name = "NAME")]
		env: Option<String>,

		/// Existing SBF shared object to bundle instead of building.
		#[arg(long, value_name = "PROGRAM.SO")]
		program: Option<PathBuf>,

		/// Existing verified build record JSON matching `--program`.
		#[arg(long, value_name = "FILE")]
		build_record: Option<PathBuf>,

		/// Skip configured migration and write-lock hotspot preflight checks.
		#[arg(long)]
		skip_checks: bool,

		/// Emit the prepared release bundle manifest as JSON.
		#[arg(long)]
		json: bool,
	},

	/// Stage 2: rehearse live traffic against the release bundle's exact `<library>-<elf-sha256>.so`.
	Rehearse {
		#[command(flatten)]
		target: ReleaseTargetArgs,

		/// Number of recent transactions to replay, from 1 to 1000.
		#[arg(
			long,
			default_value_t = 25,
			value_parser = clap::value_parser!(u16).range(1..=1000),
			value_name = "N"
		)]
		limit: u16,

		/// Rehearse this transaction instead of the most recent ones. Repeat for more.
		#[arg(long = "signature", value_name = "SIGNATURE", conflicts_with = "limit")]
		signatures: Vec<String>,

		/// Emit the rehearsal report as JSON.
		#[arg(long)]
		json: bool,

		/// Exit 0 even when transactions change outcome or state.
		#[arg(long)]
		allow_changes: bool,
	},

	/// Stage 3: deploy directly or stage a Squads/multisig buffer + unsigned transaction bundle.
	Ship {
		#[command(flatten)]
		target: ReleaseTargetArgs,

		/// Override upgrade authority keypair path or bare base58 multisig address.
		#[arg(long, alias = "upgrade-authority", value_name = "KEYPAIR|PUBKEY")]
		authority: Option<String>,

		/// Override fee-payer keypair path.
		#[arg(long, value_name = "KEYPAIR")]
		payer: Option<PathBuf>,

		/// Keypair whose public key is the deployed program address (first deployment only).
		#[arg(long, value_name = "KEYPAIR")]
		program_keypair: Option<PathBuf>,

		/// Upgrade the program already deployed at the declared program ID.
		#[arg(long, conflicts_with = "program_keypair")]
		upgrade_only: bool,

		/// Pre-staged program buffer address (for `buffer`/`squads` deploy modes).
		#[arg(long, value_name = "ADDRESS")]
		buffer: Option<String>,

		/// Priority fee in microlamports per compute unit for PMP verify and IDL transactions.
		#[arg(long, default_value_t = 0, value_name = "MICROLAMPORTS")]
		priority_fee: u64,

		/// Encoding for exported unsigned Squads/multisig transactions (`base64` or `base58`).
		#[arg(long, value_enum, default_value = "base64")]
		export_encoding: IdlExportEncodingArg,

		/// Skip interactive confirmation prompts.
		#[arg(long)]
		yes: bool,

		/// Acknowledge shipping to mainnet or a custom remote RPC.
		#[arg(long, alias = "acknowledge-mainnet")]
		allow_mainnet: bool,

		/// Record migration publications even on local targets.
		#[arg(long)]
		record_publication: bool,

		/// Custom deployment command replacing `solana program deploy` / `write-buffer`.
		#[arg(long, value_name = "COMMAND")]
		remote_command: Option<String>,

		/// Emit the ship outcome as JSON.
		#[arg(long)]
		json: bool,
	},

	/// Stage 4: verify live on-chain `ProgramData` hash matches the bundle and commit frozen receipts.
	Finalize {
		#[command(flatten)]
		target: ReleaseTargetArgs,

		/// Acknowledge finalizing against mainnet or a custom remote RPC.
		#[arg(long, alias = "acknowledge-mainnet")]
		allow_mainnet: bool,

		/// Emit the finalize outcome as JSON.
		#[arg(long)]
		json: bool,
	},
}

/// Profile report workflows.
#[derive(Subcommand, Debug)]
pub(crate) enum ProfileCommands {
	/// Compare the current artifact against a saved baseline profile report.
	///
	/// Profiles the current artifact, loads BASELINE (a report written by
	/// `pina profile --json` or a versioned baseline document), and prints a
	/// delta-oriented summary sorted by impact. Exits 2 when the total CU
	/// regression reaches both --fail-cu and --fail-percent; exit 1 is
	/// reserved for operational errors.
	#[command(
		after_help = "Examples:\n  pina profile compare ./profile.json\n  pina profile compare \
		              ./profile.json ./target/deploy/counter_program.so\n  pina profile compare \
		              ./profile.json --json\n  pina profile compare ./profile.json --fail-cu 100 \
		              --fail-percent 5\n\nBaselines:\n  Capture a baseline with `pina profile \
		              --json --output ./profile.json` before changing the program, rebuild, then \
		              run this command. Functions are matched by symbol name; added and removed \
		              functions are reported separately."
	)]
	Compare {
		/// Saved profile report used as the comparison baseline.
		#[arg(value_name = "BASELINE")]
		baseline: PathBuf,

		/// Compiled SBF shared object. Omit to discover the current project's artifact.
		#[arg(value_name = "PROGRAM.SO")]
		path: Option<PathBuf>,

		/// Project used for artifact discovery when PROGRAM.SO is omitted.
		#[arg(
			long,
			default_value = ".",
			hide_default_value = true,
			value_name = "DIR"
		)]
		project: PathBuf,

		/// Emit a stable machine-readable comparison document.
		#[arg(long)]
		json: bool,

		/// Absolute total-CU increase that fails the comparison.
		#[arg(long, default_value_t = pina_profile::compare::DEFAULT_FAIL_DELTA_CU, value_name = "CU")]
		fail_cu: u64,

		/// Percentage total-CU increase that fails the comparison. Both limits must be reached.
		#[arg(
			long,
			default_value_t = pina_profile::compare::DEFAULT_FAIL_DELTA_PERCENT,
			value_name = "PERCENT"
		)]
		fail_percent: f64,
	},

	/// Measure where each instruction's compute units go, line by line.
	///
	/// Builds the program with DWARF line tables, runs its Mollusk tests with
	/// register tracing, and attributes every executed SBF instruction to a
	/// source line and call stack. Prints a summary per traced instruction and
	/// writes a self-contained HTML report to <target>/pina/trace/<program>.html.
	/// The program's mollusk-svm dev-dependency must enable the
	/// `register-tracing` feature.
	#[command(
		after_help = "Examples:\n  pina profile trace\n  pina profile trace --project \
		              ./programs/counter_program\n  pina profile trace --filter increment \
		              --instruction increment\n  pina profile trace --json -o ./trace.json\n  pina \
		              profile trace --folded > ./stacks.folded\n  pina profile trace --trace-dir \
		              ./target/pina/trace/traces\n  pina profile trace --export-pcs \
		              ./target/pina/trace/pcs\n\nCost model:\n  Every executed SBF instruction \
		              costs 1 CU. The runtime charges syscalls separately; they are listed by name \
		              and call site but their charges are not included.\n\nSetup:\n  Enable \
		              tracing in the program's Cargo.toml:\n    [dev-dependencies]\n    \
		              mollusk-svm = { version = \"0.16\", features = [\"register-tracing\"] }"
	)]
	Trace {
		/// Directory inside the project to discover.
		#[arg(
			long,
			default_value = ".",
			hide_default_value = true,
			value_name = "DIR"
		)]
		project: PathBuf,

		/// Run only tests whose names contain TEST (passed to `cargo test`).
		#[arg(long, value_name = "TEST", conflicts_with = "trace_dir")]
		filter: Option<String>,

		/// Report only this instruction (any case style, or a label such as `increment #2`).
		#[arg(long, value_name = "NAME")]
		instruction: Option<String>,

		/// Analyze existing traces in DIR instead of building and running tests.
		///
		/// Attribution uses the traced build from the project's last `pina profile trace`.
		#[arg(long, value_name = "DIR")]
		trace_dir: Option<PathBuf>,

		/// Emit the versioned JSON document instead of the text summary.
		#[arg(long, conflicts_with = "folded")]
		json: bool,

		/// Emit Brendan Gregg folded stacks for speedscope, inferno, or flamegraph.pl.
		#[arg(long)]
		folded: bool,

		/// Write the selected output to FILE instead of stdout.
		#[arg(short, long, value_name = "FILE")]
		output: Option<PathBuf>,

		/// Export per-path logical PC traces (`<program>_<path>.pcs` and `manifest.json`) to DIR
		/// for external sBPF bytecode verifiers such as `qedsvm`.
		#[arg(long, value_name = "DIR")]
		export_pcs: Option<PathBuf>,
	},
}

/// Arguments shared by `pina idl` and `pina idl generate`.
#[derive(clap::Args, Debug)]
pub(crate) struct IdlGenerateArgs {
	/// Program crate directory containing Cargo.toml and src/lib.rs. Defaults to the current directory.
	#[arg(
		short,
		long,
		alias = "project",
		default_value = ".",
		hide_default_value = true,
		value_name = "DIR"
	)]
	pub(crate) path: PathBuf,

	/// Write the JSON document to FILE instead of stdout.
	#[arg(short, long, value_name = "FILE")]
	pub(crate) output: Option<PathBuf>,

	/// Override the program name inferred from Cargo.toml.
	#[arg(short, long, value_name = "NAME")]
	pub(crate) name: Option<String>,

	/// Emit compact JSON instead of the default pretty-printed JSON.
	#[arg(long)]
	pub(crate) compact: bool,

	/// Explicitly request pretty-printed JSON (the default).
	#[arg(long, hide = true, conflicts_with = "compact")]
	pub(crate) pretty: bool,
}

/// Agent-skill operations over the bundled skill.
#[derive(Subcommand, Debug)]
pub(crate) enum SkillCommands {
	/// Print a bundled skill topic as raw Markdown.
	///
	/// Omit TOPIC to list every bundled topic. The output is the document
	/// itself with no terminal rendering, so an agent can read it directly.
	#[command(
		after_help = "Examples:\n  pina skill read pina\n  pina skill read migrations\n  pina \
		              skill read program-authoring"
	)]
	Read {
		/// Topic to print. Omit to list bundled topics.
		#[arg(value_name = "TOPIC")]
		topic: Option<String>,
	},

	/// Write the bundled skill into an agent runtime's skill directory.
	///
	/// The destination is a directory named `pina` inside the runtime's skills
	/// folder. An existing skill is never replaced unless `--force` is passed.
	#[command(
		after_help = "Examples:\n  pina skill install --dir ./.claude/skills/pina\n  pina skill \
		              install --dir ~/.claude/skills/pina --force"
	)]
	Install {
		/// Skill directory to write, for example `~/.claude/skills/pina`.
		#[arg(long, value_name = "DIR")]
		dir: Option<PathBuf>,

		/// Replace an existing skill in the destination.
		#[arg(long, default_value_t = false)]
		force: bool,
	},
}

/// IDL generation and Program Metadata workflows.
#[derive(Subcommand, Debug)]
pub(crate) enum IdlCommands {
	/// Generate a Codama IDL from local Pina source.
	#[command(
		after_help = "Examples:\n  pina idl generate\n  pina idl generate --path \
		              ./programs/counter --output ./target/idl/counter.json\n\nShorthand:\n  \
		              Bare 'pina idl [OPTIONS]' is equivalent to this command."
	)]
	Generate(IdlGenerateArgs),

	/// Fetch a direct zlib/UTF-8 canonical on-chain IDL for a deployed program.
	#[command(
		after_help = "Examples:\n  pina idl fetch --cluster devnet --program-id <ADDRESS>\n  pina \
		              idl fetch --env mainnet --output ./idl.json\n\nRequirements:\n  Reads the \
		              Program Metadata Program account natively over JSON-RPC under the canonical \
		              'idl' seed with zero Node.js or npx dependency."
	)]
	Fetch {
		/// Solana cluster moniker or HTTP(S) RPC URL. Explicit unless `--env` is passed.
		#[arg(long, required_unless_present = "env", value_name = "CLUSTER")]
		cluster: Option<String>,

		/// Named environment from `[environments.<name>]` in `pina.toml`.
		#[arg(long, value_name = "NAME")]
		env: Option<String>,

		/// Deployed program address. Inferred from `--env` or the local IDL when omitted.
		#[arg(long, value_name = "ADDRESS")]
		program_id: Option<String>,

		/// Directory inside the local project used for program ID and environment discovery.
		#[arg(
			short,
			long,
			alias = "path",
			default_value = ".",
			hide_default_value = true,
			value_name = "DIR"
		)]
		project: PathBuf,

		/// Write the fetched IDL to FILE instead of stdout.
		#[arg(short, long, value_name = "FILE")]
		output: Option<PathBuf>,

		/// Emit a machine-readable result envelope.
		#[arg(long, conflicts_with = "output")]
		json: bool,
	},

	/// Compare a local IDL with canonical on-chain metadata.
	#[command(
		after_help = "Examples:\n  pina idl diff --cluster devnet --program-id <ADDRESS>\n  pina \
		              idl diff --env mainnet --file ./target/idl/program.json --json\n\nComparison:\n  \
		              JSON object key order and whitespace are ignored. A difference exits with \
		              status 2, making the command useful in CI."
	)]
	Diff {
		/// Solana cluster moniker or HTTP(S) RPC URL. Explicit unless `--env` is passed.
		#[arg(long, required_unless_present = "env", value_name = "CLUSTER")]
		cluster: Option<String>,

		/// Named environment from `[environments.<name>]` in `pina.toml`.
		#[arg(long, value_name = "NAME")]
		env: Option<String>,

		/// Deployed program address. Inferred from `--env` or the local IDL when omitted.
		#[arg(long, value_name = "ADDRESS")]
		program_id: Option<String>,

		/// Directory inside the local project used for IDL generation and discovery.
		#[arg(
			short,
			long,
			alias = "path",
			default_value = ".",
			hide_default_value = true,
			value_name = "DIR"
		)]
		project: PathBuf,

		/// Compare FILE instead of generating the local project IDL.
		#[arg(long, value_name = "FILE")]
		file: Option<PathBuf>,

		/// Emit a machine-readable comparison result.
		#[arg(long)]
		json: bool,
	},

	/// Create or update the canonical on-chain IDL metadata account.
	#[command(
		after_help = "Examples:\n  pina idl publish --cluster devnet --authority \
		              ~/.config/solana/id.json --yes\n  pina idl publish --env mainnet \
		              --export <MULTISIG> --output ./idl-update.txt\n  pina idl publish \
		              --cluster mainnet --authority ./upgrade-authority.json --allow-mainnet \
		              --yes\n\nSafety:\n  Publication runs natively in Rust over JSON-RPC under \
		              the fixed 'idl' seed, automatically chunking large IDLs through a PDA \
		              staging buffer. Direct mainnet publication requires `--allow-mainnet`. \
		              `--export` plans every required unsigned transaction without submitting."
	)]
	Publish {
		/// Solana cluster moniker or HTTP(S) RPC URL. Explicit unless `--env` is passed.
		#[arg(long, required_unless_present = "env", value_name = "CLUSTER")]
		cluster: Option<String>,

		/// Named environment from `[environments.<name>]` in `pina.toml`.
		#[arg(long, value_name = "NAME")]
		env: Option<String>,

		/// Deployed program address. Inferred from `--env` or the local IDL when omitted.
		#[arg(long, value_name = "ADDRESS")]
		program_id: Option<String>,

		/// Directory inside the local project used for IDL generation and discovery.
		#[arg(
			short,
			long,
			alias = "path",
			default_value = ".",
			hide_default_value = true,
			value_name = "DIR"
		)]
		project: PathBuf,

		/// Publish FILE instead of generating the local project IDL.
		#[arg(long, value_name = "FILE")]
		file: Option<PathBuf>,

		/// Upgrade-authority keypair for direct publication.
		#[arg(long, value_name = "KEYPAIR")]
		authority: Option<PathBuf>,

		/// Fee and rent payer keypair. Defaults to --authority.
		#[arg(long, value_name = "KEYPAIR", requires = "authority")]
		payer: Option<PathBuf>,

		/// Export every planned transaction instead of submitting. Optionally use ADDRESS as a noop multisig authority.
		#[arg(
			long,
			value_name = "ADDRESS",
			num_args = 0..=1,
			default_missing_value = "__pina_local_export__"
		)]
		export: Option<ExportArg>,

		/// Write every exported transaction to FILE instead of stdout.
		#[arg(short, long, value_name = "FILE", requires = "export")]
		output: Option<PathBuf>,

		/// Encoding for an exported multisig transaction.
		#[arg(long, value_enum, default_value = "base64", requires = "export")]
		export_encoding: IdlExportEncodingArg,

		/// Skip the interactive publication confirmation.
		#[arg(long, conflicts_with = "export")]
		yes: bool,

		/// Acknowledge publishing canonical IDL metadata on mainnet or a custom remote RPC.
		#[arg(long, alias = "acknowledge-mainnet")]
		allow_mainnet: bool,

		/// Emit a machine-readable result envelope.
		#[arg(long, conflicts_with = "export")]
		json: bool,

		/// Priority fee in micro-lamports per compute unit.
		#[arg(long, default_value_t = 100_000, value_name = "MICROLAMPORTS")]
		priority_fee: u64,
	},
}

/// Supported official transaction export encodings.
#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum IdlExportEncodingArg {
	Base58,
	Base64,
}

/// Authority selection for no-submit transaction export.
#[derive(Debug, Clone)]
pub(crate) enum ExportArg {
	Local,
	Authority(String),
}

impl std::str::FromStr for ExportArg {
	type Err = String;

	fn from_str(value: &str) -> Result<Self, Self::Err> {
		if value == "__pina_local_export__" {
			Ok(Self::Local)
		} else {
			Ok(Self::Authority(value.to_owned()))
		}
	}
}

impl ExportArg {
	pub(crate) fn authority(&self) -> Option<&str> {
		match self {
			Self::Local => None,
			Self::Authority(authority) => Some(authority),
		}
	}
}

/// Snapshot detail for the emitted CLI surface.
///
/// Mirrors the views release automation understands: `full` is the complete
/// capture, `light` drops descriptions, and `index` keeps only the command and
/// option skeleton.
#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum SnapshotViewArg {
	Full,
	Light,
	Index,
}

/// Client ecosystems supported by project-aware generation.
#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum ClientArg {
	Cpi,
	Rust,
	/// Off-chain Rust client against Solana Kit (`solana_kit_core`).
	#[value(name = "rust-kit")]
	RustKit,
	Typescript,
	Dart,
	/// A clap-based Rust CLI application.
	CliRust,
	/// A cliffy-based TypeScript CLI application.
	CliTs,
	/// An args-based Dart CLI application.
	CliDart,
}

/// Program identity operations.
#[derive(Subcommand, Debug)]
pub(crate) enum KeysCommands {
	/// Show the source and local keypair program IDs without changing files.
	Show,

	/// Update the source `declare_id!` from a validated local keypair.
	///
	/// It fails before writing when the keypair is missing or malformed, the
	/// address is invalid, or source contains zero or multiple declarations.
	Sync,

	/// Generate a local keypair and synchronize the source program ID.
	///
	/// Existing keypairs are preserved unless --force explicitly authorizes
	/// identity rotation. Platforms where private permissions cannot be guaranteed
	/// fail before creating secret material.
	New {
		/// Replace an existing keypair and rotate the source program ID.
		#[arg(long)]
		force: bool,
	},
}

/// ABI document contract operations.
#[derive(Subcommand, Debug)]
pub(crate) enum AbiCommands {
	/// Print the JSON Schema for one ABI document.
	///
	/// The schema is generated from the same types that read and write the
	/// document, so it cannot drift from the code that enforces it. Output is
	/// stable and newline-terminated, so it can be redirected to a file.
	Schema {
		/// Which document to describe.
		#[arg(long, value_parser = ["manifest", "publications"], default_value = "manifest")]
		document: String,
		/// Document version to verify. Defaults to the current ABI version this
		/// build writes; requesting any other version fails closed.
		#[arg(long, value_name = "MAJOR.MINOR")]
		version: Option<String>,
	},
	/// Print the computed byte layout, field offsets, sizes, and SHA-256
	/// hashes for every contract recorded in `migrations/manifest.json`.
	Layout {
		/// Directory inside the project to discover. Defaults to the current directory.
		#[arg(short, long, default_value = ".", hide_default_value = true)]
		project: PathBuf,
		/// Emit a machine-readable JSON document.
		#[arg(long)]
		json: bool,
	},
}

/// ABI migration history operations.
#[derive(Subcommand, Debug)]
pub(crate) enum MigrationCommands {
	/// Runs create -> build -> generate in one step: the default loop for
	/// unambiguous changes. Refuses with the same question payloads as
	/// `create` when the diff needs a disambiguation answer.
	Sync {
		/// Directory inside the project to discover. Defaults to the current directory.
		#[arg(short, long, default_value = ".", hide_default_value = true)]
		project: PathBuf,
		/// Answer an ambiguous rename with `--rename from:to` to preserve the
		/// field's stored data. Repeatable.
		#[arg(long = "rename", value_name = "FROM:TO")]
		renames: Vec<String>,
		/// Acknowledge that a removed field's stored data is discarded. Repeatable.
		#[arg(long = "assume-removed", value_name = "FIELD")]
		assume_removed: Vec<String>,
		/// Write the conversion for an added field by hand instead of accepting
		/// a generated byte move or zero fill. Repeatable.
		#[arg(long = "manual", value_name = "FIELD")]
		manual: Vec<String>,
		/// Never prompt, even on a terminal; unanswered questions fail.
		#[arg(long = "no-interactive", default_value_t = false)]
		no_interactive: bool,
		/// Acknowledge that enveloping an already-published contract changes
		/// its wire format.
		#[arg(long = "envelope-ack")]
		envelope_ack: bool,
		/// Print the machine-readable result.
		#[arg(long, default_value_t = false)]
		json: bool,
	},
	/// Inspect one on-chain account's migration envelope against the
	/// checked-in manifest. Exits non-zero when the account is stale or
	/// from the future.
	Inspect {
		/// Base58 address of the account to inspect.
		address: String,

		/// Directory inside the project to discover. Defaults to the current directory.
		#[arg(short, long, default_value = ".", hide_default_value = true)]
		project: PathBuf,

		/// JSON-RPC endpoint to read the account from.
		#[arg(
			long,
			default_value = "http://127.0.0.1:8899",
			hide_default_value = true
		)]
		url: String,

		/// Print the machine-readable record.
		#[arg(long, default_value_t = false)]
		json: bool,
	},
	/// Snapshot source changes and generate the adjacent transition.
	Create {
		/// Directory inside the project to discover.
		#[arg(short, long, default_value = ".", hide_default_value = true)]
		project: PathBuf,
		/// Answer an ambiguous rename with `--rename from:to` to preserve the
		/// field's stored data. Repeatable.
		#[arg(long = "rename", value_name = "FROM:TO")]
		renames: Vec<String>,
		/// Acknowledge that a removed field's stored data is discarded.
		/// Repeatable.
		#[arg(long = "assume-removed", value_name = "FIELD")]
		assume_removed: Vec<String>,
		/// Write the conversion for an added field by hand instead of accepting
		/// a generated byte move or zero fill. Repeatable.
		#[arg(long = "manual", value_name = "FIELD")]
		manual: Vec<String>,
		/// Never prompt for disambiguation, even on a terminal.
		#[arg(long)]
		no_interactive: bool,
		/// Acknowledge that enveloping an already-published contract changes
		/// its wire format.
		#[arg(long = "envelope-ack")]
		envelope_ack: bool,
		/// Record which contract kinds are tracked without a per-item
		/// `migrations` token: `true`, `false`, or a comma-separated list of
		/// `accounts`, `events`, and `instructions`. The policy lives in
		/// migrations/manifest.json; omit the flag to keep the recorded one.
		#[arg(long, value_name = "POLICY")]
		auto: Option<pina_abi::MigrationAuto>,
		/// Record the version envelope width: `u8` (the default), `u16`, or
		/// `u32`. It can change only while nothing is published.
		#[arg(long = "version-type", value_name = "WIDTH")]
		version_type: Option<pina_abi::MigrationVersionType>,
		/// Emit a machine-readable result.
		#[arg(long)]
		json: bool,
	},
	/// Fail if source, process contracts, or transition files drifted.
	Check {
		/// Directory inside the project to discover.
		#[arg(short, long, default_value = ".", hide_default_value = true)]
		project: PathBuf,
		/// Emit a machine-readable result.
		#[arg(long)]
		json: bool,
	},
	/// Show the current version and publication state of every contract.
	Status {
		/// Directory inside the project to discover.
		#[arg(short, long, default_value = ".", hide_default_value = true)]
		project: PathBuf,
		/// Emit a machine-readable result.
		#[arg(long)]
		json: bool,
	},
	/// Inspect or abandon an ambiguous pending deployment.
	Reconcile {
		/// Directory inside the project to discover.
		#[arg(short, long, default_value = ".", hide_default_value = true)]
		project: PathBuf,
		/// Convert the pending deployment into an abandoned receipt. The pinned
		/// versions stay frozen because the deployment may still have gone live.
		#[arg(long)]
		abandon: bool,
		/// Emit a machine-readable result.
		#[arg(long)]
		json: bool,
	},
}

/// Deployed-program verification operations.
#[derive(Subcommand, Debug)]
pub(crate) enum VerifyCommands {
	/// Compare a local SBF executable with a deployed program or buffer.
	///
	/// Fetches on-chain bytecode natively over JSON-RPC (BPF Loader v2,
	/// Upgradeable BPF Loader v3, Buffer accounts, and Loader v4) and compares
	/// trailing-zero-stripped SHA-256 digests. Exits 0 on a match, 2 on a
	/// mismatch, and 1 on an operational error.
	#[command(after_help = r#"Examples:
  pina verify check --program-id <ADDRESS> --cluster devnet
  pina verify check --program-id <ADDRESS> --cluster mainnet \
    --program ./target/deploy/my_program.so
  pina verify check --buffer <BUFFER_ADDRESS> --cluster mainnet --json
  pina verify check --program-id <ADDRESS> --cluster https://rpc.example.com \
    --project ./programs/my_program

Output and status:
  Exit 0 means the executables match. Exit 2 means the comparison completed but
  hashes differ. Exit 1 means validation, RPC, or ELF failure. Cluster aliases
  are mainnet (mainnet-beta accepted as an alias), devnet, testnet, and
  localnet."#)]
	Check {
		/// Deployed program address. Conflicts with --buffer.
		#[arg(
			long,
			value_name = "ADDRESS",
			required_unless_present_any = ["buffer", "env"],
			conflicts_with = "buffer"
		)]
		program_id: Option<String>,

		/// Pre-deploy Upgradeable BPF Loader buffer address. Conflicts with --program-id.
		#[arg(
			long,
			value_name = "ADDRESS",
			required_unless_present_any = ["program_id", "env"],
			conflicts_with = "program_id"
		)]
		buffer: Option<String>,

		/// Solana cluster alias or HTTP(S) RPC URL. Explicit unless `--env` is passed.
		#[arg(long, required_unless_present = "env", value_name = "CLUSTER")]
		cluster: Option<String>,

		/// Named environment from `[environments.<name>]` in `pina.toml`.
		#[arg(long, value_name = "NAME")]
		env: Option<String>,

		/// Local SBF executable. Overrides `--project` artifact discovery.
		#[arg(long, value_name = "PROGRAM.SO")]
		program: Option<PathBuf>,

		/// Directory used to discover the executable and environments. Defaults to the current directory.
		#[arg(
			short,
			long,
			alias = "path",
			default_value = ".",
			hide_default_value = true,
			value_name = "DIR"
		)]
		project: PathBuf,

		/// Emit the comparison report as structured JSON.
		#[arg(long)]
		json: bool,
	},

	/// Anchor a verified build record on-chain (or export an unsigned transaction).
	///
	/// By default, Pina verifies that the build record's executable hash matches
	/// the deployed program over JSON-RPC and writes a compact, zlib-compressed
	/// `pina-verify` witness to Solana's Program Metadata Program without
	/// requiring `solana-verify` or Node.js. Supports separate `--payer`,
	/// `--priority-fee`, third-party `--non-canonical` witnesses, optional
	/// `--compat otter-verify` PDAs, and unsigned Squads `--export`. Pass
	/// `--solana-verify <COMMAND>` on `pina verify` to use the optional external
	/// `solana-verify 0.5.2` repository-rebuild backend instead.
	#[command(after_help = r#"Examples:
  pina verify record --program-id <ADDRESS> --cluster devnet \
    --build-record ./target/pina/verifiable/my_program-<HASH>.json \
    --authority ./upgrade-authority.json --yes

  pina verify record --env mainnet \
    --build-record ./target/pina/verifiable/my_program-<HASH>.json \
    --priority-fee 10000 --yes --allow-mainnet

  pina verify record --program-id <ADDRESS> --cluster mainnet \
    --build-record ./target/pina/verifiable/my_program-<HASH>.json \
    --export <MULTISIG_ADDRESS> --output ./verification.tx \
    --export-encoding base64

  pina verify record --program-id <ADDRESS> --cluster devnet \
    --build-record ./target/pina/verifiable/my_program-<HASH>.json \
    --authority ./auditor.json --non-canonical --yes

Safety:
  The build record binds the validated artifact hash to its public repository,
  full revision, toolchain pins, and Cargo inputs. Interactive recording
  requires typing `record`; automation requires --yes. Submissions to mainnet and
  unknown remote RPC origins additionally require --allow-mainnet (or its alias
  --acknowledge-mainnet). Export never submits a transaction and does not require
  that acknowledgement."#)]
	Record {
		/// Directory used for `pina.toml` environment discovery when `--env` is set.
		#[arg(
			short,
			long,
			alias = "path",
			default_value = ".",
			hide_default_value = true,
			value_name = "DIR"
		)]
		project: PathBuf,

		/// Named environment from `[environments.<name>]` in `pina.toml`.
		#[arg(long, value_name = "NAME")]
		env: Option<String>,

		/// Deployed program address. Explicit unless `--env` supplies `program_id`.
		#[arg(long, required_unless_present = "env", value_name = "ADDRESS")]
		program_id: Option<String>,

		/// Solana cluster alias or HTTP(S) RPC URL. Explicit unless `--env` is passed.
		#[arg(long, required_unless_present = "env", value_name = "CLUSTER")]
		cluster: Option<String>,

		/// Content-addressed record produced by `pina build --verify`.
		#[arg(long, value_name = "FILE")]
		build_record: PathBuf,

		/// Authority keypair (upgrade authority for canonical records, or auditor key for --non-canonical).
		#[arg(
			long,
			alias = "upgrade-authority",
			value_name = "KEYPAIR",
			required_unless_present_any = ["export", "env"]
		)]
		authority: Option<PathBuf>,

		/// Optional separate fee-payer keypair (native PMP mode only; defaults to --authority).
		#[arg(long, value_name = "KEYPAIR")]
		payer: Option<PathBuf>,

		/// Priority fee in microlamports per compute unit (native mode only).
		#[arg(long, default_value_t = 0, value_name = "MICRO_LAMPORTS")]
		priority_fee: u64,

		/// Write a third-party non-canonical Program Metadata witness PDA (`[program, authority, seed]`).
		#[arg(long)]
		non_canonical: bool,

		/// On-chain anchor protocol: `pmp` (default) or `otter-verify` (optional compatibility backend).
		#[arg(long, value_name = "BACKEND")]
		compat: Option<String>,

		/// Export without submitting. Optionally provide a public authority address.
		#[arg(
			long,
			num_args = 0..=1,
			default_missing_value = "",
			requires = "output",
			value_name = "AUTHORITY"
		)]
		export: Option<String>,

		/// Write only the validated encoded transaction payload to FILE.
		#[arg(long, value_name = "FILE", requires = "export")]
		output: Option<PathBuf>,

		/// Encoding for the exported transaction: base64 or base58.
		#[arg(
			long,
			value_enum,
			value_name = "ENCODING",
			requires = "export",
			hide_possible_values = true
		)]
		export_encoding: Option<ExportEncodingArg>,

		/// Confirm recording without an interactive prompt. Has no effect on export.
		#[arg(long, conflicts_with = "export")]
		yes: bool,

		/// Acknowledge submission to mainnet or an unknown remote endpoint.
		#[arg(long, alias = "acknowledge-mainnet")]
		allow_mainnet: bool,

		/// Emit the anchoring outcome as structured JSON (native mode only).
		#[arg(long)]
		json: bool,
	},

	/// Submit an existing on-chain verification PDA to a remote verification API.
	///
	/// Calls the remote verifier HTTP API directly (`https://verify.osec.io` on
	/// mainnet, `https://verify-devnet.osec.io` on devnet, or `--remote-url`).
	/// The default endpoints look up an `otter-verify` PDA, so programs
	/// submitted there must first be recorded with `pina verify record --compat
	/// otter-verify`; custom endpoints via `--remote-url` may accept other
	/// witness formats. Pass `--solana-verify <COMMAND>` on `pina verify` to
	/// delegate to the optional external `solana-verify` backend.
	#[command(after_help = r#"Examples:
  pina verify submit --program-id <ADDRESS> --uploader <ADDRESS>
  pina verify submit --env mainnet --uploader <ADDRESS> --json

UPLOADER is the public address that created the on-chain verification record; it is not a keypair."#)]
	Submit {
		/// Directory used for `pina.toml` environment discovery when `--env` is set.
		#[arg(
			short,
			long,
			alias = "path",
			default_value = ".",
			hide_default_value = true,
			value_name = "DIR"
		)]
		project: PathBuf,

		/// Named environment from `[environments.<name>]` in `pina.toml`.
		#[arg(long, value_name = "NAME")]
		env: Option<String>,

		/// Program address whose recorded build should be verified.
		#[arg(long, required_unless_present = "env", value_name = "ADDRESS")]
		program_id: Option<String>,

		/// Public address that uploaded the verification record.
		#[arg(long, value_name = "ADDRESS")]
		uploader: String,

		/// Target Solana cluster (`mainnet` or `devnet`). Defaults to `mainnet` (or `--env`).
		#[arg(long, value_name = "CLUSTER")]
		cluster: Option<String>,

		/// Optional credential-free HTTPS (or loopback HTTP) remote verifier base URL.
		#[arg(long, value_name = "URL")]
		remote_url: Option<String>,

		/// Emit the remote verifier response as structured JSON.
		#[arg(long)]
		json: bool,
	},

	/// Read the remote-verifier status for a program.
	///
	/// Queries the remote verifier HTTP API directly (`https://verify.osec.io` on
	/// mainnet, `https://verify-devnet.osec.io` on devnet, or `--remote-url`).
	/// Pass `--solana-verify <COMMAND>` on `pina verify` to delegate to the
	/// optional external `solana-verify` backend.
	#[command(after_help = r#"Examples:
  pina verify status --program-id <ADDRESS>
  pina verify status --env devnet --json

This command is read-only."#)]
	Status {
		/// Directory used for `pina.toml` environment discovery when `--env` is set.
		#[arg(
			short,
			long,
			alias = "path",
			default_value = ".",
			hide_default_value = true,
			value_name = "DIR"
		)]
		project: PathBuf,

		/// Named environment from `[environments.<name>]` in `pina.toml`.
		#[arg(long, value_name = "NAME")]
		env: Option<String>,

		/// Program address to inspect.
		#[arg(long, required_unless_present = "env", value_name = "ADDRESS")]
		program_id: Option<String>,

		/// Target Solana cluster (`mainnet` or `devnet`). Defaults to `mainnet` (or `--env`).
		#[arg(long, value_name = "CLUSTER")]
		cluster: Option<String>,

		/// Optional credential-free HTTPS (or loopback HTTP) remote verifier base URL.
		#[arg(long, value_name = "URL")]
		remote_url: Option<String>,

		/// Emit the remote verification status as structured JSON.
		#[arg(long)]
		json: bool,
	},

	/// Print or list versioned JSON Schemas (Draft 2020-12) for verification documents.
	///
	/// Every verification document emitted by `pina verify` carries both a
	/// permanent `$schema` URI and a strict `SemVer` `schemaVersion`. Major
	/// bumps are breaking (consumers fail closed); minor bumps are additive.
	#[command(after_help = r#"Examples:
  pina verify schema --list
  pina verify schema verdict
  pina verify schema verdict --version 1.0.0
  pina verify schema build-record --version 2.0.0
  pina verify schema build-audit

Documents:
  verdict            Multidimensional Trust Verdict (`pina verify program --json`)
  build-record       Verified build provenance receipt (in-toto v1 Statement)
  toolchain-catalog  Pinned Agave / cargo-build-sbf / platform-tools catalog
  build-audit        Zero-execution build-time attack surface audit"#)]
	Schema {
		/// Schema document name (`verdict`, `build-record`, `toolchain-catalog`, or `build-audit`).
		#[arg(
			value_name = "DOCUMENT",
			required_unless_present = "list",
			conflicts_with = "list"
		)]
		document: Option<String>,

		/// Assert that this Pina build ships the exact `MAJOR.MINOR.PATCH` schema version.
		#[arg(long, value_name = "SEMVER", conflicts_with = "list")]
		version: Option<String>,

		/// List all embedded verification JSON Schemas and their current versions.
		#[arg(long)]
		list: bool,
	},

	/// Audit the compile-time attack surface of a program without executing any code.
	///
	/// Inspects the resolved Cargo dependency closure (normal and build
	/// dependencies only) and workspace `[patch]` tables to inventory every
	/// `build.rs` script (with SHA-256 hashes), `proc-macro` crate, and
	/// non-registry dependency before a build runs.
	#[command(after_help = r#"Examples:
  pina verify audit-build
  pina verify audit-build --project ./examples/counter_program
  pina verify audit-build --project ./examples/counter_program --json

Safety:
  Runs `cargo metadata` only and never compiles or executes build scripts or
  proc-macro crates."#)]
	AuditBuild {
		/// Directory containing the program crate to audit. Defaults to the current directory.
		#[arg(
			short,
			long,
			default_value = ".",
			hide_default_value = true,
			value_name = "DIR"
		)]
		project: PathBuf,

		/// Emit the versioned `build-audit` JSON document (`schemaVersion: "1.0.0"`).
		#[arg(long)]
		json: bool,
	},

	/// List pinned `anza-xyz/platform-tools` archives and Agave toolchain mappings.
	///
	/// Prints the built-in decoupled SBF toolchain catalog or validates and
	/// prints an operator-supplied Day-0 `--catalog` JSON file against
	/// `toolchain-catalog` v1 (`SemVer` fail-closed).
	#[command(after_help = r#"Examples:
  pina verify toolchains
  pina verify toolchains --json
  pina verify toolchains --catalog ./custom-toolchains.json --json"#)]
	Toolchains {
		/// Optional Day-0 `toolchain-catalog` JSON file to validate and display.
		#[arg(long, value_name = "FILE")]
		catalog: Option<PathBuf>,

		/// Emit the versioned `toolchain-catalog` JSON document (`schemaVersion: "1.0.0"`).
		#[arg(long)]
		json: bool,
	},

	/// Verify a deployed program or buffer and emit a Multidimensional Trust Verdict.
	///
	/// Independently evaluates six security dimensions (bytecode, upgrade
	/// authority, on-chain/external provenance, decoupled toolchain pins,
	/// build-time attack surface, and hermetic reproducibility), emits
	/// Pina-free reproduction steps (`requiresPina: false`), and optionally
	/// writes an SLSA v1.0 Verification Summary Attestation (`--emit-vsa`).
	#[command(after_help = r#"Examples:
  pina verify program <PROGRAM_ID>
  pina verify program <PROGRAM_ID> --cluster devnet --mode inspect --json
  pina verify program --buffer <BUFFER_ADDRESS> --attestation ./record.json --json
  pina verify program <PROGRAM_ID> --witness <AUTHORITY> --emit-vsa ./verdict.vsa.json

Output and exit codes:
  Exit 0: verified, partially_verified, or inspect mode without mismatch.
  Exit 2: bytecode mismatch (rebuilt or attested hash differs from on-chain).
  Exit 3: unverified (no matching provenance in non-inspect modes).
  Exit 1: operational, RPC, validation, or forced-rebuild error."#)]
	Program {
		/// Deployed program address. Conflicts with --buffer.
		#[arg(
			value_name = "PROGRAM_ID",
			required_unless_present = "buffer",
			conflicts_with = "buffer"
		)]
		program_id: Option<String>,

		/// Pre-deploy Upgradeable BPF Loader buffer address. Conflicts with `PROGRAM_ID`.
		#[arg(
			long,
			value_name = "ADDRESS",
			required_unless_present = "program_id",
			conflicts_with = "program_id"
		)]
		buffer: Option<String>,

		/// Target Solana cluster alias or HTTP(S) RPC URL. Defaults to `mainnet`.
		#[arg(long, default_value = "mainnet", value_name = "CLUSTER")]
		cluster: String,

		/// Verification mode: `auto`, `rebuild`, `attestation`, or `inspect`.
		#[arg(long, default_value = "auto", value_name = "MODE")]
		mode: String,

		/// Third-party witness authority whose non-canonical PMP PDA should be checked (repeatable).
		#[arg(long, value_name = "PUBKEY")]
		witness: Vec<String>,

		/// External `build-record` v2 (in-toto v1) or v1 JSON attestation file.
		#[arg(long, value_name = "FILE")]
		attestation: Option<PathBuf>,

		/// Optional Day-0 `toolchain-catalog` JSON file for custom toolchain recognition.
		#[arg(long, value_name = "FILE")]
		toolchain_catalog: Option<PathBuf>,

		/// Explicit container runtime binary (`docker` or `podman`) for hermetic rebuilds.
		#[arg(long, value_name = "COMMAND")]
		container_runtime: Option<OsString>,

		/// Synthesize and build the deterministic builder image locally instead of pulling.
		#[arg(long)]
		local_builder: bool,

		/// Emit an SLSA v1.0 Verification Summary Attestation (in-toto v1 JSON) to FILE.
		#[arg(long, value_name = "FILE")]
		emit_vsa: Option<PathBuf>,

		/// Sign the emitted VSA inside a DSSE Ed25519 envelope using KEYPAIR.
		#[arg(long, value_name = "KEYPAIR", requires = "emit_vsa")]
		sign_vsa: Option<PathBuf>,

		/// Emit the strict `SemVer` Multidimensional Trust Verdict JSON (`verdict.v1.schema.json`).
		#[arg(long)]
		json: bool,
	},
}

/// Transaction encoding supported by solana-verify exports.
#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum ExportEncodingArg {
	Base64,
	Base58,
}

/// Named upstream clusters supported by Surfpool.
#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub(crate) enum SurfpoolCluster {
	Mainnet,
	Devnet,
	Testnet,
}

impl SurfpoolCluster {
	pub(crate) const fn as_str(self) -> &'static str {
		match self {
			Self::Mainnet => "mainnet",
			Self::Devnet => "devnet",
			Self::Testnet => "testnet",
		}
	}
}

/// Managed external tool operations.
#[derive(Subcommand, Debug)]
pub(crate) enum ToolsCommands {
	/// Download, verify, and install managed tools into Pina's per-user cache.
	///
	/// Omit TOOL (or pass `--all`) to install every tool managed by Pina.
	/// Binaries are verified by SHA-256 against Pina's pinned release manifest
	/// and stored outside `PATH`.
	#[command(
		after_help = "Examples:\n  pina tools install\n  pina tools install --all\n  pina tools \
		              install surfpool\n  pina tools install surfpool --force\n\nCache \
		              location:\n  Set `PINA_SURFPOOL_CACHE_DIR` to override Pina's managed \
		              Surfpool cache directory."
	)]
	Install {
		/// Tools to install. Omit (or pass `--all`) to install every managed tool.
		#[arg(value_enum, value_name = "TOOL")]
		tools: Vec<ManagedToolArg>,

		/// Install every tool managed by Pina (the default when no TOOL is listed).
		#[arg(long, conflicts_with = "tools")]
		all: bool,

		/// Re-download and overwrite binaries already present in Pina's managed cache.
		#[arg(long)]
		force: bool,
	},

	/// Report installation status and active resolution for every managed tool.
	///
	/// Never downloads tools or modifies the cache.
	#[command(after_help = "Examples:\n  pina tools status\n  pina tools status --json")]
	Status {
		/// Emit a stable machine-readable JSON document.
		#[arg(long)]
		json: bool,
	},

	/// Print the resolved executable path for a managed tool.
	///
	/// Resolves in order: `PINA_SURFPOOL`, Pina's managed cache, then `PATH`.
	/// Emits a warning on stderr when falling back to `PATH`, and exits non-zero
	/// with install instructions when the tool is absent everywhere.
	#[command(after_help = "Examples:\n  pina tools path surfpool")]
	Path {
		/// Managed tool to resolve.
		#[arg(value_enum, value_name = "TOOL")]
		tool: ManagedToolArg,
	},
}

/// External tools managed by `pina tools`.
#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum ManagedToolArg {
	/// Surfpool local Solana validator / Surfnet CLI.
	Surfpool,
}

impl ManagedToolArg {
	pub(crate) const fn into_tool(self) -> pina_cli::tools::ManagedTool {
		match self {
			Self::Surfpool => pina_cli::tools::ManagedTool::Surfpool,
		}
	}
}

/// Output formats supported by `pina spec`.
#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum SpecFormatArg {
	/// Human-readable Markdown Spec Cards with exact byte offsets and TODO(human) invariants.
	Markdown,
	/// Rust `#[cfg(kani)]` entrypoint-guard harnesses and negative-test checklist.
	Kani,
	/// `qedsvm` v0.11.0 `.qedoverlay.toml` skeleton with account field offset hints.
	#[value(name = "qedoverlay", alias = "qed-overlay")]
	QedOverlay,
	/// Certora Solana Prover CVLR rule skeleton (out-of-tree GPLv3 verifier).
	Cvlr,
	/// Stable, versioned machine-readable JSON document.
	Json,
}

impl SpecFormatArg {
	pub(crate) const fn into_format(self) -> pina_cli::spec::SpecFormat {
		match self {
			Self::Markdown => pina_cli::spec::SpecFormat::Markdown,
			Self::Kani => pina_cli::spec::SpecFormat::Kani,
			Self::QedOverlay => pina_cli::spec::SpecFormat::QedOverlay,
			Self::Cvlr => pina_cli::spec::SpecFormat::Cvlr,
			Self::Json => pina_cli::spec::SpecFormat::Json,
		}
	}
}
