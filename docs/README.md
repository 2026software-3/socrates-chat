# docs/ 館藏目錄

依「文件用途」分類。想找什麼，先看下表。

| 目錄／檔案 | 收藏內容 | 讀者 |
| --- | --- | --- |
| [`specs/`](specs/) | 規格：`decisions.md`（已定案決策）、`open-decisions.md`（未定案）、各 S-xx／F-xx 詳細規格 | 所有人（規格以這裡為準） |
| [`api/`](api/) | API 參考與 OpenAPI 契約快照 `openapi.json` | 前後端開發者 |
| [`design/`](design/) | 設計相關：Figma 節點對照 `figma-map.md`、任務圖示清單 `task-icons.md`、成就徽章清單 `achievement-badges.md`、前端改版計畫 `vedute-frontend-plan.md` | 前端開發者、設計 |
| [`guides/`](guides/) | 開發流程指南：`agent-setup.md`（工具安裝與 agent 指令範本） | 開發者與 AI agent |
| [`ops/`](ops/) | 維運程序：與部署無關的維運 `operations.md`、正式發布 `prod-promote.md`、映像與 Release 流程 `release-pipeline.md`、staging 同步 `staging-sync.md`、弱點掃描 `security-scan.md`、各種自動檢查的分工 `verification.md` | 維運者 |
| [`product/`](product/) | 產品：`PRODUCT.md`（產品脈絡）、`GLOSSARY.md`（名詞定義）、產品介紹 DM（`product-dm.html`／`.pdf`） | 所有人、需求方 |
| [`demo/`](demo/) | 示範：講稿 `demo-script.md`、錄製成果 `demo.mp4`／`demo.gif` | 示範與簡報 |
| [`evaluations/`](evaluations/) | 評估資料：書單來源與概念評估（附 README 說明如何重跑） | AI 評估人員 |
| [`off-topic-integration.md`](off-topic-integration.md) | 離題檢查的行為、設定與評估 | 後端開發者、維運者 |
| [`THIRD-PARTY-NOTICES.md`](THIRD-PARTY-NOTICES.md) | 第三方套件授權聲明 | 發布與法遵 |

## 不在這裡的東西

- 根目錄的入口文件保留原位：`README.md`、`CONTRIBUTING.md`、`AGENTS.md`、`CLAUDE.md`、`DESIGN.md`（前端全面引用的設計依據）、`LICENSE`。
- 原型（HTML 設計稿）在 [`prototypes/`](../prototypes/)，程式與腳本在 [`scripts/`](../scripts/)。
- 規格與決策的新增流程見 [CONTRIBUTING.md](../CONTRIBUTING.md#規格決策流程)。

## 歸檔規則

- 新文件先判斷用途，放進符合的目錄；找不到合適分類時，先在這裡加一列再建立新目錄。
- 移動文件時同步更新所有引用（Markdown 相對連結、程式碼中的路徑與 CI 設定）。
- `docs/specs/` 是規格的正本，不要把規格搬到其他目錄。
