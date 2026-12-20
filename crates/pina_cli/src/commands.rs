use std::fs;
use std::io::IsTerminal;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;

use atomic_write_file::AtomicWriteFile;
use clap::CommandFactory;
use clap_complete::generate;
use owo_colors::OwoColorize;
use pina_cli::abi;
use pina_cli::skill::SkillAction;

use crate::cli::AbiCommands;
use crate::cli::Cli;
use crate::cli::ClientArg;
use crate::cli::Commands;
use crate::cli::ExportEncodingArg;
use crate::cli::IdlExportEncodingArg;
use crate::cli::KeysCommands;
use crate::cli::ManagedToolArg;
use crate::cli::MigrationCommands;
use crate::cli::ProfileCommands;
use crate::cli::ReleaseCommands;
use crate::cli::SkillCommands;
use crate::cli::SnapshotViewArg;
use crate::cli::SpecFormatArg;
use crate::cli::SurfpoolCluster;
use crate::cli::ToolsCommands;
use crate::cli::VerifyCommands;
use crate::idl_command;

pub(crate) fn run(cli: Cli) {
	match cli.command {
		Commands::Build(args) => {
			let crate::cli::BuildArgs {
				project,
				features,
				no_default_features,
				profile,
				outlined_spines,
				stack_limit,
				allow_stack_overflow,
				no_lto,
				no_size_profile,
				overflow_checks,
				verify,
				solana_verify,
				toolchain_catalog,
				platform_tools,
				agave,
				sbpf_arch,
				container_runtime,
				local_builder,
			} = *args;
			let build_cfg = pina_cli::project::build_config_at(&project).unwrap_or_default();
			let options = resolve_build_options(
				project,
				features,
				no_default_features,
				profile,
				outlined_spines,
				stack_limit,
				allow_stack_overflow,
				no_lto,
				no_size_profile,
				overflow_checks,
				&build_cfg,
			);
			if verify && solana_verify.is_none() {
				let mut native_verify =
					pina_cli::verify_builder::NativeVerifyBuildOptions::default();
				native_verify.toolchain_catalog = toolchain_catalog;
				native_verify.platform_tools = platform_tools;
				native_verify.agave = agave;
				native_verify.sbpf_arch = sbpf_arch;
				native_verify.container_runtime = container_runtime;
				native_verify.local_builder = local_builder;
				native_verify.compact = options.size_profile.is_compact();
				native_verify.stack_limit = Some(options.stack_limit);
				native_verify.allow_stack_overflow = options.allow_stack_overflow;
				run_native_verified_build(&options, &native_verify);
			} else {
				run_build(
					&options,
					verify,
					solana_verify.unwrap_or_else(|| std::ffi::OsString::from("solana-verify")),
				);
			}
		}
		Commands::Lint {
			project,
			fix,
			build_driver,
			explain,
		} => run_lint(project, fix, build_driver, explain),
		Commands::Locks {
			project,
			json,
			deny_hotspots,
		} => run_locks(&project, json, deny_hotspots),
		Commands::Map {
			project,
			output,
			json,
		} => run_map(&project, output, json),
		Commands::Spec {
			project,
			format,
			instruction,
			output,
		} => run_spec(&project, format, instruction.as_deref(), output.as_deref()),
		Commands::Snapshot { view, save } => run_snapshot(view, save),
		Commands::Migrations { command } => run_migrations(*command),
		Commands::Abi { command } => run_abi(command),
		Commands::Generate {
			project,
			clients,
			output,
			mode,
			no_scaffold,
			npx,
		} => run_generate(project, clients, output, mode, no_scaffold, npx),
		Commands::Cpi {
			idl,
			stdin,
			output,
			mode,
			no_scaffold,
			npx,
			skip_unsupported_instructions,
		} => {
			run_cpi(
				idl.as_deref(),
				stdin,
				&output,
				mode,
				no_scaffold,
				&npx,
				skip_unsupported_instructions,
			);
		}
		Commands::Import {
			name,
			program_id,
			idl,
			url,
			cluster,
			output,
			mode,
			npx,
			skip_unsupported_instructions,
		} => {
			run_import(&ImportCommand {
				name: &name,
				program_id: &program_id,
				idl: idl.as_deref(),
				url: url.as_deref(),
				cluster: &cluster,
				output: output.as_deref(),
				mode,
				npx: &npx,
				skip_unsupported_instructions,
			});
		}
		Commands::Idl { command, generate } => idl_command::run_idl_command(command, &generate),
		Commands::Docs { topic } => run_docs(topic.as_deref()),
		Commands::Skill { command } => run_skill_command(command),
		Commands::Init {
			name,
			path,
			force,
			sbpf_linker,
		} => run_init(name.as_str(), path.as_deref(), force, sbpf_linker),
		Commands::Keys {
			path,
			keypair,
			json,
			command,
		} => run_keys(&path, keypair.as_deref(), json, command.as_ref()),
		Commands::Doctor { path, json } => run_doctor(&path, json),
		Commands::Tools { command } => run_tools(command),
		Commands::Explain {
			signature,
			transaction_file,
			network,
			rpc_url,
			project,
			json,
		} => {
			let input = unwrap_or_exit(explain_input(
				signature,
				transaction_file,
				network,
				rpc_url.as_deref(),
			));
			run_explain(project, input, json);
		}
		Commands::Completions { shell } => {
			generate(shell, &mut Cli::command(), "pina", &mut std::io::stdout());
		}
		Commands::Test {
			project,
			unit,
			compatibility,
			filter,
			record_compute_units,
		} => {
			if record_compute_units {
				run_record_compute_units(&project, compatibility);
			} else {
				run_test(project, unit, compatibility, filter);
			}
		}
		Commands::Dev {
			project,
			network,
			rpc_url,
			yes,
		} => run_dev(project, network, rpc_url, yes),
		Commands::Profile {
			path,
			project,
			json,
			output,
			stack_limit,
			deny_stack_overflow,
			command,
		} => {
			match command {
				None => {
					run_profile(
						path.as_deref(),
						&project,
						json,
						output.as_deref(),
						stack_limit,
						deny_stack_overflow,
					);
				}
				Some(ProfileCommands::Compare {
					baseline,
					path,
					project,
					json,
					fail_cu,
					fail_percent,
				}) => {
					run_profile_compare(
						baseline.as_path(),
						path.as_deref(),
						&project,
						json,
						pina_profile::RegressionThreshold {
							delta_cu: fail_cu,
							delta_percent: fail_percent,
						},
					);
				}
				Some(ProfileCommands::Trace {
					project,
					filter,
					instruction,
					trace_dir,
					json,
					folded,
					output,
					export_pcs,
				}) => {
					run_profile_trace(
						&pina_cli::profile_trace::TraceOptions {
							project,
							filter,
							trace_dir,
						},
						instruction.as_deref(),
						trace_format(json, folded),
						output.as_deref(),
						export_pcs.as_deref(),
					);
				}
			}
		}
		Commands::Rehearse(args) => {
			let crate::cli::RehearseArgs {
				project,
				env,
				network,
				rpc_url,
				program,
				build,
				limit,
				signatures,
				json,
				allow_changes,
			} = *args;
			let resolved_network = unwrap_or_exit(resolve_rehearse_network(
				&project,
				env.as_deref(),
				network,
				rpc_url,
			));
			run_rehearse(
				&pina_cli::rehearse::RehearseOptions {
					project,
					network: resolved_network,
					program,
					build,
					limit: usize::from(limit),
					signatures,
				},
				json,
				allow_changes,
			);
		}
		Commands::Verify {
			command,
			solana_verify,
		} => run_verify(*command, solana_verify),
		Commands::Deploy(args) => {
			let crate::cli::DeployArgs {
				project,
				env,
				program,
				build,
				verify,
				program_keypair,
				upgrade_only,
				upgrade_authority,
				buffer_only,
				immutable,
				payer,
				cluster,
				dry_run,
				json,
				yes,
				allow_mainnet,
				record_publication,
				remote_command,
				rehearse,
				rehearse_limit,
				allow_rehearsal_changes,
			} = *args;
			let env_resolved = env
				.as_deref()
				.map(|name| resolve_cli_environment(&project, name));
			let cluster = resolve_cluster_or_env(cluster, env_resolved.as_ref());
			let upgrade_authority_raw = unwrap_or_exit(
				upgrade_authority
					.or_else(|| {
						env_resolved
							.as_ref()
							.and_then(|(_, cfg)| cfg.upgrade_authority.clone())
					})
					.ok_or(
						"`--upgrade-authority` (or `upgrade_authority` under `[environments]`) is \
						 required",
					),
			);
			let payer = unwrap_or_exit(
				payer
					.or_else(|| {
						env_resolved.as_ref().and_then(|(_, cfg)| {
							cfg.payer
								.as_deref()
								.map(pina_cli::project::expand_user_path)
						})
					})
					.ok_or("`--payer` (or `payer` under `[environments]`) is required"),
			);
			let buffer_only = buffer_only
				|| env_resolved
					.as_ref()
					.is_some_and(|(_, cfg)| cfg.deploy_mode.uses_buffer());
			let verify = verify || env_resolved.as_ref().is_some_and(|(_, cfg)| cfg.verifiable);
			let freeze_migrations = env_resolved
				.as_ref()
				.is_none_or(|(_, cfg)| cfg.freezes_migrations());
			let environment_name = env_resolved.map(|(name, _)| name);

			// clap rejects --upgrade-only together with --program-keypair.
			let program_address = match program_keypair {
				_ if upgrade_only => pina_cli::deploy::ProgramAddress::DeclaredId,
				Some(path) => pina_cli::deploy::ProgramAddress::Keypair(path),
				None => pina_cli::deploy::ProgramAddress::ConventionalKeypair,
			};
			let expanded_auth = pina_cli::project::expand_user_path(&upgrade_authority_raw);
			let upgrade_authority = if expanded_auth.exists() {
				pina_cli::deploy::UpgradeAuthority::Keypair(expanded_auth)
			} else {
				pina_cli::deploy::UpgradeAuthority::from_cli_arg(&upgrade_authority_raw)
			};
			run_deploy(
				project,
				program,
				build,
				verify,
				program_address,
				upgrade_authority,
				buffer_only,
				immutable,
				payer,
				&cluster,
				dry_run,
				json,
				yes,
				allow_mainnet,
				record_publication,
				freeze_migrations,
				environment_name,
				remote_command,
				rehearse.then(|| {
					DeployRehearsal {
						limit: rehearse_limit
							.map_or(pina_cli::rehearse::DEFAULT_LIMIT, usize::from),
						allow_changes: allow_rehearsal_changes,
					}
				}),
			);
		}
		Commands::Release { command } => run_release(*command),
	}
}

/// Run an ABI document contract operation.
fn run_abi(command: AbiCommands) {
	match command {
		AbiCommands::Schema { document, version } => {
			let code = abi::run_abi_schema(&document, version.as_deref());
			if code != 0 {
				std::process::exit(code);
			}
		}
		AbiCommands::Layout { project, json } => {
			let code = abi::run_abi_layout(&project, json);
			if code != 0 {
				std::process::exit(code);
			}
		}
	}
}

fn run_migrations(command: MigrationCommands) {
	match command {
		MigrationCommands::Sync {
			project,
			renames,
			assume_removed,
			manual,
			no_interactive,
			envelope_ack,
			json,
		} => {
			// The one-command loop: make -> build -> generate. Each stage
			// keeps its own gate; make fails with the same question payloads
			// as the standalone command.
			let answers = match build_migration_answers(
				&project,
				&renames,
				&assume_removed,
				&manual,
				no_interactive,
			) {
				Ok(mut answers) => {
					answers.set_envelope_ack(envelope_ack);
					answers
				}
				Err(reason) => {
					if json {
						print_json(&pina_cli::migrations::JsonErrorEnvelope {
							error: reason.clone(),
							questions: None,
						});
					}
					eprintln!("{} {reason}", "Error".red().bold());
					std::process::exit(1);
				}
			};
			let output =
				match pina_cli::migrations::create_migrations_with_answers(&project, &answers) {
					Ok(output) => output,
					Err(error) => {
						if json {
							let questions = match &error {
								pina_cli::migrations::MigrationError::DisambiguationRequired {
									questions,
								} => Some(questions.as_slice()),
								_ => None,
							};
							print_json(&pina_cli::migrations::JsonErrorEnvelope {
								error: error.to_string(),
								questions,
							});
						}
						eprintln!("{} {error}", "Error".red().bold());
						std::process::exit(1);
					}
				};
			for warning in &output.data_warnings {
				println!("{} {warning}", "⚠".yellow().bold());
			}
			print_migration_notices(&output);
			run_build(
				&pina_cli::build::BuildOptions::from_project_path(project.clone()),
				false,
				std::ffi::OsString::from("solana"),
			);
			run_generate(project, Vec::new(), None, None, false, "node".to_owned());
			if json {
				print_json(&output);
			}
			println!("{} Sync complete", "✔".green());
		}
		MigrationCommands::Inspect {
			address,
			project,
			url,
			json,
		} => {
			let report = pina_cli::migrations::inspect::run_inspect(&project, &address, &url);
			match report {
				Ok((report, exit)) => {
					if json {
						print_json(&report);
					} else {
						print_inspect_report(&report);
					}
					if exit.code != 0 {
						std::process::exit(exit.code);
					}
				}
				Err(error) => {
					if json {
						print_json(&pina_cli::migrations::JsonErrorEnvelope {
							error: error.to_string(),
							questions: None,
						});
					}
					eprintln!("{} {error}", "Error".red().bold());
					std::process::exit(2);
				}
			}
		}
		MigrationCommands::Create {
			project,
			renames,
			assume_removed,
			manual,
			no_interactive,
			envelope_ack,
			auto,
			version_type,
			json,
		} => {
			let answers = match build_migration_answers(
				&project,
				&renames,
				&assume_removed,
				&manual,
				no_interactive,
			) {
				Ok(mut answers) => {
					answers.set_envelope_ack(envelope_ack);
					answers.set_policy(auto, version_type);
					answers
				}
				Err(reason) => {
					if json {
						print_json(&pina_cli::migrations::JsonErrorEnvelope {
							error: reason.clone(),
							questions: None,
						});
					}
					eprintln!("{} {reason}", "Error".red().bold());
					std::process::exit(1);
				}
			};
			let output =
				match pina_cli::migrations::create_migrations_with_answers(&project, &answers) {
					Ok(output) => output,
					Err(error) => {
						if json {
							let questions = match &error {
								pina_cli::migrations::MigrationError::DisambiguationRequired {
									questions,
								} => Some(questions.as_slice()),
								_ => None,
							};
							print_json(&pina_cli::migrations::JsonErrorEnvelope {
								error: error.to_string(),
								questions,
							});
						}
						eprintln!("{} {error}", "Error".red().bold());
						std::process::exit(1);
					}
				};
			if json {
				print_json(&output);
				return;
			}
			println!("{} Updated {}", "✔".green(), escaped_path(&output.manifest));
			for contract in &output.created_contracts {
				println!("Created {contract}@0");
			}
			for contract in &output.advanced_versions {
				println!("Advanced {contract}");
			}
			for contract in &output.updated_drafts {
				println!("Updated draft {contract}");
			}
			for contract in &output.extended_processes {
				println!("Appended optional accounts to {contract}");
			}
			for contract in &output.released_snapshots {
				println!("Released snapshot {contract}");
			}
			for path in &output.manual_transitions {
				println!("Manual migration required: {}", escaped_path(path));
			}
			for path in &output.stale_manual_transitions {
				println!(
					"{} The draft's layout changed, so its hand-written body was moved to {}; \
					 port it into the regenerated stub",
					"⚠".yellow().bold(),
					escaped_path(path)
				);
			}
			for warning in &output.data_warnings {
				println!("{} {warning}", "⚠".yellow().bold());
			}
			print_migration_notices(&output);
		}
		MigrationCommands::Check { project, json } => {
			let statuses = unwrap_or_exit(pina_cli::migrations::check_migrations(&project));
			if json {
				print_json(&statuses);
				return;
			}
			if statuses.is_empty() {
				println!("No migration-aware contracts.");
				return;
			}
			print_migration_statuses(&statuses);
			println!("{} Migration history is consistent", "✔".green());
		}
		MigrationCommands::Status { project, json } => {
			let report = unwrap_or_exit(pina_cli::migrations::migration_status_report(&project));
			if json {
				print_json(&report);
				return;
			}
			if report.statuses.is_empty() {
				println!("No migration-aware contracts.");
			} else {
				print_migration_statuses(&report.statuses);
				println!("{} Migration history is consistent", "✔".green());
			}
			print_migration_cost_preview(&report.cost_preview);
		}
		MigrationCommands::Reconcile {
			project,
			abandon,
			json,
		} => {
			let output = unwrap_or_exit(pina_cli::migrations::reconcile_publication(
				&project, abandon,
			));
			if json {
				print_json(&output);
				return;
			}
			if output.no_pending {
				println!("No pending deployment.");
				return;
			}
			if output.abandoned {
				println!(
					"{} Pending deployment recorded as abandoned. Its versions stay frozen.",
					"✔".green()
				);
				return;
			}
			let cluster = output.cluster.as_deref().unwrap_or("unknown");
			let rpc_url = output.rpc_url.as_deref().unwrap_or("unknown");
			let program_id = output.program_id.as_deref().unwrap_or("unknown");
			let digest = output.executable_sha256.as_deref().unwrap_or("unknown");
			println!("Pending deployment for {program_id} on {cluster} ({rpc_url})");
			println!("Planned executable digest: {digest}");
			println!(
				"Rerun the exact same {cluster} deployment to reconcile it, or pass --abandon \
				 once you are certain it never went live."
			);
		}
	}
}

fn run_lint(project: PathBuf, fix: bool, build_driver: bool, explain: Option<String>) {
	if let Some(name) = explain {
		run_lint_explain(&name);
	}

	let output = unwrap_or_exit(pina_cli::lint::lint_project(&pina_cli::lint::LintOptions {
		project,
		fix,
		build_driver,
	}));

	if output.fix {
		println!(
			"{} Applied available Pina security lint fixes for {} ({})",
			"✔".green(),
			escaped_text(&output.package_name),
			output.driver_origin.as_str(),
		);
	} else {
		println!(
			"{} Pina security lints passed for {} ({})",
			"✔".green(),
			escaped_text(&output.package_name),
			output.driver_origin.as_str(),
		);
	}
}

/// Print one lint's reference, or fail with the names that are available.
fn run_lint_explain(name: &str) -> ! {
	let Some(explanation) = pina_cli::lint_reference::explain(name) else {
		eprintln!(
			"{} Unknown pina lint `{}`. Run `pina lint --explain <LINT>` with one of: {}",
			"Error".red().bold(),
			escaped_text(name),
			pina_cli::lint_reference::names().join(", "),
		);
		std::process::exit(1);
	};

	println!("{} ({})\n", explanation.name, explanation.default_level);
	println!("{}\n", explanation.contract);
	println!("Why this matters: {}\n", explanation.rationale);
	println!("Blessing an exception: {}", explanation.blessing);
	std::process::exit(0);
}

