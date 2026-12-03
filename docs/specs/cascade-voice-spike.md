# 伺服器端語音對話：Rust 直接協調（取代 sglang-omni Cascade）

2026-11-01 原先以 `sglang-omni==0.2.0` Streaming Cascade 驗證架構；2026-12-03 完成實測後改為 **Rust 後端直接協調（Route 3）**，移除 `sglang-omni`、`tts_adapter.py` 與 `patch_dialog.py`，並全面開放 **`zh-TW` / `en` / `es` 三語**。

> 未設定 `VOICE_VAD_MODEL`（且未設 `VOICE_ASR_URL`／`VOICE_TTS_URL`）時，仍相容舊的 `CASCADE_REALTIME_URL` 與 [S-19](S-19-voice-node-registry.md)。ASR／TTS 的節點可在管理頁新增編輯，見 [S-19.1](S-19.1-voice-service-nodes.md)（暫定）。

## 架構

```text
瀏覽器 ── WS /api/conversations/{id}/voice ── Rust 直接協調器（Axum）
                                                ├─ VAD / 斷句：pykeio/ort（Silero VAD v5 + Smart Turn v3.2）
                                                ├─ ASR：HTTP Whisper（`VOICE_ASR_URL`，Per-request language，msi_cubi 跑 Intel NPU）
                                                ├─ LLM：現有回覆流程（用量、提示、遮蔽、存檔、教室 AI 路由）
                                                └─ TTS：三語增量斷句 → HTTP Kokoro-82M（`VOICE_TTS_URL`，msi_cubi 跑 PyTorch Intel XPU；內建 OpenCC t2s）
```

- **設定與啟用**：設定 `VOICE_VAD_MODEL` 即啟用（皆未設時回退檢查 `CASCADE_REALTIME_URL` / S-19；只設 `VOICE_ASR_URL`／`VOICE_TTS_URL` 而沒設 `VOICE_VAD_MODEL` 時後端啟動失敗）。`VOICE_ASR_URL`／`VOICE_TTS_URL` 是節點池裡固定的環境節點，其他節點由管理頁新增（[S-19.1](S-19.1-voice-service-nodes.md)）；池裡沒有健康的 ASR 或 TTS 節點時語音回 `503 voice_unavailable`。選填：`VOICE_TURN_MODEL`（未設時以 1000 ms 靜音為準）、`VOICE_ASR_MODEL`（預設 `whisper-small`）、`VOICE_TTS_MODEL`（預設 `hexgrad/Kokoro-82M`）、`VOICE_TTS_VOICE`、`VOICE_MAX_SESSIONS`、`ORT_DYLIB_PATH`。
- **S-15.2／不變條件**：每輪開始前檢查維護模式；學生仍在說話（`is_speaking`）時延後開回覆（內建原 `patch_dialog` 不變條件）；回覆未出字前被打斷立即 `Abandoned` 退額度並於續說時走 `rejoin_message` 不加回合；音訊與 MP3 轉碼全程僅在記憶體處理（S-05.4）。
- **Kokoro TTS（`docker/cascade/kokoro_server.py`）**：共用單一 `KModel` 掛載 `z`／`a`／`e` 三語 `KPipeline`（預設聲線 `zm_yunjian`、`af_heart`、`ef_dora`），僅在中文路徑做 `OpenCC t2s`，並忽略 OpenAI 預設音色名稱（如 `alloy`）；支援 `response_format: "pcm" | "mp3"`（記憶體 pipe 呼叫 `ffmpeg`，無暫存檔），亦供 `POST /api/voice/speech` 直接使用（失敗可依 `OPENAI_TTS_FALLBACK_MODEL` 退回 OpenAI TTS）。
- **msi_cubi 實測分工**：OpenVINO NPU Whisper（`~712 MiB` RAM、0 CPU）+ PyTorch Intel XPU Kokoro 單鎖（不佔 CPU、`c4 6.82x` 吞吐）+ Rust 內建 `ort` VAD/Smart Turn（`~60 MiB` 推算、單純 `libonnxruntime.so` 動態載入）。

