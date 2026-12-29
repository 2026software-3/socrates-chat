# F-14.1 推薦品質評估

對應 #81、#907 與 S-06.3。合成情境位於 `f14_1_cases.json`。推薦規則版本為 `book-recommendations-v41/<對話語言>`，評估程式版本為 `f14.1-eval-v8`。

v41 檢查同一提名多版本合併評選、譯名與原名查詢順序、英文完整作者與書名變體，以及外部知識庫補書所需的文字與向量條件。

v40 保留相關英文原著，檢查已知同作譯本。驗證倒置的作者縮寫、重複副標題與獨立提名時空書庫略過初選。

v39 多本且有內容證據時，至少一則先介紹書中觀點。當書庫已進行向量初篩，外部向量分數須高於當次前十部中排序第五的對話與總結相似度合計；書庫十部以內沿用正相似度。外部向量準備與書庫初篩平行。

v38 以相同電車題目、教師書單及五種立場檢查提名、書單、理由及思考題。另固定三個 Google 版本 ID 和每筆延遲，比較詳情階段排程及順序，分開記錄真實端到端時間。外部向量試行每場最多補建四筆，對話與總結相似度合計前三筆為提示，空位內最多增一部通過知識庫再查核的書。區分 external_embedding_candidate 與 external_knowledge_hit，分開記錄 discussion、external 向量 token。

v37 已有入選作品且 Google 可用時，Open Library 整批補查暫定最多 3 秒。檢查 google_review_deferred 事件與 external_selection 次數，確認首批未達門檻且不需先核對其他版本時，可以合併評選。另檢查書介的 HTML 段落與字元實體轉為純文字。

v36 沿用 v35 門檻，暫以兩部不同且符合對話語言的 Google 入選作品為停止額外查詢的門檻。三部以上提名先評選首輪 Google 結果，未達門檻才追加變體。驗證標點變體去重、不同作者與缺漏作者的預篩、短書名找回，以及額度耗盡與逾時時的 Open Library 備援，並檢查推薦理由和思考題有無自行翻譯書名。

繁體中文、英文和西班牙文各有十五個情境，涵蓋公平與責任、立場歸屬、簡短同意與明確反對假設、短對話、外部查詢門檻、空書庫提出具體書籍、導讀／原書辨識、搜尋後書名備援、內容不足先請求補查、已有具體書介時略過補查、教師推薦說明、保存書介重用、明確改變觀點，以及完整長對話。每個情境用正式流程的提示與 JSON 契約。評分檢查相關性、忠於學生表達與可得書目資料、思考題是否開放、語言是否一致、語氣是否直接且沒有防禦性聲明，以及該情境特有的要求。六項都通過才算該情境通過，評分不依賴固定措辭。

在 `backend/` 執行。

```bash
cargo test --lib evaluation_cases_build_production_requests_in_each_language
cargo test --lib live_book_recommendation_evaluation -- --ignored --nocapture
```

第一個指令驗證 45 組正式格式的輸入及長對話完整保留的路徑。第二個指令使用已設定的 `OPENAI_MODEL`、不同的 `EVAL_JUDGE_MODEL` 與現有本機評估憑證。兩個模型都會使用 API 額度。輸出包含情境、版本與各項評分；可加 `CASE=title_only` 只評估該情境的三個語言版本。離線輸入驗證與假 AI 整合測試不代表真實模型的語氣或推薦品質已通過。

v34 沿用提名欄位，正式譯名優先，未知則保留英文。檢查書庫已知版本、已查核譯名對應的重用及譯名未命中時的原名回查，分別觀察書目搜尋與單本詳情次數。

## v32 小型耗時比較

使用 personalization/cases.tsv 第 6 與第 20 筆合成對話，固定系統模型 gpt-6-luna、parallel、唯讀測試書庫，v31 和 v32 各跑一次。比較的是生成流程，不含寫入快照及前端輪詢。沒有發生來源請求錯誤。v32 向量初篩與提名重疊時間分別約 1.52 和 0.51 秒。

