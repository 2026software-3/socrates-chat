# 備援 VM（演練與 12/30 啟用）

msi_cubi 是主站，Google Cloud 的 e2-medium（asia-east1）是備援，兩台經 tailnet 互通。完整設計見 Claude Doc「Google Cloud VM 備援計畫」第 5–7 節。

演練與正式啟用用同一份腳本，差別只在設定檔。每組設定是一個「執行個體」，放在 `/etc/socrates-failover/<執行個體>/`；下面以 `drill` 為例。

## 運作方式

| 元件 | 在哪裡 | 做什麼 |
| --- | --- | --- |
| `primary/sync-push.sh` | msi_cubi，每 5 分鐘 | `pg_dump` 後經 SSH 推到 VM。主站資料庫沒有使用者時不推 |
| `vm/receive.sh` | VM，由上一項呼叫 | 驗證雜湊、還原到旁邊的資料庫、確認有內容才換上。VM 接手後拒收 |
| `vm/watch.sh` | VM，每 30 秒 | 檢查 tailnet 與公開網址的 `/ready`；兩邊連續失敗滿 10 次且滿 300 秒才接手 |
| `vm/takeover.sh` | VM，自動或人工 | 上鎖 → 啟動 app → Cloudflare 改指向 VM → 寄信。中斷後會接續 |
| `primary/fence.sh` | msi_cubi，每分鐘 | Cloudflare 已指向 VM 時停掉本機 cloudflared 並寄信 |
| `primary/failback.sh` | msi_cubi，人工 | 把 VM 的資料搬回主站，再把 Cloudflare 指回來 |
| `vm/standbyctl.sh` | VM | 查狀態、開關自動接手、切回的個別步驟 |
| `primary/drill-site.sh` | msi_cubi | 獨立的演練主站 |

不接手的情況：VM 連不到 Cloudflare（不列入計算）、dump 超過 60 分鐘（只寄信）、custom origin 不是預期值（只寄信）、自動接手沒有開啟（只寄信）。

所有腳本都有 `--dry-run`：會做唯讀檢查（健康檢查、讀 Cloudflare、讀資料庫），不改任何東西。`compose` 子命令例外，參數直接交給 docker compose。

## 事前準備

1. **Cloudflare**：自訂主機名 `failover-test.ntnu.cc`（或 `failover-test.se3socrateschat.ntnu.cc`）為 Active，custom origin 先指向 `drill-primary.ray-dev.stream`。`drill-primary` 與 `standby` 兩條 tunnel 的 ingress 都是「測試網址 → `http://app:3000`」。測試網址不能有 Worker 路由，否則 custom origin 會被略過。
2. **API token**（只限 `ray-dev.stream` 這個 zone，12/31 到期）：token A 給 VM，權限 SSL and Certificates 編輯；token B 給 msi_cubi，同一項唯讀。
3. **Tailscale ACL**：VM 要能連 msi_cubi 的 TCP **3090**（演練主站的 `/ready`）。Claude Doc 的草稿只放行 3080，那是正式站的埠，兩個都要放行。msi_cubi 要能以 root SSH 到 VM。
4. **Google Cloud**：照 Claude Doc 第 6 節 G1–G4 建 VM。cloud-init 的 `packages` 要多加 `jq`。
5. **兩台主機**都需要 `docker`（含 compose）、`curl`、`jq`、`flock`；msi_cubi 另需 `ssh`。

## 安裝：演練主站（msi_cubi）

`<帳號>` 是能用 docker 的帳號，之後的指令都以它執行。

```bash
sudo ./deploy/failover/install.sh primary drill --user <帳號> --dry-run
sudo ./deploy/failover/install.sh primary drill --user <帳號>
```

在 `/etc/socrates-failover/drill/` 放下列檔案，全部 `chmod 600`（權限太寬時腳本會拒絕執行）：

