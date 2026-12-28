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
| API 頻率上限 | 預設值（見 `.env.example` 的 `API_RATE_*`） | 放寬到不會觸發，否則掃描請求大多得到 `429` |
| 示範模式與日誌 | `DEMO_MODE=false`、`LOG_FORMAT=json` | 預設**相同**；API 主動掃描（5.3）以 `SCAN_DEMO_MODE=true` 啟動，才有學生、教師帳號與資料可掃 |
| 語音引擎 | 設定 `VOICE_VAD_MODEL`、`VOICE_TURN_MODEL`，ASR／TTS 節點由管理頁登錄 | 引擎**相同**啟用（一次性服務 `voice-models` 下載模型，第一次啟動需連網）；不登錄 ASR／TTS 節點，語音對話不可用 |
| 連線協定與 Cookie | HTTPS（Cloudflare Tunnel）＋`COOKIE_SECURE=true` | 本機 HTTP（`APP_BASE_URL=http://127.0.0.1:3080`、`COOKIE_SECURE=false`），方便 ZAP／curl 直接掃描 |
| 憑證與外部服務 | 真實 Google OAuth、教師金鑰加密金鑰、系統 AI key、SMTP | 全數改用無效合成佔位值；不設外部 AI key 與 SMTP，避免外洩或產生費用 |

---

## 4. 針對特定分支（例如 `staging` 或 `prod`）發布弱掃映像

