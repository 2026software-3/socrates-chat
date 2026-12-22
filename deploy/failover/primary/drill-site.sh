#!/usr/bin/env bash
# msi_cubi：獨立的演練主站（自己的 compose 專案、資料庫與 tunnel），不動正式與 staging 的容器。
set -euo pipefail
# shellcheck source=../lib/common.sh
source "$(dirname "$(readlink -f "$0")")/../lib/common.sh"

usage() {
  cat >&2 <<'USAGE'
用法：drill-site.sh <執行個體> <命令> [--dry-run]
  up                       啟動 db、app、cloudflared
  seed --from <db 容器>    以唯讀的 pg_dump 複製另一個 PostgreSQL 容器的資料
  seed --file <dump>       從 custom format 的 dump 檔還原
  down                     停掉並移除容器，保留 volume
  compose <參數>           對演練專案執行 docker compose
USAGE
  exit 2
}
(($# >= 2)) || usage
instance=$1 command=$2
shift 2
from='' dump=''
if [[ $command != compose ]]; then
  while (($#)); do
    case $1 in
      --dry-run) DRY_RUN=1 ;;
      --from) from=${2:-} && shift ;;
      --file) dump=${2:-} && shift ;;
      *) usage ;;
    esac
    shift || usage
  done
fi

require_cmds docker curl flock
load_conf "$instance"
# 防呆：DB_CONTAINER 必須屬於演練專案，seed 才不會覆蓋到別的資料庫。
need COMPOSE_PROJECT APP_PORT
[[ $DB_CONTAINER == "$COMPOSE_PROJECT-db-1" ]] || die "DB_CONTAINER 不屬於演練專案 $COMPOSE_PROJECT"

case $command in
  up)
    run dc up -d --no-build
    ((DRY_RUN)) || wait_ready "http://127.0.0.1:$APP_PORT/ready" "${APP_START_TIMEOUT:-180}" || die "app 沒有就緒"
    ;;
  seed)
    [[ -n $from || -n $dump ]] || usage
    [[ -z $from || -z $dump ]] || usage
    [[ $from != "$DB_CONTAINER" ]] || die "來源不能是演練資料庫自己"
    if ((DRY_RUN)); then
      log "[dry-run] 停演練 app，把 ${from:-$dump} 的資料還原到 $DB_CONTAINER，再啟動"
      exit 0
    fi
    take_op_lock
    file=$(mktemp "$STATE_DIR/.seed.XXXXXX")
    trap 'rm -f "$file"' EXIT
    if [[ -n $from ]]; then
      docker exec "$from" pg_dump -Fc --no-owner --no-privileges -U "$DB_USER" -d "$DB_NAME" >"$file"
    else
      cat "$dump" >"$file"
    fi
    dc stop app
    dc up -d --no-build db
    db_wait || die "演練資料庫沒有就緒"
    db_restore_new "${DB_NAME}_seed" "$file" || die "還原失敗，原本的演練資料庫不受影響"
    db_psql postgres -c "DROP DATABASE IF EXISTS $DB_NAME WITH (FORCE)" \
      -c "ALTER DATABASE ${DB_NAME}_seed RENAME TO $DB_NAME"
    log "已還原；用 drill-site.sh $instance up 啟動"
    ;;
  down) run dc down ;;
  compose) dc "$@" ;;
  *) usage ;;
esac
