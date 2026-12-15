#![allow(missing_docs)]

mod cli;
mod commands;
mod idl_command;

use clap::Parser;

use crate::cli::Cli;

/// Stack for the CLI worker thread on Windows.
///
/// Clap builds the whole command tree and renders help before parsing, and
/// Windows gives a process's main thread 1 MiB by default. An unoptimized build
/// exhausts that while rendering this command surface, which surfaces as exit
/// code `0xC00000FD` instead of a diagnostic.
#[cfg(windows)]
const CLI_STACK_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
enum FastAction {
	Version,
	Docs(Option<String>),
	VerifySchema(String),
	VerifyToolchains { json: bool },
}

fn match_fast_action<I, S>(args: I) -> Option<FastAction>
where
	I: IntoIterator<Item = S>,
	S: Into<std::ffi::OsString>,
{
	let mut iter = args.into_iter().map(Into::into);
	let _program = iter.next();
	let first = iter.next()?;
	let second = iter.next();
	let third = iter.next();
	if iter.next().is_some() {
		return None;
	}

	if second.is_none() && (first == "--version" || first == "-V") {
		return Some(FastAction::Version);
	}

	if first == "docs" && third.is_none() {
		return match second {
			None => Some(FastAction::Docs(None)),
			Some(topic) => {
				let topic = topic.into_string().ok()?;
				(!topic.starts_with('-')).then_some(FastAction::Docs(Some(topic)))
			}
		};
	}

	if first == "verify" {
		let subcommand = second?;
		if subcommand == "schema" {
			let document = third?.into_string().ok()?;
			return (!document.starts_with('-')).then_some(FastAction::VerifySchema(document));
		}
		if subcommand == "toolchains" {
			return match third {
				None => Some(FastAction::VerifyToolchains { json: false }),
				Some(flag) if flag == "--json" => Some(FastAction::VerifyToolchains { json: true }),
				Some(_) => None,
			};
		}
	}

	None
}

/// Parses the command surface and runs the requested command.
///
/// Fast-paths trivial invocations (`--version`, `-V`, `docs [topic]`,
/// `verify schema <doc>`, `verify toolchains [--json]`) before constructing
/// the full Clap command tree.
fn main() {
	match match_fast_action(std::env::args_os()) {
		Some(FastAction::Version) => println!("pina {}", env!("CARGO_PKG_VERSION")),
		Some(FastAction::Docs(topic)) => commands::run_docs(topic.as_deref()),
		Some(FastAction::VerifySchema(document)) => {
			commands::run_verify_schema(Some(&document), None, false);
		}
		Some(FastAction::VerifyToolchains { json }) => {
			commands::run_verify_toolchains(None, json);
		}
		None => run_clap(),
	}
}

/// On Windows this runs on a worker thread with a reserved stack, because the
/// platform's 1 MiB main-thread default is smaller than parsing this command
/// surface needs. Elsewhere the main thread already reserves enough (8 MiB is
/// the common ulimit), so the CLI starts directly and keeps its startup cost.
#[cfg(not(windows))]
fn run_clap() {
	commands::run(Cli::parse());
}

#[cfg(windows)]
fn run_clap() {
	let cli = std::thread::Builder::new()
		.stack_size(CLI_STACK_BYTES)
		.spawn(|| commands::run(Cli::parse()))
		.unwrap_or_else(|error| {
			eprintln!("failed to start the CLI thread: {error}");
			std::process::exit(1);
		});

	if cli.join().is_err() {
		// The worker already printed its panic; exit non-zero so a caller cannot
		// mistake a failed run for a successful one.
		std::process::exit(101);
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn match_fast_action_handles_supported_and_fallback_invocations() {
		assert_eq!(match_fast_action(["pina"]), None);
		assert_eq!(
			match_fast_action(["pina", "--version"]),
			Some(FastAction::Version)
		);
		assert_eq!(match_fast_action(["pina", "-V"]), Some(FastAction::Version));
		assert_eq!(match_fast_action(["pina", "--version", "extra"]), None);
		assert_eq!(
			match_fast_action(["pina", "docs"]),
			Some(FastAction::Docs(None))
		);
		assert_eq!(
			match_fast_action(["pina", "docs", "pina-overview"]),
			Some(FastAction::Docs(Some("pina-overview".to_owned())))
		);
		assert_eq!(match_fast_action(["pina", "docs", "--help"]), None);
		assert_eq!(match_fast_action(["pina", "docs", "a", "b"]), None);
		assert_eq!(match_fast_action(["pina", "--help"]), None);
		assert_eq!(
			match_fast_action(["pina", "verify", "schema", "verdict"]),
			Some(FastAction::VerifySchema("verdict".to_owned()))
		);
		assert_eq!(
			match_fast_action(["pina", "verify", "schema", "--list"]),
			None
		);
		assert_eq!(match_fast_action(["pina", "verify", "schema"]), None);
		assert_eq!(
			match_fast_action(["pina", "verify", "schema", "verdict", "--version"]),
			None
		);
		assert_eq!(
			match_fast_action(["pina", "verify", "toolchains"]),
			Some(FastAction::VerifyToolchains { json: false })
		);
		assert_eq!(
			match_fast_action(["pina", "verify", "toolchains", "--json"]),
			Some(FastAction::VerifyToolchains { json: true })
		);
		assert_eq!(
			match_fast_action(["pina", "verify", "toolchains", "--help"]),
			None
		);
		assert_eq!(
			match_fast_action(["pina", "verify", "toolchains", "--json", "extra"]),
			None
		);
		assert_eq!(match_fast_action(["pina", "verify", "check"]), None);
		assert_eq!(match_fast_action(["pina", "verify"]), None);
	}
}
