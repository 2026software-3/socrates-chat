# 本地研究原型操作

先依 repo 的 CONTRIBUTING 與既有開發方式準備 PostgreSQL、一般登入設定與教室。
這次提交保留既有 Google／帳密登入、session、角色、修課名單與資料擁有者檢查；
不提供替代身分驗證、Google 停用或自動建立憑證／修課資格的啟動器。

## 啟用研究模式

在 `backend/` 執行。沿用已設定的 DATABASE_URL、Google 設定及其他一般後端環境值，
APP_BASE_URL 須為 localhost，LISTEN_ADDR 須為 loopback；只使用 debug build。

```powershell
$env:EXPLORATION_MODE = 'dynamic-experiment'
$env:EXPLORATION_VIEW_ENABLED = 'true'
$env:EXPLORATION_PARAMETERS_JSON = Get-Content .\eval\dialogue_scoring\local-research-parameters.json -Raw
$env:EXPLORATION_STRATEGY_MODE = 'semantic'
$env:EXPLORATION_STRUCTURED_OUTPUT = 'true'
$env:EXPLORATION_STRATEGY_MAX_CANDIDATES = '6'
cargo run --bin socrates-chat-backend
```

以上只影響之後新建的對話，不重算舊資料。預設及正式部署仍為 legacy。
資料庫 migration 必須依 CONTRIBUTING 的既有流程執行；不要將研究資料庫或環境檔加入 Git。

前端在 `frontend/` 執行 `npm run dev -- --host localhost --port 5173 --strictPort`。
透過一般登入，以教師建立教室／名單／活動並設定可用 AI，再以有修課資格的學生建立活動對話。
請用合成帳號及合成資料。真實模型呼叫會產生使用量；本次檢查不自動執行真模型測試。

## 觀測

本人對話網址加上 `?addcDebug=1` 可查看 P/D/H、F 與未計分原因。
`GET /api/conversations/<conversation-id>/exploration/debug` 沿用既有學生資格與擁有者檢查，
只在本地功能開啟且為本地研究對話時可用；回應不得貼到公開 Issue、日誌或報告。
缺值維持未知，不補 0。探索圖的軸只來自已保存且有效的學生探索分支。

原始對話、去識別資料集、資料庫、key、環境設定、模型輸出與測試執行報告均留在本機，
放在 Git 忽略的 `backend/eval/results/`。這個分支的研究快照不視為正式部署核准。
