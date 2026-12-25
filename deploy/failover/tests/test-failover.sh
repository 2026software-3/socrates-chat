#!/usr/bin/env bash
# 備援腳本的整合測試：真的 PostgreSQL 兩份（主站、VM），docker、ssh、Cloudflare、SMTP 用假的。
# 需要 PostgreSQL 16 的執行檔、python3、jq、curl。不連外、不碰 Docker。
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/.." && pwd)
pg_bin=${PG_BIN:-/usr/lib/postgresql/16/bin}
FAKE=$(mktemp -d)
export FAKE
chmod 755 "$FAKE"
service_pid=''

as_pg() {
  if ((EUID == 0)); then runuser -u postgres -- "$@"; else "$@"; fi
}
cleanup() {
  local side
  [[ -z $service_pid ]] || kill "$service_pid" 2>/dev/null || true
  for side in primary vm; do
    as_pg "$pg_bin/pg_ctl" -D "$FAKE/pg-$side/data" -m immediate stop >/dev/null 2>&1 || true
  done
  rm -rf "$FAKE"
}
trap cleanup EXIT

passed=0
ok() {
  passed=$((passed + 1))
  echo "ok $passed - $1"
}
fail() {
  echo "not ok - $1" >&2
  echo "--- 最後一次輸出" >&2
  cat "$FAKE/out" >&2
  exit 1
}
check() {
  local name=$1
  shift
  if "$@"; then ok "$name"; else fail "$name"; fi
}

# ---- 環境 ----
mkdir -p "$FAKE/bin"
ln -s "$here/fake-docker" "$FAKE/bin/docker"
ln -s "$here/fake-ssh" "$FAKE/bin/ssh"
PATH=$FAKE/bin:$pg_bin:$PATH

echo primary.example >"$FAKE/origin"
python3 "$here/fake_services.py" --state "$FAKE" &
service_pid=$!
until [[ -e $FAKE/ports ]]; do sleep 0.1; done
# shellcheck source=/dev/null
source "$FAKE/ports"

free_port() { python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])'; }
for side in primary vm; do
  install -d -m 700 "$FAKE/pg-$side"
  ((EUID != 0)) || chown postgres "$FAKE/pg-$side"
  as_pg "$pg_bin/initdb" -D "$FAKE/pg-$side/data" -U socrates -A trust -E UTF8 --locale=C.UTF-8 >/dev/null
  port=$(free_port)
  as_pg "$pg_bin/pg_ctl" -D "$FAKE/pg-$side/data" -w -l "$FAKE/pg-$side/log" \
    -o "-p $port -c listen_addresses=127.0.0.1 -c unix_socket_directories='' -c fsync=off" start >/dev/null
  echo "$port" >"$FAKE/$side-db-1.port"
  touch "$FAKE/$side-db-1.running" "$FAKE/$side-cloudflared-1.running"
done
touch "$FAKE/primary-app-1.running"

for side in primary vm; do
  conf=$FAKE/$side/etc/drill
  install -d -m 700 "$conf" "$FAKE/$side/state/drill"
  token='token-b'
  [[ $side != vm ]] || token='token-a'
  (
    umask 077
    echo "$token" >"$conf/cf"
    echo secret >"$conf/tunnel"
    echo A=1 >"$conf/app.env"
    echo B=1 >"$conf/db.env"
    echo 'user:p"a\ss' >"$conf/smtp"
    cat >"$conf/failover.conf" <<CONF
HOSTNAME_PUBLIC=failover-test.example
ZONE_ID=zone1
PRIMARY_ORIGIN=primary.example
STANDBY_ORIGIN=standby.example
CF_API_BASE=http://127.0.0.1:$PORT_API
CF_TOKEN_FILE=\$CONF_DIR/cf
CF_RETRY_SECONDS=0
NET_CHECK_URL=http://127.0.0.1:$PORT_NET/
PUBLIC_READY_URL=http://127.0.0.1:$PORT_PUBLIC/ready
PRIMARY_READY_URL=http://127.0.0.1:$PORT_PRIMARY/ready
FAIL_COUNT=3
FAIL_SECONDS=0
APP_START_TIMEOUT=3
DRAIN_SECONDS=0
PROPAGATION_SECONDS=0
PUBLIC_TIMEOUT=3
COMPOSE_PROJECT=$side
DB_CONTAINER=$side-db-1
APP_CONTAINER=$side-app-1
CLOUDFLARED_CONTAINER=$side-cloudflared-1
APP_IMAGE=app:test
APP_PORT=$([[ $side == vm ]] && echo "$PORT_VM" || echo "$PORT_PRIMARY")
EDGE_SUBNET=172.29.254.0/24
CLOUDFLARED_IMAGE=cloudflared:test
APP_ENV_FILE=\$CONF_DIR/app.env
DB_ENV_FILE=\$CONF_DIR/db.env
TUNNEL_TOKEN_FILE=\$CONF_DIR/tunnel
VM_SSH=root@vm
VM_ROOT=$root
SMTP_URL=smtp://127.0.0.1:$PORT_SMTP
SMTP_REQUIRE_TLS=false
MAIL_FROM=from@example.com
MAIL_TO=to@example.com
CONF
  )
