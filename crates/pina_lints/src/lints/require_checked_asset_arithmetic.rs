extern crate rustc_hir;
extern crate rustc_span;

use rustc_hir::Expr;
use rustc_hir::ExprKind;
use rustc_hir::intravisit::FnKind;
use rustc_lint::LateContext;
use rustc_lint::LateLintPass;

use crate::diagnostics;
use crate::shared;

crate::declare_late_lint! {
	/// ### What it does
	///
	/// Rejects raw, saturating, and wrapping arithmetic — including bit
	/// shifts — on values whose names indicate balances, amounts, prices,
	/// rewards, stakes, supply, or lamports.
	///
	/// ### Why is this bad?
	///
	/// Silent overflow, underflow, or saturation corrupts economic invariants.
	/// Asset arithmetic should fail explicitly with checked operations.
	pub REQUIRE_CHECKED_ASSET_ARITHMETIC,
	Deny,
	"asset arithmetic must use checked operations"
}

const ASSET_TERMS: &[&str] = &[
	"amount", "amounts", "balance", "balances", "lamport", "lamports", "price", "prices", "reward",
	"rewards", "stake", "staked", "supply",
];
const UNCHECKED_METHODS: &[&str] = &[
	"saturating_add",
	"saturating_sub",
	"saturating_mul",
	"saturating_div",
	"wrapping_add",
	"wrapping_sub",
	"wrapping_mul",
	"wrapping_div",
];

fn looks_like_asset(expr: &Expr<'_>) -> bool {
	shared::expression_identity(expr).is_some_and(|identity| {
		identity
			.to_ascii_lowercase()
			.split(|character: char| !character.is_ascii_alphanumeric())
			.any(|component| ASSET_TERMS.contains(&component))
	})
}

fn lint(cx: &LateContext<'_>, span: rustc_span::Span, shift: bool) {
	diagnostics::emit(cx, REQUIRE_CHECKED_ASSET_ARITHMETIC, |diag| {
		diag.span(span);
		diag.primary_message("asset arithmetic can overflow, underflow, or silently saturate");

		if shift {
			diag.help(
				"use `checked_shl` or `checked_shr` and return an explicit program error on \
				 failure",
			);
		} else {
			diag.help(
				"use `checked_add`, `checked_sub`, `checked_mul`, or `checked_div` and return an \
				 explicit program error on failure",
			);
		}
	});
}

fn visit_block(cx: &LateContext<'_>, block: &rustc_hir::Block<'_>) {
	for statement in block.stmts {
		match &statement.kind {
			rustc_hir::StmtKind::Let(local) => {
				if let Some(initializer) = local.init {
					visit_expr(cx, initializer);
				}
			}
			rustc_hir::StmtKind::Expr(expr) | rustc_hir::StmtKind::Semi(expr) => {
				visit_expr(cx, expr);
			}
			_ => {}
		}
	}
	if let Some(expr) = block.expr {
		visit_expr(cx, expr);
	}
}

