# 本機弱點掃描指南（Distroless 映像 + 類 Staging/Prod 環境）

本文件說明如何讓組員在自己電腦上直接拉取 GitHub Actions 建置的 **distroless 正式同款映像**，搭配 [docker-compose.scan.yml](../../docker-compose.scan.yml) 起一套比照 staging／prod 網路與安全設定的隔離環境，執行容器掃描（Trivy）與網站／API 弱掃（OWASP ZAP）。

---

## 1. 前置需求

1. **Docker Engine／Docker Desktop**（需支援 Compose v2 與 `linux/amd64`；Apple Silicon Mac 可透過 Docker Desktop 模擬執行）。
2. **GHCR 登入（若套件設為 Private）**：需具備 `read:packages` 權限的 GitHub Personal Access Token（classic）：
   ```bash
   echo "<GITHUB_PAT>" | docker login ghcr.io -u <你的_GitHub_帳號> --password-stdin
   ```
3. **Google 登入需對外連網**：後端在第一次 Google 登入時才向 Google OIDC discovery 端點取得設定；連不上不影響啟動與密碼登入，只有 Google 登入會失敗。

---

## 2. 快速啟動與健康／隔離驗證

在專案根目錄執行：

```bash
# 拉取最新的 distroless 映像並啟動隔離堆疊（socrates-scan）
docker compose -f docker-compose.scan.yml pull
docker compose -f docker-compose.scan.yml up -d
```

確認服務就緒與邊界隔離：

```bash
curl -fsS http://127.0.0.1:3080/proxy-health && echo ""   # 預期：ok
curl -fsS http://127.0.0.1:3080/ready && echo ""          # 預期：{"status":"ok"}
curl -s -o /dev/null -w '%{http_code}\n' -X POST http://127.0.0.1:3080/internal/cascade/v1/chat/completions -H 'Authorization: Bearer test'
# 預期：405（內部端點隔離在 3001，公開埠落入靜態 SPA fallback 而非 cascade::chat 的 401）
```

掃描結束後，清除容器與資料庫 volume：

```bash
docker compose -f docker-compose.scan.yml down -v
```

---

## 3. 與 Staging／Prod 的設定對照

| 項目 | Staging／Prod 實況 | 本機弱掃堆疊（`docker-compose.scan.yml`） |
| --- | --- | --- |
| 應用程式映像 | `gcr.io/distroless/cc-debian12:nonroot` | **完全相同**（同一份 `Dockerfile` 與 GHCR 產物） |
| 反向代理 | Pingap `vicanso/pingap:0.16.2` + `pingap.toml` | **相同**（綁 `127.0.0.1:3080`） |
| 容器網路與埠暴露 | `db` 與 `app` 不對主機開埠；`app` 固定於 `edge` 網段 | **相同**（採 `172.29.251.0/24` 避免與正式／staging 撞網段） |
| 內部端點隔離 | `INTERNAL_LISTEN_ADDR=0.0.0.0:3001` | **相同**（公開埠不掛 `/internal/cascade/*`，`POST` 回 `405`） |
| 代理來源信任 | `TRUSTED_PROXIES=172.16.0.0/12` | **相同** |
| 示範模式與日誌 | `DEMO_MODE=false`、`LOG_FORMAT=json` | **相同** |
| 語音引擎 | 設定 `VOICE_VAD_MODEL`、`VOICE_TURN_MODEL`，ASR／TTS 節點由管理頁登錄 | 引擎**相同**啟用（一次性服務 `voice-models` 下載模型，第一次啟動需連網）；不登錄 ASR／TTS 節點，語音對話不可用 |
| 連線協定與 Cookie | HTTPS（Cloudflare Tunnel）＋`COOKIE_SECURE=true` | 本機 HTTP（`APP_BASE_URL=http://127.0.0.1:3080`、`COOKIE_SECURE=false`），方便 ZAP／curl 直接掃描 |
| 憑證與外部服務 | 真實 Google OAuth、教師金鑰加密金鑰、系統 AI key、SMTP | 全數改用無效合成佔位值；不設外部 AI key 與 SMTP，避免外洩或產生費用 |

---

## 4. 針對特定分支（例如 `staging` 或 `prod`）發布弱掃映像

`.github/workflows/image.yml` 會在 `main` 推送或手動觸發時建立並推送映像到 `ghcr.io/2026software-3/socrates-chat`。若要測試特定分支（例如 `deploy/msi-cubi-staging` 或 `deploy/msi-cubi-intel`）的快照：

