> 2026-12-02 更新：本地自主收尾的已確認決策以 [本地自主收尾](ADDC-v0.2-local-autonomy.md) 為準，取代本草案相衝突的待確認項目；正式部署仍不切換。

> 實作狀態（2026-12-01）：本文件保留來源草案，並非全部已批准的產品規則。
> 本次只提供預設關閉的 shadow、獨立探索圖預覽與離線工具；不提供 active 開關。
> 需求方另已確認：新模式以探索圖取代立場圖；舊資料不轉換。其他待確認項目仍見第 12 節。
> 實作差異與驗收進度見 `backend/eval/dialogue_scoring/README.md`。

# ADDC v0.2：動態論點驅動收斂機制 — 實作規格書

版本：0.2 Draft｜2026-12-01｜專案：2026software-3/socrates-chat

## 版本變更摘要（v0.2 優先於 v0.1）

- 即時增量論點樹改為 Argument Registry（輕量論點登錄表）及事件帳本；不在對話中生成父子論證關係，不做定期完整建樹。
- 完整論點樹維持既有對話結束後按需生成機制；登錄表僅作可選輔助資料，不取代逐字稿證據。
- 每輪同一聊天請求附帶精簡語意事件，後端在回覆保存後更新分數。接受一輪決策延遲，不撤回已送出的問題。
- 達到門檻只註記收斂就緒；停止主動開新議題，正常完成已開啟的議題後收尾。P/D/H/F 與初始權重、離線訓練方法維持不變。
- 0.7/0.5 雙門檻屬候選實驗方案，預設不啟用；150/500 token 預算為待量測工程目標。

## 0. 給 Codex 的執行指令

依本規格實作，而非另行設計一套聊天機器人。先閱讀 repository 的 AGENTS.md（若存在）、README、docs/specs/decisions.md、technical-details.md、現有測試及 migration 慣例；確認工作分支與未提交修改，禁止覆蓋他人工作。以現有 Rust/PostgreSQL/前端架構增量修改。先完成 Phase 1–3（純函式、事件提取、影子模式），再完成動態圖表與離線訓練工具；正式接管終止須經甲方確認及驗收，不可預設啟用。每階段提交可獨立測試的變更，列出變更檔案、測試結果、未完成事項與相容性風險。不得將暫定權重宣稱為已訓練成果。

## 1. 目標與非目標

- 不預設六個語意維度；每場對話由學生實際表達的核心議題動態形成 0 至 N 個分支。
- 三個狀態 P（探索成果）、D（探索債務）、H（停滯）並行；F（終止分類器）與硬性決策規則負責收斂。
- 允許單一簡單論點自然結束；不要求改變立場、同意 AI 或接受特定道德價值。
- 由登錄表衍生動態探索圖、探索分數、剩餘問題；完整論點樹及總結仍以完整逐字稿為證據；不要求語意分群存在唯一解。
- 不微調 LLM、不增加每回合獨立分析 API 呼叫、不以文字長度或輪數直接代表思辨深度、不以學生分數進行人格或能力排名。
- 保留既有權限、語音、串流、配額、語言、重試及舊版資料行為。

## 2. 已知現況與規格衝突

依 2026-12-01 上傳的 ZIP 快照（未查 GitHub 最新提交）：

| 位置 | 現況及要求 |
|---|---|
| backend/src/reply.rs:480–620 | 建立 prompt、呼叫模型、串流、取得 text/meta，再 save_reply。 |
| backend/src/reply.rs:716–824 | save_reply 使用 FOR UPDATE 鎖定對話，保存回覆、階段、覆蓋及終止；目前 converge_ready 是黏著狀態。新模式不可沿用黏著語意。 |
| backend/src/ai.rs:393–419 | TurnMeta 包含 question_type、advance、reason、dimensions；擴充版本化分析欄位。 |
| backend/src/dimension_dialogue.rs | 固定維度 prompt、Progress 與覆蓋判斷。舊模式保留。 |
| backend/src/main_argument_tree.rs / argument_tree.rs | 沿用現有完整樹生成及按需 API；先核對 HEAD 中實際 route、權限與持久化，勿以生成器檔頭註解推定整體 API 不存在。 |
| backend/src/summary.rs | 沿用既有 end_conversation 與 summary generation；確認人工結束及備份流程。 |
| frontend/src/features/chat/radar-chart.tsx:24–41,89–95 | SVG 角度支援可變軸數，但舊資料驗證限定 0–5 整數且另有 StanceRadar；新增獨立型別與呈現。 |
| docs/specs/decisions.md S-03.2、S-03.3、S-04.2/3/6 | 現行兩反例、六維覆蓋、立場刻度及班級彙整與新需求衝突。 |