done

sql() { psql -X -q -At -v ON_ERROR_STOP=1 -h 127.0.0.1 -p "$(cat "$FAKE/$1-db-1.port")" -U socrates -d "${3:-socrates}" -c "$2"; }
on() {
  local side=$1 script=$2 status=0
  shift 2
  FAILOVER_ETC=$FAKE/$side/etc FAILOVER_STATE=$FAKE/$side/state "$root/$script" "$@" >"$FAKE/out" 2>&1 || status=$?
  cat "$FAKE/out" >>"$FAKE/all.log"
  return "$status"
}
status_of() {
  local status=0
  "$@" || status=$?
  echo "$status"
}
watch_ticks() {
  local i
  for ((i = 0; i < $1; i++)); do on vm vm/watch.sh drill || true; done
}
origin() { cat "$FAKE/origin"; }
running() { [[ -e $FAKE/$1.running ]]; }
stopped() { ! running "$1"; }
output_has() { grep -q -- "$1" "$FAKE/out"; }
vm_state() { [[ -e $FAKE/vm/state/drill/$1 ]]; }
no_vm_state() { ! vm_state "$1"; }
mails() { find "$FAKE/mail" -type f | wc -l; }
same() { [[ $1 == "$2" ]] || { echo "預期 $2，得到 $1" >>"$FAKE/out"; false; }; }
primary_down() { rm -f "$FAKE/primary-app-1.running" "$FAKE/primary-cloudflared-1.running"; }
primary_up() { touch "$FAKE/primary-app-1.running" "$FAKE/primary-cloudflared-1.running"; }

sql primary 'CREATE DATABASE socrates' postgres
sql primary "CREATE TABLE users (id int PRIMARY KEY, name text);
  CREATE TABLE messages (id int PRIMARY KEY, body text);
  CREATE TABLE _sqlx_migrations (version bigint PRIMARY KEY);
  CREATE TABLE maintenance_mode (enabled boolean NOT NULL, updated_at timestamptz DEFAULT now(), updated_by int);
  INSERT INTO maintenance_mode VALUES (true);
  INSERT INTO _sqlx_migrations VALUES (1);
  INSERT INTO users VALUES (1, '甲'), (2, '乙')"

# ---- 同步 ----
check 'dry-run 同步成功' on primary primary/sync-push.sh drill --dry-run
check 'dry-run 不推送' no_vm_state restored
check '第一次同步' on primary primary/sync-push.sh drill
check 'VM 資料與主站相同' same "$(sql vm 'SELECT count(*) FROM users')" 2
# 內容完整、但建立時間不比現有的新
pg_dump -Fc -h 127.0.0.1 -p "$(cat "$FAKE/primary-db-1.port")" -U socrates -d socrates >"$FAKE/old.dump"
old_dump() {
  printf 'SOCRATES-DUMP %s %s %s\n' "$(sed -n 's/^created=//p' "$FAKE/vm/state/drill/restored")" \
    "$(sha256sum "$FAKE/old.dump" | cut -d' ' -f1)" "$(stat -c %s "$FAKE/old.dump")"
  cat "$FAKE/old.dump"
}
check '不比現有新的 dump 被拒' same "$(old_dump | status_of on vm vm/receive.sh drill)" 1
check '拒絕的原因是時間' output_has '不比目前的新'
check '壞掉的 dump 被拒' same "$(printf 'SOCRATES-DUMP 99 %064d 3\nabc' 0 | status_of on vm vm/receive.sh drill)" 1
check '拒絕的原因是雜湊' output_has '雜湊不符'
check '被拒後 VM 資料還在' same "$(sql vm 'SELECT count(*) FROM users')" 2
sql primary 'CREATE TABLE keep AS TABLE users; DELETE FROM users'
check '主站資料庫空的時候不同步' same "$(status_of on primary primary/sync-push.sh drill)" 1
sql primary 'INSERT INTO users TABLE keep; DROP TABLE keep'
chmod 644 "$FAKE/vm/etc/drill/cf"
check '秘密檔權限太寬時拒絕' same "$(status_of on vm vm/standbyctl.sh drill enable-auto)" 1
chmod 600 "$FAKE/vm/etc/drill/cf"

