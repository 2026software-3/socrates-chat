# shellcheck shell=bash
# 備援腳本共用函式。由 vm/ 與 primary/ 的腳本 source，不直接執行。
# 秘密只從檔案讀，經 curl 的 -K（行程替換）傳入，不出現在命令列、日誌或環境變數。

FAILOVER_ETC=${FAILOVER_ETC:-/etc/socrates-failover}
FAILOVER_STATE=${FAILOVER_STATE:-/var/lib/socrates-failover}
FAILOVER_ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
DRY_RUN=${DRY_RUN:-0}
# receive.sh 與 sync-push.sh 之間的約定
# shellcheck disable=SC2034
EXIT_REFUSED=75

umask 077

log() { printf '%s\n' "$*" >&2; }
die() {
  log "錯誤：$*"
  exit 1
}

# 會改變狀態的指令一律經過 run；dry-run 只印出來。
run() {
  if ((DRY_RUN)); then
    log "[dry-run] $*"
  else
    "$@"
  fi
}

require_cmds() {
  local c
  for c in "$@"; do
    command -v "$c" >/dev/null || die "缺少指令 $c"
  done
}

# ---- 設定 ----

require_private() {
  local file=$1 mode owner
  [[ -f $file && -r $file ]] || die "讀不到檔案 $file"
  mode=$(stat -Lc %a "$file")
  owner=$(stat -Lc %u "$file")
  ((8#$mode & 8#077)) && die "$file 的權限是 $mode，要改成 600"
  [[ $owner == 0 || $owner == "$(id -u)" ]] || die "$file 的擁有者必須是 root 或目前使用者"
}

load_conf() {
  local instance=${1:-}
  [[ $instance =~ ^[a-z0-9-]+$ ]] || die "執行個體名稱只能用小寫英數字與連字號，例如 drill"
  INSTANCE=$instance
  CONF_DIR=$FAILOVER_ETC/$instance
  STATE_DIR=$FAILOVER_STATE/$instance
  require_private "$CONF_DIR/failover.conf"
  # shellcheck source=/dev/null
  source "$CONF_DIR/failover.conf"
  need HOSTNAME_PUBLIC ZONE_ID PRIMARY_ORIGIN STANDBY_ORIGIN CF_TOKEN_FILE DB_CONTAINER
  [[ $PRIMARY_ORIGIN != "$STANDBY_ORIGIN" ]] || die "PRIMARY_ORIGIN 與 STANDBY_ORIGIN 不能相同"
  CF_API_BASE=${CF_API_BASE:-https://api.cloudflare.com/client/v4}
  DB_USER=${DB_USER:-socrates}
  DB_NAME=${DB_NAME:-socrates}
  PUBLIC_READY_URL=${PUBLIC_READY_URL:-https://$HOSTNAME_PUBLIC/ready}
  [[ $DB_NAME =~ ^[a-z_][a-z0-9_]*$ && $DB_USER =~ ^[a-z_][a-z0-9_]*$ ]] || die "DB_NAME 或 DB_USER 格式不對"
  [[ -d $STATE_DIR && -w $STATE_DIR ]] || die "狀態目錄 $STATE_DIR 不存在或不能寫入（先跑 install.sh）"
}

need() {
  local v
  for v in "$@"; do
    [[ -n ${!v:-} ]] || die "$CONF_DIR/failover.conf 沒有設定 $v"
  done
}

read_secret() {
  local value
  require_private "$1"
  value=$(tr -d '\r\n' <"$1")
  [[ -n $value ]] || die "$1 是空的"
  printf '%s' "$value"
}

# ---- 狀態檔（KEY=VALUE，一行一項；以改名取代，不會留下寫到一半的內容）----

write_state() {
  local name=$1 tmp
  shift
  if ((DRY_RUN)); then
    log "[dry-run] 寫入狀態 $name：$*"
    return 0
  fi
  tmp=$(mktemp "$STATE_DIR/.$name.XXXXXX")
  printf '%s\n' "$@" >"$tmp"
  sync "$tmp"
  mv "$tmp" "$STATE_DIR/$name"
}

get_state() {
  [[ -f $STATE_DIR/$1 ]] || return 0
  sed -n "s/^$2=//p" "$STATE_DIR/$1" | head -n 1
}

has_state() { [[ -e $STATE_DIR/$1 ]]; }

clear_state() {
  local name
  for name in "$@"; do run rm -f "$STATE_DIR/$name"; done
}

# 同一台機器上會改資料庫或接手狀態的操作互斥。
take_op_lock() {
  exec 9>"$STATE_DIR/op.lock"
  flock -w "${1:-300}" 9 || die "另一個備援操作還在執行"
}

# 暫停標記有時效：切回腳本中途被砍掉時，第二道保險不會永遠停用。
is_paused() {
  local at now
  at=$(get_state paused at)
  now=$(date +%s)
  [[ -n $at ]] && ((now - at < ${PAUSE_MAX_SECONDS:-7200}))
}

# ---- 健康檢查 ----

http_ready() {
  local code
  code=$(curl -s -o /dev/null -w '%{http_code}' --connect-timeout 5 --max-time "${PROBE_TIMEOUT:-10}" "$1") || return 1
  [[ $code == 200 ]]
}

wait_ready() {
  local url=$1 deadline=$((SECONDS + $2))
  until http_ready "$url"; do
    ((SECONDS < deadline)) || return 1
    sleep 2
  done
}

# ---- Cloudflare 自訂主機名 ----

cf_api() {
  local method=$1 path=$2 body=${3:-} token response
  token=$(read_secret "$CF_TOKEN_FILE") || return 1
  [[ $token =~ ^[A-Za-z0-9._-]+$ ]] || {
    log "Cloudflare token 檔案的格式不對"
    return 1
  }
  local args=(-sS --connect-timeout 5 --max-time 20 -X "$method")
  [[ -z $body ]] || args+=(-H 'Content-Type: application/json' --data "$body")
  response=$(curl "${args[@]}" -K <(printf 'header = "Authorization: Bearer %s"\n' "$token") "$CF_API_BASE$path") || return 1
  if ! jq -e '.success == true' >/dev/null 2>&1 <<<"$response"; then
    log "Cloudflare API 失敗：$(jq -r '[.errors[]? | "\(.code) \(.message)"] | join("; ")' 2>/dev/null <<<"$response" || echo '回應不是 JSON')"
    return 1
  fi
  printf '%s' "$response"
}

# 輸出「<id> <custom origin>」；沒有設定 custom origin 時第二欄是 -
cf_lookup() {
  local response
  response=$(cf_api GET "/zones/$ZONE_ID/custom_hostnames?hostname=$HOSTNAME_PUBLIC") || return 1
  jq -er --arg h "$HOSTNAME_PUBLIC" \
    '[.result[] | select(.hostname == $h)] | if length == 1 then .[0] | "\(.id) \(.custom_origin_server // "" | if . == "" then "-" else . end)" else error("not found") end' \
    <<<"$response" 2>/dev/null || {
    log "Cloudflare 上找不到自訂主機名 $HOSTNAME_PUBLIC"
    return 1
  }
}

cf_origin() {
  local found
  found=$(cf_lookup) || return 1
  printf '%s' "${found#* }"
}

# 改完再讀一次確認；PATCH 逾時但其實成功時，重試會發現已經是目標值。
cf_set_origin() {
  local target=$1 found attempt
  for attempt in 1 2 3 4 5; do
    if found=$(cf_lookup); then
      [[ ${found#* } == "$target" ]] && return 0
      if ((DRY_RUN)); then
        log "[dry-run] 把 $HOSTNAME_PUBLIC 的 custom origin 從 ${found#* } 改成 $target"
        return 0
      fi
      cf_api PATCH "/zones/$ZONE_ID/custom_hostnames/${found%% *}" \
        "$(jq -nc --arg o "$target" '{custom_origin_server: $o}')" >/dev/null || true
      found=$(cf_lookup) && [[ ${found#* } == "$target" ]] && return 0
    fi
    log "第 $attempt 次改 custom origin 沒有成功"
    sleep "${CF_RETRY_SECONDS:-5}"
  done
  return 1
}

# ---- 通知信（先放進 outbox，寄成功才刪；網路不通時下一輪再寄）----

mime_header() {
  local text=$1 out=''
  while [[ -n $text ]]; do
    out+="${out:+$'\n '}=?UTF-8?B?$(printf '%s' "${text:0:12}" | base64 -w 0)?="
    text=${text:12}
  done
  printf '%s' "$out"
}

send_mail() {
  local file=$1 subject credentials='' args
  subject=$(head -n 1 "$file")
  args=(-sS --connect-timeout 10 --max-time 60 --url "$SMTP_URL" --mail-from "$MAIL_FROM" --mail-rcpt "$MAIL_TO" -T -)
  [[ ${SMTP_REQUIRE_TLS:-true} == true ]] && args+=(--ssl-reqd)
  if [[ -n ${SMTP_CREDENTIALS_FILE:-} ]]; then
    credentials=$(read_secret "$SMTP_CREDENTIALS_FILE") || return 1
    credentials=${credentials//\\/\\\\}
    credentials=${credentials//\"/\\\"}
  fi
  {
    printf 'From: <%s>\nTo: <%s>\nSubject: %s\nDate: %s\n' \
      "$MAIL_FROM" "$MAIL_TO" "$(mime_header "$subject")" "$(LC_ALL=C date -R)"
    printf 'MIME-Version: 1.0\nContent-Type: text/plain; charset=utf-8\nContent-Transfer-Encoding: base64\n\n'
    tail -n +2 "$file" | base64
  } | sed 's/$/\r/' |
    curl "${args[@]}" -K <([[ -z $credentials ]] || printf 'user = "%s"\n' "$credentials") >/dev/null
}

flush_outbox() {
  local file
  ((DRY_RUN)) && return 0
  [[ -d $STATE_DIR/outbox ]] || return 0
  (
    flock -n 8 || exit 0
    for file in "$STATE_DIR"/outbox/*.mail; do
      [[ -e $file ]] || continue
      if (send_mail "$file"); then
        rm -f "$file"
      else
        log "通知信寄送失敗，留在 outbox 下次再寄"
        break
      fi
    done
  ) 8>"$STATE_DIR/outbox.lock"
}

notify() {
  local subject="[備援 $INSTANCE] $1" body=$2
  log "$subject"
  if ((DRY_RUN)); then
    log "[dry-run] 寄信：$body"
    return 0
  fi
  if [[ -z ${SMTP_URL:-} || -z ${MAIL_FROM:-} || -z ${MAIL_TO:-} ]]; then
    log "沒有設定寄信（SMTP_URL、MAIL_FROM、MAIL_TO），略過"
    return 0
  fi
  mkdir -p "$STATE_DIR/outbox"
  printf '%s\n%s\n\n主機：%s\n時間：%s\n' "$subject" "$body" "$(uname -n)" "$(date '+%F %T %Z')" \
    >"$STATE_DIR/outbox/.new"
  mv "$STATE_DIR/outbox/.new" "$STATE_DIR/outbox/$(date +%s%N).mail"
  flush_outbox
}

# 同一個狀況只寄一次；狀況解除時以 clear_state "notified.<key>" 重設。
notify_once() {
  local key=$1
  shift
  has_state "notified.$key" && return 0
  notify "$@"
  write_state "notified.$key" "at=$(date +%s)"
}

# ---- 資料庫（都在容器內以本機 socket 連線）----

db_psql() {
  local db=$1
  shift
  docker exec -i "$DB_CONTAINER" psql -X -q -At -v ON_ERROR_STOP=1 -U "$DB_USER" -d "$db" "$@"
}

db_wait() {
  local deadline=$((SECONDS + 60))
  # 用 TCP 檢查：postgres 映像第一次初始化時的暫時伺服器只聽 socket，不能算就緒。
  until docker exec "$DB_CONTAINER" pg_isready -q -h 127.0.0.1 -U "$DB_USER" -d postgres; do
    ((SECONDS < deadline)) || return 1
    sleep 1
  done
}

db_exists() { [[ $(db_psql postgres -c "SELECT 1 FROM pg_database WHERE datname = '$1'") == 1 ]]; }

db_disconnect() {
  db_psql postgres -c "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = '$1' AND pid <> pg_backend_pid()" >/dev/null
}

# 把 dump 還原到全新的資料庫，不碰現有的資料庫。
db_restore_new() {
  local db=$1 file=$2
  db_psql postgres -c "DROP DATABASE IF EXISTS $db WITH (FORCE)" -c "CREATE DATABASE $db OWNER $DB_USER" || return 1
  docker exec -i "$DB_CONTAINER" pg_restore --no-owner --no-privileges --exit-on-error -U "$DB_USER" -d "$db" <"$file"
}

# 空的資料庫也會讓 /ready 回 200，所以要看內容。
db_has_data() {
  local n
  n=$(db_psql "$1" -c 'SELECT CASE WHEN EXISTS (SELECT 1 FROM _sqlx_migrations) THEN (SELECT count(*) FROM users) ELSE 0 END') || return 1
  ((n > 0))
}

# 每張資料表的筆數，一行一張。
db_counts() {
  db_psql "$1" -c "SELECT c.relname || '=' || (xpath('/row/n/text()', query_to_xml(format('SELECT count(*) AS n FROM public.%I', c.relname), false, true, '')))[1]::text
    FROM pg_class c WHERE c.relnamespace = 'public'::regnamespace AND c.relkind = 'r' ORDER BY 1"
}

db_dump() {
  docker exec "$DB_CONTAINER" pg_dump -Fc --no-owner --no-privileges -U "$DB_USER" -d "$1"
}

# ---- dump 傳輸格式：第一行是標頭（建立時間、SHA256、大小），之後是內容 ----

dump_send() {
  local file=$1 created=$2
  printf 'SOCRATES-DUMP %s %s %s\n' "$created" "$(sha256sum "$file" | cut -d' ' -f1)" "$(stat -c %s "$file")"
  cat "$file"
}

# 從 stdin 收到 $1，成功時把建立時間放進 DUMP_CREATED。
dump_recv() {
  local out=$1 header magic sum size
  IFS= read -r -t 60 header || {
    log "沒有收到 dump 標頭"
    return 1
  }
  read -r magic DUMP_CREATED sum size <<<"$header"
  [[ $magic == SOCRATES-DUMP && $DUMP_CREATED =~ ^[0-9]{1,12}$ && $sum =~ ^[0-9a-f]{64}$ && $size =~ ^[0-9]{1,12}$ ]] || {
    log "dump 標頭格式不對"
    return 1
  }
  timeout "${TRANSFER_TIMEOUT:-600}" head -c "$size" >"$out" || return 1
  [[ $(stat -c %s "$out") == "$size" && $(sha256sum "$out" | cut -d' ' -f1) == "$sum" ]] || {
    log "dump 不完整或雜湊不符"
    return 1
  }
}

# ---- compose（VM 與演練主站共用 compose/site.yml）----

dc() {
  need COMPOSE_PROJECT APP_IMAGE APP_PORT EDGE_SUBNET APP_ENV_FILE DB_ENV_FILE TUNNEL_TOKEN_FILE CLOUDFLARED_IMAGE
  # 演練與備援絕不操作現有的正式與 staging 專案。
  [[ $COMPOSE_PROJECT != socrates-ntnu && $COMPOSE_PROJECT != socrates-staging ]] || die "COMPOSE_PROJECT 不能是 $COMPOSE_PROJECT"
  require_private "$APP_ENV_FILE"
  require_private "$DB_ENV_FILE"
  require_private "$TUNNEL_TOKEN_FILE"
  local files=(-f "$FAILOVER_ROOT/compose/site.yml") tunnel_uid
  tunnel_uid=$(stat -Lc %u "$TUNNEL_TOKEN_FILE")
  [[ -z ${TAILNET_BIND:-} ]] || files+=(-f "$FAILOVER_ROOT/compose/tailnet-port.yml")
  APP_IMAGE=$APP_IMAGE APP_PORT=$APP_PORT EDGE_SUBNET=$EDGE_SUBNET APP_ENV_FILE=$APP_ENV_FILE \
    DB_ENV_FILE=$DB_ENV_FILE TUNNEL_TOKEN_FILE=$TUNNEL_TOKEN_FILE CLOUDFLARED_IMAGE=$CLOUDFLARED_IMAGE \
    TUNNEL_UID=$tunnel_uid TAILNET_BIND=${TAILNET_BIND:-} \
    docker compose -p "$COMPOSE_PROJECT" "${files[@]}" "$@"
}