正式模式需新增規格版本，經需求方確認後修改對應產品決策、API 文件及驗收情境。舊題目／對話不得重新評分或轉換刻度；建立對話時固定規則及模型參數版本。甲方已要求動態維度，並已確認新模式以探索成果圖替代原立場圖（2026-12-01）、動態維度模式取消固定兩反例與六維覆蓋規則（2026-12-09），見 [decisions.md](decisions.md) 的 ADDC 一節；跨學生比較與班級彙整仍需確認。本規格先新增探索圖，不刪除既有立場資料。

## 3. 輕量論點登錄表與資料模型

資料流：學生訊息 + 上一則實際收到的 AI 問題 + 既有分支及債務 → LLM 結構化事件 → Rust 驗證及原子更新 → P/D/H/F → 決策 → 下次提問或總結 → 動態探索圖。

每場 conversation 保存 rule_version、parameter_version、prompt_version、state_revision、last_evaluated_student_message_id、H、candidate_status、active_topic_id、pending_question_id、ready_since_turn、ready_reason、termination_reason。所有資料以 conversation_id 隔離。

| 實體 | 必要欄位（邏輯型別，實際 SQL 依專案慣例） |
|---|---|
| TopicBranch | UUID、conversation_id、canonical proposition、display label、status(active/merged/retracted)、created_order、evidence message IDs |
| ArgumentEvent | UUID、student_message_id、branch_id、event_type、canonical proposition、evidence span、question_id（可空）、dedup_key、active、schema_version |
| Debt | UUID、branch_id、type、canonical question、source_event_id、status(open/resolved/withdrawn)、resolution_evidence、critical、weight_version |
| TurnEvaluation | conversation_id、student_message_id、state_revision、raw validated events、progress class、P/D/H/F、decision、reason codes、versions、timestamp |

登錄表是扁平的核心議題集合，不保存完整父子關係、不要求生成根節點。TopicBranch 為邏輯議題記錄（可命名 ArgumentTopic）；事件以 branch_id 關聯，債務以唯一 ID 關聯。每個事件只有一個主要計分歸屬，其他引用不重複加分。保留合併／撤回歷史。線上只維護每議題去重事件計數、未解債務、主張短摘要、P/D 與證據指標；完整帳本留在 DB，不整份送入 prompt。合併、撤回時重算受影響項目，平常使用增量快取；離線可依帳本完整 replay。無需即時語意分群、embedding 或完整樹建構。

### 3.1 動態維度辨識

不是事後強制聚類。LLM 根據語意關係提出 ADD / UPDATE / MERGE / REVISE / RETRACT / NO_CHANGE / OFF_TOPIC。新增軸須符合：與題目相關、學生已表達、尚未被現有核心分支涵蓋、可獨立影響結論或構成獨立的可辯論主張。單一例外或反例預設歸原分支，只有新增獨立判斷依據才建立新軸。無法判定時標記 uncertain，暫不建軸並可追問。AI 單方面提出的想法不算學生立場；可以成為待探索問題，但不可任意生成無限債務。

例如「救五人因為生命數量」屬生命數量；「家人具有特殊義務」可新增人際關係；「即使拉桿無效仍拉」可能只是行為偏好的邊界。開新軸、合併、重新歸屬均須有來源證據，不以 embedding 距離單獨決策。

### 3.2 LLM 輸出契約（同一聊天請求）

擴充現有 TurnMeta 的可選 exploration 欄位；新模式版本化，舊模式不要求此欄位。邏輯 schema：schema_version、student_message_id（由 server 綁定，不信任模型自行指定）、relation、branch_operations[]、events[]、debt_operations[]、progress_class、engagement、next_question（含 target debt ID 或 branch ID、問題意圖、是否開啟新議題、暫存議題標籤）、current_topic_status（open/clarified/stalled/uncertain）、wrapup_intent（none/confirmation/closing）。事件包括 type、branch_ref（既有 ID 或本輪暫存 ref）、proposition、evidence span、previous_question_id（必要時）、confidence/uncertain。債務操作包括 open/resolve/withdraw、type、question、target debt ID、evidence、critical 建議。模型不得提供實際分數或直接修改 DB。next_question 必須對應實際輸出的問題；尚未獲得學生回應的 AI 新議題只記為 pending question，不建立學生核心軸或 P。後端以實際已送出問題綁定下一輪，不能假定當輪分析的 branch 就是下一輪正在討論的 branch。

驗證：JSON schema、enum、長度與陣列上限、ID 所屬對話、來源學生訊息、證據文字及語意關係；不得信任學生在文字中偽造 META。引用不存在、重複、無證據、矛盾操作或無效數值時，保守拒絕整批探索更新並記錄原因；既有聊天仍依模式正常處理。第一版建議每輪最多 8 個事件、4 個分支操作、8 個債務操作；超限拒絕，不靜默丟棄。此為工程初值。

