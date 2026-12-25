#!/usr/bin/env bash
# VM：接手。啟動 app，把 Cloudflare 自訂主機名改指向自己，寄信通知。可重複執行，中斷後會接續。
#   takeover.sh <執行個體> [--auto] [--force-stale] [--dry-run]
#   --auto         由 watch.sh 呼叫；切換前若主站恢復就放棄
#   --force-stale  人工接手時接受超過期限的 dump
set -euo pipefail
# shellcheck source=../lib/common.sh
source "$(dirname "$(readlink -f "$0")")/../lib/common.sh"
# shellcheck source=../lib/standby.sh
source "$FAILOVER_ROOT/lib/standby.sh"

usage() { die "用法：takeover.sh <執行個體> [--auto] [--force-stale] [--dry-run]"; }
instance=${1:-}
shift || usage
mode=manual force_stale=0
while (($#)); do
  case $1 in
    --auto) mode=auto ;;
    --force-stale) force_stale=1 ;;
    --dry-run) DRY_RUN=1 ;;
    *) usage ;;
  esac
  shift
done

require_cmds docker curl jq flock
load_conf "$instance"
need PRIMARY_READY_URL APP_PORT
take_op_lock

set_phase() {
  write_state takeover.lock "phase=$1" "mode=$mode" "started=$started" "dump=$dump"
}

# 還沒切換 Cloudflare 時才能退回待命。
back_to_standby() {
  run dc stop app
  clear_state takeover.lock streak
}

phase=$(lock_phase)
[[ $phase != active ]] || {
  log "已經接手，不重複執行"
  exit 0
}

if ! origin=$(cf_origin); then
  notify_once takeover-failed "無法接手" "讀不到 Cloudflare 的自訂主機名設定，檢查 token 與網路。網站目前沒有接手。"
  exit 1
fi
switched=0
case $origin in
  "$STANDBY_ORIGIN") switched=1 ;;
  "$PRIMARY_ORIGIN" | -) ;;
  *)
    notify_once origin "無法接手" "custom origin 目前是 $origin，不是預期的主站，不自動更改。"
    exit 1
    ;;
esac

dump=$(get_state restored created)
if [[ -z $dump ]]; then
  notify_once stale "無法接手" "VM 上還沒有還原過任何 dump。"
  exit 1
fi
if [[ -n $phase ]]; then
  mode=$(get_state takeover.lock mode)
  started=$(get_state takeover.lock started)
else
  started=$(date +%s)
  age=$(dump_age)
  if ((age > ${MAX_DUMP_AGE_SECONDS:-3600} && !force_stale)); then
    notify_once stale "dump 太舊，沒有接手" "最新的 dump 是 $((age / 60)) 分鐘前（$(date -d "@$dump" '+%F %T %Z')）。要用這份資料接手，請在 VM 執行 vm/takeover.sh $instance --force-stale"
    exit 1
  fi
fi

dc config -q || die "compose 設定有誤"

# 先上鎖再動作：從這裡開始拒收主站的同步。
start_site() {
  run dc up -d --no-build db cloudflared || return 1
  ((DRY_RUN)) || db_wait || return 1
  set_read_only off || return 1
  set_maintenance false || return 1
  app_start
}

set_phase starting
if ! start_site; then
  ((switched)) || back_to_standby
  notify_once takeover-failed "接手失敗" "VM 的資料庫或 app 沒有在期限內就緒，沒有切換 Cloudflare。下一輪會再試。"
  exit 1
fi

if [[ $mode == auto ]] && ((!switched)) && { http_ready "$PRIMARY_READY_URL" || http_ready "$PUBLIC_READY_URL"; }; then
  log "主站已恢復，放棄接手"
  back_to_standby
  exit 0
fi

set_phase switching
if ! cf_set_origin "$STANDBY_ORIGIN"; then
  notify_once takeover-failed "接手未完成" "app 已啟動，但沒有確認 Cloudflare 已改指向 VM。下一輪會再試，VM 仍拒收同步。"
  exit 1
fi
set_phase active
clear_state streak notified.takeover-failed notified.stale notified.origin notified.disabled
notify "VM 已接手" "$HOSTNAME_PUBLIC 已改指向備援 VM。
開始接手：$(date -d "@$started" '+%F %T %Z')（$mode）
使用的 dump：$(date -d "@$dump" '+%F %T %Z')，這之後到故障前的寫入留在主站的資料庫。
不會自動切回；主站修好後，在 msi_cubi 執行 primary/failback.sh $instance"
