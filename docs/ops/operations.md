# 維運說明（與部署環境無關的部分）

這份文件記錄各項功能在任何部署上都適用的維運做法：設定、節點管理、資料庫存取與帳號處理。

特定部署（主機、網址、自動部署、備份排程、狀態紀錄）的維運文件放在該部署的分支，不放在 main。例如 NTNU 的正式環境與 staging 寫在 `deploy/msi-cubi-staging` 分支的 `docs/ops/ntnu-ops.md`，`docker-compose.yml` 註解提到的 ntnu-ops.md 也是指那份。這樣 main 與部署分支不會同時改同一份文件，每晚同步就不會在這裡衝突（見 [staging-sync.md](staging-sync.md)）。

功能的維運說明寫在這裡；只跟某個部署有關的內容寫在該部署分支的文件。

下面的指令以 `<project>` 代表 compose 專案名稱，`<公開網址>` 代表部署的對外網址；開發用的專案名稱是 `socrates-chat`。

## 反向代理與停機說明頁（S-16，選用）

`docker-compose.yml` 有一個 `proxy` 服務（profile `proxy`，Pingap，設定在 `docker/proxy/pingap.toml`）。啟用後對外入口改接 `proxy`，再由它轉發到 `app:3000`。後端連不上（容器停掉、重建中、主機剛開機）時，代理回一頁固定的三語說明（穩定時 HTTP 503；剛停掉的約 22 秒內是 504，此期間每個請求要先等 5 秒，「系統維護中，請稍後再試」，不含時間與原因）；後端自己的回應（包含維護模式的 503）原樣轉發。這一層預設沒有啟用。

- `proxy` 只綁 `127.0.0.1:3080`（`PROXY_PORT` 可改），`app` 仍然綁 `127.0.0.1:3000`，所以切換與回退都只是改對外入口指向哪個埠，兩條路可以同時存在。
- 代理刻意不 `depends_on` `app`，也設了 `restart: unless-stopped`：`app` 停著時代理仍在。`curl http://127.0.0.1:3080/proxy-health` 回 200 `ok` 只表示代理活著，與後端無關。
- 代理的存取日誌只有來源位址、方法、路徑（不含查詢字串）、狀態、大小與耗時；不記 Cookie、Referer、User-Agent。例外：代理自己產生錯誤（連不上後端等）時，Pingap 的錯誤日誌會記該請求的 User-Agent（見 S-16）。
- `app` 的位址固定在 `edge` 網路的 `172.29.250.10`，其他容器只從 `172.29.250.128/25` 配置。代理以 `extra_hosts` 把 `app` 對應到這個位址，不查 Docker DNS，所以先啟動代理、或重建 `app` 都不受影響。要改 `app` 的位址時，改 `docker-compose.yml` 的 `ipv4_address`（`extra_hosts` 引用同一個值），再重建兩個容器（`--profile app --profile proxy up -d app proxy`）。
- `default` 網路刻意不宣告網段：宣告後 compose 會判定設定有變而重建它，重建要先停掉接在上面的所有容器（db、cascade…）。從舊版（`app` 固定在 `default` 網路）升級時，第一次套用會重建 `default` 網路，服務會短暫中斷，請挑沒人使用的時段。
- 後端的 `TRUSTED_PROXIES` 要包含 compose 網段（例如 `172.16.0.0/12`，`172.29.250.0/24` 在其中），否則所有人在登入限流與 API 限流眼裡都是同一個來源。

## API 頻率與並發上限

規則與預設值見 [S-08.2 第 3 節](../specs/S-08.2-auth-verification.md)，環境變數見 `.env.example` 的 `API_RATE_*` 與 `API_MAX_CONCURRENT`。修改後要重建 `app` 容器才生效。