|情境|規則|秒|提名|入選|LLM tokens|向量 tokens|Google Books|Brave|Open Library|
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
|電車難題|v31|31.06|3|4|15843|262|11|2|1|
|電車難題|v32|26.18|3|1|11315|262|24|1|0|
|說謊是否永遠不對|v31|32.71|5|2|16236|297|27|4|3|
|說謊是否永遠不對|v32|19.07|3|2|13284|297|15|3|1|

四場各有五次選書相關 LLM 呼叫。第二題保留相同兩部作品，第一題新版書庫僅選出一部，外部通過的兩部只有英文版，依語言規則排除。樣本小，查核路徑與入選數不同，不能推論固定加速幅度、品質相同或 Google Books 用量下降。

## v31 個人化選書

採用[個人化實驗](personalization/README.md)的 B 組提示，涵蓋書庫、外部提名和外部評選。檢查同題不同論點是否能得到貼合的作品，同時保留短對話不臆測立場、同一本書可適用不同學生的規則。實驗 C 的加權檢索未採用。

## 外部書籍實驗（#907）

僅在隔離的合成資料環境執行。固定模型、對話、書庫與已存書介，停用共用身分快取，啟用 Google Books 與 Brave。兩個設定啟動時讀取，每輪只改其中一項，啟用本機診斷比對。v13 預設改用 Google 優先。重現 v12 的 A 組須明確指定 brave_first。

| 組別 | BOOK_RECOMMENDATION_PROPOSALS | 提議方式 |
| --- | --- | --- |
| A | conditional | 共用書庫無法涵蓋主要問題時才提議 |
| B | active | 同一次選書呼叫主動提議其他作品 |
| C | independent | 另一次呼叫只看對話情境，不看書庫 |
| D | perspectives | 獨立提議支持、挑戰或延伸學生想法的作品，不強制分配 |
| E | parallel（預設） | 書庫初選和獨立提名平行執行，提名完成即查核 |

B–E 自 v32 起目標二至五本，證據不足可少提或不提。C、D、E 最多增加一次模型呼叫。教師書目已滿仍核對外部候選。v14 各批使用同一相關性量尺，門檻 60，後端依教師、共用、外部分別加 5、2、0 分再取前五。

| 組別 | BOOK_RECOMMENDATION_LOOKUP | 身分查核 |
| --- | --- | --- |
| A | brave_first | 沿用 Brave 前置核對，再以已核實 ISBN 或書名作者查詢 |
| B | fallback | Brave 無法核實且無作者衝突時，只用原始安全提議查書目 |
| C | google_first（預設） | 先查原提議，Google 有身分與語言合適的版本就略過 Brave 身分查核，否則補查 |
| D | cross_check | 以原提議取得 Google 詳情，獨立用 Brave 證據比對同批候選 |

未設定 Brave 時只走書目 API；沒有 Google key 時使用 Open Library。fallback 和 cross_check 不讀寫共用身分紀錄。另有書介補查，統計時與身分查核分開。請比較同一批提議通過的作品、誤收／誤拒、對話相關性、最終入選、API 次數、tokens 和等待時間。必須併記兩個模式、技術回退和快取狀態。

## v12 文字查核

以合成資料測試《人類理解論》的繁簡、異體及全套註記，以及《自由意志》的作者姓名縮寫。主要來源查無合格候選時，改查其他已驗證的書名作者組合與主書名變體。記錄每次書目查詢的 `source_query.variant`（從 0 起算）。`source_result.identity_review` 標示需批次核對的姓名差異。選書使用既有外部批次並保留完整來源書名與作者。比較時分別統計書目請求、模型請求和每次 `ai_usage`；缺少用量的失敗請求列為未知。

## 推薦與查核

