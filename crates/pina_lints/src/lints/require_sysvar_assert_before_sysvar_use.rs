extern crate rustc_hir;
extern crate rustc_middle;
extern crate rustc_span;

use std::collections::HashMap;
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
use rustc_middle::mir::Operand;
use rustc_middle::mir::Statement;
use rustc_middle::mir::Terminator;
use rustc_middle::mir::TerminatorKind;
use rustc_middle::ty::TyCtxt;
use rustc_middle::ty::TypingEnv;
use rustc_span::Span;
use rustc_span::Symbol;

use crate::diagnostics;
use crate::lints::mir_analysis;
use crate::lints::mir_analysis::ForwardTransfer;
use crate::lints::mir_analysis::MirPlace;
use crate::lints::mir_analysis::ProofState;
use crate::shared;

crate::declare_late_lint! {
	/// ### What it does
	///
	/// Warns when raw sysvar-like accounts are read without successfully
	/// asserting their identity through Pina and the matching canonical sysvar
	/// ID first. Success-side `Result` callbacks do not establish a proof because
	/// they can replace the asserted binding before execution continues.
	/// Assignments, mutable borrows, and `&mut self` method calls also invalidate
	/// an earlier proof for that binding.
	///
	/// ### Why is this bad?
	///
	/// Spoofed sysvar accounts can distort rent, clock, and instruction-data
	/// logic. Pinocchio's checked `from_account_view()` and `try_from()` sysvar
	/// loaders perform the identity check while they parse the account, so they
	/// do not require a separate assertion. Known unchecked typed constructors
	/// are rejected where they are called. Deliberate raw parsing needs a local,
	/// reviewed lint allowance after `assert_sysvar()`.
	pub REQUIRE_SYSVAR_ASSERT_BEFORE_SYSVAR_USE,
	Deny,
	"raw sysvar access should be preceded by `assert_sysvar()` on the same account"
}

const KNOWN_SYSVAR_NAMES: &[&str] = &[
	"clock",
	"epoch_rewards",
	"epoch_schedule",
	"fees",
	"instructions",
	"last_restart_slot",
	"recent_blockhashes",
	"rent",
	"rewards",
	"slot_hashes",
	"slot_history",
	"stake_history",
];

const TRUSTED_SYSVAR_TYPES: &[&str] = &[
	"pinocchio::sysvars::clock::Clock",
	"pinocchio::sysvars::instructions::Instructions",
	"pinocchio::sysvars::rent::Rent",
	"pinocchio::sysvars::slot_hashes::SlotHashes",
];

fn terminal_identifier(value: &str) -> &str {
	value.rsplit(['.', ':']).next().unwrap_or(value)
}

fn sysvar_identifier(value: &str) -> &str {
	let mut terminal = terminal_identifier(value);
	for suffix in ["_account", "_sysvar", "_instructions"] {
		terminal = terminal.strip_suffix(suffix).unwrap_or(terminal);
	}
	terminal
}

fn receiver_sysvar_name(receiver: &str) -> Option<&'static str> {
	let name = sysvar_identifier(receiver);
	KNOWN_SYSVAR_NAMES
		.iter()
		.copied()
		.find(|known| name.eq_ignore_ascii_case(known))
}

fn is_sysvar_receiver(name: &str) -> bool {
	let terminal = terminal_identifier(name).to_ascii_lowercase();
	let normalized = sysvar_identifier(&terminal);
	KNOWN_SYSVAR_NAMES.contains(&normalized)
		|| terminal.ends_with("_sysvar")
		|| terminal.ends_with("_instructions")
}

fn is_trusted_sysvar_definition(tcx: TyCtxt<'_>, definition: DefId) -> bool {
	if tcx.crate_name(definition.krate).as_str() != "pinocchio" {
		return false;
	}
	let path = shared::cached_def_path_str(tcx, definition);
	TRUSTED_SYSVAR_TYPES
		.iter()
		.any(|trusted| path.starts_with(trusted))
}

fn is_ignored_crate(tcx: TyCtxt<'_>, definition: DefId) -> bool {
	matches!(
		tcx.crate_name(definition.krate).as_str(),
		"alloc" | "core" | "std"
	)
}

