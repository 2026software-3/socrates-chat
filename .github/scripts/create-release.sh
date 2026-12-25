#!/usr/bin/env bash
# Records a successful production deployment as a GitHub Release (tag vYYYY.MM.DD, then .2, .3 on the same day).
# Env: GH_TOKEN (GitHub App token: contents + workflows write), REPO (owner/name), DEPLOY_SHA (deployed commit),
#      DEPLOY_URL (workflow run, optional), IMAGE_REF (ghcr.io/...@sha256:..., optional), PROD_BRANCH, DRY_RUN (true|false),
#      LATEST (true|false: false when recording an older deployment afterwards),
#      TODAY (YYYY.MM.DD, for tests), RESULT_FILE (optional, receives tag=...)
# Run it from a full checkout (fetch-depth 0, with tags).
set -euo pipefail

: "${GH_TOKEN:?}" "${REPO:?}" "${DEPLOY_SHA:?}"
PROD_BRANCH="${PROD_BRANCH:-deploy/msi-cubi-intel}"
DEPLOY_URL="${DEPLOY_URL:-}"
IMAGE_REF="${IMAGE_REF:-}"
DRY_RUN="${DRY_RUN:-false}"
LATEST="${LATEST:-true}"
RESULT_FILE="${RESULT_FILE:-/dev/null}"
TODAY="${TODAY:-$(TZ=Asia/Taipei date +%Y.%m.%d)}"
VERSION_RE='^v[0-9]{4}\.[0-9]{2}\.[0-9]{2}(\.[0-9]+)?$'

notes=$(mktemp)
trap 'rm -f "$notes"' EXIT

git fetch --quiet --tags origin "$PROD_BRANCH"
if ! [[ "$DEPLOY_SHA" =~ ^[0-9a-f]{40}$ ]] || ! git merge-base --is-ancestor "$DEPLOY_SHA" "origin/$PROD_BRANCH" 2>/dev/null; then
  echo "::error::$DEPLOY_SHA 不在 $PROD_BRANCH 上，不建立 Release。" >&2
  exit 1
fi

# Re-running a deployment of the same commit is not a new version.
existing=$(git tag --points-at "$DEPLOY_SHA" | grep -E "$VERSION_RE" | sort -V | tail -n 1 || true)
if [[ -n "$existing" ]] && gh release view "$existing" --repo "$REPO" >/dev/null 2>&1; then
  echo "$DEPLOY_SHA 已經是 $existing。"
  echo "tag=$existing" >>"$RESULT_FILE"
  exit 0
fi

previous=$(git tag --merged "$DEPLOY_SHA" | grep -E "$VERSION_RE" | grep -vxF "${existing:-none}" | sort -V | tail -n 1 || true)
tag="$existing"
if [[ -z "$tag" ]]; then
  tag="v$TODAY"
  n=2
  while git rev-parse -q --verify "refs/tags/$tag" >/dev/null; do
    tag="v$TODAY.$n"
    n=$((n + 1))
  done
fi

section() {
  local title="$1" lines="$2"
  [[ -n "$lines" ]] || return 0
  printf '### %s\n%s\n\n' "$title" "$lines"
}

{
  echo "| 項目 | 內容 |"
  echo "| --- | --- |"
  echo "| commit | \`$DEPLOY_SHA\`（\`$PROD_BRANCH\`） |"
  [[ -z "$IMAGE_REF" ]] || echo "| 映像 | \`$IMAGE_REF\` |"
  [[ -z "$DEPLOY_URL" ]] || echo "| 部署紀錄 | $DEPLOY_URL |"
  echo
  if [[ -z "$previous" ]]; then
    echo "第一個以 GitHub Release 記錄的正式版本，之後的版本會列出與前一版的差異。"
  else
    # A zero-width space after @ keeps names such as @types/node from notifying accounts.
    commits=$(git log --no-merges --format='- %s' "$previous..$DEPLOY_SHA" | sed 's/@/@\&#8203;/g')
    migrations=$(git diff --name-only --diff-filter=A --no-renames "$previous" "$DEPLOY_SHA" -- backend/migrations | sed 's/.*/- `&`/')
    pick() { grep -E "^- $1(\([^)]*\))?!?: " <<<"$commits" || true; }
    section "Migration（只往前；回滾程式前先確認舊版能用新 schema）" "$migrations"
    section "不相容變更" "$(grep -E '^- [a-z]+(\([^)]*\))?!: ' <<<"$commits" || true)"
    section "新功能" "$(pick feat)"
    section "修正" "$(pick fix)"
    section "效能" "$(pick perf)"
    section "其他" "$(grep -vE '^- (feat|fix|perf)(\([^)]*\))?!?: ' <<<"$commits" || true)"
    echo "完整差異：https://github.com/$REPO/compare/$previous...$tag"
  fi
} >"$notes"

# GitHub rejects a body over 125,000 characters; the compare link still has everything.
if (( $(wc -m <"$notes") > 120000 )); then
  { head -n 400 "$notes"; echo; echo "…內容過長，其餘見 https://github.com/$REPO/compare/$previous...$tag"; } >"$notes.cut"
  mv "$notes.cut" "$notes"
fi

if [[ "$DRY_RUN" == true ]]; then
  echo "[dry run] release $tag at $DEPLOY_SHA（前一版：${previous:-無}）"
  cat "$notes"
  exit 0
fi
gh release create "$tag" --repo "$REPO" --target "$DEPLOY_SHA" --title "$tag" --notes-file "$notes" "--latest=$LATEST"
echo "tag=$tag" >>"$RESULT_FILE"