管理員先在系統 AI 設定新增具備所需權限的 OpenAI 金鑰。後端與補建指令均需載入目標 `DATABASE_URL` 與既有的 `TEACHER_KEY_ENCRYPTION_KEYS`。書籍向量、對話查詢向量及書介整理使用系統 OpenAI 金鑰及系統用量統計。新金鑰於下次呼叫時生效，模型設定變更後重啟後端。

設定 `BOOK_EMBEDDING_MODEL` 後，超過十部作品即從全書庫依語言與相似度取十部，再補最多五部教師書單作品。教師新增或編輯後自動更新，也可執行 `cargo run --example index_book_embeddings` 預建索引。未設定或向量檢索失敗時按原排序提供候選，受輸入預算限制，同語言優先，其次為適用教師書單及近期共用書庫。同作品先挑同語言版本。AI 最多提議五部具體書名與作者；Google Books 候選按來源集中判斷，僅未通過者查 Open Library。候選保留原提議與完整書名，避免摘要、導讀或不同作品誤認。Google 搜尋後讀取同 volume ID 的詳情，語言、作者、主副標題以詳情為準。已有可靠 ISBN 時使用 `isbn:` 查詢，只讀相符版本詳情並再次確認 ISBN。

v33 繁中與西文對話可同時選入英文作品。同語言暫加 6 分，同作品優先保留對話語言版本。英文對話只選英文。一般中文 `zh`、`chi`、`zho` 可用，Google 詳情明確標簡體則排除。同 ISBN 書店網頁標簡體而 Google 詳情標 `zh` 時，依需求方決定採用 Google 的 `zh`。

推薦輸入完整保留雙方逐則對話，其餘欄位共用 48,000 UTF-8 bytes，必要時縮短書介、教師說明與已存摘錄。模型本身的上下文限制仍適用。每本書每個書目來源的搜尋與詳情共用十秒預算。來源錯誤與逾時視為失敗，可手動重試；正常無結果及成功結果保存快照，再次開啟直接讀取。

## 外部書籍知識庫（#907）

使用獨立的合成資料庫做冷啟動比較。停用限時查核後，已確認的外部版本仍可重用。比較不同查核順序時每組使用相同初始書目，記錄知識庫命中次數。切勿清除正在使用的資料庫。核實版本可以重用，個人化推薦仍須重新生成。書介補充單獨計數。

## 長期書介保存（#907）

先讀書籍簡介與教師推薦說明，以及 `book_content_sources` 的已保存公開內容。取消原本對簡介／教師說明固定只送 350／120 bytes 的截短，改在逐則對話以外的 48,000 bytes 輸入預算內保留內容，必要時縮短以符合上限。

模型可用 `content_requests` 指定入選但資料不足的候選 ID，合併排名後只補查最終入選的作品，每場最多五本；後端只以公開書名／作者與固定的書介搜尋詞查詢 Brave。沿用 `BOOK_RECOMMENDATION_WEB_VERIFICATION=true` 與 `BRAVE_SEARCH_API_KEY`，不另外抓取網頁全文或增加模型供應商。啟用前仍須確認涉及來源的保存條件。

部署本版本前依既有流程套用 `20261211000000_create_book_content_sources.sql` 向前 migration，再於後端啟動時載入上述搜尋設定。新書介保存不需要開啟舊的 `BOOK_RECOMMENDATION_SHARED_VERIFICATION`，也不需要設定其 TTL。

取得的非空摘錄須有正常 HTTP／HTTPS 來源、無 URL 憑證，且標題／摘錄含書名與已知作者，才保存來源標題、網址、摘錄及取得時間。內容以版本識別（優先有效 ISBN，再來源 ID／書庫版本 ID）、書名／作者、語言區分；資料格式版本獨立於推薦提示版本。模型仍須確認摘錄屬於本書、可支持理由，不執行其中指令或把宣傳語當作具體內容。

