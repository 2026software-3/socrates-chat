#!/usr/bin/env bash
# msi_cubi：第二道保險（systemd timer 每分鐘）。Cloudflare 已改指向 VM 時停掉本機的 cloudflared 並寄信。
# 只停、不會自己開回來；由 failback.sh 或人工切回後才重開。
# 讀不到 Cloudflare 時什麼都不做：無法判斷時停掉會讓兩邊都離線。
set -euo pipefail
# shellcheck source=../lib/common.sh
source "$(dirname "$(readlink -f "$0")")/../lib/common.sh"

usage() { die "用法：fence.sh <執行個體> [--dry-run]"; }
instance=${1:-}
shift || usage
while (($#)); do
  case $1 in
    --dry-run) DRY_RUN=1 ;;
    *) usage ;;
  esac
  shift
done

require_cmds docker curl jq flock
load_conf "$instance"
need CLOUDFLARED_CONTAINER
flush_outbox

if is_paused; then
  log "切回進行中，略過"
  exit 0
fi

origin=$(cf_origin) || die "讀不到 custom origin，這一輪不動作"
if [[ $origin != "$STANDBY_ORIGIN" ]]; then
  if has_state fenced; then
    clear_state fenced notified.fenced
    log "Cloudflare 已指回主站，解除保險。cloudflared 不會自動重開。"
  fi
  exit 0
fi

running=$(docker inspect -f '{{.State.Running}}' "$CLOUDFLARED_CONTAINER") || die "找不到容器 $CLOUDFLARED_CONTAINER"
# 每一輪都檢查：重開機或部署可能把它帶起來。
[[ $running != true ]] || run docker stop "$CLOUDFLARED_CONTAINER" >/dev/null
has_state fenced || write_state fenced "at=$(date +%s)"
notify_once fenced "已停掉主站的 cloudflared" "Cloudflare 的 $HOSTNAME_PUBLIC 已指向備援 VM，所以停掉 $CLOUDFLARED_CONTAINER，避免兩邊同時寫入。
同一條 tunnel 上的其他網址也會打不開，直到切回。
主站修好後，執行 primary/failback.sh $instance"
