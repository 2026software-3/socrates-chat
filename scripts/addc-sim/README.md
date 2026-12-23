# 動態維度提示的離線對話模擬（#801）

比較不同版本的動態維度（ADDC）提示在同樣情境下的表現。模擬器 `backend/examples/addc_sim.rs` 用與後端同一套程式組提示、附加段與結構化傳輸，並照 `exploration_store::save` 驗證帳本、計分、判斷這回合會不會結束；`simulate.py` 呼叫 OpenAI（或 `--model gemini-…`）扮演 AI 與學生，再請同一個模型逐回合判讀提問品質。不連資料庫，只用合成情境。

## 用法

```bash
# 模擬器要在 sandbox 編（本機不留 target），編好的執行檔取回本機
cargo build --release --example addc_sim        # 在 sandbox 的 backend/ 執行

uv run --no-project python -I scripts/addc-sim/simulate.py \
  --sim <addc_sim 執行檔> \
  --key-file <OpenAI 或 Gemini 金鑰檔，不要放進 repo> \
  --parameters backend/eval/dialogue_scoring/local-research-parameters.json \
  --versions addc-socratic-v2 addc-socratic-v3 \
  --runs 2 --max-turns 12 --out <輸出目錄>
```

試改提示文字時可加 `--patch <JSON>`（`{"版本": [["原文", "新文"], ...]}`），套用在模擬器組好的系統提示上（v3 起「這回合」的指示與帳本在最後一則訊息，不在套用範圍），免得每改一次就重新編譯；只在特定回合出現的段落找不到時會跳過，整批跑完都沒套用到的會警告。定稿後要改回原始碼、重新編譯並確認提示和試改時一致。

情境是 3 個題目 × 2 種學生人設（`SCENARIOS`、`PERSONAS`），每個版本跑 `--runs` 輪；`--dialogues N` 只取前 N 場，各版本用同一組情境。每場完成就存到 `<輸出目錄>/cases/`，中途失敗（例如額度用完）時重跑同一個指令，只補沒完成的。輸出 `dialogues.json`（逐回合回覆、帳本是否接受、伺服器狀態、判讀）與 `summary.json`。

## 指標

| 指標 | 意思 |
| --- | --- |
| `ledger_accepted` | 帳本接受這回合分析的比例（太低代表提示讓模型寫錯帳本格式或參照） |
| `natural_end` | 伺服器判定收尾而結束的對話比例（`--max-turns` 內） |
| `dead_end` | 對話沒結束、AI 卻沒有提問的回合比例（學生會卡住） |
| `closed_question` | 是非題或二選一 |
| `restating_opener` | 先複述、摘要或確認學生的話才問 |
| `policy_question` | 要學生提具體做法、措施或政策 |
| `multiple_questions` | 一則回覆問了不只一個問題 |
| `missed_contradiction` | 學生剛前後矛盾，AI 沒處理 |
| `reused_case` | 拿出 AI 先前回合已經提過的情境或反例（換句話說也算） |
| `missed_new_principle` | 學生剛提出新原則，AI 沒檢驗它和先前立場的關係 |
| `repeated_frame` | 問句沿用上一則 AI 問題的同一個句型框架 |
| `abrupt_new_aspect` | 開新面向卻和學生剛說的話沒有銜接 |
| `closing_misses_main_line` | 收尾回覆只摘要最後一則，沒回顧整場主線（`closing_misses_main_line_of_closings` 是佔收尾回覆的比例） |
| `cached_token_share` | 第二回合起，AI 回覆的輸入 token 中供應商回報命中快取的比例（`turns_with_cache_hit` 是有命中的回合比例） |
| `mean_output_tokens`、`mean_thought_tokens` | 每則 AI 回覆的輸出與思考 token；整批（含學生與判讀）的用量在結束時印到 stderr |

判讀由受測的同一個模型做，只當作趨勢參考；要定論時另外請不含專案記憶的外部評審盲評對話紀錄。
