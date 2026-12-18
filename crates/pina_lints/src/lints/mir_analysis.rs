//! Shared `rustc_middle::mir` analysis engine for Pina's compiler security lints.
//!
//! `pina_lint_driver` disables MIR optimizations (`mir_opt_level = Some(0)`),
//! so `tcx.optimized_mir(def_id)` preserves exact source-level calls, drop
//! elaboration, `SwitchInt` branches, `Try::branch` desugaring, mutable-borrow
//! invalidation (`BorrowKind::Mut`), and `var_debug_info` variable names across
//! every function, closure, and coroutine body.

extern crate rustc_abi;
extern crate rustc_hir;
extern crate rustc_lint;
extern crate rustc_middle;
extern crate rustc_span;

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::collections::HashSet;
use std::collections::VecDeque;

use rustc_abi::FieldIdx;
use rustc_hir::def_id::DefId;
use rustc_hir::def_id::LocalDefId;
use rustc_lint::LateContext;
use rustc_middle::mir;
use rustc_middle::mir::BasicBlock;
use rustc_middle::mir::BorrowKind;
use rustc_middle::mir::Local;
use rustc_middle::mir::Operand;
use rustc_middle::mir::PlaceElem;
use rustc_middle::mir::RawPtrKind;
use rustc_middle::mir::Rvalue;
use rustc_middle::mir::Statement;
use rustc_middle::mir::StatementKind;
use rustc_middle::mir::Terminator;
use rustc_middle::mir::TerminatorKind;
use rustc_middle::mir::VarDebugInfoContents;
use rustc_middle::mir::interpret::AllocId;
use rustc_middle::mir::interpret::GlobalAlloc;
use rustc_middle::mir::interpret::Scalar;
use rustc_middle::ty::Ty;
use rustc_middle::ty::TyCtxt;
use rustc_middle::ty::TyKind;
use rustc_middle::ty::TypingEnv;
use rustc_span::Span;
use rustc_span::Symbol;

use crate::shared;

/// Canonical MIR place identity: root `Local` plus struct/tuple field projections,
/// peeling `Deref` projections so `*p` and `(*holder).field` unify cleanly with
/// `p` and `holder.field`.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) struct MirPlace {
	pub(crate) local: Local,
	pub(crate) fields: Vec<FieldIdx>,
}

impl MirPlace {
	pub(crate) fn local(local: Local) -> Self {
		Self {
			local,
			fields: Vec::new(),
		}
	}

	pub(crate) fn from_mir(place: mir::Place<'_>) -> Option<Self> {
		let mut fields = Vec::new();
		for elem in place.projection {
			match elem {
				PlaceElem::Deref => {}
				PlaceElem::Field(field, _) => fields.push(field),
				_ => return None,
			}
		}
		Some(Self {
			local: place.local,
			fields,
		})
	}

	pub(crate) fn is_same_or_descendant_of(&self, other: &Self) -> bool {
		self.local == other.local && self.fields.starts_with(&other.fields)
	}
}

/// Fetch the drop-elaborated MIR body for `def_id`, returning `None` if MIR is
/// unavailable or type checking failed for this body.
pub(crate) fn mir_body<'tcx>(
	tcx: TyCtxt<'tcx>,
	def_id: LocalDefId,
) -> Option<&'tcx mir::Body<'tcx>> {
	if tcx.typeck(def_id).tainted_by_errors.is_some() {
		return None;
	}
	let def_id = def_id.to_def_id();
	if !tcx.is_mir_available(def_id) {
		return None;
	}
	Some(tcx.optimized_mir(def_id))
}

/// Extract the canonical [`MirPlace`] from a `Copy`/`Move` operand.
pub(crate) fn operand_place(operand: &Operand<'_>) -> Option<MirPlace> {
	match operand {
		Operand::Copy(place) | Operand::Move(place) => MirPlace::from_mir(*place),
		Operand::Constant(_) | Operand::RuntimeChecks(_) => None,
	}
}