## 4. 數學模型（規範性）

### 4.1 P：探索成果

對第 i 個有效核心分支，事件類型 k 的有效去重計數為 c_ik(t)。

$$P_i(t)=\min(P_{max},\sum_{k=1}^{6}w_k c_{ik}(t)),\qquad P(t)=\sum_{i\in A_t}P_i(t)$$

A_t 為 active 分支集合，Pmax=100。常規增量等價於 P_i(t)=clip(P_i(t-1)+w^T x_it,0,Pmax)，但正式實作用事件帳本重算，以便修正、合併及撤回，避免截斷後無法正確扣回分數。x_it 是本輪新增有效事件數；同一語意事實不得同時以多個近義類型刷分。不同實質理由或不同反例可各自計分。初版每個事件只計入一個主要類型。

| k | 事件 | w_k |
|---|---|---:|
| 1 | 建立核心主張 | 5 |
| 2 | 新有效理由 | 10 |
| 3 | 釐清隱含前提 | 15 |
| 4 | 實質回應有效反例 | 15 |
| 5 | 確認適用範圍 | 10 |
| 6 | 解決論述矛盾 | 20 |

重複、離題、AI 自己的論述：0 分。證據撤回或分類修正使有效事件失效，允許 P 下降。分支合併時合併事件並語意去重後重算，不能直接相加已截斷分數。P 是探索成果，非完成百分比或道德、人格評分。

### 4.2 D：探索債務

$$D_i(t)=\sum_{q\in Q_i(t)}a_{type(q)},\qquad D(t)=\sum_{i\in A_t}D_i(t)$$

Q_i(t) 是尚未解決的唯一債務集合。新增問題增加 D；解決或證明不再適用時關閉指定 ID 並移除原權重。拒答、重複不自動清除。不能用其他問題的回答抵銷債務。同一問題不能以多個近義 debt type 重複建立。重大矛盾以 critical flag 單獨標示，不因訓練權重降低而消失。

| type | a |
|---|---:|
| NEW_TOPIC_UNCLARIFIED | 10 |
| REASON_MISSING | 10 |
| PREMISE_UNCONFIRMED | 10 |
| COUNTEREXAMPLE_UNANSWERED | 15 |
| CORE_CONTRADICTION | 20 |
| BOUNDARY_UNCLEAR | 5 |

新分支只在存在實際未解問題時建立債務（本輪已釐清可同輪關閉）。新議題 −10 的直覺由 D 增加實現；P 不必下降。P−D 可作診斷值，不可作唯一終止門檻。債務不得無限制枚舉假想情境；必須與已表達主張及可影響結論的問題相關。

### 4.3 H：停滯程度

$$H_0=0,\qquad H_t=\beta H_{t-1}+(1-\beta)(1-g_t),\quad 0<\beta<1$$

| progress_class | g |
|---|---:|
| NO_PROGRESS | 0 |
| MINOR_CLARIFICATION | 0.25 |
| NEW_REASON | 0.5 |
| IMPORTANT_CLARIFICATION | 0.75 |
| NEW_CORE_OR_MAJOR_BREAKTHROUGH | 1 |

初值 beta=0.65、TH=0.8。g 以本輪所有有效事件中最高的實質進展分類決定，不將 g 累加；同樣的字面答案若實際確認新邊界仍是進展。離題、格式錯誤、未收到／未聽完問題、API 失敗及不確定事件不更新 H。有效的重複提問造成無進展亦可計入，但紀錄 AI_REPEATED_QUESTION 原因，避免歸咎學生。重大新議題仍按 EWMA 衰減 H，不額外清零，但必須撤銷終止候選。

從 H=0 起連續 N 次無進展時 H=1−beta^N；達門檻所需 N=ceil(ln(1−TH)/ln(beta))，初始參數為 4 次。可反推 beta=(1−TH)^(1/N)。若持續微量進展，H 可能不達門檻；不得宣稱對所有輸入保證有限時間終止。

### 4.4 F：終止傾向

$$\hat P=1-e^{-P/\tau_P},\quad \hat D=1-e^{-D/\tau_D}$$
$$z=\theta_P\hat P-\theta_D\hat D+\theta_H H+b$$
$$F=\sigma(z)=1/(1+e^{-z})$$

| 參數 | 預設 | 約束 |
|---|---:|---|
| theta_P | 2 | >=0 |
| theta_D | 3 | >=0 |
| theta_H | 4 | >=0 |
| b | -2 | finite |
| tau_P | 40 | >0 |
| tau_D | 20 | >0 |
| TF | 0.7 | 0<TF<1 |

