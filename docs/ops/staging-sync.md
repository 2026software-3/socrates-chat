# Staging 每晚同步

把 `main` 自動合進 `deploy/msi-cubi-staging` 的流程。部署本身不變：合併進 staging 分支就會觸發 `staging-deploy.yml`，並在 `staging-deploy` environment 等人核准。這裡自動化的只有「開同步 PR」這一步。正式環境（`deploy/msi-cubi-intel`）不在範圍內，仍由人從 staging 開 PR 合併。

## 運作

| 項目 | 內容 |
| --- | --- |
| Workflow | `.github/workflows/staging-sync.yml`（放在 main，因為排程只跑預設分支），另由 `.github/workflows/staging-bot-mention.yml` 處理留言 `@` 觸發 |
| 腳本 | `.github/scripts/staging-sync.sh`、`staging-bot-mention.sh`、`staging-conflict-check.sh`，測試 `.github/scripts/staging-sync.test.sh`、`staging-bot-mention.test.sh`、`staging-conflict-check.test.sh`（CI 的 `scripts` job 會跑） |
| 觸發 | 每次推送到 `main`（也就是每個 PR 合併後）就跑，另有每晚 01:23（Asia/Taipei，UTC `23 17 * * *`）的排程補漏。連續合併時只保留最新一次排隊，每次都從 staging 現況重建、合入當下的 main。也可手動 `gh workflow run staging-sync.yml -f dry_run=false`（要關舊開新可加 `-f recreate_pr=true`）或在 PR／衝突 issue 留言 `@socrates-staging-sync[bot]`。刻意不設整點：GitHub 整點高負載時會延後甚至丟棄排程；這個 repo 的排程本來就常晚數小時，所以隔天早上看不到同步 PR 時，先查 `gh run list --workflow staging-sync.yml` 有沒有 `schedule` 紀錄，沒有就手動補跑 |
| 同步分支 | `auto/main-into-staging`，每次從 staging 現況重建（機器人專用，用 `--force-with-lease` 更新；內容沒變就不重推） |
| PR | 從 `auto/main-into-staging` 到 `deploy/msi-cubi-staging`，標題 `chore(merge): 合併 origin/main（到 #N）到 deploy/msi-cubi-staging`，內文列出帶進來的提交與 migration |

合併這個 PR 必須用 **merge commit**，不能 squash，否則 main 的提交不會成為 staging 的祖先，隔天會重複同步同一批。

## 留言 `@` 觸發

在任意 PR 或 issue 留言開頭標記 `@socrates-staging-sync[bot]`（或 `@socrates-staging-sync`）即可觸發執行（由 `.github/workflows/staging-bot-mention.yml` 處理，需具備 repo `write`／`maintain`／`admin` 權限；引用區塊 `>` 與程式碼區塊會略過）：

- **在同步 PR 或 `deploy-conflict` 衝突 issue 上**：直接留言 `@socrates-staging-sync` 會更新既有同步 PR（若無開啟中的 PR 則開新的）；加上 `recreate`（也接受 `reopen`、`fresh`、`new`、`重開`、`重新開`、`重開PR`、`重新開PR`）會先關掉目前開啟中的 PR、重建同步分支並重新開一張新的 PR。
- **在非同步／非發布相關的 PR 或 issue 上**：加上 `sync`（或 `sync recreate`）指定執行 `main → deploy/msi-cubi-staging` 同步；輸入 `help` 可顯示完整用法。

## 衝突

腳本合不起來時，不推任何東西，改開（或在既有的那張追加留言）一個帶 `deploy-conflict` 標籤的 issue，列出衝突檔案並 @ 維護者。staging 有自己的功能堆疊（例如 F-32），所以衝突是預期內的事，不會讓 workflow 失敗。解法：從 staging 開分支、合入 `origin/main`、解衝突，再以 `chore(merge)` PR 合進 staging。下次同步發現 main 已在 staging 內，會自動關掉那張 issue。

因為每次合併進 main 都會跑，衝突檔案與 issue 上一次回報相同時不再留言，避免一直通知；衝突檔案有變（多了或少了）才追加留言。

## main 的 PR 衝突提醒

