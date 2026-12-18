// normalize-stderr-test: "\n$" -> ""

#![allow(dead_code, unused_assignments)]

struct Account;

impl Account {
	fn assert_canonical_bump(&self, _seeds: &[&[u8]], _program: &[u8]) -> Result<u8, ()> {
		Ok(255)
	}

	fn assert_seeds_with_bump(&self, _seeds: &[&[u8]], _program: &[u8]) -> Result<(), ()> {
		Ok(())
	}
}

/// Helper functions without `process`/`instruction` in their name are linted.
fn write_vault_helper(account: &Account, seeds: &[&[u8]], program: &[u8]) -> Result<(), ()> {
	account.assert_seeds_with_bump(seeds, program)
	//~^ ERROR: explicit PDA bump used without first proving the canonical address
}

/// Ignored `Result` from `assert_canonical_bump` does not prove the canonical bump.
fn ignored_result_does_not_prove(
	account: &Account,
	seeds: &[&[u8]],
	program: &[u8],
) -> Result<(), ()> {
	let _ = account.assert_canonical_bump(seeds, program);
	account.assert_seeds_with_bump(seeds, program)
	//~^ ERROR: explicit PDA bump used without first proving the canonical address
}

/// Branch-only proof does not dominate the join point.
fn branch_only_does_not_prove(
	account: &Account,
	seeds: &[&[u8]],
	program: &[u8],
	cond: bool,
) -> Result<(), ()> {
	if cond {
		account.assert_canonical_bump(seeds, program)?;
	}
	account.assert_seeds_with_bump(seeds, program)
	//~^ ERROR: explicit PDA bump used without first proving the canonical address
}

fn noop() {}

/// Else-branch-only proof also does not dominate the join point.
/// Extra calls on the unverified branch ensure BFS reaches the join block
/// from the verified branch first, exercising `ForwardTransfer::join`.
fn else_branch_only_does_not_prove(
	account: &Account,
	seeds: &[&[u8]],
	program: &[u8],
	cond: bool,
) -> Result<(), ()> {
	if cond {
		noop();
		noop();
		noop();
		noop();
		noop();
	} else {
		account.assert_canonical_bump(seeds, program)?;
	}
	account.assert_seeds_with_bump(seeds, program)
	//~^ ERROR: explicit PDA bump used without first proving the canonical address
}

/// Dual-branch proof dominates the join point.
fn both_branches_prove(
	account: &Account,
	seeds: &[&[u8]],
	program: &[u8],
	cond: bool,
) -> Result<(), ()> {
	if cond {
		account.assert_canonical_bump(seeds, program)?;
	} else {
		account.assert_canonical_bump(seeds, program)?;
	}
	account.assert_seeds_with_bump(seeds, program)
}

/// Reassignment invalidates a prior canonical-bump proof.
fn reassignment_invalidates_proof(
	first: &Account,
	second: &Account,
	seeds: &[&[u8]],
	program: &[u8],
) -> Result<(), ()> {
	let mut account = first;
	account.assert_canonical_bump(seeds, program)?;
	account = second;
	account.assert_seeds_with_bump(seeds, program)
	//~^ ERROR: explicit PDA bump used without first proving the canonical address
}

/// Production modules named `snapshots` are never skipped.
mod snapshots {
	use super::*;

	pub fn record(account: &Account, seeds: &[&[u8]], program: &[u8]) -> Result<(), ()> {
		account.assert_seeds_with_bump(seeds, program)
		//~^ ERROR: explicit PDA bump used without first proving the canonical address
	}
}

/// Pending proof survives an intervening branch join before `?`.
fn pending_proof_survives_join(
	account: &Account,
	seeds: &[&[u8]],
	program: &[u8],
	cond: bool,
) -> Result<(), ()> {
	let checked = account.assert_canonical_bump(seeds, program);
	if cond {
		noop();
	}
	checked?;
	account.assert_seeds_with_bump(seeds, program)
}

/// Compiler-temporary alias survives a conditional expression join.
fn temp_alias_survives_join(
	account: &Account,
	seeds: &[&[u8]],
	program: &[u8],
	cond: bool,
) -> Result<(), ()> {
	(if cond { account } else { account }).assert_canonical_bump(seeds, program)?;
	account.assert_seeds_with_bump(seeds, program)
}

/// Overwriting a pending `Result` invalidates its pending proof.
fn overwritten_pending_result_does_not_prove(
	account: &Account,
	seeds: &[&[u8]],
	program: &[u8],
) -> Result<(), ()> {
	let mut checked = account.assert_canonical_bump(seeds, program);
	checked = Ok(255);
	checked?;
	account.assert_seeds_with_bump(seeds, program)
	//~^ ERROR: explicit PDA bump used without first proving the canonical address
}

/// Reassigning the receiver before unwrapping a pending `Result` invalidates the proof.
fn receiver_reassignment_invalidates_pending_proof(
	first: &Account,
	second: &Account,
	seeds: &[&[u8]],
	program: &[u8],
) -> Result<(), ()> {
	let mut account = first;
	let checked = account.assert_canonical_bump(seeds, program);
	account = second;
	checked?;
	account.assert_seeds_with_bump(seeds, program)
	//~^ ERROR: explicit PDA bump used without first proving the canonical address
}

fn main() {}

// compile-fail
