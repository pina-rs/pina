//! Shared analysis helpers used by several Pina lints.
//!
//! The helpers collect lexical facts (calls, assignments, aliases, paths)
//! from a function body so path-sensitive lints can reason about call order
//! without duplicating traversal code.

extern crate rustc_ast;
extern crate rustc_hir;
extern crate rustc_lint;
extern crate rustc_span;

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;

use rustc_ast::LitKind;
use rustc_hir::Body;
use rustc_hir::BodyId;
use rustc_hir::Expr;
use rustc_hir::ExprKind;
use rustc_hir::HirId;
use rustc_hir::Node;
use rustc_hir::def_id::DefId;
use rustc_lint::LateContext;
use rustc_span::Span;

#[derive(Debug)]
struct SessionCache<K, V> {
	session_key: usize,
	entries: HashMap<K, V>,
}

impl<K, V> Default for SessionCache<K, V> {
	fn default() -> Self {
		Self {
			session_key: 0,
			entries: HashMap::new(),
		}
	}
}

impl<K, V> SessionCache<K, V>
where
	K: Eq + Hash,
	V: Clone,
{
	fn get(&mut self, session_key: usize, key: &K) -> Option<V> {
		if self.session_key != session_key {
			self.entries.clear();
			self.session_key = session_key;
			return None;
		}
		self.entries.get(key).cloned()
	}

	fn insert(&mut self, session_key: usize, key: K, value: V) {
		if self.session_key != session_key {
			self.entries.clear();
			self.session_key = session_key;
		}
		self.entries.insert(key, value);
	}
}

thread_local! {
	static FUNCTION_FACTS_CACHE: RefCell<SessionCache<BodyId, Rc<FunctionFacts>>> =
		RefCell::new(SessionCache::default());
	static DEF_PATH_CACHE: RefCell<SessionCache<DefId, Rc<str>>> =
		RefCell::new(SessionCache::default());
}

