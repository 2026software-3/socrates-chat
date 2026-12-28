#!/usr/bin/env bash
# 直接進資料庫的入口：先寫一筆稽核紀錄（/admin/audit-logs 看得到），寫成功才開唯讀 psql。
# S-09.3：資料庫與備份的每次存取都留紀錄。繞過本腳本的 psql 不會自動留紀錄。
set -euo pipefail

usage() {
  cat >&2 <<'EOF'
用法：db-access.sh --admin <管理者信箱> --reason <目的> [--staging] [--record-only [--at <時間>]] [-- <psql 參數>]
  --reason       不要寫對話原文、姓名、學號等個資
  --staging      操作 staging 資料庫（預設正式環境）
  --record-only  只登記、不開 psql
  --at           補登過去的存取時間，例如 '2026-12-14 02:45+08'（只能搭配 --record-only）
EOF
  exit 2
}

container=socrates-ntnu-db-1
admin='' reason='' at='' record_only=0
while (($#)); do
  case $1 in
    --admin) admin=${2:-}; shift 2 || usage ;;
    --reason) reason=${2:-}; shift 2 || usage ;;
    --at) at=${2:-}; shift 2 || usage ;;
    --staging) container=socrates-staging-staging-db-1; shift ;;
    --record-only) record_only=1; shift ;;
    --) shift; break ;;
    *) usage ;;
  esac
done
[[ -n $admin && -n $reason ]] || usage
[[ -z $at || $record_only == 1 ]] || usage

# 值一律用 psql 變數帶入（:'name' 會加引號跳脫），不拼進 SQL。
printf '%s\n' "SELECT record_database_access(:'admin', :'reason', :'scope', NULLIF(:'at', '')::timestamptz);" |
  docker exec -i "$container" sh -c 'exec psql -X -q -v ON_ERROR_STOP=1 -U "$POSTGRES_USER" -d "$POSTGRES_DB" "$@"' sh \
    -v "admin=$admin" -v "reason=$reason" -v "scope=$container" -v "at=$at" >/dev/null
echo "已登記：$container" >&2
((record_only)) && exit 0

tty=(-i)
[[ -t 0 && -t 1 ]] && tty=(-it)
exec docker exec "${tty[@]}" -e 'PGOPTIONS=-c default_transaction_read_only=on' "$container" \
  sh -c 'exec psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" "$@"' sh "$@"