- **正常使用者看到「請求過於頻繁」（429 `rate_limited`）**：先確認 `TRUSTED_PROXIES` 包含代理網段。設定正確仍發生在整班同時開頁面時，調高 `API_RATE_IP_BURST`；只有個別帳號發生時，調高 `API_RATE_USER_BURST` 與 `API_RATE_USER_PER_SECOND`。
- **出現「系統忙碌中」（503 `server_busy`）**：同時處理的請求已滿。先看後台「連線池」與請求延遲，通常是資料庫或 CPU 變慢，不是上限太低。
- 被擋下的次數可在 `/api/admin/metrics` 的 HTTP 請求指標依錯誤碼查看。
- 這些上限只防單一來源或單一帳號，大量 IP 的分散式攻擊要靠 Cloudflare。
- **不要在 Cloudflare 擋掉 `/ready`**：備援監控會從公開網址檢查它，擋掉可能誤觸發接管。

### 上線前驗證

1. 在任何有 Docker 的機器上跑 `scripts/verify-proxy.sh`（用假後端）：檢查設定檔、轉發、`X-Forwarded-For`、後端自己的 503 原樣轉發、SSE、WebSocket 升級、大請求，以及後端停掉時的停機頁與回來後的自動恢復。
2. 在部署主機上先不動對外入口，只啟動代理，直接打代理的埠確認它轉得到真的後端：`curl -s http://127.0.0.1:3080/proxy-health` 回 `ok`，`curl -s http://127.0.0.1:3080/ready` 回 `{"status":"ok"}`。
3. SSE 與語音要用真的後端確認：切換後立刻開一場對話（回覆要逐段出現）並試一次語音。
4. 切換後驗證來源 IP：用手機行動網路故意登入失敗一次，`login_failures.ip` 要是手機的公網位址，不是 `172.x`（Docker 閘道）。IPv6 來源會合併成 `/64` 網段。測完刪掉測試紀錄。

出任何問題（回覆不逐段、語音連不上、來源 IP 不對），把對外入口改回 `127.0.0.1:3000` 即可回退，不需要改容器。

### 已知限制

- 代理只在後端連不上或逾時（Pingap 自己產生的 502、503、504）時回停機頁；後端活著但回錯誤（包含它自己回的 502、504）會原樣轉發。
- 一般請求最多等 600 秒、語音 WebSocket 3600 秒；AI 回覆的產生時間上限遠小於此（`AI_TOTAL_TIMEOUT_SECS` 預設 60 秒）；摘要論證樹在背景產生，有自己的上限（`ARGUMENT_TREE_TIMEOUT_SECS` 預設 300 秒，見 `docs/specs/summary-argument-tree.md`）。

## 部署前檢查（含 migration 的版本）

1. **備份**（只讀，不影響執行中的資料庫）。備份含真實使用者資料：不進版控、權限限本人、用完要刪除（`shred -u`）。每日加密備份與保存方式見 [S-09.3 第 3 節](../specs/S-09.3-ops-procedures.md)。

   ```bash
   (umask 077; docker compose -p <project> exec -T db pg_dump -U socrates -d socrates --no-owner > ~/socrates-backup-$(date +%F).sql)
   ```

2. **migration 有變動時，先在還原的備份上演練**：另起臨時 PostgreSQL（不要用執行中的 db，也不要共用它的 volume），還原備份，用新版後端加上 `RUN_MIGRATIONS=true` 啟動（`LISTEN_ADDR` 改到別的連接埠），確認沒有 `VersionMismatch`，並檢查資料搬移結果。用完以 `docker rm -fv` 移除，連同 volume。
   - `sqlx::migrate!()` 在編譯時才嵌入 migration 檔；新增或還原 migration 後，要 touch `backend/src/main.rs` 強制重編，否則會跑到舊的 migration 內容。
3. **不要修改已套用的 migration 檔。** 要修正 schema，新增一個 migration。

- 部署後 `/health` 與 `/ready` 都要回 200 才算成功。`/health` 只表示程序存活；`/ready` 以 `SELECT 1` 檢查資料庫（最多等 3 秒），正常回 200 `{"status":"ok"}`，不通回 503 `database_unavailable`。migration 是否全部套用要另外用 `_sqlx_migrations` 確認。
- 日誌出現 `failed to run migrations` 時，表示資料庫的 migration 紀錄與程式不一致。先比對 `_sqlx_migrations` 的 checksum，不要直接 `down -v`。

## 語音節點與內部端點隔離（S-19）

