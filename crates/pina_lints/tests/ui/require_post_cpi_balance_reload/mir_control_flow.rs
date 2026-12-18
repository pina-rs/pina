// normalize-stderr-test: "\n$" -> ""
// aux-build: pina.rs
// aux-build: pinocchio_token.rs

#![allow(dead_code, unused_assignments, unused_variables)]

extern crate pina;
extern crate pinocchio_token;

use pina::AccountView;
use pina::AccountsCursor;
use pinocchio_token::state::TokenAccount;

struct Token2022Program;
type Token2022TransferChecked =
	pinocchio_token::instructions::transfer_checked::TransferChecked<Token2022Program>;

struct State {
	balance: u64,
}

fn noop() {}
fn sink(_v: u64) {}
fn opaque_account(fallback: &AccountView) -> &AccountView {
	fallback
}

fn pick<A, B>(_first: A, second: B) -> B {
	second
}

/// Shadowing the same local across two `Iterator::next` calls still treats
/// them as distinct accounts.
fn iterator_next_shadowed_distinct(
	source: &AccountView,
	mint: &AccountView,
	owner: &AccountView,
	accounts: &[AccountView],
) -> Result<(), ()> {
	let mut iter = accounts.iter();
	let vault = iter.next().ok_or(())?;
	let _before = TokenAccount::from_account_view(vault)?.amount();
	let vault = iter.next().ok_or(())?;
	Token2022TransferChecked::new(source, mint, vault, owner, 10, 0).invoke()?;
	//~^ ERROR: transfer into `vault` is not accounted from its observed balance delta
	let _after = TokenAccount::from_account_view(vault)?.amount();
	Ok(())
}

/// Shadowing the same local across two `AccountsCursor::next_account` calls
/// still treats them as distinct accounts.
fn cursor_next_shadowed_distinct(
	source: &AccountView,
	mint: &AccountView,
	owner: &AccountView,
	accounts: &[AccountView],
) -> Result<(), ()> {
	let mut cursor = AccountsCursor::new(accounts);
	let vault = cursor.next_account()?;
	let _before = TokenAccount::from_account_view(vault)?.amount();
	let vault = cursor.next_account()?;
	Token2022TransferChecked::new(source, mint, vault, owner, 10, 0).invoke()?;
	//~^ ERROR: transfer into `vault` is not accounted from its observed balance delta
	let _after = TokenAccount::from_account_view(vault)?.amount();
	Ok(())
}

/// `slice::get` with the same constant or user-local index resolves to the
/// same account identity.
fn slice_get_same_index_is_safe(
	source: &AccountView,
	mint: &AccountView,
	accounts: &[AccountView],
	owner: &AccountView,
	idx: usize,
) -> Result<(), ()> {
	let vault_pre = accounts.get(0).ok_or(())?;
	let _before = TokenAccount::from_account_view(vault_pre)?.amount();
	let vault = accounts.get(0).ok_or(())?;
	Token2022TransferChecked::new(source, mint, vault, owner, 10, 0).invoke()?;
	let vault_post = accounts.get(0).ok_or(())?;
	let _after = TokenAccount::from_account_view(vault_post)?.amount();

	let vault_idx_pre = accounts.get(idx).ok_or(())?;
	let _before_idx = TokenAccount::from_account_view(vault_idx_pre)?.amount();
	let vault_idx = accounts.get(idx).ok_or(())?;
	Token2022TransferChecked::new(source, mint, vault_idx, owner, 10, 0).invoke()?;
	let vault_idx_post = accounts.get(idx).ok_or(())?;
	let _after_idx = TokenAccount::from_account_view(vault_idx_post)?.amount();
	Ok(())
}

