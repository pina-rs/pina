//! The lint reference printed by `pina lint --explain`.
//!
//! The same reference ships as a docs page, and both are generated from this
//! table so the CLI and the website cannot disagree about a lint's contract.
//!
//! Every entry names the lint's contract, why violating it is a vulnerability,
//! and the sanctioned way to bless an intentional exception. The blessing
//! guidance matters as much as the detection rules: a team that cannot bless a
//! deliberate pattern either disables the lint for the whole crate or leaves
//! `#[allow]` attributes behind with no explanation, and both lose the
//! signal the lint exists to provide.

/// One lint's reference entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LintExplanation {
	/// The lint's registered name.
	pub name: &'static str,

	/// The lint's default level.
	pub default_level: &'static str,

	/// What the lint requires.
	pub contract: &'static str,

	/// Why violating the contract is a vulnerability.
	pub rationale: &'static str,

	/// How to bless an intentional exception.
	pub blessing: &'static str,
}

/// Every lint in the catalog, in catalog order.
///
/// The names and levels are asserted against `lints.json` by a test, so a new
/// lint cannot ship without a reference entry.
pub const LINT_REFERENCE: &[LintExplanation] = &[
	LintExplanation {
		name: "deny_account_borrows_across_cpi",
		default_level: "deny",
		contract: "Drop every mutable account-data borrow before invoking another program \
		           (including `invoke`, `invoke_signed`, `invoke_with_program`, \
		           `invoke_signed_with_program`, `invoke_with_unverified_program`, \
		           `invoke_signed_with_unverified_program`, and free-function \
		           `pinocchio::cpi::invoke*` calls).",
		rationale: "The invoked program may need the same account. Holding a `RefMut` across the \
		            CPI makes the invocation fail at runtime and hides the re-entrancy boundary \
		            the borrow was documenting.",
		blessing: "Call `drop(guard)` before the CPI, or narrow the borrow so it ends before the \
		           invocation. Prefer restructuring over an `#[allow]`: the attribute silences \
		           the check without ending the borrow, so the runtime failure returns.",
	},
	LintExplanation {
		name: "deny_unused_account_borrow_guards",
		default_level: "warn",
		contract: "Read or discard an account borrow guard immediately instead of binding it to a \
		           local.",
		rationale: "The guard keeps the account-data borrow alive until the end of the enclosing \
		            scope. Binding and never reading it holds the borrow open for nothing and \
		            turns a later borrow of the same data into a runtime panic.",
		blessing: "Bind the guard as `_guard` if the borrow must outlive the statement, or call \
		           `drop(guard)` where it should end. Both state the intent; an `#[allow]` does \
		           not, and the borrow outlives the attribute either way.",
	},
	LintExplanation {
		name: "require_bounded_remaining_accounts",
		default_level: "deny",
		contract: "Bound every loop over remaining accounts with a constant `.take(MAX)` or a \
		           dominating constant-bound length check.",
		rationale: "The caller controls how many accounts arrive. Linear per-account work over an \
		            unbounded count turns into compute exhaustion, which is a denial of service \
		            against the instruction.",
		blessing: "Define the maximum as a `const MAX: usize` and apply it with `.take(MAX)`, or \
		           reject oversized input first with a constant-bound length check. A \
		           caller-derived bound does not satisfy the contract: the lint requires a \
		           constant so the worst-case cost is auditable from the source.",
	},
	LintExplanation {
		name: "require_canonical_bump_before_pda_write",
		default_level: "deny",
		contract: "Prove a PDA bump is canonical with `assert_canonical_bump()` on every \
		           continuing path before accepting a PDA through `assert_seeds_with_bump()`. \
		           Generated `assert_seeds()` and `assert_stored_bump()` validate the account \
		           and read its declared bump field at runtime; their guarantee does not depend \
		           on lint-inferred provenance.",
		rationale: "A program-derived address has one canonical bump. Accepting any valid bump \
		            lets one seed namespace resolve to several addresses, breaking the uniqueness \
		            the seeds were chosen to provide. Stored-bump validation proves the address \
		            matches the account's own bump; canonical creation or a checked PDA loader \
		            must establish namespace uniqueness.",
		blessing: "`CreateProgramAccount` and `CreateProgramAccountWithBump` validate \
		           canonicality internally and need no assertion. Where several addresses per \
		           namespace are genuinely intended, use `CreateProgramAccountWithUncheckedBump` \
		           for typed creation or `AllocateAccountWithNonCanonicalBump` for raw allocation. \
		           `assert_stored_bump()` checks its supplied bump against the account's declared \
		           bump field at runtime and needs no lint allowance.",
	},
	LintExplanation {
		name: "require_post_cpi_balance_reload",
		default_level: "deny",
		contract: "After a value-moving token CPI (`Transfer`, `TransferChecked`, `MintTo`, \
		           `MintToChecked`) into any account, a balance snapshot taken before the CPI, or \
		           a value computed from one, may only be compared with a post-CPI reload or a \
		           constant, subtracted from a reload to form a delta \
		           (`after.checked_sub(before)`), or added to such a delta. A custody-named \
		           transfer destination (`vault`, `custody`, `reserve`, or `pool`) must also be \
		           read both before and after every transfer, with no other CPI in between.",
		rationale: "Token-2022 transfer fees can make the amount received differ from the amount \
		            requested, so a balance read before the CPI no longer describes the account \
		            after it. Accounting from the requested amount or a pre-CPI snapshot rather \
		            than the observed balance delta credits the protocol with tokens it never \
		            received.",
		blessing: "Reload the destination with `amount()` after the CPI and account from the \
		           delta `after.checked_sub(before)`, or verify the arrival with `if after != \
		           expected`. Comparing the snapshot against a constant (`if prior == 0`) records \
		           a fact about the earlier state and is accepted as is. A static `invoke()` \
		           called on a builder bound to the legacy `pinocchio_token` program is exempt \
		           because that program cannot charge a fee; any other exception needs a narrowly \
		           scoped `#[allow]` with the reason the snapshot is still correct. When the \
		           account comes from a `&mut self` accessor, bind it once and use that binding \
		           for the reads and the transfer: a read through a `let` binding and a transfer \
		           into a separate inline call are not matched. Give each result of a \
		           hand-written cursor its own binding name: rebinding `let acct = \
		           cursor.take()?;` under the same name is treated as one account.",
	},
	LintExplanation {
		name: "require_program_check_before_cpi",
		default_level: "deny",
		contract: "Validate a dynamic CPI target with `assert_address()`, `assert_addresses()`, \
		           or `assert_program()` against a compile-time program ID before invoking it.",
		rationale: "A dynamic program argument controls the CPI target. Without verifying that \
		            exact argument, an attacker substitutes a malicious program. An instruction \
		            argument is not a trusted expected ID — comparing two attacker-controlled \
		            values proves consistency, not authenticity — and success-side adapters such \
		            as `map()` can replace the validated binding before execution continues.",
		blessing: "Call `assert_address()`, `assert_addresses()`, or `assert_program()` against a \
		           compile-time ID on every continuing path before the invocation and do not \
		           discard the result. There is no sound way to bless an unverified dynamic CPI \
		           target: the check is the entire security property. Use a hardcoded program ID \
		           type when the target is in fact fixed.",
	},
	LintExplanation {
		name: "require_sysvar_assert_before_sysvar_use",
		default_level: "deny",
		contract: "Call `assert_sysvar()` on an account before reading it as a sysvar.",
		rationale: "A sysvar account is a specific address. Reading an account that merely has a \
		            sysvar-shaped layout without checking its address lets an attacker substitute \
		            data of their choosing for the clock, rent, or another sysvar.",
		blessing: "Assert the sysvar kind on the account. The assertion derives the expected \
		           address from the canonical sysvar ID, so it is strictly stronger than \
		           comparing an ID supplied by the caller; prefer it over an `#[allow]` even \
		           where the surrounding code looks sufficient.",
	},
];

