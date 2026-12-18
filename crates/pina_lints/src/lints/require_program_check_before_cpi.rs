extern crate rustc_hir;
extern crate rustc_middle;
extern crate rustc_span;

use std::collections::HashSet;

use rustc_hir::Expr;
use rustc_hir::ExprKind;
use rustc_hir::Node;
use rustc_hir::def::DefKind;
use rustc_hir::def::Res;
use rustc_hir::def_id::DefId;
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
	/// Warns when `.invoke_with_unverified_program()` or
	/// `.invoke_signed_with_unverified_program()` is called with a dynamic
	/// program address that has not passed
	/// `assert_address()`, `assert_addresses()`, or `assert_program()` on the
	/// same account within the same function against a compile-time program ID.
	/// The resolved Pina assertion must succeed on every continuing path without
	/// a success-side callback. The lint also rejects taking either unverified CPI
	/// method as a function value.
	///
	/// ### Why is this bad?
	///
	/// A dynamic program argument controls the CPI target. Without verifying
	/// that exact argument, an attacker can substitute a malicious program.
	/// Discarding the assertion `Result`, inspecting failure, or checking only
	/// one branch does not establish a proof. Success-side adapters such as
	/// `map()`, `and_then()`, and `inspect()` do not establish a proof because
	/// their callbacks can replace the validated binding before execution
	/// continues. An instruction argument is not a trusted expected ID: comparing
	/// two attacker-controlled values proves consistency, not authenticity. An
	/// immutable static whose type contains interior mutability, for example
	/// `Mutex<Pubkey>`, can equally be rewritten at runtime, so it is not trusted
	/// provenance either. Consts are held to the same standard: a const of
	/// reference type can alias an interior-mutable static, laundering the
	/// static past the check. Assignments, mutable borrows, and methods that
	/// take the validated binding through `&mut self` invalidate the earlier
	/// proof.
	/// Static `.invoke()` and `.invoke_signed()` builders encode their target in
	/// the builder and do not accept a replaceable program argument. Restricting
	/// unverified calls to direct method or UFCS syntax keeps the target proof
	/// local and reviewable.
	///
	/// ### Example
	///
	/// Bad:
	/// ```ignore
	/// transfer.invoke_with_unverified_program(token_program.address())?;
	/// ```
	///
	/// Good:
	/// ```ignore
	/// transfer.invoke_with_program(token_program.address())?;
	/// // Or, when deliberately using the unchecked API:
	/// token_program.assert_program(&token::ID)?;
	/// transfer.invoke_with_unverified_program(token_program.address())?;
	/// ```
	pub REQUIRE_PROGRAM_CHECK_BEFORE_CPI,
	Deny,
	"dynamic CPI targets should be validated before invocation"
}

const PROGRAM_CHECK_METHODS: &[&str] = &["assert_address", "assert_addresses", "assert_program"];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DynamicCpiMethod {
	Invoke,
	InvokeSigned,
}

impl DynamicCpiMethod {
	const fn name(self) -> &'static str {
		match self {
			Self::Invoke => "invoke_with_unverified_program",
			Self::InvokeSigned => "invoke_signed_with_unverified_program",
		}
	}

	const fn verified_name(self) -> &'static str {
		match self {
			Self::Invoke => "invoke_with_program",
			Self::InvokeSigned => "invoke_signed_with_program",
		}
	}

	/// Argument index in MIR `TerminatorKind::Call::args` (index 0 is `self`).
	const fn program_arg_index(self) -> usize {
		match self {
			Self::Invoke => 1,
			Self::InvokeSigned => 2,
		}
	}
}

fn dynamic_cpi_method_from_def(tcx: TyCtxt<'_>, def_id: DefId) -> Option<DynamicCpiMethod> {
	if !matches!(
		tcx.crate_name(def_id.krate).as_str(),
		"pinocchio_token" | "pinocchio_token_2022"
	) {
		return None;
	}
	match tcx.item_name(def_id).as_str() {
		"invoke_with_unverified_program" => Some(DynamicCpiMethod::Invoke),
		"invoke_signed_with_unverified_program" => Some(DynamicCpiMethod::InvokeSigned),
		_ => None,
	}
}

fn dynamic_cpi_method_from_expr(cx: &LateContext<'_>, expr: &Expr<'_>) -> Option<DynamicCpiMethod> {
	let ExprKind::Path(path) = &expr.kind else {
		return None;
	};
	let Res::Def(DefKind::AssocFn, definition) = cx.qpath_res(path, expr.hir_id) else {
		return None;
	};
	dynamic_cpi_method_from_def(cx.tcx, definition)
}