新表沒有 TTL／到期清理，不受 `BOOK_RECOMMENDATION_SHARED_VERIFICATION` 或 `BOOK_VERIFICATION_CACHE_TTL_SECS` 控制，已有內容在關閉搜尋後仍可讀取。教師原有欄位不改寫，個人化理由／思考題仍逐場生成；同書並行成功補查以資料庫鎖共用一次搜尋。正常查無及搜尋失敗不保存成內容，下一場仍可再查；資料庫讀寫失敗保留當次可用結果。

補查在排序完成後進行，不再重選。搜尋未啟用、查無或失敗可使用書名備援，推薦理由不提推測來源、缺資料或 AI 免責。書目 API／最終 AI 失敗維持原有規則。預設平行提名，最多一次獨立提名、一次書庫選書、兩批 Google、一次 Open Library、一次網頁身分核對與一次最終撰寫，不含技術失敗重試。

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

每本提議只向 Brave 發一次公開書名＋作者查詢，最多五筆搜尋摘錄。多本集中交給原教室設定的供應商、模型及金鑰核對，提示版本為 `book-verification-v4`。核對輸入只含公開書目和搜尋資料，上限 48,000 bytes。模型回傳來源索引、正式書名、作者和可選 ISBN。後端直接核對同筆標題與摘錄，不要求模型複製引文。缺乏證據的 ISBN 必須移除，書名與作者仍須獨立核實。沒有頁面時略過核對 AI。

已核實 ISBN 與書目詳情相符時，API 缺作者可取該筆網頁核實的作者。完整候選仍連同原提議及來源證據交給 AI 判斷作品及相關性。含最終撰寫，預設平行提名未啟用 Brave 最多六次邏輯 AI 呼叫，啟用時最多七次，均不含供應商失敗重試。已有足夠內容的合適教師書單且無額外提議時不呼叫外部搜尋。Brave HTTP 錯誤（含 402／429）、連線／逾時及前置核對 AI／輸出處理技術失敗時，以原始書名／作者繼續書目 API 查核，不使用未核實的修正或 ISBN，也不追加提議 AI 呼叫。正常查無、未確認、作者衝突或來源不支持仍略過；正式書目 API／最終 AI 失敗沿用原規則。回退不會記為 Brave 已核實的共用對應，也不會關閉下一場的 Brave；本機沒有月額度／扣款控制。

字串證據與 ISBN 校驗碼不能證明來源權威性或作品等價。真實模型遵循來源類型規則、修正準確率及更多真實書目的覆蓋率仍需後續評估。Google Books 持久保存的相容性仍待確認。

## 本機推薦診斷

v30 比較 `BOOK_RECOMMENDATION_PROPOSALS=active` 與 `parallel`。以 run_end 的 elapsed_ms 計算時間，並列總 token、提名、入選、Google 搜尋與詳情次數、Brave 次數及 `google_author_skipped`。平行分支的 catalog_selection、independent_nomination 和 external_lookup 會重疊，不能直接加總。用量依每次回應記錄，並行時不要以請求發出順序配對回應。

v29 以 `translation_lookup` 確認是否補提名，`teacher_translation` 確認是否已有可加分的譯本。兩者分開統計。用同題不同立場的合成對話比較推薦，逐項核對理由是否抓住學生的論點、是否誤歸蘇格拉底的舉例、是否保留書介的限定條件、追問是否延續該學生的判斷。跨語言與調整排名後仍須保持每本書與證據的關聯。長書介採段前後的輸入測試涵蓋繁中、英文和西文。

v28 評選時，外部書介達 1,000 bytes 且能分成多段時，約每 320 bytes 在句末或換行分段，編號須符合既有輸入預算。以 `passage_input`、`writing_passages` 及 writing 階段的 `candidate_size` 驗證。比較前後用量時，應另列背景補建成本、可用整理版數量、提名與入選差異，不能把跨場差異全歸因於段落選取。

v27 用 `google_usage_by_proposal.detail_requests` 對照提議順序和 `provider_request.proposal_index`，用 `candidate_size` 與 `external_digests` 比較首次及重複評選的書介用量。背景整理的 token 需另看 `book_digest`。啟用整理後可在 backend 執行 `cargo run --locked --example index_book_embeddings` 補建，會使用系統金鑰額度。