映像在 `ghcr.io/2026software-3/socrates-chat`，各標籤的意義見 [release-pipeline.md](release-pipeline.md#映像標籤)。掃 staging 用 `:staging`，掃正式版用 `:latest` 或 `:vYYYY.MM.DD`，不必另外建置。若要測試其他分支的快照：

1. 在 GitHub Actions 找到 **Distroless image (GHCR)** workflow，點 **Run workflow**。
2. 選擇目標分支，於 `tag` 填入自訂標籤（不要用 `staging`、`latest` 等既有標籤，例如 `scan-my-branch`），勾選 `push: true`。
3. 建置與 smoke test 通過後，組員端改用該標籤啟動（以 staging 為例）：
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

ZAP 只會照 OpenAPI 規格送請求。資料庫是空的、路徑 ID 與 JSON 內容又是佔位值時，請求幾乎都在驗證階段就被 400／404／422 擋下，掃不到後面的邏輯。因此主動掃描要先灌示範資料，再把真實 ID 與合法內容寫進規格；這些都由 [`scripts/security-scan/run.sh`](../../scripts/security-scan/run.sh) 處理。

以示範模式啟動堆疊（全部是合成資料），再執行腳本：

```bash
docker compose -f docker-compose.scan.yml down -v
SCAN_DEMO_MODE=true docker compose -f docker-compose.scan.yml up -d
./scripts/security-scan/run.sh            # 學生、教師、管理者各掃一次
./scripts/security-scan/run.sh teacher    # 只掃一種身分
```

需要本機有 `python3`（只用標準函式庫）。每種身分依序執行：

1. `scripts/seed-demo.sh` 重灌示範教室、活動與對話，前一輪改掉的資料不影響下一輪。
2. `prepare.py` 登入該身分、建立測試用的教室／題目／書目等，產生 `zap-work/openapi-<身分>.json`。刪除、合併、封存類的端點各用一份專用資料。
3. ZAP 以該身分的 `sid` 與 `Origin` 掃描；`zap_coverage.py` 統計回應。

不掃的端點列在 `prepare.py` 的 `EXCLUDED`：登入／登出（限流或使 `sid` 失效）、SSE／WebSocket、會呼叫外部服務的端點，以及會讓整站回 503 的維護模式。身分不符固定回 403 的端點也不掃，權限由後端的[授權矩陣](verification.md#授權矩陣)涵蓋。

#### 判讀結果

報告在 `zap-work/`（不進版控，內含登入 cookie）：`findings.md` 是新發現，`zap-<身分>.html`／`.json` 是 ZAP 報告，`coverage-<身分>.json` 是涵蓋統計。

- **先看腳本最後印的 `FAIL-NEW`**：這是 `baseline.tsv` 以外的發現數，大於 0 時結束碼為 1。不要看 ZAP 自己印的 `FAIL-NEW`，沒有逐條設定規則等級時它一律是 0。
- **確認是誤判才加進 [`baseline.tsv`](../../scripts/security-scan/baseline.tsv)**，並寫明理由。它以「規則編號＋名稱」忽略該規則的所有位置；5xx 不要加。
- **再看 `operations_reached`／`operations`**：有多少端點至少成功一次。低於 80% 時腳本會判定失敗，因為這時「沒有發現」不可信。沒成功過的列在 `never_succeeded`，代表只測到輸入驗證。
- **`success_ratio` 不會接近 100%**：ZAP 每次把一個參數換成攻擊字串，UUID、列舉值被換掉後本來就該回 4xx。這個值適合跟上一次比，突然掉下來通常是範例值過期。
- **5xx 要逐一查**：ZAP 列為低風險，`findings.py` 會當成新發現；次數看 `status_codes`。
- 結果只代表 ZAP 內建規則沒有發現問題，不涵蓋 AI 對話、語音，也不檢查跨帳號存取等商業邏輯（由[授權矩陣](verification.md#授權矩陣)負責）。

API 新增或改了必填欄位時，要同步更新 `prepare.py` 的範例值；它啟動時會列出因為沒有可用資料而略過的端點。

#### 自動執行

[`zap-scan.yml`](../../.github/workflows/zap-scan.yml) 以同一個腳本掃描從原始碼建置的映像，**不擋合併**：不在 CI Gate，也不要設為 required status check。

| 觸發 | 掃描對象 | 有新發現時 |
| --- | --- | --- |
| 每晚 02:23（台北時間） | `main` | 標紅，並開啟或更新 issue「[弱掃] 夜間 ZAP 主動掃描有新發現」 |
| 在 Actions 頁手動執行 | 選擇的分支 | 標紅 |
| 替 PR 加上 `zap-scan` 標籤 | 該 PR（要重掃就移除標籤再加回） | 標紅 |

報告在該次執行的 artifact `zap-reports`，保留 14 天。掃描沒有完成也會標紅，夜間執行時同樣開 issue。本 repo 是公開的，artifact 與 issue 也是公開的。

### 5.4 單獨驗證 CSRF 與登入限流

1. **CSRF `Origin` 檢查**（不帶 `Origin` 或帶錯誤 `Origin` 應回 `403`；`sid` 取自 5.3 產生的設定檔）：
   ```bash
   SID=$(sed -n 's/.*replacement=sid=//p' zap-work/zap-student.conf)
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
| `libc6` CVE-2026-146838 | 接受：[Debian 12 尚無修正](https://security-tracker.debian.org/tracker/CVE-2026-146838)（2026-12-26），但影響不到本專案。只有使用 `yi_US` 語系（CP1255 編碼）時才會溢位；映像只有 `C.UTF-8`，程式也沒有切換語系。`Dockerfile` 的 `runtime-libs` 每次建置都取目前版本，釋出後重建映像即可 | Debian 釋出修正，或映像要加裝語系時 |
| `rsa` 0.9.10 CVE-2023-49092（RUSTSEC-2023-0071） | 接受：`rsa` 0.10.0 已修正，但 `openidconnect` 4.1.0 仍鎖在 `rsa ^0.9`；本專案只用公鑰驗證簽章，理由見 `backend/.cargo/audit.toml` | `openidconnect` 改用 `rsa` 0.10 以上時 |
| CSP `style-src 'unsafe-inline'` | 接受：見下方說明。`script-src` 沒有放寬，行內樣式無法執行程式 | sonner、Radix 都支援 nonce 時 |
| 沒有 `Cross-Origin-Embedder-Policy` | 不加：`require-corp` 會擋掉外部書封（S-06.3 §7.1）；系統不使用需要跨來源隔離的功能（例如 `SharedArrayBuffer`） | 需要跨來源隔離時 |

**`style-src` 為何不改用 nonce 或 hash**：sonner 在載入時、Radix（`react-remove-scroll`、捲動區）在互動時由 JavaScript 插入 `<style>`。

- nonce：`index.html` 是預先壓縮的靜態檔，要改成每次請求改寫；sonner 也沒有傳入 nonce 的方法。
- hash：sonner 的內容每次升級都會變；`react-remove-scroll` 的內容依捲軸寬度產生，無法事先算出。
- 2026-12-22 以 Chromium 實測，拿掉 `'unsafe-inline'` 後 sonner 的樣式整份被擋，通知會失去版面。