伺服器端語音可以有多個節點（cascade 整組所在的設備，硬體不限）。`CASCADE_REALTIME_URL`／`CASCADE_LLM_TOKEN` 是固定存在的「環境節點」（`CASCADE_MAX_SESSIONS` 選填，預設不限）；其他節點由管理者以 API 新增，**不必重啟後端**：

- `GET/POST /api/admin/voice-nodes`、`PATCH/DELETE /api/admin/voice-nodes/{id}`、`POST /api/admin/voice-nodes/{id}/rotate-token`（詳見 `/api/docs`）。新增與輪換的回應**只此一次**含節點密鑰，之後看不到，請當場存進新節點的 `CASCADE_LLM_TOKEN`。
- 新節點的 cascade 要滿足 S-19 第 2 節的契約：`/v1/realtime`、同主機同埠的 `/health`、`sglang-omni==0.2.0` 並套用 `patch_dialog.py`；`CASCADE_LLM_TOKEN` 用上面那把，`CASCADE_LLM_BASE_URL`（`docker/cascade/entrypoint.sh` 會代入 `launch.yaml`）指向後端的**內部端點位址**。
- 下線用 `status: "draining"`（不接新場次、進行中的繼續到結束）；節點遭入侵或必須立刻切斷用 `"disabled"` 或刪除（密鑰立即失效，進行中的場次約 2.5 秒內結束）。
- 學生的音訊走 `ws://` 是明文：遠端節點的 `realtime_url` 必須在私網（tailnet 之類的加密網路）內，否則用 `wss://`。後端只強制節點網址的主機在內網（私有 IP、內部主機名稱，見 S-19 7.1），不強制加密，由部署方負責。

### 讓內部端點只在私網（`INTERNAL_LISTEN_ADDR`）

沒設 `INTERNAL_LISTEN_ADDR` 時，`/internal/cascade/*` 與公開路由同埠，對外入口指向該埠就能從網際網路打到，只靠 Bearer。遠端節點要回呼它，所以要把它搬到獨立的埠。**下面兩件事必須在同一次部署一起做**，只做第一件會讓語音整個壞掉：

1. 後端環境設 `INTERNAL_LISTEN_ADDR=0.0.0.0:3001`。公開埠的 `/internal/cascade/*` 之後回 404。
2. 本機 cascade 的回呼改指向內部埠：`CASCADE_LLM_BASE_URL=http://app:3001/internal/cascade/v1`，並重建 `cascade` 容器。**不要**把 3001 發佈到主機的公開介面；只在 compose 網路內讓 cascade 連，遠端節點要連時只開在私網（例如 tailnet）。

啟用後確認：`curl -i https://<公開網址>/internal/cascade/v1/models` 回 404；`docker compose -p <project> logs cascade` 沒有重啟迴圈。

## 語音服務節點（ASR／TTS，S-19.1）

後端設了 `VOICE_VAD_MODEL`（Rust 直接協調語音）之後，ASR 與 TTS 的節點可以在管理頁 `admin/services` 直接新增、編輯、暫停、刪除，**不必改環境變數或重啟**（規格見 [S-19.1](../specs/S-19.1-voice-service-nodes.md)）。