/// `slice::get` with different constant or user-local indices produces
/// distinct identities.
fn slice_get_different_indices_is_flagged(
	source: &AccountView,
	mint: &AccountView,
	accounts: &[AccountView],
	owner: &AccountView,
	idx_a: usize,
	idx_b: usize,
) -> Result<(), ()> {
	let vault_zero = accounts.get(0).ok_or(())?;
	let _before = TokenAccount::from_account_view(vault_zero)?.amount();
	let vault_one = accounts.get(1).ok_or(())?;
	Token2022TransferChecked::new(source, mint, vault_one, owner, 10, 0).invoke()?;
	//~^ ERROR: transfer into `vault_one` is not accounted from its observed balance delta
	let _after = TokenAccount::from_account_view(vault_one)?.amount();

	let vault_a = accounts.get(idx_a).ok_or(())?;
	let _before_a = TokenAccount::from_account_view(vault_a)?.amount();
	let vault_b = accounts.get(idx_b).ok_or(())?;
	Token2022TransferChecked::new(source, mint, vault_b, owner, 10, 0).invoke()?;
	//~^ ERROR: transfer into `vault_b` is not accounted from its observed balance delta
	let _after_b = TokenAccount::from_account_view(vault_b)?.amount();
	Ok(())
}

/// Fixed-size array destructuring emits `PlaceElem::ConstantIndex` so distinct
/// bindings destructured at the same index share an identity.
fn constant_index_destructuring(
	source: &AccountView,
	mint: &AccountView,
	accounts: &[AccountView; 2],
	owner: &AccountView,
) -> Result<(), ()> {
	let [pre_vault, _] = accounts;
	let _before = TokenAccount::from_account_view(pre_vault)?.amount();
	let [vault_a, vault_b] = accounts;
	Token2022TransferChecked::new(source, mint, vault_a, owner, 10, 0).invoke()?;
	let [post_vault, _] = accounts;
	let _after = TokenAccount::from_account_view(post_vault)?.amount();

	let _before_a = TokenAccount::from_account_view(vault_a)?.amount();
	Token2022TransferChecked::new(source, mint, vault_b, owner, 10, 0).invoke()?;
	//~^ ERROR: transfer into `vault_b` is not accounted from its observed balance delta
	let _after_b = TokenAccount::from_account_view(vault_b)?.amount();
	Ok(())
}

/// Builder and account aliases survive intervening `if` joins; conflicting
/// branch aliases are dropped by `AccountFlowState::join_with`; overwriting an
/// alias with an untracked call invalidates the prior account identity.
fn account_and_builder_across_join_and_invalidate(
	source: &AccountView,
	mint: &AccountView,
	vault: &AccountView,
	other: &AccountView,
	owner: &AccountView,
	cond: bool,
) -> Result<(), ()> {
	// Account alias survives join -> accounted transfer passes.
	let alias = vault;
	if cond {
		noop();
	}
	let _before = TokenAccount::from_account_view(alias)?.amount();
	let builder = Token2022TransferChecked::new(source, mint, vault, owner, 10, 0);
	if cond {
		noop();
	}
	builder.invoke()?;
	let _after = TokenAccount::from_account_view(alias)?.amount();

	// Unaccounted builder surviving join still fires.
	let bad_builder = Token2022TransferChecked::new(source, mint, vault, owner, 10, 0);
	if cond {
		noop();
	}
	bad_builder.invoke()?;
	//~^ ERROR: transfer into `vault` is not accounted from its observed balance delta

	// Overwriting `rebound` with an untracked call invalidates its `vault` identity.
	let mut rebound = vault;
	rebound = opaque_account(other);
	let _before2 = TokenAccount::from_account_view(rebound)?.amount();
	Token2022TransferChecked::new(source, mint, vault, owner, 10, 0).invoke()?;
	//~^ ERROR: transfer into `vault` is not accounted from its observed balance delta
	let _after2 = TokenAccount::from_account_view(vault)?.amount();
	Ok(())
}