/// Resolve a `TerminatorKind::Call` callee operand to its [`DefId`].
pub(crate) fn call_callee<'tcx>(
	tcx: TyCtxt<'tcx>,
	body: &mir::Body<'tcx>,
	func: &Operand<'tcx>,
) -> Option<DefId> {
	let ty = func.ty(body, tcx);
	match *ty.kind() {
		TyKind::FnDef(def_id, _) => Some(def_id),
		_ => None,
	}
}

/// Whether a `var_debug_info` binding originates from compiler desugaring
/// (such as `?`'s synthetic `val` / `residual` locals).
fn is_desugared_var(body: &mir::Body<'_>, info: &mir::VarDebugInfo<'_>) -> bool {
	body.source_scopes[info.source_info.scope]
		.span
		.desugaring_kind()
		.is_some()
}

/// Resolve user-visible variable names from `body.var_debug_info`, including
/// projected upvar captures inside closures and coroutines.
pub(crate) fn place_names(body: &mir::Body<'_>) -> HashMap<MirPlace, Symbol> {
	let mut names = HashMap::new();
	for info in &body.var_debug_info {
		if is_desugared_var(body, info) {
			continue;
		}
		if let VarDebugInfoContents::Place(place) = info.value
			&& let Some(mir_place) = MirPlace::from_mir(place)
		{
			names.entry(mir_place).or_insert(info.name);
		}
	}
	names
}

/// Resolve user-visible bare local names from `body.var_debug_info`.
pub(crate) fn local_names(body: &mir::Body<'_>) -> HashMap<Local, Symbol> {
	let mut names = HashMap::new();
	for info in &body.var_debug_info {
		if is_desugared_var(body, info) {
			continue;
		}
		if let VarDebugInfoContents::Place(place) = info.value
			&& place.projection.is_empty()
		{
			names.entry(place.local).or_insert(info.name);
		}
	}
	names
}

/// Collect every `Local` that roots a user-visible `var_debug_info` place
/// (both bare user locals and coroutine/closure capture environment locals).
pub(crate) fn named_locals(body: &mir::Body<'_>) -> HashSet<Local> {
	place_names(body)
		.into_keys()
		.map(|place| place.local)
		.collect()
}

/// Build a dot-separated display name (`holder.clock`) for a [`MirPlace`] using
/// `var_debug_info` and ADT field names (including closure/coroutine captures).
pub(crate) fn place_display_name<'tcx>(
	tcx: TyCtxt<'tcx>,
	body: &mir::Body<'tcx>,
	names: &HashMap<MirPlace, Symbol>,
	place: &MirPlace,
) -> Option<String> {
	// Find the longest prefix of `place` that has a user-visible debug name
	// (handles both plain locals and coroutine/closure upvar captures like `(*_1).0`).
	let mut prefix_len = None;
	for len in (0..=place.fields.len()).rev() {
		let candidate = MirPlace {
			local: place.local,
			fields: place.fields[..len].to_vec(),
		};
		if names.contains_key(&candidate) {
			prefix_len = Some(len);
			break;
		}
	}
	let prefix_len = prefix_len?;
	let prefix = MirPlace {
		local: place.local,
		fields: place.fields[..prefix_len].to_vec(),
	};
	let mut current = names[&prefix].as_str().to_owned();
	if prefix_len == place.fields.len() {
		return Some(current);
	}
	let mut ty = body.local_decls[place.local].ty;
	for (idx, &field) in place.fields.iter().enumerate() {
		let peeled = ty.peel_refs();
		match peeled.kind() {
			TyKind::Adt(adt, args) => {
				let field_def = &adt.non_enum_variant().fields[field];
				if idx >= prefix_len {
					current.push('.');
					current.push_str(field_def.name.as_str());
				}
				ty = field_def.ty(tcx, args).skip_norm_wip();
			}
			TyKind::Closure(_, args) => {
				let upvars = args.as_closure().upvar_tys();
				ty = *upvars.get(field.as_usize())?;
			}
			TyKind::Coroutine(_, args) => {
				let upvars = args.as_coroutine().upvar_tys();
				ty = *upvars.get(field.as_usize())?;
			}
			_ => return None,
		}
	}
	Some(current)
}

