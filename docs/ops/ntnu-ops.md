# NTNU 維運說明（正式環境與 staging）

本文件描述目前的部署：主機 `msi_cubi`（Ubuntu、Core Ultra 5 322、14 GB；Intel iGPU＋NPU，沒有 NVIDIA）上的兩套獨立環境，**正式環境**（NTNU 使用）與 **staging**（預覽與測試）。

- 部署相關的版控檔案：`docker-compose.yml`、`docker-compose.intel.yml`、`docker-compose.msi-prod.yml`、`docker-compose.tunnel.yml`（正式環境）、`docker-compose.staging.yml`（staging）、`deploy/prod.env`、`deploy/staging.env`、`deploy/*.secrets.example`、`docker/proxy/`、`scripts/host/`、`.github/workflows/prod-deploy.yml`、`staging-deploy.yml`。
- 秘密與個資只存在主機上，不進版控：正式的 `.env`（見 `deploy/prod.secrets.example`）、staging 的 `.env.staging`（見 `deploy/staging.secrets.example`）與 `.staging-credentials`。非機密應用設定統一寫在進版控的 `deploy/prod.env` 與 `deploy/staging.env`，隨 PR 與自動部署生效。
- 規格上正式環境的部署方式仍未定案（S-09）；本文件是實際做法，不代表規格決策。

## 1. 環境總覽

| 項目 | 正式環境 | staging |
| --- | --- | --- |
| 用途 | NTNU 學生與教師使用，資料要保留 | 預覽與測試；空資料庫加合成資料，不接語音 |
| 公開網址 | `https://se3socrateschat.ntnu.cc` | `https://staging.se3socrateschat.ntnu.cc` |
| compose 專案名稱 | `socrates-ntnu` | `socrates-staging` |
| compose 檔 | `docker-compose.yml` ＋ `docker-compose.intel.yml` ＋ `docker-compose.msi-prod.yml` ＋ `docker-compose.tunnel.yml`，profiles `app cascade proxy tunnel` | `docker-compose.staging.yml`（單獨一檔，不疊在其他檔案上） |
| 服務 | `db`、`app`、`proxy`（Pingap）、`cloudflared`、`cascade`、`cascade-adapter`、`cascade-whisper`、`cascade-tts` | `staging-db`、`staging-app`、`staging-proxy` |
| 資料庫 volume | `socrates-ntnu_pgdata_v2` | `socrates-staging_pgdata_staging` |
| 部署分支 | `deploy/msi-cubi-intel` | `deploy/msi-cubi-staging` |
| 部署目錄（root 擁有） | `/var/lib/socrates-prod` | `/var/lib/socrates-staging` |
| 秘密檔 | `/var/lib/socrates-prod/.env` | `/var/lib/socrates-staging/.env.staging`、`.staging-credentials` |
| GitHub workflow | Production deploy (msi_cubi)，environment `prod-deploy` | Staging deploy (msi_cubi)，environment `staging-deploy` |
| self-hosted runner | 使用者 `gha-runner-prod`，label `msi-cubi-prod` | 使用者 `gha-runner`，label `msi-cubi-staging` |
| 主機埠（只綁本機或 tailnet） | `app` 127.0.0.1:3000；`proxy` 127.0.0.1:3080 與 tailnet 位址（`PROXY_TAILNET_IP`，預設值見 `docker-compose.msi-prod.yml`） | `staging-proxy` 127.0.0.1:3081 |

所有環境共通的規則：

- 部署只由推送到上面兩個 `deploy/*` 分支觸發。其他分支（包括 `deploy/ntnu-integration`）不會部署。
- 不使用 `down -v`，不刪資料庫 volume，不把資料庫改成 bind mount。
- migration 只往前：已合併的 migration 檔不修改、不刪除；改 schema 一律新增 migration。
- 正式環境的資料要保留，不以重建資料庫的方式修正問題。

## 2. 架構與網路

對外路徑（正式環境）：

```
學生瀏覽器 → Cloudflare（自訂主機名稱）→ Cloudflare Tunnel → cloudflared → proxy:80（Pingap）→ app:3000 → db、cascade
                                                                 └─ 後端連不上時回靜態停機說明頁
staging：同一條 tunnel → staging-proxy:80 → staging-app:3000 → staging-db
```

網路：

| 網路 | 專案 | 網段 | 內容 |
| --- | --- | --- | --- |
| `socrates-ntnu_default` | 正式 | compose 自動配置（**不宣告**，見 §6） | `db`、cascade 系列、`app`、`cloudflared`、`staging-proxy`（別名 `staging-proxy`） |
| `socrates-ntnu_edge` | 正式 | `172.29.250.0/24`，可配置範圍 `.128/25` | `app` 固定 `172.29.250.10`；`proxy`、`cloudflared` |
| `socrates-staging_default` | staging | `172.29.251.0/24`，可配置範圍 `.128/25` | `staging-db`、`staging-app` |
| `socrates-staging_edge` | staging | `172.29.252.0/24`，可配置範圍 `.128/25` | `staging-app` 固定 `172.29.252.10`；`staging-proxy` |

- `staging-proxy` 同時加入 `socrates-ntnu_default`，讓正式的 `cloudflared` 連得到它。它不叫 `proxy`，避免 Docker DNS 把正式網路裡的 `app` 解析到 staging。
- 各網段不能重疊。
- `app` 與 `staging-app` 的固定位址由代理的 `extra_hosts` 引用，Pingap 不查 Docker DNS（見 §6）。

### 公開網址與 DNS

- 正式網址 `se3socrateschat.ntnu.cc` 在學校 DNS 上設定（名稱相對於 `se3socrateschat.ntnu.cc`，`@` 代表它自己）：CNAME 指到 `socrates.ray-dev.stream`（灰雲）；驗證用的 TXT 名稱為 `_cf-custom-hostname`、`_acme-challenge`，不要再加 `.se3socrateschat`。
- staging 網址：CNAME `staging` → `socrates.ray-dev.stream`（灰雲）；TXT `_cf-custom-hostname.staging`；兩筆 TXT `_acme-challenge.staging`。
- `socrates.ray-dev.stream` 同時是 Cloudflare for SaaS 的 fallback origin，也是備用網址。備用網址只能看頁面，寫入請求會被 CSRF 檢查擋掉。
- 學校帳號下的網域不能直接當 tunnel 主機（`cfargotunnel.com` 只代理同一帳號內的 DNS 記錄），所以用 SaaS 自訂主機名稱，tunnel 與 `ray-dev.stream` 在同一個 Cloudflare 帳號。
- Tunnel 的 ingress 是遠端設定（Cloudflare Zero Trust → Networks → Tunnels）：
  - `se3socrateschat.ntnu.cc`、`socrates.ray-dev.stream` → `http://proxy:80`
  - `staging.se3socrateschat.ntnu.cc` → `http://staging-proxy:80`

### 換公開網址時

CSRF 只認 `APP_BASE_URL` 一個網址，換網址要照順序做：

1. 在 Cloudflare 建好新的主機名稱（自訂主機名稱或同帳號的 DNS 記錄）與 tunnel ingress；先確認新網址的首頁回 200。
2. 修改進版控的 `deploy/prod.env`（正式）或 `deploy/staging.env`（staging）的 `APP_BASE_URL` 並透過 PR 部署（或緊急時於對應 compose 流程重建對應的 app）。不改的話登入與所有寫入都會被 CSRF 擋掉。
3. 到 Google Cloud Console 把 OAuth 的重新導向 URI（`<網址>/api/auth/google/callback`）與授權來源換成新網址。正式與 staging 各有一組。
4. 通知使用者。

## 3. 設定與秘密

環境變數拆成兩層：**進版控的非機密設定**（`deploy/prod.env`、`deploy/staging.env`）與**主機端純秘密檔**（`/var/lib/socrates-prod/.env`、`/var/lib/socrates-staging/.env.staging`）。Compose 先載入主機端秘密檔，再載入對應的 `deploy/*.env`，因此 `deploy/*.env` 中取消註解的設定會覆蓋主機檔案裡的同名舊設定並隨自動部署生效。

### 進版控設定（`deploy/prod.env`、`deploy/staging.env`）

- 涵蓋所有非機密應用設定：`APP_BASE_URL`、`COOKIE_SECURE`、`TRUSTED_PROXIES`、`INTERNAL_LISTEN_ADDR`、`LOG_*`、`TRACE_*`、`SERVICE_PROBE_INTERVAL_SECS`、`DATABASE_MAX_CONNECTIONS`、`LOGIN_RATE_*`、`AI_USAGE_*`、`WRAP_UP_TURN`、`MAX_TURNS`、`LANGUAGE_GUARD_*`、逾時參數、`VOICE_*`、`OPENAI_STT_*`/`OPENAI_TTS_*`、`MONITORED_SERVICES`、正式環境 `SMTP_HOST`/`SMTP_PORT`/`SMTP_SECURITY`/`SMTP_FROM`、`EXPLORATION_*`、`BOOK_RECOMMENDATION_*`。
- 新增或變更這些變數時直接改 PR 內的 `deploy/prod.env` / `deploy/staging.env`（由 `backend/tests/env_contract.rs` 檢查完整性與禁止機密外洩）。
- 兩套環境分檔存放，避免 `staging-promote.sh` 的 `-X theirs` 合併把 staging 設定蓋到正式環境。

### 主機端秘密檔（只在主機上，不進版控）

正式環境 `/var/lib/socrates-prod/.env`（範本見 `deploy/prod.secrets.example`）：

- 應用機密與個資：`GOOGLE_CLIENT_ID`、`GOOGLE_CLIENT_SECRET`、`ADMIN_EMAILS`、`TEACHER_KEY_ENCRYPTION_KEYS`（**遺失就解不開資料庫裡所有教師 key**，要另外存一份）、`CASCADE_LLM_TOKEN`、`SMTP_USERNAME`、`SMTP_PASSWORD`、`COMPLAINT_TO`，以及選填的 `METRICS_TOKEN`、`GOOGLE_API_KEY`、`BRAVE_SEARCH_API_KEY`、`VOICE_NODE_TOKEN`（§8.7）。
- 主機／compose 層級參數：`CLOUDFLARE_TUNNEL_TOKEN`（`cloudflared` 用）、`APP_IMAGE_TAG`、`CASCADE_INTEL_TAG`（自動部署時由部署腳本覆寫，§4）、`PROXY_PORT`、`PROXY_TAILNET_IP`、`RENDER_GID`、`WHISPER_OV_DEVICE`。

