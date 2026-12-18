//! Shared analysis helpers used across Pina's lint passes.

extern crate rustc_hir;
extern crate rustc_lint;
extern crate rustc_middle;

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;

use rustc_hir::def_id::DefId;
use rustc_lint::LateContext;
use rustc_middle::ty::Ty;
use rustc_middle::ty::TyCtxt;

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
	static DEF_PATH_CACHE: RefCell<SessionCache<DefId, Rc<str>>> =
		RefCell::new(SessionCache::default());
}

/// Return the cached `def_path_str` for `def_id` within the current compiler
/// session.
#[coverage(off)]
pub(crate) fn cached_def_path_str(tcx: TyCtxt<'_>, def_id: DefId) -> Rc<str> {
	let session_key = std::ptr::from_ref(tcx.sess) as usize;
	if let Some(cached) = DEF_PATH_CACHE.with(|cache| cache.borrow_mut().get(session_key, &def_id))
	{
		return cached;
	}
	let path: Rc<str> = Rc::from(tcx.def_path_str(def_id));
	DEF_PATH_CACHE.with(|cache| {
		cache
			.borrow_mut()
			.insert(session_key, def_id, Rc::clone(&path));
	});
	path
}

/// Whether `crate_name` belongs to Pina's own framework crates, whose internal
/// primitives implement the safety checks enforced on user programs.
pub fn is_framework_crate(crate_name: &str) -> bool {
	matches!(crate_name, "pina" | "pina_macros")
}

/// Whether a definition path belongs to a `tests` module.
///
/// Only exact `tests` path segments are skipped: domain modules such as
/// `snapshots`, `benchmarks`, `fuzz`, `contests`, or `staking_snapshots` are
/// production code and must never be silently excluded.
pub fn should_skip_def_path(def_path: &str) -> bool {
	def_path.split("::").any(|segment| segment == "tests")
}

/// Whether a function definition should be skipped by Pina's security lints.
#[coverage(off)]
pub(crate) fn should_skip_def(cx: &LateContext<'_>, def_id: DefId) -> bool {
	if is_framework_crate(cx.tcx.crate_name(def_id.krate).as_str()) {
		return true;
	}
	should_skip_def_path(&cached_def_path_str(cx.tcx, def_id))
}

/// Whether `ty` (after peeling references) is a `solana_account_view` borrow
/// guard (`Ref` or `RefMut`).
#[coverage(off)]
pub(crate) fn is_account_borrow_guard_ty(tcx: TyCtxt<'_>, ty: Ty<'_>, mutable_only: bool) -> bool {
	let Some(definition) = ty.peel_refs().ty_adt_def() else {
		return false;
	};
	let def_id = definition.did();
	if tcx.crate_name(def_id.krate).as_str() != "solana_account_view" {
		return false;
	}
	let name = tcx.item_name(def_id);
	if mutable_only {
		name.as_str() == "RefMut"
	} else {
		matches!(name.as_str(), "Ref" | "RefMut")
	}
}

/// Whether `def_id` resolves to `core::mem::drop` or `std::mem::drop`.
#[coverage(off)]
pub(crate) fn is_drop_def(tcx: TyCtxt<'_>, def_id: DefId) -> bool {
	matches!(
		cached_def_path_str(tcx, def_id).as_ref(),
		"std::mem::drop" | "core::mem::drop"
	)
}

#[cfg(test)]
mod tests {
	use std::rc::Rc;

	use super::SessionCache;
	use super::is_framework_crate;
	use super::should_skip_def_path;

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
	fn is_framework_crate_matches_only_pina_and_pina_macros() {
		assert!(is_framework_crate("pina"));
		assert!(is_framework_crate("pina_macros"));
		assert!(!is_framework_crate("my_pina"));
		assert!(!is_framework_crate("escrow_program"));
	}

	#[test]
	fn should_skip_def_path_skips_only_tests_modules() {
		assert!(should_skip_def_path("my_program::tests::withdraw"));
		assert!(should_skip_def_path("tests::withdraw"));

		// Production modules — including `snapshots`, `benchmarks`, and `fuzz` —
		// must NEVER be silently skipped.
		assert!(!should_skip_def_path("my_program::snapshots::take"));
		assert!(!should_skip_def_path("my_program::staking_snapshots::take"));
		assert!(!should_skip_def_path("my_program::benchmarks::price_feed"));
		assert!(!should_skip_def_path("my_program::fuzz::oracle"));
		assert!(!should_skip_def_path("my_program::contests::claim_prize"));
		assert!(!should_skip_def_path("my_program::fuzzy_match::settle"));
	}
}
