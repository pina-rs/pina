extern crate rustc_hir;
extern crate rustc_middle;
extern crate rustc_span;

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::HashSet;
use std::collections::VecDeque;

use rustc_hir::def_id::DefId;
use rustc_hir::intravisit::FnKind;
use rustc_lint::LateContext;
use rustc_lint::LateLintPass;
use rustc_lint::LintContext;
use rustc_middle::mir;
use rustc_middle::mir::AggregateKind;
use rustc_middle::mir::BasicBlock;
use rustc_middle::mir::BinOp;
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
use rustc_span::Symbol;
use rustc_span::sym;

use crate::diagnostics;
use crate::lints::mir_analysis;
use crate::lints::mir_analysis::ForwardTransfer;
use crate::lints::mir_analysis::MirPlace;

crate::declare_late_lint! {
	/// ### What it does
	///
	/// Requires the destination of every value-moving token CPI (`Transfer`,
	/// `TransferChecked`, `MintTo`, and `MintToChecked` builders) to be
	/// re-read after the CPI before a balance snapshot taken before it is
	/// trusted. After the CPI, a snapshot-derived value may only be compared
	/// with a reload-derived value or a constant, subtracted from a reload to
	/// form a delta (`after.checked_sub(before)`), or added to such a delta.
	/// Destinations named like protocol custody (`vault`, `custody`,
	/// `reserve`, or `pool`) must additionally be read both before and after
	/// every transfer, with no other CPI in between.
	///
	/// ### Why is this bad?
	///
	/// Token-2022 transfer fees can make the amount received differ from the
	/// requested amount, so a balance read before the CPI no longer describes
	/// the account after it. Accounting must use the balance observed after the
	/// CPI, never a snapshot taken before it.
	pub REQUIRE_POST_CPI_BALANCE_RELOAD,
	Deny,
	"token balances snapshotted before a value-moving CPI must be reloaded after it"
}

const TOKEN_PROGRAM_CRATES: &[&str] = &[
	"pina",
	"pinocchio_token",
	"pinocchio_token_2022",
	"spl_token",
	"spl_token_2022",
	"spl_token_interface",
];

const SYSTEM_PROGRAM_CRATES: &[&str] = &["pinocchio_system", "solana_system_interface"];

const TOKEN_VIEW_METHODS: &[&str] = &[
	"as_account",
	"as_associated_token_account",
	"as_token_2022_account",
	"as_token_account",
	"as_token_account_for_program",
];

const UNWRAPPING_METHODS: &[&str] = &["expect", "map_err", "ok_or", "ok_or_else", "unwrap"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TokenCpiKind {
	Transfer,
	TransferChecked,
	MintTo,
	MintToChecked,
}

impl TokenCpiKind {
	fn from_type_name(name: &str) -> Option<Self> {
		if name.ends_with("TransferChecked") {
			Some(Self::TransferChecked)
		} else if name.ends_with("MintToChecked") {
			Some(Self::MintToChecked)
		} else if name.ends_with("Transfer") {
			Some(Self::Transfer)
		} else if name.ends_with("MintTo") {
			Some(Self::MintTo)
		} else {
			None
		}
	}

	fn destination_index(self, leading_accounts: usize) -> usize {
		if self.is_transfer() && leading_accounts >= 4 {
			2
		} else {
			1
		}
	}

	fn minimum_accounts(self, from_token_crate: bool) -> usize {
		if self.is_transfer() && !from_token_crate {
			4
		} else {
			3
		}
	}

	fn is_transfer(self) -> bool {
		matches!(self, Self::Transfer | Self::TransferChecked)
	}

	fn verb(self) -> &'static str {
		if self.is_transfer() {
			"transfer"
		} else {
			"mint"
		}
	}
}

fn is_cpi_method(method: &str) -> bool {
	matches!(
		method,
		"invoke"
			| "invoke_signed"
			| "invoke_with_program"
			| "invoke_signed_with_program"
			| "invoke_with_unverified_program"
			| "invoke_signed_with_unverified_program"
	)
}

fn is_custody_account(identity: &str) -> bool {
	let name = identity.to_ascii_lowercase();
	["vault", "custody", "reserve", "pool"]
		.iter()
		.any(|part| name.contains(part))
}

fn core_adt<'tcx>(tcx: TyCtxt<'tcx>, mut ty: Ty<'tcx>) -> Option<DefId> {
	loop {
		ty = ty.peel_refs();
		let TyKind::Adt(definition, generics) = ty.kind() else {
			return None;
		};
		if tcx.is_diagnostic_item(sym::Result, definition.did())
			|| tcx.is_diagnostic_item(sym::Option, definition.did())
		{
			ty = generics.type_at(0);
			continue;
		}
		return Some(definition.did());
	}
}

fn is_legacy_builder<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> bool {
	let TyKind::Adt(builder, generics) = ty.peel_refs().kind() else {
		return false;
	};
	tcx.crate_name(builder.did().krate).as_str() == "pinocchio_token"
		&& generics.types().last().is_none_or(|program| {
			program.ty_adt_def().is_some_and(|program| {
				crate::shared::cached_def_path_str(tcx, program.did()).as_ref()
					== "pinocchio_token::TokenProgram"
			})
		})
}

fn is_advancing_method(tcx: TyCtxt<'_>, def_id: DefId) -> bool {
	let name = tcx.item_name(def_id);
	let name = name.as_str();
	if let Some(trait_id) = tcx.trait_of_assoc(def_id) {
		return tcx.crate_name(trait_id.krate).as_str() == "core"
			&& matches!(
				tcx.item_name(trait_id).as_str(),
				"Iterator" | "DoubleEndedIterator"
			) && matches!(name, "next" | "nth" | "next_back" | "nth_back");
	}
	tcx.crate_name(def_id.krate).as_str() == "pina"
		&& name.starts_with("next")
		&& crate::shared::cached_def_path_str(tcx, def_id).contains("AccountsCursor")
}