/// Conflicting branch aliases (short branch = `vault`, padded branch = `other`)
/// must be dropped by `AccountFlowState::join_with` rather than keeping the
/// first-seen alias.
fn conflicting_branch_alias_dropped_at_join(
	source: &AccountView,
	mint: &AccountView,
	vault: &AccountView,
	other: &AccountView,
	owner: &AccountView,
	cond: bool,
) -> Result<(), ()> {
	let mut branch_target = other;
	if cond {
		branch_target = vault;
	} else {
		noop();
		noop();
		noop();
		noop();
		noop();
	}
	let _before_branch = TokenAccount::from_account_view(branch_target)?.amount();
	Token2022TransferChecked::new(source, mint, vault, owner, 10, 0).invoke()?;
	//~^ ERROR: transfer into `vault` is not accounted from its observed balance delta
	let _after_branch = TokenAccount::from_account_view(vault)?.amount();
	Ok(())
}

/// Type-based builder selection picks the argument matching the return type,
/// not a builder with a different type and different destination.
fn pick_selects_matching_destination_type(
	source: &AccountView,
	mint: &AccountView,
	other_vault: &AccountView,
	target_vault: &AccountView,
	owner: &AccountView,
) -> Result<(), ()> {
	let _before_other = TokenAccount::from_account_view(other_vault)?.amount();
	let legacy = pinocchio_token::instructions::TransferChecked::new(
		source,
		mint,
		other_vault,
		owner,
		10,
		0,
	);
	let t22 = Token2022TransferChecked::new(source, mint, target_vault, owner, 10, 0);
	pick(legacy, t22).invoke()?;
	//~^ ERROR: transfer into `target_vault` is not accounted from its observed balance delta
	let _after_other = TokenAccount::from_account_view(other_vault)?.amount();
	Ok(())
}

/// Branch-only pre-CPI read (with hop padding so true reaches join first) fails
/// custody check even with an intermediate block before CPI.
fn branch_only_pre_read_fails_custody(
	source: &AccountView,
	mint: &AccountView,
	vault: &AccountView,
	owner: &AccountView,
	cond: bool,
) -> Result<(), ()> {
	if cond {
		let _ = TokenAccount::from_account_view(vault)?.amount();
	} else {
		noop();
		noop();
		noop();
		noop();
		noop();
	}
	noop();
	Token2022TransferChecked::new(source, mint, vault, owner, 10, 0).invoke()?;
	//~^ ERROR: transfer into `vault` is not accounted from its observed balance delta
	let _after = TokenAccount::from_account_view(vault)?.amount();
	Ok(())
}

/// Branch-only post-CPI reload (with hop padding so FoundRead reaches join first)
/// fails custody check even with an intermediate block before Return.
fn branch_only_post_read_fails_custody(
	source: &AccountView,
	mint: &AccountView,
	vault: &AccountView,
	owner: &AccountView,
	cond: bool,
) -> Result<(), ()> {
	let _before = TokenAccount::from_account_view(vault)?.amount();
	Token2022TransferChecked::new(source, mint, vault, owner, 10, 0).invoke()?;
	//~^ ERROR: transfer into `vault` is not accounted from its observed balance delta
	if cond {
		let _ = TokenAccount::from_account_view(vault)?.amount();
	} else {
		noop();
		noop();
		noop();
		noop();
		noop();
	}
	noop();
	Ok(())
}

/// Safe arithmetic and comparison combinations on snapshot + reload values.
fn safe_snapshot_arithmetic_and_comparisons(
	source: &AccountView,
	mint: &AccountView,
	user_ata: &AccountView,
	owner: &AccountView,
	cond: bool,
) -> Result<(), ()> {
	let before = TokenAccount::from_account_view(user_ata)?.amount();
	Token2022TransferChecked::new(source, mint, user_ata, owner, 10, 0).invoke()?;
	let after = TokenAccount::from_account_view(user_ata)?.amount();

	// `before.abs_diff(after)` produces `Delta`, and `delta.checked_add(before)` produces `ReloadDerived`.
	let delta = before.abs_diff(after);
	let reconstructed = delta.checked_add(before).ok_or(())?;
	sink(delta);
	sink(reconstructed);

	// ReloadDerived on RHS of binary op (`10 + after`) is safe to compare with `before`.
	let derived = 10u64 + after;
	let _ = before < derived;
	let _ = derived > before;
	let _ = before == 0;
	let _ = 0 == before;
	let _ = after.cmp(&before);
	let _ = 0u64.cmp(&before);
	let _ = before.cmp(&0u64);

	// Joining two Reload values preserves Reload (safe sink).
	let merged = if cond { after } else { after };
	sink(merged);

	// Tuple built from Reload is not Snapshot.
	let ok_pair = (after, 0u64);
	sink(ok_pair.0);
	Ok(())
}

