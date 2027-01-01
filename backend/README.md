# backend 館藏目錄

Rust + Axum 後端。啟動與測試指令見根目錄 [README](../README.md) 與 [AGENTS.md](../AGENTS.md)。

## 目錄結構

| 路徑 | 內容 |
| --- | --- |
| `Cargo.toml`、`Cargo.lock`、`rust-toolchain.toml`、`clippy.toml` | 套件定義、鎖定版本、工具鏈與 lint 設定 |
| `src/` | 程式本體，`lib.rs` 提供 `app()` router，`main.rs` 啟動服務（模組索引見下） |
| `src/bin/` | 獨立指令（`import-books`：匯入書目 CSV） |
| `src/demo/` | 示範帳號名單（`DEMO_MODE=true` 時使用） |
| `src/redoc/` | 內嵌的 API 文件頁與 Redoc bundle（授權見 [THIRD-PARTY-NOTICES](../docs/THIRD-PARTY-NOTICES.md)） |
| `migrations/` | sqlx migration，只往前新增，不修改已合併的檔案 |
| `tests/` | 整合測試。`common/` 是共用輔助；`g0`～`g7` 依主題分組，每組是一個測試 crate，組內檔案以 `mod` 收攏；其餘根目錄的 `.rs` 各自是獨立的測試 crate（契約、靜態規則、動態探索等） |
| `fuzz/` | cargo-fuzz targets、種子與執行腳本，見 [fuzz/README.md](fuzz/README.md) |
| `examples/` | 可執行的範例與評估執行器（`try_*.rs`，會呼叫真實模型的需要 API key）；`e2e_server.rs` 供跨前後端 E2E 使用；`data/` 放範例資料 |
| `eval/` | AI 行為評估的測資、說明與論證樹資料，見 [eval/README.md](eval/README.md) |

## `src/` 模組索引

`src/` 依領域分組：每個領域有一個根模組（`books.rs`），子模組放在同名資料夾（`books/`），子模組名稱不再重複領域前綴（`books::store`，不是 `book_store`）。HTTP 路由與 handler 通常寫在根模組，資料存取、外部呼叫與純邏輯放在子模組。新增模組時放進所屬領域，並同步更新這張表。

| 領域（根模組） | 子模組 | 內容 |
| --- | --- | --- |
| `auth` | `store`、`identity`、`extractors`、`oauth`、`profile`、`password`、`password_handlers`、`login_rate_limit` | 電子郵件／Google 登入、session、目前使用者與角色、密碼雜湊、登入限流 |
| `classrooms` | `store`、`roster`、`roster_store`、`ai_settings`、`ai_store` | 教室、修課名單、教室層級的 AI 模型設定 |
| `catalog` | `topics`、`activities`、`activity_store`、`student_catalog`、`topic_dimensions`、`topic_translations` | 題目與討論活動（`/api/topics`、`/api/activities`） |
| `chat` | `opening`、`turns`、`reply`、`dimension_dialogue` | 對話開場白、回合、SSE 串流回覆、維度對話提示 |
| `summary` | `teacher`、`translation`、`google_translation`、`claims`、`argument_tree`、`main_argument_tree` | 對話總結、總結翻譯、主張與論證樹 |
| `ai` | `prompts`、`summary_prompts`、`meta`、`route`、`providers`、`openai`、`genai_provider`、`book_openai`、`embeddings`、`key_pool`、`jobs`、`job_store`、`usage`、`usage_api`、`json_reply`、`newline_entities`、`lang_check`、`pii` | AI 呼叫介面與提示、供應商與模型路由、金鑰池、背景 AI 工作、用量統計、回覆解析、語言與個資檢查 |
| `teacher_keys` | `store`、`crypto`、`usage`、`admin` | 教師自備 AI 金鑰：加密保存、用量、管理介面 |
| `system_ai` | `key_store` | 系統 AI 設定與系統金鑰 |
| `voice` | `orchestrator`、`turn`、`upstream`、`sentence`、`vad`、`cascade`、`nodes`、`service_nodes`、`node_relay`、`node_health`、`admin_common`、`admin_nodes`、`admin_service_nodes` | 即時語音：串接流程、斷句、VAD、語音節點登錄與轉送 |
| `books` | `store`、`works`、`editions`、`import`、`sources`、`web_search`、`search_keys`、`description`、`http`、`verifications`、`recommendations`（含 `recommendations/`） | 書單、作品與版本、匯入、書目來源查證、AI 書目推薦 |
| `radar` | `scoring`、`store` | 能力雷達的 AI 評分與保存 |
| `achievements` | `admin` | 成就與成就管理 |
| `points` | `admin` | 點數帳本、歷史與管理者發放 |
| `announcements` | `maintenance`、`translation` | 公告、維護模式與公告翻譯 |
| `off_topic` | `decisions` | 離題檢查（預設關閉，見 [off-topic-integration.md](../docs/off-topic-integration.md)） |
| `exploration` | 同層的 `exploration_store`（含 `repair`、`legacy_prompt`）、`exploration_socratic`（含 `prompts`、`reply_shape`）、`exploration_events`、`exploration_references`、`exploration_structured`、`exploration_debug`、`argument_registry`（含 `ops`、`state`）、`dialogue_scoring`、`concepts` | 動態維度對話（ADDC）：提示、論點帳本、計分與收尾；提示詞檔案見 [prompts/README.md](src/prompts/README.md) |
| `observability` | `logging`、`telemetry`、`trace_spans`、`metrics`、`error_fingerprints`、`request_stats`、`access_log`、`diagnostics`、`health`、`service_monitor`、`audit` | 日誌、追蹤、指標、錯誤指紋、請求統計、後台健康度與服務監控、稽核紀錄 |

不分組的頂層模組：

| 類別 | 模組 |
| --- | --- |
| 入口與共用基礎 | `main.rs`、`lib.rs`、`router.rs`（路由組裝）、`state.rs`（`AppState`）、`pipeline.rs`（HTTP 中介層）、`config.rs`（含 `config/`）、`error.rs`、`mutex.rs`、`pagination.rs`、`client_ip.rs`、`api_limit.rs`（整體 API 的頻率與並發上限）、`user_limit.rs`（每位使用者的呼叫次數限制）、`input_text.rs`（輸入文字的共用檢查）、`audit.rs`（稽核日誌的唯一寫入入口）、`openapi.rs`、`healthcheck.rs`、`startup_retry.rs`、`mail.rs` |
| 帳號與學生端功能 | `accounts.rs`、`dashboard.rs`、`tasks.rs`、`purchase.rs`、`outfits.rs`（三套造型）、`student_notifications.rs`、`care.rs`（學生談到自身安危時的固定回應） |
| 客訴與示範 | `complaints.rs`、`demo.rs`（含 `demo/`） |

## 慣例

- 單元測試寫在對應模組檔案內（`#[cfg(test)]`），跨模組的行為放在 `tests/`。
- 新增 API 要加 `#[utoipa::path]` 並同步更新 `docs/api/openapi.json`（見 [CONTRIBUTING.md](../CONTRIBUTING.md#api-契約快照)）。
- 測試不靠固定睡眠；等待條件見 `tests/common/mod.rs` 的 `wait_until_*`。