fn lint_unchecked_cpi(cx: &LateContext<'_>, span: Span, method: DynamicCpiMethod) {
	diagnostics::emit(cx, REQUIRE_PROGRAM_CHECK_BEFORE_CPI, |diag| {
		diag.span(span);
		diag.primary_message(format!(
			"`.{}()` called without a preceding program address verification",
			method.name()
		));
		diag.help(format!(
			"use the verified `{}` variant, or call \
			 `program_account.assert_program(&trusted_program_id)?` before the unverified CPI \
			 invocation; the expected ID must come from a const or immutable static whose type \
			 contains no interior mutability",
			method.verified_name()
		));
	});
}

fn lint_unverified_function_value(cx: &LateContext<'_>, span: Span, method: DynamicCpiMethod) {
	diagnostics::emit(cx, REQUIRE_PROGRAM_CHECK_BEFORE_CPI, |diag| {
		diag.span(span);
		diag.primary_message(format!(
			"`{}` cannot be used as a function value",
			method.name()
		));
		diag.help(format!(
			"invoke the unverified CPI function directly so the lint can prove its exact program \
			 target, or use the verified `{}` variant",
			method.verified_name()
		));
	});
}

struct ProgramCheckTransfer<'tcx> {
	tcx: TyCtxt<'tcx>,
	body: &'tcx mir::Body<'tcx>,
	typing_env: TypingEnv<'tcx>,
	named_locals: HashSet<Local>,
}

impl<'tcx> ForwardTransfer<'tcx> for ProgramCheckTransfer<'tcx> {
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
		{
			if mir_analysis::is_pina_method(self.tcx, callee, PROGRAM_CHECK_METHODS) {
				let mut next = state.clone();
				if let Some(dest) = MirPlace::from_mir(*destination) {
					next.invalidate(&dest);
					let expected_trusted = args.get(1).is_some_and(|arg| {
						state.operand_is_trusted_id(self.tcx, self.typing_env, &arg.node)
					});
					if expected_trusted
						&& let Some(receiver) = args
							.first()
							.and_then(|arg| state.resolve_operand(&arg.node))
					{
						next.pending_proofs.insert(dest, receiver);
					}
				}
				return vec![(*target, next)];
			}

			if self.tcx.item_name(callee).as_str() == "address" {
				let mut next = state.clone();
				if let Some(dest) = MirPlace::from_mir(*destination) {
					next.invalidate(&dest);
					if args
						.first()
						.and_then(|arg| state.resolve_operand(&arg.node))
						.is_some_and(|receiver| state.verified.contains(&receiver))
					{
						next.verified.insert(dest);
					}
				}
				return vec![(*target, next)];
			}
		}

		state.transfer_terminator(self.tcx, self.body, terminator)
	}
}

impl<'tcx> LateLintPass<'tcx> for RequireProgramCheckBeforeCpi {
	fn check_expr(&mut self, cx: &LateContext<'tcx>, expr: &'tcx Expr<'tcx>) {
		let Some(method) = dynamic_cpi_method_from_expr(cx, expr) else {
			return;
		};
		let is_direct_callee = matches!(
			cx.tcx.parent_hir_node(expr.hir_id),
			Node::Expr(Expr {
				kind: ExprKind::Call(callee, _),
				..
			}) if callee.hir_id == expr.hir_id
		);
		if !is_direct_callee {
			lint_unverified_function_value(cx, expr.span, method);
		}
	}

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
		let typing_env = TypingEnv::post_analysis(cx.tcx, def_id.to_def_id());
		let transfer = ProgramCheckTransfer {
			tcx: cx.tcx,
			body,
			typing_env,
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
			if !matches!(func, mir::Operand::Constant(_)) {
				continue;
			}
			let Some(callee) = mir_analysis::call_callee(cx.tcx, body, func) else {
				continue;
			};
			let Some(method) = dynamic_cpi_method_from_def(cx.tcx, callee) else {
				continue;
			};
			let validated = args.get(method.program_arg_index()).is_some_and(|arg| {
				state.operand_is_verified_or_static(cx.tcx, typing_env, &arg.node)
			});
			if !validated {
				let span = mir_analysis::call_span(term.source_info.span);
				if emitted.insert(span) {
					lint_unchecked_cpi(cx, span, method);
				}
			}
		}
	}
}