fn run_keys(path: &Path, keypair: Option<&Path>, json: bool, command: Option<&KeysCommands>) {
	match command {
		None | Some(KeysCommands::Show) => {
			let inspection = unwrap_or_exit(pina_cli::keys::inspect_keys(path, keypair));

			if json {
				print_json(&inspection);
				return;
			}

			println!(
				"Program: {}",
				escaped_text(&inspection.project.package_name)
			);
			println!(
				"Source: {}",
				escaped_path(&inspection.project.library_source)
			);
			println!("Declared program ID: {}", inspection.declared_program_id);
			println!("Keypair: {}", escaped_path(&inspection.keypair));

			match (&inspection.keypair_program_id, inspection.matches) {
				(Some(program_id), Some(true)) => {
					println!("Keypair program ID: {program_id}");
					println!("Status: source and keypair match");
				}
				(Some(program_id), Some(false)) => {
					println!("Keypair program ID: {program_id}");
					println!("Status: mismatch; review and run `pina keys sync`");
				}
				_ => {
					println!(
						"Status: keypair not found; run `pina keys new` to create one (source was \
						 not changed)"
					);
				}
			}
		}
		Some(KeysCommands::Sync) => {
			let sync = unwrap_or_exit(pina_cli::keys::sync_keys(path, keypair));

			if json {
				print_json(&sync);
				return;
			}

			if sync.changed {
				println!("{} Updated {}", "✔".green(), escaped_path(&sync.source));
				println!("Previous program ID: {}", sync.previous_program_id);
				println!("Program ID: {}", sync.program_id);
			} else {
				println!("Program ID already matches {}", sync.program_id);
			}
			print_migration_history_rebind(sync.migration_history_program_id.as_deref());
		}
		Some(KeysCommands::New { force }) => {
			let generation = unwrap_or_exit(pina_cli::keys::generate_keys(path, keypair, *force));

			if json {
				print_json(&generation);
				return;
			}

			println!(
				"{} Created {}",
				"✔".green(),
				escaped_path(&generation.keypair)
			);
			println!("Updated: {}", escaped_path(&generation.source));
			println!("Program ID: {}", generation.program_id);
			print_migration_history_rebind(generation.migration_history_program_id.as_deref());
		}
	}
}

/// Explain the follow-up a program-ID change needs when migrations are tracked.
fn print_migration_history_rebind(recorded: Option<&str>) {
	let Some(recorded) = recorded else {
		return;
	};
	println!(
		"{} migrations/manifest.json still records program {recorded}. Run `pina migrations \
		 create` to rebind an unpublished history; published history cannot move to a new program \
		 ID.",
		"⚠".yellow().bold()
	);
}

fn run_locks(project: &Path, json: bool, deny_hotspots: bool) {
	let report = unwrap_or_exit(pina_cli::locks::analyze_project(project));

	if json {
		print_json(&report);
	} else {
		print!("{}", report.render_text());
	}

	let denied = report.denied_hotspots().count();
	if deny_hotspots && denied > 0 {
		eprintln!(
			"{} {denied} hotspot(s) are not listed in `[locks] allow` in pina.toml",
			"Error".red().bold()
		);
		std::process::exit(1);
	}
}

fn run_map(project: &Path, output: Option<PathBuf>, json: bool) {
	let project_map = unwrap_or_exit(pina_cli::map::map_project(project));

	if json {
		print_json(&project_map.map);
		return;
	}

	let path = output.unwrap_or(project_map.default_output);
	unwrap_or_exit(pina_cli::map::write_html(&project_map.map, &path));
	eprintln!(
		"{} Wrote the program map for {}",
		"✔".green(),
		escaped_text(&project_map.map.locks.program)
	);
	println!("{}", path.display());
}

fn run_spec(
	project: &Path,
	format: SpecFormatArg,
	instruction: Option<&str>,
	output: Option<&Path>,
) {
	let mut spec = unwrap_or_exit(pina_cli::spec::spec_project(project));

	if let Some(requested) = instruction {
		unwrap_or_exit(pina_cli::spec::filter_instruction(&mut spec, requested));
	}

	let rendered = unwrap_or_exit(pina_cli::spec::render_spec(&spec, format.into_format()));

	if let Some(path) = output {
		unwrap_or_exit(pina_cli::spec::write_spec_output(path, rendered.as_bytes()));
		eprintln!(
			"{} Wrote the specification for {}",
			"✔".green(),
			escaped_text(&spec.program)
		);
		unwrap_or_exit(write_os_str_line(
			&mut std::io::stdout().lock(),
			path.as_os_str(),
		));
	} else {
		print!("{rendered}");
	}
}

fn run_doctor(path: &Path, json: bool) {
	let report = pina_cli::doctor::diagnose(path);

	if json {
		print_json(&report);
	} else {
		print!("{}", report.render_text());
	}

	if !report.is_usable() {
		std::process::exit(1);
	}
}

fn run_tools(command: ToolsCommands) {
	match command {
		ToolsCommands::Install { tools, all, force } => {
			let selected = selected_managed_tools(&tools, all);
			let outcomes = unwrap_or_exit(pina_cli::tools::install_tools(&selected, force));
			print!("{}", render_tool_install_outcomes(&outcomes));
		}
		ToolsCommands::Status { json } => {
			let statuses = pina_cli::tools::managed_tool_statuses();
			if json {
				print_json(&statuses);
			} else {
				print!("{}", render_tool_statuses(&statuses));
			}
		}
		ToolsCommands::Path { tool } => {
			let resolved = unwrap_or_exit(pina_cli::tools::resolve_tool(tool.into_tool()));
			if resolved.origin == pina_cli::tools::ToolOrigin::Path {
				eprintln!(
					"{}",
					pina_cli::tools::path_fallback_warning(&resolved.executable)
				);
			}
			unwrap_or_exit(write_os_str_line(
				&mut std::io::stdout().lock(),
				&resolved.executable,
			));
		}
	}
}

fn write_os_str_line(writer: &mut impl Write, value: &std::ffi::OsStr) -> std::io::Result<()> {
	#[cfg(unix)]
	{
		use std::os::unix::ffi::OsStrExt;

		writer.write_all(value.as_bytes())?;
		writer.write_all(b"\n")
	}

	#[cfg(not(unix))]
	{
		writeln!(writer, "{}", Path::new(value).display())
	}
}

fn selected_managed_tools(
	tools: &[ManagedToolArg],
	all: bool,
) -> Vec<pina_cli::tools::ManagedTool> {
	if all || tools.is_empty() {
		Vec::new()
	} else {
		tools
			.iter()
			.copied()
			.map(ManagedToolArg::into_tool)
			.collect()
	}
}

fn render_tool_install_outcomes(outcomes: &[pina_cli::tools::InstallOutcome]) -> String {
	use std::fmt::Write as _;

	let mut output = String::new();
	for outcome in outcomes {
		match outcome.status {
			pina_cli::tools::InstallStatus::Installed => {
				let _ = writeln!(
					output,
					"{} Installed {} v{} at {}",
					"✔".green(),
					outcome.tool,
					outcome.version,
					outcome.path.display(),
				);
			}
			pina_cli::tools::InstallStatus::AlreadyInstalled => {
				let _ = writeln!(
					output,
					"{} {} v{} is already installed at {}",
					"✔".green(),
					outcome.tool,
					outcome.version,
					outcome.path.display(),
				);
			}
		}
	}
	output
}

fn render_tool_statuses(statuses: &[pina_cli::tools::ToolStatus]) -> String {
	use std::fmt::Write as _;

	let mut output = String::new();
	let _ = writeln!(output, "Pina managed tools");
	for status in statuses {
		let managed = status.managed_path.as_ref().map_or_else(
			|| "unavailable".to_owned(),
			|path| path.display().to_string(),
		);
		let cache_state = if status.installed {
			"installed"
		} else {
			"not installed"
		};
		let _ = writeln!(
			output,
			"  {} (pinned v{}): {cache_state}",
			status.name, status.pinned_version
		);
		let _ = writeln!(output, "    managed cache: {managed}");
		match (&status.active_path, status.origin) {
			(Some(path), Some(origin)) => {
				let _ = writeln!(
					output,
					"    active:        {} ({})",
					path.display(),
					origin.label()
				);
				if origin == pina_cli::tools::ToolOrigin::Path {
					let _ = writeln!(
						output,
						"    note:          run `pina tools install {}` to install Pina's pinned \
						 version",
						status.name
					);
				}
			}
			_ => {
				let _ = writeln!(
					output,
					"    active:        missing (run `pina tools install {}`)",
					status.name
				);
			}
		}
	}
	output
}

/// Map the explain flags onto a transaction input.
///
/// A signature always needs an endpoint and defaults to localnet. A file needs
/// none; an explicit network or URL adds current-state checks.
fn explain_input(
	signature: Option<String>,
	transaction_file: Option<PathBuf>,
	network: Option<pina_cli::explain::Network>,
	rpc_url: Option<&str>,
) -> Result<pina_cli::explain::TransactionInput, pina_cli::explain::ExplainError> {
	use pina_cli::explain::Network;
	use pina_cli::explain::RpcEndpoint;
	use pina_cli::explain::TransactionInput;

	let endpoint = match (rpc_url, network) {
		(Some(url), _) => Some(RpcEndpoint::custom(url)?),
		(None, Some(network)) => Some(RpcEndpoint::network(network)),
		(None, None) => None,
	};

	Ok(match (signature, transaction_file) {
		(Some(signature), _) => {
			TransactionInput::Signature {
				signature,
				endpoint: endpoint.unwrap_or_else(|| RpcEndpoint::network(Network::Localnet)),
			}
		}
		(None, path) => {
			TransactionInput::File {
				// Clap's required `transaction` group guarantees a signature or a
				// file, and an empty path would fail to read rather than pass.
				path: path.unwrap_or_default(),
				endpoint,
			}
		}
	})
}

fn run_explain(project: PathBuf, input: pina_cli::explain::TransactionInput, json: bool) {
	let report = unwrap_or_exit(pina_cli::explain::explain(
		&pina_cli::explain::ExplainOptions { project, input },
	));

	if json {
		print_json(&report);
	} else {
		print!("{}", report.render_text());
	}
}

/// Print the auto-policy and rebind notices shared by `create` and `sync`.
fn print_migration_notices(output: &pina_cli::migrations::CreateMigrationsOutput) {
	if output.placeholder_program_id {
		println!(
			"{} The history is bound to the `pina init` placeholder program ID. Run `pina keys \
			 new`, then `pina migrations create` again to rebind it before the first deployment.",
			"⚠".yellow().bold()
		);
	}
	if let Some(previous) = &output.rebound_from_program_id {
		println!(
			"{} Rebound unpublished migration history from {previous} to the declared program ID",
			"✔".green(),
		);
	}
	if !output.auto.is_empty() {
		println!("Auto policy: {}", output.auto.join(", "));
	}
	if let Some(previous) = output.previous_version_type {
		println!(
			"{} Version type changed from {previous} to {}",
			"✔".green(),
			output.version_type
		);
	}
}

fn print_json(value: &impl serde::Serialize) {
	let json = unwrap_or_exit(serde_json::to_string_pretty(value));
	println!("{json}");
}

/// Layer CLI disambiguation flags over the persisted `[migrations.answers]`
/// table discovered with the project.
fn build_migration_answers(
	project_path: &Path,
	renames: &[String],
	removed: &[String],
	manual: &[String],
	no_interactive: bool,
) -> Result<pina_cli::migrations::MigrationAnswers, String> {
	let project =
		pina_cli::project::Project::discover(project_path).map_err(|error| error.to_string())?;
	pina_cli::migrations::MigrationAnswers::from_layers_with_manual(
		&project.migration_answers,
		renames,
		removed,
		manual,
		no_interactive,
	)
}

fn unwrap_or_exit<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
	match result {
		Ok(value) => value,
		Err(error) => {
			eprintln!(
				"{} {}",
				"Error".red().bold(),
				escaped_text(&error.to_string())
			);
			std::process::exit(1);
		}
	}
}

fn run_verify(command: VerifyCommands, solana_verify: Option<std::ffi::OsString>) {
	match command {
		VerifyCommands::Check {
			program_id,
			buffer,
			cluster,
			env,
			program,
			project,
			json,
		} => {
			let env_resolved = env
				.as_deref()
				.map(|name| resolve_cli_environment(&project, name));
			let cluster = resolve_cluster_or_env(cluster, env_resolved.as_ref());
			let program_id = if buffer.is_some() {
				None
			} else {
				program_id.or_else(|| {
					env_resolved
						.as_ref()
						.and_then(|(_, cfg)| cfg.program_id.clone())
				})
			};
			run_verify_check(
				solana_verify,
				program_id,
				buffer,
				&cluster,
				program,
				project,
				json,
			);
		}
		VerifyCommands::Record {
			project,
			env,
			program_id,
			cluster,
			build_record,
			authority,
			payer,
			priority_fee,
			non_canonical,
			compat,
			export,
			output,
			export_encoding,
			yes,
			allow_mainnet,
			json,
		} => {
			let env_resolved = env
				.as_deref()
				.map(|name| resolve_cli_environment(&project, name));
			let cluster = resolve_cluster_or_env(cluster, env_resolved.as_ref());
			let program_id = resolve_program_id_or_env(program_id, env_resolved.as_ref());
			let (authority, export) = match (
				authority,
				export,
				env_resolved
					.as_ref()
					.and_then(|(_, cfg)| cfg.upgrade_authority.clone()),
			) {
				(None, Some(export_val), Some(env_auth))
					if export_val.is_empty()
						&& env_auth.parse::<solana_address::Address>().is_ok() =>
				{
					(None, Some(env_auth))
				}
				(None, export_opt, Some(env_auth))
					if export_opt.as_deref().is_none_or(str::is_empty) =>
				{
					(
						Some(pina_cli::project::expand_user_path(&env_auth)),
						export_opt,
					)
				}
				(authority, export_opt, _) => (authority, export_opt),
			};
			if let Some(executable) = solana_verify {
				if let Err(msg) = validate_legacy_record_flags(
					payer.is_some(),
					priority_fee,
					non_canonical,
					compat.is_some(),
					json,
				) {
					eprintln!("{} {msg}", "Error".red().bold());
					std::process::exit(1);
				}
				let executor = pina_cli::verification::SystemVerifyExecutor::new(executable);
				run_verify_record(
					&executor,
					program_id,
					&cluster,
					build_record,
					authority,
					export,
					output,
					export_encoding,
					yes,
					allow_mainnet,
				);
			} else {
				let has_explicit_export = export.as_deref().is_some_and(|value| !value.is_empty());
				let payer = payer.or_else(|| {
					(!has_explicit_export)
						.then(|| {
							env_resolved.as_ref().and_then(|(_, cfg)| {
								cfg.payer
									.as_deref()
									.map(pina_cli::project::expand_user_path)
							})
						})
						.flatten()
				});
				run_verify_record_native(
					program_id,
					&cluster,
					build_record,
					authority,
					payer,
					priority_fee,
					non_canonical,
					compat.as_deref(),
					export,
					output,
					export_encoding,
					yes,
					allow_mainnet,
					json,
				);
			}
		}
		VerifyCommands::Submit {
			project,
			env,
			program_id,
			uploader,
			cluster,
			remote_url,
			json,
		} => {
			let env_resolved = env
				.as_deref()
				.map(|name| resolve_cli_environment(&project, name));
			let program_id = resolve_program_id_or_env(program_id, env_resolved.as_ref());
			let cluster = resolve_remote_cluster_or_env(cluster, env_resolved.as_ref());
			if let Some(executable) = solana_verify {
				if let Err(msg) = validate_legacy_remote_flags(&cluster, remote_url.is_some(), json)
				{
					eprintln!("{} {msg}", "Error".red().bold());
					std::process::exit(1);
				}
				let executor = pina_cli::verification::SystemVerifyExecutor::new(executable);
				let output =
					pina_cli::verification::submit_program(&executor, &program_id, &uploader)
						.unwrap_or_else(|error| exit_verify_error(error));
				write_process_output(&output, true);
			} else {
				run_verify_submit_native(
					&cluster,
					remote_url.as_deref(),
					&program_id,
					&uploader,
					json,
				);
			}
		}
		VerifyCommands::Status {
			project,
			env,
			program_id,
			cluster,
			remote_url,
			json,
		} => {
			let env_resolved = env
				.as_deref()
				.map(|name| resolve_cli_environment(&project, name));
			let program_id = resolve_program_id_or_env(program_id, env_resolved.as_ref());
			let cluster = resolve_remote_cluster_or_env(cluster, env_resolved.as_ref());
			if let Some(executable) = solana_verify {
				if let Err(msg) = validate_legacy_remote_flags(&cluster, remote_url.is_some(), json)
				{
					eprintln!("{} {msg}", "Error".red().bold());
					std::process::exit(1);
				}
				let executor = pina_cli::verification::SystemVerifyExecutor::new(executable);
				let output = pina_cli::verification::status_program(&executor, &program_id)
					.unwrap_or_else(|error| exit_verify_error(error));
				write_process_output(&output, true);
			} else {
				run_verify_status_native(&cluster, remote_url.as_deref(), &program_id, json);
			}
		}
		VerifyCommands::Schema {
			document,
			version,
			list,
		} => {
			run_verify_schema(document.as_deref(), version.as_deref(), list);
		}
		VerifyCommands::AuditBuild { project, json } => {
			run_verify_audit_build(&project, json);
		}
		VerifyCommands::Toolchains { catalog, json } => {
			run_verify_toolchains(catalog.as_deref(), json);
		}
		VerifyCommands::Program {
			program_id,
			buffer,
			cluster,
			mode,
			witness,
			attestation,
			toolchain_catalog,
			container_runtime,
			local_builder,
			emit_vsa,
			sign_vsa,
			json,
		} => {
			run_verify_program(
				program_id,
				buffer,
				&cluster,
				&mode,
				witness,
				attestation,
				toolchain_catalog,
				container_runtime,
				local_builder,
				emit_vsa,
				sign_vsa,
				json,
			);
		}
	}
}

