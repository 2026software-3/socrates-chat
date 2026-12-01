#!/usr/bin/env bash
# Tests staging-promote.sh with real git repos (a local bare "origin") and a fake `gh`.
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

# Fake gh: records every call (and the content of --body-file) in $FAKE_DIR/calls.
#   FAKE_OPEN_PR=n     an open promotion PR #n exists
#   FAKE_OPEN_ISSUE=n  an open conflict issue #n exists
cat >"$TMP/bin/gh" <<'FAKE'
#!/usr/bin/env bash
echo "$*" >>"$FAKE_DIR/calls"
prev=""
for arg in "$@"; do
  [[ "$prev" == --body-file ]] && cat "$arg" >>"$FAKE_DIR/calls"
  prev="$arg"
done
case "$*" in
  "pr list "*) echo "${FAKE_OPEN_PR:-}" ;;
  "issue list "*) echo "${FAKE_OPEN_ISSUE:-}" ;;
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
remove() { # dir file message
  git -C "$1" rm -q "$2"
  git -C "$1" commit -q -m "$3"
}

# Fresh world: origin with intel and staging at the same commit (a migration and an app file), seed clone on intel.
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
on_staging() { # runs a commit on staging: file content message
  git -C "$TMP/seed" switch -q -C staging-work "origin/$STAGING"
  commit "$TMP/seed" "$1" "$2" "$3"
  git -C "$TMP/seed" push -q origin "staging-work:refs/heads/$STAGING"
}
on_intel() { # file content message
  git -C "$TMP/seed" switch -q -C intel-work "origin/$INTEL"
  commit "$TMP/seed" "$1" "$2" "$3"
  git -C "$TMP/seed" push -q origin "intel-work:refs/heads/$INTEL"
}
staging_rm() { # file message
  git -C "$TMP/seed" switch -q -C staging-work "origin/$STAGING"
  remove "$TMP/seed" "$1" "$2"
  git -C "$TMP/seed" push -q origin "staging-work:refs/heads/$STAGING"
}
remote_sha() { git -C "$TMP/origin.git" rev-parse -q --verify "refs/heads/$1" 2>/dev/null || true; }
remote_file() { git -C "$TMP/origin.git" show "$1:$2" 2>/dev/null || true; }

