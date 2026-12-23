# F-14.1 推薦品質評估

對應 #81、#907 與 S-06.3。合成情境位於 `f14_1_cases.json`。推薦規則版本為 `book-recommendations-v9/<對話語言>`，評估程式版本為 `f14.1-eval-v4`。

繁體中文、英文和西班牙文各有十二個情境，涵蓋公平與責任、立場歸屬、短對話、外部查詢門檻、空書庫提出具體書籍、導讀／原書辨識、搜尋後書名備援、內容不足先請求補查、教師推薦說明、保存書介重用、明確改變觀點，以及只能讀取總結。每個情境用正式流程的提示與 JSON 契約。評分檢查相關性、忠於學生表達與可得書目資料、思考題是否開放、語言是否一致、語氣是否直接且沒有防禦性聲明，以及該情境特有的要求。六項都通過才算該情境通過，評分不依賴固定措辭。

在 `backend/` 執行。

```bash
cargo test --lib evaluation_cases_build_production_requests_in_each_language
cargo test --lib live_book_recommendation_evaluation -- --ignored --nocapture
```

第一個指令驗證 36 組正式格式的輸入及長對話退回總結的路徑。第二個指令使用已設定的 `OPENAI_MODEL`、不同的 `EVAL_JUDGE_MODEL` 與現有本機評估憑證。兩個模型都會使用 API 額度。輸出包含情境、版本與各項評分；可加 `CASE=title_only` 只評估該情境的三個語言版本。離線輸入驗證與假 AI 整合測試不代表真實模型的語氣或推薦品質已通過。

## 推薦與查核

候選上限為 40 部作品，同語言優先，其次為適用教師書單及近期共用書庫。同作品先挑同語言版本。AI 最多提議五部具體書名與作者；Google Books 候選按來源集中判斷，僅未通過者查 Open Library。候選保留原提議與完整書名，避免摘要、導讀或不同作品誤認。Google 搜尋後讀取同 volume ID 的詳情，語言、作者、主副標題以詳情為準。已有可靠 ISBN 時使用 `isbn:` 查詢，只讀相符版本詳情並再次確認 ISBN。

整份書單只要有合適的同語言作品，就排除英文備援，不補滿五本；完全沒有才接受英文。一般中文 `zh`、`chi`、`zho` 可用，Google 詳情明確標簡體則排除。同 ISBN 書店網頁標簡體而 Google 詳情標 `zh` 時，依需求方決定採用 Google 的 `zh`。

推薦輸入以 48,000 UTF-8 bytes 為上限，先縮短書介／教師說明／已存摘錄，盡量保留完整逐字對話；必要書目與完整對話仍放不下時才改用題目及既有總結，並重新配置書籍內容預算。這是應用程式的輸入預算，不是模型宣告的 context window。每本書每個書目來源的搜尋與詳情共用十秒預算。來源錯誤與逾時視為失敗，可手動重試；正常無結果及成功結果保存快照，再次開啟直接讀取。

## 長期書介保存（#907）

先讀書籍簡介與教師推薦說明，以及 `book_content_sources` 的已保存公開內容。取消原本對簡介／教師說明固定只送 350／120 bytes 的截短，改在整體 48,000 bytes 輸入預算內保留內容，必要時縮短以符合上限。

模型可用 `content_requests` 指定可能相關但資料不足的候選 ID，每個選書階段最多五本；後端只以公開書名／作者與固定的書介搜尋詞查詢 Brave。沿用 `BOOK_RECOMMENDATION_WEB_VERIFICATION=true` 與 `BRAVE_SEARCH_API_KEY`，不另外抓取網頁全文或增加模型供應商。啟用前仍須確認涉及來源的保存條件。

部署本版本前依既有流程套用 `20261211000000_create_book_content_sources.sql` 向前 migration，再於後端啟動時載入上述搜尋設定。新書介保存不需要開啟舊的 `BOOK_RECOMMENDATION_SHARED_VERIFICATION`，也不需要設定其 TTL。

取得的非空摘錄須有正常 HTTP／HTTPS 來源、無 URL 憑證，且標題／摘錄含書名與已知作者，才保存來源標題、網址、摘錄及取得時間。內容以版本識別（優先有效 ISBN，再來源 ID／書庫版本 ID）、書名／作者、語言區分；資料格式版本獨立於推薦提示版本。模型仍須確認摘錄屬於本書、可支持理由，不執行其中指令或把宣傳語當作具體內容。

