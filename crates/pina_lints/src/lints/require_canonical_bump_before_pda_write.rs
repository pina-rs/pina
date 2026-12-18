extern crate rustc_hir;
extern crate rustc_middle;
extern crate rustc_span;

use std::collections::HashSet;

use rustc_hir::intravisit::FnKind;
use rustc_lint::LateContext;
use rustc_lint::LateLintPass;
use rustc_middle::mir;
use rustc_middle::mir::BasicBlock;
use rustc_middle::mir::Local;
use rustc_middle::mir::Statement;
use rustc_middle::mir::Terminator;
use rustc_middle::mir::TerminatorKind;
use rustc_middle::ty::TyCtxt;
use rustc_middle::ty::TypingEnv;
use rustc_span::Span;

use crate::diagnostics;
use crate::lints::mir_analysis;
use crate::lints::mir_analysis::ForwardTransfer;
use crate::lints::mir_analysis::MirPlace;
use crate::lints::mir_analysis::ProofState;

crate::declare_late_lint! {
	/// ### What it does
	///
	/// Requires `assert_canonical_bump()` (or `assert_seeds()`) to succeed on
	/// every path before validation-only code accepts an explicit PDA bump with
	/// `assert_seeds_with_bump()`.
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

struct CanonicalBumpTransfer<'tcx> {
	tcx: TyCtxt<'tcx>,
	body: &'tcx mir::Body<'tcx>,
	typing_env: TypingEnv<'tcx>,
	named_locals: HashSet<Local>,
}

impl<'tcx> ForwardTransfer<'tcx> for CanonicalBumpTransfer<'tcx> {
	type State = ProofState;

	fn join(&self, into: &mut Self::State, incoming: &Self::State) {
		into.intersect_with(incoming);
	}

	fn transfer_statement(&self, statement: &Statement<'tcx>, state: &mut Self::State) {
		state.transfer_statement(self.tcx, self.typing_env, &self.named_locals, statement);
	}

	fn transfer_terminator(
		&self,
		_bb: BasicBlock,
		terminator: &Terminator<'tcx>,
		state: &Self::State,
	) -> Vec<(BasicBlock, Self::State)> {
		if let TerminatorKind::Call {
			func,
			args,
			destination,
			target: Some(target),
			..
		} = &terminator.kind
			&& let Some(callee) = mir_analysis::call_callee(self.tcx, self.body, func)
			&& matches!(
				self.tcx.item_name(callee).as_str(),
				"assert_canonical_bump" | "assert_seeds"
			) {
			let mut next = state.clone();
			if let Some(dest) = MirPlace::from_mir(*destination) {
				next.invalidate(&dest);
				if let Some(receiver) = args
					.first()
					.and_then(|arg| state.resolve_operand(&arg.node))
				{
					next.pending_proofs.insert(dest, receiver);
				}
			}
			return vec![(*target, next)];
		}

		state.transfer_terminator(self.tcx, self.body, terminator)
	}
}

impl<'tcx> LateLintPass<'tcx> for RequireCanonicalBumpBeforePdaWrite {
	fn check_fn(
		&mut self,
		cx: &LateContext<'tcx>,
		_: FnKind<'tcx>,
		_: &'tcx rustc_hir::FnDecl<'tcx>,
		_: &'tcx rustc_hir::Body<'tcx>,
		_: Span,
		def_id: rustc_hir::def_id::LocalDefId,
	) {
		if mir_analysis::should_skip_fn(cx, def_id) {
			return;
		}
		let Some(body) = mir_analysis::mir_body(cx.tcx, def_id) else {
			return;
		};
		let transfer = CanonicalBumpTransfer {
			tcx: cx.tcx,
			body,
			typing_env: TypingEnv::post_analysis(cx.tcx, def_id.to_def_id()),
			named_locals: mir_analysis::named_locals(body),
		};
		let entry_states = mir_analysis::solve_forward(body, &transfer);
		let mut emitted = HashSet::new();

		for (bb, data) in body.basic_blocks.iter_enumerated() {
			let Some(mut state) = entry_states[bb.as_usize()].clone() else {
				continue;
			};
			for stmt in &data.statements {
				transfer.transfer_statement(stmt, &mut state);
			}
			let term = data.terminator();
			let TerminatorKind::Call { func, args, .. } = &term.kind else {
				continue;
			};
			let Some(callee) = mir_analysis::call_callee(cx.tcx, body, func) else {
				continue;
			};
			if cx.tcx.item_name(callee).as_str() != "assert_seeds_with_bump" {
				continue;
			}
			let verified = args
				.first()
				.and_then(|arg| state.resolve_operand(&arg.node))
				.is_some_and(|receiver| state.verified.contains(&receiver));
			if verified {
				continue;
			}
			let span = mir_analysis::call_span(term.source_info.span);
			if emitted.insert(span) {
				diagnostics::emit(cx, REQUIRE_CANONICAL_BUMP_BEFORE_PDA_WRITE, |diag| {
					diag.span(span);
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
				});
			}
		}
	}
}
