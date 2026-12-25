#!/usr/bin/env bash
# 夜間檢查沒過時，開啟或更新同標題的 issue，避免只在 Actions 頁標紅而沒有人看到。
# 用法：report-nightly.sh <標題> <內容檔>（內容檔不存在代表檢查沒有跑完）
# 需要 GH_TOKEN（issues: write）、GH_REPO、RUN_URL、GITHUB_SHA。
set -euo pipefail

export TITLE=$1
findings=$2
body=$(mktemp)
{
  if [ -s "$findings" ]; then
    cat "$findings"
  else
    echo "檢查沒有跑完，沒有結果可看；原因見下面的執行紀錄。"
  fi
  echo
  echo "最近一次：$RUN_URL（commit $GITHUB_SHA）。處理方式見 docs/ops/verification.md，處理完請關閉這個 issue。"
} > "$body"

number=$(gh issue list --state open --label security --limit 200 --json number,title \
  --jq 'map(select(.title == env.TITLE)) | .[0].number // empty')
if [ -n "$number" ]; then
  gh issue edit "$number" --body-file "$body"
else
  gh issue create --title "$TITLE" --label security --body-file "$body"
fi