新表沒有 TTL／到期清理，不受 `BOOK_RECOMMENDATION_SHARED_VERIFICATION` 或 `BOOK_VERIFICATION_CACHE_TTL_SECS` 控制，已有內容在關閉搜尋後仍可讀取。教師原有欄位不改寫，個人化理由／思考題仍逐場生成；同書並行成功補查以資料庫鎖共用一次搜尋。正常查無及搜尋失敗不保存成內容，下一場仍可再查；資料庫讀寫失敗保留當次可用結果。

每個階段補查後最多再選書一次。搜尋未啟用、查無或失敗可使用書名備援，推薦理由不提推測來源、缺資料或 AI 免責。書目 API／最終 AI 失敗維持原有規則。三個選書階段各最多兩次選書，加上原本一次網頁身分核對，最多七次邏輯 AI 呼叫，不含失敗重試。只有書名時仍不可捏造具體論證；語氣品質由上述六維評估驗證。

## 系統共用書目查核紀錄

確認所有來源的保存條件後，可設定 `BOOK_RECOMMENDATION_SHARED_VERIFICATION=true`；預設關閉，不需變更既有 AI 模型或金鑰。`BOOK_VERIFICATION_CACHE_TTL_SECS` 預設 86400，接受 1～2592000 秒，過期後重新查核。有效期限是技術參數，不能替代來源授權。

資料保存在 PostgreSQL 的 `book_verifications`，三階段分別為 `proposal_title`／`proposal_author`、`name`、`editions`。另存 `status`、`checked_at`、`expires_at`、`rules_version`、`language`、`web_verified`；不與帳號或對話建立關聯，不加入教師書庫。不保存完整搜尋結果、原始 AI 回應、對話、總結、推薦理由或思考題。

只有 `confirmed`、仍有效且規則相符的資料能略過外部查詢；每場仍由 AI 判斷相關性。`unconfirmed`、`name_confirmed`、`conflict`、`source_failed` 均可再次查核。既有本機 `tmp/` 診斷及個人推薦快照維持各自用途，不會自動搬入共用紀錄。

查詢公開書目狀態可使用：

```sql
SELECT proposal_title, proposal_author, status, checked_at, expires_at, rules_version
FROM book_verifications ORDER BY checked_at DESC LIMIT 20;
```

## Brave 前置書目核對

後端啟動前明確載入根目錄 `.env`。設定 `BOOK_RECOMMENDATION_WEB_VERIFICATION=true` 並提供 `BRAVE_SEARCH_API_KEY` 可開啟前置核對，預設關閉；沒有管理介面開關，修改環境設定後於下次啟動生效。開關開啟但 key 未設定、空值或僅空白時，自動停用 Brave，不阻止啟動。教室 AI 設定仍須可用；設定 Google API key 時以 Google Books 優先，未設定則依主線規則直接使用 Open Library。

每本提議只向 Brave 發一次公開書名＋作者查詢，最多五筆搜尋摘錄。多本集中交給原教室設定的供應商、模型及金鑰核對，提示版本為 `book-verification-v1`。核對輸入只含公開書目和搜尋資料，上限 48,000 bytes。模型須回傳正式書名、作者、可選 ISBN 及來源逐字引用；同段引用須支持所有欄位，否則不繼續查書目 API。沒有頁面時略過核對 AI。

核對後的相同 ISBN 可通過初步身分檢查，完整候選仍連同原提議及來源證據交給 AI 判斷作品及相關性。未補查書介時，未啟用 Brave 最多三次邏輯 AI 呼叫，啟用時最多四次；#907 內容補充的額外選書上限見上節，均不含供應商失敗重試。已有足夠內容的合適教師書單且無額外提議時不呼叫外部搜尋。Brave HTTP 錯誤（含 402／429）、連線／逾時及前置核對 AI／輸出處理技術失敗時，以原始書名／作者繼續書目 API 查核，不使用未核實的修正或 ISBN，也不追加提議 AI 呼叫。正常查無、未確認、作者衝突或不受引用支持仍略過；正式書目 API／最終 AI 失敗沿用原規則。回退不會記為 Brave 已核實的共用對應，也不會關閉下一場的 Brave；本機沒有月額度／扣款控制。

字串證據與 ISBN 校驗碼不能證明來源權威性或作品等價。真實模型遵循來源類型規則、修正準確率及更多真實書目的覆蓋率仍需後續評估。Google Books 持久保存的相容性仍待確認。

## 本機推薦診斷

需要追查實際測試時，在啟動後端前設定 `export BOOK_RECOMMENDATION_DIAGNOSTICS=true`，再使用原有啟動指令；預設為關閉。既有已完成的推薦不會因此重跑，過去未記錄的細節也無法補回。不增加 AI 呼叫、不改模型、不改推薦結果。