## 前端行為

`frontend/src/features/chat/voice/realtime/`：

| 模組 | 職責 |
| --- | --- |
| `pcm.ts` | 降到 16 kHz、PCM 與 base64 互轉 |
| `pcm-player.ts` | 24 kHz PCM 接續排程到 Web Audio，記錄實際唸出的時間 |
| `realtime-session.ts` | 一場連線：麥克風、WebSocket、播放與事件處理，擁有全部資源 |
| `voice-turn.ts` | 把語音回合接進對話串，adapter 不再 POST |
| `use-realtime-voice.ts` | 把連線接到 React |

- **何時啟用**：`GET /api/conversations/{id}` 的 `voice_realtime` 為真，且對話語言為 `zh-TW`、`en` 或 `es`。按「即時」才開麥克風與連線；回覆還在產生或最後一則學生訊息尚未回覆時不能開始，要先處理那則訊息。瀏覽器讀不到 WebSocket 升級失敗的原因（例如 409 `voice_session_active`：上一場還在收尾、或對方沒正常關閉的場次還沒被收掉）。伺服器回應之前連線被關掉或升級失敗時，先換新的 socket 重試最多兩次（約 1 秒、2 秒後；麥克風不放掉、序號從 0 重來），用完才視為無法使用；伺服器已經回應過之後斷線不重試，那是 `lost`。10 秒沒有任何回應不重試。仍然失敗時改用瀏覽器語音並提示，這次頁面不再嘗試。後端拒絕連線時會記一則 `voice connection rejected` 警告日誌（`reason`：`session_active`、`at_capacity`、`no_healthy_service_node`、`no_cascade_node`，不含使用者與對話）；`socrates_http_request_errors_total{route="/api/conversations/{id}/voice"}` 也有各錯誤碼的次數。
- **回合**：開口、斷句都由 cascade 決定，沒有 S-05.2 的 3 秒倒數；要結束時按「結束」。連線期間鎖住文字輸入，避免和語音回合交錯。
- **開口打斷與回音把關**：開口打斷強制開啟（#749 移除開關，`interruptible` 參數只剩測試與舊路徑使用）。持續上傳音訊，由後端偵測開口並自動取消回覆。
  喇叭的聲音會被麥克風收回去，伺服器的語音偵測分不出那是不是學生，AI 因此會被自己的聲音打斷、甚至把自己的話當成學生發言。所以**回覆出聲期間**（第一個音訊區塊到唸完，加上唸完後 500 ms 的殘響）上傳前先過 S-05.5 的開口偵測器（`BARGE_IN_DETECTOR.high`：前 1 秒校準回音音量、要比回音大 14 dB 以上並持續 360 ms）：沒確認是學生開口之前上傳靜音（序號仍連續，語音偵測才不會卡住），確認後先補送最近約 600 ms 留下的音訊再照常上傳，句首不會被吃掉。回覆還沒有聲音時（思考中）不攔，學生可以直接插話。被打斷時不再有殘響期，學生接著說的話不會被壓住。
- **打斷**：收到 `speech_started`，或學生按「說話」時，立刻清空本機播放，並以 `conversation.item.truncate` 回報實際唸出的毫秒數。手動打斷另外送 `response.cancel`。之後遲到的音訊與文字因回覆已中止而丟棄。
- **唸完才算結束**：cascade 約領先播放 1 秒，文字更早，所以回到聆聽要等 `response.done` 而且本機播完。之後重新讀取對話，同步階段、建議收斂與是否已結束。
- **畫面文字**：顯示 cascade 收到的回覆文字；打斷時可能比學生聽到的多。重新整理後顯示資料庫的完整回覆。

## Kokoro 替換驗證

Kokoro 的 GPU 單請求評估見 [`scripts/voice-benchmark/RESULTS.md`](../../scripts/voice-benchmark/RESULTS.md)。隔離容器以 RTX 4050 測試中文，Kokoro API 與 `sglang-omni` 原生 TTS 客戶端經轉接層均可取得 24 kHz PCM。該評估用 `zf_xiaobei` 與繁體原文，部署則是 `zm_yunjian` 與轉接層轉成的簡體文字，數字只能當量級參考。這不代表 Rust／WebSocket／ASR 的完整語音鏈路已用 Kokoro 重測，或已確認多人容量；部署前須以部署設定重測。