| 檔案 | 內容 |
| --- | --- |
| `failover.conf` | 由 `config/primary-drill.conf.example` 修改 |
| `app.env` | 由 `config/app.env.example` 修改 |
| `db.env` | 由 `config/db.env.example` 修改 |
| `cloudflare-token` | token B |
| `tunnel-token` | `drill-primary` 的 tunnel token |
| `smtp-credentials` | 一行：`帳號:應用程式密碼` |

### 載入正式資料的複本

演練用正式資料庫的複本（Ray 於 2026-12-22 決定，是「測試只用合成資料」的例外，只適用這次演練）。先在 repo 根目錄登記這次存取，再複製；對正式資料庫只執行唯讀的 `pg_dump`：

```bash
scripts/db-access/db-access.sh --admin <管理者信箱> --reason "備援演練：複製資料庫到演練主站與備援 VM" --record-only
cd /opt/socrates-failover
primary/drill-site.sh drill seed --from socrates-ntnu-db-1 --dry-run
primary/drill-site.sh drill seed --from socrates-ntnu-db-1
primary/drill-site.sh drill up
```

- 複本含真實學生資料，並會同步到 VM。演練結束當天照「清除演練資料」刪除。
- `app.env` 的 `COMPLAINT_TO` 只填維運負責人；`TEACHER_KEY_ENCRYPTION_KEYS` 與正式站相同。
- app 會用複本裡的 AI key 執行背景工作，可能產生費用。
- 測試網址不要給學生：登入的是複本，寫入的內容不會回到正式站。

## 安裝：VM

先把 app 映像與腳本送過去（在 msi_cubi 執行）：

```bash
docker save socrates-ntnu-app:<tag> | gzip | ssh root@socrates-standby 'gunzip | docker load'
tar -C deploy -cz failover | ssh root@socrates-standby 'tar -C /root -xz'
```

第一次 SSH 要手動確認主機金鑰；腳本用 `BatchMode`，不會自動接受。接著在 VM 上：

```bash
/root/failover/install.sh vm drill
```

`/etc/socrates-failover/drill/` 的檔案與上表相同，差別是：`failover.conf` 由 `config/vm.conf.example` 修改、`cloudflare-token` 是 token A、`tunnel-token` 是 `standby` 的。`app.env` 的 `TEACHER_KEY_ENCRYPTION_KEYS` 必須與主站相同。

```bash
cd /opt/socrates-failover
vm/standbyctl.sh drill up       # 只啟動 db 與 cloudflared
vm/standbyctl.sh drill status
```

## 啟用順序

1. msi_cubi：先手動同步一次。

   ```bash
   primary/sync-push.sh drill --dry-run
   primary/sync-push.sh drill
   primary/fence.sh drill --dry-run
   sudo systemctl enable --now socrates-failover-sync@drill.timer socrates-failover-fence@drill.timer
   ```

2. VM：確認 dump 是新的、兩項檢查都成功，最後才開自動接手。

   ```bash
   vm/standbyctl.sh drill status
   vm/watch.sh drill --dry-run
   vm/takeover.sh drill --dry-run
   systemctl enable --now socrates-failover-watch@drill.timer
   vm/standbyctl.sh drill enable-auto
   ```

日誌：`journalctl -u 'socrates-failover-*'`。

## 演練

| 測試 | 操作（msi_cubi） | 預期 |
| --- | --- | --- |
| A 短暫斷線 | `docker stop socrates-drill-cloudflared-1`，3 分鐘後 `docker start` | VM 不接手（tailnet 檢查仍成功） |
| B 自動接手 | `docker stop socrates-drill-cloudflared-1 socrates-drill-app-1` | 5–6 分鐘後測試網址由 VM 服務，收到信 |
| C 防止兩邊寫入 | `docker start` 上述兩個容器 | 1 分鐘內 cloudflared 被停掉並寄信；同步紀錄出現「拒收」 |
| D 切回 | 見下節 | VM 上的測試訊息還在，網址回到主站 |

測試 A 只停 cloudflared，驗證的是「單邊失敗不接手」。要驗證「兩邊都失敗但不到 5 分鐘」，把 app 也一起停 3 分鐘。

## 切回

```bash
primary/failback.sh drill --dry-run
primary/failback.sh drill
```

