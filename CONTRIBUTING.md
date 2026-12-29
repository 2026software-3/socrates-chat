# 貢獻指南

這份文件寫給第一次參與 socrates-chat 的開發者。即使你還不熟悉 GitHub Issues、Project 或本專案的規則，照著讀完也能從「找任務」一路做到「PR 合併」。

建議閱讀順序：

1. [名詞解釋](#名詞解釋)：看不懂的詞先查這裡
2. [第一次設定開發環境](#第一次設定開發環境)
3. [從領任務到合併](#從領任務到合併完整流程)：日常工作流程
4. 其餘各節是細部規則，遇到時再查；最後有[常見問題](#常見問題)

專案介紹與技術棧請見 [README.md](README.md)。

## 名詞解釋

| 名詞 | 意思 |
| --- | --- |
| Issue | GitHub 上的一張工作單，描述一件要做或要決定的事 |
| 父 Issue／sub-issue | GitHub 原生的階層：一張父 Issue 底下可以掛多張 sub-issue，父 Issue 會顯示子項完成進度 |
| 規格 Issue（`S-xx`） | 需要需求方做決定的事項，例如「前端要用什麼框架」。產出是寫進 `docs/specs/` 的決策，**不寫產品程式碼** |
| 功能 Issue（`F-xx`） | 一個使用者功能，例如「學生進行多輪文字對話」 |
| 功能切片（`F-xx.n`） | 功能裡可以獨立驗收的一小塊，例如「建立對話與送出訊息」 |
| 面向任務（`F-xx.n-BE` 等） | 切片中單一面向的工作：`DB` 資料庫、`AI`、`BE` 後端 API、`SEC` 資安驗證、`FE` 前端 |
| 葉節點 | 沒有 sub-issue 的 Issue，也就是**實際被指派、用 PR 完成**的那張 |
| blocked-by | GitHub 原生的相依關係：「這張要等那張完成才能開始」 |
| Milestone | 交付階段（M1 基礎流程～M7 上線前品質），用來看每個階段的完成進度 |
| Sprint | 2 週一輪的工作週期，在 Project 的 `Sprint` 欄位設定 |
| Status | 任務在 Project 上的狀態：`Backlog`、`Ready`、`In progress`、`In review`、`Done` |
| Issue Type | GitHub 原生的 Issue 類型：`Spec`、`Feature`、`Task`、`Bug` |
| Label | Issue 的標籤，本專案用來標示工作面向（`backend`、`frontend` 等） |
| SDD | Spec-Driven Development：先把規格與驗收條件講清楚，再開始做 |
| TDD | Test-Driven Development：先寫會失敗的測試，再寫剛好讓它通過的程式 |
| Given / When / Then | 驗收情境的寫法：「在什麼前提下（Given），做了什麼（When），應該得到什麼結果（Then）」 |
| Conventional Commits | commit 訊息的格式規範，例如 `feat(backend): add health check` |
| PR | Pull Request：請求把你的分支合併到 `main` |
| CI | 每次 PR 自動執行的檢查（格式、lint、測試、commit 格式） |

## 第一次設定開發環境

1. **取得權限**：請維護者把你加入 GitHub org `2026software-3`。
2. **Clone 專案**

   ```bash
   git clone https://github.com/2026software-3/socrates-chat.git
   cd socrates-chat
   ```

3. **安裝工具**

   | 工具 | 用途 |
   | --- | --- |
   | [Rust（rustup）](https://rustup.rs/) | 後端。工具鏈由 `backend/rust-toolchain.toml` 指定，第一次在 `backend/` 執行 `cargo` 時會自動安裝，含 rustfmt 與 clippy |
   | [Node.js](https://nodejs.org/) 24 | 前端與 commit 格式檢查，版本與 CI 相同 |
   | [Docker](https://docs.docker.com/get-started/get-docker/) | 本機的 PostgreSQL，以及產生前端基準截圖 |
   | [GitHub CLI](https://cli.github.com/)（建議） | 用指令開 PR、看 Issue。安裝後執行 `gh auth login` |
   | [uv](https://docs.astral.sh/uv/)（選用） | 改到 `.py` 時用 `uvx ruff` 檢查 |

4. **設定後端並執行測試**（在 repo 根目錄開始）：整合測試需要 PostgreSQL，`sqlx::test` 會為每個測試建立獨立的資料庫。

   ```bash
   docker compose up -d --wait db
   export DATABASE_URL=postgres://socrates:socrates@127.0.0.1:5432/socrates
   cd backend
   cargo test
   ```

5. **設定前端並執行檢查**（回到 repo 根目錄開始）：前端測試用 MSW 假後端，不需要啟動後端或資料庫。

   ```bash
   cd frontend
   npm ci                            # 依 package-lock.json 安裝
   npx playwright install chromium   # 畫面測試用的瀏覽器，只需裝一次
   npm run lint                      # oxlint 與設計 lint
   npm run typecheck
   npm test                          # Vitest
   ```

6. **把整個系統跑起來**：依 [README 的快速開始](README.md#快速開始)設定 `.env`，再分別啟動後端與前端。後端啟動後，`curl http://127.0.0.1:3000/health` 應回傳 `{"status":"ok"}`；前端開在 http://localhost:5173，`/api` 會轉給後端。

目錄慣例、新增功能與畫面測試的寫法見 [`frontend/README.md`](frontend/README.md)；設計規則見 [`DESIGN.md`](DESIGN.md)；Figma 與 AI agent 的設定見 [`docs/guides/agent-setup.md`](docs/guides/agent-setup.md)。

## 從領任務到合併：完整流程

以下以一張後端任務 `F-06.1-BE` 為例。

**1. 找一張可以做的任務**

打開 GitHub Project「socrates-chat 開發」：
- 「本次 Sprint」看板：這個 sprint 排定的任務。
- 「待辦總表」：所有未完成的 Issue，依 milestone 分組。

挑一張 **Status 是 `Ready`、Type 是 `Task`、還沒有人被指派** 的 Issue。`Ready` 表示它的 blocked-by 前置都完成了。

**2. 認領**

在 Issue 右側 Assignees 指派自己，Project 會自動把 Status 改成 `In progress`；沒有自動更新時請手動修改。

**3. 讀懂要做什麼**

依序讀 Issue 的：
- 「目標」與「Given / When / Then」：要做到什麼；
- 「規格依據」：點進 `docs/specs/` 看規則細節；
- 「明確不包含」：哪些不要做；
- 「相依」：前置是否真的都完成了。

讀完仍不清楚，或發現規格沒定義到的情況，在 Issue 留言問，並依[常見問題](#常見問題)的做法先繼續。

**4. 開分支**

```bash
git switch main && git pull
git switch -c feat/f-06.1-be-send-message
```

分支命名規則見[分支規則](#分支規則)。

**5. 先寫會失敗的測試（TDD）**

依 Issue 的 Given / When / Then 寫測試，執行並確認它**因為正確的原因失敗**（例如回傳 404，而不是編譯錯誤）。可以先 commit 測試：

```bash
git add backend/tests/
git commit -m "test(backend): add failing test for sending a message"
```

**6. 寫剛好讓測試通過的實作**

只做這張 Issue 需要的改動，不要順手重構或加其他功能。

```bash
git commit -am "feat(backend): save student messages before calling AI"
```

**7. 本機檢查**

改到後端時，三項都要通過：

```bash
cd backend
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

改到前端時：

```bash
cd frontend
npm run lint
npm run typecheck
npx vitest run <改到的檔案或資料夾>
```

畫面有改變時，另外更新受影響的基準截圖，看過新圖再提交（需要 Docker）：

```bash
npm run test:e2e:linux -- tests/e2e/<畫面>.spec.ts --update-snapshots
```

完整的前端測試、建置與整套畫面測試交給 CI，分工見 [`agent-setup.md`](docs/guides/agent-setup.md#本機跑什麼交給-ci-跑什麼)。

改到 `docker/` 或 `scripts/` 的 Python 檔時，在 repo 根目錄另跑 `uvx ruff check` 與 `uvx ruff format --check`（設定在 `ruff.toml`）。

**8. 推送並開 PR**

```bash
git push -u origin feat/f-06.1-be-send-message
gh pr create --base main      # 或在 GitHub 網頁上開
```

- PR 標題要符合 Conventional Commits，例如 `feat(backend): save student messages before calling AI`（合併後會成為 `main` 上的 commit 訊息）。
- PR 描述會自動帶出模板，逐項填寫，第一行寫 `Closes #<Issue 編號>`。
- 連結 Issue 後，PR 不是 draft 時，Project 會自動把 Issue 移到 `In review`；沒有自動移動時請手動修改。

**9. 通過檢查與 review**

- CI 會檢查格式、lint、測試、commit 格式與 PR 標題，失敗時點進去看原因並修正後再 push（PR 標題可以直接在網頁上修改）。
- 必須由一位維護者，或 PR label 對應 team 的成員 approve（見 [Pull Request](#pull-request)）；其他成員也歡迎協助 review。依意見修改後 push，PR 會自動更新，但需要重新 review。
- 通過後按 **Squash and merge** 合併。

**10. 合併之後**

- PR 合併時，`Closes #` 會自動關閉 Issue，Project 自動把它移到 `Done`；遠端分支會自動刪除。
- 清理本機：`git switch main && git pull`，再用 `git branch -D <分支名稱>` 刪除本機分支（squash 合併後 `-d` 會判斷為未合併而拒絕，所以用 `-D`）。
- 合併進 `main` 的改動會由機器人開 PR 同步到 staging，再由維護者發布到正式環境（見 [`staging-sync.md`](docs/ops/staging-sync.md)、[`prod-promote.md`](docs/ops/prod-promote.md)）。
- 被你擋住的 Issue 在所有前置都完成後，`Project status` workflow 會自動把 Status 從 `Backlog` 改成 `Ready`（見下方「Status 自動化」）；若沒有更新，可以到「Blocks」清單確認後手動改。

## 分支規則

- **開發主線是 `main`**，應隨時保持可建置且測試通過。
- **禁止直接 push 到 `main`**，所有改動都從 `main` 開分支、經 PR 合併。
- 分支命名：`<type>/<slug>`；有對應 Issue 時用 `<type>/<issue-id>-<slug>`
  - `type` 與 commit type 相同（見下節）；
  - `issue-id` 是 Issue 標題中的編號，改成小寫。有 Issue 就建議帶上，方便對照；沒有 Issue 的改動（例如修錯字、CI、依賴更新）可省略；
  - `slug` 是幾個英文字的簡短描述，用 `-` 連接。

  ```text
  feat/f-06.1-be-send-message
  fix/f-25.1-roster-import-duplicates
  docs/s-11.1-frontend-framework
  chore/project-bootstrap
  ```

## Commit 規範

所有 commit 都必須遵守 [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/)。PR 上的 commitlint 檢查未通過就不能合併。

```text
<type>(<scope>): <description>

[optional body]

[optional footer(s)]
```

### Type

| type | 用途 |
| --- | --- |
| `feat` | 新功能 |
| `fix` | 修正錯誤 |
| `docs` | 只改文件（包括 `docs/specs/` 的規格決策） |
| `style` | 不影響語意的格式調整 |
| `refactor` | 不改變行為的重構 |
| `perf` | 效能改善 |
| `test` | 新增或修正測試 |
| `build` | 建置系統或依賴 |
| `ci` | CI 設定 |
| `chore` | 其他雜項維護 |
| `revert` | 還原先前的 commit |

### Scope（選填，建議使用）

`frontend`、`backend`、`ai`、`db`、`security`、`deps`，也可以使用功能名稱，例如 `auth`、`chat`、`roster`。

### 撰寫原則

- `description` 使用祈使語氣，簡短描述做了什麼，結尾不加句號；中英文皆可，也可以用專有名詞開頭（例如 `Google`、`OpenAI`）。
- 一個 commit 只做一件事。TDD 流程中可以先 commit 失敗的測試（`test: ...`），再 commit 實作（`feat: ...`）。
- 破壞性變更在 type 後加 `!`，或在 footer 寫 `BREAKING CHANGE: <說明>`。
- 用 footer 關聯 Issue，例如 `Refs: #12`。

### 範例

```text
feat(backend): add course roster import endpoint

test(ai): add fixed scenarios for follow-up question behavior

fix(security): mask message content in admin audit export

docs: record decision for S-11.1 frontend framework

feat(backend)!: require session token on chat API

BREAKING CHANGE: /api/chat now returns 401 without a valid session.
Refs: #7
```

### 推送前在本機檢查（選用，需要 Node.js）

```bash
npx --yes -p @commitlint/cli -p @commitlint/config-conventional commitlint --from origin/main
```

沒有輸出錯誤就是通過。最近一個 commit 的訊息寫錯時，可以用 `git commit --amend` 修改（只限還沒 push 的 commit）。

## Pull Request

1. 推送分支並建立指向 `main` 的 PR。
2. **PR 標題也要符合 Conventional Commits**，例如 `feat(backend): save student messages before calling AI`。PR 以 squash 合併，合併後 `main` 上的 commit 訊息就是 PR 標題。
3. 依 PR 模板（`.github/pull_request_template.md`）填寫，至少包含：
   - 對應 Issue：`Closes #<issue>`
   - 改動摘要，以及明確不包含的範圍
   - 測試證據，包括新增的測試與如何執行
   - 規格檢查：改到規則時，已同步更新 `docs/specs/`
4. 合併前必須通過的檢查：
   - `Conventional Commits`：PR 內每個 commit 的訊息格式；
   - `PR title`：PR 標題格式；
   - `CI Gate`：彙整依改動範圍執行的 CI，任一項失敗就不能合併：

     | 改到 | 執行的檢查 |
     | --- | --- |
     | 每個 PR | `Pattern lint`（被糾正過的寫法） |
     | `backend/` | fmt、clippy、`cargo audit`、測試與覆蓋率報告 |
     | `frontend/` | lint、typecheck、Vitest、建置、Playwright（點擊、截圖、axe） |
     | `docs/api/openapi.json` | 上面兩組都跑 |
     | `.github/scripts/` 等維運腳本 | 腳本測試 |

   另有只在相關檔案變動時執行、不在 `CI Gate` 內的檢查，例如 `Python lint`（ruff）、`Test flake lint` 與 `Figma map`；失敗時一樣要修正。
5. **必須有一位符合資格的成員 approve 才能合併**，任一位即可：
   - 維護者：`@Ray05202006`、`@whyhugo`、`@freEZeT29276632`；
   - 或 PR 的 label 所對應 GitHub team 的成員：

     | PR label | 可核准的 team |
     | --- | --- |
     | `frontend` | `Frontend` |
     | `backend` | `Backend` |
     | `ai` | `AI` |
     | `database` | `DB` |
     | `security` | `Security` |

   - PR 的 label 依對應 Issue 的面向套用；有多個 label 時，任一個對應 team 的成員都可以核准。沒有上述 label 的 PR（例如只改文件）需由維護者核准。
   - 核准者的資格由 `Reviewer approval`（`.github/workflows/approval.yml`）檢查；加上或移除 label、新的 review（經 `approval-review.yml` 轉發）都會重新檢查。檢查規則一律取自 `main`，在 PR 裡修改這幾個檔案要合併後才生效；查詢 team 成員的 `TEAM_READ_TOKEN` 放在只允許 `main` 的 environment `approval`。等待核准時顯示黃燈（pending），核准後轉為綠燈；紅燈代表檢查本身出錯。它目前不是 ruleset 的必要檢查，不會擋下合併，合併前請自行確認它是綠燈。
   - 改到 `.github/` 或 `commitlint.config.mjs`（CI 與核准規則本身）時，一律需要維護者核准，由 `.github/CODEOWNERS` 強制執行，開 PR 時也會自動請維護者 review。
   - GitHub 不允許核准自己的 PR，需由另一位符合資格的成員核准。
   - 有新的 push 後，之前的 approve 會失效，需要重新 review。
6. 進 `main` 的 PR 只能用 **Squash and merge** 合併（由 ruleset 限制）；合併後分支會自動刪除。同步 staging 與發布正式環境的 PR 例外，必須用 merge commit。

`main` 受 ruleset 保護：不能直接 push、不能 force push、不能刪除，所有改動都必須經過上述 PR 流程。

原則上**一個 PR 只完成一張葉節點 Issue**，方便 review 與追蹤。

## Issue 怎麼組織

### 階層

需求以 Issue 管理，並使用 GitHub 原生的 sub-issue 分層：

| 層級 | 範例 | 說明 | Issue Type | 面向 Labels |
| --- | --- | --- | --- | --- |
| 規格父 Issue | `S-02` | 一組相關的規格決策 | `Spec` | 無 |
| 規格決策 | `S-02.4` | 單一決策主題 | `Spec` | 涉及的面向 |
| 功能父 Issue | `F-06` | 使用者情境與整體驗收 | `Feature` | 無 |
| 功能切片（核心功能） | `F-06.1` | 再往下拆成面向任務 | `Feature` | 無 |
| 面向任務 | `F-06.1-BE` | 核心功能切片中單一面向的工作 | `Task` | 恰好 1 個 |
| 功能切片（其他功能） | `F-11.1` | 本身就是要做的工作 | `Task` | 涉及的面向 |

- **實際開發與 PR 都針對葉節點**，PR 以 `Closes #<葉節點>` 關閉；父 Issue 在所有 sub-issue 完成、且整體驗收通過後關閉。
- **面向任務的順序**：`DB`／`AI` → `BE`（先定 API 契約）→ `SEC`、`FE`。
- 新建 Issue 時請選用模板：「規格決策」、「功能」或「錯誤回報」（`.github/ISSUE_TEMPLATE/`）。

### 相依（blocked-by）

- 以 GitHub 原生的 blocked-by 標示，放在最細的層級。
- **被 block 的 Issue，要等所有前置都關閉後才能合併。** 不受前置影響的部分可以先做。 在 Issue 右側的 Relationships 可以看到它被哪些 Issue 擋住。

### Milestone

- Milestone 代表交付階段：M1 基礎流程、M2 文字對話、M3 教師觀察與資料保護、M4 語音、M5 遊戲化與分享、M6 學習成果與延伸、M7 上線前品質。
- 依相依關係排序，**不代表產品優先順序**。
- 功能父 Issue 與其所有 sub-issue 掛在同一個 milestone；規格 Issue 掛在它最早解除阻擋的階段。一張 Issue 只能屬於一個 milestone。

### Labels

**類型看 Issue Type，label 只標工作面向。** 不另外用 label 標示規格、功能或錯誤（`Spec`／`Feature`／`Task`／`Bug` 由 Issue Type 表示）。

Labels 一律使用英文、可多選，只加在實際要做的 Issue（葉節點與錯誤回報）上，依實際涉及的工作面向套用：

| Label | 使用範圍 |
| --- | --- |
| `frontend` | 頁面、互動、狀態呈現、響應式介面 |
| `backend` | API、商業規則、權限判斷及服務流程 |
| `ai` | 模型提示、生成、分類、分析、推薦及評估 |
| `database` | 資料模型、保存、查詢、交易及資料生命週期 |
| `security` | 身分驗證、授權、個資、去識別化、日誌及外部服務資料流 |

`ai`、`database`、`security` 是後端工作的細分面向。在面向任務中各自獨立成一張；在其他功能切片中，依需要與 `backend` 一併套用。

不另設 `testing` label：所有任務都必須測試先行（見 [SDD + TDD 工作流程](#sdd--tdd-工作流程)），標上去也無法區分。

## GitHub Project

所有 Issue 與 PR 都在 org Project「socrates-chat 開發」中追蹤。

### Status 流程

`Backlog` → `Ready` → `In progress` → `In review` → `Done`

| Status | 意思 | 誰來改 |
| --- | --- | --- |
| `Backlog` | 還有未完成的 blocked-by 前置 | 新 Issue 預設 |
| `Ready` | 前置都已完成，可以開始 | 自動（`Project status` workflow），或維護者手動 |
| `In progress` | 有人正在做 | 指派時自動；PR 轉回 draft 或被關閉時自動退回 |
| `In review` | PR 已開出，等待 review | 自動（PR 連到 Issue 時） |
| `Done` | 完成 | Issue 關閉或 PR 合併時自動移入 |

### Status 自動化

`.github/workflows/project-status.yml` 維護開著、Type 為 `Task` 的 Issue 的 Status：

| 事件 | 變更 |
| --- | --- |
| Issue 關閉或重開（檢查被它擋住的 Issue）、每日掃描（台灣時間 08:00，補上編輯依賴、新建無前置 Issue 等沒有事件的情況） | 沒有未關閉前置：`Backlog` → `Ready`；出現未關閉前置：`Ready` → `Backlog` |
| Issue 被指派 | `Backlog`／`Ready` → `In progress` |
| PR 開出、重開或標為 Ready for review（非 draft），且用 `Closes #n` 連到 Issue | 該 Issue：`Backlog`／`Ready`／`In progress` → `In review` |
| PR 轉回 draft，或關閉但未合併 | 該 Issue：`In review` → `In progress` |

- `Done` 由 Project 內建的 workflow 設定（Issue 關閉或 PR 合併），這個 workflow 不處理。
- 不動父 Issue 與 `Spec`；只處理上表列出的狀態轉換，其他狀態不會被覆寫。
- 一張 Issue 有多個 PR 時，其中一個轉回 draft 或被關閉就會退回 `In progress`，即使另一個仍在 review；遇到時手動調整。
- 取消指派不會改 Status。
- 手動執行：Actions 頁面選 `Project status` → Run workflow；預設 `dry_run`，只列出會做的變更（只涵蓋全面掃描，即 `Backlog`↔`Ready`）。
- 需要 repo secret `PROJECT_TOKEN`（fine-grained PAT 或 GitHub App token：org「Projects: read and write」、repo「Issues: read」），因為 `GITHUB_TOKEN` 不能寫 org Project。沒設定時 workflow 會失敗並說明原因。
- API 呼叫失敗（非零結束碼、非 JSON、GraphQL `errors`）會重試 4 次；仍失敗時以 `::error::` 標示，處理完其他 Issue 後讓 workflow 失敗，不會靜默略過。腳本測試在 `.github/scripts/project-status.test.sh`（用假的 `gh`），由 CI 的 `scripts` job 執行。
- PR 事件用 `pull_request_target` 才能使用 secret；workflow 不 checkout 也不執行 PR 的程式，只用 PR／Issue 編號。修改它時請維持這個前提。

### Sprint

- 每 2 週一個 sprint（Project 的 `Sprint` 欄位）。
- 只把 `Task` 排進 sprint；`Feature` 與 `Spec` 的進度由其 sub-issue 反映。
- 規格決策（`Spec`）的討論與 sprint 分開進行，在「規格決策」view 追蹤。

### 常用 views

| View | 用途 |
| --- | --- |
| 本次 Sprint | 這個 sprint 的任務看板 |
| 待辦總表 | 所有未完成的 Issue，依 milestone 分組 |
| 我的工作 | 指派給自己、尚未完成的 Issue |
| 規格決策 | 尚未完成的規格 Issue |
| 功能進度 | 各功能父 Issue 與切片的完成進度 |

## 資料庫 migration

NTNU 試用環境自 **2026-11-07** 起視為正式環境，裡面的資料要保留，所以 migration **只往前**（[S-09.3](docs/specs/S-09.3-ops-procedures.md)）：

- 已合併的 migration 檔不修改也不刪除。後端以 checksum 比對已套用的 migration，檔案內容一變，部署時就會 `VersionMismatch`、後端無法啟動。
- 要改 schema，一律用 `sqlx migrate add <描述>`（需要 [sqlx-cli](https://crates.io/crates/sqlx-cli)）新增 migration，包含 `ALTER TABLE`、`DROP COLUMN` 與既有資料的搬移；不再直接改原本的 `CREATE`。
- 會讓舊資料失效的變更（刪欄位、加 `NOT NULL`）要在同一個 migration 內處理既有資料，並寫測試：先套用到變更前的 migration、放入合成資料，再套用全部，檢查資料搬移結果。
- 已套用的 migration 內容以 NTNU 資料庫的記錄為準。2026-11-07 之前直接改過 `CREATE` 而造成不一致的（F-29.1 的 `20261002010000`），由還原舊檔加上新增 migration 補齊。

這只決定資料保留與 migration 規則，不代表正式環境的部署方式已定案（S-09.1 仍待決定）。

## API 契約快照

後端的 OpenAPI 文件（`GET /api/openapi.json`）有一份進版控的快照 `docs/api/openapi.json`。後端測試比對兩者，前端測試用它驗證 MSW 假後端（見 [`docs/specs/decisions.md`](docs/specs/decisions.md) 的測試重心決策）。

- 改了 API（路徑、請求或回應格式、`#[utoipa::path]` 的狀態碼、`ToSchema` 型別）時，後端的 `snapshot` 測試會失敗。確認變動符合預期後，用 `UPDATE_OPENAPI_SNAPSHOT=1 cargo test --test openapi_contract snapshot` 更新快照，與程式一起提交。`info.version` 不納入比對。
- 快照變了，前端 MSW 假回應與請求若不符會在前端測試失敗，一併修正。CI 在 `docs/api/openapi.json` 變動時兩邊都會跑。
- `ToSchema` 型別名稱在整個後端不可重複（utoipa 以名稱註冊 schema，同名會互相覆蓋）。

## 規格決策流程

`docs/specs/` 是專案規則的唯一來源。Issue 負責討論與追蹤，不重複規則細節。

| 位置 | 放什麼 |
| --- | --- |
| `docs/specs/decisions.md` | 所有已確認的決策，以及尚未決定的清單 |
| `docs/specs/<規格>.md` | 較長的技術設計（例如 `S-08.2-auth-verification.md`） |
| 規格 Issue（`S-xx.n`） | 討論尚未決定的事項；決定後內文只留文件連結，並關閉 |
| 功能 Issue（`F-xx`） | 要做的工作與驗收條件；「規格依據」段落連到 `docs/specs/` |

決定一項規格的步驟：

1. 在對應的規格 Issue 討論，並取得需求方確認。
2. 開 PR 更新 `docs/specs/`，commit 類型用 `docs`，並以 `Closes #<規格 Issue>` 關聯。
3. PR 合併後，規格 Issue 自動關閉；被它 block 的功能 Issue 即可移到 `Ready`。

之後要修改已決定的規則，一樣經 PR 修改 `docs/specs/`，並在 PR 說明受影響的功能 Issue。

## SDD + TDD 工作流程

1. **SDD：先固定規格。** Issue 需連結來源需求，描述使用者情境、成功與失敗流程、資料／權限邊界、錯誤或等待狀態，以及可觀察的驗收條件。未定義事項標為待確認，不自行補成產品決策。
2. **TDD：先寫會失敗的測試**，再做最小實作，最後在本 Issue 範圍內整理程式。
3. **AI 功能**：以固定情境與行為評分準則驗收，不要求生成文字逐字相同，並記錄提示／規則版本。
4. **測試不能靠時間**：後端測試（整合與單元）不要「睡一段時間再斷言」、不要用耗時當斷言、不要數連線池取用次數，也不要用不到 1 秒的逾時等預期成功的結果；機器一慢就會偶發失敗。改成等明確的事件或輪詢實際結果（`backend/tests/common/mod.rs` 有 `wait_until_ai_called`、`wait_until_background_idle`、`wait_until_blocked_on_lock`）。CI 的 `Test flake lint` 會擋，規則與 `flaky-ok` 的用法見 [`scripts/test-flake-lint/README.md`](scripts/test-flake-lint/README.md)。
5. **被糾正過的寫法由 lint 擋**：審查或事後修正指出過的錯誤寫法，能從程式碼看出來的都寫成規則，CI 的 `Pattern lint` 與前端 lint 會擋。規則、例外與新增方式見 [`scripts/pattern-lint/README.md`](scripts/pattern-lint/README.md)。
6. **完成條件**：
   - 規格、測試與實作一致，新增測試通過
   - 權限與個資條件有測試證據
   - 必要文件已同步更新

## 資安注意事項

- 不得 commit 金鑰、憑證或 `.env` 檔；本機設定放在 `.env`（已被 `.gitignore` 排除）。
- 測試只使用合成資料，不使用真實學生資料。
- 應用程式的管理介面中，每則訊息以 `message` 代替（系統管理者僅能透過資料庫或備份讀取原文）；日誌不記錄機敏內容。細節見 [AGENTS.md](AGENTS.md#資安與個資底線)。

## 常見問題

**找不到 `Ready` 的任務怎麼辦？**
在「待辦總表」看 `Backlog` 的 Issue 被哪些前置擋住。前置通常是未決定的規格（`Spec`）或尚未完成的任務；可以協助推動該規格的討論，或詢問維護者。

**Issue 寫的和 `docs/specs/` 不一樣，聽誰的？**
以 `docs/specs/` 為準，並在 Issue 留言告知，讓維護者修正 Issue。

**做到一半，發現規格沒有定義某種情況？**
不用停工。先採用影響最小、容易改回來的暫定做法，在 PR 標示為待確認並列出替代方案；若需要需求方決定，由維護者開規格 Issue 或更新既有的規格 Issue，確認前不合併受影響的部分。會影響資料可見範圍、無法復原或推翻已確認決策的，要先問。

**CI 的 commitlint 失敗了？**
代表有 commit 訊息不符合格式。若是最近一個 commit 且還沒被別人拉取，可以 `git commit --amend` 修改訊息後 `git push --force-with-lease`（**只能對自己的分支這樣做**）。不確定怎麼修時，請詢問維護者。

**不小心在 `main` 上 commit 了？**
先不要 push。執行 `git switch -c <新分支名稱>` 把這些 commit 帶到新分支，再依一般流程開 PR；本機的 `main` 之後用 `git switch main && git reset --hard origin/main` 回到遠端狀態（這會丟棄本機 `main` 上未推送的改動，請先確認都已在新分支上）。

**可以一個 PR 完成好幾張 Issue 嗎？**
原則上不行：一個 PR 對應一張葉節點 Issue。若兩張 Issue 真的無法分開，請先在 Issue 留言與維護者確認。

**使用 AI 工具（Claude Code、Codex、Cursor 等）開發可以嗎？**
可以，請讓它讀取 `AGENTS.md`。AI 產生的程式碼一樣要遵守本文件的所有規則，並由你負責確認與測試。
