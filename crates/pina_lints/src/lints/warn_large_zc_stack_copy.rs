extern crate rustc_hir;
extern crate rustc_middle;
extern crate rustc_span;

use rustc_hir::LetStmt;
use rustc_hir::intravisit;
use rustc_hir::intravisit::FnKind;
use rustc_hir::intravisit::Visitor;
use rustc_lint::LateContext;
use rustc_lint::LateLintPass;
use rustc_middle::ty::TyKind;
use rustc_middle::ty::TypingEnv;

use crate::diagnostics;
use crate::shared;

crate::declare_late_lint! {
	/// ### What it does
	///
	/// Warns when an on-chain instruction handler binds a large byte array
	/// (`[u8; N]` > 768 bytes) or zero-copy `*Zc` struct (> 768 bytes) by value
	/// on the stack instead of borrowing it directly from account or instruction
	/// slices.
	///
	/// ### Why is this bad?
	///
	/// Solana's SBF per-frame stack budget is strictly 4,096 bytes. Post-quantum
	/// public keys, signatures, and prepared key accounts (897 B to 21,932 B)
	/// overflow the SBF stack frame if copied by value.
	///
	/// ### Example
	///
	/// ```ignore
	/// // Prefer borrowing zero-copy from account or instruction bytes:
	/// let key = account.as_account::<PreparedKey>(&ID)?;
	/// ```
	pub WARN_LARGE_ZC_STACK_COPY,
	Warn,
	"large stack-allocated byte array or zero-copy struct in an on-chain instruction handler"
}

const TARGET_NEEDLES: &[&str] = &[
	"process",
	"process_instruction",
	"try_from_account_infos",
	"instruction",
];

/// Byte threshold above which by-value stack bindings risk overflowing the
/// 4,096-byte Solana SBF frame (catches Falcon-512 897 B keys, ML-DSA keys and
/// signatures, and oversized `*Zc` structs while allowing typical seed/hash
/// buffers).
const LARGE_STACK_BYTES: u64 = 768;

struct StackCopyVisitor<'a, 'tcx> {
	cx: &'a LateContext<'tcx>,
	typing_env: TypingEnv<'tcx>,
}

impl<'tcx> Visitor<'tcx> for StackCopyVisitor<'_, 'tcx> {
	fn visit_stmt(&mut self, stmt: &'tcx rustc_hir::Stmt<'tcx>) {
		if let rustc_hir::StmtKind::Let(local) = stmt.kind {
			self.check_local(local);
		}
		intravisit::walk_stmt(self, stmt);
	}
}

impl<'tcx> StackCopyVisitor<'_, 'tcx> {
	fn check_local(&self, local: &'tcx LetStmt<'tcx>) {
		if matches!(local.pat.kind, rustc_hir::PatKind::Wild) {
			return;
		}
		let ty = self.cx.typeck_results().pat_ty(local.pat);
		let is_watched = match ty.kind() {
			TyKind::Array(elem, _) => {
				matches!(elem.kind(), TyKind::Uint(rustc_middle::ty::UintTy::U8))
			}
			TyKind::Adt(adt, _) => {
				let name = self.cx.tcx.item_name(adt.did());
				name.as_str().ends_with("Zc")
			}
			_ => false,
		};
		if !is_watched {
			return;
		}

		let Ok(layout) = self.cx.tcx.layout_of(self.typing_env.as_query_input(ty)) else {
			return;
		};
		let bytes = layout.size.bytes();
		if bytes <= LARGE_STACK_BYTES {
			return;
		}

		diagnostics::emit(self.cx, WARN_LARGE_ZC_STACK_COPY, |diag| {
			diag.span(local.span);
			diag.primary_message(format!(
				"by-value stack binding of `{ty}` allocates {bytes} bytes on the 4,096-byte SBF \
				 stack frame"
			));
			diag.help(
				"borrow zero-copy from account or instruction data (for example `as_account`, \
				 `AlignedAccountSlice`, or `&[u8]`) instead of copying onto the stack",
			);
		});
	}
}

impl<'tcx> LateLintPass<'tcx> for WarnLargeZcStackCopy {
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

		let typing_env = TypingEnv::post_analysis(cx.tcx, def_id.to_def_id());
		let mut visitor = StackCopyVisitor { cx, typing_env };
		visitor.visit_expr(body.value);
	}
}