#[derive(Debug, Clone)]
pub struct CallInfo {
	pub span: Span,
	pub method: String,
	pub receiver: Option<String>,
	pub receiver_span: Option<Span>,
	pub path: Option<String>,
	pub def_path: Option<String>,
	pub def_crate: Option<String>,
	pub is_type_relative: bool,
	pub args: Vec<Option<String>>,
	pub arg_def_paths: Vec<Option<String>>,
	pub arg_def_crates: Vec<Option<String>>,
	pub arg_bindings: Vec<Option<HirId>>,
	pub result_binding: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AliasInfo {
	pub identity: String,
	pub binding: Option<HirId>,
}

#[derive(Debug, Clone)]
pub struct AssignmentInfo {
	pub span: Span,
	pub identity: String,
}

#[derive(Debug, Default)]
pub struct FunctionFacts {
	pub calls: Vec<CallInfo>,
	pub has_match: bool,
	pub has_byte_string: bool,
	pub paths: Vec<String>,
	pub assignments: Vec<AssignmentInfo>,
	pub aliases: HashMap<HirId, AliasInfo>,
}

pub fn collect_function_facts(cx: &LateContext<'_>, body: &Body<'_>) -> FunctionFacts {
	let mut facts = FunctionFacts::default();
	collect_from_expr(cx, body.value, &mut facts, None);
	facts
}

/// Return cached [`FunctionFacts`] for `body` within the current compiler
/// session so multiple late lint passes share one HIR walk per function body.
#[coverage(off)]
pub(crate) fn cached_function_facts(cx: &LateContext<'_>, body: &Body<'_>) -> Rc<FunctionFacts> {
	let session_key = std::ptr::from_ref(cx.tcx.sess) as usize;
	let key = body.id();
	if let Some(cached) =
		FUNCTION_FACTS_CACHE.with(|cache| cache.borrow_mut().get(session_key, &key))
	{
		return cached;
	}
	let facts = Rc::new(collect_function_facts(cx, body));
	FUNCTION_FACTS_CACHE.with(|cache| {
		cache
			.borrow_mut()
			.insert(session_key, key, Rc::clone(&facts));
	});
	facts
}

/// Return the cached `def_path_str` for `def_id` within the current compiler
/// session.
#[coverage(off)]
pub(crate) fn cached_def_path_str(cx: &LateContext<'_>, def_id: DefId) -> Rc<str> {
	let session_key = std::ptr::from_ref(cx.tcx.sess) as usize;
	if let Some(cached) = DEF_PATH_CACHE.with(|cache| cache.borrow_mut().get(session_key, &def_id))
	{
		return cached;
	}
	let path: Rc<str> = Rc::from(cx.tcx.def_path_str(def_id));
	DEF_PATH_CACHE.with(|cache| {
		cache
			.borrow_mut()
			.insert(session_key, def_id, Rc::clone(&path));
	});
	path
}

#[coverage(off)]
fn definition_identity(cx: &LateContext<'_>, def_id: DefId) -> (String, String) {
	(
		cached_def_path_str(cx, def_id).to_string(),
		cx.tcx.crate_name(def_id.krate).as_str().to_string(),
	)
}

pub(crate) fn is_pina_method(
	cx: &LateContext<'_>,
	expression: &Expr<'_>,
	methods: &[&str],
) -> bool {
	let Some(definition) = cx.typeck_results().type_dependent_def_id(expression.hir_id) else {
		return false;
	};
	cx.tcx.crate_name(definition.krate).as_str() == "pina"
		&& methods.contains(&cx.tcx.item_name(definition).as_str())
}

#[coverage(off)]
pub(crate) fn is_result_method(
	cx: &LateContext<'_>,
	expression: &Expr<'_>,
	methods: &[&str],
) -> bool {
	let ExprKind::MethodCall(segment, ..) = &expression.kind else {
		return false;
	};
	let Some(definition) = cx.typeck_results().type_dependent_def_id(expression.hir_id) else {
		return false;
	};
	let method = segment.ident.name.as_str();
	let path = cached_def_path_str(cx, definition);

	cx.tcx.crate_name(definition.krate).as_str() == "core"
		&& path.contains("::result::Result")
		&& path.rsplit("::").next() == Some(method)
		&& methods.contains(&method)
}

pub(crate) fn result_success_is_required(cx: &LateContext<'_>, expression: &Expr<'_>) -> bool {
	let mut child = expression.hir_id;

	loop {
		let parent_node = cx.tcx.parent_hir_node(child);
		let Node::Expr(parent) = parent_node else {
			return false;
		};
		match &parent.kind {
			ExprKind::Match(scrutinee, _, rustc_hir::MatchSource::TryDesugar(_))
				if scrutinee.hir_id == child =>
			{
				return true;
			}
			ExprKind::MethodCall(_, receiver, ..) if receiver.hir_id == child => {
				if is_result_method(cx, parent, &["expect", "unwrap"]) {
					return true;
				}
				if is_result_method(cx, parent, &["inspect_err", "map_err"]) {
					child = parent.hir_id;
					continue;
				}
				return false;
			}
			ExprKind::Call(callee, arguments)
				if arguments.len() == 1 && arguments[0].hir_id == child =>
			{
				let is_try_branch =
					expression_definition(cx, callee).is_some_and(|(path, crate_name)| {
						crate_name == "core" && path.ends_with("::ops::Try::branch")
					});
				if !is_try_branch {
					return false;
				}
				child = parent.hir_id;
			}
			ExprKind::Use(inner, _)
			| ExprKind::Type(inner, _)
			| ExprKind::DropTemps(inner)
			| ExprKind::UnsafeBinderCast(_, inner, _)
				if inner.hir_id == child =>
			{
				child = parent.hir_id;
			}
			_ => return false,
		}
	}
}

pub(crate) fn try_branch_argument<'a>(
	cx: &LateContext<'_>,
	expression: &'a Expr<'a>,
) -> Option<&'a Expr<'a>> {
	let ExprKind::Call(callee, arguments) = &expression.kind else {
		return None;
	};
	let [argument] = *arguments else {
		return None;
	};
	let is_try_branch = expression_definition(cx, callee).is_some_and(|(path, crate_name)| {
		crate_name == "core" && path.ends_with("::ops::Try::branch")
	});

	is_try_branch.then_some(argument)
}