/// Non-subtraction (`after + before`) is still Snapshot, not Delta.
fn non_sub_after_plus_before_is_stale(
	source: &AccountView,
	mint: &AccountView,
	user_ata: &AccountView,
	owner: &AccountView,
) -> Result<(), ()> {
	let before = TokenAccount::from_account_view(user_ata)?.amount();
	Token2022TransferChecked::new(source, mint, user_ata, owner, 10, 0).invoke()?;
	//~^ ERROR: transfer into `user_ata` makes an earlier read of its balance stale
	let after = TokenAccount::from_account_view(user_ata)?.amount();
	let bad = after.checked_add(before).ok_or(())?;
	sink(bad);
	Ok(())
}

/// Non-addition (`before * delta`) is still Snapshot, not ReloadDerived.
fn non_add_before_mul_delta_is_stale(
	source: &AccountView,
	mint: &AccountView,
	user_ata: &AccountView,
	owner: &AccountView,
) -> Result<(), ()> {
	let before = TokenAccount::from_account_view(user_ata)?.amount();
	Token2022TransferChecked::new(source, mint, user_ata, owner, 10, 0).invoke()?;
	//~^ ERROR: transfer into `user_ata` makes an earlier read of its balance stale
	let after = TokenAccount::from_account_view(user_ata)?.amount();
	let delta = after.checked_sub(before).ok_or(())?;
	let bad = before.checked_mul(delta).ok_or(())?;
	sink(bad);
	Ok(())
}

/// Reversed `before.checked_sub(after)` is NOT `abs_diff`, so it stays Snapshot.
fn reversed_checked_sub_is_stale(
	source: &AccountView,
	mint: &AccountView,
	user_ata: &AccountView,
	owner: &AccountView,
) -> Result<(), ()> {
	let before = TokenAccount::from_account_view(user_ata)?.amount();
	Token2022TransferChecked::new(source, mint, user_ata, owner, 10, 0).invoke()?;
	//~^ ERROR: transfer into `user_ata` makes an earlier read of its balance stale
	let after = TokenAccount::from_account_view(user_ata)?.amount();
	let bad = before.checked_sub(after).ok_or(())?;
	sink(bad);
	Ok(())
}

/// Comparing snapshot with non-reload unknown (on both LHS and RHS, binary op and assert_eq).
fn stale_binary_comparisons(
	source: &AccountView,
	mint: &AccountView,
	user_ata: &AccountView,
	owner: &AccountView,
	unknown: u64,
) -> Result<(), ()> {
	let before = TokenAccount::from_account_view(user_ata)?.amount();
	Token2022TransferChecked::new(source, mint, user_ata, owner, 10, 0).invoke()?;
	//~^ ERROR: transfer into `user_ata` makes an earlier read of its balance stale
	let derived_unknown = 10u64 + unknown;
	if before < derived_unknown {
		noop();
	}
	Ok(())
}

fn stale_rhs_binary_comparison(
	source: &AccountView,
	mint: &AccountView,
	user_ata: &AccountView,
	owner: &AccountView,
	unknown: u64,
) -> Result<(), ()> {
	let before = TokenAccount::from_account_view(user_ata)?.amount();
	Token2022TransferChecked::new(source, mint, user_ata, owner, 10, 0).invoke()?;
	//~^ ERROR: transfer into `user_ata` makes an earlier read of its balance stale
	if unknown < before {
		noop();
	}
	Ok(())
}

