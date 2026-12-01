#!/usr/bin/env bash
# Opens (or refreshes) ONE rolling PR that promotes the staging deploy branch to production:
#   deploy/msi-cubi-staging  ->  deploy/msi-cubi-intel   (via $PROMOTE_BRANCH)
# It never merges the PR: merging is a human decision, and the push to the production branch is then
# gated again by the prod-deploy environment approval.
#
# Why a release branch instead of a PR straight from staging: earlier promotions were squashed, so the
# two branches have diverged and a direct merge conflicts in dozens of files. $PROMOTE_BRANCH is rebuilt
# on every run as: origin/<production> + a merge commit of the staging commit, conflicts resolved to the
# staging side (-X theirs). Because that can silently produce odd results, the PR body lists every file
# that still differs from staging so a reviewer can check them one by one.
#
# Guards (any of them stops the run with an issue labelled $CONFLICT_LABEL; nothing is pushed):
#   - a conflict that "staging wins" cannot settle (modify/delete)
#   - an existing migration that the result modifies or deletes (migrations only move forward; S-09.3)
#
# Only a staging commit that has actually been deployed is promoted: STAGING_SHA is the head of a successful
# staging-deploy run, so a commit pushed after that (still waiting for approval) is not carried along.
#
# Env: GH_TOKEN (GitHub App token: contents + pull-requests + issues write; not GITHUB_TOKEN), REPO (owner/name),
#      STAGING_BRANCH (deploy/msi-cubi-staging), INTEL_BRANCH (deploy/msi-cubi-intel), PROMOTE_BRANCH (auto/staging-into-intel),
#      STAGING_SHA (default: the head of STAGING_BRANCH; must be on that branch),
#      STAGING_DEPLOY_URL / STAGING_DEPLOYED_AT (shown in the PR body), DRY_RUN (true|false),
#      CONFLICT_LABEL (prod-promote-conflict), NOTIFY (login mentioned in the issue), BOT_NAME / BOT_EMAIL
# Run it from a full checkout (fetch-depth 0) whose credentials can push.
set -euo pipefail

: "${GH_TOKEN:?a GitHub App token is required; GITHUB_TOKEN would not trigger CI on the PR}" "${REPO:?}"
STAGING_BRANCH="${STAGING_BRANCH:-deploy/msi-cubi-staging}"
INTEL_BRANCH="${INTEL_BRANCH:-deploy/msi-cubi-intel}"
PROMOTE_BRANCH="${PROMOTE_BRANCH:-auto/staging-into-intel}"
DRY_RUN="${DRY_RUN:-false}"
CONFLICT_LABEL="${CONFLICT_LABEL:-prod-promote-conflict}"
NOTIFY="${NOTIFY:-Ray05202006}"
BOT_NAME="${BOT_NAME:-github-actions[bot]}"
BOT_EMAIL="${BOT_EMAIL:-41898282+github-actions[bot]@users.noreply.github.com}"
STAGING_DEPLOY_URL="${STAGING_DEPLOY_URL:-}"
STAGING_DEPLOYED_AT="${STAGING_DEPLOYED_AT:-}"

MARKER="<!-- staging-promote -->"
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

git fetch --quiet origin "$STAGING_BRANCH" "$INTEL_BRANCH"
git fetch --quiet origin "$PROMOTE_BRANCH" 2>/dev/null || true # absent until the first run

staging_head=$(git rev-parse "origin/$STAGING_BRANCH")
intel_sha=$(git rev-parse "origin/$INTEL_BRANCH")
staging_sha="${STAGING_SHA:-$staging_head}"
if ! git cat-file -e "$staging_sha^{commit}" 2>/dev/null || ! git merge-base --is-ancestor "$staging_sha" "$staging_head"; then
  echo "::error::STAGING_SHA ($staging_sha) 不在 $STAGING_BRANCH 上，不能拿來發布。" >&2
  exit 1
fi

open_conflict_issue() { gh issue list --repo "$REPO" --label "$CONFLICT_LABEL" --state open --json number --jq '.[0].number // empty'; }

