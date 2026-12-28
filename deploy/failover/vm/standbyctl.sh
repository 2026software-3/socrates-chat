#!/usr/bin/env bash
# VM：狀態查詢與切回用的個別步驟。failback.sh 經 SSH 呼叫。
set -euo pipefail
# shellcheck source=../lib/common.sh
source "$(dirname "$(readlink -f "$0")")/../lib/common.sh"
# shellcheck source=../lib/standby.sh
source "$FAILOVER_ROOT/lib/standby.sh"

usage() {
  cat >&2 <<'USAGE'
用法：standbyctl.sh <執行個體> <命令> [--dry-run]
  status           接手狀態、dump 時間、Cloudflare 目前指向
  enable-auto      開啟自動接手
  disable-auto     停用自動接手
  up               啟動待命所需的 db 與 cloudflared（不啟動 app）
  compose <參數>   對 VM 的 compose 專案執行 docker compose
切回步驟（平常由 msi_cubi 的 failback.sh 呼叫）：
  freeze           開維護模式並把資料庫設為唯讀
  export           把凍結的資料庫 dump 到 stdout
  counts           各資料表筆數
  point-primary    Cloudflare 改指向主站
  stop-app         停 app
  release          刪鎖定、恢復接收同步
  abort-failback   取消切回：重新由 VM 服務
USAGE
  exit 2
}
(($# >= 2)) || usage
instance=$1 command=$2
shift 2
if [[ $command != compose ]]; then
  while (($#)); do
    case $1 in
      --dry-run) DRY_RUN=1 ;;
      *) usage ;;
    esac
    shift
  done
fi

require_cmds docker curl jq flock sha256sum
load_conf "$instance"
need APP_PORT

require_active() { [[ $(lock_phase) == active ]] || die "VM 目前沒有接手，不能執行 $command"; }

case $command in
  status)
    echo "phase=$(lock_phase | grep . || echo standby)"
    echo "auto=$(has_state auto-enabled && echo on || echo off)"
    echo "dump_created=$(get_state restored created)"
    echo "dump_age_seconds=$(dump_age || true)"
    echo "origin=$(cf_origin || echo unknown)"
    ;;
  enable-auto)
    age=$(dump_age) || die "還沒有還原過 dump，不能開啟"
    ((age <= ${MAX_DUMP_AGE_SECONDS:-3600})) || die "dump 已經 $((age / 60)) 分鐘，先確認同步正常"
    cf_origin >/dev/null || die "讀不到 Cloudflare 設定"
    clear_state streak
    write_state auto-enabled "at=$(date +%s)"
    ;;
  disable-auto) clear_state auto-enabled ;;
  up) run dc up -d --no-build db cloudflared ;;
  compose) dc "$@" ;;
  freeze)
    require_active
    take_op_lock
    set_maintenance true
    # 維護模式旗標在後端有 2 秒快取，另外等進行中的 AI 回覆寫完。
    run sleep "${DRAIN_SECONDS:-30}"
    # 維護模式不擋管理者與背景工作，設為唯讀才能保證 dump 之後沒有新寫入。
    set_read_only on
    ;;
  export)
    require_active
    [[ $(db_psql "$DB_NAME" -c 'SHOW default_transaction_read_only') == on ]] || die "資料庫還沒凍結"
    file=$(mktemp "$STATE_DIR/.export.XXXXXX")
    trap 'rm -f "$file"' EXIT
    created=$(date +%s)
    db_dump "$DB_NAME" >"$file"
    dump_send "$file" "$created"
    ;;
  counts) db_counts "$DB_NAME" ;;
  point-primary)
    require_active
    cf_set_origin "$PRIMARY_ORIGIN" || die "Cloudflare 沒有改成功"
    ;;
  stop-app)
    require_active
    [[ $(cf_origin) != "$STANDBY_ORIGIN" ]] || die "Cloudflare 還指向 VM，不能停 app"
    run dc stop app
    ;;
  release)
    take_op_lock
    origin=$(cf_origin) || die "讀不到 Cloudflare 設定"
    [[ $origin != "$STANDBY_ORIGIN" ]] || die "Cloudflare 還指向 VM，不能回到待命"
    run dc stop app
    set_read_only off
    # 清掉 restored：收到主站的新 dump 之前不會再接手。
    clear_state restored streak takeover.lock
    ;;
  abort-failback)
    require_active
    take_op_lock
    set_read_only off
    set_maintenance false
    app_start || die "app 沒有就緒"
    cf_set_origin "$STANDBY_ORIGIN" || die "Cloudflare 沒有改回 VM"
    ;;
  *) usage ;;
esac