# ---- 不該接手 ----
primary_down
watch_ticks 4
check '自動接手停用時不接手' same "$(origin)" primary.example
check '停用時寄一封信' same "$(mails)" 1
primary_up
watch_ticks 1
check '開啟自動接手' on vm vm/standbyctl.sh drill enable-auto

primary_down
watch_ticks 2
primary_up
watch_ticks 1
primary_down
watch_ticks 2
check '短暫斷線不接手（測試 A）' same "$(origin)" primary.example
touch "$FAKE/primary-app-1.running"
watch_ticks 4
check '只有公開網址失敗時不接手' same "$(origin)" primary.example

primary_down
touch "$FAKE/net-down"
watch_ticks 5
check 'VM 自己斷網時不接手' same "$(origin)" primary.example
check 'VM 斷網時不累計次數' no_vm_state streak
rm "$FAKE/net-down"
watch_ticks 1
check '網路恢復後從頭計算' same "$(origin)" primary.example

restored=$FAKE/vm/state/drill/restored
cp "$restored" "$FAKE/restored.bak"
sed -i "s/^created=.*/created=$(($(date +%s) - 3700))/" "$restored"
before=$(mails)
watch_ticks 5
check 'dump 超過 60 分鐘不接手' same "$(origin)" primary.example
check 'dump 太舊只寄一封信' same "$(mails)" $((before + 1))
cp "$FAKE/restored.bak" "$restored"

echo other.example >"$FAKE/origin"
watch_ticks 1
check 'custom origin 不是預期值時不更改' same "$(origin)" other.example
echo primary.example >"$FAKE/origin"

echo vm-app-1 >"$FAKE/broken"
watch_ticks 1
check 'VM 的 app 起不來時不切換' same "$(origin)" primary.example
check 'app 起不來時退回待命' no_vm_state takeover.lock
rm "$FAKE/broken"

: >"$FAKE/docker.log"
rm -f "$FAKE/vm/state/drill/streak"
watch_ticks 2
check 'dry-run 監看' on vm vm/watch.sh drill --dry-run
check 'dry-run 接手' on vm vm/takeover.sh drill --dry-run
check 'dry-run 不切換' same "$(origin)" primary.example
check 'dry-run 不上鎖' no_vm_state takeover.lock
check 'dry-run 不啟動 app' stopped vm-app-1

# ---- 接手中斷後接續 ----
printf 'phase=starting\nmode=auto\nstarted=1\ndump=1\n' >"$FAKE/vm/state/drill/takeover.lock"
primary_up
watch_ticks 1
check '接手到一半主站恢復時放棄' no_vm_state takeover.lock
check '放棄後不切換' same "$(origin)" primary.example
check '放棄後 app 停止' stopped vm-app-1
primary_down
watch_ticks 2

# ---- 接手（測試 B）：PATCH 的回應遺失也要能確認成功 ----
touch "$FAKE/cf-patch-lost"
before=$(mails)
watch_ticks 1
rm "$FAKE/cf-patch-lost"
check '自動接手後指向 VM' same "$(origin)" standby.example
check 'VM app 已啟動' running vm-app-1
check '接手後維護模式關閉' same "$(sql vm 'SELECT enabled FROM maintenance_mode')" f
check '寄出接手通知' same "$(mails)" $((before + 1))
sql vm "INSERT INTO messages VALUES (1, '接手後的訊息')"
watch_ticks 2
check '接手後不重複寄信' same "$(mails)" $((before + 1))

# ---- 防止兩邊同時寫入（測試 C）----
primary_up
sql primary "INSERT INTO messages VALUES (99, '只在主站的訊息')"
check '接手後主站的同步正常結束' on primary primary/sync-push.sh drill
check 'VM 拒收同步' output_has '拒收'
check 'VM 資料沒有被蓋掉' same "$(sql vm 'SELECT id FROM messages')" 1
touch "$FAKE/cf-down"
check 'Cloudflare 讀不到時保險不動作' same "$(status_of on primary primary/fence.sh drill)" 1
check 'cloudflared 還在執行' running primary-cloudflared-1
rm "$FAKE/cf-down"
check 'dry-run 保險' on primary primary/fence.sh drill --dry-run
check 'dry-run 沒有停 cloudflared' running primary-cloudflared-1
before=$(mails)
check '保險執行' on primary primary/fence.sh drill
check '保險停掉 cloudflared' stopped primary-cloudflared-1
touch "$FAKE/primary-cloudflared-1.running"
check '保險第二輪' on primary primary/fence.sh drill
check '被帶起來會再停掉' stopped primary-cloudflared-1
check '保險只寄一封信' same "$(mails)" $((before + 1))