staging `/var/lib/socrates-staging/.env.staging`（範本見 `deploy/staging.secrets.example`，與正式的 `.env` 分開）：

- 應用機密與個資：`GOOGLE_CLIENT_ID`、`GOOGLE_CLIENT_SECRET`、`ADMIN_EMAILS`、`TEACHER_KEY_ENCRYPTION_KEYS`（獨立金鑰，不與正式共用），以及選填的 `METRICS_TOKEN`、`GOOGLE_API_KEY`、`BRAVE_SEARCH_API_KEY`。
- 不含 SMTP、客訴信箱、語音 cascade 設定、tunnel token；staging 不寄信、不接本機語音。
- `STAGING_APP_IMAGE_TAG`（部署腳本設定）與 `STAGING_DEMO_MODE`（預設 `false`）由命令列或部署腳本傳入，不寫在 `.env.staging`。

### 從舊版主機 `.env` 遷移到分層設定

若主機 `.env` / `.env.staging` 仍留有舊版非機密設定（正式 `SMTP_HOST`/`SMTP_FROM`/`SMTP_PORT`/`SMTP_SECURITY`、staging 現行 `EXPLORATION_*` 實驗參數）或已淘汰的系統 AI 環境變數（`OPENAI_MODEL`、`OPENAI_FALLBACK_MODELS`、`OPENAI_REASONING_EFFORT`、`OPENAI_API_KEY*`），可使用互動式遷移精靈逐步完成（支援在本機或透過 `--ssh` 直接在精靈內授權 `sudo`，只抽取非機密白名單鍵並於備份後原地瘦身與清除已淘汰鍵）：

```bash
python3 scripts/migrate_deploy_env.py                  # 第 1–3 階段：補齊 deploy/*.env 並產出部署檢核
python3 scripts/migrate_deploy_env.py --stage prune    # 部署確認後第 4 階段：瘦身主機 .env / .env.staging
```

手動步驟如下：

1. 先從 `msi_cubi` 讀出尚未寫進 `deploy/*.env` 的值（`deploy/*.env` 內標有 `# TODO:` 的段落），透過 PR 補齊並取消註解。
2. 部署一次讓容器改讀 `deploy/*.env` 確認運作正常。
3. 再從主機 `/var/lib/socrates-prod/.env` 與 `/var/lib/socrates-staging/.env.staging` 刪掉非機密舊設定，只保留 `deploy/*.secrets.example` 列出的項目。

AI 金鑰與系統模型：後端伺服器不讀 `.apikeylist`、也不讀 `OPENAI_API_KEYS`／`OPENAI_MODEL`／`OPENAI_FALLBACK_MODELS`／`OPENAI_REASONING_EFFORT`。系統用途的 AI（個人練習、翻譯、主張分組、公告翻譯等）統一在後台「系統 AI」頁設定供應商、模型、備援模型與 key，設定前這些功能不可用；教師 key 與教室 AI 不受影響。

改主機端秘密檔後要重建容器才會生效（§5「手動操作」）；改 `deploy/*.env` 則經 PR 合併並觸發自動部署即可。

## 4. 部署

### 正式環境（自動部署）

流程：

1. 功能先在 `deploy/msi-cubi-staging` 上部署到 staging 驗證。
2. 開 PR 把 `deploy/msi-cubi-staging` 合併到 `deploy/msi-cubi-intel`。合併（push）後 GitHub Actions「Production deploy (msi_cubi)」先備妥映像（內容與 staging 測過的相同就沿用同一份），再等待 environment `prod-deploy` 的人工核准。
3. 核准後，主機上的 runner（`gha-runner-prod`）執行 `sudo -n /usr/local/sbin/socrates-prod-deploy <sha>`。包裝腳本（`scripts/host/socrates-prod-deploy`，root 擁有，不取自被推送的 commit）依序做：
   - 只接受 40 位小寫十六進位 SHA，且必須是 `deploy/msi-cubi-intel` 的目前 head（回滾例外，見下）。
   - 部署前 `pg_dump` 到 `/var/backups/socrates-prod`（保留最近 14 份）。**備份失敗就中止，不動任何容器。**
   - 切到該 commit（`/var/lib/socrates-prod`）；取得 app 映像：拉 `ghcr.io/2026software-3/socrates-chat:sha-<sha>`，驗證出處證明（由 `image.yml` 在這個分支、為這個 commit 簽的），標成 `socrates-ntnu-app:prod-<sha12>`。拉不到或驗證失敗就中止，不動任何容器。
   - **cascade 映像（§13）**：算出 tag `intel-<最後改到 cascade 輸入檔的 commit 前 12 碼>`，缺的映像先建好（失敗或磁碟可用空間不足 50 GB，在動任何容器之前中止）。要換 cascade 時先等進行中的語音場次結束（讀 cascade 的 `/health`，最多約 10 分鐘），等不到就**延後**：其他服務照常部署，cascade 維持原 tag，下次部署再試。
   - `CASCADE_INTEL_TAG=<實際使用的 tag> APP_IMAGE_TAG=prod-<sha12> docker compose`（四個檔、四個 profile）`up -d --no-build`。`db` 不會被停；cascade 只在上面決定要換時才重建，其他服務只有設定有變的會重建。tag 以環境變數傳入，優先於 `.env`。
   - 健康檢查：經 `proxy` 的 `/ready`，90 秒內要回 200，否則標為失敗。換了 cascade 的話再等它變 healthy（最多 5 分鐘），否則標為失敗。成功後把 `.env` 的 `CASCADE_INTEL_TAG` 同步成實際使用的 tag（手動操作才不會把 cascade 換回舊映像）。
   - 只保留最近 5 個 prod 映像；建過 cascade 映像就清建置快取，每種 cascade 映像保留最近 2 個 tag（正在使用的不刪）。
   - 同一時間只跑一個部署（workflow 的 concurrency 與腳本的 `flock`）；部署中途不取消。

### staging（自動部署）

推送到 `deploy/msi-cubi-staging` 後，GitHub Actions「Staging deploy (msi_cubi)」先建置並測試映像，再等待 environment `staging-deploy` 核准，然後 runner（`gha-runner`）執行 `sudo -n /usr/local/sbin/socrates-staging-deploy <sha>`：

- 請求核准前，「Keep only the newest deployment waiting」會取消較舊、還在等核准的執行（結果是 cancelled，不是失敗），所以等核准的只會是目前的 head。
- 同正式的檢查（SHA 格式、必須是分支目前的 head、`flock`）。
- 切到該 commit（`/var/lib/socrates-staging`）；同正式的方式拉取並驗證 app 映像，標成 `socrates-ntnu-app:staging-<sha12>`；`STAGING_APP_IMAGE_TAG=… docker compose -f docker-compose.staging.yml up -d --no-build`。
- 健康檢查：`127.0.0.1:3081/ready` 60 秒內要回 200。失敗時新版容器可能已經取代舊的，看 `docker logs socrates-staging-staging-app-1`，修好後推新 commit 或在 Actions 對該次執行按 Re-run。
- 只保留最近 5 個 staging 映像。staging 部署不做資料庫備份（資料是合成資料）。

### 回滾

- 正式：`sudo PROD_ALLOW_ROLLBACK=1 /usr/local/sbin/socrates-prod-deploy <祖先 sha>`。
- staging：`sudo STAGING_ALLOW_ROLLBACK=1 /usr/local/sbin/socrates-staging-deploy <祖先 sha>`。
- sudoers 不保留環境變數，runner 設不了這兩個變數，所以回滾只能由 root 手動做。
- 版本對應的 commit 查 GitHub Releases。主機上還留著的映像（最近 5 個）直接使用，其餘從 GHCR 拉。改用 GHCR 之前的舊 commit 沒有 GHCR 映像，要再加 `PROD_ALLOW_LOCAL_BUILD=1`（staging 是 `STAGING_ALLOW_LOCAL_BUILD=1`）在主機上建置；GHCR 故障時的緊急部署也用這個變數。
- **migration 只往前。** 回滾程式前先看 `git diff --stat <舊 sha> <新 sha> -- backend/migrations`：沒有輸出，舊版程式通常能用；有 migration，舊程式可能跟新 schema 不相容，要另外評估。還原資料庫只能用部署前的備份，但會讓備份之後的資料一起消失，不要為了回滾程式而還原。

### 信任邊界與 GitHub 設定

- 能 push 到部署分支的人，仍可以讓任意 app 原始碼在主機上執行（正式環境的語音映像也在主機上建置，等同 root）。主機只接受由 `image.yml` 在部署分支上簽過的映像，所以能寫 package 但不能推部署分支的人，換不掉部署的映像。包裝腳本與 sudoers 只限制 runner 的權限，**真正的防線是下面三項**：
  1. 分支保護（ruleset「Protect deploy/msi-cubi-staging」與對應的 intel 分支規則）：只能經 PR，禁止刪除與 force push。
  2. environment `prod-deploy`、`staging-deploy`：Required reviewers；deployment branch 限制為對應的部署分支。
  3. 兩個 deploy workflow 只接 `push`，不要加 `pull_request`。但 fork PR 可以自帶改過的 workflow，指定跑在這兩個 runner 上，所以 repo 的 Actions 設定「Approval for running fork pull request workflows」要選「Require approval for all external contributors」，核准前先看它有沒有改 `.github/workflows/`。
- prod runner 只該跑 `prod-deploy.yml`。runner 上線後不要以 root 執行 runner 目錄裡的腳本（`svc.sh` 等由 runner 使用者擁有），改用 `systemctl`。

### 主機的一次性設定（首次設定或重建主機時）