fn mutates_receiver(tcx: TyCtxt<'_>, def_id: DefId) -> bool {
	if !tcx
		.opt_associated_item(def_id)
		.is_some_and(|item| item.is_method())
	{
		return false;
	}
	tcx.fn_sig(def_id)
		.instantiate_identity()
		.skip_binder()
		.inputs()
		.first()
		.is_some_and(|receiver| {
			matches!(
				receiver.kind(),
				TyKind::Ref(_, _, rustc_middle::ty::Mutability::Mut)
			)
		})
}

fn passes_receiver_through(tcx: TyCtxt<'_>, def_id: DefId) -> bool {
	let method = tcx.item_name(def_id);
	let method = method.as_str();
	if let Some(trait_id) = tcx.trait_of_assoc(def_id)
		&& tcx.is_diagnostic_item(sym::Deref, trait_id)
		&& method == "deref"
	{
		return true;
	}
	if mir_analysis::is_try_branch(tcx, def_id) {
		return true;
	}
	match tcx.crate_name(def_id.krate).as_str() {
		"core" => UNWRAPPING_METHODS.contains(&method),
		"pina" => method.starts_with("assert_") || method == "allow_any_extensions",
		_ => false,
	}
}

fn is_program_state_loader<'tcx>(tcx: TyCtxt<'tcx>, def_id: DefId, arg_count: usize) -> bool {
	if arg_count != 1 {
		return false;
	}
	if tcx
		.opt_associated_item(def_id)
		.is_none_or(|item| item.is_method())
	{
		return false;
	}
	let krate = tcx.crate_name(def_id.krate);
	if matches!(krate.as_str(), "core" | "std" | "alloc" | "pina") {
		return false;
	}
	let sig = tcx.fn_sig(def_id).instantiate_identity().skip_binder();
	sig.inputs().first().is_some_and(|ty| {
		matches!(ty.kind(), TyKind::Ref(_, inner, _) if matches!(inner.kind(), TyKind::Adt(..) | TyKind::Param(_)))
	})
}

fn is_comparison_name(op: &str) -> bool {
	matches!(
		op,
		"eq" | "ne" | "lt" | "le" | "gt" | "ge" | "cmp" | "partial_cmp"
	)
}

fn is_subtraction_name(op: &str) -> bool {
	matches!(
		op,
		"sub" | "checked_sub" | "saturating_sub" | "wrapping_sub" | "overflowing_sub" | "abs_diff"
	)
}

fn is_addition_name(op: &str) -> bool {
	matches!(
		op,
		"add" | "checked_add" | "saturating_add" | "wrapping_add" | "overflowing_add"
	)
}

/// Canonical account identity tracked across MIR dataflow.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
enum AccountIdentity {
	Place(MirPlace),
	Field(Box<Self>, Symbol),
	Indexed(Box<Self>, String),
	AdvancingCall(Box<Self>, BasicBlock),
	MutAccessor {
		receiver: Box<Self>,
		callee: DefId,
		bound_name: Option<Symbol>,
	},
	Call {
		receiver: Box<Self>,
		callee: DefId,
		args: Vec<String>,
	},
}