fn expression_definition(cx: &LateContext<'_>, expr: &Expr<'_>) -> Option<(String, String)> {
	match &expr.kind {
		ExprKind::Path(path) => {
			match cx.qpath_res(path, expr.hir_id) {
				rustc_hir::def::Res::Def(_, def_id) => Some(definition_identity(cx, def_id)),
				_ => None,
			}
		}
		ExprKind::Unary(_, inner)
		| ExprKind::Cast(inner, _)
		| ExprKind::DropTemps(inner)
		| ExprKind::AddrOf(_, _, inner) => expression_definition(cx, inner),
		_ => None,
	}
}

pub fn receiver_name(expr: &Expr<'_>) -> Option<String> {
	expression_identity(expr)
}

pub fn expression_identity(expr: &Expr<'_>) -> Option<String> {
	match &expr.kind {
		ExprKind::Field(base, ident) => {
			expression_identity(base).map(|base| format!("{base}.{}", ident.name.as_str()))
		}
		ExprKind::Path(rustc_hir::QPath::Resolved(_, path)) => {
			Some(
				path.segments
					.iter()
					.map(|seg| seg.ident.name.as_str())
					.collect::<Vec<_>>()
					.join("::"),
			)
		}
		ExprKind::MethodCall(_, receiver, ..) => expression_identity(receiver),
		ExprKind::Match(scrutinee, ..) => expression_identity(scrutinee),
		ExprKind::Unary(_, expr)
		| ExprKind::Cast(expr, _)
		| ExprKind::DropTemps(expr)
		| ExprKind::AddrOf(_, _, expr)
		| ExprKind::Index(expr, ..) => expression_identity(expr),
		ExprKind::Block(block, _) => block.expr.and_then(expression_identity),
		ExprKind::Call(callee, args) => {
			args.first()
				.and_then(expression_identity)
				.or_else(|| expression_identity(callee))
		}
		_ => None,
	}
}

pub fn expression_local_binding(expr: &Expr<'_>) -> Option<HirId> {
	match &expr.kind {
		ExprKind::Path(rustc_hir::QPath::Resolved(_, path)) => {
			match path.res {
				rustc_hir::def::Res::Local(binding) => Some(binding),
				_ => None,
			}
		}
		ExprKind::MethodCall(_, receiver, ..) | ExprKind::Match(receiver, ..) => {
			expression_local_binding(receiver)
		}
		ExprKind::Unary(_, inner)
		| ExprKind::Cast(inner, _)
		| ExprKind::DropTemps(inner)
		| ExprKind::AddrOf(_, _, inner)
		| ExprKind::Index(inner, ..) => expression_local_binding(inner),
		ExprKind::Block(block, _) => block.expr.and_then(expression_local_binding),
		ExprKind::Call(callee, args) => {
			args.first()
				.and_then(|argument| expression_local_binding(argument))
				.or_else(|| expression_local_binding(callee))
		}
		_ => None,
	}
}

pub fn has_prior_method_with_receiver_match(
	calls: &[CallInfo],
	index: usize,
	methods: &[&str],
	receiver: &Option<String>,
) -> bool {
	calls[..index]
		.iter()
		.any(|call| methods.contains(&call.method.as_str()) && &call.receiver == receiver)
}

pub const CONTROL_FLOW_LIMITATION_HELP: &str = "heuristic limitation: this lint tracks lexical \
                                                call order and merges `if`/`match` branches, so \
                                                review branch-sensitive code manually";

pub fn should_skip_def_path(def_path: &str) -> bool {
	def_path.starts_with("pina::")
		|| def_path.split("::").any(|segment| {
			matches!(
				segment,
				"tests" | "benchmarks" | "fuzz" | "snapshots" | "pina_macros"
			)
		})
}

