#!/usr/bin/env bash
# 把腳本與 systemd unit 裝到本機。只複製檔案與建目錄，不啟用 timer、不啟動容器。
#   sudo ./install.sh vm <執行個體> [--dry-run]
#   sudo ./install.sh primary <執行個體> --user <能用 docker 的帳號> [--dry-run]
set -euo pipefail
umask 022

usage() {
  sed -n '3,4s/^# *//p' "$0" >&2
  exit 2
}
role=${1:-} instance=${2:-}
shift 2 || usage
user=root dry_run=0
while (($#)); do
  case $1 in
    --user) user=${2:-} && shift ;;
    --dry-run) dry_run=1 ;;
    *) usage ;;
  esac
  shift || usage
done
[[ $instance =~ ^[a-z0-9-]+$ ]] || usage
id "$user" >/dev/null || exit 1
case $role in
  vm) units=(watch) ;;
  primary)
    units=(sync fence)
    [[ $user != root ]] || usage
    ;;
  *) usage ;;
esac

run() {
  if ((dry_run)); then echo "[dry-run] $*"; else "$@"; fi
}
((dry_run)) || ((EUID == 0)) || {
  echo "要用 root 執行" >&2
  exit 1
}

src=$(cd "$(dirname "$0")" && pwd)
dest=/opt/socrates-failover
group=$(id -gn "$user")

run install -d -m 755 "$dest" "$dest/lib" "$dest/vm" "$dest/primary" "$dest/compose"
run install -m 644 "$src"/lib/*.sh "$dest/lib/"
run install -m 755 "$src"/vm/*.sh "$dest/vm/"
run install -m 755 "$src"/primary/*.sh "$dest/primary/"
run install -m 644 "$src"/compose/*.yml "$dest/compose/"

run install -d -m 755 /etc/socrates-failover /var/lib/socrates-failover
run install -d -m 700 -o "$user" -g "$group" "/etc/socrates-failover/$instance" "/var/lib/socrates-failover/$instance"

for unit in "${units[@]}"; do
  run install -m 644 "$src/systemd/socrates-failover-$unit@.service" "$src/systemd/socrates-failover-$unit@.timer" /etc/systemd/system/
  if [[ $user != root ]]; then
    dropin=/etc/systemd/system/socrates-failover-$unit@$instance.service.d
    run install -d -m 755 "$dropin"
    if ((dry_run)); then
      echo "[dry-run] $dropin/user.conf：User=$user"
    else
      printf '[Service]\nUser=%s\n' "$user" >"$dropin/user.conf"
    fi
  fi
done
run systemctl daemon-reload

echo "已安裝到 $dest。設定檔放 /etc/socrates-failover/$instance/，timer 還沒啟用，步驟見 README。"
