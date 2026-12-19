#!/usr/bin/env bash
set -uo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.com GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.com
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null

failures=0
fail() { echo "FAIL: $*" >&2; failures=$((failures + 1)); }

commit() {
  local file="$1" content="$2"
  printf '%s\n' "$content" >"$REPO/$file"
  git -C "$REPO" add -A
  git -C "$REPO" commit -q -m "change $file"
}

# main: base; staging: diverges on shared.txt and old.txt; main has already diverged on old.txt (existing conflict).
setup() {
  REPO="$TMP/repo"
  rm -rf "$REPO"
  git init -q -b main "$REPO"
  printf 'a\nb\nc\n' >"$REPO/shared.txt"
  printf 'x\n' >"$REPO/old.txt"
  printf 'free\n' >"$REPO/free.txt"
  git -C "$REPO" add -A
  git -C "$REPO" commit -q -m base
  git -C "$REPO" switch -q -c staging
  commit shared.txt $'a\nSTAGING\nc'
  commit old.txt 'staging old'
  git -C "$REPO" update-ref refs/remotes/origin/deploy/msi-cubi-staging staging
  git -C "$REPO" switch -q main
  commit old.txt 'main old'
}

# Builds the PR's merge commit like GitHub does: first parent is main, second is the PR head.
pr_merge() {
  git -C "$REPO" switch -q -c pr main
  commit "$1" "$2"
  git -C "$REPO" switch -q main
  git -C "$REPO" merge -q --no-ff --no-edit pr
  git -C "$REPO" rev-parse HEAD
}

run() {
  (cd "$REPO" && CANDIDATE="$1" SUMMARY_FILE="$TMP/summary" "$HERE/staging-conflict-check.sh") >"$TMP/out" 2>&1
  echo $? >"$TMP/status"
}

# A PR that edits the line staging changed adds a conflict.
setup
rm -f "$TMP/summary"
run "$(pr_merge shared.txt $'a\nMAIN\nc')"
[[ "$(cat "$TMP/status")" == 0 ]] || fail "conflicting PR: exit status $(cat "$TMP/status"), want 0"
grep -q '::warning file=shared.txt::' "$TMP/out" || fail "conflicting PR: no warning for shared.txt"
grep -q '::warning file=old.txt::' "$TMP/out" && fail "conflicting PR: old.txt already conflicted on main and must not be blamed on the PR"
grep -q 'old.txt' "$TMP/summary" || fail "conflicting PR: summary does not list the existing conflict"
grep -q '`shared.txt`' "$TMP/summary" || fail "conflicting PR: summary does not list shared.txt"

# A PR that touches files staging never changed adds nothing.
setup
rm -f "$TMP/summary"
run "$(pr_merge free.txt 'main only')"
[[ "$(cat "$TMP/status")" == 0 ]] || fail "clean PR: exit status $(cat "$TMP/status"), want 0"
grep -q '::warning' "$TMP/out" && fail "clean PR: unexpected warning: $(cat "$TMP/out")"
grep -q '不會讓' "$TMP/summary" || fail "clean PR: summary does not say the PR adds no conflict"

# Without the staging ref the check is skipped, not failed.
setup
git -C "$REPO" update-ref -d refs/remotes/origin/deploy/msi-cubi-staging
run "$(git -C "$REPO" rev-parse HEAD)"
[[ "$(cat "$TMP/status")" == 0 ]] || fail "missing staging ref: exit status $(cat "$TMP/status"), want 0"
grep -q '::notice::' "$TMP/out" || fail "missing staging ref: no notice"

if ((failures)); then
  echo "$failures failure(s)" >&2
  exit 1
fi
echo "staging-conflict-check: all tests passed"
