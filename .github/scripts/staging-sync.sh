#!/usr/bin/env bash
# Opens (or refreshes) a PR that merges main into the staging deploy branch, and keeps it moving:
#   1. Rebuilds $SYNC_BRANCH as: origin/$STAGING_BRANCH + a merge commit of origin/$MAIN_BRANCH.
#   2. Clean merge  -> pushes $SYNC_BRANCH (only when its content changed), creates or edits the PR,
#                      optionally turns on auto-merge, and closes an open conflict issue.
#   3. Conflict     -> pushes nothing, opens (or comments on) an issue labelled $CONFLICT_LABEL that names the files.
#      The conflict is expected, not a failure of this script, so it still exits 0.
# Merging the PR is what updates staging; the push to $STAGING_BRANCH then triggers staging-deploy.yml
# (which waits for its environment approval). The PR must be merged with a merge commit, never squashed,
# otherwise main stays "not merged" and the next run would try the same commits again.
# $SYNC_BRANCH is owned by this script and rebuilt every run, so it is updated with --force-with-lease.
#
# Env: GH_TOKEN (GitHub App token: contents + pull-requests + issues write; it must not be GITHUB_TOKEN,
#        whose pushes and PRs do not trigger CI), REPO (owner/name),
#      MAIN_BRANCH (main), STAGING_BRANCH (deploy/msi-cubi-staging), SYNC_BRANCH (auto/main-into-staging),
#      AUTO_MERGE (true|false, default false), DRY_RUN (true|false, default false),
#      CONFLICT_LABEL (deploy-conflict), NOTIFY (GitHub login mentioned in the conflict issue),
#      BOT_NAME / BOT_EMAIL (author of the merge commit)
# Run it from a full checkout (fetch-depth 0) whose credentials can push.
set -euo pipefail

: "${GH_TOKEN:?a GitHub App token is required; GITHUB_TOKEN would not trigger CI on the PR}" "${REPO:?}"
MAIN_BRANCH="${MAIN_BRANCH:-main}"
STAGING_BRANCH="${STAGING_BRANCH:-deploy/msi-cubi-staging}"
SYNC_BRANCH="${SYNC_BRANCH:-auto/main-into-staging}"
AUTO_MERGE="${AUTO_MERGE:-false}"
DRY_RUN="${DRY_RUN:-false}"
CONFLICT_LABEL="${CONFLICT_LABEL:-deploy-conflict}"
NOTIFY="${NOTIFY:-Ray05202006}"
BOT_NAME="${BOT_NAME:-github-actions[bot]}"
BOT_EMAIL="${BOT_EMAIL:-41898282+github-actions[bot]@users.noreply.github.com}"

MARKER="<!-- staging-sync -->"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

# write <description> <command...>: runs a command that changes GitHub or the remote, unless DRY_RUN.
write() {
  local what="$1"
  shift
  if [[ "$DRY_RUN" == true ]]; then
    echo "[dry run] $what"
  else
    "$@"
  fi
}

git fetch --quiet origin "$MAIN_BRANCH" "$STAGING_BRANCH"
git fetch --quiet origin "$SYNC_BRANCH" 2>/dev/null || true # absent until the first run

main_sha=$(git rev-parse "origin/$MAIN_BRANCH")
staging_sha=$(git rev-parse "origin/$STAGING_BRANCH")

open_conflict_issue() { gh issue list --repo "$REPO" --label "$CONFLICT_LABEL" --state open --json number --jq '.[0].number // empty'; }

close_conflict_issue() { # reason
  local issue
  issue=$(open_conflict_issue)
  [[ -n "$issue" ]] || return 0
  write "close conflict issue #$issue" gh issue close "$issue" --repo "$REPO" --comment "$1"
}

if git merge-base --is-ancestor "$main_sha" "$staging_sha"; then
  echo "staging 已是最新（已含 origin/$MAIN_BRANCH ${main_sha:0:7}），不需要同步。"
  close_conflict_issue "main 已合進 $STAGING_BRANCH，衝突已解決。"
  exit 0
fi

# Name the merge after the newest PR number in main's history so the title reads like the manual ones.
latest_pr=$(git log -n 30 --format=%s "$main_sha" | grep -oE '#[0-9]+' | head -n 1 || true)
title="chore(merge): 合併 origin/$MAIN_BRANCH（到 ${latest_pr:-${main_sha:0:7}}）到 $STAGING_BRANCH"