1. 在 GitHub Actions 找到 **Distroless image (GHCR)** workflow，點 **Run workflow**。
2. 選擇目標分支，於 `tag` 填入自訂標籤（例如 `staging` 或 `prod`），勾選 `push: true`。
3. 建置與 smoke test 通過後，組員端改用該標籤啟動：
   ```bash
   SCAN_APP_IMAGE=ghcr.io/2026software-3/socrates-chat:staging \
     docker compose -f docker-compose.scan.yml pull
   SCAN_APP_IMAGE=ghcr.io/2026software-3/socrates-chat:staging \
     docker compose -f docker-compose.scan.yml up -d
   ```

---

## 5. 執行弱掃指令範例

### 5.1 容器映像與專案設定掃描（Trivy）

```bash
# 掃描 GHCR distroless 映像漏洞
trivy image --severity HIGH,CRITICAL ghcr.io/2026software-3/socrates-chat:main

# 掃描工作目錄的 Dockerfile、Compose 設定與疑似金鑰
trivy fs --scanners vuln,misconfig,secret .
```

CI 的映像工作流程（`.github/workflows/image.yml`）每次建置也會掃 HIGH、CRITICAL，分成兩步，結果都寫在該次執行的 Summary：

| 步驟 | 範圍 | 有發現時 |
| --- | --- | --- |
| 尚無修正版 | `--ignore-status fixed` | 只列出，不擋 CI |
| 已有修正版 | `--ignore-unfixed` | CI 失敗，`main` 也不會推送新映像到 GHCR；升級套件或基底映像後重跑 |

上面的本機指令不分有無修正版，列出的是兩步的合計。漏洞資料庫每天更新，沒有改動相依的 PR 也可能因新公布的修正而失敗。

### 5.2 OWASP ZAP 被動基準掃描（網站與 HTTP 標頭）

```bash
mkdir -p zap-work
docker run --rm --network host -v "$PWD/zap-work:/zap/wrk:rw" \
  ghcr.io/zaproxy/zaproxy:stable zap-baseline.py \
  -t http://127.0.0.1:3080 \
  -r zap-baseline.html
```

### 5.3 OWASP ZAP 已驗證 OpenAPI 主動掃描

#### 步驟 A：排除不宜主動掃描的端點

過濾掉登入／登出（避免觸發限流或使 `sid` 失效）、SSE／WebSocket 長連線與 `LONG_RUNNING_ROUTES`：

```bash
mkdir -p zap-work
jq 'del(
  .paths["/api/auth/login"],
  .paths["/api/auth/logout"],
  .paths["/api/auth/change-password"],
  .paths["/api/auth/google/login"],
  .paths["/api/auth/google/callback"],
  .paths["/api/conversations/{id}/messages"],
  .paths["/api/conversations/{id}/voice"],
  .paths["/api/voice/transcribe"],
  .paths["/api/voice/speech"],
  .paths["/api/books/search"],
  .paths["/api/books/{id}/editions"],
  .paths["/api/summaries/{id}/translation"],
  .paths["/api/admin/announcements"],
  .paths["/api/admin/announcements/{id}"],
  .paths["/api/admin/announcements/{id}/retranslate"],
  .paths["/api/teacher/keys/{id}/test"],
  .paths["/api/teacher/keys/models"],
  .paths["/api/admin/system-ai/model"],
  .paths["/api/admin/system-ai/models"],
  .paths["/api/admin/system-ai/keys/{id}/test"]
)' docs/api/openapi.json > zap-work/openapi-scan.json
```

#### 步驟 B：登入並取得 `sid` Cookie

初始管理者帳號（`scan-admin@example.test` / `ScanAdminPass123!`）首次登入必須先改密碼，才可存取其他 API：

```bash
# 1) 以初始密碼登入取得臨時 sid
INIT_SID=$(curl -s -D - -o /dev/null -X POST http://127.0.0.1:3080/api/auth/login \
  -H 'Content-Type: application/json' \
  -H 'Origin: http://127.0.0.1:3080' \
  -d '{"account":"scan-admin@example.test","password":"ScanAdminPass123!"}' \
  | sed -n 's/^[Ss]et-[Cc]ookie: sid=\([^;]*\).*/\1/p' | tr -d '\r')

# 2) 變更密碼（會使其他 session 失效）
curl -fsS -X POST http://127.0.0.1:3080/api/auth/change-password \
  -H 'Content-Type: application/json' \
  -H 'Origin: http://127.0.0.1:3080' \
  -H "Cookie: sid=${INIT_SID}" \
  -d '{"current_password":"ScanAdminPass123!","new_password":"ScanAdminPassNew123!"}'

# 3) 以新密碼重新登入取得掃描用 sid
SID=$(curl -s -D - -o /dev/null -X POST http://127.0.0.1:3080/api/auth/login \
  -H 'Content-Type: application/json' \
  -H 'Origin: http://127.0.0.1:3080' \
  -d '{"account":"scan-admin@example.test","password":"ScanAdminPassNew123!"}' \
  | sed -n 's/^[Ss]et-[Cc]ookie: sid=\([^;]*\).*/\1/p' | tr -d '\r')
```