impl AccountIdentity {
	/// Exact match for snapshot tracking, or relaxed `MutAccessor` matching
	/// (`bound_name` wild-matches `None`) for custody bracketing.
	fn matches_custody(&self, other: &Self) -> bool {
		if self == other {
			return true;
		}
		match (self, other) {
			(
				Self::MutAccessor {
					receiver: r1,
					callee: c1,
					bound_name: b1,
				},
				Self::MutAccessor {
					receiver: r2,
					callee: c2,
					bound_name: b2,
				},
			) => r1 == r2 && c1 == c2 && (b1.is_none() || b2.is_none()),
			_ => false,
		}
	}
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct AccountKey {
	id: AccountIdentity,
	text: String,
	is_view: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct BuilderInfo {
	kind: TokenCpiKind,
	builder_adt: DefId,
	destination: Option<AccountKey>,
	display: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct AccountFlowState {
	accounts: BTreeMap<MirPlace, AccountKey>,
	builders: BTreeMap<MirPlace, BuilderInfo>,
}

impl AccountFlowState {
	fn join_with(&mut self, other: &Self) {
		self.accounts
			.retain(|k, v| other.accounts.get(k) == Some(v));
		self.builders
			.retain(|k, v| other.builders.get(k) == Some(v));
	}

	fn invalidate(&mut self, target: &MirPlace) {
		self.accounts
			.retain(|k, _| !k.is_same_or_descendant_of(target));
		self.builders
			.retain(|k, _| !k.is_same_or_descendant_of(target));
	}

	fn resolve_place<'tcx>(
		&self,
		_tcx: TyCtxt<'tcx>,
		body: &mir::Body<'tcx>,
		user_locals: &HashMap<Local, Symbol>,
		place: mir::Place<'tcx>,
	) -> Option<AccountKey> {
		let mut current = self
			.accounts
			.get(&MirPlace::local(place.local))
			.cloned()
			.or_else(|| {
				let name = user_locals.get(&place.local)?;
				Some(AccountKey {
					id: AccountIdentity::Place(MirPlace::local(place.local)),
					text: name.as_str().to_owned(),
					is_view: false,
				})
			});

		let mut ty = body.local_decls[place.local].ty;
		let mut fields_so_far = Vec::new();
		let mut after_downcast = false;
		for elem in place.projection {
			match elem {
				PlaceElem::Deref => {
					after_downcast = false;
					ty = ty.builtin_deref(true).unwrap_or(ty);
				}
				PlaceElem::Field(field_idx, field_ty) => {
					if after_downcast {
						// Unpacking `ControlFlow::Continue(val)` / `Result::Ok(val)` / `Option::Some(val)`.
						after_downcast = false;
						ty = field_ty;
						continue;
					}
					fields_so_far.push(field_idx);
					let full_place = MirPlace {
						local: place.local,
						fields: fields_so_far.clone(),
					};
					if let Some(exact) = self.accounts.get(&full_place) {
						current = Some(exact.clone());
						ty = field_ty;
						continue;
					}
					let peeled = ty.peel_refs();
					let field_name = match peeled.kind() {
						TyKind::Adt(adt, _) => adt.non_enum_variant().fields[field_idx].name,
						_ => return None,
					};
					let base = current?;
					if base.is_view {
						if field_name.as_str() == "base" {
							current = Some(base);
						} else {
							return None;
						}
					} else {
						current = Some(AccountKey {
							id: AccountIdentity::Field(Box::new(base.id), field_name),
							text: format!("{}.{field_name}", base.text),
							is_view: false,
						});
					}
					ty = field_ty;
				}
				PlaceElem::Downcast(..) => {
					// Keep base account key through `Result::Ok` / `ControlFlow::Continue` downcasts.
					after_downcast = true;
				}
				PlaceElem::ConstantIndex { offset, .. } => {
					after_downcast = false;
					let base = current?;
					if base.is_view {
						return None;
					}
					let idx = offset.to_string();
					current = Some(AccountKey {
						id: AccountIdentity::Indexed(Box::new(base.id), idx.clone()),
						text: format!("{}[{idx}]", base.text),
						is_view: false,
					});
				}
				_ => return None,
			}
		}
		current
	}

	fn resolve_operand<'tcx>(
		&self,
		tcx: TyCtxt<'tcx>,
		body: &mir::Body<'tcx>,
		user_locals: &HashMap<Local, Symbol>,
		op: &Operand<'tcx>,
	) -> Option<AccountKey> {
		match op {
			Operand::Copy(place) | Operand::Move(place) => {
				self.resolve_place(tcx, body, user_locals, *place)
			}
			Operand::Constant(_) | Operand::RuntimeChecks(_) => None,
		}
	}

	fn resolve_builder(&self, op: &Operand<'_>) -> Option<BuilderInfo> {
		let (Operand::Copy(place) | Operand::Move(place)) = op else {
			return None;
		};
		if let Some(mir_place) = MirPlace::from_mir(*place)
			&& let Some(builder) = self.builders.get(&mir_place)
		{
			return Some(builder.clone());
		}
		if let Some(base) = mir_analysis::downcast_base_place(*place)
			&& let Some(builder) = self.builders.get(&base)
		{
			return Some(builder.clone());
		}
		self.builders.get(&MirPlace::local(place.local)).cloned()
	}
}

struct AccountFlowTransfer<'cx, 'tcx> {
	cx: &'cx LateContext<'tcx>,
	body: &'tcx mir::Body<'tcx>,
	user_locals: HashMap<Local, Symbol>,
}

impl<'tcx> AccountFlowTransfer<'_, 'tcx> {
	fn snippet(&self, span: Span) -> Option<String> {
		self.cx.sess().source_map().span_to_snippet(span).ok()
	}

	fn arg_key_text(&self, op: &Operand<'tcx>, span: Span) -> Option<String> {
		match op {
			Operand::Constant(c) => Some(format!("const:{:?}", c.const_)),
			Operand::Copy(p) | Operand::Move(p) => {
				if self.user_locals.contains_key(&p.local)
					&& let Some(mp) = MirPlace::from_mir(*p)
				{
					Some(format!("place:{mp:?}"))
				} else {
					self.snippet(span)
						.or_else(|| MirPlace::from_mir(*p).map(|mp| format!("place:{mp:?}")))
				}
			}
			Operand::RuntimeChecks(_) => None,
		}
	}

	fn classify_token_constructor(
		&self,
		callee: DefId,
		dest_ty: Ty<'tcx>,
		args: &[rustc_span::Spanned<Operand<'tcx>>],
		state: &AccountFlowState,
	) -> Option<BuilderInfo> {
		let tcx = self.cx.tcx;
		if !matches!(
			tcx.item_name(callee).as_str(),
			"new" | "with_multisig_signers"
		) {
			return None;
		}
		let builder_adt = core_adt(tcx, dest_ty)?;
		let builder_crate = tcx.crate_name(builder_adt.krate);
		if SYSTEM_PROGRAM_CRATES.contains(&builder_crate.as_str()) {
			return None;
		}
		let kind = TokenCpiKind::from_type_name(tcx.item_name(builder_adt).as_str())?;

		let sig = tcx.fn_sig(callee).instantiate_identity().skip_binder();
		let params = sig.inputs();
		let leading_accounts = params
			.iter()
			.take_while(|p| {
				matches!(p.kind(), TyKind::Ref(_, inner, _)
					if matches!(inner.kind(), TyKind::Adt(..) | TyKind::Param(_)))
			})
			.count();
		let has_amount = params
			.get(leading_accounts)
			.is_some_and(|amount| amount.is_integral());
		let from_token_crate = TOKEN_PROGRAM_CRATES.contains(&builder_crate.as_str());
		if leading_accounts < kind.minimum_accounts(from_token_crate) || !has_amount {
			return None;
		}

		let dest_index = kind.destination_index(leading_accounts);
		let dest_arg = args.get(dest_index)?;
		let destination = state.resolve_operand(tcx, self.body, &self.user_locals, &dest_arg.node);
		let display = self
			.snippet(dest_arg.span)
			.map(|s| {
				s.trim_start_matches("&mut ")
					.trim_start_matches('&')
					.to_owned()
			})
			.or_else(|| destination.as_ref().map(|k| k.text.clone()))?;

		Some(BuilderInfo {
			kind,
			builder_adt,
			destination,
			display,
		})
	}
}

impl<'tcx> ForwardTransfer<'tcx> for AccountFlowTransfer<'_, 'tcx> {
	type State = AccountFlowState;

	fn join(&self, into: &mut Self::State, incoming: &Self::State) {
		into.join_with(incoming);
	}

