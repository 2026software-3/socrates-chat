#!/usr/bin/env bash
# 讓 deploy/msi-cubi-intel（正式環境）只能經 PR 以 merge commit 更新，org admin 仍可 bypass。
#
# 為什麼：ruleset「Protect deploy/msi-cubi-intel」目前只擋刪除與 non-fast-forward，沒有要求走 PR。
# staging-sync／staging-promote 用的 GitHub App 有 Contents 寫入權，理論上能直接推這條分支，
# 而推送會觸發正式部署（雖然還要 prod-deploy environment 核准）。加上「必須經 PR」後，App 只能推 auto/* 分支。
# 也順便擋掉 squash：發布 PR 一定要用 merge commit，否則 staging 與正式的歷史又會分叉（見 docs/prod-promote.md）。
#
# 用法：scripts/protect-prod-branch.sh        （需要 repo admin；會先顯示變更、備份原 ruleset、再問你）
set -euo pipefail

command -v gh >/dev/null 2>&1 || { echo "找不到 gh" >&2; exit 1; }
command -v jq >/dev/null 2>&1 || { echo "找不到 jq" >&2; exit 1; }
REPO=$(gh repo view --json nameWithOwner --jq .nameWithOwner)
NAME="Protect deploy/msi-cubi-intel"

RID=$(gh api "repos/$REPO/rulesets" --jq ".[] | select(.name == \"$NAME\") | .id")
[[ -n "$RID" ]] || { echo "找不到 ruleset「$NAME」" >&2; exit 1; }

BACKUP="${TMPDIR:-/tmp}/intel-ruleset-backup-$(date +%Y%m%d%H%M%S).json"
gh api "repos/$REPO/rulesets/$RID" >"$BACKUP"

NEW=$(mktemp)
jq '{name, target, enforcement, conditions,
     bypass_actors: ((.bypass_actors // []) + [{"actor_id": null, "actor_type": "OrganizationAdmin", "bypass_mode": "always"}] | unique),
     rules: ((.rules | map(select(.type != "pull_request"))) + [{"type": "pull_request",
       "parameters": {"required_approving_review_count": 0, "dismiss_stale_reviews_on_push": false,
                      "require_code_owner_review": false, "require_last_push_approval": false,
                      "required_review_thread_resolution": false, "allowed_merge_methods": ["merge"]}}])}' \
  "$BACKUP" >"$NEW"

echo "ruleset「$NAME」（id $RID）目前的規則：$(jq -r '[.rules[].type] | join(", ")' "$BACKUP")"
echo "套用後的規則：$(jq -r '[.rules[].type] | join(", ")' "$NEW")"
echo "效果：一般成員與 GitHub App 不能直接 push 到 deploy/msi-cubi-intel，只能經 PR，且只能用 merge commit；org admin 可 bypass。"
echo "原 ruleset 已備份到：$BACKUP"
read -r -p "套用嗎？[y/N] " reply
[[ "$reply" =~ ^[Yy] ]] || { echo "已取消，沒有改任何東西。"; rm -f "$NEW"; exit 0; }

gh api -X PUT "repos/$REPO/rulesets/$RID" --input "$NEW" >/dev/null
rm -f "$NEW"
echo "✓ 已套用。要還原：把備份裡的 name、target、enforcement、conditions、bypass_actors、rules 欄位用 gh api -X PUT repos/$REPO/rulesets/$RID --input <檔案> 送回去。"
