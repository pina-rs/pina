extern crate rustc_hir;
extern crate rustc_middle;
extern crate rustc_span;

use std::collections::BTreeSet;
use std::collections::HashSet;

use rustc_hir::def_id::DefId;
use rustc_hir::intravisit::FnKind;
use rustc_lint::LateContext;
use rustc_lint::LateLintPass;
use rustc_middle::mir;
use rustc_middle::mir::BasicBlock;
use rustc_middle::mir::Local;
use rustc_middle::mir::Operand;
use rustc_middle::mir::PlaceElem;
use rustc_middle::mir::Rvalue;
use rustc_middle::mir::Statement;
use rustc_middle::mir::StatementKind;
use rustc_middle::mir::Terminator;
use rustc_middle::mir::TerminatorKind;
use rustc_middle::ty::Ty;
use rustc_middle::ty::TyCtxt;
use rustc_middle::ty::TyKind;
use rustc_span::Span;

use crate::diagnostics;
use crate::lints::mir_analysis;
use crate::shared;

crate::declare_late_lint! {
	/// ### What it does
	///
	/// Rejects CPI invocation while a local mutable account-data borrow remains
	/// alive.
	///
	/// ### Why is this bad?
	///
	/// The invoked program may need the same account data. Retaining a `RefMut`
	/// across CPI can make the invocation fail and obscures re-entrancy boundaries.
	pub DENY_ACCOUNT_BORROWS_ACROSS_CPI,
	Deny,
	"mutable account-data borrows must be dropped before CPI"
}

const CPI_METHODS: &[&str] = &[
	"invoke",
	"invoke_signed",
	"invoke_with_program",
	"invoke_signed_with_program",
	"invoke_with_unverified_program",
	"invoke_signed_with_unverified_program",
	"invoke_with_bounds",
	"invoke_signed_with_bounds",
	"slice_invoke",
	"slice_invoke_signed",
];

fn is_cpi_def(tcx: TyCtxt<'_>, def_id: DefId) -> bool {
	let method = tcx.item_name(def_id);
	if !CPI_METHODS.contains(&method.as_str()) {
		return false;
	}
	let path = shared::cached_def_path_str(tcx, def_id).to_ascii_lowercase();
	["pina::", "pinocchio::", "pinocchio_"]
		.iter()
		.any(|prefix| path.starts_with(prefix))
		|| path.split("::").any(|segment| {
			matches!(segment, "cpi" | "instructions")
				|| segment.ends_with("instruction")
				|| segment.starts_with("cpi")
		})
}

fn is_forget_def(tcx: TyCtxt<'_>, def_id: DefId) -> bool {
	matches!(
		shared::cached_def_path_str(tcx, def_id).as_ref(),
		"core::mem::forget"
			| "std::mem::forget"
			| "core::mem::manually_drop::ManuallyDrop::new"
			| "std::mem::ManuallyDrop::new"
	)
}

fn ty_contains_ref_mut<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> bool {
	ty.walk().any(|arg| {
		arg.as_type()
			.is_some_and(|inner| shared::is_account_borrow_guard_ty(tcx, inner, true))
	})
}

fn is_fn_trait_call(tcx: TyCtxt<'_>, def_id: DefId) -> bool {
	let Some(trait_id) = tcx.trait_of_assoc(def_id) else {
		return false;
	};
	tcx.crate_name(trait_id.krate).as_str() == "core"
		&& matches!(tcx.item_name(trait_id).as_str(), "Fn" | "FnMut" | "FnOnce")
}

/// Whether `callee` leaks its `arg_idx`-th parameter by passing it into
/// `mem::forget` or `ManuallyDrop::new` (catching shadowed `drop` helpers).
fn callee_leaks_arg(
	tcx: TyCtxt<'_>,
	callee: DefId,
	arg_idx: usize,
	visited: &mut HashSet<DefId>,
) -> bool {
	if is_forget_def(tcx, callee) {
		return true;
	}
	if !visited.insert(callee) || !tcx.is_mir_available(callee) {
		return false;
	}
	let body = tcx.optimized_mir(callee);
	let mut tracked = HashSet::new();
	tracked.insert(Local::from_usize(arg_idx + 1));

	// Propagate simple copies/moves inside the helper body.
	let mut changed = true;
	while changed {
		changed = false;
		for data in body.basic_blocks.iter() {
			for stmt in &data.statements {
				if let StatementKind::Assign(assign) = &stmt.kind {
					let (lhs, rvalue) = &**assign;
					if lhs.projection.is_empty()
						&& let Rvalue::Use(Operand::Copy(src) | Operand::Move(src), _) = rvalue
						&& tracked.contains(&src.local)
						&& tracked.insert(lhs.local)
					{
						changed = true;
					}
				}
			}
		}
	}

	for data in body.basic_blocks.iter() {
		if let TerminatorKind::Call { func, args, .. } = &data.terminator().kind
			&& let Some(nested) = mir_analysis::call_callee(tcx, body, func)
		{
			for (idx, arg) in args.iter().enumerate() {
				if let Operand::Copy(place) | Operand::Move(place) = &arg.node
					&& tracked.contains(&place.local)
					&& callee_leaks_arg(tcx, nested, idx, visited)
				{
					return true;
				}
			}
		}
	}
	false
}

