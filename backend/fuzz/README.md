# 後端 fuzzing

用 [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz)（libFuzzer）對後端處理外部輸入的地方送變異過的輸入，找 panic 與 5xx。

| target | 範圍 | 判定失敗的條件 |
| --- | --- | --- |
| `http_json_body` | 教室、題目、活動、書目的建立與更新，名單匯入、個人資料 | 回 5xx 或 panic |
| `http_path_query` | 所有 GET 端點的路徑與 query（語音 WebSocket 除外） | 回 5xx 或 panic |
| `http_auth` | 密碼登入、Google 登入與 callback、session cookie、`Accept-Language` | 回 5xx 或 panic |
| `csv_import` | 學生名單與書目的 CSV、電子郵件 | panic 或正規化結果不合規則 |
| `book_data` | 書目欄位與 ISBN 驗證 | panic 或正規化兩次結果不同 |
| `query_params` | 分頁大小、游標、搜尋字串跳脫 | panic 或跳脫後無法還原 |

`http_*` 使用真正的 router 與 PostgreSQL，因為空字元這類錯誤要到資料庫才會發生；Google 身分、AI 與外部書目來源是假的，不連外。

## 執行

```bash
cargo install cargo-fuzz --version 0.13.2 --locked
export DATABASE_URL=postgres://socrates:socrates@localhost:5432/socrates
backend/fuzz/run.sh                     # 每個 target 60 秒
backend/fuzz/run.sh 300 http_json_body  # 指定秒數與 target
```

- 會刪除並重建資料庫 `socrates_fuzz_<target>`，只能指向拋棄式的 PostgreSQL。
- 用 stable 工具鏈，不開 AddressSanitizer（它需要 nightly）。
- 遇到 crash 會繼續跑，最後列在 `artifacts/findings.md`，輸入檔在 `artifacts/<target>/`。
- CI 每晚對 `main` 執行一次（`.github/workflows/fuzz.yml`），也可手動觸發，不擋合併；crash 輸入在該次執行的 artifact `fuzz-crashes`。

重現單一輸入（在 `backend/` 執行）：

```bash
cargo fuzz run --sanitizer none http_path_query fuzz/artifacts/http_path_query/crash-<hash>
```

修好後把該輸入放進 `seeds/<target>/`，之後每次都會重跑。種子是純文字，格式寫在各 target 檔案開頭；只放合成資料。
