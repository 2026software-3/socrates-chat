#!/usr/bin/env bash
# VM：從 stdin 收一份 dump 並還原到待命資料庫。由 msi_cubi 的 sync-push.sh 經 SSH 呼叫。
# 已接手（或接手中）時拒收，結束碼 75。
set -euo pipefail
# shellcheck source=../lib/common.sh
source "$(dirname "$(readlink -f "$0")")/../lib/common.sh"
# shellcheck source=../lib/standby.sh
source "$FAILOVER_ROOT/lib/standby.sh"

usage() { die "用法：receive.sh <執行個體> [--dry-run] < dump"; }
instance=${1:-}
shift || usage
while (($#)); do
  case $1 in
    --dry-run) DRY_RUN=1 ;;
    *) usage ;;
  esac
  shift
done

refuse_if_taken_over() {
  if has_state takeover.lock; then
    log "拒收：VM 已接手（$(lock_phase)）"
    exit "$EXIT_REFUSED"
  fi
}

require_cmds docker flock sha256sum
load_conf "$instance"
refuse_if_taken_over

file=$(mktemp "$STATE_DIR/.incoming.XXXXXX")
trap 'rm -f "$file"' EXIT
# 傳輸時不拿操作鎖：主站傳到一半斷線，不能擋住接手。
dump_recv "$file" || die "接收失敗"

take_op_lock
refuse_if_taken_over
now=$(date +%s)
((DUMP_CREATED <= now + 300)) || die "dump 的時間在未來，檢查兩台主機的時鐘"
previous=$(get_state restored created)
[[ -z $previous ]] || ((DUMP_CREATED > previous)) || die "這份 dump 不比目前的新"
standby_restore "$file" "$DUMP_CREATED" || die "還原失敗，保留原本的待命資料庫"
log "已還原 $(date -d "@$DUMP_CREATED" '+%F %T') 的 dump"
