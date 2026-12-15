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
	/// Warns when an on-chain instruction handler uses Instructions-sysvar
	/// introspection (`assert_current_instruction_program_id`,
	/// `assert_preceding_instruction_program_id`, `has_instruction_before`,
	/// `has_instruction_after`, `with_instruction_at`,
	/// `with_preceding_instruction`, `get_instruction_program_id`,
	/// `get_preceding_instruction_program_id`,
	/// `hash_instructions_sysvar_excluding`,
	/// `hash_instructions_sysvar_excluding_ix_data`,
	/// `hash_instructions_sysvar_excluding_current_ix_data`, or
	/// `Instructions::try_from`) without also verifying the runtime call-stack
	/// height (`assert_top_level_instruction`, `is_top_level_instruction`,
	/// `get_stack_height`, or `sol_get_stack_height`).
	///
	/// ### Why is this bad?
	///
	/// The Instructions sysvar exposes only top-level transaction instructions
	/// and does not record CPI stack depth. A nested or self-CPI frame sees the
	/// parent transaction's instructions and can spoof companion precompile or
	/// post-quantum verifier authorization unless `sol_get_stack_height` proves
	/// top-level execution.
	///
	/// ### Example
	///
	/// ```ignore
	/// pina::introspection::assert_top_level_instruction()?;
	/// pina::introspection::assert_preceding_instruction_program_id(
	///     self.instructions,
	///     &VERIFIER_PROGRAM_ID,
	/// )?;
	/// ```
	pub REQUIRE_STACK_HEIGHT_FOR_SYSVAR_AUTH,
	Warn,
	"Instructions-sysvar introspection should be paired with a stack-height check"
}

const TARGET_NEEDLES: &[&str] = &[
	"process",
	"process_instruction",
	"try_from_account_infos",
	"instruction",
];

const SYSVAR_INTROSPECTION_CALLS: &[&str] = &[
	"assert_current_instruction_program_id",
	"assert_preceding_instruction_program_id",
	"get_instruction_program_id",
	"get_preceding_instruction_program_id",
	"has_instruction_before",
	"has_instruction_after",
	"hash_instructions_sysvar_excluding",
	"hash_instructions_sysvar_excluding_ix_data",
	"hash_instructions_sysvar_excluding_current_ix_data",
	"with_instruction_at",
	"with_preceding_instruction",
	"Instructions::try_from",
];

const STACK_HEIGHT_GUARDS: &[&str] = &[
	"assert_top_level_instruction",
	"is_top_level_instruction",
	"get_stack_height",
	"sol_get_stack_height",
];

fn matches_any_call(call: &shared::CallInfo, needles: &[&str]) -> bool {
	needles.contains(&call.method.as_str())
		|| call
			.path
			.as_deref()
			.is_some_and(|path| needles.iter().any(|needle| path.ends_with(needle)))
		|| call
			.def_path
			.as_deref()
			.is_some_and(|path| needles.iter().any(|needle| path.ends_with(needle)))
}

impl<'tcx> LateLintPass<'tcx> for RequireStackHeightForSysvarAuth {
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
			|| !shared::def_path_matches(&def_path, TARGET_NEEDLES)
		{
			return;
		}

		let facts = shared::cached_function_facts(cx, body);
		let has_stack_height_guard = facts
			.calls
			.iter()
			.any(|call| matches_any_call(call, STACK_HEIGHT_GUARDS));
		if has_stack_height_guard {
			return;
		}

		for call in &facts.calls {
			if !matches_any_call(call, SYSVAR_INTROSPECTION_CALLS) {
				continue;
			}

			diagnostics::emit(cx, REQUIRE_STACK_HEIGHT_FOR_SYSVAR_AUTH, |diag| {
				diag.span(call.span);
				diag.primary_message(
					"Instructions-sysvar introspection without a call-stack height check can be \
					 bypassed via self-CPI or nested CPI",
				);
				diag.help(
					"call `pina::introspection::assert_top_level_instruction()?` before trusting \
					 Instructions-sysvar entries for authorization",
				);
			});
		}
	}
}