/// Whether `def_id` is a method from the `pina` crate whose name is in `methods`.
pub(crate) fn is_pina_method(tcx: TyCtxt<'_>, def_id: DefId, methods: &[&str]) -> bool {
	tcx.crate_name(def_id.krate).as_str() == "pina"
		&& methods.contains(&tcx.item_name(def_id).as_str())
}

/// Whether `def_id` is one of `core::result::Result::<methods>`.
pub(crate) fn is_result_method(tcx: TyCtxt<'_>, def_id: DefId, methods: &[&str]) -> bool {
	let method = tcx.item_name(def_id);
	if !methods.contains(&method.as_str()) || tcx.crate_name(def_id.krate).as_str() != "core" {
		return false;
	}
	shared::cached_def_path_str(tcx, def_id).contains("::result::Result")
}

/// Whether `def_id` is `core::ops::Try::branch`.
pub(crate) fn is_try_branch(tcx: TyCtxt<'_>, def_id: DefId) -> bool {
	tcx.crate_name(def_id.krate).as_str() == "core"
		&& shared::cached_def_path_str(tcx, def_id).ends_with("::ops::Try::branch")
}

/// Whether `value` is the discriminant of `ControlFlow::Continue` for `ty`.
pub(crate) fn is_control_flow_continue_discriminant<'tcx>(
	tcx: TyCtxt<'tcx>,
	ty: Ty<'tcx>,
	value: u128,
) -> bool {
	let TyKind::Adt(adt, _) = ty.peel_refs().kind() else {
		return false;
	};
	for (variant_idx, variant) in adt.variants().iter_enumerated() {
		if variant.name.as_str() == "Continue" {
			return adt.discriminant_for_variant(tcx, variant_idx).val == value;
		}
	}
	false
}

/// Return the `ControlFlow::Continue` target block of a `?` `SwitchInt`.
pub(crate) fn control_flow_continue_target<'tcx>(
	tcx: TyCtxt<'tcx>,
	ty: Ty<'tcx>,
	targets: &mir::SwitchTargets,
) -> Option<BasicBlock> {
	targets
		.iter()
		.find(|(val, _)| is_control_flow_continue_discriminant(tcx, ty, *val))
		.map(|(_, target)| target)
}

/// Whether `definition`'s type contains no `UnsafeCell` (`Freeze`).
pub(crate) fn definition_type_is_freeze(tcx: TyCtxt<'_>, definition: DefId) -> bool {
	let typing_env = TypingEnv::post_analysis(tcx, definition);
	tcx.type_of(definition)
		.instantiate_identity()
		.skip_norm_wip()
		.is_freeze(tcx, typing_env)
}

/// Whether a MIR `AllocId` (and every provenance pointer reachable from it)
/// only references compile-time immutable, `Freeze` memory.
pub(crate) fn alloc_is_trusted_static(
	tcx: TyCtxt<'_>,
	alloc_id: AllocId,
	visited: &mut HashSet<AllocId>,
) -> bool {
	if !visited.insert(alloc_id) {
		return true;
	}
	match tcx.try_get_global_alloc(alloc_id) {
		Some(GlobalAlloc::Static(def_id)) => {
			!tcx.is_mutable_static(def_id) && definition_type_is_freeze(tcx, def_id)
		}
		Some(GlobalAlloc::Memory(const_alloc)) => {
			const_alloc
				.inner()
				.provenance()
				.ptrs()
				.iter()
				.all(|(_, prov)| alloc_is_trusted_static(tcx, prov.alloc_id(), visited))
		}
		_ => false,
	}
}