fn stale_rhs_cmp(
	source: &AccountView,
	mint: &AccountView,
	user_ata: &AccountView,
	owner: &AccountView,
	unknown: u64,
) -> Result<(), ()> {
	let before = TokenAccount::from_account_view(user_ata)?.amount();
	Token2022TransferChecked::new(source, mint, user_ata, owner, 10, 0).invoke()?;
	//~^ ERROR: transfer into `user_ata` makes an earlier read of its balance stale
	let _ = unknown.cmp(&before);
	Ok(())
}

/// Snapshot joined with Reload in both branch orders remains Snapshot.
fn snapshot_join_reload_then_snapshot(
	source: &AccountView,
	mint: &AccountView,
	user_ata: &AccountView,
	owner: &AccountView,
	cond: bool,
) -> Result<(), ()> {
	let before = TokenAccount::from_account_view(user_ata)?.amount();
	Token2022TransferChecked::new(source, mint, user_ata, owner, 10, 0).invoke()?;
	//~^ ERROR: transfer into `user_ata` makes an earlier read of its balance stale
	let after = TokenAccount::from_account_view(user_ata)?.amount();
	let mut chosen = after;
	if cond {
		noop();
		noop();
		chosen = before;
	}
	sink(chosen);
	Ok(())
}

fn snapshot_join_snapshot_then_reload(
	source: &AccountView,
	mint: &AccountView,
	user_ata: &AccountView,
	owner: &AccountView,
	cond: bool,
) -> Result<(), ()> {
	let before = TokenAccount::from_account_view(user_ata)?.amount();
	Token2022TransferChecked::new(source, mint, user_ata, owner, 10, 0).invoke()?;
	//~^ ERROR: transfer into `user_ata` makes an earlier read of its balance stale
	let after = TokenAccount::from_account_view(user_ata)?.amount();
	let mut chosen = before;
	if cond {
		noop();
		noop();
		chosen = after;
	}
	sink(chosen);
	Ok(())
}

/// Unary op preserves Snapshot taint; pre-CPI tuple preserves Snapshot taint;
/// direct return and struct field write are both stale sinks.
fn unary_op_preserves_snapshot(
	source: &AccountView,
	mint: &AccountView,
	user_ata: &AccountView,
	owner: &AccountView,
) -> Result<(), ()> {
	let before = TokenAccount::from_account_view(user_ata)?.amount();
	Token2022TransferChecked::new(source, mint, user_ata, owner, 10, 0).invoke()?;
	//~^ ERROR: transfer into `user_ata` makes an earlier read of its balance stale
	let inverted = !before;
	sink(inverted);
	Ok(())
}

fn pre_cpi_tuple_preserves_snapshot(
	source: &AccountView,
	mint: &AccountView,
	user_ata: &AccountView,
	owner: &AccountView,
) -> Result<(), ()> {
	let before = TokenAccount::from_account_view(user_ata)?.amount();
	let pair = (before, 0u64);
	Token2022TransferChecked::new(source, mint, user_ata, owner, 10, 0).invoke()?;
	//~^ ERROR: transfer into `user_ata` makes an earlier read of its balance stale
	sink(pair.0);
	Ok(())
}

fn direct_return_of_snapshot_is_stale(
	source: &AccountView,
	mint: &AccountView,
	user_ata: &AccountView,
	owner: &AccountView,
) -> u64 {
	let before = TokenAccount::from_account_view(user_ata).unwrap().amount();
	let _ = Token2022TransferChecked::new(source, mint, user_ata, owner, 10, 0).invoke();
	//~^ ERROR: transfer into `user_ata` makes an earlier read of its balance stale
	before
}

fn struct_field_write_of_snapshot_is_stale(
	source: &AccountView,
	mint: &AccountView,
	user_ata: &AccountView,
	owner: &AccountView,
	state: &mut State,
) -> Result<(), ()> {
	let before = TokenAccount::from_account_view(user_ata)?.amount();
	Token2022TransferChecked::new(source, mint, user_ata, owner, 10, 0).invoke()?;
	//~^ ERROR: transfer into `user_ata` makes an earlier read of its balance stale
	state.balance = before;
	Ok(())
}

