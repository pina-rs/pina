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
	/// Warns when an on-chain instruction handler directly hardcodes
	/// elliptic-curve signature verification (`ed25519_program`,
	/// `secp256k1_program`, `secp256r1_program`, `ED25519_PROGRAM_ID`,
	/// `SECP256K1_PROGRAM_ID`, `SECP256R1_PROGRAM_ID`, `ed25519_verify`,
	/// `secp256k1_recover`, or `sol_secp256k1_recover`) without any
	/// signature-scheme or version dispatch.
	///
	/// ### Why is this bad?
	///
	/// Hardcoding elliptic-curve signature verification without a scheme or
	/// version discriminator couples protocol authorization to Ed25519 /
	/// Secp256k1 / Secp256r1 and prevents smooth migration to post-quantum
	/// schemes (Winternitz, XMSS, ML-DSA-44, Falcon-512) without breaking
	/// account layouts or instruction interfaces.
	///
	/// ### Example
	///
	/// ```ignore
	/// match SignatureScheme::from_u8(args.scheme) {
	///     Some(SignatureScheme::Ed25519) => {
	///         pina::introspection::assert_preceding_instruction_program_id(
	///             self.instructions,
	///             &ED25519_PROGRAM_ID,
	///         )?;
	///     }
	///     Some(SignatureScheme::MlDsa44) => { /* post-quantum path */ }
	///     _ => return Err(ProgramError::InvalidInstructionData),
	/// }
	/// ```
	pub WARN_UNVERSIONED_EC_SIGNATURE_VERIFY,
	Warn,
	"elliptic-curve signature verification without scheme or version dispatch hinders post-quantum migration"
}

const TARGET_NEEDLES: &[&str] = &[
	"process",
	"process_instruction",
	"try_from_account_infos",
	"instruction",
];

const EC_VERIFY_CALLS: &[&str] = &[
	"ed25519_verify",
	"secp256k1_recover",
	"sol_secp256k1_recover",
];

const EC_PRECOMPILE_MARKERS: &[&str] = &[
	"ed25519_program",
	"secp256k1_program",
	"secp256r1_program",
	"ED25519_PROGRAM_ID",
	"SECP256K1_PROGRAM_ID",
	"SECP256R1_PROGRAM_ID",
];

fn contains_any(text: &str, needles: &[&str]) -> bool {
	needles.iter().any(|needle| text.contains(needle))
}

fn call_is_ec_verify(call: &shared::CallInfo) -> bool {
	EC_VERIFY_CALLS.contains(&call.method.as_str())
		|| call
			.path
			.as_deref()
			.is_some_and(|path| EC_VERIFY_CALLS.iter().any(|needle| path.ends_with(needle)))
		|| call
			.def_path
			.as_deref()
			.is_some_and(|path| EC_VERIFY_CALLS.iter().any(|needle| path.ends_with(needle)))
		|| call
			.args
			.iter()
			.flatten()
			.any(|arg| contains_any(arg, EC_PRECOMPILE_MARKERS))
		|| call
			.arg_def_paths
			.iter()
			.flatten()
			.any(|path| contains_any(path, EC_PRECOMPILE_MARKERS))
}

fn has_scheme_or_version_dispatch(facts: &shared::FunctionFacts) -> bool {
	let mentions_signature_scheme = facts
		.paths
		.iter()
		.any(|path| path.contains("SignatureScheme"))
		|| facts.calls.iter().any(|call| {
			call.path
				.as_deref()
				.is_some_and(|path| path.contains("SignatureScheme"))
				|| call
					.def_path
					.as_deref()
					.is_some_and(|path| path.contains("SignatureScheme"))
		});
	if mentions_signature_scheme {
		return true;
	}

	facts.has_match
		&& facts.paths.iter().any(|path| {
			let lower = path.to_ascii_lowercase();
			lower.contains("scheme") || lower.contains("version")
		})
}

impl<'tcx> LateLintPass<'tcx> for WarnUnversionedEcSignatureVerify {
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
		if has_scheme_or_version_dispatch(&facts) {
			return;
		}

		let mut emitted = false;
		for call in &facts.calls {
			if !call_is_ec_verify(call) {
				continue;
			}
			emitted = true;
			diagnostics::emit(cx, WARN_UNVERSIONED_EC_SIGNATURE_VERIFY, |diag| {
				diag.span(call.span);
				diag.primary_message(
					"hardcoded elliptic-curve signature verification without scheme or version \
					 dispatch makes post-quantum migration breaking",
				);
				diag.help(
					"dispatch through a versioned scheme tag (such as `pina::quantum::SignatureScheme`) \
					 so post-quantum verifiers can be added without breaking account layouts",
				);
			});
		}

		if !emitted
			&& facts
				.paths
				.iter()
				.any(|path| contains_any(path, EC_PRECOMPILE_MARKERS))
		{
			diagnostics::emit(cx, WARN_UNVERSIONED_EC_SIGNATURE_VERIFY, |diag| {
				diag.span(body.value.span);
				diag.primary_message(
					"hardcoded elliptic-curve signature precompile check without scheme or version \
					 dispatch makes post-quantum migration breaking",
				);
				diag.help(
					"dispatch through a versioned scheme tag (such as `pina::quantum::SignatureScheme`) \
					 so post-quantum verifiers can be added without breaking account layouts",
				);
			});
		}
	}
}