- **前提**：後端容器要讀得到 VAD 模型（`VOICE_VAD_MODEL`，選填 `VOICE_TURN_MODEL`）。這兩個檔案是環境設定，不在管理頁；`VOICE_ASR_URL`、`VOICE_TTS_URL` 可以都不設，節點全由管理頁登錄。
- **網址**：OpenAI 相容的 base URL（含 `/v1`），主機必須是內網（tailnet IP、`.ts.net`、compose 服務名…）。例如 tailnet 上的節點：`http://100.x.y.z:8201/v1`（Whisper）、`http://100.x.y.z:8200/v1`（Kokoro）。節點的埠只能開給後端所在主機經 tailnet 連到，**沒有驗證，不要綁 0.0.0.0**，學生語音以 HTTP 明文送過去。
- **換節點的順序**：先新增新節點、確認卡片變「正常」，再把舊節點設成「排空中」或刪除；進行中的請求照常完成。
- 環境節點（`env-asr`、`env-tts`）在管理頁只顯示，要改得改環境變數並重建 `app`。
- 池裡 ASR 或 TTS 任一種沒有健康節點時，語音回 `503 voice_unavailable`，前端改用瀏覽器語音。
- **診斷「這一輪沒有成功，語音對話先停止了」**：瀏覽器收到的 `socrates.turn.failed` 帶 `code`，管理頁 `admin/metrics`「外部依賴」區塊（或 `GET /api/admin/metrics`）也有對應計數，不必翻容器日誌：
  - `socrates_voice_turn_failures_total{reason}`：失敗的語音回合，`reason` 就是 `code`。`asr_failed`＝辨識失敗（已重試仍失敗；只丟掉那一句，語音會話繼續）、`vad_failed`＝語音活動偵測出錯、`submit_failed`＝辨識後送出訊息失敗（維護模式、字數不合…）、`ai_failed`＝AI 回覆失敗（AI 失敗類別另見 `admin/diagnostics`）、`tts_failed`＝語音合成失敗、`classroom_ai_unavailable`＝教室 AI 不可用。
  - `socrates_voice_service_requests_total{kind,outcome}`：對辨識（`asr`）與合成（`tts`）節點的**每一次嘗試**（重試算一次）。`outcome`：`ok`、`client_error`（請求被 4xx 拒絕）、`server_error`（5xx 或逾時）、`unreachable`（連不上）、`no_node`（沒有可用節點）。`asr_failed` 偏多時看 `asr` 的 `server_error`／`unreachable`／`no_node` 哪個在增加。
  - `socrates_voice_turn_funnel_total{stage}`：每句話走到哪一關，`stage` 依序為 `speech_detected`（偵測到開口）、`too_short`（太短沒送辨識）、`asr_requested`（送辨識）、`empty_transcript`（辨識無內容）、`transcribed`（辨識出文字）、`delivered`（存成學生訊息並交給 AI）。「每次講話成功傳到 LLM 的比率」＝`delivered`÷`speech_detected`；`empty_transcript` 偏高看辨識端的幻聽過濾與收音環境，`too_short` 偏高看收音雜訊。
  - 計數從後端容器啟動後累積，重啟歸零。
- **診斷「即時語音無法使用」（改用瀏覽器語音）**：瀏覽器讀不到 WebSocket 升級被拒絕的原因，只看到連線失敗；原因在後端：
  - 日誌有 `voice connection rejected`，`reason`＝`session_active`（同一位學生已有一場：上一場還在收尾，或對方沒正常關閉、要等 20 秒存活偵測收掉）、`at_capacity`（超過 `VOICE_MAX_SESSIONS`）、`no_healthy_service_node`（節點池沒有健康的 ASR／TTS）、`no_cascade_node`（舊路徑沒有節點）。不含使用者與對話。
  - `socrates_http_request_errors_total{route="/api/conversations/{id}/voice",error_code=…}` 與 `socrates_http_requests_total{…status_class="4xx"}` 有各錯誤碼的次數，`admin/metrics` 的「HTTP 錯誤」也看得到。
  - 瀏覽器會先換新的 socket 重試兩次（約 1 秒、2 秒後），所以偶發的 `session_active` 通常學生不會察覺；用完重試才改用瀏覽器語音。

## 語音服務的快取目錄

`docker/cascade/` 與 `docker/cascade-intel/` 的映像以非 root 的 `app`（UID 1000）執行，模型與編譯快取都放在 `/cache`（`cascade_cache`），Hugging Face 模型在 `/cache/huggingface`（`cascade_hf`，或 `CASCADE_HF_CACHE` 指定的主機目錄）。新建的 volume 會自動屬於 `app`。

- **從 root 版映像升級**：既有 volume 的檔案屬於 root，`app` 讀得到但寫不進去，下載新模型會失敗。換映像後先改一次擁有者，再啟動：

  ```bash
  docker compose -p <project> --profile cascade run --rm --no-deps --user root --entrypoint chown cascade-tts -R app:app /cache
  ```