pub fn def_path_matches(def_path: &str, needles: &[&str]) -> bool {
	needles.iter().any(|needle| def_path.contains(needle))
}

fn collect_from_block(
	cx: &LateContext<'_>,
	block: &rustc_hir::Block<'_>,
	facts: &mut FunctionFacts,
	result_binding: Option<&str>,
) {
	for stmt in block.stmts {
		match &stmt.kind {
			rustc_hir::StmtKind::Let(local) => {
				if let Some(init) = local.init {
					let binding = match local.pat.kind {
						rustc_hir::PatKind::Binding(_, binding, ident, _) => {
							Some((binding, ident.name.as_str().to_string()))
						}
						_ => None,
					};
					if let (Some((binding, _)), Some(identity)) =
						(binding.as_ref(), expression_identity(init))
					{
						facts.aliases.insert(
							*binding,
							AliasInfo {
								identity,
								binding: expression_local_binding(init),
							},
						);
					}
					collect_from_expr(
						cx,
						init,
						facts,
						binding.as_ref().map(|(_, name)| name.as_str()),
					);
				}
			}
			rustc_hir::StmtKind::Expr(expr) | rustc_hir::StmtKind::Semi(expr) => {
				collect_from_expr(cx, expr, facts, None);
			}
			_ => {}
		}
	}
	if let Some(expr) = block.expr {
		collect_from_expr(cx, expr, facts, result_binding);
	}
}

fn collect_from_expr(
	cx: &LateContext<'_>,
	expr: &Expr<'_>,
	facts: &mut FunctionFacts,
	result_binding: Option<&str>,
) {
	collect_from_expr_inner(cx, expr, facts, result_binding, false);
}

struct ArgDefinitions {
	paths: Vec<Option<String>>,
	crates: Vec<Option<String>>,
}

#[coverage(off)]
fn collect_arg_definitions(cx: &LateContext<'_>, args: &[Expr<'_>]) -> ArgDefinitions {
	let mut paths = Vec::with_capacity(args.len());
	let mut crates = Vec::with_capacity(args.len());
	for argument in args {
		match expression_definition(cx, argument) {
			Some((path, crate_name)) => {
				paths.push(Some(path));
				crates.push(Some(crate_name));
			}
			None => {
				paths.push(None);
				crates.push(None);
			}
		}
	}
	ArgDefinitions { paths, crates }
}

