# 驗證手段總覽

這份文件說明每一種檢查負責找哪類問題、何時執行、沒過時怎麼處理。新增檢查前先看這裡，避免重複。

## 檢查與分工

| 檢查 | 找什麼問題 | 何時執行 | 擋合併 |
| --- | --- | --- | --- |
| 後端測試（`backend/tests`） | 功能規則、資料庫行為 | 每個 PR | 是 |
| [授權矩陣](#授權矩陣) | 任何端點漏了登入、角色、擁有者或 CSRF 檢查 | 每個 PR（後端測試的一部分） | 是 |
| 前端單元測試、MSW 契約檢查 | 畫面邏輯；假後端與 OpenAPI 不一致 | 每個 PR | 是 |
| 前端 e2e（`frontend/tests/e2e`） | 點擊流程、截圖差異、axe 無障礙 | 每個 PR | 是 |
| [真後端 e2e](#真後端-e2e)（`frontend/tests/fullstack`） | 前後端接在一起才會壞的流程；真後端與 OpenAPI 不一致 | 每個 PR | 否 |
| [CodeQL](#codeql)（`codeql.yml`） | 程式碼中的注入、路徑穿越等資料流弱點 | 每個 PR 掃有改到的語言；`main` 與每週掃全部 | 否 |
| [相依套件與工作流程](#相依套件與工作流程)（`supply-chain.yml`） | 套件的已知弱點、GitHub Actions 的危險寫法 | 相關 PR、每晚 | 否 |
| `cargo audit`、映像的 Trivy 掃描 | 後端套件與映像的已知弱點 | 相關 PR | `cargo audit` 是 |
| [Fuzzing](../../backend/fuzz/README.md)（`fuzz.yml`） | 沒想到的輸入造成 panic、5xx 或內容錯誤 | 每晚、改到 fuzzing 的 PR | 否 |
| [ZAP 主動掃描](security-scan.md)（`zap-scan.yml`） | 執行中系統的注入、標頭與設定問題 | 每晚、加 `zap-scan` 標籤的 PR | 否 |

GitHub 的 secret scanning（含 push protection）與 Dependabot 警示也已開啟，在 repo 的 Security 頁查看。

## 夜間檢查沒過時

三個夜間流程沒過時，會開啟或更新標題固定、標籤為 `security` 的 issue，沒有跑完也算沒過：

| issue 標題 | 先看哪裡 |
| --- | --- |
| `[Fuzz] 夜間 fuzzing 有新發現` | artifact `fuzz-crashes` 裡的輸入；依 fuzzing 說明重現，修好後放進 `seeds/` |
| `[弱掃] 夜間 ZAP 主動掃描有新發現` | artifact `zap-reports`；確認是誤判才加進 `baseline.tsv` |
| `[相依套件] 夜間檢查有已知弱點` | 執行紀錄的 Summary；先更新 lockfile，無法更新才在 `backend/.cargo/audit.toml` 或 `.github/zizmor.yml` 寫明理由 |

本 repo 是公開的，issue 與 artifact 也是公開的。發現可被利用的漏洞時，細節改用 GitHub 的 private security advisory。

## 授權矩陣

[`backend/tests/g7/authz_matrix.rs`](../../backend/tests/g7/authz_matrix.rs) 從 OpenAPI 文件產生請求，所以新端點會自動納入：

- 除了 `PUBLIC` 清單，每個端點未登入都回 401。
- 每個寫入端點在 `Origin` 缺少或不符時都回 403 `csrf`。
- 每個端點允許哪些角色，與 [`authz_matrix.tsv`](../../backend/tests/g7/authz_matrix.tsv) 相同；`/api/admin/` 只有管理者能用。
- 別班的教師與學生用真的 id 存取 A 班的私有資源時，一律 403 或 404，資料也沒有被改動。
- 讀取全部 GET 端點，別班的人看不到 A 班的任何 id 與對話原文；教師看不到進行中對話與個人練習的原文；管理者看不到任何對話原文（S-02.1）。

管理者發放學生點數 `POST /api/admin/students/{id}/points` 只有 admin 可用；對學生、教師、名單外帳號均為 403，未登入為 401。交易、輸入、稽核及並行防重複由 `backend/tests/g2/admin_points.rs` 驗證。

新增端點後測試失敗時：

| 訊息 | 處理 |
| --- | --- |
| 角色權限與 `authz_matrix.tsv` 不同 | 執行 `UPDATE_AUTHZ_MATRIX=1 cargo test --test g7 authz_matrix`，在 PR 逐行確認差異 |
| 請在 `Scene::id`／`Scene::body` 補上 | 填入 A 班的資源或合法本文；題庫、書庫這類全域資源改加進 `SHARED_PREFIXES` |
| OpenAPI 沒有記載的狀態碼 | 在 `#[utoipa::path]` 補上，並更新契約快照 |

## 稽核決定

[`backend/tests/g2/audit_coverage.rs`](../../backend/tests/g2/audit_coverage.rs) 要求每個寫入端點都決定要不要寫稽核。測試失敗時：

| 訊息 | 處理 |
| --- | --- |
| 還沒決定要不要稽核 | 在 `DECISIONS` 填 `Audited`（並補整合測試斷言確實寫入）或 `Exempt` 與理由 |
| 資料庫不接受這些動作 | 新增 migration 擴充 `audit_logs_action_check` |
| 請改用 audit::record | 稽核一律經過 `backend/src/audit.rs`，並與業務變更放在同一個交易 |

## 真後端 e2e

除了流程本身，每個測試都會檢查瀏覽器收到的 API 回應是否符合 OpenAPI；`contract.spec.ts` 另外以三種身分讀取全部 GET 端點。執行方式見 [`frontend/README.md`](../../frontend/README.md)。

## CodeQL

掃描 GitHub Actions、JavaScript／TypeScript、Python 與 Rust，規則是 `security-extended`。

- **PR**：只掃有改到的語言，判斷規則在 [`codeql-scan-needed.sh`](../../.github/scripts/codeql-scan-needed.sh)。沒掃的語言上傳空結果，GitHub 才能比較 PR 與 `main`；所以 PR 上顯示某個語言沒有警示，不代表這次掃過，要看 `Analyze (<語言>)` 的紀錄。
- **`main` 與每週排程**：四種語言都掃，警示的狀態以這裡為準。
- repo 設定裡的 CodeQL default setup 必須關閉。兩者不能並存：開著時 GitHub 會拒收這個 workflow 的結果。
- 新增語言時，同時改 `codeql.yml` 的 `matrix` 與判斷規則。

## 相依套件與工作流程

- **Dependency review**：PR 新加入或升級的套件有 high 以上的已知弱點時失敗。
- **zizmor**：檢查 GitHub Actions，第三方 action 要釘 commit hash。只報高風險；例外寫在 [`.github/zizmor.yml`](../../.github/zizmor.yml)。
- **夜間稽核**：對 `main` 的每個 lockfile 執行 `cargo audit` 與 `npm audit`，新公布的弱點不必等到有人改相依才發現。

## 沒有涵蓋的部分

- 語音 WebSocket 的訊息格式沒有 fuzzing；ZAP 也不掃 SSE 與 WebSocket。
- AI 回覆的品質由行為評分負責，不在這些檢查內。
- 負載與容量沒有自動檢查。