	fn transfer_statement(&self, statement: &Statement<'tcx>, state: &mut Self::State) {
		let StatementKind::Assign(assign) = &statement.kind else {
			return;
		};
		let (lhs, rvalue) = &**assign;
		let tcx = self.cx.tcx;
		let mut rhs_account = None;
		let mut rhs_builder = None;

		match rvalue {
			Rvalue::Use(op, _) | Rvalue::Cast(_, op, _) => {
				rhs_account = state.resolve_operand(tcx, self.body, &self.user_locals, op);
				rhs_builder = state.resolve_builder(op);
			}
			Rvalue::Ref(_, _, place) | Rvalue::RawPtr(_, place) => {
				rhs_account = state.resolve_place(tcx, self.body, &self.user_locals, *place);
				if let Some(mp) = MirPlace::from_mir(*place) {
					rhs_builder = state.builders.get(&mp).cloned();
				}
			}
			Rvalue::Aggregate(kind, ops) => {
				// Wrapper structs like `Relay(Transfer::new(...))` preserve the inner builder.
				if matches!(**kind, AggregateKind::Adt(..)) {
					for op in ops {
						if let Some(b) = state.resolve_builder(op) {
							rhs_builder = Some(b);
							break;
						}
					}
				}
			}
			_ => {}
		}

		let Some(lhs_place) = MirPlace::from_mir(*lhs) else {
			return;
		};
		state.invalidate(&lhs_place);

		if let Some(mut acc) = rhs_account {
			// When a non-advancing `&mut self` accessor result is bound to a
			// user local (`let fee = cursor.take()?;`), specialize its identity
			// with the binding's name so distinct bindings stay distinct while
			// rebinding under the same name (`let vault = ctx.vault_mut();`)
			// keeps the same identity.
			if lhs_place.fields.is_empty()
				&& let Some(&name) = self.user_locals.get(&lhs_place.local)
				&& let AccountIdentity::MutAccessor {
					ref mut bound_name, ..
				} = acc.id && bound_name.is_none()
			{
				*bound_name = Some(name);
				acc.text = name.as_str().to_owned();
			}
			state.accounts.insert(lhs_place.clone(), acc);
		}
		if let Some(builder) = rhs_builder {
			state.builders.insert(lhs_place, builder);
		}
	}