/// Whether a MIR `Const` operand originates strictly from compile-time immutable,
/// `Freeze` memory (never from a `static mut` or interior-mutable `static`).
pub(crate) fn mir_const_is_trusted<'tcx>(
	tcx: TyCtxt<'tcx>,
	typing_env: TypingEnv<'tcx>,
	constant: &mir::Const<'tcx>,
) -> bool {
	match constant {
		mir::Const::Val(val, ty) => {
			if !ty.is_freeze(tcx, typing_env) {
				return false;
			}
			match val {
				mir::ConstValue::ZeroSized => true,
				mir::ConstValue::Scalar(Scalar::Int(_)) => true,
				mir::ConstValue::Scalar(Scalar::Ptr(ptr, _)) => {
					alloc_is_trusted_static(tcx, ptr.provenance.alloc_id(), &mut HashSet::new())
				}
				mir::ConstValue::Slice { alloc_id, .. }
				| mir::ConstValue::Indirect { alloc_id, .. } => {
					alloc_is_trusted_static(tcx, *alloc_id, &mut HashSet::new())
				}
			}
		}
		mir::Const::Unevaluated(uneval, ty) => {
			if !ty.is_freeze(tcx, typing_env) {
				return false;
			}
			let Ok(evaluated) = tcx.const_eval_resolve(typing_env, *uneval, rustc_span::DUMMY_SP)
			else {
				return false;
			};
			let eval_const = mir::Const::Val(evaluated, *ty);
			mir_const_is_trusted(tcx, typing_env, &eval_const)
		}
		mir::Const::Ty(..) => false,
	}
}

/// Extract a direct `GlobalAlloc::Static(def_id)` referenced by a MIR constant
/// pointer (e.g. `&sysvar::clock::ID`).
pub(crate) fn mir_const_static_def<'tcx>(
	tcx: TyCtxt<'tcx>,
	constant: &mir::Const<'tcx>,
) -> Option<DefId> {
	let mir::Const::Val(mir::ConstValue::Scalar(Scalar::Ptr(ptr, _)), _) = constant else {
		return None;
	};
	match tcx.try_get_global_alloc(ptr.provenance.alloc_id())? {
		GlobalAlloc::Static(def_id) => Some(def_id),
		_ => None,
	}
}

/// Forward dataflow transfer interface over a MIR CFG.
pub(crate) trait ForwardTransfer<'tcx> {
	type State: Clone + Default + PartialEq;

	/// Merge `incoming` into `into`.
	fn join(&self, into: &mut Self::State, incoming: &Self::State);

	fn transfer_statement(&self, statement: &Statement<'tcx>, state: &mut Self::State);

	fn transfer_terminator(
		&self,
		bb: BasicBlock,
		terminator: &Terminator<'tcx>,
		state: &Self::State,
	) -> Vec<(BasicBlock, Self::State)>;
}

/// Solve a forward dataflow problem from `A::State::default()` over `body.basic_blocks`.
pub(crate) fn solve_forward<'tcx, A: ForwardTransfer<'tcx>>(
	body: &mir::Body<'tcx>,
	analysis: &A,
) -> Vec<Option<A::State>> {
	solve_forward_with_entry(body, analysis, A::State::default())
}

/// Solve a forward dataflow problem from an explicit `entry_state` to fixed point.
///
/// Unreachable blocks remain `None`. Normal CFG edges propagate state; panic
/// unwind edges are ignored because panics abort Solana execution without
/// rejoining normal control flow.
pub(crate) fn solve_forward_with_entry<'tcx, A: ForwardTransfer<'tcx>>(
	body: &mir::Body<'tcx>,
	analysis: &A,
	entry_state: A::State,
) -> Vec<Option<A::State>> {
	let block_count = body.basic_blocks.len();
	let mut entry_states: Vec<Option<A::State>> = vec![None; block_count];
	let mut worklist = VecDeque::new();

	entry_states[mir::START_BLOCK.as_usize()] = Some(entry_state);
	worklist.push_back(mir::START_BLOCK);

	while let Some(bb) = worklist.pop_front() {
		let Some(mut state) = entry_states[bb.as_usize()].clone() else {
			continue;
		};
		let data = &body.basic_blocks[bb];
		for stmt in &data.statements {
			analysis.transfer_statement(stmt, &mut state);
		}
		let successors = analysis.transfer_terminator(bb, data.terminator(), &state);
		for (target, out_state) in successors {
			let slot = &mut entry_states[target.as_usize()];
			match slot {
				None => {
					*slot = Some(out_state);
					worklist.push_back(target);
				}
				Some(existing) => {
					let previous = existing.clone();
					analysis.join(existing, &out_state);
					if (*existing).ne(&previous) {
						worklist.push_back(target);
					}
				}
			}
		}
	}

	entry_states
}