- **`CASCADE_HF_CACHE` 指向主機目錄**：該目錄要能由 UID 1000 寫入。上面的指令也會改到這個主機目錄的擁有者；不想改時，自行調整權限即可。
- **msi_cubi 的正式環境**：volume 名稱不同，步驟見 [ntnu-ops.md](ntnu-ops.md) §13「語音映像改成非 root」。
- **裝置權限**：NVIDIA 由 Container Toolkit 處理，不需額外設定。Intel XPU（`tts-xpu.Dockerfile`）除了 `--device /dev/dri`，還要 `--group-add "$(getent group render | cut -d: -f3)"`，否則開不了 `renderD*`。

## 獨立語音節點（S-21）

在管理頁登錄 `session` 種類的節點，或設環境變數 `VOICE_NODE_URL`（密鑰 `VOICE_NODE_TOKEN`）。

- **節點與本體不在同一台主機時，要用 `https` 或 VPN。** `https` 需要公開 CA 簽發的憑證（自簽與私有 CA 不行），節點本身只提供 HTTP，要在前面放反向代理。
- 明文 `http://` 預設只接受本機（`127.0.0.1`、`localhost`）與 tailnet（`100.64.0.0/10`、`*.ts.net`）位址。
- `VOICE_NODE_ALLOW_INSECURE_HTTP=1`（預設關閉）放寬上一項，例如同一份 compose 的 `http://voice-node:8300`。密鑰與語音會以明文傳送，只在確定那段網路可信時開啟；開啟時後端啟動會記一次警告。管理頁登錄的節點仍必須是內網位址。

## 客訴通知信（SMTP）

客訴表單（`/complaint`）與管理者的「客訴」頁（`/admin/complaints`）不需要設定就能用；沒設定 SMTP 時客訴照常存資料庫，寄信狀態顯示「未寄信（尚未設定 SMTP）」。要讓管理者收到通知信，在 `.env` 加上（變數說明見 `.env.example`）：

```
SMTP_HOST=...
SMTP_FROM=Socrates <noreply@example.edu>
COMPLAINT_TO=admin1@example.edu,admin2@example.edu
SMTP_USERNAME=...
SMTP_PASSWORD=...
```

- `SMTP_HOST`、`SMTP_FROM`、`COMPLAINT_TO` 缺任何一項就視為沒啟用；格式錯誤時後端啟動會失敗並指出是哪個變數（不印出位址或密碼）。
- 預設用 STARTTLS（埠 587）；Gmail 這類服務要用應用程式密碼。`SMTP_SECURITY=tls` 走埠 465；`none` 只給本機測試。
- 改 `.env` 後要重建後端容器才會生效。這是設定變更，不含 migration，但新版本本身含一個 migration（`create_complaints`），部署照「部署前檢查」。
- 寄信失敗不影響提交者；管理者在「客訴」頁看到「寄信失敗」、一直停在「寄送中」（寄送途中後端重啟）或「未寄信」（設定 SMTP 之前送出的）時，可按「重寄通知信」；已寄出的沒有這個按鈕。注意：「寄送中」其實仍在寄的時候按重寄可能寄出兩封。日誌只會有客訴編號與失敗類別（`build`／`timeout`／`transport`），要查原因請直接測 SMTP 連線。
- 信件不含學號、電子郵件與對話原文；描述的原文只在信件內文與管理者的「客訴」頁。

## 直接存取資料庫

規格要求每次直接存取資料庫都留紀錄（S-09.3）。在能以 docker 操作主機的電腦（主機本身，或 docker context 指向主機）於 repo 根目錄執行：

```bash
# 登記後開唯讀 psql；-- 之後的參數交給 psql
scripts/db-access/db-access.sh --admin admin@example.com --reason "排查登入失敗"
scripts/db-access/db-access.sh --admin admin@example.com --reason "核對筆數" -- -c 'SELECT count(*) FROM conversations'

# 只登記：事後補登（紀錄的時間是存取當時，理由前面註明補登時間）
scripts/db-access/db-access.sh --admin admin@example.com --reason "核對回饋" --record-only --at '2026-12-14 02:45+08'
```