v26 的 `candidate_rejected` 可用同一批 `ai_request` 的候選 ID 對照。每批 ID 從零起算。只在開啟診斷時要求模型一起分類，可能增加少量輸出 token。分類不改動選書。未收到可用分類時，已確認身分只標 `not_selected`，其餘標 `identity_unconfirmed`。模型未看到的候選需查 `source_result` 的語言與身分預篩旗標。可用以下指令檢視。

```bash
jq -c 'select(.event == "candidate_rejected") | .data' <run.jsonl
```

v25 會以 `open_library_skipped` 記錄因 Google 候選已確認身分但未入選而略過備援的提議索引。

v24 起可用下列指令只看時間與服務狀態。將檔名換成該場的 JSONL。

```bash
jq -r 'select(.event == "stage" or .event == "provider_request" or .event == "run_end") | [.elapsed_ms, .event, (.data.name // .data.provider), .data.operation, .data.outcome, .data.duration_ms] | @tsv' <run.jsonl
```

第一欄是事件完成時距開始的毫秒數，最後一欄是該項耗時。以 `run_end` 的第一欄看整場耗時。`external_lookup` 包含書目查詢、網頁核對及外部評選，不能與子項目加總。同一批平行查詢的耗時也可能重疊。金鑰輪替的每次外部請求分開記錄，取消的請求會標示 `cancelled`。計時不能推算實際計費。

需要追查實際測試時，在啟動後端前設定 `export BOOK_RECOMMENDATION_DIAGNOSTICS=true`，再使用原有啟動指令；預設為關閉。既有已完成的推薦不會因此重跑，過去未記錄的細節也無法補回。不增加 AI 呼叫、不改模型、不改推薦結果。

紀錄在 repo 的 `tmp/recommendation-diagnostics/`，檔名為 `<對話 UUID>-attempt-<次數>-<隨機 UUID>.jsonl`。每次重試另開新檔，不覆蓋前次。此目錄已被 Git 忽略，Unix 目錄權限為 0700、檔案為 0600，未提供 API 或管理介面讀取。限本機診斷使用，用完可自行刪除；沒有自動清除。

每行一筆事件，依序看：