#[allow(clippy::too_many_arguments)]
fn run_verify_program(
	program_id: Option<String>,
	buffer: Option<String>,
	cluster: &str,
	mode: &str,
	witness: Vec<String>,
	attestation: Option<PathBuf>,
	toolchain_catalog: Option<PathBuf>,
	container_runtime: Option<std::ffi::OsString>,
	local_builder: bool,
	emit_vsa: Option<PathBuf>,
	sign_vsa: Option<PathBuf>,
	json: bool,
) {
	let cluster = pina_cli::verification::Cluster::from_rpc_target(cluster)
		.unwrap_or_else(|error| exit_verify_error(error));
	let parsed_mode = pina_cli::verify_program::parse_verdict_mode(mode).unwrap_or_else(|error| {
		eprintln!("{} {error}", "Error".red().bold());
		std::process::exit(1);
	});
	let (target, is_buffer) = match buffer {
		Some(addr) => (addr, true),
		None => (program_id.unwrap_or_default(), false),
	};

	let mut options =
		pina_cli::verify_program::VerifyProgramOptions::new(target, is_buffer, cluster);
	options.mode = parsed_mode;
	options.witnesses = witness;
	options.attestation = attestation;
	options.toolchain_catalog = toolchain_catalog;
	options.container_runtime = container_runtime;
	options.local_builder = local_builder;
	options.emit_vsa = emit_vsa;
	options.sign_vsa = sign_vsa;

	let verdict = pina_cli::verify_program::verify_program(&options).unwrap_or_else(|error| {
		eprintln!("{} {error}", "Error".red().bold());
		std::process::exit(1);
	});
	let exit_code = pina_cli::verify_program::verdict_exit_code(&verdict);

	if json {
		let rendered = verdict.to_json_pretty().unwrap_or_default();
		println!("{rendered}");
	} else {
		print!(
			"{}",
			pina_cli::verify_program::render_trust_verdict_text(&verdict)
		);
	}

	if exit_code != 0 {
		std::process::exit(exit_code);
	}
}

#[allow(clippy::fn_params_excessive_bools)]
fn validate_legacy_record_flags(
	has_payer: bool,
	priority_fee: u64,
	non_canonical: bool,
	has_compat: bool,
	json: bool,
) -> Result<(), &'static str> {
	if has_payer || priority_fee != 0 || non_canonical || has_compat || json {
		return Err(
			"--payer, --priority-fee, --non-canonical, --compat, and --json require Pina's native \
			 verifier; omit --solana-verify",
		);
	}
	Ok(())
}

fn validate_legacy_remote_flags(
	cluster: &str,
	has_remote_url: bool,
	json: bool,
) -> Result<(), &'static str> {
	if !matches!(cluster, "mainnet" | "mainnet-beta") || has_remote_url || json {
		return Err(
			"--cluster (other than mainnet), --remote-url, and --json require Pina's native \
			 verifier; omit --solana-verify",
		);
	}
	Ok(())
}

#[allow(clippy::fn_params_excessive_bools, clippy::too_many_arguments)]
fn run_verify_record_native(
	program_id: String,
	cluster: &str,
	build_record: PathBuf,
	authority: Option<PathBuf>,
	payer: Option<PathBuf>,
	priority_fee: u64,
	non_canonical: bool,
	compat: Option<&str>,
	export: Option<String>,
	output: Option<PathBuf>,
	export_encoding: Option<ExportEncodingArg>,
	yes: bool,
	acknowledge_mainnet: bool,
	json: bool,
) {
	let cluster = pina_cli::verification::Cluster::from_rpc_target(cluster)
		.unwrap_or_else(|error| exit_verify_error(error));
	let backend = match compat {
		Some(raw) => {
			raw.parse::<pina_cli::verify_anchor::AnchorBackend>()
				.unwrap_or_else(|error| exit_anchor_error(&error))
		}
		None => pina_cli::verify_anchor::AnchorBackend::Pmp,
	};
	let export_encoding = match export_encoding.unwrap_or(ExportEncodingArg::Base64) {
		ExportEncodingArg::Base64 => pina_cli::verification::ExportEncoding::Base64,
		ExportEncodingArg::Base58 => pina_cli::verification::ExportEncoding::Base58,
	};
	let mut options =
		pina_cli::verify_anchor::NativeRecordOptions::new(program_id, cluster, build_record);
	options.authority = authority;
	options.payer = payer;
	options.export_authority = export;
	options.export_output = output;
	options.export_encoding = export_encoding;
	options.priority_fee = priority_fee;
	options.non_canonical = non_canonical;
	options.backend = backend;
	options.confirmed = yes;
	options.mainnet_acknowledged = acknowledge_mainnet;
	let mut input = std::io::stdin().lock();
	let mut diagnostics = std::io::stderr().lock();
	let plan = prepare_and_confirm_native_record(
		&options,
		std::io::stdin().is_terminal(),
		&mut input,
		&mut diagnostics,
	)
	.unwrap_or_else(|error| exit_anchor_error(&error));
	drop(input);
	drop(diagnostics);

	let outcome = pina_cli::verify_anchor::execute_native_record(&plan)
		.unwrap_or_else(|error| exit_anchor_error(&error));
	if json {
		let encoded = serde_json::to_string_pretty(&outcome).unwrap_or_default();
		println!("{encoded}");
		return;
	}
	print!(
		"{}",
		pina_cli::verify_anchor::render_native_record_text(&outcome)
	);
}

fn prepare_and_confirm_native_record(
	options: &pina_cli::verify_anchor::NativeRecordOptions,
	is_terminal: bool,
	input: &mut impl std::io::BufRead,
	diagnostics: &mut impl Write,
) -> Result<pina_cli::verify_anchor::NativeRecordPlan, pina_cli::verify_anchor::AnchorError> {
	let is_export = options.export_authority.is_some();
	if !options.confirmed && !is_export && !is_terminal {
		return Err(pina_cli::verify_anchor::AnchorError::Verify(
			pina_cli::verification::VerifyError::ConfirmationRequired,
		));
	}

	let mut plan = pina_cli::verify_anchor::prepare_native_record(options)?;
	if options.confirmed || is_export {
		return Ok(plan);
	}

	let _ = write!(diagnostics, "{}", plan.render_plan_text());
	let _ = write!(
		diagnostics,
		"Type `record` to submit the on-chain verification transaction: "
	);
	let _ = diagnostics.flush();
	let mut line = String::new();
	if input.read_line(&mut line).is_err() || line.trim() != "record" {
		return Err(pina_cli::verify_anchor::AnchorError::Verify(
			pina_cli::verification::VerifyError::ConfirmationRequired,
		));
	}
	plan.confirm();
	Ok(plan)
}

fn run_verify_submit_native(
	cluster: &str,
	remote_url: Option<&str>,
	program_id: &str,
	uploader: &str,
	json: bool,
) {
	let cluster = cluster
		.parse::<pina_cli::verification::Cluster>()
		.unwrap_or_else(|error| exit_verify_error(error));
	let resp = pina_cli::verify_anchor::submit_remote_verification(
		&cluster, remote_url, program_id, uploader,
	)
	.unwrap_or_else(|error| exit_anchor_error(&error));
	if json {
		let encoded = serde_json::to_string_pretty(&resp).unwrap_or_default();
		println!("{encoded}");
		return;
	}
	print!(
		"{}",
		pina_cli::verify_anchor::render_remote_submit_text(&resp)
	);
}

fn run_verify_status_native(cluster: &str, remote_url: Option<&str>, program_id: &str, json: bool) {
	let cluster = cluster
		.parse::<pina_cli::verification::Cluster>()
		.unwrap_or_else(|error| exit_verify_error(error));
	let resp =
		pina_cli::verify_anchor::fetch_remote_verification_status(&cluster, remote_url, program_id)
			.unwrap_or_else(|error| exit_anchor_error(&error));
	if json {
		let encoded = serde_json::to_string_pretty(&resp).unwrap_or_default();
		println!("{encoded}");
		return;
	}
	print!(
		"{}",
		pina_cli::verify_anchor::render_remote_status_text(&resp)
	);
}

fn exit_anchor_error(error: &pina_cli::verify_anchor::AnchorError) -> ! {
	eprintln!(
		"{} {}",
		"Error".red().bold(),
		escaped_text(&error.to_string())
	);
	std::process::exit(error.exit_code());
}

#[inline(never)]
pub(crate) fn run_verify_toolchains(catalog: Option<&Path>, json: bool) {
	let loaded =
		pina_cli::verify_toolchains::load_toolchain_catalog(catalog).unwrap_or_else(|error| {
			eprintln!("{} {error}", "Error".red().bold());
			std::process::exit(1);
		});

	if json {
		let encoded = serde_json::to_string_pretty(&loaded).unwrap_or_default();
		println!("{encoded}");
		return;
	}

	print!(
		"{}",
		pina_cli::verify_toolchains::render_toolchain_catalog_text(&loaded)
	);
}

#[inline(never)]
pub(crate) fn run_verify_schema(document: Option<&str>, version: Option<&str>, list: bool) {
	if list {
		print!("{}", pina_cli::verify_schema::render_schema_list());
		return;
	}

	let name = document.unwrap_or_default();
	let schema =
		pina_cli::verify_schema::render_verify_schema(name, version).unwrap_or_else(|error| {
			eprintln!("{} {error}", "Error".red().bold());
			std::process::exit(1);
		});
	print!("{schema}");
}

fn run_verify_audit_build(project: &Path, json: bool) {
	let report = pina_cli::verify_audit::audit_build_surface(project).unwrap_or_else(|error| {
		eprintln!("{} {error}", "Error".red().bold());
		std::process::exit(1);
	});

	if json {
		let encoded = report.to_json_pretty().unwrap_or_default();
		println!("{encoded}");
		return;
	}

	print!(
		"{}",
		pina_cli::verify_audit::render_audit_report_text(&report)
	);
}

#[allow(clippy::too_many_arguments)]
fn run_verify_check(
	solana_verify: Option<std::ffi::OsString>,
	program_id: Option<String>,
	buffer: Option<String>,
	cluster: &str,
	program: Option<PathBuf>,
	project: PathBuf,
	json: bool,
) {
	if let Some(executable) = solana_verify {
		let cluster = cluster
			.parse::<pina_cli::verification::Cluster>()
			.unwrap_or_else(|error| exit_verify_error(error));
		if buffer.is_some() || json {
			eprintln!(
				"{} --buffer and --json require Pina's native verifier; omit --solana-verify",
				"Error".red().bold()
			);
			std::process::exit(1);
		}

		let executor = pina_cli::verification::SystemVerifyExecutor::new(executable);
		let program_id = program_id.unwrap_or_default();
		let result = pina_cli::verification::check_program(
			&executor,
			&pina_cli::verification::CheckOptions {
				program_id,
				cluster,
				program,
				project_dir: project,
			},
		)
		.unwrap_or_else(|error| exit_verify_error(error));

		match result {
			pina_cli::verification::CheckResult::Match { hash } => {
				println!("{} Program executable matches", "✔".green());
				println!("  Hash {hash}");
			}
			pina_cli::verification::CheckResult::Mismatch { local, deployed } => {
				eprintln!("{} Program executables differ", "Error".red().bold());
				eprintln!("  Local    {local}");
				eprintln!("  Deployed {deployed}");
				std::process::exit(2);
			}
		}

		return;
	}

	let cluster = pina_cli::verification::Cluster::from_rpc_target(cluster)
		.unwrap_or_else(|error| exit_verify_error(error));

	let (target_address, is_buffer) = if let Some(address) = buffer {
		(address, true)
	} else {
		(program_id.unwrap_or_default(), false)
	};
	let report =
		pina_cli::verification::check_program_native(&pina_cli::verification::NativeCheckOptions {
			target_address,
			is_buffer,
			cluster,
			program,
			project_dir: project,
		})
		.unwrap_or_else(|error| {
			eprintln!("{} {error}", "Error".red().bold());
			std::process::exit(error.exit_code());
		});

	let rendered = format_native_check_report(&report, json);

	if json || report.matched {
		print!("{rendered}");
	} else {
		eprint!("{rendered}");
	}

	if !report.matched {
		std::process::exit(2);
	}
}

fn format_native_check_report(
	report: &pina_cli::verification::NativeCheckReport,
	json: bool,
) -> String {
	use std::fmt::Write as _;

	if json {
		let mut encoded = serde_json::to_string_pretty(report).unwrap_or_default();
		encoded.push('\n');
		return encoded;
	}

	let subject = if report.is_buffer {
		"Buffer"
	} else {
		"Program"
	};
	let mut out = String::new();

	if report.matched {
		let _ = writeln!(out, "{} {subject} executable matches", "✔".green());
	} else {
		let _ = writeln!(out, "{} {subject} executables differ", "Error".red().bold());
	}

	let _ = writeln!(out, "  Target    {}", report.target);
	let _ = writeln!(out, "  Cluster   {}", report.cluster);
	let _ = writeln!(out, "  Loader    {}", report.loader);

	if let Some(programdata) = &report.programdata_address {
		let _ = writeln!(out, "  Data      {programdata}");
	}
	if let Some(slot) = report.deployed_slot {
		let _ = writeln!(out, "  Slot      {slot}");
	}

	match (&report.upgrade_authority, report.mutable) {
		(Some(authority), _) => {
			let _ = writeln!(out, "  Authority {authority}");
		}
		(None, false) => {
			let _ = writeln!(out, "  Authority immutable");
		}
		(None, true) => {
			let _ = writeln!(out, "  Authority none");
		}
	}

	let _ = writeln!(out, "  SBPF      v{}", report.deployed_elf.sbpf_version);

	if report.matched {
		let _ = writeln!(out, "  Hash      {}", report.deployed_hash);
	} else {
		let _ = writeln!(out, "  Local     {}", report.local_hash);
		let _ = writeln!(out, "  Deployed  {}", report.deployed_hash);
	}

	out
}

#[allow(clippy::too_many_arguments)]
fn run_verify_record(
	executor: &pina_cli::verification::SystemVerifyExecutor,
	program_id: String,
	cluster: &str,
	build_record: PathBuf,
	authority: Option<PathBuf>,
	export: Option<String>,
	output: Option<PathBuf>,
	export_encoding: Option<ExportEncodingArg>,
	yes: bool,
	acknowledge_mainnet: bool,
) {
	let cluster = cluster
		.parse::<pina_cli::verification::Cluster>()
		.unwrap_or_else(|error| exit_verify_error(error));
	let is_export = export.is_some();
	let export_encoding = match export_encoding.unwrap_or(ExportEncodingArg::Base58) {
		ExportEncodingArg::Base64 => pina_cli::verification::ExportEncoding::Base64,
		ExportEncodingArg::Base58 => pina_cli::verification::ExportEncoding::Base58,
	};
	let options = pina_cli::verification::RecordOptions {
		program_id,
		cluster,
		build_record,
		authority,
		export_authority: export,
		export_output: output.clone(),
		export_encoding,
		confirmed: is_export || yes,
		mainnet_acknowledged: acknowledge_mainnet,
	};

	let mut input = std::io::stdin().lock();
	let mut diagnostics = std::io::stderr().lock();
	let plan = prepare_and_confirm_record(
		&options,
		std::io::stdin().is_terminal(),
		&mut input,
		&mut diagnostics,
	)
	.unwrap_or_else(|error| exit_verify_error(error));
	drop(input);
	drop(diagnostics);

	let result = pina_cli::verification::execute_record(executor, &plan)
		.unwrap_or_else(|error| exit_verify_error(error));

	if is_export {
		let _ = std::io::stderr().lock().write_all(&result.stdout);
		write_process_output(&result, false);
		if let Some(path) = output {
			println!(
				"{} Exported verification transaction to {}",
				"✔".green(),
				escaped_path(&path)
			);
		}
	} else {
		write_process_output(&result, true);
	}
}

fn prepare_and_confirm_record(
	options: &pina_cli::verification::RecordOptions,
	is_terminal: bool,
	input: &mut impl std::io::BufRead,
	diagnostics: &mut impl Write,
) -> Result<pina_cli::verification::RecordPlan, pina_cli::verification::VerifyError> {
	if !options.confirmed && !is_terminal {
		return Err(pina_cli::verification::VerifyError::ConfirmationRequired);
	}

	let mut plan = pina_cli::verification::prepare_record(options)?;

	if !options.confirmed {
		let review = plan.review();
		let _ = writeln!(diagnostics, "Verification record plan:");
		let _ = writeln!(
			diagnostics,
			"  Build record {}",
			escaped_path(&review.build_record)
		);
		let _ = writeln!(diagnostics, "  Program      {}", review.program_id);
		let _ = writeln!(diagnostics, "  Cluster      {}", review.cluster);
		let _ = writeln!(diagnostics, "  Repository   {}", review.repository);
		let _ = writeln!(diagnostics, "  Revision     {}", review.revision);
		let _ = writeln!(
			diagnostics,
			"  Mount        {}",
			escaped_text(&review.mount_path)
		);
		let _ = writeln!(
			diagnostics,
			"  Workspace    {}",
			escaped_text(&review.workspace_path)
		);
		let _ = writeln!(diagnostics, "  Library      {}", review.library_name);
		let features = display_features(&review.features);
		let _ = writeln!(diagnostics, "  Features     {features}");
		let _ = writeln!(
			diagnostics,
			"  Defaults     {}",
			if review.default_features {
				"enabled"
			} else {
				"disabled"
			}
		);
		let _ = writeln!(diagnostics, "  Hash         {}", review.executable_hash);
		let _ = writeln!(diagnostics, "  Authority    {}", review.authority);
		let _ = writeln!(
			diagnostics,
			"  Keypair      {}",
			escaped_path(&review.authority_path)
		);
		let _ = write!(diagnostics, "Type `record` to submit this transaction: ");
		let _ = diagnostics.flush();
		let mut answer = String::new();

		if !input
			.read_line(&mut answer)
			.is_ok_and(|_| answer.trim() == "record")
		{
			return Err(pina_cli::verification::VerifyError::ConfirmationRequired);
		}
		plan.confirm();
	}

	Ok(plan)
}

#[allow(clippy::unnecessary_debug_formatting)]
fn escaped_path(path: &Path) -> String {
	format!("{path:?}")
}

fn escaped_text(value: &str) -> String {
	value.chars().flat_map(char::escape_default).collect()
}

fn display_features(features: &[String]) -> String {
	if features.is_empty() {
		"(none)".to_owned()
	} else {
		features.join(",")
	}
}

fn write_process_output(output: &pina_cli::verification::ProcessOutput, include_stdout: bool) {
	if include_stdout {
		let _ = std::io::stdout().lock().write_all(&output.stdout);
	}

	let _ = std::io::stderr().lock().write_all(&output.stderr);
}

#[allow(clippy::needless_pass_by_value)]
fn exit_verify_error(error: pina_cli::verification::VerifyError) -> ! {
	eprintln!("{} {}", "Error".red().bold(), error);
	std::process::exit(error.exit_code());
}

/// Maps the build flags onto the release profile the SBF build uses.
fn size_profile(
	no_lto: bool,
	no_size_profile: bool,
	overflow_checks: bool,
) -> pina_cli::build::SizeProfile {
	use pina_cli::build::SizeProfile;

	if no_size_profile {
		return SizeProfile::None;
	}
	if no_lto {
		return SizeProfile::ProductionWithoutLto;
	}
	if overflow_checks {
		return SizeProfile::ProductionWithOverflowChecks;
	}

	SizeProfile::Production
}

