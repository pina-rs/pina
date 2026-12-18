// normalize-stderr-test: "\n$" -> ""

#![allow(dead_code, unused_assignments, unused_variables)]

const MAX_ACCOUNTS: usize = 4;

struct Account;

fn noop() {}

fn mutate_slice<'a>(slice: &mut &'a [Account], replacement: &'a [Account]) {
	*slice = replacement;
}

/// Negated exceeds-bound check bound to a bool local emits `UnOp::Not`.
fn negated_exceeds_bound_is_safe(remaining: &[Account]) {
	let is_bounded = !(remaining.len() > MAX_ACCOUNTS);
	if is_bounded {
		for _acc in remaining {}
	}
}

/// Const on LHS (`MAX < remaining.len()`): safe with const, rejected with runtime limit.
fn reversed_exceeds_bound(remaining: &[Account], dynamic_limit: usize) {
	if MAX_ACCOUNTS < remaining.len() {
		return;
	}
	for _acc in remaining {}
}

fn reversed_dynamic_exceeds_bound_is_rejected(remaining: &[Account], dynamic_limit: usize) {
	if dynamic_limit < remaining.len() {
		return;
	}
	for _acc in remaining {}
	//~^ ERROR: loop over remaining accounts must be explicitly bounded
}

/// Within-bound check (`remaining.len() <= MAX` and `MAX >= remaining.len()`).
fn within_bound_const_is_safe(remaining: &[Account]) {
	if remaining.len() <= MAX_ACCOUNTS {
		for _acc in remaining {}
	}
	if MAX_ACCOUNTS >= remaining.len() {
		for _acc in remaining {}
	}
}

fn within_bound_dynamic_is_rejected(remaining: &[Account], dynamic_limit: usize) {
	if remaining.len() <= dynamic_limit {
		for _acc in remaining {}
		//~^ ERROR: loop over remaining accounts must be explicitly bounded
	}
	if dynamic_limit >= remaining.len() {
		for _acc in remaining {}
		//~^ ERROR: loop over remaining accounts must be explicitly bounded
	}
}

/// Explicit `match` on a boolean length condition exercises non-zero SwitchInt targets.
fn match_within_bound_is_safe(remaining: &[Account]) {
	match remaining.len() <= MAX_ACCOUNTS {
		true => for _acc in remaining {},
		false => {}
	}
	match remaining.len() > MAX_ACCOUNTS {
		true => {}
		false => for _acc in remaining {},
	}
}

/// Length and condition locals preserved across an intervening `if` join.
fn len_and_cond_across_join_are_safe(remaining: &[Account], flag: bool) {
	let count = remaining.len();
	if flag {
		noop();
	}
	if count > MAX_ACCOUNTS {
		return;
	}
	for _acc in remaining {}
}

fn cond_across_join_is_safe(remaining: &[Account], flag: bool) {
	let ok = remaining.len() <= MAX_ACCOUNTS;
	if flag {
		noop();
	}
	if ok {
		for _acc in remaining {}
	}
}

/// Compiler-temporary alias preserved across a conditional expression join.
fn temp_alias_across_join_is_safe(remaining: &[Account], flag: bool) {
	if (if flag { remaining } else { remaining }).len() > MAX_ACCOUNTS {
		return;
	}
	for _acc in remaining {}
}

/// Mutating `remaining` invalidates a previously computed `len_conds` boolean.
fn mutation_invalidates_len_cond<'a>(mut remaining: &'a [Account], other: &'a [Account]) {
	let ok = remaining.len() <= MAX_ACCOUNTS;
	mutate_slice(&mut remaining, other);
	if ok {
		for _acc in remaining {}
		//~^ ERROR: loop over remaining accounts must be explicitly bounded
	}
}

/// Reassigning through a mutable reference invalidates prior length bounds.
fn indirect_write_invalidates_bound<'a>(mut remaining: &'a [Account], other: &'a [Account]) {
	if remaining.len() > MAX_ACCOUNTS {
		return;
	}
	let slot = &mut remaining;
	*slot = other;
	for _acc in remaining {}
	//~^ ERROR: loop over remaining accounts must be explicitly bounded
}

/// Reassigning a slice after taking an alias does not keep the alias bounded.
fn reassignment_invalidates_temp_alias<'a>(mut remaining: &'a [Account], other: &'a [Account]) {
	if remaining.len() > MAX_ACCOUNTS {
		return;
	}
	remaining = other;
	for _acc in remaining {}
	//~^ ERROR: loop over remaining accounts must be explicitly bounded
}

/// Fixed-size array coerced to a slice is statically bounded.
fn coerced_array_slice_is_safe(a: Account, b: Account) {
	let arr = [a, b];
	let slice: &[Account] = &arr;
	for _acc in slice {}
}

fn main() {}

// compile-fail
