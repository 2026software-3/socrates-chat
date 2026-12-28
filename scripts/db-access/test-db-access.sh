#!/usr/bin/env bash
# db-access.sh 的流程測試：用假的 docker 記下呼叫，不碰任何資料庫。
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

cat >"$work/docker" <<'FAKE'
#!/usr/bin/env bash
n=$(($(cat "$FAKE_DIR/count" 2>/dev/null || echo 0) + 1))
echo "$n" >"$FAKE_DIR/count"
printf '%s\n' "$@" >"$FAKE_DIR/args.$n"
if [[ $n == 1 ]]; then
  cat >"$FAKE_DIR/stdin.1"
  [[ -z ${FAKE_FAIL:-} ]] || exit 3
fi
FAKE
chmod +x "$work/docker"

failures=0
fail() { echo "FAIL: $case_name: $*" >&2; failures=$((failures + 1)); }
run() { # run <名稱> <預期退出碼> <參數...>
  case_name=$1 expected=$2
  shift 2
  export FAKE_DIR="$work/$case_name"
  mkdir -p "$FAKE_DIR"
  status=0
  PATH="$work:$PATH" bash "$here/db-access.sh" "$@" >"$FAKE_DIR/out" 2>&1 </dev/null || status=$?
  [[ $status == "$expected" ]] || fail "退出碼 $status，預期 $expected：$(cat "$FAKE_DIR/out")"
}
calls() {
  local got
  got=$(cat "$FAKE_DIR/count" 2>/dev/null || echo 0)
  [[ $got == "$1" ]] || fail "docker 呼叫 $got 次，預期 $1 次"
}
has() { grep -qxF -- "$2" "$FAKE_DIR/$1" || fail "$1 缺少「$2」"; }

run missing-reason 2 --admin admin@example.com
calls 0

run missing-admin 2 --reason 除錯
calls 0

run at-needs-record-only 2 --admin admin@example.com --reason 除錯 --at '2026-01-02 03:04+08'
calls 0

run record-then-psql 0 --admin admin@example.com --reason "查 it's 壞掉" -- -c 'select 1'
calls 2
has args.1 socrates-ntnu-db-1
has args.1 admin=admin@example.com
has args.1 "reason=查 it's 壞掉"
has args.1 scope=socrates-ntnu-db-1
has stdin.1 "SELECT record_database_access(:'admin', :'reason', :'scope', NULLIF(:'at', '')::timestamptz);"
has args.2 PGOPTIONS=-c\ default_transaction_read_only=on
has args.2 'select 1'

run record-only-backfill 0 --admin admin@example.com --reason 補登 --record-only --at '2026-01-02 03:04+08'
calls 1
has args.1 'at=2026-01-02 03:04+08'

run staging 0 --staging --admin admin@example.com --reason 除錯 --record-only
has args.1 socrates-staging-staging-db-1
has args.1 scope=socrates-staging-staging-db-1

FAKE_FAIL=1 run no-psql-when-recording-fails 3 --admin admin@example.com --reason 除錯
calls 1

((failures == 0)) || exit 1
echo "db-access.sh：全部通過"
