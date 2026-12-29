# 被糾正過的寫法檢查

審查、事後修正或需求方糾正過的寫法，由 `lint.mjs` 在 CI 擋下（只用 Node 內建模組，幾秒內跑完）。CI 的 `Pattern lint` 對每個 PR 都執行，並納入 `CI Gate`。

```bash
node scripts/pattern-lint/lint.mjs                      # 檢查
node scripts/pattern-lint/lint.mjs --update-baseline    # 修掉既有違規後，把它從基準檔移除
node --test scripts/pattern-lint/lint.test.mjs          # 規則本身的測試
```

## 規則

規則、來源與「該怎麼寫」都在 `rules.mjs`，違規時會印出來。這裡只列範圍：

| 範圍 | 規則 |
| --- | --- |
| 後端 SQL 與資料庫寫入 | `user-row-lock`、`nullable-user-column`、`audit-insert`、`ignored-db-result`、`migration-version` |
| 後端 API 輸入 | `raw-url-after-parse`、`query-datetime`、`optional-json-body` |
| 後端測試輸出 | `secret-in-assert` |
| GitHub Actions | `alert-on-failure-only`、`node20-action`、`workflow-docker-socket`、`workflow-floating-image` |
| Dockerfile | `image-root-user`、`image-copy-mode` |
| 部署設定（compose、環境變數檔） | `healthcheck-command`、`public-bind`、`proxy-subnet`、`rate-limit-floor`、`speech-key-host` |
| 測試與掃描的端點清單 | `endpoint-list` |
| 整個 repo | `conflict-marker`、`why-not-comment` |

其他被糾正過的寫法放在原本就檢查該語法的工具裡：

| 工具 | 規則 |
| --- | --- |
| `frontend/scripts/frontend-lint/corrected.mjs`（`npm run lint`） | `button-type`、`native-file-input`、`no-inner-html`、`screenshot-helper`、`copied-after-write`、`greek-decoration` |
| `frontend/scripts/design-lint.ts`（`npm run lint`） | `raw-color` 也檢查 GLSL 的顏色字面值 |
| `backend/clippy.toml`（`cargo clippy`） | 自行安裝全域 tracing subscriber |
| [`scripts/test-flake-lint`](../test-flake-lint/README.md) | `short-poll` |

`why-not-comment` 只認得「刻意不」「故意不」「為什麼不」「為何不」「之所以不」這幾種明白的寫法；「所以不」「不需要」多半在描述行為，由審查判斷。

## 例外與基準檔

確定某一行不適用時，在該行尾端或上一行加註解，理由必填，而且只對指定的規則有效：

```rust
// pattern-ok(user-row-lock): 接著會刪除帳號
"SELECT id FROM users WHERE id = $1 FOR UPDATE",
```

`baseline.txt` 是既有違規（`檔案<TAB>規則<TAB>該行內容`）。新的違規一律失敗；修掉既有的之後，CI 會要求執行 `--update-baseline` 移除，所以只會越來越少。

## 新增規則

1. 在 `rules.mjs` 加一條：`from` 寫糾正它的 PR，`why` 寫原因與正確寫法，`check` 回傳違規的位置。
2. 在 `lint.test.mjs` 的 `CASES` 放糾正前與糾正後的寫法；少了測試會失敗。
3. 對整個 repo 執行一次。誤報多就把條件收窄；既有違規在同一個 PR 修掉。

只能靠執行結果或判斷才看得出來的錯誤（狀態順序、畫面對齊、用詞）寫成測試或留給審查，不要硬寫成規則。
