#!/usr/bin/env bash
# 部署 staging 前，只留最新 commit 的執行等人核准。
# 主機只接受分支目前的 head，核准較舊的執行必定失敗；而且它會占住 concurrency，擋住後面的新版本。
#   - 這次執行的 commit 已不是 head：取消自己（結果是 cancelled，不會被 staging-promote 當成部署成功）
#   - 還是 head：取消較舊、還在等核准的執行；已經開始部署的不動
# 需要的環境變數：GH_TOKEN、REPO、BRANCH、SHA、RUN_ID、RUN_NUMBER
set -euo pipefail

cancel() { gh api --silent -X POST "repos/$REPO/actions/runs/$1/cancel"; }

head=$(gh api "repos/$REPO/git/ref/heads/$BRANCH" --jq .object.sha)
if [[ "$head" != "$SHA" ]]; then
  echo "::notice::$SHA 不是 $BRANCH 目前的 head（$head），取消這次部署"
  cancel "$RUN_ID"
  sleep "${CANCEL_WAIT_SECONDS:-120}"
  echo "::error::取消沒有生效，停在這裡，不進入部署"
  exit 1
fi

waiting=$(gh api "repos/$REPO/actions/workflows/staging-deploy.yml/runs?status=waiting&per_page=100" \
  --jq ".workflow_runs[] | select(.run_number < $RUN_NUMBER) | .id")
for id in $waiting; do
  # 列出之後可能剛好被核准：取消前再確認一次
  if [[ "$(gh api "repos/$REPO/actions/runs/$id" --jq .status)" != waiting ]]; then
    echo "執行 $id 已不在等核准，不取消"
  elif cancel "$id"; then
    echo "已取消等待核准的舊執行 $id"
  else
    echo "::warning::無法取消舊執行 $id；它被核准後會失敗，之後才輪到這次部署"
  fi
done
