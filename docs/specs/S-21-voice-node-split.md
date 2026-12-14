# S-21 即時語音拆成獨立節點（`socrates-voice`）

> **狀態：已決定（需求方 2026-12-14 追認，[#976](https://github.com/2026software-3/socrates-chat/issues/976)）。** 節點與本體轉接已實作；內建引擎尚未移除，正式環境尚未部署。取捨過程見 `decisions.md` 的 S-21。標示「暫定」「待實測」的數字不是驗收條件。線上格式（wire format）的正本放在新 repo（`2026software-3/socrates-voice` 的 `docs/protocol.md`），本檔只定責任切分、行為與遷移。

## 1. 目標與範圍

- **目標**：即時語音（偵測開口、辨識、斷句、合成、打斷的語音面）獨立成自己的 repo 與行程；只改語音不需要重新部署或測試本體；節點經內網（tailnet）以位址加入本體。
- **範圍**：VAD（Silero）、Smart Turn、ASR／TTS 後端（Whisper、Kokoro 與其映像、基準測試）、語音側的斷句與「聽到多少」的推算。
- **不做**：瀏覽器直連節點（學生的瀏覽器到不了 tailnet，且驗證與同網域部署在本體，S-08.1）；節點存取資料庫或知道使用者身分；改變瀏覽器與本體之間的事件格式（前端不動）；節點自行註冊。

## 2. 責任切分

切線的原則：**會因為「改語音效果」而變的放節點；會因為「改對話規則」而變的留本體。**

| 屬於節點（`socrates-voice`） | 屬於本體（`socrates-chat`） |
| --- | --- |
| VAD、Smart Turn、最短語音長度、靜音門檻 | 瀏覽器 WebSocket、登入與角色、Origin 檢查、一位學生一場、場次上限 |
| ASR／TTS 後端與其節點池、重試、依說話順序排序 | 節點登錄、選節點、健康探測、連線失敗改選（沿用 S-19） |
| 學生說話中累積多段、說完才交出一輪（`turn.ready`） | 維護模式、字數上限、`submit_message`／`rejoin_message`／`save_unsent_message` |
| 三語增量斷句、逐句合成、分塊送出 | AI 回覆串流（用量、提示、遮蔽、存檔、教室 AI 路由） |
| 依播放位置推算學生聽到的字數 | 把聽到的字數存進 `messages.heard_chars`、退額度、併句判斷（`last_reply_unheard`） |
| 語音漏斗指標（`speech_detected`…`transcribed`） | 回合失敗碼與 `socrates_voice_turn_failures_total`、`delivered` 階段 |

節點**不知道** `user_id`、`conversation_id`、教室、題目，也沒有任何回呼本體的網址或密鑰。語音內容只在記憶體（S-05.4）。

## 3. 架構

```text
瀏覽器 ── WS /api/conversations/{id}/voice ── 本體（驗證、對話、LLM、存檔）
                                                │  WS（內網）：音訊、回覆文字、控制事件
                                                ▼
                                          socrates-voice 節點（VAD → ASR → 斷句 → TTS）
                                                │  HTTP（節點內部設定）
                                                ▼
                                          ASR／TTS 服務（Whisper、Kokoro，可多台）
```

- 瀏覽器與本體之間的事件（`sglang.input_audio.accepted`、`response.*`、`socrates.turn.*` 等）**完全不變**，由本體把節點事件翻成這些事件；前端不用改。
- 連線由**本體主動連節點**（與 S-19 的 `relay` 同方向）。節點只需要開一個埠，不需要知道本體在哪。
- 瀏覽器與節點之間多一跳。tailnet 內增加的延遲**待實測**，量測方式見第 8 節。

## 4. 節點契約（版本 1）

| 項目 | 規格 |
| --- | --- |
| 會話端點 | `ws(s)://{host}:{port}/v1/session`，一場語音一條連線 |
| 健康端點 | 同主機同埠 `GET /health`，回 JSON：`{"protocol":[1],"ready":true,"sessions":0,"max_sessions":4}`。HTTP 2xx 且 `protocol` 含本體支援的版本才算健康 |
| 版本協商 | 本體只連 `protocol` 含自己支援版本的節點；版本不合就標為不健康（不是靜默壞掉），這是「只改語音不影響本體」的保險 |
| 驗證 | 主要靠 tailnet ACL 與只綁內網介面（S-19.1 第 6 節）。另有**可選**的 bearer 密鑰：節點與本體各設同一組密鑰（節點端為環境變數 `VOICE_NODE_TOKEN`；本體端，環境節點用 `VOICE_NODE_TOKEN`，管理頁登錄的 `session` 節點在表單填入同一組值）。設定後 `/v1/session` 與 `/metrics` 要求 `Authorization: Bearer <token>`，不符回 401 且不升級連線；`/health` 不需密鑰。未設定時行為與沒有密鑰相同。管理頁登錄的密鑰以 `TEACHER_KEY_ENCRYPTION_KEYS` 加密後存入 `voice_service_nodes.token_ciphertext`，只能設定或清除，不回傳明文；管理頁只顯示是否已設定。管理頁修改 `session` 節點時，通訊協定、主機或埠改變而沒有同時填入新密鑰，就清除已保存的密鑰，避免把它送到別台主機。傳輸加密見下一列。密鑰不進日誌；比對採常數時間。 |
| 傳輸加密 | 本體支援 `https://`（以 `wss` 連線，信任公開 CA；不信任自簽或私有 CA）。明文 `http://` 只限本機（loopback、`localhost`）與 tailnet（`100.64.0.0/10`、`fd7a:115c:a1e0::/48`、`*.ts.net`）位址；其他位址在管理頁登錄時回 400，寫在 `VOICE_NODE_URL` 則不使用該節點並記警告。節點本身只提供 HTTP，要用 `https` 時在節點前放反向代理。**節點與本體不在同一台主機時，要用 `https` 或 VPN。** 部署者可用環境變數 `VOICE_NODE_ALLOW_INSECURE_HTTP=1`（預設關閉）表示節點所在網路可信（例如同一份 compose 的 `http://voice-node:8300`）：明文 `http://` 不再限本機與 tailnet，密鑰與語音以明文傳送，啟動時記一次警告；管理頁的「只允許內網寫法」限制不受影響。 |
| 位址限制 | 沿用 S-19 7.1 的「只允許內網寫法」檢查（管理頁登錄的節點；環境變數 `VOICE_NODE_URL` 不受此限） |

### 4.1 本體 → 節點

| 訊框 | 內容 |
| --- | --- |
| 文字 `session.start` | `{"type":"session.start","v":1,"language":"zh"\|"en"\|"es"}`，連上後第一個訊框 |
| 二進位 | 學生音訊：PCM16 小端、16 kHz、單聲道，原樣轉送（不再 base64） |
| 文字 `reply.start` | `{"reply_id":<u32>}`，本體配發；新一輪回覆開始 |
| 文字 `reply.text` | `{"reply_id","delta"}`，AI 回覆的文字增量 |
| 文字 `reply.end` | `{"reply_id"}`，文字已全部送完 |
| 文字 `reply.cancel` | `{"reply_id"}`，停止產生與合成 |
| 文字 `playback.position` | `{"reply_id","played_ms"}`，瀏覽器回報實際唸出的毫秒數 |
| 文字 `session.end` | 結束 |

### 4.2 節點 → 本體

| 訊框 | 內容 |
| --- | --- |
| 文字 `session.ready` | `{"v":1}`，收到 `session.start` 且模型就緒後回 |
| 文字 `speech.started` / `speech.stopped` | 偵測到開口／一段有效語音結束 |
| 文字 `utterance.transcribed` | `{"text"}`，一段辨識完成（依說話順序）；本體轉成給瀏覽器的 `…transcription.completed` |
| 文字 `utterance.discarded` | `{"reason":"empty_transcript"}` |
| 文字 `utterance.too_short` | 無內容，一段語音太短、未送辨識（漏斗的 `too_short` 階段）。本體只記錄，不通知瀏覽器（與內建引擎相同） |
| 文字 `turn.ready` | `{"text"}`，節點累積的完整一輪（說完、辨識都完成）；本體收到後走 `submit_message` |
| 二進位 | 回覆音訊：前 4 位元組為大端 `reply_id`，其後 PCM16 小端、24 kHz、單聲道。本體丟棄 `reply_id` 不是目前回覆的訊框 |
| 文字 `reply.heard` | `{"reply_id","chars"}`，學生聽到的字數推算；每次 `playback.position` 與 `reply.cancel` 後各回一次，本體每次覆寫保存 |
| 文字 `reply.done` | `{"reply_id"}`，文字與音訊都送完 |
| 文字 `reply.failed` | `{"reply_id","code":"tts_failed"}` |
| 文字 `error` | `{"code":"asr_failed"\|"vad_failed","recoverable":bool}`；`recoverable:false` 時節點隨後關閉連線 |

規則：
- **序號與順序**：`reply_id` 由本體配發且單調遞增；節點對已取消或過期的 `reply_id` 的音訊一律不再送。
- **前向相容**：節點與本體都必須忽略不認得的 `type` 與多餘欄位。新增事件不改版本；改變既有事件的意義才升 `v`。
- **本體端逾時**：連線建立 3 秒內沒收到 `session.ready` 視為連線失敗，走 S-19 5.2 的改選一次。
- **節點端逾時**：20 秒沒收到任何訊框（含音訊）就結束場次，等同現行的存活偵測。
- 日誌（兩邊）不記 `text`、`delta` 與音訊。

## 5. 本體的改動

- 新增「節點場次」狀態機（取代 `voice_orchestrator::run_session` 的對話側）：把節點事件接進既有的 `submit_message`、`rejoin_message`、`begin_text_stream`、`record_heard`，其中語音面邏輯（VAD、ASR、斷句、TTS）全部移出。
- 沿用語音服務節點登錄（`voice_service_nodes`，種類 `session`：健康探測、選節點、場次名額、連線失敗改選）。schema 變更有兩筆往前加的 migration：`20261212000100` 讓 `kind` 的 CHECK 加入 `session`；`20261214000100` 新增 `token_key_id`、`token_ciphertext`（加密密鑰），並限定只有 `session` 節點可以有密鑰。原先規劃的 `token_hash` 與 `protocol` 欄位不需要：版本由每次健康探測讀取 `/health` 的 `protocol`。
- 健康探測讀 `/health` 的 `protocol` 欄位（`node_health_ok`）；環境節點（`VOICE_NODE_URL`）帶上 `VOICE_NODE_TOKEN`；管理頁登錄的 `session` 節點帶上自己加密保存的密鑰。401 會標記節點不健康，日誌只寫節點編號，不寫密鑰。
- 管理頁沿用 `admin/services`：同一個對話框新增「語音節點」（位址、場次上限、暫停）。
- **移除（最後一步，見第 7 節）**：`voice_vad.rs`、`voice_sentence.rs`、`voice_orchestrator.rs` 的語音面、`voice_service_nodes.rs` 與 `admin_voice_service_nodes.rs`、`VOICE_*` 環境變數、`ort` 與 `rustfft` 依賴、舊 sglang cascade 路徑（`cascade.rs` 的 `relay` 與 `/internal/cascade/*`）。資料表照 forward-only 規則另開 migration 清理。

## 6. 新 repo `socrates-voice`

- 位置：`2026software-3/socrates-voice`（公開，與本體同組織與授權）。
- 內容：Rust 節點（VAD、Smart Turn、場次、斷句、聽到字數推算）、Python ASR／TTS 服務（`whisper-server.py`、`kokoro_server.py` 與各映像）、docker compose、基準測試腳本、語音相關規格（Whisper 效能、Kokoro 評估）、`docs/protocol.md`（線上格式正本與符合性測試資料）。
- 本體 repo 只留：本體側狀態機、節點登錄與管理頁、契約的符合性測試（用同一份 fixture 對假節點跑）。
- 版本：節點與本體各自發版；契約相容靠第 4 節的版本協商，不靠同步部署。
- 資安：CI、依賴掃描、`cargo clippy -D warnings`、`ruff` 沿用本體的標準；測試資料只用合成語音。

## 7. 遷移步驟（每一步可獨立合併、可回退）

1. **建 repo、搬 Python 服務**（不動本體行為）：用 `git filter-repo` 保留 ASR／TTS 相關檔案的歷史；本體的 `docker-compose.yml` 改為引用新 repo 的映像。
2. **契約與符合性測試**：`docs/protocol.md` 與 fixture；本體端的假節點測試先寫（會失敗）。
3. **節點實作**：把 `voice_vad.rs`、`voice_sentence.rs` 與協調器的語音面搬進節點，通過同一份符合性測試。
4. **本體加節點場次模式**：與內建引擎並存，依節點的 `protocol` 決定走哪條；此時沒登錄新節點，行為與現在完全相同。
5. **staging 切換**：在 staging 登錄新節點，驗證延遲、打斷、聽到字數、容錯（對照 S-19.1 3.1 的失敗碼）。正式環境切換另需維護者核准，沿用現有 staging→正式流程。
6. **移除內建引擎與 ASR／TTS 節點池**：正式環境的語音實際在節點路徑上穩定運作一天以上後（2026-12-14 維護者決定），才一次移除第 5 節列出的舊程式碼。在此之前不移除。

**回退**：第 4–5 步內建引擎都還在，把節點暫停或不登錄即回到現狀；第 6 步之後的回退是 revert 加重新部署。

## 8. 驗收與量測（暫定）

- **符合性**：同一份 fixture 對「假節點」測本體、對「假本體」測節點，兩邊都通過。
- **行為不變**：第 5 步前後，打斷、併句（`last_reply_unheard`）、聽到字數、辨識重試、`recoverable` 失敗的既有測試（`backend/tests/voice*.rs`）語意不變。
- **延遲**：量「學生說完到第一段音訊」與「開口打斷到回覆取消」，內建引擎與節點模式各量一次，差值寫進本檔；這個差值**待實測**，目前不設通過門檻，由維護者看數字決定能否接受。
- **隔離**：只改節點 repo 的語音參數（例如靜音門檻、斷句），本體 CI 不需要重跑也不受影響。

## 9. 已決定與待量測

已決定（2026-12-14，維護者）：

- **可選 bearer 密鑰**：要有，但可選（見第 4 節「驗證」）。
- **漏斗指標取數**：由節點事件回報給本體，本體彙總到 `socrates_voice_turn_funnel_total`；節點 `/metrics` 不再暴露漏斗計數（見第 4.2 節與 `too_short` 事件）。
- **第 7 步第 6 項的穩定期**：一天。正式環境的語音實際在節點路徑上穩定運作一天以上，才移除內建引擎。
- **ORT 動態庫打包**：沿用現行 `ORT_DYLIB_PATH` 做法，Docker 映像細節在實作時決定。

仍待量測：

- 多一跳的實測延遲是否可接受（真實 tailnet 與硬體上的量測尚未做；本機環回測試的結果見 PR 說明）。