	fn transfer_terminator(
		&self,
		bb: BasicBlock,
		terminator: &Terminator<'tcx>,
		state: &Self::State,
	) -> Vec<(BasicBlock, Self::State)> {
		let TerminatorKind::Call {
			func,
			args,
			destination,
			target: Some(target),
			..
		} = &terminator.kind
		else {
			return mir_analysis::normal_successors(terminator)
				.into_iter()
				.map(|t| (t, state.clone()))
				.collect();
		};

		let tcx = self.cx.tcx;
		let mut next = state.clone();
		let Some(dest) = MirPlace::from_mir(*destination) else {
			return vec![(*target, next)];
		};
		next.invalidate(&dest);

		let Some(callee) = mir_analysis::call_callee(tcx, self.body, func) else {
			return vec![(*target, next)];
		};

		let dest_ty = destination.ty(self.body, tcx).ty;
		if let Some(builder) = self.classify_token_constructor(callee, dest_ty, args, state) {
			next.builders.insert(dest, builder);
			return vec![(*target, next)];
		}

		// Propagate builders through `Try::branch`, `unwrap`/`expect`/`map_err`, or
		// transparent selector functions returning the exact type of a single builder arg.
		if passes_receiver_through(tcx, callee)
			&& let Some(arg0) = args.first()
			&& let Some(builder) = state.resolve_builder(&arg0.node)
		{
			next.builders.insert(dest.clone(), builder);
		} else {
			let matching_builders: Vec<_> = args
				.iter()
				.filter(|arg| arg.node.ty(self.body, tcx) == dest_ty)
				.filter_map(|arg| state.resolve_builder(&arg.node))
				.collect();
			if matching_builders.len() == 1 {
				next.builders
					.insert(dest.clone(), matching_builders[0].clone());
			}
		}

		let method = tcx.item_name(callee);
		let method = method.as_str();

		// Token view functions (`TokenAccount::from_account_view(vault)`) and program
		// state loaders (`PoolState::load(vault)`).
		if is_program_state_loader(tcx, callee, args.len())
			&& let Some(arg0) = args.first()
			&& let Some(mut acc) =
				state.resolve_operand(tcx, self.body, &self.user_locals, &arg0.node)
		{
			acc.is_view = true;
			next.accounts.insert(dest, acc);
			return vec![(*target, next)];
		}

		// Method calls on an account or view.
		if let Some(arg0) = args.first()
			&& let Some(receiver_key) =
				state.resolve_operand(tcx, self.body, &self.user_locals, &arg0.node)
		{
			if TOKEN_VIEW_METHODS.contains(&method) && !receiver_key.is_view {
				next.accounts.insert(
					dest,
					AccountKey {
						is_view: true,
						..receiver_key
					},
				);
			} else if is_advancing_method(tcx, callee) {
				next.accounts.insert(
					dest,
					AccountKey {
						id: AccountIdentity::AdvancingCall(Box::new(receiver_key.id), bb),
						text: format!("{}.{method}()", receiver_key.text),
						is_view: false,
					},
				);
			} else if passes_receiver_through(tcx, callee) {
				next.accounts.insert(dest, receiver_key);
			} else if mutates_receiver(tcx, callee) && args.len() == 1 {
				let bound_name = dest
					.fields
					.is_empty()
					.then(|| self.user_locals.get(&dest.local).copied())
					.flatten();
				let text = bound_name.map_or_else(
					|| format!("{}.{method}()", receiver_key.text),
					|name| name.as_str().to_owned(),
				);
				next.accounts.insert(
					dest,
					AccountKey {
						id: AccountIdentity::MutAccessor {
							receiver: Box::new(receiver_key.id),
							callee,
							bound_name,
						},
						text,
						is_view: false,
					},
				);
			} else if method == "get"
				&& tcx.crate_name(callee.krate).as_str() == "core"
				&& let Some(idx_arg) = args.get(1)
				&& let Some(arg_key) = self.arg_key_text(&idx_arg.node, idx_arg.span)
			{
				let arg_display = self
					.snippet(idx_arg.span)
					.unwrap_or_else(|| arg_key.clone());
				next.accounts.insert(
					dest,
					AccountKey {
						id: AccountIdentity::Call {
							receiver: Box::new(receiver_key.id),
							callee,
							args: vec![arg_key],
						},
						text: format!("{}.get({arg_display})", receiver_key.text),
						is_view: false,
					},
				);
			}
		}

		vec![(*target, next)]
	}
}

struct AmountReadEvent {
	bb: BasicBlock,
	dest: Local,
	account: Option<AccountKey>,
}

struct TokenCpiEvent {
	bb: BasicBlock,
	after_bb: BasicBlock,
	span: Span,
	builder: BuilderInfo,
}

/// Custody tier check on the real MIR CFG:
/// 1. Every path from `START_BLOCK` to `cpi_bb` must observe a read of `dest`
///    with no other CPI in between.
/// 2. Every returning path from `cpi_after_bb` must observe a read of `dest`
///    before any other CPI or `Return` (skipping `Try::branch` `Break` edges).
fn custody_transfer_is_unaccounted<'tcx>(
	tcx: TyCtxt<'tcx>,
	body: &mir::Body<'tcx>,
	cpi_bb: BasicBlock,
	cpi_after_bb: BasicBlock,
	dest: &AccountIdentity,
	reads: &[AmountReadEvent],
	all_cpi_bbs: &HashSet<BasicBlock>,
) -> bool {
	let read_bbs: HashSet<BasicBlock> = reads
		.iter()
		.filter(|r| {
			r.account
				.as_ref()
				.is_some_and(|k| k.id.matches_custody(dest))
		})
		.map(|r| r.bb)
		.collect();

	// 1. Forward must-analysis from START_BLOCK to cpi_bb: has a clean read occurred?
	let mut before_states: Vec<Option<bool>> = vec![None; body.basic_blocks.len()];
	let mut queue = VecDeque::new();
	before_states[mir::START_BLOCK.as_usize()] = Some(false);
	queue.push_back(mir::START_BLOCK);
	while let Some(bb) = queue.pop_front() {
		if bb == cpi_bb {
			continue;
		}
		let Some(mut has_read) = before_states[bb.as_usize()] else {
			continue;
		};
		if read_bbs.contains(&bb) {
			has_read = true;
		} else if all_cpi_bbs.contains(&bb) {
			has_read = false;
		}
		for next in mir_analysis::normal_successors(body.basic_blocks[bb].terminator()) {
			match before_states[next.as_usize()] {
				None => {
					before_states[next.as_usize()] = Some(has_read);
					queue.push_back(next);
				}
				Some(existing) => {
					let joined = existing && has_read;
					if joined != existing {
						before_states[next.as_usize()] = Some(joined);
						queue.push_back(next);
					}
				}
			}
		}
	}
	if before_states[cpi_bb.as_usize()] != Some(true) {
		return true;
	}

	// 2. Forward check from `cpi_after_bb`: must hit a read of `dest` before
	//    any other CPI or `Return` along every non-error exit path.
	#[derive(Clone, Copy, PartialEq, Eq)]
	enum AfterState {
		NeedRead,
		FoundRead,
		BlockedByCpi,
	}
	let mut after_states: Vec<Option<AfterState>> = vec![None; body.basic_blocks.len()];
	let mut queue = VecDeque::new();
	after_states[cpi_after_bb.as_usize()] = Some(AfterState::NeedRead);
	queue.push_back(cpi_after_bb);
	while let Some(bb) = queue.pop_front() {
		let Some(mut state) = after_states[bb.as_usize()] else {
			continue;
		};
		if state == AfterState::NeedRead {
			if read_bbs.contains(&bb) {
				state = AfterState::FoundRead;
			} else if all_cpi_bbs.contains(&bb) && bb != cpi_bb {
				state = AfterState::BlockedByCpi;
			}
		}
		let term = body.basic_blocks[bb].terminator();
		if matches!(term.kind, TerminatorKind::Return) {
			if state != AfterState::FoundRead {
				return true;
			}
			continue;
		}
		// Skip early-return `Break` arms of subsequent `?` calls (e.g. `as_token_2022_account()?`)
		// after the CPI because error returns abort the transaction.
		let successors = if let TerminatorKind::Call {
			func,
			destination,
			target: Some(next_bb),
			..
		} = &term.kind
			&& mir_analysis::call_callee(tcx, body, func)
				.is_some_and(|callee| mir_analysis::is_try_branch(tcx, callee))
		{
			if let TerminatorKind::SwitchInt { targets, .. } =
				&body.basic_blocks[*next_bb].terminator().kind
				&& let Some(cont_bb) = mir_analysis::control_flow_continue_target(
					tcx,
					destination.ty(body, tcx).ty,
					targets,
				) {
				vec![cont_bb]
			} else {
				vec![*next_bb]
			}
		} else {
			mir_analysis::normal_successors(term)
		};
		for next in successors {
			match after_states[next.as_usize()] {
				None => {
					after_states[next.as_usize()] = Some(state);
					queue.push_back(next);
				}
				Some(existing) => {
					let joined = match (existing, state) {
						(AfterState::BlockedByCpi, _) | (_, AfterState::BlockedByCpi) => {
							AfterState::BlockedByCpi
						}
						(AfterState::NeedRead, _) | (_, AfterState::NeedRead) => {
							AfterState::NeedRead
						}
						(AfterState::FoundRead, AfterState::FoundRead) => AfterState::FoundRead,
					};
					if joined != existing {
						after_states[next.as_usize()] = Some(joined);
						queue.push_back(next);
					}
				}
			}
		}
	}

	false
}

