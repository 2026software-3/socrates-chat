#!/usr/bin/env bash
set -uo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
mkdir "$TMP/bin"

STAGING=deploy/msi-cubi-staging
INTEL=deploy/msi-cubi-intel
PROMOTE=auto/staging-into-intel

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
remove() {
  local repo="$1" file="$2" message="$3"
  git -C "$repo" rm -q "$file"
  git -C "$repo" commit -q -m "$message"
}

setup() {
  rm -rf "$TMP/origin.git" "$TMP/seed" "$TMP/runner" "$TMP/calls"
  git init -q --bare -b "$INTEL" "$TMP/origin.git"
  git clone -q "$TMP/origin.git" "$TMP/seed" 2>/dev/null
  git -C "$TMP/seed" switch -q -c "$INTEL"
  commit "$TMP/seed" app.txt base "chore: base"
  commit "$TMP/seed" backend/migrations/001_a.sql "create table a();" "feat: first migration"
  git -C "$TMP/seed" push -q origin "$INTEL"
  git -C "$TMP/seed" push -q origin "$INTEL:refs/heads/$STAGING"
}
on_staging() {
  local file="$1" content="$2" message="$3"
  git -C "$TMP/seed" switch -q -C staging-work "origin/$STAGING"
  commit "$TMP/seed" "$file" "$content" "$message"
  git -C "$TMP/seed" push -q origin "staging-work:refs/heads/$STAGING"
}
on_intel() {
  local file="$1" content="$2" message="$3"
  git -C "$TMP/seed" switch -q -C intel-work "origin/$INTEL"
  commit "$TMP/seed" "$file" "$content" "$message"
  git -C "$TMP/seed" push -q origin "intel-work:refs/heads/$INTEL"
}
staging_rm() {
  local file="$1" message="$2"
  git -C "$TMP/seed" switch -q -C staging-work "origin/$STAGING"
  remove "$TMP/seed" "$file" "$message"
  git -C "$TMP/seed" push -q origin "staging-work:refs/heads/$STAGING"
}
remote_sha() {
  local branch="$1"
  git -C "$TMP/origin.git" rev-parse -q --verify "refs/heads/$branch" 2>/dev/null || true
}
remote_file() {
  local branch="$1" file="$2"
  git -C "$TMP/origin.git" show "$branch:$file" 2>/dev/null || true
}

