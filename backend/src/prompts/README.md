# R3 對話的提示詞

只用於啟用帳本修復（`EXPLORATION_ASYNC_REPAIR=true`）的對話。這些檔案會編進執行檔。

| 檔案 | 內容 |
| --- | --- |
| `dialogue.txt` | 角色、怎麼挑故事 |
| `reply_shape.txt` | 說法與版面、摘要 |
| `turn.txt` | 每回合的指示：結束、講過了、離題、聽不懂 |
| `first_answer.txt` | 第一次回答的提醒 |
| `concept.txt` | 學生講到概念庫裡的名稱時怎麼接（`EXPLORATION_CONCEPTS=true` 才用） |
| `recording.txt` | 記帳規則（回覆時與背景重記共用） |
| `repair.txt` | 背景重記的說明 |

## 不重新編譯就調整

把這個資料夾複製到別處，環境變數 `EXPLORATION_PROMPTS_DIR` 指到副本，重啟一次後端。之後存檔，下一則訊息就會用新的文字。只在測試環境設定；沒有設定時用內建版本。

- `{{名稱}}` 由伺服器填入，不能刪。`[[名稱]]` 到 `[[/名稱]]` 之間只在特定情況出現：`zh` 中文對話、`live` 回覆時、`background` 背景重記時、`evidence_links` 開啟證據連結時、`ready` 可以收尾時、`circling` 一直繞同一題或連續兩回合沒有新內容時、`open_point` 有值得回頭談的矛盾或問題時、`closing` 分數說可以結束而且還沒收尾過時、`delayed` 帳本還沒更新時。
- 檔案有問題（空的、少了欄位、標記沒有成對）時沿用上一次可用的內容，日誌會有 `prompt file not used` 和原因。
- 版本記在每筆評分的 `debug.prompt_files`（每個檔案的雜湊）；內容和內建不同時，`debug.dialogue_policy` 是 `trial-` 加整組的雜湊，AI 訊息的 `rules_version` 也會附上。
- `recording.txt` 和 `repair.txt` 的欄位名稱要和程式驗證的格式一致，改規則說法可以，改欄位名稱會讓記帳失敗。
- 定案後把文字複製回這裡，並更新 `DIALOGUE_VERSION`（對話）或 `LEDGER_VERSION`（記帳）。