/// Standard normal (non-unwind) successor edges of a MIR terminator.
pub(crate) fn normal_successors(terminator: &Terminator<'_>) -> Vec<BasicBlock> {
	match &terminator.kind {
		TerminatorKind::Goto { target }
		| TerminatorKind::Drop { target, .. }
		| TerminatorKind::Assert { target, .. }
		| TerminatorKind::FalseEdge {
			real_target: target,
			..
		}
		| TerminatorKind::FalseUnwind {
			real_target: target,
			..
		} => vec![*target],
		TerminatorKind::SwitchInt { targets, .. } => {
			let mut out = Vec::with_capacity(targets.all_targets().len());
			for target in targets.all_targets() {
				if !out.contains(target) {
					out.push(*target);
				}
			}
			out
		}
		TerminatorKind::Call { target, .. } => target.iter().copied().collect(),
		TerminatorKind::Yield { resume, .. } => vec![*resume],
		TerminatorKind::InlineAsm { targets, .. } => targets.to_vec(),
		TerminatorKind::Return
		| TerminatorKind::UnwindResume
		| TerminatorKind::UnwindTerminate(_)
		| TerminatorKind::Unreachable
		| TerminatorKind::CoroutineDrop
		| TerminatorKind::TailCall { .. } => Vec::new(),
	}
}

/// Compute all basic blocks reachable along normal (non-unwind) edges from `start`.
pub(crate) fn reachable_blocks(body: &mir::Body<'_>, start: BasicBlock) -> HashSet<BasicBlock> {
	let mut visited = HashSet::new();
	let mut queue = VecDeque::new();
	visited.insert(start);
	queue.push_back(start);
	while let Some(bb) = queue.pop_front() {
		for next in normal_successors(body.basic_blocks[bb].terminator()) {
			if visited.insert(next) {
				queue.push_back(next);
			}
		}
	}
	visited
}

/// Shared lattice state for Pina's assertion-dominance lints
/// (`require_program_check_before_cpi`, `require_sysvar_assert_before_sysvar_use`,
/// `require_canonical_bump_before_pda_write`).
///
/// Tracks:
/// - `verified`: places proven by a checked assertion on every incoming path.
/// - `trusted_ids`: places known to hold a compile-time immutable `Freeze` ID.
/// - `pending_proofs`: `Result` locals awaiting `?` / `unwrap()` / `expect()`.
/// - `pending_branches`: `ControlFlow` locals produced by `Try::branch`.
/// - `pending_discrs`: discriminant locals awaiting `SwitchInt`.
/// - `continue_carries`: `ControlFlow` locals on the `Continue` edge carrying
///   their proven receiver place into the unwrapped binding.
/// - `direct_statics`: compiler temporaries directly initialized from a static
///   (never user-bound aliases) for strict canonical-ID checks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ProofState {
	pub(crate) verified: BTreeSet<MirPlace>,
	pub(crate) trusted_ids: BTreeSet<MirPlace>,
	pub(crate) pending_proofs: BTreeMap<MirPlace, MirPlace>,
	pub(crate) pending_branches: BTreeMap<MirPlace, MirPlace>,
	pub(crate) pending_discrs: BTreeMap<MirPlace, (MirPlace, MirPlace)>,
	pub(crate) continue_carries: BTreeMap<MirPlace, MirPlace>,
	pub(crate) direct_statics: BTreeMap<Local, DefId>,
	/// Compiler temporaries borrowing or copying an underlying place (e.g.
	/// `_tmp = &holder.program`), used to map method receivers back to their
	/// canonical source place.
	pub(crate) temp_aliases: BTreeMap<Local, MirPlace>,
}