- staging 加 `--staging`。紀錄寫在被存取的那個資料庫，從該環境的 `/admin/audit-logs` 看，操作類型是 `database_accessed`。
- `--admin` 必須是啟用中的系統管理者。它是操作者自己申報的，不做身分驗證：能直接連進資料庫的人本來就能改任何資料列。
- `--reason` 不寫對話原文、姓名、學號或其他個資。
- psql 預設唯讀；確實要寫入時在 session 內 `SET default_transaction_read_only = off;`，並在 `--reason` 寫明。
- 直接 `docker exec … psql`、解密還原備份不經過腳本，**不會自動留紀錄**，要另外用 `--record-only` 登記。

## 刪除資料庫的限制

- 正式環境的資料要保留（S-09.3）。不要對正式環境的 compose 專案執行 `down -v`，除非資料負責人明確同意刪除資料；它會刪掉 `pgdata` volume。
- 刪除前要先告知資料負責人，並留下 `_sqlx_migrations` 與 `users` 的摘要以便核對。

## 管理者帳號與密碼

啟動時，`.env` 的 `ADMIN_EMAILS` 指定的信箱會建立管理者帳號，初始密碼來自 `ADMIN_INITIAL_PASSWORD`，且首次登入必須改密碼。

- 帳號建立後可以把 `ADMIN_INITIAL_PASSWORD` 從 `.env` 移除，不影響既有帳號；啟動時也不會重設既有帳號的密碼。
- 重建資料庫後，管理者帳號是以初始密碼建立的（`must_change_password = true`），**尚未改密碼**。需要由管理者登入後改密碼，見下一節。

### 更改自己的密碼（已登入）

- 用臨時密碼登入後，網頁會要求先更改密碼。之後所有人都可點右上角的頭像進入「帳號」頁（`/account`）的「更改密碼」自行更改（沒有內建密碼的教師與管理者，頭像沒有連結）；示範模式的示範帳號不能改，目前密碼連續輸錯 5 次會鎖定 15 分鐘（S-18）。
- API：`POST /api/auth/change-password`，body 為 `current_password` 與 `new_password`。新密碼長度 8 到 128 個字元，不能與舊密碼相同。成功回 204，同一帳號的其他 session 會失效。

### 重設其他使用者的密碼（忘記密碼）

- 由另一位管理者在後台「管理者管理」頁（`/admin/admins`）點該帳號的鑰匙圖示，或呼叫 `POST /api/admin/users/reset-password`，body 為 `{"email": "..."}`。新增管理者也在同一頁（`POST /api/admin/admins`）。環境變數 `ADMIN_EMAILS` 的第一個管理者帳號受保護，密碼只能由本人重設（其他管理者無法重設）。
- 回應中的 `temporary_password` 只會出現這一次，要交給本人，不要寫進日誌、聊天或 issue。
- 該使用者的所有 session 會立即失效，登入後必須改密碼。
- 這個呼叫同樣需要 `Origin` 標頭等於公開網址。

### 沒有其他管理者可以重設時

1. 優先：如果管理者有使用同一信箱的 Google 帳號，可以用 Google 登入，會綁定到同一個帳號（不受改密碼限制）。
2. 如果上一步不可行，`ADMIN_INITIAL_PASSWORD` 無法重設既有帳號。只能直接修改資料庫中的密碼雜湊，必須先與資料負責人確認，並使用 Argon2id 產生 PHC 格式的雜湊。

## 示範模式與 seed-demo.sh

`DEMO_MODE=true` 會開啟示範帳號，供發表使用。部署在公開網址上時要注意：

- 示範教師與學生的密碼寫在原始碼裡、登入頁也會列出來，任何人都能用它們登入，看到所有示範資料。示範帳號不含管理者。
- 發表完成後把 `DEMO_MODE` 拿掉並重新部署：端點會回 404、登入頁不再列出帳號，但既有的示範帳號仍帶著公開密碼。要停用就把它們停用或刪除（管理者介面），或重建資料庫（先告知資料負責人）。
- `scripts/seed-demo.sh` 會刪除並重建 `[demo]` 開頭的示範教室、活動與對話，不會碰其他資料。它的預設資料庫指令 `DEMO_PSQL` 是對目前目錄的 compose 專案（開發用的 `socrates-chat`）執行，對其他專案必須明確指定：

```bash
DEMO_PSQL='docker compose -p <project> exec -T db psql -U socrates -d socrates' ./scripts/seed-demo.sh
```
