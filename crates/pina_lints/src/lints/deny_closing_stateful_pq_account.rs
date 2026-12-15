extern crate rustc_hir;
extern crate rustc_span;

use rustc_hir::HirId;
use rustc_hir::intravisit::FnKind;
use rustc_lint::LateContext;
use rustc_lint::LateLintPass;
use rustc_span::Span;

use crate::diagnostics;
use crate::shared;

crate::impl_late_lint! {
	/// ### What it does
	///
	/// Denies closing an account (`close_account_zeroed`,
	/// `close_with_recipient`, or `close`) in an on-chain instruction handler
	/// belonging to a program that uses stateful post-quantum signatures
	/// (`WinternitzVerifier`, `XmssVerifier`, `assert_monotonic_leaf`,
	/// `SignatureScheme::Winternitz`, or `SignatureScheme::Xmss`) unless the
	/// handler explicitly guards the close with
	/// `assert_stateful_account_non_closable`.
	///
	/// ### Why is this bad?
	///
	/// Stateful hash-based signature schemes (one-time Winternitz and
	/// Merkle-tree XMSS) depend on an irreversibly monotonic on-chain leaf
	/// counter to guarantee that no leaf key is ever accepted twice. If the
	/// state account tracking used leaves can be closed and recreated at the
	/// same PDA address, the leaf counter resets to zero and previously seen
	/// signatures can be replayed — or, if the signer reuses a leaf, private
	/// key material is compromised.
	///
	/// ### Example
	///
	/// ```ignore
	/// let scheme = SignatureScheme::from_u8(vault.scheme)?;
	/// pina::quantum::assert_stateful_account_non_closable(scheme.is_stateful())?;
	/// self.vault.close_account_zeroed(&ID, self.recipient)?;
	/// ```
	pub DENY_CLOSING_STATEFUL_PQ_ACCOUNT,
	Deny,
	"closing an account in a stateful post-quantum program without `assert_stateful_account_non_closable` risks leaf-counter reset and replay",
	DenyClosingStatefulPqAccount
}

const TARGET_NEEDLES: &[&str] = &[
	"process",
	"process_instruction",
	"try_from_account_infos",
	"instruction",
];

const CLOSE_METHODS: &[&str] = &["close_account_zeroed", "close_with_recipient", "close"];

const NON_CLOSABLE_GUARD: &str = "assert_stateful_account_non_closable";

const STATEFUL_PQ_MARKERS: &[&str] = &[
	"WinternitzVerifier",
	"XmssVerifier",
	"assert_monotonic_leaf",
	"SignatureScheme::Winternitz",
	"SignatureScheme::Xmss",
	"solana_winternitz",
	"solana_xmss",
];

fn contains_marker(text: &str, markers: &[&str]) -> bool {
	markers.iter().any(|marker| text.contains(marker))
}

fn call_matches_any(call: &shared::CallInfo, needles: &[&str]) -> bool {
	needles.contains(&call.method.as_str())
		|| call
			.path
			.as_deref()
			.is_some_and(|path| needles.iter().any(|needle| path.ends_with(needle)))
		|| call
			.def_path
			.as_deref()
			.is_some_and(|path| needles.iter().any(|needle| path.ends_with(needle)))
}

fn facts_use_stateful_pq(facts: &shared::FunctionFacts) -> bool {
	facts
		.paths
		.iter()
		.any(|path| contains_marker(path, STATEFUL_PQ_MARKERS))
		|| facts.calls.iter().any(|call| {
			contains_marker(&call.method, STATEFUL_PQ_MARKERS)
				|| call
					.path
					.as_deref()
					.is_some_and(|path| contains_marker(path, STATEFUL_PQ_MARKERS))
				|| call
					.def_path
					.as_deref()
					.is_some_and(|path| contains_marker(path, STATEFUL_PQ_MARKERS))
				|| call
					.args
					.iter()
					.flatten()
					.any(|arg| contains_marker(arg, STATEFUL_PQ_MARKERS))
				|| call
					.arg_def_paths
					.iter()
					.flatten()
					.any(|path| contains_marker(path, STATEFUL_PQ_MARKERS))
		})
}

#[derive(Default)]
pub struct DenyClosingStatefulPqAccount {
	uses_stateful_pq: bool,
	unguarded_closes: Vec<(HirId, Span)>,
}

impl<'tcx> LateLintPass<'tcx> for DenyClosingStatefulPqAccount {
	fn check_fn(
		&mut self,
		cx: &LateContext<'tcx>,
		_: FnKind<'tcx>,
		_: &'tcx rustc_hir::FnDecl<'tcx>,
		body: &'tcx rustc_hir::Body<'tcx>,
		_: Span,
		def_id: rustc_hir::def_id::LocalDefId,
	) {
		let def_path = shared::cached_def_path_str(cx, def_id.to_def_id());
		if shared::should_skip_def_path(&def_path) {
			return;
		}

		let facts = shared::cached_function_facts(cx, body);
		if facts_use_stateful_pq(&facts) {
			self.uses_stateful_pq = true;
		}

		if !shared::def_path_matches(&def_path, TARGET_NEEDLES) {
			return;
		}

		let has_guard = facts
			.calls
			.iter()
			.any(|call| call_matches_any(call, &[NON_CLOSABLE_GUARD]));
		if has_guard {
			return;
		}

		let fn_hir_id = cx.tcx.local_def_id_to_hir_id(def_id);
		for call in &facts.calls {
			if call_matches_any(call, CLOSE_METHODS) {
				self.unguarded_closes.push((fn_hir_id, call.span));
			}
		}
	}

	fn check_crate_post(&mut self, cx: &LateContext<'tcx>) {
		if !self.uses_stateful_pq {
			return;
		}

		for &(hir_id, span) in &self.unguarded_closes {
			diagnostics::emit_at_node(cx, DENY_CLOSING_STATEFUL_PQ_ACCOUNT, hir_id, span, |diag| {
				diag.span(span);
				diag.primary_message(
					"closing an account in a program with stateful post-quantum signatures without \
					 `assert_stateful_account_non_closable` permits leaf-counter reset and replay",
				);
				diag.help(
					"call `pina::quantum::assert_stateful_account_non_closable(scheme.is_stateful())?` \
					 before closing, or scope `#[allow(pina::deny_closing_stateful_pq_account)]` \
					 when closing a stateless auxiliary account",
				);
			});
		}
	}
}
