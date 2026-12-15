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
	/// Requires `assert_canonical_bump()` before validation-only code accepts a
	/// PDA with `assert_seeds_with_bump()` in an instruction path.
	///
	/// ### Why is this bad?
	///
	/// Accepting an arbitrary valid bump can create multiple addresses for one
	/// logical seed namespace and break uniqueness assumptions.
	/// `CreateProgramAccountWithBump` and `CreateProgramAccount` validate
	/// canonicality internally and do not require either assertion before
	/// invocation. `CreateProgramAccountWithUncheckedBump` and
	/// `AllocateAccountWithNonCanonicalBump` deliberately do not: use them only
	/// where several addresses per namespace are acceptable.
	///
	/// Generated `assert_seeds()` and `assert_stored_bump()` validate the
	/// account and read its declared bump field at runtime. Their guarantee
	/// does not depend on this lint inferring an argument's provenance.
	pub REQUIRE_CANONICAL_BUMP_BEFORE_PDA_WRITE,
	Deny,
	"explicit PDA bumps must be proven canonical before use"
}

impl<'tcx> LateLintPass<'tcx> for RequireCanonicalBumpBeforePdaWrite {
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
			|| !shared::def_path_matches(&def_path, &["process", "instruction"])
		{
			return;
		}

		let facts = shared::cached_function_facts(cx, body);
		for (index, call) in facts.calls.iter().enumerate() {
			if call.method != "assert_seeds_with_bump" {
				continue;
			}

			let has_canonical_check = shared::has_prior_method_with_receiver_match(
				&facts.calls,
				index,
				&["assert_canonical_bump", "assert_seeds"],
				&call.receiver,
			);
			if has_canonical_check {
				continue;
			}

			diagnostics::emit(cx, REQUIRE_CANONICAL_BUMP_BEFORE_PDA_WRITE, |diag| {
				diag.span(call.span);
				diag.primary_message(
					"explicit PDA bump used without first proving the canonical address",
				);
				diag.help(
					"call `account.assert_canonical_bump(seeds, program_id)?` before using an \
					 explicit bump in validation-only code, use `assert_seeds()`, or let \
					 `CreateProgramAccountWithBump` validate the canonical bump; \
					 `CreateProgramAccountWithUncheckedBump` and \
					 `AllocateAccountWithNonCanonicalBump` skip that check on purpose",
				);
				diag.help(shared::CONTROL_FLOW_LIMITATION_HELP);
			});
		}
	}
}
