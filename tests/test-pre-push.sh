#!/usr/bin/env bash
# Regression test for the installed pre-push hook. Every repository and remote
# is disposable and local; fixture secrets are generated only in temporary
# repositories and never written to this checkout.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PROFILE_SCRIPT="$REPO_ROOT/.devenv/profile/bin/lint:pre-push"
CONFIG_SOURCE="$REPO_ROOT/.pre-commit-config.yaml"

if [ ! -x "$PROFILE_SCRIPT" ] || [ ! -e "$CONFIG_SOURCE" ]; then
	if command -v devenv >/dev/null 2>&1; then
		echo "Building the devenv profile and hook configuration..."
		(cd "$REPO_ROOT" && devenv shell -- true)
	else
		echo "Run 'devenv shell -- true' first so the installed hook exists." >&2
		exit 2
	fi
fi

if [ ! -x "$PROFILE_SCRIPT" ] || [ ! -e "$CONFIG_SOURCE" ]; then
	echo "The devenv profile or generated .pre-commit-config.yaml is missing." >&2
	exit 2
fi

HOOK_SOURCE="$(git -C "$REPO_ROOT" rev-parse --path-format=absolute --git-path hooks/pre-push)"
if [ ! -x "$HOOK_SOURCE" ] || ! grep -q "lint:pre-push" "$HOOK_SOURCE"; then
	echo "The installed pre-push hook is missing at $HOOK_SOURCE; run 'devenv shell -- true'." >&2
	exit 2
fi

export GIT_ALLOW_PROTOCOL=file
export GIT_TERMINAL_PROMPT=0
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_OBJECT_DIRECTORY GIT_COMMON_DIR