fn visit_expr(cx: &LateContext<'_>, expr: &Expr<'_>) {
	match &expr.kind {
		ExprKind::MethodCall(segment, receiver, args, _) => {
			visit_expr(cx, receiver);
			for argument in *args {
				visit_expr(cx, argument);
			}

			let receiver_is_integer = cx.typeck_results().expr_ty_adjusted(receiver).is_integral();

			if receiver_is_integer
				&& UNCHECKED_METHODS.contains(&segment.ident.name.as_str())
				&& (looks_like_asset(receiver)
					|| args.iter().any(|argument| looks_like_asset(argument)))
			{
				lint(cx, expr.span, false);
			}
		}
		ExprKind::Binary(operation, left, right) => {
			visit_expr(cx, left);
			visit_expr(cx, right);
			let is_shift = matches!(
				operation.node,
				rustc_hir::BinOpKind::Shl | rustc_hir::BinOpKind::Shr
			);
			if cx.typeck_results().expr_ty_adjusted(left).is_integral()
				&& (matches!(
					operation.node,
					rustc_hir::BinOpKind::Add
						| rustc_hir::BinOpKind::Sub
						| rustc_hir::BinOpKind::Mul
						| rustc_hir::BinOpKind::Div
						| rustc_hir::BinOpKind::Shl
						| rustc_hir::BinOpKind::Shr
				)) && (looks_like_asset(left) || looks_like_asset(right))
			{
				lint(cx, expr.span, is_shift);
			}
		}
		ExprKind::Call(callee, args) => {
			visit_expr(cx, callee);
			for argument in *args {
				visit_expr(cx, argument);
			}
		}
		ExprKind::Block(block, _) | ExprKind::Loop(block, ..) => visit_block(cx, block),
		ExprKind::Match(scrutinee, arms, _) => {
			visit_expr(cx, scrutinee);
			for arm in *arms {
				if let Some(guard) = arm.guard {
					visit_expr(cx, guard);
				}
				visit_expr(cx, arm.body);
			}
		}
		ExprKind::Closure(closure) => {
			visit_expr(cx, cx.tcx.hir_body(closure.body).value);
		}
		ExprKind::If(condition, then, otherwise) => {
			visit_expr(cx, condition);
			visit_expr(cx, then);
			if let Some(otherwise) = otherwise {
				visit_expr(cx, otherwise);
			}
		}
		ExprKind::Unary(_, inner)
		| ExprKind::Use(inner, _)
		| ExprKind::Cast(inner, _)
		| ExprKind::Type(inner, _)
		| ExprKind::DropTemps(inner)
		| ExprKind::AddrOf(_, _, inner)
		| ExprKind::Field(inner, _)
		| ExprKind::Repeat(inner, _)
		| ExprKind::Yield(inner, _)
		| ExprKind::Become(inner)
		| ExprKind::UnsafeBinderCast(_, inner, _) => visit_expr(cx, inner),
		ExprKind::Assign(left, right, _) => {
			visit_expr(cx, left);
			visit_expr(cx, right);
		}
		ExprKind::AssignOp(operation, left, right) => {
			visit_expr(cx, left);
			visit_expr(cx, right);
			let is_shift = matches!(
				operation.node,
				rustc_hir::AssignOpKind::ShlAssign | rustc_hir::AssignOpKind::ShrAssign
			);
			if cx.typeck_results().expr_ty_adjusted(left).is_integral()
				&& (matches!(
					operation.node,
					rustc_hir::AssignOpKind::AddAssign
						| rustc_hir::AssignOpKind::SubAssign
						| rustc_hir::AssignOpKind::MulAssign
						| rustc_hir::AssignOpKind::DivAssign
						| rustc_hir::AssignOpKind::ShlAssign
						| rustc_hir::AssignOpKind::ShrAssign
				)) && (looks_like_asset(left) || looks_like_asset(right))
			{
				lint(cx, expr.span, is_shift);
			}
		}
		ExprKind::Index(base, index, _) => {
			visit_expr(cx, base);
			visit_expr(cx, index);
		}
		ExprKind::Let(let_expr) => visit_expr(cx, let_expr.init),
		ExprKind::Tup(expressions) | ExprKind::Array(expressions) => {
			for expression in *expressions {
				visit_expr(cx, expression);
			}
		}
		ExprKind::Struct(_, fields, tail) => {
			for field in *fields {
				visit_expr(cx, field.expr);
			}
			if let rustc_hir::StructTailExpr::Base(base) = tail {
				visit_expr(cx, base);
			}
		}
		ExprKind::Ret(Some(inner)) | ExprKind::Break(_, Some(inner)) => visit_expr(cx, inner),
		_ => {}
	}
}

impl<'tcx> LateLintPass<'tcx> for RequireCheckedAssetArithmetic {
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

		visit_expr(cx, body.value);
	}
}
