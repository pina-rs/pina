extern crate rustc_hir;
extern crate rustc_span;

use rustc_hir::intravisit::FnKind;
use rustc_lint::LateContext;
use rustc_lint::LateLintPass;

use crate::diagnostics;
use crate::shared;

crate::declare_late_lint! {
	/// ### What it does
	///
	/// Warns when seed-heavy example code does not make its byte-string namespaces and discriminator markers obvious.
	///
	/// ### Why is this bad?
	///
	/// Explicit discriminator and seed naming patterns make Pina examples easier to audit and easier for the IDL
	/// extractor to understand.
	///
	/// ### Example
	///
	/// ```ignore
	/// const SEED_CONFIG: &[u8] = b"config";
	/// ```
	pub REQUIRE_EXPLICIT_DISCRIMINATORS_AND_SEED_NAMESPACES,
	Warn,
	"seed-based example code should use explicit byte-string namespaces and visible discriminator markers"
}

impl Default for RequireExplicitDiscriminatorsAndSeedNamespaces {
	fn default() -> Self {
		Self
	}
}

impl<'tcx> LateLintPass<'tcx> for RequireExplicitDiscriminatorsAndSeedNamespaces {
	fn check_fn(
		&mut self,
		cx: &LateContext<'tcx>,
		_: FnKind<'tcx>,
		_: &'tcx rustc_hir::FnDecl<'tcx>,
		body: &'tcx rustc_hir::Body<'tcx>,
		_: rustc_span::Span,
		def_id: rustc_hir::def_id::LocalDefId,
	) {
		let def_path = shared::cached_def_path_str(cx, def_id.to_def_id());
		if shared::should_skip_def_path(&def_path)
			|| !shared::def_path_matches(
				&def_path,
				&["process_instruction", "process", "instruction", "account"],
			) {
			return;
		}

		let facts = shared::cached_function_facts(cx, body);
		let has_named_seed_constant = facts.paths.iter().any(|path| {
			path.rsplit("::").next().is_some_and(|name| {
				name == "SEED" || name.starts_with("SEED_") || name.ends_with("_SEED")
			})
		});
		let uses_generated_seed_builder = facts.calls.iter().any(|call| {
			call.is_type_relative
				&& matches!(
					call.method.as_str(),
					"seeds" | "assert_seeds" | "assert_canonical_bump" | "assert_seeds_with_bump"
				)
		});
		let seed_assertion = facts.calls.iter().find(|call| {
			call.method == "assert_seeds"
				|| call.method == "assert_canonical_bump"
				|| call.method == "assert_seeds_with_bump"
		});
		if !facts.has_byte_string
			&& !has_named_seed_constant
			&& !uses_generated_seed_builder
			&& let Some(seed_assertion) = seed_assertion
		{
			diagnostics::emit(
				cx,
				REQUIRE_EXPLICIT_DISCRIMINATORS_AND_SEED_NAMESPACES,
				|diag| {
					diag.span(seed_assertion.span);
					diag.primary_message(
						"seed-based example code should use explicit byte-string namespaces and \
						 visible discriminator markers",
					);
					diag.help(
						"use byte-string seed prefixes such as `b\"config\"` and keep \
						 `#[discriminator]` / `#[instruction(...)]` annotations explicit",
					);
				},
			);
		}
	}
}
