# backend/eval 館藏目錄

AI 行為評估的資料與紀錄。執行方式與版本規則寫在各實驗的說明裡。

| 目錄 | 內容 |
| --- | --- |
| [`cases/`](cases/) | 固定測資（JSON）。執行器（`backend/examples/try_*.rs`）與離線測試讀取這裡的檔案 |
| [`experiments/`](experiments/) | 每個實驗的說明、版本紀錄與結果摘要，一個實驗一個檔案 |
| [`main_argument_tree/`](main_argument_tree/) | 論證樹的提示、輸出 schema 與 fixtures，由 `src/summary/main_argument_tree.rs` 以 `include_str!` 編入執行檔 |
| `results/`（本機產生，不進版控） | 執行器的輸出，Git 忽略 |

## 實驗索引

| 實驗 | 說明檔 | 測資 |
| --- | --- | --- |
| F-03.4 | [`f03_4_README.md`](experiments/f03_4_README.md) | `cases/f03_4_cases.json` |
| F-07.1 追問行為 | [`f07_1_README.md`](experiments/f07_1_README.md) | `cases/f07_1_cases*.json`（zh-TW、en、es） |
| F-08.2 收斂判定 | [`f08_2_README.md`](experiments/f08_2_README.md) | `cases/f08_2_cases.json` |
| F-10.1 語音逐字稿 | [`f10_1_README.md`](experiments/f10_1_README.md) | `cases/f10_1_cases.json` |
| F-10.2 輪流語音對話 | [`f10_2_README.md`](experiments/f10_2_README.md) | `cases/f10_2_cases.json` |
| F-14.1 書單推薦 | [`f14_1_README.md`](experiments/f14_1_README.md) | `cases/f14_1_cases.json` |
| F-24.1 人格雷達 | [`f24_1_README.md`](experiments/f24_1_README.md) | `cases/f24_1_cases.json` |
| F-41.16.3 總結思考軌跡 | [`f41_16_3_README.md`](experiments/f41_16_3_README.md) | `cases/f41_16_3_cases.json` |
| #635 即時行為評估 | [`f635_README.md`](experiments/f635_README.md) | 無（執行器內建合成輸入） |

規格依據以 `docs/specs/` 為準；這裡的說明不新增或取代產品規格。