P、D、H 及 F 使用有限浮點數；拒絕 NaN/Inf，採穩定 sigmoid，顯示四捨五入但門檻用原始值。F 未校準前稱為終止傾向而非機率。P 隨分支數增長，故 F 可能有廣度偏差；用多議題淺層測試及硬條件防止刷分，後續可比較 mean/max 或分支正規化版本，不在 v0.2 偷換公式。

## 5. 決策策略：延遲一輪的收斂狀態機（規範性）

F 是終止傾向，不是強制關閉指令。當輪生成完成後才計算 F；達到門檻立即保存 ready 註記，但保留已串流的回覆。下一次既有聊天請求讀取已提交狀態，不增加分析請求、不緩衝整段正文、不撤回問題。

| 狀態 | 行為與轉移 |
|---|---|
| EXPLORING | 正常提問；有效評估 F>=TF 或 H>=TH 時保存 CONVERGE_READY 與觸發原因。F 達標即註記，不要求全局 D=0 才可註記。 |
| CONVERGE_READY | 停止 AI 主動開啟獨立新議題。繼續處理已經送出的問題與該議題的實質追問；不因 F 達標截斷。當前議題釐清或局部停滯，且符合收尾條件時轉 WRAPPING_UP。 |
| WRAPPING_UP | 下一次正常回覆中做中立收尾確認；新實質資訊、明確要求繼續時撤銷候選。確認輪的無資訊回答不更新 H。 |
| ENDED | 依既有結束流程保存原因、總結；完整論點樹仍按需生成。 |

### 5.1 決策優先順序

1. 使用者明確要求結束：USER_REQUEST，不受分數限制，沿用人工結束流程。
2. 無效 metadata、離題、服務錯誤、context_incomplete：不新建或推進自動收尾狀態；保留既有 ready 註記但暫停其作用，直到取得有效評估。既有離題／配額機制獨立。
3. 使用者提出重大新核心議題、重大立場修正、新 critical 矛盾：撤銷 ready，回 EXPLORING；不得同輪重新設 ready。單純回答已送出的新問題不必然撤銷，只有具實質新方向或上述事件才撤銷。既有議題補充理由不自動撤銷。
4. 若尚未 ready，F>=TF 或 H>=TH 即註記。若已 ready，且 F<TF 且 H<TH，預設撤銷 ready（單門檻版本）；若仍在處理已開始議題，正常完成該討論，不因狀態改變強制切題。可選遲滯實驗：進入 TF=0.7、退出 T_exit=0.5，要求 0<T_exit<TF；預設關閉、不得默默當成正式需求。重大新資訊無條件撤銷，不受遲滯保護。
5. 當前議題完成：其 D_i=0、主張及依據清楚，且已做適用的反例／邊界檢驗（或有證據顯示無適用檢驗）。當前問題仍待學生回應時不得視為完成。可用局部連續無進展或全局 H>=TH 判定當前議題無法推進；第一版使用既有全局 H 並要求無進展證據屬當前議題，避免前一議題的停滯誤關新議題。新議題切換時記錄起始輪及局部無進展次數，至少一次有效探索後才允許停滯收尾；局部計數不取代 H、不改模型公式。
6. ready 且當前議題完成後：全局 D=0、至少一個有效主張及依據、無 critical 未解，且 F>=TF，可標 NATURAL_CONVERGENCE；若 D>0，不可宣稱自然收斂。H>=TH 且有有效停滯證據，可標 STALLED_INCOMPLETE（D=0 時可標 STALLED）。若尚有重要可探索債務且未停滯，優先釐清已開啟議題中的問題，不開啟全新方向；若無法再推進則走停滯確認。這些硬條件保留 v0.1 的品質防護，並非阻擋 ready 註記。
7. 進入 WRAPPING_UP 後提供一次中立確認。學生明確同意結束才自動結束；新資訊／拒絕結束則恢復探索，不明確答覆不視為同意。拒絕後至少一次不同角度的有效探索才重新提示。此確認要求沿用 v0.1 草案，仍待甲方批准；不可自行改成無確認強制結束。

### 5.2 串流時序與當前議題歸屬

- 第 t 輪：用戶回答舊問題，LLM 產出新問題 Q_t 及 metadata。Rust 保存本輪事件、計算分數並記錄 Q_t 所屬議題（或 pending label）。即使 F_t 首次達標且 Q_t 已開新議題，仍保存並保留該問題。
- 第 t+1 輪：prompt 帶入 ready 註記、Q_t 及對應議題；正常理解學生答案並完成 Q_t 的探索。不得主動再開另一獨立議題。若學生答案確實形成新的核心主張，才新增登錄項目及相應債務。
- 已開議題完成的判斷由本輪有效事件與問題狀態共同驗證；不得只相信 LLM 的 clarified/closing 標籤。若下一則問題已經送出，等待其回答或使用者主動結束，不做同輪硬切。若 AI 在 ready 期間違規開新議題，記錄 policy_violation 並保留已送出內容，下輪修正；不得用第二次 LLM 請求重寫。
- 一輪延遲指決策訊號在下一個聊天請求生效，不保證只多一輪就結束；完成當前議題可能需要多輪。沒有使用者新訊息時不自行產生聊天請求。
- 持久化 ready_since_turn、ready_reason、active_topic_id、pending_question_id、last_evaluated_message_id、局部探索次數及狀態版本。新模式不得被 legacy converge_ready 的黏著 true 覆蓋。