impl ProofState {
	/// Resolve compiler-temporary aliases back to their canonical source place.
	pub(crate) fn resolve_place(&self, place: &MirPlace) -> MirPlace {
		let mut current = place.clone();
		for _ in 0..8 {
			if let Some(base) = self.temp_aliases.get(&current.local) {
				let mut fields = base.fields.clone();
				fields.extend(current.fields);
				current = MirPlace {
					local: base.local,
					fields,
				};
			} else {
				break;
			}
		}
		current
	}

	/// Resolve an operand's place through compiler-temporary aliases.
	pub(crate) fn resolve_operand(&self, operand: &Operand<'_>) -> Option<MirPlace> {
		operand_place(operand).map(|p| self.resolve_place(&p))
	}

	/// Must-analysis join (intersection across incoming edges).
	pub(crate) fn intersect_with(&mut self, other: &Self) {
		self.verified.retain(|p| other.verified.contains(p));
		self.trusted_ids.retain(|p| other.trusted_ids.contains(p));
		self.pending_proofs
			.retain(|k, v| other.pending_proofs.get(k) == Some(v));
		self.pending_branches.clear();
		self.pending_discrs.clear();
		self.continue_carries.clear();
		self.direct_statics.clear();
		self.temp_aliases
			.retain(|k, v| other.temp_aliases.get(k) == Some(v));
	}

	/// Invalidate `target` and all of its field descendants across persistent proof maps.
	pub(crate) fn invalidate(&mut self, target: &MirPlace) {
		self.verified
			.retain(|place| !place.is_same_or_descendant_of(target));
		self.trusted_ids
			.retain(|place| !place.is_same_or_descendant_of(target));
		self.pending_proofs.retain(|k, v| {
			!k.is_same_or_descendant_of(target) && !v.is_same_or_descendant_of(target)
		});
		self.temp_aliases
			.retain(|_, v| !v.is_same_or_descendant_of(target));
		if target.fields.is_empty() {
			self.direct_statics.remove(&target.local);
		}
	}