#[allow(clippy::too_many_arguments, clippy::fn_params_excessive_bools)]
fn resolve_build_options(
	project_dir: PathBuf,
	features: Vec<String>,
	no_default_features: bool,
	cli_profile: Option<crate::cli::BuildProfileArg>,
	cli_outlined_spines: bool,
	cli_stack_limit: Option<u64>,
	allow_stack_overflow: bool,
	no_lto: bool,
	no_size_profile: bool,
	overflow_checks: bool,
	build_cfg: &pina_cli::project::BuildConfig,
) -> pina_cli::build::BuildOptions {
	use pina_cli::build::SizeProfile;

	use crate::cli::BuildProfileArg;

	let resolved_profile = if no_size_profile {
		SizeProfile::None
	} else if let Some(explicit) = cli_profile {
		match explicit {
			BuildProfileArg::Compact => SizeProfile::Compact,
			BuildProfileArg::None => SizeProfile::None,
			BuildProfileArg::Production => size_profile(no_lto, false, overflow_checks),
		}
	} else {
		match build_cfg.profile.as_deref() {
			Some("compact") => SizeProfile::Compact,
			Some("none") => SizeProfile::None,
			_ => size_profile(no_lto, false, overflow_checks),
		}
	};

	pina_cli::build::BuildOptions {
		project_dir,
		features,
		no_default_features,
		size_profile: resolved_profile,
		no_lto,
		overflow_checks,
		outlined_spines: cli_outlined_spines || build_cfg.outlined_spines,
		stack_limit: cli_stack_limit
			.or(build_cfg.max_stack_bytes)
			.unwrap_or(pina_profile::DEFAULT_SBF_STACK_LIMIT),
		allow_stack_overflow,
	}
}

fn run_native_verified_build(
	options: &pina_cli::build::BuildOptions,
	native_verify: &pina_cli::verify_builder::NativeVerifyBuildOptions,
) {
	let verified = match pina_cli::build::build_project_verified_native(options, native_verify) {
		Ok(verified) => verified,
		Err(error) => {
			eprintln!("{} {}", "Error".red().bold(), error);
			std::process::exit(1);
		}
	};
	println!("{} Built {}", "✔".green(), verified.build.package_name);
	println!("  SBF  {}", verified.build.sbf_artifact.display());
	println!("  IDL  {}", verified.build.idl.display());
	println!("  Verified SBF {}", verified.verifiable_artifact.display());
	println!(
		"  Build record {}",
		verified.verification_manifest.display()
	);
}

fn run_build(
	options: &pina_cli::build::BuildOptions,
	verify: bool,
	solana_verify: std::ffi::OsString,
) {
	let output = if verify {
		pina_cli::build::build_project_verified_with_options(
			options,
			&pina_cli::build::VerifyBuildOptions {
				executable: solana_verify,
				stack_limit: Some(options.stack_limit),
				allow_stack_overflow: options.allow_stack_overflow,
			},
		)
		.map(|verified| {
			(
				verified.build,
				Some((verified.verifiable_artifact, verified.verification_manifest)),
			)
		})
	} else {
		pina_cli::build::build_project_with_options(options).map(|build| (build, None))
	};
	let (output, verification_manifest) = match output {
		Ok(output) => output,
		Err(error) => {
			eprintln!("{} {}", "Error".red().bold(), error);
			std::process::exit(1);
		}
	};
	println!("{} Built {}", "✔".green(), output.package_name);
	println!("  SBF  {}", output.sbf_artifact.display());
	println!("  IDL  {}", output.idl.display());
	if let Some((artifact, manifest)) = verification_manifest {
		println!("  Verified SBF {}", artifact.display());
		println!("  Build record {}", manifest.display());
	}
}

fn run_generate(
	project: PathBuf,
	clients: Vec<ClientArg>,
	output: Option<PathBuf>,
	mode: Option<pina_cli::GenerationMode>,
	no_scaffold: bool,
	npx: String,
) {
	let clients = clients
		.into_iter()
		.map(|client| {
			match client {
				ClientArg::Cpi => pina_cli::project::ClientLanguage::Cpi,
				ClientArg::Rust => pina_cli::project::ClientLanguage::Rust,
				ClientArg::RustKit => pina_cli::project::ClientLanguage::RustKit,
				ClientArg::Typescript => pina_cli::project::ClientLanguage::Typescript,
				ClientArg::Dart => pina_cli::project::ClientLanguage::Dart,
				ClientArg::CliRust => pina_cli::project::ClientLanguage::CliRust,
				ClientArg::CliTs => pina_cli::project::ClientLanguage::CliTs,
				ClientArg::CliDart => pina_cli::project::ClientLanguage::CliDart,
			}
		})
		.collect();
	let options = pina_cli::ProjectGenerateOptions {
		project_dir: project,
		clients,
		output,
		mode,
		scaffold: no_scaffold.then_some(false),
		npx,
	};
	let generated = match pina_cli::generate_project_clients(&options) {
		Ok(generated) => generated,
		Err(error) => {
			eprintln!("{} {}", "Error".red().bold(), error);
			std::process::exit(1);
		}
	};
	let clients = generated
		.clients
		.iter()
		.map(|client| client.as_str())
		.collect::<Vec<_>>()
		.join(", ");

	println!(
		"{} Generated {} client(s) for {}: {}",
		"✔".green(),
		generated.clients.len(),
		generated.package_name,
		clients
	);
	println!("  IDL     {}", generated.idl.display());
	println!("  Clients {}", generated.clients_dir.display());
	for target in &generated.targets {
		println!(
			"  {:<7} {} ({})",
			target.language.as_str(),
			target.path.display(),
			target.mode.as_str()
		);
	}
}

#[allow(clippy::too_many_arguments)]
fn run_cpi(
	idl: Option<&Path>,
	stdin: bool,
	output: &Path,
	mode: pina_cli::GenerationMode,
	no_scaffold: bool,
	npx: &str,
	skip_unsupported_instructions: bool,
) {
	let result = if stdin {
		pina_cli::generate_cpi_crate_from_reader_with_config(
			std::io::stdin().lock(),
			output,
			mode,
			!no_scaffold,
			skip_unsupported_instructions,
		)
	} else {
		let idl = idl.unwrap_or_else(|| unreachable!("clap requires --idl or --stdin"));
		pina_cli::generate_cpi_crate(&pina_cli::CpiGenerateOptions {
			idl: idl.to_path_buf(),
			output: output.to_path_buf(),
			mode,
			scaffold: !no_scaffold,
			npx: npx.to_string(),
			skip_unsupported_instructions,
		})
	};

	unwrap_or_exit(result);
	println!(
		"{} Generated CPI crate at {}",
		"✔".green(),
		output.display()
	);
}

fn run_test(project: PathBuf, unit: bool, compatibility: bool, filter: Option<String>) {
	let options = pina_cli::workflow::TestOptions {
		project,
		unit,
		compatibility,
		filter,
	};

	if let Err(error) = pina_cli::workflow::test_project(&options) {
		eprintln!("{} {}", "Error".red().bold(), error);
		std::process::exit(error.exit_code());
	}
}

fn run_record_compute_units(project: &Path, compatibility: bool) {
	let recording = match pina_cli::workflow::record_compute_units(project, compatibility) {
		Ok(recording) => recording,
		Err(error) => {
			eprintln!("{} {}", "Error".red().bold(), error);
			std::process::exit(error.exit_code());
		}
	};

	println!(
		"{} Recorded compute units for {} instruction(s) in {}",
		"✔".green(),
		recording.measured.len(),
		recording.path.display(),
	);

	if !recording.unmeasured.is_empty() {
		eprintln!(
			"{} no successful Surfpool test sent {}; generated clients keep the runtime default \
			 limit for them. Exercise them through `ProgramTest::send` to record a budget.",
			"warning:".yellow().bold(),
			backticked(&recording.unmeasured),
		);
	}

	if !recording.unmatched.is_empty() {
		eprintln!(
			"{} {} recorded instruction data prefix(es) match no instruction discriminator: {}",
			"warning:".yellow().bold(),
			recording.unmatched.len(),
			backticked(&recording.unmatched),
		);
	}

	if recording.failed_samples > 0 {
		println!(
			"Skipped {} sample(s) from transactions that failed; only successful runs set a budget.",
			recording.failed_samples,
		);
	}

	println!("Run `pina generate` to give the clients the new limits.");
}

/// Join names as a comma-separated list of code spans.
fn backticked(names: &[String]) -> String {
	names
		.iter()
		.map(|name| format!("`{name}`"))
		.collect::<Vec<_>>()
		.join(", ")
}

fn run_dev(
	project: PathBuf,
	network: Option<SurfpoolCluster>,
	rpc_url: Option<String>,
	accept_runbook_changes: bool,
) {
	let network = match (network, rpc_url) {
		(_, Some(rpc_url)) => pina_cli::workflow::SurfpoolNetwork::RpcUrl(rpc_url),
		(Some(network), None) => {
			pina_cli::workflow::SurfpoolNetwork::Cluster(network.as_str().to_owned())
		}
		(None, None) => pina_cli::workflow::SurfpoolNetwork::Offline,
	};
	let options = pina_cli::workflow::DevOptions {
		project,
		network,
		accept_runbook_changes,
	};

	if let Err(error) = pina_cli::workflow::dev_project(&options) {
		eprintln!("{} {}", "Error".red().bold(), error);
		std::process::exit(error.exit_code());
	}
}

/// Rehearse an upgrade. Progress goes to stderr so `--json` stdout stays a
/// single document. Exit status: 0 clean, 2 behaviour changed, 1 operational.
fn run_rehearse(options: &pina_cli::rehearse::RehearseOptions, json: bool, allow_changes: bool) {
	let report = match pina_cli::rehearse::rehearse(options, &mut std::io::stderr()) {
		Ok(report) => report,
		Err(error) => {
			eprintln!("{} {}", "Error".red().bold(), error);
			std::process::exit(1);
		}
	};

	finish_rehearse_report(&report, json, allow_changes);
}

fn finish_rehearse_report(
	report: &pina_cli::rehearse::RehearsalReport,
	json: bool,
	allow_changes: bool,
) {
	if json {
		println!("{}", unwrap_or_exit(report.to_json_pretty()));
	} else {
		print!("{}", report.render_text());
	}

	let code = report.exit_code(allow_changes);

	if code != 0 {
		std::process::exit(code);
	}
}

/// The `--rehearse` options of `pina deploy`.
#[derive(Clone, Copy)]
struct DeployRehearsal {
	limit: usize,
	allow_changes: bool,
}

#[allow(clippy::fn_params_excessive_bools, clippy::too_many_arguments)]
fn run_deploy(
	project: PathBuf,
	program: Option<PathBuf>,
	build: bool,
	verify: bool,
	program_address: pina_cli::deploy::ProgramAddress,
	upgrade_authority: pina_cli::deploy::UpgradeAuthority,
	buffer_only: bool,
	immutable: bool,
	payer: PathBuf,
	cluster: &str,
	dry_run: bool,
	json: bool,
	yes: bool,
	allow_mainnet: bool,
	record_publication: bool,
	freeze_migrations: bool,
	environment: Option<String>,
	remote_command: Option<String>,
	rehearsal: Option<DeployRehearsal>,
) {
	let target = pina_cli::deploy::DeploymentTarget::from_cluster_arg(cluster);
	let request = pina_cli::deploy::DeploymentRequest {
		project,
		remote_command,
		program,
		program_address,
		upgrade_authority,
		payer,
		target,
		buffer_only,
		immutable,
	};
	let mut runner = pina_cli::deploy::SystemCommandRunner;
	if let Err(error) = pina_cli::deploy::validate_deployment_target(&request.target) {
		eprintln!("{} {}", "Error".red().bold(), error);
		std::process::exit(1);
	}

	if build {
		let exit_build_error = |error: &dyn std::fmt::Display| -> ! {
			eprintln!("{} {}", "Error".red().bold(), error);
			std::process::exit(1);
		};
		if verify {
			let build_opts =
				pina_cli::build::BuildOptions::from_project_path(request.project.clone());
			let _ = pina_cli::build::build_project_verified_native(
				&build_opts,
				&pina_cli::verify_builder::NativeVerifyBuildOptions::default(),
			)
			.unwrap_or_else(|error| exit_build_error(&error));
		} else {
			pina_cli::deploy::build_deployment_program(&request.project)
				.unwrap_or_else(|error| exit_build_error(&error));
		}
	}

	let plan = match pina_cli::deploy::prepare_deployment(&request) {
		Ok(plan) => plan,
		Err(error) => {
			eprintln!("{} {}", "Error".red().bold(), error);
			std::process::exit(1);
		}
	};

	if !json {
		print!("{}", plan.render_text());
	}

	// The rehearsal runs after planning and before approval. Progress goes to
	// stderr so `--json` stdout stays one document.
	let report = rehearsal.map(|options| {
		pina_cli::deploy::rehearse_deployment(&plan, options.limit, &mut std::io::stderr())
			.unwrap_or_else(|error| {
				eprintln!("{} {}", "Error".red().bold(), error);
				std::process::exit(error.exit_code());
			})
	});

	if json {
		let output = match &report {
			Some(rehearsal) => {
				pina_cli::deploy::RehearsedDeploymentPlan {
					plan: &plan,
					rehearsal,
				}
				.to_json_pretty()
			}
			None => plan.to_json_pretty(),
		};
		#[rustfmt::skip]
		let output = output.unwrap_or_else(|error| panic!("deployment plans contain only JSON-compatible values: {error}"));
		println!("{output}");
	} else if let Some(report) = &report {
		println!();
		print!("{}", report.render_deploy_text());
	}

	if let (Some(report), Some(options)) = (&report, rehearsal) {
		let code = report.exit_code(options.allow_changes);

		if code != 0 {
			let reason = if code == 2 {
				"the rehearsal found behaviour changes; review them, then pass \
				 --allow-rehearsal-changes to deploy anyway"
			} else {
				"the rehearsal compared no transaction, so the upgrade is unverified; rehearse \
				 more traffic with --rehearse-limit, or deploy without --rehearse"
			};
			eprintln!(
				"{} Deployment stopped before anything was sent: {reason}",
				"Error".red().bold()
			);
			std::process::exit(code);
		}
	}

	if dry_run {
		return;
	}
	let mut confirmer = StdinDeploymentConfirmer;
	let approved =
		match pina_cli::deploy::approve_deployment(&plan, yes, allow_mainnet, &mut confirmer) {
			Ok(approved) => approved,
			Err(error) => {
				eprintln!("{} {}", "Error".red().bold(), error);
				std::process::exit(1);
			}
		};
	unwrap_or_exit(plan.verify_inputs_unchanged());
	// The rehearsal and confirmation can take minutes, so a loopback endpoint
	// answers again before anything is reserved or sent.
	unwrap_or_exit(plan.verify_target_unchanged());

	let pending_publication = if plan.is_local() && !record_publication {
		None
	} else {
		let pub_options = pina_cli::migrations::PublicationOptions {
			freezes: freeze_migrations,
			buffer_address: None,
			environment,
		};
		match pina_cli::migrations::begin_publication_attempt_with_options(
			Path::new(plan.project_root()),
			plan.cluster(),
			plan.rpc_url(),
			plan.program_id(),
			Path::new(plan.program()),
			plan.program_digest(),
			&pub_options,
		) {
			Ok(pending) => pending,
			Err(error) => {
				eprintln!(
					"{} Could not reserve migration publication: {}",
					"Error".red().bold(),
					error
				);
				std::process::exit(1);
			}
		}
	};

	if let Err(error) = approved.execute(&mut runner) {
		let discarded = match &pending_publication {
			Some(attempt) if attempt.fresh && error.is_unsent() => {
				pina_cli::migrations::discard_unsent_publication(
					Path::new(plan.project_root()),
					&attempt.pending,
				)
				.unwrap_or(false)
			}
			_ => false,
		};
		if discarded {
			eprintln!(
				"{} The deployment never started, so the pending migration publication was \
				 discarded and draft versions stay editable.",
				"Note".cyan().bold()
			);
		} else if pending_publication.is_some() {
			eprintln!(
				"{} The recoverable pending publication was retained; rerun this exact deployment \
				 to reconcile whether it became live.",
				"Warning".yellow().bold()
			);
		}
		eprintln!("{} {}", "Error".red().bold(), error);
		std::process::exit(1);
	}

	if pending_publication.is_some() {
		if plan.buffer_only() {
			eprintln!(
				"{} Pending migration publication recorded for staged buffer. For release-managed \
				 environments, run `pina release finalize --env <ENV> --bundle <BUNDLE>` (adding \
				 `--allow-mainnet` for mainnet or custom remote targets) once the upgrade executes \
				 on-chain; for standalone deployments without a release bundle, verify the live \
				 upgrade on-chain (e.g. `pina verify check`), inspect with `pina migrations \
				 reconcile`, and clear with `pina migrations reconcile --abandon` if abandoning the \
				 pending record.",
				"Note".cyan().bold()
			);
		} else {
			if let Err(error) = plan.verify_inputs_unchanged() {
				eprintln!(
					"{} Deployment succeeded, but its inputs changed before migration publication \
					 could be recorded: {}",
					"Error".red().bold(),
					error
				);
				std::process::exit(1);
			}
			unwrap_or_exit(plan.verify_publication());
			unwrap_or_exit(
				pina_cli::migrations::record_publication(
					Path::new(plan.project_root()),
					plan.cluster(),
					plan.rpc_url(),
					plan.program_id(),
					Path::new(plan.program()),
					plan.program_digest(),
				)
				.map_err(publication_record_error),
			);
		}
	}

	println!("{} Deployment complete", "✔".green());
}

fn publication_record_error(error: impl std::fmt::Display) -> String {
	format!("Deployment succeeded, but migration publication could not be recorded: {error}")
}

struct StdinDeploymentConfirmer;

impl pina_cli::deploy::DeploymentConfirmer for StdinDeploymentConfirmer {
	fn confirm(&mut self, prompt: &str) -> std::io::Result<bool> {
		let stdin = std::io::stdin();
		let stderr = std::io::stderr();
		let is_terminal = stdin.is_terminal();
		pina_cli::deploy::read_deployment_confirmation(
			prompt,
			is_terminal,
			&mut stdin.lock(),
			&mut stderr.lock(),
		)
	}
}

fn resolve_cli_environment(
	project: &Path,
	env_name: &str,
) -> (String, pina_cli::project::EnvironmentConfig) {
	let discovered = unwrap_or_exit(pina_cli::project::Project::discover(project));
	unwrap_or_exit(discovered.resolve_environment(Some(env_name)))
}

fn resolve_cluster_or_env(
	cluster: Option<String>,
	env_resolved: Option<&(String, pina_cli::project::EnvironmentConfig)>,
) -> String {
	if let Some(explicit) = cluster {
		explicit
	} else {
		let (name, cfg) = env_resolved.expect("clap requires --cluster or --env");
		unwrap_or_exit(cfg.resolve_cluster_target(name))
	}
}