close_conflict_issue() { # reason
  local issue
  issue=$(open_conflict_issue)
  [[ -n "$issue" ]] || return 0
  write "close issue #$issue" gh issue close "$issue" --repo "$REPO" --comment "$1"
}

if git merge-base --is-ancestor "$staging_sha" "$intel_sha"; then
  echo "正式環境已含 staging ${staging_sha:0:7}，不需要發布。"
  close_conflict_issue "正式環境已含這個 staging 版本，不需要處理。"
  exit 0
fi
if git diff --quiet "$intel_sha" "$staging_sha"; then
  echo "正式環境與 staging ${staging_sha:0:7} 的檔案內容相同（只是歷史不同），不需要發布。"
  close_conflict_issue "檔案內容已相同，不需要處理。"
  exit 0
fi

# refuse <headline> <details-file>: stop without pushing, and tell a human through an issue.
refuse() {
  local headline="$1" details="$2"
  echo "::warning::$headline"
  {
    echo "@$NOTIFY 自動產生「staging → 正式」的發布 PR 時停下來了：$headline"
    echo
    echo "staging：\`${staging_sha:0:7}\`；正式：\`${intel_sha:0:7}\`。沒有推送任何分支，也沒有開 PR。"
    echo
    cat "$details"
    echo
    echo "處理：人工以 \`$INTEL_BRANCH\` 為基底合入 \`$STAGING_BRANCH\` 並解決後開 \`chore(release)\` PR（merge commit，不要 squash）。問題消失後下次執行會自動關閉這個 issue。"
  } >"$WORK/issue.md"
  write "ensure label $CONFLICT_LABEL" gh label create "$CONFLICT_LABEL" --repo "$REPO" --color B60205 --description "staging 發布到正式時需要人工處理" --force
  local issue
  issue=$(open_conflict_issue)
  if [[ -n "$issue" ]]; then
    write "comment on issue #$issue" gh issue comment "$issue" --repo "$REPO" --body-file "$WORK/issue.md"
  else
    write "open issue" gh issue create --repo "$REPO" --label "$CONFLICT_LABEL" --title "staging 發布到正式需要人工處理" --body-file "$WORK/issue.md"
  fi
  exit 0
}

