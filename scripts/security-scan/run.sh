#!/usr/bin/env bash
# 以學生、教師、管理者三種身分對本機弱掃堆疊做 ZAP 主動掃描，報告寫到 zap-work/。
# 最後列出 baseline.tsv 以外的新發現（FAIL-NEW），有的話結束碼為 1；掃描沒有完成則是其他非零值。
# 每種身分掃描前都重灌示範資料，前一輪改掉或刪掉的資料不影響下一輪。
#
# 前置：SCAN_DEMO_MODE=true docker compose -f docker-compose.scan.yml up -d
# 用法：scripts/security-scan/run.sh [student|teacher|admin ...]
# 可用環境變數：ZAP_IMAGE、DEMO_PSQL（執行 SQL 的指令，預設連弱掃堆疊的 db）
set -euo pipefail
cd "$(dirname "$0")/../.."

export DEMO_PSQL="${DEMO_PSQL:-docker compose -f docker-compose.scan.yml exec -T db psql -U socrates -d socrates}"
ZAP_IMAGE="${ZAP_IMAGE:-ghcr.io/zaproxy/zaproxy:stable}"
BASE=http://127.0.0.1:3080

if [ "$#" -gt 0 ]; then roles=("$@"); else roles=(student teacher admin); fi

mkdir -p zap-work
chmod a+rwx zap-work # ZAP 映像以 UID 1000 執行，要能寫報告

for role in "${roles[@]}"; do
  echo "== $role"
  ./scripts/seed-demo.sh > /dev/null
  python3 scripts/security-scan/prepare.py "$role" --base "$BASE" --out zap-work
  rm -f "zap-work/zap-$role.json" "zap-work/coverage-$role.json" # 掃描中斷時，不讓舊報告被當成這次的結果
  status=0
  docker run --rm --network host \
    -v "$PWD/zap-work:/zap/wrk:rw" \
    -v "$PWD/scripts/security-scan:/zap/hooks:ro" \
    "$ZAP_IMAGE" zap-api-scan.py \
    -t "openapi-$role.json" -f openapi -O "$BASE" -r "zap-$role.html" -J "zap-$role.json" \
    --hook /zap/hooks/zap_coverage.py \
    -z "-configfile /zap/wrk/zap-$role.conf" || status=$?
  # 1、2 是有發現（FAIL、WARN），由最後的 findings.py 判定；3 以上是掃描沒有完成
  if [ "$status" -gt 2 ]; then
    echo "ZAP 沒有完成 $role 的掃描（結束碼 $status）" >&2
    exit "$status"
  fi
done

python3 scripts/security-scan/findings.py "${roles[@]}" --out zap-work/findings.md