fn canonical_sysvar_name_from_def(tcx: TyCtxt<'_>, definition: DefId) -> Option<&'static str> {
	if tcx.crate_name(definition.krate).as_str() != "pina_sdk_ids" {
		return None;
	}
	let path = shared::cached_def_path_str(tcx, definition);
	let path = path.strip_prefix("pina_sdk_ids::sysvar::")?;
	let (name, item) = path.rsplit_once("::")?;
	if item != "ID" {
		return None;
	}
	KNOWN_SYSVAR_NAMES
		.iter()
		.copied()
		.find(|known| *known == name)
}

fn canonical_sysvar_name_from_operand<'tcx>(
	tcx: TyCtxt<'tcx>,
	state: &ProofState,
	operand: &Operand<'tcx>,
) -> Option<&'static str> {
	let static_def = match operand {
		Operand::Constant(constant) => mir_analysis::mir_const_static_def(tcx, &constant.const_)?,
		Operand::Copy(place) | Operand::Move(place) => {
			if !place.projection.is_empty() {
				return None;
			}
			*state.direct_statics.get(&place.local)?
		}
		Operand::RuntimeChecks(_) => return None,
	};
	canonical_sysvar_name_from_def(tcx, static_def)
}

#[derive(Clone, Copy)]
struct UncheckedTypedConstructor {
	method: &'static str,
	type_name: &'static str,
}

fn unchecked_typed_constructor(
	cx: &LateContext<'_>,
	expression: &Expr<'_>,
) -> Option<UncheckedTypedConstructor> {
	let ExprKind::Path(path) = &expression.kind else {
		return None;
	};
	let Res::Def(DefKind::AssocFn, definition) = cx.qpath_res(path, expression.hir_id) else {
		return None;
	};
	if cx.tcx.crate_name(definition.krate).as_str() != "pinocchio" {
		return None;
	}
	let definition_path = shared::cached_def_path_str(cx.tcx, definition);
	let method = match cx.tcx.item_name(definition).as_str() {
		"from_bytes" => "from_bytes",
		"from_bytes_unchecked" => "from_bytes_unchecked",
		"new" => "new",
		"new_unchecked" => "new_unchecked",
		_ => return None,
	};
	let type_name = TRUSTED_SYSVAR_TYPES
		.iter()
		.find(|trusted| definition_path.starts_with(**trusted))?
		.rsplit("::")
		.next()?;
	let is_unchecked = match type_name {
		"Clock" | "Rent" => matches!(method, "from_bytes" | "from_bytes_unchecked"),
		"Instructions" => method == "new_unchecked",
		"SlotHashes" => matches!(method, "new" | "new_unchecked"),
		_ => false,
	};
	is_unchecked.then_some(UncheckedTypedConstructor { method, type_name })
}

fn emit_unchecked_typed_constructor(cx: &LateContext<'_>, span: Span) {
	diagnostics::emit(cx, REQUIRE_SYSVAR_ASSERT_BEFORE_SYSVAR_USE, |diag| {
		diag.span(span);
		diag.primary_message(
			"unchecked typed sysvar constructor requires a validated source account",
		);
		diag.help(
			"prefer the sysvar type's checked `from_account_view()` or `try_from()` loader; after \
			 reviewing deliberate raw parsing, use a narrow lint allowance at this constructor",
		);
	});
}

fn emit_unchecked_typed_constructor_value(
	cx: &LateContext<'_>,
	span: Span,
	constructor: UncheckedTypedConstructor,
) {
	diagnostics::emit(cx, REQUIRE_SYSVAR_ASSERT_BEFORE_SYSVAR_USE, |diag| {
		diag.span(span);
		diag.primary_message(format!(
			"`{}::{}` cannot be used as a function value",
			constructor.type_name, constructor.method
		));
		diag.help(
			"call the constructor directly so its unvalidated source is visible, or prefer the \
			 sysvar type's checked account-view loader",
		);
	});
}

fn emit_unchecked_sysvar(cx: &LateContext<'_>, span: Span) {
	diagnostics::emit(cx, REQUIRE_SYSVAR_ASSERT_BEFORE_SYSVAR_USE, |diag| {
		diag.span(span);
		diag.primary_message(
			"raw sysvar access should be preceded by `assert_sysvar()` on the same account",
		);
		diag.help(
			"use the sysvar type's checked `from_account_view()` or `try_from()` loader, or call \
			 `sysvar_account.assert_sysvar(&sysvar::ID)?` before borrowing raw data",
		);
	});
}

fn receiver_name<'tcx>(
	tcx: TyCtxt<'tcx>,
	body: &mir::Body<'tcx>,
	user_places: &HashMap<MirPlace, Symbol>,
	proof: &ProofState,
	place: &MirPlace,
) -> Option<String> {
	mir_analysis::place_display_name(tcx, body, user_places, place).or_else(|| {
		let resolved = proof.resolve_place(place);
		mir_analysis::place_display_name(tcx, body, user_places, &resolved)
	})
}

