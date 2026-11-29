#!/usr/bin/env bash
# Tests staging-sync.sh with real git repos (a local bare "origin") and a fake `gh`.
set -uo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
mkdir "$TMP/bin"

STAGING=deploy/msi-cubi-staging
SYNC=auto/main-into-staging

export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.com GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.com
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null

# Fake gh: records every call in $FAKE_DIR/calls and answers the few queries the script makes.
#   FAKE_OPEN_PR=n      an open sync PR #n exists
#   FAKE_OPEN_ISSUE=n   an open conflict issue #n exists
#   FAKE_MERGE_FAILS=1  `gh pr merge` fails
cat >"$TMP/bin/gh" <<'FAKE'
#!/usr/bin/env bash
echo "$*" >>"$FAKE_DIR/calls"
prev=""
for arg in "$@"; do # the script passes bodies as files that vanish afterwards: record their content too
  [[ "$prev" == --body-file ]] && cat "$arg" >>"$FAKE_DIR/calls"
  prev="$arg"
done
case "$*" in
  "pr list "*) echo "${FAKE_OPEN_PR:-}" ;;
  "issue list "*) echo "${FAKE_OPEN_ISSUE:-}" ;;
  "pr merge "*) [[ -z "${FAKE_MERGE_FAILS:-}" ]] || { echo "auto merge is not allowed" >&2; exit 1; } ;;
  "pr create "* | "pr edit "* | "issue create "* | "issue comment "* | "issue close "* | "label create "*) ;;
  *) echo "unexpected gh call: $*" >&2; exit 1 ;;
esac
FAKE
chmod +x "$TMP/bin/gh"

commit() { # dir file content message
  mkdir -p "$(dirname "$1/$2")"
  printf '%s\n' "$3" >"$1/$2"
  git -C "$1" add -A
  git -C "$1" commit -q -m "$4"
}

# Fresh world: origin with main and staging at the same commit, plus a "runner" clone checked out on main.
setup() {
  rm -rf "$TMP/origin.git" "$TMP/seed" "$TMP/runner"
  git init -q --bare -b main "$TMP/origin.git"
  git clone -q "$TMP/origin.git" "$TMP/seed" 2>/dev/null
  git -C "$TMP/seed" switch -q -c main
  commit "$TMP/seed" app.txt base "chore: base"
  git -C "$TMP/seed" push -q origin main
  git -C "$TMP/seed" push -q origin "main:refs/heads/$STAGING"
}
main_commit() { # file content message: a new commit on main
  git -C "$TMP/seed" switch -q main
  commit "$TMP/seed" "$1" "$2" "$3"
  git -C "$TMP/seed" push -q origin main
}
staging_commit() { # file content message: a new commit on staging
  git -C "$TMP/seed" switch -q -C staging-work "origin/$STAGING"
  commit "$TMP/seed" "$1" "$2" "$3"
  git -C "$TMP/seed" push -q origin "staging-work:refs/heads/$STAGING"
  git -C "$TMP/seed" switch -q main
}
remote_sha() { git -C "$TMP/origin.git" rev-parse -q --verify "refs/heads/$1" 2>/dev/null || true; }

out="" code=0 calls=""
run() { # env...: runs the script in a fresh clone of origin on main, like actions/checkout does
  rm -rf "$TMP/runner" "$TMP/calls"
  git clone -q "$TMP/origin.git" "$TMP/runner" 2>/dev/null
  out=$(cd "$TMP/runner" && env PATH="$TMP/bin:$PATH" FAKE_DIR="$TMP" GH_TOKEN=x REPO=o/r NOTIFY=alice "$@" "$HERE/staging-sync.sh" 2>&1)
  code=$?
  calls=""
  [[ -f "$TMP/calls" ]] && calls=$(<"$TMP/calls")
}

failures=0
check() { # name, condition (0 = pass)
  if [[ "$2" -eq 0 ]]; then echo "ok   - $1"; else
    echo "FAIL - $1 (exit $code)"
    echo "$out" | sed 's/^/       out: /'
    echo "$calls" | sed 's/^/       gh:  /'
    failures=$((failures + 1))
  fi
}
has() { [[ "$calls" == *"$1"* ]]; echo $?; }       # a gh call containing the text
hasnt() { [[ "$calls" != *"$1"* ]]; echo $?; }
outhas() { [[ "$out" == *"$1"* ]]; echo $?; }

# 1. staging already contains main
setup
run
check "up to date: nothing pushed, no PR" $(( code + $(hasnt "pr create") + $(outhas "已是最新") + $([[ -z "$(remote_sha "$SYNC")" ]]; echo $?) ))