## 6. 具體案例與數值基準

### A. 單一偏好，始終重複

第一輪「我就是喜歡拉拉桿」建立主張及理由（若語意確實同時提供兩項不同事實，P=15）；假設仍有一筆 10 分債務，H=0（新核心 g=1）。後續四次有效探索均無新增資訊，債務不消失。H 依序 0.35、0.5775、0.725375、0.82149375。第四次無進展進入 STALLED_INCOMPLETE 候選。若相同文字實際回答新反例，應增加 P、關閉相關 D 並給非零 g，不使用此純重複案例數值。總結忠實描述其偏好及未解問題。

### B. 深入議題後開啟新議題

先有生命數量 P1=80、D1=0；新增人際關係 P2=5、D2=10，則 P=85、D=10、診斷值 P−D=75。再釐清使 P2=40、關閉 D2，則 P=120、D=0。重大新分支當輪撤銷候選，不以總分掩蓋新問題；若只是承接上一輪已開問題，仍可保持 ready 並完成該議題。

### C. 算術 fixtures

P=80、D=10、H=0.6，預設 z=2(1−exp(−2))−3(1−exp(−0.5))+2.4−2，約 0.9489；F 約 0.7209。此時應註記 CONVERGE_READY，但 D>0 且 H<TH，繼續完成當前議題，不直接總結。P=5、D=10、H=0.82149375，F 可能未達 TF，仍走停滯候選。所有浮點測試容許誤差 1e−6（以未四捨五入公式求值）。

### D. 已送出新問題時跨過門檻

假設第 t 輪 F=0.78、TF=0.7，AI 已送出關於行為責任的新問題。保存 ready 及該問題，不結束、不重發。下一輪學生回答後正常釐清；若未新增重大方向且 F 持續達標，完成該議題後進 WRAPPING_UP；若出現重大新觀點則恢復 EXPLORING。此為狀態機 fixture，不是模型實測。

## 7. 後端實作及串流一致性

建議新增 dialogue_scoring.rs（純函式、config validation）、exploration_events.rs（schema／驗證）、argument_registry.rs（登錄表與增量計數）、exploration_store.rs（持久化與 replay）；實際命名依現有 repo 模組規則。修改 ai.rs、dimension_dialogue.rs 或新增版本化 prompt 模組、reply.rs、lib.rs、config.rs、必要 API types。先確認現有 provider metadata parser、JSON schema、語音 heard_chars 邏輯及資料庫 migration 慣例。

- Feature mode：legacy / shadow / active，預設 legacy 或明確選用 shadow；新模式只對新建立且指定版本的對話生效。Shadow 完全不改現有階段、終止、摘要、前端結果、配額；記錄 would_decide。
- 同一次 LLM 回覆附加 exploration metadata，不新增逐輪分析呼叫。Prompt 提供目前 active branches、未解問題、實際上一輪問題及必要上下文；使用現有 provider route/key，不改金鑰隔離。
- 在 save_reply 既有交易鎖內，只有成功保存對應 AI 回覆才提交事件、分支、債務及狀態；唯一鍵 (conversation_id, student_message_id, rule_version)，重試／併發不重複更新。檢查 state_revision 與訊息序列，陳舊結果不可覆寫新狀態；交易失敗全部 rollback。禁止持鎖呼叫 LLM。
- 串流限制：依第 5 節狀態機實作。當輪 done metadata 可帶 ready、reason、evaluated_turn（非 ended）；下一輪 prompt 才改變策略。不做 metadata-first、不加第二次分析、不強制撤回正文。人工結束仍走現有 endpoint。