- 正式：在 msi_cubi 執行 `scripts/host/setup-prod-autodeploy.sh`（互動式，檔頭有用法）。它建立 `/var/lib/socrates-prod` 與 `/var/backups/socrates-prod`、複製 `.env`、安裝包裝腳本與 sudoers、建立並啟動 runner。
- staging（root）：
  1. `git clone -b deploy/msi-cubi-staging <repo> /var/lib/socrates-staging`，再把 `.env.staging`、`.staging-credentials` 以 `install -o root -g root -m 0600` 放進去。
  2. `install -o root -g root -m 0755 scripts/host/socrates-staging-deploy /usr/local/sbin/socrates-staging-deploy`
  3. `visudo -cf scripts/host/gha-runner-staging.sudoers`，通過後 `install -o root -g root -m 0440 scripts/host/gha-runner-staging.sudoers /etc/sudoers.d/gha-runner-staging`。
  4. `gpasswd -d gha-runner docker`，再 `systemctl restart "actions.runner.*msi-cubi-staging*"`。
  5. 驗證：`runuser -u gha-runner -- docker ps` 應該失敗；`runuser -u gha-runner -- sudo -n /usr/local/sbin/socrates-staging-deploy 0000000000000000000000000000000000000000` 應該被拒絕。
- 兩個環境共用的映像存取（root，做一次）：
  1. 安裝 `gh`（<https://github.com/cli/cli/blob/trunk/docs/install_linux.md>），`gh attestation verify --help` 要有 `--source-digest`。不需要 `gh auth login`。
  2. GHCR 的 package 是私有的：用只有 `read:packages` 的 classic token 執行 `sudo docker login ghcr.io -u <帳號>`。token 過期後部署會停在「拉不到」，不影響執行中的服務。把 package 改成公開就不需要這一步。
  3. 從還在主機上建置的舊包裝腳本換過來時，**先**讓含 `image` job 的 workflow 合進該部署分支並成功部署一次，**再**重新安裝包裝腳本；順序反過來，部署會因為沒有映像而中止。
- 包裝腳本與 sudoers **不會隨 commit 自動更新**。改了 `scripts/host/` 的檔案後，要由 root 重新安裝到 `/usr/local/sbin/` 與 `/etc/sudoers.d/`。

## 5. 手動操作

日常一律走自動部署（含修改 `deploy/prod.env`、`deploy/staging.env`）。手動操作只用在修改主機端秘密檔、單獨重啟容器、或緊急情況。`ray520` 在 `docker` 群組，能用 docker 等同 root。

### 讓管理者直接改環境變數檔

部署目錄與秘密檔預設是 root 擁有、0600。只動秘密檔的群組與權限，不用 `chgrp -R`，目錄的擁有者維持 root（部署腳本的 `git reset --hard` 不受影響）。這兩行只需要執行一次，檔案被刪除重建後要重做：

```bash
# staging
sudo chgrp docker /var/lib/socrates-staging/.env.staging /var/lib/socrates-staging/.staging-credentials
sudo chmod 660   /var/lib/socrates-staging/.env.staging /var/lib/socrates-staging/.staging-credentials

# 正式（只有 .env 一個秘密檔）
sudo chgrp docker /var/lib/socrates-prod/.env
sudo chmod 660   /var/lib/socrates-prod/.env
```

**目前狀態（2026-11-22 唯讀查核，msi_cubi）：**

- staging：`.env.staging` 與 `.staging-credentials` 已是 `root:docker` 660，ray520 可直接編輯。
- 正式：`/var/lib/socrates-prod/.env` 仍是 `root:root` 600，上面的 `chgrp`／`chmod` **尚未套用到正式環境**；ray520 改正式的 `.env` 仍需 sudo。
- 目錄：`/var/lib/socrates-prod` 是 `root:root` 755。`/var/lib/socrates-staging` 是 `root:docker` 750，群組不是 root，與上面「目錄擁有者維持 root」的說明只有擁有者一致。群組的 `docker` 只讓 ray520 能進入與列出目錄；改回 root 群組是主機上的操作，尚未決定。目錄權限不影響原地編輯既有的 660 檔案。

- 權限不要比 660 更寬。自動部署的 runner（`gha-runner`、`gha-runner-prod`）不在 `docker` 群組，讀不到這些檔案。
- 編輯器要「原地寫入」：目錄是 root 的，會先寫暫存檔再改名的編輯器會失敗；`nano`、`vim`（預設設定）都可以。
- 改之前先備份 `.env` 到安全的地方（內含資料庫密碼與 `TEACHER_KEY_ENCRYPTION_KEYS`）。

### 重建容器讓新設定生效

只重建會用到該檔的服務。正式環境的 `cascade` 載入模型要數分鐘，不要讓它一起重建（自動部署會自己決定要不要換 cascade，見 §4）。

```bash
# staging：staging-app 讀 .env.staging
cd /var/lib/socrates-staging
STAGING_APP_IMAGE_TAG=$(docker inspect -f '{{.Config.Image}}' socrates-staging-staging-app-1 | cut -d: -f2) \
  docker compose -f docker-compose.staging.yml up -d --no-build --no-deps --force-recreate staging-app

# 正式：app 讀 .env
cd /var/lib/socrates-prod
F="-f docker-compose.yml -f docker-compose.intel.yml -f docker-compose.msi-prod.yml -f docker-compose.tunnel.yml"
APP_IMAGE_TAG=$(docker inspect -f '{{.Config.Image}}' socrates-ntnu-app-1 | cut -d: -f2) \
  docker compose $F --profile app --profile cascade --profile proxy --profile tunnel up -d --no-build --no-deps --force-recreate app
```

- 重建 `app` 會中斷服務數秒，正式環境挑沒人使用的時段並先告知使用者。
- 改的若是 cascade 或 tunnel 讀的變數，要重建的是對應的服務，不是 `app`。

### 正式環境的 compose 狀態

```bash
cd /var/lib/socrates-prod
F="-f docker-compose.yml -f docker-compose.intel.yml -f docker-compose.msi-prod.yml -f docker-compose.tunnel.yml"
docker compose $F --profile app --profile cascade --profile proxy --profile tunnel ps
```

`~/socrates-intel` 是舊的手動部署目錄，不再用來啟動。不要在那裡執行 compose，會與正式專案搶同一組容器與 volume。

## 6. 反向代理（Pingap）與停機說明頁

- 映像 `vicanso/pingap:0.16.2`（版本固定）。設定：正式 `docker/proxy/pingap.toml`，staging `docker/proxy/pingap.staging.toml`；停機頁 `docker/proxy/down.html`。
- 路徑：`cloudflared` → `proxy:80` → `app:3000`。`proxy` 不 `depends_on` `app`，並設 `restart: unless-stopped`：後端停著時代理仍然活著。
- `/proxy-health` 只表示代理存活，與後端無關。
- 後端連不上（容器停掉、重建中、主機剛開機）時，代理回三語靜態說明頁「系統維護中，請稍後再試」（不含時間與原因）：穩定時 HTTP 503；剛停掉的約 22 秒內是 504。每個請求在轉為停機頁前會先等最多 5 秒。
- 只有代理自己產生的錯誤（502、503、504）會換成停機頁；後端自己回的任何狀態（包括維護模式的 503 與後端的 502、504）原樣轉發。
- 存取日誌只記來源位址、方法、路徑（不含查詢字串）、狀態、大小與耗時，不含 Cookie、Referer、User-Agent。**例外**：代理自己產生錯誤時，錯誤日誌會記該請求的 User-Agent（需求方已確認可以記錄，見 `docs/specs/decisions.md` S-16）。
- 語音 WebSocket 的讀寫逾時為 3600 秒，一般請求為 600 秒。AI 回覆的產生時間上限遠小於此（`AI_TOTAL_TIMEOUT_SECS` 預設 60 秒）；摘要論證樹在背景產生，有自己的上限（`ARGUMENT_TREE_TIMEOUT_SECS` 預設 300 秒，見 `docs/specs/summary-argument-tree.md`）。

### 固定位址與不要重建 default 網路

- `app` 與 `staging-app` 用 `ipv4_address` 固定在各自的 edge 網路上。代理以 `extra_hosts` 把 `app`（staging 是 `staging-app`）對應到這個位址，不查 Docker DNS，所以先啟動代理、或重建 `app` 都不受影響；要改位址時，兩個容器都要重建。其他容器只從 `ip_range` 配置，不會佔用它。
- **不要在 `docker-compose.yml` 對 `default` 網路加 `ipam`、`labels`、`driver_opts`。** 任何一項都會讓 compose 判定網路設定有變而重建它，會發生三件事：
  1. 重建網路要先停掉所有接在上面的容器，整個正式環境停止再啟動。
  2. 接在網路上的外部容器（`staging-proxy`）會擋住網路移除，正式環境整個停著。
  3. 設定沒變的容器只是停了再啟，會失去服務別名（`db`、`cascade`…），沒有重建的 app 還會失去固定位址。
- staging 的 `default` 網路也一樣：`docker-compose.staging.yml` 裡它的標籤與網段是已套用的設定，移除任何一項都會讓 compose 重建它，並停掉 `staging-db`。
- 若真的必須重建 `socrates-ntnu_default`，先拆掉接在上面的外部容器（`docker network disconnect`），讓 db 與 cascade 在同一次部署被重建（別名才會正確），並準備好失敗時的 `docker compose ... rm -f`（**不加 `-v`**）。

### 改代理設定時

1. 在任何有 Docker 的機器上跑 `scripts/verify-proxy.sh`（用假後端，不碰正式資料）。它檢查：轉發、`X-Forwarded-For`、後端自己的 503 原樣轉發、SSE 逐段送達、WebSocket 升級、大請求、停機頁，以及後端停掉後的恢復。CI 的 `Proxy` workflow 在相關檔案變動時也會跑。
2. SSE 與語音要另外用真的後端確認：開一場對話，回覆要逐段出現；試一次語音。
3. 升級 Pingap 版本前同樣要跑 `scripts/verify-proxy.sh`。
4. 只重啟代理：`docker compose $F --profile proxy restart proxy`（正式）。

### 回退

- 代理行為不對、其他正常：不改容器，把 Cloudflare Zero Trust 的 tunnel ingress 從 `http://proxy:80` 改成 `http://app:3000`。這時沒有停機頁，`TRUSTED_PROXIES` 仍包含 cloudflared 所在的網段，來源 IP 照常。staging 同理，改 `staging-proxy` 的 ingress。
- 確認停機頁（選擇性）：先告知使用者（會中斷服務），`docker stop socrates-ntnu-app-1`，公開網址應出現停機頁，之後 `docker start socrates-ntnu-app-1`。`app` 重啟後位址要仍是 `172.29.250.10`。