TEST_ROOT="$(mktemp -d /tmp/pina-pre-push-test.XXXXXX)"
case "$TEST_ROOT" in
"$REPO_ROOT"/*)
	echo "Refusing to create fixtures inside the checkout: $TEST_ROOT" >&2
	exit 2
	;;
esac
cleanup() {
	rm -rf "$TEST_ROOT"
}
trap cleanup EXIT INT TERM

LOG_INDEX=0
LAST_LOG=""
LAST_MS=0
CLEAN_PUSH_MS=0
SECRET_PUSH_MS=0

now_ms() {
	if [[ "${EPOCHREALTIME:-}" =~ ^([0-9]+)[,.]([0-9]+)$ ]]; then
		local seconds="${BASH_REMATCH[1]}"
		local fraction="${BASH_REMATCH[2]}000"
		printf '%s\n' "$((10#$seconds * 1000 + 10#${fraction:0:3}))"
	elif command -v perl >/dev/null 2>&1; then
		perl -MTime::HiRes=time -e 'printf "%.0f\n", time * 1000'
	else
		printf '%s000\n' "$(date +%s)"
	fi
}

new_fixture() {
	local name="$1"
	FIXTURE_DIR="$TEST_ROOT/$name"
	mkdir -p "$FIXTURE_DIR"
	ORIGIN="$FIXTURE_DIR/origin.git"
	OTHER="$FIXTURE_DIR/other.git"
	WORK="$FIXTURE_DIR/work"

	git init --bare -q --initial-branch=main "$ORIGIN"
	git init --bare -q --initial-branch=main "$OTHER"
	git init -q --initial-branch=main "$WORK"
	git -C "$WORK" remote add origin "$ORIGIN"
	git -C "$WORK" remote add other "$OTHER"
	cp "$REPO_ROOT/dprint.json" "$WORK/dprint.json"
	cp "$REPO_ROOT/.gitleaks.toml" "$WORK/.gitleaks.toml"
	printf '# Pre-push fixture\n' >"$WORK/readme.md"
	git -C "$WORK" add -A
	git -C "$WORK" commit -qm "base"

	# Seed both bare remotes without hooks, then fetch their tracking refs.
	git -C "$WORK" push -q -u origin main
	git -C "$WORK" fetch -q origin
	git -C "$WORK" push -q other main
	git -C "$WORK" fetch -q other

	cp -L "$CONFIG_SOURCE" "$WORK/.pre-commit-config.yaml"
	mkdir -p "$WORK/.git/hooks"
	cp "$HOOK_SOURCE" "$WORK/.git/hooks/pre-push"
	chmod +x "$WORK/.git/hooks/pre-push"
}

write_secret_marker() {
	local path="$1"
	local token
	token="ghp_$(printf 'pina-pre-push-regression-test-fixture' | sha256sum | cut -c1-36)"
	printf '%s=%s\n' TOKEN "$token" >"$path"
}

run_push() {
	local expected="$1"
	local label="$2"
	local repo="$3"
	shift 3
	LOG_INDEX=$((LOG_INDEX + 1))
	LAST_LOG="$TEST_ROOT/push-$LOG_INDEX.log"
	local start
	local end
	local rc
	start="$(now_ms)"
	if git -C "$repo" push "$@" >"$LAST_LOG" 2>&1; then
		rc=0
	else
		rc=$?
	fi
	end="$(now_ms)"
	LAST_MS=$((end - start))

	if [ "$expected" = "success" ] && [ "$rc" -ne 0 ]; then
		cat "$LAST_LOG" >&2
		echo "FAIL: $label: expected push to succeed, got exit $rc" >&2
		exit 1
	fi
	if [ "$expected" = "failure" ] && [ "$rc" -eq 0 ]; then
		cat "$LAST_LOG" >&2
		echo "FAIL: $label: expected push to be rejected" >&2
		exit 1
	fi
	if [ "$expected" = "success" ]; then
		printf 'ok - %-38s clean push in %s ms\n' "$label" "$LAST_MS"
	else
		printf 'ok - %-38s rejected in %s ms\n' "$label" "$LAST_MS"
	fi
}

assert_log_contains() {
	local needle="$1"
	if ! grep -Fq -- "$needle" "$LAST_LOG"; then
		echo "FAIL: expected hook log to contain '$needle':" >&2
		cat "$LAST_LOG" >&2
		exit 1
	fi
}

assert_remote_ref_absent() {
	local branch="$1"
	if git -C "$ORIGIN" rev-parse --verify --quiet "refs/heads/$branch" >/dev/null; then
		echo "FAIL: rejected push still created origin/$branch" >&2
		exit 1
	fi
}

assert_remote_ref_equals() {
	local branch="$1"
	local expected="$2"
	local actual
	actual="$(git -C "$ORIGIN" rev-parse --verify "refs/heads/$branch")"
	if [ "$actual" != "$expected" ]; then
		echo "FAIL: origin/$branch is $actual, expected $expected" >&2
		exit 1
	fi
}

run_hook_direct() {
	local input="$1"
	LOG_INDEX=$((LOG_INDEX + 1))
	LAST_LOG="$TEST_ROOT/hook-$LOG_INDEX.log"
	local rc
	if (
		cd "$WORK"
		printf '%s' "$input" | "$HOOK_SOURCE" origin "$ORIGIN"
	) >"$LAST_LOG" 2>&1; then
		rc=0
	else
		rc=$?
	fi
	if [ "$rc" -eq 0 ]; then
		cat "$LAST_LOG" >&2
		echo "FAIL: expected hook invocation to fail closed" >&2
		exit 1
	fi
	printf 'ok - %-38s rejected direct hook input\n' "uncertain hook input"
}

# 1. A clean new branch pushes, and the outgoing range is scanned fast.
new_fixture new-branch-clean
git -C "$WORK" switch -q -c feature-clean main
printf '# Notes\n\nClean change.\n' >"$WORK/notes.md"
git -C "$WORK" add notes.md
git -C "$WORK" commit -qm "clean new branch"
expected="$(git -C "$WORK" rev-parse feature-clean)"
run_push success "clean new branch" "$WORK" origin feature-clean
assert_remote_ref_equals feature-clean "$expected"
CLEAN_PUSH_MS="$LAST_MS"

# 2. A new branch carrying a fake marker is rejected before transfer.
new_fixture new-branch-secret
git -C "$WORK" switch -q -c feature-secret main
write_secret_marker "$WORK/marker.txt"
git -C "$WORK" add marker.txt
git -C "$WORK" commit -qm "secret new branch"
run_push failure "secret new branch" "$WORK" origin feature-secret
assert_log_contains "github-pat"
assert_remote_ref_absent feature-secret
SECRET_PUSH_MS="$LAST_MS"

# 3. A non-HEAD clean ref may push while an unrelated local branch holds a
# secret; the non-HEAD secret ref itself must still be rejected.
new_fixture non-head
git -C "$WORK" switch -q -c secret-head main
write_secret_marker "$WORK/head-marker.txt"
git -C "$WORK" add head-marker.txt
git -C "$WORK" commit -qm "secret on local branch"
git -C "$WORK" switch -q -c clean-other main
printf '# Clean\n\nOther branch.\n' >"$WORK/clean-other.md"
git -C "$WORK" add clean-other.md
git -C "$WORK" commit -qm "clean non-HEAD branch"
clean_other_commit="$(git -C "$WORK" rev-parse clean-other)"
git -C "$WORK" switch -q secret-head
run_push success "non-HEAD clean push" "$WORK" origin clean-other:refs/heads/pushed-clean
assert_remote_ref_equals pushed-clean "$clean_other_commit"
run_push failure "non-HEAD secret push" "$WORK" origin secret-head:refs/heads/pushed-secret
assert_log_contains "github-pat"
assert_remote_ref_absent pushed-secret

# 4. A detached HEAD push is derived from the ref being pushed.
new_fixture detached
git -C "$WORK" switch -q -c detached-secret main
write_secret_marker "$WORK/detached-marker.txt"
git -C "$WORK" add detached-marker.txt
git -C "$WORK" commit -qm "secret on detached HEAD"
git -C "$WORK" switch -q --detach HEAD
run_push failure "detached secret push" "$WORK" origin HEAD:refs/heads/detached-target
assert_log_contains "github-pat"
assert_remote_ref_absent detached-target

# 5. Multi-ref pushes scan the union of every ref update, and a clean ref can
# still be pushed afterwards.
new_fixture multi-ref
git -C "$WORK" switch -q -c multi-clean main
printf '# Multi\n\nClean branch.\n' >"$WORK/multi.md"
git -C "$WORK" add multi.md
git -C "$WORK" commit -qm "clean multi-ref branch"
git -C "$WORK" switch -q -c multi-secret main
write_secret_marker "$WORK/multi-marker.txt"
git -C "$WORK" add multi-marker.txt
git -C "$WORK" commit -qm "secret multi-ref branch"
run_push failure "multi-ref secret push" "$WORK" origin multi-clean multi-secret
assert_log_contains "github-pat"
assert_remote_ref_absent multi-clean
assert_remote_ref_absent multi-secret
multi_clean_commit="$(git -C "$WORK" rev-parse multi-clean)"
run_push success "multi-ref clean push" "$WORK" origin multi-clean
assert_remote_ref_equals multi-clean "$multi_clean_commit"

# 6. A commit fetched from another remote is still scanned when it is new to
# the destination.
new_fixture other-remote
SCRATCH="$FIXTURE_DIR/scratch"
git clone -q "$OTHER" "$SCRATCH"
git -C "$SCRATCH" switch -q -c leak main
write_secret_marker "$SCRATCH/other-marker.txt"
git -C "$SCRATCH" add other-marker.txt
git -C "$SCRATCH" commit -qm "secret only on other remote"
leak_commit="$(git -C "$SCRATCH" rev-parse leak)"
git -C "$SCRATCH" push -q origin leak
git -C "$WORK" fetch -q other
if [ "$(git -C "$WORK" rev-parse refs/remotes/other/leak)" != "$leak_commit" ]; then
	echo "FAIL: other/leak remote-tracking ref was not fetched" >&2
	exit 1
fi
git -C "$WORK" branch from-other "$leak_commit"
run_push failure "commit known on other remote" "$WORK" origin from-other
assert_log_contains "github-pat"
assert_remote_ref_absent from-other

# 7. A named remote's fetch side says nothing about its separate push
# destination: commits only on the fetch side are still scanned.
new_fixture split-remote
SPLIT_PUSH="$FIXTURE_DIR/push.git"
git init --bare -q --initial-branch=main "$SPLIT_PUSH"
git -C "$WORK" remote add split "$ORIGIN"
git -C "$WORK" remote set-url --push split "$SPLIT_PUSH"

SCRATCH="$FIXTURE_DIR/split-fetch-seed"
git clone -q "$ORIGIN" "$SCRATCH"
git -C "$SCRATCH" switch -q -c split-leak main
write_secret_marker "$SCRATCH/split-marker.txt"
git -C "$SCRATCH" add split-marker.txt
git -C "$SCRATCH" commit -qm "secret only on split fetch side"
split_leak_expected="$(git -C "$SCRATCH" rev-parse split-leak)"
git -C "$SCRATCH" push -q origin split-leak

git -C "$WORK" fetch -q split
split_leak_commit="$(git -C "$WORK" rev-parse refs/remotes/split/split-leak)"
if [ "$split_leak_commit" != "$split_leak_expected" ]; then
	echo "FAIL: split fetch tracking ref was not updated" >&2
	exit 1
fi
git -C "$WORK" switch -q -c split-leak "$split_leak_commit"
run_push failure "split remote secret push" "$WORK" split split-leak
assert_log_contains "github-pat"
if git -C "$SPLIT_PUSH" rev-parse --verify --quiet refs/heads/split-leak >/dev/null; then
	echo "FAIL: rejected push created ref on split push destination" >&2
	exit 1
fi

git -C "$WORK" switch -q -c split-clean main
printf '# Split\n\nLegitimate push.\n' >"$WORK/split-clean.md"
git -C "$WORK" add split-clean.md
git -C "$WORK" commit -qm "clean split push"
split_clean_commit="$(git -C "$WORK" rev-parse split-clean)"
run_push success "split remote clean push" "$WORK" split split-clean
if [ "$(git -C "$SPLIT_PUSH" rev-parse --verify refs/heads/split-clean)" != "$split_clean_commit" ]; then
	echo "FAIL: split clean push did not update push destination" >&2
	exit 1
fi

# 8. NUL-delimited changed paths survive Café/space filenames for clean pushes.
new_fixture format-nul-clean
git -C "$WORK" switch -q -c unicode-clean main
printf '# Café\n\nClean markdown.\n' >"$WORK/café.md"
printf '# Space\n\nClean markdown.\n' >"$WORK/space name.md"
git -C "$WORK" add -- "café.md" "space name.md"
git -C "$WORK" commit -qm "clean unicode and space names"
unicode_commit="$(git -C "$WORK" rev-parse unicode-clean)"
run_push success "NUL-delimited clean filenames" "$WORK" origin unicode-clean
assert_remote_ref_equals unicode-clean "$unicode_commit"

# 9. The formatter receives the actual Unicode/space paths and rejects bad
# formatting on them.
new_fixture format-nul-reject
git -C "$WORK" switch -q -c unicode-bad main
printf '#   Bad\n\n* item\n' >"$WORK/café.md"
printf '#   Bad\n\n* item\n' >"$WORK/space name.md"
git -C "$WORK" add -- "café.md" "space name.md"
git -C "$WORK" commit -qm "bad formatting on unicode and space names"
run_push failure "NUL-delimited unformatted files" "$WORK" origin unicode-bad
assert_log_contains "café.md"
assert_log_contains "space name.md"
assert_log_contains "not formatted"
assert_remote_ref_absent unicode-bad

# 10. Malformed hook input fails closed, while a manual run with no hook input
# scans all local commits conservatively.
new_fixture uncertain-input
git -C "$WORK" switch -q -c local-only-secret main
write_secret_marker "$WORK/local-marker.txt"
git -C "$WORK" add local-marker.txt
git -C "$WORK" commit -qm "local-only secret"
run_hook_direct $'malformed input\n'
assert_log_contains "refusing to push"
if (
	cd "$WORK"
	"$HOOK_SOURCE" origin "$ORIGIN" </dev/null
) >"$TEST_ROOT/manual-hook.log" 2>&1; then
	echo "FAIL: manual hook invocation should conservatively scan local commits" >&2
	exit 1
fi
if ! grep -Fq "github-pat" "$TEST_ROOT/manual-hook.log"; then
	echo "FAIL: manual hook invocation did not scan the local secret" >&2
	cat "$TEST_ROOT/manual-hook.log" >&2
	exit 1
fi
printf 'ok - %-38s scanned conservative fallback\n' "manual hook invocation"

max_push_ms="${PINA_PRE_PUSH_TEST_MAX_MS:-60000}"
if [ "$CLEAN_PUSH_MS" -gt "$max_push_ms" ] || [ "$SECRET_PUSH_MS" -gt "$max_push_ms" ]; then
	echo "FAIL: pre-push took too long (clean ${CLEAN_PUSH_MS}ms, rejected ${SECRET_PUSH_MS}ms, limit ${max_push_ms}ms)" >&2
	exit 1
fi
printf 'timing: clean push %s ms, rejected secret push %s ms (limit %s ms)\n' \
	"$CLEAN_PUSH_MS" "$SECRET_PUSH_MS" "$max_push_ms"
echo "All pre-push regression checks passed."