/// Look up one lint's reference entry by name.
///
/// Accepts the bare name or the `pina::`-prefixed spelling, because rustc
/// diagnostic output and `#[allow]` attributes both use the latter while
/// `pina.toml` uses the former.
#[must_use]
pub fn explain(name: &str) -> Option<&'static LintExplanation> {
	let name = name.strip_prefix("pina::").unwrap_or(name);
	LINT_REFERENCE
		.iter()
		.find(|explanation| explanation.name == name)
}

/// Return every lint name in catalog order.
#[must_use]
pub fn names() -> Vec<&'static str> {
	LINT_REFERENCE
		.iter()
		.map(|explanation| explanation.name)
		.collect()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn every_reference_entry_is_complete() {
		for explanation in LINT_REFERENCE {
			assert!(
				!explanation.name.is_empty(),
				"a lint reference entry must be named"
			);
			assert!(
				matches!(explanation.default_level, "allow" | "warn" | "deny"),
				"{} has an invalid default level",
				explanation.name
			);
			assert!(
				explanation.contract.len() > 20,
				"{} needs a real contract statement",
				explanation.name
			);
			assert!(
				explanation.rationale.len() > 20,
				"{} needs a real rationale",
				explanation.name
			);
			assert!(
				explanation.blessing.len() > 20,
				"{} needs documented blessing guidance",
				explanation.name
			);
		}
	}

	#[test]
	fn reference_names_are_unique_and_sorted() {
		let mut names = names();
		let sorted = {
			let mut sorted = names.clone();
			sorted.sort_unstable();
			sorted
		};
		assert_eq!(names, sorted, "the reference follows catalog order");

		names.dedup();
		assert_eq!(
			names.len(),
			LINT_REFERENCE.len(),
			"lint names must be unique"
		);
	}

	#[test]
	fn explain_accepts_both_spellings() {
		assert!(explain("require_program_check_before_cpi").is_some());
		assert!(explain("pina::require_program_check_before_cpi").is_some());
		assert_eq!(
			explain("pina::require_program_check_before_cpi"),
			explain("require_program_check_before_cpi"),
		);
		assert_eq!(explain("not_a_lint"), None);
	}

	#[test]
	fn explain_preserves_a_name_that_only_looks_prefixed() {
		// `pina::` is stripped once; a lint genuinely named that way would still
		// resolve, and an unknown name stays unknown rather than matching by
		// accident.
		assert_eq!(
			explain("pina::pina::require_program_check_before_cpi"),
			None
		);
	}

	#[test]
	fn every_blessing_names_a_code_identifier_or_refuses_to_bless() {
		// "Allow it" is not guidance. Every entry must either name a real API,
		// attribute, or type in backticks, or state plainly that the pattern
		// cannot be blessed soundly.
		const REFUSALS: &[&str] = &[
			"no sound",
			"no exception",
			"do not bless",
			"Write the doc comment",
		];

		for explanation in LINT_REFERENCE {
			let blessing = explanation.blessing;
			let names_code = blessing.contains('`');
			let refuses = REFUSALS.iter().any(|refusal| blessing.contains(refusal));
			assert!(
				names_code || refuses,
				"{} must name a concrete API in backticks or refuse to bless the pattern: \
				 {blessing}",
				explanation.name,
			);
		}
	}

	#[test]
	fn reference_matches_the_embedded_catalog() {
		// `lints.json` is the single source of truth shared with `pina_lints`,
		// which asserts its registered lints against that file. Pinning the
		// reference to the same file means a new lint cannot ship with
		// `--explain` silently missing it.
		let catalog = crate::lint_catalog::LintCatalog::global();

		assert_eq!(
			names(),
			catalog.names(),
			"every catalog lint needs a reference entry, in catalog order"
		);

		for explanation in LINT_REFERENCE {
			assert_eq!(
				Some(explanation.default_level),
				catalog.level(explanation.name),
				"{} has a default level that disagrees with the catalog",
				explanation.name,
			);
		}
	}
}