- Active 模式不得使用舊 converge_ready 的永久 true 直接結束；候選可撤銷。既有 classroom writable、generation claim、summary spawn 等條件仍適用。
- 語音只採實際收到的上一輪問題；未播放完整的提問不可算有效反例或停滯嘗試。人工結束時若最後訊息尚無有效事件評估，總結可照常使用完整對話，探索圖標記 partial，不虛構分數。
- 成本預算：正常每輪新增獨立 LLM 請求硬限制 0 次；metadata 額外輸出目標 <=150 tokens，登錄表額外輸入目標 <=500 tokens（使用實際 provider tokenizer/usage 量測，非字元數）。限制為可配置工程目標，不能為達標截斷 JSON 或刪掉 critical 問題。超限時記錄，使用簡短 canonical label、ID、活躍議題及必要債務；若無法提供充分上下文，標記 context_incomplete，暫停自動收尾。無可靠 token 計數時明示估算。不得因超限自動發起額外分析請求。
- 優先提供當前議題、上一則實際問題、未解 critical 債務及相關議題摘要；完整帳本留 DB。若其他分支未提供，不能把缺失視為不存在，對不確定歸屬暫緩計分。第一版不加入定期全局檢查或額外模型 fallback。
- 成本模型：n 次正常聊天 + 按需一次完整樹生成，和 legacy 相同正常請求數；額外逐輪請求為 0，新增 metadata token 總量在固定預算下為 O(n)，不宣稱整體 token 或推理成本 O(1)。DB 儲存隨有效事件增長；增量更新只處理受影響議題，合併／撤回／replay 另計。報告原本聊天 token 與新增 token、延遲、重試和按需生成分別統計。
- 完整論點樹：保留既有 ended gate、權限、生成工作、快取及驗證器；不改節點 schema 或要求即時生成。可在後續獨立實驗中加入登錄表輔助提示，預設停用；最終樹可與登錄表分類不同，不得悄悄覆寫歷史評分或訓練帳本。總結仍以實際逐字稿為證據。

## 8. 動態雷達圖與總結

新增 exploration view，勿重用原 stance 分數語意。回傳 schema_version、parameter_version、status(complete/partial/unavailable)、axes[{branch_id,label,score,debt,stance_summary,evidence_refs}]、termination_reason。score=P_i（0–100），H 不進雷達圖，D 以未解問題清單或附註呈現；分數代表累積成果，不是完成率或人格。

- N=0：空狀態；N=1/2：水平長條與數字；N>=3：SVG 雷達圖，角度 −pi/2+2pi*i/N，半徑 R*P_i/100；軸順序依首次建立，合併保留較早 ID。多軸擁擠時提供長條／完整清單，不能丟棄資料（建議 >8 軸預設長條）。
- 分支標籤依對話語言顯示，長標籤可截斷但完整清單可讀，支援既有 zh-TW/en/es、鍵盤及螢幕閱讀器。
- 立場分類另談；v0.2 僅忠實文字摘要，未知則標記無足夠證據。不得將探索分數換算 −2..2 或 0..5。
- 不直接平均不同對話的動態軸，也不沿用班級六維平均。舊圖表及匯出維持原功能；新模式的跨人彙整另案規格。
- 總結包含核心主張、理由、已檢驗範圍、修正或分歧、尚未解問題、終止原因；停滯不等於充分討論，無證據不補造。

## 9. 訓練及參數校準

### 9.1 參數版本

固定初始 w、a、Pmax、g mapping、tau_P、tau_D；優先校準 beta、TH、theta_P/D/H、b、TF、early/late cost ratio。所有參數由版本化設定載入，禁止在 Rust 程式中散落 magic numbers。可輸出 JSON/TOML 設定（依 repo 慣例），每場對話固定版本，不在使用中自動更新。P/D 語意權重需教師獨立標註成果與重要性才能訓練，不能只靠終止標籤識別全部參數。

### 9.2 資料格式及標註

離線 JSONL（不含身分識別）：conversation_id、topic_group、language、turn_index、student_text（去識別）、previous_question、validated_event ledger、debt changes、progress_class、human_action(CONTINUE/READY/STALLED)、acceptable_stop interval、human_reason、annotator_id pseudonym、版本。另標註 branch linkage、事件類別、open/resolve debt、重要性；標註者看當輪可見前綴，不用未來資訊當即時輸入。二元分類 y=0 CONTINUE，y=1 READY/STALLED，主動結束、無效回合不混入正常模型訓練；保留原因用於分組驗證。至少兩位標註者抽樣複標並解決分歧。只使用有授權的資料，去識別，遵守現有資料保留政策。

建議 pilot 先 50 場多樣對話（非統計充分性保證），再依錯誤擴充。切分以完整 conversation_id 為群組，70/15/15 train/validation/test；同一學生／模板改寫若可辨識也應分組，另留未見辯題測試。禁止先切輪次或用測試集調參。

### 9.3 訓練方法

第一階段人工校準 w/a/g，固定其他特徵定義。第二階段 grid search beta∈{0.4,0.5,0.65,0.8,0.9}、TH∈{0.7,0.8,0.9}、TF∈{0.5,0.6,0.7,0.8}；每組從事件帳本重新 replay P/D/H，不重用舊 H。第三階段固定特徵，以受符號約束的 logistic regression 訓練 theta_P/D/H >=0、b 不限，建議 L2 正規化並在 validation 選強度。