# 2. clean merge opens a PR
setup
main_commit a.txt one "feat: one (#101)"
main_commit backend/migrations/0001_new.sql "create table t();" "feat: migration (#102)"
before=$(remote_sha "$STAGING")
run
sync_sha=$(remote_sha "$SYNC")
check "clean merge: sync branch pushed as a merge of staging and main" $(( code + $([[ -n "$sync_sha" ]]; echo $?) + $([[ "$(git -C "$TMP/origin.git" rev-parse "$sync_sha^1")" == "$before" ]]; echo $?) + $([[ "$(git -C "$TMP/origin.git" rev-parse "$sync_sha^2")" == "$(remote_sha main)" ]]; echo $?) ))
check "clean merge: staging itself is untouched" $(( $([[ "$(remote_sha "$STAGING")" == "$before" ]]; echo $?) ))
check "clean merge: PR created against staging with a Conventional Commits title" $(( $(has "pr create") + $(has "--base $STAGING") + $(has "--head $SYNC") + $(has "chore(merge): 合併 origin/main（到 #102）到 $STAGING") ))
check "clean merge: PR body lists commits and migrations" $(( $(has "feat: one (#101)") + $(has "backend/migrations/0001_new.sql") ))
check "clean merge: auto-merge is off by default" $(hasnt "pr merge")

# 3. second run with nothing new: branch untouched, PR body refreshed
first_sync=$sync_sha
run FAKE_OPEN_PR=7
check "rerun: sync branch not rewritten, PR edited instead of created" $(( code + $([[ "$(remote_sha "$SYNC")" == "$first_sync" ]]; echo $?) + $(hasnt "pr create") + $(has "pr edit 7") ))

# 4. staging moved on: sync branch is rebuilt on the new staging head
staging_commit s.txt s "feat: staging only"
run FAKE_OPEN_PR=7
new_sync=$(remote_sha "$SYNC")
check "staging moved: sync branch rebuilt on the new staging head" $(( code + $([[ "$new_sync" != "$first_sync" ]]; echo $?) + $([[ "$(git -C "$TMP/origin.git" rev-parse "$new_sync^1")" == "$(remote_sha "$STAGING")" ]]; echo $?) ))

# 5. auto-merge
run FAKE_OPEN_PR=7 AUTO_MERGE=true
check "auto-merge: asks for a merge commit, never squash" $(( code + $(has "pr merge 7 --repo o/r --auto --merge") ))
run FAKE_OPEN_PR=7 AUTO_MERGE=true FAKE_MERGE_FAILS=1
check "auto-merge failure is a warning, the PR stays for a human" $(( code + $(outhas "::warning::") ))

# 6. conflict
setup
main_commit app.txt "from main" "feat: main edit (#201)"
staging_commit app.txt "from staging" "feat: staging edit"
run
check "conflict: nothing pushed, issue opened with the file and the maintainer" $(( code + $([[ -z "$(remote_sha "$SYNC")" ]]; echo $?) + $(hasnt "pr create") + $(has "issue create") + $(has "--label deploy-conflict") + $(has "app.txt") + $(has "@alice") ))
run FAKE_OPEN_ISSUE=9
check "conflict: an existing issue gets a comment, not a duplicate" $(( code + $(hasnt "issue create") + $(has "issue comment 9") ))

# 7. conflict resolved by hand: main is merged into staging, so the open issue is closed
git -C "$TMP/seed" switch -q -C staging-work "origin/$STAGING"
git -C "$TMP/seed" merge -q -X ours --no-edit origin/main
git -C "$TMP/seed" push -q origin "staging-work:refs/heads/$STAGING"
run FAKE_OPEN_ISSUE=9
check "resolved: open conflict issue is closed" $(( code + $(has "issue close 9") + $(hasnt "pr create") ))

# 8. dry run writes nothing
setup
main_commit a.txt one "feat: one (#301)"
run DRY_RUN=true
check "dry run: no push, no gh write" $(( code + $([[ -z "$(remote_sha "$SYNC")" ]]; echo $?) + $(hasnt "pr create") + $(hasnt "issue create") ))

# 9. a merge failure that is not a conflict stays an error
setup
main_commit a.txt one "feat: one (#401)"
run STAGING_BRANCH=does/not-exist
check "unknown staging branch fails loudly" $(( $([[ "$code" -ne 0 ]]; echo $?) ))

[[ "$failures" -eq 0 ]] && echo "all passed" || { echo "$failures failed"; exit 1; }