## 先前 Qwen 實測結果

以下為替換前 Qwen 的結果，不代表 Kokoro 鏈路；都使用合成語音，LLM 為假回覆。

| 項目 | 結果 |
| --- | --- |
| 完整鏈路 | 通過，含真的 Rust、WebSocket 代理與 cascade |
| GPU | 待機 4994 MiB，峰值 5512 / 6141 MiB |
| 說完到第一段音訊 | 約 2.9 秒：斷句 0.9、CPU 辨識 1.4、其餘 0.6（不含真實 OpenAI 延遲） |
| 打斷 | 再次開口後約 0.22 秒取消回覆 |
| 歷史裁切 | 38 字回覆打斷後保留聽到的 23 字；第一句沒唸完時整則不留。以句子為單位 |
| 繁體回覆經轉接層 | 測試中沒有暴走，樣本只有幾輪，不足以下結論 |

## 已知問題

- **音訊保存：** 應用程式只轉送不落地；S-05.4 的不保存還要查證 cascade 內部。
- **打斷與歷史：** cascade 的 `sglang.response.heard` 只到整句，後端用 `sglang.response.progress` 與瀏覽器回報的播放位置在句內按比例推算，還沒有進度點時以每秒 3.5 字估算，少於 4 字算沒聽到；沒有聲音就被取消則算 0。結果存進 `messages.heard_chars`，`content` 留完整回覆供稽核。AI 的上下文、對話 API 與總結都只用聽到的部分，一個字都沒聽到的回覆不算存在。打斷的當下畫面仍可能比聽到的多，重新載入後才一致。階段判斷與用量仍照完整回覆計算。
- **回合失敗：** 回覆沒有存成或學生訊息存不進去時，後端送 `socrates.turn.failed`（不經過 cascade）；瀏覽器結束語音，這一輪標成可重試。學生訊息本身沒存到時，畫面上的這句話在重新載入後會消失。語音回合遇到「最後一則是沒有回覆的學生訊息」時（上一輪回覆沒產生就被取消、瀏覽器逾時關線後重連，新會話沒有記憶），舊的節點中繼路徑不回 `unanswered_message`，改走下面「併句」的存法：這句話存成獨立的一則學生訊息，回合數不變，AI 一次回答兩句；Rust 直接協調的路徑（S-19.1）則在交易內拒絕疊在未回覆訊息上（`unanswered_message`），該輪以 `submit_failed` 失敗，要先在對話中按「重試」讓上一輪完成。教室的 AI 不可用（沒有可用的教師 key 等，S-03.1／F-40.7）時，通知帶 `"code": "classroom_ai_unavailable"`，與文字對話同一個代碼；Rust 直接協調的路徑（S-19.1）其餘失敗也帶原因碼 `vad_failed`、`asr_failed`、`submit_failed`、`ai_failed`、`tts_failed`（見 [S-19.1 §3.1](S-19.1-voice-service-nodes.md)），舊的節點中繼路徑其餘失敗沒有 `code`；語音的 LLM 段與文字對話走同一條路徑，用教室的對話模型、教師 key、輪替與備援，過渡中教室沿用系統 key，語音辨識與合成完全不碰教師 key。
- **併句：** 回覆一個字都沒被聽到時，cascade 把前後兩句學生發言併成一則。內部 LLM 端點依學生訊息數與開頭比對：回覆完全沒被聽到就把接著說的話存成獨立的一則學生訊息（畫面上是兩個泡泡，重新整理後也一樣），但回合數不變（需求方 2026-11 確認）；學生聽到一部分時則是新的一則、回合數加一。比對基準只在保存成功後更新，同一場的請求逐一處理。這依賴 cascade 目前的併句格式（以空格連接）。畫面上兩段在語音進行中仍分開顯示，重新載入後才併成一則。
  **沒有回覆的學生訊息（2026-11-16）：** 併句比對只在同一個語音會話內有效。重連後新會話沒有 `spoken` 記憶，cascade 的歷史也只有新的一句，比對不出前一句；此時若資料庫最後一則是沒有回覆的學生訊息，內部 LLM 端點仍以 `rejoin_message` 保存（獨立一則、回合數不變、取得回覆權）並回覆，不再回 409。這是使用者（維運）2026-11-16 依測試結果要求的行為變更，**需求方尚未確認**。仍然拒絕的情況不變：前一則回覆還在產生（等最多 10 秒後 `reply_in_progress`）、對話已結束（`conversation_ended`）、教室已封存。文字路徑的 `POST /api/conversations/{id}/messages` 不受影響：它本來就不做這個檢查（`submit_message` 的 `answered_only` 為假），`unanswered_message` 只有語音路徑會產生，改後語音路徑也不再對學生回這個錯誤。
