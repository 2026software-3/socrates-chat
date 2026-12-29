# 映像、部署紀錄與版本

GitHub 上三個頁面各自回答一個問題：

| 頁面 | 回答的問題 | 由誰產生 |
| --- | --- | --- |
| Packages | 這個 commit 的映像是哪一份、誰建的 | `.github/workflows/image.yml` |
| Deployments | staging／正式現在跑哪個 commit、誰核准的 | 部署分支的 `staging-deploy.yml`、`prod-deploy.yml`（environment `staging-deploy`、`prod-deploy`） |
| Releases | 正式環境有過哪些版本、每一版改了什麼 | `.github/workflows/release.yml` |

整條線：`main` →（同步 PR）→ staging 部署 →（發布 PR，人工合併）→ 正式部署（人工核准）→ Release。前兩段見 [staging-sync.md](staging-sync.md) 與 [prod-promote.md](prod-promote.md)；主機端見部署分支的 `docs/ops/ntnu-ops.md` §4。

> 正式環境的部署方式在規格上仍未定案（S-09）；這裡寫的是實際做法，不是規格決策。

## 映像

- **推送的就是測過的那一份。** 建置 → smoke test 與漏洞掃描 → 推送同一個映像 → 簽出處證明，中間不重建。
- **內容相同就不重建。** `image-content-key.sh` 對 Dockerfile 用得到的檔案算出一個值；之前測過的映像只要這個值相同，就沿用同一個 digest。staging 驗過的映像因此會原封不動上正式環境。只改 `deploy/*.env` 或文件的部署也不必等建置。
- **不信任標籤。** 能寫 package 的人都能移動標籤，所以沿用映像與主機部署時都驗證出處證明：必須由 `image.yml` 在指定的受保護分支上、為那個 commit 簽的。

### 映像標籤

| 標籤 | 意義 | 會不會移動 |
| --- | --- | --- |
| `sha-<40 碼 commit>` | 該 commit 的映像，部署用這個 | 不會 |
| `vYYYY.MM.DD`（同一天再加 `.2`、`.3`） | 正式版本，與 GitHub Release 同名 | 不會 |
| `latest` | 目前的正式版本 | 會 |
| `staging`、`main` | 該分支最近一次建置 | 會 |
| `content-<值>` | 供沿用映像時查找，不要手動使用 | 會 |

2026-12 以前 `latest` 指的是 `main` 最新的建置，短碼 `sha-<7 碼>` 也是舊格式。

### 只更新基底映像

程式沒變但要拿到基底映像的安全更新時，沿用機制會讓映像維持原樣。在 staging 強制重建，再走一般的部署流程：

```bash
gh workflow run image.yml --ref deploy/msi-cubi-staging -f rebuild=true
```

Trivy 對沿用的映像只警告、不擋部署；看到警告就用上面的指令。

## Release

正式部署成功後自動建立：版本號是部署當天的日期（Asia/Taipei），內容有 commit、映像 digest、部署紀錄、新增的 migration，以及依 Conventional Commits 分組的變更。同一個 commit 重跑部署不會多一個版本。

Release 只是紀錄，失敗不影響已完成的部署。補建：

```bash
gh workflow run release.yml                                        # 只印出內容
gh workflow run release.yml -f dry_run=false                       # 最近一次成功的正式部署
gh workflow run release.yml -f dry_run=false -f deploy_sha=<40 碼>  # 指定的部署
```

查兩版之間改了什麼：`git log --oneline v2026.12.25..v2026.12.28`，或看 Release 內的比較連結。

## Deployments

`staging-sync` environment 只用來保管 GitHub App 私鑰，使用它的 job 都設 `deployment: false`，不產生部署紀錄。新增會用到這個 environment 的 job 時要照做，否則 Deployments 頁又會被同步紀錄蓋過。

## 不涵蓋

- 語音服務映像（TTS、Whisper）仍在主機上建置：單一映像組約 25 GB，且 Whisper 需要不進版控的 NPU 驅動。
- 舊的 GHCR 版本不自動刪除。