## 7. 來源 IP（TRUSTED_PROXIES）

登入限流以來源 IP 為鍵。`TRUSTED_PROXIES=172.16.0.0/12`（compose 網段：`proxy` 與 `cloudflared`）讓後端由右往左跳過受信任代理，取得 Cloudflare 帶來的真實來源。不要放整段 `100.64.0.0/10`，否則 tailnet 內任何裝置都能偽造來源。Pingap 只採用私有網段來的 `X-Forwarded-For`。

改變入口後要重驗：

1. 用手機在行動網路（關 Wi-Fi）先查自己的 IP，馬上開公開網址，故意輸入錯誤密碼登入一次。
2. 查 `login_failures`：

   ```bash
   docker exec socrates-ntnu-db-1 psql -U socrates -d socrates -c "select left(login_key,8), ip, failures, last_failed_at from login_failures order by last_failed_at"
   ```

3. `ip` 應該是手機的公網位址，不是 `172.x`（Docker 網段）。IPv6 來源會合併成 `/64` 網段，所以只會看到前四段，例如 `2a09:bac3:5808:323::/64`。行動網路的位址會變動，查 IP 與登入要在同一分鐘內做。
4. 測完刪掉測試紀錄（`login_key` 若是真實帳號輸入也要刪，避免殘留失敗次數）：`delete from login_failures where login_key like '<前 8 碼>%'`。

## 8. 資料庫

### 位置與備份

- 正式資料庫放在命名 volume `socrates-ntnu_pgdata_v2`（`docker-compose.msi-prod.yml` 以 `!override` 取代 `docker-compose.yml` 的 `pgdata`）。staging 資料庫在 `socrates-staging_pgdata_staging`。
- 不要改成 bind mount 到可能沒掛上的主機路徑：沒掛上時 Docker 不會報錯，而是悄悄建一個空目錄，Postgres 就會初始化一個全新的資料庫。
- volume 不是備份。備份分兩種：
  - 正式部署前自動備份：`/var/backups/socrates-prod/socrates-predeploy-*.sql.gz`（保留 14 份）。此目錄是 root 擁有，ray520 不能直接列出（唯讀查核時 `ls` 回 Permission denied），要用 `sudo ls -lt /var/backups/socrates-prod | head` 檢查。
  - 手動備份（只讀，不影響執行中的資料庫）：

    ```bash
    mkdir -p ~/ntnu-backups && (umask 077; docker exec socrates-ntnu-db-1 pg_dump -U socrates -d socrates --no-owner | gzip > ~/ntnu-backups/socrates-<名稱>-$(date +%Y%m%d-%H%M%S).sql.gz)
    ```

  - 備份含真實使用者資料：不進版控、權限限本人、用完要刪除（`shred -u`）。每日加密備份與還原演練是否適用 NTNU 尚待決定（S-09.3 第 3 節）。
- 保留的舊資料（勿刪，作為退路）：`socrates-ntnu_pgdata`（舊的正式 volume）。`socrates-intel-test_pgdata` 是瀏覽器測試資料，與正式資料無關；`socrates-intel-test_cascade_hf`、`socrates-intel-test_cascade_cache` 是正式 cascade 也在用的模型與編譯快取（由 `docker-compose.msi-prod.yml` 以 `name:` 指定），不要刪。

### 重啟後數資料

主機或 Docker 重啟後，除了 `/health`、`/ready`，還要數一下資料：

```bash
docker exec socrates-ntnu-db-1 psql -U socrates -d socrates -At -c "select count(*) from users"
```

和上次記錄的數字比對。資料庫被重新初始化時，`/health` 與 `/ready` 仍會回 200。

### 資料庫被重新初始化時的還原

1. 先確認真的是空的：`users`、`conversations` 筆數，`pg_postmaster_start_time()` 是不是剛剛，`_sqlx_migrations` 是不是從頭套用。
2. 不要再重啟 `db`。用最新的 `pg_dump` 備份還原；備份是 `--no-owner` 的純文字（gzip），含 `_sqlx_migrations`，還原進**空的**資料庫即可：
   - `docker stop socrates-ntnu-app-1`；移除壞掉的 `db` 容器（`docker compose $F rm -sf db`，不加 `-v`）。
   - 把 `docker-compose.msi-prod.yml` 的 `db.volumes` 改成**新的**命名 volume（例如 `pgdata_v3`，並在底部宣告），`docker compose $F up -d --no-deps db`，等 healthy，確認 `information_schema.tables` 為 0。
   - `gunzip -c <備份>.sql.gz | docker exec -i socrates-ntnu-db-1 psql -U socrates -d socrates -v ON_ERROR_STOP=1 -q`。
   - `docker compose $F --profile app up -d --no-deps --no-build app`（啟動時會套用備份之後新增的 migration），核對 `users`、`conversations`、`audit_logs`、`_sqlx_migrations` 與 `/health`、`/ready`。
3. 還原不回來的是「備份之後到事故之間」的資料，所以備份頻率決定損失，部署前與每次重啟後都要先有一份。

### 直接存取資料庫

規格要求每次直接存取資料庫都留紀錄（S-09.3）。在能以 docker 操作主機的電腦（主機本身，或 docker context 指向主機）於 repo 根目錄執行：

```bash
# 登記後開唯讀 psql；-- 之後的參數交給 psql
scripts/db-access/db-access.sh --admin admin@example.com --reason "排查登入失敗"
scripts/db-access/db-access.sh --admin admin@example.com --reason "核對筆數" -- -c 'SELECT count(*) FROM conversations'

# 只登記：事後補登（紀錄的時間是存取當時，理由前面註明補登時間）
scripts/db-access/db-access.sh --admin admin@example.com --reason "核對回饋" --record-only --at '2026-12-14 02:45+08'
```

- staging 加 `--staging`。紀錄寫在被存取的那個資料庫，從該環境的 `/admin/audit-logs` 看，操作類型是 `database_accessed`。
- `--admin` 必須是啟用中的系統管理者。它是操作者自己申報的，不做身分驗證：能直接連進資料庫的人本來就能改任何資料列。
- `--reason` 不寫對話原文、姓名、學號或其他個資。
- psql 預設唯讀；確實要寫入時在 session 內 `SET default_transaction_read_only = off;`，並在 `--reason` 寫明。
- 直接 `docker exec … psql`、解密還原備份不經過腳本，**不會自動留紀錄**，要另外用 `--record-only` 登記。

### 刪除資料庫的限制

- 不要對 `socrates-ntnu` 執行 `down -v`，除非試用負責人明確同意刪除資料：它會刪掉專案的命名 volume，包含 `socrates-ntnu_pgdata_v2`。
- 刪除前先告知試用負責人，並留下 `_sqlx_migrations` 與 `users` 的摘要以便核對。

### migration 的執行方式

- 目前正式與 staging 的 `app` 都設 `RUN_MIGRATIONS=true`，由後端啟動時套用 migration。這與 S-09.3 的規格不同（規格要求部署前單獨執行 `sqlx migrate run`），維持現狀，直到維運負責人決定是否改變（見 §13）。
- 部署前一定要有備份（自動部署已內建；手動部署要自己做）。
- `sqlx::migrate!()` 在編譯時才嵌入 migration 檔；新增或還原 migration 後，要 touch `backend/src/main.rs` 強制重編，否則會跑到舊的 migration 內容。
- 日誌出現 `failed to run migrations` 時，表示資料庫的 migration 紀錄與程式不一致。先比對 `_sqlx_migrations` 的 checksum，不要直接 `down -v`。
- 不要修改已套用的 migration 檔；要修正 schema，新增一個 migration。
- migration 有變動時，先在還原的備份上演練：另起臨時 PostgreSQL（不要用正式的 db，也不要共用它的 volume），還原備份，用新版後端加上 `RUN_MIGRATIONS=true` 啟動（`LISTEN_ADDR` 改到別的連接埠），確認沒有 `VersionMismatch`，並檢查資料搬移結果。用完以 `docker rm -fv` 移除，連同 volume。

## 8.5 語音節點與內部端點隔離（S-19）

伺服器端語音可以有多個節點（cascade 整組所在的設備，硬體不限）。`CASCADE_REALTIME_URL`／`CASCADE_LLM_TOKEN` 是固定存在的「環境節點」（`CASCADE_MAX_SESSIONS` 選填，預設不限）；其他節點由管理者以 API 新增，**不必重啟後端**：

- `GET/POST /api/admin/voice-nodes`、`PATCH/DELETE /api/admin/voice-nodes/{id}`、`POST /api/admin/voice-nodes/{id}/rotate-token`（詳見 `/api/docs`）。新增與輪換的回應**只此一次**含節點密鑰，之後看不到，請當場存進新節點的 `CASCADE_LLM_TOKEN`。
- 新節點的 cascade 要滿足 S-19 第 2 節的契約：`/v1/realtime`、同主機同埠的 `/health`、`sglang-omni==0.2.0` 並套用 `patch_dialog.py`；`CASCADE_LLM_TOKEN` 用上面那把，`CASCADE_LLM_BASE_URL`（`docker/cascade/entrypoint.sh` 會代入 `launch.yaml`）指向後端的**內部端點位址**。
- 下線用 `status: "draining"`（不接新場次、進行中的繼續到結束）；節點遭入侵或必須立刻切斷用 `"disabled"` 或刪除（密鑰立即失效，進行中的場次約 2.5 秒內結束）。
- 學生的音訊走 `ws://` 是明文：遠端節點的 `realtime_url` 必須在私網（tailnet 之類的加密網路）內，否則用 `wss://`。後端只強制節點網址的主機在內網（私有 IP、內部主機名稱，見 S-19 7.1），不強制加密，由部署方負責。

### 內部端點只在 tailnet（`INTERNAL_LISTEN_ADDR`）

`/internal/cascade/*` 由後端獨立的 3001 提供，公開的 3000 不再有這些路由，只有 tailnet 連得到（`INTERNAL_LISTEN_ADDR` 設定在 `deploy/prod.env`、`deploy/staging.env`，埠映射在 `docker-compose.msi-prod.yml`、`docker-compose.staging.yml`，隨自動部署生效）：