- `ai_request`／`ai_selection`：交給 AI 的候選書目、選中 ID 與新提議的書名作者；不含完整提示或回應。
- `input_budget` 記錄調整前後的 byte 數、48,000 bytes 加逐則對話序列化長度的上限、對話筆數及書籍內容預算。必要欄位仍超限時不送出請求。
- `embedding_usage` 按請求記錄用途、模型、分段數與 tokens。`embedding_selection` 記錄初篩前後數量。
- `content_supplement_request`：該階段第一輪 AI 要求補內容的候選 ID；對照上一筆 `ai_request`，不保存首次選書的個人化理由。
- `external_modes` 記錄提書與查核策略；`google_precheck_result` 記錄候選數與是否跳過網頁核對；`original_name_retry` 記錄原始書目備援。
- `unsafe_query` 僅含 `field`（title 或 author）和 `reason`（empty、too_long、control、url、at_sign、brackets、slash、pii），不可記錄欄位文字。
- `web_verification` 另含 `isbn_discard_reason`（isbn_invalid、isbn_not_in_source 或空），捨棄 ISBN 時不得把該號碼送到書目 API。
- `web_verification`：`model_status`、`source_count`、`source_index`、`accepted` 與固定 `rejection_reason`。成功時原因為空；拒絕碼包含 `model_uncertain`、`author_conflict`、`missing_source_index`、`source_index_out_of_range`、`title_missing`、`author_missing`、`title_not_supported`、`author_not_supported`、`unsafe_query_fields`、`no_search_results`。不保存拒絕的書名／作者、摘錄或完整回應；原因是程式第一個未通過的條件，不能視為模型的內部思考。
- `source_query`／`source_result`：實際查詢字串、來源候選、身分及語言預篩結果。
- `external_knowledge_hit` 記錄先於限時查核及外部搜尋的永久書目命中。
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
cargo test --manifest-path backend/Cargo.toml --test g0 book_recommendations -- --test-threads=1
CARGO_BUILD_JOBS=1 CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 \
cargo test --manifest-path backend/Cargo.toml --test g5 book_sources -- --test-threads=1
CARGO_BUILD_JOBS=1 CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 \
cargo test --manifest-path backend/Cargo.toml --test g1 book_verifications -- --test-threads=1
CARGO_BUILD_JOBS=1 CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 \
cargo test --manifest-path backend/Cargo.toml --lib books::recommendations -- --test-threads=1
```

Brave 整合情境可加 `web_verification_` 篩選。涵蓋成功保存、ISBN 不符、同筆來源欄位核對與缺作者補值、作者與語言差異、部分無法確認、不相關、Brave／前置核對技術失敗回退、共用紀錄不誤存為網頁已確認、教師書單免查、快照重開不重算。來源介面另測三語搜尋、回傳上限與來源錯誤。診斷測試涵蓋隱私、停用、並行隔離、權限、中斷、重試另存及模擬供應商 token 用量。

真實模型評估需要另行設定評分模型與額度；離線契約及整合測試不等同推薦品質已通過。

共用紀錄情境可用 `--test g0 book_recommendations::shared_verification_` 篩選；涵蓋三階段跨場重用、逐場重判相關性、未完成狀態、來源失敗、共用資料庫不可用及個人刪除不影響共用書目。`book_verifications` 另驗證查核鍵隔離、過期清理、同 ISBN 對應及並行衝突，不需真實搜尋或模型額度。

### v13 備援與品質實驗

以合成書目模擬 402 CREDIT_EXHAUSTED、402 USAGE_LIMIT_EXCEEDED、429 QUOTA_LIMITED，檢查第二把金鑰只送相同的公開查詢一次。再測短時限流、無效金鑰及一般錯誤不輪替。OpenAI 備援另計費，比較 Brave 組時留空 BOOK_OPENAI_WEB_SEARCH_MODEL 及 BOOK_OPENAI_WEB_SEARCH_API_KEY。開啟時分開記錄模型用量與回應內的 web_search_call 數量。

對話比較需固定候選池，交換蘇格拉底提出選項的次序，保留相同的學生短答，再加入學生明確陳述理由的對照組。比較能否解析指涉、避免誤歸屬及首選相關性。來源加分僅在離線評估中試算，分開記錄提名數、通過書目查核數與學生實際看到的書。不得用提名次數代替品質。


## 預先整理書介（v16）

設定 `BOOK_DIGEST_MODEL` 後，新增或修改書籍會在背景執行 `book-digest-v1`。請選擇支援 Responses 結構化輸出的模型。原有 `cargo run --locked --example index_book_embeddings` 指令需要向量設定，會在建立向量後一併補齊書介。重跑略過相同輸入、提示版本及模型。若服務中途停止或整理失敗，可重跑指令。輸出 `digests_updated` 為新寫入筆數，`book_digest` 日誌逐次記錄模型與 tokens，不記錄簡介內容。選書診斷 `book_digests.used` 記錄實際套用整理版的數量。


## 先選書再撰寫（v17）

選書輸出只含候選 ID、相關性分數、額外確認身分的 ID、書目提議與補查需求。核實但未入選的外部書目也保存。書目、網頁及書介查詢每批最多同時處理三部作品。模型僅為最終入選作品撰寫理由與思考題，評估使用這次撰寫的結果。比較延遲與 token 時，請計入 writing 階段及每次補查，另記錄知識庫命中狀態。獨立提議模式最多再增加一次選書呼叫。

## 重選和書目查詢（v18）

初選同時提供搜尋未補到內容時可用的結果。檢查已載入的摘錄是否標記 saved_content，未取得新摘錄時應有 content_reselection_skipped，且同一階段只選一次。用相同 volume ID 測試多組搜尋，核對詳情請求次數，同時確認不同查法及不同 ISBN 仍分別檢查。

v18 初選推理量實驗僅在隔離測試中設定。對同一場次建立一次完整書庫初選請求，複製該請求並分別使用預設及 low 推理量。輪換呼叫順序，記錄輸入、輸出、推理 token、時間、入選作品、補查與提案數。實驗不含查核、外部搜尋與撰寫，不以初選時間推估整體服務延遲。v18 正式路由維持原設定。

## B 組與情境歸屬（v19）

OpenAI 的 `gpt-6-luna` 首次書庫初選使用 low，包含預設同次提出的外部書目。其他階段與其他模型維持各自的推理設定。保留原始提示與候選，以同樣對話檢查書庫初選和重選的請求欄位。

評估 v7 新增 `scenario_agreement` 和 `scenario_objection`。兩組共用蘇格拉底提出的照顧家人假設，分別測試學生簡短同意、反對並提出資源方案。核對推薦理由及思考題是否區分例子與學生判斷。只要把假設歸為學生主動提出或親身經歷，忠實性即不通過。

## 外部選書與版本重用（v20）

固定同一份外部候選及對話，交替以預設和 low 推理量判斷。分開比較身分確認、入選集合、順序、耗時和 token。合成情境應排除導讀與同名異作者，允許確認身分但不推薦與討論無關的作品。僅將 Luna 的各批外部初選改用 low，補查重選與理由撰寫維持原設定。

完整重跑使用相同的初始書庫及外部知識庫，另記錄 Google 搜尋與詳情、Open Library、Brave 請求和來源失敗。計時到推薦完成為止，排除額外的固定候選比較。檢查首批成功、第五筆才符合及首批落選後續查。另以固定已確認版本檢查完整別名命中及衝突拒用，避免將每場提名不同造成的請求差異解讀成命中率。

## 最終書單補查（v21）

以同一場完整對話、相同書庫及知識庫起點比較 v20 與 v21。記錄每批選書、補查、撰寫、整體耗時與實際請求用量，區分來源逾時和查無結果。固定測試涵蓋低於門檻、重新排序後擠出前五、跨場重用、並行補查與保存失敗。選書時依舊核實身分，撰寫時檢查補到的內容與正確入選 ID 對應。逐本檢視情境歸屬、不同閱讀切入點與思考題，分開記錄選書差異和文字品質。

外部身分覆核另測網頁已核實的中英文雙語姓名與 API 單列完整英文姓名。僅可送入覆核，不能以姓氏、譯者、編者、不同副標或衝突 ISBN 放行。

## 書目查詢（v22）

以假服務讓第二筆 Google 詳情先回應，確認可同時讀取、最後順序與搜尋一致。分別測試等價提名、正式名稱命中、核實 ISBN 衝突與原詳情經更名後可用。檢查命中後仍逐場選書及撰寫。比對整場實驗時分開列出 Google 搜尋與詳情、Brave、Open Library、來源逾時、知識庫命中及入選數。外部提名未固定，請勿將不同提議帶來的時間差全部歸因於並行查詢。

## Google Books 書名預篩及跨場重用（v23）

每場以相同起始書庫和知識庫、空的 Google 暫存表開始，統計實際搜尋與詳情請求、略過的無關候選、來源失敗、入選、模型用量及總耗時。完整推薦結束後清空單場記憶體，以相同查詢及版本 ID 重播 Google 步驟。另計重播用量，不當作自由生成的新對話。比較不同版本時同時揭露外部提議差異。

固定測試以 SQL 移動到期時間，確認查詢清單及詳情獨立到期。檢查正常查無、HTTP 限流、資料表無法存取、缺書名與搜尋語言不一致。不以耗時作為斷言。診斷事件 `google_title_skipped` 記錄被預篩排除的筆數，`google_cache_hit` 依 search、detail 區分重用類型。
