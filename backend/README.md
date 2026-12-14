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
| `tests/` | 整合測試。`common/` 是共用輔助；`g0`～`g7` 依主題分組，每組是一個測試 crate，組內檔案以 `mod` 收攏 |
| `examples/` | 可執行的範例與評估執行器（`try_*.rs`，會呼叫真實模型的需要 API key）；`e2e_server.rs` 供跨前後端 E2E 使用；`data/` 放範例資料 |
| `eval/` | AI 行為評估的測資、說明與論證樹資料，見 [eval/README.md](eval/README.md) |

## `src/` 模組索引

`src/` 目前是扁平的模組結構。下表依領域列出各模組，方便找程式；**表中只是分類，檔案尚未搬進子目錄**。新增模組時請同步更新這張表。

### 入口與共用基礎
`main.rs`、`lib.rs`、`config.rs`、`error.rs`、`mutex.rs`、`pagination.rs`、`logging.rs`、`telemetry.rs`、`trace_spans.rs`、`metrics.rs`、`openapi.rs`、`client_ip.rs`、`request_stats.rs`、`access_log.rs`

### 身分、登入與權限
`auth.rs`、`auth_store.rs`、`identity.rs`、`password.rs`、`login_rate_limit.rs`、`accounts.rs`、`roster.rs`、`roster_store.rs`、`admin_audit.rs`

### 教室與題目
`classrooms.rs`、`classroom_store.rs`、`classroom_ai_settings.rs`、`classroom_ai_store.rs`、`catalog.rs`、`activity_store.rs`、`topic_dimensions.rs`、`topic_translations.rs`

### 對話與回覆
`chat.rs`、`reply.rs`、`dimension_dialogue.rs`、`json_reply.rs`、`lang_check.rs`、`pii.rs`、`claims.rs`、`summary.rs`、`summary_translation.rs`、`argument_tree.rs`、`main_argument_tree.rs`

### AI 供應商與金鑰
`ai.rs`、`ai_route.rs`、`ai_providers.rs`（含 `ai_providers/tests.rs`）、`genai_provider.rs`（含 `genai_provider/tests.rs`）、`key_pool.rs`、`system_ai.rs`、`system_key_store.rs`、`teacher_keys.rs`、`teacher_key_store.rs`、`teacher_key_crypto.rs`、`teacher_key_usage.rs`、`admin_teacher_keys.rs`、`google_translation.rs`

### AI 工作與用量
`ai_jobs.rs`、`ai_job_store.rs`、`ai_usage.rs`、`usage_api.rs`、`user_limit.rs`

### 語音
`voice.rs`、`voice_orchestrator.rs`、`voice_sentence.rs`、`voice_vad.rs`、`voice_nodes.rs`、`voice_service_nodes.rs`、`cascade.rs`、`admin_voice_nodes.rs`、`admin_voice_service_nodes.rs`

### 書目與推薦
`books.rs`、`book_store.rs`、`book_works.rs`、`book_editions.rs`、`book_import.rs`、`book_sources.rs`、`book_web_search.rs`、`book_verifications.rs`、`book_recommendations.rs`（含 `book_recommendations/`：`evaluation.rs`、`selection.rs`、`selection_prompt.txt`、`store.rs`、`trace.rs`、`verification.rs`、`verification_prompt.txt`）

### 雷達、點數與成就
`radar.rs`、`radar_scoring.rs`、`radar_store.rs`、`dashboard.rs`、`points.rs`、`tasks.rs`、`purchase.rs`、`achievements.rs`、`achievement_admin.rs`、`student_notifications.rs`

### 公告、客訴、示範與維運
`announcements.rs`、`complaints.rs`、`mail.rs`、`demo.rs`、`admin_health.rs`、`service_monitor.rs`、`diagnostics.rs`、`error_fingerprints.rs`

## 慣例

- 單元測試寫在對應模組檔案內（`#[cfg(test)]`），跨模組的行為放在 `tests/`。
- 新增 API 要加 `#[utoipa::path]` 並同步更新 `docs/api/openapi.json`（見 [CONTRIBUTING.md](../CONTRIBUTING.md#api-契約快照)）。
- 測試不靠固定睡眠；等待條件見 `tests/common/mod.rs` 的 `wait_until_*`。
