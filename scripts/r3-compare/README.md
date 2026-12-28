# R3 對話提示詞的盲測比較

在本機測試站的資料庫**副本**上，用內建的提示詞和另一個資料夾的提示詞（`backend/src/prompts/` 的副本，改過文字）各回答同樣的 11 句台詞，再隨機標成甲、乙。測試站本身與它的資料庫只讀不改。只用合成學生帳號。

```bash
python3 -I scripts/r3-compare/compare.py run \
  --psql "docker exec -i <容器> psql -U socrates" --source <測試站資料庫> \
  --student <合成學生學號> --binary <後端執行檔> --env-file <測試站環境變數檔> \
  --prompts <提示詞資料夾> --out <新目錄> --approved 22
python3 -I scripts/r3-compare/compare.py clean --psql "docker exec -i <容器> psql -U socrates"
```

- 台詞在 `CASES`，每句附上判讀重點（短答、情境品質、重複追問、修正與例外、離題、結束等）。換版時用同一組，才比得出差別。
- 每次回覆都要付費。`--approved` 必須等於這次的則數，先問過再填。每句只送一次，沒有回覆就停下來；後端自己可能重試，實際請求數會印出來。
- `check` 只跑目前的內建版本，不比較，寫到 `replies.md`，不需要 `--prompts`（11 則，`--repeat 2` 是 22 則）。
- 先前的對話用 SQL 放進去，兩版相同；帳本是空的。副本不執行背景重記。
- `blind.md` 給人選，`key.json` 是對照表，選完才打開；`results.json` 記錄每則實際用的提示詞版本，也會透露答案。