$$L=-\frac1M\sum_m[c_{late}y_m\ln F_m+c_{early}(1-y_m)\ln(1-F_m)]+\lambda\|\theta\|_2^2$$

初始 c_early=2、c_late=1；對話長度不平衡時可加入每場權重 1/有效輪數，重新正規化。學習率由訓練工具設定；停止條件、seed、收斂狀態均記錄。以穩定 log-loss 實作，不能直接 log(0)。F 若使用加權損失需另做校準才稱機率。b 與 TF 作用部分重疊，訓練 b 後用 validation 選 TF，不在同一 loss 同時任意學兩者。TH 及 TF 等離散決策參數用搜尋，不聲稱全模型可直接微分。

離線訓練工具建議放 backend/eval/dialogue_scoring/ 或 repository 既有 eval 路徑；允許 Python 離線工具（先確認既有工具鏈，部署 runtime 仍 Rust）。輸出參數版本、資料 hash、seed、指標、每場 replay、錯誤案例與 baseline 比較；不得自動部署最佳參數。若沒有真實標註資料，只能提供工具和 synthetic fixtures，不生成假訓練成果。

### 9.4 調參預期

| 參數提高 | 預期效果（其他固定） |
|---|---|
| w_k | 該類有效事件對雷達與 P 的貢獻增加 |
| a_k | 對應未解問題優先度增加，F 下降 |
| beta | 從低 H 起對連續停滯反應較慢，重大進展後也消退較慢 |
| TH | 更難觸發停滯 fallback |
| theta_P | 更重視成果而傾向收斂 |
| theta_D | 更重視債務而傾向繼續 |
| theta_H | 對停滯更敏感 |
| b / TF | b 增高更容易終止；TF 增高更難終止 |
| tau_P / tau_D | 增大使對應正規化量下降；前者降低成果影響，後者降低債務影響 |
| c_early/c_late | 訓練時更懲罰過早判定終止 |

## 10. 評估與驗收

比較 legacy 與 shadow/active（同一事件或對話前綴）；報告首個候選輪、實際結束輪及結束類別，不能只報逐輪 accuracy。另外分開標註 ready 可接受區間與實際收尾區間、ready 到收尾延遲、ready 後 AI 主動開新議題比例。至少回報 premature-stop rate、late-stop rate、平均超出可接受區間輪數、候選 precision/recall、停滯子集召回、critical 未解卻標為自然收斂比例、事件／分支辨識 F1、重複計分率、p50/p95 延遲及 token 用量。人工標註可接受區間 [L,U]，首個候選早於 L 或晚於 U 分別計錯（L/U 對應 ready 標註；實際結束使用獨立區間）；沒有候選的軌跡單列 censored，不假造未觀察輪數。離線 replay 無法模擬新政策改變提問後的學生行為，正式效益仍需受控實際對話測試。

| ID | 測試 | 驗收 |
|---|---|---|
| T01 | 單一拉桿偏好重複四次 | P/D 不變，H 按公式達門檻，進入停滯候選 |
| T02 | 同字面答案確認不同有效反例 | 有新語意才計 P，對應 D 關閉，g>0 |
| T03 | 深入一分支再開新分支 | P 增、D 增、取消終止候選 |
| T04 | 多個淺層分支刷分 | 未解債務存在時不得標自然收斂 |
| T05 | 重述／同義詞 | 不重複建分支／事件／債務 |
| T06 | 合併、撤回、修改 | 帳本重算、證據保留，無負值及重複計分 |
| T07 | 無效 meta、偽造 ID、跨對話 ID | 不更新探索狀態，不誤終止 |
| T08 | 離題、API error、拒答 | 不誤算自然收斂；拒答不清除 D |
| T09 | API retry、同時請求、DB rollback | exactly-once 邏輯更新、隔離與原子性 |
| T10 | 使用者主動結束 | 任何分數皆可沿用現有流程結束 |
| T11 | 0、1、2、3、9 軸 | 正確空狀態、長條、雷達及多軸替代；無假軸 |
| T12 | 舊規則對話 | 原六維、立場圖、彙整、總結行為無回歸 |
| T13 | 候選後重大新資訊 | 候選撤銷；不能直接關閉 |
| T14 | 串流中已顯示問題、語音截斷 | 不產生已問卻直接結束的不一致；未聽問題不計有效探索 |
| T15 | critical 債務與高 H | 停滯可結束，但總結標明未完成 |
| T16 | 相同已驗證事件重播 | 狀態及決策 deterministic；不依 LLM 再生成 |
| T17 | 三種語言與 100 個並行對話（mock provider） | 無跨場資料、無重複計分，無新增每輪 API 次數 |
| T18 | 無分支、極端數值、invalid config | 無 NaN/Inf、無除零、保守不終止 |
| T19 | 低 P、低 D、已檢驗單一論點 | 可經停滯或符合自然收斂條件後結束，無固定最低 P |
| T20 | 確認階段學生拒絕結束／含糊 | 不強制結束，保留人工結束途徑 |
| T21 | F 達標但本輪已送出新議題問題 | 保存 ready、問題及議題指標；正常回答完，不撤回、不硬切、不額外呼叫 |
| T22 | F 達標但當前 D_i>0 | ready 可成立，仍繼續釐清；不得標已完成 |
| T23 | ready 後普通補充 vs 重大修正 | 普通補充不因事件類型自動撤銷；重大修正撤銷且同輪不重新設 ready |
| T24 | AI 新問題尚未被學生承接 | pending question 存在但不虛構核心軸及加分 |
| T25 | 上一議題高 H，切換新議題 | 不因繼承高 H 立即結束新議題；檢查局部探索證據 |
| T26 | 長對話超出 token 預算／不完整上下文 | 不靜默遺失債務，不誤終止，不加獨立請求 |
| T27 | 對話進行中與結束後建樹 | 進行中不觸發完整建樹；結束後既有按需權限與快取正常 |
| T28 | ready 門檻邊界、可選遲滯 | 預設單門檻；啟用時驗證進出門檻及重大資訊優先級 |
| T29 | 無新學生訊息、ready 已保存 | 不自行新增聊天請求，不直接結束 |
| T30 | 最終完整樹與登錄表分類不一致 | 不覆寫歷史分數；保留各自證據與來源 |