/// Collect CPI call spans reachable inside a closure body (and any nested
/// closures it invokes).
fn closure_cpi_spans(tcx: TyCtxt<'_>, closure_def: DefId, spans: &mut Vec<Span>) {
	if !tcx.is_mir_available(closure_def) {
		return;
	}
	let body = tcx.optimized_mir(closure_def);
	for data in body.basic_blocks.iter() {
		let term = data.terminator();
		if let TerminatorKind::Call { func, args, .. } = &term.kind
			&& let Some(callee) = mir_analysis::call_callee(tcx, body, func)
		{
			if is_cpi_def(tcx, callee) {
				spans.push(mir_analysis::call_span(term.source_info.span));
			} else if is_fn_trait_call(tcx, callee)
				&& let Some(receiver) = args.first()
				&& let TyKind::Closure(nested_did, _) =
					receiver.node.ty(body, tcx).peel_refs().kind()
			{
				closure_cpi_spans(tcx, *nested_did, spans);
			}
		}
	}
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum LiveBorrow {
	Local(Local),
	Leaked(Local),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct BorrowState {
	live: BTreeSet<LiveBorrow>,
}

struct BorrowTransfer<'tcx> {
	tcx: TyCtxt<'tcx>,
	body: &'tcx mir::Body<'tcx>,
}

impl<'tcx> BorrowTransfer<'tcx> {
	fn local_is_guard(&self, local: Local) -> bool {
		ty_contains_ref_mut(self.tcx, self.body.local_decls[local].ty)
	}

	fn place_moves_last_guard(&self, place: mir::Place<'tcx>) -> bool {
		if !self.local_is_guard(place.local) {
			return false;
		}
		if place.projection.is_empty() {
			return true;
		}
		// Moving out of `(branch as Continue).0` or the sole RefMut field of a
		// tuple transfers ownership of the borrow guard to the destination.
		let has_downcast = place
			.projection
			.iter()
			.any(|elem| matches!(elem, PlaceElem::Downcast(..)));
		if has_downcast {
			return true;
		}
		if let [PlaceElem::Field(moved_idx, _)] = place.projection.as_slice() {
			let base_ty = self.body.local_decls[place.local].ty;
			if let TyKind::Tuple(elems) = base_ty.kind() {
				return elems.iter().enumerate().all(|(idx, ty)| {
					idx == moved_idx.as_usize() || !ty_contains_ref_mut(self.tcx, ty)
				});
			}
		}
		false
	}

	fn consume_moved_operand(&self, operand: &Operand<'tcx>, state: &mut BorrowState) {
		if let Operand::Move(place) = operand
			&& self.place_moves_last_guard(*place)
		{
			state.live.remove(&LiveBorrow::Local(place.local));
		}
	}

	fn initial_state(&self) -> BorrowState {
		let mut state = BorrowState::default();
		for arg in self.body.args_iter() {
			if self.local_is_guard(arg) {
				state.live.insert(LiveBorrow::Local(arg));
			}
		}
		state
	}
}

impl<'tcx> mir_analysis::ForwardTransfer<'tcx> for BorrowTransfer<'tcx> {
	type State = BorrowState;

	fn join(&self, into: &mut Self::State, incoming: &Self::State) {
		// May-analysis: if a RefMut is alive on ANY incoming path, it may still
		// be alive at a subsequent CPI.
		into.live.extend(incoming.live.iter().copied());
	}

	fn transfer_statement(&self, statement: &Statement<'tcx>, state: &mut Self::State) {
		match &statement.kind {
			StatementKind::StorageDead(local) => {
				state.live.remove(&LiveBorrow::Local(*local));
			}
			StatementKind::Assign(assign) => {
				let (lhs, rvalue) = &**assign;
				let mut produces_guard = self.local_is_guard(lhs.local);
				match rvalue {
					Rvalue::Use(op, _) => {
						if let Operand::Copy(p) | Operand::Move(p) = op
							&& self.local_is_guard(p.local)
							&& !state.live.contains(&LiveBorrow::Local(p.local))
						{
							produces_guard = false;
						}
						self.consume_moved_operand(op, state);
					}
					Rvalue::Aggregate(_, ops) => {
						produces_guard = ops.iter().any(|op| {
							matches!(
								op,
								Operand::Copy(p) | Operand::Move(p)
									if state.live.contains(&LiveBorrow::Local(p.local))
							)
						});
						for op in ops {
							self.consume_moved_operand(op, state);
						}
					}
					_ => {}
				}
				if lhs.projection.is_empty() && produces_guard {
					state.live.insert(LiveBorrow::Local(lhs.local));
				}
			}
			_ => {}
		}
	}

	fn transfer_terminator(
		&self,
		_bb: BasicBlock,
		terminator: &Terminator<'tcx>,
		state: &Self::State,
	) -> Vec<(BasicBlock, Self::State)> {
		match &terminator.kind {
			TerminatorKind::Drop { place, target, .. } => {
				let mut next = state.clone();
				if self.place_moves_last_guard(*place) {
					next.live.remove(&LiveBorrow::Local(place.local));
				}
				vec![(*target, next)]
			}
			TerminatorKind::Call {
				func,
				args,
				destination,
				target,
				..
			} => {
				let Some(target) = *target else {
					return Vec::new();
				};
				let mut next = state.clone();
				let callee = mir_analysis::call_callee(self.tcx, self.body, func);
				for (idx, arg) in args.iter().enumerate() {
					if let Operand::Move(place) = &arg.node
						&& self.place_moves_last_guard(*place)
					{
						next.live.remove(&LiveBorrow::Local(place.local));
						if callee.is_some_and(|def_id| {
							callee_leaks_arg(self.tcx, def_id, idx, &mut HashSet::new())
						}) {
							next.live.insert(LiveBorrow::Leaked(place.local));
						}
					}
				}
				if destination.projection.is_empty() && self.local_is_guard(destination.local) {
					next.live.insert(LiveBorrow::Local(destination.local));
				}
				vec![(target, next)]
			}
			_ => {
				mir_analysis::normal_successors(terminator)
					.into_iter()
					.map(|target| (target, state.clone()))
					.collect()
			}
		}
	}
}