git switch -q -C "$SYNC_BRANCH" "$staging_sha"
if ! git -c user.name="$BOT_NAME" -c user.email="$BOT_EMAIL" merge --no-ff --no-edit -m "$title" "$main_sha" >"$WORK/merge.log" 2>&1; then
  mapfile -t conflicts < <(git diff --name-only --diff-filter=U)
  if (( ${#conflicts[@]} == 0 )); then
    cat "$WORK/merge.log" >&2
    echo "::error::合併 origin/$MAIN_BRANCH 失敗，但不是內容衝突（見上方輸出）。" >&2
    exit 1
  fi
  git merge --abort
  echo "::warning::main 合進 $STAGING_BRANCH 有衝突：${conflicts[*]}"
  {
    echo "@$NOTIFY 每晚同步 \`$MAIN_BRANCH\`（\`${main_sha:0:7}\`）到 \`$STAGING_BRANCH\`（\`${staging_sha:0:7}\`）時有衝突，自動同步已暫停，需要人工合併。"
    echo
    echo "衝突檔案："
    printf -- '- `%s`\n' "${conflicts[@]}"
    echo
    echo "處理：從 \`$STAGING_BRANCH\` 開分支、合入 \`origin/$MAIN_BRANCH\` 並解衝突，再以 \`chore(merge)\` PR 合進 \`$STAGING_BRANCH\`（用 merge commit，不要 squash）。合入後下次同步會自動關閉這個 issue。"
  } >"$WORK/conflict.md"
  write "ensure label $CONFLICT_LABEL" gh label create "$CONFLICT_LABEL" --repo "$REPO" --color B60205 --description "main 與 staging 自動同步時有衝突" --force
  issue=$(open_conflict_issue)
  if [[ -n "$issue" ]]; then
    write "comment on conflict issue #$issue" gh issue comment "$issue" --repo "$REPO" --body-file "$WORK/conflict.md"
  else
    write "open conflict issue" gh issue create --repo "$REPO" --label "$CONFLICT_LABEL" \
      --title "main 與 $STAGING_BRANCH 自動同步有衝突" --body-file "$WORK/conflict.md"
  fi
  exit 0
fi

# What this PR brings into staging: main's commits (merges excluded) and any migration files.
{
  echo "$MARKER"
  echo "每晚自動同步：把 \`$MAIN_BRANCH\` 合進 \`$STAGING_BRANCH\`。**請用 merge commit 合併，不要 squash。** 合併後會觸發 staging 部署（需在 \`staging-deploy\` environment 核准）。"
  echo
  echo "### 帶進 staging 的提交"
  git log --no-merges --format='- %s' -n 100 "$staging_sha..$main_sha"
  echo
  echo "### Migration"
  migrations=$(git diff --name-only "$staging_sha" HEAD -- backend/migrations)
  if [[ -n "$migrations" ]]; then
    echo "Migration 只往前；上 staging 就要顧到之後上正式環境。"
    printf -- '- `%s`\n' $migrations
  else
    echo "無新增 migration。"
  fi
} >"$WORK/body.md"

# Push only when the result differs from what the remote branch already holds (a merge commit's hash
# changes on every run, so compare the tree and the staging parent instead).
remote_ref="refs/remotes/origin/$SYNC_BRANCH"
if git rev-parse -q --verify "$remote_ref" >/dev/null &&
  [[ "$(git rev-parse "$remote_ref^{tree}")" == "$(git rev-parse HEAD^{tree})" ]] &&
  [[ "$(git rev-parse "$remote_ref^1" 2>/dev/null || true)" == "$staging_sha" ]]; then
  echo "$SYNC_BRANCH 內容沒變，不重推。"
else
  write "push $SYNC_BRANCH" git push --force-with-lease origin "$SYNC_BRANCH"
fi

pr=$(gh pr list --repo "$REPO" --head "$SYNC_BRANCH" --base "$STAGING_BRANCH" --state open --json number --jq '.[0].number // empty')
if [[ -z "$pr" ]]; then
  write "create PR" gh pr create --repo "$REPO" --base "$STAGING_BRANCH" --head "$SYNC_BRANCH" --title "$title" --body-file "$WORK/body.md"
  [[ "$DRY_RUN" == true ]] || pr=$(gh pr list --repo "$REPO" --head "$SYNC_BRANCH" --base "$STAGING_BRANCH" --state open --json number --jq '.[0].number // empty')
else
  write "update PR #$pr" gh pr edit "$pr" --repo "$REPO" --title "$title" --body-file "$WORK/body.md"
fi

if [[ "$AUTO_MERGE" == true ]]; then
  if [[ -z "$pr" ]]; then
    echo "::warning::DRY_RUN 或查不到 PR，略過 auto-merge。"
  elif ! write "enable auto-merge on #$pr" gh pr merge "$pr" --repo "$REPO" --auto --merge; then
    echo "::warning::PR #$pr 無法開啟 auto-merge（repo 未允許 auto-merge，或 $STAGING_BRANCH 沒有 required checks）；請人工合併。"
  fi
fi

close_conflict_issue "同步已成功，衝突已解決（PR #${pr:-?}）。"