struct SysvarTransfer<'tcx> {
	tcx: TyCtxt<'tcx>,
	body: &'tcx mir::Body<'tcx>,
	typing_env: TypingEnv<'tcx>,
	named_locals: HashSet<Local>,
	user_places: HashMap<MirPlace, Symbol>,
}

impl<'tcx> ForwardTransfer<'tcx> for SysvarTransfer<'tcx> {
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
			&& mir_analysis::is_pina_method(self.tcx, callee, &["assert_sysvar"])
		{
			let mut next = state.clone();
			if let Some(dest) = MirPlace::from_mir(*destination) {
				next.invalidate(&dest);

				if let Some(raw_receiver) = args
					.first()
					.and_then(|arg| mir_analysis::operand_place(&arg.node))
					&& let Some(name) =
						receiver_name(self.tcx, self.body, &self.user_places, state, &raw_receiver)
					&& let Some(asserted) = args.get(1).and_then(|arg| {
						canonical_sysvar_name_from_operand(self.tcx, state, &arg.node)
					}) {
					let receiver = state.resolve_place(&raw_receiver);
					let matches_receiver = receiver_sysvar_name(&name).map_or_else(
						|| is_sysvar_receiver(&name),
						|expected| expected == asserted,
					);
					if matches_receiver {
						next.pending_proofs.insert(dest, receiver);
					}
				}
			}
			return vec![(*target, next)];
		}

		state.transfer_terminator(self.tcx, self.body, terminator)
	}
}

fn is_method_call(tcx: TyCtxt<'_>, def_id: DefId) -> bool {
	tcx.opt_associated_item(def_id)
		.is_some_and(|item| item.is_method())
}

impl<'tcx> LateLintPass<'tcx> for RequireSysvarAssertBeforeSysvarUse {
	fn check_expr(&mut self, cx: &LateContext<'tcx>, expression: &'tcx Expr<'tcx>) {
		let Some(constructor) = unchecked_typed_constructor(cx, expression) else {
			return;
		};
		match cx.tcx.parent_hir_node(expression.hir_id) {
			Node::Expr(
				parent @ Expr {
					kind: ExprKind::Call(callee, _),
					..
				},
			) if callee.hir_id == expression.hir_id => {
				emit_unchecked_typed_constructor(cx, parent.span);
			}
			_ => emit_unchecked_typed_constructor_value(cx, expression.span, constructor),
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
		let user_places = mir_analysis::place_names(body);
		let named_locals = user_places.keys().map(|place| place.local).collect();
		let transfer = SysvarTransfer {
			tcx: cx.tcx,
			body,
			typing_env: TypingEnv::post_analysis(cx.tcx, def_id.to_def_id()),
			named_locals,
			user_places: user_places.clone(),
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
			if is_trusted_sysvar_definition(cx.tcx, callee) || is_ignored_crate(cx.tcx, callee) {
				continue;
			}
			let method_name = cx.tcx.item_name(callee);
			let method = method_name.as_str();
			if method == "assert_sysvar" {
				continue;
			}

			if is_method_call(cx.tcx, callee) {
				let Some(raw_receiver) = args
					.first()
					.and_then(|arg| mir_analysis::operand_place(&arg.node))
				else {
					continue;
				};
				let receiver = state.resolve_place(&raw_receiver);
				let Some(name) = receiver_name(cx.tcx, body, &user_places, &state, &raw_receiver)
				else {
					continue;
				};
				if is_sysvar_receiver(&name) && !state.verified.contains(&receiver) {
					let span = mir_analysis::call_span(term.source_info.span);
					if emitted.insert(span) {
						emit_unchecked_sysvar(cx, span);
					}
				}
			} else {
				let looks_like_raw_access =
					matches!(method, "load_current_index" | "load_instruction_at")
						|| KNOWN_SYSVAR_NAMES.contains(&method)
						|| method.ends_with("_sysvar")
						|| method.ends_with("_instructions");
				if looks_like_raw_access
					&& !args
						.first()
						.and_then(|arg| state.resolve_operand(&arg.node))
						.is_some_and(|place| state.verified.contains(&place))
				{
					let span = mir_analysis::call_span(term.source_info.span);
					if emitted.insert(span) {
						emit_unchecked_sysvar(cx, span);
					}
				}
			}
		}
	}
}