git switch -q -C "$PROMOTE_BRANCH" "$intel_sha"
subject="chore(release): 正式環境更新到 staging 版本（到 ${staging_sha:0:7}）"
if ! git -c user.name="$BOT_NAME" -c user.email="$BOT_EMAIL" merge --no-ff --no-edit -X theirs -m "$subject" "$staging_sha" >"$WORK/merge.log" 2>&1; then
  mapfile -t unresolved < <(git diff --name-only --diff-filter=U)
  if (( ${#unresolved[@]} == 0 )); then
    cat "$WORK/merge.log" >&2
    echo "::error::合併 staging 失敗，但不是內容衝突（見上方輸出）。" >&2
    exit 1
  fi
  git merge --abort
  {
    echo "以 staging 為準也解不了的衝突（一邊改、一邊刪）："
    printf -- '- `%s`\n' "${unresolved[@]}"
  } >"$WORK/details.md"
  refuse "有以 staging 為準也解不了的衝突：${unresolved[*]}" "$WORK/details.md"
fi

# Migrations only move forward: the result may add files, never modify or delete one production already has.
bad_migrations=$(git diff --name-status --no-renames "$intel_sha" HEAD -- backend/migrations | grep -v '^A' || true)
if [[ -n "$bad_migrations" ]]; then
  {
    echo "結果會修改或刪除正式環境已有的 migration（M＝修改，D＝刪除）："
    echo '```'
    echo "$bad_migrations"
    echo '```'
  } >"$WORK/details.md"
  refuse "會修改或刪除已存在的 migration（migration 只往前，S-09.3）" "$WORK/details.md"
fi

added_migrations=$(git diff --name-only --diff-filter=A --no-renames "$intel_sha" HEAD -- backend/migrations)
migration_count=0
[[ -z "$added_migrations" ]] || migration_count=$(wc -l <<<"$added_migrations")
differing=$(git diff --name-only "$staging_sha" HEAD)
commit_count=$(git rev-list --no-merges --count "$intel_sha..$staging_sha")
title="chore(release): 正式環境更新到 staging 版本（$commit_count 個提交、$migration_count 個 migration）"

{
  echo "$MARKER"
  echo "把 \`$STAGING_BRANCH\` 更新到正式環境。**合併（push 到 \`$INTEL_BRANCH\`）會觸發「Production deploy (msi_cubi)」，並等待 \`prod-deploy\` environment 的人工核准。**"
  echo
  echo "**請用 merge commit 合併，不要 squash**，否則 staging 的歷史又不是正式的祖先，下次會再分叉。這個 PR 由機器人維護，每次 staging 部署成功後會更新；它不會自動合併。"
  echo
  echo "### 這次發布的 staging 版本"
  echo "- commit：\`$staging_sha\`"
  [[ -z "$STAGING_DEPLOYED_AT" ]] || echo "- staging 部署成功於：$STAGING_DEPLOYED_AT"
  [[ -z "$STAGING_DEPLOY_URL" ]] || echo "- staging 部署記錄：$STAGING_DEPLOY_URL"
  echo "- 只發布已部署成功的 staging commit；之後才推到 staging 的提交不在這個 PR 裡。"
  echo
  echo "### Migration（$migration_count 個新增）"
  if (( migration_count > 0 )); then
    echo "Migration 只往前；部署前會先 \`pg_dump\` 備份，備份失敗就中止。"
    printf -- '- `%s`\n' $added_migrations
  else
    echo "無新增 migration。"
  fi
  echo
  echo "### 與 staging 不同的檔案"
  if [[ -z "$differing" ]]; then
    echo "無：合併結果與 staging 的檔案完全相同。"
  else
    echo "合併時衝突一律取 staging；下列檔案合併結果仍與 staging 不同（正式環境專屬的內容，或自動合併的結果）。**請逐一確認**，自動合併偶爾會產生重複的段落。"
    printf '%s\n' "$differing" | head -n 50 | sed 's/.*/- `&`/'
    total=$(wc -l <<<"$differing")
    (( total <= 50 )) || echo "- …另有 $((total - 50)) 個檔案"
  fi
  echo
  echo "### 帶進正式的提交（$commit_count 個，不含 merge commit）"
  git log --no-merges --format='- %s' -n 80 "$intel_sha..$staging_sha"
  (( commit_count <= 80 )) || echo "- …另有 $((commit_count - 80)) 個提交"
} >"$WORK/body.md"

# Push only when the result differs from what the remote branch already holds (a merge commit's hash changes
# on every run, so compare the tree and both parents instead).
remote_ref="refs/remotes/origin/$PROMOTE_BRANCH"
if git rev-parse -q --verify "$remote_ref" >/dev/null &&
  [[ "$(git rev-parse "$remote_ref^{tree}")" == "$(git rev-parse HEAD^{tree})" ]] &&
  [[ "$(git rev-parse "$remote_ref^1" 2>/dev/null || true)" == "$intel_sha" ]] &&
  [[ "$(git rev-parse "$remote_ref^2" 2>/dev/null || true)" == "$staging_sha" ]]; then
  echo "$PROMOTE_BRANCH 內容沒變，不重推。"
else
  write "push $PROMOTE_BRANCH" git push --force-with-lease origin "$PROMOTE_BRANCH"
fi

pr=$(gh pr list --repo "$REPO" --head "$PROMOTE_BRANCH" --base "$INTEL_BRANCH" --state open --json number --jq '.[0].number // empty')
if [[ -z "$pr" ]]; then
  write "create PR" gh pr create --repo "$REPO" --base "$INTEL_BRANCH" --head "$PROMOTE_BRANCH" --title "$title" --body-file "$WORK/body.md"
else
  write "update PR #$pr" gh pr edit "$pr" --repo "$REPO" --title "$title" --body-file "$WORK/body.md"
fi

close_conflict_issue "發布 PR 已成功產生，不需要處理。"
