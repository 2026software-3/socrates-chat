#!/usr/bin/env bash
set -uo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
mkdir "$TMP/bin"

STAGING=deploy/msi-cubi-staging
SYNC=auto/main-into-staging

export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.com GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.com
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null

cat >"$TMP/bin/gh" <<'FAKE'
#!/usr/bin/env bash
echo "$*" >>"$FAKE_DIR/calls"
prev=""
for arg in "$@"; do
  [[ "$prev" == --body-file ]] && cat "$arg" >>"$FAKE_DIR/calls"
  prev="$arg"
done
case "$*" in
  "pr list "*)
    if [[ -f "$FAKE_DIR/created" && -n "${FAKE_AFTER_CREATE_PR:-}" ]]; then
      echo "$FAKE_AFTER_CREATE_PR"
    else
      echo "${FAKE_OPEN_PR:-}"
    fi
    ;;
  "issue list "*)
    if [[ -f "$FAKE_DIR/issue_created" && -n "${FAKE_AFTER_CREATE_ISSUE:-}" ]]; then
      echo "$FAKE_AFTER_CREATE_ISSUE"
    else
      echo "${FAKE_OPEN_ISSUE:-}"
    fi
    ;;
  "issue view "*) echo "${FAKE_LAST_ISSUE_REPORT:-}" ;;
  "pr merge "*) [[ -z "${FAKE_MERGE_FAILS:-}" ]] || { echo "auto merge is not allowed" >&2; exit 1; } ;;
  "pr create "*) touch "$FAKE_DIR/created" ;;
  "issue create "*) touch "$FAKE_DIR/issue_created" ;;
  "pr close "* | "pr edit "* | "issue comment "* | "issue close "* | "label create "*) ;;
  *) echo "unexpected gh call: $*" >&2; exit 1 ;;
esac
FAKE
chmod +x "$TMP/bin/gh"

commit() {
  local repo="$1" file="$2" content="$3" message="$4"
  mkdir -p "$(dirname "$repo/$file")"
  printf '%s\n' "$content" >"$repo/$file"
  git -C "$repo" add -A
  git -C "$repo" commit -q -m "$message"
}

setup() {
  rm -rf "$TMP/origin.git" "$TMP/seed" "$TMP/runner"
  git init -q --bare -b main "$TMP/origin.git"
  git clone -q "$TMP/origin.git" "$TMP/seed" 2>/dev/null
  git -C "$TMP/seed" switch -q -c main
  commit "$TMP/seed" app.txt base "chore: base"
  git -C "$TMP/seed" push -q origin main
  git -C "$TMP/seed" push -q origin "main:refs/heads/$STAGING"
}
main_commit() {
  local file="$1" content="$2" message="$3"
  git -C "$TMP/seed" switch -q main
  commit "$TMP/seed" "$file" "$content" "$message"
  git -C "$TMP/seed" push -q origin main
}
staging_commit() {
  local file="$1" content="$2" message="$3"
  git -C "$TMP/seed" switch -q -C staging-work "origin/$STAGING"
  commit "$TMP/seed" "$file" "$content" "$message"
  git -C "$TMP/seed" push -q origin "staging-work:refs/heads/$STAGING"
  git -C "$TMP/seed" switch -q main
}
remote_sha() {
  local branch="$1"
  git -C "$TMP/origin.git" rev-parse -q --verify "refs/heads/$branch" 2>/dev/null || true
}

out="" code=0 calls=""
run() {
  local env_overrides=("$@")
  rm -rf "$TMP/runner" "$TMP/calls" "$TMP/created" "$TMP/issue_created" "$TMP/result.env"
  git clone -q "$TMP/origin.git" "$TMP/runner" 2>/dev/null
  out=$(cd "$TMP/runner" && env PATH="$TMP/bin:$PATH" FAKE_DIR="$TMP" GH_TOKEN=x REPO=o/r NOTIFY=alice "${env_overrides[@]}" "$HERE/staging-sync.sh" 2>&1)
  code=$?
  calls=""
  [[ -f "$TMP/calls" ]] && calls=$(<"$TMP/calls")
  result=""
  [[ -f "$TMP/result.env" ]] && result=$(<"$TMP/result.env")
}

failures=0
check() {
  local name="$1" failed_conditions="$2"
  if [[ "$failed_conditions" -eq 0 ]]; then echo "ok   - $name"; else
    echo "FAIL - $name (exit $code)"
    echo "$out" | sed 's/^/       out: /'
    echo "$calls" | sed 's/^/       gh:  /'
    failures=$((failures + 1))
  fi
}
has() { local text="$1"; [[ "$calls" == *"$text"* ]]; echo $?; }
hasnt() { local text="$1"; [[ "$calls" != *"$text"* ]]; echo $?; }
outhas() { local text="$1"; [[ "$out" == *"$text"* ]]; echo $?; }
res_has() { local text="$1"; [[ "$result" == *"$text"* ]]; echo $?; }

setup
run RESULT_FILE="$TMP/result.env"
check "up to date: nothing pushed, no PR" $(( code + $(hasnt "pr create") + $(outhas "已是最新") + $([[ -z "$(remote_sha "$SYNC")" ]]; echo $?) + $(res_has "outcome=up_to_date") ))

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
check "clean merge: PR body includes manual bot mention hints" $(( $(has "### 手動觸發機器人") + $(has "\`@socrates-staging-sync\`") + $(has "\`@socrates-staging-sync recreate\`") ))
check "clean merge: auto-merge is off by default" $(hasnt "pr merge")