out="" code=0 calls=""
run() {
  local env_overrides=("$@")
  rm -rf "$TMP/runner" "$TMP/calls" "$TMP/created" "$TMP/issue_created" "$TMP/result.env"
  git clone -q "$TMP/origin.git" "$TMP/runner" 2>/dev/null
  out=$(cd "$TMP/runner" && env PATH="$TMP/bin:$PATH" FAKE_DIR="$TMP" GH_TOKEN=x REPO=o/r NOTIFY=alice "${env_overrides[@]}" "$HERE/staging-promote.sh" 2>&1)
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
eq() { local actual="$1" expected="$2"; [[ "$actual" == "$expected" ]]; echo $?; }
res_has() { local text="$1"; [[ "$result" == *"$text"* ]]; echo $?; }

setup
run RESULT_FILE="$TMP/result.env"
check "up to date: nothing pushed, no PR" $(( code + $(hasnt "pr create") + $(outhas "已含") + $(eq "$(remote_sha "$PROMOTE")" "") + $(res_has "outcome=up_to_date") ))

setup
on_staging a.txt one "feat: one (#101)"
on_staging backend/migrations/002_b.sql "create table b();" "feat: migration (#102)"
staging_head=$(remote_sha "$STAGING")
intel_head=$(remote_sha "$INTEL")
run STAGING_DEPLOY_URL="https://example.test/runs/9" STAGING_DEPLOYED_AT="2026-12-01T03:00:00Z"
p=$(remote_sha "$PROMOTE")
check "clean: promotion branch is a merge of intel and the staging commit" $(( code + $([[ -n "$p" ]]; echo $?) + $(eq "$(git -C "$TMP/origin.git" rev-parse "$p^1")" "$intel_head") + $(eq "$(git -C "$TMP/origin.git" rev-parse "$p^2")" "$staging_head") ))
check "clean: production branch itself is untouched" $(eq "$(remote_sha "$INTEL")" "$intel_head")
check "clean: PR targets intel with a chore(release) title that counts migrations" $(( $(has "pr create") + $(has "--base $INTEL") + $(has "--head $PROMOTE") + $(has "chore(release): 正式環境更新到 staging 版本") + $(has "1 個 migration") ))
check "clean: PR body lists commits, migration, staging deploy and the merge-commit warning" $(( $(has "feat: one (#101)") + $(has "backend/migrations/002_b.sql") + $(has "https://example.test/runs/9") + $(has "不要 squash") ))
check "clean: PR body includes manual bot mention hints" $(( $(has "### 手動觸發機器人") + $(has "\`@socrates-staging-sync\`") + $(has "\`@socrates-staging-sync recreate\`") ))
check "clean: promotion is never auto-merged" $(( $(hasnt "pr merge") + $(hasnt "--auto") ))

setup
on_intel app.txt "from intel" "fix(deploy): intel edit"
on_intel intel-only.txt "prod only" "ci(deploy): production only file"
on_staging app.txt "from staging" "feat: staging edit"
run
p=$(remote_sha "$PROMOTE")
check "diverged: a conflicting file takes the staging version" $(( code + $(eq "$(remote_file "$p" app.txt)" "from staging") ))
check "diverged: a production-only file survives and is listed as differing from staging" $(( $(eq "$(remote_file "$p" intel-only.txt)" "prod only") + $(has "intel-only.txt") + $(has "與 staging 不同的檔案") ))

setup
on_staging a.txt same "feat: add a"
on_intel a.txt same "feat: add a (squashed copy)"
run RESULT_FILE="$TMP/result.env"
check "same content: no PR, says there is nothing to deploy" $(( code + $(hasnt "pr create") + $(outhas "內容相同") + $(res_has "outcome=same_content") ))

setup
on_staging backend/migrations/001_a.sql "create table a_changed();" "fix: edit an old migration"
run
check "modified migration: refused, nothing pushed, conflict issue names the file" $(( code + $(eq "$(remote_sha "$PROMOTE")" "") + $(hasnt "pr create") + $(has "issue create") + $(has "--label prod-promote-conflict") + $(has "backend/migrations/001_a.sql") + $(has "@alice") + $(has "\`@socrates-staging-sync\`") ))

setup
staging_rm backend/migrations/001_a.sql "fix: delete an old migration"
run
check "deleted migration: refused as well" $(( code + $(eq "$(remote_sha "$PROMOTE")" "") + $(hasnt "pr create") + $(has "issue create") ))

setup
on_staging f.txt one "feat: add f"
git -C "$TMP/seed" switch -q -C intel-work "origin/$INTEL"
git -C "$TMP/seed" merge -q --no-edit "origin/$STAGING"
git -C "$TMP/seed" push -q origin "intel-work:refs/heads/$INTEL"
on_intel f.txt two "fix: intel edits f"
staging_rm f.txt "feat: staging removes f"
run
check "modify/delete conflict: refused with an issue, nothing pushed" $(( code + $(eq "$(remote_sha "$PROMOTE")" "") + $(hasnt "pr create") + $(has "issue create") + $(has "f.txt") ))
run FAKE_OPEN_ISSUE=9 RESULT_FILE="$TMP/result.env"
check "conflict: an existing issue gets a comment, not a duplicate" $(( code + $(hasnt "issue create") + $(has "issue comment 9") + $(res_has "outcome=conflict") + $(res_has "conflict_issue=9") ))

setup
on_staging a.txt one "feat: deployed one"
deployed=$(remote_sha "$STAGING")
on_staging b.txt two "feat: not deployed yet"
run STAGING_SHA="$deployed"
p=$(remote_sha "$PROMOTE")
check "pinned sha: promotes exactly the deployed commit" $(( code + $(eq "$(git -C "$TMP/origin.git" rev-parse "$p^2")" "$deployed") + $(has "feat: deployed one") + $(hasnt "feat: not deployed yet") + $(eq "$(remote_file "$p" b.txt)" "") ))

setup
git -C "$TMP/seed" switch -q -C stray "origin/$STAGING"
commit "$TMP/seed" stray.txt x "feat: stray"
stray=$(git -C "$TMP/seed" rev-parse HEAD)
git -C "$TMP/seed" push -q origin "stray:refs/heads/some-other-branch"
run STAGING_SHA="$stray"
check "sha outside staging: fails loudly" $(( $([[ "$code" -ne 0 ]]; echo $?) + $(hasnt "pr create") + $(eq "$(remote_sha "$PROMOTE")" "") ))

setup
on_staging a.txt one "feat: one (#101)"
run
first=$(remote_sha "$PROMOTE")
run FAKE_OPEN_PR=7 RESULT_FILE="$TMP/result.env"
check "rerun: branch not rewritten, PR edited instead of created" $(( code + $(eq "$(remote_sha "$PROMOTE")" "$first") + $(hasnt "pr create") + $(has "pr edit 7") + $(res_has "outcome=updated") + $(res_has "pr_number=7") ))

run RECREATE_PR=true FAKE_OPEN_PR=7 FAKE_AFTER_CREATE_PR=8 RESULT_FILE="$TMP/result.env"
check "recreate: closes existing PR without deleting branch and opens a new PR (never auto-merged)" $(( code + $(has "pr close 7 --repo o/r") + $(hasnt "--delete-branch") + $(has "pr create") + $(hasnt "pr merge") + $(res_has "outcome=recreated") + $(res_has "closed_pr=7") + $(res_has "pr_number=8") ))

run RECREATE_PR=true FAKE_AFTER_CREATE_PR=12 RESULT_FILE="$TMP/result.env"
check "recreate without open PR: creates PR without closing" $(( code + $(hasnt "pr close") + $(has "pr create") + $(res_has "outcome=created") + $(res_has "pr_number=12") ))

run RECREATE_PR=true DRY_RUN=true FAKE_OPEN_PR=7
check "recreate dry run: no push, no gh write" $(( code + $(hasnt "pr close") + $(hasnt "pr create") + $(outhas "close PR #7") + $(outhas "create PR") ))

run FAKE_OPEN_PR=7 BOT_SLUG=custom-bot
check "rerun: custom BOT_SLUG is reflected in PR body hints" $(( code + $(has "\`@custom-bot\`") + $(has "\`@custom-bot recreate\`") ))

run FAKE_OPEN_PR=7 FAKE_OPEN_ISSUE=9
check "resolved: open conflict issue is closed" $(( code + $(has "issue close 9") ))

setup
on_staging a.txt one "feat: one (#301)"
run DRY_RUN=true
check "dry run: no push, no gh write" $(( code + $(eq "$(remote_sha "$PROMOTE")" "") + $(hasnt "pr create") + $(hasnt "issue create") ))

[[ "$failures" -eq 0 ]] && echo "all passed" || { echo "$failures failed"; exit 1; }