| 環境 | 後端內部埠（容器內） | msi_cubi 對 tailnet 開的位址 | msi_cubi 自己的 cascade 回呼 |
| --- | --- | --- | --- |
| 正式 | `0.0.0.0:3001` | `100.71.164.60:3001` | `http://app:3001/internal/cascade/v1`（compose 網路內） |
| staging | `0.0.0.0:3001` | `100.71.164.60:3002` | 沒有自己的 cascade |

- `INTERNAL_LISTEN_ADDR` 與 msi_cubi cascade 的 `CASCADE_LLM_BASE_URL` 寫在同一個疊加檔，一起改、一起部署；只改一邊，正式的語音會整個壞掉。
- 內部埠不綁 `0.0.0.0`，宿舍網路與公網都連不到；tailnet 內仍要節點密鑰（Bearer）。
- 改 cascade 的環境變數會讓自動部署直接重建 cascade（不像換映像會先等場次結束），核准這種部署前先確認沒有語音場次：`docker logs --since 10m socrates-ntnu-cascade-1`。
- 確認：公開網址 `curl -i https://se3socrateschat.ntnu.cc/internal/cascade/v1/models` 拿到前端頁面（200、`text/html`，SPA 的後備頁，不是 API），`curl -i -X POST https://se3socrateschat.ntnu.cc/internal/cascade/v1/chat/completions` 回 405；從 tailnet 內 `curl -i http://100.71.164.60:3001/internal/cascade/v1/models` 回 401（沒帶密鑰）；`docker logs socrates-ntnu-cascade-1` 沒有重啟迴圈。

### 遠端節點：同一台機器同時服務正式與 staging

一個 cascade 容器只有一個回呼位址和一把密鑰，所以一台機器要同時接兩個後端，就一個後端一個 cascade 容器，共用同一組 tts、whisper、adapter（`docker-compose.cascade-2.yml` 的 `cascade-b`；共用 TTS 代表一邊負載高會拖慢另一邊，2026-11-26 決定接受）。

| 容器 | 接的後端 | 回呼（`CASCADE_LLM_BASE_URL`） | 節點網址（`realtime_url`） |
| --- | --- | --- | --- |
| `cascade` | staging | `http://100.71.164.60:3002/internal/cascade/v1` | `ws://<節點 tailnet IP>:8110/v1/realtime` |
| `cascade-b` | 正式 | `http://100.71.164.60:3001/internal/cascade/v1` | `ws://<節點 tailnet IP>:8111/v1/realtime` |

- 兩邊各自用管理 API 登錄節點，各拿一把密鑰。新增的節點一律是 `active`，所以新增後先 `PATCH` 成 `draining`，等節點的 cascade 用新密鑰起來、`/health` 正常後再改回 `active`，免得學生被分到還沒啟動的節點（雖然連不上時會自動改用下一個節點）。
- 目前（2026-12-02）：筆電 `raynb`（`100.126.176.102`，RTX 4050）的 `cascade` 接 staging、`cascade-b` 接正式，兩邊的節點都叫 `raynb-rtx4050`；compose 與密鑰在筆電的 `~/socrates-node/`（不進版控），`cascade-b` 的埠只綁筆電的 tailnet 位址。
- `max_sessions` 兩邊都設 1：後端不知道另一個環境的場次，同一台機器最多同時 2 場。
- 節點的 realtime 埠沒有驗證，只能讓 msi_cubi 經 tailnet 連到；不要開到公網。

## 8.6 語音服務節點（ASR／TTS，S-19.1）

後端設了 `VOICE_VAD_MODEL`（Rust 直接協調語音）之後，ASR 與 TTS 的節點可以在管理頁 `admin/services` 直接新增、編輯、暫停、刪除，**不必改環境變數或重啟**（規格見 [S-19.1](../specs/S-19.1-voice-service-nodes.md)）。

- **前提**：後端容器要讀得到 VAD 模型（`VOICE_VAD_MODEL`，選填 `VOICE_TURN_MODEL`）。這兩個檔案是環境設定，不在管理頁；`VOICE_ASR_URL`、`VOICE_TTS_URL` 可以都不設，節點全由管理頁登錄。
- **網址**：OpenAI 相容的 base URL（含 `/v1`），主機必須是內網（tailnet IP、`.ts.net`、compose 服務名…）。例如筆電節點：`http://100.126.176.102:8201/v1`（Whisper）、`http://100.126.176.102:8200/v1`（Kokoro）。節點的埠只能開給後端所在主機經 tailnet 連到，**沒有驗證，不要綁 0.0.0.0**，學生語音以 HTTP 明文送過去。
- **換節點的順序**：先新增新節點、確認卡片變「正常」，再把舊節點設成「排空中」或刪除；進行中的請求照常完成。
- 環境節點（`env-asr`、`env-tts`）在管理頁只顯示，要改得改環境變數並重建 `app`。
- 池裡 ASR 或 TTS 任一種沒有健康節點時，語音回 `503 voice_unavailable`，前端改用瀏覽器語音。
- **診斷「這一輪沒有成功，語音對話先停止了」**：瀏覽器收到的 `socrates.turn.failed` 帶 `code`，管理頁 `admin/metrics`「外部依賴」區塊（或 `GET /api/admin/metrics`）也有對應計數，不必翻容器日誌：
  - `socrates_voice_turn_failures_total{reason}`：失敗的語音回合，`reason` 就是 `code`。`asr_failed`＝辨識失敗（已重試仍失敗；只丟掉那一句，語音會話繼續）、`vad_failed`＝語音活動偵測出錯、`submit_failed`＝辨識後送出訊息失敗（維護模式、字數不合…）、`ai_failed`＝AI 回覆失敗（AI 失敗類別另見 `admin/diagnostics`）、`tts_failed`＝語音合成失敗、`classroom_ai_unavailable`＝教室 AI 不可用。
  - `socrates_voice_service_requests_total{kind,outcome}`：對辨識（`asr`）與合成（`tts`）節點的**每一次嘗試**（重試算一次）。`outcome`：`ok`、`client_error`（請求被 4xx 拒絕）、`server_error`（5xx 或逾時）、`unreachable`（連不上）、`no_node`（沒有可用節點）。`asr_failed` 偏多時看 `asr` 的 `server_error`／`unreachable`／`no_node` 哪個在增加。
  - `socrates_voice_turn_funnel_total{stage}`：每句話走到哪一關，`stage` 依序為 `speech_detected`（偵測到開口）、`too_short`（太短沒送辨識）、`asr_requested`（送辨識）、`empty_transcript`（辨識無內容）、`transcribed`（辨識出文字）、`delivered`（存成學生訊息並交給 AI）。「每次講話成功傳到 LLM 的比率」＝`delivered`÷`speech_detected`；`empty_transcript` 偏高看辨識端的幻聽過濾與收音環境，`too_short` 偏高看收音雜訊。
  - 計數從後端容器啟動後累積，重啟歸零。
- **診斷「即時語音無法使用」（改用瀏覽器語音）**：瀏覽器讀不到 WebSocket 升級被拒絕的原因，只看到連線失敗；原因在後端：
  - 日誌有 `voice connection rejected`，`reason`＝`session_active`（同一位學生已有一場：上一場還在收尾，或對方沒正常關閉、要等 20 秒存活偵測收掉）、`at_capacity`（超過 `VOICE_MAX_SESSIONS`）、`no_healthy_service_node`（節點池沒有健康的 ASR／TTS）、`no_cascade_node`（舊路徑沒有節點）。不含使用者與對話。
  - `socrates_http_request_errors_total{route="/api/conversations/{id}/voice",error_code=…}` 與 `socrates_http_requests_total{…status_class="4xx"}` 有各錯誤碼的次數，`admin/metrics` 的「HTTP 錯誤」也看得到。
  - 瀏覽器會先換新的 socket 重試兩次（約 1 秒、2 秒後），所以偶發的 `session_active` 通常學生不會察覺；用完重試才改用瀏覽器語音。

## 8.7 獨立語音節點（S-21）

在管理頁登錄 `session` 種類的節點，或設環境變數 `VOICE_NODE_URL`（密鑰 `VOICE_NODE_TOKEN`）。非機密的 `VOICE_NODE_URL`、`VOICE_NODE_ALLOW_INSECURE_HTTP` 寫在進版控的 `deploy/prod.env`／`deploy/staging.env`；`VOICE_NODE_TOKEN` 只放主機端秘密檔（§3）。

- **節點與本體不在同一台主機時，要用 `https` 或 VPN。** `https` 需要公開 CA 簽發的憑證（自簽與私有 CA 不行），節點本身只提供 HTTP，要在前面放反向代理。
- 明文 `http://` 預設只接受本機（`127.0.0.1`、`localhost`）與 tailnet（`100.64.0.0/10`、`*.ts.net`）位址。
- `VOICE_NODE_ALLOW_INSECURE_HTTP=1`（預設關閉）放寬上一項，例如同一份 compose 的 `http://voice-node:8300`。密鑰與語音會以明文傳送，只在確定那段網路可信時開啟；開啟時後端啟動會記一次警告。管理頁登錄的節點仍必須是內網位址。

## 9. 客訴通知信（SMTP）

客訴表單（`/complaint`）與管理者的「客訴」頁（`/admin/complaints`）不需要設定就能用；沒設定 SMTP 時客訴照常存資料庫，寄信狀態顯示「未寄信（尚未設定 SMTP）」。要讓管理者收到通知信，請在進版控的 `deploy/prod.env` 設定非機密項目，並在主機 `.env` 設定帳號密碼與收件信箱（變數說明見 `.env.example`）：

`deploy/prod.env`：
```
SMTP_HOST=...
SMTP_FROM=Socrates <noreply@example.edu>
```

主機端 `/var/lib/socrates-prod/.env`：
```
COMPLAINT_TO=admin1@example.edu,admin2@example.edu
SMTP_USERNAME=...
SMTP_PASSWORD=...
```

