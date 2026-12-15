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
	/// Warns when an on-chain instruction handler calls `bytes_are_curve_point`
	/// or `is_on_curve` to gate accounts or authorities.
	///
	/// ### Why is this bad?
	///
	/// Assuming signers or authorities must lie on the Ed25519 curve rejects
	/// off-curve PDA smart accounts, multisig vaults, and post-quantum smart
	/// wallets. Verify authority via `assert_signer()` or explicit post-quantum
	/// signature verification instead of Ed25519 curve membership.
	///
	/// ### Example
	///
	/// ```ignore
	/// // Prefer `assert_signer()` over curve checks:
	/// self.authority.assert_signer()?;
	/// ```
	pub WARN_ON_CURVE_SIGNER_ASSUMPTION,
	Warn,
	"on-curve Ed25519 checks reject PDA smart accounts and post-quantum signers"
}

const TARGET_NEEDLES: &[&str] = &[
	"process",
	"process_instruction",
	"try_from_account_infos",
	"instruction",
];

const CURVE_CHECK_CALLS: &[&str] = &["bytes_are_curve_point", "is_on_curve"];

impl<'tcx> LateLintPass<'tcx> for WarnOnCurveSignerAssumption {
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
		for call in &facts.calls {
			let is_curve_check = CURVE_CHECK_CALLS.contains(&call.method.as_str())
				|| call.path.as_deref().is_some_and(|path| {
					CURVE_CHECK_CALLS
						.iter()
						.any(|needle| path.ends_with(needle))
				}) || call.def_path.as_deref().is_some_and(|path| {
				CURVE_CHECK_CALLS
					.iter()
					.any(|needle| path.ends_with(needle))
			});
			if !is_curve_check {
				continue;
			}

			diagnostics::emit(cx, WARN_ON_CURVE_SIGNER_ASSUMPTION, |diag| {
				diag.span(call.span);
				diag.primary_message(
					"checking Ed25519 curve membership rejects off-curve PDA smart accounts and \
					 post-quantum authorities",
				);
				diag.help(
					"verify authorization with `assert_signer()` or explicit post-quantum \
					 signature verification instead of `is_on_curve` / `bytes_are_curve_point`",
				);
			});
		}
	}
}