流程：VM 開維護模式並設唯讀 → 取回 dump → 還原到新資料庫並逐表比對筆數 → 原資料庫改名為 `socrates_pre_failover_<時間>` → 啟動主站 → Cloudflare 指回 → 關維護模式 → VM 回到待命。

- 主站開放寫入之前任何一步失敗，都會讓 VM 恢復服務，可以重跑。
- 「併回」是以 VM 的資料取代主站的資料。只存在主站的最後幾分鐘寫入不會自動合併，留在改名保留的資料庫，要人工處理。
- 保留的資料庫不會自動刪除。
- 正式站切回前，先停用會自動重啟 app 的 watchdog 與自動部署。

## 清除演練資料

演練完成當天執行，VM 關機保留磁碟時也不會留著學生資料。`down -v` 會永久刪除演練的資料庫，執行前先確認專案名稱是演練用的，不是 `socrates-ntnu`。

1. VM：

   ```bash
   vm/standbyctl.sh drill disable-auto
   systemctl disable --now socrates-failover-watch@drill.timer
   vm/standbyctl.sh drill compose down -v
   rm -rf /var/lib/socrates-failover/drill
   ```

2. msi_cubi：

   ```bash
   sudo systemctl disable --now socrates-failover-sync@drill.timer socrates-failover-fence@drill.timer
   primary/drill-site.sh drill compose down -v
   sudo rm -rf /var/lib/socrates-failover/drill
   ```

要重測時，重跑 `install.sh` 與載入步驟。

## 12/30 正式啟用

先確認「清除演練資料」已經做完，`drill` 的 timer 都停用。

接著以 `prod` 重做安裝與啟用：

- msi_cubi：`config/primary-prod.conf.example`。容器由既有的正式 compose 管理，不需要 `app.env`、`db.env`、`tunnel-token`，也不使用 `drill-site.sh`。
- VM：`vm.conf.example` 改 `HOSTNAME_PUBLIC`、`PRIMARY_ORIGIN=socrates.ray-dev.stream`、`PRIMARY_READY_URL=http://100.71.164.60:3080/ready`、`COMPOSE_PROJECT=socrates-standby-prod`；`app.env` 的 `APP_BASE_URL` 與 SMTP 換回正式值。
- `standby` tunnel 的 ingress 加上正式網址。正式網址若有 Worker 路由，接手前必須先移除，腳本不處理 Worker。
- 保險停掉的 `socrates-ntnu-cloudflared-1` 也服務 staging 與備用網址，接手後兩者會離線到切回為止。

## 收尾

依序執行：VM `disable-auto`、停用所有 timer、確認 Cloudflare 指向主站、撤銷兩把 token、確認「清除演練資料」已做完、刪除 `/etc/socrates-failover` 與 `/var/lib/socrates-failover`。VM 與 Google Cloud 資源照 Claude Doc 第 9 節刪除。

## 測試

```bash
deploy/failover/tests/test-failover.sh
uvx --from shellcheck-py shellcheck -x -P SCRIPTDIR deploy/failover/install.sh deploy/failover/{lib,vm,primary,tests}/*.sh deploy/failover/tests/fake-{docker,ssh}
```

測試用真的 PostgreSQL 16 跑同步、接手、保險與切回；docker、ssh、Cloudflare 與 SMTP 是假的。

## 演練時要確認

- Cloudflare 只送 `custom_origin_server` 的 PATCH 是否如預期，以及 token 權限名稱。
- 改 custom origin 後多久生效（`PROPAGATION_SECONDS` 預設 30 秒）。
- 經 tunnel 的 Host、Google 登入、SSE 與 WebSocket。
- Tailscale SSH 能否讓 systemd 服務以 `<帳號>` 非互動登入 VM 的 root；ACL 的 SSH 規則若是 `check` 會要求瀏覽器驗證，要用 `accept`。
- dump、還原與實際接手花的時間；dump 超過 1 分鐘時把 `socrates-failover-sync@.timer` 改成每 10 分鐘。