first_sync=$sync_sha
run FAKE_OPEN_PR=7 BOT_SLUG=custom-bot
check "clean merge: custom BOT_SLUG is reflected in PR body hints" $(( code + $(has "\`@custom-bot\`") + $(has "\`@custom-bot recreate\`") ))

first_sync=$sync_sha
run FAKE_OPEN_PR=7 RESULT_FILE="$TMP/result.env"
check "rerun: sync branch not rewritten, PR edited instead of created" $(( code + $([[ "$(remote_sha "$SYNC")" == "$first_sync" ]]; echo $?) + $(hasnt "pr create") + $(has "pr edit 7") + $(res_has "outcome=updated") + $(res_has "pr_number=7") ))

run RECREATE_PR=true FAKE_OPEN_PR=7 FAKE_AFTER_CREATE_PR=8 AUTO_MERGE=true RESULT_FILE="$TMP/result.env"
check "recreate: closes existing PR without deleting branch and opens a new PR" $(( code + $(has "pr close 7 --repo o/r") + $(hasnt "--delete-branch") + $(has "pr create") + $(has "pr merge 8 --repo o/r --auto --merge") + $(res_has "outcome=recreated") + $(res_has "closed_pr=7") + $(res_has "pr_number=8") ))

run RECREATE_PR=true FAKE_AFTER_CREATE_PR=12 RESULT_FILE="$TMP/result.env"
check "recreate without open PR: creates PR without closing" $(( code + $(hasnt "pr close") + $(has "pr create") + $(res_has "outcome=created") + $(res_has "pr_number=12") ))

run RECREATE_PR=true DRY_RUN=true FAKE_OPEN_PR=7
check "recreate dry run: no push, no gh write" $(( code + $(hasnt "pr close") + $(hasnt "pr create") + $(outhas "close PR #7") + $(outhas "create PR") ))

staging_commit s.txt s "feat: staging only"
run FAKE_OPEN_PR=7
new_sync=$(remote_sha "$SYNC")
check "staging moved: sync branch rebuilt on the new staging head" $(( code + $([[ "$new_sync" != "$first_sync" ]]; echo $?) + $([[ "$(git -C "$TMP/origin.git" rev-parse "$new_sync^1")" == "$(remote_sha "$STAGING")" ]]; echo $?) ))

run FAKE_OPEN_PR=7 AUTO_MERGE=true
check "auto-merge: asks for a merge commit, never squash" $(( code + $(has "pr merge 7 --repo o/r --auto --merge") ))
run FAKE_OPEN_PR=7 AUTO_MERGE=true FAKE_MERGE_FAILS=1
check "auto-merge failure is a warning, the PR stays for a human" $(( code + $(outhas "::warning::") ))

setup
main_commit app.txt "from main" "feat: main edit (#201)"
staging_commit app.txt "from staging" "feat: staging edit"
run
check "conflict: nothing pushed, issue opened with the file and the maintainer" $(( code + $([[ -z "$(remote_sha "$SYNC")" ]]; echo $?) + $(hasnt "pr create") + $(has "issue create") + $(has "--label deploy-conflict") + $(has "app.txt") + $(has "@alice") + $(has "\`@socrates-staging-sync\`") ))
run FAKE_OPEN_ISSUE=9 RESULT_FILE="$TMP/result.env"
check "conflict: an existing issue gets a comment, not a duplicate" $(( code + $(hasnt "issue create") + $(has "issue comment 9") + $(res_has "outcome=conflict") + $(res_has "conflict_issue=9") ))

check "conflict: the report carries the conflict signature" $(has "<!-- staging-sync-conflicts: app.txt -->")
run FAKE_OPEN_ISSUE=9 FAKE_LAST_ISSUE_REPORT="earlier report <!-- staging-sync-conflicts: app.txt -->"
check "conflict: same files as the last report, no repeated comment" $(( code + $(hasnt "issue comment") + $(hasnt "issue create") + $(outhas "不重複留言") ))
run FAKE_OPEN_ISSUE=9 FAKE_LAST_ISSUE_REPORT="earlier report <!-- staging-sync-conflicts: other.txt -->"
check "conflict: different files from the last report get a new comment" $(( code + $(has "issue comment 9") ))

git -C "$TMP/seed" switch -q -C staging-work "origin/$STAGING"
git -C "$TMP/seed" merge -q -X ours --no-edit origin/main
git -C "$TMP/seed" push -q origin "staging-work:refs/heads/$STAGING"
run FAKE_OPEN_ISSUE=9
check "resolved: open conflict issue is closed" $(( code + $(has "issue close 9") + $(hasnt "pr create") ))

setup
main_commit a.txt one "feat: one (#301)"
run DRY_RUN=true
check "dry run: no push, no gh write" $(( code + $([[ -z "$(remote_sha "$SYNC")" ]]; echo $?) + $(hasnt "pr create") + $(hasnt "issue create") ))

setup
main_commit a.txt one "feat: one (#401)"
run STAGING_BRANCH=does/not-exist
check "unknown staging branch fails loudly" $(( $([[ "$code" -ne 0 ]]; echo $?) ))

[[ "$failures" -eq 0 ]] && echo "all passed" || { echo "$failures failed"; exit 1; }