- **斷句：** 舊的 cascade 的 `launch.yaml` 把 VAD 靜音門檻設為固定 1000 ms；原本 160 ms 時學生一停頓就被切成新的一句。Rust 直接協調改用 Silero VAD 加 Smart Turn（`TurnDetectorConfig` 預設值）：靜音累積滿約 600 ms 才第一次問 Smart Turn，機率要 ≥ 0.7 才收尾，沒過每約 288 ms 再問一次，累積到約 2400 ms 無論如何都收尾（沒載入 Smart Turn 時固定等約 1000 ms）。曾經是 288 ms 就問、機率 0.5 就收尾、1600 ms 上限，學生停頓思考就被切句。600 ms 與 0.7 是需求方指定的取捨：沒有用真人語音量過 Smart Turn 的分數分布，要再調只改這組預設值。
- **場次存活偵測：** 瀏覽器每 100 ms 上傳一幀（沒說話也送靜音）。後端連續 20 秒沒收到任何訊框就結束場次並釋放「一位學生一場」的名額（對方沒正常關閉：網路切換、休眠、分頁被殺掉），否則學生重新連線會一直收到 409。
- **幻聽：** `whisper-server.py` 丟掉 `no_speech_prob` ≥ 0.6 或 `avg_logprob` < -1 的片段，並刪除影片片尾套語。門檻取自 Whisper 的慣例，尚未用真人語料校準。
- **容錯：** ASR 回 500 時 cascade 直接關閉整個會話，沒有重試。
- **啟動順序：** cascade 啟動時探測 LLM，Rust 要先就緒。
- **繁簡：** `whisper-server.py` 把中文轉成臺灣繁體（OpenCC `s2tw`）。轉換只是字詞對應，不校正辨識錯字；改用其他 ASR 服務時要各自處理。
- **容量：** Kokoro TTS 合成以單一鎖序列化，併發請求會排隊。打斷造成連線中斷時，排隊中的請求直接放棄，合成中的在下一個音訊區塊之間停止（單一區塊內無法中斷，cascade 逐句送出時多半就是一個區塊）。整體多人容量與長時間穩定性尚未驗證。
- **聲音：** Kokoro 預設使用 `zm_yunjian`；聲音自然度、授權及正式使用仍需確認。
- **其他語言**：三語（`zh-TW`、`en`、`es`）已於前端與後端開放，三語聲音自然度、授權與正式採用仍待需求方確認。

## 用 docker compose 啟動語音服務

`docker-compose.yml` 的 `cascade` profile 包含兩個獨立服務：`cascade-tts`（三語 Kokoro-82M）與 `cascade-whisper`（Whisper `small`）。**預設不啟用**，只在指定 profile 時啟動；後端容器則透過 `/models` volume 讀取 `silero_vad.onnx`（與選填的 `smart-turn-v3.2-cpu.onnx`）。

## 待需求方決定

是否正式以伺服器端語音取代瀏覽器端（S-05 與 S-08 邊界）、部署與 GPU 規格、正式聲音與模型。
