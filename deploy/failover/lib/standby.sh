# shellcheck shell=bash
# VM 端共用：待命資料庫、接手狀態。先 source common.sh。
#
# 狀態檔（/var/lib/socrates-failover/<執行個體>/）
#   takeover.lock  接手中或已接手；存在時拒收同步。phase=starting|switching|active
#   restored       目前待命資料庫來自哪一份 dump（created=主站開始 dump 的時間）
#   streak         主站連續失敗的起點、次數與最後一次檢查
#   auto-enabled   存在時才會自動接手

lock_phase() { get_state takeover.lock phase; }

dump_age() {
  local created now
  created=$(get_state restored created)
  [[ -n $created ]] || return 1
  now=$(date +%s)
  echo $((now - created))
}

local_ready_url() { printf 'http://127.0.0.1:%s/ready' "$APP_PORT"; }

# 還原到旁邊的資料庫，確認有內容後才換上；失敗時原本的待命資料庫不受影響。
standby_restore() {
  local file=$1 created=$2 incoming=${DB_NAME}_incoming
  if ((DRY_RUN)); then
    log "[dry-run] 還原 $file 到待命資料庫"
    return 0
  fi
  dc stop app >/dev/null 2>&1 || return 1
  db_wait || return 1
  db_restore_new "$incoming" "$file" || return 1
  if ! db_has_data "$incoming"; then
    log "dump 裡沒有使用者或 migration 紀錄，拒絕換上"
    return 1
  fi
  db_psql postgres -c "DROP DATABASE IF EXISTS $DB_NAME WITH (FORCE)" \
    -c "ALTER DATABASE $incoming RENAME TO $DB_NAME" || return 1
  write_state restored "created=$created" "restored_at=$(date +%s)"
}

app_start() {
  run dc up -d --no-build app || return 1
  ((DRY_RUN)) || wait_ready "$(local_ready_url)" "${APP_START_TIMEOUT:-180}"
}

set_maintenance() {
  ((DRY_RUN)) && {
    log "[dry-run] 維護模式設為 $1"
    return 0
  }
  db_psql "$DB_NAME" -c 'SET default_transaction_read_only = off' \
    -c "UPDATE maintenance_mode SET enabled = $1, updated_at = now(), updated_by = NULL WHERE enabled <> $1"
}

set_read_only() {
  if [[ $1 == on ]]; then
    run db_psql postgres -c "ALTER DATABASE $DB_NAME SET default_transaction_read_only = on" || return 1
  else
    run db_psql postgres -c "ALTER DATABASE $DB_NAME RESET default_transaction_read_only" || return 1
  fi
  # 既有連線沿用舊設定，要斷線重連才會生效。
  run db_disconnect "$DB_NAME"
}