/// Value provenance lattice for snapshot staleness analysis of a single CPI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ValClass {
	Unknown,
	Const,
	Snapshot,
	Reload,
	Delta,
	ReloadDerived,
}

impl ValClass {
	fn join(self, other: Self) -> Self {
		if self == other {
			return self;
		}
		if matches!(self, Self::Snapshot) || matches!(other, Self::Snapshot) {
			return Self::Snapshot;
		}
		Self::Unknown
	}

	fn is_reload_or_derived(self) -> bool {
		matches!(self, Self::Reload | Self::Delta | Self::ReloadDerived)
	}
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ValState {
	locals: BTreeMap<Local, ValClass>,
}

impl ValState {
	fn get(&self, local: Local) -> ValClass {
		self.locals
			.get(&local)
			.copied()
			.unwrap_or(ValClass::Unknown)
	}

	fn set(&mut self, local: Local, class: ValClass) {
		if class == ValClass::Unknown {
			self.locals.remove(&local);
		} else {
			self.locals.insert(local, class);
		}
	}

	fn operand_class(&self, op: &Operand<'_>) -> ValClass {
		match op {
			Operand::Constant(_) => ValClass::Const,
			Operand::Copy(p) | Operand::Move(p) => {
				if p.projection.iter().any(|elem| {
					matches!(
						elem,
						PlaceElem::Downcast(Some(name), _)
							if matches!(name.as_str(), "Break" | "Err")
					)
				}) {
					return ValClass::Unknown;
				}
				self.get(p.local)
			}
			Operand::RuntimeChecks(_) => ValClass::Unknown,
		}
	}

	fn join_with(&mut self, other: &Self) {
		let all_keys: Vec<Local> = self
			.locals
			.keys()
			.chain(other.locals.keys())
			.copied()
			.collect();
		for key in all_keys {
			let joined = self.get(key).join(other.get(key));
			self.set(key, joined);
		}
	}
}

struct SnapshotTransfer<'tcx> {
	tcx: TyCtxt<'tcx>,
	body: &'tcx mir::Body<'tcx>,
	pre_read_bbs: HashMap<BasicBlock, Local>,
	post_read_bbs: HashMap<BasicBlock, Local>,
}

impl<'tcx> SnapshotTransfer<'tcx> {
	fn combine_binary(&self, op_name: &str, left: ValClass, right: ValClass) -> ValClass {
		if is_comparison_name(op_name) {
			return ValClass::Unknown;
		}
		if is_subtraction_name(op_name) {
			if left == ValClass::Reload && right == ValClass::Snapshot {
				return ValClass::Delta;
			}
			if op_name == "abs_diff" && left == ValClass::Snapshot && right == ValClass::Reload {
				return ValClass::Delta;
			}
		}
		if is_addition_name(op_name)
			&& ((left == ValClass::Snapshot && right == ValClass::Delta)
				|| (left == ValClass::Delta && right == ValClass::Snapshot))
		{
			return ValClass::ReloadDerived;
		}
		if left == ValClass::Snapshot || right == ValClass::Snapshot {
			return ValClass::Snapshot;
		}
		if left.is_reload_or_derived() || right.is_reload_or_derived() {
			return ValClass::ReloadDerived;
		}
		ValClass::Unknown
	}

	fn binop_name(op: BinOp) -> Option<&'static str> {
		Some(match op {
			BinOp::Add | BinOp::AddUnchecked | BinOp::AddWithOverflow => "add",
			BinOp::Sub | BinOp::SubUnchecked | BinOp::SubWithOverflow => "sub",
			BinOp::Mul | BinOp::MulUnchecked | BinOp::MulWithOverflow => "mul",
			BinOp::Div => "div",
			BinOp::Rem => "rem",
			BinOp::Eq => "eq",
			BinOp::Ne => "ne",
			BinOp::Lt => "lt",
			BinOp::Le => "le",
			BinOp::Gt => "gt",
			BinOp::Ge => "ge",
			BinOp::Cmp => "cmp",
			BinOp::BitAnd => "bitand",
			BinOp::BitOr => "bitor",
			BinOp::BitXor => "bitxor",
			BinOp::Shl | BinOp::ShlUnchecked => "shl",
			BinOp::Shr | BinOp::ShrUnchecked => "shr",
			BinOp::Offset => return None,
		})
	}

	fn is_core_integer_call(
		&self,
		callee: DefId,
		args: &[rustc_span::Spanned<Operand<'tcx>>],
	) -> bool {
		self.tcx.crate_name(callee.krate).as_str() == "core"
			&& args
				.first()
				.is_some_and(|arg0| arg0.node.ty(self.body, self.tcx).peel_refs().is_integral())
	}

	fn is_passthrough_call(&self, callee: DefId) -> bool {
		if mir_analysis::is_try_branch(self.tcx, callee) {
			return true;
		}
		let name = self.tcx.item_name(callee);
		self.tcx.crate_name(callee.krate).as_str() == "core"
			&& UNWRAPPING_METHODS.contains(&name.as_str())
	}

	fn classify_call_result(
		&self,
		callee: DefId,
		args: &[rustc_span::Spanned<Operand<'tcx>>],
		state: &ValState,
	) -> ValClass {
		if self.is_passthrough_call(callee) {
			return args
				.first()
				.map_or(ValClass::Unknown, |arg| state.operand_class(&arg.node));
		}
		if self.is_core_integer_call(callee, args) {
			let name = self.tcx.item_name(callee);
			return match args {
				[left, right] => {
					self.combine_binary(
						name.as_str(),
						state.operand_class(&left.node),
						state.operand_class(&right.node),
					)
				}
				[only] => state.operand_class(&only.node),
				_ => ValClass::Unknown,
			};
		}
		ValClass::Unknown
	}
}

fn is_stale_comparison(left: ValClass, right: ValClass) -> bool {
	(left == ValClass::Snapshot && !(right == ValClass::Const || right.is_reload_or_derived()))
		|| (right == ValClass::Snapshot
			&& !(left == ValClass::Const || left.is_reload_or_derived()))
}

impl<'tcx> ForwardTransfer<'tcx> for SnapshotTransfer<'tcx> {
	type State = ValState;

	fn join(&self, into: &mut Self::State, incoming: &Self::State) {
		into.join_with(incoming);
	}

	fn transfer_statement(&self, statement: &Statement<'tcx>, state: &mut Self::State) {
		let StatementKind::Assign(assign) = &statement.kind else {
			return;
		};
		let (lhs, rvalue) = &**assign;
		let class = match rvalue {
			Rvalue::Use(op, _) | Rvalue::Cast(_, op, _) => state.operand_class(op),
			Rvalue::UnaryOp(_, op) => state.operand_class(op),
			Rvalue::Ref(_, _, place) | Rvalue::RawPtr(_, place) => state.get(place.local),
			Rvalue::BinaryOp(op, operands) => {
				let (left, right) = &**operands;
				if let Some(name) = Self::binop_name(*op) {
					self.combine_binary(name, state.operand_class(left), state.operand_class(right))
				} else {
					ValClass::Unknown
				}
			}
			Rvalue::Aggregate(kind, ops) if matches!(**kind, AggregateKind::Tuple) => {
				if ops
					.iter()
					.any(|op| state.operand_class(op) == ValClass::Snapshot)
				{
					ValClass::Snapshot
				} else {
					ValClass::Unknown
				}
			}
			_ => ValClass::Unknown,
		};

		if lhs.projection.is_empty() {
			state.set(lhs.local, class);
		}
	}

	fn transfer_terminator(
		&self,
		bb: BasicBlock,
		terminator: &Terminator<'tcx>,
		state: &Self::State,
	) -> Vec<(BasicBlock, Self::State)> {
		let TerminatorKind::Call {
			func,
			args,
			destination,
			target: Some(target),
			..
		} = &terminator.kind
		else {
			return mir_analysis::normal_successors(terminator)
				.into_iter()
				.map(|t| (t, state.clone()))
				.collect();
		};

		let mut next = state.clone();
		if destination.projection.is_empty() {
			if self.pre_read_bbs.get(&bb) == Some(&destination.local) {
				next.set(destination.local, ValClass::Snapshot);
				return vec![(*target, next)];
			}
			if self.post_read_bbs.get(&bb) == Some(&destination.local) {
				next.set(destination.local, ValClass::Reload);
				return vec![(*target, next)];
			}

			let class = mir_analysis::call_callee(self.tcx, self.body, func)
				.map_or(ValClass::Unknown, |callee| {
					self.classify_call_result(callee, args, state)
				});
			next.set(destination.local, class);
		}
		vec![(*target, next)]
	}
}

