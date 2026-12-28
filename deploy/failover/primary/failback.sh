#!/usr/bin/env bash
# msi_cubi：手動切回。把 VM 上的資料搬回主站，再把 Cloudflare 指回主站。
#   failback.sh <執行個體> [--dry-run] [--yes]
# 主站原本的資料庫改名為 <資料庫>_pre_failover_<時間> 保留，腳本不會刪除它。
# 主站開放寫入之前任何一步失敗，都會讓 VM 恢復服務。
set -euo pipefail
# shellcheck source=../lib/common.sh
source "$(dirname "$(readlink -f "$0")")/../lib/common.sh"

usage() { die "用法：failback.sh <執行個體> [--dry-run] [--yes]"; }
instance=${1:-}
shift || usage
assume_yes=0
while (($#)); do
  case $1 in
    --dry-run) DRY_RUN=1 ;;
    --yes) assume_yes=1 ;;
    *) usage ;;
  esac
  shift
done

require_cmds docker curl jq ssh flock sha256sum
load_conf "$instance"
need VM_SSH VM_ROOT APP_CONTAINER CLOUDFLARED_CONTAINER PRIMARY_READY_URL

vm() {
  ssh -n -o BatchMode=yes -o ConnectTimeout=10 -o ServerAliveInterval=15 "$VM_SSH" "$VM_ROOT/vm/standbyctl.sh" "$instance" "$@"
}
step() { log "== $*"; }

stamp=$(date +%Y%m%d_%H%M%S)
incoming=${DB_NAME}_failback_new
preserved=${DB_NAME}_pre_failover_$stamp

step "檢查 VM 狀態"
vm_status=$(vm status) || die "連不到 VM"
log "$vm_status"
grep -qx 'phase=active' <<<"$vm_status" || die "VM 沒有接手，不需要切回"
[[ $(cf_origin) == "$STANDBY_ORIGIN" ]] || die "Cloudflare 沒有指向 VM，先查明原因"
docker inspect "$DB_CONTAINER" "$APP_CONTAINER" "$CLOUDFLARED_CONTAINER" >/dev/null || die "主站的容器不齊"

if ((!DRY_RUN && !assume_yes)); then
  log "即將切回 $HOSTNAME_PUBLIC。期間網站會顯示維護中，數分鐘不能使用。"
  log "若主機上有會自動重啟 app 的 watchdog 或自動部署，請先停用。"
  read -r -p "輸入 $HOSTNAME_PUBLIC 確認：" answer
  [[ $answer == "$HOSTNAME_PUBLIC" ]] || die "已取消"
fi

take_op_lock 5
frozen=0 finished=0
file=$(mktemp "$STATE_DIR/.failback.XXXXXX")

cleanup() {
  local status=$?
  trap - EXIT
  trap '' INT TERM
  set +e
  rm -f "$file"
  if ((frozen && !finished)); then
    log "切回失敗，讓 VM 恢復服務"
    docker stop "$CLOUDFLARED_CONTAINER" >/dev/null
    if vm abort-failback; then
      notify "切回失敗，已恢復由 VM 服務" "主站沒有接手。查明原因後可以重新執行 failback.sh。"
    else
      notify "切回失敗，而且 VM 沒有恢復" "網站可能停在維護中或無法使用。請登入 VM 執行：$VM_ROOT/vm/standbyctl.sh $instance abort-failback"
    fi
  fi
  clear_state paused
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

write_state paused "at=$(date +%s)"

step "停主站 app，確認資料庫就緒"
run docker stop "$APP_CONTAINER" >/dev/null
run docker start "$DB_CONTAINER" >/dev/null
((DRY_RUN)) || db_wait || die "主站資料庫沒有就緒"

if ((DRY_RUN)); then
  log "[dry-run] VM：freeze、export"
  log "[dry-run] 還原到 $incoming，逐表比對筆數"
  log "[dry-run] 改名：$DB_NAME -> $preserved，$incoming -> $DB_NAME"
  log "[dry-run] 啟動 $APP_CONTAINER 與 $CLOUDFLARED_CONTAINER，等待就緒"
  log "[dry-run] VM：point-primary、stop-app；確認公開網址"
  log "[dry-run] 關維護模式；VM：release；執行一次同步"
  exit 0
fi

step "凍結 VM 的資料庫並取回 dump"
frozen=1
vm freeze
vm export | { dump_recv "$file" || die "取回 dump 失敗"; }
vm_counts=$(vm counts)

step "還原到 $incoming"
db_restore_new "$incoming" "$file" || die "還原失敗"
db_has_data "$incoming" || die "還原後沒有資料"
new_counts=$(db_counts "$incoming")
if [[ $new_counts != "$vm_counts" ]]; then
  diff <(printf '%s\n' "$vm_counts") <(printf '%s\n' "$new_counts") >&2 || true
  die "還原後的筆數與 VM 不同"
fi
log "$(grep -E '^(users|conversations|messages|_sqlx_migrations)=' <<<"$new_counts")"

step "保留原資料庫為 $preserved，換上新資料庫"
if db_exists "$DB_NAME"; then
  db_disconnect "$DB_NAME"
  # 同一個交易：兩個改名一起成功或一起取消。
  db_psql postgres -1 -c "ALTER DATABASE $DB_NAME RENAME TO $preserved" \
    -c "ALTER DATABASE $incoming RENAME TO $DB_NAME"
else
  db_psql postgres -c "ALTER DATABASE $incoming RENAME TO $DB_NAME"
fi

step "啟動主站"
docker start "$APP_CONTAINER" >/dev/null
wait_ready "$PRIMARY_READY_URL" "${APP_START_TIMEOUT:-180}" || die "主站 app 沒有就緒"
tunnel_since=$(date +%s)
docker stop "$CLOUDFLARED_CONTAINER" >/dev/null
docker start "$CLOUDFLARED_CONTAINER" >/dev/null
tunnel_deadline=$((SECONDS + 60))
until docker logs --since "$tunnel_since" "$CLOUDFLARED_CONTAINER" 2>&1 | grep -c 'Registered tunnel connection' >/dev/null; do
  ((SECONDS < tunnel_deadline)) || die "cloudflared 沒有連上 Cloudflare"
  sleep 1
done

step "Cloudflare 指回主站"
vm point-primary
sleep "${PROPAGATION_SECONDS:-30}"
# 先停 VM 的 app，公開網址回 200 才能確定是主站回的。
vm stop-app
wait_ready "$PUBLIC_READY_URL" "${PUBLIC_TIMEOUT:-120}" || die "公開網址沒有就緒"

step "關維護模式，開放寫入"
db_psql "$DB_NAME" -c 'UPDATE maintenance_mode SET enabled = false, updated_at = now(), updated_by = NULL'
# 從這裡開始主站有新寫入，不能再退回 VM。
finished=1

step "VM 回到待命"
clear_state paused fenced notified.fenced
if vm release; then
  "$FAILOVER_ROOT/primary/sync-push.sh" "$instance" || log "第一次同步失敗，timer 會再試"
else
  log "VM 沒有回到待命，請登入 VM 執行：$VM_ROOT/vm/standbyctl.sh $instance release"
fi
notify "已切回主站" "$HOSTNAME_PUBLIC 已指回主站，資料已從 VM 搬回。
主站原本的資料庫保留為 $preserved，確認不需要後再手動刪除。"