# ---- 切回（測試 D）----
check 'dry-run 切回' on primary primary/failback.sh drill --dry-run
check 'dry-run 切回不改 Cloudflare' same "$(origin)" standby.example
check 'dry-run 切回不凍結 VM' same "$(sql vm 'SHOW default_transaction_read_only')" off
check '沒有 --yes 且沒有輸入時取消' same "$(status_of on primary primary/failback.sh drill </dev/null)" 1

echo primary-app-1 >"$FAKE/broken"
check '主站起不來時切回失敗' same "$(status_of on primary primary/failback.sh drill --yes)" 1
rm "$FAKE/broken"
check '失敗後仍指向 VM' same "$(origin)" standby.example
check '失敗後 VM app 在執行' running vm-app-1
check '失敗後 VM 可以寫入' sql vm "INSERT INTO messages VALUES (2, '切回失敗後的訊息')"
check '失敗後 VM 維護模式關閉' same "$(sql vm 'SELECT enabled FROM maintenance_mode')" f
check '失敗後主站 cloudflared 停著' stopped primary-cloudflared-1

echo primary-cloudflared-1 >"$FAKE/broken"
check '切換後公開網址不通時切回失敗' same "$(status_of on primary primary/failback.sh drill --yes)" 1
rm "$FAKE/broken"
check '已切換後失敗會指回 VM' same "$(origin)" standby.example
check '已切換後失敗 VM app 在執行' running vm-app-1
check '已切換後失敗 VM 可以寫入' sql vm "INSERT INTO messages VALUES (4, '第二次失敗後的訊息')"

check '切回成功' on primary primary/failback.sh drill --yes
check '切回後指向主站' same "$(origin)" primary.example
check 'VM 的訊息都搬回主站' same "$(sql primary "SELECT string_agg(id::text, ',' ORDER BY id) FROM messages")" 1,2,4
check '主站維護模式關閉' same "$(sql primary 'SELECT enabled FROM maintenance_mode')" f
check '主站可以寫入' sql primary "INSERT INTO messages VALUES (3, '切回後')"
preserved=$(sql primary "SELECT datname FROM pg_database WHERE datname LIKE 'socrates_pre_failover_%' ORDER BY 1 LIMIT 1" postgres)
check '主站原本的資料庫保留' same "$(sql primary 'SELECT id FROM messages' "$preserved")" 99
check 'VM app 停止' stopped vm-app-1
check 'VM 解除鎖定' no_vm_state takeover.lock
check 'VM 已收到切回後的同步' vm_state restored
check '主站 cloudflared 執行中' running primary-cloudflared-1
check '切回後保險不動作' on primary primary/fence.sh drill
check '切回後 cloudflared 沒有被停' running primary-cloudflared-1

# ---- 演練主站 ----
check 'dry-run 載入資料' on primary primary/drill-site.sh drill seed --file "$FAKE/old.dump" --dry-run
check 'dry-run 沒有動到資料' same "$(sql primary 'SELECT count(*) FROM messages')" 4
check '載入資料' on primary primary/drill-site.sh drill seed --file "$FAKE/old.dump"
check '載入後是 dump 的內容' same "$(sql primary 'SELECT count(*) FROM messages')" 0
check '來源不能是演練資料庫自己' same "$(status_of on primary primary/drill-site.sh drill seed --from primary-db-1)" 1
sed -i 's/^COMPOSE_PROJECT=.*/COMPOSE_PROJECT=socrates-ntnu/; s/^DB_CONTAINER=.*/DB_CONTAINER=socrates-ntnu-db-1/' "$FAKE/primary/etc/drill/failover.conf"
check '拒絕操作正式的 compose 專案' same "$(status_of on primary primary/drill-site.sh drill up)" 1
check '拒絕的原因是專案名稱' output_has '不能是 socrates-ntnu'

# ---- 信件與秘密 ----
check '信件標題與內文可以解碼' python3 - "$FAKE/mail" <<'PY'
import email
import email.policy
import pathlib
import sys

mails = [email.message_from_bytes(p.read_bytes(), policy=email.policy.default) for p in sorted(pathlib.Path(sys.argv[1]).iterdir())]
subjects = [m["Subject"] for m in mails]
assert "[備援 drill] VM 已接手" in subjects, subjects
assert "[備援 drill] 已切回主站" in subjects, subjects
assert all("主機：" in m.get_content() for m in mails)
PY
check '輸出與 docker 指令沒有秘密' bash -c "! grep -rqE 'token-[ab]|p\"a' '$FAKE/all.log' '$FAKE/docker.log' '$FAKE/vm/state' '$FAKE/primary/state'"

echo "全部通過：$passed 項"
