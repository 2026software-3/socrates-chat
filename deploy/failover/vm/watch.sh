#!/usr/bin/env bash
# VM：監看主站，每次執行檢查一輪（systemd timer 每 30 秒）。
# tailnet 與公開網址的 /ready 連續都失敗滿門檻，且 VM 自己網路正常，才呼叫 takeover.sh。
set -euo pipefail
# shellcheck source=../lib/common.sh
source "$(dirname "$(readlink -f "$0")")/../lib/common.sh"
# shellcheck source=../lib/standby.sh
source "$FAILOVER_ROOT/lib/standby.sh"

usage() { die "用法：watch.sh <執行個體> [--dry-run]"; }
instance=${1:-}
shift || usage
args=()
while (($#)); do
  case $1 in
    --dry-run)
      DRY_RUN=1
      args+=(--dry-run)
      ;;
    *) usage ;;
  esac
  shift
done

require_cmds docker curl jq flock
load_conf "$instance"
need PRIMARY_READY_URL APP_PORT
flush_outbox

case $(lock_phase) in
  active) exit 0 ;;
  ?*)
    log "上次接手沒有完成，繼續"
    exec "$FAILOVER_ROOT/vm/takeover.sh" "$instance" --auto "${args[@]}"
    ;;
esac

http_ready "$PRIMARY_READY_URL" &
probe_tailnet=$!
http_ready "$PUBLIC_READY_URL" &
probe_public=$!
tailnet=ok public=ok
wait "$probe_tailnet" || tailnet=fail
wait "$probe_public" || public=fail

if [[ $tailnet == ok || $public == ok ]]; then
  [[ $tailnet == ok && $public == ok ]] || log "部分失敗：tailnet=$tailnet 公開網址=$public"
  if has_state streak; then
    clear_state streak notified.stale notified.takeover-failed notified.origin notified.disabled
  fi
  exit 0
fi

# VM 自己斷網時無法判斷主站狀態，重新計算。
if ! curl -s -o /dev/null --connect-timeout 5 --max-time 10 "${NET_CHECK_URL:-https://api.cloudflare.com/client/v4/ips}"; then
  log "VM 連不到 Cloudflare，不列入計算"
  clear_state streak
  exit 0
fi

now=$(date +%s)
first=$(get_state streak first)
count=$(get_state streak count)
last=$(get_state streak last)
# 中間停太久（VM 關機、timer 停用）就不算連續。
if [[ -z $first ]] || ((now - last > ${STREAK_GAP_SECONDS:-120})); then
  first=$now count=0
fi
count=$((count + 1))
write_state streak "first=$first" "count=$count" "last=$now"
log "主站連不上：第 $count 次，已 $((now - first)) 秒"

((count >= ${FAIL_COUNT:-10} && now - first >= ${FAIL_SECONDS:-300})) || exit 0

if ! has_state auto-enabled; then
  notify_once disabled "主站連不上，未自動接手" "主站已連續失敗 $((now - first)) 秒，但自動接手目前停用。要接手請在 VM 執行 vm/takeover.sh $instance"
  exit 0
fi
exec "$FAILOVER_ROOT/vm/takeover.sh" "$instance" --auto "${args[@]}"