- `SMTP_HOST`、`SMTP_FROM`、`COMPLAINT_TO` 缺任何一項就視為沒啟用；格式錯誤時後端啟動會失敗並指出是哪個變數（不印出位址或密碼）。
- 預設用 STARTTLS（埠 587）；Gmail 這類服務要用應用程式密碼。`SMTP_SECURITY=tls` 走埠 465；`none` 只給本機測試。
- 改主機 `.env` 後要手動重建 `app`（`--force-recreate`）才會生效；改 `deploy/prod.env` 則隨自動部署生效。
- 寄信失敗不影響提交者。管理者在「客訴」頁看到「寄信失敗」、一直停在「寄送中」（寄送途中後端重啟）或「未寄信」（設定 SMTP 之前送出的）時，可按「重寄通知信」；已寄出的沒有這個按鈕。注意：「寄送中」其實仍在寄的時候按重寄可能寄出兩封。
- 日誌只會有客訴編號與失敗類別（`build`／`timeout`／`transport`）。要查原因請直接測 SMTP 連線。
- 信件不含學號、電子郵件與對話原文；描述的原文只在信件內文與管理者的「客訴」頁。

## 10. 管理者帳號與密碼

啟動時，`.env` 的 `ADMIN_EMAILS` 指定的信箱會建立管理者帳號，初始密碼來自 `ADMIN_INITIAL_PASSWORD`，且首次登入必須改密碼。

- 正式的 `.env` 不設定 `ADMIN_INITIAL_PASSWORD`。它只在建立新帳號時使用；啟動時不會重設既有帳號的密碼。
- 以初始密碼建立的管理者帳號 `must_change_password = true`，要由管理者登入後改密碼。

### 更改自己的密碼（已登入）

- 用臨時密碼登入後，網頁會要求先更改密碼。之後所有人都可點右上角的頭像進入「帳號」頁（`/account`）的「更改密碼」自行更改。沒有內建密碼的教師與管理者，頭像沒有連結，但帳號頁仍有更改密碼的按鈕（依帳號類型顯示）。示範帳號不能改密碼。目前密碼連續輸錯 5 次會鎖定 15 分鐘（S-18）。
- API：`POST /api/auth/change-password`，body 為 `current_password` 與 `new_password`。新密碼長度 8 到 128 個字元，不能與舊密碼相同。成功回 204，同一帳號的其他 session 會失效。

### 重設其他使用者的密碼（忘記密碼）

- 由另一位管理者在後台「管理者管理」頁（`/admin/admins`）點該帳號的鑰匙圖示，或呼叫 `POST /api/admin/users/reset-password`，body 為 `{"email": "..."}`。新增管理者也在同一頁（`POST /api/admin/admins`）。環境變數 `ADMIN_EMAILS` 的第一個管理者帳號受保護，密碼只能由本人重設（其他管理者無法重設）。
- 回應中的 `temporary_password` 只會出現這一次，要交給本人，不要寫進日誌、聊天或 issue。
- 該使用者的所有 session 會立即失效，登入後必須改密碼。
- 這個呼叫同樣需要 `Origin` 標頭等於公開網址。

### 沒有其他管理者可以重設時

1. 優先：如果管理者有使用同一信箱的 Google 帳號，可以用 Google 登入，會綁定到同一個帳號（不受改密碼限制）。
2. 如果上一步不可行，`ADMIN_INITIAL_PASSWORD` 無法重設既有帳號。只能直接修改資料庫中的密碼雜湊，必須先與試用負責人確認，並使用 Argon2id 產生 PHC 格式的雜湊。

## 11. 示範模式

正式環境固定設為 `DEMO_MODE=false`（`deploy/prod.env`）。需要發表時可在 `deploy/prod.env` 暫時改為 `DEMO_MODE=true` 並部署（或緊急時以環境變數覆寫重建 `app`），但注意正式環境是**公開網址**：

- 示範教師與學生的密碼寫在原始碼裡、登入頁也會列出來，任何人都能用它們登入，看到所有示範資料。示範帳號不含管理者。以 `DEMO_MODE=true` 啟動會把既有的示範帳號重新啟用並重設成公開密碼。
- 發表完成後把 `DEMO_MODE` 拿掉並重建 `app`：端點會回 404、登入頁不再列出帳號，但示範帳號仍帶著公開密碼，要在管理者介面停用或重設密碼。
- 目前正式資料庫的處置：10 位示範學生已停用；示範教師 `demo.teacher@example.com` 維持啟用（顯示名稱「測試用教師」），密碼已由管理者重設為非公開值。
- `scripts/seed-demo.sh` 跟不上目前的資料表（活動改為多題目後沒有 `topic_id` 欄位，第二段會中止），正式環境不要執行。staging 用 `scripts/seed-staging.sh`（見 §12）。

## 12. staging 環境

只有 app、db、proxy，**主機上不跑語音服務**（沒有 cascade、Whisper、TTS；語音走外部 ASR／TTS 節點，見下方「語音引擎」），空資料庫加合成資料。網址與作法與正式相同：Cloudflare for SaaS 自訂主機名稱加學校 DNS，進**同一條** tunnel（見 §2）。記憶體上限：`staging-app` 768 MB、`staging-db` 512 MB、`staging-proxy` 64 MB。

- 服務名是 `staging-app`、`staging-db`、`staging-proxy`，不叫 `app`、`db`、`proxy`（理由見 §2）。
- 正式環境沒在跑時，`staging-proxy` 起不來（它要接的網路 `socrates-ntnu_default` 不存在）。
- Google 登入要在 Google Cloud Console 加 `https://staging.se3socrateschat.ntnu.cc/api/auth/google/callback`。

### 合成資料（首次建立或重置）

以 root 在 `/var/lib/socrates-staging` 執行，並帶上 `STAGING_APP_IMAGE_TAG`：

```bash
sudo -H bash -c 'cd /var/lib/socrates-staging && export STAGING_APP_IMAGE_TAG=staging-$(git rev-parse --short=12 HEAD) && docker compose -f docker-compose.staging.yml up -d --no-build'
```

1. **公開網址已上線時，先停代理**：`sudo -H bash -c 'cd /var/lib/socrates-staging && export STAGING_APP_IMAGE_TAG=staging-$(git rev-parse --short=12 HEAD) && docker compose -f docker-compose.staging.yml stop staging-proxy'`，做完第 4 步。DEMO_MODE 開著時登入頁會列出公開的示範帳號與密碼，不能在公網可達時開。
2. 開 DEMO_MODE 讓後端建立示範帳號：`sudo -H bash -c 'cd /var/lib/socrates-staging && export STAGING_APP_IMAGE_TAG=staging-$(git rev-parse --short=12 HEAD) && STAGING_DEMO_MODE=true docker compose -f docker-compose.staging.yml up -d --no-build'`。
3. 匯入合成資料（可重複執行；不需要管理者密碼）：`DEMO_PSQL='docker exec -i socrates-staging-staging-db-1 psql -U socrates -d socrates' ./scripts/seed-staging.sh`。不用 `seed-demo.sh`，它是舊 schema。
4. **馬上把示範帳號密碼換成私有的**（`UPDATE users SET password_hash = <argon2id> WHERE student_id LIKE '115000%' OR email = 'demo.teacher@example.com'`），再以同樣的方式、不帶 `STAGING_DEMO_MODE` 執行 `up -d` 關掉 DEMO_MODE（`up -d` 會一併啟動 `staging-proxy`）。staging 在公網，公開的示範密碼不能留著。

### 語音引擎（Rust 直接協調，#842、S-19.1）：部署時自動啟用

`VOICE_VAD_MODEL`、`VOICE_TURN_MODEL` 寫在進版控的 `deploy/staging.env`（經 PR 與自動部署生效；`docker-compose.staging.yml` 只保留容器拓樸與 `STAGING_DEMO_MODE`、`STAGING_APP_IMAGE_TAG`）。語音走管理頁 `admin/services` 登錄的 ASR／TTS 節點（§8.6），不再用 S-19 的遠端 WebSocket 節點（§8.5；筆電的舊節點與兩邊的登錄列已於 2026-12-03 淘汰）。

模型檔由一次性服務 `staging-voice-models` 放進命名卷 `voice_models_staging`，`staging-app` 唯讀掛在 `/models`：

- 腳本與雜湊在 `docker/staging/fetch-voice-models.sh`：Silero VAD v5.1.2、Smart Turn v3.2（固定的 Hugging Face commit），一律用 SHA256 驗證。換模型版本時，網址與 SHA256 一起改。
- 已存在且雜湊相符就略過；檔案損毀會重抓；雜湊不符會丟棄並讓服務失敗（先下載成 `.part` 再改名，後端不會讀到寫到一半的檔案）。
- 映像是固定到 digest 的 `curlimages/curl`（app 映像為了縮小已清掉 curl）。
- `staging-app` 要等它成功才啟動（`service_completed_successfully`）。

沒有健康的 ASR 與 TTS 節點時，語音回 `503 voice_unavailable`，前端改用瀏覽器語音，所以節點要先登錄、卡片是「正常」。`staging-app` 的記憶體上限是 768 MB，夠不夠新引擎的同時場次還沒量過；看到 `OOMKilled`（`docker inspect socrates-staging-staging-app-1`）再調。

**失敗時（實測過的行為）**

- 下載失敗或 SHA256 不符 → `docker compose up` 回非零，部署失敗。compose 會**先把 `staging-app` 換成新容器、再檢查相依**，所以失敗的部署會讓 staging 停擺（新容器建好但沒啟動），直到修好；它不會保留舊的繼續跑。看 `docker logs socrates-staging-staging-voice-models-1`，修好原因（例如主機對外連線）後重跑部署，初始化會再試。
- 這個風險只在第一次部署與換模型版本：檔案已在卷裡且雜湊相符時，之後的部署不需要網路。
- 模型載入失敗（檔案壞、libonnxruntime 不相容）→ `staging-app` 起不來，部署的健康檢查 60 秒內沒回 200 而失敗；看 `docker logs socrates-staging-staging-app-1`。
- 上游檔案變了 → 雜湊不符。不要硬用；確認新檔案後再改腳本。

**回退**：用一般 PR 還原這次的改動（卷留著無妨）。回退後 staging 沒有語音，因為舊的遠端節點已淘汰。

### 注意

