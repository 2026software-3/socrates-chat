# F-03.4 題目維度評估

固定情境見 `f03_4_cases.json`，三題皆為合成資料，涵蓋繁體中文、英文與西班牙文。生成與 AI 備援翻譯提示版本為 `topic-dimensions-v1`，人工評審準則版本為 `f03.4-review-v1`。

- **區辨性**：任兩維度描述的判斷或行為可區分。若同一句理由總是同時支持兩個維度，檢查它們是否同義。
- **情境涵蓋**：六維涵蓋情境中主要的取捨。以情境檔的 `coverage` 提示作為評審參考，允許同義或更貼切的觀點。
- **可計分**：每個維度的 1 到 5 分各有可觀察的定義，強度逐級增加。0 分一律表示證據不足。
- **三語對應**：逐一比對同一維度的名稱與白話說明，確認譯文仍表達原意、未更動順序且各語言表達自然。

從 `backend/` 執行：

```bash
cargo test --example try_f034
cargo run --example try_f034
```

第一個指令只跑離線格式及版本檢查。第二個指令使用已設定的 `OPENAI_MODEL` 與 OpenAI 金鑰，輸出各情境的 JSON 紀錄至標準輸出，包含提示版本、模型、解析結果與 AI 備援譯文。人工依上述準則記錄通過或需修正的理由。

本次以合成回應驗證六維、五級準則、三語對應、失敗重試和編輯鎖定。此環境未設定模型及金鑰，真實模型品質與人工複核尚無結果。

## 回歸驗證紀錄

本次未修改生成或翻譯提示、評審準則。新增約束只驗證三語文字與五項評分定義的完整性；保留現有 legacy 與 stance 兩種量尺的意義。

- TDD：新增測試先重現資料庫接受缺少三語內容的維度，以及前端儲存後未同步伺服器欄位值的問題，再加入修正。
- `cargo test --test topic_dimensions --test radar --test radar_stance --test dimension_reply_scrub --example try_f034 -j 2 -- --test-threads=4`：46 個測試通過，涵蓋空資料庫 migration 與重跑、三語與評分定義完整性、無效 API 輸入不寫入、權限及永久鎖定、既有兩種量尺與固定情境離線檢查。
- `npm test -- src/features/admin/topic-dimensions.test.tsx src/features/teacher/topic-bank.test.tsx`：9 個測試通過，假請求與回應同時依既有 OpenAPI 契約檢查。新增儲存後同步、儲存失敗保留草稿與重試、對話開始後重新讀取鎖定狀態的 UI 回歸測試。
- `npm run typecheck`、`npm run lint` 通過，設計 lint 檢查 194 個檔案；oxlint 仍有既有檔案警告。
- `cargo fmt --check`、`cargo clippy --all-targets -j 2 -- -D warnings` 通過。

本機測試資料庫使用專用容器與 IPv4 位址；`localhost` 在此 Windows 環境曾使既有登入前置步驟逾時。上述離線與合成回應結果不代表真實模型的區辨性、情境涵蓋或譯文品質已通過人工驗收。
