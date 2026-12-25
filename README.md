# socrates-chat

蘇格拉底式對話學習系統。學生就哲學題目與 AI 多輪討論，AI 以追問引導學生釐清立場、檢視理由與假設，不直接代答；教師建立討論活動，從總結、論點分布與對話原文了解學生的思考。

系統服務一門課程，以**教室**區分不同群的學生。介面、AI 對話與語音支援繁體中文、英文與西班牙文。

> **狀態：已上線，持續開發。** 需求以 GitHub Issues 管理（`S-xx` 為規格、`F-xx` 為功能）。規則以 [`docs/specs/decisions.md`](docs/specs/decisions.md) 為準，未定案的事項見 [`open-decisions.md`](docs/specs/open-decisions.md)。

![操作演示：學生與 AI 討論電車難題並產生學習總結，再由教師查看班上論點分布](docs/demo/demo.gif)

影片錄於 2026-10-04，介面之後已改版，畫面與現況不同；完整畫質見 [`docs/demo/demo.mp4`](docs/demo/demo.mp4)。

## 主要功能

| 角色 | 可以做什麼 |
| --- | --- |
| 學生 | 參加教室活動或個人練習，以文字或語音對話；查看 AI 總結、邏輯樹、能力雷達圖與書目推薦；完成任務獲得點數並兌換角色部件 |
| 教師（含助教） | 建立教室並匯入修課名單；管理題目、活動與書單；查看自己教室的總結、論點分布，以及已結束活動對話的原文（唯讀）；為教室選擇 AI 供應商與模型，並管理自己的 API key |
| 系統管理者 | 管理帳號與所有教室、系統 AI、任務與角色部件、公告、維護模式與客訴；查看服務健康度、診斷與稽核紀錄 |

成就、點數紀錄與 3D 角色造型的學生頁面尚未開放（見 [`open-screens.ts`](frontend/src/lib/open-screens.ts)）。

不在任何教室名單內的帳號，登入後會看到「尚未開通」。管理介面、匯出與日誌不顯示對話原文，一律以 `message` 代替。

## 架構

```mermaid
flowchart LR
  FE["前端<br/>React"] -->|"HTTP、SSE、WebSocket（/api）"| BE["後端<br/>Rust + Axum"]
  BE -->|SQLx| DB[(PostgreSQL)]
  BE --> AI["AI 供應商"]
  BE -.->|選用| VOICE["自架語音服務"]
```

前端只呼叫同網域的後端，不直接存取資料庫或 AI 服務，也不持有金鑰。唯一例外是瀏覽器內建的 Web Speech API，辨識出的逐字稿仍送回後端保存。

