# AGENTS.md

給在本 repo 工作的 AI coding agent（Claude Code、Codex、Cursor 等）的指引。人類開發者的完整流程請見 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 專案概述

蘇格拉底式對話學習系統：學生就哲學題目與 AI 多輪討論，AI 以追問引導思考而非代答；教師建立討論活動並查看學生的學習成果。系統已上線並持續開發，部分規格仍未定案；需求以 GitHub Issues 管理：`S-xx` 為規格決策，`F-xx` 為功能縱向切片。兩者都以 sub-issue 往下拆（例如 `S-01.2`、`F-06.1`、`F-06.1-BE`），實作以葉節點為單位，並遵守原生 blocked-by 相依；被指派父 Issue 時，依相依順序連續做完底下可做的葉節點，不必逐張等指示。層級與 label 規則見 [CONTRIBUTING.md](CONTRIBUTING.md#issue-怎麼組織)。

## 自主執行

預設一路做到可交付的 PR，不逐步請示。做法不確定時，選最合理且容易改回來的做法，記下來後繼續。

**只有遇到以下情況才停下來問：**

- 不可逆或影響正式環境：部署 staging 或正式環境、刪除既有資料、改動已合併的 migration、改寫共用分支的歷史。
- 會違反「架構邊界」「資安與個資底線」，或改變誰看得到哪些資料。
- 會推翻 `docs/specs/` 已確認的決策、更換主要框架、新增主要依賴或基礎設施。
- 需要只有人能提供的東西（帳號、金鑰、付費），而且沒有它就沒有其他工作可做。

已獲明確授權的動作不必重複確認。

**其他情況自行處理：**

- **規格沒寫到或文件互相矛盾**：採用最接近既有行為、影響最小的做法，在 PR 的「待確認」列出問題、採用的做法與替代方案。暫定做法不寫成 `docs/specs/` 的已確認決策。
- **某一項被擋住**：先做不受影響的部分或下一個葉節點，不要整批停下來。
- **檢查跑不了**（例如沒有 Docker、讀不到 Figma）：做完其餘部分，在 PR 寫明哪些沒有驗證，不能寫成通過。
- **測試或 CI 失敗**：自行找原因並修正。確認與本次改動無關時，在 PR 註明後繼續。

長時間工作時，每完成一個可驗證的段落就 commit 並推送到自己的分支。問題集中在 PR 或結尾回報，不要逐題中斷。

## 目錄結構

| 路徑 | 內容 |
| --- | --- |
| `backend/` | Rust + Axum API 服務（`src/lib.rs` 提供 `app()` router，`src/main.rs` 啟動服務） |
| `backend/tests/` | 後端整合測試 |
| `frontend/` | 前端專案（React + TypeScript + Vite + Tailwind + shadcn/ui + assistant-ui，S-11 已定案，見 `frontend/README.md`） |
| `.github/workflows/` | CI（後端、前端）與 commitlint |

## 指令

後端（在 `backend/` 執行）：

```bash
cargo fmt --check                  # 格式檢查
cargo clippy --all-targets -- -D warnings   # lint，警告視為錯誤
cargo test                         # 測試
cargo run                          # 啟動於 127.0.0.1:3000
```

Python（`docker/`、`scripts/` 的 `.py`，在 repo 根目錄執行；設定在 `ruff.toml`）：

```bash
uvx ruff check                     # lint
uvx ruff format --check            # 格式檢查（要自動整理改用 uvx ruff format）
```

改到 `.py` 時，上述 ruff 兩項也必須通過（CI 的 `Python lint`）。

commit 前跑 fmt、clippy 與改到部分的測試（例如 `cargo test --test g1 <名稱>`）；完整測試由 CI 執行，合併前必須全綠。開發途中的 commit 可以只含會失敗的測試。後端自訂的 lint 規則在 `backend/Cargo.toml` 的 `[lints.clippy]`、`backend/clippy.toml` 與 `src/lib.rs`、`src/main.rs` 開頭；照錯誤訊息修正；確實需要例外時用 `#[expect(<lint>, reason = "...")]` 寫明原因，不要用 `allow`。改了 API 要同步更新契約快照 `docs/api/openapi.json`（流程見 [CONTRIBUTING.md](CONTRIBUTING.md#api-契約快照)）。

## 技術前提

- **已確定**（詳見 [`docs/specs/decisions.md`](docs/specs/decisions.md)）：
  - 後端：Rust、Axum、Tokio、SQLx、Serde、reqwest、tracing、utoipa（OpenAPI，`GET /api/openapi.json`，新增端點要加 `#[utoipa::path]`）；資料庫 PostgreSQL。
  - 登入：系統內建電子郵件＋密碼（不開放自行註冊，密碼由管理者重設），並提供 Google 登入；皆由 Rust 自行實作，session 存 PostgreSQL（S-01.1）。
  - AI：後端以單一介面（`AiProvider`）包裝 AI 呼叫。系統用途用系統 key；教室對話用教師為該教室選的供應商、模型與 key（經 `genai`）（S-03.1）。
  - 對話 API：HTTP + SSE 串流（S-08.4），送出訊息的 POST 直接串流 AI 回覆；前端與 API 同網域部署（S-08.1）。
  - 登入驗證與 session 規格見 `docs/specs/S-08.2-auth-verification.md`；維運流程見 `docs/specs/S-09.3-ops-procedures.md`。
  - Migration：`sqlx migrate`（`backend/migrations/`）；設定與秘密用環境變數（S-08.3）。NTNU 自 2026-11-07 起視為正式環境，migration 只往前：已合併的 migration 不修改也不刪除，schema 變更一律新增 migration（含既有資料的搬移，可以寫 `ALTER`）（見 [CONTRIBUTING.md](CONTRIBUTING.md#資料庫-migration)、S-09.3）。
  - 開發／CI 資料庫：Docker Compose 的 PostgreSQL（S-09.1）。
  - 維運：公告與管理者可開關的維護模式（S-15）；NTNU 的 docker compose 在後端前加反向代理（Pingap）與靜態停機說明頁（S-16）；客訴以 SMTP 寄給管理者並存資料庫（S-17），寄信只用於客訴通知（SMTP 套件用 `lettre`，S-17.3）；後台服務健康度與容器服務監控由後端對各服務的健康檢查端點發 HTTP GET，**不讀 Docker socket**，服務清單用環境變數 `MONITORED_SERVICES`（S-09.3、#580）。
  - 前端：React、TypeScript、Vite、Tailwind CSS、shadcn/ui、assistant-ui、react-router、Vitest + Testing Library + MSW（假回應與請求以 `ajv` 對照 OpenAPI 快照，僅作測試用 devDependency，需求方 2026-11-27 同意）、Playwright（點擊測試、視覺回歸、axe，S-11.6）、oxlint；圖表用純 SVG、i18n 自行實作（S-11）；入口 3D 與動畫用 Three.js、GSAP（2026-11-20）。不得擴充或更換主要框架，新增主要依賴需先經規格討論。
- **未定案**（可以先做暫定實作，但不能當成已決定）：
  - 系統用途的具體模型（S-03.4 評估後決定）
  - 正式環境的部署方式（S-09）
  - 其他尚未決定的規格（見 `docs/specs/decisions.md` 的「尚未決定」清單）
- 不引入 Supabase、Redis 或其他未列出的基礎設施。
- 功能需要的小型依賴可以自行加入，在 PR 說明用途與授權（限寬鬆授權）。會取代或新增一整類能力的才算主要依賴（例如狀態管理、圖表、i18n 函式庫），需先經規格討論（S-11）。

需求方確認了一項規格決策時，必須以 PR 更新 `docs/specs/`（`decisions.md`，必要時另寫詳細規格），並關閉對應的規格 Issue；不要只把決策寫在 Issue 或對話裡。流程見 [CONTRIBUTING.md](CONTRIBUTING.md#規格決策流程)。

## 產品範圍前提

- 系統只服務**一門課程**，不分學期。課程底下有多個**教室**，用來區分不同群的學生（S-14）。不要建立學期或多課程相關的資料模型。
- 教室由教師建立；活動、對話與修課名單屬於教室，題目、點數、成就、角色外觀、書單為全域。每場對話綁定單一教室。封存／刪除比照 Claude desktop app：封存可復原（教室唯讀），刪除永久且需二次確認，細節見 `docs/specs/decisions.md` S-14。
- 使用資格由教師或管理者為各教室匯入的**修課名單**（學生電子郵件）控制；不在任何教室名單內的帳號登入後看到「尚未開通」。
- 角色：學生、教師（可多位，含助教，權限相同）、系統管理者。教師只管理與查看自己建立的教室，看得到該教室學生的對話總結，以及已結束的活動對話**完整原文**（唯讀；個人練習與進行中的對話除外，2026-11 需求方決定，S-02.1）；管理者可管理所有教室，訊息仍以 `message` 顯示。

## 工作方式：SDD + TDD

1. **先讀 Issue 與規格文件。** 確認來源需求、使用者情境、Given / When / Then、權限與失敗情境；Issue 的「規格依據」連到 `docs/specs/`，規則細節以文件為準（Issue 與文件不一致時以文件為準）。規格 Issue（S-xx）尚未關閉時，可以先做不受它影響的部分，也可以用暫定做法開 draft PR；規格確認前不合併受影響的部分。
2. **行為改變先寫會失敗的測試。** 新功能與修 bug 適用；文件、設定、純樣式與不改變行為的重構不必，但既有測試要通過。依功能選擇單元、整合、契約或 UI 測試，並確認測試因正確的理由失敗。
3. **最小實作。** 只加入讓測試通過所需的程式，再在本 Issue 範圍內整理。
4. **測試不能靠時間。** 後端測試（`backend/tests` 的整合測試與 `backend/src` 的單元測試）不用固定睡眠、耗時斷言、連線池取用計數，也不用不到 1 秒的逾時去等預期成功的結果；改等明確事件或輪詢實際結果（`backend/tests/common/mod.rs` 的 `wait_until_*`），預期成功的路徑逾時留足餘裕。CI 的 `Test flake lint` 會擋，規則見 `scripts/test-flake-lint/README.md`。
5. **AI 行為測試。** 使用固定情境與行為評分準則，例如是否追問理由、是否避免代答、是否恰當收斂；不要求輸出逐字相同。需記錄提示或規則版本。
6. **被糾正過的寫法不要再寫。** 審查、事後修正或需求方指出過的錯誤寫法收在 `scripts/pattern-lint/`（後端、workflow、Dockerfile）、`frontend/scripts/frontend-lint/corrected.mjs`（前端）與 `backend/clippy.toml`，CI 會擋，照錯誤訊息的寫法修正。之後再有寫法被糾正、而且能從程式碼看出來時，在同一個 PR 加上規則與測試；做法見 `scripts/pattern-lint/README.md`。
7. **改動聚焦在該 Issue。** 為了完成它而需要的重構可以一起做；無關的問題記在 PR 或另開 PR，不混在一起。

## 前端與設計

前端改動（`frontend/`）在上述流程之外，再遵守以下規則。工具安裝、Figma MCP 與指令範本見 [`docs/guides/agent-setup.md`](docs/guides/agent-setup.md)。

- **設計依據分工**（[`DESIGN.md`](DESIGN.md)「設計依據分工」）：版面、文字樣式、元件與狀態、各頁內容、RWD 看 `DESIGN.md`＋Figma（文字規則以 DESIGN.md 為準，畫面以 Figma 為準）；動畫與材質看 HTML 原型（[入口](prototypes/e-entry/11-agora/index.html)、[內頁](prototypes/c-interior/index.html)），數值直接從原型取。載入狀態一律用 skeleton，AI 回覆用思考中閃光＋逐字產出。幾份之間不一致時先照上述分工選一份實作，在 PR 標「待設計確認」並列出差異，由設計負責人定案。
- **Figma**：檔案 `zW14xVQcXF8S5rQuD6YzDM`，用 Figma MCP 讀指定節點與變數，不要看截圖猜樣式。路由、功能目錄、測試與節點的對照見 [`docs/design/figma-map.md`](docs/design/figma-map.md)（由 `scripts/figma-map/` 產生，不要手改）。
- **只用 token 與 Vedute 元件**：顏色、字級、間距只用 `frontend/src/styles/tokens.css` 的 token 與 `type-*` 文字樣式；功能頁只用 `src/components/vedute/` 的元件。不寫原始色碼、任意值（如 `text-[13px]`、`bg-[#...]`），不手改 `src/components/ui/`（shadcn 產生的程式碼）。這些規則由 `npm run lint` 裡的設計 lint（`frontend/scripts/design-lint.ts`）檢查，照錯誤訊息的寫法修正；`design-lint-allowlist.json` 只能縮小，不要加條目。
- **驗收清單**（PR 範本有對應勾選）：
  - [ ] `frontend/tests/e2e/<畫面>.spec.ts` 的 Playwright 點擊測試涵蓋主要操作與錯誤、空資料狀態，並呼叫 `expectNoA11yViolations`、`expectScreenshot`（寫法見 [`frontend/README.md`](frontend/README.md)）
  - [ ] 375、768、1440 三種寬度的基準截圖與 Figma 節點對照過（讀不到 Figma 時依 `DESIGN.md` 實作，並註明未對照）
  - [ ] axe 沒有 serious、critical 違規（S-11.6）
  - [ ] 只用 token 與 Vedute 元件，CI 全綠（本機只跑 lint、typecheck、改到的測試與受影響的 e2e spec，見 [`docs/guides/agent-setup.md`](docs/guides/agent-setup.md)「本機跑什麼、交給 CI 跑什麼」）
- **不能做的事**：新增或更換主要依賴（需先經規格討論；學生的任務、成就、點數、商店與換裝例外，條件見 `docs/specs/decisions.md` S-11）；把 `.claude/` 或個人 agent 設定加進版控（共用規則只寫在本檔與 `docs/`）；照抄原型或 Figma 的示意文字取代真實資料與 i18n。

## 架構邊界

- 前端只呼叫 Rust 後端，**不直接存取 PostgreSQL 或 AI 服務**。唯一例外是瀏覽器內建的 Web Speech API（S-05.3 混合模式），辨識出的逐字稿仍要送回後端保存。
- 前端不得持有資料庫憑證或 AI 服務金鑰；金鑰與憑證不得進入版本控制。
- 後端負責驗證登入身分與應用程式權限、呼叫 AI 服務，並以 SQLx 保存對話與結果。
- 後端對資料讀寫與外部 AI 呼叫的錯誤處理都必須可測試。回給前端的錯誤不得包含堆疊、金鑰或內部資訊。

## 資安與個資底線

- 應用程式的管理介面、API、報表、匯出與日誌中，每則訊息內容一律以固定字串 `message` 代替。系統管理者可直接存取資料庫與備份，因此讀得到原文；這是經需求方確認的例外（S-02.1），存取需留紀錄。
- 其他敏感欄位（AI 總結、學生反思、分析結果、語音逐字稿）在管理介面一律遮蔽（S-02.1、S-02.2；客訴描述是例外，管理者看得到原文但日誌仍不記，S-17.2）；教師可看自己教室的對話原文，但日誌與送往 AI 的翻譯請求仍不得帶原文。
- 日誌（tracing）不得記錄密碼、token、金鑰、聊天原文或敏感個資。
- 授權檢查必須有測試證據，至少涵蓋未登入、角色不符、名單外帳號、存取他人資料等情境。新增端點時同步更新授權矩陣（見 [`docs/ops/verification.md`](docs/ops/verification.md#授權矩陣)）。
- 測試資料只使用合成資料，不使用真實學生資料。

## Git 規範

- 開發主線為 `main`。**永遠不要 push 到 `main`**，也不要在 `main` 上直接 commit。
- 分支命名為 `<type>/<slug>`；有對應 Issue 時帶上編號，即 `<type>/<issue-id>-<slug>`，例如 `feat/f-06-text-chat`、`docs/s-03-ai-dialogue-spec`；沒有 Issue 的改動可省略編號，例如 `chore/bump-deps`。
- 所有 commit 遵守 [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/)，格式與 scope 見 [CONTRIBUTING.md](CONTRIBUTING.md#commit-規範)。
- PR 描述以 `Closes #<issue>` 關聯 Issue；沒有 Issue 的改動可省略。
- 不使用 `--no-verify`，不 force push 共用分支。只有自己在用的分支可以 rebase 並用 `--force-with-lease` 推送。
- agent 可以自行開分支、commit、推送與開 draft PR；合併由人決定。
