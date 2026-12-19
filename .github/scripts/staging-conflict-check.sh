#!/usr/bin/env bash
# Advisory check for PRs into main: would this PR add a conflict to the next main -> staging sync?
# It trial-merges the PR's merge result (main + PR) into the staging branch with `git merge-tree`, which writes
# nothing to the work tree or refs, and compares with main alone so conflicts that already exist are not blamed
# on the PR. It never fails the job: staging carries its own feature stack, so some conflicts are expected.
#
# Env: CANDIDATE (commit to check, default HEAD; for pull_request events this is the PR's merge commit, whose
#        first parent is the base branch), BASE (default CANDIDATE^1),
#      STAGING_REF (default origin/deploy/msi-cubi-staging), SUMMARY_FILE (optional, e.g. $GITHUB_STEP_SUMMARY).
# Needs git >= 2.38 and enough history for merge bases (fetch-depth 0).
set -euo pipefail

CANDIDATE="${CANDIDATE:-HEAD}"
BASE="${BASE:-$CANDIDATE^1}"
STAGING_REF="${STAGING_REF:-origin/deploy/msi-cubi-staging}"
SUMMARY_FILE="${SUMMARY_FILE:-}"

summary() {
  [[ -n "$SUMMARY_FILE" ]] || return 0
  printf '%s\n' "$@" >>"$SUMMARY_FILE"
}

# Prints the files that conflict when merging $1 into staging; returns 2 if git could not run the merge.
conflicts_with_staging() {
  local out status=0
  out=$(git merge-tree --write-tree --name-only --no-messages "$STAGING_REF" "$1" 2>&1) || status=$?
  case "$status" in
    0) ;;
    1) sed 1d <<<"$out" | sort -u ;;
    *) printf '%s\n' "$out" >&2; return 2 ;;
  esac
}

if ! git rev-parse -q --verify "$STAGING_REF^{commit}" >/dev/null; then
  echo "::notice::找不到 $STAGING_REF，略過與 staging 的衝突檢查。"
  exit 0
fi

if ! candidate_conflicts=$(conflicts_with_staging "$CANDIDATE") || ! base_conflicts=$(conflicts_with_staging "$BASE"); then
  echo "::warning::無法試合併到 $STAGING_REF（見上方輸出），這次沒有檢查衝突。"
  exit 0
fi

new_conflicts=$(comm -23 <(printf '%s\n' "$candidate_conflicts" | sed '/^$/d') <(printf '%s\n' "$base_conflicts" | sed '/^$/d'))
existing_conflicts=$(sed '/^$/d' <<<"$base_conflicts")

summary "### 與 staging 的同步衝突（提醒，不擋合併）"
if [[ -z "$new_conflicts" ]]; then
  echo "這個 PR 不會讓 main 同步到 ${STAGING_REF#origin/} 多出衝突。"
  summary "這個 PR 不會讓下一次 main → \`${STAGING_REF#origin/}\` 的同步多出衝突。"
else
  while IFS= read -r file; do
    echo "::warning file=$file::合併這個 PR 後，main 同步到 ${STAGING_REF#origin/} 時這個檔案會衝突。"
  done <<<"$new_conflicts"
  summary "合併這個 PR 後，下一次 main → \`${STAGING_REF#origin/}\` 的同步會在這些檔案衝突，要有人開 \`chore(merge)\` PR 手動解：" ""
  while IFS= read -r file; do summary "- \`$file\`"; done <<<"$new_conflicts"
  summary "" "能避開的話，先看 staging 在這些檔案改了什麼（\`git diff origin/main...$STAGING_REF -- <檔案>\`），把改動放在不重疊的位置或獨立的檔案。"
fi
if [[ -n "$existing_conflicts" ]]; then
  echo "::notice::main 本身同步到 ${STAGING_REF#origin/} 就已經有衝突（與這個 PR 無關）：$(paste -sd ' ' <<<"$existing_conflicts")"
  summary "" "main 本身目前同步就會衝突的檔案（與這個 PR 無關）：" ""
  while IFS= read -r file; do summary "- \`$file\`"; done <<<"$existing_conflicts"
fi