| 範圍 | 技術 |
| --- | --- |
| 後端 | Rust、Axum、Tokio、SQLx、utoipa（OpenAPI） |
| 前端 | React、TypeScript、Vite、Tailwind CSS、shadcn/ui、assistant-ui、Three.js |
| 資料庫 | PostgreSQL 16 |
| 登入 | 帳號密碼與 Google 登入，由後端自行實作，session 存 PostgreSQL |
| AI | 個人練習、翻譯等系統用途使用管理者設定的系統 key；教室對話使用教師選定的供應商、模型與 key |
| 語音 | 預設用瀏覽器 Web Speech API；可另接自架的即時語音服務（獨立節點見 [`socrates-voice`](https://github.com/2026software-3/socrates-voice)） |

## 快速開始

### 1. 取得程式與設定

```bash
git clone https://github.com/2026software-3/socrates-chat.git
cd socrates-chat
cp .env.example .env
```

編輯 `.env`：

| 變數 | 填什麼 |
| --- | --- |
| `GOOGLE_CLIENT_ID`、`GOOGLE_CLIENT_SECRET` | Google OAuth client。留空時後端無法啟動；本機不用 Google 登入的話，填任意佔位文字即可 |
| `ADMIN_EMAILS`、`ADMIN_INITIAL_PASSWORD` | 第一位管理者的信箱與初始密碼，首次登入須更改密碼 |
| `TEACHER_KEY_ENCRYPTION_KEYS` | 用來加密 AI key，格式 `k1:<openssl rand -base64 32 的輸出>`。沒設定就無法新增 AI key |
| `APP_BASE_URL` | 瀏覽器實際開啟的網址，不符時登入等寫入操作會被拒絕。用下方的本機開發方式時改成 `http://localhost:5173`；用 Docker 時維持 `http://localhost:3000` |

其餘變數都有預設值或可不設，說明見 [`.env.example`](.env.example)。

### 2. 啟動

兩種方式都使用 3000 埠，同一時間只能跑其中一種。

**本機開發**（需要 Rust、Node.js 24、Docker）：

```bash
# 終端機 1：資料庫與後端（http://127.0.0.1:3000）
docker compose up -d --wait db
set -a && . ./.env && set +a
cd backend && cargo run
```

```bash
# 終端機 2：前端（http://localhost:5173）
cd frontend
npm ci
npm run dev
```

**只用 Docker**（http://localhost:3000）：

```bash
docker compose --profile app up --build
```

### 3. 設定 AI

AI key 不放在環境變數或檔案。以管理者登入後，在「系統 AI」頁設定供應商、模型與 key。教師則在自己的 key 管理頁新增 key，再為教室選擇模型。

後端啟動後，API 文件在 `/api/docs`。

### 示範資料

選用，全部是合成資料。在 `.env` 設定 `DEMO_MODE=true` 並啟動後端一次，建立示範教師與 10 位學生，再於 repo 根目錄執行：

```bash
./scripts/seed-demo.sh
```

會匯入 3 間教室、9 個活動與 26 場各種狀態的對話，匯入過程不呼叫 AI；重複執行會重建這些資料。示範帳號會列在登入頁，不含管理者。

**示範帳號的密碼是公開的，不要在有真實使用者的環境開啟示範模式。** 展示流程見 [`demo-script.md`](docs/demo/demo-script.md)，重新錄製演示影片的方式見 [`record.mjs`](scripts/demo/record.mjs) 檔頭。

### 匯入初始書目

共用書庫的初始書目由開發團隊以 UTF-8 CSV 匯入，只有 `title` 必填（[範例](backend/examples/data/books.csv)）。資料庫須先套用 migration（啟動過後端即可）：

```bash
set -a && . ./.env && set +a
cd backend
cargo run --locked --bin import-books -- /path/to/books.csv
```

結果以 JSON 輸出。重複書目會跳過，可以重跑；去重、補資料與外部來源的規則見 [S-06.3](docs/specs/S-06.3-book-recommendations.md)。

## 測試

```bash
# 後端（在 backend/，需要上面的資料庫與 DATABASE_URL）
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test

# 前端（在 frontend/）
npm run lint
npm run typecheck
npm test
npm run test:e2e        # Playwright，不需要後端
```

E2E、基準截圖與 mock 的細節見 [`frontend/README.md`](frontend/README.md)。

## 部署與維運

```text
main ──（自動同步 PR）──> staging ──（人工合併發布 PR）──> 正式環境
```

staging 與正式環境部署前都需要人工核准，流程見 [`staging-sync.md`](docs/ops/staging-sync.md) 與 [`prod-promote.md`](docs/ops/prod-promote.md)。現有環境用 Docker Compose 執行，但長期的部署方式（自架或託管）尚未定案（S-09.1）。

- 正式環境自 2026-11-07 起保留資料，migration 只往前：已合併的檔案不修改也不刪除。
- NTNU 主機的流程與維運見 [`ntnu-ops.md`](docs/ops/ntnu-ops.md)。目前 app 啟動時套用 migration（`RUN_MIGRATIONS=true`），與 S-09.3 的規格不同，維持現狀直到維運負責人決定。
- 對外服務須使用 HTTPS，並保持 `COOKIE_SECURE=true`。
- 反向代理、語音節點、客訴通知信與資料庫存取見 [`operations.md`](docs/ops/operations.md)；監控與備份規格見 [S-09.3](docs/specs/S-09.3-ops-procedures.md)。

## 專案結構

| 路徑 | 內容 |
| --- | --- |
| [`backend/`](backend/README.md) | Rust API 服務、migration、測試與 AI 行為評估 |
| [`frontend/`](frontend/README.md) | React 前端 |
| [`docs/`](docs/README.md) | 規格、API、設計、維運與產品文件 |
| `docker/`、`docker-compose*.yml`、`Dockerfile` | 映像、反向代理與語音服務 |
| [`deploy/failover/`](deploy/failover/README.md) | 備援主機的同步與切換腳本 |
| `scripts/` | 示範資料、評估、維運與檢查腳本 |
| [`prototypes/`](prototypes/README.md) | HTML 設計原型，動畫與材質的依據 |

## 參與開發

先讀 [CONTRIBUTING.md](CONTRIBUTING.md)：

- 所有改動經 Pull Request 合併，不直接 push 到 `main`。
- commit 遵守 [Conventional Commits](https://www.conventionalcommits.org/)，由 CI 檢查。
- 先確認規格與驗收情境，再寫會失敗的測試，最後做最小實作。

使用 AI coding agent 時，請讓 agent 讀取 [AGENTS.md](AGENTS.md)。介面設計規則見 [DESIGN.md](DESIGN.md)。

## 授權

本專案以 [MIT License](LICENSE) 授權，第三方元件的聲明見 [THIRD-PARTY-NOTICES.md](docs/THIRD-PARTY-NOTICES.md)。