- `/var/lib/socrates-staging` 會被部署腳本 `git reset --hard`，**不要在那裡手動改程式**。
- 改主機端 `.env.staging` 後，用 §5 的指令加 `--force-recreate staging-app` 重建；改 `deploy/staging.env` 則經 PR 合併並觸發自動部署即可。
- 不要用 `down -v`。

## 13. 語音（cascade，Intel 版）

正式環境的語音 cascade 用 `docker-compose.intel.yml` 疊在 `docker-compose.yml` 上（msi_cubi 沒有 NVIDIA）。映像 tag 由 `.env` 的 `CASCADE_INTEL_TAG` 指定，映像與 NVIDIA 版的 `socrates-cascade:latest` 分開。

| 服務 | 裝置 | 映像 |
| --- | --- | --- |
| `cascade-whisper` | NPU（OpenVINO GenAI，模型 `OpenVINO/whisper-small-int8-ov`；`WHISPER_OV_DEVICE` 預設 `NPU`） | `socrates-cascade-whisper-npu` |
| `cascade-tts` | iGPU（PyTorch XPU，Kokoro，`KOKORO_DEVICE=xpu`） | `socrates-cascade-tts-xpu` |
| `cascade`、`cascade-adapter` | CPU | `socrates-cascade-core` |

- 短音訊分流：實際人聲短於 2 秒的音訊，`cascade-whisper` 改用 faster-whisper `small`（CPU int8，2 個 worker、各 2 條執行緒）辨識並丟掉信心不足與重複迴圈的段落，因為 NPU 版拿不到信心分數、短回音會變成假的學生發言；2 秒以上仍走 NPU。真正的短回答因此多約 1 秒。CPU 模型第一次啟動時下載到 HF 快取（約 500 MB）。超過 2 秒的回音與整句回音擋不住。
- 主機需求：核心已載入 `xe`（iGPU）與 `intel_vpu`（NPU），`/dev/dri/renderD128` 與 `/dev/accel/accel0` 存在；容器內的使用者要能存取這兩個裝置，`RENDER_GID` 填主機 render 群組的 gid（`getent group render`，msi_cubi 是 991）。
- 兩個映像都以非 root 的 `app`（UID 1000）執行，只有 `/cache`、家目錄與 `/tmp` 可寫。從舊的 root 版升級時要調整快取的擁有者，見本節「語音映像改成非 root」。
- 建置前提：NPU 的使用者空間驅動不在 Ubuntu 倉庫。要把 Intel linux-npu-driver 發行檔的 `intel-level-zero-npu`、`intel-driver-compiler-npu` 與 PPA 的 `libze1` 三個 `.deb`（版本與主機一致，msi_cubi 放在 `~/npu_driver`）放進 `docker/cascade-intel/npu-debs/`（已列入 `.gitignore`）。
- 建置與啟動：

  ```bash
  docker compose -f docker-compose.yml -f docker-compose.intel.yml --profile cascade build
  ```

  正式環境的啟動、重建方式見 §5（四個檔、四個 profile）。
- 換版：正式環境由自動部署處理（§4，tag 與判斷規則見該節），不需要手動改 `CASCADE_INTEL_TAG`。手動換版才改 `.env` 的 `CASCADE_INTEL_TAG`，再重建 cascade 服務（不要重建 `app`）。
- 自動建映像的限制：
  - `docker/cascade-intel/npu-debs/` 在部署目錄（`/var/lib/socrates-prod`）裡沒有 `.deb` 時，自動部署**不會重建 `cascade-whisper` 映像**，沿用現有映像並印警告；whisper 的變更要由 root 把 `.deb` 放進去後手動建置。msi_cubi 的正式部署目錄已放好（2026-12-26 確認）。
    - 放進去的是三個 `.deb`：`intel-level-zero-npu`、`intel-driver-compiler-npu`、`libze1`（msi_cubi 在 `~/npu_driver`，合計約 49 MB）。`intel-fw-npu` 是核心用的韌體，只裝在主機，**不要**放進這個目錄（`COPY *.deb` 會把它一起裝進映像）。
    - **不能用 symlink。** docker build 的 `COPY` 不跟隨指向 build context 外面的 symlink，會直接失敗（`"/debs/a.deb": not found`，2026-11-27 在 msi_cubi 以 docker 29.1.3 實測）。同一個檔案系統上的**硬連結**可以（`/home/ray520` 與 `/var/lib/socrates-prod` 在同一個裝置），複製也可以。
    - 放法（root）：`cd /var/lib/socrates-prod/docker/cascade-intel/npu-debs && ln ~ray520/npu_driver/{intel-level-zero-npu,intel-driver-compiler-npu,libze1}_*.deb .`（`ln` 失敗就改 `cp`）。`.deb` 被 `.gitignore` 忽略，部署時的 `git reset --hard` 不會刪它們。放好之後，下一次 whisper 輸入檔有變動，自動部署就會重建 whisper 映像。
  - 建置沒有快取，冷建一組約 30 分鐘以上（`socrates-cascade-core` 實測 21 分鐘），所以 workflow 的 `timeout-minutes` 是 120。建完會清建置快取（約 30 GB），避免寫滿磁碟；磁碟可用空間不足 50 GB 時不建。
  - 換 cascade 時，`cascade`、`cascade-adapter`、`cascade-tts`、`cascade-whisper` 會一起重建（tag 變了），語音中斷約 4 分鐘（`cascade-tts` 載入模型的 `start_period` 是 240 秒），所以腳本會先等沒有場次。
  - 包裝腳本要由 root 重新安裝才會生效（§4「主機的一次性設定」）。第一次安裝前，先對現有三個映像補上輸入標籤，避免自動部署把已經是新的映像再建一次：

    ```bash
    cd /var/lib/socrates-prod   # root；對每個映像，用該映像的輸入檔最後一次 commit 當標籤
    c() { git log -1 --format=%H -- "$@"; }
    T=intel-$(c docker/cascade docker/cascade-intel scripts/whisper_text.py scripts/whisper_echo.py | cut -c1-12)
    label() { # label <repo> <現行 tag> <輸入檔...>
      local repo=$1 cur=$2; shift 2
      printf 'FROM %s:%s\nLABEL socrates.inputs=%s\n' "$repo" "$cur" "$(c "$@")" | docker build -q -t "$repo:$T" -
    }
    label socrates-cascade-core        "$(sed -n 's/^CASCADE_INTEL_TAG=//p' .env)" docker/cascade/tts_adapter.py docker/cascade/patch_dialog.py docker/cascade/launch.yaml docker/cascade/entrypoint.sh docker/cascade-intel/core.Dockerfile
    label socrates-cascade-tts-xpu     "$(sed -n 's/^CASCADE_INTEL_TAG=//p' .env)" docker/cascade/kokoro_server.py docker/cascade-intel/tts.Dockerfile
    label socrates-cascade-whisper-npu "$(sed -n 's/^CASCADE_INTEL_TAG=//p' .env)" docker/cascade-intel/whisper.Dockerfile docker/cascade-intel/whisper_ov_server.py docker/cascade-intel/npu-debs scripts/whisper_text.py scripts/whisper_echo.py
    ```

    注意：自動建映像永遠從部署分支（`deploy/msi-cubi-intel`）的檔案建，不是從 main。`launch.yaml` 的 B（`vad`、`turn_detection` 併進 cascade 程序，`docs/specs/cascade-slimming.md`）若還沒合進部署分支，重建出來的映像就沒有 B。2026-11-27 起正式環境跑的是手動補上 B 的 `intel-20261127`；補標籤等於讓腳本把它當成目前部署分支的映像，下次 cascade 輸入檔有變動、重建時就會用部署分支的檔案，所以要先把 main 的 B 帶進 `deploy/msi-cubi-staging` 與 `deploy/msi-cubi-intel`，否則重建會失去 B。
- `cascade-tts` 的第一次啟動要載入模型並編譯 SYCL 核心，healthcheck 的 `start_period` 是 240 秒。這段期間 healthcheck 未過屬正常。

已知差異與風險：

- openvino-genai 不回 `no_speech_prob`、`avg_logprob`，沒有 faster-whisper 版的信心過濾；改靠能量門檻加 Silero VAD。真人、多口音、雜訊環境的辨識品質沒有用真實語料比過 faster-whisper，只用合成語音驗證了鏈路與噪音。
- 取不到功耗（RAPL、hwmon 要 root）；省電只以 CPU 秒數佐證。
- Kokoro 遇到新長度的句子首次會多 0.1 到 0.7 秒（SYCL 核心編譯，`SYCL_CACHE_PERSISTENT=1`，快取在 `cascade_cache` volume）。
- cascade 日誌有 mooncake、nixl 的 ERROR：可選的傳輸層沒裝，不影響功能。

### 語音映像改成非 root（一次性）

正式環境的兩個快取 volume 由舊的 root 版映像建立，檔案屬於 root。`app` 讀得到，所以沒改擁有者也能啟動與使用，但寫不進去：SYCL 編譯快取不會更新，換模型時會下載失敗，日誌會出現 `Permission denied`。

在 msi_cubi 執行（`ray520` 即可，不用 sudo；借用現行的 TTS 映像，不連網路，不到一秒）：

```bash
docker run --rm --network none -u 0 --entrypoint chown \
  -v socrates-intel-test_cascade_hf:/hf -v socrates-intel-test_cascade_cache:/cache \
  "$(docker inspect -f '{{.Config.Image}}' socrates-ntnu-cascade-tts-1)" -hR 1000:1000 /hf /cache
```

1. **部署前**跑一次。執行中的 root 版容器不受影響，不必停服務。
2. 部署，等語音服務變 healthy。
3. **部署後**再跑一次，補上舊容器在這段期間以 root 寫的檔案。
4. 確認兩個指令都印 `1000`。`cascade-whisper` 仍是 `0` 時，代表映像沒有重建（見上面的 `npu-debs`）。

   ```bash
   docker exec socrates-ntnu-cascade-tts-1 id -u
   docker exec socrates-ntnu-cascade-whisper-1 id -u
   ```

還原：換回舊的 root 版映像即可，擁有者不必改回來，root 照樣能讀寫。之後再換成非 root 版時，重跑一次上面的指令。

全新的 volume 會沿用映像裡 `/cache` 的擁有者，不需要這個步驟。但 `cascade-tts` 第一次編譯 SYCL 核心時記憶體用量較高：2026-12-26 在 msi_cubi 實測，限制 3.5 GB 會被 OOM 終止，5.5 GB 可以完成。