fn resolve_program_id_or_env(
	program_id: Option<String>,
	env_resolved: Option<&(String, pina_cli::project::EnvironmentConfig)>,
) -> String {
	unwrap_or_exit(
		program_id
			.or_else(|| {
				env_resolved
					.as_ref()
					.and_then(|(_, cfg)| cfg.program_id.clone())
			})
			.ok_or("`--program-id` (or `program_id` under `[environments]`) is required"),
	)
}

fn resolve_remote_cluster_or_env(
	cluster: Option<String>,
	env_resolved: Option<&(String, pina_cli::project::EnvironmentConfig)>,
) -> String {
	if let Some(explicit) = cluster {
		return explicit;
	}
	if let Some((env_name, cfg)) = env_resolved {
		return unwrap_or_exit(cfg.cluster.clone().ok_or_else(|| {
			format!(
				"`[environments.{env_name}]` does not set a named `cluster`; pass `--cluster` \
				 explicitly for remote verifier queries"
			)
		}));
	}
	"mainnet".to_owned()
}

fn resolve_rehearse_network(
	project: &Path,
	env: Option<&str>,
	network: Option<SurfpoolCluster>,
	rpc_url: Option<String>,
) -> Result<pina_cli::rehearse::RehearseNetwork, String> {
	if let Some(env_name) = env {
		let discovered =
			pina_cli::project::Project::discover(project).map_err(|error| error.to_string())?;
		let (name, env_cfg) = discovered
			.resolve_environment(Some(env_name))
			.map_err(|error| error.to_string())?;
		if network.is_none() && rpc_url.is_none() {
			let target = env_cfg
				.resolve_cluster_target(&name)
				.map_err(|error| error.to_string())?;
			return Ok(match target.as_str() {
				"mainnet" | "mainnet-beta" => {
					pina_cli::rehearse::RehearseNetwork::Cluster(
						pina_cli::rehearse::RehearseCluster::Mainnet,
					)
				}
				"devnet" => {
					pina_cli::rehearse::RehearseNetwork::Cluster(
						pina_cli::rehearse::RehearseCluster::Devnet,
					)
				}
				"testnet" => {
					pina_cli::rehearse::RehearseNetwork::Cluster(
						pina_cli::rehearse::RehearseCluster::Testnet,
					)
				}
				other => pina_cli::rehearse::RehearseNetwork::RpcUrl(other.to_owned()),
			});
		}
	}
	pina_cli::rehearse::RehearseNetwork::from_flags(network.map(SurfpoolCluster::as_str), rpc_url)
		.map_err(|error| error.to_string())
}

fn exit_release_error(error: &pina_cli::release::ReleaseError) -> ! {
	eprintln!("{} {error}", "Error".red().bold());
	std::process::exit(error.exit_code());
}

#[inline(never)]
fn run_release(command: ReleaseCommands) {
	match command {
		ReleaseCommands::Prepare {
			project,
			env,
			program,
			build_record,
			skip_checks,
			json,
		} => {
			let options = pina_cli::release::ReleasePrepareOptions {
				project,
				env,
				program,
				build_record,
				skip_checks,
				quiet_stdout: json,
			};
			let bundle = pina_cli::release::prepare_release(&options)
				.unwrap_or_else(|error| exit_release_error(&error));
			if json {
				println!("{}", bundle.to_json_pretty());
			} else {
				print!("{}", bundle.render_text());
			}
		}
		ReleaseCommands::Rehearse {
			target,
			limit,
			signatures,
			json,
			allow_changes,
		} => {
			let options = pina_cli::release::ReleaseRehearseOptions {
				project: target.project,
				env: target.env,
				bundle: target.bundle,
				cluster: target.cluster,
				limit: usize::from(limit),
				signatures,
			};
			let report = pina_cli::release::rehearse_release(&options, &mut std::io::stderr())
				.unwrap_or_else(|error| exit_release_error(&error));
			finish_rehearse_report(&report, json, allow_changes);
		}
		ReleaseCommands::Ship {
			target,
			authority,
			payer,
			program_keypair,
			upgrade_only,
			buffer,
			priority_fee,
			export_encoding,
			yes,
			allow_mainnet,
			record_publication,
			remote_command,
			json,
		} => {
			let export_encoding = match export_encoding {
				IdlExportEncodingArg::Base64 => pina_cli::verification::ExportEncoding::Base64,
				IdlExportEncodingArg::Base58 => pina_cli::verification::ExportEncoding::Base58,
			};
			let options = pina_cli::release::ReleaseShipOptions {
				project: target.project,
				env: target.env,
				bundle: target.bundle,
				cluster: target.cluster,
				authority,
				payer,
				program_keypair,
				upgrade_only,
				buffer,
				priority_fee,
				export_encoding,
				yes,
				allow_mainnet,
				record_publication,
				remote_command,
			};
			let mut confirmer = StdinDeploymentConfirmer;
			let outcome = if json {
				let mut runner = pina_cli::deploy::StderrCommandRunner;
				pina_cli::release::ship_release(&options, &mut runner, &mut confirmer)
			} else {
				let mut runner = pina_cli::deploy::SystemCommandRunner;
				pina_cli::release::ship_release(&options, &mut runner, &mut confirmer)
			}
			.unwrap_or_else(|error| exit_release_error(&error));
			if json {
				println!("{}", outcome.to_json_pretty());
			} else {
				print!("{}", pina_cli::release::render_ship_text(&outcome));
			}
		}
		ReleaseCommands::Finalize {
			target,
			allow_mainnet,
			json,
		} => {
			let options = pina_cli::release::ReleaseFinalizeOptions {
				project: target.project,
				env: target.env,
				bundle: target.bundle,
				cluster: target.cluster,
				allow_mainnet,
			};
			let outcome = pina_cli::release::finalize_release(&options)
				.unwrap_or_else(|error| exit_release_error(&error));
			if json {
				println!("{}", outcome.to_json_pretty());
			} else {
				print!("{}", pina_cli::release::render_finalize_text(&outcome));
			}
		}
	}
}

pub(crate) fn run_idl(path: &Path, output: Option<&Path>, name: Option<&str>, pretty: bool) {
	let root = match pina_cli::generate_idl(path, name) {
		Ok(r) => r,
		Err(e) => {
			eprintln!("{} {}", "Error".red().bold(), e);
			std::process::exit(1);
		}
	};

	let table = pina_cli::ui::render_table(
		&["Component", "Count"],
		&[
			vec![
				"Instructions".to_owned(),
				root.program.instructions.len().to_string(),
			],
			vec![
				"Accounts".to_owned(),
				root.program.accounts.len().to_string(),
			],
			vec!["PDAs".to_owned(), root.program.pdas.len().to_string()],
			vec!["Errors".to_owned(), root.program.errors.len().to_string()],
		],
	);

	eprintln!("{}", "IDL generation complete".green().bold());
	eprintln!("{table}");

	let json = pina_cli::serialize_codama_root(&root, pretty);

	// The IDL model contains no fallible map keys or custom serializers.
	let json = json.unwrap_or_else(|error| panic!("IDL serialization failed: {error}"));

	if let Some(output) = output {
		if let Err(e) = fs::write(output, &json) {
			eprintln!(
				"{} Failed to write {}: {}",
				"Error".red().bold(),
				output.display(),
				e
			);
			std::process::exit(1);
		}

		eprintln!("Wrote {}", output.display());

		return;
	}

	println!("{json}");
}

/// Directory holding committed CLI-surface baselines.
const CLI_SNAPSHOT_DIR: &str = ".monochange/cli-snapshots";

/// File name of the committed `pina` CLI-surface baseline.
const CLI_SNAPSHOT_FILE: &str = "pina.json";

/// Print or save the normalized CLI-surface snapshot.
///
/// The capture comes from clap's own command metadata, so it stays in step
/// with the parser instead of a hand-maintained list. Release automation reads
/// the committed baseline and diffs it against a fresh capture to classify
/// changes to the command surface.
fn run_snapshot(view: SnapshotViewArg, save: bool) {
	let outcome = capture_cli_snapshot(view, save, Path::new(CLI_SNAPSHOT_DIR));
	report_snapshot(&outcome);
	if outcome.is_err() {
		std::process::exit(1);
	}
}

/// Report a snapshot result on the process streams.
///
/// Split from [`run_snapshot`] so every arm is exercised without ending the
/// test process.
fn report_snapshot(outcome: &Result<SnapshotOutcome, String>) {
	match outcome {
		Ok(SnapshotOutcome::Printed(json)) => print!("{json}"),
		Ok(SnapshotOutcome::Saved(path)) => println!("Wrote {}", path.display()),
		Err(error) => eprintln!("{error}"),
	}
}

/// Result of a successful snapshot invocation.
#[derive(Debug, PartialEq, Eq)]
enum SnapshotOutcome {
	/// The JSON document to print on stdout.
	Printed(String),
	/// The baseline file that was written.
	Saved(PathBuf),
}

/// Render the CLI surface as a normalized JSON document.
fn render_cli_snapshot(view: SnapshotViewArg) -> Result<String, String> {
	let command = <Cli as CommandFactory>::command();
	let snapshot = monochange_snapshot::snapshot_from_clap(&command).view(match view {
		SnapshotViewArg::Full => monochange_snapshot::SnapshotView::Full,
		SnapshotViewArg::Light => monochange_snapshot::SnapshotView::Light,
		SnapshotViewArg::Index => monochange_snapshot::SnapshotView::Index,
	});

	snapshot
		.to_json()
		.map_err(|error| format!("failed to render the CLI snapshot: {error}"))
}

/// Write `json` as the committed baseline under `directory`.
///
/// A partially written baseline would make every later diff misleading, so the
/// file is replaced only once the full capture is on disk.
fn save_cli_snapshot(json: &str, directory: &Path) -> Result<PathBuf, String> {
	let path = directory.join(CLI_SNAPSHOT_FILE);
	fs::create_dir_all(directory)
		.map_err(|error| format!("failed to create {}: {error}", directory.display()))?;
	AtomicWriteFile::open(&path)
		.and_then(|mut file| {
			file.write_all(json.as_bytes())?;
			file.commit()
		})
		.map_err(|error| format!("failed to write {}: {error}", path.display()))?;

	Ok(path)
}

/// Capture the CLI surface, printing it or writing it under `directory`.
///
/// Kept separate from [`run_snapshot`] so the failure paths — rendering,
/// directory creation, and the write itself — are exercised by tests without
/// exiting the test process.
fn capture_cli_snapshot(
	view: SnapshotViewArg,
	save: bool,
	directory: &Path,
) -> Result<SnapshotOutcome, String> {
	let json = render_cli_snapshot(view)?;
	if !save {
		return Ok(SnapshotOutcome::Printed(json));
	}

	save_cli_snapshot(&json, directory).map(SnapshotOutcome::Saved)
}

/// Runs a `pina skill` subcommand.
///
/// `read` writes the document itself to stdout with no extra framing, so an
/// agent captures exactly the bytes a skill installation would carry.
fn run_skill_command(command: Option<SkillCommands>) {
	let action = match command {
		None => SkillAction::List,
		Some(SkillCommands::Read { topic }) => SkillAction::Read { topic },
		Some(SkillCommands::Install { dir, force }) => {
			SkillAction::Install {
				destination: dir,
				force,
			}
		}
	};
	pina_cli::skill::report(pina_cli::skill::run(action));
}

#[inline(never)]
pub(crate) fn run_docs(topic: Option<&str>) {
	let Some(topic) = topic else {
		println!("Bundled documentation topics:");

		for (name, description) in BUNDLED_DOC_TOPICS {
			println!("  {name:<16} {description}");
		}

		println!("\nRun `pina docs <topic>` to open a topic.");
		println!("Set PINA_TEMPLATES_DIR to load additional `<topic>.t.md` files.");
		println!("For the agent skill, including installing it, run `pina skill`.");

		return;
	};

	let Some(topic) = doc_topic_basename(topic) else {
		eprintln!(
			"{} Topic `{}` is not a valid file name.",
			"Error".red().bold(),
			topic
		);
		std::process::exit(1);
	};

	let mut attempted_paths = Vec::new();

	if let Ok(template_dir) = std::env::var("PINA_TEMPLATES_DIR") {
		let template_path = PathBuf::from(template_dir).join(format!("{topic}.t.md"));
		attempted_paths.push(template_path.clone());

		if template_path.is_file() {
			let content = match fs::read_to_string(&template_path) {
				Ok(c) => c,
				Err(e) => {
					eprintln!(
						"{} Failed to read template {}: {}",
						"Error".red().bold(),
						template_path.display(),
						e
					);
					std::process::exit(1);
				}
			};
			render_docs(&content);
			return;
		}
	}

	if let Some(content) = bundled_docs(topic) {
		render_docs(content);
		return;
	}

	eprintln!("{} Topic `{}` not found.", "Error".red().bold(), topic);
	eprintln!("Bundled topics:");

	for (name, description) in BUNDLED_DOC_TOPICS {
		eprintln!("  {name:<16} {description}");
	}

	if !attempted_paths.is_empty() {
		eprintln!("Attempted template paths:");
		for path in attempted_paths {
			eprintln!("  - {}", path.display());
		}
	}

	eprintln!(
		"Set PINA_TEMPLATES_DIR to a directory containing `<topic>.t.md` to load custom docs."
	);
	std::process::exit(1);
}

const BUNDLED_DOC_TOPICS: &[(&str, &str)] = &[
	("pina-idl", "IDL extraction rules and supported Rust shapes"),
	(
		"pina-overview",
		"framework concepts, crates, features, and workflows",
	),
	(
		"pina-validation",
		"declarative rules, manual alternatives, and code generation",
	),
];

fn bundled_docs(topic: &str) -> Option<&'static str> {
	match topic {
		"pina-idl" => Some(include_str!("../templates/pina-idl.md")),
		"pina-overview" => Some(include_str!("../templates/pina-overview.md")),
		"pina-validation" => Some(include_str!("../templates/pina-validation.md")),
		_ => None,
	}
}

/// Reduces a user-supplied topic to its final file-name component.
///
/// `PINA_TEMPLATES_DIR` topics are joined into `<dir>/<topic>.t.md`, so a topic
/// such as `../../etc/passwd` would otherwise read outside the template
/// directory. Keeping only the file-name component pins the join to a direct
/// child of the template directory. Returns `None` when the topic has no
/// file-name component (`""`, `/`, `..`, `a/..`).
fn doc_topic_basename(topic: &str) -> Option<&str> {
	Path::new(topic).file_name()?.to_str()
}

fn render_docs(content: &str) {
	use std::io::IsTerminal;

	let stdout = std::io::stdout();
	let is_tty = stdout.is_terminal();
	let mut out = std::io::BufWriter::with_capacity(64 * 1024, stdout.lock());
	if let Err(err) = render_docs_to(&mut out, content, is_tty) {
		eprintln!(
			"{} Failed to write documentation: {err}",
			"Error".red().bold()
		);
		std::process::exit(1);
	}
}

fn render_docs_to(
	writer: &mut impl Write,
	content: &str,
	is_terminal: bool,
) -> std::io::Result<()> {
	if is_terminal {
		pina_cli::ui::render_markdown_tty(writer, content)?;
	} else {
		writer.write_all(content.as_bytes())?;
		if !content.ends_with('\n') {
			writer.write_all(b"\n")?;
		}
	}
	writer.flush()
}

fn run_init(name: &str, path: Option<&Path>, force: bool, sbpf_linker: bool) {
	let project_path = path.map_or_else(|| PathBuf::from(name), PathBuf::from);
	let options = pina_cli::InitOptions { force, sbpf_linker };

	if let Err(err) = pina_cli::init_project_with_options(&project_path, name, &options) {
		eprintln!("{} {}", "Error".red().bold(), err);
		std::process::exit(1);
	}

	println!(
		"{} Initialized new Pina project at {}",
		"✔".green(),
		project_path.display()
	);
	pina_cli::print_next_steps_with_options(&project_path, name, &options);
}

fn run_profile(
	explicit_path: Option<&Path>,
	project: &Path,
	json: bool,
	output: Option<&Path>,
	stack_limit: u64,
	deny_stack_overflow: bool,
) {
	let path = unwrap_or_exit(pina_cli::profile::resolve_profile_input(
		explicit_path,
		project,
	));
	let mut profile = match pina_profile::profile_program(&path) {
		Ok(p) => p,
		Err(e) => {
			eprintln!("{} {}", "Error".red().bold(), e);
			std::process::exit(1);
		}
	};
	profile.stack_overflow_functions = pina_profile::check_stack_frames(&profile, stack_limit)
		.into_iter()
		.map(|function| function.name.clone())
		.collect();

	let format = if json {
		pina_profile::OutputFormat::Json
	} else {
		pina_profile::OutputFormat::Text
	};

	if let Some(output_path) = output {
		unwrap_or_exit(pina_cli::profile::write_profile_output_with_stack_limit(
			&profile,
			format,
			stack_limit,
			&path,
			output_path,
		));
	} else {
		let mut stdout = std::io::stdout().lock();

		unwrap_or_exit(pina_profile::output::write_profile_with_stack_limit(
			&profile,
			format,
			stack_limit,
			&mut stdout,
		));
	}

	if deny_stack_overflow && !profile.stack_overflow_functions.is_empty() {
		eprintln!(
			"{} {} function(s) exceed the {stack_limit}-byte SBF stack frame limit: {}",
			"Error".red().bold(),
			profile.stack_overflow_functions.len(),
			profile.stack_overflow_functions.join(", "),
		);
		std::process::exit(2);
	}
}

fn run_profile_compare(
	baseline_path: &Path,
	explicit_path: Option<&Path>,
	project: &Path,
	json: bool,
	threshold: pina_profile::RegressionThreshold,
) {
	if !threshold.delta_percent.is_finite()
		|| threshold.delta_percent < 0.0
		|| threshold.delta_cu == 0
	{
		eprintln!(
			"{} --fail-cu must be at least 1, and --fail-percent must be a finite number of at \
			 least 0",
			"Error".red().bold()
		);
		std::process::exit(1);
	}
	let path = unwrap_or_exit(pina_cli::profile::resolve_profile_input(
		explicit_path,
		project,
	));
	let current = match pina_profile::profile_program(&path) {
		Ok(p) => p,
		Err(e) => {
			eprintln!("{} {}", "Error".red().bold(), e);
			std::process::exit(1);
		}
	};
	let baseline = unwrap_or_exit(pina_profile::compare::load_baseline(baseline_path));
	let report = pina_profile::compare::compare_profiles(&baseline.profile, &current, threshold);

	let mut stdout = std::io::stdout().lock();

	if json {
		unwrap_or_exit(pina_profile::compare::write_comparison_json(
			&report,
			&mut stdout,
		));
	} else {
		print_comparison_text(&report);
	}

	if report.exceeds_threshold {
		std::process::exit(2);
	}
}

