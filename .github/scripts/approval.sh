#!/usr/bin/env bash
# 檢查 PR 的核准者資格，把結果寫成 head commit 上名為 `Reviewer approval` 的 commit status：
#   success：已由符合資格的人核准
#   pending：還在等核准（PR 上是黃燈，不算失敗）
#   error：檢查本身沒跑完；這時 script 也以非零結束
# 需要的環境變數：GH_TOKEN、TEAM_READ_TOKEN、ORG、REPO、PR、HEAD_SHA、RUN_URL、MAINTAINERS
# PR 可以是空的（由審查事件觸發時），這時依 HEAD_SHA 找開啟中的 PR。
set -euo pipefail

declare -A team_for_label=([ai]=ai [backend]=backend [database]=db [frontend]=frontend [security]=security)

if [[ -z "$PR" ]]; then
  PR=$(gh api "repos/$REPO/commits/$HEAD_SHA/pulls" \
    --jq "[.[] | select(.state == \"open\" and .head.sha == \"$HEAD_SHA\") | .number][0] // empty")
  if [[ -z "$PR" ]]; then
    echo "$HEAD_SHA 不是任何開啟中 PR 的 head，不檢查"
    exit 0
  fi
fi

report() { # <state> <說明>
  gh api --silent "repos/$REPO/statuses/$HEAD_SHA" \
    -f state="$1" -f context="Reviewer approval" -f description="$2" -f target_url="$RUN_URL"
  echo "$1：$2"
}

finished=false
finish() { # <state> <說明>
  report "$1" "$2"
  finished=true
  exit 0
}

# 先蓋掉上一次的結果：檢查中途出錯時，不能留下已失效的 success
report pending "正在檢查核准者"
trap '[[ "$finished" == true ]] || report error "核准檢查沒有跑完，請看執行紀錄"' EXIT

# 每位審查者最新的一次審查（不計留言）；推送新 commit 後，舊的核准由 ruleset 作廢
reviews=$(gh api --paginate "repos/$REPO/pulls/$PR/reviews" \
  --jq '.[] | select(.state != "COMMENTED") | "\(.user.login) \(.state)"')
approvers=$(awk 'NF { state[$1] = $2 } END { for (u in state) if (state[u] == "APPROVED") print u }' <<<"$reviews" | sort)

if [[ -z "$approvers" ]]; then
  finish pending "等待核准：需要一位維護者，或 PR label 對應 team 的成員"
fi

for user in $approvers; do
  if [[ " $MAINTAINERS " == *" $user "* ]]; then
    finish success "已由維護者 $user 核准"
  fi
done

labels=$(gh api --paginate "repos/$REPO/issues/$PR/labels" --jq '.[].name')
teams=()
while IFS= read -r label; do
  if [[ -n "$label" && -n "${team_for_label[$label]:-}" ]]; then
    teams+=("${team_for_label[$label]}")
  fi
done <<<"$labels"

if [[ ${#teams[@]} -eq 0 ]]; then
  finish pending "等待維護者核准：PR 沒有對應 team 的 label"
fi

if [[ -z "$TEAM_READ_TOKEN" ]]; then
  echo "::error::未設定 secret TEAM_READ_TOKEN，無法查詢 team 成員。"
  exit 1
fi

for team in "${teams[@]}"; do
  for user in $approvers; do
    if out=$(GH_TOKEN=$TEAM_READ_TOKEN gh api "orgs/$ORG/teams/$team/memberships/$user" --jq .state 2>&1); then
      if [[ "$out" == "active" ]]; then
        finish success "已由 team $team 的成員 $user 核准"
      fi
    elif ! grep -q 'HTTP 404' <<<"$out"; then
      echo "::error::查詢 team $team 成員失敗：$out"
      exit 1
    fi
  done
done

finish pending "等待核准：目前的核准者不是維護者，也不在 label 對應的 team"