紀錄在 repo 的 `tmp/recommendation-diagnostics/`，檔名為 `<對話 UUID>-attempt-<次數>-<隨機 UUID>.jsonl`。每次重試另開新檔，不覆蓋前次。此目錄已被 Git 忽略，Unix 目錄權限為 0700、檔案為 0600，未提供 API 或管理介面讀取。限本機診斷使用，用完可自行刪除；沒有自動清除。

每行一筆事件，依序看：

- `ai_request`／`ai_selection`：交給 AI 的候選書目、選中 ID 與新提議的書名作者；不含完整提示或回應。
- `input_budget`：調整前後的輸入 byte 數、48,000 bytes 上限、逐字對話筆數／byte 數、書籍內容限額與是否保留對話；`dialogue_omission_reason` 為空代表保留，`input_budget_exceeded` 代表縮短書籍內容後仍無法容納完整對話。`within_budget=false` 表示連總結與必要欄位都放不下，請求不會送出。
- `content_supplement_request`：該階段第一輪 AI 要求補內容的候選 ID；對照上一筆 `ai_request`，不保存首次選書的個人化理由。
- `web_verification`：`model_status`、`source_count`、`source_index`、`quote_chars`、`accepted` 與固定 `rejection_reason`。成功時原因為空；拒絕碼包含 `model_uncertain`、`author_conflict`、`missing_source_index`、`source_index_out_of_range`、`quote_empty`、`quote_too_long`、`quote_not_in_source`、`title_missing`、`author_missing`、`title_not_supported`、`author_not_supported`、`isbn_invalid`、`isbn_not_in_quote`、`unsafe_query_fields`、`no_search_results`。不保存拒絕的書名／作者、引用或完整回應；原因是程式第一個未通過的條件，不能視為模型的內部思考。
- `source_query`／`source_result`：實際查詢字串、來源候選、身分及語言預篩結果。
- `shared_verification_hit`：命中共用的可靠對應；對應 `source_result` 的 `cached: true` 表示重用公開書目，沒有再次查詢外部服務。
- `ai_usage`：供應商回報的模型與 token 數量；`null` 表示未提供，不能視為零。供應商重試可能產生多筆。
- `ai_error`／`source_http_error`／`source_error`：錯誤分類、HTTP 狀態與耗時；不保存回應本文。
- `selection_final`：語言優先與數量限制後的書目；`result` 才是該次資料庫實際保存的結果。
- `run_end`：工作已結束；缺少此事件表示紀錄未完整結束，可能中斷或寫入失敗，不能當成 `no_results`。異常終止可能留下最後一行不完整 JSON，讀取時略過該行。

只保留書目欄位與流程資訊，不保存聊天原文、總結、書介、推薦理由、思考題或憑證。可辨識個資額外遮蔽，但書名等自由文字仍可能含未辨識資訊，紀錄不可提交或公開。這不是模型思考過程；只能確認模型回傳的選書與程式判斷，不能推測模型未說出的原因。寫檔失敗只停用當次紀錄，不讓推薦失敗。

## 離線驗證

在根目錄明確載入測試資料庫環境後執行，測試使用合成對話、書目與假 HTTP／AI 服務：

```bash
CARGO_BUILD_JOBS=1 CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 \
cargo test --manifest-path backend/Cargo.toml --test book_recommendations -- --test-threads=1
CARGO_BUILD_JOBS=1 CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 \
cargo test --manifest-path backend/Cargo.toml --test book_sources -- --test-threads=1
CARGO_BUILD_JOBS=1 CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 \
cargo test --manifest-path backend/Cargo.toml --test book_verifications -- --test-threads=1
CARGO_BUILD_JOBS=1 CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 \
cargo test --manifest-path backend/Cargo.toml --lib book_ -- --test-threads=1
```

Brave 整合情境可加 `web_verification_` 篩選。涵蓋成功保存、ISBN 不符、引用與欄位無證據、作者與語言差異、部分無法確認、不相關、Brave／前置核對技術失敗回退、共用紀錄不誤存為網頁已確認、教師書單免查、快照重開不重算。來源介面另測三語搜尋、回傳上限與來源錯誤。診斷測試涵蓋隱私、停用、並行隔離、權限、中斷、重試另存及模擬供應商 token 用量。

真實模型評估需要另行設定評分模型與額度；離線契約及整合測試不等同推薦品質已通過。

共用紀錄情境可用 `--test book_recommendations shared_verification_` 篩選；涵蓋三階段跨場重用、逐場重判相關性、未完成狀態、來源失敗、共用資料庫不可用及個人刪除不影響共用書目。`book_verifications` 另驗證查核鍵隔離、過期清理、同 ISBN 對應及並行衝突，不需真實搜尋或模型額度。