out="" code=0 calls=""
run() { # env...: runs the script in a fresh clone of origin, like actions/checkout does
  rm -rf "$TMP/runner" "$TMP/calls"
  git clone -q "$TMP/origin.git" "$TMP/runner" 2>/dev/null
  out=$(cd "$TMP/runner" && env PATH="$TMP/bin:$PATH" FAKE_DIR="$TMP" GH_TOKEN=x REPO=o/r NOTIFY=alice "$@" "$HERE/staging-promote.sh" 2>&1)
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
has() { [[ "$calls" == *"$1"* ]]; echo $?; }
hasnt() { [[ "$calls" != *"$1"* ]]; echo $?; }
outhas() { [[ "$out" == *"$1"* ]]; echo $?; }
eq() { [[ "$1" == "$2" ]]; echo $?; }

# 1. production already contains staging
setup
run
check "up to date: nothing pushed, no PR" $(( code + $(hasnt "pr create") + $(outhas "已含") + $(eq "$(remote_sha "$PROMOTE")" "") ))

# 2. clean promotion: a new commit and a new migration on staging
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
check "clean: promotion is never auto-merged" $(( $(hasnt "pr merge") + $(hasnt "--auto") ))

# 3. diverged history (an earlier squash): the same file changed on both sides, plus a production-only file
setup
on_intel app.txt "from intel" "fix(deploy): intel edit"
on_intel intel-only.txt "prod only" "ci(deploy): production only file"
on_staging app.txt "from staging" "feat: staging edit"
run
p=$(remote_sha "$PROMOTE")
check "diverged: a conflicting file takes the staging version" $(( code + $(eq "$(remote_file "$p" app.txt)" "from staging") ))
check "diverged: a production-only file survives and is listed as differing from staging" $(( $(eq "$(remote_file "$p" intel-only.txt)" "prod only") + $(has "intel-only.txt") + $(has "與 staging 不同的檔案") ))

# 4. different history, identical content
setup
on_staging a.txt same "feat: add a"
on_intel a.txt same "feat: add a (squashed copy)"
run
check "same content: no PR, says there is nothing to deploy" $(( code + $(hasnt "pr create") + $(outhas "內容相同") ))

# 5. a migration that production already has is changed on staging
setup
on_staging backend/migrations/001_a.sql "create table a_changed();" "fix: edit an old migration"
run
check "modified migration: refused, nothing pushed, conflict issue names the file" $(( code + $(eq "$(remote_sha "$PROMOTE")" "") + $(hasnt "pr create") + $(has "issue create") + $(has "--label prod-promote-conflict") + $(has "backend/migrations/001_a.sql") + $(has "@alice") ))

# 6. ... or deleted
setup
staging_rm backend/migrations/001_a.sql "fix: delete an old migration"
run
check "deleted migration: refused as well" $(( code + $(eq "$(remote_sha "$PROMOTE")" "") + $(hasnt "pr create") + $(has "issue create") ))

# 7. modify/delete conflict that the staging-wins strategy cannot settle
setup
on_staging f.txt one "feat: add f"
git -C "$TMP/seed" switch -q -C intel-work "origin/$INTEL"
git -C "$TMP/seed" merge -q --no-edit "origin/$STAGING"
git -C "$TMP/seed" push -q origin "intel-work:refs/heads/$INTEL"
on_intel f.txt two "fix: intel edits f"
staging_rm f.txt "feat: staging removes f"
run
check "modify/delete conflict: refused with an issue, nothing pushed" $(( code + $(eq "$(remote_sha "$PROMOTE")" "") + $(hasnt "pr create") + $(has "issue create") + $(has "f.txt") ))
run FAKE_OPEN_ISSUE=9
check "conflict: an existing issue gets a comment, not a duplicate" $(( code + $(hasnt "issue create") + $(has "issue comment 9") ))

# 8. only the deployed staging commit is promoted
setup
on_staging a.txt one "feat: deployed one"
deployed=$(remote_sha "$STAGING")
on_staging b.txt two "feat: not deployed yet"
run STAGING_SHA="$deployed"
p=$(remote_sha "$PROMOTE")
check "pinned sha: promotes exactly the deployed commit" $(( code + $(eq "$(git -C "$TMP/origin.git" rev-parse "$p^2")" "$deployed") + $(has "feat: deployed one") + $(hasnt "feat: not deployed yet") + $(eq "$(remote_file "$p" b.txt)" "") ))

# 9. a sha that is not on the staging branch is rejected
setup
git -C "$TMP/seed" switch -q -C stray "origin/$STAGING"
commit "$TMP/seed" stray.txt x "feat: stray"
stray=$(git -C "$TMP/seed" rev-parse HEAD)
git -C "$TMP/seed" push -q origin "stray:refs/heads/some-other-branch"
run STAGING_SHA="$stray"
check "sha outside staging: fails loudly" $(( $([[ "$code" -ne 0 ]]; echo $?) + $(hasnt "pr create") + $(eq "$(remote_sha "$PROMOTE")" "") ))

# 10. rerun with nothing new: branch untouched, PR body refreshed
setup
on_staging a.txt one "feat: one (#101)"
run
first=$(remote_sha "$PROMOTE")
run FAKE_OPEN_PR=7
check "rerun: branch not rewritten, PR edited instead of created" $(( code + $(eq "$(remote_sha "$PROMOTE")" "$first") + $(hasnt "pr create") + $(has "pr edit 7") ))

# 11. an open conflict issue is closed once the promotion works
run FAKE_OPEN_PR=7 FAKE_OPEN_ISSUE=9
check "resolved: open conflict issue is closed" $(( code + $(has "issue close 9") ))

# 12. dry run writes nothing
setup
on_staging a.txt one "feat: one (#301)"
run DRY_RUN=true
check "dry run: no push, no gh write" $(( code + $(eq "$(remote_sha "$PROMOTE")" "") + $(hasnt "pr create") + $(hasnt "issue create") ))

[[ "$failures" -eq 0 ]] && echo "all passed" || { echo "$failures failed"; exit 1; }