`.github/workflows/staging-conflict-check.yml` 在每個要合進 `main` 的 PR 上，把「main ＋ 這個 PR」試合併到 `deploy/msi-cubi-staging`（`git merge-tree`，不寫入任何分支），再扣掉 main 本身就已經有的衝突。這個 PR 會讓同步多出衝突的檔案，會出現在 PR 的檢查註記與執行摘要。它只是提醒，永遠不會失敗，也不是 required check：作者可以先看 staging 在那些檔案改了什麼，把改動放在不重疊的位置；真的避不開就照常合併，合併後由同步 PR 處理。

## 減少衝突的做法

衝突幾乎都發生在兩邊都會改的檔案。目前的分工：

- **部署專屬的內容只放部署分支**：NTNU 的維運文件 `docs/ops/ntnu-ops.md`、`deploy/*.env`、`docker-compose.staging.yml`、`docker-compose.msi-prod.yml` 等只在部署分支。main 上與部署無關的維運說明寫在 `docs/ops/operations.md`，main 的 PR 不要改 `ntnu-ops.md`（main 上已經沒有這份）。
- **共用的基礎設定兩邊一致**：`docker-compose.yml`、`.gitignore` 這類檔案以 main 為準，部署分支的差異寫在 override 檔（`docker-compose.<環境>.yml`）。compose 的 `app` 用 `env_file` 讀 `.env`，不在 `environment` 逐一轉傳變數，新增環境變數只要改 `.env.example`。
- **測試的 MSW 註冊自動收集**：`frontend/src/test/browser.ts` 會自動註冊 `src/test/*-handlers.ts` 匯出的所有 `xxxHandlers`，新增情境只要加檔案，不必改 `browser.ts`。

## 自動合併（選用）

`STAGING_SYNC_AUTO_MERGE=true` 時，腳本對同步 PR 開啟 auto-merge（merge commit）。前提是 repo 開了 Allow auto-merge，且 staging 的 ruleset 有 required check `CI Gate`；沒有 required check 時 GitHub 會拒絕，腳本只發 `::warning::`，PR 留給人合併。

啟用後一般成員不能直接 push 到 `deploy/msi-cubi-staging`（要走 PR），org admin 可 bypass。合併後的部署仍要在 `staging-deploy` environment 核准。

## 一次性設定

```bash
scripts/ops/setup-staging-sync.sh
```

wizard 會帶你建立 GitHub App、存私鑰、安裝到 repo、（選用）設定 auto-merge 前置條件，最後 dry run 驗證。需要 org owner 權限。

| 名稱 | 種類 | 用途 |
| --- | --- | --- |
| `STAGING_SYNC_CLIENT_ID` | variable | App 的 Client ID；沒設時 workflow 整個略過，不會每晚失敗 |
| `STAGING_SYNC_PRIVATE_KEY` | secret（放在 environment `staging-sync`，只允許 `main` 分支） | App 的私鑰 |
| `STAGING_SYNC_AUTO_MERGE` | variable | `true` 才開啟自動合併 |
| `STAGING_SYNC_NOTIFY` | variable（選用） | 衝突 issue @ 的人，預設 `Ray05202006` |
| `STAGING_SYNC_BOT_SLUG` | variable（選用） | 留言觸發時比對的 App slug，預設 `socrates-staging-sync` |

App 需要的權限：Contents、Issues、Pull requests、Workflows（皆 Read and write）。**Workflows 不能漏**：main 的合併常帶著 `.github/workflows/` 的變更，沒有這項，推送會被 GitHub 拒絕。

私鑰能推送並改 workflow 檔，所以有兩道防線：job 以 `github.ref == 'refs/heads/main'` 限制（`workflow_dispatch` 可指定其他分支，那個分支上的 workflow 檔就能拿到 secrets），且私鑰放在只允許 `main` 的 environment，不是 repo 層級 secret。這個 environment 沒設 required reviewers，夜間排程才不用人按。

不用 `GITHUB_TOKEN` 的原因：它推送或開的 PR 不會觸發其他 workflow，同步 PR 就不會跑 CI。

## 不做的事

- 不碰 `deploy/msi-cubi-intel`；staging→正式的 PR 之後另做，永遠人工合併。
- 不自動解衝突。
- migration 只往前：同步 PR 內文會標出新增的 migration，因為上了 staging 就要顧到之後上正式環境。