fn emit_borrow_across_cpi(cx: &LateContext<'_>, span: Span) {
	diagnostics::emit(cx, DENY_ACCOUNT_BORROWS_ACROSS_CPI, |diag| {
		diag.span(span);
		diag.primary_message("CPI invoked while a mutable account-data borrow is still alive");
		diag.help(
			"copy the required values, then call `drop(guard)` or end the borrow's scope before \
			 invoking another program",
		);
	});
}

impl<'tcx> LateLintPass<'tcx> for DenyAccountBorrowsAcrossCpi {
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
		let transfer = BorrowTransfer { tcx: cx.tcx, body };
		let entry_states =
			mir_analysis::solve_forward_with_entry(body, &transfer, transfer.initial_state());
		let mut emitted = HashSet::new();

		for (bb, data) in body.basic_blocks.iter_enumerated() {
			let Some(mut state) = entry_states[bb.as_usize()].clone() else {
				continue;
			};
			for stmt in &data.statements {
				mir_analysis::ForwardTransfer::transfer_statement(&transfer, stmt, &mut state);
			}
			if state.live.is_empty() {
				continue;
			}
			let term = data.terminator();
			let TerminatorKind::Call { func, args, .. } = &term.kind else {
				continue;
			};
			let Some(callee) = mir_analysis::call_callee(cx.tcx, body, func) else {
				continue;
			};
			if is_cpi_def(cx.tcx, callee) {
				let span = mir_analysis::call_span(term.source_info.span);
				if emitted.insert(span) {
					emit_borrow_across_cpi(cx, span);
				}
			} else if is_fn_trait_call(cx.tcx, callee)
				&& let Some(receiver) = args.first()
				&& let TyKind::Closure(closure_did, _) =
					receiver.node.ty(body, cx.tcx).peel_refs().kind()
			{
				let mut spans = Vec::new();
				closure_cpi_spans(cx.tcx, *closure_did, &mut spans);
				for span in spans {
					if emitted.insert(span) {
						emit_borrow_across_cpi(cx, span);
					}
				}
			}
		}
	}
}
