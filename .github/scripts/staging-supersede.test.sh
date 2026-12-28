#!/usr/bin/env bash
# staging-supersede.sh 的測試：以假的 gh 提供分支 head 與執行清單，檢查取消了哪些執行。
set -euo pipefail
script=$(cd "$(dirname "$0")" && pwd)/staging-supersede.sh

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/bin"
cat >"$work/bin/gh" <<'GH'
#!/usr/bin/env bash
[[ "$1" == api ]] || exit 2
filter=.
while [[ $# -gt 0 ]]; do
  case "$1" in
    --jq) filter=$2; shift ;;
    repos/*) path=$1 ;;
  esac
  shift
done
case "$path" in
  */git/ref/heads/deploy/msi-cubi-staging) printf '{"object":{"sha":"%s"}}' "$HEAD" | jq -r "$filter" ;;
  */actions/workflows/staging-deploy.yml/runs\?status=waiting*) jq -r "$filter" "$WORK/listed.json" ;;
  */cancel) id=${path%/cancel}; id=${id##*/}; [[ "$id" != "${UNCANCELLABLE:-}" ]] || exit 1; echo "$id" >>"$WORK/cancelled" ;;
  */actions/runs/*) jq -r --arg id "${path##*/}" '.[$id] // {"status":"waiting"}' "$WORK/now.json" | jq -r "$filter" ;;
  *) exit 2 ;;
esac
GH
chmod +x "$work/bin/gh"

export WORK=$work PATH="$work/bin:$PATH" CANCEL_WAIT_SECONDS=0
export GH_TOKEN=token REPO=org/repo BRANCH=deploy/msi-cubi-staging SHA=new RUN_ID=900 RUN_NUMBER=9

expect() { # <說明> <期望取消的執行> <期望 exit code>
  local code=0
  : >"$work/cancelled"
  "$script" >"$work/out" 2>&1 || code=$?
  if [[ "$(paste -sd' ' "$work/cancelled")" != "$2" || "$code" != "$3" ]]; then
    echo "FAIL $1: exit $code, cancelled '$(paste -sd' ' "$work/cancelled")'"; cat "$work/out"; exit 1
  fi
  echo "ok $1"
}

echo '{}' >"$work/now.json"
echo '{"workflow_runs":[]}' >"$work/listed.json"
HEAD=new expect "nothing waiting" "" 0

echo '{"workflow_runs":[{"id":901,"run_number":10},{"id":900,"run_number":9},{"id":800,"run_number":8},{"id":700,"run_number":7}]}' >"$work/listed.json"
HEAD=new expect "older waiting runs are cancelled, this run and newer ones are not" "800 700" 0

echo '{"800":{"status":"in_progress"}}' >"$work/now.json"
HEAD=new expect "a run approved in the meantime keeps deploying" "700" 0

echo '{}' >"$work/now.json"
UNCANCELLABLE=800 HEAD=new expect "a failed cancel does not block the new deployment" "700" 0

HEAD=newer expect "a superseded run cancels only itself and never reaches the deployment" "900" 1
echo "all passed"