/// 1-arg `core` integer methods (`swap_bytes`) preserve `Snapshot` taint.
fn unary_core_integer_call_preserves_snapshot(
	source: &AccountView,
	mint: &AccountView,
	user_ata: &AccountView,
	owner: &AccountView,
) -> Result<(), ()> {
	let before = TokenAccount::from_account_view(user_ata)?.amount();
	Token2022TransferChecked::new(source, mint, user_ata, owner, 10, 0).invoke()?;
	//~^ ERROR: transfer into `user_ata` makes an earlier read of its balance stale
	let swapped = before.swap_bytes();
	sink(swapped);
	Ok(())
}

/// A non-`Iterator` trait method named `next(&mut self)` is treated as a
/// `MutAccessor` (not an advancing iterator), and `AccountsCursor::current()`
/// (non-`next*`) is likewise non-advancing.
trait CustomVaultNext<'a> {
	fn next(&mut self) -> &'a AccountView;
}

struct VaultHolder<'a> {
	vault: &'a AccountView,
	other: &'a AccountView,
}

impl<'a> CustomVaultNext<'a> for VaultHolder<'a> {
	fn next(&mut self) -> &'a AccountView {
		self.vault
	}
}

impl<'a> VaultHolder<'a> {
	fn take_ref(&self) -> &'a AccountView {
		self.vault
	}

	fn take_at(&mut self, idx: usize) -> &'a AccountView {
		if idx == 0 { self.vault } else { self.other }
	}
}

fn non_advancing_mut_methods_share_identity(
	source: &AccountView,
	mint: &AccountView,
	holder: &mut VaultHolder<'_>,
	accounts: &[AccountView],
	owner: &AccountView,
) -> Result<(), ()> {
	let vault = holder.next();
	let _before = TokenAccount::from_account_view(vault)?.amount();
	Token2022TransferChecked::new(source, mint, vault, owner, 10, 0).invoke()?;
	let vault = holder.next();
	let _after = TokenAccount::from_account_view(vault)?.amount();

	let mut cursor = AccountsCursor::new(accounts);
	let vault = cursor.current()?;
	let _before_cur = TokenAccount::from_account_view(vault)?.amount();
	Token2022TransferChecked::new(source, mint, vault, owner, 10, 0).invoke()?;
	let vault = cursor.current()?;
	let _after_cur = TokenAccount::from_account_view(vault)?.amount();
	Ok(())
}

/// Immutable `&self` methods and multi-arg `&mut self` methods do not collapse
/// shadowed locals into a single `MutAccessor` identity.
fn immutable_and_multi_arg_accessors_stay_distinct(
	source: &AccountView,
	mint: &AccountView,
	holder: &mut VaultHolder<'_>,
	owner: &AccountView,
) -> Result<(), ()> {
	let vault = holder.take_ref();
	let _before = TokenAccount::from_account_view(vault)?.amount();
	let vault = holder.take_ref();
	Token2022TransferChecked::new(source, mint, vault, owner, 10, 0).invoke()?;
	//~^ ERROR: transfer into `vault` is not accounted from its observed balance delta
	let _after = TokenAccount::from_account_view(vault)?.amount();

	let vault = holder.take_at(0);
	let _before2 = TokenAccount::from_account_view(vault)?.amount();
	let vault = holder.take_at(1);
	Token2022TransferChecked::new(source, mint, vault, owner, 10, 0).invoke()?;
	//~^ ERROR: transfer into `vault` is not accounted from its observed balance delta
	let _after2 = TokenAccount::from_account_view(vault)?.amount();
	Ok(())
}

/// Test modules named `tests` are skipped.
mod tests {
	use super::*;

	pub fn skipped_in_tests(
		source: &AccountView,
		mint: &AccountView,
		vault: &AccountView,
		owner: &AccountView,
	) -> Result<(), ()> {
		Token2022TransferChecked::new(source, mint, vault, owner, 10, 0).invoke()
	}
}

fn main() {}

// compile-fail
