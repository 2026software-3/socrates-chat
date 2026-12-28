#!/usr/bin/env bash
# msi_cubi：dump 主站資料庫，經 tailnet 推到備援 VM（systemd timer 每 5 分鐘）。只讀主站資料庫。
set -euo pipefail
# shellcheck source=../lib/common.sh
source "$(dirname "$(readlink -f "$0")")/../lib/common.sh"

usage() { die "用法：sync-push.sh <執行個體> [--dry-run]"; }
instance=${1:-}
shift || usage
while (($#)); do
  case $1 in
    --dry-run) DRY_RUN=1 ;;
    *) usage ;;
  esac
  shift
done

require_cmds docker ssh flock sha256sum
load_conf "$instance"
need VM_SSH VM_ROOT

if is_paused; then
  log "切回進行中，略過同步"
  exit 0
fi
exec 7>"$STATE_DIR/sync.lock"
flock -n 7 || {
  log "上一次同步還沒結束，略過"
  exit 0
}

file=$(mktemp "$STATE_DIR/.dump.XXXXXX")
trap 'rm -f "$file"' EXIT

fail() {
  local count
  count=$(get_state sync-failures count)
  count=$((${count:-0} + 1))
  write_state sync-failures "count=$count"
  ((count < ${SYNC_ALERT_AFTER:-3})) ||
    notify_once sync "同步連續失敗" "已連續 $count 次沒有把資料送到備援 VM（$1）。dump 超過 60 分鐘時 VM 不會自動接手。"
  die "$1"
}

# 主站資料庫若被重新初始化，不要用空的內容蓋掉備援。
db_has_data "$DB_NAME" || fail "主站資料庫沒有資料或無法讀取"

created=$(date +%s)
db_dump "$DB_NAME" >"$file" || fail "pg_dump 失敗"
seconds=$(($(date +%s) - created))
log "dump $(stat -c %s "$file") bytes，$seconds 秒"
((seconds <= 60)) || log "dump 超過 1 分鐘，請把 timer 改成每 10 分鐘"

if ((DRY_RUN)); then
  log "[dry-run] 推送到 $VM_SSH"
  exit 0
fi

status=0
dump_send "$file" "$created" |
  timeout "${TRANSFER_TIMEOUT:-600}" ssh -o BatchMode=yes -o ConnectTimeout=10 "$VM_SSH" \
    "$VM_ROOT/vm/receive.sh" "$instance" || status=${PIPESTATUS[1]}
if ((status == EXIT_REFUSED)); then
  log "VM 已接手，拒收同步"
  exit 0
fi
((status == 0)) || fail "推送或還原失敗（結束碼 $status）"
clear_state sync-failures notified.sync
write_state last-sync "created=$created"