（若要測試學生與教師權限邊界，建議另透過管理介面或合成匯入建立學生、教師測試帳號，再分別取得各自的 `sid` 分開掃描。）

#### 步驟 C：掛上 `Origin` 與 `Cookie` Replacer 執行掃描

```bash
docker run --rm --network host -v "$PWD/zap-work:/zap/wrk:rw" \
  ghcr.io/zaproxy/zaproxy:stable zap-api-scan.py \
  -t /zap/wrk/openapi-scan.json \
  -f openapi \
  -O http://127.0.0.1:3080 \
  -r zap-api-admin.html \
  -z "-config replacer.full_list(0).description=origin \
      -config replacer.full_list(0).enabled=true \
      -config replacer.full_list(0).matchtype=REQ_HEADER \
      -config replacer.full_list(0).matchstr=Origin \
      -config replacer.full_list(0).regex=false \
      -config replacer.full_list(0).replacement=http://127.0.0.1:3080 \
      -config replacer.full_list(1).description=auth_cookie \
      -config replacer.full_list(1).enabled=true \
      -config replacer.full_list(1).matchtype=REQ_HEADER \
      -config replacer.full_list(1).matchstr=Cookie \
      -config replacer.full_list(1).regex=false \
      -config replacer.full_list(1).replacement=sid=${SID}"
```

### 5.4 單獨驗證 CSRF 與登入限流

1. **CSRF `Origin` 檢查**（不帶 `Origin` 或帶錯誤 `Origin` 應回 `403`）：
   ```bash
   curl -i -s -X POST http://127.0.0.1:3080/api/conversations \
     -H 'Content-Type: application/json' \
     -H "Cookie: sid=${SID}" \
     -d '{}'
   ```
2. **登入限流與帳號鎖定**：可執行後端整合測試 `cd backend && cargo test login_rate_limit`，或在弱掃堆疊對同一合成帳號連送錯誤密碼，確認後續回 `429 too_many_attempts`。

---

## 6. 已評估的項目（掃描會再出現，不必重複回報）

| 項目 | 結論 | 何時重新檢視 |
| --- | --- | --- |
| `libc6` CVE-2026-146838 | 追蹤：Debian 12 尚無修正（2026-12-19）。`Dockerfile` 的 `runtime-libs` 每次建置都取目前版本，釋出後重建映像即可 | Debian 釋出修正時 |
| `rsa` 0.9.10 CVE-2023-49092（RUSTSEC-2023-0071） | 接受：`openidconnect` 鎖在 `rsa ^0.9`；本專案只用公鑰驗證簽章，理由見 `backend/.cargo/audit.toml` | `rsa` 或 `openidconnect` 釋出修正時 |
| CSP `style-src 'unsafe-inline'` | 接受：見下方說明。`script-src` 沒有放寬，行內樣式無法執行程式 | sonner、Radix 都支援 nonce 時 |
| 沒有 `Cross-Origin-Embedder-Policy` | 不加：`require-corp` 會擋掉外部書封（S-06.3 §7.1）；系統不使用需要跨來源隔離的功能（例如 `SharedArrayBuffer`） | 需要跨來源隔離時 |

**`style-src` 為何不改用 nonce 或 hash**：sonner 在載入時、Radix（`react-remove-scroll`、捲動區）在互動時由 JavaScript 插入 `<style>`。

- nonce：`index.html` 是預先壓縮的靜態檔，要改成每次請求改寫；sonner 也沒有傳入 nonce 的方法。
- hash：sonner 的內容每次升級都會變；`react-remove-scroll` 的內容依捲軸寬度產生，無法事先算出。
- 2026-12-22 以 Chromium 實測，拿掉 `'unsafe-inline'` 後 sonner 的樣式整份被擋，通知會失去版面。