/// The rendering `pina profile trace` writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TraceFormat {
	/// The terminal summary, plus the HTML report.
	Text,
	/// The versioned JSON document.
	Json,
	/// Folded stacks for flame graph tools.
	Folded,
}

fn trace_format(json: bool, folded: bool) -> TraceFormat {
	if json {
		return TraceFormat::Json;
	}

	if folded {
		return TraceFormat::Folded;
	}

	TraceFormat::Text
}

fn run_profile_trace(
	options: &pina_cli::profile_trace::TraceOptions,
	instruction: Option<&str>,
	format: TraceFormat,
	output: Option<&Path>,
	export_pcs: Option<&Path>,
) {
	use pina_cli::profile_trace;

	let exit = |error: profile_trace::TraceError| -> ! {
		eprintln!("{} {error}", "Error".red().bold());
		std::process::exit(error.exit_code());
	};
	let mut run = profile_trace::trace_project(options).unwrap_or_else(|error| exit(error));

	for warning in &run.warnings {
		eprintln!("{} {warning}", "Warning".yellow().bold());
	}

	if let Some(instruction) = instruction {
		profile_trace::retain_instruction(&mut run.report, instruction)
			.unwrap_or_else(|error| exit(error));
	}

	let mut rendered = Vec::new();
	let written = match format {
		TraceFormat::Text => {
			pina_profile::trace_output::write_trace_text(&run.report, &mut rendered)
		}
		TraceFormat::Json => {
			pina_profile::trace_output::write_trace_json(&run.report, &mut rendered)
		}
		TraceFormat::Folded => pina_profile::trace_output::write_folded(&run.report, &mut rendered),
	};
	unwrap_or_exit(written);

	match output {
		Some(path) => {
			profile_trace::write_output(path, &rendered).unwrap_or_else(|error| exit(error));
		}
		None => unwrap_or_exit(std::io::stdout().lock().write_all(&rendered)),
	}

	if let Some(pcs_dir) = export_pcs {
		let source_traces = options.trace_dir.as_deref().unwrap_or(&run.layout.traces);
		let manifest = profile_trace::export_pcs_traces(&run, source_traces, pcs_dir)
			.unwrap_or_else(|error| exit(error));
		let noun = if manifest.traces.len() == 1 {
			"trace"
		} else {
			"traces"
		};
		eprintln!(
			"Exported {} .pcs {noun} to {}",
			manifest.traces.len(),
			pcs_dir.display()
		);
	}

	if format == TraceFormat::Text {
		let report = profile_trace::write_html_report(&run).unwrap_or_else(|error| exit(error));
		let line = format!("\nHTML report: {}", report.display());

		if output.is_some() {
			eprintln!("{line}");
		} else {
			println!("{line}");
		}
	}
}

fn print_comparison_text(report: &pina_profile::ComparisonReport) {
	let totals = report.totals;

	if report.baseline_program_name != report.current_program_name {
		println!(
			"{} baseline program '{}' differs from current program '{}'",
			"Warning".yellow().bold(),
			escaped_text(&report.baseline_program_name),
			escaped_text(&report.current_program_name)
		);
	}

	println!(
		"Profile comparison for {}",
		escaped_text(&report.current_program_name)
	);
	println!(
		"  Total estimated CU: {} -> {} ({})",
		totals.baseline.total_cu,
		totals.current.total_cu,
		color_delta(totals.delta_cu, format_signed(totals.delta_cu, " CU"))
	);
	println!(
		"  Instructions: {} -> {} ({})",
		totals.baseline.total_instructions,
		totals.current.total_instructions,
		format_signed(totals.delta_instructions, "")
	);
	println!(
		"  Syscalls: {} -> {} ({})",
		totals.baseline.total_syscalls,
		totals.current.total_syscalls,
		format_signed(totals.delta_syscalls, "")
	);
	println!(
		"  Binary size: {} -> {} ({})",
		totals.baseline.binary_size,
		totals.current.binary_size,
		format_signed(totals.delta_binary_size, " bytes")
	);
	println!(
		"  Text section: {} -> {} ({})",
		totals.baseline.text_size,
		totals.current.text_size,
		format_signed(totals.delta_text_size, " bytes")
	);
	println!();

	let changed: Vec<&pina_profile::FunctionDelta> = report
		.functions
		.iter()
		.filter(|function| function.change != pina_profile::FunctionChange::Unchanged)
		.collect();

	if changed.is_empty() {
		println!("No function-level changes.");
	} else {
		println!("Function deltas (sorted by absolute CU change):");
		println!(
			"  {:<46} {:>8} {:>8} {:>9} {:>10}",
			"Function", "Base", "Current", "Delta", "Pct"
		);

		for function in changed {
			print_function_row(function);
		}
	}

	println!();
	print_comparison_status(report);
}

/// Colorize a signed delta: increases are red and decreases are green.
fn color_delta(delta: i64, text: String) -> String {
	match delta.cmp(&0) {
		std::cmp::Ordering::Greater => text.red().to_string(),
		std::cmp::Ordering::Less => text.green().to_string(),
		std::cmp::Ordering::Equal => text,
	}
}

fn format_signed(value: i64, suffix: &str) -> String {
	if value > 0 {
		format!("+{value}{suffix}")
	} else {
		format!("{value}{suffix}")
	}
}

fn print_function_row(function: &pina_profile::FunctionDelta) {
	let optional = |value: Option<u64>| value.map_or_else(|| "-".to_owned(), |cu| cu.to_string());
	let percent = match function.change {
		pina_profile::FunctionChange::Added => "new".to_owned(),
		pina_profile::FunctionChange::Removed => "gone".to_owned(),
		_ => format!("{:+.1}%", function.delta_percent),
	};

	println!(
		"  {:<46} {:>8} {:>8} {:>9} {:>10}",
		pina_profile::output::truncate_name(&function.name, 46),
		optional(function.baseline_cu),
		optional(function.current_cu),
		color_delta(function.delta_cu, format_signed(function.delta_cu, "")),
		percent
	);
}

fn print_comparison_status(report: &pina_profile::ComparisonReport) {
	let totals = report.totals;
	let threshold = report.threshold;
	let threshold_text = format!(
		">= {} CU and >= {:.1}%",
		threshold.delta_cu, threshold.delta_percent
	);

	match report.status {
		pina_profile::ComparisonStatus::Unchanged => {
			println!("{} No compute unit changes", "✔".green());
		}
		pina_profile::ComparisonStatus::Improved => {
			println!(
				"{} Total estimated CU improved by {} ({:+.1}%)",
				"✔".green(),
				-totals.delta_cu,
				totals.delta_percent
			);
		}
		pina_profile::ComparisonStatus::Regression => {
			println!(
				"{} Total estimated CU increased by {} ({:+.1}%), below the threshold \
				 ({threshold_text})",
				"⚠".yellow(),
				totals.delta_cu,
				totals.delta_percent
			);
		}
		pina_profile::ComparisonStatus::ThresholdRegression => {
			println!(
				"{} Total estimated CU regression {} ({:+.1}%) reaches the threshold \
				 ({threshold_text})",
				"✘".red().bold(),
				totals.delta_cu,
				totals.delta_percent
			);
		}
	}
}

#[cfg(test)]
mod tests {
	use std::fs;
	use std::io::Cursor;

	use ed25519_dalek::SigningKey;
	use sha2::Digest;
	use sha2::Sha256;
	use tempfile::TempDir;

	use super::CLI_SNAPSHOT_FILE;
	use super::SnapshotOutcome;
	use super::SnapshotViewArg;
	use super::capture_cli_snapshot;
	use super::display_features;
	use super::doc_topic_basename;
	use super::escaped_path;
	use super::escaped_text;
	use super::prepare_and_confirm_record;
	use super::print_migration_cost_preview;
	use super::publication_record_error;
	use super::render_cli_snapshot;
	use super::render_static_cu;
	use super::report_snapshot;

	#[test]
	fn docs_topic_is_reduced_to_its_file_name() {
		assert_eq!(doc_topic_basename("pina-idl"), Some("pina-idl"));
		assert_eq!(doc_topic_basename("nested/pina-idl"), Some("pina-idl"));
		assert_eq!(doc_topic_basename("../../etc/passwd"), Some("passwd"));
		assert_eq!(doc_topic_basename("/etc/passwd"), Some("passwd"));
		assert_eq!(doc_topic_basename(".."), None);
		assert_eq!(doc_topic_basename("a/.."), None);
		assert_eq!(doc_topic_basename(""), None);
		assert_eq!(doc_topic_basename("/"), None);
	}

	#[test]
	fn cost_preview_renderer_covers_every_state() {
		use pina_cli::migrations::AccountCostPreview;
		use pina_cli::migrations::InstructionCostPreview;
		use pina_cli::migrations::InstructionLadder;
		use pina_cli::migrations::LadderCost;
		use pina_cli::migrations::MigrationCostPreview;
		use pina_cli::migrations::MostExpensiveTransaction;
		use pina_cli::migrations::StaticCuEstimate;

		let estimated = StaticCuEstimate::Estimated {
			estimated_cu: 10,
			model: "model".to_owned(),
		};
		let unavailable = StaticCuEstimate::Unavailable {
			reason: "no artifact".to_owned(),
		};
		assert_eq!(render_static_cu(&estimated), "10 CU static");
		assert_eq!(render_static_cu(&unavailable), "CU unavailable");

		let ladder = LadderCost {
			from_version: 0,
			to_version: 1,
			steps: 1,
			day_one: true,
			rent_deficit_lamports: 6_960,
			static_cu: estimated.clone(),
		};
		let preview = MigrationCostPreview {
			rent_lamports_per_byte: 6_960,
			max_inline_steps: 8,
			ladder_model: "model".to_owned(),
			cu_model: "cu model".to_owned(),
			artifact: None,
			lamport_budget_remedy: "raise the program's lamport budget".to_owned(),
			account_growth_remedy: "keep every released version".to_owned(),
			contracts: vec![
				AccountCostPreview {
					identity: "account:1:01".to_owned(),
					rust_name: "State".to_owned(),
					current_version: 1,
					transition_count: 1,
					current_size_bytes: 11,
					day_one_growth_bytes: 1,
					day_one_rent_deficit_lamports: 6_960,
					worst_case_ladder: Some(ladder.clone()),
					notes: vec!["note".to_owned()],
				},
				AccountCostPreview {
					identity: "account:1:02".to_owned(),
					rust_name: "EmptyState".to_owned(),
					current_version: 0,
					transition_count: 0,
					current_size_bytes: 10,
					day_one_growth_bytes: 0,
					day_one_rent_deficit_lamports: 0,
					worst_case_ladder: None,
					notes: Vec::new(),
				},
			],
			instructions: vec![
				InstructionCostPreview {
					identity: "instruction:1:00".to_owned(),
					rust_name: "UpdateInstruction".to_owned(),
					current_version: 1,
					ladders: vec![InstructionLadder {
						account_identity: "account:1:01".to_owned(),
						account_rust_name: "State".to_owned(),
						ladder,
					}],
					total_steps: 1,
					total_rent_deficit_lamports: 6_960,
					static_cu: estimated,
					notes: Vec::new(),
				},
				InstructionCostPreview {
					identity: "instruction:1:01".to_owned(),
					rust_name: "RelayInstruction".to_owned(),
					current_version: 1,
					ladders: vec![InstructionLadder {
						account_identity: "account:1:02".to_owned(),
						account_rust_name: "EmptyState".to_owned(),
						ladder: LadderCost {
							from_version: 0,
							to_version: 1,
							steps: 1,
							day_one: true,
							rent_deficit_lamports: 6_960,
							static_cu: unavailable.clone(),
						},
					}],
					total_steps: 1,
					total_rent_deficit_lamports: 6_960,
					static_cu: unavailable,
					notes: vec!["unlinked".to_owned()],
				},
			],
			most_expensive: MostExpensiveTransaction::Identified {
				instruction_identity: "instruction:1:00".to_owned(),
				instruction_rust_name: "UpdateInstruction".to_owned(),
				account_ladders: 1,
				steps: 1,
				rent_deficit_lamports: 6_960,
				static_cu: StaticCuEstimate::Estimated {
					estimated_cu: 10,
					model: "model".to_owned(),
				},
				max_steps_instruction_identity: "instruction:1:01".to_owned(),
				max_steps_instruction_rust_name: "RelayInstruction".to_owned(),
				max_steps: 4,
				model: "model".to_owned(),
			},
		};
		print_migration_cost_preview(&preview);

		// The empty preview takes the early return that names nothing to estimate.
		let empty = MigrationCostPreview {
			contracts: Vec::new(),
			instructions: Vec::new(),
			most_expensive: MostExpensiveTransaction::Unavailable {
				reason: "none".to_owned(),
			},
			..preview
		};
		print_migration_cost_preview(&empty);
	}

	#[test]
	fn escapes_control_characters_in_confirmation_paths() {
		let rendered = escaped_path(std::path::Path::new("record\n\u{1b}[31m.json"));

		assert_eq!(rendered, "\"record\\n\\u{1b}[31m.json\"");
		assert!(!rendered.contains('\n'));
		assert!(!rendered.contains('\u{1b}'));
		assert_eq!(display_features(&[]), "(none)");
		assert_eq!(
			escaped_text("path with spaces\n\u{1b}"),
			"path with spaces\\n\\u{1b}"
		);
		assert_eq!(
			display_features(&["logs".to_owned(), "trace".to_owned()]),
			"logs,trace"
		);
		assert_eq!(
			publication_record_error("ledger became unreadable"),
			"Deployment succeeded, but migration publication could not be recorded: ledger became \
			 unreadable"
		);
	}

	fn record_options(temp: &TempDir, confirmed: bool) -> pina_cli::verification::RecordOptions {
		let artifact_bytes = vec![7_u8; 128];
		let hash = Sha256::digest(&artifact_bytes)
			.iter()
			.map(|byte| format!("{byte:02x}"))
			.collect::<String>();
		let record_dir = temp.path().join("record with spaces");
		fs::create_dir_all(&record_dir).unwrap();
		let record = record_dir.join(format!("fixture-{hash}.json"));
		let artifact = record.with_extension("so");
		let json = serde_json::json!({
			"schemaVersion": 1,
			"packageName": "fixture",
			"libraryName": "fixture",
			"executableHash": hash,
			"solanaVerifyVersion": "0.5.2",
			"build": {
				"mountPath": "mount with spaces\n\u{1b}[33m",
				"workspacePath": "workspace\n\u{1b}[34m",
				"programPath": "programs/fixture",
				"libraryName": "fixture",
				"features": ["bpf-entrypoint"],
				"defaultFeatures": true,
				"cargoLockSha256": "a".repeat(64),
			},
			"source": {
				"repository": "https://github.com/pina-rs/pina",
				"revision": "0123456789abcdef0123456789abcdef01234567",
				"dirty": false,
			},
			"diagnostics": [],
		});
		fs::write(&artifact, artifact_bytes).unwrap();
		fs::write(&record, serde_json::to_vec(&json).unwrap()).unwrap();

		let authority = temp.path().join("keypair with spaces.json");
		let signing_key = SigningKey::from_bytes(&[3_u8; 32]);
		let public = signing_key.verifying_key().to_bytes();
		let bytes = [signing_key.to_bytes().as_slice(), public.as_slice()].concat();
		fs::write(&authority, serde_json::to_vec(&bytes).unwrap()).unwrap();
		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt;

			fs::set_permissions(&authority, fs::Permissions::from_mode(0o600)).unwrap();
		}