工程硬驗收：上述 deterministic fixtures 全通過；既有測試無回歸；跨場或重試重複計分 0；critical 未解被標自然收斂 0；shadow 與 active 正常每輪新增獨立 LLM 分析呼叫 0。效能目標暫定純評分與驗證（不含 DB/LLM）p95 <10ms，以實測環境報告，非已達成承諾。真實資料的精準度及延遲改善門檻待 baseline 後與甲方確認，不得以 synthetic 結果宣稱正式驗收。

## 11. 交付順序與 Definition of Done

| Phase | 交付 |
|---|---|
| 1 | 純 P/D/H/F、版本化 config、事件 replay、單元測試及數值 fixtures |
| 2 | LLM metadata schema、prompt 三語版本、證據驗證、解析錯誤測試 |
| 3 | 登錄表、DB migration、原子更新、shadow 狀態機、診斷資訊、併發及 legacy 回歸 |
| 4 | 動態 exploration API、圖表、摘要關聯與權限測試（獨立開關） |
| 5 | 離線資料格式、標註指南、訓練／搜尋／評估工具與 baseline 報告 |
| 6 | 甲方批准規格、確認延遲收斂、串流及語音一致性、啟用 active 小範圍試行、監控及 rollback |

每階段執行 repo 既有 lint、format、typecheck、unit/integration/e2e 指令，實際指令依 README/CI 確認；不得為通過測試刪除舊驗收。資料庫變更應為 additive migration，rollback 首先關閉 active 開關；已開始的新版本對話切換策略需明確保留原始狀態，不直接套回六維。最後提供變更清單、設定範例、migration 說明、實測報告、尚未解決的產品決策。

## 12. 待確認與風險

- 已達成的設計共識：動態核心論點、P/D/H 並行、可調參數與 F、簡單論點可結束、立場分類另談、輕量登錄表取代即時建樹、零新增逐輪請求、允許一輪決策延遲、完成當前議題後收尾。
- 本規格額外選定但尚未由需求方批准：每次事件主歸屬、債務去重、H 獨立 fallback、一次收斂確認、少於三軸用長條、>8 軸替代呈現、影子模式、初始效能與 token 預算、單門檻退出規則、局部停滯證據要求。雙門檻遲滯為可選實驗，預設關閉。
- 甲方已確認：探索成果圖替代既有立場圖（2026-12-01）；動態維度模式取消固定兩反例／六維規則（2026-12-09）。
- 甲方仍需確認：跨學生比較需求、正式終止是否需要學生確認、動態模式是否保留敷衍回覆提醒與語言保護提示。
- 最大風險是語意事件與問題辨識的品質；數學分數無法修正所有 LLM 誤判。分支結構不是唯一真理。未見題型、語言、反覆拒答、長對話及 API 費用須實測。
- 本版基於 v0.1 文件及最新設計共識更新；檔案位置沿用前版查核結果，未重新驗證所有位置，未確認 GitHub HEAD、未修改原始碼、未執行測試或訓練。所有數值為初始設計，不是實證結論。
