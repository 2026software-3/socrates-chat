# staging → 正式 的發布 PR

staging 部署成功後，自動開（或更新）**一個**滾動的發布 PR，讓人決定要不要把 staging 上的版本更新到正式環境。這裡自動化的只有「開 PR」：**機器人永遠不合併這個 PR**。合併（push 到 `deploy/msi-cubi-intel`）會觸發 `prod-deploy.yml`，還要在 `prod-deploy` environment 再核准一次，部署前先 `pg_dump` 備份。

部署成功後的版本紀錄（GitHub Release）與映像見 [`release-pipeline.md`](release-pipeline.md)。

前一段是 [`staging-sync.md`](staging-sync.md)（main → staging）。整條線：`main` →（每晚同步 PR，自動合併）→ `staging` →（staging 部署成功）→ **發布 PR（人工合併）** → `intel`（正式）。

## 運作

| 項目 | 內容 |
| --- | --- |
| Workflow | `.github/workflows/staging-promote.yml`（放在 main，因為 `workflow_run` 只認預設分支），另由 `.github/workflows/staging-bot-mention.yml` 處理留言 `@` 觸發 |
| 腳本 | `.github/scripts/staging-promote.sh`、`staging-bot-mention.sh`，測試 `.github/scripts/staging-promote.test.sh`、`staging-bot-mention.test.sh`（CI 的 `scripts` job 會跑） |
| 觸發 | 「Staging deploy (msi_cubi)」在 `deploy/msi-cubi-staging` 上**成功**之後；也可手動 `gh workflow run staging-promote.yml -f dry_run=false`（可加 `-f staging_sha=<sha>`、`-f recreate_pr=true`）或在發布 PR／衝突 issue 留言 `@socrates-staging-sync[bot]` |
| 發布分支 | `auto/staging-into-intel`，每次重建（機器人專用，用 `--force-with-lease` 更新；內容沒變就不重推） |
| PR | `auto/staging-into-intel` → `deploy/msi-cubi-intel`，標題 `chore(release): 正式環境更新到 staging 版本（N 個提交、M 個 migration）` |

**只發布已部署的 staging commit。** 腳本拿的是那次成功部署的 head SHA，不是 staging 分支現在的 head：部署成功之後才推到 staging 的提交（還在等核准）不會被帶進發布 PR。

## 留言 `@` 觸發

在發布 PR 或 `prod-promote-conflict` 衝突 issue 留言開頭標記 `@socrates-staging-sync[bot]`（或 `@socrates-staging-sync`）即可觸發執行（需具備 repo `write`／`maintain`／`admin` 權限；也可在任意 PR／issue 明確加上 `promote`）：

- `@socrates-staging-sync` / `@socrates-staging-sync promote`：更新既有的發布 PR（若無開啟中的 PR 則開新的）。
- `@socrates-staging-sync recreate` / `@socrates-staging-sync promote recreate`（也接受 `reopen`、`fresh`、`new`、`重開`、`重新開`、`重開PR`、`重新開PR`）：關掉目前開啟中的發布 PR、重建發布分支並重新開一張新的 PR（仍永不自動合併）。
- 可在 `promote` 後面附上 40 字元 `staging_sha` 指定要發布的 staging commit。

## 為什麼不是直接從 staging 開 PR

以前的發布是 squash 合併，staging 的歷史不是 intel 的祖先，直接開 PR 會有幾十個檔案衝突。所以發布分支是 `origin/deploy/msi-cubi-intel` ＋ 一個合入 staging commit 的 merge commit，衝突一律取 staging（`-X theirs`）。這和 #756 當時手動做的一樣。

自動合併偶爾會做出怪結果（例如整段重複），所以 PR 內文有一節「**與 staging 不同的檔案**」：合併結果仍與 staging 不同的檔案全部列出來，請逐一確認。這些通常是正式環境專屬的內容（例如 `docs/ops/ntnu-ops.md`）。**第一次發布**還會看到 `AGENTS.md`（自動合併產生的重複段落，要改回 staging 版）；之後用 merge commit 合併，兩邊歷史收斂，就不會再有這類差異。

為什麼不自動把差異檔改回 staging 版：如果有人直接在 intel 上修了 staging 沒有的 hotfix，自動改回 staging 會悄悄把它蓋掉。

**請用 merge commit 合併，不要 squash**，否則歷史又會分叉。`scripts/ops/protect-prod-branch.sh` 可以讓 intel 只接受經 PR 的 merge commit。

## 會停下來的情況

腳本在下列情況不推任何東西，改開（或在既有的那張追加留言）一個帶 `prod-promote-conflict` 標籤的 issue 並 @ 維護者：

- 有「以 staging 為準也解不了」的衝突（一邊改、一邊刪同一個檔案）。
- 合併結果會**修改或刪除正式環境已有的 migration**。migration 只往前（S-09.3、AGENTS.md），這項是機器檢查，擋住的是 staging 上有人改了或刪了已發布的 migration。

問題消失後，下次執行會自動關閉那張 issue。另外，正式環境已含這個 staging commit、或檔案內容已與 staging 相同時，什麼都不做。

## 設定

與 staging-sync 共用同一個 GitHub App 與設定（`scripts/ops/setup-staging-sync.sh`）：variable `STAGING_SYNC_CLIENT_ID`、`STAGING_SYNC_NOTIFY`（選用），secret `STAGING_SYNC_PRIVATE_KEY`（放在 environment `staging-sync`，只允許 `main`）。沒設時 workflow 整個略過。

App 需要的權限不變（Contents、Issues、Pull requests、Workflows，皆 Read and write）。只動 `auto/staging-into-intel` 與開 PR，不推 `deploy/msi-cubi-intel`；要確保這一點，可以執行 `scripts/ops/protect-prod-branch.sh`（選用）。

## 不做的事

- 不自動合併，也不開 auto-merge。
- 不做 staging 穩定多久才能開 PR 的時間門檻，也不做 smoke check：PR 內文有 staging 部署成功的時間與記錄連結，由人判斷。
- 不處理 `main → staging` 的同步（見 [`staging-sync.md`](staging-sync.md)）。