		pina_cli::verification::RecordOptions {
			program_id: "11111111111111111111111111111111".to_owned(),
			cluster: "devnet".parse().unwrap(),
			build_record: record,
			authority: Some(authority),
			export_authority: None,
			export_output: None,
			export_encoding: pina_cli::verification::ExportEncoding::Base58,
			confirmed,
			mainnet_acknowledged: false,
		}
	}

	#[cfg(any(target_os = "linux", target_os = "macos"))]
	#[test]
	fn confirmation_prepares_exactly_the_plan_that_is_reviewed() {
		let temp = TempDir::new().unwrap();
		let options = record_options(&temp, false);
		let mut diagnostics = Vec::new();
		let error = prepare_and_confirm_record(
			&options,
			false,
			&mut Cursor::new(b"record\n"),
			&mut diagnostics,
		)
		.err()
		.unwrap();
		assert!(matches!(
			error,
			pina_cli::verification::VerifyError::ConfirmationRequired
		));
		assert!(diagnostics.is_empty());

		let error =
			prepare_and_confirm_record(&options, true, &mut Cursor::new(b"no\n"), &mut diagnostics)
				.err()
				.unwrap();
		assert!(matches!(
			error,
			pina_cli::verification::VerifyError::ConfirmationRequired
		));

		diagnostics.clear();
		let plan = prepare_and_confirm_record(
			&options,
			true,
			&mut Cursor::new(b"record\n"),
			&mut diagnostics,
		)
		.unwrap();
		let rendered = String::from_utf8_lossy(&diagnostics);
		assert!(rendered.contains("record with spaces"));
		assert!(rendered.contains("fixture-"));
		assert!(rendered.contains("keypair with spaces.json"));
		assert!(rendered.contains("Mount        mount with spaces\\n\\u{1b}[33m"));
		assert!(rendered.contains("Workspace    workspace\\n\\u{1b}[34m"));
		assert!(rendered.contains("Features     bpf-entrypoint"));
		assert!(rendered.contains("Defaults     enabled"));
		assert_eq!(plan.review().program_id, options.program_id);
		drop(plan);

		let mut json: serde_json::Value =
			serde_json::from_slice(&fs::read(&options.build_record).unwrap()).unwrap();
		json["build"]["defaultFeatures"] = serde_json::Value::Bool(false);
		fs::write(&options.build_record, serde_json::to_vec(&json).unwrap()).unwrap();
		diagnostics.clear();
		prepare_and_confirm_record(
			&options,
			true,
			&mut Cursor::new(b"record\n"),
			&mut diagnostics,
		)
		.unwrap();
		assert!(
			String::from_utf8(diagnostics)
				.unwrap()
				.contains("Defaults     disabled")
		);

		let confirmed = record_options(&temp, true);
		prepare_and_confirm_record(
			&confirmed,
			false,
			&mut Cursor::new(Vec::<u8>::new()),
			&mut Vec::new(),
		)
		.unwrap();
	}

	#[cfg(not(any(target_os = "linux", target_os = "macos")))]
	#[test]
	fn confirmation_fails_closed_on_unsupported_hosts() {
		let temp = TempDir::new().unwrap();
		let options = record_options(&temp, false);
		let error = prepare_and_confirm_record(
			&options,
			true,
			&mut Cursor::new(b"record\n"),
			&mut Vec::new(),
		)
		.err()
		.unwrap();

		assert!(matches!(
			error,
			pina_cli::verification::VerifyError::UnsupportedRecordHost { .. }
		));
	}

	#[test]
	fn prepare_and_confirm_native_record_displays_plan_and_guards_legacy_flags() {
		// 1. Legacy flag guards reject native-only options and allow plain legacy calls.
		assert!(super::validate_legacy_record_flags(false, 0, false, false, false).is_ok());
		assert!(super::validate_legacy_record_flags(true, 0, false, false, false).is_err());
		assert!(super::validate_legacy_record_flags(false, 1, false, false, false).is_err());
		assert!(super::validate_legacy_record_flags(false, 0, true, false, false).is_err());
		assert!(super::validate_legacy_record_flags(false, 0, false, true, false).is_err());
		assert!(super::validate_legacy_record_flags(false, 0, false, false, true).is_err());

		assert!(super::validate_legacy_remote_flags("mainnet", false, false).is_ok());
		assert!(super::validate_legacy_remote_flags("mainnet-beta", false, false).is_ok());
		assert!(super::validate_legacy_remote_flags("devnet", false, false).is_err());
		assert!(super::validate_legacy_remote_flags("mainnet", true, false).is_err());
		assert!(super::validate_legacy_remote_flags("mainnet", false, true).is_err());

		// 2. prepare_and_confirm_native_record displays validated plan before prompting.
		let tmp = TempDir::new().unwrap();
		let mut elf = vec![0_u8; 96];
		elf[0..4].copy_from_slice(b"\x7fELF");
		elf[4] = 2;
		elf[5] = 1;
		elf[18..20].copy_from_slice(&263_u16.to_le_bytes());
		elf[64] = 0x55;
		let hash: String = {
			use std::fmt::Write as _;
			let trimmed_len = elf.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
			let digest = Sha256::digest(&elf[..trimmed_len]);
			let mut out = String::with_capacity(64);
			for byte in digest {
				let _ = write!(out, "{byte:02x}");
			}
			out
		};
		let so_path = tmp.path().join(format!("demo-{hash}.so"));
		fs::write(&so_path, &elf).unwrap();
		let record_path = tmp.path().join(format!("demo-{hash}.json"));
		let rec = serde_json::json!({
			"schemaVersion": 1,
			"packageName": "demo",
			"libraryName": "demo",
			"executableHash": hash,
			"solanaVerifyVersion": "0.5.2",
			"build": {
				"mountPath": ".",
				"workspacePath": ".",
				"programPath": ".",
				"libraryName": "demo",
				"features": ["bpf-entrypoint"],
				"defaultFeatures": true,
				"cargoLockSha256": "a".repeat(64)
			},
			"source": {
				"repository": "https://github.com/pina-rs/pina",
				"revision": "0123456789abcdef0123456789abcdef01234567",
				"dirty": false
			},
			"diagnostics": []
		});
		fs::write(&record_path, serde_json::to_vec(&rec).unwrap()).unwrap();

		let sk = SigningKey::from_bytes(&[7_u8; 32]);
		let pk = sk.verifying_key().to_bytes();
		let mut kp = Vec::with_capacity(64);
		kp.extend_from_slice(&sk.to_bytes());
		kp.extend_from_slice(&pk);
		let kp_path = tmp.path().join("auth.json");
		fs::write(&kp_path, serde_json::to_vec(&kp).unwrap()).unwrap();
		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt as _;
			fs::set_permissions(&kp_path, fs::Permissions::from_mode(0o600)).unwrap();
		}

		let prog_id = solana_address::Address::new_from_array([1_u8; 32]).to_string();
		let mut opts = pina_cli::verify_anchor::NativeRecordOptions::new(
			prog_id,
			"devnet".parse().unwrap(),
			record_path,
		);
		opts.authority = Some(kp_path);

		let mut diag = Vec::new();
		// Non-terminal without --yes fails immediately before prompting, even if stdin has `record\n`.
		assert!(matches!(
			super::prepare_and_confirm_native_record(
				&opts,
				false,
				&mut Cursor::new(b"record\n"),
				&mut diag
			),
			Err(pina_cli::verify_anchor::AnchorError::Verify(
				pina_cli::verification::VerifyError::ConfirmationRequired
			))
		));
		assert!(diag.is_empty());
		// Terminal with wrong reply prints plan and returns ConfirmationRequired.
		diag.clear();
		assert!(matches!(
			super::prepare_and_confirm_native_record(
				&opts,
				true,
				&mut Cursor::new(b"no\n"),
				&mut diag
			),
			Err(pina_cli::verify_anchor::AnchorError::Verify(
				pina_cli::verification::VerifyError::ConfirmationRequired
			))
		));
		let denied_text = String::from_utf8_lossy(&diag);
		assert!(denied_text.contains("Verification record plan:"));
		assert!(denied_text.contains("https://github.com/pina-rs/pina"));
		assert!(denied_text.contains("Type `record`"));

		// Terminal with `record` succeeds and returns confirmed plan.
		diag.clear();
		let confirmed_plan = super::prepare_and_confirm_native_record(
			&opts,
			true,
			&mut Cursor::new(b"record\n"),
			&mut diag,
		)
		.unwrap();
		assert!(!confirmed_plan.is_export());

		// --yes bypasses interactive prompt even without terminal.
		opts.confirmed = true;
		let yes_plan = super::prepare_and_confirm_native_record(
			&opts,
			false,
			&mut Cursor::new(b""),
			&mut diag,
		)
		.unwrap();
		assert!(!yes_plan.is_export());

		// --export bypasses interactive prompt even without --yes or terminal.
		opts.confirmed = false;
		opts.export_authority = Some(String::new());
		opts.export_output = Some(tmp.path().join("out.tx"));
		let export_plan = super::prepare_and_confirm_native_record(
			&opts,
			false,
			&mut Cursor::new(b""),
			&mut diag,
		)
		.unwrap();
		assert!(export_plan.is_export());
	}

	#[test]
	fn snapshot_printing_emits_the_captured_surface() {
		for view in [
			SnapshotViewArg::Full,
			SnapshotViewArg::Light,
			SnapshotViewArg::Index,
		] {
			let json = render_cli_snapshot(view).unwrap_or_else(|error| panic!("render: {error}"));

			// Every view names the tool and describes at least one command, so a
			// silently empty or truncated capture cannot pass unnoticed.
			assert!(json.contains("\"name\": \"pina\""), "tool identity: {json}");
			assert!(json.contains("\"commands\""), "command surface: {json}");
		}
	}

	#[test]
	fn snapshot_unsaved_captures_print_instead_of_writing() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir: {error}"));

		let outcome = capture_cli_snapshot(SnapshotViewArg::Index, false, temp.path())
			.unwrap_or_else(|error| panic!("capture: {error}"));

		assert_eq!(
			outcome,
			SnapshotOutcome::Printed(render_cli_snapshot(SnapshotViewArg::Index).unwrap())
		);
		// An unsaved capture must not leave a baseline behind.
		assert!(!temp.path().join(CLI_SNAPSHOT_FILE).exists());
	}

	#[test]
	fn snapshot_saving_writes_a_reusable_baseline() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir: {error}"));

		let outcome = capture_cli_snapshot(SnapshotViewArg::Index, true, temp.path())
			.unwrap_or_else(|error| panic!("save: {error}"));
		let written = fs::read_to_string(temp.path().join(CLI_SNAPSHOT_FILE))
			.unwrap_or_else(|error| panic!("read baseline: {error}"));
		assert!(matches!(outcome, SnapshotOutcome::Saved(_)));
		// The saved file must be the same document the printing path emits, or
		// release automation would diff a baseline nobody can reproduce.
		assert_eq!(
			written,
			render_cli_snapshot(SnapshotViewArg::Index).unwrap()
		);

		// Re-saving over an existing baseline stays idempotent.
		let again = capture_cli_snapshot(SnapshotViewArg::Index, true, temp.path())
			.unwrap_or_else(|error| panic!("re-save: {error}"));
		assert_eq!(again, outcome);
	}

	#[test]
	fn snapshot_saving_reports_unwritable_baselines() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir: {error}"));
		// A file where the directory must be makes creation fail, which is the
		// same shape as an unwritable checkout.
		let blocked = temp.path().join("blocked");
		fs::write(&blocked, b"file").unwrap_or_else(|error| panic!("write blocking file: {error}"));

		let error = capture_cli_snapshot(SnapshotViewArg::Full, true, &blocked)
			.expect_err("an unwritable baseline directory must fail");
		assert!(
			error.contains("failed to create") || error.contains("failed to write"),
			"{error}"
		);
	}

	#[test]
	fn snapshot_reporting_covers_every_outcome() {
		let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir: {error}"));

		// Printing, saving, and failing each take a distinct reporting arm; a
		// panic here would mean one of them is unreachable.
		let printed = Ok(SnapshotOutcome::Printed("{}".to_owned()));
		report_snapshot(&printed);
		let saved = Ok(SnapshotOutcome::Saved(temp.path().join("pina.json")));
		report_snapshot(&saved);
		let failed: Result<SnapshotOutcome, String> = Err("boom".to_owned());
		report_snapshot(&failed);
	}
}

fn print_migration_statuses(statuses: &[pina_cli::migrations::MigrationStatus]) {
	for status in statuses {
		let publication = if status.publication_pending {
			"publication pending"
		} else if status.published {
			"published"
		} else {
			"draft"
		};
		if status.envelope {
			println!(
				"{} {} v{} ({publication}, {} version(s) remaining)",
				status.kind, status.rust_name, status.current_version, status.versions_remaining
			);
		} else {
			println!(
				"{} {} ({publication}, snapshot without envelope)",
				status.kind, status.rust_name
			);
		}
	}
}

/// Render one static CU estimate; a missing estimate names itself and prints
/// its reason once above the figures instead of on every ladder line.
fn render_static_cu(estimate: &pina_cli::migrations::StaticCuEstimate) -> String {
	match estimate {
		pina_cli::migrations::StaticCuEstimate::Estimated { estimated_cu, .. } => {
			format!("{estimated_cu} CU static")
		}
		pina_cli::migrations::StaticCuEstimate::Unavailable { .. } => "CU unavailable".to_owned(),
	}
}

/// Collect every distinct reason a CU figure could not be estimated.
fn static_cu_reasons(preview: &pina_cli::migrations::MigrationCostPreview) -> Vec<String> {
	let estimate_reason = |estimate: &pina_cli::migrations::StaticCuEstimate,
	                       reasons: &mut Vec<String>| {
		if let pina_cli::migrations::StaticCuEstimate::Unavailable { reason } = estimate
			&& !reasons.contains(reason)
		{
			reasons.push(reason.clone());
		}
	};
	let mut reasons = Vec::new();
	for contract in &preview.contracts {
		if let Some(ladder) = &contract.worst_case_ladder {
			estimate_reason(&ladder.static_cu, &mut reasons);
		}
	}
	for instruction in &preview.instructions {
		for ladder in &instruction.ladders {
			estimate_reason(&ladder.ladder.static_cu, &mut reasons);
		}
		estimate_reason(&instruction.static_cu, &mut reasons);
	}
	if let pina_cli::migrations::MostExpensiveTransaction::Identified { static_cu, .. } =
		&preview.most_expensive
	{
		estimate_reason(static_cu, &mut reasons);
	}

	reasons
}

fn print_most_expensive_transaction(transaction: &pina_cli::migrations::MostExpensiveTransaction) {
	match transaction {
		pina_cli::migrations::MostExpensiveTransaction::Identified {
			instruction_rust_name,
			account_ladders,
			steps,
			rent_deficit_lamports,
			static_cu,
			max_steps_instruction_rust_name,
			max_steps,
			..
		} => {
			println!(
				"  Most expensive touching transaction: {instruction_rust_name} \
				 ({account_ladders} ladder(s), {steps} step(s), ~{rent_deficit_lamports} \
				 lamports, {})",
				render_static_cu(static_cu)
			);
			println!(
				"  Longest worst-case ladder: {max_steps_instruction_rust_name} ({max_steps} \
				 step(s)); size `MAX_INLINE_STEPS` for this instruction"
			);
		}
		pina_cli::migrations::MostExpensiveTransaction::Unavailable { reason } => {
			println!("  Most expensive touching transaction: unavailable ({reason})");
		}
	}
}

/// Print the pre-deploy cost preview, mirroring the JSON field values.
fn print_migration_cost_preview(preview: &pina_cli::migrations::MigrationCostPreview) {
	println!();
	println!(
		"Cost preview (static planning estimate; rent ~{} lamports per grown byte)",
		preview.rent_lamports_per_byte
	);
	println!("  Ladder model: {}", preview.ladder_model);
	println!("  CU model: {}", preview.cu_model);
	for reason in static_cu_reasons(preview) {
		println!("  CU unavailable: {reason}");
	}
	if preview.contracts.is_empty() && preview.instructions.is_empty() {
		println!("  No migration-aware account or instruction contracts to estimate.");
		print_most_expensive_transaction(&preview.most_expensive);
		return;
	}
	for contract in &preview.contracts {
		print!(
			"  account {}: {} bytes now; a day-one account grows {} bytes and funds ~{} lamports",
			contract.rust_name,
			contract.current_size_bytes,
			contract.day_one_growth_bytes,
			contract.day_one_rent_deficit_lamports
		);
		if let Some(ladder) = &contract.worst_case_ladder {
			print!(
				"; worst-case ladder v{}->v{} ({} step(s), ~{} lamports, {})",
				ladder.from_version,
				ladder.to_version,
				ladder.steps,
				ladder.rent_deficit_lamports,
				render_static_cu(&ladder.static_cu)
			);
		}
		println!();
		for note in &contract.notes {
			println!("    note: {note}");
		}
	}
	for instruction in &preview.instructions {
		println!(
			"  instruction {} v{}: {} ladder(s), {} step(s), ~{} lamports, {}",
			instruction.rust_name,
			instruction.current_version,
			instruction.ladders.len(),
			instruction.total_steps,
			instruction.total_rent_deficit_lamports,
			render_static_cu(&instruction.static_cu)
		);
		for ladder in &instruction.ladders {
			println!(
				"    {} ({}) v{}->v{}: {} step(s), ~{} lamports, {}",
				ladder.account_rust_name,
				ladder.account_identity,
				ladder.ladder.from_version,
				ladder.ladder.to_version,
				ladder.ladder.steps,
				ladder.ladder.rent_deficit_lamports,
				render_static_cu(&ladder.ladder.static_cu)
			);
		}
		for note in &instruction.notes {
			println!("    note: {note}");
		}
	}
	print_most_expensive_transaction(&preview.most_expensive);
	if matches!(
		&preview.most_expensive,
		pina_cli::migrations::MostExpensiveTransaction::Identified { .. }
	) {
		println!("  Funding: {}", preview.lamport_budget_remedy);
	}
}

/// Print the human-readable form of a migrations inspect report.
pub fn print_inspect_report(report: &pina_cli::migrations::inspect::InspectReport) {
	if !report.exists {
		println!(
			"{} Account {} does not exist on chain (rpc: {}).",
			"⚠".yellow().bold(),
			report.address,
			report.rpc_url
		);
		return;
	}
	println!(
		"Account {} ({} bytes on chain, rpc: {})",
		report.address,
		report
			.data_len
			.map_or_else(|| "?".to_owned(), |len| len.to_string()),
		report.rpc_url
	);
	let Some(contract) = &report.contract else {
		println!(
			"{} No migration manifest contract matches this account's discriminator.",
			"⚠".yellow().bold()
		);
		return;
	};
	println!(
		"Contract {contract} ({})",
		report.rust_name.as_deref().unwrap_or("?")
	);
	match report.state {
		pina_cli::migrations::inspect::InspectState::Current => {
			println!(
				"{} Stored v{} matches the manifest's current version.",
				"✔".green(),
				report.stored_version.unwrap_or_default()
			);
		}
		pina_cli::migrations::inspect::InspectState::Future => {
			println!(
				"{} Stored v{} is newer than this checkout knows (current v{}); upgrade the \
				 client.",
				"✖".red().bold(),
				report.stored_version.unwrap_or_default(),
				report.current_version.unwrap_or_default()
			);
		}
		pina_cli::migrations::inspect::InspectState::Stale => {
			println!(
				"{} Stored v{} is stale; manifest current is v{} ({} pending hop(s)):",
				"⚠".yellow().bold(),
				report.stored_version.unwrap_or_default(),
				report.current_version.unwrap_or_default(),
				report.hops.len()
			);
			for hop in &report.hops {
				println!(
					"  v{} -> v{}: {} -> {} bytes, roughly {} lamports of rent",
					hop.from, hop.to, hop.byte_size_from, hop.byte_size_to, hop.rent_delta_lamports
				);
			}
			println!(
				"Route the reserved Migrate instruction (or rerun the touching transaction) to \
				 bring this account current."
			);
		}
		pina_cli::migrations::inspect::InspectState::UnknownContract => {
			println!(
				"{} The account data does not carry a decodable migration envelope.",
				"⚠".yellow().bold()
			);
		}
		pina_cli::migrations::inspect::InspectState::Empty => {}
	}
}

#[cfg(test)]
mod inspect_command_tests {
	use super::*;

	#[test]
	fn print_inspect_report_renders_every_state() {
		let address = "GJQcuWrT2f3f4KNuJcXhhwUa1ZQTYbxzzJ1hotzKu8hS";
		let report = pina_cli::migrations::inspect::InspectReport {
			address: address.to_owned(),
			rpc_url: "http://rpc".to_owned(),
			exists: false,
			data_len: None,
			contract: None,
			rust_name: None,
			stored_version: None,
			current_version: None,
			state: pina_cli::migrations::inspect::InspectState::Empty,
			hops: Vec::new(),
		};
		print_inspect_report(&report);

		let future = pina_cli::migrations::inspect::InspectReport {
			exists: true,
			data_len: Some(13),
			contract: Some("account:1:01".to_owned()),
			rust_name: Some("State".to_owned()),
			stored_version: Some(9),
			current_version: Some(2),
			state: pina_cli::migrations::inspect::InspectState::Future,
			hops: Vec::new(),
			..report
		};
		print_inspect_report(&future);

		let stale = pina_cli::migrations::inspect::InspectReport {
			state: pina_cli::migrations::inspect::InspectState::Stale,
			stored_version: Some(0),
			hops: vec![pina_cli::migrations::inspect::InspectHop {
				from: 0,
				to: 1,
				byte_size_from: 10,
				byte_size_to: 11,
				rent_delta_lamports: 6_960,
			}],
			..future
		};
		print_inspect_report(&stale);

		let current = pina_cli::migrations::inspect::InspectReport {
			state: pina_cli::migrations::inspect::InspectState::Current,
			stored_version: Some(2),
			..stale
		};
		print_inspect_report(&current);

		let unknown = pina_cli::migrations::inspect::InspectReport {
			state: pina_cli::migrations::inspect::InspectState::UnknownContract,
			contract: None,
			rust_name: None,
			stored_version: None,
			current_version: None,
			hops: Vec::new(),
			..current
		};
		print_inspect_report(&unknown);
	}
}