#[coverage(off)]
fn collect_from_expr_inner(
	cx: &LateContext<'_>,
	expr: &Expr<'_>,
	facts: &mut FunctionFacts,
	result_binding: Option<&str>,
	forward_call_argument_binding: bool,
) {
	match &expr.kind {
		ExprKind::MethodCall(path_segment, receiver, args, _) => {
			let method = path_segment.ident.name.as_str();
			let definition = cx
				.typeck_results()
				.type_dependent_def_id(expr.hir_id)
				.map(|def_id| definition_identity(cx, def_id));
			let receiver_result_binding = is_result_method(
				cx,
				expr,
				&["expect", "inspect", "inspect_err", "map_err", "unwrap"],
			)
			.then_some(result_binding)
			.flatten();
			// A chained receiver contributes to the method result but is not itself
			// the value assigned to `result_binding`. Associating both calls with
			// the same binding would let a discarded checked loader grant provenance
			// to an unchecked value returned by a later combinator. Only resolved
			// Result methods that preserve or extract the successful value forward it.
			collect_from_expr(cx, receiver, facts, receiver_result_binding);
			for arg in *args {
				collect_from_expr(cx, arg, facts, None);
			}
			let arg_defs = collect_arg_definitions(cx, args);
			facts.calls.push(CallInfo {
				span: expr.span,
				method: method.to_string(),
				receiver: expression_identity(receiver),
				receiver_span: Some(receiver.span),
				path: None,
				def_path: definition.as_ref().map(|(path, _)| path.clone()),
				def_crate: definition.map(|(_, crate_name)| crate_name),
				is_type_relative: false,
				args: args.iter().map(expression_identity).collect(),
				arg_def_paths: arg_defs.paths,
				arg_def_crates: arg_defs.crates,
				arg_bindings: args.iter().map(expression_local_binding).collect(),
				result_binding: result_binding.map(str::to_string),
			});
		}
		ExprKind::Call(callee, args) => {
			collect_from_expr(cx, callee, facts, None);
			for arg in *args {
				let binding = forward_call_argument_binding
					.then_some(result_binding)
					.flatten();
				collect_from_expr(cx, arg, facts, binding);
			}
			if let rustc_hir::ExprKind::Path(path) = &callee.kind {
				let (path_name, is_type_relative) = match path {
					rustc_hir::QPath::Resolved(_, path) => {
						let path = path
							.segments
							.iter()
							.map(|segment| segment.ident.name.as_str())
							.collect::<Vec<_>>()
							.join("::");
						(path, false)
					}
					rustc_hir::QPath::TypeRelative(_, segment) => {
						(segment.ident.name.as_str().to_string(), true)
					}
				};
				let method = path_name
					.rsplit("::")
					.next()
					.unwrap_or(&path_name)
					.to_string();
				let definition = match cx.qpath_res(path, callee.hir_id) {
					rustc_hir::def::Res::Def(_, def_id) => Some(definition_identity(cx, def_id)),
					_ => None,
				};
				let arg_defs = collect_arg_definitions(cx, args);
				facts.calls.push(CallInfo {
					span: expr.span,
					method,
					receiver: None,
					receiver_span: None,
					path: Some(path_name),
					def_path: definition.as_ref().map(|(path, _)| path.clone()),
					def_crate: definition.map(|(_, crate_name)| crate_name),
					is_type_relative,
					args: args.iter().map(expression_identity).collect(),
					arg_def_paths: arg_defs.paths,
					arg_def_crates: arg_defs.crates,
					arg_bindings: args.iter().map(expression_local_binding).collect(),
					result_binding: result_binding.map(str::to_string),
				});
			}
		}
		ExprKind::Block(block, _) | ExprKind::Loop(block, ..) => {
			collect_from_block(cx, block, facts, result_binding);
		}
		ExprKind::Match(scrutinee, arms, source) => {
			facts.has_match = true;
			collect_from_expr_inner(
				cx,
				scrutinee,
				facts,
				result_binding,
				matches!(source, rustc_hir::MatchSource::TryDesugar(_)),
			);
			for arm in *arms {
				collect_from_expr(cx, arm.body, facts, result_binding);
			}
		}
		ExprKind::If(cond, then, else_opt) => {
			collect_from_expr(cx, cond, facts, None);
			collect_from_expr(cx, then, facts, result_binding);
			if let Some(el) = else_opt {
				collect_from_expr(cx, el, facts, result_binding);
			}
		}
		ExprKind::Field(receiver, _) => {
			collect_from_expr(cx, receiver, facts, result_binding);
		}
		ExprKind::Unary(_, expr)
		| ExprKind::Use(expr, _)
		| ExprKind::Cast(expr, _)
		| ExprKind::Type(expr, _)
		| ExprKind::DropTemps(expr)
		| ExprKind::AddrOf(_, _, expr)
		| ExprKind::Repeat(expr, _)
		| ExprKind::Yield(expr, _)
		| ExprKind::Become(expr)
		| ExprKind::UnsafeBinderCast(_, expr, _) => {
			collect_from_expr(cx, expr, facts, result_binding);
		}
		ExprKind::Binary(_, lhs, rhs) => {
			collect_from_expr(cx, lhs, facts, result_binding);
			collect_from_expr(cx, rhs, facts, result_binding);
		}
		ExprKind::Assign(lhs, rhs, _) | ExprKind::AssignOp(_, lhs, rhs) => {
			if let Some(identity) = expression_identity(lhs) {
				facts.assignments.push(AssignmentInfo {
					span: expr.span,
					identity,
				});
			}
			collect_from_expr(cx, lhs, facts, None);
			collect_from_expr(cx, rhs, facts, None);
		}
		ExprKind::Index(base, index, _) => {
			collect_from_expr(cx, base, facts, result_binding);
			collect_from_expr(cx, index, facts, None);
		}
		ExprKind::Let(let_expr) => {
			collect_from_expr(cx, let_expr.init, facts, result_binding);
		}
		ExprKind::Tup(exprs) | ExprKind::Array(exprs) => {
			for e in *exprs {
				collect_from_expr(cx, e, facts, result_binding);
			}
		}
		ExprKind::Struct(_, fields, tail) => {
			for field in *fields {
				collect_from_expr(cx, field.expr, facts, result_binding);
			}
			if let rustc_hir::StructTailExpr::Base(base) = tail {
				collect_from_expr(cx, base, facts, result_binding);
			}
		}
		ExprKind::Ret(Some(inner)) | ExprKind::Break(_, Some(inner)) => {
			collect_from_expr(cx, inner, facts, result_binding);
		}
		ExprKind::Lit(lit) => {
			if matches!(lit.node, LitKind::ByteStr(..)) {
				facts.has_byte_string = true;
			}
		}
		ExprKind::Path(rustc_hir::QPath::Resolved(_, path)) => {
			facts.paths.push(
				path.segments
					.iter()
					.map(|segment| segment.ident.name.as_str())
					.collect::<Vec<_>>()
					.join("::"),
			);
		}
		ExprKind::Path(rustc_hir::QPath::TypeRelative(_, segment)) => {
			facts.paths.push(segment.ident.name.as_str().to_string());
		}
		_ => {}
	}
}