/// Find the first post-CPI stale sink of a `Snapshot` value reachable from
/// `cpi.after_bb`.
fn find_stale_snapshot_use<'tcx>(
	tcx: TyCtxt<'tcx>,
	body: &'tcx mir::Body<'tcx>,
	cpi: &TokenCpiEvent,
	dest: &AccountIdentity,
	reads: &[AmountReadEvent],
) -> Option<Span> {
	let dominators = body.basic_blocks.dominators();
	let reachable = mir_analysis::reachable_blocks(body, cpi.after_bb);

	let mut pre_read_bbs = HashMap::new();
	let mut post_read_bbs = HashMap::new();
	for read in reads {
		if read.account.as_ref().is_some_and(|k| &k.id == dest) {
			if read.bb != cpi.bb && dominators.dominates(cpi.after_bb, read.bb) {
				post_read_bbs.insert(read.bb, read.dest);
			} else {
				pre_read_bbs.insert(read.bb, read.dest);
			}
		}
	}
	if pre_read_bbs.is_empty() {
		return None;
	}

	let transfer = SnapshotTransfer {
		tcx,
		body,
		pre_read_bbs,
		post_read_bbs,
	};
	let entry_states = mir_analysis::solve_forward(body, &transfer);

	let mut stale_spans: Vec<Span> = Vec::new();

	for (bb, data) in body.basic_blocks.iter_enumerated() {
		if !reachable.contains(&bb) {
			continue;
		}
		let Some(mut state) = entry_states[bb.as_usize()].clone() else {
			continue;
		};
		for stmt in &data.statements {
			if let StatementKind::Assign(assign) = &stmt.kind {
				let (lhs, rvalue) = &**assign;
				let span = mir_analysis::call_span(stmt.source_info.span);
				match rvalue {
					Rvalue::Aggregate(kind, ops) => {
						let is_control_flow = matches!(**kind, AggregateKind::Adt(adt_did, ..)
							if tcx.is_diagnostic_item(sym::ControlFlow, adt_did));
						if !is_control_flow
							&& ops
								.iter()
								.any(|op| state.operand_class(op) == ValClass::Snapshot)
						{
							stale_spans.push(span);
						}
					}
					Rvalue::BinaryOp(op, operands) => {
						let (left, right) = &**operands;
						if let Some(name) = SnapshotTransfer::binop_name(*op)
							&& is_comparison_name(name)
							&& is_stale_comparison(
								state.operand_class(left),
								state.operand_class(right),
							) {
							stale_spans.push(span);
						}
					}
					Rvalue::Use(op, _) | Rvalue::Cast(_, op, _)
						if state.operand_class(op) == ValClass::Snapshot
							&& (lhs.local == mir::RETURN_PLACE || !lhs.projection.is_empty()) =>
					{
						stale_spans.push(span);
					}
					_ => {}
				}
			}
			transfer.transfer_statement(stmt, &mut state);
		}

		let term = data.terminator();
		if let TerminatorKind::Call {
			func,
			args,
			destination,
			..
		} = &term.kind
		{
			let has_snapshot_arg = args
				.iter()
				.any(|arg| state.operand_class(&arg.node) == ValClass::Snapshot);
			if has_snapshot_arg {
				let span = mir_analysis::call_span(term.source_info.span);
				if let Some(callee) = mir_analysis::call_callee(tcx, body, func) {
					let name = tcx.item_name(callee);
					let name = name.as_str();
					let is_safe_op = transfer.is_passthrough_call(callee)
						|| (transfer.is_core_integer_call(callee, args)
							&& !is_comparison_name(name));
					if is_comparison_name(name)
						&& let [left, right] = &args[..]
					{
						if is_stale_comparison(
							state.operand_class(&left.node),
							state.operand_class(&right.node),
						) {
							stale_spans.push(span);
						}
					} else if !is_safe_op {
						stale_spans.push(span);
					}
					if destination.local == mir::RETURN_PLACE
						&& is_safe_op && transfer.classify_call_result(callee, args, &state)
						== ValClass::Snapshot
					{
						stale_spans.push(span);
					}
				} else {
					stale_spans.push(span);
				}
			}
		}
	}

	stale_spans.into_iter().min_by_key(|span| span.lo())
}