#[cfg(test)]
mod size_profile_tests {
	use pina_cli::build::SizeProfile;

	use super::size_profile;

	#[test]
	fn default_flags_select_the_production_profile() {
		assert_eq!(size_profile(false, false, false), SizeProfile::Production);
	}

	#[test]
	fn overflow_checks_flag_keeps_the_check() {
		assert_eq!(
			size_profile(false, false, true),
			SizeProfile::ProductionWithOverflowChecks
		);
	}

	#[test]
	fn no_lto_keeps_the_rest_of_the_production_profile() {
		// `--no-lto` drops LTO as a positive override so a manifest that sets
		// `lto = "fat"` is still turned off; every other override stays.
		assert_eq!(
			size_profile(true, false, false),
			SizeProfile::ProductionWithoutLto
		);
	}

	#[test]
	fn no_size_profile_skips_every_override() {
		// `--no-size-profile` leaves the program's own release profile alone.
		assert_eq!(size_profile(false, true, false), SizeProfile::None);
	}

	#[test]
	fn resolve_build_options_merges_cli_flags_and_pina_toml_build_config() {
		use std::path::PathBuf;

		use pina_cli::project::BuildConfig;

		use super::resolve_build_options;
		use crate::cli::BuildProfileArg;

		let mut cfg = BuildConfig::default();
		cfg.profile = Some("compact".to_owned());
		cfg.outlined_spines = true;
		cfg.max_stack_bytes = Some(3584);

		// Config defaults apply when CLI flags are omitted.
		let from_cfg = resolve_build_options(
			PathBuf::from("."),
			Vec::new(),
			false,
			None,
			false,
			None,
			false,
			false,
			false,
			false,
			&cfg,
		);
		assert_eq!(from_cfg.size_profile, SizeProfile::Compact);
		assert!(from_cfg.outlined_spines);
		assert_eq!(from_cfg.stack_limit, 3584);

		// Explicit CLI `--profile`, `--stack-limit`, and `--no-size-profile` override config.
		let cli_none = resolve_build_options(
			PathBuf::from("."),
			Vec::new(),
			false,
			Some(BuildProfileArg::None),
			false,
			Some(8192),
			true,
			false,
			false,
			false,
			&cfg,
		);
		assert_eq!(cli_none.size_profile, SizeProfile::None);
		assert_eq!(cli_none.stack_limit, 8192);
		assert!(cli_none.allow_stack_overflow);

		let cli_prod = resolve_build_options(
			PathBuf::from("."),
			Vec::new(),
			false,
			Some(BuildProfileArg::Production),
			false,
			None,
			false,
			false,
			false,
			true,
			&cfg,
		);
		assert_eq!(
			cli_prod.size_profile,
			SizeProfile::ProductionWithOverflowChecks
		);

		let cli_compact = resolve_build_options(
			PathBuf::from("."),
			Vec::new(),
			false,
			Some(BuildProfileArg::Compact),
			true,
			None,
			false,
			false,
			false,
			false,
			&BuildConfig::default(),
		);
		assert_eq!(cli_compact.size_profile, SizeProfile::Compact);
		assert!(cli_compact.outlined_spines);
		assert_eq!(
			cli_compact.stack_limit,
			pina_profile::DEFAULT_SBF_STACK_LIMIT
		);

		let no_size = resolve_build_options(
			PathBuf::from("."),
			Vec::new(),
			false,
			None,
			false,
			None,
			false,
			false,
			true,
			false,
			&cfg,
		);
		assert_eq!(no_size.size_profile, SizeProfile::None);

		let compact_with_switches = resolve_build_options(
			PathBuf::from("."),
			Vec::new(),
			false,
			Some(BuildProfileArg::Compact),
			false,
			None,
			false,
			true,
			false,
			true,
			&BuildConfig::default(),
		);
		assert_eq!(compact_with_switches.size_profile, SizeProfile::Compact);
		assert!(compact_with_switches.no_lto);
		assert!(compact_with_switches.overflow_checks);

		let cfg_compact_no_lto = resolve_build_options(
			PathBuf::from("."),
			Vec::new(),
			false,
			None,
			false,
			None,
			false,
			true,
			false,
			false,
			&cfg,
		);
		assert_eq!(cfg_compact_no_lto.size_profile, SizeProfile::Compact);
		assert!(cfg_compact_no_lto.no_lto);

		let default_no_lto = resolve_build_options(
			PathBuf::from("."),
			Vec::new(),
			false,
			None,
			false,
			None,
			false,
			true,
			false,
			false,
			&BuildConfig::default(),
		);
		assert_eq!(
			default_no_lto.size_profile,
			SizeProfile::ProductionWithoutLto
		);
		assert!(default_no_lto.no_lto);

		let mut none_cfg = BuildConfig::default();
		none_cfg.profile = Some("none".to_owned());
		let from_none_cfg = resolve_build_options(
			PathBuf::from("."),
			Vec::new(),
			false,
			None,
			false,
			None,
			false,
			false,
			false,
			false,
			&none_cfg,
		);
		assert_eq!(from_none_cfg.size_profile, SizeProfile::None);

		let default_cfg = resolve_build_options(
			PathBuf::from("."),
			Vec::new(),
			false,
			None,
			false,
			None,
			false,
			false,
			false,
			false,
			&BuildConfig::default(),
		);
		assert_eq!(default_cfg.size_profile, SizeProfile::Production);
	}
}

/// The flags `pina import` collected for one run.
struct ImportCommand<'a> {
	name: &'a str,
	program_id: &'a str,
	idl: Option<&'a Path>,
	url: Option<&'a str>,
	cluster: &'a str,
	output: Option<&'a Path>,
	mode: pina_cli::GenerationMode,
	npx: &'a str,
	skip_unsupported_instructions: bool,
}

/// Imports a foreign program's IDL as a CPI crate and stamps its provenance.
fn run_import(command: &ImportCommand<'_>) {
	use pina_cli::import_idl::ImportOptions;
	use pina_cli::import_idl::ImportSource;

	let ImportCommand {
		name,
		program_id,
		idl,
		url,
		cluster,
		output,
		mode,
		npx,
		skip_unsupported_instructions,
	} = *command;

	let output = output.map_or_else(|| PathBuf::from("clients/cpi"), Path::to_path_buf);
	let outcome = ImportSource::select(
		idl.map(Path::to_path_buf),
		url.map(str::to_string),
		cluster,
		program_id,
	)
	.and_then(|source| {
		let options = ImportOptions {
			name: name.to_string(),
			program_id: program_id.to_string(),
			source,
			output: output.clone(),
			mode,
			npx: npx.to_string(),
			skip_unsupported_instructions,
		};
		pina_cli::import_idl::import_idl(&options)
	})
	.unwrap_or_else(|error| {
		eprintln!("{} {error}", "Error".red().bold());
		std::process::exit(1);
	});

	let state = if outcome.changed {
		"Imported".green().bold().to_string()
	} else {
		"Already up to date".green().to_string()
	};
	println!(
		"{state} {name} -> {}\n  IDL sha256: {}\n  source: {}",
		outcome.crate_dir.display(),
		outcome.idl_sha256,
		outcome.source
	);
}

#[cfg(test)]
mod docs_render_tests {
	use super::*;

	struct FailingWriter {
		fail_write: bool,
		fail_flush: bool,
	}

	impl Write for FailingWriter {
		fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
			if self.fail_write {
				return Err(std::io::Error::other("write failed"));
			}
			Ok(buf.len())
		}

		fn flush(&mut self) -> std::io::Result<()> {
			if self.fail_flush {
				return Err(std::io::Error::other("flush failed"));
			}
			Ok(())
		}
	}

	#[test]
	fn render_docs_to_handles_terminal_and_non_terminal_outputs() {
		let mut piped = Vec::new();
		render_docs_to(&mut piped, "# Title\nBody", false).expect("piped render");
		assert_eq!(String::from_utf8_lossy(&piped), "# Title\nBody\n");

		let mut piped_with_nl = Vec::new();
		render_docs_to(&mut piped_with_nl, "# Title\n", false).expect("piped render with nl");
		assert_eq!(String::from_utf8_lossy(&piped_with_nl), "# Title\n");

		let mut tty = Vec::new();
		render_docs_to(&mut tty, "# Title\nBody\n", true).expect("tty render");
		let tty_text = String::from_utf8_lossy(&tty);
		assert!(tty_text.contains("Title"));
		assert!(tty_text.contains("Body"));

		let mut write_err = FailingWriter {
			fail_write: true,
			fail_flush: false,
		};
		assert!(render_docs_to(&mut write_err, "# Title", false).is_err());
		assert!(render_docs_to(&mut write_err, "# Title", true).is_err());

		let mut ok_writer = FailingWriter {
			fail_write: false,
			fail_flush: false,
		};
		render_docs_to(&mut ok_writer, "# Title\n", false).expect("ok writer render");

		let mut flush_err = FailingWriter {
			fail_write: false,
			fail_flush: true,
		};
		assert!(render_docs_to(&mut flush_err, "# Title\n", false).is_err());
	}
}

#[cfg(test)]
mod tools_command_render_tests {
	use super::*;

	#[test]
	fn selects_and_renders_managed_tool_outcomes_and_statuses() {
		assert!(selected_managed_tools(&[], false).is_empty());
		assert!(selected_managed_tools(&[ManagedToolArg::Surfpool], true).is_empty());
		assert_eq!(
			selected_managed_tools(&[ManagedToolArg::Surfpool], false),
			vec![pina_cli::tools::ManagedTool::Surfpool]
		);

		let rendered_install = render_tool_install_outcomes(&[
			pina_cli::tools::InstallOutcome {
				tool: pina_cli::tools::ManagedTool::Surfpool,
				version: pina_cli::tools::SURFPOOL_VERSION,
				path: PathBuf::from("/cache/1.8.0/surfpool"),
				status: pina_cli::tools::InstallStatus::Installed,
			},
			pina_cli::tools::InstallOutcome {
				tool: pina_cli::tools::ManagedTool::Surfpool,
				version: pina_cli::tools::SURFPOOL_VERSION,
				path: PathBuf::from("/cache/1.8.0/surfpool"),
				status: pina_cli::tools::InstallStatus::AlreadyInstalled,
			},
		]);
		assert!(rendered_install.contains("Installed surfpool"));
		assert!(rendered_install.contains("already installed"));

		let managed_rendered = render_tool_statuses(&[pina_cli::tools::ToolStatus {
			name: "surfpool",
			pinned_version: pina_cli::tools::SURFPOOL_VERSION,
			managed_path: Some(PathBuf::from("/cache/1.8.0/surfpool")),
			installed: true,
			active_path: Some(PathBuf::from("/cache/1.8.0/surfpool")),
			origin: Some(pina_cli::tools::ToolOrigin::ManagedCache),
		}]);
		assert!(managed_rendered.contains("installed"));
		assert!(managed_rendered.contains("managed cache"));
		assert!(!managed_rendered.contains("note:"));

		let path_rendered = render_tool_statuses(&[pina_cli::tools::ToolStatus {
			name: "surfpool",
			pinned_version: pina_cli::tools::SURFPOOL_VERSION,
			managed_path: Some(PathBuf::from("/cache/1.8.0/surfpool")),
			installed: false,
			active_path: Some(PathBuf::from("/usr/bin/surfpool")),
			origin: Some(pina_cli::tools::ToolOrigin::Path),
		}]);
		assert!(path_rendered.contains("not installed"));
		assert!(path_rendered.contains("PATH"));
		assert!(path_rendered.contains("note:"));
		assert!(path_rendered.contains("pina tools install surfpool"));

		let missing_rendered = render_tool_statuses(&[pina_cli::tools::ToolStatus {
			name: "surfpool",
			pinned_version: pina_cli::tools::SURFPOOL_VERSION,
			managed_path: None,
			installed: false,
			active_path: None,
			origin: None,
		}]);
		assert!(missing_rendered.contains("unavailable"));
		assert!(missing_rendered.contains("missing (run `pina tools install surfpool`)"));

		let mut buffer = Vec::new();
		assert!(write_os_str_line(&mut buffer, std::ffi::OsStr::new("/tmp/surfpool")).is_ok());
		assert_eq!(buffer, b"/tmp/surfpool\n");

		#[cfg(unix)]
		{
			use std::os::unix::ffi::OsStringExt;

			let mut raw = Vec::new();
			let non_utf8 = std::ffi::OsString::from_vec(vec![b'/', b't', b'm', b'p', b'/', 0xff]);
			assert!(write_os_str_line(&mut raw, &non_utf8).is_ok());
			assert_eq!(raw, b"/tmp/\xff\n");
		}
	}
}

#[cfg(test)]
mod native_verify_command_render_tests {
	use pina_cli::verification::ElfSummary;
	use pina_cli::verification::NativeCheckReport;

	use super::*;

	fn sample_report(matched: bool, is_buffer: bool) -> NativeCheckReport {
		NativeCheckReport {
			schema_version: pina_cli::verification::NATIVE_CHECK_SCHEMA_VERSION.to_owned(),
			cluster: "mainnet".to_owned(),
			target: "11111111111111111111111111111111".to_owned(),
			is_buffer,
			matched,
			loader: "bpf_loader_upgradeable".to_owned(),
			local_hash: "a".repeat(64),
			deployed_hash: if matched {
				"a".repeat(64)
			} else {
				"b".repeat(64)
			},
			programdata_address: Some("SysvarRent111111111111111111111111111111111".to_owned()),
			deployed_slot: Some(42),
			upgrade_authority: Some("SysvarC1ock11111111111111111111111111111111".to_owned()),
			mutable: true,
			local_elf: ElfSummary {
				size_bytes: 128,
				trimmed_size_bytes: 100,
				sbpf_version: 3,
			},
			deployed_elf: ElfSummary {
				size_bytes: 256,
				trimmed_size_bytes: 100,
				sbpf_version: 3,
			},
		}
	}

	#[test]
	fn formats_native_check_reports_for_text_and_json() {
		let matched = sample_report(true, false);
		let rendered_match = format_native_check_report(&matched, false);
		assert!(rendered_match.contains("Program executable matches"));
		assert!(rendered_match.contains("Target    11111111111111111111111111111111"));
		assert!(rendered_match.contains("Cluster   mainnet"));
		assert!(rendered_match.contains("Loader    bpf_loader_upgradeable"));
		assert!(rendered_match.contains("Data      SysvarRent111111111111111111111111111111111"));
		assert!(rendered_match.contains("Slot      42"));
		assert!(rendered_match.contains("Authority SysvarC1ock11111111111111111111111111111111"));
		assert!(rendered_match.contains("SBPF      v3"));
		assert!(rendered_match.contains(&format!("Hash      {}", "a".repeat(64))));

		let json = format_native_check_report(&matched, true);
		let parsed: serde_json::Value =
			serde_json::from_str(&json).unwrap_or_else(|error| panic!("parse json: {error}"));
		assert_eq!(parsed["schemaVersion"], "1.0.0");
		assert_eq!(parsed["matched"], true);
		assert_eq!(parsed["deployedElf"]["sbpfVersion"], 3);

		let mut immutable_buffer = sample_report(false, true);
		immutable_buffer.programdata_address = None;
		immutable_buffer.deployed_slot = None;
		immutable_buffer.upgrade_authority = None;
		immutable_buffer.mutable = false;
		let rendered_mismatch = format_native_check_report(&immutable_buffer, false);
		assert!(rendered_mismatch.contains("Buffer executables differ"));
		assert!(rendered_mismatch.contains("Authority immutable"));
		assert!(rendered_mismatch.contains(&format!("Local     {}", "a".repeat(64))));
		assert!(rendered_mismatch.contains(&format!("Deployed  {}", "b".repeat(64))));
		assert!(!rendered_mismatch.contains("Data "));
		assert!(!rendered_mismatch.contains("Slot "));

		let mut mutable_no_auth = immutable_buffer;
		mutable_no_auth.mutable = true;
		let rendered_no_auth = format_native_check_report(&mutable_no_auth, false);
		assert!(rendered_no_auth.contains("Authority none"));
	}

	#[test]
	fn resolves_rehearse_network_from_environments_and_overrides() {
		let temp = tempfile::TempDir::new().unwrap_or_else(|e| panic!("tempdir: {e}"));
		let root = temp.path();
		fs::create_dir_all(root.join("src")).unwrap();
		fs::write(
			root.join("Cargo.toml"),
			"[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
		)
		.unwrap();
		fs::write(root.join("src/lib.rs"), "").unwrap();
		fs::write(
			root.join("pina.toml"),
			r#"
[project]
program = "."

[environments.main]
cluster = "mainnet"

[environments.dev]
cluster = "devnet"

[environments.test]
cluster = "testnet"

[environments.custom]
cluster = "http://127.0.0.1:8899"

[environments.empty]
"#,
		)
		.unwrap();

		assert!(matches!(
			resolve_rehearse_network(root, Some("main"), None, None).unwrap(),
			pina_cli::rehearse::RehearseNetwork::Cluster(
				pina_cli::rehearse::RehearseCluster::Mainnet
			)
		));
		assert!(matches!(
			resolve_rehearse_network(root, Some("dev"), None, None).unwrap(),
			pina_cli::rehearse::RehearseNetwork::Cluster(
				pina_cli::rehearse::RehearseCluster::Devnet
			)
		));
		assert!(matches!(
			resolve_rehearse_network(root, Some("test"), None, None).unwrap(),
			pina_cli::rehearse::RehearseNetwork::Cluster(
				pina_cli::rehearse::RehearseCluster::Testnet
			)
		));
		assert!(matches!(
			resolve_rehearse_network(root, Some("custom"), None, None).unwrap(),
			pina_cli::rehearse::RehearseNetwork::RpcUrl(_)
		));
		// Explicit --network / --rpc-url overrides --env.
		assert!(matches!(
			resolve_rehearse_network(root, Some("main"), Some(SurfpoolCluster::Devnet), None)
				.unwrap(),
			pina_cli::rehearse::RehearseNetwork::Cluster(
				pina_cli::rehearse::RehearseCluster::Devnet
			)
		));
		assert!(matches!(
			resolve_rehearse_network(
				root,
				Some("main"),
				None,
				Some("http://127.0.0.1:8899".to_owned()),
			)
			.unwrap(),
			pina_cli::rehearse::RehearseNetwork::RpcUrl(_)
		));
		assert!(resolve_rehearse_network(root, Some("empty"), None, None).is_err());
		assert!(resolve_rehearse_network(root, Some("missing"), None, None).is_err());
		assert!(resolve_rehearse_network(&root.join("nope"), Some("main"), None, None).is_err());
		assert!(resolve_rehearse_network(root, None, None, None).is_err());
	}
}