	/// Whether `operand` is a trusted compile-time program ID (either directly a
	/// Freeze const/static or a place proven to hold one).
	pub(crate) fn operand_is_trusted_id<'tcx>(
		&self,
		tcx: TyCtxt<'tcx>,
		typing_env: TypingEnv<'tcx>,
		operand: &Operand<'tcx>,
	) -> bool {
		match operand {
			Operand::Constant(constant) => mir_const_is_trusted(tcx, typing_env, &constant.const_),
			Operand::Copy(place) | Operand::Move(place) => {
				MirPlace::from_mir(*place).is_some_and(|mir_place| {
					self.trusted_ids.contains(&self.resolve_place(&mir_place))
				})
			}
			Operand::RuntimeChecks(_) => false,
		}
	}

	/// Whether `operand` is either verified or a trusted compile-time ID.
	pub(crate) fn operand_is_verified_or_static<'tcx>(
		&self,
		tcx: TyCtxt<'tcx>,
		typing_env: TypingEnv<'tcx>,
		operand: &Operand<'tcx>,
	) -> bool {
		match operand {
			Operand::Constant(constant) => mir_const_is_trusted(tcx, typing_env, &constant.const_),
			Operand::Copy(place) | Operand::Move(place) => {
				MirPlace::from_mir(*place).is_some_and(|mir_place| {
					self.verified.contains(&self.resolve_place(&mir_place))
				})
			}
			Operand::RuntimeChecks(_) => false,
		}
	}

	/// Apply the standard MIR statement transfer rules for `ProofState`:
	/// - Mutable borrows and raw mutable pointers invalidate their target.
	/// - Assignments evaluate RHS provenance, invalidate LHS, then propagate
	///   verified/trusted/pending/direct-static facts to LHS.
	pub(crate) fn transfer_statement<'tcx>(
		&mut self,
		tcx: TyCtxt<'tcx>,
		typing_env: TypingEnv<'tcx>,
		named_locals: &HashSet<Local>,
		statement: &Statement<'tcx>,
	) {
		let StatementKind::Assign(assign) = &statement.kind else {
			return;
		};
		let (lhs, rvalue) = &**assign;
		// 1. Evaluate RHS facts BEFORE invalidating LHS.
		let mut mut_invalidated = None;
		let mut rhs_verified = false;
		let mut rhs_trusted = false;
		let mut rhs_pending_proof = None;
		let mut rhs_pending_branch = None;
		let mut rhs_pending_discr = None;
		let mut rhs_direct_static = None;
		let mut rhs_alias = None;

		match rvalue {
			Rvalue::Ref(_, BorrowKind::Mut { .. }, target)
			| Rvalue::RawPtr(RawPtrKind::Mut, target) => {
				mut_invalidated = MirPlace::from_mir(*target).map(|p| self.resolve_place(&p));
			}
			Rvalue::Ref(_, BorrowKind::Shared | BorrowKind::Fake(_), target)
			| Rvalue::RawPtr(RawPtrKind::Const | RawPtrKind::FakeForPtrMetadata, target) => {
				if let Some(src) = MirPlace::from_mir(*target) {
					let resolved = self.resolve_place(&src);
					rhs_verified = self.verified.contains(&resolved);
					rhs_trusted = self.trusted_ids.contains(&resolved);
					rhs_alias = Some(resolved);
					if src.fields.is_empty() {
						rhs_direct_static = self.direct_statics.get(&target.local).copied();
					}
				}
			}
			Rvalue::Use(op, _) | Rvalue::Cast(_, op, _) => {
				match op {
					Operand::Constant(constant) => {
						if mir_const_is_trusted(tcx, typing_env, &constant.const_) {
							rhs_trusted = true;
							rhs_verified = true;
						}
						rhs_direct_static = mir_const_static_def(tcx, &constant.const_);
					}
					Operand::Copy(place) | Operand::Move(place) => {
						// Check if this reads `(branch as Continue).0` on the Continue edge.
						if let Some(base_branch) = downcast_base_place(*place)
							&& let Some(carried) = self.continue_carries.get(&base_branch)
						{
							rhs_verified = self.verified.contains(carried);
							rhs_alias = Some(carried.clone());
						} else if let Some(src) = MirPlace::from_mir(*place) {
							let resolved = self.resolve_place(&src);
							rhs_verified = self.verified.contains(&resolved);
							rhs_trusted = self.trusted_ids.contains(&resolved);
							rhs_pending_proof = self.pending_proofs.get(&src).cloned();
							rhs_pending_branch = self.pending_branches.get(&src).cloned();
							rhs_alias = Some(resolved);
							if src.fields.is_empty() {
								rhs_direct_static = self.direct_statics.get(&place.local).copied();
							}
						}
					}
					Operand::RuntimeChecks(_) => {}
				}
			}
			Rvalue::Aggregate(kind, ops) => {
				if matches!(**kind, mir::AggregateKind::Array(_)) {
					// An array of trusted IDs (e.g. `&[BYTE_ID]`, `&[]`) is itself trusted.
					rhs_trusted = ops
						.iter()
						.all(|op| self.operand_is_trusted_id(tcx, typing_env, op));
				}
			}
			Rvalue::Discriminant(place) => {
				if let Some(branch_place) = MirPlace::from_mir(*place)
					&& let Some(verified_place) = self.pending_branches.get(&branch_place)
				{
					rhs_pending_discr = Some((branch_place, verified_place.clone()));
				}
			}
			_ => {}
		}

		// 2. Invalidate any mutably borrowed place and LHS (and descendants).
		if let Some(target) = mut_invalidated {
			self.invalidate(&target);
		}
		let Some(lhs_place) = MirPlace::from_mir(*lhs) else {
			return;
		};
		self.invalidate(&lhs_place);

		// 3. Apply inherited facts to LHS.
		if rhs_verified {
			self.verified.insert(lhs_place.clone());
		}
		if rhs_trusted {
			self.trusted_ids.insert(lhs_place.clone());
		}
		if let Some(pending) = rhs_pending_proof {
			self.pending_proofs.insert(lhs_place.clone(), pending);
		}
		if let Some(branch) = rhs_pending_branch {
			self.pending_branches.insert(lhs_place.clone(), branch);
		}
		if let Some(discr) = rhs_pending_discr {
			self.pending_discrs.insert(lhs_place.clone(), discr);
		}
		// Compiler temporaries remember their underlying source place so
		// receiver borrows like `_tmp = &holder.program` resolve back to
		// `holder.program`. User locals never alias back retroactively.
		if lhs_place.fields.is_empty() && !named_locals.contains(&lhs_place.local) {
			if let Some(alias) = rhs_alias
				&& alias.local != lhs_place.local
			{
				self.temp_aliases.insert(lhs_place.local, alias);
			}
			if let Some(static_def) = rhs_direct_static {
				self.direct_statics.insert(lhs_place.local, static_def);
			}
		}
	}

	/// Apply standard proof-flow terminator rules (`Try::branch`, `Result`
	/// error-side adapters & `unwrap`/`expect`, `SwitchInt` on `ControlFlow`,
	/// and generic destination invalidation).
	///
	/// Callers handle lint-specific calls (recording `pending_proofs` or
	/// propagating passthrough methods like `.address()`) before delegating
	/// unhandled terminators here.
	pub(crate) fn transfer_terminator<'tcx>(
		&self,
		tcx: TyCtxt<'tcx>,
		body: &mir::Body<'tcx>,
		terminator: &Terminator<'tcx>,
	) -> Vec<(BasicBlock, Self)> {
		match &terminator.kind {
			TerminatorKind::SwitchInt { discr, targets } => {
				if let Some(discr_place) = operand_place(discr)
					&& let Some((branch_place, verified_place)) =
						self.pending_discrs.get(&discr_place)
				{
					let branch_ty = body.local_decls[branch_place.local].ty;
					let mut out = Vec::new();
					for (value, target) in targets.iter() {
						let mut next = self.clone();
						if is_control_flow_continue_discriminant(tcx, branch_ty, value) {
							next.verified.insert(verified_place.clone());
							next.continue_carries
								.insert(branch_place.clone(), verified_place.clone());
						}
						out.push((target, next));
					}
					out.push((targets.otherwise(), self.clone()));
					return out;
				}
				normal_successors(terminator)
					.into_iter()
					.map(|target| (target, self.clone()))
					.collect()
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
				let mut next = self.clone();
				let callee = call_callee(tcx, body, func);
				let pending_from_arg0 = args
					.first()
					.and_then(|arg| operand_place(&arg.node))
					.and_then(|place| self.pending_proofs.get(&place).cloned());

				if let Some(dest) = MirPlace::from_mir(*destination) {
					next.invalidate(&dest);

					if let (Some(def_id), Some(verified_place)) = (callee, pending_from_arg0) {
						if is_try_branch(tcx, def_id) {
							next.pending_branches.insert(dest, verified_place);
						} else if is_result_method(tcx, def_id, &["map_err", "inspect_err"]) {
							next.pending_proofs.insert(dest, verified_place);
						} else if is_result_method(tcx, def_id, &["unwrap", "expect"]) {
							next.verified.insert(verified_place);
							next.verified.insert(dest);
						}
					}
				}
				vec![(target, next)]
			}
			_ => {
				normal_successors(terminator)
					.into_iter()
					.map(|target| (target, self.clone()))
					.collect()
			}
		}
	}
}

/// If `place` projects directly through an enum `Downcast` (e.g. `(branch as Continue).0`),
/// return the canonical [`MirPlace`] of the enum local.
pub(crate) fn downcast_base_place(place: mir::Place<'_>) -> Option<MirPlace> {
	matches!(place.projection.first(), Some(PlaceElem::Downcast(..)))
		.then(|| MirPlace::local(place.local))
}

/// Whether `cx`'s current function should be skipped by MIR lint passes.
pub(crate) fn should_skip_fn(cx: &LateContext<'_>, def_id: LocalDefId) -> bool {
	shared::should_skip_def(cx, def_id.to_def_id())
}

/// Collect the source callsite span for diagnostics on a MIR terminator or statement.
pub(crate) fn call_span(span: Span) -> Span {
	if span.from_expansion() {
		span.source_callsite()
	} else {
		span
	}
}
