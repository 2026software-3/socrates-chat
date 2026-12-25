#!/usr/bin/env bash
# 需要 docker compose 與 python3。
set -euo pipefail
cd "$(dirname "$0")/.."

project=socrates-proxy-verify
port="$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')"
export PROXY_PORT="$port"
base="http://127.0.0.1:$port"
compose=(docker compose -p "$project" -f docker-compose.yml -f docker/proxy/verify.compose.yml --profile proxy)

cleanup() { "${compose[@]}" down --volumes --remove-orphans >/dev/null 2>&1 || true; }
trap cleanup EXIT

wait_for() {
  local path="$1" want="$2" i code=""
  for i in $(seq 1 60); do
    code="$(python3 - "$base$path" <<'PY' 2>/dev/null || true
import sys, urllib.request, urllib.error
try:
    print(urllib.request.urlopen(sys.argv[1], timeout=3).status)
except urllib.error.HTTPError as e:
    print(e.code)
PY
)"
    [ "$code" = "$want" ] && return 0
    sleep 1
  done
  echo "等不到 $base$path 回 $want（最後是 ${code:-無回應}）" >&2
  "${compose[@]}" logs --no-color >&2 || true
  return 1
}

echo "==> 啟動代理與假後端（專案 $project，埠 $port）"
# 先只啟動代理：後端還不存在時就要查得到它的位址，否則查不到的結果會被快取（#1030）
"${compose[@]}" up -d proxy
wait_for /proxy-health 200
"${compose[@]}" exec -T proxy getent hosts app || {
  echo "  FAIL 後端啟動前，代理查不到 app 的位址" >&2
  exit 1
}
"${compose[@]}" up -d fake-app
wait_for /health 200

# 設定檔要通過 Pingap 自己的檢查（pingap -t），並確認逾時與本文大小的設定確實在檔案裡。
# Pingap 轉發是串流、沒有緩衝開關，SSE 逐段送達由下面的行為檢查把關。
echo "==> 設定檔檢查"
"${compose[@]}" exec -T proxy pingap -t -c /opt/pingap/pingap.toml >/dev/null 2>&1 || {
  echo "  FAIL pingap -t 沒通過" >&2
  "${compose[@]}" exec -T proxy pingap -t -c /opt/pingap/pingap.toml >&2 || true
  exit 1
}
echo "  ok   pingap -t"
for directive in 'read_timeout = "600s"' 'read_timeout = "3600s"' 'connection_timeout = "5s"' 'client_max_body_size = "11mb"' '"5xx:/opt/pingap/down.html"'; do
  if grep -qF "$directive" docker/proxy/pingap.toml; then
    echo "  ok   $directive"
  else
    echo "  FAIL docker/proxy/pingap.toml 裡沒有 $directive" >&2
    exit 1
  fi
done

echo "==> 後端在線"
python3 scripts/proxy-check.py check up "$base"

echo "==> 停掉後端"
"${compose[@]}" stop fake-app
wait_for /health 503
python3 scripts/proxy-check.py check down "$base"

echo "==> 後端回來，代理自動恢復"
"${compose[@]}" start fake-app
wait_for /health 200
python3 scripts/proxy-check.py check up "$base"

echo "==> 全部通過"