fn lint_custody_transfer(cx: &LateContext<'_>, invocation: Span, destination: &str) {
	diagnostics::emit(cx, REQUIRE_POST_CPI_BALANCE_RELOAD, |diag| {
		diag.span(invocation);
		diag.primary_message(format!(
			"transfer into `{destination}` is not accounted from its observed balance delta"
		));
		diag.help(
			"read the destination amount before CPI, release the destination borrow (drop or \
			 scope it), invoke the transfer, reload the amount, and use `checked_sub` for the \
			 received value",
		);
	});
}

fn lint_stale_snapshot(
	cx: &LateContext<'_>,
	invocation: Span,
	stale_use: Span,
	kind: TokenCpiKind,
	destination: &str,
) {
	diagnostics::emit(cx, REQUIRE_POST_CPI_BALANCE_RELOAD, |diag| {
		diag.span(invocation);
		diag.primary_message(format!(
			"{} into `{destination}` makes an earlier read of its balance stale",
			kind.verb()
		));
		diag.span_note(stale_use, "the pre-CPI balance snapshot is used here");
		diag.help(
			"reload the destination amount after the CPI and account from \
			 `after.checked_sub(before)` instead of trusting the snapshot",
		);
	});
}

impl<'tcx> LateLintPass<'tcx> for RequirePostCpiBalanceReload {
	fn check_fn(
		&mut self,
		cx: &LateContext<'tcx>,
		kind: FnKind<'tcx>,
		_: &'tcx rustc_hir::FnDecl<'tcx>,
		_: &'tcx rustc_hir::Body<'tcx>,
		_: Span,
		def_id: rustc_hir::def_id::LocalDefId,
	) {
		if matches!(kind, FnKind::Closure) || mir_analysis::should_skip_fn(cx, def_id) {
			return;
		}
		let Some(body) = mir_analysis::mir_body(cx.tcx, def_id) else {
			return;
		};
		let user_locals = mir_analysis::local_names(body);
		let transfer = AccountFlowTransfer {
			cx,
			body,
			user_locals: user_locals.clone(),
		};
		let entry_states = mir_analysis::solve_forward(body, &transfer);

		let mut reads = Vec::new();
		let mut all_cpi_bbs = HashSet::new();
		let mut token_cpis = Vec::new();

		for (bb, data) in body.basic_blocks.iter_enumerated() {
			let Some(mut state) = entry_states[bb.as_usize()].clone() else {
				continue;
			};
			for stmt in &data.statements {
				transfer.transfer_statement(stmt, &mut state);
			}
			let term = data.terminator();
			let TerminatorKind::Call {
				func,
				args,
				destination,
				target,
				..
			} = &term.kind
			else {
				continue;
			};
			let Some(callee) = mir_analysis::call_callee(cx.tcx, body, func) else {
				continue;
			};
			let method = cx.tcx.item_name(callee);
			let method = method.as_str();

			if method == "amount" && args.len() == 1 && destination.projection.is_empty() {
				let account = state.resolve_operand(cx.tcx, body, &user_locals, &args[0].node);
				reads.push(AmountReadEvent {
					bb,
					dest: destination.local,
					account,
				});
			}

			if is_cpi_method(method) {
				all_cpi_bbs.insert(bb);
				if let Some(after_bb) = *target
					&& let Some(receiver) = args.first()
					&& let Some(builder) = state.resolve_builder(&receiver.node)
				{
					let receiver_ty = receiver.node.ty(body, cx.tcx);
					let receiver_adt = receiver_ty.peel_refs().ty_adt_def().map(|d| d.did());
					let is_static_legacy = matches!(method, "invoke" | "invoke_signed")
						&& receiver_adt == Some(builder.builder_adt)
						&& is_legacy_builder(cx.tcx, receiver_ty);
					if !is_static_legacy {
						token_cpis.push(TokenCpiEvent {
							bb,
							after_bb,
							span: mir_analysis::call_span(term.source_info.span),
							builder,
						});
					}
				}
			}
		}

		for cpi in &token_cpis {
			let destination = cpi.builder.destination.as_ref();
			let is_custody = cpi.builder.kind.is_transfer()
				&& (is_custody_account(&cpi.builder.display)
					|| destination.is_some_and(|key| is_custody_account(&key.text)));

			if is_custody {
				let unaccounted = destination.is_none_or(|key| {
					custody_transfer_is_unaccounted(
						cx.tcx,
						body,
						cpi.bb,
						cpi.after_bb,
						&key.id,
						&reads,
						&all_cpi_bbs,
					)
				});
				if unaccounted {
					lint_custody_transfer(cx, cpi.span, &cpi.builder.display);
					continue;
				}
			}

			let Some(destination) = destination else {
				continue;
			};
			if let Some(stale_use) =
				find_stale_snapshot_use(cx.tcx, body, cpi, &destination.id, &reads)
			{
				lint_stale_snapshot(
					cx,
					cpi.span,
					stale_use,
					cpi.builder.kind,
					&cpi.builder.display,
				);
			}
		}
	}
}