#[cfg(test)]
mod tests {
	use std::rc::Rc;

	use super::SessionCache;

	#[test]
	fn session_cache_reuses_entries_within_a_session_and_resets_across_sessions() {
		let mut cache: SessionCache<u32, Rc<str>> = SessionCache::default();
		assert!(cache.get(1, &7).is_none());

		let first: Rc<str> = Rc::from("pina::process");
		cache.insert(1, 7, Rc::clone(&first));
		let hit = cache.get(1, &7).expect("cached entry should be returned");
		assert!(Rc::ptr_eq(&first, &hit));

		// Switching session via `get` clears entries from the previous session.
		assert!(cache.get(2, &7).is_none());
		assert!(cache.get(1, &7).is_none());

		// Switching session via `insert` also clears previous entries.
		cache.insert(2, 7, Rc::from("session_two"));
		cache.insert(3, 8, Rc::from("session_three"));
		assert!(cache.get(3, &7).is_none());
		assert_eq!(cache.get(3, &8).as_deref(), Some("session_three"));
	}

	#[test]
	fn should_skip_def_path_matches_exact_segments_only() {
		use super::should_skip_def_path;

		// Exact framework / test / bench / fuzz / snapshot segments are skipped.
		assert!(should_skip_def_path("pina::account::load"));
		assert!(should_skip_def_path("my_program::tests::withdraw"));
		assert!(should_skip_def_path("my_program::benchmarks::bench_swap"));
		assert!(should_skip_def_path("my_program::fuzz::target"));
		assert!(should_skip_def_path("my_program::snapshots::check"));
		assert!(should_skip_def_path("my_program::pina_macros::gen"));

		// Domain names that merely contain those words as substrings must NOT be skipped.
		assert!(!should_skip_def_path("my_program::contests::claim_prize"));
		assert!(!should_skip_def_path("my_program::vote_snapshots::record"));
		assert!(!should_skip_def_path("my_program::fuzzy_match::settle"));
		assert!(!should_skip_def_path(
			"my_program::benchmark_oracle::update"
		));
		assert!(!should_skip_def_path("my_pina::vault::withdraw"));
	}
}