### 新語音引擎上線到正式環境（Rust 直接協調，一次性，root）

staging 已跑新引擎（§12）；把它帶進正式環境的「預覽版 → 正式版」PR 合併前後，有兩件事不會自動發生，要由 root 在 msi_cubi 做一次：

1. 舊的包裝腳本不認識新版：它仍會建 `socrates-cascade-core` 映像，但 `core.Dockerfile` 已刪除，建置失敗而中止（在 `compose up` 之前，正式環境維持舊版）。包裝腳本不隨 commit 更新（§4），所以要重新安裝。
2. 正式環境的 `voice_models` 卷一開始是空的，後端載入不到 `VOICE_VAD_MODEL` 會直接結束。`docker-compose.msi-prod.yml` 的一次性服務 `voice-models`（和 staging 的 `staging-voice-models` 用同一支腳本與 SHA256）會在部署時補上，並讓 `app` 等它成功才啟動；但**第一次**最好先手動跑一次，這樣部署當下不依賴對外連線（compose 會先把 `app` 換成新容器再檢查相依，下載失敗會讓正式環境停擺到修好為止）。

**順序**（本節的 compose 與腳本變更先合進 `deploy/msi-cubi-staging`，再由「預覽版 → 正式版」的 PR 帶到 `deploy/msi-cubi-intel`）：

1. 合併 staging 到正式的 PR（push 到 `deploy/msi-cubi-intel`）。`prod-deploy` 要人工核准，**先不要核准**那次執行；若已有別人核准，等它跑完或取消。
2. 在 msi_cubi 以 root 取得新檔案並重新安裝包裝腳本。sudoers 沒有變，不必重裝。

   ```bash
   cd /var/lib/socrates-prod
   git fetch origin deploy/msi-cubi-intel
   git reset --hard origin/deploy/msi-cubi-intel   # 與部署時做的事相同；.env 與 npu-debs 被 .gitignore，不受影響；執行中的容器不會因此改變
   git diff --quiet origin/deploy/msi-cubi-intel -- scripts/host/socrates-prod-deploy && echo "腳本與分支一致"
   install -o root -g root -m 0755 scripts/host/socrates-prod-deploy /usr/local/sbin/socrates-prod-deploy
   bash -n /usr/local/sbin/socrates-prod-deploy
   runuser -u gha-runner-prod -- docker ps                       # 應該失敗（不在 docker 群組）
   runuser -u gha-runner-prod -- sudo -n /usr/local/sbin/socrates-prod-deploy 0000000000000000000000000000000000000000   # 應該被拒絕
   ```
3. 先把兩個模型檔放進卷（要對外連線；已存在且雜湊相符就略過）。用部署時同一組 `-f` 與 profile，專案名稱 `socrates-ntnu` 由疊加檔決定：

   ```bash
   cd /var/lib/socrates-prod
   F="-f docker-compose.yml -f docker-compose.intel.yml -f docker-compose.msi-prod.yml -f docker-compose.tunnel.yml"
   docker compose $F --profile app run --rm voice-models
   docker compose $F --profile app run --rm --entrypoint ls voice-models -l /models   # 應有 silero_vad.onnx、smart-turn-v3.2-cpu.onnx
   ```
4. 確認映像建置條件：磁碟可用空間 50 GB 以上（`df -h /var/lib/docker`），而且 `docker/cascade-intel/npu-debs/` 有三個 `.deb`（見上方）。這次 TTS 與 Whisper 的輸入檔都有變，新腳本會重建兩個映像，冷建約 30 分鐘以上；少了 `.deb` 時 whisper 不重建，會沿用舊映像並印警告。
5. 到 GitHub Actions 核准 `Production deploy (msi_cubi)`。腳本會先備份資料庫，再建映像、更新服務。
6. 部署後驗證：
   - `docker ps --filter name=socrates-ntnu --format '{{.Names}} | {{.Image}} | {{.Status}}'`：`app`、`cascade-tts`、`cascade-whisper`、`proxy`、`cloudflared` 都是 Up，後兩個語音服務 healthy。
   - `docker logs socrates-ntnu-app-1 2>&1 | grep -i -E "panic|voice orchestrator"` 沒有輸出（有 `invalid voice orchestrator configuration` 代表模型檔載入失敗，見下方）。
   - 後台「服務」頁的語音合成、語音辨識兩張卡是「正常」；學生端開一場即時語音對話，能說、能聽到回覆。
7. 確認新引擎正常後，才清掉不再使用的舊容器（compose 不會自動移除它們，會一直佔著記憶體）：`docker rm -f socrates-ntnu-cascade-1 socrates-ntnu-cascade-adapter-1`。

**失敗時**

- `voice-models` 失敗（下載失敗、SHA256 不符）：`docker logs socrates-ntnu-voice-models-1`，修好原因後重跑步驟 3，再重跑部署。上游檔案變了（雜湊不符）不要硬用，先確認新檔案再改 `docker/staging/fetch-voice-models.sh`。
- `app` 起不來或 `/ready` 不通：`docker logs socrates-ntnu-app-1`。模型檔缺或壞，重跑步驟 3 後 `docker compose $F --profile app --profile cascade --profile proxy --profile tunnel up -d --no-build`。
- 要回到舊版：root 用 `PROD_ALLOW_ROLLBACK=1 /usr/local/sbin/socrates-prod-deploy <舊 commit>`。migration 只往前（§4），回滾前先確認舊映像能跑新 schema；另外舊 commit 的 cascade 映像要靠現有 tag，沒有就得重建（30 分鐘以上）。

## 14. 瀏覽器測試堆疊（msi_cubi，空資料庫）

`docker/cascade-intel/browser-test/compose.yml` 疊在 §13 的兩個檔案之上，專案名稱 `socrates-intel-test`（獨立 volume 與網路）。平常沒有在跑。設定範本是 `browser-test/env.example`；AI key 不放檔案，堆疊起來後在「系統 AI」頁設定。

- `DEMO_MODE=true`：登入頁列出公開的示範帳號，所以**只能透過 `tailscale serve`（tailnet 內）提供，不可開 funnel，不可對公網開放**。
- 起動：`docker compose -p socrates-intel-test -f docker-compose.yml -f docker-compose.intel.yml -f docker/cascade-intel/browser-test/compose.yml --profile app --profile cascade up -d --no-build`。
- cascade 啟動時會先探測 app 的內部 LLM 端點，app 還沒起來它會乾淨退出並被 `restart: unless-stopped` 反覆重啟；app 起來後即穩定。
- `scripts/seed-demo.sh` 的第二段已跟不上目前資料表，第一段（教室、名單、題目）可用；活動改用 API 建（示範教師登入 → `POST /api/activities` → `/publish`）。

## 15. 恢復檢查

所有服務都設 `restart: unless-stopped`，主機開機後 Docker 會自己拉起來。重啟後確認：

- 正式：`docker compose $F --profile app --profile cascade --profile proxy --profile tunnel ps`，`db`、`app`、`proxy`、`cloudflared`、四個 cascade 容器都在，且 healthy。staging 用 `docker compose -f docker-compose.staging.yml ps`。
- `/health` 與 `/ready` 都回 200，`/ready` 的本文是 JSON `{"status":"ok"}`。`/health` 只表示程序存活；`/ready` 以 `SELECT 1` 檢查資料庫（最多等 3 秒），不通回 503 `database_unavailable`。migration 是否全部套用要另外用 `_sqlx_migrations` 確認，並看 `docker logs socrates-ntnu-app-1` 有沒有 WARN、ERROR。
- 數一次 `users`（§8）。
- 公開網址首頁回 200。不通時看 `docker logs socrates-ntnu-cloudflared-1`（tunnel 連線）與 `proxy` 的狀態。
- `app` 停著時，`socrates-ntnu-cascade-1` 會不斷重啟（它啟動時要探測 `http://app:3000/internal/cascade/v1/models`，連不到就結束）。這是正常現象，`app` 回來後會自己恢復。
- 如果 `app` 正常、`cascade-1` 仍重啟，先看 `docker logs socrates-ntnu-cascade-1`。`cascade` 要等 `cascade-tts` healthy 才會起來。
- staging 的 `staging-proxy` 掛在正式網路上，正式環境沒起來時它也起不來；正式恢復後再看一次 staging。

### 部署後的驗證

- 容器：`docker ps --filter name=socrates-ntnu --format '{{.Names}} | {{.Image}} | {{.Status}}'`，全部 Up，proxy 是 `vicanso/pingap:0.16.2` 且 healthy。
- 網路：`docker network inspect socrates-ntnu_edge -f '{{range .IPAM.Config}}{{.Subnet}} {{.IPRange}}{{end}}'` 應為 `172.29.250.0/24 172.29.250.128/25`；app 位址 `docker inspect -f '{{(index .NetworkSettings.Networks "socrates-ntnu_edge").IPAddress}}' socrates-ntnu-app-1` 應為 `172.29.250.10`；`docker exec socrates-ntnu-proxy-1 getent hosts app` 應回 `172.29.250.10`。
- 代理：`curl -s http://127.0.0.1:3080/proxy-health` 回 `ok`；`curl -s -o /dev/null -w '%{http_code}\n' http://127.0.0.1:3080/ready` 與 `https://se3socrateschat.ntnu.cc/ready` 都回 200。
- SSE：用自己的帳號開一場對話，回覆要逐段出現。
- 語音 WebSocket：開一場語音對話，確認連得上、能互動。
- 代理日誌沒有持續的連線錯誤：`docker logs --tail 30 socrates-ntnu-proxy-1`。

## 16. 未決事項

- 規格決策（S-09）：正式環境的部署方式，以及 migration 是否改為部署前單獨執行（目前是 `RUN_MIGRATIONS=true`，見 §8）。
- 維運負責人決定是否採用每日加密備份與還原演練（S-09.3 第 3 節）。
- 用真人帳號走一次完整語音對話（含打斷），確認 Kokoro 的聲音與延遲可接受；第一次經 Pingap 的語音 WebSocket 也要一併確認。
- 管理者改掉初始密碼（`must_change_password` 狀態待確認）。
